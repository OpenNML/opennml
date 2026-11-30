# Changelog

All notable changes to OpenNML, one section per release. The download is on the
[releases page](https://github.com/OpenNML/opennml/releases).

## v1.0.0-rc.1 - 2026-11-30

**Savegames:** Savegames of 0.9.0 do not load any more. From this version on, every version loads the savegames
of all earlier versions with the same major number (see
[Savegames](https://github.com/OpenNML/opennml/blob/main/docs/releasing.md#savegames)).

Release candidate for 1.0.0. If no problems turn up, 1.0.0 follows with the same code.

- New savegame format that later versions keep loading. A savegame loads in the German edition with the patch
  and in the Steam edition alike (#7).
- A savegame that does not load shows a message instead of going back to the menu without a word (#9).
- Before a network game starts, every player's game data is compared with the host's. If they differ, the lobby
  names the player and the files instead of failing while loading (#6).
- The game's own texts (network messages, the default player name) follow the language of the installation (#9).
- Keys follow the Windows keyboard layout: Y, Z and punctuation are right on layouts other than German (#10).
- The game window keeps the size from the settings, as in the original, so the fonts fit the window (#10).
- A minimized game no longer loses the connection while it searches for a network game or waits in a lobby (#10).
- In single player, alliance, tribute, signal and chat messages show up at once while the game is paused or the
  diplomacy dialog is open (#10).
- Headhunter messages are centered above the bottom of the screen, as in the original (#10).
- The counter-upgrade icon above buildings is at the right height (#10).
- The download contains this changelog as `CHANGELOG.txt`. Self-built versions show their commit in the version
  line (#11).

## v0.9.0 - 2026-11-18

Trial release to test the release process.
