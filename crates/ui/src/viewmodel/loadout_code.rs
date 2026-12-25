//! Text code for sharing a tech loadout.
//!
//! `TBL1`, then one Crockford base32 character per 5-bit symbol. A number is a sequence of
//! symbols, highest digits first: the low four bits are a hex digit, the fifth bit says that
//! another one follows. Per unit, in ascending order:
//!
//! 1. The distance of the unit ID to the previous one, as a number.
//! 2. The tech count, as one plain symbol.
//! 3. The techs as ascending [`pack_tech`] values, each as the distance to the previous one.
//!
//! The last four symbols are a CRC-16 of the symbols before them. The code holds game IDs and
//! no catalog positions, so a catalog update never changes what it means. A different layout
//! needs a new digit in the marker.

use std::collections::{BTreeMap, BTreeSet};

use super::loadout::HangarLoadout;

const NAME: &str = "TBL";
const VERSION: char = '1';
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CHECKSUM_SYMBOLS: usize = 4;
/// The tech count is a single symbol.
const MAX_TECHS: usize = 31;
/// A full loadout of build 2409 has about 370 characters. The rest is room for text around it.
const MAX_INPUT_BYTES: usize = 8 * 1024;

const WEB_APP_URL: &str = "https://app.tactibellum.de/";
const FRAGMENT: &str = "#loadout=";

/// Techs per unit by game ID. IDs may be missing from the catalog of this version.
pub(crate) type SharedLoadout = BTreeMap<u32, BTreeSet<u32>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoadoutCodeError {
    TooLong,
    NotACode,
    /// Written by a version with a different layout.
    OtherVersion,
    /// Cut off, mistyped or not produced by [`encode_loadout`].
    Damaged,
}

/// The code for `loadout`, or `None` if it holds no techs. Only numeric IDs exist in the game,
/// others are left out.
pub(crate) fn encode_loadout(loadout: &HangarLoadout) -> Option<String> {
    let units: SharedLoadout = loadout
        .iter()
        .filter_map(|(unit, techs)| {
            let techs: BTreeSet<u32> = techs
                .iter()
                .filter_map(|tech| tech.parse().ok())
                .take(MAX_TECHS)
                .collect();
            Some((unit.parse().ok()?, techs)).filter(|(_, techs)| !techs.is_empty())
        })
        .collect();
    if units.is_empty() {
        return None;
    }

    let mut symbols = Vec::new();
    let mut previous_unit = 0;
    for (unit, techs) in units {
        push_number(&mut symbols, u64::from(unit - previous_unit));
        previous_unit = unit;
        symbols.push(techs.len() as u8);
        let packed: BTreeSet<u64> = techs.iter().map(|&tech| pack_tech(unit, tech)).collect();
        let mut previous = 0;
        for value in packed {
            push_number(&mut symbols, value - previous);
            previous = value;
        }
    }
    symbols.extend(checksum(&symbols));

    let mut code = format!("{NAME}{VERSION}");
    code.extend(
        symbols
            .iter()
            .map(|&s| char::from(ALPHABET[usize::from(s)])),
    );
    Some(code)
}

/// A link that opens the web app with `code`. Browsers do not send the fragment to the server.
pub(crate) fn loadout_link(code: &str) -> String {
    format!("{WEB_APP_URL}{FRAGMENT}{code}")
}

/// The shared loadout in the fragment of the page address, if it has one.
pub fn loadout_from_fragment(fragment: &str) -> Option<&str> {
    fragment.strip_prefix(FRAGMENT)
}

/// Read a code or a link with a code. Text around it, letter case and line breaks within the
/// code do not matter.
pub(crate) fn decode_loadout(input: &str) -> Result<SharedLoadout, LoadoutCodeError> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(LoadoutCodeError::TooLong);
    }
    let input = input.to_ascii_uppercase();
    let (version, body) = input
        .match_indices(NAME)
        .find_map(|(at, _)| {
            let mut rest = input[at + NAME.len()..].chars();
            let version = rest.next().filter(char::is_ascii_digit)?;
            Some((version, rest.as_str()))
        })
        .ok_or(LoadoutCodeError::NotACode)?;
    if version != VERSION {
        return Err(LoadoutCodeError::OtherVersion);
    }
    decode_body(body.chars())
        .or_else(|| decode_body(body.chars().filter(|c| !c.is_whitespace())))
        .ok_or(LoadoutCodeError::Damaged)
}

fn decode_body(body: impl Iterator<Item = char>) -> Option<SharedLoadout> {
    let symbols: Vec<u8> = body
        .take_while(char::is_ascii_alphanumeric)
        .map(symbol)
        .collect::<Option<_>>()?;
    let (payload, found) =
        symbols.split_at_checked(symbols.len().checked_sub(CHECKSUM_SYMBOLS)?)?;
    if payload.is_empty() || checksum(payload) != found {
        return None;
    }

    let mut units = SharedLoadout::new();
    let mut symbols = payload.iter().copied().peekable();
    let mut unit = 0_u32;
    while symbols.peek().is_some() {
        unit = unit.checked_add(u32::try_from(read_number(&mut symbols)?).ok()?)?;
        let count = symbols.next().filter(|&count| count > 0)?;
        let mut techs = BTreeSet::new();
        let mut packed = 0_u64;
        for _ in 0..count {
            packed = packed.checked_add(read_number(&mut symbols)?)?;
            if !techs.insert(unpack_tech(unit, packed)?) {
                return None;
            }
        }
        if units.insert(unit, techs).is_some() {
            return None;
        }
    }
    Some(units)
}

/// Most tech IDs are a tech type followed by the unit ID: 102 and 01 for range on Fortress.
/// Those are packed as the even value `2 * type`, any other ID as the odd value `2 * ID + 1`.
fn pack_tech(unit: u32, tech: u32) -> u64 {
    let suffix = unit_suffix(unit);
    if tech % suffix == unit {
        u64::from(tech / suffix) * 2
    } else {
        u64::from(tech) * 2 + 1
    }
}

fn unpack_tech(unit: u32, packed: u64) -> Option<u32> {
    let value = packed / 2;
    let tech = if packed.is_multiple_of(2) {
        value
            .checked_mul(unit_suffix(unit).into())?
            .checked_add(unit.into())?
    } else {
        value
    };
    tech.try_into().ok()
}

fn unit_suffix(unit: u32) -> u32 {
    if unit < 100 { 100 } else { 10_000 }
}

fn push_number(symbols: &mut Vec<u8>, number: u64) {
    let digits = (u64::BITS - number.leading_zeros()).div_ceil(4).max(1);
    for digit in (0..digits).rev() {
        let more = if digit > 0 { 16 } else { 0 };
        symbols.push(more | (number >> (4 * digit) & 15) as u8);
    }
}

fn read_number(symbols: &mut impl Iterator<Item = u8>) -> Option<u64> {
    let mut number = 0_u64;
    loop {
        let symbol = symbols.next()?;
        number = number.checked_mul(16)? | u64::from(symbol & 15);
        if symbol < 16 {
            return Some(number);
        }
    }
}

/// Crockford base32: O reads as 0, I and L as 1.
fn symbol(c: char) -> Option<u8> {
    let c = match c {
        'O' => '0',
        'I' | 'L' => '1',
        c => c,
    };
    let at = ALPHABET.iter().position(|&a| char::from(a) == c)?;
    u8::try_from(at).ok()
}

/// CRC-16/CCITT. It detects every error within 16 consecutive bits, which covers a wrong
/// character and two swapped neighbours.
fn checksum(symbols: &[u8]) -> [u8; CHECKSUM_SYMBOLS] {
    let crc = symbols.iter().fold(0xFFFF_u16, |crc, &symbol| {
        (0..8).fold(crc ^ u16::from(symbol) << 8, |crc, _| {
            if crc & 0x8000 == 0 {
                crc << 1
            } else {
                crc << 1 ^ 0x1021
            }
        })
    });
    [15, 10, 5, 0].map(|shift| (crc >> shift & 31) as u8)
}

#[cfg(test)]
mod tests {
    use tb_domain::PatchData;

    use super::*;
    use crate::viewmodel::loadout::tech_slots;

    /// Must keep decoding. A change of the layout needs a new version digit instead.
    const EXAMPLE: &str = "TBL114EVEQX0792K4XXEQW72WCHNGMXGD0XJE";

    fn loadout(units: &[(&str, &[&str])]) -> HangarLoadout {
        units
            .iter()
            .map(|(unit, techs)| {
                let techs = techs.iter().map(ToString::to_string).collect();
                ((*unit).to_owned(), techs)
            })
            .collect()
    }

    fn example() -> HangarLoadout {
        loadout(&[
            ("1", &["701", "1105", "10201", "110201"]),
            ("10", &["2610", "180110"]),
            ("2001", &["1022001", "11020012"]),
        ])
    }

    fn full_loadout() -> HangarLoadout {
        PatchData::bundled()
            .units
            .iter()
            .map(|(id, unit)| {
                let techs = unit.techs.keys().rev().take(tech_slots(id)).cloned();
                (id.clone(), techs.collect())
            })
            .collect()
    }

    fn numeric(loadout: &HangarLoadout) -> SharedLoadout {
        loadout
            .iter()
            .map(|(unit, techs)| {
                let techs = techs.iter().map(|tech| tech.parse().unwrap()).collect();
                (unit.parse().unwrap(), techs)
            })
            .collect()
    }

    /// A code with a valid checksum around any payload.
    fn seal(payload: &[u8]) -> String {
        let symbols = payload.iter().copied().chain(checksum(payload));
        let body: String = symbols
            .map(|s| char::from(ALPHABET[usize::from(s)]))
            .collect();
        format!("TBL1{body}")
    }

    #[test]
    fn the_example_code_keeps_its_meaning() {
        assert_eq!(decode_loadout(EXAMPLE), Ok(numeric(&example())));
        assert_eq!(encode_loadout(&example()).as_deref(), Some(EXAMPLE));
    }

    #[test]
    fn a_full_loadout_round_trips_and_fits_a_chat_message() {
        let full = full_loadout();
        assert_eq!(full.len(), 34);
        let code = encode_loadout(&full).unwrap();
        assert_eq!(decode_loadout(&code), Ok(numeric(&full)));
        assert_eq!(decode_loadout(&loadout_link(&code)), Ok(numeric(&full)));
        assert!(loadout_link(&code).len() < 450, "{}", code.len());
    }

    #[test]
    fn ids_outside_the_catalog_round_trip() {
        let unknown = loadout(&[
            ("0", &["0", "1", "100"]),
            ("99", &["99", "199", "4294967295"]),
            ("100", &["100", "10100"]),
            ("4294967295", &["0", "4294967295"]),
        ]);
        let code = encode_loadout(&unknown).unwrap();
        assert_eq!(decode_loadout(&code), Ok(numeric(&unknown)));
    }

    #[test]
    fn an_empty_loadout_has_no_code() {
        assert_eq!(encode_loadout(&HangarLoadout::new()), None);
        assert_eq!(encode_loadout(&loadout(&[("1", &[]), ("x", &["1"])])), None);
        assert_eq!(decode_loadout(&seal(&[])), Err(LoadoutCodeError::Damaged));
    }

    #[test]
    fn text_around_the_code_is_ignored() {
        let expected = Ok(numeric(&example()));
        let link = loadout_link(EXAMPLE);
        let (start, end) = EXAMPLE.split_at(12);
        for input in [
            format!("  {EXAMPLE}\n"),
            format!("`{EXAMPLE}`"),
            format!("my loadout: <{link}>, have fun"),
            format!("{start}\r\n  {end}"),
            EXAMPLE.to_lowercase(),
        ] {
            assert_eq!(decode_loadout(&input), expected, "{input}");
        }
        assert_eq!(
            loadout_from_fragment(&format!("#loadout={EXAMPLE}")),
            Some(EXAMPLE)
        );
        assert_eq!(loadout_from_fragment("#other"), None);
    }

    #[test]
    fn cut_off_and_mistyped_codes_are_rejected() {
        let code = encode_loadout(&full_loadout()).unwrap();
        for end in 4..code.len() {
            assert_eq!(
                decode_loadout(&code[..end]),
                Err(LoadoutCodeError::Damaged),
                "{end}"
            );
        }
        for at in 4..code.len() {
            for &replacement in ALPHABET {
                let mut changed = code.clone().into_bytes();
                if changed[at] == replacement {
                    continue;
                }
                changed[at] = replacement;
                let changed = String::from_utf8(changed).unwrap();
                assert_eq!(decode_loadout(&changed), Err(LoadoutCodeError::Damaged));
            }
            let mut swapped = code.clone().into_bytes();
            if at + 1 < swapped.len() && swapped[at] != swapped[at + 1] {
                swapped.swap(at, at + 1);
                let swapped = String::from_utf8(swapped).unwrap();
                assert_eq!(decode_loadout(&swapped), Err(LoadoutCodeError::Damaged));
            }
        }
    }

    #[test]
    fn other_input_gets_a_typed_error() {
        for input in [
            "",
            "hello",
            "TBL",
            "TBLX",
            "https://app.tactibellum.de/",
            "äTBLö",
        ] {
            assert_eq!(decode_loadout(input), Err(LoadoutCodeError::NotACode));
        }
        assert_eq!(
            decode_loadout("TBL2ABC"),
            Err(LoadoutCodeError::OtherVersion)
        );
        let long = format!("{EXAMPLE}{}", " ".repeat(MAX_INPUT_BYTES));
        assert_eq!(decode_loadout(&long), Err(LoadoutCodeError::TooLong));
    }

    #[test]
    fn a_valid_checksum_does_not_excuse_an_invalid_payload() {
        for payload in [
            &[1][..],                                            // no tech count
            &[1, 0],                                             // no techs
            &[1, 2, 3],                                          // one tech missing
            &[1, 1, 16],                                         // number cut off
            &[1, 2, 3, 0],                                       // same tech twice
            &[1, 1, 3, 0, 1, 3],                                 // same unit twice
            &[31; 40],                                           // number too large
            &[1, 1, 31, 31, 31, 31, 31, 31, 31, 31, 31, 31, 15], // tech ID too large
        ] {
            assert_eq!(
                decode_loadout(&seal(payload)),
                Err(LoadoutCodeError::Damaged),
                "{payload:?}"
            );
        }
        // Every payload of up to three symbols and pseudo-random longer ones: no panic.
        for n in 0..32_u32.pow(3) {
            let _ = decode_loadout(&seal(&[n, n >> 5, n >> 10].map(|s| (s & 31) as u8)));
        }
        let mut state = 97_u32;
        for length in (0..4_000).map(|i| i % 200) {
            let payload: Vec<u8> = (0..length)
                .map(|_| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (state >> 27) as u8
                })
                .collect();
            let _ = decode_loadout(&seal(&payload));
        }
    }
}
