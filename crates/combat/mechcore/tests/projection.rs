//! Replay-to-layout projection against fights recorded by the game.
//!
//! The three winner flips come from `qbisi/mechcore#1682`. The recorded damage was
//! reproduced there by playing the native replays in the game.

use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};
use tb_combat::Deployment;
use tb_domain::{MatchSnapshot, PatchData};

const EQUIPMENT: &[u8] =
    include_bytes!("../../../../fixtures/replays/2409/match-equipment-unknown-2409.grbr");
const REVERSAL: &[u8] =
    include_bytes!("../../../../fixtures/replays/2409/match-reversal-2409.grbr");

struct Case {
    replay: &'static [u8],
    round: u32,
    seed: i32,
    damage: [i32; 2],
}

const CLEAN: &[u8] = include_bytes!("../../../../fixtures/replays/2409/match-clean-2409.grbr");

const LARGEST_FLIP: Case = Case {
    replay: EQUIPMENT,
    round: 8,
    seed: 730_457_691,
    damage: [1278, 0],
};
const HEAVY_ARMOR_FLIP: Case = Case {
    replay: REVERSAL,
    round: 4,
    seed: 639_208_845,
    damage: [0, 460],
};
const ELITE_MUSTANG_FLIP: Case = Case {
    replay: EQUIPMENT,
    round: 5,
    seed: 730_457_691,
    damage: [85, 0],
};

fn parse(replay: &[u8]) -> MatchSnapshot {
    tb_grbr::parse_replay(replay, "", Some(PatchData::bundled())).expect("fixture replay parses")
}

/// The fallback that rebuilds a layout from the reconstructed board.
fn project_board(game: &MatchSnapshot, round: u32, seed: i32) -> Deployment {
    let [blue, red] = game.meta.players.as_slice() else {
        panic!("fixture is not a duel");
    };
    let map = game.meta.map_id.as_deref().and_then(|id| id.parse().ok());
    let round = game.round(round).expect("round exists");
    let mut layout =
        tb_combat::from_snapshot(round, &blue.id, &red.id, map).expect("board projects");
    layout.apply_recorded_seed(Some(seed));
    layout
}

fn from_board(case: &Case) -> Deployment {
    assert_eq!(tb_combat::recorded_seed(case.replay), Some(case.seed));
    project_board(&parse(case.replay), case.round, case.seed)
}

fn document(layout: &Deployment) -> Value {
    serde_json::to_value(layout).expect("layout serializes")
}

fn wall(x: i32) -> Value {
    json!([{"name": "defensive_wall", "index": 0, "position": {"x": x, "y": -55}}])
}

fn level(side: &Value, index: i32) -> i64 {
    side["units"]
        .as_array()
        .expect("units")
        .iter()
        .find(|unit| unit["index"] == index)
        .expect("unit index")["level"]
        .as_i64()
        .unwrap_or(1)
}

#[test]
fn board_projection_keeps_map_walls() {
    for (case, blue, red) in [
        (&LARGEST_FLIP, 140, -140),
        (&HEAVY_ARMOR_FLIP, 140, 140),
        (&ELITE_MUSTANG_FLIP, 140, -140),
    ] {
        let layout = document(&from_board(case));
        assert_eq!(layout["seed"], case.seed);
        assert_eq!(layout["blue"]["constructions"], wall(blue));
        assert_eq!(layout["red"]["constructions"], wall(red));
    }
}

#[test]
fn board_projection_keeps_officers_taken_this_round() {
    let layout = document(&from_board(&HEAVY_ARMOR_FLIP));
    assert_eq!(
        layout["red"]["officers"],
        json!(["basic_equipment_specialist", "mass_produced_heavy_armor"])
    );
    let layout = document(&from_board(&ELITE_MUSTANG_FLIP));
    assert_eq!(
        layout["blue"]["officers"],
        json!(["fortified_specialist", "elite_mustang"])
    );
    assert_eq!(
        layout["red"]["officers"],
        json!(["quick_supply_specialist", "advanced_defensive_tactics"])
    );
}

#[test]
fn board_projection_applies_unit_specific_recruit_levels() {
    let layout = document(&from_board(&ELITE_MUSTANG_FLIP));
    assert_eq!(level(&layout["blue"], 16), 2);
    assert_eq!(level(&layout["blue"], 17), 2);
    // The Crawlers bought in the same round are not covered by Elite Mustang.
    assert_eq!(level(&layout["blue"], 18), 1);
}

/// A Shield Airdrop from an earlier round decides round 10 of the reversal match.
#[test]
fn board_projection_keeps_standing_shields() {
    let layout = document(&from_board(&Case {
        replay: REVERSAL,
        round: 10,
        seed: 639_208_845,
        damage: [36, 100],
    }));
    let standing: Vec<_> = layout["red"]["battle_skills"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry.get("standing").is_some())
        .collect();
    assert_eq!(
        standing,
        [&json!({"name": "shield_airdrop", "standing": {"position": {"x": -97, "y": -126}}})]
    );
}

/// Every 2409 fixture round with recorded reactor damage, through both projections: the
/// reconstructed board and the engine's own reading of the recorded commands.
#[test]
fn recorded_2409_fights_settle_at_the_recorded_damage() {
    let mut fights = Vec::new();
    for replay in [CLEAN, EQUIPMENT, REVERSAL] {
        let game = parse(replay);
        let seed = tb_combat::recorded_seed(replay).unwrap();
        let mut commands = tb_combat::replay(replay).unwrap();
        let [blue, red] = game.meta.players.as_slice() else {
            panic!("fixture is not a duel");
        };
        for round in &game.rounds {
            let dealt = |id: &str| round.outcome.as_ref()?.player(id)?.damage_dealt;
            if let (Some(to_blue), Some(to_red)) = (dealt(&red.id), dealt(&blue.id)) {
                let n = round.round_number;
                let damage = [to_blue, to_red].map(|hp| i32::try_from(hp).unwrap());
                let board = project_board(&game, n, seed);
                let native = commands.remove(&n).unwrap().unwrap();
                fights.push((seed, n, damage, board, native));
            }
        }
    }
    assert_eq!(fights.len(), 25);
    for flip in [&LARGEST_FLIP, &HEAVY_ARMOR_FLIP, &ELITE_MUSTANG_FLIP] {
        assert!(fights.iter().any(|(seed, round, damage, ..)| {
            (*seed, *round, *damage) == (flip.seed, flip.round, flip.damage)
        }));
    }
    std::thread::scope(|scope| {
        for (_, round, damage, board, native) in fights {
            scope.spawn(move || {
                // Fights are deterministic, so equal layouts need only one.
                let same = document(&board) == document(&native);
                for layout in std::iter::once(board).chain((!same).then_some(native)) {
                    let settled = tb_combat::fight(layout, &AtomicBool::new(false)).unwrap();
                    assert_eq!(settled, damage, "round {round}");
                }
            });
        }
    });
}
