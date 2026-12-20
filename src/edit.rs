//! The editor's text operations, as plain functions over the text and the
//! caret (byte offsets): what a key does, decided here, applied by the view.

/// What Enter puts in: a newline and the line's indent, one level more after
/// an opening bracket.
pub fn newline(text: &str, caret: usize, tab: usize) -> String {
    let start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[start..caret];
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let opens = line.trim_end().ends_with(['{', '(', '[']);
    format!("\n{indent}{}", if opens { " ".repeat(tab) } else { String::new() })
}

/// `}` typed on a line of indent only: the indent before it, one level
/// less (byte range to replace, and what replaces it); `None` elsewhere.
pub fn close_brace(text: &str, caret: usize, tab: usize) -> Option<(usize, usize, String)> {
    let start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
    let indent = &text[start..caret];
    if indent.is_empty() || !indent.chars().all(|c| c == ' ') {
        return None;
    }
    let keep = (indent.len() - 1) / tab * tab;
    Some((start, caret, format!("{}}}", " ".repeat(keep))))
}

/// Ctrl+/ on the lines `start..end` touch: the byte range of those whole
/// lines and what replaces it. Every line commented, they lose `prefix`;
/// else each non-blank one gets it, at the block's least indent.
pub fn toggle_comment(text: &str, start: usize, end: usize, prefix: &str) -> (usize, usize, String) {
    let from = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let end = if end > start && text[..end].ends_with('\n') { end - 1 } else { end };
    let to = text[end..].find('\n').map_or(text.len(), |i| end + i);
    let lines: Vec<&str> = text[from..to].split('\n').collect();
    let filled = || lines.iter().filter(|l| !l.trim().is_empty());
    let mark = prefix.trim_end();
    let all = filled().all(|l| l.trim_start().starts_with(mark));
    let least = filled().map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    let out: Vec<String> = lines
        .iter()
        .map(|l| match () {
            _ if l.trim().is_empty() => l.to_string(),
            _ if all => {
                let at = l.len() - l.trim_start().len();
                let rest = &l[at..];
                format!("{}{}", &l[..at], rest.strip_prefix(prefix).or_else(|| rest.strip_prefix(mark)).unwrap_or(rest))
            }
            _ => format!("{}{prefix}{}", &l[..least], &l[least..]),
        })
        .collect();
    (from, to, out.join("\n"))
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The word the caret ends: where it starts, and its text.
pub fn word_before(text: &str, caret: usize) -> (usize, &str) {
    let start = text[..caret].char_indices().rev().take_while(|(_, c)| word_char(*c)).last().map_or(caret, |(i, _)| i);
    (start, &text[start..caret])
}

/// What completes `prefix`: the language's keywords and macros, then the
/// words of `text` (the file without the word being typed), each once, at
/// most `max`.
pub fn completions(text: &str, prefix: &str, keywords: &[&str], max: usize) -> Vec<String> {
    if prefix.is_empty() {
        return vec![];
    }
    let mut out: Vec<String> = vec![];
    let words = text.split(|c: char| !word_char(c) && c != '!').filter(|w| w.len() > 2 && !w.starts_with(|c: char| c.is_ascii_digit()));
    for w in keywords.iter().copied().chain(MACROS.iter().copied()).chain(words) {
        if w.starts_with(prefix) && w != prefix && !out.iter().any(|o| o == w) {
            out.push(w.to_string());
            if out.len() == max {
                break;
            }
        }
    }
    out
}

/// Rattle's (Rust's) everyday macros.
const MACROS: &[&str] = &["println!", "print!", "eprintln!", "assert!", "assert_eq!", "assert_ne!", "panic!", "format!", "vec!", "unreachable!", "todo!"];

/// The next `query` after `from`, from the top when none is left.
pub fn find_next(text: &str, query: &str, from: usize) -> Option<(usize, usize)> {
    if query.is_empty() {
        return None;
    }
    let at = text.get(from..).and_then(|t| t.find(query)).map(|i| from + i).or_else(|| text.find(query))?;
    Some((at, at + query.len()))
}

/// The lines (from 0) holding `query`, to mark them.
pub fn lines_with(text: &str, query: &str) -> Vec<usize> {
    if query.is_empty() {
        return vec![];
    }
    text.lines().enumerate().filter(|(_, l)| l.contains(query)).map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_keeps_the_indent_and_adds_one_after_a_bracket() {
        let t = "fn main() {\n    let x = 1;";
        assert_eq!(newline(t, 11, 4), "\n    ");
        assert_eq!(newline(t, t.len(), 4), "\n    ");
        assert_eq!(newline("x", 1, 4), "\n");
    }

    #[test]
    fn a_closing_brace_steps_back_one_level() {
        let t = "fn a() {\n    x();\n    ";
        assert_eq!(close_brace(t, t.len(), 4), Some((t.len() - 4, t.len(), "}".into())));
        let t = "    if b {\n        ";
        assert_eq!(close_brace(t, t.len(), 4), Some((t.len() - 8, t.len(), "    }".into())));
        assert_eq!(close_brace("    x", 5, 4), None, "after code: typed as is");
        assert_eq!(close_brace("x\n", 2, 4), None);
    }

    #[test]
    fn ctrl_slash_comments_and_uncomments_whole_lines() {
        let t = "fn a() {\n    one();\n\n    two();\n}";
        let (s, e) = (t.find("one").unwrap(), t.find("two").unwrap());
        let (from, to, out) = toggle_comment(t, s, e, "// ");
        assert_eq!(&t[from..to], "    one();\n\n    two();");
        assert_eq!(out, "    // one();\n\n    // two();");
        let back = format!("{}{out}{}", &t[..from], &t[to..]);
        let (f2, t2, out2) = toggle_comment(&back, from + 4, from + 4, "// ");
        assert_eq!(out2, "    one();");
        assert_eq!(&back[f2..t2], "    // one();");
    }

    #[test]
    fn completion_offers_keywords_macros_and_the_files_words() {
        let typed = "fn main() {\n    let counter = 1;\n    cou";
        assert_eq!(word_before(typed, typed.len()), (typed.len() - 3, "cou"));
        let t = &typed[..typed.len() - 3];
        assert_eq!(completions(t, "cou", &["const", "continue"], 8), ["counter"]);
        assert_eq!(completions(t, "co", &["const", "continue"], 8), ["const", "continue", "counter"]);
        assert_eq!(completions(t, "pri", &[], 8), ["println!", "print!"]);
        assert!(completions(t, "", &["fn"], 8).is_empty());
        assert_eq!(completions(t, "c", &["const", "continue", "crate"], 2).len(), 2);
    }

    #[test]
    fn find_wraps_and_marks_lines() {
        let t = "ab\nxab\nc";
        assert_eq!(find_next(t, "ab", 0), Some((0, 2)));
        assert_eq!(find_next(t, "ab", 1), Some((4, 6)));
        assert_eq!(find_next(t, "ab", 6), Some((0, 2)), "wraps");
        assert_eq!(find_next(t, "zz", 0), None);
        assert_eq!(lines_with(t, "ab"), [0, 1]);
    }
}
