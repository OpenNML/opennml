//! Properties and owner of objects: the query of the properties of an object, and carrying out the commands that
//! set or reset a property or set the owner.

use opennml_formats::wld::ObjectBlock;

use super::Document;
use crate::catalog::ObjectProperty;
use crate::command::{CommandError, ObjectId};

/// Object type of the start positions: their owner is the player slot they stand for (own command per slot).
pub(crate) const START_POSITION: u32 = 4200;

/// Owner value for "no player" (`OBJ_COLOR 8`).
pub const NEUTRAL: i32 = 8;

impl Document {
    /// The properties of object `id`: those of its type in the catalog with default and the value set in the object,
    /// then the properties of its `[CONFIG]` block the catalog does not know. `None` if the object does not exist.
    pub fn object_properties(&self, id: ObjectId) -> Option<Vec<ObjectProperty>> {
        let index = self.object_index(id)?;
        let guid = self.wld.object(index).ok()?.guid;
        let entries = self.wld.object_block(index).config_entries();
        // The value of an entry the run time reads as enabled; the last entry of a property counts.
        let set = |property: u32| {
            entries
                .iter()
                .rev()
                .find(|e| e.guid == property)
                .filter(|e| e.enabled)
                .and_then(|e| e.value.clone())
        };
        let mut out: Vec<ObjectProperty> = self
            .catalog
            .properties(guid)
            .iter()
            .map(|def| ObjectProperty {
                guid: def.guid,
                label: def.label.clone(),
                kind: Some(def.kind.clone()),
                default: self.catalog.default_value(guid, def.guid),
                value: set(def.guid),
            })
            .collect();
        for entry in &entries {
            if out.iter().any(|p| p.guid == entry.guid) {
                continue;
            }
            out.push(ObjectProperty {
                guid: entry.guid,
                label: entry.label.clone().unwrap_or_default(),
                kind: None,
                default: None,
                value: set(entry.guid),
            });
        }
        Some(out)
    }

    /// Sets property `property` of the objects `indices` to `value` (checked against the catalog of each type).
    pub(super) fn set_property(
        &mut self,
        indices: &[usize],
        property: u32,
        value: &str,
    ) -> Result<Vec<(usize, ObjectBlock)>, CommandError> {
        let mut planned = Vec::with_capacity(indices.len());
        for &index in indices {
            let guid = self.wld.object(index).map_or(0, |o| o.guid);
            let def = self.catalog.property(guid, property).ok_or_else(|| {
                CommandError::UnknownProperty {
                    object: self.ids[index],
                    property,
                }
            })?;
            let stored = def
                .normalize(value)
                .ok_or_else(|| CommandError::InvalidValue {
                    property,
                    value: value.to_string(),
                })?;
            planned.push((index, stored, def.label.clone()));
        }
        self.edit_blocks(planned.into_iter().map(|(index, stored, label)| {
            (index, move |doc: &mut Document, index| {
                doc.wld
                    .set_object_config(index, property, &stored, Some(&label))
            })
        }))
    }

    /// Resets property `property` of the objects `indices` to the default of their type: the property of their type
    /// or one their `[CONFIG]` block has.
    pub(super) fn reset_property(
        &mut self,
        indices: &[usize],
        property: u32,
    ) -> Result<Vec<(usize, ObjectBlock)>, CommandError> {
        for &index in indices {
            let guid = self.wld.object(index).map_or(0, |o| o.guid);
            let known = self.catalog.property(guid, property).is_some()
                || self
                    .wld
                    .object_block(index)
                    .config_entries()
                    .iter()
                    .any(|e| e.guid == property);
            if !known {
                return Err(CommandError::UnknownProperty {
                    object: self.ids[index],
                    property,
                });
            }
        }
        self.edit_blocks(indices.iter().map(|&index| {
            (index, move |doc: &mut Document, index| {
                doc.wld.reset_object_config(index, property)
            })
        }))
    }

    /// Sets the owner of the objects `indices`: player slot 0-7 or [`NEUTRAL`]. Start positions keep theirs.
    pub(super) fn set_owner(
        &mut self,
        indices: &[usize],
        owner: i32,
    ) -> Result<Vec<(usize, ObjectBlock)>, CommandError> {
        if !(0..=NEUTRAL).contains(&owner) {
            return Err(CommandError::InvalidOwner(owner));
        }
        for &index in indices {
            if self
                .wld
                .object(index)
                .is_ok_and(|o| o.guid == START_POSITION)
            {
                return Err(CommandError::StartPosition(self.ids[index]));
            }
        }
        self.edit_blocks(indices.iter().map(|&index| {
            (index, move |doc: &mut Document, index| {
                doc.wld.set_object_color(index, owner);
                Ok(())
            })
        }))
    }

    /// Runs `edit` on each object and returns the blocks before; if one fails, the blocks edited so far are put back
    /// and nothing has changed.
    fn edit_blocks<F>(
        &mut self,
        edits: impl IntoIterator<Item = (usize, F)>,
    ) -> Result<Vec<(usize, ObjectBlock)>, CommandError>
    where
        F: FnOnce(&mut Document, usize) -> Result<(), opennml_formats::FormatError>,
    {
        let mut before: Vec<(usize, ObjectBlock)> = Vec::new();
        for (index, edit) in edits {
            before.push((index, self.wld.object_block(index).clone()));
            if let Err(error) = edit(self, index) {
                for (index, block) in before.into_iter().rev() {
                    self.wld.replace_object_block(index, block);
                }
                return Err(CommandError::Format(error.to_string()));
            }
        }
        Ok(before)
    }
}
