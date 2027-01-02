# Releasing and the update pipeline

## What a release contains

Every `v*` tag runs `.github/workflows/release.yml` and publishes four kinds of asset on the GitHub Release:

| Asset | What it is |
|---|---|
| `Keymind-Setup-<version>.exe` | NSIS installer and in-place updater (per user, no administrator rights) |
| `keymind-v<version>-windows-x64.zip` | portable build: `keymind.exe` + license/readme files |
| `keymind-update.json` | manifest the in-app updater reads from the latest release |
| `*.sha256` | SHA-256 sidecar for each asset |

`keymind-update.json` is served at the stable URL

```
https://github.com/AzadKshitij/Keymind/releases/latest/download/keymind-update.json
```

and contains the version, installer URL, installer SHA-256 and size, and a link to the release notes.

## Cutting a release

1. Bump the workspace version in `Cargo.toml` (for example `0.3.0` → `0.3.1`), update `CHANGELOG.md` and `CITATION.cff`.
2. Commit the release changes.
3. Tag and push:

   ```powershell
   git tag v0.3.1
   git push origin v0.3.1
   ```

4. The `Release` workflow checks that the tag matches `Cargo.toml`, runs the tests, builds the app, builds the
   installer with NSIS, creates the zip, manifest and checksums, smoke-tests a silent install/uninstall on the
   runner, and publishes everything with `gh release create`.
5. Existing installations can update from the tray menu (**Check for updates...**), from a terminal
   (`keymind --update`), or by running the new `Keymind-Setup-<version>.exe` downloaded from the release page.
   Updating never touches `%LOCALAPPDATA%\Keymind` (settings and learned words).

The installer and executable are not code-signed; Windows SmartScreen may warn on first run. Code signing can be
added later by signing `keymind.exe` and the installer in the workflow before `gh release create`; the update
manifest's SHA-256 check does not depend on code signing.

## Building the artifacts locally

Requirements: Rust, NSIS 3 (`makensis` on `PATH`, for example `choco install nsis`), Windows PowerShell 5.1+.

```powershell
# just the installer (rebuilds the release exe first)
.\tools\installer\build-installer.ps1

# installer using the already-built executable
.\tools\installer\build-installer.ps1 -SkipBuild

# everything a release needs, into dist\ (runs the tests too)
.\tools\release\build-release.ps1
.\tools\release\build-release.ps1 -SkipTests
```

Individual pieces:

```powershell
# update manifest for an existing installer (URL will point at the v<version> tag)
.\tools\update\make-manifest.ps1 -Version 0.3.0 -Installer dist\Keymind-Setup-0.3.0.exe
```

## How the app updates itself

The `update` module in `crates/keymind/src/update.rs` backs:

- tray menu **Check for updates...** — checks, asks for confirmation, downloads, verifies, runs the silent
  installer and lets the installer close/restart Keymind;
- `keymind --check-update` — prints whether an update exists; exit code `10` means one is available (0 = up to date,
  1 = error), useful in scripts;
- `keymind --update` — downloads, verifies and launches the silent installer, then starts the new installed copy.

The update check fetches only the manifest and installer over HTTPS from GitHub Releases. `KB_UPDATE_URL` overrides
the manifest URL for testing. The installer verifies the SHA-256 and size from the manifest before executing it,
rejects non-HTTPS manifest/installer URLs (except `file://` for offline tests), and refuses path-like installer
names. After a successful silent install, a detached PowerShell helper waits for the installer to finish and starts
`%LOCALAPPDATA%\Programs\Keymind\keymind.exe --background`.

## Privacy note

No update check happens automatically or in the background. Network access only occurs when the user chooses
**Check for updates...** or runs `--check-update` / `--update`. See [PRIVACY.md](PRIVACY.md).
