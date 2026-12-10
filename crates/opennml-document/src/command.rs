//! Commands of the document: every change of a level is a [`Command`], plain data with a stable serialized shape
//! (the editor surface, the control channel and agents send the same commands). [`crate::Document::execute`] runs
//! one, [`crate::Document::undo`] and [`crate::Document::redo`] walk the history. A command that changes several
//! objects is one step of the history.

use serde::{Deserialize, Serialize};

use crate::brush::{Brush, BrushTool};

/// Identity of an object of the open document. Objects get the ids `0, 1, ...` in file order when the document is
/// opened; an id stays with its object through edits, undo and redo, and is never given to another object of the
/// same document. Reopening a level numbers its objects afresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectId(pub u32);

impl std::fmt::Display for ObjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// A change of the document. Serialized as an object with the field `op` naming the command, in snake case:
/// `{"op":"move_objects","objects":[{"id":3,"x":192.0,"z":64.0}]}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    /// Moves objects to new ground positions; the height follows the terrain (types standing on the water: not
    /// below the water level, see [`crate::Document::ground_height`]).
    MoveObjects { objects: Vec<MoveObject> },
    /// Sets the rotation of objects about the vertical axis (`OBJ_YROT`); rotation about X and Z and the scale stay.
    /// An object with a `position` also moves there (height as for [`Command::MoveObjects`]): a group turned about
    /// its center is one step.
    RotateObjects { objects: Vec<RotateObject> },
    /// Deletes objects.
    DeleteObjects { objects: Vec<ObjectId> },
    /// Copies objects, each moved by `(dx, dz)` on the ground (height as for [`Command::MoveObjects`]). A copy keeps
    /// type, owner, all rotations, scale and properties, not the script name (`OBJ_NAME`). The copies get new ids in
    /// the order of `objects` ([`crate::Document::last_created_objects`]); redo gives them the same ids again. Start
    /// positions are not copied (one per player slot, [`CommandError::DuplicateStartPosition`]).
    DuplicateObjects {
        objects: Vec<ObjectId>,
        dx: f32,
        dz: f32,
    },
    /// Places a new object of a [palette](crate::Palette) type at a ground position (height as for
    /// [`Command::MoveObjects`]) with rotation about the vertical axis (radians) and owner: player slot 0-7, 8 =
    /// neutral. The start position has its own command, [`Command::SetStartPosition`]. The new object gets a new id
    /// ([`crate::Document::last_created`]); redo gives it the same id again.
    PlaceObject {
        guid: u32,
        x: f32,
        z: f32,
        rotation_y: f32,
        owner: i32,
    },
    /// Sets the start position of player slot `slot` (0-7) to a ground position (height as for
    /// [`Command::MoveObjects`]): moves the start position object of the slot (type [`START_POSITION_GUID`], owner =
    /// slot; the last one, which counts, if the level has several), or places one if the slot has none. A slot thus
    /// never gets a second start position. A slot without a player is allowed (the start position waits for one).
    SetStartPosition { slot: i32, x: f32, z: f32 },
    /// Sets property `property` (`CONFIG_GUID`) of objects to `value` and enables it; the value must suit the
    /// property in the catalog of each object's type (a slider value within the range, a dropdown text).
    SetObjectProperty {
        objects: Vec<ObjectId>,
        property: u32,
        value: String,
    },
    /// Resets property `property` of objects to the default of their type (`CONFIG_ENABLE FALSE`).
    ResetObjectProperty {
        objects: Vec<ObjectId>,
        property: u32,
    },
    /// Sets the owner of objects (`OBJ_COLOR`): player slot 0-7 or 8 for neutral. Not for start positions.
    SetOwner { objects: Vec<ObjectId>, owner: i32 },
    /// Adds a player on the free slot `slot` (0-7). Starting resources, configuration and upgrades come from the last
    /// player of the same nation (or else the last player).
    AddPlayer {
        slot: i32,
        name: String,
        /// One of [`NATIONS`].
        nation: String,
        /// `PLAYER_TYPE`: 0 human, 1 AI, 2 passive AI.
        kind: u32,
    },
    /// Removes the player on `slot` together with all objects it owns (its start position too), as one step. The
    /// last player cannot be removed.
    RemovePlayer { slot: i32 },
    /// Sets name, nation and/or type of the player on `slot`; fields left out stay.
    SetPlayer {
        slot: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nation: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<u32>,
    },
    /// Sets a starting resource of the player on `slot`.
    SetStartResource {
        slot: i32,
        resource: Resource,
        amount: u32,
    },
    /// Sets a default starting resource of the level (level `[RESOURCES]`).
    SetLevelResource { resource: Resource, amount: u32 },
    /// Sets the season and time of day of the level.
    SetSeason { season: Season },
    /// Sets the given water values of the level (`[TERRAIN] WATER_*`), one or several in one step. Objects that
    /// stood on the water ([`crate::Document::ground_height`] of a type standing on the water, before the command
    /// within 0.5 units) go along with the water level, not below the terrain; all other objects stay. Values the
    /// level has already change nothing ([`CommandError::NothingToChange`]).
    SetWater(WaterValues),
    /// Sets the steepness limit of the level (`[TERRAIN] PATH_NORMAL`, 0 to 1): a tile whose mean normal points up
    /// by at most this much is steep.
    SetSteepnessLimit { limit: f32 },
    /// Sets the height of all grid points in `rect` (`[x0, z0, x1, z1]`, inclusive, grid points `0..=DIM_X` x
    /// `0..=DIM_Z`) to `height`. Objects on the terrain follow it ([`crate::Document::ground_height`] before the
    /// command within 0.5 units): to the new terrain height, types standing on the water not below the water level;
    /// all other objects stay. The `.hlm` gets the normals of the game's formula for the changed grid points and the
    /// grid points around them; every other record keeps its bytes. A rect whose grid points have this height
    /// already changes nothing ([`CommandError::NothingToChange`]).
    SetHeightRect { rect: [u32; 4], height: f32 },
    /// Sets the ground texture of all tiles in `rect` (`[x0, z0, x1, z1]`, inclusive, tiles `0..DIM_X` x `0..DIM_Z`)
    /// to `guid` (`TEX_GUID` of the project file, else [`CommandError::UnknownTexture`]) in the `.tlm`. A rect whose
    /// tiles have this texture already changes nothing ([`CommandError::NothingToChange`]).
    SetTextureRect { rect: [u32; 4], guid: u32 },
    /// Sets the tint of all grid points in `rect` (`[x0, z0, x1, z1]`, inclusive, grid points `0..=DIM_X` x
    /// `0..=DIM_Z`) to `color` (`COLOR_GUID` of the project file, else [`CommandError::UnknownColor`]; `None` = no
    /// tint, `0xFFFFFFFF` in the file) in the `.hlm`; positions and normals keep their bytes. A rect whose grid
    /// points have this tint already changes nothing ([`CommandError::NothingToChange`]).
    SetTintRect { rect: [u32; 4], color: Option<u32> },
    /// A stroke of a brush through `points` (world positions `[x, z]`), stamped at a fixed spacing along them
    /// ([`crate::brush`]): the result depends on the line, not on how densely its points lie. A height tool changes
    /// the heights of the grid points it hits; objects on the terrain follow them and the `.hlm` gets its normals as
    /// with [`Command::SetHeightRect`]. [`BrushTool::Texture`] gives every tile whose center a stamp hits its texture
    /// (as [`Command::SetTextureRect`]), [`BrushTool::Tint`] every grid point a stamp hits its tint (as
    /// [`Command::SetTintRect`]). A stroke that hits nothing or changes nothing changes nothing
    /// ([`CommandError::NothingToChange`]).
    BrushStroke {
        tool: BrushTool,
        brush: Brush,
        points: Vec<[f32; 2]>,
    },
}

/// Water values of a level for [`Command::SetWater`]; `None` keeps a value. Serialized without the `None` fields:
/// `{"level":-10.0,"max_depth":600}`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct WaterValues {
    /// Water level (`WATER_LEVEL`): the one height up to which the level stands under water.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<f32>,
    /// Depth at which the water alpha reaches its maximum (`WATER_MAXDEPTH`, 1-100000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<i32>,
    /// Smallest and largest water alpha (`WATER_MINALPHA`, `WATER_MAXALPHA`, 0-255).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_alpha: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_alpha: Option<i32>,
    /// Draw the water with its textures (`WATER_USETEXTURE`); both textures must be in the project file then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_texture: Option<bool>,
    /// Water textures (`WATER_BASE_TEXTUREGUID`, `WATER_REFRACTION_TEXTUREGUID`): `TEX_GUID` of the project file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_texture: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refraction_texture: Option<u32>,
    /// Tiles per repetition of the water textures (`WATER_TEXTURETILING`, 1-1000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_tiling: Option<i32>,
}

/// Nations of `PLAYER_PLAYER` in the order of the game (`dropdown.ini`, list 0).
pub use opennml_formats::sound::NATIONS;

/// Type of the start position objects (`OBJ_GUID`); their owner is the player slot.
pub const START_POSITION_GUID: u32 = opennml_world::level::START_POINT_GUID;

/// A resource of the starting resources (`CONFIG_GUID` 0, 1, 2 of `[RESOURCES]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    Wood,
    Food,
    Gold,
}

impl Resource {
    pub const ALL: [Self; 3] = [Self::Wood, Self::Food, Self::Gold];

    /// `CONFIG_GUID` of the resource in `[RESOURCES]`.
    pub fn config_guid(self) -> i32 {
        match self {
            Self::Wood => 0,
            Self::Food => 1,
            Self::Gold => 2,
        }
    }
}

/// Season and time of day of a level (`CONFIG_GUID` 40 of the level `[RESOURCES]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Season {
    SummerDay,
    SummerNight,
    WinterDay,
    WinterNight,
}

impl Season {
    pub const ALL: [Self; 4] = [
        Self::SummerDay,
        Self::SummerNight,
        Self::WinterDay,
        Self::WinterNight,
    ];

    /// `CONFIG_GUID` of the season in the level `[RESOURCES]`.
    pub const CONFIG_GUID: i32 = 40;

    /// The value in the `.lvl`: the entry of the dropdown list in `data/config/levelresources.cfg`.
    pub fn lvl_value(self) -> &'static str {
        match self {
            Self::SummerDay => "Sommer Tag",
            Self::SummerNight => "Sommer Nacht",
            Self::WinterDay => "Winter Tag",
            Self::WinterNight => "Winter Nacht",
        }
    }

    /// The season of a value in the `.lvl` (the game compares without case).
    pub fn from_lvl_value(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|s| s.lvl_value().eq_ignore_ascii_case(value.trim()))
    }
}

/// Starting resources as a `[RESOURCES]` block holds them (`None`: no entry; a player then starts with the level
/// default).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Resources {
    pub wood: Option<i32>,
    pub food: Option<i32>,
    pub gold: Option<i32>,
}

impl Resources {
    pub fn get(&self, resource: Resource) -> Option<i32> {
        match resource {
            Resource::Wood => self.wood,
            Resource::Food => self.food,
            Resource::Gold => self.gold,
        }
    }
}

/// The level defaults (level `[RESOURCES]`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LevelDefaults {
    pub resources: Resources,
    /// `None` if the level has no or an unknown value.
    pub season: Option<Season>,
}

/// Target of one object of [`Command::MoveObjects`]: world position on the ground (`OBJ_POSITION` x and z).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MoveObject {
    pub id: ObjectId,
    pub x: f32,
    pub z: f32,
}

/// Target of one object of [`Command::RotateObjects`]: rotation about the vertical axis in radians and, if the object
/// moves along (turned about a center other than itself), the new ground position `[x, z]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RotateObject {
    pub id: ObjectId,
    pub rotation_y: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 2]>,
}

impl Command {
    /// [`Command::MoveObjects`] from `(id, x, z)`.
    pub fn move_objects(targets: impl IntoIterator<Item = (ObjectId, f32, f32)>) -> Self {
        Self::MoveObjects {
            objects: targets
                .into_iter()
                .map(|(id, x, z)| MoveObject { id, x, z })
                .collect(),
        }
    }

    /// [`Command::RotateObjects`] from `(id, radians)`.
    pub fn rotate_objects(targets: impl IntoIterator<Item = (ObjectId, f32)>) -> Self {
        Self::rotate_objects_to(
            targets
                .into_iter()
                .map(|(id, rotation_y)| (id, rotation_y, None)),
        )
    }

    /// [`Command::RotateObjects`] from `(id, radians, new ground position [x, z] or None)`.
    pub fn rotate_objects_to(
        targets: impl IntoIterator<Item = (ObjectId, f32, Option<[f32; 2]>)>,
    ) -> Self {
        Self::RotateObjects {
            objects: targets
                .into_iter()
                .map(|(id, rotation_y, position)| RotateObject {
                    id,
                    rotation_y,
                    position,
                })
                .collect(),
        }
    }

    /// [`Command::DeleteObjects`].
    pub fn delete_objects(ids: impl IntoIterator<Item = ObjectId>) -> Self {
        Self::DeleteObjects {
            objects: ids.into_iter().collect(),
        }
    }

    /// "Add player" with the defaults of the editor: the player named `name` on `slot` gets the nation and type of
    /// `last`, the last player of the level (the block the new player is copied from), else the first nation and
    /// type 0 (human).
    pub fn add_player(slot: i32, name: String, last: Option<&crate::PlayerInfo>) -> Self {
        Self::AddPlayer {
            slot,
            name,
            nation: last.map_or_else(|| NATIONS[0].to_string(), |p| p.nation.clone()),
            kind: last.map_or(0, |p| p.kind),
        }
    }

    /// The objects the command names, in its order.
    pub fn object_ids(&self) -> Vec<ObjectId> {
        match self {
            Self::MoveObjects { objects } => objects.iter().map(|o| o.id).collect(),
            Self::RotateObjects { objects } => objects.iter().map(|o| o.id).collect(),
            Self::DeleteObjects { objects } | Self::DuplicateObjects { objects, .. } => {
                objects.clone()
            }
            Self::PlaceObject { .. }
            | Self::SetStartPosition { .. }
            | Self::AddPlayer { .. }
            | Self::RemovePlayer { .. }
            | Self::SetPlayer { .. }
            | Self::SetStartResource { .. }
            | Self::SetLevelResource { .. }
            | Self::SetSeason { .. }
            | Self::SetWater(_)
            | Self::SetSteepnessLimit { .. }
            | Self::SetHeightRect { .. }
            | Self::SetTextureRect { .. }
            | Self::SetTintRect { .. }
            | Self::BrushStroke { .. } => Vec::new(),
            Self::SetObjectProperty { objects, .. }
            | Self::ResetObjectProperty { objects, .. }
            | Self::SetOwner { objects, .. } => objects.clone(),
        }
    }

    /// [`Command::DuplicateObjects`].
    pub fn duplicate_objects(ids: impl IntoIterator<Item = ObjectId>, dx: f32, dz: f32) -> Self {
        Self::DuplicateObjects {
            objects: ids.into_iter().collect(),
            dx,
            dz,
        }
    }

    /// [`Command::SetObjectProperty`].
    pub fn set_object_property(
        ids: impl IntoIterator<Item = ObjectId>,
        property: u32,
        value: impl Into<String>,
    ) -> Self {
        Self::SetObjectProperty {
            objects: ids.into_iter().collect(),
            property,
            value: value.into(),
        }
    }

    /// [`Command::ResetObjectProperty`].
    pub fn reset_object_property(ids: impl IntoIterator<Item = ObjectId>, property: u32) -> Self {
        Self::ResetObjectProperty {
            objects: ids.into_iter().collect(),
            property,
        }
    }

    /// [`Command::SetOwner`].
    pub fn set_owner(ids: impl IntoIterator<Item = ObjectId>, owner: i32) -> Self {
        Self::SetOwner {
            objects: ids.into_iter().collect(),
            owner,
        }
    }
}

/// Why a command was not executed; the document is unchanged then.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    #[error("the command names no object")]
    NoObjects,
    #[error("no object {0}")]
    UnknownObject(ObjectId),
    #[error("object {0} is named twice")]
    DuplicateObject(ObjectId),
    #[error("a position or rotation is not a finite number")]
    NotFinite,
    /// The type is not in the palette of the level (not in its project file, or not created by the game).
    #[error("type {0} is not in the palette")]
    UnknownType(u32),
    /// The start position is set with [`Command::SetStartPosition`] (one per player slot).
    #[error("the start position is set with set_start_position")]
    StartPositionByPlace,
    /// Owner outside 0-8 (player slot or neutral), for placing an object and for setting the owner.
    #[error("owner {0} is neither a player slot 0-7 nor 8 (neutral)")]
    InvalidOwner(i32),
    /// Player slot outside 0-7.
    #[error("slot {0} is not a player slot (0-7)")]
    InvalidSlot(i32),
    #[error("object {object} has no property {property}")]
    UnknownProperty { object: ObjectId, property: u32 },
    #[error("property {property} does not take the value \"{value}\"")]
    InvalidValue { property: u32, value: String },
    #[error("object {0} is a start position: its owner is its player slot")]
    StartPosition(ObjectId),
    /// A start position is not duplicated: a player slot has at most one ([`Command::SetStartPosition`]).
    #[error("object {0} is a start position: a player slot has only one")]
    DuplicateStartPosition(ObjectId),
    #[error("the object cannot be changed: {0}")]
    Format(String),
    #[error("slot {0} already has a player")]
    SlotTaken(i32),
    #[error("slot {0} has no player")]
    NoPlayer(i32),
    #[error("the last player cannot be removed")]
    LastPlayer,
    #[error("unknown nation \"{0}\"")]
    UnknownNation(String),
    #[error("unknown player type {0}")]
    UnknownKind(u32),
    /// A text the `.lvl` cannot hold (`"`, line break, a character outside cp1252).
    #[error("the level file cannot hold the text \"{0}\"")]
    InvalidText(String),
    /// A value of `[TERRAIN]` outside what the command takes: field of the command, value, allowed range.
    #[error("{field} does not take the value {value} (allowed: {allowed})")]
    InvalidTerrainValue {
        field: String,
        value: String,
        allowed: String,
    },
    /// A texture (`TEX_GUID`) that is not in the project file of the level.
    #[error("texture {0} is not in the project file")]
    UnknownTexture(u32),
    /// A tint color (`COLOR_GUID`) that is not in the project file of the level.
    #[error("color {0} is not in the project file")]
    UnknownColor(u32),
    #[error("the command changes nothing")]
    NothingToChange,
    /// A rectangle `[x0, z0, x1, z1]` that is empty or reaches outside the map (`0..=max_x` x `0..=max_z`).
    #[error("rect {rect:?} is not within 0-{max_x} x 0-{max_z} with x0 <= x1 and z0 <= z1")]
    InvalidRect {
        rect: [u32; 4],
        max_x: u32,
        max_z: u32,
    },
    /// A brush with a value outside its range ([`Brush`]).
    #[error(
        "the brush needs a radius of more than 0 and at most {} tiles, a strength of more than 0 and at most 1 and a falloff of 0 to 1",
        crate::brush::MAX_RADIUS
    )]
    InvalidBrush,
    /// A brush stroke that needs more than `max` stamps (too long for its radius).
    #[error("the stroke needs more than {max} stamps: shorter, or with a larger brush")]
    TooManyStamps { max: u32 },
    /// The file does not have the layout the command needs (e.g. no `[RESOURCES]` block).
    #[error("{0}")]
    File(String),
}

/// An object of the document as the queries give it (run-time view of its `[OBJECT]` block).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ObjectInfo {
    pub id: ObjectId,
    /// Object type (`OBJ_GUID`).
    pub guid: u32,
    /// `OBJ_POSITION`; y is the height the object stands at.
    pub position: [f32; 3],
    /// `OBJ_YROT` in radians.
    pub rotation_y: f32,
    /// Player slot 0-7 (`OBJ_COLOR`), 8 = neutral, `None` if not given.
    pub owner: Option<i32>,
    /// `OBJ_NAME`, the name level scripts use for the object (lowercase); read only.
    pub script_name: Option<String>,
}
