mod app;
mod cli;
mod crypto;
mod error;
mod input;
mod session;
#[cfg(test)]
mod test_support;
mod ui;
mod vault;

use std::io::{self, Stdout};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::app::App;
use crate::cli::Cli;

const TICK_RATE: Duration = Duration::from_millis(150);

type Term = Terminal<CrosstermBackend<Stdout>>;

fn main() -> ExitCode {
    let result = Cli::parse()
        .command
        .map_or_else(run_tui, |command| cli::run(command).map_err(Into::into));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vlt: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_tui() -> Result<(), Box<dyn std::error::Error>> {
    let mut terminal = setup_terminal()?;
    let result = run_app(&mut terminal);
    let _ = restore_terminal(&mut terminal);
    result
}

fn setup_terminal() -> io::Result<Term> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    Terminal::new(backend)
}

fn restore_terminal(terminal: &mut Term) -> io::Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    Ok(())
}

fn run_app(terminal: &mut Term) -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new()?;
    while !app.should_quit {
        terminal.draw(|f| ui::render(f, &app))?;
        if event::poll(TICK_RATE)?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            input::handle(&mut app, key);
        }
        app.tick();
    }
    Ok(())
}
