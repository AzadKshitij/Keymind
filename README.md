<p align="center">
  <img src="assets/icon-128.png" width="96" height="96" alt="Keymind icon">
</p>

<h1 align="center">Keymind</h1>

<p align="center"><b>A mind that lives in the keys.</b><br>
Private typing suggestions in every app, from a tiny model that runs only on your computer.</p>

<p align="center">
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
  <a href="https://github.com/AzadKshitij/Keymind/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/AzadKshitij/Keymind/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Rust" src="https://img.shields.io/badge/rust-edition%202024-orange">
  <img alt="Platform: Windows" src="https://img.shields.io/badge/system--wide-Windows-0078D4">
  <img alt="Network: update check only" src="https://img.shields.io/badge/network-update%20check%20only-blue">
</p>

<p align="center">
  <img src="assets/screenshots/window-dark.png" alt="Keymind window: a typing box with ghost text and a ranked suggestion list" width="720">
</p>

> The pictures in this README come from the component gallery (`kb-gallery`), which draws the real interface with example data.

Keymind finishes your words, predicts the next ones and fixes typos while you type, in **any** text box, using a
character-level language model of only 36 KB, 3.5 MB or 6.8 MB. It is a native Rust program with no machine-learning
framework, no cloud and no account. What you type never leaves the machine.

## Features

- **Complete as you type.** A box above the caret shows how the word could end; **Tab** inserts it, **Esc** hides it.
- **Ghost text.** The suggestion also appears in grey right after the caret.
- **Next words.** When the model is at least 40% sure of a whole run ("tomo" → "rrow and"), it shows more than one word;
  Tab takes one word at a time.
- **Autocorrect.** Press space after a misspelt word and it is fixed in place; **Backspace** puts back exactly what you typed.
- **Three suggestions** (optional): Up / Down choose, Tab takes the chosen one.
- **Hinglish words** (Hindi in English letters) are never "corrected" and can be completed; the app also learns words you
  type more than once, kept in a local file you can open or forget.
- **Three models.** *Large* (6.8 MB, best suggestions), *Medium* (3.5 MB) and *Small* (36 KB, the lightest).
- **Tiny and quiet.** The tray alone uses about 8 MB of private memory and no CPU while idle (measured on one Windows machine, see [docs/BENCHMARKS.md](docs/BENCHMARKS.md)).
- **One program.** `keymind.exe` is the tray, the window and the system-wide module.

<p align="center">
  <img src="assets/screenshots/suggestions-in-other-apps-dark.png" alt="The suggestion box above the caret in another program" width="48%">
  <img src="assets/screenshots/tray-menu-dark.png" alt="The tray menu" width="24%">
</p>

## Install and update

Download `Keymind-Setup-<version>.exe` from [GitHub Releases](https://github.com/AzadKshitij/Keymind/releases/latest)
and run it. It installs for your user only (no administrator rights) into
`%LOCALAPPDATA%\Programs\Keymind`, adds a Start menu shortcut and an Add/Remove Programs entry. Running a newer
installer over an older Keymind — including the earlier portable zip builds — stops the old copy, replaces it in
place, keeps your settings and learned words in `%LOCALAPPDATA%\Keymind`, and moves an existing *Start at login*
entry to the new path. Binaries are unsigned, so Windows SmartScreen may warn the first time.

You can also update from inside the app: tray menu → **Check for updates...**, or `keymind --check-update` /
`keymind --update`. The updater downloads `keymind-update.json` and the installer from GitHub Releases over HTTPS,
checks the SHA-256, runs the silent installer and starts the new version.

Build the installer yourself with NSIS (`makensis` on PATH):

```powershell
.\tools\installer\build-installer.ps1      # -> dist\Keymind-Setup-<version>.exe
.\tools\release\build-release.ps1           # tests + exe + zip + installer + update manifest
```

## Build and run

You need a recent stable [Rust](https://rustup.rs) (developed on 1.100).

```powershell
git clone https://github.com/AzadKshitij/Keymind
cd Keymind
cargo build --release -p keymind     # -> target\release\keymind.exe
.\target\release\keymind.exe          # starts the tray; click the icon to open the window
```

The models are already in [`models/`](models) and built into the program, so nothing else is downloaded.

| Command | What it does |
|---|---|
| `keymind` | start the tray (the engine runs inside it); if a tray is running, open the window instead |
| `keymind --background` | the same, quietly (what *Start at login* registers) |
| `keymind --window` | the window only (started by the tray) |
| `keymind --quit` | close everything |
| `keymind --selftest` | exercise every tray menu choice without a mouse; exit code 0 means all passed |
| `keymind --check-update` | ask the release feed if a newer version exists (exit code 10 if there is one) |
| `keymind --update` | download, verify and install the newest release, then start it again |

## Privacy

- No telemetry and no cloud suggestions. The engine listens on `127.0.0.1` only, and clients must send a random secret.
- The only network request is an update check you ask for (tray menu **Check for updates...** or
  `--check-update` / `--update`): it downloads the release manifest and installer from GitHub over HTTPS and verifies
  the installer's SHA-256. Nothing you type is ever sent.
- Password boxes (Win32 password style and UI Automation `IsPassword`), password managers and Remote Desktop are never followed;
  you can add more programs to an exclusion list.
- The only thing written to disk is your list of learned words, and only from boxes known not to be password boxes;
  updaters also keep a verified installer under `%LOCALAPPDATA%\Keymind\updates`.

Details and limits: [docs/PRIVACY.md](docs/PRIVACY.md).

## Platform status

| | Windows | macOS | Linux |
|---|---|---|---|
| Engine, window, tests | yes | source only, untried | source only, untried |
| Tray | yes | written, untried | not built (opens the window) |
| Suggestions in every app | **yes** (key hook and overlay) | not started | not started |

Not tried yet on Windows: Notepad, browsers and Office end to end, high-DPI looks. Input method editors (Chinese, Japanese, Korean)
are not followed. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design and what is missing.

## Built on someone else's model

The language models Keymind runs were **not trained here**. They are the published weights of
**[`makes-sense/keyboard-36kb`](https://huggingface.co/makes-sense/keyboard-36kb)** by **makes-sense**, made for the
White Circle Halo Competition and released under the **Apache License 2.0**. Keymind repacked them (losslessly) into its own
`.kbm` file format and wrote the engine, the app and the system-wide layer around them. Please credit the original authors
if you use the models:

- model: <https://huggingface.co/makes-sense/keyboard-36kb> (a 36 KB model that runs inside a keyboard's firmware; a 3.55M-parameter sibling is in the same repository)
- their code: <https://github.com/narasim-teja/halo/tree/work> (`makes_sense/` folder)
- how the files were converted, with checksums: [models/MODELS.md](models/MODELS.md) and [tools/convert](tools/convert)

The upstream model is English only, cannot suggest digits, and is silent at the start of a sentence; those limits apply here too.

## Repository layout

| Path | What |
|---|---|
| [`crates/keymind`](crates/keymind) | the program |
| [`crates/kb-core`](crates/kb-core) | the engine: int8 model with a KV cache, the decision rules, the lexicon (one dependency) |
| [`crates/kb-service`](crates/kb-service) | the engine as a service inside the tray, settings, start at login |
| [`crates/kb-sys`](crates/kb-sys) | system-wide suggestions on Windows |
| [`crates/kb-window`](crates/kb-window), [`crates/kb-ui`](crates/kb-ui) | the window and the look |
| [`crates/kb-cli`](crates/kb-cli), [`crates/kb-ffi`](crates/kb-ffi), [`crates/kb-gallery`](crates/kb-gallery) | developer CLI, C interface, component storybook |
| [`models/`](models) | `k0.kbm`, `k4.kbm`, `k5.kbm`, the Hinglish seed list, provenance |
| [`tools/convert`](tools/convert) | Python script that converts the upstream weights to `.kbm` |
| [`tools/installer`](tools/installer), [`tools/update`](tools/update), [`tools/release`](tools/release) | NSIS installer/upgrader, update manifest, local release build |
| [`docs/RELEASING.md`](docs/RELEASING.md) | Release and auto-update pipeline |

## Contributing

Issues and pull requests are welcome, especially for macOS and Linux. Read [CONTRIBUTING.md](CONTRIBUTING.md) and the
[Code of Conduct](CODE_OF_CONDUCT.md). Security reports: [SECURITY.md](SECURITY.md).

## License

Keymind is licensed under the [Apache License 2.0](LICENSE), Copyright 2026 Azad Kshitij. The models are derived from
the Apache-2.0 work of makes-sense; see [NOTICE](NOTICE) and [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
