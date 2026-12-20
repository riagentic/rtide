//! The middle: the editor over the output of the last job.
use super::{BUF, JOB, PROJ, save, stop_job};
use crate::highlight::{self, Lang};
use crate::prelude::*;
use aio::kit::{Alert, Button, CodeArea, EmptyState, Size, Tone, Variant};

#[component]
pub fn Center() -> View {
    rsx! {
        main { class: "center",
            Editor {}
            Output {}
        }
    }
}

#[component]
fn Editor() -> View {
    let path = memo(|| BUF.with(|b| b.path.clone()));
    let text = memo(|| BUF.with(|b| b.text.clone()));
    let error = memo(|| BUF.with(|b| b.error.clone()));
    let dirty = memo(|| BUF.with(|b| b.dirty()));
    let lang = memo(move || highlight::lang_of(&path.get()));
    let spans = memo(move || text.with(|t| highlight::spans(t, lang.get())));
    let shown = memo(move || {
        let root = PROJ.with(|p| p.root.clone());
        path.with(|p| p.strip_prefix(&format!("{root}/")).unwrap_or(p).to_string())
    });
    let kind = memo(move || match lang.get() {
        Lang::Rattle => "Rattle",
        Lang::Antt => "AnTT",
        Lang::Bazel => "Bazel",
        Lang::Plain => "Text",
    });
    rsx! {
        section { class: "editor",
            if path.with(String::is_empty) {
                EmptyState { "data-t": "noFile", icon: rsx! { "◆" }, title: rsx! { "No file open" },
                    description: rsx! { "Pick a file in the Files tab. ⌘S saves, F5 runs the project." } }
            } else {
                header { class: "tabbar",
                    span { class: "file", "data-t": "fileName", "{shown}" }
                    if dirty.get() { span { class: "dirty", title: "Unsaved changes", "●" } }
                    span { class: "grow" }
                    span { class: "lang", "{kind}" }
                    Button { "data-t": "save", size: Size::Sm, variant: Variant::Ghost, disabled: !dirty.get(), onclick: |_| _ = save(), "Save" }
                }
                if let Some(e) = error.get() {
                    Alert { tone: Tone::Warn, title: rsx! { "Can't open this file" }, "{e}" }
                } else {
                    CodeArea { "data-t": "code", class: "code", value: text.get(), spans: spans.get(), tab_size: 4,
                        spellcheck: "false", "aria-label": "Editor",
                        oninput: |v: String| BUF.update(|b| b.text = v) }
                }
            }
        }
    }
}

#[component]
fn Output() -> View {
    let collapsed = signal(|| false);
    let lines = memo(|| JOB.with(|j| j.lines.clone()));
    let dropped = memo(|| JOB.with(|j| j.dropped));
    let head = memo(|| {
        JOB.with(|j| match (&j.outcome, j.running) {
            (_, true) => ("run", format!("{} — running {:.0}s", j.label, j.secs)),
            (Some((s, ok)), _) => (if *ok { "ok" } else { "bad" }, format!("{} — {s} in {:.1}s", j.label, j.secs)),
            _ => ("", "Output".to_string()),
        })
    });
    let running = memo(|| JOB.with(|j| j.running));
    rsx! {
        if !collapsed.get() {
            div { class: "drag row", "data-t": "dragOutput", "aria-hidden": "true",
                onpointerdown: move |e| super::start_drag(crate::layout::Edge::Output, e.client_coordinates().y) }
        }
        section { class: if collapsed.get() { "output collapsed" } else { "output" },
            header { class: "tabbar",
                button { class: "icon-btn", "aria-label": "Show or hide the output", onclick: move |_| collapsed.set(!collapsed.get()),
                    if collapsed.get() { "▸" } else { "▾" } }
                span { class: "state {head.get().0}" }
                span { class: "file", "data-t": "outputTitle", "{head.get().1}" }
                span { class: "grow" }
                if running.get() {
                    Button { "data-t": "stopOutput", size: Size::Sm, variant: Variant::Danger, onclick: |_| stop_job(), "Stop" }
                }
                Button { "data-t": "clearOutput", size: Size::Sm, variant: Variant::Ghost, disabled: running.get(),
                    onclick: |_| JOB.update(|j| { j.lines.clear(); j.outcome = None; j.label.clear(); }), "Clear" }
            }
            if !collapsed.get() {
                div { class: "log", "data-t": "log", role: "log",
                    for (i, (l, err)) in lines.get().into_iter().enumerate() {
                        LogLine { key: "{dropped.get() + i}", text: l, err, last: i + 1 == lines.with(Vec::len) }
                    }
                }
            }
        }
    }
}

#[component]
fn LogLine(text: String, err: bool, last: bool) -> View {
    let low = text.to_lowercase();
    let class = match () {
        _ if text.starts_with("$ ") => "cmd",
        _ if low.starts_with("error") || low.contains(": error") || low.contains("failed") => "err",
        _ if low.starts_with("warning") || low.contains(": warning") => "warn",
        _ if err => "dim",
        _ => "",
    };
    rsx! {
        div { class: "line {class}", "data-aio-reveal": last.then(|| "end".to_string()), "{text}" }
    }
}
