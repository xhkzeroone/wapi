//! User preferences and the recent projects list, shared by all windows. `curl_pane`,
//! `status_bar` and `follow_redirects` are what a new project tab starts with: each tab keeps its
//! own (`project::TabView`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const MAX_RECENT: usize = 12;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Language code; empty = from the environment.
    pub language: String,
    /// Seconds before a request gives up.
    pub timeout_secs: u64,
    pub follow_redirects: bool,
    pub status_bar: bool,
    /// The curl pane on the right of the request is open.
    pub curl_pane: bool,
    /// Share of the right pane given to the request (the response gets the rest). Every
    /// window starts at [`SPLIT_DEFAULT`]; a drag holds for that window.
    pub split: f32,
    pub recent: Vec<PathBuf>,
}

/// Request two thirds, response one third.
pub const SPLIT_DEFAULT: f32 = 2.0 / 3.0;

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: String::new(),
            timeout_secs: 30,
            follow_redirects: true,
            status_bar: true,
            curl_pane: false,
            split: SPLIT_DEFAULT,
            recent: vec![],
        }
    }
}

fn path() -> PathBuf {
    w11ui::xdg::config_home().join(crate::APP_ID).join("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        let mut s: Settings = std::fs::read(path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        // a new window always opens with the response at a third of the height
        s.split = SPLIT_DEFAULT;
        s
    }

    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = crate::model::write_atomic(&path(), s.as_bytes());
        }
    }

    /// Put a project at the top of the recent list (other windows' changes are kept).
    pub fn add_recent(&mut self, p: &Path) {
        self.recent = Settings::load().recent;
        self.recent.retain(|x| x != p);
        self.recent.insert(0, p.to_path_buf());
        self.recent.truncate(MAX_RECENT);
        self.save();
    }

    pub fn clear_recent(&mut self) {
        self.recent.clear();
        self.save();
    }

    pub fn refresh_recent(&mut self) {
        self.recent = Settings::load().recent;
    }
}

pub fn init_language(s: &Settings) {
    let codes: Vec<&str> = w11ui::i18n::LANGUAGES.iter().map(|(c, _)| *c).collect();
    let lang = if codes.contains(&s.language.as_str()) {
        s.language.clone()
    } else {
        w11ui::i18n::detect(&codes)
    };
    w11ui::i18n::set(&lang);
}
