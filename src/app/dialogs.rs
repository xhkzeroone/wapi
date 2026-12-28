//! Dialogs, each a real window with the system frame.

use egui::{Align, RichText, TextEdit, Ui, vec2};

use super::App;
use crate::model::Env;
use crate::session::Sel;
use crate::widgets;

pub enum Dialog {
    /// A project with unsaved requests is being closed.
    Unsaved { project: String },
    /// Name and group of a draft being saved.
    SaveDraft { project: String, sel: Sel, name: String, group: String, focus: bool },
    ImportCurl { text: String, error: Option<String> },
    /// `orig` empty: a new environment.
    EditEnv { project: String, orig: String, env: Env, error: Option<String> },
    Delete { project: String, sel: Sel, name: String },
}

/// Buttons at the bottom right, 16 from the content, 8 apart, each at least 96 wide (Dialog
/// rule): `labels[0]` (Cancel) at the right edge, the last one, the main button, leftmost.
/// Returns the index clicked.
fn buttons(ui: &mut Ui, labels: &[String], enter_default: bool) -> Option<usize> {
    buttons_ex(ui, labels, enter_default, false)
}

/// [`buttons`]; `danger`: the main button deletes for good (red).
fn buttons_ex(ui: &mut Ui, labels: &[String], enter_default: bool, danger: bool) -> Option<usize> {
    use w11ui::tokens as tk;
    let mut hit = None;
    let w = ui.available_width();
    ui.with_layout(egui::Layout::bottom_up(Align::Max), |ui| {
        ui.allocate_ui_with_layout(vec2(w, tk::CONTROL_H), egui::Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = tk::SPACE_8;
            let n = labels.len();
            for (i, l) in labels.iter().enumerate() {
                let b = if i + 1 < n {
                    w11ui::button::standard(l.as_str())
                } else if danger {
                    w11ui::button::danger(l.as_str())
                } else {
                    w11ui::button::accent(l.as_str())
                };
                if ui.add(b.dialog()).clicked() {
                    hit = Some(i);
                }
            }
            if enter_default && hit.is_none() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
                hit = Some(n - 1);
            }
        });
    });
    hit
}

impl App {
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        if self.about {
            let open = w11ui::chrome::dialog_window(ctx, "about", &tr!("about.title"), [420.0, 300.0], |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(10.0);
                    ui.add(egui::Image::new(egui::include_image!("../../assets/wapi.svg")).fit_to_exact_size(vec2(72.0, 72.0)));
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr!("app.name")).size(w11ui::tokens::TEXT_TITLE).strong());
                    ui.label(tr!("about.version", v = env!("CARGO_PKG_VERSION")));
                    ui.add_space(6.0);
                    ui.label(tr!("about.desc"));
                    ui.add_space(6.0);
                    ui.hyperlink_to("github.com/xhkzeroone/wapi", env!("CARGO_PKG_REPOSITORY"));
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr!("about.license")).size(w11ui::tokens::TEXT_CAPTION).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
                });
            });
            if !open {
                self.about = false;
            }
        }
        if let Some(e) = self.error.clone() {
            let mut ok = false;
            let open = w11ui::chrome::dialog_window(ctx, "error", &tr!("app.name"), [460.0, 170.0], |ui| {
                ui.add(egui::Label::new(&e).wrap());
                if buttons(ui, &[tr!("dlg.ok")], true).is_some() {
                    ok = true;
                }
            });
            if ok || !open {
                self.error = None;
            }
        }
        let Some(mut d) = self.dialog.take() else { return };
        let keep = self.dialog_ui(ctx, &mut d);
        if keep && self.dialog.is_none() {
            self.dialog = Some(d);
        }
    }

    /// Draw one dialog; false when it is done.
    fn dialog_ui(&mut self, ctx: &egui::Context, d: &mut Dialog) -> bool {
        let pidx = |app: &App, id: &str| app.projects.iter().position(|p| p.id == id);
        match d {
            Dialog::Unsaved { project } => {
                let Some(i) = pidx(self, project) else { return false };
                let names: Vec<String> = self.projects[i].items.iter().filter(|x| x.modified()).map(|x| x.req.label()).collect();
                let pname = self.projects[i].name.clone();
                let mut answer = None;
                let h = 170.0 + 18.0 * names.len().min(6) as f32;
                let open = w11ui::chrome::dialog_window(ctx, "unsaved", &tr!("app.name"), [460.0, h], |ui| {
                    ui.label(RichText::new(tr!("unsaved.title", p = pname)).size(w11ui::tokens::TEXT_SUBTITLE).strong());
                    ui.add_space(w11ui::tokens::SPACE_4);
                    for n in names.iter().take(6) {
                        ui.label(format!("• {n}"));
                    }
                    if names.len() > 6 {
                        ui.label("…");
                    }
                    answer = buttons(ui, &[tr!("dlg.cancel"), tr!("unsaved.dont_save"), tr!("unsaved.save")], true);
                });
                match (open, answer) {
                    (false, _) | (_, Some(0)) => false,
                    (_, Some(1)) => {
                        self.close_project(i, true);
                        false
                    }
                    (_, Some(_)) => {
                        if self.save_all(i) {
                            self.close_project(i, true);
                        }
                        false
                    }
                    _ => true,
                }
            }
            Dialog::SaveDraft { project, sel, name, group, focus } => {
                let Some(i) = pidx(self, project) else { return false };
                let groups = self.projects[i].groups.clone();
                let mut answer = None;
                let first = std::mem::take(focus);
                let open = w11ui::chrome::dialog_window(ctx, "save_draft", &tr!("save.title"), [460.0, 230.0], |ui| {
                    egui::Grid::new("save_grid").num_columns(2).spacing(vec2(w11ui::tokens::SPACE_12, w11ui::tokens::SPACE_8)).show(ui, |ui| {
                        ui.label(tr!("save.name"));
                        let o = TextEdit::singleline(name).desired_width(300.0).show(ui);
                        let s = name.clone();
                        widgets::ime(ui, &o, &s, false);
                        if first {
                            o.response.request_focus();
                        }
                        ui.end_row();
                        ui.label(tr!("save.group"));
                        ui.horizontal(|ui| {
                            let o = TextEdit::singleline(group).hint_text(tr!("save.group_hint")).desired_width(262.0).show(ui);
                            let s = group.clone();
                            widgets::ime(ui, &o, &s, false);
                            ui.menu_button("▾", |ui| {
                                w11ui::ctxmenu::begin(ui);
                                if w11ui::ctxmenu::item(ui, None, &tr!("save.top_level"), "", true).clicked() {
                                    group.clear();
                                    ui.close();
                                }
                                for g in &groups {
                                    if w11ui::ctxmenu::item(ui, None, g, "", true).clicked() {
                                        *group = g.clone();
                                        ui.close();
                                    }
                                }
                            });
                        });
                        ui.end_row();
                    });
                    ui.add_space(w11ui::tokens::SPACE_8);
                    let file = crate::model::free_rel(&self.projects[i].root, group.trim().trim_matches('/'), name);
                    ui.label(RichText::new(tr!("save.file", f = file)).size(w11ui::tokens::TEXT_SMALL).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
                    answer = buttons(ui, &[tr!("dlg.cancel"), tr!("act.save")], true);
                });
                match (open, answer) {
                    (false, _) | (_, Some(0)) => false,
                    (_, Some(_)) => {
                        let (n, g, s) = (name.clone(), group.clone(), sel.clone());
                        match self.projects[i].save_draft(&s, &n, &g) {
                            Ok(_) => {
                                if let Sel::Draft(id) = &s {
                                    self.draft_groups.remove(id);
                                }
                                self.session_dirty = true;
                                false
                            }
                            Err(e) => {
                                self.error = Some(tr!("err.save", e = e));
                                true
                            }
                        }
                    }
                    _ => true,
                }
            }
            Dialog::ImportCurl { text, error } => {
                let mut answer = None;
                let open = w11ui::chrome::dialog_window(ctx, "import_curl", &tr!("curl.title"), [620.0, 360.0], |ui| {
                    ui.label(tr!("curl.hint"));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        let o = TextEdit::multiline(text)
                            .code_editor()
                            .desired_rows(9)
                            .desired_width(f32::INFINITY)
                            .hint_text("curl -X POST 'http://127.0.0.1:8080/orders' -H 'Content-Type: application/json' -d '{…}'")
                            .show(ui);
                        if text.is_empty() && !o.response.has_focus() {
                            o.response.request_focus();
                        }
                    });
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(ui.visuals().error_fg_color));
                    }
                    answer = buttons(ui, &[tr!("dlg.cancel"), tr!("curl.import")], false);
                    if ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command) {
                        answer = Some(1);
                    }
                });
                match (open, answer) {
                    (false, _) | (_, Some(0)) => false,
                    (_, Some(_)) => {
                        let t = text.clone();
                        match self.import_curl(&t, false) {
                            Ok(()) => false,
                            Err(e) => {
                                *error = Some(tr!("err.curl", e = e));
                                true
                            }
                        }
                    }
                    _ => true,
                }
            }
            Dialog::EditEnv { project, orig, env, error } => {
                let Some(i) = pidx(self, project) else { return false };
                let mut answer = None;
                let title = if orig.is_empty() { tr!("env.new_title") } else { tr!("env.edit_title", n = orig.clone()) };
                let file_hint = format!("env/{}.json", env.name.trim());
                let open = w11ui::chrome::dialog_window(ctx, "edit_env", &title, [620.0, 440.0], |ui| {
                    ui.horizontal(|ui| {
                        ui.label(tr!("env.name"));
                        let o = TextEdit::singleline(&mut env.name).desired_width(200.0).show(ui);
                        let s = env.name.clone();
                        widgets::ime(ui, &o, &s, false);
                        ui.label(RichText::new(&file_hint).size(w11ui::tokens::TEXT_SMALL).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().max_height(270.0).auto_shrink(false).show(ui, |ui| {
                        let known = env.map();
                        widgets::kv_table(ui, "env_vars", &mut env.vars, &known, &tr!("env.var"), &tr!("kv.value_hint"));
                    });
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(ui.visuals().error_fg_color));
                    }
                    ui.label(RichText::new(tr!("env.hint")).size(w11ui::tokens::TEXT_SMALL).color(w11ui::tokens::colors(ui.visuals()).text_secondary));
                    answer = buttons(ui, &[tr!("dlg.cancel"), tr!("act.save")], false);
                });
                match (open, answer) {
                    (false, _) | (_, Some(0)) => false,
                    (_, Some(_)) => {
                        let p = &mut self.projects[i];
                        let newname = env.name.trim().to_string();
                        if !orig.is_empty() && *orig != newname && p.envs.iter().any(|e| e.name == newname) {
                            *error = Some(tr!("err.env_exists", n = newname));
                            return true;
                        }
                        if orig.is_empty() && p.envs.iter().any(|e| e.name == newname) {
                            *error = Some(tr!("err.env_exists", n = newname));
                            return true;
                        }
                        match p.save_env(env) {
                            Ok(()) => {
                                if !orig.is_empty() && *orig != newname {
                                    let _ = std::fs::remove_file(p.root.join(crate::model::ENV_DIR).join(format!("{orig}.json")));
                                    p.rescan();
                                    p.env = newname;
                                }
                                self.session_dirty = true;
                                false
                            }
                            Err(e) => {
                                *error = Some(e);
                                true
                            }
                        }
                    }
                    _ => true,
                }
            }
            Dialog::Delete { project, sel, name } => {
                let Some(i) = pidx(self, project) else { return false };
                let file = matches!(sel, Sel::File(_));
                let mut answer = None;
                let open = w11ui::chrome::dialog_window(ctx, "delete", &tr!("app.name"), [440.0, 170.0], |ui| {
                    ui.label(RichText::new(tr!("delete.title", n = name.clone())).size(w11ui::tokens::TEXT_SUBTITLE).strong());
                    ui.add_space(w11ui::tokens::SPACE_4);
                    ui.add(egui::Label::new(if file { tr!("delete.file") } else { tr!("delete.draft") }).wrap());
                    answer = buttons_ex(ui, &[tr!("dlg.cancel"), tr!("act.delete")], false, true);
                });
                match (open, answer) {
                    (false, _) | (_, Some(0)) => false,
                    (_, Some(_)) => {
                        let s = sel.clone();
                        if let Err(e) = self.projects[i].delete(&s) {
                            self.error = Some(e);
                        }
                        self.session_dirty = true;
                        false
                    }
                    _ => true,
                }
            }
        }
    }
}
