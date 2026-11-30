//! quickdiff: a terminal git diff viewer with in-place editing.
#![allow(dead_code)] // removed in milestone 8, once every module is wired up

mod app;
mod backend;
mod completion;
mod config;
mod diff;
mod edit;
mod editor;
mod filetree;
mod git;
mod hover;
mod live;
mod lsp;
mod lsp_app;
mod nav;
mod syntax;
mod term;
mod theme;
mod ui;
mod watch;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use crossterm::event::Event;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::app::{App, Msg, Options};
use crate::config::{Config, ContextMode, Filter, State, ViewMode};
use crate::git::repo::GitRepo;

#[derive(Parser, Debug)]
#[command(
    name = "quickdiff",
    version,
    about = "Quick Diff: see what changed in a git repo and fix it in place"
)]
struct Cli {
    /// Repo directory, or a file inside a repo (opens with that file selected)
    path: Option<PathBuf>,
    /// Start in split view
    #[arg(long, conflicts_with = "unified")]
    split: bool,
    /// Start in unified view
    #[arg(long)]
    unified: bool,
    /// Show only changed hunks with context
    #[arg(long, conflicts_with = "full")]
    hunks: bool,
    /// Show whole files
    #[arg(long)]
    full: bool,
    /// Start with the "changed only" filter
    #[arg(long)]
    changed: bool,
    /// Don't watch files for changes
    #[arg(long)]
    no_watch: bool,
    /// Don't start language servers
    #[arg(long)]
    no_lsp: bool,
    /// Log level (trace, debug, info, warn, error)
    #[arg(long, default_value = "info")]
    log_level: String,
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            use clap::error::ErrorKind;
            let code = match e.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => 0,
                _ => 1,
            };
            let _ = e.print();
            return ExitCode::from(code);
        }
    };
    let path = cli.path.clone().unwrap_or_else(|| PathBuf::from("."));
    let (repo, preselect) = match GitRepo::discover(&path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("quickdiff: {e}");
            return ExitCode::from(1);
        }
    };
    let _guard = init_logging(&cli.log_level);
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("quickdiff: {e}");
            return ExitCode::from(2);
        }
    };
    term::install_panic_hook();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.block_on(run(cli, repo, preselect))
    }));
    term::restore();
    match result {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e)) => {
            eprintln!("quickdiff: {e:#}");
            ExitCode::from(2)
        }
        Err(_) => ExitCode::from(2),
    }
}

fn init_logging(level: &str) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let dir = config::state_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let appender = tracing_appender::rolling::never(&dir, "quickdiff.log");
    let (nb, guard) = tracing_appender::non_blocking(appender);
    let filter = tracing_subscriber::EnvFilter::try_new(format!("quickdiff={level}"))
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("quickdiff=info"));
    tracing_subscriber::fmt()
        .with_writer(nb)
        .with_ansi(false)
        .with_env_filter(filter)
        .try_init()
        .ok()?;
    Some(guard)
}

fn options_from(cli: &Cli, preselect: Option<String>) -> Options {
    Options {
        view: if cli.split {
            Some(ViewMode::Split)
        } else if cli.unified {
            Some(ViewMode::Unified)
        } else {
            None
        },
        context: if cli.hunks {
            Some(ContextMode::Hunks)
        } else if cli.full {
            Some(ContextMode::Full)
        } else {
            None
        },
        filter: cli.changed.then_some(Filter::Changed),
        no_watch: cli.no_watch,
        no_lsp: cli.no_lsp,
        preselect,
        sync_scan: false,
        save_state: true,
    }
}

/// Read terminal events on a plain thread and forward them as messages.
fn spawn_input(tx: UnboundedSender<Msg>) {
    std::thread::spawn(move || {
        while let Ok(ev) = crossterm::event::read() {
            let msg = match ev {
                Event::Key(k) => Msg::Key(k),
                Event::Mouse(m) => Msg::Mouse(m),
                Event::Paste(p) => Msg::Paste(p),
                Event::Resize(w, h) => Msg::Resize(w, h),
                _ => continue,
            };
            if tx.send(msg).is_err() {
                break;
            }
        }
    });
}

fn spawn_signals(tx: UnboundedSender<Msg>) {
    use tokio::signal::unix::{SignalKind, signal};
    for kind in [
        SignalKind::interrupt(),
        SignalKind::terminate(),
        SignalKind::hangup(),
    ] {
        let tx = tx.clone();
        tokio::spawn(async move {
            if let Ok(mut s) = signal(kind) {
                s.recv().await;
                let _ = tx.send(Msg::Quit);
            }
        });
    }
}

async fn run(cli: Cli, repo: GitRepo, preselect: Option<String>) -> anyhow::Result<()> {
    syntax::Syntax::preload();
    backend::detect_caps();
    let (cfg, cfg_err) = Config::load();
    let state = State::load();
    let opts = options_from(&cli, preselect);
    let (tx, rx) = unbounded_channel();
    let title = format!(
        "quickdiff — {}",
        repo.root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    );
    let mut terminal = term::setup(&title)?;
    let size = terminal.size()?;
    let mut app = App::new(
        cfg,
        state,
        opts,
        repo,
        tx.clone(),
        (size.width, size.height),
    );
    if let Some(e) = cfg_err {
        app.show_toast(&e);
    }
    spawn_input(tx.clone());
    spawn_signals(tx.clone());
    {
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_millis(250));
            loop {
                iv.tick().await;
                if tx.send(Msg::Tick).is_err() {
                    break;
                }
            }
        });
    }
    let res = event_loop(&mut app, rx, &mut terminal, &title).await;
    app.shutdown();
    if app.lsp.reg.servers.iter().any(|s| s.tx.is_some()) {
        // Let the writer tasks deliver shutdown/exit before the runtime stops.
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    res
}

async fn event_loop(
    app: &mut App,
    mut rx: UnboundedReceiver<Msg>,
    terminal: &mut term::Term,
    title: &str,
) -> anyhow::Result<()> {
    loop {
        if app.needs_render {
            app.needs_render = false;
            terminal.draw(|f| ui::render(app, f))?;
            app.post_draw(terminal.backend_mut().writer_mut())?;
        }
        let Some(msg) = rx.recv().await else {
            break;
        };
        app.update(msg);
        while let Ok(m) = rx.try_recv() {
            app.update(m);
            if app.quit {
                break;
            }
        }
        app.after_batch();
        if app.quit {
            break;
        }
        if app.suspend {
            app.suspend = false;
            term::suspend(terminal, title)?;
            app.needs_render = true;
        }
    }
    Ok(())
}
