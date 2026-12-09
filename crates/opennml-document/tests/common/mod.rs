//! Synthetic installation with levels for the document tests.

#![allow(dead_code)]

use std::path::Path;

use opennml_formats::hlm::HlmFile;
use opennml_formats::testutil::flat_heightmap;
use opennml_formats::tlm::TextureMap;
use opennml_rda::Vfs;
use opennml_rda::testutil::{TestFile, build_rda};

pub const LVL_PATH: &str = "data/levels/test/test.lvl";

pub const LVL: &str = "LEVELFILE V1.08e\r\nPROJECT_FILE \"Data\\Projects\\test.prj\"\r\n[PLAYER]\r\n{\r\n\tPLAYER_NAME \"29081 RED\"\r\n\tPLAYER_PLAYER \"SPA\"\r\n\tPLAYER_TYPE 0\r\n\tPLAYER_COLOR 0\r\n}\r\n[PLAYER]\r\n{\r\n\tPLAYER_NAME \"Dummy\"\r\n\tPLAYER_PLAYER \"PAT\"\r\n\tPLAYER_TYPE 2\r\n\tPLAYER_COLOR 7\r\n}\r\n";
pub const PRJ: &str = "PROJECTFILE V1.08f\r\n[TEXTURE]\r\n{\r\n\tTEX_NAME \"Grass\"\r\n\tTEX_GUID 5\r\n\tTEX_FILENAME \"data\\textures\\grass.tga\"\r\n\tTEX_GROUP_ID 1\r\n}\r\n";
pub const WLD: &str = "WORLDFILE V1.08e\r\n[TERRAIN]\r\n{\r\n\tTERRAIN_DIM_X 2\r\n\tTERRAIN_DIM_Z 2\r\n\tTERRAIN_SIZE_X 128\r\n\tTERRAIN_SIZE_Z 128\r\n\tLIGHT_POSITION 0 1 0\r\n\tLIGHT_COLOR 255 255 255\r\n\tLIGHT_INTENSITY 100\r\n\tCHUNK_SIZE 2\r\n}\r\n[OBJECT]\r\n{\r\n\tOBJ_GUID 4200\r\n\tOBJ_POSITION 100 0 100\r\n\tOBJ_COLOR 0\r\n}\r\n";
pub const LDG: &str = "[TEXT]\r\n";
/// Level script: starts the dialog `gut` twice and the missing dialog `fehlt`.
pub const ABL: &str = "{\r\n[BESCHREIBUNG=a]\r\n[AKTION=n39;gut:Text]\r\n[AKTION=n39;fehlt:Text]\r\n[AKTION=n39;gut:Text]\r\n}\r\n";
pub const DIALOG: &str = "{\r\n[BESCHREIBUNG=d]\r\n[AKTION=n12;x:Text]\r\n}\r\n";
/// A script in the same folder that the level script does not start: not part of the level.
pub const OTHER: &str = "{\r\n[BESCHREIBUNG=o]\r\n}\r\n";

pub fn hlm() -> Vec<u8> {
    HlmFile::from_heightmap(&flat_heightmap(2, 2, 128.0, 0.0)).to_bytes()
}

pub fn tlm() -> Vec<u8> {
    TextureMap {
        dim_x: 2,
        dim_z: 2,
        guids: vec![5, 5, 5, 5],
    }
    .to_bytes()
}

/// The files of the test level (name in the level folder, bytes) as the archive holds them.
pub fn level_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("test.lvl", LVL.as_bytes().to_vec()),
        ("test.wld", WLD.as_bytes().to_vec()),
        ("test.hlm", hlm()),
        ("test.tlm", tlm()),
        ("test.ldg", LDG.as_bytes().to_vec()),
        ("test.abl", ABL.as_bytes().to_vec()),
        ("gut.abl", DIALOG.as_bytes().to_vec()),
    ]
}

/// Level with objects for the command tests: 4 x 4 tiles of 128, water level 40.
pub const EDIT_LVL_PATH: &str = "data/levels/edit/edit.lvl";

pub const EDIT_LVL: &str = "LEVELFILE V1.08e\r\nPROJECT_FILE \"Data\\Projects\\edit.prj\"\r\n[PLAYER]\r\n{\r\n\tPLAYER_NAME \"Red\"\r\n\tPLAYER_PLAYER \"SPA\"\r\n\tPLAYER_TYPE 0\r\n\tPLAYER_COLOR 0\r\n}\r\n[PLAYER]\r\n{\r\n\tPLAYER_NAME \"Blue\"\r\n\tPLAYER_PLAYER \"ENG\"\r\n\tPLAYER_TYPE 1\r\n\tPLAYER_COLOR 1\r\n}\r\n";

/// Object types: a crate (10) and a ship standing on the water (12).
pub const EDIT_PRJ: &str = "PROJECTFILE V1.08f\r\n[OBJECT]\r\n{\r\n\tOBJ_NAME \"Kiste\"\r\n\tOBJ_GUID 10\r\n\tOBJ_FILENAME \"data\\r3d\\test\\kiste.rdo\"\r\n}\r\n[OBJECT]\r\n{\r\n\tOBJ_NAME \"Schiff\"\r\n\tOBJ_GUID 12\r\n\tOBJ_FILENAME \"data\\r3d\\test\\schiff.rdo\"\r\n\tOBJ_ONWATER 1\r\n}\r\n[TEXTURE]\r\n{\r\n\tTEX_NAME \"Grass\"\r\n\tTEX_GUID 5\r\n\tTEX_FILENAME \"data\\textures\\grass.tga\"\r\n\tTEX_GROUP_ID 1\r\n}\r\n";

/// Objects in file order: crate `Kiste_A` (slot 0, tilted), crate of slot 1 (scaled), ship on the water, start
/// position of slot 0, crate `kiste_b` (slot 1, with a property). Heights as the terrain ([`edit_hlm`]) gives them.
pub const EDIT_WLD: &str = "WORLDFILE V1.08e\r\n[TERRAIN]\r\n{\r\n\tTERRAIN_DIM_X 4\r\n\tTERRAIN_DIM_Z 4\r\n\tTERRAIN_SIZE_X 128\r\n\tTERRAIN_SIZE_Z 128\r\n\tLIGHT_POSITION 0 1 0\r\n\tLIGHT_COLOR 255 255 255\r\n\tLIGHT_INTENSITY 100\r\n\tCHUNK_SIZE 2\r\n\tWATER_LEVEL 40\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_GUID 10\r\n\tOBJ_NAME \"Kiste_A\"\r\n\tOBJ_POSITION 64 55 64\r\n\tOBJ_XROT 0.1\r\n\tOBJ_YROT 0.5\r\n\tOBJ_ZROT 0.2\r\n\tOBJ_COLOR 0\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_GUID 10\r\n\tOBJ_POSITION 320 275 320\r\n\tOBJ_SCALE 2 2 2\r\n\tOBJ_COLOR 1\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_GUID 12\r\n\tOBJ_POSITION 128 40 16\r\n\tOBJ_YROT 3\r\n\tOBJ_COLOR 0\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_GUID 4200\r\n\tOBJ_POSITION 100 85.9375 100\r\n\tOBJ_COLOR 0\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_GUID 10\r\n\tOBJ_NAME \"kiste_b\"\r\n\tOBJ_POSITION 448 385 448\r\n\tOBJ_COLOR 1\r\n\t[CONFIG]\r\n\t{\r\n\t\tCONFIG_GUID 101\r\n\t\t{\r\n\t\t\tCONFIG_ENABLE TRUE\r\n\t\t\tCONFIG_VALUE \"50\"\r\n\t\t}\r\n\t}\r\n}\r\n";

/// Heights of the edit level: a plane rising by 10 per column and 100 per row of grid points, so the terrain height
/// at world `(x, z)` is `10 x / 128 + 100 z / 128` on both triangles of every tile.
pub fn edit_hlm() -> Vec<u8> {
    let mut map = flat_heightmap(4, 4, 128.0, 0.0);
    for point in &mut map.points {
        let (x, z) = (point.position[0] / 128.0, point.position[2] / 128.0);
        point.position[1] = 10.0 * x + 100.0 * z;
    }
    HlmFile::from_heightmap(&map).to_bytes()
}

/// The files of the edit level (name in `data/levels/edit/`, bytes).
pub fn edit_level_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("edit.lvl", EDIT_LVL.as_bytes().to_vec()),
        ("edit.wld", EDIT_WLD.as_bytes().to_vec()),
        ("edit.hlm", edit_hlm()),
        (
            "edit.tlm",
            TextureMap {
                dim_x: 4,
                dim_z: 4,
                guids: vec![5; 16],
            }
            .to_bytes(),
        ),
    ]
}

/// Installation with the test level and the edit level with its project and models.
pub fn install_edit(dir: &Path) -> Vfs {
    let mut extra: Vec<(String, Vec<u8>)> = edit_level_files()
        .into_iter()
        .map(|(name, bytes)| (format!("data/levels/edit/{name}"), bytes))
        .collect();
    extra.push((
        "data/projects/edit.prj".into(),
        EDIT_PRJ.as_bytes().to_vec(),
    ));
    extra.push(("data/r3d/test/kiste.rdo".into(), b"model".to_vec()));
    extra.push(("data/r3d/test/schiff.rdo".into(), b"model".to_vec()));
    let extra: Vec<(&str, Vec<u8>)> = extra.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    install(dir, &extra)
}

/// Writes an installation with the test level (plus `extra` files) into `dir` and opens it; the user levels folder
/// `dir/user/levels` is mounted.
pub fn install(dir: &Path, extra: &[(&str, Vec<u8>)]) -> Vfs {
    let mut files: Vec<(String, Vec<u8>)> = level_files()
        .into_iter()
        .map(|(name, bytes)| (format!("data/levels/test/{name}"), bytes))
        .collect();
    files.push((
        "data/levels/test/fremd.abl".into(),
        OTHER.as_bytes().to_vec(),
    ));
    files.push(("data/projects/test.prj".into(), PRJ.as_bytes().to_vec()));
    files.extend(extra.iter().map(|(p, b)| (p.to_string(), b.clone())));
    let entries: Vec<TestFile<'_>> = files
        .iter()
        .map(|(path, data)| TestFile {
            path,
            data,
            compress: false,
        })
        .collect();
    let game = dir.join("game");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::write(game.join("nml0.rda"), build_rda(&entries)).unwrap();
    let mut vfs = Vfs::open_game_dir(&game).unwrap();
    vfs.mount_user_levels(dir.join("user").join("levels"));
    vfs
}
