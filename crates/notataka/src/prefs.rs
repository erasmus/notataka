//! Ctrl+,: vault, cleanup provider, model, endpoint, key, auto-clean, the
//! instruction, and a Test button. Writes `config.toml` through
//! `notataka_core::write_ai_settings` and `instruction.md`, and reloads `Ctx.ai`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, Box, Button, DropDown, Entry, Grid, Label, Orientation, PasswordEntry,
    Switch, Window,
};
use notataka_core::{AiConfig, AiSettings, CliPreset, Provider};

const CHOICES: [(Provider, Option<CliPreset>); 9] = [
    (Provider::Ollama, None),
    (Provider::Cli, Some(CliPreset::Claude)),
    (Provider::Cli, Some(CliPreset::Codex)),
    (Provider::Cli, Some(CliPreset::Gemini)),
    (Provider::OpenAi, None),
    (Provider::Anthropic, None),
    (Provider::XAi, None),
    (Provider::OpenRouter, None),
    (Provider::Custom, None),
];

/// Index into the dropdown; `None` when the config is a cli provider with a
/// custom command or an unknown preset, which gets its own extra entry.
fn choice_index(ai: &AiConfig) -> Option<u32> {
    let kind = ai.kind();
    let cli = if kind == Provider::Cli {
        ai.cli_preset()
    } else {
        None
    };
    if kind == Provider::Cli && (!ai.command.is_empty() || cli.is_none()) {
        return None;
    }
    CHOICES
        .iter()
        .position(|(p, c)| *p == kind && *c == cli)
        .map(|i| i as u32)
}

const CUSTOM_COMMAND_LABEL: &str = "Command line agent (custom command)";

fn needs_key(p: Provider) -> bool {
    matches!(
        p,
        Provider::OpenAi
            | Provider::Anthropic
            | Provider::XAi
            | Provider::OpenRouter
            | Provider::Custom
    )
}

pub fn open(
    app: &Application,
    parent: &impl IsA<Window>,
    ctx: Rc<RefCell<crate::ctx::Ctx>>,
    on_saved: impl Fn() + 'static,
) {
    // One Preferences window: two would overwrite each other's settings.
    if let Some(open) = app
        .windows()
        .into_iter()
        .find(|w| w.title().is_some_and(|t| t == PREFS_TITLE))
    {
        open.present();
        return;
    }
    build(app, parent, ctx, on_saved).present();
}

fn build(
    app: &Application,
    parent: &impl IsA<Window>,
    ctx: Rc<RefCell<crate::ctx::Ctx>>,
    on_saved: impl Fn() + 'static,
) -> Window {
    let on_saved: Rc<dyn Fn()> = Rc::new(on_saved);
    let ai = ctx.borrow().ai.clone();
    let vault_now = notataka_core::Config::load().vault;
    // What this process has open, which is not the config's vault if it was
    // changed earlier in this run.
    let vault_in_use = ctx.borrow().vault.root().to_path_buf();

    let window = Window::builder()
        .application(app)
        .transient_for(parent)
        .title(PREFS_TITLE)
        .default_width(520)
        .resizable(false)
        .build();
    // Esc closes, as in every other Notataka window; nothing is saved.
    let keys = gtk4::EventControllerKey::new();
    keys.connect_key_pressed({
        // Weak, here and below: the window holds these closures.
        let window = window.downgrade();
        move |_, key, _, _| {
            if key == gtk4::gdk::Key::Escape {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
                return gtk4::glib::Propagation::Stop;
            }
            gtk4::glib::Propagation::Proceed
        }
    });
    window.add_controller(keys);
    window.add_css_class("notataka-prefs");
    crate::theme_apply::apply(&window, &notataka_core::ThemeColors::load());

    let grid = Grid::builder()
        .row_spacing(10)
        .column_spacing(12)
        .margin_start(20)
        .margin_end(20)
        .margin_top(16)
        .margin_bottom(16)
        .build();
    let mut row = 0;
    let label = |text: &str| {
        Label::builder()
            .label(text)
            .halign(Align::End)
            .xalign(1.0)
            .css_classes(["notataka-meta"])
            .build()
    };

    let vault_entry = Entry::builder()
        .text(vault_now.to_string_lossy().as_ref())
        .hexpand(true)
        .build();
    let browse = Button::with_label("Browse\u{2026}");
    let vault_row = Box::new(Orientation::Horizontal, 6);
    vault_row.append(&vault_entry);
    vault_row.append(&browse);
    grid.attach(&label("Vault folder"), 0, row, 1, 1);
    grid.attach(&vault_row, 1, row, 1, 1);
    row += 1;
    // The running app keeps the vault it opened: say so the moment
    // the folder is changed, not after the window has closed.
    let vault_note = Label::builder()
        .label(VAULT_RESTART_NOTE)
        .xalign(1.0)
        .max_width_chars(48)
        .wrap(true)
        .visible(vault_now != vault_in_use)
        .css_classes(["notataka-meta"])
        .build();
    // Across both columns: in the narrow field column it took five lines.
    grid.attach(&vault_note, 0, row, 2, 1);
    row += 1;
    vault_entry.connect_changed({
        let vault_note = vault_note.clone();
        let vault_in_use = vault_in_use.clone();
        move |entry| vault_note.set_visible(vault_changed(&entry.text(), &vault_in_use))
    });

    let mut labels: Vec<&'static str> = CHOICES.iter().map(|(p, c)| p.label(*c)).collect();
    let custom_command = choice_index(&ai).is_none();
    if custom_command {
        labels.push(CUSTOM_COMMAND_LABEL);
    }
    let custom_index = CHOICES.len() as u32;
    let provider = DropDown::from_strings(&labels);
    provider.set_selected(choice_index(&ai).unwrap_or(custom_index));
    grid.attach(&label("Cleanup provider"), 0, row, 1, 1);
    grid.attach(&provider, 1, row, 1, 1);
    row += 1;

    let model = Entry::builder()
        .text(&ai.model)
        .placeholder_text("Leave empty for the provider's default")
        .hexpand(true)
        .build();
    grid.attach(&label("Model"), 0, row, 1, 1);
    grid.attach(&model, 1, row, 1, 1);
    row += 1;

    let endpoint_label = label("Endpoint");
    let endpoint = Entry::builder()
        .text(&ai.endpoint)
        .placeholder_text("https://host/v1")
        .hexpand(true)
        .build();
    grid.attach(&endpoint_label, 0, row, 1, 1);
    grid.attach(&endpoint, 1, row, 1, 1);
    row += 1;

    let key_label = label("API key");
    let key = PasswordEntry::builder()
        .text(&ai.api_key)
        .show_peek_icon(true)
        .hexpand(true)
        .build();
    grid.attach(&key_label, 0, row, 1, 1);
    grid.attach(&key, 1, row, 1, 1);
    row += 1;

    let auto = Switch::builder()
        .active(ai.auto)
        .halign(Align::Start)
        .build();
    grid.attach(
        &label("Clean up automatically after every transcript"),
        0,
        row,
        1,
        1,
    );
    grid.attach(&auto, 1, row, 1, 1);
    row += 1;

    let instruction_buf = gtk4::TextBuffer::new(None);
    instruction_buf.set_text(&notataka_core::load_instruction());
    let instruction_view = gtk4::TextView::builder()
        .buffer(&instruction_buf)
        .wrap_mode(gtk4::WrapMode::WordChar)
        .monospace(true)
        .top_margin(6)
        .bottom_margin(6)
        .left_margin(6)
        .right_margin(6)
        .build();
    let instruction_scroll = gtk4::ScrolledWindow::builder()
        .child(&instruction_view)
        .min_content_height(180)
        .hexpand(true)
        .build();
    let instruction_label = label("Instruction");
    instruction_label.set_valign(Align::Start);
    grid.attach(&instruction_label, 0, row, 1, 1);
    grid.attach(&instruction_scroll, 1, row, 1, 1);
    row += 1;
    let reset = Button::with_label("Reset to default");
    reset.set_halign(Align::Start);
    grid.attach(&reset, 1, row, 1, 1);
    row += 1;
    let instruction_text = {
        let buf = instruction_buf.clone();
        move || {
            buf.text(&buf.start_iter(), &buf.end_iter(), false)
                .to_string()
        }
    };

    let test = Button::with_label("Test");
    let result = Label::builder()
        .css_classes(["notataka-meta"])
        .xalign(0.0)
        .hexpand(true)
        // The whole reason, on as many lines as it needs.
        .wrap(true)
        .wrap_mode(gtk4::pango::WrapMode::WordChar)
        .max_width_chars(40)
        .selectable(true)
        .build();
    let test_row = Box::new(Orientation::Horizontal, 8);
    test_row.append(&test);
    test_row.append(&result);
    grid.attach(&test_row, 1, row, 1, 1);
    row += 1;

    // Only the box: Save deletes the file when the text is the default, and
    // Cancel keeps the user's instruction.
    reset.connect_clicked({
        let buf = instruction_buf.clone();
        move |_| buf.set_text(notataka_core::DEFAULT_INSTRUCTION)
    });

    let cancel = Button::with_label("Cancel");
    let save = Button::with_label("Save");
    save.add_css_class("suggested-action");
    let buttons = Box::new(Orientation::Horizontal, 8);
    buttons.set_halign(Align::End);
    buttons.append(&cancel);
    buttons.append(&save);
    grid.attach(&buttons, 0, row, 2, 1);

    window.set_child(Some(&grid));

    // Show endpoint and key only where they mean something.
    let update_visibility = {
        let endpoint = endpoint.clone();
        let endpoint_label = endpoint_label.clone();
        let key = key.clone();
        let key_label = key_label.clone();
        move |idx: u32| {
            let p = CHOICES
                .get(idx as usize)
                .map(|(p, _)| *p)
                .unwrap_or(Provider::Cli);
            let custom = p == Provider::Custom;
            endpoint.set_visible(custom);
            endpoint_label.set_visible(custom);
            let k = needs_key(p);
            key.set_visible(k);
            key_label.set_visible(k);
        }
    };
    update_visibility(provider.selected());
    provider.connect_selected_notify({
        let key = key.clone();
        let original_index = provider.selected();
        let original_key = ai.api_key.clone();
        move |d| {
            update_visibility(d.selected());
            // The key belongs to the provider it was saved for: another
            // provider starts with an empty field, so Test or Save cannot
            // send the old key to a new host.
            key.set_text(&key_for_choice(d.selected(), original_index, &original_key));
        }
    });

    // Everything the dialog knows, as an AiConfig for Test and as settings for Save.
    let collect = {
        let provider = provider.clone();
        let model = model.clone();
        let endpoint = endpoint.clone();
        let key = key.clone();
        let auto = auto.clone();
        let original = ai.clone();
        move || -> AiSettings {
            let idx = provider.selected() as usize;
            let (p, c) = CHOICES
                .get(idx)
                .copied()
                .unwrap_or((Provider::Cli, original.cli_preset()));
            let same_provider = p == original.kind() && c == original.cli_preset();
            let preset = p.preset_endpoint().unwrap_or_default();
            let endpoint_text = if p == Provider::Custom {
                endpoint.text().trim().to_string()
            } else if same_provider && !original.endpoint.is_empty() && original.endpoint != preset
            {
                // An explicit override in the file (a proxy, say) always wins.
                original.endpoint.clone()
            } else {
                preset.to_string()
            };
            let cli_name = if idx >= CHOICES.len() {
                original.cli.clone()
            } else {
                c.map(|c| c.name().to_string()).unwrap_or_default()
            };
            let mut settings = AiSettings {
                provider: p.name().to_string(),
                cli: cli_name,
                model: model.text().trim().to_string(),
                endpoint: endpoint_text,
                api_key: if needs_key(p) {
                    key.text().to_string()
                } else {
                    String::new()
                },
                auto: auto.is_active(),
                confirmed_remote: false,
            };
            settings.confirmed_remote = consent_carries_over(&original, &settings);
            settings
        }
    };

    browse.connect_clicked({
        let window = window.downgrade();
        let vault_entry = vault_entry.clone();
        move |_| {
            let window = window.upgrade();
            let dialog = gtk4::FileDialog::builder().title("Vault folder").build();
            let vault_entry = vault_entry.clone();
            dialog.select_folder(window.as_ref(), gtk4::gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        vault_entry.set_text(&path.to_string_lossy());
                    }
                }
            });
        }
    });

    test.connect_clicked({
        let collect = collect.clone();
        let result = result.clone();
        let original_for_test = ai.clone();
        let instruction_text = instruction_text.clone();
        move |test| {
            let settings = collect();
            // What is in the box, saved or not; blank means the default.
            let typed = instruction_text();
            let instruction = if typed.trim().is_empty() {
                notataka_core::DEFAULT_INSTRUCTION.to_string()
            } else {
                typed
            };
            let mut ai = ai_from_settings(&settings);
            if settings.provider == "cli" && settings.cli == original_for_test.cli {
                // The configured custom command, when there is one, is what gets tested.
                ai.command = original_for_test.command.clone();
            }
            result.set_text("Testing\u{2026}");
            test.set_sensitive(false);
            let (tx, rx) = mpsc::channel::<Result<(String, Duration), String>>();
            std::thread::spawn(move || {
                let started = Instant::now();
                let outcome =
                    notataka_core::complete(&ai, &instruction, notataka_core::test_transcript())
                        .and_then(|raw| notataka_core::parse_reply(&raw).map(|_| ()))
                        .map_err(|e| e.to_string());
                let name = if ai.model.trim().is_empty() {
                    ai.describe()
                } else {
                    ai.model.trim().to_string()
                };
                let _ = tx.send(outcome.map(|_| (name, started.elapsed())));
            });
            let result = result.clone();
            let test = test.clone();
            glib::timeout_add_local(Duration::from_millis(100), move || match rx.try_recv() {
                Ok(Ok((name, took))) => {
                    result.set_text(&format!(
                        "OK \u{b7} {name} \u{b7} {:.1} s",
                        took.as_secs_f64()
                    ));
                    test.set_sensitive(true);
                    glib::ControlFlow::Break
                }
                Ok(Err(err)) => {
                    result.set_text(&err);
                    test.set_sensitive(true);
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    result.set_text("The test stopped before it had an answer");
                    test.set_sensitive(true);
                    glib::ControlFlow::Break
                }
            });
        }
    });

    cancel.connect_clicked({
        let window = window.downgrade();
        move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });

    save.connect_clicked({
        let window = window.downgrade();
        let vault_entry = vault_entry.clone();
        let result = result.clone();
        let on_saved = on_saved.clone();
        move |_| {
            if let Err(err) = notataka_core::save_instruction_to(
                &notataka_core::instruction_path(),
                &instruction_text(),
            ) {
                result.set_text(&format!("Could not save the instruction: {err}"));
                return;
            }
            let settings = collect();
            let vault = vault_entry.text().trim().to_string();
            let vault_arg = if vault.is_empty() {
                None
            } else {
                Some(vault.as_str())
            };
            match notataka_core::write_ai_settings(
                &notataka_core::paths::config_path(),
                vault_arg,
                &settings,
            ) {
                Ok(()) => {
                    if vault_changed(&vault, &vault_in_use) {
                        crate::ramble::announce(VAULT_RESTART_NOTE);
                    }
                    on_saved();
                    if let Some(window) = window.upgrade() {
                        window.close();
                    }
                }
                Err(err) => result.set_text(&format!("Could not save: {err}")),
            }
        }
    });

    window
}

const PREFS_TITLE: &str = "Notataka Preferences";

const VAULT_RESTART_NOTE: &str =
    "The new vault is used the next time Notataka starts: close its windows and open it again.";

/// Whether the vault field names another folder than the one in use. An
/// empty field keeps the current vault.
fn vault_changed(entry: &str, current: &std::path::Path) -> bool {
    let entry = entry.trim();
    !entry.is_empty() && notataka_core::paths::expand_tilde(entry) != current
}

/// What the key field shows after the provider dropdown moved to `selected`:
/// the saved key on the saved provider, nothing on any other.
fn key_for_choice(selected: u32, original: u32, original_key: &str) -> String {
    if selected == original {
        original_key.to_string()
    } else {
        String::new()
    }
}

/// "Don't ask again" stays only while the provider and host stay the same.
fn consent_carries_over(original: &AiConfig, settings: &AiSettings) -> bool {
    let mut next = ai_from_settings(settings);
    if settings.provider == "cli" && settings.cli == original.cli {
        // The custom command stays in the file, so it is still what runs.
        next.command = original.command.clone();
    }
    original.confirmed_remote && next.consent_target() == original.consent_target()
}

fn ai_from_settings(s: &AiSettings) -> AiConfig {
    AiConfig {
        endpoint: s.endpoint.clone(),
        model: s.model.clone(),
        api_key: s.api_key.clone(),
        auto: s.auto,
        provider: s.provider.clone(),
        cli: s.cli.clone(),
        command: Vec::new(),
        confirmed_remote: s.confirmed_remote,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_field_empties_on_another_provider() {
        assert_eq!(key_for_choice(4, 4, "sk-secret"), "sk-secret");
        assert_eq!(key_for_choice(5, 4, "sk-secret"), "");
        assert_eq!(key_for_choice(0, 4, "sk-secret"), "");
    }

    #[test]
    fn consent_follows_the_provider_and_host() {
        let original = AiConfig {
            provider: "custom".into(),
            endpoint: "https://llm.example.net/v1".into(),
            confirmed_remote: true,
            ..AiConfig::default()
        };
        let mut same = AiSettings::from(&original);
        same.model = "other-model".into();
        assert!(consent_carries_over(&original, &same));
        let mut moved = AiSettings::from(&original);
        moved.endpoint = "https://elsewhere.example.org/v1".into();
        assert!(!consent_carries_over(&original, &moved));
        let mut other = AiSettings::from(&original);
        other.provider = "xai".into();
        other.endpoint = "https://api.x.ai/v1".into();
        assert!(!consent_carries_over(&original, &other));
        let never = AiConfig {
            confirmed_remote: false,
            ..original.clone()
        };
        assert!(!consent_carries_over(&never, &same));
    }

    #[test]
    fn vault_changed_compares_the_expanded_path() {
        let current = std::path::Path::new("/data/Notes");
        assert!(!vault_changed("/data/Notes", current));
        assert!(!vault_changed("  /data/Notes ", current));
        assert!(!vault_changed("", current));
        assert!(vault_changed("/data/Other", current));
        let home = notataka_core::paths::expand_tilde("~/Notes");
        assert!(!vault_changed("~/Notes", &home));
    }

    /// The active window can be the new Preferences window itself by the time
    /// it is asked for, so the main window is named.
    #[test]
    fn preferences_belong_to_the_window_they_were_opened_from() {
        crate::gtk_test::with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            let ctx = crate::ctx::Ctx::for_tests(dir.path(), &dir.path().join("recents.json"));
            let app = crate::gtk_test::app();
            let main = gtk4::ApplicationWindow::new(&app);
            let prefs = build(&app, &main, Rc::new(RefCell::new(ctx)), || {});
            assert_eq!(prefs.transient_for().as_ref(), Some(main.upcast_ref()));
            prefs.destroy();
            main.destroy();
        });
    }
}
