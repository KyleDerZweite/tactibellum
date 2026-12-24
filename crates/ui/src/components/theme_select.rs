//! Theme-styled replacement for native `<select>` controls.

use leptos::ev::{KeyboardEvent, MouseEvent};
use leptos::html;
#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use wasm_bindgen::JsCast;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DropdownOption {
    pub value: String,
    pub label: String,
}

impl DropdownOption {
    pub(crate) fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn ThemeSelect(
    #[prop(into)] value: Signal<String>,
    #[prop(into)] options: Signal<Vec<DropdownOption>>,
    on_change: Callback<String>,
    #[prop(optional, into)] aria_label: Option<String>,
    #[prop(optional, into)] class: Option<String>,
    #[prop(optional)] disabled: Signal<bool>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let root = NodeRef::<html::Div>::new();
    let selected_label = Memo::new(move |_| {
        let current = value.get();
        options.with(|list| {
            list.iter()
                .find(|option| option.value == current)
                .map_or_else(|| current.clone(), |option| option.label.clone())
        })
    });
    let handle = window_event_listener(leptos::ev::click, move |ev| {
        if !open.get_untracked() {
            return;
        }
        let inside = root
            .get_untracked()
            .zip(
                ev.target()
                    .and_then(|target| target.dyn_into::<web_sys::Node>().ok()),
            )
            .is_some_and(|(element, node)| element.contains(Some(&node)));
        if !inside {
            open.set(false);
        }
    });
    on_cleanup(move || handle.remove());

    let trigger_key = move |ev: KeyboardEvent| match ev.key().as_str() {
        "Escape" => {
            ev.prevent_default();
            open.set(false);
        }
        "ArrowDown" | "ArrowUp" if !disabled.get_untracked() => {
            ev.prevent_default();
            open.update(|is_open| *is_open = !*is_open);
        }
        _ => {}
    };

    view! {
        <div
            class=match class {
                Some(class) => format!("theme-select {class}"),
                None => "theme-select".to_owned(),
            }
            node_ref=root
        >
            <button
                type="button"
                class="theme-select-trigger"
                aria-haspopup="listbox"
                aria-expanded=move || open.get().to_string()
                aria-label=aria_label.clone()
                disabled=move || disabled.get()
                on:click=move |ev: MouseEvent| {
                    ev.stop_propagation();
                    open.update(|is_open| *is_open = !*is_open);
                }
                on:keydown=trigger_key
            >
                <span class="theme-select-value">{move || selected_label.get()}</span>
                <span class="theme-select-caret" aria-hidden="true">"▾"</span>
            </button>
            {move || open.get().then(|| {
                let current = value.get_untracked();
                view! {
                    <div class="theme-select-menu" role="listbox" aria-label=aria_label.clone()>
                        {options.get().into_iter().map(|option| {
                            let selected = option.value == current;
                            let picked = option.value.clone();
                            view! {
                                <button
                                    type="button"
                                    role="option"
                                    class="theme-select-option"
                                    class:is-selected=selected
                                    aria-selected=selected.to_string()
                                    on:click=move |ev: MouseEvent| {
                                        ev.stop_propagation();
                                        on_change.run(picked.clone());
                                        open.set(false);
                                    }
                                >{option.label.clone()}</button>
                            }
                        }).collect_view()}
                    </div>
                }
            })}
        </div>
    }
}
