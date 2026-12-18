//! `POST /v1/contribute`: opt-in batches of anonymized, zstd-compressed TMF payloads.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributeRequest {
    pub tmf_version: String,
    pub payloads: Vec<ContributePayload>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributePayload {
    pub game_build: u32,
    pub dedupe_hash: [u8; 32],
    /// Zstd-compressed anonymized TMF 0.4 payload.
    pub zstd_payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributeResponse {
    pub accepted: usize,
    pub duplicates: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected: Vec<ContributeRejection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributeRejection {
    pub dedupe_hash: [u8; 32],
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contribute_request_round_trips() {
        let request = ContributeRequest {
            tmf_version: "0.4".into(),
            payloads: vec![ContributePayload {
                game_build: 2386,
                dedupe_hash: [7; 32],
                zstd_payload: vec![0x28, 0xb5, 0x2f, 0xfd],
            }],
        };
        let encoded = serde_json::to_value(&request).unwrap();
        assert_eq!(encoded["payloads"][0]["dedupe_hash"][0], 7);
        assert_eq!(encoded["payloads"][0]["game_build"], 2386);
        let decoded: ContributeRequest = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, request);
    }
}
