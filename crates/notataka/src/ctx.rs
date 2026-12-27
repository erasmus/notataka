use std::path::PathBuf;

use notataka_core::{paths, Config, Recents, Vault};

pub struct Ctx {
    pub vault: Vault,
    pub recents: Recents,
    pub ai: notataka_core::AiConfig,
    pub inbox: notataka_core::InboxConfig,
    /// What was skipped in `config.toml` when this was loaded.
    pub config_problems: Vec<String>,
    recents_path: PathBuf,
}

impl Ctx {
    pub fn load() -> std::io::Result<Self> {
        let config = Config::load();
        let vault = Vault::open(&config.vault)?;
        if let Err(err) = notataka_core::purge_trash(
            vault.root(),
            notataka_core::TRASH_RETENTION,
            std::time::SystemTime::now(),
        ) {
            eprintln!("notataka: trash purge failed: {err}");
        }
        let inbox_dir = notataka_core::inbox_dir(vault.root(), &config.inbox);
        if let Err(err) = std::fs::create_dir_all(&inbox_dir) {
            eprintln!("notataka: could not create {}: {err}", inbox_dir.display());
        }
        if let Err(err) = notataka_core::prune_inbox_done(
            vault.root(),
            notataka_core::TRASH_RETENTION,
            std::time::SystemTime::now(),
        ) {
            eprintln!("notataka: inbox prune failed: {err}");
        }

        let recents_path = paths::recents_path();
        let recents = Recents::load(&recents_path);
        Ok(Self {
            vault,
            recents,
            recents_path,
            ai: config.ai,
            inbox: config.inbox,
            config_problems: config.problems,
        })
    }

    /// Applies `change` to the recents and saves them. The list is re-read
    /// first: a CLI `notataka new`, `transcribe`, or `trash restore` may have saved
    /// it since this process loaded it, and writing the stale copy back would
    /// drop that entry.
    pub fn update_recents(&mut self, change: impl FnOnce(&mut Recents)) {
        self.recents = Recents::load_keeping_missing(&self.recents_path);
        change(&mut self.recents);
        self.persist_recents();
    }

    fn persist_recents(&self) {
        if let Err(err) = self.recents.save(&self.recents_path) {
            eprintln!("notataka: recents save failed: {err}");
        }
    }

    /// Re-read `[ai]` after the preferences window saved it. A cleanup already
    /// running keeps the config it was started with.
    pub fn reload_ai(&mut self) {
        self.ai = Config::load().ai;
    }

    /// Remember the consent for the configured provider and host in the config file.
    pub fn set_confirmed_remote(&mut self) {
        self.ai.confirmed_remote = true;
        if let Err(err) =
            notataka_core::write_confirmed_remote(&paths::config_path(), &self.ai.consent_target())
        {
            eprintln!("notataka: could not write config: {err}");
        }
    }

    pub fn reload_recents(&mut self) {
        self.recents = Recents::load(&self.recents_path);
    }
}

#[cfg(test)]
impl Ctx {
    pub fn for_tests(vault_root: &std::path::Path, recents_path: &std::path::Path) -> Self {
        let config = Config::default();
        Self {
            vault: Vault::open(vault_root).expect("vault"),
            recents: Recents::load(recents_path),
            recents_path: recents_path.to_path_buf(),
            ai: config.ai,
            inbox: config.inbox,
            config_problems: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_another_process_saved_survives_this_ones_update() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("recents.json");
        let gui_note = dir.path().join("gui.md");
        let cli_note = dir.path().join("cli.md");
        std::fs::write(&gui_note, "g").unwrap();
        std::fs::write(&cli_note, "c").unwrap();
        let mut gui = Ctx::for_tests(dir.path(), &store);
        // A CLI `notataka new` loads, touches, and saves its own copy.
        let mut cli = Recents::load(&store);
        cli.touch(&cli_note);
        cli.save(&store).unwrap();
        gui.update_recents(|r| r.touch(&gui_note));
        let on_disk: Vec<_> = Recents::load(&store).iter().cloned().collect();
        assert_eq!(on_disk, vec![gui_note, cli_note]);
    }
}
