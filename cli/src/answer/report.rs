//! Day and week answers, built from graded slices. The structs are the
//! `--json` output, so treat field names as public.

use super::rules::{self, AppRules, Graded, REACH, RULES_VERSION, Slot};
use crate::model::{Block, Project, SLICE_SECS, Slice, State};
use crate::store::Store;
use anyhow::{Context, Result};
use chrono::{
    DateTime, Datelike, Days, Duration, LocalResult, NaiveDate, NaiveDateTime, SecondsFormat,
    TimeZone,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Totals {
    /// Working + Reviewing + anything confirmed.
    pub your_secs: i64,
    /// The part of `your_secs` that was estimated from prompt length.
    pub estimated_secs: i64,
    /// Not counted until confirmed.
    pub unclear_secs: i64,
    /// Time with at least one agent running.
    pub agent_secs: i64,
    /// The part of `agent_secs` when nobody was at the computer.
    pub agent_alone_secs: i64,
    /// The sum over sessions, so parallel agents add up.
    pub agent_session_secs: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectTotal {
    pub project: Option<Project>,
    pub your_secs: i64,
    pub agent_secs: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockView {
    pub start_at: String,
    pub end_at: String,
    pub secs: i64,
    #[serde(flatten)]
    pub block: Block,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Day {
    #[serde(skip)]
    pub has_events: bool,
    pub date: NaiveDate,
    pub rules: u32,
    #[serde(flatten)]
    pub totals: Totals,
    pub projects: Vec<ProjectTotal>,
    /// Runs under a minute are folded into a neighbour here, so these can
    /// differ slightly from the totals.
    pub blocks: Vec<BlockView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WeekDay {
    pub date: NaiveDate,
    #[serde(flatten)]
    pub totals: Totals,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Week {
    #[serde(skip)]
    pub has_events: bool,
    pub from: NaiveDate,
    /// Inclusive.
    pub to: NaiveDate,
    pub rules: u32,
    #[serde(flatten)]
    pub totals: Totals,
    /// The week before, up to the same day and time if this week is not over.
    pub previous: Totals,
    pub days: Vec<WeekDay>,
    pub projects: Vec<ProjectTotal>,
}

/// The first moment at or after a local time. Clocks can skip it, even midnight.
pub fn resolve<Tz: TimeZone>(tz: &Tz, mut local: NaiveDateTime) -> Result<DateTime<Tz>> {
    for _ in 0..=86400 {
        match tz.from_local_datetime(&local) {
            LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => return Ok(t),
            LocalResult::None => local += Duration::seconds(1),
        }
    }
    anyhow::bail!("{local} does not exist in this time zone")
}

/// A local day as slices, `start..end`. 23 to 25 hours long.
pub fn day_range<Tz: TimeZone>(tz: &Tz, date: NaiveDate) -> Result<(Slice, Slice)> {
    let midnight = |d: NaiveDate| -> Result<Slice> {
        Ok(resolve(tz, d.and_hms_opt(0, 0, 0).context("bad date")?)?
            .timestamp()
            .div_euclid(SLICE_SECS))
    };
    Ok((
        midnight(date)?,
        midnight(
            date.checked_add_days(Days::new(1))
                .context("that date is out of range")?,
        )?,
    ))
}

pub fn app_rules(store: &Store) -> Result<AppRules> {
    let mut stmt = store
        .conn
        .prepare_cached("SELECT app, project FROM app_rules")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    rows.map(|r| {
        let (app, project) = r?;
        Ok((rules::app_key(&app), serde_json::from_str(&project)?))
    })
    .collect()
}

/// Names the user chose, by project key. Events keep the original name.
pub fn names(store: &Store) -> Result<BTreeMap<String, String>> {
    let names: BTreeMap<String, String> = store
        .get("project_names")?
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default();
    Ok(names
        .into_iter()
        .map(|(k, v)| (crate::model::private_key(k), v))
        .collect())
}

/// Loads the evidence around a range and grades it.
pub fn load(store: &Store, start: Slice, end: Slice, now: Slice) -> Result<Graded> {
    let ms = SLICE_SECS * 1000;
    let events = store.events((start - REACH) * ms, (end + REACH) * ms)?;
    let corrections = store.corrections(start, end)?;
    let mut graded = rules::grade(&events, &corrections, &app_rules(store)?, start, end, now);
    let names = names(store)?;
    for p in &mut graded.projects {
        if let Some(name) = names.get(&p.key) {
            p.name = name.clone();
        }
        p.name = crate::model::project_label(&p.name).into();
    }
    Ok(graded)
}

pub fn totals(slots: &[Slot]) -> Totals {
    let mut t = Totals::default();
    for s in slots {
        let count = |yes: bool| if yes { SLICE_SECS } else { 0 };
        t.your_secs += count(s.state.is_yours());
        t.estimated_secs += count(s.estimated);
        t.unclear_secs += count(s.state == State::Unclear);
        t.agent_secs += count(s.running > 0);
        t.agent_alone_secs += count(s.running > 0 && s.state == State::AgentAlone);
        t.agent_session_secs += s.running as i64 * SLICE_SECS;
    }
    t
}

/// Calls `f` with each slice index and project where a turn ran, once per
/// project however many of its turns overlapped.
pub fn agent_slices(g: &Graded, mut f: impl FnMut(usize, Option<u32>)) {
    let mut done: HashMap<Option<u32>, Slice> = HashMap::new();
    // Turns are sorted by start, so one high-water mark per project is enough.
    for t in &g.turns {
        let mark = done.entry(t.project).or_insert(g.start);
        for s in t.start.max(*mark)..(t.end + 1).min(g.end()) {
            f((s - g.start) as usize, t.project);
        }
        *mark = (*mark).max(t.end + 1);
    }
}

pub fn projects(g: &Graded) -> Vec<ProjectTotal> {
    let mut sums: HashMap<Option<u32>, (i64, i64)> = HashMap::new();
    for s in g.slots.iter().filter(|s| s.state.is_yours()) {
        sums.entry(s.project).or_default().0 += SLICE_SECS;
    }
    agent_slices(g, |_, p| sums.entry(p).or_default().1 += SLICE_SECS);
    let mut out: Vec<_> = sums
        .into_iter()
        .map(|(p, (your_secs, agent_secs))| ProjectTotal {
            project: g.project(p).cloned(),
            your_secs,
            agent_secs,
        })
        .collect();
    out.sort_by(|a, b| {
        (b.your_secs, b.agent_secs, &a.project).cmp(&(a.your_secs, a.agent_secs, &b.project))
    });
    out
}

pub fn view<Tz: TimeZone>(tz: &Tz, block: Block) -> BlockView {
    let at = |s: Slice| {
        let t = DateTime::from_timestamp(s * SLICE_SECS, 0)
            .unwrap_or_default()
            .with_timezone(tz);
        t.fixed_offset().to_rfc3339_opts(SecondsFormat::Secs, false)
    };
    BlockView {
        start_at: at(block.start),
        end_at: at(block.end),
        secs: (block.end - block.start) * SLICE_SECS,
        block,
    }
}

pub fn day_of<Tz: TimeZone>(tz: &Tz, date: NaiveDate, g: &Graded) -> Day {
    Day {
        has_events: g.has_events,
        date,
        rules: RULES_VERSION,
        totals: totals(&g.slots),
        projects: projects(g),
        blocks: g
            .display_blocks()
            .into_iter()
            .map(|b| view(tz, b))
            .collect(),
    }
}

pub fn day<Tz: TimeZone>(store: &Store, tz: &Tz, date: NaiveDate, now: Slice) -> Result<Day> {
    let (start, end) = day_range(tz, date)?;
    Ok(day_of(tz, date, &load(store, start, end, now)?))
}

/// The week from Monday that contains `date`.
pub fn week<Tz: TimeZone>(store: &Store, tz: &Tz, date: NaiveDate, now: Slice) -> Result<Week> {
    let from = date - Days::new(date.weekday().num_days_from_monday() as u64);
    let (start, _) = day_range(tz, from)?;
    let (_, end) = day_range(tz, from + Days::new(6))?;
    let whole = load(store, start, end, now)?;
    let mut days = Vec::new();
    for date in from.iter_days().take(7) {
        let (a, b) = day_range(tz, date)?;
        if a >= whole.end() {
            break;
        }
        let slots = &whole.slots[(a - start) as usize..(b.min(whole.end()) - start) as usize];
        days.push(WeekDay {
            date,
            totals: totals(slots),
        });
    }

    let last = from - Days::new(7);
    let (previous_start, _) = day_range(tz, last)?;
    // The same weekday and clock time last week, so a clock change does not matter.
    let cut = if now < end {
        let local = DateTime::from_timestamp(now * SLICE_SECS, 0)
            .context("bad clock")?
            .with_timezone(tz)
            .naive_local();
        resolve(tz, local - Duration::days(7))?.timestamp() / SLICE_SECS + 1
    } else {
        start
    };
    Ok(Week {
        has_events: whole.has_events,
        from,
        to: from + Days::new(6),
        rules: RULES_VERSION,
        totals: totals(&whole.slots),
        previous: totals(
            &load(store, previous_start, cut.clamp(previous_start, start), now)?.slots,
        ),
        days,
        projects: projects(&whole),
    })
}

/// `2h 32m`, `12m`, `40s`.
pub fn duration(secs: i64) -> String {
    match secs {
        0 => "0m".into(),
        1..60 => format!("{secs}s"),
        _ if secs < 3600 => format!("{}m", secs / 60),
        _ => format!("{}h {:02}m", secs / 3600, secs / 60 % 60),
    }
}

#[cfg(test)]
mod tests;
