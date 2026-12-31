//! Codex session logs: `~/.codex/sessions/**/*.jsonl`.

use super::project::Resolver;
use super::text::{Body, Content, Obj, Text};
use super::turns::{Fact, Reply, What};
use super::{Line, millis};
use crate::model::Origin;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

pub fn root() -> Option<PathBuf> {
    let base = match std::env::var_os("CODEX_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => directories::BaseDirs::new()?.home_dir().join(".codex"),
    };
    Some(base.join("sessions"))
}

/// The first row of a file says who started it; later rows rely on it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Context {
    session: String,
    sub: bool,
    origin: Option<Origin>,
    #[serde(default)]
    automated: bool,
    cwd: Option<String>,
    remote: Option<String>,
    /// Newer files write finished items; older ones write separate messages.
    items: bool,
    turn: String,
    done: String,
    prompts: u32,
}

#[derive(Deserialize)]
struct Head {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Row {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    payload: Obj<Payload>,
}

/// The union of the fields we need from each payload type.
#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    id: Option<String>,
    parent_thread_id: Option<String>,
    originator: Option<String>,
    /// A name, or an object describing the parent of a subagent.
    #[serde(default)]
    source: serde_json::Value,
    thread_source: Option<String>,
    history_mode: Option<String>,
    cwd: Option<String>,
    #[serde(default)]
    git: Obj<Git>,
    turn_id: Option<String>,
    #[serde(default)]
    turn_attribution: Obj<Attribution>,
    #[serde(default)]
    last_agent_message: Text,
    #[serde(default)]
    item: Obj<Item>,
    #[serde(default)]
    message: Text,
    call_id: Option<String>,
    success: Option<bool>,
    #[serde(default)]
    changes: Obj<HashMap<Hidden, Change>>,
}

#[derive(Deserialize)]
struct Git {
    repository_url: Option<String>,
}

#[derive(Deserialize)]
struct Attribution {
    turn_trigger: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: Option<String>,
    id: Option<String>,
    status: Option<String>,
    #[serde(default)]
    content: Content,
    #[serde(default)]
    changes: Obj<HashMap<Hidden, Change>>,
}

/// A file name used as a map key: replaced by a number as it is read.
#[derive(PartialEq, Eq, Hash)]
struct Hidden(u64);

impl<'de> Deserialize<'de> for Hidden {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        serde::de::IgnoredAny::deserialize(d)?;
        Ok(Hidden(NEXT.fetch_add(1, Ordering::Relaxed)))
    }
}

#[derive(Deserialize)]
struct Change {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    content: Body,
    #[serde(default)]
    unified_diff: Body,
}

/// Row types seen in versions up to 0.180.
const KNOWN: [&str; 10] = [
    "session_meta",
    "event_msg",
    "response_item",
    "turn_context",
    "token_usage_record",
    "world_state",
    "compacted",
    "inter_agent_communication_metadata",
    "session_state",
    "ghost_snapshot",
];

pub fn read(line: &[u8], ctx: &mut Context, projects: &mut Resolver, out: &mut Vec<Fact>) -> Line {
    let Ok(row) = serde_json::from_slice::<Row>(line) else {
        return match serde_json::from_slice::<Head>(line) {
            Ok(Head {
                kind: Some(kind),
                timestamp: Some(_),
            }) if !KNOWN[..4].contains(&kind.as_str()) => Line::Ignored,
            Ok(h) => Line::unrecognised("row", h.kind.as_deref().unwrap_or("untyped")),
            Err(_) => Line::Malformed,
        };
    };
    if !KNOWN.contains(&row.kind.as_str()) {
        return Line::new_type(&row.kind);
    }
    let Some(ts) = row.timestamp.as_deref().and_then(millis) else {
        return Line::unrecognised("row", &row.kind);
    };
    let Some(p) = row.payload.0 else {
        return Line::Ignored;
    };

    match row.kind.as_str() {
        "session_meta" => {
            // A fork repeats its parent's first row further down. Ours is the first.
            return if ctx.session.is_empty() {
                begin(ctx, p)
            } else {
                Line::Read
            };
        }
        "turn_context" => {
            ctx.cwd = p.cwd.or(ctx.cwd.take());
            return Line::Read;
        }
        _ => {}
    }
    if ctx.session.is_empty() {
        return Line::unrecognised("row", "before-session_meta");
    }

    let turn = p.turn_id.clone().unwrap_or_else(|| ctx.turn.clone());
    let project = ctx
        .cwd
        .as_deref()
        .map(|cwd| projects.of(cwd, ctx.remote.as_deref()));
    let (session, sub) = (ctx.session.clone(), ctx.sub);
    let mut push = |id: &str, what: What| {
        out.push(Fact {
            ts,
            session: session.clone(),
            id: id.to_owned(),
            sub,
            project: project.clone(),
            what,
        });
    };
    let row_id = || format!("{}:{ts}", ctx.session);
    // Some rows trail in after their turn is complete, such as a background command.
    let activity = || What::Activity {
        opens: !turn.is_empty() && turn != ctx.done,
        reply: None,
    };

    if row.kind != "event_msg" {
        if row.kind == "response_item" {
            push(
                &row_id(),
                What::Activity {
                    opens: false,
                    reply: None,
                },
            );
        }
        return Line::Read;
    }
    match p.kind.as_deref().unwrap_or_default() {
        "task_started" | "turn_started" => {
            let turn = if turn.is_empty() || p.turn_id.is_none() {
                row_id()
            } else {
                turn
            };
            push(&turn, What::Start);
            let trigger = p.turn_attribution.0.and_then(|a| a.turn_trigger);
            ctx.automated = trigger.is_some_and(|t| t != "user");
            ctx.turn = turn;
            ctx.prompts = 0;
        }
        "task_complete" | "turn_complete" => {
            push(
                &turn,
                What::End(Reply {
                    message: turn.clone(),
                    words: p.last_agent_message.words,
                }),
            );
            ctx.done = turn;
        }
        "turn_aborted" => {
            push(&turn, What::Stop { interrupted: true });
            ctx.done = turn;
        }
        "item_completed" => {
            let Some(item) = p.item.0 else {
                return Line::unrecognised("event", "item_completed");
            };
            let id = item.id.unwrap_or_else(&row_id);
            match item.kind.as_deref() {
                Some("UserMessage") if ctx.items => {
                    let origin = if ctx.automated {
                        Origin::Auto
                    } else {
                        ctx.origin.unwrap_or(Origin::App)
                    };
                    push(
                        &id,
                        What::Prompt {
                            sent: ts,
                            words: item.content.text.words,
                            origin,
                        },
                    );
                }
                Some("FileChange") if item.status.as_deref() == Some("completed") => {
                    push(&id, activity());
                    if let Some((added, removed)) = item.changes.0.map(sum) {
                        push(&id, What::Lines { added, removed });
                    }
                }
                _ => push(&id, activity()),
            }
        }
        "user_message" if !ctx.items => {
            let origin = if ctx.automated {
                Origin::Auto
            } else {
                ctx.origin.unwrap_or(Origin::App)
            };
            // No id of its own, so number it within its turn.
            let id = format!("{turn}:{}", ctx.prompts);
            ctx.prompts += 1;
            push(
                &id,
                What::Prompt {
                    sent: ts,
                    words: p.message.words,
                    origin,
                },
            );
        }
        "patch_apply_end" if !ctx.items => {
            if p.success != Some(false)
                && let (Some(id), Some((added, removed))) = (&p.call_id, p.changes.0.map(sum))
            {
                push(id, What::Lines { added, removed });
            }
        }
        _ => push(
            &row_id(),
            What::Activity {
                opens: false,
                reply: None,
            },
        ),
    }
    Line::Read
}

fn begin(ctx: &mut Context, p: Payload) -> Line {
    let Some(id) = p.id else {
        return Line::unrecognised("row", "session_meta");
    };
    let user = matches!(p.thread_source.as_deref(), None | Some("user"));
    let originator = p.originator.as_deref().unwrap_or_default();
    ctx.origin = Some(match p.source.as_str() {
        _ if p.source.is_object() || !user => Origin::Auto,
        Some("cli") => Origin::Typed,
        // Other apps drive Codex through the same server and also report `vscode`,
        // so only Codex's own windows count as typed.
        Some("vscode") if matches!(originator, "codex_vscode" | "Codex Desktop") => Origin::Typed,
        // `codex exec` may be a person or a script; the log can't tell.
        _ => Origin::App,
    });
    ctx.sub = p.parent_thread_id.is_some();
    ctx.session = p.parent_thread_id.unwrap_or(id);
    ctx.cwd = p.cwd;
    ctx.remote = p.git.0.and_then(|g| g.repository_url);
    ctx.items = p.history_mode.as_deref() == Some("paginated");
    Line::Read
}

fn sum(changes: HashMap<Hidden, Change>) -> (u32, u32) {
    changes
        .values()
        .fold((0, 0), |(added, removed), c| match c.kind.as_str() {
            "add" => (added + c.content.lines, removed),
            "delete" => (added, removed + c.content.lines),
            _ => (
                added + c.unified_diff.added,
                removed + c.unified_diff.removed,
            ),
        })
}
