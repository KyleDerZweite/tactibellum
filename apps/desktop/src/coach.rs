//! Superseding a request cancels its simulations, including queued work.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tb_actions::Decision;
use tb_domain::msg;
use tb_search::Report;

#[derive(Default)]
pub(crate) struct CoachState {
    current: Mutex<Option<Arc<AtomicBool>>>,
}

impl CoachState {
    fn replace(&self, next: Option<Arc<AtomicBool>>) {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = std::mem::replace(&mut *current, next) {
            old.store(true, Ordering::Release);
        }
    }
}

#[tauri::command]
pub(crate) fn cancel_coach(state: tauri::State<'_, CoachState>) {
    state.replace(None);
}

#[tauri::command]
pub(crate) async fn coach(
    mut decision: Decision,
    state: tauri::State<'_, CoachState>,
) -> Result<Report, String> {
    static CACHE: std::sync::LazyLock<tb_search::EvalCache> =
        std::sync::LazyLock::new(tb_search::EvalCache::new);
    static GATE: Mutex<()> = Mutex::new(());
    let start = Instant::now();
    if decision.round.players.len() != 2
        || decision
            .round
            .players
            .values()
            .any(|s| s.units.len() > tb_analysis::live_calc::SIM_SQUADS_PER_SIDE)
    {
        return Err(msg!("Choose a 1v1 board with up to 96 squads per side.").into());
    }
    decision.round.outcome = None;
    let cancel = Arc::new(AtomicBool::new(false));
    state.replace(Some(cancel.clone()));
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = GATE
            .lock()
            .map_err(|_| msg!("Coach unavailable. Restart the app."))?;
        let budget = Duration::from_secs(30).saturating_sub(start.elapsed());
        if cancel.load(Ordering::Acquire) || budget.is_zero() {
            return Err(msg!("Search expired.").into());
        }
        let mut report = tb_search::search(
            &tb_combat::NativeEvaluator,
            &CACHE,
            &decision,
            tb_domain::PatchData::bundled(),
            &cancel,
            budget,
        )?;
        if cancel.load(Ordering::Acquire) {
            return Err(msg!("Search cancelled.").into());
        }
        report.elapsed_ms = start.elapsed().as_millis() as u64;
        Ok(report)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replacing_and_cancelling_only_stop_the_active_job() {
        let state = CoachState::default();
        let a = Arc::new(AtomicBool::default());
        let b = Arc::new(AtomicBool::default());
        state.replace(Some(a.clone()));
        state.replace(Some(b.clone()));
        assert!(a.load(Ordering::Acquire));
        assert!(!b.load(Ordering::Acquire));
        state.replace(None);
        assert!(b.load(Ordering::Acquire));
    }
}
