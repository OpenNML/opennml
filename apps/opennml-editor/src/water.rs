//! Water and steepness limit in the level panel: water level, depth, minimum and maximum alpha, the water textures
//! and their tiling, and the steepness limit of the level. A number field previews its value in the map while it is
//! dragged or typed ([`Action::PreviewWater`], the document stays) and executes one command when the editing ends
//! ([`Editor::finish_water_edit`]); a checkbox or a texture choice executes its command at once.

use opennml_document::{Command, WaterValues};
use opennml_formats::wld::TerrainParams;

use crate::editor::{Action, Editor};
use crate::texts::Texts;

/// Own texts of water and steepness limit: 99 870-99 889.
pub mod ids {
    pub const WATER: i32 = 99_870;
    pub const WATER_LEVEL: i32 = 99_871;
    pub const DEPTH: i32 = 99_872;
    pub const MIN_ALPHA: i32 = 99_873;
    pub const MAX_ALPHA: i32 = 99_874;
    pub const USE_TEXTURE: i32 = 99_875;
    pub const BASE_TEXTURE: i32 = 99_876;
    pub const REFRACTION_TEXTURE: i32 = 99_877;
    pub const TILING: i32 = 99_878;
    pub const STEEPNESS_LIMIT: i32 = 99_879;
    pub const STEEPNESS_HINT: i32 = 99_880;
    pub const WATER_HINT: i32 = 99_881;
    /// Undo label of [`opennml_document::Command::SetWater`].
    pub const SET_WATER_COMMAND: i32 = 99_882;
    /// Undo label of [`opennml_document::Command::SetSteepnessLimit`].
    pub const SET_STEEPNESS_LIMIT_COMMAND: i32 = 99_883;
    /// `%s`: field, value, allowed range.
    pub const INVALID_TERRAIN_VALUE: i32 = 99_884;
    /// `%s`: the texture GUID.
    pub const UNKNOWN_TEXTURE: i32 = 99_885;
}

/// A number field of the water and the steepness limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaterField {
    Level,
    MaxDepth,
    MinAlpha,
    MaxAlpha,
    TextureTiling,
    SteepnessLimit,
}

impl WaterField {
    /// The value of the field in `params`.
    pub fn get(self, params: &TerrainParams) -> f64 {
        match self {
            Self::Level => f64::from(params.water_level),
            Self::MaxDepth => f64::from(params.water_max_depth),
            Self::MinAlpha => f64::from(params.water_min_alpha),
            Self::MaxAlpha => f64::from(params.water_max_alpha),
            Self::TextureTiling => f64::from(params.water_texture_tiling),
            Self::SteepnessLimit => f64::from(params.path_normal),
        }
    }

    /// `params` with the field at `value` (integers rounded).
    pub fn set(self, params: &mut TerrainParams, value: f64) {
        let int = value.round() as i32;
        match self {
            Self::Level => params.water_level = value as f32,
            Self::MaxDepth => params.water_max_depth = int,
            Self::MinAlpha => params.water_min_alpha = int,
            Self::MaxAlpha => params.water_max_alpha = int,
            Self::TextureTiling => params.water_texture_tiling = int,
            Self::SteepnessLimit => params.path_normal = value as f32,
        }
    }

    /// The command that sets the field to `value`.
    pub fn command(self, value: f64) -> Command {
        let int = Some(value.round() as i32);
        let water = |values: WaterValues| Command::SetWater(values);
        match self {
            Self::Level => water(WaterValues {
                level: Some(value as f32),
                ..WaterValues::default()
            }),
            Self::MaxDepth => water(WaterValues {
                max_depth: int,
                ..WaterValues::default()
            }),
            Self::MinAlpha => water(WaterValues {
                min_alpha: int,
                ..WaterValues::default()
            }),
            Self::MaxAlpha => water(WaterValues {
                max_alpha: int,
                ..WaterValues::default()
            }),
            Self::TextureTiling => water(WaterValues {
                texture_tiling: int,
                ..WaterValues::default()
            }),
            Self::SteepnessLimit => Command::SetSteepnessLimit {
                limit: value as f32,
            },
        }
    }
}

/// A number field being dragged or typed: its value now and the value of the level before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterEdit {
    pub field: WaterField,
    pub value: f64,
    pub before: f64,
}

impl Editor {
    /// A number field of the water or the steepness limit is being dragged or typed: the map shows `value` as a
    /// preview ([`Action::PreviewWater`]); the document stays until [`Editor::finish_water_edit`].
    pub fn edit_water(&mut self, field: WaterField, value: f64) -> Vec<Action> {
        let Some(doc) = &self.doc else {
            return Vec::new();
        };
        let mut params = doc.terrain().params.clone();
        let before = match self.water_edit {
            Some(edit) if edit.field == field => edit.before,
            _ => field.get(&params),
        };
        self.water_edit = Some(WaterEdit {
            field,
            value,
            before,
        });
        field.set(&mut params, value);
        vec![Action::PreviewWater(params)]
    }

    /// The editing of a number field ended: one command if its value differs from the level's, otherwise (or if the
    /// command is refused) the preview goes back to the level's values.
    pub fn finish_water_edit(&mut self) -> Vec<Action> {
        let Some(edit) = self.water_edit.take() else {
            return Vec::new();
        };
        if edit.value != edit.before {
            let actions = self.execute(edit.field.command(edit.value));
            if !actions.is_empty() {
                return actions;
            }
        }
        self.doc.as_ref().map_or_else(Vec::new, |doc| {
            vec![Action::PreviewWater(doc.terrain().params.clone())]
        })
    }
}

/// What the water section asks for after a pass.
#[derive(Debug, Clone, PartialEq)]
pub enum WaterInput {
    Edit(WaterField, f64),
    Finish,
    Execute(Command),
}

/// The water and steepness limit section of the level panel: `params` of the level, `textures` (GUID, name) of the
/// project file, the field being edited.
pub fn section(
    ui: &mut egui::Ui,
    t: Texts,
    params: &TerrainParams,
    textures: &[(u32, String)],
    edit: Option<WaterEdit>,
) -> Option<WaterInput> {
    let mut input = None;
    ui.heading(t.get(ids::WATER));
    egui::Grid::new("water").num_columns(2).show(ui, |ui| {
        let numbers = [
            (
                ids::WATER_LEVEL,
                WaterField::Level,
                -10_000.0..=10_000.0,
                1.0,
                1,
            ),
            (ids::DEPTH, WaterField::MaxDepth, 1.0..=100_000.0, 2.0, 0),
            (ids::MIN_ALPHA, WaterField::MinAlpha, 0.0..=255.0, 1.0, 0),
            (ids::MAX_ALPHA, WaterField::MaxAlpha, 0.0..=255.0, 1.0, 0),
        ];
        for (id, field, range, speed, decimals) in numbers {
            ui.label(t.get(id));
            input = number_field(ui, field, params, edit, range, speed, decimals).or(input.take());
            ui.end_row();
        }
        ui.label(t.get(ids::USE_TEXTURE));
        let mut on = params.water_use_texture;
        if ui.checkbox(&mut on, "").changed() {
            input = Some(WaterInput::Execute(Command::SetWater(WaterValues {
                use_texture: Some(on),
                ..WaterValues::default()
            })));
        }
        ui.end_row();
        ui.label(t.get(ids::BASE_TEXTURE));
        if let Some(guid) = texture_choice(ui, "water_base", params.water_base_texture, textures) {
            input = Some(WaterInput::Execute(Command::SetWater(WaterValues {
                base_texture: Some(guid),
                ..WaterValues::default()
            })));
        }
        ui.end_row();
        ui.label(t.get(ids::REFRACTION_TEXTURE));
        if let Some(guid) = texture_choice(
            ui,
            "water_refraction",
            params.water_refraction_texture,
            textures,
        ) {
            input = Some(WaterInput::Execute(Command::SetWater(WaterValues {
                refraction_texture: Some(guid),
                ..WaterValues::default()
            })));
        }
        ui.end_row();
        let numbers = [
            (ids::TILING, WaterField::TextureTiling, 1.0..=1000.0, 0.1, 0),
            (
                ids::STEEPNESS_LIMIT,
                WaterField::SteepnessLimit,
                0.0..=1.0,
                0.005,
                2,
            ),
        ];
        for (id, field, range, speed, decimals) in numbers {
            ui.label(t.get(id));
            input = number_field(ui, field, params, edit, range, speed, decimals).or(input.take());
            ui.end_row();
        }
    });
    ui.small(t.get(ids::WATER_HINT));
    ui.small(t.get(ids::STEEPNESS_HINT));
    input
}

/// A choice of a texture of the project file (by name; a GUID the project does not know shows as a number): the
/// texture chosen in this pass, if it differs from `current`.
fn texture_choice(
    ui: &mut egui::Ui,
    salt: &str,
    current: u32,
    textures: &[(u32, String)],
) -> Option<u32> {
    let shown = textures
        .iter()
        .find(|(guid, _)| *guid == current)
        .map_or_else(|| current.to_string(), |(_, name)| name.clone());
    let mut chosen = None;
    egui::ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for (guid, name) in textures {
                if ui.selectable_label(*guid == current, name).clicked() && *guid != current {
                    chosen = Some(*guid);
                }
            }
        });
    chosen
}

/// A number field: while it is dragged or typed its value is previewed, when that ends it is applied.
fn number_field(
    ui: &mut egui::Ui,
    field: WaterField,
    params: &TerrainParams,
    edit: Option<WaterEdit>,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    decimals: usize,
) -> Option<WaterInput> {
    let editing = edit.filter(|e| e.field == field);
    let mut value = editing.map_or_else(|| field.get(params), |e| e.value);
    let response = ui.add(
        egui::DragValue::new(&mut value)
            .range(range)
            .speed(speed)
            .fixed_decimals(decimals),
    );
    if response.dragged() || response.has_focus() {
        return match editing {
            Some(e) if e.value == value => None,
            _ => Some(WaterInput::Edit(field, value)),
        };
    }
    if editing.is_some() {
        return Some(WaterInput::Finish);
    }
    // A change within one pass (e.g. a scroll step): preview and apply.
    (response.changed() && value != field.get(params)).then_some(WaterInput::Edit(field, value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::river;
    use opennml_world::terrain::TerrainChange;

    fn water_change() -> Action {
        Action::TerrainChanged(TerrainChange {
            water_params: true,
            ..TerrainChange::default()
        })
    }

    #[test]
    fn dragging_the_water_level_previews_and_releasing_executes_one_command() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let level = editor.doc.as_ref().unwrap().terrain().params.water_level;
        let preview = |level: f32| {
            let mut params = editor.doc.as_ref().unwrap().terrain().params.clone();
            params.water_level = level;
            vec![Action::PreviewWater(params)]
        };
        let (first, second) = (preview(level + 50.0), preview(level + 60.0));

        assert_eq!(
            editor.edit_water(WaterField::Level, f64::from(level + 50.0)),
            first
        );
        assert_eq!(
            editor.edit_water(WaterField::Level, f64::from(level + 60.0)),
            second
        );
        let doc = editor.doc.as_ref().unwrap();
        assert!(
            !doc.is_modified() && doc.next_undo().is_none(),
            "only a preview"
        );

        let actions = editor.finish_water_edit();
        assert_eq!(actions, [water_change(), Action::ObjectsChanged]);
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(
            doc.next_undo(),
            Some(&Command::SetWater(WaterValues {
                level: Some(level + 60.0),
                ..WaterValues::default()
            }))
        );
        assert_eq!(doc.terrain().params.water_level, level + 60.0);
        assert!(editor.water_edit.is_none());
        assert!(
            editor.finish_water_edit().is_empty(),
            "nothing being edited"
        );

        // One step: undo gives the level of before.
        assert_eq!(editor.undo(), [water_change(), Action::ObjectsChanged]);
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.terrain().params.water_level, level);
    }

    #[test]
    fn a_field_dragged_back_to_its_value_executes_nothing_and_ends_the_preview() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let params = editor.doc.as_ref().unwrap().terrain().params.clone();
        let limit = f64::from(params.path_normal);
        editor.edit_water(WaterField::SteepnessLimit, limit + 0.1);
        editor.edit_water(WaterField::SteepnessLimit, limit);
        assert_eq!(
            editor.finish_water_edit(),
            [Action::PreviewWater(params.clone())]
        );
        assert!(editor.doc.as_ref().unwrap().next_undo().is_none());

        // A value the document refuses: the preview ends too, the status line tells why.
        editor.edit_water(WaterField::MaxDepth, 0.0);
        assert_eq!(editor.finish_water_edit(), [Action::PreviewWater(params)]);
        assert!(editor.status.as_deref().unwrap().contains("max_depth"));
    }

    #[test]
    fn the_steepness_limit_field_executes_its_command() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        editor.edit_water(WaterField::SteepnessLimit, 0.25);
        assert_eq!(
            editor.finish_water_edit(),
            [
                Action::TerrainChanged(TerrainChange {
                    steepness: true,
                    ..TerrainChange::default()
                }),
                Action::ObjectsChanged
            ]
        );
        assert_eq!(
            editor.doc.as_ref().unwrap().next_undo(),
            Some(&Command::SetSteepnessLimit { limit: 0.25 })
        );
    }

    #[test]
    fn an_agent_sets_the_water_like_the_surface() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let command =
            |command: serde_json::Value| opennml_control::Command::EditorCommand { command };
        let reply = crate::control::execute(
            &mut editor,
            command(serde_json::json!({"op": "set_water", "level": 12.5, "max_depth": 400})),
        )
        .unwrap();
        assert_eq!(reply.actions, [water_change(), Action::ObjectsChanged]);
        assert_eq!(reply.value["undo"]["op"], "set_water");
        let params = &editor.doc.as_ref().unwrap().terrain().params;
        assert_eq!((params.water_level, params.water_max_depth), (12.5, 400));

        let wrong = crate::control::execute(
            &mut editor,
            command(serde_json::json!({"op": "set_water", "min_alpha": 300})),
        )
        .err()
        .unwrap();
        assert!(
            wrong.contains("min_alpha does not take the value 300 (allowed: 0-255)"),
            "{wrong}"
        );
    }

    #[test]
    fn every_water_text_exists_in_both_languages() {
        for version in [
            opennml_rda::GameVersion::German,
            opennml_rda::GameVersion::English,
        ] {
            for id in ids::WATER..=ids::UNKNOWN_TEXTURE {
                assert!(
                    opennml_ui::own_texts::text(id, version).is_some(),
                    "{id} {version:?}"
                );
            }
        }
    }
}
