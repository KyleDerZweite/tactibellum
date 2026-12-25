//! Checklist for changing the equipped techs in the game. The player makes every change, and the
//! game log confirms it.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_domain::live::{LiveHangar, LiveSession};

use crate::components::{Icon, IconKind, PortraitSize, UnitPortrait};
use crate::tr;
use crate::viewmodel::{
    ChecklistItem, HangarLoadout, TechSwap, checklist_announcement, checklist_items, done_count,
    loadout_changes, track_units, unreported_units,
};

/// Ask the desktop shell to keep the window above others.
#[derive(Debug, Clone, Copy)]
pub struct KeepOnTopRequest {
    pub on: bool,
    /// Receives whether the window is above others afterwards.
    pub on_complete: Callback<bool>,
}

/// State of the checklist. It lives outside the armory so that progress survives a tab change.
#[derive(Debug, Clone, Copy)]
pub struct LoadoutChecklist {
    wanted: ReadSignal<HangarLoadout>,
    hangar: Memo<Option<LiveHangar>>,
    watching: Signal<bool>,
    /// Units of the running checklist, `None` before it starts.
    units: RwSignal<Option<Vec<String>>>,
    /// `None` while no checklist runs or the hangar is unknown.
    items: Memo<Option<Vec<ChecklistItem>>>,
    open: RwSignal<bool>,
    /// The next view that mounts takes the focus, because the pressed button is gone.
    move_focus: RwSignal<bool>,
    keep_on_top: Callback<KeepOnTopRequest>,
}

impl LoadoutChecklist {
    pub fn new(
        wanted: ReadSignal<HangarLoadout>,
        session: Signal<LiveSession>,
        watching: Signal<bool>,
        keep_on_top: Callback<KeepOnTopRequest>,
    ) -> Self {
        let hangar = Memo::new(move |_| session.with(|session| session.hangar.clone()));
        let units = RwSignal::new(None::<Vec<String>>);
        Effect::new(move |_| {
            wanted.with(|wanted| {
                hangar.with(|hangar| {
                    if let Some(hangar) = hangar
                        && let Some(mut tracked) = units.get_untracked()
                    {
                        track_units(&mut tracked, wanted, hangar);
                        if units.with_untracked(|units| units.as_ref() != Some(&tracked)) {
                            units.set(Some(tracked));
                        }
                    }
                });
            });
        });
        let items = Memo::new(move |_| {
            units.with(|units| {
                hangar.with(|hangar| {
                    let (units, hangar) = (units.as_ref()?, hangar.as_ref()?);
                    Some(wanted.with(|wanted| checklist_items(units, wanted, hangar)))
                })
            })
        });
        Self {
            wanted,
            hangar,
            watching,
            units,
            items,
            open: RwSignal::new(false),
            move_focus: RwSignal::new(false),
            keep_on_top,
        }
    }

    pub(crate) fn is_open(self) -> bool {
        self.open.get()
    }

    /// Open the checklist, and start it unless it already runs.
    fn show(self) {
        if self.units.with_untracked(Option::is_none) {
            let mut units = Vec::new();
            self.wanted.with_untracked(|wanted| {
                self.hangar.with_untracked(|hangar| {
                    if let Some(hangar) = hangar {
                        track_units(&mut units, wanted, hangar);
                    }
                });
            });
            self.units.set(Some(units));
        }
        self.move_focus.set(true);
        self.open.set(true);
    }

    fn close(self) {
        self.move_focus.set(true);
        self.open.set(false);
    }

    fn end(self) {
        self.close();
        self.units.set(None);
    }

    /// Why there is nothing to compare yet.
    fn hint(self) -> Option<&'static str> {
        if self.hangar.with(Option::is_some) {
            None
        } else if self.watching.get() {
            Some(tr!(
                "Waiting for your techs. Log in to Mechabellum and they are read from the game log."
            ))
        } else {
            Some(tr!(
                "The watcher is paused or found no game. Your techs are read from the game log."
            ))
        }
    }

    fn unreported(self) -> impl IntoView {
        let names = Memo::new(move |_| {
            self.wanted.with(|wanted| {
                self.hangar
                    .with(|hangar| Some(unreported_units(wanted, hangar.as_ref()?).join(", ")))
            })
        });
        move || {
            names.get().filter(|names| !names.is_empty()).map(|names| {
                view! {
                    <p class="checklist-note">{tr!("Not reported by the game: {}", names)}</p>
                }
            })
        }
    }

    /// Focus the heading once if a button of this feature opened the view.
    fn focus_heading(self) -> NodeRef<leptos::html::H2> {
        let heading = NodeRef::<leptos::html::H2>::new();
        Effect::new(move |_| {
            if let Some(heading) = heading.get()
                && self.move_focus.get_untracked()
            {
                self.move_focus.set(false);
                let _ = heading.focus();
            }
        });
        heading
    }
}

/// The way into the checklist, shown above the unit library.
#[component]
pub(crate) fn LoadoutChecklistEntry(checklist: LoadoutChecklist) -> impl IntoView {
    let heading = checklist.focus_heading();
    let running = move || checklist.units.with(Option::is_some);
    let pending = Memo::new(move |_| {
        checklist.wanted.with(|wanted| {
            checklist.hangar.with(|hangar| {
                hangar
                    .as_ref()
                    .map_or(0, |hangar| loadout_changes(wanted, hangar).len())
            })
        })
    });
    let status = move || {
        if let Some(hint) = checklist.hint() {
            return hint.to_owned();
        }
        if checklist.wanted.with(HangarLoadout::is_empty) {
            return tr!("Open a unit and equip the techs you want. Then start here.").to_owned();
        }
        if let Some(progress) = checklist.items.with(|items| {
            items
                .as_ref()
                .map(|items| tr!("{} of {} units done", done_count(items), items.len()))
        }) {
            return progress;
        }
        match pending.get() {
            0 => tr!("Your techs in the game match your loadout.").to_owned(),
            1 => tr!("1 unit differs from your loadout.").to_owned(),
            count => tr!("{} units differ from your loadout.", count),
        }
    };
    view! {
        <section class="checklist-entry" aria-labelledby="checklist-entry-heading">
            <div class="checklist-entry-text">
                <h2
                    id="checklist-entry-heading"
                    class="checklist-title"
                    tabindex="-1"
                    node_ref=heading
                >{tr!("Change techs in the game")}</h2>
                <p class="checklist-note">{status}</p>
                {checklist.unreported()}
            </div>
            <Show when=move || running() || pending.get() != 0>
                <button type="button" class="btn-primary" on:click=move |_| checklist.show()>
                    {move || if running() { tr!("Open checklist") } else { tr!("Start checklist") }}
                </button>
            </Show>
        </section>
    }
}

#[component]
pub(crate) fn LoadoutChecklistView(checklist: LoadoutChecklist) -> impl IntoView {
    let heading = checklist.focus_heading();
    let items = Memo::new(move |_| checklist.items.get().unwrap_or_default());
    let known = move || checklist.items.with(Option::is_some);
    let total = move || items.with(Vec::len);
    let done = move || items.with(|items| done_count(items));

    let announcement = RwSignal::new(String::new());
    Effect::new(move |before: Option<Option<Vec<ChecklistItem>>>| {
        // While the hangar is unknown, keep comparing with the last known state.
        let before = before.flatten();
        let Some(after) = checklist.items.get() else {
            return before;
        };
        if let Some(text) = before
            .as_deref()
            .and_then(|before| checklist_announcement(before, &after))
        {
            announcement.set(text);
        }
        Some(after)
    });

    view! {
        <section class="checklist" aria-labelledby="checklist-heading">
            <div class="checklist-actions">
                <button type="button" class="back-btn" on:click=move |_| checklist.close()>
                    {tr!("← Back to Library")}
                </button>
                <KeepOnTopToggle request=checklist.keep_on_top />
                <button type="button" class="equip-toggle" on:click=move |_| checklist.end()>
                    {tr!("End checklist")}
                </button>
            </div>
            <header class="checklist-head">
                <h2
                    id="checklist-heading"
                    class="checklist-title"
                    tabindex="-1"
                    node_ref=heading
                >{tr!("Change techs in the game")}</h2>
                <Show when=known>
                    <span class="checklist-count mono">
                        {move || tr!("{} of {} units done", done(), total())}
                    </span>
                    <progress
                        class="checklist-progress"
                        aria-labelledby="checklist-heading"
                        max=move || total().max(1).to_string()
                        prop:value=move || done() as f64
                    ></progress>
                </Show>
            </header>
            <p class="visually-hidden" role="status" aria-live="polite">{announcement}</p>
            <p class="checklist-note" class:is-done=move || known() && done() == total()>
                {move || match checklist.hint() {
                    Some(hint) => hint,
                    None if total() == 0 => tr!("Nothing to change."),
                    None if done() == total() => {
                        tr!("All done. Your techs in the game match your loadout.")
                    }
                    None => tr!("Change the techs in the game yourself. A unit is ticked off once the game log shows the change."),
                }}
            </p>
            {checklist.unreported()}
            <ul class="checklist-items">
                <For
                    each=move || items.get()
                    key=|item| item.unit_id.clone()
                    children=move |item| {
                        let ChecklistItem { unit_id, name, .. } = item;
                        let portrait = unit_id.clone();
                        let swap = Memo::new(move |_| {
                            items.with(|items| {
                                items
                                    .iter()
                                    .find(|item| item.unit_id == unit_id)
                                    .and_then(|item| item.swap.clone())
                            })
                        });
                        view! {
                            <li class="checklist-item" class:is-done=move || swap.with(Option::is_none)>
                                <UnitPortrait id=portrait size=PortraitSize::Parent />
                                <div class="checklist-item-body">
                                    <div class="checklist-item-head">
                                        <strong>{name}</strong>
                                        {move || swap.with(Option::is_none).then(|| view! {
                                            <span class="checklist-done">
                                                <Icon kind=IconKind::Check />
                                                {tr!("Done")}
                                            </span>
                                        })}
                                    </div>
                                    {move || swap.get().map(swap_rows)}
                                </div>
                            </li>
                        }
                    }
                />
            </ul>
        </section>
    }
}

fn swap_rows(swap: TechSwap) -> impl IntoView {
    let take_out_label = if swap.take_out_count < swap.take_out.len() {
        tr!("Take out {} of", swap.take_out_count)
    } else {
        tr!("Take out").to_owned()
    };
    view! {
        <dl class="checklist-swap">
            {(!swap.take_out.is_empty()).then(|| view! {
                <dt>{take_out_label}</dt>
                {swap.take_out.into_iter().map(|name| view! { <dd>{name}</dd> }).collect_view()}
            })}
            <dt class="is-equip">{tr!("Equip")}</dt>
            {swap.equip.into_iter().map(|tech| view! {
                <dd>
                    {tech.name}
                    {tech.locked.then(|| view! {
                        " "
                        <span class="checklist-locked">{tr!("Unlock first")}</span>
                    })}
                </dd>
            }).collect_view()}
        </dl>
    }
}

/// Keeps the window above the game while the checklist is open.
#[component]
fn KeepOnTopToggle(request: Callback<KeepOnTopRequest>) -> impl IntoView {
    let on = RwSignal::new(false);
    let refused = RwSignal::new(false);
    let set = move |wanted: bool| {
        on.set(wanted);
        refused.set(false);
        request.run(KeepOnTopRequest {
            on: wanted,
            on_complete: Callback::new(move |is_on: bool| {
                // The view may be gone, or the player may have switched it off meanwhile.
                if on.try_get_untracked() == Some(true) && !is_on {
                    on.set(false);
                    refused.set(true);
                }
            }),
        });
    };
    on_cleanup(move || {
        if on.try_get_untracked() == Some(true) {
            request.run(KeepOnTopRequest {
                on: false,
                on_complete: Callback::new(|_| {}),
            });
        }
    });
    view! {
        <button
            type="button"
            class="equip-toggle"
            aria-pressed=move || on.get().to_string()
            on:click=move |_| set(!on.get_untracked())
        >{tr!("Keep on top")}</button>
        <p class="checklist-refused" role="status">
            {move || refused.get().then(|| tr!("Your desktop did not keep the window on top."))}
        </p>
    }
}
