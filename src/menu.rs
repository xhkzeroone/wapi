//! Actions and the menus (in-window menu bar and Plasma global menu share the same list).

use w11ui::MenuItem as M;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    OpenFolder,
    OpenRecent(usize),
    ClearRecent,
    NewWindow,
    Save,
    SaveAll,
    Rescan,
    ShowFolder,
    CloseProject,
    CloseWindow,
    NewRequest,
    Duplicate,
    Rename,
    Delete,
    Send,
    Cancel,
    CopyCurl,
    ImportCurl,
    ToggleRedirects,
    Search,
    ToggleHistory,
    ToggleCurlPane,
    ToggleStatusBar,
    SetEnv(usize),
    EditEnv,
    SetLanguage(usize),
    About,
    NextTab,
    PrevTab,
}

pub struct MenuState {
    pub has_project: bool,
    pub has_request: bool,
    pub can_save: bool,
    pub sending: bool,
    pub history: bool,
    pub curl_pane: bool,
    pub status_bar: bool,
    pub redirects: bool,
    pub envs: Vec<String>,
    pub env: Option<usize>,
    pub recent: Vec<String>,
    pub lang: String,
}

pub enum Entry {
    Item {
        label: String,
        action: Action,
        keys: &'static [&'static str],
        enabled: bool,
        icon: &'static str,
        check: Option<bool>,
    },
    Sub {
        label: String,
        children: Vec<Entry>,
    },
    Sep,
}

fn item(label: String, action: Action, keys: &'static [&'static str], icon: &'static str) -> Entry {
    Entry::Item { label, action, keys, enabled: true, icon, check: None }
}

impl Entry {
    fn enabled(mut self, e: bool) -> Self {
        if let Entry::Item { enabled, .. } = &mut self {
            *enabled = e;
        }
        self
    }
    fn checked(mut self, c: bool) -> Self {
        if let Entry::Item { check, .. } = &mut self {
            *check = Some(c);
        }
        self
    }
}

/// Shortcut text as shown in the in-window menu ("Ctrl+Shift+S").
pub fn keys_text(keys: &[&str]) -> String {
    keys.iter()
        .map(|k| match *k {
            "Control" => "Ctrl".to_string(),
            "Return" => "Enter".to_string(),
            "Escape" => "Esc".to_string(),
            k if k.len() == 1 => k.to_uppercase(),
            k => k.to_string(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

pub fn build(st: &MenuState) -> Vec<(String, Vec<Entry>)> {
    use Action::*;
    let p = st.has_project;
    let r = st.has_request;
    let mut recent: Vec<Entry> = st
        .recent
        .iter()
        .enumerate()
        .map(|(i, l)| item(l.clone(), OpenRecent(i), &[], ""))
        .collect();
    if recent.is_empty() {
        recent.push(item(tr!("act.no_recent"), ClearRecent, &[], "").enabled(false));
    } else {
        recent.push(Entry::Sep);
        recent.push(item(tr!("act.clear_recent"), ClearRecent, &[], "edit-clear-history"));
    }
    let file = vec![
        item(tr!("act.open_folder"), OpenFolder, &["Control", "o"], "document-open-folder"),
        Entry::Sub { label: tr!("act.recent"), children: recent },
        item(tr!("act.new_window"), NewWindow, &["Control", "Shift", "n"], "window-new"),
        Entry::Sep,
        item(tr!("act.save"), Save, &["Control", "s"], "document-save").enabled(st.can_save),
        item(tr!("act.save_all"), SaveAll, &["Control", "Shift", "s"], "document-save-all").enabled(p),
        Entry::Sep,
        item(tr!("act.rescan"), Rescan, &["F5"], "view-refresh").enabled(p),
        item(tr!("act.show_folder"), ShowFolder, &[], "folder-open").enabled(p),
        Entry::Sep,
        item(tr!("act.close_project"), CloseProject, &["Control", "w"], "tab-close").enabled(p),
        item(tr!("act.close_window"), CloseWindow, &["Control", "Shift", "w"], "window-close"),
    ];
    let request = vec![
        item(tr!("act.new_request"), NewRequest, &["Control", "n"], "document-new").enabled(p),
        item(tr!("act.duplicate"), Duplicate, &["Control", "d"], "edit-copy").enabled(r),
        item(tr!("act.rename"), Rename, &["F2"], "edit-rename").enabled(r),
        item(tr!("act.delete"), Delete, &[], "edit-delete").enabled(r),
        Entry::Sep,
        if st.sending {
            item(tr!("act.cancel"), Cancel, &["Escape"], "process-stop")
        } else {
            item(tr!("act.send"), Send, &["Control", "Return"], "mail-send").enabled(r)
        },
        Entry::Sep,
        item(tr!("act.copy_curl"), CopyCurl, &["Control", "Shift", "c"], "edit-copy").enabled(r),
        item(tr!("act.import_curl"), ImportCurl, &["Control", "i"], "edit-paste").enabled(p),
        Entry::Sep,
        item(tr!("act.redirects"), ToggleRedirects, &[], "").checked(st.redirects),
    ];
    let mut envs: Vec<Entry> = st
        .envs
        .iter()
        .enumerate()
        .map(|(i, n)| item(n.clone(), SetEnv(i), &[], "").checked(st.env == Some(i)))
        .collect();
    if !envs.is_empty() {
        envs.push(Entry::Sep);
    }
    envs.push(item(tr!("act.edit_env"), EditEnv, &[], "document-edit").enabled(p));
    let langs: Vec<Entry> = w11ui::i18n::LANGUAGES
        .iter()
        .enumerate()
        .map(|(i, (code, name))| item((*name).into(), SetLanguage(i), &[], "").checked(st.lang == *code))
        .collect();
    let view = vec![
        item(tr!("act.search"), Search, &["Control", "p"], "edit-find").enabled(p),
        item(tr!("act.history"), ToggleHistory, &["Control", "h"], "view-history").checked(st.history),
        item(tr!("act.curl_pane"), ToggleCurlPane, &["Alt", "p"], "view-split-left-right").checked(st.curl_pane),
        item(tr!("act.status_bar"), ToggleStatusBar, &[], "").checked(st.status_bar),
        Entry::Sep,
        Entry::Sub { label: tr!("menu.env"), children: envs },
        Entry::Sep,
        Entry::Sub { label: tr!("menu.language"), children: langs },
    ];
    let help = vec![item(tr!("act.about"), About, &[], "help-about")];
    vec![
        (tr!("menu.file"), file),
        (tr!("menu.request"), request),
        (tr!("menu.view"), view),
        (tr!("menu.help"), help),
    ]
}

/// Same menus for the Plasma global menu.
pub fn global(menus: &[(String, Vec<Entry>)]) -> Vec<M<Action>> {
    fn conv(e: &Entry) -> M<Action> {
        match e {
            Entry::Sep => M::separator(),
            Entry::Sub { label, children } => {
                M::submenu(label.clone(), children.iter().map(conv).collect())
            }
            Entry::Item {
                label,
                action,
                keys,
                enabled,
                icon,
                check,
            } => {
                let mut m = M::action(label.clone(), *action).enabled(*enabled);
                if !keys.is_empty() {
                    m = m.shortcut(keys);
                }
                if !icon.is_empty() {
                    m = m.icon(icon);
                }
                if let Some(c) = check {
                    m = m.checked(*c);
                }
                m
            }
        }
    }
    menus
        .iter()
        .map(|(l, items)| M::submenu(l.clone(), items.iter().map(conv).collect()))
        .collect()
}
