//! The palette: the object types a level can place, from the game data without graphics. These are the types of the
//! project file of the level that the game creates (entry in `property.ini`, riders through `translate.ini`), the
//! start position and the ambient effects (surf, fish, eagle; the game creates them without `property.ini` entry).
//! Grouped like the object list of the original editor: by the folders of the project file, whose outer folder is a
//! nation or a group such as nature.

use std::collections::BTreeMap;

use opennml_formats::prj::{ObjectFolder, Project};
use opennml_rda::normalize_path;
use opennml_world::classes::ObjectTypes;
use opennml_world::level::AMBIENT_GUIDS;
use serde::{Deserialize, Serialize};

use crate::command::{NATIONS, START_POSITION_GUID};

/// What placing a type creates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// A game object.
    Object,
    /// The start position of a player slot (GUID 4200), set with [`crate::Command::SetStartPosition`].
    StartPosition,
    /// An ambient effect: surf, fish or eagle.
    Ambient,
}

/// A type of the palette.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaletteEntry {
    /// Object type (`OBJ_GUID` of the project file).
    pub guid: u32,
    /// `OBJ_NAME` of the project file (the editor name of the type, as stored).
    pub name: String,
    pub kind: EntryKind,
    /// Nation abbreviation (`WID`, `PRI`, `SPA`, `SID`, `ENG`, `PAT`) if the outer folder of the type is a nation.
    pub nation: Option<String>,
    /// Folders of the type below the nation folder (all folders without a nation), joined with `/`; empty outside
    /// all folders.
    pub category: String,
    /// A folder of the type is neutral (nature, animals, resources ...): placed without a player slot by default.
    pub neutral: bool,
    /// Normalized VFS path of the model (`.rdo`).
    pub model: String,
    /// `OBJ_ONWATER` of the project. Placing uses [`crate::Document::stands_on_water`], which also counts the stand
    /// flag `ONWATER` of the game.
    pub on_water: bool,
    /// Default rotation about the vertical axis of the type (`OBJ_YROT` of the project file), radians.
    pub default_rotation_y: f32,
    /// The original editor rotates the type at random when placing (`OBJ_RANDOM_ROT`).
    pub random_rotation: bool,
}

/// The palette of a level: entries grouped by nation (types without nation first) and category, within a group by
/// name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Palette {
    entries: Vec<PaletteEntry>,
}

impl Palette {
    /// The palette of a level with the project file `project` (folders of its text in `folders`, see
    /// [`opennml_formats::prj::parse_object_folders`]) and the type data `types` of the game.
    pub fn new(
        project: &Project,
        folders: &BTreeMap<u32, Vec<ObjectFolder>>,
        types: &ObjectTypes,
    ) -> Self {
        let mut entries: Vec<PaletteEntry> = project
            .objects
            .values()
            .filter_map(|object| {
                let kind = if object.guid == START_POSITION_GUID {
                    EntryKind::StartPosition
                } else if AMBIENT_GUIDS.contains(&object.guid) {
                    EntryKind::Ambient
                } else if !types.parts(object.guid).is_empty() {
                    EntryKind::Object
                } else {
                    return None;
                };
                let path = folders.get(&object.guid).map_or(&[][..], Vec::as_slice);
                let nation = path
                    .first()
                    .and_then(|f| NATIONS.iter().find(|n| n.eq_ignore_ascii_case(&f.name)))
                    .map(|n| n.to_string());
                let below = if nation.is_some() { &path[1..] } else { path };
                Some(PaletteEntry {
                    guid: object.guid,
                    name: object.name.clone(),
                    kind,
                    nation,
                    category: below
                        .iter()
                        .map(|f| f.name.as_str())
                        .collect::<Vec<_>>()
                        .join("/"),
                    neutral: path.iter().any(|f| f.neutral),
                    model: normalize_path(&object.model),
                    on_water: object.on_water,
                    default_rotation_y: object.default_rotation[1],
                    random_rotation: object.random_rot,
                })
            })
            .collect();
        entries.sort_by(|a, b| {
            (&a.nation, &a.category, &a.name, a.guid).cmp(&(
                &b.nation,
                &b.category,
                &b.name,
                b.guid,
            ))
        });
        Self { entries }
    }

    /// All entries, grouped (see [`Palette`]).
    pub fn entries(&self) -> &[PaletteEntry] {
        &self.entries
    }

    /// The entry of type `guid`, if the level can place it.
    pub fn get(&self, guid: u32) -> Option<&PaletteEntry> {
        self.entries.iter().find(|e| e.guid == guid)
    }
}
