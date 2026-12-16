//! Collapsible Live Insights panel with model win-probability, trend, and edge breakdown.

use std::collections::BTreeMap;

use leptos::prelude::*;
use tb_analysis::surrogate::SurrogateModel;
use tb_board::Side;
use tb_domain::PatchData;
use tb_domain::live::{LivePredictionRecord, LiveSession};

use crate::coach::build_live_decision;
use crate::live::LiveBoardState;
use crate::player_names::PlayerNames;

const MIN_INSIGHT_ROUND: u32 = 2;

#[derive(Clone, PartialEq)]
struct InsightSnapshot {
    battle_id: Option<String>,
    round: u32,
    is_spectating: bool,
    left_id: String,
    left_name: String,
    right_id: String,
    right_name: String,
    left_round_win_prob: f64,
    left_match_win_prob: f64,
    sim_summary: String,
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

/// Combine current round probability, round history, reactor HP, and MMR prior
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

#[component]
pub(super) fn LiveInsightsPanel(
    board: LiveBoardState,
    session: Signal<LiveSession>,
    player_names: PlayerNames,
    open: RwSignal<bool>,
    #[prop(optional_no_strip)] on_record_prediction: Option<Callback<LivePredictionRecord>>,
) -> impl IntoView {
    let model = StoredValue::new(SurrogateModel::baseline());
    let history = RwSignal::new((Option::<String>::None, BTreeMap::<u32, f64>::new()));
    let last_recorded = RwSignal::new(Option::<(String, u32, i32)>::None);

    let insight = Memo::new(move |_| {
        let (own_squads, enemy_squads) = board.sides();
        let own_is_blue = board.own_side.get() == Side::South;
        session.with(|s| {
            let round = s.round?;
            if round < MIN_INSIGHT_ROUND || s.players.len() != 2 {
                return None;
            }
            if own_squads.is_empty() && enemy_squads.is_empty() {
                return None;
            }
            let decision = build_live_decision(&own_squads, &enemy_squads, own_is_blue, s, 200, 2)?;
            let (own_seat, enemy_seat) = if own_is_blue {
                ("blue", "red")
            } else {
                ("red", "blue")
            };
            let (left_round_win_prob, outcome) = model.with_value(|m| {
                m.predict_round_win(&decision.round, own_seat, enemy_seat, PatchData::bundled())
            })?;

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
            let sim_summary = match outcome.winner {
                Some(0) => format!("{left_name} ({:.0} val left)", outcome.p0_remaining_value),
                Some(1) => format!("{right_name} ({:.0} val left)", outcome.p1_remaining_value),
                _ => "Draw".to_owned(),
            };
            let left_techs: usize = left_player.board.bought_techs.values().map(Vec::len).sum();
            let right_techs: usize = right_player.board.bought_techs.values().map(Vec::len).sum();
            let prior_history = history.with_untracked(|(bid, map)| {
                if *bid == s.battle_id {
                    map.clone()
                } else {
                    BTreeMap::new()
                }
            });
            let left_match_win_prob = estimate_match_win_prob(
                round,
                left_round_win_prob,
                &prior_history,
                left_player.reactor_hp,
                right_player.reactor_hp,
                left_player.mmr,
                right_player.mmr,
            );

            Some(InsightSnapshot {
                battle_id: s.battle_id.clone(),
                round,
                is_spectating: s.is_spectating,
                left_id: left_player.id.clone(),
                left_name,
                right_id: right_player.id.clone(),
                right_name,
                left_round_win_prob,
                left_match_win_prob,
                sim_summary,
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
        let Some(snap) = insight.get() else {
            return;
        };
        history.update(|(battle, rounds)| {
            if *battle != snap.battle_id {
                *battle = snap.battle_id.clone();
                rounds.clear();
            }
            rounds.insert(snap.round, snap.left_match_win_prob);
        });
        if let Some(callback) = on_record_prediction
            && let Some(battle_id) = snap.battle_id.clone()
        {
            let pct_key = (snap.left_match_win_prob * 1000.0).round() as i32;
            let key = (battle_id.clone(), snap.round, pct_key);
            if last_recorded.get_untracked().as_ref() != Some(&key) {
                last_recorded.set(Some(key));
                let predicted_winner_id = if snap.left_match_win_prob >= 0.5 {
                    snap.left_id.clone()
                } else {
                    snap.right_id.clone()
                };
                callback.run(LivePredictionRecord {
                    battle_id,
                    round: snap.round,
                    is_spectating: snap.is_spectating,
                    player0_id: snap.left_id,
                    player0_name: snap.left_name,
                    player1_id: snap.right_id,
                    player1_name: snap.right_name,
                    player0_win_prob: snap.left_match_win_prob,
                    predicted_winner_id,
                    actual_winner_id: None,
                    matched_replay_path: None,
                });
            }
        }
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
                                format!("Model win probability unlocks from Round {MIN_INSIGHT_ROUND} (currently Round {r}).")
                            }
                            _ => "Waiting for a 1v1 match (Round 2+) to estimate win probability.".to_owned(),
                        };
                        view! {
                            <p class="live-insights-hint">{hint}</p>
                        }.into_any()
                    }
                    Some(snap) => {
                        let left_pct = (snap.left_match_win_prob * 100.0).clamp(0.0, 100.0);
                        let right_pct = 100.0 - left_pct;
                        let favored = if snap.left_match_win_prob >= 0.52 {
                            format!("Match pick: {}", snap.left_name)
                        } else if snap.left_match_win_prob <= 0.48 {
                            format!("Match pick: {}", snap.right_name)
                        } else {
                            "Match pick: Even".to_owned()
                        };
                        let rounds = history.with(|(_, map)| map.clone());
                        let (trend, trend_delta) = trend_label(&rounds);
                        let hp_summary = match (snap.left_hp, snap.right_hp) {
                            (Some(l), Some(r)) => format!("{l} vs {r}"),
                            _ => "—".to_owned(),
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
                                <div class="live-insights-prob-labels">
                                    <span class="live-insights-side-left">
                                        {snap.left_name.clone()}" "
                                        <strong class="mono">{format_pct(snap.left_match_win_prob)}</strong>
                                    </span>
                                    <span class="live-insights-side-right">
                                        <strong class="mono">{format_pct(1.0 - snap.left_match_win_prob)}</strong>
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
                                        <dd class="mono">{format_pct(snap.left_round_win_prob)}" vs "{format_pct(1.0 - snap.left_round_win_prob)}</dd>
                                    </div>
                                    <div>
                                        <dt>"Fast sim"</dt>
                                        <dd class="mono">{snap.sim_summary}</dd>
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
                }}
            </div>
        </aside>
    }
}
