//! What each function promises, read from the project's text: its contract,
//! what that contract is built on, and where it says less than it seems to.
//! No compiler and no I/O.
use std::collections::{BTreeMap, BTreeSet};

/// One clause of a contract: `ensures sum { … }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Clause {
    /// `requires`, `ensures`, `ensures io`, `panics_only_if`…
    pub kind: String,
    pub name: String,
    /// What is between the braces.
    pub text: String,
    pub line: usize,
}

/// Something about a contract that a reader may not expect.
#[derive(Clone, Debug, PartialEq)]
pub struct Trap {
    /// It likely means something else than it says; else it is only good to know.
    pub bad: bool,
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Promise {
    /// `crate::module::Type::name`.
    pub id: String,
    pub name: String,
    /// The file, relative to the project.
    pub path: String,
    pub line: usize,
    pub col: usize,
    pub public: bool,
    /// The signature, without its contract, on one line.
    pub sig: String,
    pub docs: String,
    /// `total`, `never_panics`, `unconfined`, `partial`, `unproved`: its own or its crate's.
    pub marks: Vec<String>,
    pub clauses: Vec<Clause>,
    /// The project's definitions that the clauses are built on: (name, text).
    pub basis: Vec<(String, String)>,
    pub traps: Vec<Trap>,
    pub params: Vec<(String, String)>,
    /// The result's type; empty: none.
    pub result: String,
    /// From its first attribute or word to its body's end, and its body with
    /// the braces, in bytes of its file.
    pub span: (usize, usize),
    pub body: (usize, usize),
    /// Where its signature ends and its contract may start.
    pub sig_end: usize,
}

impl Promise {
    pub fn is(&self, mark: &str) -> bool {
        self.marks.iter().any(|m| m == mark)
    }

    /// Whether it says anything of what the function gives back or changes.
    pub fn says_result(&self) -> bool {
        self.clauses.iter().any(|c| c.kind.starts_with("ensures") || c.kind.starts_with("spec") || c.kind.starts_with("always"))
    }

    /// What a person approves: the signature, the marks, each clause, and each
    /// definition behind them. Any change to its meaning in the project changes it.
    pub fn approved_text(&self) -> String {
        let marks = self.marks.iter().map(|m| format!("#[{m}]"));
        let clauses = self.clauses.iter().map(|c| format!("{} {{\n{}\n}}", head(c), dedent(&c.text)));
        let basis = self.basis.iter().map(|(_, t)| dedent(t));
        marks.chain([self.sig.clone()]).chain(clauses).chain(basis).collect::<Vec<_>>().join("\n")
    }
}

pub fn head(c: &Clause) -> String {
    if c.name.is_empty() { c.kind.clone() } else { format!("{} {}", c.kind, c.name) }
}

/// The lines without what indents them all, or trails, or is empty.
fn dedent(t: &str) -> String {
    let t = t.trim_matches('\n');
    let lines = || t.lines().filter(|l| !l.trim().is_empty());
    // The first line starts right after a brace: its own indent says nothing.
    let indent = |l: &str| l.chars().take_while(|c| *c == ' ').count();
    let by = lines().skip(1).map(indent).min().unwrap_or(0);
    lines().enumerate().map(|(i, l)| if i == 0 { l.trim() } else { l.get(by..).unwrap_or(l).trim_end() }).collect::<Vec<_>>().join("\n")
}

/// A crate of the project, as its BUILD file has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Crate {
    /// Its folder in the project (empty: the root).
    pub package: String,
    pub name: String,
    /// A `rattle_library`, no program of its own.
    pub library: bool,
    /// `proved = False`.
    pub unproved: bool,
    /// Modules its theorem leaves out, and the axioms it may use.
    pub left_out: Vec<String>,
    pub axioms: Vec<String>,
}

/// The crates in BUILD files, given as (package, text): each package's first
/// binary or library (the others there build the same source).
pub fn crates(builds: &[(String, String)]) -> Vec<Crate> {
    let list = |call: &str, attribute: &str| -> Vec<String> {
        let Some(at) = attribute_at(call, attribute) else { return vec![] };
        let Some(inside) = call[at..].strip_prefix('[').and_then(|r| r.split(']').next()) else { return vec![] };
        inside.split('"').skip(1).step_by(2).map(String::from).collect()
    };
    builds
        .iter()
        .filter_map(|(package, text)| {
            let text: String = text.lines().map(|l| l.split('#').next().unwrap_or("")).collect::<Vec<_>>().join("\n");
            let (at, library) = [("rattle_binary(", false), ("rattle_library(", true)].iter().filter_map(|(r, l)| Some((text.find(r)? + r.len(), *l))).min()?;
            let call = &text[at..];
            let call = &call[..call.find("\n)").unwrap_or(call.len())];
            let name = attribute_at(call, "name").and_then(|a| call[a..].split('"').nth(1))?;
            Some(Crate {
                package: package.clone(),
                name: name.into(),
                library,
                unproved: attribute_at(call, "proved").is_some_and(|a| call[a..].starts_with("False")),
                left_out: list(call, "unproved"),
                axioms: list(call, "axioms"),
            })
        })
        .collect()
}

/// Where the value of a rule's attribute starts.
fn attribute_at(call: &str, name: &str) -> Option<usize> {
    call.match_indices(name).find_map(|(i, _)| {
        let whole = !call[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_');
        let rest = &call[i + name.len()..];
        let value = rest.trim_start().strip_prefix('=')?.trim_start();
        whole.then(|| call.len() - value.len())
    })
}

/// The crate a file is of: the innermost package around it.
pub fn crate_of<'a>(path: &str, crates: &'a [Crate]) -> Option<&'a Crate> {
    crates.iter().filter(|c| c.package.is_empty() || path.strip_prefix(&c.package).is_some_and(|r| r.starts_with('/'))).max_by_key(|c| c.package.len())
}

/// The file with other clauses for `p`, given as lines of their own.
pub fn with_clauses(text: &str, p: &Promise, clauses: &str) -> String {
    format!("{}\n{clauses}\n{}", text[..p.sig_end].trim_end(), &text[p.body.0..])
}

/// Whether two versions of a project promise the same: the same functions,
/// each with the same contract and the same meaning behind it.
pub fn same_promises(old: &[Promise], new: &[Promise]) -> Result<(), String> {
    let changed = old.iter().find(|o| !new.iter().any(|n| n.id == o.id && n.approved_text() == o.approved_text()));
    match (changed, old.len() == new.len()) {
        (Some(p), _) => Err(format!("The contract of {} was changed: it must stay as it is.", p.id)),
        (None, false) => Err("A function was added outside the body: only the body may change.".into()),
        _ => Ok(()),
    }
}

/// The modules that a crate's file is, outermost first; none for its root.
pub fn modules<'a>(path: &'a str, krate: &Crate) -> Vec<&'a str> {
    let inside = path.strip_prefix(&krate.package).unwrap_or(path).trim_start_matches('/');
    let inside = inside.strip_prefix("src/").unwrap_or(inside);
    let inside = inside.rsplit_once('.').map_or(inside, |(s, _)| s);
    let inside = inside.strip_suffix("/mod").unwrap_or(inside);
    if matches!(inside, "main" | "lib") { vec![] } else { inside.split('/').collect() }
}

/// The project's promises, in file order. `files`: (path in the project, text)
/// of its `.rt`, `.rs` and `.antt` files.
pub fn promises(files: &[(String, String)], crates: &[Crate]) -> Vec<Promise> {
    let of = |path: &str| crate_of(path, crates);
    let code: Vec<(&String, &Crate, Read)> = files
        .iter()
        .filter(|(p, _)| p.ends_with(".rt") || p.ends_with(".rs"))
        .filter_map(|(p, t)| Some((p, of(p)?, read(t))))
        .filter(|(p, c, _)| p.strip_prefix(&c.package).unwrap_or(p).trim_start_matches('/').starts_with("src/"))
        .collect();
    let mut known: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (p, text) in files {
        if p.ends_with(".antt") && p.split('/').any(|d| d == "specs" || d == "lemmas") {
            for (name, def) in definitions(text) {
                known.entry(name).or_default().push(def);
            }
        }
    }
    for (_, _, r) in &code {
        for (name, def) in &r.items {
            known.entry(name.clone()).or_default().push(def.clone());
        }
    }
    let mut out = vec![];
    for (path, krate, r) in &code {
        let modules = modules(path, krate);
        // The crate's defaults are in its root.
        let root = code.iter().find(|(p, c, _)| c == krate && ["main.rt", "lib.rt", "main.rs", "lib.rs"].iter().any(|f| **p == join(&krate.package, &format!("src/{f}"))));
        let defaults = root.map(|(_, _, r)| r.defaults.clone()).unwrap_or_default();
        let left_out = modules.first().is_some_and(|m| krate.left_out.iter().any(|l| l.replace('-', "/").split('/').next() == Some(m)));
        for p in &r.promises {
            let mut p = p.clone();
            p.path = path.to_string();
            p.id = std::iter::once(krate.name.as_str()).chain(modules.iter().copied()).chain([p.id.as_str()]).collect::<Vec<_>>().join("::");
            let own = |k: &str| p.clauses.iter().any(|c| c.kind == k);
            for d in ["total", "never_panics"] {
                let replaced = own("panics_only_if") || d == "total" && own("total_if") || p.is("partial");
                if defaults.contains(d) && !p.is(d) && !replaced {
                    p.marks.push(d.into());
                }
            }
            if krate.unproved || left_out {
                p.marks.push("unproved".into());
            }
            p.marks.sort();
            p.basis = basis(&p, &r.ghosts, &known);
            p.traps = traps(&p);
            out.push(p);
        }
    }
    out
}

fn join(dir: &str, file: &str) -> String {
    if dir.is_empty() { file.into() } else { format!("{dir}/{file}") }
}

/// What a file has.
#[derive(Debug, Default)]
struct Read {
    promises: Vec<Promise>,
    /// Its types and constants: what a clause may rest on.
    items: Vec<(String, String)>,
    /// Its `ghost { from … use … };`, by the names they bring.
    ghosts: Vec<(String, String)>,
    /// `#![total]`, `#![never_panics]`.
    defaults: BTreeSet<String>,
}

pub(crate) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The text with comments, strings and characters blanked, each `char` in its
/// place. Clauses are AnTT, whose `--` and `'` are its own: they stay.
pub(crate) fn blanked(c: &[char]) -> Vec<char> {
    masked(c, true)
}

/// The text without its Rust comments, and without the lines that had nothing else.
pub(crate) fn uncommented_code(text: &str) -> String {
    let bare: String = masked(&text.chars().collect::<Vec<_>>(), false).into_iter().collect();
    let lines = text.split('\n').zip(bare.split('\n'));
    lines.filter_map(|(was, is)| if was == is { Some(is) } else { Some(is.trim_end()).filter(|l| !l.is_empty()) }).collect::<Vec<_>>().join("\n")
}

/// Comments blanked; strings and characters too, if asked.
fn masked(c: &[char], strings: bool) -> Vec<char> {
    let mut m = c.to_vec();
    let mut i = 0;
    let blank = |m: &mut Vec<char>, a: usize, b: usize| {
        for x in &mut m[a..b.min(c.len())] {
            if *x != '\n' {
                *x = ' ';
            }
        }
    };
    while i < c.len() {
        let from = i;
        let next = c.get(i + 1);
        match c[i] {
            '/' if next == Some(&'/') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
                blank(&mut m, from, i);
            }
            '/' if next == Some(&'*') => {
                let mut depth = 0;
                while i < c.len() {
                    match (c[i], c.get(i + 1)) {
                        ('/', Some('*')) => (depth, i) = (depth + 1, i + 2),
                        ('*', Some('/')) => (depth, i) = (depth - 1, i + 2),
                        _ => i += 1,
                    }
                    if depth == 0 {
                        break;
                    }
                }
                blank(&mut m, from, i);
            }
            '"' => {
                i += 1;
                while i < c.len() && c[i] != '"' {
                    i += if c[i] == '\\' { 2 } else { 1 };
                }
                i += 1;
                if strings {
                    blank(&mut m, from, i);
                }
            }
            // 'x' and '\n', and no lifetime, nor a prime after a name.
            '\'' if !(i > 0 && is_word(c[i - 1])) && (next == Some(&'\\') || c.get(i + 2) == Some(&'\'')) => {
                i += if next == Some(&'\\') { 3 } else { 2 };
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
                if strings {
                    blank(&mut m, from, i);
                }
            }
            _ => i += 1,
        }
    }
    m
}

/// The place after the bracket that closes the one at `at`.
pub(crate) fn closed(m: &[char], at: usize) -> usize {
    let mut depth = 0i32;
    for (i, ch) in m.iter().enumerate().skip(at) {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
    }
    m.len()
}

pub(crate) fn word_at(m: &[char], at: usize) -> String {
    m[at..].iter().take_while(|c| is_word(**c)).collect()
}

pub(crate) fn skip_space(m: &[char], mut at: usize) -> usize {
    while m.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    at
}

const CLAUSES: &[&str] = &["requires", "ensures", "ghost", "total_if", "panics_only_if", "canceled", "always", "spec"];

fn read(text: &str) -> Read {
    let c: Vec<char> = text.chars().collect();
    let m = blanked(&c);
    let said = |a: usize, b: usize| c[a..b.min(c.len())].iter().collect::<String>();
    let mut bytes = Vec::with_capacity(c.len() + 1);
    let mut at = 0;
    for ch in &c {
        bytes.push(at);
        at += ch.len_utf8();
    }
    bytes.push(at);
    let mut out = Read::default();
    // The scopes around: a name for a module or a type, whether it is for tests.
    let mut scopes: Vec<(Option<String>, bool)> = vec![];
    let mut pending: Option<String> = None;
    let (mut start, mut attrs, mut public) = (None::<usize>, Vec::<String>::new(), false);
    let mut i = 0;
    while i < c.len() {
        let ch = m[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '#' && matches!(m.get(i + 1), Some('[' | '!')) {
            let inner = m.get(i + 1) == Some(&'!');
            let end = closed(&m, i + 1 + usize::from(inner));
            let t = said(i, end);
            let t = t.trim_start_matches(['#', '!', '[']).trim_end_matches(']').trim().to_string();
            if inner {
                out.defaults.insert(t);
            } else {
                start.get_or_insert(i);
                attrs.push(t);
            }
            i = end;
            continue;
        }
        if !is_word(ch) {
            match ch {
                '{' => {
                    let test = attrs.iter().any(|a| a.replace(' ', "") == "cfg(test)") || scopes.last().is_some_and(|s| s.1);
                    scopes.push((pending.take(), test));
                }
                '}' => _ = scopes.pop(),
                _ => {}
            }
            if matches!(ch, '{' | '}' | ';') {
                (start, public) = (None, false);
                attrs.clear();
            }
            i += 1;
            continue;
        }
        let word = word_at(&m, i);
        let after = i + word.chars().count();
        let next = skip_space(&m, after);
        start.get_or_insert(i);
        match word.as_str() {
            "pub" => {
                public = m.get(next) != Some(&'(');
                i = if public { after } else { closed(&m, next) };
            }
            "macro_rules" => {
                let open = (after..m.len()).find(|j| matches!(m[*j], '{' | '(' | '[')).unwrap_or(m.len());
                i = closed(&m, open);
                start = None;
                attrs.clear();
            }
            "ghost" if m.get(next) == Some(&'{') => {
                let end = closed(&m, next);
                out.ghosts.extend(imports(&said(next + 1, end - 1)));
                i = end;
                start = None;
            }
            "mod" | "impl" | "trait" => {
                let to = (after..m.len()).find(|j| matches!(m[*j], '{' | ';')).unwrap_or(m.len());
                let head = said(after, to);
                pending = Some(match word.as_str() {
                    "impl" => implemented(&head),
                    _ => word_at(&m, next),
                });
                if m.get(to) == Some(&'{') && word != "mod" {
                    // A model or an invariant is part of what a clause means.
                    let ghosts = ghost_members(&c, &m, to);
                    if !ghosts.is_empty() {
                        let name = if word == "impl" { type_name(&head) } else { word_at(&m, next) };
                        let shown = one_line(&format!("{word} {}", head.trim()));
                        out.items.push((name, format!("{shown} {{\n{}\n}}", ghosts.join("\n"))));
                    }
                }
                i = to;
            }
            "struct" | "enum" | "union" | "const" | "static" | "type" if m.get(next).is_some_and(|x| is_word(*x)) && !matches!(word_at(&m, next).as_str(), "fn" | "unsafe" | "async" | "extern") => {
                let name = word_at(&m, if word_at(&m, next) == "mut" { skip_space(&m, next + 3) } else { next });
                let valued = matches!(word.as_str(), "const" | "static" | "type");
                let mut j = next;
                let end = loop {
                    match m.get(j) {
                        None => break m.len(),
                        Some(';') => break j + 1,
                        Some('{') if !valued => break closed(&m, j),
                        Some('(' | '[' | '{') => j = closed(&m, j),
                        _ => j += 1,
                    }
                };
                let whole = said(i, end);
                let text = match word.as_str() {
                    // Its fields' types are the compiler's to check: only what
                    // a clause may assume of it counts.
                    "struct" | "union" => {
                        let open = (next..end).find(|j| m[*j] == '{');
                        let g = open.map(|o| ghost_members(&c, &m, o)).unwrap_or_default();
                        if g.is_empty() { String::new() } else { format!("{word} {name} {{\n{}\n}}", g.join("\n")) }
                    }
                    _ => whole,
                };
                if !text.is_empty() {
                    out.items.push((name, text));
                }
                i = end;
                (start, public) = (None, false);
                attrs.clear();
            }
            "fn" if m.get(next).is_some_and(|x| is_word(*x)) => {
                let name = word_at(&m, next);
                let from = start.unwrap_or(i);
                let f = function(&c, &m, next + name.chars().count());
                let test = attrs.iter().any(|a| a == "test") || scopes.last().is_some_and(|s| s.1);
                if !test {
                    let line = c[..next].iter().filter(|x| **x == '\n').count() + 1;
                    let col = c[..next].iter().rev().take_while(|x| **x != '\n').count() + 1;
                    let around = scopes.iter().filter_map(|(n, _)| n.clone());
                    let marks = ["total", "never_panics", "unconfined", "partial"].iter().filter(|k| attrs.iter().any(|a| a == *k)).map(|k| k.to_string()).collect();
                    out.promises.push(Promise {
                        id: around.chain([name.clone()]).collect::<Vec<_>>().join("::"),
                        name,
                        line,
                        col,
                        public,
                        sig: one_line(&format!("{}{}", if public { "pub " } else { "" }, said(i, f.sig_end))),
                        docs: docs_before(&c, from),
                        marks,
                        clauses: f.clauses.into_iter().map(|(kind, name, a, b)| Clause { kind, name, text: said(a, b).trim_end().to_string(), line: c[..a].iter().filter(|x| **x == '\n').count() + 1 }).collect(),
                        params: f.params.iter().map(|(a, b)| said(*a, *b)).filter_map(|p| param(&p)).collect(),
                        result: one_line(&f.result.map(|(a, b)| said(a, b)).unwrap_or_default()),
                        span: (bytes[from], bytes[f.end]),
                        sig_end: bytes[f.sig_end],
                        body: f.body.map_or((0, 0), |(a, b)| (bytes[a], bytes[b])),
                        ..Promise::default()
                    });
                }
                i = f.end;
                (start, public) = (None, false);
                attrs.clear();
            }
            _ => i = after,
        }
    }
    out
}

fn one_line(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A function from after its name: places in the text.
struct Function {
    sig_end: usize,
    /// (kind, name, from, to) of each clause's inside.
    clauses: Vec<(String, String, usize, usize)>,
    params: Vec<(usize, usize)>,
    result: Option<(usize, usize)>,
    body: Option<(usize, usize)>,
    end: usize,
}

fn function(c: &[char], m: &[char], from: usize) -> Function {
    let mut f = Function { sig_end: 0, clauses: vec![], params: vec![], result: None, body: None, end: m.len() };
    let mut i = from;
    let mut arrow = None;
    let mut ended = None;
    while i < m.len() {
        match m[i] {
            '(' if f.params.is_empty() && arrow.is_none() => {
                let end = closed(m, i);
                f.params = split(m, i + 1, end - 1);
                // None are still read: `()` gives no second try.
                if f.params.is_empty() {
                    arrow = Some(usize::MAX);
                }
                i = end;
            }
            '-' if m.get(i + 1) == Some(&'>') => {
                arrow = Some(i + 2);
                i += 2;
            }
            '(' | '[' => i = closed(m, i),
            ';' => {
                f.end = i + 1;
                ended.get_or_insert(i);
                break;
            }
            '{' => {
                let end = closed(m, i);
                (f.body, f.end) = (Some((i, end)), end);
                ended.get_or_insert(i);
                break;
            }
            ch if is_word(ch) => {
                let word = word_at(m, i);
                let after = i + word.chars().count();
                if word == "where" {
                    f.result = f.result.or(arrow.filter(|a| *a != usize::MAX).map(|a| (a, i)));
                }
                if CLAUSES.contains(&word.as_str()) {
                    // `ensures* {`, `requires io {`, `ensures sum {`, `ghost limit: {`.
                    let open = (after..m.len()).find(|j| m[*j] == '{').unwrap_or(m.len());
                    let between: String = m[after..open.min(m.len())].iter().collect();
                    let star = if between.starts_with('*') { "*" } else { "" };
                    let words: Vec<&str> = between.trim_start_matches('*').trim_end().trim_end_matches(':').split_whitespace().collect();
                    if words.len() <= 2 && open < m.len() {
                        ended.get_or_insert(i);
                        let io = words.first() == Some(&"io");
                        let kind = format!("{word}{star}{}", if io { " io" } else { "" });
                        let name = words.iter().skip(usize::from(io)).copied().collect::<Vec<_>>().join(" ");
                        // The clause is AnTT: nothing in it was a Rust comment or string.
                        let end = closed(c, open);
                        f.clauses.push((kind, name, open + 1, end.saturating_sub(1)));
                        i = end;
                        continue;
                    }
                }
                i = after;
            }
            _ => i += 1,
        }
    }
    f.sig_end = ended.unwrap_or(m.len());
    f.result = f.result.or(arrow.filter(|a| *a != usize::MAX).map(|a| (a, f.sig_end)));
    f
}

/// The parts between commas, not those in brackets or generics.
pub(crate) fn split(m: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let (mut out, mut at, mut depth) = (vec![], from, 0i32);
    for i in from..to {
        match m[i] {
            '(' | '[' | '{' | '<' => depth += 1,
            '>' if i > 0 && m[i - 1] == '-' => {}
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => {
                out.push((at, i));
                at = i + 1;
            }
            _ => {}
        }
    }
    out.push((at, to));
    out.retain(|(a, b)| m[*a..*b].iter().any(|x| !x.is_whitespace()));
    out
}

/// `(name, type)` of a parameter; `self` has its own form as its type.
fn param(text: &str) -> Option<(String, String)> {
    let t = one_line(text);
    match t.split_once(':') {
        Some((n, ty)) => Some((n.trim().trim_start_matches("mut ").to_string(), ty.trim().to_string())),
        None if t.ends_with("self") => Some(("self".into(), t.replace("self", "Self"))),
        None => None,
    }
}

/// `Stack` of `<T> Stack<T>`, `<Card as Score>` of `Score for Card`.
fn implemented(head: &str) -> String {
    match head.split_once(" for ") {
        Some((of, _)) => format!("<{} as {}>", type_name(head), last_name(skip_generics(of))),
        None => type_name(head),
    }
}

fn type_name(head: &str) -> String {
    last_name(head.split_once(" for ").map_or_else(|| skip_generics(head), |(_, t)| t))
}

fn skip_generics(head: &str) -> &str {
    let t = head.trim_start();
    if !t.starts_with('<') {
        return t;
    }
    let mut depth = 0;
    for (i, ch) in t.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return &t[i + 1..];
        }
    }
    t
}

fn last_name(t: &str) -> String {
    let t = t.trim().trim_start_matches(['&', '*']).trim_start_matches("mut ");
    let t = t.split(['<', ' ', '\n']).next().unwrap_or(t);
    t.rsplit("::").next().unwrap_or(t).to_string()
}

/// The `ghost …` members between the braces that open at `open`.
fn ghost_members(c: &[char], m: &[char], open: usize) -> Vec<String> {
    let end = closed(m, open);
    let (mut out, mut i) = (vec![], open + 1);
    while i < end {
        if is_word(m[i]) {
            let word = word_at(m, i);
            if word == "ghost" {
                let stop = (i..end).find(|j| m[*j] == '{').map_or(end, |b| closed(c, b));
                out.push(c[i..stop.min(c.len())].iter().collect());
                i = stop;
                continue;
            }
            i += word.chars().count();
        } else if m[i] == '{' {
            i = closed(m, i);
        } else {
            i += 1;
        }
    }
    out
}

/// The `///` lines right over the item at `at`.
fn docs_before(c: &[char], at: usize) -> String {
    let before: String = c[..at].iter().collect();
    let mut lines: Vec<&str> = before.lines().rev().skip_while(|l| l.trim().is_empty()).take_while(|l| l.trim().starts_with("///")).map(|l| l.trim().trim_start_matches('/').trim()).collect();
    lines.reverse();
    lines.join("\n")
}

/// An AnTT name's characters: `get_elem?`, `find-given`, `n'`.
fn is_name(c: char) -> bool {
    is_word(c) || matches!(c, '-' | '?' | '\'')
}

/// The names in AnTT text, and their parts where a name joins some with `-`
/// or `.` (`types.window-LIMIT`).
pub(crate) fn names(t: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for w in t.split(|c: char| !is_name(c)).filter(|w| !w.is_empty()) {
        out.insert(w.to_string());
        out.extend(w.split('-').filter(|p| !p.is_empty()).map(String::from));
    }
    // An operator is a name too: `a <+> b`.
    out.extend(t.split_whitespace().filter(|w| !w.contains(|c: char| is_name(c) || "()[]{},".contains(c))).map(String::from));
    out
}

/// Each name an import brings, with that import alone.
fn imports(text: &str) -> Vec<(String, String)> {
    let t = one_line(text.trim().trim_end_matches(';'));
    let Some((from, items)) = t.split_once(" use ") else {
        // `use a.b as c`: the module's own name.
        let name = t.rsplit([' ', '.']).next().unwrap_or("").to_string();
        return if t.contains("use ") { vec![(name, t.clone())] } else { vec![] };
    };
    items
        .split(',')
        .map(str::trim)
        .filter(|i| !i.is_empty() && *i != "*")
        .map(|i| (i.rsplit(' ').next().unwrap_or(i).trim_matches('◌').to_string(), format!("{from} use {i}")))
        .collect()
}

/// The definitions of an AnTT file, by name: a signature and its equations count as one.
pub fn definitions(text: &str) -> Vec<(String, String)> {
    let mut blocks: Vec<String> = vec![];
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("--") {
            continue;
        }
        match blocks.last_mut() {
            Some(b) if line.starts_with([' ', '\t', '}', ')', ']']) => {
                b.push('\n');
                b.push_str(line.trim_end());
            }
            _ => blocks.push(line.trim_end().to_string()),
        }
    }
    const WORDS: &[&str] = &["pub", "abbrev", "unfoldable", "private", "instance", "axiom", "data", "record", "def", "theorem", "lemma", "mutual", "infix", "infixl", "infixr", "ruleset"];
    let mut out: Vec<(String, String)> = vec![];
    // Those defined here: an equation is of one of them, never of an import.
    let mut own: BTreeSet<String> = BTreeSet::new();
    for b in blocks {
        let words: Vec<&str> = b.split_whitespace().collect();
        let first = words.iter().copied().find(|w| *w != "pub").unwrap_or("");
        match first {
            "mod" => {}
            "from" | "use" => out.extend(imports(b.trim_start_matches("pub "))),
            _ => {
                let mut rest = words.iter().copied().filter(|w| !WORDS.contains(w) && !w.chars().all(|c| c.is_ascii_digit()));
                let first = rest.next().unwrap_or("").trim_matches(['◌', '«', '»']).trim_end_matches(':').to_string();
                // `a <+> b = …`: the operator is what it defines.
                let operator = || words.iter().take_while(|w| !matches!(**w, "=" | ":")).find(|w| !w.contains(is_name) && own.contains(**w));
                let name = if own.contains(&first) { first } else { operator().map_or(first, |op| op.to_string()) };
                own.insert(name.clone());
                match out.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, t)) => {
                        t.push('\n');
                        t.push_str(&b);
                    }
                    None if !name.is_empty() => out.push((name, b)),
                    None => {}
                }
            }
        }
    }
    out
}

/// The project's definitions a promise rests on, through each other. Found
/// by name: one too many costs a look, one too few would hide a change.
fn basis(p: &Promise, ghosts: &[(String, String)], known: &BTreeMap<String, Vec<String>>) -> Vec<(String, String)> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let mut todo: Vec<String> = p.clauses.iter().map(|c| c.text.clone()).collect();
    if !p.clauses.is_empty() {
        todo.push(p.sig.clone());
        // `self` is of the type around it.
        todo.extend(p.id.rsplit("::").nth(1).map(String::from));
    }
    while let Some(t) = todo.pop() {
        for n in names(&t) {
            if out.contains_key(&n) {
                continue;
            }
            let here = ghosts.iter().filter(|(g, _)| *g == n).map(|(_, t)| t.clone());
            let defs: Vec<String> = here.chain(known.get(&n).into_iter().flatten().cloned()).collect();
            if !defs.is_empty() {
                let text = defs.iter().map(|d| dedent(d)).collect::<Vec<_>>().join("\n");
                todo.push(text.clone());
                out.insert(n, text);
            }
        }
    }
    out.into_iter().collect()
}

/// The text without what `--` hides.
fn uncommented(t: &str) -> String {
    t.lines().map(|l| l.find("--").map_or(l, |i| &l[..i])).collect::<Vec<_>>().join("\n")
}

/// The patterns in a clause: before each `↦`, and in `let P =`.
fn patterns(t: &str) -> Vec<String> {
    let arms = t.split('↦').collect::<Vec<_>>();
    let mut out: Vec<String> = arms[..arms.len() - 1].iter().map(|a| a.rsplit(['[', '|']).next().unwrap_or("").trim().to_string()).collect();
    out.extend(t.split("let ").skip(1).filter_map(|r| Some(r.split_once('=')?.0.trim().to_string())));
    out
}

fn traps(p: &Promise) -> Vec<Trap> {
    let mut out: Vec<Trap> = vec![];
    let mut say = |bad: bool, why: String| {
        if !out.iter().any(|t| t.why == why) {
            out.push(Trap { bad, why });
        }
    };
    let whole: Vec<(&Clause, String)> = p.clauses.iter().map(|c| (c, uncommented(&c.text))).collect();
    for (c, t) in &whole {
        if t.trim_end() != c.text.trim_end() {
            say(false, "Everything after -- on a line is a comment, not part of the promise.".into());
        }
        for pattern in patterns(t) {
            for w in pattern.split([' ', '(', ')', ',']).filter(|w| !w.is_empty()) {
                let constant = w.len() > 1 && w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') && w.contains(|c: char| c.is_ascii_uppercase());
                let literal = w.starts_with(|c: char| c.is_ascii_digit()) && w.contains(|c: char| c.is_alphabetic()) || w.starts_with('-') && w.len() > 1 || w.starts_with('\'');
                if constant || literal || w.contains("::") {
                    say(true, format!("In the pattern \"{pattern}\", {w} matches any value: it is a new name, not that value."));
                }
            }
        }
        for w in t.split(|c: char| c.is_whitespace() || "()[]{},".contains(c)) {
            let glued = |ops: &str| w.char_indices().any(|(i, ch)| ops.contains(ch) && w[..i].ends_with(is_word) && w[i + ch.len_utf8()..].starts_with(is_word));
            if glued("+*/<>≡≢≤≥×⊎∷") {
                say(true, format!("{w} has no spaces, so it is one name and not a calculation."));
            }
        }
        for (name, _) in &p.params {
            let bound = t.match_indices('λ').any(|(i, _)| t[i..].split('.').next().is_some_and(|b| b[2..].split_whitespace().any(|w| w == name)));
            let typed = t.contains(&format!("({name} : "));
            if bound || typed {
                say(true, format!("{name} is given a new meaning inside a clause: there it is not the argument."));
            }
        }
        if t.contains(" - ") && !t.contains("-ℤ") {
            say(false, "Minus stops at 0 here: 3 - 5 is 0.".into());
        }
        let divides = |by: &str| t.split(by).skip(1).any(|r| !r.trim_start().starts_with(|c: char| ('1'..='9').contains(&c)));
        if divides(" / ") || divides(" % ") {
            say(false, "Dividing by 0 gives 0 here, not an error.".into());
        }
        let bare = t.trim();
        match (c.kind.as_str(), bare) {
            ("requires", "⊥") => say(true, "It requires the impossible: nobody may call it, so anything can be promised.".into()),
            ("ensures", "⊤") => say(true, "This clause is always true: it promises nothing.".into()),
            _ => {}
        }
    }
    let ensured: Vec<&String> = whole.iter().filter(|(c, _)| c.kind.starts_with("ensures")).map(|(_, t)| t).collect();
    // What a hand-written `spec` or an `ensures io` says isn't read here.
    if !ensured.is_empty() && !p.clauses.iter().any(|c| c.kind.starts_with("spec") || c.kind.ends_with("io") || c.kind.ends_with('*')) {
        let said = ensured.iter().map(|t| t.as_str()).collect::<Vec<_>>().join("\n");
        let seen = names(&said);
        let returns = !p.result.is_empty() && p.result != "()";
        if returns && !seen.contains("result") {
            say(true, "It says nothing about the result.".into());
        }
        for (name, ty) in p.params.iter().filter(|(n, _)| !n.starts_with('_')) {
            if ty.starts_with("&mut") || ty.starts_with("&") && ty.contains("mut ") {
                if !said.contains(&format!("{name}.new")) {
                    say(true, format!("It may change {name}, and the promise doesn't say how."));
                }
            } else if !seen.contains(name) {
                say(false, format!("It doesn't mention {name}."));
            }
        }
        for (of, good, other) in [("Option<", "Some", "None"), ("Result<", "Ok", "Err")] {
            let plain = said.replace('\n', " ");
            let only_if = ensured.iter().filter(|t| t.contains("result")).all(|t| t.contains(&format!("result ≡ {good}")) && t.contains('→'));
            if p.result.starts_with(of) && returns && only_if && !plain.contains(other) {
                say(true, format!("It only speaks when the result is {good}: always giving {other} would keep it."));
            }
        }
    }
    out
}

/// A clause read out in words, symbol by symbol: a help to read it, no
/// judgement. The clause itself is what counts.
pub fn plain(clause: &str) -> String {
    let t = uncommented(clause).replace(['(', ')'], " ").replace('.', " . ").replace("\n", " ");
    let words: Vec<&str> = t.split_whitespace().collect();
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < words.len() {
        // `x . old` is x before the call.
        if words.get(i + 1) == Some(&".") && i + 2 < words.len() {
            let mut path = vec![words[i]];
            let mut j = i;
            while words.get(j + 1) == Some(&".") && j + 2 < words.len() {
                path.push(words[j + 2]);
                j += 2;
            }
            let when = path.iter().find_map(|p| match *p {
                "old" => Some(" before"),
                "new" => Some(" after"),
                _ => None,
            });
            let kept: Vec<&str> = path.into_iter().filter(|p| !matches!(*p, "old" | "new" | "now" | "types" | "specs")).collect();
            out.push(format!("{}{}", kept.join("."), when.unwrap_or("")));
            i = j + 1;
            continue;
        }
        out.push(
            match words[i] {
                "≡" => "is",
                "≢" => "is not",
                "≤" | "≤ℤ" => "is at most",
                "≥" => "is at least",
                "<" | "<ℤ" => "is less than",
                ">" => "is more than",
                "×" => "and",
                "⊎" => "or",
                "→" => "⇒",
                "↔" => "exactly when",
                "¬" => "not",
                "⊥" => "never",
                "⊤" => "always",
                "++" => "followed by",
                "∷" => "then",
                "[]" => "the empty list",
                "result" => "the result",
                "length" => "the length of",
                "ℕ" => "any number",
                "ℤ" => "any whole number",
                "pos" | "." => "",
                w => w,
            }
            .to_string(),
        );
        i += 1;
    }
    out.retain(|w| !w.is_empty());
    out.join(" ")
}

/// Approved promises, kept in the project so that git shows who changed what.
pub const LOCK_FILE: &str = "promises.lock";
const LOCK_HEAD: &str = "# Promises a person approved in rtide: a function's name, then its contract and what that is built on.\n";

pub type Locks = BTreeMap<String, String>;

pub fn read_locks(text: &str) -> Locks {
    let mut out = Locks::new();
    let mut name = None::<String>;
    for line in text.lines() {
        if let Some(n) = line.strip_prefix("== ") {
            name = Some(n.trim().to_string());
            out.insert(n.trim().to_string(), String::new());
        } else if let (Some(n), Some(l)) = (&name, line.strip_prefix("  ")) {
            let t = out.entry(n.clone()).or_default();
            if !t.is_empty() {
                t.push('\n');
            }
            t.push_str(l);
        }
    }
    out
}

pub fn write_locks(locks: &Locks) -> String {
    let one = |(n, t): (&String, &String)| format!("\n== {n}\n{}\n", t.lines().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n"));
    format!("{LOCK_HEAD}{}", locks.iter().map(one).collect::<String>())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lock {
    /// Nobody approved it yet.
    New,
    Approved,
    /// It isn't what was approved.
    Changed,
}

pub fn lock(p: &Promise, locks: &Locks) -> Lock {
    match locks.get(&p.id) {
        None => Lock::New,
        Some(t) if *t == p.approved_text() => Lock::Approved,
        Some(_) => Lock::Changed,
    }
}

/// Approved promises whose function is gone.
pub fn gone(all: &[Promise], locks: &Locks) -> Vec<String> {
    locks.keys().filter(|k| !all.iter().any(|p| p.id == **k)).cloned().collect()
}

/// The lines that went (`-`) and came (`+`) between two texts, in place.
pub fn diff(old: &str, new: &str) -> Vec<(char, String)> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    // What starts and ends both is the same: only the middle is compared.
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let same = |l: &[&str]| l.iter().map(|l| (' ', l.to_string())).collect::<Vec<_>>();
    let (start, end) = (same(&a[..head]), same(&a[a.len() - tail..]));
    let (a, b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    // The longest common lines, from the ends.
    let mut best = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            best[i][j] = if a[i] == b[j] { best[i + 1][j + 1] + 1 } else { best[i + 1][j].max(best[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push((' ', a[i].to_string()));
            (i, j) = (i + 1, j + 1);
        } else if j == b.len() || i < a.len() && best[i + 1][j] >= best[i][j + 1] {
            out.push(('-', a[i].to_string()));
            i += 1;
        } else {
            out.push(('+', b[j].to_string()));
            j += 1;
        }
    }
    [start, out, end].concat()
}

/// A diff's changed lines with two around them; `…` for what is left out.
pub fn near(diff: &[(char, String)]) -> Vec<(char, String)> {
    let shows = |i: usize| diff[i.saturating_sub(2)..(i + 3).min(diff.len())].iter().any(|(c, _)| *c != ' ');
    let mut out: Vec<(char, String)> = vec![];
    for (i, l) in diff.iter().enumerate() {
        if shows(i) {
            out.push(l.clone());
        } else if out.last().is_none_or(|(c, _)| *c != '…') {
            out.push(('…', String::new()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB: &str = r#"//! A crate.
#![total]
ghost { from native.List use get_elem? as item_at, length };

pub const LIMIT: u8 = 9;

#[derive(Drop)]
pub struct Even { n: u8, ghost even: { n % 2 ≡ 0 }, }

impl Model for Even {
    ghost Value = { ℕ };
}

impl<T> Even {
    /// Adds "two" { not a brace }.
    // aside
    #[partial]
    pub fn next(&mut self, by: u8) -> Option<u8>
        requires { by < types.LIMIT }
        ensures sum { result ≡ Some self.new → self.new ≡ self.old + by }
    {
        let c = '}'; let s = "}"; None
    }
}

impl Score for Card { fn score(&self) -> u8 { 1 } }

/// The larger.
#[never_panics]
fn max(x: u8, y: u8) -> u8 where u8: Copy
    ensures { result ≡ specs.larger x y }
    ensures { x ≤ result } // why
{ if x < y { y } else { x } }

pub(crate) fn plain(f: fn(u8) -> u8) {}

#[cfg(test)]
mod tests { fn helper() {} #[test] fn t() {} }
"#;
    const SPEC: &str = "from native.Bool use ltb\nfrom std.Bool use cond, not\n\n-- the larger\nabbrev pub larger : ℕ → ℕ → ℕ\nlarger x y =\n  cond (ltb x y) y x\n\nabbrev pub unused : ℕ\nunused = 1\n";

    fn all(lib: &str, spec: &str) -> Vec<Promise> {
        let files = [("a/src/lib.rt".to_string(), lib.to_string()), ("a/specs/Lib.antt".into(), spec.into())];
        let crates = crates(&[("a".into(), "rattle_library(\n    name = \"a\",\n    axioms = [\"Prim.Axiom.lem\"],\n)\n".into())]);
        promises(&files, &crates)
    }

    #[test]
    fn each_equation_belongs_to_what_it_defines() {
        let antt = "from P use [], ◌∷◌, ◌+◌\n\nabbrev pub living : List Bool → ℕ\nliving [] = 0\nliving (b ∷ rest) = 1 + living rest\n\npub ◌<+>◌ : ℕ → ℕ → ℕ\n(suc a) <+> b = a\na <+> b = b\n\nliving' : ℕ\nliving' = 0 <+> 1\n";
        let all = definitions(antt);
        let of = |n: &str| all.iter().find(|(name, _)| name == n).map(|(_, t)| t.lines().count());
        assert_eq!([of("living"), of("<+>"), of("living'"), of("[]"), of("∷")], [Some(3), Some(3), Some(2), Some(1), Some(1)], "{all:?}");
        let approved = |antt: &str| {
            let files = [("specs/Lib.antt", antt), ("src/lib.rt", "fn f(x: &[bool]) -> u8 ensures { result ≡ specs.living x.now } { 0 }")];
            promises(&files.map(|(p, t)| (p.to_string(), t.to_string())), &[Crate { name: "a".into(), ..Crate::default() }])[0].approved_text()
        };
        assert_ne!(approved(antt), approved(&antt.replace("living [] = 0", "living [] = 1")), "an approval covers it");
    }

    #[test]
    fn a_files_functions_and_their_contracts() {
        let p = all(LIB, SPEC);
        let ids: Vec<&str> = p.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["a::Even::next", "a::<Card as Score>::score", "a::max", "a::plain"], "no tests");
        let next = &p[0];
        assert_eq!((next.line, next.public, next.docs.as_str()), (18, true, ""), "a comment between keeps the docs apart");
        assert_eq!(next.marks, ["partial"], "it opts out of the crate's");
        assert_eq!(next.clauses.iter().map(|c| (head(c), c.text.trim().to_string(), c.line)).collect::<Vec<_>>(), [
            ("requires".to_string(), "by < types.LIMIT".to_string(), 19),
            ("ensures sum".into(), "result ≡ Some self.new → self.new ≡ self.old + by".into(), 20),
        ]);
        assert_eq!(next.params, [("self".to_string(), "&mut Self".to_string()), ("by".into(), "u8".into())]);
        assert_eq!(next.result, "Option<u8>");
        assert_eq!(&LIB[next.body.0..next.body.1], "{\n        let c = '}'; let s = \"}\"; None\n    }");
        let max = &p[2];
        assert_eq!((max.docs.as_str(), max.sig.as_str(), max.result.as_str()), ("The larger.", "fn max(x: u8, y: u8) -> u8 where u8: Copy", "u8"));
        assert_eq!(max.marks, ["never_panics", "total"]);
        assert!(LIB[max.span.0..max.span.1].starts_with("#[never_panics]") && LIB[max.span.0..max.span.1].ends_with("{ x } }"));
        assert_eq!((p[3].public, p[3].params.len(), p[3].clauses.len()), (false, 1, 0));
    }

    #[test]
    fn a_promise_rests_on_what_it_names() {
        let p = all(LIB, SPEC);
        let names = |p: &Promise| p.basis.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
        assert_eq!(names(&p[2]), ["cond", "larger", "ltb"]);
        assert_eq!(names(&p[0]), ["Even", "LIMIT"], "its type's invariant and model too");
        assert!(p[0].basis[0].1.contains("n % 2 ≡ 0") && p[0].basis[0].1.contains("ghost Value"));
        assert!(names(&p[3]).is_empty());
    }

    #[test]
    fn approval_holds_until_the_meaning_changes() {
        let p = all(LIB, SPEC);
        let locks: Locks = p.iter().map(|p| (p.id.clone(), p.approved_text())).collect();
        let locks = read_locks(&write_locks(&locks));
        let after = |lib: &str, spec: &str| all(lib, spec).iter().map(|p| (p.name.clone(), lock(p, &locks))).filter(|(_, l)| *l != Lock::Approved).map(|(n, _)| n).collect::<Vec<_>>();
        assert!(after(LIB, SPEC).is_empty(), "through the file and back");
        assert!(after(&LIB.replace("{ x } }", "{ 0 } }").replace("The larger.", "Max."), SPEC).is_empty(), "code and docs are free");
        assert!(after(&LIB.replace("    ensures { x ≤ result }", "  ensures  {   x ≤ result   }"), &SPEC.replace("unused = 1", "unused = 2")).is_empty(), "so are spaces and what it doesn't use");
        assert_eq!(after(&LIB.replace("x ≤ result", "x < result"), SPEC), ["max"]);
        assert_eq!(after(LIB, &SPEC.replace("(ltb x y)", "(ltb y x)")), ["max"], "a definition behind it");
        assert_eq!(after(LIB, &SPEC.replace("use cond,", "use pick as cond,")), ["max"], "an import behind it");
        assert_eq!(after(&LIB.replace("LIMIT: u8 = 9", "LIMIT: u8 = 8"), SPEC), ["next"], "a constant it cites");
        assert_eq!(after(&LIB.replace("n % 2 ≡ 0", "n % 2 ≡ 1"), SPEC), ["next"], "an invariant");
        assert_eq!(after(&LIB.replace("#![total]", ""), SPEC), ["score", "max", "plain"], "the crate's default");
        assert_eq!(gone(&all(&LIB.replace("fn max", "fn most"), SPEC), &locks), ["a::max"]);
        assert!(all(LIB, SPEC)[0].is("partial") && !all(LIB, SPEC)[0].is("total"));
    }

    fn trapped(sig: &str, clause: &str) -> Vec<(bool, String)> {
        all(&format!("fn f{sig}\n    ensures {{ {clause} }}\n{{}}"), "")[0].traps.iter().map(|t| (t.bad, t.why.clone())).collect()
    }

    #[test]
    fn clauses_that_say_less_than_they_seem_to() {
        let has = |sig: &str, clause: &str, bad: bool, what: &str| {
            let t = trapped(sig, clause);
            assert!(t.iter().any(|(b, w)| *b == bad && w.contains(what)), "{clause}: {t:?}");
        };
        has("(x: u8) -> Option<u8>", "elim result [ Some LIMIT ↦ ⊤ | None ↦ x ≡ 0 ]", true, "LIMIT matches any value");
        has("(x: u8) -> Option<u8>", "elim result [ Some 1u8 ↦ ⊤ | None ↦ x ≡ 0 ]", true, "1u8 matches any");
        has("(x: Hue) -> Hue", "let Hue::Warm = result in x ≡ x", true, "Hue::Warm matches any");
        has("(x: u8) -> u8", "result ≡ x+1", true, "x+1 has no spaces");
        has("(x: u8) -> u8", "result ≡ (λ x. x) 1", true, "new meaning");
        has("(x: u8) -> u8", "(x : ℕ) → result ≡ x", true, "new meaning");
        has("(x: u8) -> u8", "⊤", true, "always true");
        has("(x: u8) -> u8", "x ≡ x", true, "nothing about the result");
        has("(x: &mut u8)", "x.old ≤ 3", true, "may change x");
        has("(x: u8) -> Option<u8>", "(v : ℕ) → result ≡ Some v → v ≡ x", true, "always giving None");
        has("(x: u8, y: u8) -> u8", "x ≤ result", false, "doesn't mention y");
        has("(x: u8) -> u8", "result ≡ x - 1", false, "stops at 0");
        has("(x: u8, y: u8) -> u8", "result ≡ x / y", false, "Dividing by 0");
        has("(x: u8) -> u8", "result ≡ x -- + 1\n", false, "comment");
        for (sig, clean) in [("(x: u8) -> u8", "result ≡ x + 1 × result ≢ x / 2"), ("(x: &mut u8)", "x.new ≡ x.old"), ("(x: u8) -> Option<u8>", "result ≡ Some x"), ("(xs: &[u8]) -> bool", "result ≡ true ↔ find-given xs.now ≡ Some 1")] {
            assert!(trapped(sig, clean).is_empty(), "{clean}: {:?}", trapped(sig, clean));
        }
    }

    #[test]
    fn a_clause_reads_out_in_words() {
        assert_eq!(plain("g.old.over ≡ true → g.new.score ≡ g.old.score"), "g.over before is true ⇒ g.score after is g.score before");
        assert_eq!(plain("x ≤ result × (result ≡ x ⊎ result ≡ y) -- note"), "x is at most the result and the result is x or the result is y");
        assert_eq!(plain("length xs.now < types.LIMIT"), "the length of xs is less than LIMIT");
    }

    #[test]
    fn crates_say_what_they_leave_unproved() {
        let b = "# rattle_binary(\nrattle_library(\n    name = \"io\",\n    unproved = [\"error\", \"raw\"],  # later\n    axioms = [\"Prim.Axiom.lem\"],\n)\nrattle_binary(\n    name = \"x\",\n    proved = False,\n)\n";
        assert_eq!(crates(&[("p".into(), b.into()), ("q".into(), "filegroup(name = \"no\")".into())]), [Crate {
            package: "p".into(),
            name: "io".into(),
            library: true,
            unproved: false,
            left_out: vec!["error".into(), "raw".into()],
            axioms: vec!["Prim.Axiom.lem".into()],
        }]);
        let c = crates(&[("".into(), "rattle_binary(\n    name = \"x\",\n    proved = False,\n)\n".into())]);
        assert!(c[0].unproved);
        let p = promises(&[("src/main.rt".into(), "fn main() {}".into()), ("proofs/x.rt".into(), "fn no() {}".into())], &c);
        assert_eq!(p.iter().map(|p| (p.id.as_str(), p.is("unproved"))).collect::<Vec<_>>(), [("x::main", true)]);
    }

    #[test]
    fn a_diff_keeps_the_lines_that_stay() {
        assert_eq!(diff("a\nb\nc", "a\nx\nc").iter().map(|(c, l)| format!("{c}{l}")).collect::<Vec<_>>(), [" a", "-b", "+x", " c"]);
        assert!(diff("", "").is_empty());
        let far = near(&diff("1\n2\n3\n4\n5\n6", "1\n2\n3\n4\n5\n7"));
        assert_eq!(far.iter().map(|(c, l)| format!("{c}{l}")).collect::<Vec<_>>(), ["…", " 4", " 5", "-6", "+7"]);
    }

    #[test]
    fn only_a_body_may_change_under_an_approved_contract() {
        let old = all(LIB, SPEC);
        let same = |lib: &str, spec: &str| same_promises(&old, &all(lib, spec));
        assert!(same(&LIB.replace("{ if x < y { y } else { x } }", "{ y }"), SPEC).is_ok());
        assert!(same(&LIB.replace("x ≤ result", "⊤"), SPEC).unwrap_err().contains("a::max"));
        assert!(same(LIB, &SPEC.replace("cond (ltb x y) y x", "y")).is_err());
        assert!(same(&format!("{LIB}\nfn more() {{}}"), SPEC).unwrap_err().contains("added"));
        let next = with_clauses(LIB, &old[2], "    ensures { result ≡ y }");
        assert!(next.contains("where u8: Copy\n    ensures { result ≡ y }\n{ if x < y"));
        assert_eq!(all(&next, SPEC)[2].clauses.len(), 1);
    }

    /// Rattle's own code, when it is on this machine: every contract is read.
    #[test]
    fn rattles_own_library_reads() {
        let home = crate::sys::rattle_home(&crate::sys::home(), None);
        let dir = format!("{home}/rattle/library/alloc");
        let files: Vec<(String, String)> = crate::sys::list_tree(&dir)
            .into_iter()
            .filter(|(p, d)| !d && (p.ends_with(".rt") || p.ends_with(".antt")))
            .filter_map(|(p, _)| Some((p.clone(), crate::sys::read_text(&format!("{dir}/{p}")).ok()?)))
            .collect();
        if files.is_empty() {
            return;
        }
        let c = Crate { name: "alloc".into(), ..Crate::default() };
        let got = promises(&files, &[c]);
        assert!(got.len() > 100, "{}", got.len());
        for p in &got {
            let text = &files.iter().find(|(f, _)| *f == p.path).unwrap().1;
            assert!(text[p.span.0..p.span.1].contains(&format!("fn {}", p.name)), "{}", p.id);
            assert!(p.body == (0, 0) || text[p.body.0..p.body.1].starts_with('{') && text[p.body.0..p.body.1].ends_with('}'), "{}", p.id);
        }
    }
}
