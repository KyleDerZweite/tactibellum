//! Locates Mechabellum's data directory across Steam installs.
//!
//! Linux keeps the game data inside a Proton prefix. Windows keeps it in the
//! user profile under `AppData/LocalLow`.

use std::path::{Path, PathBuf};

/// Mechabellum's Steam App ID.
pub const MECHABELLUM_APP_ID: u32 = 669330;

/// Game data directory relative to a Steam library root.
pub const PROTON_DATA_SUBPATH: &str = "steamapps/compatdata/669330/pfx/drive_c/users/steamuser/AppData/LocalLow/GameRiver/Mechabellum";

/// Replay directory relative to a Steam library root.
pub const STEAM_REPLAY_SUBPATH: &str = "steamapps/common/Mechabellum/ProjectDatas/Replay";

/// Mechabellum's `LocalLow` data directory relative to the Windows user profile.
pub const WINDOWS_DATA_SUBPATH: &str = "AppData/LocalLow/GameRiver/Mechabellum";

/// How a Steam library root was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverySource {
    /// A root supplied by the caller.
    Override,
    /// A native Steam install under `$HOME` or `%ProgramFiles%`.
    NativeSteam,
    /// The Flatpak Steam install.
    FlatpakSteam,
    /// A secondary library listed in `libraryfolders.vdf` of `root`.
    LibraryFolder { root: PathBuf },
    /// The Windows `LocalLow` data directory, used when no replay folder was found.
    WindowsLocalLow,
}

/// Windows folders used to locate Mechabellum.
#[derive(Debug, Clone)]
pub struct WindowsLayout {
    /// The user profile that contains `AppData/LocalLow`.
    pub user_profile: PathBuf,
    /// Candidate Steam roots, in discovery order.
    pub steam_roots: Vec<PathBuf>,
}

#[cfg(windows)]
impl WindowsLayout {
    /// Read the Windows locations from the process environment and registry.
    pub fn from_env() -> Option<Self> {
        let user_profile = std::env::var_os("USERPROFILE")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)?;
        let mut steam_roots = registry_steam_roots();
        for (name, subfolder) in [
            ("ProgramFiles(x86)", "Steam"),
            ("ProgramFiles", "Steam"),
            ("LOCALAPPDATA", "Steam"),
        ] {
            if let Some(base) = env_path(name) {
                push_unique(&mut steam_roots, base.join(subfolder));
            }
        }
        Some(Self {
            user_profile,
            steam_roots,
        })
    }
}

#[cfg(windows)]
fn registry_steam_roots() -> Vec<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};

    let mut roots = Vec::new();
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = current_user.open_subkey_with_flags("Software\\Valve\\Steam", KEY_READ)
        && let Ok(path) = key.get_value::<String, _>("SteamPath")
    {
        push_unique(&mut roots, PathBuf::from(path));
    }

    let local_machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    for path in [
        "SOFTWARE\\WOW6432Node\\Valve\\Steam",
        "SOFTWARE\\Valve\\Steam",
    ] {
        if let Ok(key) = local_machine.open_subkey_with_flags(path, KEY_READ)
            && let Ok(install) = key.get_value::<String, _>("InstallPath")
        {
            push_unique(&mut roots, PathBuf::from(install));
        }
    }
    roots
}

#[cfg(windows)]
fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(windows)]
fn push_unique(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !path.as_os_str().is_empty() && !paths.contains(&path) {
        paths.push(path);
    }
}

/// Game data locations inside one Steam library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MechabellumPaths {
    /// The game's `LocalLow` data directory. Always exists for returned values.
    pub data_dir: PathBuf,
    /// `Player.log`, which may not exist until the game has run.
    pub player_log: PathBuf,
    /// The replay folder, if one exists yet.
    pub replays_dir: Option<PathBuf>,
    pub source: DiscoverySource,
}

impl MechabellumPaths {
    fn from_locations(
        data_dir: PathBuf,
        replays_dir: Option<PathBuf>,
        source: DiscoverySource,
    ) -> Self {
        Self {
            player_log: data_dir.join("Player.log"),
            replays_dir,
            data_dir,
            source,
        }
    }

    pub fn player_log_exists(&self) -> bool {
        self.player_log.is_file()
    }

    /// The folder to scan for replays: the replay folder, or the data directory.
    pub fn replay_scan_root(&self) -> &Path {
        self.replays_dir.as_deref().unwrap_or(&self.data_dir)
    }
}

/// Discover using the platform user profile. Returns an empty list when no
/// profile variable is set and no override is given.
#[cfg(not(windows))]
pub fn discover_from_env(override_root: Option<&Path>) -> Vec<MechabellumPaths> {
    match std::env::var_os("HOME") {
        Some(home) => discover(Path::new(&home), override_root),
        None => discover(Path::new(""), override_root),
    }
}

/// Discover using `%USERPROFILE%` and the standard Windows Steam roots.
#[cfg(windows)]
pub fn discover_from_env(override_root: Option<&Path>) -> Vec<MechabellumPaths> {
    WindowsLayout::from_env()
        .map_or_else(Vec::new, |layout| discover_windows(&layout, override_root))
}

/// Find every Steam library under `home` (plus `override_root`) that holds
/// Mechabellum data. `override_root` may be a Steam root or the data directory itself.
pub fn discover(home: &Path, override_root: Option<&Path>) -> Vec<MechabellumPaths> {
    let mut roots: Vec<(PathBuf, DiscoverySource)> = Vec::new();
    if let Some(root) = override_root {
        roots.push((root.to_path_buf(), DiscoverySource::Override));
    }
    if !home.as_os_str().is_empty() {
        for rel in [".local/share/Steam", ".steam/steam", ".steam/root"] {
            roots.push((home.join(rel), DiscoverySource::NativeSteam));
        }
        roots.push((
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            DiscoverySource::FlatpakSteam,
        ));
    }

    let libraries = collect_libraries(&roots);

    let mut seen = Vec::new();
    let mut found = Vec::new();
    for (library, source) in libraries {
        let (data_dir, replays_dir) =
            if source == DiscoverySource::Override && is_data_dir(&library) {
                let replays = steam_root_from_data_dir(&library)
                    .map(|root| root.join(STEAM_REPLAY_SUBPATH))
                    .filter(|dir| dir.is_dir());
                (library, replays)
            } else {
                let data = library.join(PROTON_DATA_SUBPATH);
                let replays = Some(library.join(STEAM_REPLAY_SUBPATH)).filter(|dir| dir.is_dir());
                (data, replays)
            };
        if !data_dir.is_dir() {
            continue;
        }
        let key = std::fs::canonicalize(&data_dir).unwrap_or_else(|_| data_dir.clone());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        found.push(MechabellumPaths::from_locations(
            data_dir,
            replays_dir,
            source,
        ));
    }
    found
}

/// Find Mechabellum data and replay folders on Windows.
///
/// The `LocalLow` data directory holds `Player.log`. Replays live inside one or
/// more Steam libraries, so the function returns one entry per existing replay
/// folder and falls back to the data directory when none was found.
pub fn discover_windows(
    layout: &WindowsLayout,
    override_root: Option<&Path>,
) -> Vec<MechabellumPaths> {
    let mut data_dir = layout.user_profile.join(WINDOWS_DATA_SUBPATH);
    let mut data_source = DiscoverySource::WindowsLocalLow;

    let mut roots: Vec<(PathBuf, DiscoverySource)> = Vec::new();
    if let Some(root) = override_root {
        roots.push((root.to_path_buf(), DiscoverySource::Override));
    }
    for root in &layout.steam_roots {
        roots.push((root.clone(), DiscoverySource::NativeSteam));
    }

    let libraries = collect_libraries(&roots);

    let mut found = Vec::new();
    let mut seen = Vec::new();
    for (library, source) in &libraries {
        if *source == DiscoverySource::Override && is_data_dir(library) {
            data_dir = library.clone();
            data_source = DiscoverySource::Override;
        }
    }
    for (library, source) in libraries {
        if source == DiscoverySource::Override && is_data_dir(&library) {
            continue;
        }
        let replays = library.join(STEAM_REPLAY_SUBPATH);
        if !replays.is_dir() {
            continue;
        }
        let key = std::fs::canonicalize(&replays).unwrap_or_else(|_| replays.clone());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        found.push(MechabellumPaths::from_locations(
            data_dir.clone(),
            Some(replays),
            source,
        ));
    }

    if found.is_empty() && data_dir.is_dir() {
        found.push(MechabellumPaths::from_locations(
            data_dir,
            None,
            data_source,
        ));
    }
    found
}

/// Expand Steam roots with the libraries listed in each `libraryfolders.vdf`.
fn collect_libraries(roots: &[(PathBuf, DiscoverySource)]) -> Vec<(PathBuf, DiscoverySource)> {
    let mut libraries = Vec::new();
    for (root, source) in roots {
        libraries.push((root.clone(), source.clone()));
        let vdf = root.join("steamapps/libraryfolders.vdf");
        if let Ok(text) = std::fs::read_to_string(&vdf) {
            for path in parse_library_folders(&text) {
                libraries.push((path, DiscoverySource::LibraryFolder { root: root.clone() }));
            }
        }
    }
    libraries
}

fn is_data_dir(path: &Path) -> bool {
    path.ends_with("GameRiver/Mechabellum") && path.is_dir()
}

fn steam_root_from_data_dir(data_dir: &Path) -> Option<&Path> {
    data_dir
        .ancestors()
        .find(|ancestor| ancestor.file_name().is_some_and(|name| name == "steamapps"))?
        .parent()
}

/// Extract the `"path"` values from a Steam `libraryfolders.vdf` file.
pub fn parse_library_folders(text: &str) -> Vec<PathBuf> {
    let tokens = tokenize_vdf(text);
    let mut paths = Vec::new();
    let mut i = 0;
    while i + 1 < tokens.len() {
        if let (VdfToken::Str(key), VdfToken::Str(value)) = (&tokens[i], &tokens[i + 1])
            && key.eq_ignore_ascii_case("path")
        {
            let path = PathBuf::from(value);
            if !value.is_empty() && !paths.contains(&path) {
                paths.push(path);
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    paths
}

#[derive(Debug, PartialEq)]
enum VdfToken {
    Str(String),
    Open,
    Close,
}

fn tokenize_vdf(text: &str) -> Vec<VdfToken> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => tokens.push(VdfToken::Open),
            '}' => tokens.push(VdfToken::Close),
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                let mut value = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => value.push('\n'),
                            Some('t') => value.push('\t'),
                            Some(other) => value.push(other),
                            None => {}
                        },
                        other => value.push(other),
                    }
                }
                tokens.push(VdfToken::Str(value));
            }
            _ => {}
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const VDF: &str = r#"
// Steam library list
"libraryfolders"
{
    "0"
    {
        "path"      "/home/user/.local/share/Steam"
        "label"     ""
        "apps"
        {
            "228980"    "1234"
            "669330"    "5678"
        }
    }
    "1"  {  "path" "/mnt/games/Steam Library" // trailing comment
        "apps" { }
    }
    "2"
    {
        "path"  "/mnt/odd \"quoted\" \\dir"
    }
}
"#;

    #[test]
    fn parses_library_paths() {
        assert_eq!(
            parse_library_folders(VDF),
            vec![
                PathBuf::from("/home/user/.local/share/Steam"),
                PathBuf::from("/mnt/games/Steam Library"),
                PathBuf::from("/mnt/odd \"quoted\" \\dir"),
            ]
        );
    }

    #[test]
    fn ignores_garbage() {
        assert!(parse_library_folders("").is_empty());
        assert!(parse_library_folders("{ \"path\" ").is_empty());
    }

    fn make_data(library: &Path) -> PathBuf {
        let dir = library.join(PROTON_DATA_SUBPATH);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_native_steam() {
        let home = tempfile::tempdir().unwrap();
        let steam = home.path().join(".local/share/Steam");
        let data = make_data(&steam);
        let replays = steam.join(STEAM_REPLAY_SUBPATH);
        fs::create_dir_all(&replays).unwrap();
        let found = discover(home.path(), None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].source, DiscoverySource::NativeSteam);
        assert_eq!(found[0].data_dir, data);
        assert_eq!(found[0].replays_dir, Some(replays));
        assert!(!found[0].player_log_exists());
    }

    #[test]
    #[cfg(unix)]
    fn dedupes_symlinked_native_roots() {
        let home = tempfile::tempdir().unwrap();
        let steam = home.path().join(".local/share/Steam");
        make_data(&steam);
        fs::create_dir(home.path().join(".steam")).unwrap();
        std::os::unix::fs::symlink(&steam, home.path().join(".steam/steam")).unwrap();
        std::os::unix::fs::symlink(&steam, home.path().join(".steam/root")).unwrap();
        assert_eq!(discover(home.path(), None).len(), 1);
    }

    #[test]
    fn finds_flatpak_and_secondary_library() {
        let home = tempfile::tempdir().unwrap();
        let flatpak = home
            .path()
            .join(".var/app/com.valvesoftware.Steam/.local/share/Steam");
        fs::create_dir_all(flatpak.join("steamapps")).unwrap();
        let library = home.path().join("games lib");
        let data = make_data(&library);
        let vdf = format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
            flatpak.display().to_string().replace('\\', "\\\\"),
            library.display().to_string().replace('\\', "\\\\")
        );
        fs::write(flatpak.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
        fs::write(data.join("Player.log"), "hello\n").unwrap();

        let found = discover(home.path(), None);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].source,
            DiscoverySource::LibraryFolder { root: flatpak }
        );
        assert!(found[0].player_log_exists());
        assert_eq!(found[0].replays_dir, None);
        assert_eq!(found[0].replay_scan_root(), data);
    }

    #[test]
    fn override_wins_and_accepts_data_dir() {
        let home = tempfile::tempdir().unwrap();
        make_data(&home.path().join(".local/share/Steam"));
        let custom = tempfile::tempdir().unwrap();
        let data = make_data(custom.path());

        let by_root = discover(home.path(), Some(custom.path()));
        assert_eq!(by_root.len(), 2);
        assert_eq!(by_root[0].source, DiscoverySource::Override);
        assert_eq!(by_root[0].data_dir, data);

        let by_data = discover(home.path(), Some(&data));
        assert_eq!(by_data[0].source, DiscoverySource::Override);
        assert_eq!(by_data[0].data_dir, data);
    }

    #[test]
    fn empty_home_finds_nothing() {
        let home = tempfile::tempdir().unwrap();
        assert!(discover(home.path(), None).is_empty());
    }

    fn windows_layout(home: &Path) -> WindowsLayout {
        WindowsLayout {
            user_profile: home.to_path_buf(),
            steam_roots: vec![home.join("Steam")],
        }
    }

    fn make_windows_data(home: &Path) -> PathBuf {
        let data = home.join(WINDOWS_DATA_SUBPATH);
        fs::create_dir_all(&data).unwrap();
        data
    }

    #[test]
    fn windows_layout_finds_local_low_data_and_replays() {
        let home = tempfile::tempdir().unwrap();
        let data = make_windows_data(home.path());
        let replays = home.path().join("Steam").join(STEAM_REPLAY_SUBPATH);
        fs::create_dir_all(&replays).unwrap();

        let found = discover_windows(&windows_layout(home.path()), None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].data_dir, data);
        assert_eq!(found[0].replays_dir, Some(replays));
        assert_eq!(found[0].source, DiscoverySource::NativeSteam);
    }

    #[test]
    fn windows_layout_falls_back_to_local_low() {
        let home = tempfile::tempdir().unwrap();
        let data = make_windows_data(home.path());

        let found = discover_windows(&windows_layout(home.path()), None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].source, DiscoverySource::WindowsLocalLow);
        assert_eq!(found[0].replays_dir, None);
        assert_eq!(found[0].replay_scan_root(), data);
    }

    #[test]
    fn windows_layout_follows_a_secondary_library() {
        let home = tempfile::tempdir().unwrap();
        make_windows_data(home.path());
        let steam = home.path().join("Steam");
        fs::create_dir_all(steam.join("steamapps")).unwrap();
        let library = home.path().join("Games");
        let replays = library.join(STEAM_REPLAY_SUBPATH);
        fs::create_dir_all(&replays).unwrap();
        let vdf = format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} }}",
            library.display().to_string().replace('\\', "\\\\")
        );
        fs::write(steam.join("steamapps/libraryfolders.vdf"), vdf).unwrap();

        let found = discover_windows(&windows_layout(home.path()), None);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].source,
            DiscoverySource::LibraryFolder { root: steam }
        );
        assert_eq!(found[0].replays_dir, Some(replays));
    }

    #[test]
    fn windows_layout_accepts_a_data_directory_override() {
        let home = tempfile::tempdir().unwrap();
        make_windows_data(home.path());
        let custom = tempfile::tempdir().unwrap();
        let data = make_windows_data(custom.path());

        let found = discover_windows(&windows_layout(home.path()), Some(&data));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].data_dir, data);
        assert_eq!(found[0].source, DiscoverySource::Override);
        assert_eq!(found[0].replays_dir, None);
    }
}
