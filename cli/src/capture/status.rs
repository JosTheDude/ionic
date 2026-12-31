//! `ionic status`: what is tracked, what isn't, and how to fix it.

use super::run::{Desktop, JOBS, Service};
use super::scan::{self, Format};
use super::{
    is_running, now_ms,
    pause::{Pauses, clock},
    probe, remote, service,
};
use crate::store::Store;
use anyhow::Result;
use serde::Serialize;

#[derive(Serialize)]
struct Source {
    name: &'static str,
    folder: Option<String>,
    found: bool,
    /// In the last 30 days, from this computer and paired servers.
    events: i64,
    last_event_ms: Option<i64>,
    format: Format,
}

#[derive(Serialize)]
struct Problem {
    problem: String,
    fix: String,
}

#[derive(Serialize)]
struct Status {
    running: bool,
    installed: bool,
    started_ms: Option<i64>,
    paused_until: Option<i64>,
    desktop: Desktop,
    desktop_last_event_ms: Option<i64>,
    sources: Vec<Source>,
    remotes: Vec<(String, remote::Remote)>,
    problems: Vec<Problem>,
}

/// A source's name as people know it.
pub fn tool(source: &str) -> &str {
    match source {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "desktop" => "Desktop",
        other => other,
    }
}

pub fn command(json: bool) -> Result<()> {
    let status = collect(&Store::open_default()?)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&status)?);
    } else {
        print(&status);
    }
    Ok(())
}

fn collect(store: &Store) -> Result<Status> {
    let now = now_ms();
    let running = is_running();
    let installed = service::installed();
    let seen = |source: &str| -> Result<(i64, Option<i64>)> {
        let mut stmt = store.conn.prepare_cached(
            "SELECT count(*), max(ts_ms) FROM events WHERE ts_ms > ?1 AND json_extract(json, '$.source') = ?2",
        )?;
        Ok(
            stmt.query_row(rusqlite::params![now - 30 * 86_400_000, source], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?,
        )
    };
    let info: Option<Service> = store
        .get("service")?
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(|_| running);
    let saved: Option<Desktop> = store
        .get("desktop")?
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(|_| running);
    let desktop = saved.unwrap_or_else(|| match probe::open() {
        Ok(p) => Desktop {
            working: true,
            detail: p.name().into(),
        },
        Err(why) => Desktop {
            working: false,
            detail: why,
        },
    });

    let mut problems = Vec::new();
    let mut problem = |problem: String, fix: &str| {
        problems.push(Problem {
            problem,
            fix: fix.into(),
        })
    };
    if !running {
        let fix = if installed {
            "Run `ionic start` to start it again."
        } else {
            "Run `ionic start`."
        };
        problem(
            "Ionic isn't running, so nothing new is recorded.".into(),
            fix,
        );
    } else if let Some(i) = info
        .as_ref()
        .filter(|i| i.version != env!("CARGO_PKG_VERSION"))
    {
        problem(
            format!("The service is still version {}.", i.version),
            "Run `ionic start` to restart it.",
        );
    }
    if !desktop.working {
        let fix = "Only AI tools are tracked here. If you work from another computer, install Ionic there and pair this one with `ionic remote add`.";
        problem(
            format!("Your apps and input can't be read: {}.", desktop.detail),
            fix,
        );
    }

    let mut sources = Vec::new();
    for name in scan::SOURCES {
        let root = scan::root(name);
        let found = root.as_ref().is_some_and(|r| r.is_dir());
        let (events, last_event_ms) = seen(name)?;
        let format = Format::load(store, name)?;
        let update = "Some time may be missing. Update Ionic; if it stays, report it with the names shown here.";
        if !format.unrecognised.is_empty() {
            let names: Vec<_> = format
                .unrecognised
                .iter()
                .map(|(k, n)| format!("{k} ({n}x)"))
                .collect();
            problem(
                format!(
                    "{} wrote something Ionic doesn't understand: {}.",
                    tool(name),
                    names.join(", ")
                ),
                update,
            );
        }
        // A few broken lines are normal: a crash or two writers at once.
        if format.malformed * 100 > format.lines {
            problem(
                format!(
                    "{} of {} {} log lines are broken.",
                    format.malformed,
                    format.lines,
                    tool(name)
                ),
                update,
            );
        }
        if format.too_long > 0 {
            problem(
                format!(
                    "{} {} log lines were too long to read.",
                    format.too_long,
                    tool(name)
                ),
                update,
            );
        }
        if format.unreadable_files > 0 {
            problem(
                format!("Some {} logs couldn't be opened.", tool(name)),
                "Check that your user can read that folder.",
            );
        }
        let folder = root.map(|r| r.display().to_string());
        sources.push(Source {
            name,
            folder,
            found,
            events,
            last_event_ms,
            format,
        });
    }
    if sources.iter().all(|s| !s.found) {
        problem(
            "No Claude Code or Codex logs were found.".into(),
            "Use one of them once, or set CLAUDE_CONFIG_DIR or CODEX_HOME if they live elsewhere.",
        );
    }

    let mut remotes = Vec::new();
    for host in remote::hosts(store)? {
        let r = remote::load(store, &host)?;
        if let Some(e) = &r.error {
            problem(format!("{host} can't be read."), e);
        }
        if r.rejected > 0 {
            problem(
                format!("{} records from {host} were not accepted.", r.rejected),
                "Update Ionic on both computers.",
            );
        }
        remotes.push((host, r));
    }
    if running {
        for job in JOBS {
            if let Some(e) = store.get(&format!("error:{job}"))? {
                problem(
                    format!("The {job} part of the service is failing: {e}."),
                    "It keeps trying. If it stays, run `ionic start` to restart it.",
                );
            }
        }
    }

    Ok(Status {
        running,
        installed,
        started_ms: info.map(|i| i.started_ms),
        paused_until: Pauses::load(store)?.until(now),
        desktop,
        desktop_last_event_ms: seen("desktop")?.1,
        sources,
        remotes,
        problems,
    })
}

fn print(s: &Status) {
    let last = |ms: Option<i64>| {
        ms.map_or_else(|| "nothing yet".into(), |ms| format!("last {}", clock(ms)))
    };
    let service = match (s.started_ms, s.running) {
        (Some(ms), _) => format!("running since {}", clock(ms)),
        (None, true) => "running".into(),
        (None, false) => "not running".into(),
    };
    println!(
        "{:<12} {service}{}",
        "Service",
        if s.installed { ", starts at login" } else { "" }
    );
    if let Some(until) = s.paused_until {
        println!(
            "{:<12} until {}. End it with `ionic resume`.",
            "Paused",
            clock(until)
        );
    }
    let desktop = if s.desktop.working {
        s.desktop.detail.as_str()
    } else {
        "not tracked"
    };
    println!(
        "{:<12} {desktop}, {}",
        "Desktop",
        last(s.desktop_last_event_ms)
    );
    for source in &s.sources {
        let found = if source.found {
            ""
        } else {
            "no logs on this computer, "
        };
        println!(
            "{:<12} {found}{} events in 30 days, {}",
            tool(source.name),
            source.events,
            last(source.last_event_ms)
        );
    }
    for (host, r) in &s.remotes {
        println!("{:<12} {host}: {}", "Server", remote::describe(r));
    }
    for p in &s.problems {
        println!("\n! {}\n  {}", p.problem, p.fix);
    }
}
