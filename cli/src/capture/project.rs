//! Which project a folder belongs to. Reads Git's own files; never runs git,
//! so a repository can't run code through its config.

use crate::model::Project;
use crate::store::Store;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub struct Resolver {
    machine: String,
    /// Answers from earlier runs. The only source left once a folder is deleted.
    remembered: HashMap<String, Project>,
    fresh: HashMap<String, Rc<Project>>,
}

impl Resolver {
    pub fn load(store: &Store, machine: &str) -> anyhow::Result<Self> {
        let mut stmt = store
            .conn
            .prepare("SELECT substr(key, 9), value FROM kv WHERE key GLOB 'project:*'")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut remembered = HashMap::new();
        for row in rows {
            let (cwd, json) = row?;
            if let Ok(p) = serde_json::from_str(&json) {
                remembered.insert(cwd, p);
            }
        }
        Ok(Self {
            machine: machine.to_owned(),
            remembered,
            fresh: HashMap::new(),
        })
    }

    /// `hint` is a remote URL the log recorded, for folders that are gone.
    pub fn of(&mut self, cwd: &str, hint: Option<&str>) -> Rc<Project> {
        if let Some(p) = self.fresh.get(cwd) {
            return p.clone();
        }
        let p = Rc::new(self.resolve(cwd, hint));
        self.fresh.insert(cwd.to_owned(), p.clone());
        p
    }

    fn resolve(&self, cwd: &str, hint: Option<&str>) -> Project {
        let path = Path::new(cwd);
        let exists = path.is_dir();
        if !exists && let Some(p) = self.remembered.get(cwd) {
            return p.clone();
        }
        let path = &real(path);
        // A deleted folder inside a repository still belongs to it, so look at
        // the nearest parent that exists, but only accept it if it is a repository.
        let existing = path.ancestors().find(|p| p.is_dir());
        if let Some(repo) = existing.and_then(find_repo) {
            let key = repo
                .remote
                .as_deref()
                .and_then(remote_key)
                .unwrap_or_else(|| self.path_key(&repo.root));
            return Project {
                key: clean(&key),
                name: folder_name(&repo.root),
            };
        }
        if let Some(key) = hint.and_then(remote_key) {
            let name = clean(key.rsplit('/').next().unwrap_or(&key));
            return Project {
                key: clean(&key),
                name,
            };
        }
        Project {
            key: clean(&self.path_key(path)),
            name: folder_name(path),
        }
    }

    fn path_key(&self, path: &Path) -> String {
        use sha2::{Digest, Sha256};
        format!(
            "path:{}:{:x}",
            self.machine,
            Sha256::digest(path.as_os_str().as_encoded_bytes())
        )
    }

    /// Remembers what was resolved this time.
    pub fn save(&self, store: &Store) -> anyhow::Result<()> {
        for (cwd, p) in &self.fresh {
            if self.remembered.get(cwd) != Some(&**p) {
                store.set(&format!("project:{cwd}"), &serde_json::to_string(&**p)?)?;
            }
        }
        Ok(())
    }
}

/// Follows links, so one folder reached by two paths is one project. Works on
/// the part of the path that still exists.
fn real(path: &Path) -> PathBuf {
    let Some((base, full)) = path
        .ancestors()
        .find_map(|p| Some((p, p.canonicalize().ok()?)))
    else {
        return path.to_owned();
    };
    // Windows answers with an extended-length prefix that nobody would recognise.
    let full = full
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .map(PathBuf::from)
        .unwrap_or(full);
    match path.strip_prefix(base) {
        Ok(rest) if !rest.as_os_str().is_empty() => full.join(rest),
        _ => full,
    }
}

struct Repo {
    root: PathBuf,
    remote: Option<String>,
}

fn find_repo(start: &Path) -> Option<Repo> {
    start.ancestors().find_map(|dir| {
        let dot = dir.join(".git");
        if dot.join("HEAD").is_file() {
            return Some(Repo {
                root: dir.to_owned(),
                remote: origin_url(&dot),
            });
        }
        // Worktrees and submodules have a file here that points at the real folder.
        let text = read_small(&dot)?;
        let git_dir = absolute(dir, text.trim().strip_prefix("gitdir:")?.trim());
        let Some(common) = read_small(&git_dir.join("commondir")) else {
            return Some(Repo {
                root: dir.to_owned(),
                remote: origin_url(&git_dir),
            });
        };
        let common = absolute(&git_dir, common.trim());
        let root = if common.file_name().is_some_and(|n| n == ".git") {
            common.parent()?.to_owned()
        } else {
            common.clone()
        };
        Some(Repo {
            root: real(&root),
            remote: origin_url(&common),
        })
    })
}

fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 1 << 20 {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// Joins and removes `..` without needing the target to exist.
fn absolute(base: &Path, path: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for part in base.join(path).components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
}

fn origin_url(git_dir: &Path) -> Option<String> {
    let config = read_small(&git_dir.join("config"))?;
    let mut in_origin = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            in_origin = line == "[remote \"origin\"]";
        } else if in_origin
            && let Some((name, value)) = line.split_once('=')
            && name.trim().eq_ignore_ascii_case("url")
        {
            return Some(value.trim().trim_matches('"').to_owned());
        }
    }
    None
}

/// `git:<host/owner/repo>` for any way of writing the same remote. The parts
/// that can hold a password (user info, query) are dropped.
pub fn remote_key(url: &str) -> Option<String> {
    let url = url.trim();
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        if !matches!(
            scheme.to_ascii_lowercase().as_str(),
            "http" | "https" | "ssh" | "git" | "git+ssh"
        ) {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit('@').next()?;
        (
            host.rsplit_once(':').map_or(host, |(host, _port)| host),
            path,
        )
    } else {
        // `git@host:owner/repo`. One letter before the colon is a Windows drive.
        let (authority, path) = url.split_once(':')?;
        let host = authority.rsplit('@').next()?;
        if host.len() < 2 || host.contains(['/', '\\']) {
            return None;
        }
        (host, path)
    };
    let path = path.split(['?', '#']).next()?.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    let host = if host.eq_ignore_ascii_case("ssh.github.com") {
        "github.com"
    } else {
        host
    };
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!("git:{host}/{path}").to_lowercase())
}

fn folder_name(path: &Path) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let name = crate::model::project_label(&name);
    clean(name.strip_suffix(".git").unwrap_or(name))
}

/// Folder names end up in a terminal, so control characters must not survive.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(500).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn one_key_per_remote() {
        for url in [
            "git@github.com:Me/Beam.git",
            "https://github.com/me/beam",
            "https://user:s3cret@github.com/me/beam.git?token=s3cret",
            "ssh://git@github.com:22/me/beam.git/",
            "ssh://git@ssh.github.com:443/me/beam.git",
        ] {
            assert_eq!(
                remote_key(url).as_deref(),
                Some("git:github.com/me/beam"),
                "{url}"
            );
        }
        for url in [
            "/srv/beam.git",
            "C:\\code\\beam",
            "file:///srv/beam",
            "../beam",
        ] {
            assert_eq!(remote_key(url), None, "{url}");
        }
    }

    #[test]
    fn worktrees_and_deleted_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("q/ionic.db")).unwrap();
        let main = tmp.path().join("beam");
        let tree = tmp.path().join("trees/feature-x");
        fs::create_dir_all(main.join(".git/worktrees/x")).unwrap();
        fs::create_dir_all(main.join("src")).unwrap();
        fs::create_dir_all(&tree).unwrap();
        fs::write(main.join(".git/HEAD"), "ref: refs/heads/main").unwrap();
        fs::write(
            main.join(".git/config"),
            "[core]\n[remote \"origin\"]\n\turl = https://t:pw@github.com/me/beam.git\n",
        )
        .unwrap();
        fs::write(main.join(".git/worktrees/x/commondir"), "../..\n").unwrap();
        fs::write(
            tree.join(".git"),
            format!("gitdir: {}\n", main.join(".git/worktrees/x").display()),
        )
        .unwrap();

        let want = Project {
            key: "git:github.com/me/beam".into(),
            name: "beam".into(),
        };
        let tree = tree.to_str().unwrap();
        let mut r = Resolver::load(&store, "m").unwrap();
        assert_eq!(*r.of(tree, None), want);
        assert_eq!(*r.of(main.join("src").to_str().unwrap(), None), want);
        assert_eq!(
            *r.of(main.join("gone/deeper").to_str().unwrap(), None),
            want
        );
        r.save(&store).unwrap();

        fs::remove_dir_all(tree).unwrap();
        let mut r = Resolver::load(&store, "m").unwrap();
        assert_eq!(*r.of(tree, None), want);
        let gone = tmp.path().join("never-seen");
        let hinted = r.of(gone.to_str().unwrap(), Some("git@github.com:me/other.git"));
        assert_eq!(
            (hinted.key.as_str(), hinted.name.as_str()),
            ("git:github.com/me/other", "other")
        );
        let plain = real(tmp.path()).join("plain");
        let key = r.of(plain.to_str().unwrap(), None).key.clone();
        assert!(!key.contains("/"));
        assert_eq!(folder_name(Path::new(r"C:\private\beam")), "beam");
        assert_eq!(r.of(plain.to_str().unwrap(), None).key, key);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path(), tmp.path().join("link")).unwrap();
            assert_eq!(
                r.of(tmp.path().join("link/plain").to_str().unwrap(), None)
                    .key,
                key
            );
        }
    }
}
