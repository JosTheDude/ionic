//! Pairing over SSH. This computer asks; the server only ever answers.

use super::{now_ms, pause::Pauses, scan};
use crate::model::{Event, Kind, Project};
use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

#[derive(Subcommand)]
pub enum Cmd {
    /// Pair a server you can already reach with `ssh <host>`
    Add {
        host: String,
        #[arg(long)]
        json: bool,
    },
    /// Show paired servers
    List {
        #[arg(long)]
        json: bool,
    },
    /// Stop reading a server; what was already read stays
    Remove {
        host: String,
        #[arg(long)]
        json: bool,
    },
}

const PAGE: usize = 20_000;
const MAX_LINE: u64 = 16 << 10;
/// The first answer waits for the server to read a month of logs.
const TIMEOUT: Duration = Duration::from_secs(180);

/// First line of an answer from `ionic events`.
#[derive(Serialize, Deserialize)]
struct Header {
    ionic: u32,
    machine: String,
    now_ms: i64,
    /// Ask for events after this one next time.
    last_id: i64,
    more: bool,
}

/// What we remember about a paired server.
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Remote {
    pub machine: String,
    pub last_id: i64,
    /// Server clock minus ours.
    pub offset_ms: i64,
    pub last_ok_ms: Option<i64>,
    pub error: Option<String>,
    pub rejected: u64,
}

pub fn hosts(store: &Store) -> Result<Vec<String>> {
    Ok(store
        .get("remotes")?
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default())
}

pub fn load(store: &Store, host: &str) -> Result<Remote> {
    Ok(store
        .get(&format!("remote:{host}"))?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

fn save(store: &Store, host: &str, r: &Remote) -> Result<()> {
    store.set(&format!("remote:{host}"), &serde_json::to_string(r)?)
}

/// `host` or `user@host`. Nothing here may look like an option to ssh, which
/// can run commands on this computer.
fn check_host(host: &str) -> Result<()> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '@' | ':');
    let parts: Vec<_> = host.split('@').collect();
    let ok = host.len() <= 255
        && parts.len() <= 2
        && parts.iter().all(|p| !p.is_empty() && !p.starts_with('-'))
        && host.chars().all(allowed);
    if !ok {
        bail!(
            "\"{}\" isn't a host name. Use the name you give to `ssh`, such as `me@server`.",
            host.escape_default()
        );
    }
    Ok(())
}

pub fn command(cmd: Cmd) -> Result<()> {
    let mut store = Store::open_default()?;
    let mut all = hosts(&store)?;
    match cmd {
        Cmd::Add { host, json } => {
            check_host(&host)?;
            let mut r = load(&store, &host)?;
            let added = pull(&mut store, &host, &mut r)?;
            save(&store, &host, &r)?;
            if !all.contains(&host) {
                all.push(host.clone());
                store.set("remotes", &serde_json::to_string(&all)?)?;
            }
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "host": host, "new_events": added, "clock_offset_ms": r.offset_ms })
                );
            } else {
                println!(
                    "Paired with {host}: {added} new events. Its clock is {} from this one.",
                    seconds(r.offset_ms)
                );
                if !super::is_running() {
                    println!(
                        "New activity is only read while Ionic runs. Start it with `ionic start`."
                    );
                }
            }
        }
        Cmd::List { json } => {
            let rows = all
                .iter()
                .map(|h| Ok((h, load(&store, h)?)))
                .collect::<Result<Vec<_>>>()?;
            if json {
                let rows: Vec<_> = rows
                    .iter()
                    .map(|(host, state)| serde_json::json!({ "host": host, "state": state }))
                    .collect();
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else if rows.is_empty() {
                println!("No paired servers. Add one with `ionic remote add <host>`.");
            } else {
                for (host, r) in rows {
                    println!("{host:<24} {}", describe(&r));
                }
            }
        }
        Cmd::Remove { host, json } => {
            if !all.contains(&host) {
                bail!(
                    "{} isn't paired. See `ionic remote list`.",
                    host.escape_default()
                );
            }
            all.retain(|h| *h != host);
            store.set("remotes", &serde_json::to_string(&all)?)?;
            store.unset(&format!("remote:{host}"))?;
            if json {
                println!("{}", serde_json::json!({ "removed": host }));
            } else {
                println!("{host} is no longer read. Its past activity stays in your history.");
            }
        }
    }
    Ok(())
}

pub fn describe(r: &Remote) -> String {
    match (&r.error, r.last_ok_ms) {
        (Some(e), _) => e.clone(),
        (None, Some(ms)) => format!(
            "read {}, clock {} apart",
            super::pause::clock(ms),
            seconds(r.offset_ms)
        ),
        (None, None) => "not read yet".into(),
    }
}

fn seconds(ms: i64) -> String {
    format!("{:.1} s", ms.unsigned_abs() as f64 / 1000.0)
}

/// Reads every paired server. One that is offline doesn't stop the rest.
pub fn pull_all(store: &mut Store) -> Result<()> {
    for host in hosts(store)? {
        let mut r = load(store, &host)?;
        let result = pull(store, &host, &mut r);
        r.error = result.err().map(|e| format!("{e:#}"));
        // It may have been removed while we were waiting for it.
        if hosts(store)?.contains(&host) {
            save(store, &host, &r)?;
        }
    }
    Ok(())
}

fn pull(store: &mut Store, host: &str, r: &mut Remote) -> Result<usize> {
    let mut added = 0;
    for page in 0..100 {
        let (header, offset, lines) = ask(host, r.last_id)?;
        if header.machine == store.machine()? {
            bail!("{host} is this computer, so there is nothing to pair.");
        }
        if header.machine != r.machine {
            if page > 0 {
                bail!("The computer at {host} changed during sync. Check the host and try again.")
            }
            // First contact, or Ionic's data there was replaced: its ids start over.
            let first = r.machine.is_empty() && r.last_id == 0;
            *r = Remote {
                machine: header.machine.clone(),
                ..Remote::default()
            };
            if !first {
                continue;
            }
        }
        r.offset_ms = offset;
        let now = now_ms();
        let pauses = Pauses::load(store)?;
        let mut events = Vec::new();
        for line in &lines {
            match check(line, &header.machine, offset, now) {
                Some(e) if !pauses.covers(e.ts_ms) => events.push(e),
                Some(_) => {}
                None => r.rejected += 1,
            }
        }
        added += store.add_events(&events)?;
        let progress = header.last_id > r.last_id;
        r.last_id = r.last_id.max(header.last_id);
        r.last_ok_ms = Some(now);
        r.error = None;
        if !header.more || !progress {
            return Ok(added);
        }
    }
    Ok(added)
}

/// Accepts only what an agent log can produce, with this clock's times. The
/// server may be someone else's or run another version.
fn check(line: &str, machine: &str, offset: i64, now: i64) -> Option<Event> {
    const DAY: i64 = 86_400_000;
    let mut e: Event = serde_json::from_str(line).ok()?;
    e.ts_ms = e.ts_ms.checked_sub(offset)?;
    let short = |s: &str| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control);
    let project_ok = |p: &Option<Project>| {
        p.as_ref().is_none_or(|p| {
            p.key.len() <= 2000
                && (p.key.starts_with("git:")
                    || p.key.starts_with("path:")
                        && p.key.rsplit(':').next().is_some_and(|h| {
                            h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())
                        }))
                && p.name.len() <= 2000
                && !p.name.contains(['/', '\\'])
                && !(p.key.clone() + &p.name).chars().any(char::is_control)
        })
    };
    let kind_ok = match &e.kind {
        Kind::Desktop { .. } => false,
        Kind::Prompt {
            session, project, ..
        }
        | Kind::TurnStart { session, project } => short(session) && project_ok(project),
        Kind::TurnAlive { session }
        | Kind::TurnEnd { session, .. }
        | Kind::Lines { session, .. } => short(session),
    };
    let ok = kind_ok
        && e.machine == machine
        && scan::SOURCES.contains(&e.source.as_str())
        && short(&e.uniq)
        && e.uniq.starts_with(&format!("{}:", e.source))
        && (now - 400 * DAY..now + 3_600_000).contains(&e.ts_ms);
    ok.then_some(e)
}

/// Runs `ionic events` on the server. Returns its header, how far ahead its
/// clock is, and the event lines.
fn ask(host: &str, since_id: i64) -> Result<(Header, i64, Vec<String>)> {
    check_host(host)?;
    // Commands over SSH get a short PATH that often misses ~/.local/bin.
    let script = format!(
        "PATH=\"$HOME/.local/bin:$HOME/.cargo/bin:$PATH\" ionic events --since-id {since_id} --json"
    );
    let mut child = Command::new("ssh")
        .args([
            "-T",
            "-a",
            "-x",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ServerAliveInterval=15",
            "--",
            host,
        ])
        .arg(format!("sh -c '{script}'"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| anyhow!("ssh didn't start ({e}). Install OpenSSH, then try again."))?;
    let stdout = child.stdout.take().context("no output from ssh")?;
    // Read on another thread, so a server that hangs can be given up on.
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(answer(BufReader::new(stdout)));
    });
    let answer = receive.recv_timeout(TIMEOUT);
    // A host can close stdout and leave the ssh session open.
    if child.try_wait()?.is_none() {
        // Either it hung or it is sending something else. Nothing more is wanted.
        // Give ssh a moment to exit by itself, because its code says what went wrong.
        for _ in 0..20 {
            if child.try_wait()?.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if child.try_wait()?.is_none() {
            let _ = child.kill();
        }
    }
    let status = child.wait()?;
    match (answer, status.code()) {
        (Ok(Ok(answer)), Some(0)) => Ok(answer),
        (Err(_), _) => bail!("{host} took too long to answer. Check it with `ssh {host}`."),
        (_, Some(127)) => bail!(
            "Ionic isn't installed on {host}. Install it there, then run `ionic remote add {host}`."
        ),
        (_, Some(255)) => {
            bail!("ssh could not connect. Check that `ssh {host}` works without a password prompt.")
        }
        _ => {
            bail!("{host} gave an answer Ionic doesn't understand. Update Ionic on both computers.")
        }
    }
}

fn answer(mut out: impl BufRead) -> Result<(Header, i64, Vec<String>)> {
    let first = short_line(&mut out)?.context("empty answer")?;
    // The header is sent right after the server reads its clock.
    let received = now_ms();
    let header: Header = serde_json::from_str(&first)?;
    if header.ionic != 1
        || header.machine.is_empty()
        || header.machine.len() > 100
        || !header
            .machine
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || header.last_id < 0
    {
        bail!("unknown format");
    }
    let mut lines = Vec::new();
    while let Some(line) = short_line(&mut out)? {
        if lines.len() == PAGE {
            bail!("too many events");
        }
        lines.push(line);
    }
    let offset = header.now_ms.checked_sub(received).context("bad clock")?;
    Ok((header, offset, lines))
}

fn short_line(out: &mut impl BufRead) -> Result<Option<String>> {
    let mut line = String::new();
    if out.take(MAX_LINE).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    if !line.ends_with('\n') {
        bail!("cut off or too long");
    }
    Ok(Some(line))
}

/// `ionic events`: agent events recorded on this machine, for a paired one.
pub fn events(since_id: i64) -> Result<()> {
    let mut store = Store::open_default()?;
    // Reading the logs first means nothing has to run here all the time.
    scan::scan(&mut store)?;
    let machine = store.machine()?;
    let mut last_id = store
        .conn
        .query_row("SELECT coalesce(max(id), 0) FROM events", [], |r| r.get(0))?;
    let mut stmt = store.conn.prepare(
        "SELECT id, json FROM events WHERE id > ?1 AND id <= ?2 AND json_extract(json, '$.source') <> 'desktop'
         AND json_extract(json, '$.machine') = ?3 ORDER BY id LIMIT ?4",
    )?;
    let rows = stmt.query_map(
        rusqlite::params![since_id, last_id, machine, PAGE as i64],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    )?;
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let more = rows.len() == PAGE;
    if more {
        last_id = rows.last().map_or(last_id, |r| r.0);
    }
    let mut out = std::io::stdout().lock();
    let header = |now_ms| Header {
        ionic: 1,
        machine: machine.clone(),
        now_ms,
        last_id,
        more,
    };
    writeln!(out, "{}", serde_json::to_string(&header(now_ms()))?)?;
    out.flush()?;
    let mut out = std::io::BufWriter::new(out);
    for (_, json) in rows {
        let mut event: Event = serde_json::from_str(&json)?;
        if let Kind::Prompt {
            project: Some(p), ..
        }
        | Kind::TurnStart {
            project: Some(p), ..
        } = &mut event.kind
        {
            p.name = crate::model::project_label(&p.name).into();
        }
        writeln!(out, "{}", serde_json::to_string(&event)?)?;
    }
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Origin;

    #[test]
    fn hosts_cannot_become_options() {
        for ok in ["lioness", "me@box.example.com", "10.0.0.1", "fe80::1"] {
            assert!(check_host(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "-oProxyCommand=x",
            "me@-oProxyCommand=x",
            "a b",
            "a;b",
            "$(x)",
            "a@b@c",
            "a\nb",
            "a%b",
        ] {
            assert!(check_host(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_plausible_agent_events_are_accepted() {
        let now = 1_800_000_000_000;
        let good = Event {
            ts_ms: now - 10_000,
            source: "claude".into(),
            machine: "srv".into(),
            uniq: "claude:prompt:1".into(),
            kind: Kind::Prompt {
                session: "s".into(),
                project: None,
                words: 3,
                origin: Origin::App,
            },
        };
        let test = |e: &Event| check(&serde_json::to_string(e).unwrap(), "srv", 5_000, now);
        assert_eq!(test(&good).unwrap().ts_ms, now - 15_000);
        let bad = [
            Event {
                kind: Kind::TurnStart {
                    session: "s".into(),
                    project: Some(Project {
                        key: "git:example.org/me/beam".into(),
                        name: r"C:\private\beam".into(),
                    }),
                },
                ..good.clone()
            },
            Event {
                kind: Kind::Desktop {
                    app: "x".into(),
                    input: true,
                },
                ..good.clone()
            },
            Event {
                source: "desktop".into(),
                ..good.clone()
            },
            Event {
                machine: "other".into(),
                ..good.clone()
            },
            Event {
                uniq: "codex:prompt:1".into(),
                ..good.clone()
            },
            Event {
                ts_ms: now + 86_400_000,
                ..good.clone()
            },
            Event {
                ts_ms: i64::MIN,
                ..good.clone()
            },
            Event {
                kind: Kind::TurnAlive {
                    session: "\u{1b}[2J".into(),
                },
                ..good.clone()
            },
        ];
        assert!(bad.iter().all(|e| test(e).is_none()));
    }

    #[test]
    fn answers_are_limited() {
        let header = r#"{"ionic":1,"machine":"m","now_ms":0,"last_id":4,"more":false}"#;
        assert!(
            answer(format!("{}\n", header.replace("\"m\"", "\"/private/path\"")).as_bytes())
                .is_err()
        );
        let (h, offset, lines) = answer(format!("{header}\n{{}}\n").as_bytes()).unwrap();
        assert_eq!((h.last_id, lines.len()), (4, 1));
        assert!((offset + now_ms()).abs() < 1_000);
        assert!(answer(&b"Welcome to Ubuntu\n"[..]).is_err());
        assert!(answer(format!("{header}\n{}", "x".repeat(20_000)).as_bytes()).is_err());
        assert!(answer(format!("{header}\n{}", "{}\n".repeat(PAGE + 1)).as_bytes()).is_err());
        assert!(answer(format!("{header}\n{{\"cut").as_bytes()).is_err());
    }
}
