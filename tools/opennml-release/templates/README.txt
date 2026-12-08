OpenNML v{version}
==================

OpenNML is a faithful reimplementation of the real-time strategy game
"No Man's Land" (2003) in Rust. It is free software.

  Version:     OpenNML v{version}
  Commit:      {commit}
  Source code: https://github.com/OpenNML/opennml

What changed in each version: CHANGELOG.txt


Requirements
------------

- Your own original installation of "No Man's Land" (German or English
  edition). The reference is the German edition with the patch. OpenNML
  contains no game data; it reads the files from your installation.
- Windows 10 or 11, 64 bit.
- A graphics card with DirectX 12 or Vulkan support.


Starting
--------

1. Unpack the ZIP file to any folder.
2. Double-click {exe}.

OpenNML looks for the original installation on its own: next to the program,
in the Steam libraries, in the registry and in the usual program folders. If
it finds nothing, it asks for the folder of "No Man's Land" in a dialog. The
folder you choose is remembered.

For special cases you can name the folder yourself: start {exe} with
--game-dir "C:\Path\To\No Man's Land" (for example from a shortcut or from a
command prompt). The installation itself is never written to.


Windows SmartScreen
-------------------

The program is not signed. Windows SmartScreen may therefore show "Windows
protected your PC". Click "More info", then "Run anyway".

To check the download, compare the SHA-256 checksum of the downloaded ZIP
file with the .sha256 file next to it in the release. In PowerShell:

  Get-FileHash .\<name of the ZIP file> -Algorithm SHA256

The checksum it prints must match the one in the .sha256 file.


Firewall (network play)
-----------------------

For games on a local network Windows may ask whether to allow {exe}. The
program uses TCP port 2302 and UDP port 2303.


Where OpenNML stores its files
------------------------------

Settings, profiles, savegames, own levels and the log file are stored in

  %LOCALAPPDATA%\OpenNML\

The log file is logs\OpenNML.log in that folder (the previous run is kept as
logs\OpenNML.1.log). If the program reports an error or something does not
work, please attach the log file to your report.


Savegames
---------

From version 1.0.0 on, OpenNML keeps your savegames loadable:

- Every version loads the savegames of all earlier versions with the same
  major version number: a savegame from 1.0.0 loads in 1.1.0 and in 1.4.2.
  When you save again, the file is written in the format of the version you
  play.
- This starts with 1.0.0-rc.1. Savegames of 0.9.0 do not load; the game says
  that the saved game is from another version or in another format.
- An older version cannot load a savegame from a newer version.


Level editor (preview)
----------------------

opennml-editor.exe is the level editor of OpenNML. It is a preview: it is not
finished yet, and it may change in later versions.

What it is for: you open a level of the original game, a multiplayer map or a
campaign mission, as a template and save your changes as an own level. You
place, move, rotate and delete objects, set the start positions and edit the
players and their starting resources. The editor finds the original
installation like {exe}, but it does not ask for the folder; if it does not
find it, start {exe} once first.

Own levels: the editor saves each own level in a folder of its own,

  %LOCALAPPDATA%\OpenNML\levels\<name>\

The name may contain the letters A-Z, digits, - and _. An original level is
never overwritten: when you save it for the first time, you give it a new
name. Own levels without a script that decides victory or defeat appear in
{exe} in the map list for skirmish and multiplayer, marked as own level. For
a network game every player needs the level under the same name in this
folder.

Test play: the menu Test play (or F5) plays the level as it is in the editor,
without saving first. The game runs inside the editor window with the
original interface of the game. You choose the player slot you play; the
other slots play according to their type (AI or passive). A map plays like a
match from the map list, a mission runs its level script. During test play
you can pause, change the speed, turn off the fog of war and switch to
another slot. Ending the test play returns to the editor, and the level stays
as it was. Test play does not start while the check of the level reports
errors.

Check: F7 (also in the menu Test play) checks the level and lists errors and
warnings; a click on a finding shows the object or the player slot. Errors
are what the game would reject, for example a player slot without start
position; they block the test play, but not saving. Warnings mark what the
game leaves out, for example an object outside the map.


Removing
--------

Delete the folder you unpacked the ZIP file to, and the folder
%LOCALAPPDATA%\OpenNML\ if you do not need your settings, savegames and own
levels any more. The original installation is not touched.


Legal note
----------

OpenNML is not an official product. "No Man's Land" is a game by Related
Designs, published by CDV Software; the names and trademarks belong to their
owners. This project is not affiliated with the rights holders.

You need your own original installation to play. OpenNML contains no game
files, graphics, sounds or texts of the original.

OpenNML is licensed under the GNU General Public License, version 3 or later;
see LICENSE.txt. The video decoder is under the LGPL 2.1 or later, the
documentation and artwork under CC BY-SA 4.0, and the third-party libraries
under their own licenses. All license texts and the list of third-party
libraries are in the folder licenses\ (see licenses\THIRD-PARTY.txt).


Source code
-----------

The source code of this version is available at
https://github.com/OpenNML/opennml, and as the archive "Source code" attached
to this release (GPL-3.0 section 6).
