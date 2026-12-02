//! Shared Leptos interface components for Tactibellum web and desktop clients.

mod board;

use std::collections::BTreeMap;

use board::TacticalBoard;
use leptos::prelude::*;
use tb_domain::catalog::UnitReferenceData;
use tb_domain::{Catalog, CatalogKind, FightResult, MatchSnapshot, PatchData, RoundSnapshot};

fn result_label(result: Option<FightResult>) -> (&'static str, &'static str) {
    match result {
        Some(FightResult::Win) => ("Win", "win"),
        Some(FightResult::Lose) => ("Loss", "lose"),
        Some(FightResult::Draw) => ("Draw", ""),
        None => ("Unknown", ""),
    }
}

fn or_dash<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "–".to_owned(), |v| v.to_string())
}

fn round_roster(round: &RoundSnapshot, snapshot: &MatchSnapshot) -> impl IntoView + use<> {
    let catalog = Catalog::bundled();
    let reference = UnitReferenceData::bundled();

    snapshot
        .meta
        .players
        .iter()
        .map(|player| {
            let state = round.players.get(&player.id);
            let mut squads = BTreeMap::<&str, usize>::new();
            for unit in state.into_iter().flat_map(|state| &state.units) {
                *squads.entry(&unit.unit_id).or_default() += 1;
            }
            let empty = squads.is_empty();
            let units = squads
                .into_iter()
                .map(|(id, count)| {
                    let unit = catalog.lookup(CatalogKind::Unit, id, None);
                    let formation = reference.units.get(id).map(|data| {
                        let portraits = (0..data.members.min(3))
                            .map(|_| view! { <img src=format!("art/units/{id}.webp") alt="" /> })
                            .collect_view();
                        let members = format!("{} per squad", data.members);
                        view! {
                            <div class="formation" aria-hidden="true">{portraits}</div>
                            <span>{members}</span>
                        }
                    });
                    let squads_label = if count == 1 {
                        "1 squad".to_owned()
                    } else {
                        format!("{count} squads")
                    };
                    view! {
                        <li class="unit-card">
                            <strong>{unit.name}</strong>
                            <span>{squads_label}</span>
                            {formation}
                        </li>
                    }
                })
                .collect_view();
            view! {
                <div class="army">
                    <h3>{player.name.clone()}</h3>
                    {if state.is_none() {
                        view! { <p>"Round data unavailable."</p> }.into_any()
                    } else if empty {
                        view! { <p>"No units deployed."</p> }.into_any()
                    } else {
                        view! { <ul class="roster">{units}</ul> }.into_any()
                    }}
                </div>
            }
        })
        .collect_view()
}

fn tech_counters(round: &RoundSnapshot, snapshot: &MatchSnapshot) -> impl IntoView + use<> {
    snapshot
        .meta
        .players
        .iter()
        .filter_map(|player| {
            let report =
                tb_analysis::analyze_round_tech_counters(round, &player.id, PatchData::bundled())?;
            let heading = format!("{}: tech-aware counters", player.name);
            let body = if report.threats.is_empty() {
                view! { <p>"No tech threats detected this round."</p> }.into_any()
            } else {
                let tags = report
                    .threats
                    .iter()
                    .map(|tag| view! { <li class="threat-tag" title=tag.summary()>{tag.label()}</li> })
                    .collect_view();
                let suppressed = report
                    .suppressed_units
                    .iter()
                    .map(|(_, note)| view! { <p class="suppressed-note">{note.clone()}</p> })
                    .collect_view();
                let recs = report
                    .recommendations
                    .into_iter()
                    .map(|rec| {
                        let name = match rec.suggested_tech {
                            Some(tech) => format!("{} + {tech}", rec.unit_name),
                            None => rec.unit_name,
                        };
                        let warning = rec
                            .pivot_warning
                            .map(|w| view! { <p class="pivot-warning">{w}</p> });
                        view! {
                            <li>
                                <strong>{name}</strong>
                                <p>{rec.reason}</p>
                                {warning}
                            </li>
                        }
                    })
                    .collect_view();
                view! {
                    <ul class="threat-tags" aria-label="Opponent threats">{tags}</ul>
                    {suppressed}
                    <ul class="counter-recs">{recs}</ul>
                }
                    .into_any()
            };
            Some(view! {
                <div class="tech-counter">
                    <h3>{heading}</h3>
                    {body}
                </div>
            })
        })
        .collect_view()
}

#[component]
pub fn ReplayRoster(snapshot: MatchSnapshot) -> impl IntoView {
    let (selected, set_selected) = signal(0_usize);
    let rounds = snapshot
        .rounds
        .iter()
        .enumerate()
        .map(|(index, round)| {
            view! { <option value=index.to_string()>{format!("Round {}", round.round_number)}</option> }
        })
        .collect_view();
    let counter_snapshot = snapshot.clone();

    view! {
        <section aria-labelledby="roster-heading">
            <div class="section-header">
                <h2 id="roster-heading">"Deployment roster"</h2>
                <label>
                    "Round "
                    <select on:change=move |ev| {
                        if let Ok(index) = event_target_value(&ev).parse() {
                            set_selected.set(index);
                        }
                    }>{rounds}</select>
                </label>
            </div>
            {if tb_board::has_standard_board(&snapshot) {
                view! { <TacticalBoard snapshot=snapshot.clone() round=selected /> }.into_any()
            } else {
                view! {
                    <p class="board-note">"The tactical board is only shown for standard 1v1 maps."</p>
                }
                    .into_any()
            }}
            <div class="armies">
                {move || snapshot.rounds.get(selected.get()).map(|round| round_roster(round, &snapshot))}
            </div>
            <div class="tech-counters">
                {move || counter_snapshot.rounds.get(selected.get()).map(|round| tech_counters(round, &counter_snapshot))}
            </div>
        </section>
    }
}

#[component]
pub fn MatchSummary(snapshot: MatchSnapshot) -> impl IntoView {
    let meta = &snapshot.meta;
    let name = |id: &str| {
        meta.players
            .iter()
            .find(|p| p.id == id)
            .map_or(id, |p| p.name.as_str())
            .to_owned()
    };
    let winners = if meta.result.winner_player_ids.is_empty() {
        "Not recorded".to_owned()
    } else {
        meta.result
            .winner_player_ids
            .iter()
            .map(|id| name(id))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let rows: Vec<_> = snapshot
        .rounds
        .iter()
        .flat_map(|round| {
            meta.players.iter().filter_map(move |player| {
                let state = round.players.get(&player.id)?;
                let outcome = round.outcome.as_ref().and_then(|o| o.player(&player.id));
                let (label, class) = result_label(outcome.and_then(|o| o.result));
                let hp = match (
                    outcome.and_then(|o| o.reactor_hp_before),
                    outcome.and_then(|o| o.reactor_hp_after),
                ) {
                    (Some(before), Some(after)) => format!("{before} → {after}"),
                    (before, _) => or_dash(before.or(state.reactor_hp)),
                };
                Some(view! {
                    <tr>
                        <td>{round.round_number}</td>
                        <td>{player.name.clone()}</td>
                        <td class=class>{label}</td>
                        <td>{hp}</td>
                        <td>{or_dash(outcome.and_then(|o| o.damage_dealt))}</td>
                        <td>{state.units.len()}</td>
                        <td>{state.supply_spent}</td>
                    </tr>
                })
            })
        })
        .collect();
    let problems: Vec<_> = meta
        .problems
        .iter()
        .map(|p| view! { <li>{format!("{}: {}", p.code, p.detail)}</li> })
        .collect();
    let analysis = tb_analysis::analyze_match(&snapshot, PatchData::bundled());
    let findings: Vec<_> = analysis
        .findings
        .iter()
        .map(|f| {
            let player = name(&f.player_id);
            view! {
                <li>
                    <strong>{format!("Round {}, {player}: {}", f.round_number, f.title)}</strong>
                    " "
                    {f.message.clone()}
                </li>
            }
        })
        .collect();
    let no_findings = findings.is_empty();
    let report = snapshot.unknown_id_report();
    let unknown = (!report.is_empty()).then(|| view! { <pre>{report.to_string()}</pre> });

    view! {
        <section aria-labelledby="match-heading">
            <h2 id="match-heading">{meta.file_name.clone()}</h2>
            <dl>
                <dt>"Game build"</dt>
                <dd>{or_dash(meta.game_version.clone())}</dd>
                <dt>"Map"</dt>
                <dd>{or_dash(meta.map_id.clone())}</dd>
                <dt>"Rounds"</dt>
                <dd>{snapshot.rounds.len()}</dd>
                <dt>"Winner"</dt>
                <dd>{winners}</dd>
                <dt>"Consistency"</dt>
                <dd>{if meta.problems.is_empty() { "No problems found".to_owned() } else { format!("{} problem(s)", meta.problems.len()) }}</dd>
                <dt>"Reader warnings"</dt>
                <dd>{meta.warnings.len()}</dd>
            </dl>
            {(!problems.is_empty()).then(|| view! { <ul>{problems}</ul> })}
        </section>
        {(!snapshot.rounds.is_empty()).then(|| view! { <ReplayRoster snapshot=snapshot /> })}
        <section aria-labelledby="rounds-heading">
            <h2 id="rounds-heading">"Rounds"</h2>
            <div class="table" tabindex="0" role="region" aria-labelledby="rounds-heading">
                <table>
                    <thead>
                        <tr>
                            <th scope="col">"Round"</th>
                            <th scope="col">"Player"</th>
                            <th scope="col">"Fight"</th>
                            <th scope="col">"Reactor HP"</th>
                            <th scope="col">"Damage dealt"</th>
                            <th scope="col">"Units"</th>
                            <th scope="col">"Supply spent"</th>
                        </tr>
                    </thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        </section>
        <section aria-labelledby="findings-heading">
            <h2 id="findings-heading">"Findings"</h2>
            {if no_findings {
                view! { <p>"No rule findings for this match."</p> }.into_any()
            } else {
                view! { <ul>{findings}</ul> }.into_any()
            }}
        </section>
        <section aria-labelledby="unknown-heading">
            <h2 id="unknown-heading">"IDs missing from the catalog"</h2>
            {unknown.map_or_else(|| view! { <p>"None"</p> }.into_any(), IntoAny::into_any)}
        </section>
    }
}
