//! Tactical counterplay in the replay drawer.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_analysis::CounterAction;
use tb_domain::MatchSnapshot;

use crate::player_names::PlayerNames;
use crate::viewmodel::{HangarLoadout, build_tactics_vm};

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn TacticsPanel(
    snapshot: StoredValue<MatchSnapshot>,
    player_names: PlayerNames,
    round_index: ReadSignal<usize>,
    own_player_idx: Signal<usize>,
    loadout: Signal<HangarLoadout>,
    on_inspect_unit: Callback<String>,
) -> impl IntoView {
    let inspect_own = RwSignal::new(false);

    let tactics = Memo::new(move |_| {
        let r_idx = round_index.get();
        let own_idx = own_player_idx.get();
        let own_weak = inspect_own.get();
        loadout.with(|loadout| {
            snapshot.with_value(|snap| {
                let round = snap.rounds.get(r_idx)?;
                build_tactics_vm(snap, round, own_idx, own_weak, loadout, |name| {
                    player_names.display(name)
                })
            })
        })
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
                                        let (action_label, upgrade) = match c.action {
                                            CounterAction::Buy => ("BUY", false),
                                            CounterAction::OnBoardTech => ("UPGRADE", true),
                                        };
                                        view! {
                                            <li>
                                                <button
                                                    type="button"
                                                    class="counter-card"
                                                    on:click=move |_| on_inspect_unit.run(id.clone())
                                                >
                                                    <div class="counter-card-head">
                                                        <span class="unit-portrait unit-thumb">
                                                            <img src=format!("art/units/{}.webp", c.unit_id) alt="" />
                                                        </span>
                                                        <strong class="counter-unit-name">{c.unit_name}</strong>
                                                        <span class="counter-action" class:is-upgrade=upgrade>
                                                            {action_label}
                                                        </span>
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

        </div>
    }
}
