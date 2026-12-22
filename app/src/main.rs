// The launcher: the app is the library, so `ax dev` can hot-patch all of it.
// A release build on Windows is a window app: no console opens with it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use aio_shell::Start;

fn main() -> std::io::Result<()> {
    // `rtide check`: an answer in the terminal, no window.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = app::check::command(&args) {
        std::process::exit(code);
    }
    let cfg = aio::config!();
    let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else { return Ok(()) };
    _ = app::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);
    // Ctrl+P is the app's (go to a file), not the print dialog's.
    let keys = aio_shell::guest::Keys { print: true, ..Default::default() };
    aio_shell::run(app::App, aio_shell::Window { width: 1280, height: 820, keys, ..aio_shell::Window::of(&cfg) }, &dirs)
}
