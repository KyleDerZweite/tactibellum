//! Clickable unit name with a small portrait.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;

use super::unit_portrait::{PortraitSize, UnitPortrait};

/// `class` adds a tone such as `is-strong` or `is-weak`.
#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn UnitChip(
    id: String,
    label: String,
    #[prop(optional)] class: Option<&'static str>,
    #[prop(optional, into)] title: Option<String>,
    on_select: Callback<String>,
) -> impl IntoView {
    let target = id.clone();
    view! {
        <button
            type="button"
            class=class.map_or_else(|| "matchup-chip".to_owned(), |class| format!("matchup-chip {class}"))
            title=title
            on:click=move |_| on_select.run(target.clone())
        >
            <UnitPortrait id=id size=PortraitSize::Parent />
            <span>{label}</span>
        </button>
    }
}
