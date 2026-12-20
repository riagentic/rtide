//! Is this machine ready for Rattle? `sys::probe` gathers the facts; this
//! turns them into a checklist, each missing piece with its one-click fix.

pub const REPO: &str = "https://github.com/anthropics/rattle.git";

/// The compiler rtide publishes: built from Rattle at `commit`, which it
/// fits alone. Prebuilt downloads it and checks it against `sha256`.
pub struct Prebuilt {
    pub commit: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
}

pub const PREBUILT: Prebuilt = Prebuilt {
    commit: "3237c1496bb7566637d2bacf51c67d8c984d4e56",
    url: "https://github.com/riagentic/rtide/releases/download/rattle-3237c14/rattle",
    sha256: "f33002fbf311d44a0c1d4df229dbcbed5bdb06e401a992fb12f615fdc35747e0",
};
const BAZELISK: &str = "https://github.com/bazelbuild/bazelisk/releases/latest/download/bazelisk-linux-amd64";

/// What `sys::probe` found. `None`: not there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub home: String,
    pub linux_x86_64: bool,
    pub avx2: bool,
    pub mem_gib: u64,
    pub gcc: Option<String>,
    pub git: Option<String>,
    pub curl: Option<String>,
    pub rustup: Option<String>,
    pub bazel: Option<String>,
    pub gdb: Option<String>,
    /// apt-get and pkexec: packages install with one password prompt.
    pub apt: bool,
    /// The checkout in use (found, or chosen), and whether it is one.
    pub rattle: String,
    pub checkout: bool,
    /// Its commit and date.
    pub version: Option<String>,
    pub musl: bool,
    /// The compiler, `rattle/build/rattle`, and when it was built.
    pub compiler: Option<String>,
    pub boot: Option<Boot>,
    /// The last bootstrap's first error, when it ended without a compiler.
    pub failed: Option<String>,
    /// The compiler comes from rtide's release, not a build (the person's choice).
    pub prebuilt: bool,
}

/// What an IDE started from cargo, a terminal or a git hook hands its children
/// and its jobs must not see: a Rust toolchain choice overrides antt's
/// rust-toolchain.toml (and the bootstrap then fails at stage 2), cargo's
/// variables and library path point at another project, and git's aim git at
/// the repository the IDE was started in (`git init` there made it bare).
pub const FOREIGN_ENV: [&str; 10] = [
    "RUSTUP_TOOLCHAIN",
    "RUSTUP_TOOLCHAIN_SOURCE",
    "CARGO",
    "LD_LIBRARY_PATH",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
];

/// `script` as a fix runs it: without the foreign environment.
pub fn shell(script: &str) -> String {
    format!("unset {} $(env | sed -n 's/^\\(CARGO_[A-Za-z0-9_]*\\)=.*/\\1/p')\n{script}", FOREIGN_ENV.join(" "))
}

/// The pids Stop may signal: the processes of the build's own session
/// (`procs` as (pid, session) pairs), never pid 0 or 1, never the IDE itself,
/// and nothing at all if that session is the IDE's (a desktop's, a terminal's).
pub fn stop_targets(build: u32, procs: &[(u32, u32)], me: (u32, u32)) -> Vec<u32> {
    if build <= 1 || build == me.1 {
        return vec![];
    }
    procs.iter().filter(|&&(pid, sid)| sid == build && pid > 1 && pid != me.0).map(|&(pid, _)| pid).collect()
}

/// A bootstrap log's first error line, if it has one.
pub fn first_error(log: &str) -> Option<String> {
    log.lines().map(str::trim).find(|l| l.starts_with("error")).map(|l| l.chars().take(120).collect())
}

/// A bootstrap in progress.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Boot {
    /// Its leader's pid (also its process group).
    pub group: u32,
    /// Started by this IDE (its pid file names it, and it leads its own
    /// session): only then may Stop touch it.
    pub ours: bool,
    /// "Stage 2" (of 0–5), from its log.
    pub stage: String,
    pub last: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Ok,
    Missing,
    /// Works, but not as well as it could (optional, or below the advice).
    Warn,
    Busy,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    pub label: String,
    /// A `sh -c` script.
    pub script: String,
    /// Packages, when the fix is an apt install (merged into one in "Fix all").
    pub apt: Vec<&'static str>,
    /// Ids of checks that must pass first.
    pub after: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub id: &'static str,
    pub title: &'static str,
    pub state: State,
    pub detail: String,
    /// Required for Rattle (else: nice to have).
    pub required: bool,
    pub fix: Option<Fix>,
    /// What to do when there is no button for it.
    pub hint: Option<String>,
}

fn apt_fix(f: &Facts, label: &str, pkgs: &[&'static str]) -> (Option<Fix>, Option<String>) {
    let line = format!("sudo apt-get install -y {}", pkgs.join(" "));
    if f.apt {
        let script = format!("pkexec apt-get install -y {}", pkgs.join(" "));
        (Some(Fix { label: label.into(), script, apt: pkgs.to_vec(), after: vec![] }), None)
    } else {
        (None, Some(format!("Install it with your package manager, e.g. `{line}`.")))
    }
}

fn tool(f: &Facts, id: &'static str, title: &'static str, found: &Option<String>, pkgs: &[&'static str], required: bool) -> Check {
    let (fix, hint) = apt_fix(f, &format!("Install {title}"), pkgs);
    match found {
        Some(v) => Check { id, title, state: State::Ok, detail: v.clone(), required, fix: None, hint: None },
        None => Check {
            id,
            title,
            state: if required { State::Missing } else { State::Warn },
            detail: "not installed".into(),
            required,
            fix,
            hint,
        },
    }
}

/// The checklist, in the order to fix it.
pub fn checks(f: &Facts) -> Vec<Check> {
    let home = &f.home;
    let mut out = vec![];

    let cpu_ok = f.linux_x86_64 && f.avx2;
    out.push(Check {
        id: "cpu",
        title: "x86-64 Linux with AVX2",
        state: if cpu_ok { State::Ok } else { State::Missing },
        detail: match (f.linux_x86_64, f.avx2) {
            (true, true) => "supported".into(),
            (true, false) => "this processor has no AVX2".into(),
            _ => "Rattle runs only on x86-64 Linux".into(),
        },
        required: true,
        fix: None,
        hint: (!cpu_ok).then(|| "Rattle needs an x86-64 Linux machine whose processor has AVX2.".into()),
    });
    out.push(Check {
        id: "memory",
        title: "Memory",
        state: if f.mem_gib >= 16 { State::Ok } else { State::Warn },
        detail: format!("{} GiB{}", f.mem_gib, if f.mem_gib < 32 { " (building the compiler wants 32)" } else { "" }),
        required: false,
        fix: None,
        hint: (f.mem_gib < 16).then(|| "Rattle wants 16 GiB of memory, and 32 to build its compiler.".into()),
    });
    out.push(tool(f, "gcc", "C compiler (gcc)", &f.gcc, &["build-essential"], true));
    out.push(tool(f, "git", "Git", &f.git, &["git"], true));
    out.push(tool(f, "curl", "curl", &f.curl, &["curl"], true));

    let rustup_script = "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal";
    out.push(Check {
        id: "rustup",
        title: "Rust (rustup)",
        state: if f.rustup.is_some() { State::Ok } else { State::Missing },
        detail: f.rustup.clone().unwrap_or_else(|| "not installed".into()),
        required: !f.prebuilt,
        fix: f.rustup.is_none().then(|| Fix { label: "Install Rust".into(), script: rustup_script.into(), apt: vec![], after: vec!["curl"] }),
        hint: None,
    });

    let bin = format!("{home}/.local/bin");
    out.push(Check {
        id: "bazel",
        title: "Bazel (Bazelisk)",
        state: if f.bazel.is_some() { State::Ok } else { State::Missing },
        detail: f.bazel.clone().unwrap_or_else(|| "not installed".into()),
        required: true,
        fix: f.bazel.is_none().then(|| Fix {
            label: "Install Bazelisk".into(),
            script: format!("mkdir -p {b} && curl -fL --progress-bar -o {b}/bazel {BAZELISK} && chmod +x {b}/bazel", b = q(&bin)),
            apt: vec![],
            after: vec!["curl"],
        }),
        hint: None,
    });

    out.push(Check {
        id: "source",
        title: "Rattle source",
        state: if f.checkout { State::Ok } else { State::Missing },
        detail: if f.checkout {
            format!("{} · {}", f.rattle, f.version.clone().unwrap_or_else(|| "unknown version".into()))
        } else {
            format!("not found (would go to {})", f.rattle)
        },
        required: true,
        fix: (!f.checkout).then(|| Fix {
            label: "Download Rattle".into(),
            script: format!("git clone --depth 1 --progress {REPO} {}", q(&f.rattle)),
            apt: vec![],
            after: vec!["git"],
        }),
        hint: None,
    });

    out.push(Check {
        id: "musl",
        title: "Rust musl target",
        state: if f.musl { State::Ok } else { State::Missing },
        detail: if f.musl { "x86_64-unknown-linux-musl".into() } else { "not installed".into() },
        required: !f.prebuilt,
        fix: (!f.musl).then(|| Fix {
            label: "Add target".into(),
            script: format!("cd {}/antt && rustup target add x86_64-unknown-linux-musl", q(&f.rattle)),
            apt: vec![],
            after: vec!["rustup", "source"],
        }),
        hint: None,
    });

    let log = format!("{}/bootstrap.log", f.rattle);
    let (state, detail) = match (&f.compiler, &f.boot) {
        (_, Some(b)) => (State::Busy, format!("building: {} · {}{}", b.stage, b.last, if b.ours { "" } else { " (started outside the IDE: stop it there)" })),
        (Some(c), None) => (State::Ok, c.clone()),
        (None, None) if f.prebuilt && !fits_prebuilt(f) => (
            State::Missing,
            format!("the prebuilt one is for Rattle {}; the source is at {}", &PREBUILT.commit[..7], f.version.as_deref().unwrap_or("no version")),
        ),
        (None, None) if f.prebuilt => (State::Missing, format!("not downloaded yet (prebuilt for Rattle {})", &PREBUILT.commit[..7])),
        (None, None) => match &f.failed {
            Some(e) => (State::Missing, format!("last build failed: {e} (log: {log})")),
            None => (State::Missing, "not built yet (takes 4–6 hours, once)".into()),
        },
    };
    out.push(Check {
        id: "compiler",
        title: "Rattle compiler",
        state,
        detail,
        required: true,
        fix: (f.compiler.is_none() && f.boot.is_none()).then(|| if f.prebuilt { prebuilt_fix(f) } else { Fix {
            label: "Build compiler".into(),
            // In the background, outliving the IDE: it takes hours.
            script: format!(
                "cd {r}/rattle && {{ [ ! -e build/rattle ] || {{ echo 'The compiler is already built: build/rattle. Delete it to build it again.'; exit 1; }}; }} && {{ [ ! -f {l} ] || mv {l} {l}.prev; }} && setsid -f sh -c 'echo $$ > ../bootstrap.pid; exec ./bootstrap.sh > ../bootstrap.log 2>&1' < /dev/null && echo 'Building the Rattle compiler in the background; its log: {log}'",
                r = q(&f.rattle),
                l = q(&log),
            ),
            apt: vec![],
            after: vec!["cpu", "gcc", "git", "rustup", "bazel", "source", "musl"],
        } }),
        hint: None,
    });

    let mut gdb = tool(f, "gdb", "Debugger (gdb)", &f.gdb, &["gdb"], false);
    if gdb.state != State::Ok {
        gdb.detail = "not installed: Debug needs it".into();
    }
    out.push(gdb);
    out
}

/// `s` quoted for sh.
fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Whether the checkout is the Rattle commit the prebuilt compiler is for.
pub fn fits_prebuilt(f: &Facts) -> bool {
    f.version.as_deref().and_then(|v| v.split(' ').next()).is_some_and(|h| h.len() >= 7 && PREBUILT.commit.starts_with(h))
}

/// Prebuilt's fix: the source moved to the compiler's commit (only with no
/// local changes), else the compiler downloaded, checked, then put in place.
fn prebuilt_fix(f: &Facts) -> Fix {
    let r = q(&f.rattle);
    let c = PREBUILT.commit;
    if !fits_prebuilt(f) {
        return Fix {
            label: format!("Switch source to {}", &c[..7]),
            script: format!(
                "cd {r} && {{ git diff --quiet && git diff --cached --quiet || {{ echo 'The Rattle source has local changes: commit or stash them first.'; exit 1; }}; }} && git fetch --depth 1 origin {c} && git checkout --detach {c}"
            ),
            apt: vec![],
            after: vec!["git", "source"],
        };
    }
    Fix {
        label: "Download compiler".into(),
        script: format!(
            "cd {r}/rattle && mkdir -p build && curl -fL --retry 3 --progress-bar -o build/rattle.part '{url}' && echo '{sha}  build/rattle.part' | sha256sum -c - && chmod +x build/rattle.part && mv build/rattle.part build/rattle",
            url = PREBUILT.url,
            sha = PREBUILT.sha256,
        ),
        apt: vec![],
        after: vec!["cpu", "curl", "source"],
    }
}

/// Ready to build and run Rattle programs: every required check passes.
pub fn ready(checks: &[Check]) -> bool {
    checks.iter().all(|c| !c.required || c.state == State::Ok)
}

/// Whether `c`'s fix can run now: the checks it waits for pass.
pub fn can_fix(c: &Check, all: &[Check]) -> bool {
    c.fix.as_ref().is_some_and(|f| f.after.iter().all(|id| all.iter().any(|o| o.id == *id && o.state == State::Ok)))
}

/// Every fix in one script, in order, with one password prompt for all
/// the packages. `None`: nothing to fix.
pub fn fix_all(checks: &[Check]) -> Option<String> {
    let fixes: Vec<&Fix> = checks.iter().filter_map(|c| c.fix.as_ref()).collect();
    let pkgs: Vec<&str> = fixes.iter().flat_map(|f| f.apt.iter().copied()).collect();
    let mut steps: Vec<String> = vec![];
    if !pkgs.is_empty() {
        steps.push(format!("pkexec apt-get install -y {}", pkgs.join(" ")));
    }
    steps.extend(fixes.iter().filter(|f| f.apt.is_empty()).map(|f| f.script.clone()));
    (!steps.is_empty()).then(|| format!("set -e\n{}", steps.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare() -> Facts {
        Facts { home: "/h".into(), rattle: "/h/rattle".into(), linux_x86_64: true, avx2: true, mem_gib: 64, apt: true, ..Facts::default() }
    }

    fn ready_facts() -> Facts {
        let v = Some("v".to_string());
        Facts {
            gcc: v.clone(),
            git: v.clone(),
            curl: v.clone(),
            rustup: v.clone(),
            bazel: v.clone(),
            gdb: v.clone(),
            checkout: true,
            version: Some("3237c14 · 2026-12-17".into()),
            musl: true,
            compiler: Some("/h/rattle/rattle/build/rattle".into()),
            ..bare()
        }
    }

    #[test]
    fn a_bare_machine_gets_a_fix_for_everything_fixable() {
        let c = checks(&bare());
        assert!(!ready(&c));
        let missing: Vec<&str> = c.iter().filter(|c| c.state == State::Missing).map(|c| c.id).collect();
        assert_eq!(missing, ["gcc", "git", "curl", "rustup", "bazel", "source", "musl", "compiler"]);
        assert!(c.iter().filter(|c| c.state == State::Missing).all(|c| c.fix.is_some()));
        let by = |id| c.iter().find(|c| c.id == id).unwrap();
        assert!(can_fix(by("git"), &c), "an apt install waits for nothing");
        assert!(!can_fix(by("source"), &c), "the clone waits for git");
        assert!(by("source").fix.as_ref().unwrap().script.contains("git clone --depth 1 --progress https://github.com/anthropics/rattle.git '/h/rattle'"));
        assert!(by("compiler").fix.as_ref().unwrap().script.contains("setsid -f"));
        assert_eq!(by("gdb").state, State::Warn, "optional");
        assert!(by("compiler").fix.as_ref().unwrap().script.contains("[ ! -e build/rattle ] ||"), "never wipes a built compiler");
    }

    #[test]
    fn fixes_run_without_a_foreign_toolchain() {
        let s = shell("rustup target add x");
        assert!(s.starts_with("unset RUSTUP_TOOLCHAIN RUSTUP_TOOLCHAIN_SOURCE CARGO LD_LIBRARY_PATH GIT_DIR GIT_WORK_TREE "));
        assert!(s.ends_with("\nrustup target add x"));
        let out = std::process::Command::new("sh")
            .args(["-c", &shell("env")])
            .env("RUSTUP_TOOLCHAIN", "stable")
            .env("GIT_DIR", "/elsewhere/.git")
            .env("CARGO_PKG_NAME", "other")
            .env("KEEP", "1")
            .output()
            .unwrap();
        let env = String::from_utf8(out.stdout).unwrap();
        assert!(!env.contains("RUSTUP_TOOLCHAIN=") && !env.contains("GIT_DIR=") && !env.contains("CARGO_PKG_NAME=") && env.contains("KEEP=1"));
    }

    #[test]
    fn a_failed_bootstrap_says_why_and_offers_a_rebuild() {
        let log = "Stage 2\n   Compiling itoa\nerror[E0463]: can't find crate for `std`\nerror: could not compile `itoa`\n";
        assert_eq!(first_error(log).as_deref(), Some("error[E0463]: can't find crate for `std`"));
        assert_eq!(first_error("Stage 1\nok\n"), None);
        let c = checks(&Facts { failed: first_error(log), ..bare() });
        let comp = c.iter().find(|c| c.id == "compiler").unwrap();
        assert!(comp.detail.starts_with("last build failed: error[E0463]"));
        assert!(comp.fix.is_some());
    }

    #[test]
    fn fix_all_asks_for_the_password_once_then_runs_in_order() {
        let s = fix_all(&checks(&bare())).unwrap();
        let lines: Vec<&str> = s.lines().collect();
        assert_eq!(lines[0], "set -e");
        assert_eq!(lines[1], "pkexec apt-get install -y build-essential git curl gdb");
        assert_eq!(s.matches("pkexec").count(), 1);
        let at = |w: &str| s.find(w).unwrap();
        assert!(at("sh.rustup.rs") < at("git clone") && at("git clone") < at("rustup target add") && at("rustup target add") < at("bootstrap.sh"));
    }

    #[test]
    fn a_ready_machine_needs_nothing() {
        let c = checks(&ready_facts());
        assert!(ready(&c));
        assert!(fix_all(&c).is_none());
        assert!(c.iter().all(|c| c.state == State::Ok));
    }

    #[test]
    fn a_bootstrap_in_progress_is_busy_and_not_ready() {
        let f = Facts { compiler: None, boot: Some(Boot { group: 7, ours: true, stage: "Stage 2".into(), last: "names: core".into() }), ..ready_facts() };
        let c = checks(&f);
        let comp = c.iter().find(|c| c.id == "compiler").unwrap();
        assert_eq!((comp.state, comp.fix.is_none()), (State::Busy, true));
        assert!(comp.detail.contains("Stage 2"));
        assert!(!ready(&c));
    }

    #[test]
    fn prebuilt_downloads_the_checked_compiler_for_its_commit() {
        let by = |f: &Facts, id: &str| checks(f).into_iter().find(|c| c.id == id).unwrap();
        let f = Facts { compiler: None, prebuilt: true, rustup: None, musl: false, ..ready_facts() };
        let c = by(&f, "compiler");
        let fix = c.fix.unwrap();
        assert_eq!(fix.label, "Download compiler");
        assert!(fix.script.contains(PREBUILT.url) && fix.script.contains(&format!("echo '{}  build/rattle.part' | sha256sum -c -", PREBUILT.sha256)));
        assert!(fix.script.ends_with("&& mv build/rattle.part build/rattle"), "in place only once checked");
        assert!(!by(&f, "rustup").required && !by(&f, "musl").required, "only a build from source needs them");

        let other = Facts { version: Some("abcdef1 · 2026-12-01".into()), ..f.clone() };
        let c = by(&other, "compiler");
        assert!(c.detail.contains("for Rattle 3237c14") && c.detail.contains("abcdef1"));
        let fix = c.fix.unwrap();
        assert_eq!(fix.label, "Switch source to 3237c14");
        assert!(fix.script.contains("git diff --quiet && git diff --cached --quiet ||") && fix.script.ends_with(&format!("git checkout --detach {}", PREBUILT.commit)));

        let source = Facts { prebuilt: false, ..f };
        assert_eq!(by(&source, "compiler").fix.unwrap().label, "Build compiler");
        assert!(by(&source, "rustup").required);
    }

    #[test]
    fn stop_reaches_only_the_builds_own_session() {
        let procs = [(1, 1), (2606, 2606), (3298, 3298), (900, 900), (901, 900), (902, 900), (50, 50)];
        assert_eq!(stop_targets(900, &procs, (50, 50)), vec![900, 901, 902]);
        assert!(stop_targets(900, &procs, (901, 900)).is_empty(), "the IDE inside it: refuse");
        assert_eq!(stop_targets(900, &[(900, 900), (50, 900)], (50, 7)), vec![900], "never the IDE itself");
        assert!(stop_targets(3298, &procs, (50, 3298)).is_empty(), "never the IDE's own session");
        assert!(stop_targets(1, &procs, (50, 50)).is_empty() && stop_targets(0, &procs, (50, 50)).is_empty());
        let f = Facts { compiler: None, boot: Some(Boot { group: 7, ours: false, ..Default::default() }), ..ready_facts() };
        assert!(checks(&f).iter().any(|c| c.id == "compiler" && c.detail.contains("stop it there")));
    }

    #[test]
    fn without_apt_it_says_what_to_run() {
        let c = checks(&Facts { apt: false, ..bare() });
        let gcc = c.iter().find(|c| c.id == "gcc").unwrap();
        assert!(gcc.fix.is_none());
        assert!(gcc.hint.as_deref().unwrap().contains("apt-get install -y build-essential"));
        assert!(!checks(&Facts { avx2: false, ..ready_facts() }).iter().any(|c| c.id == "cpu" && c.state == State::Ok));
    }
}
