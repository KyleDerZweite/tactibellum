//! Tactical counterplay in the replay drawer.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_analysis::CounterAction;
use tb_domain::MatchSnapshot;

use crate::components::{SegmentedFilter, SegmentedLook, UnitPortrait};
use crate::i18n::{render, translate};
use crate::player_names::PlayerNames;
use crate::tr;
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
            <SegmentedFilter
                label=tr!("Tactical focus")
                options=[(false, tr!("Counter Enemy")), (true, tr!("Own Weaknesses"))]
                selected=inspect_own
                look=SegmentedLook::Switch
            />

            {move || match tactics.get() {
                None => view! {
                    <p class="panel-muted">
                        {tr!("Counter analysis requires a 2-player round with deployed units.")}
                    </p>
                }.into_any(),
                Some(vm) => view! {
                    // Stage 1: Enemy Threats & Board Tags
                    <section class="tactics-section">
                        <h3 class="section-heading">
                            {if inspect_own.get() {
                                tr!("Your Threats ({})", vm.opponent_name)
                            } else {
                                tr!("Enemy Threats ({})", vm.opponent_name)
                            }}
                        </h3>
                        {if vm.threats.is_empty() {
                            view! { <p class="panel-muted">{tr!("No dominant tech threats detected this round.")}</p> }.into_any()
                        } else {
                            view! {
                                <ul class="threat-chips">
                                    {vm.threats.into_iter().map(|t| view! {
                                        <li class=format!("threat-chip is-{}", t.severity) title=translate(t.summary)>
                                            <span class="threat-dot" aria-hidden="true"></span>
                                            <span>{translate(t.label)}</span>
                                        </li>
                                    }).collect_view()}
                                </ul>
                            }.into_any()
                        }}
                    </section>

                    // Stage 2: Best Counters (max 4 scan-friendly cards)
                    <section class="tactics-section">
                        <h3 class="section-heading">{tr!("Best Counters")}</h3>
                        {if vm.counters.is_empty() {
                            view! { <p class="panel-muted">{tr!("No specific counter pivot needed for this board.")}</p> }.into_any()
                        } else {
                            view! {
                                <ul class="counter-cards">
                                    {vm.counters.into_iter().map(|c| {
                                        let id = c.unit_id.clone();
                                        let (action_label, upgrade) = match c.action {
                                            CounterAction::Buy => (tr!("BUY"), false),
                                            CounterAction::OnBoardTech => (tr!("UPGRADE"), true),
                                        };
                                        view! {
                                            <li>
                                                <button
                                                    type="button"
                                                    class="counter-card"
                                                    on:click=move |_| on_inspect_unit.run(id.clone())
                                                >
                                                    <div class="counter-card-head">
                                                        <UnitPortrait id=c.unit_id />
                                                        <strong class="counter-unit-name">{c.unit_name}</strong>
                                                        <span class="counter-action" class:is-upgrade=upgrade>
                                                            {action_label}
                                                        </span>
                                                        {c.suggested_tech.map(|tech| view! {
                                                            <span class="tech-pill">{tech}</span>
                                                        })}
                                                    </div>
                                                    <p class="counter-reason">{render(&c.reason)}</p>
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
                            <h3 class="section-heading">{tr!("Watch Out · Pivot Risks")}</h3>
                            <ul class="risk-list">
                                {vm.pivot_risks.into_iter().map(|risk| view! {
                                    <li class="risk-item">{render(&risk)}</li>
                                }).collect_view()}
                                {vm.suppressed_notes.into_iter().map(|note| view! {
                                    <li class="risk-item is-suppressed">{render(&note)}</li>
                                }).collect_view()}
                            </ul>
                        </section>
                    })}
                }.into_any(),
            }}

        </div>
    }
}
