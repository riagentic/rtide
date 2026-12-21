//! The "go to" box: a file by its name (Ctrl+P), a line (Ctrl+G), or one of
//! a name's definitions (F12).
use super::center::{go_to, switch_to};
use super::{BUF, PROJ, save};
use crate::prelude::*;
use crate::{edit, highlight, symbols, sys};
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
    /// The places to pick from, the typed text narrowing them; `None`: the project's files.
    among: Option<Vec<Choice>>,
}

static ASKING: Global<Option<Asking>> = Global::new(|| None);

/// Opens the box with `typed` in it: empty for a file, `:` for a line.
pub fn ask(typed: &str) {
    if untrack(ide).current.is_none() {
        return toast("Open a project first.", Tone::Warn);
    }
    ASKING.set(Some(Asking { typed: typed.into(), ..Asking::default() }));
    window::focus("[data-t=goQuery]");
}

/// Goes to where the word at the caret is declared; several places are offered.
pub async fn definition() {
    let Ok(sel) = window::selection("[data-t=code]").await else { return };
    let b = BUF.get_untracked();
    if highlight::lang_of(&b.path) != highlight::Lang::Rattle || !b.text.is_char_boundary(sel.start) {
        return;
    }
    let (start, word) = edit::word_at(&b.text, sel.start);
    if word.is_empty() {
        return;
    }
    let root = PROJ.with_untracked(|p| p.root.clone());
    let line = b.text[..start].matches('\n').count() + 1;
    let col = b.text[..start].chars().rev().take_while(|c| *c != '\n').count() + 1;
    if let Some((l, c)) = symbols::local(&b.text, word, line, col) {
        return go_to(root, b.path.clone(), l, c).await;
    }
    // The disk is read: the editor's text goes there first.
    save();
    let call = b.text[start + word.len()..].starts_with('!') && !b.text[start + word.len()..].starts_with("!=");
    let (dir, rattle, w) = (root.clone(), super::rattle_home(), word.to_string());
    let mut found = aio::rt().spawn_blocking(move || sys::definitions(&dir, &rattle, &w, call)).await.unwrap_or_default();
    found.sort_by_key(|(f, _)| *f != b.path);
    let library = sys::library(&super::rattle_home());
    let choice = |(file, s): (String, symbols::Symbol)| {
        let short = file.strip_prefix(&format!("{root}/")).or_else(|| file.strip_prefix(&format!("{library}/"))).unwrap_or(&file).to_string();
        let label = format!("{} {}  {short}:{}", s.kind, s.modules.iter().chain([&s.name]).cloned().collect::<Vec<_>>().join("::"), s.line);
        Choice { label, file, at: Some((s.line, s.col)) }
    };
    match found.len() {
        0 => toast(format!("No definition of {word} in the project or Rattle's library."), Tone::Warn),
        1 => found.into_iter().for_each(|f| go(choice(f))),
        _ => {
            ASKING.set(Some(Asking { among: Some(found.into_iter().map(choice).collect()), ..Asking::default() }));
            window::focus("[data-t=goQuery]");
        }
    }
}

fn choices(a: &Asking) -> Vec<Choice> {
    if let Some(among) = &a.among {
        let typed = a.typed.trim().to_lowercase();
        return among.iter().filter(|c| c.label.to_lowercase().contains(&typed)).cloned().collect();
    }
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
                input { class: "query", "data-t": "goQuery", "aria-label": "Go to a file or a line", placeholder: if asking.with(|a| a.among.is_some()) { "Type to narrow these" } else { "A file's name, :line, or both (main:12)" },
                    value: asking.get().typed,
                    oninput: |e| ASKING.update(|a| if let Some(a) = a { (a.typed, a.sel) = (e.value(), 0) }),
                    onkeydown: move |e: KeyboardEvent| match e.key().to_string().as_str() {
                        "ArrowDown" => { e.prevent_default(); step(1); }
                        "ArrowUp" => { e.prevent_default(); step(-1); }
                        "Enter" => { e.prevent_default(); if let Some(c) = all.get_untracked().into_iter().nth(sel.get_untracked()) { go(c); } }
                        _ => {}
                    } }
                ul { role: "listbox", "aria-label": "Places",
                    for (i, c) in all.get().into_iter().enumerate() {
                        li { key: "{i} {c.label}", role: "option", "aria-selected": i == sel.get(), class: if i == sel.get() { "on" } else { "" }, "data-t": "go-{c.label}",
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
    fn f12_goes_to_a_definition_or_offers_them() {
        let d = std::env::temp_dir().join(format!("rtide-def-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src/main.rt"), "fn main() { area(); twice(); }").unwrap();
        std::fs::write(d.join("src/a.rt"), "\nfn area() {}\nfn twice() {}").unwrap();
        std::fs::write(d.join("src/b.rt"), "fn twice() {}").unwrap();
        let root = d.to_string_lossy().into_owned();
        let main = format!("{root}/src/main.rt");
        let mut ui = TestUi::new(App);
        ui.run(move || _ = act!(add_project(root)));
        let look = |ui: &mut TestUi, at: usize| {
            let m = main.clone();
            ui.run(move || _ = spawn(switch_to(m)));
            ui.until("main", || BUF.with_untracked(|b| b.path.ends_with("main.rt")));
            ui.settle();
            ui.eval(&format!("const f=document.querySelector('[data-t=code]');f.focus();f.setSelectionRange({at},{at}); true").replace("const f", "var f"));
            ui.press("code", "F12");
        };
        look(&mut ui, 14);
        ui.until("the one place", || BUF.with_untracked(|b| b.path.ends_with("a.rt")));
        look(&mut ui, 22);
        ui.until("the two places", || ASKING.with_untracked(|a| a.as_ref().is_some_and(|a| a.among.as_ref().is_some_and(|c| c.len() == 2))));
        ui.type_text("goQuery", "b.rt");
        ui.press("goQuery", "Enter");
        ui.until("the picked one", || BUF.with_untracked(|b| b.path.ends_with("b.rt")));
        std::fs::remove_dir_all(d).unwrap();
    }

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
                if ui.eval(caret).to_string().as_str() == want {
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
