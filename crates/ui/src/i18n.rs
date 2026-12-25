//! Interface language and translation lookup.
//!
//! Messages are written in English in the code, and the English text is the key in
//! `data/i18n/<language>/*.json`. A test compares the marked messages with those files.
//!
//! - [`tr!`](crate::tr) for text written in the interface crates.
//! - [`translate`] for a fixed string from another crate, marked there with `msg!` or loaded
//!   from the bundled notes.
//! - [`render`] for a [`Text`] from another crate.
//!
//! Lookups do not subscribe to anything. The app rebuilds its views when the language changes,
//! and a memo outside the views that stores display text has to track the language itself.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use tb_domain::Text;

static APP_DE: &str = include_str!("../../../data/i18n/de/app.json");
static GAME_DE: &str = include_str!("../../../data/i18n/de/game.json");

static GERMAN: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    German,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::German];

    /// BCP 47 code for `<html lang>` and storage.
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::German => "de",
        }
    }

    /// The language's own name.
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::German => "Deutsch",
        }
    }

    /// Match a tag such as `de-AT`; `None` for languages without a translation.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let primary = tag.split(['-', '_']).next().unwrap_or_default();
        Self::ALL
            .into_iter()
            .find(|language| primary.eq_ignore_ascii_case(language.code()))
    }
}

pub fn set_language(language: Language) {
    GERMAN.store(language == Language::German, Ordering::Relaxed);
}

type Messages = HashMap<&'static str, &'static str>;

fn german() -> &'static Messages {
    static CELL: OnceLock<Messages> = OnceLock::new();
    CELL.get_or_init(|| {
        let mut messages = parse(APP_DE);
        messages.extend(parse(GAME_DE));
        messages
    })
}

fn parse(json: &'static str) -> Messages {
    let messages: HashMap<String, String> =
        serde_json::from_str(json).expect("bundled translations are valid");
    messages
        .into_iter()
        .map(|(source, translation)| (&*source.leak(), &*translation.leak()))
        .collect()
}

/// The text in the current language, or `source` when it has no translation.
pub fn translate(source: &str) -> &str {
    if !GERMAN.load(Ordering::Relaxed) {
        return source;
    }
    german().get(source).copied().unwrap_or(source)
}

/// A message from another crate in the current language.
pub fn render(text: &Text) -> String {
    text.render(&|template| translate(template))
}

/// Translate text written in place: `tr!("Settings")` is a `&'static str`,
/// `tr!("Round {}", number)` a `String`.
#[macro_export]
macro_rules! tr {
    ($text:literal) => {
        $crate::i18n::translate_static($text)
    };
    ($template:literal, $($arg:expr),+ $(,)?) => {
        $crate::i18n::render(&tb_domain::text!($template, $($arg),+))
    };
}

/// [`translate`] for string literals, used by [`tr!`](crate::tr).
pub fn translate_static(source: &'static str) -> &'static str {
    translate(source)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};

    use tb_analysis::counter_matrix::CounterMatrix;
    use tb_domain::TechNotesData;
    use tb_domain::wiki::WikiData;

    use super::*;

    fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().is_none_or(|name| name != "target") {
                    rust_files(&path, out);
                }
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    /// The string literal at the start of `source`.
    fn literal(source: &str) -> Option<String> {
        let mut chars = source.trim_start().strip_prefix('"')?.chars().peekable();
        let mut out = String::new();
        loop {
            match chars.next()? {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    '\n' => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                    'n' => out.push('\n'),
                    c @ ('"' | '\\') => out.push(c),
                    c => panic!("unsupported escape \\{c} in a message"),
                },
                c => out.push(c),
            }
        }
    }

    fn marked_messages() -> BTreeSet<String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = Vec::new();
        for dir in ["apps", "crates"] {
            rust_files(&root.join(dir), &mut files);
        }
        let mut messages = BTreeSet::new();
        for file in files {
            // These two files define the macros and show examples.
            if file.ends_with("ui/src/i18n.rs") || file.ends_with("domain/src/text.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&file).unwrap();
            for marker in ["tr!(", "msg!(", "text!("] {
                messages.extend(
                    source
                        .match_indices(marker)
                        .filter(|(at, _)| {
                            !source[..*at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
                        })
                        .filter_map(|(at, _)| literal(&source[at + marker.len()..])),
                );
            }
        }
        messages
    }

    fn game_messages() -> BTreeSet<String> {
        let units = WikiData::bundled().units.values();
        let techs = TechNotesData::bundled().units.values();
        let matrix = CounterMatrix::bundled().units.values();
        units
            .filter_map(|unit| unit.placement.clone())
            .chain(
                techs
                    .flat_map(|techs| techs.values())
                    .flat_map(|note| [note.best_when.clone(), note.tradeoff.clone()]),
            )
            .chain(matrix.flat_map(|unit| {
                let countered = unit.countered_by.iter().map(|entry| entry.reason.clone());
                countered.chain(unit.avoid.iter().map(|entry| entry.reason.clone()))
            }))
            .collect()
    }

    /// Placeholders as argument indexes, sorted.
    fn placeholders(text: &str) -> Vec<usize> {
        let mut next = 0;
        let mut found: Vec<usize> = text
            .split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}'))
            .map(|(name, _)| {
                if name.is_empty() {
                    next += 1;
                    next - 1
                } else {
                    name.parse().expect("placeholders are {} or {0}")
                }
            })
            .collect();
        found.sort_unstable();
        found
    }

    fn check(file: &str, json: &str, expected: &BTreeSet<String>) {
        let translations: BTreeMap<String, String> = serde_json::from_str(json).unwrap();
        let known: BTreeSet<String> = translations.keys().cloned().collect();
        let missing: Vec<_> = expected.difference(&known).collect();
        let stale: Vec<_> = known.difference(expected).collect();
        assert!(
            missing.is_empty() && stale.is_empty(),
            "data/i18n/de/{file}\nwithout a translation: {missing:#?}\nno longer used: {stale:#?}"
        );
        for (source, translation) in &translations {
            assert!(!translation.trim().is_empty(), "empty: {source}");
            assert_eq!(
                placeholders(source),
                placeholders(translation),
                "placeholders differ: {source}"
            );
        }
    }

    #[test]
    fn german_app_messages_match_the_code() {
        check("app.json", APP_DE, &marked_messages());
    }

    #[test]
    fn german_game_messages_match_the_bundled_notes() {
        check("game.json", GAME_DE, &game_messages());
    }

    #[test]
    fn language_tags_match_by_primary_language() {
        assert_eq!(Language::from_tag("de-AT"), Some(Language::German));
        assert_eq!(Language::from_tag("en_US"), Some(Language::English));
        assert_eq!(Language::from_tag("fr"), None);
    }
}
