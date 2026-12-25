//! Shared Lucide icons. See LICENSE-lucide for attribution and terms.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;

#[derive(Debug, Clone, Copy)]
pub enum IconKind {
    Settings,
    Download,
    Minimize,
    Maximize,
    Close,
    Check,
    Flip,
    ChevronLeft,
    ChevronRight,
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; the crate root re-exports this item"
)]
pub fn Icon(kind: IconKind) -> impl IntoView {
    let path = match kind {
        IconKind::Settings => {
            "M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915 M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0"
        }
        IconKind::Minimize => "M5 12h14",
        IconKind::Download => "M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4 M7 10l5 5 5-5 M12 15V3",
        IconKind::Maximize => {
            "M8 3H5a2 2 0 0 0-2 2v3 M21 8V5a2 2 0 0 0-2-2h-3 M3 16v3a2 2 0 0 0 2 2h3 M16 21h3a2 2 0 0 0 2-2v-3"
        }
        IconKind::Close => "M18 6 6 18 M6 6l12 12",
        IconKind::Check => "M20 6 9 17l-5-5",
        IconKind::Flip => "m3 16 4 4 4-4 M7 20V4 M21 8l-4-4-4 4 M17 4v16",
        IconKind::ChevronLeft => "m15 18-6-6 6-6",
        IconKind::ChevronRight => "m9 18 6-6-6-6",
    };
    view! {
        <svg
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.75"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            <path d=path />
        </svg>
    }
}
