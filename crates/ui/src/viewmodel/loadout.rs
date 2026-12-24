//! The hangar loadout: which techs a unit brings into a match.

use std::collections::BTreeMap;

use tb_domain::PatchData;

/// Player's Hangar Loadout: `unit_id -> equipped tech_ids` (at most [`MAX_EQUIPPED_TECHS`]).
pub type HangarLoadout = BTreeMap<String, Vec<String>>;

/// Number of techs a unit can carry into a match.
pub(crate) const MAX_EQUIPPED_TECHS: usize = 4;

/// Toggle `tech_id` on `unit_id`. Returns `true` if the loadout changed.
/// Adding is ignored once the unit already has [`MAX_EQUIPPED_TECHS`] techs.
pub(crate) fn toggle_loadout_tech(
    loadout: &mut HangarLoadout,
    unit_id: &str,
    tech_id: &str,
) -> bool {
    let techs = loadout.entry(unit_id.to_owned()).or_default();
    let changed = if let Some(pos) = techs.iter().position(|t| t == tech_id) {
        techs.remove(pos);
        true
    } else if techs.len() < MAX_EQUIPPED_TECHS {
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
    fn loadout_toggle_enforces_max_four() {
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
}
