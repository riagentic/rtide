//! rtide's commands, and `rtide check`: whether a project still keeps the
//! promises a person approved. No window and no AI: an answer in words and an exit code, for a
//! script, a git hook or an agent to stop on.
use crate::book::Book;
use crate::fool;
use crate::promise::{self, Crate, LOCK_FILE, Lock, Promise};
use crate::since::{self, Since};
use crate::sys;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const HELP: &str = "\
rtide: a desktop IDE and promise desk for Rattle

  rtide                              opens the window
  rtide check [FOLDER] [--since VERSION] [--assume NAME]...
                                     checks the project in FOLDER (or around this folder)
                                     against the promises approved in its promises.lock
  rtide attack [NAME] [--since VERSION] [--suggest]
                                     gives the functions of the project around this folder,
                                     or just NAME, wrong code: what Rattle still accepts
                                     shows a weak promise

check fails if an approved promise was changed or removed, if Rattle can't prove the
code, or if the build assumes something without proof (`axioms`). --assume allows one
such assumption, by the name it has in BUILD.bazel.

check --since also fails if an approval or a build setting differs from that git version
(a commit, tag or branch you trust), and shows how.

attack needs no AI and works in a copy, never in the project. Rattle checks every wrong
version, so a big project takes long. It fails if a plain fake (always 0, does nothing) is
accepted, or if a promise couldn't be tried. A small mistake that is accepted (< for <=, one
wrong part of a struct) is shown and fails nothing: it may be harmless. No fake accepted
is a good sign, not a proof that the promises say all you mean.

attack --since leaves out each function that is as it was in that git version, with all
that its attacks rest on: its promise, code and proofs, and what those name. It doesn't
know how those functions did then, and doesn't compare Rattle itself.

attack --suggest also looks for simple lines that would stop what got through, and prints
them; it changes nothing. Rattle proves that the code as it is keeps each one. Whether you
mean it, only you can say: if the code has a mistake, a line may promise that mistake.

Exit codes: 0 good, 1 not good or not known, 2 wrong command.
";

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Help,
    Check { folder: String, since: Option<String>, assume: Vec<String> },
    Attack { name: Option<String>, since: Option<String>, suggest: bool },
}

/// The command in the arguments; `None`: the window's.
pub fn parse(args: &[String]) -> Option<Result<Ask, String>> {
    let (first, rest) = args.split_first()?;
    if matches!(first.as_str(), "--help" | "-h" | "help") {
        return Some(Ok(Ask::Help));
    }
    if first == "attack" {
        return Some(attacked(rest));
    }
    (first == "check").then(|| {
        let (mut folder, mut since, mut assume, mut rest) = (None, None, vec![], rest.iter());
        while let Some(a) = rest.next() {
            match a.as_str() {
                "--help" | "-h" => return Ok(Ask::Help),
                "--assume" => assume.push(rest.next().ok_or("--assume needs a name.")?.clone()),
                "--since" if since.is_none() => since = Some(rest.next().ok_or("--since needs a git version.")?.clone()),
                "--since" => return Err("One --since at a time.".into()),
                a if a.starts_with('-') => return Err(format!("check has no option {a}.")),
                a if folder.is_none() => folder = Some(a.to_string()),
                a => return Err(format!("One folder at a time: what is {a}?")),
            }
        }
        Ok(Ask::Check { folder: folder.unwrap_or_else(|| ".".into()), since, assume })
    })
}

fn attacked(args: &[String]) -> Result<Ask, String> {
    let (mut name, mut since, mut suggest, mut args) = (None, None, false, args.iter());
    while let Some(a) = args.next() {
        match a.as_str() {
            "--help" | "-h" => return Ok(Ask::Help),
            "--since" if since.is_none() => since = Some(args.next().ok_or("--since needs a git version.")?.clone()),
            "--since" => return Err("One --since at a time.".into()),
            "--suggest" => suggest = true,
            a if a.starts_with('-') => return Err(format!("attack has no option {a}.")),
            a if name.is_none() => name = Some(a.to_string()),
            _ => return Err("One function at a time.".into()),
        }
    }
    Ok(Ask::Attack { name, since, suggest })
}

/// Does what the arguments ask and gives the exit code; `None`: open the window.
pub fn command(args: &[String]) -> Option<i32> {
    Some(match parse(args)? {
        Ok(Ask::Help) => {
            print!("{HELP}");
            0
        }
        Ok(Ask::Check { folder, since, assume }) => match asked_of(&folder, since) {
            Ok((root, since)) => match check(&root, since.as_ref(), &assume) {
                Ok(kept) => {
                    println!("{kept}");
                    0
                }
                Err(why) => {
                    println!("{}\nfailed", why.join("\n"));
                    1
                }
            },
            Err(e) => usage(&e),
        },
        Ok(Ask::Attack { name, since, suggest }) => match asked_of(".", since).and_then(|(root, since)| fool::attack(&root, name.as_deref(), since.as_ref(), suggest)) {
            Ok(held) => {
                println!("{}", if held { "ok" } else { "failed" });
                i32::from(!held)
            }
            Err(e) => usage(&e),
        },
        Err(e) => usage(&e),
    })
}

fn usage(e: &str) -> i32 {
    eprintln!("{e}\nSee: rtide --help");
    2
}

/// The project in or around `folder`, and its version to compare with.
fn asked_of(folder: &str, since: Option<String>) -> Result<(PathBuf, Option<Since>), String> {
    let root = project_at(folder)?;
    let since = since.map(|v| Since::at(&root, &v)).transpose()?;
    Ok((root, since))
}

/// The Rattle project in `folder` or the nearest around it.
fn project_at(folder: &str) -> Result<PathBuf, String> {
    let at = std::fs::canonicalize(folder).map_err(|e| format!("{folder}: {e}"))?;
    at.ancestors().find(|d| d.join("MODULE.bazel").is_file()).map(Path::to_path_buf).ok_or_else(|| format!("No project (MODULE.bazel) in {folder} or around it."))
}

/// What is kept, or everything that is wrong.
fn check(root: &Path, since: Option<&Since>, assume: &[String]) -> Result<String, Vec<String>> {
    let one = |e: String| vec![e];
    let read = || Book::read(root.to_string_lossy().into_owned());
    let changed = |loaded: &[String]| since.map_or(vec![], |s| s.changed(root, loaded));
    let book = read();
    // The cheap questions first: no build can help a promise that is gone, and
    // Bazel runs only by settings that are trusted.
    none([changed(&[]), broken(&book)].concat())?;
    let labels: Vec<String> = approved(&book).filter_map(|p| promise::crate_of(&p.path, &book.crates)).map(label).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    let rules = rules(&bazel(root, &query("build", "kind(rule, //...:all)"), true).map_err(one)?, &book.root);
    let loaded = if since.is_some() { loaded(&bazel(root, &query("label", "buildfiles(//...)"), true).map_err(one)?) } else { vec![] };
    none([changed(&loaded), loose(&book, &rules, assume)].concat())?;
    eprintln!("Asking Rattle to prove the code…");
    bazel(root, &build_args(&labels), false).map_err(one)?;
    if read().digest != book.digest || !changed(&loaded).is_empty() {
        return Err(one("✗ The code changed while it was checked: check again.".into()));
    }
    let same = since.map(|s| format!("· approvals and build settings are those of {}\n", s.name));
    let rattle = since.and_then(|_| since::rattle(root)).map(|r| format!("· Rattle itself is not compared: {r}\n"));
    Ok([same, rattle, Some(kept(&book))].into_iter().flatten().collect())
}

fn none(wrong: Vec<String>) -> Result<(), Vec<String>> {
    if wrong.is_empty() { Ok(()) } else { Err(wrong) }
}

fn approved(book: &Book) -> impl Iterator<Item = &Promise> {
    book.all.iter().filter(|p| book.locks.contains_key(&p.id))
}

fn label(c: &Crate) -> String {
    format!("//{}:{}", c.package, c.name)
}

/// Asks for the project as Bazel worked it out: macros and variables in a
/// BUILD file can't hide what they say.
fn query(output: &str, what: &str) -> Vec<String> {
    ["query", "--color=no", "--curses=no", "--noshow_progress", &format!("--output={output}"), what].map(String::from).to_vec()
}

/// The project's own build code in the labels of what its BUILD files load.
fn loaded(labels: &str) -> Vec<String> {
    let own = labels.lines().filter_map(|l| l.strip_prefix("//"));
    own.filter(|l| l.ends_with(".bzl") || l.ends_with(".scl")).map(|l| l.replacen(':', "/", 1).trim_start_matches('/').to_string()).collect()
}

/// The approved crates by name: `//...` leaves out those tagged `manual`. The
/// flags take back what a .bazelrc could use to leave a proof out.
fn build_args(labels: &[String]) -> Vec<String> {
    let fixed = ["build", "--color=no", "--curses=no", "--noshow_progress", "--ui_event_filters=-info,-debug", "--build", "--run_validations", "--build_tag_filters=", "--", "//..."];
    fixed.into_iter().map(String::from).chain(labels.iter().cloned()).collect()
}

/// Runs Bazel in the project, its messages shown as they come: its output, if wanted.
fn bazel(root: &Path, args: &[String], output: bool) -> Result<String, String> {
    let out = Command::new("env")
        .args(sys::job_args("bazel", args))
        .env("PATH", sys::path_env(&sys::home()))
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(if output { Stdio::piped() } else { Stdio::null() })
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("✗ Couldn't start Bazel: {e}"))?;
    match (out.status.success(), output) {
        (true, _) => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        (false, true) => Err("✗ Bazel can't read this project (see above). On a new machine, open it in rtide once and press Repair.".into()),
        (false, false) => Err("✗ The code isn't proved (see above).".into()),
    }
}

/// What the files alone show to be wrong.
fn broken(book: &Book) -> Vec<String> {
    if book.locks.is_empty() {
        return vec![format!("✗ No approved promises in {LOCK_FILE}: approve them in rtide (Promises, Ctrl+Shift+P).")];
    }
    let changed = approved(book).filter(|p| promise::lock(p, &book.locks) == Lock::Changed).map(|p| {
        let lines = promise::near(&promise::diff(&book.locks[&p.id], &p.approved_text()));
        let diff: String = lines.iter().map(|(c, l)| format!("\n    {c} {l}")).collect();
        format!("✗ {} changed since it was approved ({}:{}):{diff}", p.id, p.path, p.line)
    });
    let gone = promise::gone(&book.all, &book.locks).into_iter().map(|id| format!("✗ {id} was approved, but it is gone."));
    let apart = approved(book).filter(|p| !built(book, p)).map(|p| format!("✗ {} is in {}, which no `mod` brings into its crate: it isn't built.", p.id, p.path));
    changed.chain(gone).chain(apart).collect()
}

/// Whether each file above a promise's own names the next with `mod`.
pub fn built(book: &Book, p: &Promise) -> bool {
    let package = promise::crate_of(&p.path, &book.crates).map_or("", |c| &c.package);
    let inside = p.path.strip_prefix(package).unwrap_or(&p.path).trim_start_matches('/').trim_start_matches("src/");
    let inside = inside.rsplit_once('.').map_or(inside, |(s, _)| s);
    let modules: Vec<&str> = inside.strip_suffix("/mod").unwrap_or(inside).split('/').collect();
    if matches!(modules[..], ["main" | "lib"]) {
        return true;
    }
    let src = if package.is_empty() { "src".to_string() } else { format!("{package}/src") };
    (0..modules.len()).all(|n| {
        let above = modules[..n].join("/");
        let files = if n == 0 { ["main".to_string(), "lib".into()] } else { [above.clone(), format!("{above}/mod")] };
        let names = |line: &str| line.trim().strip_suffix(';').is_some_and(|l| l.strip_suffix(modules[n]).is_some_and(|l| l.trim_end().ends_with("mod")) && !l.starts_with("//"));
        files.iter().flat_map(|f| [format!("{src}/{f}.rt"), format!("{src}/{f}.rs")]).any(|f| book.text(&f).lines().any(names))
    })
}

/// A build rule, as far as it says what is proved.
#[derive(Clone, Debug, Default, PartialEq)]
struct Rule {
    label: String,
    unproved: bool,
    left_out: Vec<String>,
    /// `proves_on_build = False`: a build of it checks no proof.
    unchecked: bool,
    axioms: Vec<String>,
    root: String,
}

/// The rules in what `bazel query --output=build` prints for the project in `root`.
fn rules(text: &str, root: &str) -> Vec<Rule> {
    let (mut out, mut package, mut rule) = (vec![], "", None::<Rule>);
    for l in text.lines() {
        // `# /root/package/BUILD.bazel:3:14`, before each rule.
        let file = l.strip_prefix("# ").and_then(|l| l.strip_prefix(root)?.strip_prefix('/')?.split(':').next());
        if let Some(at) = file.and_then(|f| f.strip_suffix("BUILD.bazel").or_else(|| f.strip_suffix("BUILD"))) {
            package = at.trim_end_matches('/');
        } else if l == ")" {
            out.extend(rule.take());
        } else if !l.starts_with(['#', ' ']) && l.ends_with('(') {
            rule = Some(Rule::default());
        } else if let (Some(r), Some((name, value))) = (&mut rule, l.trim().trim_end_matches(',').split_once(" = ")) {
            let texts = || value.split('"').skip(1).step_by(2).map(String::from).collect::<Vec<_>>();
            match name {
                "name" => r.label = format!("//{package}:{}", texts().concat()),
                "proved" => r.unproved = value == "False",
                "proves_on_build" => r.unchecked = value == "False",
                "unproved" => r.left_out = texts(),
                "axioms" => r.axioms = texts(),
                "root" => r.root = texts().concat(),
                _ => {}
            }
        }
    }
    out
}

/// Where a build that ends well would prove less than it seems to.
fn loose(book: &Book, rules: &[Rule], assume: &[String]) -> Vec<String> {
    let mut out = vec![];
    for c in &book.crates {
        if !approved(book).any(|p| promise::crate_of(&p.path, &book.crates) == Some(c)) {
            continue;
        }
        let label = label(c);
        // A program with foreign code is two rules: its crate's says what is proved.
        let of: Vec<&Rule> = rules.iter().filter(|r| r.label == label || r.label == format!("{label}.crate")).collect();
        let roots = ["main.rt", "lib.rt", "main.rs", "lib.rs"].map(|f| format!("//{}:src/{f}", c.package));
        if of.is_empty() {
            out.push(format!("✗ Bazel has no {label}."));
        } else if of.iter().all(|r| r.root.is_empty()) {
            out.push(format!("✗ {label} isn't built by Rattle."));
        } else if of.iter().any(|r| r.unproved) != c.unproved || of.iter().flat_map(|r| &r.left_out).ne(&c.left_out) {
            out.push(format!("✗ {label} leaves out proofs in a way its approved promises don't say."));
        } else if of.iter().any(|r| !r.root.is_empty() && !roots.contains(&r.root)) {
            out.push(format!("✗ {label} is built from another file than src/main or src/lib."));
        }
    }
    // The rules made beside it say the same.
    let own = |r: &&Rule| !r.label.ends_with(".dev") && !r.label.ends_with(".tests");
    out.extend(rules.iter().filter(|r| r.unchecked).filter(own).map(|r| format!("✗ {} has `proves_on_build = False`: its proofs aren't checked.", r.label)));
    let assumed: std::collections::BTreeSet<&String> = rules.iter().flat_map(|r| &r.axioms).filter(|a| !assume.contains(a)).collect();
    out.extend(assumed.into_iter().map(|a| format!("✗ {a} is assumed without proof (`axioms`). If you accept that: --assume '{a}'")));
    out
}

/// The answer when all is well.
fn kept(book: &Book) -> String {
    let (bare, proved): (Vec<&Promise>, Vec<&Promise>) = approved(book).partition(|p| p.is("unproved"));
    let new = book.all.iter().filter(|p| !p.clauses.is_empty() && promise::lock(p, &book.locks) == Lock::New).count();
    let note = |n: usize, what: &str| if n == 0 { String::new() } else { format!("· {n} {what}\n") };
    format!(
        "{}{}✓ {} approved, unchanged and proved\nok",
        note(bare.len(), "approved as unproved: nothing checks that the code keeps them"),
        note(new, "not approved yet"),
        proved.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::promise::Locks;

    const BUILD: &str = "rattle_binary(\n    name = \"a\",\n)\n";
    const DEEP: &str = "pub fn f(x: u8) -> u8 ensures { result ≡ x } { x }";

    fn files(main: &str, deep: &str, build: &str) -> Vec<(String, String)> {
        [("BUILD.bazel", build), ("src/main.rt", main), ("src/m/deep.rt", deep), ("src/m.rt", "pub mod deep;")].map(|(p, t)| (p.to_string(), t.to_string())).to_vec()
    }

    fn locks(files: Vec<(String, String)>) -> Locks {
        Book::of(files, Locks::new()).all.iter().map(|p| (p.id.clone(), p.approved_text())).collect()
    }

    fn asked(args: &str) -> Option<Result<Ask, String>> {
        parse(&args.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn only_its_own_words_are_commands() {
        assert_eq!(asked(""), None);
        assert_eq!(asked("--hidden"), None, "the window's own flags stay its own");
        assert_eq!(asked("--help"), Some(Ok(Ask::Help)));
        assert_eq!(asked("check"), Some(Ok(Ask::Check { folder: ".".into(), since: None, assume: vec![] })));
        assert_eq!(asked("check p --assume a::ffi --since v1 --assume b"), Some(Ok(Ask::Check { folder: "p".into(), since: Some("v1".into()), assume: vec!["a::ffi".into(), "b".into()] })));
        assert_eq!(asked("attack"), Some(Ok(Ask::Attack { name: None, since: None, suggest: false })));
        assert_eq!(asked("attack a::f"), Some(Ok(Ask::Attack { name: Some("a::f".into()), since: None, suggest: false })));
        assert_eq!(asked("attack --since v1 a::f"), Some(Ok(Ask::Attack { name: Some("a::f".into()), since: Some("v1".into()), suggest: false })));
        assert_eq!(asked("attack --suggest f"), Some(Ok(Ask::Attack { name: Some("f".into()), since: None, suggest: true })));
        for bad in ["attack a b", "attack --all", "attack --since", "attack --since a --since b", "check --asume x", "check --assume", "check a b", "check --since", "check --since a --since b"] {
            assert!(asked(bad).unwrap().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_changed_gone_or_unbuilt_promise_is_broken() {
        let good = files("mod m;", DEEP, BUILD);
        let locks = locks(good.clone());
        assert_eq!(locks.keys().collect::<Vec<_>>(), ["a::m::deep::f"]);
        let broken = |f| broken(&Book::of(f, locks.clone()));
        assert_eq!(broken(good), Vec::<String>::new());
        assert_eq!(broken(files("mod m;", &DEEP.replace("{ x }", "{ x + 0 }"), BUILD)), Vec::<String>::new(), "code may change");
        let changed = broken(files("mod m;", &DEEP.replace("≡ x", "≤ x"), BUILD));
        assert!(changed[0].contains("changed since") && changed[0].contains("    - ") && changed[0].contains("≤ x"), "{changed:?}");
        assert!(broken(files("mod m;", "", BUILD))[0].contains("it is gone"));
        assert!(broken(files("// mod m;", DEEP, BUILD))[0].contains("isn't built"));
        assert!(broken(files("mod m;", DEEP, &BUILD.replace("\",", "\", proved = False,")))[0].contains("#[unproved]"));
        assert!(super::broken(&Book::of(files("mod m;", DEEP, BUILD), Locks::new()))[0].contains("No approved"), "a lost lock file is no pass");
    }

    #[test]
    fn a_build_that_proves_less_is_no_pass() {
        let f = files("mod m;", DEEP, BUILD);
        let book = Book::of(f.clone(), locks(f));
        let rule = |more: &str| rules(&format!("# /p/BUILD.bazel:3:14\n_binary(\n  name = \"a\",\n{more}  root = \"//:src/main.rt\",\n)\n# Rule a instantiated at\n#   /p/x/BUILD.bazel:3:14  in <toplevel>\n\n# /p/low/BUILD.bazel:1:1\n_library(\n  name = \"b\",\n  axioms = [],\n)\n"), "/p");
        let wrong = |more: &str, assume: &[String]| loose(&book, &rule(more), assume).join("\n");
        assert_eq!(rule("").iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["//:a", "//low:b"]);
        assert_eq!(wrong("  proved = True,\n  unproved = [],\n", &[]), "");
        assert!(wrong("  proved = False,\n", &[]).contains("leaves out"));
        assert!(wrong("  unproved = [\"m\"],\n", &[]).contains("leaves out"));
        assert!(wrong("  proves_on_build = False,\n", &[]).contains("aren't checked"));
        assert!(wrong("  axioms = [\"Prim.Axiom.lem\"],\n", &[]).contains("--assume 'Prim.Axiom.lem'"));
        assert_eq!(wrong("  axioms = [\"Prim.Axiom.lem\"],\n", &["Prim.Axiom.lem".into()]), "");
        assert!(loose(&book, &[], &[])[0].contains("has no //:a"));
        assert!(loose(&book, &rules("# /p/BUILD.bazel:1:1\ngenrule(\n  name = \"a\",\n)\n", "/p"), &[])[0].contains("isn't built by Rattle"));
        assert_eq!(loaded("//:BUILD.bazel\n//:a.bzl\n//low:x/b.bzl\n@@rattle+//bazel:rules.bzl\n"), ["a.bzl", "low/x/b.bzl"]);
        assert!(loose(&book, &rules("# /p/BUILD.bazel:1:1\n_binary(\n  name = \"a\",\n  root = \"//:src/x.rt\",\n)\n", "/p"), &[])[0].contains("another file"));
    }

    #[test]
    fn the_answer_counts_what_is_proved() {
        let f = files("mod m;\nfn g() -> u8 ensures { result ≡ 1 } { 1 }", DEEP, BUILD);
        let mut some = locks(f.clone());
        assert_eq!(kept(&Book::of(f.clone(), some.clone())), "✓ 2 approved, unchanged and proved\nok");
        some.remove("a::g");
        assert_eq!(kept(&Book::of(f, some)), "· 1 not approved yet\n✓ 1 approved, unchanged and proved\nok");
        let f = files("mod m;", DEEP, &BUILD.replace("\",", "\", proved = False,"));
        assert!(kept(&Book::of(f.clone(), locks(f))).starts_with("· 1 approved as unproved"));
    }
}
