//! Mechabellum `.grbr` replay reader.
//!
//! [`parse_replay`] turns a replay file into a [`tb_domain::MatchSnapshot`]:
//!
//! 1. [`envelope`] extracts the BattleRecord XML from plain or natively wrapped files.
//! 2. [`parser`] reads the source records versioned and normalizes them into [`raw`] IR.
//! 3. [`reduce`] rebuilds each player's board per round from checkpoints and actions.
//! 4. [`outcome`] reads fight results, reactor HP and damage; [`validate`] checks they agree.
//!
//! Unknown IDs stay representable and are listed in the snapshot. Nothing here touches the
//! filesystem or the network, so the crate builds for `wasm32-unknown-unknown`.

pub mod anonymize;
mod checkpoint;
pub mod envelope;
mod error;
mod fields;
pub use fields::ReplayValue;
pub mod outcome;
mod parser;
pub mod raw;
mod reconstruction;
pub mod reduce;
#[cfg(feature = "tournament")]
pub mod tournament;
pub mod validate;
mod wrapper;
pub mod xml;
pub use wrapper::ReplayWrapper;

pub use envelope::MAX_REPLAY_BYTES;
pub use error::ReplayError;
pub use parser::{
    BOARD_FILE_PREFIX, BuildFamily, CURRENT_BUILD, ReplayDocument, SUPPORTED_BUILDS, VersionFormat,
    parse_raw_replay,
};
pub use raw::RawReplay;

pub use reconstruction::{parse_replay, reconstruct};
