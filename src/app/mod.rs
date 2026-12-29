//! The window: one tab per project in the title bar, the request list, the editor, the response.

mod dialogs;
mod ui;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Key, KeyboardShortcut, Modifiers, Ui};
use w11ui::GlobalMenu;
use w11ui::filechooser::{self, FileChooser, Outcome, WindowRef};
use w11ui::instance::Instance;
use w11ui::textinput::TextInput;

use crate::curl;
use crate::history;
use crate::http;
use crate::menu::{self, Action, MenuState};
use crate::model::{Env, Request};
use crate::project::{Project, RespView};
use crate::session::{Sel, Session, SessionFile};
use crate::settings::Settings;

pub use dialogs::Dialog;

pub struct App {
    settings: Settings,
    projects: Vec<Project>,
    active: usize,
    /// A Start tab after the projects ("+" opens it; picking a folder there turns it into the
    /// project). With no project at all the Start tab is always there.
    start: bool,
    session: Option<Session>,
    session_dirty: bool,
    session_gen: u64,
    last_session_save: Instant,
    instance: Option<Instance>,
    menu: Option<GlobalMenu<Action>>,
    ti: Option<TextInput>,
    first_frame: bool,
    pending: Vec<Action>,
    folder_dlg: Option<filechooser::Pending>,
    window: Option<WindowRef>,
    dialog: Option<Dialog>,
    error: Option<String>,
    about: bool,
    toast: Option<(String, Instant)>,
    history: Vec<history::Item>,
    focus_search: bool,
    focus_name: bool,
    focus_url: bool,
    /// Group a draft is meant for (from "New request in this group").
    draft_groups: HashMap<String, String>,
    last_title: String,
    closing: bool,
    recent_checked: Instant,
    /// Height of the request part, as drawn last.
    req_height: f32,
    /// Height of the request controls above the tab content, measured each frame.
    req_fixed_h: f32,
    /// A curl command pasted into the URL bar this frame.
    pending_import: Option<String>,
    pending_new_env: bool,
    pending_clear_script_vars: bool,
}

fn cmd() -> Modifiers {
    Modifiers::COMMAND
}

pub fn home() -> PathBuf {
    w11ui::xdg::home_dir()
}

/// `/home/me/x` -> `~/x`.
pub fn tilde(p: &Path) -> String {
    let h = home();
    match p.strip_prefix(&h) {
        Ok(r) if h != Path::new("/") => format!("~/{}", r.display()),
        _ => p.display().to_string(),
    }
}

fn spawn_self(args: &[&std::ffi::OsStr]) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe()?;
    std::process::Command::new(exe).args(args).process_group(0).spawn().map(|_| ())
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings, folders: Vec<PathBuf>, restore: bool) -> Self {
        let ctx = &cc.egui_ctx;
        w11ui::style::install(ctx, &w11ui::style::Options::default());
        let menu = match GlobalMenu::start(ctx) {
            Ok(m) => Some(m),
            Err(e) => {
                eprintln!("DBusMenu: {e}");
                None
            }
        };
        let (session, found) = match Session::start(restore) {
            Ok((s, f)) => (Some(s), f),
            Err(e) => {
                eprintln!("session: {e}");
                (None, SessionFile::default())
            }
        };
        let instance = match Instance::listen(crate::APP_ID, ctx) {
            Ok(i) => Some(i),
            Err(e) => {
                eprintln!("instance: {e}");
                None
            }
        };
        let req_height = 300.0;
        let mut app = App {
            settings,
            projects: vec![],
            active: 0,
            start: false,
            session,
            session_dirty: true,
            session_gen: 0,
            last_session_save: Instant::now(),
            instance,
            menu,
            ti: None,
            first_frame: true,
            pending: vec![],
            folder_dlg: None,
            window: None,
            dialog: None,
            error: None,
            about: false,
            toast: None,
            history: history::load(),
            focus_search: false,
            focus_name: false,
            focus_url: false,
            draft_groups: HashMap::new(),
            last_title: String::new(),
            closing: false,
            recent_checked: Instant::now(),
            req_height,
            req_fixed_h: 190.0,
            pending_import: None,
            pending_new_env: false,
            pending_clear_script_vars: false,
        };
        for r in &found.projects {
            if let Some(p) = Project::restore(r) {
                app.projects.push(p);
            }
        }
        app.active = found.active.min(app.projects.len().saturating_sub(1));
        for f in &folders {
            app.open_path(f);
        }
        app.save_session();
        app
    }

    // -----------------------------------------------------------------------------------------
    // Session

    fn session_file(&self) -> SessionFile {
        SessionFile {
            active: self.active,
            projects: self.projects.iter().map(|p| p.record(true)).collect(),
        }
    }

    fn generation(&self) -> u64 {
        self.projects
            .iter()
            .map(|p| p.generation + p.items.iter().map(|i| i.req.url.len() as u64 + i.req.name.len() as u64).sum::<u64>())
            .sum()
    }

    fn save_session(&mut self) {
        let f = self.session_file();
        if let Some(s) = &mut self.session {
            s.save(&f);
        }
        self.session_dirty = false;
        self.session_gen = self.generation();
        self.last_session_save = Instant::now();
    }

    fn shutdown(&mut self) {
        let f = self.session_file();
        if let Some(s) = &mut self.session {
            if f.projects.is_empty() {
                s.remove();
            } else {
                s.save(&f);
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Projects

    fn project(&self) -> Option<&Project> {
        self.projects.get(self.active)
    }

    fn project_mut(&mut self) -> Option<&mut Project> {
        self.projects.get_mut(self.active)
    }

    /// The View choices of the tab shown (the Start tab: as a new tab would get them).
    fn view(&self) -> crate::project::TabView {
        self.project()
            .map_or_else(|| crate::project::TabView::from_settings(&self.settings), |p| p.view)
    }

    /// A View choice of the tab shown: `f` changes that tab only; `keep` saves it as the
    /// choice of the tabs opened next.
    fn set_view(
        &mut self,
        f: impl FnOnce(&mut crate::project::TabView),
        keep: impl FnOnce(&mut crate::settings::Settings, &crate::project::TabView),
    ) {
        let mut v = self.view();
        f(&mut v);
        if let Some(p) = self.project_mut() {
            p.view = v;
        }
        keep(&mut self.settings, &v);
        self.settings.save();
    }

    fn activate(&mut self, i: usize) {
        if i < self.projects.len() {
            self.active = i;
            self.session_dirty = true;
        } else if i == self.projects.len() && self.start {
            self.active = i;
        }
    }

    /// Is the Start tab the one shown?
    fn on_start(&self) -> bool {
        self.active >= self.projects.len()
    }

    /// Number of tabs in the strip: the projects, plus the Start tab.
    fn tab_count(&self) -> usize {
        self.projects.len() + usize::from(self.start || self.projects.is_empty())
    }

    /// "+": a Start tab (the start page: open a folder, recent projects), not the folder dialog.
    fn new_start_tab(&mut self) {
        self.start = true;
        self.active = self.projects.len();
    }

    fn close_start_tab(&mut self) {
        if !self.projects.is_empty() {
            self.start = false;
            self.active = self.active.min(self.projects.len() - 1);
        }
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        if self.folder_dlg.is_some() {
            return;
        }
        let start = self
            .project()
            .and_then(|p| p.root.parent().map(Path::to_path_buf))
            .unwrap_or_else(home);
        let fc = FileChooser::folder()
            .title(tr!("dlg.open_folder"))
            .directory(start)
            .remember(crate::APP_ID);
        self.folder_dlg = Some(fc.spawn(ctx, self.window.clone()));
    }

    fn poll_folder_dialog(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.folder_dlg else { return };
        let Some(out) = d.poll(ctx) else { return };
        self.folder_dlg = None;
        if let Outcome::Accepted(s) = out {
            for p in s.paths {
                self.open_path(&p);
            }
        }
    }

    pub fn open_path(&mut self, path: &Path) {
        let mut path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        // a request file: open its project and select it
        let mut select = None;
        if path.is_file() {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name.ends_with(crate::model::REQ_EXT) {
                let mut root = path.parent().map(Path::to_path_buf).unwrap_or_default();
                // walk up while the parent looks like the project (has env/ or is a group)
                let mut up = root.clone();
                for _ in 0..4 {
                    if up.join(crate::model::ENV_DIR).is_dir() {
                        root = up.clone();
                        break;
                    }
                    match up.parent() {
                        Some(p) => up = p.to_path_buf(),
                        None => break,
                    }
                }
                select = Some(Sel::File(crate::model::rel_of(&root, &path)));
                path = root;
            }
        }
        if let Some(i) = self.projects.iter().position(|p| p.root == path) {
            self.activate(i);
        } else {
            match Project::open(&path) {
                Ok(p) => {
                    // opened from the Start tab: the project takes the Start tab's place
                    let from_start = self.start && self.on_start();
                    self.projects.push(p);
                    if from_start {
                        self.start = false;
                    }
                    let n = self.projects.len() - 1;
                    self.activate(n);
                    self.settings.add_recent(&path);
                }
                Err(e) => {
                    self.error = Some(tr!("err.open", p = tilde(&path), e = e));
                    return;
                }
            }
        }
        if let Some(s) = select {
            if let Some(p) = self.project_mut() {
                if p.find(&s).is_some() {
                    p.selected = Some(s);
                }
            }
        }
    }

    /// Close a project tab; asks first when it has unsaved changes (unless `force`).
    fn close_project(&mut self, i: usize, force: bool) {
        let Some(p) = self.projects.get(i) else { return };
        if !force && p.modified() {
            self.dialog = Some(Dialog::Unsaved { project: p.id.clone() });
            return;
        }
        self.projects.remove(i);
        if self.active >= self.projects.len() {
            self.active = self.projects.len().saturating_sub(1);
        } else if i < self.active {
            self.active -= 1;
        }
        self.session_dirty = true;
    }

    // -----------------------------------------------------------------------------------------
    // Requests

    fn toast(&mut self, s: String) {
        self.toast = Some((s, Instant::now()));
    }

    pub fn new_request(&mut self, group: Option<String>) {
        let Some(p) = self.project_mut() else { return };
        // the new draft must be in view
        p.search.clear();
        let sel = p.new_draft(Request { name: String::new(), ..Default::default() });
        if let (Some(g), Sel::Draft(id)) = (group, &sel) {
            self.draft_groups.insert(id.clone(), g);
        }
        self.focus_url = true;
        self.session_dirty = true;
    }

    fn duplicate(&mut self) {
        let Some(p) = self.project_mut() else { return };
        let Some(it) = p.current() else { return };
        let mut r = it.req.clone();
        let group = it.group().to_string();
        r.name = if r.name.is_empty() { String::new() } else { tr!("req.copy_of", n = r.name) };
        let sel = p.new_draft(r);
        if let Sel::Draft(id) = sel {
            self.draft_groups.insert(id, group);
        }
        self.session_dirty = true;
    }

    /// Save the selected request (a draft asks for its name and group first).
    fn save_current(&mut self) {
        let Some(p) = self.project() else { return };
        let Some(it) = p.current() else { return };
        let sel = it.sel.clone();
        if it.is_draft() {
            let name = if it.req.name.trim().is_empty() { it.req.label() } else { it.req.name.clone() };
            let group = match &sel {
                Sel::Draft(id) => self.draft_groups.get(id).cloned().unwrap_or_default(),
                _ => String::new(),
            };
            self.dialog = Some(Dialog::SaveDraft { project: p.id.clone(), sel, name, group, focus: true });
            return;
        }
        let res = self.project_mut().map(|p| p.save(&sel));
        if let Some(Err(e)) = res {
            self.error = Some(tr!("err.save", e = e));
        } else {
            self.session_dirty = true;
        }
    }

    fn save_all(&mut self, i: usize) -> bool {
        let Some(p) = self.projects.get_mut(i) else { return true };
        let sels: Vec<Sel> = p.items.iter().filter(|i| i.modified()).map(|i| i.sel.clone()).collect();
        for s in sels {
            if let Err(e) = p.save(&s) {
                self.error = Some(tr!("err.save", e = e));
                return false;
            }
        }
        self.session_dirty = true;
        true
    }

    fn send(&mut self, ctx: &egui::Context) {
        let timeout = Duration::from_secs(self.settings.timeout_secs.max(1));
        let follow = self.view().redirects;
        let Some(p) = self.project_mut() else { return };
        let vars = p.vars();
        let Some(it) = p.current_mut() else { return };
        if it.job.is_some() {
            return;
        }
        // "?a=1" typed in the URL goes to the Params table
        it.req.split_query();
        it.error = None;
        // a send from a history item: from now on it shows its own answer
        it.from_history = None;
        it.job = Some(http::send(
            it.req.clone(),
            vars,
            http::Options { timeout, follow_redirects: follow, max_body: 64 << 20 },
            ctx.clone(),
        ));
    }

    fn cancel(&mut self) {
        if let Some(it) = self.project_mut().and_then(|p| p.current_mut()) {
            if it.job.take().is_some() {
                it.error = Some(tr!("resp.cancelled"));
            }
        }
    }

    /// Answers that arrived; also writes the history.
    fn poll_jobs(&mut self, ctx: &egui::Context) {
        let mut busy = false;
        let mut done = vec![];
        for p in &mut self.projects {
            let env = p.env.clone();
            let root = p.root.clone();
            let mut sets = vec![];
            for it in &mut p.items {
                let Some(job) = &it.job else { continue };
                match job.poll() {
                    None => busy = true,
                    Some(out) => {
                        let job = it.job.take().unwrap();
                        let mut h = history::Item {
                            time: history::now(),
                            project: root.clone(),
                            env: env.clone(),
                            request: it.req.clone(),
                            url: out.prepared.url.clone(),
                            status: None,
                            error: None,
                            ms: job.started.elapsed().as_millis() as u64,
                            size: 0,
                            id: history::new_id(),
                        };
                        // what went out and what came back, to look at again from the history
                        let sent = history::Sent::from_prepared(&out.prepared);
                        let mut exchange = history::Exchange { sent: sent.clone(), response: None };
                        for r in &out.reports {
                            sets.extend(r.set.iter().cloned());
                        }
                        let pre_failed = out.reports.iter().any(|r| r.phase == crate::script::Phase::Pre && r.error.is_some());
                        let failed_tests = out.reports.iter().any(|r| r.error.is_some() || r.tests.iter().any(|t| !t.ok));
                        it.reports = out.reports;
                        match out.result {
                            Ok(r) => {
                                h.status = Some(r.status);
                                h.ms = r.elapsed.as_millis() as u64;
                                h.size = r.body.len() as u64;
                                exchange.response = Some(history::Received::from_response(&r));
                                it.error = None;
                                it.from_history = None;
                                it.resp = Some(RespView::new(r, out.prepared.url.clone(), Some(&sent)));
                                if it.resp_tab == crate::project::RespTab::Scripts && it.reports.is_empty() {
                                    it.resp_tab = crate::project::RespTab::Body;
                                }
                                if failed_tests {
                                    it.resp_tab = crate::project::RespTab::Scripts;
                                }
                            }
                            Err(e) => {
                                h.error = Some(e.clone());
                                it.error = Some(e);
                                if pre_failed {
                                    it.resp = None;
                                    it.resp_tab = crate::project::RespTab::Scripts;
                                }
                            }
                        }
                        history::save_exchange(&h.id, &exchange);
                        done.push(h);
                    }
                }
            }
            p.apply_script_vars(&sets);
        }
        for h in done {
            self.history = history::push(h);
        }
        if busy {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// The selected request as a curl command, variables of the current environment replaced.
    pub(super) fn current_curl(&self) -> Option<String> {
        let p = self.project()?;
        let it = p.current()?;
        let mut r = it.req.clone();
        r.split_query();
        Some(curl::generate(&http::prepare(&r, &p.vars())))
    }

    fn copy_curl(&mut self, ctx: &egui::Context) {
        let Some(cmd) = self.current_curl() else { return };
        ctx.copy_text(cmd);
        self.toast(tr!("toast.curl_copied"));
    }

    /// Put a curl command into the selected request (`replace`) or into a new draft.
    pub fn import_curl(&mut self, text: &str, replace: bool) -> Result<(), String> {
        let (mut r, skipped) = curl::parse(text)?;
        let Some(p) = self.project_mut() else { return Err(tr!("err.no_project")) };
        let current = p.current_mut().filter(|_| replace);
        match current {
            Some(it) => {
                // curl knows nothing of the name and the scripts: keep them
                r.name = it.req.name.clone();
                r.scripts = it.req.scripts.clone();
                it.req = r;
                it.req_tab = match it.req.body.kind {
                    crate::model::BodyKind::None => crate::project::ReqTab::Params,
                    _ => crate::project::ReqTab::Body,
                };
            }
            None => {
                p.new_draft(r);
            }
        }
        self.session_dirty = true;
        if skipped.is_empty() {
            self.toast(tr!("toast.curl_imported"));
        } else {
            self.toast(tr!("toast.curl_skipped", s = skipped.join(", ")));
        }
        Ok(())
    }

    fn set_env(&mut self, i: usize) {
        if let Some(p) = self.project_mut() {
            if let Some(e) = p.envs.get(i) {
                p.env = e.name.clone();
            }
        }
        self.session_dirty = true;
    }

    fn edit_env(&mut self, new: bool) {
        let Some(p) = self.project() else { return };
        let env = match (new, p.env()) {
            (false, Some(e)) => e.clone(),
            _ => Env {
                name: if p.envs.is_empty() { "dev".into() } else { String::new() },
                vars: if p.envs.is_empty() {
                    vec![crate::model::Kv::new("host", "http://127.0.0.1:8080")]
                } else {
                    p.env().map(|e| e.vars.iter().map(|k| crate::model::Kv::new(k.key.clone(), "")).collect()).unwrap_or_default()
                },
            },
        };
        let orig = if new { String::new() } else { env.name.clone() };
        self.dialog = Some(Dialog::EditEnv { project: p.id.clone(), orig, env, error: None });
    }

    fn run(&mut self, ctx: &egui::Context, a: Action) {
        use Action::*;
        match a {
            OpenFolder => self.open_dialog(ctx),
            OpenRecent(i) => {
                if let Some(p) = self.settings.recent.get(i).cloned() {
                    self.open_path(&p);
                }
            }
            ClearRecent => self.settings.clear_recent(),
            NewWindow => {
                let _ = spawn_self(&[crate::NEW_WINDOW_ARG.as_ref()]);
            }
            Save => self.save_current(),
            SaveAll => {
                let i = self.active;
                self.save_all(i);
            }
            Rescan => {
                if let Some(p) = self.project_mut() {
                    p.rescan();
                }
            }
            ShowFolder => {
                if let Some(p) = self.project() {
                    let target = p.current().and_then(|i| i.rel()).map(|r| p.root.join(r)).unwrap_or_else(|| p.root.clone());
                    w11ui::xdg::show_in_folder(&target);
                }
            }
            CloseProject => {
                if self.on_start() {
                    self.close_start_tab();
                } else {
                    let i = self.active;
                    self.close_project(i, false);
                }
            }
            CloseWindow => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            NewRequest => self.new_request(None),
            Duplicate => self.duplicate(),
            Rename => self.focus_name = true,
            Delete => {
                if let Some(p) = self.project() {
                    if let Some(it) = p.current() {
                        let name = it.req.label();
                        self.dialog = Some(Dialog::Delete { project: p.id.clone(), sel: it.sel.clone(), name });
                    }
                }
            }
            Send => self.send(ctx),
            Cancel => self.cancel(),
            CopyCurl => self.copy_curl(ctx),
            ImportCurl => {
                if self.project().is_some() {
                    self.dialog = Some(Dialog::ImportCurl { text: String::new(), error: None });
                }
            }
            // View choices: the tab shown only, kept for the tabs opened next
            ToggleRedirects => self.set_view(
                |v| v.redirects = !v.redirects,
                |s, v| s.follow_redirects = v.redirects,
            ),
            Search => {
                if let Some(p) = self.project_mut() {
                    p.view.history = false;
                }
                self.focus_search = true;
            }
            ToggleHistory => {
                if let Some(p) = self.project_mut() {
                    p.view.history = !p.view.history;
                }
            }
            ToggleCurlPane => {
                self.set_view(|v| v.curl_pane = !v.curl_pane, |s, v| s.curl_pane = v.curl_pane)
            }
            ToggleStatusBar => {
                self.set_view(|v| v.status_bar = !v.status_bar, |s, v| s.status_bar = v.status_bar)
            }
            SetEnv(i) => self.set_env(i),
            EditEnv => self.edit_env(false),
            SetLanguage(i) => {
                if let Some((code, _)) = w11ui::i18n::LANGUAGES.get(i) {
                    w11ui::i18n::set(code);
                    self.settings.language = code.to_string();
                    self.settings.save();
                }
            }
            About => self.about = true,
            NextTab => {
                let n = self.tab_count();
                if n > 0 {
                    self.activate((self.active + 1) % n);
                }
            }
            PrevTab => {
                let n = self.tab_count();
                if n > 0 {
                    self.activate((self.active + n - 1) % n);
                }
            }
        }
        ctx.request_repaint();
    }

    fn sending(&self) -> bool {
        self.project().and_then(|p| p.current()).is_some_and(|i| i.job.is_some())
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use Action::*;
        let c = cmd();
        let cs = Modifiers::COMMAND | Modifiers::SHIFT;
        let mut list: Vec<(Modifiers, Key, Action)> = vec![
            (cs, Key::N, NewWindow),
            (cs, Key::S, SaveAll),
            (cs, Key::W, CloseWindow),
            (cs, Key::C, CopyCurl),
            (cs, Key::Tab, PrevTab),
            (c, Key::Enter, Send),
            (c, Key::O, OpenFolder),
            (c, Key::S, Save),
            (c, Key::N, NewRequest),
            (c, Key::D, Duplicate),
            (c, Key::P, Search),
            (Modifiers::ALT, Key::P, ToggleCurlPane),
            (c, Key::H, ToggleHistory),
            (c, Key::I, ImportCurl),
            (c, Key::W, CloseProject),
            (c, Key::Tab, NextTab),
            (c, Key::PageDown, NextTab),
            (c, Key::PageUp, PrevTab),
            (Modifiers::NONE, Key::F5, Rescan),
            (Modifiers::NONE, Key::F2, Rename),
        ];
        if self.sending() {
            list.push((Modifiers::NONE, Key::Escape, Cancel));
        }
        let mut out = vec![];
        ctx.input_mut(|i| {
            for (m, k, a) in &list {
                if i.consume_shortcut(&KeyboardShortcut::new(*m, *k)) {
                    out.push(*a);
                }
            }
        });
        self.pending.extend(out);
    }

    fn menu_state(&self) -> MenuState {
        let p = self.project();
        let cur = p.and_then(|p| p.current());
        MenuState {
            has_project: p.is_some(),
            has_request: cur.is_some(),
            can_save: cur.is_some_and(|i| i.is_draft() || i.modified()),
            sending: cur.is_some_and(|i| i.job.is_some()),
            history: self.view().history,
            curl_pane: self.view().curl_pane,
            status_bar: self.view().status_bar,
            redirects: self.view().redirects,
            envs: p.map(|p| p.envs.iter().map(|e| e.name.clone()).collect()).unwrap_or_default(),
            env: p.and_then(|p| p.envs.iter().position(|e| e.name == p.env)),
            recent: self.settings.recent.iter().map(|p| tilde(p)).collect(),
            lang: w11ui::i18n::current(),
        }
    }
}


impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(t) = &mut self.ti {
            t.inject(raw);
        }
        #[cfg(debug_assertions)]
        crate::input_script::feed(_ctx, raw);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.first_frame {
            self.first_frame = false;
            match TextInput::new(frame, &ctx) {
                Ok(t) => self.ti = Some(t),
                Err(e) => eprintln!("{e} (using winit's input method support)"),
            }
        }
        if let Some(m) = &mut self.menu {
            m.attach(frame);
            self.pending.extend(m.poll());
        }
        w11ui::sysconf::poll(&ctx);

        // folders from a later `wapi FOLDER`
        let mut raise = false;
        if let Some(inst) = &mut self.instance {
            inst.set_focused(ctx.input(|i| i.focused));
            for args in inst.poll() {
                raise = true;
                for a in args {
                    self.open_path(Path::new(&a));
                }
            }
        }
        if raise {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }

        // closing: unsaved edits stay in the session and come back next time
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing {
            self.closing = true;
            self.shutdown();
        }

        let modal = self.dialog.is_some() || self.error.is_some() || self.about;
        if !modal {
            self.shortcuts(&ctx);
        }
        self.window = WindowRef::from_frame(frame);
        self.poll_folder_dialog(&ctx);
        for a in std::mem::take(&mut self.pending) {
            self.run(&ctx, a);
        }
        if self.projects.is_empty() {
            self.start = false;
        }
        self.active = self.active.min(self.tab_count().saturating_sub(1));
        self.poll_jobs(&ctx);
        let focused = ctx.input(|i| i.focused);
        if let Some(p) = self.projects.get_mut(self.active) {
            if p.rescan_if_due(Duration::from_secs(if focused { 2 } else { 6 })) {
                self.session_dirty |= false;
            }
        }
        ctx.request_repaint_after(Duration::from_secs(2));

        let mut out: Vec<Action> = vec![];
        self.title_bar(ui);
        let menus = menu::build(&self.menu_state());
        // tab Start: không có lệnh nào của project, nên không có thanh công cụ (còn menu nếu chưa
        // nằm ở global menu) và không có thanh trạng thái
        let global = self.menu.as_ref().is_some_and(|m| m.is_shown());
        if !(self.on_start() && global) {
            self.tool_bar(ui, &menus, &mut out);
        }
        if self.view().status_bar && !self.on_start() {
            self.status_bar(ui);
        }
        if self.on_start() {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(ui.visuals().panel_fill))
                .show(ui, |ui| self.welcome(ui));
        } else {
            self.sidebar(ui);
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(ui.visuals().extreme_bg_color.lerp_to_gamma(ui.visuals().panel_fill, 0.35)))
                .show(ui, |ui| self.main_pane(ui));
        }
        if let Some(t) = self.pending_import.take() {
            if let Err(e) = self.import_curl(&t, true) {
                self.toast(tr!("err.curl", e = e));
            }
        }
        if std::mem::take(&mut self.pending_new_env) {
            self.edit_env(true);
        }
        if std::mem::take(&mut self.pending_clear_script_vars) {
            if let Some(p) = self.project_mut() {
                p.clear_script_vars();
            }
            self.session_dirty = true;
        }
        self.dialogs(&ctx);
        self.pending.extend(out);

        if let Some(m) = &mut self.menu {
            m.set(menu::global(&menus));
        }

        let g = self.generation();
        if !self.closing
            && (self.session_dirty || (g != self.session_gen && self.last_session_save.elapsed() > Duration::from_secs(3)))
        {
            self.save_session();
        }
        if g != self.session_gen {
            ctx.request_repaint_after(Duration::from_secs(3));
        }

        // input method: what is around the cursor of the focused field
        if let Some(t) = &mut self.ti {
            let ml = ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("wapi_ime_multiline")).unwrap_or(false));
            t.update(&ctx, w11ui::textinput::take_field(&ctx), ml);
        }

        w11ui::chrome::window_frame(ui);
        let title = match self.project() {
            Some(p) => tr!("app.title", name = p.name),
            None => tr!("app.name"),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        if !self.pending.is_empty() {
            ctx.request_repaint();
        }
    }
}
