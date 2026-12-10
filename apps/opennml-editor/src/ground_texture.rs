//! Ground textures in the editor: the palette of all ground textures of the project file, sorted by group
//! (`TEX_GROUP_ID`), with a preview image each, and the texts of the texture brush and its pipette.
//!
//! The palette is a widget of its own ([`TexturePalette::show`] on a chosen `Option<u32>`): the editor mode terrain
//! chooses the texture of the texture brush with it, the dialog of a new level the base texture.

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
    /// `%s`: the number of the group.
    pub const GROUP: i32 = 99_904;
    /// `%s`: the name of the texture.
    pub const CHOSEN: i32 = 99_905;
    pub const NO_TEXTURE_CHOSEN: i32 = 99_906;
    pub const NO_TEXTURE_HERE: i32 = 99_907;
    pub const SET_TEXTURE_RECT_COMMAND: i32 = 99_908;
    pub const WHOLE_TILES: i32 = 99_909;
}

/// Edge of a preview image in the palette (points).
const PREVIEW_SIZE: f32 = 40.0;
/// Width of a group of one texture in the palette, with its heading and the spacing (points).
const GROUP_CELL: f32 = 60.0;
/// Edge of the image a preview is scaled to (pixels).
const PREVIEW_PIXELS: u32 = 64;

/// The ground textures of one group of the palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteGroup {
    /// `TEX_GROUP_ID` (0 = none).
    pub group: u32,
    /// `TEX_GUID` and name, sorted by name (then GUID).
    pub textures: Vec<(u32, String)>,
}

/// The ground textures of the project file as the palette shows them: groups ascending, in a group by name.
pub fn groups(textures: &BTreeMap<u32, ProjectTexture>) -> Vec<PaletteGroup> {
    let mut groups: BTreeMap<u32, Vec<(u32, String)>> = BTreeMap::new();
    for texture in textures.values() {
        groups
            .entry(texture.group)
            .or_default()
            .push((texture.guid, texture.name.clone()));
    }
    groups
        .into_iter()
        .map(|(group, mut textures)| {
            textures.sort_by(|a, b| (&a.1, a.0).cmp(&(&b.1, b.0)));
            PaletteGroup { group, textures }
        })
        .collect()
}

/// The palette widget with its preview images, loaded once per texture file (`None`: the image cannot be read; the
/// palette shows the name instead).
#[derive(Default)]
pub struct TexturePalette {
    previews: HashMap<String, Option<egui::TextureHandle>>,
}

impl TexturePalette {
    /// Shows the ground textures of `textures` by group with their previews (from `vfs`); a click chooses one into
    /// `chosen`. Returns whether the choice changed.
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
        // The groups in their order, each under its heading, in a grid as wide as the panel (most groups hold one
        // texture). The project file does not mark which textures are no ground textures (grids, water surfaces),
        // so all show.
        let columns = ((ui.available_width() / GROUP_CELL).floor() as usize).max(1);
        egui::Grid::new("ground_texture_palette")
            .spacing([4.0, 6.0])
            .show(ui, |ui| {
                for (n, group) in groups(textures).into_iter().enumerate() {
                    let label = t.fill(ids::GROUP, &[&group.group.to_string()]);
                    ui.vertical(|ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(&label).small().strong())
                                .wrap_mode(egui::TextWrapMode::Extend),
                        );
                        ui.horizontal(|ui| {
                            for (guid, name) in &group.textures {
                                changed |= self.button(ui, vfs, textures, (*guid, name), chosen);
                            }
                        });
                    });
                    if (n + 1) % columns == 0 {
                        ui.end_row();
                    }
                }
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
        let response = ui
            .add(button.selected(selected))
            .on_hover_text(format!("{name} ({guid})"));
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

    use super::{PaletteGroup, groups};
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
        let groups: Vec<u64> = textures
            .iter()
            .map(|t| t["group"].as_u64().unwrap())
            .collect();
        assert!(groups.is_sorted(), "{groups:?}");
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

    /// The palette sorts the ground textures by group, in a group by name.
    #[test]
    fn the_palette_sorts_the_ground_textures_by_group_and_name() {
        let texture = |guid: u32, name: &str, group: u32| {
            (
                guid,
                ProjectTexture {
                    guid,
                    name: name.into(),
                    file: format!("data/textures/{name}.tga"),
                    bits: 0,
                    group,
                    map_color: 0,
                },
            )
        };
        let textures = BTreeMap::from([
            texture(1, "Wiese", 2),
            texture(2, "Fels", 0),
            texture(3, "Sand", 2),
            texture(4, "Erde", 2),
            texture(5, "Schnee", 1),
        ]);
        let names = |list: &[(u32, &str)]| -> Vec<(u32, String)> {
            list.iter().map(|&(g, n)| (g, n.to_string())).collect()
        };
        assert_eq!(
            groups(&textures),
            vec![
                PaletteGroup {
                    group: 0,
                    textures: names(&[(2, "Fels")]),
                },
                PaletteGroup {
                    group: 1,
                    textures: names(&[(5, "Schnee")]),
                },
                PaletteGroup {
                    group: 2,
                    textures: names(&[(4, "Erde"), (3, "Sand"), (1, "Wiese")]),
                },
            ]
        );
    }
}
