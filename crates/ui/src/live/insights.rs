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

use crate::coach::build_live_decision;
use crate::live::{LiveBoardState, SurrogatePrediction, SurrogateRequest};
use crate::player_names::PlayerNames;

const MIN_INSIGHT_ROUND: u32 = 2;
const FALLBACK_MESSAGE: &str =
    "Kein aktives Modell geladen – einfache Armeewert-Schätzung (Genauigkeit ~50 %)";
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
    /// No trained model is loaded. A small army-value edge shifts the prior from 50%.
    Fallback {
        left_round_win_prob: f64,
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
    left_match_win_prob: Option<f64>,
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

fn logit(p: f64) -> f64 {
    let p = p.clamp(1e-4, 1.0 - 1e-4);
    (p / (1.0 - p)).ln()
}

fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

/// Combine the current round estimate, round history, reactor HP, and MMR prior
/// into an overall match win probability for the left player.
fn estimate_match_win_prob(
    round: u32,
    round_win_prob: f64,
    history: &BTreeMap<u32, f64>,
    left_hp: Option<u32>,
    right_hp: Option<u32>,
    left_mmr: Option<i32>,
    right_mmr: Option<i32>,
) -> f64 {
    // Exponentially weighted average of observed round probabilities (current round weighted highest).
    let mut weighted_sum = round_win_prob * 2.0;
    let mut weight_total = 2.0;
    for (&r, &p) in history {
        if r < round {
            let age = (round - r) as f64;
            let w = 0.7_f64.powf(age);
            weighted_sum += p * w;
            weight_total += w;
        }
    }
    let avg_round_prob = weighted_sum / weight_total;
    let mut log_odds = logit(avg_round_prob) * 0.85;

    // Reactor HP edge matters more as the match goes deeper.
    if let (Some(l_hp), Some(r_hp)) = (left_hp, right_hp) {
        let max_hp = l_hp.max(r_hp).max(1) as f64;
        let hp_diff = (l_hp as f64 - r_hp as f64) / max_hp;
        let round_scale = (f64::from(round) / 6.0).clamp(0.35, 1.4);
        log_odds += hp_diff * 2.2 * round_scale;
    }

    // MMR prior decays as more rounds of actual board state are observed.
    if let (Some(l_mmr), Some(r_mmr)) = (left_mmr, right_mmr) {
        let mmr_prob = 1.0 / (1.0 + 10_f64.powf((r_mmr - l_mmr) as f64 / 400.0));
        let prior_weight = (1.0 / (1.0 + f64::from(round) * 0.35)).clamp(0.15, 0.55);
        log_odds += logit(mmr_prob) * prior_weight;
    }

    sigmoid(log_odds).clamp(0.01, 0.99)
}

fn trend_label(history: &BTreeMap<u32, f64>) -> (&'static str, String) {
    let Some((_, &first)) = history.iter().next() else {
        return ("Steady", "—".to_owned());
    };
    let Some((_, &last)) = history.iter().next_back() else {
        return ("Steady", "—".to_owned());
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

/// Lightweight fallback when no trained model is active: shrink the army-value share
/// toward 50% so a value edge moves the estimate only slightly.
fn fallback_round_probability(left_value: f64, right_value: f64) -> Option<f64> {
    let total = left_value + right_value;
    if !total.is_finite() || total <= 0.0 {
        return None;
    }
    Some((0.5 + 0.1 * (left_value - right_value) / total).clamp(0.05, 0.95))
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(super) is the intended visibility"
)]
pub(super) fn LiveInsightsPanel(
    board: LiveBoardState,
    session: Signal<LiveSession>,
    player_names: PlayerNames,
    open: RwSignal<bool>,
    #[prop(optional_no_strip)] on_predict: Option<Callback<SurrogateRequest>>,
) -> impl IntoView {
    let history = RwSignal::new((Option::<String>::None, BTreeMap::<u32, f64>::new()));
    let surrogate_cache = RwSignal::new(Option::<(String, SurrogatePrediction)>::None);
    let last_request_key = RwSignal::new(Option::<String>::None);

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
            let decision = build_live_decision(&own_squads, &enemy_squads, own_is_blue, s, 200, 2)?;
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
            let request_key = format!(
                "{}:{round}:{}:{}:{:.0}:{:.0}",
                s.battle_id.as_deref().unwrap_or(""),
                own_squads.len(),
                enemy_squads.len(),
                own_value,
                enemy_value,
            );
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
            } else {
                match fallback_round_probability(own_value, enemy_value) {
                    Some(left_round_win_prob) => PredictionState::Fallback {
                        left_round_win_prob,
                        left_value: own_value,
                        right_value: enemy_value,
                    },
                    None => PredictionState::Unavailable,
                }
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
            let left_match_win_prob = match prediction {
                PredictionState::Surrogate {
                    left_round_win_prob,
                    ..
                }
                | PredictionState::Fallback {
                    left_round_win_prob,
                    ..
                } => {
                    let prior_history = history.with_untracked(|(bid, map)| {
                        if *bid == s.battle_id {
                            map.clone()
                        } else {
                            BTreeMap::new()
                        }
                    });
                    Some(estimate_match_win_prob(
                        round,
                        left_round_win_prob,
                        &prior_history,
                        left_player.reactor_hp,
                        right_player.reactor_hp,
                        left_player.mmr,
                        right_player.mmr,
                    ))
                }
                PredictionState::Unavailable => None,
            };

            Some(InsightSnapshot {
                battle_id: s.battle_id.clone(),
                round,
                is_spectating: s.is_spectating,
                left_name,
                right_name,
                prediction,
                left_match_win_prob,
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
        if !open.get() {
            return;
        }
        let (own_squads, enemy_squads) = board.sides();
        let own_is_blue = board.own_side.get() == Side::South;
        let payload = session.with(|s| {
            let round = s.round?;
            if round < MIN_INSIGHT_ROUND || s.players.len() != 2 {
                return None;
            }
            if own_squads.is_empty() && enemy_squads.is_empty() {
                return None;
            }
            let decision = build_live_decision(&own_squads, &enemy_squads, own_is_blue, s, 200, 2)?;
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
            let key = format!(
                "{}:{round}:{}:{}:{:.0}:{:.0}",
                s.battle_id.as_deref().unwrap_or(""),
                own_squads.len(),
                enemy_squads.len(),
                side_value(own_seat),
                side_value(enemy_seat),
            );
            Some((key, decision))
        });
        let Some((key, decision)) = payload else {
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
        let Some(prob) = snap.left_match_win_prob else {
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
                            _ => "Waiting for a 1v1 match (Round 2+) to estimate win probability.".to_owned(),
                        };
                        view! {
                            <p class="live-insights-hint">{hint}</p>
                        }.into_any()
                    }
                    Some(snap) => {
                        let rounds = history.with(|(_, map)| map.clone());
                        let (trend, trend_delta) = trend_label(&rounds);
                        let hp_summary = match (snap.left_hp, snap.right_hp) {
                            (Some(l), Some(r)) => format!("{l} vs {r}"),
                            _ => "—".to_owned(),
                        };
                        let stats = view! {
                            <dl class="live-insights-stats">
                                <div>
                                    <dt>"Trend"</dt>
                                    <dd class="mono">{trend}" ("{trend_delta.clone()}")"</dd>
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
                                left_round_win_prob,
                                expected_hp_delta,
                            } => {
                                let Some(left_match_win_prob) = snap.left_match_win_prob else {
                                    return ().into_any();
                                };
                                let left_pct = (left_match_win_prob * 100.0).clamp(0.0, 100.0);
                                let right_pct = 100.0 - left_pct;
                                let favored = if left_match_win_prob >= 0.52 {
                                    format!("Match pick: {}", snap.left_name)
                                } else if left_match_win_prob <= 0.48 {
                                    format!("Match pick: {}", snap.right_name)
                                } else {
                                    "Match pick: Even".to_owned()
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
                                                <strong class="mono">{format_pct(left_match_win_prob)}</strong>
                                            </span>
                                            <span class="live-insights-side-right">
                                                <strong class="mono">{format_pct(1.0 - left_match_win_prob)}</strong>
                                                " "{snap.right_name.clone()}
                                            </span>
                                        </div>
                                        <div
                                            class="live-insights-bar"
                                            role="img"
                                            aria-label=format!(
                                                "Match win probability: {} {:.0}% vs {} {:.0}%",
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
                                                <dt>"This round"</dt>
                                                <dd class="mono">{format_pct(left_round_win_prob)}" vs "{format_pct(1.0 - left_round_win_prob)}</dd>
                                            </div>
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
                            PredictionState::Fallback {
                                left_round_win_prob,
                                left_value,
                                right_value,
                            } => {
                                let Some(left_match_win_prob) = snap.left_match_win_prob else {
                                    return ().into_any();
                                };
                                let left_pct = (left_match_win_prob * 100.0).clamp(0.0, 100.0);
                                let right_pct = 100.0 - left_pct;
                                let favored = if left_match_win_prob >= 0.52 {
                                    format!("Match pick: {}", snap.left_name)
                                } else if left_match_win_prob <= 0.48 {
                                    format!("Match pick: {}", snap.right_name)
                                } else {
                                    "Match pick: Even".to_owned()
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
                                        <p class="live-insights-hint">{FALLBACK_MESSAGE}</p>
                                        <div class="live-insights-prob-labels">
                                            <span class="live-insights-side-left">
                                                {snap.left_name.clone()}" "
                                                <strong class="mono">{format_pct(left_match_win_prob)}</strong>
                                            </span>
                                            <span class="live-insights-side-right">
                                                <strong class="mono">{format_pct(1.0 - left_match_win_prob)}</strong>
                                                " "{snap.right_name.clone()}
                                            </span>
                                        </div>
                                        <div
                                            class="live-insights-bar"
                                            role="img"
                                            aria-label=format!(
                                                "Match win probability: {} {:.0}% vs {} {:.0}%",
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
                                                <dt>"This round"</dt>
                                                <dd class="mono">{format_pct(left_round_win_prob)}" vs "{format_pct(1.0 - left_round_win_prob)}</dd>
                                            </div>
                                            <div>
                                                <dt>"Army value"</dt>
                                                <dd class="mono">{format!("{left_value:.0} vs {right_value:.0}")}</dd>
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
                        }
                    }
                }}
            </div>
        </aside>
    }
}

#[cfg(test)]
mod tests {
    use super::{fallback_round_probability, format_hp_delta, surrogate_summary};

    #[test]
    fn fallback_centers_equal_armies_at_half() {
        assert_eq!(fallback_round_probability(100.0, 100.0), Some(0.5));
    }

    #[test]
    fn fallback_shifts_gently_and_rejects_missing_value() {
        let edge = fallback_round_probability(100.0, 0.0).expect("value present");
        assert!((edge - 0.6).abs() < 1e-12);
        assert_eq!(fallback_round_probability(0.0, 0.0), None);
    }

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
