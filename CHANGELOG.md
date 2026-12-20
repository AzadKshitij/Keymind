# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added
- First public layout of the repository: the Rust workspace, the two models, the model converter
  (`tools/convert`), documentation and CI.

## [0.1.0] - not released yet

- Native Rust engine (int8 weights, KV cache, AVX2 dispatch), checked against the reference on all 11,145 benchmark
  items for both models.
- One program (`keymind`): tray, window, and system-wide suggestions on Windows (ghost text, next words,
  three suggestions, autocorrect with Backspace to undo).
