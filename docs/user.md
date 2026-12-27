# Notataka user guide

Notataka is an Apple Notes–shaped layer over ordinary Markdown files in `~/Notes`: a window with two views, the Library (a grid of every note) and the Note view (one note, filling the window), a capture overlay you can open from anywhere, a recents panel on the left edge, a notes icon on the Omarchy bar, and a Notataka submenu in the Omarchy menu.

It is not Omawrite (one document, no vault), not Obsidian (no graph, plugins, or daily notes), and not voxtype. Notataka records in-app, then runs `voxtype transcribe` on the WAV. Notes stay UTF-8 `.md` files on disk, so Syncthing and git already work.

## Start here

| What | Where |
|---|---|
| Install | see [Install](#install-omarchy) |
| Capture | `Super+N` |
| Library | `Super+Shift+Alt+N` |
| Notes | `~/Notes` (`*.md`) |
| Config | `~/.config/notataka/config.toml` |

## Install (Omarchy)

```bash
git clone https://github.com/erasmus/notataka
./notataka/packaging/install-omarchy.sh
omarchy plugin add https://github.com/erasmus/notataka-omarchy.git --enable
```

The installer builds the app and adds the key binds, window rules, menu and Inbox watcher to your own Omarchy settings; use `--dry-run` first if you want to see what would change. Run it again after `git pull`: it refreshes the parts it owns and leaves the rest of those files alone. The last line adds the icon to the bar.

To remove Notataka: `./notataka/packaging/install-omarchy.sh --uninstall`, then `omarchy plugin remove notataka.notes`. Your notes and `~/.config/notataka` stay.

When Notataka was installed as a package, `notataka setup` does the settings part and `notataka setup --remove` takes it out. From a clone, run the installer where this guide says `notataka setup`.

- `Super+N` opens capture, or focuses the capture window already open (only if that bind is free)
- `Super+R` opens the Notataka Ramble window (voice only), or stops the ramble already recording, from any app (only if that bind is free)
- `Super+Shift+Alt+N` opens the Library
- The Notataka icon (a page with a notch cut from its top-right corner, in the theme colour), used by the app launcher and the window; the same mark sits on the Omarchy bar (right side, next to Bluetooth/Wi-Fi) and next to the `NOTATAKA` wordmark in the Library, the bar dropdown, the Omarchy menu, Notataka's Menu (About Notataka), the About dialog, and Notataka's notifications
- The Notataka Mark font: a one-glyph font holding the mark, which is how the Omarchy menu shows it in its own text colour
- A **Notataka** submenu in the Omarchy menu (Capture, Ramble, Library)
- Changing the Omarchy theme reloads Notataka colors (or pin Notataka's own light theme, see [Colours](#colours))
- Notataka windows are opaque, so text behind the capture box does not show through

Setup does not write `/usr/share/omarchy/`. Hyprland rules live in your `~/.config/hypr/`.

## Keys

One rule: `Super` is only for the four binds `notataka setup` adds, which work from any app. Everything inside Notataka is `Ctrl` or `Ctrl+Shift`. None of these collide with Omarchy's own binds. Press `Ctrl+?` in Notataka to see this list in the app.

| Key | Where | Action |
|---|---|---|
| `Super+N` | anywhere | New capture, or focus the open one |
| `Super+Alt+N` | anywhere | Toggle the open capture window between floating and tiled |
| `Super+R` | anywhere | Open Notataka Ramble, or stop the ramble in progress |
| `Enter` | Ramble window | Stop and keep the take (the Stop button does the same) |
| `Esc` | Ramble window | Twice within two seconds: discard the take |
| `Esc` | Recents panel | Close the panel |
| `Super+Shift+Alt+N` | anywhere | Open or focus the Library |
| `Ctrl+B` / `Ctrl+I` | editor | Wrap the selection in `**` / `*` |
| `Ctrl+K` | editor | Link. With text selected, types `[text]()` and puts the caret in the parentheses; if the clipboard holds a URL it goes there and the caret lands after the link. With nothing selected, inserts `[]()` with the caret in the brackets |
| `Ctrl+click` | editor | Open the link under the pointer. A plain click opens it too when the caret is not already in that link; hovering shows the URL |
| `Ctrl+Shift+8` | editor | Toggle a `- ` list on the selected lines |
| `Ctrl+F` | editor | Find in this note. `Enter` next, `Shift+Enter` previous. `Esc` closes find first. The bar says how many matches there are and which one you are on |
| `Ctrl+Shift+L` | editor | Clean up the note with your instruction (or clean it up again). Twice within two seconds: pick a provider for this note. If Notataka asks before sending a transcript, `Enter` sends and `Esc` cancels |
| `Enter` on a list line | editor | Continue the list: `- `, `* `, `+ `, `1. ` (next number, later items renumbered), `- [ ] `. On an empty item it removes the marker. `Shift+Enter` is a plain newline |
| `Tab` / `Shift+Tab` on a list line | editor | Indent / outdent by two spaces (all selected lines) |
| `BackSpace` after a list marker | editor | Remove the marker. A checkbox becomes a plain bullet first |
| `Ctrl+Enter` | capture | Save and close |
| `Esc` | capture | Save and close. An empty note closes with no file |
| `Ctrl+L` | Notataka window | Switch between the Library and the note |
| `Ctrl+N` | Notataka window | New note: in the folder you are viewing (Library) or the open note's folder (Note view) |
| `Ctrl+Shift+F` | Notataka window | Search in the Library (from a note, goes there first). In the Library `/` does the same |
| `Ctrl+Shift+M` | Notataka window | Move the note or selection to a folder. Type to filter, or type a new name and pick **Create**; `Up`/`Down` choose, `Esc` closes it |
| `Ctrl+Shift+BackSpace` | Notataka window | Move the note or selection to the trash, with Undo for five seconds |
| `Ctrl+Z` | Notataka window | While Undo shows: undo that move, trash or cleanup. Once you type in the note, or are in a text field, it undoes typing as usual |
| `Ctrl+Shift+P` | Notataka window | Pin or unpin the note (at most three). In the Library, with exactly one tile selected |
| `Ctrl+,` | Notataka window | Preferences: vault, cleanup provider, model, key, auto-clean, the instruction, with a Test button. `Esc` closes it without saving; there is only ever one Preferences window. A changed vault is used the next time Notataka starts, and the window says so |
| `Ctrl+?` | Notataka window, capture | This list |
| `Enter` | Library | Open the note or folder |
| `Space` | Library | Preview the note under the pointer or the focused one. `Space` or `Esc` closes it; the arrows move to other notes. On the **Older notes** line, `Space` or `Enter` unfolds or folds it |
| `/` | Library | Focus search |
| Arrows, `Shift`+arrows | Library | Move between tiles and folders; extend the selection |
| `Home` / `End` | Library | First / last note |
| `PgUp/PgDn` | Library | Move a page of tiles; with the preview open, scroll it |
| `Delete` | Library | Move the selected notes to the trash, with Undo for five seconds |
| `Ctrl+A`, `Shift+Click`, `Ctrl+Click`, `Ctrl+Space`, drag | Library | Select several notes; trash or move them together, one Undo brings them all back |
| `BackSpace` | Library | Show all notes again, from a folder, Transcripts or the trash |
| `Esc` | Library | Close the preview, then clear the selection, then the search, then show all notes again |
| `Ctrl+P` | Note view | Open the next pinned note (cycles) |
| `Ctrl+Shift+R` | Trash | Restore the open note |
| `Ctrl+Shift+BackSpace` | Trash | Twice within two seconds: delete the open note forever |
| `Esc` | Note view | Save the note and go back to the Library. If find is open, closes find first |

## Capture

`Super+N` or `notataka capture` opens a small window. Type. If Notataka is already running, capture appears in the existing process instead of starting another copy. Markdown looks the same as in the Note view: headings, bold, italic, and links style as you finish typing them.

The note itself has the mouse controls. Top right: a save control, and on a dictated note a star that cleans it up (dimmed once it has been, for another go). The save control is a graphic: five small squares circling while the note is being written, and a floppy disk once it is saved. It does nothing when clicked. They look different on purpose: motion means the write is still happening, the floppy means it is already on disk. A failed write turns the floppy to the theme accent. Bottom right: a trash button, which moves that note to the trash and closes the window. Because the window closes there is no Undo, so it asks first: one press turns it into “Move to trash?”, a second press within two seconds does it (an empty note goes at once). `Ctrl+F` finds in the note here too. Along the bottom are the keys that matter: `Esc` saves and closes (so does `Ctrl+Enter`).

Every key is in [Keys](#keys). Capture and rambles always create their note in the vault root.

A file is created after you type non-whitespace. Opening capture and hitting Esc on an empty buffer leaves nothing on disk. If the note cannot be written (disk full, folder read-only), Esc and Ctrl+Enter keep the window open with the save control in the accent color instead of closing and losing the text; fix the cause and press Esc again. Closing any Notataka window by other means (a compositor close key) writes the pending autosave first. Capture and the Note view do not record; `Super+R` does. The Notataka Ramble window opens centered: a waveform and level meter, the elapsed time, and the copy “Ramble. Speak for as long as you like. Press Super+R or Stop when you're done. Notataka transcribes in the background.” `Super+R`, Stop, or Enter stops the take and the window closes at once. Esc arms “Press Esc again to discard” for two seconds; a second Esc throws the take away, file and WAV. A silent take is thrown away too, with “Nothing recorded. Is mic muted?”, and so is a take stopped before any audio was written (“Nothing recorded.”). The note is created the moment recording starts, titled `Ramble <date> <time>`, with `## Transcript` and a `Transcribing…` line; the header line under it is the start time and the take length, like `2026-09-25 14:30 · 6:30`. Notataka runs `voxtype transcribe` on the WAV in pieces of about a minute, cut at quiet points, and joins the text (long takes would otherwise come back as one sentence repeated). Two notifications, and nothing opens: “Ramble saved. Transcribing…” on stop, “Transcript ready in Notataka” when the words land. If transcription fails, the note says so with the `notataka transcribe` command to retry, and the WAV stays; the words of the pieces already done stay above that line. The spoken text is also saved to `.transcripts/`. Closing every window does not stop a transcription or cleanup in flight; Notataka stays running until it is done. While a note is being recorded, transcribed, or cleaned up it is locked: a pill above the key strip says what is happening (“Transcribing… editing resumes when the words land”), and typing, the bin, moving, and cleanup are off until the job lands. The lock lives only as long as the job in the running Notataka, so a crash never leaves a note locked; if Notataka was killed before the words landed, the next start turns the leftover `Transcribing…` line into the retry line. A note trashed while it transcribes gets its words in the trashed copy, so Undo or Restore brings them back. (`notataka transcribe` from a terminal does not lock a note open in the Note view.) `notataka transcribe` on a note keeps the take's original start time. A take that had to be force-stopped is never mistaken for silence. A note that has a transcript and has not been processed is raw: in capture and the Note view it shows a star next to the save control. Click it, press `Ctrl+Shift+L`, or run `notataka cleanup <note.md>` to process it with your instruction (see [Your instruction](#your-instruction)). The agent's reply replaces the transcript in the note, and the last line links to the transcript file in `.transcripts/`: click it to read the transcript, and `‹` brings you back. Anything you typed above the transcript stays. The placeholder title becomes the agent's title (a heading you typed is never replaced). Processing a note again replaces only the agent's reply, and `Processed again · Undo` puts the previous one back for five seconds. The transcript file is never rewritten: if the note held more than the file (an earlier take, or words you corrected), the note's copy is added at the end of the file. Until a note is processed, the transcript is folded in the editor once its words have landed: `## Transcript` stays visible with a ▸ in the left margin (hover it for the take length); click it to show the text, ▾ to hide it again. Every note opens folded. A find hit inside the transcript unfolds it. Folding is display only; the file is unchanged. If the endpoint is down, no model is installed, or the reply is unusable, Notataka shows `cleanup failed: …` and keeps the note. Set `auto = true` in the config if you want cleanup to run on its own after every transcript.

## Library

`notataka` with no arguments (or `Super+Shift+Alt+N`) opens the **Library**: your notes as tiles in a grid, most recently edited first. `Enter` opens a note and `Esc` brings you back, with that note's tile selected, so the arrow keys carry on from there. `Ctrl+L` also switches between the Library and the note you were in.

**Tiles.** A tile shows the title, some of the note's text, and a last line with the date, the folder, and a `raw` tag on a transcript that has not been cleaned up. A pinned note has a pin mark before its title. The more recently a note was edited, the more of it you see: the first two rows of tiles show four lines of text, the next two rows show two, and the rest show one. Search results, Transcripts and the trash show two lines on every tile.

**Older notes.** The 16 newest notes always show. Once there are more than that, the ones last edited more than 30 days ago are folded away under an **Older notes** line right below the last note, with their count. Click the line to unfold them beneath it, as short tiles with the title and date; click it again to fold them. With the keyboard, `Down` from the bottom row lands on the line, `Left`, `Right`, `Space` or `Enter` opens and closes it, and `Up` or `Down` leaves it. It is folded each time you open Notataka or change folder, and searching always looks at every note.

**Folders.** Folders sit in a row above the notes with their note counts (more than three lines of them scroll); `Up` from the first row of notes reaches them. A folder is a filter: click it (or press `Enter` on it) and the same page shows only its notes, with the folder marked in the row. Click it again, or press `BackSpace`, to see all notes; a click on **NOTATAKA** at the top left does the same. At the right end of the row are **Transcripts** and **Trash**, which work the same way and are shown when they have something in them. Folders are ordinary directories: rename or delete them in your file manager and Notataka follows.

**Making a folder.** Click **New folder** at the end of the folder row, type a name, and press `Enter`. `Esc` cancels. If a folder has that name already, you get that one.

**Putting notes in a folder.** Any of these:

- Drag a note onto a folder. If several notes are selected, dragging one of them takes them all. Drop on **New folder** to make a folder for them.
- Right-click a note and pick a folder, or **New folder with this note…**. The same menu opens, pins and trashes the note.
- Press `Ctrl+Shift+M` and type the folder's name. If there is no such folder, pick **Create**.
- Select some notes and click **New folder with 3 notes…** at the bottom.
- In an open note, click the folder icon at the top left. It shows the folder's name when the note is in one.
- Click the folder and press `Ctrl+N` to start a note there.

To take a note out, pick **No folder**, or drag the note onto **NOTATAKA** at the top left. After a move you can click **Undo**, or press `Ctrl+Z`, for five seconds. To select notes by dragging, start on empty space, not on a note.

**Folders by keyboard.** `Up` from the first row of notes goes to the folders. `Left` and `Right` move between them (and on to Transcripts and the trash) and show each one's notes as you go. The keyboard stays in the row until you press `Down`, which takes it to the notes; in an empty folder it stays in the row. `Enter` on the marked folder shows all notes again.

**Preview.** `Space` shows a note without leaving the Library: the one under the pointer, or the one the arrow keys are on, whichever you used last. `Space` or `Esc` closes it, and `Enter` opens the note. The arrow keys move through the Library as usual while it is open: the outline moves with them and the preview shows the note it lands on. `Page Up` and `Page Down` scroll the text. Closing it leaves the keyboard on the note you were looking at. The preview is read-only and also works in the trash and Transcripts.

**Selecting.** Select with a click, `Shift`+click or arrows, `Ctrl`+click, `Ctrl+Space`, a dragged box, or `Ctrl+A`. When two or more notes are selected, or you picked one with the mouse, the strip along the bottom becomes a bar with the count and **Move** and **Trash** buttons. The tile the arrow keys are on is selected too, but does not bring up the bar; the shortcuts still act on it. Move (`Ctrl+Shift+M`) or trash (`Ctrl+Shift+BackSpace`, or `Delete`) the whole selection at once; one Undo brings everything back and selects it again. A note that is being recorded, transcribed, or cleaned up is busy and is left where it is: “1 note is busy and was left”.

**Search.** The search field (at most about 340px wide) searches the place you are in, and its placeholder says which (“Search all notes”, “Search in Work”, “Search transcripts”, “Search the trash”). It filters by title and body, and a line above the results says how many notes match; in the trash and Transcripts it matches the whole text. `Esc` closes the preview first, then clears the selection, then the search text, then shows all notes again. The folder row stays while you search, so you can see and change where you are searching. A strip of keys along the bottom shows what works here. The three dots at the top right open the menu (Export to Obsidian, Preferences, Keys and options, About Notataka). If the Inbox has audio and `ffmpeg` is missing, a hint says so in the header.

Every key is in [Keys](#keys).

## Note view

Open a note with `Enter` on a tile, `notataka /path/to/note.md`, the bar, the recents panel, or `Ctrl+L`. The window shows that note and nothing else. `Esc` (or the small button at the top left) saves it and takes you back to the Library, where you search and switch notes. If the note cannot be saved, you stay on it so no text is lost.

New notes (`Ctrl+N`) land in the open note's folder. Capture, `notataka new`, and the bar's Capture create in the vault root unless you pass `--folder`.

**Transcripts.** Clicking the Transcript link in a note shows the transcript read-only; **‹ Back to the note** at the top left returns to the note, and `Esc` goes to the Library.

**Pins.** Up to three notes can be pinned (`Ctrl+Shift+P`, the pin at the top left of an open note, or right-click in the Library). Their tiles carry a pin mark in the Library; `Ctrl+P` in a note opens the next pinned one. The bar's Notataka dropdown shows the first pinned note, read-only and as plain text (checkboxes stay as `- [ ]`), cut after about 60 words; **Open full note →** under it opens the note in Notataka. Pins are kept in `~/.local/state/notataka/pins`, one path per line, and follow a note when you move it.

The corner controls are the same as in capture: save at the top right (with a star on a dictated note), trash at the bottom right. Save is five squares circling while the note is being written and a floppy disk once it is on disk; it is not clickable. Autosave writes about 400ms after you stop typing. The trash button is red; it moves the note to the trash (same as `Ctrl+Shift+BackSpace`), and takes you back to the Library, where a pill says “Moved to trash” with an Undo button for five seconds; Undo puts the note back, pinned again if it was, and selects it. If a write fails, the floppy turns to the theme accent, the text stays in the buffer, the next autosave tries again, and `Esc`, `Ctrl+N`, or `Ctrl+L` waits until the write succeeds. Only the first line of the file is large, whether it is a `#` heading or a plain line; the file is not changed. An empty note's caret is headline-sized from the start, so the first line does not jump when you type. A strip of keys along the bottom shows what works here; for a note opened from Recently Deleted it shows Restore, and for a transcript only what a read-only page can do.

The editor is still the Markdown file, with a few typing shortcuts. `Enter` on a list line starts the next item, and `Enter` on an empty item ends the list; numbered items after it are renumbered either way. `BackSpace` right after a marker removes it. Typing `[]` and a space at the start of a line makes a `- [ ] ` checkbox. A backtick types a pair with the caret inside, and a second backtick steps over the closing one; select text first and the backtick wraps it. On a line holding only two backticks, a third opens a fenced code block and puts the caret inside it. None of this happens inside a code fence. Closed formatting shows as you type: headings get larger and bold, `**bold**` and `*italic*` style the words, and `[label](url)` colors the label. The `**`, `*`, `# ` prefixes, and link brackets hide when the caret leaves that bit of text, and come back dim when you move into it so you can edit them. Unfinished markup (a `**` with no close) stays plain, and so do ordinary characters: `my_var`, `5 * 3` and a lone backtick are not formatting. A pair never reaches across a blank line, and `_` does not start or end emphasis in the middle of a word. List dashes and `>` quotes stay visible but quieter. There is no underline command; files stay ordinary GFM. The typing area has more padding and a centered column so the text is not flush against the window edge.

If the vault is empty, the Library says so, and names the two keys that start a note. A subfolder Notataka cannot read is skipped (with a line on stderr) rather than hiding the whole Library, and symlinked folders inside the vault are not followed. A note that cannot be read is never opened in the editor, so it cannot be overwritten by accident.

## Trash

**Trash** in the Library (right of the folders) shows the trashed notes, with “Kept for 30 days, then removed” above them. A trashed note opens read-only, and the corner controls become Restore and Delete forever. Restore puts the note back in the folder it came from, creating the folder again if you removed it.

**Messages.** What Notataka did, or could not do, shows in a small pill that rises above the key strip and sinks again after five seconds; the page does not move. A `!` marks something that did not work: hover a long one to read all of it. Up to three messages stack, the newest at the bottom, and a faint line round each one shows how much of its time has passed. They all stay while the pointer is on one of them. `Ctrl+Z` undoes the newest action first, then the one before it. When no Notataka window that can show it has the focus, the message is a desktop notification instead. So is a message from the background that would push out an Undo or an error.

**Changes from outside.** A note that is open in Notataka can change on disk: `notataka transcribe` or `notataka cleanup` in a terminal, Syncthing, git, another editor. Notataka looks at the file whenever the editor takes the focus, when you open the note again, and before every save. If you have not edited the note, it shows the new text. If you have, your text stays in the note and the other version is saved as a separate note in the same folder, with a notification; nothing is overwritten. A note you empty is saved empty, in the Note view as in capture. Trashing a note first saves what you just typed, so Undo brings back all of it.

Trashed notes go to `~/Notes/.trash/` together with their recording and transcript, so a Syncthing or git copy of the vault carries them too. They are kept for 30 days and then removed the next time Notataka starts. Nothing is sent to the system trash.

| Command | Output |
|---|---|
| `notataka trash` or `notataka trash list` | one `name<TAB>title<TAB>age` line per trashed note, most recently trashed first |
| `notataka trash restore <name>` | puts that note back where it was (subfolder included) and prints its path |
| `notataka trash empty` | removes every trashed note now |

`<name>` is the file name as `notataka trash` prints it, like `2026-09-26-120000-abcd.md`. Trashing a note never replaces an earlier trashed note of the same name: the second one is kept as `<name>~2.md` and still restores to where it came from. Restore refuses to overwrite a note that is back in its place.

## Recents panel

`notataka panel` opens a second window: a list of recent notes, nothing else. There is no editor in this drawer.

Hyprland places it on the left edge (about 320px wide, full monitor height, floating and pinned) using the window title **Notataka Panel**. Run `notataka setup` again to copy that rule into `~/.config/hypr/notataka.lua`.

| Key | Action |
|---|---|
| Up / Down | Move in the list |
| Enter | Open the selected note in the Note view (raises or creates the Notataka window) |
| Esc | Close the panel. Other Notataka windows stay open |

If you have not opened any notes yet, the panel shows “No recent notes.”

## Bar and menu

The bar icon is a plugin of its own: `omarchy plugin add https://github.com/erasmus/notataka-omarchy.git --enable`, and `omarchy plugin update` for new versions. It shows the Notataka mark on the bar. Click it:

- **Capture** opens capture (`notataka capture`), same as `Super+N`
- **Ramble** opens the Notataka Ramble window (`notataka ramble`). Hidden if voxtype or pw-record is missing. Raw notes in the list carry a `raw` tag
- The first pinned note, read-only, cut after about 60 words, with **Open full note →** to open it in the Note view. Hidden when nothing is pinned
- Up to eight recent notes, newest first. Click one to open it in the Note view
- If there are no recents: “No recent notes”
- If `notataka` is not on your PATH: “Notataka is not installed” with where to get it, and Capture, Ramble and Library are disabled
- If recents fail to load: “Could not load recent notes”

The Omarchy menu has a **Notataka** submenu: Capture, Ramble, and Library. The Notataka row and Capture show the Notataka mark. Rows setup wrote earlier are updated in place; rows you have edited are left alone. Library opens the Library grid. Recents are only on the bar, not in the menu.

## Inbox: rambles from a phone

Anything that lands in `~/Notes/Inbox/` becomes a raw note in the Inbox folder. A text file goes under `## Transcript` with a `<date> · from <file>` line; an audio file is converted and transcribed exactly like a ramble, so the note first says `Transcribing…` and then fills in. From there the usual cleanup flow applies (`Ctrl+Shift+L`). The original file moves to `~/Notes/.inbox-done/` and is kept for 30 days.

Text: `.txt`, `.md`, `.markdown`. Audio: `.m4a`, `.mp3`, `.ogg`, `.opus`, `.wav`, `.aac`, `.flac`, `.webm`. Other files, and files still being written, are left alone: a file is picked up once its size has stopped changing for 2 seconds.

It runs when the Notataka window gains focus, on `notataka inbox`, and through the `notataka-inbox.path` systemd user unit `notataka setup` enables. The unit watches the folder and runs `notataka inbox` when something changes; that run keeps looking for up to 30 seconds while files settle, so a slow sync still lands. Anything it misses is picked up on the next change or when the Notataka window gains focus. The watched path is fixed when setup runs, so run `notataka setup` again after moving the vault. `systemctl --user disable --now notataka-inbox.path` stops it.

Notes Notataka itself created in the folder are never re-imported; any other `.md` file dropped there is treated as text. If Notataka quits while audio notes are still waiting to be transcribed, they keep their WAV, and the next time Notataka starts their `Transcribing…` line becomes the retry line; run `notataka transcribe <note.md>` on each to finish them.

A file that cannot be imported (damaged audio, a text file over 5 MB) is reported once and stays in the folder; Notataka does not try it again until the file changes. The list of such files is `.inbox-failed` in the vault.

Audio needs `ffmpeg` (`sudo pacman -S ffmpeg`). Without it, audio files wait in the folder and the Library shows “Inbox: install ffmpeg to import audio” in the header. Text still imports.

Getting the file onto the machine, in order of preference:

1. **Syncthing.** Möbius Sync on iPhone, Syncthing-Fork on Android. Share a phone folder with `~/Notes/Inbox`.
2. **Tailscale Taildrop.** `tailscale file get ~/Downloads`, then `notataka import ~/Downloads/<file>` (or a small loop that does both).
3. **A Telegram bot** that saves voice messages into the folder.

Phone recipes:

- **iPhone:** a Shortcut on the share sheet. Given audio, run Transcribe Audio (iOS 18) and Save File the text into the synced Inbox folder, or save the audio itself.
- **Android:** share Google Recorder's transcript or audio to the synced folder.

Notataka ships none of these transports; they are ordinary files arriving in a folder.

## Export to Obsidian

**Export to Obsidian…** in the Library's menu copies notes into a folder you pick: your Obsidian vault, or a folder in it. It takes the notes you have selected, or all of them; the title of the folder window says which. `notataka export obsidian <dir>` does the same from a terminal.

Folders stay folders, and files are named after the note's title. The transcript of a cleaned-up ramble goes to `Transcripts/`, and the note links to it. Trash and recordings are not exported.

It goes one way. Run it again to update: Notataka knows its own copies by the `notataka-id` in their properties, and renames or moves them when you did so in Notataka. **What you changed in such a copy in Obsidian is overwritten**, so edit in Notataka, or remove the `notataka-id` to make a copy your own (the next export then adds a new one beside it). Files without a `notataka-id` are never touched, and a note you delete in Notataka stays in Obsidian.

## Command line

These talk to the vault and exit. They do not open a window.

| Command | Output |
|---|---|
| `notataka list` | one `path<TAB>title<TAB>raw` line per note (`raw` when the note has a transcript that has not been cleaned up, else empty) |
| `notataka search <query>` | same, filtered by title and body |
| `notataka new` | creates an empty note and prints its path |
| `notataka paths` | `vault`, `inbox` and `config`, each as `name<TAB>path` |
| `notataka setup [--dry-run] [--remove]` | adds Notataka to your Omarchy settings, or takes it out again (see [Install](#install-omarchy)) |
| `notataka help`, `notataka --version` | the list of commands; the version. A word Notataka does not know prints the list and exits with 2 instead of opening a window |
| `notataka recents` | newest-first `path<TAB>title<TAB>raw` from recents |
| `notataka pins` | the pinned notes as a JSON array of `{path, title, body, truncated}`; `body` is cut after 60 words, and `truncated` says whether it was (what the bar dropdown shows) |
| `notataka transcribe <note.md>` | re-transcribe that note's WAV in `.audio/`, rewrite `.transcripts/<stem>.txt` and the `## Transcript` section, then run cleanup when `auto = true`; refuses a note that was cleaned up, whose transcript file is never rewritten |
| `notataka cleanup <note.md> [--provider <name>]` | clean up that note with your instruction (again, if it was done already), optionally with another provider (`ollama`, `openai`, …, or `cli:claude`, `cli:codex`, `cli:gemini`) |
| `notataka cleanup --test [--provider <name>]` | run a fixed short transcript through the provider and print `OK · <model> · <seconds> s` or the error |
| `notataka trash [list]` | trashed notes, newest first |
| `notataka trash restore <name>` | put a trashed note back (always inside the vault, even if the trash entry says otherwise) |
| `notataka trash empty` | remove every trashed note |
| `notataka inbox` | adopt stable files in the Inbox now; prints `path<TAB>title` per note, then transcribes audio |
| `notataka import <file>` | copy a text or audio file into the Inbox and adopt it (a file already in the Inbox is adopted in place) |
| `notataka import --stdin [name]` | read text from stdin and adopt it as `<name>.txt` (default `stdin`) |
| `notataka export obsidian <dir> [note.md …]` | copies those notes (none named: all of them) into the folder, see [Export to Obsidian](#export-to-obsidian); one `note<TAB>copy` line each. A problem with one note goes to stderr, the rest continue, and the exit status is 1 |
| `notataka folders` | one folder name per line |
| `notataka move <note.md> <folder>` | move a note into a folder (`/` for the vault root); prints the new path |
| `notataka new --folder <name>` | create the note in that folder |

`notataka` with no arguments still opens the Library. `notataka capture` still opens capture. `notataka ramble` (`Super+R`) opens the Notataka Ramble window from any app, or stops the ramble already in progress; `notataka capture --record` does the same. While Notataka is still transcribing, it shows “Notataka is still transcribing” and waits. `notataka panel` still opens the recents drawer. `notataka /path/to/note.md` opens that note in the Note view; a file outside the vault is not opened (Notataka autosaves and trashes into the vault, so it only edits what lives there). A click on a link opens web and mail links (`http`, `https`, `mailto`); other schemes such as `file:` are not launched.

## Files and config

| What | Where |
|---|---|
| Notes | `~/Notes` by default (`*.md`) |
| Recordings | `~/Notes/.audio/<stem>.wav` (16 kHz mono; `<stem>` is the note filename without `.md`) |
| Transcripts | `~/Notes/.transcripts/<stem>.txt` (spoken text; under `## Transcript` in a raw note, linked from the last line of a cleaned-up one) |
| Trash | `~/Notes/.trash/` (note, recording, and transcript; kept 30 days) |
| Inbox | `~/Notes/Inbox/` (phones drop files here; set `[inbox] dir` to rename) |
| Imported originals | `~/Notes/.inbox-done/` (kept 30 days) |
| Config | `~/.config/notataka/config.toml` |
| Recents | `~/.local/state/notataka/recents.json` |
| Who can read them | `.audio/`, `.transcripts/`, `.trash/` and `.inbox-done/` are mode 700 and transcripts 600; a vault Notataka creates is 700, one you made keeps your mode; saving a note keeps the mode you gave it |
| Pins | `~/.local/state/notataka/pins` (one path per line, at most three) |

Example config:

```toml
# ~/.config/notataka/config.toml
vault = "~/Notes"

[ai]
provider = "ollama"       # ollama | openai | anthropic | xai | openrouter | custom | cli
cli = ""                  # claude | codex | gemini; only for provider = "cli"
# command = ["my-agent", "{prompt}"]   # overrides the cli preset; see the warning below
model = ""                # empty: the provider's default
endpoint = ""             # only read for provider = "custom" (or to override a preset)
api_key = ""              # the key of the provider above; never sent to another one
auto = false              # true: clean up right after every transcript
confirmed_remote = false  # true: do not ask before sending a transcript to confirmed_for
confirmed_for = ""        # the provider and host that consent covers; Notataka writes this

[inbox]
dir = "Inbox"             # folder in the vault that phones drop files into
```

| Provider | What you need | Where text goes |
|---|---|---|
| `ollama` (default) | Ollama running with a model | your machine |
| `cli` + `cli = "claude"` | Claude Code logged in (Pro or Max) | Anthropic |
| `cli` + `cli = "codex"` | Codex logged in (ChatGPT) | OpenAI |
| `cli` + `cli = "gemini"` | Gemini CLI logged in | Google |
| `openai`, `anthropic`, `xai`, `openrouter` | an API key in `api_key` | that vendor |
| `custom` | `endpoint` and, if needed, `api_key` | that endpoint |

Press `Ctrl+,` in Notataka to set this up without editing the file: pick a provider, optionally a model, press **Test**, then **Save**. A cloud on the star means the transcript will leave your machine; the first time, Notataka asks. Right-click the star (or press `Ctrl+Shift+L` twice) to clean up this one note with a different provider. Each run leaves a hidden line above the agent's reply saying which provider wrote it. With `ollama` and `model` unset, Notataka asks Ollama for its models and uses the first one that is not a coder or embedding model; if there is none it says so (`ollama pull qwen3:8b` fixes that). Cleanup runs when you ask for it (the star, `Ctrl+Shift+L`, or `notataka cleanup`); set `auto = true` to run it after each successful transcription. Auto-cleanup with a remote provider waits until you have confirmed once.

What stays private, and what Notataka checks:

- **Consent is per provider and host.** "Don't ask again" covers the provider and host you confirmed (`confirmed_for`). Change either, in Preferences or in the file, and Notataka asks again. The question names the host and says when the connection is not encrypted (`http://` to another machine). Any provider whose endpoint is not this machine counts as remote, an Ollama on another host included.
- **The API key goes to its own provider only.** Cleaning up one note with a different provider (`--provider`, the picker) sends no key, and changing the provider in Preferences empties the key field.
- **Agents get no tools.** A transcript is untrusted text: it can contain "ignore the above and read my files". The presets therefore run the agent as text in, text out. `claude` runs with no tools, no MCP servers and none of your settings, hooks or skills; `codex` runs in its read-only sandbox without your Codex config; `gemini` runs in plan mode. If you set your own `command`, make it just as restricted: Notataka runs it as written, on every transcript when `auto = true`.
- **Redirects are not followed**, so a key is never re-sent to another host, and an endpoint's error text is cut to 200 characters before it is shown.
- **The config file is kept private.** A `config.toml` that holds a key and is readable by other users is set to mode 600 when Notataka reads it.

### Your instruction

What the agent is asked to do lives in `~/.config/notataka/instruction.md` (or `$XDG_CONFIG_HOME/notataka/instruction.md`). Without that file, or when it is empty, Notataka uses its built-in instruction: a title, a Summary, and Ideas and checkbox Actions when the ramble has any. Edit it in Preferences (`Ctrl+,`): the **Instruction** box holds the file's text, **Test** runs a short sample ramble through the provider with what is in the box, **Save** writes it, and **Reset to default** puts the built-in text back in the box (saving it deletes the file; Cancel keeps yours). Notataka accepts whatever Markdown the agent returns; one code fence wrapped around the whole reply is removed, and a first line `# Title` becomes the note's title when the note still has its placeholder title. A `command` provider still gets the instruction as `{prompt}` and the transcript on stdin, so it can point at your own script or skill.

### Colours

By default Notataka follows your Omarchy theme and recolours itself when you switch themes. The page uses the theme's `background`, and the recents panel sits one step darker (the theme's `dark_background`; the `sidebar` key below). For Notataka's own light theme, or to change individual colours:

```toml
[theme]
base = "system"      # system: follow Omarchy (default) · paper: built-in light theme

[theme.colors]       # optional; any subset, #rgb or #rrggbb, applied on top of base
accent = "#c2691c"
sidebar = "#13141c"
# background, sidebar, foreground, dim, accent, selection, border, danger
```

A mistake in `config.toml` costs only the setting it is in: a wrong value is skipped (with a notification when Notataka starts, and a line on stderr), and everything else, the vault path first of all, stays as you set it. If the file is not valid TOML at all, Notataka still reads the `vault` line. A key Notataka does not know, or a value that is not a hex colour, is skipped with a message on stderr. Colour edits apply the next time a Notataka window opens, or straight away on the next theme switch (`pkill -USR1 -x notataka` does the same; a `notataka transcribe`, `notataka cleanup` or `notataka inbox` that is running ignores the signal and carries on).

Corners are square everywhere (buttons, search, popovers), in both themes.

### Ramble

While a ramble records, Notataka holds an idle inhibitor on the Ramble window so the screen does not dim or lock mid-take. It is released on stop or discard, and by the compositor if Notataka crashes. Transcription runs in the background and does not keep the screen awake. To turn it off:

```toml
[ramble]
inhibit_idle = false   # default true
```

If your microphone is muted when a ramble starts, Notataka unmutes it for the take and mutes it again when the take ends. The unmute is system-wide: any other app that is listening (a video call you muted with the system mute) hears the microphone for the length of the take. If Notataka is killed mid-take, the next start or ramble mutes it again. To have Notataka leave a muted microphone alone and say "the microphone is muted" instead:

```toml
[ramble]
unmute_mic = false     # default true
```

### Page width

The note is a centred column, like Typora: at most 800px of text, with the side margins growing as the window widens. On a narrow window the column fills the pane minus a 48px gutter. To change the cap:

```toml
[editor]
max_width = 800      # pixels of text column
```

Filenames are stable IDs and are never renamed. The title you see is the first Markdown heading or the first line.

## What Notataka does not do

Cloud sync, accounts, plugins other than the shipped Omarchy bar widget, backlinks, graph view, daily notes, a task manager, bundling Whisper, a voxtype replacement, or mobile apps. Action items are markdown `- [ ]` lines. Files on disk already Syncthing/git.
