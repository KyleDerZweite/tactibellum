# Linux AppImage releases

The [release workflow](../../.github/workflows/release-appimage.yml) builds a signed x86_64 AppImage on Ubuntu 22.04. A release contains the AppImage, its `.sig` file and `latest.json`. The feed comes from the latest GitHub release. The manifest links to the AppImage for its specific tag.

## Run and update

Download the AppImage from [GitHub Releases](https://github.com/KyleDerZweite/tactibellum/releases), save it in a writable folder and make it executable. Run it from that folder, substituting the downloaded version.

```sh
chmod +x Tactibellum_0.1.0_amd64.AppImage
./Tactibellum_0.1.0_amd64.AppImage
```

A signed release AppImage checks for updates once after its window opens. It checks the signature and the signed version against the manifest, then replaces its file in the same folder. The running version stays open. When the icon appears beside Settings, reopen Tactibellum to run the new version. Settings shows the current version and update status. Use **Check for updates** to retry. The folder must be writable and its filesystem must support user extended attributes, which prevent an older running instance from replacing the newer AppImage. If an update cannot write to the folder, move the AppImage to a folder in your home directory and reopen it.

The updater requests the HTTPS manifest and AppImage. Replay data, Steam paths and settings remain on the device. Plain browser builds and the ordinary desktop development build run without update configuration.

## Configure GitHub Actions

Create a protected `appimage-release` environment in the public GitHub repository. Allow only release tags in the environment's deployment rules and restrict who can create or change those tags with a repository ruleset. Add a required release reviewer where supported.

Generate a production key pair with `cargo tauri signer generate --write-keys /path/outside/repo/signing-key` and store the private key and password securely. Set these values on the environment:

| Name | Type | Value |
| --- | --- | --- |
| `TAURI_SIGNING_PUBLIC_KEY` | Variable | Contents of the Tauri public key file |
| `TAURI_SIGNING_PRIVATE_KEY` | Secret | Contents of the Tauri private key file |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Secret | Private key password, if set |

Keep the original production key. Installed AppImages trust that key for future updates.

To release, update the version in the workspace `Cargo.toml` and refresh `Cargo.lock`. Merge the release commit to `main`, tag that commit with the matching stable `vX.Y.Z`, and push the tag. The workflow verifies the tag, version and signature before creating the draft. It downloads the draft assets and compares them with the verified files before publishing. A rerun refreshes assets on the matching draft. Published releases, drafts with unexpected assets and tags older than the latest stable release stop the workflow.

After the AppImage is published, the `web-image` job pushes the self-hosted web client to `ghcr.io/<owner>/<repository>` with the version and `latest` tags. Set the repository variable `GUIDE_BASE_URL` to the public origin to include the [tech guide](00_development.md#tech-guide). Without it the image contains the app only. GitHub creates the package as private on the first push. Change its visibility once in the package settings.

## Test two signed versions locally

Use the Rust toolchain pinned in the repository, Trunk 0.22.2, Tauri CLI 2.13.0 and the Linux development libraries. Set `STAGING_URL` to the base URL of a directory served over HTTPS that the test machine trusts. Build with a disposable signing key and a configuration in a temporary directory.

```sh
cargo install tauri-cli --version 2.13.0 --locked
staging_dir="$(mktemp -d)"
mkdir "$staging_dir/feed" "$staging_dir/install"
cargo tauri signer generate --ci --write-keys "$staging_dir/signer.key"
export TAURI_SIGNING_PUBLIC_KEY="$(cat "$staging_dir/signer.key.pub")"
export TAURI_SIGNING_PRIVATE_KEY="$staging_dir/signer.key"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=''

for version in 0.1.0 0.1.1; do
  python3 .github/scripts/appimage_release.py config "$version" \
    "$STAGING_URL/latest.json" "$staging_dir/tauri-$version.json"
  (cd apps/desktop && cargo tauri build --ci --config "$staging_dir/tauri-$version.json" \
    --bundles appimage -- --locked)
  cp "target/release/bundle/appimage/Tactibellum_${version}_amd64.AppImage"* "$staging_dir/feed/"
done
unset TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD TAURI_SIGNING_PUBLIC_KEY

new_image=Tactibellum_0.1.1_amd64.AppImage
python3 .github/scripts/appimage_release.py manifest 0.1.1 "$staging_dir/feed/$new_image" \
  "$STAGING_URL/$new_image" "$staging_dir/feed/latest.json"
```

Serve the files in `$staging_dir/feed` at `STAGING_URL`. Copy `Tactibellum_0.1.0_amd64.AppImage` to `$staging_dir/install/Tactibellum.AppImage`, make that copy executable and open it.

Smoke checklist:

1. Check Settings for version `0.1.0` and the ready status.
2. Confirm that the installed file now matches the `0.1.1` asset and remains executable.
3. Trigger the in-app restart from the ready state and confirm the old window closes cleanly, a single new window opens without reusing the old AppImage mount, and Settings shows version `0.1.1`.
4. While `0.1.1` is running, launch `$staging_dir/install/Tactibellum.AppImage` a second time and confirm the second process exits cleanly without opening a duplicate window.
5. Close the app, reopen `$staging_dir/install/Tactibellum.AppImage`, and confirm it starts normally and reports `0.1.1`.

For failure checks, start again with a fresh copy of the `0.1.0` AppImage. Change the advertised version without re-signing, tamper with the download, or make the install directory read-only. Check that the original file stays executable and byte-for-byte identical, with the failure shown in Settings.
