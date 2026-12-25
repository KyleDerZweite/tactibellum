//! Versioned wire contracts shared by Tactibellum clients and the cloud service.
//!
//! This crate contains only pure data types and canonical hashing. It has no
//! HTTP, async-runtime or database dependencies and builds for WASM targets.

mod contribute;
mod hash;
mod manifest;

pub use contribute::{
    ContributePayload, ContributeRejection, ContributeRequest, ContributeResponse,
    ContributeResult, ContributeStatus, MAX_CONTRIBUTE_BODY_BYTES, MAX_CONTRIBUTE_FIELD_BYTES,
};
pub use hash::{canonical_match_hash, contribution_id};
pub use manifest::{
    BOARDS_VERSION, BuildAssets, MANIFEST_VERSION, Manifest, ModelAsset, ModelAssets, StatsAsset,
    TMF_VERSION, Telemetry,
};
