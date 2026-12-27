use std::path::{Path, PathBuf};

use notataka_core::{notes_from_recents, search, Recents, Vault};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    List,
    Search(String),
    New {
        folder: Option<String>,
    },
    Recents,
    Pins,
    Transcribe(PathBuf),
    Cleanup {
        path: Option<PathBuf>,
        provider: Option<String>,
        test: bool,
    },
    TrashList,
    TrashRestore(PathBuf),
    TrashEmpty,
    Folders,
    Move(PathBuf, Option<String>),
    Inbox,
    Import(PathBuf),
    ImportStdin(Option<String>),
    /// Copy these notes (none: all of them) into an Obsidian vault.
    ExportObsidian {
        dir: PathBuf,
        notes: Vec<PathBuf>,
    },
    /// Where the vault, the Inbox and the config are, for scripts.
    Paths,
    /// Add Notataka to the Omarchy desktop; the options go to `setup.sh`.
    Setup(Vec<String>),
    Help,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuiAction {
    Capture,
    Ramble,
    Panel,
    Library { open: Option<PathBuf> },
}

pub fn parse_gui_args<S: AsRef<str>>(args: &[S]) -> GuiAction {
    let tokens: Vec<&str> = args.iter().map(AsRef::as_ref).skip(1).collect();
    let capture = tokens.contains(&"capture");
    let record = tokens.contains(&"--record");
    let ramble = tokens.contains(&"ramble");
    let panel = tokens.contains(&"panel");
    if ramble {
        return GuiAction::Ramble;
    }
    if capture {
        return if record {
            GuiAction::Ramble
        } else {
            GuiAction::Capture
        };
    }
    if panel {
        return GuiAction::Panel;
    }
    let open = tokens
        .into_iter()
        .find(|t| Path::new(t).exists() || t.ends_with(".md"))
        .map(PathBuf::from);
    GuiAction::Library { open }
}

pub fn parse_args<S: AsRef<str>>(args: &[S]) -> Option<Result<Command, &'static str>> {
    let mut it = args.iter().map(AsRef::as_ref);
    let _bin = it.next()?;
    let cmd = it.next()?;
    match cmd {
        "list" => {
            if it.next().is_some() {
                Some(Err("usage"))
            } else {
                Some(Ok(Command::List))
            }
        }
        "search" => {
            let words: Vec<&str> = it.collect();
            if words.is_empty() {
                Some(Err("usage"))
            } else {
                Some(Ok(Command::Search(words.join(" "))))
            }
        }
        "new" => {
            let mut folder = None;
            match (it.next(), it.next(), it.next()) {
                (None, _, _) => {}
                (Some("--folder"), Some(name), None) => folder = Some(name.to_string()),
                _ => return Some(Err("usage")),
            }
            Some(Ok(Command::New { folder }))
        }
        "folders" => {
            if it.next().is_some() {
                Some(Err("usage"))
            } else {
                Some(Ok(Command::Folders))
            }
        }
        "move" => {
            let (Some(note), Some(folder), None) = (it.next(), it.next(), it.next()) else {
                return Some(Err("usage"));
            };
            let folder = if folder == "/" {
                None
            } else {
                Some(folder.to_string())
            };
            Some(Ok(Command::Move(PathBuf::from(note), folder)))
        }
        "recents" => {
            if it.next().is_some() {
                Some(Err("usage"))
            } else {
                Some(Ok(Command::Recents))
            }
        }
        "pins" => {
            if it.next().is_some() {
                Some(Err("usage"))
            } else {
                Some(Ok(Command::Pins))
            }
        }
        "transcribe" => {
            let path = it.next();
            if path.is_none() || it.next().is_some() {
                return Some(Err("usage"));
            }
            Some(Ok(Command::Transcribe(PathBuf::from(path.unwrap()))))
        }
        "cleanup" => {
            let mut path = None;
            let mut provider = None;
            let mut test = false;
            let rest: Vec<&str> = it.collect();
            let mut i = 0;
            while i < rest.len() {
                match rest[i] {
                    "--test" => test = true,
                    "--provider" => {
                        let Some(name) = rest.get(i + 1) else {
                            return Some(Err("usage"));
                        };
                        provider = Some(name.to_string());
                        i += 1;
                    }
                    other if path.is_none() && !other.starts_with("--") => {
                        path = Some(PathBuf::from(other));
                    }
                    _ => return Some(Err("usage")),
                }
                i += 1;
            }
            if path.is_none() && !test {
                return Some(Err("usage"));
            }
            Some(Ok(Command::Cleanup {
                path,
                provider,
                test,
            }))
        }
        "trash" => {
            let sub = it.next();
            let arg = it.next();
            if it.next().is_some() {
                return Some(Err("usage"));
            }
            Some(match (sub, arg) {
                (None, None) | (Some("list"), None) => Ok(Command::TrashList),
                (Some("restore"), Some(name)) => Ok(Command::TrashRestore(PathBuf::from(name))),
                (Some("empty"), None) => Ok(Command::TrashEmpty),
                _ => Err("usage"),
            })
        }
        "inbox" => {
            if it.next().is_some() {
                Some(Err("usage"))
            } else {
                Some(Ok(Command::Inbox))
            }
        }
        "import" => match (it.next(), it.next(), it.next()) {
            (Some("--stdin"), name, None) => {
                Some(Ok(Command::ImportStdin(name.map(str::to_string))))
            }
            (Some(file), None, None) if !file.starts_with("--") => {
                Some(Ok(Command::Import(PathBuf::from(file))))
            }
            _ => Some(Err("usage")),
        },
        "export" => match (it.next(), it.next()) {
            (Some("obsidian"), Some(dir)) if !dir.starts_with('-') => {
                Some(Ok(Command::ExportObsidian {
                    dir: PathBuf::from(dir),
                    notes: it.map(PathBuf::from).collect(),
                }))
            }
            _ => Some(Err("usage")),
        },
        "paths" => match it.next() {
            None => Some(Ok(Command::Paths)),
            Some(_) => Some(Err("usage")),
        },
        "setup" => {
            let options: Vec<String> = it.map(str::to_string).collect();
            let known = |o: &String| matches!(o.as_str(), "--dry-run" | "--remove");
            if options.iter().all(known) {
                Some(Ok(Command::Setup(options)))
            } else {
                Some(Err("usage"))
            }
        }
        "help" | "-h" | "--help" => Some(Ok(Command::Help)),
        "version" | "-V" | "--version" => Some(Ok(Command::Version)),
        // The words and flags the window side understands.
        "capture" | "ramble" | "panel" | "--record" => None,
        flag if flag.starts_with("--gapplication") => None,
        flag if flag.starts_with('-') => Some(Err("usage")),
        // A file to open. A mistyped command used to open the Library, and a
        // mistyped note name the newest note.
        file if Path::new(file).exists() => None,
        file if file.ends_with(".md") || file.contains('/') => Some(Err("no such note")),
        _ => Some(Err("usage")),
    }
}

/// A title as one TSV field: a tab or line break would shift the columns.
fn tsv_field(text: &str) -> String {
    text.replace(['\t', '\n', '\r'], " ")
}

pub fn format_note_line(path: &Path, title: &str, raw: bool) -> String {
    format!(
        "{}\t{}\t{}",
        path.display(),
        tsv_field(title),
        if raw { "raw" } else { "" }
    )
}

pub fn list_lines(vault: &Vault) -> std::io::Result<Vec<String>> {
    Ok(vault
        .list()?
        .into_iter()
        .map(|n| format_note_line(&n.path, &n.title, n.raw))
        .collect())
}

pub fn search_lines(vault: &Vault, query: &str) -> std::io::Result<Vec<String>> {
    Ok(search(vault, query)?
        .into_iter()
        .map(|n| format_note_line(&n.path, &n.title, n.raw))
        .collect())
}

pub fn new_note(vault: &Vault, folder: Option<&str>) -> std::io::Result<std::path::PathBuf> {
    let note = vault.create_note_in(folder)?;
    vault.write_atomic(&note.path, "")?;
    Ok(note.path)
}

pub fn recents_lines(vault: &Vault, recents: &Recents) -> Vec<String> {
    notes_from_recents(vault, recents)
        .into_iter()
        .map(|n| format_note_line(&n.path, &n.title, n.raw))
        .collect()
}

pub const USAGE: &str = "\
usage: notataka [command]

Windows
  notataka                       open the Library
  notataka <note.md>             open a note
  notataka capture               new note in the capture window
  notataka ramble                start or stop a voice ramble (also: capture --record)
  notataka panel                 show or hide the recents panel

Notes
  notataka list                  path, title and state of every note
  notataka search <query>        notes whose title or text match
  notataka new [--folder <name>] make an empty note and print its path
  notataka recents | pins        recently used and pinned notes
  notataka folders               the folders of the vault
  notataka move <note> <folder|/>
  notataka trash [list | restore <name> | empty]

Rambles and import
  notataka transcribe <note>     transcribe the note's recording again
  notataka cleanup <note> [--provider <name>]
  notataka cleanup --test [--provider <name>]
  notataka inbox                 import what is waiting in the Inbox folder
  notataka import <file> | import --stdin [name]

Export
  notataka export obsidian <dir> [note ...]
                             copy notes into an Obsidian vault; again to update

Other
  notataka setup [--dry-run | --remove]
                             key binds, window rules and menu for Omarchy
  notataka paths                 where the vault, Inbox and config are
  notataka help | --version";

/// Where a package puts `setup.sh`: `<prefix>/share/notataka`, beside the
/// `<prefix>/bin` this binary is in.
fn setup_script(exe: &Path) -> Option<PathBuf> {
    let script = exe.parent()?.parent()?.join("share/notataka/setup.sh");
    script.is_file().then_some(script)
}

fn run_setup(options: &[String]) -> i32 {
    let exe = std::env::current_exe().and_then(|exe| exe.canonicalize());
    let Some((exe, script)) = exe
        .ok()
        .and_then(|exe| setup_script(&exe).map(|script| (exe, script)))
    else {
        eprintln!(
            "notataka: setup comes with the package; from a clone, run packaging/install-omarchy.sh"
        );
        return 1;
    };
    let status = std::process::Command::new(&script)
        .args(options)
        .env("NOTATAKA_BIN", &exe)
        .status();
    match status {
        Ok(status) => status.code().unwrap_or(1),
        Err(err) => {
            eprintln!("notataka: could not run {}: {err}", script.display());
            1
        }
    }
}

/// `name<TAB>path` lines: setup reads these instead of parsing
/// `config.toml` itself.
pub fn paths_lines(config: &notataka_core::Config) -> Vec<String> {
    let inbox = notataka_core::inbox_dir(&config.vault, &config.inbox);
    vec![
        format!("vault\t{}", config.vault.display()),
        format!("inbox\t{}", inbox.display()),
        format!("config\t{}", notataka_core::paths::config_path().display()),
    ]
}

/// `name<TAB>title<TAB>age` per trashed note, most recently trashed first.
pub fn trash_lines(vault: &Vault) -> std::io::Result<Vec<String>> {
    let now = std::time::SystemTime::now();
    Ok(notataka_core::list_trashed(vault.root())?
        .into_iter()
        .map(|t| {
            let name = t
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!(
                "{name}\t{}\t{}",
                tsv_field(&t.title),
                notataka_core::paths::relative_time(t.trashed_at, now)
            )
        })
        .collect())
}

fn vault_note(ctx: &crate::ctx::Ctx, path: &Path) -> std::io::Result<PathBuf> {
    let full = std::fs::canonicalize(path)?;
    if !ctx.vault.is_in_vault(&full) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} is not in the vault", path.display()),
        ));
    }
    Ok(full)
}

/// The copies are printed as `source<TAB>copy`; a note that failed is on
/// stderr and makes the command fail, after the rest are done.
fn export_obsidian(vault: &Vault, dir: &Path, named: &[PathBuf]) -> std::io::Result<()> {
    let mut notes = vault.list()?;
    if !named.is_empty() {
        let mut wanted = Vec::new();
        for path in named {
            let full = std::fs::canonicalize(path)?;
            let note = notes
                .iter()
                .find(|n| std::fs::canonicalize(&n.path).is_ok_and(|p| p == full));
            wanted.push(note.cloned().ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("{} is not a note in the vault", path.display()),
                )
            })?);
        }
        notes = wanted;
    }
    let report = notataka_core::export_obsidian(vault, &notes, dir)
        .map_err(|e| std::io::Error::new(e.kind(), format!("could not export: {e}")))?;
    for (from, to) in &report.exported {
        println!("{}\t{}", from.display(), to.display());
    }
    for (path, why) in &report.failures {
        eprintln!("notataka: {}: {why}", path.display());
    }
    match report.failures.len() {
        0 => Ok(()),
        1 => Err(std::io::Error::other("1 note had a problem")),
        n => Err(std::io::Error::other(format!("{n} notes had a problem"))),
    }
}

fn reprocess_transcribe(ctx: &mut crate::ctx::Ctx, path: &Path) -> std::io::Result<()> {
    let note = vault_note(ctx, path)?;
    let text = notataka_core::transcribe_note_blocking(ctx.vault.root(), &note)?;
    ctx.update_recents(|r| r.touch(&note));
    after_transcript(ctx, &note, &text)?;
    println!("{}", note.display());
    Ok(())
}

/// `ollama`, `openai`, …, or `cli:claude` / `cli:codex` / `cli:gemini`.
pub fn provider_override(
    ai: &notataka_core::AiConfig,
    name: &str,
) -> Result<notataka_core::AiConfig, String> {
    let (kind, cli) = match name.split_once(':') {
        Some(("cli", preset)) => {
            let preset = notataka_core::CliPreset::parse(preset)
                .ok_or_else(|| format!("unknown cli preset \"{preset}\""))?;
            (notataka_core::Provider::Cli, Some(preset))
        }
        _ => (
            notataka_core::Provider::parse(name)
                .ok_or_else(|| format!("unknown provider \"{name}\""))?,
            None,
        ),
    };
    // Model, endpoint, key and consent are the configured provider's only.
    Ok(ai.switched_to(kind, cli))
}

/// The configured provider, or the one named with `--provider`.
fn ai_for(
    ctx: &crate::ctx::Ctx,
    provider: Option<&str>,
) -> std::io::Result<notataka_core::AiConfig> {
    match provider {
        Some(name) => provider_override(&ctx.ai, name)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e)),
        None => Ok(ctx.ai.clone()),
    }
}

fn reprocess_cleanup(
    ctx: &crate::ctx::Ctx,
    path: &Path,
    provider: Option<&str>,
) -> std::io::Result<()> {
    let note = vault_note(ctx, path)?;
    let ai = ai_for(ctx, provider)?;
    notataka_core::process_note_file(
        &ai,
        &notataka_core::load_instruction(),
        ctx.vault.root(),
        &note,
    )
    .map_err(|e| std::io::Error::other(e.to_string()))?;
    println!("{}", note.display());
    Ok(())
}

fn test_cleanup(ctx: &crate::ctx::Ctx, provider: Option<&str>) -> std::io::Result<()> {
    let ai = ai_for(ctx, provider)?;
    let started = std::time::Instant::now();
    let outcome = notataka_core::complete(
        &ai,
        &notataka_core::load_instruction(),
        notataka_core::test_transcript(),
    )
    .and_then(|raw| notataka_core::parse_reply(&raw).map(|_| ()));
    match outcome {
        Ok(()) => {
            let name = if ai.model.trim().is_empty() {
                ai.describe()
            } else {
                ai.model.trim().to_string()
            };
            println!(
                "OK \u{b7} {name} \u{b7} {:.1} s",
                started.elapsed().as_secs_f64()
            );
            Ok(())
        }
        Err(err) => Err(std::io::Error::other(format!("cleanup test failed: {err}"))),
    }
}

pub fn adopted_line(a: &notataka_core::Adopted) -> String {
    let title = std::fs::read_to_string(&a.note)
        .map(|b| tsv_field(&notataka_core::title_from_markdown(&b)))
        .unwrap_or_default();
    format!("{}\t{title}", a.note.display())
}

/// Announce one scan's outcome: imports, failures, and a missing ffmpeg.
pub(crate) fn announce_scan(scan: &notataka_core::InboxScan) {
    for a in &scan.adopted {
        announce_adopted(a);
    }
    for (name, reason) in &scan.failed {
        crate::ramble::announce(&notataka_core::import_failed_message(name, reason));
    }
    if scan.ffmpeg_missing {
        eprintln!("notataka: {}", notataka_core::FFMPEG_MISSING);
    }
}

pub(crate) fn announce_adopted(a: &notataka_core::Adopted) {
    let msg = match a.kind {
        notataka_core::InboxKind::Text => notataka_core::imported_message(&a.source_name),
        notataka_core::InboxKind::Audio => notataka_core::importing_audio_message(&a.source_name),
    };
    crate::ramble::announce(&msg);
    if a.lossy {
        crate::ramble::announce(&notataka_core::lossy_message(&a.source_name));
    }
}

fn after_transcript(ctx: &crate::ctx::Ctx, note: &Path, text: &str) -> std::io::Result<()> {
    if notataka_core::auto_cleanup_allowed(
        ctx.ai.auto,
        !text.is_empty(),
        ctx.ai.is_remote(),
        ctx.ai.confirmed_remote,
    ) {
        notataka_core::process_note_file(
            &ctx.ai,
            &notataka_core::load_instruction(),
            ctx.vault.root(),
            note,
        )
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    } else if ctx.ai.auto && !text.is_empty() {
        eprintln!("notataka: auto cleanup skipped: confirm the remote provider once with the star");
    }
    Ok(())
}

/// Print, announce, then transcribe audio imports one after another.
fn finish_adopted(ctx: &mut crate::ctx::Ctx, adopted: &[notataka_core::Adopted]) {
    for a in adopted {
        println!("{}", adopted_line(a));
    }
    ctx.update_recents(|r| adopted.iter().for_each(|a| r.touch(&a.note)));
    for a in adopted.iter().filter(|a| a.wav.is_some()) {
        match notataka_core::transcribe_adopted_blocking(ctx.vault.root(), a) {
            Ok(text) => {
                crate::ramble::announce(crate::ramble_window::READY_MESSAGE);
                if let Err(err) = after_transcript(ctx, &a.note, &text) {
                    eprintln!("notataka: cleanup failed: {err}");
                }
            }
            Err(err) => {
                crate::ramble::announce(&crate::ramble_window::failed_message(&err.to_string()))
            }
        }
    }
}

/// How long `notataka inbox` keeps waiting for files to settle or the lock to free.
const INBOX_DRAIN: std::time::Duration = std::time::Duration::from_secs(30);

/// Scan until nothing is pending and the lock was ours, or `INBOX_DRAIN` is
/// up. The systemd path unit drops change events while this runs, so one
/// invocation has to see a drop through to adoption on its own.
fn drain_inbox(
    ctx: &crate::ctx::Ctx,
    folder: &str,
    ffmpeg: Option<&notataka_core::Ffmpeg>,
) -> std::io::Result<Vec<notataka_core::Adopted>> {
    let deadline = std::time::Instant::now() + INBOX_DRAIN;
    let mut sizes = std::collections::HashMap::new();
    let mut adopted = Vec::new();
    loop {
        let scan = notataka_core::adopt_inbox(&ctx.vault, folder, ffmpeg, &sizes)?;
        announce_scan(&scan);
        adopted.extend(scan.adopted);
        let again = (scan.pending || scan.busy) && std::time::Instant::now() < deadline;
        if !again {
            return Ok(adopted);
        }
        sizes = scan.sizes;
        std::thread::sleep(notataka_core::inbox::SETTLE);
    }
}

fn inbox_now(ctx: &mut crate::ctx::Ctx) -> std::io::Result<()> {
    let ffmpeg = notataka_core::Ffmpeg::system();
    let folder = ctx.inbox.dir.clone();
    let adopted = drain_inbox(ctx, &folder, ffmpeg.as_ref())?;
    let had_audio = adopted.iter().any(|a| a.wav.is_some());
    finish_adopted(ctx, &adopted);
    if had_audio {
        // Transcription took a while; anything dropped meanwhile is ours too.
        let more = drain_inbox(ctx, &folder, ffmpeg.as_ref())?;
        finish_adopted(ctx, &more);
    }
    Ok(())
}

fn import_now(
    ctx: &mut crate::ctx::Ctx,
    adopted: std::io::Result<Option<notataka_core::Adopted>>,
) -> std::io::Result<()> {
    if let Some(a) = adopted? {
        announce_adopted(&a);
        finish_adopted(ctx, std::slice::from_ref(&a));
    }
    Ok(())
}

pub fn run(cmd: Command) -> i32 {
    // These answer without opening (and so creating) the vault.
    match cmd {
        Command::Help => {
            println!("{USAGE}");
            return 0;
        }
        Command::Version => {
            println!("notataka {}", env!("CARGO_PKG_VERSION"));
            return 0;
        }
        Command::Paths => {
            for line in paths_lines(&notataka_core::Config::load()) {
                println!("{line}");
            }
            return 0;
        }
        Command::Setup(options) => return run_setup(&options),
        _ => {}
    }
    let mut ctx = match crate::ctx::Ctx::load() {
        Ok(ctx) => ctx,
        Err(err) => {
            eprintln!("notataka: {err}");
            return 1;
        }
    };
    let result = match &cmd {
        Command::List => list_lines(&ctx.vault).map(|lines| {
            for line in lines {
                println!("{line}");
            }
        }),
        Command::Search(query) => search_lines(&ctx.vault, query).map(|lines| {
            for line in lines {
                println!("{line}");
            }
        }),
        Command::New { folder } => new_note(&ctx.vault, folder.as_deref()).map(|path| {
            ctx.update_recents(|r| r.touch(&path));
            println!("{}", path.display());
        }),
        Command::Folders => notataka_core::list_folders(ctx.vault.root()).map(|names| {
            for n in names {
                println!("{n}");
            }
        }),
        Command::Move(path, folder) => vault_note(&ctx, path).and_then(|full| {
            let dest = notataka_core::move_note(ctx.vault.root(), &full, folder.as_deref())?;
            ctx.update_recents(|r| r.rename(&full, &dest));
            let pins_file = notataka_core::pins_path();
            let mut pins = notataka_core::Pins::load_unchecked(&pins_file);
            if pins.rename(&full, &dest) {
                pins.save(&pins_file)?;
            }
            println!("{}", dest.display());
            Ok(())
        }),
        Command::Pins => {
            let pins = notataka_core::Pins::load(&notataka_core::pins_path());
            println!("{}", notataka_core::pins_json(&pins));
            Ok(())
        }
        Command::Recents => {
            for line in recents_lines(&ctx.vault, &ctx.recents) {
                println!("{line}");
            }
            Ok(())
        }
        Command::Transcribe(path) => reprocess_transcribe(&mut ctx, path),
        Command::Cleanup {
            path,
            provider,
            test,
        } => {
            if *test {
                test_cleanup(&ctx, provider.as_deref())
            } else {
                reprocess_cleanup(
                    &ctx,
                    path.as_deref().unwrap_or(Path::new("")),
                    provider.as_deref(),
                )
            }
        }
        Command::ExportObsidian { dir, notes } => export_obsidian(&ctx.vault, dir, notes),
        Command::Inbox => inbox_now(&mut ctx),
        Command::Import(path) => {
            let adopted = notataka_core::import_file(
                &ctx.vault,
                &ctx.inbox.dir.clone(),
                path,
                notataka_core::Ffmpeg::system().as_ref(),
            );
            import_now(&mut ctx, adopted)
        }
        Command::ImportStdin(name) => {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).and_then(|_| {
                let adopted = notataka_core::import_text(
                    &ctx.vault,
                    &ctx.inbox.dir.clone(),
                    name.as_deref().unwrap_or("stdin"),
                    &text,
                );
                import_now(&mut ctx, adopted)
            })
        }
        // Answered above, before the vault was opened.
        Command::Paths | Command::Setup(_) | Command::Help | Command::Version => Ok(()),
        Command::TrashList => trash_lines(&ctx.vault).map(|lines| {
            for line in lines {
                println!("{line}");
            }
        }),
        Command::TrashRestore(name) => {
            notataka_core::restore_note(ctx.vault.root(), name).map(|path| {
                ctx.update_recents(|r| r.touch(&path));
                println!("{}", path.display());
            })
        }
        Command::TrashEmpty => notataka_core::empty_trash(ctx.vault.root()).map(|n| {
            println!("{n} removed");
        }),
    };
    match result {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("notataka: {err}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notataka_core::{Recents, Vault};
    use std::path::{Path, PathBuf};

    #[test]
    fn transcribe_and_cleanup_take_one_path() {
        assert_eq!(
            parse_args(&["notataka", "transcribe", "/v/a.md"]),
            Some(Ok(Command::Transcribe(PathBuf::from("/v/a.md"))))
        );
        assert_eq!(
            parse_args(&["notataka", "cleanup", "/v/a.md"]),
            Some(Ok(Command::Cleanup {
                path: Some(PathBuf::from("/v/a.md")),
                provider: None,
                test: false
            }))
        );
        assert_eq!(parse_args(&["notataka", "transcribe"]), Some(Err("usage")));
        assert_eq!(
            parse_args(&["notataka", "cleanup", "a", "b"]),
            Some(Err("usage"))
        );
    }

    #[test]
    fn cleanup_flags_parse() {
        assert_eq!(
            parse_args(&["notataka", "cleanup", "/v/a.md", "--provider", "cli:claude"]),
            Some(Ok(Command::Cleanup {
                path: Some(PathBuf::from("/v/a.md")),
                provider: Some("cli:claude".into()),
                test: false
            }))
        );
        assert_eq!(
            parse_args(&["notataka", "cleanup", "--test"]),
            Some(Ok(Command::Cleanup {
                path: None,
                provider: None,
                test: true
            }))
        );
        assert_eq!(
            parse_args(&["notataka", "cleanup", "--test", "--provider", "ollama"]),
            Some(Ok(Command::Cleanup {
                path: None,
                provider: Some("ollama".into()),
                test: true
            }))
        );
        assert_eq!(parse_args(&["notataka", "cleanup"]), Some(Err("usage")));
        assert_eq!(
            parse_args(&["notataka", "cleanup", "--provider"]),
            Some(Err("usage"))
        );
    }

    #[test]
    fn parses_export() {
        assert_eq!(
            parse_args(&["notataka", "export", "obsidian", "/o", "a.md", "b.md"]),
            Some(Ok(Command::ExportObsidian {
                dir: "/o".into(),
                notes: vec!["a.md".into(), "b.md".into()],
            }))
        );
        for bad in [
            &["notataka", "export"][..],
            &["notataka", "export", "obsidian"],
            &["notataka", "export", "notion", "/o"],
            &["notataka", "export", "obsidian", "--all"],
        ] {
            assert_eq!(parse_args(bad), Some(Err("usage")), "{bad:?}");
        }
    }

    #[test]
    fn provider_override_by_name() {
        let ai = notataka_core::AiConfig::default();
        let o = provider_override(&ai, "cli:codex").unwrap();
        assert_eq!(o.provider, "cli");
        assert_eq!(o.cli, "codex");
        assert_eq!(o.endpoint, "");
        let o = provider_override(&ai, "openai").unwrap();
        assert_eq!(o.endpoint, "https://api.openai.com/v1");
        assert!(provider_override(&ai, "grok").is_err());
        assert!(provider_override(&ai, "cli:copilot").is_err());
        // `--provider xai` must not carry the OpenAI key to api.x.ai.
        let keyed = notataka_core::AiConfig {
            provider: "openai".into(),
            api_key: "sk-secret".into(),
            ..notataka_core::AiConfig::default()
        };
        assert_eq!(provider_override(&keyed, "xai").unwrap().api_key, "");
        assert_eq!(provider_override(&keyed, "ollama").unwrap().api_key, "");
        assert_eq!(
            provider_override(&keyed, "openai").unwrap().api_key,
            "sk-secret"
        );
    }

    #[test]
    fn usage_lists_cleanup_flags() {
        assert!(USAGE.contains("cleanup <note> [--provider <name>]"));
        assert!(USAGE.contains("cleanup --test"));
    }

    #[test]
    fn usage_lists_transcribe_and_cleanup() {
        assert!(USAGE.contains("transcribe <note>"));
        assert!(USAGE.contains("cleanup <note>"));
    }

    #[test]
    fn trash_subcommands_parse() {
        assert_eq!(
            parse_args(&["notataka", "trash"]),
            Some(Ok(Command::TrashList))
        );
        assert_eq!(
            parse_args(&["notataka", "trash", "list"]),
            Some(Ok(Command::TrashList))
        );
        assert_eq!(
            parse_args(&["notataka", "trash", "restore", "a.md"]),
            Some(Ok(Command::TrashRestore(PathBuf::from("a.md"))))
        );
        assert_eq!(
            parse_args(&["notataka", "trash", "empty"]),
            Some(Ok(Command::TrashEmpty))
        );
        assert_eq!(
            parse_args(&["notataka", "trash", "restore"]),
            Some(Err("usage"))
        );
        assert_eq!(
            parse_args(&["notataka", "trash", "what"]),
            Some(Err("usage"))
        );
        assert_eq!(
            parse_args(&["notataka", "trash", "list", "x"]),
            Some(Err("usage"))
        );
    }

    #[test]
    fn usage_lists_trash() {
        assert!(USAGE.contains("trash [list | restore <name> | empty]"));
    }

    #[test]
    fn trash_lines_are_name_title_and_age_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let a = dir.path().join("a.md");
        let b = dir.path().join("b.md");
        vault.write_atomic(&a, "# Alpha\n").unwrap();
        vault.write_atomic(&b, "# Beta\n").unwrap();
        vault.trash(&a).unwrap();
        notataka_core::set_trashed_at(
            &notataka_core::trash_dir(dir.path()).join("a.md"),
            std::time::SystemTime::now() - std::time::Duration::from_secs(7200),
        )
        .unwrap();
        vault.trash(&b).unwrap();
        let lines = trash_lines(&vault).unwrap();
        assert_eq!(lines, vec!["b.md\tBeta\tjust now", "a.md\tAlpha\t2h"]);
    }

    #[test]
    fn note_line_has_raw_third_column() {
        assert_eq!(
            format_note_line(Path::new("/v/a.md"), "Ramble 2026-09-26 14:30", true),
            "/v/a.md\tRamble 2026-09-26 14:30\traw"
        );
        assert_eq!(
            format_note_line(Path::new("/v/a.md"), "Grocery", false),
            "/v/a.md\tGrocery\t"
        );
    }

    #[test]
    fn tab_in_title_keeps_three_columns() {
        let line = format_note_line(Path::new("/v/a.md"), "Shop\tlist\rnow", true);
        assert_eq!(line, "/v/a.md\tShop list now\traw");
        assert_eq!(line.split('\t').count(), 3);
    }

    #[test]
    fn list_marks_raw_notes() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let raw = dir.path().join("r.md");
        std::fs::write(
            &raw,
            "# Ramble 2026-09-26 14:30\n\n## Transcript\n\nh\n\nwords",
        )
        .unwrap();
        let lines = list_lines(&vault).unwrap();
        assert_eq!(
            lines,
            vec![format!("{}\tRamble 2026-09-26 14:30\traw", raw.display())]
        );
    }

    #[test]
    fn capture_record_is_ramble() {
        assert_eq!(
            parse_gui_args(&["notataka", "capture", "--record"]),
            GuiAction::Ramble
        );
        assert_eq!(parse_gui_args(&["notataka", "capture"]), GuiAction::Capture);
    }

    #[test]
    fn no_args_is_the_gtk_app() {
        assert_eq!(parse_args(&["notataka"]), None);
    }

    #[test]
    fn capture_stays_gtk() {
        assert_eq!(parse_args(&["notataka", "capture"]), None);
    }

    #[test]
    fn panel_stays_gtk() {
        assert_eq!(parse_args(&["notataka", "panel"]), None);
    }

    #[test]
    fn list_is_a_cli_command() {
        assert_eq!(parse_args(&["notataka", "list"]), Some(Ok(Command::List)));
    }

    #[test]
    fn search_joins_the_query() {
        assert_eq!(
            parse_args(&["notataka", "search", "milk", "bread"]),
            Some(Ok(Command::Search("milk bread".into())))
        );
    }

    #[test]
    fn search_without_query_is_usage() {
        assert_eq!(parse_args(&["notataka", "search"]), Some(Err("usage")));
    }

    #[test]
    fn new_is_a_cli_command() {
        assert_eq!(
            parse_args(&["notataka", "new"]),
            Some(Ok(Command::New { folder: None }))
        );
    }

    #[test]
    fn folders_and_move_and_new_folder_parse() {
        assert_eq!(
            parse_args(&["notataka", "folders"]),
            Some(Ok(Command::Folders))
        );
        assert_eq!(
            parse_args(&["notataka", "folders", "x"]),
            Some(Err("usage"))
        );
        assert_eq!(
            parse_args(&["notataka", "move", "/v/a.md", "work"]),
            Some(Ok(Command::Move(
                PathBuf::from("/v/a.md"),
                Some("work".to_string())
            )))
        );
        assert_eq!(
            parse_args(&["notataka", "move", "/v/a.md", "/"]),
            Some(Ok(Command::Move(PathBuf::from("/v/a.md"), None)))
        );
        assert_eq!(
            parse_args(&["notataka", "move", "/v/a.md"]),
            Some(Err("usage"))
        );
        assert_eq!(
            parse_args(&["notataka", "new", "--folder", "work"]),
            Some(Ok(Command::New {
                folder: Some("work".to_string())
            }))
        );
        assert_eq!(
            parse_args(&["notataka", "new", "--folder"]),
            Some(Err("usage"))
        );
    }

    #[test]
    fn usage_lists_folders_move_and_new_folder() {
        assert!(USAGE.contains("new [--folder <name>]"));
        assert!(USAGE.contains("folders"));
        assert!(USAGE.contains("move <note> <folder|/>"));
    }

    #[test]
    fn new_note_in_folder_writes_there() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let path = new_note(&vault, Some("work")).unwrap();
        assert!(path.starts_with(dir.path().join("work")));
        assert!(path.exists());
    }

    #[test]
    fn formats_path_and_title() {
        assert_eq!(
            format_note_line(Path::new("/tmp/a.md"), "Grocery", false),
            "/tmp/a.md\tGrocery\t"
        );
    }

    #[test]
    fn list_lines_are_path_tab_title() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        vault
            .write_atomic(&dir.path().join("a.md"), "# Grocery\n")
            .unwrap();
        let lines = list_lines(&vault).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(
            lines[0],
            format_note_line(&dir.path().join("a.md"), "Grocery", false)
        );
    }

    #[test]
    fn search_lines_match_body() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        vault
            .write_atomic(&dir.path().join("a.md"), "# Grocery\nmilk")
            .unwrap();
        vault
            .write_atomic(&dir.path().join("b.md"), "# Other\nwater")
            .unwrap();
        let lines = search_lines(&vault, "milk").unwrap();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].ends_with("\tGrocery\t"));
    }

    #[test]
    fn new_note_writes_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let path = new_note(&vault, None).unwrap();
        assert!(path.starts_with(dir.path()));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    }

    #[test]
    fn recents_is_a_cli_command() {
        assert_eq!(
            parse_args(&["notataka", "recents"]),
            Some(Ok(Command::Recents))
        );
    }

    #[test]
    fn recents_with_extra_args_is_usage() {
        assert_eq!(
            parse_args(&["notataka", "recents", "x"]),
            Some(Err("usage"))
        );
    }

    #[test]
    fn parse_pins() {
        assert_eq!(parse_args(&["notataka", "pins"]), Some(Ok(Command::Pins)));
        assert_eq!(parse_args(&["notataka", "pins", "x"]), Some(Err("usage")));
    }

    #[test]
    fn recents_lines_are_newest_first_path_tab_title() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let a = dir.path().join("a.md");
        let b = dir.path().join("b.md");
        vault.write_atomic(&a, "# Alpha\n").unwrap();
        vault.write_atomic(&b, "# Beta\n").unwrap();
        let mut recents = Recents::default();
        recents.touch(&a);
        recents.touch(&b);
        let lines = recents_lines(&vault, &recents);
        assert_eq!(
            lines,
            vec![
                format_note_line(&b, "Beta", false),
                format_note_line(&a, "Alpha", false),
            ]
        );
    }

    #[test]
    fn recents_lines_empty_when_no_recents() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        assert!(recents_lines(&vault, &Recents::default()).is_empty());
    }

    #[test]
    fn recents_lines_skip_unreadable_paths() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let stay = dir.path().join("stay.md");
        let gone = dir.path().join("gone.md");
        vault.write_atomic(&stay, "# Stay\n").unwrap();
        let mut recents = Recents::default();
        recents.touch(&gone);
        recents.touch(&stay);
        let lines = recents_lines(&vault, &recents);
        assert_eq!(lines, vec![format_note_line(&stay, "Stay", false)]);
    }

    #[test]
    fn gui_panel_wins_over_a_path() {
        assert_eq!(
            parse_gui_args(&["notataka", "panel", "x.md"]),
            GuiAction::Panel
        );
    }

    #[test]
    fn gui_capture_wins_over_panel() {
        assert_eq!(
            parse_gui_args(&["notataka", "capture", "panel"]),
            GuiAction::Capture
        );
    }

    #[test]
    fn gui_md_path_opens_library() {
        assert_eq!(
            parse_gui_args(&["notataka", "/tmp/note.md"]),
            GuiAction::Library {
                open: Some(PathBuf::from("/tmp/note.md")),
            }
        );
    }

    #[test]
    fn gui_bare_library() {
        assert_eq!(
            parse_gui_args(&["notataka"]),
            GuiAction::Library { open: None }
        );
    }

    #[test]
    fn gui_extra_md_args_use_the_first() {
        assert_eq!(
            parse_gui_args(&["notataka", "one.md", "two.md"]),
            GuiAction::Library {
                open: Some(PathBuf::from("one.md")),
            }
        );
    }

    #[test]
    fn capture_record_stays_gtk_not_headless() {
        assert_eq!(parse_args(&["notataka", "capture", "--record"]), None);
    }

    #[test]
    fn gui_ramble() {
        assert_eq!(parse_gui_args(&["notataka", "ramble"]), GuiAction::Ramble);
    }

    #[test]
    fn gui_ramble_ignores_extra_tokens() {
        assert_eq!(
            parse_gui_args(&["notataka", "ramble", "extra"]),
            GuiAction::Ramble
        );
    }

    #[test]
    fn ramble_stays_gtk_not_headless() {
        assert_eq!(parse_args(&["notataka", "ramble"]), None);
        assert_eq!(parse_args(&["notataka", "ramble", "extra"]), None);
    }

    #[test]
    fn inbox_and_import_parse() {
        assert_eq!(parse_args(&["notataka", "inbox"]), Some(Ok(Command::Inbox)));
        assert_eq!(parse_args(&["notataka", "inbox", "x"]), Some(Err("usage")));
        assert_eq!(
            parse_args(&["notataka", "import", "/tmp/m.txt"]),
            Some(Ok(Command::Import(PathBuf::from("/tmp/m.txt"))))
        );
        assert_eq!(
            parse_args(&["notataka", "import", "--stdin"]),
            Some(Ok(Command::ImportStdin(None)))
        );
        assert_eq!(
            parse_args(&["notataka", "import", "--stdin", "shortcut"]),
            Some(Ok(Command::ImportStdin(Some("shortcut".into()))))
        );
        assert_eq!(parse_args(&["notataka", "import"]), Some(Err("usage")));
        assert_eq!(
            parse_args(&["notataka", "import", "a", "b"]),
            Some(Err("usage"))
        );
    }

    #[test]
    fn usage_lists_inbox_and_import() {
        assert!(USAGE.contains("notataka inbox "));
        assert!(USAGE.contains("import <file>"));
        assert!(USAGE.contains("import --stdin [name]"));
    }

    #[test]
    fn adopted_lines_are_path_tab_title() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let a = notataka_core::import_text(&vault, "Inbox", "m", "hello")
            .unwrap()
            .unwrap();
        let line = adopted_line(&a);
        let (path, title) = line.split_once('\t').unwrap();
        assert_eq!(Path::new(path), a.note);
        assert!(title.starts_with("Ramble "), "{title}");
    }

    #[test]
    fn help_version_and_mistyped_commands_never_open_a_window() {
        for word in ["help", "-h", "--help"] {
            assert_eq!(parse_args(&["notataka", word]), Some(Ok(Command::Help)));
        }
        for word in ["version", "-V", "--version"] {
            assert_eq!(parse_args(&["notataka", word]), Some(Ok(Command::Version)));
        }
        assert_eq!(parse_args(&["notataka", "paths"]), Some(Ok(Command::Paths)));
        for word in ["serach", "--dryrun", "-x"] {
            assert_eq!(
                parse_args(&["notataka", word]),
                Some(Err("usage")),
                "{word}"
            );
        }
        for word in ["typo-that-is-not-there.md", "no/such/file"] {
            assert_eq!(parse_args(&["notataka", word]), Some(Err("no such note")));
        }
    }

    #[test]
    fn window_words_and_real_files_still_reach_the_window() {
        for word in [
            "capture",
            "ramble",
            "panel",
            "--record",
            "--gapplication-service",
        ] {
            assert_eq!(parse_args(&["notataka", word]), None, "{word}");
        }
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("a.md");
        std::fs::write(&note, "x").unwrap();
        assert_eq!(parse_args(&["notataka", note.to_str().unwrap()]), None);
        assert_eq!(parse_args(&["notataka"]), None);
    }

    #[test]
    fn usage_names_every_command() {
        for word in [
            "list",
            "search",
            "new",
            "recents",
            "pins",
            "folders",
            "move",
            "trash",
            "transcribe",
            "cleanup",
            "inbox",
            "import",
            "capture",
            "ramble",
            "panel",
            "paths",
            "setup",
            "<note.md>",
            "--record",
        ] {
            assert!(USAGE.contains(word), "{word}");
        }
    }

    #[test]
    fn setup_takes_only_its_own_options() {
        assert_eq!(
            parse_args(&["notataka", "setup", "--dry-run"]),
            Some(Ok(Command::Setup(vec!["--dry-run".into()])))
        );
        assert_eq!(
            parse_args(&["notataka", "setup", "now"]),
            Some(Err("usage"))
        );
    }

    #[test]
    fn the_setup_script_is_found_beside_the_binary() {
        let prefix = tempfile::tempdir().unwrap();
        let exe = prefix.path().join("bin/notataka");
        assert_eq!(setup_script(&exe), None);
        let share = prefix.path().join("share/notataka");
        std::fs::create_dir_all(&share).unwrap();
        std::fs::write(share.join("setup.sh"), "").unwrap();
        assert_eq!(setup_script(&exe), Some(share.join("setup.sh")));
    }

    #[test]
    fn paths_lines_give_the_vault_and_the_inbox() {
        let config = notataka_core::Config {
            vault: PathBuf::from("/data/My Notes"),
            ..Default::default()
        };
        let lines = paths_lines(&config);
        assert_eq!(lines[0], "vault\t/data/My Notes");
        assert_eq!(lines[1], "inbox\t/data/My Notes/Inbox");
        assert!(lines[2].starts_with("config\t"));
    }
}
