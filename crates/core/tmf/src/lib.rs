//! TMF 0.4 canonical corpus, replay import, relabeling and upload projection.

#[cfg(feature = "offline")]
mod audit;
mod boards;
#[cfg(feature = "offline")]
mod corpus;
mod decisions;
mod effects;
mod error;
#[cfg(feature = "offline")]
mod features;
#[cfg(feature = "offline")]
mod history;
#[cfg(feature = "offline")]
mod inspect;
mod pack;
mod pilot;
mod projection;
#[cfg(feature = "offline")]
mod relabel;
mod schema;
mod writer;

#[cfg(feature = "offline")]
pub use audit::audit;
pub use boards::MatchBoards;
#[cfg(feature = "offline")]
pub use corpus::{Staging, read_table_rows};
pub use error::{Error, Result};
#[cfg(feature = "offline")]
pub use features::extract_features;
#[cfg(feature = "offline")]
pub use history::{measure, tournaments};
#[cfg(feature = "offline")]
pub use inspect::run as inspect;
pub use pack::{encode_upload_archive, pack, replay, restore, upload_replay};
#[cfg(feature = "offline")]
pub use pilot::export;
pub use projection::{UPLOAD_OMITTED_TABLES, UploadTables, project_upload};
#[cfg(feature = "offline")]
pub use relabel::run as relabel;
pub use schema::{TABLES, Tables, catalog_hash, hash, rows_from_batch, schema_hash};
