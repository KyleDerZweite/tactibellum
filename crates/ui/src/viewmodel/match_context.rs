//! Match context and findings shown with round activity.

use std::collections::BTreeMap;

use tb_analysis::analyze_match;
use tb_domain::{CatalogKind, MatchMode, MatchSnapshot, PatchData, Text};

use crate::i18n::translate;
use crate::tr;

use crate::i18n::render;

/// Match context summary for the collapsible accordion in Tactics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MatchContextVM {
    pub mode: String,
    pub map_label: String,
    /// Game version the match was played on.
    pub game_version: String,
    pub round_count: usize,
    pub findings: Vec<FindingVM>,
    pub round_supply_summary: Option<String>,
    pub diagnostics: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FindingVM {
    pub round_number: u32,
    pub player_name: String,
    pub summary: String,
    pub detail: String,
}

/// Build the match context shown with round activity.
pub(crate) fn build_match_context(
    snapshot: &MatchSnapshot,
    round_index: usize,
    display_name: impl Fn(&str) -> String,
) -> MatchContextVM {
    let report = analyze_match(snapshot, PatchData::bundled());
    let name_of = |id: &str| {
        snapshot
            .meta
            .players
            .iter()
            .find(|p| p.id == id)
            .map_or_else(|| display_name(id), |p| display_name(&p.name))
    };
    let mut findings: Vec<FindingVM> = report
        .findings
        .into_iter()
        .map(|f| FindingVM {
            round_number: f.round_number,
            player_name: name_of(&f.player_id),
            summary: render(&f.title),
            detail: render(&f.message),
        })
        .collect();
    let active_round_num = snapshot
        .rounds
        .get(round_index)
        .map(|r| r.round_number)
        .unwrap_or(0);
    findings.sort_by_key(|f| f.round_number != active_round_num);

    let round_supply_summary = snapshot.rounds.get(round_index).map(|round| {
        snapshot
            .meta
            .players
            .iter()
            .filter_map(|p| {
                let s = round.players.get(&p.id)?;
                Some(tr!(
                    "{}: {} units · {} supply",
                    display_name(&p.name),
                    s.units.len(),
                    format!("{:.0}", s.supply_spent)
                ))
            })
            .collect::<Vec<_>>()
            .join("  |  ")
    });

    let mode = match snapshot.meta.mode {
        MatchMode::OneVsOne => "1v1",
        MatchMode::TwoVsTwo => "2v2",
        MatchMode::Ffa => tr!("4 Player"),
        MatchMode::Unknown => tr!("Standard"),
    }
    .to_owned();

    let mut diagnostics: Vec<String> = snapshot
        .meta
        .problems
        .iter()
        .map(|p| format!("{}: {}", p.code, p.detail))
        .chain(
            snapshot
                .meta
                .warnings
                .iter()
                .map(|w| translate(&w.message).to_owned()),
        )
        .collect();
    let mut earliest_unknown: BTreeMap<(CatalogKind, String), u32> = BTreeMap::new();
    for occ in &snapshot.meta.unknown_ids {
        earliest_unknown
            .entry((occ.kind, occ.id.clone()))
            .and_modify(|r| *r = (*r).min(occ.round_number))
            .or_insert(occ.round_number);
    }
    for ((kind, id), round_num) in earliest_unknown {
        diagnostics.push(tr!(
            "Unknown {} #{} (R{})",
            Text::new(kind.label(), Vec::new()),
            id,
            round_num
        ));
    }

    let map_label = snapshot
        .meta
        .map_id
        .as_deref()
        .map_or_else(|| tr!("Standard").to_owned(), |id| tr!("Map {}", id));

    MatchContextVM {
        mode,
        map_label,
        game_version: snapshot
            .meta
            .game_version
            .clone()
            .unwrap_or_else(|| tr!("unknown").to_owned()),
        round_count: snapshot.rounds.len(),
        findings,
        round_supply_summary,
        diagnostics,
    }
}
