//! A single board written as a replay file that the game can open.
//!
//! The engine's layout writer produces the file. It names the players `blue` and `red`, gives
//! them the IDs 1 and 2 and uses a fixed battle ID, so nothing in it identifies a player.
//! [`tb_grbr::ReplayDocument::is_generated`] recognizes the result.
//!
//! Two things differ from the layout the simulator fights:
//!
//! - Every squad opens the round in place. The engine's writer adds squads bought this round
//!   through commands, which a player who takes over before those commands would not get.
//! - Reactor HP, unlocked units and the equipped techs are filled in. A fight does not need
//!   them, a player who continues the round does.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use mechcore_document::economy::Economy;
use mechcore_document::layout_replay::layout_replay;
use mechcore_document::{Layout, Side, UnitSource, compile_layout, game_build};
use tb_domain::{PlayerRoundState, RoundSnapshot};

use crate::{Deployment, adapter};

/// Why a board has no replay file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BoardReplayError {
    #[error("Both armies are required.")]
    MissingArmy,
    /// The engine's reason, in its own words.
    #[error("{0}")]
    Unsupported(String),
}

/// Writes the board after deployment as a replay whose last round is this one.
pub fn board_replay(
    round: &RoundSnapshot,
    blue: &str,
    red: &str,
    map_id: Option<i32>,
) -> Result<Vec<u8>, BoardReplayError> {
    let players = [blue, red].map(|id| round.players.get(id));
    let [Some(blue_state), Some(red_state)] = players else {
        return Err(BoardReplayError::MissingArmy);
    };
    if blue_state.units.is_empty() || red_state.units.is_empty() {
        return Err(BoardReplayError::MissingArmy);
    }
    let layout = settled_layout(round, blue, red, map_id).map_err(BoardReplayError::Unsupported)?;
    let plan = compile_layout(layout).map_err(BoardReplayError::Unsupported)?;
    let file = layout_replay(&plan, game_build()).map_err(BoardReplayError::Unsupported)?;
    continue_from(&file, [blue_state, red_state])
        .ok_or_else(|| BoardReplayError::Unsupported("unexpected replay layout".to_owned()))
}

/// The board with every squad already standing as the round opens.
fn settled_layout(
    round: &RoundSnapshot,
    blue: &str,
    red: &str,
    map_id: Option<i32>,
) -> Result<Layout, String> {
    let mut layout = adapter::from_snapshot(round, blue, red, map_id)?;
    let seed = [blue, red]
        .iter()
        .find_map(|id| round.players.get(*id)?.checkpoint.system_seed)
        .and_then(|seed| i32::try_from(seed).ok());
    layout.seed = seed.or(layout.seed);
    let economy = Economy::embedded()?;
    for side in [&mut layout.blue, &mut layout.red] {
        settle(side, economy, layout.round);
    }
    Ok(layout)
}

fn settle(side: &mut Side, economy: &Economy, round: i32) {
    // The game itself hands out a specialist's squad as the round opens, on top of the
    // snapshot, so that squad must stay a delivery.
    let delivery = side.officers.iter().find_map(|officer| {
        let row = economy.officer(*officer)?;
        row.opening_unit
            .filter(|_| row.active_round.contains(&round))
    });
    let delivered = delivery.and_then(|squad| {
        let (name, _) = mechcore_document::unit_type_from_id(squad.unit)?;
        side.units.iter().position(|unit| {
            unit.source == UnitSource::Joined
                && unit.type_name == name
                && unit.level.unwrap_or(1) >= squad.level
        })
    });
    for (at, unit) in side.units.iter_mut().enumerate() {
        unit.source = if delivered == Some(at) {
            UnitSource::Delivered
        } else {
            UnitSource::Legacy
        };
    }
    let next = side.units.iter().map(|unit| unit.index + 1).max();
    if let Some(at) = delivered {
        // The delivery takes the index after every squad that opens the round.
        let last = side.units.len() - 1;
        side.units[at..].rotate_left(1);
        side.units[last].index = next.unwrap_or(0);
    } else if delivery.is_some() {
        // The player sold the squad. The file has the game sell it again.
        side.recovered = vec![next.unwrap_or(0)];
    }
}

/// Fills in what a player needs to continue the round. `None` when the file does not have the
/// shape the pinned writer produces.
fn continue_from(file: &[u8], players: [&PlayerRoundState; 2]) -> Option<Vec<u8>> {
    const OPEN: &[u8] = b"\xef\xbb\xbf<?xml";
    const CLOSE: &[u8] = b"</BattleRecord>";
    let start = file.windows(OPEN.len()).position(|w| w == OPEN)?;
    let end = file.windows(CLOSE.len()).rposition(|w| w == CLOSE)? + CLOSE.len();
    let xml = std::str::from_utf8(&file[start..end]).ok()?;
    let head = file[..start].strip_suffix(length_prefix(xml.len()).as_slice())?;

    let mut records = xml.split("<PlayerRecord>");
    let mut out = records.next()?.to_owned();
    for player in players {
        let _ = write!(
            out,
            "<PlayerRecord>{}",
            continue_player(records.next()?, player)?
        );
    }
    if records.next().is_some() {
        return None;
    }
    let mut bytes = head.to_vec();
    bytes.extend(length_prefix(out.len()));
    bytes.extend_from_slice(out.as_bytes());
    bytes.extend_from_slice(&file[end..]);
    Some(bytes)
}

fn continue_player(record: &str, player: &PlayerRoundState) -> Option<String> {
    let mut out = record.to_owned();
    // The last round is the exported one. Edit it first, its offsets come last.
    let unlocked: String = player
        .unlocked_units
        .iter()
        .filter_map(|id| id.parse::<i32>().ok())
        .filter(|id| mechcore_document::unit_type_from_id(*id).is_some())
        .map(|id| format!("<int>{id}</int>"))
        .collect();
    if !unlocked.is_empty() {
        const NONE: &str = "<unlockedUnits />";
        let at = out.rfind(NONE)?;
        let list = format!("<unlockedUnits>{unlocked}</unlockedUnits>");
        out.replace_range(at..at + NONE.len(), &list);
    }
    if let Some(hp) = player.reactor_hp.filter(|hp| (1..=100_000).contains(hp)) {
        const FULL: &str = "<reactorCore>4500</reactorCore>";
        let at = out.rfind(FULL)?;
        out.replace_range(
            at..at + FULL.len(),
            &format!("<reactorCore>{hp}</reactorCore>"),
        );
        const MAX: &str = "<MaxReactorCore>4500</MaxReactorCore>";
        let at = out.find(MAX)?;
        let max = hp.max(4500);
        out.replace_range(
            at..at + MAX.len(),
            &format!("<MaxReactorCore>{max}</MaxReactorCore>"),
        );
    }
    let from = out.find("<unitDatas")?;
    let to = out.find("<style>")?;
    out.replace_range(from..to, &loadout(player));
    Some(out)
}

/// The equipped techs plus everything researched, one row per unit.
fn loadout(player: &PlayerRoundState) -> String {
    let mut rows: BTreeMap<i32, Vec<i32>> = player.checkpoint.loadout.clone();
    for unit in &player.units {
        let Ok(id) = unit.unit_id.parse() else {
            continue;
        };
        rows.entry(id)
            .or_default()
            .extend(unit.tech_ids.iter().filter_map(|t| t.parse::<i32>().ok()));
    }
    let mut xml = String::from("<unitDatas>");
    for (unit, techs) in &mut rows {
        // Recordings of older builds can name units and techs that no longer exist.
        techs.retain(|tech| mechcore_document::names::technology_owner(*tech) == Some(*unit));
        let mut seen = std::collections::BTreeSet::new();
        techs.retain(|tech| seen.insert(*tech));
        if techs.is_empty() {
            continue;
        }
        let _ = write!(xml, "<unitData><id>{unit}</id><techs>");
        for tech in techs {
            let _ = write!(xml, "<tech data=\"{tech}\" />");
        }
        xml.push_str("</techs><unlockedTechs /></unitData>");
    }
    xml.push_str("</unitDatas>");
    xml
}

/// The board in a file from [`board_replay`], as the engine reads it. The engine accepts only
/// files that its own writer reproduces exactly, so the fields added for the player are taken
/// out again first.
pub fn read_board_replay(file: &[u8]) -> Result<Deployment, String> {
    let xml = tb_grbr::envelope::xml_text(file).map_err(|e| e.to_string())?;
    let mut plain = String::new();
    for (n, record) in xml.split("<PlayerRecord>").enumerate() {
        if n == 0 {
            plain.push_str(record);
            continue;
        }
        plain.push_str("<PlayerRecord>");
        plain.push_str(&fight_only(record).ok_or("unexpected replay layout")?);
    }
    let round = mechcore_document::record::select_round(plain.as_bytes(), None)?.round;
    mechcore_document::layout_replay::read(plain.as_bytes(), round).map(Deployment)
}

/// The inner part of the last or first element called `name`.
fn element(xml: &str, name: &str, last: bool) -> Option<std::ops::Range<usize>> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    let from = if last {
        xml.rfind(&open)
    } else {
        xml.find(&open)
    }?;
    let to = from + xml[from..].find(&close)? + close.len();
    Some(from..to)
}

fn fight_only(record: &str) -> Option<String> {
    let mut out = record.to_owned();
    if let Some(range) = element(&out, "unlockedUnits", true) {
        out.replace_range(range, "<unlockedUnits />");
    }
    let range = element(&out, "reactorCore", true)?;
    out.replace_range(range, "<reactorCore>4500</reactorCore>");
    let range = element(&out, "MaxReactorCore", false)?;
    out.replace_range(range, "<MaxReactorCore>4500</MaxReactorCore>");
    // The writer lists only researched techs, in the order of the round's own list.
    let researched = element(&out, "activeTechnologies", true).map_or_else(
        || "<unitDatas />".to_owned(),
        |range| {
            out[range]
                .replace("activeTechnologies", "unitDatas")
                .replace("UnitData>", "unitData>")
        },
    );
    let range = element(&out, "unitDatas", false)?;
    out.replace_range(range, &researched);
    Some(out)
}

/// A .NET string length: seven bits per byte, low bits first.
fn length_prefix(mut length: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let low = (length & 0x7f) as u8;
        length >>= 7;
        if length == 0 {
            bytes.push(low);
            return bytes;
        }
        bytes.push(low | 0x80);
    }
}
