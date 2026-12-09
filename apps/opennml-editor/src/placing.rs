//! Placing from the toolbar: "+ Place" opens the place menu (a search field, then nation, category and type as
//! submenus; hovering a type shows its model). Choosing a type starts placing: the toolbar shows the type and an ×,
//! R and Shift+R set the rotation, and one click on the map places one object with the active owner, selects it and
//! ends placing. Escape, a right-click, the × and a dialog end placing without a command. Start positions are set
//! from the player slots of the level panel.

use std::collections::BTreeSet;

use opennml_document::owner::{NEUTRAL, SLOTS};
use opennml_document::{Command, Document, EntryKind, PaletteEntry};

use crate::editor::{Action, Editor};
use crate::preview;
use crate::texts::{self, Texts};

/// Own texts of placing and the active owner: 99 730-99 779.
pub mod ids {
    pub const PLACE: i32 = 99_730;
    pub const SEARCH: i32 = 99_731;
    /// `%s`: the type.
    pub const PLACING: i32 = 99_732;
    pub const CANCEL_PLACING: i32 = 99_733;
    pub const ACTIVE_OWNER: i32 = 99_734;
    pub const ACTIVE_OWNER_HINT: i32 = 99_735;
    pub const NO_TYPE_FOUND: i32 = 99_736;
    /// `%d`: number of types not shown.
    pub const MORE_TYPES: i32 = 99_737;
}

/// Types the search of the place menu lists at most.
const MAX_FOUND: usize = 40;

/// The placing mode: the type the next click on the map places, and its rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placing {
    /// Object type (GUID of the palette).
    pub guid: u32,
    /// Rotation about the vertical axis in degrees (0-359), set with R and Shift+R.
    pub rotation_deg: f32,
}

/// State of the place menu between passes.
#[derive(Debug, Clone, Default)]
pub struct PlaceMenu {
    pub search: String,
    /// Type under the pointer in the menu in the last pass (its model is the preview).
    pub hovered: Option<u32>,
    /// Texture with the model of [`Editor::preview_model`], set by the host ([`crate::preview::ModelPreview`]).
    pub preview: Option<egui::TextureId>,
}

/// The types of one nation in the place menu (`None`: types without nation), by category; types outside all
/// folders have the category `""`.
#[derive(Debug)]
pub struct NationMenu<'a> {
    pub nation: Option<&'a str>,
    pub categories: Vec<(&'a str, Vec<&'a PaletteEntry>)>,
}

/// The submenus of the place menu: every entry of the palette but the start position (set from the player slots),
/// by nation and category in palette order.
pub fn menu_tree(entries: &[PaletteEntry]) -> Vec<NationMenu<'_>> {
    let mut tree: Vec<NationMenu> = Vec::new();
    for entry in entries
        .iter()
        .filter(|e| e.kind != EntryKind::StartPosition)
    {
        let nation = entry.nation.as_deref();
        let index = match tree.iter().position(|n| n.nation == nation) {
            Some(index) => index,
            None => {
                tree.push(NationMenu {
                    nation,
                    categories: Vec::new(),
                });
                tree.len() - 1
            }
        };
        let categories = &mut tree[index].categories;
        match categories.iter_mut().find(|(c, _)| *c == entry.category) {
            Some((_, list)) => list.push(entry),
            None => categories.push((&entry.category, vec![entry])),
        }
    }
    tree
}

/// The types the search `text` finds: name, category or GUID contain it (any case); no start position.
pub fn search<'a>(entries: &'a [PaletteEntry], text: &str) -> Vec<&'a PaletteEntry> {
    let text = text.trim().to_lowercase();
    entries
        .iter()
        .filter(|e| e.kind != EntryKind::StartPosition)
        .filter(|e| {
            e.name.to_lowercase().contains(&text)
                || e.category.to_lowercase().contains(&text)
                || e.guid.to_string().contains(&text)
        })
        .collect()
}

/// Owner a placed object of type `entry` gets: the active owner; types of a neutral folder (nature, animals,
/// resources ...) and ambient effects stay neutral.
fn placed_owner(entry: &PaletteEntry, active: i32) -> i32 {
    if entry.neutral || entry.kind == EntryKind::Ambient {
        NEUTRAL
    } else {
        active
    }
}

impl Editor {
    /// Starts placing type `guid` with its default rotation; ends setting a start position. `false` (nothing
    /// changes) without a document, for a type the palette does not have and for the start position.
    pub fn choose_type(&mut self, guid: u32) -> bool {
        let Some(entry) = self.doc.as_ref().and_then(|doc| doc.palette().get(guid)) else {
            return false;
        };
        if entry.kind == EntryKind::StartPosition {
            return false;
        }
        let rotation_deg = entry
            .default_rotation_y
            .to_degrees()
            .round()
            .rem_euclid(360.0);
        self.placing = Some(Placing { guid, rotation_deg });
        self.players.placing_start = None;
        true
    }

    /// Ends placing without a command (Escape, ×, a dialog).
    pub fn cancel_placing(&mut self) {
        self.placing = None;
    }

    /// A right-click on the map (without turning the view): ends placing, or else setting a start position.
    pub fn right_click_on_map(&mut self) {
        if self.placing.take().is_none() {
            self.players.placing_start = None;
        }
    }

    /// Turns the object to be placed by `degrees` (R, Shift+R).
    pub fn turn_placing(&mut self, degrees: f32) {
        if let Some(placing) = &mut self.placing {
            placing.rotation_deg = (placing.rotation_deg + degrees).rem_euclid(360.0);
        }
    }

    /// Places the chosen type at the ground position `(x, z)` with the active owner and the rotation set, as one
    /// command; the new object becomes the selection and placing ends. A refused command keeps placing (the status
    /// line tells why).
    pub fn place_at(&mut self, x: f32, z: f32) -> Vec<Action> {
        let (Some(doc), Some(placing)) = (&self.doc, self.placing) else {
            return Vec::new();
        };
        let Some(entry) = doc.palette().get(placing.guid) else {
            self.placing = None;
            return Vec::new();
        };
        let command = Command::PlaceObject {
            guid: entry.guid,
            x,
            z,
            rotation_y: placing.rotation_deg.to_radians(),
            owner: placed_owner(entry, self.active_owner),
        };
        let actions = self.execute(command);
        if actions.is_empty() {
            return actions;
        }
        if let Some(id) = self.doc.as_ref().and_then(Document::last_created) {
            self.selection = BTreeSet::from([id]);
        }
        self.placing = None;
        actions
    }

    /// What the active owner can be: the slots with a player (ascending), then neutral.
    pub fn owner_choices(&self) -> Vec<i32> {
        let mut slots: Vec<i32> = self
            .level
            .as_ref()
            .map(|level| level.players.infos().map(|p| p.slot).collect())
            .unwrap_or_default();
        slots.sort_unstable();
        slots.push(NEUTRAL);
        slots
    }

    /// Makes `owner` the active owner if it is a slot with a player or neutral.
    pub fn set_active_owner(&mut self, owner: i32) -> bool {
        let fits = self.owner_choices().contains(&owner);
        if fits {
            self.active_owner = owner;
        }
        fits
    }

    /// The active owner for a level just opened: the first slot with a player, neutral without players.
    pub(crate) fn reset_active_owner(&mut self) {
        self.active_owner = self.owner_choices()[0];
    }

    /// After a change of the document: an active owner whose slot has no player anymore falls to neutral.
    pub(crate) fn keep_active_owner(&mut self) {
        if !self.owner_choices().contains(&self.active_owner) {
            self.active_owner = NEUTRAL;
        }
    }

    /// Model for the preview (normalized VFS path): of the type under the pointer in the place menu, else of the type
    /// being placed.
    pub fn preview_model(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        let guid = self.place_menu.hovered.or(self.placing.map(|p| p.guid))?;
        Some(doc.palette().get(guid)?.model.clone())
    }

    /// Name of an owner in the toolbar: the slot with the nation of its player, or neutral.
    fn owner_label(&self, owner: i32) -> String {
        let t = self.texts;
        if !SLOTS.contains(&owner) {
            return t.get(texts::NEUTRAL_NAME);
        }
        let slot = t.fill(texts::SLOT_NUMBER, &[&owner.to_string()]);
        let nation = self
            .level
            .as_ref()
            .and_then(|level| level.players.infos().find(|p| p.slot == owner))
            .map(|p| p.nation.clone());
        match nation {
            Some(nation) => format!("{slot} ({nation})"),
            None => slot,
        }
    }

    /// The part of the toolbar for placing: "+ Place" with its menu, the active owner in the color of its slot, and
    /// while placing the type with its rotation and an ×.
    pub(crate) fn place_tools(&mut self, ui: &mut egui::Ui) {
        let t = self.texts;
        let place = format!("+ {}", t.get(ids::PLACE));
        let Editor {
            doc: Some(doc),
            place_menu,
            ..
        } = self
        else {
            ui.add_enabled(false, egui::Button::new(place));
            return;
        };
        place_menu.hovered = None;
        let mut chosen = None;
        let config = egui::containers::menu::MenuConfig::new()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let (response, _) =
            egui::containers::menu::MenuButton::from_button(egui::Button::new(place))
                .config(config)
                .ui(ui, |ui| {
                    menu_contents(ui, t, doc.palette().entries(), place_menu, &mut chosen);
                });
        response.on_hover_text(t.get(texts::CHOOSE_TYPE));
        if let Some(guid) = chosen {
            self.choose_type(guid);
        }
        self.active_owner_field(ui);
        let Some(placing) = self.placing else {
            return;
        };
        let Some(entry) = self
            .doc
            .as_ref()
            .and_then(|doc| doc.palette().get(placing.guid))
        else {
            return;
        };
        ui.separator();
        let name = format!("{} ({})", entry.name, entry.guid);
        let preview = self.place_menu.preview;
        ui.label(egui::RichText::new(t.fill(ids::PLACING, &[&name])).strong())
            .on_hover_ui(|ui| {
                preview_image(ui, t, preview);
                ui.label(t.get(texts::PLACE_HINT));
            });
        // A neutral type does not get the active owner.
        if placed_owner(entry, self.active_owner) != self.active_owner {
            ui.weak(format!("({})", t.get(texts::NEUTRAL_NAME)))
                .on_hover_text(t.get(ids::ACTIVE_OWNER_HINT));
        }
        ui.label(format!("{}°", placing.rotation_deg))
            .on_hover_text(t.get(texts::ROTATION));
        if ui
            .small_button("×")
            .on_hover_text(t.get(ids::CANCEL_PLACING))
            .clicked()
        {
            self.cancel_placing();
        }
    }

    /// The choice of the active owner, each owner in the color of its slot.
    fn active_owner_field(&mut self, ui: &mut egui::Ui) {
        let t = self.texts;
        let colored = |owner: i32, text: String| {
            let [r, g, b, _] = opennml_world::markers::marker_color(owner);
            egui::RichText::new(text)
                .strong()
                .color(egui::Color32::from_rgb(r, g, b))
        };
        let mut choice = self.active_owner;
        ui.label(t.get(ids::ACTIVE_OWNER));
        egui::ComboBox::from_id_salt("active_owner")
            .selected_text(colored(choice, self.owner_label(choice)))
            .show_ui(ui, |ui| {
                for owner in self.owner_choices() {
                    let label = colored(owner, self.owner_label(owner));
                    ui.selectable_value(&mut choice, owner, label);
                }
            })
            .response
            .on_hover_text(t.get(ids::ACTIVE_OWNER_HINT));
        if choice != self.active_owner {
            self.set_active_owner(choice);
        }
    }
}

/// The place menu: the search field, then the types found, or nation, category and type as submenus. A click on a
/// type chooses it and closes the menu.
fn menu_contents(
    ui: &mut egui::Ui,
    t: Texts,
    entries: &[PaletteEntry],
    menu: &mut PlaceMenu,
    chosen: &mut Option<u32>,
) {
    ui.set_min_width(220.0);
    let field = ui.add(
        egui::TextEdit::singleline(&mut menu.search)
            .hint_text(t.get(ids::SEARCH))
            .desired_width(220.0),
    );
    // The search field takes the keys while the menu is open and nothing else has them.
    if ui.memory(|m| m.focused().is_none()) {
        field.request_focus();
    }
    ui.separator();
    if !menu.search.trim().is_empty() {
        let found = search(entries, &menu.search);
        if found.is_empty() {
            ui.weak(t.get(ids::NO_TYPE_FOUND));
        }
        egui::ScrollArea::vertical()
            .max_height(480.0)
            .show(ui, |ui| {
                for entry in found.iter().take(MAX_FOUND) {
                    type_button(ui, t, entry, true, menu, chosen);
                }
            });
        if found.len() > MAX_FOUND {
            let more = (found.len() - MAX_FOUND).to_string();
            ui.weak(t.fill(ids::MORE_TYPES, &[&more]));
        }
        return;
    }
    for nation in menu_tree(entries) {
        let count: usize = nation.categories.iter().map(|(_, list)| list.len()).sum();
        let label = nation
            .nation
            .map_or_else(|| t.get(texts::NO_NATION), str::to_string);
        ui.menu_button(format!("{label} ({count})"), |ui| {
            for (category, list) in &nation.categories {
                if category.is_empty() {
                    type_list(ui, t, list, menu, chosen);
                    continue;
                }
                ui.menu_button(format!("{category} ({})", list.len()), |ui| {
                    type_list(ui, t, list, menu, chosen);
                });
            }
        });
    }
}

/// The types of one category, scrolling if they are many.
fn type_list(
    ui: &mut egui::Ui,
    t: Texts,
    list: &[&PaletteEntry],
    menu: &mut PlaceMenu,
    chosen: &mut Option<u32>,
) {
    egui::ScrollArea::vertical()
        .max_height(560.0)
        .show(ui, |ui| {
            for entry in list {
                type_button(ui, t, entry, false, menu, chosen);
            }
        });
}

/// One type of the place menu (with its nation and category in the search); hovering shows its model.
fn type_button(
    ui: &mut egui::Ui,
    t: Texts,
    entry: &PaletteEntry,
    with_group: bool,
    menu: &mut PlaceMenu,
    chosen: &mut Option<u32>,
) {
    let mut label = format!("{} ({})", entry.name, entry.guid);
    if with_group {
        let group: Vec<&str> = entry
            .nation
            .as_deref()
            .into_iter()
            .chain((!entry.category.is_empty()).then_some(entry.category.as_str()))
            .collect();
        if !group.is_empty() {
            label = format!("{label} - {}", group.join("/"));
        }
    }
    let response = ui.button(label);
    if response.hovered() {
        menu.hovered = Some(entry.guid);
    }
    let preview = menu.preview;
    let response = response.on_hover_ui(|ui| {
        preview_image(ui, t, preview);
        if entry.kind == EntryKind::Ambient {
            ui.weak(t.get(texts::AMBIENT_EFFECT));
        }
    });
    if response.clicked() {
        *chosen = Some(entry.guid);
        ui.close();
    }
}

/// The model preview, or "No preview" while it loads or if the type has none.
fn preview_image(ui: &mut egui::Ui, t: Texts, texture: Option<egui::TextureId>) {
    let edge = preview::SIZE as f32 / 2.0;
    match texture {
        Some(id) => {
            ui.image(egui::load::SizedTexture::new(id, [edge, edge]));
        }
        None => {
            ui.allocate_ui(egui::vec2(edge, edge), |ui| {
                ui.centered_and_justified(|ui| ui.weak(t.get(texts::NO_PREVIEW)));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use opennml_document::owner::NEUTRAL;
    use opennml_document::{Command, EntryKind, Origin};
    use opennml_rda::{GameVersion, Vfs};

    use crate::editor::{Action, Editor};
    use crate::texts::Texts;

    const RIVER: &str = "data/levels/multiplayer/[2players]-tintebariver.lvl";

    /// An editor on the original installation with a user levels folder in `dir`; `None` without the corpus.
    fn editor(dir: &std::path::Path) -> Option<Editor> {
        let game = opennml_rda::testutil::corpus_game_dir()?;
        let mut vfs = Vfs::open_game_dir(&game).unwrap();
        vfs.mount_user_levels(dir.join("levels"));
        let texts = Texts {
            version: GameVersion::English,
        };
        Some(Editor::new(
            vfs,
            texts,
            &crate::view::view_options(0).language_tag,
        ))
    }

    /// The editor with the river level open.
    fn river(dir: &std::path::Path) -> Option<Editor> {
        let mut editor = editor(dir)?;
        editor.open(&Origin::Original(RIVER.into())).unwrap();
        Some(editor)
    }

    /// One pass of the surface without window and GPU, with `events` as input.
    fn pass(editor: &mut Editor, events: Vec<egui::Event>) -> Vec<Action> {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 1000.0),
            )),
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(input, |ui| actions.extend(editor.ui(ui)));
        // No renderer takes the font textures.
        output.textures_delta.clear();
        actions
    }

    /// A key pressed with `modifiers`.
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// The player slots of the open level in file order.
    fn slots(editor: &Editor) -> Vec<i32> {
        editor
            .doc
            .as_ref()
            .unwrap()
            .players()
            .iter()
            .map(|p| p.slot)
            .collect()
    }

    /// A type of a nation (not neutral) without a default rotation.
    fn unit_type(editor: &Editor) -> u32 {
        let doc = editor.doc.as_ref().unwrap();
        doc.palette()
            .entries()
            .iter()
            .find(|e| {
                e.kind == EntryKind::Object
                    && e.nation.is_some()
                    && !e.neutral
                    && e.default_rotation_y == 0.0
            })
            .expect("a unit type")
            .guid
    }

    /// A ground point of the level: next to its first object that is not a start position.
    fn ground(editor: &Editor) -> (f32, f32) {
        let doc = editor.doc.as_ref().unwrap();
        let object = doc
            .objects()
            .into_iter()
            .find(|o| o.guid != opennml_document::START_POSITION_GUID)
            .unwrap();
        (object.position[0] + 40.0, object.position[2] + 40.0)
    }

    /// Choosing a type and clicking on the map places exactly one object with the active owner and the rotation set
    /// with R; it is selected afterwards and placing has ended, so a second click places nothing.
    #[test]
    fn a_click_places_one_object_with_the_active_owner_and_selects_it() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let slots = slots(&editor);
        assert_eq!(editor.active_owner, slots[0], "first slot with a player");
        assert!(editor.set_active_owner(slots[1]));
        let guid = unit_type(&editor);
        let before = editor.doc.as_ref().unwrap().objects().len();

        assert!(editor.choose_type(guid));
        assert_eq!(editor.placing.map(|p| p.guid), Some(guid));
        // R turns the object to be placed, not the selection; no command.
        assert!(pass(&mut editor, vec![key(egui::Key::R, egui::Modifiers::NONE)]).is_empty());
        assert_eq!(editor.placing.map(|p| p.rotation_deg), Some(15.0));
        assert_eq!(editor.doc.as_ref().unwrap().next_undo(), None);

        let (x, z) = ground(&editor);
        assert_eq!(editor.place_at(x, z), [Action::ObjectsChanged]);
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.objects().len(), before + 1);
        let id = doc.last_created().unwrap();
        let placed = doc.object(id).unwrap();
        assert_eq!(placed.guid, guid);
        assert_eq!(placed.owner, Some(slots[1]));
        assert!(
            (placed.rotation_y - 15f32.to_radians()).abs() < 1e-4,
            "{placed:?}"
        );
        assert!(matches!(doc.next_undo(), Some(Command::PlaceObject { .. })));
        assert_eq!(editor.selection, BTreeSet::from([id]));
        assert_eq!(editor.placing, None, "placing ended");

        assert!(editor.place_at(x + 50.0, z).is_empty());
        assert_eq!(editor.doc.as_ref().unwrap().objects().len(), before + 1);
    }

    /// Escape, a right-click on the map, the × and a dialog end placing without a command; the selection stays.
    #[test]
    fn placing_ends_without_a_command() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let guid = unit_type(&editor);
        let some = editor.doc.as_ref().unwrap().objects()[5].id;
        editor.selection = BTreeSet::from([some]);
        type End = fn(&mut Editor);
        let ways: [(&str, End); 4] = [
            ("escape", |editor| {
                let escape = key(egui::Key::Escape, egui::Modifiers::NONE);
                assert!(pass(editor, vec![escape]).is_empty());
            }),
            ("right-click", Editor::right_click_on_map),
            ("x", Editor::cancel_placing),
            ("dialog", Editor::show_open_dialog),
        ];
        for (way, end) in ways {
            assert!(editor.choose_type(guid), "{way}");
            end(&mut editor);
            assert_eq!(editor.placing, None, "{way}");
            assert_eq!(editor.selection, BTreeSet::from([some]), "{way}");
            let doc = editor.doc.as_ref().unwrap();
            assert_eq!(doc.next_undo(), None, "{way}");
            assert!(!doc.is_modified(), "{way}");
        }
        // The click after it selects again instead of placing.
        let (x, z) = ground(&editor);
        assert!(editor.place_at(x, z).is_empty());
        // A second Escape clears the selection.
        editor.open_dialog = None;
        pass(
            &mut editor,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(editor.selection.is_empty());
        // The start position is not placed from the menu: it is set from the player slots.
        assert!(!editor.choose_type(opennml_document::START_POSITION_GUID));
        assert_eq!(editor.placing, None);
    }

    /// The active owner is a slot with a player or neutral; it falls to neutral when its slot is removed (from the
    /// surface or over the control channel) and is the first slot with a player again after opening a level.
    #[test]
    fn the_active_owner_falls_to_neutral_when_its_slot_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let slots = slots(&editor);
        let free = (0..8).find(|s| !slots.contains(s)).unwrap();
        assert!(!editor.set_active_owner(free), "a slot without player");
        assert!(!editor.set_active_owner(9));
        assert_eq!(editor.active_owner, slots[0]);
        assert_eq!(editor.owner_choices().last(), Some(&NEUTRAL));

        editor.execute(Command::RemovePlayer { slot: slots[1] });
        assert_eq!(editor.active_owner, slots[0], "another slot was removed");
        editor.undo();
        assert!(editor.set_active_owner(slots[1]));
        editor.execute(Command::RemovePlayer { slot: slots[1] });
        assert_eq!(editor.active_owner, NEUTRAL);
        // Undo brings the player back, the active owner stays neutral.
        editor.undo();
        assert_eq!(editor.active_owner, NEUTRAL);

        // Over the control channel.
        assert!(editor.set_active_owner(slots[1]));
        let line = serde_json::json!({"id": 1, "cmd": "editor_command",
            "command": {"op": "remove_player", "slot": slots[1]}});
        let request: opennml_control::Request = serde_json::from_value(line).unwrap();
        crate::control::execute(&mut editor, request.command).unwrap();
        assert_eq!(editor.active_owner, NEUTRAL);

        // A placed object of a nation gets neutral now.
        assert!(editor.choose_type(unit_type(&editor)));
        let (x, z) = ground(&editor);
        editor.place_at(x, z);
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(
            doc.object(doc.last_created().unwrap()).unwrap().owner,
            Some(NEUTRAL)
        );

        editor.open(&Origin::Original(RIVER.into())).unwrap();
        assert_eq!(editor.active_owner, slots[0]);
    }

    /// The submenus of the place menu reach every type of the palette once, the start position aside; the search
    /// finds types by name (any case), category or GUID.
    #[test]
    fn the_place_menu_reaches_every_type_but_the_start_position() {
        let dir = tempfile::tempdir().unwrap();
        let Some(editor) = river(dir.path()) else {
            return;
        };
        let entries = editor.doc.as_ref().unwrap().palette().entries();
        let reached: Vec<u32> = super::menu_tree(entries)
            .iter()
            .flat_map(|n| n.categories.iter().flat_map(|(_, list)| list.iter()))
            .map(|e| e.guid)
            .collect();
        let expected: Vec<u32> = entries
            .iter()
            .filter(|e| e.kind != EntryKind::StartPosition)
            .map(|e| e.guid)
            .collect();
        assert!(expected.len() > 100, "{}", expected.len());
        assert_eq!(reached, expected, "every type once, in palette order");
        let ambient: Vec<u32> = entries
            .iter()
            .filter(|e| e.kind == EntryKind::Ambient)
            .map(|e| e.guid)
            .collect();
        assert!(!ambient.is_empty() && ambient.iter().all(|g| reached.contains(g)));

        let palm = super::search(entries, "PALME");
        assert!(!palm.is_empty());
        assert!(palm.iter().all(|e| e.name.to_lowercase().contains("palme")));
        assert_eq!(super::search(entries, " palme "), palm);
        let by_guid = super::search(entries, &expected[0].to_string());
        assert!(by_guid.iter().any(|e| e.guid == expected[0]));
        let start = opennml_document::START_POSITION_GUID.to_string();
        assert!(
            super::search(entries, &start)
                .iter()
                .all(|e| e.kind != EntryKind::StartPosition)
        );
    }

    /// Every text of the place menu and the active owner exists in both languages.
    #[test]
    fn every_place_menu_text_exists_in_both_languages() {
        for version in [GameVersion::German, GameVersion::English] {
            for id in super::ids::PLACE..=super::ids::MORE_TYPES {
                assert!(
                    opennml_ui::own_texts::text(id, version).is_some(),
                    "{id} {version:?}"
                );
            }
        }
        let german = Texts {
            version: GameVersion::German,
        };
        assert_eq!(
            german.fill(super::ids::PLACING, &["Palme (4203)"]),
            "Platzieren: Palme (4203)"
        );
        assert_eq!(
            german.fill(super::ids::MORE_TYPES, &["12"]),
            "12 weitere - Suche verfeinern."
        );
    }

    /// `state` of the control channel names the active owner, the placing mode and the selection.
    #[test]
    fn the_state_names_active_owner_placing_and_selection() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let state = |editor: &mut Editor| {
            let request: opennml_control::Request =
                serde_json::from_value(serde_json::json!({"id": 1, "cmd": "state"})).unwrap();
            crate::control::execute(editor, request.command)
                .unwrap()
                .value
        };
        let value = state(&mut editor);
        assert_eq!(value["active_owner"], serde_json::Value::Null, "no level");
        assert_eq!(value["placing"], serde_json::Value::Null);

        editor.open(&Origin::Original(RIVER.into())).unwrap();
        let slots = slots(&editor);
        let guid = unit_type(&editor);
        let name = editor
            .doc
            .as_ref()
            .unwrap()
            .palette()
            .get(guid)
            .unwrap()
            .name
            .clone();
        assert!(editor.set_active_owner(slots[1]));
        assert!(editor.choose_type(guid));
        editor.turn_placing(-15.0);
        let value = state(&mut editor);
        assert_eq!(value["active_owner"], slots[1]);
        assert_eq!(
            value["placing"],
            serde_json::json!({"guid": guid, "name": name, "rotation": 345.0})
        );
        assert_eq!(value["selection"], serde_json::json!([]));

        let (x, z) = ground(&editor);
        editor.place_at(x, z);
        let id = editor.doc.as_ref().unwrap().last_created().unwrap();
        let value = state(&mut editor);
        assert_eq!(value["placing"], serde_json::Value::Null);
        assert_eq!(value["selection"], serde_json::json!([id]));
    }
}
