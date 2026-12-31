//! Starting at login, per user and without admin rights.

use super::is_running;
use crate::store::Store;
use anyhow::{Context, Result, bail};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// What installing the service means on this system.
struct Plan {
    /// The file to write, if this system uses one.
    file: Option<(PathBuf, String)>,
    start: Vec<Vec<String>>,
    stop: Vec<Vec<String>>,
}

fn words(line: &str) -> Vec<String> {
    line.split(' ').map(str::to_owned).collect()
}

/// Settings of this shell that the service needs too.
fn environment() -> Vec<(&'static str, String)> {
    ["IONIC_HOME", "CLAUDE_CONFIG_DIR", "CODEX_HOME"]
        .into_iter()
        .filter_map(|k| Some((k, std::env::var(k).ok().filter(|v| !v.is_empty())?)))
        .collect()
}

#[cfg(target_os = "linux")]
fn plan(exe: &Path) -> Result<Plan> {
    let dirs = directories::BaseDirs::new().context("no home folder found")?;
    Ok(Plan {
        file: Some((
            dirs.config_dir().join("systemd/user/ionic.service"),
            unit(exe, &environment()),
        )),
        start: vec![
            words("systemctl --user daemon-reload"),
            words("systemctl --user enable ionic.service"),
            words("systemctl --user restart ionic.service"),
        ],
        stop: vec![words("systemctl --user disable --now ionic.service")],
    })
}

#[cfg(any(target_os = "linux", test))]
fn unit(exe: &Path, env: &[(&str, String)]) -> String {
    // `%` and `$` mean something to systemd, even inside quotes.
    let quote = |s: &str| {
        format!(
            "\"{}\"",
            s.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('%', "%%")
        )
    };
    let env: String = env
        .iter()
        .map(|(k, v)| format!("Environment={}\n", quote(&format!("{k}={v}"))))
        .collect();
    let exe = quote(&exe.display().to_string()).replace('$', "$$");
    format!(
        "[Unit]\nDescription=Ionic time tracker\n\n[Service]\nExecStart={exe} run\n{env}Restart=on-failure\nRestartSec=10\nNice=10\n\n[Install]\nWantedBy=default.target\n"
    )
}

#[cfg(target_os = "macos")]
fn plan(exe: &Path) -> Result<Plan> {
    let dirs = directories::BaseDirs::new().context("no home folder found")?;
    let file = dirs
        .home_dir()
        .join("Library/LaunchAgents/ionic.tracker.plist");
    let uid = Command::new("id")
        .arg("-u")
        .output()
        .context("finding your user id")?;
    let uid = String::from_utf8_lossy(&uid.stdout).trim().to_owned();
    let mut start = words(&format!("launchctl bootstrap gui/{uid}"));
    start.push(file.display().to_string());
    Ok(Plan {
        file: Some((file, plist(exe, &environment()))),
        start: vec![start],
        stop: vec![words(&format!("launchctl bootout gui/{uid}/ionic.tracker"))],
    })
}

#[cfg(any(target_os = "macos", test))]
fn plist(exe: &Path, env: &[(&str, String)]) -> String {
    let xml = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let env: String = env
        .iter()
        .map(|(k, v)| format!("    <key>{k}</key><string>{}</string>\n", xml(v)))
        .collect();
    let exe = xml(&exe.display().to_string());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>ionic.tracker</string>
  <key>ProgramArguments</key><array><string>{exe}</string><string>run</string></array>
  <key>EnvironmentVariables</key><dict>
{env}  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>LimitLoadToSessionType</key><string>Aqua</string>
</dict>
</plist>
"#
    )
}

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
fn plan(exe: &Path) -> Result<Plan> {
    // The Run key can't set variables, and a permanent one would affect other programs.
    if let Some((name, _)) = environment().first() {
        bail!(
            "The background service on Windows can't use {name}. Unset it, or use `ionic run` instead."
        );
    }
    let exe = exe.display().to_string();
    let mut add = words(&format!("reg add {RUN_KEY} /v Ionic /t REG_SZ /f /d"));
    add.push(format!("\"{exe}\" run --detach"));
    Ok(Plan {
        file: None,
        start: vec![add, vec![exe, "run".into(), "--detach".into()]],
        stop: vec![words(&format!("reg delete {RUN_KEY} /v Ionic /f"))],
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn plan(_: &Path) -> Result<Plan> {
    bail!("Ionic can't start itself on this system. Run `ionic run` from your own startup script.")
}

pub fn installed() -> bool {
    #[cfg(windows)]
    return quiet(&words(&format!("reg query {RUN_KEY} /v Ionic"))).is_ok();
    #[cfg(not(windows))]
    plan(Path::new("ionic")).is_ok_and(|p| p.file.is_some_and(|(path, _)| path.exists()))
}

pub fn start(print: bool) -> Result<()> {
    let plan = plan(&std::env::current_exe().context("finding the ionic program")?)?;
    if print {
        if let Some((path, text)) = &plan.file {
            println!("Would write {}:\n\n{text}", path.display());
        }
        println!("Would run:");
        for command in &plan.start {
            println!("  {}", command.join(" "));
        }
        return Ok(());
    }
    if installed() {
        stop_running(&plan);
    }
    if is_running() {
        bail!(
            "Ionic is already running in another window. Stop it with Ctrl-C there, then run `ionic start` again."
        );
    }
    if let Some((path, text)) = &plan.file {
        std::fs::create_dir_all(path.parent().context("no folder for the service")?)?;
        std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))?;
    }
    for command in &plan.start {
        quiet(command).map_err(|e| {
            anyhow::anyhow!("The background service didn't start: {e}. `ionic run` still works in a terminal you keep open.")
        })?;
    }
    if !wait_until(true) {
        bail!("The service was installed but isn't running yet. Check `ionic status` in a minute.");
    }
    println!(
        "Ionic is tracking, now and every time you log in. See what it reads with `ionic status`."
    );
    Ok(())
}

pub fn stop() -> Result<()> {
    let was_running = is_running();
    let was_installed = installed();
    remove()?;
    match (was_installed, was_running) {
        (_, true) | (true, _) => println!("Stopped. Start again with `ionic start`."),
        _ => println!("Ionic wasn't running."),
    }
    Ok(())
}

/// Stops the service and removes its login entry.
fn remove() -> Result<()> {
    let plan = plan(&std::env::current_exe()?)?;
    if installed() {
        stop_running(&plan);
        if let Some((path, _)) = &plan.file {
            std::fs::remove_file(path).with_context(|| format!("removing {}", path.display()))?;
        }
        #[cfg(target_os = "linux")]
        let _ = quiet(&words("systemctl --user daemon-reload"));
    }
    if !wait_until(false) {
        bail!("Ionic is still running, probably in another window. Press Ctrl-C there.");
    }
    Ok(())
}

fn stop_running(plan: &Plan) {
    for command in &plan.stop {
        // It fails when the service is already stopped; what matters is checked after.
        let _ = quiet(command);
    }
    #[cfg(windows)]
    if is_running() {
        // Holding the lock proves the saved process id is still ours.
        let service = Store::open_default()
            .ok()
            .and_then(|s| s.get("service").ok().flatten());
        if let Some(s) = service.and_then(|s| serde_json::from_str::<super::run::Service>(&s).ok())
        {
            let _ = quiet(&words(&format!("taskkill /PID {} /F", s.pid)));
        }
    }
    wait_until(false);
}

fn wait_until(running: bool) -> bool {
    for _ in 0..25 {
        if is_running() == running {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

fn quiet(command: &[String]) -> Result<()> {
    let out = Command::new(&command[0])
        .args(&command[1..])
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("`{}` isn't available", command[0]))?;
    if !out.status.success() {
        let text = String::from_utf8_lossy(&out.stderr);
        let line = text
            .lines()
            .rfind(|l| !l.trim().is_empty())
            .unwrap_or("it gave no reason")
            .trim()
            .trim_end_matches('.');
        bail!("`{}` failed ({line})", command[0]);
    }
    Ok(())
}

/// Starts `ionic run` without a window and returns.
pub fn detach() -> Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("run")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .spawn()
        .context("starting ionic in the background")?;
    Ok(())
}

pub fn uninstall(delete_data: bool) -> Result<()> {
    remove()?;
    println!("The background service is gone.");
    let home = Store::home()?;
    if home.join("ionic.db").exists() {
        if delete_data
            || confirm(&format!(
                "Delete everything Ionic recorded, in {}? This can't be undone.",
                home.display()
            ))?
        {
            let signed_in = home.join("login.json").exists();
            delete(&home)?;
            println!("Your data on this computer is deleted.");
            if signed_in {
                println!(
                    "What you synced is still on the web. Delete it in your account's settings there."
                );
            }
        } else {
            println!(
                "Your data is still in {}. Delete it with `ionic uninstall --delete-data`.",
                home.display()
            );
        }
    }
    println!(
        "To finish, delete the program itself: {}",
        std::env::current_exe()?.display()
    );
    Ok(())
}

fn confirm(question: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        return Ok(false);
    }
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// Removes only files Ionic made: `IONIC_HOME` can point at any folder.
fn delete(home: &Path) -> Result<()> {
    for name in [
        "login.json",
        "login.tmp",
        "ionic.db",
        "ionic.db-wal",
        "ionic.db-shm",
        "run.lock",
        "scan.lock",
        "sync.lock",
    ] {
        match std::fs::remove_file(home.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("deleting {name}"));
            }
            _ => {}
        }
    }
    // Fails when something else is in there, which is then not ours to delete.
    let _ = std::fs::remove_dir(home);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_files_escape_paths() {
        let env = [("IONIC_HOME", "/a b/50%\"".to_owned())];
        let text = unit(Path::new("/opt/my $apps/ionic"), &env);
        assert!(
            text.contains("ExecStart=\"/opt/my $$apps/ionic\" run\n"),
            "{text}"
        );
        assert!(
            text.contains("Environment=\"IONIC_HOME=/a b/50%%\\\"\"\n"),
            "{text}"
        );
        let text = plist(
            Path::new("/Apps/R&D/ionic"),
            &[("CODEX_HOME", "<x>".into())],
        );
        assert!(
            text.contains("<string>/Apps/R&amp;D/ionic</string><string>run</string>"),
            "{text}"
        );
        assert!(
            text.contains("<key>CODEX_HOME</key><string>&lt;x&gt;</string>"),
            "{text}"
        );
    }

    #[test]
    fn deleting_data_leaves_other_files() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("q");
        std::fs::create_dir(&home).unwrap();
        for f in ["ionic.db", "login.json", "sync.lock", "mine.txt"] {
            std::fs::write(home.join(f), "").unwrap();
        }
        delete(&home).unwrap();
        let left: Vec<_> = std::fs::read_dir(&home)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["mine.txt"]);
    }
}
