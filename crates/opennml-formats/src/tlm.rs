//! Texture map `.tlm`: `DIM_X * DIM_Z` `u32` values (`TEX_GUID` per tile, index
//! `DIM_X * z + x`), see `docs/formats/tlm.md` (`Terrain_ReadTlm` `0x0055CE70`).
//!
//! The file has no unused bytes, so [`TextureMap`] is both the lossless file model (writer
//! [`TextureMap::to_bytes`]) and the run-time view.

use crate::FormatError;
use crate::binary::Reader;

#[derive(Debug, Clone, PartialEq)]
pub struct TextureMap {
    pub dim_x: usize,
    pub dim_z: usize,
    pub guids: Vec<u32>,
}

impl TextureMap {
    /// `TEX_GUID` of tile `(x, z)`.
    pub fn guid(&self, x: usize, z: usize) -> u32 {
        self.guids[z * self.dim_x + x]
    }

    /// Mutable `TEX_GUID` of tile `(x, z)`.
    pub fn guid_mut(&mut self, x: usize, z: usize) -> &mut u32 {
        &mut self.guids[z * self.dim_x + x]
    }

    /// The file bytes: one `u32` per tile in file order.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.guids.iter().flat_map(|g| g.to_le_bytes()).collect()
    }
}

/// Reads a `.tlm` for `dim_x x dim_z` tiles; the size must be exactly `dim_x * dim_z * 4`.
pub fn parse_tlm(bytes: &[u8], dim_x: u32, dim_z: u32) -> Result<TextureMap, FormatError> {
    let (dim_x, dim_z) = (dim_x as usize, dim_z as usize);
    let expected = dim_x
        .checked_mul(dim_z)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| FormatError::Invalid(format!("grid {dim_x} x {dim_z} too large")))?;
    if bytes.len() != expected {
        return Err(FormatError::Invalid(format!(
            ".tlm has {} bytes, expected {expected} for {dim_x} x {dim_z} tiles",
            bytes.len()
        )));
    }
    let mut r = Reader::new(bytes);
    let guids = r
        .ints::<1>(dim_x * dim_z, "texture_guid")?
        .into_iter()
        .map(|[g]| g as u32)
        .collect();
    r.finish()?;
    Ok(TextureMap {
        dim_x,
        dim_z,
        guids,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tlm_roundtrip_and_indexing() {
        let map = TextureMap {
            dim_x: 2,
            dim_z: 2,
            guids: vec![5, 6, 7, 0xFFFF_FFFF],
        };
        let parsed = parse_tlm(&map.to_bytes(), 2, 2).unwrap();
        assert_eq!(parsed, map);
        assert_eq!(parsed.guid(0, 1), 7);
    }

    /// Three-by-two tiles: GUIDs 5 to 9 in file order, last tile `0xFFFFFFFF`.
    fn sample_bytes() -> Vec<u8> {
        [5u32, 6, 7, 8, 9, u32::MAX]
            .iter()
            .flat_map(|g| g.to_le_bytes())
            .collect()
    }

    #[test]
    fn unchanged_file_writes_identical_bytes() {
        let bytes = sample_bytes();
        assert_eq!(parse_tlm(&bytes, 3, 2).unwrap().to_bytes(), bytes);
    }

    #[test]
    fn changed_tile_changes_only_its_bytes() {
        let bytes = sample_bytes();
        let mut map = parse_tlm(&bytes, 3, 2).unwrap();
        *map.guid_mut(1, 1) = 0x0102_0304;
        let written = map.to_bytes();
        // Tile (1, 1) is value 3 * 1 + 1 = 4.
        assert_eq!(written[16..20], [0x04, 0x03, 0x02, 0x01]);
        assert_eq!(written[..16], bytes[..16]);
        assert_eq!(written[20..], bytes[20..]);
    }

    #[test]
    fn hlm_and_tlm_check_sizes() {
        let map = TextureMap {
            dim_x: 2,
            dim_z: 2,
            guids: vec![1; 4],
        };
        let bytes = map.to_bytes();
        assert!(matches!(
            parse_tlm(&bytes, 2, 3),
            Err(FormatError::Invalid(_))
        ));
        assert!(matches!(
            parse_tlm(&bytes[..15], 2, 2),
            Err(FormatError::Invalid(_))
        ));
        let hlm =
            crate::hlm::HlmFile::from_heightmap(&crate::testutil::flat_heightmap(2, 2, 128.0, 0.0))
                .to_bytes();
        assert!(crate::hlm::parse_hlm(&hlm, 3, 2).is_err());
        assert!(crate::hlm::parse_hlm(&hlm, u32::MAX, u32::MAX).is_err());
    }
}
