//! Shared types. Everything Ionic records or answers is made of these.

use serde::{Deserialize, Serialize};

// Old databases may contain paths in sealed events. Normalize on read only.
pub fn private_key(key: String) -> String {
    use sha2::{Digest, Sha256};
    if let Some((machine, path)) = key.strip_prefix("path:").and_then(|k| k.split_once(':'))
        && path.contains(['/', '\\'])
    {
        return format!("path:{machine}:{:x}", Sha256::digest(path.as_bytes()));
    }
    key
}

fn read_project_key<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    String::deserialize(d).map(private_key)
}

pub fn project_label(name: &str) -> &str {
    if name.starts_with('/') || name.contains('\\') || name.as_bytes().get(1..3) == Some(b":/") {
        return name
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("");
    }
    name
}

pub const SLICE_SECS: i64 = 10;

/// Ten-second slice number since the Unix epoch.
pub type Slice = i64;

pub fn slice_of(ts_ms: i64) -> Slice {
    ts_ms.div_euclid(SLICE_SECS * 1000)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Project {
    #[serde(deserialize_with = "read_project_key")]
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// The tool says a person typed it.
    Typed,
    /// Sent through another app; a person may or may not be behind it.
    App,
    /// Scheduled task, background agent or another session.
    Auto,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    /// What the desktop looked like. Written when there was input in the
    /// slice, when the front app changed, and at least once a minute.
    Desktop {
        app: String,
        input: bool,
    },
    Prompt {
        session: String,
        project: Option<Project>,
        words: u32,
        origin: Origin,
    },
    TurnStart {
        session: String,
        project: Option<Project>,
    },
    /// Proof that a turn was still running, so a crash can be closed correctly.
    TurnAlive {
        session: String,
    },
    TurnEnd {
        session: String,
        reply_words: u32,
    },
    Lines {
        session: String,
        added: u32,
        removed: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub ts_ms: i64,
    /// `desktop`, `claude` or `codex`.
    pub source: String,
    pub machine: String,
    /// Stable id for this fact. Ingesting it twice is a no-op.
    pub uniq: String,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Working,
    Reviewing,
    Unclear,
    AgentAlone,
    Away,
}

impl State {
    pub fn is_yours(self) -> bool {
        matches!(self, State::Working | State::Reviewing)
    }
}

/// A user's answer for a range of slices. `None` leaves that part as graded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub id: i64,
    pub created_ms: i64,
    pub start: Slice,
    /// Exclusive.
    pub end: Slice,
    pub state: Option<State>,
    /// `Some(None)` means "no project".
    pub project: Option<Option<Project>>,
}

/// A run of slices with the same answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub start: Slice,
    /// Exclusive.
    pub end: Slice,
    pub state: State,
    pub project: Option<Project>,
    pub estimated: bool,
    pub corrected: bool,
    /// One line, in plain words: why this was counted this way.
    pub why: String,
    pub rules: u32,
}
