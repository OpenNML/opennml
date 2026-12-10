//! The overlay "walkability" of the editor mode terrain: it colors the tiles half transparent as walkable, steep,
//! shallow water, deep water or not buildable ([`Walkability`], the simulation's classification of the tiles).
//!
//! The state lives in the [`Editor`] without egui: whether the overlay is shown, and the walkability of the
//! document's tiles, computed anew after every change of the document's terrain ([`classifies_anew`]: command, undo,
//! redo) and on opening a level. The map view shows it in the editor mode terrain through the renderer, on the
//! terrain with the depth test (hills and objects in front cover it); while it previews a brush stroke or a water
//! value it classifies the terrain it shows instead (`MapPane::update_walkability`).

use opennml_document::terrain_query::{Walkability, WalkabilityMap};
use opennml_world::terrain::TerrainChange;

use crate::editor::Editor;
use crate::texts::Texts;

/// Own texts of the overlay: 99 930-99 959.
pub mod ids {
    pub const WALKABILITY: i32 = 99_930;
    pub const WALKABILITY_HINT: i32 = 99_931;
    pub const WALKABLE: i32 = 99_932;
    pub const STEEP: i32 = 99_933;
    pub const SHALLOW_WATER: i32 = 99_934;
    pub const DEEP_WATER: i32 = 99_935;
    pub const NOT_BUILDABLE: i32 = 99_936;
}

/// The overlay "walkability": shown or not, and what it shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WalkabilityOverlay {
    /// The overlay is switched on (it is drawn in the editor mode terrain).
    pub shown: bool,
    /// Walkability of the document's tiles while the overlay is shown; `None` otherwise or without a document.
    pub map: Option<WalkabilityMap>,
}

impl Editor {
    /// Switches the overlay "walkability" on or off.
    pub fn show_walkability(&mut self, shown: bool) {
        self.walkability.shown = shown;
        self.refresh_walkability();
    }

    /// Computes the walkability of the document's tiles anew if the overlay is shown; every change of the document
    /// calls it.
    pub(crate) fn refresh_walkability(&mut self) {
        self.walkability.map = match (&self.doc, self.walkability.shown) {
            (Some(doc), true) => Some(doc.walkability_map()),
            _ => None,
        };
    }
}

/// A change of the terrain changes the classification of its tiles: heights, ground textures (their texture bits
/// mark tiles not buildable), water values or the steepness limit.
pub fn classifies_anew(change: &TerrainChange) -> bool {
    change.heights.is_some() || change.tiles.is_some() || change.water_params || change.steepness
}

/// Name of a class in the legend.
fn name(walkability: Walkability) -> i32 {
    match walkability {
        Walkability::Walkable => ids::WALKABLE,
        Walkability::Steep => ids::STEEP,
        Walkability::ShallowWater => ids::SHALLOW_WATER,
        Walkability::DeepWater => ids::DEEP_WATER,
        Walkability::NotBuildable => ids::NOT_BUILDABLE,
    }
}

/// Color of a class on the map (RGBA, half transparent).
pub fn color(walkability: Walkability) -> [u8; 4] {
    match walkability {
        Walkability::Walkable => [70, 200, 70, 60],
        Walkability::Steep => [230, 70, 40, 120],
        Walkability::ShallowWater => [90, 210, 240, 100],
        Walkability::DeepWater => [30, 60, 210, 120],
        Walkability::NotBuildable => [240, 200, 40, 110],
    }
}

/// The part of the left panel in the editor mode terrain: the switch of the overlay and its legend. `true` if the
/// switch was clicked (`shown` holds the new value).
pub(crate) fn section(ui: &mut egui::Ui, t: Texts, shown: &mut bool) -> bool {
    let clicked = ui
        .checkbox(shown, t.get(ids::WALKABILITY))
        .on_hover_text(t.get(ids::WALKABILITY_HINT))
        .clicked();
    if *shown {
        ui.horizontal_wrapped(|ui| {
            for walkability in Walkability::ALL {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                let [r, g, b, _] = color(walkability);
                ui.painter()
                    .rect_filled(rect, 2.0, egui::Color32::from_rgb(r, g, b));
                ui.label(t.get(name(walkability)));
            }
        });
    }
    clicked
}

#[cfg(test)]
mod tests {
    use opennml_control::EditorMode;
    use opennml_document::Command;
    use opennml_document::terrain_query::Walkability;
    use opennml_rda::GameVersion;
    use opennml_ui::own_texts;
    use serde_json::{Value, json};

    use super::ids;

    /// A map of 256 x 256 tiles.
    const TRIBES: &str = "data/levels/multiplayer/[8players]-tribes.lvl";
    use crate::editor::Editor;
    use crate::testkit::river;

    fn run(editor: &mut Editor, line: Value) -> Result<Value, String> {
        let request: opennml_control::Request = serde_json::from_value(line).unwrap();
        request.command.validate()?;
        crate::control::execute(editor, request.command).map(|reply| reply.value)
    }

    fn query(editor: &mut Editor, query: Value) -> Value {
        run(
            editor,
            json!({"id": 1, "cmd": "editor_query", "query": query.clone()}),
        )
        .unwrap_or_else(|e| panic!("{query}: {e}"))
    }

    /// The overlay is off at first; switched on it shows the walkability of the document, and after every command,
    /// undo and redo (surface or control channel) the walkability of the changed document. It stays on over a
    /// switch of the editor mode and opening a level.
    #[test]
    fn the_overlay_is_switched_and_follows_commands_undo_and_redo() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let current = |editor: &Editor| Some(editor.doc.as_ref().unwrap().walkability_map());
        assert!(!editor.walkability.shown);
        assert_eq!(editor.walkability.map, None);
        assert_eq!(
            crate::query::editor_state(&editor)["walkability_overlay"],
            false
        );
        editor.show_walkability(true);
        let before = current(&editor);
        assert_eq!(editor.walkability.map, before);
        assert_eq!(
            crate::query::editor_state(&editor)["walkability_overlay"],
            true
        );

        // A plateau in the middle of the river: steep edges, dry land where water was.
        editor.execute(Command::SetHeightRect {
            rect: [20, 20, 40, 40],
            height: 600.0,
        });
        let plateau = current(&editor);
        assert_ne!(plateau, before);
        assert_eq!(editor.walkability.map, plateau);
        editor.undo();
        assert_eq!(editor.walkability.map, before);
        editor.redo();
        assert_eq!(editor.walkability.map, plateau);

        // The control channel goes the same way; the water level puts the plateau's foot under water.
        run(
            &mut editor,
            json!({"id": 2, "cmd": "editor_command", "command": {"op": "set_water", "level": 300.0}}),
        )
        .unwrap();
        assert_eq!(editor.walkability.map, current(&editor));
        assert_ne!(editor.walkability.map, plateau);
        run(&mut editor, json!({"id": 3, "cmd": "editor_undo"})).unwrap();
        assert_eq!(editor.walkability.map, plateau);

        // A ground texture whose bits forbid building marks the tile not buildable, also after undo and redo.
        let doc = editor.doc.as_ref().unwrap();
        let no_build = doc
            .project_textures()
            .values()
            .find(|t| t.bits & 4 != 0)
            .map(|t| t.guid)
            .expect("a texture not to build on");
        let map = editor.walkability.map.clone().unwrap();
        let [x, z] = (0..map.dim_z)
            .flat_map(|z| (0..map.dim_x).map(move |x| [x, z]))
            .find(|&[x, z]| map.get(x, z) == Walkability::Walkable)
            .unwrap();
        let rect = [x as u32, z as u32, x as u32, z as u32];
        assert!(
            !editor
                .execute(Command::SetTextureRect {
                    rect,
                    guid: no_build
                })
                .is_empty()
        );
        let painted = editor.walkability.map.clone().unwrap();
        assert_eq!(painted.get(x, z), Walkability::NotBuildable);
        assert_eq!(Some(painted.clone()), current(&editor));
        editor.undo();
        assert_eq!(
            editor.walkability.map.as_ref().unwrap().get(x, z),
            Walkability::Walkable
        );
        editor.redo();
        assert_eq!(editor.walkability.map, Some(painted));

        editor.set_mode(EditorMode::Terrain).unwrap();
        editor.set_mode(EditorMode::Objects).unwrap();
        assert!(editor.walkability.shown);
        editor.show_walkability(false);
        assert_eq!(editor.walkability.map, None);
        editor.execute(Command::SetSteepnessLimit { limit: 0.95 });
        assert_eq!(editor.walkability.map, None, "nothing computed while off");

        // Switched on by an agent; it stays on when another level opens.
        let state = run(
            &mut editor,
            json!({"id": 4, "cmd": "editor_overlay", "walkability": true}),
        )
        .unwrap();
        assert_eq!(state["walkability_overlay"], true);
        assert_eq!(editor.walkability.map, current(&editor));
        run(
            &mut editor,
            json!({"id": 6, "cmd": "editor_open", "level": crate::testkit::RIVER, "discard": true}),
        )
        .unwrap();
        assert_eq!(editor.walkability.map, before);
        let state = run(
            &mut editor,
            json!({"id": 7, "cmd": "editor_overlay", "walkability": false}),
        )
        .unwrap();
        assert_eq!(state["walkability_overlay"], false);
        assert_eq!(editor.walkability.map, None);
    }

    /// An agent reads the terrain: at a place, as a raster and the walkability of a rect, and the water values it
    /// set; too large and wrong rects are refused.
    #[test]
    fn an_agent_queries_the_terrain() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let doc = editor.doc.as_ref().unwrap();
        let terrain = doc.terrain();
        let (dim_x, dim_z) = (terrain.dim_x() as u32, terrain.dim_z() as u32);
        let [x, z] = [
            terrain.params.width() / 2.0 + 10.0,
            terrain.params.depth() / 3.0,
        ];
        let height = terrain.height_at(x, z);
        let at = doc.terrain_at(x, z).unwrap();
        let walkability = doc.walkability([0, 0, dim_x - 1, 9]).unwrap();
        let raster = doc.terrain_raster([4, 5, 6, 8]).unwrap();

        let answer = query(&mut editor, json!({"kind": "terrain_at", "x": x, "z": z}));
        assert_eq!(answer["height"], json!(height));
        assert_eq!(answer["tile"], json!(at.tile));
        assert_eq!(answer["texture"], json!(at.texture));
        assert!(answer["texture_name"].is_string(), "{answer}");
        assert_eq!(answer["walkability"], json!(at.walkability.name()));
        assert_eq!(answer["grid_point"], json!(at.grid_point));
        assert_eq!(answer["tint"], json!(at.tint));

        let answer = query(
            &mut editor,
            json!({"kind": "terrain_raster", "rect": [4, 5, 6, 8]}),
        );
        assert_eq!(answer["rect"], json!([4, 5, 6, 8]));
        assert_eq!(answer["heights"], json!(raster.heights));
        assert_eq!(answer["heights"].as_array().unwrap().len(), 5);
        assert_eq!(answer["heights"][0].as_array().unwrap().len(), 4);
        assert_eq!(answer["textures"], json!(raster.textures));
        assert_eq!(answer["tints"], json!(raster.tints));

        let rect = [0, 0, dim_x - 1, 9];
        let answer = query(&mut editor, json!({"kind": "walkability", "rect": rect}));
        let rows: Vec<String> = walkability
            .iter()
            .map(|row| row.iter().map(|w| w.letter()).collect())
            .collect();
        assert_eq!(answer["rows"], json!(rows));
        assert_eq!(answer["legend"]["."], "walkable");
        assert_eq!(answer["legend"]["="], "deep_water");
        let counted: u64 = Walkability::ALL
            .iter()
            .map(|w| answer["counts"][w.name()].as_u64().unwrap())
            .sum();
        assert_eq!(counted, u64::from(dim_x) * 10);

        // The water values and the steepness limit read back what an agent set.
        run(
            &mut editor,
            json!({"id": 2, "cmd": "editor_command", "command": {"op": "set_water", "level": -42.5, "max_depth": 333}}),
        )
        .unwrap();
        run(
            &mut editor,
            json!({"id": 3, "cmd": "editor_command", "command": {"op": "set_steepness_limit", "limit": 0.75}}),
        )
        .unwrap();
        let water = query(&mut editor, json!({"kind": "water"}));
        assert_eq!(water["level"], -42.5);
        assert_eq!(water["max_depth"], 333);
        assert_eq!(water["steepness_limit"], 0.75);
        for field in [
            "min_alpha",
            "max_alpha",
            "use_texture",
            "base_texture",
            "refraction_texture",
            "texture_tiling",
        ] {
            assert!(!water[field].is_null(), "{field}: {water}");
        }

        let wrong = |editor: &mut Editor, query: Value| {
            run(
                editor,
                json!({"id": 9, "cmd": "editor_query", "query": query}),
            )
            .unwrap_err()
        };
        let outside = wrong(
            &mut editor,
            json!({"kind": "terrain_raster", "rect": [0, 0, dim_x, dim_z - 1]}),
        );
        assert!(outside.contains("invalid: tiles x0 <= x1 <"), "{outside}");
        let swapped = wrong(
            &mut editor,
            json!({"kind": "walkability", "rect": [5, 0, 4, 1]}),
        );
        assert!(swapped.contains("invalid"), "{swapped}");
        let off = wrong(
            &mut editor,
            json!({"kind": "terrain_at", "x": -5.0, "z": 0.0}),
        );
        assert!(off.contains("outside the map"), "{off}");

        // A map of 256 x 256 tiles answers in parts.
        run(
            &mut editor,
            json!({"id": 10, "cmd": "editor_open", "level": TRIBES, "discard": true}),
        )
        .unwrap();
        let large = wrong(
            &mut editor,
            json!({"kind": "terrain_raster", "rect": [0, 0, 64, 63]}),
        );
        assert!(
            large.contains("too large: 4160 tiles, at most 4096"),
            "{large}"
        );
        let large = wrong(
            &mut editor,
            json!({"kind": "walkability", "rect": [0, 0, 255, 64]}),
        );
        assert!(
            large.contains("too large: 16640 tiles, at most 16384"),
            "{large}"
        );
        let part = query(
            &mut editor,
            json!({"kind": "walkability", "rect": [0, 0, 255, 63]}),
        );
        assert_eq!(part["rows"].as_array().unwrap().len(), 64);
        assert_eq!(part["rows"][0].as_str().unwrap().len(), 256);
    }

    #[test]
    fn every_walkability_text_exists_in_both_languages() {
        for version in [GameVersion::German, GameVersion::English] {
            for id in ids::WALKABILITY..=ids::NOT_BUILDABLE {
                assert!(own_texts::text(id, version).is_some(), "{id} {version:?}");
            }
        }
    }
}
