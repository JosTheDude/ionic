//! The local SQLite file. Events are append-only; corrections are separate rows.

use crate::model::{Correction, Event, Project, State};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};

pub struct Store {
    pub conn: Connection,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts_ms INTEGER NOT NULL,
  uniq TEXT NOT NULL UNIQUE,
  salt BLOB NOT NULL,
  json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS events_ts ON events(ts_ms);
CREATE TABLE IF NOT EXISTS corrections (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  created_ms INTEGER NOT NULL,
  start INTEGER NOT NULL,
  end INTEGER NOT NULL,
  state TEXT,
  project TEXT,
  undone INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS checks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  created_ms INTEGER NOT NULL,
  start INTEGER NOT NULL,
  end INTEGER NOT NULL,
  rules INTEGER NOT NULL,
  agreed INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS app_rules (app TEXT PRIMARY KEY, project TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS seals (
  seq INTEGER PRIMARY KEY,
  root TEXT NOT NULL,
  count INTEGER NOT NULL,
  last_event_id INTEGER NOT NULL,
  sealed_at INTEGER NOT NULL,
  uploaded INTEGER NOT NULL DEFAULT 0
);
-- Small values: machine id, log read positions, pause, login, remotes.
CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

impl Store {
    /// `IONIC_HOME` overrides the data folder, which tests and demos rely on.
    pub fn home() -> Result<PathBuf> {
        if let Some(dir) = std::env::var_os("IONIC_HOME") {
            return Ok(PathBuf::from(dir));
        }
        let dirs =
            directories::ProjectDirs::from("", "", "ionic").context("no home folder found")?;
        Ok(dirs.data_dir().to_path_buf())
    }

    pub fn open_default() -> Result<Self> {
        Self::open(&Self::home()?.join("ionic.db"))
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            }
        }
        let conn = Connection::open(path)
            .context("Could not open Ionic's database. Check folder permissions.")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    /// Returns how many events were new.
    pub fn add_events(&mut self, events: &[Event]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut added = 0;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO events (ts_ms, uniq, salt, json) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for e in events {
                let salt: [u8; 16] = rand::random();
                added += stmt.execute(params![
                    e.ts_ms,
                    e.uniq,
                    &salt[..],
                    serde_json::to_string(e)?
                ])?;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    /// Events in `[from_ms, to_ms)`, oldest first.
    pub fn events(&self, from_ms: i64, to_ms: i64) -> Result<Vec<Event>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT json FROM events WHERE ts_ms >= ?1 AND ts_ms < ?2 ORDER BY ts_ms, id",
        )?;
        let rows = stmt.query_map([from_ms, to_ms], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
    }

    /// Active corrections touching `[start, end)`, oldest first; later ones win.
    pub fn corrections(&self, start: i64, end: i64) -> Result<Vec<Correction>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, created_ms, start, end, state, project FROM corrections
             WHERE undone = 0 AND start < ?2 AND end > ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map([start, end], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })?;
        rows.map(|r| {
            let (id, created_ms, start, end, state, project) = r?;
            let state: Option<State> = state.map(|s| serde_json::from_str(&s)).transpose()?;
            let project: Option<Option<Project>> =
                project.map(|s| serde_json::from_str(&s)).transpose()?;
            Ok(Correction {
                id,
                created_ms,
                start,
                end,
                state,
                project,
            })
        })
        .collect()
    }

    pub fn add_correction(
        &self,
        start: i64,
        end: i64,
        state: Option<State>,
        project: Option<Option<Project>>,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO corrections (created_ms, start, end, state, project) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                chrono::Utc::now().timestamp_millis(),
                start,
                end,
                state.map(|s| serde_json::to_string(&s)).transpose()?,
                project.map(|p| serde_json::to_string(&p)).transpose()?,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn unset(&self, key: &str) -> Result<()> {
        self.conn.execute("DELETE FROM kv WHERE key = ?1", [key])?;
        Ok(())
    }

    /// A random id for this computer, made on first use.
    pub fn machine(&self) -> Result<String> {
        if let Some(id) = self.get("machine")? {
            return Ok(id);
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO kv (key, value) VALUES ('machine', ?1)",
            [uuid::Uuid::new_v4().to_string()],
        )?;
        self.get("machine")?.context("machine id missing")
    }
}
