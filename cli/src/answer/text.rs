//! Plain output: words, tables, JSON and CSV cells.

use super::report::{BlockView, Day, ProjectTotal, Totals, Week, duration};
use crate::model::{Block, Project, SLICE_SECS, Slice, State};
use anyhow::Result;
use chrono::{DateTime, Local, TimeZone};
use serde::Serialize;
use std::fmt::Write as _;
use std::io::Write as _;

/// Prints without failing when the reader stops early, as in `ionic | head`.
pub fn out(text: &str) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|_| stdout.flush())
    {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}

pub fn json(value: &impl Serialize) -> Result<String> {
    Ok(serde_json::to_string_pretty(value)? + "\n")
}

pub fn state(state: State, estimated: bool) -> &'static str {
    match state {
        State::Working if estimated => "Estimated",
        State::Working => "Working",
        State::Reviewing => "Reviewing",
        State::Unclear => "Unclear",
        State::AgentAlone => "Agent alone",
        State::Away => "Away",
    }
}

pub fn clock<Tz: TimeZone>(tz: &Tz, slice: Slice) -> String {
    let t = DateTime::from_timestamp(slice * SLICE_SECS, 0).unwrap_or_default();
    t.with_timezone(tz)
        .naive_local()
        .format("%H:%M")
        .to_string()
}

/// Names come from folders and window managers, so they may hold anything.
pub fn printable(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

pub fn project(p: Option<&Project>) -> String {
    p.map_or_else(|| "–".into(), |p| printable(&p.name))
}

pub fn summary(t: &Totals) -> String {
    let mut s = format!(
        "Your time {}, agent time {}",
        duration(t.your_secs),
        duration(t.agent_secs)
    );
    if t.agent_alone_secs > 0 {
        let _ = write!(s, " ({} alone)", duration(t.agent_alone_secs));
    }
    s.push_str(".\n");
    if t.agent_session_secs > t.agent_secs {
        let _ = writeln!(
            s,
            "Agents add up to {} across sessions.",
            duration(t.agent_session_secs)
        );
    }
    if t.unclear_secs > 0 {
        let _ = writeln!(
            s,
            "{} is unclear and not counted.",
            duration(t.unclear_secs)
        );
    }
    if t.estimated_secs > 0 {
        let _ = writeln!(
            s,
            "{} of your time is estimated from prompt length.",
            duration(t.estimated_secs)
        );
    }
    s
}

/// The blocks worth listing: the empty hours before and after are left out.
pub fn trim_away(blocks: &[BlockView]) -> &[BlockView] {
    let busy = |b: &BlockView| b.block.state != State::Away || b.block.corrected;
    let Some(first) = blocks.iter().position(busy) else {
        return &[];
    };
    let last = blocks.iter().rposition(busy).unwrap_or(first);
    &blocks[first..=last]
}

fn pad(text: &str, width: usize) -> String {
    format!("{text:<width$}")
}

pub fn short_activity(t: &Totals, today: bool, has_events: bool) -> Option<&'static str> {
    match (t.your_secs + t.unclear_secs + t.agent_alone_secs).max(t.agent_secs) {
        0 if has_events && today => Some("Recording has started. No activity counted yet."),
        0 if has_events => Some("No activity counted on this day."),
        0 => None,
        1..60 if today => Some("Recording has started. There is under a minute so far."),
        1..60 => Some("There was under a minute of activity on this day."),
        _ => Some("Each stretch was under a minute, so none is listed."),
    }
}

pub fn day<Tz: TimeZone>(day: &Day, tz: &Tz) -> String {
    let mut s = format!("{}\n\n", day.date.format("%a %-d %b %Y"));
    let blocks = trim_away(&day.blocks);
    if blocks.is_empty() {
        if let Some(note) = short_activity(
            &day.totals,
            day.date == Local::now().with_timezone(tz).date_naive(),
            day.has_events,
        ) {
            return format!("{s}{note}\n{}", summary(&day.totals));
        }
        s.push_str("Nothing recorded. Run `ionic status` to see what is tracked.\n");
        return s;
    }
    s.push_str(&summary(&day.totals));
    let names: Vec<String> = blocks
        .iter()
        .map(|b| project(b.block.project.as_ref()))
        .collect();
    let width = names
        .iter()
        .map(|n| n.chars().count())
        .max()
        .unwrap_or(0)
        .max(7);
    let _ = writeln!(
        s,
        "\nStart  End    State        {}  Length   Why",
        pad("Project", width)
    );
    for (
        BlockView {
            block:
                Block {
                    start,
                    end,
                    state: st,
                    estimated,
                    why,
                    ..
                },
            secs,
            ..
        },
        name,
    ) in blocks.iter().zip(&names)
    {
        let _ = writeln!(
            s,
            "{}  {}  {:<11}  {}  {:>7}  {}",
            clock(tz, *start),
            clock(tz, *end),
            state(*st, *estimated),
            pad(name, width),
            duration(*secs),
            printable(why)
        );
    }
    s.push('\n');
    s.push_str(&projects(&day.projects));
    s
}

fn projects(list: &[ProjectTotal]) -> String {
    let name = |p: &ProjectTotal| {
        p.project
            .as_ref()
            .map_or("No project".into(), |p| printable(&p.name))
    };
    let width = list
        .iter()
        .map(|p| name(p).chars().count())
        .max()
        .unwrap_or(0)
        .max(7);
    let mut s = format!("{}  Your time  Agent time\n", pad("Project", width));
    for p in list {
        let _ = writeln!(
            s,
            "{}  {:>9}  {:>10}",
            pad(&name(p), width),
            duration(p.your_secs),
            duration(p.agent_secs)
        );
    }
    s
}

pub fn week(w: &Week) -> String {
    let mut s = format!(
        "{} to {}\n\n",
        w.from.format("%a %-d %b"),
        w.to.format("%a %-d %b %Y")
    );
    s.push_str(&summary(&w.totals));
    let over = w.days.len() == 7 && w.to < Local::now().date_naive();
    let _ = writeln!(
        s,
        "The week before{}: your time {}, agent time {}.\n",
        if over { "" } else { ", up to the same point" },
        duration(w.previous.your_secs),
        duration(w.previous.agent_secs)
    );
    const BAR: i64 = 24;
    let most = w
        .days
        .iter()
        .map(|d| d.totals.your_secs.max(d.totals.agent_secs))
        .max()
        .unwrap_or(0)
        .max(1);
    let bar = |secs: i64, fill: &str| {
        let n = if secs == 0 {
            0
        } else {
            (secs * BAR / most).max(1) as usize
        };
        pad(&fill.repeat(n), BAR as usize)
    };
    for d in &w.days {
        let _ = writeln!(
            s,
            "{}  you     {}  {:>7}",
            d.date.format("%a"),
            bar(d.totals.your_secs, "█"),
            duration(d.totals.your_secs)
        );
        let _ = writeln!(
            s,
            "     agents  {}  {:>7}",
            bar(d.totals.agent_secs, "░"),
            duration(d.totals.agent_secs)
        );
    }
    s.push('\n');
    if w.projects.is_empty() && short_activity(&w.totals, false, w.has_events).is_none() {
        s.push_str("Nothing recorded this week. Run `ionic status` to see what is tracked.\n");
    } else if !w.projects.is_empty() {
        s.push_str(&projects(&w.projects));
    }
    s
}

/// Spreadsheets run a cell that starts with one of these as a formula.
pub fn csv_cell(text: &str) -> String {
    let risky = |c: char| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r' | '\n');
    if text.trim_start_matches(' ').starts_with(risky) {
        format!("'{text}")
    } else {
        text.into()
    }
}
