//! `ionic demo`: a made-up week for screenshots and trying things out.

use super::now_ms;
use super::report::day_range;
use crate::model::{Event, Kind, Origin, Project, SLICE_SECS};
use crate::store::Store;
use anyhow::{Result, ensure};
use chrono::{Datelike, Days, Local, NaiveDate, TimeZone, Weekday};

const LAPTOP: &str = "demo-laptop";
const SERVER: &str = "demo-server";
const WORDS_PER_TURN: u32 = 240;

pub fn run(store: &mut Store) -> Result<()> {
    ensure!(
        std::env::var_os("IONIC_HOME").is_some(),
        "The demo needs its own folder. Set IONIC_HOME to an empty one, then run `ionic demo` again."
    );
    let count: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?;
    ensure!(
        count == 0,
        "IONIC_HOME already holds events. Point it at an empty folder, then run `ionic demo` again."
    );
    let today = Local::now().date_naive();
    let events = week(&Local, today, now_ms())?;
    let added = store.add_events(&events)?;
    super::commands::project(
        store,
        Some(super::ProjectCmd::App {
            app: "Figma".into(),
            project: "beam".into(),
        }),
        false,
    )?;
    super::text::out(&format!(
        "Made {added} events for 7 days. Open a full day with `ionic --date {}`.\n",
        today - Days::new(1)
    ))
}

/// Seven days ending `today`, without anything after `now_ms`.
pub fn week<Tz: TimeZone>(tz: &Tz, today: NaiveDate, now_ms: i64) -> Result<Vec<Event>> {
    let mut events = Vec::new();
    for back in 0..7 {
        let date = today - Days::new(back);
        let mut day = Day {
            events: &mut events,
            start: day_range(tz, date)?.0 * SLICE_SECS,
            id: date.to_string(),
            n: 0,
        };
        // Shift each day a little, so the week does not look copied.
        let shift = [0, 14, -9, 22, 5, -16, 11][back as usize];
        match date.weekday() {
            Weekday::Sat | Weekday::Sun => day.weekend(shift),
            _ => day.workday(shift, back),
        }
    }
    events.retain(|e| e.ts_ms <= now_ms);
    Ok(events)
}

fn repo(name: &str) -> Option<Project> {
    Some(Project {
        key: format!("git:github.com/example/{name}"),
        name: name.into(),
    })
}

struct Day<'a> {
    events: &'a mut Vec<Event>,
    /// Unix seconds at local midnight.
    start: i64,
    id: String,
    n: u32,
}

impl Day<'_> {
    fn push(&mut self, secs: i64, source: &str, machine: &str, kind: Kind) {
        self.n += 1;
        self.events.push(Event {
            ts_ms: (self.start + secs) * 1000,
            source: source.into(),
            machine: machine.into(),
            uniq: format!("demo:{}:{}", self.id, self.n),
            kind,
        });
    }

    /// Minutes `from..to` with `app` in front and input every `every` seconds.
    fn desk(&mut self, from: i64, to: i64, app: &str, every: i64) {
        for secs in (from * 60..to * 60).step_by(SLICE_SECS as usize) {
            let input = every > 0 && (secs - from * 60) % every == 0;
            if input || secs % 60 == 0 {
                self.push(
                    secs,
                    "desktop",
                    LAPTOP,
                    Kind::Desktop {
                        app: app.into(),
                        input,
                    },
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)] // Reads as a table at the call sites.
    fn prompt(
        &mut self,
        at: i64,
        tool: &str,
        machine: &str,
        session: &str,
        project: &str,
        words: u32,
        origin: Origin,
    ) {
        let session = format!("{}-{session}", self.id);
        self.push(
            at * 60 + 5,
            tool,
            machine,
            Kind::Prompt {
                session,
                project: repo(project),
                words,
                origin,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn turn(
        &mut self,
        at: i64,
        mins: i64,
        tool: &str,
        machine: &str,
        session: &str,
        project: &str,
        reply_words: u32,
    ) {
        let session = format!("{}-{session}", self.id);
        self.push(
            at * 60 + 6,
            tool,
            machine,
            Kind::TurnStart {
                session: session.clone(),
                project: repo(project),
            },
        );
        for m in 1..mins {
            self.push(
                (at + m) * 60,
                tool,
                machine,
                Kind::TurnAlive {
                    session: session.clone(),
                },
            );
        }
        self.push(
            (at + mins) * 60,
            tool,
            machine,
            Kind::Lines {
                session: session.clone(),
                added: 40,
                removed: 12,
            },
        );
        self.push(
            (at + mins) * 60,
            tool,
            machine,
            Kind::TurnEnd {
                session,
                reply_words,
            },
        );
    }

    /// A typed prompt and the turn it starts.
    fn ask(&mut self, at: i64, mins: i64, tool: &str, machine: &str, session: &str, project: &str) {
        self.prompt(at, tool, machine, session, project, 35, Origin::Typed);
        self.turn(at, mins, tool, machine, session, project, WORDS_PER_TURN);
    }

    fn nightly(&mut self) {
        self.prompt(
            3 * 60,
            "claude",
            SERVER,
            "nightly",
            "ionic",
            60,
            Origin::Auto,
        );
        self.turn(3 * 60, 14, "claude", SERVER, "nightly", "ionic", 500);
    }

    fn workday(&mut self, shift: i64, back: u64) {
        let t = |h: i64, m: i64| h * 60 + m + shift;
        self.nightly();

        // Morning on ionic, then a long reply, then an agent left to work.
        self.desk(t(9, 10), t(10, 5), "Ghostty", 20);
        for (i, at) in [14, 24, 33, 41, 49].into_iter().enumerate() {
            self.ask(t(9, at), 4 + i as i64 % 3, "claude", LAPTOP, "a", "ionic");
        }
        self.prompt(t(9, 58), "claude", LAPTOP, "a", "ionic", 50, Origin::Typed);
        self.turn(t(9, 58), 7, "claude", LAPTOP, "a", "ionic", 2200);
        self.desk(t(10, 5), t(10, 14), "Ghostty", 110);
        self.ask(t(10, 14), 48, "claude", LAPTOP, "a", "ionic");
        self.desk(t(10, 14), t(10, 17), "Ghostty", 30);
        self.desk(t(10, 17), t(11, 2), "Ghostty", 0);

        // Reading in a browser with hardly any input.
        self.desk(t(11, 2), t(11, 20), "Firefox", 170);

        // Beam on a server, two sessions at once.
        self.desk(t(11, 20), t(12, 45), "Ghostty", 30);
        for at in [24, 39, 52, 66, 78] {
            self.ask(t(11, at), 9, "claude", SERVER, "b", "beam");
        }
        for at in [30, 58] {
            self.ask(t(11, at), 16, "codex", SERVER, "c", "beam");
        }

        // Lunch, design, then an afternoon on both.
        if back % 2 == 1 {
            self.desk(t(13, 32), t(14, 8), "Figma", 20);
        }
        self.desk(t(14, 8), t(15, 26), "Ghostty", 30);
        for at in [12, 27, 45, 63] {
            self.ask(t(14, at), 11, "codex", LAPTOP, "d", "ionic");
        }
        if back % 3 != 0 {
            self.desk(t(15, 26), t(15, 52), "Slack", 40);
        }
        // One day ends early. Yesterday, the one to look at, has everything.
        if back == 3 {
            return;
        }
        self.desk(t(15, 52), t(17, 14), "Ghostty", 30);
        for (at, session, project) in [
            (55, "e", "ionic"),
            (57, "f", "beam"),
            (59, "g", "notes"),
            (81, "e", "ionic"),
            (98, "f", "beam"),
        ] {
            self.ask(t(15, at), 19, "claude", LAPTOP, session, project);
        }
        self.ask(t(17, 12), 34, "claude", LAPTOP, "e", "ionic");

        // One prompt from a phone, and one sent by another app.
        self.prompt(t(19, 5), "claude", SERVER, "b", "beam", 80, Origin::Typed);
        self.turn(t(19, 5), 22, "claude", SERVER, "b", "beam", 700);
        self.prompt(t(20, 30), "claude", SERVER, "h", "notes", 90, Origin::App);
        self.turn(t(20, 30), 6, "claude", SERVER, "h", "notes", 120);
    }

    fn weekend(&mut self, shift: i64) {
        let t = |h: i64, m: i64| h * 60 + m + shift;
        self.nightly();
        self.desk(t(11, 0), t(12, 10), "Ghostty", 30);
        for at in [6, 21, 40] {
            self.ask(t(11, at), 10, "claude", LAPTOP, "w", "notes");
        }
        self.desk(t(16, 30), t(17, 5), "Firefox", 200);
    }
}
