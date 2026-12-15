//! Desktop-only coaching panel shared by Simulator and Live views.
//!
//! Invokes the native desktop `coach` / `cancel_coach` commands through callbacks
//! supplied by `apps/web`. Never displays win probabilities; shows estimated
//! cost, location, mean/worst-case margin, downside notes and elapsed time on a
//! projected board.

use std::collections::BTreeMap;

use leptos::prelude::*;
use tb_analysis::coach::{Recommendation, Report};
use tb_analysis::decision::Decision;
use tb_analysis::live_calc::LiveSquadInput;
use tb_analysis::live_calc::{LiveDeviceInput, LiveSide};
use tb_domain::PatchData;
use tb_domain::live::LiveSession;

/// Request to run the native desktop coach on a sanitized decision snapshot.
#[derive(Debug, Clone)]
pub struct CoachRequest {
    pub decision: Decision,
    pub on_complete: Callback<Result<Report, String>>,
}

/// Desktop IPC callbacks for running and cancelling coaching.
#[derive(Debug, Clone, Copy)]
pub struct CoachCallbacks {
    pub on_coach: Callback<CoachRequest>,
    pub on_cancel: Callback<()>,
}

#[derive(Debug, Clone, PartialEq, Default)]
enum CoachState {
    #[default]
    Idle,
    Running,
    Done(Report),
    Error(String),
}

/// Strip recorded round outcomes and replace player identities with fixed
/// `"blue"` / `"red"` keys before crossing the Tauri IPC boundary.
pub fn sanitize_decision(mut decision: Decision) -> Decision {
    decision.round.outcome = None;
    let orig_blue = decision.blue;
    let orig_red = decision.red;

    let mut players = BTreeMap::new();
    if let Some(mut blue_state) = decision.round.players.remove(&orig_blue) {
        blue_state.actions.clear();
        blue_state.removed_units.clear();
        blue_state.player_id = "blue".to_owned();
        players.insert("blue".to_owned(), blue_state);
    }
    if let Some(mut red_state) = decision.round.players.remove(&orig_red) {
        red_state.actions.clear();
        red_state.removed_units.clear();
        red_state.player_id = "red".to_owned();
        players.insert("red".to_owned(), red_state);
    }

    decision.round.players = players;
    decision.blue = "blue".to_owned();
    decision.red = "red".to_owned();
    decision
}

/// Build a sanitized [`Decision`] from the Live view's current editable armies.
pub fn build_live_decision(
    own_squads: &[LiveSquadInput],
    enemy_squads: &[LiveSquadInput],
    own_is_blue: bool,
    session: &LiveSession,
    supply: u32,
    slots: u8,
) -> Option<Decision> {
    if own_squads.is_empty()
        || enemy_squads.is_empty()
        || session
            .mode
            .is_some_and(|mode| mode != tb_domain::MatchMode::OneVsOne)
    {
        return None;
    }
    let round = session.round.unwrap_or(1);
    let side = |local: bool, squads: &[LiveSquadInput]| {
        let board = if local {
            &session.own_board
        } else {
            &session.enemy_board
        };
        let player = session.players.iter().find(|p| p.is_local == local);
        LiveSide {
            squads: squads.to_vec(),
            bought_techs: board.bought_techs.clone(),
            unlocked_units: board.unlocked_units.clone(),
            reactor_hp: player.and_then(|p| p.reactor_hp).map(i64::from),
            loadout: player.map(|p| p.equipped_techs.clone()),
            remaining_supply: if local {
                i32::try_from(supply).ok()
            } else {
                player.and_then(|p| p.round_supply.get(&round)?.remaining)
            },
            devices: board
                .contraptions
                .iter()
                .filter(|c| c.round == round)
                .flat_map(|c| {
                    c.positions.iter().map(move |p| LiveDeviceInput {
                        id: c.id,
                        position: (f64::from(p.x), f64::from(p.y)),
                    })
                })
                .collect(),
            ..Default::default()
        }
    };
    let own = side(true, own_squads);
    let enemy = side(false, enemy_squads);
    let (blue, red) = if own_is_blue {
        (&own, &enemy)
    } else {
        (&enemy, &own)
    };
    let mut d =
        Decision::from_live(blue, red, round, None, Some(slots), PatchData::bundled()).ok()?;
    d.own_blue = own_is_blue;
    d.supply = supply;
    d.inferred = true;
    Some(d)
}

#[component]
pub fn CoachPanel(
    callbacks: CoachCallbacks,
    build_decision: Callback<(u32, u8), Option<Decision>>,
    invalidate_key: Signal<u64>,
    default_supply: Signal<u32>,
    #[prop(default = 2)] default_slots: u8,
    #[prop(default = "Add units on the board to run coaching.")] empty_hint: &'static str,
    #[prop(default = "Projected board · Estimates only")] projected_label: &'static str,
) -> impl IntoView {
    let supply = RwSignal::new(default_supply.get_untracked());
    let slots = RwSignal::new(default_slots.min(6));
    let coach_seq = RwSignal::new(0u64);
    let state = RwSignal::new(CoachState::Idle);

    // Sync supply when the underlying round/session supply changes.
    Effect::new(move |_| {
        supply.set(default_supply.get());
    });

    // Invalidate in-flight or displayed results on any board/round/control edit,
    // cancelling the native coach job if one is currently running.
    Effect::new(move |_| {
        let _ = invalidate_key.get();
        let _ = supply.get();
        let _ = slots.get();
        coach_seq.update(|seq| *seq += 1);
        if matches!(state.get_untracked(), CoachState::Running) {
            callbacks.on_cancel.run(());
        }
        state.set(CoachState::Idle);
    });

    on_cleanup(move || {
        if matches!(state.try_get_untracked(), Some(CoachState::Running)) {
            let _ = callbacks.on_cancel.try_run(());
        }
    });

    let cancel_coach = move |_| {
        coach_seq.update(|seq| *seq += 1);
        if matches!(state.get_untracked(), CoachState::Running) {
            callbacks.on_cancel.run(());
        }
        state.set(CoachState::Idle);
    };

    let run_coach = move |_| {
        let current_supply = supply.get_untracked();
        let current_slots = slots.get_untracked().min(6);
        let Some(raw_decision) = build_decision.run((current_supply, current_slots)) else {
            state.set(CoachState::Error(empty_hint.to_owned()));
            return;
        };
        let decision = sanitize_decision(raw_decision);
        coach_seq.update(|seq| *seq += 1);
        let seq = coach_seq.get_untracked();
        state.set(CoachState::Running);
        let on_complete = Callback::new(move |result: Result<Report, String>| {
            if coach_seq.try_get_untracked() != Some(seq) {
                return;
            }
            let next = match result {
                Ok(report) => CoachState::Done(report),
                Err(message) => CoachState::Error(message),
            };
            let _ = state.try_set(next);
        });
        callbacks.on_coach.run(CoachRequest {
            decision,
            on_complete,
        });
    };

    view! {
        <section class="coach-panel" aria-label="Coaching estimates">
            <div class="live-panel-heading">
                <h3>"Coach"</h3>
                <span class="coach-badge">{projected_label}</span>
            </div>
            <div class="coach-controls">
                <label class="coach-field">
                    <span>"Supply"</span>
                    <input
                        class="live-control mono"
                        type="number"
                        min="0"
                        step="50"
                        prop:value=move || supply.get().to_string()
                        on:input=move |ev| {
                            if let Ok(value) = event_target_value(&ev).trim().parse::<u32>() {
                                supply.set(value);
                            }
                        }
                    />
                </label>
                <label class="coach-field">
                    <span>"Slots"</span>
                    <select
                        class="live-control mono"
                        prop:value=move || slots.get().to_string()
                        on:change=move |ev| {
                            if let Ok(value) = event_target_value(&ev).parse::<u8>() {
                                slots.set(value.min(6));
                            }
                        }
                    >
                        {(0..=6u8).map(|count| view! {
                            <option value=count.to_string() selected=move || slots.get() == count>
                                {count.to_string()}
                            </option>
                        }).collect_view()}
                    </select>
                </label>
                <div class="coach-actions">
                    <button
                        class="live-control coach-run"
                        type="button"
                        disabled=move || matches!(state.get(), CoachState::Running)
                        aria-busy=move || matches!(state.get(), CoachState::Running).to_string()
                        on:click=run_coach
                    >
                        {move || if matches!(state.get(), CoachState::Running) {
                            "Coaching…"
                        } else {
                            "Coach"
                        }}
                    </button>
                    {move || matches!(state.get(), CoachState::Running).then(|| view! {
                        <button
                            class="live-control coach-cancel"
                            type="button"
                            on:click=cancel_coach
                        >
                            "Cancel"
                        </button>
                    })}
                </div>
            </div>
            {move || match state.get() {
                CoachState::Idle => view! {
                    <p class="panel-muted small">
                        "Compare extra plays against saving. Check XP and equipped techs in game."
                    </p>
                }.into_any(),
                CoachState::Running => view! {
                    <p class="panel-muted small" role="status" aria-live="polite">
                        "Evaluating candidate plays on the projected board…"
                    </p>
                }.into_any(),
                CoachState::Error(message) => view! {
                    <p class="coach-error" role="alert">
                        {format!("Coach unavailable: {message}")}
                    </p>
                }.into_any(),
                CoachState::Done(report) => {
                    let meta = if report.refused > 0 {
                        format!(
                            "{} ms · {} evaluated · {} refused",
                            report.elapsed_ms, report.evaluated, report.refused
                        )
                    } else {
                        format!("{} ms · {} evaluated", report.elapsed_ms, report.evaluated)
                    };
                    view! {
                        <div class="coach-results" role="status" aria-live="polite">
                            <div class="coach-meta">
                                <span class="mono panel-muted">{meta}</span>
                                {report.inferred.then(|| view! {
                                    <span class="coach-flag">"Inferred board"</span>
                                })}
                                {report.timed_out.then(|| view! {
                                    <span class="coach-flag coach-flag-warn">"Timed out"</span>
                                })}
                            </div>
                            {if report.rows.is_empty() {
                                view! {
                                    <p class="panel-muted small">
                                        "No paired fights completed. Check the board or try again."
                                    </p>
                                }.into_any()
                            } else {
                                view! {
                                    <ul class="coach-list">
                                        {report.rows.into_iter().map(render_row).collect_view()}
                                    </ul>
                                }.into_any()
                            }}
                        </div>
                    }.into_any()
                }
            }}
        </section>
    }
}

fn render_row(row: Recommendation) -> impl IntoView {
    let worst_positive = row.worst_margin > 0;
    let worst_negative = row.worst_margin < 0;
    view! {
        <li class="coach-row">
            <div class="coach-row-head">
                <span class="coach-row-label">{row.label}</span>
                <span class="mono coach-row-cost">{format!("{} supply", row.cost)}</span>
            </div>
            <div class="coach-row-metrics mono">
                <span class="coach-metric">
                    {format!("Avg {:+.0}", row.mean_margin)}
                </span>
                <span
                    class="coach-metric coach-worst"
                    class:is-positive=worst_positive
                    class:is-negative=worst_negative
                >
                    {format!("Worst {:+}", row.worst_margin)}
                </span>
                <span class="panel-muted">
                    {format!("{}/{} wins", row.wins, row.trials)}
                </span>
            </div>
            {(!row.downside.is_empty()).then(|| view! {
                <p class="coach-downside">{row.downside}</p>
            })}
        </li>
    }
}
