//! Every finished attack, kept outside the project, for the window, the
//! terminal and the receipt alike. A result counts only while all that it
//! rests on is as it was: the promise, its code and proofs, what those name,
//! the build settings, Rattle and rtide's own attacks.
use crate::attack::{self, Trial, Verdict};
use crate::book::Book;
use crate::promise::{self, Promise};
use crate::{check, since, sys, touch};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

/// Goes up when the same attacks may end another way: older results are void.
const JUDGE: u32 = 1;

/// What is known of a promise's attacks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Held,
    Weak,
    Unclear,
    Untried,
    /// There is no way to try.
    Barred,
}

impl Mark {
    pub fn of(t: &Trial) -> Self {
        match attack::verdict(t).0 {
            Verdict::Held => Mark::Held,
            Verdict::Weak => Mark::Weak,
            Verdict::Unknown => Mark::Unclear,
            Verdict::Attacking => Mark::Untried,
        }
    }
}

/// All that a function's attacks rest on, as one number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Print {
    pub is: u64,
    /// `false`: it may use something that isn't read here, so no result of it is kept.
    pub lasts: bool,
}

/// Each function's print, or why it can't be attacked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ground {
    key: u64,
    prints: BTreeMap<String, Result<Print, &'static str>>,
}

impl Ground {
    /// Of a project's `book`, with its settings as they are in `root`. `last`
    /// is given back if nothing changed since.
    pub fn of(book: &Book, root: &str, last: Ground) -> Self {
        let set = number(&(JUDGE, since::steering(Path::new(root)), rattle(root)));
        let key = number(&(root, book.digest, set));
        if last.key == key {
            return last;
        }
        let rests = touch::prints(book);
        let one = |p: &Promise| {
            let tries = tries(book, p)?;
            let (is, lasts) = rests(p);
            Ok(Print { is: number(&(is, set, tries)), lasts })
        };
        Ground { key, prints: book.all.iter().map(|p| (p.id.clone(), one(p))).collect() }
    }

    pub fn print(&self, id: &str) -> Result<Print, &'static str> {
        self.prints.get(id).copied().unwrap_or(Err("the function is gone."))
    }

    /// What is known of `id`; `kept` has it only if nothing changed since.
    pub fn mark(&self, id: &str, kept: &Kept) -> Mark {
        match self.print(id) {
            Err(_) => Mark::Barred,
            Ok(print) => fresh(kept, id, print).map_or(Mark::Untried, Mark::of),
        }
    }
}

/// The wrong versions to try of a function, each as (words, body), or why there is none.
fn tries(book: &Book, p: &Promise) -> Result<Vec<(String, String)>, &'static str> {
    let krate = promise::crate_of(&p.path, &book.crates).ok_or("its file is in no crate.")?;
    if p.is("unproved") {
        return Err("BUILD.bazel leaves its proof out.");
    }
    // Rattle would accept anything in a file that it never reads.
    if !check::built(book, p) {
        return Err("no `mod` brings its file into its crate: it isn't built.");
    }
    let all = attack::attacks(p, krate, &book.sources);
    if all.is_empty() { Err("no wrong code is known for this kind of function.") } else { Ok(all.into_iter().map(|a| (a.what, a.body)).collect()) }
}

/// Finished attacks by function, each with the print that it was made at.
pub type Kept = BTreeMap<String, (u64, Trial)>;

pub fn fresh<'a>(kept: &'a Kept, id: &str, print: Print) -> Option<&'a Trial> {
    kept.get(id).filter(|(at, _)| *at == print.is).map(|(_, t)| t)
}

/// Where a project's results are, by its folder's real path.
fn file(home: &str, root: &str) -> String {
    let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.into());
    format!("{home}/.cache/rtide/attacks/{:016x}.json", number(&real))
}

/// The results kept of a project; none if they can't be read.
pub fn kept(home: &str, root: &str) -> Kept {
    sys::read_opt(&file(home, root)).and_then(|t| aio::serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Adds a result, drops those of functions that `book` has no more, and gives
/// back all. Only for who holds the lab: two at once would lose one.
pub fn keep(home: &str, root: &str, book: &Book, id: &str, print: Print, trial: &Trial) -> Result<Kept, String> {
    let mut all = kept(home, root);
    all.retain(|id, _| book.all.iter().any(|p| p.id == *id));
    all.insert(id.into(), (print.is, trial.clone()));
    let path = file(home, root);
    let folder = Path::new(&path).parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    sys::write_text(&path, &aio::serde_json::to_string(&all).map_err(|e| e.to_string())?)?;
    Ok(all)
}

/// Which Rattle the project uses: its commit, and its compiler's size and time.
fn rattle(root: &str) -> Option<(String, Option<(u64, std::time::SystemTime)>)> {
    let home = since::rattle(Path::new(root))?;
    let git = |f: &str| sys::read_opt(&format!("{home}/.git/{f}")).unwrap_or_default();
    let head = git("HEAD");
    let commit = head.strip_prefix("ref: ").map(|r| git(r.trim())).filter(|c| !c.is_empty()).unwrap_or_else(|| if head.starts_with("ref: ") { git("packed-refs") } else { String::new() });
    let compiler = std::fs::metadata(format!("{home}/rattle/build/rattle")).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
    Some((head + &commit, compiler))
}

pub fn number(of: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attack::{Attack, Ended};

    const MAIN: &str = "mod m;\nfn f(x: u8) -> u8 ensures { result ≡ x } { x }\nfn g(x: u8) -> u8 ensures { result ≡ x } { x }\n";

    fn trial(e: Ended) -> Trial {
        Trial { proved: Some(true), rows: vec![(Attack { what: "always gives 0".into(), body: "{ 0 }".into(), small: false }, Some(e))] }
    }

    #[test]
    fn a_result_counts_until_what_it_rests_on_changes() {
        let d = std::env::temp_dir().join(format!("rtide-past-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        let put = |f: &str, t: &str| {
            let to = d.join(f);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, t).unwrap();
        };
        let (home, root) = (d.join("home").to_string_lossy().into_owned(), d.join("p").to_string_lossy().into_owned());
        put("p/BUILD.bazel", "rattle_binary(\n    name = \"a\",\n)\n");
        put("p/src/main.rt", MAIN);
        put("p/src/lone.rt", "fn h(x: u8) -> u8 ensures { ⊤ } { x }");
        let ground = || {
            let book = Book::read(root.clone());
            (Ground::of(&book, &root, Ground::default()), book)
        };
        let marks = || {
            let (g, _) = ground();
            ["a::f", "a::g", "a::lone::h"].map(|id| g.mark(id, &kept(&home, &root)))
        };
        assert_eq!(marks(), [Mark::Untried, Mark::Untried, Mark::Barred]);
        let (g, book) = ground();
        assert_eq!(Ground::of(&book, &root, g.clone()), g, "nothing changed");
        let done = |id: &str, e| keep(&home, &root, &book, id, g.print(id).unwrap(), &trial(e)).unwrap();
        done("a::f", Ended::Fooled);
        assert_eq!(done("a::g", Ended::Caught(Some("x = 1".into()))).len(), 2);
        assert_eq!(marks(), [Mark::Weak, Mark::Held, Mark::Barred]);
        put("p/src/main.rt", &MAIN.replace("fn f(x: u8) -> u8 ensures { result ≡ x } { x }", "fn f(x: u8) -> u8 ensures { result ≡ x } { x + 0 }"));
        assert_eq!(marks()[..2], [Mark::Untried, Mark::Held], "only f changed");
        put("p/src/main.rt", MAIN);
        assert_eq!(marks()[..2], [Mark::Weak, Mark::Held], "as it was: its result counts again");
        for f in ["p/.bazelrc", "p/tools/x.bzl"] {
            put(f, "# new");
            assert_eq!(marks()[..2], [Mark::Untried; 2], "{f}");
            std::fs::remove_file(d.join(f)).unwrap();
        }
        put("r/.git/HEAD", "ref: refs/heads/main\n");
        put("p/user.bazelrc", &format!("common --override_module=rattle={}\n", d.join("r").display()));
        let on = |commit: &str| {
            put("r/.git/refs/heads/main", commit);
            ground().0.print("a::f").unwrap()
        };
        assert_ne!(on("1"), on("2"), "another Rattle");
        put(&file(&home, &root)[d.to_string_lossy().len() + 1..], "odd");
        assert!(kept(&home, &root).is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn what_is_not_read_here_does_not_last() {
        let files = [("BUILD.bazel", "rattle_binary(\n    name = \"a\",\n)\n"), ("src/main.rt", "fn f(x: u8) -> u8 ensures { ⊤ } { include!(\"x\") }\nfn g(x: u8) -> u8 ensures { ⊤ } { x }")];
        let book = Book::of(files.map(|(p, t)| (p.to_string(), t.to_string())).to_vec(), Default::default());
        let g = Ground::of(&book, "/nowhere", Ground::default());
        assert!(!g.print("a::f").unwrap().lasts && g.print("a::g").unwrap().lasts);
    }
}
