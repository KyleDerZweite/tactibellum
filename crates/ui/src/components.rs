//! Interface primitives shared by several surfaces.

mod icon;
mod theme_select;

pub use icon::{Icon, IconKind};

pub(crate) use theme_select::{DropdownOption, ThemeSelect};
