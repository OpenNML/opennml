//! Check of the level against the limits of the reimplementation (not against those of the original): a list of
//! findings, errors and warnings, each with its text and the object or player slot it is about.
//!
//! - **Errors** are what the game would reject: the file set goes through the memory layer into the level loader, the
//!   rules and the start of a match as the test play starts it ([`Document::test_play`]); a failure there is one
//!   error with its cause. Besides, a player slot without start position and a slot taken by several players are
//!   errors. Errors block the test play, not saving.
//! - **Warnings** are what the game takes but silently leaves out or what breaks later: an object outside the map
//!   (`GameWorld_CreateObject` does not create it), a type the game does not create (no entry in `property.ini`), a
//!   deleted object whose script name a script of the level uses, an owner on a slot without player. And terrain that
//!   gets players or objects into trouble, which the original loads all the same: a start position under the water
//!   level or on a steep tile, an object under the water level whose type neither stands on the water nor swims, a
//!   building on a steep tile, an object more than 1000 units above or below the terrain.

mod groups;

use std::collections::BTreeSet;
use std::fmt;

use opennml_formats::abl::{self, catalog};
use opennml_rda::{GameVersion, Vfs};
use opennml_sim::rules::Rules;
use opennml_sim::setup::{AMBIENT, new_match};
use opennml_ui::own_texts;
use opennml_world::classes::{BaseModule, TypeClass};
use opennml_world::level::load_level;
use serde::Serialize;

use crate::command::{ObjectId, START_POSITION_GUID};
use crate::document::Document;
use crate::owner::SLOTS;
use crate::test_play::{TestPlayError, TestPlayKind};

pub use groups::{KindGroup, TypeGroup};

/// Language of the rules loaded for the check. It selects only the language file for the speech lengths of the
/// scripts; the language selection of the installation takes precedence, and a missing file only leaves the lengths
/// empty.
const RULES_LANGUAGE: &str = "DEU";

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// The level cannot be played: blocks the test play.
    Error,
    /// The level plays, but not as it looks in the editor.
    Warning,
}

/// What a finding is about. Each kind has one text ([`FindingKind::text_id`]); its placeholders are filled from
/// [`Finding::args`] in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    /// The level loader or the rules reject the file set. Args: the cause.
    LevelRejected,
    /// The start of a match rejects the level (setup of the test play, `new_match`). Args: the cause.
    MatchRejected,
    /// The level has no player (a new level starts so): nobody could play it. Args: none.
    NoPlayers,
    /// Several players have the same slot. Args: slot, number of players.
    DuplicateSlot,
    /// A player slot has no start position. Args: slot.
    NoStartPosition,
    /// The level plays as a map but has no start position: its players start only with their placed objects.
    /// Args: none.
    MapWithoutStartPositions,
    /// An object lies outside the map. Args: object id, type name.
    OutsideMap,
    /// The game does not create the type of an object. Args: object id, type name, type GUID.
    UnknownType,
    /// A script of the level uses the name of a deleted object. Args: the name.
    DeletedScriptName,
    /// An object belongs to a slot that has no player. Args: object id, type name, slot.
    OwnerWithoutPlayer,
    /// The terrain under a start position lies below the water level. Args: slot, depth (whole units, rounded up).
    StartPositionUnderWater,
    /// A start position lies on a steep tile (the classification of the walkability). Args: slot.
    StartPositionSteep,
    /// The terrain under an object lies below the water level (the game sets the object on it), and its type neither
    /// stands on the water nor swims. Args: object id, type name, depth (whole units, rounded up).
    ObjectUnderWater,
    /// A building lies on a steep tile. Args: object id, type name.
    BuildingOnSteepTile,
    /// An object lies more than 1000 units above or below the terrain: the game puts it at the water level when it
    /// loads the level. Args: object id, type name.
    FarFromTerrain,
}

impl FindingKind {
    /// Errors block the test play, warnings do not.
    pub fn severity(self) -> Severity {
        match self {
            Self::LevelRejected
            | Self::MatchRejected
            | Self::NoPlayers
            | Self::DuplicateSlot
            | Self::NoStartPosition => Severity::Error,
            Self::MapWithoutStartPositions
            | Self::OutsideMap
            | Self::UnknownType
            | Self::DeletedScriptName
            | Self::OwnerWithoutPlayer
            | Self::StartPositionUnderWater
            | Self::StartPositionSteep
            | Self::ObjectUnderWater
            | Self::BuildingOnSteepTile
            | Self::FarFromTerrain => Severity::Warning,
        }
    }

    /// ID of the text of the finding among the own texts of the editor (`crates/opennml-ui/texts/*.txt`).
    pub fn text_id(self) -> i32 {
        match self {
            Self::LevelRejected => 99_550,
            Self::MatchRejected => 99_551,
            Self::NoPlayers => 99_998,
            Self::DuplicateSlot => 99_552,
            Self::NoStartPosition => 99_553,
            Self::MapWithoutStartPositions => 99_558,
            Self::OutsideMap => 99_554,
            Self::UnknownType => 99_555,
            Self::DeletedScriptName => 99_556,
            Self::OwnerWithoutPlayer => 99_557,
            Self::StartPositionUnderWater => 100_000,
            Self::StartPositionSteep => 100_001,
            Self::ObjectUnderWater => 100_002,
            Self::BuildingOnSteepTile => 100_003,
            Self::FarFromTerrain => 100_004,
        }
    }

    /// ID of the name of the kind (the head of its group in the panel of the check) among the own texts of the
    /// editor.
    pub fn name_id(self) -> i32 {
        match self {
            Self::LevelRejected => 99_570,
            Self::MatchRejected => 99_571,
            Self::NoPlayers => 99_572,
            Self::DuplicateSlot => 99_573,
            Self::NoStartPosition => 99_574,
            Self::MapWithoutStartPositions => 99_575,
            Self::OutsideMap => 99_576,
            Self::UnknownType => 99_577,
            Self::DeletedScriptName => 99_578,
            Self::OwnerWithoutPlayer => 99_579,
            Self::StartPositionUnderWater => 99_580,
            Self::StartPositionSteep => 99_581,
            Self::BuildingOnSteepTile => 99_582,
            Self::FarFromTerrain => 99_583,
            Self::ObjectUnderWater => 99_584,
        }
    }

    /// Every kind, in the order the check lists them: the errors first, then the warnings from the level as a whole
    /// down to single objects, the objects under the water level last (on the original levels by far the most).
    pub const ALL: [Self; 15] = [
        Self::LevelRejected,
        Self::MatchRejected,
        Self::NoPlayers,
        Self::DuplicateSlot,
        Self::NoStartPosition,
        Self::MapWithoutStartPositions,
        Self::OutsideMap,
        Self::UnknownType,
        Self::DeletedScriptName,
        Self::OwnerWithoutPlayer,
        Self::StartPositionUnderWater,
        Self::StartPositionSteep,
        Self::BuildingOnSteepTile,
        Self::FarFromTerrain,
        Self::ObjectUnderWater,
    ];

    /// Position of the kind in [`FindingKind::ALL`].
    pub fn rank(self) -> usize {
        Self::ALL
            .iter()
            .position(|&kind| kind == self)
            .expect("every kind is in ALL")
    }
}

/// One finding of the check. Serialized as the editor's control channel gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub severity: Severity,
    pub kind: FindingKind,
    /// [`FindingKind::text_id`].
    pub text_id: i32,
    /// Values for the placeholders of the text, in order.
    pub args: Vec<String>,
    /// The object the finding is about.
    pub object: Option<ObjectId>,
    /// The player slot the finding is about.
    pub slot: Option<i32>,
}

impl Finding {
    fn new(kind: FindingKind, args: Vec<String>) -> Self {
        Self {
            severity: kind.severity(),
            kind,
            text_id: kind.text_id(),
            args,
            object: None,
            slot: None,
        }
    }

    fn object(mut self, id: ObjectId) -> Self {
        self.object = Some(id);
        self
    }

    fn slot(mut self, slot: i32) -> Self {
        self.slot = Some(slot);
        self
    }

    /// The text of the finding in the language of `version`, placeholders filled.
    pub fn message(&self, version: GameVersion) -> String {
        let args: Vec<&str> = self.args.iter().map(String::as_str).collect();
        match own_texts::text(self.text_id, version) {
            Some(text) => own_texts::fill(text, &args),
            None => format!("#{} {}", self.text_id, args.join(", ")),
        }
    }
}

impl fmt::Display for Finding {
    /// The English text.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message(GameVersion::English))
    }
}

impl Document {
    /// Checks the working state: the findings in the order of [`FindingKind::ALL`] (errors first), within a kind in
    /// slot or file order. `vfs` is the VFS the document was opened from; it stays unchanged.
    pub fn check(&self, vfs: &Vfs) -> Vec<Finding> {
        let mut findings = Vec::new();
        findings.extend(self.rejection(vfs));
        findings.extend(self.slot_findings());
        findings.extend(self.object_findings());
        findings.extend(self.terrain_findings());
        findings.extend(self.deleted_script_names());
        findings.sort_by_key(|f| f.kind.rank());
        findings
    }

    /// Can the working state be test played? Every start of a test play goes through here first: the errors of the
    /// check block it ([`TestPlayError::Blocked`]), its warnings do not.
    pub fn check_test_play(&self, vfs: &Vfs) -> Result<(), TestPlayError> {
        let errors: Vec<Finding> = self
            .check(vfs)
            .into_iter()
            .filter(|f| f.severity == Severity::Error)
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(TestPlayError::Blocked(errors))
        }
    }

    /// What the game rejects: the file set through the memory layer into the level loader and the rules, then the
    /// start of the match the test play would start (the first human player), as the game starts a match from a
    /// file. The first failure, with its cause.
    fn rejection(&self, vfs: &Vfs) -> Option<Finding> {
        let play = self.prepare_test_play(vfs, None);
        let fallback;
        let (load_vfs, path) = match &play {
            Ok(play) => (&play.vfs, play.level_path.clone()),
            Err(_) => {
                fallback = self.memory_vfs(vfs);
                (&fallback, self.lvl_path())
            }
        };
        let rejected = |cause: String| Some(Finding::new(FindingKind::LevelRejected, vec![cause]));
        let scene = match load_level(load_vfs, &path) {
            Ok(scene) => scene,
            Err(error) => return rejected(format!("{error:#}")),
        };
        let rules = match Rules::load(load_vfs, &scene, RULES_LANGUAGE) {
            Ok(rules) => rules,
            Err(error) => return rejected(format!("{error:#}")),
        };
        let match_rejected =
            |cause: String| Some(Finding::new(FindingKind::MatchRejected, vec![cause]));
        match play {
            Ok(play) => new_match(&rules, &play.setup(&rules))
                .err()
                .and_then(match_rejected),
            Err(TestPlayError::NoPlayers) => Some(Finding::new(FindingKind::NoPlayers, Vec::new())),
            Err(error) => match_rejected(error.to_string()),
        }
    }

    /// Slots taken by several players, and slots without start position (once per slot, ascending).
    ///
    /// A level with a start position uses them: every slot needs one. A level without any start position: a level
    /// that plays as a map ([`TestPlayKind::Map`], as the test play and the map list of the game treat it) gets one
    /// warning, its players start only with their placed objects (as in the original menu levels); a scenario needs
    /// none, it starts its players through placed objects and its script, as every campaign mission does (none of
    /// them has a start position).
    fn slot_findings(&self) -> Vec<Finding> {
        let players = self.players();
        let slots: BTreeSet<i32> = players.iter().map(|p| p.slot).collect();
        let any_start_position = self.objects().iter().any(|o| o.guid == START_POSITION_GUID);
        let map = self.test_play_kind() == TestPlayKind::Map;
        let mut findings = Vec::new();
        for &slot in &slots {
            let count = players.iter().filter(|p| p.slot == slot).count();
            if count > 1 {
                findings.push(
                    Finding::new(
                        FindingKind::DuplicateSlot,
                        vec![slot.to_string(), count.to_string()],
                    )
                    .slot(slot),
                );
            }
        }
        if map && !any_start_position && !slots.is_empty() {
            findings.push(Finding::new(
                FindingKind::MapWithoutStartPositions,
                Vec::new(),
            ));
        }
        for &slot in slots.iter().filter(|_| any_start_position) {
            if self.start_position(slot).is_none() {
                findings.push(
                    Finding::new(FindingKind::NoStartPosition, vec![slot.to_string()]).slot(slot),
                );
            }
        }
        findings
    }

    /// Per object in file order: outside the map (lower bound inclusive, upper bound exclusive, as
    /// `GameWorld_CreateObject` checks), of a type the game does not create (start positions and ambient effects
    /// are no game objects), owned by a slot without player.
    fn object_findings(&self) -> Vec<Finding> {
        let slots: BTreeSet<i32> = self.players().iter().map(|p| p.slot).collect();
        let (width, depth) = self.map_size();
        let mut outside = Vec::new();
        let mut unknown = Vec::new();
        let mut orphaned = Vec::new();
        for object in self.objects() {
            let id = object.id;
            let type_name = self.type_label(object.guid);
            let [x, _, z] = object.position;
            if x < 0.0 || x >= width || z < 0.0 || z >= depth {
                outside.push(
                    Finding::new(
                        FindingKind::OutsideMap,
                        vec![id.0.to_string(), type_name.clone()],
                    )
                    .object(id),
                );
            }
            let game_object = object.guid != START_POSITION_GUID && !AMBIENT.contains(&object.guid);
            if game_object && !self.creates(object.guid) {
                let args = vec![id.0.to_string(), type_name.clone(), object.guid.to_string()];
                unknown.push(Finding::new(FindingKind::UnknownType, args).object(id));
            }
            if let Some(slot) = object.owner.filter(|s| SLOTS.contains(s))
                && !slots.contains(&slot)
            {
                let args = vec![id.0.to_string(), type_name, slot.to_string()];
                orphaned.push(
                    Finding::new(FindingKind::OwnerWithoutPlayer, args)
                        .object(id)
                        .slot(slot),
                );
            }
        }
        outside.into_iter().chain(unknown).chain(orphaned).collect()
    }

    /// Terrain that gets players or objects into trouble, per object in file order: start positions under the water
    /// level or on a steep tile; objects the game creates (no start positions, no ambient effects, only inside the
    /// map) more than [`FAR_FROM_TERRAIN`] away from the terrain, else under the water level without belonging there
    /// ([`Document::belongs_under_water`]); buildings on a steep tile. "Steep" is the classification of the tiles the
    /// walkability shows ([`Document::steep_at`]). The terrain height is the one the game sets an object on when it
    /// creates it (`SnapHeightToTerrain`, re/object-lifecycle), whatever height the `.wld` gives.
    fn terrain_findings(&self) -> Vec<Finding> {
        let terrain = self.terrain();
        let water_level = terrain.params.water_level;
        let mut start_under_water = Vec::new();
        let mut start_steep = Vec::new();
        let mut under_water = Vec::new();
        let mut steep_buildings = Vec::new();
        let mut far = Vec::new();
        for object in self.objects() {
            let id = object.id;
            let [x, y, z] = object.position;
            if self.tile_at(x, z).is_none() {
                continue;
            }
            let ground = terrain.height_at(x, z);
            if object.guid == START_POSITION_GUID {
                let Some(slot) = object.owner else {
                    continue;
                };
                let finding = |kind, mut args: Vec<String>| {
                    args.insert(0, slot.to_string());
                    Finding::new(kind, args).object(id).slot(slot)
                };
                if ground < water_level {
                    let depth = depth(water_level, ground);
                    start_under_water.push(finding(FindingKind::StartPositionUnderWater, depth));
                }
                if self.steep_at(x, z) {
                    start_steep.push(finding(FindingKind::StartPositionSteep, Vec::new()));
                }
                continue;
            }
            if AMBIENT.contains(&object.guid) {
                continue;
            }
            let Some(class) = self.type_class(object.guid) else {
                continue;
            };
            let type_name = self.type_label(object.guid);
            let finding = |kind, more: Vec<String>| {
                let args = [id.0.to_string(), type_name.clone()]
                    .into_iter()
                    .chain(more);
                Finding::new(kind, args.collect()).object(id)
            };
            if (y - ground).abs() > FAR_FROM_TERRAIN {
                far.push(finding(FindingKind::FarFromTerrain, Vec::new()));
            } else if ground < water_level && !self.belongs_under_water(object.guid, &class) {
                let depth = depth(water_level, ground);
                under_water.push(finding(FindingKind::ObjectUnderWater, depth));
            }
            if class.base == Some(BaseModule::Building) && self.steep_at(x, z) {
                steep_buildings.push(finding(FindingKind::BuildingOnSteepTile, Vec::new()));
            }
        }
        start_under_water
            .into_iter()
            .chain(start_steep)
            .chain(under_water)
            .chain(steep_buildings)
            .chain(far)
            .collect()
    }

    /// Name of type `guid` in the findings: its name in the project file, else the GUID.
    fn type_label(&self, guid: u32) -> String {
        self.type_name(guid)
            .map_or_else(|| guid.to_string(), str::to_string)
    }

    /// May an object of type `guid` (class `class`) stand under the water level? Types standing on the water
    /// ([`Document::stands_on_water`]), types that swim (walk layer water or the swimming module: swimmers, sharks,
    /// canoes, ships), and nature. Nature is exempt on purpose: rocks, bushes and rushes under the water are
    /// decoration the game allows (it blocks the path grid only above the water level, re/pathfinding 1.4), and the
    /// original levels hold thousands of them.
    fn belongs_under_water(&self, guid: u32, class: &TypeClass) -> bool {
        self.stands_on_water(guid) || class.swims() || class.base == Some(BaseModule::Natur)
    }

    /// Names of objects deleted since the document was opened that the level script or a dialog script uses as an
    /// object or group name, in name order.
    fn deleted_script_names(&self) -> Vec<Finding> {
        let current = self.script_names();
        let used = self.names_used_by_scripts();
        self.opened_script_names()
            .iter()
            .filter(|name| !current.contains(*name))
            .filter(|name| used.contains(&abl::normalize_param(name)))
            .map(|name| Finding::new(FindingKind::DeletedScriptName, vec![name.clone()]))
            .collect()
    }

    /// The object and group names the scripts of the level use: every parameter of an action or condition that the
    /// catalog of the script commands marks as an object name, as the game reads it (normalized).
    fn names_used_by_scripts(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for bytes in self.scripts() {
            let Ok(script) = abl::parse(bytes).runtime() else {
                continue;
            };
            for block in &script.blocks {
                let conditions = block.conditions.iter().map(|c| {
                    let kinds = catalog::condition(c.number).map_or(&[][..], |s| s.params);
                    (kinds, &c.params)
                });
                let actions = block.actions.iter().map(|a| {
                    let kinds = catalog::action(a.number).map_or(&[][..], |s| s.params);
                    (kinds, &a.params)
                });
                for (kinds, params) in conditions.chain(actions) {
                    for (kind, param) in kinds.iter().zip(params) {
                        if *kind == catalog::ParamKind::Object {
                            names.insert(param.clone());
                        }
                    }
                }
            }
        }
        names
    }
}

impl fmt::Display for BlockedBy<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let messages: Vec<String> = self.0.iter().map(ToString::to_string).collect();
        write!(
            f,
            "the check of the level reports {} error(s): {}",
            self.0.len(),
            messages.join(" ")
        )
    }
}

/// The argument "depth" of a finding under the water level: the water level minus the terrain height, rounded up to
/// whole units, at least 1 (the terrain lies below the water level).
fn depth(water_level: f32, ground: f32) -> Vec<String> {
    let depth = (water_level - ground).ceil().max(1.0);
    vec![format!("{depth:.0}")]
}

/// Distance of an object from the terrain beyond which the game does not find the terrain under it and puts it at
/// the water level: `Terrain_GetHeightAt` casts its ray from `y + 1000` down to `y - 1000` (re/motion 6.4).
const FAR_FROM_TERRAIN: f32 = 1000.0;

/// Display of the errors that block a test play ([`TestPlayError::Blocked`]).
pub(crate) struct BlockedBy<'a>(pub &'a [Finding]);
