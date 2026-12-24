//! Interface primitives shared by several surfaces.
//!
//! A primitive belongs here once three call sites render the same markup. Markup used by a
//! single surface stays in that surface's module.

mod empty_state;
mod icon;
mod marker_card;
mod segmented_filter;
mod theme_select;
mod unit_chip;
mod unit_portrait;

pub use empty_state::EmptyState;
pub use icon::{Icon, IconKind};

pub(crate) use marker_card::MarkerCard;
pub(crate) use segmented_filter::{SegmentedFilter, SegmentedLook};
pub(crate) use theme_select::{DropdownOption, ThemeSelect};
pub(crate) use unit_chip::UnitChip;
pub(crate) use unit_portrait::{PortraitSize, UnitPortrait};
