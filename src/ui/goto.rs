//! The "go to" box: a file by its name (Ctrl+P), a line (Ctrl+G).
use super::center::{go_to, switch_to};
use super::{BUF, PROJ};
use crate::edit;
use crate::prelude::*;
use aio::kit::{Modal, Tone, toast};
use aio::ui::window;

/// Choices shown at most.
const MOST: usize = 12;

/// Somewhere to go: a file, and the place in it (none: where it was left).
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    label: String,
    file: String,
    at: Option<(usize, usize)>,
}

/// The open box: what is typed, and the chosen row.
#[derive(Clone, Debug, Default, PartialEq)]
struct Asking {
    typed: String,
    sel: usize,
}

static ASKING: Global<Option<Asking>> = Global::new(|| None);

/// Opens the box with `typed` in it: empty for a file, `:` for a line.
pub fn ask(typed: &str) {
    if untrack(ide).current.is_none() {
        return toast("Open a project first.", Tone::Warn);
    }
    ASKING.set(Some(Asking { typed: typed.into(), sel: 0 }));
    window::focus("[data-t=goQuery]");
}

fn choices(a: &Asking) -> Vec<Choice> {
    let (name, at) = edit::asked(&a.typed);
    let open = BUF.with(|b| b.path.clone());
    if name.is_empty() && a.typed.trim_start().starts_with(':') {
        let to = |(l, c)| Choice { label: format!("Line {l}, column {c}"), file: open.clone(), at: Some((l, c)) };
        return at.filter(|_| !open.is_empty()).map(to).into_iter().collect();
    }
    PROJ.with(|p| {
        let mut all: Vec<_> = p.entries.iter().filter(|(_, dir)| !dir).filter_map(|(f, _)| Some((edit::path_rank(f, name)?, f))).collect();
        all.sort();
        all.into_iter().take(MOST).map(|(_, f)| Choice { label: f.clone(), file: format!("{}/{f}", p.root), at }).collect()
    })
}

fn go(c: Choice) {
    ASKING.set(None);
    spawn(async move {
        match c.at {
            Some((line, col)) => go_to(PROJ.with_untracked(|p| p.root.clone()), c.file, line, col).await,
            None => {
                switch_to(c.file).await;
                window::focus("[data-t=code]");
            }
        }
    });
}

#[component]
pub fn GoTo() -> View {
    let asking = memo(|| ASKING.get().unwrap_or_default());
    let all = memo(move || if ASKING.with(Option::is_some) { choices(&asking.get()) } else { vec![] });
    let sel = memo(move || asking.with(|a| a.sel).min(all.with(Vec::len).saturating_sub(1)));
    let step = move |d: isize| {
        let n = all.with_untracked(Vec::len).max(1) as isize;
        let to = (sel.get_untracked() as isize + d).rem_euclid(n) as usize;
        ASKING.update(|a| if let Some(a) = a { a.sel = to });
    };
    rsx! {
        Modal { open: ASKING.get().is_some(), title: rsx! { "Go to" }, onclose: |_| ASKING.set(None),
            div { class: "goto",
                input { class: "query", "data-t": "goQuery", "aria-label": "Go to a file or a line", placeholder: "A file's name, :line, or both (main:12)",
                    value: asking.get().typed,
                    oninput: |e| ASKING.set(Some(Asking { typed: e.value(), sel: 0 })),
                    onkeydown: move |e: KeyboardEvent| match e.key().to_string().as_str() {
                        "ArrowDown" => { e.prevent_default(); step(1); }
                        "ArrowUp" => { e.prevent_default(); step(-1); }
                        "Enter" => { e.prevent_default(); if let Some(c) = all.get_untracked().into_iter().nth(sel.get_untracked()) { go(c); } }
                        _ => {}
                    } }
                ul { role: "listbox", "aria-label": "Places",
                    for (i, c) in all.get().into_iter().enumerate() {
                        li { key: "{c.label}", role: "option", "aria-selected": i == sel.get(), class: if i == sel.get() { "on" } else { "" }, "data-t": "go-{c.label}",
                            onclick: { let c = c.clone(); move |_| go(c.clone()) },
                            "{c.label}" }
                    }
                }
                if all.with(Vec::is_empty) { p { class: "muted small", "Nothing by that name." } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::App;
    use aio::testing::TestUi;

    #[test]
    fn a_file_opens_by_its_name_at_a_line() {
        let d = std::env::temp_dir().join(format!("rtide-goto-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src/main.rt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(d.join("src/other.rt"), "").unwrap();
        let root = d.to_string_lossy().into_owned();
        let mut ui = TestUi::new(App);
        ui.run(move || _ = act!(add_project(root)));
        ui.settle();
        ui.run(|| ask(""));
        ui.type_text("goQuery", "mai:2");
        ui.press("goQuery", "Enter");
        ui.until("the file", || BUF.with_untracked(|b| b.path.ends_with("src/main.rt")));
        let caret = "document.querySelector('[data-t=code]')?.selectionStart";
        let reached = |ui: &mut TestUi, want: &str| {
            for _ in 0..40 {
                if ui.eval(caret).to_string() == want {
                    return;
                }
                ui.wait(std::time::Duration::from_millis(50));
            }
            panic!("caret at {}, not {want}", ui.eval(caret));
        };
        reached(&mut ui, "4");
        ui.run(|| ask(":"));
        ui.type_text("goQuery", "3:2");
        ui.press("goQuery", "Enter");
        reached(&mut ui, "9");
        std::fs::remove_dir_all(d).unwrap();
    }
}
