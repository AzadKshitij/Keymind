# Privacy

Keymind watches what you type in order to suggest the rest of a word, so this page says exactly what it does with it.

## What stays where

- **What you type never leaves your computer.** There is no telemetry and no cloud suggestion service. The engine
  listens on `127.0.0.1` only; a client must first send a random secret that is kept in a per-user file (`daemon.json`).
- **The only network request is an update check you ask for** (tray menu **Check for updates...**, or
  `keymind --check-update` / `keymind --update`). It downloads `keymind-update.json` and the installer from
  `github.com/AzadKshitij/Keymind` releases over HTTPS, verifies the installer against the SHA-256 in the manifest, and
  sends no information about you or what you type beyond what any HTTPS request to GitHub includes. Closing the
  prompt or never using those commands makes no request at all.
- **On disk**, in the data folder (`%LOCALAPPDATA%\Keymind`, `~/Library/Application Support/Keymind`,
  `$XDG_DATA_HOME/keymind`; `KB_DATA_DIR` overrides it):
  - `settings.json`: your choices;
  - the learned-words list: words you finished typing more than once;
  - `excluded_programs.txt`: programs Keymind must ignore;
  - `updates/`: a downloaded, SHA-256-verified installer while an update is being applied.
- **Not on disk:** the text you type. The system-wide module keeps what you typed since it last lost track of the
  text box in memory only, and drops it on a click, arrow key, Enter, a shortcut or a window change.

## What it never follows

- Password boxes: the Win32 password style, and UI Automation's `IsPassword` (browsers and modern apps). Until the
  check on a newly focused box has answered, nothing is followed.
- Programs on the exclusion list. By default: Keymind's own windows, KeePass, KeePassXC, 1Password, Bitwarden,
  LastPass and Remote Desktop. Add more, one program name per line, in `excluded_programs.txt`.
- Words are added to the learned list only when the box is *known* not to be a password box.

## What you control

- Switch **Suggest in all apps** off in the window or the tray menu: the hooks and their threads are removed.
- **Open learned words**, choose another file, or **Forget all** in Settings.
- **Quit** from the tray ends the window process, the hooks, the engine and the listener.
- **Start at login** is never on until you switch it on; it is a per-user entry and needs no administrator rights.

## Honest limits

- To see keys in other programs, Keymind uses a global low-level keyboard hook (and a mouse hook). Any program with
  that power can in principle read keystrokes; Keymind uses it only to track the current word, and sends nothing
  anywhere. The source is here to check.
- Some programs ignore injected keystrokes (a few games, elevated programs when Keymind is not elevated); there Tab
  and corrections do nothing.
- Input method editors (Chinese, Japanese, Korean) are not followed.
- This describes the design and what the tests check. It is not an audit.

To report a privacy or security problem, see [SECURITY.md](../SECURITY.md).
