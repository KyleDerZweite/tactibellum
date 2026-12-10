use std::collections::BTreeMap;

use tb_analysis::armory::roster;
use tb_analysis::counter_matrix::{CounterMatrix, MAX_SCORE, Placement};
use tb_analysis::live_calc::{
    LiveEvaluation, LiveLoadout, LiveSide, ReplayMatchupIndex, SimPositions, evaluate_live,
};
use tb_domain::PatchData;
use tb_domain::catalog::UnitReferenceData;

const FORTRESS: u32 = 1;
const MELTING_POINT: u32 = 4;
const STEEL_BALL: u32 = 8;
const MUSTANG: u32 = 7;
const WRAITH: u32 = 18;

fn evaluate_live_calculator(
    enemy: &[(u32, u32, u8)],
    own: &[(u32, u32, u8)],
    enemy_loadout: Option<&LiveLoadout>,
    own_loadout: Option<&LiveLoadout>,
) -> LiveEvaluation {
    evaluate_live(
        &LiveSide::from_army(enemy, enemy_loadout),
        &LiveSide::from_army(own, own_loadout),
        None,
    )
}

fn fit(report: &LiveEvaluation, unit: u32) -> f64 {
    report
        .counters
        .iter()
        .find(|c| c.unit_id == unit)
        .map_or(0.0, |c| c.fit)
}

#[test]
fn counter_matrix_parses_and_references_catalog_units() {
    let matrix = CounterMatrix::bundled();
    let patch = PatchData::bundled();
    assert_eq!(matrix.game_build, "2.1.0.3.2386");
    let units = roster(patch, UnitReferenceData::bundled());
    for unit in &units {
        assert!(
            matrix.covers(&unit.unit.id),
            "{} is missing",
            unit.unit.name
        );
    }
    for (enemy_id, entry) in &matrix.units {
        let enemy = units
            .iter()
            .find(|u| &u.unit.id == enemy_id)
            .unwrap_or_else(|| panic!("unknown enemy {enemy_id}"));
        assert_eq!(entry.name, enemy.unit.name, "{enemy_id}");
        let mut seen = Vec::new();
        for counter in &entry.countered_by {
            let unit = units
                .iter()
                .find(|u| u.unit.id == counter.unit)
                .unwrap_or_else(|| panic!("unknown counter {} for {enemy_id}", counter.unit));
            assert!((1..=MAX_SCORE).contains(&counter.score), "{enemy_id}");
            assert!(!counter.reason.is_empty());
            assert!(
                unit.reaches(enemy),
                "{} cannot hit {}",
                unit.unit.name,
                enemy.unit.name
            );
            seen.push(&counter.unit);
        }
        for avoid in &entry.avoid {
            assert!(
                patch.unit(&avoid.unit).is_some(),
                "unknown avoid {}",
                avoid.unit
            );
            assert!(!avoid.reason.is_empty());
            seen.push(&avoid.unit);
        }
        let count = seen.len();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), count, "{enemy_id} lists a unit twice");
        assert!(!seen.contains(&enemy_id), "{enemy_id} lists itself");
    }
}

#[test]
fn ramping_beams_top_the_counters_to_fortress_and_avoid_lists_brawlers() {
    let report = evaluate_live_calculator(&[(FORTRESS, 3, 1)], &[], None, None);
    let top: Vec<u32> = report.counters.iter().take(2).map(|c| c.unit_id).collect();
    assert!(top.contains(&MELTING_POINT), "{:?}", report.counters);
    assert!(top.contains(&STEEL_BALL), "{:?}", report.counters);
    let melting = &report
        .counters
        .iter()
        .find(|c| c.unit_id == MELTING_POINT)
        .unwrap();
    assert!((melting.eff_pct - 100.0).abs() < 1e-9);
    assert!((melting.val_per_100 - 25.0).abs() < 1e-9);
    assert_eq!(melting.placement, Some(Placement::Backline));
    assert_eq!(melting.reason, "Ramping beam melts Giants");
    assert_eq!(melting.target_name, "Fortress");
    for name in ["Rhino", "Scorpion", "Sandworm"] {
        let avoid = report.avoid.iter().find(|a| a.unit_name == name);
        let avoid = avoid.unwrap_or_else(|| panic!("{name} is not in {:?}", report.avoid));
        assert_eq!(avoid.enemy_names, ["Fortress"]);
        assert!((avoid.share_pct - 100.0).abs() < 1e-9);
    }
    assert!(
        report
            .counters
            .iter()
            .all(|c| report.avoid.iter().all(|a| a.unit_id != c.unit_id))
    );
}

#[test]
fn missing_aerial_specialization_improves_the_wraith_matchup() {
    let enemy = [(7, 3, 1)];
    let equipped = BTreeMap::from([(7, vec![3207])]);
    let missing = BTreeMap::from([(7, vec![407])]);
    let known = evaluate_live_calculator(&enemy, &[], Some(&missing), None);
    assert!(
        known
            .enemy_techs
            .iter()
            .any(|tech| tech.unit_name == "Mustang"
                && tech.tech_name == "Aerial Specialization"
                && !tech.equipped)
    );
    let unknown = evaluate_live_calculator(&enemy, &[], None, None);
    let equipped = evaluate_live_calculator(&enemy, &[], Some(&equipped), None);
    assert!(unknown.enemy_techs.is_empty());
    assert!(equipped.enemy_techs.iter().all(|tech| tech.equipped));
    assert!(fit(&known, WRAITH) > fit(&unknown, WRAITH));
    assert!(fit(&known, WRAITH) > fit(&equipped, WRAITH));
}

#[test]
fn a_bought_anti_air_tech_overrides_a_missing_loadout_entry() {
    // The loadout reports Aerial Specialization as missing, but the log shows the purchase.
    let missing = BTreeMap::from([(MUSTANG, vec![407])]);
    let mut side = LiveSide::from_army(&[(MUSTANG, 3, 1)], Some(&missing));
    let gap = evaluate_live(&side, &LiveSide::default(), None);
    side.bought_techs = BTreeMap::from([(MUSTANG, vec![3207])]);
    let bought = evaluate_live(&side, &LiveSide::default(), None);
    let equipped = evaluate_live_calculator(
        &[(MUSTANG, 3, 1)],
        &[],
        Some(&BTreeMap::from([(MUSTANG, vec![3207])])),
        None,
    );
    assert!(fit(&bought, WRAITH) < fit(&gap, WRAITH));
    assert!(fit(&bought, WRAITH) <= fit(&equipped, WRAITH));
    let note = bought.enemy_techs[0].note();
    assert_eq!(note, "Enemy Mustang bought Aerial Specialization");
    // A bought tech is known without a loadout.
    side.loadout = None;
    let report = evaluate_live(&side, &LiveSide::default(), None);
    assert!(!report.enemy_techs.is_empty());
    assert!(report.enemy_techs.iter().all(|tech| tech.bought));
}

#[test]
fn higher_level_squads_weigh_more_in_the_counter_score() {
    // Fortress and Mustang at equal squad counts; levelling the Fortress favours its counter.
    let even = evaluate_live_calculator(&[(FORTRESS, 1, 1), (MUSTANG, 4, 1)], &[], None, None);
    let levelled = evaluate_live_calculator(&[(FORTRESS, 1, 5), (MUSTANG, 4, 1)], &[], None, None);
    assert!(fit(&levelled, MELTING_POINT) > fit(&even, MELTING_POINT));
}

#[test]
fn logged_positions_drive_the_round_estimate() {
    let side = |unit, y| LiveSide {
        squads: vec![tb_analysis::live_calc::LiveSquadInput {
            unit_id: unit,
            level: 1,
            position: Some((0.0, y)),
            estimated: false,
        }],
        ..LiveSide::default()
    };
    let near = evaluate_live(&side(10, 40.0), &side(18, -40.0), None);
    let far = evaluate_live(&side(10, 290.0), &side(18, -290.0), None);
    assert!(near.round_win_prob.is_some() && far.round_win_prob.is_some());
    assert_eq!(near.sim_positions, SimPositions::Exact);

    let mut mixed = side(18, -40.0);
    mixed.squads.push(tb_analysis::live_calc::LiveSquadInput {
        unit_id: 18,
        level: 1,
        position: Some((40.0, -120.0)),
        estimated: true,
    });
    let own_estimated = evaluate_live(&side(10, 40.0), &mixed, None);
    assert_eq!(own_estimated.sim_positions, SimPositions::Mixed);
    mixed.squads[1].position = None;
    assert_eq!(
        evaluate_live(&side(10, 40.0), &mixed, None).sim_positions,
        SimPositions::DefaultFormations
    );
}

#[test]
fn two_armies_produce_a_simulation_and_round_win_probability() {
    // Crawlers cannot hit Wraiths, even at a higher level.
    let enemy = [(10, 2, 2)];
    let own = [(18, 2, 1)];
    let report = evaluate_live_calculator(&enemy, &own, None, None);
    assert!((0.0..1.0).contains(&report.round_win_prob.unwrap()));
    assert_eq!(report.sim_winner, Some(0));
    assert!(report.sim_value_diff.unwrap() > 0.0);

    let reversed = evaluate_live_calculator(&own, &enemy, None, None);
    assert!(
        (report.round_win_prob.unwrap() + reversed.round_win_prob.unwrap() - 1.0).abs() < 1e-12
    );
    assert!(
        evaluate_live_calculator(&enemy, &[], None, None)
            .round_win_prob
            .is_none()
    );
}

#[test]
fn replay_matchup_index_reports_deltas_and_hides_small_samples() {
    let mut index = ReplayMatchupIndex::default();
    // Melting Point beats Fortress three times and loses once; spam counts once per round.
    for _ in 0..3 {
        index.record_round(vec![MELTING_POINT, MELTING_POINT], vec![FORTRESS]);
    }
    index.record_round(vec![FORTRESS], vec![MELTING_POINT]);
    // Steel Ball meets Fortress only twice.
    index.record_round(vec![FORTRESS], vec![STEEL_BALL, STEEL_BALL]);
    index.record_round(vec![FORTRESS], vec![STEEL_BALL]);

    let good = index.empirical_delta(MELTING_POINT, &[FORTRESS]).unwrap();
    assert_eq!(good.rounds, 4);
    assert!((good.win_rate - 4.0 / 6.0).abs() < 1e-12);
    assert!(good.delta_pct > 0.0);

    let bad = index.empirical_delta(FORTRESS, &[MELTING_POINT]).unwrap();
    assert_eq!(bad.rounds, 4);
    assert!(bad.delta_pct < 0.0, "{bad:?}");

    assert!(index.empirical_delta(STEEL_BALL, &[FORTRESS]).is_none());
    assert!(
        index
            .empirical_delta(MELTING_POINT, &[STEEL_BALL])
            .is_none()
    );
}
