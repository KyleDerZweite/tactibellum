//! Boards written for the game, read back by both parsers.

use std::sync::atomic::AtomicBool;

use tb_domain::{MatchMode, MatchSnapshot, PatchData, PlayerRoundState, RoundSnapshot};
use tb_grbr::{ReplayDocument, ReplayError};

const CURRENT: [&[u8]; 3] = [
    include_bytes!("../../../../fixtures/replays/2409/match-clean-2409.grbr"),
    include_bytes!("../../../../fixtures/replays/2409/match-equipment-unknown-2409.grbr"),
    include_bytes!("../../../../fixtures/replays/2409/match-reversal-2409.grbr"),
];
const OLDER: [&[u8]; 6] = [
    include_bytes!("../../../../fixtures/replays/ranked-2340.grbr"),
    include_bytes!("../../../../fixtures/replays/ranked-2367.grbr"),
    include_bytes!("../../../../fixtures/replays/ranked-2379.grbr"),
    include_bytes!("../../../../fixtures/replays/draws-2379.grbr"),
    include_bytes!("../../../../fixtures/replays/draw-final-2379.grbr"),
    include_bytes!("../../../../fixtures/replays/snapshot-2386.grbr"),
];

fn parse(replay: &[u8]) -> MatchSnapshot {
    tb_grbr::parse_replay(replay, "", Some(PatchData::bundled())).expect("fixture parses")
}

fn export(game: &MatchSnapshot, round: &RoundSnapshot) -> Result<Vec<u8>, String> {
    let [blue, red] = game.meta.players.as_slice() else {
        panic!("fixture is not a duel");
    };
    let map = game.meta.map_id.as_deref().and_then(|id| id.parse().ok());
    tb_combat::board_replay(round, &blue.id, &red.id, map).map_err(|e| e.to_string())
}

/// Our own reading of a generated file. `parse_replay` refuses it on purpose.
fn read_back(file: &[u8]) -> MatchSnapshot {
    let document = ReplayDocument::parse(file).expect("generated file parses");
    assert!(document.is_generated());
    let raw = document.normalize("").expect("generated file normalizes");
    tb_grbr::reconstruct(&raw, Some(PatchData::bundled()))
}

type Squad = (String, u8, i64, i64, bool, Vec<i32>, Vec<String>);

fn squads(state: &PlayerRoundState) -> Vec<Squad> {
    let mut all: Vec<_> = state
        .units
        .iter()
        .map(|u| {
            let mut techs = u.tech_ids.clone();
            techs.sort();
            (
                u.unit_id.clone(),
                u.level,
                u.x.round() as i64,
                u.y.round() as i64,
                u.orientation == Some(90.0),
                u.item_ids.clone(),
                techs,
            )
        })
        .collect();
    all.sort();
    all
}

fn devices(state: &PlayerRoundState) -> Vec<(String, i64, i64)> {
    let mut all: Vec<_> = state
        .devices
        .iter()
        .filter_map(|d| {
            let at = d.position?;
            Some((d.id.clone(), at.x.round() as i64, at.y.round() as i64))
        })
        .collect();
    all.sort();
    all
}

#[test]
fn a_written_board_reads_back_unchanged() {
    let (mut written, mut refused) = (0, Vec::new());
    for (n, replay) in CURRENT.iter().chain(&OLDER).enumerate() {
        let game = parse(replay);
        assert_eq!(game.meta.mode, MatchMode::OneVsOne);
        for round in &game.rounds {
            let file = match export(&game, round) {
                Ok(file) => file,
                Err(reason) => {
                    refused.push((n, round.round_number, reason));
                    continue;
                }
            };
            written += 1;
            let back = read_back(&file);
            assert_eq!(back.meta.map_id, game.meta.map_id);
            let last = back.rounds.last().unwrap();
            assert_eq!(last.round_number, round.round_number);
            for (player, id) in game.meta.players.iter().zip(["1", "2"]) {
                let (was, is) = (&round.players[&player.id], &last.players[id]);
                let at = format!("fixture {n} round {} player {id}", round.round_number);
                assert_eq!(squads(is), squads(was), "{at}");
                assert_eq!(devices(is), devices(was), "{at}");
                assert_eq!(is.reactor_hp, was.reactor_hp, "{at}");
                let spells = |s: &PlayerRoundState| -> Vec<_> {
                    s.active_spells
                        .iter()
                        .filter(|spell| spell.id != "1100001" && spell.id != "900001")
                        .map(|spell| (spell.id.clone(), spell.position))
                        .collect()
                };
                assert_eq!(spells(is), spells(was), "{at}");
            }
        }
    }
    println!("{written} written, refused: {refused:#?}");
    assert!(written > 40, "{written} boards written");
}

/// The engine fights the board in the file and gets the damage the game recorded.
#[test]
fn the_engine_reads_the_same_fight_from_the_file() {
    let mut fights = Vec::new();
    for replay in CURRENT {
        let game = parse(replay);
        let ids = [&game.meta.players[0].id, &game.meta.players[1].id];
        for round in &game.rounds {
            let dealt = |id: &str| round.outcome.as_ref()?.player(id)?.damage_dealt;
            let (Some(to_blue), Some(to_red), Ok(file)) =
                (dealt(ids[1]), dealt(ids[0]), export(&game, round))
            else {
                continue;
            };
            fights.push((round.round_number, [to_blue, to_red], file));
        }
    }
    let total = fights.len();
    let same: usize = std::thread::scope(|scope| {
        let runs: Vec<_> = fights
            .into_iter()
            .map(|(round, recorded, file)| {
                scope.spawn(move || {
                    let layout = tb_combat::read_board_replay(&file).unwrap();
                    let damage = tb_combat::fight(layout, &AtomicBool::new(false)).unwrap();
                    let same = damage.map(i64::from) == recorded.map(|hp| hp as i64);
                    if !same {
                        println!("round {round}: recorded {recorded:?}, file {damage:?}");
                    }
                    same
                })
            })
            .collect();
        runs.into_iter()
            .map(|run| usize::from(run.join().unwrap()))
            .sum()
    });
    println!("{same} of {total} fights unchanged");
    assert_eq!(same, total);
}

#[test]
fn a_written_board_names_no_player_and_is_no_match() {
    const NAME: &str = "Kestrel & Söhne";
    const ID: &str = "281474976712345678";
    const BATTLE: &str = "20261129--67952890";
    let xml = std::str::from_utf8(CURRENT[0])
        .unwrap()
        .replace("Player A", "Kestrel &amp; Söhne")
        .replace("900101", ID)
        .replace("20260101--00000001", BATTLE);
    let game = parse(xml.as_bytes());
    assert_eq!(game.meta.players[0].name, NAME);
    let file = export(&game, &game.rounds[2]).unwrap();
    let text = String::from_utf8_lossy(&file);
    for private in ["Kestrel", "Player B", ID, "900102", BATTLE] {
        assert!(!text.contains(private), "{private}");
    }
    let document = ReplayDocument::parse(&file).unwrap();
    let wrapper = document.wrapper().expect("native wrapper is intact");
    assert_eq!(wrapper.battle_id, "layout");
    assert_eq!(wrapper.players, [(1, "blue"), (2, "red")]);
    assert_eq!(
        tb_grbr::parse_replay(&file, "", None),
        Err(ReplayError::Generated)
    );
    // A renamed battle still gives itself away by its placeholder players.
    let renamed = text.replace(">layout<", ">20261129--1<");
    assert_eq!(
        tb_grbr::parse_replay(renamed.as_bytes(), "", None),
        Err(ReplayError::Generated)
    );
    assert!(!ReplayDocument::parse(CURRENT[0]).unwrap().is_generated());
}

/// The game hands out a specialist's squad on top of the recorded round, so the file must not
/// hold it twice. No duel fixture has such a round, so this one is made up.
#[test]
fn a_specialist_squad_stays_a_delivery() {
    let mut game = parse(CURRENT[0]);
    let id = game.meta.players[0].id.clone();
    let mut round = game.rounds.remove(1);
    assert_eq!(round.round_number, 2);
    let state = round.players.get_mut(&id).unwrap();
    // Marksman Specialist: a level 3 squad in round 2.
    state.specialist_id = Some("20029".to_owned());
    state.active_officer_ids = vec!["20029".to_owned()];
    let sold = export(&game, &round).expect("a sold delivery exports");
    let state = round.players.get_mut(&id).unwrap();
    assert_eq!(
        read_back(&sold).rounds.last().unwrap().players["1"]
            .units
            .len(),
        state.units.len()
    );

    let mut squad = state.units[0].clone();
    squad.instance_id = "40".to_owned();
    squad.unit_id = tb_combat::unit_type_id("marksman").unwrap();
    squad.level = 4;
    squad.status = tb_domain::UnitStatus::New;
    (squad.x, squad.y, squad.orientation) = (0.0, -200.0, Some(0.0));
    squad.tech_ids.clear();
    squad.item_ids.clear();
    squad.item_id = None;
    state.units.push(squad);
    let expected = squads(state);
    let kept = export(&game, &round).expect("a kept delivery exports");
    assert_eq!(
        squads(&read_back(&kept).rounds.last().unwrap().players["1"]),
        expected
    );
    let layout = serde_json::to_value(tb_combat::read_board_replay(&kept).unwrap()).unwrap();
    let delivered: Vec<_> = layout["blue"]["units"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|unit| unit["source"] == "delivered")
        .collect();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0]["level"], 4);
}
