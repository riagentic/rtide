//! The window: three columns and a status bar, and the session's globals
//! with the few actions every part shares (save, run a job, scan).
use crate::doctor::{self, Facts};
use crate::prelude::*;
use crate::project::{self, Action, Kind, Target};
use crate::layout::{self, Edge};
use crate::{Compiler, Right, Theme, sys};
use aio::kit::{Button, Field, GlobalKeys, Input, Modal, ToastHost, Tone, Variant, toast, use_interval, use_key_claim};
use crate::symbols::{self, Test};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

mod buffer;
mod center;
mod desk;
mod goto;
mod left;
mod right;

use crate::edit::{self, Problem};
use buffer::{BUF, Buffer, load, save};

/// The job the buttons started: one at a time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub label: String,
    /// The folder it runs in: its output's relative paths start there.
    pub cwd: String,
    pub running: bool,
    /// Its lines, with whether each came on stderr.
    pub lines: Vec<(String, bool)>,
    /// Lines dropped from the front (past MAX_LINES): a line's key is its
    /// number since the start, so a trim redraws none of the rest.
    pub dropped: usize,
    /// How it ended, and whether well.
    pub outcome: Option<(String, bool)>,
    pub secs: f64,
}

/// The open project as read from disk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proj {
    pub root: String,
    pub entries: Vec<(String, bool)>,
    pub targets: Vec<Target>,
    pub user_bazelrc: Option<String>,
    pub module: String,
}

/// Output lines kept: older ones go.
const MAX_LINES: usize = 5000;

pub static JOB: Global<Job> = Global::new(Job::default);
/// What the last job on the project found wrong, its paths full.
pub static PROBLEMS: Global<Vec<Problem>> = Global::new(Vec::new);
static STOP: Global<Option<tokio::task::AbortHandle>> = Global::new(|| None);
/// The project's tests, and how each last ended (`None`: passed, else why not).
pub static TESTS: Global<Vec<Test>> = Global::new(Vec::new);
pub static ENDED: Global<BTreeMap<String, Option<String>>> = Global::new(BTreeMap::new);
/// Where the running program's input goes, while it takes any.
pub static INPUT: Global<Option<tokio::sync::mpsc::UnboundedSender<Option<String>>>> = Global::new(|| None);
pub static FACTS: Global<Option<Facts>> = Global::new(|| None);
pub static SCANNING: Global<bool> = Global::new(|| false);
pub static PROJ: Global<Proj> = Global::new(Proj::default);
pub static NEW_PROJECT: Global<bool> = Global::new(|| false);
pub static ABOUT: Global<bool> = Global::new(|| false);
/// A panel drag in progress: the edge, where the pointer started, and the
/// sizes then; and the sizes it has reached, shown live, kept at its end.
pub static DRAG: Global<Option<(Edge, f64, [u32; 3])>> = Global::new(|| None);
pub static LIVE: Global<Option<[u32; 3]>> = Global::new(|| None);

/// The panel sizes: a drag's live ones, else the kept ones.
pub fn panels() -> [u32; 3] {
    LIVE.get().unwrap_or_else(|| {
        let c = ide();
        [layout::size(c.left_px, Edge::Left), layout::size(c.right_px, Edge::Right), layout::size(c.output_px, Edge::Output)]
    })
}

/// A handle's pointerdown: starts its drag.
pub fn start_drag(edge: Edge, at: f64) {
    DRAG.set(Some((edge, at, untrack(panels))));
}

fn drag_to(e: &PointerEvent) {
    let Some((edge, from, start)) = DRAG.get_untracked() else { return };
    if !e.held_buttons().contains(MouseButton::Primary) {
        return end_drag();
    }
    let p = e.client_coordinates();
    let now = if edge == Edge::Output { p.y } else { p.x };
    let mut s = start;
    s[edge as usize] = layout::dragged(edge, start[edge as usize], from, now);
    LIVE.set(Some(s));
}

fn end_drag() {
    if DRAG.get_untracked().is_some() {
        DRAG.set(None);
        if let Some([l, r, o]) = LIVE.get_untracked() {
            _ = act!(set_panels(l, r, o));
        }
        LIVE.set(None);
    }
}

/// The checkout in use: as probed, else as configured.
pub fn rattle_home() -> String {
    FACTS.with_untracked(|f| f.as_ref().map(|f| f.rattle.clone())).unwrap_or_else(|| sys::rattle_home(&sys::home(), untrack(ide).rattle_home.as_deref()))
}

/// Probes the machine again, off the UI thread.
pub fn scan() {
    if SCANNING.get_untracked() {
        return;
    }
    SCANNING.set(true);
    let chosen = untrack(ide).rattle_home.clone();
    let prebuilt = untrack(ide).compiler == Compiler::Prebuilt;
    spawn_forever(async move {
        let probed = aio::rt().spawn_blocking(move || sys::probe(&sys::home(), chosen.as_deref(), prebuilt)).await;
        if let Ok(f) = probed {
            FACTS.set(Some(f));
        }
        SCANNING.set(false);
    });
}

/// Reads the open project again: its files, targets and Rattle link.
pub fn refresh() {
    let Some(root) = untrack(ide).current.clone() else {
        PROJ.set(Proj::default());
        return;
    };
    let entries = sys::list_tree(&root);
    let targets = project::targets(&sys::build_files(&root, &entries));
    let user_bazelrc = sys::read_opt(&format!("{root}/user.bazelrc"));
    let module = sys::read_opt(&format!("{root}/MODULE.bazel")).unwrap_or_default();
    PROJ.set(Proj { root, entries, targets, user_bazelrc, module });
}

/// Starts a job, its output in the panel; `reads`: the person types its input
/// there. `then` runs once it ends.
pub fn run_job(label: String, program: &str, args: Vec<String>, cwd: String, reads: bool, then: fn()) {
    if JOB.with_untracked(|j| j.running) {
        toast("Something is running: stop it first.", Tone::Warn);
        return;
    }
    save();
    // A Rattle fix says nothing about the project's code.
    let ours = untrack(ide).projects.contains(&cwd).then(|| cwd.clone());
    if ours.is_some() {
        PROBLEMS.set(vec![]);
    }
    let start = Instant::now();
    let shown = format!("$ {program} {}", args.iter().map(|a| if a.contains(' ') || a.contains('\n') { format!("'{a}'") } else { a.clone() }).collect::<Vec<_>>().join(" "));
    JOB.set(Job { label, cwd: cwd.clone(), running: true, lines: vec![(shown, false)], ..Job::default() });
    let (input, typed) = tokio::sync::mpsc::unbounded_channel();
    let (mut rx, abort) = sys::spawn_job(program.into(), args, cwd, sys::path_env(&sys::home()), reads.then_some(typed));
    INPUT.update(|i| *i = reads.then_some(input));
    STOP.update(|s| *s = Some(abort));
    spawn_forever(async move {
        let mut ended = None;
        while let Some(first) = rx.recv().await {
            // At most ten redraws a second, however fast the job prints: the
            // window stays free for the person.
            tokio::time::sleep(Duration::from_millis(100)).await;
            let mut batch = vec![first];
            while let Ok(m) = rx.try_recv() {
                batch.push(m);
            }
            JOB.update(|j| {
                for m in batch {
                    match m {
                        sys::Msg::Line(l, err) => j.lines.push((l, err)),
                        sys::Msg::Done(s, ok) => ended = Some((s, ok)),
                    }
                }
                let over = j.lines.len().saturating_sub(MAX_LINES);
                j.lines.drain(..over);
                j.dropped += over;
                j.secs = start.elapsed().as_secs_f64();
            });
        }
        STOP.update(|s| *s = None);
        INPUT.update(|i| *i = None);
        JOB.update(|j| {
            j.running = false;
            j.secs = start.elapsed().as_secs_f64();
            j.outcome = Some(ended.unwrap_or_else(|| ("Stopped".into(), false)));
        });
        if let Some(root) = ours {
            let ended = JOB.with_untracked(|j| j.lines.iter().filter_map(|(l, _)| symbols::test_result(l)).collect::<Vec<_>>());
            ENDED.update(|e| e.extend(ended));
            let found = JOB.with_untracked(|j| edit::problems(j.lines.iter().map(|(l, _)| l.as_str())));
            PROBLEMS.set(found.into_iter().filter_map(|p| Some(Problem { path: sys::project_file(&root, &p.path)?, ..p })).collect());
        }
        then();
    });
}

/// A line for the running program, shown in its output; `None`: no more come.
pub fn give(line: Option<String>) {
    let Some(input) = INPUT.get_untracked() else { return };
    let last = line.is_none();
    let shown = line.as_ref().map_or("(end of input)".to_string(), |l| format!("> {l}"));
    if input.send(line).is_ok() {
        JOB.update(|j| j.lines.push((shown, false)));
    }
    if last {
        INPUT.update(|i| *i = None);
    }
}

pub fn stop_job() {
    if let Some(a) = STOP.write().take() {
        a.abort();
    }
}

/// The binary Run aims at: the chosen one, else the first.
pub fn aim() -> Option<String> {
    let chosen = untrack(ide).target.clone();
    PROJ.with_untracked(|p| {
        let bins = || p.targets.iter().filter(|t| t.kind == Kind::Binary && !project::is_mode_build(&t.label, &p.targets));
        chosen.filter(|c| bins().any(|t| t.label == *c)).or_else(|| bins().next().map(|t| t.label.clone()))
    })
}

/// A right-panel button.
pub fn act_on(action: Action) {
    let Some(root) = untrack(ide).current.clone() else { return };
    let mode = untrack(ide).mode;
    let base = aim();
    // Run and Debug build in the chosen mode; Check rechecks the proved crate.
    let target = match (action, &base) {
        (Action::Run | Action::Debug, Some(b)) => {
            let t = project::in_mode(b, mode);
            if !PROJ.with_untracked(|p| p.targets.iter().any(|x| x.label == t)) {
                toast(format!("{t} isn't in BUILD.bazel: add the mode builds first."), Tone::Warn);
                return;
            }
            Some(t)
        }
        _ => base,
    };
    if action == Action::Debug && FACTS.with_untracked(|f| f.as_ref().is_some_and(|f| f.gdb.is_none())) {
        toast("Debug needs gdb: install it from the Rattle tab.", Tone::Warn);
        return;
    }
    if !save() {
        toast("This file isn't saved yet: choose what to do with it first.", Tone::Warn);
        return;
    }
    let own = untrack(ide).args.get(&root).map_or(Ok(vec![]), |a| project::words(a));
    let starts = matches!(action, Action::Run | Action::Debug);
    match own.and_then(|own| project::bazel_args(action, target.as_deref(), &own)) {
        Ok(args) => {
            let what = target.filter(|_| matches!(action, Action::Run | Action::Debug | Action::Check)).map(|t| format!(" {t}")).unwrap_or_default();
            if action == Action::Test {
                ENDED.set(BTreeMap::new());
            }
            // What a build proves is the code it was given, not the code at its end.
            let then = if action == Action::Build { desk::building(&root) } else { refresh };
            run_job(format!("{}{what}", action.label()), "bazel", args, root, starts, then);
        }
        Err(e) => toast(e, Tone::Warn),
    }
}

/// Runs one test alone.
pub fn run_test(t: &Test) {
    let Some(root) = untrack(ide).current.clone() else { return };
    if !save() {
        toast("This file isn't saved yet: choose what to do with it first.", Tone::Warn);
        return;
    }
    match project::one_test_args(&t.target, &t.name) {
        Ok(args) => {
            ENDED.update(|e| _ = e.remove(&t.name));
            run_job(format!("Test {}", t.name), "bazel", args, root, false, refresh);
        }
        Err(e) => toast(e, Tone::Warn),
    }
}

/// Reads the project's tests again, off the UI thread.
fn list_tests() {
    let p = PROJ.get_untracked();
    spawn(async move {
        let root = p.root.clone();
        let found = aio::rt().spawn_blocking(move || sys::tests(&p.root, &p.entries, &p.targets)).await;
        if PROJ.with_untracked(|now| now.root == root) {
            TESTS.set(found.unwrap_or_default());
        }
    });
}

/// Runs a Rattle fix (a `sh` script), then probes again.
pub fn run_fix(label: String, script: String) {
    run_job(label, "sh", vec!["-c".into(), crate::doctor::shell(&script)], sys::home(), false, scan);
}

/// Rescans when a build runs or the compiler or build changed since the last scan.
fn watch() {
    let Some(f) = FACTS.get_untracked() else { return };
    let rattle = f.rattle.clone();
    spawn(async move {
        if let Ok(now) = aio::rt().spawn_blocking(move || sys::stamp(&rattle)).await
            && (f.boot.is_some() || now != (f.compiler.is_some(), f.boot.as_ref().map(|b| b.group)))
        {
            scan();
        }
    });
}

/// Opens a folder dialog; `then` gets the folder.
pub fn pick_folder(title: &str, start: Option<String>, then: impl FnOnce(String) + 'static) {
    let ask = aio::ui::window::Pick { title: title.into(), folder: true, start_in: start, filters: vec![] };
    spawn(async move {
        match aio::ui::window::pick(&ask).await {
            Ok(Some(p)) => then(p),
            Ok(None) => {}
            Err(e) => toast(format!("No folder dialog: {e}"), Tone::Error),
        }
    });
}

pub fn reveal(path: String) {
    spawn(async move {
        if let Err(e) = aio::ui::window::reveal_path(&path).await {
            toast(format!("Couldn't show it: {e}"), Tone::Error);
        }
    });
}

/// Adds an existing project folder (one with a MODULE.bazel).
pub fn open_project() {
    pick_folder("Open a Rattle project", untrack(ide).projects_dir.clone(), |p| {
        if std::path::Path::new(&p).join("MODULE.bazel").is_file() {
            act!(add_project(p));
        } else {
            toast("That folder has no MODULE.bazel: it isn't a Rattle (Bazel) project.", Tone::Warn);
        }
    });
}

#[component]
pub fn App() -> View {
    use_live();
    let current = part(|c| &c.current);
    let open = part(|c| &c.open);
    let first_scan = signal(|| true);
    once(scan);
    // A build's progress every few seconds, and one started or ended elsewhere.
    use_interval(Duration::from_secs(5), true, watch);
    effect(move || {
        current.with(|_| ());
        refresh();
    });
    effect(move || load(open.get().as_deref()));
    // Another project, or a file added or saved: its tests may differ.
    let saved = memo(|| BUF.with(|b| b.saved.clone()));
    effect(move || {
        PROJ.with(|_| ());
        saved.with(|_| ());
        list_tests();
        desk::read();
    });
    let root = memo(|| PROJ.with(|p| p.root.clone()));
    effect(move || {
        root.with(|_| ());
        ENDED.set(BTreeMap::new());
        PROBLEMS.set(vec![]);
        desk::forget();
    });
    // First start on a machine that isn't ready: show what's missing.
    effect(move || {
        let ready = FACTS.with(|f| f.as_ref().map(|f| doctor::ready(&doctor::checks(f))));
        if let Some(ready) = ready
            && first_scan.get_untracked()
        {
            first_scan.set(false);
            if !ready {
                act!(show_right(Right::Rattle));
            }
        }
    });
    rsx! {
        style { {aio::use_css!("assets/style.css")} }
        GlobalKeys { Shell {} }
    }
}

/// The window's parts, under the keys that work everywhere, in the editor too.
#[component]
fn Shell() -> View {
    use_key_claim("mod+s", |_| _ = save());
    use_key_claim("F5", |_| act_on(Action::Run));
    use_key_claim("mod+n", |_| NEW_PROJECT.set(true));
    use_key_claim("mod+w", |_| center::close_open());
    use_key_claim("mod+shift+f", |_| left::open_search());
    use_key_claim("mod+p", |_| goto::ask(""));
    use_key_claim("mod+shift+p", |_| desk::toggle());
    use_key_claim("mod+g", |_| goto::ask(":"));
    use_key_claim("mod+h", |_| center::open_replace());
    use_key_claim("F1", |_| ABOUT.set(true));
    // The page's theme: the chosen one, or the system's, followed live.
    let theme = part(|c| &c.theme);
    effect(move || {
        let t = match theme.get() {
            Theme::System => "",
            Theme::Light => "light",
            Theme::Dark => "dark",
        };
        _ = spawn(async move {
            let js = format!(
                "const m=matchMedia('(prefers-color-scheme: dark)'),set=()=>{{document.documentElement.dataset.theme='{t}'||(m.matches?'dark':'light')}};m.onchange=set;set();return true;"
            );
            _ = eval(&js).join::<bool>().await;
        });
    });
    // The kit's colors keyed to the chosen theme (its own follow the system).
    let kit_theme = layout::theme_tokens(&aio::kit::theme::tokens_css(aio::kit::theme::hue("rtide"), false));
    rsx! {
        style { "{kit_theme}" }
        ToastHost {}
        buffer::Keeper {}
        div { class: match DRAG.get() { Some((Edge::Output, ..)) => "ide dragging rows", Some(_) => "ide dragging", None => "ide" },
            style: {
                let [l, r, o] = panels();
                format!("--left: {l}px; --right: {r}px; --out: {o}px")
            },
            onpointermove: move |e| drag_to(&e),
            onpointerup: move |_| end_drag(),
            left::Sidebar {}
            div { class: "drag col", "data-t": "dragLeft", style: "left: calc(var(--left) - 3px)", "aria-hidden": "true",
                onpointerdown: move |e| start_drag(Edge::Left, e.client_coordinates().x) }
            div { class: "drag col", "data-t": "dragRight", style: "right: calc(var(--right) - 3px)", "aria-hidden": "true",
                onpointerdown: move |e| start_drag(Edge::Right, e.client_coordinates().x) }
            center::Center {}
            right::Inspector {}
            StatusBar {}
        }
        NewProject {}
        goto::GoTo {}
        About {}
    }
}

/// F1: what rtide is, whose, under which license, and where it lives.
#[component]
fn About() -> View {
    let close = || ABOUT.set(false);
    rsx! {
        Modal { open: ABOUT.get(), title: rsx! { "rtide" }, onclose: move |_| close(),
            footer: rsx! { Button { "data-t": "closeAbout", variant: Variant::Primary, onclick: move |_| close(), "Close" } },
            div { class: "about", "data-t": "about",
                p { class: "lead", "Rattle IDE · version ", strong { "data-t": "aboutVersion", {aio::app_version!()} } }
                p { "© 2026 riagentic · Apache License 2.0" }
                p { a { href: "https://github.com/riagentic/rtide", "github.com/riagentic/rtide" } }
                p { class: "muted small",
                    "An independent project, not made or endorsed by Anthropic. "
                    a { href: "https://github.com/anthropics/rattle", "Rattle" }
                    " and AnTT are Anthropic's, under Apache-2.0. Built with "
                    a { href: "https://github.com/riagentic/aio-rs", "aio-rs" } "."
                }
                p { class: "muted small", "Keys: Ctrl+S save · F5 run · Ctrl+N new project · F12, Ctrl+B or Ctrl+click go to definition · Ctrl+P go to file · Ctrl+Shift+P promises · Ctrl+G go to line · Ctrl+F find · Ctrl+H replace · Ctrl+Shift+F search the project · Ctrl+/ comment · Ctrl+Space complete · Ctrl+W close the file · F1 this" }
            }
        }
    }
}

#[component]
fn StatusBar() -> View {
    let state = memo(|| {
        FACTS.with(|f| match f {
            None => ("checking", "Checking Rattle…".to_string()),
            Some(f) => {
                let c = doctor::checks(f);
                let n = c.iter().filter(|c| c.required && c.state != doctor::State::Ok).count();
                match () {
                    _ if f.boot.is_some() => ("busy", "Rattle: building the compiler…".into()),
                    _ if n == 0 => ("ok", "Rattle: ready".into()),
                    _ => ("warn", format!("Rattle: {n} to fix")),
                }
            }
        })
    });
    let job = memo(|| {
        JOB.with(|j| match (&j.outcome, j.running) {
            (_, true) => format!("{}…", j.label),
            (Some((s, _)), false) => format!("{}: {s} in {:.1}s", j.label, j.secs),
            _ => String::new(),
        })
    });
    let theme = part(|c| &c.theme);
    rsx! {
        footer { class: "status",
            button { "data-t": "rattlePill", class: "pill {state.get().0}", onclick: |_| _ = act!(show_right(Right::Rattle)),
                span { class: "dot" } "{state.get().1}"
            }
            span { "data-t": "jobStatus", class: "job", "{job}" }
            span { class: "keys", "Ctrl+S save · F5 run · Ctrl+N new project · F1 about" }
            {
                let t = theme.get();
                let (icon, name) = match t {
                    Theme::System => ("◐", "System theme"),
                    Theme::Light => ("☀", "Light theme"),
                    Theme::Dark => ("☾", "Dark theme"),
                };
                rsx! {
                    button { class: "theme", "data-t": "theme", title: "{name} (click to change)", "aria-label": "{name}",
                        onclick: move |_| _ = act!(set_theme(t.next())), "{icon}" }
                }
            }
        }
    }
}

/// "New Rattle project": a name and a folder, like `cargo new`.
#[component]
fn NewProject() -> View {
    let name = signal(String::new);
    let problem = signal(|| None::<String>);
    let dir = memo(|| part(|c| &c.projects_dir).get().unwrap_or_else(|| sys::default_projects_dir(&sys::home())));
    let close = move || {
        NEW_PROJECT.set(false);
        name.set(String::new());
        problem.set(None);
    };
    let create = move || {
        let n = name.get_untracked().trim().to_string();
        if let Err(e) = project::check_name(&n) {
            problem.set(Some(e));
            return;
        }
        match sys::create_project(&dir.get_untracked(), &n, &rattle_home()) {
            Ok(path) => {
                act!(add_project(path.clone()));
                act!(open_file(Some(format!("{path}/src/main.rt"))));
                close();
                let ready = FACTS.with_untracked(|f| f.as_ref().is_some_and(|f| doctor::ready(&doctor::checks(f))));
                toast(format!("Created {n}. {}", if ready { "Press F5 to run it." } else { "Run works once the Rattle tab is all green." }), Tone::Success);
            }
            Err(e) => problem.set(Some(e)),
        }
    };
    rsx! {
        Modal { open: NEW_PROJECT.get(), title: rsx! { "New Rattle Project" }, onclose: move |_| close(),
            footer: rsx! {
                Button { "data-t": "cancelNew", variant: Variant::Ghost, onclick: move |_| close(), "Cancel" }
                Button { "data-t": "create", variant: Variant::Primary, disabled: name.get().trim().is_empty(), onclick: move |_| create(), "Create" }
            },
            form { class: "new-project", onsubmit: move |_| create(),
                Field { label: "Name", error: problem.get().unwrap_or_default(),
                    Input { "data-t": "projectName", value: name.get(), placeholder: "hello_world",
                        oninput: move |v: String| { name.set(v); problem.set(None); } }
                }
                Field { label: "Location",
                    div { class: "location",
                        code { "data-t": "projectDir", "{dir}/{name}" }
                        Button { "data-t": "changeDir", variant: Variant::Ghost, onclick: move |_| pick_folder("Where new projects go", Some(dir.get_untracked()), |p| _ = act!(set_projects_dir(Some(p)))), "Change…" }
                    }
                }
                p { class: "muted", "A binary that prints a greeting, one test, and the Bazel files that link it to Rattle." }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aio::testing::TestUi;

    #[test]
    fn a_first_start_offers_a_new_project_and_checks_the_name() {
        let mut ui = TestUi::new(App);
        assert!(ui.text("noProjects").contains("No projects yet"));
        ui.click("newProject");
        ui.type_text("projectName", "Bad Name");
        ui.click("create");
        assert!(ui.text("css=.new-project").contains("lowercase"), "the reason shows");
        assert!(ui.read(&NEW_PROJECT), "still open");
        ui.click("cancelNew");
        assert!(!ui.read(&NEW_PROJECT));
    }

    #[test]
    fn a_job_streams_its_output_and_ends() {
        let mut ui = TestUi::new(App);
        ui.run(|| run_job("Echo".into(), "sh", vec!["-c".into(), "echo one; echo two >&2; exit 3".into()], "/".into(), false, || {}));
        ui.until("the job to end", || !JOB.get_untracked().running);
        let j = ui.read(&JOB);
        // stdout and stderr are two pipes: their lines keep no order between them.
        let mut got = j.lines[1..].to_vec();
        got.sort();
        assert_eq!(got, [("one".to_string(), false), ("two".to_string(), true)]);
        assert_eq!(j.outcome, Some(("Failed (exit code 3)".into(), false)));
        assert!(ui.text("jobStatus").starts_with("Echo: Failed (exit code 3)"));
    }

    #[test]
    fn a_job_reads_what_is_typed_until_its_end() {
        let mut ui = TestUi::new(App);
        ui.run(|| run_job("Ask".into(), "sh", vec!["-c".into(), "read a; echo \"hi $a\"; cat; echo bye".into()], "/".into(), true, || {}));
        ui.type_text("jobInput", "Ann");
        ui.press("jobInput", "Enter");
        ui.until("the answer", || JOB.with_untracked(|j| j.lines.iter().any(|(l, _)| l == "hi Ann")));
        assert_eq!(ui.value("jobInput"), "", "ready for the next line");
        ui.click("endInput");
        ui.until("the job to end", || !JOB.get_untracked().running);
        let lines: Vec<String> = ui.read(&JOB).lines.into_iter().skip(1).map(|(l, _)| l).collect();
        assert_eq!(lines, ["> Ann", "hi Ann", "(end of input)", "bye"]);
        assert!(ui.absent("jobInput"));
    }

    #[test]
    fn a_stopped_job_says_so() {
        let mut ui = TestUi::new(App);
        ui.run(|| run_job("Sleep".into(), "sleep", vec!["30".into()], "/".into(), false, || {}));
        assert!(ui.read(&JOB).running);
        ui.run(stop_job);
        ui.until("the job to end", || !JOB.get_untracked().running);
        assert_eq!(ui.read(&JOB).outcome, Some(("Stopped".into(), false)));
    }
}
