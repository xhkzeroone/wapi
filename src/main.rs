rust_i18n::i18n!("locales", fallback = "en");

/// Translate by key, returns `String` (`rust_i18n::t!` returns `Cow`).
macro_rules! tr {
    ($($t:tt)*) => { rust_i18n::t!($($t)*).into_owned() };
}

mod app;
mod curl;
mod history;
mod http;
#[cfg(debug_assertions)]
mod input_script;
mod json_view;
mod menu;
mod model;
mod project;
mod script;
mod session;
mod settings;
mod vars;
mod widgets;

/// Name of the runtime folder, config folder, app id and window class.
pub const APP_ID: &str = "wapi";
/// Started by "New window": no restored tabs, never hands folders to another window.
pub const NEW_WINDOW_ARG: &str = "--new-window";

/// "1.2 KB".
pub fn fmt_size(n: usize) -> String {
    if n < 1000 {
        format!("{n} B")
    } else if n < 1_000_000 {
        format!("{:.1} KB", n as f64 / 1000.0)
    } else {
        format!("{:.1} MB", n as f64 / 1_000_000.0)
    }
}

fn main() -> eframe::Result {
    let mut folders = vec![];
    let mut restore = true;
    for a in std::env::args_os().skip(1) {
        if a == NEW_WINDOW_ARG {
            restore = false;
        } else if a == "--help" || a == "-h" {
            println!("Usage: wapi [--new-window] [FOLDER | FILE.req.json]…");
            return Ok(());
        } else if a == "--version" {
            println!("wapi {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        } else if let Some(s) = a.to_str().and_then(|s| s.strip_prefix("file://")) {
            folders.push(std::path::PathBuf::from(percent_decode(s)));
        } else {
            let p = std::path::PathBuf::from(a);
            folders.push(std::path::absolute(&p).unwrap_or(p));
        }
    }
    // a window is open: the folders become tabs there
    if restore && !folders.is_empty() {
        let list: Vec<String> = folders.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        if w11ui::instance::forward(APP_ID, &list) {
            return Ok(());
        }
    }
    // ring builds with a C compiler only (aws-lc needs cmake); TLS 1.2/1.3 with the usual suites
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let settings = settings::Settings::load();
    settings::init_language(&settings);
    let opts = w11ui::chrome::native_options("API Client", APP_ID, [1180.0, 760.0]);
    eframe::run_native(
        APP_ID,
        opts,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, settings, folders, restore)))),
    )
}

fn percent_decode(s: &str) -> String {
    model::url_decode(&s.replace('+', "%2B"))
}
