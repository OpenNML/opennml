//! The palette panel: the types the level can place, grouped by nation and category, with a filter and the model
//! preview of the chosen type. A chosen type is placed with a click on the map ([`Editor::place_at`]) with the owner
//! and the rotation set in the panel; the start position of the chosen slot is set the same way. Escape ends placing.

use std::collections::BTreeSet;

use opennml_document::{Command, Document, EntryKind, PaletteEntry};
use opennml_world::level::START_POINT_GUID;

use crate::editor::{Action, Editor};
use crate::preview;
use crate::texts::{self, Texts};

/// `OBJ_COLOR` of neutral objects.
const NEUTRAL: i32 = 8;

/// State of the palette panel.
#[derive(Debug, Clone, Default)]
pub struct PalettePanel {
    pub filter: String,
    /// The type being placed (GUID); `None`: not placing.
    pub chosen: Option<u32>,
    /// Owner of placed objects: player slot 0-7 or 8 = neutral; for the start position the slot.
    pub owner: i32,
    /// Rotation of placed objects about the vertical axis in degrees.
    pub rotation_deg: f32,
    /// Texture with the model of the chosen type, set by the host ([`crate::preview::ModelPreview`]).
    pub preview: Option<egui::TextureId>,
}

impl Editor {
    /// Is a type chosen for placing?
    pub fn placing(&self) -> bool {
        self.palette.chosen.is_some() && self.doc.is_some()
    }

    /// Model of the chosen type (normalized VFS path), for the preview.
    pub fn chosen_model(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        let entry = doc.palette().get(self.palette.chosen?)?;
        Some(entry.model.clone())
    }

    /// Chooses type `guid` for placing (`None` ends placing). Owner and rotation follow the type: neutral types
    /// without player slot, types of a nation for the first player of that nation, the start position for a slot;
    /// the rotation is the default rotation of the type.
    pub fn choose_type(&mut self, guid: Option<u32>) {
        self.palette.chosen = guid;
        let Some(doc) = &self.doc else {
            return;
        };
        let Some(entry) = guid.and_then(|g| doc.palette().get(g)) else {
            return;
        };
        self.palette.owner = default_owner(doc, entry, self.palette.owner);
        self.palette.rotation_deg = entry
            .default_rotation_y
            .to_degrees()
            .rem_euclid(360.0)
            .round();
    }

    /// Places the chosen type at the ground position `(x, z)` as one command; the placed object becomes the
    /// selection. For the start position: sets the start position of the chosen slot.
    pub fn place_at(&mut self, x: f32, z: f32) -> Vec<Action> {
        let Some(doc) = &self.doc else {
            return Vec::new();
        };
        let Some(entry) = self.palette.chosen.and_then(|g| doc.palette().get(g)) else {
            return Vec::new();
        };
        let PalettePanel {
            owner,
            rotation_deg,
            ..
        } = self.palette;
        let command = match entry.kind {
            EntryKind::StartPosition => Command::SetStartPosition {
                slot: owner.clamp(0, 7),
                x,
                z,
            },
            EntryKind::Object | EntryKind::Ambient => Command::PlaceObject {
                guid: entry.guid,
                x,
                z,
                rotation_y: rotation_deg.to_radians(),
                owner,
            },
        };
        let start_slot = match command {
            Command::SetStartPosition { slot, .. } => Some(slot),
            _ => None,
        };
        let actions = self.execute(command);
        let Some(doc) = self.doc.as_ref().filter(|_| !actions.is_empty()) else {
            return actions;
        };
        // The new object; a moved start position is the last one of its slot.
        let placed = doc.last_created().or_else(|| {
            let slot = start_slot?;
            let objects = doc.objects();
            let start = objects
                .iter()
                .rev()
                .find(|o| o.guid == START_POINT_GUID && o.owner == Some(slot))?;
            Some(start.id)
        });
        if let Some(id) = placed {
            self.selection = BTreeSet::from([id]);
        }
        actions
    }

    /// The panel on the right side.
    pub(crate) fn palette_panel(&mut self, ui: &mut egui::Ui) {
        let Editor {
            doc: Some(doc),
            palette,
            texts: t,
            ..
        } = self
        else {
            return;
        };
        let t = *t;
        let mut chosen = palette.chosen;
        egui::Panel::right("palette")
            .default_size(280.0)
            .show(ui, |ui| {
                ui.heading(t.get(texts::PALETTE));
                chosen_type(ui, t, doc, palette);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(t.get(texts::FILTER));
                    ui.text_edit_singleline(&mut palette.filter);
                });
                let entries = doc.palette().entries();
                ui.small(t.fill(texts::PALETTE_COUNT, &[&entries.len().to_string()]));
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        type_tree(ui, t, entries, &palette.filter, &mut chosen);
                    });
            });
        if chosen != self.palette.chosen {
            self.choose_type(chosen);
        }
    }
}

/// Owner for a newly chosen type: see [`Editor::choose_type`]; `current` stays if it fits.
fn default_owner(doc: &Document, entry: &PaletteEntry, current: i32) -> i32 {
    let players = doc.players();
    let first_slot = players.first().map_or(0, |p| p.slot);
    match entry.kind {
        EntryKind::StartPosition => {
            if (0..=7).contains(&current) {
                current
            } else {
                first_slot
            }
        }
        _ if entry.neutral || entry.kind == EntryKind::Ambient => NEUTRAL,
        _ => {
            let fits = |slot: i32| {
                players
                    .iter()
                    .any(|p| p.slot == slot && entry.nation.as_ref().is_none_or(|n| *n == p.nation))
            };
            if fits(current) {
                return current;
            }
            players
                .iter()
                .find(|p| entry.nation.as_ref() == Some(&p.nation))
                .map_or(first_slot, |p| p.slot)
        }
    }
}

/// The chosen type: name, kind, preview, owner and rotation; or a hint how to place.
fn chosen_type(ui: &mut egui::Ui, t: Texts, doc: &Document, palette: &mut PalettePanel) {
    let Some(entry) = palette.chosen.and_then(|g| doc.palette().get(g)) else {
        ui.label(t.get(texts::CHOOSE_TYPE));
        return;
    };
    ui.strong(format!("{} ({})", entry.name, entry.guid));
    // The same lines for every kind: the panel below keeps its place when another type is chosen.
    ui.label(t.get(match entry.kind {
        EntryKind::Object => texts::OBJECT,
        EntryKind::StartPosition => texts::START_POSITION,
        EntryKind::Ambient => texts::AMBIENT_EFFECT,
    }));
    let edge = preview::SIZE as f32 / 2.0;
    match palette.preview {
        Some(id) => {
            ui.image(egui::load::SizedTexture::new(id, [edge, edge]));
        }
        None => {
            ui.allocate_ui(egui::vec2(edge, edge), |ui| {
                ui.centered_and_justified(|ui| ui.weak(t.get(texts::NO_PREVIEW)));
            });
        }
    }
    let start = entry.kind == EntryKind::StartPosition;
    let players = doc.players();
    let slot_name = |slot: i32| match players.iter().find(|p| p.slot == slot) {
        Some(player) => format!("{slot} ({})", player.nation),
        None if slot == NEUTRAL => t.get(texts::NEUTRAL),
        None => slot.to_string(),
    };
    egui::Grid::new("place_settings")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(t.get(if start { texts::SLOT } else { texts::OWNER }));
            egui::ComboBox::from_id_salt("place_owner")
                .selected_text(slot_name(palette.owner))
                .show_ui(ui, |ui| {
                    let last = if start { 7 } else { NEUTRAL };
                    for slot in 0..=last {
                        ui.selectable_value(&mut palette.owner, slot, slot_name(slot));
                    }
                });
            ui.end_row();
            // The start position has no rotation.
            ui.label(t.get(texts::ROTATION));
            ui.add_enabled(
                !start,
                egui::DragValue::new(&mut palette.rotation_deg)
                    .range(0.0..=359.0)
                    .speed(1.0)
                    .suffix("°"),
            );
            ui.end_row();
        });
    ui.small(t.get(texts::PLACE_HINT));
}

/// The entries grouped by nation (without nation first) and category; `filter` keeps entries whose name, category or
/// GUID contain it (groups are open then). A click chooses an entry, a second click ends placing.
fn type_tree(
    ui: &mut egui::Ui,
    t: Texts,
    entries: &[PaletteEntry],
    filter: &str,
    chosen: &mut Option<u32>,
) {
    let filter = filter.trim().to_lowercase();
    let shown: Vec<&PaletteEntry> = entries
        .iter()
        .filter(|e| {
            filter.is_empty()
                || e.name.to_lowercase().contains(&filter)
                || e.category.to_lowercase().contains(&filter)
                || e.guid.to_string().contains(&filter)
        })
        .collect();
    let open = (!filter.is_empty()).then_some(true);
    // The entries come grouped: split them at every change of nation and category.
    let mut rest = &shown[..];
    while let Some(first) = rest.first() {
        let nation_len = rest.iter().take_while(|e| e.nation == first.nation).count();
        let (nation, after) = rest.split_at(nation_len);
        rest = after;
        let label = first
            .nation
            .clone()
            .unwrap_or_else(|| t.get(texts::NO_NATION));
        egui::CollapsingHeader::new(format!("{label} ({})", nation.len()))
            .id_salt(("nation", &first.nation))
            .open(open)
            .show(ui, |ui| {
                let mut group = nation;
                while let Some(head) = group.first() {
                    let len = group
                        .iter()
                        .take_while(|e| e.category == head.category)
                        .count();
                    let (category, after) = group.split_at(len);
                    group = after;
                    egui::CollapsingHeader::new(format!("{} ({len})", head.category))
                        .id_salt(("category", &head.nation, &head.category))
                        .open(open)
                        .show(ui, |ui| {
                            for entry in category {
                                let selected = *chosen == Some(entry.guid);
                                let label = format!("{} ({})", entry.name, entry.guid);
                                if ui.selectable_label(selected, label).clicked() {
                                    *chosen = if selected { None } else { Some(entry.guid) };
                                }
                            }
                        });
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use opennml_rda::GameVersion;
    use opennml_ui::own_texts;

    use crate::texts;

    /// Every text of the palette exists in both languages.
    #[test]
    fn every_palette_text_exists_in_both_languages() {
        for version in [GameVersion::German, GameVersion::English] {
            for id in texts::PALETTE..=texts::NO_PREVIEW {
                assert!(own_texts::text(id, version).is_some(), "{id} {version:?}");
            }
        }
        let english = texts::Texts {
            version: GameVersion::English,
        };
        assert_eq!(english.fill(texts::PALETTE_COUNT, &["504"]), "504 types");
    }
}
