//! Pure ViewModel and formatting layer between `tb-domain`/`tb-analysis` and the UI.
//!
//! Enforces strict display rules: no raw `.grbr` filenames, no file sizes in KB,
//! no internal battle IDs, no "reactor HP", and no nonsensical `Win +0 HP` deltas.

mod board;
mod board_markers;
mod dashboard;
mod filters;
mod loadout;
mod loadout_checklist;
mod loadout_code;
mod loadout_compare;
mod loadout_share;
mod match_context;
mod match_summary;
mod placement_heatmap;
mod players;
mod rounds;
mod tactics;
mod unit_detail;
mod unit_stats;

pub use dashboard::{DashboardKpisVM, compute_dashboard_kpis};
pub use loadout::HangarLoadout;
pub use loadout_code::loadout_from_fragment;
pub use match_summary::{
    CoreUnitBadge, MatchOutcome, MatchSummaryVM, parse_players_from_filename, sort_newest_first,
};
pub use players::{format_matchup_title, infer_local_player_name, resolve_own_player_index};
pub use unit_stats::UnitStatVM;

pub(crate) use board::{
    BoardUnitVM, TechBadgeVM, build_board_units, default_flip_for_own_south, tech_short_code,
};
pub(crate) use board_markers::{
    BoardMarkerKind, BoardMarkerShape, BoardMarkerVM, build_board_markers, catalog_effect_details,
};
pub(crate) use filters::{ModeFilter, OutcomeFilter, QueueFilter};
pub(crate) use loadout::{LoadoutChange, loadout_changes, tech_slots, toggle_loadout_tech};
pub(crate) use loadout_checklist::{
    ChecklistItem, TechSwap, checklist_announcement, checklist_items, done_count, track_units,
    unreported_units,
};
pub(crate) use loadout_code::{LoadoutCodeError, decode_loadout, encode_loadout, loadout_link};
pub(crate) use loadout_compare::{
    LoadoutTakeover, UnitComparisonVM, compare_loadouts, take_over_loadout,
};
pub(crate) use loadout_share::{SharedLoadoutPreview, preview_shared_loadout};
pub(crate) use match_context::build_match_context;
pub(crate) use match_summary::shown_player_name;
pub(crate) use placement_heatmap::{compute_opening_heatmap, opening_placement_units};
pub(crate) use players::normalized_team;
pub(crate) use rounds::{UnitKindKey, build_round_changes, build_round_vms};
pub(crate) use tactics::build_tactics_vm;
pub(crate) use unit_detail::{UnitRoleFilter, build_unit_detail, compute_unit_tech_history};
pub(crate) use unit_stats::{
    TIER_MIN_DECIDED, Tier, compute_specialist_stats, compute_unit_stats, compute_unit_tiers,
    is_chaff,
};
