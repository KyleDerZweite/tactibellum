use tb_board::{Augmentation, BOUNDS, Side, board_side, has_standard_board};
use tb_domain::{MatchSnapshot, PatchData, Position};

fn snapshot(name: &str) -> MatchSnapshot {
    let path = format!(
        "{}/../../../fixtures/replays/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let bytes = std::fs::read(&path).expect("fixture replay readable");
    tb_grbr::parse_replay(&bytes, name, Some(PatchData::bundled())).expect("fixture replay parses")
}

#[test]
fn players_deploy_on_opposite_sides_of_the_standard_board() {
    for name in [
        "ranked-2379.grbr",
        "draws-2379.grbr",
        "draw-final-2379.grbr",
    ] {
        let m = snapshot(name);
        assert!(has_standard_board(&m), "{name}");
        let (a, b) = (&m.meta.players[0].id, &m.meta.players[1].id);
        assert_eq!(board_side(&m, a).opposite(), board_side(&m, b), "{name}");
    }
    assert!(!has_standard_board(&snapshot("brawl-2379.grbr")));
}

#[test]
fn every_augmentation_keeps_real_units_on_the_board_and_round_trips() {
    let m = snapshot("ranked-2379.grbr");
    let (a, b) = (m.meta.players[0].id.as_str(), m.meta.players[1].id.as_str());
    let south = if board_side(&m, a) == Side::South {
        a
    } else {
        b
    };
    for round in &m.rounds {
        for augmentation in Augmentation::ALL {
            let view = augmentation.round(round);
            assert_eq!(augmentation.round(&view), *round);
            let (player_a, _) = augmentation.players(south, if south == a { b } else { a });
            for (id, state) in &view.players {
                for unit in state.units.iter().filter(|u| u.position_known) {
                    let at = Position {
                        x: unit.x,
                        y: unit.y,
                    };
                    assert!(BOUNDS.contains(at), "{at:?}");
                    if round.round_number == 1 {
                        // Before flanks open, player A of every view deploys in the south.
                        assert_eq!(unit.y < 0.0, id == player_a, "round 1 {augmentation:?}");
                    }
                }
            }
        }
    }
}
