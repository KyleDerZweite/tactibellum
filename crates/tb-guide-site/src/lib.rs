//! Static tech guide: renders [`tb_analysis::GuideReport`] as crawlable HTML that works without
//! JavaScript or the web app's WASM bundle.
//!
//! Output is deterministic: the same report, base URL and artwork give the same bytes.

mod base_url;
mod index_page;
mod layout;
mod site;
mod unit_page;

pub use base_url::{BaseUrl, BaseUrlError};
pub use site::{Site, SiteError};
