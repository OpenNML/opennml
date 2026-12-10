//! Ground textures in the editor: the palette of the ground textures of the project file, each with a preview image,
//! and the texts of the texture brush and its pipette.
//!
//! The palette is a widget of its own ([`TexturePalette::show`] on a chosen `Option<u32>`): the editor mode terrain
//! chooses the texture of the texture brush with it, the dialog of a new level the base texture. It shows the
//! textures the project gives a color of their own on the minimap ([`in_palette`]).

use std::collections::{BTreeMap, HashMap};

use opennml_formats::prj::ProjectTexture;
use opennml_rda::Vfs;

use crate::texts::Texts;

/// Own texts of the ground textures: 99 900-99 929.
pub mod ids {
    pub const TEXTURE: i32 = 99_900;
    pub const TEXTURE_HINT: i32 = 99_901;
    pub const PIPETTE: i32 = 99_902;
    pub const PIPETTE_HINT: i32 = 99_903;
    /// `%s`: the name of the texture.
    pub const CHOSEN: i32 = 99_905;
    pub const NO_TEXTURE_CHOSEN: i32 = 99_906;
    pub const NO_TEXTURE_HERE: i32 = 99_907;
    pub const SET_TEXTURE_RECT_COMMAND: i32 = 99_908;
    pub const WHOLE_TILES: i32 = 99_909;
}

/// Edge of a preview image in the palette (points).
const PREVIEW_SIZE: f32 = 32.0;
/// Edge of the image a preview is scaled to (pixels).
const PREVIEW_PIXELS: u32 = 64;
/// Most height of the palette (points): the 41 textures of the shipped project fit in a panel 300 points wide; in a
/// narrower one the previews scroll.
const PALETTE_HEIGHT: f32 = 260.0;

/// `TEX_MAP_COLOR` (128, 128, 128) of the textures that are no ground textures: the project gives it to the grids
/// (`raster*.tga`), the grey area (`50grey.tga`) and the two water surfaces of the Caribbean water, which no map
/// script paints and which lie on 361 of the 897,280 tiles of the shipped levels. Every other texture has a
/// color of its own.
pub const NO_MAP_COLOR: u32 = 0x0080_8080;

/// Does the palette show `texture`: a ground texture with a color of its own on the minimap (not [`NO_MAP_COLOR`])?
/// The others can still be painted over the control channel.
pub fn in_palette(texture: &ProjectTexture) -> bool {
    texture.map_color != NO_MAP_COLOR
}

/// The ground textures of the palette ([`in_palette`]): `TEX_GUID` and name, by name (then GUID).
pub fn palette(textures: &BTreeMap<u32, ProjectTexture>) -> Vec<(u32, String)> {
    let mut shown: Vec<(u32, String)> = textures
        .values()
        .filter(|texture| in_palette(texture))
        .map(|texture| (texture.guid, texture.name.clone()))
        .collect();
    shown.sort_by(|a, b| (&a.1, a.0).cmp(&(&b.1, b.0)));
    shown
}

/// The palette widget with its preview images, loaded once per texture file (`None`: the image cannot be read; the
/// palette shows the name instead).
#[derive(Default)]
pub struct TexturePalette {
    previews: HashMap<String, Option<egui::TextureHandle>>,
}

impl TexturePalette {
    /// Shows the ground textures of the palette of `textures` ([`palette`]) with their previews (from `vfs`), the
    /// name of each on hover, in a scrolling area of bounded height; a click chooses one into `chosen`. Returns
    /// whether the choice changed.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        t: Texts,
        vfs: &Vfs,
        textures: &BTreeMap<u32, ProjectTexture>,
        chosen: &mut Option<u32>,
    ) -> bool {
        let name = chosen
            .and_then(|guid| textures.get(&guid))
            .map_or_else(|| "-".to_string(), |texture| texture.name.clone());
        ui.label(t.fill(ids::CHOSEN, &[&name]));
        let mut changed = false;
        egui::ScrollArea::vertical()
            .id_salt("ground_texture_palette")
            .max_height(PALETTE_HEIGHT)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (guid, name) in palette(textures) {
                        changed |= self.button(ui, vfs, textures, (guid, &name), chosen);
                    }
                });
            });
        changed
    }

    /// The button of texture `(guid, name)` with its preview; a click chooses it into `chosen`. Returns whether the
    /// choice changed.
    fn button(
        &mut self,
        ui: &mut egui::Ui,
        vfs: &Vfs,
        textures: &BTreeMap<u32, ProjectTexture>,
        (guid, name): (u32, &str),
        chosen: &mut Option<u32>,
    ) -> bool {
        let selected = *chosen == Some(guid);
        let preview = textures
            .get(&guid)
            .and_then(|texture| self.preview(ui.ctx(), vfs, &texture.file));
        let button = match preview {
            Some(handle) => egui::Button::image(
                egui::Image::new(&handle).fit_to_exact_size(egui::vec2(PREVIEW_SIZE, PREVIEW_SIZE)),
            ),
            None => egui::Button::new(name),
        };
        let response = ui.add(button.selected(selected)).on_hover_text(name);
        if response.clicked() && !selected {
            *chosen = Some(guid);
            return true;
        }
        false
    }

    /// The preview of the texture file `file`, loaded and scaled down at the first call.
    fn preview(
        &mut self,
        ctx: &egui::Context,
        vfs: &Vfs,
        file: &str,
    ) -> Option<egui::TextureHandle> {
        self.previews
            .entry(file.to_string())
            .or_insert_with(|| match opennml_world::assets::load_texture(vfs, file) {
                Ok(image) => {
                    let mut small =
                        image::imageops::thumbnail(&image, PREVIEW_PIXELS, PREVIEW_PIXELS);
                    // The terrain draws ground textures opaque.
                    small.pixels_mut().for_each(|p| p.0[3] = 255);
                    let size = [small.width() as usize, small.height() as usize];
                    let pixels = egui::ColorImage::from_rgba_unmultiplied(size, small.as_raw());
                    Some(ctx.load_texture(file, pixels, egui::TextureOptions::LINEAR))
                }
                Err(error) => {
                    log::warn!("Ground texture preview {file}: {error:#}");
                    None
                }
            })
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use opennml_formats::prj::ProjectTexture;

    use super::palette;
    use crate::editor::{Action, Editor};
    use crate::testkit::river;

    /// An agent reads the ground textures of the project and paints with them over the control channel: a rect and a
    /// texture stroke, each one step that tells the host which tiles to rebuild.
    #[test]
    fn an_agent_reads_the_ground_textures_and_paints_with_them() {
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
            serde_json::json!({"id": 1, "cmd": "editor_query", "query": {"kind": "ground_textures"}}),
        )
        .unwrap();
        let textures = reply.value["textures"].as_array().unwrap().clone();
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(textures.len(), doc.project_textures().len());
        // The textures of the palette first (7 are left out), in its order.
        let in_palette: Vec<bool> = textures
            .iter()
            .map(|t| t["palette"].as_bool().unwrap())
            .collect();
        assert_eq!(in_palette.iter().filter(|p| !**p).count(), 7);
        assert!(in_palette.is_sorted_by(|a, b| a >= b), "{in_palette:?}");
        let names: Vec<&str> = textures[..41]
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.is_sorted(), "{names:?}");
        let here = doc.texture_at(64.0, 64.0);
        let guid = textures
            .iter()
            .map(|t| t["guid"].as_u64().unwrap() as u32)
            .find(|&g| Some(g) != here)
            .unwrap();

        let reply = run(
            &mut editor,
            serde_json::json!({"id": 2, "cmd": "editor_command",
                   "command": {"op": "set_texture_rect", "rect": [0, 0, 1, 1], "guid": guid}}),
        )
        .unwrap();
        assert!(
            matches!(&reply.actions[..], [Action::TerrainChanged(c), Action::ObjectsChanged] if c.tiles.is_some()),
            "{:?}",
            reply.actions
        );
        assert_eq!(reply.value["undo"]["op"], "set_texture_rect");
        assert_eq!(
            editor.doc.as_ref().unwrap().texture_at(64.0, 64.0),
            Some(guid)
        );

        run(
            &mut editor,
            serde_json::json!({"id": 3, "cmd": "editor_command",
                   "command": {"op": "brush_stroke", "tool": {"kind": "texture", "guid": guid},
                               "brush": {"radius": 2.0, "strength": 1.0, "falloff": 0.0},
                               "points": [[1000.0, 1000.0], [1500.0, 1000.0]]}}),
        )
        .unwrap();
        assert_eq!(
            editor.doc.as_ref().unwrap().texture_at(1250.0, 1000.0),
            Some(guid)
        );
        let wrong = run(
            &mut editor,
            serde_json::json!({"id": 4, "cmd": "editor_command",
                   "command": {"op": "set_texture_rect", "rect": [0, 0, 1, 1], "guid": 999_999}}),
        )
        .unwrap_err();
        assert!(wrong.contains("999999"), "{wrong}");
    }

    /// The palette of the project stays within a bounded height also in a narrow panel (200 points; it scrolls), so
    /// the controls below it stay in sight.
    #[test]
    fn the_palette_stays_within_a_bounded_height() {
        let dir = tempfile::tempdir().unwrap();
        let Some(editor) = river(dir.path()) else {
            return;
        };
        let textures = editor.doc.as_ref().unwrap().project_textures().clone();
        let mut palette = super::TexturePalette::default();
        let ctx = egui::Context::default();
        let mut height = 0.0;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(200.0, 1000.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let mut chosen = None;
                let t = crate::texts::Texts {
                    version: opennml_rda::GameVersion::English,
                };
                let shown = ui.scope(|ui| palette.show(ui, t, &editor.vfs, &textures, &mut chosen));
                height = shown.response.rect.height();
            });
            output.textures_delta.clear();
        }
        // The palette and the line "Chosen" above it.
        assert!(height <= 290.0, "{height}");
    }

    /// The palette shows the textures with a color of their own on the minimap, sorted by name; those the project
    /// gives the grey of the grids (128, 128, 128) stay out.
    #[test]
    fn the_palette_shows_the_textures_with_an_own_minimap_color_by_name() {
        let texture = |guid: u32, name: &str, map_color: u32| {
            (
                guid,
                ProjectTexture {
                    guid,
                    name: name.into(),
                    file: format!("data/textures/{name}.tga"),
                    bits: 0,
                    group: guid,
                    map_color,
                },
            )
        };
        let textures = BTreeMap::from([
            texture(1, "Wiese", 0x0022_5971),
            texture(2, "raster", 0x0080_8080),
            texture(3, "Sand", 0x00a4_d3e8),
            texture(4, "Erde", 0x0057_9cb0),
            texture(5, "50grey", 0x0080_8080),
        ]);
        let names = |list: &[(u32, &str)]| -> Vec<(u32, String)> {
            list.iter().map(|&(g, n)| (g, n.to_string())).collect()
        };
        assert_eq!(
            palette(&textures),
            names(&[(4, "Erde"), (3, "Sand"), (1, "Wiese")])
        );
    }

    /// Of the 48 textures of the project of the shipped levels the palette leaves out the 4 grids, the grey area and
    /// the two water surfaces of the Caribbean water: no map script names them, and the levels have them on 361 of
    /// 897,280 tiles.
    #[test]
    fn the_palette_leaves_out_the_grids_grey_and_caribbean_water_surfaces() {
        let dir = tempfile::tempdir().unwrap();
        let Some(editor) = river(dir.path()) else {
            return;
        };
        let textures = editor.doc.as_ref().unwrap().project_textures();
        assert_eq!(textures.len(), 48);
        let shown: Vec<u32> = palette(textures).into_iter().map(|(g, _)| g).collect();
        let left_out: Vec<u32> = textures
            .keys()
            .copied()
            .filter(|g| !shown.contains(g))
            .collect();
        assert_eq!(left_out, [34, 35, 39, 40, 41, 42, 43]);
    }
}
