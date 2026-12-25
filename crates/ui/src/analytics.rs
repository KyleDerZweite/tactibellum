//! Performance across the player's loaded replays.

use std::sync::Arc;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_board::{SOUTH_FLANKS, SOUTH_MAIN, Side, TOWERS, TowerKind};
use tb_domain::{MatchSnapshot, PatchData, text};

use crate::components::{DropdownOption, ThemeSelect, UnitPortrait};
use crate::i18n::translate;
use crate::tr;
use crate::viewmodel::{
    MatchSummaryVM, TIER_MIN_DECIDED, Tier, compute_opening_heatmap, compute_specialist_stats,
    compute_unit_stats, compute_unit_tiers, is_chaff, opening_placement_units,
};

#[component]
pub fn AnalyticsView(
    matches: Signal<Vec<MatchSummaryVM>>,
    snapshots: Signal<Vec<Arc<MatchSnapshot>>>,
    visible: Signal<bool>,
    on_inspect_unit: Callback<String>,
) -> impl IntoView {
    let show_chaff = RwSignal::new(true);
    // Compute the heavy aggregates only while the tab is visible; while hidden
    // keep the last result so reopening (and unrelated updates) stay instant.
    let units = Memo::new(move |previous| {
        if !visible.get() {
            return previous.cloned().unwrap_or_default();
        }
        matches.with(|list| compute_unit_stats(list))
    });
    let specialists = Memo::new(move |previous| {
        if !visible.get() {
            return previous.cloned().unwrap_or_default();
        }
        matches.with(|list| compute_specialist_stats(list))
    });

    view! {
        <div class="dashboard-scroll" hidden=move || !visible.get()>
            <div class="analytics-container">
                <h1 class="section-heading">{tr!("Analytics")}</h1>

                <section class="kpi-card analytics-card" aria-labelledby="unit-tiers">
                    <h2 class="section-heading" id="unit-tiers">{tr!("Unit Tier List")}</h2>
                    {move || {
                        let stats: Vec<_> = units.get().into_iter()
                            .filter(|unit| show_chaff.get() || !is_chaff(&unit.unit_id))
                            .collect();
                        let tiers = compute_unit_tiers(&stats);
                        if tiers.is_empty() {
                            return view! {
                                <p class="panel-muted">{tr!("Units need {} decided matches to be ranked.", TIER_MIN_DECIDED)}</p>
                            }.into_any();
                        }
                        view! {
                            <p class="panel-muted">{tr!("Smoothed win rate with a small pick-rate bonus. Units with fewer than 2 decided matches are not ranked.")}</p>
                            <ul class="tier-list">
                                {Tier::ALL.into_iter().map(|tier| {
                                    let entries: Vec<_> = tiers.iter().filter(|e| e.tier == tier).cloned().collect();
                                    view! {
                                        <li class="tier-row">
                                            <span class="tier-badge" data-tier=tier.label() aria-label=tr!("Tier {}", tier.label())>{tier.label()}</span>
                                            <div class="tier-units">
                                                {if entries.is_empty() {
                                                    view! { <span class="panel-muted">{tr!("n/a")}</span> }.into_any()
                                                } else {
                                                    entries.into_iter().map(|entry| {
                                                        let id = entry.unit_id;
                                                        let name = entry.name;
                                                        let label = tr!("Inspect {}", &name);
                                                        let title = name.clone();
                                                        let portrait_id = id.clone();
                                                        if PatchData::bundled().unit(&id).is_some() {
                                                            view! {
                                                                <button type="button" class="tier-chip" title=title
                                                                    aria-label=label
                                                                    on:click=move |_| on_inspect_unit.run(id.clone())>
                                                                    <UnitPortrait id=portrait_id />
                                                                    {name}
                                                                </button>
                                                            }.into_any()
                                                        } else {
                                                            view! { <span class="tier-chip">{name}</span> }.into_any()
                                                        }
                                                    }).collect_view().into_any()
                                                }}
                                            </div>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                </section>

                <OpeningPlacements snapshots=snapshots visible=visible />

                <section class="kpi-card analytics-card" aria-labelledby="unit-performance">
                    <header class="analytics-header">
                        <h2 class="section-heading" id="unit-performance">{tr!("Unit Performance")}</h2>
                        <label class="analytics-toggle">
                            <input type="checkbox" prop:checked=move || show_chaff.get()
                                on:change=move |ev| show_chaff.set(event_target_checked(&ev)) />
                            {tr!("Show Chaff")}
                        </label>
                    </header>
                    {move || {
                        let rows: Vec<_> = units.get().into_iter()
                            .filter(|unit| show_chaff.get() || !is_chaff(&unit.unit_id))
                            .collect();
                        if rows.is_empty() {
                            let text = if units.with(|units| !units.is_empty()) {
                                tr!("No core units played yet.")
                            } else {
                                tr!("No units played in loaded replays.")
                            };
                            return view! { <p class="panel-muted">{text}</p> }.into_any();
                        }

                        view! {
                            <table aria-labelledby="unit-performance">
                                <thead>
                                    <tr>
                                        <th scope="col">{tr!("Unit")}</th>
                                        <th scope="col" aria-sort="descending">{tr!("Picks")}</th>
                                        <th scope="col">{tr!("Pick Rate")}</th>
                                        <th scope="col">{tr!("Win Rate")}</th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {rows.into_iter().map(|unit| {
                                        let id = unit.unit_id;
                                        let portrait_id = id.clone();
                                        view! {
                                            <tr>
                                                <th scope="row">
                                                    {if PatchData::bundled().unit(&id).is_some() {
                                                        view! {
                                                            <button type="button" class="kpi-unit-btn"
                                                                on:click=move |_| on_inspect_unit.run(id.clone())>
                                                                <UnitPortrait id=portrait_id />
                                                                {unit.name}
                                                            </button>
                                                        }.into_any()
                                                    } else {
                                                        unit.name.into_any()
                                                    }}
                                                </th>
                                                <td class="mono">{unit.picks}</td>
                                                <td class="mono">{percentage(Some(unit.pick_rate_pct))}</td>
                                                <td class="mono">
                                                    {percentage(unit.win_rate_pct)}
                                                    {unit.win_rate_pct.map(|rate| view! {
                                                        <div class="wl-bar" aria-hidden="true">
                                                            <div class="wl-bar-win" style:width=format!("{rate}%")></div>
                                                        </div>
                                                    })}
                                                </td>
                                            </tr>
                                        }
                                    }).collect_view()}
                                </tbody>
                            </table>
                        }.into_any()
                    }}
                </section>

                <section class="kpi-card analytics-card" aria-labelledby="specialist-performance">
                    <h2 class="section-heading" id="specialist-performance">{tr!("Specialist Performance")}</h2>
                    {move || {
                        let rows = specialists.get();
                        if rows.is_empty() {
                            return view! { <p class="panel-muted">{tr!("No starting specialists recorded in loaded replays.")}</p> }.into_any();
                        }

                        view! {
                            <table aria-labelledby="specialist-performance">
                                <thead>
                                    <tr>
                                        <th scope="col">{tr!("Starting Specialist")}</th>
                                        <th scope="col" aria-sort="descending">{tr!("Picks")}</th>
                                        <th scope="col">{tr!("Win Rate")}</th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {rows.into_iter().map(|specialist| view! {
                                        <tr>
                                            <th scope="row">{specialist.name}</th>
                                            <td class="mono">{specialist.picks}</td>
                                            <td class="mono">{percentage(specialist.win_rate_pct)}</td>
                                        </tr>
                                    }).collect_view()}
                                </tbody>
                            </table>
                        }.into_any()
                    }}
                </section>
            </div>
        </div>
    }
}

/// Where units were placed in rounds 1 to 3, mirrored onto the South side.
#[component]
fn OpeningPlacements(
    snapshots: Signal<Vec<Arc<MatchSnapshot>>>,
    visible: Signal<bool>,
) -> impl IntoView {
    let unit_filter = RwSignal::new(String::new());
    let winners_only = RwSignal::new(false);
    let units = Memo::new(move |previous| {
        if !visible.get() {
            return previous.cloned().unwrap_or_default();
        }
        snapshots.with(|list| opening_placement_units(list.iter().map(Arc::as_ref)))
    });
    let heatmap = Memo::new(move |previous| {
        if !visible.get() {
            return previous.cloned().unwrap_or_default();
        }
        let unit = unit_filter.get();
        let unit = (!unit.is_empty()).then_some(unit.as_str());
        snapshots.with(|list| {
            compute_opening_heatmap(list.iter().map(Arc::as_ref), unit, winners_only.get())
        })
    });
    let bounds = tb_board::BOUNDS;

    view! {
        <section class="kpi-card analytics-card" aria-labelledby="opening-placements">
            <header class="analytics-header">
                <h2 class="section-heading" id="opening-placements">{tr!("Opening Placements (R1–R3)")}</h2>
                <div class="heatmap-filters">
                    <ThemeSelect
                        value=Signal::derive(move || unit_filter.get())
                        options=Signal::derive(move || {
                            let mut list = vec![DropdownOption::new("", tr!("All Units"))];
                            list.extend(
                                units
                                    .get()
                                    .into_iter()
                                    .map(|(id, name)| DropdownOption::new(id, name)),
                            );
                            list
                        })
                        on_change=Callback::new(move |value: String| unit_filter.set(value))
                        aria_label=tr!("Filter placements by unit").to_owned()
                        class="analytics-unit-filter".to_owned()
                    />
                    <label class="analytics-toggle">
                        <input type="checkbox" prop:checked=move || winners_only.get()
                            on:change=move |ev| winners_only.set(event_target_checked(&ev)) />
                        {tr!("Winners only")}
                    </label>
                </div>
            </header>
            {move || {
                let map = heatmap.get();
                if map.total_samples == 0 {
                    return view! { <p class="panel-muted">{tr!("No opening placements in loaded 1v1 replays.")}</p> }.into_any();
                }
                let cell_w = bounds.width / f64::from(map.cols);
                let cell_h = bounds.height / f64::from(map.rows);
                let top = bounds.y + bounds.height;
                let summary = text!(
                    "{} placements, busiest cell {}",
                    map.total_samples, map.max_count
                );
                // Board y grows northward; SVG y grows downward, so draw at -y.
                let zone = |r: tb_board::Rect| (r.x, -(r.y + r.height), r.width, r.height);
                let zones = std::iter::once(SOUTH_MAIN).chain(SOUTH_FLANKS).map(zone);
                view! {
                    <svg
                        class="placement-heatmap"
                        viewBox=format!("{} {} {} {}", bounds.x, -top, bounds.width, bounds.height)
                        role="img"
                        aria-label=tr!("Opening placement heatmap: {}", &summary)
                    >
                        <rect class="heatmap-board" x=bounds.x y=-top width=bounds.width height=bounds.height />
                        {zones.map(|(x, y, w, h)| view! {
                            <rect class="heatmap-zone" x=x y=y width=w height=h />
                        }).collect_view()}
                        <line class="heatmap-midline" x1=bounds.x y1="0" x2=bounds.x + bounds.width y2="0" />
                        {map.cells.into_iter().map(|cell| {
                            view! {
                                <rect
                                    class="heatmap-cell"
                                    x=bounds.x + f64::from(cell.col) * cell_w
                                    y=-top + f64::from(cell.row) * cell_h
                                    width=cell_w
                                    height=cell_h
                                    fill-opacity=format!("{:.2}", 0.15 + 0.7 * cell.intensity)
                                >
                                    <title>{tr!("{} placements", cell.count)}</title>
                                </rect>
                            }
                        }).collect_view()}
                        {TOWERS.iter().filter(|t| t.side == Side::South).map(|t| {
                            let label = match t.kind {
                                TowerKind::EnergyTower => "E",
                                TowerKind::ResearchCenter => "R",
                            };
                            view! {
                                <g class="heatmap-tower">
                                    <title>{translate(t.kind.label())}</title>
                                    <circle cx=t.at.x cy=-t.at.y r=tb_board::TOWER_FOOTPRINT />
                                    <text x=t.at.x y=-t.at.y>{label}</text>
                                </g>
                            }
                        }).collect_view()}
                    </svg>
                    <p class="panel-muted">{tr!("{}. North players are mirrored to South.", &summary)}</p>
                }.into_any()
            }}
        </section>
    }
}

fn percentage(rate: Option<u32>) -> String {
    rate.map_or_else(|| tr!("n/a").to_owned(), |rate| format!("{rate}%"))
}
