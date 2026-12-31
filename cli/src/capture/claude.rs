//! Claude Code session logs: `~/.claude/projects/**/*.jsonl`.

use super::project::Resolver;
use super::text::{Body, Content, Marker, Obj, Sign};
use super::turns::{Fact, Reply, What};
use super::{Line, millis};
use crate::model::Origin;
use serde::Deserialize;
use std::path::PathBuf;

pub fn root() -> Option<PathBuf> {
    let base = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => directories::BaseDirs::new()?.home_dir().join(".claude"),
    };
    Some(base.join("projects"))
}

#[derive(Deserialize)]
struct Head {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    #[serde(rename = "type")]
    kind: String,
    uuid: Option<String>,
    timestamp: Option<String>,
    session_id: Option<String>,
    cwd: Option<String>,
    entrypoint: Option<String>,
    subtype: Option<String>,
    is_sidechain: Option<bool>,
    is_meta: Option<bool>,
    is_compact_summary: Option<bool>,
    is_api_error_message: Option<bool>,
    prompt_source: Option<String>,
    #[serde(default)]
    turn_origin: Label,
    #[serde(default)]
    origin: Label,
    sent_at_ms: Option<f64>,
    #[serde(default)]
    message: Obj<Message>,
    #[serde(default)]
    attachment: Obj<Attachment>,
    #[serde(default)]
    tool_use_result: Obj<ToolResult>,
    #[serde(default)]
    forked_from: Obj<Forked>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    stop_reason: Option<String>,
    #[serde(default)]
    content: Content,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attachment {
    #[serde(rename = "type")]
    kind: Option<String>,
    command_mode: Option<String>,
    #[serde(default)]
    prompt: Content,
    #[serde(rename = "source_uuid")]
    source_uuid: Option<String>,
    #[serde(default)]
    origin: Label,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolResult {
    #[serde(rename = "type", default)]
    kind: Label,
    structured_patch: Option<Vec<Hunk>>,
    #[serde(default)]
    content: Body,
}

#[derive(Deserialize)]
struct Hunk {
    #[serde(default)]
    lines: Vec<Sign>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Forked {
    session_id: Option<String>,
    message_uuid: Option<String>,
}

/// A tag that is a plain string in some versions and `{"kind": ...}` in others.
#[derive(Deserialize, Default)]
#[serde(untagged)]
enum Label {
    Plain(String),
    Object {
        kind: Option<String>,
    },
    #[default]
    None,
    Other(serde::de::IgnoredAny),
}

impl Label {
    fn get(&self) -> Option<&str> {
        match self {
            Label::Plain(s) => Some(s),
            Label::Object { kind } => kind.as_deref(),
            _ => None,
        }
    }
}

/// Rows that can hold a conversation. Every other type is bookkeeping.
const CONVERSATION: [&str; 4] = ["user", "assistant", "attachment", "system"];
/// Bookkeeping seen in versions up to 2.1.358.
const KNOWN: [&str; 21] = [
    "agent-name",
    "ai-title",
    "api-request",
    "api-request-blob",
    "api-request-route",
    "api-request-shape",
    "atis-latch",
    "call-started",
    "cost-state",
    "custom-title",
    "file-history-snapshot",
    "last-prompt",
    "mode",
    "permission-mode",
    "pr-link",
    "progress",
    "queue-operation",
    "session-owner",
    "summary",
    "tag",
    "tools-used",
];

pub fn read(line: &[u8], projects: &mut Resolver, out: &mut Vec<Fact>) -> Line {
    let Ok(row) = serde_json::from_slice::<Row>(line) else {
        return match serde_json::from_slice::<Head>(line) {
            Ok(h) if CONVERSATION.contains(&h.kind.as_str()) => Line::unrecognised("row", &h.kind),
            Ok(_) => Line::Ignored,
            Err(_) if serde_json::from_slice::<serde::de::IgnoredAny>(line).is_ok() => {
                Line::unrecognised("row", "untyped")
            }
            Err(_) => Line::Malformed,
        };
    };
    if !CONVERSATION.contains(&row.kind.as_str()) {
        return if KNOWN.contains(&row.kind.as_str()) {
            Line::Ignored
        } else {
            Line::new_type(&row.kind)
        };
    }
    let (Some(uuid), Some(ts), Some(session)) = (
        &row.uuid,
        row.timestamp.as_deref().and_then(millis),
        &row.session_id,
    ) else {
        return Line::unrecognised("row", &row.kind);
    };

    // A fork copies rows; the original's ids keep them one and the same.
    let (mut uuid, mut session) = (uuid.clone(), session.clone());
    if let Some(Forked {
        session_id: Some(s),
        message_uuid: Some(u),
    }) = row.forked_from.0.as_ref()
    {
        (uuid, session) = (u.clone(), s.clone());
    }
    let project = row.cwd.as_deref().map(|cwd| projects.of(cwd, None));
    let sub = row.is_sidechain == Some(true);
    let mut warning = None;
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

    match row.kind.as_str() {
        "assistant" => {
            let Some(m) = &row.message.0 else {
                return Line::unrecognised("row", "assistant");
            };
            let reply = Reply {
                message: m.id.clone().unwrap_or_else(|| uuid.clone()),
                words: m.content.text.words,
            };
            if m.model.as_deref() == Some("<synthetic>") || row.is_api_error_message == Some(true) {
                // Claude Code's own notice (an error, or nothing to say), not a reply.
                push(&uuid, What::Stop { interrupted: true });
            } else {
                match m.stop_reason.as_deref() {
                    None | Some("tool_use" | "pause_turn") => push(
                        &uuid,
                        What::Activity {
                            opens: true,
                            reply: (reply.words > 0).then_some(reply),
                        },
                    ),
                    Some(_) => push(&uuid, What::End(reply)),
                }
            }
        }
        "user" => {
            let Some(m) = &row.message.0 else {
                return Line::unrecognised("row", "user");
            };
            if m.content.tool_result {
                push(
                    &uuid,
                    What::Activity {
                        opens: true,
                        reply: None,
                    },
                );
                if let Some(r) = &row.tool_use_result.0
                    && let Some((added, removed)) = changed(r)
                {
                    push(&uuid, What::Lines { added, removed });
                }
            } else if m.content.text.marker == Marker::Interrupt {
                push(&uuid, What::Stop { interrupted: true });
            } else if row.is_meta == Some(true)
                || row.is_compact_summary == Some(true)
                || m.content.text.marker == Marker::Local
            {
                // Injected context or a local command: neither a prompt nor a turn.
            } else {
                let origin = origin(&row, m.content.text.marker, &mut warning);
                // `timestamp` is when the row was written; the person was there when it was sent.
                let sent = row
                    .sent_at_ms
                    .map(|s| s as i64)
                    .filter(|s| (ts - 86_400_000..=ts).contains(s))
                    .unwrap_or(ts);
                push(
                    &uuid,
                    What::Prompt {
                        sent,
                        words: m.content.text.words,
                        origin,
                    },
                );
                push(&uuid, What::Start);
            }
        }
        "attachment" => {
            // A message sent while the agent was still working.
            if let Some(a) = &row.attachment.0
                && a.kind.as_deref() == Some("queued_command")
                && a.command_mode.as_deref() == Some("prompt")
            {
                let origin = match a.origin.get() {
                    Some(kind) if kind != "human" => Origin::Auto,
                    _ => origin(&row, a.prompt.text.marker, &mut warning),
                };
                let id = a.source_uuid.as_deref().unwrap_or(&uuid);
                push(
                    id,
                    What::Prompt {
                        sent: ts,
                        words: a.prompt.text.words,
                        origin,
                    },
                );
            }
        }
        _ => {
            if matches!(
                row.subtype.as_deref(),
                Some("stop_hook_summary" | "turn_duration")
            ) {
                push(&uuid, What::Stop { interrupted: false });
            }
        }
    }
    warning.unwrap_or(Line::Read)
}

fn changed(r: &ToolResult) -> Option<(u32, u32)> {
    let hunks = r.structured_patch.as_ref()?;
    if hunks.is_empty() && r.kind.get() == Some("create") {
        return Some((r.content.lines, 0));
    }
    let count = |sign: i8| {
        hunks
            .iter()
            .flat_map(|h| &h.lines)
            .filter(|l| l.0 == sign)
            .count() as u32
    };
    let (added, removed) = (count(1), count(-1));
    (added + removed > 0).then_some((added, removed))
}

/// Who sent it, from what the log says. An unknown tag is never called typed.
fn origin(row: &Row, marker: Marker, warning: &mut Option<Line>) -> Origin {
    if marker == Marker::Task {
        return Origin::Auto;
    }
    if row.origin.get().is_some_and(|kind| kind != "human") {
        return Origin::Auto;
    }
    match row.prompt_source.as_deref().or(row.turn_origin.get()) {
        None => by_entrypoint(row),
        Some("typed" | "human") => Origin::Typed,
        Some("sdk") => Origin::App,
        Some(
            "system" | "task_notification" | "task-notification" | "scheduled" | "cron"
            | "coordinator" | "peer",
        ) => Origin::Auto,
        Some(other) => {
            *warning = Some(Line::unrecognised("prompt source", other));
            Origin::App
        }
    }
}

fn by_entrypoint(row: &Row) -> Origin {
    if row.entrypoint.as_deref() == Some("cli") {
        Origin::Typed
    } else {
        Origin::App
    }
}
