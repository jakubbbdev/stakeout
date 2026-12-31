use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use chrono::Utc;
use clap::Parser;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event};
use stakeout::app::App;
use stakeout::demo::Demo;
use stakeout::repo::Repo;
use stakeout::{diff, sessions};

const FRAME: Duration = Duration::from_millis(33);

/// See what your coding agents are changing, live.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Repository to watch
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Minutes of past activity to show, also used as the conflict window
    #[arg(long, default_value_t = 15)]
    since: u64,
    /// Session log directory, can be repeated
    #[arg(long)]
    logs: Vec<PathBuf>,
    /// Preview with simulated agents
    #[arg(long)]
    demo: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    if args.demo {
        return with_terminal(run_demo);
    }
    let repo = Repo::open(&args.path)?;
    let dirs = if args.logs.is_empty() {
        sessions::default_dirs()
    } else {
        args.logs
    };
    ensure!(
        !dirs.is_empty(),
        "no session logs found, pass a directory with --logs"
    );
    with_terminal(|terminal| run(terminal, repo, dirs, Duration::from_secs(args.since * 60)))
}

fn with_terminal(run: impl FnOnce(&mut DefaultTerminal) -> Result<()>) -> Result<()> {
    let mut terminal = ratatui::try_init()?;
    let result = run(&mut terminal);
    ratatui::restore();
    result
}

fn run(
    terminal: &mut DefaultTerminal,
    repo: Repo,
    dirs: Vec<PathBuf>,
    window: Duration,
) -> Result<()> {
    let seconds = window.as_secs_f64();
    let mut app = App::new(repo.name(), seconds, seconds);
    let (event_tx, events) = mpsc::channel();
    let (request_tx, requests) = mpsc::channel();
    let (diff_tx, diffs) = mpsc::channel();
    sessions::watch(repo, dirs, window, event_tx);
    diff::spawn_loader(requests, diff_tx);

    let start = Instant::now();
    loop {
        let now = start.elapsed().as_secs_f64();
        app.tick(now);
        for event in events.try_iter() {
            let age = (Utc::now() - event.at).num_milliseconds().max(0) as f64 / 1000.0;
            app.touch(
                &event.agent,
                &event.worktree,
                event.action,
                &event.path,
                now - age,
            );
        }
        for (version, diff) in diffs.try_iter() {
            app.set_diff(version, diff);
        }
        for version in app.take_requests() {
            request_tx.send(version)?;
        }
        if !show(terminal, &mut app)? {
            return Ok(());
        }
    }
}

fn run_demo(terminal: &mut DefaultTerminal) -> Result<()> {
    let mut demo = Demo::default();
    let mut app = Demo::app();
    let start = Instant::now();
    loop {
        demo.step(&mut app, start.elapsed().as_secs_f64());
        if !show(terminal, &mut app)? {
            return Ok(());
        }
    }
}

/// Draws a frame, handles input until the next one and returns false on quit.
fn show(terminal: &mut DefaultTerminal, app: &mut App) -> Result<bool> {
    let deadline = Instant::now() + FRAME;
    terminal.draw(|frame| app.draw(frame))?;
    while event::poll(deadline.saturating_duration_since(Instant::now()))? {
        if let Event::Key(key) = event::read()?
            && key.is_press()
            && !app.on_key(key)
        {
            return Ok(false);
        }
    }
    Ok(true)
}
