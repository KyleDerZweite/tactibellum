//! The hangar loadout: which techs a unit brings into a match.

use std::collections::BTreeMap;

use tb_domain::PatchData;
use tb_domain::live::LiveHangar;

/// Player's Hangar Loadout: `unit_id -> equipped tech_ids` (at most [`tech_slots`]).
pub type HangarLoadout = BTreeMap<String, Vec<String>>;

/// Number of techs a unit can carry into a match.
pub(crate) fn tech_slots(unit_id: &str) -> usize {
    match unit_id {
        // War Factory, Abyss, Death Knell and Mountain, as equipped in build 2409.
        "17" | "29" | "2001" | "2002" => 6,
        _ => 4,
    }
}

/// Toggle `tech_id` on `unit_id`. Returns `true` if the loadout changed.
/// Adding is ignored once the unit has no free slot.
pub(crate) fn toggle_loadout_tech(
    loadout: &mut HangarLoadout,
    unit_id: &str,
    tech_id: &str,
) -> bool {
    let techs = loadout.entry(unit_id.to_owned()).or_default();
    let changed = if let Some(pos) = techs.iter().position(|t| t == tech_id) {
        techs.remove(pos);
        true
    } else if techs.len() < tech_slots(unit_id) {
        techs.push(tech_id.to_owned());
        true
    } else {
        false
    };
    if techs.is_empty() {
        loadout.remove(unit_id);
    }
    changed
}

/// What has to change in the game so that a unit carries the wanted techs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoadoutChange {
    pub unit_id: String,
    /// Wanted but not equipped.
    pub add: Vec<String>,
    /// Equipped but not wanted. Empty while the unit still has room for every tech in `add`.
    pub remove: Vec<String>,
    /// The part of `add` that the player has to unlock first.
    pub locked: Vec<String>,
}

/// Units of `wanted` whose techs differ from the game, in unit ID order. The order of the techs
/// does not matter. Units the game did not report are left out.
pub(crate) fn loadout_changes(wanted: &HangarLoadout, hangar: &LiveHangar) -> Vec<LoadoutChange> {
    let mut changes: Vec<_> = wanted
        .iter()
        .filter_map(|(unit_id, wanted)| {
            let id = unit_id.parse::<u32>().ok()?;
            let equipped: Vec<String> = hangar
                .equipped
                .get(&id)?
                .iter()
                .map(ToString::to_string)
                .collect();
            let add: Vec<String> = wanted
                .iter()
                .filter(|tech| !equipped.contains(tech))
                .cloned()
                .collect();
            if add.is_empty() {
                return None;
            }
            let remove = if equipped.len() + add.len() <= tech_slots(unit_id) {
                Vec::new()
            } else {
                equipped
                    .into_iter()
                    .filter(|tech| !wanted.contains(tech))
                    .collect()
            };
            let locked = add
                .iter()
                // Without any unlocked tech the log did not say what is unlocked.
                .filter(|tech| {
                    !hangar.unlocked.is_empty()
                        && tech
                            .parse()
                            .is_ok_and(|tech| !hangar.unlocked.contains(&tech))
                })
                .cloned()
                .collect();
            Some((
                id,
                LoadoutChange {
                    unit_id: unit_id.clone(),
                    add,
                    remove,
                    locked,
                },
            ))
        })
        .collect();
    changes.sort_by_key(|(id, _)| *id);
    changes.into_iter().map(|(_, change)| change).collect()
}

/// Whether the tech named `tech_name` may be recommended for `unit_id`.
/// Units without a configured loadout allow every tech.
pub(crate) fn is_tech_allowed(
    loadout: &HangarLoadout,
    unit_id: &str,
    tech_name: &str,
    patch: &PatchData,
) -> bool {
    match loadout.get(unit_id) {
        None => true,
        Some(equipped) if equipped.is_empty() => true,
        Some(equipped) => equipped.iter().any(|id| {
            id == tech_name || patch.tech(unit_id, id).is_some_and(|t| t.name == tech_name)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loadout_toggle_enforces_the_slots_of_the_unit() {
        let mut loadout = HangarLoadout::new();
        for t in ["a", "b", "c", "d"] {
            assert!(toggle_loadout_tech(&mut loadout, "16", t));
        }
        assert!(!toggle_loadout_tech(&mut loadout, "16", "e"));
        assert_eq!(loadout["16"], vec!["a", "b", "c", "d"]);
        assert!(toggle_loadout_tech(&mut loadout, "16", "b"));
        assert_eq!(loadout["16"], vec!["a", "c", "d"]);
        for t in ["a", "c", "d"] {
            assert!(toggle_loadout_tech(&mut loadout, "16", t));
        }
        assert!(!loadout.contains_key("16"));
        for t in ["a", "b", "c", "d", "e", "f"] {
            assert!(toggle_loadout_tech(&mut loadout, "17", t));
        }
        assert!(!toggle_loadout_tech(&mut loadout, "17", "g"));
    }

    #[test]
    fn tech_allowed_is_open_by_default_and_filtered_when_configured() {
        let patch = PatchData::bundled();
        let (unit_id, unit) = patch
            .units
            .iter()
            .find(|(_, u)| u.techs.len() >= 2)
            .unwrap();
        let mut techs = unit.techs.iter();
        let (equipped_id, equipped) = techs.next().unwrap();
        let (_, other) = techs.find(|(_, t)| t.name != equipped.name).unwrap();

        let mut loadout = HangarLoadout::new();
        assert!(is_tech_allowed(&loadout, unit_id, &other.name, patch));
        loadout.insert(unit_id.clone(), vec![]);
        assert!(is_tech_allowed(&loadout, unit_id, &other.name, patch));

        toggle_loadout_tech(&mut loadout, unit_id, equipped_id);
        assert!(is_tech_allowed(&loadout, unit_id, &equipped.name, patch));
        assert!(!is_tech_allowed(&loadout, unit_id, &other.name, patch));
    }

    #[test]
    fn changes_list_only_units_with_a_missing_tech() {
        let techs = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
        let hangar = LiveHangar {
            equipped: BTreeMap::from([(15, vec![1, 2, 3, 4]), (16, vec![5]), (30, vec![8, 9])]),
            unlocked: [1, 2, 3, 4, 5, 6].into(),
        };
        let wanted = HangarLoadout::from([
            ("15".into(), techs(&["4", "3", "6", "7"])),
            ("16".into(), techs(&["6"])),
            ("30".into(), techs(&["9"])),
            ("99".into(), techs(&["1"])),
        ]);
        assert_eq!(
            loadout_changes(&wanted, &hangar),
            [
                LoadoutChange {
                    unit_id: "15".into(),
                    add: techs(&["6", "7"]),
                    remove: techs(&["1", "2"]),
                    locked: techs(&["7"]),
                },
                LoadoutChange {
                    unit_id: "16".into(),
                    add: techs(&["6"]),
                    remove: vec![],
                    locked: vec![],
                },
            ]
        );
    }
}
