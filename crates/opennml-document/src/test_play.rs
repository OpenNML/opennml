//! Test play of the working state: the file set goes into the memory layer of a copy of the VFS, under the path of
//! the level, and a match starts from there the same way as a match from a file (level loader, rules, setup, match).
//! The document stays as it is; ending the test play only drops the copy.
//!
//! A map plays in free play (game type 0) like a match from the map list, a scenario (a level script that decides
//! victory or defeat) plays like a campaign level with its level script. The player chooses a slot; the other slots
//! follow their type of the `.lvl`.

use opennml_formats::abl;
use opennml_rda::Vfs;
use opennml_sim::ki::KiSetup;
use opennml_sim::rules::Rules;
use opennml_sim::script::ScriptSetup;
use opennml_sim::setup::{LobbyEntry, MatchSetup, SlotKind, ki_kind_handicap};

use crate::check::Finding;
use crate::command::{Command, CommandError};
use crate::document::Document;

/// `PLAYER_TYPE` of a human player.
const HUMAN: u32 = 0;
/// `PLAYER_TYPE` of an AI opponent.
const AI: u32 = 1;
/// AI strength of the opponents of a map: the second AI kind of the menu (handicap 2).
const AI_KIND: u8 = 2;

/// How the level is played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TestPlayKind {
    /// No level script, or one that decides neither victory nor defeat: free play (game type 0) as from the map
    /// list, without the level script.
    Map,
    /// The level script decides victory or defeat (or does not parse): campaign play (game type -1) with the level
    /// script and the AI of the level.
    Scenario,
}

/// Why a test play cannot start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TestPlayError {
    #[error("the level has no players")]
    NoPlayers,
    #[error("slot {0} has no player")]
    NoPlayer(u8),
    #[error("the working state cannot be prepared for the test play: {0}")]
    Command(CommandError),
    /// The check of the level reports errors ([`Document::check`]); the findings are its errors.
    #[error("{}", crate::check::BlockedBy(.0))]
    Blocked(Vec<Finding>),
}

/// A test play ready to start: the VFS with the working state in its memory layer and how to set up the match.
#[derive(Debug, Clone)]
pub struct TestPlay {
    /// Copy of the editor's VFS with the file set in the memory layer, at the folder of [`Self::level_path`].
    pub vfs: Vfs,
    /// Path of the `.lvl` the match loads (the path of the document: light and weather of the level apply).
    pub level_path: String,
    /// The player's slot.
    pub slot: u8,
    pub kind: TestPlayKind,
}

impl Document {
    /// Prepares a test play of the working state with the player on `slot` (`None`: the first human player of the
    /// level, else the first player). A scenario plays the chosen slot as human (its `PLAYER_TYPE` in the copy);
    /// a map keeps its `.lvl`, there the lobby of the match makes the slot human ([`TestPlay::setup`]).
    ///
    /// The check of the level runs first ([`Document::check_test_play`]): its errors block the test play.
    pub fn test_play(&self, vfs: &Vfs, slot: Option<u8>) -> Result<TestPlay, TestPlayError> {
        self.check_test_play(vfs)?;
        self.prepare_test_play(vfs, slot)
    }

    /// [`Document::test_play`] without the check: the working state in the memory layer and the setup of the match,
    /// whatever the check reports (the check starts its match from here).
    pub fn prepare_test_play(
        &self,
        vfs: &Vfs,
        slot: Option<u8>,
    ) -> Result<TestPlay, TestPlayError> {
        let players = self.players();
        let slot = match slot {
            Some(slot) => slot,
            None => players
                .iter()
                .find(|p| p.kind == HUMAN)
                .or(players.first())
                .and_then(|p| u8::try_from(p.slot).ok())
                .ok_or(TestPlayError::NoPlayers)?,
        };
        let player = players
            .iter()
            .find(|p| p.slot == i32::from(slot))
            .ok_or(TestPlayError::NoPlayer(slot))?;
        let kind = self.test_play_kind();
        let mut copy;
        let mut level = self;
        if kind == TestPlayKind::Scenario && player.kind != HUMAN {
            copy = self.clone();
            copy.execute(Command::SetPlayer {
                slot: i32::from(slot),
                name: None,
                nation: None,
                kind: Some(HUMAN),
            })
            .map_err(TestPlayError::Command)?;
            level = &copy;
        }
        Ok(TestPlay {
            vfs: level.memory_vfs(vfs),
            level_path: self.lvl_path(),
            slot,
            kind,
        })
    }

    /// A scenario if the level script decides victory or defeat or does not parse; otherwise a map.
    pub(crate) fn test_play_kind(&self) -> TestPlayKind {
        let Some(script) = self.level_script() else {
            return TestPlayKind::Map;
        };
        match abl::parse(script).runtime() {
            Ok(file) if !file.decides_outcome() => TestPlayKind::Map,
            _ => TestPlayKind::Scenario,
        }
    }
}

impl TestPlay {
    /// Setup of the match on the rules loaded from [`Self::vfs`], with seed 0 like every match of the game.
    ///
    /// - Map: game type 0 as from the map list, the lobby in the order of the active slots with nation, own team and
    ///   color = slot. The player's slot is human, AI opponents of the level are computers of the second strength,
    ///   every other slot (human or passive in the level) is human without anyone playing it: its units stay as
    ///   placed. The level script does not run (as in a match from the map list).
    /// - Scenario: game type -1 as a campaign level: the slots as the `.lvl` gives them (the player's slot is human
    ///   in the copy), AI and level script on, difficulty 1.
    pub fn setup(&self, rules: &Rules) -> MatchSetup {
        match self.kind {
            TestPlayKind::Scenario => MatchSetup {
                ki: KiSetup {
                    enabled: true,
                    ..KiSetup::default()
                },
                script: ScriptSetup {
                    enabled: true,
                    ..ScriptSetup::default()
                },
                ..MatchSetup::default()
            },
            TestPlayKind::Map => {
                let mut slots: Vec<u8> = rules.level.players.iter().map(|p| p.slot).collect();
                slots.sort_unstable();
                slots.dedup();
                let lobby: Vec<LobbyEntry> = slots
                    .iter()
                    .filter_map(|&slot| rules.level.players.iter().find(|p| p.slot == slot))
                    .map(|p| {
                        let ai = p.slot != self.slot && u32::try_from(p.kind) == Ok(AI);
                        LobbyEntry {
                            kind: if ai { SlotKind::Ai } else { SlotKind::Human },
                            name: p.name.clone(),
                            nation: p.nation,
                            team: i32::from(p.slot),
                            color: i32::from(p.slot),
                            handicap: if ai {
                                ki_kind_handicap(AI_KIND).unwrap_or(0)
                            } else {
                                0
                            },
                        }
                    })
                    .collect();
                MatchSetup {
                    mode: 0,
                    ki: KiSetup {
                        enabled: lobby.iter().any(|e| e.kind == SlotKind::Ai),
                        ..KiSetup::default()
                    },
                    lobby,
                    ..MatchSetup::default()
                }
            }
        }
    }
}
