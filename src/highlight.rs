//! Syntax runs for the editor: per line, `(class, text)` pieces that spell the line exactly.

/// What a file is written in, from its name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lang {
    Rattle,
    Antt,
    Bazel,
    Plain,
}

pub fn lang_of(path: &str) -> Lang {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("rt" | "rs") => Lang::Rattle,
        Some("antt") => Lang::Antt,
        Some("bazel" | "bzl" | "bazelrc") => Lang::Bazel,
        _ if matches!(name, "BUILD" | "WORKSPACE" | ".bazelrc" | "user.bazelrc") => Lang::Bazel,
        _ => Lang::Plain,
    }
}

const RATTLE_KW: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn",
    "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self",
    "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while", "requires", "ensures",
    "ghost", "spec", "always", "invariant", "decreases", "io", "panics_only_if",
];
const ANTT_KW: &[&str] = &[
    "abbrev", "def", "pub", "from", "use", "mod", "where", "record", "let", "in", "match", "with", "data", "open",
    "if", "then", "else", "instance", "private", "theorem", "lemma", "axiom", "λ", "as",
];
const BAZEL_KW: &[&str] =
    &["def", "load", "return", "if", "elif", "else", "for", "in", "and", "or", "not", "None", "True", "False", "pass"];

/// A language's keywords (completion offers them).
pub fn keywords(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::Rattle => RATTLE_KW,
        Lang::Antt => ANTT_KW,
        Lang::Bazel => BAZEL_KW,
        Lang::Plain => &[],
    }
}

/// Each line's runs. Block comments carry over line ends.
pub fn spans(text: &str, lang: Lang) -> Vec<Vec<(String, String)>> {
    if lang == Lang::Plain {
        return vec![];
    }
    let mut depth = 0usize;
    text.split('\n').map(|line| line_runs(line, lang, &mut depth)).collect()
}

fn line_runs(line: &str, lang: Lang, depth: &mut usize) -> Vec<(String, String)> {
    let c: Vec<char> = line.chars().collect();
    let (open, close) = match lang {
        Lang::Antt => (['{', '-'], ['-', '}']),
        _ => (['/', '*'], ['*', '/']),
    };
    let at = |i: usize, pair: [char; 2]| c.get(i) == Some(&pair[0]) && c.get(i + 1) == Some(&pair[1]);
    let mut out: Vec<(&'static str, String)> = vec![];
    let mut push = |class: &'static str, s: &[char]| match out.last_mut() {
        Some((k, t)) if *k == class => t.extend(s),
        _ => out.push((class, s.iter().collect())),
    };
    let mut i = 0;
    while i < c.len() {
        let start = i;
        if *depth > 0 || (lang != Lang::Bazel && at(i, open)) {
            // A block comment, nested as Rust and AnTT nest them.
            while i < c.len() {
                if at(i, open) {
                    *depth += 1;
                    i += 2;
                } else if at(i, close) {
                    *depth = depth.saturating_sub(1);
                    i += 2;
                    if *depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            push("com", &c[start..i]);
            continue;
        }
        let ch = c[i];
        let line_comment = match lang {
            Lang::Rattle => at(i, ['/', '/']),
            Lang::Antt => at(i, ['-', '-']),
            _ => ch == '#',
        };
        if line_comment {
            push("com", &c[i..]);
            break;
        }
        if ch == '"' {
            i += 1;
            while i < c.len() && c[i] != '"' {
                i += if c[i] == '\\' { 2 } else { 1 };
            }
            i = (i + 1).min(c.len());
            push("str", &c[start..i]);
        } else if lang == Lang::Rattle && ch == '\'' {
            // 'x' and '\n' are chars; 'a alone is a lifetime.
            let char_end = if c.get(i + 1) == Some(&'\\') {
                (i + 2..c.len()).find(|&j| c[j] == '\'').map(|j| j + 1)
            } else {
                (c.get(i + 2) == Some(&'\'')).then_some(i + 3)
            };
            match char_end {
                Some(end) => {
                    i = end;
                    push("str", &c[start..i]);
                }
                None => {
                    i += 1;
                    while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                        i += 1;
                    }
                    push("lt", &c[start..i]);
                }
            }
        } else if lang == Lang::Rattle && ch == '#' && matches!(c.get(i + 1), Some('[' | '!')) {
            let mut nest = 0;
            while i < c.len() {
                match c[i] {
                    '[' => nest += 1,
                    ']' => {
                        nest -= 1;
                        if nest == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            push("attr", &c[start..i]);
        } else if ch.is_ascii_digit() {
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '_' || (c[i] == '.' && c.get(i + 1) != Some(&'.')))
            {
                i += 1;
            }
            push("num", &c[start..i]);
        } else if ch.is_alphabetic() || ch == '_' {
            let part = |ch: char| ch.is_alphanumeric() || ch == '_' || (lang == Lang::Antt && matches!(ch, '-' | '?' | '\''));
            while i < c.len() && part(c[i]) {
                i += 1;
            }
            let word: String = c[start..i].iter().collect();
            let kws = match lang {
                Lang::Rattle => RATTLE_KW,
                Lang::Antt => ANTT_KW,
                _ => BAZEL_KW,
            };
            let class = if kws.contains(&word.as_str()) {
                "kw"
            } else if lang == Lang::Rattle && c.get(i) == Some(&'!') && c.get(i + 1) != Some(&'=') {
                i += 1;
                "mac"
            } else if ch.is_uppercase() {
                "ty"
            } else if c.get(i) == Some(&'(') {
                "fn"
            } else {
                ""
            };
            push(class, &c[start..i]);
        } else {
            i += 1;
            push(if ch.is_ascii() { "" } else { "op" }, &c[start..i]);
        }
    }
    out.into_iter().map(|(k, t)| (k.to_string(), t)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spelled(runs: &[Vec<(String, String)>]) -> String {
        runs.iter().map(|l| l.iter().map(|(_, t)| t.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    fn classes(line: &[(String, String)]) -> Vec<(&str, &str)> {
        line.iter().filter(|(k, _)| !k.is_empty()).map(|(k, t)| (k.as_str(), t.as_str())).collect()
    }

    #[test]
    fn runs_spell_every_line_exactly() {
        let src = "#[unconfined]\nfn main() {\n    println!(\"hi \\\"x\\\"\"); // done\n    let c = '\\n'; let r: &'a u8 = 0x1F;\n}\n";
        let runs = spans(src, Lang::Rattle);
        assert_eq!(spelled(&runs), src);
        assert_eq!(classes(&runs[0]), [("attr", "#[unconfined]")]);
        assert_eq!(classes(&runs[1]), [("kw", "fn"), ("fn", "main")]);
        assert_eq!(classes(&runs[2]), [("mac", "println!"), ("str", "\"hi \\\"x\\\"\""), ("com", "// done")]);
        let l3 = classes(&runs[3]);
        assert!(l3.contains(&("str", "'\\n'")) && l3.contains(&("lt", "'a")) && l3.contains(&("num", "0x1F")));
    }

    #[test]
    fn block_comments_cross_lines_and_nest() {
        let runs = spans("a /* one /* two */\nstill */ b", Lang::Rattle);
        assert_eq!(classes(&runs[0]), [("com", "/* one /* two */")]);
        assert_eq!(classes(&runs[1]), [("com", "still */")]);
        assert_eq!(runs[1].last().unwrap().1, " b");
    }

    #[test]
    fn contracts_and_antt_and_bazel() {
        let rt = spans("    requires { index < length self.now } ≡", Lang::Rattle);
        assert!(classes(&rt[0]).contains(&("kw", "requires")) && classes(&rt[0]).contains(&("op", "≡")));
        let antt = spans("abbrev pub find-given : ℕ -- note", Lang::Antt);
        assert_eq!(classes(&antt[0])[..2], [("kw", "abbrev"), ("kw", "pub")]);
        assert_eq!(classes(&antt[0]).last(), Some(&("com", "-- note")));
        assert!(antt[0].iter().any(|(k, t)| k.is_empty() && t.contains(" find-given ")), "one word, not split at -");
        let bz = spans("load(\"@rattle//x\", \"y\")  # c", Lang::Bazel);
        assert_eq!(classes(&bz[0]), [("kw", "load"), ("str", "\"@rattle//x\""), ("str", "\"y\""), ("com", "# c")]);
    }

    #[test]
    fn languages_by_file_name() {
        assert_eq!(lang_of("/p/src/main.rt"), Lang::Rattle);
        assert_eq!(lang_of("/p/proofs/Lib.antt"), Lang::Antt);
        assert_eq!(lang_of("/p/BUILD.bazel"), Lang::Bazel);
        assert_eq!(lang_of("/p/.bazelrc"), Lang::Bazel);
        assert_eq!(lang_of("/p/README.md"), Lang::Plain);
        assert!(spans("x", Lang::Plain).is_empty());
    }
}
