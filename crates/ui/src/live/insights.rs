//! Collapsible Live Insights panel comparing army values, squads and techs.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_analysis::metrics::unit_value;
use tb_board::Side;
use tb_domain::PatchData;
use tb_domain::live::LiveSession;

use crate::live::LiveBoardState;
use crate::player_names::PlayerNames;
use crate::tr;
use tb_actions::Decision;

const MIN_INSIGHT_ROUND: u32 = 2;
#[derive(Clone, PartialEq)]
struct InsightSnapshot {
    round: u32,
    is_spectating: bool,
    left_name: String,
    right_name: String,
    /// Left and right army value, if the catalog knows at least one squad.
    army_values: Option<(f64, f64)>,
    left_squads: usize,
    right_squads: usize,
    left_techs: usize,
    right_techs: usize,
    left_hp: Option<u32>,
    right_hp: Option<u32>,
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
) -> impl IntoView {
    let decision = Memo::new(move |_| {
        revision.get();
        if !open.get() {
            return None;
        }
        session.with(|s| {
            if s.round? < MIN_INSIGHT_ROUND || s.players.len() != 2 {
                return None;
            }
            build_decision.run((0, 0))
        })
    });
    let insight = Memo::new(move |_| {
        if !open.get() {
            return None;
        }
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
            let decision = decision.get()?;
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
            let army_values = (own_value + enemy_value > 0.0).then_some((own_value, enemy_value));

            let (left_player, right_player) = match s.players.as_slice() {
                [first, second] if first.is_local => (first, second),
                [first, second] if second.is_local => (second, first),
                [first, second] => (first, second),
                _ => return None,
            };
            let left_name = if left_player.name.is_empty() {
                tr!("Player {}", 1)
            } else {
                player_names.display(&left_player.name)
            };
            let right_name = if right_player.name.is_empty() {
                tr!("Player {}", 2)
            } else {
                player_names.display(&right_player.name)
            };
            let left_techs: usize = left_player.board.bought_techs.values().map(Vec::len).sum();
            let right_techs: usize = right_player.board.bought_techs.values().map(Vec::len).sum();
            Some(InsightSnapshot {
                round,
                is_spectating: s.is_spectating,
                left_name,
                right_name,
                army_values,
                left_squads: own_squads.len(),
                right_squads: enemy_squads.len(),
                left_techs,
                right_techs,
                left_hp: left_player.reactor_hp,
                right_hp: right_player.reactor_hp,
            })
        })
    });

    view! {
        <aside
            class="live-card live-board-panel live-unit-drawer live-insights-drawer"
            class:is-collapsed=move || !open.get()
            aria-label=tr!("Match insights")
        >
            <button
                type="button"
                class="live-unit-drawer-toggle"
                aria-expanded=move || open.get().to_string()
                aria-controls="live-insights-body"
                title=move || if open.get() { tr!("Collapse insights") } else { tr!("Expand insights") }
                on:click=move |_| open.update(|is_open| *is_open = !*is_open)
            >
                <span class="live-unit-drawer-chevron" aria-hidden="true">
                    {move || if open.get() { "◂" } else { "▸" }}
                </span>
                <span class="live-unit-drawer-label">{tr!("Insights")}</span>
            </button>
            <div id="live-insights-body" class="live-insights-body" hidden=move || !open.get()>
                {move || match insight.get() {
                    None => {
                        let current_round = session.with(|s| s.round);
                        let hint = match current_round {
                            Some(r) if r < MIN_INSIGHT_ROUND => {
                                tr!("Insights unlock from Round {} (currently Round {}).", MIN_INSIGHT_ROUND, r)
                            }
                            _ => tr!("Waiting for a 1v1 match (Round 2+) for board insights.").to_owned(),
                        };
                        view! {
                            <p class="live-insights-hint">{hint}</p>
                        }.into_any()
                    }
                    Some(snap) => {
                        let hp_summary = match (snap.left_hp, snap.right_hp) {
                            (Some(l), Some(r)) => tr!("{} vs {}", l, r),
                            _ => tr!("n/a").to_owned(),
                        };
                        let stats = view! {
                            <dl class="live-insights-stats">
                                <div>
                                    <dt>{tr!("Squads")}</dt>
                                    <dd class="mono">{tr!("{} vs {}", snap.left_squads, snap.right_squads)}</dd>
                                </div>
                                <div>
                                    <dt>{tr!("Techs")}</dt>
                                    <dd class="mono">{tr!("{} vs {}", snap.left_techs, snap.right_techs)}</dd>
                                </div>
                                <div>
                                    <dt>{tr!("HP")}</dt>
                                    <dd class="mono">{hp_summary}</dd>
                                </div>
                            </dl>
                        };
                        let army_values = match snap.army_values {
                            Some((left, right)) => tr!(
                                "{} vs {}",
                                format!("{} {left:.0}", snap.left_name),
                                format!("{} {right:.0}", snap.right_name)
                            ),
                            None => tr!("No army value: none of these units are in the catalog.").to_owned(),
                        };
                        view! {
                            <div class="live-insights-content">
                                <div class="live-insights-header">
                                    <span class="live-insights-badge">
                                        {if snap.is_spectating { tr!("Spectate") } else { tr!("Live") }}
                                        {" · R"}{snap.round}
                                    </span>
                                </div>
                                <p class="live-insights-hint">{tr!("Army value")}</p>
                                <p class="mono">{army_values}</p>
                                {stats}
                            </div>
                        }.into_any()
                    }
                }}
            </div>
        </aside>
    }
}
