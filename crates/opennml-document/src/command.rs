//! Commands of the document: every change of a level is a [`Command`], plain data with a stable serialized shape
//! (the editor surface, the control channel and agents send the same commands). [`crate::Document::execute`] runs
//! one, [`crate::Document::undo`] and [`crate::Document::redo`] walk the history. A command that changes several
//! objects is one step of the history.

use serde::{Deserialize, Serialize};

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
    RotateObjects { objects: Vec<RotateObject> },
    /// Deletes objects.
    DeleteObjects { objects: Vec<ObjectId> },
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
    /// Sets the start position of the player on `slot` to a ground position: moves its start position object
    /// (type [`START_POSITION_GUID`]; the last one if there are several), or adds one if the slot has none. The
    /// height follows the terrain.
    SetStartPosition { slot: i32, x: f32, z: f32 },
}

/// Nations of `PLAYER_PLAYER` in the order of the game (`dropdown.ini`, list 0).
pub const NATIONS: [&str; 6] = ["WID", "PRI", "SPA", "SID", "ENG", "PAT"];

/// Type of the start position objects (`OBJ_GUID`); their owner is the player slot.
pub const START_POSITION_GUID: u32 = 4200;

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

/// Target of one object of [`Command::RotateObjects`]: rotation about the vertical axis in radians.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RotateObject {
    pub id: ObjectId,
    pub rotation_y: f32,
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
        Self::RotateObjects {
            objects: targets
                .into_iter()
                .map(|(id, rotation_y)| RotateObject { id, rotation_y })
                .collect(),
        }
    }

    /// [`Command::DeleteObjects`].
    pub fn delete_objects(ids: impl IntoIterator<Item = ObjectId>) -> Self {
        Self::DeleteObjects {
            objects: ids.into_iter().collect(),
        }
    }

    /// The objects the command names, in its order.
    pub fn object_ids(&self) -> Vec<ObjectId> {
        match self {
            Self::MoveObjects { objects } => objects.iter().map(|o| o.id).collect(),
            Self::RotateObjects { objects } => objects.iter().map(|o| o.id).collect(),
            Self::DeleteObjects { objects } => objects.clone(),
            _ => Vec::new(),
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
    #[error("slot {0} is not a player slot (0-7)")]
    InvalidSlot(i32),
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
    #[error("the command changes nothing")]
    NothingToChange,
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
