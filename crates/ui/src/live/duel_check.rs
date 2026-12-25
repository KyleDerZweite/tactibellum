//! Desktop-only automatic Mechcore duel check for Live 1v1.

use std::time::Duration;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_actions::Decision;
use tb_domain::msg;

use super::DetailedFightRequest;
use crate::coach::sanitize_decision;
use crate::i18n::translate;
use crate::tr;

const DEBOUNCE_DURATION: Duration = Duration::from_millis(600);

#[derive(Debug, Clone, PartialEq)]
struct DuelCheckOutcome {
    own_damage_taken: i32,
    enemy_damage_taken: i32,
    winner: &'static str,
    elapsed_ms: Option<f64>,
}

impl DuelCheckOutcome {
    fn margin(&self) -> i64 {
        i64::from(self.enemy_damage_taken) - i64::from(self.own_damage_taken)
    }

    fn from_damage(
        blue_damage_taken: i32,
        red_damage_taken: i32,
        own_is_blue: bool,
        elapsed_ms: Option<f64>,
    ) -> Self {
        let (own_damage_taken, enemy_damage_taken) = if own_is_blue {
            (blue_damage_taken, red_damage_taken)
        } else {
            (red_damage_taken, blue_damage_taken)
        };
        let winner = match (own_damage_taken, enemy_damage_taken) {
            (0, 0) => msg!("Neither reactor took damage"),
            (0, _) => msg!("Your army wins"),
            (_, 0) => msg!("Enemy army wins"),
            _ => msg!("Both reactors took damage"),
        };
        Self {
            own_damage_taken,
            enemy_damage_taken,
            winner,
            elapsed_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
enum DuelCheckState {
    #[default]
    Idle,
    Running,
    Done(DuelCheckOutcome),
    Error(String),
}

#[derive(Debug, Clone)]
struct QueuedDuel {
    decision: Decision,
    fingerprint: String,
}

#[derive(Default)]
struct DuelFlightState {
    in_flight: bool,
    in_flight_fingerprint: Option<String>,
    requested: Option<String>,
    completed_fingerprint: Option<String>,
    queued: Option<QueuedDuel>,
    debounce_handle: Option<TimeoutHandle>,
}

impl DuelFlightState {
    fn clear_debounce(&mut self) {
        if let Some(handle) = self.debounce_handle.take() {
            handle.clear();
        }
    }
}

fn decision_fingerprint(decision: &Decision) -> String {
    serde_json::to_string(decision).unwrap_or_default()
}

fn dispatch_or_queue(
    flight: StoredValue<DuelFlightState, LocalStorage>,
    seq: RwSignal<u64>,
    state: RwSignal<DuelCheckState>,
    on_detailed_fight: Callback<DetailedFightRequest>,
    decision: Decision,
    fingerprint: String,
    force: bool,
) {
    let should_start = flight
        .try_update_value(|f| {
            if !force {
                if f.in_flight && f.in_flight_fingerprint.as_deref() == Some(fingerprint.as_str()) {
                    f.queued = None;
                    return false;
                }
                if !f.in_flight
                    && f.completed_fingerprint.as_deref() == Some(fingerprint.as_str())
                    && matches!(state.try_get_untracked(), Some(DuelCheckState::Done(_)))
                {
                    return false;
                }
            }
            if f.in_flight {
                f.queued = Some(QueuedDuel {
                    decision: decision.clone(),
                    fingerprint: fingerprint.clone(),
                });
                let _ = seq.try_update(|current| *current += 1);
                let _ = state.try_set(DuelCheckState::Running);
                return false;
            }
            f.in_flight = true;
            f.in_flight_fingerprint = Some(fingerprint.clone());
            f.queued = None;
            true
        })
        .unwrap_or(false);

    if should_start {
        start_duel_flight(flight, seq, state, on_detailed_fight, decision, fingerprint);
    }
}

fn start_duel_flight(
    flight: StoredValue<DuelFlightState, LocalStorage>,
    seq: RwSignal<u64>,
    state: RwSignal<DuelCheckState>,
    on_detailed_fight: Callback<DetailedFightRequest>,
    decision: Decision,
    fingerprint: String,
) {
    let own_is_blue = decision.own_blue;
    let _ = seq.try_update(|current| *current += 1);
    let Some(expected_seq) = seq.try_get_untracked() else {
        return;
    };
    let _ = state.try_set(DuelCheckState::Running);
    let started = web_sys::window()
        .and_then(|window| window.performance())
        .map(|perf| perf.now());
    let on_complete = Callback::new(move |result: Result<([i32; 2], bool), String>| {
        let next_queued = flight
            .try_update_value(|f| {
                f.in_flight = false;
                f.in_flight_fingerprint = None;
                f.queued.take()
            })
            .flatten();

        if let Some(queued) = next_queued {
            let started_queued = flight
                .try_update_value(|f| {
                    f.in_flight = true;
                    f.in_flight_fingerprint = Some(queued.fingerprint.clone());
                    true
                })
                .unwrap_or(false);
            if started_queued {
                start_duel_flight(
                    flight,
                    seq,
                    state,
                    on_detailed_fight,
                    queued.decision,
                    queued.fingerprint,
                );
            }
            return;
        }

        if seq.try_get_untracked() != Some(expected_seq)
            && !flight
                .try_with_value(|f| f.requested.as_ref() == Some(&fingerprint))
                .unwrap_or(false)
        {
            return;
        }
        let elapsed_ms = started.and_then(|start| {
            web_sys::window()
                .and_then(|window| window.performance())
                .map(|perf| perf.now() - start)
        });
        let next = match result {
            Ok(([blue_damage_taken, red_damage_taken], _original)) => {
                let _ = flight.try_update_value(|f| {
                    f.completed_fingerprint = Some(fingerprint.clone());
                });
                DuelCheckState::Done(DuelCheckOutcome::from_damage(
                    blue_damage_taken,
                    red_damage_taken,
                    own_is_blue,
                    elapsed_ms,
                ))
            }
            Err(message) => {
                let _ = flight.try_update_value(|f| {
                    f.completed_fingerprint = None;
                });
                DuelCheckState::Error(message)
            }
        };
        let _ = state.try_set(next);
    });
    on_detailed_fight.run(DetailedFightRequest {
        round: decision.round,
        blue_id: decision.blue,
        red_id: decision.red,
        map_id: None,
        on_complete,
    });
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(super) is the intended visibility"
)]
pub(super) fn LiveDuelCheck(
    on_detailed_fight: Callback<DetailedFightRequest>,
    build_decision: Callback<(u32, u8), Option<Decision>>,
    invalidate_key: Signal<u64>,
    round_key: Signal<(Option<String>, Option<u32>, bool)>,
) -> impl IntoView {
    let seq = RwSignal::new(0u64);
    let state = RwSignal::new(DuelCheckState::Idle);
    let baseline = RwSignal::new(None::<DuelCheckOutcome>);
    let scope = Memo::new(move |_| round_key.get());
    Effect::new(move |_| {
        scope.get();
        baseline.set(None);
    });
    let flight = StoredValue::new_local(DuelFlightState::default());

    on_cleanup(move || {
        let _ = flight.try_update_value(|f| {
            f.clear_debounce();
            f.queued = None;
        });
    });

    // Automatically run Mechcore duel check on valid 1v1 boards after a 600ms debounce.
    Effect::new(move |_| {
        let _ = invalidate_key.get();
        flight.update_value(DuelFlightState::clear_debounce);

        let Some(raw_decision) = build_decision.run((0, 0)) else {
            flight.update_value(|f| {
                f.queued = None;
                f.requested = None;
                f.completed_fingerprint = None;
            });
            seq.update(|current| *current += 1);
            state.set(DuelCheckState::Idle);
            return;
        };

        let decision = sanitize_decision(raw_decision);
        let fingerprint = decision_fingerprint(&decision);

        flight.update_value(|f| {
            f.requested = Some(fingerprint.clone());
            f.queued = None;
        });
        let duplicate = flight.with_value(|f| {
            (f.in_flight && f.in_flight_fingerprint.as_deref() == Some(fingerprint.as_str()))
                || (!f.in_flight
                    && f.completed_fingerprint.as_deref() == Some(fingerprint.as_str())
                    && matches!(state.get_untracked(), DuelCheckState::Done(_)))
        });
        if duplicate {
            flight.update_value(|f| f.queued = None);
            return;
        }

        flight.update_value(|f| {
            f.completed_fingerprint = None;
        });
        seq.update(|current| *current += 1);
        let scheduled_seq = seq.get_untracked();
        if !flight.with_value(|f| f.in_flight) {
            state.set(DuelCheckState::Idle);
        }

        if let Ok(handle) = set_timeout_with_handle(
            move || {
                let _ = flight.try_update_value(|f| {
                    f.debounce_handle = None;
                });
                if seq.try_get_untracked() != Some(scheduled_seq) {
                    return;
                }
                dispatch_or_queue(
                    flight,
                    seq,
                    state,
                    on_detailed_fight,
                    decision,
                    fingerprint,
                    false,
                );
            },
            DEBOUNCE_DURATION,
        ) {
            flight.update_value(|f| {
                f.debounce_handle = Some(handle);
            });
        }
    });

    let run_check = move |_| {
        flight.update_value(DuelFlightState::clear_debounce);
        let Some(raw_decision) = build_decision.run((0, 0)) else {
            state.set(DuelCheckState::Error(
                msg!("Add units on both sides in a 1v1 match to run the Mechcore duel check.")
                    .to_owned(),
            ));
            return;
        };
        let decision = sanitize_decision(raw_decision);
        let fingerprint = decision_fingerprint(&decision);
        dispatch_or_queue(
            flight,
            seq,
            state,
            on_detailed_fight,
            decision,
            fingerprint,
            true,
        );
    };

    view! {
        <section class="tg-detailed" aria-labelledby="live-duel-check-heading">
            <div class="live-panel-heading">
                <h3 id="live-duel-check-heading">{tr!("Mechcore duel check")}</h3>
                <span class="coach-badge">{tr!("Projected positions · Estimate")}</span>
            </div>
            <div class="coach-actions">
                <button
                    class="live-control coach-run"
                    type="button"
                    disabled=move || matches!(state.get(), DuelCheckState::Running)
                    aria-busy=move || matches!(state.get(), DuelCheckState::Running).to_string()
                    on:click=run_check
                >
                    {move || match state.get() {
                        DuelCheckState::Running => tr!("Checking duel…"),
                        DuelCheckState::Error(_) => tr!("Retry duel check"),
                        DuelCheckState::Done(_) => tr!("Re-run duel check"),
                        DuelCheckState::Idle => tr!("Run duel check"),
                    }}
                </button>
                {move || match state.get() {
                    DuelCheckState::Done(outcome) => outcome.elapsed_ms.map(|ms| view! {
                        <span class="mono panel-muted">{format!("{ms:.0} ms")}</span>
                    }),
                    _ => None,
                }}
            </div>
            {move || match state.get() {
                DuelCheckState::Idle => view! {
                    <p class="panel-muted small">
                        {tr!("Runs Mechcore automatically on valid projected 1v1 boards.")}
                    </p>
                }.into_any(),
                DuelCheckState::Running => view! {
                    <p class="panel-muted small" role="status" aria-live="polite">
                        {tr!("Running Mechcore duel simulation on the projected board…")}
                    </p>
                }.into_any(),
                DuelCheckState::Error(message) => view! {
                    <p class="tg-detailed-error" role="alert">
                        {tr!("Duel check failed: {}", translate(&message))}
                    </p>
                }.into_any(),
                DuelCheckState::Done(outcome) => view! {
                    <div role="status" aria-live="polite">
                        <p><strong>{translate(outcome.winner)}</strong></p>
                        {let margin = outcome.margin(); move || baseline.get().map(|saved| view! {
                            <p class="mono">{tr!("Margin vs saved board: {} HP", format!("{:+}", margin - saved.margin()))}</p>
                        })}
                        <button class="live-control" type="button" on:click=move |_| {
                            if let DuelCheckState::Done(result) = state.get_untracked() { baseline.set(Some(result)); }
                        }>{move || if baseline.get().is_some() {tr!("Replace baseline")} else {tr!("Save as baseline")}}</button>
                        <p class="mono">
                            {tr!(
                                "Your reactor: {} damage · Enemy reactor: {} damage",
                                outcome.own_damage_taken,
                                outcome.enemy_damage_taken,
                            )}
                        </p>
                        <p class="panel-muted small">
                            {tr!("Projected board positions and missing seed or unconfirmed effects can shift the actual fight.")}
                        </p>
                    </div>
                }.into_any(),
            }}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn margin_compares_reactor_damage_from_the_active_seat() {
        let loss = DuelCheckOutcome::from_damage(300, 0, true, None);
        let win = DuelCheckOutcome::from_damage(0, 200, true, None);
        assert_eq!(win.margin() - loss.margin(), 500);
        assert_eq!(
            DuelCheckOutcome::from_damage(0, 200, false, None).margin(),
            -200
        );
    }

    #[test]
    fn outcome_maps_own_and_enemy_damage_for_both_sides() {
        let own_blue = DuelCheckOutcome::from_damage(0, 420, true, Some(12.0));
        assert_eq!(own_blue.own_damage_taken, 0);
        assert_eq!(own_blue.enemy_damage_taken, 420);
        assert_eq!(own_blue.winner, "Your army wins");

        let own_red = DuelCheckOutcome::from_damage(0, 420, false, None);
        assert_eq!(own_red.own_damage_taken, 420);
        assert_eq!(own_red.enemy_damage_taken, 0);
        assert_eq!(own_red.winner, "Enemy army wins");

        let draw = DuelCheckOutcome::from_damage(0, 0, true, None);
        assert_eq!(draw.winner, "Neither reactor took damage");

        let mutual = DuelCheckOutcome::from_damage(100, 200, true, None);
        assert_eq!(mutual.winner, "Both reactors took damage");
    }
}
