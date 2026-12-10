//! Commands on the water values and the steepness limit of a level (`.wld` `[TERRAIN]`: `WATER_*`, `PATH_NORMAL`).
//!
//! Like the other terrain commands they keep [`Document::terrain`] in step with the files and add their change to
//! [`Document::take_terrain_change`]. Undo keeps the `[TERRAIN]` block and the blocks of the objects that went along
//! with the water, so it is byte-identical.

use std::collections::BTreeMap;

use opennml_formats::prj::ProjectTexture;
use opennml_formats::wld::{ObjectBlock, TerrainBlock, TerrainParams};

use super::Document;
use super::history::Undo;
use crate::command::{Command, CommandError, WaterValues};

/// Largest `WATER_MAXDEPTH` the editor writes (the shipped levels use up to some hundreds).
const MAX_DEPTH: i32 = 100_000;
/// Largest `WATER_TEXTURETILING` the editor writes.
const MAX_TILING: i32 = 1000;

/// What puts the state before a water or steepness limit command back.
#[derive(Debug, Clone)]
pub(in crate::document) struct WaterUndo {
    /// The `[TERRAIN]` block before the command.
    block: TerrainBlock,
    /// The parameters of the terrain before the command.
    params: TerrainParams,
    /// Blocks of the objects that went along with the water (index in the `.wld`).
    objects: Vec<(usize, ObjectBlock)>,
}

impl Document {
    /// The textures of the project file of the level by `TEX_GUID` (for the water textures and the ground textures).
    pub fn project_textures(&self) -> &BTreeMap<u32, ProjectTexture> {
        &self.project.textures
    }

    /// Carries out a water or steepness limit command; `None` for other commands. Checks everything before changing
    /// anything.
    pub(super) fn apply_water(&mut self, command: &Command) -> Option<Result<Undo, CommandError>> {
        let result = match command {
            Command::SetWater(values) => self.set_water(values),
            Command::SetSteepnessLimit { limit } => self.set_steepness_limit(*limit),
            _ => return None,
        };
        Some(result.map(Undo::Water))
    }

    /// Puts the state before a water or steepness limit command back.
    pub(super) fn revert_water(&mut self, undo: WaterUndo) {
        for (index, block) in undo.objects.into_iter().rev() {
            self.wld.replace_object_block(index, block);
        }
        self.wld.replace_terrain_block(undo.block);
        let change = self.terrain.set_water_and_steepness(&undo.params);
        self.terrain_change.merge(&change);
    }

    fn set_water(&mut self, values: &WaterValues) -> Result<WaterUndo, CommandError> {
        if values.level.is_some_and(|level| !level.is_finite()) {
            return Err(CommandError::NotFinite);
        }
        in_range("max_depth", values.max_depth, 1, MAX_DEPTH)?;
        in_range("min_alpha", values.min_alpha, 0, 255)?;
        in_range("max_alpha", values.max_alpha, 0, 255)?;
        in_range("texture_tiling", values.texture_tiling, 1, MAX_TILING)?;
        let known = |guid: u32| {
            if self.project.textures.contains_key(&guid) {
                Ok(())
            } else {
                Err(CommandError::UnknownTexture(guid))
            }
        };
        for guid in [values.base_texture, values.refraction_texture]
            .into_iter()
            .flatten()
        {
            known(guid)?;
        }

        let old = &self.terrain.params;
        let mut params = old.clone();
        let mut lines = Vec::new();
        if let Some(level) = values.level {
            let (text, level) = float(level);
            if level.to_bits() != old.water_level.to_bits() {
                params.water_level = level;
                lines.push(("WATER_LEVEL", text));
            }
        }
        let mut int = |key: &'static str, value: Option<i32>, field: &mut i32| {
            if let Some(value) = value.filter(|v| v != field) {
                *field = value;
                lines.push((key, value.to_string()));
            }
        };
        int(
            "WATER_MAXDEPTH",
            values.max_depth,
            &mut params.water_max_depth,
        );
        int(
            "WATER_MINALPHA",
            values.min_alpha,
            &mut params.water_min_alpha,
        );
        int(
            "WATER_MAXALPHA",
            values.max_alpha,
            &mut params.water_max_alpha,
        );
        int(
            "WATER_TEXTURETILING",
            values.texture_tiling,
            &mut params.water_texture_tiling,
        );
        if let Some(on) = values.use_texture.filter(|&on| on != old.water_use_texture) {
            params.water_use_texture = on;
            lines.push(("WATER_USETEXTURE", u8::from(on).to_string()));
        }
        let mut guid = |key: &'static str, value: Option<u32>, field: &mut u32| {
            if let Some(value) = value.filter(|v| v != field) {
                *field = value;
                lines.push((key, value.to_string()));
            }
        };
        guid(
            "WATER_BASE_TEXTUREGUID",
            values.base_texture,
            &mut params.water_base_texture,
        );
        guid(
            "WATER_REFRACTION_TEXTUREGUID",
            values.refraction_texture,
            &mut params.water_refraction_texture,
        );
        // With a missing texture the game draws no water at all.
        if params.water_use_texture {
            known(params.water_base_texture)?;
            known(params.water_refraction_texture)?;
        }
        self.write_terrain(lines, params)
    }

    fn set_steepness_limit(&mut self, limit: f32) -> Result<WaterUndo, CommandError> {
        if !limit.is_finite() {
            return Err(CommandError::NotFinite);
        }
        if !(0.0..=1.0).contains(&limit) {
            return Err(CommandError::InvalidTerrainValue {
                field: "limit".into(),
                value: limit.to_string(),
                allowed: "0-1".into(),
            });
        }
        let (text, limit) = float(limit);
        let mut params = self.terrain.params.clone();
        let mut lines = Vec::new();
        if limit.to_bits() != params.path_normal.to_bits() {
            params.path_normal = limit;
            lines.push(("PATH_NORMAL", text));
        }
        self.write_terrain(lines, params)
    }

    /// Writes `lines` (key, value) into `[TERRAIN]`, sets `params` in the terrain and lets the objects that stood on
    /// the ground ([`Document::ground_height`]) go along with it. [`CommandError::NothingToChange`] without lines.
    fn write_terrain(
        &mut self,
        lines: Vec<(&str, String)>,
        params: TerrainParams,
    ) -> Result<WaterUndo, CommandError> {
        if lines.is_empty() {
            return Err(CommandError::NothingToChange);
        }
        let block = self
            .wld
            .terrain_block()
            .ok_or_else(|| CommandError::File("the world file has no [TERRAIN] block".into()))?;
        let on_ground = self.objects_on_ground();
        for (key, value) in lines {
            self.wld
                .set_terrain_value(key, &value)
                .expect("the block exists and numbers are words");
        }
        let before = self.terrain.params.clone();
        let change = self.terrain.set_water_and_steepness(&params);

        let mut objects = Vec::new();
        for (index, guid, ground) in on_ground {
            let [x, _, z] = self.wld.object(index).map_or([0.0; 3], |o| o.position);
            let after = self.ground_height(guid, x, z);
            if after.to_bits() != ground.to_bits() {
                objects.push((index, self.wld.object_block(index).clone()));
                self.wld.set_object_position(index, [x, after, z]);
            }
        }
        self.terrain_change.merge(&change);
        Ok(WaterUndo {
            block,
            params: before,
            objects,
        })
    }
}

/// `%f` as the original editor writes floats, and the value the game reads back from it.
fn float(value: f32) -> (String, f32) {
    let text = format!("{value:.6}");
    let read = text.parse().expect("a formatted float");
    (text, read)
}

/// [`CommandError::InvalidTerrainValue`] if `value` lies outside `min..=max`.
fn in_range(field: &str, value: Option<i32>, min: i32, max: i32) -> Result<(), CommandError> {
    match value {
        Some(value) if !(min..=max).contains(&value) => Err(CommandError::InvalidTerrainValue {
            field: field.into(),
            value: value.to_string(),
            allowed: format!("{min}-{max}"),
        }),
        _ => Ok(()),
    }
}
