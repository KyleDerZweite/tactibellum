//! Unit artwork in a cropped frame.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PortraitSize {
    /// Small inline thumbnail.
    #[default]
    Thumb,
    /// Sized by the surrounding component's stylesheet rule.
    Parent,
    /// Armory library card.
    Library,
    /// Armory unit header.
    Detail,
}

/// Portrait for a catalog unit. Pass `alt` only when no visible text names the unit.
#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn UnitPortrait(
    #[prop(into)] id: String,
    #[prop(optional)] size: PortraitSize,
    #[prop(optional, into)] alt: String,
    /// Units without artwork keep an empty frame so rows stay aligned.
    #[prop(default = true)]
    has_art: bool,
) -> impl IntoView {
    let class = match size {
        PortraitSize::Thumb => "unit-portrait unit-thumb",
        PortraitSize::Parent => "unit-portrait",
        PortraitSize::Library => "unit-portrait unit-lib-art",
        PortraitSize::Detail => "unit-portrait unit-detail-art",
    };
    let decorative = alt.is_empty().then_some("true");
    view! {
        <span class=class aria-hidden=decorative>
            {has_art.then(|| view! { <img src=format!("art/units/{id}.webp") alt=alt /> })}
        </span>
    }
}
