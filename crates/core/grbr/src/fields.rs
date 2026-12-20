//! Typed source values before version normalization. Paths use expanded XML names.
use crate::ReplayDocument;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

static TYPES: LazyLock<BTreeMap<&str, &str>> = LazyLock::new(|| {
    include_str!("fields.tsv")
        .lines()
        .map(|line| line.split_once('\t').expect("field schema row"))
        .collect()
});

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReplayValue<'a> {
    Group,
    Empty,
    Text(&'a str),
    Integer(i64),
    Unsigned(u64),
    Number(f64),
    Boolean(bool),
    /// An unfamiliar path or a formerly empty field with new content.
    Unknown(&'a str),
    /// A known field whose value violates its recorded type.
    Invalid(&'a str),
}

fn decode<'a>(path: &str, text: &'a str, children: bool) -> ReplayValue<'a> {
    let Some(kind) = TYPES.get(path) else {
        return ReplayValue::Unknown(text);
    };
    let trimmed = text.trim();
    if children {
        return if *kind == "group" && trimmed.is_empty() {
            ReplayValue::Group
        } else {
            ReplayValue::Invalid(text)
        };
    }
    if trimmed.is_empty() {
        return ReplayValue::Empty;
    }
    match *kind {
        "text" => Some(ReplayValue::Text(text)),
        "int" => trimmed.parse().ok().map(ReplayValue::Integer),
        "uint" => trimmed.parse().ok().map(ReplayValue::Unsigned),
        "float" => trimmed
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(ReplayValue::Number),
        "bool" => match trimmed {
            "1" | "true" | "True" => Some(ReplayValue::Boolean(true)),
            "0" | "false" | "False" => Some(ReplayValue::Boolean(false)),
            _ => None,
        },
        "empty" => Some(ReplayValue::Unknown(text)),
        _ => None,
    }
    .unwrap_or(ReplayValue::Invalid(text))
}

fn qualified(ns: Option<&str>, local: &str) -> String {
    ns.map_or_else(|| local.into(), |uri| format!("{{{uri}}}{local}"))
}

impl ReplayDocument<'_> {
    /// Visit every occurrence in source order, including repeated elements and attributes.
    /// The original XML remains available for lexical details and mixed content.
    pub fn visit_fields(&self, mut visit: impl FnMut(&str, ReplayValue<'_>)) {
        let tree = roxmltree::Document::parse(self.xml()).expect("validated replay XML");
        fn walk(
            n: roxmltree::Node<'_, '_>,
            path: &mut String,
            visit: &mut impl FnMut(&str, ReplayValue<'_>),
        ) {
            let start = path.len();
            path.push('/');
            path.push_str(&qualified(n.tag_name().namespace(), n.tag_name().name()));
            let text = n
                .children()
                .filter(|c| c.is_text())
                .filter_map(|c| c.text())
                .collect::<String>();
            visit(
                path,
                decode(path, &text, n.children().any(|c| c.is_element())),
            );
            for attr in n.attributes() {
                let key = format!("{path}/@{}", qualified(attr.namespace(), attr.name()));
                visit(&key, decode(&key, attr.value(), false));
            }
            for child in n.children().filter(roxmltree::Node::is_element) {
                walk(child, path, visit);
            }
            path.truncate(start);
        }
        walk(tree.root_element(), &mut String::new(), &mut visit);
    }

    pub fn paths(&self) -> BTreeSet<String> {
        let mut paths = BTreeSet::new();
        self.visit_fields(|path, _| {
            paths.insert(path.to_owned());
        });
        paths
    }
}
