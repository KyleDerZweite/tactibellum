use leptos::ev::KeyboardEvent;
use leptos::html;
use leptos::prelude::*;
use std::collections::BTreeMap;
use tb_analysis::counter_matrix::Placement;
use tb_board::{FLANK_OPENS_IN_ROUND, Rect, Side, flank_zones, main_zone};

use tb_domain::PatchData;
use tb_domain::live::{LivePosition, LiveSession, LiveSquadSource};

use crate::board::{BoardSurface, UnitSelection, project_point, project_rect};
use crate::counter::{Category, CounterCalculator, UnitPortrait, picker_units};
use crate::viewmodel::{BoardUnitVM, TechBadgeVM, tech_short_code};

use super::board_state::{LiveBoardState, Squad, SquadId};
use super::unit_name;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlacementTarget {
    New(Squad),
    Existing(SquadId, bool),
}

impl PlacementTarget {
    fn own(self) -> bool {
        match self {
            Self::New(squad) => squad.own,
            Self::Existing(_, own) => own,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct BoardControls {
    board: LiveBoardState,
    selected: RwSignal<Option<SquadId>>,
    target: RwSignal<Option<PlacementTarget>>,
    cursor: RwSignal<LivePosition>,
    surface: NodeRef<html::Div>,
}

impl BoardControls {
    pub(super) fn new(board: LiveBoardState, session: Signal<LiveSession>) -> Self {
        let controls = Self {
            board,
            selected: RwSignal::new(None),
            target: RwSignal::new(None),
            cursor: RwSignal::new(LivePosition::default()),
            surface: NodeRef::new(),
        };
        let battle = Memo::new(move |_| session.with(|s| s.battle_id.clone()));
        Effect::new(move |previous: Option<Option<String>>| {
            let current = battle.get();
            if previous
                .as_ref()
                .is_some_and(|previous| previous != &current)
            {
                controls.selected.set(None);
                controls.target.set(None);
            }
            current
        });
        controls
    }

    fn side(self, own: bool) -> Side {
        let side = self.board.own_side.get();
        if own { side } else { side.opposite() }
    }

    fn start(self, target: PlacementTarget, position: Option<LivePosition>) {
        let side = self.side(target.own());
        let zone = main_zone(side);
        self.cursor.set(position.unwrap_or(LivePosition {
            x: 0,
            y: (zone.y + zone.height / 2.0) as i32,
        }));
        self.target.set(Some(target));
        if let Some(surface) = self.surface.get_untracked() {
            let _ = surface.focus();
        }
    }

    fn select(self, id: SquadId, squad: Squad) {
        self.selected.set(Some(id));
        if squad.position.is_none() || squad.estimated {
            self.start(PlacementTarget::Existing(id, squad.own), squad.position);
        } else {
            self.target.set(None);
        }
    }

    fn commit(self, position: LivePosition) {
        let Some(target) = self.target.get_untracked() else {
            return;
        };
        let id = match target {
            PlacementTarget::New(mut squad) => {
                squad.position = Some(position);
                squad.manually_positioned = true;
                self.board.add(squad)
            }
            PlacementTarget::Existing(id, _) => {
                self.board.edit(id, |edit| edit.position = Some(position));
                id
            }
        };
        self.target.set(None);
        self.selected.set(Some(id));
        self.cursor.set(position);
    }
}

#[component]
pub(super) fn UnitSelectionPanel(controls: BoardControls, open: RwSignal<bool>) -> impl IntoView {
    let own = RwSignal::new(true);
    let level = RwSignal::new(1);
    let active = RwSignal::new(Category::All);
    let units = StoredValue::new(picker_units());
    let board = controls.board;
    let selected = Memo::new(move |_| {
        controls.selected.get().and_then(|id| {
            board
                .squads
                .with(|squads| squads.get(&id).copied().map(|squad| (id, squad)))
        })
    });

    view! {
        <aside
            class="live-card live-board-panel live-unit-drawer"
            class:is-collapsed=move || !open.get()
            aria-label="Unit selection"
        >
            <button
                type="button"
                class="live-unit-drawer-toggle"
                aria-expanded=move || open.get().to_string()
                aria-controls="live-unit-editor"
                title=move || if open.get() { "Collapse unit selection" } else { "Expand unit selection" }
                on:click=move |_| open.update(|is_open| *is_open = !*is_open)
            >
                <span class="live-unit-drawer-chevron" aria-hidden="true">
                    {move || if open.get() { "◂" } else { "▸" }}
                </span>
                <span class="live-unit-drawer-label">"Unit selection"</span>
            </button>
            <div id="live-unit-editor" class="live-unit-editor" hidden=move || !open.get()>
                <div class="live-board-actions" role="group" aria-label="Placement side and level">
                    <button class="live-control" type="button" aria-pressed=move || own.get().to_string()
                        on:click=move |_| own.set(true)>"Own"</button>
                    <button class="live-control" type="button" aria-pressed=move || (!own.get()).to_string()
                        on:click=move |_| own.set(false)>"Enemy"</button>
                    <label>"Level "
                        <select class="live-control" on:change=move |ev| {
                            level.set(event_target_value(&ev).parse().unwrap_or(1));
                        }>
                            {(1..=9).map(|level| view! { <option value=level>{level}</option> }).collect_view()}
                        </select>
                    </label>
                </div>
                <div class="counter-filters" role="group" aria-label="Filter units">
                    {Category::FILTERS.into_iter().map(|(category, label)| view! {
                        <button class="live-control" type="button"
                            aria-pressed=move || (active.get() == category).to_string()
                            on:click=move |_| active.set(category)>{label}</button>
                    }).collect_view()}
                </div>
                <ul class="counter-unit-grid live-board-picker">
                    <For each=move || units.with_value(|units| units.iter().copied()
                            .filter(|(_, unit)| active.get().matches(unit)).collect::<Vec<_>>())
                        key=|(id, _)| *id
                        children=move |(id, unit)| view! {
                            <li class="counter-unit">
                                <button class="counter-unit-tile" type="button"
                                    on:click=move |_| {
                                        controls.selected.set(None);
                                        controls.start(PlacementTarget::New(Squad::new(
                                            own.get_untracked(), id, level.get_untracked(),
                                        )), None);
                                    }>
                                    <UnitPortrait id=id.to_string() />
                                    <span class="counter-unit-name">{unit.name.clone()}</span>
                                </button>
                            </li>
                        }
                    />
                </ul>
                <SquadList controls=controls placed=false />
                <SquadList controls=controls placed=true />
                <div class="live-board-edit" hidden=move || selected.get().is_none()>
                    <h3>{move || selected.get().map(|(_, squad)| format!("{} · L{}", unit_name(squad.unit), squad.level))}</h3>
                    <div class="live-board-actions" role="group" aria-label="Edit selected squad">
                        <button class="live-control" type="button" on:click=move |_| {
                            if let Some((id, squad)) = selected.get_untracked() {
                                controls.start(PlacementTarget::Existing(id, squad.own), squad.position);
                            }
                        }>{move || if selected.get().is_some_and(|(_, squad)| squad.position.is_some()) { "Move" } else { "Place" }}</button>
                        <button class="live-control" type="button" aria-label="Decrease squad level"
                            disabled=move || selected.get().is_none_or(|(_, squad)| squad.level <= 1)
                            on:click=move |_| {
                                if let Some((id, squad)) = selected.get_untracked() {
                                    board.edit(id, |edit| edit.level = Some(squad.level.saturating_sub(1).max(1)));
                                }
                            }>"− level"</button>
                        <button class="live-control" type="button" aria-label="Increase squad level"
                            disabled=move || selected.get().is_none_or(|(_, squad)| squad.level >= 9)
                            on:click=move |_| {
                                if let Some((id, squad)) = selected.get_untracked() {
                                    board.edit(id, |edit| edit.level = Some((squad.level + 1).min(9)));
                                }
                            }>"+ level"</button>
                        <button class="live-control" type="button" on:click=move |_| {
                            if let Some((id, _)) = selected.get_untracked() {
                                board.edit(id, |edit| edit.removed = true);
                                controls.selected.set(None);
                                controls.target.set(None);
                            }
                        }>"Remove"</button>
                    </div>
                </div>
            </div>
        </aside>
    }
}

#[component]
fn SquadList(controls: BoardControls, placed: bool) -> impl IntoView {
    let board = controls.board;
    let ids = Memo::new(move |_| {
        board.squads.with(|squads| {
            squads
                .iter()
                .filter(|(_, squad)| squad.estimated != placed)
                .map(|(&id, _)| id)
                .collect::<Vec<_>>()
        })
    });
    view! {
        <section>
            <h3>{if placed { "On board" } else { "Estimated positions" }}</h3>
            {(!placed).then(|| view! {
                <p class="panel-muted">"Spread evenly until the log or you place them. Select one to move it."</p>
            })}
            <p class="panel-muted" hidden=move || !ids.with(Vec::is_empty)>"No squads"</p>
            <ul class="live-squad-list">
                <For each=move || ids.get() key=|id| id.token() children=move |id| {
                    let squad = Memo::new(move |_| board.squads.with(|squads| squads.get(&id).copied()));
                    view! {
                        <li>
                            <button type="button" class="live-control live-squad-row"
                                aria-pressed=move || (controls.selected.get() == Some(id)).to_string()
                                on:click=move |_| {
                                    if let Some(squad) = squad.get_untracked() {
                                        controls.select(id, squad);
                                    }
                                }>
                                {move || squad.get().map(|squad| {
                                    let side = if squad.own { "Own" } else { "Enemy" };
                                    let source = match (id, squad.source) {
                                        (SquadId::Manual(_), _) => "Manual",
                                        (_, Some(LiveSquadSource::Starter)) => "Starter pack",
                                        (_, Some(LiveSquadSource::Bought)) => "Logged buy",
                                        (_, Some(LiveSquadSource::Reinforcement)) => "Reinforcement",
                                        _ => "Tracked",
                                    };
                                    let round = squad.round.map(|round| format!(" R{round}")).unwrap_or_default();
                                    let xp = squad.xp.map(|xp| format!(" · {xp} XP")).unwrap_or_default();
                                    format!("{side} {} · L{} · {source}{round}{xp}", unit_name(squad.unit), squad.level)
                                })}
                            </button>
                        </li>
                    }
                } />
            </ul>
        </section>
    }
}

#[component]
pub(super) fn LiveBoard(
    controls: BoardControls,
    session: Signal<LiveSession>,
    calculator: CounterCalculator,
) -> impl IntoView {
    let board = controls.board;
    let round = Memo::new(move |_| session.with(|s| s.round.unwrap_or(1)));
    let flanks_closed = Signal::derive(move || round.get() < FLANK_OPENS_IN_ROUND);
    let manual_flip = RwSignal::new(false);
    let flipped = Signal::derive(move || (board.own_side.get() == Side::North) ^ manual_flip.get());
    let show_zones = RwSignal::new(true);
    // Bought techs per unit for (own, enemy).
    let bought = Memo::new(move |_| {
        session.with(|s| {
            (
                s.own_board.bought_techs.clone(),
                s.enemy_board.bought_techs.clone(),
            )
        })
    });
    let units = Memo::new(move |_| {
        bought.with(|(own, enemy)| {
            board.squads.with(|squads| {
                squads
                    .iter()
                    .filter_map(|(&id, squad)| {
                        board_unit(id, *squad, if squad.own { own } else { enemy })
                    })
                    .collect::<Vec<_>>()
            })
        })
    });
    // Opponent devices and commander skills released this round.
    let markers = Memo::new(move |_| {
        session.with(|s| {
            let round = s.round.unwrap_or(1);
            let patch = PatchData::bundled();
            let board = &s.enemy_board;
            let devices = board
                .contraptions
                .iter()
                .filter(|device| device.round == round)
                .flat_map(|device| {
                    let name = patch.devices.get(&device.id.to_string()).map_or_else(
                        || format!("Device #{}", device.id),
                        |entry| entry.name.clone(),
                    );
                    device.positions.iter().map(move |at| (*at, name.clone()))
                });
            let skills = board
                .commander_skills
                .get(&round)
                .into_iter()
                .flatten()
                .flat_map(|skill| {
                    let name = format!("Commander skill slot {}", skill.skill_index);
                    skill.positions.iter().map(move |at| (*at, name.clone()))
                });
            devices.chain(skills).collect::<Vec<_>>()
        })
    });
    let (selected_instance, set_selected_instance) = signal(None);
    Effect::new(move |_| {
        set_selected_instance.set(controls.selected.get().and_then(|id| {
            board.squads.with(|squads| {
                squads
                    .get(&id)
                    .map(|squad| (side_key(squad.own).to_owned(), id.token()))
            })
        }));
    });
    let (highlighted_unit, _) = signal(None);

    let legal_point = move |target: PlacementTarget, x: f64, y: f64| {
        let side = controls.side(target.own());
        let main = main_zone(side);
        let flanks = flank_zones(side);
        let zones =
            std::iter::once(main).chain(flanks.into_iter().filter(|_| !flanks_closed.get()));
        zones
            .map(|zone| {
                let at = LivePosition {
                    x: x.clamp(zone.x + 10.0, zone.x + zone.width - 10.0).round() as i32,
                    y: y.clamp(zone.y + 10.0, zone.y + zone.height - 10.0).round() as i32,
                };
                let distance = (f64::from(at.x) - x).powi(2) + (f64::from(at.y) - y).powi(2);
                (distance, at)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .expect("main deployment zone")
            .1
    };

    let on_key = move |ev: KeyboardEvent| {
        let Some(target) = controls.target.get_untracked() else {
            return;
        };
        let cursor = controls.cursor.get_untracked();
        let key = ev.key();
        let (dx, dy) = match key.as_str() {
            "ArrowLeft" => (-20, 0),
            "ArrowRight" => (20, 0),
            "ArrowUp" => (0, 20),
            "ArrowDown" => (0, -20),
            "Escape" => {
                ev.prevent_default();
                controls.target.set(None);
                return;
            }
            "Enter" | " " => {
                ev.prevent_default();
                controls.commit(legal_point(
                    target,
                    f64::from(cursor.x),
                    f64::from(cursor.y),
                ));
                return;
            }
            _ => return,
        };
        ev.prevent_default();
        let sign = if flipped.get_untracked() { -1 } else { 1 };
        let raw = LivePosition {
            x: (cursor.x + dx * sign).clamp(-350, 350),
            y: (cursor.y + dy * sign).clamp(-300, 300),
        };
        controls.cursor.set(raw);
    };

    let on_select = Callback::new(move |((_, token, _, _), _): (UnitSelection, bool)| {
        if let Some((id, squad)) = board.squads.with_untracked(|squads| {
            squads
                .iter()
                .find(|(id, _)| id.token() == token)
                .map(|(&id, &squad)| (id, squad))
        }) {
            controls.select(id, squad);
        }
    });
    let on_place = Callback::new(move |(x, y)| {
        if let Some(target) = controls.target.get_untracked() {
            controls.commit(legal_point(target, x, y));
        }
    });
    let recommendations = Memo::new(move |_| {
        let side = board.own_side.get();
        calculator.evaluation.with(|evaluation| {
            let mut bands = Vec::new();
            for placement in evaluation
                .counters
                .iter()
                .take(5)
                .filter_map(|counter| counter.placement)
            {
                if !bands.contains(&placement) {
                    bands.push(placement);
                }
            }
            let mut overlays = Vec::new();
            for placement in bands {
                match placement {
                    Placement::Flank if !flanks_closed.get() => {
                        overlays.extend(flank_zones(side).map(|rect| (rect, "Flank", "unit")));
                    }
                    Placement::Flank => (),
                    _ => {
                        let band = match placement {
                            Placement::Frontline => 0,
                            Placement::Midline => 1,
                            _ => 2,
                        };
                        overlays.push((zone_band(side, band), placement.label(), "unit"));
                    }
                }
            }
            overlays
        })
    });
    let devices = Memo::new(move |_| {
        let side = board.own_side.get();
        board.squads.with(|squads| {
            let enemy: Vec<_> = squads.values().filter(|squad| !squad.own).collect();
            let own_placed = squads
                .values()
                .any(|squad| squad.own && squad.position.is_some());
            let mut zones = Vec::new();
            if own_placed
                && enemy.iter().any(|squad| {
                    PatchData::bundled()
                        .unit(&squad.unit.to_string())
                        .and_then(|unit| unit.range)
                        .is_some_and(|range| range >= 60.0)
                })
            {
                zones.push((zone_band(side, 0), "Shield: cover your frontline", "device"));
            }
            let positions: Vec<_> = enemy.iter().filter_map(|squad| squad.position).collect();
            if let Some(at) = positions.iter().copied().max_by_key(|at| {
                positions
                    .iter()
                    .filter(|other| nearby(*at, **other))
                    .count()
            }) {
                let clustered = positions.iter().filter(|&&other| nearby(at, other)).count() >= 3;
                let label = if clustered {
                    "Bomb: enemy cluster"
                } else {
                    "Missile: visible enemy"
                };
                zones.push((
                    Rect {
                        x: f64::from(at.x) - 36.0,
                        y: f64::from(at.y) - 36.0,
                        width: 72.0,
                        height: 72.0,
                    },
                    label,
                    "device",
                ));
            }
            zones
        })
    });
    let overlays = Callback::new(move |flipped| {
        view! {
            {move || show_zones.get().then(|| recommendations.with(|zones| devices.with(|devices| {
                zones.iter().chain(devices).map(|&(rect, label, kind)| {
                    let (x, y, width, height) = project_rect(rect, flipped);
                    view! {
                        <g class=format!("live-zone live-zone-{kind}")>
                            {leptos::svg::title().child(label)}
                            <rect x=x y=y width=width height=height />
                            <text x=x + width / 2.0 y=y + 16.0>{label}</text>
                        </g>
                    }
                }).collect_view()
            })))}
            {move || show_zones.get().then(|| markers.with(|markers| {
                markers.iter().map(|(at, label)| {
                    let (x, y) = project_point(f64::from(at.x), f64::from(at.y), flipped);
                    view! {
                        <g class="live-enemy-marker">
                            {leptos::svg::title().child(format!("Enemy {label}"))}
                            <circle cx=x cy=y r="7" />
                        </g>
                    }
                }).collect_view()
            }))}
            {move || controls.target.get().map(|target| {
                let cursor = controls.cursor.get();
                let at = legal_point(target, f64::from(cursor.x), f64::from(cursor.y));
                let (x, y) = project_point(f64::from(at.x), f64::from(at.y), flipped);
                view! { <circle class="live-placement-cursor" cx=x cy=y r="14" /> }
            })}
        }
        .into_any()
    });

    view! {
        <section class="live-card live-board" aria-label="Live board">
            <div class="live-panel-heading">
                <h2>"Board"</h2>
                <div class="live-board-actions">
                    <button class="live-control" type="button" on:click=move |_| manual_flip.update(|value| *value = !*value)>"Flip"</button>
                    <button class="live-control" type="button" aria-pressed=move || show_zones.get().to_string()
                        on:click=move |_| show_zones.update(|value| *value = !*value)>"Zones"</button>
                </div>
            </div>
            <p class="panel-muted" id="live-placement-help" aria-live="polite">
                {move || if controls.target.get().is_some() {
                    "Tap the board or aim with the arrow keys. Press Enter to place or Escape to cancel."
                } else {
                    "Select a unit to place it. Solid outlines show logged positions, dashed outlines manual ones and dotted outlines estimated ones."
                }}
            </p>
            <div class="live-board-surface" class:is-placing=move || controls.target.get().is_some()
                tabindex="0" aria-label="Board placement" aria-describedby="live-placement-help"
                node_ref=controls.surface on:keydown=on_key>
                <BoardSurface units=units.into() flipped=flipped flanks_closed=flanks_closed
                    selected_instance=selected_instance highlighted_unit=highlighted_unit on_select=on_select
                    overlays=overlays on_place=on_place />
            </div>
            <p class="panel-muted" hidden=move || !show_zones.get() || devices.with(Vec::is_empty)>
                "Device zones are suggestions. Check availability in-game."
            </p>
        </section>
    }
}

fn nearby(a: LivePosition, b: LivePosition) -> bool {
    a.x.abs_diff(b.x) <= 64 && a.y.abs_diff(b.y) <= 64
}

fn zone_band(side: Side, index: u8) -> Rect {
    let main = main_zone(side);
    let height = main.height / 3.0;
    let band = if side == Side::South {
        2 - index
    } else {
        index
    };
    Rect {
        y: main.y + f64::from(band) * height,
        height,
        ..main
    }
}

fn side_key(own: bool) -> &'static str {
    if own { "Own" } else { "Enemy" }
}

fn board_unit(id: SquadId, squad: Squad, bought: &BTreeMap<u32, Vec<u32>>) -> Option<BoardUnitVM> {
    let at = squad.position?;
    let unit_id = squad.unit.to_string();
    let unit = PatchData::bundled().unit(&unit_id);
    let (width, height) = unit.map_or((24.0, 20.0), |unit| {
        (unit.footprint.width, unit.footprint.height)
    });
    let name = unit_name(squad.unit);
    let side = side_key(squad.own);
    let source = if let (Some(round), Some(xp)) = (squad.round, squad.xp) {
        format!(" · {xp} XP · tracked R{round}")
    } else {
        String::new()
    };
    let manual = if squad.manually_positioned {
        " · manually positioned"
    } else if squad.estimated {
        " · estimated position"
    } else {
        ""
    };
    let techs: Vec<TechBadgeVM> = bought
        .get(&squad.unit)
        .into_iter()
        .flatten()
        .map(|tech| {
            let tech_id = tech.to_string();
            let name = PatchData::bundled()
                .tech(&unit_id, &tech_id)
                .map_or_else(|| format!("Tech #{tech}"), |tech| tech.name.clone());
            TechBadgeVM {
                short_code: tech_short_code(&name),
                tech_id,
                name,
            }
        })
        .collect();
    let tech_names = techs
        .iter()
        .map(|tech| tech.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let tech_note = if tech_names.is_empty() {
        String::new()
    } else {
        format!(" · bought {tech_names}")
    };
    Some(BoardUnitVM {
        player_id: side.to_owned(),
        instance_id: id.token(),
        unit_id,
        player_name: side.to_owned(),
        is_own: squad.own,
        name: name.clone(),
        level: squad.level.min(u32::from(u8::MAX)) as u8,
        x: f64::from(at.x),
        y: f64::from(at.y),
        width_m: (width - 1.5).max(14.0),
        height_m: (height - 1.5).max(14.0),
        position_known: true,
        is_changed_this_round: squad.manually_positioned,
        is_estimated: squad.estimated,
        techs,
        tooltip: format!(
            "{side} {name} · L{}{source}{manual}{tech_note}",
            squad.level
        ),
        has_art: unit.is_some(),
    })
}
