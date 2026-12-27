//! Requests, environments and project folders, stored as plain files that are easy to keep in git.
//!
//! ```text
//! shop-api/                  the project (one tab)
//!   env/dev.json             an environment: { "host": "http://127.0.0.1:8080", "token": "…" }
//!   env/prod.json
//!   ping.req.json            a request at the top level
//!   users/get-user.req.json  a request in the group "users"
//!   orders/create.req.json
//! ```
//!
//! Request files end in `.req.json`, so the folder can also hold other files (a README, the
//! code of the API…). Sub-folders are groups; `env/` and hidden folders are not.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const REQ_EXT: &str = ".req.json";
pub const ENV_DIR: &str = "env";

pub const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Kv {
    pub key: String,
    pub value: String,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}

impl Kv {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Kv {
        Kv {
            key: key.into(),
            value: value.into(),
            enabled: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Auth {
    #[default]
    None,
    Bearer {
        token: String,
    },
    Basic {
        username: String,
        password: String,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum BodyKind {
    #[default]
    None,
    Json,
    Text,
    Form,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Body {
    #[serde(rename = "type", default)]
    pub kind: BodyKind,
    /// JSON or text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// `application/x-www-form-urlencoded` fields.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub form: Vec<Kv>,
}

/// JavaScript run before the request goes and after the answer comes (see `script.rs`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Scripts {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pre: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub post: String,
}

impl Scripts {
    pub fn is_empty(&self) -> bool {
        self.pre.trim().is_empty() && self.post.trim().is_empty()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Request {
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Kv>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Kv>,
    #[serde(default, skip_serializing_if = "is_no_auth")]
    pub auth: Auth,
    #[serde(default, skip_serializing_if = "is_no_body")]
    pub body: Body,
    #[serde(default, skip_serializing_if = "Scripts::is_empty")]
    pub scripts: Scripts,
}

fn is_no_auth(a: &Auth) -> bool {
    *a == Auth::None
}
fn is_no_body(b: &Body) -> bool {
    b.kind == BodyKind::None && b.text.is_empty() && b.form.is_empty()
}

impl Default for Request {
    fn default() -> Self {
        Request {
            name: String::new(),
            method: "GET".into(),
            url: String::new(),
            params: vec![],
            headers: vec![],
            auth: Auth::None,
            body: Body::default(),
            scripts: Scripts::default(),
        }
    }
}

impl Request {
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).unwrap_or_default();
        s.push('\n');
        s
    }

    pub fn load(p: &Path) -> Result<Request, String> {
        let b = std::fs::read(p).map_err(|e| e.to_string())?;
        serde_json::from_slice(&b).map_err(|e| e.to_string())
    }

    /// Name to show: the request's own name, or its URL.
    pub fn label(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.clone();
        }
        let u = self.url.trim();
        if u.is_empty() {
            return String::new();
        }
        // "{{host}}/users/42" -> "/users/42"
        let rest = match u.find("://") {
            Some(i) => &u[i + 3..],
            None => u.strip_prefix("{{").and_then(|r| r.split_once("}}")).map_or(u, |x| x.1),
        };
        match rest.find('/') {
            Some(i) if u.contains("://") || u.starts_with("{{") => rest[i..].to_string(),
            _ => rest.to_string(),
        }
    }

    /// Path and query split: query parameters of the URL move into `params`.
    pub fn split_query(&mut self) {
        let Some((base, q)) = self.url.split_once('?') else {
            return;
        };
        let base = base.to_string();
        for part in q.split('&').filter(|s| !s.is_empty()) {
            let (k, v) = part.split_once('=').unwrap_or((part, ""));
            self.params.push(Kv::new(url_decode(k), url_decode(v)));
        }
        self.url = base;
    }
}

/// Short, coloured label of a method in the list.
pub fn method_short(m: &str) -> &str {
    match m {
        "DELETE" => "DEL",
        "OPTIONS" => "OPT",
        "PATCH" => "PATCH",
        m => m,
    }
}

pub fn method_color(m: &str, dark: bool) -> egui::Color32 {
    use egui::Color32 as C;
    let (d, l) = match m {
        "GET" => (C::from_rgb(0x6c, 0xcb, 0x5f), C::from_rgb(0x0f, 0x7b, 0x0f)),
        "POST" => (C::from_rgb(0xf2, 0xa6, 0x3b), C::from_rgb(0xb3, 0x5c, 0x00)),
        "PUT" => (C::from_rgb(0x60, 0xa5, 0xfa), C::from_rgb(0x00, 0x5f, 0xb8)),
        "PATCH" => (C::from_rgb(0xc0, 0x84, 0xfc), C::from_rgb(0x88, 0x30, 0xc8)),
        "DELETE" => (C::from_rgb(0xf8, 0x71, 0x71), C::from_rgb(0xc4, 0x2b, 0x1c)),
        _ => (C::from_gray(0xa0), C::from_gray(0x60)),
    };
    if dark { d } else { l }
}

// ---------------------------------------------------------------------------------------------
// Environments

/// Variables of one environment, in file order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Env {
    pub name: String,
    pub vars: Vec<Kv>,
}

impl Env {
    pub fn load(p: &Path) -> Result<Env, String> {
        let b = std::fs::read(p).map_err(|e| e.to_string())?;
        let v: serde_json::Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
        let obj = v.as_object().ok_or("not a JSON object")?;
        let vars = obj
            .iter()
            .map(|(k, v)| {
                Kv::new(
                    k.clone(),
                    match v {
                        serde_json::Value::String(s) => s.clone(),
                        v => v.to_string(),
                    },
                )
            })
            .collect();
        let name = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Env { name, vars })
    }

    pub fn to_json(&self) -> String {
        let mut m = serde_json::Map::new();
        for kv in &self.vars {
            if !kv.key.trim().is_empty() {
                m.insert(kv.key.trim().to_string(), serde_json::Value::String(kv.value.clone()));
            }
        }
        let mut s = serde_json::to_string_pretty(&serde_json::Value::Object(m)).unwrap_or_default();
        s.push('\n');
        s
    }

    pub fn map(&self) -> BTreeMap<String, String> {
        self.vars
            .iter()
            .filter(|k| k.enabled && !k.key.is_empty())
            .map(|k| (k.key.clone(), k.value.clone()))
            .collect()
    }

    /// Looks like production: drawn in red so nobody sends there by mistake.
    pub fn is_prod(&self) -> bool {
        let n = self.name.to_lowercase();
        n.starts_with("prod") || n == "live" || n == "production"
    }
}

// ---------------------------------------------------------------------------------------------
// Project folder

/// One request file found in the project.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Path relative to the project, with `/` ("users/get-user.req.json").
    pub rel: String,
    /// Group: the folder, relative ("users"), empty at the top level.
    pub group: String,
    pub req: Result<Request, String>,
    pub mtime: Option<std::time::SystemTime>,
}

/// What is on disk: requests and environments.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub entries: Vec<Entry>,
    /// Groups, also empty ones, sorted.
    pub groups: Vec<String>,
    pub envs: Vec<Env>,
}

const SKIP_DIRS: [&str; 5] = ["node_modules", "target", "vendor", "dist", "build"];
const MAX_DEPTH: usize = 4;
const MAX_FILES: usize = 5000;

pub fn scan(root: &Path) -> Scan {
    let mut s = Scan::default();
    walk(root, root, 0, &mut s);
    s.entries.sort_by(|a, b| {
        (a.group.to_lowercase(), a.rel.to_lowercase()).cmp(&(b.group.to_lowercase(), b.rel.to_lowercase()))
    });
    s.groups.sort_by_key(|g| g.to_lowercase());
    s.groups.dedup();
    if let Ok(rd) = std::fs::read_dir(root.join(ENV_DIR)) {
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        files.sort();
        for p in files {
            match Env::load(&p) {
                Ok(e) => s.envs.push(e),
                Err(e) => eprintln!("{}: {e}", p.display()),
            }
        }
    }
    // dev, test, staging … first, prod last
    s.envs.sort_by_key(|e| (e.is_prod(), env_rank(&e.name), e.name.clone()));
    s
}

fn env_rank(n: &str) -> u8 {
    match n.to_lowercase().as_str() {
        "local" => 0,
        "dev" | "development" => 1,
        "test" | "qa" => 2,
        "staging" | "stage" => 3,
        _ => 4,
    }
}

fn walk(root: &Path, dir: &Path, depth: usize, s: &mut Scan) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if s.entries.len() >= MAX_FILES {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth == 0 && name == ENV_DIR {
                continue;
            }
            if SKIP_DIRS.contains(&name.as_str()) || depth + 1 > MAX_DEPTH {
                continue;
            }
            s.groups.push(rel_of(root, &p));
            walk(root, &p, depth + 1, s);
        } else if name.ends_with(REQ_EXT) {
            let rel = rel_of(root, &p);
            let group = rel.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
            s.entries.push(Entry {
                rel,
                group,
                req: Request::load(&p),
                mtime: e.metadata().and_then(|m| m.modified()).ok(),
            });
        }
    }
}

pub fn rel_of(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// File name from a request name: "Lấy user" -> "lay-user".
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        let c = fold_vietnamese(c);
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "request".into() } else { out }
}

/// Lower case without Vietnamese marks, for search ("Lấy" matches "lay").
pub fn fold(s: &str) -> String {
    s.chars().map(fold_vietnamese).collect::<String>().to_lowercase()
}

fn fold_vietnamese(c: char) -> char {
    const GROUPS: [(&str, char); 14] = [
        ("àáảãạăằắẳẵặâầấẩẫậ", 'a'),
        ("ÀÁẢÃẠĂẰẮẲẴẶÂẦẤẨẪẬ", 'A'),
        ("èéẻẽẹêềếểễệ", 'e'),
        ("ÈÉẺẼẸÊỀẾỂỄỆ", 'E'),
        ("ìíỉĩị", 'i'),
        ("ÌÍỈĨỊ", 'I'),
        ("òóỏõọôồốổỗộơờớởỡợ", 'o'),
        ("ÒÓỎÕỌÔỒỐỔỖỘƠỜỚỞỠỢ", 'O'),
        ("ùúủũụưừứửữự", 'u'),
        ("ÙÚỦŨỤƯỪỨỬỮỰ", 'U'),
        ("ỳýỷỹỵ", 'y'),
        ("ỲÝỶỸỴ", 'Y'),
        ("đ", 'd'),
        ("Đ", 'D'),
    ];
    for (set, r) in GROUPS {
        if set.contains(c) {
            return r;
        }
    }
    c
}

/// A free file name for a new request in `group`.
pub fn free_rel(root: &Path, group: &str, name: &str) -> String {
    let base = slug(name);
    let dir = if group.is_empty() { root.to_path_buf() } else { root.join(group) };
    let mut n = 1;
    loop {
        let file = if n == 1 { format!("{base}{REQ_EXT}") } else { format!("{base}-{n}{REQ_EXT}") };
        if !dir.join(&file).exists() {
            return if group.is_empty() { file } else { format!("{group}/{file}") };
        }
        n += 1;
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        if let Ok(m) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&tmp, m.permissions());
        }
        let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        std::fs::rename(&tmp, &target)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    format!(
        "{:x}{:05x}{:x}{:x}",
        t.as_secs(),
        t.subsec_micros(),
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

pub fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(v) => {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                    None => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Percent-encode a query key or value. `{{var}}` is left alone (it is replaced later).
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("Lấy user"), "lay-user");
        assert_eq!(slug("Hủy đơn #3"), "huy-don-3");
        assert_eq!(slug("  "), "request");
    }

    #[test]
    fn labels() {
        let mut r = Request { url: "{{host}}/ping".into(), ..Default::default() };
        assert_eq!(r.label(), "/ping");
        r.url = "http://127.0.0.1:8080/users/1".into();
        assert_eq!(r.label(), "/users/1");
    }

    #[test]
    fn query_split() {
        let mut r = Request { url: "{{host}}/s?q=a%20b&lang=vi".into(), ..Default::default() };
        r.split_query();
        assert_eq!(r.url, "{{host}}/s");
        assert_eq!(r.params, vec![Kv::new("q", "a b"), Kv::new("lang", "vi")]);
    }

    #[test]
    fn request_roundtrip() {
        let r = Request {
            name: "x".into(),
            method: "POST".into(),
            url: "{{host}}/a".into(),
            headers: vec![Kv { key: "A".into(), value: "1".into(), enabled: false }],
            auth: Auth::Bearer { token: "{{token}}".into() },
            body: Body { kind: BodyKind::Json, text: "{}".into(), form: vec![] },
            ..Default::default()
        };
        let back: Request = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(back, r);
    }
}
