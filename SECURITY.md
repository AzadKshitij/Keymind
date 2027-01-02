# Security policy

Keymind installs a global keyboard hook (`kb-sys`) to show suggestions in other programs, so security and privacy
reports are taken seriously.

## Reporting a vulnerability

Please **do not open a public issue**. Use GitHub's private reporting: **Security → Report a vulnerability** on this
repository. Include what you found, how to reproduce it and the Windows version. You should get a first answer
within a week.

## What counts

Examples: a way for another program or user to read what you typed or the learned-words file through the
engine's loopback connection; typing into or capturing a password box; a hook that stays after Quit; code
execution through a model file or settings file.

## How it is built to be safe

* The engine listens on `127.0.0.1` only, and every client must send a random secret kept in a per-user file.
* No keystroke leaves the machine; there is no telemetry. The only network use is the update check the user
  explicitly requests, which fetches a manifest and installer from GitHub over HTTPS and verifies the installer's
  SHA-256 before running it in silent mode.
* Password boxes (Win32 password style and UI Automation `IsPassword`) and password managers are excluded, and
  words are learned only from boxes known not to be password boxes.
* Release artifacts and the update manifest are produced by `.github/workflows/release.yml`; the installer pulls
  no code at install time and keeps user data separate from program files.
* Hooks and the engine are removed when you choose Quit.

## Supported versions

Only the latest release.
