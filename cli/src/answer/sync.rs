//! Optional sync. Sends which slices counted, project names and fingerprints.
//! The Sync API section of docs/mvp.md is the contract.

use super::report::{self, agent_slices};
use super::rules::{Graded, RULES_VERSION};
use super::seal::hex;
use crate::model::{Slice, slice_of};
use crate::store::Store;
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::Duration;

/// To be set at launch.
const DEFAULT_SERVER: &str = "https://ionic.barnav.pizza";

const SLICES_PER_HOUR: Slice = 360;
const MASK_BYTES: usize = 45;
const MAX_HOURS: usize = 200;
/// Under the server's 2 MB, leaving room for the rest of the request.
const MAX_BYTES: usize = 1_800_000;
const MAX_SEALS: usize = 500;
const BACKOFF_FIRST_SECS: i64 = 60;
const BACKOFF_MAX_SECS: i64 = 3600;
const SIGNED_OUT: &str = "This computer is signed out. Run `ionic login` to sync again.";

/// No `Debug`, so the token cannot end up in a message by accident.
#[derive(Serialize, Deserialize)]
struct Login {
    server: String,
    token: String,
    handle: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ProjectHour {
    key: String,
    name: String,
    you: String,
    agent: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Hour {
    hour: i64,
    rules: u32,
    projects: Vec<ProjectHour>,
}

#[derive(Debug)]
enum Failure {
    Unconfirmed,
    Network(String),
    Api {
        status: u16,
        code: String,
        retry: Option<i64>,
    },
}

impl std::error::Error for Failure {}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Failure::Unconfirmed => {
                f.write_str("The server did not confirm the upload. Run `ionic sync` to retry.")
            }
            Failure::Network(host) => {
                write!(
                    f,
                    "Could not reach {host}. Check your connection, then try again; nothing was lost."
                )
            }
            Failure::Api { status: 401, .. } => f.write_str(SIGNED_OUT),
            Failure::Api {
                status: 409, code, ..
            } if code == "device_mismatch" => f.write_str(
                "This sign-in belongs to another device. Run `ionic logout`, then `ionic login`.",
            ),
            Failure::Api {
                status: 429,
                retry: Some(seconds),
                ..
            } => write!(
                f,
                "Too many requests. Wait {seconds} seconds before trying again."
            ),
            Failure::Api { status: 400, code, .. } if code == "hour_in_future" => f.write_str(
                "An hour is in the future. Check this computer's clock, then run `ionic sync` again.",
            ),
            Failure::Api { status: 400, code, .. } if code == "invalid_request" => f.write_str(
                "The server couldn't read the request. Check for an Ionic update and try again.",
            ),
            Failure::Api { status: 413, .. } => f.write_str(
                "The request is too large. Check for an Ionic update or contact the server operator.",
            ),
            Failure::Api { status: 500, code, .. } if code == "server_error" => f.write_str(
                "The server had an error (500). Try again later.",
            ),
            Failure::Api { status, .. } => {
                write!(
                    f,
                    "The server refused with {status}. Try `ionic sync` again later."
                )
            }
        }
    }
}

// ---- Login file ----

/// Beside the database, so a test or demo folder has its own login.
fn login_path(store: &Store) -> Result<PathBuf> {
    let db = store.conn.path().context("the database has no folder")?;
    Ok(PathBuf::from(db).with_file_name("login.json"))
}

fn read_login(store: &Store) -> Result<Option<Login>> {
    match std::fs::read(login_path(store)?) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes).ok().context(
            "The saved login is damaged. Run `ionic logout`, then `ionic login`.",
        )?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("reading the saved login"),
    }
}

fn write_login(store: &Store, login: &Login) -> Result<()> {
    use std::io::Write;
    let path = login_path(store)?;
    let temp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&temp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp).context("saving the login")?;
    file.write_all(&serde_json::to_vec(login)?)?;
    file.sync_all()?;
    std::fs::rename(&temp, &path)?;
    Ok(())
}

// ---- HTTP ----

/// Returns the address without a trailing slash, or refuses it.
fn check_server(url: &str) -> Result<String> {
    let url = url.trim().trim_end_matches('/');
    let uri: ureq::http::Uri = url
        .parse()
        .ok()
        .with_context(|| "Use the https address shown on your Ionic dashboard.")?;
    let host = uri.host().unwrap_or("");
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    if host.is_empty()
        || url.contains('@')
        || uri.path() != "/"
        || uri.query().is_some()
        || !(uri.scheme_str() == Some("https") || local && uri.scheme_str() == Some("http"))
    {
        bail!("Use an https server address without credentials, a path or a query.");
    }
    Ok(url.to_string())
}

struct Api {
    agent: ureq::Agent,
    server: String,
    token: Option<String>,
}

impl Api {
    fn new(server: &str, token: Option<String>) -> Result<Self> {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            // A redirect could lead off https, and this API never sends one.
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(concat!("ionic/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Ok(Self {
            agent,
            server: check_server(server)?,
            token,
        })
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value), Failure> {
        let network = |_| Failure::Network(self.server.clone());
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.server));
        if let Some(token) = &self.token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let response = match body {
            Some(body) => {
                let request = request
                    .header("content-type", "application/json")
                    .body(body.to_string());
                self.agent
                    .run(request.map_err(|_| Failure::Network(self.server.clone()))?)
            }
            None => self.agent.run(
                request
                    .body(())
                    .map_err(|_| Failure::Network(self.server.clone()))?,
            ),
        };
        let mut response = response.map_err(network)?;
        let status = response.status().as_u16();
        let body: Value = response.body_mut().read_json().unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok((status, body));
        }
        let text = |key: &str| printable(body["error"][key].as_str().unwrap_or(""));
        let retry = response
            .headers()
            .get("retry-after")
            .and_then(|h| h.to_str().ok()?.parse::<i64>().ok())
            .filter(|s| *s > 0);
        Err(Failure::Api {
            status,
            code: text("code"),
            retry,
        })
    }
}

/// Server text goes to the terminal, so it must not carry escape codes.
fn printable(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(300).collect()
}

// ---- What to send ----

fn sha256_hex(data: impl AsRef<[u8]>) -> String {
    hex(&Sha256::digest(data))
}

/// The upload for every hour in the range, including empty ones. The range must
/// start on a full hour.
fn hours_of(g: &Graded) -> BTreeMap<i64, Hour> {
    type Masks = ([u8; MASK_BYTES], [u8; MASK_BYTES]);
    let mut masks: HashMap<(i64, Option<u32>), Masks> = HashMap::new();
    let place = |i: usize| {
        let s = g.start + i as Slice;
        let bit = s.rem_euclid(SLICES_PER_HOUR) as usize;
        (s.div_euclid(SLICES_PER_HOUR), bit / 8, 1u8 << (bit % 8))
    };
    for (i, slot) in g
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.state.is_yours())
    {
        let (hour, byte, bit) = place(i);
        masks
            .entry((hour, slot.project))
            .or_insert(([0; MASK_BYTES], [0; MASK_BYTES]))
            .0[byte] |= bit;
    }
    agent_slices(g, |i, project| {
        let (hour, byte, bit) = place(i);
        masks
            .entry((hour, project))
            .or_insert(([0; MASK_BYTES], [0; MASK_BYTES]))
            .1[byte] |= bit;
    });
    let empty = |hour| Hour {
        hour,
        rules: RULES_VERSION,
        projects: Vec::new(),
    };
    let mut hours: BTreeMap<i64, Hour> = (g.start.div_euclid(SLICES_PER_HOUR)
        ..(g.end() + SLICES_PER_HOUR - 1).div_euclid(SLICES_PER_HOUR))
        .map(|h| (h, empty(h)))
        .collect();
    for ((hour, project), (you, agent)) in masks {
        let (key, name) = g.project(project).map_or_else(Default::default, |p| {
            (
                sha256_hex(&p.key),
                crate::model::project_label(&p.name)
                    .chars()
                    .take(100)
                    .collect(),
            )
        });
        let entry = ProjectHour {
            key,
            name,
            you: STANDARD.encode(you),
            agent: STANDARD.encode(agent),
        };
        hours
            .entry(hour)
            .or_insert_with(|| empty(hour))
            .projects
            .push(entry);
    }
    for h in hours.values_mut() {
        h.projects.sort_by(|a, b| a.key.cmp(&b.key));
    }
    hours
}

/// What has already been taken into account by a finished sync.
#[derive(Default, PartialEq, Serialize, Deserialize)]
struct Seen {
    #[serde(default)]
    hour: Option<i64>,
    event_id: i64,
    /// Active corrections as `(id, start, end)`. Undoing one removes it.
    corrections: BTreeSet<(i64, Slice, Slice)>,
    /// Anything that can change every hour: rules, app rules, project names.
    settings: String,
}

fn seen_now(store: &Store) -> Result<Seen> {
    let event_id = store
        .conn
        .query_row("SELECT COALESCE(MAX(id), 0) FROM events", [], |r| r.get(0))?;
    let corrections = store
        .corrections(i64::MIN, i64::MAX)?
        .iter()
        .map(|c| (c.id, c.start, c.end))
        .collect();
    let apps: BTreeMap<_, _> = report::app_rules(store)?.into_iter().collect();
    let settings = sha256_hex(serde_json::to_vec(&(
        RULES_VERSION,
        apps,
        report::names(store)?,
    ))?);
    Ok(Seen {
        hour: None,
        event_id,
        corrections,
        settings,
    })
}

/// Hours whose answer may have changed since `old`, as merged `from..to` ranges.
fn dirty(store: &Store, old: Option<&Seen>, new: &Seen, now: Slice) -> Result<Vec<(i64, i64)>> {
    let this_hour = now.div_euclid(SLICES_PER_HOUR);
    let mut ranges: Vec<(i64, i64)> = Vec::new();
    match old.filter(|o| o.settings == new.settings) {
        None => {
            let first: Option<i64> =
                store
                    .conn
                    .query_row("SELECT MIN(t) FROM (SELECT MIN(ts_ms) t FROM events UNION ALL SELECT MIN(hour)*3600000 FROM uploaded_hours)", [], |r| r.get(0))?;
            let first = first
                .map(slice_of)
                .into_iter()
                .chain(new.corrections.iter().map(|c| c.1))
                .min();
            // One hour of margin: a prompt can count the minutes before it.
            ranges.extend(first.map(|s| (s.div_euclid(SLICES_PER_HOUR) - 1, this_hour + 1)));
        }
        Some(old) => {
            // Time passing can finish a reading window without any new event.
            ranges.push((
                old.hour.unwrap_or(this_hour).min(this_hour) - 1,
                this_hour + 1,
            ));
            let mut stmt = store.conn.prepare_cached(
                "SELECT DISTINCT ts_ms / 3600000, json LIKE '%\"kind\":\"desktop\"%' FROM events WHERE id > ?1",
            )?;
            let rows = stmt.query_map([old.event_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?))
            })?;
            for row in rows {
                let (hour, desktop) = row?;
                // Desktop evidence acts within minutes; a turn can last a day.
                let reach = if desktop { 1 } else { 24 };
                ranges.push((hour - reach, hour + reach + 1));
            }
            for (_, start, end) in old.corrections.symmetric_difference(&new.corrections) {
                ranges.push((
                    start.div_euclid(SLICES_PER_HOUR),
                    (end - 1).div_euclid(SLICES_PER_HOUR) + 1,
                ));
            }
        }
    }
    ranges.sort_unstable();
    let mut merged: Vec<(i64, i64)> = Vec::new();
    for (from, to) in ranges {
        let to = to.min(this_hour + 1);
        match merged.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ if from < to => merged.push((from, to)),
            _ => {}
        }
    }
    Ok(merged)
}

#[derive(Debug, Default, PartialEq)]
pub struct Sent {
    pub hours: usize,
    pub seals: usize,
}

struct Upload<'a> {
    store: &'a mut Store,
    api: &'a Api,
    device: Value,
    tz: String,
    batch: Vec<(Hour, String)>,
    bytes: usize,
    sent: usize,
}

impl Upload<'_> {
    fn put(&self, hours: &[&Hour], seals: &[Value]) -> Result<(), Failure> {
        let body = json!({ "device": self.device, "tz": self.tz, "hours": hours, "seals": seals });
        let (status, ack) = self.api.call("PUT", "/api/v1/sync", Some(&body))?;
        if status != 200
            || ack["ok"] != true
            || ack["hours"] != hours.len()
            || ack["seals"] != seals.len()
        {
            return Err(Failure::Unconfirmed);
        }
        Ok(())
    }

    fn add(&mut self, hour: Hour) -> Result<()> {
        let json = serde_json::to_string(&hour)?;
        if self.batch.len() >= MAX_HOURS || self.bytes + json.len() > MAX_BYTES {
            self.flush()?;
        }
        self.bytes += json.len();
        self.batch.push((hour, sha256_hex(json)));
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        if self.batch.is_empty() {
            return Ok(());
        }
        // A lost reply can leave even a first upload on the server. Retry it even if cleared.
        let tx = self.store.conn.transaction()?;
        for (hour, _) in &self.batch {
            tx.execute(
                "INSERT OR REPLACE INTO uploaded_hours (hour, hash) VALUES (?1, '')",
                [hour.hour],
            )?;
        }
        tx.commit()?;
        self.put(&self.batch.iter().map(|b| &b.0).collect::<Vec<_>>(), &[])?;
        // Recorded per batch, so an interrupted first sync picks up where it stopped.
        let tx = self.store.conn.transaction()?;
        for (hour, hash) in &self.batch {
            tx.execute(
                "UPDATE uploaded_hours SET hash = ?2 WHERE hour = ?1",
                params![hour.hour, hash],
            )?;
        }
        tx.commit()?;
        self.sent += self.batch.len();
        self.batch.clear();
        self.bytes = 0;
        Ok(())
    }
}

fn upload(store: &mut Store, login: Login, now_ms: i64) -> Result<Sent> {
    ensure_table(store)?;
    let now = slice_of(now_ms);
    let api = Api::new(&login.server, Some(login.token))?;
    let old: Option<Seen> = store
        .get("sync_seen")?
        .and_then(|s| serde_json::from_str(&s).ok());
    // Read before grading: an event that lands meanwhile is picked up next time.
    let mut new = seen_now(store)?;
    new.hour = Some(now.div_euclid(SLICES_PER_HOUR));
    let ranges = dirty(store, old.as_ref(), &new, now)?;
    let device = json!({ "id": store.machine()?, "name": device_name() });
    let tz = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into());
    let mut up = Upload {
        store,
        api: &api,
        device,
        tz,
        batch: Vec::new(),
        bytes: 0,
        sent: 0,
    };

    for (from, to) in ranges {
        // A week at a time keeps memory flat on a long history.
        for from in (from..to).step_by(168) {
            let to = to.min(from + 168);
            let graded = report::load(up.store, from * SLICES_PER_HOUR, to * SLICES_PER_HOUR, now)?;
            let known: HashMap<i64, String> = up
                .store
                .conn
                .prepare("SELECT hour, hash FROM uploaded_hours WHERE hour >= ?1 AND hour < ?2")?
                .query_map([from, to], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            for (id, hour) in hours_of(&graded) {
                let hash = sha256_hex(serde_json::to_string(&hour)?);
                match known.get(&id) {
                    Some(old) if *old == hash => {}
                    None if hour.projects.is_empty() => {}
                    _ => up.add(hour)?,
                }
            }
        }
    }
    up.flush()?;
    let hours = up.sent;
    up.store.set("sync_seen", &serde_json::to_string(&new)?)?;
    let seals = upload_seals(&mut up)?;
    Ok(Sent { hours, seals })
}

/// Separate from the hours, so a seal problem never holds up your time.
fn upload_seals(up: &mut Upload) -> Result<usize> {
    if up.store.get("seal_conflict")?.is_some() {
        return Ok(0);
    }
    let rows: Vec<(i64, Value)> = up
        .store
        .conn
        .prepare("SELECT seq, root, count, sealed_at FROM seals WHERE uploaded = 0 ORDER BY seq")?
        .query_map([], |r| {
            let seq: i64 = r.get(0)?;
            let (root, count, at): (String, i64, i64) = (r.get(1)?, r.get(2)?, r.get(3)?);
            Ok((
                seq,
                json!({ "seq": seq, "root": root, "count": count, "sealed_at": at }),
            ))
        })?
        .collect::<Result<_, _>>()?;
    for batch in rows.chunks(MAX_SEALS) {
        let seals: Vec<Value> = batch.iter().map(|r| r.1.clone()).collect();
        match up.put(&[], &seals) {
            Ok(()) => {}
            Err(Failure::Api {
                status: 409, code, ..
            }) if code == "seal_conflict" => {
                // Trying again can never succeed, and seals must not be rewritten.
                up.store.set("seal_conflict", "1")?;
                bail!(
                    "The server already has different fingerprints for this computer, so new ones will not be sent. \
                     Your time still syncs; run `ionic logout` and `ionic login` to try again."
                );
            }
            Err(e) => return Err(e.into()),
        }
        let (first, last) = (batch[0].0, batch[batch.len() - 1].0);
        up.store.conn.execute(
            "UPDATE seals SET uploaded = 1 WHERE seq BETWEEN ?1 AND ?2",
            [first, last],
        )?;
    }
    Ok(rows.len())
}

fn ensure_table(store: &Store) -> Result<()> {
    store.conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS uploaded_hours (hour INTEGER PRIMARY KEY, hash TEXT NOT NULL)",
    )?;
    Ok(())
}

/// Unlocks when dropped, on every path. Closing the file is not enough: a child
/// process being started on another thread briefly holds a copy of it, and the
/// next caller would think a sync was still running.
struct Unlock(std::fs::File);

impl Drop for Unlock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn sync_lock(store: &Store) -> Result<std::fs::File> {
    Ok(std::fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(login_path(store)?.with_file_name("sync.lock"))?)
}

/// Syncs now and remembers how it went, for backoff and `ionic status`.
pub fn sync(store: &mut Store, now_ms: i64) -> Result<Sent> {
    let lock = sync_lock(store)?;
    lock.lock()?;
    let _unlock = Unlock(lock);
    sync_locked(store, now_ms)
}

fn sync_locked(store: &mut Store, now_ms: i64) -> Result<Sent> {
    let login = read_login(store)?.context("You are not signed in. Run `ionic login` first.")?;
    let now = now_ms / 1000;
    match upload(store, login, now_ms) {
        Ok(sent) => {
            for key in [
                "sync_error",
                "sync_failures",
                "sync_retry_at",
                "sync_signed_out",
            ] {
                store.unset(key)?;
            }
            store.set("sync_ok_at", &now.to_string())?;
            Ok(sent)
        }
        Err(e) => {
            store.set("sync_error", &e.to_string())?;
            if matches!(e.downcast_ref(), Some(Failure::Api { status: 401, .. })) {
                store.set("sync_signed_out", "1")?;
            }
            let failures: u32 = store
                .get("sync_failures")?
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let wait = match e.downcast_ref() {
                Some(Failure::Api {
                    status: 429,
                    retry: Some(seconds),
                    ..
                }) => (*seconds).min(86400),
                _ => (BACKOFF_FIRST_SECS << failures.min(10)).min(BACKOFF_MAX_SECS),
            };
            store.set("sync_failures", &(failures + 1).to_string())?;
            store.set("sync_retry_at", &(now + wait).to_string())?;
            Err(e)
        }
    }
}

/// The background version. While it waits it repeats the last problem, so the
/// service shows it for as long as it lasts.
pub fn sync_if_due(store: &mut Store, now_ms: i64) -> Result<()> {
    let lock = sync_lock(store)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    let _unlock = Unlock(lock);
    if !login_path(store)?.exists() {
        return Ok(());
    }
    if store.get("sync_signed_out")?.is_some() {
        bail!(SIGNED_OUT);
    }
    let retry_at: i64 = store
        .get("sync_retry_at")?
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    // A retry time further off than the longest wait means the clock moved.
    if (1..=86400).contains(&(retry_at - now_ms / 1000)) {
        bail!(
            store
                .get("sync_error")?
                .unwrap_or_else(|| "Waiting to sync again.".into())
        );
    }
    sync_locked(store, now_ms).map(drop)
}

// ---- Commands ----

fn device_name() -> String {
    let name = std::process::Command::new("hostname")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok());
    let name = name
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .unwrap_or_default();
    let name = printable(name.trim().split('.').next().unwrap_or(""));
    if name.is_empty() {
        "computer".into()
    } else {
        name
    }
}

const WHAT_IS_SENT: &str = "\
Signing in turns on sync. Ionic will send:
  - which 10-second slices counted as your time and as agent time, which shows when you were working
  - project names, this computer's name and your time zone
  - one fingerprint an hour, which proves a record existed then, not that it was true
It never sends app names, prompts, replies, code, file names or folder paths.
Your public page shows your handle and your daily and weekly totals. The sign-up page has the off switch.
";

pub fn login(store: &mut Store, server: Option<String>, now_ms: i64) -> Result<()> {
    let lock = sync_lock(store)?;
    lock.lock()?;
    let _unlock = Unlock(lock);
    if let Some(login) =
        read_login(store)?.filter(|_| !matches!(store.get("sync_signed_out"), Ok(Some(_))))
    {
        println!(
            "You are already signed in as {}. Run `ionic logout` first to change account.",
            login.handle
        );
        return Ok(());
    }
    let server = server
        .or_else(|| std::env::var("IONIC_SERVER").ok())
        .or(store.get("login_server")?)
        .or(read_login(store)?.map(|l| l.server))
        .unwrap_or_else(|| DEFAULT_SERVER.into());
    if server.trim_end_matches('/') == DEFAULT_SERVER {
        bail!(
            "Open Settings on the Ionic website and run the `ionic login --server <address>` command shown there."
        )
    }
    let api = Api::new(&server, None)?;
    store.set("login_server", &api.server)?;
    println!("{WHAT_IS_SENT}");
    let login = link(&api, |url, code| {
        println!(
            "Open {url}\nand check that the code is {code}\n\nWaiting for you to approve it. Ctrl+C stops."
        );
    })?;
    // A new link may be another account, which has nothing from this computer yet.
    ensure_table(store)?;
    store
        .conn
        .execute_batch("UPDATE uploaded_hours SET hash = ''; UPDATE seals SET uploaded = 0;")?;
    for key in [
        "sync_seen",
        "seal_conflict",
        "sync_signed_out",
        "sync_retry_at",
        "sync_failures",
        "sync_error",
    ] {
        store.unset(key)?;
    }
    write_login(store, &login)?;
    println!("Signed in as {}.", login.handle);
    if !crate::capture::is_running() {
        println!("Recording is stopped. Run `ionic start` to begin.");
    }
    let sent = sync_locked(store, now_ms)?;
    println!("Sent {}.", hours_text(sent.hours));
    let api = Api::new(&login.server, Some(login.token))?;
    if let Ok((_, me)) = api.call("GET", "/api/v1/me", None) {
        let url = printable(me["url"].as_str().unwrap_or(""));
        let public = if me["public"] == true {
            "public"
        } else {
            "private"
        };
        println!("Your page is {public}: {url}");
    }
    Ok(())
}

/// The device flow. Returns once the code is approved in a browser.
fn link(api: &Api, show: impl Fn(&str, &str)) -> Result<Login> {
    let (_, start) = api.call(
        "POST",
        "/api/device/start",
        Some(&json!({ "device_name": device_name() })),
    )?;
    let field = |v: &Value, key: &str| {
        v[key].as_str().map(str::to_string).with_context(|| {
            format!("The server's answer had no {key}. Update Ionic, then try again.")
        })
    };
    let device_code = field(&start, "device_code")?;
    show(
        &printable(&field(&start, "verify_url")?),
        &printable(&field(&start, "user_code")?),
    );
    let interval = Duration::from_millis(
        (start["interval"].as_f64().unwrap_or(3.0).clamp(0.01, 30.0) * 1000.0) as u64,
    );
    let until = std::time::Instant::now()
        + Duration::from_secs(start["expires_in"].as_u64().unwrap_or(600).min(3600));
    while std::time::Instant::now() < until {
        std::thread::sleep(interval);
        match api.call(
            "POST",
            "/api/device/poll",
            Some(&json!({ "device_code": device_code })),
        ) {
            Ok((200, body)) => {
                let (token, handle) = (field(&body, "token")?, printable(&field(&body, "handle")?));
                return Ok(Login {
                    server: api.server.clone(),
                    token,
                    handle,
                });
            }
            Err(Failure::Api { status: 410, .. }) => break,
            Err(Failure::Api {
                status: 429,
                retry: Some(seconds),
                ..
            }) => std::thread::sleep(
                Duration::from_secs(seconds as u64)
                    .min(until.saturating_duration_since(std::time::Instant::now())),
            ),
            Err(
                e @ Failure::Api {
                    status: 400..=499, ..
                },
            ) if !matches!(e, Failure::Api { status: 429, .. }) => {
                return Err(e.into());
            }
            // Still waiting, or a short outage: keep asking until the code expires.
            _ => {}
        }
    }
    bail!("The code expired before it was approved. Run `ionic login` for a new one.")
}

pub fn logout(store: &mut Store) -> Result<()> {
    let lock = sync_lock(store)?;
    lock.lock()?;
    let _unlock = Unlock(lock);
    let path = login_path(store)?;
    if !path.exists() {
        println!("You are not signed in.");
        return Ok(());
    }
    let told = match read_login(store) {
        Ok(Some(login)) => {
            let api = Api::new(&login.server, Some(login.token))?;
            store.set("login_server", &api.server)?;
            match api.call("DELETE", "/api/v1/device", None) {
                Ok(_) | Err(Failure::Api { status: 401, .. }) => true,
                Err(_) => false,
            }
        }
        _ => false,
    };
    std::fs::remove_file(&path).context("removing the saved login")?;
    println!("Signed out. Nothing more will be sent, and your time stays on this computer.");
    if !told {
        println!(
            "The server could not be told, so also remove this computer in your web settings."
        );
    }
    Ok(())
}

pub fn hours_text(n: usize) -> String {
    match n {
        0 => "nothing new".into(),
        1 => "1 hour of activity".into(),
        n => format!("{n} hours of activity"),
    }
}

#[cfg(test)]
mod tests;
