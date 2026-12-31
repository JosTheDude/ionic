//! `ionic run`: the background loop. Each job has its own thread and database
//! connection, so one that fails or hangs doesn't stop the others.

use super::probe::{Desk, Probe};
use super::{lock_file, now_ms, pause::Pauses, probe, remote, scan};
use crate::model::Event;
use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::fs::TryLockError;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

const POLL: Duration = Duration::from_secs(5);
/// Background jobs whose failures `ionic status` reports.
pub const JOBS: [&str; 4] = ["desktop", "logs", "servers", "sync"];

/// What `ionic status` needs to know about the running service.
#[derive(Serialize, Deserialize)]
pub struct Service {
    pub pid: u32,
    pub started_ms: i64,
    pub version: String,
}

/// The desktop as the service sees it. A command run over SSH sees another one.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub struct Desktop {
    pub working: bool,
    /// The system read from, or why it can't be read.
    pub detail: String,
}

pub fn run() -> Result<()> {
    let lock = lock_file("run.lock")?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            bail!("Ionic is already running. Stop it with `ionic stop` first.")
        }
        Err(TryLockError::Error(e)) => return Err(e).context("locking the data folder"),
    }
    let store = Store::open_default()?;
    let service = Service {
        pid: std::process::id(),
        started_ms: now_ms(),
        version: env!("CARGO_PKG_VERSION").into(),
    };
    store.set("service", &serde_json::to_string(&service)?)?;
    for job in JOBS {
        store.unset(&format!("error:{job}"))?;
    }
    println!("Ionic is tracking. Press Ctrl-C to stop.");

    every("logs", 10, |store| scan::scan(store).map(drop));
    every("servers", 60, remote::pull_all);
    every("sync", 60, crate::answer::tick);
    // The desktop stays on the main thread: macOS only reports app switches there.
    watch_desktop();
}

/// Runs `job` on its own thread, forever, `secs` apart.
fn every(
    name: &'static str,
    secs: u64,
    mut job: impl FnMut(&mut Store) -> Result<()> + Send + 'static,
) {
    std::thread::spawn(move || {
        let mut last = None;
        loop {
            attempt(name, &mut last, &mut job);
            std::thread::sleep(Duration::from_secs(secs));
        }
    });
}

fn attempt(name: &str, last: &mut Option<String>, job: &mut dyn FnMut(&mut Store) -> Result<()>) {
    let result = catch_unwind(AssertUnwindSafe(|| job(&mut Store::open_default()?)))
        .unwrap_or_else(|_| Err(anyhow!("it crashed; the details are in the service's log")));
    let error = result.err().map(|e| format!("{e:#}"));
    if error == *last {
        return;
    }
    if let Some(e) = &error {
        eprintln!("[ionic] {name}: {e}");
    }
    // If even this fails the disk is the problem, and stderr already has it.
    let _ = Store::open_default().and_then(|s| match &error {
        Some(e) => s.set(&format!("error:{name}"), e),
        None => s.unset(&format!("error:{name}")),
    });
    *last = error;
}

fn watch_desktop() -> ! {
    let mut desk = Desk::default();
    let mut probe: Option<Box<dyn Probe>> = None;
    let mut store: Option<(Store, String)> = None;
    let (mut last_error, mut last_state, mut retry_in) = (None, None, 0);
    loop {
        if probe.is_none() && retry_in == 0 {
            let opened = probe::open();
            let state = match &opened {
                Ok(p) => Desktop {
                    working: true,
                    detail: p.name().into(),
                },
                Err(why) => Desktop {
                    working: false,
                    detail: why.clone(),
                },
            };
            #[cfg(target_os = "linux")]
            if opened.is_err() {
                adopt_desktop_environment();
            }
            if last_state.as_ref() != Some(&state)
                && let Ok(json) = serde_json::to_string(&state)
                && Store::open_default()
                    .and_then(|s| s.set("desktop", &json))
                    .is_ok()
            {
                last_state = Some(state);
            }
            probe = opened.ok();
            retry_in = 12;
        }
        retry_in = u32::saturating_sub(retry_in, 1);

        if let Some(p) = &mut probe {
            let mut alive = true;
            attempt("desktop", &mut last_error, &mut |_| {
                let sample = p.sample().inspect_err(|_| alive = false)?;
                if store.is_none() {
                    let s = Store::open_default()?;
                    let machine = s.machine()?;
                    store = Some((s, machine));
                }
                let (store, machine) = store.as_mut().context("no store")?;
                let now = now_ms();
                if Pauses::load(store)?.covers(now) {
                    desk = Desk::default();
                    return Ok(());
                }
                if let Some((ts_ms, kind)) = desk.observe(now, &sample)
                    && !Pauses::load(store)?.covers(ts_ms)
                {
                    let uniq = format!("desktop:{machine}:{ts_ms}");
                    store.add_events(&[Event {
                        ts_ms,
                        source: "desktop".into(),
                        machine: machine.clone(),
                        uniq,
                        kind,
                    }])?;
                }
                Ok(())
            });
            if !alive {
                probe = None;
            }
        }
        std::thread::sleep(POLL);
    }
}

/// systemd can start us before you log in to the desktop, and a process keeps
/// the environment it started with. Once systemd knows the display, start over
/// with it. Exec keeps the same process id and releases our locks.
#[cfg(target_os = "linux")]
fn adopt_desktop_environment() {
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    const NAMES: [&str; 4] = [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "XDG_SESSION_TYPE",
    ];
    let has = |name: &str| std::env::var_os(name).is_some();
    if !has("INVOCATION_ID") || has("DISPLAY") || has("WAYLAND_DISPLAY") {
        return;
    }
    let Ok(out) = Command::new("systemctl")
        .args(["--user", "show-environment"])
        .output()
    else {
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let found: Vec<_> = text
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| NAMES.contains(k))
        .collect();
    if found
        .iter()
        .any(|(k, _)| *k == "DISPLAY" || *k == "WAYLAND_DISPLAY")
        && let Ok(exe) = std::env::current_exe()
    {
        let error = Command::new(exe).arg("run").envs(found).exec();
        eprintln!("[ionic] desktop: could not restart with the desktop's settings ({error})");
    }
}
