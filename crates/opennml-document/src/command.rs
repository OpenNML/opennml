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
    /// Sets the start position of player slot `slot` (0-7) to a ground position: moves the start position object of
    /// the slot (GUID 4200, owner = slot; the last one, which counts, if the level has several), or places one if the slot has
    /// none. A slot thus never gets a second start position.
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
            Self::PlaceObject { .. } | Self::SetStartPosition { .. } => Vec::new(),
            Self::SetObjectProperty { objects, .. }
            | Self::ResetObjectProperty { objects, .. }
            | Self::SetOwner { objects, .. } => objects.clone(),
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
    #[error("{0} is no player slot 0-7")]
    InvalidSlot(i32),
    #[error("object {object} has no property {property}")]
    UnknownProperty { object: ObjectId, property: u32 },
    #[error("property {property} does not take the value \"{value}\"")]
    InvalidValue { property: u32, value: String },
    #[error("object {0} is a start position: its owner is its player slot")]
    StartPosition(ObjectId),
    #[error("the object cannot be changed: {0}")]
    Format(String),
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
