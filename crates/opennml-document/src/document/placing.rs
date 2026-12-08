//! Placing objects from the palette and setting start positions.

use opennml_formats::wld::NewObject;
use opennml_world::level::START_POINT_GUID;

use super::Document;
use super::history::Undo;
use crate::command::{Command, CommandError, ObjectId};
use crate::palette::{EntryKind, Palette};

/// `OBJ_COLOR` of neutral objects.
const NEUTRAL: i32 = 8;
/// Player slots 0-7.
const SLOTS: std::ops::RangeInclusive<i32> = 0..=7;

impl Document {
    /// The types the level can place, grouped by nation and category.
    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// Carries out [`Command::PlaceObject`] or [`Command::SetStartPosition`]; `reuse`: id of the object the command
    /// created when it was first executed (redo).
    pub(super) fn apply_placing(
        &mut self,
        command: &Command,
        reuse: Option<ObjectId>,
    ) -> Result<Undo, CommandError> {
        match *command {
            Command::PlaceObject {
                guid,
                x,
                z,
                rotation_y,
                owner,
            } => {
                if ![x, z, rotation_y].iter().all(|v| v.is_finite()) {
                    return Err(CommandError::NotFinite);
                }
                match self.palette.get(guid).map(|e| e.kind) {
                    None => return Err(CommandError::UnknownType(guid)),
                    Some(EntryKind::StartPosition) => {
                        return Err(CommandError::StartPositionByPlace);
                    }
                    Some(EntryKind::Object | EntryKind::Ambient) => {}
                }
                if !(0..=NEUTRAL).contains(&owner) {
                    return Err(CommandError::InvalidOwner(owner));
                }
                Ok(self.add(guid, x, z, rotation_y, owner, reuse))
            }
            Command::SetStartPosition { slot, x, z } => {
                if !x.is_finite() || !z.is_finite() {
                    return Err(CommandError::NotFinite);
                }
                if !SLOTS.contains(&slot) {
                    return Err(CommandError::InvalidSlot(slot));
                }
                // The last one counts if the level has several (`World_PlaceObject` sets the start position per
                // object; the level loader of the game does the same).
                let existing = (0..self.wld.object_count()).rev().find(|&index| {
                    self.wld
                        .object(index)
                        .is_ok_and(|o| o.guid == START_POINT_GUID && o.color == Some(slot))
                });
                match existing {
                    Some(index) => {
                        let y = self.ground_height(START_POINT_GUID, x, z);
                        let before = self.wld.object_block(index).clone();
                        self.wld.set_object_position(index, [x, y, z]);
                        Ok(Undo::Blocks(vec![(index, before)]))
                    }
                    None => Ok(self.add(START_POINT_GUID, x, z, 0.0, slot, reuse)),
                }
            }
            _ => unreachable!("only placing commands"),
        }
    }

    /// Appends an object standing on the ground at `(x, z)`.
    fn add(
        &mut self,
        guid: u32,
        x: f32,
        z: f32,
        rotation_y: f32,
        color: i32,
        reuse: Option<ObjectId>,
    ) -> Undo {
        let y = self.ground_height(guid, x, z);
        let index = self.wld.add_object(&NewObject {
            guid,
            position: [x, y, z],
            rotation_y,
            color,
        });
        let id = self.new_object_id(reuse);
        self.ids.insert(index, id);
        Undo::Created(id)
    }
}
