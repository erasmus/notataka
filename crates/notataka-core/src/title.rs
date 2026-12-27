pub fn title_from_markdown(content: &str) -> String {
    let body = skip_frontmatter(content);
    let line = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if line.is_empty() {
        return "Untitled".to_string();
    }
    let text = heading_text(line).unwrap_or(line);
    match text.chars().count() {
        n if n <= 80 => text.to_string(),
        _ => text.chars().take(80).collect(),
    }
}

pub(crate) fn skip_frontmatter(content: &str) -> &str {
    let rest = content
        .strip_prefix("---\n")
        .or_else(|| content.strip_prefix("---\r\n"));
    let Some(rest) = rest else {
        return content;
    };
    // Closing fence may be the very next line (empty frontmatter).
    if let Some(after) = rest.strip_prefix("---\n") {
        return after;
    }
    if let Some(after) = rest.strip_prefix("---\r\n") {
        return after;
    }
    if let Some(idx) = rest.find("\n---\n") {
        return &rest[idx + 5..];
    }
    if let Some(idx) = rest.find("\n---\r\n") {
        return &rest[idx + 6..];
    }
    content
}

fn heading_text(line: &str) -> Option<&str> {
    let stripped = line.trim_start_matches('#');
    if stripped.len() == line.len() {
        return None;
    }
    let hashes = line.len() - stripped.len();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    if !stripped.starts_with(' ') && !stripped.starts_with('\t') {
        return None;
    }
    Some(stripped.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_is_title() {
        assert_eq!(title_from_markdown("# Hello\n\nbody"), "Hello");
    }

    #[test]
    fn first_line_when_no_heading() {
        assert_eq!(title_from_markdown("plain title\n\nbody"), "plain title");
    }

    #[test]
    fn skips_yaml_frontmatter() {
        let md = "---\ntags: [a]\n---\n# Real title\n";
        assert_eq!(title_from_markdown(md), "Real title");
    }

    #[test]
    fn empty_is_untitled() {
        assert_eq!(title_from_markdown("   \n\n"), "Untitled");
    }

    #[test]
    fn clips_to_80_chars() {
        let line = "a".repeat(90);
        let title = title_from_markdown(&line);
        assert_eq!(title.chars().count(), 80);
    }

    #[test]
    fn h3_counts_as_heading() {
        assert_eq!(title_from_markdown("### Nested"), "Nested");
    }

    #[test]
    fn unicode_preserved() {
        assert_eq!(title_from_markdown("# Café notes"), "Café notes");
    }
    #[test]
    fn empty_frontmatter_is_skipped() {
        assert_eq!(title_from_markdown("---\n---\n# T\n"), "T");
    }
}
