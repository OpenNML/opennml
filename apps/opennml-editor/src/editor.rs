//! State and surface of the editor without window and GPU: the open document, the dialogs (open, save as, unsaved
//! changes) and the panels. [`Editor::ui`] builds one egui pass and returns what the host has to do
//! ([`Action`]); the host owns the map view.

use opennml_document::user_levels::own_levels;
use opennml_document::{Document, Origin};
use opennml_rda::Vfs;
use opennml_world::level::level_paths;

use crate::texts::{self, Texts};

/// What the host does after a pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// A new document is open (or the document was saved under a new name): rebuild the map view.
    Reload,
    /// Switch between the game camera and the free camera.
    ToggleFreeCamera,
    /// End the program.
    Quit,
}

/// What waits for the answer to the warning about unsaved changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    Quit,
    Open(Origin),
}

/// The dialog "Open level".
#[derive(Debug, Clone, Default)]
pub struct OpenDialog {
    pub filter: String,
    originals: Vec<String>,
    own: Vec<String>,
    selected: Option<Origin>,
}

/// The dialog "Save level as".
#[derive(Debug, Clone, Default)]
pub struct SaveAsDialog {
    pub name: String,
    /// Quit after saving (from the warning about unsaved changes).
    then: Option<Pending>,
}

/// The editor without window and GPU.
pub struct Editor {
    pub vfs: Vfs,
    pub texts: Texts,
    pub doc: Option<Document>,
    pub open_dialog: Option<OpenDialog>,
    pub save_as: Option<SaveAsDialog>,
    /// Warning about unsaved changes, with what follows after it.
    pub unsaved: Option<Pending>,
    /// Last message (saved, error).
    pub status: Option<String>,
    /// The free camera is active (mirrors the map view, for the menu).
    pub free_camera: bool,
    /// Player names as text IDs resolved (`29081 RED`): the texts of the installation.
    game_texts: Option<opennml_ui::assets::Texts>,
}

impl Editor {
    pub fn new(vfs: Vfs, texts: Texts, language_tag: &str) -> Self {
        let game_texts = opennml_ui::assets::load_localisation(&vfs, language_tag)
            .ok()
            .map(|loc| opennml_ui::assets::Texts::load(&vfs, &loc));
        Self {
            vfs,
            texts,
            doc: None,
            open_dialog: None,
            save_as: None,
            unsaved: None,
            status: None,
            free_camera: false,
            game_texts,
        }
    }

    /// Opens `origin` as the document (without asking about unsaved changes); a failure keeps the current document
    /// and shows the cause.
    pub fn open(&mut self, origin: &Origin) -> bool {
        match Document::open(&self.vfs, origin) {
            Ok(doc) => {
                self.doc = Some(doc);
                self.status = None;
                true
            }
            Err(error) => {
                self.status = Some(self.texts.fill(texts::NOT_OPENED, &[&format!("{error:#}")]));
                false
            }
        }
    }

    /// Shows the dialog "Open level" with the levels of the installation and the user levels folder.
    pub fn show_open_dialog(&mut self) {
        self.open_dialog = Some(OpenDialog {
            filter: String::new(),
            originals: level_paths(&self.vfs),
            own: own_levels(&self.vfs),
            selected: None,
        });
    }

    /// Shows the dialog "Save level as", prefilled with the base name of an own level.
    pub fn show_save_as(&mut self, then: Option<Pending>) {
        let name = match self.doc.as_ref().map(Document::origin) {
            Some(Origin::Own(name)) => name.clone(),
            _ => String::new(),
        };
        self.save_as = Some(SaveAsDialog { name, then });
    }

    /// `pending` now, or after the warning if the document has unsaved changes.
    pub fn request(&mut self, pending: Pending) -> Vec<Action> {
        if self.doc.as_ref().is_some_and(Document::is_modified) {
            self.unsaved = Some(pending);
            return Vec::new();
        }
        self.carry_out(pending)
    }

    fn carry_out(&mut self, pending: Pending) -> Vec<Action> {
        match pending {
            Pending::Quit => vec![Action::Quit],
            Pending::Open(origin) => {
                if self.open(&origin) {
                    vec![Action::Reload]
                } else {
                    Vec::new()
                }
            }
        }
    }

    /// Saves an own level under its name; an original level opens "Save level as".
    fn save(&mut self, then: Option<Pending>) -> Vec<Action> {
        let Some(doc) = &mut self.doc else {
            return Vec::new();
        };
        if matches!(doc.origin(), Origin::Original(_)) {
            self.show_save_as(then);
            return Vec::new();
        }
        let result = doc.save(&self.vfs);
        self.after_save(result, then)
    }

    fn save_as_named(&mut self, name: &str, then: Option<Pending>) -> Vec<Action> {
        let Some(doc) = &mut self.doc else {
            return Vec::new();
        };
        let renamed = doc.origin() != &Origin::Own(name.to_string());
        let result = doc.save_as(&self.vfs, name);
        let ok = result.is_ok();
        let mut actions = self.after_save(result, then);
        // Under a new name the map loads from the new path (start light and weather tables are keyed by it).
        if ok && renamed {
            actions.insert(0, Action::Reload);
        }
        actions
    }

    fn after_save(
        &mut self,
        result: Result<std::path::PathBuf, opennml_document::SaveError>,
        then: Option<Pending>,
    ) -> Vec<Action> {
        match result {
            Ok(_) => {
                let name = self.doc.as_ref().map_or("", Document::base_name);
                self.status = Some(self.texts.fill(texts::SAVED_AS, &[name]));
                then.map_or_else(Vec::new, |pending| self.carry_out(pending))
            }
            Err(error) => {
                self.status = Some(self.texts.save_error(&error));
                Vec::new()
            }
        }
    }

    /// Window title ([`window_title`]).
    pub fn title(&self) -> String {
        window_title(
            self.doc
                .as_ref()
                .map(|doc| (doc.base_name(), doc.is_modified())),
        )
    }

    /// Display name of a player: a leading text ID resolved with the texts of the installation.
    fn player_name(&self, name: &str) -> String {
        let resolved = opennml_formats::lvl::name_text_id(name).and_then(|id| {
            self.game_texts
                .as_ref()
                .and_then(|t| t.resolve(id as i32).map(str::to_string))
        });
        resolved.unwrap_or_else(|| name.to_string())
    }

    /// One pass of the surface: menu, level panel, status line, dialogs.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let mut actions = Vec::new();
        actions.extend(self.shortcuts(ui.ctx()));
        actions.extend(self.menu(ui));
        self.status_line(ui);
        self.level_panel(ui);
        if self.doc.is_none() {
            self.no_level_hint(ui);
        }
        actions.extend(self.open_dialog_ui(ui.ctx()));
        actions.extend(self.save_as_ui(ui.ctx()));
        actions.extend(self.unsaved_ui(ui.ctx()));
        actions
    }

    /// Ctrl+O, Ctrl+S, Ctrl+Shift+S, F2 (not while a dialog is open).
    fn shortcuts(&mut self, ctx: &egui::Context) -> Vec<Action> {
        use egui::{Key, KeyboardShortcut, Modifiers};
        if self.open_dialog.is_some() || self.save_as.is_some() || self.unsaved.is_some() {
            return Vec::new();
        }
        let save_as = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
        let save = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
        let open = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
        let (save_as, save, open, free) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&save_as),
                i.consume_shortcut(&save),
                i.consume_shortcut(&open),
                i.consume_key(Modifiers::NONE, Key::F2),
            )
        });
        let mut actions = Vec::new();
        if save_as && self.doc.is_some() {
            self.show_save_as(None);
        } else if save {
            actions.extend(self.save(None));
        }
        if open {
            self.show_open_dialog();
        }
        if free && self.doc.is_some() {
            actions.push(Action::ToggleFreeCamera);
        }
        actions
    }

    fn menu(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let mut actions = Vec::new();
        let t = self.texts;
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button(t.get(texts::FILE), |ui| {
                    if ui.button(t.get(texts::OPEN_LEVEL_MENU)).clicked() {
                        self.show_open_dialog();
                    }
                    let has_doc = self.doc.is_some();
                    if ui
                        .add_enabled(has_doc, egui::Button::new(t.get(texts::SAVE)))
                        .clicked()
                    {
                        actions.extend(self.save(None));
                    }
                    if ui
                        .add_enabled(has_doc, egui::Button::new(t.get(texts::SAVE_AS_MENU)))
                        .clicked()
                    {
                        self.show_save_as(None);
                    }
                    ui.separator();
                    if ui.button(t.get(texts::QUIT)).clicked() {
                        actions.extend(self.request(Pending::Quit));
                    }
                });
                ui.menu_button(t.get(texts::VIEW), |ui| {
                    let mut free = self.free_camera;
                    let enabled = self.doc.is_some();
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Checkbox::new(&mut free, t.get(texts::FREE_CAMERA_MENU)),
                        )
                        .changed()
                    {
                        actions.push(Action::ToggleFreeCamera);
                    }
                });
            });
        });
        actions
    }

    fn status_line(&mut self, ui: &mut egui::Ui) {
        let t = self.texts;
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if self.doc.is_some() {
                    let camera = if self.free_camera {
                        texts::FREE_CAMERA
                    } else {
                        texts::GAME_CAMERA
                    };
                    ui.label(t.get(camera));
                    ui.separator();
                }
                if let Some(status) = &self.status {
                    ui.label(status);
                }
            });
        });
    }

    fn level_panel(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = &self.doc else {
            return;
        };
        let t = self.texts;
        let players: Vec<_> = doc
            .players()
            .into_iter()
            .map(|p| (p.slot, self.player_name(&p.name), p.nation, p.kind))
            .collect();
        let files = doc.file_set();
        let origin = match doc.origin() {
            Origin::Original(path) => t.fill(texts::ORIGINAL_LEVEL, &[path]),
            Origin::Own(_) => t.get(texts::OWN_LEVEL),
        };
        egui::Panel::left("level")
            .default_size(300.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading(t.get(texts::LEVEL));
                    egui::Grid::new("level_info").num_columns(2).show(ui, |ui| {
                        ui.label(t.get(texts::NAME));
                        ui.strong(doc.base_name());
                        ui.end_row();
                    });
                    ui.label(origin);
                    if doc.is_modified() {
                        ui.colored_label(ui.visuals().warn_fg_color, t.get(texts::UNSAVED_STATUS));
                    }
                    ui.separator();
                    ui.heading(t.get(texts::PLAYERS));
                    egui::Grid::new("players").striped(true).show(ui, |ui| {
                        ui.strong(t.get(texts::SLOT));
                        ui.strong(t.get(texts::NAME));
                        ui.strong(t.get(texts::NATION));
                        ui.strong(t.get(texts::KIND));
                        ui.end_row();
                        for (slot, name, nation, kind) in &players {
                            ui.label(slot.to_string());
                            ui.label(name);
                            ui.label(nation);
                            ui.label(t.player_kind(*kind));
                            ui.end_row();
                        }
                    });
                    ui.separator();
                    ui.heading(t.get(texts::FILES));
                    egui::Grid::new("files").striped(true).show(ui, |ui| {
                        for file in &files {
                            ui.label(&file.name);
                            ui.label(format!("{} B", file.bytes.len()));
                            ui.end_row();
                        }
                    });
                    if let Some(dir) = self.vfs.user_levels_dir() {
                        ui.separator();
                        ui.small(t.fill(texts::USER_FOLDER, &[&dir.display().to_string()]));
                    }
                });
            });
    }

    fn no_level_hint(&self, ui: &mut egui::Ui) {
        let rect = ui.ctx().content_rect();
        ui.ctx().layer_painter(egui::LayerId::background()).text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            self.texts.get(texts::NO_LEVEL),
            egui::FontId::proportional(18.0),
            ui.visuals().text_color(),
        );
    }

    fn open_dialog_ui(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let Some(dialog) = &mut self.open_dialog else {
            return Vec::new();
        };
        let t = self.texts;
        let mut chosen = None;
        let mut close = false;
        let filter = dialog.filter.to_lowercase();
        let response = egui::Modal::new(egui::Id::new("open_level")).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.heading(t.get(texts::OPEN_LEVEL));
            ui.horizontal(|ui| {
                ui.label(t.get(texts::FILTER));
                ui.text_edit_singleline(&mut dialog.filter).request_focus();
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    ui.strong(t.get(texts::OWN_LEVELS));
                    let own = dialog
                        .own
                        .iter()
                        .filter(|n| n.to_lowercase().contains(&filter))
                        .map(|name| (name.clone(), Origin::Own(name.clone())));
                    let shown: Vec<(String, Origin)> = own.collect();
                    level_rows(ui, &shown, &mut dialog.selected, &mut chosen);
                    ui.separator();
                    ui.strong(t.get(texts::ORIGINAL_LEVELS));
                    let originals: Vec<(String, Origin)> = dialog
                        .originals
                        .iter()
                        .filter(|p| p.contains(&filter))
                        .map(|path| {
                            let shown = path.strip_prefix("data/levels/").unwrap_or(path);
                            (shown.to_string(), Origin::Original(path.clone()))
                        })
                        .collect();
                    level_rows(ui, &originals, &mut dialog.selected, &mut chosen);
                });
            ui.separator();
            ui.horizontal(|ui| {
                let open = egui::Button::new(t.get(texts::OPEN));
                if ui.add_enabled(dialog.selected.is_some(), open).clicked() {
                    chosen.clone_from(&dialog.selected);
                }
                if ui.button(t.get(texts::CANCEL)).clicked() {
                    close = true;
                }
            });
        });
        if response.should_close() || close {
            self.open_dialog = None;
        }
        match chosen {
            Some(origin) => {
                self.open_dialog = None;
                self.request(Pending::Open(origin))
            }
            None => Vec::new(),
        }
    }

    fn save_as_ui(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let Some(dialog) = &mut self.save_as else {
            return Vec::new();
        };
        let Some(doc) = &self.doc else {
            self.save_as = None;
            return Vec::new();
        };
        let t = self.texts;
        let check = doc.check_name(&self.vfs, &dialog.name);
        let original = matches!(doc.origin(), Origin::Original(_));
        let mut save = false;
        let mut close = false;
        let response = egui::Modal::new(egui::Id::new("save_as")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading(t.get(texts::SAVE_LEVEL_AS));
            if original {
                ui.label(t.get(texts::ORIGINAL_NEEDS_NAME));
            }
            ui.label(t.get(texts::OWN_LEVEL_NAME));
            let edit = ui.text_edit_singleline(&mut dialog.name);
            // Enter in the field ends its focus and saves; otherwise the field keeps the focus.
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !edit.has_focus() && !enter {
                edit.request_focus();
            }
            match &check {
                Ok(()) => {
                    ui.label("");
                }
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, t.name_error(error));
                }
            }
            ui.horizontal(|ui| {
                let button = ui.add_enabled(check.is_ok(), egui::Button::new(t.get(texts::SAVE)));
                save = button.clicked() || (enter && check.is_ok());
                if ui.button(t.get(texts::CANCEL)).clicked() {
                    close = true;
                }
            });
        });
        if save {
            let SaveAsDialog { name, then } = self.save_as.take().unwrap_or_default();
            return self.save_as_named(&name, then);
        }
        if response.should_close() || close {
            self.save_as = None;
        }
        Vec::new()
    }

    fn unsaved_ui(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let Some(pending) = self.unsaved.clone() else {
            return Vec::new();
        };
        let t = self.texts;
        let mut choice = None;
        let response = egui::Modal::new(egui::Id::new("unsaved")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(t.get(texts::UNSAVED_TITLE));
            ui.label(t.get(texts::UNSAVED_QUESTION));
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(t.get(texts::SAVE)).clicked() {
                    choice = Some(Choice::Save);
                }
                if ui.button(t.get(texts::DISCARD)).clicked() {
                    choice = Some(Choice::Discard);
                }
                if ui.button(t.get(texts::CANCEL)).clicked() {
                    choice = Some(Choice::Cancel);
                }
            });
        });
        if response.should_close() && choice.is_none() {
            choice = Some(Choice::Cancel);
        }
        match choice {
            None => Vec::new(),
            Some(choice) => {
                self.unsaved = None;
                match choice {
                    Choice::Save => self.save(Some(pending)),
                    Choice::Discard => self.carry_out(pending),
                    Choice::Cancel => Vec::new(),
                }
            }
        }
    }
}

/// Window title: program, marked as preview (the release ships the editor as one), then the base name of the open
/// level and `*` for unsaved changes. `level` is the base name and whether it is modified.
fn window_title(level: Option<(&str, bool)>) -> String {
    const PROGRAM: &str = "OpenNML Editor (preview)";
    match level {
        Some((name, modified)) => {
            format!("{PROGRAM} - {name}{}", if modified { " *" } else { "" })
        }
        None => PROGRAM.to_string(),
    }
}

/// One row per level of the dialog "Open level": a click selects, a double click opens.
fn level_rows(
    ui: &mut egui::Ui,
    rows: &[(String, Origin)],
    selected: &mut Option<Origin>,
    chosen: &mut Option<Origin>,
) {
    for (label, origin) in rows {
        let row = ui.selectable_label(selected.as_ref() == Some(origin), label);
        if row.clicked() {
            *selected = Some(origin.clone());
        }
        if row.double_clicked() {
            *chosen = Some(origin.clone());
        }
    }
}

/// Answer to the warning about unsaved changes.
enum Choice {
    Save,
    Discard,
    Cancel,
}

#[cfg(test)]
mod title_tests {
    use super::window_title;

    #[test]
    fn window_title_names_the_preview() {
        assert_eq!(window_title(None), "OpenNML Editor (preview)");
        assert_eq!(
            window_title(Some(("kamp1-1", false))),
            "OpenNML Editor (preview) - kamp1-1"
        );
        assert_eq!(
            window_title(Some(("My_Map", true))),
            "OpenNML Editor (preview) - My_Map *"
        );
    }
}
