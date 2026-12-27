pub fn wrap_selection(
    text: &str,
    start: usize,
    end: usize,
    marker: &str,
) -> (String, usize, usize) {
    let char_len = text.chars().count();
    let start = start.min(char_len);
    let end = end.min(char_len).max(start);
    let byte_start: usize = text.chars().take(start).map(char::len_utf8).sum();
    let byte_end: usize = text.chars().take(end).map(char::len_utf8).sum();
    let (a, mid, b) = (
        &text[..byte_start],
        &text[byte_start..byte_end],
        &text[byte_end..],
    );
    let marker_chars = marker.chars().count();
    if start == end {
        let out = format!("{a}{marker}{marker}{b}");
        let caret = start + marker_chars;
        return (out, caret, caret);
    }
    let out = format!("{a}{marker}{mid}{marker}{b}");
    (out, start, end + 2 * marker_chars)
}

/// Wrap the selection as a markdown link `[label](url)`.
///
/// Non-empty selection becomes `[mid]()` with the caret inside the parentheses
/// so the next keystrokes type the URL. Empty selection inserts `[]()` with the
/// caret inside the brackets so the next keystrokes type the label. When `url`
/// is given (a URL on the clipboard) it fills the parentheses: with a selection
/// the caret lands after the link, without one it stays in the brackets.
pub fn wrap_link(
    text: &str,
    start: usize,
    end: usize,
    url: Option<&str>,
) -> (String, usize, usize) {
    let char_len = text.chars().count();
    let start = start.min(char_len);
    let end = end.min(char_len).max(start);
    let byte_start: usize = text.chars().take(start).map(char::len_utf8).sum();
    let byte_end: usize = text.chars().take(end).map(char::len_utf8).sum();
    let (a, mid, b) = (
        &text[..byte_start],
        &text[byte_start..byte_end],
        &text[byte_end..],
    );
    let url = url.unwrap_or("");
    let out = format!("{a}[{mid}]({url}){b}");
    if start == end {
        let caret = start + 1;
        return (out, caret, caret);
    }
    let mut caret = start + mid.chars().count() + 3;
    if !url.is_empty() {
        caret += url.chars().count() + 1;
    }
    (out, caret, caret)
}

/// The clipboard text as a link target, when it is one URL and nothing else.
pub fn clipboard_url(clip: &str) -> Option<&str> {
    let url = clip.trim();
    let schemed = ["http://", "https://", "mailto:", "www."]
        .iter()
        .any(|p| url.starts_with(p) && url.len() > p.len());
    (schemed && !url.contains(char::is_whitespace)).then_some(url)
}

/// Toggle `- ` on the full lines overlapping the selection.
///
/// If every non-empty overlapping line already starts with `- ` after optional
/// indent, that prefix is removed. Otherwise `- ` is inserted after the indent
/// on each non-empty line. Blank lines stay blank. Offsets are Unicode scalar
/// counts, matching [`wrap_selection`].
pub fn toggle_unordered_list(text: &str, start: usize, end: usize) -> (String, usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let start = start.min(n);
    let end = end.min(n).max(start);
    let lines = split_lines(&chars);
    let (first, last) = overlapping_line_indices(&lines, start, end);
    let unwrap = should_unwrap(&lines[first..=last]);

    let mut out = Vec::with_capacity(chars.len() + 2);
    let mut ops: Vec<(usize, i32)> = Vec::new();
    let mut line_start = 0;
    for (i, line) in lines.iter().enumerate() {
        if i >= first && i <= last && !is_blank(line) {
            let (body, had_nl) = line_body(line);
            let indent = indent_len(body);
            let insert_at = line_start + indent;
            if unwrap {
                ops.push((insert_at, -2));
                out.extend(body.iter().take(indent).copied());
                out.extend(body.iter().skip(indent + 2).copied());
            } else {
                ops.push((insert_at, 2));
                out.extend(body.iter().take(indent).copied());
                out.extend(['-', ' ']);
                out.extend(body.iter().skip(indent).copied());
            }
            if had_nl {
                out.push('\n');
            }
        } else {
            out.extend(line.iter().copied());
        }
        line_start += line.len();
    }
    (
        out.into_iter().collect(),
        map_offset(start, &ops),
        map_offset(end, &ops),
    )
}

fn split_lines(chars: &[char]) -> Vec<Vec<char>> {
    if chars.is_empty() {
        return vec![Vec::new()];
    }
    let mut lines = Vec::new();
    let mut cur = Vec::new();
    for &c in chars {
        cur.push(c);
        if c == '\n' {
            lines.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn overlapping_line_indices(lines: &[Vec<char>], start: usize, end: usize) -> (usize, usize) {
    let (first, _) = offset_to_line_col(lines, start);
    let (mut last, last_col) = offset_to_line_col(lines, end);
    if end > start && last_col == 0 && last > first {
        last -= 1;
    }
    (first, last)
}

fn offset_to_line_col(lines: &[Vec<char>], offset: usize) -> (usize, usize) {
    let mut remaining = offset;
    for (i, line) in lines.iter().enumerate() {
        let len = line.len();
        let is_last = i + 1 == lines.len();
        if remaining < len || (is_last && remaining == len) {
            return (i, remaining);
        }
        remaining -= len;
    }
    let last = lines.len() - 1;
    (last, lines[last].len())
}

fn line_body(line: &[char]) -> (&[char], bool) {
    match line.split_last() {
        Some(('\n', rest)) => (rest, true),
        _ => (line, false),
    }
}

fn indent_len(body: &[char]) -> usize {
    body.iter()
        .take_while(|c| **c == ' ' || **c == '\t')
        .count()
}

fn is_blank(line: &[char]) -> bool {
    let (body, _) = line_body(line);
    indent_len(body) == body.len()
}

fn is_listed(line: &[char]) -> bool {
    let (body, _) = line_body(line);
    let i = indent_len(body);
    body.get(i) == Some(&'-') && body.get(i + 1) == Some(&' ')
}

fn should_unwrap(lines: &[Vec<char>]) -> bool {
    let nonempty: Vec<&Vec<char>> = lines.iter().filter(|l| !is_blank(l)).collect();
    !nonempty.is_empty() && nonempty.iter().all(|l| is_listed(l))
}

/// Where `original` lands after `ops` (`(at, delta)` in original offsets,
/// ascending; a negative delta removes that many characters at `at`). An
/// offset inside a removed stretch lands where the stretch was, shifted by
/// everything removed or added before it.
fn map_offset(original: usize, ops: &[(usize, i32)]) -> usize {
    let mut shift = 0i32;
    for &(at, delta) in ops {
        if delta > 0 {
            if original >= at {
                shift += delta;
            }
        } else if delta < 0 {
            let n = (-delta) as usize;
            if original > at && original < at + n {
                return (at as i32 + shift).max(0) as usize;
            } else if original >= at + n {
                shift += delta;
            }
        }
    }
    (original as i32 + shift).max(0) as usize
}

#[cfg(test)]
mod tests {
    /// The selection stays inside the shorter text.
    #[test]
    fn unwrapping_a_list_keeps_the_selection_inside_the_text() {
        let (text, start, end) = toggle_unordered_list("- a\n- b", 0, 5);
        assert_eq!(text, "a\nb");
        assert_eq!((start, end), (0, 2));
        let (text, start, end) = toggle_unordered_list("- a\n- b\n- c", 1, 9);
        assert_eq!(text, "a\nb\nc");
        assert!(
            start <= end && end <= text.chars().count(),
            "{start}..{end}"
        );
        assert_eq!((start, end), (0, 4));
    }

    use super::*;

    #[test]
    fn wrap_word() {
        let (out, s, e) = wrap_selection("ab", 0, 2, "**");
        assert_eq!(out, "**ab**");
        assert_eq!((s, e), (0, 6));
    }

    #[test]
    fn wrap_empty_inserts_pair() {
        let (out, s, e) = wrap_selection("x", 1, 1, "*");
        assert_eq!(out, "x**");
        assert_eq!(s, 2);
        assert_eq!(e, 2);
    }

    #[test]
    fn wrap_link_selected_puts_caret_in_parens() {
        let (out, s, e) = wrap_link("ab", 0, 2, None);
        assert_eq!(out, "[ab]()");
        assert_eq!((s, e), (5, 5));
    }

    #[test]
    fn wrap_link_empty_puts_caret_in_brackets() {
        let (out, s, e) = wrap_link("x", 1, 1, None);
        assert_eq!(out, "x[]()");
        assert_eq!((s, e), (2, 2));
    }

    #[test]
    fn wrap_link_utf8_selected() {
        let (out, s, e) = wrap_link("café", 0, 4, None);
        assert_eq!(out, "[café]()");
        assert_eq!((s, e), (7, 7));
    }

    #[test]
    fn wrap_link_empty_buffer() {
        let (out, s, e) = wrap_link("", 0, 0, None);
        assert_eq!(out, "[]()");
        assert_eq!((s, e), (1, 1));
    }

    #[test]
    fn wrap_link_fills_a_clipboard_url_and_lands_after_the_link() {
        let (out, s, e) = wrap_link("see ab ok", 4, 6, Some("https://x.io"));
        assert_eq!(out, "see [ab](https://x.io) ok");
        assert_eq!((s, e), (22, 22));
    }

    #[test]
    fn wrap_link_url_without_selection_keeps_caret_in_brackets() {
        let (out, s, e) = wrap_link("", 0, 0, Some("https://x.io"));
        assert_eq!(out, "[](https://x.io)");
        assert_eq!((s, e), (1, 1));
    }

    #[test]
    fn clipboard_url_accepts_one_url_only() {
        assert_eq!(clipboard_url(" https://a.b/c \n"), Some("https://a.b/c"));
        assert_eq!(clipboard_url("www.example.com"), Some("www.example.com"));
        assert_eq!(clipboard_url("mailto:me@x.io"), Some("mailto:me@x.io"));
        assert_eq!(clipboard_url("https://a.b and more"), None);
        assert_eq!(clipboard_url("just words"), None);
        assert_eq!(clipboard_url("https://"), None);
        assert_eq!(clipboard_url(""), None);
    }

    #[test]
    fn toggle_list_single_line_prefixes() {
        let (out, s, e) = toggle_unordered_list("hello", 0, 0);
        assert_eq!(out, "- hello");
        assert_eq!((s, e), (2, 2));
    }

    #[test]
    fn toggle_list_keeps_caret_off_zero() {
        let (out, s, e) = toggle_unordered_list("hello", 5, 5);
        assert_eq!(out, "- hello");
        assert_eq!((s, e), (7, 7));
    }

    #[test]
    fn toggle_list_multi_line_prefixes_nonempty() {
        let (out, s, e) = toggle_unordered_list("a\nb\n", 0, 4);
        assert_eq!(out, "- a\n- b\n");
        assert_eq!((s, e), (2, 8));
    }

    #[test]
    fn toggle_list_unwraps_when_all_listed() {
        let (out, s, e) = toggle_unordered_list("- a\n- b", 0, 7);
        assert_eq!(out, "a\nb");
        assert_eq!((s, e), (0, 3));
    }

    #[test]
    fn toggle_list_mixed_prefixes_all() {
        let (out, _, _) = toggle_unordered_list("- a\nb", 0, 5);
        assert_eq!(out, "- - a\n- b");
    }

    #[test]
    fn toggle_list_blank_lines_stay_blank() {
        let (out, _, _) = toggle_unordered_list("a\n\nb", 0, 4);
        assert_eq!(out, "- a\n\n- b");
    }

    #[test]
    fn toggle_list_utf8() {
        let (out, s, e) = toggle_unordered_list("café", 0, 4);
        assert_eq!(out, "- café");
        assert_eq!((s, e), (2, 6));
    }

    #[test]
    fn toggle_list_empty_buffer() {
        let (out, s, e) = toggle_unordered_list("", 0, 0);
        assert_eq!(out, "");
        assert_eq!((s, e), (0, 0));
    }

    #[test]
    fn toggle_list_preserves_indent() {
        let (out, s, e) = toggle_unordered_list("  hello", 2, 7);
        assert_eq!(out, "  - hello");
        assert_eq!((s, e), (4, 9));
    }

    #[test]
    fn toggle_list_unwraps_after_indent() {
        let (out, s, e) = toggle_unordered_list("  - hello", 4, 9);
        assert_eq!(out, "  hello");
        assert_eq!((s, e), (2, 7));
    }
}
