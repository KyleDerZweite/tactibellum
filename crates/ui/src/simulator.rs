//! Simulator: what-if scenarios against a recorded round, scored by the
//! simulator/surrogate. Pick a replay (via the match view or Import), choose a
//! round and side, build scenarios, and run them against the unedited board.

use leptos::prelude::*;
use tb_analysis::decision::Decision;
use tb_analysis::{
    PlacementKind, Scenario, ScenarioEdit, ScenarioEvaluation, counter_scenarios,
    evaluate_scenarios, placement_sweep,
};
use tb_domain::{FightResult, MatchSnapshot, PatchData, RoundSnapshot};

use crate::coach::{CoachCallbacks, CoachPanel};
use crate::counter::picker_units;
use crate::viewmodel::MatchSummaryVM;

/// Request to run the native desktop detailed combat simulator on a recorded round's baseline board.
#[derive(Debug, Clone)]
pub struct DetailedFightRequest {
    pub round: RoundSnapshot,
    pub blue_id: String,
    pub red_id: String,
    pub map_id: Option<i32>,
    pub on_complete: Callback<Result<([i32; 2], bool), String>>,
}

#[derive(Debug, Clone, PartialEq)]
struct DetailedFightOutcome {
    original: bool,
    blue_damage_taken: i32,
    red_damage_taken: i32,
    elapsed_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
enum DetailedFightState {
    #[default]
    Idle,
    Running,
    Done(DetailedFightOutcome),
    Error(String),
}

#[component]
pub fn SimulatorView(
    snapshot: Signal<Option<MatchSnapshot>>,
    matches: Signal<Vec<MatchSummaryVM>>,
    active_key: Signal<Option<String>>,
    on_open_match: Callback<String>,
    on_import: Callback<()>,
    #[prop(optional_no_strip)] on_detailed_fight: Option<Callback<DetailedFightRequest>>,
    #[prop(optional_no_strip)] on_coach: Option<CoachCallbacks>,
) -> impl IntoView {
    let round_idx = RwSignal::new(0usize);
    let own_idx = RwSignal::new(0usize);
    let selected_key = RwSignal::new(active_key.get_untracked());
    // Keep the selector in sync with the replay opened elsewhere in the app.
    Effect::new(move |_| {
        if let Some(key) = active_key.get() {
            selected_key.set(Some(key));
        }
    });
    let sorted_matches = Memo::new(move |_| {
        let mut list = matches.get();
        list.sort_by_key(|entry| std::cmp::Reverse(entry.played_unix.unwrap_or_default()));
        list
    });
    let panel_open = RwSignal::new(true);
    let scenarios = RwSignal::new(Vec::<Scenario>::new());
    let evaluation = RwSignal::new(None::<ScenarioEvaluation>);
    let run_ms = RwSignal::new(None::<f64>);
    let detailed_state = RwSignal::new(DetailedFightState::Idle);
    let detailed_seq = RwSignal::new(0u64);
    let coach_revision = RwSignal::new(0u64);

    // Invalidate any in-flight or displayed detailed simulation when the replay or round changes.
    Effect::new(move |_| {
        let _ = active_key.get();
        let _ = round_idx.get();
        let _ = snapshot.with(|snap| snap.as_ref().map(|m| m.rounds.len()));
        detailed_seq.update(|seq| *seq += 1);
        detailed_state.set(DetailedFightState::Idle);
    });

    // Invalidate coaching whenever the replay, round, or side changes.
    Effect::new(move |_| {
        let _ = active_key.get();
        let _ = round_idx.get();
        let _ = own_idx.get();
        let _ = snapshot.with(|snap| snap.as_ref().map(|m| m.rounds.len()));
        coach_revision.update(|rev| *rev += 1);
    });

    let units = StoredValue::new(picker_units());
    let selected_unit = RwSignal::new(units.with_value(|units| {
        units
            .first()
            .map_or_else(String::new, |(id, _)| id.to_string())
    }));
    let placement = RwSignal::new(PlacementKind::Midline);
    let level = RwSignal::new(1u8);
    let tech_id = RwSignal::new(None::<String>);

    // Keep round/side selections inside the loaded replay.
    Effect::new(move |_| {
        if let Some(snap) = snapshot.get() {
            let rounds = snap.rounds.len();
            round_idx.update(|idx| *idx = (*idx).min(rounds.saturating_sub(1)));
            let players = snap.meta.players.len();
            own_idx.update(|idx| {
                if players == 2 {
                    *idx = (*idx).min(1);
                } else {
                    *idx = 0;
                }
            });
        }
    });

    let current = Memo::new(move |_| {
        let snap = snapshot.get()?;
        let round = snap.rounds.get(round_idx.get())?.clone();
        let own = snap.meta.players.get(own_idx.get())?.clone();
        let opponent = snap
            .meta
            .players
            .iter()
            .find(|player| player.id != own.id)
            .cloned()?;
        Some((snap, round, own, opponent))
    });

    let unit_name = move |id: &str| {
        PatchData::bundled()
            .unit(id)
            .map_or_else(|| format!("Unit #{id}"), |unit| unit.name.clone())
    };

    let add_scenario = move |scenario: Scenario| {
        scenarios.update(|list| list.push(scenario));
        evaluation.set(None);
    };

    let run = move |_| {
        let Some((_, round, own, opponent)) = current.get() else {
            return;
        };
        let patch = PatchData::bundled();
        let started = web_sys::window()
            .and_then(|window| window.performance())
            .map(|perf| perf.now());
        let result = evaluate_scenarios(
            &round,
            &own.id,
            &opponent.id,
            patch,
            &scenarios.get_untracked(),
        );
        if let (Some(start), Some(now)) = (
            started,
            web_sys::window()
                .and_then(|window| window.performance())
                .map(|perf| perf.now()),
        ) {
            run_ms.set(Some(now - start));
        }
        evaluation.set(Some(result));
    };

    let run_detailed = move |_| {
        let Some(callback) = on_detailed_fight else {
            return;
        };
        let Some((snap, round, _, _)) = current.get_untracked() else {
            return;
        };
        let [blue, red] = snap.meta.players.as_slice() else {
            return;
        };
        let map_id = snap
            .meta
            .map_id
            .as_deref()
            .and_then(|id| id.trim().parse::<i32>().ok());
        detailed_seq.update(|seq| *seq += 1);
        let seq = detailed_seq.get_untracked();
        detailed_state.set(DetailedFightState::Running);
        let started = web_sys::window()
            .and_then(|window| window.performance())
            .map(|perf| perf.now());
        let on_complete = Callback::new(move |result: Result<([i32; 2], bool), String>| {
            if detailed_seq.try_get_untracked() != Some(seq) {
                return;
            }
            let elapsed_ms = started.and_then(|start| {
                web_sys::window()
                    .and_then(|window| window.performance())
                    .map(|perf| perf.now() - start)
            });
            let next = match result {
                Ok(([blue_damage_taken, red_damage_taken], original)) => {
                    DetailedFightState::Done(DetailedFightOutcome {
                        original,
                        blue_damage_taken,
                        red_damage_taken,
                        elapsed_ms,
                    })
                }
                Err(message) => DetailedFightState::Error(message),
            };
            let _ = detailed_state.try_set(next);
        });
        callback.run(DetailedFightRequest {
            round,
            blue_id: blue.id.clone(),
            red_id: red.id.clone(),
            map_id,
            on_complete,
        });
    };

    let default_coach_supply = Memo::new(move |_| {
        current.with(|cur| {
            cur.as_ref()
                .and_then(|(_, round, own, _)| round.players.get(&own.id))
                .and_then(|state| state.supply_available.or(state.checkpoint_supply))
                .map(|value| value.max(0.0).round() as u32)
                .unwrap_or(200)
        })
    });

    let build_coach_decision = Callback::new(move |(supply, slots): (u32, u8)| {
        let (snap, round, own, _) = current.get_untracked()?;
        Decision::from_replay_round(
            &snap,
            round.round_number,
            &own.id,
            Some(supply),
            Some(slots),
        )
        .ok()
    });

    view! {
        <section class="live-stage" aria-labelledby="simulator-heading">
            <div class="live-content">
                <div class="live-page-heading">
                    <h1 class="section-heading" id="simulator-heading">"Simulator"</h1>
                </div>
                <div class="tg-shell">
                <aside
                    class="live-card live-unit-drawer tg-drawer"
                    class:is-collapsed=move || !panel_open.get()
                    aria-label="Replay library"
                >
                    <button
                        type="button"
                        class="live-unit-drawer-toggle"
                        aria-expanded=move || panel_open.get().to_string()
                        aria-controls="tg-replay-list"
                        title=move || if panel_open.get() { "Collapse replay list" } else { "Expand replay list" }
                        on:click=move |_| panel_open.update(|is_open| *is_open = !*is_open)
                    >
                        <span class="live-unit-drawer-chevron" aria-hidden="true">
                            {move || if panel_open.get() { "◂" } else { "▸" }}
                        </span>
                        <span class="live-unit-drawer-label">"Replays"</span>
                    </button>
                    <div id="tg-replay-list" class="live-unit-editor" hidden=move || !panel_open.get()>
                        {move || {
                            let list = sorted_matches.get();
                            if list.is_empty() {
                                view! {
                                    <p class="panel-muted small">
                                        "No replays discovered yet — on desktop your library appears here automatically."
                                    </p>
                                }.into_any()
                            } else {
                                view! {
                                    <ul class="tg-replay-list">
                                        {list.into_iter().map(|entry| {
                                            let selected = {
                                                let key = entry.key.clone();
                                                Signal::derive(move || {
                                                    selected_key.get().as_deref() == Some(key.as_str())
                                                })
                                            };
                                            let click_key = entry.key.clone();
                                            view! {
                                                <li>
                                                    <button
                                                        type="button"
                                                        class="tg-replay-item"
                                                        class:is-selected=move || selected.get()
                                                        title=entry.played_tooltip.clone()
                                                        on:click=move |_| {
                                                            selected_key.set(Some(click_key.clone()));
                                                            on_open_match.run(click_key.clone());
                                                        }
                                                    >
                                                        <span class="tg-replay-name">{entry.opponent_name.clone()}</span>
                                                        <span class="tg-replay-time mono">{entry.played_label.clone()}</span>
                                                    </button>
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                }.into_any()
                            }
                        }}
                        <button class="live-control tg-import" type="button" on:click=move |_| on_import.run(())>
                            "Import file"
                        </button>
                    </div>
                </aside>
                <div class="tg-main">
                {move || match current.get() {
                    None => view! {
                        <div class="live-card tg-empty">
                            <p>
                                {move || if selected_key.get().is_some() {
                                    "Loading replay…"
                                } else {
                                    "Pick a replay on the left to run what-ifs against one of its rounds."
                                }}
                            </p>
                        </div>
                    }.into_any(),
                    Some((snap, round, own, opponent)) => {
                        let round_number = round.round_number;
                        let round_count = snap.rounds.len();
                        let at_last_round = move || round_idx.get() + 1 >= round_count;
                        let recorded = round.outcome.as_ref().and_then(|outcome| {
                            outcome
                                .players
                                .iter()
                                .find(|player| player.player_id == own.id)
                                .and_then(|player| player.result)
                        });
                        let recorded_label = match recorded {
                            Some(FightResult::Win) => "Recorded: you won this round",
                            Some(FightResult::Lose) => "Recorded: you lost this round",
                            _ => "Recorded result unknown",
                        };
                        let techs_for_unit = Memo::new(move |_| {
                            let id = selected_unit.get();
                            PatchData::bundled()
                                .unit(&id)
                                .map_or_else(Vec::new, |unit| {
                                    unit.techs
                                        .iter()
                                        .map(|(tid, tech)| (tid.clone(), tech.name.clone()))
                                        .collect::<Vec<_>>()
                                })
                        });
                        view! {
                            <div class="live-layout tg-layout">
                                <section class="live-card" aria-label="Simulator setup">
                                    <div class="live-panel-heading">
                                        <h2>{format!("Round {round_number}")}</h2>
                                        <span class="panel-muted">{recorded_label}</span>
                                    </div>
                                    <div class="tg-row">
                                        <button class="live-control" type="button"
                                            disabled=move || round_idx.get() == 0
                                            on:click=move |_| round_idx.update(|idx| *idx = idx.saturating_sub(1))>
                                            "← Round"
                                        </button>
                                        <button class="live-control" type="button"
                                            disabled=at_last_round
                                            on:click=move |_| round_idx.update(|idx| *idx += 1)>
                                            "Round →"
                                        </button>
                                        <button class="live-control" type="button"
                                            disabled=snap.meta.players.len() != 2
                                            on:click=move |_| own_idx.update(|idx| *idx = 1 - *idx)>
                                            {format!("Side: {} vs {}", side_label(&own), side_label(&opponent))}
                                        </button>
                                    </div>
                                    <p class="panel-muted">
                                        "Compare each edited deployment with the original board."
                                    </p>
                                    <div class="tg-presets">
                                        <button class="live-control" type="button"
                                            on:click={
                                                let round = round.clone();
                                                let own_id = own.id.clone();
                                                move |_| {
                                                    let patch = PatchData::bundled();
                                                    scenarios.set(counter_scenarios(&round, &own_id, patch, 5));
                                                    evaluation.set(None);
                                                }
                                            }>
                                            "Top counters ×1"
                                        </button>
                                        <button class="live-control" type="button"
                                            on:click=move |_| {
                                                let id = selected_unit.get();
                                                let techs: Vec<String> =
                                                    tech_id.get().into_iter().collect();
                                                scenarios.set(placement_sweep(
                                                    &id,
                                                    &unit_name(&id),
                                                    level.get(),
                                                    &techs,
                                                ));
                                                evaluation.set(None);
                                            }>
                                            "Placement sweep"
                                        </button>
                                        <button class="live-control" type="button"
                                            disabled=move || scenarios.get().is_empty()
                                            on:click=move |_| scenarios.set(Vec::new())>
                                            "Clear"
                                        </button>
                                    </div>
                                    <div class="tg-builder">
                                        <label>
                                            <span>"Unit"</span>
                                            <select class="live-control"
                                                on:change=move |ev| {
                                                    selected_unit.set(event_target_value(&ev));
                                                    tech_id.set(None);
                                                }>
                                                {units.with_value(|units| units
                                                    .iter()
                                                    .map(|(id, unit)| view! {
                                                        <option value=id.to_string()>{unit.name.clone()}</option>
                                                    })
                                                    .collect_view())}
                                            </select>
                                        </label>
                                        <label>
                                            <span>"Placement"</span>
                                            <select class="live-control"
                                                on:change=move |ev| {
                                                    let label = event_target_value(&ev);
                                                    placement.set(
                                                        PlacementKind::all()
                                                            .into_iter()
                                                            .find(|kind| kind.label() == label)
                                                            .unwrap_or(PlacementKind::Midline),
                                                    );
                                                }>
                                                {PlacementKind::all().into_iter().map(|kind| view! {
                                                    <option selected=kind == PlacementKind::Midline>{kind.label()}</option>
                                                }).collect_view()}
                                            </select>
                                        </label>
                                        <label>
                                            <span>"Level"</span>
                                            <select class="live-control"
                                                on:change=move |ev| {
                                                    level.set(event_target_value(&ev).parse().unwrap_or(1));
                                                }>
                                                {(1..=9u8).map(|value| view! {
                                                    <option value=value selected=value == 1>{format!("L{value}")}</option>
                                                }).collect_view()}
                                            </select>
                                        </label>
                                        <label>
                                            <span>"Tech (optional)"</span>
                                            <select class="live-control"
                                                on:change=move |ev| {
                                                    let value = event_target_value(&ev);
                                                    tech_id.set((!value.is_empty()).then_some(value));
                                                }>
                                                <option value="" selected=true>"—"</option>
                                                {move || techs_for_unit.get().into_iter().map(|(tid, name)| view! {
                                                    <option value=tid>{name}</option>
                                                }).collect_view()}
                                            </select>
                                        </label>
                                        <button class="live-control" type="button"
                                            on:click=move |_| {
                                                let id = selected_unit.get();
                                                let kind = placement.get();
                                                let techs: Vec<String> = tech_id.get().into_iter().collect();
                                                let tech_suffix = techs.first().map_or_else(String::new, |tid| {
                                                    PatchData::bundled()
                                                        .tech(&id, tid)
                                                        .map_or_else(String::new, |tech| format!(" + {}", tech.name))
                                                });
                                                add_scenario(Scenario {
                                                    name: format!(
                                                        "+{}× {} @ {}{}",
                                                        level.get(),
                                                        unit_name(&id),
                                                        kind.label(),
                                                        tech_suffix,
                                                    ),
                                                    edits: vec![ScenarioEdit::AddSquad {
                                                        unit_id: id,
                                                        level: level.get(),
                                                        tech_ids: techs,
                                                        placement: kind,
                                                    }],
                                                });
                                            }>
                                            "Add scenario"
                                        </button>
                                    </div>
                                    <div class="tg-scenarios">
                                        <h3>"Scenarios"</h3>
                                        {move || {
                                            let list = scenarios.get();
                                            if list.is_empty() {
                                                view! { <p class="panel-muted">"No scenarios yet. Use a preset or build one above."</p> }.into_any()
                                            } else {
                                                view! {
                                                    <ul>
                                                        {list.into_iter().enumerate().map(|(index, scenario)| view! {
                                                            <li>
                                                                <span>{scenario.name.clone()}</span>
                                                                <button class="live-control" type="button"
                                                                    aria-label=format!("Remove scenario {}", scenario.name)
                                                                    on:click=move |_| {
                                                                        scenarios.update(|list| {
                                                                            if index < list.len() { list.remove(index); }
                                                                        });
                                                                        evaluation.set(None);
                                                                    }>
                                                                    "−"
                                                                </button>
                                                            </li>
                                                        }).collect_view()}
                                                    </ul>
                                                }.into_any()
                                            }
                                        }}
                                    </div>
                                    <div class="tg-actions">
                                        <button class="live-control tg-run" type="button"
                                            disabled=move || scenarios.get().is_empty()
                                            on:click=run>
                                            "Run against simulator"
                                        </button>
                                        {on_detailed_fight.is_some().then(|| {
                                            let two_players = snap.meta.players.len() == 2;
                                            view! {
                                                <button
                                                    class="live-control tg-run"
                                                    type="button"
                                                    disabled=move || {
                                                        !two_players
                                                            || matches!(
                                                                detailed_state.get(),
                                                                DetailedFightState::Running
                                                            )
                                                    }
                                                    aria-busy=move || {
                                                        matches!(
                                                            detailed_state.get(),
                                                            DetailedFightState::Running
                                                        )
                                                        .to_string()
                                                    }
                                                    on:click=run_detailed
                                                >
                                                    {move || {
                                                        if matches!(
                                                            detailed_state.get(),
                                                            DetailedFightState::Running
                                                        ) {
                                                            "Simulating baseline…"
                                                        } else {
                                                            "Simulate baseline (detailed)"
                                                        }
                                                    }}
                                                </button>
                                            }
                                        })}
                                    </div>
                                </section>
                                <section class="live-card" aria-label="Simulator results">
                                    <div class="live-panel-heading">
                                        <h2>"Results"</h2>
                                        {move || run_ms.get().map(|ms| view! {
                                            <span class="mono panel-muted">{format!("{ms:.0} ms")}</span>
                                        })}
                                    </div>
                                    {move || match evaluation.get() {
                                        None => view! {
                                            <p class="panel-muted">"Run the scenarios to compare each one against the unedited round."</p>
                                        }.into_any(),
                                        Some(result) => {
                                            let baseline = result.baseline_prob;
                                            let baseline_label = match (baseline, result.baseline_won) {
                                                (Some(prob), Some(true)) => format!("Baseline: {:.0}% · sim: your army wins", prob * 100.0),
                                                (Some(prob), Some(false)) => format!("Baseline: {:.0}% · sim: enemy army wins", prob * 100.0),
                                                (Some(prob), None) => format!("Baseline: {:.0}% · sim: fight unresolved", prob * 100.0),
                                                (None, _) => "Baseline: no estimate (add supported squads on both sides)".to_owned(),
                                            };
                                            let rows: Vec<_> = result.results.clone();
                                            view! {
                                                <div>
                                                    <p><strong>{baseline_label}</strong></p>
                                                    <div class="tg-table" role="table" aria-label="Scenario results">
                                                        {rows.into_iter().map(|row| {
                                                            let delta = row.delta_pp;
                                                            let delta_label = delta.map_or_else(
                                                                || "—".to_owned(),
                                                                |value| format!("{value:+.1} pp"),
                                                            );
                                                            let won_label = match row.sim_won {
                                                                Some(true) => "Sim: win",
                                                                Some(false) => "Sim: loss",
                                                                None => "Sim: open",
                                                            };
                                                            view! {
                                                                <div class="tg-row-result" role="row">
                                                                    <span class="tg-result-name">{row.name.clone()}</span>
                                                                    <span class="mono">{row.prob.map_or_else(|| "—".to_owned(), |prob| format!("{:.0}%", prob * 100.0))}</span>
                                                                    <span class="mono tg-delta" class:is-positive=delta.is_some_and(|value| value > 0.0) class:is-negative=delta.is_some_and(|value| value < 0.0)>{delta_label}</span>
                                                                    <span class="panel-muted">{won_label}</span>
                                                                    <span class="mono panel-muted">
                                                                        {row.value_diff.map_or_else(String::new, |diff| format!("{diff:+.0} value"))}
                                                                    </span>
                                                                    {(!row.notes.is_empty()).then(|| view! {
                                                                        <span class="tg-note">{row.notes.join("; ")}</span>
                                                                    })}
                                                                </div>
                                                            }
                                                        }).collect_view()}
                                                    </div>
                                                    <details class="tg-export">
                                                        <summary>"Export JSON"</summary>
                                                        <pre>{serde_json::to_string_pretty(&result).unwrap_or_default()}</pre>
                                                    </details>
                                                </div>
                                            }.into_any()
                                        }
                                    }}
                                    <p class="panel-muted small">
                                        "Use these estimates to compare choices. Only the original fight has a recorded result."
                                    </p>
                                    {on_coach.map(|callbacks| view! {
                                        <CoachPanel
                                            callbacks=callbacks
                                            build_decision=build_coach_decision
                                            invalidate_key=coach_revision.read_only().into()
                                            default_supply=default_coach_supply.into()
                                            empty_hint="Coaching requires a 2-player replay round."
                                            projected_label="Projected board · Estimates only"
                                        />
                                    })}
                                    {on_detailed_fight.is_some().then(|| {
                                        let players = snap.meta.players.clone();
                                        let own_id = own.id.clone();
                                        view! {
                                            <div class="tg-detailed" aria-labelledby="tg-detailed-heading">
                                                <div class="live-panel-heading">
                                                    <h3 id="tg-detailed-heading">"Detailed Fight (Baseline Only)"</h3>
                                                    {move || match detailed_state.get() {
                                                        DetailedFightState::Done(outcome) => outcome.elapsed_ms.map(|ms| view! {
                                                            <span class="mono panel-muted">{format!("{ms:.0} ms")}</span>
                                                        }),
                                                        _ => None,
                                                    }}
                                                </div>
                                                <p class="panel-muted small">
                                                    "Uses build 2386 rules and the original deployment. Edits above only affect the fast comparison."
                                                </p>
                                                {move || match detailed_state.get() {
                                                    DetailedFightState::Idle => {
                                                        let hint = if players.len() == 2 {
                                                            "Choose Simulate baseline (detailed) to see reactor damage."
                                                        } else {
                                                            "Detailed baseline simulation is only available for 2-player replays."
                                                        };
                                                        view! {
                                                            <p class="panel-muted">{hint}</p>
                                                        }.into_any()
                                                    }
                                                    DetailedFightState::Running => view! {
                                                        <p class="panel-muted" role="status" aria-live="polite">
                                                            "Running native detailed fight simulation…"
                                                        </p>
                                                    }.into_any(),
                                                    DetailedFightState::Error(message) => view! {
                                                        <p class="tg-detailed-error" role="alert">
                                                            {format!("Detailed simulation failed: {message}")}
                                                        </p>
                                                    }.into_any(),
                                                    DetailedFightState::Done(outcome) => {
                                                        let (blue_label, red_label, own_is_blue) = match players.as_slice() {
                                                            [blue, red] => (
                                                                side_label(blue),
                                                                side_label(red),
                                                                blue.id == own_id,
                                                            ),
                                                            _ => ("Blue".to_owned(), "Red".to_owned(), true),
                                                        };
                                                        let summary = match (outcome.blue_damage_taken,outcome.red_damage_taken) {
                                                            (0,0)=>"Neither reactor took damage",
                                                            (0,_) if own_is_blue=>"Your army wins",
                                                            (_,0) if !own_is_blue=>"Your army wins",
                                                            (0,_)|(_,0)=>"Enemy army wins",
                                                            _=>"Both reactors took damage",
                                                        };
                                                        view! {
                                                            <div role="status" aria-live="polite">
                                                                <p><strong>{summary}</strong></p>
                                                                <p class="panel-muted small">{if outcome.original {"Replay actions and original seed"} else {"Reconstructed board. Some effects and the original seed may be missing."}}</p>
                                                                <p class="mono">
                                                                    {format!(
                                                                        "{blue_label}: {} core damage taken · {red_label}: {} core damage taken",
                                                                        outcome.blue_damage_taken,
                                                                        outcome.red_damage_taken,
                                                                    )}
                                                                </p>
                                                            </div>
                                                        }.into_any()
                                                    }
                                                }}
                                            </div>
                                        }
                                    })}
                                </section>
                            </div>
                        }.into_any()
                    }
                }}
                </div>
                </div>
            </div>
        </section>
    }
}

fn side_label(player: &tb_domain::PlayerMeta) -> String {
    if player.name.trim().is_empty() {
        "Player".to_owned()
    } else {
        player.name.clone()
    }
}
