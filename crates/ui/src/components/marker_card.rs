//! Detail card for a selected board marker.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;

use crate::tr;

/// `inline` places the card in the document flow instead of over the board.
#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn MarkerCard(
    kind: &'static str,
    name: String,
    details: Vec<String>,
    #[prop(optional)] inline: bool,
    on_close: Callback<()>,
) -> impl IntoView {
    let label = name.clone();
    view! {
        <aside
            class=if inline { "board-marker-card is-inline" } else { "board-marker-card" }
            role="dialog"
            aria-label=label
        >
            <header class="board-marker-card-head">
                <div>
                    <span class="board-marker-card-kind">{kind}</span>
                    <strong>{name}</strong>
                </div>
                <button
                    type="button"
                    class="board-marker-card-close"
                    aria-label=tr!("Close marker details")
                    on:click=move |_| on_close.run(())
                >"×"</button>
            </header>
            <ul class="board-marker-card-lines">
                {details.into_iter().map(|line| view! { <li>{line}</li> }).collect_view()}
            </ul>
        </aside>
    }
}
