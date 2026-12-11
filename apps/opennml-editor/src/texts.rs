//! Texts of the editor: own texts of the reimplementation from 99 200 on (`crates/opennml-ui/texts/*.txt`), in the
//! language of the edition like the other own texts, or the language chosen with `--language`.

use opennml_document::name::{MAX_NAME_LEN, NameError};
use opennml_document::{Command, CommandError, Resource, SaveError, Season};
use opennml_rda::GameVersion;
use opennml_ui::own_texts;

pub const FILE: i32 = 99_200;
pub const OPEN_LEVEL_MENU: i32 = 99_201;
pub const SAVE: i32 = 99_202;
pub const SAVE_AS_MENU: i32 = 99_203;
pub const QUIT: i32 = 99_204;
pub const VIEW: i32 = 99_205;
pub const FREE_CAMERA_MENU: i32 = 99_206;
pub const LEVEL: i32 = 99_207;
pub const NAME: i32 = 99_208;
/// `%s`: path of the original level.
pub const ORIGINAL_LEVEL: i32 = 99_209;
pub const OWN_LEVEL: i32 = 99_210;
pub const PLAYERS: i32 = 99_211;
pub const NATION: i32 = 99_213;
pub const KIND: i32 = 99_214;
pub const HUMAN: i32 = 99_215;
pub const AI: i32 = 99_216;
pub const PASSIVE_AI: i32 = 99_217;
pub const FILES: i32 = 99_218;
pub const UNSAVED_STATUS: i32 = 99_219;
pub const OPEN_LEVEL: i32 = 99_220;
pub const ORIGINAL_LEVELS: i32 = 99_221;
pub const OWN_LEVELS: i32 = 99_222;
pub const FILTER: i32 = 99_223;
pub const OPEN: i32 = 99_224;
pub const CANCEL: i32 = 99_225;
pub const SAVE_LEVEL_AS: i32 = 99_226;
pub const OWN_LEVEL_NAME: i32 = 99_227;
pub const ORIGINAL_NEEDS_NAME: i32 = 99_228;
pub const NAME_EMPTY: i32 = 99_229;
/// `%d`: the longest name.
pub const NAME_TOO_LONG: i32 = 99_230;
/// `%s`: the first character that is not allowed.
pub const NAME_CHARACTER: i32 = 99_231;
pub const NAME_RESERVED: i32 = 99_232;
pub const NAME_TAKEN: i32 = 99_233;
pub const NAME_ORIGINAL: i32 = 99_234;
pub const NAME_DIALOG: i32 = 99_235;
/// `%s`: the base name.
pub const SAVED_AS: i32 = 99_236;
/// `%s`: the cause.
pub const NOT_SAVED: i32 = 99_237;
pub const NO_USER_FOLDER: i32 = 99_238;
pub const UNSAVED_TITLE: i32 = 99_239;
pub const UNSAVED_QUESTION: i32 = 99_240;
pub const DISCARD: i32 = 99_241;
/// `%s`: the cause.
pub const NOT_OPENED: i32 = 99_242;
pub const NO_LEVEL: i32 = 99_243;
pub const GAME_CAMERA: i32 = 99_244;
pub const FREE_CAMERA: i32 = 99_245;
/// `%s`: the folder.
pub const USER_FOLDER: i32 = 99_246;
pub const EDIT: i32 = 99_247;
pub const UNDO: i32 = 99_248;
pub const REDO: i32 = 99_249;
pub const ROTATE_LEFT: i32 = 99_250;
pub const ROTATE_RIGHT: i32 = 99_251;
pub const DELETE: i32 = 99_252;
pub const SELECTION: i32 = 99_253;
pub const NOTHING_SELECTED: i32 = 99_254;
/// `%d`: number of objects.
pub const SELECTED_COUNT: i32 = 99_255;
pub const OBJECT: i32 = 99_256;
pub const TYPE: i32 = 99_257;
pub const OWNER: i32 = 99_258;
pub const SCRIPT_NAME: i32 = 99_259;
pub const POSITION: i32 = 99_260;
pub const ROTATION: i32 = 99_261;
pub const NEUTRAL_NAME: i32 = 99_262;
pub const EDIT_HINT: i32 = 99_263;
/// `%s`: the cause.
pub const NOT_CHANGED: i32 = 99_264;
pub const MOVE_OBJECTS: i32 = 99_265;
pub const ROTATE_OBJECTS: i32 = 99_266;
pub const DELETE_OBJECTS: i32 = 99_267;

// Duplicating: 99 600-99 619.
pub const DUPLICATE: i32 = 99_600;
pub const DUPLICATE_OBJECTS: i32 = 99_601;
// Placing: 99 300-99 349 (place menu and active owner in the toolbar: `crate::placing::ids`).
pub const NO_NATION: i32 = 99_301;
pub const START_POSITION: i32 = 99_302;
pub const AMBIENT_EFFECT: i32 = 99_303;
pub const PLACE_HINT: i32 = 99_304;
pub const CHOOSE_TYPE: i32 = 99_305;
pub const PLACE_OBJECT: i32 = 99_306;
pub const SET_START_POSITION: i32 = 99_307;
pub const NO_PREVIEW: i32 = 99_309;

// Players, start positions and level defaults: 99 400-99 449 (the start position and the name of its command are
// `START_POSITION` and `SET_START_POSITION` above; 99 400 and 99 425 stay free).
pub const NONE: i32 = 99_401;
pub const SET_ON_MAP: i32 = 99_402;
/// `%s`: the slot.
pub const PLACING_START: i32 = 99_403;
pub const REMOVE_PLAYER: i32 = 99_404;
/// `%s`: the slot, `%s`: number of objects.
pub const REMOVE_PLAYER_QUESTION: i32 = 99_405;
pub const ADD_PLAYER: i32 = 99_406;
pub const STARTING_RESOURCES: i32 = 99_407;
pub const WOOD: i32 = 99_408;
pub const FOOD: i32 = 99_409;
pub const GOLD: i32 = 99_410;
pub const LEVEL_DEFAULTS: i32 = 99_411;
pub const SEASON: i32 = 99_412;
pub const SUMMER_DAY: i32 = 99_413;
pub const SUMMER_NIGHT: i32 = 99_414;
pub const WINTER_DAY: i32 = 99_415;
pub const WINTER_NIGHT: i32 = 99_416;
pub const NOT_SET: i32 = 99_417;
/// `%s`: the slot shown from 1.
pub const DEFAULT_PLAYER_NAME: i32 = 99_418;
pub const ADD_PLAYER_COMMAND: i32 = 99_419;
pub const REMOVE_PLAYER_COMMAND: i32 = 99_420;
pub const SET_PLAYER_COMMAND: i32 = 99_421;
pub const SET_START_RESOURCE_COMMAND: i32 = 99_422;
pub const SET_LEVEL_RESOURCE_COMMAND: i32 = 99_423;
pub const SET_SEASON_COMMAND: i32 = 99_424;
pub const NO_FREE_SLOT: i32 = 99_426;
pub const REMOVE: i32 = 99_427;
/// `%s`: the slot.
pub const SLOT_NUMBER: i32 = 99_428;
pub const PLAYERS_HINT: i32 = 99_429;

// Test play: 99 480-99 529.
pub const TEST_PLAY: i32 = 99_480;
pub const START_TEST_PLAY: i32 = 99_481;
pub const PLAY_AS: i32 = 99_482;
pub const END_TEST_PLAY: i32 = 99_483;
pub const PAUSE: i32 = 99_484;
pub const GAME_SPEED: i32 = 99_485;
pub const FOG_OFF: i32 = 99_486;
pub const SLOT_PLAYED: i32 = 99_487;
pub const STEPS: i32 = 99_488;
pub const CHECKSUM: i32 = 99_489;
pub const TEST_MAP: i32 = 99_490;
pub const TEST_SCENARIO: i32 = 99_491;
/// `%s`: the cause.
pub const TEST_NOT_STARTED: i32 = 99_492;
pub const TEST_HINT: i32 = 99_493;
pub const FIRST_HUMAN: i32 = 99_494;
// Terrain: 99 840-99 869 here and in `crate::terrain::ids` (from 99 853), water 99 870-99 889 (`crate::water::ids`),
// ground textures 99 900-99 929, the overlay walkability 99 930-99 959, tints 99 960-99 979 (their modules).
// Commands on the terrain: 99 840-99 849.
pub const SET_HEIGHT_RECT_COMMAND: i32 = 99_840;
/// `%s`: the rectangle, the largest x and z.
pub const INVALID_RECT: i32 = 99_841;
/// `%s`: the texture GUID (water textures, texture brush and rectangle).
pub const UNKNOWN_TEXTURE: i32 = 99_842;
// Brush strokes: 99 850-99 852.
pub const BRUSH_STROKE_COMMAND: i32 = 99_850;
/// `%s`: the largest radius.
pub const INVALID_BRUSH: i32 = 99_851;
/// `%s`: the most stamps of a stroke.
pub const TOO_MANY_STAMPS: i32 = 99_852;

/// The texts of one language.
#[derive(Debug, Clone, Copy)]
pub struct Texts {
    pub version: GameVersion,
}

impl Texts {
    /// The text `id`; an unknown ID shows as its number.
    pub fn get(&self, id: i32) -> String {
        own_texts::text(id, self.version).map_or_else(|| format!("#{id}"), str::to_string)
    }

    /// The text `id` with its placeholders filled ([`own_texts::fill`]).
    pub fn fill(&self, id: i32, args: &[&str]) -> String {
        own_texts::fill(&self.get(id), args)
    }

    /// Message for a name that cannot be used.
    pub fn name_error(&self, error: &NameError) -> String {
        match error {
            NameError::Empty => self.get(NAME_EMPTY),
            NameError::TooLong => self.fill(NAME_TOO_LONG, &[&MAX_NAME_LEN.to_string()]),
            NameError::InvalidCharacter(c) => self.fill(NAME_CHARACTER, &[&c.to_string()]),
            NameError::Reserved => self.get(NAME_RESERVED),
            NameError::Taken => self.get(NAME_TAKEN),
            NameError::ShadowsOriginal => self.get(NAME_ORIGINAL),
            NameError::ClashesWithDialog => self.get(NAME_DIALOG),
        }
    }

    /// Message for a failed save.
    pub fn save_error(&self, error: &SaveError) -> String {
        let cause = match error {
            SaveError::NameRequired => self.get(ORIGINAL_NEEDS_NAME),
            SaveError::NewLevelNeedsName => self.get(crate::new_level::ids::NEW_NEEDS_NAME),
            SaveError::Name(error) => self.name_error(error),
            SaveError::NoUserFolder => self.get(NO_USER_FOLDER),
            SaveError::Io { .. } => error.to_string(),
        };
        self.fill(NOT_SAVED, &[&cause])
    }

    /// Short name of a command (menu entries "Undo" and "Redo").
    pub fn command(&self, command: &Command) -> String {
        self.get(match command {
            Command::MoveObjects { .. } => MOVE_OBJECTS,
            Command::RotateObjects { .. } => ROTATE_OBJECTS,
            Command::DeleteObjects { .. } => DELETE_OBJECTS,
            Command::DuplicateObjects { .. } => DUPLICATE_OBJECTS,
            Command::PlaceObject { .. } => PLACE_OBJECT,
            Command::SetStartPosition { .. } => SET_START_POSITION,
            Command::SetObjectProperty { .. } => crate::details::ids::SET_PROPERTY,
            Command::ResetObjectProperty { .. } => crate::details::ids::RESET_PROPERTY,
            Command::SetOwner { .. } => crate::details::ids::SET_OWNER,
            Command::AddPlayer { .. } => ADD_PLAYER_COMMAND,
            Command::RemovePlayer { .. } => REMOVE_PLAYER_COMMAND,
            Command::SetPlayer { .. } => SET_PLAYER_COMMAND,
            Command::SetStartResource { .. } => SET_START_RESOURCE_COMMAND,
            Command::SetLevelResource { .. } => SET_LEVEL_RESOURCE_COMMAND,
            Command::SetSeason { .. } => SET_SEASON_COMMAND,
            Command::SetHeightRect { .. } => SET_HEIGHT_RECT_COMMAND,
            Command::SetTextureRect { .. } => crate::ground_texture::ids::SET_TEXTURE_RECT_COMMAND,
            Command::SetTintRect { .. } => crate::tint::ids::SET_TINT_RECT_COMMAND,
            Command::BrushStroke { .. } => BRUSH_STROKE_COMMAND,
            Command::SetWater(_) => crate::water::ids::SET_WATER_COMMAND,
            Command::SetSteepnessLimit { .. } => crate::water::ids::SET_STEEPNESS_LIMIT_COMMAND,
        })
    }

    /// Name of a resource.
    pub fn resource(&self, resource: Resource) -> String {
        self.get(match resource {
            Resource::Wood => WOOD,
            Resource::Food => FOOD,
            Resource::Gold => GOLD,
        })
    }

    /// Name of a season and time of day.
    pub fn season(&self, season: Season) -> String {
        self.get(match season {
            Season::SummerDay => SUMMER_DAY,
            Season::SummerNight => SUMMER_NIGHT,
            Season::WinterDay => WINTER_DAY,
            Season::WinterNight => WINTER_NIGHT,
        })
    }

    /// Own name of the object property `CONFIG_GUID` `guid` (the labels of the original data are German);
    /// `None` for a property without one.
    pub fn property_name(&self, guid: u32) -> Option<String> {
        use crate::details::ids;
        let id = match guid {
            1 => ids::IN_LEVEL,
            10..=34 => ids::COST_FOOD + (guid - 10) as i32,
            _ => return None,
        };
        Some(self.get(id))
    }

    /// Cause of a command that was not executed, in the language of the texts.
    pub fn command_error(&self, error: &CommandError) -> String {
        use crate::details::ids;
        let property = |guid: u32| self.property_name(guid).unwrap_or_else(|| guid.to_string());
        match error {
            CommandError::InvalidValue {
                property: guid,
                value,
            } => self.fill(ids::INVALID_VALUE, &[&property(*guid), value]),
            CommandError::StartPosition(id) => {
                self.fill(ids::START_POSITION_OWNER, &[&id.to_string()])
            }
            CommandError::NothingToChange => self.get(ids::NOTHING_TO_CHANGE),
            CommandError::InvalidText(text) => self.fill(ids::INVALID_TEXT, &[text]),
            CommandError::SlotTaken(slot) => self.fill(ids::SLOT_TAKEN, &[&slot.to_string()]),
            CommandError::NoPlayer(slot) => self.fill(ids::NO_PLAYER, &[&slot.to_string()]),
            CommandError::LastPlayer => self.get(ids::LAST_PLAYER),
            CommandError::UnknownType(guid) => self.fill(ids::UNKNOWN_TYPE, &[&guid.to_string()]),
            CommandError::UnknownNation(nation) => self.fill(ids::UNKNOWN_NATION, &[nation]),
            CommandError::UnknownObject(id) => self.fill(ids::UNKNOWN_OBJECT, &[&id.to_string()]),
            CommandError::NotFinite => self.get(ids::NOT_FINITE),
            CommandError::Format(cause) => self.fill(ids::FORMAT_ERROR, &[cause]),
            CommandError::DuplicateStartPosition(id) => {
                self.fill(ids::DUPLICATE_START_POSITION, &[&id.to_string()])
            }
            CommandError::NoObjects => self.get(ids::NO_OBJECTS),
            CommandError::DuplicateObject(id) => {
                self.fill(ids::DUPLICATE_OBJECT, &[&id.to_string()])
            }
            CommandError::StartPositionByPlace => self.get(ids::START_POSITION_BY_PLACE),
            CommandError::InvalidOwner(owner) => {
                self.fill(ids::INVALID_OWNER, &[&owner.to_string()])
            }
            CommandError::InvalidSlot(slot) => self.fill(ids::INVALID_SLOT, &[&slot.to_string()]),
            CommandError::UnknownProperty { object, property } => self.fill(
                ids::UNKNOWN_PROPERTY,
                &[&object.to_string(), &property.to_string()],
            ),
            CommandError::UnknownKind(kind) => self.fill(ids::UNKNOWN_KIND, &[&kind.to_string()]),
            CommandError::InvalidRect { rect, max_x, max_z } => self.fill(
                INVALID_RECT,
                &[&format!("{rect:?}"), &max_x.to_string(), &max_z.to_string()],
            ),
            CommandError::InvalidBrush => self.fill(
                INVALID_BRUSH,
                &[&opennml_document::brush::MAX_RADIUS.to_string()],
            ),
            CommandError::TooManyStamps { max } => self.fill(TOO_MANY_STAMPS, &[&max.to_string()]),
            CommandError::InvalidTerrainValue {
                field,
                value,
                allowed,
            } => self.fill(
                crate::water::ids::INVALID_TERRAIN_VALUE,
                &[field, value, allowed],
            ),
            CommandError::UnknownTexture(guid) => self.fill(UNKNOWN_TEXTURE, &[&guid.to_string()]),
            CommandError::UnknownColor(guid) => {
                self.fill(crate::tint::ids::UNKNOWN_COLOR, &[&guid.to_string()])
            }
            // A file without the layout a command needs: the cause names the file and the block.
            CommandError::File(cause) => cause.clone(),
        }
    }

    /// Name of a player type (`PLAYER_TYPE`).
    pub fn player_kind(&self, kind: u32) -> String {
        match kind {
            0 => self.get(HUMAN),
            1 => self.get(AI),
            2 => self.get(PASSIVE_AI),
            other => other.to_string(),
        }
    }
}

/// Asserts that every text of `ids` exists in both languages (the test of each module's texts).
#[cfg(test)]
pub(crate) fn assert_texts_exist(ids: impl IntoIterator<Item = i32>) {
    for id in ids {
        for version in [GameVersion::German, GameVersion::English] {
            assert!(own_texts::text(id, version).is_some(), "{id} {version:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every ID of the editor has a text in both languages, the placeholders as documented here.
    #[test]
    fn every_editor_text_exists_in_both_languages() {
        let players = (NONE..=SET_SEASON_COMMAND).chain(NO_FREE_SLOT..=PLAYERS_HINT);
        // 99 212 is free (no text).
        assert_texts_exist(
            (FILE..=PLAYERS)
                .chain(NATION..=DELETE_OBJECTS)
                .chain(DUPLICATE..=DUPLICATE_OBJECTS)
                .chain(NO_NATION..=SET_START_POSITION)
                .chain([NO_PREVIEW])
                .chain(players)
                .chain(TEST_PLAY..=FIRST_HUMAN)
                .chain(SET_HEIGHT_RECT_COMMAND..=UNKNOWN_TEXTURE)
                .chain(BRUSH_STROKE_COMMAND..=TOO_MANY_STAMPS),
        );
        let texts = Texts {
            version: GameVersion::English,
        };
        assert_eq!(
            texts.name_error(&NameError::InvalidCharacter(' ')),
            "The name can only contain the letters A-Z, digits, - and _ (not \" \")."
        );
        assert_eq!(
            texts.name_error(&NameError::TooLong),
            "The name can have at most 64 characters."
        );
        let german = Texts {
            version: GameVersion::German,
        };
        assert_eq!(
            german.save_error(&SaveError::NameRequired),
            "Das Level konnte nicht gespeichert werden: Ein Originallevel wird als eigenes Level unter neuem Namen \
             gespeichert."
        );
        assert_eq!(
            german.save_error(&SaveError::NewLevelNeedsName),
            "Das Level konnte nicht gespeichert werden: Ein neues Level wird unter einem Namen als eigenes Level \
             gespeichert."
        );
    }
}
