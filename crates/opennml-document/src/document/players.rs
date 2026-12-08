//! Commands and queries of the players, start positions and level defaults.
//!
//! Commands that change the `.lvl` keep the whole `.lvl` model from before as their undo (it is small), so undo is
//! byte-identical. Removing a player removes the objects of its slot in the same step (decision: no object is left
//! behind on a slot without player). A start position is an object of type [`START_POSITION_GUID`] owned by the slot;
//! setting it moves the existing one or adds one.

use opennml_formats::FormatError;
use opennml_formats::lvl::{LvlFile, NewPlayer};
use opennml_formats::wld::{NewObject, RemovedObject};

use super::Document;
use super::history::Undo;
use crate::command::{
    Command, CommandError, LevelDefaults, NATIONS, ObjectId, Resource, Resources,
    START_POSITION_GUID, Season,
};

/// Highest `PLAYER_TYPE` (0 human, 1 AI, 2 passive AI).
const MAX_KIND: u32 = 2;

/// What puts the state before a player command back.
#[derive(Debug, Clone, Default)]
pub(in crate::document) struct PlayersUndo {
    /// The `.lvl` before the command.
    lvl: Option<Box<LvlFile>>,
    /// Objects removed with a player, in the order of removal.
    removed: Vec<(ObjectId, RemovedObject)>,
    /// The object the command added.
    added: Option<ObjectId>,
}

impl Document {
    /// The level defaults: default starting resources, season and time of day.
    pub fn level_defaults(&self) -> LevelDefaults {
        let entries = self.lvl.level_resources().unwrap_or_default();
        let season = entries
            .iter()
            .find(|e| e.guid == Season::CONFIG_GUID)
            .and_then(|e| e.value.as_deref())
            .and_then(Season::from_lvl_value);
        LevelDefaults {
            resources: resources(&entries),
            season,
        }
    }

    /// Starting resources of every player (file order) as its own `[RESOURCES]` block holds them.
    pub(super) fn player_resources(&self) -> Vec<Resources> {
        self.lvl
            .players()
            .map(|players| players.iter().map(|p| resources(&p.resources)).collect())
            .unwrap_or_default()
    }

    /// Position of the start position of `slot`: the last start position object it owns (the one the game uses).
    pub(super) fn start_position(&self, slot: i32) -> Option<[f32; 3]> {
        let index = self.start_position_index(slot)?;
        self.wld.object(index).ok().map(|o| o.position)
    }

    /// Index in the `.wld` of the last start position object of `slot`.
    fn start_position_index(&self, slot: i32) -> Option<usize> {
        (0..self.ids.len()).rev().find(|&index| {
            self.wld
                .object(index)
                .is_ok_and(|o| o.guid == START_POSITION_GUID && o.color == Some(slot))
        })
    }

    /// Player slots in file order.
    fn slots(&self) -> Vec<i32> {
        self.lvl
            .runtime()
            .map(|level| level.players.iter().map(|p| p.color).collect())
            .unwrap_or_default()
    }

    /// Index (file order) of the first player on `slot`.
    fn player_index(&self, slot: i32) -> Result<usize, CommandError> {
        self.slots()
            .iter()
            .position(|&s| s == slot)
            .ok_or(CommandError::NoPlayer(slot))
    }

    /// Carries out a command of this module; `None` for other commands. Checks everything before changing anything.
    pub(super) fn apply_players(
        &mut self,
        command: &Command,
    ) -> Option<Result<Undo, CommandError>> {
        let result = match command {
            Command::AddPlayer {
                slot,
                name,
                nation,
                kind,
            } => self.add_player(*slot, name, nation, *kind),
            Command::RemovePlayer { slot } => self.remove_player(*slot),
            Command::SetPlayer {
                slot,
                name,
                nation,
                kind,
            } => self.set_player(*slot, name.as_deref(), nation.as_deref(), *kind),
            Command::SetStartResource {
                slot,
                resource,
                amount,
            } => {
                let amount = amount.to_string();
                self.player_index(*slot).and_then(|index| {
                    self.edit_lvl(|lvl| {
                        lvl.set_player_resource(index, resource.config_guid(), &amount)
                            .map_err(file_error)
                    })
                })
            }
            Command::SetLevelResource { resource, amount } => {
                let amount = amount.to_string();
                self.edit_lvl(|lvl| {
                    lvl.set_level_resource(resource.config_guid(), &amount)
                        .map_err(file_error)
                })
            }
            Command::SetSeason { season } => self.edit_lvl(|lvl| {
                lvl.set_level_resource(Season::CONFIG_GUID, season.lvl_value())
                    .map_err(file_error)
            }),
            Command::SetStartPosition { slot, x, z } => self.set_start_position(*slot, *x, *z),
            _ => return None,
        };
        Some(result)
    }

    /// Puts the state before a player command back.
    pub(super) fn revert_players(&mut self, undo: PlayersUndo) {
        if let Some(id) = undo.added
            && let Some(index) = self.object_index(id)
        {
            self.wld.remove_object(index);
            self.ids.remove(index);
            // Undo goes back in order: the id was the last one given, redo gives it again.
            self.history.next_id = id.0;
        }
        for (id, object) in undo.removed.into_iter().rev() {
            let index = self.wld.restore_object(object);
            self.ids.insert(index, id);
        }
        if let Some(lvl) = undo.lvl {
            self.lvl = *lvl;
        }
    }

    /// Changes a copy of the `.lvl` with `edit`; on success the copy replaces it, the old one is the undo.
    fn edit_lvl(
        &mut self,
        edit: impl FnOnce(&mut LvlFile) -> Result<(), CommandError>,
    ) -> Result<Undo, CommandError> {
        let mut lvl = self.lvl.clone();
        edit(&mut lvl)?;
        let before = std::mem::replace(&mut self.lvl, lvl);
        Ok(Undo::Players(PlayersUndo {
            lvl: Some(Box::new(before)),
            ..PlayersUndo::default()
        }))
    }

    fn add_player(
        &mut self,
        slot: i32,
        name: &str,
        nation: &str,
        kind: u32,
    ) -> Result<Undo, CommandError> {
        if !(0..8).contains(&slot) {
            return Err(CommandError::InvalidSlot(slot));
        }
        if self.slots().contains(&slot) {
            return Err(CommandError::SlotTaken(slot));
        }
        check_nation(nation)?;
        check_kind(kind)?;
        let new = NewPlayer {
            name: name.to_string(),
            nation: nation.to_string(),
            kind,
            slot,
        };
        self.edit_lvl(|lvl| {
            lvl.add_player(&new)
                .map(drop)
                .map_err(|e| text_error(e, name))
        })
    }

    fn remove_player(&mut self, slot: i32) -> Result<Undo, CommandError> {
        let index = self.player_index(slot)?;
        if self.slots().len() == 1 {
            return Err(CommandError::LastPlayer);
        }
        let Undo::Players(mut undo) =
            self.edit_lvl(|lvl| lvl.remove_player(index).map_err(file_error))?
        else {
            unreachable!("edit_lvl gives a player undo")
        };
        // The objects of the slot, from the back so the indices still to remove stay valid.
        let owned: Vec<usize> = (0..self.ids.len())
            .rev()
            .filter(|&i| self.wld.object(i).is_ok_and(|o| o.color == Some(slot)))
            .collect();
        undo.removed = owned
            .into_iter()
            .map(|index| {
                let id = self.ids.remove(index);
                (id, self.wld.remove_object(index))
            })
            .collect();
        Ok(Undo::Players(undo))
    }

    fn set_player(
        &mut self,
        slot: i32,
        name: Option<&str>,
        nation: Option<&str>,
        kind: Option<u32>,
    ) -> Result<Undo, CommandError> {
        let index = self.player_index(slot)?;
        if name.is_none() && nation.is_none() && kind.is_none() {
            return Err(CommandError::NothingToChange);
        }
        if let Some(nation) = nation {
            check_nation(nation)?;
        }
        if let Some(kind) = kind {
            check_kind(kind)?;
        }
        self.edit_lvl(|lvl| {
            if let Some(name) = name {
                lvl.set_player_name(index, name)
                    .map_err(|e| text_error(e, name))?;
            }
            if let Some(nation) = nation {
                lvl.set_player_nation(index, nation).map_err(file_error)?;
            }
            if let Some(kind) = kind {
                lvl.set_player_kind(index, kind).map_err(file_error)?;
            }
            Ok(())
        })
    }

    fn set_start_position(&mut self, slot: i32, x: f32, z: f32) -> Result<Undo, CommandError> {
        self.player_index(slot)?;
        if !x.is_finite() || !z.is_finite() {
            return Err(CommandError::NotFinite);
        }
        let y = self.ground_height(START_POSITION_GUID, x, z);
        if let Some(index) = self.start_position_index(slot) {
            let before = self.wld.object_block(index).clone();
            self.wld.set_object_position(index, [x, y, z]);
            return Ok(Undo::Blocks(vec![(index, before)]));
        }
        let index = self.wld.add_object(&NewObject {
            guid: START_POSITION_GUID,
            position: [x, y, z],
            rotation_y: 0.0,
            color: slot,
        });
        let id = ObjectId(self.history.next_id);
        self.history.next_id += 1;
        self.ids.insert(index, id);
        Ok(Undo::Players(PlayersUndo {
            added: Some(id),
            ..PlayersUndo::default()
        }))
    }
}

/// Resources of the `CONFIG_GUID` blocks of a `[RESOURCES]` block (the last entry of a resource counts, as for the
/// game).
fn resources(entries: &[opennml_formats::lvl::ConfigEntry]) -> Resources {
    let value = |resource: Resource| {
        entries
            .iter()
            .rev()
            .find(|e| e.guid == resource.config_guid())
            .and_then(|e| e.value.as_deref())
            .and_then(|v| v.trim().parse().ok())
    };
    Resources {
        wood: value(Resource::Wood),
        food: value(Resource::Food),
        gold: value(Resource::Gold),
    }
}

fn check_nation(nation: &str) -> Result<(), CommandError> {
    if NATIONS.contains(&nation) {
        Ok(())
    } else {
        Err(CommandError::UnknownNation(nation.to_string()))
    }
}

fn check_kind(kind: u32) -> Result<(), CommandError> {
    if kind <= MAX_KIND {
        Ok(())
    } else {
        Err(CommandError::UnknownKind(kind))
    }
}

/// A value the format rejects is a text it cannot hold.
fn text_error(error: FormatError, text: &str) -> CommandError {
    match error {
        FormatError::Invalid(_) => CommandError::InvalidText(text.to_string()),
        other => file_error(other),
    }
}

fn file_error(error: FormatError) -> CommandError {
    CommandError::File(error.to_string())
}
