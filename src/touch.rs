//! What a function's attacks rest on, read from two versions of a project:
//! `rtide attack --since` leaves out a function only if none of it differs.
//! Found by name: one too many costs a check, one too few would hide a change.
//! No compiler and no I/O.
use crate::book::Book;
use crate::past;
use crate::promise::{self, Promise};
use std::collections::{BTreeMap, BTreeSet};

/// A piece of the project: what it is, its file and its text. The file counts:
/// the same line in another one would hide that this one is gone.
type Piece = (String, String, String);

/// Two versions of a function that rest on the same pieces differ in nothing.
type Rests = BTreeSet<Piece>;

const PROMISE: &str = "its promise";
const CODE: &str = "its code";

/// What a project says, by the names that lead to it.
#[derive(Default)]
struct Web {
    /// The pieces under each name; `*`, `*FILE` and `*FOLDER/`: they go for
    /// every function, or every one there.
    known: BTreeMap<String, Vec<Piece>>,
    /// The same of `proofs/`: a function rests only on what is about itself there.
    proofs: BTreeMap<String, Vec<Piece>>,
    /// Each file's imports: they can change which method a call means, so
    /// they count, but not all that they name.
    imports: BTreeMap<String, Vec<Piece>>,
    /// Whether a contract may depend on a body: thread locals are in it unseen.
    open: bool,
}

/// Why a function of `new` has to be attacked again; `None`: nothing that its
/// attacks rest on differs from `old`.
pub fn since<'a>(old: &'a Book, new: &'a Book) -> impl Fn(&Promise) -> Option<String> + 'a {
    let (was, is) = (Web::of(old), Web::of(new));
    move |p| {
        let Some(before) = old.all.iter().find(|o| o.id == p.id) else { return Some("it is new".into()) };
        let (a, b) = (was.rests(old, before), is.rests(new, p));
        if unseen(&b) {
            return Some("it may use a file or setting that isn't compared".into());
        }
        let names: BTreeSet<&str> = a.symmetric_difference(&b).map(|(n, ..)| n.as_str()).collect();
        let first = [PROMISE, CODE].into_iter().find(|n| names.contains(n)).or(names.first().copied())?;
        Some(format!("{first} changed"))
    }
}

/// What a function's attacks rest on, as one number, and whether that is all
/// of it: the same number then means the same answer.
pub fn prints(book: &Book) -> impl Fn(&Promise) -> (u64, bool) {
    let web = Web::of(book);
    move |p| {
        let rests = web.rests(book, p);
        (past::number(&rests), !unseen(&rests))
    }
}

/// Whether it may use a file or setting that isn't read here.
fn unseen(rests: &Rests) -> bool {
    rests.iter().any(|(_, _, t)| ["include!", "include_str!", "include_bytes!", "env!"].iter().any(|m| t.contains(m)))
}

impl Web {
    fn of(book: &Book) -> Self {
        let mut web = Web { open: book.sources.iter().any(|(_, t)| t.contains("thread_local")), ..Web::default() };
        for p in &book.all {
            let node = (p.name.clone(), p.path.clone(), web.face(book, p));
            // A trait's method can run with no word of it: `a + b`, a drop.
            let of = p.id.rsplit("::").nth(1).filter(|t| t.starts_with('<')).unwrap_or("");
            for name in types(of).chain([p.name.clone()]) {
                web.known.entry(name).or_default().push(node.clone());
            }
        }
        for (path, text) in &book.sources {
            match path.rsplit('/').next().unwrap_or("") {
                "BUILD.bazel" | "BUILD" => {
                    let said = text.lines().filter(|l| !l.trim_start().starts_with('#')).collect::<Vec<_>>().join("\n");
                    let package = path.rsplit_once('/').map_or("", |(d, _)| d);
                    let names = words(package).into_iter().chain(said.split('"').skip(1).step_by(2).map(String::from)).chain([format!("*{package}/")]);
                    for name in names.collect::<BTreeSet<_>>() {
                        web.known.entry(name).or_default().push((path.clone(), path.clone(), said.clone()));
                    }
                }
                f if f.ends_with(".antt") => web.antt(path, text),
                f if f.ends_with(".rt") || f.ends_with(".rs") => web.code(path, &rest(text, book.all.iter().filter(|p| p.path == *path))),
                _ => {}
            }
        }
        web
    }

    fn antt(&mut self, path: &str, text: &str) {
        // A crate's own proofs go for that crate.
        let (to, all) = match format!("/{path}").split_once("/proofs/") {
            Some((package, _)) => (&mut self.proofs, format!("*{}/", package.trim_start_matches('/'))),
            None => (&mut self.known, "*".to_string()),
        };
        for (name, def) in promise::definitions(text) {
            // Used by a tactic or a search, with no word of it.
            let unseen = def.split_whitespace().take(3).any(|w| matches!(w, "instance" | "ruleset")) || name == "default_tactic";
            to.entry(if unseen { all.clone() } else { name.clone() }).or_default().push((name, path.into(), def));
        }
        let head: Vec<&str> = text.lines().filter(|l| l.starts_with("mod ") || l.starts_with("pub mod ") || l.contains("use *")).collect();
        to.entry(all).or_default().push((path.into(), path.into(), head.join("\n")));
    }

    /// What a Rust or Rattle file says beside its functions.
    fn code(&mut self, path: &str, text: &str) {
        let c: Vec<char> = text.chars().collect();
        let m = promise::blanked(&c);
        let mut at = promise::skip_space(&m, 0);
        while at < m.len() {
            let i = Item::at(&m, at);
            let said = |a: usize, b: usize| c[a..b.min(c.len())].iter().collect::<String>().trim().to_string();
            let (from, whole) = (at, said(at, i.end));
            at = promise::skip_space(&m, i.end);
            if let Some((a, b)) = i.inside {
                self.code(path, &said(a, b));
                self.known.entry(i.names[0].clone()).or_default().push((i.names[0].clone(), path.into(), said(from, a)));
                continue;
            }
            if whole == ";" {
                continue;
            }
            if i.import {
                self.imports.entry(path.into()).or_default().push((format!("an import of {path}"), path.into(), whole.clone()));
            }
            for n in &i.names {
                let (key, shown) = match n.as_str() {
                    // One that others bring in further goes for them too.
                    "*" if i.import && !whole.starts_with("pub") => (format!("*{path}"), path),
                    "*" => ("*".into(), path),
                    n => (n.to_string(), n),
                };
                self.known.entry(key).or_default().push((shown.into(), path.into(), whole.clone()));
            }
        }
    }

    /// What a function's callers rest on: a call is known by its contract, not
    /// its body, but for what Rattle reads off the body.
    fn face(&self, book: &Book, p: &Promise) -> String {
        let text = book.text(&p.path);
        let head = if p.body.1 == 0 { text.get(p.span.0..p.span.1) } else { text.get(p.span.0..p.body.0) };
        let clauses = p.clauses.iter().map(|c| format!("{} {{ {} }}", promise::head(c), c.text));
        // A constant runs a `const fn`; these two give back a type that the body picks.
        let sig = words(text.get(p.span.0..p.sig_end).unwrap_or(""));
        let seen = self.open || ["const", "async", "impl"].iter().any(|w| sig.contains(*w));
        let body = seen.then(|| promise::uncommented_code(book.body(p)));
        [p.marks.join(" "), promise::uncommented_code(head.unwrap_or(""))].into_iter().chain(clauses).chain(body).collect::<Vec<_>>().join("\n")
    }

    fn rests(&self, book: &Book, p: &Promise) -> Rests {
        let own = [(PROMISE, self.face(book, p)), (CODE, promise::uncommented_code(book.body(p)))].map(|(n, t)| (n.to_string(), p.path.clone(), t));
        let mut out: Rests = own.into_iter().chain(self.imports.get(&p.path).into_iter().flatten().cloned()).collect();
        // Its own text, and its crate, modules and type, which it needn't name.
        let mut names: Vec<(bool, String)> = out.iter().filter(|(n, ..)| n == PROMISE || n == CODE).flat_map(|(_, _, t)| words(t)).chain(words(&p.id)).map(|n| (false, n)).collect();
        let package = promise::crate_of(&p.path, &book.crates).map_or("", |c| &c.package);
        names.extend(["*".to_string(), format!("*{}", p.path), format!("*{package}/")].map(|n| (false, n)));
        names.push((true, format!("*{package}/")));
        names.extend(self.proofs.keys().filter(|n| n.split('-').any(|w| w == p.name)).map(|n| (true, n.clone())));
        let mut seen = BTreeSet::new();
        while let Some((proof, name)) = names.pop() {
            if !seen.insert((proof, name.clone())) {
                continue;
            }
            let mut found = |all: &BTreeMap<String, Vec<Piece>>, proof: bool, names: &mut Vec<(bool, String)>| {
                for node in all.get(&name).into_iter().flatten() {
                    if out.insert(node.clone()) {
                        names.extend(words(&node.2).into_iter().map(|n| (proof, n)));
                    }
                }
            };
            found(&self.known, false, &mut names);
            if proof {
                found(&self.proofs, true, &mut names);
            }
        }
        out
    }
}

/// A file without these functions of it, and without comments.
fn rest<'a>(text: &str, functions: impl Iterator<Item = &'a Promise>) -> String {
    let mut spans: Vec<(usize, usize)> = functions.map(|p| p.span).collect();
    spans.sort_unstable();
    let ends = spans.iter().map(|s| s.0).chain([text.len()]);
    let starts = [0].into_iter().chain(spans.iter().map(|s| s.1));
    starts.zip(ends).filter_map(|(a, b)| text.get(a..b)).map(promise::uncommented_code).collect::<Vec<_>>().join("\n")
}

/// The names in Rust or AnTT text, whole and in parts.
fn words(t: &str) -> BTreeSet<String> {
    let mut out = promise::names(t);
    out.extend(t.split(|c: char| !promise::is_word(c)).filter(|w| !w.is_empty()).map(String::from));
    out
}

/// The types and traits in it.
fn types(t: &str) -> impl Iterator<Item = String> {
    words(t).into_iter().filter(|w| w.starts_with(char::is_uppercase))
}

/// One item of a file.
struct Item {
    end: usize,
    /// What it is known by; `*`: it may go for anything.
    names: Vec<String>,
    import: bool,
    /// What is between the braces of a module.
    inside: Option<(usize, usize)>,
}

impl Item {
    /// The item that starts at `at` in blanked text.
    fn at(m: &[char], at: usize) -> Self {
        let any = |end| Item { end, names: vec!["*".into()], import: false, inside: None };
        let mut i = at;
        while m.get(i) == Some(&'#') {
            if m.get(i + 1) == Some(&'!') {
                return any(promise::closed(m, i + 2));
            }
            i = promise::skip_space(m, promise::closed(m, i + 1));
        }
        let test = m[at..i].iter().collect::<String>().contains("test");
        // Its kind is its first word that is one; before that stand `pub(crate)`, `unsafe`.
        let mut kind = String::new();
        let mut j = i;
        while j < m.len() && !matches!(m[j], ';' | '{' | '=') {
            let w = promise::word_at(m, j);
            let known = matches!(w.as_str(), "struct" | "enum" | "union" | "const" | "static" | "type" | "mod" | "trait" | "impl" | "macro_rules" | "use" | "fn" | "ghost");
            j = if w.is_empty() { j + 1 } else { j + w.chars().count() };
            if known {
                kind = w;
                // `const fn`, `const unsafe fn`.
                if kind != "const" || !matches!(promise::word_at(m, promise::skip_space(m, j)).as_str(), "fn" | "unsafe" | "async" | "extern") {
                    break;
                }
            } else if !matches!(w.as_str(), "" | "pub" | "crate" | "super" | "self" | "in" | "unsafe" | "async" | "extern" | "auto" | "default") {
                break;
            }
        }
        let valued = matches!(kind.as_str(), "const" | "static" | "type" | "use");
        let (mut e, mut open) = (i, None);
        let end = loop {
            match m.get(e) {
                None => break m.len(),
                Some(';') => break e + 1,
                Some('{') if !valued => {
                    open = Some(e);
                    break promise::closed(m, e);
                }
                Some('(' | '[' | '{') => e = promise::closed(m, e),
                _ => e += 1,
            }
        };
        let text = |a: usize, b: usize| m[a.min(b)..b.min(m.len())].iter().collect::<String>();
        let last = |piece: &str| piece.split(|c: char| c.is_whitespace() || c == ':').rfind(|w| !w.is_empty()).map(String::from);
        let names: Vec<String> = match kind.as_str() {
            "" => return any(end),
            "impl" => types(&text(j, open.unwrap_or(end))).collect(),
            "use" | "ghost" => text(j, end).split([',', '{', '}', ';']).filter_map(last).map(|n| n.trim_matches(['◌', '«', '»']).to_string()).collect(),
            _ => text(j, end).split(|c: char| !promise::is_word(c)).find(|w| !matches!(*w, "" | "mut" | "unsafe" | "extern" | "async" | "fn")).filter(|w| *w != "_").map(String::from).into_iter().collect(),
        };
        if names.is_empty() {
            return any(end);
        }
        let inside = open.filter(|_| kind == "mod" && !test).map(|o| (o + 1, end.saturating_sub(1)));
        Item { end, names, import: kind == "use", inside }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::promise::Locks;

    const MAIN: &str = r#"
use std::fmt;
use crate::kit::Tool::*;
mod kit;
const TOP: u8 = most();
const LOW: u8 = 1;
struct Game { on: bool }
struct Other { x: u8 }
macro_rules! twice { ($x:expr) => { $x + $x }; }
const fn most() -> u8 { 9 }
/// Docs.
fn one(x: u8) -> u8
    requires { x < 9 }
    ensures { result ≡ specs.next x }
{
    // A note.
    x + 1
}
fn two(x: u8) -> u8 ensures { result ≤ TOP } { twice!(one(x)) }
fn three(g: &Game) -> u8 ensures { ⊤ } { let t = Saw; two(1); "a  b"; g + g }
impl Add for Game { type Output = u8; fn add(self, g: Game) -> u8 ensures { ⊤ } { LOW } }
#[cfg(test)]
mod tests { use super::*; #[test] fn t() { one(1); } }
"#;
    const KIT: &str = "pub enum Tool { Saw, Axe }\npub fn far(x: u8) -> u8 ensures { ⊤ } { x }\nmod low { pub struct Deep { x: u8 } }\nfn deep(d: low::Deep) -> u8 ensures { ⊤ } { 1 }\n";
    const SPECS: &str = "from std.x use y\n\nabbrev pub next : ℕ → ℕ\nnext x = y (x + 1)\n\nalone : ℕ\nalone = 1\n";
    const PROOFS: &str = "from Rattle.a use auto as default_tactic\n\nhelp : ℕ\nhelp = 1\n\nstray : ℕ\nstray = 1\n\npub one-returns : one-returns-goal\none-returns known = help\n";
    const BUILD: &str = "rattle_binary(\n    name = \"a\",\n)\n";

    fn files() -> Vec<(String, String)> {
        [("BUILD.bazel", BUILD), ("src/main.rt", MAIN), ("src/kit.rt", KIT), ("specs/Lib.antt", SPECS), ("proofs/Lib.antt", PROOFS)].map(|(p, t)| (p.to_string(), t.to_string())).to_vec()
    }

    /// What is touched if each `from` in the project becomes `to`: `one: why`.
    fn touched(from: &str, to: &str) -> Vec<String> {
        let edited: Vec<_> = files().into_iter().map(|(p, t)| (p, t.replacen(from, to, 1))).collect();
        assert_ne!(edited, files(), "{from}");
        let (old, new) = (Book::of(files(), Locks::new()), Book::of(edited, Locks::new()));
        let why = since(&old, &new);
        new.all.iter().filter(|p| !p.clauses.is_empty()).filter_map(|p| Some(format!("{}: {}", p.name, why(p)?))).collect()
    }

    fn names(from: &str, to: &str) -> Vec<String> {
        touched(from, to).into_iter().map(|t| t.split(':').next().unwrap().to_string()).collect()
    }

    #[test]
    fn what_no_attack_rests_on_touches_nothing() {
        for (from, to) in [("// A note.", "// Another."), ("    // A note.\n", ""), ("/// Docs.", "/// More."), ("struct Other { x: u8 }", "struct Other { y: u8 }"), ("one(1); }", "one(2); }"), ("alone = 1", "alone = 2"), ("stray = 1", "stray = 2")] {
            assert_eq!(touched(from, to), Vec::<String>::new(), "{from}");
        }
    }

    #[test]
    fn a_function_is_touched_by_its_own_text_and_what_that_names() {
        assert_eq!(touched("x + 1\n}", "x + 2\n}"), ["one: its code changed"], "a caller knows the contract only");
        assert_eq!(touched("x < 9", "x < 8"), ["one: its promise changed", "two: one changed"], "a caller's own contract stops it there");
        assert_eq!(names("a  b", "a b"), ["three"], "a string's spaces count");
        assert_eq!(touched("next x = y (x + 1)", "next x = y x"), ["one: next changed", "two: next changed"]);
        assert_eq!(names("from std.x use y", "from std.z use y"), ["one", "two"], "through a definition");
        assert_eq!(names("help = 1", "help = 2"), ["one"], "a proof goes for its own function");
        assert_eq!(names("known = help", "known = 1"), ["one"]);
        assert_eq!(names("$x + $x", "$x"), ["two"]);
        assert_eq!(names("on: bool", "on: u8"), ["three", "add"]);
        assert_eq!(names("x: u8 } }\nfn deep", "x: u16 } }\nfn deep"), ["deep"], "in a module in the file");
        assert_eq!(names("Saw, Axe", "Saw, Pin"), ["one", "two", "three", "add"], "`use …::*` may bring anything");
        assert_eq!(names("add(self, g: Game) -> u8 ensures { ⊤ }", "add(self, g: Game) -> u8 ensures { result ≡ 1 }"), ["three", "add"], "`+` runs it unnamed");
    }

    #[test]
    fn a_constant_rests_on_the_code_that_makes_it() {
        assert_eq!(names("{ 9 }", "{ 8 }"), ["two", "three"]);
        assert_eq!(names("LOW: u8 = 1", "LOW: u8 = 2"), ["add"]);
    }

    #[test]
    fn the_same_line_elsewhere_hides_nothing() {
        let more = |t: &str| [files(), vec![("low/BUILD.bazel".into(), BUILD.replace("\"a\"", "\"b\"")), ("low/src/lib.rt".into(), "fn other() -> u8 ensures { ⊤ } { 1 }".into()), ("low/proofs/Lib.antt".into(), t.into())]].concat();
        let tactic = "from Rattle.a use auto as default_tactic\n";
        let old = Book::of(more(tactic), Locks::new());
        let of = |new: &Book| new.all.iter().filter(|p| since(&old, new)(p).is_some()).map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!(of(&Book::of(more(""), Locks::new())), ["other"], "a crate's proofs go for that crate");
        let gone = more(tactic).into_iter().map(|(p, t)| if p == "proofs/Lib.antt" { (p, t.replace("as default_tactic", "as zz")) } else { (p, t) }).collect();
        assert_eq!(of(&Book::of(gone, Locks::new())), ["most", "one", "two", "three", "add", "far", "deep"]);
    }

    #[test]
    fn what_goes_for_all_touches_all() {
        let all = ["one", "two", "three", "add", "far", "deep"];
        assert_eq!(names("use auto as", "use other as"), all);
        assert_eq!(names("name = \"a\",", "name = \"a\",\n    fuel = 0,"), all);
        assert_eq!(names("use std::fmt;", "#![total]\nuse std::fmt;"), all);
        assert_eq!(names("use std::fmt;", "make! { x }\nuse std::fmt;"), all);
        assert_eq!(names("use std::fmt;", "use std::io;"), all[..4], "an import goes for its file");
        assert_eq!(names("const LOW", "thread_local! { static A: u8 = 1; }\nconst LOW"), all);
    }

    #[test]
    fn what_can_t_be_compared_is_touched() {
        assert_eq!(touched("pub fn far", "fn new() -> u8 ensures { ⊤ } { 1 }\npub fn far"), ["new: it is new"]);
        let one = |t: &str| Book::of(files().into_iter().map(|(p, f)| (p, f.replacen("x + 1\n}", t, 1))).collect(), Locks::new());
        let book = one("include!(\"x\") }");
        let of = |n: &str| since(&book, &book)(book.all.iter().find(|p| p.name == n).unwrap());
        assert!(of("one").unwrap().contains("isn't compared"));
        assert_eq!(of("far"), None);
    }
}
