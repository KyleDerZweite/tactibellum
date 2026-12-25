//! Round activity and match context in the replay drawer.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_domain::MatchSnapshot;

use crate::player_names::PlayerNames;
use crate::tr;
use crate::viewmodel::{UnitKindKey, build_match_context, build_round_changes};

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn ActivityPanel(
    snapshot: StoredValue<MatchSnapshot>,
    player_names: PlayerNames,
    round_index: ReadSignal<usize>,
    own_player_idx: Signal<usize>,
    #[prop(default = None)] highlighted_unit: Option<RwSignal<Option<UnitKindKey>>>,
) -> impl IntoView {
    let context_open = RwSignal::new(false);
    let changes = Memo::new(move |_| {
        let index = round_index.get();
        let own = own_player_idx.get();
        snapshot.with_value(|snap| {
            build_round_changes(snap, index, own, |name| player_names.display(name))
        })
    });
    let context = Memo::new(move |_| {
        let index = round_index.get();
        snapshot
            .with_value(|snap| build_match_context(snap, index, |name| player_names.display(name)))
    });

    view! {
        <div class="activity-panel">
            {move || changes.get().into_iter().map(|player| view! {
                <section class="activity-player">
                    <h3 class="section-heading">{player.heading}</h3>
                    {if player.entries.is_empty() {
                        view! { <p class="panel-muted">{tr!("No recorded activity.")}</p> }.into_any()
                    } else {
                        view! {
                            <ul class="activity-list">
                                {player.entries.into_iter().map(|entry| {
                                    let content = view! {
                                        <span class="mono" aria-label=entry.kind>{entry.badge}</span>
                                        <span>{entry.label}</span>
                                    };
                                    let row = if let (Some(key), Some(highlighted)) =
                                        (entry.unit_key, highlighted_unit)
                                    {
                                        let pressed_key = key.clone();
                                        view! {
                                            <button
                                                type="button"
                                                class="activity-unit"
                                                aria-pressed=move || highlighted.with(|value| {
                                                    value.as_ref() == Some(&pressed_key)
                                                }).to_string()
                                                on:click=move |_| highlighted.update(|value| {
                                                    *value = (value.as_ref() != Some(&key)).then(|| key.clone());
                                                })
                                            >{content}</button>
                                        }.into_any()
                                    } else {
                                        content.into_any()
                                    };
                                    view! { <li>{row}</li> }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                </section>
            }).collect_view()}
            <section class="activity-context">
                <button
                    type="button"
                    class="accordion-toggle"
                    aria-expanded=move || context_open.get().to_string()
                    on:click=move |_| context_open.update(|v| *v = !*v)
                >
                    <span class="section-heading">{tr!("Match Context & Findings")}</span>
                    <span class="accordion-caret mono">{move || if context_open.get() { "−" } else { "+" }}</span>
                </button>
                {move || context_open.get().then(|| {
                    let ctx = context.get();
                    view! {
                        <div class="context-body">
                            <div class="context-meta mono">
                                <span>{tr!("{} · {} · {} rounds", ctx.mode, ctx.map_label, ctx.round_count)}</span>
                                <span>{tr!("Build {}", ctx.game_version)}</span>
                            </div>
                            {ctx.round_supply_summary.map(|s| view! {
                                <p class="context-supply mono">{s}</p>
                            })}
                            {(!ctx.diagnostics.is_empty()).then(|| view! {
                                <ul class="risk-list">
                                    {ctx.diagnostics.into_iter().map(|d| view! {
                                        <li class="risk-item is-suppressed">{d}</li>
                                    }).collect_view()}
                                </ul>
                            })}
                            {if ctx.findings.is_empty() {
                                view! { <p class="panel-muted">{tr!("No notable economy or positioning flags.")}</p> }.into_any()
                            } else {
                                view! {
                                    <ul class="findings-compact">
                                        {ctx.findings.into_iter().map(|f| view! {
                                            <li>
                                                <span class="finding-round mono">{tr!("R{}", f.round_number)}</span>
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
