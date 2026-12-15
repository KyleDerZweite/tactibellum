use std::sync::atomic::AtomicBool;
use tb_domain::RoundSnapshot;

/// Interchangeable combat evaluator for coaching search.
///
/// Returns `[blue_core_damage, red_core_damage]` (reactor damage taken in blue, red order).
pub trait Evaluator: Sync {
    fn evaluate(
        &self,
        round: &RoundSnapshot,
        blue: &str,
        red: &str,
        map_id: Option<i32>,
        cancel: &AtomicBool,
    ) -> Result<[i32; 2], String>;
}
