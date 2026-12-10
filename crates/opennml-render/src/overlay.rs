//! Tile overlay of the level editor (not part of the game's renderer): one colored quad per tile of the map, on the
//! terrain or, where the terrain lies below it, on the water level. Drawn after the water with the depth test and
//! the projection with depth bias of the decals, without writing depth: hills and objects in front cover it, the
//! terrain under it does not.

use opennml_world::terrain::Terrain;

use crate::shadows::{DECAL_ATTRIBUTES, DecalVertexGpu, upload};
use crate::shared::{ALPHA_BLEND, PipelineDesc, Shared, pipeline, shader};

/// The quads of the overlay with `colors` (RGBA per tile in file order, z outer and x inner; alpha 0 = no quad) on
/// `terrain`: two triangles per tile with the diagonal of the terrain's own triangles (from `(x + 1, z)` to
/// `(x, z + 1)`), every corner at the height of its grid point, at least the water level. Empty if `colors` does not
/// hold one color per tile.
pub fn overlay_vertices(terrain: &Terrain, colors: &[[u8; 4]]) -> Vec<DecalVertexGpu> {
    let (dim_x, dim_z) = (terrain.dim_x(), terrain.dim_z());
    if colors.len() != dim_x * dim_z {
        return Vec::new();
    }
    let water = terrain.params.water_level;
    let corner = |x: usize, z: usize| {
        let p = terrain.vertex(x, z).position;
        [p.x, p.y.max(water), p.z]
    };
    let mut out = Vec::new();
    for z in 0..dim_z {
        for x in 0..dim_x {
            let color = colors[z * dim_x + x];
            if color[3] == 0 {
                continue;
            }
            let (a, b, c, d) = (
                corner(x, z),
                corner(x + 1, z),
                corner(x, z + 1),
                corner(x + 1, z + 1),
            );
            out.extend([a, b, c, d, c, b].map(|position| DecalVertexGpu {
                position,
                uv: [0.0; 2],
                color,
            }));
        }
    }
    out
}

/// Pipeline and quads of the tile overlay.
pub struct TileOverlayGpu {
    pipeline: wgpu::RenderPipeline,
    /// Colors of the quads now (empty = no overlay).
    colors: Vec<[u8; 4]>,
    buffer: Option<wgpu::Buffer>,
    vertices: u32,
}

impl TileOverlayGpu {
    pub fn new(device: &wgpu::Device, shared: &Shared, color_format: wgpu::TextureFormat) -> Self {
        let layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<DecalVertexGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &DECAL_ATTRIBUTES,
        };
        let module = shader(device, "Tile overlay", include_str!("shaders/markers.wgsl"));
        let pipeline = pipeline(
            device,
            &PipelineDesc {
                label: "Tile overlay",
                layouts: &[&shared.frame_layout],
                module: &module,
                vertex: "vs_overlay",
                fragment: "fs_line",
                buffers: std::slice::from_ref(&layout),
                blend: Some(ALPHA_BLEND),
                depth_write: false,
                cull: false,
                color_format,
            },
        );
        Self {
            pipeline,
            colors: Vec::new(),
            buffer: None,
            vertices: 0,
        }
    }

    /// Shows the overlay with `colors` ([`overlay_vertices`]; empty = none) on `terrain`. Builds the quads only if
    /// the colors differ from the last ones.
    pub fn set(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        terrain: &Terrain,
        colors: &[[u8; 4]],
    ) {
        if self.colors != colors {
            self.colors = colors.to_vec();
            self.build(device, queue, terrain);
        }
    }

    /// Builds the quads anew on the changed `terrain` (heights, water level).
    pub fn terrain_changed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        terrain: &Terrain,
    ) {
        if !self.colors.is_empty() {
            self.build(device, queue, terrain);
        }
    }

    fn build(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, terrain: &Terrain) {
        let vertices = overlay_vertices(terrain, &self.colors);
        self.vertices = vertices.len() as u32;
        upload(
            device,
            queue,
            &mut self.buffer,
            "Tile overlay",
            bytemuck::cast_slice(&vertices),
        );
    }

    /// Draws the quads (after the water).
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, shared: &Shared) {
        let Some(buffer) = self.buffer.as_ref().filter(|_| self.vertices > 0) else {
            return;
        };
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &shared.frame_bind_group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..self.vertices, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennml_formats::prj::Project;
    use opennml_formats::testutil::flat_heightmap;
    use opennml_formats::tlm::TextureMap;
    use opennml_formats::wld::TerrainParams;

    /// 2 x 2 tiles of 128, grid point `(x, z)` at height `10 x + 100 z - 50`, water level 0.
    fn terrain() -> Terrain {
        let params = TerrainParams {
            dim_x: 2,
            dim_z: 2,
            chunk_size: 2,
            water_level: 0.0,
            ..TerrainParams::default()
        };
        let mut hlm = flat_heightmap(2, 2, 128.0, 0.0);
        for point in &mut hlm.points {
            let (x, z) = (point.position[0] / 128.0, point.position[2] / 128.0);
            point.position[1] = 10.0 * x + 100.0 * z - 50.0;
        }
        let map = TextureMap {
            dim_x: 2,
            dim_z: 2,
            guids: vec![1; 4],
        };
        Terrain::new(&params, &hlm, &map, &Project::default()).unwrap()
    }

    #[test]
    fn a_quad_per_colored_tile_on_the_terrain_or_the_water_level() {
        let t = terrain();
        let red = [255, 0, 0, 100];
        let colors = [red, [0, 0, 0, 0], [0, 255, 0, 50], [0, 0, 255, 200]];
        let v = overlay_vertices(&t, &colors);
        // Three tiles with color, two triangles each.
        assert_eq!(v.len(), 3 * 6);
        // Tile (0, 0): corners (0, 0) -50, (1, 0) -40 and (0, 1) 50 under/over the water level 0, (1, 1) 60; the
        // triangles share the diagonal from (1, 0) to (0, 1), like the terrain's.
        let positions: Vec<[f32; 3]> = v[..6].iter().map(|v| v.position).collect();
        assert_eq!(
            positions,
            [
                [0.0, 0.0, 0.0],
                [128.0, 0.0, 0.0],
                [0.0, 50.0, 128.0],
                [128.0, 60.0, 128.0],
                [0.0, 50.0, 128.0],
                [128.0, 0.0, 0.0],
            ]
        );
        assert!(v[..6].iter().all(|v| v.color == red));
        // The second quad is tile (0, 1), the uncolored tile (1, 0) has none.
        assert_eq!(v[6].position, [0.0, 50.0, 128.0]);
        assert_eq!(v[6].color, [0, 255, 0, 50]);
        // Colors that do not fit the map give no quads.
        assert!(overlay_vertices(&t, &[red; 3]).is_empty());
    }

    #[test]
    fn the_overlay_validates_on_the_gpu() {
        use crate::{BackendChoice, CAPTURE_FORMAT, headless_device};
        let Ok((device, queue, _)) = headless_device(BackendChoice::Auto) else {
            eprintln!("no GPU, test skipped");
            return;
        };
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shared = Shared::new(&device);
        let mut t = terrain();
        let mut overlay = TileOverlayGpu::new(&device, &shared, CAPTURE_FORMAT);
        overlay.set(&device, &queue, &t, &[[255, 0, 0, 100]; 4]);
        assert_eq!(overlay.vertices, 24);
        t.set_heights([(1, 1, 500.0)]);
        overlay.terrain_changed(&device, &queue, &t);
        overlay.set(&device, &queue, &t, &[]);
        assert_eq!(overlay.vertices, 0);
        let error = pollster::block_on(scope.pop());
        assert!(error.is_none(), "validation error: {error:?}");
    }
}
