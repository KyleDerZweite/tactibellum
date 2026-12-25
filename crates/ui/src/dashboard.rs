//! View 1: Main Dashboard (default landing page).
//!
//! Centered max-width 1120px layout with 4-column KPI header and searchable,
//! filterable Match History with rich Match Cards (zero raw filenames or KB sizes).

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;

use crate::components::{EmptyState, PortraitSize, SegmentedFilter, UnitPortrait};
use crate::i18n::{render, translate};
use crate::tr;
use crate::viewmodel::{
    CoreUnitBadge, DashboardKpisVM, MatchOutcome, MatchSummaryVM, ModeFilter, OutcomeFilter,
    QueueFilter, shown_player_name,
};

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
    let mode_filter = RwSignal::new(ModeFilter::All);

    let filtered = Memo::new(move |_| {
        let q = query.with(|s| s.trim().to_lowercase());
        let of = outcome_filter.get();
        let qf = queue_filter.get();
        let mf = mode_filter.get();
        matches.with(|list| {
            list.iter()
                .filter(|m| {
                    let outcome_ok = of.matches(m.outcome, m.is_spectated);
                    let queue_ok = qf.matches(m.is_ranked);
                    let mode_ok = mf.matches(m.mode);
                    let query_ok = q.is_empty()
                        || m.opponent_name.to_lowercase().contains(&q)
                        || m.player_name.to_lowercase().contains(&q)
                        || m.all_player_unit_ids
                            .iter()
                            .any(|(_, name)| name.to_lowercase().contains(&q))
                        || m.all_opponent_unit_ids
                            .iter()
                            .any(|(_, name)| name.to_lowercase().contains(&q));
                    outcome_ok && queue_ok && mode_ok && query_ok
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    let replay_sources = move || {
        view! {
            {on_rescan.map(|rescan| view! {
                <button
                    type="button"
                    class="btn-primary"
                    on:click=move |_| rescan.run(())
                >{tr!("Rescan")}</button>
            })}
            <button
                type="button"
                class="btn-secondary"
                on:click=move |_| on_import_file.run(())
            >{tr!("Import Replay File")}</button>
            <button
                type="button"
                class="btn-secondary"
                on:click=move |_| on_load_demo.run(())
            >{tr!("Load Demo Replay")}</button>
        }
    };

    view! {
        <div class="dashboard-scroll">
            <div class="dashboard-container">
                <section class="kpi-grid" aria-label=tr!("Match statistics")>
                    // KPI 1: Ranked MMR & Progression + compact Total Replays
                    <article class="kpi-card">
                        <header class="kpi-header kpi-header--split">
                            <span class="kpi-label">{tr!("Ranked MMR")}</span>
                            <span class="kpi-sub mono">{move || tr!("{} replays", kpis.get().total_replays)}</span>
                        </header>
                        <div class="kpi-body kpi-body--spark">
                            {move || {
                                let k = kpis.get();
                                let mmr_label = k
                                    .current_ranked_mmr
                                    .map_or_else(|| tr!("n/a").to_owned(), |m| m.to_string());
                                let delta_view = k.ranked_mmr_delta.map(|d| {
                                    let cls = if d > 0 {
                                        "kpi-delta is-up mono"
                                    } else if d < 0 {
                                        "kpi-delta is-down mono"
                                    } else {
                                        "kpi-delta mono"
                                    };
                                    let text = if d > 0 {
                                        tr!("+{} (7d)", d)
                                    } else {
                                        tr!("{} (7d)", d)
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
                                            <span>{tr!("Peak {}", all)}</span>
                                            {week.map(|w| view! { <span>{tr!("7d Peak {}", w)}</span> })}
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
                                            aria-label=tr!("Ranked MMR progression")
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
                            <span class="kpi-label">{tr!("Win / Loss Ratio")}</span>
                        </header>
                        <div class="kpi-body">
                            {move || {
                                let k = kpis.get();
                                let pct = k.win_rate_pct.map_or_else(|| tr!("n/a").to_owned(), |p| format!("{p}%"));
                                let bar_w = k.win_rate_pct.unwrap_or(0);
                                let ranked_pct = k
                                    .ranked_win_rate_pct
                                    .map_or_else(|| tr!("n/a").to_owned(), |p| format!("{p}%"));
                                let casual_pct = k
                                    .casual_win_rate_pct
                                    .map_or_else(|| tr!("n/a").to_owned(), |p| format!("{p}%"));
                                view! {
                                    <div class="kpi-wl-row">
                                        <span class="kpi-value mono">{pct}</span>
                                        <span class="kpi-sub mono">{tr!("{}W – {}L", k.wins, k.losses)}</span>
                                    </div>
                                    <div class="wl-bar" aria-hidden="true">
                                        <div class="wl-bar-win" style=format!("width: {bar_w}%")></div>
                                    </div>
                                    <div class="kpi-queue-split mono">
                                        <span>{tr!("Ranked {} ({}W–{}L)", ranked_pct, k.ranked_wins, k.ranked_losses)}</span>
                                        <span>{tr!("Casual {} ({}W–{}L)", casual_pct, k.casual_wins, k.casual_losses)}</span>
                                    </div>
                                }
                            }}
                        </div>
                    </article>

                    // KPI 3: Unit picks
                    <article class="kpi-card">
                        <header class="kpi-header">
                            <span class="kpi-label">{tr!("Most Played Core Units")}</span>
                        </header>
                        <div class="kpi-body">
                            {move || {
                                let k = kpis.get();
                                let units = k.most_played_units;
                                view! {
                                    {units.is_empty().then(|| view! { <p class="kpi-empty">{tr!("No core units played yet.")}</p> })}
                                    <ul class="kpi-unit-list">
                                        {units.into_iter().map(|u| {
                                            let id = u.unit_id.clone();
                                            let wr = u.win_rate_pct.map_or_else(|| tr!("n/a").to_owned(), |w| tr!("{}% WR", w));
                                            view! {
                                                <li>
                                                    <button
                                                        type="button"
                                                        class="kpi-unit-btn"
                                                        on:click=move |_| on_inspect_unit.run(id.clone())
                                                    >
                                                        <UnitPortrait id=u.unit_id />
                                                        <span class="kpi-unit-name">{u.name}</span>
                                                        <span class="kpi-unit-meta mono">{format!("{}% · {wr}", u.pick_rate_pct)}</span>
                                                    </button>
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                    {(!k.chaff_stats.is_empty()).then(|| view! {
                                        <details class="kpi-chaff">
                                            <summary>{tr!("Chaff (Crawler / Fang) · {}% of matches", k.chaff_pick_rate_pct)}</summary>
                                            <ul class="kpi-unit-list">
                                                {k.chaff_stats.into_iter().map(|u| {
                                                    let win_rate = u.win_rate_pct.map_or_else(|| tr!("n/a").to_owned(), |rate| format!("{rate}%"));
                                                    view! { <li>{tr!("{} · {}% picks · {} WR", u.name, u.pick_rate_pct, win_rate)}</li> }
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
                            <span class="kpi-label">{tr!("Recent Form")}</span>
                        </header>
                        <div class="kpi-body">
                            {move || {
                                let k = kpis.get();
                                let avg = k.avg_rounds.map_or_else(
                                    || tr!("Avg rounds: n/a").to_owned(),
                                    |r| tr!("Avg {} rounds", format!("{r:.1}")),
                                );
                                view! {
                                    <div class="form-strip" aria-label=tr!("Recent match results")>
                                        {if k.recent_form.is_empty() {
                                            view! { <span class="kpi-empty">{tr!("No decided matches yet")}</span> }.into_any()
                                        } else {
                                            k.recent_form.into_iter().map(|o| {
                                                let cls = match o {
                                                    MatchOutcome::Win => "form-block is-win",
                                                    MatchOutcome::Loss => "form-block is-loss",
                                                    _ => "form-block",
                                                };
                                                view! { <span class=cls>{translate(o.short())}</span> }
                                            }).collect_view().into_any()
                                        }}
                                    </div>
                                    <span class="kpi-sub mono">{avg}</span>
                                }
                            }}
                        </div>
                    </article>
                </section>

                <section class="history-section" aria-label=tr!("Match History")>
                    <div class="history-toolbar">
                        <input
                            type="search"
                            class="history-search"
                            placeholder=tr!("Search opponent or unit…")
                            aria-label=tr!("Search matches by opponent or unit")
                            prop:value=move || query.get()
                            on:input=move |ev| query.set(event_target_value(&ev))
                        />
                        <SegmentedFilter
                            label=tr!("Filter by queue")
                            options=QueueFilter::ALL.map(|f| (f, translate(f.label())))
                            selected=queue_filter
                        />
                        <SegmentedFilter
                            label=tr!("Filter by mode")
                            options=ModeFilter::ALL.map(|f| (f, translate(f.label())))
                            selected=mode_filter
                        />
                        <SegmentedFilter
                            label=tr!("Filter by outcome")
                            options=OutcomeFilter::ALL.map(|f| (f, translate(f.label())))
                            selected=outcome_filter
                        />
                    </div>

                    {move || {
                        let list = filtered.get();
                        if list.is_empty() {
                            let has_any = matches.with(|m| !m.is_empty());
                            let state = library_state.get();
                            return match resolve_empty_view(has_any, &state, on_rescan.is_some()) {
                                EmptyViewKind::FilteredOut => view! {
                                    <EmptyState title=tr!("No matches match the current filter.")>
                                        <button
                                            type="button"
                                            class="btn-secondary"
                                            on:click=move |_| {
                                                query.set(String::new());
                                                outcome_filter.set(OutcomeFilter::All);
                                                queue_filter.set(QueueFilter::All);
                                                mode_filter.set(ModeFilter::All);
                                            }
                                        >{tr!("Reset Filters")}</button>
                                    </EmptyState>
                                }.into_any(),
                                EmptyViewKind::Loading => view! {
                                    <EmptyState
                                        role="status"
                                        title=tr!("Scanning Replays…")
                                        copy=tr!("Looking for your Mechabellum install and local replay files.")
                                    />
                                }.into_any(),
                                EmptyViewKind::Error(message) => view! {
                                    <EmptyState role="alert" title=tr!("Could Not Load Replays") copy=message>
                                        {replay_sources()}
                                    </EmptyState>
                                }.into_any(),
                                EmptyViewKind::EmptyDesktop => view! {
                                    <EmptyState
                                        title=tr!("No Replays Found")
                                        copy=tr!("No local Mechabellum replays were found yet. Rescan after playing a match, import a replay file, or load the bundled demo.")
                                    >
                                        {replay_sources()}
                                    </EmptyState>
                                }.into_any(),
                                EmptyViewKind::EmptyWeb => view! {
                                    <EmptyState
                                        title=tr!("No Replays Loaded")
                                        copy=tr!("Import a local Mechabellum replay file or load the bundled demo match to inspect rounds, board positions, and counters.")
                                    >
                                        <button
                                            type="button"
                                            class="btn-primary"
                                            on:click=move |_| on_load_demo.run(())
                                        >{tr!("Load Demo Replay")}</button>
                                        <button
                                            type="button"
                                            class="btn-secondary"
                                            on:click=move |_| on_import_file.run(())
                                        >{tr!("Import Replay File")}</button>
                                    </EmptyState>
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
                                        MatchOutcome::Unknown => "match-card is-spectate",
                                        _ => "match-card",
                                    };
                                    let badge_cls = match m.outcome {
                                        MatchOutcome::Win => "outcome-badge is-win",
                                        MatchOutcome::Loss => "outcome-badge is-loss",
                                        MatchOutcome::Unknown => "outcome-badge is-spectate",
                                        _ => "outcome-badge",
                                    };
                                    let rounds_txt = m.rounds_count.map_or_else(
                                        || translate(&m.mode_label).to_owned(),
                                        |r| tr!("{} Rounds", r),
                                    );
                                    let hp_txt = match (m.player_end_hp, m.opponent_end_hp) {
                                        (Some(p), Some(o)) => Some(tr!("{} vs {} HP", p, o)),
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
                                                    <span class=badge_cls>{translate(m.badge())}</span>
                                                    <div class="match-names">
                                                        <strong class="match-opponent">{tr!("vs. {}", shown_player_name(&m.opponent_name))}</strong>
                                                        {m.opponent_mmr.map(|mmr| view! { <span class="mono player-mmr">{format!("{mmr} MMR")}</span> })}
                                                        {m.player_mmr.map(|mmr| view! { <span class="mono player-mmr">{format!("{} · {mmr} MMR", shown_player_name(&m.player_name))}</span> })}
                                                        <span class="match-tags mono">
                                                            {match m.is_ranked {
                                                                Some(true) => tr!("Ranked"),
                                                                Some(false) => tr!("Casual"),
                                                                None => tr!("Unknown queue"),
                                                            }}
                                                            " · "
                                                            {translate(&m.mode_label).to_owned()}
                                                        </span>
                                                        <span class="match-date" title=render(&m.played_tooltip)>{render(&m.played_label)}</span>
                                                    </div>
                                                </div>
                                                <div class="match-col-comps">
                                                    {(!m.player_core_units.is_empty()).then(|| view! {
                                                        <div class="comp-row">
                                                            {m.player_core_units.into_iter().map(comp_chip).collect_view()}
                                                            <span class="comp-vs">{tr!("vs")}</span>
                                                            {m.opponent_core_units.into_iter().map(comp_chip).collect_view()}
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

fn comp_chip(unit: CoreUnitBadge) -> impl IntoView {
    let title = tr!("{} (L{})", &unit.name, unit.max_level);
    view! {
        <span class="comp-chip" title=title>
            <UnitPortrait id=unit.unit_id size=PortraitSize::Parent alt=unit.name />
            <span class="comp-lvl mono">{tr!("L{}", unit.max_level)}</span>
        </span>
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
