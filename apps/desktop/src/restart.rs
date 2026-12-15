//! Clean AppImage relaunch and process-lifetime single-instance locking.

#[cfg(any(unix, test))]
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LOCK_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const LOCK_POLL_INTERVAL: Duration = Duration::from_millis(50);

#[cfg(any(unix, test))]
const STRIPPED_ENV_VARS: &[&str] = &["APPIMAGE", "APPDIR", "ARGV0", "OWD", "APPRUN_RUNTIME"];

/// Error returned when acquiring the single-instance runtime lock fails.
#[derive(Debug)]
pub(crate) enum LockError {
    AlreadyRunning,
    Io(io::Error),
}

impl From<io::Error> for LockError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Process-lifetime exclusive lock preventing overlapping desktop instances.
#[derive(Debug)]
pub(crate) struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    /// Acquire the default runtime lock, waiting briefly for an exiting instance.
    pub(crate) fn acquire_default() -> Result<Self, LockError> {
        let path = default_lock_path();
        Self::acquire_at(&path, LOCK_WAIT_TIMEOUT, LOCK_POLL_INTERVAL)
    }

    /// Acquire an exclusive lock at `path`, polling up to `timeout` if already held.
    pub(crate) fn acquire_at(
        path: &Path,
        timeout: Duration,
        poll_interval: Duration,
    ) -> Result<Self, LockError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;

        let deadline = Instant::now() + timeout;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self { _file: file }),
                Err(TryLockError::WouldBlock) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(LockError::AlreadyRunning);
                    }
                    let remaining = deadline.saturating_duration_since(now);
                    std::thread::sleep(poll_interval.min(remaining));
                }
                Err(TryLockError::Error(error)) => return Err(LockError::Io(error)),
            }
        }
    }
}

fn default_lock_path() -> PathBuf {
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
    {
        return runtime_dir.join("tactibellum").join("instance.lock");
    }
    std::env::temp_dir()
        .join("tactibellum")
        .join("instance.lock")
}

/// Filter AppImage runtime variables and `APPDIR` path entries without mutating the current process.
#[cfg(any(unix, test))]
pub(crate) fn sanitize_env<I>(vars: I, app_dir: Option<&Path>) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    let mut app_dirs = Vec::new();
    if let Some(dir) = app_dir.filter(|dir| !dir.as_os_str().is_empty()) {
        app_dirs.push(dir.to_path_buf());
        if let Ok(canonical) = dir.canonicalize()
            && !app_dirs.contains(&canonical)
        {
            app_dirs.push(canonical);
        }
    }

    let mut sanitized = Vec::new();
    for (key, value) in vars {
        if key
            .to_str()
            .is_some_and(|name| STRIPPED_ENV_VARS.contains(&name))
        {
            continue;
        }
        if app_dirs.is_empty() {
            sanitized.push((key, value));
            continue;
        }

        let entries: Vec<PathBuf> = std::env::split_paths(&value).collect();
        let has_app_dir_entry = entries
            .iter()
            .any(|entry| app_dirs.iter().any(|dir| entry.starts_with(dir)));
        if !has_app_dir_entry {
            sanitized.push((key, value));
            continue;
        }

        let remaining: Vec<PathBuf> = entries
            .into_iter()
            .filter(|entry| !app_dirs.iter().any(|dir| entry.starts_with(dir)))
            .collect();
        if remaining.is_empty() {
            continue;
        }
        if let Ok(joined) = std::env::join_paths(&remaining) {
            sanitized.push((key, joined));
        }
    }
    sanitized
}

#[cfg(any(unix, test))]
fn validate_relaunch_path(path: &Path) -> io::Result<PathBuf> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "relaunch path must be absolute",
        ));
    }
    let canonical = path.canonicalize()?;
    let metadata = std::fs::metadata(&canonical)?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "relaunch path must be a regular file",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "relaunch path is not executable",
            ));
        }
    }
    Ok(canonical)
}

#[cfg(unix)]
fn build_relaunch_command(
    executable: &Path,
    app_dir: Option<&Path>,
    env: Vec<(OsString, OsString)>,
) -> Command {
    use std::os::unix::process::CommandExt;

    let mut command = Command::new(executable);
    command
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);

    // Avoid keeping a working directory inside the old AppImage mount.
    if let Some(dir) = app_dir
        && let Ok(cwd) = std::env::current_dir()
        && cwd.starts_with(dir)
        && let Some(parent) = executable.parent()
    {
        command.current_dir(parent);
    }

    command
}

/// Spawn the validated installed AppImage in a detached process group with a clean environment.
#[cfg(unix)]
pub(crate) fn spawn_relaunch(path: &Path, app_dir: Option<&Path>) -> io::Result<()> {
    let executable = validate_relaunch_path(path)?;
    let env = sanitize_env(std::env::vars_os(), app_dir);
    let mut command = build_relaunch_command(&executable, app_dir, env);
    let _child = command.spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn sanitize_env_strips_appimage_vars_and_appdir_entries() {
        let app_dir = Path::new("/tmp/.mount_Tactib123");
        let input = vec![
            (
                OsString::from("APPIMAGE"),
                OsString::from("/opt/Tactibellum.AppImage"),
            ),
            (
                OsString::from("APPDIR"),
                OsString::from("/tmp/.mount_Tactib123"),
            ),
            (
                OsString::from("ARGV0"),
                OsString::from("./Tactibellum.AppImage"),
            ),
            (OsString::from("OWD"), OsString::from("/home/user")),
            (OsString::from("APPRUN_RUNTIME"), OsString::from("1")),
            (
                OsString::from("LD_LIBRARY_PATH"),
                OsString::from("/tmp/.mount_Tactib123/usr/lib:/usr/local/lib"),
            ),
            (
                OsString::from("GSETTINGS_SCHEMA_DIR"),
                OsString::from("/tmp/.mount_Tactib123/usr/share/glib-2.0/schemas"),
            ),
            (OsString::from("DISPLAY"), OsString::from(":0")),
            (
                OsString::from("DBUS_SESSION_BUS_ADDRESS"),
                OsString::from("unix:path=/run/user/1000/bus"),
            ),
            (OsString::from("HOME"), OsString::from("/home/user")),
        ];

        let sanitized: BTreeMap<OsString, OsString> =
            sanitize_env(input, Some(app_dir)).into_iter().collect();

        assert!(!sanitized.contains_key(&OsString::from("APPIMAGE")));
        assert!(!sanitized.contains_key(&OsString::from("APPDIR")));
        assert!(!sanitized.contains_key(&OsString::from("ARGV0")));
        assert!(!sanitized.contains_key(&OsString::from("OWD")));
        assert!(!sanitized.contains_key(&OsString::from("APPRUN_RUNTIME")));
        assert!(!sanitized.contains_key(&OsString::from("GSETTINGS_SCHEMA_DIR")));
        assert_eq!(
            sanitized.get(&OsString::from("LD_LIBRARY_PATH")),
            Some(&OsString::from("/usr/local/lib"))
        );
        assert_eq!(
            sanitized.get(&OsString::from("DISPLAY")),
            Some(&OsString::from(":0"))
        );
        assert_eq!(
            sanitized.get(&OsString::from("DBUS_SESSION_BUS_ADDRESS")),
            Some(&OsString::from("unix:path=/run/user/1000/bus"))
        );
        assert_eq!(
            sanitized.get(&OsString::from("HOME")),
            Some(&OsString::from("/home/user"))
        );
    }

    #[test]
    fn instance_lock_blocks_second_holder_and_waits_for_release() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join("instance.lock");

        let first = InstanceLock::acquire_at(
            &lock_path,
            Duration::from_millis(50),
            Duration::from_millis(10),
        )
        .unwrap();

        assert!(matches!(
            InstanceLock::acquire_at(
                &lock_path,
                Duration::from_millis(40),
                Duration::from_millis(10)
            ),
            Err(LockError::AlreadyRunning)
        ));

        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            drop(first);
        });

        let second = InstanceLock::acquire_at(
            &lock_path,
            Duration::from_secs(2),
            Duration::from_millis(10),
        )
        .unwrap();
        releaser.join().unwrap();
        drop(second);
    }

    #[cfg(unix)]
    #[test]
    fn validate_relaunch_path_checks_absolute_and_executable() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Tactibellum.AppImage");
        std::fs::write(&file, b"#!/bin/sh\n").unwrap();

        assert!(validate_relaunch_path(Path::new("relative/path")).is_err());
        assert!(validate_relaunch_path(&file).is_err());

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let validated = validate_relaunch_path(&file).unwrap();
        assert_eq!(validated, file.canonicalize().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn relaunch_spawns_detached_child_with_sanitized_env() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let app_dir = dir.path().join("mount");
        std::fs::create_dir_all(&app_dir).unwrap();
        let output = dir.path().join("child-env.txt");
        let script = dir.path().join("relaunch.sh");

        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf 'APPDIR=%s\\nAPPIMAGE=%s\\nLD=%s\\nKEEP=%s\\n' \"$APPDIR\" \"$APPIMAGE\" \"$LD_LIBRARY_PATH\" \"$KEEP_ME\" > \"{}\"\n",
                output.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        let executable = validate_relaunch_path(&script).unwrap();
        let env = sanitize_env(
            vec![
                (OsString::from("APPDIR"), app_dir.as_os_str().to_os_string()),
                (OsString::from("APPIMAGE"), OsString::from("/old/image")),
                (
                    OsString::from("LD_LIBRARY_PATH"),
                    OsString::from(format!("{}/usr/lib:/usr/lib", app_dir.display())),
                ),
                (OsString::from("KEEP_ME"), OsString::from("ok")),
                (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
            ],
            Some(&app_dir),
        );

        let mut command = build_relaunch_command(&executable, Some(&app_dir), env);
        let mut child = command.spawn().unwrap();
        let status = child.wait().unwrap();
        assert!(status.success());

        let contents = std::fs::read_to_string(&output).unwrap();
        assert_eq!(contents, "APPDIR=\nAPPIMAGE=\nLD=/usr/lib\nKEEP=ok\n");
    }
}
