use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub path: PathBuf,
    pub title: String,
    pub modified: SystemTime,
    pub raw: bool,
    /// First body line after the title, at most 80 chars. See `snippet_from_markdown`.
    pub snippet: String,
    /// Body text for a Library tile, at most 400 chars. See `tile_preview`.
    pub preview: String,
    /// First-level directory under the vault root, None for the root.
    pub folder: Option<String>,
}
