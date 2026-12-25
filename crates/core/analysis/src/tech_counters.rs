//! Tech-aware counters: tag the threats in an opponent's board from unit and tech IDs, then
//! rank responses that answer those mechanics.
//!
//! All rules are deterministic and use catalog IDs of the current build. Unknown unit and tech
//! IDs are ignored.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use tb_domain::{BoardUnit, PatchData, PlayerRoundState, Text, msg, text};

/// One mechanic the opponent's board relies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TechThreatTag {
    SwarmAndShields,
    AntiChaffSplash,
    MultiHitLowAtk,
    ArmorOrRegen,
    DebuffHeavy,
    HiddenAntiAir,
}

impl TechThreatTag {
    pub fn label(self) -> &'static str {
        match self {
            Self::SwarmAndShields => msg!("Swarm & shields"),
            Self::AntiChaffSplash => msg!("Anti-chaff splash"),
            Self::MultiHitLowAtk => msg!("Multi-hit, low attack"),
            Self::ArmorOrRegen => msg!("Armor or regen"),
            Self::DebuffHeavy => msg!("Debuff heavy"),
            Self::HiddenAntiAir => msg!("Hidden anti-air"),
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::SwarmAndShields => msg!("Many bodies or shields absorb single-target damage."),
            Self::AntiChaffSplash => msg!("Splash or burn damage clears cheap chaff."),
            Self::MultiHitLowAtk => {
                msg!("Many small hits per attack lose most damage to flat armor.")
            }
            Self::ArmorOrRegen => msg!("Armor, damage sharing or repair blunts sustained damage."),
            Self::DebuffHeavy => msg!("EMP, ignite, acid or degeneration effects weaken units."),
            Self::HiddenAntiAir => {
                msg!("Ground units that can buy anti-air tech threaten air units.")
            }
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CounterAction {
    #[default]
    Buy,
    OnBoardTech,
}

/// One suggested unit, optionally with a tech, and the threats it answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterRecommendation {
    pub unit_id: String,
    pub unit_name: String,
    /// Display name of the suggested tech.
    pub suggested_tech: Option<String>,
    #[serde(default)]
    pub action: CounterAction,
    pub tags: Vec<TechThreatTag>,
    pub reason: Text,
    pub pivot_warning: Option<Text>,
    /// Enemy squads carrying the answered threats, e.g. "Sledgehammer ×2".
    #[serde(default)]
    pub threat_units: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TechCounterReport {
    pub threats: Vec<TechThreatTag>,
    /// `(unit_id, note)` for units left out because the opponent punishes them.
    pub suppressed_units: Vec<(String, Text)>,
    pub recommendations: Vec<CounterRecommendation>,
}

pub const MAX_RECOMMENDATIONS: usize = 6;

const CRAWLER: &str = "10";
const MUSTANG: &str = "7";

const SWARM_UNITS: [&str; 2] = [CRAWLER, "6"];
const SHIELD_TECHS: [&str; 10] = [
    "209", "1001", "1014", "206", "216", "225", "227", "230", "102001", "493101",
];
/// Units whose base attack splashes (splash radius in the unit reference).
const SPLASH_UNITS: [&str; 8] = ["3", "12", "15", "18", "19", "20", "24", "28"];
const SPLASH_TECHS: [&str; 11] = [
    "406", "407", "411", "412", "417", "418", "424", "425", "812", "820", "1103",
];
const MULTI_HIT_UNITS: [&str; 4] = [MUSTANG, "20", "3", "22"];
const SUSTAIN_TECHS: [&str; 10] = [
    "5122", "5132", "503101", "613", "913", "920", "10321", "10102", "1107", "1102001",
];
const DEBUFF_TECHS: [&str; 21] = [
    "1802", "1106", "1806", "1812", "1813", "1814", "1815", "1816", "1826", "1827", "4531",
    "123101", "180530", "11020012", "180203", "180206", "180209", "180220", "2710", "180519",
    "180418",
];
/// Ground units without base anti-air, with the tech that gives them anti-air.
const HIDDEN_AA: [(&str, &str); 7] = [
    ("1", "1105"),
    ("15", "3115"),
    ("21", "110212"),
    ("23", "3123"),
    ("24", "3124"),
    ("32", "110322"),
    ("2002", "312002"),
];

/// A candidate answer: unit, optional tech ID, threat answered, priority weight and reason.
struct Answer {
    unit: &'static str,
    tech: Option<&'static str>,
    threat: TechThreatTag,
    weight: u32,
    reason: &'static str,
}

const ANSWERS: [Answer; 18] = [
    Answer {
        unit: "3",
        tech: Some("10603"),
        threat: TechThreatTag::SwarmAndShields,
        weight: 3,
        reason: msg!(
            "Sustained flame splash hits every body in a swarm and burns through shields."
        ),
    },
    Answer {
        unit: "20",
        tech: Some("820"),
        threat: TechThreatTag::SwarmAndShields,
        weight: 3,
        reason: msg!("Napalm leaves burning ground that clears massed small units."),
    },
    Answer {
        unit: "12",
        tech: Some("412"),
        threat: TechThreatTag::SwarmAndShields,
        weight: 2,
        reason: msg!("High-explosive missiles splash across clustered squads from range."),
    },
    Answer {
        unit: "18",
        tech: None,
        threat: TechThreatTag::SwarmAndShields,
        weight: 2,
        reason: msg!("Air splash reaches swarms that cannot shoot back at air."),
    },
    Answer {
        unit: MUSTANG,
        tech: Some("407"),
        threat: TechThreatTag::SwarmAndShields,
        weight: 2,
        reason: msg!("High-Explosive Ammo splashes rapid fire across ground and air swarms."),
    },
    Answer {
        unit: "26",
        tech: None,
        threat: TechThreatTag::SwarmAndShields,
        weight: 2,
        reason: msg!("Long-range splash that also hits air thins out swarms before they arrive."),
    },
    Answer {
        unit: "1",
        tech: Some("1105"),
        threat: TechThreatTag::SwarmAndShields,
        weight: 1,
        reason: msg!("Anti-Air Barrage turns heavy splash against massed air units."),
    },
    Answer {
        unit: "2",
        tech: None,
        threat: TechThreatTag::AntiChaffSplash,
        weight: 2,
        reason: msg!(
            "Few high-damage shots that reach air pick off splash units without feeding them chaff."
        ),
    },
    Answer {
        unit: "16",
        tech: None,
        threat: TechThreatTag::AntiChaffSplash,
        weight: 2,
        reason: msg!(
            "A single heavy air unit gives splash nothing to clear and snipes splash carriers."
        ),
    },
    Answer {
        unit: "5",
        tech: Some("3005"),
        threat: TechThreatTag::MultiHitLowAtk,
        weight: 3,
        reason: msg!("Flat armor subtracts from every hit, so many small hits deal little damage."),
    },
    Answer {
        unit: "13",
        tech: Some("3013"),
        threat: TechThreatTag::MultiHitLowAtk,
        weight: 2,
        reason: msg!(
            "Armor Enhancement shrugs off low per-hit damage while its heavy shots trade up."
        ),
    },
    Answer {
        unit: "11",
        tech: Some("3011"),
        threat: TechThreatTag::MultiHitLowAtk,
        weight: 2,
        reason: msg!("An armored air carrier ignores ground-only small-hit damage."),
    },
    Answer {
        unit: "15",
        tech: Some("10915"),
        threat: TechThreatTag::ArmorOrRegen,
        weight: 3,
        reason: msg!("Charged Shot lands one huge hit that armor barely reduces."),
    },
    Answer {
        unit: "13",
        tech: Some("10613"),
        threat: TechThreatTag::ArmorOrRegen,
        weight: 3,
        reason: msg!(
            "Armor-Piercing Bullets raise per-hit damage above the armor and repair rate."
        ),
    },
    Answer {
        unit: "4",
        tech: None,
        threat: TechThreatTag::ArmorOrRegen,
        weight: 2,
        reason: msg!("The ramping beam outpaces regeneration on a single tanky target."),
    },
    Answer {
        unit: CRAWLER,
        tech: None,
        threat: TechThreatTag::ArmorOrRegen,
        weight: 1,
        reason: msg!("Cheap chaff wastes slow, heavy shots from armored units."),
    },
    Answer {
        unit: "5",
        tech: Some("180305"),
        threat: TechThreatTag::DebuffHeavy,
        weight: 3,
        reason: msg!("Photon Coating protects a frontline that EMP and burn effects target first."),
    },
    Answer {
        unit: "17",
        tech: Some("180317"),
        threat: TechThreatTag::DebuffHeavy,
        weight: 2,
        reason: msg!("Photon Coating keeps the War Factory producing under debuff pressure."),
    },
];

/// Score taken from air recommendations while the opponent already fields anti-air tech.
const ACTIVE_AA_PENALTY: u32 = 1;

/// One tech-based answer for a unit, as shown in reference views (Armory).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModAnswerNote {
    /// Catalog tech ID, when the answer names a specific tech.
    pub tech_id: Option<String>,
    /// Threat tag label this answer addresses (e.g. "Armor or regen").
    pub threat_label: &'static str,
    pub reason: &'static str,
}

/// Recommended techs for one unit from the hardcoded answer table.
pub fn mod_answer_notes(unit_id: &str) -> Vec<ModAnswerNote> {
    ANSWERS
        .iter()
        .filter(|answer| answer.unit == unit_id)
        .map(|answer| ModAnswerNote {
            tech_id: answer.tech.map(ToOwned::to_owned),
            threat_label: answer.threat.label(),
            reason: answer.reason,
        })
        .collect()
}

fn has(ids: &[&str], id: &str) -> bool {
    ids.contains(&id)
}

/// Whether the answer can hit air, either by default or through its suggested tech.
fn answer_hits_air(answer: &Answer, patch: &PatchData) -> bool {
    patch.unit(answer.unit).is_some_and(|u| u.can_target_air)
        || answer
            .tech
            .and_then(|t| patch.tech(answer.unit, t))
            .is_some_and(|t| t.added_roles.iter().any(|r| r == "anti-air"))
}

/// Count only capabilities already deployed, including purchased tech.
fn squad_covers(
    unit: &BoardUnit,
    threat: TechThreatTag,
    air_only: bool,
    patch: &PatchData,
) -> bool {
    let id = unit.unit_id.as_str();
    let Some(catalog_unit) = patch.unit(id) else {
        return false;
    };
    if air_only {
        let hits_air = catalog_unit.can_target_air
            || unit.tech_ids.iter().any(|tech| {
                HIDDEN_AA.contains(&(id, tech.as_str()))
                    || patch
                        .tech(id, tech)
                        .is_some_and(|t| t.added_roles.iter().any(|role| role == "anti-air"))
            });
        if !hits_air {
            return false;
        }
        if threat == TechThreatTag::SwarmAndShields {
            return true;
        }
    } else if threat == TechThreatTag::SwarmAndShields
        && (has(&SPLASH_UNITS, id) || unit.tech_ids.iter().any(|tech| has(&SPLASH_TECHS, tech)))
    {
        return true;
    }
    ANSWERS.iter().any(|answer| {
        answer.threat == threat
            && answer.unit == id
            && answer
                .tech
                .is_none_or(|tech| unit.tech_ids.iter().any(|owned| owned == tech))
    })
}

/// Rank counters for the opponent's board given the player's deployed squads.
pub fn analyze_matchup_tech(
    own: &PlayerRoundState,
    opponent: &PlayerRoundState,
    patch: &PatchData,
) -> TechCounterReport {
    limit(analyze_tech(Some(own), opponent, patch))
}

/// [`analyze_matchup_tech`] without the [`MAX_RECOMMENDATIONS`] limit, for callers that
/// filter or reorder the recommendations before limiting them.
pub(crate) fn rank_matchup_tech(
    own: &PlayerRoundState,
    opponent: &PlayerRoundState,
    patch: &PatchData,
) -> TechCounterReport {
    analyze_tech(Some(own), opponent, patch)
}

fn limit(mut report: TechCounterReport) -> TechCounterReport {
    report.recommendations.truncate(MAX_RECOMMENDATIONS);
    report
}

/// Tag the opponent's board, suppress punished units and rank answers.
pub fn analyze_opponent_tech(opponent: &PlayerRoundState, patch: &PatchData) -> TechCounterReport {
    limit(analyze_tech(None, opponent, patch))
}

fn analyze_tech(
    own: Option<&PlayerRoundState>,
    opponent: &PlayerRoundState,
    patch: &PatchData,
) -> TechCounterReport {
    let mut threats = BTreeMap::<TechThreatTag, u32>::new();
    // Threat tag -> enemy unit name -> squads carrying that threat.
    let mut threat_unit_counts = BTreeMap::<TechThreatTag, BTreeMap<String, u32>>::new();
    // Threats triggered by at least one ground unit; the others come only from air units.
    let mut ground_threats = BTreeSet::new();
    let mut culling_mustang = false;
    // Enemy hidden anti-air: unit name -> (tech name, already bought).
    let mut hidden_aa: BTreeMap<String, (String, bool)> = BTreeMap::new();

    for unit in &opponent.units {
        let id = unit.unit_id.as_str();
        let techs: Vec<&str> = unit.tech_ids.iter().map(String::as_str).collect();
        let any = |set: &[&str]| techs.iter().any(|t| has(set, t));
        let is_air = patch.unit(id).is_some_and(|u| u.is_air);
        let mut tags = BTreeSet::new();

        if has(&SWARM_UNITS, id) || (id == "9" && techs.contains(&"209")) || any(&SHIELD_TECHS) {
            tags.insert(TechThreatTag::SwarmAndShields);
        }
        if has(&SPLASH_UNITS, id) || any(&SPLASH_TECHS) {
            tags.insert(TechThreatTag::AntiChaffSplash);
        }
        if has(&MULTI_HIT_UNITS, id) {
            tags.insert(TechThreatTag::MultiHitLowAtk);
        }
        if id == MUSTANG && techs.contains(&"407") && techs.contains(&"4607") {
            culling_mustang = true;
        }
        let armored = techs.iter().any(|t| {
            patch
                .tech(id, t)
                .and_then(|tech| tech.combat_modifier.as_ref())
                .is_some_and(|m| m.armor_per_level.is_some())
        });
        if armored || any(&SUSTAIN_TECHS) {
            tags.insert(TechThreatTag::ArmorOrRegen);
        }
        if any(&DEBUFF_TECHS) {
            tags.insert(TechThreatTag::DebuffHeavy);
        }
        let ground_only = patch
            .unit(id)
            .is_some_and(|u| !u.is_air && !u.can_target_air);
        if let Some((_, aa)) = HIDDEN_AA.iter().find(|(u, _)| *u == id)
            && ground_only
        {
            tags.insert(TechThreatTag::HiddenAntiAir);
            let unit_name = patch.unit(id).map_or(id, |u| u.name.as_str()).to_owned();
            let tech_name = patch
                .tech(id, aa)
                .map_or(*aa, |t| t.name.as_str())
                .to_owned();
            let entry = hidden_aa.entry(unit_name).or_insert((tech_name, false));
            entry.1 |= techs.contains(aa);
        }
        if !is_air {
            ground_threats.extend(tags.iter().copied());
        }
        let carrier_name = patch
            .unit(id)
            .map_or_else(|| id.to_owned(), |u| u.name.clone());
        for tag in tags {
            *threats.entry(tag).or_default() += 1;
            *threat_unit_counts
                .entry(tag)
                .or_default()
                .entry(carrier_name.clone())
                .or_default() += 1;
        }
    }

    let mut suppressed_units = Vec::new();
    if threats.contains_key(&TechThreatTag::AntiChaffSplash) || culling_mustang {
        let name = patch.unit(CRAWLER).map_or(CRAWLER, |u| u.name.as_str());
        let note = if culling_mustang {
            text!(
                "{} skipped: the opponent's Mustang with High-Explosive Ammo and Culling Rounds clears cheap chaff.",
                name
            )
        } else {
            text!(
                "{} skipped: the opponent's splash damage clears cheap chaff.",
                name
            )
        };
        suppressed_units.push((CRAWLER.to_owned(), note));
    }

    // Notes for hidden anti-air that is bought or still open, joined into one message.
    let list = |bought: bool| -> Option<Text> {
        hidden_aa
            .iter()
            .filter(|(_, (_, b))| *b == bought)
            .map(|(unit, (tech, _))| {
                if bought {
                    text!("{} has {}", unit, tech)
                } else {
                    text!("{} can unlock {}", unit, tech)
                }
            })
            .reduce(|a, b| Text::new("{}; {}", vec![a.into(), b.into()]))
    };
    let active = list(true).map(|units| text!("Active AA threat: {}.", units));
    let potential = list(false).map(|units| text!("AA pivot risk: next round {}.", units));
    let has_active_aa = active.is_some();
    let warning = active
        .into_iter()
        .chain(potential)
        .reduce(|a, b| Text::new("{} {}", vec![a.into(), b.into()]));

    let air_only =
        |threat| threat != TechThreatTag::DebuffHeavy && !ground_threats.contains(&threat);
    let covered: BTreeSet<_> = threats
        .keys()
        .copied()
        .filter(|&threat| {
            own.is_some_and(|player| {
                player
                    .units
                    .iter()
                    .filter(|unit| squad_covers(unit, threat, air_only(threat), patch))
                    .nth(1)
                    .is_some()
            })
        })
        .collect();

    // Merge answers per (unit, tech), keeping the strongest reason.
    struct Draft {
        score: u32,
        action: CounterAction,
        best: u32,
        reason: &'static str,
        tags: BTreeSet<TechThreatTag>,
        threat_units: BTreeSet<String>,
    }
    let mut drafts: BTreeMap<(&str, Option<&str>), Draft> = BTreeMap::new();
    for answer in &ANSWERS {
        // Defensive answers (Photon Coating) protect against the threat itself, so they
        // need not reach the threat's domain.
        let Some(&squad_count) = threats.get(&answer.threat) else {
            continue;
        };
        if patch.unit(answer.unit).is_none()
            || suppressed_units.iter().any(|(id, _)| id == answer.unit)
            || (air_only(answer.threat) && !answer_hits_air(answer, patch))
        {
            continue;
        }
        let mut action = CounterAction::Buy;
        let mut score = answer.weight;
        if let Some(player) = own {
            // Reserve half steps for covered threats, keeping them eligible at low weights.
            score *= squad_count * 2;
            if let Some(tech) = answer.tech {
                if patch.tech(answer.unit, tech).is_none() {
                    continue;
                }
                let mut deployed = player
                    .units
                    .iter()
                    .filter(|unit| unit.unit_id == answer.unit);
                if let Some(first) = deployed.next() {
                    if std::iter::once(first)
                        .chain(deployed)
                        .any(|unit| unit.tech_ids.iter().any(|owned| owned == tech))
                    {
                        continue;
                    }
                    action = CounterAction::OnBoardTech;
                    score *= 2;
                }
            }
            if action == CounterAction::Buy && covered.contains(&answer.threat) {
                score /= 2;
            }
        }
        let draft = drafts.entry((answer.unit, answer.tech)).or_insert(Draft {
            score: 0,
            action,
            best: 0,
            reason: "",
            tags: BTreeSet::new(),
            threat_units: BTreeSet::new(),
        });
        draft.score += score;
        draft.tags.insert(answer.threat);
        if let Some(carriers) = threat_unit_counts.get(&answer.threat) {
            let mut ranked: Vec<_> = carriers.iter().collect();
            ranked.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
            for (name, count) in ranked.into_iter().take(3) {
                draft.threat_units.insert(if *count > 1 {
                    format!("{name} ×{count}")
                } else {
                    name.clone()
                });
            }
        }
        if score > draft.best {
            draft.best = score;
            draft.reason = answer.reason;
        }
    }
    if has_active_aa {
        let penalty = ACTIVE_AA_PENALTY * if own.is_some() { 2 } else { 1 };
        for ((id, _), draft) in &mut drafts {
            if patch.unit(id).is_some_and(|u| u.is_air) {
                draft.score = draft.score.saturating_sub(penalty);
            }
        }
    }
    let mut ranked: Vec<_> = drafts.into_iter().filter(|(_, d)| d.score > 0).collect();
    ranked.sort_by(|(a_key, a), (b_key, b)| b.score.cmp(&a.score).then_with(|| a_key.cmp(b_key)));

    let recommendations = ranked
        .into_iter()
        .filter_map(|((id, tech), draft)| {
            let unit = patch.unit(id)?;
            Some(CounterRecommendation {
                unit_id: id.to_owned(),
                unit_name: unit.name.clone(),
                suggested_tech: tech.and_then(|t| unit.techs.get(t)).map(|t| t.name.clone()),
                action: draft.action,
                tags: draft.tags.into_iter().collect(),
                reason: Text::new(draft.reason, Vec::new()),
                pivot_warning: warning.clone().filter(|_| unit.is_air),
                threat_units: draft.threat_units.into_iter().collect(),
            })
        })
        .collect();

    TechCounterReport {
        threats: threats.into_keys().collect(),
        suppressed_units,
        recommendations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tb_domain::UnitStatus;

    fn unit(unit_id: &str, techs: &[&str]) -> BoardUnit {
        BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            instance_id: unit_id.into(),
            unit_id: unit_id.into(),
            level: 1,
            x: 0.0,
            y: 0.0,
            orientation: None,
            position_known: true,
            tech_ids: techs.iter().map(|t| (*t).to_owned()).collect(),
            item_id: None,
            status: UnitStatus::Existing,
        }
    }

    fn opponent(units: Vec<BoardUnit>) -> PlayerRoundState {
        PlayerRoundState {
            checkpoint: Default::default(),
            player_id: "b".into(),
            specialist_id: None,
            active_officer_ids: vec![],
            supply_spent: 0.0,
            checkpoint_supply: None,
            supply_available: None,
            estimated_army_value: 0.0,
            deployments_used: 0,
            reactor_hp: None,
            unlocked_units: vec![],
            active_spells: vec![],
            tower_upgrades: vec![],
            devices: vec![],
            units,
            removed_units: vec![],
            actions: vec![],
        }
    }

    fn rec<'a>(report: &'a TechCounterReport, id: &str) -> Option<&'a CounterRecommendation> {
        report.recommendations.iter().find(|r| r.unit_id == id)
    }

    #[test]
    fn deployed_unit_moves_its_tech_ahead_of_new_purchases() {
        let patch = PatchData::bundled();
        let enemy = opponent(vec![unit("13", &["3013"])]);
        let baseline = analyze_matchup_tech(&opponent(vec![]), &enemy, patch);
        assert_eq!(baseline.recommendations[0].unit_id, "13");
        assert_eq!(baseline.recommendations[0].action, CounterAction::Buy);

        let own = opponent(vec![unit("15", &[])]);
        let report = analyze_matchup_tech(&own, &enemy, patch);
        assert_eq!(report.recommendations[0].unit_id, "15");
        assert_eq!(report.recommendations[0].action, CounterAction::OnBoardTech);
        assert_eq!(
            report.recommendations[0].suggested_tech.as_deref(),
            Some("Charged Shot")
        );
    }

    #[test]
    fn purchased_tech_is_skipped_without_hiding_other_techs_for_the_unit() {
        let patch = PatchData::bundled();
        let enemy = opponent(vec![unit("13", &["3013"]), unit(MUSTANG, &[])]);
        let own = opponent(vec![unit("13", &["10613"]), unit("13", &[])]);
        let report = analyze_matchup_tech(&own, &enemy, patch);

        let sledgehammer: Vec<_> = report
            .recommendations
            .iter()
            .filter(|r| r.unit_id == "13")
            .collect();
        assert_eq!(sledgehammer.len(), 1);
        assert_eq!(
            sledgehammer[0].suggested_tech.as_deref(),
            Some("Armor Enhancement")
        );
        assert_eq!(sledgehammer[0].action, CounterAction::OnBoardTech);
    }

    #[test]
    fn existing_splash_coverage_prioritizes_unanswered_armor() {
        let patch = PatchData::bundled();
        let enemy = opponent(vec![
            unit(CRAWLER, &[]),
            unit(CRAWLER, &[]),
            unit("13", &["3013"]),
        ]);
        let one_splash = opponent(vec![unit("18", &[])]);
        let two_splash = opponent(vec![unit("18", &[]), unit("18", &[])]);

        let baseline = analyze_matchup_tech(&one_splash, &enemy, patch);
        assert_eq!(
            baseline.recommendations[0].tags,
            [TechThreatTag::SwarmAndShields]
        );
        let report = analyze_matchup_tech(&two_splash, &enemy, patch);
        assert_eq!(
            report.recommendations[0].tags,
            [TechThreatTag::ArmorOrRegen]
        );
    }

    #[test]
    fn deployed_anti_air_tech_counts_as_coverage_against_wasps() {
        let patch = PatchData::bundled();
        let enemy = opponent(vec![unit("6", &[]), unit("6", &[]), unit("13", &["3013"])]);
        let ground_only = opponent(vec![unit("1", &[]), unit("1", &[])]);
        let anti_air = opponent(vec![unit("1", &["1105"]), unit("1", &["1105"])]);

        let baseline = analyze_matchup_tech(&ground_only, &enemy, patch);
        assert_eq!(
            baseline.recommendations[0].tags,
            [TechThreatTag::SwarmAndShields]
        );
        let report = analyze_matchup_tech(&anti_air, &enemy, patch);
        assert_eq!(
            report.recommendations[0].tags,
            [TechThreatTag::ArmorOrRegen]
        );
    }

    #[test]
    fn threat_weight_tracks_squads_that_actually_carry_it() {
        let patch = PatchData::bundled();
        let own = opponent(vec![]);
        let mut enemy = opponent(vec![
            unit(CRAWLER, &[]),
            unit(CRAWLER, &[]),
            unit("13", &["3013"]),
        ]);
        enemy.units.extend((0..3).map(|_| unit("13", &[])));
        let report = analyze_matchup_tech(&own, &enemy, patch);
        assert_eq!(
            report.recommendations[0].tags,
            [TechThreatTag::SwarmAndShields]
        );

        for squad in &mut enemy.units[3..] {
            squad.tech_ids.push("3013".to_owned());
        }
        let report = analyze_matchup_tech(&own, &enemy, patch);
        assert_eq!(
            report.recommendations[0].tags,
            [TechThreatTag::ArmorOrRegen]
        );
    }

    #[test]
    fn mustang_he_culling_and_sabertooth() {
        let patch = PatchData::bundled();
        let board = opponent(vec![
            unit("7", &["407", "4607"]),
            unit("21", &[]),
            unit("99999", &["123456"]),
        ]);
        let report = analyze_opponent_tech(&board, patch);
        assert!(report.threats.contains(&TechThreatTag::MultiHitLowAtk));
        assert!(report.threats.contains(&TechThreatTag::AntiChaffSplash));
        assert!(report.threats.contains(&TechThreatTag::HiddenAntiAir));
        assert_eq!(report.suppressed_units.len(), 1);
        assert_eq!(report.suppressed_units[0].0, CRAWLER);
        assert!(
            report.suppressed_units[0]
                .1
                .to_string()
                .contains("Culling Rounds")
        );
        assert!(rec(&report, CRAWLER).is_none());

        let rhino = rec(&report, "5").unwrap();
        assert_eq!(rhino.suggested_tech.as_deref(), Some("Armor Enhancement"));
        assert!(rhino.pivot_warning.is_none());
        let overlord = rec(&report, "11").unwrap();
        let warning = overlord.pivot_warning.as_ref().unwrap().to_string();
        assert!(
            warning.starts_with("AA pivot risk:")
                && warning.contains("Sabertooth can unlock Anti-Air Missile"),
            "{warning}"
        );
    }

    #[test]
    fn active_aa_penalizes_air_and_warns() {
        let patch = PatchData::bundled();
        let report =
            analyze_opponent_tech(&opponent(vec![unit("6", &[]), unit("1", &["1105"])]), patch);
        let mustang = report
            .recommendations
            .iter()
            .position(|r| r.unit_id == MUSTANG)
            .unwrap();
        let wraith = report
            .recommendations
            .iter()
            .position(|r| r.unit_id == "18")
            .unwrap();
        assert!(
            mustang < wraith,
            "air answers rank below ground answers of equal weight"
        );
        let wraith = &report.recommendations[wraith];
        let warning = wraith.pivot_warning.as_ref().unwrap().to_string();
        assert!(
            warning.starts_with("Active AA threat: Fortress has Anti-Air Barrage"),
            "{warning}"
        );
    }

    #[test]
    fn armored_arclight_suppresses_crawler() {
        let patch = PatchData::bundled();
        let armor = patch.units["15"]
            .techs
            .iter()
            .find(|(_, t)| {
                t.combat_modifier
                    .as_ref()
                    .is_some_and(|m| m.armor_per_level.is_some())
            })
            .map(|(id, _)| id.as_str())
            .expect("Arclight has an armor tech");
        let report = analyze_opponent_tech(&opponent(vec![unit("15", &[armor])]), patch);
        assert!(report.threats.contains(&TechThreatTag::ArmorOrRegen));
        assert!(report.threats.contains(&TechThreatTag::AntiChaffSplash));
        assert_eq!(report.suppressed_units[0].0, CRAWLER);
        assert!(rec(&report, CRAWLER).is_none());
    }

    #[test]
    fn base_wraith_board_gets_anti_air_snipers() {
        let patch = PatchData::bundled();
        let report = analyze_opponent_tech(&opponent(vec![unit("18", &[])]), patch);
        assert_eq!(report.threats, vec![TechThreatTag::AntiChaffSplash]);
        let ids: Vec<&str> = report
            .recommendations
            .iter()
            .map(|r| r.unit_id.as_str())
            .collect();
        assert_eq!(ids, ["16", "2"]);
    }

    #[test]
    fn wasp_board_gets_only_anti_air_answers() {
        let patch = PatchData::bundled();
        let report = analyze_opponent_tech(&opponent(vec![unit("6", &[])]), patch);
        assert_eq!(report.threats, vec![TechThreatTag::SwarmAndShields]);
        let ids: Vec<&str> = report
            .recommendations
            .iter()
            .map(|r| r.unit_id.as_str())
            .collect();
        for id in ["3", "20", "12"] {
            assert!(!ids.contains(&id), "{ids:?}");
        }
        for id in [MUSTANG, "18", "26", "1"] {
            assert!(ids.contains(&id), "{ids:?}");
        }
        assert_eq!(
            rec(&report, "1").unwrap().suggested_tech.as_deref(),
            Some("Anti-Air Barrage")
        );
    }

    #[test]
    fn same_unit_with_different_techs_ranks_separately() {
        let patch = PatchData::bundled();
        let report = analyze_opponent_tech(
            &opponent(vec![unit("7", &[]), unit("31", &["4531"])]),
            patch,
        );
        let rhino: Vec<_> = report
            .recommendations
            .iter()
            .filter(|r| r.unit_id == "5")
            .map(|r| r.suggested_tech.as_deref())
            .collect();
        assert_eq!(rhino, [Some("Photon Coating"), Some("Armor Enhancement")]);
    }

    #[test]
    fn sledgehammer_link_regen_and_armor() {
        let patch = PatchData::bundled();
        let report = analyze_opponent_tech(&opponent(vec![unit("13", &["613", "3013"])]), patch);
        assert_eq!(report.threats, vec![TechThreatTag::ArmorOrRegen]);
        assert!(report.suppressed_units.is_empty());
        let ids: Vec<&str> = report
            .recommendations
            .iter()
            .map(|r| r.unit_id.as_str())
            .collect();
        assert_eq!(ids, ["13", "15", "4", CRAWLER]);
        assert_eq!(
            rec(&report, "15").unwrap().suggested_tech.as_deref(),
            Some("Charged Shot")
        );
    }

    #[test]
    fn debuff_heavy_recommends_photon_coating() {
        let patch = PatchData::bundled();
        let report = analyze_opponent_tech(&opponent(vec![unit("31", &["4531"])]), patch);
        assert_eq!(report.threats, vec![TechThreatTag::DebuffHeavy]);
        let techs: Vec<_> = report
            .recommendations
            .iter()
            .map(|r| (r.unit_id.as_str(), r.suggested_tech.as_deref()))
            .collect();
        assert_eq!(
            techs,
            [
                ("5", Some("Photon Coating")),
                ("17", Some("Photon Coating"))
            ]
        );
    }

    #[test]
    fn air_debuff_still_recommends_photon_coating() {
        let patch = PatchData::bundled();
        let report = analyze_opponent_tech(&opponent(vec![unit("16", &["1816"])]), patch);
        assert!(report.threats.contains(&TechThreatTag::DebuffHeavy));
        for id in ["5", "17"] {
            assert_eq!(
                rec(&report, id).and_then(|r| r.suggested_tech.as_deref()),
                Some("Photon Coating"),
                "unit {id}"
            );
        }
    }

    #[test]
    fn real_replay_fixture_deterministic() {
        let patch = PatchData::bundled();
        let path = format!(
            "{}/../../../fixtures/replays/ranked-2379.grbr",
            env!("CARGO_MANIFEST_DIR")
        );
        let snapshot =
            tb_grbr::parse_replay(&std::fs::read(path).unwrap(), "ranked", Some(patch)).unwrap();
        let opponent = &snapshot.meta.players[1].id;
        let mut any_threat = false;
        for round in &snapshot.rounds {
            let state = &round.players[opponent];
            let first = analyze_opponent_tech(state, patch);
            assert_eq!(analyze_opponent_tech(state, patch), first);
            assert!(first.recommendations.len() <= MAX_RECOMMENDATIONS);
            let json = serde_json::to_string(&first).unwrap();
            assert_eq!(
                serde_json::from_str::<TechCounterReport>(&json).unwrap(),
                first
            );
            any_threat |= !first.threats.is_empty();
        }
        assert!(any_threat);
    }
}
