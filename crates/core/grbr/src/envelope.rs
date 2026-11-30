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

#[cfg(test)]
mod tests {
    use super::*;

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
