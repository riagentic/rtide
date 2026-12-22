//! The promise desk: what each function promises, to read, attack and
//! approve; the receipt of what is proved; and, if wanted, a local AI's help.
//! Checks and the AI work in the lab, a copy: the project's files change only
//! when the person says so.
use super::center::go_to;
use super::{JOB, refresh, save};
use crate::attack::{self, Attack, Ended, Trial, Verdict, proofs_of};
use crate::book::Book;
use crate::highlight::{self, Lang};
use crate::past::{self, Ground, Kept, Mark, Print};
use crate::prelude::*;
use crate::promise::{self, Clause, Crate, Lock, Locks, Promise};
use crate::receipt::{self, Built};
use crate::suggest::{self, Hints, Line};
use crate::{ai, sys};
use aio::kit::{Alert, Button, EmptyState, Size, Tone, Variant, toast, use_interval};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Changes the AI worked out in the lab, for the person to take or leave.
#[derive(Clone, Debug, PartialEq)]
struct Proposal {
    id: String,
    said: String,
    /// (path in the project, its text now, its text then).
    files: Vec<(String, String, String)>,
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
/// What each function's attacks rest on now.
static GROUND: Global<Ground> = Global::new(Ground::default);
/// The attacks that finished, here or in a terminal.
static KEPT: Global<Kept> = Global::new(Kept::new);
/// The attacks that run, were stopped, or can't be kept.
static TRIALS: Global<Kept> = Global::new(Kept::new);
/// Lines that would stop what got through, each with the print that it was made at.
static HINTS: Global<BTreeMap<String, (u64, Hints)>> = Global::new(BTreeMap::new);
/// The AI's explanations: (what about, its words).
static TOLD: Global<BTreeMap<String, (String, String)>> = Global::new(BTreeMap::new);
static PROPOSED: Global<Option<Proposal>> = Global::new(|| None);
/// What runs in the lab, and for which promise: one thing at a time.
static RUN: Global<Option<(String, String)>> = Global::new(|| None);
static STOP: AtomicBool = AtomicBool::new(false);
static CHECKING: Global<Option<tokio::task::AbortHandle>> = Global::new(|| None);
/// The local AI server's models; `None`: it isn't there.
static MODELS: Global<Option<Vec<String>>> = Global::new(|| None);

/// Reads the project's promises again, off the UI thread.
pub fn read() {
    let Some(root) = untrack(ide).current.clone() else { return BOOK.set(Book::default()) };
    spawn(async move {
        let (r, last) = (root.clone(), GROUND.get_untracked());
        let Ok((book, ground, kept)) = aio::rt().spawn_blocking(move || look(r, last)).await else { return };
        show(&root, &book, &ground, &kept);
    });
}

/// All that is known of a project, as it is on disk.
fn look(root: String, last: Ground) -> (Book, Ground, Kept) {
    let kept = past::kept(&sys::home(), &root);
    let book = Book::read(root);
    let ground = Ground::of(&book, &book.root, last);
    (book, ground, kept)
}

/// Shows what is known of a project, unless the person went to another.
fn show(root: &str, book: &Book, ground: &Ground, kept: &Kept) {
    if untrack(ide).current.as_deref() == Some(root) {
        fresh(&GROUND, ground);
        fresh(&KEPT, kept);
        fresh(&BOOK, book);
    }
}

/// Sets it only if it differs: each change draws the window again.
fn fresh<T: Clone + PartialEq + 'static>(at: &'static Global<T>, new: &T) {
    if at.with_untracked(|old| old != new) {
        at.set(new.clone());
    }
}

/// What is known of a function's attacks. One that a stop cut short counts for nothing.
fn attacked(id: &str) -> Mark {
    GROUND.with(|g| match TRIALS.with(|t| g.mark(id, t)) {
        Mark::Untried => KEPT.with(|k| g.mark(id, k)),
        here => here,
    })
}

/// The promises that nobody attacked as they are now.
fn untried(book: &Book, mark: impl Fn(&str) -> Mark) -> Vec<String> {
    book.all.iter().filter(|p| !p.clauses.is_empty() && mark(&p.id) == Mark::Untried).map(|p| p.id.clone()).collect()
}

/// Another project: nothing here is about it.
pub fn forget() {
    stop();
    PICKED.set(None);
    BUILT.set(None);
    TRIALS.set(Kept::new());
    KEPT.set(Kept::new());
    GROUND.set(Ground::default());
    HINTS.set(BTreeMap::new());
    TOLD.set(BTreeMap::new());
    PROPOSED.set(None);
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

/// Runs `work` on `p` in the lab, stocked with the project.
fn in_lab<F: Future<Output = Result<(), String>> + 'static>(p: &Promise, what: &str, work: impl FnOnce(Book, Crate) -> F + 'static) {
    let id = p.id.clone();
    with_lab(&p.id, what, move |root| async move {
        // As it is on disk now: the editor may just have saved.
        let book = aio::rt().spawn_blocking(move || stock(&root).map(|()| Book::read(root))).await.map_err(|e| e.to_string())??;
        let p = book.all.iter().find(|p| p.id == id).ok_or("That function is gone.")?;
        let krate = promise::crate_of(&p.path, &book.crates).cloned().ok_or("That file is in no crate.")?;
        work(book, krate).await
    });
}

/// Runs `work` on the project, with the lab for it alone; its error shows.
fn with_lab<F: Future<Output = Result<(), String>> + 'static>(id: &str, what: &str, work: impl FnOnce(String) -> F + 'static) {
    if RUN.with_untracked(Option::is_some) {
        return toast("Something is being checked: stop it first.", Tone::Warn);
    }
    if !save() {
        return toast("This file isn't saved yet: choose what to do with it first.", Tone::Warn);
    }
    let root = BOOK.with_untracked(|b| b.root.clone());
    STOP.store(false, Ordering::Relaxed);
    note(id, what.to_string());
    spawn_forever(async move {
        let run = async {
            // To the end of the work: another rtide's checks would mix with these.
            let _held = sys::hold_lab(&sys::lab(&sys::home()))?;
            work(root).await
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
async fn check(krate: &Crate, only: Option<&str>) -> Result<(bool, Vec<String>), String> {
    if STOP.load(Ordering::Relaxed) {
        return Err("Stopped".into());
    }
    let home = sys::home();
    let (mut rx, abort) = sys::spawn_job("bazel".into(), sys::lab_args(krate, only), sys::lab(&home), sys::path_env(&home), None);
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

/// What Rattle itself said, without Bazel's lines.
fn rattles(lines: &[String]) -> String {
    let from = lines.iter().position(|l| l.contains("Running command line")).map_or(0, |i| i + 1);
    lines[from..].join("\n")
}

fn attack_it(p: Promise) {
    with_lab(&p.id.clone(), "Checking the real code first…", move |root| async move {
        let (book, ground, _) = stocked(root).await?;
        one(&book, ground.print(&p.id)?, &p.id, "").await
    });
}

/// Attacks each promise that nobody attacked as it is now.
fn attack_all() {
    with_lab("All promises", "Checking the real code first…", |root| async move {
        let mut tried = BTreeSet::new();
        let mut failed = vec![];
        loop {
            // Again for each: the person may go on writing.
            let (book, ground, kept) = stocked(root.clone()).await?;
            let left: Vec<String> = untried(&book, |id| ground.mark(id, &kept)).into_iter().filter(|id| !tried.contains(id)).collect();
            let Some(id) = left.first() else { break };
            let after = if left.len() > 1 { format!(" · {} more after it", left.len() - 1) } else { String::new() };
            note(id, format!("Checking the real code first…{after}"));
            if let Err(e) = one(&book, ground.print(id)?, id, &after).await {
                if STOP.load(Ordering::Relaxed) {
                    return Err(e);
                }
                failed.push(format!("{id}: {e}"));
            }
            tried.insert(id.clone());
        }
        match &failed[..] {
            [] => Ok(()),
            [e] => Err(format!("Not attacked: {e}")),
            [e, more @ ..] => Err(format!("Not attacked: {e} And {} more.", more.len())),
        }
    });
}

/// The lab made the project's double, and what is known of that.
async fn stocked(root: String) -> Result<(Book, Ground, Kept), String> {
    let (r, last) = (root.clone(), GROUND.get_untracked());
    let (book, ground, kept) = aio::rt().spawn_blocking(move || stock(&r).map(|()| look(r, last))).await.map_err(|e| e.to_string())??;
    show(&root, &book, &ground, &kept);
    Ok((book, ground, kept))
}

/// Attacks one promise and keeps how that went. `after`: said beside each step.
async fn one(book: &Book, print: Print, id: &str, after: &str) -> Result<(), String> {
    let p = book.all.iter().find(|p| p.id == id).ok_or("That function is gone.")?;
    let krate = promise::crate_of(&p.path, &book.crates).ok_or("That file is in no crate.")?;
    let shown = |t: &Trial| {
        TRIALS.update(|all| _ = all.insert(p.id.clone(), (print.is, t.clone())));
        if let Some(i) = t.rows.iter().position(|(_, e)| e.is_none()) {
            note(&p.id, format!("Attack {} of {}{after}", i + 1, t.rows.len()));
        }
    };
    let trial = attack::attack(p, krate, &book.sources, async |files, only| tried(book, krate, files, only).await, shown).await?;
    if print.lasts {
        match past::keep(&sys::home(), &book.root, book, id, print, &trial) {
            Ok(all) => {
                fresh(&KEPT, &all);
                TRIALS.update(|t| _ = t.remove(id));
            }
            Err(e) => toast(format!("Couldn't keep this result: {e}"), Tone::Warn),
        }
    }
    Ok(())
}

/// Checks the lab with these files changed.
async fn tried(book: &Book, krate: &Crate, files: Vec<(String, String)>, only: Option<String>) -> Result<(bool, Vec<String>), String> {
    let sources = book.sources.clone();
    aio::rt().spawn_blocking(move || sys::set_lab(&sys::lab(&sys::home()), &sources, &files)).await.map_err(|e| e.to_string())??;
    check(krate, only.as_deref()).await
}

/// Looks for lines that stop what got through.
fn suggest_it(id: String) {
    // While something runs, the card shows only what this window tried.
    if let Some(t) = KEPT.with_untracked(|k| k.get(&id).cloned()) {
        TRIALS.update(|all| _ = all.insert(id.clone(), t));
    }
    with_lab(&id.clone(), "Looking for lines…", move |root| async move {
        let (book, ground, kept) = stocked(root).await?;
        let print = ground.print(&id)?;
        let trial = past::fresh(&kept, &id, print).cloned().or_else(|| TRIALS.with_untracked(|t| past::fresh(t, &id, print).cloned()));
        let trial = trial.ok_or("The code changed since: try to fool it again first.")?;
        let p = book.all.iter().find(|p| p.id == id).ok_or("That function is gone.")?;
        let krate = promise::crate_of(&p.path, &book.crates).ok_or("That file is in no crate.")?;
        let shown = |i: usize, of: usize| note(&id, format!("Looking for lines: check {} of {of}", i + 1));
        let hints = suggest::suggest(p, krate, &book.sources, &trial, async |files, only| tried(&book, krate, files, only).await, shown).await?;
        HINTS.update(|h| _ = h.insert(id.clone(), (print.is, hints)));
        Ok(())
    });
}

/// Puts lines in the contract of `p`, in the project.
fn add_lines(p: &Promise, lines: &[&Line]) {
    let old = BOOK.with_untracked(|b| b.text(&p.path).to_string());
    let new = suggest::with_lines(&old, p, lines);
    take(&Proposal { id: p.id.clone(), said: String::new(), files: vec![(p.path.clone(), old, new)] });
}

/// Asks the local AI, off the UI thread.
async fn ask(talk: Vec<ai::Turn>, id: &str, what: &str) -> Result<String, String> {
    let model = untrack(ide).ai_model.clone().unwrap_or_else(|| ai::MODEL.into());
    note(id, format!("{what}: waiting for the model…"));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let asked = aio::rt().spawn_blocking(move || ai::ask(ai::URL, &model, &talk, &STOP, |thought, said| _ = tx.send((thought, said))));
    let mut last = 0;
    while let Some((thought, said)) = rx.recv().await {
        // Now and then: each note draws the bar again.
        if thought + said >= last + 200 {
            last = thought + said;
            note(id, if said == 0 { format!("{what}: the model is thinking ({thought} characters)") } else { format!("{what}: the model answers ({said} characters)") });
        }
    }
    asked.await.map_err(|e| e.to_string())?
}

fn explain_it(p: Promise) {
    if RUN.with_untracked(Option::is_some) {
        return toast("Something is being checked: stop it first.", Tone::Warn);
    }
    STOP.store(false, Ordering::Relaxed);
    let (about, body) = BOOK.with_untracked(|b| (b.about(&p), b.body(&p).to_string()));
    note(&p.id, "Explaining".into());
    spawn_forever(async move {
        match ask(ai::explain(&p, &body), &p.id, "Explaining").await {
            Ok(t) => TOLD.update(|all| _ = all.insert(p.id.clone(), (about, t))),
            Err(e) if !STOP.load(Ordering::Relaxed) => toast(e, Tone::Warn),
            Err(_) => {}
        }
        RUN.set(None);
    });
}

/// The guide the AI gets: Rattle's own.
fn skill() -> String {
    sys::skill(&super::rattle_home())
}

fn draft_it(p: Promise, wish: String) {
    PROPOSED.set(None);
    in_lab(&p.clone(), "Drafting", move |book, krate| async move {
        let text = book.text(&p.path).to_string();
        let mut talk = ai::draft(&p, book.body(&p), &wish, &skill());
        for _ in 0..3 {
            let answer = ask(talk.clone(), &p.id, "Drafting").await?;
            talk.push(("assistant", answer.clone()));
            let next = match ai::clauses(&answer) {
                Ok(c) => promise::with_clauses(&text, &p, &c),
                Err(e) => {
                    talk.push(ai::again(&e));
                    continue;
                }
            };
            // It may say what `p` promises, and nothing else.
            let after = promise::promises(&[(p.path.clone(), next.clone())], &book.crates);
            let before = promise::promises(&[(p.path.clone(), text.clone())], &book.crates);
            let others = |all: &[Promise]| all.iter().filter(|x| x.id != p.id).cloned().collect::<Vec<_>>();
            if let Err(e) = promise::same_promises(&others(&before), &others(&after)) {
                talk.push(ai::again(&e));
                continue;
            }
            note(&p.id, "Rattle reads the draft…".into());
            put(&p.path, &next).await?;
            let (ok, lines) = check(&krate, None).await?;
            let new = after.iter().find(|x| x.id == p.id).unwrap_or(&p);
            let said = match attack::judge(ok, &lines, new) {
                Ended::Unclear(_) => {
                    talk.push(ai::again(&rattles(&lines)));
                    continue;
                }
                Ended::Fooled => "Rattle proves that the code keeps it.",
                Ended::Caught(_) => "Rattle can read it, but has no proof that the code keeps it yet.",
            };
            PROPOSED.set(Some(Proposal { id: p.id.clone(), said: said.into(), files: vec![(p.path.clone(), text, next)] }));
            return Ok(());
        }
        Err("The model wrote no contract that Rattle can read. Say it another way, or pick another model.".into())
    });
}

/// The files an answer makes of the project: `p`'s body and its crate's
/// proofs, or why it may not.
fn answered(book: &Book, krate: &Crate, p: &Promise, answer: &str) -> Result<Vec<(String, String, String)>, String> {
    let mut files: Vec<(String, String, String)> = vec![];
    for (name, text) in ai::parts(answer) {
        let path = match name.as_str() {
            "BODY" => p.path.clone(),
            f if f.starts_with("proofs/") && f.ends_with(".antt") && !f.contains("..") => {
                if krate.package.is_empty() { f.to_string() } else { format!("{}/{f}", krate.package) }
            }
            f => return Err(format!("{f} is not yours to change: only BODY and files in proofs/.")),
        };
        let old = book.text(&path).to_string();
        let new = if name == "BODY" { attack::with_body(&old, p, text.trim()) } else { text };
        files.retain(|(f, ..)| *f != path);
        if new != old {
            files.push((path, old, new));
        }
    }
    if files.is_empty() {
        return Err("The answer changes nothing. Give === BODY or === proofs/Lib.antt.".into());
    }
    let mut sources = book.sources.clone();
    for (path, _, new) in &files {
        match sources.iter_mut().find(|(f, _)| f == path) {
            Some((_, t)) => t.clone_from(new),
            None => sources.push((path.clone(), new.clone())),
        }
    }
    let after = promise::promises(&sources, &book.crates);
    promise::same_promises(&book.all, &after)?;
    // One block and nothing after it: a constant or a type slipped in behind is no body.
    if let Some((_, _, new)) = files.iter().find(|(f, ..)| *f == p.path) {
        let body = after.iter().find(|x| x.id == p.id).and_then(|x| new.get(x.body.0..x.body.1)).unwrap_or("");
        if attack::with_body(book.text(&p.path), p, body) != *new {
            return Err("BODY must be the function's one { block } and nothing more.".into());
        }
    }
    Ok(files)
}

fn write_it(p: Promise) {
    PROPOSED.set(None);
    in_lab(&p.clone(), "Checking the code as it is…", move |book, krate| async move {
        let (ok, lines) = check(&krate, None).await?;
        if attack::judge(ok, &lines, &p) == Ended::Fooled {
            return Err("Rattle proves already that the code keeps this promise.".into());
        }
        // Goals open elsewhere stay as they are; no new ones may come.
        let before: Vec<String> = attack::faults(&lines).into_iter().map(|f| f.what).collect();
        let folder = proofs_of(&krate);
        let proofs: Vec<(String, String)> = book.sources.iter().filter(|(f, _)| f.starts_with(&folder)).map(|(f, t)| (f[folder.len() - "proofs/".len()..].to_string(), t.clone())).collect();
        let mut talk = ai::write(&p, book.text(&p.path), &proofs, &rattles(&lines), &skill());
        for n in 1..=ai::TRIES {
            let what = format!("Try {n} of {}", ai::TRIES);
            let answer = ask(talk.clone(), &p.id, &what).await?;
            talk.push(("assistant", answer.clone()));
            let files = match answered(&book, &krate, &p, &answer) {
                Ok(f) => f,
                Err(e) => {
                    talk.push(ai::again(&e));
                    continue;
                }
            };
            note(&p.id, format!("{what}: Rattle checks it…"));
            let root = book.root.clone();
            aio::rt().spawn_blocking(move || stock(&root)).await.map_err(|e| e.to_string())??;
            for (path, _, new) in &files {
                put(path, new).await?;
            }
            let (ok, lines) = check(&krate, None).await?;
            let new = attack::faults(&lines).into_iter().any(|f| !before.contains(&f.what));
            if attack::judge(ok, &lines, &p) == Ended::Fooled && !new {
                let code = if files.iter().any(|(f, ..)| *f == p.path) { "It changes the code: read that part." } else { "The code stays as it is: only proofs change." };
                PROPOSED.set(Some(Proposal { id: p.id.clone(), said: format!("Rattle proves that this keeps the promise (try {n}). {code}"), files }));
                return Ok(());
            }
            talk.push(ai::again(&rattles(&lines)));
        }
        Err(format!("No proof after {} tries. The project is as it was.", ai::TRIES))
    });
}

/// Puts a proposal in the project, if its files are still what it was made from.
fn take(p: &Proposal) {
    let root = BOOK.with_untracked(|b| b.root.clone());
    if !save() {
        return toast("This file isn't saved yet: choose what to do with it first.", Tone::Warn);
    }
    if p.files.iter().any(|(f, old, _)| sys::read_opt(&format!("{root}/{f}")).unwrap_or_default() != *old) {
        return toast("The files changed since: ask again.", Tone::Warn);
    }
    for (f, _, new) in &p.files {
        let full = format!("{root}/{f}");
        let made = full.rsplit_once('/').map_or(Ok(()), |(d, _)| std::fs::create_dir_all(d).map_err(|e| e.to_string()));
        if let Err(e) = made.and_then(|()| sys::write_text(&full, new)) {
            return toast(format!("Couldn't write {f}: {e}"), Tone::Error);
        }
    }
    PROPOSED.set(None);
    refresh();
    read();
    toast("It is in the project.", Tone::Success);
}

fn look_for_ai() {
    if untrack(ide).ai_off {
        return MODELS.set(None);
    }
    spawn(async {
        let got = aio::rt().spawn_blocking(|| ai::models(ai::URL)).await.ok().flatten();
        if MODELS.with_untracked(|m| *m != got) {
            MODELS.set(got);
        }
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
    once(look_for_ai);
    // Another program may write the code: the desk shows what is on disk.
    use_interval(Duration::from_secs(3), true, read);
    use_interval(Duration::from_secs(20), true, look_for_ai);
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
                .map(|p| (p.id.clone(), mark(p, &b.locks), word(attacked(&p.id), !p.clauses.is_empty())))
                .collect::<Vec<_>>()
        })
    });
    let counts = memo(|| BOOK.with(|b| [b.all.len(), b.all.iter().filter(|p| !settled(p, &b.locks)).count(), b.all.iter().filter(|p| !p.says_result()).count()]));
    let left = memo(|| BOOK.with(|b| untried(b, attacked).len()));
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
                Button { "data-t": "attackAll", size: Size::Sm, variant: Variant::Ghost, disabled: left.get() == 0 || RUN.with(Option::is_some),
                    title: "Gives each function wrong bodies and sees which ones Rattle still accepts. Takes long; stop it when you like, and go on later",
                    onclick: |_| attack_all(), if left.get() == 0 { "⚔ Nothing left to attack" } else { "⚔ Attack the {left} not tried" } }
                ul { class: "tree",
                    for (id, m, w) in rows.get() {
                        PromiseRow { key: "{id}", id, mark: m, word: w }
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

/// How a promise's attacks went, in the list: a word, its color, and in words.
fn word(m: Mark, promises: bool) -> (&'static str, &'static str, &'static str) {
    match m {
        Mark::Weak => ("weak", "bad", "wrong code gets past it"),
        Mark::Held => ("held", "ok", "no simple fake got past it"),
        Mark::Unclear => ("unclear", "warn", "attacked, with no clear answer"),
        _ if !promises => ("", "", ""),
        Mark::Untried => ("not tried", "", "nobody attacked it as it is now"),
        Mark::Barred => ("can't try", "", "rtide can't attack it"),
    }
}

#[component]
fn PromiseRow(id: String, mark: (&'static str, &'static str, &'static str), word: (&'static str, &'static str, &'static str)) -> View {
    let name = id.split_once("::").map_or(id.as_str(), |(_, n)| n).to_string();
    let (pick, this) = (id.clone(), id.clone());
    let on = memo(move || !RECEIPT.get() && PICKED.with(|p| p.as_deref() == Some(this.as_str())));
    rsx! {
        li {
            button { class: if on.get() { "node active" } else { "node" }, title: if word.2.is_empty() { format!("{id}: {}", mark.2) } else { format!("{id}: {}; {}", mark.2, word.2) }, "data-t": "promise-{id}",
                onclick: move |_| { RECEIPT.set(false); PICKED.set(Some(pick.clone())); },
                span { class: "chev mark {mark.1}", role: "img", "aria-label": mark.2, "{mark.0}" }
                span { class: "name grow", "{name}" }
                if !word.0.is_empty() { span { class: "word {word.1}", "{word.0}" } }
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
    let barred = {
        let id = p.id.clone();
        memo(move || GROUND.with(|g| g.print(&id).err()))
    };
    // Before the person approves: afterwards it would only nag.
    let warning = {
        let (id, promises) = (p.id.clone(), !p.clauses.is_empty());
        memo(move || match attacked(&id) {
            _ if lock.get() == Lock::Approved || !promises => None,
            Mark::Weak => Some("Wrong code gets past this promise: see below before you approve it."),
            Mark::Untried => Some("Nobody has tried to fool this promise as it is now."),
            _ => None,
        })
    };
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
            if let Some(w) = warning.get() { p { class: "caution", "data-t": "caution", "⚠ {w}" } }
            div { class: "row",
                if lock.get() == Lock::Approved {
                        span { class: "approved", "data-t": "approved", "✓ You approved this" }
                        Button { "data-t": "unapprove", size: Size::Sm, variant: Variant::Ghost, onclick: move |_| set_lock(&no, false), "Take it back" }
                } else {
                        Button { "data-t": "approve", variant: Variant::Primary, title: "Kept in promises.lock. Any later change to it shows.", onclick: move |_| set_lock(&yes, true),
                            if lock.get() == Lock::Changed { "Approve it as it is now" } else { "Approve this promise" } }
                }
                Button { "data-t": "attack", variant: Variant::Ghost, disabled: busy.get() || barred.get().is_some(),
                    title: match barred.get() { None => "Gives the function wrong bodies and sees which ones Rattle still accepts".into(), Some(why) => format!("Can't be attacked: {why}") },
                    onclick: move |_| attack_it(tried.clone()), "⚔ Try to fool it" }
            }
            Attacks { p: p.clone() }
            Helper { p }
        }
    }
}

#[component]
fn ClauseText(text: String) -> View {
    let lines = highlight::spans(&text, Lang::Antt).into_iter().enumerate();
    let runs = lines.flat_map(|(i, runs)| (i > 0).then(|| (Default::default(), "\n".into())).into_iter().chain(runs));
    rsx! {
        for (i, (class, t)) in runs.enumerate() { span { key: "{i}", class: "{class}", "{t}" } }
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
    let id = p.id.clone();
    let (this, ask) = (p.clone(), p.id.clone());
    let runs = memo(move || RUN.with(|r| r.as_ref().is_some_and(|r| r.0 == id)));
    let trial = memo(move || {
        let print = GROUND.with(|g| g.print(&p.id).ok())?;
        let of = |k: &Kept| past::fresh(k, &p.id, print).cloned();
        // A finished one says more than one that was stopped.
        if runs.get() { TRIALS.with(of) } else { KEPT.with(of).or_else(|| TRIALS.with(of)) }
    });
    let said = memo(move || {
        let (v, title, text) = attack::verdict(&trial.get()?);
        Some(if v == Verdict::Attacking && !runs.get() { (v, "Stopped", "Not all wrong versions were tried: this counts as not tried.".into()) } else { (v, title, text) })
    });
    rsx! {
        if let Some(t) = trial.get() {
            section { class: "attacks", "data-t": "attacks",
                if let Some((v, title, text)) = said.get() {
                    Alert { "data-t": "attackVerdict", tone: match v { Verdict::Weak => Tone::Warn, Verdict::Held => Tone::Success, _ => Tone::Info }, title: rsx! { "{title}" }, "{text}" }
                }
                ul {
                    for (i, (a, e)) in t.rows.iter().cloned().enumerate() {
                        AttackRow { key: "{i}.{e.is_some()}", a, e }
                    }
                }
                if t.proved == Some(true) && t.rows.iter().all(|(_, e)| e.is_some()) && t.rows.iter().any(|(_, e)| *e == Some(Ended::Fooled)) {
                    Suggested { p: this.clone(), ask: ask.clone() }
                }
            }
        }
    }
}

/// Lines to add to a promise that let something through.
#[component]
fn Suggested(p: Promise, ask: String) -> View {
    let hints = {
        let id = p.id.clone();
        memo(move || {
            let print = GROUND.with(|g| g.print(&id).ok())?;
            HINTS.with(|h| h.get(&id).filter(|(at, _)| *at == print.is).map(|(_, h)| h.clone()))
        })
    };
    let busy = memo(|| RUN.with(Option::is_some));
    rsx! {
        if let Some(h) = hints.get() {
            div { class: "proposal", "data-t": "hints",
                if h.all.is_empty() {
                    p { "No simple line stops them. rtide knows only plain ones, such as \"the result is at least x\"." }
                } else {
                    strong { "Your code keeps these lines, and each stops something that got through" }
                    p { class: "caution", "Add one only if you mean it: a mistake in the code would be promised too." }
                    for (i, x) in h.all.iter().cloned().enumerate() {
                        div { key: "{i}", class: "hint", "data-t": "hint",
                            div { class: "grow",
                                code { class: "clause", ClauseText { text: x.line.text.clone() } }
                                p { class: "read", {promise::plain(&x.line.text)} }
                                p { class: "muted small", {format!("Stops {} of {}: {}", x.stops.len(), h.of, x.stops.join("; "))} }
                            }
                            Button { "data-t": "addLine{i}", size: Size::Sm, disabled: busy.get(), onclick: { let p = p.clone(); move |_| add_lines(&p, &[&x.line]) }, "Add" }
                        }
                    }
                    if h.cover > 1 {
                        div { class: "row",
                            Button { "data-t": "addLines", variant: Variant::Primary, disabled: busy.get(), title: "Together they stop all that any of these lines stops",
                                onclick: { let (p, h) = (p.clone(), h.clone()); move |_| add_lines(&p, &h.all[..h.cover].iter().map(|x| &x.line).collect::<Vec<_>>()) }, "Add the first {h.cover}" }
                        }
                    }
                    if !h.left.is_empty() { p { class: "muted small", {format!("No simple line stops: {}", h.left.join("; "))} } }
                }
            }
        } else {
            Button { "data-t": "suggest", variant: Variant::Ghost, disabled: busy.get(), title: "Tries simple lines that your code keeps and that stop what got through. No AI; it changes nothing", onclick: move |_| suggest_it(ask.clone()), "💡 Suggest a line" }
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

/// The local AI's help with a promise: nothing here is needed.
#[component]
fn Helper(p: Promise) -> View {
    let off = part(|c| &c.ai_off);
    let model = part(|c| &c.ai_model);
    let wish = signal(String::new);
    let busy = memo(|| RUN.with(Option::is_some));
    let told = {
        let p = p.clone();
        memo(move || {
            let about = BOOK.with(|b| b.about(&p));
            TOLD.with(|t| t.get(&p.id).filter(|t| t.0 == about).map(|t| t.1.clone()))
        })
    };
    let id = p.id.clone();
    let proposed = memo(move || PROPOSED.get().filter(|x| x.id == id));
    let (say, make, code) = (p.clone(), p.clone(), p.clone());
    let has_body = p.body != (0, 0);
    let has_contract = !p.clauses.is_empty();
    rsx! {
        section { class: "helper", "data-t": "helper",
            header {
                h3 { "Local AI" }
                if !off.get() && let Some(all) = MODELS.get() {
                    select { "data-t": "model", "aria-label": "Model", onchange: move |e| _ = act!(set_ai(true, Some(e.value()).filter(|m| m != ai::MODEL))),
                        for m in all {
                            option { key: "{m}", value: "{m}", selected: model.with(|x| x.as_deref().unwrap_or(ai::MODEL) == m), if m == ai::MODEL { "the server's pick for code" } else { "{m}" } }
                        }
                    }
                }
                span { class: "grow" }
                Button { "data-t": "aiSwitch", size: Size::Sm, variant: Variant::Ghost,
                    onclick: move |_| { let on = off.get_untracked(); _ = act!(set_ai(on, model.get_untracked())); look_for_ai(); },
                    if off.get() { "Turn on" } else { "Turn off" } }
            }
            if off.get() {
                p { class: "muted small", "Off. Everything above works without it." }
            } else if MODELS.with(Option::is_none) {
                p { class: "muted small", "data-t": "noAi", "No local AI server is running on this machine. Everything above works without it." }
            } else {
                div { class: "row",
                    if has_contract { Button { "data-t": "explain", variant: Variant::Ghost, disabled: busy.get(), onclick: move |_| explain_it(say.clone()), "Explain it" } }
                    if has_contract && has_body { Button { "data-t": "write", variant: Variant::Ghost, disabled: busy.get(), title: "In a copy: it may change this body and proofs/, never a contract", onclick: move |_| write_it(code.clone()), "Make the code keep it" } }
                }
                if let Some(t) = told.get() {
                    p { class: "told", "data-t": "told", "{t}" }
                    p { class: "muted small", "A model wrote this and may be wrong: the clauses count." }
                }
                if has_body {
                    div { class: "wish",
                        input { class: "query grow", "data-t": "wish", "aria-label": "What it should promise", placeholder: "What should it promise? In your own words", value: wish.get(), oninput: move |e| wish.set(e.value()) }
                        Button { "data-t": "draft", variant: Variant::Ghost, disabled: busy.get() || wish.with(|w| w.trim().is_empty()), onclick: move |_| draft_it(make.clone(), wish.get_untracked()), "Draft it" }
                    }
                }
                if let Some(x) = proposed.get() {
                    div { class: "proposal", "data-t": "proposal",
                        strong { "{x.said}" }
                        for (f, old, new) in x.files.iter().cloned() {
                            div { key: "{f}", p { class: "muted small", "{f}" } Diff { lines: promise::near(&promise::diff(&old, &new)) } }
                        }
                        div { class: "row",
                            Button { "data-t": "take", variant: Variant::Primary, onclick: move |_| take(&x), "Put it in the project" }
                            Button { "data-t": "drop", variant: Variant::Ghost, onclick: |_| PROPOSED.set(None), "Drop it" }
                        }
                    }
                }
            }
        }
    }
}

fn receipt_now() -> Vec<receipt::Line> {
    BUILT.with(|built| {
        BOOK.with(|b| {
            let marks = b.all.iter().map(|p| (p.id.clone(), attacked(&p.id))).collect();
            receipt::receipt(&b.all, &b.crates, &b.locks, built.as_ref(), b.digest, &b.axioms, &marks)
        })
    })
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
    fn how_attacks_went_shows_until_the_code_changes() {
        let (d, root) = project("marks");
        let mut ui = TestUi::new(App);
        ui.run(move || _ = act!(add_project(root)));
        ui.until("the promises", || BOOK.with_untracked(|b| b.all.len() == 2));
        ui.click("showDesk");
        assert!(ui.text("promise-a::max").contains("not tried"), "{}", ui.text("promise-a::max"));
        assert!(!ui.text("promise-a::quiet").contains("tr"), "it promises nothing");
        assert!(ui.text("attackAll").contains("the 1 not"));
        ui.click("promise-a::max");
        assert!(ui.text("caution").contains("Nobody"));
        let tried = |e: Option<Ended>| {
            let print = GROUND.with_untracked(|g| g.print("a::max")).unwrap().is;
            let row = (Attack { what: "always gives 255".into(), body: "{ 255 }".into(), small: false }, e);
            TRIALS.set([("a::max".to_string(), (print, Trial { proved: Some(true), rows: vec![row] }))].into());
        };
        ui.run(move || tried(None));
        assert!(ui.text("attackVerdict").contains("Stopped") && ui.text("promise-a::max").contains("not tried"), "one cut short counts for nothing");
        ui.run(move || tried(Some(Ended::Fooled)));
        assert!(ui.text("promise-a::max").contains("weak") && ui.text("caution").contains("Wrong code"));
        assert!(ui.text("attackAll").contains("Nothing left"));
        ui.click("receipt");
        assert!(ui.text("receiptCard").contains("1 promise too weak"));
        ui.click("promise-a::max");
        ui.click("approve");
        assert!(ui.absent("caution") && ui.present("attackVerdict") && ui.present("suggest"));
        std::fs::write(d.join("src/lib.rt"), CODE.replace("{ y } else", "{ y + 0 } else")).unwrap();
        ui.run(read);
        ui.until("the change", || attacked("a::max") == Mark::Untried);
        assert!(ui.absent("attackVerdict") && ui.text("promise-a::max").contains("not tried"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_suggested_line_goes_in_the_code_when_asked() {
        let (d, root) = project("hint");
        let mut ui = TestUi::new(App);
        ui.run(move || _ = act!(add_project(root)));
        ui.until("the promises", || BOOK.with_untracked(|b| b.all.len() == 2));
        ui.click("showDesk");
        ui.click("promise-a::max");
        ui.run(|| {
            let print = GROUND.with_untracked(|g| g.print("a::max")).unwrap().is;
            let row = (Attack { what: "always gives 255".into(), body: "{ 255 }".into(), small: false }, Some(Ended::Fooled));
            TRIALS.set([("a::max".to_string(), (print, Trial { proved: Some(true), rows: vec![row] }))].into());
            let (p, k, s) = BOOK.with_untracked(|b| (b.all[0].clone(), b.crates[0].clone(), b.sources.clone()));
            let line = suggest::lines(&p, &k, &s).into_iter().find(|l| l.text == "x ≤ y → result ≡ y").unwrap();
            let all = vec![suggest::Hint { line, stops: vec!["always gives 255".into()] }];
            HINTS.set([("a::max".to_string(), (print, Hints { all, cover: 1, of: 1, left: vec![] }))].into());
        });
        assert!(ui.text("hint").contains("Stops 1 of 1: always gives 255") && ui.absent("addLines"), "{}", ui.text("hint"));
        ui.click("addLine0");
        let now = std::fs::read_to_string(d.join("src/lib.rt")).unwrap();
        assert_eq!(now, CODE.replace("result }\n{", "result }\n    ensures when { x ≤ y → result ≡ y }\n{"));
        ui.until("the new line", || BOOK.with_untracked(|b| b.all[0].clauses.len() == 2));
        assert!(ui.absent("hints") && ui.text("promise-a::max").contains("not tried"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn an_answer_may_change_the_body_and_proofs_alone() {
        let (d, root) = project("answer");
        let b = Book::read(root);
        let (p, k) = (b.all[0].clone(), b.crates[0].clone());
        let got = answered(&b, &k, &p, "=== BODY\n{ y }\n=== proofs/Lib.antt\nfrom a use b\n").unwrap();
        assert_eq!(got.iter().map(|(f, ..)| f.as_str()).collect::<Vec<_>>(), ["src/lib.rt", "proofs/Lib.antt"]);
        assert!(got[0].2.contains("ensures { x ≤ result }\n{ y }\nfn quiet"));
        let no = |a: &str| answered(&b, &k, &p, a).unwrap_err();
        assert!(no("=== specs/Lib.antt\nx\n").contains("not yours"));
        assert!(no("=== proofs/../src/lib.antt\nx\n").contains("not yours"));
        assert!(no("=== BODY\n{ y }\nfn more() {}\n").contains("added"));
        assert!(no("=== BODY\n{ y }\nconst X: u8 = 1;\n").contains("one { block }"));
        assert!(no("=== BODY\nensures { ⊤ } { y }\n").contains("contract"));
        assert!(no("I give up").contains("changes nothing"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_proposal_goes_in_only_where_it_was_made_for() {
        let (d, root) = project("take");
        let mut ui = TestUi::new(App);
        let r = root.clone();
        ui.run(move || _ = act!(add_project(r)));
        ui.until("the promises", || BOOK.with_untracked(|b| b.all.len() == 2));
        let made = Proposal { id: "a::max".into(), said: "ok".into(), files: vec![("src/lib.rt".into(), CODE.into(), CODE.replace("{ y } else", "{ x } else")), ("proofs/Lib.antt".into(), String::new(), "new\n".into())] };
        std::fs::write(d.join("src/lib.rt"), "mine").unwrap();
        let m = made.clone();
        ui.run(move || take(&m));
        assert_eq!(std::fs::read_to_string(d.join("src/lib.rt")).unwrap(), "mine", "the person's edit stays");
        assert!(!d.join("proofs").exists());
        std::fs::write(d.join("src/lib.rt"), CODE).unwrap();
        ui.run(move || take(&made));
        assert!(std::fs::read_to_string(d.join("src/lib.rt")).unwrap().contains("{ x } else"));
        assert_eq!(std::fs::read_to_string(d.join("proofs/Lib.antt")).unwrap(), "new\n");
        std::fs::remove_dir_all(d).unwrap();
    }
}
