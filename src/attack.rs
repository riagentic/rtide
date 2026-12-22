//! Attacks on a promise: wrong bodies for its function. One that Rattle still
//! accepts shows what the promise lets through. No I/O: `sys` runs the checks.
use crate::promise::{Crate, Promise};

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

/// Attacks tried on a promise, in order; `None`: still to come.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trial {
    /// Whether Rattle proves the real code.
    pub proved: Option<bool>,
    pub rows: Vec<(Attack, Option<Ended>)>,
}

/// What the attacks say of a promise, no more than they show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    Attacking,
    /// Rattle accepts a plain fake.
    Weak,
    Unknown,
    /// No plain fake got through, and Rattle caught something.
    Held,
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

/// A proof file without what it says of `p`: answers and loop facts fit the
/// real body's steps, so with a fake's they only stop Rattle from reading it.
pub fn without_proofs(antt: &str, p: &Promise) -> String {
    // A declaration goes on over indented lines and closing brackets.
    let mut parts: Vec<String> = vec![];
    for line in antt.split_inclusive('\n') {
        match parts.last_mut() {
            Some(last) if line.trim().is_empty() || line.starts_with([' ', '\t', '}', ']', ')']) => last.push_str(line),
            _ => parts.push(line.into()),
        }
    }
    let mut out: Vec<String> = vec![];
    let mut gone = false;
    for part in parts.into_iter().rev() {
        let first = part.split_whitespace().find(|w| !matches!(*w, "pub" | "abbrev" | "unfoldable")).unwrap_or("");
        match first {
            "from" => out.push(without_names(&part, p)),
            // It stands above the definition that it is for.
            "unfolding" if gone => {}
            _ if first.starts_with("--") => out.push(part),
            _ => {
                gone = is_about(first, p);
                if !gone {
                    out.push(part);
                }
            }
        }
    }
    out.into_iter().rev().collect()
}

/// An import of generated goals without those of `p`; nothing if no other is left.
fn without_names(import: &str, p: &Promise) -> String {
    let Some((from, names)) = import.split_once(" use").filter(|(from, _)| {
        from.split_whitespace().any(|w| [".crate.needs", ".crate.given", ".crate.goals"].iter().any(|m| w.ends_with(m)))
    }) else {
        return import.into();
    };
    let all: Vec<&str> = names.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
    let kept: Vec<&str> = all.iter().copied().filter(|n| !is_about(n.split_whitespace().next().unwrap_or(""), p)).collect();
    match kept.len() {
        n if n == all.len() => import.into(),
        0 => String::new(),
        _ => format!("{from} use {}\n", kept.join(", ")),
    }
}

/// Whether a proof's name is about `p`: `module-name-GOAL`, or for a method
/// `module-impl-Trait-for-Type-name-GOAL`.
fn is_about(proof: &str, p: &Promise) -> bool {
    let mut around: Vec<&str> = p.id.split("::").skip(1).collect();
    around.pop();
    let of = around.pop_if(|t| t.starts_with(char::is_uppercase));
    let names: Vec<&str> = proof.split('-').collect();
    let Some(rest) = names.strip_prefix(&around[..]) else { return false };
    match of {
        None => rest.first() == Some(&p.name.as_str()),
        Some(of) => rest.first() == Some(&"impl") && rest.iter().position(|n| *n == of).is_some_and(|i| rest[i + 1..].contains(&p.name.as_str())),
    }
}

/// How a fake ended, tried with the real code's proofs and then without them:
/// accepted either way is accepted, and a real answer beats none.
pub fn either(with: Ended, without: Ended) -> Ended {
    match (&with, &without) {
        (_, Ended::Fooled) | (Ended::Unclear(_), Ended::Caught(_)) => without,
        _ => with,
    }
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

/// Where a crate's proofs are, in the project.
pub fn proofs_of(krate: &Crate) -> String {
    if krate.package.is_empty() { "proofs/".into() } else { format!("{}/proofs/", krate.package) }
}

/// Attacks `p`. `check` gives what Rattle says of its crate with these files
/// (path, text) changed; `shown` gets each step.
pub async fn attack(
    p: &Promise,
    krate: &Crate,
    sources: &[(String, String)],
    mut check: impl AsyncFnMut(Vec<(String, String)>) -> Result<(bool, Vec<String>), String>,
    mut shown: impl FnMut(&Trial),
) -> Result<Trial, String> {
    let text = sources.iter().find(|(f, _)| *f == p.path).map_or("", |(_, t)| t);
    // The proof files that say something of it, without that.
    let folder = proofs_of(krate);
    let proofs = sources.iter().filter(|(f, _)| f.starts_with(&folder) && f.ends_with(".antt"));
    let bare: Vec<(String, String)> = proofs.map(|(f, t)| (f, t, without_proofs(t, p))).filter(|(_, with, without)| *with != without).map(|(f, _, without)| (f.clone(), without)).collect();
    let (ok, lines) = check(vec![]).await?;
    let real = judge(ok, &lines, p);
    if let Ended::Unclear(why) = real {
        return Err(format!("Rattle can't check this crate as it is: {why}"));
    }
    let mut trial = Trial { proved: Some(real == Ended::Fooled), rows: attacks(p, text).into_iter().map(|a| (a, None)).collect() };
    shown(&trial);
    for i in 0..trial.rows.len() {
        let a = &trial.rows[i].0;
        let fake = vec![(p.path.clone(), with_body(text, p, &a.body))];
        let (ok, lines) = check(fake.clone()).await?;
        let mut end = judge(ok, &lines, p);
        if !a.small && end != Ended::Fooled && !bare.is_empty() {
            let (ok, lines) = check([fake, bare.clone()].concat()).await?;
            end = either(end, judge(ok, &lines, p));
        }
        trial.rows[i].1 = Some(end);
        shown(&trial);
    }
    Ok(trial)
}

/// The verdict of a trial, its title and its text.
pub fn verdict(t: &Trial) -> (Verdict, &'static str, String) {
    let ended = |f: &dyn Fn(&Attack, &Ended) -> bool| t.rows.iter().filter(|(a, e)| e.as_ref().is_some_and(|e| f(a, e))).count();
    let fooled = ended(&|a, e| !a.small && *e == Ended::Fooled);
    let caught = ended(&|_, e| matches!(e, Ended::Caught(_)));
    let small = ended(&|a, e| a.small && *e == Ended::Fooled);
    let more = if small > 0 { format!(" {small} small mistake(s) also passed: look whether they matter.") } else { String::new() };
    match () {
        _ if t.rows.iter().any(|(_, e)| e.is_none()) => (Verdict::Attacking, "Attacking…", "Each wrong version is checked by Rattle.".into()),
        _ if fooled > 0 => (Verdict::Weak, "This promise is weak", format!("Rattle accepts {fooled} version(s) that ignore what the function is for. The promise doesn't rule them out.{more}")),
        _ if caught == 0 && small == 0 => (Verdict::Unknown, "No attack could be tried", "It says nothing about the promise.".into()),
        _ if caught == 0 => (Verdict::Unknown, "Not clear yet", format!("Rattle turned down no wrong version, and no plain fake could be tried.{more}")),
        _ if t.proved == Some(false) => (Verdict::Unknown, "Not clear yet", format!("Rattle hasn't proved the real code either, so \"not accepted\" says little.{more}")),
        _ => (Verdict::Held, "No simple fake got through", format!("Rattle accepted none of the plain fakes. That is a good sign, not a proof that the promise says all you want.{more}")),
    }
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

    #[test]
    fn a_fake_is_tried_without_the_real_codes_proofs() {
        let p = one("fn hit(x: u8) -> u8 { x }");
        let antt = "from RattleGenerated.Prelude use ThisTarget\nmod proofs where\n\nfrom Rattle.a.crate.needs use count-loop-goal, hit-returns-goal\nfrom Rattle.a.crate.given {l} use\n    hit-given\nfrom Rattle.a.specs use hit\n\n-- A lemma.\nhits : N\nhits = 1\n\nabbrev pub hit : hit-given\nhit = record {\n  loop-i = 1;\n}\n\npub hit-returns : hit-returns-goal\nunfolding hits\nhit-returns known =\n  hits\n\npub count-loop : count-loop-goal\ncount-loop _ = hits\n";
        assert_eq!(
            without_proofs(antt, &p),
            "from RattleGenerated.Prelude use ThisTarget\nmod proofs where\n\nfrom Rattle.a.crate.needs use count-loop-goal\nfrom Rattle.a.specs use hit\n\n-- A lemma.\nhits : N\nhits = 1\n\npub count-loop : count-loop-goal\ncount-loop _ = hits\n"
        );
        let other = "from Rattle.a.crate.needs use\n    b-goal,\n    c-goal\nb = 1";
        assert_eq!(without_proofs(other, &p), other, "nothing of it: not a byte changes");
    }

    #[test]
    fn a_proof_is_known_by_its_functions_name() {
        let about = |id: &str, proof: &str| is_about(proof, &Promise { id: id.into(), name: id.rsplit("::").next().unwrap().into(), ..one("fn f() {}") });
        assert!(about("a::hit", "hit") && about("a::hit", "hit-loop-i-preserved"));
        assert!(!about("a::hit", "hit_all-returns") && !about("a::hit", "back-hit-returns") && !about("a::hit", "impl-T-hit"));
        assert!(about("a::back::run", "back-run-returns") && !about("a::back::run", "run-returns"));
        assert!(about("a::Node::sum", "impl-Node-sum-size") && about("a::Job::cmp", "impl-Ord-for-Job-cmp"));
        assert!(!about("a::Node::sum", "impl-Leaf-sum") && !about("a::Node::sum", "sum-returns"));
    }

    #[test]
    fn an_attack_checks_each_fake_with_the_proofs_and_without() {
        let text = "fn f(x: u8) -> u8 { x + 1 }";
        let p = one(text);
        let krate = Crate { name: "a".into(), ..Crate::default() };
        let sources = [("src/lib.rt", text), ("proofs/Lib.antt", "f-returns : N\nf-returns = 1\n"), ("other/proofs/Lib.antt", "f-returns = 1\n")].map(|(f, t)| (f.to_string(), t.to_string()));
        let mut asked: Vec<Vec<String>> = vec![];
        let mut steps = 0;
        // Rattle takes "always 0", but only without the real code's proofs.
        let check = async |files: Vec<(String, String)>| {
            asked.push(files.iter().map(|(f, _)| f.clone()).collect());
            let ok = files.is_empty() || files.len() == 2 && files[0].1.contains("{ 0 }") && files[1].1.is_empty();
            Ok((ok, vec!["error: `f` has goals that its tactic doesn't prove".to_string(), "  --> src/lib.rt:1:1".into()]))
        };
        let t = aio::rt().block_on(attack(&p, &krate, &sources, check, |_| steps += 1)).unwrap();
        let ends: Vec<(&str, Ended)> = t.rows.iter().map(|(a, e)| (a.what.as_str(), e.clone().unwrap())).collect();
        assert_eq!(ends[..3], [("always gives 0", Ended::Fooled), ("always gives 255", Ended::Caught(None)), ("just gives back x", Ended::Caught(None))]);
        assert_eq!((t.proved, steps, ends.len()), (Some(true), 5, 4));
        let (alone, both) = (vec!["src/lib.rt"], vec!["src/lib.rt", "proofs/Lib.antt"]);
        assert_eq!(asked, [vec![], alone.clone(), both.clone(), alone.clone(), both.clone(), alone.clone(), both, alone], "a small mistake keeps the proofs");
        let broken = aio::rt().block_on(attack(&p, &krate, &sources, async |_| Ok((false, vec!["error: no such type".into()])), |_| {}));
        assert!(broken.unwrap_err().contains("as it is: no such type"));
    }

    #[test]
    fn a_verdict_says_no_more_than_the_attacks_showed() {
        let row = |small, e| (Attack { what: "x".into(), body: "{}".into(), small }, e);
        let of = |proved, rows| {
            let (v, title, _) = verdict(&Trial { proved: Some(proved), rows });
            (v, title)
        };
        let (no, yes) = (Some(Ended::Caught(None)), Some(Ended::Fooled));
        assert_eq!(of(true, vec![row(false, None)]).0, Verdict::Attacking);
        assert_eq!(of(true, vec![row(false, yes.clone()), row(false, no.clone())]).0, Verdict::Weak);
        assert_eq!(of(true, vec![row(false, no.clone()), row(true, yes.clone())]).0, Verdict::Held);
        assert_eq!(of(false, vec![row(false, no)]), (Verdict::Unknown, "Not clear yet"));
        assert_eq!(of(true, vec![row(true, yes)]), (Verdict::Unknown, "Not clear yet"), "nothing was caught");
        assert_eq!(of(true, vec![row(false, Some(Ended::Unclear("x".into())))]), (Verdict::Unknown, "No attack could be tried"));
        assert_eq!(of(true, vec![]).0, Verdict::Unknown);
    }

    #[test]
    fn a_fake_accepted_either_way_is_accepted() {
        let (no, odd) = (Ended::Caught(None), Ended::Unclear("x".into()));
        assert_eq!(either(odd.clone(), no.clone()), no);
        assert_eq!(either(no.clone(), Ended::Fooled), Ended::Fooled);
        assert_eq!(either(no.clone(), odd.clone()), no);
        assert_eq!(either(odd.clone(), Ended::Unclear("y".into())), odd);
    }
}
