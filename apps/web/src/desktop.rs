//! Desktop runtime controller: wraps Tauri IPC for Steam discovery, replay listing,
//! replay loading, and live file/log watching. Only invoked when `tauri_bridge::is_tauri()` is true.

use std::time::Duration;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::{Deserialize, Serialize};
use tb_domain::live::{LiveSession, MatchRatings};
use tb_domain::{MatchSnapshot, Text, msg};
use tb_ui::i18n::translate;
use tb_ui::telemetry_settings::{Consent, ContributionStatus};
use tb_ui::tr;

use crate::tauri_bridge::{self as bridge, invoke};

const LIBRARY_LOAD_TIMEOUT: Duration = Duration::from_secs(15);
pub(crate) const LIBRARY_TIMEOUT_MESSAGE: &str =
    msg!("Timed out while scanning local replays. Try Rescan.");

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LibraryStatus {
    Loading,
    Ready,
    Error(String),
}

/// Pure transition for library load timeout recovery.
/// Returns `Some((next_generation, next_status))` only when `target_generation`
/// is still current and the library is still `Loading`.
fn library_timeout_transition(
    current_generation: u64,
    target_generation: u64,
    status: &LibraryStatus,
) -> Option<(u64, LibraryStatus)> {
    if current_generation == target_generation && *status == LibraryStatus::Loading {
        Some((
            current_generation + 1,
            LibraryStatus::Error(LIBRARY_TIMEOUT_MESSAGE.to_owned()),
        ))
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct Install {
    pub data_dir: String,
    pub replays_dir: Option<String>,
    pub replay_scan_root: String,
    pub source: Text,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct ReplayFile {
    pub path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub modified_unix: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiveSessionUpdate {
    watch_id: u64,
    session: LiveSession,
    ratings: MatchRatings,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IngestErrorMessage {
    watch_id: u64,
    message: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplayChanged {
    watch_id: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct UpdateStatus {
    pub version: String,
    pub channel: UpdateChannel,
    #[serde(flatten)]
    pub state: UpdateState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum UpdateChannel {
    Stable,
    Nightly,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "state", content = "detail", rename_all = "camelCase")]
pub(crate) enum UpdateState {
    Unavailable,
    Idle,
    Checking,
    Downloading,
    UpToDate,
    Ready(String),
    Failed(String),
    Reopen(String),
}

impl UpdateState {
    pub(crate) fn message(&self) -> String {
        match self {
            Self::Unavailable => tr!("Automatic updates are unavailable in this build.").to_owned(),
            Self::Idle => tr!("Ready to check for updates.").to_owned(),
            Self::Checking => tr!("Checking for updates…").to_owned(),
            Self::Downloading => tr!("Downloading and verifying the update…").to_owned(),
            Self::UpToDate => tr!("Tactibellum is up to date.").to_owned(),
            Self::Ready(version) => {
                tr!(
                    "Version {} is ready. Restart Tactibellum to use it.",
                    version
                )
            }
            Self::Failed(message) | Self::Reopen(message) => translate(message).to_owned(),
        }
    }

    pub(crate) fn can_retry(&self) -> bool {
        matches!(self, Self::Idle | Self::UpToDate | Self::Failed(_))
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DiscoverArgs {
    override_path: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanArgs<'a> {
    scan_root: &'a str,
}

#[derive(Debug, Serialize)]
struct NoArgs {}

#[derive(Debug, Serialize)]
struct PathArgs<'a> {
    path: &'a str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WatchArgs<'a> {
    data_dir: &'a str,
    replays_dir: Option<&'a str>,
    watch_id: u64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct DesktopRuntime {
    pub install: RwSignal<Option<Install>>,
    pub replays: RwSignal<Vec<ReplayFile>>,
    pub replay_list_generation: RwSignal<u64>,
    pub watching: RwSignal<bool>,
    pub active_watch_id: RwSignal<Option<u64>>,
    pub live_session: RwSignal<LiveSession>,
    pub ratings: RwSignal<MatchRatings>,
    pub error: RwSignal<Option<String>>,
    pub listen_error: RwSignal<Option<String>>,
    pub listeners_ready: RwSignal<bool>,
    pub listeners_pending: RwSignal<bool>,
    pub generation: RwSignal<u64>,
    pub library_status: RwSignal<LibraryStatus>,
    pub update_status: RwSignal<Option<UpdateStatus>>,
    pub contribution: RwSignal<ContributionStatus>,
}

impl DesktopRuntime {
    pub(crate) fn new() -> Self {
        Self {
            install: RwSignal::new(None),
            replays: RwSignal::new(Vec::new()),
            replay_list_generation: RwSignal::new(0),
            watching: RwSignal::new(false),
            active_watch_id: RwSignal::new(None),
            live_session: RwSignal::new(LiveSession::default()),
            ratings: RwSignal::new(MatchRatings::new()),
            error: RwSignal::new(None),
            listen_error: RwSignal::new(None),
            listeners_ready: RwSignal::new(false),
            listeners_pending: RwSignal::new(true),
            generation: RwSignal::new(0),
            library_status: RwSignal::new(LibraryStatus::Loading),
            update_status: RwSignal::new(None),
            contribution: RwSignal::new(ContributionStatus::default()),
        }
    }

    pub(crate) fn boot(self) {
        self.follow_contribution();
        let initial_generation = self.generation.get_untracked();
        self.arm_library_timeout(initial_generation);
        spawn_local(async move {
            let _ = bridge::listen("desktop://update-status", move |status: UpdateStatus| {
                self.update_status.set(Some(status));
            })
            .await;
            if let Ok(status) = invoke::<UpdateStatus, _>("update_status", &NoArgs {}).await
                && self.update_status.with_untracked(Option::is_none)
            {
                self.update_status.set(Some(status));
            }
        });
        spawn_local(async move {
            self.listen().await;
            if self.is_current(initial_generation) {
                self.discover(String::new(), true).await;
            }
        });
    }

    pub(crate) fn restart_app(self) {
        spawn_local(async move {
            if invoke::<(), _>("restart_app", &NoArgs {}).await.is_err() {
                self.update_status.update(|status| {
                    if let Some(status) = status {
                        status.state = UpdateState::Failed(
                            msg!("Could not restart. Close and reopen Tactibellum.").to_owned(),
                        );
                    }
                });
            }
        });
    }

    pub(crate) fn set_update_channel(self, channel: UpdateChannel) {
        #[derive(Serialize)]
        struct ChannelArgs {
            channel: UpdateChannel,
        }
        spawn_local(async move {
            if let Err(message) =
                invoke::<UpdateStatus, _>("set_update_channel", &ChannelArgs { channel }).await
            {
                self.update_status.update(|status| {
                    if let Some(status) = status {
                        status.state = UpdateState::Failed(message);
                    }
                });
            }
        });
    }

    pub(crate) fn retry_update(self) {
        spawn_local(async move {
            if invoke::<(), _>("retry_update", &NoArgs {}).await.is_err() {
                self.update_status.update(|status| {
                    if let Some(status) = status {
                        status.state = UpdateState::Failed(
                            msg!("Could not start the update check. Try again.").to_owned(),
                        );
                    }
                });
            }
        });
    }

    pub(crate) fn rescan(self, override_path: String, auto_watch: bool) {
        spawn_local(self.discover(override_path, auto_watch));
    }

    /// Follow the match sharing status. The app answers the request with the same event.
    fn follow_contribution(self) {
        spawn_local(async move {
            let _ = bridge::listen(
                "desktop://contribution-status",
                move |status: ContributionStatus| self.contribution.set(status),
            )
            .await;
            let _ = invoke::<(), _>("request_contribution_status", &NoArgs {}).await;
        });
    }

    pub(crate) fn set_contribution_consent(self, enabled: bool) {
        #[derive(Serialize)]
        struct ConsentArgs {
            enabled: bool,
        }
        let previous = self.contribution.with_untracked(|status| status.consent);
        self.contribution
            .update(|status| status.consent = Consent::from_answer(enabled));
        spawn_local(async move {
            if let Err(message) =
                invoke::<(), _>("set_contribution_consent", &ConsentArgs { enabled }).await
            {
                self.contribution.update(|status| status.consent = previous);
                self.error.set(Some(message));
            }
        });
    }

    pub(crate) fn toggle_watching(self) {
        if self.watching.get_untracked() {
            self.watching.set(false);
            self.active_watch_id.set(None);
            self.live_session.set(LiveSession::default());
            spawn_local(async move {
                if let Err(msg) = invoke::<(), _>("stop_watching", &NoArgs {}).await {
                    self.error.set(Some(msg));
                }
            });
        } else if let Some(install) = self.install.get_untracked() {
            self.generation.update(|g| *g += 1);
            let generation = self.generation.get_untracked();
            self.active_watch_id.set(Some(generation));
            self.watching.set(true);
            spawn_local(async move {
                let args = WatchArgs {
                    data_dir: &install.data_dir,
                    replays_dir: install.replays_dir.as_deref(),
                    watch_id: generation,
                };
                if let Err(msg) = invoke::<(), _>("start_watching", &args).await {
                    if self.is_current(generation) {
                        self.watching.set(false);
                        self.active_watch_id.set(None);
                        self.error.set(Some(msg));
                    }
                    return;
                }
                if self.is_current(generation) {
                    self.list_replays(generation).await;
                }
            });
        }
    }

    pub(crate) async fn load_replay_path(path: &str) -> Result<MatchSnapshot, String> {
        invoke::<MatchSnapshot, _>("load_replay", &PathArgs { path }).await
    }

    pub(crate) async fn detailed_fight(
        path: Option<String>,
        round: &tb_domain::RoundSnapshot,
        blue: &str,
        red: &str,
        map_id: Option<i32>,
    ) -> Result<([i32; 2], bool), String> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct DetailedFightArgs<'a> {
            path: Option<String>,
            round: &'a tb_domain::RoundSnapshot,
            blue: &'a str,
            red: &'a str,
            map_id: Option<i32>,
        }
        invoke(
            "detailed_fight",
            &DetailedFightArgs {
                path,
                round,
                blue,
                red,
                map_id,
            },
        )
        .await
    }

    /// Write `board` as a new file, to Downloads unless a folder is given.
    pub(crate) async fn export_board(
        board: &tb_ui::board_export::ExportBoard,
        replays_dir: Option<String>,
    ) -> Result<String, String> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ExportArgs<'a> {
            round: &'a tb_domain::RoundSnapshot,
            blue: &'a str,
            red: &'a str,
            map_id: Option<i32>,
            replays_dir: Option<String>,
        }
        invoke(
            "export_board",
            &ExportArgs {
                round: &board.round,
                blue: &board.blue,
                red: &board.red,
                map_id: board.map_id,
                replays_dir,
            },
        )
        .await
    }

    pub(crate) async fn coach(
        decision: &tb_actions::Decision,
    ) -> Result<tb_search::Report, String> {
        #[derive(Serialize)]
        struct CoachArgs<'a> {
            decision: &'a tb_actions::Decision,
        }
        invoke("coach", &CoachArgs { decision }).await
    }

    pub(crate) async fn cancel_coach() -> Result<(), String> {
        invoke::<(), _>("cancel_coach", &NoArgs {}).await
    }

    pub(crate) async fn kv_get(key: &str) -> Result<Option<String>, String> {
        #[derive(Serialize)]
        struct KeyArgs<'a> {
            key: &'a str,
        }
        invoke("kv_get", &KeyArgs { key }).await
    }

    pub(crate) async fn kv_set(key: &str, value: &str) -> Result<(), String> {
        #[derive(Serialize)]
        struct KvArgs<'a> {
            key: &'a str,
            value: &'a str,
        }
        invoke::<(), _>("kv_set", &KvArgs { key, value }).await
    }

    fn refresh_replays(self) {
        spawn_local(self.list_replays(self.generation.get_untracked()));
    }

    fn is_current(self, generation: u64) -> bool {
        self.generation.get_untracked() == generation
    }

    fn arm_library_timeout(self, generation: u64) {
        set_timeout(
            move || {
                self.handle_library_timeout(generation);
            },
            LIBRARY_LOAD_TIMEOUT,
        );
    }

    fn handle_library_timeout(self, generation: u64) {
        let current = self.generation.get_untracked();
        let next = self
            .library_status
            .with_untracked(|status| library_timeout_transition(current, generation, status));
        if let Some((next_gen, next_status)) = next {
            batch(|| {
                self.generation.set(next_gen);
                self.error.set(Some(LIBRARY_TIMEOUT_MESSAGE.to_owned()));
                self.library_status.set(next_status);
            });
        }
    }

    fn accepts_events(self, watch_id: u64) -> bool {
        self.watching.get_untracked()
            && self.install.with_untracked(Option::is_some)
            && self.active_watch_id.get_untracked() == Some(watch_id)
    }

    fn set_replays(self, replays: Vec<ReplayFile>) {
        batch(|| {
            self.replay_list_generation
                .update(|generation| *generation += 1);
            self.replays.set(replays);
        });
    }

    async fn list_replays(self, generation: u64) {
        let Some(root) = self.install.get_untracked().map(|i| i.replay_scan_root) else {
            return;
        };
        let result =
            invoke::<Vec<ReplayFile>, _>("list_replays", &ScanArgs { scan_root: &root }).await;
        if !self.is_current(generation) {
            return;
        }
        match result {
            Ok(list) => {
                self.set_replays(list);
                self.library_status.set(LibraryStatus::Ready);
            }
            Err(message) => {
                self.error.set(Some(message.clone()));
                self.library_status.set(LibraryStatus::Error(message));
            }
        }
    }

    async fn discover(self, override_path: String, auto_watch: bool) {
        self.generation.update(|g| *g += 1);
        let generation = self.generation.get_untracked();
        self.error.set(None);
        self.library_status.set(LibraryStatus::Loading);
        self.arm_library_timeout(generation);
        let override_path = Some(override_path.trim().to_owned()).filter(|p| !p.is_empty());
        let installs =
            invoke::<Vec<Install>, _>("discover_installs", &DiscoverArgs { override_path }).await;
        if !self.is_current(generation) {
            return;
        }
        let install = match installs {
            Ok(installs) => installs.into_iter().next(),
            Err(message) => {
                self.error.set(Some(message.clone()));
                self.library_status.set(LibraryStatus::Error(message));
                return;
            }
        };
        self.install.set(install.clone());
        self.watching.set(false);
        self.active_watch_id.set(None);
        self.live_session.set(LiveSession::default());
        self.ratings.set(MatchRatings::new());
        let Some(install) = install else {
            self.set_replays(Vec::new());
            self.library_status.set(LibraryStatus::Ready);
            if let Err(message) = invoke::<(), _>("stop_watching", &NoArgs {}).await
                && self.is_current(generation)
            {
                self.error.set(Some(message));
            }
            return;
        };
        if auto_watch {
            let args = WatchArgs {
                data_dir: &install.data_dir,
                replays_dir: install.replays_dir.as_deref(),
                watch_id: generation,
            };
            self.active_watch_id.set(Some(generation));
            self.watching.set(true);
            let watch = invoke::<(), _>("start_watching", &args).await;
            if !self.is_current(generation) {
                return;
            }
            if let Err(message) = watch {
                self.watching.set(false);
                self.active_watch_id.set(None);
                self.error.set(Some(message));
            }
        } else if let Err(message) = invoke::<(), _>("stop_watching", &NoArgs {}).await
            && self.is_current(generation)
        {
            self.error.set(Some(message));
        }
        self.list_replays(generation).await;
    }

    async fn listen(self) {
        let results = [
            bridge::listen(
                bridge::EVENT_REPLAY_CHANGED,
                move |payload: ReplayChanged| {
                    if self.accepts_events(payload.watch_id) {
                        self.refresh_replays();
                    }
                },
            )
            .await,
            bridge::listen(
                bridge::EVENT_LIVE_SESSION,
                move |payload: LiveSessionUpdate| {
                    if !self.accepts_events(payload.watch_id) {
                        return;
                    }
                    if self
                        .live_session
                        .with_untracked(|session| *session != payload.session)
                    {
                        self.live_session.set(payload.session);
                    }
                    if !payload.ratings.is_empty() {
                        self.ratings.update(|ratings| {
                            for (battle, players) in payload.ratings {
                                ratings.entry(battle).or_default().extend(players);
                            }
                        });
                    }
                },
            )
            .await,
            bridge::listen(bridge::EVENT_ERROR, move |payload: IngestErrorMessage| {
                if self.accepts_events(payload.watch_id) {
                    self.error.set(Some(payload.message));
                }
            })
            .await,
        ];
        match results.into_iter().find(Result::is_err) {
            Some(Err(message)) => self.listen_error.set(Some(message)),
            _ => self.listeners_ready.set(true),
        }
        self.listeners_pending.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_timeout_advances_generation_and_sets_error_when_loading() {
        let next = library_timeout_transition(2, 2, &LibraryStatus::Loading);
        assert_eq!(
            next,
            Some((3, LibraryStatus::Error(LIBRARY_TIMEOUT_MESSAGE.to_owned())))
        );
    }

    #[test]
    fn library_timeout_ignores_stale_generation_and_non_loading_states() {
        assert_eq!(
            library_timeout_transition(3, 2, &LibraryStatus::Loading),
            None
        );
        assert_eq!(
            library_timeout_transition(2, 2, &LibraryStatus::Ready),
            None
        );
        assert_eq!(
            library_timeout_transition(2, 2, &LibraryStatus::Error("failed".to_owned())),
            None
        );
    }
}
