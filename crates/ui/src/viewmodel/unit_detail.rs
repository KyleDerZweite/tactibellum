//! Armory unit profiles, role filter and modification advice.

use std::collections::{BTreeMap, BTreeSet};

use tb_analysis::armory::{ArmoryUnit, roster};
use tb_analysis::counter_matrix::CounterMatrix;
use tb_analysis::counters::armory_matchups;
use tb_analysis::mod_answer_notes;
use tb_domain::catalog::UnitReferenceData;
use tb_domain::{MatchSnapshot, PatchData, PatchUnit, TechNotesData};

use super::players::resolve_own_player_index;

/// Unit Library role filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnitRoleFilter {
    All,
    Chaff,
    Frontline,
    Air,
    Giant,
    Titan,
    LongRange,
}

impl UnitRoleFilter {
    pub(crate) const ALL: [UnitRoleFilter; 7] = [
        Self::All,
        Self::Chaff,
        Self::Frontline,
        Self::Air,
        Self::Giant,
        Self::Titan,
        Self::LongRange,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Chaff => "Chaff",
            Self::Frontline => "Frontline",
            Self::Air => "Air",
            Self::Giant => "Giant",
            Self::Titan => "Titan",
            Self::LongRange => "Long Range",
        }
    }

    pub(crate) fn matches(self, unit: &PatchUnit) -> bool {
        match self {
            Self::All => true,
            Self::Chaff => unit.has_role("chaff"),
            Self::Frontline => {
                !unit.is_air
                    && !Self::Chaff.matches(unit)
                    && unit.range.is_some_and(|range| range <= 60.0)
            }
            Self::Air => unit.is_air,
            Self::Giant => (unit.has_role("giant") || unit.tier >= 400) && unit.tier < 800,
            Self::Titan => unit.tier >= 800,
            Self::LongRange => unit.range.is_some_and(|range| range >= 120.0),
        }
    }
}

/// Detailed unit profile for the Unit Inspector.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UnitDetailVM {
    pub unit_id: String,
    pub name: String,
    pub cost: u32,
    pub tier: u16,
    pub class_label: String,
    pub footprint_label: String,
    pub hp: Option<u32>,
    pub attack: Option<u32>,
    pub range: Option<u32>,
    pub speed: Option<u32>,
    pub roles: Vec<String>,
    pub techs: Vec<UnitTechDetailVM>,
    /// Recommended modifications for this unit, derived from the tech-answer
    /// table, catalog roles/modifiers and the curated counter matrix.
    pub mod_recommendations: Vec<UnitModVM>,
    pub strong_against: Vec<(String, String)>,
    pub weak_against: Vec<(String, String)>,
    pub has_art: bool,
}

/// One recommended modification in the Armory's Unit Modifications section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnitModVM {
    pub tech_id: Option<String>,
    pub tech_name: String,
    pub cost: Option<u32>,
    /// Short role tags, e.g. "Anti-Air", "Armor", or a threat label.
    pub tags: Vec<String>,
    pub reason: String,
    /// Enemy units this modification helps answer (matrix-backed), when known.
    pub counters: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnitTechDetailVM {
    pub id: String,
    pub name: String,
    pub cost: Option<u32>,
    pub summary: String,
    pub active: bool,
    pub recommended: bool,
    pub tags: Vec<String>,
    pub counters: Vec<String>,
    pub best_when: Option<String>,
    pub tradeoff: Option<String>,
}

/// Build a complete `UnitDetailVM` for the Unit Inspector, optionally highlighting active techs.
pub(crate) fn build_unit_detail(unit_id: &str, active_tech_ids: &[String]) -> Option<UnitDetailVM> {
    let patch = PatchData::bundled();
    let unit = patch.unit(unit_id)?;
    let refs = UnitReferenceData::bundled();
    let unit_ref = refs.units.get(unit_id);

    let active_set: BTreeSet<&str> = active_tech_ids.iter().map(String::as_str).collect();

    let class_label = if UnitRoleFilter::Titan.matches(unit) {
        "Titan"
    } else if UnitRoleFilter::Giant.matches(unit) {
        "Giant"
    } else if unit.is_air {
        "Air"
    } else if UnitRoleFilter::Chaff.matches(unit) {
        "Chaff"
    } else {
        "Ground"
    }
    .to_owned();

    let footprint_label = format!("{:.0}×{:.0}m", unit.footprint.width, unit.footprint.height);
    let hp = unit.combat.as_ref().map(|c| c.hp);
    let attack = unit
        .combat
        .as_ref()
        .and_then(|c| c.attack.as_ref().map(|a| a.damage))
        .or_else(|| unit_ref.map(|r| r.damage.round() as u32));

    let mod_recommendations = build_mod_recommendations(unit, patch);
    let rec_by_id: BTreeMap<&str, &UnitModVM> = mod_recommendations
        .iter()
        .filter_map(|m| m.tech_id.as_deref().map(|id| (id, m)))
        .collect();

    let mut techs: Vec<UnitTechDetailVM> = unit
        .techs
        .iter()
        .map(|(id, tech)| {
            let mut parts = Vec::new();
            if let Some(m) = &tech.combat_modifier {
                // Rates add to a base of 1.
                if let Some(hp_r) = m.hp_rate {
                    parts.push(format!("HP {:+.0}%", hp_r * 100.0));
                }
                if let Some(dmg_r) = m.damage_rate {
                    parts.push(format!("ATK {:+.0}%", dmg_r * 100.0));
                }
                if let Some(armor) = m.armor_per_level {
                    parts.push(format!("+{armor} armor/lvl"));
                }
            }
            for (k, v) in &tech.stat_modifiers {
                parts.push(format!("{k} {:+.0}", v));
            }
            if !tech.added_roles.is_empty() {
                parts.push(tech.added_roles.join(", "));
            }
            let summary = if parts.is_empty() {
                "Tactical upgrade".to_owned()
            } else {
                parts.join(" · ")
            };
            let note = TechNotesData::bundled().note(unit_id, id);
            let rec = rec_by_id.get(id.as_str()).copied();
            let best_when = note
                .map(|n| n.best_when.clone())
                .or_else(|| rec.map(|m| m.reason.clone()))
                .or_else(|| default_tech_guidance(&tech.name, &tech.added_roles));
            let tags = rec.map_or_else(|| tech.added_roles.clone(), |m| m.tags.clone());
            let counters = rec.map_or_else(Vec::new, |m| m.counters.clone());
            UnitTechDetailVM {
                best_when,
                tradeoff: note.map(|n| n.tradeoff.clone()),
                id: id.clone(),
                name: tech.name.clone(),
                cost: tech.cost.map(|c| c.round() as u32),
                summary,
                active: active_set.contains(id.as_str()),
                recommended: rec.is_some(),
                tags,
                counters,
            }
        })
        .collect();
    techs.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then_with(|| b.recommended.cmp(&a.recommended))
            .then_with(|| a.name.cmp(&b.name))
    });

    let inspected = ArmoryUnit {
        unit,
        reference: unit_ref,
    };
    let matchups = armory_matchups(&inspected, &roster(patch, refs), active_tech_ids);

    let mut roles = unit.roles.clone();
    if unit.is_air && !roles.iter().any(|r| r == "air") {
        roles.push("air".to_owned());
    }

    Some(UnitDetailVM {
        unit_id: unit.id.clone(),
        name: unit.name.clone(),
        cost: unit.cost.round() as u32,
        tier: unit.tier,
        class_label,
        footprint_label,
        hp,
        attack,
        range: unit.range.map(|r| r.round() as u32),
        speed: unit.speed.map(|s| s.round() as u32),
        roles,
        techs,
        mod_recommendations,
        strong_against: matchups.strong_against,
        weak_against: matchups.weak_against,
        has_art: true,
    })
}

/// Concise tactical guidance for techs that do not have a hand-written entry in `tech-notes.json`.
fn default_tech_guidance(tech_name: &str, added_roles: &[String]) -> Option<String> {
    let lower = tech_name.to_lowercase();
    if added_roles.iter().any(|r| r == "anti-air")
        || lower.contains("anti-air")
        || lower.contains("aerial")
    {
        return Some(
            "Use when enemy air units (Wasps, Phoenix, Overlord) threaten your board.".to_owned(),
        );
    }
    if lower.contains("emp") {
        return Some(
            "Use to disable enemy tech-heavy carries, shields, regen, and range upgrades."
                .to_owned(),
        );
    }
    if lower.contains("range") || lower.contains("elite marksman") {
        return Some(
            "Use to outrange enemy counters and deal damage safely from the backline.".to_owned(),
        );
    }
    if lower.contains("armor") {
        return Some(
            "Use against rapid-fire low-damage units like Mustangs, Fangs, and Crawlers."
                .to_owned(),
        );
    }
    if lower.contains("shield") || lower.contains("barrier") {
        return Some("Use to absorb opening burst from artillery, snipers, or spells.".to_owned());
    }
    if lower.contains("high-explosive")
        || lower.contains("incendiary")
        || lower.contains("napalm")
        || lower.contains("splash")
    {
        return Some("Use when the opponent floods chaff (Crawlers, Fangs, Wasps).".to_owned());
    }
    if lower.contains("maintenance")
        || lower.contains("regen")
        || lower.contains("absorption")
        || lower.contains("nanobot")
    {
        return Some(
            "Use in prolonged fights where this unit survives sustained chip damage.".to_owned(),
        );
    }
    if lower.contains("photon") {
        return Some(
            "Use against EMP, acid, fire, and status-heavy enemy compositions.".to_owned(),
        );
    }
    if lower.contains("jump drive")
        || lower.contains("mobile beacon")
        || lower.contains("underground")
    {
        return Some("Use to dodge hard counters or threaten an undefended flank.".to_owned());
    }
    if lower.contains("mechanical division")
        || lower.contains("reproduction")
        || lower.contains("production")
        || lower.contains("mothership")
    {
        return Some(
            "Use to generate extra chaff mid-fight and absorb single-target shots.".to_owned(),
        );
    }
    if lower.contains("charged")
        || lower.contains("overload")
        || lower.contains("double shot")
        || lower.contains("rapid")
    {
        return Some("Use to burst down high-HP giants and frontlines faster.".to_owned());
    }
    None
}

/// Per-tech match history `(wins, decided_matches)` for `unit_id` across the player's loaded replays.
pub(crate) fn compute_unit_tech_history<'a>(
    snapshots: impl IntoIterator<Item = &'a MatchSnapshot>,
    preferred_player: &str,
    unit_id: &str,
) -> BTreeMap<String, (u32, u32)> {
    let mut stats: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    for snap in snapshots {
        if snap.meta.players.len() != 2 {
            continue;
        }
        let own_idx = resolve_own_player_index(snap, preferred_player);
        let Some(own_player) = snap.meta.players.get(own_idx) else {
            continue;
        };
        if snap.meta.result.winner_player_ids.is_empty() {
            continue;
        }
        let won = snap.meta.result.winner_player_ids.contains(&own_player.id);
        let mut used_techs: BTreeSet<&str> = BTreeSet::new();
        for round in &snap.rounds {
            if let Some(state) = round.players.get(&own_player.id) {
                for u in &state.units {
                    if u.unit_id == unit_id {
                        for tid in &u.tech_ids {
                            used_techs.insert(tid.as_str());
                        }
                    }
                }
            }
        }
        for tid in used_techs {
            let entry = stats.entry(tid.to_owned()).or_insert((0, 0));
            if won {
                entry.0 += 1;
            }
            entry.1 += 1;
        }
    }
    stats
}

/// Recommended modifications for one unit: tech-answer table entries first,
/// then catalog-derived anti-air/armor/damage techs. Anti-air mods name the
/// air units the curated matrix says this unit answers.
fn build_mod_recommendations(unit: &PatchUnit, patch: &PatchData) -> Vec<UnitModVM> {
    let matrix = CounterMatrix::bundled();
    let mut mods: Vec<UnitModVM> = Vec::new();
    let mut seen_techs: BTreeSet<String> = BTreeSet::new();

    // Air units worth answering (the matrix lists a strong counter for them) that
    // this unit reaches once the given tech is active. The matrix itself is
    // base-stat based, so AA-tech units never appear as its air counters.
    let refs = UnitReferenceData::bundled();
    let roster_units = roster(patch, refs);
    let inspected = ArmoryUnit {
        unit,
        reference: refs.units.get(unit.id.as_str()),
    };
    let air_threats: Vec<&ArmoryUnit> = roster_units
        .iter()
        .filter(|other| {
            other.unit.is_air
                && matrix
                    .units
                    .get(other.unit.id.as_str())
                    .is_some_and(|entry| {
                        entry.countered_by.iter().any(|counter| counter.score >= 4)
                    })
        })
        .collect();
    let air_counters_for = |tech_id: &str| -> Vec<String> {
        air_threats
            .iter()
            .filter(|other| inspected.reaches_with_techs(other, &[tech_id.to_owned()]))
            .map(|other| other.unit.name.clone())
            .collect()
    };

    for note in mod_answer_notes(&unit.id) {
        let tech = note
            .tech_id
            .as_ref()
            .and_then(|tech_id| patch.tech(&unit.id, tech_id));
        if let Some(tech_id) = &note.tech_id {
            seen_techs.insert(tech_id.clone());
        }
        let mut tags = vec![note.threat_label.to_owned()];
        let mut counters = Vec::new();
        if let Some(tech) = tech {
            if tech.added_roles.iter().any(|role| role == "anti-air") {
                tags.push("Anti-Air".to_owned());
                if let Some(tech_id) = &note.tech_id {
                    counters = air_counters_for(tech_id);
                }
            }
            if tech
                .combat_modifier
                .as_ref()
                .and_then(|modifier| modifier.armor_per_level)
                .is_some()
            {
                tags.push("Armor".to_owned());
            }
        }
        mods.push(UnitModVM {
            tech_name: tech.map_or_else(|| unit.name.clone(), |tech| tech.name.clone()),
            cost: tech
                .and_then(|tech| tech.cost)
                .map(|cost| cost.round() as u32),
            tech_id: note.tech_id,
            tags,
            reason: note.reason.to_owned(),
            counters,
        });
    }

    for (tech_id, tech) in &unit.techs {
        if seen_techs.contains(tech_id) {
            continue;
        }
        let is_anti_air = tech.added_roles.iter().any(|role| role == "anti-air")
            || tech.name == "Aerial Specialization";
        let armor = tech
            .combat_modifier
            .as_ref()
            .and_then(|modifier| modifier.armor_per_level)
            .is_some();
        let damage = tech
            .combat_modifier
            .as_ref()
            .and_then(|modifier| modifier.damage_rate)
            .is_some_and(|rate| rate > 1.0);
        let durability = tech
            .combat_modifier
            .as_ref()
            .and_then(|modifier| modifier.hp_rate)
            .is_some_and(|rate| rate >= 0.3);
        let range_up = tech
            .stat_modifiers
            .get("range")
            .is_some_and(|value| *value >= 40.0);
        let missile_defense = tech
            .added_roles
            .iter()
            .any(|role| role == "missile-interception");
        let speed_up = tech
            .stat_modifiers
            .get("speed")
            .is_some_and(|value| *value >= 3.0);
        if !is_anti_air
            && !armor
            && !damage
            && !durability
            && !range_up
            && !missile_defense
            && !speed_up
        {
            continue;
        }
        let mut tags = Vec::new();
        let mut reason = String::new();
        if is_anti_air {
            tags.push("Anti-Air".to_owned());
            reason = "Lets this unit hit air targets it normally cannot reach.".to_owned();
        }
        if armor {
            tags.push("Armor".to_owned());
            if reason.is_empty() {
                reason = "Flat armor per level blunts multi-hit, low-attack fire.".to_owned();
            }
        }
        if damage {
            tags.push("Damage".to_owned());
            if reason.is_empty() {
                reason = "Raises per-hit damage.".to_owned();
            }
        }
        if durability {
            tags.push("Durability".to_owned());
            if reason.is_empty() {
                reason = "Raises HP and survivability.".to_owned();
            }
        }
        if range_up {
            tags.push("Range".to_owned());
            if reason.is_empty() {
                reason = "Extends attack range.".to_owned();
            }
        }
        if missile_defense {
            tags.push("Missile Defense".to_owned());
            if reason.is_empty() {
                reason = "Intercepts incoming missiles.".to_owned();
            }
        }
        if speed_up {
            tags.push("Speed".to_owned());
            if reason.is_empty() {
                reason = "Moves faster into position.".to_owned();
            }
        }
        mods.push(UnitModVM {
            tech_id: Some(tech_id.clone()),
            tech_name: tech.name.clone(),
            cost: tech.cost.map(|cost| cost.round() as u32),
            tags,
            reason,
            counters: if is_anti_air {
                air_counters_for(tech_id)
            } else {
                Vec::new()
            },
        });
    }

    mods.truncate(8);
    mods
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armory_filters_match_the_bundled_catalog() {
        let patch = PatchData::bundled();
        for filter in UnitRoleFilter::ALL {
            let count = patch
                .units
                .values()
                .filter(|unit| filter.matches(unit))
                .count();
            assert!(count >= 3, "{} matched {count} units", filter.label());
        }
        assert!(!UnitRoleFilter::Chaff.matches(patch.unit("15").unwrap()));
    }

    #[test]
    fn fortress_weak_against_uses_the_curated_matrix() {
        let fortress = build_unit_detail("1", &[]).unwrap();
        for name in ["Melting Point", "Steel Ball"] {
            assert!(
                fortress
                    .weak_against
                    .iter()
                    .any(|(_, target)| target == name),
                "{name}"
            );
        }
    }

    #[test]
    fn arclight_matchups_respect_splash_damage_and_anti_air_tech() {
        let base = build_unit_detail("15", &[]).unwrap();
        assert_ne!(base.class_label, "Chaff");
        for name in ["Crawler", "Fang", "Mustang"] {
            assert!(
                base.strong_against.iter().any(|(_, target)| target == name),
                "{name}"
            );
        }
        assert!(
            base.weak_against
                .iter()
                .any(|(_, target)| target == "Abyss")
        );
        assert!(
            !base
                .strong_against
                .iter()
                .any(|(_, target)| target == "Wasp")
        );

        let upgraded = build_unit_detail("15", &["3115".to_owned()]).unwrap();
        assert!(
            upgraded
                .strong_against
                .iter()
                .any(|(_, target)| target == "Wasp")
        );
        assert!(
            !upgraded
                .weak_against
                .iter()
                .any(|(_, target)| target == "Wasp")
        );
    }

    #[test]
    fn titan_and_giant_classes_are_distinct() {
        let patch = PatchData::bundled();
        for (id, name, class) in [
            ("17", "War Factory", "Titan"),
            ("29", "Abyss", "Titan"),
            ("2002", "Mountain", "Titan"),
            ("2001", "Death Knell", "Titan"),
            ("1", "Fortress", "Giant"),
            ("3", "Vulcan", "Giant"),
            ("4", "Melting Point", "Giant"),
            ("11", "Overlord", "Giant"),
            ("23", "Sandworm", "Giant"),
            ("27", "Raiden", "Giant"),
        ] {
            let unit = patch.unit(id).unwrap();
            let detail = build_unit_detail(id, &[]).unwrap();
            assert_eq!(detail.name, name);
            assert_eq!(detail.class_label, class, "{name}");
            assert_eq!(
                UnitRoleFilter::Giant.matches(unit),
                class == "Giant",
                "{name}"
            );
            assert_eq!(
                UnitRoleFilter::Titan.matches(unit),
                class == "Titan",
                "{name}"
            );
        }
    }

    #[test]
    fn unit_detail_resolves_bundled_unit_with_techs() {
        let detail = build_unit_detail("16", &[]).unwrap();
        assert_eq!(detail.name, "Phoenix");
        assert_eq!(detail.class_label, "Air");
        assert!(!detail.techs.is_empty());
    }

    #[test]
    fn unit_modifications_recommend_answer_and_catalog_backed_mods() {
        // Sledgehammer: Armor-Piercing Bullets is the tech-answer table entry vs armor.
        let sledgehammer = build_unit_detail("13", &[]).unwrap();
        let ap = sledgehammer
            .mod_recommendations
            .iter()
            .find(|m| m.tech_name == "Armor-Piercing Bullets")
            .expect("AP Bullets recommended");
        assert_eq!(ap.tech_id.as_deref(), Some("10613"));
        assert!(ap.tags.iter().any(|tag| tag.contains("Armor")));

        // Fortress: Anti-Air Barrage from the catalog, naming air units it answers.
        let fortress = build_unit_detail("1", &[]).unwrap();
        let barrage = fortress
            .mod_recommendations
            .iter()
            .find(|m| m.tech_name == "Anti-Air Barrage")
            .expect("Anti-Air Barrage recommended");
        assert!(barrage.tags.iter().any(|tag| tag == "Anti-Air"));
        assert!(
            barrage.counters.iter().any(|name| name == "Wraith"),
            "{:?}",
            barrage.counters
        );

        // Every catalog unit gets at least one derived recommendation.
        for id in PatchData::bundled().units.keys() {
            let detail = build_unit_detail(id, &[]).unwrap();
            assert!(!detail.mod_recommendations.is_empty(), "unit {id}");
        }
    }
}
