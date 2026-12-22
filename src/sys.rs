//! Everything that touches the machine: the probe behind the Rattle tab,
//! files, new projects and the jobs the buttons start. Decisions live in
//! `doctor` and `project`; this only reads, writes and runs.
use crate::doctor::{Boot, Facts};
use crate::project;
use std::path::Path;
use std::process::Command;

/// Files the editor opens: larger ones are refused.
pub const MAX_FILE: u64 = 2 << 20;
/// Entries the file tree lists at most.
const MAX_ENTRIES: usize = 5000;

pub fn home() -> String {
    aio::paths::user_home().to_string_lossy().into_owned()
}

/// PATH for every program the IDE starts: what rustup and Bazelisk install
/// is found even before the shell's profile has it.
pub fn path_env(home: &str) -> String {
    let rest = std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into());
    format!("{home}/.cargo/bin:{home}/.local/bin:{rest}")
}

/// Where Rattle's projects go unless the person picks another folder.
pub fn default_projects_dir(home: &str) -> String {
    format!("{home}/RattleProjects")
}

/// The checkout in use: the chosen one, else the first found, else where a download would go.
pub fn rattle_home(home: &str, chosen: Option<&str>) -> String {
    if let Some(c) = chosen.filter(|c| !c.is_empty()) {
        return c.to_string();
    }
    let env = std::env::var("RATTLE_HOME").ok();
    let found = env.into_iter().chain(["opt/rattle", "rattle", "src/rattle", "code/rattle"].map(|p| format!("{home}/{p}"))).find(|c| is_checkout(c));
    found.unwrap_or_else(|| format!("{home}/rattle"))
}

pub fn is_checkout(dir: &str) -> bool {
    Path::new(dir).join("rattle/bazel/rules.bzl").is_file()
}

fn first_line(program: &str, args: &[&str], cwd: Option<&str>, path: &str) -> Option<String> {
    let mut c = Command::new(program);
    c.args(args).env("PATH", path).env("RUSTUP_AUTO_INSTALL", "0");
    for k in crate::doctor::FOREIGN_ENV {
        c.env_remove(k);
    }
    if let Some(d) = cwd {
        c.current_dir(d);
    }
    let out = c.output().ok().filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    Some(text.lines().next().unwrap_or("").trim().to_string())
}

fn which(program: &str, path: &str) -> Option<String> {
    path.split(':').map(|d| format!("{d}/{program}")).find(|p| Path::new(p).is_file())
}

/// "today", "yesterday", "N days ago".
pub fn age(days: u64) -> String {
    match days {
        0 => "today".into(),
        1 => "yesterday".into(),
        n => format!("{n} days ago"),
    }
}

/// The bootstrap running in `rattle/`, if any: a process group whose leader
/// runs bootstrap.sh there, and where its log has got to.
fn bootstrap(rattle: &str) -> Option<Boot> {
    let dir = Path::new(rattle).join("rattle");
    let group = std::fs::read_dir("/proc").ok()?.flatten().find_map(|e| {
        let pid: u32 = e.file_name().to_str()?.parse().ok()?;
        let cmd = std::fs::read(e.path().join("cmdline")).ok()?;
        let runs = String::from_utf8_lossy(&cmd).contains("bootstrap.sh");
        let here = std::fs::read_link(e.path().join("cwd")).ok()? == dir;
        let (_, pgid, _) = ids(pid)?;
        (runs && here && pgid == pid).then_some(pid)
    })?;
    let recorded = std::fs::read_to_string(Path::new(rattle).join("bootstrap.pid")).ok().and_then(|p| p.trim().parse::<u32>().ok());
    let ours = recorded == Some(group) && ids(group).is_some_and(|(_, _, sid)| sid == group);
    let log = std::fs::read(Path::new(rattle).join("bootstrap.log")).unwrap_or_default();
    let tail = String::from_utf8_lossy(&log[log.len().saturating_sub(16 << 10)..]).into_owned();
    let lines: Vec<&str> = tail.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let full = String::from_utf8_lossy(&log).into_owned();
    let stage = full.lines().rfind(|l| l.starts_with("Stage ")).map(|s| format!("{s} of 5")).unwrap_or_else(|| "starting".into());
    let last = lines.last().map(|l| l.chars().take(100).collect()).unwrap_or_default();
    Some(Boot { group, ours, stage, last })
}

/// What may change behind the IDE's back (a build started or ended elsewhere):
/// whether the compiler is there, and the running bootstrap's group. Cheap.
pub fn stamp(rattle: &str) -> (bool, Option<u32>) {
    (Path::new(rattle).join("rattle/build/rattle").is_file(), bootstrap(rattle).map(|b| b.group))
}

/// Everything the Rattle tab shows. Blocking: run it off the UI thread.
pub fn probe(home: &str, chosen: Option<&str>, prebuilt: bool) -> Facts {
    let path = path_env(home);
    let rattle = rattle_home(home, chosen);
    let checkout = is_checkout(&rattle);
    let cpu = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let mem = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mem_kib: u64 = mem.lines().find_map(|l| l.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse().ok()).unwrap_or(0);
    let compiler_file = Path::new(&rattle).join("rattle/build/rattle");
    let compiler = std::fs::metadata(&compiler_file).ok().filter(|m| m.is_file()).map(|m| {
        let days = m.modified().ok().and_then(|t| t.elapsed().ok()).map_or(0, |d| d.as_secs() / 86_400);
        format!("{} · built {}", compiler_file.display(), age(days))
    });
    let antt = Path::new(&rattle).join("antt");
    let antt = antt.is_dir().then(|| antt.to_string_lossy().into_owned());
    let musl = first_line("sh", &["-c", "rustup target list --installed | grep -x x86_64-unknown-linux-musl"], antt.as_deref(), &path).is_some();
    Facts {
        home: home.to_string(),
        linux_x86_64: cfg!(all(target_os = "linux", target_arch = "x86_64")),
        avx2: cpu.split_whitespace().any(|w| w == "avx2"),
        mem_gib: (mem_kib + (1 << 19)) >> 20,
        gcc: first_line("gcc", &["-dumpfullversion"], None, &path).map(|v| format!("gcc {v}")),
        git: first_line("git", &["--version"], None, &path),
        curl: first_line("curl", &["--version"], None, &path).map(|v| v.split(" (").next().unwrap_or(&v).to_string()),
        rustup: first_line("rustc", &["--version"], None, &path).filter(|_| which("rustup", &path).is_some()),
        bazel: which("bazel", &path),
        gdb: first_line("gdb", &["--version"], None, &path),
        apt: which("apt-get", &path).is_some() && which("pkexec", &path).is_some(),
        version: checkout.then(|| first_line("git", &["-C", &rattle, "log", "-1", "--format=%h · %cs"], None, &path)).flatten(),
        boot: if checkout { bootstrap(&rattle) } else { None },
        failed: (checkout && compiler.is_none())
            .then(|| std::fs::read_to_string(Path::new(&rattle).join("bootstrap.log")).ok())
            .flatten()
            .and_then(|l| crate::doctor::first_error(&l)),
        rattle,
        checkout,
        musl,
        compiler,
        prebuilt,
    }
}

/// A process's (parent, process group, session), from /proc.
fn ids(pid: u32) -> Option<(u32, u32, u32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut f = stat.rsplit(')').next()?.split_whitespace().skip(1).map(|n| n.parse().ok());
    Some((f.next()??, f.next()??, f.next()??))
}

/// Stops the bootstrap this IDE started, and nothing else: checks again that
/// it is ours (pid file, own session), then signals by pid only the processes
/// of that session (`doctor::stop_targets`). Never a process group, never a
/// build started elsewhere, never the desktop.
pub fn stop_build(rattle: &str) -> Result<(), String> {
    let b = bootstrap(rattle).ok_or("No build is running.")?;
    if !b.ours {
        return Err("This build was started outside the IDE: stop it where it was started.".into());
    }
    let me = std::process::id();
    let my_sid = ids(me).map_or(0, |(_, _, sid)| sid);
    let procs: Vec<(u32, u32)> = std::fs::read_dir("/proc")
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            Some((pid, ids(pid)?.2))
        })
        .collect();
    let pids = crate::doctor::stop_targets(b.group, &procs, (me, my_sid));
    if pids.is_empty() {
        return Err("Nothing safe to stop.".into());
    }
    let args: Vec<String> = std::iter::once("-TERM".to_string()).chain(pids.iter().map(u32::to_string)).collect();
    Command::new("kill").args(&args).status().map_err(|e| e.to_string())?;
    Ok(())
}

/// Whether [`list_tree`] leaves it out.
fn skipped(name: &str, dir: bool) -> bool {
    name.starts_with("bazel-") || (dir && (name.starts_with('.') || name == "target" || name == "node_modules"))
}

/// A project's files, relative to it, in tree order: folders first, then
/// by name. Leaves out hidden folders and Bazel's output links.
pub fn list_tree(root: &str) -> Vec<(String, bool)> {
    fn walk(base: &Path, rel: &str, out: &mut Vec<(String, bool)>) {
        let Ok(rd) = std::fs::read_dir(base.join(rel)) else { return };
        let mut items: Vec<(String, bool)> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let dir = e.file_type().ok()?.is_dir();
                (!skipped(&name, dir)).then_some((name, dir))
            })
            .collect();
        items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        for (name, dir) in items {
            if out.len() >= MAX_ENTRIES {
                return;
            }
            let path = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            out.push((path.clone(), dir));
            if dir {
                walk(base, &path, out);
            }
        }
    }
    let mut out = vec![];
    walk(Path::new(root), "", &mut out);
    out
}

pub fn read_text(path: &str) -> Result<String, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_FILE {
        return Err(format!("This file is {} KB; the editor opens files up to {} KB.", size >> 10, MAX_FILE >> 10));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| "This file isn't text.".into())
}

/// Search results shown at most.
pub const MAX_HITS: usize = 1000;

/// Where `query` is in the project's text files: (path in it, place), at most
/// [`MAX_HITS`]. Bazel's lock file is left out: nobody wrote it.
pub fn search(root: &str, query: &str) -> Vec<(String, crate::edit::Hit)> {
    list_tree(root)
        .into_iter()
        .filter(|(p, dir)| !dir && !p.ends_with("MODULE.bazel.lock"))
        .filter_map(|(p, _)| Some((read_text(&format!("{root}/{p}")).ok()?, p)))
        .flat_map(|(t, p)| crate::edit::hits(&t, query).into_iter().map(move |h| (p.clone(), h)))
        .take(MAX_HITS)
        .collect()
}

/// The `#[test]`s of the project's Rattle files, as its BUILD files run them.
pub fn tests(root: &str, entries: &[(String, bool)], targets: &[crate::project::Target]) -> Vec<crate::symbols::Test> {
    entries
        .iter()
        .filter(|(p, dir)| !dir && p.ends_with(".rt"))
        .filter_map(|(p, _)| Some((p, crate::project::test_target(p, targets)?, read_text(&format!("{root}/{p}")).ok()?)))
        .flat_map(|(p, (pkg, target, krate), text)| crate::symbols::tests(p, &text, pkg, krate, target))
        .collect()
}

/// Whether [`sources`] has the project's file of that path.
pub fn is_source(path: &str) -> bool {
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    let counts = [".rt", ".rs", ".antt"].iter().any(|e| name.ends_with(e)) || matches!(name, "BUILD.bazel" | "BUILD" | "MODULE.bazel");
    counts && !skipped(name, false) && !dirs.split('/').any(|d| skipped(d, true))
}

/// What a project's promises and its receipt are read from: its Rattle, AnTT and Bazel files.
pub fn sources(root: &str, entries: &[(String, bool)]) -> Vec<(String, String)> {
    entries.iter().filter(|(p, dir)| !dir && is_source(p)).filter_map(|(p, _)| Some((p.clone(), read_text(&format!("{root}/{p}")).ok()?))).collect()
}

/// What the project's built programs assume, as Rattle listed it for each.
pub fn assumed(root: &str, crates: &[crate::promise::Crate]) -> Vec<String> {
    let of = |c: &crate::promise::Crate| read_opt(&format!("{root}/bazel-bin/{}/{}.verdict.axioms", c.package, c.name));
    crates.iter().filter_map(of).flat_map(|t| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect::<Vec<_>>()).collect()
}

/// The time of day, as this machine shows it.
pub fn clock() -> String {
    first_line("date", &["+%H:%M"], None, "/usr/bin:/bin").unwrap_or_default()
}

/// The copy of a project that attacks and the AI work in, never the project
/// itself. One for all projects: Bazel keeps over a gigabyte beside each.
pub fn lab(home: &str) -> String {
    format!("{home}/.cache/rtide/lab")
}

const LAB_MARK: &str = ".rtide-lab";

/// Makes the lab the project's double: what differs is copied, what the
/// project doesn't have goes (only ever in a folder this made).
pub fn stock_lab(root: &str, lab: &str) -> Result<(), String> {
    let say = |e: std::io::Error| format!("{lab}: {e}");
    let to = Path::new(lab);
    let mark = to.join(LAB_MARK);
    if to.exists() && !mark.is_file() && std::fs::read_dir(to).map_err(say)?.next().is_some() {
        return Err(format!("{lab} holds files that aren't rtide's: move them away first."));
    }
    std::fs::create_dir_all(to).map_err(say)?;
    std::fs::write(&mark, "rtide's working copy of a project; safe to delete.\n").map_err(say)?;
    let hidden = [".bazelrc", ".bazelversion", "MODULE.bazel.lock"].map(String::from);
    let files: std::collections::BTreeSet<String> = list_tree(root).into_iter().filter(|(_, d)| !d).map(|(p, _)| p).chain(hidden).filter(|p| Path::new(root).join(p).is_file()).collect();
    for (p, dir) in list_tree(lab) {
        if !dir && p != LAB_MARK && !files.contains(&p) {
            std::fs::remove_file(to.join(&p)).map_err(say)?;
        }
    }
    for p in &files {
        let (from, to) = (Path::new(root).join(p), to.join(p));
        let bytes = std::fs::read(&from).map_err(say)?;
        if std::fs::read(&to).ok().as_ref() != Some(&bytes) {
            std::fs::create_dir_all(to.parent().unwrap_or(&to)).map_err(say)?;
            std::fs::write(&to, bytes).map_err(say)?;
        }
    }
    Ok(())
}

/// The lab for this process alone, until the file is dropped.
pub fn hold_lab(lab: &str) -> Result<std::fs::File, String> {
    let path = format!("{lab}.lock");
    std::fs::create_dir_all(Path::new(lab).parent().unwrap_or(Path::new("/"))).map_err(|e| format!("{lab}: {e}"))?;
    let file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("{path}: {e}"))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err("Another rtide is checking something in the working copy: wait until it ends, or stop it.".into()),
        Err(std::fs::TryLockError::Error(e)) => Err(format!("{path}: {e}")),
    }
}

/// Makes the lab's files those of the project, but for `changes`.
pub fn set_lab(lab: &str, sources: &[(String, String)], changes: &[(String, String)]) -> Result<(), String> {
    for (path, text) in sources {
        let want = changes.iter().find(|(p, _)| p == path).map_or(text, |(_, t)| t);
        if read_opt(&format!("{lab}/{path}")).as_ref() != Some(want) {
            put_lab(lab, path, want)?;
        }
    }
    Ok(())
}

/// Writes a file of the lab, by its path in the project.
pub fn put_lab(lab: &str, path: &str, text: &str) -> Result<(), String> {
    let full = Path::new(lab).join(path);
    std::fs::create_dir_all(full.parent().unwrap_or(&full)).map_err(|e| e.to_string())?;
    write_text(&full.to_string_lossy(), text)
}

/// Bazel's arguments to check a crate's proofs in the lab, or only those of
/// functions whose name starts with `only`. Its server there leaves by itself
/// soon after the last check.
pub fn lab_args(krate: &crate::promise::Crate, only: Option<&str>) -> Vec<String> {
    let some = only.into_iter().flat_map(|o| ["--", "--only", o, "--no-callees"].map(String::from));
    ["--max_idle_secs=60", "run", "--color=no", "--curses=no", "--noshow_progress", crate::project::CACHE].map(String::from).into_iter().chain([format!("//{}:{}.dev", krate.package, krate.name)]).chain(some).collect()
}

/// Rattle's own guide for writing it, for the AI.
pub fn skill(rattle: &str) -> String {
    read_opt(&format!("{rattle}/skills/rattle/SKILL.md")).unwrap_or_default()
}

/// Where Rattle's own library is, in a checkout.
pub fn library(rattle: &str) -> String {
    format!("{rattle}/rattle/library")
}

/// Where `word` is declared: in the project, else in Rattle's library.
/// `call`: it is a macro's name, or it isn't. Full paths, the library's
/// tests left out.
pub fn definitions(root: &str, rattle: &str, word: &str, call: bool) -> Vec<(String, crate::symbols::Symbol)> {
    let within = |dir: &str| -> Vec<(String, crate::symbols::Symbol)> {
        list_tree(dir)
            .into_iter()
            .filter(|(p, is_dir)| !is_dir && p.ends_with(".rt"))
            .filter_map(|(p, _)| {
                let full = format!("{dir}/{p}");
                let text = read_text(&full).ok().filter(|t| t.contains(word))?;
                Some((full, text))
            })
            .flat_map(|(full, text)| crate::symbols::outline(&text).into_iter().map(move |s| (full.clone(), s)))
            .filter(|(_, s)| s.name == word && (s.kind == "macro_rules") == call)
            .collect()
    };
    let ours = within(root);
    if !ours.is_empty() {
        return ours;
    }
    // Files of one are links to the other's: each counts once.
    let mut seen = std::collections::HashSet::new();
    ["std", "alloc", "core"]
        .iter()
        .flat_map(|c| [format!("{c}/src"), format!("third_party/rust/{c}/src")])
        .flat_map(|d| within(&format!("{}/{d}", library(rattle))))
        .filter(|(f, s)| seen.insert((std::fs::canonicalize(f).ok(), s.line, s.col)))
        .collect()
}

/// How a file compares with the text last read from it or written to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Disk {
    Same,
    Changed,
    Gone,
}

/// A file that can't be read counts as the same: writing it says why.
pub fn on_disk(path: &str, saved: &str) -> Disk {
    match std::fs::read(path) {
        Ok(b) if b == saved.as_bytes() => Disk::Same,
        Ok(_) => Disk::Changed,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Disk::Gone,
        Err(_) => Disk::Same,
    }
}

/// The file a job's output names, if it is one of the project in `root`:
/// the editor saves by itself, so it opens nothing of Rattle's own.
pub fn project_file(root: &str, path: &str) -> Option<String> {
    let full = Path::new(root).join(path);
    let inside = full.starts_with(root) && !path.split('/').any(|p| p == "..");
    (inside && full.is_file()).then(|| full.to_string_lossy().into_owned())
}

pub fn write_text(path: &str, text: &str) -> Result<(), String> {
    aio::paths::write_atomic(Path::new(path), text.as_bytes(), false).map_err(|e| e.to_string())
}

/// A new empty file (and its folders) in a project.
pub fn new_file(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    if p.exists() {
        return Err("A file with that name is already there.".into());
    }
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(p, "").map_err(|e| e.to_string())
}

/// Renames (moves) `from` to `to`, never over something already there.
pub fn rename_path(from: &str, to: &str) -> Result<(), String> {
    if Path::new(to).exists() {
        return Err("Something with that name is already there.".into());
    }
    std::fs::rename(from, to).map_err(|e| e.to_string())
}

/// Moves `path` to the desktop's trash (`gio trash`), so it can come back.
/// Never deletes outright: no trash, no delete.
pub fn trash(path: &str) -> Result<(), String> {
    let out = Command::new("gio").args(["trash", "--", path]).output().map_err(|e| format!("No trash here (gio: {e}); nothing was deleted."))?;
    if out.status.success() { Ok(()) } else { Err(format!("Couldn't move it to the trash: {}", String::from_utf8_lossy(&out.stderr).trim())) }
}

/// A project's BUILD files, as (package, text).
pub fn build_files(root: &str, entries: &[(String, bool)]) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = entries
        .iter()
        .filter(|(p, dir)| !dir && matches!(p.rsplit('/').next(), Some("BUILD.bazel" | "BUILD")))
        .filter_map(|(p, _)| {
            let pkg = p.rsplit_once('/').map_or("", |(d, _)| d).to_string();
            Some((pkg, std::fs::read_to_string(Path::new(root).join(p)).ok()?))
        })
        .collect();
    if found.is_empty() {
        // Before the tree is listed: the root's alone.
        if let Ok(t) = std::fs::read_to_string(Path::new(root).join("BUILD.bazel")) {
            found.push((String::new(), t));
        }
    }
    found
}

pub fn read_opt(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// `parent/name`, laid out as a new Rattle project, with git when there is git.
pub fn create_project(parent: &str, name: &str, rattle: &str) -> Result<String, String> {
    project::check_name(name)?;
    let dir = Path::new(parent).join(name);
    if dir.exists() && std::fs::read_dir(&dir).map_err(|e| e.to_string())?.next().is_some() {
        return Err(format!("{} already exists and isn't empty.", dir.display()));
    }
    let bazel = read_opt(&format!("{}/.bazelversion", project::module_root(rattle))).map(|v| v.trim().to_string());
    for (rel, text) in project::template(name, rattle, bazel.as_deref().unwrap_or("9.3.1"), read_opt(&format!("{}/MODULE.bazel", project::module_root(rattle))).as_deref()) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap_or(&dir)).map_err(|e| e.to_string())?;
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let mut init = Command::new("git");
    for k in crate::doctor::FOREIGN_ENV {
        init.env_remove(k);
    }
    _ = init.args(["init", "-q"]).current_dir(&dir).status();
    Ok(dir.to_string_lossy().into_owned())
}

/// Runs `job`, its input written as it comes, to its end.
async fn feed(job: aio::process::Command, mut input: tokio::sync::mpsc::UnboundedReceiver<Option<String>>) -> std::io::Result<std::process::ExitStatus> {
    let mut child = job.stdin().spawn()?;
    let mut open = true;
    loop {
        tokio::select! {
            line = input.recv(), if open => match line.flatten() {
                // Refused: it no longer reads, or ended; its exit says the rest.
                Some(l) => _ = child.send(format!("{l}\n")),
                None => {
                    child.close_stdin();
                    open = false;
                }
            },
            ended = child.wait() => return ended,
        }
    }
}

/// What a running job says.
#[derive(Debug)]
pub enum Msg {
    Line(String, bool),
    Done(String, bool),
}

/// A job as `env` runs it: without the foreign environment (`doctor::FOREIGN_ENV`),
/// and below the window's priority, so a build on every core leaves it
/// responsive (Bazel's server, started by this client, inherits both).
pub fn job_args(program: &str, args: &[String]) -> Vec<String> {
    let unset = crate::doctor::FOREIGN_ENV.iter().flat_map(|k| ["-u".to_string(), k.to_string()]);
    unset.chain(["nice", "-n", "10", program].map(String::from)).chain(args.iter().cloned()).collect()
}

/// Starts `program` in `cwd`, its output as messages; the handle aborts it
/// (the program's whole tree dies with it).
///
/// `input` gives it lines typed for it, then (`None`) their end; without it
/// the program reads nothing.
pub fn spawn_job(
    program: String,
    args: Vec<String>,
    cwd: String,
    path: String,
    input: Option<tokio::sync::mpsc::UnboundedReceiver<Option<String>>>,
) -> (tokio::sync::mpsc::UnboundedReceiver<Msg>, tokio::task::AbortHandle) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let task = aio::rt().spawn(async move {
        let lines = tx.clone();
        let job = aio::process::Command::new("env")
            .args(job_args(&program, &args))
            .cwd(&cwd)
            .env("PATH", &path)
            .on_line(move |l, s| _ = lines.send(Msg::Line(l.to_string(), matches!(s, aio::process::Stream::Stderr))));
        let ran = match input {
            None => job.run(None).await.map(|o| o.status),
            Some(input) => feed(job, input).await,
        };
        let done = match ran {
            Ok(s) if s.success() => ("Finished".to_string(), true),
            Ok(s) => (s.code().map_or_else(|| "Stopped".to_string(), |c| format!("Failed (exit code {c})")), false),
            Err(e) => (format!("Couldn't start {program}: {e}"), false),
        };
        _ = tx.send(Msg::Done(done.0, done.1));
    });
    (rx, task.abort_handle())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_and_git_never_see_the_repository_the_ide_started_in() {
        let a = job_args("bazel", &["run".into(), "//:x".into()]);
        assert!(a.windows(2).any(|w| w == ["-u", "GIT_DIR"]) && a.windows(2).any(|w| w == ["-u", "GIT_WORK_TREE"]));
        assert!(a.ends_with(&["nice".into(), "-n".into(), "10".into(), "bazel".into(), "run".into(), "//:x".into()]));
        let out = Command::new("env").args(job_args("sh", &["-c".into(), "echo ${GIT_DIR:-none}".into()])).env("GIT_DIR", "/elsewhere/.git").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "none");
    }

    #[test]
    fn stop_ends_only_the_build_the_ide_started() {
        let d = scratch("stop");
        let r = d.to_str().unwrap().to_string();
        std::fs::create_dir_all(d.join("rattle")).unwrap();
        std::fs::write(d.join("rattle/bootstrap.sh"), "sleep 60 & sleep 60\n").unwrap();
        let start = |pidfile: &str| {
            let sh = format!("cd '{r}/rattle' && setsid -f sh -c '{pidfile}exec sh ./bootstrap.sh' < /dev/null > /dev/null 2>&1");
            assert!(Command::new("sh").args(["-c", &sh]).status().unwrap().success());
            let found = (0..50).find_map(|_| bootstrap(&r).or_else(|| { std::thread::sleep(std::time::Duration::from_millis(100)); None }));
            found.expect("the fake build runs")
        };
        let gone = |pid: u32| (0..50).any(|_| { std::thread::sleep(std::time::Duration::from_millis(100)); ids(pid).is_none() });

        // Started elsewhere (no pid file): shown, never stopped.
        let other = start("");
        assert!(!other.ours);
        assert!(stop_build(&r).is_err());
        assert!(ids(other.group).is_some(), "still running");
        Command::new("kill").args(["-TERM", &other.group.to_string()]).status().unwrap();
        assert!(gone(other.group));
        _ = Command::new("pkill").args(["-TERM", "-s", &other.group.to_string()]).status();

        // Started by the IDE: Stop ends it and its children, and the IDE lives on.
        let ours = start("echo $$ > ../bootstrap.pid; ");
        assert!(ours.ours);
        stop_build(&r).unwrap();
        assert!(gone(ours.group));
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("rtide-test-{tag}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_new_project_on_disk() {
        let d = scratch("new");
        let parent = d.to_string_lossy().into_owned();
        let dir = create_project(&parent, "demo", "/opt/rattle").unwrap();
        let tree = list_tree(&dir);
        let paths: Vec<&str> = tree.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["proofs", "proofs/Lib.antt", "src", "src/main.rt", ".bazelrc", ".bazelversion", ".gitignore", "BUILD.bazel", "MODULE.bazel", "README.md", "user.bazelrc"]);
        let targets = project::targets(&build_files(&dir, &tree));
        assert_eq!(targets[0].label, "//:demo");
        assert!(create_project(&parent, "demo", "/opt/rattle").unwrap_err().contains("isn't empty"));
        assert!(create_project(&parent, "Bad", "/opt/rattle").is_err());
        write_text(&format!("{dir}/src/main.rt"), "fn main() {}\n").unwrap();
        assert_eq!(read_text(&format!("{dir}/src/main.rt")).unwrap(), "fn main() {}\n");
        assert!(new_file(&format!("{dir}/src/a/b.rt")).is_ok());
        assert!(new_file(&format!("{dir}/src/a/b.rt")).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_lab_is_the_projects_double_and_never_someone_elses_folder() {
        let d = scratch("lab");
        let (root, lab) = (d.join("p"), d.join("lab"));
        for (p, t) in [("src/lib.rt", "one"), (".bazelrc", "x"), ("old.txt", "x")] {
            std::fs::create_dir_all(root.join(p).parent().unwrap()).unwrap();
            std::fs::write(root.join(p), t).unwrap();
        }
        let (r, l) = (root.to_string_lossy().into_owned(), lab.to_string_lossy().into_owned());
        stock_lab(&r, &l).unwrap();
        std::fs::write(lab.join("src/lib.rt"), "attacked").unwrap();
        std::fs::write(lab.join("src/extra.rt"), "x").unwrap();
        std::fs::remove_file(root.join("old.txt")).unwrap();
        stock_lab(&r, &l).unwrap();
        assert_eq!(list_tree(&l).into_iter().map(|(p, _)| p).collect::<Vec<_>>(), ["src", "src/lib.rt", ".bazelrc", LAB_MARK]);
        assert_eq!(std::fs::read_to_string(lab.join("src/lib.rt")).unwrap(), "one");
        let other = d.join("theirs");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("mine.txt"), "keep").unwrap();
        assert!(stock_lab(&r, &other.to_string_lossy()).is_err());
        assert!(other.join("mine.txt").is_file());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_lab_is_one_process_own_and_each_attack_undoes_the_last() {
        let d = scratch("hold");
        let lab = d.join("x/lab").to_string_lossy().into_owned();
        let held = hold_lab(&lab).unwrap();
        assert!(hold_lab(&lab).unwrap_err().contains("Another rtide"));
        drop(held);
        assert!(hold_lab(&lab).is_ok());
        let of = |a: &str, b: &str| [("a.rt", a), ("p/b.antt", b)].map(|(p, t)| (p.to_string(), t.to_string()));
        let now = || ["a.rt", "p/b.antt"].map(|p| read_opt(&format!("{lab}/{p}")).unwrap());
        set_lab(&lab, &of("a", "b"), &of("fake", "")).unwrap();
        assert_eq!(now(), ["fake", ""]);
        set_lab(&lab, &of("a", "b"), &of("fake", "")[..1]).unwrap();
        assert_eq!(now(), ["fake", "b"]);
        set_lab(&lab, &of("a", "b"), &[]).unwrap();
        assert_eq!(now(), ["a", "b"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn search_reads_the_projects_text_files() {
        let d = scratch("search");
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src/a.rt"), "one\nTwo\n").unwrap();
        std::fs::write(d.join("x.bin"), [0xff, b't', b'w', b'o']).unwrap();
        std::fs::write(d.join("MODULE.bazel.lock"), "two").unwrap();
        let got = search(&d.to_string_lossy(), "two");
        assert_eq!(got.iter().map(|(p, h)| (p.as_str(), h.line)).collect::<Vec<_>>(), [("src/a.rt", 2)]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_name_is_looked_up_in_the_project_then_the_library() {
        let d = scratch("defs");
        let put = |p: &str, t: &str| {
            std::fs::create_dir_all(d.join(p).parent().unwrap()).unwrap();
            std::fs::write(d.join(p), t).unwrap();
        };
        put("p/src/main.rt", "fn mine() {}\nstruct Vec;");
        put("r/rattle/library/std/src/lib.rt", "macro_rules! println { () => {} }\npub fn println() {}\npub struct Vec;\npub struct Map;");
        std::fs::create_dir_all(d.join("r/rattle/library/third_party/rust/std/src")).unwrap();
        std::os::unix::fs::symlink(d.join("r/rattle/library/std/src/lib.rt"), d.join("r/rattle/library/third_party/rust/std/src/lib.rt")).unwrap();
        let (p, r) = (d.join("p").to_string_lossy().into_owned(), d.join("r").to_string_lossy().into_owned());
        let got = |w: &str, call| definitions(&p, &r, w, call).into_iter().map(|(f, s)| (f.starts_with(&p), s.line)).collect::<Vec<_>>();
        assert_eq!((got("mine", false), got("Vec", false)), (vec![(true, 1)], vec![(true, 2)]), "the project's first");
        assert_eq!((got("Map", false), got("println", true), got("println", false)), (vec![(false, 4)], vec![(false, 1)], vec![(false, 2)]));
        assert!(got("none", false).is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn only_the_projects_own_files_open_from_the_output() {
        let d = scratch("where");
        std::fs::create_dir_all(d.join("p/src")).unwrap();
        std::fs::write(d.join("p/src/a.rt"), "").unwrap();
        std::fs::write(d.join("out.rt"), "").unwrap();
        let root = d.join("p").to_string_lossy().into_owned();
        let full = format!("{root}/src/a.rt");
        assert_eq!(project_file(&root, "src/a.rt").as_deref(), Some(full.as_str()));
        assert_eq!(project_file(&root, &full).as_deref(), Some(full.as_str()));
        for no in ["src/b.rt", "src", "../out.rt", &d.join("out.rt").to_string_lossy()] {
            assert_eq!(project_file(&root, no), None, "{no}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn text_only_and_not_too_big() {
        let d = scratch("read");
        let bin = d.join("x.bin");
        std::fs::write(&bin, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(read_text(&bin.to_string_lossy()).unwrap_err(), "This file isn't text.");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn ages_read_as_words() {
        assert_eq!((age(0), age(1), age(5)), ("today".into(), "yesterday".into(), "5 days ago".into()));
    }

    #[test]
    fn the_probe_sees_this_machine() {
        let f = probe(&home(), None, false);
        assert!(f.mem_gib > 0);
        assert!(f.git.is_some(), "the tests run in a git checkout");
    }
}
