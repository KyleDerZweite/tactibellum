//! Which surface is open.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActiveView {
    Dashboard,
    Match,
    Live,
    Counter,
    Analytics,
    Armory,
}

#[derive(Clone, Copy)]
pub(crate) struct Navigation {
    pub active_view: RwSignal<ActiveView>,
    /// Analytics stays mounted after the first visit to keep its computed results.
    pub analytics_opened: RwSignal<bool>,
    /// Unit shown in the armory or the replay drawer; `None` shows the library.
    pub inspected_unit_id: RwSignal<Option<String>>,
    load_seq: RwSignal<u64>,
}

impl Navigation {
    /// `load_seq` is the replay store's counter that cancels pending loads.
    pub(crate) fn new(load_seq: RwSignal<u64>) -> Self {
        Self {
            active_view: RwSignal::new(ActiveView::Dashboard),
            analytics_opened: RwSignal::new(false),
            inspected_unit_id: RwSignal::new(None),
            load_seq,
        }
    }

    /// Open a tab from the top bar.
    pub(crate) fn open(self, view: ActiveView) {
        self.load_seq.update(|s| *s += 1);
        if view == ActiveView::Armory {
            self.inspected_unit_id.set(None);
        }
        self.active_view.set(view);
        if view == ActiveView::Analytics {
            self.analytics_opened.set(true);
        }
    }

    /// Show one unit in the armory.
    pub(crate) fn inspect_in_armory(self, unit_id: String) {
        self.inspected_unit_id.set(Some(unit_id));
        self.load_seq.update(|s| *s += 1);
        self.active_view.set(ActiveView::Armory);
    }
}
