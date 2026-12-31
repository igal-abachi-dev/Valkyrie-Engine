//! The player's controls, by the names a game gives them. What is pressed is part of the World
//! and changes only through commands, so that a test presses buttons exactly as a person does,
//! and a replay needs no devices.

use crate::devices::{is_pad_name, key_code};
use serde_json::{Map, Value as Json};
use valkyrie_core::{Error, Hasher64, Result, hash_str};
use valkyrie_ecs::{FieldKind, Record, Records, Resource};

/// How far a control must be pushed to count as held down.
const DOWN: f32 = 0.5;

/// One named action as a binding file describes it.
///
/// ```
/// let input = valkyrie_engine::Input::from_json(r#"{"jump": {"keys": ["Space"]}}"#)?;
/// assert_eq!(input.bindings()[0].keys, ["Space"]);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct Binding {
    /// What game code calls it.
    pub name: String,
    /// What it does, for players and agents.
    pub docs: String,
    /// Keys that push it towards 1.
    pub keys: Vec<String>,
    /// Keys that push it towards -1.
    pub negative: Vec<String>,
    /// Buttons, triggers and sticks of a controller.
    pub pad: Vec<String>,
}

/// What one action is doing this tick.
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ActionState {
    action: u64,
    value: f32,
    pressed: bool,
    released: bool,
    was_down: bool,
}

/// The controls. Without a binding file any name may be used; with one, only the names in it.
///
/// ```
/// use valkyrie_engine::Input;
///
/// let mut input = Input::default();
/// input.set("accelerate", 1.0)?;
/// assert_eq!(input.value("accelerate"), 1.0);
/// assert_eq!(input.set("accelerate", 2.0).unwrap_err().code(), "input.bad_value");
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Default)]
pub struct Input {
    bindings: Vec<Binding>,
    /// Sorted by the hash of the name.
    states: Vec<ActionState>,
    /// The names of `states`, in the same order.
    named: Vec<String>,
}

fn names(map: &Map<String, Json>, key: &str, action: &str) -> Result<Vec<String>> {
    let Some(value) = map.get(key) else { return Ok(Vec::new()) };
    let list = value.as_array().and_then(|l| l.iter().map(|k| k.as_str().map(String::from)).collect());
    list.ok_or_else(|| bad_file(format!("`{action}.{key}` is not a list of names")))
}

fn bad_file(what: impl std::fmt::Display) -> Error {
    let fix = r#"write {"jump": {"docs": "...", "keys": ["Space"], "negative": [], "pad": ["A"]}}"#;
    Error::new("input.bad_file", format!("the input file cannot be read: {what}"), fix)
}

impl Input {
    /// Reads a binding file: an object of actions, each with `keys`, `negative`, `pad` and
    /// `docs`, all optional.
    ///
    /// ```
    /// let error = valkyrie_engine::Input::from_json("[]").map(drop).unwrap_err();
    /// assert_eq!(error.code(), "input.bad_file");
    /// ```
    pub fn from_json(text: &str) -> Result<Input> {
        let json: Json = serde_json::from_str(text).map_err(bad_file)?;
        let map = json.as_object().ok_or_else(|| bad_file("it is not an object"))?;
        let mut input = Input::default();
        for (name, entry) in map {
            let entry = entry.as_object().ok_or_else(|| bad_file(format!("`{name}` is not an object")))?;
            if let Some(key) = entry.keys().find(|k| !["docs", "keys", "negative", "pad"].contains(&k.as_str())) {
                return Err(bad_file(format!("`{name}` has no `{key}`")));
            }
            // A misspelled key would simply never be pressed.
            for (list, known) in [("keys", false), ("negative", false), ("pad", true)] {
                for given in names(entry, list, name)? {
                    let fits = if known { is_pad_name(&given) } else { key_code(&given).is_some() };
                    if !fits {
                        return Err(bad_file(format!("`{name}.{list}` names `{given}`, which is not a {list} name")));
                    }
                }
            }
            input.bindings.push(Binding {
                name: name.clone(),
                docs: entry.get("docs").and_then(Json::as_str).unwrap_or_default().to_string(),
                keys: names(entry, "keys", name)?,
                negative: names(entry, "negative", name)?,
                pad: names(entry, "pad", name)?,
            });
        }
        Ok(input)
    }

    /// The actions of the binding file, in name order.
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// Every action that is in the binding file or has been touched, and how far it is pushed,
    /// in name order.
    ///
    /// ```
    /// use valkyrie_engine::Input;
    ///
    /// let mut input = Input::from_json(r#"{"jump": {}, "duck": {}}"#)?;
    /// input.set("jump", 1.0)?;
    /// assert_eq!(input.actions(), [("duck", 0.0), ("jump", 1.0)]);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn actions(&self) -> Vec<(&str, f32)> {
        let bound = self.bindings.iter().map(|b| b.name.as_str());
        let mut names: Vec<&str> = bound.chain(self.named.iter().map(String::as_str)).collect();
        names.sort_unstable();
        names.dedup();
        names.into_iter().map(|name| (name, self.value(name))).collect()
    }

    /// Takes over a changed binding file. What is pressed stays pressed, unless its action is
    /// gone.
    ///
    /// ```
    /// use valkyrie_engine::Input;
    ///
    /// let mut live = Input::from_json(r#"{"jump": {}}"#)?;
    /// live.set("jump", 1.0)?;
    /// live.adopt(Input::from_json(r#"{"duck": {}}"#)?);
    /// assert_eq!(live.actions(), [("duck", 0.0)]);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn adopt(&mut self, file: Input) {
        self.bindings = file.bindings;
        if self.bindings.is_empty() {
            return;
        }
        for at in (0..self.states.len()).rev() {
            if !self.bindings.iter().any(|b| b.name == self.named[at]) {
                self.states.remove(at);
                self.named.remove(at);
            }
        }
    }

    /// Pushes an action to `value`: 0 to 1 for a button or a trigger, -1 to 1 for an axis. It
    /// stays there until it is set again. Actions are looked at once a tick, so a push let go
    /// again before the tick is never seen.
    pub fn set(&mut self, name: &str, value: f32) -> Result<()> {
        if !(-1.0..=1.0).contains(&value) {
            let message = format!("`{name}` cannot be {value}");
            return Err(Error::new("input.bad_value", message, "give -1 to 1"));
        }
        if !self.bindings.is_empty() && !self.bindings.iter().any(|b| b.name == name) {
            let known: Vec<&str> = self.bindings.iter().map(|b| b.name.as_str()).collect();
            let fix = format!("there is: {}", known.join(", "));
            return Err(Error::new("input.no_such_action", format!("there is no action `{name}`"), fix));
        }
        let action = hash_str(name);
        match self.states.binary_search_by_key(&action, |s| s.action) {
            Ok(at) => self.states[at].value = value,
            Err(at) => {
                let state = ActionState { action, value, pressed: false, released: false, was_down: false };
                self.states.insert(at, state);
                self.named.insert(at, name.to_string());
            }
        }
        Ok(())
    }

    fn state(&self, name: &str) -> Option<&ActionState> {
        let action = hash_str(name);
        self.states.binary_search_by_key(&action, |s| s.action).ok().map(|at| &self.states[at])
    }

    /// How far the action is pushed; 0 when nobody has touched it.
    pub fn value(&self, name: &str) -> f32 {
        self.state(name).map_or(0.0, |s| s.value)
    }

    /// True on the tick the action went down.
    pub fn pressed(&self, name: &str) -> bool {
        self.state(name).is_some_and(|s| s.pressed)
    }

    /// True on the tick the action was let go.
    pub fn released(&self, name: &str) -> bool {
        self.state(name).is_some_and(|s| s.released)
    }

    /// Once a tick, before anything reads it.
    pub(crate) fn sample(&mut self) {
        for state in &mut self.states {
            let down = state.value.abs() > DOWN;
            state.pressed = down && !state.was_down;
            state.released = !down && state.was_down;
            state.was_down = down;
        }
    }
}

impl Resource for Input {
    const NAME: &'static str = "Input";

    fn hash(&self, hasher: &mut Hasher64) {
        for state in &self.states {
            hasher.write_u64(state.action);
            hasher.write_u64(u64::from(state.value.to_bits()));
            hasher.write_u64(u64::from(state.was_down));
        }
    }
}

impl Record for ActionState {
    const NAME: &'static str = "Action";
    const FIELDS: &'static [(&'static str, FieldKind)] = &[
        ("action", FieldKind::U64),
        ("value", FieldKind::F32),
        ("pressed", FieldKind::Bool),
        ("released", FieldKind::Bool),
    ];

    fn put(&self, field: usize, out: &mut [u8]) {
        match field {
            0 => out.copy_from_slice(&self.action.to_le_bytes()),
            1 => out.copy_from_slice(&self.value.to_le_bytes()),
            2 => out[0] = u8::from(self.pressed),
            _ => out[0] = u8::from(self.released),
        }
    }
}

impl Records for Input {
    type Record = ActionState;

    fn records(&self) -> &[ActionState] {
        &self.states
    }
}
