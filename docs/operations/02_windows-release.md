# Windows support

Tactibellum ships a Linux x86_64 AppImage. macOS is out of scope. This page lists what the Windows port covers, what remains before a public build, and the decisions behind both. The tracking issue is [#17](https://github.com/KyleDerZweite/tactibellum/issues/17).

## Status

The core port is implemented and a separate CI workflow builds it on `windows-latest`. No Windows installer has been tested on real hardware yet, so the public download stays Linux-only until that check passes.

| Area | State |
| --- | --- |
| Game path discovery | Implemented, unit-tested with temporary profile trees |
| Data, cache and lock paths | Implemented in `tb_ingest::platform` |
| NSIS bundle and `.ico` icon | Implemented, built manually in CI |
| Windows CI checks | Implemented as a separate manual workflow |
| Automatic updates | Intentionally off. The AppImage updater is compiled only on Linux |
| Hardware QA and signing | Open |

## Game paths

`discover_from_env` keeps one signature on both platforms. Linux reads `$HOME`, Steam, Proton and Flatpak roots. Windows reads `%USERPROFILE%` and these Steam roots, in order:

1. `HKCU\Software\Valve\Steam` value `SteamPath`
2. `HKLM\SOFTWARE\WOW6432Node\Valve\Steam` value `InstallPath`
3. `HKLM\SOFTWARE\Valve\Steam` value `InstallPath`
4. `%ProgramFiles(x86)%\Steam`, `%ProgramFiles%\Steam`, `%LOCALAPPDATA%\Steam`

The registry catches Steam installed outside the default folders. The environment fallbacks still cover a fresh or portable install, and the manual folder override in Settings remains the last resort.

Windows locations:

- Logs: `%USERPROFILE%\AppData\LocalLow\GameRiver\Mechabellum\Player.log`
- Replays: `<steam library>\steamapps\common\Mechabellum\ProjectDatas\Replay`
- Extra libraries: parsed from each root's `steamapps\libraryfolders.vdf` with the shared parser

The `LocalLow` folder holds the log for every library, so discovery returns one entry per replay folder and reuses that log path. When no replay folder exists yet, one entry falls back to `LocalLow` so the live watcher still works after a first launch.

## Data, cache and lock paths

`crates/ingest/src/platform.rs` owns the three roots. Call sites append their own file names.

| File | Linux | Windows |
| --- | --- | --- |
| Database | `$XDG_DATA_HOME/tactibellum/tactibellum.db` or `$HOME/.local/share/tactibellum/tactibellum.db` | `%LOCALAPPDATA%\tactibellum\tactibellum.db` |
| Replay cache | `$XDG_CACHE_HOME/tactibellum/replay-cache.json` or `$HOME/.cache/tactibellum/replay-cache.json` | `%LOCALAPPDATA%\tactibellum\cache\replay-cache.json` |
| Instance lock | `$XDG_RUNTIME_DIR/tactibellum/instance.lock`, else the temporary directory | `%LOCALAPPDATA%\tactibellum\instance.lock` |

Only absolute environment paths are accepted. `File::try_lock` maps to `LockFileEx` on Windows, so the single-instance lock needs no separate implementation.

## Bundle and installer

- `apps/desktop/icons/icon.ico` holds 256, 128, 64, 48, 32 and 16 pixel frames generated from `icon.png`.
- `apps/desktop/tauri.windows.conf.json` sets `bundle.targets = ["nsis"]` and lists both icons. Tauri merges this file only on Windows.
- WebView2 ships with Windows 11 and normally arrives on Windows 10 through Edge. The default bootstrapper stays in place.
- The main window uses `decorations: false`. The custom title bar, window controls, resizing and snapping need a check on real hardware.

## Updates

`apps/desktop/src/updates.rs` implements the AppImage feed only. Every updater entry point is compiled under `target_os = "linux"` with `target_arch = "x86_64"`, so Windows reports `unavailable` and the update card stays hidden. Players update by downloading the next installer.

A Tauri NSIS updater would need a Windows entry in `latest.json`, a certificate decision and a second signature path. Do not reuse the AppImage code path on Windows.

## CI

`.github/workflows/ci-windows.yml` runs only through `workflow_dispatch`. It is not attached to `v*.*.*` tags and does not block a Linux patch release.

- `check` always runs: Trunk build, workspace Clippy with `-D warnings`, workspace tests.
- `.gitattributes` turns off line-ending conversion. Fixtures and models are hashed or compared byte for byte, and a CRLF checkout breaks them.
- `installer` runs when the dispatch input `bundle` is true: builds `tauri build --ci --bundles nsis` and uploads the `.exe` artifact.

Add a release job only after a Windows build passes hardware QA and the signing decision.

## Verification checklist

- Discovery with a temporary `%USERPROFILE%` tree, a fake `libraryfolders.vdf` and a Steam root outside `Program Files`. Unit tests cover the first two.
- `Player.log` tailing on a real install, including log rotation.
- Replay import, **Rescan**, SQLite cache and the single-instance lock.
- Live match with 1v1, 2v2 and FFA boards.
- Mechcore simulation and Coach on a 40-squad board.
- Custom title bar: drag, double click to maximize, snap layouts, minimize, close.
- Installer upgrade over an older version, plus an uninstall that keeps replay data.

## Remaining work

| Slice | Estimate | Risk |
| --- | --- | --- |
| Hardware QA on Windows 10 and 11 | 1 to 2 days | Medium, needs a Windows machine |
| Title bar and window behavior | 0.5 day | Medium, custom chrome |
| Updates and signing | 2 to 3 days | Medium, needs a certificate decision |

Windows support does not change the core crates. If a change needs `#[cfg(windows)]` outside discovery, paths, bundling and updates, the platform boundary is in the wrong place.
