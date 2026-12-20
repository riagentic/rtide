# rt-aio

An [aio-rs](https://github.com/riagentic/aio-rs) app (app): a desktop window on a saved cell.

```sh
ax dev rt-aio                 # the window; a saved edit hot-patches in
ax test rt-aio                # its tests
ax build rt-aio               # its installable app (ax build rt-aio --list: every kind)
ax dev rt-aio --web           # the same window in a browser
ax build rt-aio --android     # signed APKs for a phone
ax release rt-aio             # a signed release for its users' updates
```

A fresh clone builds as it is: Cargo.toml takes aio-rs from crates.io (aio-rs v0.8.1), Cargo.lock
pins its exact release. `ax pin` says which; `ax pin <version>` (or `main`, `latest`,
an aio-rs checkout's folder) moves the app to another.
Needs: `ax` (aio-rs's install script, or `cargo install --locked --git https://github.com/riagentic/aio-rs aio-rs-cli`),
then `ax setup` once per machine.

Its version is `[app] version` (major.minor) in aio.toml; each build is
`major.minor.<commit count>` (`-dirty.<hash>` from uncommitted changes).
More targets in one `ax build`: `[build] targets` in aio.toml.

The app is `src/lib.rs`; `app/` is its launcher; aio.toml its one config.
The guide: https://github.com/riagentic/aio-rs/blob/v0.8.1/docs/README.md
