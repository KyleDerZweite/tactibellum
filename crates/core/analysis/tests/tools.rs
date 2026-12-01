//! Counter links, analysis boards, arrival estimates and breakpoints against the bundled catalog.

use tb_analysis::armory::roster;
use tb_analysis::combat::{Breakpoint, CombatSelection, breakpoint};
use tb_analysis::counters::{
    Army, CounterLinkError, count_squads, counter_report, decode_counters, encode_counters, matchup,
};
use tb_analysis::scenario::{
    Scenario, ScenarioError, ScenarioUnit, decode_scenario, encode_scenario, estimate_arrival,
    scenario_from_replay,
};
use tb_board::Side;
use tb_domain::catalog::UnitReferenceData;
use tb_domain::{PatchData, Position};

fn patch() -> &'static PatchData {
    PatchData::bundled()
}

fn ids_where(f: impl Fn(&tb_domain::PatchUnit) -> bool) -> Vec<&'static str> {
    patch()
        .units
        .values()
        .filter(|u| f(u))
        .map(|u| u.id.as_str())
        .collect()
}

#[test]
fn counter_links_round_trip_and_reject_bad_input() {
    let ids = ids_where(|_| true);
    let army: Army = [(ids[0].to_owned(), 2), (ids[1].to_owned(), 99)].into();
    let link = encode_counters(&army, patch());
    assert!(link.starts_with(&format!("#counters={};", patch().version)));
    assert_eq!(decode_counters(&link, patch()), Ok(army));
    assert_eq!(
        decode_counters(&format!("{link},{}:7", ids[0]), patch()),
        Err(CounterLinkError::Entry)
    );
    assert_eq!(
        decode_counters(&format!("{link},missing:1"), patch()),
        Err(CounterLinkError::Entry)
    );
    assert_eq!(
        decode_counters(&link.replacen(":99", ":100", 1), patch()),
        Err(CounterLinkError::Entry)
    );
    assert_eq!(
        decode_counters(&link.replacen(&patch().version, "other", 1), patch()),
        Err(CounterLinkError::Catalog("other".into()))
    );
    assert_eq!(
        decode_counters("#board=x", patch()),
        Err(CounterLinkError::Invalid)
    );
}

#[test]
fn counts_supported_squads_up_to_the_limit() {
    let id = ids_where(|_| true)[0];
    let units: Vec<&str> = std::iter::repeat_n(id, 100).chain(["9999"]).collect();
    let (army, skipped) = count_squads(units, patch());
    assert_eq!((army[id], skipped), (99, 2));
}

#[test]
fn counters_never_recommend_a_unit_that_cannot_reach_the_enemy() {
    let reference = UnitReferenceData::bundled();
    let roster = roster(patch(), reference);
    let air = roster.iter().find(|u| u.unit.is_air).expect("an air unit");
    let ground_only = roster
        .iter()
        .find(|u| !u.unit.can_target_air)
        .expect("a ground-only unit");
    assert_eq!(matchup(ground_only, air).fit, -3);
    let report = counter_report(&roster, &Army::from([(air.unit.id.clone(), 4)]));
    assert_eq!((report.squads, report.supply), (4, air.unit.cost * 4.0));
    assert!(report.counters.iter().all(|c| c.unit.unit.can_target_air));
    assert!(
        report
            .counters
            .iter()
            .all(|c| c.share > 0.0 && c.low <= c.high)
    );
    assert!(report.counters.windows(2).all(|w| w[0].fit >= w[1].fit));
}

fn board_unit(id: &str, unit_id: &str) -> ScenarioUnit {
    ScenarioUnit {
        id: id.into(),
        side: Side::South,
        unit_id: unit_id.into(),
        x: 0.0,
        y: -100.0,
        orientation: Some(90),
        level: 2,
        tech_ids: vec![],
        item_id: None,
    }
}

#[test]
fn shares_a_board_and_enforces_its_limits() {
    let board = Scenario {
        version: 1,
        catalog_version: patch().version.clone(),
        units: vec![board_unit("u1", "1")],
    };
    let link = encode_scenario(&board).unwrap();
    assert!(
        link.starts_with("#board=")
            && link[7..]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    );
    assert_eq!(decode_scenario(&link), Ok(board.clone()));
    assert_eq!(decode_scenario("#board=???"), Err(ScenarioError::Link));
    assert_eq!(decode_scenario("#board=AAAA"), Err(ScenarioError::Data));
    let duplicate = Scenario {
        units: vec![board_unit("u1", "1"), board_unit("u1", "2")],
        ..board.clone()
    };
    assert!(encode_scenario(&duplicate).is_err());
    let mut tech = board.clone();
    tech.units[0].tech_ids = vec!["7".into(), "7".into()];
    assert_eq!(encode_scenario(&tech), Err(ScenarioError::DuplicateTech));
    let mut level = board;
    level.units[0].level = 10;
    assert!(encode_scenario(&level).is_err());
}

#[test]
fn keeps_a_late_round_board_within_a_short_url() {
    let units = (0..58)
        .map(|i| ScenarioUnit {
            side: if i % 2 == 0 { Side::North } else { Side::South },
            x: f64::from((i * 31) % 698) - 349.0,
            y: f64::from((i * 57) % 598) - 299.0,
            level: (i % 4 + 1) as u8,
            tech_ids: if i % 3 == 0 {
                vec![]
            } else {
                vec![(10_001 + i % 11).to_string()]
            },
            ..board_unit(&format!("u{}", i + 1), &((i % 28) + 1).to_string())
        })
        .collect();
    let board = Scenario {
        version: 1,
        catalog_version: patch().version.clone(),
        units,
    };
    let link = encode_scenario(&board).unwrap();
    assert!(link.len() < 2000, "{}", link.len());
    assert_eq!(decode_scenario(&link), Ok(board));
}

#[test]
fn copies_a_replay_round_into_a_board() {
    let path = format!(
        "{}/../../../fixtures/replays/ranked-2379.grbr",
        env!("CARGO_MANIFEST_DIR")
    );
    let snapshot =
        tb_grbr::parse_replay(&std::fs::read(path).unwrap(), "ranked", Some(patch())).unwrap();
    let round = snapshot.rounds.last().unwrap();
    let (board, skipped) =
        scenario_from_replay(&snapshot, round.round_number, &patch().version).unwrap();
    let placed: usize = round
        .players
        .values()
        .map(|s| s.units.iter().filter(|u| u.position_known).count())
        .sum();
    assert_eq!(
        board.units.len() + skipped,
        round.players.values().map(|s| s.units.len()).sum::<usize>()
    );
    assert_eq!(board.units.len(), placed);
    let shared = decode_scenario(&encode_scenario(&board).unwrap()).unwrap();
    assert_eq!(shared, board);
    let first = &round.players[&snapshot.meta.players[0].id].units[0];
    let copied = &board.units[0];
    assert_eq!(
        (copied.unit_id.as_str(), copied.x, copied.y, copied.level),
        (first.unit_id.as_str(), first.x, first.y, first.level)
    );
}

#[test]
fn estimates_arrival_from_speed_range_and_known_tech_buffs() {
    let (unit_id, unit) = patch()
        .units
        .iter()
        .find(|(_, u)| u.speed.is_some_and(|s| s > 0.0) && u.range.is_some())
        .unwrap();
    let (speed, range) = (unit.speed.unwrap(), unit.range.unwrap());
    let at = ScenarioUnit {
        y: -170.0,
        ..board_unit("u1", unit_id)
    };
    let result = estimate_arrival(&at, Position { x: 0.0, y: 0.0 }, patch()).unwrap();
    assert_eq!(
        (result.distance, result.speed, result.range),
        (170.0, Some(speed), Some(range))
    );
    assert_eq!(result.arrival, Some(170.0 / speed));
    assert_eq!(result.in_range, Some((170.0 - range).max(0.0) / speed));
    assert!(!result.simplified_loadout);
    if let Some((tech_id, tech)) = unit
        .techs
        .iter()
        .find(|(_, t)| t.stat_modifiers.contains_key("range"))
    {
        let buffed = ScenarioUnit {
            tech_ids: vec![tech_id.clone()],
            ..at.clone()
        };
        let result = estimate_arrival(&buffed, Position { x: 0.0, y: 0.0 }, patch()).unwrap();
        assert_eq!(
            result.range,
            Some((range + tech.stat_modifiers["range"]).max(0.0))
        );
    }
    assert!(
        estimate_arrival(
            &board_unit("u1", "missing"),
            Position { x: 0.0, y: 0.0 },
            patch()
        )
        .is_none()
    );
}

fn select(unit_id: &str, level: u8) -> CombatSelection {
    CombatSelection {
        unit_id: unit_id.into(),
        level,
        ..Default::default()
    }
}

#[test]
fn breakpoints_cover_target_hp_and_scale_by_level() {
    let attackers = ids_where(|u| {
        u.combat.as_ref().is_some_and(|c| {
            c.attack
                .as_ref()
                .is_some_and(|a| a.ramp_multipliers.is_none())
        })
    });
    let targets = ids_where(|u| u.combat.is_some() && !u.is_air);
    let mut checked = 0;
    for a in attackers
        .iter()
        .filter(|a| patch().unit(a).is_some_and(|u| u.can_target_ground))
    {
        for t in &targets {
            let Breakpoint::Available {
                hits, hp, damage, ..
            } = breakpoint(patch(), &select(a, 1), &select(t, 1))
            else {
                continue;
            };
            assert!(
                hits * damage >= hp && (hits - 1) * damage < hp,
                "{a} vs {t}"
            );
            let Breakpoint::Available {
                hp: hp3,
                damage: damage3,
                ..
            } = breakpoint(patch(), &select(a, 3), &select(t, 3))
            else {
                panic!("{a} vs {t} at level 3")
            };
            assert_eq!(hp3, hp * 3);
            assert_eq!(damage3, damage * 3);
            checked += 1;
        }
    }
    assert!(checked > 100, "{checked}");
}

#[test]
fn breakpoints_report_every_unsupported_selection() {
    let ground = ids_where(|u| !u.is_air && u.combat.is_some())[0];
    let air = ids_where(|u| u.is_air && u.combat.is_some())[0];
    let attacker = CombatSelection {
        tech_ids: vec!["missing".into()],
        ..select(ground, 10)
    };
    let target = CombatSelection {
        item_ids: vec!["missing".into()],
        ..select(air, 1)
    };
    let Breakpoint::Unavailable { reasons } = breakpoint(patch(), &attacker, &target) else {
        panic!("available")
    };
    assert!(reasons.len() >= 3, "{reasons:?}");
    assert!(matches!(
        breakpoint(patch(), &select("missing", 1), &select(ground, 1)),
        Breakpoint::Unavailable { .. }
    ));
}
