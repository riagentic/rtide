//! The promise desk: what each function promises, to read, attack and
//! approve; the receipt of what is proved; and, if wanted, a local AI's help.
//! Checks and the AI work in the lab, a copy: the project's files change only
//! when the person says so.
use super::center::go_to;
use super::{JOB, refresh, save};
use crate::attack::{self, Attack, Ended};
use crate::highlight::{self, Lang};
use crate::prelude::*;
use crate::promise::{self, Clause, Crate, Lock, Locks, Promise};
use crate::receipt::{self, Built};
use crate::{ai, sys};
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
static TRIALS: Global<BTreeMap<String, Trial>> = Global::new(BTreeMap::new);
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

/// What Rattle itself said, without Bazel's lines.
fn rattles(lines: &[String]) -> String {
    let from = lines.iter().position(|l| l.contains("Running command line")).map_or(0, |i| i + 1);
    lines[from..].join("\n")
}

/// Where a crate's proofs are, in the project.
fn proofs_of(krate: &Crate) -> String {
    if krate.package.is_empty() { "proofs/".into() } else { format!("{}/proofs/", krate.package) }
}

fn attack_it(p: Promise) {
    in_lab(&p.clone(), "Checking the real code first…", move |book, krate| async move {
        let p = book.all.iter().find(|x| x.id == p.id).cloned().unwrap_or(p);
        let text = book.text(&p.path).to_string();
        let all = attack::attacks(&p, &text);
        let n = all.len();
        // The proof files that say something of it: as they are, and without that.
        let folder = proofs_of(&krate);
        let proofs = book.sources.iter().filter(|(f, _)| f.starts_with(&folder) && f.ends_with(".antt"));
        let bare: Vec<(String, String, String)> = proofs.map(|(f, t)| (f.clone(), t.clone(), attack::without_proofs(t, &p))).filter(|(_, with, without)| with != without).collect();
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
            let mut end = attack::judge(ok, &lines, &p);
            if !trial.rows[i].0.small && end != Ended::Fooled && !bare.is_empty() {
                for (path, _, without) in &bare {
                    put(path, without).await?;
                }
                let (ok, lines) = check(&krate).await?;
                end = attack::either(end, attack::judge(ok, &lines, &p));
                for (path, with, _) in &bare {
                    put(path, with).await?;
                }
            }
            trial.rows[i].1 = Some(end);
            shown(&trial);
        }
        Ok(())
    });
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
            let (ok, lines) = check(&krate).await?;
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
        let (ok, lines) = check(&krate).await?;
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
            let (ok, lines) = check(&krate).await?;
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
    fn a_verdict_says_no_more_than_the_attacks_showed() {
        let row = |small, e| (Attack { what: "x".into(), body: "{}".into(), small }, e);
        let of = |proved, rows| verdict(&Trial { about: String::new(), proved: Some(proved), rows }).1;
        assert_eq!(of(true, vec![row(false, None)]), "Attacking…");
        assert_eq!(of(true, vec![row(false, Some(Ended::Fooled)), row(false, Some(Ended::Caught(None)))]), "This promise is weak");
        assert_eq!(of(true, vec![row(false, Some(Ended::Caught(None))), row(true, Some(Ended::Fooled))]), "No simple fake got through");
        assert_eq!(of(false, vec![row(false, Some(Ended::Caught(None)))]), "Not clear yet");
        assert_eq!(of(true, vec![row(false, Some(Ended::Unclear("x".into())))]), "No attack could be tried");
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
