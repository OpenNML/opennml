//! Executing commands, undo and redo, and the queries of the objects.
//!
//! An executed command keeps its [`Command`] and the data to undo it ([`Undo`]): the object blocks before an edit,
//! the removed objects of a deletion. Undo puts these back, so the files are byte-identical to the state before.
//! Redo executes the command again on the state it was executed on first (same result, same ids).

use std::collections::{BTreeMap, BTreeSet};

use opennml_formats::wld::{ObjectBlock, RemovedObject};

use super::Document;
use crate::command::{Command, CommandError, ObjectId, ObjectInfo};

/// The executed commands: `edits[..applied]` are applied (undo goes back from the last), `edits[applied..]` can be
/// redone.
#[derive(Debug, Clone, Default)]
pub(super) struct History {
    edits: Vec<Edit>,
    applied: usize,
    /// Last revision given to an edit.
    last_revision: u64,
    /// Id for the next object a command creates: above all ids given so far.
    next_id: u32,
}

impl History {
    /// Empty history of a document whose objects have the ids below `next_id`.
    pub(super) fn new(next_id: u32) -> Self {
        Self {
            next_id,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone)]
struct Edit {
    command: Command,
    /// `Some` while the edit is applied.
    undo: Option<Undo>,
    /// Revision of the document before and after the edit.
    before: u64,
    after: u64,
    /// Objects the command created; redo creates them under these ids again.
    created: Vec<ObjectId>,
}

/// What puts the state before a command back.
#[derive(Debug, Clone)]
pub(super) enum Undo {
    /// The blocks of the edited objects (index in the `.wld`) before the edit.
    Blocks(Vec<(usize, ObjectBlock)>),
    /// The removed objects in the order of removal.
    Removed(Vec<(ObjectId, RemovedObject)>),
    /// The objects the command created (appended to the `.wld`, in this order).
    Created(Vec<ObjectId>),
    /// Commands on players and level defaults ([`super::players`]).
    Players(super::players::PlayersUndo),
    /// Commands on the terrain ([`super::terrain`]).
    Terrain(super::terrain::TerrainUndo),
    /// Water and steepness limit ([`super::water`]).
    Water(super::water::WaterUndo),
    /// Ground textures of tiles ([`super::texture`]).
    Textures(super::texture::TextureUndo),
    /// Tints of grid points ([`super::tint`]).
    Tints(super::tint::TintUndo),
}

impl Undo {
    /// The objects the command created.
    fn created(&self) -> Vec<ObjectId> {
        match self {
            Self::Created(ids) => ids.clone(),
            Self::Blocks(_)
            | Self::Removed(_)
            | Self::Players(_)
            | Self::Terrain(_)
            | Self::Water(_)
            | Self::Textures(_)
            | Self::Tints(_) => Vec::new(),
        }
    }
}

impl Document {
    /// Executes `command` as one step of the history (a redo that was possible is gone then). On an error the
    /// document is unchanged.
    pub fn execute(&mut self, command: Command) -> Result<(), CommandError> {
        let undo = self.apply(&command, &[])?;
        let created = undo.created();
        let history = &mut self.history;
        history.edits.truncate(history.applied);
        history.last_revision += 1;
        history.edits.push(Edit {
            command,
            undo: Some(undo),
            before: self.revision,
            after: history.last_revision,
            created,
        });
        history.applied += 1;
        self.revision = history.last_revision;
        Ok(())
    }

    /// Undoes the last applied command; `false` if there is none.
    pub fn undo(&mut self) -> bool {
        let Some(index) = self.history.applied.checked_sub(1) else {
            return false;
        };
        let edit = &mut self.history.edits[index];
        let undo = edit.undo.take().expect("applied edits keep their undo");
        let before = edit.before;
        self.revert(undo);
        self.history.applied = index;
        self.revision = before;
        true
    }

    /// Executes the next undone command again; `false` if there is none.
    pub fn redo(&mut self) -> bool {
        let index = self.history.applied;
        let Some(edit) = self.history.edits.get(index) else {
            return false;
        };
        let (command, after) = (edit.command.clone(), edit.after);
        let created = edit.created.clone();
        match self.apply(&command, &created) {
            Ok(undo) => {
                self.history.edits[index].undo = Some(undo);
                self.history.applied += 1;
                self.revision = after;
                true
            }
            Err(error) => {
                // Cannot happen: the state is the one the command was executed on.
                log::error!("redo of {command:?} failed: {error}");
                self.history.edits.truncate(index);
                false
            }
        }
    }

    /// The command [`Document::undo`] would undo.
    pub fn next_undo(&self) -> Option<&Command> {
        let index = self.history.applied.checked_sub(1)?;
        Some(&self.history.edits[index].command)
    }

    /// The object the last applied command created ([`Command::PlaceObject`], or [`Command::SetStartPosition`] for
    /// a slot without start position; the last copy of [`Command::DuplicateObjects`]); `None` if it created none.
    pub fn last_created(&self) -> Option<ObjectId> {
        self.last_created_objects().last().copied()
    }

    /// The objects the last applied command created, in the order it created them ([`Command::DuplicateObjects`]:
    /// the order of its objects); empty if it created none.
    pub fn last_created_objects(&self) -> &[ObjectId] {
        match self.history.applied.checked_sub(1) {
            Some(index) => &self.history.edits[index].created,
            None => &[],
        }
    }

    /// A new object id, above all ids given so far (`reuse`: the id the command got when it was first executed).
    pub(super) fn new_object_id(&mut self, reuse: Option<ObjectId>) -> ObjectId {
        reuse.unwrap_or_else(|| {
            let id = ObjectId(self.history.next_id);
            self.history.next_id += 1;
            id
        })
    }

    /// The command [`Document::redo`] would execute again.
    pub fn next_redo(&self) -> Option<&Command> {
        self.history
            .edits
            .get(self.history.applied)
            .map(|e| &e.command)
    }

    /// The objects of the level in file order (including the start positions).
    pub fn objects(&self) -> Vec<ObjectInfo> {
        (0..self.ids.len())
            .filter_map(|index| self.object_info(index))
            .collect()
    }

    /// The object `id`, if it exists.
    pub fn object(&self, id: ObjectId) -> Option<ObjectInfo> {
        self.object_index(id)
            .and_then(|index| self.object_info(index))
    }

    /// Index of object `id` in the `.wld` (file order, as `World::objects` and `PlacedObject::index`).
    pub fn object_index(&self, id: ObjectId) -> Option<usize> {
        self.ids.iter().position(|&i| i == id)
    }

    /// Id of the object at `index` in the `.wld`.
    pub fn object_id(&self, index: usize) -> Option<ObjectId> {
        self.ids.get(index).copied()
    }

    /// Script names (`OBJ_NAME`) of the objects of the level, each once. Derived from the objects in every state:
    /// a deleted object takes its name along, undo brings it back.
    pub fn script_names(&self) -> BTreeSet<String> {
        self.objects()
            .into_iter()
            .filter_map(|o| o.script_name)
            .collect()
    }

    /// Height of an object of type `guid` standing at `(x, z)`: the terrain height there (linear on the triangles of
    /// the tile); types standing on the water (`OBJ_ONWATER`: surf, fish, ships, start positions ...) at least the
    /// water level. All objects of the original levels but 2 per edition stand at this height.
    pub fn ground_height(&self, guid: u32, x: f32, z: f32) -> f32 {
        self.ground_height_on(&self.terrain, guid, x, z)
    }

    /// [`Document::ground_height`] on `terrain`, a terrain of the same level (e.g. a preview with other heights).
    pub(super) fn ground_height_on(
        &self,
        terrain: &opennml_world::terrain::Terrain,
        guid: u32,
        x: f32,
        z: f32,
    ) -> f32 {
        let on_water = self
            .project
            .objects
            .get(&guid)
            .is_some_and(|kind| kind.on_water);
        let height = terrain.height_at(x, z);
        if on_water {
            height.max(terrain.params.water_level)
        } else {
            height
        }
    }

    /// Name of object type `guid` in the project file of the level (`OBJ_NAME` of the type).
    pub fn type_name(&self, guid: u32) -> Option<&str> {
        self.project
            .objects
            .get(&guid)
            .map(|kind| kind.name.as_str())
    }

    fn object_info(&self, index: usize) -> Option<ObjectInfo> {
        let object = self.wld.object(index).ok()?;
        Some(ObjectInfo {
            id: self.ids[index],
            guid: object.guid,
            position: object.position,
            rotation_y: object.rotation[1],
            owner: object.color,
            script_name: object.name,
        })
    }

    /// Indices of the objects `ids` in their order: at least one, each once, all existing.
    fn indices(&self, ids: &[ObjectId]) -> Result<Vec<usize>, CommandError> {
        if ids.is_empty() {
            return Err(CommandError::NoObjects);
        }
        let index_of: BTreeMap<ObjectId, usize> = self
            .ids
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect();
        let mut seen = BTreeSet::new();
        ids.iter()
            .map(|&id| {
                if !seen.insert(id) {
                    return Err(CommandError::DuplicateObject(id));
                }
                index_of
                    .get(&id)
                    .copied()
                    .ok_or(CommandError::UnknownObject(id))
            })
            .collect()
    }

    /// Carries out `command` while the document is being made ([`crate::new_level`]): the same checks and changes as
    /// [`Document::execute`], but no step of the history and no unsaved change; the level starts so.
    pub(crate) fn build(&mut self, command: &Command) -> Result<(), CommandError> {
        self.apply(command, &[]).map(drop)
    }

    /// Carries out `command` and returns how to undo it; checks everything before changing anything. `created`: the
    /// ids of the objects the command created when it was first executed (redo), empty otherwise.
    fn apply(&mut self, command: &Command, created: &[ObjectId]) -> Result<Undo, CommandError> {
        if matches!(
            command,
            Command::PlaceObject { .. } | Command::SetStartPosition { .. }
        ) {
            return self.apply_placing(command, created.first().copied());
        }
        if let Some(result) = self.apply_players(command) {
            return result;
        }
        if let Some(result) = self.apply_textures(command) {
            return result;
        }
        if let Some(result) = self.apply_tints(command) {
            return result;
        }
        if let Some(result) = self.apply_terrain(command) {
            return result;
        }
        if let Some(result) = self.apply_water(command) {
            return result;
        }
        let indices = self.indices(&command.object_ids())?;
        match command {
            Command::MoveObjects { objects } => {
                if objects.iter().any(|o| !o.x.is_finite() || !o.z.is_finite()) {
                    return Err(CommandError::NotFinite);
                }
                let mut before = Vec::with_capacity(indices.len());
                for (&index, target) in indices.iter().zip(objects) {
                    let guid = self.wld.object(index).map_or(0, |o| o.guid);
                    let y = self.ground_height(guid, target.x, target.z);
                    before.push((index, self.wld.object_block(index).clone()));
                    self.wld.set_object_position(index, [target.x, y, target.z]);
                }
                Ok(Undo::Blocks(before))
            }
            Command::RotateObjects { objects } => {
                if objects.iter().any(|o| {
                    !o.rotation_y.is_finite()
                        || o.position.is_some_and(|p| p.iter().any(|v| !v.is_finite()))
                }) {
                    return Err(CommandError::NotFinite);
                }
                let mut before = Vec::with_capacity(indices.len());
                for (&index, target) in indices.iter().zip(objects) {
                    before.push((index, self.wld.object_block(index).clone()));
                    self.wld.set_object_rotation_y(index, target.rotation_y);
                    if let Some([x, z]) = target.position {
                        let guid = self.wld.object(index).map_or(0, |o| o.guid);
                        let y = self.ground_height(guid, x, z);
                        self.wld.set_object_position(index, [x, y, z]);
                    }
                }
                Ok(Undo::Blocks(before))
            }
            Command::DuplicateObjects { dx, dz, .. } => {
                Ok(Undo::Created(self.duplicate(&indices, *dx, *dz, created)?))
            }
            Command::DeleteObjects { .. } => {
                let mut order = indices;
                // From the back, so the indices still to remove stay valid.
                order.sort_unstable_by(|a, b| b.cmp(a));
                let removed = order
                    .into_iter()
                    .map(|index| {
                        let id = self.ids.remove(index);
                        (id, self.wld.remove_object(index))
                    })
                    .collect();
                Ok(Undo::Removed(removed))
            }
            Command::PlaceObject { .. }
            | Command::SetStartPosition { .. }
            | Command::AddPlayer { .. }
            | Command::RemovePlayer { .. }
            | Command::SetPlayer { .. }
            | Command::SetStartResource { .. }
            | Command::SetLevelResource { .. }
            | Command::SetSeason { .. }
            | Command::SetWater(_)
            | Command::SetSteepnessLimit { .. }
            | Command::SetHeightRect { .. }
            | Command::SetTextureRect { .. }
            | Command::SetTintRect { .. }
            | Command::BrushStroke { .. } => unreachable!("applied above: {command:?}"),
            Command::SetObjectProperty {
                property, value, ..
            } => Ok(Undo::Blocks(self.set_property(&indices, *property, value)?)),
            Command::ResetObjectProperty { property, .. } => {
                Ok(Undo::Blocks(self.reset_property(&indices, *property)?))
            }
            Command::SetOwner { owner, .. } => Ok(Undo::Blocks(self.set_owner(&indices, *owner)?)),
        }
    }

    /// Puts the state before a command back.
    fn revert(&mut self, undo: Undo) {
        match undo {
            Undo::Blocks(blocks) => {
                for (index, block) in blocks.into_iter().rev() {
                    self.wld.replace_object_block(index, block);
                }
            }
            Undo::Removed(removed) => {
                for (id, object) in removed.into_iter().rev() {
                    let index = self.wld.restore_object(object);
                    self.ids.insert(index, id);
                }
            }
            Undo::Created(ids) => {
                for id in ids.into_iter().rev() {
                    let index = self.object_index(id).expect("created objects exist");
                    self.ids.remove(index);
                    self.wld.remove_object(index);
                }
            }
            Undo::Players(undo) => self.revert_players(undo),
            Undo::Terrain(undo) => self.revert_terrain(undo),
            Undo::Water(undo) => self.revert_water(undo),
            Undo::Textures(undo) => self.revert_textures(undo),
            Undo::Tints(undo) => self.revert_tints(undo),
        }
    }
}
