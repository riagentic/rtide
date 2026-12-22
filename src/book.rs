//! All that is read of a project for its promises: for the desk, and for
//! `rtide check`.
use crate::promise::{self, Crate, Locks, Promise};
use crate::{receipt, sys};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub root: String,
    pub sources: Vec<(String, String)>,
    pub crates: Vec<Crate>,
    pub all: Vec<Promise>,
    pub locks: Locks,
    pub axioms: Vec<String>,
    pub digest: u64,
}

impl Book {
    pub fn read(root: String) -> Self {
        let sources = sys::sources(&root, &sys::list_tree(&root));
        let locks = promise::read_locks(&sys::read_opt(&format!("{root}/{}", promise::LOCK_FILE)).unwrap_or_default());
        let book = Self::of(sources, locks);
        Book { axioms: sys::assumed(&root, &book.crates), root, ..book }
    }

    /// What the files say, without what was built of them.
    pub fn of(sources: Vec<(String, String)>, locks: Locks) -> Self {
        let builds: Vec<(String, String)> = sources
            .iter()
            .filter(|(p, _)| matches!(p.rsplit('/').next(), Some("BUILD.bazel" | "BUILD")))
            .map(|(p, t)| (p.rsplit_once('/').map_or("", |(d, _)| d).to_string(), t.clone()))
            .collect();
        let crates = promise::crates(&builds);
        Book { all: promise::promises(&sources, &crates), digest: receipt::digest(&sources), sources, crates, locks, ..Book::default() }
    }

    pub fn text(&self, path: &str) -> &str {
        self.sources.iter().find(|(p, _)| p == path).map_or("", |(_, t)| t)
    }

    pub fn body(&self, p: &Promise) -> &str {
        self.text(&p.path).get(p.body.0..p.body.1).unwrap_or("")
    }

    /// What an answer about `p` was about: any change makes it old.
    pub fn about(&self, p: &Promise) -> String {
        format!("{}\n{}", p.approved_text(), self.body(p))
    }
}
