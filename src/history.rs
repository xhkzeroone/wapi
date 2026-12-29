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
    /// Name of the file with what was sent and what came back (`history/<id>.json`);
    /// empty for items written before it was kept.
    #[serde(default)]
    pub id: String,
}

/// What went on the wire and what came back, for looking at a send again.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Exchange {
    pub sent: Sent,
    /// `None`: the request failed (the error is in the [`Item`]).
    pub response: Option<Received>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Sent {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// The body as text (lossy), `None` without a body.
    pub body: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Received {
    pub status: u16,
    pub reason: String,
    pub version: String,
    pub ms: u64,
    pub headers: Vec<(String, String)>,
    /// Final URL (after redirects).
    pub url: String,
    /// The body (bytes; JSON arrays of numbers are large, so kept as text when it is UTF-8).
    pub body: Body,
    /// The body was longer than [`MAX_BODY`] and is cut.
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum Body {
    Text(String),
    Bytes(Vec<u8>),
}

impl Default for Body {
    fn default() -> Self {
        Body::Text(String::new())
    }
}

/// Longest response body kept (the history is for looking, the full answer is a Send away).
pub const MAX_BODY: usize = 1 << 20;

impl Received {
    pub fn from_response(r: &crate::http::Response) -> Received {
        let cut = &r.body[..r.body.len().min(MAX_BODY)];
        let body = match std::str::from_utf8(cut) {
            Ok(s) => Body::Text(s.to_string()),
            Err(_) => Body::Bytes(cut.to_vec()),
        };
        Received {
            status: r.status,
            reason: r.reason.clone(),
            version: r.version.clone(),
            ms: r.elapsed.as_millis() as u64,
            headers: r.headers.clone(),
            url: r.url.clone(),
            body,
            truncated: r.body.len() > MAX_BODY,
        }
    }

    pub fn to_response(&self) -> crate::http::Response {
        crate::http::Response {
            status: self.status,
            reason: self.reason.clone(),
            version: self.version.clone(),
            elapsed: std::time::Duration::from_millis(self.ms),
            headers: self.headers.clone(),
            body: match &self.body {
                Body::Text(s) => s.clone().into_bytes(),
                Body::Bytes(b) => b.clone(),
            },
            url: self.url.clone(),
        }
    }
}

impl Sent {
    pub fn from_prepared(p: &crate::http::Prepared) -> Sent {
        Sent {
            method: p.method.clone(),
            url: p.url.clone(),
            headers: p.headers.clone(),
            body: p.body.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()),
        }
    }

    /// As on the wire, for the Raw tab.
    pub fn raw(&self) -> String {
        let mut s = format!("{} {}\n", self.method, self.url);
        for (k, v) in &self.headers {
            s.push_str(&format!("{k}: {v}\n"));
        }
        if let Some(b) = &self.body {
            s.push('\n');
            s.push_str(b);
            s.push('\n');
        }
        s
    }
}

fn dir() -> PathBuf {
    w11ui::xdg::data_home().join(crate::APP_ID).join("history")
}

/// A new file name for an exchange.
pub fn new_id() -> String {
    format!("{}-{}", now(), crate::model::new_id())
}

pub fn save_exchange(id: &str, e: &Exchange) {
    let _ = std::fs::create_dir_all(dir());
    if let Ok(s) = serde_json::to_string(e) {
        let _ = crate::model::write_atomic(&dir().join(format!("{id}.json")), s.as_bytes());
    }
}

pub fn load_exchange(id: &str) -> Option<Exchange> {
    if id.is_empty() || id.contains('/') {
        return None;
    }
    let b = std::fs::read(dir().join(format!("{id}.json"))).ok()?;
    serde_json::from_slice(&b).ok()
}

/// Exchange files no item names any more (dropped from the end, or cleared).
fn prune(all: &[Item]) {
    let keep: std::collections::HashSet<&str> = all.iter().map(|h| h.id.as_str()).collect();
    let Ok(rd) = std::fs::read_dir(dir()) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_suffix(".json") {
            if !keep.contains(id) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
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
    prune(all);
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
