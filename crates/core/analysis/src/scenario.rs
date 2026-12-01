//! Analysis boards: arrange units, estimate arrival, and share a board in a URL fragment.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use tb_board::{BOUNDS, Side, board_side, has_standard_board};
use tb_domain::catalog::MAX_UNIT_LEVEL;
use tb_domain::{MatchSnapshot, PatchData, Position};

pub const SCENARIO_PREFIX: &str = "#board=";
pub const SCENARIO_UNIT_LIMIT: usize = 96;
const MAX_TECHS: usize = 24;
const MAX_ENCODED: usize = 32_000;
const MAX_JSON: usize = 96_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioUnit {
    pub id: String,
    pub side: Side,
    pub unit_id: String,
    pub x: f64,
    pub y: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<u16>,
    pub level: u8,
    pub tech_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scenario {
    pub version: u8,
    pub catalog_version: String,
    pub units: Vec<ScenarioUnit>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScenarioError {
    #[error("Scenario {0} is invalid.")]
    Invalid(&'static str),
    #[error("Scenario tech IDs must be unique.")]
    DuplicateTech,
    #[error("This board is too large to share.")]
    TooLarge,
    #[error("The board link is invalid or too large.")]
    Link,
    #[error("The board link has invalid data or an unsupported version.")]
    Data,
}

fn identifier(value: &str, max: usize, extra: &[u8]) -> bool {
    (1..=max).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || extra.contains(&b))
}

impl Scenario {
    /// Check every limit a shared board must respect.
    pub fn validate(&self) -> Result<(), ScenarioError> {
        use ScenarioError::Invalid;
        if self.version != 1 {
            return Err(Invalid("version"));
        }
        if !identifier(&self.catalog_version, 48, b".") {
            return Err(Invalid("catalog version"));
        }
        if self.units.len() > SCENARIO_UNIT_LIMIT {
            return Err(Invalid("unit count"));
        }
        let mut ids = std::collections::BTreeSet::new();
        for unit in &self.units {
            let on_board = BOUNDS.contains(Position {
                x: unit.x,
                y: unit.y,
            });
            if !identifier(&unit.id, 24, b"")
                || !identifier(&unit.unit_id, 24, b"")
                || !ids.insert(&unit.id)
            {
                return Err(Invalid("unit ID"));
            }
            if !on_board
                || unit.orientation.is_some_and(|o| o > 359)
                || !(1..=MAX_UNIT_LEVEL).contains(&unit.level)
            {
                return Err(Invalid("unit placement"));
            }
            let mut techs = std::collections::BTreeSet::new();
            if unit.tech_ids.len() > MAX_TECHS
                || !unit.tech_ids.iter().all(|t| identifier(t, 24, b""))
                || unit
                    .item_id
                    .as_deref()
                    .is_some_and(|i| !identifier(i, 24, b""))
            {
                return Err(Invalid("loadout"));
            }
            if !unit.tech_ids.iter().all(|t| techs.insert(t)) {
                return Err(ScenarioError::DuplicateTech);
            }
        }
        Ok(())
    }
}

/// `#board=` followed by the zlib-compressed JSON in unpadded URL-safe base64.
pub fn encode_scenario(scenario: &Scenario) -> Result<String, ScenarioError> {
    scenario.validate()?;
    let json = serde_json::to_vec(scenario).map_err(|_| ScenarioError::Data)?;
    if json.len() > MAX_JSON {
        return Err(ScenarioError::TooLarge);
    }
    let encoded = URL_SAFE_NO_PAD.encode(miniz_oxide::deflate::compress_to_vec_zlib(&json, 9));
    if encoded.len() > MAX_ENCODED {
        return Err(ScenarioError::TooLarge);
    }
    Ok(format!("{SCENARIO_PREFIX}{encoded}"))
}

pub fn decode_scenario(fragment: &str) -> Result<Scenario, ScenarioError> {
    let encoded = fragment
        .strip_prefix(SCENARIO_PREFIX)
        .filter(|e| !e.is_empty() && e.len() <= MAX_ENCODED)
        .ok_or(ScenarioError::Link)?;
    let compressed = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| ScenarioError::Link)?;
    // The limit bounds the allocation even for a link a third party crafted.
    let json = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&compressed, MAX_JSON)
        .map_err(|_| ScenarioError::Data)?;
    let scenario: Scenario = serde_json::from_slice(&json).map_err(|_| ScenarioError::Data)?;
    scenario.validate().map_err(|_| ScenarioError::Data)?;
    Ok(scenario)
}

/// A replay round as an analysis board, and how many units had no usable placement.
pub fn scenario_from_replay(
    snapshot: &MatchSnapshot,
    round_number: u32,
    catalog_version: &str,
) -> Result<(Scenario, usize), ScenarioError> {
    let round = snapshot
        .round(round_number)
        .filter(|_| has_standard_board(snapshot))
        .ok_or(ScenarioError::Invalid("round"))?;
    let mut seen = 0;
    let mut units = Vec::new();
    for player in &snapshot.meta.players {
        let side = board_side(snapshot, &player.id);
        for unit in round
            .players
            .get(&player.id)
            .map(|s| s.units.as_slice())
            .unwrap_or_default()
        {
            seen += 1;
            let mut tech_ids = Vec::new();
            for id in &unit.tech_ids {
                if !tech_ids.contains(id) {
                    tech_ids.push(id.clone());
                }
            }
            let orientation = unit
                .orientation
                .filter(|o| o.fract() == 0.0 && (0.0..360.0).contains(o))
                .map(|o| o as u16);
            let candidate = ScenarioUnit {
                id: format!("u{seen}"),
                side,
                unit_id: unit.unit_id.clone(),
                x: unit.x,
                y: unit.y,
                orientation,
                level: unit.level,
                tech_ids,
                item_id: unit.item_id.clone(),
            };
            let single = Scenario {
                version: 1,
                catalog_version: catalog_version.to_owned(),
                units: vec![candidate],
            };
            if unit.position_known
                && unit.orientation.is_none_or(|_| orientation.is_some())
                && single.validate().is_ok()
            {
                units.extend(single.units);
            }
        }
    }
    let scenario = Scenario {
        version: 1,
        catalog_version: catalog_version.to_owned(),
        units,
    };
    scenario.validate()?;
    let skipped = seen - scenario.units.len();
    Ok((scenario, skipped))
}

/// Straight-line travel and range entry toward a goal.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Arrival {
    pub distance: f64,
    pub speed: Option<f64>,
    pub range: Option<f64>,
    /// Seconds to reach the goal.
    pub arrival: Option<f64>,
    /// Seconds until the goal is within range.
    pub in_range: Option<f64>,
    /// True when the loadout has effects the estimate ignores.
    pub simplified_loadout: bool,
}

pub fn estimate_arrival(unit: &ScenarioUnit, goal: Position, patch: &PatchData) -> Option<Arrival> {
    let definition = patch.unit(&unit.unit_id)?;
    let techs: Vec<_> = unit
        .tech_ids
        .iter()
        .map(|id| patch.tech(&unit.unit_id, id))
        .collect();
    let bonus = |stat: &str| {
        techs
            .iter()
            .flatten()
            .filter_map(|t| t.stat_modifiers.get(stat))
            .sum::<f64>()
    };
    let speed = definition.speed.map(|s| s + bonus("speed"));
    let range = definition.range.map(|r| (r + bonus("range")).max(0.0));
    let distance = (goal.x - unit.x).hypot(goal.y - unit.y);
    let elapsed = |metres: f64| {
        if metres == 0.0 {
            Some(0.0)
        } else {
            speed.filter(|s| *s > 0.0).map(|s| metres / s)
        }
    };
    Some(Arrival {
        distance,
        speed,
        range,
        arrival: elapsed(distance),
        in_range: range.and_then(|r| elapsed((distance - r).max(0.0))),
        simplified_loadout: unit.item_id.is_some()
            || techs.iter().any(|t| {
                t.is_none_or(|t| {
                    !t.stat_modifiers.contains_key("speed")
                        && !t.stat_modifiers.contains_key("range")
                })
            }),
    })
}
