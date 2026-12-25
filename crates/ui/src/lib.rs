//! Shared Leptos UI components for Tactibellum (Web + Desktop).

mod activity;
pub mod analytics;
mod board;
pub mod board_export;
pub mod coach;
mod components;
pub mod counter;
pub mod dashboard;
pub mod i18n;
pub mod live;
pub mod loadout_checklist;
pub mod loadout_compare;
mod loadout_share;
pub mod player_names;
mod replay_workspace;
mod tactics;
pub mod telemetry_settings;
pub mod units;
pub mod viewmodel;

pub use components::{EmptyState, Icon, IconKind};
pub use replay_workspace::{ReplayWorkspace, RightDrawerMode};
