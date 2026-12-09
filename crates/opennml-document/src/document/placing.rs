//! Placing objects from the palette and setting start positions.

use opennml_formats::wld::NewObject;

use super::Document;
use super::history::Undo;
use crate::command::{Command, CommandError, ObjectId, START_POSITION_GUID};
use crate::owner::{NEUTRAL, OWNERS, SLOTS};
use crate::palette::{EntryKind, Palette, PaletteEntry};

impl Document {
    /// The types the level can place, grouped by nation and category.
    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// Owner suggested for placing the type `entry` when it is chosen; `current` (the owner chosen so far) stays if
    /// it fits. Neutral types and ambient effects: [`NEUTRAL`]. A type of a nation: `current` if a player of the
    /// nation has that slot, else the slot of the first player of the nation (of the first player if there is none).
    /// Other types: `current` if a player has that slot, else the first player's. The start position: `current` if
    /// it is in [`SLOTS`], else the first player's slot.
    pub fn default_owner(&self, entry: &PaletteEntry, current: i32) -> i32 {
        let players = self.players();
        let first_slot = players.first().map_or(0, |p| p.slot);
        match entry.kind {
            EntryKind::StartPosition => {
                if SLOTS.contains(&current) {
                    current
                } else {
                    first_slot
                }
            }
            _ if entry.neutral || entry.kind == EntryKind::Ambient => NEUTRAL,
            _ => {
                let fits = |slot: i32| {
                    players.iter().any(|p| {
                        p.slot == slot && entry.nation.as_ref().is_none_or(|n| *n == p.nation)
                    })
                };
                if fits(current) {
                    return current;
                }
                players
                    .iter()
                    .find(|p| entry.nation.as_ref() == Some(&p.nation))
                    .map_or(first_slot, |p| p.slot)
            }
        }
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
                if !OWNERS.contains(&owner) {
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
                match self.start_position_index(slot) {
                    Some(index) => {
                        let y = self.ground_height(START_POSITION_GUID, x, z);
                        let before = self.wld.object_block(index).clone();
                        self.wld.set_object_position(index, [x, y, z]);
                        Ok(Undo::Blocks(vec![(index, before)]))
                    }
                    None => Ok(self.add(START_POSITION_GUID, x, z, 0.0, slot, reuse)),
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
        Undo::Created(vec![id])
    }

    /// Carries out [`Command::DuplicateObjects`] on the objects at `indices` (checked: existing, each once): appends
    /// a copy of each, moved by `(dx, dz)` and standing on the ground, and returns the ids of the copies. `reuse`: the
    /// ids the copies got when the command was first executed (redo). Checks everything before changing anything.
    pub(super) fn duplicate(
        &mut self,
        indices: &[usize],
        dx: f32,
        dz: f32,
        reuse: &[ObjectId],
    ) -> Result<Vec<ObjectId>, CommandError> {
        let mut targets = Vec::with_capacity(indices.len());
        for &index in indices {
            let object = self
                .wld
                .object(index)
                .map_err(|e| CommandError::Format(e.to_string()))?;
            if object.guid == START_POSITION_GUID {
                return Err(CommandError::DuplicateStartPosition(self.ids[index]));
            }
            let (x, z) = (object.position[0] + dx, object.position[2] + dz);
            if !x.is_finite() || !z.is_finite() {
                return Err(CommandError::NotFinite);
            }
            targets.push((index, [x, self.ground_height(object.guid, x, z), z]));
        }
        // The copies go after the last object, so the indices of the originals stay valid.
        let mut created = Vec::with_capacity(targets.len());
        for (k, (index, position)) in targets.into_iter().enumerate() {
            let copy = self.wld.duplicate_object(index, position);
            let id = self.new_object_id(reuse.get(k).copied());
            self.ids.insert(copy, id);
            created.push(id);
        }
        Ok(created)
    }
}
