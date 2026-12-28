//! Small widgets: key/value tables, `{{var}}` colouring, method picker, status chip, icons.

use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{Color32, FontId, Galley, Rect, Response, RichText, Sense, Stroke, TextEdit, TextFormat, Ui, pos2, vec2};

use crate::model::{Kv, METHODS, method_color, method_short};
use crate::vars::{self, Vars};

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Colours of `{{var}}`: known (accent blue) and unknown (red).
pub fn var_colors(dark: bool) -> (Color32, Color32) {
    if dark {
        (Color32::from_rgb(0x6c, 0xb6, 0xff), Color32::from_rgb(0xf8, 0x71, 0x71))
    } else {
        (Color32::from_rgb(0x00, 0x5f, 0xb8), Color32::from_rgb(0xc4, 0x2b, 0x1c))
    }
}

/// A layout job with `{{var}}` coloured.
pub fn var_job(text: &str, font: FontId, base: Color32, known: &Vars, dark: bool, wrap: f32) -> LayoutJob {
    let (ok, bad) = var_colors(dark);
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    let mut last = 0;
    let fmt = |c: Color32| TextFormat { font_id: font.clone(), color: c, ..Default::default() };
    for (r, name) in vars::spans(text) {
        job.append(&text[last..r.start], 0.0, fmt(base));
        let c = if known.contains_key(&name) { ok } else { bad };
        job.append(&text[r.clone()], 0.0, fmt(c));
        last = r.end;
    }
    job.append(&text[last..], 0.0, fmt(base));
    job
}

/// Mark the field for the input method (fcitx5 …) after `TextEdit::show`.
pub fn ime(ui: &Ui, out: &egui::text_edit::TextEditOutput, text: &str, multiline: bool) {
    w11ui::textinput::field(ui, out, text);
    if out.response.has_focus() && multiline {
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("wapi_ime_multiline"), true));
    }
}

/// One-line text field with `{{var}}` colouring; returns the output.
pub fn var_field(
    ui: &mut Ui,
    id: egui::Id,
    text: &mut String,
    hint: &str,
    known: &Vars,
    width: f32,
    frame: bool,
) -> egui::text_edit::TextEditOutput {
    let dark = ui.visuals().dark_mode;
    let base = ui.visuals().text_color();
    let font = mono(13.0);
    let known2 = known.clone();
    let f2 = font.clone();
    let mut layouter = move |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| -> Arc<Galley> {
        let job = var_job(buf.as_str(), f2.clone(), base, &known2, dark, wrap);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let out = TextEdit::singleline(text)
        .id(id)
        .hint_text(RichText::new(hint).font(font))
        .desired_width(width)
        .frame(if frame { egui::Frame::NONE.inner_margin(egui::Margin::symmetric(4, 2)) } else { egui::Frame::NONE })
        .layouter(&mut layouter)
        .show(ui);
    let s = text.clone();
    ime(ui, &out, &s, false);
    // what a variable is worth, on hover
    if out.response.hovered() && !out.response.has_focus() {
        let names: Vec<String> = vars::spans(text).into_iter().map(|x| x.1).collect();
        if !names.is_empty() {
            let tip: Vec<String> = names
                .iter()
                .map(|n| match known.get(n) {
                    Some(v) => format!("{n} = {v}"),
                    None => tr!("vars.undefined", n = n),
                })
                .collect();
            out.response.response.clone().on_hover_text(tip.join("\n"));
        }
    }
    out
}

/// Table of key / value rows with a check box per row and an empty row at the end for adding.
/// Returns true when something changed.
pub fn kv_table(ui: &mut Ui, id: &str, rows: &mut Vec<Kv>, known: &Vars, key_hint: &str, value_hint: &str) -> bool {
    let mut changed = false;
    let mut remove = None;
    let w = ui.available_width();
    let key_w = (w * 0.34).clamp(120.0, 320.0);
    let row_h = 28.0;
    let v = ui.visuals().clone();
    let line = v.widgets.noninteractive.bg_stroke.color;
    // header
    let (hr, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
    let weak = w11ui::tokens::colors(&v).text_secondary;
    let small = FontId::proportional(w11ui::tokens::TEXT_SMALL);
    // where the text of the columns started last frame
    let cols_id = egui::Id::unique((id, "cols"));
    let (kx, vx) = ui.ctx().data(|d| d.get_temp::<(f32, f32)>(cols_id)).unwrap_or((34.0, 34.0 + key_w + 8.0));
    ui.painter().text(pos2(hr.min.x + kx, hr.center().y), egui::Align2::LEFT_CENTER, tr!("kv.key"), small.clone(), weak);
    ui.painter().text(pos2(hr.min.x + vx, hr.center().y), egui::Align2::LEFT_CENTER, tr!("kv.value"), small, weak);
    ui.painter().hline(hr.x_range(), hr.max.y, Stroke::new(1.0, line));
    let n = rows.len();
    let mut blank = Kv { key: String::new(), value: String::new(), enabled: true };
    for i in 0..=n {
        let is_blank = i == n;
        let row_rect = ui.available_rect_before_wrap();
        let r = ui.horizontal(|ui| {
            ui.set_height(row_h);
            ui.spacing_mut().item_spacing.x = 8.0;
            let kv = if is_blank { &mut blank } else { &mut rows[i] };
            ui.add_space(4.0);
            if is_blank {
                ui.add_visible(false, egui::Checkbox::without_text(&mut true));
            } else if ui.add(egui::Checkbox::without_text(&mut kv.enabled)).on_hover_text(tr!("kv.enabled")).changed() {
                changed = true;
            }
            let dim = !kv.enabled && !is_blank;
            ui.scope(|ui| {
                if dim {
                    ui.visuals_mut().override_text_color = Some(weak);
                }
                let o = var_field(ui, egui::Id::unique((id, i, "k")), &mut kv.key, key_hint, known, key_w, true);
                changed |= o.response.changed();
                let kx = o.galley_pos.x - hr.min.x;
                let o2 = var_field(ui, egui::Id::unique((id, i, "v")), &mut kv.value, value_hint, known, (ui.available_width() - 34.0).max(60.0), true);
                changed |= o2.response.changed();
                if i == 0 {
                    let vx = o2.galley_pos.x - hr.min.x;
                    ui.ctx().data_mut(|d| d.insert_temp(cols_id, (kx, vx)));
                }
            });
            if !is_blank {
                let (br, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                let hovered_row = ui.rect_contains_pointer(row_rect.with_max_y(row_rect.min.y + row_h));
                if hovered_row || resp.hovered() {
                    if resp.hovered() {
                        ui.painter().rect_filled(br, w11ui::tokens::RADIUS_SM, w11ui::tokens::colors(&v).subtle_hover);
                    }
                    w11ui::icons::paint(ui.painter(), Rect::from_center_size(br.center(), vec2(10.0, 10.0)), w11ui::icons::Icon::Close, v.text_color());
                }
                if resp.on_hover_text(tr!("kv.remove")).clicked() {
                    remove = Some(i);
                }
            }
        });
        // as long as the header's line (the row itself stops before the × column)
        ui.painter().hline(hr.x_range(), r.response.rect.max.y + 1.0, Stroke::new(1.0, line.gamma_multiply(0.5)));
    }
    if !blank.key.is_empty() || !blank.value.is_empty() {
        rows.push(blank);
        // keep typing in the row that was blank
        changed = true;
    }
    if let Some(i) = remove {
        rows.remove(i);
        changed = true;
    }
    changed
}

/// The method button at the start of the URL bar, with its menu.
pub fn method_picker(ui: &mut Ui, method: &mut String) -> bool {
    let dark = ui.visuals().dark_mode;
    let col = method_color(method, dark);
    let mut changed = false;
    let g = ui.painter().layout_no_wrap(method.clone(), mono(13.0), col);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x.max(40.0) + 30.0, 26.0), Sense::click());
    if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, false) {
        ui.painter().rect_filled(rect, w11ui::tokens::RADIUS_SM, f);
    }
    ui.painter().galley(pos2(rect.min.x + 8.0, rect.center().y - g.size().y / 2.0), g, col);
    w11ui::icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(rect.max.x - 11.0, rect.center().y), vec2(9.0, 9.0)),
        w11ui::icons::Icon::ChevronDown,
        ui.visuals().weak_text_color(),
    );
    let resp = resp.on_hover_text(tr!("req.method"));
    egui::Popup::menu(&resp).show(|ui| {
        w11ui::ctxmenu::begin(ui);
        for m in METHODS {
            let r = ui.add(
                egui::Button::new(RichText::new(m).font(mono(13.0)).color(method_color(m, dark)))
                    .frame(false)
                    .min_size(vec2(110.0, 26.0)),
            );
            if r.clicked() {
                *method = m.to_string();
                changed = true;
                ui.close();
            }
        }
    });
    changed
}

/// Coloured method label of a list row, fixed width.
pub fn method_label(ui: &Ui, rect: Rect, method: &str) {
    let c = method_color(method, ui.visuals().dark_mode);
    ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, method_short(method), FontId::proportional(12.5), c);
}

/// `200 OK` chip: green 2xx, blue 3xx, orange 4xx, red 5xx.
pub fn status_chip(ui: &mut Ui, status: u16, reason: &str) -> Response {
    let dark = ui.visuals().dark_mode;
    let (fg, bg) = match status {
        200..=299 => (Color32::from_rgb(0x6c, 0xcb, 0x5f), Color32::from_rgb(0x1f, 0x3a, 0x22)),
        300..=399 => (Color32::from_rgb(0x6c, 0xb6, 0xff), Color32::from_rgb(0x1c, 0x2f, 0x48)),
        400..=499 => (Color32::from_rgb(0xf2, 0xa6, 0x3b), Color32::from_rgb(0x43, 0x30, 0x14)),
        _ => (Color32::from_rgb(0xf8, 0x71, 0x71), Color32::from_rgb(0x48, 0x1e, 0x1e)),
    };
    let (fg, bg) = if dark {
        (fg, bg)
    } else {
        (
            match status {
                200..=299 => Color32::from_rgb(0x0f, 0x6b, 0x0f),
                300..=399 => Color32::from_rgb(0x00, 0x5f, 0xb8),
                400..=499 => Color32::from_rgb(0x9a, 0x4f, 0x00),
                _ => Color32::from_rgb(0xb0, 0x20, 0x14),
            },
            fg.gamma_multiply(0.22),
        )
    };
    let text = if reason.is_empty() { status.to_string() } else { format!("{status} {reason}") };
    let g = ui.painter().layout_no_wrap(text, FontId::proportional(13.0), fg);
    let size = g.size() + vec2(20.0, 8.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(r, size.y / 2.0, bg);
    ui.painter().galley(r.center() - g.size() / 2.0, g, fg);
    resp
}

/// A clock (history).
pub fn paint_clock(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.4, c);
    let rad = r.width().min(r.height()) * 0.42;
    p.circle_stroke(r.center(), rad, s);
    p.line_segment([r.center(), r.center() + vec2(0.0, -rad * 0.62)], s);
    p.line_segment([r.center(), r.center() + vec2(rad * 0.48, rad * 0.22)], s);
}

/// A paper plane (send).
pub fn paint_send(p: &egui::Painter, r: Rect, c: Color32) {
    let at = |x: f32, y: f32| pos2(r.min.x + x * r.width(), r.min.y + y * r.height());
    let s = Stroke::new(1.4, c);
    p.add(egui::Shape::closed_line(vec![at(0.08, 0.14), at(0.94, 0.5), at(0.08, 0.86), at(0.24, 0.5)], s));
    p.line_segment([at(0.24, 0.5), at(0.6, 0.5)], s);
}

/// A button with a painted icon and text.
pub fn icon_text_button(ui: &mut Ui, paint: impl Fn(&egui::Painter, Rect, Color32), text: &str, active: bool) -> Response {
    let font = FontId::proportional(13.5);
    let g = ui.painter().layout_no_wrap(text.to_string(), font, ui.visuals().text_color());
    let size = vec2(g.size().x + 40.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let v = ui.style().interact_selectable(&resp, active);
    if resp.hovered() || active {
        ui.painter().rect_filled(rect, 5.0, v.weak_bg_fill);
    }
    let ir = Rect::from_center_size(pos2(rect.min.x + 17.0, rect.center().y), vec2(16.0, 16.0));
    let c = if active { w11ui::style::accent(ui.visuals()) } else { ui.visuals().text_color() };
    paint(ui.painter(), ir, c);
    ui.painter().galley(pos2(rect.min.x + 31.0, rect.center().y - g.size().y / 2.0), g, ui.visuals().text_color());
    resp
}

/// Floppy disk.
pub fn paint_save(p: &egui::Painter, r: Rect, c: Color32) {
    let at = |x: f32, y: f32| pos2(r.min.x + x * r.width(), r.min.y + y * r.height());
    let s = Stroke::new(1.3, c);
    p.add(egui::Shape::closed_line(vec![at(0.12, 0.12), at(0.72, 0.12), at(0.88, 0.28), at(0.88, 0.88), at(0.12, 0.88)], s));
    p.add(egui::Shape::closed_line(vec![at(0.3, 0.12), at(0.3, 0.36), at(0.64, 0.36), at(0.64, 0.12)], s));
    p.add(egui::Shape::closed_line(vec![at(0.28, 0.88), at(0.28, 0.6), at(0.72, 0.6), at(0.72, 0.88)], s));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Plain,
    Accent,
}

fn button_w(text_w: Option<f32>, look: Look) -> f32 {
    match text_w {
        Some(t) => (t + 44.0).max(if look == Look::Accent { 92.0 } else { 0.0 }),
        None => 32.0,
    }
}

/// Width [`tool_button`] will take, to lay out a row before drawing it.
pub fn tool_button_width(ui: &Ui, text: Option<&str>, look: Look) -> f32 {
    let t = text.map(|t| ui.painter().layout_no_wrap(t.to_string(), FontId::proportional(13.5), Color32::WHITE).size().x);
    button_w(t, look)
}

/// A framed 30 px button with a painted icon and, optionally, text.
pub fn tool_button(ui: &mut Ui, paint: impl Fn(&egui::Painter, Rect, Color32), text: Option<&str>, enabled: bool, look: Look) -> Response {
    use w11ui::tokens as tk;
    let c = tk::colors(ui.visuals());
    // Standard / accent button of the design language: fill_control + stroke_divider, or the
    // accent with on_accent text; radius 6
    let fg = match (look, enabled) {
        (_, false) => c.text_disabled,
        (Look::Accent, true) => c.on_accent,
        (Look::Plain, true) => c.text_primary,
    };
    let g = text.map(|t| ui.painter().layout_no_wrap(t.to_string(), FontId::proportional(13.5), fg));
    let w = button_w(g.as_ref().map(|g| g.size().x), look);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), if enabled { Sense::click() } else { Sense::hover() });
    let hot = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();
    let fill = match (look, enabled) {
        (_, false) => c.fill_disabled,
        (Look::Accent, _) => {
            if down { c.accent_pressed } else if hot { c.accent_hover } else { c.accent }
        }
        (Look::Plain, _) => {
            if down { c.fill_control_pressed } else if hot { c.fill_control_hover } else { c.fill_control }
        }
    };
    ui.painter().rect_filled(rect, tk::RADIUS_MD, fill);
    if look == Look::Plain || !enabled {
        ui.painter().rect_stroke(rect, tk::RADIUS_MD, Stroke::new(1.0, c.stroke_divider), egui::StrokeKind::Inside);
    }
    if resp.has_focus() {
        tk::paint_focus(ui, rect, tk::RADIUS_MD);
    }
    let content = 16.0 + g.as_ref().map_or(0.0, |g| g.size().x + 8.0);
    let x0 = rect.center().x - content / 2.0;
    let ir = Rect::from_min_size(pos2(x0, rect.center().y - 8.0), vec2(16.0, 16.0));
    paint(ui.painter(), ir, fg);
    if let Some(g) = g {
        let gy = rect.center().y - g.size().y / 2.0;
        ui.painter().galley(pos2(x0 + 24.0, gy), g, fg);
    }
    resp
}

/// Accent ("primary") button: the shared one (text in `on_accent`).
pub fn accent_button(ui: &mut Ui, text: &str, min_w: f32) -> Response {
    ui.add(w11ui::button::accent(text).min_width(min_w))
}

/// Colours for JavaScript: keywords, strings, numbers, comments, `pm`.
pub fn highlight_js(text: &str, font: FontId, dark: bool) -> LayoutJob {
    let pal = crate::json_view::Palette::new(dark);
    let comment = if dark { Color32::from_gray(0x80) } else { Color32::from_gray(0x80) };
    let kw = if dark { Color32::from_rgb(0xd0, 0x9a, 0xf5) } else { Color32::from_rgb(0x82, 0x2d, 0xb8) };
    let mut job = LayoutJob::default();
    let fmt = |c: Color32| TextFormat { font_id: font.clone(), color: c, ..Default::default() };
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let start = i;
        let color;
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            color = comment;
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                i += 1;
            }
            i = (i + 2).min(b.len());
            color = comment;
        } else if c == b'"' || c == b'\'' || c == b'`' {
            i += 1;
            while i < b.len() && b[i] != c {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(b.len());
            color = pal.str;
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.') {
                i += 1;
            }
            color = pal.num;
        } else if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            color = match &text[start..i] {
                "const" | "let" | "var" | "function" | "return" | "if" | "else" | "for" | "while" | "of" | "in" | "new"
                | "try" | "catch" | "throw" | "typeof" | "await" | "async" | "break" | "continue" | "switch" | "case" => kw,
                "true" | "false" | "null" | "undefined" => pal.bool,
                "pm" | "console" => pal.key,
                _ => pal.punct,
            };
        } else {
            i += 1;
            while i < b.len() && !b[i].is_ascii_alphanumeric() && !b"\"'`/_$".contains(&b[i]) && b[i] < 0x80 {
                i += 1;
            }
            // keep multi-byte characters whole
            while i < b.len() && !text.is_char_boundary(i) {
                i += 1;
            }
            color = pal.punct;
        }
        job.append(&text[start..i], 0.0, fmt(color));
    }
    job
}
