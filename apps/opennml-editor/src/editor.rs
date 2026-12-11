//! State and surface of the editor without window and GPU: the open document, the dialogs (open, save as, unsaved
//! changes) and the panels. [`Editor::ui`] builds one egui pass and returns what the host has to do
//! ([`Action`]); the host owns the map view.

use std::collections::BTreeSet;

use opennml_control::EditorMode;
use opennml_document::user_levels::own_levels;
use opennml_document::{Command, Document, ObjectId, Origin};
use opennml_formats::wld::TerrainParams;
use opennml_rda::Vfs;
use opennml_world::level::level_paths;
use opennml_world::terrain::TerrainChange;

use crate::check_panel::CheckPanel;
use crate::level_view::LevelView;
use crate::players::{self, PlayersPanel};
use crate::test_play::{TestAction, TestStatus};
use crate::texts::{self, Texts};

/// Degrees one step of R / Shift+R turns the selected objects.
pub const ROTATE_STEP: f32 = 15.0;

/// How far a copy made from the surface stands to the right of its original and toward the camera (world units):
/// diagonally below it on the screen, so the copy does not hide in the original.
pub const DUPLICATE_STEP: f32 = 48.0;

/// The bar on the right: the outliner and below it the details of the selection while editing, the panel of a
/// running test play instead. One ID, so both keep the width the user gave the bar.
pub const RIGHT_BAR: &str = "right_bar";
/// Width of the right bar before the user drags it.
pub const RIGHT_BAR_WIDTH: f32 = 340.0;

/// What the host does after a pass.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// A new document is open (or the document was saved under a new name): rebuild the map view.
    Reload,
    /// The objects of the document changed (command, undo, redo) or objects were hidden or shown: show them anew.
    ObjectsChanged,
    /// The terrain of the document changed by a command, undo or redo: take the change over from
    /// `Document::terrain` into the map view and rebuild what it affects. Comes before the [`Action::ObjectsChanged`]
    /// of the same change (objects on the terrain moved with it).
    TerrainChanged(TerrainChange),
    /// Show a brush stroke being dragged in the map view, or the document's terrain again where a discarded stroke
    /// changed it ([`crate::terrain`]); the document stays. A command at the release follows with
    /// [`Action::TerrainChanged`].
    PreviewStroke(crate::terrain::StrokePreview),
    /// Switch between the game camera and the free camera.
    ToggleFreeCamera,
    /// Move the game camera to look at the ground point `[x, z]` (a finding of the check was chosen).
    LookAt([f32; 2]),
    /// Set the cameras of the map to this pose (`editor_camera`, [`crate::camera::set`]).
    Camera(crate::camera::CameraPose),
    /// Start a test play of the working state with the player on the slot (`None`: the first human player).
    StartTestPlay(Option<u8>),
    /// Pause, speed, fog, slot or end of the running test play.
    TestPlay(TestAction),
    /// Show the map with the water values and the steepness limit of these parameters, a preview while a field of
    /// the level panel is edited ([`crate::water`]); the document stays. A later [`Action::TerrainChanged`] of the
    /// command takes the values from the document.
    PreviewWater(TerrainParams),
    /// End the program.
    Quit,
}

/// What waits for the answer to the warning about unsaved changes.
#[derive(Debug, Clone, PartialEq)]
pub enum Pending {
    Quit,
    Open(Origin),
    /// Make a new level ([`crate::new_level`]).
    New(opennml_document::new_level::NewLevel),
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
    /// What the panels show of `doc`, prepared when it changes ([`Editor::prepare_level`]); `None` without a document.
    pub level: Option<LevelView>,
    pub open_dialog: Option<OpenDialog>,
    pub save_as: Option<SaveAsDialog>,
    /// The dialog "New level".
    pub new_level_dialog: Option<crate::new_level::NewLevelDialog>,
    /// Warning about unsaved changes, with what follows after it.
    pub unsaved: Option<Pending>,
    /// Last message (saved, error).
    pub status: Option<String>,
    /// The free camera is active (mirrors the map view, for the menu).
    pub free_camera: bool,
    /// Point the game camera looks at (mirrors the map view, for the control channel); `None` without a map.
    pub camera_target: Option<[f32; 3]>,
    /// Pose of the game camera: distance, pitch, yaw, target and eye (mirrors the map view, for the control channel);
    /// `None` without a map.
    pub camera: Option<opennml_control::CameraState>,
    /// Direction the camera of the map looks along on the ground (unit vector `[x, z]`, mirrors the map view, for the
    /// offset of copies); `None` without a map.
    pub camera_forward: Option<[f32; 2]>,
    /// Selected objects of the document.
    pub selection: BTreeSet<ObjectId>,
    /// Objects hidden in the map view (view state only: not saved, a test play shows them); the outliner marks them.
    pub hidden: BTreeSet<ObjectId>,
    /// Grouping, search and scrolling of the outliner.
    pub outliner: crate::outliner::OutlinerPanel,
    /// Value fields of the details.
    pub details_panel: crate::details::DetailsPanel,
    /// Panel of the players, start positions and level defaults.
    pub players: PlayersPanel,
    /// The number field of the water or the steepness limit being edited ([`crate::water`]).
    pub water_edit: Option<crate::water::WaterEdit>,
    /// Player names as text IDs resolved (`29081 RED`): the texts of the installation.
    game_texts: Option<opennml_ui::assets::Texts>,
    /// What the editor works on: objects (placing, selecting, moving) or the terrain (brushes).
    pub mode: EditorMode,
    /// Tool and brush of the editor mode terrain.
    pub terrain_tools: crate::terrain::TerrainTools,
    /// The brush stroke being dragged on the map; `None` otherwise.
    pub stroke: Option<crate::terrain::Stroke>,
    /// The overlay "walkability" of the editor mode terrain.
    pub walkability: crate::walkability::WalkabilityOverlay,
    /// The palette of the ground textures in the left panel (its preview images).
    pub texture_palette: crate::ground_texture::TexturePalette,
    /// The placing mode: the type the next click on the map places; `None` while selecting.
    pub placing: Option<crate::placing::Placing>,
    /// The place menu of the toolbar.
    pub place_menu: crate::placing::PlaceMenu,
    /// Owner of the objects placed from the toolbar: a slot with a player (0-7) or neutral (8).
    pub active_owner: i32,
    /// The running test play (mirror of the host's match, set every frame); `None` while editing.
    pub test: Option<TestStatus>,
    /// Slot chosen for the next test play (`None`: the first human player).
    pub test_slot: Option<u8>,
    /// Where the picture of the test play lies in the last pass (points), and its size in pixels.
    pub test_area: Option<(egui::Rect, (u32, u32))>,
    /// The panel of the check and its findings.
    pub check: CheckPanel,
    /// The performance display over the map.
    pub performance: crate::performance::PerformanceDisplay,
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
            level: None,
            open_dialog: None,
            save_as: None,
            new_level_dialog: None,
            unsaved: None,
            status: None,
            free_camera: false,
            camera_target: None,
            camera: None,
            camera_forward: None,
            selection: BTreeSet::new(),
            hidden: BTreeSet::new(),
            outliner: Default::default(),
            details_panel: Default::default(),
            players: PlayersPanel::default(),
            water_edit: None,
            game_texts,
            mode: EditorMode::default(),
            terrain_tools: Default::default(),
            stroke: None,
            walkability: Default::default(),
            texture_palette: Default::default(),
            placing: None,
            place_menu: Default::default(),
            active_owner: opennml_document::owner::NEUTRAL,
            test: None,
            test_slot: None,
            test_area: None,
            check: CheckPanel::default(),
            performance: Default::default(),
        }
    }

    /// Opens `origin` as the document (without asking about unsaved changes); a failure keeps the current document,
    /// shows the cause and returns it.
    pub fn open(&mut self, origin: &Origin) -> Result<(), String> {
        match Document::open(&self.vfs, origin) {
            Ok(doc) => {
                self.take_document(doc);
                Ok(())
            }
            Err(error) => {
                let cause = format!("{error:#}");
                self.status = Some(self.texts.fill(texts::NOT_OPENED, &[&cause]));
                Err(cause)
            }
        }
    }

    /// Makes `doc` the document (opened or new): selection, hidden objects, panels, placing, stroke, test slot,
    /// status and check start anew.
    pub(crate) fn take_document(&mut self, doc: Document) {
        self.doc = Some(doc);
        self.prepare_level();
        self.refresh_walkability();
        self.selection.clear();
        self.hidden.clear();
        self.players = PlayersPanel::default();
        self.water_edit = None;
        self.placing = None;
        // The map is built anew.
        self.stroke = None;
        self.reset_active_owner();
        self.test_slot = None;
        self.status = None;
        self.check.result = None;
        self.check.groups.clear();
    }

    /// Shows the dialog "Open level" with the levels of the installation and the user levels folder.
    pub fn show_open_dialog(&mut self) {
        self.cancel_placing();
        self.open_dialog = Some(OpenDialog {
            filter: String::new(),
            originals: level_paths(&self.vfs),
            own: own_levels(&self.vfs),
            selected: None,
        });
    }

    /// Shows the dialog "Save level as", prefilled with the base name of an own level.
    pub fn show_save_as(&mut self, then: Option<Pending>) {
        self.cancel_placing();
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
            self.cancel_placing();
            return Vec::new();
        }
        self.carry_out(pending)
    }

    fn carry_out(&mut self, pending: Pending) -> Vec<Action> {
        match pending {
            Pending::Quit => vec![Action::Quit],
            Pending::Open(origin) => match self.open(&origin) {
                Ok(()) => vec![Action::Reload],
                Err(_) => Vec::new(),
            },
            Pending::New(level) => match self.new_level(&level) {
                Ok(()) => self.new_level_actions(),
                Err(_) => Vec::new(),
            },
        }
    }

    /// Saves an own level under its name; an original or new level opens "Save level as".
    fn save(&mut self, then: Option<Pending>) -> Vec<Action> {
        let Some(doc) = &mut self.doc else {
            return Vec::new();
        };
        if matches!(doc.origin(), Origin::Original(_) | Origin::New) {
            self.show_save_as(then);
            return Vec::new();
        }
        let result = doc.save(&self.vfs);
        self.after_save(result, then)
    }

    fn save_as_named(&mut self, name: &str, then: Option<Pending>) -> Vec<Action> {
        self.save_named(Some(name), then)
            .map_or_else(|_| Vec::new(), |(_, actions)| actions)
    }

    /// Saves the document: with `name` as own level `name`, without it an own level under its name (an original
    /// level is refused, it needs a name). The status line tells the outcome as in the surface; then `then` follows.
    /// Returns the folder written and what the host has to do, or the cause.
    pub fn save_named(
        &mut self,
        name: Option<&str>,
        then: Option<Pending>,
    ) -> Result<(std::path::PathBuf, Vec<Action>), String> {
        let Some(doc) = &mut self.doc else {
            return Err(crate::query::NO_LEVEL.into());
        };
        let renamed = name.is_some_and(|name| doc.origin() != &Origin::Own(name.to_string()));
        let result = match name {
            Some(name) => doc.save_as(&self.vfs, name),
            None => doc.save(&self.vfs),
        };
        let outcome = result.clone().map_err(|e| e.to_string());
        let mut actions = self.after_save(result, then);
        // Under a new name the map loads from the new path (start light and weather tables are keyed by it).
        if renamed && outcome.is_ok() {
            actions.insert(0, Action::Reload);
        }
        outcome.map(|path| (path, actions))
    }

    /// Answers the warning about unsaved changes (no warning: nothing happens).
    pub fn answer_unsaved(&mut self, choice: Choice) -> Vec<Action> {
        let Some(pending) = self.unsaved.take() else {
            return Vec::new();
        };
        match choice {
            Choice::Save => self.save(Some(pending)),
            Choice::Discard => self.carry_out(pending),
            Choice::Cancel => Vec::new(),
        }
    }

    fn after_save(
        &mut self,
        result: Result<std::path::PathBuf, opennml_document::SaveError>,
        then: Option<Pending>,
    ) -> Vec<Action> {
        match result {
            Ok(_) => {
                // Under a new name the files are named anew.
                self.prepare_level();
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

    /// Executes `command` on the document as one step of the history.
    pub fn execute(&mut self, command: Command) -> Vec<Action> {
        let Some(doc) = &mut self.doc else {
            return Vec::new();
        };
        match doc.execute(command) {
            Ok(()) => self.objects_changed(),
            Err(error) => {
                let cause = self.texts.command_error(&error);
                self.status = Some(self.texts.fill(texts::NOT_CHANGED, &[&cause]));
                Vec::new()
            }
        }
    }

    /// Undoes the last command.
    pub fn undo(&mut self) -> Vec<Action> {
        if self.doc.as_mut().is_some_and(Document::undo) {
            self.objects_changed()
        } else {
            Vec::new()
        }
    }

    /// Executes the last undone command again.
    pub fn redo(&mut self) -> Vec<Action> {
        if self.doc.as_mut().is_some_and(Document::redo) {
            self.objects_changed()
        } else {
            Vec::new()
        }
    }

    /// After a change of the document (command, undo, redo): the view of the level is prepared anew, the selection
    /// and the hidden objects keep only objects that still exist (undo brings a deleted object back visible), an
    /// active owner without player falls to neutral. The map view shows the objects anew, and before that takes
    /// over a change of the terrain ([`Action::TerrainChanged`]). A stroke still being dragged ends without a command.
    /// Every path that changes the document (surface, control channel) ends here.
    pub fn objects_changed(&mut self) -> Vec<Action> {
        let mut actions = self.cancel_stroke();
        let terrain = self
            .doc
            .as_mut()
            .map(Document::take_terrain_change)
            .unwrap_or_default();
        self.prepare_level();
        if crate::walkability::classifies_anew(&terrain) {
            self.refresh_walkability();
        }
        self.keep_active_owner();
        if let Some(level) = &self.level {
            self.selection.retain(|&id| level.object(id).is_some());
            self.hidden.retain(|&id| level.object(id).is_some());
        }
        self.status = None;
        if !terrain.is_empty() {
            actions.push(Action::TerrainChanged(terrain));
        }
        actions.push(Action::ObjectsChanged);
        actions
    }

    /// Prepares what the panels show of the document anew ([`LevelView`]); every change of the document calls it.
    fn prepare_level(&mut self) {
        self.level = self
            .doc
            .as_ref()
            .map(|doc| LevelView::new(doc, |name| self.player_name(name)));
    }

    /// Deletes the selected objects (one step).
    pub fn delete_selection(&mut self) -> Vec<Action> {
        if self.selection.is_empty() {
            return Vec::new();
        }
        let ids: Vec<ObjectId> = self.selection.iter().copied().collect();
        self.execute(Command::delete_objects(ids))
    }

    /// Duplicates the selected objects by [`Editor::duplicate_offset`] (one step) and selects the copies. Start
    /// positions stay out (a slot has only one); a selection of start positions only duplicates nothing.
    pub fn duplicate_selection(&mut self) -> Vec<Action> {
        let ids = self.duplicable_selection();
        if ids.is_empty() {
            return Vec::new();
        }
        let [dx, dz] = self.duplicate_offset();
        let actions = self.execute(Command::duplicate_objects(ids, dx, dz));
        if let Some(doc) = &self.doc
            && !actions.is_empty()
        {
            self.selection = doc.last_created_objects().iter().copied().collect();
        }
        actions
    }

    /// Ground offset `[dx, dz]` of copies made from the surface: [`DUPLICATE_STEP`] to the right of the view and as
    /// much toward the camera of the map ([`Editor::camera_forward`]); without a map view as seen from the camera a
    /// level starts with.
    pub fn duplicate_offset(&self) -> [f32; 2] {
        let start = -opennml_world::camera::DEFAULT_CAMERA_OFFSET;
        let [x, z] = self
            .camera_forward
            .unwrap_or_else(|| glam::Vec2::new(start.x, start.z).normalize().to_array());
        // The right of a camera looking along (x, z) is (z, -x) (left-handed, y up), the camera lies toward (-x, -z).
        [DUPLICATE_STEP * (z - x), DUPLICATE_STEP * (-x - z)]
    }

    /// The selected objects a duplicate copies: all but the start positions.
    pub fn duplicable_selection(&self) -> Vec<ObjectId> {
        let Some(level) = &self.level else {
            return Vec::new();
        };
        self.selection
            .iter()
            .copied()
            .filter(|&id| {
                level
                    .object(id)
                    .is_some_and(|o| o.guid != opennml_document::START_POSITION_GUID)
            })
            .collect()
    }

    /// Turns the selected objects by `degrees` about the vertical axis, each about its own position (one step);
    /// positive turns counterclockwise seen from above.
    pub fn rotate_selection(&mut self, degrees: f32) -> Vec<Action> {
        let Some(level) = &self.level else {
            return Vec::new();
        };
        let targets: Vec<(ObjectId, f32)> = self
            .selection
            .iter()
            .filter_map(|&id| level.object(id))
            .map(|o| {
                let turned =
                    (o.rotation_y + degrees.to_radians()).rem_euclid(std::f32::consts::TAU);
                (o.id, turned)
            })
            .collect();
        if targets.is_empty() {
            return Vec::new();
        }
        self.execute(Command::rotate_objects(targets))
    }

    /// A click on the map: on object `hit` (or on none). With `add` (Ctrl/Shift held) the object joins or leaves the
    /// selection, otherwise it becomes the selection; a click on no object without `add` clears it. In the editor mode
    /// terrain clicks hit no objects.
    pub fn click(&mut self, hit: Option<ObjectId>, add: bool) {
        if self.mode == EditorMode::Terrain {
            return;
        }
        match (hit, add) {
            (Some(id), true) => {
                if !self.selection.remove(&id) {
                    self.selection.insert(id);
                }
            }
            (Some(id), false) => {
                self.selection = BTreeSet::from([id]);
            }
            (None, true) => {}
            (None, false) => self.selection.clear(),
        }
    }

    /// Is a dialog open (the map takes no input then; opening one ends placing)?
    pub fn dialog_open(&self) -> bool {
        self.open_dialog.is_some()
            || self.save_as.is_some()
            || self.unsaved.is_some()
            || self.new_level_dialog.is_some()
    }

    /// Window title ([`window_title`]).
    pub fn title(&self) -> String {
        let name = self.doc.as_ref().map(|doc| self.level_name(doc));
        window_title(
            name.as_deref()
                .zip(self.doc.as_ref().map(Document::is_modified)),
        )
    }

    /// Name of the level as the surface shows it: its base name, "New level" before a new level is saved.
    pub fn level_name(&self, doc: &Document) -> String {
        match doc.origin() {
            Origin::New => self.texts.get(crate::new_level::ids::NEW_LEVEL),
            _ => doc.base_name().to_string(),
        }
    }

    /// Display name of a player: a leading text ID resolved with the texts of the installation.
    pub(crate) fn player_name(&self, name: &str) -> String {
        let resolved = opennml_formats::lvl::name_text_id(name).and_then(|id| {
            self.game_texts
                .as_ref()
                .and_then(|t| t.resolve(id as i32).map(str::to_string))
        });
        resolved.unwrap_or_else(|| name.to_string())
    }

    /// One pass of the surface: menu, toolbar, status line, check, level panel on the left, right bar, dialogs;
    /// during a test play its panel in the right bar and its picture instead of the panels for editing.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        self.test_area = None;
        if self.test.is_some() {
            self.cancel_placing();
            let mut actions = self.test_menu(ui);
            self.status_line(ui);
            actions.extend(crate::test_panel::panel(self, ui));
            actions.extend(self.unsaved_ui(ui.ctx()));
            return actions;
        }
        let mut actions = Vec::new();
        actions.extend(self.shortcuts(ui.ctx()));
        actions.extend(self.menu(ui));
        actions.extend(self.toolbar(ui));
        self.status_line(ui);
        actions.extend(crate::check_panel::panel(self, ui));
        actions.extend(self.level_panel(ui));
        actions.extend(self.right_bar(ui));
        if self.doc.is_none() {
            self.no_level_hint(ui);
        }
        actions.extend(self.open_dialog_ui(ui.ctx()));
        actions.extend(self.new_level_dialog_ui(ui.ctx()));
        actions.extend(self.save_as_ui(ui.ctx()));
        actions.extend(self.unsaved_ui(ui.ctx()));
        actions
    }

    /// Ctrl+O, Ctrl+S, Ctrl+Shift+S, F2, F5 (test play), F7 (check) (not while a dialog is open).
    fn shortcuts(&mut self, ctx: &egui::Context) -> Vec<Action> {
        use egui::{Key, KeyboardShortcut, Modifiers};
        if self.dialog_open() {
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
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5)) && self.doc.is_some() {
            actions.push(Action::StartTestPlay(self.test_slot));
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F7)) && self.doc.is_some() {
            self.run_check();
        }
        actions.extend(self.edit_shortcuts(ctx));
        self.terrain_shortcuts(ctx);
        actions
    }

    /// Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z, and while no text field has the focus Ctrl+D (duplicate), Delete, R and
    /// Shift+R (rotate the selection by [`ROTATE_STEP`], while placing the object to be placed) and Escape (discards
    /// a brush stroke being dragged, else ends setting a start position on the map, else placing, else clears the
    /// selection). While dragging a stroke, placing or setting a start position Escape ends it also if a text field
    /// has the focus (not while a menu is open: Escape closes it).
    fn edit_shortcuts(&mut self, ctx: &egui::Context) -> Vec<Action> {
        use egui::{Key, KeyboardShortcut, Modifiers};
        if self.doc.is_none() {
            return Vec::new();
        }
        let redo_shift = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        let undo = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
        let redo = KeyboardShortcut::new(Modifiers::COMMAND, Key::Y);
        let duplicate = KeyboardShortcut::new(Modifiers::COMMAND, Key::D);
        // Only typing blocks the keys: with the focus on another widget (e.g. in the outliner) they act as on the map.
        let typing = ctx.text_edit_focused();
        if !typing && ctx.input_mut(|i| i.consume_shortcut(&duplicate)) {
            return self.duplicate_selection();
        }
        let ends_mode = (self.placing.is_some()
            || self.players.placing_start.is_some()
            || self.stroke.is_some())
            && !egui::Popup::is_any_open(ctx);
        let (redo_shift, undo, redo, delete, right, left, escape) = ctx.input_mut(|i| {
            let mut key = |modifiers, key| !typing && i.consume_key(modifiers, key);
            let keys = (
                key(Modifiers::NONE, Key::Delete),
                key(Modifiers::SHIFT, Key::R),
                key(Modifiers::NONE, Key::R),
                key(Modifiers::NONE, Key::Escape),
            );
            let escape = keys.3 || (ends_mode && i.consume_key(Modifiers::NONE, Key::Escape));
            (
                i.consume_shortcut(&redo_shift),
                i.consume_shortcut(&undo),
                i.consume_shortcut(&redo),
                keys.0,
                keys.1,
                keys.2,
                escape,
            )
        });
        let mut actions = Vec::new();
        if undo {
            actions.extend(self.undo());
        } else if redo || redo_shift {
            actions.extend(self.redo());
        }
        if delete {
            actions.extend(self.delete_selection());
        }
        let step = match (left, right) {
            (true, _) => Some(ROTATE_STEP),
            (false, true) => Some(-ROTATE_STEP),
            _ => None,
        };
        match step {
            Some(degrees) if self.placing.is_some() => self.turn_placing(degrees),
            Some(degrees) => actions.extend(self.rotate_selection(degrees)),
            None => {}
        }
        // One Escape ends one thing: a stroke first, then setting a start position, else placing, else the selection.
        if escape && self.stroke.is_some() {
            actions.extend(self.cancel_stroke());
        } else if escape
            && self.players.placing_start.take().is_none()
            && self.placing.take().is_none()
        {
            self.selection.clear();
        }
        actions
    }

    fn menu(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let mut actions = Vec::new();
        let t = self.texts;
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button(t.get(texts::FILE), |ui| {
                    let new_level = t.get(crate::new_level::ids::NEW_LEVEL_MENU);
                    if ui.button(new_level).clicked() {
                        self.show_new_level_dialog();
                    }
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
                ui.menu_button(t.get(texts::EDIT), |ui| {
                    actions.extend(self.edit_menu(ui));
                });
                ui.menu_button(t.get(texts::TEST_PLAY), |ui| {
                    actions.extend(crate::test_panel::start_menu(self, ui));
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
                    ui.add_enabled(
                        enabled,
                        egui::Checkbox::new(
                            &mut self.check.shown,
                            t.get(crate::check_panel::ids::CHECK),
                        ),
                    );
                    let mut shown = self.performance.shown;
                    let label = t.get(crate::performance::ids::PERFORMANCE_DISPLAY);
                    if ui.checkbox(&mut shown, label).changed() {
                        self.show_performance_display(shown);
                    }
                });
            });
        });
        actions
    }

    /// The menu during a test play: quit and end the test play.
    fn test_menu(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let mut actions = Vec::new();
        let t = self.texts;
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button(t.get(texts::FILE), |ui| {
                    if ui.button(t.get(texts::QUIT)).clicked() {
                        actions.extend(self.request(Pending::Quit));
                    }
                });
                ui.menu_button(t.get(texts::TEST_PLAY), |ui| {
                    if ui.button(t.get(texts::END_TEST_PLAY)).clicked() {
                        actions.push(Action::TestPlay(TestAction::End));
                    }
                });
            });
        });
        actions
    }

    /// Entries of the menu "Edit".
    fn edit_menu(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let t = self.texts;
        let doc = self.doc.as_ref();
        let undo = doc.and_then(Document::next_undo).map(|c| t.command(c));
        let redo = doc.and_then(Document::next_redo).map(|c| t.command(c));
        let selected = !self.selection.is_empty();
        let entry = |ui: &mut egui::Ui, enabled: bool, label: String, keys: &str| {
            ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(keys))
                .clicked()
        };
        let mut actions = Vec::new();
        let label = |id, command: &Option<String>| match command {
            Some(command) => format!("{} ({command})", t.get(id)),
            None => t.get(id),
        };
        if entry(ui, undo.is_some(), label(texts::UNDO, &undo), "Ctrl+Z") {
            actions.extend(self.undo());
        }
        if entry(ui, redo.is_some(), label(texts::REDO, &redo), "Ctrl+Y") {
            actions.extend(self.redo());
        }
        ui.separator();
        if entry(ui, selected, t.get(texts::DUPLICATE), "Ctrl+D") {
            actions.extend(self.duplicate_selection());
        }
        if entry(ui, selected, t.get(texts::ROTATE_LEFT), "R") {
            actions.extend(self.rotate_selection(ROTATE_STEP));
        }
        if entry(ui, selected, t.get(texts::ROTATE_RIGHT), "Shift+R") {
            actions.extend(self.rotate_selection(-ROTATE_STEP));
        }
        if entry(ui, selected, t.get(texts::DELETE), "Del") {
            actions.extend(self.delete_selection());
        }
        actions
    }

    /// The toolbar under the menu: the switch of the editor mode, save, undo and redo, in the editor mode objects
    /// "+ Place" and the active owner, test play and check, enabled like their menu entries.
    fn toolbar(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let t = self.texts;
        let doc = self.doc.as_ref();
        let has_doc = doc.is_some();
        let undo = doc.and_then(Document::next_undo).map(|c| t.command(c));
        let redo = doc.and_then(Document::next_redo).map(|c| t.command(c));
        let mut actions = Vec::new();
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(8.0, 3.0);
                actions.extend(self.mode_switch(ui));
                ui.separator();
                let button = |ui: &mut egui::Ui, enabled: bool, id: i32, hint: String| {
                    ui.add_enabled(enabled, egui::Button::new(t.get(id)))
                        .on_hover_text(hint)
                        .on_disabled_hover_text(t.get(id))
                        .clicked()
                };
                if button(
                    ui,
                    has_doc,
                    texts::SAVE,
                    format!("{} (Ctrl+S)", t.get(texts::SAVE)),
                ) {
                    actions.extend(self.save(None));
                }
                ui.separator();
                let hint = |id, command: &Option<String>, keys: &str| match command {
                    Some(command) => format!("{} ({command}) - {keys}", t.get(id)),
                    None => format!("{} - {keys}", t.get(id)),
                };
                if button(
                    ui,
                    undo.is_some(),
                    texts::UNDO,
                    hint(texts::UNDO, &undo, "Ctrl+Z"),
                ) {
                    actions.extend(self.undo());
                }
                if button(
                    ui,
                    redo.is_some(),
                    texts::REDO,
                    hint(texts::REDO, &redo, "Ctrl+Y"),
                ) {
                    actions.extend(self.redo());
                }
                ui.separator();
                if self.mode == EditorMode::Objects {
                    self.place_tools(ui);
                    ui.separator();
                }
                let start = format!("{} (F5)", t.get(texts::START_TEST_PLAY));
                if button(ui, has_doc, texts::TEST_PLAY, start) {
                    actions.push(Action::StartTestPlay(self.test_slot));
                }
                let check = crate::check_panel::ids::CHECK_LEVEL;
                if button(ui, has_doc, check, format!("{} (F7)", t.get(check))) {
                    self.run_check();
                }
            });
        });
        actions
    }

    /// The right bar while editing: the outliner above the details of the selection (nothing without a document).
    fn right_bar(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        if self.doc.is_none() {
            return Vec::new();
        }
        let mut actions = Vec::new();
        egui::Panel::right(RIGHT_BAR)
            .default_size(RIGHT_BAR_WIDTH)
            .show(ui, |ui| {
                // The outliner takes the upper part of the bar, the details the rest; the divider between them drags.
                let height = ui.available_height();
                egui::Panel::top("outliner")
                    .resizable(true)
                    .default_size(height * 0.5)
                    .size_range(120.0..=(height - 120.0).max(120.0))
                    .show(ui, |ui| {
                        actions.extend(crate::outliner::show(self, ui));
                        // The panel keeps the size of its content: without rows (an empty level) it would shrink
                        // to the message and stay that small when rows come.
                        ui.set_min_height(ui.max_rect().height());
                    });
                actions.extend(crate::details::show(self, ui));
            });
        actions
    }

    /// Text ID of the camera the status line names: the free or the game camera of the map while a level is edited,
    /// none without a level or during a test play (the match has its own camera).
    pub fn status_camera(&self) -> Option<i32> {
        if self.doc.is_none() || self.test.is_some() {
            return None;
        }
        Some(if self.free_camera {
            texts::FREE_CAMERA
        } else {
            texts::GAME_CAMERA
        })
    }

    fn status_line(&mut self, ui: &mut egui::Ui) {
        let t = self.texts;
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(camera) = self.status_camera() {
                    ui.label(t.get(camera));
                    ui.separator();
                }
                if let Some(status) = &self.status {
                    ui.label(status);
                }
            });
        });
    }

    fn level_panel(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let (Some(doc), Some(level)) = (&self.doc, &self.level) else {
            return Vec::new();
        };
        let t = self.texts;
        let mut player_command = None;
        let mut water_input = None;
        let mut walkability_clicked = false;
        let water_edit = self.water_edit;
        let textures: Vec<(u32, String)> = doc
            .project_textures()
            .values()
            .map(|texture| (texture.guid, texture.name.clone()))
            .collect();
        let placing_start = self.players.placing_start;
        let origin = match doc.origin() {
            Origin::Original(path) => t.fill(texts::ORIGINAL_LEVEL, &[path]),
            Origin::Own(_) => t.get(texts::OWN_LEVEL),
            Origin::New => t.get(crate::new_level::ids::NOT_SAVED_YET),
        };
        let level_name = self.level_name(doc);
        egui::Panel::left("level")
            .default_size(300.0)
            .show(ui, |ui| {
                // The swatches of the tint palette wrap before the bar of the panel.
                scroll_bar_beside_content(ui);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading(t.get(texts::LEVEL));
                    egui::Grid::new("level_info").num_columns(2).show(ui, |ui| {
                        ui.label(t.get(texts::NAME));
                        ui.strong(&level_name);
                        ui.end_row();
                    });
                    ui.label(origin);
                    if doc.is_modified() {
                        ui.colored_label(ui.visuals().warn_fg_color, t.get(texts::UNSAVED_STATUS));
                    }
                    ui.separator();
                    // The editor mode terrain shows its tools here instead of the players.
                    match self.mode {
                        EditorMode::Terrain => {
                            crate::terrain::section(
                                ui,
                                t,
                                &mut self.terrain_tools,
                                &mut self.texture_palette,
                                &self.vfs,
                                crate::terrain::Palettes {
                                    textures: doc.project_textures(),
                                    colors: doc.project_colors(),
                                },
                            );
                            ui.add_space(4.0);
                            walkability_clicked =
                                crate::walkability::section(ui, t, &mut self.walkability.shown);
                        }
                        _ => {
                            player_command =
                                players::section(ui, t, &level.players, &mut self.players);
                        }
                    }
                    ui.separator();
                    water_input =
                        crate::water::section(ui, t, &doc.terrain().params, &textures, water_edit);
                    ui.separator();
                    ui.heading(t.get(texts::FILES));
                    egui::Grid::new("files").striped(true).show(ui, |ui| {
                        for file in level.files() {
                            ui.label(&file.name);
                            ui.label(format!("{} B", file.size));
                            ui.end_row();
                        }
                    });
                    if let Some(dir) = self.vfs.user_levels_dir() {
                        ui.separator();
                        ui.small(t.fill(texts::USER_FOLDER, &[&dir.display().to_string()]));
                    }
                });
            });
        if walkability_clicked {
            self.refresh_walkability();
        }
        // Setting a start position on the map ends placing.
        if self.players.placing_start.is_some() && self.players.placing_start != placing_start {
            self.cancel_placing();
        }
        let mut actions = match player_command {
            Some(command) => self.execute(command),
            None => Vec::new(),
        };
        actions.extend(match water_input {
            Some(crate::water::WaterInput::Edit(field, value)) => self.edit_water(field, value),
            Some(crate::water::WaterInput::Finish) => self.finish_water_edit(),
            Some(crate::water::WaterInput::Execute(command)) => self.execute(command),
            None => Vec::new(),
        });
        actions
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
        let hint = match doc.origin() {
            Origin::Original(_) => Some(texts::ORIGINAL_NEEDS_NAME),
            Origin::New => Some(crate::new_level::ids::NEW_NEEDS_NAME),
            Origin::Own(_) => None,
        };
        let mut save = false;
        let mut close = false;
        let response = egui::Modal::new(egui::Id::new("save_as")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading(t.get(texts::SAVE_LEVEL_AS));
            if let Some(hint) = hint {
                ui.label(t.get(hint));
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
        if self.unsaved.is_none() {
            return Vec::new();
        }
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
        choice.map_or_else(Vec::new, |choice| self.answer_unsaved(choice))
    }
}

/// The scroll areas in `ui` give their bar room of its own while it shows: egui's floating bar lies over the content
/// by default, so wrapped rows (the swatches of the tint palette) would run under it. The bar keeps its floating look.
fn scroll_bar_beside_content(ui: &mut egui::Ui) {
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.floating_allocated_width =
        scroll.bar_inner_margin + scroll.bar_width + scroll.bar_outer_margin;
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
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

#[cfg(test)]
mod scroll_bar_tests {
    /// Right edge and width of the content of a vertical scroll area of `rows` rows in a window 300 x 200 points
    /// after three passes, and the right edge of the window; `beside` gives the bar room of its own.
    fn content(rows: usize, beside: bool) -> (f32, f32, f32) {
        let ctx = egui::Context::default();
        let mut measured = (0.0, 0.0, 0.0);
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(300.0, 200.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                if beside {
                    super::scroll_bar_beside_content(ui);
                }
                let outer = ui.max_rect().right();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let width = ui.available_width();
                    measured = (ui.max_rect().left() + width, width, outer);
                    for _ in 0..rows {
                        ui.label("row");
                    }
                });
            });
            output.textures_delta.clear();
        }
        measured
    }

    /// With the bar beside the content, content that scrolls ends left of the bar (rows of swatches wrap before it);
    /// content that does not scroll keeps the whole width.
    #[test]
    fn content_that_scrolls_ends_left_of_the_bar() {
        let scroll = egui::style::ScrollStyle::default();
        let (right, _, outer) = content(50, true);
        let bar_left = outer - scroll.bar_outer_margin - scroll.bar_width;
        assert!(right <= bar_left, "content to {right}, bar from {bar_left}");

        // Without the setting the content runs under the floating bar.
        let (right, _, _) = content(50, false);
        assert!(right > bar_left, "{right}");

        let (_, short, _) = content(2, true);
        let (_, without, _) = content(2, false);
        assert_eq!(short, without);
    }
}

#[cfg(test)]
mod status_line_tests {
    use crate::test_play::TestStatus;
    use crate::testkit::river;
    use crate::texts;

    /// A running test play as the host mirrors it.
    fn running() -> TestStatus {
        TestStatus {
            slot: 0,
            kind: opennml_document::TestPlayKind::Map,
            paused: false,
            speed: 10,
            fog_off: false,
            steps: 0,
            checksum: 0,
            slots: Vec::new(),
            texture: egui::TextureId::Managed(0),
        }
    }

    /// While editing the status line names the camera of the map; a test play has its own camera, so the line names
    /// none, and after the test play the camera of the map shows again.
    #[test]
    fn the_status_line_names_the_camera_of_the_map_only_while_editing() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        editor.free_camera = true;
        assert_eq!(editor.status_camera(), Some(texts::FREE_CAMERA));
        editor.test = Some(running());
        assert_eq!(editor.status_camera(), None);
        editor.test = None;
        assert_eq!(editor.status_camera(), Some(texts::FREE_CAMERA));
        editor.free_camera = false;
        assert_eq!(editor.status_camera(), Some(texts::GAME_CAMERA));
        editor.doc = None;
        assert_eq!(editor.status_camera(), None);
    }
}

#[cfg(test)]
mod duplicate_tests {
    use std::collections::BTreeSet;

    use crate::testkit::river;

    /// Ground offset `[dx, dz]` of the copy of an object duplicated from the surface while the camera of the map looks
    /// along `forward` on the ground (`None`: no map view); `None` without the corpus.
    fn offset_of_copy(forward: Option<[f32; 2]>) -> Option<[f32; 2]> {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = river(dir.path())?;
        editor.camera_forward = forward;
        let original = editor.level.as_ref().unwrap().objects()[10].clone();
        editor.selection = BTreeSet::from([original.id]);
        editor.duplicate_selection();
        let copy = editor.selection.first().copied().unwrap();
        assert_ne!(copy, original.id);
        let copy = editor.level.as_ref().unwrap().object(copy).unwrap();
        Some([
            copy.position[0] - original.position[0],
            copy.position[2] - original.position[2],
        ])
    }

    fn assert_near(offset: [f32; 2], expected: [f32; 2]) {
        let near = (offset[0] - expected[0]).abs() < 0.05 && (offset[1] - expected[1]).abs() < 0.05;
        assert!(near, "{offset:?}, expected {expected:?}");
    }

    /// A copy stands a little to the right of its original and toward the camera, so it shows diagonally below the
    /// original on the screen whichever way the camera looks; without a map view as seen from the camera a level
    /// starts with.
    #[test]
    fn a_copy_stands_diagonally_toward_the_camera() {
        // Looking along +z the right is +x and the camera is toward -z.
        let Some(offset) = offset_of_copy(Some([0.0, 1.0])) else {
            return;
        };
        assert_near(offset, [48.0, -48.0]);
        // Looking along +x the right is -z and the camera is toward -x.
        assert_near(offset_of_copy(Some([1.0, 0.0])).unwrap(), [-48.0, -48.0]);
        // Looking along -z: right is -x, the camera toward +z.
        assert_near(offset_of_copy(Some([0.0, -1.0])).unwrap(), [-48.0, 48.0]);
        // The camera of a level start looks along (10026, 10381) on the ground.
        assert_near(offset_of_copy(None).unwrap(), [1.18, -67.87]);
    }
}
