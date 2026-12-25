//! Saved loadout against the techs equipped in the game, and taking the game's selection over.

use std::collections::BTreeSet;

use tb_domain::PatchData;
use tb_domain::live::LiveHangar;

use super::{HangarLoadout, LoadoutChange, loadout_changes, tech_slots};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnitComparisonVM {
    pub unit_id: String,
    /// Unlocked and ready to equip.
    pub equip: Vec<String>,
    /// To unlock first, then equip.
    pub unlock: Vec<String>,
    /// Equipped techs the saved loadout does not contain.
    pub take_out: Vec<String>,
    /// How many of `take_out` have to go to make room.
    pub take_out_count: usize,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct LoadoutComparisonVM {
    pub changes: Vec<UnitComparisonVM>,
    /// Units that carry every saved tech.
    pub matching: usize,
    /// Units with saved techs that the game did not report.
    pub unreported: Vec<String>,
    /// Catalog units the game reported that have no saved techs.
    pub without_saved: usize,
}

pub(crate) fn compare_loadouts(
    saved: &HangarLoadout,
    hangar: &LiveHangar,
    patch: &PatchData,
) -> LoadoutComparisonVM {
    let equipped = |unit_id: &str| {
        unit_id
            .parse()
            .ok()
            .and_then(|id: u32| hangar.equipped.get(&id))
    };
    let changes: Vec<_> = loadout_changes(saved, hangar)
        .into_iter()
        .map(|change: LoadoutChange| {
            let used = equipped(&change.unit_id).map_or(0, Vec::len);
            let take_out_count = (used + change.add.len())
                .saturating_sub(tech_slots(&change.unit_id))
                .min(change.remove.len());
            // Without any unlocked tech the log did not say what is unlocked.
            let (unlock, equip) = change
                .add
                .into_iter()
                .partition(|tech| !hangar.unlocked.is_empty() && change.locked.contains(tech));
            UnitComparisonVM {
                unit_id: change.unit_id,
                equip,
                unlock,
                take_out: change.remove,
                take_out_count,
            }
        })
        .collect();
    let with_techs = || saved.iter().filter(|(_, techs)| !techs.is_empty());
    let unreported: Vec<_> = with_techs()
        .filter(|(unit_id, _)| equipped(unit_id).is_none())
        .map(|(unit_id, _)| unit_id.clone())
        .collect();
    LoadoutComparisonVM {
        matching: with_techs().count() - unreported.len() - changes.len(),
        without_saved: hangar
            .equipped
            .keys()
            .map(ToString::to_string)
            .filter(|id| patch.unit(id).is_some() && saved.get(id).is_none_or(Vec::is_empty))
            .count(),
        changes,
        unreported,
    }
}

/// The saved loadout after taking over the game's selection.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct LoadoutTakeover {
    pub loadout: HangarLoadout,
    /// Units whose saved techs are lost.
    pub replaced: Vec<String>,
    /// Units without saved techs so far.
    pub added: Vec<String>,
    /// Equipped techs the catalog does not know. They are not saved, because the armory
    /// could not show or remove them.
    pub unknown_techs: usize,
}

impl LoadoutTakeover {
    pub(crate) fn changes_anything(&self) -> bool {
        !self.replaced.is_empty() || !self.added.is_empty()
    }
}

/// Take over every catalog unit the game reported, or only `only`. Other saved units stay.
pub(crate) fn take_over_loadout(
    saved: &HangarLoadout,
    hangar: &LiveHangar,
    only: Option<&str>,
    patch: &PatchData,
) -> LoadoutTakeover {
    let mut result = LoadoutTakeover {
        loadout: saved.clone(),
        ..LoadoutTakeover::default()
    };
    for (id, equipped) in &hangar.equipped {
        let unit_id = id.to_string();
        if patch.unit(&unit_id).is_none() || only.is_some_and(|only| only != unit_id) {
            continue;
        }
        let techs: Vec<String> = equipped
            .iter()
            .map(ToString::to_string)
            .filter(|tech| patch.tech(&unit_id, tech).is_some())
            .collect();
        result.unknown_techs += equipped.len() - techs.len();
        let before = saved.get(&unit_id).map_or(&[][..], Vec::as_slice);
        if before.iter().collect::<BTreeSet<_>>() == techs.iter().collect() {
            continue;
        }
        if before.is_empty() {
            result.added.push(unit_id.clone());
        } else {
            result.replaced.push(unit_id.clone());
        }
        if techs.is_empty() {
            result.loadout.remove(&unit_id);
        } else {
            result.loadout.insert(unit_id, techs);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn techs(ids: &[&str]) -> Vec<String> {
        ids.iter().map(ToString::to_string).collect()
    }

    /// Arclight, Phoenix with a tech the catalog does not know, War Factory, another game mode.
    fn hangar() -> LiveHangar {
        LiveHangar {
            equipped: BTreeMap::from([
                (15, vec![10215, 3115, 10815, 4515]),
                (16, vec![216, 999_999]),
                (17, vec![417]),
                (4001, vec![1]),
            ]),
            unlocked: [10215, 3115, 10815, 4515, 216, 417, 10915].into(),
        }
    }

    #[test]
    fn comparison_sorts_units_and_techs_by_what_to_do() {
        let saved = HangarLoadout::from([
            ("15".into(), techs(&["10215", "10915", "1815"])),
            ("16".into(), techs(&["216"])),
            ("30".into(), techs(&["1"])),
        ]);
        let comparison = compare_loadouts(&saved, &hangar(), PatchData::bundled());
        assert_eq!(
            comparison,
            LoadoutComparisonVM {
                changes: vec![UnitComparisonVM {
                    unit_id: "15".into(),
                    equip: techs(&["10915"]),
                    unlock: techs(&["1815"]),
                    take_out: techs(&["3115", "10815", "4515"]),
                    take_out_count: 2,
                }],
                matching: 1,
                unreported: techs(&["30"]),
                without_saved: 1,
            }
        );
    }

    #[test]
    fn nothing_counts_as_locked_when_the_game_reported_no_unlocks() {
        let hangar = LiveHangar {
            unlocked: BTreeSet::new(),
            ..hangar()
        };
        let saved = HangarLoadout::from([("17".into(), techs(&["3017"]))]);
        let comparison = compare_loadouts(&saved, &hangar, PatchData::bundled());
        assert_eq!(comparison.changes[0].equip, ["3017"]);
        assert!(comparison.changes[0].unlock.is_empty());
        assert_eq!(comparison.changes[0].take_out_count, 0);
    }

    #[test]
    fn takeover_names_replaced_units_and_keeps_unreported_ones() {
        let patch = PatchData::bundled();
        let saved = HangarLoadout::from([
            // Same techs in another order.
            ("15".into(), techs(&["4515", "3115", "10815", "10215"])),
            ("16".into(), techs(&["1616"])),
            ("30".into(), techs(&["1"])),
        ]);
        let takeover = take_over_loadout(&saved, &hangar(), None, patch);
        assert_eq!(takeover.replaced, ["16"]);
        assert_eq!(takeover.added, ["17"]);
        assert_eq!(takeover.unknown_techs, 1);
        assert_eq!(takeover.loadout["15"], saved["15"]);
        assert_eq!(takeover.loadout["16"], ["216"]);
        assert_eq!(takeover.loadout["30"], ["1"]);
        assert!(!takeover.loadout.contains_key("4001"));
        assert!(!take_over_loadout(&takeover.loadout, &hangar(), None, patch).changes_anything());

        let one = take_over_loadout(&saved, &hangar(), Some("17"), patch);
        assert_eq!(one.loadout["16"], ["1616"]);
        assert_eq!(one.added, ["17"]);
        assert!(one.replaced.is_empty());
    }

    #[test]
    fn takeover_reports_a_unit_the_game_has_without_techs_as_replaced() {
        let hangar = LiveHangar {
            equipped: BTreeMap::from([(16, vec![])]),
            ..LiveHangar::default()
        };
        let saved = HangarLoadout::from([("16".into(), techs(&["216"]))]);
        let takeover = take_over_loadout(&saved, &hangar, None, PatchData::bundled());
        assert_eq!(takeover.replaced, ["16"]);
        assert!(takeover.loadout.is_empty());
    }
}
