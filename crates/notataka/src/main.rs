mod busy;
mod capture;
mod chip_layout;
mod cleanup;
mod cli;
mod ctx;
mod editor;
mod export;
mod find;
mod fold_line;
#[cfg(test)]
mod gtk_test;
mod hint_bar;
mod icons;
mod inbox;
mod jobs;
mod keys;
mod library_view;
mod md_style;
mod menu;
mod move_popover;
mod note_ops;
mod note_view;
mod panel;
mod pill;
mod pixel_loader;
mod prefs;
mod preview;
mod provider_popover;
mod ramble;
mod ramble_window;
mod save_status;
mod theme_apply;
mod trash;
mod window;

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::Application;

use crate::ctx::Ctx;

fn main() {
    // Before anything else: a theme switch signals every notataka process.
    notataka_core::ignore_theme_signal();
    let args: Vec<String> = std::env::args().collect();
    match cli::parse_args(&args) {
        Some(Ok(cmd)) => std::process::exit(cli::run(cmd)),
        Some(Err("usage")) => {
            eprintln!("{}", cli::USAGE);
            std::process::exit(2);
        }
        Some(Err(problem)) => {
            let what = args.get(1).map(String::as_str).unwrap_or_default();
            eprintln!("notataka: {problem}: {what}");
            std::process::exit(1);
        }
        None => {}
    }

    let app = Application::builder()
        .application_id("io.github.erasmus.notataka")
        .flags(gtk4::gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    // The window icon on X11 and in GTK's own dialogs; Wayland compositors
    // take it from the desktop file matched by the app id. Only after
    // startup: GTK is not initialised before that and the call panics.
    app.connect_startup(|_| {
        gtk4::Window::set_default_icon_name("io.github.erasmus.notataka");
        crate::icons::register();
    });

    // One Ctx (vault + recents) for the life of the process. Loading it per
    // command line gave each window its own recents list, and the last
    // window to autosave clobbered the others' entries on disk.
    let shared: Rc<OnceCell<Rc<RefCell<Ctx>>>> = Rc::new(OnceCell::new());
    app.connect_command_line(move |app, cmdline| {
        if shared.get().is_none() {
            match Ctx::load() {
                Ok(ctx) => {
                    // Before this process starts any job of its own.
                    match notataka_core::recover_orphan_markers(&ctx.vault) {
                        Ok(notes) if !notes.is_empty() => eprintln!(
                            "notataka: {} note(s) were left at Transcribing…; marked for retry",
                            notes.len()
                        ),
                        Ok(_) => {}
                        Err(err) => eprintln!("notataka: orphan transcript scan failed: {err}"),
                    }
                    // A Notataka that died mid-ramble left the microphone unmuted.
                    if notataka_core::remute_mic_after_crash() {
                        eprintln!(
                            "notataka: muted the microphone again after an interrupted ramble"
                        );
                    }
                    // A setting that was skipped must not go unnoticed.
                    if let Some(message) = config_problem_message(&ctx.config_problems) {
                        crate::ramble::announce(&message);
                    }
                    let _ = shared.set(Rc::new(RefCell::new(ctx)));
                }
                Err(err) => {
                    eprintln!("notataka: {err}");
                    return 1.into();
                }
            }
        }
        let ctx = shared.get().expect("ctx initialised above").clone();
        // The arguments come from the process that was started, which may
        // not be this one: a relative path is relative to *its* directory.
        let cwd = cmdline.cwd();
        let args: Vec<String> = cmdline
            .arguments()
            .iter()
            .filter_map(|a| a.to_str().map(str::to_string))
            .map(|arg| resolve_against(cwd.as_deref(), arg))
            .collect();
        match cli::parse_gui_args(&args) {
            cli::GuiAction::Capture => capture::present(app, ctx),
            cli::GuiAction::Ramble => ramble::handle(app, ctx),
            cli::GuiAction::Panel => panel::present(app, ctx),
            cli::GuiAction::Library { open: None } => window::present(app, ctx),
            cli::GuiAction::Library { open: Some(path) } => {
                window::present_path(app, ctx, Some(&path))
            }
        }
        0.into()
    });

    app.connect_startup(|app| {
        #[cfg(unix)]
        {
            const SIGUSR1: i32 = 10;
            let app_weak = app.downgrade();
            glib_unix::unix_signal_add_local(SIGUSR1, move || {
                if let Some(app) = app_weak.upgrade() {
                    theme_apply::reload_all(&app);
                }
                glib::ControlFlow::Continue
            });
        }
    });

    app.run();
}

/// `arg` as an absolute path when it names a file relative to `cwd`, the
/// directory `notataka` was started from; anything else is returned unchanged.
fn resolve_against(cwd: Option<&std::path::Path>, arg: String) -> String {
    let Some(cwd) = cwd else {
        return arg;
    };
    if arg.starts_with('-') || std::path::Path::new(&arg).is_absolute() {
        return arg;
    }
    let joined = cwd.join(&arg);
    if joined.is_file() {
        joined.to_string_lossy().into_owned()
    } else {
        arg
    }
}

/// One notification for everything that was wrong in `config.toml`.
fn config_problem_message(problems: &[String]) -> Option<String> {
    let first = problems.first()?;
    Some(match problems.len() {
        1 => format!("config.toml: {first}"),
        n => format!(
            "config.toml: {first} (and {} more; run notataka in a terminal to see all)",
            n - 1
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::{config_problem_message, resolve_against};

    #[test]
    fn a_relative_note_path_is_resolved_where_notataka_was_started() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("notes")).unwrap();
        let note = dir.path().join("notes").join("a.md");
        std::fs::write(&note, "x").unwrap();
        let cwd = Some(dir.path());
        assert_eq!(
            resolve_against(cwd, "notes/a.md".into()),
            note.to_string_lossy()
        );
        // Subcommands, flags, missing files and absolute paths pass through.
        for arg in ["capture", "--record", "notes/missing.md", "/etc/hostname"] {
            assert_eq!(resolve_against(cwd, arg.into()), arg);
        }
        assert_eq!(resolve_against(None, "notes/a.md".into()), "notes/a.md");
    }

    #[test]
    fn config_problems_become_one_message() {
        assert_eq!(config_problem_message(&[]), None);
        assert_eq!(
            config_problem_message(&["[editor] max_width is ignored: x".into()]).unwrap(),
            "config.toml: [editor] max_width is ignored: x"
        );
        let two = config_problem_message(&["a".into(), "b".into()]).unwrap();
        assert!(two.starts_with("config.toml: a (and 1 more"), "{two}");
    }
}
