//! The details of the selection in the right bar: type, owner, position, rotation, script name and properties of the
//! selected objects. For several objects a value they share shows as it is, a value that differs as "—"
//! ([`Shared::Mixed`]); a change in the details is one command over all selected objects (one step of undo).
//! [`Editor::details`] gathers what the details show from the prepared view of the level, without egui.

use std::collections::BTreeMap;

use opennml_document::catalog::PropertyKind;
use opennml_document::owner::{OWNERS, SLOTS};
use opennml_document::{Command, NEUTRAL, ObjectId, START_POSITION_GUID};

use crate::editor::{Action, Editor, ROTATE_STEP};
use crate::texts::{self, Texts};

/// Texts of the details (own texts of the editor, `crates/opennml-ui/texts/*.txt`): 99 350-99 366 (properties and
/// owner), 99 620-99 659 and the causes of commands 99 820-99 849.
pub mod ids {
    pub const PROPERTIES: i32 = 99_350;
    /// `%s`: the player slot.
    pub const OWNER_SLOT: i32 = 99_351;
    /// `%s`: the default.
    pub const DEFAULT: i32 = 99_352;
    pub const NO_DEFAULT: i32 = 99_353;
    pub const RESET: i32 = 99_354;
    pub const SET: i32 = 99_355;
    pub const NO_PROPERTIES: i32 = 99_356;
    pub const SAME_TYPE: i32 = 99_357;
    pub const NOT_IN_CATALOG: i32 = 99_358;
    pub const READ_ONLY: i32 = 99_359;
    /// Hint under the details while a start position is selected.
    pub const START_POSITION_HINT: i32 = 99_360;
    /// Names of the commands of the details (undo, redo).
    pub const SET_PROPERTY: i32 = 99_361;
    pub const RESET_PROPERTY: i32 = 99_362;
    pub const SET_OWNER: i32 = 99_363;
    pub const VALUE: i32 = 99_364;
    pub const PROPERTY: i32 = 99_365;
    pub const DEFAULT_APPLIES: i32 = 99_366;
    pub const DETAILS: i32 = 99_620;
    pub const SELECT_HINT: i32 = 99_621;
    /// Name of the object property `CONFIG_GUID 1` (the type is in the level).
    pub const IN_LEVEL: i32 = 99_622;
    /// Names of the object properties `CONFIG_GUID 10` to `34`, in order (up to 99 647).
    pub const COST_FOOD: i32 = 99_623;
    /// Causes of a command that was not executed ([`opennml_document::CommandError`]).
    /// `%s`: the property, `%s`: the value.
    pub const INVALID_VALUE: i32 = 99_648;
    /// `%s`: the object.
    pub const START_POSITION_OWNER: i32 = 99_649;
    pub const NOTHING_TO_CHANGE: i32 = 99_650;
    /// `%s`: the text.
    pub const INVALID_TEXT: i32 = 99_651;
    /// `%s`: the slot.
    pub const SLOT_TAKEN: i32 = 99_652;
    /// `%s`: the slot.
    pub const NO_PLAYER: i32 = 99_653;
    pub const LAST_PLAYER: i32 = 99_654;
    /// `%s`: the type.
    pub const UNKNOWN_TYPE: i32 = 99_655;
    /// `%s`: the nation.
    pub const UNKNOWN_NATION: i32 = 99_656;
    /// `%s`: the object.
    pub const UNKNOWN_OBJECT: i32 = 99_657;
    pub const NOT_FINITE: i32 = 99_658;
    /// `%s`: the cause.
    pub const FORMAT_ERROR: i32 = 99_659;
    /// `%s`: the object.
    pub const DUPLICATE_START_POSITION: i32 = 99_820;
    pub const NO_OBJECTS: i32 = 99_821;
    /// `%s`: the object.
    pub const DUPLICATE_OBJECT: i32 = 99_822;
    pub const START_POSITION_BY_PLACE: i32 = 99_823;
    /// `%s`: the owner.
    pub const INVALID_OWNER: i32 = 99_824;
    /// `%s`: the slot.
    pub const INVALID_SLOT: i32 = 99_825;
    /// `%s`: the object, `%s`: the property.
    pub const UNKNOWN_PROPERTY: i32 = 99_826;
    /// `%s`: the player type.
    pub const UNKNOWN_KIND: i32 = 99_827;
}

/// A value of the selected objects: the same for all, or different between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shared<T> {
    Same(T),
    Mixed,
}

/// What the details show of the selection.
#[derive(Debug, Clone, PartialEq)]
pub struct Details {
    /// The selected objects that exist, in ID order.
    pub objects: Vec<ObjectId>,
    /// Object type (`OBJ_GUID`).
    pub guid: Shared<u32>,
    /// Owner: player slot or neutral ([`opennml_document::NEUTRAL`] also for an object without owner).
    pub owner: Shared<i32>,
    /// A start position is selected: the owner of a start position is its slot and cannot be set.
    pub start_position: bool,
    /// Position x, y, z in whole units as shown.
    pub position: [Shared<i32>; 3],
    /// Rotation about the vertical axis in whole degrees from 0 to 359 as shown.
    pub rotation: Shared<i32>,
    pub script_name: Shared<Option<String>>,
    /// The properties when all selected objects have the same type (`None` otherwise): those of the type and those
    /// the catalog does not know that every selected object has.
    pub properties: Option<Vec<PropertyDetail>>,
}

/// One property in the details.
#[derive(Debug, Clone, PartialEq)]
pub struct PropertyDetail {
    /// `CONFIG_GUID`.
    pub guid: u32,
    /// Label of the catalog (German, the data of the original) or the `CONFIG_LABEL` of the level.
    pub label: String,
    /// Kind and range; `None` for a property the catalog does not know for the type.
    pub kind: Option<PropertyKind>,
    /// Default of the type.
    pub default: Option<String>,
    /// Value set in the objects (`None`: the default applies).
    pub value: Shared<Option<String>>,
}

impl<T: PartialEq> Shared<T> {
    /// The shared value of `values`, `Mixed` if they differ; `None` without values.
    fn of(values: impl IntoIterator<Item = T>) -> Option<Self> {
        let mut values = values.into_iter();
        let first = values.next()?;
        Some(if values.all(|v| v == first) {
            Self::Same(first)
        } else {
            Self::Mixed
        })
    }

    /// The shared value, `None` if it differs.
    pub fn same(&self) -> Option<&T> {
        match self {
            Self::Same(value) => Some(value),
            Self::Mixed => None,
        }
    }
}

impl Editor {
    /// What the details show of the selection; `None` without a document or without a selected object.
    pub fn details(&self) -> Option<Details> {
        let level = self.level.as_ref()?;
        let objects: Vec<_> = self
            .selection
            .iter()
            .filter_map(|&id| level.object(id))
            .collect();
        let first = *objects.first()?;
        let guid = Shared::of(objects.iter().map(|o| o.guid))?;
        let properties = matches!(guid, Shared::Same(_)).then(|| {
            level
                .properties(first.id)
                .iter()
                .filter_map(|property| {
                    // The value of the property in every object; an object without it (unknown to the catalog)
                    // leaves the property out.
                    let values: Option<Vec<Option<String>>> = objects
                        .iter()
                        .map(|o| {
                            level
                                .properties(o.id)
                                .iter()
                                .find(|p| p.guid == property.guid)
                                .map(|p| p.value.clone())
                        })
                        .collect();
                    Some(PropertyDetail {
                        guid: property.guid,
                        label: property.label.clone(),
                        kind: property.kind.clone(),
                        default: property.default.clone(),
                        value: Shared::of(values?)?,
                    })
                })
                .collect()
        });
        let position =
            |axis: usize| Shared::of(objects.iter().map(|o| o.position[axis].round() as i32));
        Some(Details {
            objects: objects.iter().map(|o| o.id).collect(),
            guid,
            owner: Shared::of(objects.iter().map(|o| o.owner.unwrap_or(NEUTRAL)))?,
            start_position: objects.iter().any(|o| o.guid == START_POSITION_GUID),
            position: [position(0)?, position(1)?, position(2)?],
            rotation: Shared::of(objects.iter().map(|o| shown_degrees(o.rotation_y)))?,
            script_name: Shared::of(objects.iter().map(|o| o.script_name.clone()))?,
            properties,
        })
    }

    /// Sets the owner of the selected objects (one step).
    pub fn set_owner_of_selection(&mut self, owner: i32) -> Vec<Action> {
        let ids = self.selected();
        self.execute(Command::set_owner(ids, owner))
    }

    /// Turns every selected object to `degrees` about the vertical axis (one step); positive turns counterclockwise
    /// seen from above.
    pub fn set_rotation_of_selection(&mut self, degrees: f32) -> Vec<Action> {
        let rotation = degrees.to_radians().rem_euclid(std::f32::consts::TAU);
        let targets: Vec<_> = self
            .selected()
            .into_iter()
            .map(|id| (id, rotation))
            .collect();
        self.execute(Command::rotate_objects(targets))
    }

    /// Sets property `property` of the selected objects to `value` (one step).
    pub fn set_property_of_selection(&mut self, property: u32, value: String) -> Vec<Action> {
        let ids = self.selected();
        self.execute(Command::set_object_property(ids, property, value))
    }

    /// Resets property `property` of the selected objects to the default of their type (one step).
    pub fn reset_property_of_selection(&mut self, property: u32) -> Vec<Action> {
        let ids = self.selected();
        self.execute(Command::reset_object_property(ids, property))
    }

    /// The selected objects that exist.
    fn selected(&self) -> Vec<ObjectId> {
        self.details().map(|d| d.objects).unwrap_or_default()
    }
}

/// A rotation in radians as shown: whole degrees from 0 to 359.
fn shown_degrees(radians: f32) -> i32 {
    (radians.to_degrees().round() as i32).rem_euclid(360)
}

/// How the details show a value that differs between the selected objects.
const MIXED: &str = "\u{2014}";

/// Text of the value fields of the details as typed. A field follows the selection again when the value it started
/// from changes (command, undo, redo, agent) or another selection is shown.
#[derive(Debug, Clone, Default)]
pub struct DetailsPanel {
    /// The objects the fields belong to.
    objects: Vec<ObjectId>,
    rotation: Draft,
    properties: BTreeMap<u32, Draft>,
}

/// One value field: the value it started from (`None`: unset or differing), and the text as typed.
#[derive(Debug, Clone, Default)]
struct Draft {
    from: Option<String>,
    text: String,
}

impl Draft {
    /// The text of the field for the current `value`.
    fn follow(&mut self, value: Option<String>) -> &mut String {
        if self.from != value {
            self.text = value.clone().unwrap_or_default();
            self.from = value;
        }
        &mut self.text
    }
}

/// A change made in the details.
enum Change {
    Owner(i32),
    Rotation(f32),
    RotateBy(f32),
    Delete,
    Property(u32, String),
    Reset(u32),
}

/// The details of the selection into `ui` (the lower part of the right bar); a hint without a selection.
pub fn show(editor: &mut Editor, ui: &mut egui::Ui) -> Vec<Action> {
    let t = editor.texts;
    ui.heading(t.get(ids::DETAILS));
    let Some(details) = editor.details() else {
        editor.details_panel = DetailsPanel::default();
        ui.label(t.get(texts::NOTHING_SELECTED));
        ui.label(t.get(ids::SELECT_HINT));
        ui.add_space(4.0);
        ui.small(t.get(texts::EDIT_HINT));
        return Vec::new();
    };
    let type_name = match details.guid {
        Shared::Same(guid) => editor
            .level
            .as_ref()
            .and_then(|level| level.type_name(details.objects[0]))
            .map_or_else(|| guid.to_string(), |name| format!("{name} ({guid})")),
        Shared::Mixed => MIXED.to_string(),
    };
    let state = &mut editor.details_panel;
    if state.objects != details.objects {
        *state = DetailsPanel {
            objects: details.objects.clone(),
            ..DetailsPanel::default()
        };
    }
    let mut change = None;
    // Rows wider than the bar (the properties in German) scroll sideways instead of widening the bar.
    egui::ScrollArea::both().show(ui, |ui| {
        egui::Grid::new("details")
            .num_columns(2)
            .striped(true)
            .show(ui, |ui| {
                if let [id] = details.objects[..] {
                    ui.label(t.get(texts::OBJECT));
                    ui.label(id.0.to_string());
                } else {
                    let count = details.objects.len().to_string();
                    ui.label(t.get(texts::SELECTION));
                    ui.label(t.fill(texts::SELECTED_COUNT, &[&count]));
                }
                ui.end_row();
                ui.label(t.get(texts::TYPE));
                ui.label(type_name);
                ui.end_row();
                ui.label(t.get(texts::OWNER));
                if let Some(owner) = owner_field(ui, t, &details) {
                    change = Some(Change::Owner(owner));
                }
                ui.end_row();
                ui.label(t.get(texts::POSITION));
                let position: Vec<String> = details.position.iter().map(shown).collect();
                ui.label(position.join(", "));
                ui.end_row();
                ui.label(t.get(texts::ROTATION));
                if let Some(degrees) = rotation_field(ui, t, &details, &mut state.rotation) {
                    change = Some(Change::Rotation(degrees));
                }
                ui.end_row();
                ui.label(t.get(texts::SCRIPT_NAME));
                ui.horizontal(|ui| {
                    let name = match &details.script_name {
                        Shared::Same(name) => name.clone().unwrap_or_else(|| "-".into()),
                        Shared::Mixed => MIXED.to_string(),
                    };
                    ui.strong(name);
                    ui.weak(format!("({})", t.get(ids::READ_ONLY)));
                });
                ui.end_row();
            });
        if details.start_position {
            ui.small(t.get(ids::START_POSITION_HINT));
        }
        ui.horizontal(|ui| {
            if ui.button(t.get(texts::ROTATE_LEFT)).clicked() {
                change = Some(Change::RotateBy(ROTATE_STEP));
            }
            if ui.button(t.get(texts::ROTATE_RIGHT)).clicked() {
                change = Some(Change::RotateBy(-ROTATE_STEP));
            }
            if ui.button(t.get(texts::DELETE)).clicked() {
                change = Some(Change::Delete);
            }
        });
        ui.separator();
        ui.strong(t.get(ids::PROPERTIES));
        match &details.properties {
            None => {
                ui.label(t.get(ids::SAME_TYPE));
            }
            Some(list) if list.is_empty() => {
                ui.label(t.get(ids::NO_PROPERTIES));
            }
            Some(list) => {
                egui::Grid::new("detail_properties")
                    .striped(true)
                    .num_columns(3)
                    .show(ui, |ui| {
                        ui.strong(t.get(ids::PROPERTY));
                        ui.strong(t.get(ids::VALUE));
                        ui.label("");
                        ui.end_row();
                        for property in list {
                            let draft = state.properties.entry(property.guid).or_default();
                            if let Some(c) = property_row(ui, t, property, draft) {
                                change = Some(c);
                            }
                            ui.end_row();
                        }
                    });
            }
        }
    });
    match change {
        Some(Change::Owner(owner)) => editor.set_owner_of_selection(owner),
        Some(Change::Rotation(degrees)) => editor.set_rotation_of_selection(degrees),
        Some(Change::RotateBy(degrees)) => editor.rotate_selection(degrees),
        Some(Change::Delete) => editor.delete_selection(),
        Some(Change::Property(guid, value)) => editor.set_property_of_selection(guid, value),
        Some(Change::Reset(guid)) => editor.reset_property_of_selection(guid),
        None => Vec::new(),
    }
}

/// A shared whole number as shown, "—" if it differs.
fn shown(value: &Shared<i32>) -> String {
    value
        .same()
        .map_or_else(|| MIXED.to_string(), i32::to_string)
}

/// Name of an owner in the details.
pub(crate) fn owner_name(t: Texts, owner: i32) -> String {
    if SLOTS.contains(&owner) {
        t.fill(ids::OWNER_SLOT, &[&owner.to_string()])
    } else {
        t.get(texts::NEUTRAL_NAME)
    }
}

/// The field of the owner (fixed for a start position); returns a newly chosen owner.
fn owner_field(ui: &mut egui::Ui, t: Texts, details: &Details) -> Option<i32> {
    let current = details.owner.same().copied();
    let mut choice = current;
    ui.add_enabled_ui(!details.start_position, |ui| {
        egui::ComboBox::from_id_salt("owner")
            .selected_text(current.map_or_else(|| MIXED.to_string(), |o| owner_name(t, o)))
            .show_ui(ui, |ui| {
                for owner in OWNERS {
                    ui.selectable_value(&mut choice, Some(owner), owner_name(t, owner));
                }
            });
    });
    choice.filter(|_| choice != current)
}

/// The field of the rotation in degrees; returns the rotation set (Enter or the button).
fn rotation_field(
    ui: &mut egui::Ui,
    t: Texts,
    details: &Details,
    draft: &mut Draft,
) -> Option<f32> {
    let text = draft.follow(details.rotation.same().map(i32::to_string));
    let mut set = None;
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(text)
                .desired_width(50.0)
                .hint_text(MIXED),
        );
        ui.label("°");
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let typed = text.trim().replace(',', ".").parse::<f32>().ok();
        let shown = details.rotation.same().map(|&degrees| degrees as f32);
        let changed = typed.filter(|d| d.is_finite() && shown != Some(*d));
        let button = ui.add_enabled(changed.is_some(), egui::Button::new(t.get(ids::SET)));
        if enter || button.clicked() {
            set = changed;
        }
    });
    set
}

/// One row of a property: name (with default and range as tooltip), value field, reset button. Returns the change.
fn property_row(
    ui: &mut egui::Ui,
    t: Texts,
    property: &PropertyDetail,
    draft: &mut Draft,
) -> Option<Change> {
    let default = property
        .default
        .as_deref()
        .map_or_else(|| t.get(ids::NO_DEFAULT), |d| t.fill(ids::DEFAULT, &[d]));
    let mut hint = default.clone();
    match &property.kind {
        Some(PropertyKind::Slider { min, max }) => hint.push_str(&format!(" | {min} - {max}")),
        Some(PropertyKind::Dropdown { .. }) => {}
        None => hint = t.get(ids::NOT_IN_CATALOG),
    }
    let name = t
        .property_name(property.guid)
        .unwrap_or_else(|| property.label.clone());
    ui.label(format!("{name} ({})", property.guid))
        .on_hover_text(&hint);
    // The default applies to every selected object: no value set in any.
    let unset = property.value == Shared::Same(None);
    let mut change = None;
    ui.horizontal(|ui| match &property.kind {
        Some(PropertyKind::Slider { .. }) => {
            let current = property.value.same().cloned().flatten();
            let text = draft.follow(current.clone());
            let placeholder = match &property.value {
                Shared::Mixed => MIXED.to_string(),
                Shared::Same(_) => property.default.clone().unwrap_or_default(),
            };
            let edit = ui.add(
                egui::TextEdit::singleline(text)
                    .desired_width(70.0)
                    .hint_text(placeholder),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let typed = text.trim();
            let changed = !typed.is_empty() && Some(typed) != current.as_deref();
            let button = ui.add_enabled(changed, egui::Button::new(t.get(ids::SET)));
            if (enter || button.clicked()) && changed {
                change = Some(Change::Property(property.guid, typed.to_string()));
            }
            if unset {
                ui.weak(t.get(ids::DEFAULT_APPLIES));
            }
        }
        Some(PropertyKind::Dropdown { options }) => {
            let current = property.value.same().cloned().flatten();
            let mut choice = current.clone();
            let shown = match &property.value {
                Shared::Mixed => MIXED.to_string(),
                Shared::Same(value) => value
                    .clone()
                    .or_else(|| property.default.clone())
                    .unwrap_or_default(),
            };
            egui::ComboBox::from_id_salt(("property", property.guid))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for option in options {
                        ui.selectable_value(&mut choice, Some(option.text.clone()), &option.text);
                    }
                });
            if choice != current
                && let Some(value) = choice
            {
                change = Some(Change::Property(property.guid, value));
            }
            if unset {
                ui.weak(t.get(ids::DEFAULT_APPLIES));
            }
        }
        None => {
            let value = match &property.value {
                Shared::Same(value) => value.clone().unwrap_or_else(|| "-".into()),
                Shared::Mixed => MIXED.to_string(),
            };
            ui.label(value);
            ui.weak(t.get(ids::NOT_IN_CATALOG));
        }
    });
    let reset = ui
        .add_enabled(!unset, egui::Button::new(t.get(ids::RESET)))
        .on_hover_text(default);
    if reset.clicked() {
        change = Some(Change::Reset(property.guid));
    }
    change
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use opennml_document::catalog::PropertyKind;
    use opennml_document::{Command, CommandError, NEUTRAL, ObjectId, START_POSITION_GUID};
    use opennml_rda::GameVersion;
    use opennml_ui::own_texts;

    use super::Shared::{Mixed, Same};
    use super::ids;
    use crate::editor::Editor;
    use crate::testkit::river;
    use crate::texts::Texts;

    /// Three objects of one type that has a slider property (with its GUID, minimum and maximum), and an object of
    /// another type; none is a start position.
    fn objects(editor: &Editor) -> ([ObjectId; 3], ObjectId, (u32, i32, i32)) {
        let level = editor.level.as_ref().unwrap();
        let movable: Vec<_> = level
            .objects()
            .iter()
            .filter(|o| o.guid != START_POSITION_GUID)
            .collect();
        for first in &movable {
            let slider = level
                .properties(first.id)
                .iter()
                .find_map(|p| match p.kind {
                    Some(PropertyKind::Slider { min, max }) if min < max => {
                        Some((p.guid, min, max))
                    }
                    _ => None,
                });
            let same: Vec<ObjectId> = movable
                .iter()
                .filter(|o| o.guid == first.guid)
                .map(|o| o.id)
                .collect();
            if let (Some(slider), [a, b, c, ..]) = (slider, same.as_slice()) {
                let other = movable.iter().find(|o| o.guid != first.guid).unwrap();
                return ([*a, *b, *c], other.id, slider);
            }
        }
        panic!("no type with three objects and a slider property");
    }

    fn select(editor: &mut Editor, ids: &[ObjectId]) {
        editor.selection = ids.iter().copied().collect::<BTreeSet<_>>();
    }

    /// Every text of the details exists in both languages: the property names and the causes of commands too.
    #[test]
    fn every_text_of_the_details_exists_in_both_languages() {
        for version in [GameVersion::German, GameVersion::English] {
            for id in (ids::PROPERTIES..=ids::DEFAULT_APPLIES)
                .chain(ids::DETAILS..=ids::FORMAT_ERROR)
                .chain(ids::DUPLICATE_START_POSITION..=ids::UNKNOWN_KIND)
            {
                assert!(own_texts::text(id, version).is_some(), "{id} {version:?}");
            }
        }
        let english = Texts {
            version: GameVersion::English,
        };
        let german = Texts {
            version: GameVersion::German,
        };
        assert_eq!(english.property_name(14).as_deref(), Some("Hit points"));
        assert_eq!(german.property_name(25).as_deref(), Some("Ertrag Holz"));
        assert_eq!(english.property_name(9), None);
        let invalid = CommandError::InvalidValue {
            property: 14,
            value: "x".into(),
        };
        assert_eq!(
            german.command_error(&invalid),
            "Trefferpunkte nimmt den Wert \"x\" nicht an"
        );
        assert_eq!(
            english.command_error(&CommandError::NoPlayer(3)),
            "slot 3 has no player"
        );
    }

    /// Every cause of a command the status line can show is in the language of the surface, also the refused
    /// duplicate of a start position; only a broken file keeps the cause the document gives.
    #[test]
    fn every_cause_of_a_command_is_translated() {
        let german = Texts {
            version: GameVersion::German,
        };
        let english = Texts {
            version: GameVersion::English,
        };
        let start = CommandError::DuplicateStartPosition(ObjectId(5));
        assert_eq!(
            german.command_error(&start),
            "Objekt #5 ist eine Startposition: Ein Spielerplatz hat nur eine"
        );
        assert_eq!(
            english.command_error(&start),
            "object #5 is a start position: a player slot has only one"
        );
        let id = ObjectId(5);
        let causes = [
            CommandError::NoObjects,
            CommandError::UnknownObject(id),
            CommandError::DuplicateObject(id),
            CommandError::NotFinite,
            CommandError::UnknownType(9),
            CommandError::StartPositionByPlace,
            CommandError::InvalidOwner(9),
            CommandError::InvalidSlot(9),
            CommandError::UnknownProperty {
                object: id,
                property: 14,
            },
            CommandError::InvalidValue {
                property: 14,
                value: "x".into(),
            },
            CommandError::StartPosition(id),
            CommandError::DuplicateStartPosition(id),
            CommandError::Format("x".into()),
            CommandError::SlotTaken(1),
            CommandError::NoPlayer(1),
            CommandError::LastPlayer,
            CommandError::UnknownNation("x".into()),
            CommandError::UnknownKind(7),
            CommandError::InvalidText("x".into()),
            CommandError::NothingToChange,
        ];
        for cause in causes {
            let shown = german.command_error(&cause);
            assert_ne!(shown, cause.to_string(), "{cause:?}");
            assert!(!shown.starts_with('#'), "{cause:?}: {shown}");
        }
        let file = CommandError::File("no [RESOURCES] block".into());
        assert_eq!(german.command_error(&file), "no [RESOURCES] block");
    }

    /// The properties of the original data show with an own name in both languages, not with the German label of
    /// the data.
    #[test]
    fn every_property_of_the_catalog_has_a_name_in_both_languages() {
        let dir = tempfile::tempdir().unwrap();
        let Some(editor) = river(dir.path()) else {
            return;
        };
        let catalog = editor.doc.as_ref().unwrap().catalog();
        for version in [GameVersion::German, GameVersion::English] {
            let texts = Texts { version };
            for guid in catalog.types() {
                for property in catalog.properties(guid) {
                    let name = texts.property_name(property.guid);
                    assert!(name.is_some(), "{} {version:?}", property.guid);
                }
            }
        }
    }

    /// The details of a multiple selection show the values the objects share and "—" for those that differ; with
    /// objects of different types they show no properties, without a selection nothing.
    #[test]
    fn the_details_show_shared_values_and_mark_differing_ones() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let ([a, b, c], other, (property, min, max)) = objects(&editor);
        // A known state: a and b alike (owner 1, 90°, property at its minimum), c different; a and b on one line.
        for command in [
            Command::set_owner([a, b], 1),
            Command::set_owner([c], 2),
            Command::rotate_objects([(a, 90f32.to_radians()), (b, 90f32.to_radians())]),
            Command::rotate_objects([(c, 45f32.to_radians())]),
            Command::set_object_property([a, b], property, min.to_string()),
            Command::set_object_property([c], property, max.to_string()),
            Command::move_objects([(a, 1000.0, 1000.0), (b, 1064.0, 1000.0)]),
        ] {
            editor.execute(command);
        }
        let level = editor.level.as_ref().unwrap();
        let guid = level.object(a).unwrap().guid;
        let shown = |editor: &Editor| editor.details().unwrap();

        select(&mut editor, &[a, b]);
        let two = shown(&editor);
        assert_eq!(two.objects, [a, b]);
        assert_eq!(two.guid, Same(guid));
        assert_eq!(two.owner, Same(1));
        assert_eq!(two.rotation, Same(90));
        assert_eq!(two.position[0], Mixed);
        assert_eq!(two.position[2], Same(1000));
        assert!(!two.start_position);
        let value = |details: &super::Details| {
            let properties = details.properties.as_ref().unwrap();
            properties
                .iter()
                .find(|p| p.guid == property)
                .unwrap()
                .value
                .clone()
        };
        assert_eq!(value(&two), Same(Some(min.to_string())));

        select(&mut editor, &[a, b, c]);
        let three = shown(&editor);
        assert_eq!(three.owner, Mixed);
        assert_eq!(three.rotation, Mixed);
        assert_eq!(value(&three), Mixed);

        // Different types: no shared properties.
        select(&mut editor, &[a, other]);
        let mixed = shown(&editor);
        assert_eq!(mixed.guid, Mixed);
        assert_eq!(mixed.properties, None);

        // A start position: its owner cannot be set.
        let start = editor
            .level
            .as_ref()
            .unwrap()
            .start_positions()
            .next()
            .unwrap()
            .id;
        select(&mut editor, &[a, start]);
        assert!(shown(&editor).start_position);

        select(&mut editor, &[]);
        assert_eq!(editor.details(), None);
    }

    /// Setting owner, rotation or a property in the details changes every selected object with one command, which
    /// one undo takes back.
    #[test]
    fn a_value_set_in_the_details_applies_to_the_whole_selection_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let ([a, b, c], _, (property, _, max)) = objects(&editor);
        editor.execute(Command::rotate_objects([(a, 10f32.to_radians())]));
        select(&mut editor, &[a, b, c]);
        let before = editor.details().unwrap();
        let last_command = |editor: &Editor| editor.doc.as_ref().unwrap().next_undo().cloned();

        editor.set_rotation_of_selection(30.0);
        assert_eq!(editor.details().unwrap().rotation, Same(30));
        assert!(
            matches!(last_command(&editor), Some(Command::RotateObjects { objects }) if objects.len() == 3)
        );
        editor.undo();
        assert_eq!(editor.details().unwrap(), before);

        editor.set_owner_of_selection(NEUTRAL);
        assert_eq!(editor.details().unwrap().owner, Same(NEUTRAL));
        assert_eq!(last_command(&editor).unwrap().object_ids(), [a, b, c]);
        editor.undo();
        assert_eq!(editor.details().unwrap(), before);

        editor.set_property_of_selection(property, max.to_string());
        let details = editor.details().unwrap();
        let value = details
            .properties
            .unwrap()
            .into_iter()
            .find(|p| p.guid == property);
        assert_eq!(value.unwrap().value, Same(Some(max.to_string())));
        assert_eq!(last_command(&editor).unwrap().object_ids(), [a, b, c]);
        editor.reset_property_of_selection(property);
        let details = editor.details().unwrap();
        let value = details
            .properties
            .unwrap()
            .into_iter()
            .find(|p| p.guid == property);
        assert_eq!(value.unwrap().value, Same(None));
        editor.undo();
        editor.undo();
        assert_eq!(editor.details().unwrap(), before);
    }
}
