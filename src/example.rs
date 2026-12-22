//! Judges a wrong version of a function on small examples, for when no proof
//! can: Rattle runs it, then says whether the promise alone rules out what it
//! gave. No I/O: this writes the code to ask with, and reads the answers.
use crate::attack::{Ended, Fault, faults};
use crate::promise::{self, Crate, Promise, blanked, is_word};
use crate::types::{Dice, Types};
use std::collections::BTreeMap;

/// Examples run at most, and of those where the wrong version differs, how
/// many are held against the promise.
const TRIED: usize = 200;
const PICKED: usize = 6;
/// Names of what this adds to a file: consts to run code, and functions to prove.
const PROBE: &str = "rtide_probe";
const RUN: &str = "RTIDE_RUN";
/// Undefined behavior in arithmetic and indexing: no promise allows it.
const BROKEN: &[&str] = &["Overflow", "DivisionByZero", "ShiftOutOfRange", "IndexOutOfRange"];

/// Files to change (path, text), and the start of the names to check.
pub type Ask = (Vec<(String, String)>, String);

/// A function that can be tried on examples.
pub struct Bench<'a> {
    p: &'a Promise,
    /// The crate's files, changed so that a constant may run the function.
    files: Vec<(String, String)>,
    /// `Game::` for a method.
    of: String,
    /// The arguments of each example, one value for each parameter.
    examples: Vec<Vec<String>>,
    /// What it gives back and changes, part by part: (code, its type).
    parts: Vec<(String, String)>,
    only: String,
}

/// An example's place in `Bench::examples`, and what the wrong version does there.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Seen {
    Differs(usize),
    Breaks(usize),
}

impl<'a> Bench<'a> {
    /// None if `p` is of a kind that no example can be made for.
    pub fn new(p: &'a Promise, krate: &Crate, sources: &[(String, String)]) -> Option<Self> {
        let text = &sources.iter().find(|(f, _)| *f == p.path)?.1;
        // A `.rs` file can't have the contract that this asks with.
        if !p.path.ends_with(".rt") || p.clauses.iter().any(|c| c.kind.ends_with(" io")) {
            return None;
        }
        let of = match around(text, p.span.0) {
            None => String::new(),
            Some(head) => format!("{}::", head.strip_prefix("impl ").filter(|h| !h.contains([' ', '<', '('])).map(str::trim)?),
        };
        let types = Types::read(sources, krate, &p.path);
        let given = |ty: &str| crate::attack::itself(ty, p);
        let changed = p.params.iter().enumerate().filter_map(|(i, (_, t))| Some((format!("a{i}"), given(crate::attack::changed_type(t)?))));
        let result = Some(("r".to_string(), given(&p.result))).filter(|(_, t)| !t.is_empty() && t != "()");
        let known = numbers(sources, krate);
        let parts: Vec<(String, String)> = result.into_iter().chain(changed).flat_map(|(place, t)| types.leaves(&t, &place, &known)).collect();
        if parts.is_empty() {
            return None;
        }
        let mut dice = Dice::new(&known);
        let one = |dice: &mut Dice| p.params.iter().map(|(_, t)| types.sample(&given(owned(t)), dice)).collect::<Option<Vec<String>>>();
        let count = if p.params.is_empty() { 1 } else { TRIED };
        let mut examples = (0..count).map(|_| one(&mut dice)).collect::<Option<Vec<_>>>()?;
        examples.sort();
        examples.dedup();
        let modules = promise::modules(&p.path, krate);
        let only = modules.iter().copied().chain([PROBE]).collect::<Vec<_>>().join("-");
        Some(Bench { p, files: runnable(p, krate, sources)?, of, examples, parts, only })
    }

    /// The files with `body` as a second function beside the real one, and `code`.
    fn ask(&self, body: &str, code: &str) -> Ask {
        let (at, p) = (self.p.path.as_str(), self.p);
        let mut files = self.files.clone();
        if let Some((_, text)) = files.iter_mut().find(|(f, _)| f == at) {
            // `const` was put before some `fn`s: its own body is found again.
            let real = promise::promises(&[(at.to_string(), text.clone())], &[Crate { package: at.split_once("src/").map_or("", |(d, _)| d.trim_end_matches('/')).into(), ..Crate::default() }]);
            if let Some(q) = real.iter().find(|q| q.name == p.name && q.sig == p.sig && q.line == p.line) {
                let sig = text[name_end(text, q)..q.sig_end].trim_end();
                *text = format!("{}\nconst fn rtide_wrong{sig} {body}\n{}\n{code}", &text[..q.body.1], &text[q.body.1..]);
            }
        }
        (files, self.only.clone())
    }

    /// Code that calls `name` on example `i`: its variables, then `r`.
    fn call(&self, name: &str, i: usize) -> String {
        let made = self.p.params.iter().zip(&self.examples[i]).enumerate().map(|(n, ((_, t), v))| format!("let {}a{n}{} = {v}; ", if t.starts_with('&') && crate::attack::changed_type(t).is_some() { "mut " } else { "" }, typed(t, v)));
        let args = self.p.params.iter().enumerate().map(|(n, (_, t))| match () {
            _ if crate::attack::changed_type(t).is_some() => format!("&mut a{n}"),
            _ if t.starts_with('&') => format!("&a{n}"),
            _ => format!("a{n}"),
        });
        format!("{}let r = {}{name}({});", made.collect::<String>(), self.of, args.collect::<Vec<_>>().join(", "))
    }

    /// A part of what `name` gives on example `i`.
    fn part(&self, name: &str, i: usize, code: &str) -> String {
        format!("{{ {} {code} }}", self.call(name, i))
    }

    /// Runs the real and the wrong version on every example.
    fn run(&self, body: &str) -> Ask {
        let all = |name: &str, i: usize| self.part(name, i, &format!("({},)", self.parts.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>().join(", ")));
        let differ = (0..self.parts.len()).map(|k| format!("x.{k} != y.{k}")).collect::<Vec<_>>().join(" || ");
        let lines = (0..self.examples.len()).map(|i| {
            format!("const {RUN}_R{i}: () = {{ let _x = {}; }};\nconst {RUN}_D{i}: () = {{ let x = {}; let y = {}; if {differ} {{ rtide_stop() }} }};\n", all(&self.p.name, i), all(&self.p.name, i), all("rtide_wrong", i))
        });
        self.ask(body, &format!("{STOP}fn {PROBE}() {{}}\n{}", lines.collect::<String>()))
    }

    /// Runs each part by itself on the picked examples.
    fn compare(&self, body: &str, picked: &[usize]) -> Ask {
        let lines = picked.iter().flat_map(|i| self.parts.iter().enumerate().map(move |(k, (c, _))| (*i, k, c)));
        let lines = lines.map(|(i, k, c)| format!("const {RUN}_{i}_{k}: () = if {} != {} {{ rtide_stop() }};\n", self.part(&self.p.name, i, c), self.part("rtide_wrong", i, c)));
        self.ask(body, &format!("{STOP}fn {PROBE}() {{}}\n{}", lines.collect::<String>()))
    }

    /// Asks for a proof, from the promise alone, that the real function never
    /// gives what the wrong one gave. `_no` asks for a false one: Rattle gives
    /// that only where the example itself can't be.
    fn hold(&self, body: &str, picked: &[(Seen, Vec<usize>)]) -> Ask {
        let probe = |name: String, i: usize, said: &str| format!("fn {PROBE}_{name}() -> bool ensures {{ result ≡ true }} {{ {} {said} }}\n", self.call(&self.p.name, i));
        let lines = picked.iter().map(|(seen, parts)| match seen {
            Seen::Breaks(i) => probe(format!("{i}_no"), *i, "false") + &probe(format!("{i}_ok"), *i, "true"),
            Seen::Differs(i) => {
                let each = parts.iter().map(|k| {
                    let (code, ty) = &self.parts[*k];
                    format!("const {RUN}_{i}_{k}: {ty} = {};\n{}", self.part("rtide_wrong", *i, code), probe(format!("{i}_{k}"), *i, &format!("({code}) != {RUN}_{i}_{k}")))
                });
                probe(format!("{i}_no"), *i, "false") + &each.collect::<String>()
            }
        });
        self.ask(body, &lines.collect::<String>())
    }

    /// The example in words: its short values, three at most.
    fn words(&self, i: usize) -> Option<String> {
        let short = self.p.params.iter().zip(&self.examples[i]).filter(|(_, v)| v.len() < 20).take(3);
        Some(short.map(|((n, _), v)| format!("{n} = {v}")).collect::<Vec<_>>().join(", ")).filter(|w| !w.is_empty())
    }
}

/// It ends a constant's run with an error, at the line of that constant.
const STOP: &str = "const fn rtide_stop() { let a: [u8; 1] = [0]; let mut i = 0; while i < 2 { let _x = a[i]; i += 1; } }\n";

/// Whether examples show that the promise rules out `body`; `why` is why no
/// proof could tell. Each question goes to `check`.
pub async fn judge(bench: &Bench<'_>, body: &str, why: String, check: &mut impl AsyncFnMut(Vec<(String, String)>, Option<String>) -> Result<(bool, Vec<String>), String>) -> Result<Ended, String> {
    let odd = |f: &Fault| !f.open && !f.what.contains("computing this constant");
    let ask = bench.run(body);
    let (_, lines) = check(ask.0.clone(), Some(ask.1.clone())).await?;
    let found = faults(&lines);
    // Something in it can't run while compiling, such as a call to the library.
    if found.iter().any(odd) {
        return Ok(Ended::Unclear(why));
    }
    let seen = seen(&named(&ask, bench.p, &found), bench.examples.len());
    if seen.is_empty() {
        return Ok(Ended::Unclear("no small example shows a difference".into()));
    }
    let ids: Vec<usize> = seen.iter().filter_map(|s| if let Seen::Differs(i) = s { Some(*i) } else { None }).collect();
    let apart = if ids.is_empty() {
        BTreeMap::new()
    } else {
        let ask = bench.compare(body, &ids);
        let (_, lines) = check(ask.0.clone(), Some(ask.1.clone())).await?;
        named(&ask, bench.p, &faults(&lines))
    };
    let parts = |i: usize| (0..bench.parts.len()).filter(|k| apart.contains_key(&format!("{RUN}_{i}_{k}"))).collect();
    let picked: Vec<(Seen, Vec<usize>)> = seen.into_iter().map(|s| (s, if let Seen::Differs(i) = s { parts(i) } else { vec![] })).collect();
    let ask = bench.hold(body, &picked);
    let (ok, lines) = check(ask.0.clone(), Some(ask.1.clone())).await?;
    let found = faults(&lines);
    // One false claim is asked for each example: no error at all is no answer.
    if ok || found.is_empty() || found.iter().any(|f| !f.open) {
        return Ok(Ended::Unclear(why));
    }
    let refused = named(&ask, bench.p, &found);
    Ok(match picked.iter().find(|(s, parts)| ruled_out(*s, parts, &refused)) {
        Some((Seen::Differs(i) | Seen::Breaks(i), _)) => Ended::Caught(bench.words(*i)),
        None => Ended::Unclear("small examples differ, but Rattle has no proof that the promise forbids that".into()),
    })
}

/// The errors by the name of the const or function at their line.
fn named(ask: &Ask, p: &Promise, found: &[Fault]) -> BTreeMap<String, String> {
    let text = ask.0.iter().find(|(f, _)| *f == p.path).map_or("", |(_, t)| t);
    let lines: Vec<&str> = text.lines().collect();
    let at = |f: &Fault| {
        let line = lines.get(f.line.checked_sub(1)?)?;
        let name: String = line.strip_prefix("const ").or(line.strip_prefix("fn "))?.chars().take_while(|c| is_word(*c)).collect();
        (name.starts_with(RUN) || name.starts_with(PROBE)).then(|| (name, f.what.clone()))
    };
    found.iter().filter(|f| p.path.ends_with(&f.path) || f.path.ends_with(&p.path)).filter_map(at).collect()
}

/// The examples to hold against the promise, of `count` that ran. One where
/// the real code fails too isn't an example of it.
fn seen(errors: &BTreeMap<String, String>, count: usize) -> Vec<Seen> {
    let fit = (0..count).filter(|i| !errors.contains_key(&format!("{RUN}_R{i}")));
    let all: Vec<Seen> = fit
        .filter_map(|i| {
            let what = errors.get(&format!("{RUN}_D{i}"))?;
            match () {
                _ if what.contains("rtide_stop") => Some(Seen::Differs(i)),
                _ if BROKEN.iter().any(|b| what.contains(&format!("faulted: {b}"))) => Some(Seen::Breaks(i)),
                _ => None,
            }
        })
        .collect();
    let every = all.len().div_ceil(PICKED).max(1);
    all.into_iter().step_by(every).collect()
}

/// Whether Rattle proved a claim that rules out the wrong version, and not the false one.
fn ruled_out(seen: Seen, parts: &[usize], refused: &BTreeMap<String, String>) -> bool {
    let proved = |name: String| !refused.contains_key(&format!("{PROBE}_{name}"));
    match seen {
        Seen::Breaks(i) => !proved(format!("{i}_no")) && proved(format!("{i}_ok")),
        Seen::Differs(i) => !proved(format!("{i}_no")) && parts.iter().any(|k| proved(format!("{i}_{k}"))),
    }
}

/// `T` of `&T` and `&mut T`.
pub fn owned(ty: &str) -> &str {
    let t = crate::attack::changed_type(ty).or_else(|| ty.strip_prefix('&')).unwrap_or(ty);
    if t.starts_with('\'') { t.split_once(' ').map_or(t, |(_, t)| t) } else { t }
}

/// The type to write for a value, where the value alone doesn't say it.
fn typed(ty: &str, value: &str) -> String {
    match owned(ty).strip_prefix('[').and_then(|t| t.strip_suffix(']')).filter(|t| !t.contains(';')) {
        // A slice's example is an array.
        Some(t) => format!(": [{t}; {}]", promise::split(&value.chars().collect::<Vec<_>>(), 1, value.chars().count() - 1).len()),
        None if owned(ty).contains("Self") => String::new(),
        None => format!(": {}", owned(ty)),
    }
}

/// The head of the block around a place, as `impl Game`; none at a file's top.
fn around(text: &str, at: usize) -> Option<String> {
    let m = blanked(&text.chars().collect::<Vec<_>>());
    let end = text[..at].chars().count();
    let mut depth = 0;
    let open = (0..end).rev().find(|i| {
        depth += match m[*i] {
            '}' => 1,
            '{' => -1,
            _ => 0,
        };
        depth < 0
    })?;
    let from = (0..open).rev().find(|i| matches!(m[*i], '{' | '}' | ';' | ']')).map_or(0, |i| i + 1);
    Some(m[from..open].iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Where a function's name ends, in its file.
fn name_end(text: &str, p: &Promise) -> usize {
    fn_at(text, p).map_or(p.sig_end, |at| at + text[at..].find(&p.name).unwrap_or(0) + p.name.len())
}

/// Where its `fn` is.
fn fn_at(text: &str, p: &Promise) -> Option<usize> {
    let head = &text[p.span.0..p.sig_end];
    let fits = |i: &usize| {
        let after = head[i + 3..].trim_start();
        !head[..*i].ends_with(is_word) && after.strip_prefix(p.name.as_str()).is_some_and(|r| !r.starts_with(is_word))
    };
    head.match_indices("fn ").map(|(i, _)| i).filter(fits).last().map(|i| p.span.0 + i)
}

/// The crate's files that change so that a constant may run `p`: it and what
/// it calls get `const`, and the crate may run other crates' code for one.
fn runnable(p: &Promise, krate: &Crate, sources: &[(String, String)]) -> Option<Vec<(String, String)>> {
    let text = |path: &str| sources.iter().find(|(f, _)| f == path).map_or("", |(_, t)| t.as_str());
    let all: Vec<Promise> = promise::promises(sources, std::slice::from_ref(krate));
    let mut called: Vec<&Promise> = vec![all.iter().find(|q| q.path == p.path && q.span == p.span)?];
    let mut next = 0;
    while let Some(q) = called.get(next) {
        let body: String = blanked(&text(&q.path)[q.body.0..q.body.1].chars().collect::<Vec<_>>()).into_iter().collect();
        let words: Vec<&str> = body.split(|c| !is_word(c)).collect();
        let more: Vec<&Promise> = all.iter().filter(|c| words.contains(&c.name.as_str()) && !called.iter().any(|d| std::ptr::eq(*d, *c))).collect();
        // It would run the real one where the wrong one calls itself.
        if next == 0 && words.contains(&p.name.as_str()) {
            return None;
        }
        called.extend(more);
        next += 1;
    }
    let mut at: Vec<(&str, usize)> = called.iter().filter_map(|q| Some((q.path.as_str(), const_at(text(&q.path), q)?))).collect();
    at.sort();
    let mut out: BTreeMap<&str, String> = BTreeMap::from([(p.path.as_str(), text(&p.path).to_string())]);
    for (path, i) in at.into_iter().rev() {
        out.entry(path).or_insert_with(|| text(path).to_string()).insert_str(i, "const ");
    }
    let mut out: Vec<(String, String)> = out.into_iter().map(|(f, t)| (f.to_string(), t)).collect();
    let folder = if krate.package.is_empty() { String::new() } else { format!("{}/", krate.package) };
    let (file, build) = sources.iter().find(|(f, _)| *f == format!("{folder}BUILD.bazel") || *f == format!("{folder}BUILD"))?;
    let name = format!("name = \"{}\"", krate.name);
    if !build.contains("const_eval") && build.contains(&name) {
        out.push((file.clone(), build.replacen(&name, &format!("const_eval = True, {name}"), 1)));
    }
    Some(out)
}

/// Where `const` can go before its `fn`: a trait's function can't have it.
fn const_at(text: &str, q: &Promise) -> Option<usize> {
    let at = fn_at(text, q)?;
    let before = text[q.span.0..at].split_whitespace().last().unwrap_or("");
    let own = around(text, q.span.0).is_none_or(|h| h.starts_with("mod ") || h.contains("impl") && !h.contains(" for "));
    (own && !matches!(before, "const" | "async" | "unsafe") && !before.ends_with('"')).then_some(at)
}

/// The numbers a crate's code names, and its constants by name.
fn numbers(sources: &[(String, String)], krate: &Crate) -> BTreeMap<String, u128> {
    let src = if krate.package.is_empty() { "src/".into() } else { format!("{}/src/", krate.package) };
    let code: Vec<String> = sources.iter().filter(|(f, _)| f.starts_with(&src) && f.ends_with(".rt")).map(|(_, t)| blanked(&t.chars().collect::<Vec<_>>()).into_iter().collect()).collect();
    let mut out = BTreeMap::new();
    for word in code.iter().flat_map(|t| t.split(|c| !is_word(c))) {
        if let Some(n) = number(word) {
            out.insert(word.to_string(), n);
        }
    }
    // A constant may rest on ones further down.
    let consts: Vec<(&str, &str)> = code.iter().flat_map(|t| t.split("const ").skip(1)).filter_map(|c| c.split(';').next()?.split_once('=')).filter_map(|(name, v)| Some((name.split_once(':')?.0.trim(), v))).collect();
    for _ in 0..4 {
        for (name, v) in &consts {
            if let Some(n) = sum(v, &out) {
                out.insert(name.to_string(), n);
            }
        }
    }
    out
}

/// `4_000u32` as a number.
pub fn number(word: &str) -> Option<u128> {
    if !word.starts_with(|c: char| c.is_ascii_digit()) || word.starts_with("0x") || word.starts_with("0b") || word.starts_with("0o") {
        return None;
    }
    word.split(['u', 'i']).next()?.replace('_', "").parse().ok()
}

/// The value of `ROWS * 2 + 1`: sums of products of numbers and names.
pub fn sum(code: &str, known: &BTreeMap<String, u128>) -> Option<u128> {
    let factor = |w: &str| number(w.trim()).or_else(|| known.get(w.trim().rsplit("::").next()?).copied());
    let product = |t: &str| t.split('*').map(factor).try_fold(1u128, |a, b| a.checked_mul(b?));
    let mut rest = code.trim();
    let mut total = 0u128;
    let mut minus = false;
    loop {
        let end = rest.find(['+', '-']).unwrap_or(rest.len());
        let n = product(&rest[..end])?;
        total = if minus { total.checked_sub(n)? } else { total.checked_add(n)? };
        let Some(sign) = rest[end..].chars().next() else { return Some(total) };
        (minus, rest) = (sign == '-', &rest[end + 1..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HIVE: &str = "ghost { from std.List use map };
const ROWS: usize = 2;
const CELLS: usize = ROWS * 2 + 1;
enum Way { Up, Down(u8) }
struct Hive { lit: [bool; CELLS], way: Way }
impl Hive {
    /// Not fn step here.
    pub fn step(&mut self, by: u8) -> Option<u8>
        ensures { result ≡ None }
    {
        self.lit[0] = low(by); None
    }
}
fn low(x: u8) -> bool { x < 9 }
fn other(x: u8) -> bool { x < 9 }
fn again(x: u8) -> u8 ensures { result ≡ x } { again(x) }
fn grow(x: Vec<u8>) -> u8 ensures { result ≡ 1 } { 1 }
impl Ord for Hive { fn cmp(&self, o: &Hive) -> bool ensures { result ≡ true } { true } }
";

    fn sources(code: &str) -> Vec<(String, String)> {
        [("BUILD.bazel", "rattle_library(\n    name = \"a\",\n)\n"), ("src/lib.rt", code)].map(|(f, t)| (f.to_string(), t.to_string())).to_vec()
    }

    fn krate() -> Crate {
        Crate { name: "a".into(), ..Crate::default() }
    }

    fn named_fn(code: &str, name: &str) -> Promise {
        promise::promises(&sources(code), &[krate()]).into_iter().find(|p| p.name == name).unwrap()
    }

    #[test]
    fn a_wrong_version_stands_beside_the_real_one() {
        let p = named_fn(HIVE, "step");
        let b = Bench::new(&p, &krate(), &sources(HIVE)).unwrap();
        let (files, only) = b.run("{ None }");
        let text = &files.iter().find(|(f, _)| f == "src/lib.rt").unwrap().1;
        assert!(text.contains("pub const fn step(&mut self, by: u8) -> Option<u8>\n        ensures"));
        assert!(text.contains("low(by); None\n    }\nconst fn rtide_wrong(&mut self, by: u8) -> Option<u8> { None }\n"));
        assert!(text.contains("\nconst fn low(") && text.contains("\nfn other("), "only what it calls");
        assert!(files.iter().any(|(f, t)| f == "BUILD.bazel" && t.contains("const_eval = True, name = \"a\"")));
        assert_eq!(only, "rtide_probe");
        let codes: Vec<&str> = b.parts.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(codes[..3], ["match r { Some(_) => true, None => false }", "match r { Some(p0) => p0, _ => 0 }", "a0.lit[0]"]);
        assert_eq!(codes[7..], ["match a0.way { Way::Up => 0, Way::Down(_) => 1 }", "match a0.way { Way::Down(p1) => p1, _ => 0 }"]);
        assert!(b.call("step", 0).starts_with("let mut a0: ") || b.call("step", 0).starts_with("let mut a0 = Hive { lit: ["));
        assert!(b.call("step", 0).ends_with("let r = Hive::step(&mut a0, a1);"));
    }

    #[test]
    fn what_has_no_example_isnt_tried() {
        for no in ["again", "grow", "cmp"] {
            assert!(Bench::new(&named_fn(HIVE, no), &krate(), &sources(HIVE)).is_none(), "{no}");
        }
    }

    #[test]
    fn a_slice_and_a_module_are_asked_for_as_rattle_names_them() {
        let code = "fn most(items: &[u8]) -> u8 ensures { result ≡ 1 } { 1 }";
        let files = [sources("mod deep;"), vec![("src/deep.rt".into(), code.into())]].concat();
        let p = promise::promises(&files, &[krate()]).remove(0);
        let b = Bench::new(&p, &krate(), &files).unwrap();
        assert_eq!(b.only, "deep-rtide_probe");
        assert!((0..b.examples.len()).all(|i| b.call("most", i).starts_with("let a0: [u8; ") && b.call("most", i).ends_with("= most(&a0);")));
        let empty = b.examples.iter().position(|e| e[0] == "[]").unwrap();
        assert_eq!(b.call("most", empty), "let a0: [u8; 0] = []; let r = most(&a0);");
    }

    #[test]
    fn a_constants_number_is_known() {
        let known = numbers(&sources(HIVE), &krate());
        assert_eq!((known["ROWS"], known["CELLS"], known["9"]), (2, 5, 9));
        assert_eq!(sum("ROWS * CELLS - 4_0u8 / 2", &known), None, "it knows no division");
        assert_eq!((sum("2 - 3", &known), sum("CELLS - ROWS + 1", &known)), (None, Some(4)));
    }

    /// Rattle's answer to each question, by the names it has an error for.
    fn asked(answers: &[&[(&str, &str)]]) -> Ended {
        let code = "fn f(x: u8) -> u8 ensures { result ≡ x } { x }";
        let p = named_fn(code, "f");
        let all = sources(code);
        let b = Bench::new(&p, &krate(), &all).unwrap();
        let mut answers = answers.iter();
        let mut check = async |files: Vec<(String, String)>, _: Option<String>| {
            let text = files.into_iter().find(|(f, _)| f == "src/lib.rt").unwrap().1;
            let line = |name: &str| text.lines().position(|l| l.contains(&format!(" {name}:")) || l.contains(&format!(" {name}("))).unwrap_or_else(|| panic!("no {name}")) + 1;
            let lines: Vec<String> = answers.next().unwrap().iter().flat_map(|(name, what)| [format!("error: {what}"), format!("  --> src/lib.rt:{}:1", line(name))]).collect();
            Ok((lines.is_empty(), lines))
        };
        aio::rt().block_on(judge(&b, "{ 0 }", "no proof".into(), &mut check)).unwrap()
    }

    #[test]
    fn a_promise_rules_out_only_what_rattle_proves_on_a_real_example() {
        const DIFFERS: &str = "computing this constant faulted: IndexOutOfRange, in `a::rtide_stop`";
        const BREAKS: &str = "computing this constant faulted: Overflow, in `a::rtide_wrong`";
        const OPEN: &str = "`x` has goals that its tactic doesn't prove";
        let differs: &[(&str, &str)] = &[("RTIDE_RUN_D1", DIFFERS)];
        let part: &[(&str, &str)] = &[("RTIDE_RUN_1_0", DIFFERS)];
        let caught = |e: Ended| matches!(e, Ended::Caught(Some(x)) if x.starts_with("x = "));
        let unclear = |e: Ended| if let Ended::Unclear(why) = e { why } else { panic!("{e:?}") };
        assert!(caught(asked(&[differs, part, &[("rtide_probe_1_no", OPEN)]])));
        assert!(unclear(asked(&[differs, part, &[("rtide_probe_1_no", OPEN), ("rtide_probe_1_0", OPEN)]])).contains("no proof that"));
        assert!(unclear(asked(&[differs, part, &[("rtide_probe_1_0", OPEN)]])).contains("no proof that"), "a false claim passed: the example can't be");
        assert_eq!(unclear(asked(&[differs, part, &[]])), "no proof", "Rattle checked nothing");
        assert_eq!(unclear(asked(&[differs, part, &[("rtide_probe_1_no", "no such type")]])), "no proof");
        assert!(caught(asked(&[&[("RTIDE_RUN_D1", BREAKS)], &[("rtide_probe_1_no", OPEN)]])));
        assert!(unclear(asked(&[&[("RTIDE_RUN_D1", BREAKS)], &[("rtide_probe_1_no", OPEN), ("rtide_probe_1_ok", OPEN)]])).contains("no proof that"), "`requires` rules the example out");
        assert!(unclear(asked(&[&[("RTIDE_RUN_D1", BREAKS), ("RTIDE_RUN_R1", BREAKS)]])).contains("no small example"), "the real code fails there too");
        assert!(unclear(asked(&[&[]])).contains("no small example"));
        assert_eq!(unclear(asked(&[&[("rtide_wrong", "only a `const fn` can be called here")]])), "no proof");
    }
}
