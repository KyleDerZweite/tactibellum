//! An owned XML element tree with the lenient field readers the reducer needs.

use serde::Serialize;

use crate::ReplayError;

/// Deepest element nesting accepted. Real replays stay below 20.
pub const MAX_DEPTH: usize = 48;

/// One XML element. Attribute names drop their namespace prefix (`xsi:type` becomes `type`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Element {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<(String, String)>,
    /// Direct text content, untrimmed.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Element>,
}

impl Element {
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// Trimmed text, or `None` when empty.
    pub fn value(&self) -> Option<&str> {
        let text = self.text.trim();
        (!text.is_empty()).then_some(text)
    }

    /// Trimmed text of the first child called `name`.
    pub fn field(&self, name: &str) -> Option<&str> {
        self.child(name)?.value()
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.children.iter_mut().find(|c| c.name == name)
    }

    /// An element with only text, e.g. `<round>2</round>`.
    pub fn leaf(name: &str, text: &str) -> Element {
        Element {
            name: name.to_owned(),
            text: text.to_owned(),
            ..Element::default()
        }
    }

    /// Replace the first child called `name`, or append it.
    pub fn set_child(&mut self, child: Element) {
        match self.child_mut(&child.name) {
            Some(existing) => *existing = child,
            None => self.children.push(child),
        }
    }

    pub fn remove_child(&mut self, name: &str) -> Option<Element> {
        let i = self.children.iter().position(|c| c.name == name)?;
        Some(self.children.remove(i))
    }

    /// Non-empty texts of the children called `name`, e.g. the `<int>` list of `<officers>`.
    pub fn values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.children_named(name).filter_map(Element::value)
    }
}

/// A finite number.
pub fn number(text: Option<&str>) -> Option<f64> {
    text?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A non-negative integer that a double represents exactly.
pub fn index(text: Option<&str>) -> Option<u64> {
    const MAX_SAFE: f64 = 9_007_199_254_740_991.0;
    number(text)
        .filter(|v| *v >= 0.0 && v.fract() == 0.0 && *v <= MAX_SAFE)
        .map(|v| v as u64)
}

/// `<x>` and `<y>` children of `element`.
pub fn position(element: Option<&Element>) -> Option<tb_domain::Position> {
    let element = element?;
    Some(tb_domain::Position {
        x: number(element.field("x"))?,
        y: number(element.field("y"))?,
    })
}

/// Degrees for a replay `IsRotate` flag.
pub fn orientation(text: Option<&str>) -> Option<f64> {
    match text? {
        "true" => Some(90.0),
        "false" => Some(0.0),
        _ => None,
    }
}

fn has_dtd(xml: &str) -> bool {
    let bytes = xml.as_bytes();
    bytes
        .windows(2)
        .enumerate()
        .filter(|(_, w)| *w == b"<!")
        .any(|(i, _)| {
            let rest = xml[i + 2..].trim_start();
            let word = rest.get(..7).unwrap_or(rest).to_ascii_uppercase();
            let ends = |len: usize| {
                rest.as_bytes()
                    .get(len)
                    .is_none_or(|b| !b.is_ascii_alphanumeric())
            };
            (word.starts_with("DOCTYPE") && ends(7)) || (word.starts_with("ENTITY") && ends(6))
        })
}

fn convert(node: roxmltree::Node<'_, '_>, depth: usize) -> Result<Element, ReplayError> {
    if depth > MAX_DEPTH {
        return Err(ReplayError::TooDeep { limit: MAX_DEPTH });
    }
    let mut element = Element {
        name: node.tag_name().name().to_owned(),
        attributes: node
            .attributes()
            .map(|a| (a.name().to_owned(), a.value().to_owned()))
            .collect(),
        ..Element::default()
    };
    for child in node.children() {
        if child.is_element() {
            element.children.push(convert(child, depth + 1)?);
        } else if child.is_text() {
            element.text.push_str(child.text().unwrap_or_default());
        }
    }
    Ok(element)
}

/// Parse a document and return its root element.
pub fn parse_document(xml: &str) -> Result<Element, ReplayError> {
    if has_dtd(xml) {
        return Err(ReplayError::Dtd);
    }
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        ..Default::default()
    };
    let document = roxmltree::Document::parse_with_options(xml, options)
        .map_err(|e| ReplayError::Malformed { line: e.pos().row })?;
    convert(document.root_element(), 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_are_lenient() {
        assert_eq!(index(Some(" 3 ")), Some(3));
        assert_eq!(index(Some("2.0")), Some(2));
        assert_eq!(index(Some("-1")), None);
        assert_eq!(index(Some("1.5")), None);
        assert_eq!(number(Some("NaN")), None);
        assert_eq!(orientation(Some("true")), Some(90.0));
    }

    #[test]
    fn rejects_declarations_and_deep_nesting() {
        assert_eq!(parse_document("<!DOCTYPE a><a/>"), Err(ReplayError::Dtd));
        assert_eq!(
            parse_document("<! entity x 'y'><a/>"),
            Err(ReplayError::Dtd)
        );
        let deep = format!(
            "{}{}",
            "<a>".repeat(MAX_DEPTH + 1),
            "</a>".repeat(MAX_DEPTH + 1)
        );
        assert_eq!(
            parse_document(&deep),
            Err(ReplayError::TooDeep { limit: MAX_DEPTH })
        );
        assert!(matches!(
            parse_document("<a><b></a>"),
            Err(ReplayError::Malformed { line: 1 })
        ));
    }

    #[test]
    fn keeps_text_attributes_and_children() {
        let root = parse_document(
            r#"<r xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><a xsi:type="T"> 1 &amp; 2 </a><tech data="7"/></r>"#,
        )
        .unwrap();
        assert_eq!(root.field("a"), Some("1 & 2"));
        assert_eq!(root.child("a").unwrap().attr("type"), Some("T"));
        assert_eq!(root.child("tech").unwrap().attr("data"), Some("7"));
    }
}
