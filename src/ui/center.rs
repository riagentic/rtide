//! The middle: the editor over the output of the last job.
use super::buffer::TroubleBar;
use super::{BUF, INPUT, JOB, NEW_PROJECT, ENDED, PROBLEMS, PROJ, TESTS, give, load, run_test, save, stop_job};
use crate::edit;
use crate::highlight::{self, Lang};
use crate::prelude::*;
use crate::sys;
use aio::kit::{Alert, Button, CodeArea, EmptyState, Size, Tone, Variant, toast};
use aio::ui::window;

/// The editor's text field, for the window's selection helpers.
const FIELD: &str = "[data-t=code]";
const TAB: usize = 4;

/// An open completion list: its words, the chosen one, the word it
/// replaces (bytes) and where it shows (px, in the window).
#[derive(Clone, Debug, Default, PartialEq)]
struct Comp {
    items: Vec<String>,
    sel: usize,
    start: usize,
    end: usize,
    x: f64,
    y: f64,
}

static COMP: Global<Option<Comp>> = Global::new(|| None);
/// The find bar's query, while it is open.
static FIND: Global<Option<String>> = Global::new(|| None);
/// What replaces it, while the bar offers that (Ctrl+H).
static REPLACE: Global<Option<String>> = Global::new(|| None);

fn close_find() {
    FIND.set(None);
    REPLACE.set(None);
    window::focus(FIELD);
}

/// The editor's new text; the marks under the edit move with their lines.
fn typed(text: String) {
    let (path, old) = BUF.with_untracked(|b| (b.path.clone(), b.text.clone()));
    if PROBLEMS.with_untracked(|all| all.iter().any(|p| p.path == path)) {
        PROBLEMS.update(|all| {
            for p in all.iter_mut().filter(|p| p.path == path) {
                p.line = edit::moved_line(&old, &text, p.line);
            }
        });
    }
    BUF.update(|b| b.text = text);
}

/// What the panel under the editor shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Below {
    Output,
    Problems,
    Tests,
}

static BELOW: Global<Below> = Global::new(|| Below::Output);

/// The caret's place in the window, under its line: the field draws its
/// text in a monospaced font, so line and column give it.
const CARET_JS: &str = "const t=document.querySelector('[data-t=code]');if(!t)return [0,0];const s=getComputedStyle(t);\
const b=t.value.slice(0,t.selectionStart),line=b.split('\\n').length-1,col=b.length-b.lastIndexOf('\\n')-1;\
const m=document.createElement('span');m.style.cssText='position:absolute;visibility:hidden;white-space:pre;font:'+s.font;\
m.textContent='0000000000';document.body.appendChild(m);const w=m.getBoundingClientRect().width/10;m.remove();\
const r=t.getBoundingClientRect(),lh=parseFloat(s.lineHeight)||16;\
return [r.left+parseFloat(s.paddingLeft)+col*w-t.scrollLeft,r.top+parseFloat(s.paddingTop)+(line+1)*lh-t.scrollTop];";

/// Scrolls the editor so the caret's line shows.
const SHOW_CARET_JS: &str = "const t=document.querySelector('[data-t=code]');if(!t)return;const b=t.closest('.aio-code')||t;\
const lh=parseFloat(getComputedStyle(t).lineHeight)||16,line=t.value.slice(0,t.selectionStart).split('\\n').length-1;\
const y=line*lh;if(y<b.scrollTop||y>b.scrollTop+b.clientHeight-2*lh)b.scrollTop=Math.max(0,y-b.clientHeight/2);";

fn lang_now() -> Lang {
    highlight::lang_of(&BUF.with_untracked(|b| b.path.clone()))
}

fn comment_prefix(lang: Lang) -> &'static str {
    match lang {
        Lang::Antt => "-- ",
        Lang::Bazel => "# ",
        _ => "// ",
    }
}

/// Offers what completes the word before the caret; `asked` (Ctrl+Space)
/// offers from one letter, typing from two.
async fn complete(asked: bool) {
    let Ok(sel) = window::selection(FIELD).await else { return };
    let text = BUF.with_untracked(|b| b.text.clone());
    if sel.start != sel.end || sel.end > text.len() || !text.is_char_boundary(sel.end) {
        return COMP.set(None);
    }
    let (start, word) = edit::word_before(&text, sel.end);
    if word.len() < if asked { 1 } else { 2 } {
        return COMP.set(None);
    }
    let rest = format!("{}{}", &text[..start], &text[sel.end..]);
    let items = edit::completions(&rest, word, highlight::keywords(lang_now()), 8);
    if items.is_empty() {
        return COMP.set(None);
    }
    let (x, y) = eval(CARET_JS).join::<(f64, f64)>().await.unwrap_or_default();
    COMP.set(Some(Comp { items, sel: 0, start, end: sel.end, x, y }));
}

/// Puts the chosen completion in place of the word.
async fn accept(i: Option<usize>) {
    let Some(c) = COMP.get_untracked() else { return };
    COMP.set(None);
    let Some(word) = c.items.get(i.unwrap_or(c.sel)) else { return };
    _ = window::set_selection(FIELD, TextSelection { start: c.start, end: c.end, backward: false }).await;
    _ = window::insert_text(FIELD, word).await;
}

async fn enter() {
    let Ok(sel) = window::selection(FIELD).await else { return };
    let text = BUF.with_untracked(|b| b.text.clone());
    let at = sel.start.min(text.len());
    _ = window::insert_text(FIELD, &edit::newline(&text, at, TAB)).await;
}

/// `}` on an indent-only line: one level back.
async fn close_brace() {
    let Ok(sel) = window::selection(FIELD).await else { return };
    let text = BUF.with_untracked(|b| b.text.clone());
    let at = sel.start.min(text.len());
    match edit::close_brace(&text, at, TAB) {
        Some((from, to, out)) => {
            _ = window::set_selection(FIELD, TextSelection { start: from, end: to, backward: false }).await;
            _ = window::insert_text(FIELD, &out).await;
        }
        None => _ = window::insert_text(FIELD, "}").await,
    }
}

async fn comment() {
    let Ok(sel) = window::selection(FIELD).await else { return };
    let text = BUF.with_untracked(|b| b.text.clone());
    let (from, to, out) = edit::toggle_comment(&text, sel.start.min(text.len()), sel.end.min(text.len()), comment_prefix(lang_now()));
    _ = window::set_selection(FIELD, TextSelection { start: from, end: to, backward: false }).await;
    _ = window::insert_text(FIELD, &out).await;
    _ = window::set_selection(FIELD, TextSelection { start: from, end: from + out.len(), backward: false }).await;
}

/// Selects the next match of the find bar's query, after the selection.
async fn find_next() {
    let Some(q) = FIND.get_untracked() else { return };
    let from = window::selection(FIELD).await.map_or(0, |s| s.end);
    let text = BUF.with_untracked(|b| b.text.clone());
    match edit::find_next(&text, &q, from) {
        Some((start, end)) => {
            _ = window::set_selection(FIELD, TextSelection { start, end, backward: false }).await;
            _ = eval(SHOW_CARET_JS).join::<Option<bool>>().await;
        }
        None if !q.is_empty() => toast(format!("\"{q}\" isn't in this file."), Tone::Warn),
        None => {}
    }
}

/// Where the caret and the scroll were in each file this session.
static VIEWS: Global<std::collections::HashMap<String, (TextSelection, f64)>> = Global::new(Default::default);

const SCROLL_JS: &str = "return document.querySelector('[data-t=code]')?.closest('.aio-code')?.scrollTop??0;";

/// Keeps the open file's caret and scroll, for when it is back.
async fn remember() {
    let path = BUF.with_untracked(|b| b.path.clone());
    let Ok(sel) = window::selection(FIELD).await else { return };
    let top = eval(SCROLL_JS).join::<f64>().await.unwrap_or(0.0);
    VIEWS.update(|v| _ = v.insert(path, (sel, top)));
}

/// Shows a file of the open project, where it was left.
pub async fn switch_to(file: String) {
    if BUF.with_untracked(|b| b.path == file) {
        return;
    }
    remember().await;
    act!(open_file(Some(file.clone())));
    load(Some(&file));
    shown_again(&file).await;
}

/// Closes a tab; the one that takes its place shows where it was left.
async fn close_tab(file: String) {
    remember().await;
    act!(close_tab(file));
    let open = untrack(ide).open.clone();
    load(open.as_deref());
    if let Some(f) = open {
        shown_again(&f).await;
    }
}

/// Puts the caret and the scroll back, once `file` is in the editor.
async fn shown_again(file: &str) {
    COMP.set(None);
    if BUF.with_untracked(|b| b.path != file || b.error.is_some()) {
        return;
    }
    let (sel, top) = VIEWS.with_untracked(|v| v.get(file).cloned()).unwrap_or((TextSelection { start: 0, end: 0, backward: false }, 0.0));
    window::next_frame().await;
    let len = BUF.with_untracked(|b| b.text.len());
    _ = window::set_selection(FIELD, TextSelection { start: sel.start.min(len), end: sel.end.min(len), ..sel }).await;
    window::scroll_to(".editor .aio-code", 0.0, top);
}

/// The files' tabs: a click shows one, × or the middle button closes it.
#[component]
fn FileTabs() -> View {
    let tabs = part(|c| &c.tabs);
    let open = part(|c| &c.open);
    let dirty = memo(|| BUF.with(|b| b.dirty()));
    let root = memo(|| PROJ.with(|p| p.root.clone()));
    // An open file from before there were tabs shows as one.
    let all = memo(move || {
        let mut all = tabs.get();
        all.extend(open.get().filter(|o| !all.contains(o)));
        all
    });
    rsx! {
        div { class: "filetabs", role: "tablist", "aria-label": "Open files",
            for f in all.get() {
                {
                    let on = open.with(|o| o.as_deref() == Some(f.as_str()));
                    let shown = f.strip_prefix(&format!("{}/", root.get())).unwrap_or(&f).to_string();
                    let name = f.rsplit('/').next().unwrap_or(&f).to_string();
                    let (show, middle, close) = (f.clone(), f.clone(), f.clone());
                    rsx! {
                        div { key: "{f}", class: if on { "filetab on" } else { "filetab" },
                            onauxclick: move |e| if e.trigger_button() == Some(MouseButton::Auxiliary) { _ = spawn(close_tab(middle.clone())); },
                            button { role: "tab", "aria-selected": on, title: "{shown}", "data-t": "tab-{shown}", onclick: move |_| _ = spawn(switch_to(show.clone())),
                                "{name}"
                                if on && dirty.get() { span { class: "dirty", title: "Unsaved changes", " ●" } }
                            }
                            button { class: "x", "aria-label": "Close {name}", title: "Close (Ctrl+W)", "data-t": "close-{shown}", onclick: move |_| _ = spawn(close_tab(close.clone())), "×" }
                        }
                    }
                }
            }
        }
    }
}

/// Closes the open file's tab (Ctrl+W).
pub fn close_open() {
    if let Some(f) = untrack(ide).open.clone() {
        spawn(close_tab(f));
    }
}

/// Opens `file` of the project in `root` with the caret at a line and column.
pub async fn go_to(root: String, file: String, line: usize, col: usize) {
    if untrack(ide).current.as_deref() != Some(root.as_str()) {
        act!(select(root));
    }
    remember().await;
    act!(open_file(Some(file.clone())));
    load(Some(&file));
    // Not there: what was open couldn't be saved, or this can't be read.
    if BUF.with_untracked(|b| b.path != file || b.error.is_some()) {
        return;
    }
    COMP.set(None);
    window::focus(FIELD);
    window::next_frame().await;
    let at = BUF.with_untracked(|b| edit::offset(&b.text, line, col));
    _ = window::set_selection(FIELD, TextSelection { start: at, end: at, backward: false }).await;
    _ = eval(SHOW_CARET_JS).join::<Option<bool>>().await;
}

/// Ctrl+H: the find bar, with what to replace it by.
pub fn open_replace() {
    FIND.update(|f| _ = f.get_or_insert_default());
    REPLACE.update(|r| _ = r.get_or_insert_default());
    window::focus("[data-t=findQuery]");
}

/// Text in place of `start..end`, as typed: Ctrl+Z takes it back. That needs
/// the field focused; the replace box gets the focus again after.
async fn put(start: usize, end: usize, text: &str) {
    if BUF.with_untracked(|b| b.read_only) {
        return;
    }
    window::focus(FIELD);
    window::next_frame().await;
    _ = window::set_selection(FIELD, TextSelection { start, end, backward: false }).await;
    _ = window::insert_text(FIELD, text).await;
    window::focus("[data-t=replaceWith]");
}

/// Replaces the match that is selected and goes to the next; none is
/// selected yet: only goes there.
async fn replace_next() {
    let (Some(q), Some(with)) = (FIND.get_untracked(), REPLACE.get_untracked()) else { return };
    let Ok(sel) = window::selection(FIELD).await else { return };
    let text = BUF.with_untracked(|b| b.text.clone());
    if !q.is_empty() && text.get(sel.start..sel.end) == Some(q.as_str()) {
        put(sel.start, sel.end, &with).await;
        window::next_frame().await;
    }
    find_next().await;
}

async fn replace_all() {
    let (Some(q), Some(with)) = (FIND.get_untracked(), REPLACE.get_untracked()) else { return };
    let text = BUF.with_untracked(|b| b.text.clone());
    let n = if q.is_empty() { 0 } else { text.matches(&q).count() };
    if n > 0 {
        put(0, text.len(), &text.replace(&q, &with)).await;
    }
    toast(format!("{n} replaced"), if n > 0 { Tone::Success } else { Tone::Warn });
}

/// The editor's keys: the completion list's, then Enter's indent, Ctrl+/,
/// Ctrl+Space and Ctrl+F. Decided at once, so the field's own action can be
/// stopped (a window waits for the answer to a keydown).
fn on_key(e: KeyboardEvent) {
    let (key, code) = (e.key().to_string(), e.code().to_string());
    let m = e.modifiers();
    let ctrl = m.ctrl() || m.meta();
    let open = COMP.with_untracked(Option::is_some);
    // The field itself refuses typing; what this view does to the text too.
    let edits = matches!(key.as_str(), "Enter" | "}") || ctrl && matches!(code.as_str(), "Slash" | "Space" | "KeyH");
    if edits && BUF.with_untracked(|b| b.read_only) {
        return e.prevent_default();
    }
    let step = |d: isize| COMP.update(|c| if let Some(c) = c { c.sel = (c.sel as isize + d).rem_euclid(c.items.len() as isize) as usize });
    match key.as_str() {
        "ArrowDown" if open => step(1),
        "ArrowUp" if open => step(-1),
        "Enter" if open => _ = spawn(accept(None)),
        "Escape" if open => COMP.set(None),
        "Enter" if !ctrl => _ = spawn(enter()),
        "}" if !ctrl => _ = spawn(close_brace()),
        _ if ctrl && code == "Slash" => _ = spawn(comment()),
        // The window's claims miss Ctrl+letter typed here: the field takes them.
        _ if ctrl && code == "KeyS" => _ = save(),
        // A dev run's F12 is the window's own (DevTools): Ctrl+B does it there.
        "F12" => _ = spawn(super::goto::definition()),
        _ if ctrl && code == "KeyB" => _ = spawn(super::goto::definition()),
        _ if ctrl && code == "KeyP" => super::goto::ask(""),
        _ if ctrl && code == "KeyG" => super::goto::ask(":"),
        _ if ctrl && code == "KeyW" => close_open(),
        _ if ctrl && code == "KeyN" => NEW_PROJECT.set(true),
        _ if ctrl && code == "Space" => _ = spawn(complete(true)),
        _ if ctrl && m.shift() && code == "KeyF" => super::left::open_search(),
        _ if ctrl && code == "KeyF" => {
            FIND.update(|f| if f.is_none() { *f = Some(String::new()) });
            window::focus("[data-t=findQuery]");
        }
        _ if ctrl && code == "KeyH" => open_replace(),
        _ => {
            if open && matches!(key.as_str(), "ArrowLeft" | "ArrowRight" | "Home" | "End" | "PageUp" | "PageDown") {
                COMP.set(None);
            }
            return;
        }
    }
    e.prevent_default();
}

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
    let locked = memo(|| BUF.with(|b| b.read_only));
    let lang = memo(move || highlight::lang_of(&path.get()));
    let spans = memo(move || text.with(|t| highlight::spans(t, lang.get())));
    let shown = memo(move || {
        let root = PROJ.with(|p| p.root.clone());
        path.with(|p| p.strip_prefix(&format!("{root}/")).unwrap_or(p).to_string())
    });
    let find = memo(|| FIND.get());
    let finding = memo(|| FIND.with(Option::is_some));
    let replacing = memo(|| REPLACE.with(Option::is_some));
    let here = memo(move || path.with(|p| PROBLEMS.with(|all| all.iter().filter(|x| x.path == *p && x.line > 0).cloned().collect::<Vec<_>>())));
    let marks = memo(move || {
        let q = find.get().unwrap_or_default();
        let found = text.with(|t| edit::lines_with(t, &q)).into_iter().map(|l| (l, "found".to_string()));
        // A line has one mark: an error's before a warning's.
        let mut wrong = std::collections::BTreeMap::new();
        for p in here.get() {
            *wrong.entry(p.line - 1).or_insert(false) |= p.error;
        }
        found.chain(wrong.into_iter().map(|(l, e)| (l, if e { "error" } else { "warning" }.to_string()))).collect::<Vec<_>>()
    });
    let comp = memo(|| COMP.get());
    let kind = memo(move || match lang.get() {
        Lang::Rattle => "Rattle",
        Lang::Antt => "AnTT",
        Lang::Bazel => "Bazel",
        Lang::Plain => "Text",
    });
    rsx! {
        section { class: "editor",
            FileTabs {}
            if path.with(String::is_empty) {
                EmptyState { "data-t": "noFile", icon: rsx! { "◆" }, title: rsx! { "No file open" },
                    description: rsx! { "Pick a file in the Files tab. ⌘S saves, F5 runs the project." } }
            } else {
                header { class: "tabbar",
                    span { class: "file", "data-t": "fileName", "{shown}" }
                    if dirty.get() { span { class: "dirty", title: "Unsaved changes", "●" } }
                    span { class: "grow" }
                    if locked.get() { span { class: "lang", "data-t": "readOnly", title: "Part of Rattle's own library", "Read only" } }
                    span { class: "lang", "{kind}" }
                    Button { "data-t": "save", size: Size::Sm, variant: Variant::Ghost, disabled: !dirty.get(), onclick: |_| _ = save(), "Save" }
                }
                // Open or not, never the text: the box being typed in stays the same one.
                if finding.get() {
                    div { class: "findbar",
                        input { "data-t": "findQuery", "aria-label": "Find", placeholder: "Find (Enter: next, Esc: close)", value: find.get().unwrap_or_default(),
                            oninput: move |e| FIND.set(Some(e.value())),
                            onkeydown: move |e| match e.key().to_string().as_str() {
                                "Enter" => { e.prevent_default(); _ = spawn(find_next()); }
                                "Escape" => { e.prevent_default(); close_find(); }
                                _ => {}
                            } }
                        span { class: "muted small", "data-t": "findCount", {format!("{} line(s)", text.with(|t| edit::lines_with(t, &find.get().unwrap_or_default()).len()))} }
                        Button { size: Size::Sm, variant: Variant::Ghost, "aria-label": "Close find", onclick: |_| close_find(), "✕" }
                    }
                    if replacing.get() {
                        div { class: "findbar",
                            input { "data-t": "replaceWith", "aria-label": "Replace with", placeholder: "Replace with (Enter: this one and go on)", value: REPLACE.get().unwrap_or_default(),
                                oninput: move |e| REPLACE.set(Some(e.value())),
                                onkeydown: move |e| match e.key().to_string().as_str() {
                                    "Enter" => { e.prevent_default(); _ = spawn(replace_next()); }
                                    "Escape" => { e.prevent_default(); close_find(); }
                                    _ => {}
                                } }
                            Button { "data-t": "replaceOne", size: Size::Sm, variant: Variant::Ghost, onclick: |_| _ = spawn(replace_next()), "Replace" }
                            Button { "data-t": "replaceAll", size: Size::Sm, variant: Variant::Ghost, onclick: |_| _ = spawn(replace_all()), "All" }
                        }
                    }
                }
                TroubleBar {}
                if let Some(e) = error.get() {
                    Alert { tone: Tone::Warn, title: rsx! { "Can't open this file" }, "{e}" }
                } else {
                    div { class: "codebox", onpointerup: |e: PointerEvent| if e.modifiers().ctrl() || e.modifiers().meta() { _ = spawn(super::goto::definition()); },
                    CodeArea { "data-t": "code", class: "code", value: text.get(), spans: spans.get(), marks: marks.get(), tab_size: TAB as u32,
                        spellcheck: "false", "aria-label": "Editor",
                        // Enter and } are always this view's (indent), even when its answer comes late.
                        "data-aio-prevent": "Enter }",
                        onkeydown: on_key,
                        "readonly": locked.get(),
                        oninput: |v: String| {
                            typed(v);
                            _ = spawn(complete(false));
                        } }
                    }
                    if let Some(c) = comp.get() {
                        ul { class: "complete", role: "listbox", "data-t": "completions", style: "left: {c.x}px; top: {c.y}px",
                            for (i, w) in c.items.iter().cloned().enumerate() {
                                li { key: "{w}", role: "option", "aria-selected": i == c.sel, class: if i == c.sel { "on" } else { "" },
                                    "data-t": "completion-{w}",
                                    onpointerdown: move |e| { e.prevent_default(); _ = spawn(accept(Some(i))); },
                                    "{w}" }
                            }
                        }
                    }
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
            _ => ("", String::new()),
        })
    });
    let running = memo(|| JOB.with(|j| j.running));
    let reads = memo(|| INPUT.with(Option::is_some));
    rsx! {
        if !collapsed.get() {
            div { class: "drag row", "data-t": "dragOutput", "aria-hidden": "true",
                onpointerdown: move |e| super::start_drag(crate::layout::Edge::Output, e.client_coordinates().y) }
        }
        section { class: if collapsed.get() { "output collapsed" } else { "output" },
            header { class: "tabbar",
                button { class: "icon-btn", "aria-label": "Show or hide the output", onclick: move |_| collapsed.set(!collapsed.get()),
                    if collapsed.get() { "▸" } else { "▾" } }
                div { class: "switch", role: "tablist", "aria-label": "Panel",
                    for (b, name) in [(Below::Output, "Output"), (Below::Problems, "Problems"), (Below::Tests, "Tests")] {
                        button { key: "{name}", role: "tab", "aria-selected": BELOW.get() == b, "data-t": "below{name}",
                            class: if BELOW.get() == b { "on" } else { "" },
                            onclick: move |_| { BELOW.set(b); collapsed.set(false); },
                            "{name}"
                            {
                                let bad = match b {
                                    Below::Output => 0,
                                    Below::Problems => PROBLEMS.with(Vec::len),
                                    Below::Tests => ENDED.with(|e| e.values().flatten().count()),
                                };
                                rsx! { if bad > 0 { span { class: "count", "{bad}" } } }
                            }
                        }
                    }
                }
                span { class: "state {head.get().0}" }
                span { class: "file", "data-t": "outputTitle", "{head.get().1}" }
                span { class: "grow" }
                if running.get() {
                    Button { "data-t": "stopOutput", size: Size::Sm, variant: Variant::Danger, onclick: |_| stop_job(), "Stop" }
                }
                Button { "data-t": "clearOutput", size: Size::Sm, variant: Variant::Ghost, disabled: running.get(),
                    onclick: |_| JOB.update(|j| { j.lines.clear(); j.outcome = None; j.label.clear(); }), "Clear" }
            }
            if !collapsed.get() && BELOW.get() == Below::Problems {
                Problems {}
            } else if !collapsed.get() && BELOW.get() == Below::Tests {
                Tests {}
            } else if !collapsed.get() {
                div { class: "log", "data-t": "log", role: "log",
                    for (i, (l, err)) in lines.get().into_iter().enumerate() {
                        LogLine { key: "{dropped.get() + i}", text: l, err, last: i + 1 == lines.with(Vec::len) }
                    }
                }
                if reads.get() { JobInput {} }
            }
        }
    }
}

/// The project's tests and how each ended: ▶ runs one, its name goes to it.
#[component]
fn Tests() -> View {
    let root = memo(|| PROJ.with(|p| p.root.clone()));
    let running = memo(|| JOB.with(|j| j.running));
    rsx! {
        div { class: "log", "data-t": "tests",
            if TESTS.with(Vec::is_empty) {
                p { class: "muted", "No tests. Put #[test] over a function, in a package with a rattle_test." }
            }
            for t in TESTS.get() {
                {
                    let (r, file) = (root.get(), format!("{}/{}", root.get(), t.path));
                    let ended = ENDED.with(|e| e.get(&t.name).cloned());
                    let (class, mark, said) = match &ended {
                        None => ("row", "·", "Not run".to_string()),
                        Some(None) => ("row ok", "✓", "Passed".to_string()),
                        Some(Some(why)) => ("row err", "✗", why.clone()),
                    };
                    let (name, one) = (t.name.clone(), t.clone());
                    rsx! {
                        div { key: "{t.name}", class: "{class}", "data-t": "test-{name}",
                            span { role: "img", "aria-label": "{said}", "{mark}" }
                            button { class: "run", disabled: running.get(), title: "Run this test", "aria-label": "Run {name}", "data-t": "runTest-{name}", onclick: move |_| run_test(&one), "▶" }
                            button { class: "grow", title: "Go to it", onclick: move |_| _ = spawn(go_to(r.clone(), file.clone(), t.line, t.col)), "{name}" }
                            if class == "row err" { span { class: "muted", "{said}" } }
                        }
                    }
                }
            }
        }
    }
}

/// The running program's input, a line at a time.
#[component]
fn JobInput() -> View {
    let line = signal(String::new);
    let send = move || {
        give(Some(line.get_untracked()));
        line.set(String::new());
    };
    rsx! {
        div { class: "findbar input",
            input { "data-t": "jobInput", "aria-label": "Input for the program", placeholder: "Type for the program (Enter: send)", value: line.get(),
                oninput: move |e| line.set(e.value()),
                onkeydown: move |e| if e.key().to_string() == "Enter" { e.prevent_default(); send(); } }
            Button { "data-t": "endInput", size: Size::Sm, variant: Variant::Ghost, title: "No more input (Ctrl+D in a terminal)", onclick: |_| give(None), "End input" }
        }
    }
}

/// What the last job found wrong: a click goes there.
#[component]
fn Problems() -> View {
    let root = memo(|| PROJ.with(|p| p.root.clone()));
    rsx! {
        div { class: "log", "data-t": "problems",
            if PROBLEMS.with(Vec::is_empty) {
                p { class: "muted", "No problems. Build, Run or Test lists the errors it finds here." }
            }
            for (i, p) in PROBLEMS.get().into_iter().enumerate() {
                {
                    let r = root.get();
                    let shown = p.path.strip_prefix(&format!("{r}/")).unwrap_or(&p.path).to_string();
                    rsx! {
                        button { key: "{i}", class: if p.error { "row err" } else { "row warn" }, "data-t": "problem",
                            onclick: { let p = p.clone(); move |_| _ = spawn(go_to(r.clone(), p.path.clone(), p.line, p.col)) },
                            span { "aria-label": if p.error { "Error" } else { "Warning" }, if p.error { "✗" } else { "⚠" } }
                            span { class: "grow", "{p.message}" }
                            span { class: "muted", "{shown}:{p.line}:{p.col}" }
                        }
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
    let root = JOB.with_untracked(|j| j.cwd.clone());
    // A Rattle fix runs elsewhere: only a listed project's files open.
    let listed = untrack(ide).projects.contains(&root);
    let place = edit::place(&text).filter(|_| listed).and_then(|p| Some((sys::project_file(&root, &p.path)?, p)));
    rsx! {
        div { class: "line {class}", "data-aio-reveal": last.then(|| "end".to_string()),
            if let Some((file, p)) = place {
                {text[..p.from].to_string()}
                button { class: "place", "data-t": "place", title: "Go to this line",
                    onclick: move |_| _ = spawn(go_to(root.clone(), file.clone(), p.line, p.col)),
                    {text[p.from..p.to].to_string()} }
                {text[p.to..].to_string()}
            } else {
                "{text}"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{App, run_job};
    use aio::testing::TestUi;

    #[test]
    fn a_click_on_an_errors_place_puts_the_caret_there() {
        let d = std::env::temp_dir().join(format!("rtide-place-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        let text = format!("{}    let ż = bad;\n", "// a line\n".repeat(200));
        std::fs::write(d.join("src/main.rt"), &text).unwrap();
        let root = d.to_string_lossy().into_owned();
        let mut ui = TestUi::new(App);
        let r = root.clone();
        ui.run(move || _ = act!(add_project(r)));
        let say = "echo 'error: nothing named `bad`'; echo ' --> src/main.rt:201:13'; echo ' --> src/none.rt:1:1'";
        let r = root.clone();
        ui.run(move || run_job("Build".into(), "sh", vec!["-c".into(), say.into()], r, false, || {}));
        ui.until("the job to end", || !JOB.get_untracked().running);
        ui.settle();
        assert_eq!(ui.count("[data-t=place]"), 1, "only a file that is there");
        assert_eq!(ui.text("place"), "src/main.rt:201:13");
        // The test page is as tall as its content: a small editor scrolls.
        ui.eval("document.head.insertAdjacentHTML('beforeend', '<style>.editor .code { max-height: 300px }</style>'); true");
        assert_eq!(ui.count(".aio-code__line.error"), 0, "nothing open yet");
        ui.click("place");
        let want = text[..text.find("bad").unwrap()].encode_utf16().count() as u64;
        let caret = "(()=>{const t=document.querySelector('[data-t=code]');return t?[t.selectionStart,document.activeElement===t,(t.closest('.aio-code')||t).scrollTop>0]:null})()";
        let mut got = ui.eval(caret).to_string();
        for _ in 0..40 {
            if got == format!("[{want},true,true]") {
                break;
            }
            ui.wait(std::time::Duration::from_millis(50));
            got = ui.eval(caret).to_string();
        }
        assert_eq!(got, format!("[{want},true,true]"), "caret, focus, scrolled");
        assert_eq!(ui.count(".aio-code__line.error"), 1);
        ui.run(|| typed(format!("// new\n{}", BUF.with_untracked(|b| b.text.clone()))));
        ui.click("belowProblems");
        assert_eq!(ui.count("[data-t=problem]"), 1);
        assert!(ui.text("problem").contains("nothing named `bad`") && ui.text("problem").contains("src/main.rt:202:13"), "{}", ui.text("problem"));
        ui.click("problem");
        ui.click("belowOutput");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn replace_one_then_all_and_undo() {
        let d = std::env::temp_dir().join(format!("rtide-replace-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("a.rt").to_string_lossy().into_owned();
        std::fs::write(&file, "żab ab ab").unwrap();
        let mut ui = TestUi::new(App);
        ui.run(move || _ = act!(open_file(Some(file))));
        ui.settle();
        ui.run(open_replace);
        ui.type_text("findQuery", "ab");
        ui.type_text("replaceWith", "x");
        ui.eval("document.querySelector('[data-t=code]').setSelectionRange(0, 0); true");
        let text = |want: &'static str| move || BUF.with_untracked(|b| b.text == want);
        ui.click("replaceOne");
        ui.settle();
        assert_eq!(ui.read(&BUF).text, "żab ab ab", "the first click only finds it");
        ui.click("replaceOne");
        ui.until("one replaced", text("żx ab ab"));
        ui.settle();
        ui.click("replaceAll");
        ui.until("all replaced", text("żx x x"));
        ui.eval("document.querySelector('[data-t=code]').focus(); document.execCommand('undo'); true");
        ui.until("the undo", text("żx ab ab"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_tab_comes_back_where_it_was_left() {
        let d = std::env::temp_dir().join(format!("rtide-tabs-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let path = |n: &str| d.join(n).to_string_lossy().into_owned();
        for n in ["a.rt", "b.rt"] {
            std::fs::write(path(n), format!("{n} and more")).unwrap();
        }
        let mut ui = TestUi::new(App);
        let (root, a, b) = (d.to_string_lossy().into_owned(), path("a.rt"), path("b.rt"));
        ui.run(move || _ = act!(add_project(root)));
        ui.run(move || _ = act!(open_file(Some(a))));
        ui.settle();
        ui.eval("document.querySelector('[data-t=code]').setSelectionRange(4, 6); true");
        ui.run(move || _ = spawn(switch_to(b)));
        ui.until("b", || BUF.with_untracked(|b| b.text.starts_with("b.rt")));
        ui.click("tab-a.rt");
        ui.until("a", || BUF.with_untracked(|b| b.text.starts_with("a.rt")));
        let at = "(()=>{const t=document.querySelector('[data-t=code]');return [t.selectionStart,t.selectionEnd]})()";
        for _ in 0..40 {
            if ui.eval(at).to_string() == "[4,6]" {
                break;
            }
            ui.wait(std::time::Duration::from_millis(50));
        }
        assert_eq!(ui.eval(at).to_string(), "[4,6]");
        ui.click("close-a.rt");
        ui.until("b again", || BUF.with_untracked(|b| b.text.starts_with("b.rt")));
        ui.run(close_open);
        ui.until("nothing open", || BUF.with_untracked(|b| b.path.is_empty()));
        assert!(ui.present("noFile"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
