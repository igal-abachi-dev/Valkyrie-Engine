//! A scene file as data: entities and, for each, lines of `key` and value. The format is
//! described on [`Document`].

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use valkyrie_core::{Error, Hasher64, StableId};
use valkyrie_ecs::Value;

/// The version of the file format, written on the first line.
pub const FORMAT: u32 = 1;
/// Lists nested deeper than this are refused.
const MAX_DEPTH: usize = 16;

/// The key of the line that makes an entity a copy of a prefab.
pub const PREFAB: &str = "prefab";

/// A value as written. Numbers keep their text, so saving a file changes nothing in them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Raw {
    /// A number or `true` or `false`, not yet read as any type.
    Word(String),
    /// `"text"`.
    Text(String),
    /// `@3f2a91c07be4d815`.
    Id(StableId),
    /// `[a, b]`.
    List(Vec<Raw>),
}

impl fmt::Display for Raw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Raw::Word(word) => f.write_str(word),
            Raw::Text(text) => Value::Text(text.clone()).fmt(f),
            Raw::Id(id) => write!(f, "@{id}"),
            Raw::List(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    item.fmt(f)?;
                }
                f.write_str("]")
            }
        }
    }
}

impl std::str::FromStr for Raw {
    type Err = Error;

    /// Reads one value as it is written in a file: `true`, `1.5`, `"text"`, `@3f2a91c07be4d815`
    /// or `[1, 2, 3]`.
    fn from_str(text: &str) -> Result<Self, Error> {
        let fix = "write a number, true, false, \"text\", @id or a [list]";
        match value(text, 0) {
            Ok((raw, rest)) if rest.trim().is_empty() => Ok(raw),
            Ok(_) => Err(Error::new("scene.syntax", format!("`{text}` is more than one value"), fix)),
            Err(message) => Err(Error::new("scene.syntax", message, fix)),
        }
    }
}

impl From<&Value> for Raw {
    fn from(value: &Value) -> Self {
        match value {
            Value::Text(text) => Raw::Text(text.clone()),
            Value::Id(id) => Raw::Id(*id),
            Value::List(items) => Raw::List(items.iter().map(Raw::from).collect()),
            other => Raw::Word(other.to_string()),
        }
    }
}

/// Which entity a block is about: its ID, or, to override something inside a prefab copy, the
/// copy's ID followed by IDs inside the prefab.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Path(pub Vec<StableId>);

impl Path {
    /// An entity of this file.
    pub fn of(id: StableId) -> Self {
        Path(vec![id])
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, id) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("/")?;
            }
            id.fmt(f)?;
        }
        Ok(())
    }
}

/// One line of a block: `Component.field = value`, a component without fields, `-Component`
/// (removed from a prefab copy) or `prefab = "path"`.
#[derive(Clone, Debug)]
pub struct Line {
    /// The value, for lines with `=`.
    pub value: Option<Raw>,
    /// Where it was read from, from 1; 0 for a line made by the program.
    pub line: u32,
}

/// Lines are equal when they say the same, wherever they stand.
impl PartialEq for Line {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}
impl Eq for Line {}

impl Line {
    /// A line made by the program.
    pub fn new(value: Option<Raw>) -> Self {
        Line { value, line: 0 }
    }
}

/// The block of one entity.
#[derive(Clone, Debug, Default)]
pub struct Block {
    /// By key.
    pub lines: BTreeMap<String, Line>,
    /// The line of its `entity` header.
    pub line: u32,
}

impl PartialEq for Block {
    fn eq(&self, other: &Self) -> bool {
        self.lines == other.lines
    }
}
impl Eq for Block {}

impl Block {
    /// Sets the line with this key.
    pub fn set(&mut self, key: &str, value: Option<Raw>) {
        self.lines.insert(key.to_string(), Line::new(value));
    }

    /// The value of a key that has one.
    pub fn value(&self, key: &str) -> Option<&Raw> {
        self.lines.get(key)?.value.as_ref()
    }

    /// The prefab this block is a copy of.
    pub fn prefab(&self) -> Option<&str> {
        match self.value(PREFAB)? {
            Raw::Text(path) => Some(path),
            _ => None,
        }
    }
}

/// A `.valk` file.
///
/// ```text
/// valk 1
///
/// entity 3f2a91c07be4d815
///
///   Body.mass = 1200.0
///
///   Mesh.asset = "cars/sedan"
///
///   Parked
///
///   Transform.position = [412.5, 0.0, -88.25]
///
/// ```
///
/// - The first line is `valk 1`. After it, `use Name 2` states the version of a component's
///   data when it is not 1.
/// - Blocks are sorted by ID and the lines of a block by key, with `prefab` first. A blank
///   line follows every line, so that plain `git merge` keeps unrelated changes apart.
/// - Values: numbers, `true`, `false`, `"text"`, `@id` and `[lists]`. A float is written with
///   the shortest text that reads back to the same bits, and `inf`, `-inf`, `nan:0x7fc00000`.
/// - There are no comments: they would be lost on the next save.
/// - A byte-order mark and Windows line ends are accepted and not written.
///
/// ```
/// use valkyrie_scene::Document;
///
/// let text = "valk 1\n\nentity 3f2a91c07be4d815\n\n  Body.mass = 1200.0\n\n";
/// let document = Document::parse("car.valk", text).expect("a valid scene");
/// assert_eq!(document.to_text(), text);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    /// The data version of components that are not at version 1.
    pub versions: BTreeMap<String, u32>,
    /// The blocks by entity.
    pub entities: BTreeMap<Path, Block>,
    /// The name of the file, for errors.
    pub file: FileName,
}

/// A file name that does not count when documents are compared.
#[derive(Clone, Debug, Default)]
pub struct FileName(pub String);

impl PartialEq for FileName {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for FileName {}

fn syntax(file: &str, line: u32, message: impl Into<String>, fix: impl Into<String>) -> Error {
    Error::new("scene.syntax", message, fix).at(file, line)
}

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic()) && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Reads one value from the start of `text`; returns it and the rest.
fn value(text: &str, depth: usize) -> Result<(Raw, &str), String> {
    let text = text.trim_start();
    if depth > MAX_DEPTH {
        return Err(format!("lists are nested more than {MAX_DEPTH} deep"));
    }
    if let Some(mut rest) = text.strip_prefix('[') {
        let mut items = Vec::new();
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix(']') {
                return Ok((Raw::List(items), after));
            }
            if !items.is_empty() {
                rest = rest.strip_prefix(',').ok_or("expected `,` or `]` in the list")?;
            }
            let (item, after) = value(rest, depth + 1)?;
            items.push(item);
            rest = after;
        }
    }
    if let Some(rest) = text.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '"' => return Ok((Raw::Text(out), &rest[at + 1..])),
                '\\' => {
                    let escape = chars.next().map(|(_, c)| c).ok_or("the text ends after `\\`")?;
                    out.push(match escape {
                        '"' => '"',
                        '\\' => '\\',
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        'u' => unicode(&mut chars)?,
                        other => return Err(format!("unknown escape `\\{other}`")),
                    });
                }
                c => out.push(c),
            }
        }
        return Err("the text has no closing quote".into());
    }
    let end = text.find([',', ']', ' ', '\t']).unwrap_or(text.len());
    let (word, rest) = text.split_at(end);
    if word.is_empty() {
        return Err("a value is missing".into());
    }
    if let Some(id) = word.strip_prefix('@') {
        let id = id.parse().map_err(|_| format!("`{word}` is not an ID: 16 hex digits after `@`"))?;
        return Ok((Raw::Id(id), rest));
    }
    if !is_word(word) {
        if word.len() == 16 && word.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("`{word}` is not a value; write an entity ID as @{word}"));
        }
        return Err(format!("`{word}` is not a value; put text in quotes"));
    }
    Ok((Raw::Word(word.to_string()), rest))
}

/// `true`, `false`, a number, `inf`, `-inf`, `NaN` or `nan:0x...`.
fn is_word(word: &str) -> bool {
    if let Some(bits) = word.strip_prefix("nan:0x") {
        return !bits.is_empty() && bits.len() <= 16 && bits.bytes().all(|b| b.is_ascii_hexdigit());
    }
    matches!(word, "true" | "false") || word.parse::<f64>().is_ok()
}

/// The `{1f}` of `\u{1f}`.
fn unicode(chars: &mut std::str::CharIndices<'_>) -> Result<char, String> {
    let bad = "write an escaped character as \\u{1f}";
    if chars.next().map(|c| c.1) != Some('{') {
        return Err(bad.into());
    }
    let mut digits = String::new();
    loop {
        match chars.next() {
            Some((_, '}')) => break,
            Some((_, c)) if c.is_ascii_hexdigit() && digits.len() < 6 => digits.push(c),
            _ => return Err(bad.into()),
        }
    }
    u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32).ok_or_else(|| bad.into())
}

fn path(text: &str) -> Option<Path> {
    let ids: Option<Vec<StableId>> = text.split('/').map(|part| part.parse().ok()).collect();
    ids.filter(|ids| ids.iter().all(|id| !id.is_none())).map(Path)
}

/// The key and value of a block line.
fn entry(text: &str) -> Result<(String, Option<Raw>), String> {
    let (key, rest) = match text.split_once('=') {
        Some((key, rest)) => (key.trim_end(), Some(rest)),
        None => (text, None),
    };
    let well_formed = match (key.split_once('.'), &rest) {
        (Some((component, field)), Some(_)) => is_name(component) && is_name(field),
        (None, Some(_)) => key == PREFAB,
        (None, None) => is_name(key.strip_prefix('-').unwrap_or(key)) && key != PREFAB,
        (Some(_), None) => false,
    };
    if !well_formed {
        return Err(format!("`{text}` is not `Component.field = value`, `Component` or `-Component`"));
    }
    let value = match rest {
        None => None,
        Some(rest) => {
            let (raw, tail) = value(rest, 0).map_err(|e| format!("{key}: {e}"))?;
            if !tail.trim().is_empty() {
                return Err(format!("{key}: unexpected `{}` after the value", tail.trim()));
            }
            if key == PREFAB && !matches!(raw, Raw::Text(_)) {
                return Err("prefab: give the path in quotes".into());
            }
            Some(raw)
        }
    };
    Ok((key.to_string(), value))
}

impl Document {
    /// Reads a scene. Every mistake is reported, each with its file and line.
    pub fn parse(file: &str, text: &str) -> Result<Document, Vec<Error>> {
        let mut document = Document { file: FileName(file.to_string()), ..Document::default() };
        let mut errors = Vec::new();
        let mut current: Option<Path> = None;
        let mut header = false;
        // After a bad `entity` header its lines are skipped, not blamed on the block before.
        let mut skipping = false;
        // Both sides of a merge conflict are there: only its markers are worth reporting.
        let mut conflicted = false;

        for (index, raw_line) in text.strip_prefix('\u{feff}').unwrap_or(text).lines().enumerate() {
            let number = index as u32 + 1;
            let line = raw_line.trim_end();
            if line.is_empty() {
                continue;
            }
            let mut fail = |message: String, fix: &str| errors.push(syntax(file, number, message, fix));
            if line.starts_with("<<<<<<<") || line.starts_with("=======") || line.starts_with(">>>>>>>") {
                fail("an unresolved merge conflict".into(), "keep one side and remove the markers");
                conflicted = !line.starts_with(">>>>>>>");
                continue;
            }
            if conflicted {
                continue;
            }
            if !header {
                header = true;
                match line.strip_prefix("valk ").and_then(|v| v.parse::<u32>().ok()) {
                    Some(FORMAT) => continue,
                    Some(other) => {
                        fail(format!("format {other} is not known"), "use a newer engine, or write `valk 1`");
                        return Err(errors);
                    }
                    None => fail("the first line is not `valk 1`".into(), "start the file with `valk 1`"),
                }
            }
            if let Some(body) = line.strip_prefix("  ") {
                if skipping {
                    continue;
                }
                let Some(block) = current.as_ref().and_then(|p| document.entities.get_mut(p)) else {
                    fail("a line outside any entity".into(), "put it under an `entity` line");
                    continue;
                };
                match entry(body) {
                    Ok((key, value)) => {
                        if block.lines.insert(key.clone(), Line { value, line: number }).is_some() {
                            fail(format!("`{key}` is written twice"), "keep one of the two lines");
                        }
                    }
                    Err(message) => fail(message, "write `Component.field = value` with two spaces before it"),
                }
            } else if let Some(rest) = line.strip_prefix("entity ") {
                current = path(rest);
                skipping = current.is_none();
                match &current {
                    None => {
                        fail(format!("`{rest}` is not an entity ID"), "write 16 lower-case hex digits, not all zero")
                    }
                    Some(at) => {
                        let block = Block { lines: BTreeMap::new(), line: number };
                        if document.entities.insert(at.clone(), block).is_some() {
                            fail(format!("entity {at} appears twice"), "merge the two blocks");
                        }
                    }
                }
            } else if let Some(rest) = line.strip_prefix("use ") {
                let parsed = rest.split_once(' ').and_then(|(n, v)| Some((n, v.parse::<u32>().ok()?)));
                match parsed {
                    Some((name, version)) if is_name(name) && version > 0 && current.is_none() => {
                        if document.versions.insert(name.to_string(), version).is_some() {
                            fail(format!("`use {name}` is written twice"), "keep one");
                        }
                    }
                    _ => fail(
                        format!("`{line}` is not `use Component version`"),
                        "put `use` lines before the first entity",
                    ),
                }
            } else {
                fail(format!("cannot read `{line}`"), "expected `entity <id>`, `use`, or an indented line");
            }
        }
        if !header {
            errors.push(syntax(file, 1, "the file is empty", "start it with `valk 1`"));
        }
        if errors.is_empty() { Ok(document) } else { Err(errors) }
    }

    /// The canonical text. The same document always gives the same bytes.
    pub fn to_text(&self) -> String {
        let mut out = format!("valk {FORMAT}\n\n");
        for (name, version) in &self.versions {
            let _ = write!(out, "use {name} {version}\n\n");
        }
        for (at, block) in &self.entities {
            let _ = write!(out, "entity {at}\n\n");
            let prefab = block.lines.get_key_value(PREFAB);
            for (key, line) in prefab.into_iter().chain(block.lines.iter().filter(|(k, _)| *k != PREFAB)) {
                match &line.value {
                    Some(value) => {
                        let _ = write!(out, "  {key} = {value}\n\n");
                    }
                    None => {
                        let _ = write!(out, "  {key}\n\n");
                    }
                }
            }
        }
        out
    }

    /// A number that changes when the text of the document does.
    pub fn revision(&self) -> u64 {
        let mut hasher = Hasher64::new();
        hasher.write_bytes(self.to_text().as_bytes());
        hasher.finish()
    }
}
