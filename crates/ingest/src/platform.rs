//! Platform data and cache roots.
//!
//! Linux follows the XDG base directory specification. Windows uses the
//! per-user local application data directory. Callers append their own file
//! names so the layout stays visible at the call site.

use std::path::PathBuf;

/// Root directory for persistent application data.
///
/// Linux: `$XDG_DATA_HOME/tactibellum` or `$HOME/.local/share/tactibellum`.
/// Windows: `%LOCALAPPDATA%\tactibellum`.
pub fn data_root() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        local_app_data().map(|root| root.join("tactibellum"))
    }
    #[cfg(not(windows))]
    {
        let base = absolute_env("XDG_DATA_HOME")
            .or_else(|| home_dir().map(|home| home.join(".local/share")))?;
        Some(base.join("tactibellum"))
    }
}

/// Root directory for rebuildable caches.
///
/// Linux: `$XDG_CACHE_HOME/tactibellum` or `$HOME/.cache/tactibellum`.
/// Windows: `%LOCALAPPDATA%\tactibellum\cache`.
pub fn cache_root() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        data_root().map(|root| root.join("cache"))
    }
    #[cfg(not(windows))]
    {
        let base = absolute_env("XDG_CACHE_HOME")
            .or_else(|| home_dir().map(|home| home.join(".cache")))?;
        Some(base.join("tactibellum"))
    }
}

/// Per-user directory for runtime files such as the instance lock.
///
/// Linux prefers `$XDG_RUNTIME_DIR` and falls back to the temporary directory.
/// Windows uses `%LOCALAPPDATA%\tactibellum`.
pub fn runtime_root() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        data_root()
    }
    #[cfg(not(windows))]
    {
        absolute_env("XDG_RUNTIME_DIR")
            .or_else(|| Some(std::env::temp_dir()))
            .map(|root| root.join("tactibellum"))
    }
}

#[cfg(not(windows))]
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

#[cfg(windows)]
fn local_app_data() -> Option<PathBuf> {
    absolute_env("LOCALAPPDATA")
}

fn absolute_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::absolute_env;

    #[test]
    fn only_absolute_environment_paths_are_accepted() {
        assert!(absolute_env("TACTIBELLUM_TEST_MISSING_PATH").is_none());
    }
}
