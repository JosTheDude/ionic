//! Answers: turns events into states, blocks, views and sync.
//! Owned by the answers workstream.

mod commands;
mod demo;
mod report;
mod rules;
mod seal;
mod sync;
#[cfg(test)]
mod testkit;
mod text;
mod tui;

use crate::model::{Slice, State, slice_of};
use crate::store::Store;
use anyhow::Result;
use chrono::{Local, NaiveDate};
use clap::{Args, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::io::IsTerminal;

/// Bare `ionic`: the day view.
#[derive(Args)]
pub struct DayArgs {
    /// The day to open, as YYYY-MM-DD. Today if left out.
    #[arg(long)]
    date: Option<NaiveDate>,
    /// Print a plain table instead of the full-screen view.
    #[arg(long)]
    plain: bool,
    /// Print JSON.
    #[arg(long, conflicts_with = "plain")]
    json: bool,
}

#[derive(Subcommand)]
pub enum Cmd {
    /// Show the week so far, next to the week before
    Week {
        /// Any day in the week, as YYYY-MM-DD
        #[arg(long)]
        date: Option<NaiveDate>,
        #[arg(long)]
        json: bool,
    },
    /// Correct a stretch of time
    Fix {
        /// For example 10:05-10:17
        range: String,
        /// Project name, or `none`
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        state: Option<StateArg>,
        /// The day, as YYYY-MM-DD. Today if left out
        #[arg(long)]
        date: Option<NaiveDate>,
    },
    /// Say whether up to three random blocks from the last week are right
    Check,
    /// List projects, rename them, or give an app a project
    Project {
        #[command(subcommand)]
        cmd: Option<ProjectCmd>,
        #[arg(long)]
        json: bool,
    },
    /// Write your blocks as CSV or JSON
    Export {
        #[arg(long, value_enum)]
        format: Format,
        /// First day, as YYYY-MM-DD. Everything if left out
        #[arg(long)]
        from: Option<NaiveDate>,
        /// Last day, as YYYY-MM-DD. Today if left out
        #[arg(long)]
        to: Option<NaiveDate>,
    },
    /// Print today's totals on one line, for a status line
    Line,
    /// Turn on sync and a profile page
    Login {
        /// Use another Ionic server
        #[arg(long)]
        server: Option<String>,
    },
    /// Turn off sync on this computer
    Logout,
    /// Sync now
    Sync,
    /// Fill an empty IONIC_HOME with a made-up week
    #[command(hide = true)]
    Demo,
}

#[derive(Subcommand)]
pub enum ProjectCmd {
    /// Count time in an app towards a project
    App { app: String, project: String },
    /// Change the name a project is shown under
    Rename { project: String, name: String },
    /// Stop counting an app towards its project
    Remove { app: String },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Format {
    Csv,
    Json,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum StateArg {
    Working,
    Reviewing,
    Unclear,
    AgentAlone,
    Away,
}

impl From<StateArg> for State {
    fn from(s: StateArg) -> Self {
        match s {
            StateArg::Working => State::Working,
            StateArg::Reviewing => State::Reviewing,
            StateArg::Unclear => State::Unclear,
            StateArg::AgentAlone => State::AgentAlone,
            StateArg::Away => State::Away,
        }
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn now() -> Slice {
    slice_of(now_ms())
}

pub fn day(args: DayArgs) -> Result<()> {
    let store = Store::open_default()?;
    let date = args.date.unwrap_or_else(|| Local::now().date_naive());
    if args.json
        || args.plain
        || !std::io::stdout().is_terminal()
        || !std::io::stdin().is_terminal()
    {
        let day = report::day(&store, &Local, date, now())?;
        return text::out(&if args.json {
            text::json(&day)?
        } else {
            text::day(&day, &Local)
        });
    }
    tui::run(store, date)
}

pub fn run(cmd: Cmd) -> Result<()> {
    let mut store = Store::open_default()?;
    let today = Local::now().date_naive();
    match cmd {
        Cmd::Week { date, json } => {
            let week = report::week(&store, &Local, date.unwrap_or(today), now())?;
            text::out(&if json {
                text::json(&week)?
            } else {
                text::week(&week)
            })
        }
        Cmd::Fix {
            range,
            project,
            state,
            date,
        } => {
            let done = commands::fix(
                &store,
                &Local,
                &range,
                project,
                state.map(Into::into),
                date.unwrap_or(today),
                now(),
            )?;
            text::out(&done)
        }
        Cmd::Check => commands::check(
            &store,
            &Local,
            now(),
            &mut rand::rng(),
            &mut std::io::stdin().lock(),
            &mut std::io::stdout(),
        ),
        Cmd::Project { cmd, json } => text::out(&commands::project(&store, cmd, json)?),
        Cmd::Export { format, from, to } => text::out(&commands::export(
            &store,
            &Local,
            format,
            from,
            to.unwrap_or(today),
            now(),
        )?),
        Cmd::Line => text::out(&line(&store)?),
        Cmd::Login { server } => sync::login(&mut store, server, now_ms()),
        Cmd::Logout => sync::logout(&mut store),
        Cmd::Sync => {
            let sent = sync::sync(&mut store, now_ms())?;
            text::out(&format!("Synced: {}.\n", sync::hours_text(sent.hours)))
        }
        Cmd::Demo => demo::run(&mut store),
    }
}

#[derive(Serialize, Deserialize)]
struct Line {
    date: NaiveDate,
    at_ms: i64,
    text: String,
}

/// How long a cached line is good for. The service renews it every minute.
const LINE_FRESH_MS: i64 = 3 * 60 * 1000;

/// Called by every prompt of a shell or agent, so it must not grade the day.
fn line(store: &Store) -> Result<String> {
    let cached: Option<Line> = store
        .get("line")?
        .and_then(|s| serde_json::from_str(&s).ok());
    match cached {
        Some(l)
            if l.date == Local::now().date_naive()
                && (0..LINE_FRESH_MS).contains(&(now_ms() - l.at_ms)) =>
        {
            Ok(l.text)
        }
        _ => refresh_line(store),
    }
}

fn refresh_line(store: &Store) -> Result<String> {
    let date = Local::now().date_naive();
    let (start, end) = report::day_range(&Local, date)?;
    let totals = report::totals(&report::load(store, start, end, now())?.slots);
    let text = format!(
        "ionic {} · agents {}\n",
        report::duration(totals.your_secs),
        report::duration(totals.agent_secs)
    );
    store.set(
        "line",
        &serde_json::to_string(&Line {
            date,
            at_ms: now_ms(),
            text: text.clone(),
        })?,
    )?;
    Ok(text)
}

/// Called about once a minute by the service: refreshes the status line, seals
/// and syncs. Syncing can wait up to 20 s per request on a bad network, so call
/// it off the sampling loop, with its own `Store`.
pub fn tick(store: &mut Store) -> Result<()> {
    let line = refresh_line(store).map(drop);
    let seal = seal::seal_if_due(store, now_ms() / 1000);
    let sync = sync::sync_if_due(store, now_ms());
    // Each part runs even if another failed.
    line.and(seal).and(sync)
}
