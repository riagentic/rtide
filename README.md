<img src="assets/icon.svg" alt="" width="96" align="right">

# rtide

A small desktop IDE for [Rattle](https://github.com/anthropics/rattle), built with
[aio-rs](https://github.com/riagentic/aio-rs). Start it, make a project, press Run.

| Area | What it does |
|---|---|
| Left: **Projects** | your Rattle projects; **＋ New** lays one out like `cargo new`, **Open…** adds an existing one |
| Left: **Files** | the open project's file tree; ＋ new file, ↻ refresh, ↗ show in the file manager |
| Middle | the editor (Rattle, AnTT and Bazel highlighting) over the output of the last job |
| Right: **Project** | Run, Debug (gdb backtrace), Test, Build (proves everything), Check proofs (`NAME.dev`), Clean |
| Right: **Rattle** | what Rattle needs on this machine (CPU, gcc, git, curl, Rust, musl target, Bazelisk, the source, the compiler, gdb), with its version and location; each missing piece installs with one click, or **Fix all** |

Keys: ⌘/Ctrl+S save, F5 run, ⌘/Ctrl+N new project.

A new project:

```
hello/
  MODULE.bazel   module(name = "hello"), bazel_dep(name = "rattle")
  .bazelrc       Rattle's build options; reads user.bazelrc
  user.bazelrc   where Rattle is on this machine (git-ignored; the IDE writes and fixes it)
  BUILD.bazel    rattle_binary "hello" + rattle_test "tests"
  src/main.rt    Hello, world! and one #[test]
```

Rattle's compiler builds from source once (4–6 hours, 32 GiB). The Rattle tab starts it in the
background, shows its stage, and the build goes on if the IDE closes.

```sh
ax dev rtide      # run it; edits hot-patch in
ax test rtide     # its tests
ax build rtide    # an installable app for this OS
```

The app is `src/` (`lib.rs`: the saved `Ide` cell; `ui/`: the window; `doctor.rs`: the
readiness checks; `project.rs`: the project template, targets and commands; `highlight.rs`;
`sys.rs`: all I/O). `app/` is its launcher, `aio.toml` its config.
