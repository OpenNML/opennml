//! Lossless file model of a `.wld`: every line with its line ending, the `[OBJECT]` blocks as editable units.
//! [`WldFile::to_bytes`] returns the input byte for byte; edits rewrite only the lines they concern.

use super::{
    FogParams, ObjectLight, ShadowParams, TerrainParams, World, WorldObject, parse_object,
    parse_world,
};
use crate::FormatError;
use crate::abl::LineEnd;
use crate::lines::{Line, Quote, format_value, split_lines, write_lines};
use crate::text::{decode_cp1252, parse_blocks};

/// Token of a line as the tokenizer of [`crate::text::parse_blocks`] sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    /// Word or string (without quotation marks).
    Word(&'a str),
    Open,
    Close,
}

fn tokens(line: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut rest = line;
    loop {
        rest = rest.trim_start();
        let Some(c) = rest.chars().next() else {
            break;
        };
        match c {
            '{' => {
                out.push(Token::Open);
                rest = &rest[1..];
            }
            '}' => {
                out.push(Token::Close);
                rest = &rest[1..];
            }
            '"' => match rest[1..].find('"') {
                Some(len) => {
                    out.push(Token::Word(&rest[1..1 + len]));
                    rest = &rest[len + 2..];
                }
                None => {
                    out.push(Token::Word(&rest[1..]));
                    break;
                }
            },
            _ if out.is_empty() && (rest.starts_with('#') || rest.starts_with("//")) => break,
            _ => {
                let len = rest
                    .find(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | '"'))
                    .unwrap_or(rest.len());
                out.push(Token::Word(&rest[..len]));
                rest = &rest[len..];
            }
        }
    }
    out
}

/// Key of a statement line without braces: `KEY arg ...`.
fn statement_key(line: &str) -> Option<&str> {
    match tokens(line).as_slice() {
        [Token::Word(key), args @ ..] if args.iter().all(|t| matches!(t, Token::Word(_))) => {
            Some(key)
        }
        _ => None,
    }
}

fn is_key(line: &str, key: &str) -> bool {
    statement_key(line).is_some_and(|k| k.eq_ignore_ascii_case(key))
}

/// Brace depth at the start of each line.
fn depths(lines: &[Line]) -> Vec<usize> {
    let mut depth = 0usize;
    lines
        .iter()
        .map(|line| {
            let at = depth;
            for token in tokens(&line.text) {
                match token {
                    Token::Open => depth += 1,
                    Token::Close => depth = depth.saturating_sub(1),
                    Token::Word(_) => {}
                }
            }
            at
        })
        .collect()
}

/// Leading whitespace of a line.
fn indent_of(text: &str) -> &str {
    &text[..text.len() - text.trim_start().len()]
}

/// A statement line split into indentation, key, separator (`" "` if there is none) and the rest.
fn split_statement(text: &str) -> (&str, &str, &str, &str) {
    let indent = indent_of(text);
    let after_indent = &text[indent.len()..];
    let key_len = after_indent
        .find(char::is_whitespace)
        .unwrap_or(after_indent.len());
    let (key, after_key) = after_indent.split_at(key_len);
    let rest = after_key.trim_start();
    let sep = &after_key[..after_key.len() - rest.len()];
    (indent, key, if sep.is_empty() { " " } else { sep }, rest)
}

/// Indentation and separator between key and value of a statement line.
fn line_style(text: &str) -> (String, String) {
    let (indent, _, sep, _) = split_statement(text);
    (indent.to_string(), sep.to_string())
}

/// The statement line with a new value; indentation, key, separator and trailing whitespace stay.
fn replace_args(text: &str, value: &str) -> String {
    let (indent, key, sep, rest) = split_statement(text);
    let trailing = &rest[rest.trim_end().len()..];
    format!("{indent}{key}{sep}{value}{trailing}")
}

/// `%f` like the original editor; every float in the shipped files is written this way.
fn float(value: f32) -> String {
    format!("{value:.6}")
}

fn switch(on: bool) -> &'static str {
    if on { "TRUE" } else { "FALSE" }
}

/// Order of the keys in an `[OBJECT]` block as the original editor writes them; a missing key is inserted at its
/// place in this order.
const OBJECT_KEYS: [&str; 10] = [
    "OBJ_NAME",
    "OBJ_GUID",
    "OBJ_POSITION",
    "OBJ_SCALE",
    "OBJ_XROT",
    "OBJ_YROT",
    "OBJ_ZROT",
    "OBJ_COLOR",
    "OBJ_STAND_ON",
    "[CONFIG]",
];

fn key_rank(key: &str) -> Option<usize> {
    OBJECT_KEYS.iter().position(|k| k.eq_ignore_ascii_case(key))
}

/// Writing style of the file, taken from its first object (indentation, separators) and from the majority
/// (`OBJ_STAND_ON`). New lines and objects follow it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Style {
    end: LineEnd,
    /// Indentation of the lines `[OBJECT]`, `{` and `}` of an object.
    head: [String; 3],
    /// Indentation of one nesting level.
    unit: String,
    /// Between key and value in an object.
    sep: String,
    /// Between key and value in a `[CONFIG]` entry.
    config_sep: String,
    /// New objects get `OBJ_STAND_ON 0`.
    stand_on: bool,
}

impl Default for Style {
    /// The style of the shipped files.
    fn default() -> Self {
        Style {
            end: LineEnd::CrLf,
            head: Default::default(),
            unit: "\t".into(),
            sep: " ".into(),
            config_sep: "\t".into(),
            stand_on: true,
        }
    }
}

impl Style {
    fn detect(items: &[Item], objects: &[usize]) -> Style {
        let mut style = Style::default();
        if let Some(line) = items
            .iter()
            .flat_map(|item| item.lines())
            .find(|l| l.end != LineEnd::None)
        {
            style.end = line.end;
        }
        let blocks: Vec<&ObjectBlock> = objects
            .iter()
            .filter_map(|&slot| match &items[slot] {
                Item::Object(block) => Some(block),
                Item::Raw(_) => None,
            })
            .collect();
        if let Some(first) = blocks.first() {
            let lines = &first.lines;
            style.head = [0, 1, lines.len() - 1].map(|i| indent_of(&lines[i].text).to_string());
            if let Some((unit, sep)) = first.key_style() {
                (style.unit, style.sep) = (unit, sep);
            }
        }
        let with_stand_on = blocks
            .iter()
            .filter(|b| b.find_value_line("OBJ_STAND_ON").is_some())
            .count();
        style.stand_on = blocks.is_empty() || 2 * with_stand_on >= blocks.len();
        if let Some(line) = blocks.iter().flat_map(|b| &b.lines).find(|l| {
            ["CONFIG_LABEL", "CONFIG_ENABLE", "CONFIG_VALUE"]
                .iter()
                .any(|k| is_key(&l.text, k))
        }) {
            style.config_sep = line_style(&line.text).1;
        }
        style
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    Raw(Vec<Line>),
    Object(ObjectBlock),
}

impl Item {
    fn lines(&self) -> &[Line] {
        match self {
            Item::Raw(lines) => lines,
            Item::Object(block) => &block.lines,
        }
    }

    fn lines_mut(&mut self) -> &mut Vec<Line> {
        match self {
            Item::Raw(lines) => lines,
            Item::Object(block) => &mut block.lines,
        }
    }
}

/// End of the `[OBJECT]` block starting at `start`, if it is written one statement per line: `[OBJECT]`, `{`, ...,
/// `}`.
fn object_end(lines: &[Line], start: usize) -> Option<usize> {
    block_end(lines, start, "[OBJECT]")
}

/// End of the block `head` (e.g. `[TERRAIN]`) starting at `start`, if it is written one statement per line: `head`,
/// `{`, ..., `}`.
fn block_end(lines: &[Line], start: usize, head: &str) -> Option<usize> {
    let head = matches!(tokens(&lines[start].text).as_slice(),
        [Token::Word(k)] if k.eq_ignore_ascii_case(head));
    if !head || tokens(&lines.get(start + 1)?.text) != [Token::Open] {
        return None;
    }
    let mut depth = 1usize;
    for (k, line) in lines.iter().enumerate().skip(start + 2) {
        let toks = tokens(&line.text);
        for token in &toks {
            match token {
                Token::Open => depth += 1,
                Token::Close => {
                    depth -= 1;
                    if depth == 0 {
                        return (toks == [Token::Close]).then_some(k);
                    }
                }
                Token::Word(_) => {}
            }
        }
    }
    None
}

/// A new object for [`WldFile::add_object`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NewObject {
    /// Object type (`OBJ_GUID`).
    pub guid: u32,
    pub position: [f32; 3],
    /// `OBJ_YROT` in radians.
    pub rotation_y: f32,
    /// `OBJ_COLOR`: player slot 0-7, 8 = neutral.
    pub color: i32,
}

/// An object taken out with [`WldFile::remove_object`]; [`WldFile::restore_object`] puts it back byte for byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedObject {
    slot: usize,
    block: ObjectBlock,
    /// Line ending of the line before, if the object was the last item of a file without a final line break.
    previous_end: Option<LineEnd>,
}

impl RemovedObject {
    pub fn block(&self) -> &ObjectBlock {
        &self.block
    }
}

/// A `.wld` file. [`WldFile::parse`] never fails; [`WldFile::runtime`] gives the view of [`parse_world`].
///
/// The `[OBJECT]` blocks written one statement per line (all objects of the shipped files) are editable by index,
/// in file order like `World::objects`. Every edit rewrites or inserts only the lines it concerns; new lines and
/// objects follow the writing style of the file. For undo, keep the [`ObjectBlock`] before an edit and put it back
/// with [`WldFile::replace_object_block`], and undo removals in reverse order with [`WldFile::restore_object`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WldFile {
    items: Vec<Item>,
    /// Item index of each object.
    objects: Vec<usize>,
    style: Style,
}

impl WldFile {
    /// Splits the bytes into lines and finds the `[OBJECT]` blocks.
    pub fn parse(bytes: &[u8]) -> WldFile {
        let lines = split_lines(bytes);
        // (line count, is an object) per item
        let mut bounds = Vec::new();
        let (mut depth, mut raw_start, mut i) = (0usize, 0, 0);
        while i < lines.len() {
            if depth == 0
                && let Some(end) = object_end(&lines, i)
            {
                if raw_start < i {
                    bounds.push((i - raw_start, false));
                }
                bounds.push((end + 1 - i, true));
                i = end + 1;
                raw_start = i;
                continue;
            }
            for token in tokens(&lines[i].text) {
                match token {
                    Token::Open => depth += 1,
                    Token::Close => depth = depth.saturating_sub(1),
                    Token::Word(_) => {}
                }
            }
            i += 1;
        }
        if raw_start < lines.len() {
            bounds.push((lines.len() - raw_start, false));
        }
        let mut lines = lines.into_iter();
        let items: Vec<Item> = bounds
            .into_iter()
            .map(|(count, object)| {
                let part = lines.by_ref().take(count).collect();
                if object {
                    Item::Object(ObjectBlock { lines: part })
                } else {
                    Item::Raw(part)
                }
            })
            .collect();
        let objects = object_slots(&items);
        let style = Style::detect(&items, &objects);
        WldFile {
            items,
            objects,
            style,
        }
    }

    /// A world file without areas, cameras and objects, as for a new level: `WORLDFILE V1.08e`, `[TERRAIN]` with every
    /// key in the order and grouping of the original files (including the editor's `BUILD_AREA_NORMAL 0.000000`,
    /// which the game skips), `[LIGHT]`, `[SHADOW]` and `[FOG]` (`FOG_START`/`FOG_END` only if given). CRLF, one tab
    /// per level, floats `%f`. Objects added later take the style of the original files.
    pub fn new(
        terrain: &TerrainParams,
        light: &ObjectLight,
        shadow: &ShadowParams,
        fog: &FogParams,
    ) -> WldFile {
        let t = terrain;
        let floats = |v: [f32; 3]| v.map(float).join(" ");
        let ints = |v: [i32; 3]| v.map(|i| i.to_string()).join(" ");
        let mut lines = vec![
            "WORLDFILE V1.08e".to_string(),
            String::new(),
            "[TERRAIN]".into(),
            "{".into(),
            format!("\tTERRAIN_DIM_X {}", t.dim_x),
            format!("\tTERRAIN_DIM_Z {}", t.dim_z),
            format!("\tTERRAIN_SIZE_X {}", t.size_x as i32),
            format!("\tTERRAIN_SIZE_Z {}", t.size_z as i32),
            String::new(),
            format!("\tLIGHT_POSITION {}", floats(t.light_position)),
            format!("\tLIGHT_COLOR {}", ints(t.light_color)),
            format!("\tLIGHT_INTENSITY {}", t.light_intensity),
            String::new(),
            format!("\tWATER_LEVEL {}", float(t.water_level)),
            format!("\tWATER_USETEXTURE {}", u8::from(t.water_use_texture)),
            format!("\tWATER_BASE_TEXTUREGUID {}", t.water_base_texture),
            format!(
                "\tWATER_REFRACTION_TEXTUREGUID {}",
                t.water_refraction_texture
            ),
            format!("\tWATER_TEXTURETILING {}", t.water_texture_tiling),
            format!("\tWATER_MAXDEPTH {}", t.water_max_depth),
            format!("\tWATER_MINALPHA {}", t.water_min_alpha),
            format!("\tWATER_MAXALPHA {}", t.water_max_alpha),
            String::new(),
            format!("\tPATH_NORMAL {}", float(t.path_normal)),
            String::new(),
            format!("\tBUILD_AREA_NORMAL {}", float(0.0)),
            String::new(),
            format!("\tCHUNK_SIZE {}", t.chunk_size),
            format!("\tTEXTURE_BASE_XSIZE {}", t.texture_base_size[0]),
            format!("\tTEXTURE_BASE_YSIZE {}", t.texture_base_size[1]),
            format!("\tTEXTURE_ALPHA_XSIZE {}", t.texture_alpha_size[0]),
            format!("\tTEXTURE_ALPHA_YSIZE {}", t.texture_alpha_size[1]),
            format!("\tTEXTURE_TILING {}", t.texture_tiling),
            "}".into(),
            "[LIGHT]".into(),
            "{".into(),
            format!("\tLIGHT_POSITION {}", floats(light.position)),
            format!("\tLIGHT_COLOR {}", ints(light.color)),
            format!("\tLIGHT_INTENSITY {}", light.intensity),
            "}".into(),
            "[SHADOW]".into(),
            "{".into(),
            format!("\tSHADOW_LIGHT_POSITION {}", floats(shadow.light_position)),
            format!("\tSHADOW_INTENSITY {}", shadow.intensity),
            "}".into(),
            "[FOG]".into(),
            "{".into(),
            format!("\tFOG_COLOR {}", ints(fog.color)),
        ];
        lines.extend(fog.start.map(|v| format!("\tFOG_START {}", float(v))));
        lines.extend(fog.end.map(|v| format!("\tFOG_END {}", float(v))));
        lines.push("}".into());
        let mut text = lines.join("\r\n");
        text.push_str("\r\n");
        WldFile::parse(text.as_bytes())
    }

    /// Writes the file; without edits byte-identical to the input of [`WldFile::parse`].
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for item in &self.items {
            write_lines(item.lines(), &mut out);
        }
        out
    }

    /// The run-time view: [`parse_world`] of the bytes of [`WldFile::to_bytes`].
    pub fn runtime(&self) -> Result<World, FormatError> {
        parse_world(&decode_cp1252(&self.to_bytes()))
    }

    /// Number of editable objects.
    pub fn object_count(&self) -> usize {
        self.objects.len()
    }

    /// The run-time view of object `index`.
    pub fn object(&self, index: usize) -> Result<WorldObject, FormatError> {
        self.object_block(index).view()
    }

    /// The lines of object `index`; panics if `index` is out of range (like all methods with an index).
    pub fn object_block(&self, index: usize) -> &ObjectBlock {
        match &self.items[self.objects[index]] {
            Item::Object(block) => block,
            Item::Raw(_) => unreachable!("object slots point to objects"),
        }
    }

    /// Replaces the lines of object `index` (undo of an edit) and returns the previous ones.
    pub fn replace_object_block(&mut self, index: usize, block: ObjectBlock) -> ObjectBlock {
        std::mem::replace(self.block_mut(index), block)
    }

    fn block_mut(&mut self, index: usize) -> &mut ObjectBlock {
        match &mut self.items[self.objects[index]] {
            Item::Object(block) => block,
            Item::Raw(_) => unreachable!("object slots point to objects"),
        }
    }

    /// The object block and the style of the file.
    fn edit(&mut self, index: usize) -> (&mut ObjectBlock, &Style) {
        let slot = self.objects[index];
        match &mut self.items[slot] {
            Item::Object(block) => (block, &self.style),
            Item::Raw(_) => unreachable!("object slots point to objects"),
        }
    }

    /// `OBJ_POSITION`.
    pub fn set_object_position(&mut self, index: usize, position: [f32; 3]) {
        let (block, style) = self.edit(index);
        block.set_value("OBJ_POSITION", &position.map(float).join(" "), style);
    }

    /// `OBJ_YROT` in radians.
    pub fn set_object_rotation_y(&mut self, index: usize, radians: f32) {
        let (block, style) = self.edit(index);
        block.set_value("OBJ_YROT", &float(radians), style);
    }

    /// `OBJ_COLOR`: player slot 0-7, 8 = neutral.
    pub fn set_object_color(&mut self, index: usize, color: i32) {
        let (block, style) = self.edit(index);
        block.set_value("OBJ_COLOR", &color.to_string(), style);
    }

    /// Sets the `[CONFIG]` value of property `guid` (`CONFIG_GUID`) and enables it (`CONFIG_ENABLE TRUE`). A missing
    /// entry is appended with `label` as `CONFIG_LABEL` (only read by the original editor); a missing `[CONFIG]` block
    /// is created. The run time takes only numbers greater than 0 (see [`super::parse_object_config`]).
    pub fn set_object_config(
        &mut self,
        index: usize,
        guid: u32,
        value: &str,
        label: Option<&str>,
    ) -> Result<(), FormatError> {
        let value = format_value(value, Quote::Str)?;
        let label = label.map(|l| format_value(l, Quote::Str)).transpose()?;
        let (block, style) = self.edit(index);
        block.set_config(guid, Some(&value), label.as_deref(), style)
    }

    /// Resets property `guid` to its default: its entries get `CONFIG_ENABLE FALSE` (like the entries the original
    /// editor writes for unset properties); value and label stay.
    pub fn reset_object_config(&mut self, index: usize, guid: u32) -> Result<(), FormatError> {
        let (block, style) = self.edit(index);
        block.set_config(guid, None, None, style)
    }

    /// Appends an object after the last one, written like the objects of the file. Returns its index.
    pub fn add_object(&mut self, object: &NewObject) -> usize {
        let block = ObjectBlock::new(object, &self.style);
        self.append_object(block)
    }

    /// Appends a copy of object `index` after the last object, standing at `position`: every line of the object
    /// (type, rotations, scale, owner, `[CONFIG]` ...) but `OBJ_NAME`, the name level scripts use. Returns its index.
    pub fn duplicate_object(&mut self, index: usize, position: [f32; 3]) -> usize {
        let mut block = self.object_block(index).clone();
        let depths = depths(&block.lines);
        let mut depth = depths.into_iter();
        block
            .lines
            .retain(|line| !(depth.next() == Some(1) && is_key(&line.text, "OBJ_NAME")));
        block.set_value("OBJ_POSITION", &position.map(float).join(" "), &self.style);
        if let Some(last) = block.lines.last_mut()
            && last.end == LineEnd::None
        {
            // A copy of the last item of a file without a final line break; `append_object` keeps the file so.
            last.end = self.style.end;
        }
        self.append_object(block)
    }

    /// Appends `block` after the last object. Returns its index.
    fn append_object(&mut self, mut block: ObjectBlock) -> usize {
        let slot = self.objects.last().map_or(self.items.len(), |&s| s + 1);
        if slot == self.items.len()
            && let Some(last) = self.items.last_mut().and_then(|i| i.lines_mut().last_mut())
            && last.end == LineEnd::None
        {
            // Keep the file without a final line break.
            last.end = self.style.end;
            if let Some(line) = block.lines.last_mut() {
                line.end = LineEnd::None;
            }
        }
        self.items.insert(slot, Item::Object(block));
        self.objects = object_slots(&self.items);
        self.objects.len() - 1
    }

    /// Removes object `index`; the following objects move down by one.
    pub fn remove_object(&mut self, index: usize) -> RemovedObject {
        let slot = self.objects[index];
        let Item::Object(block) = self.items.remove(slot) else {
            unreachable!("object slots point to objects")
        };
        let mut previous_end = None;
        if slot == self.items.len()
            && block.lines.last().is_some_and(|l| l.end == LineEnd::None)
            && let Some(last) = self.items.last_mut().and_then(|i| i.lines_mut().last_mut())
        {
            previous_end = Some(last.end);
            last.end = LineEnd::None;
        }
        self.objects = object_slots(&self.items);
        RemovedObject {
            slot,
            block,
            previous_end,
        }
    }

    /// Puts a removed object back where it was (undo of [`WldFile::remove_object`], in reverse order of the
    /// removals). Returns its index.
    pub fn restore_object(&mut self, removed: RemovedObject) -> usize {
        if let Some(end) = removed.previous_end
            && let Some(last) = self.items[..removed.slot]
                .last_mut()
                .and_then(|i| i.lines_mut().last_mut())
        {
            last.end = end;
        }
        self.items.insert(removed.slot, Item::Object(removed.block));
        self.objects = object_slots(&self.items);
        self.objects
            .iter()
            .position(|&s| s == removed.slot)
            .expect("restored object")
    }

    /// The lines of the `[TERRAIN]` block (for undo of [`WldFile::set_terrain_value`]); `None` if the file has no
    /// `[TERRAIN]` block written one statement per line at the top level (all shipped files have one).
    pub fn terrain_block(&self) -> Option<TerrainBlock> {
        let (slot, start, end) = self.terrain_lines()?;
        Some(TerrainBlock {
            lines: self.items[slot].lines()[start..=end].to_vec(),
        })
    }

    /// Puts the lines of a `[TERRAIN]` block from [`WldFile::terrain_block`] in place of the current ones (undo) and
    /// returns these. Panics if the file has no `[TERRAIN]` block.
    pub fn replace_terrain_block(&mut self, block: TerrainBlock) -> TerrainBlock {
        let (slot, start, end) = self.terrain_lines().expect("a [TERRAIN] block");
        let lines = self.items[slot]
            .lines_mut()
            .splice(start..=end, block.lines)
            .collect();
        TerrainBlock { lines }
    }

    /// Sets `key` of the `[TERRAIN]` block (e.g. `WATER_LEVEL`, case as in the file) to `value`, one word written as
    /// given (floats `%f` like the original editor: `-10.000000`). Only that line changes; a missing key is appended
    /// before the closing brace of the block, indented like its keys. An error if the file has no `[TERRAIN]` block
    /// ([`WldFile::terrain_block`]) or `value` is no word.
    pub fn set_terrain_value(&mut self, key: &str, value: &str) -> Result<(), FormatError> {
        let value = format_value(value, Quote::Word)?;
        let (slot, start, end) = self
            .terrain_lines()
            .ok_or_else(|| FormatError::Invalid("the world file has no [TERRAIN] block".into()))?;
        let (line_end, unit) = (self.style.end, self.style.unit.clone());
        let lines = self.items[slot].lines_mut();
        let block = &lines[start..=end];
        let depths = depths(block);
        // Lines 2.. up to the closing brace are the content of the block.
        let content = 2..block.len() - 1;
        if let Some(k) = content
            .clone()
            .find(|&k| depths[k] == 1 && is_key(&block[k].text, key))
        {
            let text = replace_args(&block[k].text, &value);
            lines[start + k].text = text;
        } else {
            let indent = content.rev().find(|&k| depths[k] == 1).map_or_else(
                || format!("{}{unit}", indent_of(&block[0].text)),
                |k| indent_of(&block[k].text).to_string(),
            );
            lines.insert(
                end,
                Line {
                    text: format!("{indent}{key} {value}"),
                    end: line_end,
                },
            );
        }
        Ok(())
    }

    /// Item and first and last line (inclusive) of the `[TERRAIN]` block.
    fn terrain_lines(&self) -> Option<(usize, usize, usize)> {
        // Items begin at the top level: objects are split off there.
        self.items.iter().enumerate().find_map(|(slot, item)| {
            let Item::Raw(lines) = item else {
                return None;
            };
            let depths = depths(lines);
            (0..lines.len())
                .filter(|&i| depths[i] == 0)
                .find_map(|i| block_end(lines, i, "[TERRAIN]").map(|end| (slot, i, end)))
        })
    }
}

/// The lines of the `[TERRAIN]` block of a `.wld`, from `[TERRAIN]` to the closing `}` ([`WldFile::terrain_block`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerrainBlock {
    lines: Vec<Line>,
}

fn object_slots(items: &[Item]) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| matches!(item, Item::Object(_)).then_some(i))
        .collect()
}

/// The lines of one `[OBJECT]` block, from `[OBJECT]` to the closing `}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectBlock {
    lines: Vec<Line>,
}

/// `[CONFIG]` block of an object (line indices in the object).
struct Config {
    close: usize,
    entries: Vec<ConfigEntry>,
}

/// `CONFIG_GUID n { ... }`.
struct ConfigEntry {
    guid: Option<u32>,
    open: usize,
    close: usize,
    /// `CONFIG_ENABLE` (with its state) and `CONFIG_VALUE` (`None`) lines in order.
    body: Vec<(usize, Option<bool>)>,
}

impl ConfigEntry {
    /// The switch after this entry (`Level_ParseObjectConfigBlock` does not reset it per entry).
    fn outgoing(&self, incoming: bool) -> bool {
        self.body
            .iter()
            .rev()
            .find_map(|&(_, enable)| enable)
            .unwrap_or(incoming)
    }

    /// The first value is read with the switch of the entries before.
    fn depends_on_incoming(&self) -> bool {
        matches!(self.body.first(), Some((_, None)))
    }
}

impl Config {
    /// The switch at the start of each entry.
    fn incoming(&self) -> Vec<bool> {
        let mut state = false;
        self.entries
            .iter()
            .map(|e| {
                let at = state;
                state = e.outgoing(state);
                at
            })
            .collect()
    }
}

/// `CONFIG_ENABLE`: active unless the first 5 characters are `false` (see [`super::parse_object_config`]).
fn enable_state(arg: Option<&str>) -> bool {
    let head: String = arg.unwrap_or("").chars().take(5).collect();
    !head.eq_ignore_ascii_case("false")
}

impl ObjectBlock {
    fn new(object: &NewObject, style: &Style) -> ObjectBlock {
        let [top, open, close] = &style.head;
        let (unit, sep) = (&style.unit, &style.sep);
        let mut texts = vec![
            format!("{top}[OBJECT]"),
            format!("{open}{{"),
            format!("{unit}OBJ_GUID{sep}{}", object.guid),
            format!(
                "{unit}OBJ_POSITION{sep}{}",
                object.position.map(float).join(" ")
            ),
            format!("{unit}OBJ_XROT{sep}{}", float(0.0)),
            format!("{unit}OBJ_YROT{sep}{}", float(object.rotation_y)),
            format!("{unit}OBJ_ZROT{sep}{}", float(0.0)),
            format!("{unit}OBJ_COLOR{sep}{}", object.color),
        ];
        if style.stand_on {
            texts.push(format!("{unit}OBJ_STAND_ON{sep}0"));
        }
        texts.push(format!("{close}}}"));
        ObjectBlock {
            lines: texts
                .into_iter()
                .map(|text| Line {
                    text,
                    end: style.end,
                })
                .collect(),
        }
    }

    /// The run-time view of this object, read like [`parse_world`] reads it.
    pub fn view(&self) -> Result<WorldObject, FormatError> {
        let mut bytes = Vec::new();
        write_lines(&self.lines, &mut bytes);
        let nodes = parse_blocks(&decode_cp1252(&bytes))?;
        parse_object(&nodes[0])
    }

    /// First statement line `key ...` directly in the object.
    fn find_value_line(&self, key: &str) -> Option<usize> {
        let depths = depths(&self.lines);
        (0..self.lines.len()).find(|&k| depths[k] == 1 && is_key(&self.lines[k].text, key))
    }

    /// Indentation and separator of the first statement directly in the object.
    fn key_style(&self) -> Option<(String, String)> {
        let depths = depths(&self.lines);
        (0..self.lines.len())
            .find(|&k| depths[k] == 1 && statement_key(&self.lines[k].text).is_some())
            .map(|k| line_style(&self.lines[k].text))
    }

    /// Indentation of one level in this object.
    fn unit(&self, style: &Style) -> String {
        self.key_style().map_or_else(|| style.unit.clone(), |s| s.0)
    }

    /// Where a missing key goes: before the first key that follows it in [`OBJECT_KEYS`], else before the
    /// closing `}`.
    fn insert_position(&self, key: &str) -> usize {
        let rank = key_rank(key).expect("known object key");
        let depths = depths(&self.lines);
        (0..self.lines.len())
            .find(|&k| {
                depths[k] == 1
                    && match tokens(&self.lines[k].text).first() {
                        Some(Token::Word(w)) => key_rank(w).is_some_and(|r| r > rank),
                        _ => false,
                    }
            })
            .unwrap_or(self.lines.len() - 1)
    }

    /// Inserts a line before line `at` with the line ending of the line before.
    fn insert(&mut self, at: usize, text: String) {
        let end = self.lines[at - 1].end;
        self.lines.insert(at, Line { text, end });
    }

    /// Inserts `key value` before line `at`, written like that line.
    fn insert_like(&mut self, at: usize, key: &str, value: &str) {
        let (indent, sep) = line_style(&self.lines[at].text);
        let end = self.lines[at].end;
        self.lines.insert(
            at,
            Line {
                text: format!("{indent}{key}{sep}{value}"),
                end,
            },
        );
    }

    fn set_value(&mut self, key: &str, value: &str, style: &Style) {
        match self.find_value_line(key) {
            Some(k) => self.lines[k].text = replace_args(&self.lines[k].text, value),
            None => {
                let (indent, sep) = self
                    .key_style()
                    .unwrap_or_else(|| (style.unit.clone(), style.sep.clone()));
                let at = self.insert_position(key);
                self.insert(at, format!("{indent}{key}{sep}{value}"));
            }
        }
    }

    /// The `[CONFIG]` block; an error if it is not written one statement per line.
    fn config(&self) -> Result<Option<Config>, FormatError> {
        let irregular = || {
            FormatError::Invalid("[OBJECT]: [CONFIG] is not written one statement per line".into())
        };
        let depths = depths(&self.lines);
        let Some(head) = (0..self.lines.len())
            .find(|&k| depths[k] == 1 && is_key(&self.lines[k].text, "[CONFIG]"))
        else {
            return Ok(None);
        };
        let toks = |k: usize| tokens(&self.lines[k].text);
        if toks(head).len() != 1 || toks(head + 1) != [Token::Open] {
            return Err(irregular());
        }
        let mut entries = Vec::new();
        let mut current: Option<ConfigEntry> = None;
        for (k, &depth) in depths.iter().enumerate().skip(head + 2) {
            let line = toks(k);
            if line.len() > 1 && line.iter().any(|t| !matches!(t, Token::Word(_))) {
                return Err(irregular());
            }
            match (depth, line.as_slice()) {
                (2, [Token::Close]) => return Ok(Some(Config { close: k, entries })),
                (3, [Token::Close]) => {
                    if let Some(mut entry) = current.take() {
                        entry.close = k;
                        entries.push(entry);
                    }
                }
                (2, [Token::Word(key), args @ ..])
                    if key.eq_ignore_ascii_case("CONFIG_GUID")
                        && k + 1 < self.lines.len()
                        && toks(k + 1) == [Token::Open] =>
                {
                    let guid = match args.first() {
                        Some(Token::Word(g)) => g.parse().ok(),
                        _ => None,
                    };
                    current = Some(ConfigEntry {
                        guid,
                        open: k + 1,
                        close: 0,
                        body: Vec::new(),
                    });
                }
                (3, [Token::Word(key), args @ ..]) => {
                    if let Some(entry) = current.as_mut() {
                        let arg = match args.first() {
                            Some(Token::Word(a)) => Some(*a),
                            _ => None,
                        };
                        if key.eq_ignore_ascii_case("CONFIG_ENABLE") {
                            entry.body.push((k, Some(enable_state(arg))));
                        } else if key.eq_ignore_ascii_case("CONFIG_VALUE") {
                            entry.body.push((k, None));
                        }
                    }
                }
                _ => {}
            }
        }
        Err(irregular())
    }

    fn existing_config(&self) -> Result<Config, FormatError> {
        self.config()?
            .ok_or_else(|| FormatError::Invalid("[OBJECT]: [CONFIG] missing".into()))
    }

    /// Separator of the `[CONFIG]` entries of this object, else of the file.
    fn config_sep(&self, config: &Config, style: &Style) -> String {
        config
            .entries
            .iter()
            .find_map(|e| e.body.first())
            .map_or_else(
                || style.config_sep.clone(),
                |&(k, _)| line_style(&self.lines[k].text).1,
            )
    }

    /// Sets (`Some`, quoted) or resets (`None`) property `guid`; every other property reads as before.
    fn set_config(
        &mut self,
        guid: u32,
        value: Option<&str>,
        label: Option<&str>,
        style: &Style,
    ) -> Result<(), FormatError> {
        let unit = self.unit(style);
        let config = match (self.config()?, value) {
            (Some(config), _) => config,
            (None, None) => return Ok(()),
            (None, Some(_)) => {
                let at = self.insert_position("[CONFIG]");
                for (i, text) in ["[CONFIG]", "{", "}"].into_iter().enumerate() {
                    self.insert(at + i, format!("{unit}{text}"));
                }
                self.existing_config()?
            }
        };
        let targets: Vec<usize> = (0..config.entries.len())
            .filter(|&i| config.entries[i].guid == Some(guid))
            .collect();
        let Some(value) = value.filter(|_| targets.is_empty()) else {
            return self.set_entries(&config, &targets, value, style);
        };
        // New entry at the end: no entry after it reads its switch.
        let sep = self.config_sep(&config, style);
        let (i2, i3) = (unit.repeat(2), unit.repeat(3));
        let mut texts = vec![format!("{i2}CONFIG_GUID {guid}"), format!("{i2}{{")];
        if let Some(label) = label {
            texts.push(format!("{i3}CONFIG_LABEL{sep}{label}"));
        }
        texts.push(format!("{i3}CONFIG_ENABLE{sep}TRUE"));
        texts.push(format!("{i3}CONFIG_VALUE{sep}{value}"));
        texts.push(format!("{i2}}}"));
        for (i, text) in texts.into_iter().enumerate() {
            self.insert(config.close + i, text);
        }
        Ok(())
    }

    /// Enables (with `value`) or disables the entries `targets`. An entry after them that reads the switch of the
    /// entries before gets the switch it read so far written out.
    fn set_entries(
        &mut self,
        before: &Config,
        targets: &[usize],
        value: Option<&str>,
        style: &Style,
    ) -> Result<(), FormatError> {
        let original = before.incoming();
        let state = switch(value.is_some());
        for &target in targets {
            let config = self.existing_config()?;
            let entry = &config.entries[target];
            for &(k, enable) in &entry.body {
                let text = &self.lines[k].text;
                match (enable, value) {
                    (Some(_), _) => self.lines[k].text = replace_args(text, state),
                    (None, Some(v)) => self.lines[k].text = replace_args(text, v),
                    (None, None) => {}
                }
            }
            if let Some(v) = value
                && entry.body.iter().all(|(_, enable)| enable.is_some())
            {
                let sep = self.config_sep(&config, style);
                let indent = if entry.close > entry.open + 1 {
                    indent_of(&self.lines[entry.close - 1].text).to_string()
                } else {
                    indent_of(&self.lines[entry.open].text).to_string() + &self.unit(style)
                };
                self.insert(entry.close, format!("{indent}CONFIG_VALUE{sep}{v}"));
            }
            let config = self.existing_config()?;
            let entry = &config.entries[target];
            if entry.depends_on_incoming() {
                self.insert_like(entry.body[0].0, "CONFIG_ENABLE", state);
            }
        }
        loop {
            let config = self.existing_config()?;
            let incoming = config.incoming();
            let Some(i) = (0..config.entries.len()).find(|&i| {
                !targets.contains(&i)
                    && incoming[i] != original[i]
                    && config.entries[i].depends_on_incoming()
            }) else {
                return Ok(());
            };
            let at = config.entries[i].body[0].0;
            self.insert_like(at, "CONFIG_ENABLE", switch(original[i]));
        }
    }
}

/// A `CONFIG_GUID` entry of the `[CONFIG]` block of an object as stored ([`ObjectBlock::config_entries`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectConfigEntry {
    /// `CONFIG_GUID`.
    pub guid: u32,
    /// `CONFIG_LABEL` (only read by the editor of the original).
    pub label: Option<String>,
    /// Text of the last `CONFIG_VALUE` of the entry.
    pub value: Option<String>,
    /// The switch when that value is read, as the run time reads it (see [`super::parse_object_config`]: it carries
    /// over from the entries before); without a value the switch at the end of the entry.
    pub enabled: bool,
}

impl ObjectBlock {
    /// The entries of the `[CONFIG]` block in file order (entries without a numeric `CONFIG_GUID` are left out),
    /// with the texts as stored. Empty without a `[CONFIG]` block or if the object does not parse.
    pub fn config_entries(&self) -> Vec<ObjectConfigEntry> {
        let mut bytes = Vec::new();
        write_lines(&self.lines, &mut bytes);
        let Ok(nodes) = parse_blocks(&decode_cp1252(&bytes)) else {
            return Vec::new();
        };
        let Some(config) = nodes.first().and_then(|object| object.child("[CONFIG]")) else {
            return Vec::new();
        };
        let mut active = false;
        let mut out = Vec::new();
        for entry in config.children_named("CONFIG_GUID") {
            let Ok(guid) = entry.parse_arg::<u32>(0) else {
                continue;
            };
            let mut label = None;
            let mut value = None;
            let mut enabled_at_value = None;
            for line in entry.children() {
                let arg = line.arg(0).map(|v| v.as_str().to_string());
                match line.name().to_ascii_uppercase().as_str() {
                    "CONFIG_LABEL" => label = arg,
                    "CONFIG_ENABLE" => active = enable_state(arg.as_deref()),
                    "CONFIG_VALUE" => {
                        value = arg;
                        enabled_at_value = Some(active);
                    }
                    _ => {}
                }
            }
            out.push(ObjectConfigEntry {
                guid,
                label,
                value,
                enabled: enabled_at_value.unwrap_or(active),
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::tests::SAMPLE;
    use super::*;

    #[test]
    fn round_trip_keeps_every_byte() {
        let cases: [&[u8]; 6] = [
            SAMPLE.as_bytes(),
            b"WORLDFILE V1.08e\n[AREA]\n{\n\tAREA_NAME \"Geb\xE4ude\"\n}",
            b"A\r\n\r\n  B \t x  \r\n\rC\r\r\n",
            b"",
            b"\n\n",
            b"[OBJECT]\r\n{\r\n}\r\n[OBJECT] { OBJ_GUID 1 }\r\n[OBJECT]\r\n{\r\n",
        ];
        for bytes in cases {
            assert_eq!(WldFile::parse(bytes).to_bytes(), bytes);
        }
    }

    /// The head of `[2players]-battlebeach.wld` (before its first object), as the original editor wrote it.
    const BATTLEBEACH_HEAD: &str = "WORLDFILE V1.08e\r\n\r\n[TERRAIN]\r\n{\r\n\
        \tTERRAIN_DIM_X 64\r\n\tTERRAIN_DIM_Z 64\r\n\tTERRAIN_SIZE_X 128\r\n\tTERRAIN_SIZE_Z 128\r\n\r\n\
        \tLIGHT_POSITION 800.000000 400.000000 -1300.000000\r\n\tLIGHT_COLOR 255 241 193\r\n\tLIGHT_INTENSITY 20\r\n\r\n\
        \tWATER_LEVEL 0.000000\r\n\tWATER_USETEXTURE 1\r\n\tWATER_BASE_TEXTUREGUID 34\r\n\
        \tWATER_REFRACTION_TEXTUREGUID 35\r\n\tWATER_TEXTURETILING 8\r\n\tWATER_MAXDEPTH 500\r\n\
        \tWATER_MINALPHA 0\r\n\tWATER_MAXALPHA 250\r\n\r\n\tPATH_NORMAL 0.700000\r\n\r\n\
        \tBUILD_AREA_NORMAL 0.000000\r\n\r\n\tCHUNK_SIZE 16\r\n\tTEXTURE_BASE_XSIZE 8\r\n\tTEXTURE_BASE_YSIZE 8\r\n\
        \tTEXTURE_ALPHA_XSIZE 32\r\n\tTEXTURE_ALPHA_YSIZE 32\r\n\tTEXTURE_TILING 4\r\n}\r\n\
        [LIGHT]\r\n{\r\n\tLIGHT_POSITION 800.000000 400.000000 -1300.000000\r\n\tLIGHT_COLOR 255 241 193\r\n\
        \tLIGHT_INTENSITY 40\r\n}\r\n\
        [SHADOW]\r\n{\r\n\tSHADOW_LIGHT_POSITION 400.000000 1300.000000 -400.000000\r\n\tSHADOW_INTENSITY 128\r\n}\r\n\
        [FOG]\r\n{\r\n\tFOG_COLOR 0 0 0\r\n\tFOG_START 2000.000000\r\n\tFOG_END 2500.000000\r\n}\r\n";

    #[test]
    fn a_new_world_file_has_the_layout_of_the_original_files() {
        let terrain = TerrainParams {
            dim_x: 64,
            dim_z: 64,
            size_x: 128.0,
            size_z: 128.0,
            light_position: [800.0, 400.0, -1300.0],
            light_color: [255, 241, 193],
            light_intensity: 20,
            water_level: 0.0,
            water_use_texture: true,
            water_base_texture: 34,
            water_refraction_texture: 35,
            water_texture_tiling: 8,
            water_max_depth: 500,
            water_min_alpha: 0,
            water_max_alpha: 250,
            path_normal: 0.7,
            chunk_size: 16,
            texture_base_size: [8, 8],
            texture_alpha_size: [32, 32],
            texture_tiling: 4,
        };
        let light = ObjectLight {
            position: [800.0, 400.0, -1300.0],
            color: [255, 241, 193],
            intensity: 40,
        };
        let shadow = ShadowParams {
            light_position: [400.0, 1300.0, -400.0],
            intensity: 128,
        };
        let fog = FogParams {
            color: [0, 0, 0],
            start: Some(2000.0),
            end: Some(2500.0),
        };

        let file = WldFile::new(&terrain, &light, &shadow, &fog);

        assert_eq!(text(&file), BATTLEBEACH_HEAD);
        let world = file.runtime().unwrap();
        assert_eq!(world.terrain, terrain);
        assert_eq!(world.light, Some(light));
        assert_eq!(world.shadow, Some(shadow));
        assert_eq!(world.fog, Some(fog));
        assert!(world.areas.is_empty() && world.cameras.is_empty());
        assert_eq!(file.object_count(), 0);
    }

    #[test]
    fn runtime_view_equals_the_reader() {
        let file = WldFile::parse(SAMPLE.as_bytes());
        let world = parse_world(SAMPLE).unwrap();
        assert_eq!(file.runtime().unwrap(), world);
        assert_eq!(file.object_count(), 2);
        assert_eq!(file.object(0).unwrap(), world.objects[0]);
        assert_eq!(file.object(1).unwrap().name.as_deref(), Some("start red"));
    }

    fn text(file: &WldFile) -> String {
        decode_cp1252(&file.to_bytes())
    }

    #[test]
    fn move_rotate_and_owner_rewrite_only_their_lines() {
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        file.set_object_position(0, [100.5, 7.25, -3.0]);
        file.set_object_rotation_y(0, -1.25);
        file.set_object_color(0, 3);
        let expected = SAMPLE
            .replace(
                "\tOBJ_POSITION 3776.000000 50.000000 1600.000000\r\n",
                "\tOBJ_POSITION 100.500000 7.250000 -3.000000\r\n",
            )
            .replace("\tOBJ_YROT 5.170056\r\n", "\tOBJ_YROT -1.250000\r\n")
            .replace("\tOBJ_COLOR 8\r\n", "\tOBJ_COLOR 3\r\n");
        assert_eq!(text(&file), expected);
        let moved = file.object(0).unwrap();
        assert_eq!(moved.position, [100.5, 7.25, -3.0]);
        assert_eq!((moved.rotation[1], moved.color), (-1.25, Some(3)));
    }

    #[test]
    fn missing_keys_are_inserted_in_the_order_of_the_original_editor() {
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        file.set_object_color(1, 2);
        file.set_object_rotation_y(1, 1.5);
        let expected = SAMPLE.replace(
            "\tOBJ_NAME \"Start Red\"\r\n}\r\n",
            "\tOBJ_NAME \"Start Red\"\r\n\tOBJ_YROT 1.500000\r\n\tOBJ_COLOR 2\r\n}\r\n",
        );
        assert_eq!(text(&file), expected);
        assert_eq!(file.object(1).unwrap().color, Some(2));
    }

    #[test]
    fn removing_drops_the_block_and_restoring_brings_it_back() {
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        let removed = file.remove_object(0);
        let start = SAMPLE.find("[OBJECT]").unwrap();
        let end = SAMPLE.rfind("[OBJECT]").unwrap();
        assert_eq!(
            text(&file),
            format!("{}{}", &SAMPLE[..start], &SAMPLE[end..])
        );
        assert_eq!(
            (file.object_count(), file.object(0).unwrap().guid),
            (1, 4200)
        );
        assert_eq!(file.restore_object(removed), 0);
        assert_eq!(text(&file), SAMPLE);
    }

    #[test]
    fn new_objects_are_written_like_the_objects_of_the_file() {
        let new = NewObject {
            guid: 3500,
            position: [10.0, 20.0, 30.0],
            rotation_y: 0.5,
            color: 8,
        };
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        assert_eq!(file.add_object(&new), 2);
        let block = "[OBJECT]\r\n{\r\n\tOBJ_GUID 3500\r\n\tOBJ_POSITION 10.000000 20.000000 30.000000\r\n\
             \tOBJ_XROT 0.000000\r\n\tOBJ_YROT 0.500000\r\n\tOBJ_ZROT 0.000000\r\n\tOBJ_COLOR 8\r\n\
             \tOBJ_STAND_ON 0\r\n}\r\n";
        assert_eq!(text(&file), format!("{SAMPLE}{block}"));
        let added = file.object(2).unwrap();
        assert_eq!((added.guid, added.position), (3500, [10.0, 20.0, 30.0]));
        file.remove_object(2);
        assert_eq!(text(&file), SAMPLE);

        // Other style: LF, two spaces, no OBJ_STAND_ON, no final line break, a block after the objects.
        let other = "WORLDFILE V1\n[OBJECT]\n{\n  OBJ_GUID 1\n  OBJ_POSITION 0 0 0\n}\n[FOG]\n{\n}";
        let mut file = WldFile::parse(other.as_bytes());
        file.add_object(&new);
        let expected = "WORLDFILE V1\n[OBJECT]\n{\n  OBJ_GUID 1\n  OBJ_POSITION 0 0 0\n}\n[OBJECT]\n{\n  \
             OBJ_GUID 3500\n  OBJ_POSITION 10.000000 20.000000 30.000000\n  OBJ_XROT 0.000000\n  \
             OBJ_YROT 0.500000\n  OBJ_ZROT 0.000000\n  OBJ_COLOR 8\n}\n[FOG]\n{\n}";
        assert_eq!(text(&file), expected);

        // The last item of a file without a final line break.
        let last = "[OBJECT]\n{\n  OBJ_GUID 1\n  OBJ_POSITION 0 0 0\n}";
        let mut file = WldFile::parse(last.as_bytes());
        file.add_object(&new);
        assert!(text(&file).starts_with(&format!("{last}\n[OBJECT]\n")));
        assert!(text(&file).ends_with("OBJ_COLOR 8\n}"));
        let removed = file.remove_object(1);
        assert_eq!(text(&file), last);
        file.restore_object(removed);
        file.remove_object(0);
        file.remove_object(0);
        assert_eq!(text(&file), "");
    }

    #[test]
    fn a_duplicate_copies_every_line_but_the_script_name() {
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        assert_eq!(file.duplicate_object(1, [5.0, 6.5, 7.0]), 2);
        assert_eq!(file.duplicate_object(0, [1.0, 2.0, 3.0]), 3);
        let start = SAMPLE.find("[OBJECT]").unwrap();
        let end = SAMPLE.rfind("[OBJECT]").unwrap();
        let first = SAMPLE[start..end].replace(
            "\tOBJ_POSITION 3776.000000 50.000000 1600.000000\r\n",
            "\tOBJ_POSITION 1.000000 2.000000 3.000000\r\n",
        );
        let copy_of_second = "[OBJECT]\r\n{\r\n\tOBJ_GUID 4200\r\n\tOBJ_POSITION 5.000000 6.500000 7.000000\r\n}\r\n";
        assert_eq!(text(&file), format!("{SAMPLE}{copy_of_second}{first}"));
        assert_eq!(file.object(2).unwrap().name, None);
        file.remove_object(3);
        file.remove_object(2);
        assert_eq!(text(&file), SAMPLE);

        // The last item of a file without a final line break.
        let last = "[OBJECT]\n{\n  OBJ_GUID 1\n  OBJ_NAME \"a\"\n  OBJ_POSITION 0 0 0\n}";
        let mut file = WldFile::parse(last.as_bytes());
        file.duplicate_object(0, [1.0, 0.0, 0.0]);
        assert_eq!(
            text(&file),
            format!(
                "{last}\n[OBJECT]\n{{\n  OBJ_GUID 1\n  OBJ_POSITION 1.000000 0.000000 0.000000\n}}"
            )
        );
        file.remove_object(1);
        assert_eq!(text(&file), last);
    }

    #[test]
    fn a_file_without_objects_gets_the_style_of_the_shipped_files() {
        let mut file = WldFile::parse(b"WORLDFILE V1.08e\r\n");
        file.add_object(&NewObject {
            guid: 4200,
            position: [1.0, 2.0, 3.0],
            rotation_y: 0.0,
            color: 0,
        });
        assert_eq!(
            text(&file),
            "WORLDFILE V1.08e\r\n[OBJECT]\r\n{\r\n\tOBJ_GUID 4200\r\n\tOBJ_POSITION 1.000000 2.000000 3.000000\r\n\
             \tOBJ_XROT 0.000000\r\n\tOBJ_YROT 0.000000\r\n\tOBJ_ZROT 0.000000\r\n\tOBJ_COLOR 0\r\n\
             \tOBJ_STAND_ON 0\r\n}\r\n"
        );
    }

    #[test]
    fn config_values_are_set_added_and_reset() {
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        // Entry without CONFIG_ENABLE: the switch is off, so it is written out.
        file.set_object_config(0, 26, "5000", Some("unused"))
            .unwrap();
        let mut expected = SAMPLE.replace(
            "\t\t\tCONFIG_VALUE\t\"7000\"\r\n",
            "\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"5000\"\r\n",
        );
        assert_eq!(text(&file), expected);
        assert_eq!(file.object(0).unwrap().config, BTreeMap::from([(26, 5000)]));

        file.set_object_config(0, 14, "250", Some("Hit Points"))
            .unwrap();
        expected = expected.replace(
            "\t\t}\r\n\t}\r\n}\r\n[OBJECT]",
            "\t\t}\r\n\t\tCONFIG_GUID 14\r\n\t\t{\r\n\t\t\tCONFIG_LABEL\t\"Hit Points\"\r\n\
             \t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"250\"\r\n\t\t}\r\n\t}\r\n}\r\n[OBJECT]",
        );
        assert_eq!(text(&file), expected);

        file.reset_object_config(0, 26).unwrap();
        expected = expected.replace(
            "\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"5000\"",
            "\t\t\tCONFIG_ENABLE\tFALSE\r\n\t\t\tCONFIG_VALUE\t\"5000\"",
        );
        assert_eq!(text(&file), expected);
        assert_eq!(file.object(0).unwrap().config, BTreeMap::from([(14, 250)]));
        // Resetting a property without an entry changes nothing.
        file.reset_object_config(0, 99).unwrap();
        file.reset_object_config(1, 99).unwrap();
        assert_eq!(text(&file), expected);

        // Object without [CONFIG].
        file.set_object_config(1, 24, "300", None).unwrap();
        expected = expected.replace(
            "\tOBJ_NAME \"Start Red\"\r\n}",
            "\tOBJ_NAME \"Start Red\"\r\n\t[CONFIG]\r\n\t{\r\n\t\tCONFIG_GUID 24\r\n\t\t{\r\n\
             \t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"300\"\r\n\t\t}\r\n\t}\r\n}",
        );
        assert_eq!(text(&file), expected);
        assert_eq!(file.object(1).unwrap().config, BTreeMap::from([(24, 300)]));
    }

    // The switch CONFIG_ENABLE carries over to the next entries (`parse_object_config`).
    #[test]
    fn config_edits_keep_the_switch_of_the_following_entries() {
        let object = |entries: &str| {
            format!("[OBJECT]\n{{\nOBJ_GUID 1\nOBJ_POSITION 0 0 0\n[CONFIG]\n{{\n{entries}}}\n}}\n")
        };
        let mut file = WldFile::parse(
            object(
                "CONFIG_GUID 24\n{\nCONFIG_ENABLE TRUE\nCONFIG_VALUE \"500\"\n}\n\
                 CONFIG_GUID 25\n{\nCONFIG_VALUE \"9\"\n}\n\
                 CONFIG_GUID 26\n{\nCONFIG_ENABLE FALSE\nCONFIG_VALUE \"9\"\n}\n\
                 CONFIG_GUID 14\n{\nCONFIG_VALUE \"7\"\n}\n",
            )
            .as_bytes(),
        );
        assert_eq!(
            file.object(0).unwrap().config,
            BTreeMap::from([(24, 500), (25, 9)])
        );
        file.reset_object_config(0, 24).unwrap();
        file.set_object_config(0, 26, "8", None).unwrap();
        assert_eq!(
            text(&file),
            object(
                "CONFIG_GUID 24\n{\nCONFIG_ENABLE FALSE\nCONFIG_VALUE \"500\"\n}\n\
                 CONFIG_GUID 25\n{\nCONFIG_ENABLE TRUE\nCONFIG_VALUE \"9\"\n}\n\
                 CONFIG_GUID 26\n{\nCONFIG_ENABLE TRUE\nCONFIG_VALUE \"8\"\n}\n\
                 CONFIG_GUID 14\n{\nCONFIG_ENABLE FALSE\nCONFIG_VALUE \"7\"\n}\n"
            )
        );
        assert_eq!(
            file.object(0).unwrap().config,
            BTreeMap::from([(25, 9), (26, 8)])
        );
    }

    #[test]
    fn config_text_must_fit_in_quotation_marks_and_cp1252() {
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        assert!(file.set_object_config(0, 14, "1\"2", None).is_err());
        assert!(file.set_object_config(0, 14, "1", Some("a\r\nb")).is_err());
        assert!(file.set_object_config(0, 14, "\u{4E2D}", None).is_err());
        assert_eq!(text(&file), SAMPLE);
    }

    #[test]
    fn terrain_values_rewrite_their_line_and_missing_keys_are_appended() {
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        let before = file.terrain_block().unwrap();
        file.set_terrain_value("WATER_LEVEL", "25.500000").unwrap();
        file.set_terrain_value("path_normal", "0.500000").unwrap();
        let expected = SAMPLE
            .replace(
                "\tWATER_LEVEL -10.000000\r\n",
                "\tWATER_LEVEL 25.500000\r\n",
            )
            .replace("\tPATH_NORMAL 0.700000\r\n", "\tPATH_NORMAL 0.500000\r\n");
        assert_eq!(text(&file), expected);
        let terrain = file.runtime().unwrap().terrain;
        assert_eq!((terrain.water_level, terrain.path_normal), (25.5, 0.5));

        // A key the block does not have yet goes before its closing brace, indented like the keys.
        let mut file = WldFile::parse(b"WORLDFILE V1.08e\r\n[TERRAIN]\r\n{\r\n\tTERRAIN_DIM_X 16\r\n\tTERRAIN_DIM_Z 16\r\n}\r\n[OBJECT]\r\n{\r\n\tOBJ_GUID 1\r\n\tOBJ_POSITION 0 0 0\r\n}\r\n");
        file.set_terrain_value("WATER_MAXDEPTH", "300").unwrap();
        assert_eq!(
            text(&file),
            "WORLDFILE V1.08e\r\n[TERRAIN]\r\n{\r\n\tTERRAIN_DIM_X 16\r\n\tTERRAIN_DIM_Z 16\r\n\tWATER_MAXDEPTH 300\r\n}\r\n[OBJECT]\r\n{\r\n\tOBJ_GUID 1\r\n\tOBJ_POSITION 0 0 0\r\n}\r\n"
        );
        assert_eq!(file.object(0).unwrap().guid, 1);

        // Undo: the block from before puts the bytes back.
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        file.set_terrain_value("WATER_LEVEL", "1.000000").unwrap();
        file.set_terrain_value("WATER_NEW_KEY", "1").unwrap();
        file.replace_terrain_block(before);
        assert_eq!(text(&file), SAMPLE);
    }

    #[test]
    fn terrain_values_need_a_terrain_block_and_a_word() {
        let mut file = WldFile::parse(b"WORLDFILE V1.08e\r\n[FOG]\r\n{\r\n}\r\n");
        assert!(file.terrain_block().is_none());
        assert!(file.set_terrain_value("WATER_LEVEL", "1.0").is_err());
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        assert!(file.set_terrain_value("WATER_LEVEL", "1 2").is_err());
        assert!(file.set_terrain_value("WATER_LEVEL", "").is_err());
        assert_eq!(text(&file), SAMPLE);
    }

    #[test]
    fn undo_by_keeping_the_block() {
        let mut file = WldFile::parse(SAMPLE.as_bytes());
        let before = file.object_block(0).clone();
        file.set_object_position(0, [1.0, 2.0, 3.0]);
        file.set_object_config(0, 14, "1", None).unwrap();
        assert_ne!(text(&file), SAMPLE);
        file.replace_object_block(0, before);
        assert_eq!(text(&file), SAMPLE);
    }

    #[test]
    fn config_entries_give_the_stored_texts_with_the_switch_of_the_run_time() {
        // Entry 25 has no switch of its own: it reads the switch of 24 (off); 26 is on.
        let text = "[OBJECT]\r\n{\r\n\tOBJ_GUID 1\r\n\t[CONFIG]\r\n\t{\r\n\t\tCONFIG_GUID 24\r\n\t\t{\r\n\t\t\tCONFIG_LABEL\t\"Ertrag Nahrung\"\r\n\t\t\tCONFIG_ENABLE\tFALSE\r\n\t\t\tCONFIG_VALUE\t\"0\"\r\n\t\t}\r\n\t\tCONFIG_GUID 25\r\n\t\t{\r\n\t\t\tCONFIG_VALUE\t\"9\"\r\n\t\t}\r\n\t\tCONFIG_GUID 26\r\n\t\t{\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"Mittel\"\r\n\t\t}\r\n\t}\r\n}\r\n";
        let file = WldFile::parse(text.as_bytes());
        let entry = |guid, label: Option<&str>, value: &str, enabled| ObjectConfigEntry {
            guid,
            label: label.map(str::to_string),
            value: Some(value.to_string()),
            enabled,
        };
        assert_eq!(
            file.object_block(0).config_entries(),
            [
                entry(24, Some("Ertrag Nahrung"), "0", false),
                entry(25, None, "9", false),
                entry(26, None, "Mittel", true),
            ]
        );
        let plain = WldFile::parse(SAMPLE.as_bytes());
        assert_eq!(plain.object_block(1).config_entries(), []);
    }
}
