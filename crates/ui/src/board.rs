//! Interactive 2D True-Grid Tactical Board for one round of a match.
//!
//! Renders a subtle 20m Mechabellum tile grid, clear centerline, labeled flanks
//! (Locked in R1 / Open from R2), own player at South (with Flip Board toggle),
//! proportional catalog unit footprints without overlap, mini tech badges,
//! and North/South Commander HP bars.

mod multiplayer;

use std::collections::BTreeMap;

use leptos::ev::{KeyboardEvent, MouseEvent};
#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_board::{
    BOUNDS, FLANK_OPENS_IN_ROUND, NORTH_FLANKS, NORTH_MAIN, Rect, SOUTH_FLANKS, SOUTH_MAIN, Side,
    TOWER_FOOTPRINT, TOWERS, TowerKind, board_side,
};
use tb_domain::{ActionKind, Catalog, CatalogKind, MatchSnapshot};
use wasm_bindgen::JsCast;

use crate::components::{Icon, IconKind};
use crate::player_names::PlayerNames;
use crate::viewmodel::{
    BoardMarkerKind, BoardMarkerShape, BoardMarkerVM, BoardUnitVM, UnitKindKey,
    build_board_markers, build_board_units, default_flip_for_own_south,
};

pub(crate) type UnitSelection = (String, String, String, Vec<String>);

const TOP: f64 = BOUNDS.y + BOUNDS.height;
const FALLBACK_MAX_COMMANDER_HP: f64 = 5500.0;

/// Maps replay metres to SVG coordinates, optionally rotated 180° when flipped.
pub(crate) fn project_point(x: f64, y: f64, flipped: bool) -> (f64, f64) {
    let (rx, ry) = if flipped { (-x, -y) } else { (x, y) };
    let cx = rx.clamp(BOUNDS.x, BOUNDS.x + BOUNDS.width);
    let cy = ry.clamp(BOUNDS.y, TOP);
    (cx - BOUNDS.x, TOP - cy)
}

/// Maps a board rectangle to SVG `(x, y, width, height)`.
pub(crate) fn project_rect(r: Rect, flipped: bool) -> (f64, f64, f64, f64) {
    if flipped {
        let nx = -(r.x + r.width);
        let ny = -(r.y + r.height);
        (nx - BOUNDS.x, TOP - (ny + r.height), r.width, r.height)
    } else {
        (r.x - BOUNDS.x, TOP - (r.y + r.height), r.width, r.height)
    }
}

pub(crate) fn abbreviation(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase()
}

fn unit_token(
    vm: BoardUnitVM,
    flipped: bool,
    selected_instance: ReadSignal<Option<(String, String)>>,
    highlighted_unit: ReadSignal<Option<UnitKindKey>>,
    on_select: Callback<(UnitSelection, bool)>,
    live: bool,
) -> impl IntoView {
    let (cx, cy) = project_point(vm.x, vm.y, flipped);
    let left = cx - vm.width_m / 2.0;
    let top = cy - vm.height_m / 2.0;
    let w = vm.width_m;
    let h = vm.height_m;
    let side_cls = if vm.is_own {
        "board-unit is-own"
    } else {
        "board-unit is-enemy"
    };
    let inst_key = (vm.player_id.clone(), vm.instance_id.clone());
    let is_selected = {
        let key = inst_key.clone();
        Memo::new(move |_| selected_instance.with(|s| s.as_ref() == Some(&key)))
    };

    let unit_key = (vm.player_id.clone(), vm.unit_id.clone());
    let is_highlighted = move || highlighted_unit.with(|key| key.as_ref() == Some(&unit_key));

    let sel_payload: UnitSelection = (
        vm.player_id.clone(),
        vm.instance_id.clone(),
        vm.unit_id.clone(),
        vm.techs.iter().map(|t| t.tech_id.clone()).collect(),
    );
    let click_payload = sel_payload.clone();
    let key_payload = sel_payload;

    let on_key = move |ev: KeyboardEvent| {
        if matches!(ev.key().as_str(), "Enter" | " ") {
            ev.prevent_default();
            on_select.run((key_payload.clone(), true));
        }
    };

    let icon_size = (w.min(h) * 0.94).min(46.0);
    let icon_x = cx - icon_size / 2.0;
    let icon_y = cy - icon_size / 2.0;

    let face = if vm.has_art {
        view! {
            <svg
                x=icon_x
                y=icon_y
                width=icon_size
                height=icon_size
                viewBox="0 0 100 100"
                overflow="hidden"
            >
                <image
                    href=format!("art/units/{}.webp", vm.unit_id)
                    x="-12"
                    y="-12"
                    width="124"
                    height="124"
                    preserveAspectRatio="xMidYMid slice"
                />
            </svg>
        }
        .into_any()
    } else {
        view! { <text class="board-unit-abbr" x=cx y=cy + 4.0>{abbreviation(&vm.name)}</text> }
            .into_any()
    };

    // Mini tech pills along the bottom edge of the footprint (up to 4).
    let tech_pills = vm
        .techs
        .iter()
        .take(4)
        .enumerate()
        .map(|(i, tech)| {
            let pill_w = 13.0;
            let pill_h = 8.0;
            let gap = 1.5;
            let total_w = (vm.techs.len().min(4) as f64) * pill_w
                + ((vm.techs.len().min(4).saturating_sub(1)) as f64) * gap;
            let start_x = cx - total_w / 2.0;
            let px = start_x + (i as f64) * (pill_w + gap);
            let py = top + h - pill_h + 2.0;
            view! {
                <g class="board-tech-pill">
                    {leptos::svg::title().child(tech.name.clone())}
                    <rect x=px y=py width=pill_w height=pill_h rx="1.5" />
                    <text x=px + pill_w / 2.0 y=py + 6.0>{tech.short_code.clone()}</text>
                </g>
            }
        })
        .collect_view();

    let label = if live {
        vm.tooltip.clone()
    } else {
        format!("{}: {}, level {}", vm.player_name, vm.name, vm.level)
    };

    view! {
        <g
            class=move || {
                let mut classes = side_cls.to_owned();
                if vm.is_changed_this_round {
                    classes.push_str(if live { " is-manually-placed" } else { " is-changed" });
                }
                if vm.is_estimated {
                    classes.push_str(" is-estimated");
                }
                if is_selected.get() {
                    classes.push_str(" is-selected");
                }
                if is_highlighted() {
                    classes.push_str(" is-activity-highlighted");
                }
                classes
            }
            role="button"
            tabindex=(!live).then_some("0")
            aria-label=label
            aria-pressed=move || is_selected.get().to_string()
            on:click=move |ev| {
                if live {
                    ev.stop_propagation();
                }
                on_select.run((click_payload.clone(), false));
            }
            on:keydown=on_key
        >
            {leptos::svg::title().child(vm.tooltip)}
            <rect class="board-unit-back" x=left y=top width=w height=h rx="2" />
            {face}
            <rect class="board-unit-highlight" x=left y=top width=w height=h rx="2" />
            <g class="board-lvl-badge">
                <rect x=left + w - 13.0 y=top - 2.0 width="15" height="9" rx="1.5" />
                <text x=left + w - 5.5 y=top + 5.0>{format!("L{}", vm.level)}</text>
            </g>
            {tech_pills}
        </g>
    }
}

fn marker_token(
    marker: BoardMarkerVM,
    flipped: bool,
    selected_marker: Signal<Option<String>>,
    on_select_marker: Option<Callback<String>>,
) -> impl IntoView {
    let class = format!(
        "board-marker board-marker-{} {}",
        marker.variant,
        if marker.is_own { "is-own" } else { "is-enemy" }
    );
    let marker_key = marker.key.clone();
    let selected_key = marker_key.clone();
    let is_selected = Memo::new(move |_| {
        selected_marker.with(|selected| selected.as_deref() == Some(selected_key.as_str()))
    });
    let click_key = marker_key.clone();
    let key_key = marker_key.clone();
    let points: Vec<(f64, f64)> = marker
        .points
        .iter()
        .map(|&(x, y)| project_point(x, y, flipped))
        .collect();
    let (cx, cy) = points.first().copied().unwrap_or((0.0, 0.0));
    let project_radius = |radius: f64| radius;
    let area = match marker.shape {
        BoardMarkerShape::Circle { radius } => {
            let token = view! {
                <g class="board-marker-token">
                    <circle cx=cx cy=cy r="10" />
                    <text x=cx y=cy + 2.0>{marker.short.clone()}</text>
                </g>
            };
            match radius {
                Some(radius) => view! {
                    <circle class="board-marker-area" cx=cx cy=cy r=project_radius(radius) />
                    {token}
                }
                .into_any(),
                None => token.into_any(),
            }
        }
        BoardMarkerShape::Rect { width, height } => {
            let left = cx - width / 2.0;
            let top = cy - height / 2.0;
            view! {
                <rect class="board-marker-solid" x=left y=top width=width height=height rx="1.5" />
                <text x=cx y=cy + 2.0>{marker.short.clone()}</text>
            }
            .into_any()
        }
        BoardMarkerShape::Line { width } => {
            let points_attr = points
                .iter()
                .map(|(x, y)| format!("{x:.1},{y:.1}"))
                .collect::<Vec<_>>()
                .join(" ");
            let (mid_x, mid_y) = if let (Some(first), Some(last)) = (points.first(), points.last())
            {
                ((first.0 + last.0) / 2.0, (first.1 + last.1) / 2.0)
            } else {
                (cx, cy)
            };
            view! {
                <polyline
                    class="board-marker-line"
                    points=points_attr
                    fill="none"
                    stroke-width=width
                />
                <g class="board-marker-token">
                    <circle cx=mid_x cy=mid_y r="10" />
                    <text x=mid_x y=mid_y + 2.0>{marker.short.clone()}</text>
                </g>
            }
            .into_any()
        }
    };
    let tooltip = marker.tooltip.clone();
    let on_key = move |ev: KeyboardEvent| {
        if matches!(ev.key().as_str(), "Enter" | " ") {
            ev.prevent_default();
            if let Some(callback) = on_select_marker {
                callback.run(key_key.clone());
            }
        }
    };
    view! {
        <g
            class=move || {
                let mut classes = class.clone();
                if is_selected.get() {
                    classes.push_str(" is-selected");
                }
                classes
            }
            role="button"
            tabindex="0"
            aria-label=tooltip.clone()
            aria-pressed=move || is_selected.get().to_string()
            data-kind=match marker.kind {
                BoardMarkerKind::Device => "device",
                BoardMarkerKind::Construction => "construction",
                BoardMarkerKind::Zone => "zone",
                BoardMarkerKind::Spell => "spell",
            }
            on:click=move |ev: MouseEvent| {
                if let Some(callback) = on_select_marker {
                    ev.stop_propagation();
                    callback.run(click_key.clone());
                }
            }
            on:keydown=on_key
        >
            {leptos::svg::title().child(tooltip.clone())}
            {area}
        </g>
    }
}

fn roster_rows(
    units: &[BoardUnitVM],
    player_id: &str,
    on_inspect_unit: Callback<String>,
) -> impl IntoView + use<> {
    let mut groups = BTreeMap::new();
    for unit in units
        .iter()
        .filter(|unit| unit.position_known && unit.player_id == player_id)
    {
        let (count, level, _) = groups
            .entry((unit.name.as_str(), unit.unit_id.as_str()))
            .or_insert((0, 0, unit.has_art));
        *count += 1;
        *level = (*level).max(unit.level);
    }

    let empty = groups.is_empty();
    let rows = groups
        .into_iter()
        .map(|((name, id), (count, level, has_art))| {
            let id = id.to_owned();
            let portrait = has_art.then(|| format!("art/units/{id}.webp"));
            view! {
                <li>
                    <button
                        type="button"
                        class="board-roster-unit"
                        on:click=move |_| on_inspect_unit.run(id.clone())
                    >
                        <span class="mono">{format!("{count}×")}</span>
                        <span class="unit-portrait unit-thumb" aria-hidden="true">
                            {portrait.map(|src| view! { <img src=src alt="" /> })}
                        </span>
                        <span class="board-roster-name" title=name.to_owned()>{name.to_owned()}</span>
                        <span class="mono">{format!("L{level}")}</span>
                    </button>
                </li>
            }
        })
        .collect_view();

    view! {
        {empty.then(|| view! { <p class="board-roster-empty">"No on-board units"</p> })}
        <ul class="board-roster-list" aria-label="On-board units">{rows}</ul>
    }
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn TacticalBoard(
    snapshot: StoredValue<MatchSnapshot>,
    player_names: PlayerNames,
    round: ReadSignal<usize>,
    own_player_idx: Signal<usize>,
    default_flipped: Signal<bool>,
    selected_instance: ReadSignal<Option<(String, String)>>,
    highlighted_unit: ReadSignal<Option<UnitKindKey>>,
    on_select: Callback<(UnitSelection, bool)>,
    on_inspect_unit: Callback<String>,
) -> impl IntoView {
    let manual_flip = RwSignal::new(false);
    let flipped = Memo::new(move |_| {
        let base = snapshot.with_value(|s| default_flip_for_own_south(s, own_player_idx.get()));
        base ^ default_flipped.get() ^ manual_flip.get()
    });

    let players = Memo::new(move |_| {
        let own_idx = own_player_idx.get();
        let is_flipped = flipped.get();
        snapshot.with_value(|snap| {
            let p_list = &snap.meta.players;
            let first_side = p_list
                .first()
                .map_or(Side::South, |p| board_side(snap, &p.id));
            p_list
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    let raw_side = if idx == 0 {
                        first_side
                    } else {
                        first_side.opposite()
                    };
                    let visual_side = if is_flipped {
                        raw_side.opposite()
                    } else {
                        raw_side
                    };
                    (p.clone(), visual_side, idx == own_idx)
                })
                .collect::<Vec<_>>()
        })
    });

    let units = Memo::new(move |_| {
        let r_idx = round.get();
        let own_idx = own_player_idx.get();
        snapshot.with_value(|snap| {
            build_board_units(snap, r_idx, own_idx, |name| player_names.display(name))
        })
    });

    let markers = Memo::new(move |_| {
        let r_idx = round.get();
        let own_idx = own_player_idx.get();
        snapshot.with_value(|snap| {
            build_board_markers(snap, r_idx, own_idx, |name| player_names.display(name))
        })
    });

    let selected_marker = RwSignal::new(None::<String>);
    let selected_marker_vm = Memo::new(move |_| {
        let key = selected_marker.get()?;
        markers.with(|markers| markers.iter().find(|marker| marker.key == key).cloned())
    });
    let on_select_marker = Callback::new(move |key: String| {
        selected_marker.update(|selected| {
            if selected.as_deref() == Some(key.as_str()) {
                *selected = None;
            } else {
                *selected = Some(key);
            }
        });
    });

    let show_changed = RwSignal::new(false);
    let changed_count = Memo::new(move |_| {
        units.with(|units| {
            units
                .iter()
                .filter(|u| u.position_known && u.is_changed_this_round)
                .count()
        })
    });
    let changes_active = move || show_changed.get() && changed_count.get() > 0;

    let render_player = move |target_side: Side| {
        move || {
            let (player, _, is_own) = players
                .get()
                .into_iter()
                .find(|(_, side, _)| *side == target_side)?;
            let id = player.id;
            let name = player_names.display(&player.name);
            let (hp, tags) = snapshot.with_value(|snap| {
                let Some(state) = snap
                    .rounds
                    .get(round.get())
                    .and_then(|r| r.players.get(&id))
                else {
                    return (None, Vec::new());
                };

                let specialist = state.specialist_id.as_deref().map(|id| {
                    let name = Catalog::bundled()
                        .lookup(CatalogKind::Specialist, id, None)
                        .name;
                    ("Specialist", name)
                });
                let picks = state
                    .actions
                    .iter()
                    .filter(|action| action.kind == ActionKind::Reinforcement && !action.undone)
                    .filter_map(|action| action.reference.as_ref())
                    .filter(|reference| reference.id != "0")
                    .map(|reference| ("Pick", reference.name.clone()));
                let spells = state
                    .active_spells
                    .iter()
                    .map(|spell| ("Spell", spell.name.clone()));
                (
                    state.reactor_hp,
                    specialist.into_iter().chain(picks).chain(spells).collect(),
                )
            });
            let max_hp = snapshot.with_value(|snap| {
                snap.rounds
                    .iter()
                    .flat_map(|r| r.players.values())
                    .filter_map(|s| s.reactor_hp)
                    .max()
                    .filter(|&v| v > 0)
                    .map_or(FALLBACK_MAX_COMMANDER_HP, |v| v as f64)
            });
            let hp_pct = hp
                .map(|v| ((v.max(0) as f64 / max_hp) * 100.0).clamp(0.0, 100.0))
                .unwrap_or(0.0);
            let cls = if is_own {
                "board-player-bar is-own"
            } else {
                "board-player-bar is-enemy"
            };
            let role_tag = if is_own { "YOU" } else { "OPPONENT" };
            let roster = units.with(|units| roster_rows(units, &id, on_inspect_unit));
            let player_name = name.clone();
            Some(view! {
                <div class=cls>
                    <div class="player-bar-identity">
                        <span class="player-role-tag">{role_tag}</span>
                        <strong class="player-bar-name" title=name>{player_name}</strong>
                        {player.mmr.map(|mmr| view! { <span class="mono player-mmr">{format!("{mmr} MMR")}</span> })}
                    </div>
                    <div class="player-bar-hp" aria-label="Commander HP">
                        <div class="hp-track" aria-hidden="true">
                            <div class="hp-fill" style=format!("width: {hp_pct:.1}%")></div>
                        </div>
                        <span class="hp-value mono">
                            {hp.map_or_else(|| "n/a".to_owned(), |v| format!("{v} HP"))}
                        </span>
                    </div>
                    <div class="player-bar-towers mono" title="Energy Tower & Research Center">
                        <span class="tower-chip">"E"</span>
                        <span class="tower-chip">"R"</span>
                    </div>
                    <div class="board-roster">
                        <div class="board-roster-tags">
                            {tags.into_iter().map(|(kind, name)| view! {
                                <span class="board-roster-tag">{format!("{kind} · {name}")}</span>
                            }).collect_view()}
                        </div>
                        {roster}
                    </div>
                </div>
            })
        }
    };

    let flanks_closed = Memo::new(move |_| {
        snapshot.with_value(|snap| {
            snap.rounds
                .get(round.get())
                .is_some_and(|r| r.round_number < FLANK_OPENS_IN_ROUND)
        })
    });

    if snapshot.with_value(multiplayer::is_multiplayer_replay) {
        return view! {
            <multiplayer::MultiplayerReplayBoard
                snapshot=snapshot
                player_names=player_names
                round=round
                own_player_idx=own_player_idx
                flipped=flipped
                manual_flip=manual_flip
                units=units
                markers=markers
                show_changed=show_changed
                changed_count=changed_count
                flanks_closed=flanks_closed
                selected_instance=selected_instance
                highlighted_unit=highlighted_unit
                on_select=on_select
                on_inspect_unit=on_inspect_unit
            />
        }
        .into_any();
    }

    view! {
        <div class="tactical-board-layout">
            <div class="board-top-row">
                <div class="board-controls">
                    <button
                        type="button"
                        class="board-control-btn"
                        disabled=move || changed_count.get() == 0
                        aria-pressed=move || changes_active().to_string()
                        on:click=move |_| show_changed.update(|value| *value = !*value)
                    >{move || format!("New this round ({})", changed_count.get())}</button>
                    <button
                        type="button"
                        class="board-control-btn"
                        title="Flip Board Orientation"
                        aria-label="Flip Board Orientation"
                        on:click=move |_| manual_flip.update(|f| *f = !*f)
                    ><Icon kind=IconKind::Flip /> "Flip"</button>
                </div>
                {render_player(Side::North)}
            </div>

            <div class="board-svg-wrap">
                <BoardSurface units=units.into() flipped=flipped.into()
                    flanks_closed=flanks_closed.into() selected_instance=selected_instance
                    highlighted_unit=highlighted_unit on_select=on_select
                    changes_active=Signal::derive(changes_active)
                    markers=markers.into()
                    selected_marker=selected_marker.read_only().into()
                    on_select_marker=on_select_marker />
                {move || selected_marker_vm.get().map(|marker| view! {
                    <aside class="board-marker-card" role="dialog" aria-label=marker.name.clone()>
                        <header class="board-marker-card-head">
                            <div>
                                <span class="board-marker-card-kind">
                                    {match marker.kind {
                                        BoardMarkerKind::Device => "Device",
                                        BoardMarkerKind::Construction => "Building",
                                        BoardMarkerKind::Zone => "Active area",
                                        BoardMarkerKind::Spell => "Spell target",
                                    }}
                                </span>
                                <strong>{marker.name.clone()}</strong>
                            </div>
                            <button
                                type="button"
                                class="board-marker-card-close"
                                aria-label="Close marker details"
                                on:click=move |_| selected_marker.set(None)
                            >"×"</button>
                        </header>
                        <ul class="board-marker-card-lines">
                            {marker.details.into_iter().map(|line| view! { <li>{line}</li> }).collect_view()}
                        </ul>
                    </aside>
                })}
            </div>

            <div class="board-bottom-row">{render_player(Side::South)}</div>
        </div>
    }
    .into_any()
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn BoardSurface(
    units: Signal<Vec<BoardUnitVM>>,
    flipped: Signal<bool>,
    flanks_closed: Signal<bool>,
    selected_instance: ReadSignal<Option<(String, String)>>,
    highlighted_unit: ReadSignal<Option<UnitKindKey>>,
    on_select: Callback<(UnitSelection, bool)>,
    #[prop(optional)] changes_active: Signal<bool>,
    #[prop(optional, into)] overlays: Option<Callback<bool, AnyView>>,
    #[prop(optional, into)] on_place: Option<Callback<(f64, f64)>>,
    #[prop(optional)] markers: Option<Signal<Vec<BoardMarkerVM>>>,
    #[prop(optional)] selected_marker: Signal<Option<String>>,
    #[prop(optional, into)] on_select_marker: Option<Callback<String>>,
) -> impl IntoView {
    let live = on_place.is_some();
    let (_, centre) = project_point(0.0, 0.0, false);
    let handle_place = move |ev: MouseEvent| {
        let Some(place) = on_place else { return };
        let Some(svg) = ev
            .current_target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        let bounds = svg.get_bounding_client_rect();
        let scale = (bounds.width() / BOUNDS.width).min(bounds.height() / BOUNDS.height);
        if scale > 0.0 {
            let x = f64::from(ev.client_x()) - bounds.left() - bounds.width() / 2.0;
            let y = bounds.top() + bounds.height() / 2.0 - f64::from(ev.client_y());
            let sign = if flipped.get_untracked() { -1.0 } else { 1.0 };
            place.run((sign * x / scale, sign * y / scale));
        }
    };
    view! {
        <svg
            class="tactical-board-svg"
            class:show-round-changes=move || changes_active.get()
            aria-label=if live { "Live tactical board" } else { "Mechabellum Tactical Board" }
            on:click=handle_place
            viewBox=format!("0 0 {} {}", BOUNDS.width, BOUNDS.height)
            role="group"
        >
            <defs>
                <pattern id="tb-tile-grid" width="20" height="20" patternUnits="userSpaceOnUse">
                    <path d="M 20 0 L 0 0 0 20" fill="none" stroke="var(--border-subtle)" stroke-opacity="0.35" stroke-width="0.7" />
                </pattern>
            </defs>

            <rect class="board-field" x="0" y="0" width=BOUNDS.width height=BOUNDS.height />
            <rect x="0" y="0" width=BOUNDS.width height=BOUNDS.height fill="url(#tb-tile-grid)" />

            {move || {
                let fl = flipped.get();
                let (sx, sy, sw, sh) = project_rect(SOUTH_MAIN, fl);
                let (nx, ny, nw, nh) = project_rect(NORTH_MAIN, fl);
                let closed = flanks_closed.get();
                let flank_cls = if closed {
                    "board-zone board-zone--flank is-closed"
                } else {
                    "board-zone board-zone--flank"
                };
                let flank_rects = SOUTH_FLANKS
                    .into_iter()
                    .chain(NORTH_FLANKS)
                    .map(|r| {
                        let (fx, fy, fw, fh) = project_rect(r, fl);
                        view! { <rect class=flank_cls x=fx y=fy width=fw height=fh /> }
                    })
                    .collect_view();
                let tower_nodes = TOWERS
                    .iter()
                    .map(|tower| {
                        let (cx, cy) = project_point(tower.at.x, tower.at.y, fl);
                        let half = TOWER_FOOTPRINT / 2.0;
                        let mark = match tower.kind {
                            TowerKind::EnergyTower => "E",
                            TowerKind::ResearchCenter => "R",
                        };
                        view! {
                            <g class="board-tower">
                                {leptos::svg::title().child(tower.kind.label())}
                                <rect x=cx - half y=cy - half width=TOWER_FOOTPRINT height=TOWER_FOOTPRINT rx="2" />
                                <text x=cx y=cy + 4.0>{mark}</text>
                            </g>
                        }
                    })
                    .collect_view();
                let overlay_nodes = overlays.map(|render| render.run(fl));
                let marker_nodes = markers.map(|markers| {
                    markers
                        .get()
                        .into_iter()
                        .map(|marker| marker_token(marker, fl, selected_marker, on_select_marker))
                        .collect_view()
                });
                let unit_nodes = units
                    .get()
                    .into_iter()
                    .filter(|u| u.position_known)
                    .map(|u| unit_token(u, fl, selected_instance, highlighted_unit, on_select, live))
                    .collect_view();
                view! {
                    <rect class="board-zone board-zone--main" x=sx y=sy width=sw height=sh />
                    <rect class="board-zone board-zone--main" x=nx y=ny width=nw height=nh />
                    {flank_rects}
                    <line class="board-centre" x1="0" y1=centre x2=BOUNDS.width y2=centre />
                    <text class="board-flank-label" x="30" y="18">
                        {if closed { "FLANK LOCKED" } else { "FLANK OPEN" }}
                    </text>
                    <text class="board-flank-label" x=BOUNDS.width - 30.0 y="18">
                        {if closed { "FLANK LOCKED" } else { "FLANK OPEN" }}
                    </text>
                    {tower_nodes}
                    {overlay_nodes}
                    {marker_nodes}
                    {unit_nodes}
                }
            }}
        </svg>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_origin_and_flipped_symmetry() {
        assert_eq!(project_point(0.0, 0.0, false), (360.0, 310.0));
        assert_eq!(project_point(0.0, 0.0, true), (360.0, 310.0));
        let (x, y) = project_point(100.0, -150.0, false);
        let (fx, fy) = project_point(100.0, -150.0, true);
        assert_eq!((x + fx, y + fy), (BOUNDS.width, BOUNDS.height));
    }
}
