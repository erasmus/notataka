//! **Export to Obsidian…** in the Menu: pick a folder, copy, say how it went.

use std::path::{Path, PathBuf};

use gtk4::prelude::*;
use gtk4::{gio, glib};
use notataka_core::{ExportReport, Vault};

use crate::library_view::LibraryView;

/// Export the selection, or every note when nothing is selected.
pub fn run(window: &gtk4::ApplicationWindow, library: &LibraryView, root: PathBuf) {
    let selection = library.selection_for_export();
    let dialog = gtk4::FileDialog::builder()
        .title(dialog_title(selection.as_deref().map(<[_]>::len)))
        .accept_label("Export")
        .modal(true)
        .build();
    let weak = library.downgrade();
    let window = window.clone();
    glib::spawn_future_local(async move {
        let picked = dialog.select_folder_future(Some(&window)).await;
        drop(window);
        // Cancelled, or a place that is not a folder on this machine.
        let Some(dir) = picked.ok().and_then(|file| file.path()) else {
            return;
        };
        let (message, ok) = gio::spawn_blocking(move || match export(&root, selection, &dir) {
            Ok(report) => (notataka_core::export_message(&report, &dir), true),
            Err(err) => (format!("Could not export: {err}"), false),
        })
        .await
        .unwrap_or_else(|_| ("Could not export".to_string(), false));
        if let Some(library) = weak.upgrade() {
            library.say_exported(&message, ok);
        }
    });
}

fn dialog_title(selected: Option<usize>) -> String {
    match selected {
        None => "Export all notes to Obsidian".to_string(),
        Some(1) => "Export 1 note to Obsidian".to_string(),
        Some(n) => format!("Export {n} notes to Obsidian"),
    }
}

/// `only`: these notes, else all of them.
fn export(root: &Path, only: Option<Vec<PathBuf>>, dir: &Path) -> std::io::Result<ExportReport> {
    let vault = Vault::open(root)?;
    let mut notes = vault.list()?;
    if let Some(only) = only {
        notes.retain(|n| only.contains(&n.path));
    }
    notataka_core::export_obsidian(&vault, &notes, dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_selected_notes_are_exported() {
        let dir = tempfile::tempdir().unwrap();
        let (root, out) = (dir.path().join("vault"), dir.path().join("out"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        for name in ["a", "b"] {
            std::fs::write(root.join(format!("{name}.md")), format!("# {name}\n")).unwrap();
        }
        let some = export(&root, Some(vec![root.join("a.md")]), &out).unwrap();
        assert_eq!(some.exported.len(), 1);
        assert!(!out.join("b.md").exists());
        assert_eq!(export(&root, None, &out).unwrap().exported.len(), 2);
    }
}
