//! Errors that say what went wrong, where, and what to do about it.

use crate::StableId;
use std::fmt;
use std::panic::Location;

/// The engine's result type.
pub type Result<T = ()> = std::result::Result<T, Error>;

/// One failure: a stable code, a message, where it happened and a suggested fix.
///
/// The place is the line of engine code that made the error, until [`Error::at`] replaces it
/// with a place in a file of the game, such as a line of a scene.
///
/// ```
/// use valkyrie_core::Error;
///
/// let e = Error::new("scene.unknown_component", "unknown component \"Bodyy\"", "did you mean \"Body\"?")
///     .at("scenes/city.valk", 12);
/// assert_eq!(e.code(), "scene.unknown_component");
/// assert!(e.to_string().contains("scenes/city.valk:12"));
/// assert!(e.to_json().contains("\"line\":12"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    // Boxed so that `Result<T>` stays small on the paths that do not fail.
    inner: Box<Inner>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Inner {
    code: &'static str,
    message: String,
    fix: String,
    entity: Option<StableId>,
    file: String,
    line: u32,
}

impl Error {
    /// `code` is `area.problem` in lower case and never changes once released.
    #[track_caller]
    pub fn new(code: &'static str, message: impl Into<String>, fix: impl Into<String>) -> Self {
        let here = Location::caller();
        Error {
            inner: Box::new(Inner {
                code,
                message: message.into(),
                fix: fix.into(),
                entity: None,
                file: here.file().replace('\\', "/"),
                line: here.line(),
            }),
        }
    }

    /// Names the entity the failure is about.
    pub fn with_entity(mut self, entity: StableId) -> Self {
        self.inner.entity = Some(entity);
        self
    }

    /// Replaces the place with a line of a file; lines count from 1.
    pub fn at(mut self, file: impl Into<String>, line: u32) -> Self {
        self.inner.file = file.into();
        self.inner.line = line;
        self
    }

    /// The stable code, such as `scene.syntax`.
    pub fn code(&self) -> &'static str {
        self.inner.code
    }

    /// What went wrong.
    pub fn message(&self) -> &str {
        &self.inner.message
    }

    /// What to do about it.
    pub fn fix(&self) -> &str {
        &self.inner.fix
    }

    /// The entity it is about, if one.
    pub fn entity(&self) -> Option<StableId> {
        self.inner.entity
    }

    /// The file, with forward slashes.
    pub fn file(&self) -> &str {
        &self.inner.file
    }

    /// The line in [`Error::file`], from 1.
    pub fn line(&self) -> u32 {
        self.inner.line
    }

    /// The same facts as one line of JSON, for agents and tools.
    pub fn to_json(&self) -> String {
        // Written by hand, so that game code built for Wasm carries no JSON library.
        let e = &self.inner;
        let entity = e.entity.map_or_else(|| "null".to_string(), |id| quoted(&id.to_string()));
        format!(
            "{{\"code\":{},\"entity\":{entity},\"file\":{},\"fix\":{},\"line\":{},\"message\":{}}}",
            quoted(e.code),
            quoted(&e.file),
            quoted(&e.fix),
            e.line,
            quoted(&e.message),
        )
    }
}

/// A JSON string, with what JSON does not allow escaped.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let e = &self.inner;
        write!(f, "error[{}]: {}\n  --> {}:{}", e.code, e.message, e.file, e.line)?;
        if let Some(entity) = e.entity {
            write!(f, " (entity {entity})")?;
        }
        write!(f, "\n  fix: {}", e.fix)
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_json_is_what_a_json_library_would_read_back() {
        let odd = "a \"quote\", a \\ slash,\n a line, \t a tab, \r, \u{1} and \u{1f}, עברית 🚗";
        for entity in [None, Some(StableId::new(7))] {
            let mut error = Error::new("core.bad_id", odd, odd).at(odd, 9);
            if let Some(entity) = entity {
                error = error.with_entity(entity);
            }
            let read: serde_json::Value = serde_json::from_str(&error.to_json()).expect("it is JSON");
            let wanted = serde_json::json!({
                "code": "core.bad_id", "message": odd, "fix": odd, "file": odd, "line": 9,
                "entity": entity.map(|id| id.to_string()),
            });
            assert_eq!(read, wanted);
            assert_eq!(error.to_json(), wanted.to_string(), "the same bytes as before");
        }
    }
}
