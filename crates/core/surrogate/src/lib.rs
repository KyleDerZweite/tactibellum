//! Local ONNX surrogate model inference (`abi_version = 1`).
//!
//! Encoding and contract types are pure Rust and compile for `wasm32-unknown-unknown`.
//! Native ONNX execution uses `tract-onnx` only on non-WASM targets.

mod encoder;
#[cfg(not(target_arch = "wasm32"))]
mod runtime;

pub use encoder::{
    CONTEXT_SLOTS, MIN_TOKEN_WIDTH, SCALE_TOKEN_WIDTH, SUPPORTED_ABI_VERSION, SurrogateModelInfo,
    SurrogatePrediction, crc32_modifier_id, encode_round,
};
#[cfg(not(target_arch = "wasm32"))]
pub use runtime::{ModelShape, SurrogateModel};

use thiserror::Error;

/// Errors returned while loading or evaluating a surrogate ONNX model.
#[derive(Debug, Error)]
pub enum SurrogateError {
    #[error("unsupported surrogate ABI version {0} (max supported: {SUPPORTED_ABI_VERSION})")]
    UnsupportedAbi(u32),
    #[error("invalid surrogate input shape: {0}")]
    InvalidShape(String),
    #[error("surrogate produced non-finite output")]
    NonFiniteOutput,
    #[error("ONNX runtime error: {0}")]
    Runtime(String),
}
