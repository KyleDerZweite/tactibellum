//! Desktop update status. The native updater is available in signed Linux AppImages.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tb_domain::msg;

use crate::commands::AppStoreState;

const CHANNEL_KEY: &str = "update_channel";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const STATUS_EVENT: &str = "desktop://update-status";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "detail", rename_all = "camelCase")]
enum Status {
    #[default]
    Unavailable,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    Idle,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    Checking,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    Downloading,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    UpToDate,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    Ready(String),
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    Failed(&'static str),
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    Reopen(&'static str),
}

impl Status {
    /// No check, download or finished update is pending.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn can_check(&self) -> bool {
        matches!(self, Self::Idle | Self::UpToDate | Self::Failed(_))
    }

    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    fn can_check(&self) -> bool {
        false
    }
}

/// The feed an installed app follows. Stable releases reach both channels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Channel {
    #[default]
    Stable,
    Nightly,
}

impl Channel {
    /// The saved choice, or the channel the running version was released on.
    fn resolve(saved: Option<&str>, version: &str) -> Self {
        saved
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or(if version.contains("-nightly.") {
                Self::Nightly
            } else {
                Self::Stable
            })
    }
}

#[derive(Debug, Serialize, Clone)]
pub(crate) struct UpdateStatus {
    version: String,
    channel: Channel,
    #[serde(flatten)]
    status: Status,
}

#[derive(Debug, Default)]
pub(crate) struct UpdateState {
    status: Mutex<Status>,
    channel: Mutex<Channel>,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    image: std::sync::OnceLock<linux::AppImage>,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    restarting: std::sync::atomic::AtomicBool,
}

fn snapshot(app: &AppHandle, status: &Status) -> UpdateStatus {
    UpdateStatus {
        version: app.package_info().version.to_string(),
        channel: *app
            .state::<UpdateState>()
            .channel
            .lock()
            .expect("update channel lock"),
        status: status.clone(),
    }
}

#[tauri::command]
pub(crate) fn update_status(app: AppHandle, state: State<'_, UpdateState>) -> UpdateStatus {
    snapshot(&app, &state.status.lock().expect("update status lock"))
}

#[tauri::command]
pub(crate) fn retry_update(app: AppHandle) {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    linux::check(&app);
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = app;
}

/// Saves the channel and checks its feed right away.
#[tauri::command]
pub(crate) fn set_update_channel(
    channel: Channel,
    app: AppHandle,
    state: State<'_, UpdateState>,
) -> Result<UpdateStatus, String> {
    {
        // Held until the channel changed, so no check can start on the old feed in between.
        let status = state.status.lock().expect("update status lock");
        if !status.can_check() {
            return Err(
                msg!("Wait for the current update to finish before switching channels.").into(),
            );
        }
        let raw = serde_json::to_string(&channel).map_err(|error| error.to_string())?;
        app.state::<AppStoreState>().with_store(|store| {
            store
                .set_kv(CHANNEL_KEY, &raw)
                .map_err(|error| error.sanitized_message())
        })?;
        *state.channel.lock().expect("update channel lock") = channel;
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    linux::check(&app);
    Ok(update_status(app.clone(), state))
}

/// Relaunches the replaced AppImage once an update is installed.
#[tauri::command]
pub(crate) fn restart_app(app: AppHandle, state: State<'_, UpdateState>) {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    linux::restart(&app, &state);
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = (app, state);
}

pub(crate) fn setup(app: &AppHandle) {
    let saved = app
        .state::<AppStoreState>()
        .with_store(|store| {
            store
                .get_kv(CHANNEL_KEY)
                .map_err(|error| error.sanitized_message())
        })
        .unwrap_or_default();
    let version = app.package_info().version.to_string();
    *app.state::<UpdateState>()
        .channel
        .lock()
        .expect("update channel lock") = Channel::resolve(saved.as_deref(), &version);
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    linux::setup(app);
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = app;
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod linux {
    use std::fs::{File, Metadata, Permissions};
    use std::io::{self, Write};
    use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use tauri::utils::{config::BundleType, platform::bundle_type};
    use tauri::{Emitter, Url};
    use tauri_plugin_updater::{Config, UpdaterExt};
    use tb_domain::msg;
    use tempfile::NamedTempFile;
    use xattr::FileExt as XattrFileExt;

    use super::{AppHandle, Channel, Manager, STATUS_EVENT, Status, UpdateState, snapshot};

    const TARGET: &str = "linux-x86_64";
    const INSTALLED_VERSION: &str = "user.tactibellum.version";
    const INSTALL_ERROR: &str = msg!(
        "Could not write the update. Move the AppImage to a writable folder and reopen it, or try again."
    );

    impl UpdateState {
        fn set(&self, app: &AppHandle, status: Status) {
            let mut current = self.status.lock().expect("update status lock");
            *current = status;
            let _ = app.emit(STATUS_EVENT, snapshot(app, &current));
        }

        fn begin_restart(&self) -> bool {
            let current = self.status.lock().expect("update status lock");
            matches!(*current, Status::Ready(_))
                && !self
                    .restarting
                    .swap(true, std::sync::atomic::Ordering::AcqRel)
        }
    }

    pub(super) fn restart(app: &AppHandle, state: &UpdateState) {
        if !state.begin_restart() {
            return;
        }
        let Some(image) = state.image.get() else {
            state
                .restarting
                .store(false, std::sync::atomic::Ordering::Release);
            return;
        };
        let app_dir = app.env().appdir;
        match crate::restart::spawn_relaunch(image.path(), app_dir.as_deref().map(Path::new)) {
            Ok(()) => app.exit(0),
            Err(error) => {
                eprintln!("could not relaunch the updated AppImage: {error}");
                state
                    .restarting
                    .store(false, std::sync::atomic::Ordering::Release);
            }
        }
    }

    pub(super) fn setup(app: &AppHandle) {
        let Some(config) = app.config().plugins.0.get("updater") else {
            return;
        };
        if bundle_type() != Some(BundleType::AppImage) {
            return;
        }
        let Ok(config) = serde_json::from_value::<Config>(config.clone()) else {
            return;
        };
        if config.pubkey.trim().is_empty()
            || config.endpoints.is_empty()
            || !config.require_signed_version
            || config.allow_downgrades
            || config.dangerous_insecure_transport_protocol
            || config.dangerous_accept_invalid_certs
            || config.dangerous_accept_invalid_hostnames
        {
            return;
        }

        let env = app.env();
        let (Some(image), Some(app_dir)) = (env.appimage, env.appdir) else {
            return;
        };
        // The bundled executable runs inside the directory mounted or extracted by AppImage.
        if !Path::new(&app_dir)
            .canonicalize()
            .is_ok_and(|dir| std::env::current_exe().is_ok_and(|exe| exe.starts_with(dir)))
        {
            return;
        }

        let state = app.state::<UpdateState>();
        let version = app.package_info().version.to_string();
        let image = match AppImage::open(Path::new(&image), &version) {
            Ok(image) => image,
            Err(InstallError::Changed) => {
                state.set(app, install_status(InstallError::Changed));
                return;
            }
            Err(error) => {
                eprintln!("could not open the running AppImage: {error:?}");
                state.set(
                    app,
                    Status::Reopen(msg!(
                        "Could not open the AppImage. Reopen it from a readable folder."
                    )),
                );
                return;
            }
        };
        if let Err(error) = app.plugin(tauri_plugin_updater::Builder::new().build()) {
            eprintln!("could not initialize the updater: {error}");
            state.set(
                app,
                Status::Reopen(msg!(
                    "Could not initialize automatic updates. Reopen the AppImage."
                )),
            );
            return;
        }
        state.image.set(image).expect("setup runs once");
        state.set(app, Status::Idle);
        check(app);
    }

    pub(super) fn check(app: &AppHandle) {
        let state = app.state::<UpdateState>();
        if state.image.get().is_none() {
            return;
        }
        {
            let mut current = state.status.lock().expect("update status lock");
            if !current.can_check() {
                return;
            }
            *current = Status::Checking;
            let _ = app.emit(STATUS_EVENT, snapshot(app, &current));
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let status = check_and_install(&app).await;
            app.state::<UpdateState>().set(&app, status);
        });
    }

    /// The release config lists the stable feed first and the nightly feed second.
    fn endpoint(app: &AppHandle, channel: Channel) -> Result<Url, tauri_plugin_updater::Error> {
        let config = app
            .config()
            .plugins
            .0
            .get("updater")
            .and_then(|config| serde_json::from_value::<Config>(config.clone()).ok());
        config
            .and_then(|config| feed(config.endpoints, channel))
            .ok_or(tauri_plugin_updater::Error::EmptyEndpoints)
    }

    fn feed(mut endpoints: Vec<Url>, channel: Channel) -> Option<Url> {
        let index = match channel {
            Channel::Stable => 0,
            Channel::Nightly => 1.min(endpoints.len().checked_sub(1)?),
        };
        (index < endpoints.len()).then(|| endpoints.swap_remove(index))
    }

    async fn check_and_install(app: &AppHandle) -> Status {
        let state = app.state::<UpdateState>();
        let image = state.image.get().expect("updater started with an AppImage");
        let channel = *state.channel.lock().expect("update channel lock");
        let result = async {
            app.updater_builder()
                .endpoints(vec![endpoint(app, channel)?])?
                .target(TARGET)
                .timeout(Duration::from_secs(120))
                .configure_client(|client| client.https_only(true))
                .build()?
                .check()
                .await
        }
        .await;
        let update = match result {
            Ok(Some(update)) => update,
            Ok(None) => return Status::UpToDate,
            Err(error) => {
                eprintln!("could not check for an update: {error}");
                return Status::Failed(msg!("Could not check for updates. Try again."));
            }
        };
        let temp = match image.prepare() {
            Ok(temp) => temp,
            Err(error) => return install_status(error),
        };
        state.set(app, Status::Downloading);
        let bytes = match update.download(|_, _| {}, || {}).await {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("could not download or verify the update: {error}");
                return Status::Failed(msg!("Could not download or verify the update. Try again."));
            }
        };
        let app = app.clone();
        let version = update.version;
        let installed = tauri::async_runtime::spawn_blocking(move || {
            app.state::<UpdateState>()
                .image
                .get()
                .expect("updater started with an AppImage")
                .install(temp, &bytes, &version)?;
            Ok(version)
        })
        .await;
        match installed {
            Ok(Ok(version)) => Status::Ready(version),
            Ok(Err(error)) => install_status(error),
            Err(error) => {
                eprintln!("could not finish the AppImage update: {error}");
                Status::Failed(INSTALL_ERROR)
            }
        }
    }

    #[derive(Debug)]
    enum InstallError {
        Changed,
        InvalidImage,
        Io(io::Error),
    }

    impl From<io::Error> for InstallError {
        fn from(error: io::Error) -> Self {
            Self::Io(error)
        }
    }

    fn install_status(error: InstallError) -> Status {
        match error {
            InstallError::Changed => Status::Reopen(msg!(
                "The AppImage changed on disk. Reopen it to check for updates."
            )),
            InstallError::InvalidImage => Status::Failed(msg!(
                "The downloaded update is not an AppImage. Try again when a new release is available."
            )),
            InstallError::Io(error) => {
                eprintln!("could not replace the AppImage: {error}");
                Status::Failed(INSTALL_ERROR)
            }
        }
    }

    #[derive(Debug)]
    pub(super) struct AppImage {
        path: PathBuf,
        original: File,
        metadata: Metadata,
    }

    impl AppImage {
        fn path(&self) -> &Path {
            &self.path
        }

        fn open(path: &Path, running_version: &str) -> Result<Self, InstallError> {
            let path = path.canonicalize()?;
            let original = File::open(&path)?;
            let metadata = original.metadata()?;
            let mut header = [0; 11];
            if !metadata.is_file()
                || original.read_exact_at(&mut header, 0).is_err()
                || !is_appimage(&header)
            {
                return Err(InstallError::InvalidImage);
            }
            // The runtime can mount the old image just before another instance
            // replaces its path. Reject that instance when it opens the new inode.
            if original
                .get_xattr(INSTALLED_VERSION)?
                .is_some_and(|version| version != running_version.as_bytes())
            {
                return Err(InstallError::Changed);
            }
            Ok(Self {
                path,
                original,
                metadata,
            })
        }

        fn check_original(&self) -> Result<(), InstallError> {
            let current = match self.path.symlink_metadata() {
                Ok(current) => current,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(InstallError::Changed);
                }
                Err(error) => return Err(error.into()),
            };
            let fingerprint = |m: &Metadata| {
                (
                    m.dev(),
                    m.ino(),
                    m.len(),
                    m.mtime(),
                    m.mtime_nsec(),
                    m.ctime(),
                    m.ctime_nsec(),
                )
            };
            if !current.is_file() || fingerprint(&current) != fingerprint(&self.metadata) {
                return Err(InstallError::Changed);
            }
            Ok(())
        }

        fn prepare(&self) -> Result<NamedTempFile, InstallError> {
            self.check_original()?;
            let dir = self.path.parent().expect("canonical AppImage has a parent");
            Ok(NamedTempFile::new_in(dir)?)
        }

        fn install(
            &self,
            mut temp: NamedTempFile,
            bytes: &[u8],
            version: &str,
        ) -> Result<(), InstallError> {
            if !is_appimage(bytes) {
                return Err(InstallError::InvalidImage);
            }
            temp.write_all(bytes)?;
            temp.as_file()
                .set_xattr(INSTALLED_VERSION, version.as_bytes())?;
            temp.as_file().set_permissions(Permissions::from_mode(
                (self.metadata.mode() & 0o777) | 0o100,
            ))?;
            temp.as_file().sync_all()?;

            // The open inode keeps its identity across renames. Lock across the final
            // check and rename so two instances of the old version cannot both replace it.
            self.original.try_lock().map_err(|error| match error {
                std::fs::TryLockError::WouldBlock => InstallError::Changed,
                std::fs::TryLockError::Error(error) => InstallError::Io(error),
            })?;
            let result = self.check_original().and_then(|()| {
                temp.persist(&self.path).map_err(|error| error.error)?;
                Ok(())
            });
            let _ = self.original.unlock();
            result
        }
    }

    fn is_appimage(bytes: &[u8]) -> bool {
        bytes.starts_with(b"\x7fELF") && bytes.get(8..11) == Some(b"AI\x02")
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const OLD: &[u8] = b"\x7fELF\0\0\0\0AI\x02old";
        const NEW: &[u8] = b"\x7fELF\0\0\0\0AI\x02new";
        const OLD_VERSION: &str = "0.1.0";
        const NEW_VERSION: &str = "0.1.1";

        #[test]
        fn replacement_is_atomic_executable_and_once_per_running_image() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("Tactibellum.AppImage");
            std::fs::write(&path, OLD).unwrap();
            let image = AppImage::open(&path, OLD_VERSION).unwrap();
            let other_instance = AppImage::open(&path, OLD_VERSION).unwrap();
            let temp = image.prepare().unwrap();
            let other_temp = other_instance.prepare().unwrap();
            assert_eq!(temp.path().parent(), path.parent());
            image.install(temp, NEW, NEW_VERSION).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), NEW);
            assert_ne!(path.metadata().unwrap().mode() & 0o100, 0);
            let mut reading_old = [0; OLD.len()];
            image.original.read_exact_at(&mut reading_old, 0).unwrap();
            assert_eq!(reading_old, OLD);
            assert!(matches!(
                other_instance.install(other_temp, OLD, OLD_VERSION),
                Err(InstallError::Changed)
            ));
            assert!(matches!(
                AppImage::open(&path, OLD_VERSION),
                Err(InstallError::Changed)
            ));
            assert!(AppImage::open(&path, NEW_VERSION).is_ok());
            assert_eq!(std::fs::read(&path).unwrap(), NEW);
        }

        #[test]
        fn invalid_or_unwritable_update_leaves_original() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("Tactibellum.AppImage");
            std::fs::write(&path, OLD).unwrap();
            let image = AppImage::open(&path, OLD_VERSION).unwrap();
            let temp = image.prepare().unwrap();
            assert!(matches!(
                image.install(temp, b"invalid", NEW_VERSION),
                Err(InstallError::InvalidImage)
            ));
            let temp = image.prepare().unwrap();
            let temp_path = temp.path().to_path_buf();
            std::fs::remove_file(temp_path).unwrap();
            assert!(matches!(
                image.install(temp, NEW, NEW_VERSION),
                Err(InstallError::Io(_))
            ));
            assert_eq!(std::fs::read(&path).unwrap(), OLD);
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        }

        #[test]
        fn each_channel_reads_its_own_feed() {
            let urls = ["https://a.invalid/stable", "https://a.invalid/nightly"]
                .map(|url| url.parse::<Url>().unwrap());
            for (channel, expected) in [(Channel::Stable, 0), (Channel::Nightly, 1)] {
                assert_eq!(feed(urls.to_vec(), channel).as_ref(), Some(&urls[expected]));
                assert_eq!(feed(urls[..1].to_vec(), channel).as_ref(), Some(&urls[0]));
                assert_eq!(feed(Vec::new(), channel), None);
            }
        }

        #[test]
        fn restart_guard_allows_only_one_launch_from_ready() {
            let state = UpdateState::default();
            assert!(!state.begin_restart());

            *state.status.lock().unwrap() = Status::Ready(NEW_VERSION.to_owned());
            assert!(state.begin_restart());
            assert!(!state.begin_restart());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_channel_wins_over_the_running_version() {
        let nightly = "0.1.6-nightly.20261224.1";
        assert_eq!(Channel::resolve(None, "0.1.6"), Channel::Stable);
        assert_eq!(Channel::resolve(None, nightly), Channel::Nightly);
        assert_eq!(
            Channel::resolve(Some("\"stable\""), nightly),
            Channel::Stable
        );
        assert_eq!(
            Channel::resolve(Some("\"nightly\""), "0.1.6"),
            Channel::Nightly
        );
        assert_eq!(Channel::resolve(Some("garbage"), "0.1.6"), Channel::Stable);
    }
}
