//! Lossless file model of the `.lvl` for the editor: [`LvlFile::to_bytes`] returns the input byte for byte
//! (cp1252, line endings, white space, order, unknown keys and blocks). It reads everything the file holds,
//! including what the run-time view skips (`LEVELFILE`, `PLAYER_LINETOOL`, `CONFIG_LABEL`, `[NEUTRAL]`,
//! `[CONFIGDATA]`, `[UPGRADES]`, `[PATTERNS]`), and edits players, starting resources and level defaults so that
//! only the affected lines change and changed values keep the notation of their surroundings.

use super::{LevelFile, Player, level_from_nodes};
use crate::FormatError;
use crate::error::syntax;
use crate::lines::{Element, Line, Quote, TextDoc, format_value, with_value};

/// Which `[RESOURCES]` block an edit addresses.
#[derive(Debug, Clone, Copy)]
enum Section {
    Level,
    Player(usize),
}

/// An `.lvl` file; see the module documentation.
#[derive(Debug, Clone, PartialEq)]
pub struct LvlFile {
    doc: TextDoc,
}

/// A `CONFIG_GUID` block: property GUID (`data/config/*.cfg`) and the lines inside as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigEntry {
    pub guid: i32,
    /// `CONFIG_LABEL` (only for the editor of the original).
    pub label: Option<String>,
    /// `CONFIG_ENABLE`: `TRUE` or not.
    pub enabled: Option<bool>,
    /// `CONFIG_VALUE` as text (number or dropdown entry).
    pub value: Option<String>,
}

/// An `OBJECT_GUID`, `UPGRADE_GUID` or `PATTERN_GUID` block with its property values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigObject {
    pub guid: i32,
    pub entries: Vec<ConfigEntry>,
}

/// The sections `[CONFIGDATA]`, `[UPGRADES]` and `[PATTERNS]` of a player or of `[NEUTRAL]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigSections {
    pub objects: Vec<ConfigObject>,
    pub upgrades: Vec<ConfigObject>,
    pub patterns: Vec<ConfigObject>,
}

/// Values of a player added with [`LvlFile::add_player`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPlayer {
    /// `PLAYER_NAME`.
    pub name: String,
    /// `PLAYER_PLAYER`: `WID`, `PRI`, `SPA`, `SID`, `ENG`, `PAT`.
    pub nation: String,
    /// `PLAYER_TYPE`: 0 human, 1 AI, 2 passive.
    pub kind: u32,
    /// `PLAYER_COLOR`: player slot 0-7.
    pub slot: i32,
}

/// A `[PLAYER]` block.
#[derive(Debug, Clone, PartialEq)]
pub struct LvlPlayer {
    /// What the run-time view reads (name, nation, type, slot).
    pub player: Player,
    /// `PLAYER_LINETOOL` as stored (skipped by the game).
    pub linetool: Vec<String>,
    /// `[RESOURCES]`: starting resources of this player (`CONFIG_GUID` 0 wood, 1 food, 2 gold).
    pub resources: Vec<ConfigEntry>,
    pub config: ConfigSections,
}

/// Reads an `.lvl` losslessly. Fails on a broken brace structure and on lines that hold more than one statement
/// or a brace next to a statement.
pub fn parse_lvl(bytes: &[u8]) -> Result<LvlFile, FormatError> {
    Ok(LvlFile {
        doc: TextDoc::parse(bytes)?,
    })
}

impl LvlFile {
    /// A level file without players, as for a new level: `LEVELFILE V1.08e`, `PROJECT_FILE`, the level
    /// `[RESOURCES]` with `resources` (each line of an entry only if given) and an empty `[CONFIGDATA]` in
    /// `[NEUTRAL]` (the neutral types keep the defaults of `default.dat`). CRLF and tabs as in the original files.
    /// An error if a text cannot be written into the file.
    pub fn new(project_file: &str, resources: &[ConfigEntry]) -> Result<LvlFile, FormatError> {
        let mut lines = vec![
            "LEVELFILE V1.08e".to_string(),
            String::new(),
            format!("PROJECT_FILE {}", format_value(project_file, Quote::Str)?),
            String::new(),
            "[RESOURCES]".into(),
            "{".into(),
        ];
        for entry in resources {
            lines.push(format!("\tCONFIG_GUID {}", entry.guid));
            lines.push("\t{".into());
            if let Some(label) = &entry.label {
                lines.push(format!(
                    "\t\tCONFIG_LABEL\t{}",
                    format_value(label, Quote::Str)?
                ));
            }
            if let Some(enabled) = entry.enabled {
                let enabled = if enabled { "TRUE" } else { "FALSE" };
                lines.push(format!("\t\tCONFIG_ENABLE\t{enabled}"));
            }
            if let Some(value) = &entry.value {
                lines.push(format!(
                    "\t\tCONFIG_VALUE\t{}",
                    format_value(value, Quote::Str)?
                ));
            }
            lines.push("\t}".into());
        }
        lines.extend(["}", "", "[NEUTRAL]", "{", "[CONFIGDATA]", "{", "}", "}"].map(String::from));
        let mut text = lines.join("\r\n");
        text.push_str("\r\n");
        parse_lvl(&crate::text::encode_cp1252(&text))
    }

    /// Writes the file; byte-identical to the input of [`parse_lvl`] if nothing was changed.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.doc.to_bytes()
    }

    /// The run-time view ([`super::parse_level`]) derived from the model.
    pub fn runtime(&self) -> Result<LevelFile, FormatError> {
        level_from_nodes(&self.doc.nodes())
    }

    /// `LEVELFILE` version (e.g. `V1.08e`; not read by the game).
    pub fn version(&self) -> Option<&str> {
        self.root("LEVELFILE").and_then(Element::arg_str)
    }

    /// `PROJECT_FILE` as stored.
    pub fn project_file(&self) -> Option<&str> {
        self.root("PROJECT_FILE").and_then(Element::arg_str)
    }

    /// The level `[RESOURCES]`: default starting resources and season/time of day (`CONFIG_GUID` 40).
    pub fn level_resources(&self) -> Result<Vec<ConfigEntry>, FormatError> {
        self.root("[RESOURCES]")
            .map_or(Ok(Vec::new()), config_entries)
    }

    /// `[NEUTRAL]`: configuration of the neutral object types.
    pub fn neutral(&self) -> Result<ConfigSections, FormatError> {
        self.root("[NEUTRAL]")
            .map_or(Ok(ConfigSections::default()), config_sections)
    }

    /// The `[PLAYER]` blocks in file order.
    pub fn players(&self) -> Result<Vec<LvlPlayer>, FormatError> {
        let runtime = self.runtime()?;
        runtime
            .players
            .into_iter()
            .zip(self.player_elements())
            .map(|(player, e)| {
                Ok(LvlPlayer {
                    player,
                    linetool: e
                        .child("PLAYER_LINETOOL")
                        .map(|l| l.args.iter().map(|a| a.as_str().to_string()).collect())
                        .unwrap_or_default(),
                    resources: e
                        .child("[RESOURCES]")
                        .map_or(Ok(Vec::new()), config_entries)?,
                    config: config_sections(e)?,
                })
            })
            .collect()
    }

    /// Sets the starting resource `guid` (0 wood, 1 food, 2 gold) of player `player` (index in file order) to
    /// `value`. Only the `CONFIG_VALUE` line changes; a missing entry is inserted in GUID order in the layout of its
    /// neighbours.
    pub fn set_player_resource(
        &mut self,
        player: usize,
        guid: i32,
        value: &str,
    ) -> Result<(), FormatError> {
        self.set_config_value(Section::Player(player), guid, value)
    }

    /// Sets a level default (`[RESOURCES]` of the level: 0 wood, 1 food, 2 gold, 40 season/time of day) like
    /// [`LvlFile::set_player_resource`].
    pub fn set_level_resource(&mut self, guid: i32, value: &str) -> Result<(), FormatError> {
        self.set_config_value(Section::Level, guid, value)
    }

    /// Sets `PLAYER_NAME` (text or a text ID with comment, e.g. `29081 RED`) of player `player` (index in file
    /// order).
    pub fn set_player_name(&mut self, player: usize, name: &str) -> Result<(), FormatError> {
        self.set_player_key(player, "PLAYER_NAME", name, Quote::Str)
    }

    /// Sets the nation (`PLAYER_PLAYER`: `WID`, `PRI`, `SPA`, `SID`, `ENG`, `PAT`).
    pub fn set_player_nation(&mut self, player: usize, nation: &str) -> Result<(), FormatError> {
        self.set_player_key(player, "PLAYER_PLAYER", nation, Quote::Str)
    }

    /// Sets `PLAYER_TYPE` (0 human, 1 AI, 2 passive).
    pub fn set_player_kind(&mut self, player: usize, kind: u32) -> Result<(), FormatError> {
        self.set_player_key(player, "PLAYER_TYPE", &kind.to_string(), Quote::Word)
    }

    /// Sets `PLAYER_COLOR`, the player slot.
    pub fn set_player_slot(&mut self, player: usize, slot: i32) -> Result<(), FormatError> {
        self.set_player_key(player, "PLAYER_COLOR", &slot.to_string(), Quote::Word)
    }

    /// Appends a player after the last `[PLAYER]` block and returns its index. The block is a copy of the last
    /// player of the same nation (or else of the last player) with the new name, nation, type and slot, so
    /// `PLAYER_LINETOOL`, starting resources, `[CONFIGDATA]`, `[UPGRADES]` and `[PATTERNS]` come from a player of
    /// the level. Without any player it gets the layout of the original files: starting resources copied from the
    /// level `[RESOURCES]`, empty configuration sections.
    pub fn add_player(&mut self, new: &NewPlayer) -> Result<usize, FormatError> {
        let mut next = self.clone();
        let index = next.append_player(new)?;
        *self = next;
        Ok(index)
    }

    fn append_player(&mut self, new: &NewPlayer) -> Result<usize, FormatError> {
        let players = self.runtime()?.players;
        let elements: Vec<&Element> = self.player_elements().collect();
        let template = players
            .iter()
            .zip(&elements)
            .rev()
            .find(|(p, _)| p.nation == new.nation)
            .or_else(|| players.iter().zip(&elements).next_back())
            .map(|(_, e)| e.span());
        let at = elements
            .last()
            .copied()
            .or(self.doc.roots().last())
            .map_or(self.doc.lines().len(), |e| e.span().end);
        let index = elements.len();
        let lines = match template {
            Some(span) => self.doc.copy_lines(span),
            None => self.player_skeleton(),
        };
        self.doc.insert_lines(at, lines)?;
        self.set_player_name(index, &new.name)?;
        self.set_player_nation(index, &new.nation)?;
        self.set_player_kind(index, new.kind)?;
        self.set_player_slot(index, new.slot)?;
        Ok(index)
    }

    /// A `[PLAYER]` block in the layout of the original files with placeholder values.
    fn player_skeleton(&self) -> Vec<Line> {
        let head = [
            "[PLAYER]",
            "{",
            "\tPLAYER_NAME \"\"",
            "\tPLAYER_PLAYER \"\"",
            "\tPLAYER_TYPE 0",
            "\tPLAYER_COLOR 0",
            "\tPLAYER_LINETOOL 0 128 128 0",
            "[RESOURCES]",
            "{",
        ];
        let tail = [
            "}",
            "[CONFIGDATA]",
            "{",
            "}",
            "[UPGRADES]",
            "{",
            "}",
            "[PATTERNS]",
            "{",
            "}",
            "}",
        ];
        let line = |t: &&str| self.doc.new_line(t.to_string());
        let mut lines: Vec<Line> = head.iter().map(line).collect();
        if let Some(block) = self.root("[RESOURCES]").and_then(|e| e.block.as_ref()) {
            lines.extend(self.doc.copy_lines(block.open + 1..block.close));
        }
        lines.extend(tail.iter().map(line));
        lines
    }

    /// Removes the `[PLAYER]` block of player `player` (index in file order).
    pub fn remove_player(&mut self, player: usize) -> Result<(), FormatError> {
        let span = self.player_element(player)?.span();
        self.doc.remove_lines(span)
    }

    fn set_player_key(
        &mut self,
        player: usize,
        key: &str,
        value: &str,
        quote: Quote,
    ) -> Result<(), FormatError> {
        let e = self.player_element(player)?;
        let line = e
            .child(key)
            .ok_or_else(|| syntax(e.line + 1, &format!("[PLAYER]: {key} missing")))?
            .line;
        self.doc.set_value(line, value, quote)
    }

    fn resources_section(&self, section: Section) -> Result<&Element, FormatError> {
        let found = match section {
            Section::Level => self.root("[RESOURCES]"),
            Section::Player(i) => self.player_element(i)?.child("[RESOURCES]"),
        };
        found
            .filter(|e| e.block.is_some())
            .ok_or_else(|| FormatError::Invalid("[RESOURCES] block missing".into()))
    }

    fn player_element(&self, player: usize) -> Result<&Element, FormatError> {
        self.player_elements()
            .nth(player)
            .ok_or_else(|| FormatError::Invalid(format!("player {player} does not exist")))
    }

    fn set_config_value(
        &mut self,
        section: Section,
        guid: i32,
        value: &str,
    ) -> Result<(), FormatError> {
        let label = self
            .level_resources()?
            .into_iter()
            .find(|e| e.guid == guid)
            .and_then(|e| e.label);
        let sec = self.resources_section(section)?;
        let block = sec.block.as_ref().unwrap();
        let entries: Vec<(&Element, i32)> = sec
            .children_named("CONFIG_GUID")
            .map(|e| Ok((e, guid_of(e)?)))
            .collect::<Result<_, FormatError>>()?;
        if let Some((entry, _)) = entries.iter().find(|(_, g)| *g == guid) {
            if let Some(line) = entry.child("CONFIG_VALUE").map(|v| v.line) {
                return self.doc.set_value(line, value, Quote::Str);
            }
            // Entry without value line: append one below its last line.
            let Some(inner) = entry.block.as_ref() else {
                return Err(syntax(entry.line + 1, "CONFIG_GUID without block"));
            };
            let indent = match inner.children.first() {
                Some(c) => self.doc.indent(c.line).to_string(),
                None => format!("{}\t", self.doc.indent(inner.open)),
            };
            let line = self.doc.new_line(format!(
                "{indent}CONFIG_VALUE\t{}",
                format_value(value, Quote::Str)?
            ));
            return self.doc.insert_lines(inner.close, vec![line]);
        }
        let at = entries
            .iter()
            .find(|(_, g)| *g > guid)
            .map_or(block.close, |(e, _)| e.line);
        let lines = match entries.first() {
            Some((neighbour, _)) => self.entry_like(neighbour, guid, label, value)?,
            None => {
                // Empty section: the layout of the original files.
                let indent = format!("{}\t", self.doc.indent(block.open));
                let mut texts = vec![format!("{indent}CONFIG_GUID {guid}"), format!("{indent}{{")];
                if let Some(label) = label {
                    let label = format_value(&label, Quote::Str)?;
                    texts.push(format!("{indent}\tCONFIG_LABEL\t{label}"));
                }
                texts.push(format!("{indent}\tCONFIG_ENABLE\tTRUE"));
                let value = format_value(value, Quote::Str)?;
                texts.push(format!("{indent}\tCONFIG_VALUE\t{value}"));
                texts.push(format!("{indent}}}"));
                texts.into_iter().map(|t| self.doc.new_line(t)).collect()
            }
        };
        self.doc.insert_lines(at, lines)
    }

    /// Lines of a new `CONFIG_GUID` block in the layout of `neighbour`: its GUID line, braces and the lines
    /// `CONFIG_LABEL` (only with a label), `CONFIG_ENABLE TRUE` and `CONFIG_VALUE`.
    fn entry_like(
        &self,
        neighbour: &Element,
        guid: i32,
        label: Option<String>,
        value: &str,
    ) -> Result<Vec<Line>, FormatError> {
        let Some(block) = neighbour.block.as_ref() else {
            return Err(syntax(neighbour.line + 1, "CONFIG_GUID without block"));
        };
        let lines = self.doc.lines();
        let inner_indent = match block.children.first() {
            Some(c) => self.doc.indent(c.line).to_string(),
            None => format!("{}\t", self.doc.indent(block.open)),
        };
        // The neighbour's line with this key and the new value, or a new line in the layout of the original files.
        let keyed = |key: &str, value: &str, quote: Quote| -> Result<Line, FormatError> {
            Ok(match neighbour.child(key) {
                Some(e) => Line {
                    text: with_value(&lines[e.line].text, value, quote)?,
                    end: lines[e.line].end,
                },
                None => self.doc.new_line(format!(
                    "{inner_indent}{key}\t{}",
                    format_value(value, quote)?
                )),
            })
        };
        let mut out = vec![
            Line {
                text: with_value(&lines[neighbour.line].text, &guid.to_string(), Quote::Word)?,
                end: lines[neighbour.line].end,
            },
            lines[block.open].clone(),
        ];
        if let Some(label) = label {
            out.push(keyed("CONFIG_LABEL", &label, Quote::Str)?);
        }
        out.push(keyed("CONFIG_ENABLE", "TRUE", Quote::Word)?);
        out.push(keyed("CONFIG_VALUE", value, Quote::Str)?);
        out.push(lines[block.close].clone());
        Ok(out)
    }

    fn root(&self, key: &str) -> Option<&Element> {
        self.doc
            .roots()
            .iter()
            .find(|e| e.name().eq_ignore_ascii_case(key))
    }

    fn player_elements(&self) -> impl Iterator<Item = &Element> {
        self.doc
            .roots()
            .iter()
            .filter(|e| e.name().eq_ignore_ascii_case("[PLAYER]"))
    }
}

/// GUID argument of a `*_GUID n` statement.
fn guid_of(e: &Element) -> Result<i32, FormatError> {
    e.arg_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| syntax(e.line + 1, &format!("{}: GUID missing", e.name())))
}

/// The `CONFIG_GUID` blocks of a section.
fn config_entries(section: &Element) -> Result<Vec<ConfigEntry>, FormatError> {
    section
        .children_named("CONFIG_GUID")
        .map(|e| {
            let text = |key| e.child(key).and_then(Element::arg_str).map(str::to_string);
            Ok(ConfigEntry {
                guid: guid_of(e)?,
                label: text("CONFIG_LABEL"),
                enabled: text("CONFIG_ENABLE").map(|v| v == "TRUE"),
                value: text("CONFIG_VALUE"),
            })
        })
        .collect()
}

/// `[CONFIGDATA]`, `[UPGRADES]` and `[PATTERNS]` below `parent` (all blocks of each, in order).
fn config_sections(parent: &Element) -> Result<ConfigSections, FormatError> {
    let objects = |section: &str| -> Result<Vec<ConfigObject>, FormatError> {
        let mut out = Vec::new();
        for s in parent.children_named(section) {
            for e in s.children() {
                out.push(ConfigObject {
                    guid: guid_of(e)?,
                    entries: config_entries(e)?,
                });
            }
        }
        Ok(out)
    };
    Ok(ConfigSections {
        objects: objects("[CONFIGDATA]")?,
        upgrades: objects("[UPGRADES]")?,
        patterns: objects("[PATTERNS]")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lvl::parse_level;
    use crate::text::decode_cp1252;

    /// A level in the layout of the shipped files (CRLF, tabs), shortened.
    const LVL: &str = "LEVELFILE V1.08e\r\n\r\nPROJECT_FILE \"Data\\Projects\\nml-wiese.prj\"\r\n\r\n[RESOURCES]\r\n{\r\n\tCONFIG_GUID 0\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Holz\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"1000\"\r\n\t}\r\n\tCONFIG_GUID 2\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Gold\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"1000\"\r\n\t}\r\n\tCONFIG_GUID 40\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Jahres-/ Tageszeit\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"Sommer Tag\"\r\n\t}\r\n}\r\n\r\n[NEUTRAL]\r\n{\r\n[CONFIGDATA]\r\n{\r\n\tOBJECT_GUID 4300\r\n\t{\r\n\t}\r\n}\r\n}\r\n[PLAYER]\r\n{\r\n\tPLAYER_NAME \"29081 RED\"\r\n\tPLAYER_PLAYER \"ENG\"\r\n\tPLAYER_TYPE 0\r\n\tPLAYER_COLOR 3\r\n\tPLAYER_LINETOOL 0 128 128 0\r\n[RESOURCES]\r\n{\r\n\tCONFIG_GUID 0\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Holz\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"1000\"\r\n\t}\r\n\tCONFIG_GUID 2\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Gold\"\r\n\t\tCONFIG_ENABLE\tFALSE\r\n\t\tCONFIG_VALUE\t\"500\"\r\n\t}\r\n}\r\n[CONFIGDATA]\r\n{\r\n\tOBJECT_GUID 2007\r\n\t{\r\n\t\tCONFIG_GUID 14\r\n\t\t{\r\n\t\t\tCONFIG_LABEL\t\"Trefferpunkte\"\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"200\"\r\n\t\t}\r\n\t}\r\n}\r\n[UPGRADES]\r\n{\r\n\tUPGRADE_GUID 456\r\n\t{\r\n\t}\r\n}\r\n[PATTERNS]\r\n{\r\n}\r\n}\r\n[PLAYER]\r\n{\r\n\tPLAYER_NAME \"Dummy\"\r\n\tPLAYER_PLAYER \"WID\"\r\n\tPLAYER_TYPE 2\r\n\tPLAYER_COLOR 0\r\n\tPLAYER_LINETOOL -1 -1 -1 -1\r\n[RESOURCES]\r\n{\r\n}\r\n[CONFIGDATA]\r\n{\r\n}\r\n[UPGRADES]\r\n{\r\n}\r\n[PATTERNS]\r\n{\r\n}\r\n}\r\n";

    #[test]
    fn unchanged_file_is_written_byte_for_byte() {
        let mut odd = LVL.replacen("\r\n", "\n", 3).into_bytes();
        // cp1252 umlaut, trailing white space, a comment and no final line ending.
        odd.extend_from_slice(b"// Kommentar \xE4  \r\nUNKNOWN_KEY  \"x\"\t\n[EXTRA]\n{\n\tA 1\n}");
        for bytes in [LVL.as_bytes(), &odd] {
            assert_eq!(parse_lvl(bytes).unwrap().to_bytes(), bytes);
        }
    }

    #[test]
    fn run_time_view_from_the_model_equals_parse_level() {
        let file = parse_lvl(LVL.as_bytes()).unwrap();
        let runtime = file.runtime().unwrap();
        assert_eq!(
            runtime,
            parse_level(&decode_cp1252(LVL.as_bytes())).unwrap()
        );
        assert_eq!(runtime.players.len(), 2);
        assert_eq!(runtime.players[0].color, 3);
    }

    #[test]
    fn a_new_level_file_has_the_layout_of_the_original_files_and_takes_players() {
        let entry = |guid: i32, label: &str, value: &str| ConfigEntry {
            guid,
            label: Some(label.into()),
            enabled: Some(true),
            value: Some(value.into()),
        };
        let resources = [
            entry(0, "Holz", "1000"),
            entry(2, "Gold", "1000"),
            entry(40, "Jahres-/ Tageszeit", "Sommer Tag"),
        ];

        let mut file = LvlFile::new("Data\\Projects\\nml-wiese.prj", &resources).unwrap();

        // The head of `LVL` up to its players, with an empty `[CONFIGDATA]` for the neutral types.
        let head = &LVL[..LVL.find("[NEUTRAL]").unwrap()];
        let expected = format!("{head}[NEUTRAL]\r\n{{\r\n[CONFIGDATA]\r\n{{\r\n}}\r\n}}\r\n");
        assert_eq!(decode_cp1252(&file.to_bytes()), expected);
        assert_eq!(file.level_resources().unwrap(), resources);
        assert_eq!(file.neutral().unwrap(), ConfigSections::default());
        assert!(file.runtime().unwrap().players.is_empty());
        let index = file
            .add_player(&NewPlayer {
                name: "Player 1".into(),
                nation: "SPA".into(),
                kind: 0,
                slot: 0,
            })
            .unwrap();
        assert_eq!(index, 0);
        assert_eq!(file.players().unwrap()[0].resources, resources);
        assert!(
            LvlFile::new("Data\\Projects\\nml-wiese.prj", &[entry(0, "\"", "1")]).is_err(),
            "a label the file cannot hold"
        );
    }

    #[test]
    fn model_reads_what_the_run_time_view_skips() {
        let file = parse_lvl(LVL.as_bytes()).unwrap();
        let entry = |guid, label: &str, enabled, value: &str| ConfigEntry {
            guid,
            label: Some(label.into()),
            enabled: Some(enabled),
            value: Some(value.into()),
        };
        assert_eq!(file.version(), Some("V1.08e"));
        assert_eq!(file.project_file(), Some(r"Data\Projects\nml-wiese.prj"));
        assert_eq!(
            file.level_resources().unwrap(),
            [
                entry(0, "Holz", true, "1000"),
                entry(2, "Gold", true, "1000"),
                entry(40, "Jahres-/ Tageszeit", true, "Sommer Tag"),
            ]
        );
        assert_eq!(
            file.neutral().unwrap(),
            ConfigSections {
                objects: vec![ConfigObject {
                    guid: 4300,
                    entries: vec![],
                }],
                ..ConfigSections::default()
            }
        );
        let players = file.players().unwrap();
        assert_eq!(players.len(), 2);
        let red = &players[0];
        assert_eq!(
            (red.player.name.as_str(), red.player.nation.as_str()),
            ("29081 RED", "ENG")
        );
        assert_eq!((red.player.kind, red.player.color), (0, 3));
        assert_eq!(red.linetool, ["0", "128", "128", "0"]);
        assert_eq!(
            red.resources,
            [
                entry(0, "Holz", true, "1000"),
                entry(2, "Gold", false, "500")
            ]
        );
        assert_eq!(
            red.config,
            ConfigSections {
                objects: vec![ConfigObject {
                    guid: 2007,
                    entries: vec![entry(14, "Trefferpunkte", true, "200")],
                }],
                upgrades: vec![ConfigObject {
                    guid: 456,
                    entries: vec![],
                }],
                patterns: vec![],
            }
        );
        assert_eq!(players[1].linetool, ["-1", "-1", "-1", "-1"]);
        assert!(players[1].resources.is_empty());
    }

    /// Lines that differ between `old` and `new`: (removed, inserted) between the common start and end.
    fn diff<'a>(old: &'a str, new: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
        let old: Vec<&str> = old.split_inclusive('\n').collect();
        let new: Vec<&str> = new.split_inclusive('\n').collect();
        let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let end = old[start..]
            .iter()
            .rev()
            .zip(new[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        (
            old[start..old.len() - end].to_vec(),
            new[start..new.len() - end].to_vec(),
        )
    }

    fn text(file: &LvlFile) -> String {
        decode_cp1252(&file.to_bytes())
    }

    fn setup(text: &str) -> crate::config::LevelSetup {
        let nations = crate::config::parse_dropdowns(
            "VALUEGUID 0\nDROPDOWN 0 WID\nDROPDOWN 1 PRI\nDROPDOWN 2 SPA\nDROPDOWN 3 SID\nDROPDOWN 4 ENG\nDROPDOWN 5 PAT\n",
        );
        crate::config::parse_level_setup(text, &Default::default(), &nations).unwrap()
    }

    #[test]
    fn changed_start_resource_changes_only_its_value_line() {
        let mut file = parse_lvl(LVL.as_bytes()).unwrap();
        file.set_player_resource(0, 2, "2500").unwrap();
        let new = text(&file);
        assert_eq!(
            diff(LVL, &new),
            (
                vec!["\t\tCONFIG_VALUE\t\"500\"\r\n"],
                vec!["\t\tCONFIG_VALUE\t\"2500\"\r\n"]
            )
        );
        // The column-based reader of the game sees the new gold (resource index 0) last.
        assert_eq!(setup(&new).players[0].resources.last(), Some(&(0, 2500)));
    }

    #[test]
    fn missing_resource_entry_is_inserted_in_the_notation_of_its_neighbours() {
        let mut file = parse_lvl(LVL.as_bytes()).unwrap();
        // Food (1) between wood (0) and gold (2), copied from the layout of the wood entry.
        file.set_player_resource(0, 1, "300").unwrap();
        let new = text(&file);
        assert_eq!(
            diff(LVL, &new),
            (
                vec![],
                vec![
                    "\tCONFIG_GUID 1\r\n",
                    "\t{\r\n",
                    "\t\tCONFIG_ENABLE\tTRUE\r\n",
                    "\t\tCONFIG_VALUE\t\"300\"\r\n",
                    "\t}\r\n",
                ]
            )
        );
        // Empty block: the layout of the original files, label from the level defaults.
        file.set_player_resource(1, 2, "50").unwrap();
        let newer = text(&file);
        assert_eq!(
            diff(&new, &newer).1,
            [
                "\tCONFIG_GUID 2\r\n",
                "\t{\r\n",
                "\t\tCONFIG_LABEL\t\"Gold\"\r\n",
                "\t\tCONFIG_ENABLE\tTRUE\r\n",
                "\t\tCONFIG_VALUE\t\"50\"\r\n",
                "\t}\r\n",
            ]
        );
        let players = setup(&text(&file)).players;
        assert_eq!(players[0].resources.last(), Some(&(0, 500)));
        assert!(players[0].resources.contains(&(2, 300)));
        assert_eq!(players[1].resources.last(), Some(&(0, 50)));
    }

    #[test]
    fn changed_player_fields_and_level_defaults_keep_their_notation() {
        // A tab after the key instead of the usual space stays a tab.
        let src = LVL.replace("\tPLAYER_PLAYER \"WID\"", "\tPLAYER_PLAYER\t\"WID\"");
        let mut file = parse_lvl(src.as_bytes()).unwrap();
        file.set_player_nation(1, "SID").unwrap();
        file.set_player_name(0, "Grasvogel").unwrap();
        file.set_player_kind(0, 1).unwrap();
        file.set_level_resource(40, "Winter Nacht").unwrap();
        let new = text(&file);
        let expected = src
            .replace("\tPLAYER_PLAYER\t\"WID\"", "\tPLAYER_PLAYER\t\"SID\"")
            .replace("\"29081 RED\"", "\"Grasvogel\"")
            .replace("\tPLAYER_TYPE 0", "\tPLAYER_TYPE 1")
            .replace("\"Sommer Tag\"", "\"Winter Nacht\"");
        assert_eq!(new, expected);
        let players = setup(&new).players;
        assert_eq!(
            (players[0].name.as_str(), players[0].kind),
            ("Grasvogel", 1)
        );
        assert_eq!(players[1].nation, 3);
        assert_eq!(
            file.level_resources().unwrap()[2].value.as_deref(),
            Some("Winter Nacht")
        );
    }

    #[test]
    fn values_that_the_format_cannot_hold_are_rejected() {
        let mut file = parse_lvl(LVL.as_bytes()).unwrap();
        for name in ["say \"hi\"", "two\r\nlines", "\u{4E2D}"] {
            assert!(matches!(
                file.set_player_name(0, name),
                Err(FormatError::Invalid(_))
            ));
        }
        assert!(file.set_player_resource(0, 2, "1\"0").is_err());
        assert!(file.set_player_name(5, "x").is_err());
        assert_eq!(file.to_bytes(), LVL.as_bytes());
    }

    fn new_player(name: &str, nation: &str, kind: u32, slot: i32) -> NewPlayer {
        NewPlayer {
            name: name.into(),
            nation: nation.into(),
            kind,
            slot,
        }
    }

    #[test]
    fn added_player_copies_the_block_of_a_player_of_the_same_nation() {
        let mut file = parse_lvl(LVL.as_bytes()).unwrap();
        let index = file
            .add_player(&new_player("Player 3", "ENG", 1, 5))
            .unwrap();
        assert_eq!(index, 2);
        // Appended after the last player: the block of RED (ENG) with the new name, type and slot.
        let red = &LVL[LVL.find("[PLAYER]").unwrap()..LVL.rfind("[PLAYER]").unwrap()];
        let expected = red
            .replace("\"29081 RED\"", "\"Player 3\"")
            .replace("PLAYER_TYPE 0", "PLAYER_TYPE 1")
            .replace("PLAYER_COLOR 3", "PLAYER_COLOR 5");
        let new = text(&file);
        assert_eq!(new, format!("{LVL}{expected}"));
        let setup = setup(&new);
        let added = &setup.players[2];
        assert_eq!((added.slot, added.nation, added.kind), (5, 4, 1));
        assert_eq!(setup.slot_configs[&5][&2007][&14], 200);

        // Another nation without a player of its own: the block of the last player.
        file.add_player(&new_player("Tiere", "PAT", 2, 6)).unwrap();
        let players = file.players().unwrap();
        assert_eq!(players[3].player.nation, "PAT");
        assert_eq!(players[3].config, players[2].config);
        assert_eq!(players[3].resources, players[2].resources);

        // Removing the added players restores the file.
        file.remove_player(3).unwrap();
        file.remove_player(2).unwrap();
        assert_eq!(file.to_bytes(), LVL.as_bytes());
        file.remove_player(0).unwrap();
        let without_red = LVL.replace(red, "");
        assert_eq!(text(&file), without_red);
    }

    #[test]
    fn first_player_of_an_empty_level_gets_the_layout_of_the_original_files() {
        let mut file = parse_lvl(LVL.as_bytes()).unwrap();
        file.remove_player(1).unwrap();
        file.remove_player(0).unwrap();
        file.add_player(&new_player("Spieler", "SPA", 0, 0))
            .unwrap();
        let head = &LVL[..LVL.find("[PLAYER]").unwrap()];
        let player = "[PLAYER]\r\n{\r\n\tPLAYER_NAME \"Spieler\"\r\n\tPLAYER_PLAYER \"SPA\"\r\n\tPLAYER_TYPE 0\r\n\tPLAYER_COLOR 0\r\n\tPLAYER_LINETOOL 0 128 128 0\r\n[RESOURCES]\r\n{\r\n\tCONFIG_GUID 0\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Holz\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"1000\"\r\n\t}\r\n\tCONFIG_GUID 2\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Gold\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"1000\"\r\n\t}\r\n\tCONFIG_GUID 40\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Jahres-/ Tageszeit\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"Sommer Tag\"\r\n\t}\r\n}\r\n[CONFIGDATA]\r\n{\r\n}\r\n[UPGRADES]\r\n{\r\n}\r\n[PATTERNS]\r\n{\r\n}\r\n}\r\n";
        assert_eq!(text(&file), format!("{head}{player}"));
        assert_eq!(setup(&text(&file)).players[0].slot, 0);
    }

    #[test]
    fn invalid_new_player_leaves_the_file_unchanged() {
        let mut file = parse_lvl(LVL.as_bytes()).unwrap();
        assert!(file.add_player(&new_player("a\"b", "ENG", 0, 1)).is_err());
        assert!(file.remove_player(2).is_err());
        assert_eq!(file.to_bytes(), LVL.as_bytes());
    }

    #[test]
    fn statements_next_to_braces_are_rejected() {
        assert!(matches!(
            parse_lvl(b"LEVELFILE V1.08e\r\nA { B 1 }\r\n"),
            Err(FormatError::Syntax { line: 2, .. })
        ));
        assert!(matches!(
            parse_lvl(b"A\r\n{\r\n"),
            Err(FormatError::Syntax { line: 2, .. })
        ));
    }
}
