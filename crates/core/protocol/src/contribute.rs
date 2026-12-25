//! `POST /v1/contribute`: opt-in batches of anonymized, zstd-compressed TMF payloads.

use serde::{Deserialize, Serialize};

/// Largest accepted `zstd_payload` or `boards` value of one match, in compressed bytes.
pub const MAX_CONTRIBUTE_FIELD_BYTES: usize = 250 * 1024;

/// Largest accepted JSON body of one contribute request.
pub const MAX_CONTRIBUTE_BODY_BYTES: usize = 16 * 1024 * 1024;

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
    /// Zstd-compressed match boards in the format of [`crate::BOARDS_VERSION`]. Only for 1v1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boards: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributeResponse {
    pub accepted: usize,
    pub duplicates: usize,
    /// Read by clients that predate `results`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected: Vec<ContributeRejection>,
    /// One entry per payload, in request order. Empty from servers that predate it.
    #[serde(default)]
    pub results: Vec<ContributeResult>,
}

/// What the server did with one match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributeResult {
    pub dedupe_hash: [u8; 32],
    pub status: ContributeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContributeStatus {
    /// Stored.
    Accepted,
    /// Already stored.
    Duplicate,
    /// Refused for good. Sending the same data again gives the same result.
    Rejected,
    /// Not stored because of a temporary failure.
    Retry,
    /// A status from a newer server. Nothing may be assumed about the match.
    #[serde(other)]
    Unknown,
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
                boards: None,
            }],
        };
        let encoded = serde_json::to_value(&request).unwrap();
        assert_eq!(encoded["payloads"][0]["dedupe_hash"][0], 7);
        assert_eq!(encoded["payloads"][0]["game_build"], 2386);
        assert!(encoded["payloads"][0].get("boards").is_none());
        let decoded: ContributeRequest = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, request);
    }

    #[test]
    fn response_reads_older_servers_and_newer_statuses() {
        let old: ContributeResponse =
            serde_json::from_str(r#"{"accepted":1,"duplicates":0}"#).unwrap();
        assert!(old.results.is_empty());

        let hash = serde_json::to_string(&[7u8; 32]).unwrap();
        let newer = format!(
            r#"{{"accepted":0,"duplicates":0,"results":[
                {{"dedupe_hash":{hash},"status":"quarantined"}},
                {{"dedupe_hash":{hash},"status":"rejected","reason":"invalid_boards"}}]}}"#
        );
        let newer: ContributeResponse = serde_json::from_str(&newer).unwrap();
        assert_eq!(newer.results[0].status, ContributeStatus::Unknown);
        assert_eq!(newer.results[1].status, ContributeStatus::Rejected);
        assert_eq!(newer.results[1].reason.as_deref(), Some("invalid_boards"));
    }
}
