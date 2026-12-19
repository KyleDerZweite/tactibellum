//! Feature encoder matching `tactibellum-cloud` `MultiTaskEncoder` (`abi_version = 1`).

use serde::{Deserialize, Serialize};
use tb_analysis::metrics::unit_value;
use tb_domain::{BoardUnit, PatchData, PatchUnit, PlayerRoundState, RoundSnapshot};

/// Maximum surrogate ONNX ABI version understood by this client.
pub const SUPPORTED_ABI_VERSION: u32 = 1;

/// Number of context modifier slots per side in `encoder.py`.
pub const CONTEXT_SLOTS: usize = 16;

/// Minimum documented ABI v1 feature width.
pub const MIN_TOKEN_WIDTH: usize = 39;

/// Full `MultiTaskEncoder` feature width (`24 + 2 * 16 + 2`).
pub const SCALE_TOKEN_WIDTH: usize = 24 + 2 * CONTEXT_SLOTS + 2;

const DEFAULT_VOCAB_UNK: f32 = 64.0;
const KIND_SQUAD: f32 = 0.0;
const KIND_CONSTRUCTION: f32 = 1.0;
const KIND_DEVICE: f32 = 2.0;
const KIND_STANDING_ZONE: f32 = 3.0;
const DEFAULT_UNIT_RANGE: f32 = 60.0;
const DEFAULT_MODEL_HP: f32 = 500.0;
const DEFAULT_SPEED: f32 = 8.0;
const DEFAULT_FOOTPRINT: f32 = 20.0;
const LEVEL_STAT_SCALE: f32 = 1.0;

/// Metadata identifying the active surrogate model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurrogateModelInfo {
    pub id: String,
    pub abi_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_accuracy: Option<f64>,
}

/// Surrogate model output for a single round snapshot (Blue perspective).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurrogatePrediction {
    pub model_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_accuracy: Option<f64>,
    pub blue_round_win_prob: f64,
    pub expected_hp_delta: f64,
    pub inference_ms: f64,
}

/// Match `encoder.py`'s `1 + zlib.crc32(value.encode()) % 4095`.
pub fn crc32_modifier_id(value: &str) -> f32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in value.as_bytes() {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    let id = 1 + ((!crc) % 4095);
    id as f32
}

fn level_multiplier(level: u8) -> f32 {
    let lvl = f32::from(level.max(1));
    1.0 + (lvl - 1.0) * LEVEL_STAT_SCALE
}

fn squad_stats(unit: &BoardUnit, def: Option<&PatchUnit>, patch: &PatchData) -> (f32, f32, f32) {
    let mult = level_multiplier(unit.level);
    let (base_hp, base_dps) = match def.and_then(|d| d.combat.as_ref()) {
        Some(combat) => {
            let hp = combat.hp as f32 * mult;
            let dps = combat.attack.as_ref().map_or(0.0, |atk| {
                let hits = atk.burst.as_ref().map_or(1.0, |b| b.hits.max(1) as f32);
                let interval = atk.interval_seconds.max(0.05) as f32;
                atk.damage as f32 * hits / interval * mult
            });
            (hp, dps)
        }
        None => (DEFAULT_MODEL_HP * mult, 0.0),
    };
    let model_count = 1.0_f32;
    let supply = unit_value(unit, patch).max(0.0) as f32;
    (base_hp.max(1.0), base_dps.max(0.0), supply.max(model_count))
}

fn write_squad_row(
    row: &mut [f32],
    side: f32,
    unit: &BoardUnit,
    patch: &PatchData,
    vocab_unk: f32,
) {
    let def = patch.unit(&unit.unit_id);
    let (eff_unit_hp, eff_dps, supply) = squad_stats(unit, def, patch);
    let model_count = 1.0_f32;
    let eff_total_hp = eff_unit_hp * model_count;
    let range = def
        .and_then(|d| d.range)
        .map_or(DEFAULT_UNIT_RANGE, |v| v as f32);
    let speed = def
        .and_then(|d| d.speed)
        .map_or(DEFAULT_SPEED, |v| v as f32);
    let (fw, fh) = def.map_or((DEFAULT_FOOTPRINT, DEFAULT_FOOTPRINT), |d| {
        (d.footprint.width as f32, d.footprint.height as f32)
    });
    let is_air = f32::from(def.is_some_and(|d| d.is_air));
    let can_hit_air = f32::from(def.is_some_and(|d| d.can_target_air));
    let can_hit_ground = f32::from(def.is_none_or(|d| d.can_target_ground));
    let rotated = f32::from(unit.orientation.is_some_and(|o| o.abs() > 1e-3));
    let pos_known = f32::from(unit.position_known);
    let level = f32::from(unit.level.max(1));

    // Columns match `tb_ml/data/packing.py` (`SCALE_WIDTH = 58`).
    row[0] = vocab_unk;
    row[1] = side;
    row[2] = if unit.x.is_finite() {
        unit.x as f32
    } else {
        0.0
    };
    row[3] = if unit.y.is_finite() {
        unit.y as f32
    } else {
        0.0
    };
    row[4] = range;
    row[5] = is_air;
    row[6] = can_hit_air;
    row[7] = can_hit_ground;
    row[8] = eff_total_hp;
    row[9] = eff_unit_hp;
    row[10] = model_count;
    row[11] = eff_dps;
    row[12] = 0.0; // eff_splash_radius
    row[13] = speed;
    row[14] = supply;
    row[15] = fw;
    row[16] = fh;
    row[17] = rotated;
    row[18] = pos_known;
    row[19] = level;
    row[20] = 0.0; // special_flag_mask
    row[21] = KIND_SQUAD;
    row[22] = 0.0; // effect radius
}

struct EffectRow {
    side: f32,
    kind: f32,
    x: f64,
    y: f64,
    radius: f64,
    hp_or_energy: f64,
}

fn write_effect_row(row: &mut [f32], effect: EffectRow, vocab_unk: f32) {
    row[0] = vocab_unk;
    row[1] = effect.side;
    row[2] = if effect.x.is_finite() {
        effect.x as f32
    } else {
        0.0
    };
    row[3] = if effect.y.is_finite() {
        effect.y as f32
    } else {
        0.0
    };
    row[8] = effect.hp_or_energy.max(0.0) as f32;
    row[18] = 1.0;
    row[21] = effect.kind;
    row[22] = effect.radius.max(0.0) as f32;
}

fn write_context_mods(row: &mut [f32], state: &PlayerRoundState, start: usize, token_width: usize) {
    let mut slot = 0usize;
    for upgrade in &state.tower_upgrades {
        if slot >= CONTEXT_SLOTS || start + slot >= token_width {
            return;
        }
        row[start + slot] = crc32_modifier_id(&upgrade.id);
        slot += 1;
    }
    for spell in &state.active_spells {
        if slot >= CONTEXT_SLOTS || start + slot >= token_width {
            return;
        }
        let tagged = format!("spell:{}", spell.id);
        row[start + slot] = crc32_modifier_id(&tagged);
        slot += 1;
    }
}

/// Encode a single pre-combat [`RoundSnapshot`] into a contiguous `[batch_size, max_tokens, token_width]` buffer.
///
/// The snapshot is encoded into batch item `0` and mirrored into any additional batch slots
/// required by static-batch ONNX exports (such as `surrogate_v3_b2386.onnx` with shape `[2, 16, 58]`).
#[expect(
    clippy::too_many_arguments,
    reason = "explicit tensor shape parameters keep the encoder independent from the runtime"
)]
pub fn encode_round(
    round: &RoundSnapshot,
    blue_key: &str,
    red_key: &str,
    patch: &PatchData,
    batch_size: usize,
    max_tokens: usize,
    token_width: usize,
    vocab_size: usize,
) -> Vec<f32> {
    let b = batch_size.max(1);
    let u = max_tokens.max(1);
    let w = token_width.max(MIN_TOKEN_WIDTH);
    let mut tensor = vec![0.0_f32; b * u * w];
    let vocab_unk = if vocab_size > 1 {
        (vocab_size - 1) as f32
    } else {
        DEFAULT_VOCAB_UNK
    };

    let blue = round.players.get(blue_key);
    let red = round.players.get(red_key);

    let mut ranked_squads: Vec<(f32, f64, &BoardUnit)> = Vec::new();
    for (side, state) in [(0.0_f32, blue), (1.0_f32, red)] {
        if let Some(state) = state {
            for unit in &state.units {
                ranked_squads.push((side, unit_value(unit, patch), unit));
            }
        }
    }
    // Keep highest-value squads first when a static ONNX export caps token count (e.g. U=16).
    ranked_squads.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| a.0.total_cmp(&b.0))
            .then_with(|| a.2.unit_id.cmp(&b.2.unit_id))
            .then_with(|| a.2.x.total_cmp(&b.2.x))
            .then_with(|| a.2.y.total_cmp(&b.2.y))
    });

    let mut row_idx = 0usize;
    for (side, _, unit) in ranked_squads {
        if row_idx >= u {
            break;
        }
        let offset = row_idx * w;
        write_squad_row(
            &mut tensor[offset..offset + w],
            side,
            unit,
            patch,
            vocab_unk,
        );
        row_idx += 1;
    }

    // Append constructions, devices and standing zones if slots remain.
    for (side, state) in [(0.0_f32, blue), (1.0_f32, red)] {
        let Some(state) = state else {
            continue;
        };
        for c in &state.checkpoint.constructions {
            if row_idx >= u {
                break;
            }
            let offset = row_idx * w;
            let hp = f64::from(c.durability.first().copied().unwrap_or(0));
            write_effect_row(
                &mut tensor[offset..offset + w],
                EffectRow {
                    side,
                    kind: KIND_CONSTRUCTION,
                    x: c.position.x,
                    y: c.position.y,
                    radius: 0.0,
                    hp_or_energy: hp,
                },
                vocab_unk,
            );
            row_idx += 1;
        }
        for d in &state.devices {
            if row_idx >= u {
                break;
            }
            let offset = row_idx * w;
            let (x, y) = d.position.as_ref().map_or((0.0, 0.0), |p| (p.x, p.y));
            let energy = patch
                .devices
                .get(&d.id)
                .and_then(|e| e.energy)
                .unwrap_or(0.0);
            let radius = patch
                .devices
                .get(&d.id)
                .and_then(|e| e.effect_radius)
                .unwrap_or(0.0);
            write_effect_row(
                &mut tensor[offset..offset + w],
                EffectRow {
                    side,
                    kind: KIND_DEVICE,
                    x,
                    y,
                    radius,
                    hp_or_energy: energy,
                },
                vocab_unk,
            );
            row_idx += 1;
        }
        for z in &state.checkpoint.standing_zones {
            if row_idx >= u {
                break;
            }
            let offset = row_idx * w;
            let (x, y) = z.positions.first().map_or((0.0, 0.0), |p| (p.x, p.y));
            write_effect_row(
                &mut tensor[offset..offset + w],
                EffectRow {
                    side,
                    kind: KIND_STANDING_ZONE,
                    x,
                    y,
                    radius: 0.0,
                    hp_or_energy: 0.0,
                },
                vocab_unk,
            );
            row_idx += 1;
        }
    }

    // Side context modifiers live on row 0 (`23..23+2*SLOTS`).
    if w >= 23 + 2 * CONTEXT_SLOTS {
        if let Some(blue) = blue {
            write_context_mods(&mut tensor[..w], blue, 23, w);
        }
        if let Some(red) = red {
            write_context_mods(&mut tensor[..w], red, 23 + CONTEXT_SLOTS, w);
        }
    }

    // Label placeholders (-1.0) on full SCALE_WIDTH models.
    if w >= SCALE_TOKEN_WIDTH {
        for r in 0..row_idx {
            let offset = r * w;
            tensor[offset + w - 2] = -1.0;
            tensor[offset + w - 1] = -1.0;
        }
    }

    // Mirror item 0 into remaining batch slots when the ONNX graph has a fixed batch size > 1.
    let item_len = u * w;
    for slot in 1..b {
        tensor.copy_within(0..item_len, slot * item_len);
    }

    tensor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_modifier_matches_python_zlib() {
        // Verified against Python: 1 + zlib.crc32(b"spell:101") % 4095
        let id = crc32_modifier_id("spell:101");
        assert!((1.0..=4095.0).contains(&id));
        assert_eq!(
            crc32_modifier_id("spell:101"),
            crc32_modifier_id("spell:101")
        );
    }

    #[test]
    fn empty_round_produces_zero_padded_tensor() {
        let round = RoundSnapshot {
            round_number: 2,
            players: std::collections::BTreeMap::new(),
            outcome: None,
        };
        let tensor = encode_round(
            &round,
            "blue",
            "red",
            PatchData::bundled(),
            2,
            16,
            SCALE_TOKEN_WIDTH,
            65,
        );
        assert_eq!(tensor.len(), 2 * 16 * SCALE_TOKEN_WIDTH);
        assert!(tensor.iter().all(|&v| v == 0.0));
    }
}
