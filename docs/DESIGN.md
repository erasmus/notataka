# Notataka design decisions

What Notataka is, and the decisions that hold it together. This is the reference for contributors: if code and this document disagree, one of them is a bug. Change a decision here in the same pull request that changes the behaviour.

How to use the app is in [`user.md`](user.md). How the code is laid out is in the [README](../README.md#architecture).

## Product

Notataka is a local folder of notes you can capture into from anywhere, find again in under a second, and fill from a voice ramble. It is a library and a capture surface. It competes on capture speed and on being a library over plain Markdown, not on editing features.

1. **Files are the database.** Every note is a UTF-8 `.md` file in a folder. No index, no proprietary store, no sync protocol. Git and Syncthing work because nothing special was done.
2. **Capture is the product.** The shortcut must give a focused, empty note in under 200 ms.
3. **Less chrome.** Keyboard first, and everything also reachable with the mouse.
4. **Compose Omarchy, don't clone it.** Transcription is `voxtype`, colours are the Omarchy theme, window placement is Hyprland rules, reminders stay `omarchy reminder`.
5. **Never destroy the ramble.** The recording and the transcript file are kept until the note is deleted. The transcript file is never rewritten, only appended to.

### Not in scope

- Cloud sync, accounts, sharing, mobile apps.
- A plugin API, backlinks, graphs, daily notes, a task manager. Actions are `- [ ]` lines in a note.
- Bundling a Whisper model or replacing `voxtype`.
- A Markdown preview pane, a formatting toolbar, folding of ordinary headings.
- Editing notes inside the Omarchy bar.

## Technology

- **Rust and GTK4 with `GtkTextView`.** Native Wayland and a fast second window.
- **No GtkSourceView, WebKit, libadwaita, async runtime or file watcher.** Each costs startup time or scope. libadwaita would also make the app look like GNOME instead of Omarchy.
- **Two crates.** `notataka-core` has the logic and the tests and no GTK. `notataka` is a thin shell that wires signals to it.
- **One process.** Later commands are handed to the running application, which is what makes capture fast. It stays alive while a transcription or cleanup runs, and exits when there are no windows and no jobs.
- **Icons are Phosphor (regular),** bundled in the binary, so the look does not depend on the system icon theme.

## Notes on disk

- **The vault is `~/Notes`** unless configured. Subfolders are read; directories starting with `.` are skipped and symlinked directories are not followed.
- **Filenames are stable IDs:** a UTC timestamp and four hex digits. They are never renamed when a title changes, so links and sync tools keep working.
- **Titles are derived, not stored:** skip frontmatter, take the first heading or else the first non-empty line, cut to 80 characters.
- **No required frontmatter.** Existing frontmatter is left alone.
- **Sidecars are keyed by the note's stem** in `.audio/` and `.transcripts/`, so moving a note between folders does not touch them.
- **Autosave** runs 400 ms after the last keystroke and writes atomically. No file exists until there is something other than whitespace in it, except that a ramble creates its note when recording starts.
- **A failed write never loses text.** The buffer stays, the next autosave retries, and the view does not change until the note is on disk.
- **Changes from outside are never overwritten.** An unedited open note shows the new text. If both sides changed, the other version is kept as a separate note.
- **Trash is inside the vault** (`.trash/`), so it syncs with the notes and restore is a rename. It is purged after 30 days, at startup.
- **Pins and recents are state, not settings.** They live in `~/.local/state/notataka/`, not in the config file. There are at most three pins.
- **Search is a plain scan:** case-insensitive substring over title and body. It is good into the low thousands of notes and needs no index.

## Windows

### Library

- One window with two pages: the **Library**, a grid of every note, and the **Note view**, one note. `notataka` opens the Library; a path opens that note.
- **Order is last edit, newest first.** There are no other sort orders.
- **Recent notes show more text.** Rows one and two show four lines, rows three and four show two, the rest one. All tiles have the same width; recency is never shown by colour or opacity.
- **Old notes fold away.** The 16 newest always show; past those, notes not edited for 30 days sit under an **Older notes** line. Searching ignores the fold.
- **Folders are filters, not places.** Picking a folder, Transcripts or Trash changes which notes show, and nothing else on the page.
- **Actions appear when they apply.** Move and Trash show when notes are selected. A single note reached with the arrow keys does not bring them up, but the shortcuts still work on it.
- **`Space` previews** a note read-only without leaving the grid.

### Note view

- **The note fills the window.** There is no sidebar. Finding, switching and tidying happen in the Library.
- **`Esc` saves and returns to the Library,** with that note's tile selected.
- **Markdown is styled in place** in the source text. Markers hide when the caret leaves them and come back dim when it returns. The file is never changed for display.
- **Only the first line is large,** whether it is a heading or plain text.
- **Save status is a graphic, not a button.** Movement means writing, a floppy disk means saved, the accent colour means the write failed.

### Capture

- **Typing only.** Recording has its own window.
- **`Esc` saves and closes.** An empty note leaves no file. There is no "save changes?" question.
- **Trashing asks once more here,** because the window closes and there is no place left to offer Undo.
- Capture always writes to the vault root, whatever the Library is showing.

### Recents panel and bar

- `notataka panel` is a list of recent notes on the left edge, with no editor.
- The bar widget offers Capture, Ramble, Library, the first pinned note as read-only text, and up to eight recents. It never reads the vault itself; it calls the `notataka` command.

## Folders

- **A folder is a first-level directory.** No metadata, no colours, no manual order. Deeper directories are read, and their notes belong to the first-level one.
- **Notataka creates folders but does not rename or delete them;** that is the file manager's job. The one exception is Undo of a move, which removes the folder that move created if it is empty.
- **A move never replaces a file** of the same name at the destination.
- **New notes land where you are:** in the folder the Library shows, or beside the open note. Capture, rambles and `notataka new` use the vault root.

## Messages and Undo

- **Undo instead of confirmation.** Trash, move and repeated cleanup offer Undo for five seconds. Deleting forever takes a second press.
- **Messages float in a small pill** above the key strip and never move the page. Up to three stack, and `Ctrl+Z` takes the newest Undo first.
- **An Undo or an error is not pushed out** by a message from the background. That message becomes a desktop notification, as do all messages when no Notataka window that can show them has the focus.

## Keys

- **`Super` is only for the four global binds.** Everything inside the app is `Ctrl` or `Ctrl+Shift`. There are no `Alt` chords, because `Alt` belongs to the window manager.
- **System binds are never taken.** Setup adds a bind only if the chord is free.
- **Every key shown in the app must be a real binding.** A test checks this.

## Rambles

- **`Super+R` starts a ramble and stops it,** from any app. The window is voice only: a waveform, the elapsed time and Stop.
- **Discarding takes two presses of `Esc`.** Closing the window in any other way keeps the take.
- **Nothing opens when a ramble is done.** A notification says that the transcript is ready.
- **Notataka records with `pw-record` and transcribes the file.** Push-to-talk dictation types into the focused field and is the wrong tool for ten minutes of speech.
- **Long recordings are transcribed in pieces** of about a minute, cut at quiet points. Whisper repeats itself on long files.
- **Silent takes are discarded** and leave no empty note behind.
- **A failure keeps the recording** and writes the command to retry into the note.
- **A note is locked while a job works on it.** The lock belongs to the job in the running process, so a crash cannot leave a note locked.
- **A muted microphone is unmuted for the take** and muted again afterwards. This can be turned off.

## Cleanup

- **Cleanup is opt-in.** A ramble ends as a raw transcript, and turning it into a structured note is a step you take. `auto = true` changes that.
- **The instruction is the user's.** It is a Markdown file, and Notataka accepts whatever Markdown comes back. The built-in one asks for a title, a summary, ideas and actions.
- **The transcript moves out of the note.** A processed note holds what you typed, a hidden line naming the provider, the reply, and a link to the transcript file. It is one atomic write, so a failure leaves the note as it was.
- **Your words are kept.** Text above the transcript stays, and only a placeholder title is replaced.
- **Local by default.** The default provider is Ollama. Notataka picks an installed model but never downloads one.
- **Subscriptions work through their command line tools** (`claude`, `codex`, `gemini`), because they come without API keys. These are a different transport, not a different pipeline.

### Privacy and safety

- **Text does not leave the machine without consent,** given per provider and host. Any endpoint that is not this machine is remote.
- **An API key goes only to the provider it was set for,** and redirects are not followed.
- **A transcript is untrusted input.** Agent presets run as restricted as each tool allows, to keep words in a recording from making the agent act.
- **Only files inside the vault are opened for editing,** and only web and mail links are launched.
- **Recordings, transcripts and trash are private to the user** on disk, and so is a config file that holds a key.

## Inbox

- **A phone needs only a synced folder.** Text or audio dropped into `Inbox/` becomes a raw note. There is no phone app, server or account, and Notataka ships no transport.
- **Files still being written are left alone** until their size has been stable for two seconds.
- **The note is written before the original moves.** A failure leaves the file in the Inbox; the worst case after a crash is a duplicate, never a loss.
- **Imported notes are ordinary raw notes,** with the same opt-in cleanup and the same consent.

## Export to Obsidian

- **One way.** Notataka stays the source, and running the export again updates its own copies.
- **Copies are recognised by a `notataka-id`** in their frontmatter. Files without one are never touched.
- **Exported files are named after the title,** since that is what Obsidian links by.

## Look

- **Colours follow the Omarchy theme** and change with it. There is one built-in light theme, and single colours can be overridden.
- **Square corners everywhere.**
- **Windows are opaque.** Text behind the capture window must not show through.
- **Motion is small and explains something.** With system animations off, things appear and disappear without moving.

## Omarchy integration

- **`/usr/share/omarchy/` is never modified.** Everything goes in the user's home directory.
- **Setup is a separate, explicit step.** The package installs files; only `notataka setup`, run by the user, changes their settings.
- **Setup changes only what it owns.** It keeps a backup before first editing a file, can be run again, has a dry run, and can be undone. Notes and config survive a removal.
- **The bar widget has its own repository,** because `omarchy plugin add` installs and updates one plugin per repository.
- **The integration is a bar widget, a menu entry, window rules, key binds and a theme hook,** all through Omarchy's own extension points.
