# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [0.2.0] - 2027-01-01

### Added
- Third model size: **Large** is now the 6.8 MB K5 model, **Medium** is the 3.5 MB K4 model and **Small** is the
  36 KB K0 model. Existing `large_model` settings migrate to the new `model` setting.
- Deterministic text rules layer (typos, brands, grammar, sentence capitals, joined words) for trailing-word
  corrections, with a clean-corpus false-positive test.
- Expanded 30,000-word dictionary, longer context (up to 192 characters used), and cached prefix history for
  faster switches between input boxes.
- Real-app release test plan (`test.md`).

### Changed
- Models renamed from `s0`/`s4` to `k0`/`k4`; golden files renamed to match. Added `k5` and the evaluation-only
  `k4-control`.
- Fix handling now reports whether the context is the complete text before the caret, and phrase fixes only learn
  the last word.

## [0.1.0] - 2026-12-21

- Native Rust engine (int8 weights, KV cache, AVX2 dispatch), checked against the reference on all 11,145 benchmark
  items for both models.
- One program (`keymind`): tray, window, and system-wide suggestions on Windows (ghost text, next words,
  three suggestions, autocorrect with Backspace to undo).
