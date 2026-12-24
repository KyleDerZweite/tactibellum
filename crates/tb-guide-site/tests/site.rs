//! Whole-site checks against the bundled data.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use tb_analysis::{GuideReport, GuideSources};
use tb_domain::PatchData;
use tb_guide_site::{Site, SiteError};

const BASE: &str = "https://guide.test/app";

fn build(report: &GuideReport<'_>) -> Result<Site, SiteError> {
    let art = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web/art/units");
    Site::build(report, &BASE.parse().expect("valid base URL"), &art)
}

fn text(site: &Site, path: &str) -> String {
    String::from_utf8(site.files()[path].clone()).expect("UTF-8 output")
}

/// HTML pages keyed by their URL path, e.g. `guide/fortress/`.
fn pages(site: &Site) -> BTreeMap<String, String> {
    site.files()
        .keys()
        .filter_map(|path| {
            Some((
                path.strip_suffix("index.html")?.to_owned(),
                text(site, path),
            ))
        })
        .collect()
}

/// Every value between `start` and `end`.
fn between<'a>(html: &'a str, start: &str, end: &str) -> Vec<&'a str> {
    html.split(start)
        .skip(1)
        .map(|rest| rest.split(end).next().expect("split yields a value"))
        .collect()
}

/// Resolve a relative link against the directory URL `page`.
fn resolve(page: &str, link: &str) -> String {
    let mut parts: Vec<&str> = page.trim_end_matches('/').split('/').collect();
    let mut link = link;
    while let Some(rest) = link.strip_prefix("../") {
        parts.pop().expect("link stays inside the site");
        link = rest;
    }
    parts.push(link);
    parts.join("/")
}

#[test]
fn covers_every_unit_and_is_deterministic() {
    let report = GuideReport::bundled();
    let site = build(&report).unwrap();
    let units = PatchData::bundled().units.len();
    assert_eq!(report.units.len(), units);
    assert_eq!(pages(&site).len(), units + 1);
    assert_eq!(build(&GuideReport::bundled()).unwrap(), site);
}

#[test]
fn internal_links_and_anchors_resolve() {
    let site = build(&GuideReport::bundled()).unwrap();
    let pages = pages(&site);
    let mut linked = BTreeSet::new();
    for (page, html) in &pages {
        let links = between(html, "href=\"", "\"").into_iter();
        for link in links.chain(between(html, "src=\"", "\"")) {
            if link.starts_with("https://") {
                continue;
            }
            assert!(!link.starts_with('/'), "{page} links to {link}");
            let (path, anchor) = link.split_once('#').unwrap_or((link, ""));
            let target = if path.is_empty() {
                page.clone()
            } else {
                resolve(page, path)
            };
            // The app itself is served from the root next to the guide.
            if target.is_empty() {
                continue;
            }
            if target.ends_with('/') {
                let html = pages
                    .get(&target)
                    .unwrap_or_else(|| panic!("{page} links to missing {target}"));
                assert!(
                    anchor.is_empty() || html.contains(&format!("id=\"{anchor}\"")),
                    "{page} links to missing {target}#{anchor}"
                );
                linked.insert(target);
            } else {
                assert!(site.files().contains_key(&target), "{page} needs {target}");
            }
        }
    }
    assert_eq!(linked, pages.into_keys().collect());
}

#[test]
fn sitemap_and_robots_list_every_page() {
    let site = build(&GuideReport::bundled()).unwrap();
    let sitemap = text(&site, "guide/sitemap.xml");
    let listed: BTreeSet<_> = between(&sitemap, "<loc>", "</loc>")
        .into_iter()
        .map(str::to_owned)
        .collect();
    let expected: BTreeSet<_> = pages(&site)
        .into_keys()
        .map(|path| format!("{BASE}/{path}"))
        .collect();
    assert_eq!(listed, expected);
    assert!(text(&site, "robots.txt").contains(&format!("Sitemap: {BASE}/guide/sitemap.xml\n")));
}

#[test]
fn pages_have_unique_metadata_and_state_their_build() {
    let report = GuideReport::bundled();
    let site = build(&report).unwrap();
    let pages = pages(&site);
    let (mut titles, mut descriptions) = (BTreeSet::new(), BTreeSet::new());
    for (path, html) in &pages {
        assert_eq!(html.matches("<h1").count(), 1, "{path}");
        titles.insert(between(html, "<title>", "</title>")[0]);
        let description = between(html, "name=\"description\" content=\"", "\"")[0];
        assert!(description.len() <= 200, "{path}: {}", description.len());
        descriptions.insert(description);
        assert_eq!(
            between(html, "rel=\"canonical\" href=\"", "\""),
            [format!("{BASE}/{path}")]
        );
        assert!(html.contains(&format!(
            "Data from game build <strong>{}</strong>.",
            report.catalog_build
        )));
    }
    assert_eq!(
        (titles.len(), descriptions.len()),
        (pages.len(), pages.len())
    );
}

#[test]
fn techs_without_guidance_get_facts_and_no_verdict() {
    let report = GuideReport::bundled();
    let site = build(&report).unwrap();
    for unit in &report.units {
        let html = text(&site, &format!("guide/{}/index.html", unit.slug));
        for tech in &unit.techs {
            assert!(html.contains(&tech.tech.name), "{}", tech.id);
            assert_eq!(
                html.contains(&format!("id=\"tech-{}\"", tech.id)),
                tech.has_guidance(),
                "{}",
                tech.id
            );
        }
        if !unit.techs.iter().any(|tech| tech.has_guidance()) {
            assert!(html.contains("makes no recommendation"), "{}", unit.slug);
        }
    }
}

#[test]
fn hostile_catalog_text_is_escaped() {
    const EVIL: &str = "\"><script>alert(1)</script>&'";
    let mut patch = PatchData::bundled().clone();
    patch.version = EVIL.to_owned();
    let unit = patch.units.values_mut().next().unwrap();
    unit.name = format!("Unit{EVIL}");
    unit.roles.push(EVIL.to_owned());
    let tech = unit.techs.values_mut().next().unwrap();
    tech.name = EVIL.to_owned();
    tech.added_roles.push(EVIL.to_owned());
    let sources = GuideSources {
        patch: &patch,
        ..GuideSources::bundled()
    };
    let site = build(&GuideReport::new(sources)).unwrap();
    for (path, html) in pages(&site) {
        assert!(!html.contains("<script>"), "{path}");
        assert!(!html.contains(EVIL), "{path}");
        for script in between(&html, "<script", "</script>") {
            assert!(
                script.starts_with(" type=\"application/ld+json\">"),
                "{path}"
            );
            assert!(!script.contains('<'), "{path}");
        }
    }
    let page = text(&site, "guide/unit-script-alert-1-script/index.html");
    assert!(page.contains("&lt;script&gt;alert(1)"));
}

#[test]
fn duplicate_slugs_are_rejected() {
    let mut patch = PatchData::bundled().clone();
    patch.units.get_mut("1").unwrap().name = "steel ball".to_owned();
    let sources = GuideSources {
        patch: &patch,
        ..GuideSources::bundled()
    };
    let error = build(&GuideReport::new(sources)).unwrap_err();
    assert!(matches!(error, SiteError::DuplicateSlug(slug) if slug == "steel-ball"));
}

#[test]
fn write_replaces_only_a_generated_guide() {
    let out = tempfile::tempdir().unwrap();
    let site = build(&GuideReport::bundled()).unwrap();
    let app = out.path().join("index.html");
    std::fs::write(&app, "app").unwrap();
    site.write(out.path()).unwrap();
    let stale = out.path().join("guide/old/index.html");
    std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
    std::fs::write(&stale, "old").unwrap();
    site.write(out.path()).unwrap();
    assert!(!stale.exists());
    assert_eq!(std::fs::read_to_string(app).unwrap(), "app");
    for (path, contents) in site.files() {
        assert_eq!(&std::fs::read(out.path().join(path)).unwrap(), contents);
    }

    let foreign = tempfile::tempdir().unwrap();
    std::fs::create_dir(foreign.path().join("guide")).unwrap();
    assert!(matches!(
        site.write(foreign.path()),
        Err(SiteError::ForeignOutput(_))
    ));
}
