//! `GET /v1/manifest.json`: client feature flags, telemetry limits and build assets.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Schema version of the manifest document itself.
pub const MANIFEST_VERSION: u32 = 1;

/// Current TMF corpus format accepted by the service.
pub const TMF_VERSION: &str = "0.4";

/// Format of the match boards in a contribution. Raise it when their JSON changes shape.
pub const BOARDS_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub manifest_version: u32,
    pub telemetry: Telemetry,
    pub builds: BTreeMap<u32, BuildAssets>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Telemetry {
    pub uploads_enabled: bool,
    pub min_build: u32,
    pub tmf_version: String,
    pub max_batch_size: u32,
    /// [`BOARDS_VERSION`] the server reads. Clients upload only when it matches theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boards_version: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildAssets {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<StatsAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<ModelAssets>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatsAsset {
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelAssets {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surrogate: Option<ModelAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<ModelAsset>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelAsset {
    pub id: String,
    pub abi_version: u32,
    pub min_client_version: String,
    pub url: String,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_accuracy: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_round_trips_with_optional_assets_omitted() {
        let manifest = Manifest {
            manifest_version: MANIFEST_VERSION,
            telemetry: Telemetry {
                uploads_enabled: true,
                min_build: 2386,
                tmf_version: TMF_VERSION.to_owned(),
                max_batch_size: 32,
                boards_version: Some(BOARDS_VERSION),
            },
            builds: BTreeMap::from([
                (2386, BuildAssets::default()),
                (
                    2379,
                    BuildAssets {
                        stats: Some(StatsAsset {
                            url: "https://example.invalid/stats/2379.json".into(),
                            sha256: "00".repeat(32),
                        }),
                        models: Some(ModelAssets {
                            surrogate: Some(ModelAsset {
                                id: "surrogate-v3".into(),
                                abi_version: 3,
                                min_client_version: "0.1.4".into(),
                                url: "https://example.invalid/models/surrogate.onnx".into(),
                                sha256: "11".repeat(32),
                                reported_accuracy: Some(0.6722),
                            }),
                            policy: None,
                        }),
                    },
                ),
            ]),
        };
        let json = serde_json::to_value(&manifest).unwrap();
        assert_eq!(json["builds"]["2386"], serde_json::json!({}));
        assert!(json["builds"]["2379"]["models"]["surrogate"]["reported_accuracy"].is_number());
        let decoded: Manifest = serde_json::from_value(json).unwrap();
        assert_eq!(decoded, manifest);
    }

    #[test]
    fn older_manifests_announce_no_boards() {
        let telemetry: Telemetry = serde_json::from_str(
            r#"{"uploads_enabled":true,"min_build":2379,"tmf_version":"0.4","max_batch_size":32}"#,
        )
        .unwrap();
        assert_eq!(telemetry.boards_version, None);
    }
}
