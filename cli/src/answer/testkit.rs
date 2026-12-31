//! Small builders shared by the tests. Times are slices from an arbitrary hour.

use crate::model::*;
use crate::store::Store;
use chrono::{
    DateTime, FixedOffset, LocalResult, NaiveDate, NaiveDateTime, Offset, TimeDelta, TimeZone, Utc,
};

/// Wednesday 6 May 2026, 12:00 UTC.
pub const T0: Slice = 1_778_068_800 / SLICE_SECS;

pub fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("ionic.db")).unwrap();
    (dir, store)
}

pub fn event(at: Slice, source: &str, machine: &str, kind: Kind) -> Event {
    let uniq = format!("{machine}:{at}:{}", serde_json::to_string(&kind).unwrap());
    Event {
        ts_ms: (T0 + at) * SLICE_SECS * 1000 + 500,
        source: source.into(),
        machine: machine.into(),
        uniq,
        kind,
    }
}

pub fn desktop(at: Slice, app: &str, input: bool) -> Event {
    event(
        at,
        "desktop",
        "laptop",
        Kind::Desktop {
            app: app.into(),
            input,
        },
    )
}

pub fn input(at: Slice) -> Event {
    desktop(at, "Ghostty", true)
}

pub fn proj(name: &str) -> Project {
    Project {
        key: format!("git:example.com/{name}"),
        name: name.into(),
    }
}

pub fn prompt(at: Slice, session: &str, project: &str, words: u32, origin: Origin) -> Event {
    let project = Some(proj(project));
    event(
        at,
        "claude",
        "server",
        Kind::Prompt {
            session: session.into(),
            project,
            words,
            origin,
        },
    )
}

pub fn start(at: Slice, session: &str, project: &str) -> Event {
    event(
        at,
        "claude",
        "server",
        Kind::TurnStart {
            session: session.into(),
            project: Some(proj(project)),
        },
    )
}

pub fn alive(at: Slice, session: &str) -> Event {
    event(
        at,
        "claude",
        "server",
        Kind::TurnAlive {
            session: session.into(),
        },
    )
}

pub fn end(at: Slice, session: &str, reply_words: u32) -> Event {
    event(
        at,
        "claude",
        "server",
        Kind::TurnEnd {
            session: session.into(),
            reply_words,
        },
    )
}

pub fn correction(
    id: i64,
    from: Slice,
    to: Slice,
    state: Option<State>,
    project: Option<Option<Project>>,
) -> Correction {
    Correction {
        id,
        created_ms: id,
        start: T0 + from,
        end: T0 + to,
        state,
        project,
    }
}

/// London's 2026 clock changes, so tests do not depend on the machine's zone.
#[derive(Clone, Copy, Debug)]
pub struct London;

fn hours(h: i32) -> FixedOffset {
    FixedOffset::east_opt(h * 3600).unwrap()
}

impl TimeZone for London {
    type Offset = FixedOffset;
    fn from_offset(_: &FixedOffset) -> Self {
        London
    }
    fn offset_from_local_date(&self, _: &NaiveDate) -> LocalResult<FixedOffset> {
        unimplemented!("chrono calls the datetime version")
    }
    fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> LocalResult<FixedOffset> {
        let fits = |h: i32| {
            let utc = *local - TimeDelta::hours(h as i64);
            (self.offset_from_utc_datetime(&utc) == hours(h)).then(|| hours(h))
        };
        match (fits(1), fits(0)) {
            (Some(a), Some(b)) => LocalResult::Ambiguous(a, b),
            (Some(a), None) | (None, Some(a)) => LocalResult::Single(a),
            (None, None) => LocalResult::None,
        }
    }
    fn offset_from_utc_date(&self, _: &NaiveDate) -> FixedOffset {
        hours(0)
    }
    fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
        let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap().naive_utc();
        let summer = *utc >= at("2026-03-29T01:00:00Z") && *utc < at("2026-10-25T01:00:00Z");
        hours(if summer { 1 } else { 0 }).fix()
    }
}
