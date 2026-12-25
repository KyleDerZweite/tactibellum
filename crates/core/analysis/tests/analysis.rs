//! Metric and rule tests on small synthetic boards.

use std::collections::BTreeMap;

use serde_json::json;
use tb_analysis::rounds::player_rounds;
use tb_analysis::rules::{
    anti_air_gap, chaff_ratio, deployment_waste, flank_exposure, lane_imbalance, tech_overcommit,
};
use tb_analysis::{CompositionRole, RuleFinding, analyze_match};
use tb_domain::{
    ActionKind, ActionRef, BoardUnit, MatchMeta, MatchMode, MatchResult, MatchSnapshot, PatchData,
    PlayerMeta, PlayerRoundState, RoundAction, RoundSnapshot, UnitStatus,
};

fn patch() -> PatchData {
    let unit = |id: &str, cost: u32, roles: &[&str], extra: serde_json::Value| {
        let mut value = json!({
            "id": id, "name": id, "cost": cost, "unlockCost": 0, "tier": 100,
            "footprint": {"width": 1, "height": 1}, "range": null, "speed": null,
            "isAir": false, "canTargetAir": false, "canTargetGround": true, "roles": roles, "techs": {}
        });
        value
            .as_object_mut()
            .expect("unit JSON object")
            .extend(extra.as_object().expect("extra unit JSON object").clone());
        value
    };
    let tech = |cost: serde_json::Value, roles: &[&str]| json!({"name": "t", "cost": cost, "statModifiers": {}, "addedRoles": roles});
    PatchData::from_json(
        &json!({
            "version": "test", "spells": {}, "specialists": {}, "items": {}, "devices": {}, "towers": {}, "blueprints": {},
            "units": {
                "chaff": unit("chaff", 100, &["chaff"], json!({})),
                "ground": unit("ground", 400, &["single-target"], json!({"techs": {"aa": tech(json!(400), &["anti-air"]), "unknownPrice": tech(json!(null), &[])}})),
                "air": unit("air", 500, &[], json!({"isAir": true})),
                "aa": unit("aa", 200, &[], json!({"canTargetAir": true})),
            }
        })
        .to_string(),
    )
    .expect("test catalog parses")
}

fn unit(unit_id: &str, x: f64, y: f64) -> BoardUnit {
    BoardUnit {
        item_ids: vec![],
        sell_supply: None,
        instance_id: unit_id.into(),
        unit_id: unit_id.into(),
        level: 1,
        x,
        y,
        orientation: None,
        position_known: true,
        tech_ids: vec![],
        item_id: None,
        status: UnitStatus::Existing,
    }
}

fn at(unit_id: &str) -> BoardUnit {
    unit(unit_id, -140.0, -170.0)
}

fn state(player_id: &str, units: Vec<BoardUnit>) -> PlayerRoundState {
    let p = patch();
    PlayerRoundState {
        checkpoint: Default::default(),
        player_id: player_id.into(),
        specialist_id: None,
        active_officer_ids: vec![],
        supply_spent: 0.0,
        checkpoint_supply: None,
        supply_available: None,
        estimated_army_value: units
            .iter()
            .map(|u| p.unit(&u.unit_id).map_or(0.0, |d| d.cost))
            .sum(),
        deployments_used: 2,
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

fn round(n: u32, own: Vec<BoardUnit>, enemy: Vec<BoardUnit>) -> RoundSnapshot {
    round_with(n, own, enemy, |_| {})
}

fn round_with(
    n: u32,
    own: Vec<BoardUnit>,
    enemy: Vec<BoardUnit>,
    edit: impl FnOnce(&mut PlayerRoundState),
) -> RoundSnapshot {
    let mut own = state("own", own);
    edit(&mut own);
    RoundSnapshot {
        round_number: n,
        players: BTreeMap::from([("own".into(), own), ("enemy".into(), state("enemy", enemy))]),
        outcome: None,
    }
}

fn snapshot(rounds: Vec<RoundSnapshot>) -> MatchSnapshot {
    let player = |id: &str| PlayerMeta {
        id: id.into(),
        name: id.into(),
        team: None,
        mmr: None,
        mmr_delta: None,
        is_ranked: None,
    };
    MatchSnapshot {
        schema_version: "test".into(),
        meta: MatchMeta {
            file_name: "test".into(),
            game_version: None,
            catalog_version: None,
            battle_id: None,
            played_at: None,
            map_id: Some("1021".into()),
            battle_info: None,
            mode: MatchMode::OneVsOne,
            players: vec![player("own"), player("enemy")],
            result: MatchResult {
                winner_player_ids: vec![],
                conceded_by: None,
                settled: false,
            },
            problems: vec![],
            unknown_ids: vec![],
            warnings: vec![],
        },
        rounds,
    }
}

type RuleFn =
    fn(&MatchSnapshot, &PatchData, &[tb_analysis::rounds::PlayerRound<'_>]) -> Vec<RuleFinding>;

fn run(rule: RuleFn, m: &MatchSnapshot) -> Vec<RuleFinding> {
    let p = patch();
    rule(m, &p, &player_rounds(m, &p))
}

fn ev(f: &RuleFinding, key: &str) -> f64 {
    f.evidence[key]
}

fn buy(unit_id: Option<&str>, instance_id: Option<&str>) -> RoundAction {
    RoundAction {
        kind: ActionKind::Buy,
        source_type: "PAD_BuyUnit".into(),
        instance_id: instance_id.map(Into::into),
        unit_id: unit_id.map(Into::into),
        reference: None,
        position: None,
        cost: None,
        undone: false,
    }
}

fn tech(unit_id: &str, id: &str, cost: Option<f64>, undone: bool) -> RoundAction {
    RoundAction {
        kind: ActionKind::Tech,
        source_type: "test".into(),
        instance_id: None,
        unit_id: Some(unit_id.into()),
        reference: Some(ActionRef {
            additional_positions: Vec::new(),
            id: id.into(),
            name: id.into(),
            is_unknown: false,
            position: None,
        }),
        position: None,
        cost,
        undone,
    }
}

#[test]
fn reports_opposing_air_against_zero_anti_air() {
    let found = run(
        anti_air_gap,
        &snapshot(vec![round(3, vec![at("ground")], vec![at("air")])]),
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].player_id, "own");
    assert_eq!(
        (
            ev(&found[0], "enemyAirValue"),
            ev(&found[0], "antiAirShare")
        ),
        (500.0, 0.0)
    );
    assert_eq!(found[0].highlight.units[0].instance_id, "air");
}

#[test]
fn credits_researched_anti_air_and_skips_unknown_roles() {
    let teched = BoardUnit {
        tech_ids: vec!["aa".into()],
        ..at("ground")
    };
    assert!(
        run(
            anti_air_gap,
            &snapshot(vec![round(3, vec![teched], vec![at("air")])])
        )
        .is_empty()
    );
    assert!(
        run(
            anti_air_gap,
            &snapshot(vec![round(3, vec![at("unknown")], vec![at("air")])])
        )
        .is_empty()
    );
}

#[test]
fn reports_low_and_excessive_chaff_in_the_mid_game() {
    let found = run(
        chaff_ratio,
        &snapshot(vec![round(3, vec![at("ground")], vec![at("chaff")])]),
    );
    let summary: Vec<_> = found
        .iter()
        .map(|f| {
            (
                f.player_id.as_str(),
                f.title.to_string(),
                ev(f, "chaffShare"),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("enemy", "High chaff share".to_owned(), 1.0),
            ("own", "Low chaff share".to_owned(), 0.0)
        ]
    );
}

#[test]
fn accepts_twenty_percent_chaff_and_skips_openings_and_empty_boards() {
    let m = snapshot(vec![
        round(2, vec![at("ground")], vec![]),
        round(3, vec![at("ground"), at("chaff")], vec![]),
    ]);
    assert!(run(chaff_ratio, &m).is_empty());
}

#[test]
fn reports_carried_supply_with_an_unused_estimated_slot() {
    let m = snapshot(vec![
        round_with(1, vec![], vec![], |s| {
            s.deployments_used = 1;
            s.actions = vec![buy(Some("ground"), Some("1"))];
        }),
        round_with(2, vec![], vec![], |s| s.checkpoint_supply = Some(275.0)),
    ]);
    let found = run(deployment_waste, &m);
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].round_number, found[0].player_id.as_str()),
        (1, "own")
    );
    assert_eq!(
        (
            ev(&found[0], "unusedSlots"),
            ev(&found[0], "carryoverAfterRound")
        ),
        (1.0, 275.0)
    );
}

#[test]
fn ignores_supply_with_income_gaps_and_unreconstructed_buys() {
    let one_buy = |s: &mut PlayerRoundState| {
        s.deployments_used = 1;
        s.checkpoint_supply = Some(500.0);
        s.actions = vec![buy(Some("ground"), Some("1"))];
    };
    let m = snapshot(vec![
        round_with(1, vec![], vec![], one_buy),
        round_with(2, vec![], vec![], |s| {
            one_buy(s);
            s.supply_available = Some(500.0);
        }),
        round_with(4, vec![], vec![], |s| s.checkpoint_supply = Some(500.0)),
    ]);
    assert!(run(deployment_waste, &m).is_empty());
    let unknown_buy = snapshot(vec![
        round_with(1, vec![], vec![], |s| {
            s.deployments_used = 1;
            s.actions = vec![buy(None, None)];
        }),
        round_with(2, vec![], vec![], |s| s.checkpoint_supply = Some(500.0)),
    ]);
    assert!(run(deployment_waste, &unknown_buy).is_empty());
}

#[test]
fn treats_unknown_units_and_techs_as_incomplete() {
    let unknown = BoardUnit {
        tech_ids: vec!["777".into()],
        ..at("constructor")
    };
    let bad_tech = BoardUnit {
        tech_ids: vec!["toString".into()],
        ..unit("ground", -140.0, -190.0)
    };
    let report = analyze_match(
        &snapshot(vec![round(3, vec![unknown, bad_tech], vec![at("air")])]),
        &patch(),
    );
    assert_eq!(report.rounds[0].players["own"].composition.unknown_units, 1);
    assert!(report.findings.iter().all(|f| f.player_id != "own"));
}

#[test]
fn detects_concentrated_tech_facing_chaff_once_per_type() {
    let teched = BoardUnit {
        tech_ids: vec!["aa".into()],
        ..at("ground")
    };
    let second = BoardUnit {
        item_ids: vec![],
        sell_supply: None,
        instance_id: "second".into(),
        ..teched.clone()
    };
    let found = run(
        tech_overcommit,
        &snapshot(vec![round(3, vec![teched, second], vec![at("chaff")])]),
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].player_id, "own");
    assert_eq!(
        (
            ev(&found[0], "unitTechValue"),
            ev(&found[0], "totalTechValue")
        ),
        (400.0, 400.0)
    );
    assert_eq!(ev(&found[0], "enemyCounterShare"), 1.0);
}

#[test]
fn requires_counter_evidence_and_known_tech_prices() {
    let teched = BoardUnit {
        tech_ids: vec!["aa".into()],
        ..at("ground")
    };
    let unknown_price = BoardUnit {
        tech_ids: vec!["aa".into(), "unknownPrice".into()],
        ..teched.clone()
    };
    let m = snapshot(vec![
        round(3, vec![teched], vec![at("ground")]),
        round(4, vec![unknown_price], vec![at("chaff")]),
    ]);
    assert!(run(tech_overcommit, &m).is_empty());
}

#[test]
fn highlights_enemy_flank_units_at_an_exposed_tower() {
    let (north, flank) = (unit("chaff", 140.0, 170.0), unit("air", -330.0, -170.0));
    let m = snapshot(vec![round(
        3,
        vec![unit("ground", 140.0, -170.0), unit("chaff", -100.0, -110.0)],
        vec![north, flank],
    )]);
    let found = run(flank_exposure, &m);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].title.to_string(),
        "Energy Tower exposed on the world left"
    );
    assert_eq!(
        (
            ev(&found[0], "friendlyValue"),
            ev(&found[0], "opposingFlankValue")
        ),
        (100.0, 500.0)
    );
    let region = found[0].highlight.region.unwrap();
    assert_eq!((region.x, region.y), (-360.0, -310.0));
    assert_eq!(found[0].highlight.units[0].instance_id, "air");
}

#[test]
fn skips_guarded_flanks_unknown_placements_and_round_one_threats() {
    let (north, flank) = (unit("chaff", 140.0, 170.0), unit("air", -330.0, -170.0));
    let unplaced = BoardUnit {
        position_known: false,
        ..unit("chaff", -140.0, -170.0)
    };
    let m = snapshot(vec![
        round(
            1,
            vec![unit("chaff", -140.0, -170.0)],
            vec![north.clone(), flank.clone()],
        ),
        round(
            2,
            vec![unit("ground", -140.0, -170.0)],
            vec![north.clone(), flank.clone()],
        ),
        round(3, vec![unplaced], vec![north, flank]),
    ]);
    assert!(run(flank_exposure, &m).is_empty());
}

#[test]
fn reports_uneven_tower_defense_without_a_flank() {
    let m = snapshot(vec![round(
        3,
        vec![unit("ground", 140.0, -170.0)],
        vec![unit("air", -140.0, 170.0)],
    )]);
    let found: Vec<_> = run(flank_exposure, &m)
        .into_iter()
        .filter(|f| f.player_id == "own")
        .collect();
    assert_eq!(found.len(), 1);
    let e = |k| ev(&found[0], k);
    assert_eq!(
        (
            e("friendlyValue"),
            e("otherTowerFriendlyValue"),
            e("opposingLaneValue"),
            e("opposingFlankValue")
        ),
        (0.0, 400.0, 500.0, 0.0)
    );
}

#[test]
fn detects_lane_pressure_against_a_stacked_line() {
    let found = run(
        lane_imbalance,
        &snapshot(vec![round(
            3,
            vec![at("ground")],
            vec![unit("air", 140.0, 170.0)],
        )]),
    );
    let titles: Vec<_> = found
        .iter()
        .map(|f| (f.player_id.as_str(), f.title.to_string()))
        .collect();
    assert_eq!(
        titles,
        [
            ("own", "Open world right lane".to_owned()),
            ("enemy", "Open world left lane".to_owned())
        ]
    );
    assert_eq!(
        (
            ev(&found[0], "laneValueGap"),
            ev(&found[0], "otherLaneShare")
        ),
        (500.0, 1.0)
    );
    let region = found[0].highlight.region.unwrap();
    assert_eq!((region.x, region.y), (0.0, -310.0));
}

#[test]
fn ignores_balanced_lines_missing_value_and_unsupported_modes() {
    let balanced = snapshot(vec![round(
        3,
        vec![at("ground"), unit("air", 140.0, -170.0)],
        vec![unit("air", 140.0, 170.0)],
    )]);
    assert!(
        run(lane_imbalance, &balanced)
            .iter()
            .all(|f| f.player_id != "own")
    );
    let unknown = snapshot(vec![round(
        3,
        vec![at("ground"), unit("unknown", 140.0, -170.0)],
        vec![unit("air", 140.0, 170.0)],
    )]);
    assert!(run(lane_imbalance, &unknown).is_empty());
    let mut unsupported = snapshot(vec![round(
        3,
        vec![at("ground")],
        vec![unit("air", 140.0, 170.0)],
    )]);
    unsupported.meta.mode = MatchMode::TwoVsTwo;
    assert!(analyze_match(&unsupported, &patch()).findings.is_empty());
}

#[test]
fn uses_adjacent_rounds_and_keeps_tech_after_a_sale() {
    let first = round_with(1, vec![at("ground")], vec![], |s| {
        s.checkpoint_supply = Some(900.0);
        s.deployments_used = 3;
        s.actions = vec![
            tech("ground", "aa", Some(400.0), false),
            tech("ground", "unknownPrice", None, true),
        ];
    });
    let second = round_with(2, vec![at("chaff")], vec![], |s| {
        s.checkpoint_supply = Some(250.0);
        s.supply_spent = 100.0;
    });
    let fourth = round_with(4, vec![], vec![], |s| s.checkpoint_supply = Some(200.0));
    let report = analyze_match(&snapshot(vec![fourth, first, second]), &patch());
    assert_eq!(
        report
            .rounds
            .iter()
            .map(|r| r.round_number)
            .collect::<Vec<_>>(),
        [1, 2, 4]
    );
    let economy = |i: usize| &report.rounds[i].players["own"].economy;
    assert_eq!(economy(0).army_value_delta, None);
    assert_eq!(economy(0).carryover_after_round, Some(250.0));
    assert_eq!(
        (
            economy(0).deployment_capacity,
            economy(0).deployment_utilization
        ),
        (2, 1.5)
    );
    assert_eq!(economy(0).tech_value, 400.0);
    assert_eq!(
        (economy(1).army_value_delta, economy(1).supply_efficiency),
        (Some(-300.0), Some(-3.0))
    );
    assert_eq!(
        (economy(1).carryover_after_round, economy(1).tech_value),
        (None, 400.0)
    );
    assert_eq!(economy(2).army_value_delta, None);
}

#[test]
fn computes_overlapping_shares_and_spatial_coverage_with_partial_positions() {
    let own = vec![
        BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            level: 2,
            tech_ids: vec!["aa".into()],
            ..at("ground")
        },
        unit("chaff", 140.0, -150.0),
        BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            instance_id: "other".into(),
            ..unit("chaff", 150.0, -200.0)
        },
        BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            instance_id: "unplaced".into(),
            position_known: false,
            ..unit("chaff", 0.0, 0.0)
        },
        at("unknown"),
    ];
    let enemy = vec![unit("chaff", 140.0, 170.0), unit("air", -330.0, -170.0)];
    let report = analyze_match(&snapshot(vec![round(3, own, enemy)]), &patch());
    let metrics = &report.rounds[0].players["own"];
    assert_eq!(metrics.composition.unknown_units, 1);
    let share = |r| metrics.composition.shares[&r];
    assert_eq!(
        (
            share(CompositionRole::SingleTarget),
            share(CompositionRole::AntiAir),
            share(CompositionRole::Chaff)
        ),
        (2.0 / 3.0, 2.0 / 3.0, 1.0 / 3.0)
    );
    let spatial = metrics.spatial.as_ref().unwrap();
    assert_eq!(
        (
            spatial.left_army_value,
            spatial.right_army_value,
            spatial.flank_army_value
        ),
        (600.0, 200.0, 0.0)
    );
    assert_eq!(spatial.chaff_depth, Some(50.0));
    let towers: Vec<_> = spatial
        .tower_defense
        .iter()
        .map(|t| {
            (
                t.tower_id.as_str(),
                t.friendly_value,
                t.opposing_flank_value,
            )
        })
        .collect();
    assert_eq!(
        towers,
        [
            ("south-energy", 600.0, 500.0),
            ("south-research", 200.0, 0.0)
        ]
    );
    assert_eq!(
        report.rounds[0].players["enemy"]
            .spatial
            .as_ref()
            .unwrap()
            .flank_army_value,
        500.0
    );
}

#[test]
fn distinguishes_a_missing_spatial_measurement_from_zero() {
    let hidden = BoardUnit {
        position_known: false,
        ..unit("chaff", 0.0, 0.0)
    };
    let report = analyze_match(
        &snapshot(vec![round(3, vec![at("ground")], vec![hidden])]),
        &patch(),
    );
    let own = report.rounds[0].players["own"].spatial.as_ref().unwrap();
    assert_eq!(
        (own.left_army_value, own.right_army_value, own.chaff_depth),
        (400.0, 0.0, None)
    );
    assert!(own.tower_defense.is_empty());
    assert!(report.rounds[0].players["enemy"].spatial.is_none());
}
