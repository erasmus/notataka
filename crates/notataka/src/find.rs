/// Every match from the start, none overlapping, as `find_next` steps them.
pub fn find_all(text: &str, query: &str) -> Vec<(usize, usize)> {
    let Some((chars, needle)) = normalize(text, query) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(hit) = search_forward(&chars, &needle, from..chars.len()) {
        found.push(hit);
        from = hit.1;
    }
    found
}

/// What the find bar says beside the query. `selected` is the
/// selection, which is a match once Enter has gone to one.
pub fn find_status(text: &str, query: &str, selected: Option<(usize, usize)>) -> String {
    if query.is_empty() {
        return String::new();
    }
    let all = find_all(text, query);
    let at = selected.and_then(|s| all.iter().position(|m| *m == s));
    match (all.len(), at) {
        (0, _) => "No matches".to_string(),
        (n, Some(i)) => format!("{} of {n}", i + 1),
        (1, None) => "1 match".to_string(),
        (n, None) => format!("{n} matches"),
    }
}

pub fn find_next(text: &str, query: &str, from: usize) -> Option<(usize, usize)> {
    let (chars, needle) = normalize(text, query)?;
    let from = from.min(chars.len());
    search_forward(&chars, &needle, from..chars.len())
        .or_else(|| search_forward(&chars, &needle, 0..from))
}

pub fn find_prev(text: &str, query: &str, from: usize) -> Option<(usize, usize)> {
    let (chars, needle) = normalize(text, query)?;
    let from = from.min(chars.len());
    search_backward(&chars, &needle, 0..from)
        .or_else(|| search_backward(&chars, &needle, from..chars.len()))
}

fn normalize(text: &str, query: &str) -> Option<(Vec<char>, Vec<char>)> {
    if query.is_empty() {
        return None;
    }
    // Fold per char so offsets stay aligned with the original text: a full
    // `to_lowercase` can change the char count (U+0130 becomes two chars).
    let chars: Vec<char> = text.chars().map(fold_char).collect();
    let needle: Vec<char> = query.chars().map(fold_char).collect();
    if needle.is_empty() {
        return None;
    }
    Some((chars, needle))
}

fn fold_char(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn matches_at(chars: &[char], needle: &[char], start: usize) -> bool {
    let end = start + needle.len();
    end <= chars.len() && chars[start..end] == needle[..]
}

fn search_forward(
    chars: &[char],
    needle: &[char],
    range: std::ops::Range<usize>,
) -> Option<(usize, usize)> {
    for start in range {
        if matches_at(chars, needle, start) {
            return Some((start, start + needle.len()));
        }
    }
    None
}

fn search_backward(
    chars: &[char],
    needle: &[char],
    range: std::ops::Range<usize>,
) -> Option<(usize, usize)> {
    for start in range.rev() {
        if matches_at(chars, needle, start) {
            return Some((start, start + needle.len()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_counts_matches_and_says_which_is_selected() {
        let text = "Beans and beans, no beanstalk";
        assert_eq!(find_status(text, "", None), "");
        assert_eq!(find_status(text, "peas", None), "No matches");
        assert_eq!(find_status(text, "bean", None), "3 matches");
        assert_eq!(find_status(text, "bean", Some((10, 14))), "2 of 3");
        assert_eq!(find_status(text, "bean", Some((0, 2))), "3 matches");
        assert_eq!(find_status(text, "stalk", None), "1 match");
        assert_eq!(find_all("aaaa", "aa"), [(0, 2), (2, 4)]);
    }

    #[test]
    fn finds_the_first_match() {
        assert_eq!(find_next("hello world", "world", 0), Some((6, 11)));
    }

    #[test]
    fn is_case_insensitive() {
        assert_eq!(find_next("Hello", "hello", 0), Some((0, 5)));
    }

    #[test]
    fn next_wraps_to_the_start() {
        assert_eq!(find_next("ab x ab", "ab", 7), Some((0, 2)));
    }

    #[test]
    fn prev_wraps_to_the_end() {
        assert_eq!(find_prev("ab x ab", "ab", 0), Some((5, 7)));
    }

    #[test]
    fn offsets_stay_aligned_when_lowercasing_changes_char_count() {
        // U+0130 lowercases to two chars; offsets must still index the original text.
        let text = "İstanbul milk";
        let start = text.chars().position(|c| c == 'm').unwrap();
        assert_eq!(find_next(text, "milk", 0), Some((start, start + 4)));
        assert_eq!(
            find_prev(text, "milk", text.chars().count()),
            Some((start, start + 4))
        );
    }

    #[test]
    fn empty_or_missing_query_is_none() {
        assert_eq!(find_next("hello", "", 0), None);
        assert_eq!(find_next("hello", "xyz", 0), None);
        assert_eq!(find_prev("hello", "xyz", 5), None);
    }
}
