# Changelog

## v0.11.57 — 2026-12-22

- Suggest a line, and `rtide attack NAME --suggest`: where simple lines don't stop all the wrong code,
  rtide also tries lines with two conditions, such as `key ≡ true → power ≡ true → result ≡ true`. It
  starts with what your code itself tests, and shows such a line only if no simpler one does the same.
- It also finds more lines with one condition, such as `18 ≤ age → result ≡ 9` or one on a `bool`.

## v0.10.55 — 2026-12-22

- Suggest a line: where wrong code got past a promise, rtide looks for simple lines that stop it, with
  no AI. It shows only lines that Rattle proves of your code, says what each one stops and what none
  does, and adds them to the contract with one click. Read them first: a mistake in the code would be
  promised too.
- `rtide attack [NAME] --suggest` prints such lines and changes nothing.

## v0.9.53 — 2026-12-22

- The results of attacks are kept, from `rtide attack` and the window alike, and shown in the list of
  promises: held, weak, unclear or not tried. A result stops counting when the promise, its code or
  proofs, something they use, a build setting or your Rattle changes.
- Attack all promises that are not tried yet with one button; stop it when you like and go on later.
- A promise that is weak or that nobody attacked says so beside Approve, and the receipt lists which
  held, which are weak and which were never attacked.
- An attack that you stop no longer looks as if it still ran.

## v0.8.51 — 2026-12-22

- `rtide attack --since VERSION`: attacks only the functions that changed since that git version, or
  that rest on something that did, and says why for each. The rest are skipped and counted.
- Fixed: an approval could leave out lines of a definition behind the promise, such as `f [] = 0`,
  and `rtide check` didn't notice if one changed. Approvals made without such lines now show as
  changed: look at them and approve again.

## v0.7.48 — 2026-12-22

- `rtide attack` and Try to fool it also judge mistakes that the project's own proofs don't fit:
  Rattle runs the wrong code on small examples, then proves that the promise alone forbids what it
  gave. These used to count as not tried.
- Mistakes that still can't be judged share one line for each reason, and say what stood in the way.
- A small mistake shows the line as it is with the mistake, so two in one line can be told apart.

## v0.6.46 — 2026-12-22

- `rtide attack` and Try to fool it make values of the project's own `struct` and `enum` types, so
  functions that give one back get plain fakes too.
- Both also try the real code with one part of such a value made wrong at the end, and name each
  part where Rattle still accepts it: the promise doesn't pin that part down.
- A function no longer counts as held if no plain fake of it could be tried: it isn't known.

## v0.5.44 — 2026-12-22

- `rtide attack [NAME]`: tries to fool the project's promises from a terminal, with no window and no
  AI. It names each wrong version that Rattle accepts, and exits with 1 if a plain fake got through
  or a promise couldn't be tried.
- Try to fool it no longer says that no fake got through when Rattle turned down no wrong version.
- Two rtides no longer mix their checks in the one working copy: the second says that it is in use.

## v0.4.42 — 2026-12-22

- `rtide check --since VERSION`: also fails if an approval or a build setting differs from a git
  version you trust, and shows how, so whoever writes the code can't quietly change either.
- `rtide check` fails if a BUILD file makes something else under the name of an approved crate.

## v0.3.40 — 2026-12-22

- `rtide check`: says in a terminal, with no window, whether a project keeps its approved promises,
  and exits with 1 if not, for scripts, git hooks and agents. It fails on a changed or removed
  promise, on code Rattle can't prove, and on builds that skip proofs or assume things unasked.
- `rtide --help` prints help; it opened the window.
- Key hints say Ctrl, not ⌘: rtide runs on Linux only.

## v0.2.36 — 2026-12-22

- Promises (Ctrl+Shift+P): every function's contract, read out in words, with warnings where it says
  less than it seems to.
- Try to fool it: Rattle checks wrong versions of a function; one it accepts shows a weak promise.
  A plain fake is also tried without the real code's proofs, so functions with loops get an answer.
- Approve a promise: `promises.lock` keeps it, and any later change to its meaning shows as a diff.
- Receipt: what is proved, assumed, left out and not approved; saves as `RECEIPT.md`.
- Optional local AI, through a server on this machine: explains a promise, drafts one from your words,
  or works on code and proofs until Rattle accepts them. It can't change a contract, and nothing is
  written unasked.
- Repair puts proofs/Lib.antt in each crate that lacks one, not at the top of a project with several,
  and adds the shared cache, so an old project starts in seconds instead of minutes.
- The editor saves by itself: after a pause in typing and when the window closes. A file another
  program changed is never overwritten without asking, and text that can't be saved stays open.
- A compile error's `file:line:col` in the output is a link to that place in the editor.
- Open files have tabs, each back where it was left; Ctrl+W closes one.
- Search looks through the whole project (Ctrl+Shift+F).
- Ctrl+P opens a file by its name, Ctrl+G goes to a line.
- Ctrl+H replaces in the open file, one by one or all; Ctrl+Z takes it back.
- The find box keeps every letter typed in it.
- Run and Debug start the program with the project's arguments, and take its input under the output.
- Tests lists the project's tests with how each ended, and runs one alone.
- F12, Ctrl+B or Ctrl+click goes to where a name is declared, in the project or in Rattle's library (read only).
- Lines with errors and warnings are marked in the editor, and Problems lists them all.

## v0.1.17 — 2026-12-20

First public release.

- Projects: a new one is laid out like `cargo new` (`-` allowed in its name); Run, Debug (gdb
  backtrace), Test, Build, Check proofs and Clean; projects from older versions get Repair.
- Rattle compiler: Prebuilt (downloads this repo's published compiler, checked by SHA-256) or
  Source (builds it in the background; Stop ends only a build rtide started).
- Mode: Proved, Unproved (no proofs, fastest build) or Release (O3, fastest program).
- Editor: auto-indent, Ctrl+/ comment, Ctrl+F find, word completion (Ctrl+Space).
- Files: F2 renames, Delete moves to the trash.
- New projects share one Bazel cache, so only the first proves the standard library.
- Jobs and git never follow the repository rtide was started in (GIT_DIR from a hook).
- The window stays responsive while a job runs; resizable panels; theme switch (system, light,
  dark); F1 shows version, license and repo.
- Its own icon: a wave with a golden rattle on its crest.
- The Rattle tab checks what Rattle needs and installs each missing piece with one click.
