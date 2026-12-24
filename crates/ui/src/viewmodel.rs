//! Pure ViewModel and formatting layer between `tb-domain`/`tb-analysis` and the UI.
//!
//! Enforces strict display rules: no raw `.grbr` filenames, no file sizes in KB,
//! no internal battle IDs, no "reactor HP", and no nonsensical `Win +0 HP` deltas.

mod board;
mod board_markers;
mod dashboard;
mod filters;
mod loadout;
mod match_context;
mod match_summary;
mod placement_heatmap;
mod players;
mod rounds;
mod tactics;
mod unit_detail;
mod unit_stats;

pub use board::{
    BoardUnitVM, TechBadgeVM, build_board_units, default_flip_for_own_south, tech_short_code,
};
pub use board_markers::{
    BoardMarkerKind, BoardMarkerShape, BoardMarkerVM, build_board_markers, catalog_effect_details,
};
pub use dashboard::{DashboardKpisVM, compute_dashboard_kpis};
pub use filters::{ModeFilter, OutcomeFilter, QueueFilter};
pub use loadout::{HangarLoadout, MAX_EQUIPPED_TECHS, is_tech_allowed, toggle_loadout_tech};
pub use match_context::{FindingVM, MatchContextVM, build_match_context};
pub use match_summary::{
    CoreUnitBadge, MatchOutcome, MatchSummaryVM, format_relative_time, parse_players_from_filename,
};
pub use placement_heatmap::{
    HEATMAP_COLS, HEATMAP_ROWS, HeatmapCellVM, OPENING_LAST_ROUND, PlacementHeatmapVM,
    compute_opening_heatmap, opening_placement_units,
};
pub use players::{
    format_matchup_title, format_opponent_label, infer_local_player_name, opposing_players,
    resolve_own_player_index,
};
pub use rounds::{
    PlayerActivityVM, RoundChangeVM, RoundVM, UnitKindKey, build_round_changes, build_round_vms,
};
pub use tactics::{CounterCardVM, TacticsVM, ThreatChipVM, build_tactics_vm};
pub use unit_detail::{
    UnitDetailVM, UnitModVM, UnitRoleFilter, UnitTechDetailVM, build_unit_detail,
    compute_unit_tech_history,
};
pub use unit_stats::{
    SpecialistStatVM, TIER_MIN_DECIDED, Tier, TierEntryVM, UnitStatVM, compute_specialist_stats,
    compute_unit_stats, compute_unit_tiers, is_chaff,
};

pub(crate) use players::normalized_team;
