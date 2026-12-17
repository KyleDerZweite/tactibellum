use std::collections::BTreeMap;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_domain::PatchData;

/// Display names shared by all views for the lifetime of the app.
#[derive(Clone, Copy, Debug)]
pub struct PlayerNames {
    enabled: Signal<bool>,
    aliases: StoredValue<UnitAliases>,
}

impl PlayerNames {
    pub fn new(enabled: Signal<bool>) -> Self {
        Self {
            enabled,
            aliases: StoredValue::new(UnitAliases::new(|count| {
                (web_sys::js_sys::Math::random() * count as f64) as usize
            })),
        }
    }

    pub fn display(self, name: &str) -> String {
        if self.enabled.get() {
            self.aliases
                .try_update_value(|aliases| aliases.for_name(name))
                .expect("player aliases belong to the app")
        } else {
            name.to_owned()
        }
    }
}

#[derive(Debug)]
struct UnitAliases {
    units: Vec<String>,
    by_name: BTreeMap<String, String>,
}

impl UnitAliases {
    fn new(mut random_index: impl FnMut(usize) -> usize) -> Self {
        let mut units: Vec<_> = PatchData::bundled()
            .units
            .values()
            .map(|unit| unit.name.clone())
            .collect();
        for count in (2..=units.len()).rev() {
            units.swap(count - 1, random_index(count));
        }
        Self {
            units,
            by_name: BTreeMap::new(),
        }
    }

    fn for_name(&mut self, name: &str) -> String {
        // The filename fallback can differ from the loaded replay in case or spacing.
        let key = name.trim().to_lowercase();
        let index = self.by_name.len();
        self.by_name
            .entry(key.clone())
            .or_insert_with(|| {
                let unit = &self.units[index % self.units.len()];
                let cycle = index / self.units.len() + 1;
                if cycle == 1 && unit.to_lowercase() != key {
                    unit.clone()
                } else {
                    format!("{unit} {cycle}")
                }
            })
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewmodel::{MatchSummaryVM, build_board_units, resolve_own_player_index};

    #[test]
    fn aliases_are_catalog_units_stable_across_name_variants_and_distinct() {
        let mut aliases = UnitAliases::new(|count| count - 1);
        let first = aliases.for_name("A Commander");
        let second = aliases.for_name("B Commander");
        assert!(PatchData::bundled().units.values().any(|u| u.name == first));
        assert_eq!(aliases.for_name("a commander "), first);
        assert_ne!(first, second);

        for index in 2..aliases.units.len() {
            aliases.for_name(&format!("Commander {index}"));
        }
        assert_eq!(aliases.for_name("New Commander"), format!("{first} 2"));
        assert_eq!(aliases.for_name("A Commander"), first);
    }

    #[test]
    fn replay_aliases_keep_the_own_side_and_match_the_filename_fallback() {
        Owner::new().with(|| {
            let enabled = RwSignal::new(false);
            let names = PlayerNames {
                enabled: enabled.into(),
                aliases: StoredValue::new(UnitAliases::new(|count| count - 1)),
            };
            let bytes = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");
            let replay = tb_grbr::parse_replay(bytes, "ranked-2379.grbr", None).unwrap();
            let [opponent, own] = replay.meta.players.as_slice() else {
                panic!("expected a two-player replay");
            };
            let file_name = format!("[{}]VS[{}].grbr", opponent.name, own.name);
            let pending =
                MatchSummaryVM::from_file_entry(file_name.clone(), &file_name, None, 0, &own.name);
            let own_index = resolve_own_player_index(&replay, &own.name);
            assert_eq!(own_index, 1);
            assert_eq!(names.display(&pending.player_name), own.name);

            enabled.set(true);
            let displayed = names.display(&pending.player_name);
            let units = build_board_units(&replay, 0, own_index, |name| names.display(name));
            let own_unit = units.iter().find(|unit| unit.player_id == own.id).unwrap();
            assert!(own_unit.is_own);
            assert_eq!(own_unit.player_name, displayed);
            assert!(own_unit.tooltip.starts_with(&displayed));
            assert_ne!(displayed, own.name);
            assert_eq!(resolve_own_player_index(&replay, &own.name), own_index);

            enabled.set(false);
            assert_eq!(names.display(&pending.player_name), own.name);
            enabled.set(true);
            assert_eq!(names.display(&pending.player_name), displayed);
        });
    }
}
