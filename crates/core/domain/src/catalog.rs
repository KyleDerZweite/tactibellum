//! Versioned patch catalog with typed fallbacks for unknown IDs.
//!
//! The bundled catalog lives in `data/patches/latest.json`. Every lookup returns a
//! [`CatalogRef`], which is either a known entry or an `Unknown <Kind> #<id>` placeholder, so a
//! replay from a newer build never fails because of a missing ID.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::msg;
/// Highest unit level the game allows (levels are 1-based in snapshots).
pub const MAX_UNIT_LEVEL: u8 = 9;

static BUNDLED_PATCH: &str = include_str!("../../../../data/patches/latest.json");
static BUNDLED_REFERENCE: &str = include_str!("../../../../data/unit-reference/2.2.0.0.2409.json");

/// A plain catalog entry: name plus base supply cost when verified.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub name: String,
    pub cost: Option<f64>,
    /// Flat reactor HP modifier for an opening specialist, including an explicit zero.
    #[serde(
        default,
        rename = "reactorHpModifier",
        skip_serializing_if = "Option::is_none"
    )]
    pub reactor_hp_modifier: Option<i32>,
    #[serde(
        default,
        rename = "combatModifier",
        skip_serializing_if = "Option::is_none"
    )]
    pub combat_modifier: Option<CombatModifier>,
    /// Damage per hit for devices and damage spells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage: Option<f64>,
    /// Number of damage packets for a spell or strike.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hits: Option<u32>,
    /// Radius of the damage or effect area in replay metres.
    #[serde(
        default,
        rename = "splashRadius",
        skip_serializing_if = "Option::is_none"
    )]
    pub splash_radius: Option<f64>,
    /// Persistent effect or shield radius in replay metres.
    #[serde(
        default,
        rename = "effectRadius",
        skip_serializing_if = "Option::is_none"
    )]
    pub effect_radius: Option<f64>,
    /// Trigger radius for traps such as the Sentry Missile.
    #[serde(
        default,
        rename = "triggerRange",
        skip_serializing_if = "Option::is_none"
    )]
    pub trigger_range: Option<f64>,
    #[serde(default, rename = "rangeMin", skip_serializing_if = "Option::is_none")]
    pub range_min: Option<f64>,
    #[serde(default, rename = "rangeMax", skip_serializing_if = "Option::is_none")]
    pub range_max: Option<f64>,
    /// Shield energy or similar effect budget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy: Option<f64>,
    #[serde(default, rename = "maxLife", skip_serializing_if = "Option::is_none")]
    pub max_life: Option<f64>,
    /// Width of a line-shaped area effect in replay metres.
    #[serde(default, rename = "lineWidth", skip_serializing_if = "Option::is_none")]
    pub line_width: Option<f64>,
    #[serde(
        default,
        rename = "effectDuration",
        skip_serializing_if = "Option::is_none"
    )]
    pub effect_duration: Option<i32>,
}

/// Multiplicative combat modifiers of a tech or item.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CombatModifier {
    #[serde(default, rename = "hpRate", skip_serializing_if = "Option::is_none")]
    pub hp_rate: Option<f64>,
    #[serde(
        default,
        rename = "armorPerLevel",
        skip_serializing_if = "Option::is_none"
    )]
    pub armor_per_level: Option<u32>,
    #[serde(
        default,
        rename = "damageRate",
        skip_serializing_if = "Option::is_none"
    )]
    pub damage_rate: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatchTech {
    pub name: String,
    pub cost: Option<f64>,
    #[serde(
        default,
        rename = "combatModifier",
        skip_serializing_if = "Option::is_none"
    )]
    pub combat_modifier: Option<CombatModifier>,
    /// Verified flat additions, e.g. `range` in metres or `speed` in metres per second.
    #[serde(rename = "statModifiers")]
    pub stat_modifiers: BTreeMap<String, f64>,
    #[serde(rename = "addedRoles")]
    pub added_roles: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Footprint {
    pub width: f64,
    /// Board depth in metres.
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitAttack {
    pub damage: u32,
    #[serde(rename = "intervalSeconds")]
    pub interval_seconds: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst: Option<AttackBurst>,
    /// Damage multipliers of successive beam hits on the same target.
    #[serde(
        default,
        rename = "rampMultipliers",
        skip_serializing_if = "Option::is_none"
    )]
    pub ramp_multipliers: Option<Vec<f64>>,
}

/// Several hits per attack, spaced in time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttackBurst {
    pub hits: u32,
    #[serde(rename = "spacingSeconds")]
    pub spacing_seconds: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitCombat {
    /// HP of one member at level 1.
    pub hp: u32,
    #[serde(rename = "levelRule")]
    pub level_rule: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack: Option<UnitAttack>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatchUnit {
    pub id: String,
    pub name: String,
    pub cost: f64,
    #[serde(rename = "unlockCost")]
    pub unlock_cost: Option<f64>,
    /// 100, 200, 300, 400 or 800.
    pub tier: u16,
    pub footprint: Footprint,
    pub range: Option<f64>,
    pub speed: Option<f64>,
    #[serde(rename = "isAir")]
    pub is_air: bool,
    #[serde(rename = "canTargetAir")]
    pub can_target_air: bool,
    #[serde(rename = "canTargetGround")]
    pub can_target_ground: bool,
    pub roles: Vec<String>,
    pub techs: BTreeMap<String, PatchTech>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combat: Option<UnitCombat>,
}

impl PatchUnit {
    pub fn has_role(&self, role: &str) -> bool {
        self.roles.iter().any(|r| r == role)
    }

    /// Death Knell can only be bought in the four-player free-for-all.
    pub fn is_ffa_only(&self) -> bool {
        self.id == "2001"
    }
}

/// The whole patch catalog of one game build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatchData {
    pub version: String,
    #[serde(default)]
    pub notes: Vec<String>,
    pub units: BTreeMap<String, PatchUnit>,
    pub spells: BTreeMap<String, CatalogEntry>,
    pub specialists: BTreeMap<String, CatalogEntry>,
    #[serde(default, rename = "starterPacks")]
    pub starter_packs: BTreeMap<u32, StarterPack>,
    pub items: BTreeMap<String, CatalogEntry>,
    pub devices: BTreeMap<String, CatalogEntry>,
    pub towers: BTreeMap<String, CatalogEntry>,
    pub blueprints: BTreeMap<String, CatalogEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StarterPack {
    pub reactor_hp_modifier: i32,
    /// One unit ID per starting squad, in placement order.
    pub units: Vec<u32>,
}

impl PatchData {
    /// Parse a catalog from JSON (same shape as `data/patches/latest.json`).
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// The catalog bundled with this build of Tactibellum.
    pub fn bundled() -> &'static PatchData {
        static CELL: OnceLock<PatchData> = OnceLock::new();
        CELL.get_or_init(|| Self::from_json(BUNDLED_PATCH).expect("bundled patch catalog is valid"))
    }

    pub fn unit(&self, unit_id: &str) -> Option<&PatchUnit> {
        self.units.get(unit_id)
    }

    pub fn tech(&self, unit_id: &str, tech_id: &str) -> Option<&PatchTech> {
        self.unit(unit_id)?.techs.get(tech_id)
    }
}

/// Per-unit combat reference of one build: attack cadence, upgrade XP and tech effects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitReference {
    pub members: u32,
    #[serde(rename = "rotationSpeed")]
    pub rotation_speed: f64,
    pub damage: f64,
    #[serde(rename = "intervalSeconds")]
    pub interval_seconds: f64,
    #[serde(rename = "splashRadius")]
    pub splash_radius: f64,
    /// XP needed for each level-up, starting at level 1 → 2.
    #[serde(rename = "upgradeXp")]
    pub upgrade_xp: Vec<u32>,
    #[serde(rename = "upgradeCost")]
    pub upgrade_cost: f64,
    /// Hits at full damage per attack. Absent for beams.
    #[serde(default)]
    pub shots: Option<u32>,
    /// Stat changes by tech ID, then by stat such as `hpRate` or `range`. A list with more than
    /// one value holds the total at each unit rank, starting at rank 1.
    #[serde(default, rename = "techEffects")]
    pub tech_effects: BTreeMap<String, BTreeMap<String, Vec<f64>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitReferenceData {
    pub units: BTreeMap<String, UnitReference>,
}

impl UnitReferenceData {
    pub fn bundled() -> &'static UnitReferenceData {
        static CELL: OnceLock<UnitReferenceData> = OnceLock::new();
        CELL.get_or_init(|| {
            serde_json::from_str(BUNDLED_REFERENCE).expect("bundled unit reference is valid")
        })
    }
}

/// Kinds of game IDs a replay references.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogKind {
    Unit,
    Tech,
    Item,
    Device,
    Spell,
    Specialist,
    Tower,
    Blueprint,
    Reinforcement,
}

impl CatalogKind {
    pub const ALL: [CatalogKind; 9] = [
        Self::Unit,
        Self::Tech,
        Self::Item,
        Self::Device,
        Self::Spell,
        Self::Specialist,
        Self::Tower,
        Self::Blueprint,
        Self::Reinforcement,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Unit => msg!("Unit"),
            Self::Tech => msg!("Tech"),
            Self::Item => msg!("Item"),
            Self::Device => msg!("Device"),
            Self::Spell => msg!("Spell"),
            Self::Specialist => msg!("Specialist"),
            Self::Tower => msg!("Tower Skill"),
            Self::Blueprint => msg!("Blueprint"),
            Self::Reinforcement => msg!("Reinforcement"),
        }
    }
}

/// Result of a catalog lookup. Unknown IDs get a stable placeholder name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogRef {
    pub kind: CatalogKind,
    pub id: String,
    pub name: String,
    pub cost: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_unknown: bool,
}

impl CatalogRef {
    fn known(kind: CatalogKind, id: &str, name: &str, cost: Option<f64>) -> Self {
        Self {
            kind,
            id: id.to_owned(),
            name: name.to_owned(),
            cost,
            is_unknown: false,
        }
    }

    pub fn unknown(kind: CatalogKind, id: &str) -> Self {
        Self {
            kind,
            id: id.to_owned(),
            name: format!("Unknown {} #{id}", kind.label()),
            cost: None,
            is_unknown: true,
        }
    }
}

/// Units that appear only in special modes or as replay variants of a standard unit.
const MODE_UNIT_NAMES: [(&str, &str); 9] = [
    ("1001", "Larva"),
    ("1002", "Spider Mine"),
    ("2001", "Death Knell"),
    ("4001", "Experimental Death Knell"),
    ("5101", "Larva"),
    ("5102", "Spider Mine"),
    ("5201", "Death Knell"),
    ("5202", "Mountain"),
    ("5203", "Experimental Death Knell"),
];

/// Standard unit behind a `50NN` replay variant ID (5001 to 5032).
/// Decode a unit-drop reinforcement card `PRRCLU…` with prefix `1` or `3`: the round it is
/// offered in, squad count, squad level and unit ID. Returns `None` for other cards or rounds.
pub fn unit_drop(id: &str, round_number: u32) -> Option<(u32, u8, &str)> {
    let digits = id.as_bytes();
    if digits.len() < 6
        || !matches!(digits[0], b'1' | b'3')
        || !digits.iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let round: u32 = id[1..3].parse().ok()?;
    let (count, level) = (u32::from(digits[3] - b'0'), digits[4] - b'0');
    (round == round_number && count > 0 && level > 0).then_some((count, level, &id[5..]))
}

/// Elite officers: officer ID, covered unit (`None` covers every unit) and purchase level.
const ELITE_OFFICERS: [(&str, Option<&str>, u8); 14] = [
    ("20032", None, 2),
    ("30204", Some("2"), 2),
    ("30503", Some("5"), 2),
    ("30604", Some("6"), 2),
    ("30703", Some("7"), 2),
    ("30804", Some("8"), 2),
    ("30901", Some("9"), 2),
    ("31002", Some("10"), 5),
    ("31205", Some("12"), 2),
    ("31305", Some("13"), 2),
    ("31403", Some("14"), 2),
    ("31505", Some("15"), 2),
    ("31604", Some("16"), 2),
    ("32402", Some("24"), 2),
];

/// Level at which `unit_id` leaves the shop for a side holding `officers`.
/// Several matching officers do not stack: the highest level applies.
pub fn recruit_level(officers: &[String], unit_id: &str) -> u8 {
    ELITE_OFFICERS
        .iter()
        .filter(|(id, unit, _)| {
            unit.is_none_or(|unit| unit == unit_id) && officers.iter().any(|held| held == id)
        })
        .map(|&(_, _, level)| level)
        .max()
        .unwrap_or(1)
}

/// Basic Equipment Specialist. It hands out one random basic item as each round opens.
pub const RANDOM_EQUIPMENT_OFFICER: &str = "10015";

/// Item and number of copies an officer card hands out when it is taken.
pub fn officer_equipment(id: &str) -> Option<(i32, usize)> {
    match id {
        "10524" => Some((13_030_521, 3)),
        "10525" => Some((13_030_522, 3)),
        "10526" => Some((13_030_523, 3)),
        _ => None,
    }
}

/// Unit ID and level of the squad an opening specialist delivers as `round` opens.
pub fn officer_squad(id: &str, round: u32) -> Option<(&'static str, u8)> {
    let (delivery, unit, level) = match id {
        "20029" => (2, "2", 3),
        "20033" => (4, "5", 2),
        "20036" => (3, "21", 1),
        "20038" => (3, "20", 1),
        "20039" => (4, "22", 1),
        _ => return None,
    };
    (delivery == round).then_some((unit, level))
}

fn variant_base_id(id: &str) -> Option<String> {
    let n: u32 = id.strip_prefix("50")?.parse().ok()?;
    (id.len() == 4 && (1..=32).contains(&n)).then(|| n.to_string())
}

/// Which catalog table holds a reinforcement card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReinforcementSource {
    Item,
    Spell,
    Specialist,
}

/// Lookup facade over an optional [`PatchData`].
#[derive(Debug, Clone, Copy)]
pub struct Catalog<'a> {
    patch: Option<&'a PatchData>,
}

impl<'a> Catalog<'a> {
    pub fn new(patch: Option<&'a PatchData>) -> Self {
        Self { patch }
    }

    pub fn bundled() -> Catalog<'static> {
        Catalog {
            patch: Some(PatchData::bundled()),
        }
    }

    pub fn patch(&self) -> Option<&'a PatchData> {
        self.patch
    }

    pub fn version(&self) -> Option<&'a str> {
        self.patch.map(|p| p.version.as_str())
    }

    pub fn unit(&self, id: &str) -> Option<&'a PatchUnit> {
        self.patch?.unit(id)
    }

    pub fn tech(&self, unit_id: &str, id: &str) -> Option<&'a PatchTech> {
        self.patch?.tech(unit_id, id)
    }

    /// Which table holds reinforcement card `id`. `"0"` (skip) belongs to none.
    pub fn reinforcement_source(&self, id: &str) -> Option<ReinforcementSource> {
        let patch = self.patch?;
        if id == "0" {
            None
        } else if patch.items.contains_key(id) {
            Some(ReinforcementSource::Item)
        } else if patch.spells.contains_key(id) {
            Some(ReinforcementSource::Spell)
        } else if patch.specialists.contains_key(id) {
            Some(ReinforcementSource::Specialist)
        } else {
            None
        }
    }

    /// Resolve any ID. `unit_id` scopes tech lookups.
    pub fn lookup(&self, kind: CatalogKind, id: &str, unit_id: Option<&str>) -> CatalogRef {
        let entry = |table: Option<&BTreeMap<String, CatalogEntry>>| {
            table
                .and_then(|t| t.get(id))
                .map(|e| CatalogRef::known(kind, id, &e.name, e.cost))
        };
        let patch = self.patch;
        let found = match kind {
            CatalogKind::Unit => {
                return self.unit(id).map_or_else(
                    || {
                        let mut fallback = CatalogRef::unknown(kind, id);
                        let label = MODE_UNIT_NAMES
                            .iter()
                            .find(|(mode_id, _)| *mode_id == id)
                            .map(|(_, name)| (*name).to_owned())
                            .or_else(|| Some(self.unit(&variant_base_id(id)?)?.name.clone()));
                        if let Some(label) = label {
                            fallback.name = format!("{label} (ID {id})");
                        }
                        fallback
                    },
                    |u| CatalogRef::known(kind, id, &u.name, Some(u.cost)),
                );
            }
            CatalogKind::Tech => self
                .tech(unit_id.unwrap_or_default(), id)
                .map(|t| CatalogRef::known(kind, id, &t.name, t.cost)),
            CatalogKind::Item => entry(patch.map(|p| &p.items)),
            CatalogKind::Device => entry(patch.map(|p| &p.devices)),
            CatalogKind::Spell => entry(patch.map(|p| &p.spells)),
            CatalogKind::Specialist => entry(patch.map(|p| &p.specialists)),
            CatalogKind::Tower => entry(patch.map(|p| &p.towers)),
            CatalogKind::Blueprint => entry(patch.map(|p| &p.blueprints)),
            CatalogKind::Reinforcement => {
                if id == "0" {
                    Some(CatalogRef::known(kind, id, "Skip", None))
                } else {
                    match self.reinforcement_source(id) {
                        Some(ReinforcementSource::Item) => entry(patch.map(|p| &p.items)),
                        Some(ReinforcementSource::Spell) => entry(patch.map(|p| &p.spells)),
                        Some(ReinforcementSource::Specialist) => {
                            entry(patch.map(|p| &p.specialists))
                        }
                        None => None,
                    }
                    .map(|mut r| {
                        r.kind = kind;
                        r
                    })
                }
            }
        };
        found.unwrap_or_else(|| CatalogRef::unknown(kind, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_catalog_loads() {
        let patch = PatchData::bundled();
        assert_eq!(patch.version, "2.2.0.0.2409");
        assert_eq!(patch.units.len(), 34);
        assert_eq!(patch.unit("1").map(|u| u.name.as_str()), Some("Fortress"));
        assert_eq!(UnitReferenceData::bundled().units.len(), 34);
    }

    #[test]
    fn elite_officers_raise_only_their_units() {
        let held = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        assert_eq!(recruit_level(&held(&["10002"]), "7"), 1);
        assert_eq!(recruit_level(&held(&["30703"]), "7"), 2);
        assert_eq!(recruit_level(&held(&["30703"]), "10"), 1);
        assert_eq!(recruit_level(&held(&["31002", "20032"]), "10"), 5);
        assert_eq!(recruit_level(&held(&["31002", "20032"]), "7"), 2);
    }

    #[test]
    fn bundled_catalog_recognizes_build_2379_replay_ids() {
        let patch = PatchData::bundled();
        assert_eq!(patch.units["2001"].name, "Death Knell");
        for tech in ["32001", "1022001", "1102001", "1202001"] {
            assert!(patch.tech("2001", tech).is_some(), "missing tech {tech}");
        }
        for specialist in ["20300", "20301", "20310", "20311"] {
            assert!(
                patch.specialists.contains_key(specialist),
                "missing specialist {specialist}"
            );
        }
        for item in ["131801", "1305024"] {
            assert!(patch.items.contains_key(item), "missing item {item}");
        }
        for spell in ["900003", "1000002", "1200006"] {
            assert!(patch.spells.contains_key(spell), "missing spell {spell}");
        }
    }

    #[test]
    fn unknown_ids_get_typed_fallbacks() {
        let catalog = Catalog::bundled();
        let unit = catalog.lookup(CatalogKind::Unit, "4021", None);
        assert!(unit.is_unknown);
        assert_eq!(unit.name, "Unknown Unit #4021");
        let tech = catalog.lookup(CatalogKind::Tech, "701", Some("1"));
        assert_eq!(tech.name, "Doubleshot");
        assert!(
            catalog
                .lookup(CatalogKind::Tech, "701", Some("2"))
                .is_unknown
        );
        assert_eq!(
            catalog.lookup(CatalogKind::Reinforcement, "0", None).name,
            "Skip"
        );
        assert!(
            Catalog::new(None)
                .lookup(CatalogKind::Unit, "1", None)
                .is_unknown
        );
    }

    #[test]
    fn replay_only_units_get_labels_but_no_stats() {
        let catalog = Catalog::bundled();
        let marksman = catalog.lookup(CatalogKind::Unit, "5002", None);
        assert_eq!(marksman.name, "Marksman (ID 5002)");
        assert!(marksman.is_unknown);
        assert_eq!(marksman.cost, None);
        assert_eq!(
            catalog.lookup(CatalogKind::Unit, "5201", None).name,
            "Death Knell (ID 5201)"
        );
        assert_eq!(
            catalog.lookup(CatalogKind::Unit, "5099", None).name,
            "Unknown Unit #5099"
        );
        assert_eq!(
            catalog.lookup(CatalogKind::Unit, "50001", None).name,
            "Unknown Unit #50001"
        );
    }

    #[test]
    fn bundled_catalog_reads_burst_ramp_and_armor_fields() {
        let patch = PatchData::bundled();
        let attacks = || {
            patch
                .units
                .values()
                .filter_map(|u| u.combat.as_ref()?.attack.as_ref())
        };
        assert!(attacks().any(|a| a.burst.is_some()));
        assert!(attacks().any(|a| a.ramp_multipliers.is_some()));
    }
}
