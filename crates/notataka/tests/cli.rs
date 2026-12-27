//! The installed commands against a vault of their own: config, state and
//! notes all live in a temporary directory.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Vault {
    dir: tempfile::TempDir,
}

impl Vault {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config/notataka");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::create_dir_all(dir.path().join("vault")).unwrap();
        std::fs::write(
            config.join("config.toml"),
            format!("vault = {:?}\n", dir.path().join("vault")),
        )
        .unwrap();
        Self { dir }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("vault").canonicalize().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_notataka"));
        cmd.args(args)
            .env("HOME", self.dir.path())
            .env("XDG_CONFIG_HOME", self.dir.path().join("config"))
            .env("XDG_STATE_HOME", self.dir.path().join("state"))
            // Neither a window nor a notification may reach the desktop.
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .stdin(Stdio::null());
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// The command's lines, having succeeded.
    fn lines(&self, args: &[&str]) -> Vec<String> {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "notataka {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).unwrap();
        text.lines().map(str::to_string).collect()
    }
}

fn name(path: &Path) -> &str {
    path.file_name().unwrap().to_str().unwrap()
}

#[test]
fn a_note_is_made_listed_found_moved_trashed_and_restored() {
    let vault = Vault::new();
    std::fs::create_dir(vault.root().join("Work")).unwrap();

    let note = PathBuf::from(&vault.lines(&["new"])[0]);
    assert_eq!(note.parent().unwrap(), vault.root());
    std::fs::write(&note, "# Garden plan\n\nbeans and peas\n").unwrap();

    let listed = vault.lines(&["list"]);
    assert_eq!(listed, [format!("{}\tGarden plan\t", note.display())]);
    assert_eq!(vault.lines(&["search", "peas"]).len(), 1);
    assert!(vault.lines(&["search", "carrots"]).is_empty());
    assert!(vault.lines(&["folders"]).contains(&"Work".to_string()));

    let moved = PathBuf::from(&vault.lines(&["move", note.to_str().unwrap(), "Work"])[0]);
    assert_eq!(moved, vault.root().join("Work").join(name(&note)));
    assert!(!note.exists());
    assert!(vault.lines(&["recents"])[0].contains("Garden plan"));

    let trash = vault.root().join(".trash");
    notataka_core::Vault::open(vault.root())
        .unwrap()
        .trash(&moved)
        .unwrap();
    assert!(trash.is_dir() && !moved.exists());
    let row = &vault.lines(&["trash"])[0];
    let trashed = row.split('\t').next().unwrap();
    let back = PathBuf::from(&vault.lines(&["trash", "restore", trashed])[0]);
    assert_eq!(back, moved, "back in the folder it came from");
    assert!(moved.exists());
}

#[test]
fn text_from_a_pipe_becomes_a_note() {
    use std::io::Write;
    let vault = Vault::new();
    let mut child = vault
        .command(&["import", "--stdin", "memo"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"call the plumber\n").unwrap();
    drop(stdin);
    assert!(child.wait_with_output().unwrap().status.success());
    assert_eq!(vault.lines(&["search", "plumber"]).len(), 1);
}

#[test]
fn a_file_outside_the_vault_is_refused() {
    let vault = Vault::new();
    let outside = vault.dir.path().join("secret.md");
    std::fs::write(&outside, "mine").unwrap();
    let out = vault.run(&["move", outside.to_str().unwrap(), "Work"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not in the vault"));
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "mine");
}

#[test]
fn paths_does_not_create_the_vault() {
    let vault = Vault::new();
    std::fs::remove_dir(vault.dir.path().join("vault")).unwrap();
    let lines = vault.lines(&["paths"]);
    assert!(lines[0].starts_with("vault\t"));
    assert!(!vault.dir.path().join("vault").exists());
}

#[test]
fn notes_are_exported_and_a_bad_folder_is_refused() {
    let vault = Vault::new();
    let out = vault.dir.path().join("obsidian");
    std::fs::create_dir(&out).unwrap();
    let out = out.to_str().unwrap();
    std::fs::write(vault.root().join("a.md"), "# Garden\n").unwrap();
    std::fs::write(vault.root().join("b.md"), "# Peas\n").unwrap();
    let a = vault.root().join("a.md");
    let rows = vault.lines(&["export", "obsidian", out, a.to_str().unwrap()]);
    assert_eq!(rows, [format!("{}\t{out}/Garden.md", a.display())]);
    assert_eq!(vault.lines(&["export", "obsidian", out]).len(), 2);

    let root = vault.root();
    for bad in ["/nonexistent/folder", root.to_str().unwrap()] {
        let run = vault.run(&["export", "obsidian", bad]);
        assert_eq!(run.status.code(), Some(1), "{bad}");
        assert!(run.stdout.is_empty());
    }
    assert_eq!(vault.lines(&["list"]).len(), 2, "no copies in the vault");
}
