mod app;
mod enrich;
mod model;
mod parse;
mod search;
mod ui;

use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use crossterm::cursor::{Hide, Show};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode, size,
};

use app::App;
use ui::line::row_text;

#[derive(Parser)]
#[command(
    name = "vless",
    version,
    about = "A jless-style pager for vCard and iCalendar"
)]
struct Cli {
    /// Files to view; reads standard input if none are given.
    files: Vec<PathBuf>,

    /// Start in raw mode, showing verbatim content lines.
    #[arg(short, long)]
    raw: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vless: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> io::Result<()> {
    let input = read_input(&cli.files)?;
    let doc = parse::parse(&input);
    // The plain dump stays faithful to file order (ungrouped); the interactive
    // view groups by default.
    let flat = model::flatten(&doc, false);

    if flat.is_empty() {
        return Err(io::Error::other("no vCard or iCalendar data found"));
    }

    // Piped output (or no terminal) behaves like `less`: dump and exit.
    if !io::stdout().is_terminal() {
        return dump(&flat, cli.raw);
    }

    let _guard = TerminalGuard::enter()?;
    let (width, height) = size()?;
    let mut app = App::new(doc, width, height);
    app.set_raw(cli.raw);
    app.run(&mut io::stdout())
}

fn read_input(files: &[PathBuf]) -> io::Result<String> {
    if files.is_empty() {
        if io::stdin().is_terminal() {
            return Err(io::Error::other("no input files and stdin is a terminal"));
        }
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf)?;
        return Ok(buf);
    }

    let mut buf = String::new();
    for path in files {
        let text = fs::read_to_string(path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        buf.push_str(&text);
        if !buf.ends_with('\n') {
            buf.push('\n');
        }
    }
    Ok(buf)
}

/// Render every row, fully expanded, with no styling — for non-interactive use.
fn dump(flat: &model::Flat, raw: bool) -> io::Result<()> {
    let mut out = io::stdout().lock();
    for idx in 0..flat.len() {
        let depth = flat.rows[idx].depth;
        writeln!(out, "{}{}", "  ".repeat(depth), row_text(flat, idx, raw))?;
    }
    Ok(())
}

/// Puts the terminal into raw mode on the alternate screen and restores it on
/// drop, so a panic or early return can't leave the user's terminal wedged.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<TerminalGuard> {
        enable_raw_mode()?;
        execute!(io::stdout(), EnterAlternateScreen, Hide)?;
        Ok(TerminalGuard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), Show, LeaveAlternateScreen);
        let _ = disable_raw_mode();
    }
}
