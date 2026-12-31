//! Commands that change or check answers, and export.

use super::report::{self, BlockView, duration};
use super::rules::{RULES_VERSION, app_key};
use super::{Format, ProjectCmd, text};
use crate::model::{Project, SLICE_SECS, Slice, State};
use crate::store::Store;
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Days, NaiveDate, NaiveTime, TimeZone};
use rand::Rng;
use rusqlite::params;
use std::fmt::Write as _;
use std::io::{BufRead, Write};

// ---- Projects ----

const RECENT_DAYS: i64 = 90;

/// Every project the user might mean, most recently used first.
pub fn known_projects(store: &Store) -> Result<Vec<Project>> {
    let since = super::now_ms() - RECENT_DAYS * 86_400_000;
    let mut stmt = store.conn.prepare_cached(
        "SELECT json_extract(json, '$.project') AS p, MAX(ts_ms) AS at FROM events
           WHERE ts_ms >= ?1 AND json LIKE '%\"project\":{%' GROUP BY p
         UNION ALL SELECT project, created_ms FROM corrections WHERE undone = 0 AND project IS NOT NULL AND project != 'null'
         UNION ALL SELECT project, 0 FROM app_rules
         ORDER BY at DESC",
    )?;
    let rows = stmt.query_map([since], |r| r.get::<_, String>(0))?;
    let names = report::names(store)?;
    let mut out: Vec<Project> = Vec::new();
    for row in rows {
        let mut project: Project = serde_json::from_str(&row?)?;
        if out.iter().all(|p| p.key != project.key) {
            if let Some(name) = names.get(&project.key) {
                project.name = name.clone();
            }
            project.name = crate::model::project_label(&project.name).into();
            out.push(project);
        }
    }
    Ok(out)
}

fn clean_name(name: &str) -> Result<String> {
    let name = text::printable(name).trim().to_string();
    ensure!(
        !name.starts_with('/') && !name.contains('\\') && !name.contains(":/"),
        "Use a project name such as beam, without a folder path."
    );
    ensure!(
        !name.is_empty(),
        "A project needs a name. Type one, such as beam."
    );
    ensure!(
        name.chars().count() <= 100,
        "That project name is too long. Use 100 characters or fewer."
    );
    ensure!(
        !name.eq_ignore_ascii_case("none"),
        "`none` means no project. Pick another name."
    );
    Ok(name)
}

/// An existing project by name, or a new one that has no folder.
pub fn project_named(store: &Store, name: &str) -> Result<Project> {
    let name = clean_name(name)?;
    let known = known_projects(store)?
        .into_iter()
        .find(|p| p.name.to_lowercase() == name.to_lowercase());
    Ok(known.unwrap_or_else(|| Project {
        key: format!("name:{}", name.to_lowercase()),
        name,
    }))
}

pub fn project(store: &Store, cmd: Option<ProjectCmd>, json: bool) -> Result<String> {
    match cmd {
        None => list_projects(store, json),
        Some(ProjectCmd::App { app, project }) => {
            let key = app_key(&app);
            ensure!(
                !key.is_empty(),
                "Name the app, such as `ionic project app Figma beam`."
            );
            let project = project_named(store, &project)?;
            store.conn.execute(
                "INSERT OR REPLACE INTO app_rules (app, project) VALUES (?1, ?2)",
                params![key, serde_json::to_string(&project)?],
            )?;
            store.unset("line")?;
            Ok(format!(
                "Time in {app} now counts towards {}, unless a prompt says otherwise.\n",
                project.name
            ))
        }
        Some(ProjectCmd::Rename { project, name }) => {
            let name = clean_name(&name)?;
            let known = known_projects(store)?;
            let find = |n: &str| {
                known
                    .iter()
                    .find(|p| p.name.to_lowercase() == n.trim().to_lowercase())
            };
            let old = find(&project).with_context(|| {
                format!("There is no project called {project}. Run `ionic project` to list them.")
            })?;
            if let Some(other) = find(&name).filter(|p| p.key != old.key) {
                bail!(
                    "There is already a project called {}. Pick another name.",
                    other.name
                );
            }
            let mut names = report::names(store)?;
            names.insert(old.key.clone(), name.clone());
            store.set("project_names", &serde_json::to_string(&names)?)?;
            Ok(format!("{} is now shown as {name}.\n", old.name))
        }
        Some(ProjectCmd::Remove { app }) => {
            let n = store
                .conn
                .execute("DELETE FROM app_rules WHERE app = ?1", [app_key(&app)])?;
            ensure!(
                n > 0,
                "{app} has no project. Run `ionic project` to see which apps do."
            );
            store.unset("line")?;
            Ok(format!(
                "Time in {app} no longer counts towards a project.\n"
            ))
        }
    }
}

fn list_projects(store: &Store, json: bool) -> Result<String> {
    let known = known_projects(store)?;
    let mut rules: Vec<(String, Project)> = report::app_rules(store)?.into_iter().collect();
    rules.sort();
    let apps = |p: &Project| {
        rules
            .iter()
            .filter(|r| r.1.key == p.key)
            .map(|r| r.0.as_str())
            .collect::<Vec<_>>()
    };
    if json {
        let list: Vec<_> = known
            .iter()
            .map(|p| serde_json::json!({ "key": p.key, "name": p.name, "apps": apps(p) }))
            .collect();
        return text::json(&list);
    }
    if known.is_empty() {
        return Ok(
            "No projects yet. They appear when you prompt an AI tool inside a folder.\n".into(),
        );
    }
    let width = known
        .iter()
        .map(|p| p.name.chars().count())
        .max()
        .unwrap_or(0)
        .max(7);
    let mut s = format!("{:<width$}  Apps\n", "Project");
    for p in &known {
        let _ = writeln!(
            s,
            "{}",
            format!(
                "{:<width$}  {}",
                text::printable(&p.name),
                apps(p).join(", ")
            )
            .trim_end()
        );
    }
    s.push_str("\nGive an app a project with `ionic project app Figma beam`.\n");
    Ok(s)
}

// ---- Corrections ----

/// Undoes the newest correction and returns its range.
pub fn undo(store: &Store) -> Result<Option<(Slice, Slice)>> {
    let Some(last) = store.corrections(i64::MIN, i64::MAX)?.pop() else {
        return Ok(None);
    };
    store
        .conn
        .execute("UPDATE corrections SET undone = 1 WHERE id = ?1", [last.id])?;
    store.unset("line")?;
    Ok(Some((last.start, last.end)))
}

pub fn correct(
    store: &Store,
    range: (Slice, Slice),
    state: Option<State>,
    project: Option<Option<Project>>,
) -> Result<()> {
    store.add_correction(range.0, range.1, state, project)?;
    store.unset("line")
}

/// Reads `10:05-10:17` on a local day. `24:00` is the end of the day.
fn parse_range<Tz: TimeZone>(tz: &Tz, range: &str, date: NaiveDate) -> Result<(Slice, Slice)> {
    let usage = || format!("{range} is not a time range. Write it like 10:05-10:17.");
    let (from, to) = range.split_once('-').with_context(usage)?;
    let time = |t: &str| NaiveTime::parse_from_str(t.trim(), "%H:%M").ok();
    let from = time(from).with_context(usage)?;
    let endpoint = |time| -> Result<Slice> {
        let local = date.and_time(time);
        let instant = tz.from_local_datetime(&local).single().with_context(||format!("{local} is skipped or repeated by a clock change. Pick a time that occurs once, or select a block in `ionic`."))?;
        Ok(instant.timestamp().div_euclid(SLICE_SECS))
    };
    let start = endpoint(from)?;
    let end = if to.trim() == "24:00" {
        report::day_range(tz, date)?.1
    } else {
        endpoint(time(to).with_context(usage)?)?
    };
    ensure!(
        end > start,
        "The end must be after the start. For time past midnight, correct each day separately."
    );
    Ok((start, end))
}

pub fn fix<Tz: TimeZone>(
    store: &Store,
    tz: &Tz,
    range: &str,
    project: Option<String>,
    state: Option<State>,
    date: NaiveDate,
    now: Slice,
) -> Result<String> {
    ensure!(
        project.is_some() || state.is_some(),
        "Say what to change with --project, --state or both."
    );
    let (start, end) = parse_range(tz, range, date)?;
    ensure!(
        end <= now + 1,
        "That time has not happened yet. Pick a range that ends before now, or add --date."
    );
    let project = match project {
        Some(p) if p.trim().eq_ignore_ascii_case("none") => Some(None),
        Some(p) => Some(Some(project_named(store, &p)?)),
        None => None,
    };
    correct(store, (start, end), state, project.clone())?;
    let mut set: Vec<String> = state
        .map(|s| text::state(s, false).to_string())
        .into_iter()
        .collect();
    set.extend(project.map(|p| p.map_or("no project".into(), |p| format!("project {}", p.name))));
    Ok(format!(
        "{} to {} on {} is now {}. To undo, open `ionic` and press u.\n",
        text::clock(tz, start),
        text::clock(tz, end),
        date.format("%a %-d %b"),
        set.join(", ")
    ))
}

// ---- Random checks ----

const CHECK_DAYS: u64 = 7;
const CHECK_BLOCKS: usize = 3;
/// Below this many answers the rate can easily be off by 20 points.
const SMALL_SAMPLE: i64 = 30;

/// Up to `n` distinct blocks. Longer blocks are likelier, so the agreement
/// rate stands for time rather than for the number of blocks.
fn pick(rng: &mut impl Rng, mut blocks: Vec<BlockView>, n: usize) -> Vec<BlockView> {
    let mut picked = Vec::new();
    while picked.len() < n && !blocks.is_empty() {
        let mut at = rng.random_range(0..blocks.iter().map(|b| b.secs).sum::<i64>());
        let i = blocks.iter().position(|b| {
            at -= b.secs;
            at < 0
        });
        picked.push(blocks.swap_remove(i.unwrap_or(0)));
    }
    picked
}

fn agreement(store: &Store) -> Result<String> {
    let (n, agreed): (i64, i64) = store.conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(agreed), 0) FROM checks WHERE rules = ?1",
        [RULES_VERSION],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if n == 0 {
        return Ok("No answers yet, so there is no accuracy figure.\n".into());
    }
    let mut s = format!(
        "You agreed with {agreed} of {n} blocks, {}%.",
        (agreed * 100 + n / 2) / n
    );
    if n < SMALL_SAMPLE {
        let _ = write!(
            s,
            " That is only a rough figure until there are {SMALL_SAMPLE} answers."
        );
    }
    s.push('\n');
    Ok(s)
}

pub fn check<Tz: TimeZone>(
    store: &Store,
    tz: &Tz,
    now: Slice,
    rng: &mut impl Rng,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<()> {
    let today = DateTime::from_timestamp(now * SLICE_SECS, 0)
        .context("bad clock")?
        .with_timezone(tz)
        .date_naive();
    let mut blocks = Vec::new();
    for date in (0..CHECK_DAYS).filter_map(|n| today.checked_sub_days(Days::new(n))) {
        blocks.extend(report::day(store, tz, date, now)?.blocks);
    }
    let mut asked = store
        .conn
        .prepare("SELECT 1 FROM checks WHERE start < ?2 AND end > ?1")?;
    // Nights would crowd out everything else, and the user's own answers need no check.
    blocks.retain(|b| b.block.state != State::Away && !b.block.corrected);
    let mut fresh = Vec::new();
    for b in blocks {
        if !asked.exists([b.block.start, b.block.end])? {
            fresh.push(b);
        }
    }
    if fresh.is_empty() {
        write!(
            out,
            "There is nothing new to check from the last {CHECK_DAYS} days. {}",
            agreement(store)?
        )?;
        return Ok(());
    }

    let mut ask = |out: &mut dyn Write, question: &str| -> Result<Option<String>> {
        write!(out, "{question} ")?;
        out.flush()?;
        let mut answer = String::new();
        Ok((input.read_line(&mut answer)? > 0).then(|| answer.trim().to_string()))
    };
    for BlockView { block: b, secs, .. } in pick(rng, fresh, CHECK_BLOCKS) {
        let day = DateTime::from_timestamp(b.start * SLICE_SECS, 0)
            .unwrap_or_default()
            .with_timezone(tz)
            .date_naive();
        writeln!(
            out,
            "\n{} {} to {}, {}\n  {}, project {}\n  {}",
            day.format("%a %-d %b"),
            text::clock(tz, b.start),
            text::clock(tz, b.end),
            duration(secs),
            text::state(b.state, b.estimated),
            text::project(b.project.as_ref()),
            text::printable(&b.why)
        )?;
        let agreed = loop {
            match ask(out, "Is that right? [y]es, [n]o, [s]kip:")?.as_deref() {
                Some("y" | "Y" | "yes") => break Some(true),
                Some("n" | "N" | "no") => break Some(false),
                Some("s" | "S" | "skip" | "") => break None,
                Some(_) => writeln!(out, "Type y, n or s.")?,
                None => {
                    writeln!(out)?;
                    return Ok(());
                }
            }
        };
        let Some(agreed) = agreed else { continue };
        store.conn.execute(
            "INSERT INTO checks (created_ms, start, end, rules, agreed) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![now * SLICE_SECS * 1000, b.start, b.end, b.rules, agreed],
        )?;
        if agreed {
            continue;
        }
        let state = loop {
            let q = "What was it? [w]orking, [r]eviewing, [a]gent alone, [x] away, Enter to keep:";
            match ask(out, q)?.as_deref() {
                Some("w" | "working") => break Some(State::Working),
                Some("r" | "reviewing") => break Some(State::Reviewing),
                Some("a" | "agent" | "agent alone") => break Some(State::AgentAlone),
                Some("x" | "away") => break Some(State::Away),
                Some("") | None => break None,
                Some(_) => writeln!(out, "Type w, r, a or x.")?,
            }
        };
        let project =
            match ask(out, "Which project? Type a name, `none`, or Enter to keep:")?.as_deref() {
                Some("none") => Some(None),
                Some("") | None => None,
                Some(name) => Some(Some(project_named(store, name)?)),
            };
        if state.is_some() || project.is_some() {
            correct(store, (b.start, b.end), state, project)?;
            writeln!(out, "Corrected.")?;
        }
    }
    write!(out, "\n{}", agreement(store)?)?;
    Ok(())
}

// ---- Export ----

pub fn export<Tz: TimeZone>(
    store: &Store,
    tz: &Tz,
    format: Format,
    from: Option<NaiveDate>,
    to: NaiveDate,
    now: Slice,
) -> Result<String> {
    let first: Option<i64> = store
        .conn
        .query_row("SELECT MIN(t) FROM (SELECT MIN(ts_ms) t FROM events UNION ALL SELECT MIN(start)*10000 FROM corrections WHERE undone=0)", [], |r| r.get(0))?;
    let from = from
        .or_else(|| {
            Some(
                DateTime::from_timestamp_millis(first?)?
                    .with_timezone(tz)
                    .date_naive(),
            )
        })
        .unwrap_or(to);
    ensure!(from <= to, "--from must not be after --to. Swap them.");
    let mut blocks = Vec::new();
    for date in from.iter_days().take_while(|d| *d <= to) {
        let (start, end) = report::day_range(tz, date)?;
        if start > now {
            break;
        }
        let graded = report::load(store, start, end, now)?;
        // Every run, so the lengths add up to the totals. Away is the rest.
        blocks.extend(
            graded
                .blocks()
                .into_iter()
                .filter(|b| b.state != State::Away)
                .map(|b| report::view(tz, b)),
        );
    }
    match format {
        Format::Json => text::json(&blocks),
        Format::Csv => {
            let mut csv = csv::Writer::from_writer(Vec::new());
            csv.write_record([
                "start",
                "end",
                "seconds",
                "state",
                "project",
                "estimated",
                "corrected",
                "why",
                "rules",
            ])?;
            for BlockView {
                start_at,
                end_at,
                secs,
                block: b,
            } in &blocks
            {
                let state = serde_json::to_value(b.state)?;
                csv.write_record([
                    start_at,
                    end_at,
                    &secs.to_string(),
                    state.as_str().unwrap_or(""),
                    &text::csv_cell(b.project.as_ref().map_or("", |p| &p.name)),
                    &b.estimated.to_string(),
                    &b.corrected.to_string(),
                    &text::csv_cell(&b.why),
                    &b.rules.to_string(),
                ])?;
            }
            Ok(String::from_utf8(csv.into_inner()?)?)
        }
    }
}

#[cfg(test)]
mod tests;
