//! Trash, restore, and move for a set of notes. Recents and pins follow.
//! Shared by the Note view and the Library.

use std::path::{Path, PathBuf};

use crate::ctx::Ctx;

/// Notes a job is still recording, transcribing, or cleaning up.
pub fn busy_among(ctx: &Ctx, paths: &[PathBuf], cleaning: Option<&Path>) -> Vec<PathBuf> {
    paths
        .iter()
        .filter(|p| {
            crate::busy::is_busy(p)
                || cleaning == Some(p.as_path())
                || ctx
                    .vault
                    .read(p)
                    .unwrap_or_default()
                    .contains(notataka_core::TRANSCRIBING_MARKER)
        })
        .cloned()
        .collect()
}

/// A note that went to the trash: where it was, and where it lies now.
#[derive(Debug, Clone)]
pub struct Trashed {
    pub from: PathBuf,
    pub slot: PathBuf,
    /// Its place among the pins, if it was pinned.
    pin: Option<usize>,
}

/// Move every existing note in `paths` to the trash. Returns the ones that went.
pub fn trash_notes(ctx: &mut Ctx, pins_file: &Path, paths: &[PathBuf]) -> Vec<Trashed> {
    let mut went = Vec::new();
    let mut pins = notataka_core::Pins::load_unchecked(pins_file);
    let places = pins.clone();
    for p in paths {
        if !p.exists() {
            continue;
        }
        match ctx.vault.trash(p) {
            Ok(slot) => went.push(Trashed {
                from: p.clone(),
                slot,
                pin: places.paths().iter().position(|pinned| pinned == p),
            }),
            Err(err) => eprintln!("notataka: trash failed for {}: {err}", p.display()),
        }
    }
    let trashed: Vec<PathBuf> = went.iter().map(|t| t.from.clone()).collect();
    ctx.update_recents(|r| trashed.iter().for_each(|p| r.remove(p)));
    for p in &trashed {
        pins.remove(p);
    }
    if pins != places {
        let _ = pins.save(pins_file);
    }
    went
}

/// Undo of `trash_notes`: the notes come back, and so do their pins, unless
/// others have taken the places. Returns where each note came back to.
pub fn restore_notes(ctx: &Ctx, pins_file: &Path, trashed: &[Trashed]) -> Vec<PathBuf> {
    let mut restored = Vec::new();
    let mut pinned = Vec::new();
    for t in trashed {
        match notataka_core::restore_note(ctx.vault.root(), &t.slot) {
            Ok(r) => {
                pinned.extend(t.pin.map(|place| (place, r.clone())));
                restored.push(r);
            }
            Err(err) => eprintln!("notataka: restore failed: {err}"),
        }
    }
    if !pinned.is_empty() {
        // Lowest place first, so each one is right when it goes in.
        pinned.sort();
        let mut pins = notataka_core::Pins::load(pins_file);
        for (place, path) in &pinned {
            pins.insert(*place, path);
        }
        if let Err(err) = pins.save(pins_file) {
            eprintln!("notataka: could not save the pins: {err}");
        }
    }
    restored
}

pub struct MoveOutcome {
    /// `(from, to)` for every note that moved.
    pub moved: Vec<(PathBuf, PathBuf)>,
    /// The first error, for the notice bar.
    pub failure: Option<String>,
}

impl MoveOutcome {
    fn failed(&mut self, path: &Path, err: &std::io::Error) {
        eprintln!("notataka: could not move {}: {err}", path.display());
        if self.failure.is_none() {
            self.failure = Some(err.to_string());
        }
    }
}

/// Move notes into `folder` (`None` is the vault root). `unsaved` is an open
/// note with no file yet: it is only pointed at the new folder.
pub fn move_notes(
    ctx: &mut Ctx,
    pins_file: &Path,
    paths: &[PathBuf],
    folder: Option<&str>,
    unsaved: Option<&Path>,
) -> MoveOutcome {
    let mut out = MoveOutcome {
        moved: Vec::new(),
        failure: None,
    };
    for p in paths {
        let moved = if unsaved == Some(p.as_path()) && !p.exists() {
            notataka_core::planned_path(ctx.vault.root(), p, folder)
        } else {
            notataka_core::move_note(ctx.vault.root(), p, folder)
        };
        match moved {
            Ok(dest) => out.moved.push((p.clone(), dest)),
            Err(err) => out.failed(p, &err),
        }
    }
    follow_moves(ctx, pins_file, &out.moved);
    out
}

/// Undo of `move_notes`: every note back to exactly where it was.
pub fn undo_moves(ctx: &mut Ctx, pins_file: &Path, moved: &[(PathBuf, PathBuf)]) -> MoveOutcome {
    let mut out = MoveOutcome {
        moved: Vec::new(),
        failure: None,
    };
    for (from, to) in moved {
        // Moved again or trashed since: that Undo comes first.
        if !to.exists() {
            let gone = std::io::Error::other("the note is somewhere else now");
            out.failed(to, &gone);
            continue;
        }
        match notataka_core::move_note_to(ctx.vault.root(), to, from) {
            Ok(()) => out.moved.push((to.clone(), from.clone())),
            Err(err) => out.failed(to, &err),
        }
    }
    follow_moves(ctx, pins_file, &out.moved);
    out
}

/// Pin or unpin `path`. What to say about it, and whether it changed.
pub fn toggle_pin(pins_file: &Path, path: &Path) -> (String, bool) {
    let mut pins = notataka_core::Pins::load(pins_file);
    let message = match pins.toggle(path) {
        notataka_core::PinChange::Pinned => "Pinned",
        notataka_core::PinChange::Unpinned => "Unpinned",
        notataka_core::PinChange::Full => {
            let max = notataka_core::MAX_PINS;
            let full = format!("{max} notes are pinned already. Unpin one first");
            return (full, false);
        }
    };
    match pins.save(pins_file) {
        Ok(()) => (message.to_string(), true),
        Err(err) => (format!("Could not save the pin: {err}"), false),
    }
}

/// Point pins and recents at where the notes are now.
fn follow_moves(ctx: &mut Ctx, pins_file: &Path, moved: &[(PathBuf, PathBuf)]) {
    let mut pins = notataka_core::Pins::load_unchecked(pins_file);
    let mut changed = false;
    for (from, to) in moved {
        changed |= pins.rename(from, to);
    }
    if changed {
        let _ = pins.save(pins_file);
    }
    ctx.update_recents(|r| {
        for (from, to) in moved {
            r.rename(from, to);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Fix {
        _dir: tempfile::TempDir,
        ctx: Ctx,
        pins: PathBuf,
        a: PathBuf,
        b: PathBuf,
    }

    fn fix() -> Fix {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        fs::create_dir_all(&root).unwrap();
        let a = root.join("2026-09-01-000000-aaaa.md");
        let b = root.join("2026-09-02-000000-bbbb.md");
        fs::write(&a, "# A\n").unwrap();
        fs::write(&b, "# B\n").unwrap();
        let pins = dir.path().join("pins");
        let mut ctx = Ctx::for_tests(&root, &dir.path().join("recents.json"));
        ctx.update_recents(|r| {
            r.touch(&a);
            r.touch(&b);
        });
        let mut p = notataka_core::Pins::default();
        p.toggle(&a);
        p.save(&pins).unwrap();
        Fix {
            _dir: dir,
            ctx,
            pins,
            a,
            b,
        }
    }

    #[test]
    fn trashing_drops_recents_and_pins_and_skips_missing_files() {
        let mut f = fix();
        let ghost = f.a.with_file_name("2026-09-03-000000-cccc.md");
        let trashed = trash_notes(&mut f.ctx, &f.pins, &[f.a.clone(), ghost]);
        let from: Vec<PathBuf> = trashed.iter().map(|t| t.from.clone()).collect();
        assert_eq!(from, vec![f.a.clone()]);
        assert!(!f.a.exists());
        assert!(!f.ctx.recents.iter().any(|p| p == &f.a));
        assert!(notataka_core::Pins::load_unchecked(&f.pins)
            .paths()
            .is_empty());
    }

    #[test]
    fn restore_brings_every_trashed_note_home() {
        let mut f = fix();
        let trashed = trash_notes(&mut f.ctx, &f.pins, &[f.a.clone(), f.b.clone()]);
        let restored = restore_notes(&f.ctx, &f.pins, &trashed);
        assert_eq!(restored.len(), 2);
        assert!(f.a.exists() && f.b.exists());
    }

    #[test]
    fn restored_notes_are_pinned_again_where_they_were() {
        let mut f = fix();
        let mut pins = notataka_core::Pins::load(&f.pins);
        pins.toggle(&f.b);
        pins.save(&f.pins).unwrap();
        // The bar shows the first pin, so the order matters.
        let trashed = trash_notes(&mut f.ctx, &f.pins, std::slice::from_ref(&f.a));
        restore_notes(&f.ctx, &f.pins, &trashed);
        assert_eq!(notataka_core::Pins::load(&f.pins), pins);
        let both = [f.b.clone(), f.a.clone()];
        let trashed = trash_notes(&mut f.ctx, &f.pins, &both);
        restore_notes(&f.ctx, &f.pins, &trashed);
        assert_eq!(notataka_core::Pins::load(&f.pins), pins);
    }

    #[test]
    fn restoring_pins_nothing_that_was_not_pinned_and_never_a_fourth() {
        let mut f = fix();
        let trashed = trash_notes(&mut f.ctx, &f.pins, &[f.a.clone(), f.b.clone()]);
        let mut pins = notataka_core::Pins::default();
        for name in ["x.md", "y.md", "z.md"] {
            let other = f.a.with_file_name(name);
            fs::write(&other, "o").unwrap();
            pins.toggle(&other);
        }
        pins.save(&f.pins).unwrap();
        restore_notes(&f.ctx, &f.pins, &trashed);
        assert_eq!(notataka_core::Pins::load(&f.pins), pins);
        assert!(f.a.exists() && f.b.exists());
    }

    #[test]
    fn undo_brings_back_the_note_just_trashed_not_an_older_namesake() {
        let f = fix();
        let mut ctx = f.ctx;
        let old =
            f.a.parent()
                .unwrap()
                .join("work")
                .join(f.a.file_name().unwrap());
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, "# Yesterday\n").unwrap();
        trash_notes(&mut ctx, &f.pins, std::slice::from_ref(&old));
        let trashed = trash_notes(&mut ctx, &f.pins, std::slice::from_ref(&f.a));
        let restored = restore_notes(&ctx, &f.pins, &trashed);
        assert_eq!(restored, vec![f.a.clone()]);
        assert_eq!(fs::read_to_string(&f.a).unwrap(), "# A\n");
        assert!(!old.exists(), "yesterday's note stays in the trash");
    }

    #[test]
    fn moving_renames_recents_and_pins() {
        let mut f = fix();
        let out = move_notes(&mut f.ctx, &f.pins, &[f.a.clone()], Some("work"), None);
        assert!(out.failure.is_none());
        let (from, to) = &out.moved[0];
        assert_eq!(from, &f.a);
        assert!(to.ends_with("work/2026-09-01-000000-aaaa.md") && to.exists());
        assert!(f.ctx.recents.iter().any(|p| p == to));
        assert!(notataka_core::Pins::load_unchecked(&f.pins).contains(to));
    }

    #[test]
    fn undoing_a_move_brings_notes_pins_and_recents_back() {
        let mut f = fix();
        let both = [f.a.clone(), f.b.clone()];
        let out = move_notes(&mut f.ctx, &f.pins, &both, Some("work"), None);
        let back = undo_moves(&mut f.ctx, &f.pins, &out.moved);
        assert!(back.failure.is_none());
        assert_eq!(back.moved.len(), 2);
        assert!(f.a.exists() && f.b.exists());
        assert!(f.ctx.recents.iter().any(|p| p == &f.a));
        assert!(notataka_core::Pins::load_unchecked(&f.pins).contains(&f.a));
    }

    #[test]
    fn undoing_the_first_of_two_moves_alone_leaves_the_note_and_says_why() {
        let mut f = fix();
        let one = std::slice::from_ref(&f.a);
        let first = move_notes(&mut f.ctx, &f.pins, one, Some("one"), None).moved;
        let at_one = std::slice::from_ref(&first[0].1);
        let second = move_notes(&mut f.ctx, &f.pins, at_one, Some("two"), None).moved;
        let back = undo_moves(&mut f.ctx, &f.pins, &first);
        assert!(back.moved.is_empty());
        assert!(back.failure.unwrap().contains("somewhere else now"));
        assert!(second[0].1.exists());
        // Newest first, both come undone.
        undo_moves(&mut f.ctx, &f.pins, &second);
        undo_moves(&mut f.ctx, &f.pins, &first);
        assert!(f.a.exists());
    }

    #[test]
    fn an_unsaved_note_is_only_re_pointed() {
        let mut f = fix();
        let fresh = f.a.with_file_name("2026-09-04-000000-dddd.md");
        let out = move_notes(
            &mut f.ctx,
            &f.pins,
            std::slice::from_ref(&fresh),
            Some("work"),
            Some(&fresh),
        );
        assert!(out.moved[0].1.ends_with("work/2026-09-04-000000-dddd.md"));
        assert!(!out.moved[0].1.exists());
    }

    #[test]
    fn a_note_still_transcribing_is_busy() {
        let f = fix();
        fs::write(
            &f.b,
            format!(
                "# R\n\n## Transcript\n\n{}\n",
                notataka_core::TRANSCRIBING_MARKER
            ),
        )
        .unwrap();
        assert_eq!(
            busy_among(&f.ctx, &[f.a.clone(), f.b.clone()], None),
            vec![f.b.clone()]
        );
        assert_eq!(
            busy_among(&f.ctx, std::slice::from_ref(&f.a), Some(&f.a)),
            vec![f.a.clone()]
        );
    }
}
