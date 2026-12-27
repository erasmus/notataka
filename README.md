# Notataka

**Instant notes for [Omarchy](https://omarchy.org).** A folder of Markdown files, a Library grid to find them, a capture overlay you can open from anywhere, and a voice ramble that transcribes itself into a note.

Think Apple Notes, minus the cloud, minus the database: every note is a plain UTF-8 `.md` file in `~/Notes`. Git, Syncthing, `grep`, and your editor all work on it because Notataka did nothing special.

```
Super+N   →  empty capture window, caret ready; Esc saves and closes
Super+R   →  ramble out loud; the transcript lands in a new note
notataka  →  the Library: every note in a grid; Enter opens one in the Note view
```

**User guide:** [`docs/user.md`](docs/user.md) covers install, every shortcut, the CLI, and paths. This README is the front door and the contributor contract.

---

## Contents

- [Why Notataka](#why-notataka)
- [Install](#install)
- [Use](#use)
- [How notes are stored](#how-notes-are-stored)
- [Architecture](#architecture)
- [Develop](#develop)
- [Status and roadmap](#status-and-roadmap)
- [Working on Notataka (humans and agents)](#working-on-notataka-humans-and-agents)
- [License](#license)

---

## Why Notataka

Omarchy ships a Markdown *writer* ([Omawrite](https://github.com/omacom-io/omawrite): one document, no vault), a Markdown *knowledge base* (Obsidian), and a *dictation* tool (voxtype: push-to-talk into the focused field). None of them is a capture tool, and none turns a ten-minute ramble into a structured note.

| | Omawrite | Obsidian | voxtype | **Notataka** |
|---|---|---|---|---|
| Global capture shortcut | – | – | – | `Super+N` |
| Library of many notes, search, recents | – | yes | – | yes |
| Voice ramble → transcript → Summary / Ideas / Actions | – | – | dictation only | `Super+R` |
| Startup cost | small | Electron | small | small (GTK4, Rust) |
| Follows the Omarchy theme, bar, menu | yes | – | yes | yes |
| Plugins, graphs, backlinks | – | yes | – | never |

Design principles, in order:

1. **Files are the database.** No index, no sync protocol, no proprietary store.
2. **Capture is the product.** Library features exist to make capture worth doing.
3. **Less chrome.** Keyboard first. No toolbar, no plugin system, no daily-notes ritual.
4. **Compose Omarchy, don't clone it.** Theme from `colors.toml`, placement via Hyprland rules, transcription via `voxtype`, reminders stay `omarchy reminder`.
5. **Never destroy the ramble.** The recording and the transcript file are kept until you delete the note. Processing moves the transcript out of the note and links to it; the transcript file is never rewritten.

The decisions behind it are in [`docs/DESIGN.md`](docs/DESIGN.md). If a change makes Notataka slower, or more like Omawrite or Obsidian, it is the wrong change.

## Install

### Requirements

- Linux with Wayland. Built for [Omarchy](https://omarchy.org) (Arch + Hyprland); any GTK4 desktop can run the app itself.
- GTK 4.14 or newer (`pkg-config --modversion gtk4`). Omarchy has it.
- To build: `glib-compile-resources` (in `glib2`), for the bundled icons.
- Rust 1.92 or newer (CI checks that version and the current stable).
- For the Omarchy setup: `python3` 3.11 or newer (it edits the menu and key-bind files).
- For rambles: `voxtype` and `pw-record` (PipeWire). Without them the Ramble window says so; typing still works.
- For cleanup: local Ollama at `http://127.0.0.1:11434/v1` by default, or a logged-in `claude`, `codex`, or `gemini` command line agent (`provider = "cli"`), or an API key for OpenAI, Anthropic, xAI, OpenRouter, or a custom endpoint. `Ctrl+,` in Notataka sets this up and has a Test button.

### On Omarchy (recommended)

```bash
git clone https://github.com/erasmus/notataka
cd notataka
./packaging/install-omarchy.sh --dry-run   # prints every step, changes nothing
./packaging/install-omarchy.sh
```

This builds with `cargo install`, links the binary to `~/.local/bin/notataka`, installs the desktop entry, icons and the Notataka Mark font under `~/.local/share/`, and then sets up Omarchy as listed below. There is no AUR package yet; anything by this name there is not ours.

The bar icon is a separate plugin, so Omarchy can update it:

```bash
omarchy plugin add https://github.com/erasmus/notataka-omarchy.git --enable
```

To take it all out again: `./packaging/install-omarchy.sh --uninstall` and `omarchy plugin remove notataka.notes`. Notes and config stay.

The Omarchy setup (`packaging/setup.sh`, or `notataka setup` from a package):

- copies window rules for the capture, ramble, and panel windows into `~/.config/hypr/notataka.lua` and adds `require("hypr.notataka")` to `~/.config/hypr/hyprland.lua`,
- adds `Super+N` (capture), `Super+R` (ramble), `Super+Shift+Alt+N` (library), and `Super+Alt+N` (tile or float the capture window) to `~/.config/hypr/bindings.lua`, each **only if that chord is still free**. The binds sit between `-- notataka-begin` and `-- notataka-end`, and that block is written again on every run, so keep your own binds outside it,
- adds a **Notataka** submenu to the Omarchy menu,
- copies a `theme-set` hook into `~/.config/omarchy/hooks/theme-set.d/` so Notataka recolors itself when you switch themes (see [Colours](docs/user.md#colours) for a light theme or your own colours),
- creates the vault's `Inbox` folder and enables the `notataka-inbox.path` systemd user unit that imports what is dropped there.

It never touches `/usr/share/omarchy/`. Everything lands in your home directory. Before it first changes a file of yours (`bindings.lua`, `hyprland.lua`, `omarchy-menu.jsonc`) it keeps a copy next to it as `<name>.notataka-bak`, and it ends by listing what it actually set up. It can be run again at any time and from a TTY or SSH session.

### Anywhere else

```bash
cargo install --path crates/notataka
notataka            # Library
notataka capture    # capture window
notataka ramble     # voice ramble
```

Bind the commands in your compositor and float the windows by class `io.github.erasmus.notataka` and title (`Notataka Capture`, `Notataka Ramble`, `Notataka Panel`).

## Use

One process, several windows. `notataka` opens the **Library** (a grid of every note); `notataka capture` opens the **capture** overlay; `notataka ramble` opens the **Ramble** window or stops the ramble already recording; `notataka panel` opens a **recents drawer** on the left edge. Running a command again focuses the window that is already open. `notataka /path/to/note.md` opens that note in the **Note view** (one note, filling the window).

The keys that matter (`Super` only for these four binds; everything inside the app is `Ctrl` or `Ctrl+Shift`, and `Ctrl+?` lists it all):

| Key | Where | Action |
|---|---|---|
| `Super+N` | anywhere | New capture, or focus the open one |
| `Super+Alt+N` | anywhere | Toggle the open capture window between floating and tiled |
| `Super+R` | anywhere | Start a ramble, or stop the one in progress |
| `Super+Shift+Alt+N` | anywhere | Open or focus the library |
| `Ctrl+K` | editor | Link (a URL on the clipboard fills it in); `Ctrl+click` opens a link |
| `Ctrl+L` | Notataka window | Switch between the Library and the note |
| `Ctrl+Shift+F` | Notataka window | Focus search |
| `Esc` | Note view | Save and go back to the Library (closes find first) |
| `Ctrl+P` / `Ctrl+Shift+P` | Note view | Next pinned note / pin the note (up to three) |
| `Ctrl+?` | Notataka window | The full key list |

The full key table, the CLI (`notataka list`, `search`, `new [--folder]`, `recents`, `pins`, `folders`, `move`, `transcribe`, `cleanup`, `trash`, `inbox`, `import`), and every path are in [`docs/user.md`](docs/user.md).

### Behaviour worth knowing

- **Autosave** fires 400 ms after the last keystroke and writes atomically (a randomly named temp file in the same directory, then rename). No file is created until the buffer contains non-whitespace, except that a ramble creates its note the moment recording starts.
- **A failed write never loses text.** The save glyph turns to the accent color, the buffer stays, the next autosave retries. Capture refuses to close until the note is on disk. Closing a window by any means flushes the pending autosave first.
- **Titles** are derived, not stored. YAML frontmatter is skipped; then the first ATX heading, else the first non-empty line, clipped to 80 characters; else `Untitled`.
- **Filenames are IDs.** `2026-09-10-190831-a3f2.md` (UTC timestamp + 4 random hex). Never renamed when the title changes, so links and sync tools stay stable.
- **Inbox.** Text or audio dropped into `~/Notes/Inbox/` becomes a raw note there when the library gains focus, on `notataka inbox`, or through the `notataka-inbox.path` unit `notataka setup` enables. Audio needs `ffmpeg`. Originals are kept in `.inbox-done/` for 30 days.
- **Search** is a case-insensitive substring match over title and body, scanned on every keystroke. Fine into the low thousands of notes.
- **Folders** are first-level directories of the vault, shown as a row of folders above the Library's notes, ending in **New folder**. Notes get there by dragging, right-click, `Ctrl+Shift+M`, the selection bar, or the folder icon on an open note. A folder filters the page to its notes; Transcripts and Trash do the same from the row's right end, when they have something. New notes land in the folder the Library shows or beside the open note; capture, rambles and `notataka new` use the vault root. No state file remembers a folder. Deeper subfolders are listed and searched too. Recently Deleted is read-only. Directories starting with `.` are skipped, symlinked directories are not followed, and an unreadable subfolder is skipped with a message on stderr rather than blanking the Library.
- **Refresh.** Notataka re-reads the vault whenever it regains focus. There is no file watcher.
- **Trash** is `~/Notes/.trash/`, purged after 30 days at startup. Nothing goes to the system trash.
- **Processing locks a note.** While a note is recorded, transcribed, or cleaned up it is read-only with a banner; typing, trash, move, and cleanup wait. The lock lives with the job in the running process, so a crash never leaves a note locked.
- **Transcripts fold.** Once the words land, the editor hides the `## Transcript` body behind a ▸ in the gutter (display only; the file is unchanged). This applies to raw notes and to notes processed before linked transcripts; a note processed now links to its transcript instead.
- **Pins** are state, not settings: `~/.local/state/notataka/pins` (up to three paths).

## How notes are stored

```
~/Notes/
├── 2026-09-10-190831-a3f2.md        # a note
├── projects/
│   └── 2026-09-12-081500-0c1e.md    # a folder (a tile in the Library)
├── Inbox/                           # phone drops land here
├── .inbox-done/                     # imported originals, 30 days
├── .audio/<stem>.wav                # ramble recordings, 16 kHz mono
├── .transcripts/<stem>.txt          # raw spoken text; a processed note links here
└── .trash/                          # note + wav + transcript, 30 days
```

A note is ordinary Markdown. A ramble note looks like this after processing:

```markdown
# Title the agent chose

anything you typed before processing

<!-- cleanup: cli:claude 2026-09-30 14:41 -->
whatever Markdown the agent returned

[Transcript · 2026-09-25 14:30 · 6:30](.transcripts/2026-09-25-123000-a3f2.txt)
```

What the agent returns is up to your instruction in `~/.config/notataka/instruction.md` (edit it in Preferences); without that file Notataka asks for a title, a Summary, and Ideas and Actions when there are any. Notes processed before this change keep their transcript inline. Config lives in `~/.config/notataka/config.toml` (`vault`, `[ai]` for the cleanup endpoint, `[theme]`, `[editor] max_width`, `[ramble] inhibit_idle`). Recents live in `~/.local/state/notataka/recents.json`. Both respect the XDG variables.

## Architecture

```
crates/notataka-core/   pure Rust, no GTK, unit-tested (about 600 tests)
  vault.rs        list / atomic write / create / trash; dot-dir and symlink-dir skipping
  title.rs        title derivation        snippet.rs   list-row snippet
  search.rs       substring search        groups.rs    date groups for the list
  recents.rs      recents.json            config.rs    config.toml (+ [ai], [theme])
  theme.rs        colors.toml + [theme]   style.rs     GFM spans for live styling
  recorder.rs     pw-record wrapper       chunk.rs     split WAVs at quiet points
  signals.rs      stopping the recorder and voxtype
  export.rs       copies for Obsidian
  transcribe.rs   voxtype pieces → text   cleanup.rs   chat/completions, the job thread
  process.rs      processed-note shape, transcript link   instruction.rs  the user's instruction
  raw.rs          "raw note" detection    trash.rs     .trash/ list, restore, purge
  wrap.rs         **bold**, *italic*, links, lists on char offsets
  folders.rs      folder list, validate, move, scope, messages
  library.rs      what the Library grid lists
  inbox.rs        phone drops → raw notes (scan, ffmpeg, flock)

crates/notataka/        GtkApplication io.github.erasmus.notataka, thin shell over notataka-core
  main.rs         command-line dispatch, one shared Ctx, SIGUSR1 → theme reload
  cli.rs          every `notataka <command>` (see `notataka help`): list, search, new, recents, pins, folders, move, trash, transcribe, cleanup, inbox, import, paths
  editor.rs       GtkTextView, debounced autosave, save glyph, keyboard wraps, find
  window.rs       the one window, Library ↔ Note view   library_view.rs  the Library grid (preview.rs: its Space preview)
  note_view.rs    one note, full window; Esc leaves
  note_ops.rs     move / trash / undo                  hint_bar.rs, menu.rs, icons.rs
  capture.rs      floating overlay
  ramble_window.rs  waveform, level, stop           panel.rs        recents drawer
  jobs.rs         background transcribe/cleanup      cleanup.rs      cleanup bar
  md_style.rs     live GFM tags                      theme_apply.rs  colors → CSS
  inbox.rs        library-side scan and transcribe queue

packaging/          desktop file, Hyprland Lua, theme hook, systemd path unit, setup.sh (what `notataka setup` runs) + notataka_install.py and its tests, install-omarchy.sh for a clone, aur/PKGBUILD
docs/user.md        public user guide
docs/DESIGN.md      the design decisions, in one place
```

Rules of the split: anything that can be wrong belongs in `notataka-core` with a test. The GTK crate wires signals to core calls. There is deliberately no GtkSourceView, WebKit, libadwaita, bundled Whisper model, or `notify` watcher; each was considered and rejected for startup size or scope.

## Develop

```bash
cargo test --workspace                        # about 720 tests; one GTK test needs a display and is skipped without one (CI runs it under xvfb)
cargo clippy --workspace --all-targets
cargo fmt --all
cargo run -p notataka                             # Library
cargo run -p notataka -- capture                  # capture window
cargo run -p notataka -- ramble                   # ramble window
cargo run -p notataka -- list                     # CLI, no GTK
```

Point the vault at a scratch directory while hacking so you don't litter `~/Notes`:

```toml
# ~/.config/notataka/config.toml
vault = "/tmp/notataka-dev"
```

CI (`.github/workflows/ci.yml`) runs rustfmt, clippy, and the tests on every PR. `notataka-core` is gated on zero clippy warnings.

## Status and roadmap

| Phase | Ships | Status |
|---|---|---|
| 1. Vault + capture | vault, titles, search, recents, library, capture, `Super+N`, theme | done |
| 2. Library chrome | recents panel, find, trash with Undo, grouped list, keyboard formatting, live GFM styling | done |
| 3. Audio dump | in-app recording → WAV → `voxtype transcribe` → note | done |
| 4. AI cleanup | OpenAI-compatible endpoint writes Summary / Ideas / Actions above the transcript | done |
| 5. Ramble reliability | chunked transcription, model discovery, `notataka transcribe` / `notataka cleanup` | done |
| 6. Ramble mode | voice-only `Super+R` window, typing-only `Super+N` | done |
| Folders | folder tiles, move picker, multi-select, Trash | done |
| Cleanup providers | `claude -p` / `codex exec` / `gemini -p` subscriptions, presets, per-note choice, preferences | done |
| Inbox | phone rambles through a synced folder, `notataka inbox` / `import`, path unit | done |
| Two views | Library grid, full-window note (the sidebar was removed), bundled icons, hint bars | done |
| Library redesign | more text on recent notes, folders out of the grid, 30-day fold, selection bar, Space preview | done |
| Linked transcripts | transcript moves out of the note | done |
| Obsidian export | export to an Obsidian vault | done |

A markdown preview pane, general heading fold (only the transcript folds), and a formatting toolbar remain rejected. Open work is tracked in [GitHub issues](https://github.com/erasmus/notataka/issues).

## Working on Notataka (humans and agents)

Read this before opening a PR. Agents: treat it as your operating contract.

1. **The design document wins.** Read [`docs/DESIGN.md`](docs/DESIGN.md) first. If you must change a decision, change it there in the same PR.
2. **Logic goes in `notataka-core`, with a test.** If a behaviour has no unit test, it does not exist. The GTK crate stays a thin shell.
3. **Document every feature twice.** Internal (`docs/DESIGN.md` when a decision changes, this README's status table) and public (`docs/user.md`) in the same PR. See `.cursor/rules/document-features.mdc`.
4. **Keep it small and fast.** Do not add GtkSourceView, WebKit, libadwaita, a bundled Whisper model, a file watcher, or an async runtime without updating `docs/DESIGN.md` and saying why. The `notataka.notes` bar widget ([its own repository](https://github.com/erasmus/notataka-omarchy)) is in scope; an editor in Quickshell is not.
5. **Do not patch `/usr/share/omarchy/`.** Everything user-facing goes under `~/.config`, `~/.local`, or `~/.cargo`.
6. **Never steal system keybinds.** `Super+Shift+N`, `Super+Ctrl+N`, and `Super+Ctrl+R` belong to Omarchy. Only bind a chord if it is free.
7. **Compose Omarchy tools.** `voxtype` for transcription, `colors.toml` for theme, `omarchy reminder` for reminders, `omarchy hook` for lifecycle. Do not reimplement them.
8. **Filenames are never renamed.** Titles are display-only.
9. **Never destroy the ramble.** The recording and the transcript file stay until the user trashes the note. Processing moves the transcript out of the note and links to it; the transcript file is never rewritten (a differing note copy is appended, never replaced).
10. **Work in a worktree cut from a fresh `origin/main`, PR against `main`:** `git fetch origin` first, then `gh pr create --base main`. See `.cursor/rules/`.
11. **Before claiming done:** `cargo test --workspace`, `cargo clippy --workspace --all-targets`, `cargo fmt --all -- --check`, and a manual run of the windows you touched.

## License

[MIT](LICENSE).
