//! Units positioned on the tactical board.

use tb_board::{Side, board_side};
use tb_domain::{BoardUnit, Catalog, CatalogKind, MatchSnapshot, PatchData, UnitStatus};

use crate::tr;

/// One resolved tech badge for a board unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TechBadgeVM {
    pub tech_id: String,
    pub name: String,
    pub short_code: String,
}

/// One unit positioned on the tactical board with proportional footprint.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BoardUnitVM {
    pub player_id: String,
    pub instance_id: String,
    pub unit_id: String,
    pub player_name: String,
    pub is_own: bool,
    pub name: String,
    pub level: u8,
    pub x: f64,
    pub y: f64,
    /// Footprint width in replay metres (orientation-adjusted).
    pub width_m: f64,
    /// Footprint height in replay metres (orientation-adjusted).
    pub height_m: f64,
    pub position_known: bool,
    pub is_changed_this_round: bool,
    /// Live board only: placed by the default layout rather than the log or the user.
    pub is_estimated: bool,
    pub techs: Vec<TechBadgeVM>,
    pub tooltip: String,
    pub has_art: bool,
}

/// Produce a short 2–3 character tech code for compact board badges.
pub(crate) fn tech_short_code(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.len() >= 2 {
        words
            .iter()
            .filter_map(|w| w.chars().next())
            .take(3)
            .collect::<String>()
            .to_uppercase()
    } else {
        name.chars().take(3).collect::<String>().to_uppercase()
    }
}

/// Build proportional `BoardUnitVM`s for one round.
pub(crate) fn build_board_units(
    snapshot: &MatchSnapshot,
    round_index: usize,
    own_player_idx: usize,
    display_name: impl Fn(&str) -> String,
) -> Vec<BoardUnitVM> {
    let Some(round) = snapshot.rounds.get(round_index) else {
        return Vec::new();
    };
    let catalog = Catalog::bundled();
    let patch = PatchData::bundled();
    let own_id = snapshot
        .meta
        .players
        .get(own_player_idx)
        .map(|p| p.id.as_str());

    snapshot
        .meta
        .players
        .iter()
        .flat_map(|player| {
            let is_own = own_id == Some(player.id.as_str());
            let player_name = display_name(&player.name);
            let player_id = player.id.clone();
            round
                .players
                .get(&player.id)
                .into_iter()
                .flat_map(|s| &s.units)
                .map(move |unit| {
                    to_board_unit_vm(unit, &player_id, &player_name, is_own, catalog, patch)
                })
        })
        .collect()
}

fn to_board_unit_vm(
    unit: &BoardUnit,
    player_id: &str,
    player_name: &str,
    is_own: bool,
    catalog: Catalog<'_>,
    patch: &PatchData,
) -> BoardUnitVM {
    let name = catalog.lookup(CatalogKind::Unit, &unit.unit_id, None).name;
    let patch_unit = patch.unit(&unit.unit_id);
    let has_art = patch_unit.is_some();

    // Use real catalog footprint in replay metres, swapping width/height if rotated 90°.
    let (raw_w, raw_h) =
        patch_unit.map_or((24.0, 20.0), |u| (u.footprint.width, u.footprint.height));
    let rotated = unit
        .orientation
        .is_some_and(|deg| ((deg.abs() % 180.0) - 90.0).abs() < 45.0);
    let (w, h) = if rotated {
        (raw_h, raw_w)
    } else {
        (raw_w, raw_h)
    };
    // Keep catalog footprint geometry intact (slightly inset from tile edges so adjacent units don't collide).
    let width_m = (w - 1.5).max(14.0);
    let height_m = (h - 1.5).max(14.0);

    let techs: Vec<TechBadgeVM> = unit
        .tech_ids
        .iter()
        .map(|tech_id| {
            let tech_name = catalog
                .lookup(CatalogKind::Tech, tech_id, Some(&unit.unit_id))
                .name;
            TechBadgeVM {
                tech_id: tech_id.clone(),
                short_code: tech_short_code(&tech_name),
                name: tech_name,
            }
        })
        .collect();

    let tech_summary = if techs.is_empty() {
        tr!("No techs").to_owned()
    } else {
        techs
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let tooltip = format!("{player_name} · {name} L{} · {tech_summary}", unit.level);

    BoardUnitVM {
        player_id: player_id.to_owned(),
        instance_id: unit.instance_id.clone(),
        unit_id: unit.unit_id.clone(),
        player_name: player_name.to_owned(),
        is_own,
        name,
        level: unit.level,
        x: unit.x,
        y: unit.y,
        width_m,
        height_m,
        position_known: unit.position_known,
        is_changed_this_round: matches!(
            unit.status,
            UnitStatus::New | UnitStatus::Upgraded | UnitStatus::Teched | UnitStatus::Moved
        ),
        is_estimated: false,
        techs,
        tooltip,
        has_art,
    }
}

/// Determine whether the board should be flipped by default so the own player is at South.
pub(crate) fn default_flip_for_own_south(snapshot: &MatchSnapshot, own_player_idx: usize) -> bool {
    snapshot
        .meta
        .players
        .get(own_player_idx)
        .is_some_and(|p| board_side(snapshot, &p.id) == Side::North)
}
