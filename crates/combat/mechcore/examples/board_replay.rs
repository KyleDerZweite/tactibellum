//! Write one round of a duel as a replay for the game:
//! `cargo run -p tb-combat --example board_replay -- <in.grbr> <round> <new.grbr>`

use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, round, output] = args.as_slice() else {
        eprintln!("usage: board_replay <in.grbr> <round> <new.grbr>");
        std::process::exit(2);
    };
    let bytes = std::fs::read(input).expect("readable replay");
    let game = tb_grbr::parse_replay(&bytes, "", Some(tb_domain::PatchData::bundled()))
        .expect("supported replay");
    let [blue, red] = game.meta.players.as_slice() else {
        panic!("not a duel");
    };
    let round = game
        .round(round.parse().expect("round number"))
        .expect("recorded round");
    let map = game.meta.map_id.as_deref().and_then(|id| id.parse().ok());
    let file = tb_combat::board_replay(round, &blue.id, &red.id, map).expect("complete board");
    std::fs::File::create_new(output)
        .and_then(|mut out| out.write_all(&file))
        .expect("new output file");
    for (side, player) in [("blue", blue), ("red", red)] {
        println!("{side}");
        for unit in &round.players[&player.id].units {
            println!(
                "  unit {} level {} at ({}, {}) items {:?} techs {:?}",
                unit.unit_id, unit.level, unit.x, unit.y, unit.item_ids, unit.tech_ids
            );
        }
    }
}
