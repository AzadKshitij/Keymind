# Architecture

Keymind is a typing-suggestion engine that runs on your own computer, as one program (`keymind.exe`). The `kb-*` crates below are what it is built from.

The engine is a native Rust port of the keyboard logic of **makes-sense/keyboard-36kb** (see [NOTICE](../NOTICE)): a character-level Llama LM with int8 weights and a KV cache,
plus the decision rules (when to complete and how far, when to autocorrect, next letters, beam alternatives) and the
personal lexicon. No ML framework; the forward pass is about 200 lines in `kb-core/src/model.rs`.

| crate | what |
|---|---|
| `keymind` | **the program**: one executable that is the tray, the window, or a message to the running tray, depending on how it is started |
| `kb-core` | the engine (library; only dependency: `unicode-normalization`) |
| `kb-service` | the engine as a service inside the tray process (loopback server, `Link` client), the settings file, start at login |
| `kb-window` | the window (egui): try it, settings, about |
| `kb-sys` | suggestions in every text box of Windows, as a library the tray starts and stops (key hook, a box at the caret, Tab to insert, autocorrect) |
| `kb-ui` | the look: colours, fonts and every widget (black and white, after the Clippy app) |
| `kb-gallery` | test-only: a storybook that shows every component of `kb-ui`; not part of the program |
| `kb-cli` | `kb` command: try the engine, compare it with the Python engine, time it (a developer tool) |
| `kb-ffi` | C interface (`crates/kb-ffi/include/kb.h`) for later OS integration layers; builds `kbffi.dll` / a static lib |

## Build and test

```powershell
cargo build --release -p keymind    # the one program: target\release\keymind.exe
cargo test --release --workspace    # engine (incl. logits against the golden files), C interface, the service, the window, the system-wide brain, the tray's decisions
```

## Model files

One self-contained `.kbm` per model (int8 weights + per-tensor scales + the tuned rules + the 30,000-word list).
Lossless: the authors' "8-bit" weights are already on an int8 grid. `models/k0.kbm` is 290 KB, `models/k4.kbm` 3.8 MB and `models/k5.kbm` 7.1 MB. K0 and K4 are derived from the Apache-2.0 weights of makes-sense/keyboard-36kb.

```powershell
python tools/convert/export_kbm.py --download --check    # rebuild from the upstream weights and compare with models/
```
See [tools/convert/README.md](../tools/convert/README.md) and [models/MODELS.md](../models/MODELS.md).

## Developer CLI (`kb`)

```powershell
target\release\kb.exe suggest models\k4.kbm "see you tomo"
target\release\kb.exe parity  models\k4.kbm tests\golden_k4.json
```
`bench`, `extras` and `timing` also exist; they need benchmark data and numpy reference outputs that are not part of this repository (see [BENCHMARKS.md](BENCHMARKS.md)).

## Known differences from the numpy reference engine used to check this port

- A typed word of 60+ characters is left alone (the reference would index with a negative window).
- Unicode: combining marks are removed with the `General_Category=Mark` test (the reference removes only `Mn`), and
  `\s` is `char::is_whitespace`. Neither matters for the benchmark texts.
- Float summation order differs from numpy's BLAS, so a decision sitting exactly on a threshold could flip. None did
  in 22,290 benchmark decisions (K0 and K4).

## The program (`keymind.exe`)

One executable. How it is started decides what it does:

| start | what happens |
|---|---|
| double-click, or `keymind` | the **tray**: the icon appears, the engine starts inside this process, no window. If the tray is already running, the running one is asked to open the window instead. |
| `keymind --background` | the same, quietly (what **Start at login** registers; never opens a window by itself) |
| click the tray icon | the **window** opens: another process of the same exe (`keymind --window`), only while open |
| right-click the tray icon | the menu: status, Open Keyboard, Large model 6.8 MB / Medium model 3.5 MB / Small model 36 KB, Hinglish words, Suggest in all apps, Start at login, Quit |
| `keymind --quit` | asks the running tray to close everything |

* **Quit closes everything.** It ends the window's process, the system-wide hooks and their threads, the engine and its
  listener, and removes the icon, then the process ends. Nothing is left running (checked by the end-to-end test).
* **Settings** live in one file, `settings.json` in the data folder (`%LOCALAPPDATA%\Keymind`,
  `~/Library/Application Support/Keymind`, `$XDG_DATA_HOME/keymind`; `KB_DATA_DIR` overrides). The window
  writes it, and the tray, which looks at it every half second while the window is open, applies each change: model,
  Hinglish words, autocorrect, "Suggest in all apps" (starts or stops the hooks), another learned-words file (the engine is
  restarted on it). The tray menu writes the same file, and an open window follows it.
* **Renamed:** the app used to be called Keyboard. On first start Keymind copies the learned words, the settings and the
  exclusion list from the old folder (`KeyboardSuggest`) into its own; the old folder is left alone.
* **Defaults:** large model, Hinglish words on, autocorrect on, **Suggest in all apps on**, start at login off (the
  window and the menu offer it; it is never switched on without being asked).
* **The window** (`kb-window`): *Try it* (a real typing box with ghost text, a ranked list, Tab / Up / Down / Esc, autocorrect
  with Backspace to undo), *Settings* (model, Hinglish words, learned words: open the file, choose another file, forget all;
  autocorrect, show every alternative, suggest in all apps, ghost text, show 3 suggestions, the program exclusion list, start at login) and *About*. It
  holds no engine; it talks to the tray's over the loopback connection, so it can use more memory than the tray
  (about 95 MB while open) at no cost when closed. The tray alone is small (see Measured).
* **How the window and the system-wide module find the engine:** the engine listens on 127.0.0.1 only and writes a note
  (`daemon.json`: port, a random secret, pid) into the data folder; a client must send the secret first. Protocol: one JSON
  object per line (`kb-service/src/proto.rs`); a burst of keystrokes is answered with only the newest suggestion.
* **One of each:** the tray and the window each hold a file lock in the data folder (it goes away with the process, however
  it ends), so a second start is harmless.
* **Start at login** is each system's own mechanism, current user only, no administrator rights: a value under
  `HKCU\...\Run` on Windows (`"...\keymind.exe" --background`), a LaunchAgent on macOS, an XDG autostart entry on Linux.
* **The icon** (the same picture in the tray, the window, the taskbar and the file) is drawn by `kb-ui` and also written into
  the exe as a resource by `keymind/build.rs` (no resource compiler needed). It is a black rounded tile with a white Tab arrow running into a red-pink bar (the text cursor, `#FF5C8A`); it is grey
  while the engine is not ready. Sources: `assets/icon.svg`; `kb-gallery -- --icons <dir>` writes the PNGs and the `.ico`.
* **Linux:** the tray is not built there (it needs a system library or D-Bus tray protocol that was not tried): `keymind`
  opens the window directly. macOS paths were written against the libraries' documentation and not run.

### Suggestions in every text box (Windows, "Suggest in all apps")

On by default; switch it in the window or the tray menu. It is a library (`kb-sys`) that the tray process starts and stops:
no separate program, and switching it off removes the hooks and ends its threads.

**What it does.** While you type in any program, a small box above the caret shows how the word could end; **Tab**
inserts it, **Esc** hides it, and typing on shortens it. When you press space after a misspelt word it is corrected in
place, and **Backspace** right after puts back exactly what you typed.
With **Show 3 suggestions** on (Settings; off by default) the box lists up to three completions, the engine's first
choice on top; **Up** and **Down** choose (the hook keeps them from the program only while the list is showing, so
the arrows move the caret as usual otherwise) and Tab takes the chosen one.
**Ghost text** (Settings; on by default) also draws the chosen suggestion in grey right after the caret, as tall as the caret,
in a second click-through window. It is only drawn where the program tells the caret position exactly (an ordinary edit
box, or UI Automation); where the position is only a guess the box above the caret is all there is. It needs no administrator rights.
**Predict next words** (Settings; on by default) lets the suggestion run on past the word being typed ("tomo" shows
"rrow and") when the engine is at least 40% sure of the whole run (measured: about half of such runs are exactly right;
below that it stays with the one word). **Tab takes one word at a time**, the rest stays in grey for the next Tab. Typing
along shortens it across the spaces as usual.

**How.** A global low-level keyboard hook (plus a mouse hook and focus events) sees each key; a second thread turns
keys into the text before the caret; the engine answers as for any client; the answer is drawn in a topmost window that
never takes the focus and ignores clicks, placed from the caret position that UI Automation (or the window's own caret)
reports and moved as the caret moves; accepting and correcting are done by sending keystrokes (`SendInput`, Unicode events,
so every layout works). The hook callbacks only queue the key and read two flags, because Windows drops slow hooks.
The typing path asks only for the immediate completion; the beam alternatives and next letters are computed after a
short pause and cancelled by the next key, so fast typing is never held up by them. A correction is applied only when
nothing has been typed, clicked or switched since the space, and in browsers it is sent as one selection-over-typing batch
rather than a key at a time, leaving no gap for the next word to land in the middle of it.

**Where it does not help, on purpose.**
* Password boxes (the Win32 password style, and UI Automation's `IsPassword` for browsers and modern apps), and
  anything that is not a text box. Until the check on a newly focused box has answered, nothing is followed.
* Programs on the exclusion list: this program's own windows, password managers (KeePass, KeePassXC, 1Password,
  Bitwarden, LastPass) and Remote Desktop. Add more, one program name per line, to `excluded_programs.txt` in the data
  folder (Settings has a button that opens it).
* Words are added to the personal word list only when the box is *known* not to be a password box.
* Nothing typed is written to disk apart from those words, and no keystroke leaves the machine.
* Keyboard layouts for Chinese, Japanese and Korean (input method editors) are not followed.

**Limits to know about.**
* A program cannot be asked what its text box holds, so the module keeps its own record of what you typed since it last
  lost track. A click, an arrow key, Home/End, Delete, Enter, a shortcut or another window makes it forget and start
  again, so suggestions are as good as the text typed since then (a new word after a click has no earlier context).
* Where the caret position is not reported (many browsers and modern apps), the box goes under the one-line text box,
  or near where you last clicked.
* Some programs ignore injected keystrokes (a few games, elevated programs when this program is not elevated). There
  Tab and corrections do nothing, and Tab then reaches the program as an ordinary Tab.
* Windows only. macOS (an event tap and the Accessibility permission) and Linux (X11 and the Wayland portals differ)
  need their own capture layer; the brain, the engine and the protocol are shared, so those are the only parts to add.

### Measured (Windows, the author's machine)

| | |
|---|---|
| `keymind.exe` | 11.4 MB (both models, the window, the icon inside) |
| tray alone (engine inside, "Suggest in all apps" on) | 8 MB private, about 40 MB working set (mostly the mapped model file), 21 threads, about 16 ms of CPU in 10 s idle |
| window while open | about 95 MB private; it is a separate process and its memory is returned when it closes |

### Installer and updates

The Windows installer (`tools/installer/keymind.nsi`, built by `tools/installer/build-installer.ps1` with NSIS) is a
per-user install into `%LOCALAPPDATA%\Programs\Keymind` with a Start menu shortcut and an Add/Remove Programs entry.
Running it over an older copy (installed or portable) first asks the running `keymind.exe` to quit, force-stops any
leftover process, replaces the executable, keeps all data in `%LOCALAPPDATA%\Keymind`, and updates an existing
Start-at-login entry to point at the installed copy. `tools/release/build-release.ps1` builds the installer, portable
zip, `keymind-update.json` and SHA-256 files; `.github/workflows/release.yml` does the same for a `v*` tag, tests the
installer silently, and publishes every asset to the GitHub release. The app's `update` module (used by the tray's
**Check for updates...** item and `--check-update` / `--update`) fetches `keymind-update.json` with Windows' `curl.exe`,
compares versions, downloads the installer, verifies its SHA-256, and hands it to a detached PowerShell helper that
runs the silent installer and starts the installed copy again. See [RELEASING.md](RELEASING.md).

### Tests

* Ordinary tests: the engine, the service (a real loopback server, refusal of a wrong secret, bursts, a link finding the
  engine again after it restarts, a dropped link closing its connection), the settings file, the window (headless egui),
  the typed-text brain, overlay placement, exclusion and password decisions, the tray's state and what a changed settings
  file asks for, and the way the program picks its mode.
* `keymind --selftest` creates the real tray icon, starts the engine, and carries out every menu choice without a mouse,
  including a change of `settings.json` by another process, a change of the learned-words file, start at login (put back as
  it was), "Suggest in all apps" off and on, and opening the real window as a second process. Run it by hand, ideally with a
  throwaway `KB_DATA_DIR`; exit code 0 means every step passed.
* `keymind/tests/one_exe.rs` runs the real exe: the engine lives inside the tray process, starting it again opens the
  window (a second process) instead of a second tray, and `--quit` leaves no tray, window or listener behind.
* `crates/kb-sys/tests/e2e.rs` is `#[ignore]`d because it types into the live desktop for about 15 s (do not use the keyboard
  meanwhile; every key is checked against the foreground window first):

```powershell
cargo test --release -p kb-sys --test e2e -- --ignored --test-threads=1 --nocapture
```

It opens a real Win32 Edit control and a password Edit control, types with real key events, and checks: the suggestion box
shows `tomo|rrow`, Tab turns "see you tomo" into "see you tomorrow" (no Tab character), "tomorow " becomes "tomorrow " and
one Backspace restores it, and in the password box no box appears and nothing is changed. **Not tried:** Notepad, browsers,
Office, Electron apps, UI Automation answers from a real browser, multiple monitors with different scaling, the look on a
high-DPI screen, and macOS and Linux.

### The look, and the gallery

`cargo run --release -p kb-gallery` opens a storybook of every component (windows, switches, typing box, suggestion list,
model cards, learned-words row, the tray menu, the icon...), with live controls for dark/light, corner radius and spacing,
and a button that saves a picture of a story (`-- --shots <folder>` saves them all). It is not part of the program.

## Not done yet

The cased and Hinglish model (needs training); system-wide suggestions on macOS and Linux (see "Suggestions in every text box" above); a
real Windows input method (Text Services Framework), which would give exact caret and text in every app but needs
registration and is much more work than the key hook; the engine as an OS service (it runs inside the tray, a normal per-user program).
