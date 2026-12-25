//! What a shared loadout changes in the saved one.

use tb_domain::PatchData;

use super::loadout::{HangarLoadout, tech_slots};
use super::loadout_code::SharedLoadout;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedLoadoutPreview {
    /// Units whose techs differ, in unit ID order.
    pub changes: Vec<SharedUnitChange>,
    /// Number of shared units that already have the same techs.
    pub unchanged: usize,
    /// Units and techs that this version's catalog does not have.
    pub unknown: Vec<String>,
    /// Units with more techs than slots. They keep their saved techs.
    pub over_slots: Vec<String>,
    /// The saved loadout with the changes. Units without a change keep their techs.
    pub result: HangarLoadout,
}

/// Names of the techs that differ on one unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedUnitChange {
    pub unit_id: String,
    pub unit: String,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

pub(crate) fn preview_shared_loadout(
    shared: &SharedLoadout,
    saved: &HangarLoadout,
    patch: &PatchData,
) -> SharedLoadoutPreview {
    let mut preview = SharedLoadoutPreview {
        changes: Vec::new(),
        unchanged: 0,
        unknown: Vec::new(),
        over_slots: Vec::new(),
        result: saved.clone(),
    };
    for (unit_id, techs) in shared {
        let unit_id = unit_id.to_string();
        let Some(unit) = patch.unit(&unit_id) else {
            preview.unknown.push(format!("#{unit_id}"));
            continue;
        };
        let (known, unknown): (Vec<String>, Vec<String>) = techs
            .iter()
            .map(ToString::to_string)
            .partition(|tech| unit.techs.contains_key(tech));
        preview
            .unknown
            .extend(unknown.iter().map(|tech| format!("{} #{tech}", unit.name)));
        if known.is_empty() {
            continue;
        }
        if known.len() > tech_slots(&unit_id) {
            preview.over_slots.push(unit.name.clone());
            continue;
        }
        let current = saved.get(&unit_id).map_or(&[][..], Vec::as_slice);
        let missing_from = |techs: &[String], other: &[String]| -> Vec<String> {
            techs
                .iter()
                .filter(|tech| !other.contains(tech))
                .map(|tech| {
                    unit.techs
                        .get(tech)
                        .map_or_else(|| format!("#{tech}"), |tech| tech.name.clone())
                })
                .collect()
        };
        let add = missing_from(&known, current);
        let remove = missing_from(current, &known);
        if add.is_empty() && remove.is_empty() {
            preview.unchanged += 1;
            continue;
        }
        preview.changes.push(SharedUnitChange {
            unit_id: unit_id.clone(),
            unit: unit.name.clone(),
            add,
            remove,
        });
        preview.result.insert(unit_id, known);
    }
    preview
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(units: &[(&str, &[&str])]) -> HangarLoadout {
        units
            .iter()
            .map(|(unit, techs)| {
                let techs = techs.iter().map(ToString::to_string).collect();
                ((*unit).to_owned(), techs)
            })
            .collect()
    }

    #[test]
    fn preview_lists_changes_and_keeps_other_units() {
        let saved = saved(&[
            ("1", &["1001", "701"]),
            ("2", &["702"]),
            ("3", &["1103", "9999"]),
        ]);
        let shared = SharedLoadout::from([
            (1, [701, 1001].into()),
            (3, [1103, 1203].into()),
            (4, [304].into()),
        ]);
        let preview = preview_shared_loadout(&shared, &saved, PatchData::bundled());
        let name = |unit: &str, tech: &str| {
            let tech = PatchData::bundled().tech(unit, tech).unwrap();
            vec![tech.name.clone()]
        };
        assert_eq!(
            preview.changes,
            [
                SharedUnitChange {
                    unit_id: "3".into(),
                    unit: "Vulcan".into(),
                    add: name("3", "1203"),
                    remove: vec!["#9999".into()],
                },
                SharedUnitChange {
                    unit_id: "4".into(),
                    unit: "Melting Point".into(),
                    add: name("4", "304"),
                    remove: vec![],
                },
            ]
        );
        assert_eq!(preview.unchanged, 1);
        assert_eq!(
            preview.result,
            self::saved(&[
                ("1", &["1001", "701"]),
                ("2", &["702"]),
                ("3", &["1103", "1203"]),
                ("4", &["304"]),
            ])
        );
    }

    #[test]
    fn unknown_ids_and_too_many_techs_never_reach_the_saved_loadout() {
        let saved = saved(&[("1", &["701"]), ("2", &["702"])]);
        let shared = SharedLoadout::from([
            (1, [701, 1001, 1105, 1201, 3001].into()),
            (2, [9999].into()),
            (3, [1103, 9999].into()),
            (99, [1].into()),
        ]);
        let preview = preview_shared_loadout(&shared, &saved, PatchData::bundled());
        assert_eq!(preview.unknown, ["Marksman #9999", "Vulcan #9999", "#99"]);
        assert_eq!(preview.over_slots, ["Fortress"]);
        assert_eq!(preview.changes.len(), 1);
        assert_eq!(
            preview.result,
            self::saved(&[("1", &["701"]), ("2", &["702"]), ("3", &["1103"])])
        );
    }
}
