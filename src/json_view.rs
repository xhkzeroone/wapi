//! JSON viewer: colours, and objects / arrays that fold (`[ … 3 ]`).

use std::collections::HashSet;

use egui::text::LayoutJob;
use egui::{Color32, FontId, Rect, Sense, TextFormat, Ui, pos2, vec2};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Punct,
    Key,
    Str,
    Num,
    Bool,
    Null,
    Fold,
}

pub struct Palette {
    pub punct: Color32,
    pub key: Color32,
    pub str: Color32,
    pub num: Color32,
    pub bool: Color32,
    pub null: Color32,
    pub fold: Color32,
}

impl Palette {
    pub fn new(dark: bool) -> Palette {
        if dark {
            Palette {
                punct: Color32::from_gray(0xc8),
                key: Color32::from_rgb(0x7c, 0xb7, 0xf5),
                str: Color32::from_rgb(0x8f, 0xd1, 0x7a),
                num: Color32::from_rgb(0xf0, 0xb3, 0x6b),
                bool: Color32::from_rgb(0xd0, 0x9a, 0xf5),
                null: Color32::from_gray(0x90),
                fold: Color32::from_gray(0x9a),
            }
        } else {
            Palette {
                punct: Color32::from_gray(0x40),
                key: Color32::from_rgb(0x00, 0x55, 0xa8),
                str: Color32::from_rgb(0x1a, 0x7f, 0x37),
                num: Color32::from_rgb(0xa8, 0x50, 0x00),
                bool: Color32::from_rgb(0x82, 0x2d, 0xb8),
                null: Color32::from_gray(0x70),
                fold: Color32::from_gray(0x80),
            }
        }
    }

    pub fn of(&self, k: Kind) -> Color32 {
        match k {
            Kind::Punct => self.punct,
            Kind::Key => self.key,
            Kind::Str => self.str,
            Kind::Num => self.num,
            Kind::Bool => self.bool,
            Kind::Null => self.null,
            Kind::Fold => self.fold,
        }
    }
}

struct Line {
    depth: usize,
    /// JSON pointer of the value that starts on this line.
    pointer: Option<String>,
    /// The line opens an object / array that can fold: is it open?
    fold: Option<bool>,
    spans: Vec<(String, Kind)>,
    chars: usize,
}

pub struct JsonView {
    root: Value,
    collapsed: HashSet<String>,
    lines: Vec<Line>,
    dirty: bool,
}

/// Bigger documents start with the deeper levels folded.
const FOLD_ABOVE_NODES: usize = 4000;

fn count(v: &Value) -> usize {
    match v {
        Value::Array(a) => 1 + a.iter().map(count).sum::<usize>(),
        Value::Object(o) => 1 + o.values().map(count).sum::<usize>(),
        _ => 1,
    }
}

fn esc(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""))
}

fn ptr_push(base: &str, key: &str) -> String {
    format!("{base}/{}", key.replace('~', "~0").replace('/', "~1"))
}

impl JsonView {
    pub fn new(root: Value) -> JsonView {
        let mut v = JsonView {
            collapsed: HashSet::new(),
            lines: vec![],
            dirty: true,
            root,
        };
        if count(&v.root) > FOLD_ABOVE_NODES {
            let mut c = HashSet::new();
            fold_deep(&v.root, "", 0, &mut c);
            v.collapsed = c;
        }
        v
    }

    pub fn value(&self) -> &Value {
        &self.root
    }

    pub fn expand_all(&mut self) {
        self.collapsed.clear();
        self.dirty = true;
    }

    pub fn collapse_all(&mut self) {
        let mut c = HashSet::new();
        fold_deep(&self.root, "", 0, &mut c);
        // the top level stays open
        c.remove("");
        self.collapsed = c;
        self.dirty = true;
    }

    fn rebuild(&mut self) {
        let mut lines = vec![];
        let root = std::mem::take(&mut self.root);
        self.emit(&mut lines, &root, None, String::new(), 0, false);
        self.root = root;
        for l in &mut lines {
            l.chars = l.depth * 2 + l.spans.iter().map(|s| s.0.chars().count()).sum::<usize>();
        }
        self.lines = lines;
        self.dirty = false;
    }

    fn emit(&self, out: &mut Vec<Line>, v: &Value, key: Option<&str>, ptr: String, depth: usize, comma: bool) {
        let mut spans = vec![];
        if let Some(k) = key {
            spans.push((esc(k), Kind::Key));
            spans.push((": ".into(), Kind::Punct));
        }
        let tail = if comma { "," } else { "" };
        let (open, close, n) = match v {
            Value::Object(o) => ("{", "}", o.len()),
            Value::Array(a) => ("[", "]", a.len()),
            _ => {
                let (t, k) = match v {
                    Value::String(s) => (esc(s), Kind::Str),
                    Value::Number(n) => (n.to_string(), Kind::Num),
                    Value::Bool(b) => (b.to_string(), Kind::Bool),
                    _ => ("null".to_string(), Kind::Null),
                };
                spans.push((t, k));
                if comma {
                    spans.push((",".into(), Kind::Punct));
                }
                out.push(Line { depth, pointer: Some(ptr), fold: None, spans, chars: 0 });
                return;
            }
        };
        if n == 0 {
            spans.push((format!("{open}{close}{tail}"), Kind::Punct));
            out.push(Line { depth, pointer: Some(ptr), fold: None, spans, chars: 0 });
            return;
        }
        if self.collapsed.contains(&ptr) {
            spans.push((format!("{open} "), Kind::Punct));
            spans.push((format!("… {n}"), Kind::Fold));
            spans.push((format!(" {close}{tail}"), Kind::Punct));
            out.push(Line { depth, pointer: Some(ptr), fold: Some(false), spans, chars: 0 });
            return;
        }
        spans.push((open.into(), Kind::Punct));
        out.push(Line { depth, pointer: Some(ptr.clone()), fold: Some(true), spans, chars: 0 });
        match v {
            Value::Object(o) => {
                for (i, (k, c)) in o.iter().enumerate() {
                    self.emit(out, c, Some(k), ptr_push(&ptr, k), depth + 1, i + 1 < n);
                }
            }
            Value::Array(a) => {
                for (i, c) in a.iter().enumerate() {
                    self.emit(out, c, None, format!("{ptr}/{i}"), depth + 1, i + 1 < n);
                }
            }
            _ => {}
        }
        out.push(Line {
            depth,
            pointer: None,
            fold: None,
            spans: vec![(format!("{close}{tail}"), Kind::Punct)],
            chars: 0,
        });
    }

    pub fn ui(&mut self, ui: &mut Ui, font: FontId) -> Option<Action> {
        if self.dirty {
            self.rebuild();
        }
        let pal = Palette::new(ui.visuals().dark_mode);
        let row_h = ui.fonts_mut(|f| f.row_height(&font)) + 3.0;
        let char_w = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let gutter = 18.0;
        let indent = char_w * 2.0;
        let width = gutter + self.lines.iter().map(|l| l.chars).max().unwrap_or(0) as f32 * char_w + 24.0;
        let mut toggle: Option<String> = None;
        let mut action = None;
        egui::ScrollArea::both()
            .auto_shrink(false)
            .id_salt("json_view")
            .show_rows(ui, row_h, self.lines.len(), |ui, range| {
                ui.set_min_width(width);
                let left = ui.min_rect().left();
                for i in range {
                    let line = &self.lines[i];
                    let (rect, resp) = ui.allocate_exact_size(vec2(width.max(ui.available_width()), row_h), Sense::click());
                    let x0 = left + gutter + line.depth as f32 * indent;
                    let v = ui.visuals();
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, 3.0, v.widgets.hovered.weak_bg_fill.gamma_multiply(0.5));
                    }
                    if let Some(open) = line.fold {
                        let c = Rect::from_center_size(pos2(x0 - 9.0, rect.center().y), vec2(9.0, 9.0));
                        let col = if resp.hovered() { v.strong_text_color() } else { pal.fold };
                        let pts = if open {
                            vec![c.left_top() + vec2(0.0, 2.0), c.right_top() + vec2(0.0, 2.0), c.center_bottom() - vec2(0.0, 1.0)]
                        } else {
                            vec![c.left_top() + vec2(2.0, 0.0), c.right_center() - vec2(1.0, 0.0), c.left_bottom() + vec2(2.0, 0.0)]
                        };
                        ui.painter().add(egui::Shape::convex_polygon(pts, col, egui::Stroke::NONE));
                    }
                    let mut job = LayoutJob::default();
                    for (t, k) in &line.spans {
                        job.append(t, 0.0, TextFormat { font_id: font.clone(), color: pal.of(*k), ..Default::default() });
                    }
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    ui.painter().galley(pos2(x0, rect.top() + 1.5), g, Color32::WHITE);
                    if line.fold.is_some() && resp.clicked() {
                        toggle = line.pointer.clone();
                    }
                    if line.fold.is_some() {
                        resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
                    }
                    let ptr = line.pointer.clone();
                    resp.context_menu(|ui| {
                        w11ui::ctxmenu::begin(ui);
                        let Some(p) = ptr.clone() else {
                            ui.close();
                            return;
                        };
                        if w11ui::ctxmenu::item(ui, Some(w11ui::icons::Icon::Copy), &tr!("json.copy_value"), "", true).clicked() {
                            action = Some(Action::CopyValue(p.clone()));
                            ui.close();
                        }
                        if w11ui::ctxmenu::item(ui, Some(w11ui::icons::Icon::Link), &tr!("json.copy_path"), "", true).clicked() {
                            action = Some(Action::CopyPath(p.clone()));
                            ui.close();
                        }
                        w11ui::ctxmenu::separator(ui);
                        if w11ui::ctxmenu::item(ui, None, &tr!("json.expand_all"), "", true).clicked() {
                            action = Some(Action::ExpandAll);
                            ui.close();
                        }
                        if w11ui::ctxmenu::item(ui, None, &tr!("json.collapse_all"), "", true).clicked() {
                            action = Some(Action::CollapseAll);
                            ui.close();
                        }
                    });
                }
            });
        if let Some(p) = toggle {
            if !self.collapsed.remove(&p) {
                self.collapsed.insert(p);
            }
            self.dirty = true;
        }
        match action {
            Some(Action::ExpandAll) => {
                self.expand_all();
                None
            }
            Some(Action::CollapseAll) => {
                self.collapse_all();
                None
            }
            a => a,
        }
    }

    /// Text of the value at a JSON pointer, as it would be copied.
    pub fn value_text(&self, ptr: &str) -> Option<String> {
        let v = self.root.pointer(ptr)?;
        Some(match v {
            Value::String(s) => s.clone(),
            v => serde_json::to_string_pretty(v).ok()?,
        })
    }
}

pub enum Action {
    CopyValue(String),
    CopyPath(String),
    ExpandAll,
    CollapseAll,
}

/// `$.orders[0].id` from `/orders/0/id`.
pub fn pointer_to_path(ptr: &str, root: &Value) -> String {
    let mut out = String::from("$");
    let mut cur = root;
    for part in ptr.split('/').skip(1) {
        let key = part.replace("~1", "/").replace("~0", "~");
        match cur {
            Value::Array(a) => {
                out.push_str(&format!("[{key}]"));
                cur = key.parse::<usize>().ok().and_then(|i| a.get(i)).unwrap_or(&Value::Null);
            }
            Value::Object(o) => {
                if !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    out.push('.');
                    out.push_str(&key);
                } else {
                    out.push_str(&format!("[{}]", esc(&key)));
                }
                cur = o.get(&key).unwrap_or(&Value::Null);
            }
            _ => {}
        }
    }
    out
}

fn fold_deep(v: &Value, ptr: &str, depth: usize, out: &mut HashSet<String>) {
    match v {
        Value::Object(o) => {
            if depth >= 2 && !o.is_empty() {
                out.insert(ptr.to_string());
            }
            for (k, c) in o {
                fold_deep(c, &ptr_push(ptr, k), depth + 1, out);
            }
        }
        Value::Array(a) => {
            if depth >= 2 && !a.is_empty() {
                out.insert(ptr.to_string());
            }
            for (i, c) in a.iter().enumerate() {
                fold_deep(c, &format!("{ptr}/{i}"), depth + 1, out);
            }
        }
        _ => {}
    }
}

/// Colours for JSON text being edited (the Body tab), as a layout job.
pub fn highlight_json(text: &str, font: FontId, dark: bool, var_color: Color32) -> LayoutJob {
    let pal = Palette::new(dark);
    let mut job = LayoutJob::default();
    let b = text.as_bytes();
    let mut i = 0;
    let push = |job: &mut LayoutJob, s: &str, c: Color32| {
        job.append(s, 0.0, TextFormat { font_id: font.clone(), color: c, ..Default::default() });
    };
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(b.len());
            // a key when the next non-space is ':'
            let mut j = i;
            while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                j += 1;
            }
            let kind = if j < b.len() && b[j] == b':' { pal.key } else { pal.str };
            push_vars(&mut job, &text[start..i], kind, var_color, &font);
        } else if c == b'-' || c.is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b"+-.".contains(&b[i])) {
                i += 1;
            }
            push(&mut job, &text[start..i], pal.num);
        } else if c.is_ascii_alphabetic() {
            let start = i;
            while i < b.len() && b[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let w = &text[start..i];
            let col = match w {
                "true" | "false" => pal.bool,
                "null" => pal.null,
                _ => pal.punct,
            };
            push(&mut job, w, col);
        } else if c == b'{' && b.get(i + 1) == Some(&b'{') {
            // a {{var}} outside quotes
            let start = i;
            match text[i..].find("}}") {
                Some(e) => i += e + 2,
                None => i = b.len(),
            }
            push(&mut job, &text[start..i], var_color);
        } else {
            let start = i;
            i += 1;
            while i < b.len() && !b"\"-{".contains(&b[i]) && !b[i].is_ascii_alphanumeric() {
                i += 1;
            }
            push(&mut job, &text[start..i], pal.punct);
        }
    }
    job
}

fn push_vars(job: &mut LayoutJob, s: &str, base: Color32, var: Color32, font: &FontId) {
    let mut last = 0;
    for (r, _) in crate::vars::spans(s) {
        job.append(&s[last..r.start], 0.0, TextFormat { font_id: font.clone(), color: base, ..Default::default() });
        job.append(&s[r.clone()], 0.0, TextFormat { font_id: font.clone(), color: var, ..Default::default() });
        last = r.end;
    }
    job.append(&s[last..], 0.0, TextFormat { font_id: font.clone(), color: base, ..Default::default() });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(v: &JsonView) -> Vec<String> {
        v.lines
            .iter()
            .map(|l| format!("{}{}", "  ".repeat(l.depth), l.spans.iter().map(|s| s.0.as_str()).collect::<String>()))
            .collect()
    }

    #[test]
    fn fold() {
        let mut v = JsonView::new(serde_json::json!({"id": 42, "name": "Lan", "orders": [1, 2, 3]}));
        v.rebuild();
        assert_eq!(text(&v).len(), 9);
        v.collapsed.insert("/orders".into());
        v.rebuild();
        assert_eq!(text(&v), vec!["{", "  \"id\": 42,", "  \"name\": \"Lan\",", "  \"orders\": [ … 3 ]", "}"]);
        assert_eq!(pointer_to_path("/orders/1", v.value()), "$.orders[1]");
        assert_eq!(v.value_text("/name").unwrap(), "Lan");
    }
}
