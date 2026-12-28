//! The only access to the engine's static catalog, economy, build string and skill IDs.
//!
//! The pinned engine embeds one catalog. Later revisions load it from a `ModPack` instead, so
//! the rest of this crate goes through here. See `docs/internals/03_mechcore.md`.

use mechcore_document::CompiledCatalog;
use mechcore_document::build_catalog::AliasesCatalog;
use mechcore_document::economy::Economy;
use mechcore_document::territory::{self, Territory};

/// Commander skill whose shield stands until it is destroyed.
pub(crate) const SHIELD_AIRDROP_SKILL: i32 = mechcore_document::SHIELD_AIRDROP_SKILL;
/// Commander skill whose oil area burns out cell by cell. The engine keeps its constant private.
pub(crate) const STICKY_OIL_SKILL: i32 = 400_002;
/// Commander skill that fills a squad's experience bar during deployment.
pub(crate) const INTENSIVE_TRAINING_SKILL: i32 = 1_100_001;
/// Energy Tower skill that raises movement speed.
#[cfg(test)]
pub(crate) const MOVEMENT_ENHANCEMENT_SKILL: i32 = mechcore_document::MOVEMENT_ENHANCEMENT_SKILL;
/// Energy Tower skill that widens ranged attack range.
#[cfg(test)]
pub(crate) const RANGE_ENHANCEMENT_SKILL: i32 = mechcore_document::RANGE_ENHANCEMENT_SKILL;

/// Full version string of the game build whose rules apply.
pub(crate) fn game_build() -> &'static str {
    mechcore_document::game_build()
}

/// The catalog in effect. Panics if the embedded data is invalid.
pub(crate) fn current_catalog() -> &'static CompiledCatalog {
    CompiledCatalog::current()
}

/// Prices, officers and reinforcements of the catalog in effect.
pub(crate) fn economy() -> Result<&'static Economy, String> {
    Economy::embedded()
}

/// Names that older builds used for current catalog entries.
pub(crate) fn aliases() -> Result<&'static AliasesCatalog, String> {
    CompiledCatalog::aliases()
}

/// Deployment regions in a side's own frame, and the map's bound.
pub(crate) fn territory() -> Territory {
    territory::territory()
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
    mechcore_document::names::technology_owner(technology)
}
