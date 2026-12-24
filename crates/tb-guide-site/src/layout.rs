//! Document shell and the pieces both page types share.

use maud::{DOCTYPE, Html, html};
use serde_json::Value;
use tb_analysis::GuideReport;

use crate::base_url::BaseUrl;

static APP_STYLE: &str = include_str!("../../../apps/web/styles/tokens.css");
static GUIDE_STYLE: &str = include_str!("guide.css");

/// What search engines and link previews read, plus the page's place in the site.
pub(crate) struct PageMeta<'a> {
    /// Path below the base URL with a trailing slash, e.g. `guide/fortress/`.
    pub(crate) path: &'a str,
    pub(crate) title: &'a str,
    pub(crate) description: &'a str,
    /// Preview image path below the base URL.
    pub(crate) image: Option<&'a str>,
    pub(crate) json_ld: Option<&'a Value>,
}

/// Portrait path below the base URL.
pub(crate) fn art_path(slug: &str) -> String {
    format!("guide/art/{slug}.webp")
}

/// The app's design tokens followed by the guide's own rules.
pub(crate) fn stylesheet() -> String {
    format!("{}\n\n{GUIDE_STYLE}", design_tokens())
}

fn design_tokens() -> &'static str {
    let start = APP_STYLE
        .find(":root {")
        .expect("app style defines its tokens in :root");
    let block = &APP_STYLE[start..];
    let end = block.find("\n}").expect(":root block is closed");
    &block[..end + 2]
}

pub(crate) fn page(meta: &PageMeta<'_>, base_url: &BaseUrl, content: &Html) -> Html {
    // Links stay relative so the output also works below a path prefix.
    let root = "../".repeat(meta.path.matches('/').count());
    let canonical = base_url.join(meta.path);
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (meta.title) }
                meta name="description" content=(meta.description);
                link rel="canonical" href=(canonical);
                meta property="og:type" content="website";
                meta property="og:site_name" content="Tactibellum";
                meta property="og:title" content=(meta.title);
                meta property="og:description" content=(meta.description);
                meta property="og:url" content=(canonical);
                @if let Some(image) = meta.image {
                    meta property="og:image" content=(base_url.join(image));
                }
                meta name="twitter:card" content="summary";
                link rel="stylesheet" href={ (root) "guide/guide.css" };
                @if let Some(json_ld) = meta.json_ld {
                    script type="application/ld+json" { (script_json(json_ld)) }
                }
            }
            body {
                a.skip href="#main" { "Skip to content" }
                header.site-header {
                    a.brand href=(root) { "Tactibellum" }
                    nav aria-label="Site" {
                        a href={ (root) "guide/" } { "Tech guide" }
                        a.app-link href=(root) { "Open the app" }
                    }
                }
                main #main { (content) }
                footer {
                    p {
                        "Tactibellum is an unofficial fan project. Mechabellum and its artwork "
                        "belong to their respective rights holders."
                    }
                }
            }
        }
    }
}

/// JSON for a `<script>` element. `<` is escaped so data cannot close the element.
fn script_json(value: &Value) -> Html {
    Html::from_already_escaped(value.to_string().replace('<', "\\u003c"))
}

pub(crate) fn build_notice(report: &GuideReport<'_>) -> Html {
    html! {
        p.build-notice {
            "Data from game build " strong { (report.catalog_build) }
            ". Costs, effects and matchups can differ in other builds."
        }
    }
}

pub(crate) fn data_notes(report: &GuideReport<'_>) -> Html {
    html! {
        section #data {
            h2 { "About this data" }
            ul {
                li {
                    "Costs, stats and effects come from the game files of build "
                    (report.catalog_build)
                    ". Tech costs leave out the surcharge for techs you already researched."
                }
                li {
                    "Pick notes, placement tips and roles are written by the Tactibellum project. "
                    "So are the counter rules the app uses to suggest techs. None of them are win "
                    "rates."
                }
                li {
                    "Counter scores run from 1 (situational) to 5 (hard counter). They were set by "
                    "hand, last checked for build " (report.matrix_build) ", and "
                    "assume units without techs. Two units can answer each other, depending on "
                    "position and timing."
                }
                li {
                    "“No stat change” means the tech works through something other than a stat, "
                    "such as a new ability. The pick note says what it is good for."
                }
            }
        }
    }
}

pub(crate) fn supply(cost: Option<f64>) -> String {
    cost.map_or_else(|| "Unknown".to_owned(), |cost| format!("{cost:.0}"))
}

/// Escaped text with catalog unit names linked to their pages. `current` is the slug of the page
/// the text appears on, or `None` for the index.
pub(crate) fn prose(report: &GuideReport<'_>, current: Option<&str>, text: &str) -> Html {
    let prefix = if current.is_some() { "../" } else { "" };
    let mut parts = Vec::new();
    let (mut plain_from, mut at) = (0, 0);
    while let Some(next) = text[at..].chars().next() {
        let starts_word = !text[..at].ends_with(char::is_alphanumeric);
        let found = report
            .units
            .iter()
            .filter(|_| starts_word)
            .filter_map(|unit| Some((unit, name_length(&text[at..], &unit.unit.name)?)))
            .max_by_key(|(_, length)| *length);
        let Some((unit, length)) = found else {
            at += next.len_utf8();
            continue;
        };
        if current != Some(unit.slug.as_str()) {
            parts.push((&text[plain_from..at], Some((unit, &text[at..at + length]))));
            plain_from = at + length;
        }
        at += length;
    }
    html! {
        @for (plain, link) in parts {
            (plain)
            @if let Some((unit, label)) = link {
                a href={ (prefix) (unit.slug) "/" } { (label) }
            }
        }
        (text[plain_from..])
    }
}

/// Bytes of `name` at the start of `text`, including a plural ending, when it is a whole word.
fn name_length(text: &str, name: &str) -> Option<usize> {
    let rest = text.strip_prefix(name).filter(|_| !name.is_empty())?;
    ["", "s", "es"]
        .into_iter()
        .find(|ending| {
            rest.strip_prefix(ending)
                .is_some_and(|after| !after.starts_with(char::is_alphanumeric))
        })
        .map(|ending| name.len() + ending.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_the_guide_uses_exists_in_the_app_style() {
        let tokens = design_tokens();
        let used: Vec<_> = GUIDE_STYLE
            .split("var(")
            .skip(1)
            .filter_map(|rest| rest.split([')', ',']).next())
            .collect();
        assert!(!used.is_empty());
        for token in used {
            assert!(tokens.contains(&format!("{token}:")), "{token}");
        }
    }

    #[test]
    fn prose_links_whole_unit_names_except_the_current_page() {
        let report = GuideReport::bundled();
        let link = |current, text| prose(&report, current, text).into_string();
        assert_eq!(
            link(Some("fortress"), "Steel Balls & Fortress vs. Fangs"),
            "<a href=\"../steel-ball/\">Steel Balls</a> &amp; Fortress vs. \
             <a href=\"../fang/\">Fangs</a>"
        );
        assert_eq!(
            link(None, "Wasp, Waspish <Rhino>"),
            "<a href=\"wasp/\">Wasp</a>, Waspish &lt;<a href=\"rhino/\">Rhino</a>&gt;"
        );
    }

    #[test]
    fn json_ld_cannot_close_its_script_element() {
        let json = script_json(&serde_json::json!({ "name": "</script><b>" })).into_string();
        assert!(!json.contains('<'));
        let parsed: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["name"], "</script><b>");
    }
}
