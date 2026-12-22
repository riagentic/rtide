//! rtide: a small IDE for Rattle. Left: projects and files. Middle: the
//! editor and the output. Right: the project's actions and Rattle's
//! readiness, each missing piece one click away.
//!
//! What lasts (projects, the open file, the tabs, where Rattle is) is the
//! `Ide` cell; what a session sees come and go (a job's output, the
//! machine's probe, the editor's text) lives in `ui`'s globals.

pub mod ai;
pub mod attack;
pub mod book;
pub mod check;
pub mod doctor;
pub mod edit;
pub mod example;
pub mod fool;
pub mod highlight;
pub mod layout;
pub mod past;
pub mod project;
pub mod promise;
pub mod receipt;
pub mod since;
pub mod suggest;
pub mod symbols;
pub mod sys;
pub mod touch;
pub mod types;
mod ui;

pub use ui::App;

#[aio::data]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Left {
    #[default]
    Projects,
    Files,
    Search,
}

#[aio::data]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Right {
    #[default]
    Project,
    Rattle,
}

/// How Run and Debug build the binary: Rattle's three kinds of build.
#[aio::data]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    /// Every proof checked (rattle_binary's default).
    #[default]
    Proved,
    /// No proofs (`proved = False`): the fastest build, no guarantees.
    Unproved,
    /// Proved, every optimization (`o3 = True`): the fastest program.
    Release,
}

/// Where Rattle's compiler comes from.
#[aio::data]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Compiler {
    /// rtide's published build, downloaded in a minute.
    #[default]
    Prebuilt,
    /// Built here from the Rattle source: hours, once.
    Source,
}

/// The window's colors.
#[aio::data]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Theme {
    /// The system's light or dark, following it as it changes.
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    /// The next one the theme button gives.
    pub fn next(self) -> Self {
        match self {
            Theme::System => Theme::Light,
            Theme::Light => Theme::Dark,
            Theme::Dark => Theme::System,
        }
    }
}

#[aio::cell(persist, coalesce, id = "ide")]
pub struct Ide {
    /// Project folders, in the order they were added.
    pub projects: Vec<String>,
    pub current: Option<String>,
    /// The file in the editor.
    pub open: Option<String>,
    /// The files with a tab, in tab order.
    pub tabs: Vec<String>,
    pub left: Left,
    pub right: Right,
    /// The Rattle checkout the person chose; `None`: found by itself.
    pub rattle_home: Option<String>,
    /// Where new projects go; `None`: ~/RattleProjects.
    pub projects_dir: Option<String>,
    /// The binary Run aims at; `None`: the project's first.
    pub target: Option<String>,
    /// What Run and Debug start each project's program with, as typed.
    pub args: std::collections::BTreeMap<String, String>,
    /// The current project's open folders, relative to it.
    pub expanded: Vec<String>,
    /// How Run and Debug build.
    pub mode: Mode,
    /// Where Rattle's compiler comes from.
    pub compiler: Compiler,
    pub theme: Theme,
    /// Panel sizes the person dragged to (px); 0: the default.
    pub left_px: u32,
    pub right_px: u32,
    pub output_px: u32,
    /// The middle shows the project's promises, not the editor.
    pub desk: bool,
    /// The person wants no AI at all.
    pub ai_off: bool,
    /// The model the local AI server runs for rtide; `None`: the one it picks for code.
    pub ai_model: Option<String>,
}

#[aio::methods]
impl Ide {
    /// Adds a project folder (once) and opens it.
    pub fn add_project(&mut self, path: String) -> aio::Result {
        let path = path.trim_end_matches('/').to_string();
        aio::ensure!(path.starts_with('/'), "Pick the project's folder.");
        if !self.projects.contains(&path) {
            self.projects.push(path.clone());
        }
        self.select(path)
    }

    pub fn select(&mut self, path: String) -> aio::Result {
        aio::ensure!(self.projects.contains(&path), "{path} isn't in the project list.");
        if self.current.as_deref() != Some(&path) {
            self.current = Some(path);
            self.open = None;
            self.tabs = vec![];
            self.target = None;
            self.expanded = vec!["src".into()];
        }
        self.left = Left::Files;
        Ok(())
    }

    /// Takes a project off the list; its files stay.
    pub fn remove_project(&mut self, path: String) {
        self.projects.retain(|p| *p != path);
        self.args.remove(&path);
        if self.current.as_deref() == Some(&path) {
            self.current = None;
            self.open = None;
            self.tabs = vec![];
            self.desk = false;
            self.left = Left::Projects;
        }
    }

    pub fn open_file(&mut self, path: Option<String>) {
        // A file opened before there were tabs gets its own first.
        for p in self.open.iter().chain(&path) {
            if !self.tabs.contains(p) {
                self.tabs.push(p.clone());
            }
        }
        // A file asked for is a file to see.
        self.desk &= path.is_none();
        self.open = path;
    }

    pub fn show_desk(&mut self, on: bool) -> aio::Result {
        aio::ensure!(!on || self.current.is_some(), "Open a project first.");
        self.desk = on;
        Ok(())
    }

    pub fn set_ai(&mut self, on: bool, model: Option<String>) {
        (self.ai_off, self.ai_model) = (!on, model);
    }

    /// Closes a tab; the editor's own gives way to the one after it, else before.
    pub fn close_tab(&mut self, path: String) {
        let at = self.tabs.iter().position(|t| *t == path);
        self.tabs.retain(|t| *t != path);
        if self.open.as_deref() == Some(&path) {
            let next = at.unwrap_or(0).min(self.tabs.len().saturating_sub(1));
            self.open = self.tabs.get(next).cloned();
        }
    }

    /// A file or folder was renamed (`to`) or deleted (`None`): its tabs follow.
    pub fn path_moved(&mut self, from: String, to: Option<String>) {
        let hit: Vec<String> = self.tabs.iter().chain(&self.open).filter(|t| project::moved(t, &from, &from).is_some()).cloned().collect();
        for old in hit {
            match &to {
                None => self.close_tab(old),
                Some(to) => {
                    let new = project::moved(&old, &from, to);
                    for t in self.tabs.iter_mut().chain(&mut self.open).filter(|t| **t == old) {
                        t.clone_from(new.as_ref().unwrap_or(&old));
                    }
                }
            }
        }
    }

    pub fn show_left(&mut self, tab: Left) -> aio::Result {
        aio::ensure!(tab == Left::Projects || self.current.is_some(), "Open a project first.");
        self.left = tab;
        Ok(())
    }

    pub fn show_right(&mut self, tab: Right) {
        self.right = tab;
    }

    pub fn set_rattle_home(&mut self, path: Option<String>) {
        self.rattle_home = path;
    }

    pub fn set_projects_dir(&mut self, path: Option<String>) {
        self.projects_dir = path;
    }

    pub fn pick_target(&mut self, label: Option<String>) {
        self.target = label;
    }

    /// The open project's program arguments; empty: none.
    pub fn set_args(&mut self, typed: String) -> aio::Result {
        aio::ensure!(self.current.is_some(), "Open a project first.");
        let p = self.current.clone().unwrap_or_default();
        if typed.trim().is_empty() {
            self.args.remove(&p);
        } else {
            self.args.insert(p, typed);
        }
        Ok(())
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub fn set_compiler(&mut self, compiler: Compiler) {
        self.compiler = compiler;
    }

    /// Keeps the panel sizes a drag ended at.
    pub fn set_panels(&mut self, left: u32, right: u32, output: u32) {
        (self.left_px, self.right_px, self.output_px) = (left, right, output);
    }

    /// Opens or closes a folder of the file tree.
    pub fn toggle_dir(&mut self, rel: String) {
        match self.expanded.iter().position(|d| *d == rel) {
            Some(i) => _ = self.expanded.remove(i),
            None => self.expanded.push(rel),
        }
    }
}

aio::client!(Ide, ide);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_are_added_once_and_opened() {
        let h = aio::Handle::<Ide>::memory();
        h.add_project("/p/one/".into()).unwrap();
        h.add_project("/p/two".into()).unwrap();
        h.add_project("/p/one".into()).unwrap();
        let s = h.state();
        assert_eq!(s.projects, ["/p/one", "/p/two"]);
        assert_eq!((s.current.as_deref(), s.left, s.expanded.clone()), (Some("/p/one"), Left::Files, vec!["src".to_string()]));
        assert!(h.add_project("relative".into()).is_err());
        assert!(h.select("/elsewhere".into()).is_err());
    }

    #[test]
    fn switching_projects_closes_the_file_and_removing_keeps_others() {
        let h = aio::Handle::<Ide>::memory();
        h.add_project("/p/one".into()).unwrap();
        h.open_file(Some("/p/one/src/main.rt".into())).unwrap();
        h.toggle_dir("src/a".into()).unwrap();
        h.select("/p/one".into()).unwrap();
        assert_eq!(h.state().open.as_deref(), Some("/p/one/src/main.rt"), "the same project keeps its file");
        assert_eq!(h.state().expanded, ["src", "src/a"]);
        h.toggle_dir("src".into()).unwrap();
        assert_eq!(h.state().expanded, ["src/a"]);
        h.add_project("/p/two".into()).unwrap();
        assert_eq!(h.state().open, None);
        h.remove_project("/p/two".into()).unwrap();
        let s = h.state();
        assert_eq!((s.projects.clone(), s.current.clone(), s.left), (vec!["/p/one".to_string()], None, Left::Projects));
        assert!(h.show_left(Left::Files).is_err(), "no project, no files");
    }

    #[test]
    fn each_project_keeps_its_arguments() {
        let h = aio::Handle::<Ide>::memory();
        assert!(h.set_args("x".into()).is_err());
        h.add_project("/a".into()).unwrap();
        h.set_args("--fast".into()).unwrap();
        h.add_project("/b".into()).unwrap();
        h.set_args(" ".into()).unwrap();
        assert_eq!(h.state().args.iter().map(|(p, a)| (p.as_str(), a.as_str())).collect::<Vec<_>>(), [("/a", "--fast")]);
        h.remove_project("/a".into()).unwrap();
        assert!(h.state().args.is_empty());
    }

    #[test]
    fn the_desk_gives_way_to_a_file_that_is_asked_for() {
        let h = aio::Handle::<Ide>::memory();
        assert!(h.show_desk(true).is_err(), "no project, no promises");
        h.add_project("/p".into()).unwrap();
        h.show_desk(true).unwrap();
        h.open_file(None).unwrap();
        assert!(h.state().desk);
        h.open_file(Some("/p/a".into())).unwrap();
        assert!(!h.state().desk);
        h.show_desk(true).unwrap();
        h.remove_project("/p".into()).unwrap();
        assert!(!h.state().desk);
    }

    #[test]
    fn tabs_open_close_and_follow_their_files() {
        let h = aio::Handle::<Ide>::memory();
        h.add_project("/p".into()).unwrap();
        for f in ["/p/a", "/p/src/b", "/p/src/c", "/p/a"] {
            h.open_file(Some(f.into())).unwrap();
        }
        let now = || (h.state().tabs.clone(), h.state().open.clone());
        let is = |t: &[&str], o: Option<&str>| (t.iter().map(|s| s.to_string()).collect::<Vec<_>>(), o.map(String::from));
        assert_eq!(now(), is(&["/p/a", "/p/src/b", "/p/src/c"], Some("/p/a")));
        h.close_tab("/p/src/b".into()).unwrap();
        assert_eq!(now(), is(&["/p/a", "/p/src/c"], Some("/p/a")), "another tab: the open one stays");
        h.path_moved("/p/src".into(), Some("/p/lib".into())).unwrap();
        assert_eq!(now(), is(&["/p/a", "/p/lib/c"], Some("/p/a")));
        h.close_tab("/p/a".into()).unwrap();
        assert_eq!(now(), is(&["/p/lib/c"], Some("/p/lib/c")));
        h.path_moved("/p/lib".into(), None).unwrap();
        assert_eq!(now(), is(&[], None));
    }

    #[test]
    fn the_saved_shape_is_as_kept() {
        aio::testing::saved_shape("saved-shape.json").cell::<Ide>().check();
    }
}
