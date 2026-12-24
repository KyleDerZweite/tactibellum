//! Collapsible Live Insights panel with a transparent army-value fallback.

use std::collections::BTreeMap;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_analysis::metrics::unit_value;
use tb_board::Side;
use tb_domain::PatchData;
use tb_domain::live::LiveSession;

use crate::live::{LiveBoardState, SurrogatePrediction, SurrogateRequest};
use crate::player_names::PlayerNames;
use tb_actions::Decision;

const MIN_INSIGHT_ROUND: u32 = 2;
const UNAVAILABLE_MESSAGE: &str =
    "Kein aktives Modell geladen – Armeewert nicht verfügbar, daher keine Schätzung.";

#[derive(Clone, PartialEq)]
enum PredictionState {
    /// Local ONNX surrogate model prediction for the active game build.
    Surrogate {
        model_id: String,
        reported_accuracy: Option<f64>,
        left_round_win_prob: f64,
        expected_hp_delta: f64,
    },
    Fallback {
        left_value: f64,
        right_value: f64,
    },
    /// Armies are present but the catalog has no value for any squad.
    Unavailable,
}

fn surrogate_summary(model_id: &str, reported_accuracy: Option<f64>) -> String {
    match reported_accuracy {
        Some(acc) => format!("Modell: {model_id} · Genauigkeit ~{:.1} %", acc * 100.0),
        None => format!("Modell: {model_id} · lokales Surrogate-Modell aktiv"),
    }
}

fn format_hp_delta(delta: f64) -> String {
    let rounded = delta.round();
    if rounded > 0.0 {
        format!("+{rounded:.0} HP")
    } else if rounded < 0.0 {
        format!("{rounded:.0} HP")
    } else {
        "0 HP".to_owned()
    }
}

#[derive(Clone, PartialEq)]
struct InsightSnapshot {
    battle_id: Option<String>,
    round: u32,
    is_spectating: bool,
    left_name: String,
    right_name: String,
    prediction: PredictionState,
    model_estimate: Option<f64>,
    left_squads: usize,
    right_squads: usize,
    left_techs: usize,
    right_techs: usize,
    left_hp: Option<u32>,
    right_hp: Option<u32>,
}

fn format_pct(prob: f64) -> String {
    format!("{:.0}%", (prob * 100.0).clamp(0.0, 100.0))
}

fn trend_label(history: &BTreeMap<u32, f64>) -> (&'static str, String) {
    let Some((_, &first)) = history.iter().next() else {
        return ("Steady", "n/a".to_owned());
    };
    let Some((_, &last)) = history.iter().next_back() else {
        return ("Steady", "n/a".to_owned());
    };
    if history.len() < 2 {
        return ("Initial", format_pct(last));
    }
    let delta_pp = (last - first) * 100.0;
    let label = if delta_pp >= 4.0 {
        "Rising"
    } else if delta_pp <= -4.0 {
        "Falling"
    } else {
        "Steady"
    };
    let sign = if delta_pp >= 0.0 { "+" } else { "" };
    (label, format!("{sign}{delta_pp:.0} pp"))
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(super) is the intended visibility"
)]
pub(super) fn LiveInsightsPanel(
    build_decision: Callback<(u32, u8), Option<Decision>>,
    revision: ReadSignal<u64>,
    board: LiveBoardState,
    session: Signal<LiveSession>,
    player_names: PlayerNames,
    open: RwSignal<bool>,
    #[prop(optional_no_strip)] on_predict: Option<Callback<SurrogateRequest>>,
) -> impl IntoView {
    let history = RwSignal::new((Option::<String>::None, BTreeMap::<u32, f64>::new()));
    let surrogate_cache = RwSignal::new(Option::<(String, SurrogatePrediction)>::None);
    let last_request_key = RwSignal::new(Option::<String>::None);

    let request = Memo::new(move |_| {
        revision.get();
        if !open.get() {
            return None;
        }
        session.with(|s| {
            if s.round? < MIN_INSIGHT_ROUND || s.players.len() != 2 {
                return None;
            }
            let supply = s
                .players
                .iter()
                .find(|p| p.is_local)
                .and_then(|p| p.round_supply.get(&s.round?)?.remaining)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or_default();
            let decision = build_decision.run((supply, 0))?;
            let key = serde_json::to_string(&(&s.battle_id, &decision)).ok()?;
            Some((key, decision))
        })
    });
    let insight = Memo::new(move |_| {
        if !open.get() {
            return None;
        }
        let (own_squads, enemy_squads) = board.sides();
        let own_is_blue = board.own_side.get() == Side::South;
        let cached_surrogate = surrogate_cache.get();
        session.with(|s| {
            let round = s.round?;
            if round < MIN_INSIGHT_ROUND || s.players.len() != 2 {
                return None;
            }
            if own_squads.is_empty() && enemy_squads.is_empty() {
                return None;
            }
            let (request_key, decision) = request.get()?;
            let patch = PatchData::bundled();
            let (own_seat, enemy_seat) = if own_is_blue {
                ("blue", "red")
            } else {
                ("red", "blue")
            };
            let side_value = |seat: &str| {
                decision
                    .round
                    .players
                    .get(seat)
                    .map(|state| {
                        state
                            .units
                            .iter()
                            .map(|unit| unit_value(unit, patch))
                            .sum::<f64>()
                    })
                    .unwrap_or_default()
            };
            let own_value = side_value(own_seat);
            let enemy_value = side_value(enemy_seat);
            let active_surrogate = cached_surrogate
                .as_ref()
                .filter(|(key, _)| *key == request_key)
                .map(|(_, pred)| pred);
            let prediction = if let Some(pred) = active_surrogate {
                let left_round_win_prob = if own_is_blue {
                    pred.blue_round_win_prob
                } else {
                    1.0 - pred.blue_round_win_prob
                }
                .clamp(0.01, 0.99);
                let expected_hp_delta = if own_is_blue {
                    pred.expected_hp_delta
                } else {
                    -pred.expected_hp_delta
                };
                PredictionState::Surrogate {
                    model_id: pred.model_id.clone(),
                    reported_accuracy: pred.reported_accuracy,
                    left_round_win_prob,
                    expected_hp_delta,
                }
            } else if own_value + enemy_value > 0.0 {
                PredictionState::Fallback {
                    left_value: own_value,
                    right_value: enemy_value,
                }
            } else {
                PredictionState::Unavailable
            };

            let (left_player, right_player) = match s.players.as_slice() {
                [first, second] if first.is_local => (first, second),
                [first, second] if second.is_local => (second, first),
                [first, second] => (first, second),
                _ => return None,
            };
            let left_name = if left_player.name.is_empty() {
                "Player 1".to_owned()
            } else {
                player_names.display(&left_player.name)
            };
            let right_name = if right_player.name.is_empty() {
                "Player 2".to_owned()
            } else {
                player_names.display(&right_player.name)
            };
            let left_techs: usize = left_player.board.bought_techs.values().map(Vec::len).sum();
            let right_techs: usize = right_player.board.bought_techs.values().map(Vec::len).sum();
            let model_estimate = match prediction {
                PredictionState::Surrogate {
                    left_round_win_prob,
                    ..
                } => Some(left_round_win_prob),
                _ => None,
            };
            Some(InsightSnapshot {
                battle_id: s.battle_id.clone(),
                round,
                is_spectating: s.is_spectating,
                left_name,
                right_name,
                prediction,
                model_estimate,
                left_squads: own_squads.len(),
                right_squads: enemy_squads.len(),
                left_techs,
                right_techs,
                left_hp: left_player.reactor_hp,
                right_hp: right_player.reactor_hp,
            })
        })
    });

    Effect::new(move |_| {
        let Some(callback) = on_predict else {
            return;
        };
        let Some((key, decision)) = request.get() else {
            last_request_key.set(None);
            return;
        };
        if last_request_key.with_untracked(|prev| prev.as_deref() == Some(key.as_str())) {
            return;
        }
        last_request_key.set(Some(key.clone()));
        callback.run(SurrogateRequest {
            decision,
            build: None,
            on_complete: Callback::new(
                move |result: Result<Option<SurrogatePrediction>, String>| {
                    if last_request_key.try_get_untracked().flatten().as_ref() != Some(&key) {
                        return;
                    }
                    if let Ok(Some(prediction)) = result {
                        surrogate_cache.set(Some((key.clone(), prediction)));
                    } else {
                        surrogate_cache.update(|current| {
                            if current.as_ref().is_some_and(|(k, _)| *k == key) {
                                *current = None;
                            }
                        });
                    }
                },
            ),
        });
    });

    Effect::new(move |_| {
        let Some(snap) = insight.get() else {
            return;
        };
        let Some(prob) = snap.model_estimate else {
            return;
        };
        history.update(|(battle, rounds)| {
            if *battle != snap.battle_id {
                *battle = snap.battle_id.clone();
                rounds.clear();
            }
            rounds.insert(snap.round, prob);
        });
    });

    view! {
        <aside
            class="live-card live-board-panel live-unit-drawer live-insights-drawer"
            class:is-collapsed=move || !open.get()
            aria-label="Match insights"
        >
            <button
                type="button"
                class="live-unit-drawer-toggle"
                aria-expanded=move || open.get().to_string()
                aria-controls="live-insights-body"
                title=move || if open.get() { "Collapse insights" } else { "Expand insights" }
                on:click=move |_| open.update(|is_open| *is_open = !*is_open)
            >
                <span class="live-unit-drawer-chevron" aria-hidden="true">
                    {move || if open.get() { "◂" } else { "▸" }}
                </span>
                <span class="live-unit-drawer-label">"Insights"</span>
            </button>
            <div id="live-insights-body" class="live-insights-body" hidden=move || !open.get()>
                {move || match insight.get() {
                    None => {
                        let current_round = session.with(|s| s.round);
                        let hint = match current_round {
                            Some(r) if r < MIN_INSIGHT_ROUND => {
                                format!("Insights unlock from Round {MIN_INSIGHT_ROUND} (currently Round {r}).")
                            }
                            _ => "Waiting for a 1v1 match (Round 2+) for board insights.".to_owned(),
                        };
                        view! {
                            <p class="live-insights-hint">{hint}</p>
                        }.into_any()
                    }
                    Some(snap) => {
                        let rounds = history.with(|(battle, map)| if *battle == snap.battle_id {map.clone()} else {BTreeMap::new()});
                        let (trend, trend_delta) = trend_label(&rounds);
                        let hp_summary = match (snap.left_hp, snap.right_hp) {
                            (Some(l), Some(r)) => format!("{l} vs {r}"),
                            _ => "n/a".to_owned(),
                        };
                        let stats = view! {
                            <dl class="live-insights-stats">
                                <div>
                                    <dt>"Squads"</dt>
                                    <dd class="mono">{snap.left_squads}" vs "{snap.right_squads}</dd>
                                </div>
                                <div>
                                    <dt>"Techs"</dt>
                                    <dd class="mono">{snap.left_techs}" vs "{snap.right_techs}</dd>
                                </div>
                                <div>
                                    <dt>"HP"</dt>
                                    <dd class="mono">{hp_summary.clone()}</dd>
                                </div>
                            </dl>
                        };
                        match snap.prediction.clone() {
                            PredictionState::Unavailable => view! {
                                <div class="live-insights-content">
                                    <div class="live-insights-header">
                                        <span class="live-insights-badge">
                                            {if snap.is_spectating { "Spectate" } else { "Live" }}
                                            {" · R"}{snap.round}
                                        </span>
                                    </div>
                                    <p class="live-insights-hint">{UNAVAILABLE_MESSAGE}</p>
                                    {stats}
                                </div>
                            }.into_any(),
                            PredictionState::Surrogate {
                                model_id,
                                reported_accuracy,
                                expected_hp_delta,
                                ..
                            } => {
                                let Some(model_estimate) = snap.model_estimate else {
                                    return ().into_any();
                                };
                                let left_pct = (model_estimate * 100.0).clamp(0.0, 100.0);
                                let right_pct = 100.0 - left_pct;
                                let favored = if model_estimate >= 0.52 {
                                    format!("Round estimate: {}", snap.left_name)
                                } else if model_estimate <= 0.48 {
                                    format!("Round estimate: {}", snap.right_name)
                                } else {
                                    "Round estimate: Even".to_owned()
                                };
                                view! {
                                    <div class="live-insights-content">
                                        <div class="live-insights-header">
                                            <span class="live-insights-badge">
                                                {if snap.is_spectating { "Spectate" } else { "Live" }}
                                                {" · R"}{snap.round}
                                            </span>
                                            <span class="live-insights-favored">{favored}</span>
                                        </div>
                                        <p class="live-insights-hint">{surrogate_summary(&model_id, reported_accuracy)}</p>
                                        <div class="live-insights-prob-labels">
                                            <span class="live-insights-side-left">
                                                {snap.left_name.clone()}" "
                                                <strong class="mono">{format_pct(model_estimate)}</strong>
                                            </span>
                                            <span class="live-insights-side-right">
                                                <strong class="mono">{format_pct(1.0 - model_estimate)}</strong>
                                                " "{snap.right_name.clone()}
                                            </span>
                                        </div>
                                        <div
                                            class="live-insights-bar"
                                            role="img"
                                            aria-label=format!(
                                                "Round model estimate: {} {:.0}% vs {} {:.0}%",
                                                snap.left_name, left_pct, snap.right_name, right_pct
                                            )
                                        >
                                            <div
                                                class="live-insights-bar-left"
                                                style=format!("width: {left_pct:.1}%")
                                            ></div>
                                        </div>
                                        <dl class="live-insights-stats">
                                            <div>
                                                <dt>"Expected HP"</dt>
                                                <dd class="mono">{format_hp_delta(expected_hp_delta)}</dd>
                                            </div>
                                            <div>
                                                <dt>"Trend"</dt>
                                                <dd class="mono">{trend}" ("{trend_delta}")"</dd>
                                            </div>
                                            <div>
                                                <dt>"Squads"</dt>
                                                <dd class="mono">{snap.left_squads}" vs "{snap.right_squads}</dd>
                                            </div>
                                            <div>
                                                <dt>"Techs"</dt>
                                                <dd class="mono">{snap.left_techs}" vs "{snap.right_techs}</dd>
                                            </div>
                                            <div>
                                                <dt>"HP"</dt>
                                                <dd class="mono">{hp_summary}</dd>
                                            </div>
                                        </dl>
                                        {(rounds.len() > 1).then(|| {
                                            let items: Vec<_> = rounds.into_iter().collect();
                                            view! {
                                                <div class="live-insights-history">
                                                    <span class="live-insights-history-title">"Round curve"</span>
                                                    <ul class="live-insights-history-list mono">
                                                        {items.into_iter().map(|(r, p)| view! {
                                                            <li>"R"{r}": "{format_pct(p)}</li>
                                                        }).collect_view()}
                                                    </ul>
                                                </div>
                                            }
                                        })}
                                    </div>
                                }.into_any()
                            }
                            PredictionState::Fallback { left_value, right_value } => view! {
                                <div class="live-insights-content">
                                    <p class="live-insights-hint">"Army value only · No model estimate"</p>
                                    <p class="mono">{format!("{} {:.0} vs {} {:.0}",snap.left_name,left_value,snap.right_name,right_value)}</p>
                                    {stats}
                                </div>
                            }.into_any(),
                        }
                    }
                }}
            </div>
        </aside>
    }
}

#[cfg(test)]
mod tests {
    use super::{format_hp_delta, surrogate_summary};
    #[test]
    fn surrogate_labels_format_model_accuracy_and_hp_delta() {
        assert_eq!(
            surrogate_summary("surrogate-v3-b2386", Some(0.6669)),
            "Modell: surrogate-v3-b2386 · Genauigkeit ~66.7 %"
        );
        assert_eq!(format_hp_delta(245.4), "+245 HP");
        assert_eq!(format_hp_delta(-120.2), "-120 HP");
        assert_eq!(format_hp_delta(0.0), "0 HP");
    }
}
