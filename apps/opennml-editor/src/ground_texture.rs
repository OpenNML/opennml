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
        for group in groups(textures) {
            ui.small(t.fill(ids::GROUP, &[&group.group.to_string()]));
            ui.horizontal_wrapped(|ui| {
                for (guid, name) in &group.textures {
                    let selected = *chosen == Some(*guid);
                    let preview = textures
                        .get(guid)
                        .and_then(|texture| self.preview(ui.ctx(), vfs, &texture.file));
                    let button = match preview {
                        Some(handle) => egui::Button::image(
                            egui::Image::new(&handle)
                                .fit_to_exact_size(egui::vec2(PREVIEW_SIZE, PREVIEW_SIZE)),
                        ),
                        None => egui::Button::new(name.as_str()),
                    };
                    let response = ui
                        .add(button.selected(selected))
                        .on_hover_text(format!("{name} ({guid})"));
                    if response.clicked() && !selected {
                        *chosen = Some(*guid);
                        changed = true;
                    }
                }
            });
        }
        changed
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
                    let small = image::imageops::thumbnail(&image, PREVIEW_PIXELS, PREVIEW_PIXELS);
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
