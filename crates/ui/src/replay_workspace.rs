//! Replay view: match switcher, tactical board, round timeline and the detail drawer.

use leptos::ev::KeyboardEvent;
#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_board::has_standard_board;
use tb_domain::{MatchMode, MatchSnapshot};

use crate::activity::ActivityPanel;
use crate::board::{TacticalBoard, UnitSelection};
use crate::board_export::{BoardExport, BoardExportCallbacks, ExportBoard};
use crate::coach::{CoachCallbacks, ReplayCoach};
use crate::components::{DropdownOption, Icon, IconKind, ThemeSelect, UnitChip};
use crate::i18n::{render, translate};
use crate::player_names::PlayerNames;
use crate::tactics::TacticsPanel;
use crate::tr;
use crate::units::UnitsPanel;
use crate::viewmodel::{
    HangarLoadout, MatchOutcome, MatchSummaryVM, ModeFilter, OutcomeFilter, QueueFilter,
    build_round_vms, resolve_own_player_index, shown_player_name,
};

fn has_tactical_board(snapshot: &MatchSnapshot) -> bool {
    has_standard_board(snapshot)
        || (matches!(snapshot.meta.mode, MatchMode::TwoVsTwo | MatchMode::Ffa)
            && snapshot.meta.players.len() == 4)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightDrawerMode {
    Activity,
    Counters,
    Units,
}

/// View 2: Match Viewer with Dual-Drawer Ergonomics (Left Quick-Replay-Switcher
/// default collapsed, Center True-Grid Board + Round Timeline, Right Activity/Counters/Units
/// Drawer default open).
#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; the crate root re-exports this item"
)]
pub fn ReplayWorkspace(
    #[prop(optional_no_strip)] on_coach: Option<CoachCallbacks>,
    #[prop(optional_no_strip)] on_export: Option<BoardExportCallbacks>,
    snapshot: MatchSnapshot,
    matches: Signal<Vec<MatchSummaryVM>>,
    active_match_key: Signal<Option<String>>,
    preferred_player: Signal<String>,
    player_names: PlayerNames,
    default_flipped: Signal<bool>,
    right_drawer_open: RwSignal<bool>,
    right_drawer_mode: RwSignal<RightDrawerMode>,
    inspected_unit_id: RwSignal<Option<String>>,
    loadout: RwSignal<HangarLoadout>,
    on_open_match: Callback<String>,
) -> impl IntoView {
    let snapshot = StoredValue::new(snapshot);
    let round_count = snapshot.with_value(|s| s.rounds.len());
    let round_index = RwSignal::new(0usize);

    // Left drawer (Quick-Replay-Switcher) starts collapsed by default.
    let left_open = RwSignal::new(false);
    let switcher_query = RwSignal::new(String::new());
    let switcher_queue = RwSignal::new(QueueFilter::All);
    let switcher_mode = RwSignal::new(ModeFilter::All);
    let switcher_outcome = RwSignal::new(OutcomeFilter::All);

    // Board unit selection (player_id, instance_id) + active tech IDs for Unit Inspector.
    let selected_instance = RwSignal::new(None::<(String, String)>);
    let highlighted_unit = RwSignal::new(None);
    let active_tech_ids = RwSignal::new(Vec::<String>::new());

    let own_player_idx = Memo::new(move |_| {
        let pref = preferred_player.get();
        snapshot.with_value(|s| resolve_own_player_index(s, &pref))
    });

    let rounds = Memo::new(move |_| {
        let own_idx = own_player_idx.get();
        snapshot.with_value(|s| build_round_vms(s, own_idx))
    });

    let export_board = Callback::new(move |()| {
        snapshot.with_value(|s| {
            let number = s.rounds.get(round_index.get_untracked())?.round_number;
            let own = &s.meta.players.first()?.id;
            let decision =
                tb_actions::Decision::from_replay_round(s, number, own, Some(0), Some(0)).ok()?;
            Some(ExportBoard {
                round: decision.round,
                blue: decision.blue,
                red: decision.red,
                map_id: decision.map_id,
            })
        })
    });

    let tactical_board = snapshot.with_value(has_tactical_board);
    let timeline_strip = NodeRef::<leptos::html::Div>::new();

    Effect::new(move |_| {
        let _ = round_index.get();
        if let Some(strip) = timeline_strip.get()
            && let Ok(Some(selected)) = strip.query_selector("[aria-selected=\"true\"]")
        {
            selected.scroll_into_view();
        }
    });

    let select_round = move |next: usize| {
        if next < round_count {
            if round_index.get_untracked() != next {
                highlighted_unit.set(None);
            }
            round_index.set(next);
            selected_instance.set(None);
            active_tech_ids.set(Vec::new());
        }
    };

    let on_board_select = Callback::new(move |(sel, _from_kb): (UnitSelection, bool)| {
        let (player_id, instance_id, unit_id, techs) = sel;
        selected_instance.set(Some((player_id, instance_id)));
        active_tech_ids.set(techs);
        inspected_unit_id.set(Some(unit_id));
        right_drawer_mode.set(RightDrawerMode::Units);
        right_drawer_open.set(true);
    });

    let on_inspect_unit = Callback::new(move |unit_id: String| {
        selected_instance.set(None);
        active_tech_ids.set(Vec::new());
        inspected_unit_id.set(Some(unit_id));
        right_drawer_mode.set(RightDrawerMode::Units);
        right_drawer_open.set(true);
    });

    // Global ArrowLeft / ArrowRight keyboard navigation for Round Timeline.
    let key_handle = window_event_listener(leptos::ev::keydown, move |ev: KeyboardEvent| {
        if round_count == 0 {
            return;
        }
        // Do not hijack arrows when a modal dialog is open.
        if let Some(doc) = leptos::web_sys::window().and_then(|w| w.document())
            && doc
                .query_selector("[role=\"dialog\"]")
                .ok()
                .flatten()
                .is_some()
        {
            return;
        }
        // Do not hijack arrows while typing in an input or select.
        if let Some(target) = ev.target()
            && let Some(el) = wasm_bindgen::JsCast::dyn_ref::<web_sys::Element>(&target)
        {
            let tag = el.tag_name().to_uppercase();
            if matches!(tag.as_str(), "INPUT" | "TEXTAREA" | "SELECT") {
                return;
            }
        }
        let current = round_index.get_untracked();
        match ev.key().as_str() {
            "ArrowLeft" if current > 0 => {
                ev.prevent_default();
                select_round(current - 1);
            }
            "ArrowRight" if current + 1 < round_count => {
                ev.prevent_default();
                select_round(current + 1);
            }
            _ => {}
        }
    });
    on_cleanup(move || key_handle.remove());

    view! {
        <div
            class="match-workspace"
            class:left-open=move || left_open.get()
            class:right-open=move || right_drawer_open.get()
        >
            // Left Drawer: Quick-Replay-Switcher (default collapsed)
            <aside class="left-drawer" aria-label=tr!("Quick Replay Switcher")>
                <button
                    type="button"
                    class="drawer-edge-tab drawer-edge-tab--left"
                    aria-expanded=move || left_open.get().to_string()
                    title=tr!("Toggle Quick Replay Switcher")
                    on:click=move |_| left_open.update(|v| *v = !*v)
                >
                    {move || {
                        let kind = if left_open.get() { IconKind::ChevronLeft } else { IconKind::ChevronRight };
                        view! { <Icon kind=kind /> }
                    }}
                </button>
                <div class="left-drawer-inner" hidden=move || !left_open.get()>
                    <div class="drawer-header">
                        <h2 class="section-heading">{tr!("Matches")}</h2>
                        <input
                            type="search"
                            class="switcher-search"
                            placeholder=tr!("Search player or opponent…")
                            aria-label=tr!("Search matches by player or opponent")
                            prop:value=move || switcher_query.get()
                            on:input=move |ev| switcher_query.set(event_target_value(&ev))
                        />
                        <div class="switcher-filters">
                            <ThemeSelect
                                value=Signal::derive(move || format!("{:?}", switcher_queue.get()))
                                options=Signal::derive(|| vec![
                                    DropdownOption::new("All", tr!("All Queues")),
                                    DropdownOption::new("Ranked", tr!("Ranked")),
                                    DropdownOption::new("Casual", tr!("Casual")),
                                ])
                                on_change=Callback::new(move |value: String| {
                                    switcher_queue.set(match value.as_str() {
                                        "Ranked" => QueueFilter::Ranked,
                                        "Casual" => QueueFilter::Casual,
                                        _ => QueueFilter::All,
                                    });
                                })
                                aria_label=tr!("Filter replay list by queue").to_owned()
                                class="switcher-filter-select".to_owned()
                            />
                            <ThemeSelect
                                value=Signal::derive(move || format!("{:?}", switcher_mode.get()))
                                options=Signal::derive(|| vec![
                                    DropdownOption::new("All", tr!("All Modes")),
                                    DropdownOption::new("OneVsOne", "1v1"),
                                    DropdownOption::new("TwoVsTwo", "2v2"),
                                    DropdownOption::new("FourPlayer", tr!("4 Player")),
                                ])
                                on_change=Callback::new(move |value: String| {
                                    switcher_mode.set(match value.as_str() {
                                        "OneVsOne" => ModeFilter::OneVsOne,
                                        "TwoVsTwo" => ModeFilter::TwoVsTwo,
                                        "FourPlayer" => ModeFilter::FourPlayer,
                                        _ => ModeFilter::All,
                                    });
                                })
                                aria_label=tr!("Filter replay list by mode").to_owned()
                                class="switcher-filter-select".to_owned()
                            />
                            <ThemeSelect
                                value=Signal::derive(move || format!("{:?}", switcher_outcome.get()))
                                options=Signal::derive(|| vec![
                                    DropdownOption::new("All", tr!("All Outcomes")),
                                    DropdownOption::new("Wins", tr!("Win")),
                                    DropdownOption::new("Losses", tr!("Loss")),
                                    DropdownOption::new("Spectated", tr!("Spectate")),
                                ])
                                on_change=Callback::new(move |value: String| {
                                    switcher_outcome.set(match value.as_str() {
                                        "Wins" => OutcomeFilter::Wins,
                                        "Losses" => OutcomeFilter::Losses,
                                        "Spectated" => OutcomeFilter::Spectated,
                                        _ => OutcomeFilter::All,
                                    });
                                })
                                aria_label=tr!("Filter replay list by outcome").to_owned()
                                class="switcher-filter-select".to_owned()
                            />
                        </div>
                    </div>
                    <ul class="switcher-list">
                        {move || {
                            let q = switcher_query.with(|s| s.trim().to_lowercase());
                            let qf = switcher_queue.get();
                            let mf = switcher_mode.get();
                            let of = switcher_outcome.get();
                            let active = active_match_key.get();
                            matches.with(|list| {
                                list.iter()
                                    .filter(|m| {
                                        q.is_empty()
                                            || m.opponent_name.to_lowercase().contains(&q)
                                            || m.player_name.to_lowercase().contains(&q)
                                    })
                                    .filter(|m| qf.matches(m.is_ranked) && mf.matches(m.mode) && of.matches(m.outcome, m.is_spectated))
                                    .map(|m| {
                                        let key = m.key.clone();
                                        let is_active = active.as_deref() == Some(m.key.as_str());
                                        let cls = match m.outcome {
                                            MatchOutcome::Win => "switcher-row is-win",
                                            MatchOutcome::Loss => "switcher-row is-loss",
                                            MatchOutcome::Unknown => "switcher-row is-spectate",
                                            _ => "switcher-row",
                                        };
                                        let rounds_txt = m.rounds_count.map_or_else(
                                            || translate(&m.mode_label).to_owned(),
                                            |r| format!("{r}R"),
                                        );
                                        view! {
                                            <li>
                                                <button
                                                    type="button"
                                                    class=cls
                                                    aria-current=is_active.to_string()
                                                    on:click=move |_| on_open_match.run(key.clone())
                                                >
                                                    <span class="switcher-opp">{format!("vs. {}", shown_player_name(&m.opponent_name))}</span>
                                                    <span class="switcher-meta mono">
                                                        {format!("{} · {} · {}", render(&m.played_label), rounds_txt, translate(m.badge()))}
                                                    </span>
                                                </button>
                                            </li>
                                        }
                                    })
                                    .collect_view()
                            })
                        }}
                    </ul>
                </div>
            </aside>

            // Center Canvas: True-Grid Board + Round Timeline
            <section class="center-canvas" aria-label=tr!("Tactical Board Workspace")>
                <div class="board-stage">
                    {if round_count == 0 {
                        view! { <p class="panel-muted">{tr!("This replay contains no deployment rounds.")}</p> }.into_any()
                    } else if tactical_board {
                        view! {
                            <TacticalBoard
                                snapshot=snapshot
                                player_names=player_names
                                round=round_index.read_only()
                                own_player_idx=own_player_idx.into()
                                default_flipped=default_flipped
                                selected_instance=selected_instance.read_only()
                                highlighted_unit=highlighted_unit.read_only()
                                on_select=on_board_select
                                on_inspect_unit=on_inspect_unit
                            />
                        }.into_any()
                    } else {
                        view! {
                            <div class="roster-fallback">
                                <p class="panel-muted">
                                    {tr!("2D board is available for standard 1v1, 2v2, and 4-player FFA matches. Deployed roster for this round:")}
                                </p>
                                {move || {
                                    let r_idx = round_index.get();
                                    let catalog = tb_domain::Catalog::bundled();
                                    snapshot.with_value(|snap| {
                                        let Some(r) = snap.rounds.get(r_idx) else {
                                            return view! { <p class="panel-muted">{tr!("No round data.")}</p> }.into_any();
                                        };
                                        snap.meta.players.iter().map(|p| {
                                            let units = r.players.get(&p.id).map(|s| s.units.clone()).unwrap_or_default();
                                            let name = player_names.display(&p.name);
                                            view! {
                                                <div class="roster-player">
                                                    <h3 class="section-heading">{name}</h3>
                                                    <div class="matchup-chips">
                                                        {units.into_iter().map(|u| {
                                                            let name = catalog.lookup(tb_domain::CatalogKind::Unit, &u.unit_id, None).name;
                                                            view! {
                                                                <UnitChip
                                                                    label=format!("{name} L{}", u.level)
                                                                    id=u.unit_id
                                                                    on_select=on_inspect_unit
                                                                />
                                                            }
                                                        }).collect_view()}
                                                    </div>
                                                </div>
                                            }
                                        }).collect_view().into_any()
                                    })
                                }}
                            </div>
                        }.into_any()
                    }}
                </div>

                {on_export.filter(|_| round_count > 0 && snapshot.with_value(MatchSnapshot::is_one_vs_one)).map(|callbacks| view! {
                    <BoardExport callbacks=callbacks board=export_board reset=round_index />
                })}

                // Compact Round Timeline (with architectural hook for P2 Playback)
                {(round_count > 0).then(|| view! {
                    <nav class="round-timeline" aria-label=tr!("Round Timeline")>
                        <button
                            type="button"
                            class="timeline-nav-btn"
                            disabled={move || round_index.get() == 0}
                            on:click={move |_| select_round(round_index.get_untracked().saturating_sub(1))}
                        ><Icon kind=IconKind::ChevronLeft /> {tr!("Prev")}</button>

                        <div class="timeline-strip" node_ref=timeline_strip role="tablist" aria-label=tr!("Rounds")>
                            {move || rounds.get().into_iter().map(|r| {
                                let idx = r.index;
                                let outcome_cls = match r.outcome {
                                    MatchOutcome::Win => "round-pill is-win",
                                    MatchOutcome::Loss => "round-pill is-loss",
                                    MatchOutcome::Draw => "round-pill is-draw",
                                    MatchOutcome::Unknown => "round-pill",
                                };
                                view! {
                                    <button
                                        type="button"
                                        role="tab"
                                        class=outcome_cls
                                        aria-selected=move || (round_index.get() == idx).to_string()
                                        aria-label=r.aria_label
                                        title=r.is_turning_point.then_some(tr!("Key turning point"))
                                        on:click=move |_| select_round(idx)
                                    >
                                        <span class="pill-round mono">
                                            {format!("R{}", r.round_number)}
                                            {r.is_turning_point.then(|| view! {
                                                <span class="turning-point-star" aria-hidden="true">"★"</span>
                                            })}
                                        </span>
                                        <span class="pill-delta mono">{r.delta_label}</span>
                                    </button>
                                }
                            }).collect_view()}
                        </div>

                        <button
                            type="button"
                            class="timeline-nav-btn"
                            disabled={move || round_index.get() + 1 >= round_count}
                            on:click={move |_| select_round(round_index.get_untracked() + 1)}
                        >{tr!("Next")} <Icon kind=IconKind::ChevronRight /></button>
                    </nav>
                })}
            </section>

            // Right drawer starts open.
            <aside class="right-drawer" aria-label=tr!("Match Details")>
                <button
                    type="button"
                    class="drawer-edge-tab drawer-edge-tab--right"
                    aria-expanded=move || right_drawer_open.get().to_string()
                    title=tr!("Toggle Match Details Drawer")
                    on:click=move |_| right_drawer_open.update(|v| *v = !*v)
                >
                    {move || {
                        let kind = if right_drawer_open.get() { IconKind::ChevronRight } else { IconKind::ChevronLeft };
                        view! { <Icon kind=kind /> }
                    }}
                </button>
                <div class="right-drawer-inner" hidden=move || !right_drawer_open.get()>
                    <div class="drawer-mode-tabs" role="tablist" aria-label=tr!("Inspector Mode")>
                        {[
                            (RightDrawerMode::Activity, tr!("Activity")),
                            (RightDrawerMode::Counters, tr!("Counters")),
                            (RightDrawerMode::Units, tr!("Units")),
                        ].into_iter().map(|(mode, label)| view! {
                            <button
                                type="button"
                                role="tab"
                                class="mode-tab"
                                aria-selected=move || (right_drawer_mode.get() == mode).to_string()
                                on:click=move |_| right_drawer_mode.set(mode)
                            >{label}</button>
                        }).collect_view()}
                    </div>
                    <div class="drawer-scroll">
                        {move || match right_drawer_mode.get() {
                            RightDrawerMode::Activity => view! {
                                <ActivityPanel
                                    snapshot=snapshot
                                    player_names=player_names
                                    highlighted_unit=tactical_board.then_some(highlighted_unit)
                                    round_index=round_index.read_only()
                                    own_player_idx=own_player_idx.into()
                                />
                            }.into_any(),
                            RightDrawerMode::Counters => view! {
                                {on_coach.filter(|_| snapshot.with_value(|s| s.meta.mode == MatchMode::OneVsOne)).map(|callbacks| view! {
                                    <ReplayCoach callbacks=callbacks snapshot=snapshot round=round_index.read_only() player=own_player_idx on_export=on_export />
                                })}
                                <TacticsPanel
                                    snapshot=snapshot
                                    player_names=player_names
                                    round_index=round_index.read_only()
                                    own_player_idx=own_player_idx.into()
                                    loadout=loadout.into()
                                    on_inspect_unit=on_inspect_unit
                                />
                            }.into_any(),
                            RightDrawerMode::Units => view! {
                                <UnitsPanel
                                    selected_unit_id=inspected_unit_id
                                    active_tech_ids=active_tech_ids.read_only().into()
                                    loadout=loadout
                                />
                            }.into_any(),
                        }}
                    </div>
                </div>
            </aside>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::has_tactical_board;
    use tb_domain::{MatchMode, MatchSnapshot, PatchData, PlayerMeta};

    fn make_player(id: &str) -> PlayerMeta {
        PlayerMeta {
            id: id.to_owned(),
            name: format!("Player {id}"),
            team: None,
            mmr: None,
            mmr_delta: None,
            is_ranked: None,
        }
    }

    fn make_snapshot(mode: MatchMode, player_count: usize, map_id: Option<&str>) -> MatchSnapshot {
        let bytes = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");
        let mut snapshot =
            tb_grbr::parse_replay(bytes, "ranked-2379.grbr", Some(PatchData::bundled())).unwrap();
        snapshot.meta.mode = mode;
        snapshot.meta.map_id = map_id.map(str::to_owned);
        snapshot.meta.players = (0..player_count)
            .map(|idx| make_player(&format!("p{idx}")))
            .collect();
        snapshot.rounds.clear();
        snapshot
    }

    #[test]
    fn tactical_board_gate_accepts_standard_1v1_and_four_player_2v2_or_ffa() {
        assert!(has_tactical_board(&make_snapshot(
            MatchMode::OneVsOne,
            2,
            Some("1001"),
        )));
        assert!(has_tactical_board(&make_snapshot(
            MatchMode::TwoVsTwo,
            4,
            Some("2001"),
        )));
        assert!(has_tactical_board(&make_snapshot(
            MatchMode::Ffa,
            4,
            Some("3001"),
        )));
    }

    #[test]
    fn tactical_board_gate_rejects_unconfirmed_or_incomplete_multiplayer() {
        assert!(!has_tactical_board(&make_snapshot(
            MatchMode::TwoVsTwo,
            3,
            None,
        )));
        assert!(!has_tactical_board(&make_snapshot(MatchMode::Ffa, 3, None)));
        assert!(!has_tactical_board(&make_snapshot(
            MatchMode::Unknown,
            4,
            None,
        )));
    }
}
