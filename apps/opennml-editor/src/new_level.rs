//! The dialog "New level" (menu File) and making a new level without a file: an empty level of a size, a base texture,
//! a start height and a water level, or a level from the game's random map generator of a seed text, size, map type,
//! landscape, time of day and player count ([`opennml_document::new_level`]). Unsaved changes of the open level are
//! asked about first, as when opening a level. The new level has no name until it is saved: the first save opens "Save
//! level as".
//!
//! The dialog state is a choice of the way ([`NewLevelKind`]) and the values of each way, so another way (a level
//! from a random map) adds a variant and its values.

use std::collections::BTreeMap;

use opennml_document::Document;
use opennml_document::new_level::{
    self, EmptyLevel, NewLevel, NewLevelError, RandomMapChoices, RandomMapLevel, max_players,
};
use opennml_formats::prj::ProjectTexture;

use crate::editor::{Action, Editor, Pending};
use crate::ground_texture::TexturePalette;
use crate::texts::{self, Texts};

/// Own texts of the new level: 99 980-99 999.
pub mod ids {
    pub const NEW_LEVEL_MENU: i32 = 99_980;
    pub const NEW_LEVEL: i32 = 99_981;
    pub const EMPTY_LEVEL: i32 = 99_982;
    pub const SIZE: i32 = 99_983;
    /// `%s`: tiles along x and z.
    pub const TILES: i32 = 99_984;
    pub const BASE_TEXTURE: i32 = 99_985;
    pub const START_HEIGHT: i32 = 99_986;
    pub const CREATE: i32 = 99_987;
    /// The origin of a level that was never saved (level panel).
    pub const NOT_SAVED_YET: i32 = 99_988;
    pub const CHOOSE_BASE_TEXTURE: i32 = 99_989;
    /// `%s`: the cause.
    pub const NOT_CREATED: i32 = 99_990;
    /// Hint of "Save level as" for a new level.
    pub const NEW_NEEDS_NAME: i32 = 99_991;
    pub const EMPTY_LEVEL_HINT: i32 = 99_992;
    // 99 998: the finding "no players" of the check (`opennml_document::FindingKind::NoPlayers`).
    // A level from a random map: 100 020-100 049.
    pub const RANDOM_MAP: i32 = 100_020;
    pub const RANDOM_MAP_HINT: i32 = 100_021;
    pub const SEED: i32 = 100_022;
    pub const TERRAIN_TYPE: i32 = 100_023;
    pub const LANDSCAPE: i32 = 100_024;
    pub const DAYTIME: i32 = 100_025;
    pub const PLAYER_COUNT: i32 = 100_026;
    /// The landscapes `CARIBBEAN`, `PRAIRIE`, `DESERT`, `WINTER`, `MEADOW` in this order.
    pub const CARIBBEAN: i32 = 100_027;
    /// The times of day `DAY`, `NIGHT` in this order.
    pub const DAY: i32 = 100_032;
    pub const ENTER_SEED: i32 = 100_034;
    /// `%s`: the highest player count of the size.
    pub const MAX_PLAYERS: i32 = 100_035;
}

/// Start height the dialog offers.
pub const DEFAULT_HEIGHT: f32 = 100.0;
/// Size the dialog offers: the size of most shipped maps.
pub const DEFAULT_SIZE: u32 = 128;

/// The way the dialog makes the level.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NewLevelKind {
    #[default]
    Empty,
    RandomMap,
}

/// Values of an empty level as the dialog edits them; the base texture is chosen by the user.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmptyValues {
    pub size: u32,
    pub base_texture: Option<u32>,
    pub height: f32,
    pub water_level: f32,
}

impl Default for EmptyValues {
    fn default() -> Self {
        Self {
            size: DEFAULT_SIZE,
            base_texture: None,
            height: DEFAULT_HEIGHT,
            water_level: new_level::terrain_params(DEFAULT_SIZE, 0.0).water_level,
        }
    }
}

/// Values of a level from a random map as the dialog edits them; the seed text is entered by the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomValues {
    pub seed: String,
    pub size: u32,
    pub terrain: usize,
    pub landscape: usize,
    pub daytime: usize,
    /// Players as chosen; the level takes at most [`max_players`] of the size.
    pub players: u32,
}

impl Default for RandomValues {
    fn default() -> Self {
        Self {
            seed: String::new(),
            size: DEFAULT_SIZE,
            terrain: 0,
            landscape: 0,
            daytime: 0,
            players: 2,
        }
    }
}

/// The dialog "New level".
#[derive(Default)]
pub struct NewLevelDialog {
    pub kind: NewLevelKind,
    pub empty: EmptyValues,
    pub random: RandomValues,
    /// Map types, landscapes and times of day of the installation; `None` if they could not be read (no random map).
    pub choices: Option<RandomMapChoices>,
    /// The ground textures of the project of a new level (the base texture palette).
    pub textures: BTreeMap<u32, ProjectTexture>,
    palette: TexturePalette,
}

impl NewLevelDialog {
    /// The level the dialog describes; `None` while a value is missing (no base texture chosen).
    pub fn level(&self) -> Option<NewLevel> {
        match self.kind {
            NewLevelKind::Empty => {
                let v = self.empty;
                Some(NewLevel::Empty(EmptyLevel {
                    size: v.size,
                    base_texture: v.base_texture?,
                    height: v.height,
                    water_level: v.water_level,
                }))
            }
            NewLevelKind::RandomMap => {
                let v = &self.random;
                (!v.seed.is_empty()).then(|| {
                    NewLevel::RandomMap(RandomMapLevel {
                        seed: v.seed.clone(),
                        size: v.size,
                        terrain: v.terrain,
                        landscape: v.landscape,
                        daytime: v.daytime,
                        players: v.players.min(max_players(v.size)),
                    })
                })
            }
        }
    }

    /// The hint while [`Self::level`] lacks a value.
    fn missing(&self) -> i32 {
        match self.kind {
            NewLevelKind::Empty => ids::CHOOSE_BASE_TEXTURE,
            NewLevelKind::RandomMap => ids::ENTER_SEED,
        }
    }
}

impl Editor {
    /// Shows the dialog "New level" with the ground textures of the project of a new level.
    pub fn show_new_level_dialog(&mut self) {
        self.cancel_placing();
        let textures = match new_level::project_textures(&self.vfs) {
            Ok(textures) => textures,
            Err(error) => {
                self.status = Some(self.texts.fill(ids::NOT_CREATED, &[&error.to_string()]));
                return;
            }
        };
        self.new_level_dialog = Some(NewLevelDialog {
            textures,
            choices: new_level::random_map_choices(&self.vfs).ok(),
            ..NewLevelDialog::default()
        });
    }

    /// "Create" in the dialog: closes it and makes the level it describes, after the warning about unsaved changes
    /// if the open level has some. Nothing while a value is missing.
    pub fn create_from_dialog(&mut self) -> Vec<Action> {
        let Some(level) = self
            .new_level_dialog
            .as_ref()
            .and_then(NewLevelDialog::level)
        else {
            return Vec::new();
        };
        self.new_level_dialog = None;
        self.request(Pending::New(level))
    }

    /// What the host does after a new level became the document: build the map view, then move the camera over the
    /// start position of the lowest slot that has one (a level from a random map: slot 0); without a start position
    /// (an empty level) the camera stays over the middle of the map. An opened level keeps the start camera of its
    /// files.
    pub(crate) fn new_level_actions(&self) -> Vec<Action> {
        let start = self.doc.as_ref().and_then(|doc| {
            doc.players()
                .into_iter()
                .filter_map(|p| p.start_position.map(|position| (p.slot, position)))
                .min_by_key(|&(slot, _)| slot)
        });
        let mut actions = vec![Action::Reload];
        if let Some((_, [x, _, z])) = start {
            actions.push(Action::LookAt([x, z]));
        }
        actions
    }

    /// Makes `level` the document (without asking about unsaved changes); a failure keeps the current document,
    /// shows the cause and returns it.
    pub fn new_level(&mut self, level: &NewLevel) -> Result<(), String> {
        match Document::new_level(&self.vfs, level) {
            Ok(doc) => {
                self.take_document(doc);
                Ok(())
            }
            Err(error) => {
                let cause = match &error {
                    NewLevelError::Invalid(error) => self.texts.command_error(error),
                    NewLevelError::Load(cause) => cause.clone(),
                };
                self.status = Some(self.texts.fill(ids::NOT_CREATED, &[&cause]));
                Err(error.to_string())
            }
        }
    }

    pub(crate) fn new_level_dialog_ui(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let Some(dialog) = &mut self.new_level_dialog else {
            return Vec::new();
        };
        let t = self.texts;
        let vfs = &self.vfs;
        let mut create = false;
        let mut close = false;
        let response = egui::Modal::new(egui::Id::new("new_level")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.heading(t.get(ids::NEW_LEVEL));
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut dialog.kind,
                    NewLevelKind::Empty,
                    t.get(ids::EMPTY_LEVEL),
                );
                ui.add_enabled_ui(dialog.choices.is_some(), |ui| {
                    ui.selectable_value(
                        &mut dialog.kind,
                        NewLevelKind::RandomMap,
                        t.get(ids::RANDOM_MAP),
                    );
                });
            });
            ui.separator();
            match dialog.kind {
                NewLevelKind::Empty => empty_values(ui, t, vfs, dialog),
                NewLevelKind::RandomMap => random_values(ui, t, dialog),
            }
            ui.separator();
            ui.horizontal(|ui| {
                let ready = dialog.level().is_some();
                let button = egui::Button::new(t.get(ids::CREATE));
                create = ui.add_enabled(ready, button).clicked();
                if ui.button(t.get(texts::CANCEL)).clicked() {
                    close = true;
                }
                if !ready {
                    ui.label(t.get(dialog.missing()));
                }
            });
        });
        if create {
            return self.create_from_dialog();
        }
        if response.should_close() || close {
            self.new_level_dialog = None;
        }
        Vec::new()
    }
}

/// The fields of an empty level: size, start height, water level, base texture palette.
fn empty_values(ui: &mut egui::Ui, t: Texts, vfs: &opennml_rda::Vfs, dialog: &mut NewLevelDialog) {
    ui.small(t.get(ids::EMPTY_LEVEL_HINT));
    let values = &mut dialog.empty;
    egui::Grid::new("new_level_values")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(t.get(ids::SIZE));
            ui.horizontal(|ui| {
                for size in new_level::SIZES {
                    let label = t.fill(ids::TILES, &[&size.to_string(), &size.to_string()]);
                    ui.selectable_value(&mut values.size, size, label);
                }
            });
            ui.end_row();
            ui.label(t.get(ids::START_HEIGHT));
            ui.add(egui::DragValue::new(&mut values.height).speed(1.0));
            ui.end_row();
            ui.label(t.get(crate::water::ids::WATER_LEVEL));
            ui.add(egui::DragValue::new(&mut values.water_level).speed(1.0));
            ui.end_row();
        });
    ui.separator();
    ui.strong(t.get(ids::BASE_TEXTURE));
    egui::ScrollArea::vertical()
        .max_height(300.0)
        .show(ui, |ui| {
            dialog
                .palette
                .show(ui, t, vfs, &dialog.textures, &mut dialog.empty.base_texture);
        });
}

/// The name of a landscape or time-of-day word of `randommaptypes.ini` in the editor's language; a word the shipped
/// file does not have shows as it is.
fn word_name(t: Texts, word: &str) -> String {
    const WORDS: [&str; 7] = [
        "CARIBBEAN",
        "PRAIRIE",
        "DESERT",
        "WINTER",
        "MEADOW",
        "DAY",
        "NIGHT",
    ];
    match WORDS.iter().position(|w| w.eq_ignore_ascii_case(word)) {
        Some(i @ 0..=4) => t.get(ids::CARIBBEAN + i as i32),
        Some(i) => t.get(ids::DAY + i as i32 - 5),
        None => word.to_string(),
    }
}

/// The fields of a level from a random map: seed, size, map type, landscape, time of day, players.
fn random_values(ui: &mut egui::Ui, t: Texts, dialog: &mut NewLevelDialog) {
    let Some(choices) = &dialog.choices else {
        return;
    };
    ui.small(t.get(ids::RANDOM_MAP_HINT));
    let values = &mut dialog.random;
    let combo = |ui: &mut egui::Ui, id: &str, value: &mut usize, names: &[String]| {
        let shown = names.get(*value).cloned().unwrap_or_default();
        egui::ComboBox::from_id_salt(id)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.selectable_value(value, i, name);
                }
            });
    };
    egui::Grid::new("new_level_random")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(t.get(ids::SEED));
            ui.add(
                egui::TextEdit::singleline(&mut values.seed).char_limit(new_level::MAX_SEED_LENGTH),
            );
            ui.end_row();
            ui.label(t.get(ids::SIZE));
            ui.horizontal(|ui| {
                for size in new_level::SIZES {
                    let label = t.fill(ids::TILES, &[&size.to_string(), &size.to_string()]);
                    ui.selectable_value(&mut values.size, size, label);
                }
            });
            ui.end_row();
            ui.label(t.get(ids::TERRAIN_TYPE));
            combo(ui, "random_terrain", &mut values.terrain, &choices.terrains);
            ui.end_row();
            ui.label(t.get(ids::LANDSCAPE));
            let landscapes: Vec<String> =
                choices.landscapes.iter().map(|w| word_name(t, w)).collect();
            combo(ui, "random_landscape", &mut values.landscape, &landscapes);
            ui.end_row();
            ui.label(t.get(ids::DAYTIME));
            ui.horizontal(|ui| {
                for (i, word) in choices.daytimes.iter().enumerate() {
                    ui.selectable_value(&mut values.daytime, i, word_name(t, word));
                }
            });
            ui.end_row();
            let max = max_players(values.size);
            values.players = values.players.clamp(2, max);
            ui.label(t.get(ids::PLAYER_COUNT));
            ui.horizontal(|ui| {
                ui.add(egui::Slider::new(&mut values.players, 2..=max));
                ui.label(t.fill(ids::MAX_PLAYERS, &[&max.to_string()]));
            });
            ui.end_row();
        });
}

#[cfg(test)]
mod tests {
    use opennml_control::Command as ControlCommand;
    use opennml_document::Origin;
    use serde_json::json;

    use super::*;
    use crate::editor::Choice;
    use crate::testkit::{editor, river};

    /// The first ground texture of the project.
    fn first_texture(editor: &Editor) -> u32 {
        let dialog = editor.new_level_dialog.as_ref().unwrap();
        *dialog.textures.keys().next().unwrap()
    }

    #[test]
    fn the_dialog_makes_a_new_level_with_its_values() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };

        editor.show_new_level_dialog();
        let dialog = editor.new_level_dialog.as_ref().unwrap();
        assert_eq!(dialog.empty.size, 128);
        assert_eq!(dialog.empty.base_texture, None);
        assert!(!dialog.textures.is_empty());
        assert!(dialog.level().is_none(), "no base texture yet");
        assert_eq!(editor.create_from_dialog(), Vec::new());
        assert!(editor.new_level_dialog.is_some() && editor.doc.is_none());
        assert!(editor.dialog_open());
        // The dialog draws without a window (palette previews included) and stays open.
        let ctx = egui::Context::default();
        assert_eq!(crate::testkit::pass(&ctx, &mut editor, Vec::new()), []);
        assert!(editor.new_level_dialog.is_some());

        let texture = first_texture(&editor);
        let dialog = editor.new_level_dialog.as_mut().unwrap();
        dialog.empty.base_texture = Some(texture);
        dialog.empty.size = 64;
        dialog.empty.height = 30.0;
        dialog.empty.water_level = 50.0;
        let actions = editor.create_from_dialog();

        assert_eq!(actions, [Action::Reload]);
        assert!(editor.new_level_dialog.is_none());
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.origin(), &Origin::New);
        let terrain = doc.terrain();
        assert_eq!((terrain.dim_x(), terrain.dim_z()), (64, 64));
        assert_eq!(terrain.params.water_level, 50.0);
        assert_eq!(terrain.height_at(100.0, 100.0), 30.0);
        assert_eq!(terrain.tile(10, 20), Some(texture));
        assert_eq!(editor.title(), "OpenNML Editor (preview) - New level");
        assert!(editor.level.is_some());
    }

    #[test]
    fn with_unsaved_changes_a_new_level_asks_first() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        editor.execute(opennml_document::Command::SetSeason {
            season: opennml_document::Season::WinterDay,
        });
        editor.show_new_level_dialog();
        let texture = first_texture(&editor);
        editor.new_level_dialog.as_mut().unwrap().empty.base_texture = Some(texture);

        assert_eq!(editor.create_from_dialog(), Vec::new());
        assert!(matches!(editor.unsaved, Some(Pending::New(_))));
        assert!(matches!(
            editor.doc.as_ref().unwrap().origin(),
            Origin::Original(_)
        ));

        assert_eq!(editor.answer_unsaved(Choice::Discard), [Action::Reload]);
        assert_eq!(editor.doc.as_ref().unwrap().origin(), &Origin::New);
    }

    #[test]
    fn the_first_save_of_a_new_level_asks_for_a_name() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let textures = new_level::project_textures(&editor.vfs).unwrap();
        let texture = *textures.keys().next().unwrap();
        let level = NewLevel::Empty(EmptyLevel {
            size: 64,
            base_texture: texture,
            height: 0.0,
            water_level: -10.0,
        });
        editor.new_level(&level).unwrap();
        editor.execute(opennml_document::Command::SetHeightRect {
            rect: [0, 0, 4, 4],
            height: 200.0,
        });
        assert!(editor.doc.as_ref().unwrap().is_modified());

        // Ctrl+S on a new level opens "Save level as" with an empty name.
        let ctx = egui::Context::default();
        crate::testkit::pass(
            &ctx,
            &mut editor,
            vec![crate::testkit::key(egui::Key::S, egui::Modifiers::COMMAND)],
        );
        assert_eq!(editor.save_as.as_ref().map(|d| d.name.as_str()), Some(""));

        let (_, actions) = editor.save_named(Some("Isle"), None).unwrap();
        assert_eq!(actions.first(), Some(&Action::Reload));
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.origin(), &Origin::Own("Isle".into()));
        assert!(!doc.is_modified());
    }

    #[test]
    fn an_agent_makes_a_new_level_over_the_control_channel() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        editor.execute(opennml_document::Command::SetSeason {
            season: opennml_document::Season::WinterDay,
        });
        let textures = new_level::project_textures(&editor.vfs).unwrap();
        let texture = *textures.keys().next().unwrap();
        let request = |discard: bool| -> ControlCommand {
            serde_json::from_value(json!({
                "cmd": "editor_new_level",
                "level": {"kind": "empty", "size": 64, "base_texture": texture, "height": 10.0,
                          "water_level": 0.0},
                "discard": discard,
            }))
            .unwrap()
        };

        let refused = crate::control::execute(&mut editor, request(false)).unwrap_err();
        assert!(refused.contains("unsaved changes"), "{refused}");

        let reply = crate::control::execute(&mut editor, request(true)).unwrap();
        assert_eq!(reply.actions, [Action::Reload]);
        assert_eq!(reply.value["origin"], json!({"new": true}));
        assert_eq!(reply.value["players"], 0);

        let wrong: ControlCommand = serde_json::from_value(json!({
            "cmd": "editor_new_level",
            "level": {"kind": "empty", "size": 100, "base_texture": texture, "height": 0.0,
                      "water_level": 0.0},
        }))
        .unwrap();
        let error = crate::control::execute(&mut editor, wrong).unwrap_err();
        assert!(error.contains("size"), "{error}");
        assert_eq!(editor.doc.as_ref().unwrap().origin(), &Origin::New);
    }

    #[test]
    fn the_dialog_makes_a_level_from_a_random_map_with_at_most_the_players_of_the_size() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        editor.show_new_level_dialog();
        let dialog = editor.new_level_dialog.as_mut().unwrap();
        dialog.kind = NewLevelKind::RandomMap;
        let choices = dialog.choices.clone().unwrap();
        assert_eq!(choices.terrains.len(), 6);
        assert!(dialog.level().is_none(), "no seed yet");
        // The dialog with the random map draws without a window and stays open.
        let ctx = egui::Context::default();
        assert_eq!(crate::testkit::pass(&ctx, &mut editor, Vec::new()), []);

        let dialog = editor.new_level_dialog.as_mut().unwrap();
        dialog.random.seed = "Islands".into();
        dialog.random.terrain = 3;
        dialog.random.players = 8;
        dialog.random.size = 64;
        let Some(NewLevel::RandomMap(level)) = dialog.level() else {
            panic!("{:?}", dialog.level());
        };
        assert_eq!(
            (level.size, level.players),
            (64, 2),
            "two players on 64 tiles"
        );
        dialog.random.size = 128;
        let actions = editor.create_from_dialog();

        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.origin(), &Origin::New);
        assert_eq!(doc.terrain().dim_x(), 128);
        let players = doc.players();
        assert_eq!(players.len(), 4);
        assert!(players.iter().all(|p| p.start_position.is_some()));
        assert!(!doc.is_modified());
        // The camera starts over the start position of slot 0, not over the middle of the map (water on Islands).
        let slot_0 = players.iter().find(|p| p.slot == 0).unwrap();
        let [x, _, z] = slot_0.start_position.unwrap();
        assert_eq!(actions, [Action::Reload, Action::LookAt([x, z])]);
        let middle = doc.terrain().params.width() / 2.0;
        assert!((x - middle).abs() + (z - middle).abs() > 1000.0, "{x}, {z}");
    }

    #[test]
    fn an_agent_makes_a_level_from_a_random_map() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let choices: ControlCommand = serde_json::from_value(json!({
            "cmd": "editor_query", "query": {"kind": "random_map_choices"},
        }))
        .unwrap();
        let reply = crate::control::execute(&mut editor, choices).unwrap();
        assert_eq!(reply.value["terrains"][3], "Islands");
        assert_eq!(reply.value["landscapes"][4], "MEADOW");
        assert_eq!(reply.value["daytimes"], json!(["DAY", "NIGHT"]));
        assert_eq!(
            reply.value["sizes"],
            json!([{"size": 64, "max_players": 2}, {"size": 128, "max_players": 4},
                   {"size": 256, "max_players": 8}])
        );

        let request = |players: u32| -> ControlCommand {
            serde_json::from_value(json!({
                "cmd": "editor_new_level",
                "level": {"kind": "random_map", "seed": "Islands", "size": 64, "terrain": 3,
                          "landscape": 4, "daytime": 1, "players": players},
            }))
            .unwrap()
        };
        let error = crate::control::execute(&mut editor, request(3)).unwrap_err();
        assert!(error.contains("players"), "{error}");
        let reply = crate::control::execute(&mut editor, request(2)).unwrap();
        let players = editor.doc.as_ref().unwrap().players();
        let slot_0 = players.iter().find(|p| p.slot == 0).unwrap();
        let [x, _, z] = slot_0.start_position.unwrap();
        assert_eq!(reply.actions, [Action::Reload, Action::LookAt([x, z])]);
        assert_eq!(reply.value["origin"], json!({"new": true}));
        assert_eq!(reply.value["players"], 2);
    }

    #[test]
    fn every_new_level_text_exists_in_both_languages() {
        crate::texts::assert_texts_exist(
            (ids::NEW_LEVEL_MENU..=ids::EMPTY_LEVEL_HINT)
                .chain([99_998])
                .chain(ids::RANDOM_MAP..=ids::MAX_PLAYERS),
        );
    }
}
