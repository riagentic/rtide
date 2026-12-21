//! What Rattle source declares, read from its text: enough to list tests and
//! find definitions, with no compiler.
use crate::highlight::{self, Lang};

/// One declaration: its name's place (from 1), and the inline modules around it.
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub name: String,
    /// The word that declares it: `fn`, `struct`, `macro_rules`…
    pub kind: &'static str,
    pub line: usize,
    pub col: usize,
    pub modules: Vec<String>,
    /// Under `#[test]`.
    pub test: bool,
}

const DECLARE: &[&str] = &["fn", "struct", "enum", "union", "trait", "type", "const", "static", "mod", "macro_rules"];

/// Every declaration in `text`, in order. Comments and strings say nothing.
pub fn outline(text: &str) -> Vec<Symbol> {
    let mut out = vec![];
    let mut modules: Vec<(String, usize)> = vec![];
    let (mut depth, mut test) = (0usize, false);
    let mut last = String::new();
    // The declaring word just read, and a module whose `{` is to come.
    let (mut word, mut module) = (None::<&'static str>, None::<String>);
    for (n, runs) in highlight::spans(text, Lang::Rattle).into_iter().enumerate() {
        let mut col = 1;
        for (class, t) in runs {
            let at = col;
            col += t.chars().count();
            match class.as_str() {
                "com" | "str" | "lt" => continue,
                "attr" => {
                    test |= t.replace(' ', "") == "#[test]";
                    continue;
                }
                _ => {}
            }
            for (i, piece) in pieces(&t) {
                // `*const T` is a type.
                let known = DECLARE.iter().copied().find(|d| *d == piece && !(last == "*" && piece == "const"));
                last = piece.to_string();
                match (word, piece) {
                    (_, "{") => {
                        depth += 1;
                        modules.extend(module.take().map(|m| (m, depth)));
                        word = None;
                    }
                    (_, "}") => {
                        modules.retain(|(_, d)| *d < depth);
                        depth = depth.saturating_sub(1);
                        (word, test) = (None, false);
                    }
                    (_, ";") => (word, module) = (None, None),
                    (Some("macro_rules"), "!") => {}
                    // `const fn`, `const _`: the later word declares, or none does.
                    _ if known.is_some() => word = known,
                    (Some(_), "unsafe" | "async" | "extern" | "mut") => {}
                    (Some(kind), name) => {
                        if name.starts_with(|c: char| c.is_alphabetic() || c == '_') && name != "_" {
                            let modules = modules.iter().map(|(m, _)| m.clone()).collect();
                            out.push(Symbol { name: name.into(), kind, line: n + 1, col: at + i, modules, test: test && kind == "fn" });
                            module = (kind == "mod").then(|| name.to_string());
                            test = false;
                        }
                        word = None;
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// The words and marks of a run, each with the characters before it.
fn pieces(run: &str) -> Vec<(usize, &str)> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out: Vec<(usize, &str)> = vec![];
    let mut from = None;
    for (n, (i, c)) in run.char_indices().enumerate() {
        match (word(c), from) {
            (true, None) => from = Some((n, i)),
            (false, Some((m, j))) => {
                out.push((m, &run[j..i]));
                from = None;
            }
            _ => {}
        }
        if !word(c) && !c.is_whitespace() {
            out.push((n, &run[i..i + c.len_utf8()]));
        }
    }
    out.extend(from.map(|(m, j)| (m, &run[j..])));
    out
}

/// Where the local `word` used at line `line`, column `col` (from 1) was
/// named, in its own function: the nearest `let`, `for` or parameter before.
/// `None`: it is no local, or a field or path that only looks like one.
pub fn local(text: &str, word: &str, line: usize, col: usize) -> Option<(usize, usize)> {
    let top = outline(text).into_iter().filter(|s| s.kind == "fn" && s.line <= line).map(|s| s.line).next_back()?;
    // The code's pieces from the function's line on, each at its place.
    let code: Vec<(usize, usize, String)> = highlight::spans(text, Lang::Rattle)
        .into_iter()
        .enumerate()
        .take(line)
        .skip(top - 1)
        .flat_map(|(n, runs)| {
            let mut col = 1;
            runs.into_iter().flat_map(move |(class, t)| {
                let at = col;
                col += t.chars().count();
                let said = !matches!(class.as_str(), "com" | "str" | "lt" | "attr");
                pieces(&t).into_iter().filter(|_| said).map(|(i, p)| (n + 1, at + i, p.to_string())).collect::<Vec<_>>()
            })
        })
        .collect();
    let is = |i: Option<usize>, p: &str| i.and_then(|i| code.get(i)).is_some_and(|c| c.2 == p);
    let used = code.iter().position(|(l, c, p)| *l == line && p == word && (*c..=*c + word.chars().count()).contains(&col))?;
    // `0..x` is no field of `0.`.
    if is(used.checked_sub(1), ".") && !is(used.checked_sub(2), ".") || is(used.checked_sub(1), ":") && is(used.checked_sub(2), ":") {
        return None;
    }
    let body = code.iter().position(|c| c.2 == "{").unwrap_or(code.len());
    (0..=used).rev().find_map(|i| {
        let before = |n: usize| i.checked_sub(n);
        let let_or_for = is(before(1), "let") || is(before(1), "for") || is(before(1), "mut") && is(before(2), "let");
        // `name: Type` before the body: a parameter. In it, a struct's field.
        let typed = i < body && is(Some(i + 1), ":") && !is(Some(i + 2), ":") && (is(before(1), "(") || is(before(1), ",") || is(before(1), "mut"));
        (code[i].2 == word && (let_or_for || typed)).then(|| (code[i].0, code[i].1))
    })
}

/// One `#[test]` of the project: its name as Rattle's runner says it, where
/// it is, and the target that runs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Test {
    pub name: String,
    pub path: String,
    pub line: usize,
    pub col: usize,
    pub target: String,
}

/// The tests in a file: `path` in the project, run by `target` of the package
/// in `package`, which tests the crate `krate`.
pub fn tests(path: &str, text: &str, package: &str, krate: &str, target: &str) -> Vec<Test> {
    let inside = path.strip_prefix(package).unwrap_or(path).trim_start_matches('/');
    let inside = inside.strip_prefix("src/").unwrap_or(inside).trim_end_matches(".rt");
    let inside = inside.strip_suffix("/mod").unwrap_or(inside);
    let file: Vec<&str> = if matches!(inside, "main" | "lib") { vec![] } else { inside.split('/').collect() };
    let name = |s: &Symbol| std::iter::once(krate).chain(file.iter().copied()).chain(s.modules.iter().map(String::as_str)).chain([s.name.as_str()]).collect::<Vec<_>>().join("::");
    outline(text).iter().filter(|s| s.test).map(|s| Test { name: name(s), path: path.into(), line: s.line, col: s.col, target: target.into() }).collect()
}

/// How a test ended, as the runner's line says: `None` passed, else why not.
pub fn test_result(line: &str) -> Option<(String, Option<String>)> {
    if let Some(name) = line.strip_prefix("ok ") {
        let name = name.trim();
        return name.contains("::").then(|| (name.to_string(), None));
    }
    let (name, why) = line.strip_prefix("FAILED ")?.trim().split_once(": ")?;
    name.contains("::").then(|| (name.to_string(), Some(why.to_string())))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn the_outline_names_what_is_declared() {
        let t = "/// fn no\nconst fn one<'a>(x: &'a str) {}\npub struct Two { a: *const Vec }\nmacro_rules! three { () => {} }\n\
                 mod four {\n    mod five {\n        #[test]\n        #[should_panic]\n        fn six() { let s = \"fn seven\"; }\n    }\n    fn eight() {}\n}\n\
                 const _: () = ();\nstatic mut NINE: u8 = 1;\nmod ten;\nfn eleven(f: fn(u8)) {}";
        let got: Vec<_> = outline(t).into_iter().map(|s| (s.name, s.kind, s.line, s.col, s.modules.join("::"), s.test)).collect();
        let is = |n: &str, k, l, c, m: &str, t| (n.to_string(), k, l, c, m.to_string(), t);
        assert_eq!(got, [
            is("one", "fn", 2, 10, "", false),
            is("Two", "struct", 3, 12, "", false),
            is("three", "macro_rules", 4, 14, "", false),
            is("four", "mod", 5, 5, "", false),
            is("five", "mod", 6, 9, "four", false),
            is("six", "fn", 9, 12, "four::five", true),
            is("eight", "fn", 11, 8, "four", false),
            is("NINE", "static", 14, 12, "", false),
            is("ten", "mod", 15, 5, "", false),
            is("eleven", "fn", 16, 4, "", false),
        ]);
    }

    #[test]
    fn a_local_is_found_in_its_own_function() {
        let t = "fn a(n: u32) { let x = 1; }\nfn b(n: u32, mut m: u8) {\n    let x = n; P { y: 1, n: 2 };\n    let mut y = x + m;\n    for i in 0..y { p.x(i, A::n, \"n\"); }\n    { let x = 2; x; }\n}";
        let at = |line: usize, word: &str, nth: usize| {
            let l = t.lines().nth(line - 1).unwrap();
            let col = l.match_indices(word).nth(nth).unwrap().0 + 1;
            local(t, word, line, col)
        };
        assert_eq!(at(3, "n", 0), Some((2, 6)), "a parameter");
        assert_eq!(at(4, "x", 0), Some((3, 9)));
        assert_eq!(at(4, "m", 1), Some((2, 18)));
        assert_eq!(at(5, "y", 0), Some((4, 13)));
        assert_eq!(at(5, "i", 2), Some((5, 9)));
        assert_eq!(at(5, "x", 0), None, "a method");
        assert_eq!(at(5, "n", 1), None, "a path");
        assert_eq!(at(6, "x", 1), Some((6, 11)), "the nearest");
        assert_eq!(local("x", "x", 1, 1), None);
    }

    #[test]
    fn tests_are_named_as_the_runner_names_them() {
        let t = "#[test]\nfn a() {}\nmod tests {\n    #[test]\n    fn b() {}\n}";
        let names = |path: &str, pkg: &str| tests(path, t, pkg, "app", "//:t").into_iter().map(|t| t.name).collect::<Vec<_>>();
        assert_eq!(names("src/main.rt", ""), ["app::a", "app::tests::b"]);
        assert_eq!(names("lib/x/src/shapes/round.rt", "lib/x"), ["app::shapes::round::a", "app::shapes::round::tests::b"]);
        assert_eq!(names("src/shapes/mod.rt", ""), ["app::shapes::a", "app::shapes::tests::b"]);
    }

    #[test]
    fn the_runners_lines_say_how_a_test_ended() {
        assert_eq!(test_result("ok      app::a"), Some(("app::a".into(), None)));
        assert_eq!(test_result("FAILED  app::t::b: panicked"), Some(("app::t::b".into(), Some("panicked".into()))));
        for no in ["ok then", "FAILED in 0.2s", "FAILED: //:tests (Exit 1)", "ignored app::a", ""] {
            assert_eq!(test_result(no), None, "{no}");
        }
    }
}
