# Windows support plan

Tactibellum ships a Linux x86_64 AppImage. macOS is out of scope. This page lists what a Windows build needs, what already works, and the order to implement it. The tracking issue is [#17](https://github.com/KyleDerZweite/tactibellum/issues/17).

## What already works

- `tb-domain`, `tb-grbr`, `tb-board`, `tb-analysis`, `tb-actions`, `tb-search` and `tb-combat` are plain Rust and build on any desktop target.
- The single-instance lock in `apps/desktop/src/restart.rs` uses `File::try_lock`, which maps to `LockFileEx` on Windows.
- Replay parsing, SQLite storage and the Leptos client are platform-neutral. Only discovery, data paths, bundling, updates and CI are Linux-specific today.

## Step 1: game paths

`crates/ingest/src/discovery.rs` scans `$HOME`, Proton prefixes and Flatpak. Split it into `discovery/linux.rs` and `discovery/windows.rs` behind the existing `discover_from_env` API.

Windows locations:

- Logs: `%USERPROFILE%\AppData\LocalLow\GameRiver\Mechabellum\Player.log`
- Replays: `<steam library>\steamapps\common\Mechabellum\ProjectDatas\Replay`
- Steam roots: `HKCU\Software\Valve\Steam\SteamPath`, `HKLM\SOFTWARE\WOW6432Node\Valve\Steam\InstallPath` and `C:\Program Files (x86)\Steam`
- Extra libraries: reuse the existing `libraryfolders.vdf` parser

Read the registry with `winreg` behind `#[cfg(windows)]`, or check the default paths and a `STEAM_PATH` override first. Keep the manual folder override in Settings as the fallback.

## Step 2: data and cache paths

`crates/ingest/src/store.rs` and `crates/ingest/src/cache.rs` fall back to XDG variables or `$HOME`. Add one small platform helper instead of scattering `cfg` blocks:

- Database: `%LOCALAPPDATA%\tactibellum\tactibellum.db`
- Replay cache: `%LOCALAPPDATA%\tactibellum\cache\replay-cache.json`
- Instance lock: `%LOCALAPPDATA%\tactibellum\instance.lock`

Keep the `HOME` and `XDG_*` overrides for development and tests.

## Step 3: bundle and installer

- Add `.ico` icons and keep the PNG for Linux.
- Add `apps/desktop/tauri.windows.conf.json` with `bundle.targets = ["nsis"]` and optionally `msi`.
- WebView2 ships with Windows 11 and normally arrives on Windows 10 through Edge. Keep the default bootstrapper and document the runtime requirement.
- The main window uses `decorations: false`, so verify the custom title bar, window controls, resizing and snapping on Windows.

## Step 4: updates

`apps/desktop/src/updates.rs` implements the AppImage feed only. Two options:

1. Ship Windows without automatic updates first. Point players to the release page and hide the update card on Windows.
2. Add the Tauri NSIS updater with a Windows entry in `latest.json` and code signing. This needs a certificate decision and a second signature path.

Start with option 1. Add option 2 once the Windows build is stable. Never run the AppImage code path on Windows.

## Step 5: CI

- Add a `windows-latest` job to `.github/workflows/ci.yml`: install Rust and Trunk, then run `trunk build --release`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
- Add `.github/workflows/release-windows.yml` on the same `v*.*.*` tags. It runs CI, builds with `tauri build --bundles nsis`, and uploads the installer next to the AppImage.
- Keep the Linux job required. While the port is unfinished, a Windows failure must not block a Linux patch release.

## Step 6: verification

- Discovery test with a temporary `%USERPROFILE%` tree and a fake `libraryfolders.vdf`.
- `Player.log` tailing on a real install, including log rotation.
- Replay import, **Rescan**, SQLite cache and the single-instance lock.
- Live match with 1v1, 2v2 and FFA boards.
- Mechcore simulation and Coach on a 40-squad board.
- Installer upgrade over an older version, plus an uninstall that keeps replay data.

## Effort and risks

| Slice | Estimate | Risk |
| --- | --- | --- |
| Discovery and paths | 1 to 2 days | Low, mostly path handling |
| Bundle and icons | 0.5 day | Medium, custom title bar on Windows |
| CI and release workflow | 1 day | Low |
| Updates and signing | 2 to 3 days | Medium, needs a certificate decision |
| QA on a Windows machine | 1 to 2 days | Medium, no local Windows runner yet |

Windows support does not change the core crates. If a change needs `#[cfg(windows)]` outside discovery, paths, bundling and updates, the platform boundary is in the wrong place.
