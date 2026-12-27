//! Open projects of each window, kept between runs.
//!
//! Every window writes `$XDG_DATA_HOME/wapi/session/<id>.json` and holds `<id>.lock` (flock)
//! while it runs. A window that starts normally takes over the sessions whose lock is free
//! (windows closed or crashed). Drafts and unsaved edits are kept too, so nothing is lost.

use std::fs;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Request, new_id, write_atomic};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Sel {
    File(String),
    Draft(String),
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DraftRec {
    pub id: String,
    pub req: Request,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProjectRec {
    pub path: PathBuf,
    #[serde(default)]
    pub env: String,
    #[serde(default)]
    pub selected: Option<Sel>,
    #[serde(default)]
    pub folded: Vec<String>,
    /// Variables set by scripts, per environment.
    #[serde(default)]
    pub script_vars: std::collections::BTreeMap<String, crate::vars::Vars>,
    #[serde(default)]
    pub drafts: Vec<DraftRec>,
    /// Unsaved edits of request files: (relative path, request).
    #[serde(default)]
    pub edits: Vec<(String, Request)>,
}

#[derive(Serialize, Deserialize, Default, Debug)]
pub struct SessionFile {
    pub active: usize,
    pub projects: Vec<ProjectRec>,
}

struct Lock {
    file: fs::File,
}

impl Lock {
    fn try_take(path: &Path) -> Option<Lock> {
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .ok()?;
        // SAFETY: plain flock on an fd we own.
        let r = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        (r == 0).then_some(Lock { file })
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_UN) };
    }
}

fn base_dir() -> PathBuf {
    w11ui::xdg::data_home().join(crate::APP_ID).join("session")
}

pub struct Session {
    json: PathBuf,
    lock_path: PathBuf,
    _lock: Lock,
    adopted: Vec<(PathBuf, PathBuf, Lock)>,
}

impl Session {
    /// This window's session; with `adopt`, also the projects of the sessions no window holds.
    pub fn start(adopt: bool) -> std::io::Result<(Session, SessionFile)> {
        let base = base_dir();
        fs::create_dir_all(&base)?;
        let mut found = SessionFile::default();
        let mut adopted = vec![];
        if adopt {
            let mut files: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(&base)?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "json"))
                .map(|p| {
                    (
                        fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH),
                        p,
                    )
                })
                .collect();
            files.sort();
            for (_, json) in files {
                let lock_path = json.with_extension("lock");
                let Some(lock) = Lock::try_take(&lock_path) else { continue };
                if let Some(f) = fs::read(&json)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<SessionFile>(&b).ok())
                {
                    for p in f.projects.into_iter().enumerate() {
                        if p.0 == f.active {
                            found.active = found.projects.len();
                        }
                        // the same folder twice: the newer session wins
                        found.projects.retain(|x| x.path != p.1.path);
                        found.projects.push(p.1);
                    }
                }
                adopted.push((json, lock_path, lock));
            }
            found.active = found.active.min(found.projects.len().saturating_sub(1));
        }
        let id = new_id();
        let json = base.join(format!("{id}.json"));
        let lock_path = base.join(format!("{id}.lock"));
        let lock = Lock::try_take(&lock_path).ok_or_else(|| std::io::Error::other("cannot lock the session"))?;
        Ok((Session { json, lock_path, _lock: lock, adopted }, found))
    }

    pub fn save(&mut self, f: &SessionFile) {
        if let Ok(s) = serde_json::to_string_pretty(f) {
            if let Err(e) = write_atomic(&self.json, s.as_bytes()) {
                eprintln!("session: {e}");
                return;
            }
        }
        for (json, lock_path, lock) in self.adopted.drain(..) {
            let _ = fs::remove_file(json);
            let _ = fs::remove_file(lock_path);
            drop(lock);
        }
    }

    pub fn remove(&mut self) {
        let _ = fs::remove_file(&self.json);
        let _ = fs::remove_file(&self.lock_path);
    }
}
