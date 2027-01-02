# Contributing to Keymind

Thanks for helping. Keymind is a small, local-only typing assistant, so the bar for a change is: does it keep the
program small, fast when idle, and private?

## Ground rules

* **Privacy first.** No telemetry or cloud typing services; the only network call is an update the user asks for,
  and no typed text is written to disk beyond the learned-words list. A change that touches `kb-sys` (the key hook)
  gets extra care: password boxes and password managers must stay excluded.
* **Be kind.** See the [Code of Conduct](CODE_OF_CONDUCT.md).
* **Security problems** go through [SECURITY.md](SECURITY.md), not a public issue.
* By contributing you agree that your work is released under the [Apache License 2.0](LICENSE) (section 5 of the
  licence applies to contributions).

## Getting set up

You need a recent stable Rust: developed on 1.100, and the UI dependencies (egui 0.38) need 1.95 or newer. Windows is the main platform.

```powershell
git clone https://github.com/AzadKshitij/Keymind
cd Keymind
cargo build --release -p keymind        # target\release\keymind.exe
cargo test --release --workspace        # engine, service, window, system-wide brain, tray decisions
cargo clippy --workspace --all-targets  # a few older style warnings exist; please add no new ones
```

On Linux the window needs the Wayland client library at build time (`sudo apt install pkg-config libwayland-dev` on Debian/Ubuntu) and an X11 or Wayland session with OpenGL to show it. System-wide suggestions are Windows-only for now; everything else builds and runs with the same Cargo commands.

The models are already in `models/`. To rebuild them from the upstream weights see
[`tools/convert/README.md`](tools/convert/README.md).

## Layout

| Path | What |
|---|---|
| `crates/kb-core` | the engine (only dependency: `unicode-normalization`) |
| `crates/kb-service` | the engine inside the tray, loopback server, settings, start at login |
| `crates/kb-sys` | system-wide suggestions on Windows (key hook, box at the caret) |
| `crates/kb-window`, `crates/kb-ui` | the window and the look |
| `crates/keymind` | the one program |
| `crates/kb-cli`, `crates/kb-ffi`, `crates/kb-gallery` | developer CLI, C interface, component storybook |

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how they fit together.

## Tests

* `cargo test --release --workspace` must pass. Engine changes must keep the logits test against the golden files
  green; if a change is meant to alter predictions, say so in the pull request.
* `crates/kb-sys/tests/e2e.rs` is `#[ignore]`d because it **types into the live desktop** for about 15 seconds.
  Run it on purpose only, with nothing else open:
  `cargo test --release -p kb-sys --test e2e -- --ignored --test-threads=1 --nocapture`
* Please add a test for a bug you fix. UI changes can be checked in the component gallery
  (`cargo run --release -p kb-gallery`).

## Pull requests

1. Open an issue first for anything bigger than a small fix, so we agree on the direction.
2. Keep a pull request to one change. Describe what it does and how you checked it.
3. Say which platforms you tested. macOS and Linux are untested today, so help there is very welcome.
4. Update the docs and `CHANGELOG.md` if behaviour changes.

## Reporting bugs

Use the issue form. The most useful details: Windows version, the app the box did not work in, whether
"Suggest in all apps" was on, and what you typed. Never paste anything you typed into a password box.

## Credit for the models

The models are the work of **makes-sense** (see [NOTICE](NOTICE)). Questions about how they were trained belong
with the upstream repository, not here.
