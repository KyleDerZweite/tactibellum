//! Salted, deterministic pseudonyms for identifiers that leave the device.
//!
//! Player names, account IDs and battle IDs never appear in an export in clear text. The same
//! input and salt always give the same pseudonym, so collectors who share a salt can join their
//! datasets, and a different salt makes the pseudonyms unlinkable.

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Which identifier a pseudonym stands for. Part of the MAC input, so a player ID and a battle
/// ID with the same digits never collide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdScope {
    Player,
    PlayerName,
    Battle,
    Collector,
}

impl IdScope {
    fn tag(self) -> &'static [u8] {
        match self {
            Self::Player => b"player",
            Self::PlayerName => b"player-name",
            Self::Battle => b"battle",
            Self::Collector => b"collector",
        }
    }
}

/// A secret salt. Debug output never prints it.
#[derive(Clone)]
pub struct Salt(Vec<u8>);

impl Salt {
    /// Minimum salt length in bytes.
    pub const MIN_LEN: usize = 16;

    pub fn new(bytes: impl Into<Vec<u8>>) -> Result<Self, SaltError> {
        let bytes = bytes.into();
        if bytes.len() < Self::MIN_LEN {
            return Err(SaltError::TooShort(bytes.len()));
        }
        Ok(Self(bytes))
    }

    /// Pseudonym for `value` in `scope`: the first 16 bytes of HMAC-SHA256, hex encoded.
    pub fn pseudonym(&self, scope: IdScope, value: &str) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.0).expect("HMAC accepts any key length");
        mac.update(scope.tag());
        mac.update(&[0]);
        mac.update(value.trim().as_bytes());
        let digest = mac.finalize().into_bytes();
        hex::encode(&digest[..16])
    }
}

impl std::fmt::Debug for Salt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Salt(<{} bytes>)", self.0.len())
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SaltError {
    #[error("salt has {0} bytes, at least {min} are required", min = Salt::MIN_LEN)]
    TooShort(usize),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pseudonyms_are_deterministic_scoped_and_salted() {
        let a = Salt::new(*b"0123456789abcdef").unwrap();
        let b = Salt::new(*b"fedcba9876543210").unwrap();
        let id = "281474976700000000";
        assert_eq!(
            a.pseudonym(IdScope::Player, id),
            a.pseudonym(IdScope::Player, id)
        );
        assert_eq!(a.pseudonym(IdScope::Player, id).len(), 32);
        assert_ne!(
            a.pseudonym(IdScope::Player, id),
            a.pseudonym(IdScope::Battle, id)
        );
        assert_ne!(
            a.pseudonym(IdScope::Player, id),
            b.pseudonym(IdScope::Player, id)
        );
        assert!(!a.pseudonym(IdScope::Player, id).contains(id));
        assert_eq!(Salt::new(*b"short").unwrap_err(), SaltError::TooShort(5));
        assert_eq!(format!("{a:?}"), "Salt(<16 bytes>)");
    }
}
