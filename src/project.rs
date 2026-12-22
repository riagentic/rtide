//! A Rattle project as plain data: the files a new one starts with, its
//! targets, its link to the Rattle checkout, its file tree and its commands.
//! No I/O here: `sys` reads and writes, this decides.
use crate::Mode;

/// A project's name, as `cargo new` takes it: `-` allowed, and its crate
/// (Rattle's crate names are identifiers) has `_` there instead.
pub fn check_name(name: &str) -> Result<(), String> {
    let ok_start = name.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    let ok_rest = name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    match () {
        _ if name.is_empty() => Err("Give the project a name.".into()),
        _ if name.len() > 64 => Err("Use at most 64 characters.".into()),
        _ if !ok_start || !ok_rest => {
            Err("Use lowercase letters, digits, _ and - (like hello-world), starting with a letter.".into())
        }
        _ if ["test", "main", "core", "std", "alloc", "self", "crate", "super"].contains(&crate_name(name).as_str()) => {
            Err(format!("\"{name}\" is reserved; pick another name."))
        }
        _ => Ok(()),
    }
}

/// The Bazel module path a project points at: the checkout's `rattle/` folder.
pub fn module_root(rattle_home: &str) -> String {
    format!("{}/rattle", rattle_home.trim_end_matches('/'))
}

/// The files of a new project, like `cargo new`: a binary that prints a
/// greeting, one test, and the Bazel files that tie it to Rattle.
/// Used when there is no checkout yet to copy them from.
const RULES_RUST: &str = "bazel_dep(name = \"rules_rust\", version = \"0.74.0\")";
const RUST: &str = r#"rust = use_extension("@rules_rust//rust:extensions.bzl", "rust")
rust.toolchain(
    edition = "2024",
    extra_exec_rustc_flags = ["-Clink-arg=-fuse-ld=bfd"],
    extra_rustc_flags = [
        "-Copt-level=3",
        "-Clink-arg=-fuse-ld=bfd",
        "-Clink-arg=-Wl,--build-id=sha1",
    ],
    versions = ["nightly/2026-08-15"],
)
use_repo(rust, "rust_toolchains")"#;

/// The Rust toolchain lines a project's MODULE.bazel needs, from Rattle's own
/// MODULE.bazel (`rattle_module`): rules_rust reads only the root module's, and
/// Rattle registers its own only as a dev dependency.
pub fn toolchain(rattle_module: Option<&str>) -> String {
    let m = rattle_module.unwrap_or("");
    let dep = m.lines().find(|l| l.starts_with("bazel_dep(name = \"rules_rust\"")).unwrap_or(RULES_RUST);
    let rust = m
        .find("rust = use_extension(")
        .and_then(|a| m[a..].find("use_repo(rust").map(|b| (a, a + b)))
        .and_then(|(a, b)| m[b..].find('\n').map(|e| &m[a..b + e]))
        .unwrap_or(RUST);
    format!("{dep}\n\n# The Rust that Rattle builds with: rules_rust reads only this, the root module.\n{rust}\n\nregister_toolchains(\"@rust_toolchains//:all\")\n")
}

/// A new project's proofs/Lib.antt: without it even `2 + 2 == 4` has an unanswered goal.
pub const PROOFS_LIB: &str = "-- Proofs of the goals in src/. The default tactic tries each goal no proof here answers.\nfrom RattleGenerated.Prelude use ThisTarget\nmod proofs ⦃this_target : ThisTarget⦄ where\npub from Rattle.core.specs.Lemmas.Auto use auto as default_tactic\n";

/// A project made before its MODULE.bazel carried the Rust toolchain (its
/// .bazelrc names `@rules_rust`, which Bazel then can't find): the module with
/// the toolchain added, or `None` when it has it.
pub fn add_toolchain(module: &str, rattle_module: Option<&str>) -> Option<String> {
    (!module.contains("bazel_dep(name = \"rules_rust\"")).then(|| format!("{}\n{}", module.trim_end(), toolchain(rattle_module)))
}

/// Rattle's checked standard library, shared by every project: without it each
/// one proves the library again, for minutes.
pub const CACHE: &str = "--disk_cache=~/.cache/rtide/bazel";

/// A .bazelrc with the shared cache added, or `None` when it names one. It goes
/// first, so whatever the file or its imports say later wins.
pub fn add_cache(bazelrc: &str) -> Option<String> {
    (!bazelrc.contains("--disk_cache")).then(|| format!("# One cache for every project: it reuses the standard library's proofs.\nbuild {CACHE}\n{bazelrc}"))
}

/// The proofs/Lib.antt files a project lacks: one for each package that builds
/// a crate in Rattle's own dialect (`.rt`; Rust's `.rs` needs none).
pub fn missing_proofs(entries: &[(String, bool)], targets: &[Target]) -> Vec<String> {
    let mut out: Vec<String> = targets
        .iter()
        .filter(|t| t.kind != Kind::Test)
        .filter_map(|t| t.label.strip_prefix("//")?.split(':').next())
        .map(|pkg| if pkg.is_empty() { String::new() } else { format!("{pkg}/") })
        .filter(|at| entries.iter().any(|(p, dir)| !dir && p.ends_with(".rt") && p.starts_with(&format!("{at}src/"))))
        .map(|at| format!("{at}proofs/Lib.antt"))
        .filter(|f| !entries.iter().any(|(p, _)| p == f))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The crate (and Bazel target) of project `name`: `my-app` → `my_app`, as Cargo does.
pub fn crate_name(name: &str) -> String {
    name.replace('-', "_")
}

pub fn template(name: &str, rattle_home: &str, bazel_version: &str, rattle_module: Option<&str>) -> Vec<(&'static str, String)> {
    let krate = crate_name(name);
    vec![
        ("MODULE.bazel", format!("\"\"\"{name}: a Rattle program.\"\"\"\n\nmodule(name = \"{name}\")\n\nbazel_dep(name = \"rattle\")\n{}", toolchain(rattle_module))),
        (".bazelversion", format!("{bazel_version}\n")),
        (
            ".bazelrc",
            "build --@rules_rust//rust/toolchain/channel=nightly\nbuild --incompatible_strict_action_env\n# One cache for every project: a new one reuses the standard library's proofs.\nbuild --disk_cache=~/.cache/rtide/bazel\nbuild --sandbox_default_allow_network=false\ntest --test_output=errors\n# Where Rattle is on this machine (rtide writes it; git ignores it).\ntry-import %workspace%/user.bazelrc\n".into(),
        ),
        ("user.bazelrc", user_bazelrc(rattle_home)),
        (".gitignore", "/bazel-*\n/MODULE.bazel.lock\n/user.bazelrc\n".into()),
        (
            "BUILD.bazel",
            format!(
                "load(\"@rattle//bazel:rules.bzl\", \"rattle_binary\", \"rattle_test\")\n\nrattle_binary(\n    name = \"{krate}\",\n    deps = [\"@rattle//library/std\"],\n)\n\nrattle_test(\n    name = \"tests\",\n    size = \"small\",\n    crate = \":{krate}\",\n)\n{}",
                mode_rules(&krate)
            ),
        ),
        (
            "src/main.rt",
            "//! Prints a greeting. Printing is IO, so `main` is `#[unconfined]`.\n\n#[unconfined]\nfn main() {\n    println!(\"Hello, world!\");\n}\n\n#[test]\nfn adds() {\n    assert!(2 + 2 == 4);\n}\n".into(),
        ),
        (
            "proofs/Lib.antt",
            PROOFS_LIB.into(),
        ),
        (
            "README.md",
            format!(
                "# {name}\n\nA [Rattle](https://github.com/anthropics/rattle) program.\n\n```sh\nbazel run //:{krate}    # prove, build and run it\nbazel test //...        # run its tests\n```\n"
            ),
        ),
    ]
}

pub fn user_bazelrc(rattle_home: &str) -> String {
    format!("common --override_module=rattle={}\n", module_root(rattle_home))
}

/// How a project finds Rattle.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Ok,
    /// No `user.bazelrc` override and no `local_path_override`.
    Missing,
    /// It points elsewhere: the path it names.
    Elsewhere(String),
}

pub fn link(user_bazelrc: Option<&str>, module: &str, rattle_home: &str) -> Link {
    if module.contains("local_path_override") {
        return Link::Ok;
    }
    let named = user_bazelrc.and_then(|t| {
        t.lines().filter(|l| !l.trim_start().starts_with('#')).find_map(|l| l.split("--override_module=rattle=").nth(1))
    });
    match named.map(|p| p.trim().trim_end_matches('/')) {
        None => Link::Missing,
        Some(p) if p == module_root(rattle_home) => Link::Ok,
        Some(p) => Link::Elsewhere(p.to_string()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Binary,
    Library,
    Test,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub label: String,
    pub kind: Kind,
    /// A test's: the crate it tests.
    pub tests: Option<String>,
}

/// A rule's text attribute.
fn said<'a>(call: &'a str, attribute: &str) -> Option<&'a str> {
    call.split(attribute).skip(1).find_map(|rest| rest.trim_start().strip_prefix('=')?.trim_start().strip_prefix('"')?.split('"').next())
}

/// The test target of a file's package, the innermost: (package, target, the crate it tests).
pub fn test_target<'a>(path: &str, all: &'a [Target]) -> Option<(&'a str, &'a str, &'a str)> {
    all.iter()
        .filter_map(|t| Some((t.label.strip_prefix("//")?.split(':').next()?, t.label.as_str(), t.tests.as_deref()?)))
        .filter(|(pkg, ..)| pkg.is_empty() || path.strip_prefix(pkg).is_some_and(|r| r.starts_with('/')))
        .max_by_key(|(pkg, ..)| pkg.len())
}

/// The Rattle targets in a project's BUILD files, given as (package, text).
pub fn targets(builds: &[(String, String)]) -> Vec<Target> {
    let mut out = vec![];
    for (pkg, text) in builds {
        for (rule, kind) in [("rattle_binary(", Kind::Binary), ("rattle_library(", Kind::Library), ("rattle_test(", Kind::Test)] {
            for (at, _) in text.match_indices(rule) {
                if text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let call = &text[at + rule.len()..];
                let call = &call[..call.find("\n)").unwrap_or(call.len())];
                if let Some(n) = said(call, "name") {
                    // A test names the crate whose tests it runs.
                    let tests = said(call, "crate").filter(|_| kind == Kind::Test).map(|c| c.rsplit([':', '/']).next().unwrap_or(c).to_string());
                    out.push(Target { label: format!("//{pkg}:{n}"), kind, tests });
                }
            }
        }
    }
    out
}

/// A mode's target name suffix: `NAME_unproved`, `NAME_release`.
pub fn suffix(mode: Mode) -> &'static str {
    match mode {
        Mode::Proved => "",
        Mode::Unproved => "_unproved",
        Mode::Release => "_release",
    }
}

/// What the mode picker says.
pub fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Proved => "Proved: checks every proof",
        Mode::Unproved => "Unproved: no proofs, fastest build",
        Mode::Release => "Release: proved, fastest program (O3)",
    }
}

/// The label Run builds in `mode`.
pub fn in_mode(label: &str, mode: Mode) -> String {
    format!("{label}{}", suffix(mode))
}

/// A binary's unproved and release builds, for its BUILD.bazel. `manual`:
/// `//...` (Build, Test) leaves them out.
pub fn mode_rules(name: &str) -> String {
    format!(
        "\nrattle_binary(\n    name = \"{name}_unproved\",\n    proved = False,\n    tags = [\"manual\"],\n    deps = [\"@rattle//library/std\"],\n)\n\nrattle_binary(\n    name = \"{name}_release\",\n    o3 = True,\n    tags = [\"manual\"],\n    deps = [\"@rattle//library/std\"],\n)\n"
    )
}

/// A mode's build of another binary in `all`, not one to pick by itself.
pub fn is_mode_build(label: &str, all: &[Target]) -> bool {
    [Mode::Unproved, Mode::Release].iter().any(|&m| label.strip_suffix(suffix(m)).is_some_and(|base| all.iter().any(|t| t.label == base)))
}

/// A new name for a file or folder, in the same folder: refused when empty,
/// a path, or unchanged.
pub fn check_new_name(old: &str, new: &str) -> Result<(), String> {
    match new.trim() {
        "" => Err("Give it a name.".into()),
        n if n.contains('/') || n == "." || n == ".." => Err("A name only, without /.".into()),
        n if n == old => Err("That's its name already.".into()),
        _ => Ok(()),
    }
}

/// Where `path` is once `from` is renamed (moved) to `to`: itself, or
/// inside that folder; `None` when it is neither.
pub fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    if path == from {
        return Some(to.to_string());
    }
    path.strip_prefix(from).filter(|rest| rest.starts_with('/')).map(|rest| format!("{to}{rest}"))
}

/// One row of the file tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub path: String,
    pub name: String,
    pub depth: usize,
    pub dir: bool,
    pub open: bool,
}

/// The rows that show: an entry shows when every folder above it is open.
/// `entries` are paths relative to the project, in tree order.
pub fn rows(entries: &[(String, bool)], open: &[String]) -> Vec<Row> {
    entries
        .iter()
        .filter(|(p, _)| {
            let parts: Vec<&str> = p.split('/').collect();
            (1..parts.len()).all(|n| open.contains(&parts[..n].join("/")))
        })
        .map(|(p, dir)| Row {
            path: p.clone(),
            name: p.rsplit('/').next().unwrap_or(p).to_string(),
            depth: p.matches('/').count(),
            dir: *dir,
            open: *dir && open.contains(p),
        })
        .collect()
}

/// What the right panel's buttons do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Run,
    Debug,
    Test,
    Build,
    Check,
    Clean,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Run => "Run",
            Action::Debug => "Debug",
            Action::Test => "Test",
            Action::Build => "Build",
            Action::Check => "Check proofs",
            Action::Clean => "Clean",
        }
    }

    /// Whether it needs a binary to aim at.
    pub fn needs_binary(self) -> bool {
        matches!(self, Action::Run | Action::Debug)
    }
}

/// The arguments in a typed line, as a shell splits them: quotes keep spaces,
/// a backslash the next character; nothing is expanded.
pub fn words(typed: &str) -> Result<Vec<String>, String> {
    let (mut out, mut word, mut quote) = (vec![], None::<String>, None);
    let mut chars = typed.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None | Some('"'), '\\') => word.get_or_insert_default().push(chars.next().ok_or("The arguments end in a lone \\.")?),
            (None, c) if c.is_whitespace() => out.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("The arguments have a quote that never closes.".into());
    }
    out.extend(word);
    Ok(out)
}

/// Bazel's arguments for an action on `target` (a label, for Run, Debug and
/// Check); `args` are the program's own, for Run and Debug.
pub fn bazel_args(action: Action, target: Option<&str>, args: &[String]) -> Result<Vec<String>, String> {
    let plain = ["--color=no", "--curses=no"];
    let with = |verb: &str, rest: &[&str]| {
        std::iter::once(verb).chain(plain).chain(rest.iter().copied()).map(String::from).collect::<Vec<_>>()
    };
    let aim = || target.ok_or_else(|| "This project has no rattle_binary to aim at.".to_string());
    let own = || (!args.is_empty()).then(|| "--".to_string()).into_iter().chain(args.iter().cloned());
    Ok(match action {
        Action::Run => with("run", &[aim()?]).into_iter().chain(own()).collect(),
        // The backtrace only if it stopped (a crash): `bt` on an ended program fails
        // the batch. gdb exits with the program's code.
        Action::Debug => with("run", &[r#"--run_under=gdb -q -batch -return-child-result -ex run -ex "python gdb.selected_inferior().pid and gdb.execute('bt')" --args"#, aim()?]).into_iter().chain(own()).collect(),
        // Every test's own line, those that passed too.
        Action::Test => with("test", &["--test_output=all", "//..."]),
        Action::Build => with("build", &["//..."]),
        Action::Check => with("run", &[&format!("{}.dev", aim()?)]),
        Action::Clean => vec!["clean".into()],
    })
}

/// Bazel's arguments to run one test. Rattle's runner takes the list of a
/// crate's tests: it gets that list with this one alone.
pub fn one_test_args(target: &str, name: &str) -> Result<Vec<String>, String> {
    if !name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | ':')) {
        return Err(format!("{name} isn't a test's name."));
    }
    let under = format!(
        "--run_under=bash -c 'read -r _ run plain io list _ < <(tail -n 1 \"$0\"); one=$(mktemp); trap \"rm -f $one\" EXIT; \
         while read -r id name rest; do [ \"$name\" = \"{name}\" ] && echo \"$id $name $rest\"; done < \"$list\" > \"$one\"; \
         bash \"$run\" \"$plain\" \"$io\" \"$one\"'"
    );
    Ok(["run", "--color=no", "--curses=no", &under, target].map(String::from).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_check_the_name_and_follow_the_open_file() {
        assert!(check_new_name("a.rt", "b.rt").is_ok());
        for bad in ["", "  ", "x/y", "..", "a.rt"] {
            assert!(check_new_name("a.rt", bad).is_err(), "{bad:?}");
        }
        assert_eq!(moved("/p/src/a.rt", "/p/src/a.rt", "/p/src/b.rt").as_deref(), Some("/p/src/b.rt"));
        assert_eq!(moved("/p/src/a.rt", "/p/src", "/p/lib").as_deref(), Some("/p/lib/a.rt"));
        assert_eq!(moved("/p/srcx/a.rt", "/p/src", "/p/lib"), None, "a name that only starts the same");
    }

    #[test]
    fn modes_build_their_own_targets() {
        assert_eq!(in_mode("//:demo", Mode::Proved), "//:demo");
        assert_eq!(in_mode("//:demo", Mode::Unproved), "//:demo_unproved");
        assert_eq!(in_mode("//:demo", Mode::Release), "//:demo_release");
        let files = template("demo", "/opt/rattle/", "9.3.1", None);
        let build = &files.iter().find(|(f, _)| *f == "BUILD.bazel").unwrap().1;
        let t = targets(&[(String::new(), build.clone())]);
        let labels: Vec<_> = t.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["//:demo", "//:demo_unproved", "//:demo_release", "//:tests"]);
        assert!(build.contains("proved = False") && build.contains("o3 = True") && build.matches("tags = [\"manual\"]").count() == 2, "//... leaves them out");
        assert!(!is_mode_build("//:demo", &t) && is_mode_build("//:demo_unproved", &t) && is_mode_build("//:demo_release", &t));
        let alone = [Target { label: "//:x_release".into(), kind: Kind::Binary, tests: None }];
        assert!(!is_mode_build("//:x_release", &alone), "a binary named so with no base is its own");
    }

    #[test]
    fn names_are_crate_names() {
        assert!(check_name("hello_world").is_ok());
        assert!(check_name("app2").is_ok());
        assert!(check_name("my-app").is_ok(), "as cargo new");
        assert_eq!(crate_name("my-app"), "my_app");
        let files = template("my-app", "/r", "9.3.1", None);
        let get = |p: &str| files.iter().find(|(f, _)| *f == p).map(|(_, t)| t.as_str()).unwrap();
        assert!(get("BUILD.bazel").contains("name = \"my_app\"") && get("BUILD.bazel").contains("crate = \":my_app\"") && !get("BUILD.bazel").contains("my-app"));
        assert!(get("BUILD.bazel").contains("name = \"my_app_unproved\"") && get("README.md").contains("bazel run //:my_app "));
        for bad in ["", "Hello", "2fast", "-app", "a b", "test", "my app"] {
            assert!(check_name(bad).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn a_new_project_builds_its_binary_and_tests() {
        let files = template("demo", "/opt/rattle/", "9.3.1", None);
        let get = |p: &str| files.iter().find(|(f, _)| *f == p).map(|(_, t)| t.as_str()).unwrap();
        assert!(get("MODULE.bazel").contains("module(name = \"demo\")"));
        assert_eq!(get("user.bazelrc"), "common --override_module=rattle=/opt/rattle/rattle\n");
        assert_eq!(get(".bazelversion"), "9.3.1\n");
        assert!(get("src/main.rt").contains("fn main()") && get("src/main.rt").contains("#[test]"));
        let t = targets(&[(String::new(), get("BUILD.bazel").to_string())]);
        assert_eq!((t[0].label.as_str(), t[0].kind, t.last().unwrap().label.as_str(), t.last().unwrap().kind), ("//:demo", Kind::Binary, "//:tests", Kind::Test));
        assert_eq!(link(Some(get("user.bazelrc")), get("MODULE.bazel"), "/opt/rattle"), Link::Ok);
        assert!(get("MODULE.bazel").contains("register_toolchains(\"@rust_toolchains//:all\")"));
        assert!(get(".bazelrc").contains("build --disk_cache=~/.cache/rtide/bazel\n"), "projects share proofs");
        assert!(get("proofs/Lib.antt").contains("as default_tactic"));
    }

    #[test]
    fn the_toolchain_follows_the_checkout() {
        let rattle = "bazel_dep(name = \"rules_rust\", version = \"9.9.9\")\nrust = use_extension(\"@rules_rust//rust:extensions.bzl\", \"rust\")\nrust.toolchain(versions = [\"nightly/2099-01-01\"])\nuse_repo(rust, \"rust_toolchains\")\n\nregister_toolchains(\"@rust_toolchains//:all\", dev_dependency = True)\n";
        let t = toolchain(Some(rattle));
        assert!(t.starts_with("bazel_dep(name = \"rules_rust\", version = \"9.9.9\")\n"));
        assert!(t.contains("rust.toolchain(versions = [\"nightly/2099-01-01\"])\nuse_repo(rust, \"rust_toolchains\")\n"));
        assert!(!t.contains("dev_dependency"));
        assert!(toolchain(None).contains("nightly/2026-08-15"), "no checkout yet: the known one");
        let old = "module(name = \"my_test\")\n\nbazel_dep(name = \"rattle\")\n";
        let fixed = add_toolchain(old, Some(rattle)).unwrap();
        assert!(fixed.starts_with(old) && fixed.contains("bazel_dep(name = \"rules_rust\", version = \"9.9.9\")"));
        assert_eq!(add_toolchain(&fixed, Some(rattle)), None, "once is enough");
    }

    #[test]
    fn repair_shares_the_cache_once() {
        let fixed = add_cache("build --x\n").unwrap();
        assert!(fixed.contains("\nbuild --disk_cache=~/.cache/rtide/bazel\nbuild --x\n"));
        assert_eq!(add_cache(&fixed), None);
        assert!(template("a", "/r", "9", None).iter().any(|(f, t)| *f == ".bazelrc" && add_cache(t).is_none() && t.contains(CACHE)));
    }

    #[test]
    fn repair_adds_proofs_only_where_a_crate_needs_them() {
        let e: Vec<(String, bool)> = ["hive/src/lib.rt", "hive/proofs/Lib.antt", "game/src/main.rs", "hello/src/main.rt"].iter().map(|p| (p.to_string(), false)).collect();
        let bin = |label: &str| Target { label: label.into(), kind: Kind::Binary, tests: None };
        assert_eq!(missing_proofs(&e, &[bin("//hive:hive"), bin("//game:game"), bin("//hello:hello"), bin("//hello:hello_release")]), ["hello/proofs/Lib.antt"]);
        assert_eq!(missing_proofs(&[("src/main.rt".into(), false)], &[bin("//:app")]), ["proofs/Lib.antt"]);
        assert!(missing_proofs(&e, &[]).is_empty());
    }

    #[test]
    fn the_link_to_rattle() {
        let m = "bazel_dep(name = \"rattle\")";
        assert_eq!(link(None, m, "/r"), Link::Missing);
        assert_eq!(link(Some("# common --override_module=rattle=/r/rattle"), m, "/r"), Link::Missing);
        assert_eq!(link(Some("common --override_module=rattle=/x/rattle\n"), m, "/r"), Link::Elsewhere("/x/rattle".into()));
        assert_eq!(link(None, "local_path_override(module_name = \"rattle\")", "/r"), Link::Ok);
    }

    #[test]
    fn targets_in_packages() {
        let b = "load(\"@rattle//bazel:rules.bzl\", \"rattle_library\")\n\nrattle_library(\n    name = \"hive\",\n    deps = [],\n)\nmy_rattle_binary(name = \"no\")\n";
        assert_eq!(targets(&[("hive".into(), b.into())]), [Target { label: "//hive:hive".into(), kind: Kind::Library, tests: None }]);
    }

    #[test]
    fn the_tree_shows_open_folders_only() {
        let e: Vec<(String, bool)> =
            [("src", true), ("src/a", true), ("src/a/x.rt", false), ("src/main.rt", false), ("BUILD.bazel", false)]
                .iter()
                .map(|(p, d)| (p.to_string(), *d))
                .collect();
        let names = |open: &[&str]| {
            let open: Vec<String> = open.iter().map(|s| s.to_string()).collect();
            rows(&e, &open).into_iter().map(|r| r.path).collect::<Vec<_>>()
        };
        assert_eq!(names(&[]), ["src", "BUILD.bazel"]);
        assert_eq!(names(&["src"]), ["src", "src/a", "src/main.rt", "BUILD.bazel"]);
        assert_eq!(names(&["src", "src/a"]).len(), 5);
        assert_eq!(names(&["src/a"]), ["src", "BUILD.bazel"], "a closed parent hides its open child");
        let r = &rows(&e, &["src".into()])[2];
        assert_eq!((r.name.as_str(), r.depth, r.dir), ("main.rt", 1, false));
    }

    #[test]
    fn a_file_is_tested_by_its_own_packages_target() {
        let rule = |n: &str, c: &str| format!("rattle_test(\n    name = \"{n}\",\n    crate = \"{c}\",\n)\n");
        let all = targets(&[("".into(), rule("tests", ":app")), ("lib/x".into(), rule("t", "//lib/x:x"))]);
        assert_eq!(test_target("src/main.rt", &all), Some(("", "//:tests", "app")));
        assert_eq!(test_target("lib/x/src/a.rt", &all), Some(("lib/x", "//lib/x:t", "x")));
        assert_eq!(test_target("lib/xy/a.rt", &all), Some(("", "//:tests", "app")));
        assert_eq!(test_target("a.rt", &[]), None);
    }

    /// The script against a stand-in for Rattle's runner.
    #[test]
    fn one_test_runs_alone() {
        let d = std::env::temp_dir().join(format!("rtide-one-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("run.sh"), "echo \"$1 $2\"; cat \"$3\"\n").unwrap();
        std::fs::write(d.join("list"), "1f app::a\n2f app::ab panics it broke\n").unwrap();
        std::fs::write(d.join("tests.sh"), "#!/bin/sh\nexec run.sh plain io list \"$@\"\n").unwrap();
        let under = one_test_args("//:t", "app::ab").unwrap()[3].strip_prefix("--run_under=").unwrap().to_string();
        let out = std::process::Command::new("bash").args(["-c", &format!("{under} ./tests.sh")]).current_dir(&d).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "plain io\n2f app::ab panics it broke\n", "{out:?}");
        assert!(one_test_args("//:t", "a\"; rm").is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn typed_arguments_split_as_a_shells() {
        let got = |t: &str| words(t).unwrap();
        assert_eq!(got(r#"  -n 3 "two words" it\'s '' a"b c"d '\' "#), ["-n", "3", "two words", "it's", "", "ab cd", "\\"]);
        assert!(got("  ").is_empty());
        assert!(words("\"open").is_err() && words("end\\").is_err());
        let own = got("a 'b c'");
        assert_eq!(bazel_args(Action::Run, Some("//:d"), &own).unwrap()[3..], ["//:d", "--", "a", "b c"]);
        assert_eq!(bazel_args(Action::Debug, Some("//:d"), &own).unwrap()[4..], ["//:d", "--", "a", "b c"]);
        assert_eq!(bazel_args(Action::Test, None, &own).unwrap().last().unwrap(), "//...");
    }

    #[test]
    fn commands_per_action() {
        assert_eq!(bazel_args(Action::Run, Some("//:demo"), &[]).unwrap(), ["run", "--color=no", "--curses=no", "//:demo"]);
        assert_eq!(bazel_args(Action::Check, Some("//:demo"), &[]).unwrap().last().unwrap(), "//:demo.dev");
        assert_eq!(bazel_args(Action::Test, None, &[]).unwrap()[0], "test");
        assert!(bazel_args(Action::Debug, Some("//:d"), &[]).unwrap()[3].starts_with("--run_under=gdb"));
        assert!(bazel_args(Action::Run, None, &[]).is_err());
        assert_eq!(bazel_args(Action::Clean, None, &[]).unwrap(), ["clean"]);
    }
}
