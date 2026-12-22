//! The receipt: what is proved of a project, what is only assumed, and what
//! nobody checked. From facts others gathered; no I/O.
use crate::past::Mark;
use crate::promise::{Crate, Lock, Locks, Promise, gone, lock};
use std::collections::BTreeMap;

/// The last build of everything (`bazel build //...`) this session.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub ok: bool,
    /// When, as shown.
    pub at: String,
    /// The sources it was given, as `digest` has them.
    pub digest: u64,
}

/// One line of the receipt.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub tone: Tone,
    pub text: String,
    /// What it is about, one by one.
    pub items: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Good,
    Bad,
    Note,
}

/// The sources as one number: any change to them changes it.
pub fn digest(files: &[(String, String)]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    files.hash(&mut h);
    h.finish()
}

/// What no Rattle proof covers, from its threat model.
pub const NEVER: &[&str] = &[
    "Speed, memory use, and what timing gives away.",
    "Running out of stack or memory: a proved program may still stop there.",
    "Whether the promises are the ones you wanted: only reading them tells.",
    "Mistakes in Rattle itself: it is a research preview with known holes.",
];

/// `marks`: what is known of each function's attacks. `axioms`: what built programs assume, as their `.verdict.axioms` files say.
pub fn receipt(all: &[Promise], crates: &[Crate], locks: &Locks, built: Option<&Built>, now: u64, axioms: &[String], marks: &BTreeMap<String, Mark>) -> Vec<Line> {
    let line = |tone, text: String, items: Vec<String>| Line { tone, text, items };
    let count = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let mut out = vec![match built {
        None => line(Tone::Note, "Not built since rtide started: press Build to have every proof checked.".into(), vec![]),
        Some(b) if !b.ok => line(Tone::Bad, format!("The last build failed ({}): nothing is proved.", b.at), vec![]),
        Some(b) if b.digest != now => line(Tone::Bad, format!("The code changed after the last build ({}): build again.", b.at), vec![]),
        Some(b) => line(Tone::Good, format!("Every proof of the proved crates checked ({}).", b.at), vec![]),
    }];
    if !crates.is_empty() && crates.iter().all(|c| c.library) {
        out.push(line(Tone::Note, "Only libraries here: Rattle makes some checks only on a whole program that uses them.".into(), vec![]));
    }
    let unproved: Vec<String> = crates
        .iter()
        .filter(|c| c.unproved || !c.left_out.is_empty())
        .map(|c| if c.unproved { format!("{}: the whole crate", c.name) } else { format!("{}: {}", c.name, c.left_out.join(", ")) })
        .collect();
    if !unproved.is_empty() {
        out.push(line(Tone::Bad, "Left unproved in BUILD.bazel: no guarantee there.".into(), unproved));
    }
    let mut assumed: Vec<String> = crates.iter().flat_map(|c| c.axioms.iter().map(|a| format!("{}: {a}", c.name))).chain(axioms.iter().cloned()).collect();
    assumed.dedup();
    out.push(if assumed.is_empty() {
        line(Tone::Good, "No extra assumptions.".into(), vec![])
    } else {
        line(Tone::Bad, "Assumed without proof: one false line here voids everything.".into(), assumed)
    });
    let ids = |f: &dyn Fn(&&Promise) -> bool| all.iter().filter(f).map(|p| p.id.clone()).collect::<Vec<_>>();
    let changed = ids(&|p| lock(p, locks) == Lock::Changed);
    if !changed.is_empty() {
        out.push(line(Tone::Bad, format!("{} changed since you approved.", count(changed.len(), "promise", "promises")), changed));
    }
    let lost = gone(all, locks);
    if !lost.is_empty() {
        out.push(line(Tone::Bad, "Approved, but the function is gone.".into(), lost));
    }
    let approved = ids(&|p| lock(p, locks) == Lock::Approved);
    if !approved.is_empty() {
        out.push(line(Tone::Good, format!("{} approved by you.", count(approved.len(), "promise", "promises")), approved));
    }
    let unread = ids(&|p| lock(p, locks) == Lock::New && !p.clauses.is_empty());
    if !unread.is_empty() {
        out.push(line(Tone::Note, format!("{} not approved yet.", count(unread.len(), "promise", "promises")), unread));
    }
    let traps = ids(&|p| p.traps.iter().any(|t| t.bad));
    if !traps.is_empty() {
        out.push(line(Tone::Bad, "May promise less than it seems.".into(), traps));
    }
    for (mark, tone, text) in [
        (Mark::Weak, Tone::Bad, "too weak: Rattle accepts wrong code there."),
        (Mark::Held, Tone::Good, "held when attacked with wrong code: a good sign, not a proof that they say all you mean."),
        (Mark::Unclear, Tone::Note, "attacked, with no clear answer."),
        (Mark::Untried, Tone::Note, "not attacked as they are now: nobody knows if wrong code gets past."),
        (Mark::Barred, Tone::Note, "that rtide can't attack."),
    ] {
        let of = ids(&|p| !p.clauses.is_empty() && marks.get(&p.id) == Some(&mark));
        if !of.is_empty() {
            out.push(line(tone, format!("{} {text}", count(of.len(), "promise", "promises")), of));
        }
    }
    let silent = ids(&|p| !p.says_result());
    if !silent.is_empty() {
        out.push(line(Tone::Note, format!("{} with no promise about what they do: only memory safety, and what their marks say.", count(silent.len(), "function", "functions")), silent));
    }
    out.push(line(Tone::Note, "Never covered by a proof:".into(), NEVER.iter().map(|s| s.to_string()).collect()));
    out
}

/// The receipt as a Markdown file.
pub fn markdown(project: &str, lines: &[Line]) -> String {
    let mark = |t| match t {
        Tone::Good => "✓",
        Tone::Bad => "✗",
        Tone::Note => "·",
    };
    let one = |l: &Line| format!("- {} {}\n{}", mark(l.tone), l.text, l.items.iter().map(|i| format!("  - {i}\n")).collect::<String>());
    format!("# What is proved of {project}\n\n{}", lines.iter().map(one).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::promise::promises;

    #[test]
    fn a_receipt_says_what_holds_and_what_does_not() {
        let krate = Crate { name: "a".into(), ..Crate::default() };
        let files = vec![("src/lib.rt".to_string(), "fn f(x: u8) -> u8 ensures { result ≡ x } { x }\nfn g() {}\nfn h(x: u8) -> u8 ensures { x ≡ x } { x }".to_string())];
        let all = promises(&files, std::slice::from_ref(&krate));
        let now = digest(&files);
        let mut locks: Locks = [("a::f".to_string(), all[0].approved_text()), ("a::old".into(), "x".into())].into();
        let has = |lines: &[Line], tone, what: &str| assert!(lines.iter().any(|l| l.tone == tone && (l.text.contains(what) || l.items.iter().any(|i| i.contains(what)))), "{what}: {lines:#?}");
        let marks = [("a::f".to_string(), Mark::Held), ("a::g".into(), Mark::Weak), ("a::h".into(), Mark::Weak)].into();
        let built = |ok, digest| Some(Built { ok, at: "10:00".into(), digest });
        let r = receipt(&all, std::slice::from_ref(&krate), &locks, built(true, now).as_ref(), now, &[], &marks);
        has(&r, Tone::Good, "Every proof");
        has(&r, Tone::Good, "No extra assumptions");
        has(&r, Tone::Good, "1 promise approved");
        has(&r, Tone::Bad, "a::old");
        has(&r, Tone::Bad, "less than it seems");
        has(&r, Tone::Note, "1 function with no promise");
        has(&r, Tone::Good, "1 promise held");
        has(&r, Tone::Bad, "1 promise too weak");
        assert!(!r.iter().any(|l| l.text.contains("Only libraries")));
        has(&receipt(&all, &[Crate { library: true, ..krate.clone() }], &locks, None, now, &[], &marks), Tone::Note, "Only libraries");
        assert!(markdown("a", &r).contains("- ✓ 1 promise approved by you.\n  - a::f\n"));
        locks.insert("a::f".into(), "other".into());
        let loose = Crate { unproved: true, axioms: vec!["lem".into()], ..krate };
        let r = receipt(&all, &[loose], &locks, built(true, 0).as_ref(), now, &["ffi::read".into()], &marks);
        has(&r, Tone::Bad, "changed after the last build");
        has(&r, Tone::Bad, "the whole crate");
        has(&r, Tone::Bad, "ffi::read");
        has(&r, Tone::Bad, "1 promise changed");
        has(&receipt(&all, &[], &locks, built(false, now).as_ref(), now, &[], &marks), Tone::Bad, "nothing is proved");
        has(&receipt(&all, &[], &locks, None, now, &[], &marks), Tone::Note, "Not built");
    }
}
