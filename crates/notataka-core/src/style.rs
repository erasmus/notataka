//! Live GFM styling spans for the editor. Offsets are bytes.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleSpan {
    pub start: usize,
    pub end: usize,
    pub kind: StyleKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleKind {
    Heading { level: u8 },
    Bold,
    Italic,
    Link,
    Code,
    Marker { hidden: bool },
    Quote,
    ListMarker,
}

pub const EDITOR_TOP_MARGIN: i32 = 48;
pub const EDITOR_BOTTOM_MARGIN: i32 = 72;
pub const EDITOR_LINE_PAD: i32 = 4;

pub fn heading_scale(level: u8) -> f64 {
    match level {
        1 => 1.75,
        2 => 1.4,
        3 => 1.2,
        _ => 1.1,
    }
}

pub fn heading_pixels_above(level: u8) -> i32 {
    match level {
        1 => 12,
        2 => 8,
        _ => 4,
    }
}

/// Typora's page: an 860px column with 30px padding, so 800px of text.
pub const EDITOR_MAX_WIDTH: i32 = 800;
/// The smallest side margin, on a narrow window.
pub const EDITOR_MIN_GUTTER: i32 = 48;

/// Side padding so the text column is `min(max_width, pane − 2 × gutter)`,
/// centred: margins grow with the viewport once the column is capped, and
/// shrink to the gutter on a narrow window.
pub fn editor_side_margin(pane_px: i32, max_width: i32) -> i32 {
    let pane = pane_px.max(0);
    let floor = EDITOR_MIN_GUTTER.min(pane / 2);
    let content = max_width.max(1).min(pane - 2 * floor);
    ((pane - content) / 2).max(floor)
}

pub fn byte_to_char(text: &str, byte: usize) -> usize {
    let byte = byte.min(text.len());
    let byte = prev_boundary(text, byte);
    text[..byte].chars().count()
}

/// `byte_to_char` for many offsets of one text: a table instead of a count
/// from the start each time.
pub struct CharIndex(Vec<u32>);

impl CharIndex {
    pub fn new(text: &str) -> Self {
        let mut table = Vec::with_capacity(text.len() + 1);
        let mut chars = 0;
        for c in text.chars() {
            table.extend(std::iter::repeat_n(chars, c.len_utf8()));
            chars += 1;
        }
        table.push(chars);
        Self(table)
    }

    pub fn char_at(&self, byte: usize) -> usize {
        self.0[byte.min(self.0.len() - 1)] as usize
    }
}

pub fn char_to_byte(text: &str, chars: usize) -> usize {
    text.chars().take(chars).map(|c| c.len_utf8()).sum()
}

const HEADLINE_MAX_CHARS: usize = 80;

/// Byte range of the display-only headline: the first line after any
/// frontmatter, when it is plain text (not a heading, list, quote, fence, or
/// numbered item) and at most 80 characters. Spaces around the text count as
/// part of it, so the caret beside one stays headline-sized. A later line is
/// never the headline, even when line 1 is empty; the list title still falls
/// back to the first non-empty line (`title_from_markdown`).
pub fn headline_span(text: &str) -> Option<(usize, usize)> {
    let body = crate::title::skip_frontmatter(text);
    let offset = text.len() - body.len();
    let line = body.split('\n').next().unwrap_or("");
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.trim().is_empty() {
        return None;
    }
    let trimmed = line.trim_start();
    let plain = heading_marker(line).is_none()
        && quote_marker(line).is_none()
        && list_marker(line).is_none()
        && !trimmed.starts_with("```")
        && !trimmed.starts_with("~~~")
        && !is_ordered_marker(trimmed)
        && trimmed.trim_end().chars().count() <= HEADLINE_MAX_CHARS;
    plain.then_some((offset, offset + line.len()))
}

fn is_ordered_marker(line: &str) -> bool {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && matches!(line.as_bytes().get(digits), Some(b'.') | Some(b')'))
}

pub fn style_spans(text: &str, caret: usize) -> Vec<StyleSpan> {
    let caret = prev_boundary(text, caret.min(text.len()));
    let mut spans = Vec::new();
    let fences = fence_ranges(text);
    let mut protected = Ranges::default();
    protected.extend(fences.iter().copied());

    for (start, end) in &fences {
        spans.push(StyleSpan {
            start: *start,
            end: *end,
            kind: StyleKind::Code,
        });
    }

    if let Some((start, end)) = headline_span(text) {
        if !protected.covers(start) {
            spans.push(StyleSpan {
                start,
                end,
                kind: StyleKind::Heading { level: 1 },
            });
        }
    }

    for_each_line(text, |line_start, line_end, line| {
        if protected.covers(line_start) {
            return;
        }
        let on_line = caret >= line_start && caret <= line_end;
        if let Some((marker_end, level)) = heading_marker(line) {
            let abs_marker_end = line_start + marker_end;
            spans.push(StyleSpan {
                start: line_start,
                end: abs_marker_end,
                kind: StyleKind::Marker { hidden: !on_line },
            });
            if abs_marker_end < line_end {
                spans.push(StyleSpan {
                    start: abs_marker_end,
                    end: line_end,
                    kind: StyleKind::Heading { level },
                });
            }
            return;
        }
        if let Some(end) = quote_marker(line) {
            spans.push(StyleSpan {
                start: line_start,
                end: line_start + end,
                kind: StyleKind::Quote,
            });
            return;
        }
        if let Some(end) = list_marker(line) {
            spans.push(StyleSpan {
                start: line_start,
                end: line_start + end,
                kind: StyleKind::ListMarker,
            });
        }
    });

    let code = find_code(text, &protected);
    spans.extend(code.iter().map(|&(start, end)| StyleSpan {
        start,
        end,
        kind: StyleKind::Code,
    }));
    protected.extend(code);

    let links = find_links(text, &protected);
    // The `(url)` part: no bare-URL or emphasis styling inside it.
    protected.extend(links.iter().map(|l| (l.3, l.4)));
    for (ob, label_s, label_e, trail_s, trail_e) in links {
        let inside = caret >= ob && caret < trail_e;
        spans.push(StyleSpan {
            start: ob,
            end: label_s,
            kind: StyleKind::Marker { hidden: !inside },
        });
        if label_s < label_e {
            spans.push(StyleSpan {
                start: label_s,
                end: label_e,
                kind: StyleKind::Link,
            });
        }
        spans.push(StyleSpan {
            start: trail_s,
            end: trail_e,
            kind: StyleKind::Marker { hidden: !inside },
        });
    }

    let bare = find_bare_urls(text, &protected);
    spans.extend(bare.iter().map(|&(start, end)| StyleSpan {
        start,
        end,
        kind: StyleKind::Link,
    }));
    protected.extend(bare);

    for delim in ["**", "__"] {
        for (os, oe, cs, ce) in find_pairs(text, delim, &protected) {
            push_wrap(&mut spans, caret, os, oe, cs, ce, StyleKind::Bold);
        }
    }
    for delim in ["*", "_"] {
        for (os, oe, cs, ce) in find_pairs(text, delim, &protected) {
            push_wrap(&mut spans, caret, os, oe, cs, ce, StyleKind::Italic);
        }
    }

    spans
}

pub fn snap_caret(text: &str, from: usize, to: usize) -> usize {
    let from = prev_boundary(text, from.min(text.len()));
    let mut to = prev_boundary(text, to.min(text.len()));
    if from == to {
        return to;
    }
    let spans = style_spans(text, from);
    let forward = to > from;
    loop {
        let hit = spans.iter().find(|s| {
            matches!(s.kind, StyleKind::Marker { hidden: true }) && to >= s.start && to < s.end
        });
        match hit {
            Some(s) => {
                let next = if forward { s.end } else { s.start };
                if next == to {
                    break;
                }
                to = next;
            }
            None => break,
        }
    }
    to
}

fn push_wrap(
    spans: &mut Vec<StyleSpan>,
    caret: usize,
    os: usize,
    oe: usize,
    cs: usize,
    ce: usize,
    kind: StyleKind,
) {
    let inside = caret >= os && caret < ce;
    spans.push(StyleSpan {
        start: os,
        end: oe,
        kind: StyleKind::Marker { hidden: !inside },
    });
    if oe < cs {
        spans.push(StyleSpan {
            start: oe,
            end: cs,
            kind,
        });
    }
    spans.push(StyleSpan {
        start: cs,
        end: ce,
        kind: StyleKind::Marker { hidden: !inside },
    });
}

fn prev_boundary(text: &str, mut i: usize) -> usize {
    i = i.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Byte ranges as a sorted union, so a lookup is a binary search. The
/// scanners ask about every byte of the note; walking a list of ranges each
/// time made a key press cost 300 ms in a 40k note full of markup.
#[derive(Default)]
struct Ranges(Vec<(usize, usize)>);

impl Ranges {
    fn extend(&mut self, more: impl IntoIterator<Item = (usize, usize)>) {
        self.0.extend(more);
        self.0.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(self.0.len());
        for &(start, end) in &self.0 {
            match merged.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        self.0 = merged;
    }

    fn covers(&self, i: usize) -> bool {
        let after = self.0.partition_point(|&(start, _)| start <= i);
        after > 0 && i < self.0[after - 1].1
    }
}

fn for_each_line(text: &str, mut f: impl FnMut(usize, usize, &str)) {
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if ch == '\n' {
            f(start, i, &text[start..i]);
            start = i + 1;
        }
    }
    f(start, text.len(), &text[start..]);
}

fn fence_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut open: Option<usize> = None;
    for line in text.split_inclusive('\n') {
        let start = i;
        i += line.len();
        let body = line.trim_end_matches(['\n', '\r']);
        if body.trim_start().starts_with("```") {
            if open.is_none() {
                open = Some(start);
            } else {
                out.push((open.take().unwrap(), i));
            }
        }
    }
    if let Some(s) = open {
        out.push((s, text.len()));
    }
    out
}

/// Length of a heading's `#`s with the white space after them, and its level.
/// The `#` must open the line.
fn heading_marker(line: &str) -> Option<(usize, u8)> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let space = line[level..]
        .bytes()
        .take_while(|b| matches!(b, b' ' | b'\t'))
        .count();
    (space > 0).then_some((level + space, level as u8))
}

fn quote_marker(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'>' {
        return None;
    }
    while i < bytes.len() && bytes[i] == b'>' {
        i += 1;
    }
    if i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    Some(i)
}

fn list_marker(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    if matches!(bytes[i], b'-' | b'+' | b'*') {
        let n = i + 1;
        if n < bytes.len() && (bytes[n] == b' ' || bytes[n] == b'\t') {
            return Some(n + 1);
        }
        return None;
    }
    let digits = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'.' || bytes[i] == b')') {
        let n = i + 1;
        if n < bytes.len() && (bytes[n] == b' ' || bytes[n] == b'\t') {
            return Some(n + 1);
        }
    }
    None
}

fn find_code(text: &str, protected: &Ranges) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if !text.is_char_boundary(i) {
            i += 1;
            continue;
        }
        if protected.covers(i) || text.as_bytes()[i] != b'`' {
            i += 1;
            continue;
        }
        // Only within the paragraph: a lone backtick must not turn the
        // paragraphs after it into code.
        if let Some(rel) = text[i + 1..paragraph_end(text, i + 1)].find('`') {
            if rel == 0 {
                i += 1;
                continue;
            }
            let end = i + 1 + rel + 1;
            out.push((i, end));
            i = end;
            continue;
        }
        i += 1;
    }
    out
}

/// Something the editor can open: `[label](url)` or a bare `https://…`.
/// `start..end` is the whole link in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkTarget {
    pub start: usize,
    pub end: usize,
    pub url: String,
}

/// Every openable link, skipping code spans and fences (same rules as styling).
pub fn links(text: &str) -> Vec<LinkTarget> {
    let mut protected = Ranges::default();
    protected.extend(fence_ranges(text));
    let code = find_code(text, &protected);
    protected.extend(code);
    let mut out: Vec<LinkTarget> = find_links(text, &protected)
        .into_iter()
        .map(|(ob, _, cb, _, end)| LinkTarget {
            start: ob,
            end,
            url: text[cb + 2..end - 1].trim().to_string(),
        })
        .collect();
    protected.extend(out.iter().map(|l| (l.start, l.end)));
    out.extend(
        find_bare_urls(text, &protected)
            .into_iter()
            .map(|(start, end)| LinkTarget {
                start,
                end,
                url: text[start..end].to_string(),
            }),
    );
    out.retain(|l| !l.url.is_empty());
    out
}

/// What to hand the desktop opener: `www.` gets a scheme, the rest is as written.
pub fn openable_url(url: &str) -> String {
    if url.starts_with("www.") {
        format!("https://{url}")
    } else {
        url.to_string()
    }
}

/// The schemes a click may hand to the desktop opener. A note's links can come
/// from a model reply or an imported file, so `file:`, `javascript:` and
/// custom app schemes are not launched.
pub const OPENABLE_SCHEMES: [&str; 3] = ["http", "https", "mailto"];

/// The lower-case scheme of `uri` (`https` for `HTTPS://x`), if it has one.
pub fn uri_scheme(uri: &str) -> Option<String> {
    let (scheme, _) = uri.trim().split_once(':')?;
    let mut chars = scheme.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    (first_ok && rest_ok).then(|| scheme.to_ascii_lowercase())
}

/// `openable_url` when its scheme is one of `OPENABLE_SCHEMES`; otherwise the
/// reason to show instead of opening.
pub fn checked_url(url: &str) -> Result<String, String> {
    let uri = openable_url(url);
    match uri_scheme(&uri) {
        Some(scheme) if OPENABLE_SCHEMES.contains(&scheme.as_str()) => Ok(uri),
        Some(scheme) => Err(format!(
            "Notataka does not open \"{scheme}:\" links, only web and mail links"
        )),
        None => Err("Notataka only opens web and mail links".to_string()),
    }
}

/// Bare `http://` / `https://` URLs, ending at whitespace, without trailing
/// sentence punctuation or an unmatched `)`.
fn find_bare_urls(text: &str, protected: &Ranges) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if !text.is_char_boundary(i) || protected.covers(i) {
            i += 1;
            continue;
        }
        let rest = &text[i..];
        let scheme = ["https://", "http://"]
            .into_iter()
            .find(|p| rest.starts_with(p));
        let after_word = text[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric());
        let Some(scheme) = scheme.filter(|_| !after_word) else {
            i += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        };
        let mut end = i + rest
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
            .unwrap_or(rest.len());
        loop {
            let url = &text[i..end];
            let Some(last) = url.chars().next_back() else {
                break;
            };
            let unmatched_paren =
                last == ')' && url.matches('(').count() < url.matches(')').count();
            if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '_')
                || unmatched_paren
            {
                end -= last.len_utf8();
            } else {
                break;
            }
        }
        if end > i + scheme.len() {
            out.push((i, end));
        }
        i = end.max(i + scheme.len());
    }
    out
}

fn find_links(text: &str, protected: &Ranges) -> Vec<(usize, usize, usize, usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if !text.is_char_boundary(i) {
            i += 1;
            continue;
        }
        if protected.covers(i) || !text[i..].starts_with('[') {
            i += 1;
            continue;
        }
        let Some(cb) = find_unprotected(text, i + 1, ']', protected) else {
            i += 1;
            continue;
        };
        if cb + 1 >= text.len() || !text[cb + 1..].starts_with('(') {
            i += 1;
            continue;
        }
        let Some(cp) = find_unprotected(text, cb + 2, ')', protected) else {
            i += 1;
            continue;
        };
        out.push((i, i + 1, cb, cb, cp + 1));
        i = cp + 1;
        continue;
    }
    out
}

fn find_unprotected(text: &str, from: usize, needle: char, protected: &Ranges) -> Option<usize> {
    let mut i = from;
    while i < text.len() {
        if !text.is_char_boundary(i) {
            i += 1;
            continue;
        }
        if protected.covers(i) {
            i += 1;
            continue;
        }
        if text[i..].starts_with(needle) {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Where the paragraph holding byte `from` ends: the line break before the
/// next blank line, or the end of the text.
fn paragraph_end(text: &str, from: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = from.min(bytes.len());
    while let Some(rel) = text[i..].find('\n') {
        let line_break = i + rel;
        let mut k = line_break + 1;
        while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t' || bytes[k] == b'\r') {
            k += 1;
        }
        if k >= bytes.len() || bytes[k] == b'\n' {
            return line_break;
        }
        i = line_break + 1;
    }
    bytes.len()
}

/// CommonMark's flanking rule, in short: an opener is followed by text, and
/// `_` does not open in the middle of a word (`my_var`).
fn can_open(text: &str, start: usize, end: usize, delim: &str) -> bool {
    let after = text[end..].chars().next();
    let before = text[..start].chars().next_back();
    after.is_some_and(|c| !c.is_whitespace())
        && !(delim.starts_with('_') && before.is_some_and(char::is_alphanumeric))
}

/// The mirror of `can_open`: a closer follows text, and `_` does not close
/// in the middle of a word.
fn can_close(text: &str, start: usize, end: usize, delim: &str) -> bool {
    let after = text[end..].chars().next();
    let before = text[..start].chars().next_back();
    before.is_some_and(|c| !c.is_whitespace())
        && !(delim.starts_with('_') && after.is_some_and(char::is_alphanumeric))
}

/// Pairs of `delim` as (open start, open end, close start, close end). A
/// pair stays inside one paragraph and obeys `can_open` and `can_close`, so
/// `5 * 3`, `my_var` and a stray `*` leave the text as it is.
fn find_pairs(text: &str, delim: &str, protected: &Ranges) -> Vec<(usize, usize, usize, usize)> {
    let d = delim.len();
    let mut out = Vec::new();
    let mut i = 0;
    'outer: while i < text.len() {
        if !text.is_char_boundary(i) {
            i += 1;
            continue;
        }
        if protected.covers(i) {
            i += 1;
            continue;
        }
        if is_double_run(text, i, delim) {
            i += 1;
            continue;
        }
        if !text[i..].starts_with(delim) {
            i += 1;
            continue;
        }
        let open_s = i;
        let open_e = i + d;
        if !can_open(text, open_s, open_e, delim) {
            i = open_e;
            continue;
        }
        let limit = paragraph_end(text, open_e);
        let mut j = open_e;
        while j < limit {
            if !text.is_char_boundary(j) {
                j += 1;
                continue;
            }
            if protected.covers(j) {
                j += 1;
                continue;
            }
            if (delim == "*" && text[j..].starts_with("**"))
                || (delim == "_" && text[j..].starts_with("__"))
            {
                j += 2;
                continue;
            }
            if j > open_e && text[j..].starts_with(delim) && can_close(text, j, j + d, delim) {
                out.push((open_s, open_e, j, j + d));
                i = j + d;
                continue 'outer;
            }
            j += 1;
        }
        i = open_e;
    }
    out
}

fn is_double_run(text: &str, i: usize, delim: &str) -> bool {
    match delim {
        "*" => text[i..].starts_with("**") || (i > 0 && text.as_bytes().get(i - 1) == Some(&b'*')),
        "_" => text[i..].starts_with("__") || (i > 0 && text.as_bytes().get(i - 1) == Some(&b'_')),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_web_and_mail_links_open() {
        assert_eq!(
            checked_url("https://example.com/a").unwrap(),
            "https://example.com/a"
        );
        assert_eq!(
            checked_url("HTTP://example.com").unwrap(),
            "HTTP://example.com"
        );
        assert_eq!(
            checked_url("www.example.com").unwrap(),
            "https://www.example.com"
        );
        assert_eq!(
            checked_url("mailto:a@example.com").unwrap(),
            "mailto:a@example.com"
        );
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "obsidian://open?vault=x",
            "ssh://host",
            "smb://host/share",
            " file:///x",
            "notes.md",
            "../secret",
            "",
        ] {
            assert!(checked_url(bad).is_err(), "{bad}");
        }
        assert!(checked_url("file:///x").unwrap_err().contains("\"file:\""));
        assert_eq!(uri_scheme("1http://x"), None);
        assert_eq!(uri_scheme("svn+ssh://x").as_deref(), Some("svn+ssh"));
    }

    use super::*;

    #[test]
    fn ranges_cover_what_was_added_in_any_order() {
        let mut r = Ranges::default();
        r.extend([(10, 12), (2, 5)]);
        r.extend([(4, 8), (12, 13)]);
        let covered: Vec<usize> = (0..15).filter(|&i| r.covers(i)).collect();
        assert_eq!(covered, [2, 3, 4, 5, 6, 7, 10, 11, 12]);
    }

    #[test]
    fn a_char_index_agrees_with_byte_to_char() {
        for text in ["", "abc", "caf\u{e9} \u{1f600} x\n"] {
            let index = CharIndex::new(text);
            for byte in 0..text.len() + 2 {
                assert_eq!(
                    index.char_at(byte),
                    byte_to_char(text, byte),
                    "{text:?} {byte}"
                );
            }
        }
    }

    fn kinds(text: &str, caret: usize) -> Vec<(usize, usize, StyleKind)> {
        style_spans(text, caret)
            .into_iter()
            .map(|s| (s.start, s.end, s.kind))
            .collect()
    }

    fn hidden_markers(text: &str, caret: usize) -> Vec<(usize, usize)> {
        style_spans(text, caret)
            .into_iter()
            .filter_map(|s| match s.kind {
                StyleKind::Marker { hidden: true } => Some((s.start, s.end)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn heading_hides_hashes_when_caret_on_body() {
        let text = "# Title\nbody";
        let spans = kinds(text, text.find("body").unwrap());
        assert!(spans.contains(&(0, 2, StyleKind::Marker { hidden: true })));
        assert!(spans.contains(&(2, 7, StyleKind::Heading { level: 1 })));
    }

    #[test]
    fn heading_shows_hashes_when_caret_on_heading() {
        let text = "# Title\nbody";
        let spans = kinds(text, 2);
        assert!(spans.contains(&(0, 2, StyleKind::Marker { hidden: false })));
        assert!(spans.contains(&(2, 7, StyleKind::Heading { level: 1 })));
    }

    #[test]
    fn hash_in_paragraph_is_not_heading() {
        // Line 1 is the display-only headline; the `#` on line 3 must not be one.
        let spans = kinds("Title\n\nSee #1 later", 0);
        let headings: Vec<_> = spans
            .iter()
            .filter(|(_, _, k)| matches!(k, StyleKind::Heading { .. }))
            .collect();
        assert_eq!(headings.len(), 1);
        assert_eq!((headings[0].0, headings[0].1), (0, 5));
    }

    #[test]
    fn incomplete_bold_is_unstyled() {
        let spans = kinds("Title\n\n**foo", 0);
        assert!(!spans
            .iter()
            .any(|(_, _, k)| matches!(k, StyleKind::Bold | StyleKind::Marker { .. })));
    }

    #[test]
    fn closed_bold_hides_markers_when_caret_outside() {
        let text = "x**hi**y";
        assert_eq!(hidden_markers(text, 0), vec![(1, 3), (5, 7)]);
        let spans = kinds(text, 0);
        assert!(spans.contains(&(3, 5, StyleKind::Bold)));
    }

    #[test]
    fn closed_bold_shows_markers_when_caret_inside() {
        let text = "x**hi**y";
        assert!(hidden_markers(text, 3).is_empty());
        let spans = kinds(text, 3);
        assert!(spans.contains(&(1, 3, StyleKind::Marker { hidden: false })));
        assert!(spans.contains(&(5, 7, StyleKind::Marker { hidden: false })));
    }

    #[test]
    fn italic_star_hides_markers_outside() {
        let text = "a*b*c";
        assert_eq!(hidden_markers(text, 0), vec![(1, 2), (3, 4)]);
        assert!(kinds(text, 0).contains(&(2, 3, StyleKind::Italic)));
    }

    #[test]
    fn nested_bold_italic() {
        let text = "x**bold *italic***";
        let caret = 0;
        let spans = kinds(text, caret);
        assert!(spans.iter().any(|(_, _, k)| *k == StyleKind::Bold));
        assert!(spans.iter().any(|(_, _, k)| *k == StyleKind::Italic));
        assert!(hidden_markers(text, caret).len() >= 4);
    }

    #[test]
    fn utf8_bold() {
        let text = "x**café**y";
        let content = text.find("café").unwrap();
        let end = content + "café".len();
        assert!(kinds(text, 0).contains(&(content, end, StyleKind::Bold)));
        assert_eq!(hidden_markers(text, 0), vec![(1, 3), (end, end + 2)]);
    }

    #[test]
    fn link_hides_brackets_when_outside() {
        let text = "see [docs](url) now";
        let open = text.find('[').unwrap();
        let spans = kinds(text, 0);
        assert!(spans.contains(&(open + 1, open + 5, StyleKind::Link)));
        assert!(hidden_markers(text, 0).contains(&(open, open + 1)));
        assert!(hidden_markers(text, 0)
            .iter()
            .any(|(s, e)| *s > open && *e > *s));
    }

    #[test]
    fn incomplete_link_is_unstyled() {
        assert!(!kinds("[text](url", 0)
            .iter()
            .any(|(_, _, k)| matches!(k, StyleKind::Link)));
    }

    #[test]
    fn bare_urls_are_links_without_trailing_punctuation() {
        let text = "see https://a.io/x_y_z. and (http://b.io/p) ok";
        let urls: Vec<&str> = links(text).iter().map(|l| &text[l.start..l.end]).collect();
        assert_eq!(urls, vec!["https://a.io/x_y_z", "http://b.io/p"]);
        // No italic from the underscores inside the URL.
        assert!(!kinds(text, 0).iter().any(|k| k.2 == StyleKind::Italic));
        assert!(kinds(text, 0)
            .iter()
            .any(|k| k.2 == StyleKind::Link && &text[k.0..k.1] == "https://a.io/x_y_z"));
    }

    #[test]
    fn bare_urls_keep_balanced_parens_and_skip_code() {
        let text = "https://w.org/A_(b) `https://code.io` xhttps://no";
        let urls: Vec<String> = links(text).into_iter().map(|l| l.url).collect();
        assert_eq!(urls, vec!["https://w.org/A_(b)".to_string()]);
    }

    #[test]
    fn links_are_found_with_their_spans_and_made_openable() {
        let text = "[docs](https://d.io) and www.x.io and https://e.io";
        let found = links(text);
        let spans: Vec<_> = found
            .iter()
            .map(|l| (l.start, l.end, l.url.as_str()))
            .collect();
        assert_eq!(spans, [(0, 20, "https://d.io"), (38, 50, "https://e.io")]);
        assert_eq!(openable_url("www.x.io"), "https://www.x.io");
        assert_eq!(openable_url("https://e.io"), "https://e.io");
    }

    #[test]
    fn bold_inside_a_link_label_still_styles() {
        let text = "[**b**](https://u.io)";
        assert!(kinds(text, 30).iter().any(|k| k.2 == StyleKind::Bold));
    }

    #[test]
    fn inline_code_keeps_backticks_visible() {
        let text = "use `x` here";
        let start = text.find('`').unwrap();
        let spans = kinds(text, 0);
        assert!(spans.contains(&(start, start + 3, StyleKind::Code)));
        assert!(hidden_markers(text, 0).is_empty());
    }

    #[test]
    fn list_marker_is_never_hidden() {
        let spans = kinds("- hello", 6);
        assert!(spans.contains(&(0, 2, StyleKind::ListMarker)));
        assert!(hidden_markers("- hello", 6).is_empty());
    }

    #[test]
    fn blockquote_marker_is_never_hidden() {
        let spans = kinds("> hello", 6);
        assert!(spans.iter().any(|(_, _, k)| *k == StyleKind::Quote));
        assert!(hidden_markers("> hello", 6).is_empty());
    }

    #[test]
    fn snap_caret_skips_hidden_open_marker() {
        let text = "x**hi**y";
        assert_eq!(snap_caret(text, 0, 1), 3);
    }

    #[test]
    fn snap_caret_skips_hidden_close_marker() {
        let text = "x**hi**y";
        assert_eq!(snap_caret(text, 8, 6), 5);
    }

    #[test]
    fn snap_caret_allows_edit_when_inside() {
        let text = "x**hi**y";
        assert_eq!(snap_caret(text, 3, 2), 2);
    }

    #[test]
    fn heading_scales() {
        assert_eq!(heading_scale(1), 1.75);
        assert_eq!(heading_scale(2), 1.4);
        assert_eq!(heading_scale(3), 1.2);
        assert_eq!(heading_scale(6), 1.1);
    }

    #[test]
    fn side_margin_narrow_capture() {
        assert_eq!(editor_side_margin(640, EDITOR_MAX_WIDTH), 48);
    }

    #[test]
    fn side_margin_wide_pane_centers_column() {
        let pane = 1600;
        let side = editor_side_margin(pane, EDITOR_MAX_WIDTH);
        assert_eq!(side, (pane - EDITOR_MAX_WIDTH) / 2);
        assert_eq!(pane - 2 * side, EDITOR_MAX_WIDTH);
    }

    #[test]
    fn side_margin_grows_with_the_viewport() {
        assert!(editor_side_margin(1400, 800) < editor_side_margin(1800, 800));
        // Just past the cap: the column fills the pane minus the gutters.
        assert_eq!(editor_side_margin(880, 800), 48);
    }

    #[test]
    fn side_margin_tiny_pane_never_goes_negative() {
        assert_eq!(editor_side_margin(60, 800), 30);
        assert_eq!(editor_side_margin(0, 800), 0);
    }

    #[test]
    fn byte_char_roundtrip_utf8() {
        let text = "café";
        let byte = char_to_byte(text, 3);
        assert_eq!(&text[..byte], "caf");
        assert_eq!(byte_to_char(text, byte), 3);
        assert_eq!(byte_to_char(text, text.len()), 4);
    }

    #[test]
    fn headline_is_the_plain_first_line() {
        assert_eq!(headline_span("Grocery\n\nmilk\n"), Some((0, 7)));
        assert_eq!(headline_span("  Grocery  \nmilk\n"), Some((0, 11)));
        assert_eq!(headline_span("Grocery\r\nmilk\r\n"), Some((0, 7)));
    }

    #[test]
    fn only_line_one_is_ever_the_headline() {
        assert_eq!(headline_span("\n\nGrocery\nmilk\n"), None);
        assert_eq!(headline_span("\nGrocery\n"), None);
        assert_eq!(headline_span(""), None);
        assert_eq!(headline_span("---\ntags: [a]\n---\n\nGrocery\n"), None);
    }

    #[test]
    fn headline_skips_frontmatter() {
        let md = "---\ntags: [a]\n---\nGrocery\n";
        let (s, e) = headline_span(md).unwrap();
        assert_eq!(&md[s..e], "Grocery");
    }

    #[test]
    fn no_headline_for_headings_lists_quotes_fences_or_numbers() {
        assert_eq!(headline_span("# Grocery\n"), None);
        assert_eq!(headline_span("- item\n"), None);
        assert_eq!(headline_span("* item\n"), None);
        assert_eq!(headline_span("+ item\n"), None);
        assert_eq!(headline_span("> quote\n"), None);
        assert_eq!(headline_span("```\ncode\n```\n"), None);
        assert_eq!(headline_span("~~~\ncode\n~~~\n"), None);
        assert_eq!(headline_span("1. first\n"), None);
        assert_eq!(headline_span("12) first\n"), None);
        assert_eq!(headline_span("---\ntags: [a]\n---\n# Real\n"), None);
        assert_eq!(headline_span(""), None);
        assert_eq!(headline_span("   \n\n"), None);
    }

    #[test]
    fn headline_length_boundary_is_80_chars() {
        let eighty = "é".repeat(80);
        assert_eq!(headline_span(&eighty), Some((0, eighty.len())));
        let eighty_one = "é".repeat(81);
        assert_eq!(headline_span(&eighty_one), None);
    }

    #[test]
    fn style_spans_emit_one_h1_for_a_plain_first_line_and_no_marker() {
        let spans = style_spans("Grocery\n\nmilk\n", 0);
        let headings: Vec<_> = spans
            .iter()
            .filter(|s| s.kind == StyleKind::Heading { level: 1 })
            .collect();
        assert_eq!(headings.len(), 1);
        assert_eq!((headings[0].start, headings[0].end), (0, 7));
        assert!(!spans
            .iter()
            .any(|s| matches!(s.kind, StyleKind::Marker { .. })));
    }

    #[test]
    fn style_spans_do_not_double_style_a_real_heading() {
        let spans = style_spans("# Grocery\n\nmilk\n", 20);
        let headings: Vec<_> = spans
            .iter()
            .filter(|s| matches!(s.kind, StyleKind::Heading { .. }))
            .collect();
        assert_eq!(headings.len(), 1);
    }

    fn inline_kinds(text: &str) -> Vec<(usize, usize, StyleKind)> {
        // The caret sits past the end, so no marker is revealed by it.
        style_spans(text, usize::MAX)
            .into_iter()
            .filter(|s| {
                matches!(
                    s.kind,
                    StyleKind::Italic | StyleKind::Bold | StyleKind::Code
                )
            })
            .map(|s| (s.start, s.end, s.kind))
            .collect()
    }

    #[test]
    fn ordinary_underscores_stars_and_backticks_are_left_alone() {
        for text in [
            "my_var and other_var",
            "snake_case_name is fine",
            "5 * 3 = 15\n\nand later 2 * 2",
            "a * b * c",
            "one *star here\n\nand another* there",
            "a lone ` backtick\n\nnext paragraph has `one` pair",
        ] {
            let found = inline_kinds(text);
            let allowed: Vec<_> = found
                .iter()
                .filter(|(start, _, _)| !text[*start..].starts_with("`one`"))
                .collect();
            assert!(allowed.is_empty(), "{text:?} -> {found:?}");
        }
        // The real pair in the last text is still code.
        let text = "a lone ` backtick\n\nnext paragraph has `one` pair";
        assert!(inline_kinds(text)
            .iter()
            .any(|(_, _, k)| *k == StyleKind::Code));
    }

    #[test]
    fn real_emphasis_still_styles() {
        for (text, kind) in [
            ("an *italic* word", StyleKind::Italic),
            ("an _italic_ word", StyleKind::Italic),
            ("a **bold** word", StyleKind::Bold),
            ("a __bold__ word", StyleKind::Bold),
            ("*two words* here", StyleKind::Italic),
            ("soft *wrapped\nline* ok", StyleKind::Italic),
            ("in*side*word", StyleKind::Italic),
        ] {
            assert!(
                inline_kinds(text).iter().any(|(_, _, k)| *k == kind),
                "{text:?} -> {:?}",
                inline_kinds(text)
            );
        }
    }

    #[test]
    fn paragraph_end_stops_at_a_blank_line() {
        assert_eq!(paragraph_end("ab\ncd\n\nef", 0), 5);
        assert_eq!(paragraph_end("ab\ncd\n  \nef", 0), 5);
        assert_eq!(paragraph_end("ab\ncd", 0), 5);
        assert_eq!(paragraph_end("ab\n", 0), 2);
    }
}
