//! Shared Leptos UI components for Tactibellum (Web + Desktop).

mod activity;
pub mod analytics;
pub mod board;
pub mod coach;
pub mod counter;
pub mod dashboard;
pub mod icons;
pub mod live;
pub mod player_names;
pub mod simulator;
pub mod tactics;
pub mod units;
pub mod viewmodel;

use leptos::ev::KeyboardEvent;
use leptos::prelude::*;
use tb_analysis::SurrogateModel;
use tb_board::has_standard_board;
use tb_domain::MatchSnapshot;

use crate::activity::ActivityPanel;
use crate::board::{TacticalBoard, UnitSelection};
use crate::icons::{Icon, IconKind};
use crate::player_names::PlayerNames;
use crate::tactics::TacticsPanel;
use crate::units::UnitsPanel;
use crate::viewmodel::{
    HangarLoadout, MatchOutcome, MatchSummaryVM, build_round_vms, resolve_own_player_index,
};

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
pub fn ReplayWorkspace(
    snapshot: MatchSnapshot,
    outcome_model: Signal<SurrogateModel>,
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

    // Board unit selection (player_id, instance_id) + active tech IDs for Unit Inspector.
    let selected_instance = RwSignal::new(None::<(String, String)>);
    let highlighted_unit = RwSignal::new(None);
    let active_tech_ids = RwSignal::new(Vec::<String>::new());

    let own_player_idx = Memo::new(move |_| {
        let pref = preferred_player.get();
        snapshot.with_value(|s| resolve_own_player_index(s, &pref))
    });

    let curve = Memo::new(move |_| {
        let own = own_player_idx.get();
        outcome_model.with(|model| snapshot.with_value(|snap| model.predict_match_curve(snap, own)))
    });

    let rounds = Memo::new(move |_| {
        let own_idx = own_player_idx.get();
        curve.with(|points| snapshot.with_value(|s| build_round_vms(s, own_idx, points)))
    });

    let standard_board = snapshot.with_value(has_standard_board);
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
            <aside class="left-drawer" aria-label="Quick Replay Switcher">
                <button
                    type="button"
                    class="drawer-edge-tab drawer-edge-tab--left"
                    aria-expanded=move || left_open.get().to_string()
                    title="Toggle Quick Replay Switcher"
                    on:click=move |_| left_open.update(|v| *v = !*v)
                >
                    {move || {
                        let kind = if left_open.get() { IconKind::ChevronLeft } else { IconKind::ChevronRight };
                        view! { <Icon kind=kind /> }
                    }}
                </button>
                <div class="left-drawer-inner" hidden=move || !left_open.get()>
                    <div class="drawer-header">
                        <h2 class="section-heading">"Matches"</h2>
                        <input
                            type="search"
                            class="switcher-search"
                            placeholder="Filter opponent…"
                            aria-label="Filter matches by opponent"
                            prop:value=move || switcher_query.get()
                            on:input=move |ev| switcher_query.set(event_target_value(&ev))
                        />
                    </div>
                    <ul class="switcher-list">
                        {move || {
                            let q = switcher_query.with(|s| s.trim().to_lowercase());
                            let active = active_match_key.get();
                            matches.with(|list| {
                                list.iter()
                                    .filter(|m| q.is_empty() || m.opponent_name.to_lowercase().contains(&q))
                                    .map(|m| {
                                        let key = m.key.clone();
                                        let is_active = active.as_deref() == Some(m.key.as_str());
                                        let cls = match m.outcome {
                                            MatchOutcome::Win => "switcher-row is-win",
                                            MatchOutcome::Loss => "switcher-row is-loss",
                                            _ => "switcher-row",
                                        };
                                        let rounds_txt = m.rounds_count.map_or_else(
                                            || m.mode_label.clone(),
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
                                                    <span class="switcher-opp">{format!("vs. {}", m.opponent_name)}</span>
                                                    <span class="switcher-meta mono">
                                                        {format!("{} · {}", m.played_label, rounds_txt)}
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
            <section class="center-canvas" aria-label="Tactical Board Workspace">
                <div class="board-stage">
                    {if round_count == 0 {
                        view! { <p class="panel-muted">"This replay contains no deployment rounds."</p> }.into_any()
                    } else if standard_board {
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
                                    "2D board is available for standard 1v1 matches. Deployed roster for this round:"
                                </p>
                                {move || {
                                    let r_idx = round_index.get();
                                    let catalog = tb_domain::Catalog::bundled();
                                    snapshot.with_value(|snap| {
                                        let Some(r) = snap.rounds.get(r_idx) else {
                                            return view! { <p class="panel-muted">"No round data."</p> }.into_any();
                                        };
                                        snap.meta.players.iter().map(|p| {
                                            let units = r.players.get(&p.id).map(|s| s.units.clone()).unwrap_or_default();
                                            let name = player_names.display(&p.name);
                                            view! {
                                                <div class="roster-player">
                                                    <h3 class="section-heading">{name}</h3>
                                                    <div class="matchup-chips">
                                                        {units.into_iter().map(|u| {
                                                            let uid = u.unit_id.clone();
                                                            let uname = catalog.lookup(tb_domain::CatalogKind::Unit, &uid, None).name;
                                                            let jump = uid.clone();
                                                            view! {
                                                                <button
                                                                    type="button"
                                                                    class="matchup-chip"
                                                                    on:click=move |_| on_inspect_unit.run(jump.clone())
                                                                >
                                                                    <span class="unit-portrait">
                                                                        <img src=format!("art/units/{uid}.webp") alt="" />
                                                                    </span>
                                                                    <span>{format!("{uname} L{}", u.level)}</span>
                                                                </button>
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

                <WinProbabilityCurve
                    snapshot=snapshot
                    curve=curve
                    round_index=round_index.read_only()
                />

                // Compact Round Timeline (with architectural hook for P2 Playback)
                {(round_count > 0).then(|| view! {
                    <nav class="round-timeline" aria-label="Round Timeline">
                        <button
                            type="button"
                            class="timeline-nav-btn"
                            disabled={move || round_index.get() == 0}
                            on:click={move |_| select_round(round_index.get_untracked().saturating_sub(1))}
                        ><Icon kind=IconKind::ChevronLeft /> "Prev"</button>

                        <div class="timeline-strip" node_ref=timeline_strip role="tablist" aria-label="Rounds">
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
                                        title=r.is_turning_point.then_some("Key turning point")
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
                        >"Next" <Icon kind=IconKind::ChevronRight /></button>
                    </nav>
                })}
            </section>

            // Right drawer starts open.
            <aside class="right-drawer" aria-label="Match Details">
                <button
                    type="button"
                    class="drawer-edge-tab drawer-edge-tab--right"
                    aria-expanded=move || right_drawer_open.get().to_string()
                    title="Toggle Match Details Drawer"
                    on:click=move |_| right_drawer_open.update(|v| *v = !*v)
                >
                    {move || {
                        let kind = if right_drawer_open.get() { IconKind::ChevronRight } else { IconKind::ChevronLeft };
                        view! { <Icon kind=kind /> }
                    }}
                </button>
                <div class="right-drawer-inner" hidden=move || !right_drawer_open.get()>
                    <div class="drawer-mode-tabs" role="tablist" aria-label="Inspector Mode">
                        {[
                            (RightDrawerMode::Activity, "Activity"),
                            (RightDrawerMode::Counters, "Counters"),
                            (RightDrawerMode::Units, "Units"),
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
                                    highlighted_unit=standard_board.then_some(highlighted_unit)
                                    round_index=round_index.read_only()
                                    own_player_idx=own_player_idx.into()
                                />
                            }.into_any(),
                            RightDrawerMode::Counters => view! {
                                <TacticsPanel
                                    snapshot=snapshot
                                    player_names=player_names
                                    outcome_model=outcome_model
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

#[component]
fn WinProbabilityCurve(
    snapshot: StoredValue<MatchSnapshot>,
    curve: Memo<Vec<(u32, f64)>>,
    round_index: ReadSignal<usize>,
) -> impl IntoView {
    move || {
        let current =
            snapshot.with_value(|snap| snap.rounds.get(round_index.get()).map(|r| r.round_number));
        curve.with(|points| {
            let (first, _) = points.first()?;
            let (last, _) = points.last()?;
            let coordinates = |round: u32, probability: f64| {
                let x = if first == last {
                    60.0
                } else {
                    4.0 + 112.0 * f64::from(round - first) / f64::from(last - first)
                };
                (x, 4.0 + 24.0 * (1.0 - probability))
            };
            let path = points.iter().map(|&(round, p)| {
                let (x, y) = coordinates(round, p);
                format!("{x:.2},{y:.2}")
            }).collect::<Vec<_>>().join(" ");
            let selected = points.iter().find(|&&(round, _)| Some(round) == current);
            let label = selected.map_or_else(
                || "Estimate unavailable".to_owned(),
                |&(_, p)| format!("{:.0}% Win", p * 100.0),
            );
            Some(view! {
                <div class="win-probability-curve">
                    <span>"Round win probability"</span>
                    <svg viewBox="0 0 120 32" width="120" height="32" role="img"
                        aria-label=format!("Round win probability from R{first} to R{last}")>
                        <line x1="4" x2="116" y1="16" y2="16" stroke="currentColor" opacity="0.35" />
                        <polyline points=path fill="none" stroke="currentColor" stroke-width="2" />
                        {selected.map(|&(round, p)| {
                            let (x, y) = coordinates(round, p);
                            view! { <circle cx=x cy=y r="3" fill="currentColor" /> }
                        })}
                    </svg>
                    <span class="mono" aria-live="polite">{label}</span>
                </div>
            })
        })
    }
}
