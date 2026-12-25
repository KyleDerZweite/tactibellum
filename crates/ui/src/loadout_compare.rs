//! Armory: the saved loadout against the techs equipped in the game.

use leptos::ev;
use leptos::html;
#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_domain::PatchData;
use tb_domain::live::LiveHangar;

use crate::components::UnitChip;
use crate::loadout_checklist::{LoadoutChecklist, LoadoutChecklistEntry};
use crate::tr;
use crate::viewmodel::{
    HangarLoadout, LoadoutTakeover, UnitComparisonVM, compare_loadouts, take_over_loadout,
};

/// What the desktop app reads from the game log. The web app has none.
#[derive(Debug, Clone, Copy)]
pub struct GameLoadout {
    pub hangar: Signal<Option<LiveHangar>>,
    pub watching: Signal<bool>,
}

impl GameLoadout {
    /// Why there is nothing to compare yet.
    fn missing_reason(self) -> &'static str {
        if self.watching.get() {
            tr!("No data from the game yet. Your techs appear here once you log in to Mechabellum.")
        } else {
            tr!(
                "The watcher is paused. Resume it at the top right to see your techs from the game."
            )
        }
    }
}

fn unit_name(unit_id: &str) -> String {
    PatchData::bundled()
        .unit(unit_id)
        .map_or_else(|| tr!("Unit #{}", unit_id), |unit| unit.name.clone())
}

fn unit_names(unit_ids: &[String]) -> String {
    let names: Vec<_> = unit_ids.iter().map(|id| unit_name(id)).collect();
    names.join(", ")
}

fn tech_names(unit_id: &str, techs: &[String]) -> String {
    let patch = PatchData::bundled();
    let names: Vec<_> = techs
        .iter()
        .map(|id| {
            patch
                .tech(unit_id, id)
                .map_or_else(|| tr!("Unknown tech #{}", id), |tech| tech.name.clone())
        })
        .collect();
    names.join(", ")
}

/// Overview above the unit library.
#[component]
pub(crate) fn LoadoutCompare(
    game: GameLoadout,
    loadout: RwSignal<HangarLoadout>,
    on_select: Callback<String>,
    #[prop(optional_no_strip)] checklist: Option<LoadoutChecklist>,
) -> impl IntoView {
    let heading = checklist
        .map(LoadoutChecklist::focus_heading)
        .unwrap_or_default();
    let comparison = Memo::new(move |_| {
        game.hangar.with(|hangar| {
            let hangar = hangar.as_ref()?;
            Some(loadout.with(|saved| compare_loadouts(saved, hangar, PatchData::bundled())))
        })
    });
    view! {
        <section class="loadout-compare" aria-labelledby="loadout-compare-heading">
            <h2
                id="loadout-compare-heading"
                class="section-heading"
                tabindex="-1"
                node_ref=heading
            >{tr!("Loadout in the game")}</h2>
            {move || match comparison.get() {
                None => view! { <p class="panel-muted">{game.missing_reason()}</p> }.into_any(),
                Some(result) => {
                    let compared = result.matching + result.changes.len();
                    let summary = if !result.changes.is_empty() {
                        tr!("{} of {} compared units need a change.", result.changes.len(), compared)
                    } else if compared > 0 {
                        tr!("Every compared unit carries your saved techs ({}).", compared)
                    } else if result.unreported.is_empty() {
                        tr!("You have no saved loadout yet. Equip techs on a unit here or take over your selection from the game.").to_owned()
                    } else {
                        tr!("The game did not report any unit from your saved loadout.").to_owned()
                    };
                    view! {
                        {if result.changes.is_empty() {
                            view! { <p class="loadout-compare-summary">{summary}</p> }.into_any()
                        } else {
                            view! {
                                <details open>
                                    <summary class="loadout-compare-summary">{summary}</summary>
                                    <ul class="loadout-compare-rows">
                                        {result.changes.into_iter().map(|change| view! {
                                            <li class="loadout-compare-row">
                                                <UnitChip
                                                    id=change.unit_id.clone()
                                                    label=unit_name(&change.unit_id)
                                                    on_select=on_select
                                                />
                                                {change_groups(&change)}
                                            </li>
                                        }).collect_view()}
                                    </ul>
                                </details>
                            }.into_any()
                        }}
                        {(!result.unreported.is_empty() && compared > 0).then(|| view! {
                            <p class="loadout-compare-note">
                                {tr!("Not reported by the game: {}", unit_names(&result.unreported))}
                            </p>
                        })}
                        {(result.without_saved > 0 && compared > 0).then(|| view! {
                            <p class="loadout-compare-note">
                                {tr!("Not compared because they have no saved techs: {}", result.without_saved)}
                            </p>
                        })}
                    }.into_any()
                }
            }}
            <div class="loadout-compare-actions">
                {checklist.map(|checklist| view! { <LoadoutChecklistEntry checklist=checklist /> })}
                <TakeOver game=game loadout=loadout />
            </div>
            <Show when=move || comparison.with(Option::is_some)>
                <p class="loadout-compare-note">
                    {tr!("The game can keep several tech pages. Only the first one is compared.")}
                </p>
            </Show>
        </section>
    }
}

/// The same comparison for the unit open in the inspector.
#[component]
pub(crate) fn UnitLoadoutCompare(
    unit_id: String,
    game: GameLoadout,
    loadout: RwSignal<HangarLoadout>,
) -> impl IntoView {
    let only = unit_id.clone();
    let body = move || {
        game.hangar.with(|hangar| {
            let Some(hangar) = hangar else {
                return view! { <p class="panel-muted">{game.missing_reason()}</p> }.into_any();
            };
            let equipped = unit_id
                .parse()
                .ok()
                .and_then(|id: u32| hangar.equipped.get(&id));
            let Some(equipped) = equipped else {
                return view! {
                    <p class="panel-muted">{tr!("The game did not report this unit.")}</p>
                }
                .into_any();
            };
            let equipped: Vec<_> = equipped.iter().map(ToString::to_string).collect();
            let equipped = if equipped.is_empty() {
                tr!("No equipped techs").to_owned()
            } else {
                tech_names(&unit_id, &equipped)
            };
            let saved_techs = loadout.with(|saved| {
                saved
                    .get(&unit_id)
                    .filter(|techs| !techs.is_empty())
                    .map(|techs| HangarLoadout::from([(unit_id.clone(), techs.clone())]))
            });
            let state = match saved_techs {
                None => view! {
                    <p class="loadout-compare-note">{tr!("You have no saved techs for this unit.")}</p>
                }
                .into_any(),
                Some(saved) => {
                    match compare_loadouts(&saved, hangar, PatchData::bundled())
                        .changes
                        .first()
                    {
                        Some(change) => view! {
                            <div class="loadout-compare-row is-single">{change_groups(change)}</div>
                        }
                        .into_any(),
                        None => view! {
                            <p class="loadout-compare-note">{tr!("All your saved techs are equipped.")}</p>
                        }
                        .into_any(),
                    }
                }
            };
            view! {
                <p class="loadout-compare-summary">{equipped}</p>
                {state}
            }
            .into_any()
        })
    };
    view! {
        <section class="unit-detail-section">
            <h4 class="section-heading">{tr!("Loadout in the game")}</h4>
            {body}
            <TakeOver game=game loadout=loadout only=only />
        </section>
    }
}

fn change_groups(change: &UnitComparisonVM) -> impl IntoView + use<> {
    let unit_id = &change.unit_id;
    let group = |class: &'static str, label: String, techs: &[String]| {
        (!techs.is_empty()).then(|| {
            let names = tech_names(unit_id, techs);
            view! {
                <p class=format!("loadout-compare-group {class}")>
                    <span class="tech-note-label">{label}</span>
                    {names}
                </p>
            }
        })
    };
    let take_out = if change.take_out_count < change.take_out.len() {
        tr!("Take out {} of", change.take_out_count)
    } else {
        tr!("Take out").to_owned()
    };
    view! {
        {group("is-equip", tr!("Equip").to_owned(), &change.equip)}
        {group("is-take-out", take_out, &change.take_out)}
        {group("is-unlock", tr!("Unlock first").to_owned(), &change.unlock)}
    }
}

/// Fills the saved loadout from the game. Asks first when saved techs would be lost.
#[component]
fn TakeOver(
    game: GameLoadout,
    loadout: RwSignal<HangarLoadout>,
    /// Limit the action to one unit.
    #[prop(optional, into)]
    only: Option<String>,
) -> impl IntoView {
    let single = only.is_some();
    let takeover = Memo::new(move |_| {
        game.hangar.with(|hangar| {
            let hangar = hangar.as_ref()?;
            Some(loadout.with(|saved| {
                take_over_loadout(saved, hangar, only.as_deref(), PatchData::bundled())
            }))
        })
    });
    let pending = Memo::new(move |_| {
        takeover.with(|takeover| {
            takeover
                .as_ref()
                .is_some_and(LoadoutTakeover::changes_anything)
        })
    });
    let confirming = RwSignal::new(false);
    let start = NodeRef::<html::Button>::new();
    let cancel = NodeRef::<html::Button>::new();
    let applied = RwSignal::new(false);
    let status = NodeRef::<html::P>::new();

    let apply = move || {
        if let Some(takeover) = takeover.get_untracked() {
            confirming.set(false);
            applied.set(true);
            loadout.set(takeover.loadout);
            request_animation_frame(move || {
                if let Some(status) = status.get_untracked() {
                    let _ = status.focus();
                }
            });
        }
    };
    let on_start = move |_| {
        if takeover.with_untracked(|t| t.as_ref().is_some_and(|t| t.replaced.is_empty())) {
            apply();
            return;
        }
        confirming.set(true);
        request_animation_frame(move || {
            if let Some(cancel) = cancel.get_untracked() {
                let _ = cancel.focus();
            }
        });
    };
    let close = move || {
        confirming.set(false);
        request_animation_frame(move || {
            if let Some(start) = start.get_untracked() {
                let _ = start.focus();
            }
        });
    };
    let consequences = move || {
        takeover.with(|takeover| {
            let takeover = takeover.as_ref()?;
            Some(view! {
                {(!takeover.replaced.is_empty()).then(|| view! {
                    <p>{tr!("Your saved techs are replaced for: {}", unit_names(&takeover.replaced))}</p>
                })}
                {(!takeover.added.is_empty()).then(|| view! {
                    <p>{tr!("New in your saved loadout: {}", unit_names(&takeover.added))}</p>
                })}
            })
        })
    };
    let unknown = move || {
        takeover.with(|takeover| {
            takeover
                .as_ref()
                .map(|takeover| takeover.unknown_techs)
                .filter(|count| *count > 0)
        })
    };

    view! {
        <Show when=move || pending.get()>
            <Show
                when=move || confirming.get()
                fallback=move || view! {
                    <button
                        node_ref=start
                        type="button"
                        class="btn-secondary loadout-takeover"
                        on:click=on_start
                    >{tr!("Take over from the game")}</button>
                }
            >
                <div
                    class="loadout-takeover-confirm"
                    role="group"
                    aria-label=tr!("Take over from the game")
                    on:keydown=move |event: ev::KeyboardEvent| {
                        if event.key() == "Escape" {
                            event.stop_propagation();
                            close();
                        }
                    }
                >
                    <div aria-live="polite">{consequences}</div>
                    <div class="loadout-takeover-actions">
                        <button type="button" class="btn-primary" on:click=move |_| apply()>
                            {tr!("Replace saved techs")}
                        </button>
                        <button
                            node_ref=cancel
                            type="button"
                            class="btn-secondary"
                            on:click=move |_| close()
                        >{tr!("Cancel")}</button>
                    </div>
                </div>
            </Show>
        </Show>
        <Show when=move || applied.get() && !pending.get()>
            <p node_ref=status class="loadout-compare-note is-done" role="status" tabindex="-1">
                {if single {
                    tr!("Taken over. The saved techs of this unit now match the game.")
                } else {
                    tr!("Taken over. Your saved loadout now matches the game.")
                }}
            </p>
        </Show>
        {move || unknown().map(|count| view! {
            <p class="loadout-compare-note">
                {tr!("Techs from the game that are not in the catalog and cannot be saved: {}", count)}
            </p>
        })}
    }
}
