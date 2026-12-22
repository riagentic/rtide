//! `--since VERSION`: what a git version says of the project, against what it
//! says now. `rtide check` compares approvals and the build with a version you
//! trust: whoever writes the code can edit those files too, and here no such
//! edit passes unseen. `rtide attack` leaves out what is as it was.
use crate::book::Book;
use crate::promise::{self, LOCK_FILE, Locks};
use crate::sys;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Stdio};

/// Where rtide writes the path of Rattle on this machine; git ignores it.
const USER_RC: &str = "user.bazelrc";

/// What Bazel and Bazelisk read by name, there or not.
const FIXED: [&str; 8] = [LOCK_FILE, ".bazelrc", USER_RC, ".bazelversion", ".bazeliskrc", ".bazelignore", "MODULE.bazel", "REPO.bazel"];

pub struct Since {
    /// As asked for, and the commit it is: `origin/main (1a2b3c4d5e6f)`.
    pub name: String,
    commit: String,
    /// The version's files, by their path in the project.
    listed: BTreeSet<String>,
}

impl Since {
    pub fn at(root: &Path, version: &str) -> Result<Self, String> {
        let found = git(root, &["rev-parse", "--verify", "--end-of-options", &format!("{version}^{{commit}}")]);
        let commit = String::from_utf8_lossy(&found.map_err(|e| format!("--since {version}: {}", if e.contains("single revision") { "git has no such version here." } else { &e }))?).trim().to_string();
        let files = git(root, &["ls-tree", "-r", "-z", "--name-only", &commit])?;
        let listed = String::from_utf8_lossy(&files).split('\0').filter(|p| !p.is_empty()).map(String::from).collect();
        Ok(Since { name: format!("{version} ({})", commit.get(..12).unwrap_or(&commit)), commit, listed })
    }

    /// The file in that version; `None`: it had none.
    fn old(&self, root: &Path, path: &str) -> Result<Option<Vec<u8>>, String> {
        if !self.listed.contains(path) {
            return Ok(None);
        }
        git(root, &["cat-file", "blob", &format!("{}:./{path}", self.commit)]).map(Some)
    }

    /// Each approval and build setting that isn't as it was. `loaded`: the
    /// build code the project's BUILD files load.
    pub fn changed(&self, root: &Path, loaded: &[String]) -> Vec<String> {
        let mut out = self.differing(root, loaded, &FIXED);
        if !out.is_empty() {
            out.push("If you accept that: commit it, and give --since that commit.".into());
        }
        out
    }

    /// Each build setting that isn't as it was; approvals change no attack.
    pub fn settings(&self, root: &Path) -> Vec<String> {
        self.differing(root, &[], &FIXED[1..])
    }

    /// The project's Rattle, AnTT and BUILD files as they were.
    pub fn book(&self, root: &Path) -> Result<Book, String> {
        let paths = self.listed.iter().filter(|p| sys::is_source(p));
        let one = |p: &String| Ok((p.clone(), String::from_utf8_lossy(&self.old(root, p)?.unwrap_or_default()).into_owned()));
        Ok(Book::of(paths.map(one).collect::<Result<_, String>>()?, Locks::new()))
    }

    fn differing(&self, root: &Path, loaded: &[String], fixed: &[&str]) -> Vec<String> {
        let mut todo: Vec<String> = fixed.iter().map(|p| p.to_string()).collect();
        todo.extend(self.listed.iter().filter(|p| builds(p)).cloned());
        todo.extend(wrappers(root));
        todo.extend(loaded.iter().cloned());
        let (mut seen, mut out) = (BTreeSet::new(), vec![]);
        while let Some(path) = todo.pop() {
            if !seen.insert(path.clone()) {
                continue;
            }
            match (self.old(root, &path), now(root, &path)) {
                (Ok(old), Ok(new)) => {
                    if path.ends_with("rc") {
                        todo.extend(old.iter().flat_map(|t| imports(&String::from_utf8_lossy(t))));
                    }
                    out.extend(differs(&path, old.as_deref(), new.as_deref(), &self.name));
                }
                (Err(e), _) | (_, Err(e)) => out.push(format!("✗ {path}: {e}")),
            }
        }
        out.sort();
        out
    }
}

/// Each file that says how things are built, as it is now; one that a
/// .bazelrc names or Bazel looks for may be missing.
pub fn steering(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut todo: Vec<String> = FIXED[1..].iter().map(|p| p.to_string()).collect();
    todo.extend(sys::list_tree(&root.to_string_lossy()).into_iter().filter(|(p, dir)| !dir && builds(p)).map(|(p, _)| p));
    todo.extend(wrappers(root));
    let mut out = BTreeMap::new();
    while let Some(path) = todo.pop() {
        if out.contains_key(&path) {
            continue;
        }
        let text = now(root, &path).ok().flatten();
        if path.ends_with("rc") {
            todo.extend(text.iter().flat_map(|t| imports(&String::from_utf8_lossy(t))));
        }
        out.insert(path, text);
    }
    out
}

/// The Rattle this machine's own setting names.
pub fn rattle(root: &Path) -> Option<String> {
    link(&sys::read_opt(&root.join(USER_RC).to_string_lossy())?).flatten()
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new("env")
        .args(sys::job_args("git", &args.iter().map(|a| a.to_string()).collect::<Vec<_>>()))
        .env("PATH", sys::path_env(&sys::home()))
        // A replaced object would pass for the trusted one.
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("couldn't start git: {e}"))?;
    if out.status.success() { Ok(out.stdout) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

fn now(root: &Path, path: &str) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(root.join(path)) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Whether a file by its name says how things are built. BUILD files don't
/// count: new code needs new ones, and `check` reads what they say.
fn builds(path: &str) -> bool {
    [".bzl", ".scl", ".bazelrc", "MODULE.bazel"].iter().any(|e| path.ends_with(e)) || path.starts_with("tools/bazel")
}

/// Programs Bazelisk would start in place of Bazel.
fn wrappers(root: &Path) -> Vec<String> {
    let names = std::fs::read_dir(root.join("tools")).into_iter().flatten().flatten();
    names.map(|f| format!("tools/{}", f.file_name().to_string_lossy())).filter(|p| builds(p)).collect()
}

/// The project's files a .bazelrc brings in.
fn imports(rc: &str) -> Vec<String> {
    let one = |l: &str| {
        let mut words = l.split_whitespace();
        matches!(words.next()?, "import" | "try-import").then(|| words.next()?.strip_prefix("%workspace%/").map(String::from))?
    };
    rc.lines().filter_map(one).collect()
}

/// What a user.bazelrc says if it only says where Rattle is, or nothing;
/// `None`: it says more.
fn link(rc: &str) -> Option<Option<String>> {
    let said: Vec<&str> = rc.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    // A `\` at its end would carry a comment on to the next line.
    if rc.contains('\\') {
        return None;
    }
    match said[..] {
        [] => Some(None),
        [l] => l.strip_prefix("common --override_module=rattle=").filter(|p| !p.contains(|c: char| c.is_whitespace() || "'\"#".contains(c))).map(|p| Some(p.to_string())),
        _ => None,
    }
}

fn differs(path: &str, old: Option<&[u8]>, new: Option<&[u8]>, name: &str) -> Vec<String> {
    let text = |t: Option<&[u8]>| String::from_utf8_lossy(t.unwrap_or_default()).into_owned();
    let (was, is) = (text(old), text(new));
    if path == LOCK_FILE {
        let (was, is) = (promise::read_locks(&was), promise::read_locks(&is));
        let ids: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
        return ids.into_iter().filter(|id| was.get(*id) != is.get(*id)).map(|id| said(&format!("the approval of {id}"), was.get(id), is.get(id), name)).collect();
    }
    if old == new || path == USER_RC && old.is_none() && link(&is).is_some() {
        return vec![];
    }
    vec![said(path, old.map(|_| &was), new.map(|_| &is), name)]
}

fn said(what: &str, old: Option<&String>, new: Option<&String>, name: &str) -> String {
    let how = match (old, new) {
        (None, _) => "is new",
        (_, None) => "is gone",
        _ => "changed",
    };
    let text = |t: Option<&String>| t.cloned().unwrap_or_default();
    let lines: String = promise::near(&promise::diff(&text(old), &text(new))).iter().map(|(c, l)| format!("\n    {c} {l}")).collect();
    format!("✗ {what} {how} since {name}:{lines}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_s_own_setting_may_only_say_where_rattle_is() {
        assert_eq!(link(&crate::project::user_bazelrc("/opt/r")), Some(Some("/opt/r/rattle".into())));
        assert_eq!(link("# nothing\n\n"), Some(None));
        for more in ["common --override_module=rattle=/r --nobuild", "common --override_module=rattle=/r\nbuild --nobuild", "# a \\\nbuild --nobuild", "build --nobuild", "import /x"] {
            assert_eq!(link(more), None, "{more}");
        }
    }

    #[test]
    fn approvals_differ_by_what_they_say() {
        let of = |old: &str, new: &str| differs(LOCK_FILE, Some(old.as_bytes()), Some(new.as_bytes()), "v1");
        let one = "# head\n\n== a::f\n  fn f\n  ensures x\n";
        assert_eq!(of(one, &one.replace("head", "other head")), Vec::<String>::new());
        assert_eq!(of(one, &one.replace("ensures x", "ensures y")), ["✗ the approval of a::f changed since v1:\n      fn f\n    - ensures x\n    + ensures y"]);
        assert!(of(one, "")[0].contains("a::f is gone"));
        assert!(of("", one)[0].contains("a::f is new") && of("", one)[0].contains("+ ensures x"));
    }

    #[test]
    fn build_settings_are_compared_with_the_version() {
        let dir = std::env::temp_dir().join(format!("rtide-since-{}", std::process::id()));
        let root = dir.join("sub");
        std::fs::create_dir_all(root.join("tools")).unwrap();
        let put = |p: &str, t: &str| std::fs::write(root.join(p), t).unwrap();
        let rc = "try-import %workspace%/user.bazelrc\nimport %workspace%/ci.flags\n";
        for (p, t) in [(LOCK_FILE, "== f\n  x\n"), (".bazelrc", rc), ("ci.flags", "build -k\n"), ("a.bzl", "A = 1\n"), ("BUILD.bazel", "")] {
            put(p, t);
        }
        let run = |args: &[&str]| git(&dir, args).unwrap();
        run(&["init", "-q"]);
        run(&["add", "."]);
        run(&["-c", "user.name=t", "-c", "user.email=t@example.org", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "-qm", "one"]);
        let since = Since::at(&root, "HEAD").unwrap();
        let changed = |loaded: &[&str]| since.changed(&root, &loaded.iter().map(|l| l.to_string()).collect::<Vec<_>>()).join("\n");
        let clean = [changed(&["a.bzl"])];
        put("user.bazelrc", &crate::project::user_bazelrc("/r"));
        put("BUILD.bazel", "# more\n");
        put("b.bzl", "");
        let free = [changed(&[]), changed(&["b.bzl"])];
        let cases = [("user.bazelrc", "build --nobuild\n"), ("ci.flags", ""), ("a.bzl", "A = 2\n"), ("MODULE.bazel", "x\n"), ("tools/bazel", "true\n"), (".bazelrc", "\n")].map(|(p, t)| {
            put(p, t);
            (p, changed(&[]))
        });
        let unknown = ["nope", "--all", ""].map(|v| Since::at(&root, v).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(clean, [""]);
        assert_eq!(free[0], "", "BUILD files and unused build code may change");
        assert!(free[1].contains("b.bzl is new"), "{}", free[1]);
        for (p, said) in cases {
            assert!(said.contains(&format!("✗ {p} ")), "{p}: {said}");
        }
        assert_eq!(unknown, [true; 3]);
    }
}
