//! Mode 1 of the Right Drawer: 3-Stage Counter Loop (`Tactics`) + Collapsible Match Context.

use leptos::prelude::*;
use tb_domain::MatchSnapshot;

use crate::viewmodel::{build_match_context, build_round_changes, build_tactics_vm};

#[component]
pub fn TacticsPanel(
    snapshot: StoredValue<MatchSnapshot>,
    round_index: ReadSignal<usize>,
    own_player_idx: Signal<usize>,
    on_inspect_unit: Callback<String>,
) -> impl IntoView {
    let inspect_own = RwSignal::new(false);
    let context_open = RwSignal::new(false);

    let tactics = Memo::new(move |_| {
        let r_idx = round_index.get();
        let own_idx = own_player_idx.get();
        let own_weak = inspect_own.get();
        snapshot.with_value(|snap| {
            let round = snap.rounds.get(r_idx)?;
            build_tactics_vm(snap, round, own_idx, own_weak)
        })
    });

    let changes = Memo::new(move |_| {
        let r_idx = round_index.get();
        let own_idx = own_player_idx.get();
        snapshot.with_value(|snap| build_round_changes(snap, r_idx, own_idx))
    });

    let context = Memo::new(move |_| {
        let r_idx = round_index.get();
        snapshot.with_value(|snap| build_match_context(snap, r_idx))
    });

    view! {
        <div class="tactics-panel">
            <div class="tactics-focus-toggle" role="group" aria-label="Tactical focus">
                <button
                    type="button"
                    class="focus-pill"
                    aria-pressed=move || (!inspect_own.get()).to_string()
                    on:click=move |_| inspect_own.set(false)
                >"Counter Enemy"</button>
                <button
                    type="button"
                    class="focus-pill"
                    aria-pressed=move || inspect_own.get().to_string()
                    on:click=move |_| inspect_own.set(true)
                >"Own Weaknesses"</button>
            </div>

            // This Round: What changed (new units, upgrades, techs)
            {move || {
                let items = changes.get();
                (!items.is_empty()).then(|| view! {
                    <section class="tactics-section">
                        <h3 class="section-heading">"This Round"</h3>
                        <ul class="threat-chips">
                            {items.into_iter().map(|ch| {
                                let cls = if ch.is_own { "change-chip is-own" } else { "change-chip is-enemy" };
                                view! {
                                    <li class=cls>
                                        <span class="mono">{ch.badge}</span>
                                        <span>{ch.label}</span>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    </section>
                })
            }}

            {move || match tactics.get() {
                None => view! {
                    <p class="panel-muted">
                        "Counter analysis requires a 2-player round with deployed units."
                    </p>
                }.into_any(),
                Some(vm) => view! {
                    // Stage 1: Enemy Threats & Board Tags
                    <section class="tactics-section">
                        <h3 class="section-heading">
                            {if inspect_own.get() {
                                format!("Your Threats ({})", vm.opponent_name)
                            } else {
                                format!("Enemy Threats ({})", vm.opponent_name)
                            }}
                        </h3>
                        {if vm.threats.is_empty() {
                            view! { <p class="panel-muted">"No dominant tech threats detected this round."</p> }.into_any()
                        } else {
                            view! {
                                <ul class="threat-chips">
                                    {vm.threats.into_iter().map(|t| view! {
                                        <li class=format!("threat-chip is-{}", t.severity) title=t.summary>
                                            <span class="threat-dot" aria-hidden="true"></span>
                                            <span>{t.label}</span>
                                        </li>
                                    }).collect_view()}
                                </ul>
                            }.into_any()
                        }}
                    </section>

                    // Stage 2: Best Counters (max 4 scan-friendly cards)
                    <section class="tactics-section">
                        <h3 class="section-heading">"Best Counters"</h3>
                        {if vm.counters.is_empty() {
                            view! { <p class="panel-muted">"No specific counter pivot needed for this board."</p> }.into_any()
                        } else {
                            view! {
                                <ul class="counter-cards">
                                    {vm.counters.into_iter().map(|c| {
                                        let id = c.unit_id.clone();
                                        view! {
                                            <li>
                                                <button
                                                    type="button"
                                                    class="counter-card"
                                                    on:click=move |_| on_inspect_unit.run(id.clone())
                                                >
                                                    <div class="counter-card-head">
                                                        {c.has_art.then(|| view! {
                                                            <span class="unit-portrait unit-thumb">
                                                                <img
                                                                    src=format!("art/units/{}.webp", c.unit_id)
                                                                    alt=""
                                                                />
                                                            </span>
                                                        })}
                                                        <strong class="counter-unit-name">{c.unit_name}</strong>
                                                        {c.suggested_tech.map(|tech| view! {
                                                            <span class="tech-pill">{tech}</span>
                                                        })}
                                                    </div>
                                                    <p class="counter-reason">{c.reason}</p>
                                                </button>
                                            </li>
                                        }
                                    }).collect_view()}
                                </ul>
                            }.into_any()
                        }}
                    </section>

                    // Stage 3: Deduplicated Enemy Pivot Risks
                    {(!vm.pivot_risks.is_empty() || !vm.suppressed_notes.is_empty()).then(|| view! {
                        <section class="tactics-section tactics-risks">
                            <h3 class="section-heading">"Watch Out · Pivot Risks"</h3>
                            <ul class="risk-list">
                                {vm.pivot_risks.into_iter().map(|risk| view! {
                                    <li class="risk-item">{risk}</li>
                                }).collect_view()}
                                {vm.suppressed_notes.into_iter().map(|note| view! {
                                    <li class="risk-item is-suppressed">{note}</li>
                                }).collect_view()}
                            </ul>
                        </section>
                    })}
                }.into_any(),
            }}

            // Stage 4: Collapsible Match Context Footer (Findings + Match Info)
            <section class="tactics-context">
                <button
                    type="button"
                    class="accordion-toggle"
                    aria-expanded=move || context_open.get().to_string()
                    on:click=move |_| context_open.update(|v| *v = !*v)
                >
                    <span class="section-heading">"Match Context & Findings"</span>
                    <span class="accordion-caret mono">{move || if context_open.get() { "−" } else { "+" }}</span>
                </button>
                {move || context_open.get().then(|| {
                    let ctx = context.get();
                    view! {
                        <div class="context-body">
                            <div class="context-meta mono">
                                <span>{format!("{} · {} · {} rounds", ctx.mode, ctx.map_label, ctx.round_count)}</span>
                                <span>{format!("Patch {}", ctx.catalog_version)}</span>
                            </div>
                            {ctx.round_supply_summary.map(|s| view! {
                                <p class="context-supply mono">{s}</p>
                            })}
                            {(!ctx.unit_drops.is_empty()).then(|| view! {
                                <p class="context-supply">{format!("Drops: {}", ctx.unit_drops.join(" · "))}</p>
                            })}
                            {(!ctx.diagnostics.is_empty()).then(|| view! {
                                <ul class="risk-list">
                                    {ctx.diagnostics.into_iter().map(|d| view! {
                                        <li class="risk-item is-suppressed">{d}</li>
                                    }).collect_view()}
                                </ul>
                            })}
                            {if ctx.findings.is_empty() {
                                view! { <p class="panel-muted">"No notable economy or positioning flags."</p> }.into_any()
                            } else {
                                view! {
                                    <ul class="findings-compact">
                                        {ctx.findings.into_iter().map(|f| view! {
                                            <li>
                                                <span class="finding-round mono">{format!("R{}", f.round_number)}</span>
                                                <div>
                                                    <span class="finding-who">{f.player_name}</span>
                                                    " · "
                                                    <span>{f.summary}</span>
                                                    <div class="finding-text">{f.detail}</div>
                                                </div>
                                            </li>
                                        }).collect_view()}
                                    </ul>
                                }.into_any()
                            }}
                        </div>
                    }
                })}
            </section>
        </div>
    }
}
