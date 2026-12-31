//! Turns the facts read from any AI tool's log into turn events. Tools differ
//! in what they write; when a turn starts, lives and ends is decided only here.

use crate::model::{Event, Kind, Origin, Project};
use serde::{Deserialize, Serialize};
use std::rc::Rc;

/// One thing a log row says. Holds no text, only counts and ids.
#[derive(Debug, Clone)]
pub struct Fact {
    pub ts: i64,
    pub session: String,
    /// The row's own id, so a copied row gives the same event.
    pub id: String,
    /// Written by a subagent working for `session`.
    pub sub: bool,
    pub project: Option<Rc<Project>>,
    pub what: What,
}

#[derive(Debug, Clone)]
pub enum What {
    Prompt {
        sent: i64,
        words: u32,
        origin: Origin,
    },
    Start,
    /// `opens` is false for rows that can trail in after a turn is over.
    Activity {
        opens: bool,
        reply: Option<Reply>,
    },
    /// The tool says the reply is complete. A message may span several rows.
    End(Reply),
    /// Stopped without saying what the reply was.
    Stop {
        interrupted: bool,
    },
    Lines {
        added: u32,
        removed: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub message: String,
    pub words: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
enum Open {
    #[default]
    No,
    Main,
    /// The main agent was done, but its background agent was not.
    Sub,
}

/// What must be remembered about a session between scans.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    open: Open,
    alive: i64,
    ended: i64,
    reply: Option<Reply>,
    pending: Option<(i64, Reply)>,
    /// Reading rows copied from another session, already recorded there.
    copy: bool,
}

const ALIVE_MS: i64 = 60_000;
/// How long to wait for more rows of a finished message.
const SETTLE_MS: i64 = 5_000;
/// A finished message with no text is usually followed by more work.
const SETTLE_EMPTY_MS: i64 = 60_000;

pub struct Machine<'a> {
    pub source: &'static str,
    pub machine: &'a str,
    /// Time that must not be recorded: paused, or before tracking began.
    pub skip: &'a dyn Fn(i64) -> bool,
    /// The session that already recorded this event, if any.
    pub recorded_by: &'a dyn Fn(&str) -> Option<String>,
    pub out: Vec<Event>,
}

impl Machine<'_> {
    /// `facts` are one session's, oldest first.
    pub fn run(&mut self, s: &mut Session, facts: &[Fact], now: i64) {
        for f in facts {
            if (self.skip)(f.ts) {
                // Work that goes on afterwards opens a new turn there.
                *s = Session {
                    ended: s.ended,
                    ..Session::default()
                };
                continue;
            }
            self.step(s, f);
        }
        if let (Some((ts, reply)), Some(last)) = (&s.pending, facts.last()) {
            let wait = if reply.words == 0 {
                SETTLE_EMPTY_MS
            } else {
                SETTLE_MS
            };
            if now - ts > wait {
                self.finish(s, &last.session);
            }
        }
    }

    /// For sessions that wrote nothing new since the last scan.
    pub fn settle(&mut self, s: &mut Session, session: &str, now: i64) {
        if s.pending
            .as_ref()
            .is_some_and(|(ts, _)| now - ts > SETTLE_EMPTY_MS)
        {
            self.finish(s, session);
        }
    }

    fn step(&mut self, s: &mut Session, f: &Fact) {
        let project = || f.project.as_deref().cloned();
        if let Some((_, reply)) = &s.pending {
            let continues = match &f.what {
                What::End(r) if r.message == reply.message => true,
                // It ended without saying anything and was told to go on.
                What::End(_) | What::Activity { opens: true, .. } if reply.words == 0 && !f.sub => {
                    s.pending = None;
                    true
                }
                What::Prompt { .. } | What::Lines { .. } => true,
                _ => false,
            };
            if !continues {
                self.finish(s, &f.session);
            }
        }
        match &f.what {
            What::Prompt {
                sent,
                words,
                origin,
            } => {
                if !f.sub {
                    let kind = Kind::Prompt {
                        session: f.session.clone(),
                        project: project(),
                        words: *words,
                        origin: *origin,
                    };
                    // Even among copied rows: its own id already prevents a repeat.
                    self.push(*sent, "prompt", &f.id, kind);
                }
            }
            What::Start if f.sub => self.alive(s, f, true),
            What::Start => {
                s.copy = (self.recorded_by)(&self.uniq("start", &f.id))
                    .is_some_and(|other| other != f.session);
                self.open(s, f);
            }
            What::Activity { opens, reply } => {
                if let (Some(r), false) = (reply, f.sub) {
                    s.reply = Some(add(s.reply.take(), r));
                }
                self.alive(s, f, *opens);
            }
            What::End(_) | What::Stop { .. } if f.sub => {
                if s.open == Open::Sub {
                    self.end(s, f.ts, &f.id, &f.session, 0);
                } else {
                    self.alive(s, f, false);
                }
            }
            What::End(r) => {
                if s.open == Open::No && f.ts <= s.ended {
                    return;
                }
                match s.open {
                    Open::No => self.alive(s, f, true),
                    _ => s.open = Open::Main,
                }
                let so_far = s.pending.take().map(|(_, r)| r);
                s.pending = Some((f.ts, add(so_far, r)));
            }
            What::Stop { interrupted } => {
                if s.open == Open::Main {
                    let words = if *interrupted {
                        0
                    } else {
                        s.reply.as_ref().map_or(0, |r| r.words)
                    };
                    self.end(s, f.ts, &f.id, &f.session, words);
                }
            }
            What::Lines { added, removed } => {
                let kind = Kind::Lines {
                    session: f.session.clone(),
                    added: *added,
                    removed: *removed,
                };
                self.emit(s, f.ts, "lines", &f.id, kind);
            }
        }
    }

    fn open(&mut self, s: &mut Session, f: &Fact) {
        s.open = if f.sub { Open::Sub } else { Open::Main };
        s.alive = f.ts;
        s.reply = None;
        let kind = Kind::TurnStart {
            session: f.session.clone(),
            project: f.project.as_deref().cloned(),
        };
        self.emit(s, f.ts, "start", &f.id, kind);
    }

    fn alive(&mut self, s: &mut Session, f: &Fact, opens: bool) {
        if s.open == Open::No {
            // Agents also carry on by themselves: hooks, background work, resumes.
            if opens && f.ts > s.ended {
                let reply = s.reply.take();
                self.open(s, f);
                s.reply = reply;
            }
            return;
        }
        if s.open == Open::Sub && !f.sub {
            s.open = Open::Main;
        }
        if f.ts - s.alive >= ALIVE_MS {
            s.alive = f.ts;
            self.emit(
                s,
                f.ts,
                "alive",
                &f.id,
                Kind::TurnAlive {
                    session: f.session.clone(),
                },
            );
        }
    }

    fn finish(&mut self, s: &mut Session, session: &str) {
        if let Some((ts, reply)) = s.pending.take() {
            self.end(s, ts, &reply.message, session, reply.words);
        }
    }

    fn end(&mut self, s: &mut Session, ts: i64, id: &str, session: &str, reply_words: u32) {
        s.open = Open::No;
        s.ended = ts;
        s.reply = None;
        self.emit(
            s,
            ts,
            "end",
            id,
            Kind::TurnEnd {
                session: session.to_owned(),
                reply_words,
            },
        );
    }

    fn uniq(&self, what: &str, id: &str) -> String {
        format!("{}:{what}:{id}", self.source)
    }

    fn emit(&mut self, s: &Session, ts_ms: i64, what: &str, id: &str, kind: Kind) {
        if !s.copy {
            self.push(ts_ms, what, id, kind);
        }
    }

    fn push(&mut self, ts_ms: i64, what: &str, id: &str, kind: Kind) {
        if !(self.skip)(ts_ms) {
            let uniq = self.uniq(what, id);
            self.out.push(Event {
                ts_ms,
                source: self.source.into(),
                machine: self.machine.into(),
                uniq,
                kind,
            });
        }
    }
}

fn add(so_far: Option<Reply>, more: &Reply) -> Reply {
    match so_far {
        Some(r) if r.message == more.message => Reply {
            words: r.words.saturating_add(more.words),
            ..r
        },
        _ => more.clone(),
    }
}
