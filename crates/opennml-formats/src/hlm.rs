//! Height map `.hlm`: one 36-byte record per grid point, `(DIM_X + 1) * (DIM_Z + 1)`
//! records, row by row (`z` outer), see `docs/formats/hlm.md`
//! (`Terrain_ReadHlm` `0x0055C090`).
//!
//! [`HlmFile`] is the lossless file model with writer ([`HlmFile::to_bytes`] returns the input
//! byte for byte); [`Heightmap`] is the run-time view derived from it ([`HlmFile::runtime`],
//! [`parse_hlm`]).

use crate::FormatError;
use crate::binary::Reader;

const RECORD: usize = 36;

/// One 36-byte record of the file as stored (`HlmFileRecord`).
#[derive(Debug, Clone, PartialEq)]
pub struct HlmRecord {
    /// `(SIZE_X * column, height, SIZE_Z * row)`.
    pub position: [f32; 3],
    /// Stored normal (`0x0C`).
    pub normal: [f32; 3],
    /// Field `0x18`: read by the original, no use found; 0 in nearly all shipped points.
    pub unknown_18: u32,
    /// Field `0x1C`: like `unknown_18`.
    pub unknown_1c: u32,
    /// `COLOR_GUID` of the project file, `0xFFFFFFFF` = none (white).
    pub color_guid: u32,
}

/// Lossless model of an `.hlm`: all records with every field, grid size from `[TERRAIN]`.
#[derive(Debug, Clone, PartialEq)]
pub struct HlmFile {
    pub verts_x: usize,
    pub verts_z: usize,
    pub records: Vec<HlmRecord>,
}

impl HlmFile {
    /// Reads an `.hlm` for a grid of `dim_x x dim_z` tiles (from `[TERRAIN]` of the `.wld`).
    /// The file size must be exactly `(dim_x + 1) * (dim_z + 1) * 36` bytes.
    pub fn parse(bytes: &[u8], dim_x: u32, dim_z: u32) -> Result<Self, FormatError> {
        let verts_x = dim_x as usize + 1;
        let verts_z = dim_z as usize + 1;
        let expected = verts_x
            .checked_mul(verts_z)
            .and_then(|n| n.checked_mul(RECORD))
            .ok_or_else(|| FormatError::Invalid(format!("grid {dim_x} x {dim_z} too large")))?;
        if bytes.len() != expected {
            return Err(FormatError::Invalid(format!(
                ".hlm has {} bytes, expected {expected} for {dim_x} x {dim_z} tiles",
                bytes.len()
            )));
        }
        let mut r = Reader::new(bytes);
        let mut records = Vec::with_capacity(verts_x * verts_z);
        for _ in 0..verts_x * verts_z {
            records.push(HlmRecord {
                position: r.vec3("position")?,
                normal: r.vec3("normal")?,
                unknown_18: r.u32("unknown_18")?,
                unknown_1c: r.u32("unknown_1c")?,
                color_guid: r.u32("color_guid")?,
            });
        }
        r.finish()?;
        Ok(Self {
            verts_x,
            verts_z,
            records,
        })
    }

    /// New file from a run-time view, with the unknown fields 0 (as in nearly all shipped points).
    pub fn from_heightmap(map: &Heightmap) -> Self {
        let records = map
            .points
            .iter()
            .map(|p| HlmRecord {
                position: p.position,
                normal: p.normal,
                unknown_18: 0,
                unknown_1c: 0,
                color_guid: p.color_guid.unwrap_or(u32::MAX),
            })
            .collect();
        Self {
            verts_x: map.verts_x,
            verts_z: map.verts_z,
            records,
        }
    }

    /// Record of grid point `(x, z)`, `x < verts_x`, `z < verts_z`.
    pub fn record(&self, x: usize, z: usize) -> &HlmRecord {
        &self.records[z * self.verts_x + x]
    }

    /// Mutable record of grid point `(x, z)`.
    pub fn record_mut(&mut self, x: usize, z: usize) -> &mut HlmRecord {
        &mut self.records[z * self.verts_x + x]
    }

    /// The file bytes: records in order, every field as stored.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.records.len() * RECORD);
        for r in &self.records {
            for v in r.position.iter().chain(&r.normal) {
                out.extend_from_slice(&v.to_le_bytes());
            }
            for v in [r.unknown_18, r.unknown_1c, r.color_guid] {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }

    /// Run-time view: position, normal and color GUID per point (the unknown fields are not used).
    pub fn runtime(&self) -> Heightmap {
        let points = self
            .records
            .iter()
            .map(|r| HlmPoint {
                position: r.position,
                normal: r.normal,
                color_guid: (r.color_guid != u32::MAX).then_some(r.color_guid),
            })
            .collect();
        Heightmap {
            verts_x: self.verts_x,
            verts_z: self.verts_z,
            points,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HlmPoint {
    /// `(SIZE_X * column, height, SIZE_Z * row)`.
    pub position: [f32; 3],
    /// Stored normal; the game recomputes it (`opennml_world::terrain`).
    pub normal: [f32; 3],
    /// `COLOR_GUID` of the project file; `None` for `0xFFFFFFFF` (white).
    pub color_guid: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Heightmap {
    pub verts_x: usize,
    pub verts_z: usize,
    pub points: Vec<HlmPoint>,
}

impl Heightmap {
    /// Grid point `(x, z)`, `x < verts_x`, `z < verts_z`.
    pub fn point(&self, x: usize, z: usize) -> &HlmPoint {
        &self.points[z * self.verts_x + x]
    }
}

/// Reads an `.hlm` for a grid of `dim_x x dim_z` tiles (from `[TERRAIN]` of the `.wld`).
/// The file size must be exactly `(dim_x + 1) * (dim_z + 1) * 36` bytes.
pub fn parse_hlm(bytes: &[u8], dim_x: u32, dim_z: u32) -> Result<Heightmap, FormatError> {
    HlmFile::parse(bytes, dim_x, dim_z).map(|file| file.runtime())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::flat_heightmap;

    #[test]
    fn hlm_roundtrip_and_indexing() {
        let mut map = flat_heightmap(2, 3, 128.0, -300.0);
        map.points[5].color_guid = Some(16);
        let parsed = parse_hlm(&HlmFile::from_heightmap(&map).to_bytes(), 2, 3).unwrap();
        assert_eq!(parsed, map);
        assert_eq!((parsed.verts_x, parsed.verts_z), (3, 4));
        assert_eq!(parsed.point(2, 1).position, [256.0, -300.0, 128.0]);
        assert_eq!(parsed.point(2, 1).color_guid, Some(16));
    }

    /// Two-by-one tile grid (6 points) as raw bytes; point `i` has height `i`, unknown fields
    /// `0x18 = 0xA0 + i` and `0x1C = 0xB0 + i`, color GUID 7 except point 4 (none).
    fn sample_bytes() -> Vec<u8> {
        let mut out = Vec::new();
        for i in 0..6u32 {
            let (x, z) = ((i % 3) as f32, (i / 3) as f32);
            for v in [x * 128.0, i as f32, z * 128.0, -0.0, 1.0, -0.0] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&(0xA0 + i).to_le_bytes());
            out.extend_from_slice(&(0xB0 + i).to_le_bytes());
            let guid = if i == 4 { u32::MAX } else { 7 };
            out.extend_from_slice(&guid.to_le_bytes());
        }
        out
    }

    #[test]
    fn unchanged_file_writes_identical_bytes_with_unknown_fields() {
        let bytes = sample_bytes();
        let file = HlmFile::parse(&bytes, 2, 1).unwrap();
        assert_eq!(file.to_bytes(), bytes);
    }

    #[test]
    fn changed_height_changes_only_its_bytes() {
        let bytes = sample_bytes();
        let mut file = HlmFile::parse(&bytes, 2, 1).unwrap();
        file.record_mut(1, 1).position[1] = 250.0;
        let written = file.to_bytes();
        // Point (1, 1) is record 4; the height is the second f32 of the record.
        let offset = 4 * 36 + 4;
        assert_eq!(&written[offset..offset + 4], &250.0f32.to_le_bytes());
        assert_eq!(written[..offset], bytes[..offset]);
        assert_eq!(written[offset + 4..], bytes[offset + 4..]);
    }

    #[test]
    fn runtime_view_matches_parse_hlm() {
        let bytes = sample_bytes();
        let view = HlmFile::parse(&bytes, 2, 1).unwrap().runtime();
        assert_eq!(view, parse_hlm(&bytes, 2, 1).unwrap());
        assert_eq!((view.verts_x, view.verts_z), (3, 2));
        assert_eq!(view.point(1, 1).position, [128.0, 4.0, 128.0]);
        assert_eq!(view.point(1, 1).color_guid, None);
        assert_eq!(view.point(2, 1).color_guid, Some(7));
    }
}
