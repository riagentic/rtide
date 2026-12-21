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

/// A place an output line names: the bytes of it in the line that say so
/// (`path:line:col`), the path, and the line and column (from 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub from: usize,
    pub to: usize,
    pub path: String,
    pub line: usize,
    pub col: usize,
}

/// The place in a line of Rattle's (` --> src/main.rt:2:18`) or Bazel's
/// (`ERROR: /p/BUILD.bazel:3:14: …`) output.
pub fn place(text: &str) -> Option<Place> {
    let from = ["--> ", "::: ", "ERROR: ", "WARNING: "].iter().find_map(|p| {
        let at = text.len() - text.trim_start().len();
        text[at..].starts_with(p).then_some(at + p.len())
    })?;
    let number = |s: &str| s[..s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len())].to_string();
    text[from..].match_indices(':').find_map(|(i, _)| {
        let line = number(&text[from + i + 1..]);
        let col = number(text[from + i + 1 + line.len()..].strip_prefix(':')?);
        let to = from + i + 1 + line.len() + 1 + col.len();
        let path = text[from..from + i].to_string();
        (!path.is_empty()).then_some(Place { from, to, path, line: line.parse().ok()?, col: col.parse().ok()? })
    })
}

/// The byte offset of a line and column (from 1, in characters), at the
/// nearest place `text` has.
pub fn offset(text: &str, line: usize, col: usize) -> usize {
    let start = match line.saturating_sub(1) {
        0 => 0,
        n => text.match_indices('\n').nth(n - 1).map_or(text.len(), |(i, _)| i + 1),
    };
    let row = text[start..].split('\n').next().unwrap_or("");
    start + row.char_indices().nth(col.saturating_sub(1)).map_or(row.len(), |(i, _)| i)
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
    fn an_output_line_names_its_place() {
        let got = |t: &str| place(t).map(|p| (t[p.from..p.to].to_string(), p.path, p.line, p.col));
        assert_eq!(got(" --> src/main.rt:2:18"), Some(("src/main.rt:2:18".into(), "src/main.rt".into(), 2, 18)));
        let bazel = "ERROR: /p/my app/BUILD.bazel:3:14: Running the bodies step of //:x failed: (Exit 1)";
        assert_eq!(got(bazel), Some(("/p/my app/BUILD.bazel:3:14".into(), "/p/my app/BUILD.bazel".into(), 3, 14)));
        for no in ["", "error: expected `u32`", "2 |     let x: u32 = 1;", "ERROR: Build did NOT complete", " --> :1:2", " --> a.rt:9", "at 10:20:30"] {
            assert_eq!(got(no), None, "{no}");
        }
    }

    #[test]
    fn a_line_and_column_are_an_offset_in_characters() {
        let t = "ab\nżółw x\n";
        assert_eq!(offset(t, 1, 2), 1);
        assert_eq!(&t[offset(t, 2, 6)..], "x\n");
        assert_eq!(offset(t, 2, 99), t.len() - 1, "past the line: its end");
        assert_eq!(offset(t, 99, 1), t.len(), "past the text: its end");
        assert_eq!(offset(t, 0, 0), 0);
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
