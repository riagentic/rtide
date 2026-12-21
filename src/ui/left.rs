//! The left sidebar: the project list, and the open project's files.
use super::{BUF, Buffer, NEW_PROJECT, PROJ, open_project, refresh, reveal, save};
use crate::Left;
use crate::prelude::*;
use crate::project::{self, Row};
use crate::sys;
use aio::kit::{Button, EmptyState, Field, Input, Modal, Tab, Tabs, Tone, Variant, toast};
use aio::ui::window;

#[component]
pub fn Sidebar() -> View {
    let tab = part(|c| &c.left);
    let has = memo(|| part(|c| &c.current).with(Option::is_some));
    rsx! {
        aside { class: "side left",
            Tabs { class: "seg", label: "Sidebar",
                value: Some(match tab.get() { Left::Projects => "projects", Left::Files => "files" }.to_string()),
                onchange: |id: String| _ = act!(show_left(if id == "files" { Left::Files } else { Left::Projects })),
                tabs: vec![
                    Tab::new("projects", "Projects", rsx! { Projects {} }),
                    if has.get() { Tab::new("files", "Files", rsx! { Files {} }) } else { Tab::new("files", "Files", rsx! {}).disabled() },
                ],
            }
        }
    }
}

#[component]
fn Projects() -> View {
    let projects = part(|c| &c.projects);
    rsx! {
        div { class: "panel",
            div { class: "bar",
                Button { "data-t": "newProject", variant: Variant::Primary, onclick: |_| NEW_PROJECT.set(true), "＋ New" }
                Button { "data-t": "openProject", variant: Variant::Ghost, onclick: |_| open_project(), "Open…" }
            }
            if projects.with(Vec::is_empty) {
                EmptyState { "data-t": "noProjects", icon: rsx! { "◇" }, title: rsx! { "No projects yet" },
                    description: rsx! { "Create a Rattle project and run it in one click, or open one you have." },
                    action: rsx! { Button { "data-t": "firstProject", variant: Variant::Primary, onclick: |_| NEW_PROJECT.set(true), "New Rattle Project" } },
                }
            } else {
                ul { class: "list", role: "list",
                    for p in projects.get() {
                        ProjectRow { key: "{p}", path: p }
                    }
                }
            }
        }
    }
}

#[component]
fn ProjectRow(path: String) -> View {
    let current = part(|c| &c.current);
    let name = path.rsplit('/').next().unwrap_or(&path).to_string();
    let (pick, drop) = (path.clone(), path.clone());
    let home = sys::home();
    let short = path.strip_prefix(&home).map_or_else(|| path.clone(), |rest| format!("~{rest}"));
    let active = memo(move || current.with(|c| c.as_deref() == Some(path.as_str())));
    rsx! {
        li { class: if active.get() { "item active" } else { "item" },
            button { class: "main", "data-t": "project-{name}", onclick: move |_| _ = act!(select(pick.clone())),
                span { class: "icon", aria_hidden: "true", "▣" }
                span { class: "grow",
                    span { class: "name", "{name}" }
                    span { class: "path", title: "{drop}", "{short}" }
                }
            }
            button { class: "x", title: "Remove from the list (the files stay)", "aria-label": "Remove {name}",
                onclick: move |_| _ = act!(remove_project(drop.clone())), "×" }
        }
    }
}

#[component]
fn Files() -> View {
    let expanded = part(|c| &c.expanded);
    let rows = memo(move || expanded.with(|open| PROJ.with(|p| project::rows(&p.entries, open))));
    let root = memo(|| PROJ.with(|p| p.root.clone()));
    let name = memo(move || root.with(|r| r.rsplit('/').next().unwrap_or("").to_string()));
    let adding = signal(|| false);
    rsx! {
        div { class: "panel",
            div { class: "bar",
                strong { class: "grow title", "{name}" }
                button { class: "icon-btn", "data-t": "newFile", title: "New file", "aria-label": "New file", onclick: move |_| adding.set(true), "＋" }
                button { class: "icon-btn", "data-t": "refreshFiles", title: "Refresh", "aria-label": "Refresh", onclick: |_| refresh(), "↻" }
                button { class: "icon-btn", title: "Show in the file manager", "aria-label": "Show in the file manager", onclick: move |_| reveal(root.get_untracked()), "↗" }
            }
            ul { class: "tree", role: "tree",
                for r in rows.get() {
                    TreeRow { key: "{r.path}", row: r }
                }
            }
            NewFile { open: adding }
            RenameFile {}
            DeleteFile {}
        }
    }
}

#[component]
fn TreeRow(row: Row) -> View {
    let open = part(|c| &c.open);
    let full = format!("{}/{}", PROJ.with_untracked(|p| p.root.clone()), row.path);
    let selected = { let full = full.clone(); memo(move || open.with(|o| o.as_deref() == Some(full.as_str()))) };
    let pad = format!("padding-left:{}px", 8 + row.depth * 14);
    let (rel, is_dir) = (row.path.clone(), row.dir);
    let icon = match (row.dir, row.open) {
        (true, true) => "▾",
        (true, false) => "▸",
        _ if row.name.ends_with(".rt") => "◆",
        _ => "·",
    };
    rsx! {
        li { role: "none",
            button { class: if selected.get() { "node active" } else { "node" }, style: "{pad}", role: "treeitem", "data-t": "file-{row.path}",
                "aria-expanded": is_dir.then(|| row.open.to_string()),
                onclick: move |_| if is_dir { act!(toggle_dir(rel.clone())); } else { act!(open_file(Some(full.clone()))); },
                onkeydown: {
                    let rel = row.path.clone();
                    move |e: KeyboardEvent| match e.key().to_string().as_str() {
                        "F2" => { e.prevent_default(); RENAME.set(Some(rel.clone())); }
                        "Delete" => { e.prevent_default(); DELETE.set(Some(rel.clone())); }
                        _ => {}
                    }
                },
                span { class: if is_dir { "chev dir" } else { "chev" }, aria_hidden: "true", "{icon}" }
                span { class: "name", "{row.name}" }
            }
        }
    }
}

/// The file or folder (relative path) F2 renames, and the one Delete trashes.
static RENAME: Global<Option<String>> = Global::new(|| None);
static DELETE: Global<Option<String>> = Global::new(|| None);

/// After `from` moved to `to` (or went, `to` None): the editor follows it,
/// and never writes the old path back.
fn follow(from: &str, to: Option<&str>) {
    let Some(open) = untrack(ide).open.clone() else { return };
    let now = match (to, project::moved(&open, from, to.unwrap_or(from))) {
        (_, None) => return,
        (Some(_), moved) => moved,
        (None, Some(_)) => None,
    };
    BUF.set(Buffer::default());
    act!(open_file(now));
}

/// F2: a new name, in the same folder.
#[component]
fn RenameFile() -> View {
    let name = signal(String::new);
    let problem = signal(String::new);
    effect(move || {
        let r = RENAME.get();
        name.set(r.as_deref().map(|r| r.rsplit('/').next().unwrap_or(r).to_string()).unwrap_or_default());
        problem.set(String::new());
        if r.is_some() {
            window::focus("[data-t=renameTo]");
        }
    });
    let close = || RENAME.set(None);
    let rename = move || {
        let Some(rel) = RENAME.get_untracked() else { return };
        let root = PROJ.with_untracked(|p| p.root.clone());
        let (dir, old) = rel.rsplit_once('/').map_or(("", rel.as_str()), |(d, n)| (d, n));
        let new = name.get_untracked().trim().to_string();
        if let Err(e) = project::check_new_name(old, &new) {
            return problem.set(e);
        }
        let (from, to) = (format!("{root}/{rel}"), if dir.is_empty() { format!("{root}/{new}") } else { format!("{root}/{dir}/{new}") });
        if !save() {
            return problem.set("The open file isn't saved yet: close this and choose what to do with it first.".into());
        }
        match sys::rename_path(&from, &to) {
            Ok(()) => {
                follow(&from, Some(&to));
                refresh();
                close();
            }
            Err(e) => problem.set(e),
        }
    };
    rsx! {
        Modal { open: RENAME.get().is_some(), title: rsx! { "Rename" }, onclose: move |_| close(),
            footer: rsx! {
                Button { variant: Variant::Ghost, onclick: move |_| close(), "Cancel" }
                Button { "data-t": "doRename", variant: Variant::Primary, onclick: move |_| rename(), "Rename" }
            },
            Field { label: rsx! { "New name" }, error: problem.get(),
                Input { "data-t": "renameTo", value: name.get(), oninput: move |v: String| name.set(v),
                    onkeydown: move |e: KeyboardEvent| if e.key().to_string() == "Enter" { e.prevent_default(); rename(); } }
            }
        }
    }
}

/// Delete: to the trash, once confirmed.
#[component]
fn DeleteFile() -> View {
    let close = || DELETE.set(None);
    let delete = move || {
        let Some(rel) = DELETE.get_untracked() else { return };
        let path = format!("{}/{rel}", PROJ.with_untracked(|p| p.root.clone()));
        match sys::trash(&path) {
            Ok(()) => {
                follow(&path, None);
                refresh();
                toast(format!("Moved {rel} to the trash."), Tone::Success);
            }
            Err(e) => toast(e, Tone::Error),
        }
        close();
    };
    rsx! {
        Modal { open: DELETE.get().is_some(), title: rsx! { "Delete" }, onclose: move |_| close(),
            footer: rsx! {
                Button { variant: Variant::Ghost, onclick: move |_| close(), "Cancel" }
                Button { "data-t": "doDelete", variant: Variant::Danger, onclick: move |_| delete(), "Move to trash" }
            },
            p { "Move ", code { {DELETE.get().unwrap_or_default()} }, " to the trash? You can restore it from there." }
        }
    }
}

/// A new file in the project, by its path in it.
#[component]
fn NewFile(open: Signal<bool>) -> View {
    let rel = signal(|| "src/".to_string());
    let problem = signal(String::new);
    let close = move || {
        open.set(false);
        rel.set("src/".into());
        problem.set(String::new());
    };
    let create = move || {
        let r = rel.get_untracked().trim().trim_matches('/').to_string();
        if r.is_empty() || r.split('/').any(|p| p.is_empty() || p == "..") {
            problem.set("Give a path inside the project, like src/util.rt.".into());
            return;
        }
        let full = format!("{}/{r}", PROJ.with_untracked(|p| p.root.clone()));
        match sys::new_file(&full) {
            Ok(()) => {
                if let Some((dir, _)) = r.rsplit_once('/')
                    && !part(|c| &c.expanded).with_untracked(|e| e.iter().any(|d| d == dir))
                {
                    act!(toggle_dir(dir.to_string()));
                }
                refresh();
                act!(open_file(Some(full)));
                close();
            }
            Err(e) => toast(e, Tone::Error),
        }
    };
    rsx! {
        Modal { open: open.get(), title: rsx! { "New File" }, onclose: move |_| close(),
            footer: rsx! {
                Button { variant: Variant::Ghost, onclick: move |_| close(), "Cancel" }
                Button { "data-t": "createFile", variant: Variant::Primary, onclick: move |_| create(), "Create" }
            },
            form { onsubmit: move |_| create(),
                Field { label: "Path in the project", error: problem.get(),
                    Input { "data-t": "filePath", value: rel.get(), oninput: move |v: String| rel.set(v) }
                }
            }
        }
    }
}
