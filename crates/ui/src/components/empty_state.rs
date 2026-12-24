//! Placeholder for a surface without content.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;

/// With `copy` this is a full placeholder: heading, explanation and an action row. Without it,
/// a one-line notice whose optional action sits directly below the title.
#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; the crate root re-exports this item"
)]
pub fn EmptyState(
    title: &'static str,
    #[prop(optional, into)] copy: Option<String>,
    #[prop(optional)] role: Option<&'static str>,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    let actions = children.map(|children| children());
    view! {
        <div class="empty-state" role=role>
            {match copy {
                Some(copy) => view! {
                    <h2 class="empty-title">{title}</h2>
                    <p class="empty-copy">{copy}</p>
                    {actions.map(|actions| view! { <div class="empty-actions">{actions}</div> })}
                }.into_any(),
                None => view! {
                    <p class="empty-title">{title}</p>
                    {actions}
                }.into_any(),
            }}
        </div>
    }
}
