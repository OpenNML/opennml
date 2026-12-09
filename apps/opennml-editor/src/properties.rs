//! Panel "Properties" on the right: owner of the selected objects, and for a single selected object its script name
//! (read only) and its properties from the catalog of its type, with default, to set and to reset. Every change is a
//! command of the document (one step of undo).

use std::collections::BTreeMap;

use opennml_document::catalog::{ObjectProperty, PropertyKind};
use opennml_document::owner::{NEUTRAL, OWNERS, SLOTS};
use opennml_document::{Command, ObjectId, START_POSITION_GUID};

use crate::editor::{Action, Editor};

/// Texts of the panel (own texts of the editor, `crates/opennml-ui/texts/*.txt`).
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
    pub const ONE_OBJECT: i32 = 99_357;
    pub const NOT_IN_CATALOG: i32 = 99_358;
    pub const READ_ONLY: i32 = 99_359;
    pub const START_POSITION_OWNER: i32 = 99_360;
    pub const SET_PROPERTY: i32 = 99_361;
    pub const RESET_PROPERTY: i32 = 99_362;
    pub const SET_OWNER: i32 = 99_363;
    pub const VALUE: i32 = 99_364;
    pub const PROPERTY: i32 = 99_365;
    pub const DEFAULT_APPLIES: i32 = 99_366;
}

/// Text of the value fields of the shown object per property: the value of the document it started from, and the
/// text as typed. A field follows the document again when that value changes (command, undo, redo, agent).
#[derive(Debug, Clone, Default)]
pub struct PropertyPanel {
    object: Option<ObjectId>,
    drafts: BTreeMap<u32, (Option<String>, String)>,
}

/// What the panel shows of one object.
struct Shown {
    id: ObjectId,
    script_name: Option<String>,
    properties: Vec<ObjectProperty>,
}

/// The panel for the selection of `editor`; nothing without a document or selection.
pub fn panel(editor: &mut Editor, ui: &mut egui::Ui) -> Vec<Action> {
    let (Some(doc), Some(level)) = (&editor.doc, &editor.level) else {
        return Vec::new();
    };
    let objects: Vec<_> = editor
        .selection
        .iter()
        .filter_map(|&id| level.object(id).cloned())
        .collect();
    if objects.is_empty() {
        editor.property_panel = PropertyPanel::default();
        return Vec::new();
    }
    let t = editor.texts;
    let ids: Vec<ObjectId> = objects.iter().map(|o| o.id).collect();
    let starts = objects.iter().any(|o| o.guid == START_POSITION_GUID);
    let owners: Vec<i32> = objects.iter().map(|o| o.owner.unwrap_or(NEUTRAL)).collect();
    let owner = owners.iter().all(|&o| o == owners[0]).then_some(owners[0]);
    let shown = match objects.as_slice() {
        [one] => Some(Shown {
            id: one.id,
            script_name: one.script_name.clone(),
            properties: doc.object_properties(one.id).unwrap_or_default(),
        }),
        _ => None,
    };
    let state = &mut editor.property_panel;
    if state.object != shown.as_ref().map(|s| s.id) {
        *state = PropertyPanel {
            object: shown.as_ref().map(|s| s.id),
            drafts: BTreeMap::new(),
        };
    }

    let mut command = None;
    let owner_name = |slot: i32| {
        if SLOTS.contains(&slot) {
            t.fill(ids::OWNER_SLOT, &[&slot.to_string()])
        } else {
            t.get(crate::texts::NEUTRAL_NAME)
        }
    };
    egui::Panel::right("properties")
        .default_size(340.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading(t.get(ids::PROPERTIES));
                ui.horizontal(|ui| {
                    ui.label(t.get(crate::texts::OWNER));
                    let mut choice = owner;
                    ui.add_enabled_ui(!starts, |ui| {
                        egui::ComboBox::from_id_salt("owner")
                            .selected_text(owner.map_or_else(String::new, owner_name))
                            .show_ui(ui, |ui| {
                                for slot in OWNERS {
                                    ui.selectable_value(&mut choice, Some(slot), owner_name(slot));
                                }
                            });
                    });
                    if let Some(slot) = choice.filter(|_| choice != owner) {
                        command = Some(Command::set_owner(ids.iter().copied(), slot));
                    }
                });
                if starts {
                    ui.small(t.get(ids::START_POSITION_OWNER));
                }
                ui.separator();
                let Some(shown) = &shown else {
                    ui.label(t.get(ids::ONE_OBJECT));
                    return;
                };
                ui.horizontal(|ui| {
                    ui.label(t.get(crate::texts::SCRIPT_NAME));
                    ui.strong(shown.script_name.as_deref().unwrap_or("-"));
                    ui.weak(format!("({})", t.get(ids::READ_ONLY)));
                });
                ui.separator();
                if shown.properties.is_empty() {
                    ui.label(t.get(ids::NO_PROPERTIES));
                    return;
                }
                egui::Grid::new("properties")
                    .striped(true)
                    .num_columns(3)
                    .show(ui, |ui| {
                        ui.strong(t.get(ids::PROPERTY));
                        ui.strong(t.get(ids::VALUE));
                        ui.label("");
                        ui.end_row();
                        for property in &shown.properties {
                            if let Some(c) = property_row(ui, t, shown.id, property, state) {
                                command = Some(c);
                            }
                            ui.end_row();
                        }
                    });
            });
        });
    match command {
        Some(command) => editor.execute(command),
        None => Vec::new(),
    }
}

/// One row: label (with default and range as tooltip), value field, reset button. Returns the command of a change.
fn property_row(
    ui: &mut egui::Ui,
    t: crate::texts::Texts,
    id: ObjectId,
    property: &ObjectProperty,
    state: &mut PropertyPanel,
) -> Option<Command> {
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
    ui.label(format!("{} ({})", property.label, property.guid))
        .on_hover_text(&hint);
    let set = |value: String| Command::set_object_property([id], property.guid, value);
    let mut command = None;
    ui.horizontal(|ui| match &property.kind {
        Some(PropertyKind::Slider { .. }) => {
            let fresh = || {
                (
                    property.value.clone(),
                    property.value.clone().unwrap_or_default(),
                )
            };
            let entry = state.drafts.entry(property.guid).or_insert_with(fresh);
            if entry.0 != property.value {
                *entry = fresh();
            }
            let draft = &mut entry.1;
            let placeholder = property.default.clone().unwrap_or_default();
            let edit = ui.add(
                egui::TextEdit::singleline(draft)
                    .desired_width(70.0)
                    .hint_text(placeholder),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let changed = Some(draft.trim()) != property.value.as_deref();
            let button = ui.add_enabled(
                changed && !draft.trim().is_empty(),
                egui::Button::new(t.get(ids::SET)),
            );
            if (enter || button.clicked()) && changed && !draft.trim().is_empty() {
                command = Some(set(draft.trim().to_string()));
            }
            if property.value.is_none() {
                ui.weak(t.get(ids::DEFAULT_APPLIES));
            }
        }
        Some(PropertyKind::Dropdown { options }) => {
            let current = property.value.clone();
            let mut choice = current.clone();
            let shown = current
                .clone()
                .or_else(|| property.default.clone())
                .unwrap_or_default();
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
                command = Some(set(value));
            }
            if property.value.is_none() {
                ui.weak(t.get(ids::DEFAULT_APPLIES));
            }
        }
        None => {
            ui.label(property.value.as_deref().unwrap_or("-"));
            ui.weak(t.get(ids::NOT_IN_CATALOG));
        }
    });
    let reset = ui
        .add_enabled(
            property.value.is_some(),
            egui::Button::new(t.get(ids::RESET)),
        )
        .on_hover_text(default);
    if reset.clicked() {
        command = Some(Command::reset_object_property([id], property.guid));
    }
    command
}

#[cfg(test)]
mod tests {
    use opennml_rda::GameVersion;
    use opennml_ui::own_texts;

    use super::ids;

    #[test]
    fn every_text_of_the_panel_exists_in_both_languages() {
        for version in [GameVersion::German, GameVersion::English] {
            for id in ids::PROPERTIES..=ids::DEFAULT_APPLIES {
                assert!(own_texts::text(id, version).is_some(), "{id} {version:?}");
            }
        }
    }
}
