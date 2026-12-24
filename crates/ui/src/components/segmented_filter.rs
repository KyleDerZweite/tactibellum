//! Single-choice button group, for example a role or queue filter.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;

/// The existing looks of a segmented filter. Restyle or merge them here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SegmentedLook {
    /// Uppercase chips on the dashboard and in the armory.
    #[default]
    Chips,
    /// Rounded controls in Live and Counter.
    Controls,
    /// Equal-width switch in the replay drawer.
    Switch,
}

impl SegmentedLook {
    fn classes(self) -> (&'static str, &'static str) {
        match self {
            Self::Chips => ("filter-chips", "filter-chip"),
            Self::Controls => ("counter-filters", "live-control"),
            Self::Switch => ("tactics-focus-toggle", "focus-pill"),
        }
    }
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn SegmentedFilter<T>(
    label: &'static str,
    #[prop(into)] options: Vec<(T, &'static str)>,
    selected: RwSignal<T>,
    #[prop(optional)] look: SegmentedLook,
) -> impl IntoView
where
    T: Copy + PartialEq + Send + Sync + 'static,
{
    let (group_class, option_class) = look.classes();
    view! {
        <div class=group_class role="group" aria-label=label>
            {options.into_iter().map(|(value, label)| view! {
                <button
                    type="button"
                    class=option_class
                    aria-pressed=move || (selected.get() == value).to_string()
                    on:click=move |_| selected.set(value)
                >{label}</button>
            }).collect_view()}
        </div>
    }
}
