//! Versioned wire contracts shared by Tactibellum clients and the cloud service.
//!
//! This crate contains only pure data types and canonical hashing. It has no
//! HTTP, async-runtime or database dependencies and builds for WASM targets.

mod contribute;
mod hash;
mod manifest;

pub use contribute::{
    ContributePayload, ContributeRejection, ContributeRequest, ContributeResponse,
};
pub use hash::{canonical_match_hash, contribution_id};
pub use manifest::{
    BuildAssets, MANIFEST_VERSION, Manifest, ModelAsset, ModelAssets, StatsAsset, TMF_VERSION,
    Telemetry,
};
