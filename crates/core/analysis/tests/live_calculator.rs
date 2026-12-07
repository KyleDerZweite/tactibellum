use std::collections::BTreeMap;

use tb_analysis::live_calc::evaluate_live_calculator;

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
    let wraith_fit = |report: &tb_analysis::live_calc::LiveEvaluation| {
        report
            .counters
            .iter()
            .find(|c| c.unit_id == 18)
            .map_or(0.0, |c| c.fit)
    };
    assert!(wraith_fit(&known) > wraith_fit(&unknown));
    assert!(wraith_fit(&known) > wraith_fit(&equipped));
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
