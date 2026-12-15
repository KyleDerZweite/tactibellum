//! Remove player identifiers from a replay so it can be shared or used as a fixture.
//!
//! The native wrapper around the XML also carries player IDs and names, so only the XML is kept.
//! Player IDs become `900101`, `900102`, …, names `Player A`, `Player B`, …, the match ID
//! `20260101--00000001` and the start time `0`. Nameless records are game bots and stay as they are.

use crate::{ReplayError, envelope};

/// Shared replacement ID. It cannot identify a unique match for deduplication.
pub const BATTLE_ID: &str = "20260101--00000001";

fn player_label(index: usize) -> String {
    let letter = u8::try_from(index)
        .ok()
        .filter(|i| *i < 26)
        .map_or('?', |i| char::from(b'A' + i));
    format!("Player {letter}")
}

fn parse(xml: &str) -> Result<roxmltree::Document<'_>, ReplayError> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(xml, options)
        .map_err(|e| ReplayError::Malformed { line: e.pos().row })
}

fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

/// Decoded, trimmed text of an element.
fn text(node: roxmltree::Node<'_, '_>) -> String {
    node.children()
        .filter(|c| c.is_text())
        .filter_map(|c| c.text())
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The replay's XML with player IDs, player names, the match ID and the start time replaced.
/// Fields are located by parsing, and the result is parsed again: the call fails if an original
/// ID or name remains in any decoded text or attribute.
pub fn anonymize(input: &[u8]) -> Result<String, ReplayError> {
    let xml = envelope::xml_text(input)?;
    let document = parse(xml)?;
    let root = document.root_element();
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut secrets = Vec::new();
    let mut replace = |node: roxmltree::Node<'_, '_>, value: &str| {
        let tag = node.tag_name().name();
        edits.push((node.range(), format!("<{tag}>{value}</{tag}>")));
    };
    if let Some(info) = child(root, "BattleInfo") {
        for (field, value) in [("BattleID", BATTLE_ID), ("StartTime", "0")] {
            if let Some(node) = child(info, field) {
                replace(node, value);
            }
        }
    }
    let players = child(root, "playerRecords")
        .into_iter()
        .flat_map(|p| p.children().filter(|c| c.has_tag_name("PlayerRecord")));
    // Nameless records are game bots; their short IDs also name units.
    for (i, player) in players
        .filter(|p| child(*p, "name").is_some_and(|n| !text(n).is_empty()))
        .enumerate()
    {
        for (field, value) in [("id", (900_101 + i).to_string()), ("name", player_label(i))] {
            if let Some(node) = child(player, field) {
                secrets.push(text(node));
                replace(node, &value);
            }
        }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut out = xml.to_owned();
    for (range, value) in edits {
        out.replace_range(range, &value);
    }

    let check = parse(&out)?;
    // The raw output keeps declarations, processing instructions, comments, CDATA and names
    // verbatim, so it must not contain an original value. Character references can only hide one
    // in decoded element text, attribute values or namespace URIs, which are checked separately.
    let found = |v: &str| {
        secrets
            .iter()
            .any(|s| !s.is_empty() && v.contains(s.as_str()))
    };
    let leaks = found(&out)
        || check.descendants().any(|node| {
            (node.is_element() && found(&text(node)))
                || node.attributes().any(|a| found(a.value()))
                || node.namespaces().any(|n| found(n.uri()))
        });
    let info = child(check.root_element(), "BattleInfo");
    let field = |name| info.and_then(|i| child(i, name)).map(text);
    let renamed = field("BattleID").is_none_or(|v| v == BATTLE_ID)
        && field("StartTime").is_none_or(|v| v == "0");
    if leaks || !renamed {
        return Err(ReplayError::IdentifierRemains);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_identifiers_and_drops_the_wrapper() {
        let xml = "<BattleRecord><BattleInfo><BattleID>20261129--67952890</BattleID><StartTime>1790195131</StartTime></BattleInfo><playerRecords>\
            <PlayerRecord><id>281474976711613379</id><name>K&amp;y</name></PlayerRecord>\
            <PlayerRecord><id>281474976711590362</id><name>Trype</name></PlayerRecord></playerRecords></BattleRecord>";
        let mut wrapped = b"\x00\x01binary Trype 281474976711590362\x00".to_vec();
        wrapped.extend_from_slice(xml.as_bytes());
        wrapped.extend_from_slice(b"\x00Trype\x0b");
        let out = anonymize(&wrapped).unwrap();
        for leaked in [
            "Trype",
            "K&amp;y",
            "281474976711613379",
            "67952890",
            "1790195131",
        ] {
            assert!(!out.contains(leaked), "{leaked}");
        }
        assert!(out.contains("<id>900102</id><name>Player B</name>"));
        assert!(out.starts_with("<BattleRecord>"));
    }

    #[test]
    fn replaces_character_references_and_padded_values() {
        let xml = "<BattleRecord><BattleInfo><BattleID> 20261129--67952890 </BattleID></BattleInfo><playerRecords>\
            <PlayerRecord><id> 281474976711613379 </id><name>&#84;rype</name></PlayerRecord></playerRecords></BattleRecord>";
        let out = anonymize(xml.as_bytes()).unwrap();
        for leaked in ["&#84;rype", "Trype", "281474976711613379", "67952890"] {
            assert!(!out.contains(leaked), "{leaked}");
        }
    }

    #[test]
    fn ignores_comments_inside_names() {
        let xml = "<BattleRecord><playerRecords><PlayerRecord><id>281474976700000001</id><name>Tr<!--x-->ype</name></PlayerRecord></playerRecords><note>Trype</note></BattleRecord>";
        assert_eq!(
            anonymize(xml.as_bytes()),
            Err(ReplayError::IdentifierRemains)
        );
    }

    #[test]
    fn refuses_a_name_kept_in_a_comment() {
        let xml = "<BattleRecord><playerRecords><PlayerRecord><id>281474976700000001</id><name>Trype</name></PlayerRecord></playerRecords><!--Trype--></BattleRecord>";
        assert_eq!(
            anonymize(xml.as_bytes()),
            Err(ReplayError::IdentifierRemains)
        );
    }

    #[test]
    fn refuses_identifiers_kept_in_markup() {
        let player = "<playerRecords><PlayerRecord><id>281474976700000001</id><name>Trype</name></PlayerRecord></playerRecords>";
        for xml in [
            format!(
                "<?xml version=\"1.0\" encoding=\"Trype\"?><BattleRecord>{player}</BattleRecord>"
            ),
            format!("<BattleRecord>{player}<?Trype 281474976700000001?></BattleRecord>"),
            format!("<BattleRecord xmlns:Trype=\"urn:x\">{player}</BattleRecord>"),
            format!("<BattleRecord>{player}<Trype a=\"1\"/></BattleRecord>"),
            format!("<BattleRecord>{player}<![CDATA[Trype]]></BattleRecord>"),
            format!("<BattleRecord xmlns:x=\"urn:&#84;rype\">{player}</BattleRecord>"),
        ] {
            assert_eq!(
                anonymize(xml.as_bytes()),
                Err(ReplayError::IdentifierRemains),
                "{xml}"
            );
        }
    }

    #[test]
    fn refuses_when_a_name_appears_elsewhere() {
        let xml = "<BattleRecord><playerRecords><PlayerRecord><id>281474976700000001</id><name>Kyle</name></PlayerRecord></playerRecords><note>Kyle</note></BattleRecord>";
        assert_eq!(
            anonymize(xml.as_bytes()),
            Err(ReplayError::IdentifierRemains)
        );
    }
}
