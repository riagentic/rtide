<img src="assets/icon.svg" alt="" width="96" align="right">

# rtide

**rtide** (Rattle IDE) is a small desktop IDE for [Rattle](https://github.com/anthropics/rattle),
built with [aio-rs](https://github.com/riagentic/aio-rs). Start it, make a project, press Run.

> Unofficial: rtide is an independent project, not made or endorsed by Anthropic.
> It runs on x86-64 Linux with AVX2, as Rattle does.

![rtide: writing a function with completion, running it, switching the theme](docs/rtide-demo.gif)

| Area | What it does |
|---|---|
| Left: **Projects** | your Rattle projects; **＋ New** lays one out like `cargo new`, **Open…** adds an existing one |
| Left: **Files** | the open project's file tree; ＋ new file, ↻ refresh, ↗ show in the file manager; F2 renames, Delete moves to the trash |
| Left: **Search** | every line of the project holding a text (Ctrl+Shift+F); capitals count only if you type one |
| Middle | the editor (Rattle, AnTT and Bazel highlighting, auto-indent, completion, find) over the output of the last job; click an error's `file:line` to go there. **Problems** lists the errors, **Tests** every `#[test]` with ✓ or ✗ and ▶ to run it alone |
| Right: **Project** | Run, Debug (gdb backtrace), Test, Build (proves everything), Check proofs (`NAME.dev`), Clean; **Rattle compiler**: Prebuilt or Source; **Arguments** for the program (its input is typed under the output); **Mode**: Proved, Unproved (no proofs, fastest build) or Release (O3, fastest program) |
| Right: **Rattle** | what Rattle needs on this machine (CPU, gcc, git, curl, Rust, musl target, Bazelisk, the source, the compiler, gdb), with its version and location; each missing piece installs with one click, or **Fix all** |

The editor saves by itself a second after you stop typing and when the window closes. If another
program changed or removed the file, it asks before anything is overwritten.

Keys: ⌘/Ctrl+S save, F5 run, ⌘/Ctrl+N new project, F12, Ctrl+B or Ctrl+click go to a
definition (found by name, not by type: several places are offered), Ctrl+P go to a file, Ctrl+G go to a line, Ctrl+F find, Ctrl+H replace, Ctrl+Shift+F search the project, Ctrl+/ comment, Ctrl+Space
complete, Ctrl+W close the file, F1 about. Drag a panel's edge, or the top of the output, to resize it; the icon at the
bottom right switches the theme (system, light, dark). New projects share one Bazel cache
(`~/.cache/rtide/bazel`), so only the first one proves Rattle's standard library.

A new project:

```
hello/
  MODULE.bazel   module(name = "hello"), bazel_dep(name = "rattle")
  .bazelrc       Rattle's build options; reads user.bazelrc
  user.bazelrc   where Rattle is on this machine (git-ignored; the IDE writes and fixes it)
  BUILD.bazel    rattle_binary "hello" + rattle_test "tests"
  src/main.rt    Hello, world! and one #[test]
```

## Rattle's compiler

Anthropic publishes no Rattle binaries, and building the compiler from source takes hours.
The Project tab's **Rattle compiler** switch picks where it comes from:

- **Prebuilt** (the default): downloads the compiler this repo publishes, checks its SHA-256,
  and puts it at `rattle/build/rattle` in your Rattle checkout. It fits one Rattle commit
  only; a checkout elsewhere is offered a switch to that commit.
- **Source**: builds it there (`./bootstrap.sh`, 4–6 hours and 32 GiB, once). The build runs
  in the background, shows its stage, and goes on if the IDE closes.

The prebuilt compiler is an unmodified build of Rattle at the commit its release names, under
Rattle's Apache-2.0 license; its release carries Rattle's and AnTT's LICENSE and NOTICE.
Rattle's bootstrap rebuilds the compiler with itself and requires the last two builds to be
byte for byte equal, so anyone can rebuild that commit and compare the SHA-256.

```sh
ax dev rtide      # run it; edits hot-patch in
ax test rtide     # its tests
ax build rtide    # an installable app for this OS
```

The app is `src/` (`lib.rs`: the saved `Ide` cell; `ui/`: the window; `doctor.rs`: the
readiness checks; `project.rs`: the project template, targets and commands; `highlight.rs`;
`sys.rs`: all I/O; `layout.rs`: panel sizes). `app/` is its launcher, `aio.toml` its config.

## License

Apache-2.0: see [LICENSE](LICENSE). Rattle and AnTT are Anthropic's, under their own licenses.
