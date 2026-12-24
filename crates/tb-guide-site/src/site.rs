//! Assembles every output file and writes it to disk.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use maud::{Html, html};
use tb_analysis::GuideReport;

use crate::base_url::BaseUrl;
use crate::{index_page, layout, unit_page};

const STYLESHEET: &str = "guide/guide.css";

#[derive(Debug, thiserror::Error)]
pub enum SiteError {
    #[error("two units share the page name {0:?}")]
    DuplicateSlug(String),
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{} exists but is not a generated guide", .0.display())]
    ForeignOutput(PathBuf),
}

/// The complete site in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// File contents keyed by slash-separated path below the output directory.
    files: BTreeMap<String, Vec<u8>>,
}

impl Site {
    /// Render all pages and read the unit portraits from `art_dir`.
    pub fn build(
        report: &GuideReport<'_>,
        base_url: &BaseUrl,
        art_dir: &Path,
    ) -> Result<Self, SiteError> {
        let mut files = BTreeMap::new();
        let mut page_paths = vec!["guide/".to_owned()];
        files.insert(
            "guide/index.html".to_owned(),
            index_page::render(report, base_url).into_string().into(),
        );
        for unit in &report.units {
            let path = format!("guide/{}/", unit.slug);
            let page = unit_page::render(report, unit, base_url).into_string();
            if files
                .insert(format!("{path}index.html"), page.into())
                .is_some()
            {
                return Err(SiteError::DuplicateSlug(unit.slug.clone()));
            }
            page_paths.push(path);
            let art = art_dir.join(format!("{}.webp", unit.unit.id));
            files.insert(layout::art_path(&unit.slug), read(&art)?);
        }
        files.insert(STYLESHEET.to_owned(), layout::stylesheet().into());
        files.insert(
            "guide/sitemap.xml".to_owned(),
            sitemap(base_url, &page_paths).into(),
        );
        let sitemap_url = base_url.join("guide/sitemap.xml");
        files.insert(
            "robots.txt".to_owned(),
            format!("User-agent: *\nAllow: /\n\nSitemap: {sitemap_url}\n").into(),
        );
        Ok(Self { files })
    }

    pub fn files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }

    /// Replace the guide below `out`. Other files in `out` stay untouched.
    pub fn write(&self, out: &Path) -> Result<(), SiteError> {
        let guide = out.join("guide");
        if guide.exists() {
            if !out.join(STYLESHEET).is_file() {
                return Err(SiteError::ForeignOutput(guide));
            }
            fs::remove_dir_all(&guide).map_err(|source| io_error(&guide, source))?;
        }
        for (path, contents) in &self.files {
            let path = out.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|source| io_error(parent, source))?;
            }
            fs::write(&path, contents).map_err(|source| io_error(&path, source))?;
        }
        Ok(())
    }
}

fn read(path: &Path) -> Result<Vec<u8>, SiteError> {
    fs::read(path).map_err(|source| io_error(path, source))
}

fn io_error(path: &Path, source: io::Error) -> SiteError {
    SiteError::Io {
        path: path.to_owned(),
        source,
    }
}

fn sitemap(base_url: &BaseUrl, page_paths: &[String]) -> String {
    html! {
        (Html::from_already_escaped_const("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"))
        urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" {
            @for path in page_paths {
                url { loc { (base_url.join(path)) } }
            }
        }
    }
    .into_string()
}
