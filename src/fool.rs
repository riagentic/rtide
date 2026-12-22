//! `rtide attack`: whether wrong code gets past a project's promises. No
//! window and no AI: an answer in words, for a script or an agent.
use crate::attack::{self, Attack, Ended, Trial, Verdict};
use crate::book::Book;
use crate::past::Ground;
use crate::promise::{self, Crate, Promise};
use crate::since::{self, Since};
use crate::suggest::{self, Hints};
use crate::{past, sys, touch};
use std::path::Path;

/// Attacks the project's promises, or the one called `name`, and prints how
/// each did: whether all held. With `since`, only those that differ from that
/// version. `hint`: also prints lines that would stop what got through. An
/// error: the command asks for what isn't there.
pub fn attack(root: &Path, name: Option<&str>, since: Option<&Since>, hint: bool) -> Result<bool, String> {
    let now = Book::read(root.to_string_lossy().into_owned());
    let mut ids = picked(&now.all, name)?;
    let was = since.map(|s| s.book(root)).transpose()?;
    if let (Some(was), None) = (&was, name) {
        ids.extend(lost(&was.all, &now.all));
    }
    if ids.is_empty() {
        println!("✗ No function here has a contract: there is no promise to attack.");
        return Ok(false);
    }
    if let (Some(s), Some(was)) = (since, &was) {
        let settings = s.settings(root);
        for l in &settings {
            println!("{l}");
        }
        let all = ids.len();
        let why = touched(was, &now, ids, !settings.is_empty());
        for (id, why) in &why {
            println!("· {id}: {why}");
        }
        println!("· {} skipped: as in {}, with all that they rest on", all - why.len(), s.name);
        if let Some(r) = since::rattle(root) {
            println!("· Rattle itself is not compared: {r}");
        }
        if why.is_empty() {
            println!("✓ Nothing to attack");
            return Ok(true);
        }
        ids = why.into_iter().map(|(id, _)| id).collect();
    }
    let root = now.root;
    let lab = sys::lab(&sys::home());
    // The book is the copy's own, so it fits what is attacked.
    let stocked = sys::hold_lab(&lab).and_then(|held| sys::stock_lab(&root, &lab).map(|()| (held, Book::read(lab.clone()))));
    let (_held, book) = match stocked {
        Ok((_, copy)) if since.is_some() && copy.digest != now.digest => {
            println!("✗ The code changed while it was compared: try again.");
            return Ok(false);
        }
        Ok(s) => s,
        Err(e) => {
            println!("✗ {e}");
            return Ok(false);
        }
    };
    let (home, ground) = (sys::home(), Ground::of(&book, &root, Ground::default()));
    let mut held = 0;
    for (i, id) in ids.iter().enumerate() {
        eprintln!("Attacking {id} ({} of {})…", i + 1, ids.len());
        let (good, text) = match book.all.iter().find(|p| p.id == *id) {
            Some(p) => match ground.print(id).map_err(String::from).and_then(|print| Ok((print, one(&book, p, &lab)?))) {
                Ok((print, t)) => {
                    // For the window too, and for good.
                    if print.lasts && let Err(e) = past::keep(&home, &root, &book, id, print, &t) {
                        eprintln!("Couldn't keep this result: {e}");
                    }
                    let (good, text) = said(p, &t);
                    let open = t.rows.iter().any(|(_, e)| *e == Some(Ended::Fooled));
                    let lines = (hint && open).then(|| {
                        eprintln!("Looking for lines that stop what got through…");
                        hinted(&hints(&book, p, &lab, &t))
                    });
                    (good, [Some(text), lines].into_iter().flatten().collect::<Vec<_>>().join("\n"))
                }
                Err(why) => (false, unknown(p, &why)),
            },
            None => (false, format!("– {id} is gone.")),
        };
        println!("{text}");
        held += usize::from(good);
    }
    println!("{held} of {} held{}", ids.len(), if held == ids.len() { ": a good sign, not a proof that they say all you mean" } else { "" });
    Ok(held == ids.len())
}

/// The functions that lost their whole contract: with none, they aren't
/// promises any more, but that is no reason to say nothing of them.
fn lost(was: &[Promise], now: &[Promise]) -> Vec<String> {
    let had = |p: &Promise| was.iter().any(|o| o.id == p.id && !o.clauses.is_empty());
    now.iter().filter(|p| p.clauses.is_empty() && had(p)).map(|p| p.id.clone()).collect()
}

/// Those of `ids` to attack again, and why. `all`: a build setting differs,
/// which may change what Rattle says of any.
fn touched(was: &Book, now: &Book, ids: Vec<String>, all: bool) -> Vec<(String, String)> {
    let why = touch::since(was, now);
    let one = |id: &String| if all { Some("a build setting changed".into()) } else { why(now.all.iter().find(|p| p.id == *id)?) };
    ids.into_iter().filter_map(|id| one(&id).map(|w| (id, w))).collect()
}

/// The names of the promises to attack. `name` may leave out its first parts.
fn picked(all: &[Promise], name: Option<&str>) -> Result<Vec<String>, String> {
    let ids = |of: &dyn Fn(&Promise) -> bool| all.iter().filter(|p| of(p)).map(|p| p.id.clone()).collect::<Vec<_>>();
    let Some(name) = name else { return Ok(ids(&|p| !p.clauses.is_empty())) };
    let exact = ids(&|p| p.id == name);
    let found = if exact.is_empty() { ids(&|p| p.id.ends_with(&format!("::{name}"))) } else { exact };
    match found.len() {
        0 => Err(format!("No function {name} in this project.")),
        1 => Ok(found),
        _ => Err(format!("Which {name}? {}", found.join(", "))),
    }
}

fn one(book: &Book, p: &Promise, lab: &str) -> Result<Trial, String> {
    let krate = promise::crate_of(&p.path, &book.crates).ok_or("its file is in no crate.")?;
    aio::rt().block_on(attack::attack(p, krate, &book.sources, async |files, only| tried(book, krate, lab, files, only).await, |_| {}))
}

fn hints(book: &Book, p: &Promise, lab: &str, t: &Trial) -> Result<Hints, String> {
    let krate = promise::crate_of(&p.path, &book.crates).ok_or("its file is in no crate.")?;
    aio::rt().block_on(suggest::suggest(p, krate, &book.sources, t, async |files, only| tried(book, krate, lab, files, only).await, |_, _| {}))
}

/// What Rattle says of the copy with these files changed.
async fn tried(book: &Book, krate: &Crate, lab: &str, files: Vec<(String, String)>, only: Option<String>) -> Result<(bool, Vec<String>), String> {
    sys::set_lab(lab, &book.sources, &files)?;
    rattle(krate, only.as_deref(), lab).await
}

/// What Rattle says of the copy's crate.
async fn rattle(krate: &Crate, only: Option<&str>, lab: &str) -> Result<(bool, Vec<String>), String> {
    let (mut rx, _) = sys::spawn_job("bazel".into(), sys::lab_args(krate, only), lab.into(), sys::path_env(&sys::home()), None);
    let mut lines = vec![];
    while let Some(m) = rx.recv().await {
        match m {
            sys::Msg::Line(l, _) => lines.push(l),
            sys::Msg::Done(_, ok) => return Ok((ok, lines)),
        }
    }
    Err("the check was stopped.".into())
}

fn unknown(p: &Promise, why: &str) -> String {
    format!("– {} ({}:{}) isn't known: {why}", p.id, p.path, p.line)
}

/// Whether a promise held, and that in words.
fn said(p: &Promise, t: &Trial) -> (bool, String) {
    let (verdict, title, text) = attack::verdict(t);
    let count = |f: &dyn Fn(&Ended) -> bool| t.rows.iter().filter(|(_, e)| e.as_ref().is_some_and(f)).count();
    let caught = count(&|e| matches!(e, Ended::Caught(_)));
    let first = match verdict {
        Verdict::Weak => format!("✗ {} ({}:{}) is weak: its promise allows wrong code.", p.id, p.path, p.line),
        Verdict::Held => format!("✓ {} held: Rattle turned down {caught} wrong version(s).", p.id),
        _ => unknown(p, &format!("{title}. {text}")),
    };
    // Many parts may be open: one line names them all.
    let open: Vec<&str> = t.rows.iter().filter(|(_, e)| *e == Some(Ended::Fooled)).filter_map(|(a, _)| a.part()).collect();
    let parts = (!open.is_empty()).then(|| format!("    ? accepted, maybe harmless: a wrong value at the end in any one of: {}", open.join(", ")));
    // And one those that no check could judge, for each reason.
    let mut unclear: Vec<(&str, Vec<String>)> = vec![];
    for (a, e) in &t.rows {
        if let Some(Ended::Unclear(why)) = e {
            match unclear.iter_mut().find(|(w, _)| w == why) {
                Some((_, all)) => all.push(version(a)),
                None => unclear.push((why, vec![version(a)])),
            }
        }
    }
    let unclear = unclear.into_iter().map(|(why, all)| format!("    – not known ({}): a version {}", attack::cut(why), all.join("; ")));
    let rows = t.rows.iter().filter(|(a, e)| a.part().is_none() || *e != Some(Ended::Fooled)).filter_map(|(a, e)| row(a, e.as_ref()?));
    (verdict == Verdict::Held, [first].into_iter().chain(rows).chain(parts).chain(unclear).collect::<Vec<_>>().join("\n"))
}

/// The lines that would stop what got through, in words.
fn hinted(h: &Result<Hints, String>) -> String {
    let h = match h {
        Err(why) => return format!("    – no line could be tried: {why}"),
        Ok(h) if h.all.is_empty() => return "    – no simple line stops them: rtide knows only plain ones.".into(),
        Ok(h) => h,
    };
    let one = |i: usize| {
        let x = &h.all[i];
        let or = if i == h.cover { "    + or one of these:\n" } else { "" };
        format!("{or}    + ensures {{ {} }}\n        stops {} of {}: {}", x.line.text, x.stops.len(), h.of, x.stops.join("; "))
    };
    let head = "    Your code keeps these lines. Add one only if you mean it: a mistake in the code would be promised too.";
    let left = (!h.left.is_empty()).then(|| format!("    – no simple line stops: {}", h.left.join("; ")));
    std::iter::once(head.to_string()).chain((0..h.all.len()).map(one)).chain(left).collect::<Vec<_>>().join("\n")
}

/// `that always gives 0`, `with < instead of <=, as in: …`.
fn version(a: &Attack) -> String {
    format!("{} {}", if a.small { "with" } else { "that" }, a.what)
}

/// A wrong version that Rattle accepts.
fn row(a: &Attack, e: &Ended) -> Option<String> {
    match e {
        Ended::Fooled if a.small => Some(format!("    ? accepted, maybe harmless: a version {}", version(a))),
        Ended::Fooled => Some(format!("    ✗ accepted: a version {}", version(a))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::promise::Locks;

    fn book(main: &str) -> Book {
        let files = [("BUILD.bazel", "rattle_binary(\n    name = \"a\",\n)\n"), ("src/main.rt", main), ("src/m.rt", "fn f(x: u8) -> u8 ensures { ⊤ } { x + 1 }\nfn quiet() {}")];
        Book::of(files.map(|(p, t)| (p.to_string(), t.to_string())).to_vec(), Locks::new())
    }

    #[test]
    fn a_name_picks_one_function_and_no_name_every_promise() {
        let all = book("mod m;\nfn f(x: u8) -> u8 ensures { result ≡ x } { x }").all;
        let of = |n: Option<&str>| picked(&all, n);
        assert_eq!(of(None).unwrap().len(), 2, "quiet promises nothing");
        assert_eq!(of(Some("a::f")).unwrap(), ["a::f"], "its whole name");
        assert_eq!(of(Some("m::f")).unwrap(), ["a::m::f"]);
        assert_eq!(of(Some("quiet")).unwrap(), ["a::m::quiet"]);
        assert!(of(Some("f")).unwrap_err().contains("a::m::f"));
        assert!(of(Some("uiet")).is_err());
    }

    #[test]
    fn only_what_differs_is_attacked_again() {
        let was = book("mod m;\nfn g(x: u8) -> u8 ensures { result ≡ x } { x }");
        let of = |now: &Book, all: bool| {
            let ids = [picked(&now.all, None).unwrap(), lost(&was.all, &now.all)].concat();
            touched(&was, now, ids, all).into_iter().map(|(id, why)| format!("{id}: {why}")).collect::<Vec<_>>()
        };
        assert_eq!(of(&was, false), Vec::<String>::new());
        assert_eq!(of(&was, true), ["a::g: a build setting changed", "a::m::f: a build setting changed"]);
        assert_eq!(of(&book("mod m;\nfn g(x: u8) -> u8 { x }"), false), ["a::g: its promise changed"], "a lost contract isn't passed over");
    }

    #[test]
    fn what_rattle_would_never_read_is_not_attacked() {
        let why = |main: &str, id: &str| {
            let b = book(main);
            Ground::of(&b, "/nowhere", Ground::default()).print(id).unwrap_err()
        };
        assert!(why("", "a::m::f").contains("isn't built"));
        assert!(why("mod m;", "a::m::quiet").contains("no wrong code"));
    }

    #[test]
    fn suggested_lines_are_said_with_what_they_stop() {
        assert!(hinted(&Err("x".into())).contains("tried: x") && hinted(&Ok(Hints::default())).contains("no simple line"));
        let b = book("fn f(x: u8, y: u8) -> u8 { x }");
        let p = b.all.iter().find(|p| p.name == "f").unwrap();
        let all = suggest::lines(p, &b.crates[0], &b.sources).into_iter().take(2).map(|line| suggest::Hint { line, stops: vec!["always gives 0".into()] }).collect();
        let text = hinted(&Ok(Hints { all, cover: 1, of: 2, left: vec!["does nothing".into()] }));
        assert!(text.contains("+ ensures { result ≡ x }\n        stops 1 of 2: always gives 0\n    + or one of these:\n    + ensures {") && text.ends_with("no simple line stops: does nothing"), "{text}");
    }

    #[test]
    fn the_answer_names_each_fake_that_passed() {
        let p = Promise { id: "a::f".into(), path: "src/main.rt".into(), line: 3, ..Promise::default() };
        let row = |what: &str, small, e| (Attack { what: what.into(), body: String::new(), small }, Some(e));
        let of = |rows| said(&p, &Trial { proved: Some(true), rows });
        let small = || row("< instead of <= in: x", true, Ended::Fooled);
        assert_eq!(
            of(vec![row("always gives 0", false, Ended::Fooled), row("always gives 1", false, Ended::Caught(None)), small()]),
            (false, "✗ a::f (src/main.rt:3) is weak: its promise allows wrong code.\n    ✗ accepted: a version that always gives 0\n    ? accepted, maybe harmless: a version with < instead of <= in: x".into())
        );
        let (held, text) = of(vec![row("always gives 0", false, Ended::Caught(None)), small()]);
        assert!(held && text.starts_with("✓ a::f held: Rattle turned down 1") && text.contains("harmless"), "{text}");
        let part = |p: &str, e| row(&format!("{p} wrong at the end"), true, e);
        let (_, text) = of(vec![row("always gives 0", false, Ended::Caught(None)), part("g.a", Ended::Fooled), part("g.b", Ended::Caught(None)), part("g.c", Ended::Fooled)]);
        assert!(text.ends_with("\n    ? accepted, maybe harmless: a wrong value at the end in any one of: g.a, g.c"), "{text}");
        let (held, text) = of(vec![row("always gives 0", false, Ended::Unclear("odd".into()))]);
        assert!(!held && text.starts_with("– a::f") && text.contains("(odd)"), "{text}");
        let odd = |what: &str, why: &str| row(what, true, Ended::Unclear(why.into()));
        let (_, text) = of(vec![row("always gives 0", false, Ended::Caught(None)), odd("a", "x"), odd("b", "y"), odd("c", "x")]);
        assert!(text.ends_with("\n    – not known (x): a version with a; with c\n    – not known (y): a version with b"), "{text}");
    }
}
