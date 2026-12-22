<img src="assets/icon.svg" alt="" width="96" align="right">

# rtide

**rtide** (Rattle IDE) is a small desktop IDE and promise desk for [Rattle](https://github.com/anthropics/rattle),
built with [aio-rs](https://github.com/riagentic/aio-rs). Start it, make a project, press Run. Then
see what your code really promises, attack those promises, and approve the ones you mean.

> Unofficial: rtide is an independent project, not made or endorsed by Anthropic.
> It runs on x86-64 Linux with AVX2, as Rattle does.

![rtide: a weak promise lets three fakes through; it is made exact, none passes, and it is approved](docs/rtide-demo.gif)

| Area | What it does |
|---|---|
| Left: **Projects** | your Rattle projects; **＋ New** lays one out like `cargo new`, **Open…** adds an existing one |
| Left: **Files** | the open project's file tree; ＋ new file, ↻ refresh, ↗ show in the file manager; F2 renames, Delete moves to the trash |
| Left: **Search** | every line of the project holding a text (Ctrl+Shift+F); capitals count only if you type one |
| Middle | the editor (Rattle, AnTT and Bazel highlighting, auto-indent, completion, find) over the output of the last job; click an error's `file:line` to go there. **Problems** lists the errors, **Tests** every `#[test]` with ✓ or ✗ and ▶ to run it alone |
| Right: **Project** | Run, Debug (gdb backtrace), Test, Build (proves everything), Check proofs (`NAME.dev`), Clean; **Rattle compiler**: Prebuilt or Source; **Arguments** for the program (its input is typed under the output); **Mode**: Proved, Unproved (no proofs, fastest build) or Release (O3, fastest program) |
| Right: **Rattle** | what Rattle needs on this machine (CPU, gcc, git, curl, Rust, musl target, Bazelisk, the source, the compiler, gdb), with its version and location; each missing piece installs with one click, or **Fix all** |

## Promises

Rattle proves that code keeps its contract. Whether the contract says what you meant, only a
person can tell, whoever wrote the code. **Promises** (over the editor, Ctrl+Shift+P) is for that:

- **Read**: every function with its contract, each clause also read out in words, and the
  definitions behind it. Warnings where a clause says less than it seems to: `Some LIMIT` in a
  pattern matches any value, an `ensures` that never mentions the result, and more.
- **Try to fool it**: gives the function wrong bodies ("always gives 0", "does nothing", `<=` for
  `<`) and has Rattle check each. One it accepts shows what the promise lets through. None accepted
  is a good sign, not a proof that the promise is complete. It makes values of your own `struct` and
  `enum` types too, and tries the real code with one part of such a value made wrong at the end:
  that shows the parts the promise forgets. The list says of each promise: *held*, *weak*, *unclear*
  or *not tried*. **Attack** (above the list) goes through all that are not tried; stop it when you
  like and go on later.
- **Suggest a line**: where wrong code got through, tries simple lines (`x ≤ y → result ≡ y`, "this part
  stays the same"), then ones with two conditions, and shows those that Rattle proves of your code and that stop something. One click
  adds a line to the contract. It knows what the code does, not what you meant: if the code has a
  mistake, a line may promise that mistake, so read it first.
- **Approve**: kept in the project's `promises.lock`, with the contract and the project's
  definitions behind it. A later change to any of them shows as a diff until you approve it again.
  Code and proofs may change freely. Rattle's own library isn't tracked. A promise that is weak or
  that nobody attacked says so beside the button.
- **Receipt**: what the last build proved, what is assumed or left out, which promises nobody
  approved, which are weak, held or were never attacked, and what no proof covers. It saves as `RECEIPT.md`.

**`rtide check`** asks the same in a terminal, with no window: for a script, a git hook, or whoever
(or whatever) writes your code. It fails if an approved promise was changed or removed, if Rattle
can't prove the code, or if the build would prove less than it seems to.

```sh
rtide check                     # the project around this folder; or: rtide check FOLDER
rtide check --since VERSION     # approvals and build settings must also be those of a git version
rtide check --assume NAME       # accepts one of BUILD.bazel's `axioms`, else each one fails
```

Whoever writes the code can also edit `promises.lock` or the build settings. **`--since`** takes a
version you trust (a commit, tag or branch) and fails if an approval, `.bazelrc`, `MODULE.bazel`, a
`.bzl` file or anything else that steers the build differs from it, and shows how. If you accept the
change, commit it and give that commit from then on. A branch can be moved; a commit's number can't.

Before each push: an executable `.git/hooks/pre-push` with the lines `#!/bin/sh` and
`exec rtide check --since origin/main`.

It exits with 0 (kept), 1 (not kept, or not known) or 2 (wrong command). It trusts this machine: your
Rattle checkout, Bazel and its caches, `MODULE.bazel.lock`. Without `--since` it also trusts
`promises.lock` and the build settings.

**`rtide attack`** is *Try to fool it* in a terminal, for every function with a contract, so whoever
writes the code can find a weak promise before you read it. It needs no AI.

```sh
rtide attack                    # every promise of the project around this folder
rtide attack NAME               # just one, as `max` or `crate::module::max`
rtide attack --since VERSION    # only what changed since a git version
rtide attack NAME --suggest     # also prints lines that would stop what got through
```

```
✗ demo::max (src/main.rt:6) is weak: its promise allows wrong code.
    ✗ accepted: a version that always gives 255
    ✗ accepted: a version that just gives back x
```

It exits with 0 (no plain fake got through), 1 (one did, or a promise couldn't be tried) or 2 (wrong
command). A small mistake that is accepted, like `<=` for `<` or one wrong part of a `struct`, is
shown but fails nothing: it may be harmless. Where your own proofs don't fit a wrong version, Rattle
runs it on small examples and says whether the promise alone forbids what it gives; if that doesn't
settle it, it is listed as not known. A type with generics or parts private to another module
can't be made: if no plain fake can be tried, the promise counts as not known. Rattle checks every
wrong version (at most 16 parts and 10 other small mistakes per function), so a big project takes
long.

**`--since`** makes that short enough for each change: it attacks a function only if its promise,
code or proofs differ from that version (a commit, tag or branch), or something that they name does:
a type, a constant, a definition, the contract of a function it calls. It says why for each, and how
many it skipped. A changed build setting or tactic goes for all of them, and so does what it can't
tell. A skipped function isn't known to be good, only unchanged: attack everything once first. Rattle
itself isn't compared.

**`--suggest`** looks for simple lines, with no AI, and changes nothing:

```
    + ensures { x ≤ y → result ≡ y }
        stops 2 of 3: always gives 255; just gives back x
```

One check judges up to 100 lines, so it takes about one more check (or two) for each version that got through.
It compares numbers, `bool`s, `Option`s, lengths and the parts of a `struct`. If wrong code still gets
through, it goes on with two conditions, first those that the code itself tests, which takes about one more
check for each such version:

```
    + ensures { key ≡ true → power ≡ true → result ≡ true }
```

A line that needs a proof of its own or three conditions isn't shown. It names what no line stops.

**Results are kept**, from the terminal and the window alike, in `~/.cache/rtide/attacks`: attack a
project once in a terminal, then read how each promise did in the window. A result counts only while
all that it rests on is the same: what `--since` compares, the build settings, and the commit and
compiler of your Rattle. Otherwise the promise is *not tried* again. A function whose code includes
other files (`include!`) or reads `env!` keeps none. `rtide attack` itself always attacks anew, and
`rtide check` never reads these files. They are safe to delete.

**Local AI, if you want it**: with a local AI server (OpenAI-style API on `127.0.0.1:7844`) running, a
model can explain a promise, draft one from your words, or change a function's body and `proofs/`
until Rattle proves it. rtide throws away an answer that touches a contract, shows you the rest as a
diff, and writes nothing until you accept it. It talks to this machine only. Without one, or with
the AI turned off, everything else works the same.

Attacks and the AI work in a copy, `~/.cache/rtide/lab`, never in your project. Bazel keeps about
1.3 GB for it; to free that, run `bazel clean --expunge` in the copy, then delete it.

## The editor

The editor saves by itself a second after you stop typing and when the window closes. If another
program changed or removed the file, it asks before anything is overwritten.

Keys: Ctrl+S save, F5 run, Ctrl+N new project, F12, Ctrl+B or Ctrl+click go to a
definition (found by name, not by type: several places are offered), Ctrl+P go to a file, Ctrl+Shift+P promises, Ctrl+G go to a line, Ctrl+F find, Ctrl+H replace, Ctrl+Shift+F search the project, Ctrl+/ comment, Ctrl+Space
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
readiness checks; `project.rs`: the project template, targets and commands; `promise.rs`: contracts,
their traps and approvals; `attack.rs`; `example.rs`: wrong code tried on small examples;
`types.rs`: values of the project's own types, for both; `receipt.rs`; `check.rs` and `since.rs`:
`rtide check`; `fool.rs`: `rtide attack`; `suggest.rs`: lines that would make a weak promise stronger; `touch.rs`: what a change touches, for its `--since`;
`past.rs`: the results of attacks, kept;
`ai.rs`: the local AI; `highlight.rs`;
`sys.rs`: files and jobs; `layout.rs`: panel sizes). `app/` is its launcher, `aio.toml` its config.

## License

Apache-2.0: see [LICENSE](LICENSE). Rattle and AnTT are Anthropic's, under their own licenses.
