//! The promise desk: what each function promises, to read, attack and
//! approve; and the receipt of what is proved. Checks run in the lab, a copy:
//! the project's files stay as they are.
use super::center::go_to;
use super::{JOB, refresh, save};
use crate::attack::{self, Attack, Ended};
use crate::highlight::{self, Lang};
use crate::prelude::*;
use crate::promise::{self, Clause, Crate, Lock, Locks, Promise};
use crate::receipt::{self, Built};
use crate::sys;
use aio::kit::{Alert, Button, EmptyState, Size, Tone, Variant, toast, use_interval};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// All that is read of the project for the desk.
#[derive(Clone, Debug, Default, PartialEq)]
struct Book {
    root: String,
    sources: Vec<(String, String)>,
    crates: Vec<Crate>,
    all: Vec<Promise>,
    locks: Locks,
    axioms: Vec<String>,
    digest: u64,
}

impl Book {
    fn read(root: String) -> Self {
        let sources = sys::sources(&root, &sys::list_tree(&root));
        let builds: Vec<(String, String)> = sources
            .iter()
            .filter(|(p, _)| matches!(p.rsplit('/').next(), Some("BUILD.bazel" | "BUILD")))
            .map(|(p, t)| (p.rsplit_once('/').map_or("", |(d, _)| d).to_string(), t.clone()))
            .collect();
        let crates = promise::crates(&builds);
        let locks = promise::read_locks(&sys::read_opt(&format!("{root}/{}", promise::LOCK_FILE)).unwrap_or_default());
        Book { all: promise::promises(&sources, &crates), axioms: sys::assumed(&root, &crates), digest: receipt::digest(&sources), root, sources, crates, locks }
    }

    fn text(&self, path: &str) -> &str {
        self.sources.iter().find(|(p, _)| p == path).map_or("", |(_, t)| t)
    }

    fn body(&self, p: &Promise) -> &str {
        self.text(&p.path).get(p.body.0..p.body.1).unwrap_or("")
    }

    /// What an answer about `p` was about: any change makes it old.
    fn about(&self, p: &Promise) -> String {
        format!("{}\n{}", p.approved_text(), self.body(p))
    }
}

/// Attacks tried on a promise, in order; `None`: still to come.
#[derive(Clone, Debug, Default, PartialEq)]
struct Trial {
    about: String,
    /// Whether Rattle proves the real code.
    proved: Option<bool>,
    rows: Vec<(Attack, Option<Ended>)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Show {
    All,
    Unsettled,
    Silent,
}

static BOOK: Global<Book> = Global::new(Book::default);
static PICKED: Global<Option<String>> = Global::new(|| None);
static SHOW: Global<Show> = Global::new(|| Show::All);
/// The right side shows the receipt, not a promise.
static RECEIPT: Global<bool> = Global::new(|| false);
static BUILT: Global<Option<Built>> = Global::new(|| None);
/// The sources the running build was given, and their project.
static BUILDING: Global<(String, u64)> = Global::new(|| (String::new(), 0));
static TRIALS: Global<BTreeMap<String, Trial>> = Global::new(BTreeMap::new);
/// What runs in the lab, and for which promise: one thing at a time.
static RUN: Global<Option<(String, String)>> = Global::new(|| None);
static STOP: AtomicBool = AtomicBool::new(false);
static CHECKING: Global<Option<tokio::task::AbortHandle>> = Global::new(|| None);
/// Reads the project's promises again, off the UI thread.
pub fn read() {
    let Some(root) = untrack(ide).current.clone() else { return BOOK.set(Book::default()) };
    spawn(async move {
        let r = root.clone();
        let Ok(book) = aio::rt().spawn_blocking(move || Book::read(r)).await else { return };
        if untrack(ide).current.as_deref() == Some(root.as_str()) && BOOK.with_untracked(|b| *b != book) {
            BOOK.set(book);
        }
    });
}

/// Another project: nothing here is about it.
pub fn forget() {
    stop();
    PICKED.set(None);
    BUILT.set(None);
    TRIALS.set(BTreeMap::new());
    RECEIPT.set(false);
}

pub fn toggle() {
    save();
    let on = !untrack(ide).desk;
    if on && untrack(ide).current.is_none() {
        return toast("Open a project first.", Tone::Warn);
    }
    act!(show_desk(on));
}

/// Notes what a build of everything is given; the result is what runs at its end.
pub fn building(root: &str) -> fn() {
    BUILDING.set((root.to_string(), receipt::digest(&sys::sources(root, &sys::list_tree(root)))));
    || {
        let (root, digest) = BUILDING.get_untracked();
        let (cwd, ok) = JOB.with_untracked(|j| (j.cwd.clone(), j.outcome.as_ref().is_some_and(|o| o.1)));
        if cwd == root && untrack(ide).current.as_deref() == Some(root.as_str()) {
            BUILT.set(Some(Built { ok, at: sys::clock(), digest }));
        }
        refresh();
        read();
    }
}

fn settled(p: &Promise, locks: &Locks) -> bool {
    match promise::lock(p, locks) {
        Lock::Approved => true,
        Lock::Changed => false,
        Lock::New => p.clauses.is_empty(),
    }
}

/// Approves a promise as it is shown, or takes that back.
fn set_lock(p: &Promise, on: bool) {
    let root = BOOK.with_untracked(|b| b.root.clone());
    let file = format!("{root}/{}", promise::LOCK_FILE);
    // The file, not what was read of it: another program may have added to it.
    let mut locks = promise::read_locks(&sys::read_opt(&file).unwrap_or_default());
    if on {
        locks.insert(p.id.clone(), p.approved_text());
    } else {
        locks.remove(&p.id);
    }
    match sys::write_text(&file, &promise::write_locks(&locks)) {
        Ok(()) => BOOK.update(|b| b.locks = locks),
        Err(e) => toast(format!("Couldn't write {}: {e}", promise::LOCK_FILE), Tone::Error),
    }
}

fn unlock_gone(id: &str) {
    set_lock(&Promise { id: id.into(), ..Promise::default() }, false);
}

fn stop() {
    STOP.store(true, Ordering::Relaxed);
    if let Some(a) = CHECKING.get_untracked() {
        a.abort();
    }
}

fn note(id: &str, what: String) {
    if !STOP.load(Ordering::Relaxed) {
        RUN.set(Some((id.to_string(), what)));
    }
}

/// Runs `work` in the lab, stocked with the project; its error shows.
fn in_lab<F: Future<Output = Result<(), String>> + 'static>(p: &Promise, what: &str, work: impl FnOnce(Book, Crate) -> F + 'static) {
    if RUN.with_untracked(Option::is_some) {
        return toast("Something is being checked: stop it first.", Tone::Warn);
    }
    if !save() {
        return toast("This file isn't saved yet: choose what to do with it first.", Tone::Warn);
    }
    let id = p.id.clone();
    let root = BOOK.with_untracked(|b| b.root.clone());
    STOP.store(false, Ordering::Relaxed);
    note(&id, what.to_string());
    spawn_forever(async move {
        let run = async {
            let r = root.clone();
            // As it is on disk now: the editor may just have saved.
            let book = aio::rt().spawn_blocking(move || stock(&r).map(|()| Book::read(r))).await.map_err(|e| e.to_string())??;
            let p = book.all.iter().find(|p| p.id == id).ok_or("That function is gone.")?;
            let krate = promise::crate_of(&p.path, &book.crates).cloned().ok_or("That file is in no crate.")?;
            work(book, krate).await
        };
        if let Err(e) = run.await
            && !STOP.load(Ordering::Relaxed)
        {
            toast(e, Tone::Warn);
        }
        RUN.set(None);
    });
}

fn stock(root: &str) -> Result<(), String> {
    sys::stock_lab(root, &sys::lab(&sys::home()))
}

async fn put(path: &str, text: &str) -> Result<(), String> {
    let (path, text) = (path.to_string(), text.to_string());
    aio::rt().spawn_blocking(move || sys::put_lab(&sys::lab(&sys::home()), &path, &text)).await.map_err(|e| e.to_string())?
}

/// Checks the lab's crate: whether all of it is proved, and what Rattle says.
async fn check(krate: &Crate) -> Result<(bool, Vec<String>), String> {
    if STOP.load(Ordering::Relaxed) {
        return Err("Stopped".into());
    }
    let home = sys::home();
    let (mut rx, abort) = sys::spawn_job("bazel".into(), sys::lab_args(krate), sys::lab(&home), sys::path_env(&home), None);
    CHECKING.update(|c| *c = Some(abort));
    let (mut lines, mut ok) = (vec![], None);
    while let Some(m) = rx.recv().await {
        match m {
            sys::Msg::Line(l, _) => lines.push(l),
            sys::Msg::Done(_, good) => ok = Some(good),
        }
    }
    CHECKING.update(|c| *c = None);
    Ok((ok.ok_or("Stopped")?, lines))
}

fn attack_it(p: Promise) {
    in_lab(&p.clone(), "Checking the real code first…", move |book, krate| async move {
        let p = book.all.iter().find(|x| x.id == p.id).cloned().unwrap_or(p);
        let text = book.text(&p.path).to_string();
        let all = attack::attacks(&p, &text);
        let n = all.len();
        let mut trial = Trial { about: book.about(&p), proved: None, rows: all.into_iter().map(|a| (a, None)).collect() };
        let shown = |t: &Trial| TRIALS.update(|all| _ = all.insert(p.id.clone(), t.clone()));
        let (ok, lines) = check(&krate).await?;
        if let Ended::Unclear(why) = attack::judge(ok, &lines, &p) {
            return Err(format!("Rattle can't check this crate as it is: {why}"));
        }
        trial.proved = Some(attack::judge(ok, &lines, &p) == Ended::Fooled);
        shown(&trial);
        for i in 0..n {
            note(&p.id, format!("Attack {} of {n}", i + 1));
            put(&p.path, &attack::with_body(&text, &p, &trial.rows[i].0.body)).await?;
            let (ok, lines) = check(&krate).await?;
            trial.rows[i].1 = Some(attack::judge(ok, &lines, &p));
            shown(&trial);
        }
        Ok(())
    });
}

/// Code or promises, over the middle.
#[component]
pub fn Switch() -> View {
    let desk = part(|c| &c.desk);
    let has = memo(|| part(|c| &c.current).with(Option::is_some));
    let open = memo(|| BOOK.with(|b| b.all.iter().filter(|p| !settled(p, &b.locks)).count()));
    rsx! {
        if has.get() {
            div { class: "deskbar",
                div { class: "switch", role: "tablist", "aria-label": "Middle",
                    button { role: "tab", "aria-selected": !desk.get(), class: if desk.get() { "" } else { "on" }, "data-t": "showCode", onclick: |_| _ = act!(show_desk(false)), "Code" }
                    button { role: "tab", "aria-selected": desk.get(), class: if desk.get() { "on" } else { "" }, "data-t": "showDesk", title: "What each function promises (Ctrl+Shift+P)",
                        onclick: |_| { save(); _ = act!(show_desk(true)); },
                        "Promises"
                        if open.get() > 0 { span { class: "count quiet", title: "To read and approve", "{open}" } }
                    }
                }
            }
        }
    }
}

#[component]
pub fn Desk() -> View {
    once(read);
    // Another program may write the code: the desk shows what is on disk.
    use_interval(Duration::from_secs(3), true, read);
    let rows = memo(|| {
        let show = SHOW.get();
        BOOK.with(|b| {
            b.all
                .iter()
                .filter(|p| match show {
                    Show::All => true,
                    Show::Unsettled => !settled(p, &b.locks),
                    Show::Silent => !p.says_result(),
                })
                .map(|p| (p.id.clone(), mark(p, &b.locks)))
                .collect::<Vec<_>>()
        })
    });
    let counts = memo(|| BOOK.with(|b| [b.all.len(), b.all.iter().filter(|p| !settled(p, &b.locks)).count(), b.all.iter().filter(|p| !p.says_result()).count()]));
    let picked = memo(|| {
        let id = PICKED.get()?;
        BOOK.with(|b| b.all.iter().find(|p| p.id == id).cloned())
    });
    rsx! {
        section { class: "desk", "data-t": "desk",
            nav { class: "promises", "aria-label": "Functions",
                div { class: "switch", role: "radiogroup", "aria-label": "Show",
                    for (i, (s, name, why)) in [(Show::All, "All", "Every function"), (Show::Unsettled, "To approve", "Promises you haven't approved as they are"), (Show::Silent, "Silent", "Functions that promise nothing about what they do")].into_iter().enumerate() {
                        button { key: "{name}", role: "radio", "aria-checked": SHOW.get() == s, class: if SHOW.get() == s { "on" } else { "" }, title: "{why}", "data-t": "show{i}", onclick: move |_| SHOW.set(s), "{name} {counts.get()[i]}" }
                    }
                }
                button { class: if RECEIPT.get() { "node active" } else { "node" }, "data-t": "receipt", onclick: |_| RECEIPT.set(true), span { class: "chev", "≡" } span { class: "name", "Receipt: what is proved" } }
                ul { class: "tree",
                    for (id, m) in rows.get() {
                        PromiseRow { key: "{id}", id, mark: m }
                    }
                }
                if rows.with(Vec::is_empty) { p { class: "muted small found", "No functions here." } }
            }
            div { class: "detail", "data-t": "promise",
                RunBar {}
                if RECEIPT.get() {
                    Receipt {}
                } else if let Some(p) = picked.get() {
                    Card { key: "{p.id}", p }
                } else {
                    EmptyState { "data-t": "noPromise", icon: rsx! { "∀" }, title: rsx! { "What does this code promise?" },
                        description: rsx! { "Pick a function. Rattle proves that code keeps its promise; whether it is the right promise, only you can say." } }
                }
            }
        }
    }
}

/// A promise's state in the list: its sign, its color, in words.
fn mark(p: &Promise, locks: &Locks) -> (&'static str, &'static str, &'static str) {
    let bad = p.traps.iter().any(|t| t.bad);
    match promise::lock(p, locks) {
        Lock::Changed => ("!", "bad", "Changed since you approved it"),
        Lock::Approved => ("✓", "ok", "Approved"),
        Lock::New if bad => ("⚠", "warn", "May promise less than it seems"),
        Lock::New if p.clauses.is_empty() => ("·", "", "No contract"),
        Lock::New => ("○", "new", "Not approved yet"),
    }
}

#[component]
fn PromiseRow(id: String, mark: (&'static str, &'static str, &'static str)) -> View {
    let name = id.split_once("::").map_or(id.as_str(), |(_, n)| n).to_string();
    let (pick, this) = (id.clone(), id.clone());
    let on = memo(move || !RECEIPT.get() && PICKED.with(|p| p.as_deref() == Some(this.as_str())));
    rsx! {
        li {
            button { class: if on.get() { "node active" } else { "node" }, title: "{id}: {mark.2}", "data-t": "promise-{id}",
                onclick: move |_| { RECEIPT.set(false); PICKED.set(Some(pick.clone())); },
                span { class: "chev mark {mark.1}", role: "img", "aria-label": mark.2, "{mark.0}" }
                span { class: "name", "{name}" }
            }
        }
    }
}

#[component]
fn RunBar() -> View {
    rsx! {
        if let Some((id, what)) = RUN.get() {
            div { class: "runbar", "data-t": "runbar", role: "status",
                span { class: "dot" }
                span { class: "grow", strong { "{id}" } " · {what}" }
                Button { "data-t": "stopRun", size: Size::Sm, variant: Variant::Danger, onclick: |_| stop(), "Stop" }
            }
        }
    }
}

/// What a clause's word means, before its text.
fn lead(c: &Clause) -> &'static str {
    match c.kind.as_str() {
        "requires" => "The caller must make sure that",
        "ensures" => "When it returns,",
        "panics_only_if" => "It stops with a panic only if",
        "total_if" => "It surely ends if",
        "canceled" => "If it is dropped before it is done,",
        "requires io" => "Of the system calls before it,",
        "ensures io" => "Of the system calls once it is done,",
        "always io" => "After each system call it makes,",
        "requires*" | "ensures*" => "Of raw memory,",
        "ghost" => "For any value that only the proof sees:",
        _ => "Written out by hand:",
    }
}

/// What the function's marks say of panics, ending and I/O.
fn manners(p: &Promise) -> Vec<&'static str> {
    let own = |k: &str| p.clauses.iter().any(|c| c.kind == k);
    let ends = match () {
        _ if p.is("total") => "It always ends and never panics.",
        _ if p.is("never_panics") => "It never panics, but may run forever.",
        _ if own("total_if") || own("panics_only_if") => "When it ends or panics is a clause below.",
        _ => "It may panic, or run forever.",
    };
    let io = if p.is("unconfined") { "It may do any input and output." } else { "It does no input or output of its own, unless its crate is in the Rust dialect." };
    let unproved = p.is("unproved").then_some("Nothing here is proved: BUILD.bazel leaves it out.");
    unproved.into_iter().chain([ends, io]).collect()
}

#[component]
fn Card(p: Promise) -> View {
    let id = p.id.clone();
    let lock = memo(move || BOOK.with(|b| b.all.iter().find(|x| x.id == id).map_or(Lock::New, |x| promise::lock(x, &b.locks))));
    let changed = {
        let p = p.clone();
        memo(move || BOOK.with(|b| b.locks.get(&p.id).map(|old| promise::diff(old, &p.approved_text()))).filter(|_| lock.get() == Lock::Changed))
    };
    let (yes, no, go, tried) = (p.clone(), p.clone(), p.clone(), p.clone());
    let can_attack = !BOOK.with_untracked(|b| attack::attacks(&p, b.text(&p.path))).is_empty() && !p.is("unproved");
    let busy = memo(|| RUN.with(Option::is_some));
    rsx! {
        article { class: "card",
            header {
                h2 { "data-t": "promiseName", "{p.name}" }
                button { class: "path link", "data-t": "goToCode", title: "Show the code",
                    onclick: move |_| {
                        let root = BOOK.with_untracked(|b| b.root.clone());
                        let file = format!("{root}/{}", go.path);
                        _ = spawn(go_to(root, file, go.line, go.col));
                    },
                    "{p.path}:{p.line}" }
            }
            code { class: "sig", "{p.sig}" }
            if !p.docs.is_empty() { p { class: "muted", "{p.docs}" } }
            for t in p.traps.iter().filter(|t| t.bad).cloned() {
                Alert { key: "{t.why}", "data-t": "trap", tone: Tone::Warn, title: rsx! { "Read this twice" }, "{t.why}" }
            }
            if !p.says_result() {
                p { "data-t": "silent", "It promises nothing about what it does. Rattle proves only that it is memory-safe." }
            }
            ul { class: "clauses",
                for (i, c) in p.clauses.iter().cloned().enumerate() {
                    li { key: "{i}", "data-t": "clause",
                        div { class: "lead", {lead(&c)} if !c.name.is_empty() { span { class: "muted small", " ({c.name})" } } }
                        code { class: "clause", ClauseText { text: c.text.trim().to_string() } }
                        if matches!(c.kind.as_str(), "requires" | "ensures" | "panics_only_if" | "total_if") {
                            p { class: "read", title: "Symbol by symbol, by rtide: the line above is what counts", {promise::plain(&c.text)} }
                        }
                    }
                }
            }
            ul { class: "manners",
                for m in manners(&p) { li { key: "{m}", "{m}" } }
                for t in p.traps.iter().filter(|t| !t.bad).cloned() { li { key: "{t.why}", class: "muted", "{t.why}" } }
            }
            if !p.basis.is_empty() {
                details { "data-t": "basis",
                    summary { "Built on {p.basis.len()} definition(s) of the project" }
                    for (n, t) in p.basis.iter().cloned() { pre { key: "{n}", class: "clause", ClauseText { text: t } } }
                }
            }
            if let Some(d) = changed.get() {
                Alert { "data-t": "changed", tone: Tone::Error, title: rsx! { "Changed since you approved it" }, Diff { lines: d } }
            }
            div { class: "row",
                if lock.get() == Lock::Approved {
                        span { class: "approved", "data-t": "approved", "✓ You approved this" }
                        Button { "data-t": "unapprove", size: Size::Sm, variant: Variant::Ghost, onclick: move |_| set_lock(&no, false), "Take it back" }
                } else {
                        Button { "data-t": "approve", variant: Variant::Primary, title: "Kept in promises.lock. Any later change to it shows.", onclick: move |_| set_lock(&yes, true),
                            if lock.get() == Lock::Changed { "Approve it as it is now" } else { "Approve this promise" } }
                }
                Button { "data-t": "attack", variant: Variant::Ghost, disabled: busy.get() || !can_attack,
                    title: if can_attack { "Gives the function wrong bodies and sees which ones Rattle still accepts" } else { "No wrong bodies are known for this kind of function" },
                    onclick: move |_| attack_it(tried.clone()), "⚔ Try to fool it" }
            }
            Attacks { p: p.clone() }
        }
    }
}

#[component]
fn ClauseText(text: String) -> View {
    let lines = highlight::spans(&text, Lang::Antt);
    let n = lines.len();
    rsx! {
        for (i, runs) in lines.into_iter().enumerate() {
            for (j, (class, t)) in runs.into_iter().enumerate() { span { key: "{i}.{j}", class: "{class}", "{t}" } }
            if i + 1 < n { "\n" }
        }
    }
}

#[component]
fn Diff(lines: Vec<(char, String)>) -> View {
    rsx! {
        pre { class: "diff",
            for (i, (c, l)) in lines.into_iter().enumerate() {
                div { key: "{i}", class: match c { '-' => "gone", '+' => "came", _ => "" }, "{c} {l}" }
            }
        }
    }
}

/// How the attacks on a promise went.
#[component]
fn Attacks(p: Promise) -> View {
    let trial = memo(move || {
        let about = BOOK.with(|b| b.about(&p));
        TRIALS.with(|t| t.get(&p.id).filter(|t| t.about == about).cloned())
    });
    let said = memo(move || trial.get().map(|t| verdict(&t)));
    rsx! {
        if let Some(t) = trial.get() {
            section { class: "attacks", "data-t": "attacks",
                if let Some((tone, title, text)) = said.get() {
                    Alert { "data-t": "attackVerdict", tone, title: rsx! { "{title}" }, "{text}" }
                }
                ul {
                    for (i, (a, e)) in t.rows.iter().cloned().enumerate() {
                        AttackRow { key: "{i}.{e.is_some()}", a, e }
                    }
                }
            }
        }
    }
}

#[component]
fn AttackRow(a: Attack, e: Option<Ended>) -> View {
    let (sign, class, end) = match e {
        None => ("…", "", String::new()),
        Some(Ended::Fooled) if a.small => ("?", "warn", "accepted: harmless, or not noticed".to_string()),
        Some(Ended::Fooled) => ("✗", "bad", "accepted".into()),
        Some(Ended::Caught(None)) => ("✓", "ok", "not accepted".into()),
        Some(Ended::Caught(Some(x))) => ("✓", "ok", format!("not accepted: wrong when {x}")),
        Some(Ended::Unclear(w)) => ("–", "", format!("couldn't be tried: {w}")),
    };
    let that = if a.small { "A version with " } else { "A version that " };
    rsx! {
        li { "data-t": "attackRow",
            span { class: "mark {class}", "{sign}" }
            "{that}" code { "{a.what}" }
            span { class: "muted", " {end}" }
        }
    }
}

/// What the attacks say of the promise, no more than they show.
fn verdict(t: &Trial) -> (Tone, &'static str, String) {
    let ended = |f: &dyn Fn(&Attack, &Ended) -> bool| t.rows.iter().filter(|(a, e)| e.as_ref().is_some_and(|e| f(a, e))).count();
    let fooled = ended(&|a, e| !a.small && *e == Ended::Fooled);
    let caught = ended(&|_, e| matches!(e, Ended::Caught(_)));
    let small = ended(&|a, e| a.small && *e == Ended::Fooled);
    let more = if small > 0 { format!(" {small} small mistake(s) also passed: look whether they matter.") } else { String::new() };
    match () {
        _ if t.rows.iter().any(|(_, e)| e.is_none()) => (Tone::Info, "Attacking…", "Each wrong version is checked by Rattle.".into()),
        _ if fooled > 0 => (Tone::Warn, "This promise is weak", format!("Rattle accepts {fooled} version(s) that ignore what the function is for. The promise doesn't rule them out.{more}")),
        _ if caught == 0 && small == 0 => (Tone::Info, "No attack could be tried", "The reasons are below. It says nothing about the promise.".into()),
        _ if t.proved == Some(false) => (Tone::Info, "Not clear yet", format!("Rattle hasn't proved the real code either, so \"not accepted\" says little.{more}")),
        _ => (Tone::Success, "No simple fake got through", format!("Rattle accepted none of the plain fakes. That is a good sign, not a proof that the promise says all you want.{more}")),
    }
}

fn receipt_now() -> Vec<receipt::Line> {
    BUILT.with(|built| BOOK.with(|b| receipt::receipt(&b.all, &b.crates, &b.locks, built.as_ref(), b.digest, &b.axioms)))
}

#[component]
fn Receipt() -> View {
    let lines = memo(receipt_now);
    let lost = memo(|| BOOK.with(|b| promise::gone(&b.all, &b.locks)));
    let keep = || {
        let root = BOOK.with_untracked(|b| b.root.clone());
        let name = root.rsplit('/').next().unwrap_or("").to_string();
        match sys::write_text(&format!("{root}/RECEIPT.md"), &receipt::markdown(&name, &untrack(receipt_now))) {
            Ok(()) => {
                refresh();
                toast("Saved as RECEIPT.md in the project.", Tone::Success);
            }
            Err(e) => toast(format!("Couldn't save it: {e}"), Tone::Error),
        }
    };
    rsx! {
        article { class: "card", "data-t": "receiptCard",
            header { h2 { "What is proved" } span { class: "grow" } Button { "data-t": "saveReceipt", size: Size::Sm, variant: Variant::Ghost, onclick: move |_| keep(), "Save as RECEIPT.md" } }
            ul { class: "receipt",
                for (i, l) in lines.get().into_iter().enumerate() {
                    li { key: "{i}",
                        {
                            let (sign, class) = match l.tone { receipt::Tone::Good => ("✓", "ok"), receipt::Tone::Bad => ("✗", "bad"), receipt::Tone::Note => ("·", "") };
                            let n = l.items.len();
                            rsx! {
                                span { class: "mark {class}", "{sign}" }
                                div { class: "grow", "{l.text}"
                                    if n > 0 {
                                        details { open: n <= 4,
                                            summary { class: "muted small", "{n} in all" }
                                            ul { for x in l.items { li { key: "{x}", class: "small", "{x}" } } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for id in lost.get() {
                div { key: "{id}", class: "row", span { class: "grow small", "{id} is gone from the code" }
                    Button { size: Size::Sm, variant: Variant::Ghost, onclick: { let id = id.clone(); move |_| unlock_gone(&id) }, "Forget it" } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::App;
    use aio::testing::TestUi;

    const CODE: &str = "#![total]\n/// The larger.\npub fn max(x: u8, y: u8) -> u8\n    ensures { x ≤ result }\n{\n    if x < y { y } else { x }\n}\nfn quiet() {}\n";

    fn project(tag: &str) -> (std::path::PathBuf, String) {
        let d = std::env::temp_dir().join(format!("rtide-desk-{tag}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src/lib.rt"), CODE).unwrap();
        std::fs::write(d.join("BUILD.bazel"), "rattle_library(\n    name = \"a\",\n)\n").unwrap();
        let root = d.to_string_lossy().into_owned();
        (d, root)
    }

    #[test]
    fn a_promise_is_read_approved_and_watched() {
        let (d, root) = project("lock");
        let mut ui = TestUi::new(App);
        let r = root.clone();
        ui.run(move || _ = act!(add_project(r)));
        ui.until("the promises", || BOOK.with_untracked(|b| b.all.len() == 2));
        ui.click("showDesk");
        assert!(ui.present("noPromise"));
        assert_eq!(ui.text("show2"), "Silent 1");
        ui.click("promise-a::max");
        assert!(ui.text("clause").contains("x is at most the result"), "{}", ui.text("clause"));
        assert!(ui.text("promise").contains("It doesn't mention y.") && ui.text("promise").contains("always ends and never panics"));
        ui.click("approve");
        assert!(ui.present("approved"));
        let lock = std::fs::read_to_string(d.join(promise::LOCK_FILE)).unwrap();
        assert!(lock.contains("== a::max\n") && lock.contains("ensures {"), "{lock}");
        std::fs::write(d.join("src/lib.rt"), CODE.replace("x ≤ result", "⊤")).unwrap();
        ui.run(read);
        ui.until("the change", || BOOK.with_untracked(|b| b.all[0].clauses[0].text.contains('⊤')));
        assert!(ui.text("changed").contains("- x ≤ result") && ui.text("changed").contains("+ ⊤"), "{}", ui.text("changed"));
        assert!(ui.text("promise").contains("it promises nothing"));
        ui.click("receipt");
        assert!(ui.text("receiptCard").contains("1 promise changed since you approved"));
        ui.click("saveReceipt");
        assert!(std::fs::read_to_string(d.join("RECEIPT.md")).unwrap().contains("a::max"));
        ui.click("promise-a::quiet");
        assert!(ui.present("silent") && ui.absent("clause"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_verdict_says_no_more_than_the_attacks_showed() {
        let row = |small, e| (Attack { what: "x".into(), body: "{}".into(), small }, e);
        let of = |proved, rows| verdict(&Trial { about: String::new(), proved: Some(proved), rows }).1;
        assert_eq!(of(true, vec![row(false, None)]), "Attacking…");
        assert_eq!(of(true, vec![row(false, Some(Ended::Fooled)), row(false, Some(Ended::Caught(None)))]), "This promise is weak");
        assert_eq!(of(true, vec![row(false, Some(Ended::Caught(None))), row(true, Some(Ended::Fooled))]), "No simple fake got through");
        assert_eq!(of(false, vec![row(false, Some(Ended::Caught(None)))]), "Not clear yet");
        assert_eq!(of(true, vec![row(false, Some(Ended::Unclear("x".into())))]), "No attack could be tried");
    }
}
