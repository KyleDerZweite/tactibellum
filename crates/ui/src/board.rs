//! Interactive 2D tactical board for one round of a match.
//!
//! The SVG view box equals [`tb_board::BOUNDS`] in replay metres, with the y axis flipped so
//! north is at the top.

use leptos::ev::KeyboardEvent;
use leptos::prelude::*;
use tb_board::{
    BOUNDS, FLANK_OPENS_IN_ROUND, NORTH_FLANKS, NORTH_MAIN, Rect, SOUTH_FLANKS, SOUTH_MAIN,
    TOWER_FOOTPRINT, TOWERS, TowerKind,
};
use tb_domain::{BoardUnit, Catalog, CatalogKind, MatchSnapshot, PatchData};

const TOKEN_SIZE: f64 = 28.0;
const TOP: f64 = BOUNDS.y + BOUNDS.height;

/// Maps replay metres to SVG coordinates, clamping points outside the board to its edge.
fn project_point(x: f64, y: f64) -> (f64, f64) {
    let x = x.clamp(BOUNDS.x, BOUNDS.x + BOUNDS.width);
    let y = y.clamp(BOUNDS.y, TOP);
    (x - BOUNDS.x, TOP - y)
}

/// Maps a board rectangle to SVG `(x, y, width, height)`.
fn project_rect(r: Rect) -> (f64, f64, f64, f64) {
    (r.x - BOUNDS.x, TOP - (r.y + r.height), r.width, r.height)
}

fn zone(r: Rect, class: &'static str) -> impl IntoView + use<> {
    let (x, y, width, height) = project_rect(r);
    view! { <rect class=class x=x y=y width=width height=height /> }
}

fn unit_name(unit: &BoardUnit) -> String {
    Catalog::bundled()
        .lookup(CatalogKind::Unit, &unit.unit_id, None)
        .name
}

fn abbreviation(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase()
}

/// A unit on the board with its owner, identified by `(player_id, instance_id)`.
#[derive(Debug, Clone, PartialEq)]
struct PlacedUnit {
    key: (String, String),
    player_name: String,
    player_class: &'static str,
    unit: BoardUnit,
}

fn unit_token(placed: PlacedUnit, selection: RwSignal<Option<(String, String)>>) -> impl IntoView {
    let PlacedUnit {
        key,
        player_name,
        player_class,
        unit,
    } = placed;
    let (cx, cy) = project_point(unit.x, unit.y);
    let half = TOKEN_SIZE / 2.0;
    let (left, top) = (cx - half, cy - half);
    let name = unit_name(&unit);
    let label = format!("{player_name}: {name}, level {}", unit.level);
    let is_selected = {
        let key = key.clone();
        Memo::new(move |_| selection.with(|s| s.as_ref() == Some(&key)))
    };
    let select = {
        let key = key.clone();
        move || selection.set(Some(key.clone()))
    };
    let on_key = {
        let select = select.clone();
        move |ev: KeyboardEvent| match ev.key().as_str() {
            "Enter" => select(),
            " " => {
                ev.prevent_default();
                select();
            }
            _ => {}
        }
    };
    let on_click = select.clone();
    let face = if PatchData::bundled().units.contains_key(&unit.unit_id) {
        view! {
            <image
                href=format!("art/units/{}.webp", unit.unit_id)
                x=left + 2.0
                y=top + 2.0
                width=TOKEN_SIZE - 4.0
                height=TOKEN_SIZE - 4.0
            />
        }
        .into_any()
    } else {
        view! { <text class="board-unit-abbr" x=cx y=cy + 4.0>{abbreviation(&name)}</text> }
            .into_any()
    };
    let techs = (!unit.tech_ids.is_empty()).then(|| {
        view! {
            <text class="board-badge" x=left + TOKEN_SIZE + 2.0 y=top + TOKEN_SIZE + 2.0>
                {format!("+{}", unit.tech_ids.len())}
            </text>
        }
    });

    view! {
        <g
            class=move || {
                format!(
                    "board-unit {player_class}{}",
                    if is_selected.get() { " is-selected" } else { "" },
                )
            }
            role="button"
            tabindex="0"
            aria-label=label
            aria-pressed=move || is_selected.get().to_string()
            on:click=move |_| on_click()
            on:keydown=on_key
        >
            <rect class="board-unit-back" x=left y=top width=TOKEN_SIZE height=TOKEN_SIZE />
            {face}
            <text class="board-badge" x=left + TOKEN_SIZE + 2.0 y=top + 2.0>
                {format!("L{}", unit.level)}
            </text>
            {techs}
        </g>
    }
}

fn detail_card(placed: &PlacedUnit) -> impl IntoView + use<> {
    let unit = &placed.unit;
    let catalog = Catalog::bundled();
    let techs = if unit.tech_ids.is_empty() {
        vec!["None".to_owned()]
    } else {
        unit.tech_ids
            .iter()
            .map(|id| {
                catalog
                    .lookup(CatalogKind::Tech, id, Some(&unit.unit_id))
                    .name
            })
            .collect()
    };
    let roles = PatchData::bundled().unit(&unit.unit_id).map_or_else(
        || vec!["Unknown unit".to_owned()],
        |data| {
            let mut roles = data.roles.clone();
            if data.is_air {
                roles.push("air".to_owned());
            }
            roles
        },
    );
    let tags = |items: Vec<String>| {
        items
            .into_iter()
            .map(|t| view! { <li>{t}</li> })
            .collect_view()
    };
    view! {
        <h3>{unit_name(unit)}</h3>
        <dl>
            <dt>"Player"</dt>
            <dd>{placed.player_name.clone()}</dd>
            <dt>"Level"</dt>
            <dd>{unit.level}</dd>
            <dt>"Position"</dt>
            <dd>{format!("({:.0}, {:.0})", unit.x, unit.y)}</dd>
            <dt>"Status"</dt>
            <dd>{format!("{:?}", unit.status)}</dd>
        </dl>
        <h4>"Techs"</h4>
        <ul class="tag-list">{tags(techs)}</ul>
        <h4>"Roles"</h4>
        <ul class="tag-list">{tags(roles)}</ul>
    }
}

#[component]
pub fn TacticalBoard(snapshot: MatchSnapshot, round: ReadSignal<usize>) -> impl IntoView {
    let selection = RwSignal::new(None::<(String, String)>);
    let board_ref = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        round.track();
        selection.set(None);
    });

    let units = {
        let snapshot = snapshot.clone();
        Memo::new(move |_| {
            let Some(r) = snapshot.rounds.get(round.get()) else {
                return Vec::new();
            };
            snapshot
                .meta
                .players
                .iter()
                .enumerate()
                .flat_map(|(index, player)| {
                    let class = if index == 0 {
                        "board-unit--p1"
                    } else {
                        "board-unit--p2"
                    };
                    r.players
                        .get(&player.id)
                        .into_iter()
                        .flat_map(|s| &s.units)
                        .map(move |unit| PlacedUnit {
                            key: (player.id.clone(), unit.instance_id.clone()),
                            player_name: player.name.clone(),
                            player_class: class,
                            unit: unit.clone(),
                        })
                })
                .collect::<Vec<_>>()
        })
    };
    let flanks_closed = Memo::new(move |_| {
        snapshot
            .rounds
            .get(round.get())
            .is_some_and(|r| r.round_number < FLANK_OPENS_IN_ROUND)
    });
    let flank_class = move || {
        if flanks_closed.get() {
            "board-zone board-zone--flank is-closed"
        } else {
            "board-zone board-zone--flank"
        }
    };
    let flanks = SOUTH_FLANKS
        .into_iter()
        .chain(NORTH_FLANKS)
        .map(|r| {
            let (x, y, width, height) = project_rect(r);
            view! { <rect class=flank_class x=x y=y width=width height=height /> }
        })
        .collect_view();
    let towers = TOWERS
        .iter()
        .map(|tower| {
            let (cx, cy) = project_point(tower.at.x, tower.at.y);
            let half = TOWER_FOOTPRINT / 2.0;
            let mark = match tower.kind {
                TowerKind::EnergyTower => "E",
                TowerKind::ResearchCenter => "R",
            };
            view! {
                <g class="board-tower">
                    <title>{tower.kind.label()}</title>
                    <rect x=cx - half y=cy - half width=TOWER_FOOTPRINT height=TOWER_FOOTPRINT />
                    <text x=cx y=cy + 4.0>{mark}</text>
                </g>
            }
        })
        .collect_view();
    let (bx, by, bw, bh) = project_rect(BOUNDS);
    let (_, centre) = project_point(0.0, 0.0);

    let tokens = move || {
        units
            .get()
            .into_iter()
            .filter(|p| p.unit.position_known)
            .map(|p| unit_token(p, selection))
            .collect_view()
    };
    let detail = move || {
        let key = selection.get()?;
        let placed = units.with(|u| u.iter().find(|p| p.key == key).cloned())?;
        Some(view! {
            {detail_card(&placed)}
            <button
                type="button"
                on:click=move |_| {
                    selection.set(None);
                    if let Some(board) = board_ref.get() {
                        let _ = board.focus();
                    }
                }
            >
                "Clear selection"
            </button>
        })
    };
    let unpositioned = move || {
        let items = units
            .get()
            .into_iter()
            .filter(|p| !p.unit.position_known)
            .map(|p| {
                view! {
                    <li>{format!("{}: {}, level {}", p.player_name, unit_name(&p.unit), p.unit.level)}</li>
                }
            })
            .collect::<Vec<_>>();
        (!items.is_empty()).then(|| {
            view! {
                <div class="board-unpositioned">
                    <h3>"Unpositioned units"</h3>
                    <ul>{items}</ul>
                </div>
            }
        })
    };

    view! {
        <div class="tactical-board-layout" tabindex="-1" node_ref=board_ref>
            <div>
                <svg
                    class="tactical-board-svg"
                    viewBox=format!("0 0 {} {}", BOUNDS.width, BOUNDS.height)
                    role="group"
                    aria-label="Tactical board"
                >
                    <rect class="board-field" x=bx y=by width=bw height=bh />
                    {zone(SOUTH_MAIN, "board-zone board-zone--main")}
                    {zone(NORTH_MAIN, "board-zone board-zone--main")}
                    {flanks}
                    <line class="board-centre" x1=0 y1=centre x2=BOUNDS.width y2=centre />
                    {towers}
                    {tokens}
                </svg>
                {unpositioned}
            </div>
            <aside class="unit-detail-card" aria-live="polite">
                {move || {
                    detail()
                        .map_or_else(
                            || view! { <p>"Select a unit to see its details."</p> }.into_any(),
                            IntoAny::into_any,
                        )
                }}
            </aside>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_origin_and_corners() {
        assert_eq!(project_point(0.0, 0.0), (360.0, 310.0));
        assert_eq!(project_point(-360.0, 310.0), (0.0, 0.0));
        assert_eq!(project_point(360.0, -310.0), (720.0, 620.0));
    }

    #[test]
    fn clamps_out_of_bounds_coordinates() {
        assert_eq!(project_point(-1000.0, 1000.0), (0.0, 0.0));
        assert_eq!(project_point(1000.0, -1000.0), (720.0, 620.0));
    }

    #[test]
    fn projects_towers_symmetrically() {
        for tower in &TOWERS {
            let (x, y) = project_point(tower.at.x, tower.at.y);
            let (mx, my) = project_point(-tower.at.x, -tower.at.y);
            assert_eq!((x + mx, y + my), (BOUNDS.width, BOUNDS.height));
        }
    }

    #[test]
    fn projects_rects_within_viewbox() {
        let rects = [SOUTH_MAIN, NORTH_MAIN, BOUNDS]
            .into_iter()
            .chain(SOUTH_FLANKS)
            .chain(NORTH_FLANKS);
        for r in rects {
            let (x, y, w, h) = project_rect(r);
            assert!(x >= 0.0 && y >= 0.0, "{r:?}");
            assert!(x + w <= BOUNDS.width && y + h <= BOUNDS.height, "{r:?}");
        }
        assert_eq!(project_rect(NORTH_MAIN), (60.0, 0.0, 600.0, 300.0));
        assert_eq!(project_rect(SOUTH_MAIN), (60.0, 320.0, 600.0, 300.0));
    }
}
