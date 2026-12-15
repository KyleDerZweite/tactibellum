//! Privacy-safe regression test for issue #73 (overconfidence on a 2386 1v1 replay).

use tb_analysis::surrogate::SurrogateModel;
use tb_domain::{FightResult, PatchData};

const FIXTURE: &[u8] = include_bytes!("../../../fixtures/replays/overconfidence-2386.grbr");

#[test]
fn overconfidence_fixture_is_minimized_and_parses_with_grbr_and_combat() {
    let xml = std::str::from_utf8(FIXTURE).expect("fixture should be valid UTF-8 XML");
    assert!(
        !xml.contains("<CreateTime>"),
        "minimized fixture should omit CreateTime"
    );

    let snapshot = tb_grbr::parse_replay(
        FIXTURE,
        "overconfidence-2386.grbr",
        Some(PatchData::bundled()),
    )
    .expect("tb_grbr should parse overconfidence-2386.grbr");

    assert_eq!(snapshot.meta.game_version.as_deref(), Some("2386"));
    assert_eq!(snapshot.meta.players.len(), 2);
    assert_eq!(snapshot.meta.players[0].id, "900101");
    assert_eq!(snapshot.meta.players[0].name, "Player A");
    assert_eq!(snapshot.meta.players[1].id, "900102");
    assert_eq!(snapshot.meta.players[1].name, "Player B");

    assert_eq!(snapshot.rounds.len(), 8, "replay should record 8 rounds");

    let expected_a = [
        FightResult::Win,
        FightResult::Lose,
        FightResult::Lose,
        FightResult::Lose,
        FightResult::Lose,
        FightResult::Lose,
        FightResult::Lose,
        FightResult::Lose,
    ];
    let expected_b = [
        FightResult::Lose,
        FightResult::Win,
        FightResult::Win,
        FightResult::Win,
        FightResult::Win,
        FightResult::Win,
        FightResult::Win,
        FightResult::Win,
    ];

    for (idx, round) in snapshot.rounds.iter().enumerate() {
        assert_eq!(round.round_number, (idx + 1) as u32);
        let outcome = round.outcome.as_ref().unwrap_or_else(|| {
            panic!(
                "round {} should have a recorded outcome",
                round.round_number
            )
        });
        let a = outcome
            .player("900101")
            .and_then(|p| p.result)
            .expect("Player A should have a recorded result");
        let b = outcome
            .player("900102")
            .and_then(|p| p.result)
            .expect("Player B should have a recorded result");
        assert_eq!(
            a, expected_a[idx],
            "unexpected Player A result in round {}",
            round.round_number
        );
        assert_eq!(
            b, expected_b[idx],
            "unexpected Player B result in round {}",
            round.round_number
        );
    }

    let deployments = tb_combat::replay(FIXTURE)
        .expect("tb_combat::replay should parse overconfidence-2386.grbr");
    assert_eq!(
        deployments.len(),
        8,
        "tb_combat::replay should project all 8 rounds"
    );
}

#[test]
fn overconfidence_fixture_surrogate_scores_are_finite_and_direction_symmetric() {
    let snapshot = tb_grbr::parse_replay(
        FIXTURE,
        "overconfidence-2386.grbr",
        Some(PatchData::bundled()),
    )
    .expect("tb_grbr should parse overconfidence-2386.grbr");

    let model = SurrogateModel::baseline();

    for round_index in 0..snapshot.rounds.len() {
        let p0 = model
            .predict_round(&snapshot, round_index, 0)
            .unwrap_or_else(|| panic!("missing Player A prediction for round {}", round_index + 1));
        let p1 = model
            .predict_round(&snapshot, round_index, 1)
            .unwrap_or_else(|| panic!("missing Player B prediction for round {}", round_index + 1));

        assert!(
            p0.win_prob.is_finite() && (0.0..=1.0).contains(&p0.win_prob),
            "Player A win_prob must be finite in [0, 1], got {}",
            p0.win_prob
        );
        assert!(
            p1.win_prob.is_finite() && (0.0..=1.0).contains(&p1.win_prob),
            "Player B win_prob must be finite in [0, 1], got {}",
            p1.win_prob
        );
        for (label, value) in p0.drivers.iter().chain(p1.drivers.iter()) {
            assert!(
                value.is_finite(),
                "driver {label} should be finite, got {value}"
            );
        }
        assert!(
            (p0.win_prob + p1.win_prob - 1.0).abs() < 1e-6,
            "direction symmetry violated on round {}: p0={}, p1={}",
            round_index + 1,
            p0.win_prob,
            p1.win_prob
        );
    }

    let curve_a = model.predict_match_curve(&snapshot, 0);
    let curve_b = model.predict_match_curve(&snapshot, 1);
    assert_eq!(curve_a.len(), 8);
    assert_eq!(curve_b.len(), 8);

    for (idx, ((ra, pa), (rb, pb))) in curve_a.iter().zip(curve_b.iter()).enumerate() {
        let expected_round = (idx + 1) as u32;
        assert_eq!(*ra, expected_round);
        assert_eq!(*rb, expected_round);
        assert!(pa.is_finite() && (0.0..=1.0).contains(pa));
        assert!(pb.is_finite() && (0.0..=1.0).contains(pb));
        assert!(
            (pa + pb - 1.0).abs() < 1e-6,
            "match curve symmetry violated on round {expected_round}: pa={pa}, pb={pb}"
        );
    }
}
