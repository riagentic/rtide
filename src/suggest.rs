//! Simple lines that would make a weak promise stronger. Rattle judges each:
//! the real code keeps it, and at least one wrong version that got through no
//! longer does. No AI and no I/O: `check` runs Rattle.
use crate::attack::{self, Ended, Trial};
use crate::example::{number, owned};
use crate::promise::{Crate, Promise, blanked, is_word};
use crate::types::Types;
use std::collections::BTreeSet;

/// Lines tried at most: one check judges them all.
const LINES: usize = 100;
/// Values that lines may compare, and numbers of the code among them.
const INPUTS: usize = 6;
const NUMBERS: usize = 3;
/// Lines shown at most.
const SHOWN: usize = 6;
/// A line's name while it is tried.
const TRIED: &str = "rtide_";

/// A line to add to a contract.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    /// The value that it says something of.
    about: String,
    kind: Kind,
    /// Lines that say no more than this one.
    weaker: Vec<String>,
}

/// What a line says, the plainest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Same,
    When,
    Either,
    Bound,
}

impl Kind {
    /// The start of its clause's name.
    fn name(self) -> &'static str {
        match self {
            Kind::Same => "same",
            Kind::When => "when",
            Kind::Either => "either",
            Kind::Bound => "bound",
        }
    }
}

impl Line {
    fn new(text: String, about: &str, kind: Kind, weaker: Vec<String>) -> Self {
        Line { text, about: about.into(), kind, weaker }
    }

    /// Whether it leaves nothing more to say of `value`.
    fn settles(&self, value: &str) -> bool {
        self.kind == Kind::Same && value.strip_prefix(&self.about).is_some_and(|r| r.is_empty() || r.starts_with('.'))
    }

    /// `x < 9 → …` as (`x`, whether it is of the values below, how much that
    /// takes in, what it says then).
    fn case(&self) -> Option<(&str, bool, i128, &str)> {
        let (case, said) = self.text.split_once(" → ")?;
        let (a, strict, b) = case.split_once(" <").map(|(a, b)| (a, true, b)).or_else(|| case.split_once(" ≤").map(|(a, b)| (a, false, b)))?;
        let b = b.trim_start_matches('ℤ').trim();
        let number = |t: &str| t.trim_start_matches("pos ").parse::<u32>().ok().map(i128::from);
        match (number(a), number(b)) {
            (None, Some(n)) => Some((a, true, 2 * n - i128::from(strict), said)),
            (Some(n), None) => Some((b, false, -2 * n - i128::from(strict), said)),
            _ => None,
        }
    }

    /// Whether it says all that `other` does.
    fn covers(&self, other: &Line) -> bool {
        let wider = self.case().zip(other.case()).is_some_and(|(a, b)| (a.0, a.1, a.3) == (b.0, b.1, b.3) && a.2 >= b.2);
        wider || self.settles(&other.about) || self.weaker.contains(&other.text)
    }
}

/// A line that Rattle judged, and the wrong versions it stops, in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub line: Line,
    pub stops: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hints {
    /// The best first. The first `cover` together stop all that any line stops.
    pub all: Vec<Hint>,
    pub cover: usize,
    /// How many wrong versions had got through, and those that no line stops.
    pub of: usize,
    pub left: Vec<String>,
}

/// A value that a clause can name, and its type.
#[derive(Clone, Debug, PartialEq)]
struct Value {
    at: String,
    ty: String,
}

/// Whether a type is a number, and a signed one.
fn signed(ty: &str) -> Option<bool> {
    match ty {
        "u8" | "u16" | "u32" | "u64" | "u128" | "usize" => Some(false),
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" => Some(true),
        _ => None,
    }
}

/// `at` and what it is made of: a `struct`'s parts, a list's length.
fn values(at: String, ty: &str, types: &Types) -> Vec<Value> {
    let ty = ty.trim();
    let list = ty.starts_with('[') && !ty.contains(';') || ty.starts_with("Vec<");
    let length = list.then(|| Value { at: format!("length {at}"), ty: "usize".into() });
    let parts = types.fields(ty).into_iter().map(|(n, ty)| Value { at: format!("{at}.{n}"), ty });
    let parts: Vec<Value> = parts.chain(length).collect();
    [vec![Value { at, ty: ty.into() }], parts].concat()
}

/// The simple lines that a contract of `p` could have, true or not.
pub fn lines(p: &Promise, krate: &Crate, sources: &[(String, String)]) -> Vec<Line> {
    let body = sources.iter().find(|(f, _)| *f == p.path).and_then(|(_, t)| t.get(p.body.0..p.body.1)).unwrap_or("");
    let code: String = blanked(&body.chars().collect::<Vec<_>>()).into_iter().collect();
    let types = Types::read(sources, krate, &p.path);
    let given = |ty: &str| attack::itself(ty, p);
    let place = |n: &str, t: &str, new: bool| match () {
        _ if attack::changed_type(t).is_some() => format!("{n}.{}", if new { "new" } else { "old" }),
        _ if t.starts_with('&') => format!("{n}.now"),
        _ => n.to_string(),
    };
    let inputs: Vec<Value> = p.params.iter().flat_map(|(n, t)| values(place(n, t, false), &given(owned(t)), &types)).collect();
    let changed = p.params.iter().filter_map(|(n, t)| Some(values(place(n, t, true), &given(attack::changed_type(t)?), &types)));
    let returned = Some(given(&p.result)).filter(|t| !t.is_empty() && t != "()").map(|t| values("result".into(), &t, &types));
    let mut numbers: Vec<u128> = code.split(|c| !is_word(c)).filter_map(number).collect();
    numbers.sort();
    numbers.dedup();
    numbers.truncate(NUMBERS);

    let (mut same, mut rest) = (vec![], vec![]);
    for v in changed.chain(returned).flatten() {
        // What it was before, else all of its type.
        let old = v.at.replacen(".new", ".old", 1);
        same.extend((old != v.at).then(|| Line::new(format!("{} ≡ {old}", v.at), &v.at, Kind::Same, vec![])));
        let mut near: Vec<&Value> = inputs.iter().filter(|i| i.ty == v.ty).collect();
        near.sort_by_key(|i| i.at != old);
        near.truncate(INPUTS);
        rest.push(match (signed(&v.ty), v.ty.strip_prefix("Option<").and_then(|t| t.strip_suffix('>'))) {
            (Some(of), _) => about_number(&v.at, &near, &numbers, of, &code),
            _ if v.ty == "bool" => [equal(&v.at, &near, &old), about_truth(&v.at, ["true", "false"], &inputs, &numbers)].concat(),
            (_, Some(t)) => [equal(&v.at, &near, &old), about_option(&v.at, t, &inputs, &numbers)].concat(),
            _ => [equal(&v.at, &near, &old), unless(&v.at, &old, &inputs)].concat(),
        });
    }
    // Each value in turn, so that the last one has lines too.
    let most = rest.iter().map(Vec::len).max().unwrap_or(0);
    let turns = (0..most).flat_map(|i| rest.iter().filter_map(move |r| r.get(i).cloned()));
    let mut seen = BTreeSet::new();
    let said: Vec<&str> = p.clauses.iter().map(|c| c.text.trim()).collect();
    same.into_iter().chain(turns).filter(|l| !said.contains(&l.text.as_str()) && seen.insert(l.text.clone())).collect()
}

/// `v ≡ x` for each of `near` but `old`, which has its line.
fn equal(v: &str, near: &[&Value], old: &str) -> Vec<Line> {
    near.iter().filter(|i| i.at != old).map(|i| Line::new(format!("{v} ≡ {}", i.at), v, Kind::Same, vec![])).collect()
}

/// What stays as it was while a `bool` says so.
fn unless(v: &str, old: &str, inputs: &[Value]) -> Vec<Line> {
    let bools = inputs.iter().filter(|i| v != old && i.ty == "bool").take(INPUTS);
    bools.flat_map(|b| ["true", "false"].map(|is| Line::new(format!("{} ≡ {is} → {v} ≡ {old}", b.at), v, Kind::When, vec![]))).collect()
}

fn about_number(v: &str, near: &[&Value], numbers: &[u128], signed: bool, code: &str) -> Vec<Line> {
    let z = if signed { "ℤ" } else { "" };
    let numbers: Vec<String> = numbers.iter().map(|n| if signed { format!("pos {n}") } else { n.to_string() }).collect();
    let near: Vec<&str> = near.iter().map(|i| i.at.as_str()).collect();
    let all: Vec<&str> = near.iter().copied().chain(numbers.iter().map(String::as_str)).collect();
    let line = |text: String, kind, weaker: &[String]| Line::new(text, v, kind, weaker.to_vec());
    let bounds = |x: &str| [format!("{v} ≤{z} {x}"), format!("{x} ≤{z} {v}")];
    let either = |a: &str, b: &str| format!("{v} ≡ {a} ⊎ {v} ≡ {b}");
    let is = all.iter().map(|x| {
        let ors = all.iter().flat_map(|y| [either(x, y), either(y, x)]);
        line(format!("{v} ≡ {x}"), Kind::Same, &bounds(x).into_iter().chain(ors).collect::<Vec<_>>())
    });
    // Only with what the code itself does: `+` if it adds.
    let ops: &Vec<&str> = &["+", "-", "*", "/", "%"].into_iter().filter(|o| code.contains(*o) && (!signed || "+-*".contains(o))).collect();
    let made = near.iter().flat_map(|a| all.iter().filter(move |b| *b != a).flat_map(move |b| ops.iter().map(move |o| format!("{a} {o}{z} {b}"))));
    let made: Vec<Line> = made.flat_map(|x| [line(format!("{v} ≡ {x}"), Kind::Same, &bounds(&x)), line(format!("{v} ≤{z} {x}"), Kind::Bound, &[])]).collect();
    // What a step of the code makes of it: `x + 1`.
    let steps: &Vec<String> = &near.first().into_iter().flat_map(|a| numbers.iter().flat_map(move |n| ops.iter().map(move |o| format!("{a} {o}{z} {n}")))).collect();
    let order = all.iter().flat_map(|x| {
        let [most, least] = bounds(x);
        [line(most.clone(), Kind::Bound, &[]), line(least.clone(), Kind::Bound, &[]), line(format!("{v} <{z} {x}"), Kind::Bound, &[most]), line(format!("{x} <{z} {v}"), Kind::Bound, &[least])]
    });
    let ors = all.iter().enumerate().flat_map(|(i, a)| all[i + 1..].iter().map(move |b| (a, b))).map(|(a, b)| line(either(a, b), Kind::Either, &[]));
    let pairs = near.iter().flat_map(|a| all.iter().filter(move |b| *b != a).map(move |b| (*a, *b)));
    let when = pairs.flat_map(|(a, b)| [(a, b), (b, a)]).flat_map(|(a, b)| {
        [a, b].into_iter().chain(steps.iter().map(String::as_str)).flat_map(move |x| {
            let strict = format!("{a} <{z} {b} → {v} ≡ {x}");
            [Line::new(format!("{a} ≤{z} {b} → {v} ≡ {x}"), v, Kind::When, vec![strict.clone()]), Line::new(strict, v, Kind::When, vec![])]
        })
    });
    // Plain ones first: only so many are tried.
    let when: Vec<Line> = when.collect();
    let (is, order, ors): (Vec<_>, Vec<_>, Vec<_>) = (is.collect(), order.collect(), ors.collect());
    [is, order, ors, when, made].concat()
}

/// How two numbers may compare: each input with each other and with the code's own.
fn relations(inputs: &[Value], numbers: &[u128]) -> Vec<String> {
    let known: Vec<(&Value, bool)> = inputs.iter().filter_map(|i| Some((i, signed(&i.ty)?))).take(INPUTS).collect();
    let mut out = vec![];
    for (i, (a, s)) in known.iter().enumerate() {
        let others = known[i + 1..].iter().filter(|(b, _)| b.ty == a.ty).map(|(b, _)| b.at.clone());
        let z = if *s { "ℤ" } else { "" };
        for b in others.chain(numbers.iter().map(|n| if *s { format!("pos {n}") } else { n.to_string() })) {
            let a = &a.at;
            out.extend([format!("{a} <{z} {b}"), format!("{b} ≤{z} {a}"), format!("{b} <{z} {a}"), format!("{a} ≤{z} {b}"), format!("{a} ≡ {b}"), format!("{a} ≢ {b}")]);
        }
    }
    out
}

/// `relation → said`; where it says so for `≤`, it does for `<` and `≡` too.
fn when(relation: &str, said: &str, about: &str) -> Line {
    let weaker = relation.split_once(" ≤").map(|(a, b)| {
        let b = b.trim_start_matches('ℤ').trim();
        [relation.replacen(" ≤", " <", 1), format!("{a} ≡ {b}"), format!("{b} ≡ {a}")].map(|r| format!("{r} → {said}")).to_vec()
    });
    Line::new(format!("{relation} → {said}"), about, Kind::When, weaker.unwrap_or_default())
}

/// When `v` is one or the other of `sides`.
fn about_truth(v: &str, sides: [&str; 2], inputs: &[Value], numbers: &[u128]) -> Vec<Line> {
    let bools = inputs.iter().filter(|i| i.ty == "bool").take(INPUTS).flat_map(|i| ["true", "false"].map(|b| format!("{} ≡ {b}", i.at)));
    relations(inputs, numbers).into_iter().chain(bools).flat_map(|r| sides.map(|s| {
        when(&r, &format!("{v} ≡ {s}"), v)
    })).collect()
}

fn about_option(v: &str, inner: &str, inputs: &[Value], numbers: &[u128]) -> Vec<Line> {
    let near: Vec<&Value> = inputs.iter().filter(|i| i.ty == inner).take(INPUTS).collect();
    // A name that no argument has.
    let held = "found";
    let bounds = signed(inner).filter(|_| !inputs.iter().any(|i| i.at.split('.').next() == Some(held))).map(|s| {
        let (z, sort) = if s { ("ℤ", "ℤ") } else { ("", "ℕ") };
        let numbers = numbers.iter().map(|n| if s { format!("pos {n}") } else { n.to_string() });
        let say = |t: String, weaker: Vec<String>| Line::new(t, v, Kind::Bound, weaker);
        near.iter().map(|i| i.at.clone()).chain(numbers).flat_map(|x| {
            let of = |t: String| format!("({held} : {sort}) → {v} ≡ Some {held} → {t}");
            let (most, least) = (of(format!("{held} ≤{z} {x}")), of(format!("{x} ≤{z} {held}")));
            [say(of(format!("{held} <{z} {x}")), vec![most.clone()]), say(of(format!("{x} <{z} {held}")), vec![least.clone()]), say(most, vec![]), say(least, vec![])]
        }).collect::<Vec<_>>()
    });
    let cases = relations(inputs, numbers).into_iter().flat_map(|r| near.iter().map(|i| when(&r, &format!("{v} ≡ Some {}", brackets(&i.at)), v)).chain([when(&r, &format!("{v} ≡ None"), v)]).collect::<Vec<_>>());
    bounds.unwrap_or_default().into_iter().chain(cases).collect()
}

fn brackets(at: &str) -> String {
    if at.contains(' ') { format!("({at})") } else { at.into() }
}

/// The file with these lines at the end of `p`'s contract, as (name, text).
fn with_named(text: &str, p: &Promise, lines: &[(String, &str)]) -> String {
    let start = text[..p.sig_end].lines().nth(p.line - 1).unwrap_or("");
    let indent = &start[..start.len() - start.trim_start().len()];
    let new: String = lines.iter().map(|(n, t)| format!("{indent}    ensures {n} {{ {t} }}\n")).collect();
    format!("{}\n{new}{indent}{}", text[..p.body.0].trim_end(), &text[p.body.0..])
}

/// The file with these lines in `p`'s contract, each by a name of its own.
pub fn with_lines(text: &str, p: &Promise, lines: &[&Line]) -> String {
    let mut taken: Vec<String> = p.clauses.iter().map(|c| c.name.clone()).collect();
    let mut named = vec![];
    for l in lines {
        let base = l.kind.name();
        let name = std::iter::once(base.to_string()).chain((2..).map(|n| format!("{base}{n}"))).find(|n| !taken.contains(n)).unwrap_or_default();
        taken.push(name.clone());
        named.push((name, l.text.as_str()));
    }
    with_named(text, p, &named)
}

/// Which of the lines tried on `p` have no proof, by number; none if something
/// else is wrong too, so that this says nothing of them.
fn refused(ok: bool, said: &[String], p: &Promise) -> Option<BTreeSet<usize>> {
    if ok {
        return Some(BTreeSet::new());
    }
    match attack::judge(false, said, p) {
        Ended::Fooled => return Some(BTreeSet::new()),
        Ended::Unclear(_) => return None,
        Ended::Caught(_) => {}
    }
    // The goals under the error that stands at `p`'s line.
    let mut ours = false;
    let mut goals = vec![];
    for l in said {
        if let Some(at) = l.trim_start().strip_prefix("--> ") {
            let mut parts = at.trim().rsplitn(3, ':');
            let line = parts.nth(1).and_then(|n| n.parse().ok());
            let path = parts.next().unwrap_or("");
            ours = line == Some(p.line) && (p.path.ends_with(path) || path.ends_with(&p.path));
        } else if ours && let Some((name, _)) = l.trim_start().strip_prefix("goal ").and_then(|g| g.split_once(',')) {
            goals.push(name.rsplit_once(&format!("-clause-{TRIED}")).and_then(|(_, n)| n.parse().ok()));
        }
    }
    goals.into_iter().collect::<Option<BTreeSet<usize>>>().filter(|g| !g.is_empty())
}

/// Looks for lines that stop what got through in `trial`. `check` is as for
/// `attack::attack`; `shown` gets how far it is: (done, of).
pub async fn suggest(
    p: &Promise,
    krate: &Crate,
    sources: &[(String, String)],
    trial: &Trial,
    mut check: impl AsyncFnMut(Vec<(String, String)>, Option<String>) -> Result<(bool, Vec<String>), String>,
    mut shown: impl FnMut(usize, usize),
) -> Result<Hints, String> {
    let through: Vec<&attack::Attack> = trial.rows.iter().filter(|(_, e)| *e == Some(Ended::Fooled)).map(|(a, _)| a).collect();
    let mut hints = Hints { of: through.len(), left: through.iter().map(|a| a.what.clone()).collect(), ..Hints::default() };
    if trial.proved != Some(true) {
        return Err("Rattle hasn't proved the real code: no line can be tried.".into());
    }
    if !p.path.ends_with(".rt") || p.clauses.iter().any(|c| !matches!(c.kind.as_str(), "requires" | "ensures" | "ghost" | "panics_only_if" | "total_if")) {
        return Err("Its promise is of a kind that rtide can't add a line to.".into());
    }
    let text = sources.iter().find(|(f, _)| *f == p.path).map_or("", |(_, t)| t);
    let bare = attack::bare(p, krate, sources);
    let with = |body: Option<&str>, lines: &[Line]| {
        let text = body.map_or(text.to_string(), |b| attack::with_body(text, p, b));
        let named: Vec<(String, &str)> = lines.iter().enumerate().map(|(i, l)| (format!("{TRIED}{i}"), l.text.as_str())).collect();
        vec![(p.path.clone(), with_named(&text, p, &named))]
    };
    let lines = lines(p, krate, sources);
    if through.is_empty() || lines.is_empty() {
        return Ok(hints);
    }
    let steps = through.len() + 3;
    // First what says all of a value: then no more need be asked of that one.
    let (mut same, rest): (Vec<Line>, Vec<Line>) = lines.into_iter().partition(|l| l.kind == Kind::Same);
    same.truncate(LINES);
    let mut kept = vec![];
    for round in [0, 1] {
        shown(round, steps);
        let mut lines = if round == 0 { std::mem::take(&mut same) } else { rest.iter().filter(|l| !kept.iter().any(|k: &Line| k.settles(&l.about))).take(LINES).cloned().collect() };
        if lines.is_empty() {
            continue;
        }
        // The lines stand right above the body: an error there is of one that Rattle can't read.
        let first = text[..p.body.0].trim_end().lines().count() + 1;
        kept.extend(loop {
            let (ok, said) = check(with(None, &lines), None).await?;
            let bad: BTreeSet<usize> = attack::faults(&said).iter().filter(|f| !f.open && (p.path.ends_with(&f.path) || f.path.ends_with(&p.path))).filter_map(|f| f.line.checked_sub(first)).filter(|i| *i < lines.len()).collect();
            if !bad.is_empty() {
                lines = lines.into_iter().enumerate().filter(|(i, _)| !bad.contains(i)).map(|(_, l)| l).collect();
                continue;
            }
            let no = refused(ok, &said, p).ok_or("With more lines in the promise, the project's own proofs don't fit any more.")?;
            break lines.into_iter().enumerate().filter(|(i, _)| !no.contains(i)).map(|(_, l)| l).collect::<Vec<_>>();
        });
    }
    if kept.is_empty() {
        return Ok(hints);
    }
    let mut stops: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); kept.len()];
    for (n, a) in through.iter().enumerate() {
        shown(n + 2, steps);
        let fake = with(Some(&a.body), &kept);
        let (ok, said) = check(fake.clone(), None).await?;
        let mut no = refused(ok, &said, p);
        // It got through without the real code's proofs, then.
        if no.is_none() && !bare.is_empty() {
            let (ok, said) = check([fake, bare.clone()].concat(), None).await?;
            no = refused(ok, &said, p);
        }
        for i in no.into_iter().flatten().filter(|i| *i < kept.len()) {
            stops[i].insert(n);
        }
    }
    let (picked, cover) = best(&kept, &stops);
    if !picked.is_empty() {
        // As they would stand in the project, once more.
        shown(steps - 1, steps);
        let all: Vec<&Line> = picked.iter().map(|i| &kept[*i]).collect();
        let (ok, said) = check(vec![(p.path.clone(), with_lines(text, p, &all))], None).await?;
        if attack::judge(ok, &said, p) != Ended::Fooled {
            return Err("Rattle didn't prove the lines that it had proved one by one.".into());
        }
    }
    hints.cover = cover;
    hints.left = through.iter().enumerate().filter(|(n, _)| !picked.iter().any(|i| stops[*i].contains(n))).map(|(_, a)| a.what.clone()).collect();
    hints.all = picked.into_iter().map(|i| Hint { line: kept[i].clone(), stops: stops[i].iter().map(|n| through[*n].what.clone()).collect() }).collect();
    Ok(hints)
}

/// The lines to show, and how many of them it takes to stop all that any stops.
fn best(lines: &[Line], stops: &[BTreeSet<usize>]) -> (Vec<usize>, usize) {
    let mut order: Vec<usize> = (0..lines.len()).filter(|i| !stops[*i].is_empty()).collect();
    order.sort_by_key(|i| (std::cmp::Reverse(stops[*i].len()), lines[*i].kind, std::cmp::Reverse(lines[*i].case().map_or(0, |c| c.2)), lines[*i].text.chars().count()));
    // One that a better line makes needless isn't shown.
    let better = |o: usize, i: usize| lines[o].covers(&lines[i]) && stops[i].is_subset(&stops[o]);
    let ranked = order.clone();
    let mut before = BTreeSet::new();
    order.retain(|&i| {
        before.insert(i);
        !ranked.iter().any(|&o| o != i && better(o, i) && (before.contains(&o) || !better(i, o)))
    });
    let mut out: Vec<usize> = vec![];
    let mut done: BTreeSet<usize> = BTreeSet::new();
    // The first of the most: `max_by_key` alone would give the last.
    while let Some(i) = order.iter().copied().rev().max_by_key(|i| stops[*i].difference(&done).count()).filter(|i| !stops[*i].is_subset(&done)) {
        done.extend(&stops[i]);
        out.push(i);
    }
    let cover = out.len();
    for i in order {
        if out.len() >= SHOWN {
            break;
        }
        if !out.contains(&i) && !out.iter().any(|o| lines[*o].covers(&lines[i])) {
            out.push(i);
        }
    }
    (out, cover)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attack::Attack;

    const MAX: &str = "fn max(x: u8, y: u8) -> u8\n    ensures { x ≤ result }\n{\n    if x < y { y } else { x }\n}\n";

    fn read(text: &str) -> (Promise, Crate, Vec<(String, String)>) {
        let krate = Crate { name: "a".into(), ..Crate::default() };
        let sources = vec![("src/lib.rt".to_string(), text.to_string())];
        (crate::promise::promises(&sources, std::slice::from_ref(&krate)).remove(0), krate, sources)
    }

    fn of(text: &str) -> Vec<String> {
        let (p, k, s) = read(text);
        lines(&p, &k, &s).into_iter().map(|l| l.text).collect()
    }

    #[test]
    fn lines_name_values_as_clauses_do() {
        let has = |code: &str, all: &[&str]| {
            let got = of(code);
            for l in all {
                assert!(got.iter().any(|g| g == l), "{l} in {got:#?}");
            }
        };
        has(MAX, &["result ≡ x", "y ≤ result", "result ≡ x ⊎ result ≡ y", "x ≤ y → result ≡ y"]);
        assert!(!of(MAX).contains(&"x ≤ result".to_string()), "it says that already");
        has("fn f(a: i32, b: &i32) -> i32 { a + 3 }", &["result ≤ℤ b.now", "result ≡ a +ℤ pos 3", "a <ℤ pos 3 → result ≡ a"]);
        has("struct P { x: u8, on: bool }\nfn f(p: &mut P) { if p.x < 9 { p.x += 1; } }", &["p.new ≡ p.old", "p.new.on ≡ p.old.on", "p.old.x < 9 → p.new.x ≡ p.old.x + 1", "p.old.on ≡ true → p.new ≡ p.old"]);
        has("fn f(xs: &[u8], n: usize) -> bool { g(xs, n) }", &["length xs.now ≤ n → result ≡ true", "n ≤ length xs.now → result ≡ false"]);
        has("fn f(xs: &[u8], x: u8) -> Option<usize> { g(xs, x) }", &["(found : ℕ) → result ≡ Some found → found < length xs.now"]);
        has("struct P { x: u8 }\nimpl P { fn f(&self, by: u8) -> Option<u8> { g(self) } }", &["by ≤ self.now.x → result ≡ None", "self.now.x < by → result ≡ Some self.now.x"]);
        assert_eq!(of("fn f(x: Vec<u8>) { g(x) }"), Vec::<String>::new());
    }

    #[test]
    fn a_line_goes_under_the_contract_by_a_free_name() {
        let (p, k, s) = read("struct S { a: u8 }\nimpl S {\n    fn f(&self) -> u8\n        ensures same { ⊤ } {\n        self.a\n    }\n}\n");
        let all = lines(&p, &k, &s);
        let line = all.iter().find(|l| l.text == "result ≡ self.now.a").unwrap();
        assert_eq!(with_lines(&s[0].1, &p, &[line]), "struct S { a: u8 }\nimpl S {\n    fn f(&self) -> u8\n        ensures same { ⊤ }\n        ensures same2 { result ≡ self.now.a }\n    {\n        self.a\n    }\n}\n");
    }

    /// Rattle, as far as these tests need it: a line has no proof if `no` says so.
    fn answer(text: &str, line: usize, no: impl Fn(&str, &str) -> bool) -> (bool, Vec<String>) {
        let body = text.rsplit_once("\n{").unwrap().1;
        let goals: Vec<String> = text.lines().filter_map(|l| l.trim().strip_prefix("ensures ")?.split_once(" { ")).filter(|(_, t)| no(t.trim_end_matches(" }"), body)).map(|(n, _)| format!("    goal returns-clause-{n}, line 9 : ⟦…⟧")).collect();
        let head = ["error: `max` has goals that its tactic doesn't prove".to_string(), format!("  --> src/lib.rt:{line}:1")];
        (goals.is_empty(), head.into_iter().chain(goals).collect())
    }

    fn trial(rows: &[(&str, &str)]) -> Trial {
        Trial { proved: Some(true), rows: rows.iter().map(|(w, b)| (Attack { what: w.to_string(), body: b.to_string(), small: false }, Some(Ended::Fooled))).collect() }
    }

    #[test]
    fn a_line_is_shown_only_if_the_code_keeps_it_and_a_fake_does_not() {
        let (p, k, s) = read(MAX);
        let two = trial(&[("always gives 255", "{ 255 }"), ("just gives back x", "{ x }")]);
        let true_of = ["y ≤ result", "x ≤ y → result ≡ y", "result ≡ x ⊎ result ≡ y"];
        let mut checks = 0;
        let check = async |files: Vec<(String, String)>, _: Option<String>| {
            checks += 1;
            Ok(answer(&files[0].1, 1, |l, body| match body.trim() {
                b if b.starts_with("255") => l != "y ≤ result",
                b if b.starts_with("x }") => l != "result ≡ x ⊎ result ≡ y",
                _ => !true_of.contains(&l),
            }))
        };
        let got = aio::rt().block_on(suggest(&p, &k, &s, &two, check, |_, _| {})).unwrap();
        let said: Vec<(&str, usize)> = got.all.iter().map(|h| (h.line.text.as_str(), h.stops.len())).collect();
        assert_eq!(said, [("x ≤ y → result ≡ y", 2), ("result ≡ x ⊎ result ≡ y", 1), ("y ≤ result", 1)]);
        assert_eq!((got.cover, got.of, got.left.len(), checks), (1, 2, 0, 5), "two for the real code, one a fake, one for the end");
    }

    #[test]
    fn what_rattle_cannot_read_is_left_out_and_odd_answers_count_for_nothing() {
        let (p, k, s) = read(MAX);
        let one = trial(&[("always gives 255", "{ 255 }")]);
        let go = |check: &dyn Fn(&str) -> (bool, Vec<String>)| aio::rt().block_on(suggest(&p, &k, &s, &one, async |f, _| Ok(check(&f[0].1)), |_, _| {}));
        // Every line with y is odd to it.
        let got = go(&|text| {
            let odd: Vec<String> = text.lines().enumerate().filter(|(i, l)| *i > 1 && l.contains("ensures") && l.contains('y')).flat_map(|(i, _)| ["error: no such name".to_string(), format!("  --> src/lib.rt:{}:9", i + 1)]).collect();
            if odd.is_empty() { answer(text, 1, |_, body| body.trim().starts_with("255")) } else { (false, odd) }
        });
        let got = got.unwrap();
        assert!(!got.all.is_empty() && got.all.iter().all(|h| !h.line.text.contains('y')));
        let broken = go(&|_| (false, vec!["error: no such type".into(), "  --> src/other.rt:1:1".into()]));
        assert!(broken.unwrap_err().contains("proofs don't fit"));
        let none = go(&|text| answer(text, 1, |_, body| !body.trim().starts_with("255"))).unwrap();
        assert!(none.all.is_empty() && none.left == ["always gives 255"]);
        let unproved = Trial { proved: Some(false), ..one.clone() };
        assert!(aio::rt().block_on(suggest(&p, &k, &s, &unproved, async |_, _| Ok((true, vec![])), |_, _| {})).is_err());
    }

    #[test]
    fn a_line_that_says_more_comes_first_and_hides_the_rest() {
        let line = |t: &str, about: &str, kind| Line::new(t.into(), about, kind, vec![]);
        let all = [line("x < 1 → r ≡ 1", "r", Kind::When), line("x < 9 → r ≡ x + 1", "r", Kind::When), line("x ≤ 1 → r ≡ x + 1", "r", Kind::When), line("g.new ≡ g.old", "g.new", Kind::Same), line("g.new.a ≡ g.old.a", "g.new.a", Kind::Same)];
        let on = |n: &[usize]| n.iter().copied().collect::<BTreeSet<_>>();
        assert_eq!(best(&all, &[on(&[0]), on(&[0]), on(&[0]), on(&[1]), on(&[1])]), (vec![3, 1, 0], 2));
        assert_eq!(best(&all[..1], &[on(&[])]), (vec![], 0));
    }
}
