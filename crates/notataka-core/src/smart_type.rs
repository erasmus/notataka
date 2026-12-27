//! Smart typing for the Markdown editor: list continuation on Enter,
//! checkbox shorthand, backtick pairing and code fences, list indenting.
//!
//! Every function takes the whole buffer plus caret or selection offsets in
//! Unicode scalar counts (matching `wrap_selection`) and returns an [`Edit`]
//! that replaces one range, or `None` when the key should behave normally.

/// One replacement in the buffer and the selection to leave afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub select_start: usize,
    pub select_end: usize,
}

impl Edit {
    fn insert(at: usize, text: String, caret: usize) -> Self {
        Edit {
            start: at,
            end: at,
            text,
            select_start: caret,
            select_end: caret,
        }
    }

    fn replace(start: usize, end: usize, text: String, caret: usize) -> Self {
        Edit {
            start,
            end,
            text,
            select_start: caret,
            select_end: caret,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Marker {
    Bullet(char),
    Number { n: u64, delim: char },
    Task { bullet: char },
}

/// A list prefix at the start of a line: indent, marker, and the char length
/// of the whole prefix including the trailing space.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ListPrefix {
    indent: String,
    marker: Marker,
    len: usize,
}

impl ListPrefix {
    fn next(&self) -> String {
        let marker = match &self.marker {
            Marker::Bullet(c) => format!("{c} "),
            Marker::Number { n, delim } => format!("{}{delim} ", n + 1),
            Marker::Task { bullet } => format!("{bullet} [ ] "),
        };
        format!("{}{marker}", self.indent)
    }
}

fn parse_list_prefix(line: &[char]) -> Option<ListPrefix> {
    let indent_len = line
        .iter()
        .take_while(|c| **c == ' ' || **c == '\t')
        .count();
    let indent: String = line[..indent_len].iter().collect();
    let rest = &line[indent_len..];
    let first = *rest.first()?;
    if matches!(first, '-' | '*' | '+') {
        if rest.get(1) != Some(&' ') {
            return None;
        }
        let task = rest.get(2) == Some(&'[')
            && matches!(rest.get(3), Some(' ') | Some('x') | Some('X'))
            && rest.get(4) == Some(&']')
            && rest.get(5) == Some(&' ');
        return Some(if task {
            ListPrefix {
                indent,
                marker: Marker::Task { bullet: first },
                len: indent_len + 6,
            }
        } else {
            ListPrefix {
                indent,
                marker: Marker::Bullet(first),
                len: indent_len + 2,
            }
        });
    }
    let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let delim = *rest.get(digits)?;
    if !matches!(delim, '.' | ')') || rest.get(digits + 1) != Some(&' ') {
        return None;
    }
    let n: u64 = rest[..digits].iter().collect::<String>().parse().ok()?;
    Some(ListPrefix {
        indent,
        marker: Marker::Number { n, delim },
        len: indent_len + digits + 2,
    })
}

/// Char range `[start, end)` of the line holding `caret`, excluding its `\n`.
fn line_bounds(chars: &[char], caret: usize) -> (usize, usize) {
    let caret = caret.min(chars.len());
    let start = chars[..caret]
        .iter()
        .rposition(|c| *c == '\n')
        .map_or(0, |i| i + 1);
    let end = chars[caret..]
        .iter()
        .position(|c| *c == '\n')
        .map_or(chars.len(), |i| caret + i);
    (start, end)
}

fn is_fence_line(line: &[char]) -> bool {
    let s: String = line.iter().collect();
    s.trim_start().starts_with("```")
}

/// True when the line holding `caret` is inside or on a ``` fence.
fn in_fence(chars: &[char], caret: usize) -> bool {
    let (line_start, line_end) = line_bounds(chars, caret);
    if is_fence_line(&chars[line_start..line_end]) {
        return true;
    }
    let mut open = false;
    for line in chars[..line_start].split(|c| *c == '\n') {
        if is_fence_line(line) {
            open = !open;
        }
    }
    open
}

/// Enter on a list line continues the list; on an empty item it removes the
/// marker instead, leaving a plain line. Numbered items that follow at the
/// same indent are renumbered to stay in sequence.
pub fn enter(text: &str, caret: usize) -> Option<Edit> {
    let chars: Vec<char> = text.chars().collect();
    let caret = caret.min(chars.len());
    if in_fence(&chars, caret) {
        return None;
    }
    let (line_start, line_end) = line_bounds(&chars, caret);
    let line = &chars[line_start..line_end];
    let prefix = parse_list_prefix(line)?;
    if caret < line_start + prefix.len {
        return None;
    }
    let empty = line[prefix.len..].iter().all(|c| c.is_whitespace());
    if empty {
        let (tail, tail_end) = match prefix.marker {
            Marker::Number { n, delim } => renumbered_tail(&chars, line_end, &prefix, n, delim),
            _ => (String::new(), line_end),
        };
        return Some(Edit::replace(line_start, tail_end, tail, line_start));
    }
    let insert = format!("\n{}", prefix.next());
    let after = caret + insert.chars().count();
    let (tail, tail_end) = match prefix.marker {
        Marker::Number { n, delim } => renumbered_tail(&chars, line_end, &prefix, n + 2, delim),
        _ => (String::new(), line_end),
    };
    let rest: String = chars[caret..line_end].iter().collect();
    Some(Edit::replace(
        caret,
        tail_end,
        format!("{insert}{rest}{tail}"),
        after,
    ))
}

/// The lines after `line_end` that belong to the same numbered list (same
/// indent and delimiter, nested lines passed through), renumbered from
/// `first`. Returns the replacement text (starting with `\n` when non-empty)
/// and the char offset it runs to. Stops at a blank line or anything else.
fn renumbered_tail(
    chars: &[char],
    line_end: usize,
    prefix: &ListPrefix,
    first: u64,
    delim: char,
) -> (String, usize) {
    let mut out = String::new();
    let mut end = line_end;
    let mut n = first;
    let mut pos = line_end;
    while pos < chars.len() && chars[pos] == '\n' {
        let (ls, le) = line_bounds(chars, pos + 1);
        let line = &chars[ls..le];
        let indent_len = line
            .iter()
            .take_while(|c| **c == ' ' || **c == '\t')
            .count();
        let indent: String = line[..indent_len].iter().collect();
        if line.iter().all(|c| c.is_whitespace()) {
            break;
        }
        match parse_list_prefix(line) {
            Some(ListPrefix {
                marker: Marker::Number { delim: d, .. },
                len,
                ..
            }) if indent == prefix.indent && d == delim => {
                out.push('\n');
                out.push_str(&indent);
                out.push_str(&format!("{n}{delim} "));
                out.extend(line[len..].iter());
                n += 1;
            }
            _ if indent.len() > prefix.indent.len() => {
                out.push('\n');
                out.extend(line.iter());
            }
            _ => break,
        }
        end = le;
        pos = le;
    }
    if n == first {
        return (String::new(), line_end);
    }
    (out, end)
}

/// Backspace right after a list marker removes the marker: a checkbox
/// becomes a plain bullet, a bullet or number becomes indent only.
pub fn backspace(text: &str, caret: usize) -> Option<Edit> {
    let chars: Vec<char> = text.chars().collect();
    let caret = caret.min(chars.len());
    if in_fence(&chars, caret) {
        return None;
    }
    let (line_start, line_end) = line_bounds(&chars, caret);
    let prefix = parse_list_prefix(&chars[line_start..line_end])?;
    if caret != line_start + prefix.len {
        return None;
    }
    let indent_end = line_start + prefix.indent.chars().count();
    let replacement = match prefix.marker {
        Marker::Task { bullet } => format!("{bullet} "),
        _ => String::new(),
    };
    let after = indent_end + replacement.chars().count();
    Some(Edit::replace(indent_end, caret, replacement, after))
}

/// Space after `[]`, `[ ]`, or `[x]` at the start of a line (after an optional
/// bullet) turns it into a checkbox item.
pub fn space(text: &str, caret: usize) -> Option<Edit> {
    let chars: Vec<char> = text.chars().collect();
    let caret = caret.min(chars.len());
    if in_fence(&chars, caret) {
        return None;
    }
    let (line_start, _) = line_bounds(&chars, caret);
    let before = &chars[line_start..caret];
    let indent_len = before
        .iter()
        .take_while(|c| **c == ' ' || **c == '\t')
        .count();
    let mut rest = &before[indent_len..];
    let bullet = match (rest.first(), rest.get(1)) {
        (Some(b @ ('-' | '*' | '+')), Some(' ')) => {
            rest = &rest[2..];
            *b
        }
        _ => '-',
    };
    let checked = match rest {
        ['[', ']'] | ['[', ' ', ']'] => false,
        ['[', 'x', ']'] | ['[', 'X', ']'] => true,
        _ => return None,
    };
    let mark = if checked { 'x' } else { ' ' };
    let replacement = format!("{bullet} [{mark}] ");
    let from = line_start + indent_len;
    let after = from + replacement.chars().count();
    Some(Edit::replace(from, caret, replacement, after))
}

/// Backtick pairs itself, skips over a closing backtick, wraps a selection,
/// and turns a line of two backticks into a fenced code block.
pub fn backtick(text: &str, start: usize, end: usize) -> Option<Edit> {
    let chars: Vec<char> = text.chars().collect();
    let start = start.min(chars.len());
    let end = end.min(chars.len()).max(start);
    if in_fence(&chars, start) {
        return None;
    }
    if end > start {
        let mid: String = chars[start..end].iter().collect();
        return Some(Edit {
            start,
            end,
            text: format!("`{mid}`"),
            select_start: start + 1,
            select_end: end + 1,
        });
    }
    let (line_start, line_end) = line_bounds(&chars, start);
    let before = &chars[line_start..start];
    let after = &chars[start..line_end];
    let open_before = before.iter().filter(|c| **c == '`').count() % 2 == 1;
    if open_before {
        if after.first() == Some(&'`') {
            return Some(Edit::insert(start, String::new(), start + 1));
        }
        return None;
    }
    let body: String = before.iter().collect();
    if body.trim_start() == "``" && after.iter().all(|c| c.is_whitespace()) {
        let indent: String = before.iter().take_while(|c| c.is_whitespace()).collect();
        let fence = format!("{indent}```\n{indent}\n{indent}```");
        let caret = line_start + indent.chars().count() * 2 + 4;
        return Some(Edit::replace(line_start, line_end, fence, caret));
    }
    Some(Edit::insert(start, "``".to_string(), start + 1))
}

const INDENT: &str = "  ";

/// Tab on a list line indents it (and every other line the selection
/// touches) by two spaces; Shift+Tab removes up to two leading spaces or a tab.
pub fn tab(text: &str, start: usize, end: usize, back: bool) -> Option<Edit> {
    let chars: Vec<char> = text.chars().collect();
    let start = start.min(chars.len());
    let end = end.min(chars.len()).max(start);
    if in_fence(&chars, start) {
        return None;
    }
    let (first_start, _) = line_bounds(&chars, start);
    let last_caret = if end > start && chars.get(end - 1) == Some(&'\n') {
        end - 1
    } else {
        end
    };
    let (_, last_end) = line_bounds(&chars, last_caret);
    parse_list_prefix(&chars[first_start..line_bounds(&chars, start).1])?;
    let mut out = String::new();
    let mut new_start = start;
    let mut new_end = end;
    let mut end_done = false;
    let mut cum: i64 = 0;
    let mut pos = first_start;
    for line in chars[first_start..last_end].split(|c| *c == '\n') {
        let line_start = pos;
        let (delta, body): (i64, String) = if back {
            let strip = if line.first() == Some(&'\t') {
                1
            } else {
                line.iter().take(2).take_while(|c| **c == ' ').count()
            };
            (-(strip as i64), line[strip..].iter().collect())
        } else {
            (
                INDENT.len() as i64,
                format!("{INDENT}{}", line.iter().collect::<String>()),
            )
        };
        if line_start > first_start {
            out.push('\n');
        }
        out.push_str(&body);
        let shift = |off: usize| -> usize {
            let base = (line_start as i64 + cum) as usize;
            if delta < 0 && off < line_start + (-delta) as usize {
                base
            } else {
                (off as i64 + cum + delta) as usize
            }
        };
        if start >= line_start && start <= line_start + line.len() {
            new_start = shift(start);
        }
        if end >= line_start && end <= line_start + line.len() {
            new_end = shift(end);
            end_done = true;
        }
        cum += delta;
        pos += line.len() + 1;
    }
    if !end_done {
        new_end = (end as i64 + cum) as usize;
    }
    Some(Edit {
        start: first_start,
        end: last_end,
        text: out,
        select_start: new_start,
        select_end: new_end.max(new_start),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, edit: &Edit) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut out: String = chars[..edit.start].iter().collect();
        out.push_str(&edit.text);
        out.extend(chars[edit.end..].iter());
        out
    }

    fn run(text: &str, edit: Option<Edit>) -> (String, usize, usize) {
        let edit = edit.expect("expected an edit");
        (apply(text, &edit), edit.select_start, edit.select_end)
    }

    #[test]
    fn enter_continues_bullet() {
        let (out, s, _) = run("- one", enter("- one", 5));
        assert_eq!(out, "- one\n- ");
        assert_eq!(s, 8);
    }

    #[test]
    fn enter_continues_star_and_plus() {
        assert_eq!(run("* a", enter("* a", 3)).0, "* a\n* ");
        assert_eq!(run("+ a", enter("+ a", 3)).0, "+ a\n+ ");
    }

    #[test]
    fn enter_keeps_indent() {
        let (out, s, _) = run("  - one", enter("  - one", 7));
        assert_eq!(out, "  - one\n  - ");
        assert_eq!(s, 12);
    }

    #[test]
    fn enter_increments_number() {
        let (out, s, _) = run("9. x", enter("9. x", 4));
        assert_eq!(out, "9. x\n10. ");
        assert_eq!(s, 9);
        assert_eq!(run("1) x", enter("1) x", 4)).0, "1) x\n2) ");
    }

    #[test]
    fn enter_continues_task_unchecked() {
        assert_eq!(run("- [x] a", enter("- [x] a", 7)).0, "- [x] a\n- [ ] ");
        assert_eq!(run("- [ ] a", enter("- [ ] a", 7)).0, "- [ ] a\n- [ ] ");
    }

    #[test]
    fn enter_renumbers_following_items() {
        let text = "1. a\n2. b\n3. c";
        let (out, s, _) = run(text, enter(text, 4));
        assert_eq!(out, "1. a\n2. \n3. b\n4. c");
        assert_eq!(s, 8);
    }

    #[test]
    fn enter_renumber_passes_nested_and_stops_at_blank() {
        let text = "1. a\n   - x\n2. b\n\n3. z";
        let (out, _, _) = run(text, enter(text, 4));
        assert_eq!(out, "1. a\n2. \n   - x\n3. b\n\n3. z");
    }

    #[test]
    fn enter_renumber_keeps_other_delimiter_and_indent() {
        let text = "1. a\n2) b";
        assert_eq!(run(text, enter(text, 4)).0, "1. a\n2. \n2) b");
        let text = "  1. a\n1. b";
        assert_eq!(run(text, enter(text, 6)).0, "  1. a\n  2. \n1. b");
    }

    #[test]
    fn enter_mid_numbered_item_splits_and_renumbers() {
        let text = "1. ab\n2. c";
        let (out, s, _) = run(text, enter(text, 4));
        assert_eq!(out, "1. a\n2. b\n3. c");
        assert_eq!(s, 8);
    }

    #[test]
    fn enter_on_empty_numbered_item_renumbers_rest() {
        let text = "1. a\n2. \n3. b";
        let (out, s, _) = run(text, enter(text, 8));
        assert_eq!(out, "1. a\n\n2. b");
        assert_eq!(s, 5);
    }

    #[test]
    fn backspace_after_marker_removes_it() {
        let (out, s, _) = run("- a", backspace("- a", 2));
        assert_eq!(out, "a");
        assert_eq!(s, 0);
        let (out, s, _) = run("  3. a", backspace("  3. a", 5));
        assert_eq!(out, "  a");
        assert_eq!(s, 2);
    }

    #[test]
    fn backspace_after_checkbox_leaves_bullet() {
        let (out, s, _) = run("- [ ] a", backspace("- [ ] a", 6));
        assert_eq!(out, "- a");
        assert_eq!(s, 2);
    }

    #[test]
    fn backspace_elsewhere_is_plain() {
        assert!(backspace("- a", 3).is_none());
        assert!(backspace("- a", 1).is_none());
        assert!(backspace("a", 1).is_none());
        assert!(backspace("```\n- a", 6).is_none());
    }

    #[test]
    fn enter_mid_item_splits() {
        let (out, s, _) = run("- ab", enter("- ab", 3));
        assert_eq!(out, "- a\n- b");
        assert_eq!(s, 6);
    }

    #[test]
    fn enter_on_empty_item_exits_list() {
        let (out, s, _) = run("- a\n- ", enter("- a\n- ", 6));
        assert_eq!(out, "- a\n");
        assert_eq!(s, 4);
        let (out, s, _) = run("- [ ] \nz", enter("- [ ] \nz", 6));
        assert_eq!(out, "\nz");
        assert_eq!(s, 0);
    }

    #[test]
    fn enter_inside_marker_is_plain() {
        assert!(enter("- a", 1).is_none());
        assert!(enter("- a", 0).is_none());
    }

    #[test]
    fn enter_on_plain_line_is_plain() {
        assert!(enter("hello", 5).is_none());
        assert!(enter("-hello", 6).is_none());
        assert!(enter("", 0).is_none());
    }

    #[test]
    fn enter_inside_fence_is_plain() {
        assert!(enter("```\n- a", 7).is_none());
        assert!(enter("```\n- a\n```", 7).is_none());
        assert_eq!(
            run("```\n```\n- a", enter("```\n```\n- a", 11)).0,
            "```\n```\n- a\n- "
        );
    }

    #[test]
    fn enter_utf8() {
        let (out, s, _) = run("- café", enter("- café", 6));
        assert_eq!(out, "- café\n- ");
        assert_eq!(s, 9);
    }

    #[test]
    fn space_makes_checkbox() {
        let (out, s, _) = run("[]", space("[]", 2));
        assert_eq!(out, "- [ ] ");
        assert_eq!(s, 6);
        assert_eq!(run("[ ]", space("[ ]", 3)).0, "- [ ] ");
        assert_eq!(run("[x]", space("[x]", 3)).0, "- [x] ");
    }

    #[test]
    fn space_keeps_bullet_and_indent() {
        let (out, s, _) = run("  * []", space("  * []", 6));
        assert_eq!(out, "  * [ ] ");
        assert_eq!(s, 8);
    }

    #[test]
    fn space_only_at_line_start() {
        assert!(space("a []", 4).is_none());
        assert!(space("[]a", 3).is_none());
        assert!(space("- a", 3).is_none());
    }

    #[test]
    fn backtick_pairs_and_skips() {
        let (out, s, _) = run("", backtick("", 0, 0));
        assert_eq!(out, "``");
        assert_eq!(s, 1);
        let (out, s, _) = run("`a`", backtick("`a`", 2, 2));
        assert_eq!(out, "`a`");
        assert_eq!(s, 3);
    }

    #[test]
    fn backtick_closing_manually_is_plain() {
        assert!(backtick("`a", 2, 2).is_none());
    }

    #[test]
    fn backtick_wraps_selection() {
        let (out, s, e) = run("ab", backtick("ab", 0, 2));
        assert_eq!(out, "`ab`");
        assert_eq!((s, e), (1, 3));
    }

    #[test]
    fn backtick_third_makes_fence() {
        let (out, s, _) = run("x\n``", backtick("x\n``", 4, 4));
        assert_eq!(out, "x\n```\n\n```");
        assert_eq!(s, 6);
        let (out, s, _) = run("  ``", backtick("  ``", 4, 4));
        assert_eq!(out, "  ```\n  \n  ```");
        assert_eq!(s, 8);
    }

    #[test]
    fn backtick_inside_fence_is_plain() {
        assert!(backtick("```\na", 5, 5).is_none());
    }

    #[test]
    fn tab_indents_list_line() {
        let (out, s, _) = run("- a", tab("- a", 3, 3, false));
        assert_eq!(out, "  - a");
        assert_eq!(s, 5);
    }

    #[test]
    fn tab_outdents_list_line() {
        let (out, s, _) = run("  - a", tab("  - a", 5, 5, true));
        assert_eq!(out, "- a");
        assert_eq!(s, 3);
        let (out, s, _) = run("\t- a", tab("\t- a", 0, 0, true));
        assert_eq!(out, "- a");
        assert_eq!(s, 0);
        assert_eq!(run("- a", tab("- a", 1, 1, true)).0, "- a");
    }

    #[test]
    fn tab_outdent_caret_inside_removed_indent() {
        let (out, s, _) = run("  - a", tab("  - a", 1, 1, true));
        assert_eq!(out, "- a");
        assert_eq!(s, 0);
    }

    #[test]
    fn tab_indents_selected_lines() {
        let text = "- a\n- b\nc";
        let (out, s, e) = run(text, tab(text, 1, 5, false));
        assert_eq!(out, "  - a\n  - b\nc");
        assert_eq!((s, e), (3, 9));
    }

    #[test]
    fn tab_selection_ending_at_line_start_skips_that_line() {
        let text = "- a\n- b";
        let (out, _, e) = run(text, tab(text, 0, 4, false));
        assert_eq!(out, "  - a\n- b");
        assert_eq!(e, 6);
    }

    #[test]
    fn tab_on_plain_line_is_plain() {
        assert!(tab("a", 1, 1, false).is_none());
        assert!(tab("```\n- a", 7, 7, false).is_none());
    }
}
