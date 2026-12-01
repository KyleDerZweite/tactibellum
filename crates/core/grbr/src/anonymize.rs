//! Remove player identifiers from a replay so it can be shared or used as a fixture.
//!
//! The native wrapper around the XML also carries player IDs and names, so only the XML is kept.
//! Player IDs become `900101`, `900102`, …, names `Player A`, `Player B`, …, the match ID
//! `20260101--00000001` and the start time `0`. Nameless records are game bots and stay as they are.

use crate::xml::parse_document;
use crate::{ReplayError, envelope};

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn replace_element(xml: &str, tag: &str, from: &str, to: &str) -> String {
    xml.replace(
        &format!("<{tag}>{from}</{tag}>"),
        &format!("<{tag}>{to}</{tag}>"),
    )
}

fn player_label(index: usize) -> String {
    let letter = u8::try_from(index)
        .ok()
        .filter(|i| *i < 26)
        .map_or('?', |i| char::from(b'A' + i));
    format!("Player {letter}")
}

/// The replay's XML with player IDs, player names, the match ID and the start time replaced.
/// Fails if an original ID or name would remain anywhere in the output.
pub fn anonymize(input: &[u8]) -> Result<String, ReplayError> {
    let xml = envelope::xml_text(input)?;
    let root = parse_document(xml)?;
    let players: Vec<(String, String)> = root
        .child("playerRecords")
        .into_iter()
        .flat_map(|p| p.children_named("PlayerRecord"))
        .map(|p| {
            (
                p.field("id").unwrap_or_default().to_owned(),
                p.field("name").unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let info = root.child("BattleInfo");
    let mut out = xml.to_owned();
    for (field, value) in [("BattleID", "20260101--00000001"), ("StartTime", "0")] {
        if let Some(original) = info.and_then(|i| i.field(field)) {
            out = replace_element(&out, field, &escape(original), value);
        }
    }
    // Only the first `id` and `name` of each player record identify the player; units have IDs too.
    let mut search = 0;
    for (i, (id, name)) in players.iter().enumerate() {
        let Some(start) = out[search..].find("<PlayerRecord>").map(|p| p + search) else {
            break;
        };
        let head_end = ["<seed>", "<playerRoundRecords>", "</PlayerRecord>"]
            .iter()
            .filter_map(|tag| out[start..].find(tag))
            .min()
            .map_or(out.len(), |e| e + start);
        let mut head = out[start..head_end].to_owned();
        if name.is_empty() {
            search = head_end;
            continue;
        }
        head = head.replacen(
            &format!("<id>{}</id>", escape(id)),
            &format!("<id>{}</id>", 900_101 + i),
            1,
        );
        head = head.replacen(
            &format!("<name>{}</name>", escape(name)),
            &format!("<name>{}</name>", player_label(i)),
            1,
        );
        out.replace_range(start..head_end, &head);
        search = start + head.len();
    }
    for (id, name) in players.iter().filter(|(_, name)| !name.is_empty()) {
        let leaks = [id, name]
            .into_iter()
            .filter(|v| !v.is_empty())
            .any(|v| out.contains(v.as_str()) || out.contains(&escape(v)));
        if leaks {
            return Err(ReplayError::IdentifierRemains);
        }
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
    fn refuses_when_a_name_appears_elsewhere() {
        let xml = "<BattleRecord><playerRecords><PlayerRecord><id>281474976700000001</id><name>Kyle</name></PlayerRecord></playerRecords><note>Kyle</note></BattleRecord>";
        assert_eq!(
            anonymize(xml.as_bytes()),
            Err(ReplayError::IdentifierRemains)
        );
    }
}
