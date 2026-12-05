//! Performance across the player's loaded replays.

use leptos::prelude::*;
use tb_analysis::{SurrogateEval, SurrogateModel};
use tb_domain::PatchData;

use crate::viewmodel::{MatchSummaryVM, compute_specialist_stats, compute_unit_stats, is_chaff};

#[component]
pub fn AnalyticsView(
    matches: Signal<Vec<MatchSummaryVM>>,
    surrogate: Signal<(SurrogateModel, SurrogateEval)>,
    on_inspect_unit: Callback<String>,
) -> impl IntoView {
    let show_chaff = RwSignal::new(true);
    let units = Memo::new(move |_| matches.with(|list| compute_unit_stats(list)));
    let specialists = Memo::new(move |_| matches.with(|list| compute_specialist_stats(list)));

    view! {
        <div class="dashboard-scroll">
            <div class="analytics-container">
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

                <section class="kpi-card analytics-card analytics-model" aria-labelledby="outcome-model">
                    <h2 class="section-heading" id="outcome-model">"Surrogate Win-Probability Model"</h2>
                    {move || surrogate.with(|(model, eval)| {
                        let mut weights = model.feature_weights().collect::<Vec<_>>();
                        weights.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
                        let checkpoint = model.checkpoint();
                        let status = match eval.n_matches {
                            0 => "Bundled Baseline".to_owned(),
                            1 => "Baseline + 1 local match".to_owned(),
                            n => format!("Baseline + {n} local matches"),
                        };
                        let cv_label = if eval.n_matches == 0 { "Bundled training CV" } else { "Local replay CV from fixed seed" };
                        view! {
                            <p>{status}</p>
                            <p class="mono">{format!("{} training matches · {} rounds", checkpoint.trained_matches, checkpoint.trained_rounds)}</p>
                            {checkpoint.cv_accuracy.zip(checkpoint.cv_brier).map_or_else(
                                || view! { <p class="panel-muted">"Held-out match CV requires at least two training matches."</p> }.into_any(),
                                |(accuracy, brier)| view! {
                                    <p class="mono">{format!("{cv_label} · Accuracy {:.1}% · Brier {:.3}", accuracy * 100.0, brier)}</p>
                                }.into_any(),
                            )}
                            <table aria-label="Top model weights">
                                <thead>
                                    <tr><th scope="col">"Feature"</th><th scope="col">"Weight"</th></tr>
                                </thead>
                                <tbody>
                                    {weights.into_iter().take(3).map(|(feature, weight)| view! {
                                        <tr><th scope="row">{feature}</th><td class="mono">{format!("{weight:+.2}")}</td></tr>
                                    }).collect_view()}
                                </tbody>
                            </table>
                        }
                    })}
                </section>
            </div>
        </div>
    }
}

fn percentage(rate: Option<u32>) -> String {
    rate.map_or_else(|| "—".to_owned(), |rate| format!("{rate}%"))
}
