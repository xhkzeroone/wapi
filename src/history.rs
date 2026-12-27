//! Requests that were sent, newest first, in `$XDG_DATA_HOME/wapi/history.json`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::Request;

pub const MAX: usize = 300;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Item {
    /// Unix time, seconds.
    pub time: u64,
    pub project: PathBuf,
    #[serde(default)]
    pub env: String,
    /// The request as it was (variables not replaced).
    pub request: Request,
    /// URL as sent.
    pub url: String,
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub ms: u64,
    #[serde(default)]
    pub size: u64,
}

fn path() -> PathBuf {
    w11ui::xdg::data_home().join(crate::APP_ID).join("history.json")
}

pub fn load() -> Vec<Item> {
    std::fs::read(path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Add an item on top (the file is read again first: other windows add too).
pub fn push(item: Item) -> Vec<Item> {
    let mut all = load();
    all.insert(0, item);
    all.truncate(MAX);
    save(&all);
    all
}

pub fn save(all: &[Item]) {
    if let Ok(s) = serde_json::to_string(all) {
        let _ = crate::model::write_atomic(&path(), s.as_bytes());
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// "14:02" today, "26/12 14:02" before (local time).
pub fn when(t: u64) -> String {
    let (d, hm) = local(t);
    let (today, _) = local(now());
    if d == today {
        hm
    } else {
        format!("{} {hm}", d.rsplit_once('-').map_or(d.clone(), |(_, x)| x.to_string()))
    }
}

fn local(t: u64) -> (String, String) {
    // SAFETY: localtime_r writes into the tm we pass.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let tt = t as libc::time_t;
    unsafe { libc::localtime_r(&tt, &mut tm) };
    (
        format!("{}-{:02}/{:02}", tm.tm_year + 1900, tm.tm_mday, tm.tm_mon + 1),
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min),
    )
}
