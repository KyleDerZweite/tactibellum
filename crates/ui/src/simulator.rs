//! Simulator: what-if scenarios against a recorded round, simulated
//! asynchronously by Mechcore on desktop. Pick a replay (via the match view or
//! Import), choose a round and side, build scenarios, and compare each edited
//! board against the unedited baseline.

use std::sync::Arc;

use leptos::prelude::*;
use serde::Serialize;
use tb_actions::Decision;
use tb_analysis::{
    PlacementKind, Scenario, ScenarioEdit, apply_edits, counter_scenarios, placement_sweep,
};
use tb_domain::{FightResult, MatchSnapshot, PatchData, RoundSnapshot};

use crate::coach::{CoachCallbacks, CoachPanel};
use crate::counter::picker_units;
use crate::viewmodel::MatchSummaryVM;

/// Request to run the native desktop detailed combat simulator on a round's board.
#[derive(Debug, Clone)]
pub struct DetailedFightRequest {
    pub round: RoundSnapshot,
    pub blue_id: String,
    pub red_id: String,
    pub map_id: Option<i32>,
    pub on_complete: Callback<Result<([i32; 2], bool), String>>,
}

#[derive(Debug, Clone)]
struct PendingScenario {
    name: String,
    round: RoundSnapshot,
    notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct FightOutcome {
    original: bool,
    blue_damage_taken: i32,
    red_damage_taken: i32,
    elapsed_ms: Option<f64>,
}

impl FightOutcome {
    fn own_damage(&self, own_is_blue: bool) -> i32 {
        if own_is_blue {
            self.blue_damage_taken
        } else {
            self.red_damage_taken
        }
    }

    fn enemy_damage(&self, own_is_blue: bool) -> i32 {
        if own_is_blue {
            self.red_damage_taken
        } else {
            self.blue_damage_taken
        }
    }

    fn margin(&self, own_is_blue: bool) -> i32 {
        self.enemy_damage(own_is_blue) - self.own_damage(own_is_blue)
    }

    fn verdict(&self, own_is_blue: bool) -> &'static str {
        match (self.own_damage(own_is_blue), self.enemy_damage(own_is_blue)) {
            (0, 0) => "Draw",
            (0, _) => "Your army wins",
            (_, 0) => "Enemy army wins",
            _ => "Both reactors took damage",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ScenarioOutcome {
    name: String,
    outcome: Result<FightOutcome, String>,
    notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct SimRunResult {
    baseline: FightOutcome,
    scenarios: Vec<ScenarioOutcome>,
    elapsed_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
enum SimRunState {
    #[default]
    Idle,
    Running {
        total: usize,
        completed: usize,
        current_label: String,
        baseline: Option<FightOutcome>,
        scenarios: Vec<ScenarioOutcome>,
    },
    Done(SimRunResult),
    Error(String),
}

#[derive(Clone)]
struct RunContext {
    callback: Callback<DetailedFightRequest>,
    blue_id: String,
    red_id: String,
    map_id: Option<i32>,
    seq: u64,
    started_all: Option<f64>,
    run_seq: RwSignal<u64>,
    sim_state: RwSignal<SimRunState>,
    queue: Arc<Vec<PendingScenario>>,
}

fn now_ms() -> Option<f64> {
    web_sys::window()
        .and_then(|window| window.performance())
        .map(|perf| perf.now())
}

fn dispatch_scenario(
    ctx: RunContext,
    index: usize,
    baseline: FightOutcome,
    completed_scenarios: Vec<ScenarioOutcome>,
) {
    if ctx.run_seq.try_get_untracked() != Some(ctx.seq) {
        return;
    }
    let Some(item) = ctx.queue.get(index) else {
        let elapsed_ms = ctx
            .started_all
            .and_then(|start| now_ms().map(|now| now - start));
        let _ = ctx.sim_state.try_set(SimRunState::Done(SimRunResult {
            baseline,
            scenarios: completed_scenarios,
            elapsed_ms,
        }));
        return;
    };

    let total = ctx.queue.len() + 1;
    let _ = ctx.sim_state.try_set(SimRunState::Running {
        total,
        completed: index + 1,
        current_label: item.name.clone(),
        baseline: Some(baseline.clone()),
        scenarios: completed_scenarios.clone(),
    });

    let started = now_ms();
    let item_name = item.name.clone();
    let item_notes = item.notes.clone();
    let round = item.round.clone();
    let next_ctx = ctx.clone();

    let on_complete = Callback::new(move |result: Result<([i32; 2], bool), String>| {
        if next_ctx.run_seq.try_get_untracked() != Some(next_ctx.seq) {
            return;
        }
        let elapsed_ms = started.and_then(|start| now_ms().map(|now| now - start));
        let outcome =
            result.map(
                |([blue_damage_taken, red_damage_taken], original)| FightOutcome {
                    original,
                    blue_damage_taken,
                    red_damage_taken,
                    elapsed_ms,
                },
            );
        let mut next_completed = completed_scenarios.clone();
        next_completed.push(ScenarioOutcome {
            name: item_name.clone(),
            outcome,
            notes: item_notes.clone(),
        });
        dispatch_scenario(
            next_ctx.clone(),
            index + 1,
            baseline.clone(),
            next_completed,
        );
    });

    ctx.callback.run(DetailedFightRequest {
        round,
        blue_id: ctx.blue_id,
        red_id: ctx.red_id,
        map_id: ctx.map_id,
        on_complete,
    });
}

#[component]
pub fn SimulatorView(
    snapshot: Signal<Option<MatchSnapshot>>,
    matches: Signal<Vec<MatchSummaryVM>>,
    active_key: Signal<Option<String>>,
    on_open_match: Callback<String>,
    on_import: Callback<()>,
    desktop: bool,
    #[prop(optional_no_strip)] on_detailed_fight: Option<Callback<DetailedFightRequest>>,
    #[prop(optional_no_strip)] on_coach: Option<CoachCallbacks>,
) -> impl IntoView {
    let round_idx = RwSignal::new(0usize);
    let own_idx = RwSignal::new(0usize);
    let sorted_matches = Memo::new(move |_| {
        let mut list = matches.get();
        list.sort_by_key(|entry| std::cmp::Reverse(entry.played_unix.unwrap_or_default()));
        list
    });
    let panel_open = RwSignal::new(true);
    let scenarios = RwSignal::new(Vec::<Scenario>::new());
    let sim_state = RwSignal::new(SimRunState::Idle);
    let run_seq = RwSignal::new(0u64);
    let coach_revision = RwSignal::new(0u64);

    let invalidate_run = move || {
        run_seq.update(|seq| *seq += 1);
        sim_state.set(SimRunState::Idle);
    };

    // Invalidate coaching, scenarios, and any in-flight/displayed Mechcore run when the replay, round, or side changes.
    Effect::new(move |_| {
        let _ = active_key.get();
        let _ = round_idx.get();
        let _ = own_idx.get();
        let _ = snapshot.with(|snap| snap.as_ref().map(|m| m.rounds.len()));
        coach_revision.update(|rev| *rev += 1);
        scenarios.set(Vec::new());
        invalidate_run();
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
        invalidate_run();
    };

    let run_mechcore = move |_| {
        let Some(callback) = on_detailed_fight else {
            return;
        };
        let Some((snap, round, own, _)) = current.get_untracked() else {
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
        let patch = PatchData::bundled();
        let queue: Vec<PendingScenario> = scenarios
            .get_untracked()
            .into_iter()
            .map(|scenario| {
                let (edited_round, _applied, notes) =
                    apply_edits(&round, &own.id, &scenario.edits, patch);
                PendingScenario {
                    name: scenario.name,
                    round: edited_round,
                    notes,
                }
            })
            .collect();
        let total = queue.len() + 1;
        run_seq.update(|seq| *seq += 1);
        let seq = run_seq.get_untracked();
        let started_all = now_ms();
        sim_state.set(SimRunState::Running {
            total,
            completed: 0,
            current_label: "Baseline".to_owned(),
            baseline: None,
            scenarios: Vec::new(),
        });

        let ctx = RunContext {
            callback,
            blue_id: blue.id.clone(),
            red_id: red.id.clone(),
            map_id,
            seq,
            started_all,
            run_seq,
            sim_state,
            queue: Arc::new(queue),
        };
        let started = now_ms();
        let next_ctx = ctx.clone();
        let on_complete = Callback::new(move |result: Result<([i32; 2], bool), String>| {
            if next_ctx.run_seq.try_get_untracked() != Some(next_ctx.seq) {
                return;
            }
            let elapsed_ms = started.and_then(|start| now_ms().map(|now| now - start));
            match result {
                Ok(([blue_damage_taken, red_damage_taken], original)) => {
                    let baseline = FightOutcome {
                        original,
                        blue_damage_taken,
                        red_damage_taken,
                        elapsed_ms,
                    };
                    dispatch_scenario(next_ctx.clone(), 0, baseline, Vec::new());
                }
                Err(message) => {
                    let _ = next_ctx.sim_state.try_set(SimRunState::Error(message));
                }
            }
        });
        callback.run(DetailedFightRequest {
            round,
            blue_id: ctx.blue_id,
            red_id: ctx.red_id,
            map_id: ctx.map_id,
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
                                        {if desktop { "No local replays found. Check the replay folder in Settings." } else { "Import a replay once to use it across tabs in this browser." }}
                                    </p>
                                }.into_any()
                            } else {
                                view! {
                                    <ul class="tg-replay-list">
                                        {list.into_iter().map(|entry| {
                                            let selected = {
                                                let key = entry.key.clone();
                                                Signal::derive(move || {
                                                    active_key.get().as_deref() == Some(key.as_str())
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
                        {(!desktop).then(|| view! { <button class="live-control tg-import" type="button" on:click=move |_| on_import.run(())>
                            "Import file"
                        </button> })}
                    </div>
                </aside>
                <div class="tg-main">
                {move || match current.get() {
                    None => view! {
                        <div class="live-card tg-empty">
                            <p>
                                {move || if active_key.get().is_some() {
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
                                                    invalidate_run();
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
                                                invalidate_run();
                                            }>
                                            "Placement sweep"
                                        </button>
                                        <button class="live-control" type="button"
                                            disabled=move || scenarios.get().is_empty()
                                            on:click=move |_| {
                                                scenarios.set(Vec::new());
                                                invalidate_run();
                                            }>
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
                                                <option value="" selected=true>"None"</option>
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
                                                                        invalidate_run();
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
                                        {
                                            let two_players = snap.meta.players.len() == 2;
                                            let mechcore_available = on_detailed_fight.is_some();
                                            view! {
                                                <button
                                                    class="live-control tg-run"
                                                    type="button"
                                                    disabled=move || {
                                                        !mechcore_available
                                                            || !two_players
                                                            || matches!(
                                                                sim_state.get(),
                                                                SimRunState::Running { .. }
                                                            )
                                                    }
                                                    aria-busy=move || {
                                                        matches!(
                                                            sim_state.get(),
                                                            SimRunState::Running { .. }
                                                        )
                                                        .to_string()
                                                    }
                                                    on:click=run_mechcore
                                                >
                                                    {move || {
                                                        if !mechcore_available {
                                                            "Mechcore unavailable on web".to_owned()
                                                        } else if let SimRunState::Running {
                                                            total,
                                                            completed,
                                                            ..
                                                        } = sim_state.get()
                                                        {
                                                            format!("Simulating ({}/{total})…", completed + 1)
                                                        } else if scenarios.get().is_empty() {
                                                            "Simulate baseline (Mechcore)".to_owned()
                                                        } else {
                                                            "Run Mechcore simulation".to_owned()
                                                        }
                                                    }}
                                                </button>
                                            }
                                        }
                                    </div>
                                </section>
                                <section class="live-card" aria-label="Simulator results">
                                    <div class="live-panel-heading">
                                        <h2>"Results"</h2>
                                        {move || match sim_state.get() {
                                            SimRunState::Done(result) => result.elapsed_ms.map(|ms| view! {
                                                <span class="mono panel-muted">{format!("{ms:.0} ms")}</span>
                                            }),
                                            _ => None,
                                        }}
                                    </div>
                                    {
                                        let players = snap.meta.players.clone();
                                        let own_id = own.id.clone();
                                        let mechcore_available = on_detailed_fight.is_some();
                                        move || {
                                            if !mechcore_available {
                                                return view! {
                                                    <p class="panel-muted">
                                                        "Mechcore combat simulation is unavailable in the web build. Open this replay in the desktop app to simulate baseline and what-if boards."
                                                    </p>
                                                }.into_any();
                                            }
                                            let (blue_label, red_label, own_is_blue) =
                                                match players.as_slice() {
                                                    [blue, red] => (
                                                        side_label(blue),
                                                        side_label(red),
                                                        blue.id == own_id,
                                                    ),
                                                    _ => ("Blue".to_owned(), "Red".to_owned(), true),
                                                };
                                            match sim_state.get() {
                                                SimRunState::Idle => {
                                                    let hint = if players.len() == 2 {
                                                        "Run Mechcore simulation to compare the baseline fight against each edited scenario."
                                                    } else {
                                                        "Mechcore simulation is only available for 2-player replays."
                                                    };
                                                    view! {
                                                        <p class="panel-muted">{hint}</p>
                                                    }.into_any()
                                                }
                                                SimRunState::Running {
                                                    total,
                                                    completed,
                                                    current_label,
                                                    baseline,
                                                    scenarios: partial_scenarios,
                                                } => {
                                                    view! {
                                                        <div role="status" aria-live="polite">
                                                            <p class="panel-muted">
                                                                {format!(
                                                                    "Simulating {} of {total}: {current_label}…",
                                                                    completed + 1
                                                                )}
                                                            </p>
                                                            {baseline.map(|base| {
                                                                render_results_view(
                                                                    &base,
                                                                    &partial_scenarios,
                                                                    &blue_label,
                                                                    &red_label,
                                                                    own_is_blue,
                                                                    None,
                                                                )
                                                            })}
                                                        </div>
                                                    }.into_any()
                                                }
                                                SimRunState::Error(message) => view! {
                                                    <p class="tg-detailed-error" role="alert">
                                                        {format!("Mechcore simulation failed: {message}")}
                                                    </p>
                                                }.into_any(),
                                                SimRunState::Done(result) => {
                                                    let export_json = serde_json::to_string_pretty(&result)
                                                        .unwrap_or_default();
                                                    render_results_view(
                                                        &result.baseline,
                                                        &result.scenarios,
                                                        &blue_label,
                                                        &red_label,
                                                        own_is_blue,
                                                        Some(export_json),
                                                    )
                                                    .into_any()
                                                }
                                            }
                                        }
                                    }
                                    <p class="panel-muted small">
                                        "Uses native Mechcore combat simulation. Edited boards are simulated from reconstructed state; only the original fight has a recorded result."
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

fn render_results_view(
    baseline: &FightOutcome,
    scenarios: &[ScenarioOutcome],
    blue_label: &str,
    red_label: &str,
    own_is_blue: bool,
    export_json: Option<String>,
) -> impl IntoView + use<> {
    let baseline_verdict = baseline.verdict(own_is_blue);
    let baseline_margin = baseline.margin(own_is_blue);
    let baseline_source = if baseline.original {
        "Replay actions and original seed"
    } else {
        "Reconstructed board. Some effects and the original seed may be missing."
    };
    let baseline_damage = format!(
        "{blue_label}: {} core damage taken · {red_label}: {} core damage taken",
        baseline.blue_damage_taken, baseline.red_damage_taken,
    );
    let rows: Vec<ScenarioOutcome> = scenarios.to_vec();

    view! {
        <div>
            <p><strong>{format!("Baseline: {baseline_verdict}")}</strong></p>
            <p class="panel-muted small">{baseline_source}</p>
            <p class="mono">{baseline_damage}</p>
            {(!rows.is_empty()).then(|| view! {
                <div class="tg-table" role="table" aria-label="Scenario results">
                    {rows.into_iter().map(|row| {
                        let notes = row.notes.clone();
                        match row.outcome {
                            Ok(outcome) => {
                                let delta = outcome.margin(own_is_blue) - baseline_margin;
                                let delta_label = format!("{delta:+} dmg");
                                let verdict = outcome.verdict(own_is_blue);
                                let damage_label = format!(
                                    "you -{} · enemy -{}",
                                    outcome.own_damage(own_is_blue),
                                    outcome.enemy_damage(own_is_blue),
                                );
                                view! {
                                    <div class="tg-row-result" role="row">
                                        <span class="tg-result-name">{row.name}</span>
                                        <span class="mono">{damage_label}</span>
                                        <span
                                            class="mono tg-delta"
                                            class:is-positive=(delta > 0)
                                            class:is-negative=(delta < 0)
                                        >
                                            {delta_label}
                                        </span>
                                        <span class="panel-muted">{verdict}</span>
                                        {(!notes.is_empty()).then(|| view! {
                                            <span class="tg-note">{notes.join("; ")}</span>
                                        })}
                                    </div>
                                }.into_any()
                            }
                            Err(message) => view! {
                                <div class="tg-row-result" role="row">
                                    <span class="tg-result-name">{row.name}</span>
                                    <span class="tg-detailed-error" role="alert">
                                        {format!("Simulation failed: {message}")}
                                    </span>
                                    {(!notes.is_empty()).then(|| view! {
                                        <span class="tg-note">{notes.join("; ")}</span>
                                    })}
                                </div>
                            }.into_any(),
                        }
                    }).collect_view()}
                </div>
            })}
            {export_json.map(|json| view! {
                <details class="tg-export">
                    <summary>"Export JSON"</summary>
                    <pre>{json}</pre>
                </details>
            })}
        </div>
    }
}

fn side_label(player: &tb_domain::PlayerMeta) -> String {
    if player.name.trim().is_empty() {
        "Player".to_owned()
    } else {
        player.name.clone()
    }
}
