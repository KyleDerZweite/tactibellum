//! Native `tract-onnx` execution engine for ABI v1 surrogate models.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use tb_domain::{PatchData, RoundSnapshot};
use tract_onnx::prelude::{
    Datum, Framework, InferenceFact, InferenceModelExt, IntoRunnable, RunnableModel, TDim, Tensor,
    TypedFact, TypedModel, TypedOp, tvec,
};
use tract_onnx::tract_hir::infer::Factoid;

use crate::SurrogateError;
use crate::encoder::{
    MIN_TOKEN_WIDTH, SCALE_TOKEN_WIDTH, SUPPORTED_ABI_VERSION, SurrogateModelInfo,
    SurrogatePrediction, encode_round,
};

type SurrogatePlan = Arc<RunnableModel<TypedFact, Box<dyn TypedOp>>>;

/// Expected tensor dimensions read from the loaded ONNX graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelShape {
    pub batch_size: usize,
    pub max_tokens: usize,
    pub token_width: usize,
}

/// Loaded, optimized ONNX surrogate model ready for fast local inference.
pub struct SurrogateModel {
    info: SurrogateModelInfo,
    shape: ModelShape,
    vocab_size: usize,
    plan: SurrogatePlan,
}

impl std::fmt::Debug for SurrogateModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurrogateModel")
            .field("info", &self.info)
            .field("shape", &self.shape)
            .field("vocab_size", &self.vocab_size)
            .finish_non_exhaustive()
    }
}

fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

fn static_dim(dim: &TDim, fallback: usize) -> usize {
    dim.to_i64()
        .ok()
        .and_then(|v| usize::try_from(v).ok())
        .filter(|&v| v > 0)
        .unwrap_or(fallback)
}

impl SurrogateModel {
    /// Load and optimize an ABI v1 surrogate `.onnx` file from disk.
    pub fn load_file(path: &Path, info: SurrogateModelInfo) -> Result<Self, SurrogateError> {
        if info.abi_version > SUPPORTED_ABI_VERSION {
            return Err(SurrogateError::UnsupportedAbi(info.abi_version));
        }

        let mut model = tract_onnx::onnx()
            .model_for_path(path)
            .map_err(|e| SurrogateError::Runtime(e.to_string()))?;

        let input_fact = model
            .input_fact(0)
            .map_err(|e| SurrogateError::Runtime(e.to_string()))?;
        let dims = input_fact
            .shape
            .concretize()
            .ok_or_else(|| SurrogateError::InvalidShape("non-concrete input rank".to_owned()))?;
        if dims.len() != 3 {
            return Err(SurrogateError::InvalidShape(format!(
                "expected rank 3 [B, U, W], got rank {}",
                dims.len()
            )));
        }
        let batch_size = static_dim(&dims[0], 1);
        let max_tokens = static_dim(&dims[1], 16);
        let token_width = static_dim(&dims[2], SCALE_TOKEN_WIDTH);
        if token_width < MIN_TOKEN_WIDTH {
            return Err(SurrogateError::InvalidShape(format!(
                "token width {token_width} is smaller than minimum {MIN_TOKEN_WIDTH}"
            )));
        }

        model
            .set_input_fact(
                0,
                InferenceFact::dt_shape(f32::datum_type(), [batch_size, max_tokens, token_width]),
            )
            .map_err(|e| SurrogateError::Runtime(e.to_string()))?;

        let typed = model
            .into_typed()
            .map_err(|e| SurrogateError::Runtime(format!("{e:?}")))?;
        let vocab_size = detect_vocab_size(&typed).unwrap_or(65);
        let plan = typed
            .into_optimized()
            .map_err(|e| SurrogateError::Runtime(format!("{e:?}")))?
            .into_runnable()
            .map_err(|e| SurrogateError::Runtime(format!("{e:?}")))?;

        Ok(Self {
            info,
            shape: ModelShape {
                batch_size,
                max_tokens,
                token_width,
            },
            vocab_size,
            plan,
        })
    }

    pub fn info(&self) -> &SurrogateModelInfo {
        &self.info
    }

    pub fn shape(&self) -> ModelShape {
        self.shape
    }

    pub fn vocab_size(&self) -> usize {
        self.vocab_size
    }

    /// Run raw inference on a `[batch_size, max_tokens, token_width]` `f32` buffer.
    /// Returns `(win_logit, hp_delta)` for batch item `0`.
    pub fn predict_raw(&self, units: &[f32]) -> Result<(f32, f32), SurrogateError> {
        let expected = self.shape.batch_size * self.shape.max_tokens * self.shape.token_width;
        if units.len() != expected {
            return Err(SurrogateError::InvalidShape(format!(
                "expected {expected} f32 elements, got {}",
                units.len()
            )));
        }
        let tensor = Tensor::from_shape(
            &[
                self.shape.batch_size,
                self.shape.max_tokens,
                self.shape.token_width,
            ],
            units,
        )
        .map_err(|e| SurrogateError::Runtime(e.to_string()))?;

        let outputs = self
            .plan
            .run(tvec!(tensor.into()))
            .map_err(|e| SurrogateError::Runtime(format!("{e:?}")))?;
        if outputs.len() < 2 {
            return Err(SurrogateError::Runtime(format!(
                "expected 2 outputs (win_logit, hp_delta), got {}",
                outputs.len()
            )));
        }
        let win_logit = outputs[0]
            .try_as_plain_ram()
            .and_then(|t| t.to_array_view::<f32>())
            .map_err(|e| SurrogateError::Runtime(e.to_string()))?
            .iter()
            .next()
            .copied()
            .ok_or_else(|| SurrogateError::Runtime("empty win_logit output".to_owned()))?;
        let hp_delta = outputs[1]
            .try_as_plain_ram()
            .and_then(|t| t.to_array_view::<f32>())
            .map_err(|e| SurrogateError::Runtime(e.to_string()))?
            .iter()
            .next()
            .copied()
            .ok_or_else(|| SurrogateError::Runtime("empty hp_delta output".to_owned()))?;
        if !win_logit.is_finite() || !hp_delta.is_finite() {
            return Err(SurrogateError::NonFiniteOutput);
        }
        Ok((win_logit, hp_delta))
    }

    /// Encode a round snapshot and run surrogate inference (Blue perspective).
    pub fn predict_round(
        &self,
        round: &RoundSnapshot,
        blue_key: &str,
        red_key: &str,
        patch: &PatchData,
    ) -> Result<SurrogatePrediction, SurrogateError> {
        let start = Instant::now();
        let units = encode_round(
            round,
            blue_key,
            red_key,
            patch,
            self.shape.batch_size,
            self.shape.max_tokens,
            self.shape.token_width,
            self.vocab_size,
        );
        let (win_logit, hp_delta) = self.predict_raw(&units)?;
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let blue_round_win_prob = sigmoid(f64::from(win_logit)).clamp(1e-6, 1.0 - 1e-6);
        let expected_hp_delta = f64::from(hp_delta) * 1000.0;
        Ok(SurrogatePrediction {
            model_id: self.info.id.clone(),
            reported_accuracy: self.info.reported_accuracy,
            blue_round_win_prob,
            expected_hp_delta,
            inference_ms: elapsed_ms,
        })
    }
}

fn detect_vocab_size(model: &TypedModel) -> Option<usize> {
    model.nodes().iter().find_map(|node| {
        if node.name.contains("unit.weight") {
            let fact = node.outputs.first()?.fact.shape.clone();
            if fact.rank() == 2 {
                return fact[0].to_i64().ok().and_then(|v| usize::try_from(v).ok());
            }
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample_model_path() -> Option<PathBuf> {
        if let Ok(path) = std::env::var("TB_SURROGATE_TEST_MODEL") {
            let p = PathBuf::from(path);
            if p.is_file() {
                return Some(p);
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            let p =
                PathBuf::from(home).join(".local/share/tactibellum/lab/surrogate_v3_b2386.onnx");
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    #[test]
    fn rejects_future_abi_version_before_loading() {
        let info = SurrogateModelInfo {
            id: "future-v2".to_owned(),
            abi_version: SUPPORTED_ABI_VERSION + 1,
            reported_accuracy: Some(0.99),
        };
        let err = SurrogateModel::load_file(Path::new("nonexistent.onnx"), info).unwrap_err();
        assert!(matches!(err, SurrogateError::UnsupportedAbi(2)));
    }

    #[test]
    fn loads_and_runs_real_surrogate_if_present() {
        let Some(path) = sample_model_path() else {
            eprintln!("skipping real ONNX test: set TB_SURROGATE_TEST_MODEL to run");
            return;
        };
        let info = SurrogateModelInfo {
            id: "surrogate-v3-b2386".to_owned(),
            abi_version: 1,
            reported_accuracy: Some(0.6669),
        };
        let model = SurrogateModel::load_file(&path, info).expect("tract-onnx must load model");
        assert_eq!(
            model.shape(),
            ModelShape {
                batch_size: 2,
                max_tokens: 16,
                token_width: SCALE_TOKEN_WIDTH,
            }
        );

        let mut units = vec![0.0_f32; 2 * 16 * SCALE_TOKEN_WIDTH];
        // Put 2 blue and 2 red sample tokens.
        for (i, side, x, y, hp, dps) in [
            (
                0usize, 0.0_f32, -30.0_f32, -100.0_f32, 1000.0_f32, 120.0_f32,
            ),
            (1, 0.0, 30.0, -100.0, 1200.0, 150.0),
            (2, 1.0, -30.0, 100.0, 900.0, 110.0),
            (3, 1.0, 30.0, 100.0, 1100.0, 130.0),
        ] {
            let row = &mut units[i * SCALE_TOKEN_WIDTH..(i + 1) * SCALE_TOKEN_WIDTH];
            row[0] = 64.0;
            row[1] = side;
            row[2] = x;
            row[3] = y;
            row[4] = 80.0;
            row[7] = 1.0;
            row[8] = hp;
            row[9] = hp;
            row[10] = 1.0;
            row[11] = dps;
            row[14] = 200.0;
            row[15] = 20.0;
            row[16] = 20.0;
            row[18] = 1.0;
            row[19] = 1.0;
            row[SCALE_TOKEN_WIDTH - 2] = -1.0;
            row[SCALE_TOKEN_WIDTH - 1] = -1.0;
        }
        let item_len = 16 * SCALE_TOKEN_WIDTH;
        units.copy_within(0..item_len, item_len);

        // Warmup once, then time 5 runs.
        let _ = model.predict_raw(&units).expect("warmup inference");
        let start = Instant::now();
        let mut last = (0.0_f32, 0.0_f32);
        for _ in 0..5 {
            last = model.predict_raw(&units).expect("timed inference");
        }
        let avg_ms = start.elapsed().as_secs_f64() * 1000.0 / 5.0;
        let prob = sigmoid(f64::from(last.0));
        eprintln!(
            "real surrogate_v3_b2386: logit={:.4} prob={:.4} hp_delta={:.4} avg_ms={:.2}",
            last.0, prob, last.1, avg_ms
        );
        assert!(prob > 0.0 && prob < 1.0);
        assert!(last.1.is_finite());
        if !cfg!(debug_assertions) {
            assert!(
                avg_ms < 10.0,
                "expected <10ms inference, got {avg_ms:.2} ms"
            );
        }
    }
}
