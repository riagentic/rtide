//! The file in the editor: loaded, saved (by itself too) and watched, so no
//! text is lost, the person's or what another program wrote.
use crate::prelude::*;
use crate::sys::{self, Disk};
use aio::kit::{Alert, Button, Modal, Size, Tone, Variant, WindowEvent, toast, use_interval, use_window_event};
use aio::ui::window;
use std::time::Duration;

/// Typing paused this long is saved.
const AUTOSAVE: Duration = Duration::from_secs(1);
/// How often the open file is compared with the disk.
const WATCH: Duration = Duration::from_secs(2);

/// Why the editor's text isn't on disk: the person decides.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// Another program wrote the file.
    Changed,
    /// The file is no longer there.
    Gone,
    /// Writing it failed.
    Failed(String),
}

/// The file in the editor: its text, and what is on disk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Buffer {
    pub path: String,
    pub text: String,
    pub saved: String,
    pub error: Option<String>,
    pub trouble: Option<Trouble>,
    /// Rattle's own library, opened from the project: to read, not to change.
    pub read_only: bool,
}

impl Buffer {
    fn read(path: &str) -> Self {
        let library = format!("{}/", sys::library(&super::rattle_home()));
        let inside = untrack(ide).current.as_ref().is_some_and(|p| path.starts_with(&format!("{p}/")));
        match sys::read_text(path) {
            Ok(t) => Buffer { path: path.into(), text: t.clone(), saved: t, read_only: path.starts_with(&library) && !inside, ..Buffer::default() },
            Err(e) => Buffer { path: path.into(), error: Some(e), ..Buffer::default() },
        }
    }

    pub fn dirty(&self) -> bool {
        !self.path.is_empty() && self.error.is_none() && !self.read_only && (self.text != self.saved || self.trouble.is_some())
    }
}

pub static BUF: Global<Buffer> = Global::new(Buffer::default);
/// The person closed the window while the text couldn't be saved.
static CLOSING: Global<bool> = Global::new(|| false);

/// Writes the editor's text if it changed, never over another program's
/// change. `false`: it isn't on disk, and the editor says why.
pub fn save() -> bool {
    let b = BUF.get_untracked();
    if !b.dirty() {
        return true;
    }
    let trouble = match sys::on_disk(&b.path, &b.saved) {
        Disk::Same => return write(),
        Disk::Changed if sys::on_disk(&b.path, &b.text) == Disk::Same => {
            BUF.update(|n| (n.saved, n.trouble) = (b.text, None));
            return true;
        }
        Disk::Changed => Trouble::Changed,
        Disk::Gone => Trouble::Gone,
    };
    BUF.update(|n| n.trouble = Some(trouble));
    false
}

/// Writes the editor's text, whatever is on disk.
fn write() -> bool {
    let b = BUF.get_untracked();
    let wrote = sys::write_text(&b.path, &b.text);
    let ok = wrote.is_ok();
    BUF.update(|n| match wrote {
        Ok(()) => (n.saved, n.trouble) = (b.text, None),
        Err(e) => n.trouble = Some(Trouble::Failed(e)),
    });
    ok
}

/// Puts `path` in the editor (`None`: nothing), once what was there is
/// saved. It couldn't be: the editor keeps it.
pub fn load(path: Option<&str>) {
    let old = BUF.with_untracked(|b| b.path.clone());
    if old == path.unwrap_or_default() {
        return;
    }
    if !save() {
        toast("This file isn't saved yet: choose what to do with it first.", Tone::Warn);
        act!(open_file(Some(old)));
        return;
    }
    BUF.set(path.map(Buffer::read).unwrap_or_default());
}

/// Drops the editor's text for the disk's.
fn reload() {
    BUF.set(Buffer::read(&BUF.with_untracked(|b| b.path.clone())));
}

fn close_file() {
    let path = BUF.with_untracked(|b| b.path.clone());
    BUF.set(Buffer::default());
    act!(close_tab(path));
}

/// Compares the open file with the disk: another program's change shows by
/// itself, unless the person's own text would go.
fn check_disk() {
    let b = BUF.get_untracked();
    if b.path.is_empty() || b.error.is_some() || b.trouble.is_some() {
        return;
    }
    spawn(async move {
        let (path, saved) = (b.path.clone(), b.saved.clone());
        let Ok(disk) = aio::rt().spawn_blocking(move || sys::on_disk(&path, &saved)).await else { return };
        // Saved or switched meanwhile: that answer is old.
        if disk == Disk::Same || BUF.with_untracked(|n| n.path != b.path || n.saved != b.saved || n.trouble.is_some()) {
            return;
        }
        match disk {
            Disk::Gone => BUF.update(|n| n.trouble = Some(Trouble::Gone)),
            _ if BUF.with_untracked(Buffer::dirty) => _ = save(),
            _ => reload(),
        }
    });
}

/// The person closes the window: the text is saved first, or they are asked.
fn close_window() {
    if save() {
        window::hold_close(false);
        window::close();
    } else {
        CLOSING.set(true);
    }
}

/// Saves after a pause in typing and before the window closes, and watches
/// the disk. Draws the question a close asks when the text can't be saved.
#[component]
pub fn Keeper() -> View {
    let text = memo(|| BUF.with(|b| b.text.clone()));
    effect(move || {
        let t = text.get();
        if !BUF.with_untracked(Buffer::dirty) {
            return;
        }
        spawn(async move {
            tokio::time::sleep(AUTOSAVE).await;
            if BUF.with_untracked(|b| b.text == t && b.trouble.is_none()) {
                save();
            }
        });
    });
    use_interval(WATCH, true, check_disk);
    let dirty = memo(|| BUF.with(Buffer::dirty));
    effect(move || window::hold_close(dirty.get()));
    use_window_event(|e| {
        if matches!(e, WindowEvent::CloseRequested) {
            close_window();
        }
    });
    let stay = || CLOSING.set(false);
    rsx! {
        Modal { open: CLOSING.get(), title: rsx! { "Close without saving?" }, onclose: move |_| stay(),
            footer: rsx! {
                Button { "data-t": "closeAnyway", variant: Variant::Danger, onclick: |_| window::quit(), "Close and lose it" }
                Button { "data-t": "stay", variant: Variant::Primary, onclick: move |_| stay(), "Stay" }
            },
            p { "Your text in ", code { {BUF.with(|b| b.path.clone())} }, " isn't on disk. The editor says why." }
        }
    }
}

/// Over the editor: why the text isn't on disk, and the ways out.
#[component]
pub fn TroubleBar() -> View {
    let trouble = memo(|| BUF.with(|b| b.trouble.clone()));
    rsx! {
        if let Some(t) = trouble.get() {
            {
                let (title, keep, drop) = match &t {
                    Trouble::Changed => ("Another program changed this file".to_string(), "Keep mine", "Use the file on disk"),
                    Trouble::Gone => ("This file was deleted or moved".to_string(), "Save it again", "Close it"),
                    Trouble::Failed(e) => (format!("Couldn't save: {e}"), "Try again", "Drop my changes"),
                };
                let gone = t == Trouble::Gone;
                let failed = matches!(t, Trouble::Failed(_));
                rsx! {
                    Alert { "data-t": "trouble", tone: Tone::Warn, title: rsx! { "{title}" },
                        div { class: "bar",
                            // A failed write tries again with the check: the disk may have changed since.
                            Button { "data-t": "keepMine", size: Size::Sm, variant: Variant::Primary, onclick: move |_| _ = if failed { save() } else { write() }, "{keep}" }
                            Button { "data-t": "useDisk", size: Size::Sm, variant: Variant::Ghost, onclick: move |_| if gone { close_file() } else { reload() }, "{drop}" }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::App;
    use aio::testing::TestUi;

    /// The app with `text` open in the editor, in a folder of its own.
    fn opened(tag: &str, text: &str) -> (TestUi, std::path::PathBuf, String) {
        let d = std::env::temp_dir().join(format!("rtide-buffer-{tag}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("a.rt").to_string_lossy().into_owned();
        std::fs::write(&file, text).unwrap();
        let mut ui = TestUi::new(App);
        let f = file.clone();
        ui.run(move || _ = act!(open_file(Some(f))));
        let want = text.to_string();
        ui.until("the file to open", move || BUF.with_untracked(|b| b.text == want));
        (ui, d, file)
    }

    fn disk(file: &str) -> String {
        std::fs::read_to_string(file).unwrap()
    }

    #[test]
    fn a_read_only_file_is_never_written() {
        let (mut ui, d, file) = opened("readonly", "one");
        assert_eq!(ui.eval("document.querySelector('[data-t=code]').readOnly").to_string(), "false");
        ui.run(|| BUF.update(|b| (b.read_only, b.text) = (true, "two".into())));
        assert!(ui.run(save), "nothing to save");
        assert_eq!(disk(&file), "one");
        assert_eq!(ui.eval("document.querySelector('[data-t=code]').readOnly").to_string(), "true");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn typing_is_saved_by_itself() {
        let (mut ui, d, file) = opened("auto", "one");
        ui.run(|| BUF.update(|b| b.text = "two".into()));
        let f = file.clone();
        ui.until("the autosave", move || std::fs::read_to_string(&f).is_ok_and(|t| t == "two"));
        assert!(!ui.read(&BUF).dirty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn another_programs_change_shows_and_is_never_overwritten() {
        let (mut ui, d, file) = opened("changed", "one");
        std::fs::write(&file, "theirs").unwrap();
        ui.until("the change to show", || BUF.with_untracked(|b| b.text == "theirs"));
        // Both changed: the disk's stays until the person chooses.
        std::fs::write(&file, "theirs 2").unwrap();
        ui.run(|| BUF.update(|b| b.text = "mine".into()));
        assert!(!ui.run(save));
        assert_eq!((disk(&file), ui.read(&BUF).trouble), ("theirs 2".into(), Some(Trouble::Changed)));
        ui.click("keepMine");
        assert_eq!((disk(&file), ui.read(&BUF).dirty()), ("mine".into(), false));
        std::fs::write(&file, "theirs 3").unwrap();
        ui.run(|| BUF.update(|b| b.text = "mine 2".into()));
        assert!(!ui.run(save));
        ui.click("useDisk");
        assert_eq!((ui.read(&BUF).text, disk(&file)), ("theirs 3".into(), "theirs 3".into()));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_file_that_cant_be_saved_stays_in_the_editor() {
        let (mut ui, d, file) = opened("kept", "one");
        let other = d.join("b.rt").to_string_lossy().into_owned();
        std::fs::write(&other, "other").unwrap();
        std::fs::remove_file(&file).unwrap();
        ui.run(|| BUF.update(|b| b.text = "mine".into()));
        ui.run(move || _ = act!(open_file(Some(other))));
        ui.settle();
        let b = ui.read(&BUF);
        assert_eq!((b.path.as_str(), b.text.as_str(), b.trouble), (file.as_str(), "mine", Some(Trouble::Gone)));
        assert_eq!(ui.run(|| untrack(ide).open.clone()).as_deref(), Some(file.as_str()));
        ui.run(|| _ = act!(open_file(None)));
        ui.settle();
        assert_eq!(ui.read(&BUF).text, "mine", "closing keeps it too");
        ui.click("keepMine");
        assert_eq!(disk(&file), "mine");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn closing_the_window_saves_or_asks() {
        let (mut ui, d, file) = opened("close", "one");
        ui.run(|| BUF.update(|b| b.text = "two".into()));
        ui.run(close_window);
        assert_eq!(disk(&file), "two");
        assert!(!ui.read(&CLOSING));
        std::fs::write(&file, "theirs").unwrap();
        ui.run(|| BUF.update(|b| b.text = "mine".into()));
        ui.run(close_window);
        assert!(ui.read(&CLOSING));
        ui.click("stay");
        assert!(!ui.read(&CLOSING));
        assert_eq!((ui.read(&BUF).text, disk(&file)), ("mine".into(), "theirs".into()));
        std::fs::remove_dir_all(d).unwrap();
    }
}
