# Keymind — Real-App Release Test Plan (Computer-Use)

This is the **real application** test plan for the Windows release build. Use an interactive computer-use tool (for example Open Computer Use: `get_app_state` → act on refs → re-`get_app_state`) and capture screenshots as evidence.

## Scope: what is deliberately NOT in this file

Do **not** repeat checks that the Rust suite already completes deterministically. Run `cargo test --release --workspace` (plus `keymind --selftest`) separately for those. Removed from this manual plan because Rust tests cover them:

- tokenizer/word list/lexicon logic, golden logits, contractions map, fix posterior, suggestion ranking
- headless Try-it behaviour: Tab/Esc/Up/Down/filtering, Show every alternative, Predict next words, Autocorrect toggle/undo, learned-word counting/Forget all, model switch, Hinglish switch
- `settings.json` parsing/defaults/persistence, socket protocol/auth/bursts/`Switch`, single-instance tray/window/`--quit` process cleanup, headless window/UI logic, system-wide brain/overlay placement unit tests
- malformed/unknown settings fields

This file focuses on things a Rust test cannot easily prove: real window/tray **rendering and clicks**, native file/editor dialogs, real OS registry integration, the **system-wide keyboard hook and overlay in real third-party apps**, password/exclusion boundaries, cross-app/input-box cache behaviour, privacy on disk, and real perceived latency.

Run on a normal (non-elevated) Windows 11 desktop. Close unrelated apps.

---

## 0. Tester setup and safety

- [ ] Record: date/time, Windows version, screen scaling, user account (not elevated), `git rev-parse HEAD`, `git status --short`, path/size/SHA-256 of `target\release\keymind.exe`.
- [ ] Confirm the binary under test is the **release** build, not debug:
  ```powershell
  Get-Item .\target\release\keymind.exe | Select-Object FullName,Length,LastWriteTime
  Get-FileHash .\target\release\keymind.exe -Algorithm SHA256
  ```
- [ ] Create evidence folder outside repo, e.g. `%TEMP%\keymind-release-evidence\<date>\`; save screenshots as `CASE-ID_step-XX.png` and a `notes.md` with PASS/FAIL/BLOCKED and exact observed strings.
- [ ] Back up live data and start clean:
  ```powershell
  $data = "$env:LOCALAPPDATA\Keymind"
  if (Test-Path $data) { Copy-Item $data "$env:TEMP\Keymind-data-backup" -Recurse -Force }
  if (Test-Path $data) { Remove-Item $data -Recurse -Force }
  ```
- [ ] Ensure no Keymind process is running (`Get-Process keymind -ErrorAction SilentlyContinue`); if one exists, right-click tray → **Quit**.
- [ ] Prepare real test targets outside Keymind:
  - Windows **Notepad**.
  - A browser tab with local `%TEMP%\keymind-test.html`:
    ```html
    <!doctype html><meta charset="utf-8">
    <title>Keymind test page</title>
    <h3>Ordinary textarea</h3>
    <textarea id="t" rows="8" cols="80"></textarea>
    <h3>Password field (must never be followed)</h3>
    <input id="p" type="password" size="40">
    ```
    Open as `file:///C:/Users/<you>/AppData/Local/Temp/keymind-test.html`.
- [ ] Use computer-use for every UI action: `get_app_state` first, real clicks/typing/keys, then re-screenshot. Do not use direct sockets or unit tests as a substitute.

Legend: **PASS**, **FAIL**, **BLOCKED** (environment cannot test), **N/A** (documented platform limit).

---

## 1. Real app shell, tray and window rendering

- [ ] **A1 — Launch and tray visuals.** Launch `target\release\keymind.exe` from Explorer.
  - No console/debug window remains.
  - Tray icon appears (black tile, white Tab arrow, red-pink bar; grey briefly while starting, coloured when ready).
  - Hover tooltip shows `Keymind - Ready: Large model, 0 learned words` (or equivalent ready text).
- [ ] **A2 — Tray menu renders and reflects state.** Right-click icon; verify:
  - enabled status line at top (`Ready: Large model, 0 learned words`, not `Starting...`)
  - `Open Keymind`, `Open learned words`
  - `Large model 6.8 MB` checked / `Medium model 3.5 MB` and `Small model 36 KB` unchecked
  - `Hinglish words` checked by default
  - `Suggest in all apps` checked by default
  - `Start at login` unchecked by default
  - `Quit`
- [ ] **A3 — Left click opens the real window; pages render.** Click tray icon (not right click).
  - Real window opens with left nav `Try it`, `Settings`, `About`.
  - Each page renders without clipping/overlap at current scaling: Try it input box and suggestion area; Settings cards and switches; About version, `Large 6.8 MB`, `Medium 3.5 MB`, `Small 36 KB`, `No cloud`, Credits and the makes-sense hyperlink.
  - Clicking tray icon again focuses the existing window rather than spawning a duplicate window.
- [ ] **A4 — Tray Quit menu item.** Return to right-click menu → `Quit`.
  - Tray icon and window disappear; no Keymind tray remains in the notification area. (Process cleanup itself is covered by `one_exe`.)
- [ ] **A5 — Window only while open.** Close the window with its close button; tray remains and suggestions still work in Notepad (once `Suggest in all apps` is on). Click tray again → window reopens.
- [ ] **A6 — About link native browser.** On About click `makes-sense/keyboard-36kb`; default browser opens the real page. Close it.
- [ ] **A7 — Start at login native registry.** Toggle `Start at login` ON in Settings; verify no UAC prompt and registry entry appears:
  ```powershell
  Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' |
    Select-Object *Keymind*
  ```
  Expected value contains `keymind.exe --background`. Toggle OFF → value removed. **Restore initial state** (default OFF) before finishing.
- [ ] **A8 — Native learned-file dialog/editor.**
  - Settings → `Open file`: default text editor opens the actual learned-words file.
  - Settings → `Choose another file...`: native file picker opens; choose a temp `.txt` path; confirm the path shown updates and `settings.json` records it.
  - Type/learn a word twice, confirm it lands in the chosen file; reopen default config / restore backup afterwards.

---

## 2. In-app real window smoke only

Logic-level Try-it behaviour is already covered by headless `kb-window` Rust tests. Only check that the **real rendered window** works end-to-end:

- [ ] **B1 — Real window typing works.** In Try it type `see you tomo`: suggestion/ghost visibly appear; press Tab → `see you tomorrow` with no literal tab; press Esc on a fresh prefix hides the list. Record screenshot.
- [ ] **B2 — Window ↔ tray live sync (visual).** With tray menu and window both observed, change model (Large → Small), Hinglish on/off and Autocorrect in Settings. Tray menu checkmarks/status update while menu is reopened; window status pill updates. (No need to re-test every suggestion case here.)

---

## 3. System-wide suggestions in real apps (primary focus)

Keep tray running, `Suggest in all apps` ON. Test Notepad and the browser textarea.

- [ ] **C1 — Notepad overlay + ghost text.** Focus Notepad, type `see you tomo`.
  - Suggestion box appears near the caret (above/under as reported) showing a completion starting `rrow`.
  - With Ghost text ON, grey inline text appears after the caret in Notepad; screenshot both.
  - Re-test in browser textarea: note placement (above caret vs fallback under box/last click).
- [ ] **C2 — Tab accepts in real app; Esc hides.** Type `see you tomo` → Tab yields `see you tomorrow` with **no tab character**; suggestion box closes. Repeat with Esc: box hides, text unchanged.
- [ ] **C3 — Typing updates/cancels stale suggestion.** With suggestion visible, type another letter (`r`): suggestion shortens/updates; no stale text remains; clicking elsewhere or moving with arrows hides/resets appropriately.
- [ ] **C4 — System-wide autocorrect + undo.** In Notepad type each line followed by a space:
  - `he doesnt ` → `he doesn't `
  - `she couldnt ` → `she couldn't `
  - `i dont ` → `i don't `; `we shouldnt ` → `we shouldn't `
  - `i will be there tomorow ` → `… tomorrow ` (if model typo fires; record exact)
  - `Doesnt ` → `Doesn't ` (case preserved)
  - Immediately press **Backspace once** after each correction → exact pre-correction text returns (`doesnt`, `couldnt`, …).
  - Correct words (`hello `, `tomorrow `) unchanged.
  - Turn Autocorrect OFF in Settings, repeat `doesnt ` → must remain `doesnt`; turn ON → corrects again.
- [ ] **C5 — Three suggestions in real app.** Enable `Show 3 suggestions`; in Notepad type `i will meet you at the sta` or `please send the deliv`.
  - Up to three suggestions listed; Up/Down changes highlighted row; Tab takes selected one; typing filters list.
  - Turn OFF → one suggestion; arrow keys move caret normally when no list is visible.
- [ ] **C6 — Ghost text and Predict-next-words toggles in real app.**
  - Ghost text ON/OFF visibly changes inline grey text in Notepad; OFF leaves only box.
  - Predict next words ON: try `see you tomo`, `i think we should `, `i will meet you at the `; if a multi-word phrase appears, Tab takes one word at a time and rest stays. If not observed in five prompts, record **not observed** (not a failure).
- [ ] **C7 — App/input-box switching, cache survival and eviction.** This is the new prefix-cache release check:
  - Type a sentence in Notepad → confirm suggestion; Esc; switch to browser textarea and type a different context. Only browser context may affect suggestions; no stale popup/ghost remains in Notepad.
  - Return to Notepad and continue the same sentence (or retype the same prefix): suggestion appears promptly with no stale text.
  - Switch among at least **4 distinct boxes** (Notepad, browser textarea, another browser input/field, Try it window): no crash, no wrong-app text, no overlay left behind; oldest cached contexts must be evicted (bounded).
  - Observe process private memory before/after switches: may rise modestly for cached prefix states, then plateau — it must not grow on every switch.
  - Switch model (Small/Large) or quit/relaunch: old cache must not persist (normal fresh behaviour).
- [ ] **C8 — Real mouse/overlay focus safety.** With overlay/ghost visible: click elsewhere in the same box, scroll, use Home/End/Enter; overlay must not intercept clicks; caret moves normally; popup repositions/hides.
- [ ] **C9 — Edge inputs in real apps.**
  - Type a >200-character sentence: suggestion stays responsive, uses the capped context, no freeze.
  - Punctuation, digits, accented word (`café`), ALL CAPS, and a >60-char typo: no crash, no bad rewrite/stuck overlay.
  - With a CJK IME available, record **known unsupported / not followed** (not a failure).
  - In an elevated/admin app or game if available, record known limitation that injected Tab/correction may do nothing (not a blocker). Do not bypass UAC.

---

## 4. Privacy, security and disk footprint

- [ ] **D1 — Password field never followed.** In browser local page click the real password input; type `see you tomo` and `he doesnt `.
  - No suggestion box, no ghost text, no autocorrect; text unchanged.
  - Normal textarea on same page still works; focusing back to password still silent.
- [ ] **D2 — Exclusion list real effect.** Settings → open exclusions file; add `notepad.exe` as its own line, save.
  - Notepad: typing `see you tomo` shows no box/ghost/autocorrect.
  - Remove that line; Notepad works again.
  - Record default password-manager/Remote Desktop protections if an entry is installed; do not weaken them.
- [ ] **D3 — No typed text persisted.** In Notepad type unique token `Zyxq-sentinel-9472` once and `see you tomo`; Quit Keymind. Search data dir:
  ```powershell
  Get-ChildItem "$env:LOCALAPPDATA\Keymind" -Recurse -File |
    Select-String -Pattern 'Zyxq','sentinel','9472','see you tomo' -SimpleMatch
  ```
  - No match may appear in `settings.json`, learned-words file or any other file. Only words completed twice may be learned.
- [ ] **D4 — Offline + resource sanity.** With Task Manager/Resource Monitor open: tray idle CPU ~0%, memory tens of MB; disconnect network briefly → suggestions/autocorrect still work; restore network. After Quit, no listener/process remains (visual/task manager; process cleanup asserted by one_exe).

---

## 5. Real perceived performance

- [ ] **E1 — Warm typing.** In Notepad and browser textarea type a 30–60 character sentence continuously: suggestions keep up, no visible stalls or dropped keys; record impressions and any >200 ms hiccup.
- [ ] **E2 — Cold / focus-switch latency.** Click into fresh input box and start typing: first suggestion appears promptly; record typical ms/screenshots; investigate if >500 ms persistent (note our `kb timing` baseline: K5 cold complete p50 ~130–180 ms depending load, warm per keystroke <~10 ms).
- [ ] **E3 — Cache memory plateau.** After 10 app/input-box switches and repeated typing, note private memory; it must plateau and remain within tens of MB, not climb every switch. Quit/relaunch resets.

---

## 6. Release sign-off gate

Publish only when:

- [ ] **All core cases pass:** A1–A8, B1–B2, C1–C8, D1–D4, E1–E2.
- [ ] **No privacy/security FAIL:** no password-field suggestions, exclusions work, sentinel not written to disk, works offline.
- [ ] **No crash/hang**, no wrong-app text injection, no literal Tab inserted, no stale suggestion/ghost across app/input-box switches, and cache memory stays bounded.
- [ ] **Contraction correction verified live in real apps:** `doesnt ` → `doesn't ` and `couldnt ` → `couldn't `, with Backspace undo, both Notepad and browser textarea (not just Try it).
- [ ] **Known limits recorded, not hidden:** elevated apps/IME gaps, multi-monitor/high-DPI unverified if not tested, multi-word phrase not always offered, password-manager-specific coverage if not installed.
- [ ] **Environment restored:** `%LOCALAPPDATA%\Keymind` restored from backup, Start at login back to original, temp HTML/test dirs noted, Keymind fully quit or left running as release manager instructs.
- [ ] **Evidence attached:** `notes.md` with PASS/FAIL/BLOCKED per case, build SHA-256, screenshots for every core case and every FAIL.
- [ ] **Publish decision:** `Approved: Y/N`, `Date`, `Tester`.

---

## Known documented limits (record, do not fail solely for these)

- Password boxes and excluded programs intentionally show nothing.
- Elevated programs/games may ignore injected Tab/corrections.
- CJK input methods are not followed.
- Browsers/modern apps may lack exact caret reporting; box falls back near caret/box.
- K5 is English clean-text trained; digits fold to `0`, unknown symbols to `<unk>`; it is not a general grammar/spelling checker.
- Correctly spelled listed words are not rewritten; common missing-apostrophe contractions are the explicit exception.
