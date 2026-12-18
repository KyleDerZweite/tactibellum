//! Canonical match deduplication shared by clients and the service.

/// Perspective-invariant match hash: the smaller BLAKE3 digest of the two
/// recorded perspectives. Swapping the arguments cannot change the result.
pub fn canonical_match_hash(p1_bytes: &[u8], p2_bytes: &[u8]) -> [u8; 32] {
    let p1 = *blake3::hash(p1_bytes).as_bytes();
    let p2 = *blake3::hash(p2_bytes).as_bytes();
    if p1 <= p2 { p1 } else { p2 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_hash_is_perspective_invariant() {
        let blue = b"replay recorded from the blue perspective";
        let red = b"replay recorded from the red perspective";
        let forward = canonical_match_hash(blue, red);
        let reverse = canonical_match_hash(red, blue);
        assert_eq!(forward, reverse);
        let expected = std::cmp::min(
            *blake3::hash(blue).as_bytes(),
            *blake3::hash(red).as_bytes(),
        );
        assert_eq!(forward, expected);
    }

    #[test]
    fn canonical_hash_handles_identical_perspectives() {
        let bytes = b"identical replay bytes";
        assert_eq!(
            canonical_match_hash(bytes, bytes),
            *blake3::hash(bytes).as_bytes()
        );
    }
}
