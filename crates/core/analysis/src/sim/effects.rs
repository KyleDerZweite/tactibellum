//! Simulator values beyond the patch catalog, from `data/sim-effects.json`.
//!
//! Tech and item entries list only what the catalog does not already carry as a modifier.
//! Rates are fractions (`0.3` = +30 %), lengths are metres and times are seconds.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

static BUNDLED: &str = include_str!("../../../../../data/sim-effects.json");

/// Physical traits of a unit type.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Traits {
    pub name: String,
    pub radius: f64,
    /// Projectiles per attack.
    pub projectiles: u32,
    /// Radius in which a volley scatters around its target.
    pub spread: f64,
    /// Zero for an instant hit.
    pub projectile_speed: f64,
    pub melee: bool,
    /// Whether projectiles follow a moving target.
    pub homing: bool,
    /// A beam whose damage ramps up while it stays on one target.
    pub beam: bool,
}

impl Default for Traits {
    fn default() -> Self {
        Self {
            name: String::new(),
            radius: 5.0,
            projectiles: 1,
            spread: 0.0,
            projectile_speed: 0.0,
            melee: false,
            homing: true,
            beam: false,
        }
    }
}

/// Stat changes of one tech, item, officer card or tower skill.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Effect {
    pub name: String,
    /// Limits an officer card to one unit type.
    pub unit: Option<String>,
    /// Limits an officer card to air units.
    pub air_only: bool,
    pub hp: f64,
    pub damage: f64,
    pub damage_per_level: f64,
    pub air_damage: f64,
    pub ground_damage: f64,
    pub interval: f64,
    pub interval_rate: f64,
    /// Range changes do not apply to melee units.
    pub range: f64,
    pub range_per_level: f64,
    /// Extra range against air targets.
    pub air_range: f64,
    pub speed: f64,
    pub splash: f64,
    /// Extra projectiles per attack.
    pub shots: u32,
    /// When the equipped squad dies, its owner immediately loses the round (e.g. Dominion Core).
    pub loses_round_on_death: bool,
}

impl Effect {
    pub fn applies_to(&self, unit_id: &str, is_air: bool) -> bool {
        self.unit.as_deref().is_none_or(|id| id == unit_id) && (is_air || !self.air_only)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SimEffects {
    beam_factors: Vec<f64>,
    pub units: BTreeMap<String, Traits>,
    pub techs: BTreeMap<String, Effect>,
    pub items: BTreeMap<String, Effect>,
    pub officers: BTreeMap<String, Effect>,
    pub tower_skills: BTreeMap<String, Effect>,
}

impl SimEffects {
    pub fn bundled() -> &'static Self {
        static EFFECTS: OnceLock<SimEffects> = OnceLock::new();
        EFFECTS.get_or_init(|| {
            serde_json::from_str(BUNDLED).expect("bundled data/sim-effects.json must parse")
        })
    }

    /// Damage factor of a beam after `seconds` on the same target.
    pub fn beam_factor(&self, seconds: f64) -> f64 {
        const STEP_SECONDS: f64 = 0.2;
        let step = (seconds / STEP_SECONDS) as usize;
        self.beam_factors
            .get(step)
            .or(self.beam_factors.last())
            .copied()
            .unwrap_or(1.0)
    }
}
