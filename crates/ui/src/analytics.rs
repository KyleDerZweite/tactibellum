//! Performance across the player's loaded replays.

use leptos::prelude::*;
use tb_domain::PatchData;

use crate::viewmodel::{MatchSummaryVM, compute_specialist_stats, compute_unit_stats, is_chaff};

#[component]
pub fn AnalyticsView(
    matches: Signal<Vec<MatchSummaryVM>>,
    on_inspect_unit: Callback<String>,
) -> impl IntoView {
    let show_chaff = RwSignal::new(true);
    let units = Memo::new(move |_| matches.with(|list| compute_unit_stats(list)));
    let specialists = Memo::new(move |_| matches.with(|list| compute_specialist_stats(list)));

    view! {
        <div class="dashboard-scroll">
            <div class="dashboard-container">
                <h1 class="section-heading">"Analytics"</h1>

                <section class="kpi-card analytics-card" aria-labelledby="unit-performance">
                    <header class="analytics-header">
                        <h2 class="section-heading" id="unit-performance">"Unit Performance"</h2>
                        <label class="analytics-toggle">
                            <input type="checkbox" prop:checked=move || show_chaff.get()
                                on:change=move |ev| show_chaff.set(event_target_checked(&ev)) />
                            "Show Chaff"
                        </label>
                    </header>
                    {move || {
                        let rows: Vec<_> = units.get().into_iter()
                            .filter(|unit| show_chaff.get() || !is_chaff(&unit.unit_id))
                            .collect();
                        if rows.is_empty() {
                            let text = if units.with(|units| !units.is_empty()) {
                                "No core units played yet."
                            } else {
                                "No units played in loaded replays."
                            };
                            return view! { <p class="panel-muted">{text}</p> }.into_any();
                        }

                        view! {
                            <table aria-labelledby="unit-performance">
                                <thead>
                                    <tr>
                                        <th scope="col">"Unit"</th>
                                        <th scope="col" aria-sort="descending">"Picks"</th>
                                        <th scope="col">"Pick Rate"</th>
                                        <th scope="col">"Win Rate"</th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {rows.into_iter().map(|unit| {
                                        let id = unit.unit_id;
                                        let portrait = format!("art/units/{id}.webp");
                                        view! {
                                            <tr>
                                                <th scope="row">
                                                    {if PatchData::bundled().unit(&id).is_some() {
                                                        view! {
                                                            <button type="button" class="kpi-unit-btn"
                                                                on:click=move |_| on_inspect_unit.run(id.clone())>
                                                                <span class="unit-portrait unit-thumb"><img src=portrait alt="" /></span>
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
                    <h2 class="section-heading" id="specialist-performance">"Specialist Performance"</h2>
                    {move || {
                        let rows = specialists.get();
                        if rows.is_empty() {
                            return view! { <p class="panel-muted">"No starting specialists recorded in loaded replays."</p> }.into_any();
                        }

                        view! {
                            <table aria-labelledby="specialist-performance">
                                <thead>
                                    <tr>
                                        <th scope="col">"Starting Specialist"</th>
                                        <th scope="col" aria-sort="descending">"Picks"</th>
                                        <th scope="col">"Win Rate"</th>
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

                <section class="kpi-card analytics-card" aria-labelledby="outcome-model">
                    <h2 class="section-heading" id="outcome-model">"Surrogate Win-Probability Model"</h2>
                    <p class="panel-muted">
                        "Planned. Once trained on local replays, the model will estimate win probability by round and show how hypothetical decisions could change it."
                    </p>
                </section>
            </div>
        </div>
    }
}

fn percentage(rate: Option<u32>) -> String {
    rate.map_or_else(|| "—".to_owned(), |rate| format!("{rate}%"))
}
