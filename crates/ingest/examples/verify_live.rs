//! Privacy-safe verifier for `LiveLogParser` against a single `Player.log`.
//!
//! Reads one log file path from argv linewise and prints only anonymous match
//! metadata and peak squad counts (no player names, account/battle IDs, or paths).

use std::env;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::process::ExitCode;

use tb_domain::MatchMode;
use tb_domain::live::{LiveBoard, LiveSession, MatchRatings};
use tb_ingest::live_log::LiveLogParser;

#[derive(Debug, Default)]
struct PlayerSummary {
    seat: Option<u32>,
    team: Option<u32>,
    is_local: bool,
    peak_squads: usize,
}

#[derive(Debug, Default)]
struct MatchSummary {
    mode: Option<MatchMode>,
    local_seat: Option<u32>,
    players: Vec<PlayerSummary>,
    peak_center_squads: usize,
}

impl MatchSummary {
    fn observe(&mut self, session: &LiveSession) {
        if session.mode.is_some() {
            self.mode = session.mode;
        }
        if self.players.len() < session.players.len() {
            self.players
                .resize_with(session.players.len(), PlayerSummary::default);
        }
        for (slot, player) in self.players.iter_mut().zip(&session.players) {
            if player.seat.is_some() {
                slot.seat = player.seat;
            }
            if player.team.is_some() {
                slot.team = player.team;
            }
            if player.is_local {
                slot.is_local = true;
                if player.seat.is_some() {
                    self.local_seat = player.seat;
                }
            }
            slot.peak_squads = slot.peak_squads.max(active_squads(&player.board));
        }
        self.peak_center_squads = self
            .peak_center_squads
            .max(active_squads(&session.center_board));
    }
}

fn active_squads(board: &LiveBoard) -> usize {
    board.squads.iter().filter(|squad| !squad.sold).count()
}

fn format_opt_u32(value: Option<u32>) -> String {
    value
        .map(|n| n.to_string())
        .unwrap_or_else(|| "none".to_owned())
}

fn main() -> ExitCode {
    let mut args = env::args_os();
    let _bin = args.next();
    let Some(path) = args.next() else {
        eprintln!("usage: verify_live <Player.log>");
        return ExitCode::FAILURE;
    };
    if args.next().is_some() {
        eprintln!("usage: verify_live <Player.log>");
        return ExitCode::FAILURE;
    }

    let file = match File::open(&path) {
        Ok(file) => file,
        Err(err) => {
            eprintln!("failed to open log: {:?}", err.kind());
            return ExitCode::FAILURE;
        }
    };

    let mut reader = BufReader::new(file);
    let mut parser = LiveLogParser::default();
    let mut ratings = MatchRatings::new();
    let mut matches: Vec<MatchSummary> = Vec::new();
    let mut active_battle_id: Option<String> = None;
    let mut current: Option<MatchSummary> = None;
    let mut buf = Vec::new();

    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(err) => {
                eprintln!("failed to read log: {:?}", err.kind());
                return ExitCode::FAILURE;
            }
        }
        let line = String::from_utf8_lossy(&buf);
        parser.push_line(&line, &mut ratings);

        let session = parser.session();
        if let Some(battle_id) = &session.battle_id
            && active_battle_id.as_deref() != Some(battle_id.as_str())
        {
            if let Some(finished) = current.take() {
                matches.push(finished);
            }
            active_battle_id = Some(battle_id.clone());
            current = Some(MatchSummary::default());
        } else if current.is_none() && !session.players.is_empty() {
            current = Some(MatchSummary::default());
        }

        if let Some(summary) = &mut current {
            summary.observe(session);
        }
    }

    if let Some(finished) = current.take() {
        matches.push(finished);
    }

    match &parser.session().hangar {
        Some(hangar) => println!(
            "hangar: units={} equipped={:?} unlocked={}",
            hangar.equipped.len(),
            hangar.equipped,
            hangar.unlocked.len()
        ),
        None => println!("hangar: none"),
    }
    println!("matches: {}", matches.len());
    for (idx, summary) in matches.iter().enumerate() {
        let mode = summary
            .mode
            .map(|m| format!("{m:?}"))
            .unwrap_or_else(|| "unknown".to_owned());
        let local_seat = format_opt_u32(summary.local_seat);
        let teams: Vec<String> = summary
            .players
            .iter()
            .map(|p| format_opt_u32(p.team))
            .collect();
        let players: Vec<String> = summary
            .players
            .iter()
            .enumerate()
            .map(|(slot, p)| {
                let local_tag = if p.is_local { "*" } else { "" };
                format!(
                    "p{slot}{local_tag}(seat={},team={},peak_squads={})",
                    format_opt_u32(p.seat),
                    format_opt_u32(p.team),
                    p.peak_squads
                )
            })
            .collect();
        println!(
            "match {}: mode={mode} local_seat={local_seat} teams=[{}] players=[{}] center_peak_squads={}",
            idx + 1,
            teams.join(","),
            players.join(", "),
            summary.peak_center_squads,
        );
    }

    ExitCode::SUCCESS
}
