use super::*;
use crate::answer::seal;
use crate::answer::testkit::*;
use crate::model::{Origin, State};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

struct Request {
    line: String,
    auth: Option<String>,
    body: Value,
}

struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Request>>>,
    /// Answers in order; when empty, everything is accepted.
    answers: Arc<Mutex<Vec<(u16, Value)>>>,
}

fn server() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let answers = Arc::new(Mutex::new(Vec::<(u16, Value)>::new()));
    let (log, queue) = (seen.clone(), answers.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = BufReader::new(stream.unwrap());
            let mut line = String::new();
            if stream.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let (mut length, mut auth) = (0, None);
            loop {
                let mut header = String::new();
                stream.read_line(&mut header).unwrap();
                let Some((name, value)) = header.trim().split_once(": ") else {
                    break;
                };
                match name.to_lowercase().as_str() {
                    "content-length" => length = value.parse().unwrap(),
                    "authorization" => auth = Some(value.to_string()),
                    _ => {}
                }
            }
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let ack = json!({"ok":true,"hours":body["hours"].as_array().map(Vec::len),"seals":body["seals"].as_array().map(Vec::len)});
            log.lock().unwrap().push(Request {
                line: line.trim().replace(" HTTP/1.1", ""),
                auth,
                body,
            });
            let mut queue = queue.lock().unwrap();
            let (status, body) = if queue.is_empty() {
                (200, ack)
            } else {
                queue.remove(0)
            };
            let body = body.to_string();
            let _ = write!(
                stream.get_mut(),
                "HTTP/1.1 {status} X\r\nRetry-After: 125\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Server { url, seen, answers }
}

impl Server {
    fn answer(&self, status: u16, body: Value) {
        self.answers.lock().unwrap().push((status, body));
    }
    fn take(&self) -> Vec<Request> {
        std::mem::take(&mut self.seen.lock().unwrap())
    }
    /// Hours uploaded since the last call, relative to T0's hour.
    fn hours(&self) -> Vec<i64> {
        let list = |r: &Request| r.body["hours"].as_array().unwrap().clone();
        self.take()
            .iter()
            .flat_map(list)
            .map(|h| h["hour"].as_i64().unwrap() - T0 / 360)
            .collect()
    }
}

fn error(code: &str) -> Value {
    json!({"error": {"code": code, "message": "No."}})
}

fn ms(slice: Slice) -> i64 {
    (T0 + slice) * 10_000
}

fn signed_in(server: &Server) -> (tempfile::TempDir, Store) {
    let (dir, store) = store();
    let login = Login {
        server: server.url.clone(),
        token: "ion_secret".into(),
        handle: "sam".into(),
    };
    write_login(&store, &login).unwrap();
    (dir, store)
}

#[test]
fn masks_are_least_significant_bit_first() {
    let events = [
        input(0),
        input(1),
        input(9),
        start(359, "s", "p"),
        end(360, "s", 0),
    ];
    let g = crate::answer::rules::grade(&events, &[], &Default::default(), T0, T0 + 720, T0 + 1000);
    let hours = hours_of(&g);
    let first = &hours[&(T0 / 360)];
    let decode = |s: &str| STANDARD.decode(s).unwrap();
    let none = first.projects.iter().find(|p| p.key.is_empty()).unwrap();
    let you = decode(&none.you);
    assert_eq!((you.len(), you[0], you[1]), (45, 0b0000_0011, 0b0000_0010));
    let p = first.projects.iter().find(|p| p.name == "p").unwrap();
    assert_eq!(p.key, sha256_hex("git:example.com/p"));
    assert_eq!(
        decode(&p.agent)[44],
        0b1000_0000,
        "slice 359 is the last bit"
    );
    assert_eq!(
        decode(&hours[&(T0 / 360 + 1)].projects[0].agent)[0],
        1,
        "slice 360 starts the next hour"
    );
}

#[test]
fn request_matches_the_contract() {
    let server = server();
    let (_dir, mut store) = signed_in(&server);
    store
        .add_events(&[input(0), prompt(0, "s", "p", 5, Origin::Typed)])
        .unwrap();
    seal::seal_if_due(&mut store, ms(1) / 1000).unwrap();
    assert_eq!(
        sync(&mut store, ms(1)).unwrap(),
        Sent { hours: 1, seals: 1 }
    );
    let seen = server.take();
    assert_eq!(seen[0].line, "PUT /api/v1/sync");
    assert_eq!(seen[0].auth.as_deref(), Some("Bearer ion_secret"));
    let body = &seen[0].body;
    assert_eq!(body["device"]["id"], store.machine().unwrap().as_str());
    assert!(body["tz"].is_string() && body["device"]["name"].is_string());
    let hour = &body["hours"][0];
    assert_eq!(
        (&hour["hour"], &hour["rules"]),
        (&(T0 / 360).into(), &2.into())
    );
    let mut keys: Vec<_> = hour["projects"][0]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    keys.sort();
    assert_eq!(keys, ["agent", "key", "name", "you"]);
    let text = body.to_string();
    assert!(
        !text.contains("Ghostty") && !text.contains("example.com"),
        "no app names or folder identities"
    );
    let s = &seen[1].body["seals"][0];
    assert_eq!(
        (&s["seq"], &s["count"], s["root"].as_str().unwrap().len()),
        (&1.into(), &2.into(), 64)
    );
}

#[test]
fn only_changed_hours_are_sent_again() {
    let server = server();
    let (_dir, mut store) = signed_in(&server);
    store
        .add_events(&[input(0), input(5 * 360), input(9 * 360)])
        .unwrap();
    let now = ms(20 * 360);
    sync(&mut store, now).unwrap();
    assert_eq!(server.hours(), [0, 5, 9]);
    assert_eq!(sync(&mut store, now).unwrap(), Sent::default());
    assert!(
        server.take().is_empty(),
        "nothing changed, so nothing is sent"
    );

    // A paired server delivers old evidence late.
    store
        .add_events(&[start(5 * 360 + 7, "s", "p"), end(6 * 360 + 7, "s", 0)])
        .unwrap();
    sync(&mut store, now).unwrap();
    assert_eq!(server.hours(), [5, 6]);

    // A correction, its undo, and an hour that ends up empty.
    store
        .add_correction(T0, T0 + 360, Some(State::Away), None)
        .unwrap();
    sync(&mut store, now).unwrap();
    let cleared = server.take();
    assert_eq!(
        cleared[0].body["hours"],
        json!([{"hour": T0 / 360, "rules": 2, "projects": []}])
    );
    crate::answer::commands::undo(&store).unwrap();
    sync(&mut store, now).unwrap();
    assert_eq!(server.hours(), [0]);

    // Renaming a project reaches every hour that has it.
    store
        .set("project_names", r#"{"git:example.com/p":"new"}"#)
        .unwrap();
    sync(&mut store, now).unwrap();
    assert_eq!(server.hours(), [5, 6]);
}

#[test]
fn a_failed_sync_is_retried_without_losing_hours() {
    let server = server();
    let (_dir, mut store) = signed_in(&server);
    store.add_events(&[input(0)]).unwrap();
    server.answer(500, Value::Null);
    let e = sync(&mut store, ms(1)).unwrap_err().to_string();
    assert!(e.contains("500") && e.contains("ionic sync"), "{e}");
    server.take();

    assert!(
        sync_if_due(&mut store, ms(2))
            .unwrap_err()
            .to_string()
            .contains("500"),
        "the reason stays visible"
    );
    assert!(server.take().is_empty(), "waits a minute first");
    server.answer(500, Value::Null);
    assert!(sync_if_due(&mut store, ms(8)).is_err());
    assert_eq!(server.take().len(), 1);
    assert!(sync_if_due(&mut store, ms(16)).is_err());
    assert!(server.take().is_empty(), "then waits longer");
    sync_if_due(&mut store, ms(21)).unwrap();
    assert_eq!(server.hours(), [0]);
    assert_eq!(store.get("sync_error").unwrap(), None);
}

#[test]
fn signed_out_stops_until_login() {
    let server = server();
    let (_dir, mut store) = signed_in(&server);
    store.add_events(&[input(0)]).unwrap();
    server.answer(401, error("unauthorized"));
    let e = sync(&mut store, ms(1)).unwrap_err().to_string();
    assert_eq!(e, SIGNED_OUT);
    server.take();
    assert_eq!(
        sync_if_due(&mut store, ms(10_000)).unwrap_err().to_string(),
        SIGNED_OUT
    );
    assert!(server.take().is_empty());
}

#[test]
fn a_seal_conflict_never_blocks_time() {
    let server = server();
    let (_dir, mut store) = signed_in(&server);
    store.add_events(&[input(0)]).unwrap();
    seal::seal_if_due(&mut store, ms(1) / 1000).unwrap();
    server.answer(200, json!({"ok": true,"hours":1,"seals":0}));
    server.answer(409, error("seal_conflict"));
    assert!(
        sync(&mut store, ms(1))
            .unwrap_err()
            .to_string()
            .contains("different fingerprints")
    );
    assert_eq!(server.take().len(), 2);
    store.add_events(&[input(400)]).unwrap();
    assert_eq!(
        sync(&mut store, ms(400)).unwrap(),
        Sent { hours: 1, seals: 0 }
    );
}

#[test]
fn long_histories_go_in_batches() {
    let server = server();
    let (_dir, mut store) = signed_in(&server);
    let events: Vec<_> = (0..450).map(|h| input(h * 360)).collect();
    store.add_events(&events).unwrap();
    assert_eq!(sync(&mut store, ms(450 * 360)).unwrap().hours, 450);
    let sizes: Vec<_> = server
        .take()
        .iter()
        .map(|r| r.body["hours"].as_array().unwrap().len())
        .collect();
    assert_eq!(sizes, [200, 200, 50]);
}

#[test]
fn unsafe_servers_are_refused() {
    for ok in [
        "https://ionic.barnav.pizza/",
        "http://localhost:3000",
        "http://127.0.0.1:1",
        "http://[::1]:3",
    ] {
        assert!(check_server(ok).is_ok(), "{ok}");
    }
    for bad in [
        "https://secret@example.org",
        "https://example.org/?token=x",
        "http://ionic.example",
        "http://localhost.evil.com",
        "http://localhost@evil.com",
        "ftp://localhost",
        "ionic.example",
        "",
    ] {
        assert!(check_server(bad).is_err(), "{bad}");
    }
}

#[test]
fn device_flow_waits_then_saves_a_private_login() {
    let server = server();
    let (_dir, mut store) = store();
    store.add_events(&[input(0)]).unwrap();
    ensure_table(&store).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO uploaded_hours VALUES (?1, 'old')",
            [T0 / 360 - 1],
        )
        .unwrap();
    server.answer(200, json!({"device_code": "dc", "user_code": "ABCD-EFGH", "verify_url": "http://x/link", "interval": 0.01, "expires_in": 600}));
    server.answer(202, json!({"status": "pending"}));
    server.answer(200, json!({"token": "ion_secret", "handle": "sam"}));
    login(&mut store, Some(server.url.clone()), ms(1)).unwrap();
    assert!(
        store
            .conn
            .query_row("SELECT count(*) FROM uploaded_hours", [], |r| r
                .get::<_, i64>(0))
            .unwrap()
            >= 2
    );
    let calls = server.take();
    assert_eq!(
        calls[3].body["hours"][0],
        json!({"hour":T0/360-1,"rules":RULES_VERSION,"projects":[]})
    );
    let lines: Vec<_> = calls.into_iter().map(|r| r.line).collect();
    assert_eq!(
        lines,
        [
            "POST /api/device/start",
            "POST /api/device/poll",
            "POST /api/device/poll",
            "PUT /api/v1/sync",
            "GET /api/v1/me"
        ]
    );
    let path = login_path(&store).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let dump: Vec<String> = store
        .conn
        .prepare("SELECT value FROM kv")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        !dump.concat().contains("ion_secret"),
        "the token stays out of the database"
    );

    logout(&mut store).unwrap();
    assert_eq!(server.take()[0].line, "DELETE /api/v1/device");
    assert!(!path.exists());
    retry_login(&server, &mut store);
    assert!(
        sync(&mut store, ms(1))
            .unwrap_err()
            .to_string()
            .contains("ionic login")
    );
}

#[test]
fn an_expired_code_says_so() {
    let server = server();
    let start = json!({"device_code": "dc", "user_code": "A", "verify_url": "u", "interval": 0.01, "expires_in": 600});
    server.answer(200, start);
    server.answer(410, error("expired"));
    let (_dir, mut db) = store();
    let e = login(&mut db, Some(server.url.clone()), ms(1))
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("expired"), "{e}");
    server.take();
    retry_login(&server, &mut db);
}

fn retry_login(server: &Server, db: &mut Store) {
    server.answer(410, error("expired"));
    login(db, None, ms(1)).unwrap_err();
    assert_eq!(
        server.take().first().map(|r| r.line.as_str()),
        Some("POST /api/device/start")
    );
}

#[test]
fn gap_finishes_reading_window() {
    let server = server();
    let (_dir, mut db) = signed_in(&server);
    db.add_events(&[input(0), end(1, "s", 1000)]).unwrap();
    sync(&mut db, ms(2)).unwrap();
    server.take();
    sync(&mut db, ms(1080)).unwrap();
    assert_eq!(server.hours(), [0]);
}

#[test]
fn retry_and_mismatch() {
    let server = server();
    let (_dir, mut db) = signed_in(&server);
    db.add_events(&[input(0)]).unwrap();
    server.answer(429, error("rate_limited"));
    sync(&mut db, ms(2)).unwrap_err();
    assert_eq!(
        db.get("sync_retry_at").unwrap().unwrap(),
        (ms(2) / 1000 + 125).to_string()
    );
    server.answer(409, error("device_mismatch"));
    assert!(
        sync(&mut db, ms(15))
            .unwrap_err()
            .to_string()
            .contains("ionic logout")
    );
}

#[test]
fn busy_sync_skips_service() {
    let server = server();
    let (dir, mut db) = signed_in(&server);
    let f = std::fs::File::create(dir.path().join("sync.lock")).unwrap();
    f.lock().unwrap();
    db.add_events(&[input(0)]).unwrap();
    sync_if_due(&mut db, ms(1)).unwrap();
    assert!(server.take().is_empty());
}

#[test]
fn placeholder_explains_how_to_sign_in() {
    let (_dir, mut db) = store();
    assert!(
        login(&mut db, Some(DEFAULT_SERVER.into()), ms(1))
            .unwrap_err()
            .to_string()
            .contains("--server")
    );
}

#[test]
fn paths_never_leave_in_project_labels() {
    let mut e = start(0, "s", "beam");
    if let crate::model::Kind::TurnStart {
        project: Some(p), ..
    } = &mut e.kind
    {
        p.name = r"C:\private-marker\beam".into();
    }
    let g = crate::answer::rules::grade(&[e], &[], &Default::default(), T0, T0 + 360, T0 + 400);
    assert!(
        !serde_json::to_string(&hours_of(&g))
            .unwrap()
            .contains("private-marker")
    );
}

#[test]
fn lost_reply_then_correction_clears_remote_hour() {
    let server = server();
    let (_dir, mut db) = signed_in(&server);
    db.add_events(&[input(0)]).unwrap();
    server.answer(200, Value::Null);
    assert!(sync(&mut db, ms(2)).is_err());
    server.take();
    db.add_correction(T0, T0 + 360, Some(State::Away), None)
        .unwrap();
    sync(&mut db, ms(3)).unwrap();
    assert_eq!(
        server.take()[0].body["hours"],
        json!([{"hour": T0 / 360, "rules": 2, "projects": []}])
    );
}

#[test]
fn server_errors_give_next_steps() {
    let server = server();
    let (_dir, mut db) = signed_in(&server);
    db.add_events(&[input(0)]).unwrap();
    for (status, code, advice) in [
        (400, "hour_in_future", "clock"),
        (400, "invalid_request", "update"),
        (413, "too_large", "too large"),
        (500, "server_error", "Try again later"),
    ] {
        server.answer(status, error(code));
        assert!(
            sync(&mut db, ms(2))
                .unwrap_err()
                .to_string()
                .contains(advice)
        );
    }
}

#[test]
fn missing_acknowledgement_retries_the_hour() {
    let server = server();
    let (_dir, mut db) = signed_in(&server);
    db.add_events(&[input(0)]).unwrap();
    server.answer(200, Value::Null);
    assert!(sync(&mut db, ms(2)).is_err());
    server.take();
    sync(&mut db, ms(3)).unwrap();
    assert_eq!(server.hours(), [0]);
}

#[test]
fn folder_marker_stays_out_of_events_export_and_upload() {
    let server = server();
    let (_dir, mut db) = signed_in(&server);
    let mut e = start(0, "s", "beam");
    if let crate::model::Kind::TurnStart {
        project: Some(p), ..
    } = &mut e.kind
    {
        p.key = crate::model::private_key("path:m:/private-marker/beam".into());
    }
    db.add_events(&[e]).unwrap();
    let json: String = db
        .conn
        .query_row("SELECT json FROM events", [], |r| r.get(0))
        .unwrap();
    assert!(!json.contains("private-marker"));
    let day = report::day(&db, &chrono::Utc, "2026-05-06".parse().unwrap(), T0 + 3).unwrap();
    assert!(
        !serde_json::to_string(&day)
            .unwrap()
            .contains("private-marker")
    );
    sync(&mut db, ms(3)).unwrap();
    let calls = server.take();
    let payload = calls[0].body.to_string();
    assert!(payload.contains("beam") && !payload.contains("private-marker"));
}

#[test]
fn waiting_to_retry_never_looks_like_a_running_sync() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let server = server();
    let (_dir, mut store) = signed_in(&server);
    store.add_events(&[input(0)]).unwrap();
    server.answer(500, Value::Null);
    sync(&mut store, ms(1)).unwrap_err();
    let done = AtomicBool::new(false);
    let skipped = std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    let exe = std::env::current_exe().unwrap();
                    let _ = std::process::Command::new(exe).arg("--help").output();
                }
            });
        }
        let n = (0..300)
            .filter(|_| sync_if_due(&mut store, ms(2)).is_ok())
            .count();
        done.store(true, Ordering::Relaxed);
        n
    });
    assert_eq!(skipped, 0);
}
