//! The middle: the editor over the output of the last job.
use super::buffer::TroubleBar;
use super::{BUF, JOB, NEW_PROJECT, PROJ, load, save, stop_job};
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

/// Opens `file` of the project in `root` with the caret at a line and column.
async fn go_to(root: String, file: String, line: usize, col: usize) {
    if untrack(ide).current.as_deref() != Some(root.as_str()) {
        act!(select(root));
    }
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

/// The editor's keys: the completion list's, then Enter's indent, Ctrl+/,
/// Ctrl+Space and Ctrl+F. Decided at once, so the field's own action can be
/// stopped (a window waits for the answer to a keydown).
fn on_key(e: KeyboardEvent) {
    let (key, code) = (e.key().to_string(), e.code().to_string());
    let m = e.modifiers();
    let ctrl = m.ctrl() || m.meta();
    let open = COMP.with_untracked(Option::is_some);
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
        _ if ctrl && code == "KeyN" => NEW_PROJECT.set(true),
        _ if ctrl && code == "Space" => _ = spawn(complete(true)),
        _ if ctrl && code == "KeyF" => {
            FIND.update(|f| if f.is_none() { *f = Some(String::new()) });
            window::focus("[data-t=findQuery]");
        }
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
    let lang = memo(move || highlight::lang_of(&path.get()));
    let spans = memo(move || text.with(|t| highlight::spans(t, lang.get())));
    let shown = memo(move || {
        let root = PROJ.with(|p| p.root.clone());
        path.with(|p| p.strip_prefix(&format!("{root}/")).unwrap_or(p).to_string())
    });
    let find = memo(|| FIND.get());
    let marks = memo(move || {
        let q = find.get().unwrap_or_default();
        text.with(|t| edit::lines_with(t, &q).into_iter().map(|l| (l, "found".to_string())).collect::<Vec<_>>())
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
                if let Some(q) = find.get() {
                    div { class: "findbar",
                        input { "data-t": "findQuery", "aria-label": "Find", placeholder: "Find (Enter: next, Esc: close)", value: "{q}",
                            oninput: move |e| FIND.set(Some(e.value())),
                            onkeydown: move |e| match e.key().to_string().as_str() {
                                "Enter" => { e.prevent_default(); _ = spawn(find_next()); }
                                "Escape" => { e.prevent_default(); FIND.set(None); window::focus(FIELD); }
                                _ => {}
                            } }
                        span { class: "muted small", "data-t": "findCount", {format!("{} line(s)", marks.with(Vec::len))} }
                        Button { size: Size::Sm, variant: Variant::Ghost, "aria-label": "Close find", onclick: |_| FIND.set(None), "✕" }
                    }
                }
                TroubleBar {}
                if let Some(e) = error.get() {
                    Alert { tone: Tone::Warn, title: rsx! { "Can't open this file" }, "{e}" }
                } else {
                    CodeArea { "data-t": "code", class: "code", value: text.get(), spans: spans.get(), marks: marks.get(), tab_size: TAB as u32,
                        spellcheck: "false", "aria-label": "Editor",
                        // Enter and } are always this view's (indent), even when its answer comes late.
                        "data-aio-prevent": "Enter }",
                        onkeydown: on_key,
                        oninput: |v: String| {
                            BUF.update(|b| b.text = v);
                            _ = spawn(complete(false));
                        } }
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
        ui.run(move || run_job("Build".into(), "sh", vec!["-c".into(), say.into()], r, || {}));
        ui.until("the job to end", || !JOB.get_untracked().running);
        ui.settle();
        assert_eq!(ui.count("[data-t=place]"), 1, "only a file that is there");
        assert_eq!(ui.text("place"), "src/main.rt:201:13");
        // The test page is as tall as its content: a small editor scrolls.
        ui.eval("document.head.insertAdjacentHTML('beforeend', '<style>.editor .code { max-height: 300px }</style>'); true");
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
        std::fs::remove_dir_all(d).unwrap();
    }
}
