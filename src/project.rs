//! One open project (a tab): its requests, drafts, environments and the last responses.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::http::{Job, Response};
use crate::json_view::JsonView;
use crate::model::{self, Env, Request, Scan};
use crate::session::{DraftRec, ProjectRec, Sel};
use crate::vars::Vars;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ReqTab {
    #[default]
    Params,
    Auth,
    Headers,
    Body,
    Scripts,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum RespTab {
    #[default]
    Body,
    Headers,
    Raw,
    /// Tests and console of the scripts.
    Scripts,
}

pub struct RespView {
    pub resp: Response,
    pub json: Option<JsonView>,
    /// Body as text (shortened when very large).
    pub text: String,
    pub raw: String,
    pub sent_url: String,
}

/// A send opened again from the history: when it was, and whether its answer was kept.
#[derive(Clone, Debug)]
pub struct FromHistory {
    pub id: String,
    pub time: u64,
    /// The answer was not kept (sent before the history kept answers), or was cut.
    pub note: Option<String>,
}

/// Longest body shown as text; the rest can be copied.
const MAX_TEXT: usize = 1 << 20;

impl RespView {
    /// `sent`: the request as it went on the wire, shown over the answer in Raw.
    pub fn new(resp: Response, sent_url: String, sent: Option<&crate::history::Sent>) -> RespView {
        let ctype = resp.header("content-type").unwrap_or("").to_lowercase();
        let looks_json = ctype.contains("json")
            || matches!(resp.body.iter().find(|b| !b.is_ascii_whitespace()), Some(b'{' | b'['));
        let json = looks_json
            .then(|| serde_json::from_slice::<serde_json::Value>(&resp.body).ok())
            .flatten()
            .map(JsonView::new);
        let mut text = String::from_utf8_lossy(&resp.body[..resp.body.len().min(MAX_TEXT)]).into_owned();
        if resp.body.len() > MAX_TEXT {
            text.push_str("\n…");
        }
        let mut raw = sent.map(|s| s.raw() + "\n").unwrap_or_default();
        raw.push_str(&format!("{} {} {}\n", resp.version.replace("HTTP_", "HTTP/").replace('_', "."), resp.status, resp.reason));
        for (k, v) in &resp.headers {
            raw.push_str(&format!("{k}: {v}\n"));
        }
        raw.push('\n');
        raw.push_str(&text);
        RespView { resp, json, text, raw, sent_url }
    }
}

pub struct Item {
    pub sel: Sel,
    pub req: Request,
    /// What is on disk; `None` for drafts.
    pub saved: Option<Request>,
    /// The file could not be read.
    pub broken: Option<String>,
    pub mtime: Option<std::time::SystemTime>,
    pub req_tab: ReqTab,
    pub resp_tab: RespTab,
    pub resp: Option<RespView>,
    pub error: Option<String>,
    pub job: Option<Job>,
    /// What the scripts of the last send did.
    pub reports: Vec<crate::script::Report>,
    /// The Scripts tab shows the post-response script.
    pub post_script: bool,
    /// The file is gone but the item had unsaved changes.
    pub missing: bool,
    /// Opened from the history (a draft with the request and the answer of that send).
    pub from_history: Option<FromHistory>,
}

impl Item {
    pub fn new(sel: Sel, req: Request, saved: Option<Request>) -> Item {
        let req_tab = match req.body.kind {
            model::BodyKind::None => ReqTab::Params,
            _ if req.params.is_empty() => ReqTab::Body,
            _ => ReqTab::Params,
        };
        Item {
            sel,
            req,
            saved,
            broken: None,
            mtime: None,
            req_tab,
            resp_tab: RespTab::Body,
            resp: None,
            error: None,
            job: None,
            reports: vec![],
            post_script: false,
            missing: false,
            from_history: None,
        }
    }

    pub fn is_draft(&self) -> bool {
        matches!(self.sel, Sel::Draft(_))
    }

    pub fn modified(&self) -> bool {
        match &self.saved {
            Some(s) => *s != self.req || self.missing,
            None => false,
        }
    }

    pub fn rel(&self) -> Option<&str> {
        match &self.sel {
            Sel::File(r) => Some(r),
            Sel::Draft(_) => None,
        }
    }

    pub fn group(&self) -> &str {
        self.rel().and_then(|r| r.rsplit_once('/')).map_or("", |x| x.0)
    }
}

/// The View choices and the divider of a project tab, for that tab only (a new tab starts as
/// they were last set; the History list starts closed and the divider at a third).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabView {
    pub history: bool,
    pub curl_pane: bool,
    pub status_bar: bool,
    pub redirects: bool,
    /// Share of the right pane given to the request.
    pub split: f32,
}

impl TabView {
    pub fn from_settings(s: &crate::settings::Settings) -> TabView {
        TabView {
            history: false,
            curl_pane: s.curl_pane,
            status_bar: s.status_bar,
            redirects: s.follow_redirects,
            split: crate::settings::SPLIT_DEFAULT,
        }
    }
}

pub struct Project {
    pub id: String,
    pub view: TabView,
    pub root: PathBuf,
    pub name: String,
    pub items: Vec<Item>,
    pub groups: Vec<String>,
    pub envs: Vec<Env>,
    pub env: String,
    pub selected: Option<Sel>,
    pub folded: HashSet<String>,
    pub search: String,
    /// Variables set by scripts, per environment: they win over the env file and are never
    /// written into it (tokens stay out of git).
    pub script_vars: std::collections::BTreeMap<String, Vars>,
    last_scan: Instant,
    pub generation: u64,
}

impl Project {
    pub fn open(root: &Path) -> Result<Project, String> {
        if !root.is_dir() {
            return Err(tr!("err.not_dir"));
        }
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        let mut p = Project {
            id: model::new_id(),
            view: TabView::from_settings(&crate::settings::Settings::load()),
            root: root.to_path_buf(),
            name,
            items: vec![],
            groups: vec![],
            envs: vec![],
            env: String::new(),
            selected: None,
            folded: HashSet::new(),
            search: String::new(),
            script_vars: Default::default(),
            last_scan: Instant::now(),
            generation: 0,
        };
        p.apply_scan(model::scan(root));
        p.env = p.envs.first().map(|e| e.name.clone()).unwrap_or_default();
        p.selected = p.items.first().map(|i| i.sel.clone());
        Ok(p)
    }

    pub fn restore(rec: &ProjectRec) -> Option<Project> {
        let mut p = Project::open(&rec.path).ok()?;
        for d in &rec.drafts {
            p.items.insert(0, Item::new(Sel::Draft(d.id.clone()), d.req.clone(), None));
        }
        for (rel, req) in &rec.edits {
            match p.find_mut(&Sel::File(rel.clone())) {
                Some(it) => it.req = req.clone(),
                None => {
                    // the file went away while it had unsaved changes: keep them
                    let mut it = Item::new(Sel::File(rel.clone()), req.clone(), Some(req.clone()));
                    it.missing = true;
                    p.items.push(it);
                }
            }
        }
        if p.envs.iter().any(|e| e.name == rec.env) {
            p.env = rec.env.clone();
        }
        if let Some(s) = &rec.selected {
            if p.find(s).is_some() {
                p.selected = Some(s.clone());
            }
        }
        p.folded = rec.folded.iter().cloned().collect();
        p.script_vars = rec.script_vars.clone();
        Some(p)
    }

    pub fn record(&self, keep_changes: bool) -> ProjectRec {
        ProjectRec {
            path: self.root.clone(),
            env: self.env.clone(),
            selected: self.selected.clone(),
            folded: self.folded.iter().cloned().collect(),
            script_vars: self.script_vars.clone(),
            drafts: self
                .items
                .iter()
                .filter_map(|i| match &i.sel {
                    Sel::Draft(id) => Some(DraftRec { id: id.clone(), req: i.req.clone() }),
                    _ => None,
                })
                .collect(),
            edits: if keep_changes {
                self.items
                    .iter()
                    .filter(|i| i.modified())
                    .filter_map(|i| Some((i.rel()?.to_string(), i.req.clone())))
                    .collect()
            } else {
                vec![]
            },
        }
    }

    /// Read the folder again (other programs and `git pull` change it).
    pub fn rescan_if_due(&mut self, every: Duration) -> bool {
        if self.last_scan.elapsed() < every {
            return false;
        }
        self.rescan();
        true
    }

    pub fn rescan(&mut self) {
        self.last_scan = Instant::now();
        let s = model::scan(&self.root);
        self.apply_scan(s);
    }

    fn apply_scan(&mut self, s: Scan) {
        let mut seen = HashSet::new();
        for e in s.entries {
            seen.insert(e.rel.clone());
            let sel = Sel::File(e.rel.clone());
            let (req, broken) = match e.req {
                Ok(r) => (r, None),
                Err(err) => (Request::default(), Some(err)),
            };
            match self.items.iter_mut().find(|i| i.sel == sel) {
                Some(it) => {
                    it.missing = false;
                    if it.mtime != e.mtime {
                        it.mtime = e.mtime;
                        if !it.modified() || it.broken.is_some() {
                            it.req = req.clone();
                        }
                        it.saved = Some(req);
                        it.broken = broken;
                        self.generation += 1;
                    }
                }
                None => {
                    let mut it = Item::new(sel, req.clone(), Some(req));
                    it.broken = broken;
                    it.mtime = e.mtime;
                    self.items.push(it);
                    self.generation += 1;
                }
            }
        }
        // files that are gone: dropped, unless they hold unsaved changes
        let before = self.items.len();
        self.items.retain_mut(|i| match &i.sel {
            Sel::File(rel) if !seen.contains(rel) => {
                if i.modified() || i.missing {
                    i.missing = true;
                    true
                } else {
                    false
                }
            }
            _ => true,
        });
        if self.items.len() != before {
            self.generation += 1;
        }
        if let Some(s) = &self.selected {
            if !self.items.iter().any(|i| &i.sel == s) {
                self.selected = self.items.first().map(|i| i.sel.clone());
            }
        }
        self.groups = s.groups;
        for it in &self.items {
            let g = it.group().to_string();
            if !g.is_empty() && !self.groups.contains(&g) {
                self.groups.push(g);
            }
        }
        self.groups.sort_by_key(|g| g.to_lowercase());
        if s.envs != self.envs {
            self.envs = s.envs;
            if !self.envs.iter().any(|e| e.name == self.env) {
                self.env = self.envs.first().map(|e| e.name.clone()).unwrap_or_default();
            }
        }
    }

    pub fn find(&self, s: &Sel) -> Option<&Item> {
        self.items.iter().find(|i| &i.sel == s)
    }

    pub fn find_mut(&mut self, s: &Sel) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| &i.sel == s)
    }

    pub fn current(&self) -> Option<&Item> {
        self.selected.as_ref().and_then(|s| self.find(s))
    }

    pub fn current_mut(&mut self) -> Option<&mut Item> {
        let s = self.selected.clone()?;
        self.find_mut(&s)
    }

    pub fn modified(&self) -> bool {
        self.items.iter().any(|i| i.modified())
    }

    pub fn env(&self) -> Option<&Env> {
        self.envs.iter().find(|e| e.name == self.env)
    }

    /// Variables of the current environment, with the ones scripts set on top.
    pub fn vars(&self) -> Vars {
        let mut v = self.env().map(|e| e.map()).unwrap_or_default();
        if let Some(s) = self.script_vars.get(&self.env) {
            v.extend(s.iter().map(|(k, x)| (k.clone(), x.clone())));
        }
        v
    }

    /// Apply what a script set or removed (`unset` takes the script's value away; a value of
    /// the env file shows again).
    pub fn apply_script_vars(&mut self, set: &[(String, Option<String>)]) {
        if set.is_empty() {
            return;
        }
        let m = self.script_vars.entry(self.env.clone()).or_default();
        for (k, v) in set {
            match v {
                Some(v) => {
                    m.insert(k.clone(), v.clone());
                }
                None => {
                    m.remove(k);
                }
            }
        }
        if m.is_empty() {
            self.script_vars.remove(&self.env);
        }
        self.generation += 1;
    }

    pub fn script_var_count(&self) -> usize {
        self.script_vars.get(&self.env).map_or(0, |m| m.len())
    }

    pub fn clear_script_vars(&mut self) {
        self.script_vars.remove(&self.env);
        self.generation += 1;
    }

    pub fn new_draft(&mut self, req: Request) -> Sel {
        let sel = Sel::Draft(model::new_id());
        let n = self.items.iter().filter(|i| i.is_draft()).count();
        self.items.insert(n, Item::new(sel.clone(), req, None));
        self.selected = Some(sel.clone());
        self.generation += 1;
        sel
    }

    /// Write a request file. Returns the error text on failure.
    pub fn save(&mut self, sel: &Sel) -> Result<(), String> {
        let root = self.root.clone();
        let it = self.find_mut(sel).ok_or("gone")?;
        let rel = it.rel().ok_or("draft")?.to_string();
        let p = root.join(&rel);
        model::write_atomic(&p, it.req.to_json().as_bytes()).map_err(|e| e.to_string())?;
        it.saved = Some(it.req.clone());
        it.missing = false;
        it.broken = None;
        it.mtime = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
        self.generation += 1;
        Ok(())
    }

    /// Save a draft as a file in `group`; the draft becomes that file.
    pub fn save_draft(&mut self, sel: &Sel, name: &str, group: &str) -> Result<Sel, String> {
        let group = group.trim().trim_matches('/').to_string();
        if group.split('/').any(|g| g.starts_with('.') || g == "..") || (group == model::ENV_DIR) {
            return Err(tr!("err.bad_group"));
        }
        let rel = model::free_rel(&self.root, &group, name);
        let it = self.find_mut(sel).ok_or("gone")?;
        it.req.name = name.trim().to_string();
        let p = self.root.join(&rel);
        let it = self.find_mut(sel).ok_or("gone")?;
        model::write_atomic(&p, it.req.to_json().as_bytes()).map_err(|e| e.to_string())?;
        let new = Sel::File(rel);
        it.sel = new.clone();
        it.saved = Some(it.req.clone());
        it.mtime = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
        if self.selected.as_ref() == Some(sel) {
            self.selected = Some(new.clone());
        }
        if !group.is_empty() && !self.groups.contains(&group) {
            self.groups.push(group.clone());
            self.groups.sort_by_key(|g| g.to_lowercase());
        }
        // keep the list in file order
        self.items.sort_by_key(|i| match &i.sel {
            Sel::Draft(_) => (0, String::new(), String::new()),
            Sel::File(r) => (1, i.group().to_lowercase(), r.to_lowercase()),
        });
        self.generation += 1;
        Ok(new)
    }

    pub fn save_env(&mut self, env: &Env) -> Result<(), String> {
        let name = env.name.trim();
        if name.is_empty() || name.contains('/') || name.starts_with('.') {
            return Err(tr!("err.bad_env"));
        }
        let p = self.root.join(model::ENV_DIR).join(format!("{name}.json"));
        model::write_atomic(&p, env.to_json().as_bytes()).map_err(|e| e.to_string())?;
        self.rescan();
        self.env = name.to_string();
        Ok(())
    }

    /// Remove a request: drafts go at once, files go to the trash.
    pub fn delete(&mut self, sel: &Sel) -> Result<(), String> {
        if let Sel::File(rel) = sel {
            let p = self.root.join(rel);
            if p.exists() {
                trash(&p)?;
            }
        }
        let idx = self.items.iter().position(|i| &i.sel == sel);
        if let Some(i) = idx {
            self.items.remove(i);
            if self.selected.as_ref() == Some(sel) {
                self.selected = self.items.get(i.min(self.items.len().saturating_sub(1))).map(|i| i.sel.clone());
            }
        }
        self.generation += 1;
        Ok(())
    }
}

/// Move a file to the trash (`gio trash`, then `kioclient`), or say why not.
fn trash(p: &Path) -> Result<(), String> {
    for (cmd, args) in [("gio", vec!["trash"]), ("kioclient", vec!["move"])] {
        let mut c = std::process::Command::new(cmd);
        c.args(&args).arg(p);
        if cmd == "kioclient" {
            c.arg("trash:/");
        }
        if let Ok(st) = c.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status() {
            if st.success() && !p.exists() {
                return Ok(());
            }
        }
    }
    Err(tr!("err.trash"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wapi-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("env")).unwrap();
        std::fs::write(d.join("env/dev.json"), "{\"host\": \"http://127.0.0.1:1\"}").unwrap();
        d
    }

    #[test]
    fn draft_to_file_and_edit() {
        let d = tmp("draft");
        let mut p = Project::open(&d).unwrap();
        assert_eq!(p.env, "dev");
        assert!(p.items.is_empty());
        let s = p.new_draft(Request { url: "{{host}}/ping".into(), ..Default::default() });
        let f = p.save_draft(&s, "Kiểm tra", "health").unwrap();
        assert_eq!(f, Sel::File("health/kiem-tra.req.json".into()));
        assert!(d.join("health/kiem-tra.req.json").is_file());
        assert_eq!(p.groups, vec!["health".to_string()]);
        // edit, then save
        p.current_mut().unwrap().req.method = "HEAD".into();
        assert!(p.modified());
        p.save(&f).unwrap();
        assert!(!p.modified());
        // a fresh scan sees the same
        let q = Project::open(&d).unwrap();
        assert_eq!(q.items[0].req.method, "HEAD");
        assert_eq!(q.items[0].req.name, "Kiểm tra");
        // a second request with the same name gets its own file
        let mut p = q;
        let s2 = p.new_draft(Request::default());
        assert_eq!(p.save_draft(&s2, "Kiểm tra", "health").unwrap(), Sel::File("health/kiem-tra-2.req.json".into()));
        // unsaved edits survive a session round trip
        p.find_mut(&f).unwrap().req.url = "{{host}}/changed".into();
        let rec = p.record(true);
        let r = Project::restore(&rec).unwrap();
        assert_eq!(r.find(&f).unwrap().req.url, "{{host}}/changed");
        assert!(r.find(&f).unwrap().modified());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn env_save_and_bad_group() {
        let d = tmp("env");
        let mut p = Project::open(&d).unwrap();
        let e = Env { name: "prod".into(), vars: vec![model::Kv::new("host", "http://x.test")] };
        p.save_env(&e).unwrap();
        assert_eq!(p.envs.len(), 2);
        assert_eq!(p.env, "prod");
        assert!(p.env().unwrap().is_prod());
        let s = p.new_draft(Request::default());
        assert!(p.save_draft(&s, "x", "../out").is_err());
        assert!(p.save_draft(&s, "x", "env").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
