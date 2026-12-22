//! The project's own `struct` and `enum` types, read from their text: simple
//! values of them, and one part of them changed, for the attacks.
use crate::promise::{self, Crate};
use std::collections::BTreeMap;

/// What a `struct` or a variant holds: (name, type) of each part, and a
/// tuple's are named `0`, `1`…
#[derive(Clone, Debug, PartialEq)]
struct Shape {
    /// The variant's name; empty: a `struct`'s.
    name: String,
    named: bool,
    parts: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
struct Type {
    name: String,
    file: String,
    /// Its module, as `crate::a::b::`.
    module: String,
    shapes: Vec<Shape>,
    of_enum: bool,
}

/// Values of an `enum` at most: each takes a check.
const VARIANTS: usize = 4;

/// Parts of a value looked at, at most, and items of an array.
const LEAVES: usize = 64;

/// Picks examples: always the same ones, so an answer doesn't change by itself.
pub struct Dice<'a> {
    state: u64,
    /// The code's own numbers and constants, near which its cases change.
    known: &'a BTreeMap<String, u128>,
}

impl<'a> Dice<'a> {
    pub fn new(known: &'a BTreeMap<String, u128>) -> Self {
        Dice { state: 1, known }
    }

    /// One of `0..n`.
    fn roll(&mut self, n: usize) -> usize {
        self.state = self.state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.state >> 33) as usize % n.max(1)
    }

    /// A number up to `max`: mostly a small one, or one near the code's own.
    fn number(&mut self, max: u128) -> u128 {
        let known: Vec<u128> = self.known.values().copied().filter(|n| *n <= max).collect();
        match self.roll(20) {
            0 => max,
            1..=9 if !known.is_empty() => {
                let n = known[self.roll(known.len())];
                [n.saturating_sub(1), n, n.saturating_add(1).min(max)][self.roll(3)]
            }
            _ => (self.roll(24) as u128).min(max),
        }
    }
}

/// A crate's types, seen from one of its files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Types {
    all: Vec<Type>,
    home: String,
}

impl Types {
    /// Those of `krate` in `sources` (path, text), to use in the file `home`.
    pub fn read(sources: &[(String, String)], krate: &Crate, home: &str) -> Self {
        let src = if krate.package.is_empty() { "src/".into() } else { format!("{}/src/", krate.package) };
        let files = sources.iter().filter(|(f, _)| f.starts_with(&src) && (f.ends_with(".rt") || f.ends_with(".rs")));
        let of = |(file, text): &(String, String)| {
            let module = std::iter::once("crate").chain(promise::modules(file, krate)).map(|m| format!("{m}::")).collect::<String>();
            declared(text).into_iter().map(move |(name, of_enum, shapes)| Type { name, file: file.clone(), module: module.clone(), shapes, of_enum }).collect::<Vec<_>>()
        };
        Types { all: files.flat_map(of).collect(), home: home.into() }
    }

    /// The type that `ty` names in `file`; none if several could be meant.
    fn find(&self, ty: &str, file: &str) -> Option<&Type> {
        let name = ty.rsplit("::").next()?;
        let mut found = self.all.iter().filter(|t| t.name == name);
        self.all.iter().find(|t| t.name == name && t.file == file).or_else(|| found.next().filter(|_| found.next().is_none()))
    }

    /// Simple values of a type written in the home file; none for one this
    /// doesn't know.
    pub fn values(&self, ty: &str) -> Vec<String> {
        self.values_in(ty, &self.home, &[])
    }

    /// `around`: the types that this one is a part of, which it can't hold.
    fn values_in(&self, ty: &str, file: &str, around: &[&str]) -> Vec<String> {
        let ty = ty.trim();
        let inside = |of: &str| ty.strip_prefix(of)?.strip_suffix('>');
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let first = |t: &str| self.values_in(t, file, around).into_iter().next();
        match ty {
            "bool" => return s(&["true", "false"]),
            "u8" => return s(&["0", "255"]),
            "u16" => return s(&["0", "65535"]),
            "u32" => return s(&["0", "4294967295"]),
            "u64" => return s(&["0", "18446744073709551615"]),
            "u128" => return s(&["0", "1"]),
            // The least of the widths it may have.
            "usize" => return s(&["0", "4294967295"]),
            "i8" | "i16" | "i32" | "i64" | "i128" | "isize" => return s(&["0", "-1"]),
            "f32" | "f64" => return s(&["0.0"]),
            "char" => return s(&["'a'"]),
            "String" => return s(&["String::new()"]),
            "()" => return s(&["()"]),
            _ => {}
        }
        if let Some(t) = inside("Option<") {
            return s(&["None"]).into_iter().chain(first(t).map(|v| format!("Some({v})"))).collect();
        }
        if inside("Vec<").is_some() {
            return s(&["Vec::new()"]);
        }
        if let Some((ok, err)) = inside("Result<").and_then(halves) {
            return [first(ok).map(|v| format!("Ok({v})")), first(err).map(|v| format!("Err({v})"))].into_iter().flatten().collect();
        }
        if let Some((a, b)) = pair(ty) {
            return first(a).zip(first(b)).map(|(a, b)| format!("({a}, {b})")).into_iter().collect();
        }
        if let Some((t, n)) = array(ty) {
            return self.values_in(t, file, around).into_iter().map(|v| format!("[{v}; {n}]")).collect();
        }
        let Some(t) = self.find(ty, file).filter(|t| !around.contains(&t.name.as_str())) else { return vec![] };
        let around = [around, &[t.name.as_str()]].concat();
        let path = self.path(t, ty, file);
        // One value of a shape, each part by `pick` of its own values.
        let make = |shape: &Shape, pick: fn(Vec<String>) -> Option<String>| {
            let parts: Option<Vec<String>> = shape.parts.iter().map(|(_, ty)| pick(self.values_in(ty, &t.file, &around))).collect();
            Some(written(&path, shape, &parts?))
        };
        let least = |v: Vec<String>| v.into_iter().next();
        if t.of_enum {
            return t.shapes.iter().filter_map(|s| make(s, least)).take(VARIANTS).collect();
        }
        let mut two: Vec<String> = t.shapes.iter().flat_map(|s| [make(s, least), make(s, |v| v.into_iter().last())]).flatten().collect();
        two.dedup();
        two
    }

    /// An example of a type, in code; none for one that this can't make, or
    /// that can't be made while compiling. A slice's is an array.
    pub fn sample(&self, ty: &str, dice: &mut Dice) -> Option<String> {
        self.sample_in(ty, &self.home, &[], dice)
    }

    fn sample_in(&self, ty: &str, file: &str, around: &[&str], dice: &mut Dice) -> Option<String> {
        let ty = ty.trim();
        if ty == "bool" {
            return Some((dice.roll(2) == 0).to_string());
        }
        if let Some(max) = most(ty) {
            let n = dice.number(max);
            return Some(if ty.starts_with('i') && dice.roll(2) == 0 { format!("-{n}") } else { n.to_string() });
        }
        if let Some(t) = ty.strip_prefix("Option<").and_then(|t| t.strip_suffix('>')) {
            let some = self.sample_in(t, file, around, dice)?;
            return Some(if dice.roll(3) == 0 { "None".into() } else { format!("Some({some})") });
        }
        if let Some((a, b)) = pair(ty) {
            return Some(format!("({}, {})", self.sample_in(a, file, around, dice)?, self.sample_in(b, file, around, dice)?));
        }
        let slice = ty.strip_prefix('[').and_then(|t| t.strip_suffix(']')).filter(|t| !t.contains(';')).map(|t| (t, dice.roll(6)));
        let items = array(ty).and_then(|(t, n)| Some((t, crate::example::sum(n, dice.known)? as usize)));
        if let Some((t, n)) = slice.or(items) {
            // Often all alike, as a full or an empty one is a case of its own.
            let one = self.sample_in(t, file, around, dice).filter(|_| n <= LEAVES)?;
            let alike = dice.roll(3) == 0;
            let all: Option<Vec<String>> = (0..n).map(|_| if alike { Some(one.clone()) } else { self.sample_in(t, file, around, dice) }).collect();
            return Some(format!("[{}]", all?.join(", ")));
        }
        let t = self.find(ty, file).filter(|t| !around.contains(&t.name.as_str()) && !t.shapes.is_empty())?;
        let around = [around, &[t.name.as_str()]].concat();
        let shape = &t.shapes[dice.roll(t.shapes.len())];
        let parts: Option<Vec<String>> = shape.parts.iter().map(|(_, ty)| self.sample_in(ty, &t.file, &around, dice)).collect();
        Some(written(&self.path(t, ty, file), shape, &parts?))
    }

    /// The plain numbers and truths that a value at `place` is made of: (code
    /// that reads one, its type). What it can't read is left out.
    pub fn leaves(&self, ty: &str, place: &str, known: &BTreeMap<String, u128>) -> Vec<(String, String)> {
        let mut out = self.leaves_in(ty, &self.home, place, &[], known);
        out.truncate(LEAVES);
        out
    }

    fn leaves_in(&self, ty: &str, file: &str, place: &str, around: &[&str], known: &BTreeMap<String, u128>) -> Vec<(String, String)> {
        let ty = ty.trim();
        if ty == "bool" || most(ty).is_some() {
            return vec![(place.into(), ty.into())];
        }
        let inner = |t: &str, file: &str, place: &str, around: &[&str]| self.leaves_in(t, file, place, around, known);
        // A part that only one variant has reads as 0 in the others.
        let held = |pattern: String, leaves: Vec<(String, String)>| {
            leaves.into_iter().map(move |(code, ty)| (format!("match {place} {{ {pattern} => {code}, _ => {} }}", if ty == "bool" { "false" } else { "0" }), ty)).collect::<Vec<_>>()
        };
        let part = format!("p{}", around.len() + place.matches("match").count());
        if let Some(t) = ty.strip_prefix("Option<").and_then(|t| t.strip_suffix('>')) {
            let is = (format!("match {place} {{ Some(_) => true, None => false }}"), "bool".to_string());
            return [is].into_iter().chain(held(format!("Some({part})"), inner(t, file, &part, around))).collect();
        }
        if let Some((a, b)) = pair(ty) {
            return [inner(a, file, &format!("{place}.0"), around), inner(b, file, &format!("{place}.1"), around)].concat();
        }
        if let Some((t, n)) = array(ty) {
            let n = crate::example::sum(n, known).filter(|n| *n <= LEAVES as u128).unwrap_or(0);
            return (0..n).flat_map(|i| inner(t, file, &format!("{place}[{i}]"), around)).collect();
        }
        let Some(t) = self.find(ty, file).filter(|t| !around.contains(&t.name.as_str())) else { return vec![] };
        let around = [around, &[t.name.as_str()]].concat();
        if !t.of_enum {
            return t.shapes.iter().flat_map(|s| &s.parts).flat_map(|(n, ty)| inner(ty, &t.file, &format!("{place}.{n}"), &around)).collect();
        }
        if t.shapes.len() < 2 {
            return vec![];
        }
        let path = self.path(t, ty, file);
        let any = |s: &Shape| written(&path, s, &vec!["_".to_string(); s.parts.len()]);
        let which = t.shapes.iter().enumerate().map(|(i, s)| format!("{} => {i}", any(s))).collect::<Vec<_>>().join(", ");
        let parts = t.shapes.iter().flat_map(|s| {
            s.parts.iter().enumerate().flat_map(|(i, (_, ty))| {
                let names: Vec<String> = (0..s.parts.len()).map(|j| if i == j { part.clone() } else { "_".into() }).collect();
                held(written(&path, s, &names), inner(ty, &t.file, &part, &around))
            }).collect::<Vec<_>>()
        });
        [(format!("match {place} {{ {which} }}"), "u8".to_string())].into_iter().chain(parts).collect()
    }

    /// How the home file names `t`, that `file` calls `ty`.
    fn path(&self, t: &Type, ty: &str, file: &str) -> String {
        match () {
            _ if file == self.home => ty.into(),
            _ if t.file == self.home => t.name.clone(),
            _ => format!("{}{}", t.module, t.name),
        }
    }

    /// The parts of a `struct` with names, each with its type; none for another type.
    pub fn fields(&self, ty: &str) -> Vec<(String, String)> {
        let of = self.find(ty, &self.home).filter(|t| !t.of_enum);
        of.into_iter().flat_map(|t| &t.shapes).filter(|s| s.named).flat_map(|s| s.parts.clone()).collect()
    }

    /// The parts of `place`, of type `ty`, each with code that gives it
    /// another value than it has: (part, code). None if `ty` isn't a `struct`.
    pub fn changes(&self, ty: &str, place: &str) -> Vec<(String, String)> {
        let Some(t) = self.find(ty, &self.home).filter(|t| !t.of_enum) else { return vec![] };
        t.shapes.iter().flat_map(|s| &s.parts).filter_map(|(n, ty)| self.change(ty, &t.file, format!("{place}.{n}"), &[&t.name])).collect()
    }

    /// `place`, or the first part of it that can change, with that code.
    fn change(&self, ty: &str, file: &str, place: String, around: &[&str]) -> Option<(String, String)> {
        let ty = ty.trim();
        match ty {
            "bool" => return Some((place.clone(), format!("!{place}"))),
            "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" => return Some((place.clone(), format!("{place}.wrapping_add(1)"))),
            _ => {}
        }
        let other = |a: &str, b: &str| (place.clone(), format!("match {place} {{ {a} => {b}, _ => {a} }}"));
        if ty.starts_with("Option<") {
            return self.values_in(ty, file, around).get(1).map(|some| other("None", some));
        }
        if let Some((a, b)) = pair(ty) {
            return self.change(a, file, format!("{place}.0"), around).or_else(|| self.change(b, file, format!("{place}.1"), around));
        }
        if let Some((t, _)) = array(ty) {
            return self.change(t, file, format!("{place}[0]"), around);
        }
        let t = self.find(ty, file).filter(|t| !around.contains(&t.name.as_str()))?;
        if t.of_enum {
            let plain = t.shapes.iter().find(|s| s.parts.is_empty())?;
            let plain = written(&self.path(t, ty, file), plain, &[]);
            return self.values_in(ty, file, around).iter().find(|v| **v != plain).map(|v| other(&plain, v));
        }
        let around = [around, &[t.name.as_str()]].concat();
        t.shapes.iter().flat_map(|s| &s.parts).find_map(|(n, ty)| self.change(ty, &t.file, format!("{place}.{n}"), &around))
    }
}

/// The most that a number's type holds.
fn most(ty: &str) -> Option<u128> {
    Some(match ty {
        "u8" => u8::MAX as u128,
        "u16" => u16::MAX as u128,
        "u32" | "usize" => u32::MAX as u128,
        "u64" => u64::MAX as u128,
        "u128" => u128::MAX,
        "i8" => i8::MAX as u128,
        "i16" => i16::MAX as u128,
        "i32" | "isize" => i32::MAX as u128,
        "i64" => i64::MAX as u128,
        "i128" => i128::MAX as u128,
        _ => return None,
    })
}

/// `path::Variant { a: 0 }`, `Pair(0, 1)`, `Unit`.
fn written(path: &str, shape: &Shape, parts: &[String]) -> String {
    let name = if shape.name.is_empty() { path.into() } else { format!("{path}::{}", shape.name) };
    match shape.named {
        true => format!("{name} {{ {} }}", shape.parts.iter().zip(parts).map(|((n, _), v)| format!("{n}: {v}")).collect::<Vec<_>>().join(", ")),
        false if parts.is_empty() => name,
        false => format!("{name}({})", parts.join(", ")),
    }
}

/// The two types of a pair.
fn pair(ty: &str) -> Option<(&str, &str)> {
    ty.strip_prefix('(')?.strip_suffix(')').and_then(halves)
}

/// The type and the length of an array.
fn array(ty: &str) -> Option<(&str, &str)> {
    let (t, n) = ty.strip_prefix('[')?.strip_suffix(']')?.rsplit_once(';')?;
    Some((t.trim(), n.trim()))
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

/// The types a file declares outside any braces: (name, whether an `enum`,
/// shapes). One with generics or lifetimes is left out: its values depend on
/// where it is used.
fn declared(text: &str) -> Vec<(String, bool, Vec<Shape>)> {
    use promise::{blanked, closed, is_word, skip_space, split, word_at};
    let m = blanked(&text.chars().collect::<Vec<_>>());
    let mut out = vec![];
    let mut i = 0;
    while i < m.len() {
        if matches!(m[i], '{' | '(' | '[') {
            i = closed(&m, i);
            continue;
        }
        if !is_word(m[i]) {
            i += 1;
            continue;
        }
        let word = word_at(&m, i);
        i += word.chars().count();
        if word != "struct" && word != "enum" {
            continue;
        }
        let at = skip_space(&m, i);
        let name = word_at(&m, at);
        i = skip_space(&m, at + name.chars().count());
        let of_enum = word == "enum";
        let shapes = match m.get(i) {
            Some('{') if of_enum => split(&m, i + 1, closed(&m, i) - 1).into_iter().filter_map(|(a, b)| shape(&m, a, b)).collect(),
            Some('{' | '(' | ';') => shape(&m, at, closed_or(&m, i)).map(|s| Shape { name: String::new(), ..s }).into_iter().collect(),
            _ => continue,
        };
        out.push((name, of_enum, shapes));
    }
    out
}

fn closed_or(m: &[char], at: usize) -> usize {
    if m[at] == ';' { at } else { promise::closed(m, at) }
}

/// A variant, or a `struct` from its name on.
fn shape(m: &[char], from: usize, to: usize) -> Option<Shape> {
    use promise::{closed, is_word, skip_space, split, word_at};
    let from = bare(m, from, to);
    let name = Some(word_at(m, from)).filter(|n| !n.is_empty())?;
    let open = skip_space(m, from + name.chars().count());
    let bracket = m.get(open).filter(|_| open < to);
    let said = |a: usize, b: usize| m[a..b].iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let inside = || split(m, open + 1, closed(m, open) - 1).into_iter().map(|(a, b)| (bare(m, a, b), b));
    let parts = match bracket {
        Some('{') => inside()
            // `ghost limit: { … }` is what is known of it, and no part.
            .filter(|(a, _)| word_at(m, *a) != "ghost")
            .map(|(a, b)| {
                let colon = (a..b).find(|i| !is_word(m[*i]) && !m[*i].is_whitespace())?;
                (m[colon] == ':').then(|| (said(a, colon), said(colon + 1, b)))
            })
            .collect::<Option<_>>()?,
        Some('(') => inside().enumerate().map(|(i, (a, b))| (i.to_string(), said(a, b))).collect(),
        _ => vec![],
    };
    Some(Shape { name, named: bracket == Some(&'{'), parts })
}

/// The place after a part's attributes and `pub`.
fn bare(m: &[char], from: usize, to: usize) -> usize {
    use promise::{closed, skip_space, word_at};
    let mut at = skip_space(m, from);
    while at < to {
        at = match m[at] {
            '#' => closed(m, at + 1),
            'p' if word_at(m, at) == "pub" => {
                let next = skip_space(m, at + 3);
                if m.get(next) == Some(&'(') && word_at(m, next + 1).starts_with(['c', 's', 'i']) { closed(m, next) } else { next }
            }
            _ => break,
        };
        at = skip_space(m, at);
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types(files: &[(&str, &str)], home: &str) -> Types {
        let files: Vec<(String, String)> = files.iter().map(|(f, t)| (f.to_string(), t.to_string())).collect();
        Types::read(&files, &Crate { name: "a".into(), ..Crate::default() }, home)
    }

    const GAME: &str = "
/// struct No { x: u8 }
#[derive(Clone, Copy)]
pub enum Input { Idle, #[doc(hidden)] Go(u8, bool), To { x: i8 }, Raw(Odd) }
pub struct Bolt { pub on: bool, pub(crate) x: u8 }
struct Pair(pub u8, (bool, u8));
struct Unit;
struct Held<T> { t: T }
struct Game {
    alive: [bool; ROWS * 2], // a, b
    shot: Bolt,
    name: String,
    last: Option<Input>,
    ghost small: { shot.x ≤ 4, x },
}
fn f() { struct Inner { x: u8 } }
struct Odd { x: Held<u8> }
struct Loop { x: u8, l: Loop }
";

    #[test]
    fn own_types_get_simple_values() {
        let t = types(&[("src/main.rt", GAME)], "src/main.rt");
        assert_eq!(t.values("Bolt"), ["Bolt { on: true, x: 0 }", "Bolt { on: false, x: 255 }"]);
        assert_eq!(t.values("Pair"), ["Pair(0, (true, 0))", "Pair(255, (true, 0))"]);
        assert_eq!(t.values("Unit"), ["Unit"]);
        assert_eq!(t.values("Input"), ["Input::Idle", "Input::Go(0, true)", "Input::To { x: 0 }"], "Raw holds a type that can't be made");
        assert_eq!(t.values("Option<Bolt>"), ["None", "Some(Bolt { on: true, x: 0 })"]);
        assert_eq!(t.values("Game")[0], "Game { alive: [true; ROWS * 2], shot: Bolt { on: true, x: 0 }, name: String::new(), last: None }");
        for no in ["Odd", "Held<u8>", "Held", "Loop", "No", "Inner", "&Bolt", "Nowhere"] {
            assert_eq!(t.values(no), Vec::<String>::new(), "{no}");
        }
    }

    #[test]
    fn each_part_gets_another_value() {
        let t = types(&[("src/main.rt", GAME)], "src/main.rt");
        let of = |ty: &str| t.changes(ty, "g").into_iter().map(|(p, v)| format!("{p} = {v}")).collect::<Vec<_>>();
        assert_eq!(
            of("Game"),
            ["g.alive[0] = !g.alive[0]", "g.shot.on = !g.shot.on", "g.last = match g.last { None => Some(Input::Idle), _ => None }"],
            "a String has no sure other value"
        );
        assert_eq!(of("Pair"), ["g.0 = g.0.wrapping_add(1)", "g.1.0 = !g.1.0"]);
        assert_eq!(of("Input"), Vec::<String>::new());
        let t = types(&[("src/lib.rt", "enum Way { Up, Down }\nstruct S { w: Way }")], "src/lib.rt");
        assert_eq!(t.changes("S", "s"), [("s.w".to_string(), "match s.w { Way::Up => Way::Down, _ => Way::Up }".to_string())]);
    }

    #[test]
    fn a_type_of_another_file_is_named_from_the_crate() {
        let files = [("src/main.rt", "struct Here;"), ("src/m/mod.rt", "pub struct Out { pub i: In }\npub struct In(pub u8);\npub struct Two;"), ("src/n.rt", "struct Two;"), ("b/src/lib.rt", "struct Far;")];
        let t = types(&files, "src/main.rt");
        assert_eq!(t.values("m::Out")[0], "m::Out { i: crate::m::In(0) }");
        assert_eq!(t.values("Two"), Vec::<String>::new(), "which one isn't known");
        assert_eq!(t.values("Far"), Vec::<String>::new(), "another crate's");
        assert_eq!(types(&files, "src/n.rt").values("Two"), ["Two"], "its own file's comes first");
    }
}
