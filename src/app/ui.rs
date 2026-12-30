//! Drawing: title bar, menu bar, sidebar, request editor, response, status bar.

use std::time::Duration;

use egui::{Align, Color32, Event, FontId, Rect, RichText, Sense, Stroke, TextEdit, Ui, pos2, vec2};
use w11ui::ctxmenu;
use w11ui::icons::{self, Icon};
use w11ui::tabs::{TabEvent, TabIcon};

use super::{App, tilde};
use crate::curl;
use crate::history;
use crate::http;
use crate::json_view;
use crate::menu::{self, Action, Entry};
use crate::model::{self, Auth, BodyKind};
use crate::project::{ReqTab, RespTab};
use crate::session::Sel;
use crate::widgets::{self, mono};

/// The script / body editor never gets smaller than this (about three lines).
const EDITOR_MIN_H: f32 = 64.0;
/// Room the tab content keeps under the request controls: the script row, [`EDITOR_MIN_H`] and
/// the help line (two lines when wrapped).
const TAB_MIN_H: f32 = 30.0 + 6.0 + EDITOR_MIN_H + 4.0 + 36.0;
/// Smallest response part.
const RESP_MIN_H: f32 = 120.0;

/// Sidebar row the user clicked or picked from its menu.
enum RowAct {
    Select(Sel),
    Send(Sel),
    Duplicate(Sel),
    Rename(Sel),
    Delete(Sel),
    CopyCurl(Sel),
    Show(Sel),
    NewIn(String),
    Fold(String),
    History(usize),
    ClearHistory,
}

impl App {
    pub(super) fn title_bar(&mut self, ui: &mut Ui) {
        // the projects, then the Start tab if one is open (always, with no project)
        let mut titles: Vec<(String, String, bool)> = self.projects.iter().map(|p| (p.name.clone(), tilde(&p.root), p.modified())).collect();
        let n_proj = titles.len();
        if self.tab_count() > n_proj {
            titles.push((tr!("tab.start"), String::new(), false));
        }
        let strip = w11ui::chrome::title_bar(ui, "titlebar", |ui| {
            let tabs: Vec<w11ui::tabs::Tab<'_>> = titles
                .iter()
                .enumerate()
                .map(|(i, (t, tip, m))| w11ui::tabs::Tab {
                    title: t,
                    tooltip: (!tip.is_empty()).then_some(tip.as_str()),
                    icon: if i >= n_proj { TabIcon::None } else { TabIcon::Folder },
                    modified: *m,
                })
                .collect();
            w11ui::tabs::tab_strip_ex(ui, &tabs, self.active, 80.0, None)
        });
        for ev in strip.events {
            match ev {
                TabEvent::Select(i) => self.activate(i),
                TabEvent::Close(i) => {
                    if i >= n_proj {
                        self.close_start_tab();
                    } else {
                        self.close_project(i, false);
                    }
                }
                TabEvent::New => self.new_start_tab(),
                TabEvent::Move(from, to) => {
                    if from < self.projects.len() && to < self.projects.len() {
                        let p = self.projects.remove(from);
                        self.projects.insert(to, p);
                        self.active = to;
                        self.session_dirty = true;
                    }
                }
                TabEvent::DragOut(_) => {}
            }
        }
    }

    /// Menu bar (unless Plasma's Global Menu shows it); on the right history and environment.
    pub(super) fn tool_bar(&mut self, ui: &mut Ui, menus: &[(String, Vec<Entry>)], out: &mut Vec<Action>) {
        let global = self.menu.as_ref().is_some_and(|m| m.is_shown());
        let has_project = self.project().is_some();
        let history_on = self.view().history;
        let curl_open = self.view().curl_pane;
        egui::Panel::top("toolbar")
            .frame(egui::Frame::new().fill(ui.visuals().panel_fill).inner_margin(w11ui::tokens::margin_bar()))
            .show_separator_line(true)
            .show(ui, |ui| {
                // phải trước: egui::MenuBar chiếm hết bề rộng còn lại của hàng, nên vẽ nó sau cùng
                // thì nút môi trường mới chạm đúng lề phải (cùng mép với Lưu, Gửi bên dưới)
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if has_project {
                        // nút mở/đóng pane bên phải: ở đầu phải toolbar, như nút Preview pane của fexplorer
                        let tip = format!("{} (Alt+P)", tr!("act.curl_pane"));
                        if icons::button(ui, Icon::PreviewPane, &tip, curl_open).clicked() {
                            out.push(Action::ToggleCurlPane);
                        }
                        ui.add_space(4.0);
                        self.env_picker(ui, out);
                        ui.add_space(4.0);
                        self.env_vars_button(ui, out);
                        ui.add_space(4.0);
                        let r = widgets::icon_text_button(ui, widgets::paint_clock, &tr!("tool.history"), history_on)
                            .on_hover_text(format!("{} (Ctrl+H)", tr!("act.history")));
                        if r.clicked() {
                            out.push(Action::ToggleHistory);
                        }
                    }
                    if !global {
                        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                            egui::MenuBar::new().ui(ui, |ui| {
                                for (label, entries) in menus {
                                    ui.menu_button(label.replace('_', ""), |ui| {
                                        ctxmenu::begin(ui);
                                        entries_ui(ui, entries, out);
                                    });
                                }
                            });
                        });
                    }
                });
            });
    }

    fn env_picker(&mut self, ui: &mut Ui, out: &mut Vec<Action>) {
        let Some(p) = self.project() else { return };
        let dark = ui.visuals().dark_mode;
        let env = p.env().cloned();
        let names: Vec<(String, bool)> = p.envs.iter().map(|e| (e.name.clone(), e.is_prod())).collect();
        let current = p.envs.iter().position(|e| Some(&e.name) == env.as_ref().map(|e| &e.name));
        let prod = env.as_ref().is_some_and(|e| e.is_prod());
        let script_vars = p.script_var_count();
        let script_vars_tip = p
            .script_vars
            .get(&p.env)
            .map(|m| m.iter().map(|(k, v)| format!("{k} = {}", short(v, 60))).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default();
        let tc = w11ui::tokens::colors(ui.visuals());
        let dot = |prod: bool| if prod { tc.danger } else { tc.success };
        let label = env.as_ref().map(|e| e.name.clone()).unwrap_or_else(|| tr!("env.none"));
        let g = ui.painter().layout_no_wrap(label.clone(), FontId::proportional(13.5), ui.visuals().text_color());
        let size = vec2(g.size().x + 52.0, 30.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let v = ui.visuals();
        let fill = if prod {
            w11ui::tokens::tint(tc.danger, dark)
        } else if resp.hovered() {
            v.widgets.hovered.weak_bg_fill
        } else {
            v.widgets.inactive.weak_bg_fill
        };
        ui.painter().rect(rect, 6.0, fill, Stroke::new(1.0, if prod { dot(true) } else { v.widgets.inactive.bg_stroke.color }), egui::StrokeKind::Inside);
        if env.is_some() {
            ui.painter().circle_filled(pos2(rect.min.x + 14.0, rect.center().y), 4.0, dot(prod));
        }
        ui.painter().galley(pos2(rect.min.x + 26.0, rect.center().y - g.size().y / 2.0), g, v.text_color());
        icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.max.x - 14.0, rect.center().y), vec2(10.0, 10.0)), Icon::ChevronDown, v.text_color());
        let resp = resp.on_hover_text(if prod { tr!("env.prod_tip") } else { tr!("env.tip") });
        egui::Popup::menu(&resp).show(|ui| {
            ctxmenu::begin(ui);
            for (i, (n, is_prod)) in names.iter().enumerate() {
                let on = current == Some(i);
                let paint = move |ui: &Ui, r: Rect, _c: Color32| {
                    ui.painter().circle_filled(r.center(), 4.0, dot(*is_prod));
                };
                if ctxmenu::row(ui, Some(&paint), n, if on { "✓" } else { "" }, true, false, false).clicked() {
                    out.push(Action::SetEnv(i));
                    ui.close();
                }
            }
            if !names.is_empty() {
                ctxmenu::separator(ui);
            }
            if ctxmenu::item(ui, Some(Icon::Rename), &tr!("act.edit_env"), "", env.is_some()).clicked() {
                out.push(Action::EditEnv);
                ui.close();
            }
            if ctxmenu::item(ui, Some(Icon::Plus), &tr!("act.new_env"), "", true).clicked() {
                self.pending_new_env = true;
                ui.close();
            }
            if script_vars > 0 {
                ctxmenu::separator(ui);
                if ctxmenu::item(ui, Some(Icon::Delete), &tr!("env.clear_script_vars", n = script_vars), "", true)
                    .on_hover_text(script_vars_tip.clone())
                    .clicked()
                {
                    self.pending_clear_script_vars = true;
                    ui.close();
                }
            }
        });
    }

    /// Eye button left of the environment: a flyout with the variables of the current
    /// environment. A value changed there is a temporary value, kept by wapi like the ones
    /// scripts set and never written into env/*.json; × gives the file's value back.
    fn env_vars_button(&mut self, ui: &mut Ui, out: &mut Vec<Action>) {
        use w11ui::tokens as tk;
        let Some(p) = self.project() else { return };
        let Some(env) = p.env().cloned() else { return };
        let temp = p.script_vars.get(&p.env).cloned().unwrap_or_default();
        let file = env.map();
        // the env file's order first, then names only set for now
        let mut names: Vec<String> = env.vars.iter().filter(|k| k.enabled && !k.key.is_empty()).map(|k| k.key.clone()).collect();
        names.dedup();
        names.extend(temp.keys().filter(|k| !file.contains_key(*k)).cloned());
        let file_name = format!("env/{}.json", env.name);
        let popup_id = egui::Id::unique("env_vars_flyout");
        let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        let tip = tr!("envv.tip", n = env.name);
        let resp = icons::button(ui, Icon::Eye, &tip, open);
        let mut ops: Vec<(String, Option<String>)> = vec![];
        let mut clear = false;
        egui::Popup::from_toggle_button_response(&resp)
            .id(popup_id)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::BOTTOM_END)
            .width(460.0)
            .show(|ui| {
                ui.spacing_mut().item_spacing = vec2(tk::SPACE_8, tk::SPACE_4);
                let c = tk::colors(ui.visuals());
                let dark = ui.visuals().dark_mode;
                let mono_f = FontId::monospace(tk::TEXT_MONO);
                ui.label(RichText::new(tr!("envv.title", n = env.name)).size(tk::TEXT_SUBTITLE).strong());
                ui.label(RichText::new(tr!("envv.hint", f = file_name)).size(tk::TEXT_SMALL).color(c.text_secondary));
                ui.add_space(tk::SPACE_12 - tk::SPACE_4);
                if names.is_empty() {
                    ui.label(RichText::new(tr!("envv.empty")).color(c.text_secondary));
                }
                // an input of the shared style: 30 high, stroke_field, 2 px accent underline on focus
                let field = |ui: &mut Ui, id: egui::Id, text: &mut String, hint: &str, w: f32| -> egui::Response {
                    let focused = ui.memory(|m| m.has_focus(id));
                    let fr = tk::field_frame(ui, false, focused).show(ui, |ui| {
                        ui.set_width(w - 2.0 * tk::PAD_FIELD_X - 2.0);
                        TextEdit::singleline(text)
                            .id(id)
                            .font(FontId::monospace(tk::TEXT_MONO))
                            .hint_text(hint)
                            .frame(egui::Frame::NONE)
                            .margin(egui::Margin::ZERO)
                            .align(egui::Align2::LEFT_CENTER)
                            .min_size(vec2(0.0, tk::CONTROL_H - 2.0))
                            .desired_width(f32::INFINITY)
                            .show(ui)
                            .response
                    });
                    if focused {
                        tk::paint_field_focus(ui, fr.response.rect);
                    }
                    fr.inner.response
                };
                let name_w = 150.0;
                egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                    for k in &names {
                        let is_temp = temp.contains_key(k);
                        let mut val = temp.get(k).or(file.get(k)).cloned().unwrap_or_default();
                        let row = vec2(ui.available_width(), tk::CONTROL_H);
                        ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(Align::Center), |ui| {
                            // name, and the "temporary" label badge (orange = changed) at its right
                            let (nr, _) = ui.allocate_exact_size(vec2(name_w, tk::CONTROL_H), Sense::hover());
                            let mut text_w = name_w;
                            if is_temp {
                                let g = ui.painter().layout_no_wrap(tr!("envv.temp"), FontId::proportional(tk::TEXT_SMALL), c.warning);
                                let bw = g.size().x + 2.0 * tk::SPACE_8 + 4.0; // lề 10
                                let br = Rect::from_min_size(pos2(nr.max.x - bw - tk::SPACE_8, nr.center().y - 12.0), vec2(bw, 24.0));
                                ui.painter().rect_filled(br, tk::RADIUS_SM, c.warning.gamma_multiply(if dark { 0.24 } else { 0.16 }));
                                let tp = br.center() - g.size() / 2.0;
                                ui.painter().galley(tp, g.clone(), c.warning);
                                ui.painter().galley(tp + vec2(0.4, 0.0), g, c.warning); // đậm
                                text_w = br.min.x - nr.min.x - tk::SPACE_8;
                            }
                            let g = ui.painter().layout_no_wrap(k.clone(), mono_f.clone(), c.text_primary);
                            let tr_ = Rect::from_min_size(nr.min, vec2(text_w, nr.height()));
                            ui.painter().with_clip_rect(tr_).galley(pos2(nr.min.x, nr.center().y - g.size().y / 2.0), g, c.text_primary);
                            let end_w = tk::ICON_BUTTON_W;
                            let w = ui.available_width() - end_w - ui.spacing().item_spacing.x;
                            let r = field(ui, egui::Id::unique(("envv", &env.name, k)), &mut val, "", w);
                            if r.changed() {
                                // back to the file's value: no temporary value any more
                                let same = file.get(k) == Some(&val);
                                ops.push((k.clone(), if same { None } else { Some(val.clone()) }));
                            }
                            if is_temp {
                                let back = match file.get(k) {
                                    Some(v) => tr!("envv.reset", v = short(v, 60)),
                                    None => tr!("envv.remove"),
                                };
                                if icons::button(ui, Icon::Close, &back, false).clicked() {
                                    ops.push((k.clone(), None));
                                }
                            } else {
                                ui.add_space(end_w);
                            }
                        });
                    }
                    // a name that is not in the env file yet, for now only: name and value in the
                    // same columns as the rows above, + where their × is
                    let new_id = egui::Id::unique(("envv_new", &env.name));
                    let (mut new_k, mut new_v): (String, String) = ui.data(|d| d.get_temp(new_id)).unwrap_or_default();
                    let row = vec2(ui.available_width(), tk::CONTROL_H);
                    ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(Align::Center), |ui| {
                        let gap = ui.spacing().item_spacing.x;
                        let rk = field(ui, egui::Id::unique(("envv_new_k", &env.name)), &mut new_k, &tr!("envv.new_hint"), name_w);
                        let w = ui.available_width() - tk::ICON_BUTTON_W - gap;
                        let rv = field(ui, egui::Id::unique(("envv_new_v", &env.name)), &mut new_v, &tr!("envv.value_hint"), w);
                        let name = new_k.trim().to_string();
                        let ok = !name.is_empty() && !names.contains(&name);
                        let enter = (rk.lost_focus() || rv.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let add = ui.add_enabled_ui(ok, |ui| icons::button(ui, Icon::Plus, &tr!("envv.add"), false)).inner.clicked();
                        if ok && (add || enter) {
                            ops.push((name, Some(std::mem::take(&mut new_v))));
                            new_k.clear();
                        }
                    });
                    ui.data_mut(|d| d.insert_temp(new_id, (new_k, new_v)));
                });
                ui.add_space(tk::SPACE_8 - tk::SPACE_4);
                ui.add(egui::Separator::default().spacing(tk::SPACE_8));
                // buttons share the rows' right edge
                ui.allocate_ui_with_layout(vec2(ui.available_width(), tk::CONTROL_H), egui::Layout::right_to_left(Align::Center), |ui| {
                    // both buttons as wide as the wider label
                    let n = temp.len();
                    let (l_edit, l_clear) = (tr!("envv.edit_file"), tr!("envv.clear", n = n));
                    let text_w = |t: &str| ui.painter().layout_no_wrap(t.to_string(), FontId::proportional(tk::TEXT_BODY), Color32::WHITE).size().x;
                    let bw = (text_w(&l_edit).max(text_w(&l_clear)) + 2.0 * tk::SPACE_12).max(96.0);
                    if ui.add(w11ui::button::standard(l_edit).min_width(bw)).clicked() {
                        out.push(Action::EditEnv);
                        ui.close();
                    }
                    if ui.add_enabled(n > 0, w11ui::button::standard(l_clear).min_width(bw)).clicked() {
                        clear = true;
                    }
                });
            });
        if let Some(p) = self.project_mut() {
            if clear {
                p.clear_script_vars();
            }
            p.apply_script_vars(&ops);
        }
    }

    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        let toast = self
            .toast
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(4))
            .map(|(t, _)| t.clone());
        if toast.is_some() {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        let (left, right, warn) = match self.project() {
            Some(p) => {
                let cur = p.current();
                let left = toast.clone().unwrap_or_else(|| match cur {
                    Some(it) => match it.rel() {
                        Some(r) => r.to_string(),
                        None => tr!("status.draft"),
                    },
                    None => tilde(&p.root),
                });
                let (right, warn) = match cur {
                    Some(it) => {
                        let mut r = it.req.clone();
                        r.split_query();
                        let prep = http::prepare(&r, &p.vars());
                        if prep.missing.is_empty() {
                            (format!("→ {}", prep.url), false)
                        } else {
                            (tr!("status.missing", v = prep.missing.join(", ")), true)
                        }
                    }
                    None => (String::new(), false),
                };
                (left, right, warn)
            }
            None => (toast.unwrap_or_default(), String::new(), false),
        };
        // the status bar of every w11ui app (34 high, small text)
        w11ui::chrome::status_bar(ui, "status", |ui| {
            let c = w11ui::tokens::colors(ui.visuals());
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let mut t = RichText::new(right).font(mono(w11ui::tokens::TEXT_SMALL));
                if warn {
                    t = t.color(c.warning);
                }
                ui.add(egui::Label::new(t).truncate()).on_hover_text(tr!("status.url_tip"));
                ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(left).truncate());
                });
            });
        });
    }

    // -----------------------------------------------------------------------------------------
    // Start page

    pub(super) fn welcome(&mut self, ui: &mut Ui) {
        if self.recent_checked.elapsed() > Duration::from_secs(2) {
            self.recent_checked = std::time::Instant::now();
            self.settings.refresh_recent();
        }
        let recent = self.settings.recent.clone();
        let mut open = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(w11ui::tokens::SPACE_48);
                ui.add(egui::Image::new(egui::include_image!("../../assets/wapi.svg")).fit_to_exact_size(vec2(72.0, 72.0)));
                ui.add_space(w11ui::tokens::SPACE_12);
                ui.label(RichText::new(tr!("app.name")).size(w11ui::tokens::TEXT_DISPLAY).strong());
                ui.label(RichText::new(tr!("welcome.tagline")).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
                ui.add_space(w11ui::tokens::SPACE_24);
                if widgets::accent_button(ui, &tr!("welcome.open"), 220.0).clicked() {
                    self.pending.push(Action::OpenFolder);
                }
                ui.add_space(w11ui::tokens::SPACE_8);
                ui.label(RichText::new(tr!("welcome.hint")).size(w11ui::tokens::TEXT_SMALL).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
                ui.add_space(w11ui::tokens::SPACE_24);
                let w = ui.available_width().min(560.0);
                ui.allocate_ui(vec2(w, 0.0), |ui| {
                    ui.set_width(w);
                    ui.label(RichText::new(tr!("welcome.recent")).strong());
                    ui.add_space(4.0);
                    if recent.is_empty() {
                        ui.label(RichText::new(tr!("welcome.no_recent")).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
                    }
                    for p in &recent {
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let dir = p.parent().map(tilde).unwrap_or_default();
                        let (rect, resp) = ui.allocate_exact_size(vec2(w, 42.0), Sense::click());
                        let v = ui.visuals();
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, w11ui::tokens::RADIUS_MD, w11ui::tokens::colors(v).subtle_hover);
                        }
                        let ir = Rect::from_center_size(pos2(rect.min.x + 22.0, rect.center().y), vec2(22.0, 22.0));
                        icons::folder(ui, ir);
                        let c = if p.is_dir() { v.text_color() } else { v.weak_text_color() };
                        ui.painter().text(pos2(ir.max.x + 12.0, rect.min.y + 6.0), egui::Align2::LEFT_TOP, name, FontId::proportional(13.5), c);
                        ui.painter().text(pos2(ir.max.x + 12.0, rect.max.y - 6.0), egui::Align2::LEFT_BOTTOM, dir, FontId::proportional(11.5), v.weak_text_color());
                        if resp.clicked() {
                            open = Some(p.clone());
                        }
                    }
                });
            });
        });
        if let Some(p) = open {
            self.open_path(&p);
        }
    }

    // -----------------------------------------------------------------------------------------
    // Sidebar

    pub(super) fn sidebar(&mut self, ui: &mut Ui) {
        let mut act: Option<RowAct> = None;
        let show_history = self.view().history;
        let focus_search = std::mem::take(&mut self.focus_search);
        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(250.0)
            .size_range(180.0..=480.0)
            .frame(egui::Frame::new().fill(ui.visuals().panel_fill).inner_margin(w11ui::tokens::margin_sidebar()))
            .show(ui, |ui| {
                let ui = &mut w11ui::chrome::contained(ui); // chỉ người dùng đổi cỡ panel
                let pid = self.projects[self.active].id.clone();
                // search box and "+"
                ui.horizontal(|ui| {
                    let p = &mut self.projects[self.active];
                    use w11ui::tokens as tk;
                    let sid = egui::Id::unique(("search", &pid));
                    // search field: 30 high, field frame, search icon 14, text centred. Every width
                    // is fixed from the row's width, so the field can never ask for more room
                    // than the sidebar has (that made the panel grow by itself)
                    let gap = ui.spacing().item_spacing.x;
                    let field_w = (ui.available_width() - tk::ICON_BUTTON_W - gap).max(60.0);
                    let inner_w = field_w - 2.0 * tk::PAD_FIELD_X - 2.0;
                    let text_w = (inner_w - tk::ICON_SM - gap).max(20.0);
                    let focused = ui.memory(|m| m.has_focus(sid));
                    let r = w11ui::tokens::field_frame(ui, false, focused)
                        .show(ui, |ui| {
                            ui.set_width(inner_w);
                            ui.set_height(tk::CONTROL_H - 2.0);
                            ui.horizontal_centered(|ui| {
                                let (ir, _) = ui.allocate_exact_size(vec2(w11ui::tokens::ICON_SM, w11ui::tokens::ICON_SM), Sense::hover());
                                icons::paint(ui.painter(), ir, Icon::Search, w11ui::tokens::colors(ui.visuals()).text_secondary);
                                let out = TextEdit::singleline(&mut p.search)
                                    .id(sid)
                                    .frame(egui::Frame::NONE)
                                    .margin(egui::Margin::ZERO)
                                    .align(egui::Align2::LEFT_CENTER)
                                    .min_size(vec2(0.0, w11ui::tokens::CONTROL_H - 2.0))
                                    .hint_text(tr!("side.search"))
                                    .desired_width(text_w)
                                    .show(ui);
                                let s = p.search.clone();
                                widgets::ime(ui, &out, &s, false);
                                out.response
                            })
                            .inner
                        })
                        .inner;
                    if focus_search {
                        r.request_focus();
                    }
                    if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        p.search.clear();
                    }
                    if icons::button(ui, Icon::Plus, &format!("{} (Ctrl+N)", tr!("act.new_request")), false).clicked() {
                        act = Some(RowAct::NewIn(String::new()));
                    }
                    // arrows and Enter move through the list while typing
                    // Enter makes the line edit lose focus in the same frame
                    let enter_now = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if r.has_focus() || enter_now {
                        let (up, down, enter) = ui.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::Enter)));
                        if up || down || enter {
                            let rows = visible_rows(p, show_history);
                            if !rows.is_empty() {
                                let at = p.selected.as_ref().and_then(|s| rows.iter().position(|r| r == s));
                                let next = match (at, up, down) {
                                    (None, _, _) => 0,
                                    (Some(i), true, _) => i.saturating_sub(1),
                                    (Some(i), _, true) => (i + 1).min(rows.len() - 1),
                                    (Some(i), _, _) => i,
                                };
                                p.selected = Some(rows[next].clone());
                            }
                            if enter {
                                // picked: the whole list again, the request in view
                                p.search.clear();
                                self.focus_url = true;
                            }
                        }
                    }
                });
                ui.add_space(w11ui::tokens::SPACE_8);
                if show_history {
                    self.history_list(ui, &mut act);
                } else {
                    self.request_list(ui, &mut act);
                }
            });
        if let Some(a) = act {
            self.row_action(ui.ctx(), a);
        }
    }

    fn request_list(&mut self, ui: &mut Ui, act: &mut Option<RowAct>) {
        let p = &self.projects[self.active];
        let q = model::fold(p.search.trim());
        let matches = |it: &crate::project::Item| -> bool {
            q.is_empty()
                || model::fold(&it.req.label()).contains(&q)
                || model::fold(&it.req.url).contains(&q)
                || model::fold(&it.req.method).contains(&q)
                || it.rel().is_some_and(|r| model::fold(r).contains(&q))
        };
        let drafts: Vec<usize> = (0..p.items.len()).filter(|&i| p.items[i].is_draft() && matches(&p.items[i])).collect();
        let mut sections: Vec<(String, Vec<usize>)> = vec![];
        for g in &p.groups {
            let rows: Vec<usize> = (0..p.items.len()).filter(|&i| !p.items[i].is_draft() && p.items[i].group() == g && matches(&p.items[i])).collect();
            if q.is_empty() || !rows.is_empty() {
                sections.push((g.clone(), rows));
            }
        }
        let top: Vec<usize> = (0..p.items.len()).filter(|&i| !p.items[i].is_draft() && p.items[i].group().is_empty() && matches(&p.items[i])).collect();
        let nothing = drafts.is_empty() && top.is_empty() && sections.iter().all(|s| s.1.is_empty());
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if nothing {
                ui.add_space(12.0);
                let t = if q.is_empty() { tr!("side.empty") } else { tr!("side.no_match") };
                ui.label(RichText::new(t).size(w11ui::tokens::TEXT_SMALL).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
            }
            if !drafts.is_empty() {
                group_header(ui, &tr!("side.drafts"), None, false, act);
                for &i in &drafts {
                    request_row(ui, p, i, act);
                }
                ui.add_space(4.0);
            }
            for (g, rows) in &sections {
                let folded = q.is_empty() && p.folded.contains(g);
                group_header(ui, g, Some(g), folded, act);
                if !folded {
                    for &i in rows {
                        request_row(ui, p, i, act);
                    }
                    if rows.is_empty() {
                        ui.label(RichText::new(format!("      {}", tr!("side.group_empty"))).size(w11ui::tokens::TEXT_SMALL).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
                    }
                }
                ui.add_space(4.0);
            }
            if !top.is_empty() && !sections.is_empty() {
                ui.add_space(2.0);
            }
            for &i in &top {
                request_row(ui, p, i, act);
            }
        });
    }

    fn history_list(&mut self, ui: &mut Ui, act: &mut Option<RowAct>) {
        let p = &self.projects[self.active];
        let q = model::fold(p.search.trim());
        let rows: Vec<usize> = (0..self.history.len())
            .filter(|&i| {
                let h = &self.history[i];
                h.project == p.root && (q.is_empty() || model::fold(&h.url).contains(&q) || model::fold(&h.request.label()).contains(&q))
            })
            .collect();
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("side.history")).strong().size(w11ui::tokens::TEXT_BODY));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if !rows.is_empty() && icons::button(ui, Icon::Delete, &tr!("side.clear_history"), false).clicked() {
                    *act = Some(RowAct::ClearHistory);
                }
            });
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if rows.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new(tr!("side.no_history")).size(w11ui::tokens::TEXT_SMALL).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
            }
            let dark = ui.visuals().dark_mode;
            // the send being looked at: selected as in the request tree
            let open_id = p.current().and_then(|it| it.from_history.as_ref()).map(|f| f.id.clone());
            for i in rows {
                let h = &self.history[i];
                let w = ui.available_width();
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                let v = ui.visuals();
                let selected = !h.id.is_empty() && open_id.as_deref() == Some(h.id.as_str());
                if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, selected) {
                    ui.painter().rect_filled(w11ui::tokens::row_fill_rect(rect), w11ui::tokens::RADIUS_MD, f);
                }
                if selected {
                    w11ui::tokens::paint_selection_pill(ui, w11ui::tokens::row_fill_rect(rect));
                }
                widgets::method_label(ui, Rect::from_min_size(rect.min + vec2(8.0, 2.0), vec2(48.0, 18.0)), &h.request.method);
                let (st, col) = match (h.status, &h.error) {
                    (Some(s), _) => (s.to_string(), status_color(s, dark)),
                    (None, Some(_)) => (tr!("side.failed"), v.error_fg_color),
                    _ => (String::new(), v.weak_text_color()),
                };
                let label = h.request.label();
                let label = if label.is_empty() { h.url.clone() } else { label };
                // the time on the right first: the name gets the room left of it, on ONE line
                // (a long path cut with "…", the whole URL in the tooltip), so it never runs
                // into the status line under it
                let when = ui.painter().text(pos2(rect.max.x - 6.0, rect.min.y + 4.0), egui::Align2::RIGHT_TOP, history::when(h.time), FontId::proportional(11.5), v.weak_text_color());
                let x = rect.min.x + 58.0;
                let one_line = |text: String, size: f32, color: egui::Color32, max_w: f32| {
                    let mut job = egui::text::LayoutJob::simple_singleline(text, FontId::proportional(size), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(10.0));
                    ui.painter().layout_job(job)
                };
                let g = one_line(label, 13.0, v.text_color(), when.min.x - w11ui::tokens::SPACE_8 - x);
                ui.painter().galley(pos2(x, rect.min.y + 3.0), g, v.text_color());
                let g = one_line(format!("{st} · {} ms · {}", h.ms, h.env), 11.5, col, rect.max.x - 6.0 - x);
                ui.painter().galley(pos2(x, rect.max.y - 4.0 - g.size().y), g, col);
                if resp.on_hover_text(&h.url).clicked() {
                    *act = Some(RowAct::History(i));
                }
            }
        });
    }

    fn row_action(&mut self, ctx: &egui::Context, a: RowAct) {
        let pid = self.active;
        match a {
            RowAct::Select(s) => {
                self.projects[pid].selected = Some(s);
                self.session_dirty = true;
            }
            RowAct::Send(s) => {
                self.projects[pid].selected = Some(s);
                self.send(ctx);
            }
            RowAct::Duplicate(s) => {
                self.projects[pid].selected = Some(s);
                self.pending.push(Action::Duplicate);
            }
            RowAct::Rename(s) => {
                self.projects[pid].selected = Some(s);
                self.focus_name = true;
            }
            RowAct::Delete(s) => {
                self.projects[pid].selected = Some(s);
                self.pending.push(Action::Delete);
            }
            RowAct::CopyCurl(s) => {
                self.projects[pid].selected = Some(s);
                self.pending.push(Action::CopyCurl);
            }
            RowAct::Show(s) => {
                let p = &self.projects[pid];
                if let Some(r) = p.find(&s).and_then(|i| i.rel()) {
                    w11ui::xdg::show_in_folder(&p.root.join(r));
                }
            }
            RowAct::NewIn(g) => self.new_request((!g.is_empty()).then_some(g)),
            RowAct::Fold(g) => {
                let p = &mut self.projects[pid];
                if !p.folded.remove(&g) {
                    p.folded.insert(g);
                }
                self.session_dirty = true;
            }
            // a send of the history: its request (as written, in a draft) and the answer it
            // got then; the list stays open to look at the others
            RowAct::History(i) => {
                if let Some(h) = self.history.get(i).cloned() {
                    let p = &mut self.projects[pid];
                    // opened already: that draft again
                    let open = (!h.id.is_empty())
                        .then(|| p.items.iter().find(|it| it.from_history.as_ref().is_some_and(|f| f.id == h.id)).map(|it| it.sel.clone()))
                        .flatten();
                    if let Some(sel) = open {
                        p.selected = Some(sel);
                    } else {
                        let sel = p.new_draft(h.request.clone());
                        let ex = history::load_exchange(&h.id);
                        if let Some(it) = p.find_mut(&sel) {
                            let mut note = None;
                            match ex.as_ref().and_then(|e| e.response.as_ref().map(|r| (e, r))) {
                                Some((e, r)) => {
                                    it.resp = Some(crate::project::RespView::new(r.to_response(), e.sent.url.clone(), Some(&e.sent)));
                                    if r.truncated {
                                        note = Some(tr!("hist.truncated", n = crate::fmt_size(history::MAX_BODY)));
                                    }
                                }
                                None if ex.is_none() => note = Some(tr!("hist.not_kept")),
                                None => {}
                            }
                            it.error = h.error.clone();
                            it.resp_tab = RespTab::Body;
                            it.from_history = Some(crate::project::FromHistory { id: h.id.clone(), time: h.time, note });
                        }
                    }
                    self.session_dirty = true;
                }
            }
            RowAct::ClearHistory => {
                let root = self.projects[pid].root.clone();
                let mut all = history::load();
                all.retain(|h| h.project != root);
                history::save(&all);
                self.history = all;
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Request and response

    pub(super) fn main_pane(&mut self, ui: &mut Ui) {
        let has = self.projects[self.active].current().is_some();
        if !has {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(tr!("req.none")).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
            });
            return;
        }
        // lệnh curl: panel trượt ra từ bên phải, cạnh cả request lẫn kết quả (như pane xem trước của fexplorer).
        // Cửa sổ hẹp thì tạm ẩn, vẫn nhớ trạng thái bật.
        let fits = ui.available_width() >= 760.0;
        // each project tab keeps its own pane width and divider
        let pid = self.project().map(|p| p.id.clone()).unwrap_or_default();
        let mut open = self.view().curl_pane && fits;
        let was_open = open;
        egui::Panel::right(("curl_pane", &pid))
            .resizable(true)
            .default_size(380.0)
            .size_range(280.0..=640.0)
            // lề trên như pane request bên cạnh, để hai hàng tiêu đề thẳng nhau
            .frame(egui::Frame::new().fill(ui.visuals().panel_fill).inner_margin(egui::Margin { top: 10, ..w11ui::tokens::margin_pane() }))
            .show_collapsible(ui, &mut open, |ui| w11ui::chrome::contain(ui, |ui| self.curl_pane(ui)));
        if open != was_open && fits {
            // kéo mép panel quá nhỏ thì egui đóng nó: nhớ lại như khi bấm nút
            self.set_view(|v| v.curl_pane = open, |s, v| s.curl_pane = v.curl_pane);
        }
        // the request keeps room for all its controls and a few lines of the script / body
        // editor; below that the divider stops (it never covers them), the response keeps 120
        let total = ui.available_height();
        let req_min = 10.0 + self.req_fixed_h + TAB_MIN_H + 6.0;
        let max_req = (total - RESP_MIN_H).max(req_min);
        let default_h = (total * self.view().split).clamp(req_min, max_req);
        let r = egui::Panel::top(("request_part", &pid))
            .resizable(true)
            .default_size(default_h)
            .size_range(req_min..=max_req)
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: w11ui::tokens::INSET_PANE, right: w11ui::tokens::INSET_PANE, top: 10, bottom: 6 }))
            .show(ui, |ui| w11ui::chrome::contain(ui, |ui| self.request_editor(ui)));
        let h = r.response.rect.height();
        if (h - self.req_height).abs() > 1.0 && !ui.input(|i| i.pointer.any_down()) {
            self.req_height = h;
            if total > 0.0 {
                // held for this tab only (a new tab starts at a third again)
                let split = (h / total).clamp(0.15, 0.9);
                if let Some(p) = self.project_mut() {
                    p.view.split = split;
                }
            }
        }
        let fill = {
            let v = ui.visuals();
            if v.dark_mode { v.panel_fill.gamma_multiply(0.82) } else { v.faint_bg_color }
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin { left: w11ui::tokens::INSET_PANE, right: w11ui::tokens::INSET_PANE, top: 8, bottom: 6 }))
            .show(ui, |ui| self.response_pane(ui));
    }

    /// Nội dung panel curl: tiêu đề + Chép + đóng, ghi chú về biến, lệnh đầy đủ (chọn được để chép một phần).
    fn curl_pane(&mut self, ui: &mut Ui) {
        let cmd = self.current_curl().unwrap_or_default();
        let env = self.project().and_then(|p| p.env().map(|e| e.name.clone()));
        let weak = w11ui::tokens::colors(ui.visuals()).text_secondary;
        let mut copy = false;
        let row = vec2(ui.available_width(), w11ui::tokens::CONTROL_H);
        ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(Align::Center), |ui| {
            ui.label(RichText::new(tr!("req.curl_pane")).strong().size(w11ui::tokens::TEXT_SUBTITLE));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let close = |p: &egui::Painter, r: Rect, c: Color32| icons::paint(p, r.shrink(3.0), Icon::Close, c);
                if widgets::tool_button(ui, close, None, true, widgets::Look::Plain).on_hover_text(tr!("req.curl_close")).clicked() {
                    self.pending.push(Action::ToggleCurlPane);
                }
                let copy_paint = |p: &egui::Painter, r: Rect, c: Color32| icons::paint(p, r, Icon::Copy, c);
                copy = widgets::tool_button(ui, copy_paint, Some(&tr!("req.curl_copy")), !cmd.is_empty(), widgets::Look::Plain)
                    .on_hover_text("Ctrl+Shift+C")
                    .clicked();
            });
        });
        ui.label(RichText::new(match &env {
            Some(e) => tr!("req.curl_vars_env", env = e),
            None => tr!("req.curl_vars"),
        }).size(w11ui::tokens::TEXT_SMALL).color(weak));
        ui.add_space(w11ui::tokens::SPACE_8 - ui.spacing().item_spacing.y);
        let v = ui.visuals().clone();
        egui::Frame::new()
            .fill(v.extreme_bg_color)
            .stroke(Stroke::new(1.0, w11ui::tokens::colors(&v).stroke_divider))
            .corner_radius(w11ui::tokens::radius_md())
            .inner_margin(egui::Margin::same(w11ui::tokens::SPACE_8 as i8))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                read_only_text(ui, "curl_text", &cmd, mono(12.5));
            });
        if copy {
            self.pending.push(Action::CopyCurl);
        }
    }

    fn request_editor(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let focus_name = std::mem::take(&mut self.focus_name);
        let focus_url = std::mem::take(&mut self.focus_url);
        let mut out: Vec<Action> = vec![];
        let mut import: Option<String> = None;
        let p = &mut self.projects[self.active];
        let vars = p.vars();
        let pid = p.id.clone();
        let Some(it) = p.current_mut() else { return };
        let key = format!("{pid}{:?}", it.sel);
        let modified = it.modified();
        let draft = it.is_draft();
        let sending = it.job.is_some();
        let group = it.group().to_string();
        // name, unsaved dot, Save
        // hàng cao đúng bằng nút Lưu ngay từ đầu, để chữ đặt trước nút cũng nằm giữa hàng
        let row = vec2(ui.available_width(), w11ui::tokens::CONTROL_H);
        ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(Align::Center), |ui| {
            let weak = w11ui::tokens::colors(ui.visuals()).text_secondary;
            if draft {
                ui.label(RichText::new(tr!("side.drafts")).color(weak));
                ui.label(RichText::new("›").color(weak));
            } else if !group.is_empty() {
                ui.label(RichText::new(&group).color(weak));
                ui.label(RichText::new("›").color(weak));
            }
            let hint = {
                let l = it.req.label();
                if l.is_empty() { tr!("req.name_hint") } else { l }
            };
            let w = (ui.available_width() - 150.0).max(80.0);
            let out_name = TextEdit::singleline(&mut it.req.name)
                .id(egui::Id::unique(("name", &key)))
                .hint_text(hint)
                .font(FontId::proportional(15.0))
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(w)
                .show(ui);
            let s = it.req.name.clone();
            widgets::ime(ui, &out_name, &s, false);
            if focus_name {
                out_name.response.request_focus();
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let label = if draft { tr!("req.save_draft") } else { tr!("act.save") };
                let b = widgets::tool_button(ui, widgets::paint_save, Some(&label), draft || modified, widgets::Look::Plain);
                if b.on_hover_text("Ctrl+S").clicked() {
                    out.push(Action::Save);
                }
                if modified {
                    ui.label(RichText::new(tr!("req.unsaved")).size(w11ui::tokens::TEXT_SMALL).color(weak));
                }
            });
        });
        ui.add_space(6.0);
        // method | URL      [Copy curl] [Send]
        let url_id = egui::Id::unique(("url", &key));
        ui.horizontal(|ui| {
            // ô URL lấy đúng phần còn lại để nút Gửi chạm lề phải của pane, cùng mép với nút Lưu
            // Send / Cancel: icon only, the name in the tooltip
            let send_look = if sending { widgets::Look::Plain } else { widgets::Look::Accent };
            let gap = ui.spacing().item_spacing.x;
            let right_w = widgets::tool_button_width(ui, None, send_look) + gap;
            let w = (ui.available_width() - right_w).max(200.0);
            let v = ui.visuals().clone();
            let focused = ctx.memory(|m| m.has_focus(url_id));
            // a curl command pasted into the URL bar becomes the request
            if focused {
                let pasted = ui.input_mut(|i| {
                    let at = i.events.iter().position(|e| matches!(e, Event::Paste(s) if curl::looks_like_curl(s)))?;
                    match i.events.remove(at) {
                        Event::Paste(s) => Some(s),
                        _ => None,
                    }
                });
                import = pasted;
            }
            egui::Frame::new()
                .fill(v.extreme_bg_color)
                .stroke(Stroke::new(1.0, if focused { w11ui::style::accent(&v) } else { v.widgets.inactive.bg_stroke.color }))
                .corner_radius(6.0)
                .inner_margin(egui::Margin { left: 4, right: 8, top: 3, bottom: 3 })
                .show(ui, |ui| {
                    ui.set_width(w - 14.0); // − lề trong 4 + 8, viền 1 + 1
                    ui.horizontal(|ui| {
                        widgets::method_picker(ui, &mut it.req.method);
                        let (sr, _) = ui.allocate_exact_size(vec2(1.0, 22.0), Sense::hover());
                        ui.painter().vline(sr.center().x, sr.y_range(), Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color));
                        let o = widgets::var_field(ui, url_id, &mut it.req.url, &tr!("req.url_hint"), &vars, ui.available_width(), true);
                        if focus_url {
                            o.response.request_focus();
                        }
                        if o.response.lost_focus() {
                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                out.push(Action::Send);
                            }
                            it.req.split_query();
                        }
                    });
                });
            if sending {
                let stop = |p: &egui::Painter, r: Rect, c: Color32| icons::paint(p, r, Icon::Close, c);
                if widgets::tool_button(ui, stop, None, true, widgets::Look::Plain).on_hover_text(format!("{} (Esc)", tr!("req.cancel"))).clicked() {
                    out.push(Action::Cancel);
                }
            } else if widgets::tool_button(ui, widgets::paint_send, None, true, widgets::Look::Accent)
                .on_hover_text(format!("{} (Ctrl+Enter)", tr!("req.send")))
                .clicked()
            {
                out.push(Action::Send);
            }
        });
        ui.add_space(8.0);
        // Params | Auth | Headers | Body
        let count = |v: &[model::Kv]| v.iter().filter(|k| k.enabled && !k.key.is_empty()).count();
        let tabs = [
            (ReqTab::Params, tr!("req.params"), count_badge(count(&it.req.params))),
            (ReqTab::Auth, tr!("req.auth"), if it.req.auth == Auth::None { Badge::None } else { Badge::Dot }),
            (ReqTab::Headers, tr!("req.headers"), count_badge(count(&it.req.headers))),
            (ReqTab::Body, tr!("req.body"), if it.req.body.kind == BodyKind::None { Badge::None } else { Badge::Dot }),
            (ReqTab::Scripts, tr!("req.scripts"), if it.req.scripts.is_empty() { Badge::None } else { Badge::Dot }),
        ];
        if let Some(t) = tab_strip(ui, &tabs, it.req_tab) {
            it.req_tab = t;
        }
        ui.add_space(6.0);
        let fixed_h = ui.cursor().top() - ui.max_rect().top();
        // the script and body editors fill the rest of the request part and stretch with the
        // divider; the other tabs scroll
        let fills = it.req_tab == ReqTab::Scripts || (it.req_tab == ReqTab::Body && matches!(it.req.body.kind, BodyKind::Json | BodyKind::Text));
        if fills {
            match it.req_tab {
                ReqTab::Body => body_ui(ui, &key, &mut it.req.body, &vars),
                _ => scripts_ui(ui, &key, &mut it.req.scripts, &mut it.post_script),
            }
        } else {
        egui::ScrollArea::vertical().id_salt(("reqtab", &key)).auto_shrink(false).show(ui, |ui| match it.req_tab {
            ReqTab::Params => {
                widgets::kv_table(ui, &format!("p{key}"), &mut it.req.params, &vars, &tr!("kv.param"), &tr!("kv.value_hint"));
            }
            ReqTab::Headers => {
                widgets::kv_table(ui, &format!("h{key}"), &mut it.req.headers, &vars, &tr!("kv.header"), &tr!("kv.value_hint"));
                ui.add_space(6.0);
                ui.label(RichText::new(tr!("req.auto_headers")).size(w11ui::tokens::TEXT_SMALL).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
            }
            ReqTab::Auth => auth_ui(ui, &key, &mut it.req.auth, &vars),
            ReqTab::Body => body_ui(ui, &key, &mut it.req.body, &vars),
            ReqTab::Scripts => scripts_ui(ui, &key, &mut it.req.scripts, &mut it.post_script),
        });
        }
        self.req_fixed_h = fixed_h;
        if let Some(s) = import {
            self.pending_import = Some(s);
        }
        self.pending.extend(out);
    }

    fn response_pane(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let p = &mut self.projects[self.active];
        let Some(it) = p.current_mut() else { return };
        let dark = ui.visuals().dark_mode;
        let weak = w11ui::tokens::colors(ui.visuals()).text_secondary;
        if let Some(job) = &it.job {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.add(egui::Spinner::new().size(w11ui::tokens::ICON_LG));
                ui.add_space(8.0);
                ui.label(tr!("resp.sending", t = format!("{:.1}", job.started.elapsed().as_secs_f32())));
                ui.label(RichText::new(&job.prepared.url).font(mono(12.0)).color(weak));
                ui.add_space(8.0);
                if ui.add(w11ui::button::standard(tr!("req.cancel"))).clicked() {
                    self.pending.push(Action::Cancel);
                }
            });
            return;
        }
        // header row: tabs on the left, status on the right
        let mut copy: Option<String> = None;
        ui.horizontal(|ui| {
            let mut tabs = vec![];
            if let Some(rv) = &it.resp {
                tabs.push((RespTab::Body, tr!("resp.body"), Badge::None));
                tabs.push((RespTab::Headers, tr!("resp.headers"), count_badge(rv.resp.headers.len())));
                tabs.push((RespTab::Raw, tr!("resp.raw"), Badge::None));
            }
            if !it.reports.is_empty() {
                let (l, b) = scripts_tab_label(&it.reports);
                tabs.push((RespTab::Scripts, l, b));
            }
            if tabs.is_empty() {
                ui.label(RichText::new(tr!("resp.title")).strong());
            } else if let Some(t) = tab_strip(ui, &tabs, it.resp_tab) {
                it.resp_tab = t;
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if let Some(rv) = &it.resp {
                    if icons::button(ui, Icon::Copy, &tr!("resp.copy"), false).clicked() {
                        copy = Some(match it.resp_tab {
                            RespTab::Body => match &rv.json {
                                Some(j) => serde_json::to_string_pretty(j.value()).unwrap_or_default(),
                                None => String::from_utf8_lossy(&rv.resp.body).into_owned(),
                            },
                            RespTab::Headers => rv.resp.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n"),
                            RespTab::Raw => rv.raw.clone(),
                            RespTab::Scripts => reports_text(&it.reports),
                        });
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{} · {}", fmt_ms(rv.resp.elapsed), crate::fmt_size(rv.resp.body.len()))).color(weak))
                        .on_hover_text(if rv.resp.url == rv.sent_url { rv.sent_url.clone() } else { format!("{}\n→ {}", rv.sent_url, rv.resp.url) });
                    ui.add_space(4.0);
                    widgets::status_chip(ui, rv.resp.status, &rv.resp.reason);
                }
            });
        });
        if let Some(c) = copy {
            ctx.copy_text(c);
            self.toast = Some((tr!("toast.copied"), std::time::Instant::now()));
        }
        ui.add_space(4.0);
        // opened from the history: say whose answer this is
        if let Some(f) = &it.from_history {
            let c = w11ui::tokens::colors(ui.visuals());
            w11ui::tokens::infobar_frame(ui.visuals(), c.accent, true).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(w11ui::tokens::ICON_MD, w11ui::tokens::ICON_MD), Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Clock, c.accent);
                    ui.label(RichText::new(tr!("hist.title", t = history::when(f.time))).strong());
                    ui.label(RichText::new(f.note.clone().unwrap_or_else(|| tr!("hist.hint"))).color(c.text_secondary));
                });
            });
            ui.add_space(6.0);
        }
        if it.resp_tab == RespTab::Scripts && !it.reports.is_empty() {
            reports_ui(ui, &it.reports);
            return;
        }
        if let Some(e) = &it.error {
            let cancelled = *e == tr!("resp.cancelled");
            egui::Frame::new()
                .fill(if cancelled { ui.visuals().faint_bg_color } else { ui.visuals().error_fg_color.gamma_multiply(0.12) })
                .corner_radius(6.0)
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let c = if cancelled { ui.visuals().text_color() } else { ui.visuals().error_fg_color };
                    ui.label(RichText::new(e).color(c));
                });
            ui.add_space(6.0);
        }
        let Some(rv) = &mut it.resp else {
            if it.error.is_none() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                    widgets::paint_send(ui.painter(), r, weak);
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr!("resp.empty")).color(weak));
                });
            }
            return;
        };
        let font = mono(13.0);
        match it.resp_tab {
            RespTab::Body => {
                if let Some(j) = &mut rv.json {
                    match j.ui(ui, font) {
                        Some(json_view::Action::CopyValue(ptr)) => {
                            if let Some(t) = j.value_text(&ptr) {
                                ctx.copy_text(t);
                            }
                        }
                        Some(json_view::Action::CopyPath(ptr)) => ctx.copy_text(json_view::pointer_to_path(&ptr, j.value())),
                        _ => {}
                    }
                } else if rv.resp.body.is_empty() {
                    ui.label(RichText::new(tr!("resp.no_body")).color(weak));
                } else {
                    read_only_text(ui, "body_text", &rv.text, font);
                }
            }
            RespTab::Headers => {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    egui::Grid::new("resp_headers").num_columns(2).striped(true).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                        for (k, v) in &rv.resp.headers {
                            ui.label(RichText::new(k).font(mono(12.5)).color(widgets::var_colors(dark).0));
                            ui.add(egui::Label::new(RichText::new(v).font(mono(12.5))).wrap());
                            ui.end_row();
                        }
                    });
                });
            }
            RespTab::Raw => read_only_text(ui, "raw_text", &rv.raw, font),
            RespTab::Scripts => {}
        }
    }
}

fn status_color(s: u16, dark: bool) -> Color32 {
    match (s, dark) {
        (200..=299, true) => Color32::from_rgb(0x6c, 0xcb, 0x5f),
        (200..=299, false) => Color32::from_rgb(0x0f, 0x7b, 0x0f),
        (300..=399, true) => Color32::from_rgb(0x6c, 0xb6, 0xff),
        (300..=399, false) => Color32::from_rgb(0x00, 0x5f, 0xb8),
        (400..=499, true) => Color32::from_rgb(0xf2, 0xa6, 0x3b),
        (400..=499, false) => Color32::from_rgb(0x9a, 0x4f, 0x00),
        (_, true) => Color32::from_rgb(0xf8, 0x71, 0x71),
        (_, false) => Color32::from_rgb(0xc4, 0x2b, 0x1c),
    }
}

fn fmt_ms(d: Duration) -> String {
    let ms = d.as_secs_f64() * 1000.0;
    if ms < 1000.0 { format!("{ms:.0} ms") } else { format!("{:.2} s", ms / 1000.0) }
}

/// What a tab shows next to its name.
#[derive(Clone, Copy, PartialEq)]
enum Badge {
    None,
    /// Something is set (auth, body, scripts).
    Dot,
    Count(usize),
    /// Tests: passed of total.
    Tests(usize, usize),
    Warn,
}

fn count_badge(n: usize) -> Badge {
    if n == 0 { Badge::None } else { Badge::Count(n) }
}

/// Text tabs with an accent underline on the selected one, and a small badge.
fn tab_strip<T: Copy + PartialEq>(ui: &mut Ui, tabs: &[(T, String, Badge)], cur: T) -> Option<T> {
    let mut pick = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (t, label, badge) in tabs {
            let on = *t == cur;
            let v = ui.visuals().clone();
            let accent = w11ui::style::accent(&v);
            let color = if on { v.strong_text_color() } else { v.weak_text_color() };
            let g = ui.painter().layout_no_wrap(label.clone(), FontId::proportional(w11ui::tokens::TEXT_BODY), color);
            let dark = v.dark_mode;
            let (btext, bfill, bcol) = match *badge {
                Badge::None => (String::new(), Color32::TRANSPARENT, color),
                Badge::Dot => (String::new(), accent, accent),
                Badge::Count(n) => (n.to_string(), accent.gamma_multiply(if on { 0.28 } else { 0.16 }), if on { v.strong_text_color() } else { v.text_color() }),
                Badge::Tests(ok, n) => {
                    let c = if ok == n { status_color(200, dark) } else { status_color(500, dark) };
                    (format!("{ok}/{n}"), c.gamma_multiply(0.18), c)
                }
                Badge::Warn => ("!".into(), status_color(500, dark).gamma_multiply(0.2), status_color(500, dark)),
            };
            let bg = (!btext.is_empty()).then(|| ui.painter().layout_no_wrap(btext, FontId::proportional(11.5), bcol));
            let extra = match (&bg, badge) {
                (Some(b), _) => b.size().x + 14.0,
                (None, Badge::Dot) => 10.0,
                _ => 0.0,
            };
            let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 18.0 + extra, 30.0), Sense::click());
            if resp.hovered() && !on {
                ui.painter().rect_filled(r.shrink2(vec2(0.0, 2.0)), w11ui::tokens::RADIUS_MD, w11ui::tokens::colors(&v).subtle_hover);
            }
            let tx = r.min.x + 9.0;
            let ty = r.center().y - g.size().y / 2.0 - 1.0;
            let gw = g.size().x;
            ui.painter().galley(pos2(tx, ty), g, color);
            match (bg, badge) {
                (Some(b), _) => {
                    let br = Rect::from_min_size(pos2(tx + gw + 6.0, r.center().y - 8.5), vec2(b.size().x + 9.0, 16.0));
                    ui.painter().rect_filled(br, 8.0, bfill);
                    ui.painter().galley(br.center() - b.size() / 2.0, b, bcol);
                }
                (None, Badge::Dot) => {
                    ui.painter().circle_filled(pos2(tx + gw + 6.0, r.center().y - 5.0), 3.0, bfill);
                }
                _ => {}
            }
            if on {
                ui.painter().hline((r.min.x + 8.0)..=(r.max.x - 8.0), r.max.y - 1.5, Stroke::new(2.5, accent));
            }
            if resp.clicked() {
                pick = Some(*t);
            }
        }
    });
    pick
}

fn group_header(ui: &mut Ui, label: &str, group: Option<&String>, folded: bool, act: &mut Option<RowAct>) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), if group.is_some() { Sense::click() } else { Sense::hover() });
    let v = ui.visuals();
    if resp.hovered() && group.is_some() {
        ui.painter().rect_filled(w11ui::tokens::row_fill_rect(rect), w11ui::tokens::RADIUS_MD, w11ui::tokens::colors(v).subtle_hover);
    }
    let mut x = rect.min.x + 6.0;
    if group.is_some() {
        let ir = Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(10.0, 10.0));
        icons::paint(ui.painter(), ir, if folded { Icon::ChevronRight } else { Icon::ChevronDown }, v.weak_text_color());
        x += 18.0;
    }
    ui.painter().text(pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(13.5), v.weak_text_color());
    if let Some(g) = group {
        if resp.clicked() {
            *act = Some(RowAct::Fold(g.clone()));
        }
        resp.context_menu(|ui| {
            ctxmenu::begin(ui);
            if ctxmenu::item(ui, Some(Icon::Plus), &tr!("side.new_in_group"), "", true).clicked() {
                *act = Some(RowAct::NewIn(g.clone()));
                ui.close();
            }
        });
    }
}

fn request_row(ui: &mut Ui, p: &crate::project::Project, i: usize, act: &mut Option<RowAct>) {
    let it = &p.items[i];
    let selected = p.selected.as_ref() == Some(&it.sel);
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, w11ui::tokens::ROW_H), Sense::click());
    let v = ui.visuals();
    // navigation list: selected = subtle_selected + the 3 × 16 pill, hover subtle_hover; the fill
    // keeps 4 from the pane's edges
    if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, selected) {
        ui.painter().rect_filled(w11ui::tokens::row_fill_rect(rect), w11ui::tokens::RADIUS_MD, f);
    }
    if selected {
        w11ui::tokens::paint_selection_pill(ui, w11ui::tokens::row_fill_rect(rect));
    }
    let accent = w11ui::tokens::colors(v).accent;
    let indent = if it.group().is_empty() && !it.is_draft() { 0.0 } else { 6.0 };
    let label_x = rect.min.x + 14.0 + indent;
    if it.broken.is_some() {
        ui.painter().text(pos2(label_x, rect.center().y), egui::Align2::LEFT_CENTER, "⚠", FontId::proportional(13.0), v.warn_fg_color);
    } else {
        widgets::method_label(ui, Rect::from_min_size(pos2(label_x, rect.min.y), vec2(52.0, rect.height())), &it.req.method);
    }
    let mut name = it.req.label();
    if name.is_empty() {
        name = tr!("req.untitled");
    }
    if it.modified() {
        name.push_str(" •");
    }
    let tc = if it.missing { v.weak_text_color() } else if selected { v.strong_text_color() } else { v.text_color() };
    let tx = label_x + 52.0;
    let g = ui.painter().layout(name, FontId::proportional(14.0), tc, (rect.max.x - tx - 6.0).max(20.0));
    let g = if g.rows.len() > 1 {
        // one line only: cut with an ellipsis
        let mut job = egui::text::LayoutJob::simple_singleline(it.req.label(), FontId::proportional(14.0), tc);
        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.max.x - tx - 6.0).max(20.0));
        ui.fonts_mut(|f| f.layout_job(job))
    } else {
        g
    };
    ui.painter().galley(pos2(tx, rect.center().y - g.size().y / 2.0), g, tc);
    if it.job.is_some() {
        let c = pos2(rect.max.x - 12.0, rect.center().y);
        let t = ui.input(|i| i.time) as f32;
        ui.painter().circle_stroke(c, 5.0, Stroke::new(1.5, accent.gamma_multiply(0.35)));
        let a = t * 6.0;
        ui.painter().line_segment([c, c + vec2(a.cos(), a.sin()) * 5.0], Stroke::new(1.5, accent));
    }
    let tip = match (&it.broken, it.rel()) {
        (Some(e), Some(r)) => format!("{r}\n{e}"),
        (_, Some(r)) => format!("{} {}\n{r}", it.req.method, it.req.url),
        _ => format!("{} {}", it.req.method, it.req.url),
    };
    let resp = resp.on_hover_text(tip);
    if resp.clicked() {
        *act = Some(RowAct::Select(it.sel.clone()));
    }
    let sel = it.sel.clone();
    let file = it.rel().is_some();
    resp.context_menu(|ui| {
        ctxmenu::begin(ui);
        let mut pick = |a: RowAct, ui: &mut Ui| {
            *act = Some(a);
            ui.close();
        };
        if ctxmenu::row(ui, Some(&|ui: &Ui, r: Rect, c: Color32| widgets::paint_send(ui.painter(), r, c)), &tr!("act.send"), "Ctrl+Enter", true, false, false).clicked() {
            pick(RowAct::Send(sel.clone()), ui);
        }
        if ctxmenu::item(ui, Some(Icon::Copy), &tr!("act.copy_curl"), "", true).clicked() {
            pick(RowAct::CopyCurl(sel.clone()), ui);
        }
        ctxmenu::separator(ui);
        if ctxmenu::item(ui, Some(Icon::Rename), &tr!("act.rename"), "F2", true).clicked() {
            pick(RowAct::Rename(sel.clone()), ui);
        }
        if ctxmenu::item(ui, Some(Icon::NewTab), &tr!("act.duplicate"), "Ctrl+D", true).clicked() {
            pick(RowAct::Duplicate(sel.clone()), ui);
        }
        if file && ctxmenu::item(ui, Some(Icon::Folder), &tr!("act.show_file"), "", true).clicked() {
            pick(RowAct::Show(sel.clone()), ui);
        }
        ctxmenu::separator(ui);
        if ctxmenu::item(ui, Some(Icon::Delete), &tr!("act.delete"), "", true).clicked() {
            pick(RowAct::Delete(sel.clone()), ui);
        }
    });
}

/// Rows in list order (for the arrow keys in the search box).
fn visible_rows(p: &crate::project::Project, history: bool) -> Vec<Sel> {
    if history {
        return vec![];
    }
    let q = model::fold(p.search.trim());
    let ok = |it: &crate::project::Item| q.is_empty() || model::fold(&it.req.label()).contains(&q) || model::fold(&it.req.url).contains(&q);
    let mut out: Vec<Sel> = p.items.iter().filter(|i| i.is_draft() && ok(i)).map(|i| i.sel.clone()).collect();
    for g in &p.groups {
        if q.is_empty() && p.folded.contains(g) {
            continue;
        }
        out.extend(p.items.iter().filter(|i| !i.is_draft() && i.group() == g && ok(i)).map(|i| i.sel.clone()));
    }
    out.extend(p.items.iter().filter(|i| !i.is_draft() && i.group().is_empty() && ok(i)).map(|i| i.sel.clone()));
    out
}

fn auth_ui(ui: &mut Ui, key: &str, auth: &mut Auth, vars: &crate::vars::Vars) {
    let kinds = [(0, tr!("auth.none")), (1, tr!("auth.bearer")), (2, tr!("auth.basic"))];
    let cur = match auth {
        Auth::None => 0,
        Auth::Bearer { .. } => 1,
        Auth::Basic { .. } => 2,
    };
    ui.horizontal(|ui| {
        ui.label(tr!("auth.type"));
        egui::ComboBox::from_id_salt(("auth", key))
            .selected_text(kinds[cur].1.clone())
            .width(180.0)
            .show_ui(ui, |ui| {
                for (k, l) in &kinds {
                    if w11ui::check::option(ui, *k == cur, l).clicked() && *k != cur {
                        *auth = match k {
                            1 => Auth::Bearer { token: "{{token}}".into() },
                            2 => Auth::Basic { username: String::new(), password: String::new() },
                            _ => Auth::None,
                        };
                    }
                }
            });
    });
    ui.add_space(10.0);
    let weak = w11ui::tokens::colors(ui.visuals()).text_secondary;
    match auth {
        Auth::None => {
            ui.label(RichText::new(tr!("auth.none_hint")).color(weak));
        }
        Auth::Bearer { token } => {
            ui.label(tr!("auth.token"));
            widgets::var_field(ui, egui::Id::unique(("token", key)), token, "{{token}}", vars, ui.available_width(), true);
            ui.add_space(6.0);
            ui.label(RichText::new(tr!("auth.bearer_hint")).size(w11ui::tokens::TEXT_SMALL).color(weak));
        }
        Auth::Basic { username, password } => {
            egui::Grid::new(("basic", key)).num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| {
                ui.label(tr!("auth.username"));
                widgets::var_field(ui, egui::Id::unique(("user", key)), username, "", vars, 280.0, true);
                ui.end_row();
                ui.label(tr!("auth.password"));
                widgets::var_field(ui, egui::Id::unique(("pass", key)), password, "", vars, 280.0, true);
                ui.end_row();
            });
        }
    }
}

fn body_ui(ui: &mut Ui, key: &str, body: &mut model::Body, vars: &crate::vars::Vars) {
    let kinds = [
        (BodyKind::None, tr!("body.none")),
        (BodyKind::Json, "JSON".to_string()),
        (BodyKind::Text, tr!("body.text")),
        (BodyKind::Form, tr!("body.form")),
    ];
    ui.horizontal(|ui| {
        for (k, l) in &kinds {
            if ui.radio(body.kind == *k, l.as_str()).clicked() {
                body.kind = *k;
            }
            ui.add_space(6.0);
        }
        if body.kind == BodyKind::Json {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                // valid JSON once the variables are replaced by something harmless
                let probe = {
                    let mut m = vec![];
                    let filler: crate::vars::Vars = crate::vars::spans(&body.text).into_iter().map(|(_, n)| (n, "0".into())).collect();
                    crate::vars::apply(&body.text, &filler, &mut m)
                };
                let check = serde_json::from_str::<serde_json::Value>(&probe);
                let ok_fmt = serde_json::from_str::<serde_json::Value>(&body.text).ok();
                if ui.add_enabled(ok_fmt.is_some(), w11ui::button::standard(tr!("body.format"))).on_hover_text(tr!("body.format_tip")).clicked() {
                    if let Some(v) = ok_fmt {
                        body.text = serde_json::to_string_pretty(&v).unwrap_or_default();
                    }
                }
                match check {
                    _ if body.text.trim().is_empty() => {}
                    Ok(_) => {
                        ui.label(RichText::new(tr!("body.valid")).size(w11ui::tokens::TEXT_SMALL).color(status_color(200, ui.visuals().dark_mode)));
                    }
                    Err(e) => {
                        ui.label(RichText::new(tr!("body.invalid", l = e.line(), c = e.column())).size(w11ui::tokens::TEXT_SMALL).color(ui.visuals().error_fg_color))
                            .on_hover_text(e.to_string());
                    }
                }
            });
        }
    });
    ui.add_space(6.0);
    match body.kind {
        BodyKind::None => {
            ui.label(RichText::new(tr!("body.none_hint")).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
        }
        BodyKind::Form => {
            widgets::kv_table(ui, &format!("f{key}"), &mut body.form, vars, &tr!("kv.field"), &tr!("kv.value_hint"));
        }
        BodyKind::Json | BodyKind::Text => {
            let dark = ui.visuals().dark_mode;
            let json = body.kind == BodyKind::Json;
            let base = ui.visuals().text_color();
            let known = vars.clone();
            let mut layouter = move |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                let (ok, _) = widgets::var_colors(dark);
                let mut job = if json {
                    json_view::highlight_json(buf.as_str(), mono(13.0), dark, ok)
                } else {
                    widgets::var_job(buf.as_str(), mono(13.0), base, &known, dark, wrap)
                };
                job.wrap.max_width = wrap;
                ui.fonts_mut(|f| f.layout_job(job))
            };
            let h = ui.available_height().max(EDITOR_MIN_H);
            let out = egui::ScrollArea::vertical()
                .id_salt(("body_scroll", key))
                .max_height(h)
                .auto_shrink(false)
                .show(ui, |ui| {
                    TextEdit::multiline(&mut body.text)
                        .id(egui::Id::unique(("body", key)))
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .min_size(vec2(0.0, h))
                        .lock_focus(true)
                        .hint_text(if json { "{\n  \"name\": \"{{name}}\"\n}" } else { "" })
                        .layouter(&mut layouter)
                        .show(ui)
                })
                .inner;
            let s = body.text.clone();
            widgets::ime(ui, &out, &s, true);
        }
    }
}

fn read_only_text(ui: &mut Ui, id: &str, text: &str, font: FontId) {
    egui::ScrollArea::both().id_salt(id).auto_shrink(false).show(ui, |ui| {
        let mut t: &str = text;
        ui.add(TextEdit::multiline(&mut t).font(font).desired_width(f32::INFINITY).frame(egui::Frame::NONE));
    });
}

fn entry_icon(a: Action) -> Option<Icon> {
    Some(match a {
        Action::OpenFolder => Icon::Folder,
        Action::NewRequest => Icon::Plus,
        Action::CopyCurl => Icon::Copy,
        Action::ImportCurl => Icon::Paste,
        Action::Rescan => Icon::Refresh,
        Action::CloseProject => Icon::Close,
        Action::Delete => Icon::Delete,
        Action::Rename => Icon::Rename,
        Action::Search => Icon::Search,
        Action::About => Icon::Info,
        Action::ShowFolder => Icon::Folder,
        _ => return None,
    })
}

fn entries_ui(ui: &mut Ui, entries: &[Entry], out: &mut Vec<Action>) {
    for e in entries {
        match e {
            Entry::Sep => ctxmenu::separator(ui),
            Entry::Sub { label, children } => {
                ctxmenu::submenu(ui, None, label, |ui| entries_ui(ui, children, out));
            }
            Entry::Item { label, action, keys, enabled, check, .. } => {
                let icon = match check {
                    Some(true) => Some(Icon::Check),
                    Some(false) => None,
                    None => entry_icon(*action),
                };
                if ctxmenu::item(ui, icon, label, &menu::keys_text(keys), *enabled).clicked() {
                    out.push(*action);
                    ui.close();
                }
            }
        }
    }
}


fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

fn scripts_tab_label(reports: &[crate::script::Report]) -> (String, Badge) {
    let tests: Vec<&crate::script::Test> = reports.iter().flat_map(|r| r.tests.iter()).collect();
    let failed = reports.iter().any(|r| r.error.is_some());
    if failed {
        (if tests.is_empty() { tr!("resp.console") } else { tr!("resp.tests") }, Badge::Warn)
    } else if !tests.is_empty() {
        (tr!("resp.tests"), Badge::Tests(tests.iter().filter(|t| t.ok).count(), tests.len()))
    } else {
        (tr!("resp.console"), count_badge(reports.iter().map(|r| r.logs.len()).sum()))
    }
}

fn phase_name(p: crate::script::Phase) -> String {
    match p {
        crate::script::Phase::Pre => tr!("script.pre"),
        crate::script::Phase::Post => tr!("script.post"),
    }
}

fn reports_text(reports: &[crate::script::Report]) -> String {
    let mut out = vec![];
    for r in reports {
        out.push(format!("# {}", phase_name(r.phase)));
        if let Some(e) = &r.error {
            out.push(format!("error: {e}"));
        }
        for t in &r.tests {
            out.push(format!("{} {}{}", if t.ok { "✓" } else { "✗" }, t.name, t.error.as_ref().map(|e| format!(" — {e}")).unwrap_or_default()));
        }
        for (l, t) in &r.logs {
            out.push(format!("[{l}] {t}"));
        }
    }
    out.join("\n")
}

fn reports_ui(ui: &mut Ui, reports: &[crate::script::Report]) {
    let dark = ui.visuals().dark_mode;
    let green = status_color(200, dark);
    let red = status_color(500, dark);
    let warn = ui.visuals().warn_fg_color;
    let weak = w11ui::tokens::colors(ui.visuals()).text_secondary;
    egui::ScrollArea::vertical().id_salt("reports").auto_shrink(false).show(ui, |ui| {
        for r in reports {
            ui.horizontal(|ui| {
                ui.label(RichText::new(phase_name(r.phase)).strong());
                ui.label(RichText::new(fmt_ms(r.elapsed)).size(w11ui::tokens::TEXT_SMALL).color(weak));
                if r.phase == crate::script::Phase::Pre && r.error.is_some() {
                    ui.label(RichText::new(tr!("script.not_sent")).size(w11ui::tokens::TEXT_SMALL).color(red));
                }
                if !r.set.is_empty() {
                    let names: Vec<String> = r.set.iter().map(|(k, v)| if v.is_some() { k.clone() } else { format!("−{k}") }).collect();
                    ui.label(RichText::new(tr!("script.vars_set", v = names.join(", "))).size(w11ui::tokens::TEXT_SMALL).color(weak));
                }
            });
            ui.add_space(2.0);
            if let Some(e) = &r.error {
                egui::Frame::new().fill(red.gamma_multiply(0.14)).corner_radius(6.0).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(e).font(mono(12.5)).color(red));
                });
            }
            for t in &r.tests {
                ui.horizontal(|ui| {
                    let (mark, c) = if t.ok { ("✓", green) } else { ("✗", red) };
                    ui.label(RichText::new(mark).strong().color(c));
                    ui.label(&t.name);
                    if let Some(e) = &t.error {
                        ui.label(RichText::new(e).size(w11ui::tokens::TEXT_SMALL).color(weak));
                    }
                });
            }
            for (lvl, text) in &r.logs {
                let c = match lvl.as_str() {
                    "warn" => warn,
                    "error" => red,
                    _ => ui.visuals().text_color(),
                };
                ui.add(egui::Label::new(RichText::new(text).font(mono(12.5)).color(c)).wrap());
            }
            if r.error.is_none() && r.tests.is_empty() && r.logs.is_empty() {
                ui.label(RichText::new(tr!("script.no_output")).size(w11ui::tokens::TEXT_SMALL).color(weak));
            }
            ui.add_space(10.0);
        }
    });
}

/// Ready-made lines for the scripts: (label, code).
fn snippets(post: bool) -> Vec<(String, &'static str)> {
    if post {
        vec![
            (tr!("snippet.status"), "pm.test(\"Status 200\", () => pm.response.to.have.status(200));\n"),
            (tr!("snippet.save_token"), "const body = pm.response.json();\npm.environment.set(\"token\", body.token);\n"),
            (tr!("snippet.time"), "pm.test(\"Under 500 ms\", () => pm.expect(pm.response.responseTime).to.be.below(500));\n"),
            (tr!("snippet.field"), "pm.test(\"Has id\", () => pm.expect(pm.response.json()).to.have.property(\"id\"));\n"),
            (tr!("snippet.log"), "console.log(pm.response.code, pm.response.json());\n"),
        ]
    } else {
        vec![
            (tr!("snippet.set_var"), "pm.environment.set(\"requestId\", Date.now());\n"),
            (tr!("snippet.header"), "pm.request.headers.upsert({ key: \"X-Request-Id\", value: pm.environment.get(\"requestId\") });\n"),
            (tr!("snippet.log"), "console.log(pm.request.method, pm.request.url);\n"),
        ]
    }
}

fn scripts_ui(ui: &mut Ui, key: &str, s: &mut model::Scripts, post: &mut bool) {
    ui.horizontal(|ui| {
        for (val, label, has) in [(false, tr!("script.pre"), !s.pre.trim().is_empty()), (true, tr!("script.post"), !s.post.trim().is_empty())] {
            let text = if has { format!("{label} •") } else { label };
            if w11ui::check::option(ui, *post == val, text).clicked() {
                *post = val;
            }
        }
        ui.separator();
        ui.label(RichText::new(tr!("script.insert")).size(w11ui::tokens::TEXT_SMALL).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
        let code = if *post { &mut s.post } else { &mut s.pre };
        for (label, snippet) in snippets(*post) {
            if ui.small_button(label).clicked() {
                if !code.is_empty() && !code.ends_with('\n') {
                    code.push('\n');
                }
                code.push_str(snippet);
            }
        }
    });
    ui.add_space(6.0);
    let dark = ui.visuals().dark_mode;
    let code = if *post { &mut s.post } else { &mut s.pre };
    let mut layouter = move |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
        let mut job = widgets::highlight_js(buf.as_str(), mono(13.0), dark);
        job.wrap.max_width = wrap;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let hint = if *post { tr!("script.post_hint") } else { tr!("script.pre_hint") };
    // the help line sits at the bottom (however many lines it wraps to); the editor takes
    // exactly what is left above it, so it stretches with the divider and never pushes it
    let help = RichText::new(tr!("script.help")).size(w11ui::tokens::TEXT_SMALL).color(w11ui::tokens::colors(ui.visuals()).text_secondary);
    ui.with_layout(egui::Layout::bottom_up(Align::Min), |ui| {
        ui.add(egui::Label::new(help).wrap());
        ui.add_space(w11ui::tokens::SPACE_4);
        ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
            let h = (ui.available_height() - ui.spacing().item_spacing.y).max(EDITOR_MIN_H);
            let out = egui::ScrollArea::vertical()
                .id_salt(("script_scroll", key, *post))
                .max_height(h)
                .auto_shrink(false)
                .show(ui, |ui| {
                    TextEdit::multiline(code)
                        .id(egui::Id::unique(("script", key, *post)))
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .min_size(vec2(0.0, h))
                        .lock_focus(true)
                        .hint_text(hint)
                        .layouter(&mut layouter)
                        .show(ui)
                })
                .inner;
            let t = code.clone();
            widgets::ime(ui, &out, &t, true);
        });
    });
}
