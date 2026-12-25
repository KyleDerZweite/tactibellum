//! Preferences and caches in the browser's local storage.

use tb_ui::viewmodel::{DashboardKpisVM, HangarLoadout};

pub(crate) const DASHBOARD_KPIS_KEY: &str = "tactibellum.dashboard_kpis.v1";

pub(crate) fn decode_dashboard_kpis(json: Option<&str>) -> Option<DashboardKpisVM> {
    json.and_then(|json| serde_json::from_str(json).ok())
}

const HANGAR_LOADOUT_KEY: &str = "tactibellum.hangar_loadout.v1";
pub(crate) const LANGUAGE_KEY: &str = "tactibellum.language.v1";
pub(crate) const STREAMER_MODE_KEY: &str = "tactibellum.streamer_mode.v1";

pub(crate) fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// Read the saved Hangar Loadout; missing or unreadable storage yields an empty loadout.
pub(crate) fn load_hangar_loadout() -> HangarLoadout {
    local_storage()
        .and_then(|s| s.get_item(HANGAR_LOADOUT_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

/// Persist the Hangar Loadout; storage errors are ignored.
pub(crate) fn save_hangar_loadout(loadout: &HangarLoadout) {
    if let (Some(storage), Ok(json)) = (local_storage(), serde_json::to_string(loadout)) {
        let _ = storage.set_item(HANGAR_LOADOUT_KEY, &json);
    }
}

#[cfg(test)]
mod tests {
    use tb_ui::viewmodel::{MatchOutcome, compute_dashboard_kpis};

    use super::*;

    #[test]
    fn dashboard_kpi_cache_round_trips_and_rejects_invalid_entries() {
        let mut kpis = compute_dashboard_kpis(&[]);
        kpis.total_replays = 3;
        kpis.current_ranked_mmr = Some(1500);
        kpis.recent_form = vec![MatchOutcome::Win];

        let json = serde_json::to_string(&kpis).unwrap();
        assert_eq!(decode_dashboard_kpis(Some(&json)), Some(kpis));
        assert_eq!(decode_dashboard_kpis(Some("{broken")), None);
        assert_eq!(decode_dashboard_kpis(Some("{}")), None);
        assert_eq!(decode_dashboard_kpis(None), None);
    }
}
