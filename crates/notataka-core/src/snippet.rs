//! Body preview for list rows. Derived, never written to disk.

use crate::raw::TRANSCRIBING_MARKER;
use crate::title::skip_frontmatter;

pub const NO_ADDITIONAL_TEXT: &str = "No additional text";
const SNIPPET_CHARS: usize = 80;

/// The first non-empty line after the title line, with block markers stripped
/// and clipped to 80 characters. The `## Transcript` heading and the
/// `<date> · <length>` header line under it are skipped so a ramble's
/// snippet is its first spoken words.
pub fn snippet_from_markdown(text: &str) -> String {
    let body = skip_frontmatter(text);
    let mut lines = body.lines().map(str::trim).filter(|l| !l.is_empty());
    let Some(_title) = lines.next() else {
        return NO_ADDITIONAL_TEXT.to_string();
    };
    let mut after_transcript_heading = false;
    for line in lines {
        if crate::transcribe::is_transcript_heading(line) {
            after_transcript_heading = true;
            continue;
        }
        if after_transcript_heading {
            after_transcript_heading = false;
            if crate::transcribe::is_take_header(line) {
                continue;
            }
        }
        if line == TRANSCRIBING_MARKER {
            return TRANSCRIBING_MARKER.to_string();
        }
        if line.starts_with("<!--") && line.ends_with("-->") {
            continue;
        }
        if crate::process::is_transcript_link_line(line) {
            continue;
        }
        let stripped = strip_block_marker(line);
        if stripped.is_empty() {
            continue;
        }
        return stripped.chars().take(SNIPPET_CHARS).collect();
    }
    NO_ADDITIONAL_TEXT.to_string()
}

pub(crate) const PREVIEW_CHARS: usize = 400;
/// Longest stretch of one line looked at. More than the preview holds, since
/// link addresses are left out of it.
const PREVIEW_LINE_CHARS: usize = 2000;

/// Body text for a Library tile: every line after the title line, markup
/// stripped, whitespace collapsed, at most 400 characters. Empty
/// when the note is only a title.
pub fn tile_preview(text: &str) -> String {
    let body = skip_frontmatter(text);
    let mut lines = body.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next().is_none() {
        return String::new();
    }
    let mut out = String::new();
    let mut count = 0usize;
    let mut after_transcript_heading = false;
    for line in lines {
        if crate::transcribe::is_transcript_heading(line) {
            after_transcript_heading = true;
            continue;
        }
        if after_transcript_heading {
            after_transcript_heading = false;
            if crate::transcribe::is_take_header(line) {
                continue;
            }
        }
        if line.starts_with("<!--") && line.ends_with("-->") {
            continue;
        }
        if crate::process::is_transcript_link_line(line) {
            continue;
        }
        if line.starts_with("```") || line.starts_with("~~~") {
            continue;
        }
        // Do not copy a multi-megabyte line whole just to strip markers.
        let head: String = line.chars().take(PREVIEW_LINE_CHARS).collect();
        let stripped = strip_inline_markup(strip_block_marker(&head))
            .replace("**", "")
            .replace('`', "");
        for word in stripped.split_whitespace() {
            // The separator only goes in when a character of the word can follow.
            if count > 0 {
                if count + 1 >= PREVIEW_CHARS {
                    return out;
                }
                out.push(' ');
                count += 1;
            }
            for c in word.chars() {
                if count >= PREVIEW_CHARS {
                    return out;
                }
                out.push(c);
                count += 1;
            }
        }
        if count >= PREVIEW_CHARS {
            break;
        }
    }
    out
}

/// `line` without what the editor hides away from the caret: emphasis marks
/// and all of a link but its label.
fn strip_inline_markup(line: &str) -> String {
    let mut markers: Vec<(usize, usize)> = crate::style::style_spans(line, 0)
        .into_iter()
        .filter(|s| matches!(s.kind, crate::style::StyleKind::Marker { .. }))
        .map(|s| (s.start, s.end))
        .collect();
    markers.sort_unstable();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    for (start, end) in markers {
        if start > at {
            out.push_str(&line[at..start]);
        }
        at = at.max(end);
    }
    out.push_str(&line[at..]);
    out
}

fn strip_block_marker(line: &str) -> &str {
    let mut s = line;
    loop {
        let before = s;
        s = s.trim_start_matches('#').trim_start();
        s = s.trim_start_matches('>').trim_start();
        if let Some(rest) = s.strip_prefix("- [ ]").or_else(|| s.strip_prefix("- [x]")) {
            s = rest.trim_start();
        } else if let Some(rest) = s
            .strip_prefix("- ")
            .or_else(|| s.strip_prefix("* "))
            .or_else(|| s.strip_prefix("+ "))
        {
            s = rest.trim_start();
        }
        if s == before {
            return s.trim();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_the_title_line_and_takes_the_next_non_empty_line() {
        assert_eq!(
            snippet_from_markdown("# Grocery\n\nmilk, eggs\n"),
            "milk, eggs"
        );
        assert_eq!(
            snippet_from_markdown("Grocery\n\nmilk, eggs\n"),
            "milk, eggs"
        );
    }

    #[test]
    fn title_only_is_no_additional_text() {
        assert_eq!(snippet_from_markdown("# Grocery\n"), "No additional text");
        assert_eq!(snippet_from_markdown("Grocery"), "No additional text");
        assert_eq!(snippet_from_markdown("   \n\n"), "No additional text");
    }

    #[test]
    fn skips_frontmatter() {
        assert_eq!(
            snippet_from_markdown("---\ntags: [a]\n---\n# T\n\nbody here\n"),
            "body here"
        );
    }

    #[test]
    fn skips_the_transcript_heading_and_its_header_line() {
        let md = "# Ramble 2026-09-26 14:30\n\n## Transcript\n\n2026-09-26 14:30 · 6:30\n\nOkay so here we go\n";
        assert_eq!(snippet_from_markdown(md), "Okay so here we go");
    }

    #[test]
    fn in_progress_transcript_shows_the_marker() {
        let md =
            "# Ramble 2026-09-26 14:30\n\n## Transcript\n\n2026-09-26 14:30\n\nTranscribing…\n";
        assert_eq!(snippet_from_markdown(md), "Transcribing…");
    }

    #[test]
    fn strips_list_quote_and_checkbox_markers() {
        assert_eq!(snippet_from_markdown("# T\n\n- first item\n"), "first item");
        assert_eq!(snippet_from_markdown("# T\n\n* star item\n"), "star item");
        assert_eq!(snippet_from_markdown("# T\n\n> quoted\n"), "quoted");
        assert_eq!(snippet_from_markdown("# T\n\n- [ ] call bob\n"), "call bob");
        assert_eq!(snippet_from_markdown("# T\n\n- [x] done\n"), "done");
        assert_eq!(snippet_from_markdown("# T\n\n## Sub\n"), "Sub");
    }

    #[test]
    fn trims_to_80_chars_on_a_char_boundary() {
        let body = "é".repeat(90);
        let s = snippet_from_markdown(&format!("# T\n\n{body}\n"));
        assert_eq!(s.chars().count(), 80);
    }

    #[test]
    fn crlf_gives_the_same_snippet_as_lf() {
        assert_eq!(snippet_from_markdown("# T\r\n\r\nbody\r\n"), "body");
    }

    #[test]
    fn preview_joins_body_lines_after_the_title() {
        let md = "# Kitchen\n\nThree quotes in.\nJansen is cheapest.\n\n- [ ] call Jansen\n";
        assert_eq!(
            tile_preview(md),
            "Three quotes in. Jansen is cheapest. call Jansen"
        );
    }

    #[test]
    fn preview_of_a_title_only_note_is_empty() {
        assert_eq!(tile_preview("# Kitchen\n"), "");
        assert_eq!(tile_preview(""), "");
    }

    #[test]
    fn preview_skips_frontmatter_comments_and_fences() {
        let md = "---\ntags: [a]\n---\n# T\n\n<!-- cleanup: ollama 2026-09-27 14:30 -->\n## Summary\n\nshort\n```\ncode\n```\n";
        assert_eq!(tile_preview(md), "Summary short code");
    }

    #[test]
    fn preview_of_a_raw_note_is_the_spoken_text() {
        let md = "# Ramble 2026-09-26 14:30\n\n## Transcript\n\n2026-09-26 14:30 · 6:30\n\nOkay so   here\nwe go\n";
        assert_eq!(tile_preview(md), "Okay so here we go");
    }

    #[test]
    fn preview_strips_bold_and_backticks() {
        assert_eq!(
            tile_preview("# T\n\n**bold** and `code`\n"),
            "bold and code"
        );
    }

    #[test]
    fn preview_keeps_angle_brackets_literal() {
        assert_eq!(tile_preview("# T\n\n<b>x</b> & y\n"), "<b>x</b> & y");
    }

    #[test]
    fn preview_of_a_huge_note_is_cut_at_400_chars() {
        let line = "é".repeat(5 * 1024 * 1024 / 2);
        let p = tile_preview(&format!("# T\n\n{line}\n"));
        assert_eq!(p.chars().count(), 400);
    }

    #[test]
    fn preview_never_ends_in_a_space() {
        // 399 chars, then a separator space would land on char 400.
        let word = "a".repeat(399);
        let p = tile_preview(&format!("# T\n\n{word}\nnext\n"));
        assert_eq!(p, word);
        assert!(!p.ends_with(' '));
    }

    #[test]
    fn previews_skip_the_transcript_link() {
        let md = "# T\n\n<!-- cleanup: x 2026-09-30 14:41 -->\n\n[Transcript \u{b7} h](.transcripts/s.txt)\n";
        assert_eq!(tile_preview(md), "");
        assert_eq!(snippet_from_markdown(md), NO_ADDITIONAL_TEXT);
        let md = "# T\n\nok\n\n[Transcript](.transcripts/s.txt)\n";
        assert_eq!(tile_preview(md), "ok");
        assert_eq!(snippet_from_markdown(md), "ok");
    }

    #[test]
    fn preview_shows_links_and_italics_as_the_editor_does() {
        let of = |body: &str| tile_preview(&format!("# T\n\n{body}\n"));
        assert_eq!(of("A [link](https://a.example) here"), "A link here");
        assert_eq!(of("*one* and _two_ and __three__"), "one and two and three");
        assert_eq!(of("- [ ] ask [Jan](https://a.example)"), "ask Jan");
        assert_eq!(
            of("see https://a.example/a_b_c"),
            "see https://a.example/a_b_c"
        );
    }

    #[test]
    fn preview_keeps_characters_that_are_not_markup() {
        let of = |body: &str| tile_preview(&format!("# T\n\n{body}\n"));
        assert_eq!(of("2 * 3 * 4"), "2 * 3 * 4");
        assert_eq!(of("snake_case_name"), "snake_case_name");
        assert_eq!(of("an [aside] (really)"), "an [aside] (really)");
        assert_eq!(of("`a *b* c`"), "a *b* c");
    }

    /// A long address takes no room on the tile, so the text after it shows.
    #[test]
    fn preview_reads_past_a_long_link() {
        let url = format!("https://a.example/{}", "x".repeat(500));
        let md = format!("# T\n\n[link]({url}) then more\n");
        assert_eq!(tile_preview(&md), "link then more");
    }
}
