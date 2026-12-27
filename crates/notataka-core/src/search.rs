use crate::note::Note;
use crate::vault::Vault;

pub fn search(vault: &Vault, query: &str) -> std::io::Result<Vec<Note>> {
    Ok(matching(vault, vault.list()?, query))
}

/// The `notes` with `query` in their title or body.
pub fn matching(vault: &Vault, notes: Vec<Note>, query: &str) -> Vec<Note> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return notes;
    }
    let mut out = Vec::new();
    for note in notes {
        let body = vault.read_for_display(&note.path);
        if note.title.to_lowercase().contains(&q) || body.to_lowercase().contains(&q) {
            out.push(note);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::Vault;

    #[test]
    fn matches_title_and_body_case_insensitive() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("a.md"), "# Grocery\n\nmilk").unwrap();
        std::fs::write(dir.path().join("b.md"), "# Other\n\nMILK toast").unwrap();
        std::fs::write(dir.path().join("c.md"), "# Nope\n\nwater").unwrap();
        let hits = search(&vault, "milk").unwrap();
        let titles: Vec<_> = hits.into_iter().map(|n| n.title).collect();
        assert!(titles.contains(&"Grocery".into()));
        assert!(titles.contains(&"Other".into()));
        assert_eq!(titles.len(), 2);
    }

    #[test]
    fn empty_query_lists_all() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("a.md"), "# A").unwrap();
        assert_eq!(search(&vault, "  ").unwrap().len(), 1);
    }

    #[test]
    fn ignores_dot_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::create_dir(dir.path().join(".transcripts")).unwrap();
        std::fs::write(dir.path().join(".transcripts/x.md"), "secret hit").unwrap();
        assert!(search(&vault, "secret").unwrap().is_empty());
    }
}
