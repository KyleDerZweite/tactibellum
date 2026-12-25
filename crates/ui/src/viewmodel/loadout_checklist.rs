//! Progress of changing the equipped techs in the game, unit by unit.

use tb_domain::PatchData;
use tb_domain::live::LiveHangar;

use super::loadout::{HangarLoadout, LoadoutChange, loadout_changes, tech_slots};
use crate::tr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChecklistItem {
    pub unit_id: String,
    pub name: String,
    /// What is left to change. `None` once the unit carries every wanted tech.
    pub swap: Option<TechSwap>,
}

/// The change one unit still needs, with tech names ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TechSwap {
    /// Equipped techs that are not wanted.
    pub take_out: Vec<String>,
    /// How many of `take_out` have to go. Less than all of them when the loadout leaves slots open.
    pub take_out_count: usize,
    pub equip: Vec<TechToEquip>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TechToEquip {
    pub name: String,
    pub locked: bool,
}

/// Bring the units of a running checklist up to date. Units stay listed once they are done.
///
/// The checklist follows the saved loadout: a unit that differs later is appended, and a unit
/// that left the loadout, or that the game no longer reports, is dropped.
pub(crate) fn track_units(units: &mut Vec<String>, wanted: &HangarLoadout, hangar: &LiveHangar) {
    units.retain(|unit| wanted.contains_key(unit) && is_reported(hangar, unit));
    for change in loadout_changes(wanted, hangar) {
        if !units.contains(&change.unit_id) {
            units.push(change.unit_id);
        }
    }
}

pub(crate) fn checklist_items(
    units: &[String],
    wanted: &HangarLoadout,
    hangar: &LiveHangar,
) -> Vec<ChecklistItem> {
    let changes = loadout_changes(wanted, hangar);
    units
        .iter()
        .map(|unit| ChecklistItem {
            unit_id: unit.clone(),
            name: unit_name(unit),
            swap: changes
                .iter()
                .find(|change| change.unit_id == *unit)
                .map(|change| tech_swap(change, hangar)),
        })
        .collect()
}

/// Names of the units in the loadout that the game did not report.
pub(crate) fn unreported_units(wanted: &HangarLoadout, hangar: &LiveHangar) -> Vec<String> {
    wanted
        .keys()
        .filter(|unit| !is_reported(hangar, unit))
        .map(|unit| unit_name(unit))
        .collect()
}

pub(crate) fn done_count(items: &[ChecklistItem]) -> usize {
    items.iter().filter(|item| item.swap.is_none()).count()
}

/// What to tell screen readers when the list changes from `before` to `after`.
pub(crate) fn checklist_announcement(
    before: &[ChecklistItem],
    after: &[ChecklistItem],
) -> Option<String> {
    let was_done = |item: &ChecklistItem| {
        before
            .iter()
            .find(|old| old.unit_id == item.unit_id)
            .map(|old| old.swap.is_none())
    };
    let names = |items: Vec<&ChecklistItem>| {
        items
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let finished = names(
        after
            .iter()
            .filter(|item| item.swap.is_none() && was_done(item) == Some(false))
            .collect(),
    );
    let reopened = names(
        after
            .iter()
            .filter(|item| item.swap.is_some() && was_done(item) != Some(false))
            .collect(),
    );

    let mut parts = Vec::new();
    if !finished.is_empty() {
        parts.push(tr!("Done: {}.", finished));
    }
    if !reopened.is_empty() {
        parts.push(tr!("Open again: {}.", reopened));
    }
    if parts.is_empty() {
        return None;
    }
    let done = done_count(after);
    parts.push(if done == after.len() {
        tr!("All done. Your techs in the game match your loadout.").to_owned()
    } else {
        tr!("{} of {} units done.", done, after.len())
    });
    Some(parts.join(" "))
}

fn is_reported(hangar: &LiveHangar, unit: &str) -> bool {
    unit.parse()
        .is_ok_and(|id: u32| hangar.equipped.contains_key(&id))
}

fn tech_swap(change: &LoadoutChange, hangar: &LiveHangar) -> TechSwap {
    let equipped = change
        .unit_id
        .parse::<u32>()
        .ok()
        .and_then(|id| hangar.equipped.get(&id))
        .map_or(0, Vec::len);
    let excess = (equipped + change.add.len()).saturating_sub(tech_slots(&change.unit_id));
    TechSwap {
        take_out: change
            .remove
            .iter()
            .map(|tech| tech_name(&change.unit_id, tech))
            .collect(),
        take_out_count: excess.min(change.remove.len()),
        equip: change
            .add
            .iter()
            .map(|tech| TechToEquip {
                name: tech_name(&change.unit_id, tech),
                locked: change.locked.contains(tech),
            })
            .collect(),
    }
}

fn unit_name(unit: &str) -> String {
    PatchData::bundled()
        .unit(unit)
        .map_or_else(|| format!("#{unit}"), |unit| unit.name.clone())
}

fn tech_name(unit: &str, tech: &str) -> String {
    PatchData::bundled()
        .tech(unit, tech)
        .map_or_else(|| format!("#{tech}"), |tech| tech.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loadout(units: &[(&str, &[&str])]) -> HangarLoadout {
        units
            .iter()
            .map(|(unit, techs)| {
                (
                    (*unit).to_owned(),
                    techs.iter().map(ToString::to_string).collect(),
                )
            })
            .collect()
    }

    /// Arclight and Crawler with four equipped techs each. Charged Shot is still locked.
    fn hangar() -> LiveHangar {
        LiveHangar {
            equipped: [
                (10, vec![2610, 2710, 3510, 10510]),
                (15, vec![1815, 3015, 3115, 4515]),
            ]
            .into(),
            unlocked: [
                2610, 2710, 3510, 10510, 10710, 1815, 3015, 3115, 4515, 10215,
            ]
            .into(),
        }
    }

    fn wanted() -> HangarLoadout {
        loadout(&[
            ("10", &["2610", "2710", "3510", "10710"]),
            ("15", &["1815", "3015", "10215", "10915"]),
        ])
    }

    fn start(wanted: &HangarLoadout, hangar: &LiveHangar) -> Vec<String> {
        let mut units = Vec::new();
        track_units(&mut units, wanted, hangar);
        units
    }

    #[test]
    fn an_item_names_the_techs_to_swap_and_unlock() {
        let items = checklist_items(&start(&wanted(), &hangar()), &wanted(), &hangar());
        assert_eq!(done_count(&items), 0);
        assert_eq!(items[1].name, "Arclight");
        assert_eq!(
            items[1].swap,
            Some(TechSwap {
                take_out: vec!["Anti-Aircraft Ammunition".into(), "Shockwave".into()],
                take_out_count: 2,
                equip: vec![
                    TechToEquip {
                        name: "Range Enhancement".into(),
                        locked: false,
                    },
                    TechToEquip {
                        name: "Charged Shot".into(),
                        locked: true,
                    },
                ],
            })
        );
    }

    #[test]
    fn a_partial_loadout_only_needs_as_many_free_slots_as_new_techs() {
        let wanted = loadout(&[("10", &["10710"])]);
        let items = checklist_items(&start(&wanted, &hangar()), &wanted, &hangar());
        let swap = items[0].swap.as_ref().unwrap();
        assert_eq!((swap.take_out.len(), swap.take_out_count), (4, 1));

        let mut roomy = hangar();
        roomy.equipped.insert(10, vec![2610]);
        let items = checklist_items(&start(&wanted, &roomy), &wanted, &roomy);
        let swap = items[0].swap.as_ref().unwrap();
        assert_eq!((swap.take_out.len(), swap.take_out_count), (0, 0));
    }

    #[test]
    fn finished_units_stay_listed_and_open_again_when_reverted() {
        let (wanted, mut hangar) = (wanted(), hangar());
        let mut units = start(&wanted, &hangar);
        let mut step = |hangar: &LiveHangar| {
            track_units(&mut units, &wanted, hangar);
            checklist_items(&units, &wanted, hangar)
        };
        let started = step(&hangar);

        let before = hangar.equipped.insert(10, vec![10710, 3510, 2710, 2610]);
        let confirmed = step(&hangar);
        assert_eq!((done_count(&confirmed), confirmed.len()), (1, 2));
        assert_eq!(
            checklist_announcement(&started, &confirmed).unwrap(),
            "Done: Crawler. 1 of 2 units done."
        );
        assert_eq!(checklist_announcement(&confirmed, &confirmed), None);

        hangar.equipped.insert(10, before.unwrap());
        let reverted = step(&hangar);
        assert_eq!(reverted, started);
        assert_eq!(
            checklist_announcement(&confirmed, &reverted).unwrap(),
            "Open again: Crawler. 0 of 2 units done."
        );

        hangar.equipped.insert(10, vec![2610, 2710, 3510, 10710]);
        hangar.equipped.insert(15, vec![1815, 3015, 10215, 10915]);
        let all = step(&hangar);
        assert_eq!(done_count(&all), all.len());
        assert_eq!(
            checklist_announcement(&reverted, &all).unwrap(),
            "Done: Crawler, Arclight. All done. Your techs in the game match your loadout."
        );
    }

    #[test]
    fn unlocking_a_tech_only_clears_its_mark() {
        let (wanted, mut hangar) = (wanted(), hangar());
        let units = start(&wanted, &hangar);
        let before = checklist_items(&units, &wanted, &hangar);
        hangar.unlocked.insert(10915);
        let after = checklist_items(&units, &wanted, &hangar);
        assert!(
            after[1]
                .swap
                .as_ref()
                .unwrap()
                .equip
                .iter()
                .all(|t| !t.locked)
        );
        assert_eq!(checklist_announcement(&before, &after), None);
    }

    #[test]
    fn the_checklist_follows_an_edited_loadout() {
        let hangar = hangar();
        let mut wanted = loadout(&[("15", &["10215"])]);
        let mut units = start(&wanted, &hangar);
        assert_eq!(units, ["15"]);

        wanted.insert("10".into(), vec!["10710".into()]);
        track_units(&mut units, &wanted, &hangar);
        assert_eq!(units, ["15", "10"]);

        wanted.insert("15".into(), vec!["1815".into()]);
        track_units(&mut units, &wanted, &hangar);
        assert_eq!(units, ["15", "10"]);
        assert_eq!(done_count(&checklist_items(&units, &wanted, &hangar)), 1);

        wanted.remove("10");
        track_units(&mut units, &wanted, &hangar);
        assert_eq!(units, ["15"]);
    }

    #[test]
    fn a_unit_missing_from_the_game_is_never_done() {
        let mut wanted = wanted();
        wanted.insert("16".into(), vec!["216".into()]);
        let mut hangar = hangar();
        let mut units = start(&wanted, &hangar);
        assert_eq!(units, ["10", "15"]);
        assert_eq!(unreported_units(&wanted, &hangar), ["Phoenix"]);

        hangar.equipped.remove(&15);
        track_units(&mut units, &wanted, &hangar);
        assert_eq!(units, ["10"]);
    }
}
