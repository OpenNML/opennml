//! Lossless line model of the brace text formats (grammar of [`crate::text`]): every line keeps its text
//! (cp1252 decoded) and its line ending, and a tree of statements and blocks points at the lines. Writing
//! returns the input byte for byte; edits replace, insert or remove whole lines and keep the notation of the
//! untouched part.
//!
//! Each line holds at most one statement, or a lone `{` or `}` (like the game's line reader expects). Other
//! layouts, for example `A { B 1 }` on one line, are rejected.
//!
//! `.lvl` uses the whole [`TextDoc`]; `.wld` uses only the lines ([`split_lines`], [`write_lines`]) and
//! [`format_value`], since it edits its large object list block by block and accepts any layout.

use std::ops::Range;

use crate::FormatError;
use crate::abl::LineEnd;
use crate::error::syntax;
use crate::text::{Node, Value, decode_cp1252, encode_cp1252, parse_blocks};

/// A line: text without the line ending, and the line ending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub text: String,
    pub end: LineEnd,
}

/// Splits bytes into lines at `\n` and `\r\n`, like [`str::lines`] in [`parse_blocks`]: a lone `\r` stays in the
/// text. Never fails.
pub(crate) fn split_lines(bytes: &[u8]) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let (text_end, end) = if i > start && bytes[i - 1] == b'\r' {
                (i - 1, LineEnd::CrLf)
            } else {
                (i, LineEnd::Lf)
            };
            lines.push(Line {
                text: decode_cp1252(&bytes[start..text_end]),
                end,
            });
            start = i + 1;
        }
    }
    if start < bytes.len() {
        lines.push(Line {
            text: decode_cp1252(&bytes[start..]),
            end: LineEnd::None,
        });
    }
    lines
}

/// Writes lines (cp1252 and their endings); the inverse of [`split_lines`].
pub(crate) fn write_lines(lines: &[Line], out: &mut Vec<u8>) {
    for line in lines {
        out.extend_from_slice(&encode_cp1252(&line.text));
        out.extend_from_slice(line.end.bytes());
    }
}

/// A statement: key and arguments on line `line` (index into the lines), optionally a block.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Element {
    pub line: usize,
    pub key: Value,
    pub args: Vec<Value>,
    pub block: Option<Block>,
}

/// A `{ ... }` block: lines of the braces and the statements inside.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    pub open: usize,
    pub close: usize,
    pub children: Vec<Element>,
}

impl Element {
    pub fn name(&self) -> &str {
        self.key.as_str()
    }

    pub fn children(&self) -> &[Element] {
        self.block.as_ref().map_or(&[], |b| &b.children)
    }

    /// First child with this key (ASCII case ignored, like [`Node::child`]).
    pub fn child(&self, key: &str) -> Option<&Element> {
        self.children()
            .iter()
            .find(|e| e.name().eq_ignore_ascii_case(key))
    }

    pub fn children_named<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children()
            .iter()
            .filter(move |e| e.name().eq_ignore_ascii_case(key))
    }

    /// First argument as text.
    pub fn arg_str(&self) -> Option<&str> {
        self.args.first().map(Value::as_str)
    }

    /// Lines from the key line to the closing brace.
    pub fn span(&self) -> Range<usize> {
        self.line..self.block.as_ref().map_or(self.line, |b| b.close) + 1
    }

    /// The statement as a [`Node`] of [`parse_blocks`] (same line numbers, counted from 1).
    pub fn to_node(&self) -> Node {
        Node {
            key: self.key.clone(),
            args: self.args.clone(),
            children: self
                .block
                .as_ref()
                .map(|b| b.children.iter().map(Element::to_node).collect()),
            line: self.line + 1,
        }
    }
}

/// How a new value is written if the line has no value yet to take the notation from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Quote {
    Word,
    Str,
}

/// A text file as lines plus its statement tree.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextDoc {
    lines: Vec<Line>,
    roots: Vec<Element>,
}

impl TextDoc {
    /// Splits the bytes at `\n` and `\r\n` (like [`str::lines`] in [`parse_blocks`]; a lone `\r` stays in the
    /// text) and builds the tree.
    pub fn parse(bytes: &[u8]) -> Result<Self, FormatError> {
        Self::from_lines(split_lines(bytes))
    }

    fn from_lines(lines: Vec<Line>) -> Result<Self, FormatError> {
        let roots = build_tree(&lines)?;
        Ok(TextDoc { lines, roots })
    }

    /// The file; byte-identical to the input of [`TextDoc::parse`] as long as nothing was changed.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_lines(&self.lines, &mut out);
        out
    }

    pub fn roots(&self) -> &[Element] {
        &self.roots
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The top-level statements as [`Node`]s, equal to [`parse_blocks`] of the text.
    pub fn nodes(&self) -> Vec<Node> {
        self.roots.iter().map(Element::to_node).collect()
    }

    /// Line ending for new lines: that of the first line, CRLF without one.
    pub fn default_end(&self) -> LineEnd {
        self.lines
            .first()
            .map(|l| l.end)
            .filter(|&e| e != LineEnd::None)
            .unwrap_or(LineEnd::CrLf)
    }

    /// Leading white space of a line.
    pub fn indent(&self, line: usize) -> &str {
        let text = &self.lines[line].text;
        &text[..text.len() - text.trim_start().len()]
    }

    /// Replaces the value (all arguments) of the statement on `line` with `value`. Indentation, key, the white space
    /// after the key and white space at the end of the line stay; the value is quoted if the old first argument was,
    /// without an old argument as `quote` says.
    pub fn set_value(&mut self, line: usize, value: &str, quote: Quote) -> Result<(), FormatError> {
        self.lines[line].text = with_value(&self.lines[line].text, value, quote)?;
        self.rebuild()
    }

    /// Inserts lines before line `at` (`at` = number of lines: at the end). A last line without line ending before
    /// the insertion point gets the default ending; inserted lines in front of others always end.
    pub fn insert_lines(&mut self, at: usize, mut new: Vec<Line>) -> Result<(), FormatError> {
        let end = self.default_end();
        if at > 0 && self.lines[at - 1].end == LineEnd::None {
            self.lines[at - 1].end = end;
        }
        if at < self.lines.len()
            && let Some(last) = new.last_mut()
            && last.end == LineEnd::None
        {
            last.end = end;
        }
        self.lines.splice(at..at, new);
        self.rebuild()
    }

    /// Copies lines (text and ending).
    pub fn copy_lines(&self, range: Range<usize>) -> Vec<Line> {
        self.lines[range].to_vec()
    }

    pub fn remove_lines(&mut self, range: Range<usize>) -> Result<(), FormatError> {
        self.lines.drain(range);
        self.rebuild()
    }

    /// New line with the default ending.
    pub fn new_line(&self, text: String) -> Line {
        Line {
            text,
            end: self.default_end(),
        }
    }

    fn rebuild(&mut self) -> Result<(), FormatError> {
        self.roots = build_tree(&self.lines)?;
        Ok(())
    }
}

/// The statement line `text` with `value` in place of its arguments: indentation, key, the white space after the
/// key and white space at the end of the line stay. The value is quoted if the old first argument was, without an
/// old argument as `quote` says.
pub(crate) fn with_value(text: &str, value: &str, quote: Quote) -> Result<String, FormatError> {
    let body_start = text.len() - text.trim_start().len();
    let key_len = text[body_start..]
        .find(|c: char| c.is_whitespace() || c == '"')
        .unwrap_or(text.len() - body_start);
    let key_end = body_start + key_len;
    let rest = &text[key_end..];
    let args_start = key_end + (rest.len() - rest.trim_start().len());
    let args_end = text.trim_end().len().max(args_start);
    let quote = match text[args_start..args_end].chars().next() {
        None => quote,
        Some('"') => Quote::Str,
        Some(_) => Quote::Word,
    };
    let separator = if args_start == key_end { " " } else { "" };
    Ok(format!(
        "{}{separator}{}{}",
        &text[..args_start],
        format_value(value, quote)?,
        &text[args_end..]
    ))
}

/// `value` as one token of the grammar (in quotation marks for [`Quote::Str`]); it must be representable in
/// cp1252.
pub(crate) fn format_value(value: &str, quote: Quote) -> Result<String, FormatError> {
    let quoted = quote == Quote::Str;
    let bad_char = |c: char| {
        matches!(c, '"' | '\r' | '\n') || (!quoted && (c.is_whitespace() || matches!(c, '{' | '}')))
    };
    if (!quoted && value.is_empty()) || value.chars().any(bad_char) {
        return Err(FormatError::Invalid(format!(
            "\"{value}\" cannot be written as a value"
        )));
    }
    if decode_cp1252(&encode_cp1252(value)) != value {
        return Err(FormatError::Invalid(format!(
            "\"{value}\" is not representable in Windows-1252"
        )));
    }
    Ok(if quoted {
        format!("\"{value}\"")
    } else {
        value.to_string()
    })
}

/// Builds the statement tree; `{` attaches a block to the last statement of the same level, like
/// [`parse_blocks`].
fn build_tree(lines: &[Line]) -> Result<Vec<Element>, FormatError> {
    let mut stack: Vec<Vec<Element>> = vec![Vec::new()];
    let mut opens: Vec<usize> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let line_no = i + 1;
        let t = line.text.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("//") {
            continue;
        }
        match t {
            "{" => {
                let level = stack.last().unwrap();
                if level.last().is_none_or(|e| e.block.is_some()) {
                    return Err(syntax(line_no, "\"{\" without preceding key"));
                }
                stack.push(Vec::new());
                opens.push(i);
            }
            "}" => {
                if stack.len() == 1 {
                    return Err(syntax(line_no, "\"}\" without opening brace"));
                }
                let children = stack.pop().unwrap();
                let open = opens.pop().unwrap();
                stack.last_mut().unwrap().last_mut().unwrap().block = Some(Block {
                    open,
                    close: i,
                    children,
                });
            }
            _ => {
                let mut nodes = parse_blocks(&line.text).map_err(|_| {
                    syntax(line_no, "statement and brace on one line are not supported")
                })?;
                match (nodes.pop(), nodes.is_empty()) {
                    (Some(node), true) if node.children.is_none() => {
                        stack.last_mut().unwrap().push(Element {
                            line: i,
                            key: node.key,
                            args: node.args,
                            block: None,
                        });
                    }
                    _ => {
                        return Err(syntax(
                            line_no,
                            "statement and brace on one line are not supported",
                        ));
                    }
                }
            }
        }
    }
    if let Some(&open) = opens.last() {
        return Err(syntax(open + 1, "\"{\" is not closed"));
    }
    Ok(stack.pop().unwrap())
}
