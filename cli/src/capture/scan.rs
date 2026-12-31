//! Reads what is new in the session logs since last time.

use super::project::Resolver;
use super::turns::{Fact, Machine, Session};
use super::{Line, claude, codex, lock_file, now_ms, pause::Pauses};
use crate::model::Kind;
use crate::store::Store;
use anyhow::{Context, Result};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const BACKFILL_MS: i64 = 30 * 86_400_000;
/// Longer lines are skipped and counted. The longest real one seen is 3 MB.
const MAX_LINE: usize = 32 << 20;

pub const SOURCES: [&str; 2] = ["claude", "codex"];

pub fn root(source: &str) -> Option<PathBuf> {
    if source == "claude" {
        claude::root()
    } else {
        codex::root()
    }
}

/// How far a file has been read.
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct Position {
    offset: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    codex: Option<codex::Context>,
}

/// How well this version of Ionic understands a tool's logs.
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Format {
    /// Counts start over when Ionic changes, since it may understand more.
    version: String,
    pub lines: u64,
    pub malformed: u64,
    pub too_long: u64,
    pub unreadable_files: u64,
    pub unrecognised: BTreeMap<String, u64>,
    pub new_types: BTreeMap<String, u64>,
}

impl Format {
    pub fn load(store: &Store, source: &str) -> Result<Self> {
        let version = env!("CARGO_PKG_VERSION");
        let saved = store
            .get(&format!("format:{source}"))?
            .and_then(|s| serde_json::from_str::<Format>(&s).ok());
        Ok(saved
            .filter(|f| f.version == version)
            .unwrap_or_else(|| Format {
                version: version.into(),
                ..Format::default()
            }))
    }

    fn count(&mut self, line: Line) {
        self.lines += 1;
        let (map, name) = match line {
            Line::Read | Line::Ignored => return,
            Line::Malformed => {
                self.malformed += 1;
                return;
            }
            Line::NewType(name) => (&mut self.new_types, name),
            Line::Unrecognised(name) => (&mut self.unrecognised, name),
        };
        if map.len() < 50 || map.contains_key(&name) {
            *map.entry(name).or_default() += 1;
        }
    }
}

/// Counts of events that were new.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub struct Added {
    pub events: u64,
    pub typed: u64,
    pub app: u64,
    pub auto: u64,
    pub turns: u64,
    pub line_changes: u64,
}

pub fn command(json: bool) -> Result<()> {
    let mut store = Store::open_default()?;
    let added = scan(&mut store)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&added)?);
        return Ok(());
    }
    for (source, a) in &added {
        println!(
            "{:<12} {} new events: {} turns, {} prompts ({} typed, {} through an app, {} automatic)",
            super::status::tool(source),
            a.events,
            a.turns,
            a.typed + a.app + a.auto,
            a.typed,
            a.app,
            a.auto
        );
    }
    Ok(())
}

pub fn scan(store: &mut Store) -> Result<BTreeMap<&'static str, Added>> {
    // `ionic scan` may run while the service does. Both reading the same rows
    // is harmless, but they must not overwrite each other's positions.
    let lock = lock_file("scan.lock")?;
    lock.lock()?;
    let roots = SOURCES.map(|s| (s, root(s)));
    scan_roots(store, &roots, now_ms())
}

fn scan_roots(
    store: &mut Store,
    roots: &[(&'static str, Option<PathBuf>)],
    now: i64,
) -> Result<BTreeMap<&'static str, Added>> {
    let since = match store.get("since")?.and_then(|s| s.parse().ok()) {
        Some(since) => since,
        None => {
            store.set("since", &(now - BACKFILL_MS).to_string())?;
            now - BACKFILL_MS
        }
    };
    let mut added = BTreeMap::new();
    for (source, root) in roots {
        let result = match root {
            Some(root) if root.is_dir() => one_source(store, source, root, since, now)?,
            _ => Added::default(),
        };
        added.insert(*source, result);
    }
    Ok(added)
}

fn one_source(
    store: &mut Store,
    source: &'static str,
    root: &Path,
    since: i64,
    now: i64,
) -> Result<Added> {
    let machine = store.machine()?;
    let pauses = Pauses::load(store)?;
    let before = Format::load(store, source)?;
    let mut format = before.clone();
    let mut projects = Resolver::load(store, &machine)?;
    let prefix = format!("pos:{source}:");
    let mut known = positions(store, &prefix)?;

    let mut files = Vec::new();
    list(root, &mut files);
    let mut facts = Vec::new();
    let mut moved: Vec<(String, Position)> = Vec::new();
    for path in files {
        let key = path.to_string_lossy().into_owned();
        let old = known.remove(&key);
        let Ok(meta) = path.metadata() else { continue };
        if old.as_ref().is_some_and(|p| p.offset == meta.len())
            || (old.is_none() && too_old(&meta, since))
        {
            continue;
        }
        let mut pos = old.clone().unwrap_or_default();
        match read_file(
            &path,
            meta.len(),
            &mut pos,
            source,
            since,
            &mut projects,
            &mut facts,
            &mut format,
        ) {
            Ok(()) if old.as_ref() != Some(&pos) => moved.push((key, pos)),
            Ok(()) => {}
            Err(_) => format.unreadable_files += 1,
        }
    }

    let mut sessions: HashMap<String, Vec<Fact>> = HashMap::new();
    for f in facts {
        sessions.entry(f.session.clone()).or_default().push(f);
    }
    for id in waiting(store, source)? {
        sessions.entry(id).or_default();
    }
    let mut sessions: Vec<_> = sessions.into_iter().collect();
    for (_, facts) in &mut sessions {
        // A session's subagents write to their own files.
        facts.sort_by_key(|f| f.ts);
    }
    sessions
        .sort_by(|a, b| (a.1.first().map(|f| f.ts), &a.0).cmp(&(b.1.first().map(|f| f.ts), &b.0)));

    let mut events = Vec::new();
    let mut states = Vec::new();
    {
        let skip = |ts: i64| ts < since || pauses.covers(ts);
        let batch: RefCell<HashMap<String, String>> = RefCell::default();
        let recorded_by = |uniq: &str| {
            batch.borrow().get(uniq).cloned().or_else(|| {
                let sql = "SELECT json_extract(json, '$.session') FROM events WHERE uniq = ?1";
                store
                    .conn
                    .prepare_cached(sql)
                    .ok()?
                    .query_row([uniq], |r| r.get(0))
                    .optional()
                    .ok()?
            })
        };
        for (id, facts) in sessions {
            let key = format!("session:{source}:{id}");
            let old: Option<Session> = store.get(&key)?.and_then(|s| serde_json::from_str(&s).ok());
            let mut state = old.clone().unwrap_or_default();
            let mut m = Machine {
                source,
                machine: &machine,
                skip: &skip,
                recorded_by: &recorded_by,
                out: Vec::new(),
            };
            m.run(&mut state, &facts, now);
            if facts.is_empty() {
                m.settle(&mut state, &id, now);
            }
            for e in &m.out {
                if let Kind::TurnStart { session, .. } = &e.kind {
                    batch.borrow_mut().insert(e.uniq.clone(), session.clone());
                }
            }
            events.append(&mut m.out);
            if old.as_ref() != Some(&state) {
                states.push((key, serde_json::to_string(&state)?));
            }
        }
    }

    events.sort_by_key(|e| e.ts_ms);
    let last_id = max_id(store)?;
    store.add_events(&events)?;
    // Events first: if this is cut short, the same rows are read again and
    // their ids make that a no-op.
    let tx = store.conn.unchecked_transaction()?;
    projects.save(store)?;
    for (key, state) in states {
        store.set(&key, &state)?;
    }
    for (path, pos) in moved {
        store.set(&format!("{prefix}{path}"), &serde_json::to_string(&pos)?)?;
    }
    for path in known.keys().filter(|p| !Path::new(p).exists()) {
        store.unset(&format!("{prefix}{path}"))?;
    }
    if format != before {
        store.set(
            &format!("format:{source}"),
            &serde_json::to_string(&format)?,
        )?;
    }
    tx.commit()?;
    count_since(store, source, last_id)
}

fn too_old(meta: &std::fs::Metadata, since: i64) -> bool {
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    modified.is_some_and(|t| (t.as_millis() as i64) < since)
}

fn max_id(store: &Store) -> Result<i64> {
    Ok(store
        .conn
        .query_row("SELECT coalesce(max(id), 0) FROM events", [], |r| r.get(0))?)
}

fn count_since(store: &Store, source: &str, id: i64) -> Result<Added> {
    let mut stmt = store.conn.prepare_cached(
        "SELECT json_extract(json, '$.kind'), json_extract(json, '$.origin'), count(*) FROM events
         WHERE id > ?1 AND json_extract(json, '$.source') = ?2 GROUP BY 1, 2",
    )?;
    let mut a = Added::default();
    let mut rows = stmt.query(rusqlite::params![id, source])?;
    while let Some(r) = rows.next()? {
        let (kind, origin, n) = (
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, i64>(2)? as u64,
        );
        a.events += n;
        match (kind.as_str(), origin.as_deref()) {
            ("prompt", Some("typed")) => a.typed += n,
            ("prompt", Some("app")) => a.app += n,
            ("prompt", _) => a.auto += n,
            ("turn_start", _) => a.turns += n,
            ("lines", _) => a.line_changes += n,
            _ => {}
        }
    }
    Ok(a)
}

fn positions(store: &Store, prefix: &str) -> Result<HashMap<String, Position>> {
    let mut stmt = store
        .conn
        .prepare_cached("SELECT substr(key, ?2), value FROM kv WHERE key GLOB ?1 || '*'")?;
    let rows = stmt.query_map(rusqlite::params![prefix, prefix.len() + 1], |r| {
        Ok((r.get(0)?, r.get::<_, String>(1)?))
    })?;
    let mut out = HashMap::new();
    for row in rows {
        let (path, json) = row?;
        out.insert(path, serde_json::from_str(&json).unwrap_or_default());
    }
    Ok(out)
}

/// Sessions whose last reply looked complete but could still have grown.
fn waiting(store: &Store, source: &str) -> Result<Vec<String>> {
    let prefix = format!("session:{source}:");
    let mut stmt = store.conn.prepare_cached(
        "SELECT substr(key, ?2) FROM kv WHERE key GLOB ?1 || '*' AND value LIKE '%\"pending\":[%'",
    )?;
    let rows = stmt.query_map(rusqlite::params![prefix, prefix.len() + 1], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn list(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        // Links are not followed: one could lead back here, or out of the logs.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            list(&path, out);
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn read_file(
    path: &Path,
    len: u64,
    pos: &mut Position,
    source: &str,
    since: i64,
    projects: &mut Resolver,
    out: &mut Vec<Fact>,
    format: &mut Format,
) -> Result<()> {
    let mut file = File::open(path)?;
    if pos.offset > 0 {
        // We always stop just after a newline. Anything else there means the
        // file was cut or rewritten, so start again; event ids prevent repeats.
        let mut last = [0u8];
        let same = len >= pos.offset && {
            file.seek(SeekFrom::Start(pos.offset - 1))?;
            file.read_exact(&mut last).is_ok() && last[0] == b'\n'
        };
        if !same {
            *pos = Position::default();
        }
    }
    file.seek(SeekFrom::Start(pos.offset))?;

    let mut ctx = pos.codex.take().unwrap_or_default();
    let mut from = out.len();
    let mut last_activity = i64::MIN;
    let read = lines(BufReader::with_capacity(1 << 16, file), |line| {
        let Some(line) = line else {
            format.lines += 1;
            format.too_long += 1;
            return;
        };
        if line.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        let result = if source == "claude" {
            claude::read(line, projects, out)
        } else {
            codex::read(line, &mut ctx, projects, out)
        };
        format.count(result);
        thin(out, &mut from, &mut last_activity, since);
    });
    if source == "codex" {
        pos.codex = Some(ctx);
    }
    pos.offset += read.context("reading a log")?;
    Ok(())
}

/// Drops facts that can't change the result, so a month of logs stays small:
/// anything before tracking began, and activity repeated within 20 seconds.
fn thin(out: &mut Vec<Fact>, from: &mut usize, last_activity: &mut i64, since: i64) {
    use super::turns::What;
    let mut keep = *from;
    for i in *from..out.len() {
        let f = &out[i];
        let repeat = match &f.what {
            What::Activity {
                opens: true,
                reply: None,
            } => {
                let repeat = (0..20_000).contains(&f.ts.saturating_sub(*last_activity));
                if !repeat {
                    *last_activity = f.ts;
                }
                repeat
            }
            What::Activity { opens: false, .. } => {
                (0..20_000).contains(&f.ts.saturating_sub(*last_activity))
            }
            What::Activity { .. } => false,
            _ => {
                *last_activity = i64::MIN;
                false
            }
        };
        if f.ts >= since && !repeat {
            out.swap(keep, i);
            keep += 1;
        }
    }
    out.truncate(keep);
    *from = keep;
}

/// Calls `each` for every complete line (`None` for one that is too long) and
/// returns how many bytes those lines took. A half-written last line is left
/// for next time.
fn lines(mut input: impl BufRead, mut each: impl FnMut(Option<&[u8]>)) -> std::io::Result<u64> {
    let (mut done, mut length, mut line) = (0u64, 0u64, Vec::new());
    loop {
        let chunk = input.fill_buf()?;
        if chunk.is_empty() {
            return Ok(done);
        }
        let newline = chunk.iter().position(|b| *b == b'\n');
        let part = &chunk[..newline.unwrap_or(chunk.len())];
        length += part.len() as u64;
        let fits = length <= MAX_LINE as u64;
        // Most lines sit whole in the buffer and need no copy.
        let whole = newline.is_some() && line.is_empty() && fits;
        if whole {
            each(Some(part));
        } else if fits {
            line.extend_from_slice(part);
        } else {
            line = Vec::new();
        }
        if newline.is_some() {
            if !whole {
                each(fits.then_some(&line[..]));
                line.clear();
                line.shrink_to(1 << 20);
            }
            done += length + 1;
            length = 0;
        }
        let used = part.len() + usize::from(newline.is_some());
        input.consume(used);
    }
}

#[cfg(test)]
mod tests;
