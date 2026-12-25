//! Buildings, devices, zones and spell targets on the tactical board.

use std::collections::{BTreeMap, BTreeSet};

use tb_domain::{Catalog, CatalogKind, MatchSnapshot, PatchData};

use crate::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoardMarkerKind {
    Device,
    Construction,
    Zone,
    Spell,
}

impl BoardMarkerKind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Device => tr!("Device"),
            Self::Construction => tr!("Building"),
            Self::Zone => tr!("Active area"),
            Self::Spell => tr!("Spell target"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BoardMarkerShape {
    Circle { radius: Option<f64> },
    Rect { width: f64, height: f64 },
    Line { width: f64 },
}

/// A non-unit battlefield object drawn above the tactical board.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BoardMarkerVM {
    pub key: String,
    pub player_id: String,
    pub is_own: bool,
    pub kind: BoardMarkerKind,
    pub variant: &'static str,
    pub name: String,
    pub short: String,
    pub tooltip: String,
    pub details: Vec<String>,
    pub points: Vec<(f64, f64)>,
    pub shape: BoardMarkerShape,
}

fn fmt_stat(value: f64) -> String {
    if (value - value.round()).abs() < 0.05 {
        format!("{:.0}", value.round())
    } else {
        format!("{value:.1}")
    }
}

fn unit_hp_at_level(unit_id: &str, level: u8) -> Option<f64> {
    let patch = PatchData::bundled();
    let hp = patch.unit(unit_id)?.combat.as_ref()?.hp;
    Some(f64::from(hp) * f64::from(level.max(1)))
}

fn one_shot_labels(damage: f64, targets: &[(String, u8)]) -> Vec<String> {
    let patch = PatchData::bundled();
    let mut by_unit: BTreeMap<&str, u8> = BTreeMap::new();
    for (unit_id, level) in targets {
        let entry = by_unit.entry(unit_id.as_str()).or_insert(*level);
        *entry = (*entry).max(*level);
    }
    by_unit
        .into_iter()
        .filter_map(|(unit_id, level)| {
            let hp = unit_hp_at_level(unit_id, level)?;
            if hp > damage {
                return None;
            }
            let name = patch
                .unit(unit_id)
                .map_or_else(|| tr!("Unit #{}", unit_id), |unit| unit.name.clone());
            Some(format!("{name} L{level} ({} HP)", fmt_stat(hp)))
        })
        .collect()
}

/// Human-readable effect lines shared by replay markers and live overlays.
pub(crate) fn catalog_effect_details(
    entry: &tb_domain::catalog::CatalogEntry,
    targets: &[(String, u8)],
) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(damage) = entry.damage {
        let hits = entry.hits.unwrap_or(1);
        if hits > 1 {
            lines.push(tr!("Damage: {} per hit × {} hits", fmt_stat(damage), hits));
        } else {
            lines.push(tr!("Damage: {}", fmt_stat(damage)));
        }
        if let Some(radius) = entry.splash_radius {
            lines.push(tr!("Splash radius: {} m", fmt_stat(radius)));
        }
        let kills = one_shot_labels(damage, targets);
        if !kills.is_empty() {
            lines.push(tr!("Can one-shot: {}", kills.join(", ")));
        }
    } else if let Some(radius) = entry.splash_radius {
        lines.push(tr!("Splash radius: {} m", fmt_stat(radius)));
    }
    if let Some(range) = entry.trigger_range {
        lines.push(tr!("Trigger range: {} m", fmt_stat(range)));
    }
    if let Some(min) = entry.range_min {
        if let Some(max) = entry.range_max {
            lines.push(tr!(
                "Intercept range: {}–{} m",
                fmt_stat(min),
                fmt_stat(max)
            ));
        } else {
            lines.push(tr!("Minimum range: {} m", fmt_stat(min)));
        }
    } else if let Some(max) = entry.range_max {
        lines.push(tr!("Range: {} m", fmt_stat(max)));
    }
    if let Some(radius) = entry.effect_radius {
        lines.push(tr!("Area radius: {} m", fmt_stat(radius)));
    }
    if let Some(energy) = entry.energy {
        lines.push(tr!("Shield energy: {}", fmt_stat(energy)));
    }
    if let Some(width) = entry.line_width {
        lines.push(tr!("Line width: {} m", fmt_stat(width)));
    }
    if let Some(rounds) = entry.effect_duration.filter(|rounds| *rounds > 0) {
        lines.push(tr!("Duration: {} round(s)", rounds));
    }
    if let Some(life) = entry.max_life {
        lines.push(tr!("Max life: {}", fmt_stat(life)));
    }
    lines
}

fn marker_short(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.len() >= 2 {
        words
            .iter()
            .filter_map(|w| w.chars().next())
            .take(3)
            .collect::<String>()
            .to_uppercase()
    } else {
        name.chars().take(4).collect::<String>().to_uppercase()
    }
}

fn construction_meta(id: i32) -> (&'static str, &'static str, &'static str, f64, f64) {
    match id {
        1 | 5 | 6 => ("Defensive Wall", "wall", "WALL", 58.0, 8.0),
        2 | 7 => ("Anti-Armor Cannon", "cannon", "CANNON", 18.0, 18.0),
        3 | 8 => ("Rapid-Fire Cannon", "cannon", "CANNON", 18.0, 18.0),
        4 => ("Magnetic Barricade", "barricade", "BARR", 48.0, 8.0),
        _ => (tr!("Building"), "construction", tr!("BLDG"), 16.0, 16.0),
    }
}

fn device_meta(id: &str, fallback: &str) -> (&'static str, String, Option<f64>) {
    match id {
        "10001" => ("device-shield", "SHIELD".to_owned(), Some(70.0)),
        "20001" => ("device-missile", "MISSILE".to_owned(), Some(120.0)),
        "30001" => ("device-interceptor", "INTERCEPT".to_owned(), Some(150.0)),
        _ => ("device", marker_short(fallback), None),
    }
}

/// Visual objects for one round: buildings, devices, retained skill zones and spell targets.
pub(crate) fn build_board_markers(
    snapshot: &MatchSnapshot,
    round_index: usize,
    own_player_idx: usize,
    display_name: impl Fn(&str) -> String,
) -> Vec<BoardMarkerVM> {
    let Some(round) = snapshot.rounds.get(round_index) else {
        return Vec::new();
    };
    let own_id = snapshot
        .meta
        .players
        .get(own_player_idx)
        .map(|p| p.id.as_str());
    let catalog = Catalog::bundled();
    let patch = PatchData::bundled();
    let mut markers = Vec::new();

    for player in &snapshot.meta.players {
        let Some(state) = round.players.get(&player.id) else {
            continue;
        };
        let is_own = own_id == Some(player.id.as_str());
        let player_name = display_name(&player.name);
        let fight = round
            .outcome
            .as_ref()
            .and_then(|outcome| outcome.player(&player.id))
            .and_then(|outcome| outcome.fight.as_ref());
        let player_team = player.team.as_deref();
        let mut targets: Vec<(String, u8)> = Vec::new();
        for other in &snapshot.meta.players {
            if other.id == player.id {
                continue;
            }
            if let (Some(team), Some(other_team)) = (
                player_team.filter(|team| !team.is_empty()),
                other
                    .team
                    .as_deref()
                    .filter(|other_team| !other_team.is_empty()),
            ) && team == other_team
            {
                continue;
            }
            if let Some(state) = round.players.get(&other.id) {
                targets.extend(
                    state
                        .units
                        .iter()
                        .map(|unit| (unit.unit_id.clone(), unit.level)),
                );
            }
        }

        let constructions = fight
            .filter(|fight| !fight.constructions.is_empty())
            .map(|fight| fight.constructions.as_slice())
            .unwrap_or(&state.checkpoint.constructions);
        for construction in constructions {
            let (name, variant, short, width, height) = construction_meta(construction.id);
            let mut details = vec![tr!("Structure #{}, {}", construction.index, name)];
            if !construction.durability.is_empty() {
                if construction.durability.iter().all(|d| *d < 0) {
                    details.push(tr!(
                        "Durability: intact ({} segments)",
                        construction.durability.len()
                    ));
                } else {
                    details.push(tr!(
                        "Durability: {}",
                        format!("{:?}", construction.durability)
                    ));
                }
            }
            let tooltip = format!("{player_name} · {name}\n{}", details.join("\n"));
            let key = format!(
                "{}:construction:{}:{:.1}:{:.1}",
                player.id, construction.index, construction.position.x, construction.position.y
            );
            markers.push(BoardMarkerVM {
                key,
                player_id: player.id.clone(),
                is_own,
                kind: BoardMarkerKind::Construction,
                variant,
                name: name.to_owned(),
                short: short.to_owned(),
                tooltip,
                details,
                points: vec![(construction.position.x, construction.position.y)],
                shape: BoardMarkerShape::Rect { width, height },
            });
        }

        let mut device_keys = BTreeSet::new();
        let mut push_device = |id: &str, name: &str, x: f64, y: f64| {
            let dedup = format!("{id}:{x:.1}:{y:.1}");
            if !device_keys.insert(dedup) {
                return;
            }
            let (variant, short, radius) = device_meta(id, name);
            let details = patch
                .devices
                .get(id)
                .map(|entry| catalog_effect_details(entry, &targets))
                .unwrap_or_default();
            let tooltip = if details.is_empty() {
                format!("{player_name} · {name}")
            } else {
                format!("{player_name} · {name}\n{}", details.join("\n"))
            };
            let key = format!("{}:device:{id}:{x:.1}:{y:.1}", player.id);
            markers.push(BoardMarkerVM {
                key,
                player_id: player.id.clone(),
                is_own,
                kind: BoardMarkerKind::Device,
                variant,
                name: name.to_owned(),
                short,
                tooltip,
                details,
                points: vec![(x, y)],
                shape: BoardMarkerShape::Circle { radius },
            });
        };
        for device in &state.devices {
            if let Some(at) = device.position {
                push_device(&device.id, &device.name, at.x, at.y);
            }
        }
        if let Some(fight) = fight {
            for device in &fight.contraptions {
                let id = device.id.to_string();
                let name = catalog.lookup(CatalogKind::Device, &id, None).name;
                push_device(&id, &name, device.position.x, device.position.y);
            }
        }

        let mut zones = state.checkpoint.standing_zones.clone();
        if let Some(fight) = fight {
            zones.extend(fight.standing_zones.iter().cloned());
        }
        let mut zone_keys = BTreeSet::new();
        for zone in zones {
            let pts: Vec<(f64, f64)> = zone.positions.iter().map(|p| (p.x, p.y)).collect();
            let Some(first) = pts.first().copied() else {
                continue;
            };
            let key = format!(
                "{}:{:.1}:{:.1}:{:.1}:{:.1}:{}",
                zone.skill_id,
                first.0,
                first.1,
                pts.get(1).map_or(0.0, |p| p.0),
                pts.get(1).map_or(0.0, |p| p.1),
                zone.active_state
            );
            if !zone_keys.insert(key) {
                continue;
            }
            let id = zone.skill_id.to_string();
            let name = catalog.lookup(CatalogKind::Spell, &id, None).name;
            let (variant, short, shape) = if zone.skill_id == 800001 {
                (
                    "zone-shield",
                    "SHIELD".to_owned(),
                    BoardMarkerShape::Circle { radius: Some(70.0) },
                )
            } else if zone.skill_id == 400002 || pts.len() >= 2 {
                (
                    "zone-oil",
                    if zone.skill_id == 400002 {
                        "OIL".to_owned()
                    } else {
                        marker_short(&name)
                    },
                    BoardMarkerShape::Line { width: 30.0 },
                )
            } else {
                (
                    "zone",
                    marker_short(&name),
                    BoardMarkerShape::Circle { radius: None },
                )
            };
            let mut details = patch
                .spells
                .get(&id)
                .map(|entry| catalog_effect_details(entry, &targets))
                .unwrap_or_default();
            details.push(tr!("{} active point(s)", pts.len()));
            details.push(tr!("{} round(s) left", zone.remaining_rounds));
            let tooltip = format!("{player_name} · {name}\n{}", details.join("\n"));
            let key = format!(
                "{}:zone:{}:{:.1}:{:.1}",
                player.id, zone.skill_id, first.0, first.1
            );
            markers.push(BoardMarkerVM {
                key,
                player_id: player.id.clone(),
                is_own,
                kind: BoardMarkerKind::Zone,
                variant,
                name: name.clone(),
                short,
                tooltip,
                details,
                points: pts,
                shape,
            });
        }

        for spell in &state.active_spells {
            let mut pts: Vec<(f64, f64)> = spell.position.iter().map(|p| (p.x, p.y)).collect();
            pts.extend(spell.additional_positions.iter().map(|p| (p.x, p.y)));
            let Some(first) = pts.first().copied() else {
                continue;
            };
            let shape = if pts.len() >= 2 {
                BoardMarkerShape::Line { width: 30.0 }
            } else {
                BoardMarkerShape::Circle { radius: None }
            };
            let details = patch
                .spells
                .get(&spell.id)
                .map(|entry| catalog_effect_details(entry, &targets))
                .unwrap_or_default();
            let mut detail_lines = details;
            detail_lines.push(tr!(
                "Target: ({}, {})",
                format!("{:.0}", first.0),
                format!("{:.0}", first.1)
            ));
            let tooltip = format!(
                "{player_name} · {}\n{}",
                spell.name,
                detail_lines.join("\n")
            );
            let key = format!(
                "{}:spell:{}:{:.1}:{:.1}",
                player.id, spell.id, first.0, first.1
            );
            markers.push(BoardMarkerVM {
                key,
                player_id: player.id.clone(),
                is_own,
                kind: BoardMarkerKind::Spell,
                variant: "spell",
                name: spell.name.clone(),
                short: marker_short(&spell.name),
                tooltip,
                details: detail_lines,
                points: pts,
                shape,
            });
        }
    }
    markers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_replay_markers_for_buildings_devices_zones_and_spells() {
        let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
        let mut snapshot =
            tb_grbr::parse_replay(bytes, "ranked.grbr", Some(PatchData::bundled())).unwrap();
        let markers = build_board_markers(&snapshot, 0, 0, |name| name.to_owned());
        assert!(
            markers
                .iter()
                .any(|marker| marker.kind == BoardMarkerKind::Construction),
            "expected checkpoint buildings"
        );
        let state = snapshot.rounds[0]
            .players
            .get_mut(&snapshot.meta.players[0].id)
            .unwrap();
        state.devices.push(tb_domain::ActionRef {
            id: "10001".to_owned(),
            name: "Shield Generator".to_owned(),
            is_unknown: false,
            position: Some(tb_domain::Position { x: 20.0, y: -90.0 }),
            additional_positions: Vec::new(),
        });
        state
            .checkpoint
            .standing_zones
            .push(tb_domain::StandingZone {
                skill_id: 400002,
                positions: vec![
                    tb_domain::Position { x: -40.0, y: -90.0 },
                    tb_domain::Position { x: 40.0, y: -90.0 },
                ],
                active_state: 255,
                grid_info: Vec::new(),
                remaining_rounds: 1,
            });
        state.active_spells.push(tb_domain::ActionRef {
            id: "300007".to_owned(),
            name: "Orbital Javelin".to_owned(),
            is_unknown: false,
            position: Some(tb_domain::Position { x: 90.0, y: 120.0 }),
            additional_positions: Vec::new(),
        });
        let markers = build_board_markers(&snapshot, 0, 0, |name| name.to_owned());
        let shield = markers
            .iter()
            .find(|marker| marker.variant == "device-shield")
            .unwrap();
        assert_eq!(shield.kind, BoardMarkerKind::Device);
        assert_eq!(
            shield.shape,
            BoardMarkerShape::Circle { radius: Some(70.0) }
        );
        assert!(
            shield
                .details
                .iter()
                .any(|line| line.contains("Shield energy: 40000"))
        );
        let oil = markers
            .iter()
            .find(|marker| marker.variant == "zone-oil")
            .unwrap();
        assert!(matches!(oil.shape, BoardMarkerShape::Line { .. }));
        assert_eq!(oil.points.len(), 2);
        let spell = markers
            .iter()
            .find(|marker| marker.kind == BoardMarkerKind::Spell)
            .unwrap();
        assert!(
            spell.details.iter().any(|line| line == "Damage: 70000"),
            "{:?}",
            spell.details
        );
        assert!(
            spell
                .details
                .iter()
                .any(|line| line.starts_with("Can one-shot:")),
            "{:?}",
            spell.details
        );

        let patch = PatchData::bundled();
        let missile = patch.devices.get("20001").unwrap();
        let details = catalog_effect_details(missile, &[("10".to_owned(), 1), ("1".to_owned(), 1)]);
        assert!(details.iter().any(|line| line == "Damage: 5000"));
        assert!(details.iter().any(|line| line == "Splash radius: 40 m"));
        assert!(
            details
                .iter()
                .any(|line| line.contains("Crawler L1 (250 HP)")),
            "{details:?}"
        );
        assert!(
            details.iter().all(|line| !line.contains("Fortress")),
            "{details:?}"
        );
    }
}
