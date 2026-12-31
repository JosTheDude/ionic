//! End to end over made-up logs: files in, events out.

use super::*;
use crate::model::{Event, Origin};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;

/// Stands in for every kind of text that must never be stored.
const CANARY: &str = "canary-7f3a";
const T0: i64 = 1_800_000_000_000;

struct Logs {
    tmp: tempfile::TempDir,
    store: Store,
}

impl Logs {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("claude")).unwrap();
        fs::create_dir_all(tmp.path().join("codex")).unwrap();
        let store = Store::open(&tmp.path().join("q/ionic.db")).unwrap();
        Self { tmp, store }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }
    fn write(&self, name: &str, rows: &[Value]) {
        let text: String = rows.iter().map(|r| format!("{r}\n")).collect();
        self.append(name, &text);
    }
    fn append(&self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        File::options()
            .create(true)
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    fn scan(&mut self) -> BTreeMap<&'static str, Added> {
        let roots = [
            ("claude", Some(self.path("claude"))),
            ("codex", Some(self.path("codex"))),
        ];
        scan_roots(&mut self.store, &roots, T0 + 3_600_000).unwrap()
    }
    fn events(&self) -> Vec<Event> {
        self.store.events(0, i64::MAX).unwrap()
    }
    /// Events as short text: seconds since T0 and what happened.
    fn story(&self) -> Vec<String> {
        self.events()
            .iter()
            .map(|e| format!("{} {}", (e.ts_ms - T0) / 1000, tell(&e.kind)))
            .collect()
    }
}

fn tell(kind: &Kind) -> String {
    match kind {
        Kind::Prompt { words, origin, .. } => format!("prompt {origin:?} {words}"),
        Kind::TurnStart { .. } => "start".into(),
        Kind::TurnAlive { .. } => "alive".into(),
        Kind::TurnEnd { reply_words, .. } => format!("end {reply_words}"),
        Kind::Lines { added, removed, .. } => format!("lines +{added} -{removed}"),
        Kind::Desktop { .. } => "desktop".into(),
    }
}

fn at(secs: i64) -> String {
    chrono::DateTime::from_timestamp_millis(T0 + secs * 1000)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn row(id: &str, secs: i64, more: Value) -> Value {
    let mut r = json!({
        "uuid": id, "timestamp": at(secs), "sessionId": "s1", "cwd": "/nowhere/beam", "entrypoint": "cli",
        "isSidechain": false, "gitBranch": CANARY,
    });
    r.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    r
}

fn user(id: &str, secs: i64, content: Value, more: Value) -> Value {
    let mut r = row(
        id,
        secs,
        json!({"type": "user", "message": {"role": "user", "content": content}}),
    );
    r.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    r
}

fn assistant(id: &str, secs: i64, msg: &str, stop: Value, block: Value) -> Value {
    row(
        id,
        secs,
        json!({"type": "assistant", "message": {"id": msg, "model": "m", "stop_reason": stop, "content": [block]}}),
    )
}

fn words(n: usize) -> Value {
    json!({"type": "text", "text": vec![CANARY; n].join(" ")})
}

fn tool(id: &str, secs: i64) -> Value {
    assistant(
        id,
        secs,
        id,
        json!("tool_use"),
        json!({"type": "tool_use", "name": "Bash", "input": {"command": CANARY}}),
    )
}

fn result(id: &str, secs: i64, detail: Value) -> Value {
    user(
        id,
        secs,
        json!([{"type": "tool_result", "content": CANARY}]),
        json!({"toolUseResult": detail}),
    )
}

#[test]
fn a_claude_turn_from_prompt_to_reply() {
    let mut logs = Logs::new();
    let patch = json!({"filePath": CANARY, "structuredPatch": [{"lines": [" same", "-old", "+new", "+canary-7f3a", "--- x"]}]});
    logs.write("claude/p/s1.jsonl", &[
        user("u1", 0, json!(format!("please fix {CANARY}")), json!({"promptSource": "typed"})),
        user("m1", 0, json!(CANARY), json!({"isMeta": true})),
        tool("a1", 5),
        result("r1", 30, patch),
        tool("a2", 70),
        result("r2", 80, json!({"type": "create", "filePath": CANARY, "content": "a\nb\nc\n", "structuredPatch": []})),
        result("r3", 90, json!(CANARY)),
        assistant("a0", 95, "empty", json!("end_turn"), json!({"type": "thinking", "thinking": CANARY})),
        user("m2", 96, json!(CANARY), json!({"isMeta": true})),
        assistant("a3", 100, "msg", json!("end_turn"), json!({"type": "thinking", "thinking": CANARY})),
        assistant("a4", 101, "msg", json!("end_turn"), words(3)),
        assistant("a5", 102, "msg", json!("end_turn"), words(4)),
        row("h1", 103, json!({"type": "system", "subtype": "stop_hook_summary"})),
        json!({"type": "last-prompt", "lastPrompt": CANARY}),
    ]);
    logs.scan();
    let want = [
        "0 prompt Typed 3",
        "0 start",
        "30 lines +2 -2",
        "70 alive",
        "80 lines +3 -0",
        "102 end 7",
    ];
    assert_eq!(logs.story(), want);
}

#[test]
fn no_text_is_ever_stored() {
    let mut logs = Logs::new();
    a_bit_of_everything(&logs);
    logs.scan();
    assert!(logs.events().len() > 10);
    let events: Vec<String> = logs
        .events()
        .iter()
        .map(|e| serde_json::to_string(e).unwrap())
        .collect();
    assert!(
        !events.join("\n").contains("canary"),
        "text reached an event"
    );
    let mut stmt = logs
        .store
        .conn
        .prepare("SELECT key || value FROM kv")
        .unwrap();
    let kv: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        !kv.join("\n").contains("canary"),
        "text reached the saved state"
    );
}

fn a_bit_of_everything(logs: &Logs) {
    logs.write("claude/p/s1.jsonl", &[
        user("u1", 0, json!([words(3), {"type": "image", "source": CANARY}]), json!({"promptSource": format!("a {CANARY}")})),
        tool("a1", 5),
        result("r1", 6, json!({"type": "update", "filePath": CANARY, "structuredPatch": [{"lines": ["+canary-7f3a"]}]})),
        row("q1", 7, json!({"type": "attachment", "attachment": {"type": "queued_command", "commandMode": "prompt", "prompt": CANARY, "source_uuid": "q"}})),
        assistant("a2", 8, "m2", json!("end_turn"), words(3)),
        json!({"type": format!("a {CANARY}"), "content": CANARY}),
        user("bad", 9, json!(CANARY), json!({"uuid": null})),
    ]);
    logs.append(
        "claude/p/s1.jsonl",
        &format!("{{\"type\":\"user\",\"{CANARY}\n"),
    );
    logs.write(
        "codex/2027/a.jsonl",
        &codex_session("t1", "cli", "paginated"),
    );
    logs.write("codex/2027/b.jsonl", &codex_session("t2", "exec", "legacy"));
}

#[test]
fn who_sent_a_prompt() {
    let mut logs = Logs::new();
    let old_app = json!({"entrypoint": "sdk-ts"});
    logs.write("claude/p/s1.jsonl", &[
        user("1", 1, json!("a"), json!({"promptSource": "typed", "turnOrigin": "human", "origin": {"kind": "human"}})),
        user("2", 2, json!("a"), json!({"promptSource": "sdk", "entrypoint": "t3-code"})),
        user("3", 3, json!("<task-notification>x</task-notification>"), json!({"promptSource": "system", "origin": {"kind": "task-notification"}})),
        user("4", 4, json!("a"), json!({"turnOrigin": {"kind": "task_notification"}})),
        user("5", 5, json!("a"), json!({})),
        user("6", 6, json!("a"), old_app),
        user("7", 7, json!("a"), json!({"promptSource": "telepathy"})),
        user("8", 8, json!("<command-message>ship</command-message><command-args>a b</command-args>"), json!({"turnOrigin": "sdk"})),
        // None of these are prompts.
        user("n1", 10, json!("<local-command-stdout>a</local-command-stdout>"), json!({})),
        user("n2", 11, json!("<command-name>/model</command-name>"), json!({})),
        user("n3", 12, json!([{"type": "text", "text": "[Request interrupted by user]"}]), json!({})),
        user("n4", 13, json!("a"), json!({"isMeta": true})),
        user("n5", 14, json!("a"), json!({"isCompactSummary": true, "turnOrigin": "sdk"})),
        user("n6", 15, json!("a"), json!({"isSidechain": true, "agentId": "x"})),
        result("n7", 16, json!("a")),
    ]);
    let added = logs.scan()["claude"];
    let origins: Vec<_> = logs
        .events()
        .iter()
        .filter_map(|e| {
            if let Kind::Prompt { origin, .. } = e.kind {
                Some(origin)
            } else {
                None
            }
        })
        .collect();
    use Origin::*;
    assert_eq!(origins, [Typed, App, Auto, Auto, Typed, App, App, App]);
    assert_eq!((added.typed, added.app, added.auto), (2, 4, 2));
    let format = Format::load(&logs.store, "claude").unwrap();
    assert_eq!(
        format.unrecognised,
        BTreeMap::from([("prompt source telepathy".to_owned(), 1)])
    );
}

#[test]
fn interrupts_errors_and_queued_prompts() {
    let mut logs = Logs::new();
    logs.write("claude/p/s1.jsonl", &[
        user("u1", 0, json!("a"), json!({"sentAtMs": T0 - 2_000})),
        tool("a1", 1),
        row("q1", 5, json!({"promptSource":"scheduled","type": "attachment", "attachment": {"type": "queued_command", "commandMode": "prompt", "prompt": "b c", "source_uuid": "q"}})),
        row("q2", 6, json!({"type": "attachment", "attachment": {"type": "queued_command", "commandMode": "task-notification", "prompt": "b c", "source_uuid": "z"}})),
        user("i1", 9, json!([{"type": "text", "text": "[Request interrupted by user for tool use]"}]), json!({})),
        user("u2", 20, json!("a"), json!({})),
        row("e1", 25, json!({"type": "assistant", "isApiErrorMessage": true, "message": {"id": "e", "model": "<synthetic>", "stop_reason": "stop_sequence", "content": [words(5)]}})),
    ]);
    logs.scan();
    let want = [
        "-2 prompt Typed 1",
        "0 start",
        "5 prompt Auto 2",
        "9 end 0",
        "20 prompt Typed 1",
        "20 start",
        "25 end 0",
    ];
    assert_eq!(logs.story(), want);
}

#[test]
fn subagents_keep_the_parent_turn_alive() {
    let mut logs = Logs::new();
    let sub = |mut r: Value| {
        r["isSidechain"] = json!(true);
        r
    };
    logs.write(
        "claude/p/s1.jsonl",
        &[
            user("u1", 0, json!("a"), json!({})),
            tool("a1", 1),
            result("r1", 200, json!({})),
            assistant("a2", 205, "m", json!("end_turn"), words(2)),
            row(
                "h",
                206,
                json!({"type": "system", "subtype": "stop_hook_summary"}),
            ),
        ],
    );
    logs.write(
        "claude/p/s1/subagents/agent-x.jsonl",
        &[
            sub(user("p", 2, json!("do it"), json!({}))),
            sub(tool("b1", 70)),
            sub(tool("b2", 140)),
            sub(assistant("b3", 190, "n", json!("end_turn"), words(9))),
        ],
    );
    // Still running after the parent has answered.
    logs.write(
        "claude/p/s1/subagents/agent-y.jsonl",
        &[
            sub(tool("c1", 300)),
            sub(assistant("c2", 330, "o", json!("end_turn"), words(9))),
        ],
    );
    logs.scan();
    let want = [
        "0 prompt Typed 1",
        "0 start",
        "70 alive",
        "140 alive",
        "200 alive",
        "205 end 2",
        "300 start",
        "330 end 0",
    ];
    assert_eq!(logs.story(), want);
}

#[test]
fn reads_only_what_is_new() {
    let mut logs = Logs::new();
    let end = assistant("a2", 8, "m", json!("end_turn"), words(6)).to_string();
    let (first, second) = end.split_at(60);
    logs.write(
        "claude/p/s1.jsonl",
        &[user("u1", 0, json!("a"), json!({})), tool("a1", 5)],
    );
    logs.append("claude/p/s1.jsonl", first);
    logs.scan();
    assert_eq!(logs.story(), ["0 prompt Typed 1", "0 start"]);
    assert_eq!(logs.scan()["claude"].events, 0);
    logs.append("claude/p/s1.jsonl", &format!("{second}\n"));
    logs.scan();
    assert_eq!(logs.story().last().unwrap(), "8 end 6");
    assert_eq!(logs.scan()["claude"].events, 0);
    assert_eq!(Format::load(&logs.store, "claude").unwrap().malformed, 0);

    // Cut short and written again, with one more turn.
    let before = logs.events().len();
    fs::write(logs.path("claude/p/s1.jsonl"), "").unwrap();
    logs.write("claude/p/s1.jsonl", &[user("u1", 0, json!("a"), json!({}))]);
    logs.scan();
    assert_eq!(logs.events().len(), before);
    logs.write(
        "claude/p/s1.jsonl",
        &[user("u9", 50, json!("a"), json!({}))],
    );
    assert_eq!(logs.scan()["claude"].events, 2);
}

#[test]
fn copied_sessions_count_once() {
    let mut logs = Logs::new();
    let original = [
        user("u1", 0, json!("a"), json!({})),
        tool("a1", 70),
        assistant("a2", 80, "m", json!("end_turn"), words(6)),
        row(
            "h",
            81,
            json!({"type": "system", "subtype": "stop_hook_summary"}),
        ),
    ];
    logs.write("claude/p/s1.jsonl", &original);
    logs.scan();
    let before = logs.story();
    let mut copy = original.to_vec();
    copy.push(user("u2", 900, json!("a b"), json!({})));
    for r in &mut copy {
        r["sessionId"] = json!("s2");
    }
    logs.write("claude/p/s2.jsonl", &copy);
    logs.scan();
    assert_eq!(
        logs.story()[before.len()..],
        ["900 prompt Typed 2", "900 start"]
    );
}

#[test]
fn paused_and_older_time_is_not_recorded() {
    let mut logs = Logs::new();
    logs.store
        .set("pauses", &json!([[T0 + 10_000, T0 + 100_000]]).to_string())
        .unwrap();
    logs.write(
        "claude/p/s1.jsonl",
        &[
            user("old", -31 * 86_400, json!("a"), json!({})),
            user("u1", 0, json!("a"), json!({})),
            user("u2", 20, json!("a"), json!({})),
            tool("a1", 50),
            tool("a2", 130),
            assistant("a3", 140, "m", json!("end_turn"), words(2)),
        ],
    );
    logs.scan();
    assert_eq!(
        logs.story(),
        ["0 prompt Typed 1", "0 start", "130 start", "140 end 2"]
    );
}

#[test]
fn broken_and_huge_lines_are_counted_not_fatal() {
    let mut logs = Logs::new();
    logs.append("claude/p/s1.jsonl", "{\"type\":\"user\"\n\nnot json\n{\"type\":\"user\",\"uuid\":5}\n{\"type\":\"brand-new\"}\n[]\n");
    logs.append(
        "claude/p/s1.jsonl",
        &format!("{{\"type\":\"user\",\"x\":\"{}\"}}\n", "y".repeat(MAX_LINE)),
    );
    logs.write("claude/p/s1.jsonl", &[user("u1", 0, json!("a"), json!({}))]);
    logs.scan();
    assert_eq!(logs.story(), ["0 prompt Typed 1", "0 start"]);
    let f = Format::load(&logs.store, "claude").unwrap();
    assert_eq!((f.malformed, f.too_long), (2, 1));
    assert_eq!(f.new_types, BTreeMap::from([("brand-new".to_owned(), 1)]));
    assert_eq!(
        f.unrecognised,
        BTreeMap::from([("row user".to_owned(), 1), ("row untyped".to_owned(), 1)])
    );
}

fn codex(secs: i64, kind: &str, payload: Value) -> Value {
    json!({"timestamp": at(secs), "type": kind, "payload": payload})
}

fn codex_session(id: &str, source: &str, mode: &str) -> Vec<Value> {
    let turn = format!("{id}-turn");
    let mut rows = vec![
        codex(
            0,
            "session_meta",
            json!({"id": id, "source": source, "originator": "x", "history_mode": mode, "cwd": "/nowhere/beam",
            "base_instructions": CANARY, "git": {"repository_url": "https://me:pw@github.com/me/beam.git"}}),
        ),
        codex(
            1,
            "event_msg",
            json!({"type": "task_started", "turn_id": turn}),
        ),
        codex(
            1,
            "response_item",
            json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": CANARY}]}),
        ),
    ];
    let changes = json!({CANARY: {"type": "update", "unified_diff": "@@ -1 +1,2 @@\n-a\n+canary-7f3a\n+c\n"}, "/other": {"type": "add", "content": "x\ny\n"}});
    if mode == "paginated" {
        let item = |v: Value| json!({"type": "item_completed", "turn_id": turn, "item": v});
        rows.push(codex(
            2,
            "event_msg",
            item(json!({"type": "UserMessage", "id": format!("{id}-u"), "content": [words(3)]})),
        ));
        rows.push(codex(70, "event_msg", item(json!({"type": "CommandExecution", "id": "c", "command": [CANARY], "aggregated_output": CANARY}))));
        rows.push(codex(75, "event_msg", item(json!({"type": "FileChange", "id": format!("{id}-f"), "status": "completed", "changes": changes}))));
    } else {
        rows.push(codex(
            2,
            "event_msg",
            json!({"type": "user_message", "message": ([CANARY; 3].join(" "))}),
        ));
        rows.push(codex(75, "event_msg", json!({"type": "patch_apply_end", "call_id": format!("{id}-c"), "success": true, "changes": changes})));
    }
    rows.push(codex(90, "event_msg", json!({"type": "task_complete", "turn_id": turn, "last_agent_message": ([CANARY; 5].join(" "))})));
    rows.push(codex(95, "event_msg", json!({"type": "item_completed", "turn_id": turn, "item": {"type": "CommandExecution", "id": "late"}})));
    rows
}

#[test]
fn codex_turns_in_both_formats() {
    let mut logs = Logs::new();
    logs.write("codex/a.jsonl", &codex_session("t1", "cli", "paginated"));
    logs.scan();
    let want = [
        "1 start",
        "2 prompt Typed 3",
        "70 alive",
        "75 lines +4 -1",
        "90 end 5",
    ];
    assert_eq!(logs.story(), want);
    let Kind::TurnStart {
        project: Some(p), ..
    } = &logs.events()[0].kind
    else {
        panic!()
    };
    assert_eq!(
        (p.key.as_str(), p.name.as_str()),
        ("git:github.com/me/beam", "beam")
    );

    let mut logs = Logs::new();
    logs.write("codex/a.jsonl", &codex_session("t1", "exec", "legacy"));
    logs.scan();
    assert_eq!(
        logs.story(),
        ["1 start", "2 prompt App 3", "75 lines +4 -1", "90 end 5"]
    );
}

#[test]
fn codex_forks_subagents_and_aborts() {
    let mut logs = Logs::new();
    let parent = codex_session("t1", "cli", "paginated");
    logs.write("codex/a.jsonl", &parent);
    // Its own first row, then everything from the parent with new times.
    let mut fork = vec![codex(
        500,
        "session_meta",
        json!({"id": "t9", "source": "cli", "history_mode": "paginated"}),
    )];
    fork.extend(parent.into_iter().map(|mut r| {
        r["timestamp"] = json!(at(500));
        r
    }));
    fork.push(codex(
        600,
        "event_msg",
        json!({"type": "task_started", "turn_id": "new"}),
    ));
    fork.push(codex(
        610,
        "event_msg",
        json!({"type": "turn_aborted", "turn_id": "new"}),
    ));
    logs.write("codex/b.jsonl", &fork);
    let source = json!({"subagent": {"thread_spawn": {"parent_thread_id": "t1"}}});
    logs.write("codex/c.jsonl", &[
        codex(3, "session_meta", json!({"id": "t5", "parent_thread_id": "t1", "source": source, "thread_source": "subagent", "history_mode": "paginated"})),
        codex(3, "event_msg", json!({"type": "task_started", "turn_id": "sub"})),
        codex(4, "event_msg", json!({"type": "item_completed", "turn_id": "sub", "item": {"type": "UserMessage", "id": "su", "content": [words(3)]}})),
        codex(80, "event_msg", json!({"type": "task_complete", "turn_id": "sub", "last_agent_message": "x"})),
    ]);
    logs.scan();
    let want = [
        "1 start",
        "2 prompt Typed 3",
        "70 alive",
        "75 lines +4 -1",
        "90 end 5",
        "600 start",
        "610 end 0",
    ];
    assert_eq!(logs.story(), want);
}

#[test]
fn automation_ends_with_turn() {
    let mut logs = Logs::new();
    let mut rows = codex_session("abc", "cli", "legacy");
    rows[1]["payload"]["turn_attribution"] = json!({"turn_trigger":"cron"});
    rows.push(codex(
        100,
        "event_msg",
        json!({"type":"task_started","turn_id":"next"}),
    ));
    rows.push(codex(
        101,
        "event_msg",
        json!({"type":"user_message","message":"hello"}),
    ));
    logs.write("codex/a.jsonl", &rows);
    logs.scan();
    assert!(logs.story().iter().any(|s| s == "2 prompt Auto 3"));
    assert!(logs.story().iter().any(|s| s == "101 prompt Typed 1"));
}
