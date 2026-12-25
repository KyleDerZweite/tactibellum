//! Platform-independent Mechabellum domain types.
//!
//! - [`catalog`]: the versioned patch catalog with typed fallbacks for unknown IDs.
//! - [`snapshot`]: `MatchSnapshot` v2, the contract between the replay parser and every consumer.
//! - [`unknown`]: aggregated report of IDs the bundled catalog does not know.
//! - [`privacy`]: salted, deterministic pseudonyms for exported identifiers.
//! - [`text`]: messages that the interface can translate.
//! - [`wiki`]: project-authored unit notes and wiki links.

pub mod catalog;
pub mod live;
pub mod privacy;
mod role;
pub use role::CompositionRole;
pub mod snapshot;
pub mod text;
pub mod unknown;
pub mod wiki;

pub use catalog::{Catalog, CatalogKind, CatalogRef, PatchData, PatchTech, PatchUnit};
pub use snapshot::{
    ActionKind, ActionRef, BattleInfo, BoardUnit, CommanderSkillSlot, Construction,
    DeploymentCheckpoint, FightReportDetails, FightResult, FightUnit, MatchMeta, MatchMode,
    MatchResult, MatchSnapshot, OutcomeSource, PlayerMeta, PlayerRoundOutcome, PlayerRoundState,
    Position, ReplayProblem, ReplayWarning, RoundAction, RoundOutcome, RoundSnapshot,
    SCHEMA_VERSION, StandingZone, UnitStatus, UnknownIdOccurrence,
};
pub use text::Text;
pub use unknown::{UnknownIdEntry, UnknownIdReport};
pub use wiki::{TechNote, TechNotesData};
