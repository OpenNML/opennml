//! Tints in the editor: the palette of the colors of the project file plus "no tint", and the texts of the tint brush
//! and its pipette.
//!
//! A tint is a `COLOR_GUID` of the project file per grid point (`.hlm`); the game multiplies the lit color of the
//! terrain by it. The tint brush paints the chosen tint on every grid point in its circle, "no tint" removes it
//! (the brush itself lives in [`crate::terrain`]). The water over a tinted grid point takes the tint as in the
//! game: `Terrain_RenderWaterPass` `0x00559570` colors the water with the finished terrain color (re/renderer;
//! `opennml_render::water::water_vertices`).

use std::collections::BTreeMap;

use opennml_formats::prj::ProjectColor;

use crate::texts::Texts;

/// Own texts of the tints: 99 960-99 979.
pub mod ids {
    pub const TINT: i32 = 99_960;
    pub const TINT_HINT: i32 = 99_961;
    pub const PIPETTE_HINT: i32 = 99_962;
    pub const NO_TINT: i32 = 99_963;
    pub const NO_TINT_HINT: i32 = 99_964;
    pub const NO_GRID_POINT_HERE: i32 = 99_965;
    pub const SET_TINT_RECT_COMMAND: i32 = 99_966;
    /// `%s`: the color GUID.
    pub const UNKNOWN_COLOR: i32 = 99_967;
    pub const WHOLE_GRID_POINTS: i32 = 99_968;
}

/// Edge of a color swatch in the palette (points).
const SWATCH_SIZE: f32 = 24.0;

/// What a tint is called (`None` = no tint): the name of its color in `colors` (`COLOR_NAME`, trimmed; many names
/// carry the RGB values), the RGB values of a color without name, the GUID of a color the project lacks. The palette
/// shows it on the hover of a swatch and in the line "Chosen".
pub fn tint_name(t: Texts, colors: &BTreeMap<u32, ProjectColor>, tint: Option<u32>) -> String {
    let Some(guid) = tint else {
        return t.get(ids::NO_TINT);
    };
    match colors.get(&guid) {
        Some(color) if !color.name.trim().is_empty() => color.name.trim().to_string(),
        Some(color) => {
            let [r, g, b] = color.rgb();
            format!("({r}, {g}, {b})")
        }
        None => guid.to_string(),
    }
}

/// Shows "no tint" and the colors of the project file (by `COLOR_GUID`) as swatches, each named on hover
/// ([`tint_name`]); a click chooses one into `chosen` (`None` = no tint). Returns whether the choice changed.
pub fn palette(
    ui: &mut egui::Ui,
    t: Texts,
    colors: &BTreeMap<u32, ProjectColor>,
    chosen: &mut Option<u32>,
) -> bool {
    let name = tint_name(t, colors, *chosen);
    ui.label(t.fill(crate::ground_texture::ids::CHOSEN, &[&name]));
    let mut changed = false;
    let none = egui::Button::selectable(chosen.is_none(), t.get(ids::NO_TINT));
    if ui
        .add(none)
        .on_hover_text(t.get(ids::NO_TINT_HINT))
        .clicked()
        && chosen.is_some()
    {
        *chosen = None;
        changed = true;
    }
    ui.horizontal_wrapped(|ui| {
        for color in colors.values() {
            let [r, g, b] = color.rgb();
            let selected = *chosen == Some(color.guid);
            let swatch = egui::Button::new("")
                .fill(egui::Color32::from_rgb(r, g, b))
                .min_size(egui::vec2(SWATCH_SIZE, SWATCH_SIZE))
                .selected(selected);
            let response = ui
                .add(swatch)
                .on_hover_text(tint_name(t, colors, Some(color.guid)));
            if selected {
                // The chosen swatch gets a frame in the text color.
                let stroke = egui::Stroke::new(2.0, ui.visuals().strong_text_color());
                ui.painter().rect_stroke(
                    response.rect.expand(1.0),
                    2.0,
                    stroke,
                    egui::StrokeKind::Outside,
                );
            }
            if response.clicked() && !selected {
                *chosen = Some(color.guid);
                changed = true;
            }
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use opennml_control::EditorMode;
    use opennml_document::Command;
    use opennml_document::brush::BrushTool;
    use opennml_world::terrain::Terrain;

    use super::ids;
    use crate::editor::{Action, Editor};
    use crate::terrain::{StrokePreview, TerrainTool};
    use crate::testkit::river;

    /// The terrain `preview` after the tint previews among `actions`, as the map view shows them.
    fn show(preview: &mut Terrain, actions: &[Action]) {
        for action in actions {
            if let Action::PreviewStroke(StrokePreview::Tints(tints)) = action {
                preview.set_tints(tints.iter().copied());
            }
        }
    }

    /// World position of grid point `(x, z)`.
    fn grid_point(editor: &Editor, x: usize, z: usize) -> [f32; 2] {
        let p = &editor.doc.as_ref().unwrap().terrain().params;
        [x as f32 * p.size_x, z as f32 * p.size_z]
    }

    /// Grid point in the middle of the level, shifted by `dx` tiles.
    fn middle(editor: &Editor, dx: usize) -> (usize, usize) {
        let terrain = editor.doc.as_ref().unwrap().terrain();
        (terrain.dim_x() / 2 + dx, terrain.dim_z() / 2)
    }

    /// A color of the project other than the tint at grid point `(x, z)`.
    fn other_color(editor: &Editor, (x, z): (usize, usize)) -> u32 {
        let doc = editor.doc.as_ref().unwrap();
        let here = doc.tint(x, z);
        *doc.project_colors()
            .keys()
            .find(|&&guid| Some(guid) != here)
            .unwrap()
    }

    fn tint_mode(editor: &mut Editor) {
        editor.set_mode(EditorMode::Terrain).unwrap();
        editor.terrain_tools.choose(TerrainTool::Tint);
    }

    /// The tint brush paints the chosen tint: press, drag and release give one brush stroke with the tint tool; the
    /// map view showed the colors while dragging as the document has them afterwards. "No tint" removes them again,
    /// and a discarded stroke shows the document's colors.
    #[test]
    fn the_tint_brush_paints_the_chosen_tint_in_one_stroke_as_previewed() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        tint_mode(&mut editor);
        let before = editor.doc.as_ref().unwrap().terrain().clone();
        let mut preview = before.clone();
        let start = middle(&editor, 0);
        let color = other_color(&editor, start);
        editor.terrain_tools.tint = Some(color);

        show(
            &mut preview,
            &editor.press_stroke(grid_point(&editor, start.0, start.1), true),
        );
        for dx in [1, 2, 3] {
            let (x, z) = middle(&editor, dx);
            show(&mut preview, &editor.drag_stroke(grid_point(&editor, x, z)));
        }
        let doc = editor.doc.as_ref().unwrap();
        assert!(!doc.is_modified(), "the document stays while dragging");
        assert_ne!(preview.vertices, before.vertices);

        let actions = editor.release_stroke();
        assert!(
            matches!(&actions[..], [Action::TerrainChanged(c), Action::ObjectsChanged] if c.tints.is_some()),
            "{actions:?}"
        );
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.terrain().vertices, preview.vertices);
        let (x, z) = middle(&editor, 2);
        assert_eq!(doc.tint(x, z), Some(color));
        match doc.next_undo() {
            Some(Command::BrushStroke { tool, points, .. }) => {
                assert_eq!(*tool, BrushTool::Tint { color: Some(color) });
                assert_eq!(points.len(), 4);
            }
            other => panic!("{other:?}"),
        }

        // A discarded stroke of "no tint" shows the document's colors again.
        let mut preview = doc.terrain().clone();
        let painted = preview.vertices.clone();
        editor.terrain_tools.tint = None;
        show(
            &mut preview,
            &editor.press_stroke(grid_point(&editor, x, z), false),
        );
        assert_ne!(preview.vertices, painted);
        show(&mut preview, &editor.cancel_stroke());
        assert_eq!(preview.vertices, painted);

        // Released, it removes the tint.
        editor.press_stroke(grid_point(&editor, x, z), false);
        editor.release_stroke();
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.tint(x, z), None);
        assert!(matches!(
            doc.next_undo(),
            Some(Command::BrushStroke {
                tool: BrushTool::Tint { color: None },
                ..
            })
        ));
        editor.undo();
        editor.undo();
        let doc = editor.doc.as_ref().unwrap();
        assert!(!doc.is_modified(), "two steps");
        assert_eq!(doc.terrain().vertices, before.vertices);
    }

    /// The pipette takes the tint of the grid point nearest to the click and switches back to the brush; it starts
    /// no stroke. An untinted grid point gives "no tint"; outside the map the pipette takes nothing and stays.
    #[test]
    fn the_pipette_takes_the_tint_of_the_nearest_grid_point_and_switches_back_to_the_brush() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        tint_mode(&mut editor);
        let (x, z) = middle(&editor, 0);
        let color = other_color(&editor, (x, z));
        editor.execute(Command::SetTintRect {
            rect: [x as u32, z as u32, x as u32, z as u32],
            color: Some(color),
        });
        let p = grid_point(&editor, x, z);
        let size = editor.doc.as_ref().unwrap().terrain().params.size_x;
        let undo = editor.doc.as_ref().unwrap().next_undo().cloned();

        editor.terrain_tools.pipette = true;
        // A third of a tile off the grid point: it is still the nearest.
        assert!(
            editor
                .press_stroke([p[0] + size / 3.0, p[1] - size / 3.0], false)
                .is_empty()
        );
        assert_eq!(editor.terrain_tools.tint, Some(color));
        assert!(!editor.terrain_tools.pipette, "back to the brush");
        assert!(editor.stroke.is_none());
        assert_eq!(
            editor.doc.as_ref().unwrap().next_undo().cloned(),
            undo,
            "no command"
        );

        // An untinted grid point gives "no tint".
        editor.execute(Command::SetTintRect {
            rect: [x as u32 + 1, z as u32, x as u32 + 1, z as u32],
            color: None,
        });
        editor.terrain_tools.pipette = true;
        editor.press_stroke([p[0] + size, p[1]], false);
        assert_eq!(editor.terrain_tools.tint, None);
        assert!(!editor.terrain_tools.pipette);

        editor.terrain_tools.tint = Some(color);
        editor.terrain_tools.pipette = true;
        editor.status = None;
        editor.press_stroke([-1000.0, -1000.0], false);
        assert_eq!(editor.terrain_tools.tint, Some(color));
        assert!(editor.terrain_tools.pipette);
        assert!(editor.status.is_some());
    }

    /// An agent reads the colors of the project and tints with them over the control channel: a rect and a stroke
    /// of "no tint", each one step; `state` names the tint tool and the chosen tint.
    #[test]
    fn an_agent_reads_the_tint_colors_and_tints_with_them() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let run = |editor: &mut Editor, line: serde_json::Value| {
            let request: opennml_control::Request = serde_json::from_value(line).unwrap();
            request.command.validate()?;
            crate::control::execute(editor, request.command)
        };
        let reply = run(
            &mut editor,
            serde_json::json!({"id": 1, "cmd": "editor_query", "query": {"kind": "tint_colors"}}),
        )
        .unwrap();
        let colors = reply.value["colors"].as_array().unwrap().clone();
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(colors.len(), doc.project_colors().len());
        let first = doc.project_colors().values().next().unwrap();
        assert_eq!(
            colors[0],
            serde_json::json!({"guid": first.guid, "name": first.name, "rgb": first.rgb()})
        );
        let guid = first.guid;

        let reply = run(
            &mut editor,
            serde_json::json!({"id": 2, "cmd": "editor_command",
                   "command": {"op": "set_tint_rect", "rect": [0, 0, 2, 2], "color": guid}}),
        )
        .unwrap();
        assert!(
            matches!(&reply.actions[..], [Action::TerrainChanged(c), Action::ObjectsChanged] if c.tints.is_some()),
            "{:?}",
            reply.actions
        );
        assert_eq!(reply.value["undo"]["op"], "set_tint_rect");
        assert_eq!(editor.doc.as_ref().unwrap().tint(1, 1), Some(guid));

        run(
            &mut editor,
            serde_json::json!({"id": 3, "cmd": "editor_command",
                   "command": {"op": "brush_stroke", "tool": {"kind": "tint", "color": null},
                               "brush": {"radius": 1.5, "strength": 1.0, "falloff": 0.0},
                               "points": [[128.0, 128.0]]}}),
        )
        .unwrap();
        assert_eq!(editor.doc.as_ref().unwrap().tint(1, 1), None);
        let wrong = run(
            &mut editor,
            serde_json::json!({"id": 4, "cmd": "editor_command",
                   "command": {"op": "set_tint_rect", "rect": [0, 0, 1, 1], "color": 999_999}}),
        )
        .unwrap_err();
        assert!(wrong.contains("999999"), "{wrong}");

        let state = |editor: &mut Editor| {
            crate::control::execute(editor, opennml_control::Command::State)
                .unwrap()
                .value
        };
        assert_eq!(state(&mut editor)["tint"], serde_json::Value::Null);
        editor.terrain_tools.choose(TerrainTool::Tint);
        editor.terrain_tools.tint = Some(guid);
        let value = state(&mut editor);
        assert_eq!(value["tool"], "tint");
        assert_eq!(value["tint"], guid);
    }

    /// A tint is called by the name of its color in the project file (as the hover of its swatch and the line
    /// "Chosen" show it), a color without name by its RGB values; "no tint" and a color the project lacks have their
    /// own labels.
    #[test]
    fn a_tint_is_called_by_the_name_of_its_color() {
        use std::collections::BTreeMap;

        use opennml_formats::prj::ProjectColor;
        let color = |guid: u32, name: &str, diffuse: u32| {
            (
                guid,
                ProjectColor {
                    guid,
                    name: name.into(),
                    diffuse,
                },
            )
        };
        let colors = BTreeMap::from([
            color(0, "Weiß (255, 255, 255) ", 0x00ff_ffff),
            color(17, "Blut 1", 0x0000_009d),
            color(30, " ", 0x0011_2233),
        ]);
        let t = crate::texts::Texts {
            version: opennml_rda::GameVersion::German,
        };
        let name = |chosen| super::tint_name(t, &colors, chosen);
        assert_eq!(name(Some(17)), "Blut 1");
        assert_eq!(name(Some(0)), "Weiß (255, 255, 255)");
        assert_eq!(name(Some(30)), "(51, 34, 17)");
        assert_eq!(name(None), "Keine Tönung");
        assert_eq!(name(Some(99)), "99");
    }

    /// Every text of the tints exists in both languages.
    #[test]
    fn every_tint_text_exists_in_both_languages() {
        crate::texts::assert_texts_exist(ids::TINT..=ids::WHOLE_GRID_POINTS);
    }
}
