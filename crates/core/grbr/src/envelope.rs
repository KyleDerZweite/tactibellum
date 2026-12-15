//! Extract the BattleRecord XML from a replay file.
//!
//! Files are either plain UTF-8 XML (optionally with a BOM) or the native layout, where a binary
//! wrapper surrounds the XML.

use crate::ReplayError;

/// Largest accepted replay file.
pub const MAX_REPLAY_BYTES: usize = 8 * 1024 * 1024;

const CLOSE: &[u8] = b"</BattleRecord>";
const BOM: &[u8] = b"\xEF\xBB\xBF";

fn has_binary_bytes(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .any(|&b| (b < 32 && !matches!(b, b'\t' | b'\n' | b'\r')) || b >= 127)
}

/// Start of the XML: `<?xml` followed by whitespace, or `<BattleRecord` followed by whitespace
/// or `>`.
fn xml_start(bytes: &[u8]) -> Option<usize> {
    (0..bytes.len()).find(|&i| {
        let rest = &bytes[i..];
        let followed = |prefix: &[u8], ok: fn(u8) -> bool| {
            rest.starts_with(prefix) && rest.get(prefix.len()).is_some_and(|&b| ok(b))
        };
        followed(b"<?xml", |b| b.is_ascii_whitespace())
            || followed(b"<BattleRecord", |b| b.is_ascii_whitespace() || b == b'>')
    })
}

fn trim(text: &str) -> &str {
    text.trim_start_matches('\u{FEFF}').trim()
}

/// The XML text of a replay file.
pub fn xml_text(input: &[u8]) -> Result<&str, ReplayError> {
    if input.len() > MAX_REPLAY_BYTES {
        return Err(ReplayError::TooLarge);
    }
    let close = input.windows(CLOSE.len()).rposition(|w| w == CLOSE);
    if let (Some(open), Some(close)) = (xml_start(input), close) {
        let end = close + CLOSE.len();
        if close > open {
            let prefix = input[..open].strip_prefix(BOM).unwrap_or(&input[..open]);
            if has_binary_bytes(prefix) || has_binary_bytes(&input[end..]) {
                return std::str::from_utf8(&input[open..end])
                    .map_err(|_| ReplayError::InvalidUtf8);
            }
        }
    }
    std::str::from_utf8(input)
        .map(trim)
        .map_err(|_| ReplayError::InvalidUtf8)
}

/// Recover the complete prefix of a 1v1 replay captured during deployment.
/// Only remove a matching final checkpoint from all three streams when one
/// player has submitted no actions. The original bytes remain untouched.
pub fn before_incomplete_turn(input: &[u8]) -> Option<(String, u32)> {
    let xml = xml_text(input).ok()?;
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    let matches = root.children().find(|n| n.has_tag_name("matchDatas"))?;
    let last = matches
        .children()
        .rev()
        .find(|n| n.has_tag_name("MatchSnapshotData"))?;
    let number = |node: roxmltree::Node<'_, '_>| {
        node.children()
            .find(|n| n.has_tag_name("round"))?
            .text()?
            .trim()
            .parse::<u32>()
            .ok()
    };
    let round = number(last)?;
    if round < 2 {
        return None;
    }
    let mut ranges = vec![last.range()];
    let mut incomplete = false;
    let players = root.children().find(|n| n.has_tag_name("playerRecords"))?;
    for player in players
        .children()
        .filter(|n| n.has_tag_name("PlayerRecord"))
    {
        let rounds = player
            .children()
            .find(|n| n.has_tag_name("playerRoundRecords"))?;
        let turn = rounds
            .children()
            .rev()
            .find(|n| n.has_tag_name("PlayerRoundRecord"))?;
        if number(turn)? != round {
            return None;
        }
        let actions = turn.children().find(|n| n.has_tag_name("actionRecords"))?;
        incomplete |= !actions.children().any(|n| n.is_element());
        ranges.push(turn.range());
    }
    if !incomplete || ranges.len() != 3 {
        return None;
    }
    let mut prefix = xml.to_owned();
    ranges.sort_by_key(|r| std::cmp::Reverse(r.start));
    for range in ranges {
        prefix.replace_range(range, "");
    }
    Some((prefix, round))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_turn_requires_matching_checkpoints_and_an_empty_side() {
        let player = "<PlayerRecord><playerRoundRecords><PlayerRoundRecord><round>2</round><actionRecords/></PlayerRoundRecord></playerRoundRecords></PlayerRecord>";
        let xml = format!(
            "<BattleRecord><playerRecords>{player}{player}</playerRecords><matchDatas><MatchSnapshotData><round>1</round></MatchSnapshotData><MatchSnapshotData><round>2</round></MatchSnapshotData></matchDatas></BattleRecord>"
        );
        let (prefix, n) = before_incomplete_turn(xml.as_bytes()).unwrap();
        assert_eq!(n, 2);
        assert!(prefix.contains("<round>1</round>"));
        assert!(!prefix.contains("<round>2</round>"));
        assert!(
            before_incomplete_turn(
                xml.replace(
                    "<actionRecords/>",
                    "<actionRecords><finish/></actionRecords>"
                )
                .as_bytes()
            )
            .is_none()
        );
        assert!(
            before_incomplete_turn(xml.replacen("<round>2", "<round>3", 1).as_bytes()).is_none()
        );
    }

    const MINIMAL: &str = "<BattleRecord><playerRecords/></BattleRecord>";

    #[test]
    fn reads_plain_bom_and_wrapped_xml() {
        let with_bom = format!("\u{FEFF}{MINIMAL}");
        let mut wrapped = vec![0x00, 0x9d, 0xa3, 0xff];
        wrapped.extend_from_slice(with_bom.as_bytes());
        wrapped.extend_from_slice(&[0xca, 0xfe, 0x00, 0x1f]);
        assert_eq!(xml_text(&wrapped), Ok(MINIMAL));
        assert_eq!(xml_text(with_bom.as_bytes()), Ok(MINIMAL));
        assert_eq!(xml_text(format!("\n {MINIMAL}\n").as_bytes()), Ok(MINIMAL));
    }

    #[test]
    fn rejects_oversized_and_invalid_input() {
        assert_eq!(
            xml_text(&vec![b' '; MAX_REPLAY_BYTES + 1]),
            Err(ReplayError::TooLarge)
        );
        assert_eq!(
            xml_text(b"<BattleRecord>\xff</BattleRecord>"),
            Err(ReplayError::InvalidUtf8)
        );
    }
}
