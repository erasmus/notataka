//! The user's own instruction for processing a ramble.

use std::io;
use std::path::{Path, PathBuf};

/// Sent when `instruction.md` is missing, blank, or unreadable: the prompt
/// Notataka used before instructions could be edited, so behaviour without the file is unchanged.
pub const DEFAULT_INSTRUCTION: &str = "\
Return markdown only. No preamble and no code fences.\n\
\n\
Start with one line `# <title>`: the topic of the transcript in at most eight words.\n\
Then these sections, in this order:\n\
## Summary (always)\n\
## Ideas (only if the transcript contains ideas)\n\
## Actions (only if the transcript contains things to do)\n\
\n\
Leave out Ideas or Actions entirely, heading included, when there are none.\n\
Never write a section that says None or N/A.\n\
Actions are `- [ ]` items, one verb phrase each. No fake dates.\n\
Do not invent facts that are not in the transcript.\n\
Do not include a ## Transcript section.\n";

pub fn instruction_path() -> PathBuf {
    crate::paths::xdg_config_home().join("notataka/instruction.md")
}

pub fn load_instruction() -> String {
    load_instruction_from(&instruction_path())
}

pub fn load_instruction_from(path: &Path) -> String {
    match std::fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => text,
        _ => DEFAULT_INSTRUCTION.to_string(),
    }
}

/// Blank text or the default itself removes the file, so a missing file keeps
/// meaning "the built-in default".
pub fn save_instruction_to(path: &Path, text: &str) -> io::Result<()> {
    if text.trim().is_empty() || text.trim() == DEFAULT_INSTRUCTION.trim() {
        return reset_instruction_at(path);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::vault::write_atomic(path, text)
}

pub fn reset_instruction_at(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notataka/instruction.md");
        assert_eq!(load_instruction_from(&path), DEFAULT_INSTRUCTION);
    }

    #[test]
    fn blank_file_is_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instruction.md");
        std::fs::write(&path, "  \n\n").unwrap();
        assert_eq!(load_instruction_from(&path), DEFAULT_INSTRUCTION);
    }

    #[test]
    fn file_content_is_the_instruction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instruction.md");
        std::fs::write(&path, "Write a haiku.\n").unwrap();
        assert_eq!(load_instruction_from(&path), "Write a haiku.\n");
    }

    #[test]
    fn unreadable_file_is_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instruction.md");
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(load_instruction_from(&path), DEFAULT_INSTRUCTION);
    }

    #[test]
    fn saving_writes_and_creates_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notataka/instruction.md");
        save_instruction_to(&path, "Bullet points only.").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "Bullet points only."
        );
    }

    #[test]
    fn saving_blank_or_the_default_removes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instruction.md");
        std::fs::write(&path, "old").unwrap();
        save_instruction_to(&path, "   ").unwrap();
        assert!(!path.exists());
        std::fs::write(&path, "old").unwrap();
        save_instruction_to(&path, &format!("{DEFAULT_INSTRUCTION}\n")).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn reset_removes_the_file_and_a_missing_file_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instruction.md");
        std::fs::write(&path, "mine").unwrap();
        reset_instruction_at(&path).unwrap();
        assert!(!path.exists());
        reset_instruction_at(&path).unwrap();
    }

    #[test]
    fn default_is_the_old_prompt() {
        assert!(DEFAULT_INSTRUCTION.starts_with("Return markdown only."));
        assert!(DEFAULT_INSTRUCTION.contains("# <title>"));
        assert!(DEFAULT_INSTRUCTION.contains("eight words"));
    }

    #[test]
    fn path_is_under_the_config_home() {
        assert!(instruction_path().ends_with("notataka/instruction.md"));
    }
}
