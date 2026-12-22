//! The right panel: the project's actions, and Rattle's readiness with a
//! fix for each missing piece.
use super::{FACTS, JOB, PROJ, SCANNING, act_on, aim, pick_folder, refresh, reveal, run_fix, scan, stop_job};
use crate::doctor::{self, Check, State};
use crate::prelude::*;
use crate::project::{self, Action, Kind, Link};
use crate::{Compiler, Mode, Right, sys};
use aio::kit::{Alert, Button, EmptyState, Size, Spinner, Tab, Tabs, Tone, Variant, toast};

#[component]
pub fn Inspector() -> View {
    let tab = part(|c| &c.right);
    let ready = memo(|| FACTS.with(|f| f.as_ref().is_none_or(|f| doctor::ready(&doctor::checks(f)))));
    rsx! {
        aside { class: "side right",
            Tabs { class: "seg", label: "Inspector",
                value: Some(match tab.get() { Right::Project => "project", Right::Rattle => "rattle" }.to_string()),
                onchange: |id: String| _ = act!(show_right(if id == "rattle" { Right::Rattle } else { Right::Project })),
                tabs: vec![
                    Tab::new("project", "Project", rsx! { ProjectPanel {} }),
                    Tab::new("rattle", if ready.get() { "Rattle" } else { "Rattle ●" }, rsx! { RattlePanel {} }),
                ],
            }
        }
    }
}

#[component]
fn ProjectPanel() -> View {
    let current = part(|c| &c.current);
    let target = part(|c| &c.target);
    let ready = memo(|| FACTS.with(|f| f.as_ref().is_some_and(|f| doctor::ready(&doctor::checks(f)))));
    let running = memo(|| JOB.with(|j| j.running));
    let building = memo(|| FACTS.with(|f| f.as_ref().is_some_and(|f| f.boot.is_some())));
    let link = memo(|| {
        let home = FACTS.with(|f| f.as_ref().map(|f| f.rattle.clone()));
        PROJ.with(|p| home.map(|h| project::link(p.user_bazelrc.as_deref(), &p.module, &h)))
    });
    let repair = memo(|| PROJ.with(|p| !p.module.is_empty() && project::add_toolchain(&p.module, None).is_some()));
    let bins = memo(|| PROJ.with(|p| p.targets.iter().filter(|t| t.kind == Kind::Binary && !project::is_mode_build(&t.label, &p.targets)).map(|t| t.label.clone()).collect::<Vec<_>>()));
    let info = memo(|| {
        PROJ.with(|p| {
            let files = p.entries.iter().filter(|(_, d)| !d).count();
            let bazel = sys::read_opt(&format!("{}/.bazelversion", p.root)).map(|v| v.trim().to_string()).unwrap_or_else(|| "—".into());
            let tests = p.targets.iter().filter(|t| t.kind == Kind::Test).count();
            (files, bazel, tests)
        })
    });
    let mode = part(|c| &c.mode);
    let compiler = part(|c| &c.compiler);
    let all_args = part(|c| &c.args);
    let args = memo(move || current.with(|c| c.as_ref().and_then(|c| all_args.with(|a| a.get(c).cloned())).unwrap_or_default()));
    let no_mode = memo(move || {
        let m = mode.get();
        let aimed = target.with(|_| bins.with(|_| aim()));
        aimed.filter(|a| m != Mode::Proved && !PROJ.with(|p| p.targets.iter().any(|t| t.label == project::in_mode(a, m))))
    });
    let aimed = memo(move || target.with(|_| bins.with(|_| aim().unwrap_or_else(|| "—".into()))));
    let disabled = move |a: Action| running.get() || !ready.get() || (a.needs_binary() && bins.with(Vec::is_empty));
    rsx! {
        div { class: "panel pad",
            if let Some(root) = current.get() {
                div { class: "head",
                    h2 { "data-t": "projectTitle", {root.rsplit('/').next().unwrap_or("").to_string()} }
                    button { class: "path link", title: "Show in the file manager", onclick: move |_| reveal(root.clone()), "{root}" }
                }
                if !ready.get() {
                    Alert { "data-t": "notReady", tone: Tone::Warn,
                        title: rsx! { {if building.get() { "Rattle's compiler is still building" } else { "Rattle isn't ready yet" }} },
                        p { {if building.get() { "Run works once it is built. Its progress is on the Rattle tab." } else { "Run needs Rattle's compiler and Bazel. The Rattle tab sets them up in a few clicks." }} }
                        Button { "data-t": "goRattle", size: Size::Sm, onclick: |_| _ = act!(show_right(Right::Rattle)), "Open Rattle tab" }
                    }
                }
                {match link.get() {
                    Some(Link::Missing) | Some(Link::Elsewhere(_)) => rsx! {
                        Alert { "data-t": "linkProblem", tone: Tone::Warn, title: rsx! { "Not linked to this Rattle" },
                            p { {match link.get() { Some(Link::Elsewhere(p)) => format!("user.bazelrc points at {p}."), _ => "user.bazelrc doesn't say where Rattle is.".into() }} }
                            Button { "data-t": "fixLink", size: Size::Sm, onclick: |_| fix_link(), "Link it" }
                        }
                    },
                    _ => rsx! {},
                }}
                if repair.get() {
                    Alert { "data-t": "toolchainProblem", tone: Tone::Warn, title: rsx! { "Made by an older version" },
                        p { "It lacks the Rust toolchain in MODULE.bazel (Bazel can't find @rules_rust) and maybe the shared cache and proofs/Lib.antt. Repair adds what is missing." }
                        Button { "data-t": "fixToolchain", size: Size::Sm, onclick: |_| fix_toolchain(), "Repair" }
                    }
                }
                div { class: "mode",
                    span { "Rattle compiler" }
                    div { class: "switch", role: "radiogroup", "aria-label": "Rattle compiler", "data-t": "compilerSource",
                        for (c, name) in [(Compiler::Source, "Source"), (Compiler::Prebuilt, "Prebuilt")] {
                            button { key: "{name}", role: "radio", "aria-checked": compiler.get() == c, "data-t": "compiler{name}",
                                class: if compiler.get() == c { "on" } else { "" },
                                title: if c == Compiler::Source { "Build it here from the Rattle source: hours, once" } else { "Download rtide's published build" },
                                onclick: move |_| {
                                    _ = act!(set_compiler(c));
                                    scan();
                                },
                                "{name}" }
                        }
                    }
                }
                div { class: "mode",
                    label { r#for: "mode", "Mode" }
                    select { id: "mode", "data-t": "mode",
                        onchange: move |e| {
                            let m = [Mode::Proved, Mode::Unproved, Mode::Release].into_iter().find(|m| format!("{m:?}") == e.value()).unwrap_or_default();
                            _ = act!(set_mode(m));
                        },
                        for m in [Mode::Proved, Mode::Unproved, Mode::Release] {
                            option { key: "{m:?}", value: "{m:?}", selected: mode.get() == m, {project::mode_label(m)} }
                        }
                    }
                }
                if let Some(a) = no_mode.get() {
                    Alert { "data-t": "noModeBuild", tone: Tone::Warn, title: rsx! { "No {project::suffix(mode.get()).trim_start_matches('_')} build yet" },
                        p { "BUILD.bazel has no {project::in_mode(&a, mode.get())}. Add gives this binary its unproved and release builds." }
                        Button { "data-t": "addModes", size: Size::Sm, onclick: move |_| add_modes(a.clone()), "Add them" }
                    }
                }
                div { class: "mode",
                    label { r#for: "args", "Arguments" }
                    input { id: "args", class: "query grow", "data-t": "args", placeholder: "for Run and Debug", spellcheck: "false", value: args.get(),
                        oninput: |e| _ = act!(set_args(e.value())) }
                }
                div { class: "actions",
                    Button { "data-t": "run", class: "wide", variant: Variant::Primary, disabled: disabled(Action::Run), onclick: |_| act_on(Action::Run), "▶  Run" }
                    Button { "data-t": "debug", disabled: disabled(Action::Debug), onclick: |_| act_on(Action::Debug), "🐞 Debug" }
                    Button { "data-t": "test", disabled: disabled(Action::Test), onclick: |_| act_on(Action::Test), "✓ Test" }
                    Button { "data-t": "build", disabled: disabled(Action::Build), onclick: |_| act_on(Action::Build), "⚒ Build" }
                    Button { "data-t": "check", disabled: disabled(Action::Check), onclick: |_| act_on(Action::Check), "∀ Check proofs" }
                    if running.get() {
                        Button { "data-t": "stop", class: "wide", variant: Variant::Danger, onclick: |_| stop_job(), "■ Stop" }
                    } else {
                        Button { "data-t": "clean", class: "wide", variant: Variant::Ghost, disabled: disabled(Action::Clean), onclick: |_| act_on(Action::Clean), "Clean" }
                    }
                }
                p { class: "muted small",
                    "Build proves every crate. Check proofs re-checks only what changed. Debug runs under gdb and prints a backtrace."
                }
                dl { class: "props",
                    dt { "Runs" }
                    dd {
                        if bins.with(|b| b.len() > 1) {
                            select { "data-t": "target", "aria-label": "Binary to run",
                                onchange: move |e| _ = act!(pick_target(Some(e.value()))),
                                for b in bins.get() {
                                    option { key: "{b}", value: "{b}", selected: aimed.get() == b, "{b}" }
                                }
                            }
                        } else {
                            code { "data-t": "aimed", "{aimed}" }
                        }
                    }
                    dt { "Tests" } dd { "{info.get().2} target(s) · bazel test //..." }
                    dt { "Files" } dd { "{info.get().0}" }
                    dt { "Bazel" } dd { "{info.get().1}" }
                }
            } else {
                EmptyState { "data-t": "noProject", icon: rsx! { "▣" }, title: rsx! { "No project open" },
                    description: rsx! { "Pick one on the left, or make a new one (Ctrl+N)." } }
            }
        }
    }
}

/// Points the project's user.bazelrc at the Rattle in use.
fn fix_link() {
    let root = PROJ.with_untracked(|p| p.root.clone());
    let home = super::rattle_home();
    match sys::write_text(&format!("{root}/user.bazelrc"), &project::user_bazelrc(&home)) {
        Ok(()) => {
            refresh();
            toast("Linked to Rattle.", Tone::Success);
        }
        Err(e) => toast(format!("Couldn't write user.bazelrc: {e}"), Tone::Error),
    }
}

/// Appends a binary's unproved and release builds to its package's BUILD.bazel.
fn add_modes(label: String) {
    let root = PROJ.with_untracked(|p| p.root.clone());
    let Some((pkg, name)) = label.strip_prefix("//").and_then(|l| l.split_once(':')) else { return };
    let file = if pkg.is_empty() { format!("{root}/BUILD.bazel") } else { format!("{root}/{pkg}/BUILD.bazel") };
    let Some(text) = sys::read_opt(&file) else { return toast(format!("Couldn't read {file}"), Tone::Error) };
    match sys::write_text(&file, &format!("{}\n{}", text.trim_end(), project::mode_rules(name))) {
        Ok(()) => {
            refresh();
            toast("Added the unproved and release builds.", Tone::Success);
        }
        Err(e) => toast(format!("Couldn't write {file}: {e}"), Tone::Error),
    }
}

/// Brings a project from an older version up to the template: the Rust
/// toolchain in MODULE.bazel, the shared cache in .bazelrc, and proofs/Lib.antt
/// in each crate without one.
fn fix_toolchain() {
    let (root, module, proofs) = PROJ.with_untracked(|p| (p.root.clone(), p.module.clone(), project::missing_proofs(&p.entries, &p.targets)));
    let rattle = sys::read_opt(&format!("{}/MODULE.bazel", project::module_root(&super::rattle_home())));
    let Some(fixed) = project::add_toolchain(&module, rattle.as_deref()) else { return };
    let add = |file: &String| {
        let path = format!("{root}/{file}");
        std::fs::create_dir_all(path.trim_end_matches("/Lib.antt")).map_err(|e| e.to_string())?;
        sys::write_text(&path, project::PROOFS_LIB)
    };
    let rc = format!("{root}/.bazelrc");
    let cache = || match sys::read_opt(&rc) {
        None if std::path::Path::new(&rc).exists() => Err(format!("{rc} can't be read")),
        old => project::add_cache(&old.unwrap_or_default()).map_or(Ok(()), |t| sys::write_text(&rc, &t)),
    };
    // MODULE.bazel last: it is what shows Repair, so a failure before it leaves the button.
    match cache().and_then(|()| proofs.iter().try_for_each(add)).and_then(|()| sys::write_text(&format!("{root}/MODULE.bazel"), &fixed)) {
        Ok(()) => {
            refresh();
            toast("Repaired: it builds like a new project.", Tone::Success);
        }
        Err(e) => toast(format!("Couldn't repair it: {e}"), Tone::Error),
    }
}

fn choose_rattle() {
    let start = FACTS.with_untracked(|f| f.as_ref().map(|f| f.rattle.clone()));
    pick_folder("Where Rattle is (or should go)", start, |p| {
        let empty = std::fs::read_dir(&p).map(|mut d| d.next().is_none()).unwrap_or(false);
        if sys::is_checkout(&p) || empty {
            act!(set_rattle_home(Some(p)));
            scan();
        } else {
            toast("That folder isn't a Rattle checkout (and isn't empty to download one into).", Tone::Warn);
        }
    });
}

#[component]
fn RattlePanel() -> View {
    let facts = memo(|| FACTS.get());
    let checks = memo(move || facts.with(|f| f.as_ref().map(doctor::checks).unwrap_or_default()));
    let running = memo(|| JOB.with(|j| j.running));
    let scanning = memo(|| SCANNING.get());
    let todo = memo(move || checks.with(|c| c.iter().filter(|c| c.required && c.state != State::Ok).count()));
    let all = memo(move || checks.with(|c| doctor::fix_all(c)));
    let summary = memo(move || match (todo.get(), facts.with(|f| f.as_ref().and_then(|f| f.boot.clone()))) {
        (_, Some(b)) => ("busy", "◌", "Building Rattle's compiler".to_string(), format!("{}. It takes a few hours, once, and goes on if you close rtide.", b.stage)),
        (0, None) => ("ok", "✓", "Ready for Rattle".into(), "Create a project and press Run.".into()),
        (n, None) => ("warn", "!", format!("{n} to set up"), "Each missing piece installs with one click, or all at once.".into()),
    });
    let chosen = part(|c| &c.rattle_home);
    rsx! {
        div { class: "panel pad",
            if facts.with(Option::is_none) {
                div { class: "center-msg", Spinner { label: "Checking this machine" } p { "Checking this machine…" } }
            } else {
                div { class: "summary {summary.get().0}", "data-t": "rattleSummary",
                    div { class: "big", "{summary.get().1}" }
                    div { class: "grow",
                        strong { "{summary.get().2}" }
                        p { class: "muted small", "{summary.get().3}" }
                    }
                }
                div { class: "bar",
                    if all.with(Option::is_some) {
                        Button { "data-t": "fixAll", variant: Variant::Primary, disabled: running.get(),
                            onclick: move |_| if let Some(s) = all.get_untracked() { run_fix("Set up Rattle".into(), s) }, "Fix all" }
                    }
                    Button { "data-t": "rescan", variant: Variant::Ghost, disabled: scanning.get(), onclick: |_| scan(),
                        if scanning.get() { "Checking…" } else { "Check again" } }
                }
                dl { class: "props",
                    dt { "Location" }
                    dd {
                        code { "data-t": "rattleHome", {facts.get().map(|f| f.rattle).unwrap_or_default()} }
                        div { class: "row",
                            Button { "data-t": "changeRattle", size: Size::Sm, variant: Variant::Ghost, onclick: |_| choose_rattle(), "Change…" }
                            if chosen.with(Option::is_some) {
                                Button { size: Size::Sm, variant: Variant::Ghost, onclick: |_| { act!(set_rattle_home(None)); scan(); }, "Find it myself" }
                            }
                            if facts.with(|f| f.as_ref().is_some_and(|f| f.checkout)) {
                                Button { size: Size::Sm, variant: Variant::Ghost, onclick: move |_| if let Some(f) = facts.get_untracked() { reveal(f.rattle) }, "Show" }
                            }
                        }
                    }
                    dt { "Version" }
                    dd { "data-t": "rattleVersion", {facts.get().and_then(|f| f.version).unwrap_or_else(|| "—".into())} }
                }
                ul { class: "checks", role: "list",
                    for c in checks.get() {
                        CheckRow { key: "{c.id}", check: c, all: checks.get() }
                    }
                }
                p { class: "muted small", "Rattle is a research preview from github.com/anthropics/rattle. Its compiler builds from source, once." }
            }
        }
    }
}

#[component]
fn CheckRow(check: Check, all: Vec<Check>) -> View {
    let running = memo(|| JOB.with(|j| j.running));
    let can = doctor::can_fix(&check, &all);
    let icon = match check.state {
        State::Ok => "✓",
        State::Missing => "✕",
        State::Warn => "!",
        State::Busy => "◌",
    };
    let class = match check.state {
        State::Ok => "check ok",
        State::Missing => "check bad",
        State::Warn => "check warn",
        State::Busy => "check busy",
    };
    let fix = check.fix.clone();
    let stoppable = FACTS.with_untracked(|f| f.as_ref().filter(|f| f.boot.as_ref().is_some_and(|b| b.ours)).map(|f| f.rattle.clone())).filter(|_| check.id == "compiler");
    let waits = fix.as_ref().map(|f| f.after.iter().filter(|id| !all.iter().any(|o| o.id == **id && o.state == State::Ok)).copied().collect::<Vec<_>>().join(", ")).unwrap_or_default();
    rsx! {
        li { class: "{class}", "data-t": "check-{check.id}",
            span { class: "mark", "{icon}" }
            div { class: "grow",
                div { class: "title", "{check.title}" if !check.required { span { class: "opt", " optional" } } }
                div { class: "detail", "{check.detail}" }
                if let Some(h) = check.hint.clone() { div { class: "detail hint", "{h}" } }
                if !can && !waits.is_empty() { div { class: "detail hint", "Needs first: {waits}" } }
            }
            if let Some(f) = fix {
                Button { "data-t": "fix-{check.id}", size: Size::Sm, disabled: running.get() || !can,
                    onclick: move |_| run_fix(f.label.clone(), f.script.clone()), "{f_label(&check)}" }
            }
            if let Some(r) = stoppable {
                Button { "data-t": "stopBootstrap", size: Size::Sm, variant: Variant::Ghost,
                    onclick: move |_| match sys::stop_build(&r) { Ok(()) => scan(), Err(e) => toast(e, Tone::Error) }, "Stop" }
            }
        }
    }
}

fn f_label(c: &Check) -> String {
    c.fix.as_ref().map(|f| f.label.clone()).unwrap_or_default()
}
