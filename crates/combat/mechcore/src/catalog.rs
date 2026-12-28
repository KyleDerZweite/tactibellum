//! The only access to the engine's static catalog, economy, build string and skill IDs.
//!
//! All of them come from the bundled rule pack, see `pack.rs`.

use std::sync::OnceLock;

use mechcore_document::build_catalog::AliasesCatalog;
use mechcore_document::economy::Economy;
use mechcore_document::territory::{self, Territory};
use mechcore_document::{CompiledCatalog, Position, Region};

use crate::pack;

/// Runs `f` with the catalog active on this thread. Document parsing, serialization, replay
/// conversion and deployment transitions read the active catalog and fail or panic without it.
pub(crate) fn scope<R>(f: impl FnOnce() -> R) -> R {
    pack::engine().scope(f)
}

/// Commander skill whose shield stands until it is destroyed.
pub(crate) fn shield_airdrop_skill() -> i32 {
    current_catalog().bindings.standing_shield_skill
}

/// Commander skill whose oil area burns out cell by cell.
pub(crate) fn sticky_oil_skill() -> i32 {
    current_catalog().bindings.standing_oil_skill
}

/// Full version string of the game build whose rules apply.
pub(crate) fn game_build() -> &'static str {
    pack::engine().game_build()
}

/// The compiled catalog of the bundled pack.
pub(crate) fn current_catalog() -> &'static CompiledCatalog {
    pack::engine().catalog()
}

/// Prices, officers and reinforcements.
pub(crate) fn economy() -> &'static Economy {
    &current_catalog().economy
}

/// Names that older builds used for current catalog entries.
pub(crate) fn aliases() -> &'static AliasesCatalog {
    &current_catalog().aliases
}

/// Deployment regions in a side's own frame, and the map's bound.
pub(crate) fn territory() -> &'static Territory {
    static TERRITORY: OnceLock<Territory> = OnceLock::new();
    TERRITORY.get_or_init(|| scope(territory::territory))
}

/// Deployment region that holds a position in the side's own frame.
pub(crate) fn region_of(position: Position) -> Region {
    current_catalog().region_of(position)
}

/// Document name and footprint of a unit type.
pub(crate) fn unit_type_from_id(id: i32) -> Option<(String, (i64, i64))> {
    current_catalog()
        .unit_type_from_id(id)
        .map(|(name, footprint)| (name.to_owned(), footprint))
}

/// Document name and footprint of a construction type.
pub(crate) fn construction_type_from_id(id: i32) -> Option<(String, (i64, i64))> {
    current_catalog()
        .construction_type_from_id(id)
        .map(|(name, footprint)| (name.to_owned(), footprint))
}

/// Document name of a contraption type.
pub(crate) fn contraption_type_from_id(id: i32) -> Option<String> {
    current_catalog()
        .contraption_type_from_id(id)
        .map(str::to_owned)
}

/// Document name of a commander skill.
pub(crate) fn battle_skill_type_from_id(id: i32) -> Option<String> {
    current_catalog()
        .battle_skill_type_from_id(id)
        .map(str::to_owned)
}

/// Officer that a chain blueprint hands out.
pub(crate) fn chain_officer(blueprint: i32) -> Option<i32> {
    current_catalog().chain_officer(blueprint)
}

/// Chain blueprint that hands out an officer.
pub(crate) fn chain_blueprint(officer: i32) -> Option<i32> {
    current_catalog().chain_blueprint(officer)
}

/// Unit type that a technology belongs to.
pub(crate) fn technology_owner(technology: i32) -> Option<i32> {
    current_catalog().technology_owner(technology)
}
