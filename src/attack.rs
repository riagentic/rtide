//! Attacks on a promise: wrong bodies for its function. One that Rattle still
//! accepts shows what the promise lets through. No I/O: `sys` runs the checks.
use crate::promise::Promise;

#[derive(Clone, Debug, PartialEq)]
pub struct Attack {
    /// What the body does, in words.
    pub what: String,
    pub body: String,
    /// A small change of the real body, that may be harmless.
    pub small: bool,
}

/// How an attack ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    /// Rattle accepts it: the promise lets this body through.
    Fooled,
    /// Rattle has no proof of it; an example it fails on, if it gave one.
    Caught(Option<String>),
    /// The attack itself didn't compile, or something else stood in the way.
    Unclear(String),
}

/// Small changes tried at most: each takes a check.
const SMALL: usize = 10;

/// The wrong bodies for `p`, whose file has `text`.
pub fn attacks(p: &Promise, text: &str) -> Vec<Attack> {
    if p.body == (0, 0) {
        return vec![];
    }
    let body = &text[p.body.0..p.body.1];
    let unit = p.result.is_empty() || p.result == "()";
    let changes = p.params.iter().any(|(_, t)| t.contains("&mut") || t.contains("mut "));
    let mut out = vec![];
    if unit && changes {
        out.push(Attack { what: "does nothing".into(), body: "{}".into(), small: false });
    }
    if !unit {
        out.extend(values(&p.result).into_iter().map(|v| Attack { what: format!("always gives {v}"), body: format!("{{ {v} }}"), small: false }));
        let same = p.params.iter().filter(|(n, t)| n != "self" && *t == p.result);
        out.extend(same.map(|(n, _)| Attack { what: format!("just gives back {n}"), body: format!("{{ {n} }}"), small: false }));
    }
    out.extend(mistakes(body));
    let plain = |b: &str| b.split_whitespace().collect::<String>();
    out.retain(|a| plain(&a.body) != plain(body));
    out
}

/// Simple values of a type; none for one this doesn't know.
fn values(ty: &str) -> Vec<String> {
    let ty = ty.trim();
    let inside = |of: &str| ty.strip_prefix(of)?.strip_suffix('>');
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    match ty {
        "bool" => s(&["true", "false"]),
        "u8" => s(&["0", "255"]),
        "u16" => s(&["0", "65535"]),
        "u32" => s(&["0", "4294967295"]),
        "u64" => s(&["0", "18446744073709551615"]),
        "u128" => s(&["0", "1"]),
        // The least of the widths it may have.
        "usize" => s(&["0", "4294967295"]),
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" => s(&["0", "-1"]),
        "f32" | "f64" => s(&["0.0"]),
        "char" => s(&["'a'"]),
        "String" => s(&["String::new()"]),
        "()" => s(&["()"]),
        _ => {
            if let Some(t) = inside("Option<") {
                return s(&["None"]).into_iter().chain(values(t).into_iter().take(1).map(|v| format!("Some({v})"))).collect();
            }
            if inside("Vec<").is_some() {
                return s(&["Vec::new()"]);
            }
            if let Some((ok, err)) = inside("Result<").and_then(halves) {
                let one = |of: &str, t: &str| values(t).into_iter().next().map(|v| format!("{of}({v})"));
                return [one("Ok", ok), one("Err", err)].into_iter().flatten().collect();
            }
            if let Some((a, b)) = ty.strip_prefix('(').and_then(|t| t.strip_suffix(')')).and_then(halves) {
                return values(a).into_iter().next().zip(values(b).into_iter().next()).map(|(a, b)| format!("({a}, {b})")).into_iter().collect();
            }
            vec![]
        }
    }
}

/// The two sides of the one comma outside brackets.
fn halves(t: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    let commas: Vec<usize> = t
        .char_indices()
        .filter(|(_, c)| {
            depth += match c {
                '<' | '(' | '[' => 1,
                '>' | ')' | ']' => -1,
                _ => 0,
            };
            *c == ',' && depth == 0
        })
        .map(|(i, _)| i)
        .collect();
    match commas[..] {
        [i] => Some((t[..i].trim(), t[i + 1..].trim())),
        _ => None,
    }
}

/// The real body with one small mistake each, spread over it.
fn mistakes(body: &str) -> Vec<Attack> {
    const SWAPS: &[(&str, &str)] = &[
        (" < ", " <= "), (" <= ", " < "), (" > ", " >= "), (" >= ", " > "), (" == ", " != "), (" != ", " == "),
        (" + ", " - "), (" - ", " + "), (" += ", " -= "), (" -= ", " += "), (" && ", " || "), (" || ", " && "),
    ];
    let mut found: Vec<(usize, &str, &str)> = vec![];
    let mut at = 0;
    for line in body.split_inclusive('\n') {
        // A comment or a string has no code to break.
        let code = line.find("//").map_or(line, |i| &line[..i]);
        if !code.contains('"') {
            for (from, to) in SWAPS {
                found.extend(code.match_indices(from).map(|(i, _)| (at + i, *from, *to)));
            }
        }
        at += line.len();
    }
    found.sort();
    let every = found.len().div_ceil(SMALL).max(1);
    found
        .into_iter()
        .step_by(every)
        .map(|(i, from, to)| {
            let line = body[..i].rfind('\n').map_or(0, |n| n + 1);
            let end = body[i + from.len()..].find('\n').map_or(body.len(), |n| i + from.len() + n);
            Attack {
                what: format!("{} instead of {} in: {}", to.trim(), from.trim(), body[line..end].trim().trim_start_matches('{').trim()),
                body: format!("{}{to}{}", &body[..i], &body[i + from.len()..]),
                small: true,
            }
        })
        .collect()
}

/// The file with another body for `p`.
pub fn with_body(text: &str, p: &Promise, body: &str) -> String {
    format!("{}{body}{}", &text[..p.body.0], &text[p.body.1..])
}

/// One error of a check: what it says, and its place in the project.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub what: String,
    pub path: String,
    pub line: usize,
    /// Its goals are open: the code is fine, a proof is missing.
    pub open: bool,
    pub example: Option<String>,
}

/// The errors in the lines of a `NAME.dev` run.
pub fn faults(lines: &[String]) -> Vec<Fault> {
    let mut out: Vec<Fault> = vec![];
    for l in lines {
        if let Some(what) = l.strip_prefix("error: ").or_else(|| l.strip_prefix("ERROR: ")) {
            out.push(Fault { what: what.into(), path: String::new(), line: 0, open: what.contains("has goals that its tactic doesn't prove"), example: None });
        } else if let Some(f) = out.last_mut() {
            if let Some(place) = l.trim_start().strip_prefix("--> ").filter(|_| f.path.is_empty()) {
                let mut parts = place.trim().rsplitn(3, ':');
                let line = parts.nth(1).and_then(|n| n.parse().ok());
                (f.path, f.line) = (parts.next().unwrap_or("").into(), line.unwrap_or(0));
            } else if f.example.is_none() && let Some((_, at)) = l.split_once("at `known.") {
                f.example = Some(example(at)).filter(|e| !e.is_empty());
            }
        }
    }
    out
}

/// "x = 0, y = 1" of "args.x` = `0`, `known.args.y` = `1`": plain values, three at most.
fn example(at: &str) -> String {
    let words: Vec<&str> = at.split('`').map(str::trim).filter(|w| !w.is_empty() && !matches!(*w, "=" | "," | ", ")).collect();
    let short = |n: &str| n.trim_start_matches("known.").trim_start_matches("args.").to_string();
    let value = |v: &str| v.rsplit('.').next().unwrap_or(v).to_string();
    words.chunks(2).filter(|c| c.len() == 2 && !c[0].contains(' ')).take(3).map(|c| format!("{} = {}", short(c[0]), value(c[1]))).collect::<Vec<_>>().join(", ")
}

/// How the check of a file with another body for `p` ended. `path`: that
/// file as Rattle names it, in the crate or the project.
pub fn judge(ok: bool, lines: &[String], p: &Promise) -> Ended {
    if ok {
        return Ended::Fooled;
    }
    let all = faults(lines);
    if let Some(f) = all.iter().find(|f| !f.open) {
        return Ended::Unclear(f.what.clone());
    }
    // Its error stands at its `fn`'s line; others may have been open before.
    let ours = |f: &&Fault| f.line == p.line && (p.path.ends_with(&f.path) || f.path.ends_with(&p.path));
    match all.iter().find(ours) {
        Some(f) => Ended::Caught(f.example.clone()),
        None if all.is_empty() => Ended::Unclear(lines.iter().rev().find(|l| !l.trim().is_empty()).cloned().unwrap_or_else(|| "The check said nothing.".into())),
        None => Ended::Fooled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::promise::{Crate, promises};

    fn one(text: &str) -> Promise {
        promises(&[("src/lib.rt".into(), text.into())], &[Crate { name: "a".into(), ..Crate::default() }]).remove(0)
    }

    #[test]
    fn a_function_gets_the_wrong_bodies_its_type_allows() {
        let bodies = |t: &str| attacks(&one(t), t).into_iter().map(|a| a.body).collect::<Vec<_>>();
        assert_eq!(bodies("fn f(x: u8, n: u32) -> u8 { x }"), ["{ 0 }", "{ 255 }"], "its own body is no attack");
        assert_eq!(bodies("fn f(x: u8) -> Option<u8> { g(x) }"), ["{ None }", "{ Some(0) }"]);
        assert_eq!(bodies("fn f(x: u8) -> Result<Vec<u8>, bool> { g(x) }"), ["{ Ok(Vec::new()) }", "{ Err(true) }"]);
        assert_eq!(bodies("fn f(x: &mut u8) { *x = 1; }"), ["{}"]);
        assert_eq!(bodies("fn f(x: u8) { g(x) }"), Vec::<String>::new(), "it changes nothing that a promise could name");
        assert_eq!(bodies("fn f(x: Hue) -> Hue { g(x) }"), ["{ x }"]);
        assert_eq!(bodies("trait T { fn f(x: u8) -> u8; }"), Vec::<String>::new());
    }

    #[test]
    fn small_mistakes_change_one_thing_each() {
        let t = "fn f(x: &mut u8) {\n    if *x < 9 { *x += 1; } // a < b\n    p(\"a < b\");\n}";
        let p = one(t);
        let small: Vec<Attack> = attacks(&p, t).into_iter().filter(|a| a.small).collect();
        assert_eq!(small.iter().map(|a| a.what.as_str()).collect::<Vec<_>>(), ["<= instead of < in: if *x < 9 { *x += 1; } // a < b", "-= instead of += in: if *x < 9 { *x += 1; } // a < b"]);
        assert_eq!(with_body(t, &p, &small[0].body), t.replacen(" < 9", " <= 9", 1));
        let many = format!("fn f(x: &mut u8) {{\n{}}}", "    *x = *x + 1;\n".repeat(35));
        assert!(attacks(&one(&many), &many).iter().filter(|a| a.small).count() <= SMALL);
    }

    #[test]
    fn a_checks_answer_is_about_the_attacked_function() {
        let p = one("\n\nfn max(x: u8) -> u8 { x }");
        let lines = |t: &str| t.lines().map(String::from).collect::<Vec<_>>();
        let open = |line: usize| format!("INFO: x\nerror: `max` has goals that its tactic doesn't prove\n  --> src/lib.rt:{line}:1\n   |\n      -- The hypotheses hold, and the goal fails, where it asks for `known.args.y`, at `known.args.y` = `1`, `known.args.x` = `0`\nfound 1 error");
        assert_eq!(judge(true, &[], &p), Ended::Fooled);
        assert_eq!(judge(false, &lines(&open(3)), &p), Ended::Caught(Some("y = 1, x = 0".into())));
        assert_eq!(example("args.g.old.px` = `0`, `known.args.input` = `Rattle.hive.types.Left`, `native.List.length known.args.g` = `32`"), "g.old.px = 0, input = Left");
        assert_eq!(judge(false, &lines(&open(9)), &p), Ended::Fooled, "another function's goal was open all along");
        assert_eq!(judge(false, &lines("error: expected `u8`, found `Option<_>`\n  --> src/lib.rt:3:27"), &p), Ended::Unclear("expected `u8`, found `Option<_>`".into()));
        assert_eq!(judge(false, &lines("ERROR: no such target"), &p), Ended::Unclear("no such target".into()));
        assert!(matches!(judge(false, &[], &p), Ended::Unclear(_)));
    }
}
