//! View 1: Main Dashboard (default landing page).
//!
//! Centered max-width 1120px layout with 4-column KPI header and searchable,
//! filterable Match History with rich Match Cards (zero raw filenames or KB sizes).

use leptos::prelude::*;
use tb_domain::PatchData;

use crate::viewmodel::{DashboardKpisVM, MatchOutcome, MatchSummaryVM, QueueFilter};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutcomeFilter {
    All,
    Wins,
    Losses,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DashboardLibraryState {
    #[default]
    Ready,
    Loading,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EmptyViewKind {
    FilteredOut,
    Loading,
    Error(String),
    EmptyDesktop,
    EmptyWeb,
}

fn resolve_empty_view(
    has_any_matches: bool,
    library_state: &DashboardLibraryState,
    has_rescan: bool,
) -> EmptyViewKind {
    if has_any_matches {
        return EmptyViewKind::FilteredOut;
    }
    match library_state {
        DashboardLibraryState::Loading => EmptyViewKind::Loading,
        DashboardLibraryState::Error(msg) => EmptyViewKind::Error(msg.clone()),
        DashboardLibraryState::Ready if has_rescan => EmptyViewKind::EmptyDesktop,
        DashboardLibraryState::Ready => EmptyViewKind::EmptyWeb,
    }
}

#[component]
pub fn DashboardView(
    matches: Signal<Vec<MatchSummaryVM>>,
    kpis: Signal<DashboardKpisVM>,
    on_open_match: Callback<String>,
    on_inspect_unit: Callback<String>,
    on_load_demo: Callback<()>,
    on_import_file: Callback<()>,
    library_state: Signal<DashboardLibraryState>,
    on_rescan: Option<Callback<()>>,
) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let outcome_filter = RwSignal::new(OutcomeFilter::All);
    let queue_filter = RwSignal::new(QueueFilter::All);
    let unit_filter = RwSignal::new(String::new());

    let all_units: Vec<(String, String)> = {
        let mut units: Vec<_> = PatchData::bundled()
            .units
            .values()
            .map(|u| (u.id.clone(), u.name.clone()))
            .collect();
        units.sort_by(|a, b| a.1.cmp(&b.1));
        units
    };

    let filtered = Memo::new(move |_| {
        let q = query.with(|s| s.trim().to_lowercase());
        let of = outcome_filter.get();
        let qf = queue_filter.get();
        let uf = unit_filter.get();
        matches.with(|list| {
            list.iter()
                .filter(|m| {
                    let outcome_ok = match of {
                        OutcomeFilter::All => true,
                        OutcomeFilter::Wins => m.outcome == MatchOutcome::Win,
                        OutcomeFilter::Losses => m.outcome == MatchOutcome::Loss,
                    };
                    let queue_ok = qf.matches(m.is_ranked);
                    let unit_ok = uf.is_empty()
                        || m.all_player_unit_ids.iter().any(|(id, _)| id == &uf)
                        || m.all_opponent_unit_ids.iter().any(|(id, _)| id == &uf);
                    let query_ok = q.is_empty()
                        || m.opponent_name.to_lowercase().contains(&q)
                        || m.player_name.to_lowercase().contains(&q)
                        || m.all_player_unit_ids
                            .iter()
                            .any(|(_, name)| name.to_lowercase().contains(&q))
                        || m.all_opponent_unit_ids
                            .iter()
                            .any(|(_, name)| name.to_lowercase().contains(&q));
                    outcome_ok && queue_ok && unit_ok && query_ok
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    view! {
        <div class="dashboard-scroll">
            <div class="dashboard-container">
                <section class="kpi-grid" aria-label="Match statistics">
                    // KPI 1: Ranked MMR & Progression + compact Total Replays
                    <article class="kpi-card">
                        <header class="kpi-header kpi-header--split">
                            <span class="kpi-label">"Ranked MMR"</span>
                            <span class="kpi-sub mono">{move || format!("{} replays", kpis.get().total_replays)}</span>
                        </header>
                        <div class="kpi-body kpi-body--spark">
                            {move || {
                                let k = kpis.get();
                                let mmr_label = k
                                    .current_ranked_mmr
                                    .map_or_else(|| "n/a".to_owned(), |m| m.to_string());
                                let delta_view = k.ranked_mmr_delta.map(|d| {
                                    let cls = if d > 0 {
                                        "kpi-delta is-up mono"
                                    } else if d < 0 {
                                        "kpi-delta is-down mono"
                                    } else {
                                        "kpi-delta mono"
                                    };
                                    let text = if d > 0 {
                                        format!("+{d} (7d)")
                                    } else {
                                        format!("{d} (7d)")
                                    };
                                    view! { <span class=cls>{text}</span> }
                                });
                                let pts = k.ranked_mmr_progression;
                                let poly = if pts.len() >= 2 {
                                    let min = pts.iter().copied().min().unwrap_or(0);
                                    let max = pts.iter().copied().max().unwrap_or(min + 1);
                                    let span = (max - min).max(1) as f64;
                                    let step = 100.0 / ((pts.len() - 1) as f64);
                                    Some(
                                        pts.iter()
                                            .enumerate()
                                            .map(|(i, v)| {
                                                let x = i as f64 * step;
                                                let y = 24.0 - ((*v - min) as f64 / span) * 20.0;
                                                format!("{x:.1},{y:.1}")
                                            })
                                            .collect::<Vec<_>>()
                                            .join(" "),
                                    )
                                } else {
                                    None
                                };
                                let peaks_view = k.peak_ranked_mmr.map(|all| {
                                    let week = k.peak_ranked_mmr_7d;
                                    view! {
                                        <div class="kpi-mmr-peaks mono">
                                            <span>{format!("Peak {all}")}</span>
                                            {week.map(|w| view! { <span>{format!("7d Peak {w}")}</span> })}
                                        </div>
                                    }
                                });
                                view! {
                                    <div class="kpi-mmr-value">
                                        <span class="kpi-value mono">{mmr_label}</span>
                                        {delta_view}
                                    </div>
                                    {poly.map(|points| view! {
                                        <svg
                                            class="kpi-sparkline"
                                            viewBox="0 0 100 28"
                                            preserveAspectRatio="none"
                                            aria-label="Ranked MMR progression"
                                        >
                                            <polyline
                                                points=points
                                                fill="none"
                                                stroke="var(--accent-brass)"
                                                stroke-width="2"
                                                vector-effect="non-scaling-stroke"
                                            />
                                        </svg>
                                    })}
                                    {peaks_view}
                                }
                            }}
                        </div>
                    </article>

                    // KPI 2: Win / Loss Ratio (with Ranked vs Casual split)
                    <article class="kpi-card">
                        <header class="kpi-header">
                            <span class="kpi-label">"Win / Loss Ratio"</span>
                        </header>
                        <div class="kpi-body">
                            {move || {
                                let k = kpis.get();
                                let pct = k.win_rate_pct.map_or_else(|| "n/a".to_owned(), |p| format!("{p}%"));
                                let bar_w = k.win_rate_pct.unwrap_or(0);
                                let ranked_pct = k
                                    .ranked_win_rate_pct
                                    .map_or_else(|| "n/a".to_owned(), |p| format!("{p}%"));
                                let casual_pct = k
                                    .casual_win_rate_pct
                                    .map_or_else(|| "n/a".to_owned(), |p| format!("{p}%"));
                                view! {
                                    <div class="kpi-wl-row">
                                        <span class="kpi-value mono">{pct}</span>
                                        <span class="kpi-sub mono">{format!("{}W – {}L", k.wins, k.losses)}</span>
                                    </div>
                                    <div class="wl-bar" aria-hidden="true">
                                        <div class="wl-bar-win" style=format!("width: {bar_w}%")></div>
                                    </div>
                                    <div class="kpi-queue-split mono">
                                        <span>{format!("Ranked {ranked_pct} ({}W–{}L)", k.ranked_wins, k.ranked_losses)}</span>
                                        <span>{format!("Casual {casual_pct} ({}W–{}L)", k.casual_wins, k.casual_losses)}</span>
                                    </div>
                                }
                            }}
                        </div>
                    </article>

                    // KPI 3: Unit picks
                    <article class="kpi-card">
                        <header class="kpi-header">
                            <span class="kpi-label">"Most Played Core Units"</span>
                        </header>
                        <div class="kpi-body">
                            {move || {
                                let k = kpis.get();
                                let units = k.most_played_units;
                                view! {
                                    {units.is_empty().then(|| view! { <p class="kpi-empty">"No core units played yet."</p> })}
                                    <ul class="kpi-unit-list">
                                        {units.into_iter().map(|u| {
                                            let id = u.unit_id.clone();
                                            let wr = u.win_rate_pct.map_or_else(|| "n/a".to_owned(), |w| format!("{w}% WR"));
                                            view! {
                                                <li>
                                                    <button
                                                        type="button"
                                                        class="kpi-unit-btn"
                                                        on:click=move |_| on_inspect_unit.run(id.clone())
                                                    >
                                                        <span class="unit-portrait unit-thumb">
                                                            <img
                                                                src=format!("art/units/{}.webp", u.unit_id)
                                                                alt=""
                                                            />
                                                        </span>
                                                        <span class="kpi-unit-name">{u.name}</span>
                                                        <span class="kpi-unit-meta mono">{format!("{}% · {wr}", u.pick_rate_pct)}</span>
                                                    </button>
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                    {(!k.chaff_stats.is_empty()).then(|| view! {
                                        <details class="kpi-chaff">
                                            <summary>{format!("Chaff (Crawler / Fang) · {}% of matches", k.chaff_pick_rate_pct)}</summary>
                                            <ul class="kpi-unit-list">
                                                {k.chaff_stats.into_iter().map(|u| {
                                                    let win_rate = u.win_rate_pct.map_or_else(|| "n/a".to_owned(), |rate| format!("{rate}%"));
                                                    view! { <li>{format!("{} · {}% picks · {win_rate} WR", u.name, u.pick_rate_pct)}</li> }
                                                }).collect_view()}
                                            </ul>
                                        </details>
                                    })}
                                }.into_any()
                            }}
                        </div>
                    </article>

                    // KPI 4: Recent Form & Avg Rounds
                    <article class="kpi-card">
                        <header class="kpi-header">
                            <span class="kpi-label">"Recent Form"</span>
                        </header>
                        <div class="kpi-body">
                            {move || {
                                let k = kpis.get();
                                let avg = k.avg_rounds.map_or_else(
                                    || "Avg rounds: n/a".to_owned(),
                                    |r| format!("Avg {r:.1} rounds"),
                                );
                                view! {
                                    <div class="form-strip" aria-label="Recent match results">
                                        {if k.recent_form.is_empty() {
                                            view! { <span class="kpi-empty">"No decided matches yet"</span> }.into_any()
                                        } else {
                                            k.recent_form.into_iter().map(|o| {
                                                let cls = match o {
                                                    MatchOutcome::Win => "form-block is-win",
                                                    MatchOutcome::Loss => "form-block is-loss",
                                                    _ => "form-block",
                                                };
                                                view! { <span class=cls>{o.short()}</span> }
                                            }).collect_view().into_any()
                                        }}
                                    </div>
                                    <span class="kpi-sub mono">{avg}</span>
                                }
                            }}
                        </div>
                    </article>
                </section>

                <section class="history-section" aria-label="Match History">
                    <div class="history-toolbar">
                        <input
                            type="search"
                            class="history-search"
                            placeholder="Search opponent or unit…"
                            aria-label="Search matches by opponent or unit"
                            prop:value=move || query.get()
                            on:input=move |ev| query.set(event_target_value(&ev))
                        />
                        <div class="filter-chips" role="group" aria-label="Filter by queue">
                            {[
                                (QueueFilter::All, "All Queues"),
                                (QueueFilter::Ranked, "Ranked"),
                                (QueueFilter::Casual, "Casual"),
                            ].into_iter().map(|(f, label)| {
                                view! {
                                    <button
                                        type="button"
                                        class="filter-chip"
                                        aria-pressed=move || (queue_filter.get() == f).to_string()
                                        on:click=move |_| queue_filter.set(f)
                                    >{label}</button>
                                }
                            }).collect_view()}
                        </div>
                        <div class="filter-chips" role="group" aria-label="Filter by outcome">
                            {[
                                (OutcomeFilter::All, "All"),
                                (OutcomeFilter::Wins, "Wins"),
                                (OutcomeFilter::Losses, "Losses"),
                            ].into_iter().map(|(f, label)| {
                                view! {
                                    <button
                                        type="button"
                                        class="filter-chip"
                                        aria-pressed=move || (outcome_filter.get() == f).to_string()
                                        on:click=move |_| outcome_filter.set(f)
                                    >{label}</button>
                                }
                            }).collect_view()}
                        </div>
                        <select
                            class="unit-filter-select"
                            aria-label="Filter by unit"
                            prop:value=move || unit_filter.get()
                            on:change=move |ev| unit_filter.set(event_target_value(&ev))
                        >
                            <option value="">"All Units"</option>
                            {all_units.into_iter().map(|(id, name)| {
                                view! { <option value=id>{name}</option> }
                            }).collect_view()}
                        </select>
                        {on_rescan.map(|rescan| {
                            let is_loading = move || library_state.get() == DashboardLibraryState::Loading;
                            view! {
                                <button
                                    type="button"
                                    class="btn-secondary"
                                    disabled=is_loading
                                    on:click=move |_| rescan.run(())
                                >
                                    {move || if is_loading() { "Scanning…" } else { "Rescan" }}
                                </button>
                            }
                        })}
                    </div>

                    {move || {
                        let list = filtered.get();
                        if list.is_empty() {
                            let has_any = matches.with(|m| !m.is_empty());
                            let state = library_state.get();
                            return match resolve_empty_view(has_any, &state, on_rescan.is_some()) {
                                EmptyViewKind::FilteredOut => view! {
                                    <div class="empty-state">
                                        <p class="empty-title">"No matches match the current filter."</p>
                                        <button
                                            type="button"
                                            class="btn-secondary"
                                            on:click=move |_| {
                                                query.set(String::new());
                                                outcome_filter.set(OutcomeFilter::All);
                                                queue_filter.set(QueueFilter::All);
                                                unit_filter.set(String::new());
                                            }
                                        >"Reset Filters"</button>
                                    </div>
                                }.into_any(),
                                EmptyViewKind::Loading => view! {
                                    <div class="empty-state" role="status" aria-live="polite">
                                        <h2 class="empty-title">"Scanning Replays…"</h2>
                                        <p class="empty-copy">
                                            "Looking for your Mechabellum install and local replay files."
                                        </p>
                                    </div>
                                }.into_any(),
                                EmptyViewKind::Error(message) => view! {
                                    <div class="empty-state" role="alert">
                                        <h2 class="empty-title">"Could Not Load Replays"</h2>
                                        <p class="empty-copy">{message}</p>
                                        <div class="empty-actions">
                                            {on_rescan.map(|rescan| view! {
                                                <button
                                                    type="button"
                                                    class="btn-primary"
                                                    on:click=move |_| rescan.run(())
                                                >"Rescan"</button>
                                            })}
                                            <button
                                                type="button"
                                                class="btn-secondary"
                                                on:click=move |_| on_import_file.run(())
                                            >"Import Replay File"</button>
                                            <button
                                                type="button"
                                                class="btn-secondary"
                                                on:click=move |_| on_load_demo.run(())
                                            >"Load Demo Replay"</button>
                                        </div>
                                    </div>
                                }.into_any(),
                                EmptyViewKind::EmptyDesktop => view! {
                                    <div class="empty-state">
                                        <h2 class="empty-title">"No Replays Found"</h2>
                                        <p class="empty-copy">
                                            "No local Mechabellum replays were found yet. Rescan after playing a match, import a replay file, or load the bundled demo."
                                        </p>
                                        <div class="empty-actions">
                                            {on_rescan.map(|rescan| view! {
                                                <button
                                                    type="button"
                                                    class="btn-primary"
                                                    on:click=move |_| rescan.run(())
                                                >"Rescan"</button>
                                            })}
                                            <button
                                                type="button"
                                                class="btn-secondary"
                                                on:click=move |_| on_import_file.run(())
                                            >"Import Replay File"</button>
                                            <button
                                                type="button"
                                                class="btn-secondary"
                                                on:click=move |_| on_load_demo.run(())
                                            >"Load Demo Replay"</button>
                                        </div>
                                    </div>
                                }.into_any(),
                                EmptyViewKind::EmptyWeb => view! {
                                    <div class="empty-state">
                                        <h2 class="empty-title">"No Replays Loaded"</h2>
                                        <p class="empty-copy">
                                            "Import a local Mechabellum replay file or load the bundled demo match to inspect rounds, board positions, and counters."
                                        </p>
                                        <div class="empty-actions">
                                            <button
                                                type="button"
                                                class="btn-primary"
                                                on:click=move |_| on_load_demo.run(())
                                            >"Load Demo Replay"</button>
                                            <button
                                                type="button"
                                                class="btn-secondary"
                                                on:click=move |_| on_import_file.run(())
                                            >"Import Replay File"</button>
                                        </div>
                                    </div>
                                }.into_any(),
                            };
                        }

                        view! {
                            <ul class="match-list">
                                {list.into_iter().map(|m| {
                                    let key = m.key.clone();
                                    let stripe = match m.outcome {
                                        MatchOutcome::Win => "match-card is-win",
                                        MatchOutcome::Loss => "match-card is-loss",
                                        _ => "match-card",
                                    };
                                    let badge_cls = match m.outcome {
                                        MatchOutcome::Win => "outcome-badge is-win",
                                        MatchOutcome::Loss => "outcome-badge is-loss",
                                        _ => "outcome-badge",
                                    };
                                    let rounds_txt = m.rounds_count.map_or_else(
                                        || m.mode_label.clone(),
                                        |r| format!("{r} Rounds"),
                                    );
                                    let hp_txt = match (m.player_end_hp, m.opponent_end_hp) {
                                        (Some(p), Some(o)) => Some(format!("{p} vs {o} HP")),
                                        _ => None,
                                    };
                                    view! {
                                        <li>
                                            <button
                                                type="button"
                                                class=stripe
                                                on:click=move |_| on_open_match.run(key.clone())
                                            >
                                                <div class="match-col-matchup">
                                                    <span class=badge_cls>{m.outcome.badge()}</span>
                                                    <div class="match-names">
                                                        <strong class="match-opponent">{format!("vs. {}", m.opponent_name)}</strong>
                                                        {m.opponent_mmr.map(|mmr| view! { <span class="mono player-mmr">{format!("{mmr} MMR")}</span> })}
                                                        {m.player_mmr.map(|mmr| view! { <span class="mono player-mmr">{format!("{} · {mmr} MMR", m.player_name)}</span> })}
                                                        <span class="match-date" title=m.played_tooltip>{m.played_label}</span>
                                                    </div>
                                                </div>
                                                <div class="match-col-comps">
                                                    {(!m.player_core_units.is_empty()).then(|| view! {
                                                        <div class="comp-row">
                                                            {m.player_core_units.into_iter().map(|u| {
                                                                let title = format!("{} (L{})", u.name, u.max_level);
                                                                view! {
                                                                    <span class="comp-chip" title=title>
                                                                        <span class="unit-portrait">
                                                                            <img src=format!("art/units/{}.webp", u.unit_id) alt=u.name />
                                                                        </span>
                                                                        <span class="comp-lvl mono">{format!("L{}", u.max_level)}</span>
                                                                    </span>
                                                                }
                                                            }).collect_view()}
                                                            <span class="comp-vs">"vs"</span>
                                                            {m.opponent_core_units.into_iter().map(|u| {
                                                                let title = format!("{} (L{})", u.name, u.max_level);
                                                                view! {
                                                                    <span class="comp-chip" title=title>
                                                                        <span class="unit-portrait">
                                                                            <img src=format!("art/units/{}.webp", u.unit_id) alt=u.name />
                                                                        </span>
                                                                        <span class="comp-lvl mono">{format!("L{}", u.max_level)}</span>
                                                                    </span>
                                                                }
                                                            }).collect_view()}
                                                        </div>
                                                    })}
                                                </div>
                                                <div class="match-col-metrics mono">
                                                    <span class="match-rounds">{rounds_txt}</span>
                                                    {hp_txt.map(|hp| view! { <span class="match-hp">{hp}</span> })}
                                                </div>
                                            </button>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                </section>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_empty_view_distinguishes_loading_error_and_empty_states() {
        assert_eq!(
            resolve_empty_view(false, &DashboardLibraryState::Loading, true),
            EmptyViewKind::Loading
        );
        assert_eq!(
            resolve_empty_view(
                false,
                &DashboardLibraryState::Error("Timed out.".to_owned()),
                true,
            ),
            EmptyViewKind::Error("Timed out.".to_owned())
        );
        assert_eq!(
            resolve_empty_view(false, &DashboardLibraryState::Ready, true),
            EmptyViewKind::EmptyDesktop
        );
        assert_eq!(
            resolve_empty_view(false, &DashboardLibraryState::Ready, false),
            EmptyViewKind::EmptyWeb
        );
        assert_eq!(
            resolve_empty_view(true, &DashboardLibraryState::Loading, true),
            EmptyViewKind::FilteredOut
        );
    }
}
