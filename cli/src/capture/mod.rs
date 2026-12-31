//! Evidence: turns logs, the desktop and paired servers into events.

mod claude;
mod codex;
mod pause;
mod probe;
mod project;
mod remote;
mod run;
mod scan;
mod service;
mod status;
mod text;
mod turns;

use crate::store::Store;
use anyhow::{Context, Result};
use clap::Subcommand;
use std::fs::File;

#[derive(Subcommand)]
pub enum Cmd {
    /// Track in the foreground until you press Ctrl-C
    Run {
        /// Start in the background and return (used at Windows login)
        #[arg(long, hide = true)]
        detach: bool,
    },
    /// Track in the background, now and every time you log in
    Start {
        /// Show what would be written, without doing it
        #[arg(long)]
        print: bool,
    },
    /// Stop tracking in the background
    Stop,
    /// Read new agent activity once
    Scan {
        #[arg(long)]
        json: bool,
    },
    /// What is tracked, what isn't, and how to fix it
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Record nothing for a while, such as 30m, 1h or 1h30m
    Pause {
        #[arg(value_name = "TIME")]
        time: String,
        #[arg(long)]
        json: bool,
    },
    /// End a pause early
    Resume {
        #[arg(long)]
        json: bool,
    },
    /// Pair servers where your agents run, over SSH
    Remote {
        #[command(subcommand)]
        cmd: remote::Cmd,
    },
    /// Agent events for a paired computer
    #[command(hide = true)]
    Events {
        #[arg(long, default_value_t = 0)]
        since_id: i64,
        #[arg(long)]
        json: bool,
    },
    /// Remove the background service, and your data if you say so
    Uninstall {
        /// Delete the data too, without asking
        #[arg(long)]
        delete_data: bool,
    },
}

pub fn run(cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Run { detach: true } => service::detach(),
        Cmd::Run { detach: false } => run::run(),
        Cmd::Start { print } => service::start(print),
        Cmd::Stop => service::stop(),
        Cmd::Scan { json } => scan::command(json),
        Cmd::Status { json } => status::command(json),
        Cmd::Pause { time, json } => pause::pause(&time, json),
        Cmd::Resume { json } => pause::resume(json),
        Cmd::Remote { cmd } => remote::command(cmd),
        Cmd::Events { since_id, json: _ } => remote::events(since_id),
        Cmd::Uninstall { delete_data } => service::uninstall(delete_data),
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn millis(rfc3339: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .ok()
        .map(|t| t.timestamp_millis())
}

/// A file in the data folder used only as a lock; released when dropped.
fn lock_file(name: &str) -> Result<File> {
    let home = Store::home()?;
    std::fs::create_dir_all(&home)?;
    let path = home.join(name);
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))
}

/// Whether some `ionic run` holds the single-instance lock.
pub(crate) fn is_running() -> bool {
    lock_file("run.lock")
        .is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

/// What reading one log line led to.
enum Line {
    Read,
    /// Known, and nothing to do with turns.
    Ignored,
    /// Not JSON.
    Malformed,
    /// A row type this version doesn't know. New bookkeeping is common.
    NewType(String),
    /// Should have been understood and wasn't, so time may be missing.
    Unrecognised(String),
}

impl Line {
    fn new_type(name: &str) -> Self {
        Line::NewType(label(name))
    }
    fn unrecognised(what: &str, name: &str) -> Self {
        Line::Unrecognised(format!("{what} {}", label(name)))
    }
}

/// Names from logs are shown in `ionic status`. Anything that doesn't look like
/// a tag could be content, so it is not repeated.
fn label(name: &str) -> String {
    let tag = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    if !name.is_empty() && name.len() <= 40 && name.chars().all(tag) {
        name.to_owned()
    } else {
        "other".to_owned()
    }
}
