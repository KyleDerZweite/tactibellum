//! Canonical match deduplication shared by clients and the service.

/// Perspective-invariant match hash: the smaller BLAKE3 digest of the two
/// recorded perspectives. Swapping the arguments cannot change the result.
pub fn canonical_match_hash(p1_bytes: &[u8], p2_bytes: &[u8]) -> [u8; 32] {
    let p1 = *blake3::hash(p1_bytes).as_bytes();
    let p2 = *blake3::hash(p2_bytes).as_bytes();
    if p1 <= p2 { p1 } else { p2 }
}

/// Stable contribution identity independent of parser serialization and recording seat.
/// Only the digest crosses the upload boundary. Seeds are sorted to ignore roster order.
pub fn contribution_id(build: u32, battle: &str, system_seed: i64, seeds: &[i64]) -> [u8; 32] {
    let mut sorted = seeds.to_vec();
    sorted.sort_unstable();
    let mut hash = blake3::Hasher::new();
    hash.update(b"tactibellum/contribution/v2\0");
    hash.update(&build.to_le_bytes());
    hash.update(&(battle.len() as u64).to_le_bytes());
    hash.update(battle.as_bytes());
    hash.update(&system_seed.to_le_bytes());
    for seed in sorted {
        hash.update(&seed.to_le_bytes());
    }
    *hash.finalize().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contribution_identity_includes_all_seeds_but_ignores_order() {
        let id = contribution_id(2409, "battle", 42, &[1, 2]);
        assert_eq!(id, contribution_id(2409, "battle", 42, &[2, 1]));
        assert_ne!(id, contribution_id(2409, "battle", 42, &[1, 3]));
        assert_ne!(id, contribution_id(2409, "other", 42, &[1, 2]));
        assert_ne!(id, contribution_id(2386, "battle", 42, &[1, 2]));
    }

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
