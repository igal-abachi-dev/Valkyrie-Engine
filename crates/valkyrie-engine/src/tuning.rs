//! Numbers a game can be tuned by without touching code, such as how high a jump goes. A data
//! file gives each a value, a range, a unit and what it does; they are part of the World and
//! change through commands, so that a replay makes the same changes at the same ticks.

use serde_json::{Map, Value as Json, json};
use valkyrie_core::{Error, Hasher64, Result, hash_str};
use valkyrie_ecs::{FieldKind, Record, Records, Resource};

/// One number and what it may be.
///
/// ```
/// let text = r#"{"jump": {"value": 1.0, "min": 0.0, "max": 3.0, "units": "m", "docs": "How high."}}"#;
/// let tuning = valkyrie_engine::Tuning::from_json(text)?;
/// assert_eq!(tuning.values()[0].max, 3.0);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct Tunable {
    /// What game code calls it.
    pub name: String,
    /// What it is now.
    pub value: f64,
    /// The least it may be.
    pub min: f64,
    /// The most it may be.
    pub max: f64,
    /// Its unit; "1" for a number without one.
    pub units: String,
    /// What it does.
    pub docs: String,
}

/// What game code is given of one value.
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TunedValue {
    name: u64,
    value: f64,
}

/// Every value of the game.
///
/// ```
/// use valkyrie_engine::Tuning;
///
/// let text = r#"{"grip": {"value": 1.0, "min": 0.5, "max": 2.0, "units": "1", "docs": "Tyre grip."}}"#;
/// let mut tuning = Tuning::from_json(text)?;
/// tuning.set("grip", 1.5)?;
/// assert_eq!(tuning.get("grip"), Some(1.5));
/// assert_eq!(tuning.set("grip", 3.0).unwrap_err().code(), "tuning.out_of_range");
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Default)]
pub struct Tuning {
    /// In name order.
    values: Vec<Tunable>,
    /// The same, sorted by the hash of the name.
    records: Vec<TunedValue>,
}

fn bad_file(what: impl std::fmt::Display) -> Error {
    let fix = r#"write {"name": {"value": 1.0, "min": 0.0, "max": 2.0, "units": "m", "docs": "..."}}"#;
    Error::new("tuning.bad_file", format!("the tuning file cannot be read: {what}"), fix)
}

impl Tuning {
    /// Reads a tuning file. Every value needs `value`, `min`, `max`, `units` and `docs`, and
    /// must be within its range.
    ///
    /// ```
    /// let error = valkyrie_engine::Tuning::from_json(r#"{"a": {"value": 1}}"#).map(drop).unwrap_err();
    /// assert_eq!(error.code(), "tuning.bad_file");
    /// ```
    pub fn from_json(text: &str) -> Result<Tuning> {
        let json: Json = serde_json::from_str(text).map_err(bad_file)?;
        let map = json.as_object().ok_or_else(|| bad_file("it is not an object"))?;
        let mut tuning = Tuning::default();
        for (name, entry) in map {
            let number = |key: &str| entry[key].as_f64().filter(|v| v.is_finite());
            let number = |key: &str| number(key).ok_or_else(|| bad_file(format!("`{name}` needs a number `{key}`")));
            let text = |key: &str| entry[key].as_str().filter(|t| !t.is_empty());
            let text = |key: &str| text(key).ok_or_else(|| bad_file(format!("`{name}` needs a text `{key}`")));
            let value = Tunable {
                name: name.clone(),
                value: number("value")?,
                min: number("min")?,
                max: number("max")?,
                units: text("units")?.to_string(),
                docs: text("docs")?.to_string(),
            };
            if !(value.min..=value.max).contains(&value.value) {
                return Err(bad_file(format!("`{name}` is {} and outside its range", value.value)));
            }
            tuning.records.push(TunedValue { name: hash_str(name), value: value.value });
            tuning.values.push(value);
        }
        tuning.records.sort_unstable_by_key(|r| r.name);
        Ok(tuning)
    }

    /// The file with the values as they are now.
    ///
    /// ```
    /// use valkyrie_engine::Tuning;
    ///
    /// assert_eq!(Tuning::default().to_json(), "{}\n");
    /// ```
    pub fn to_json(&self) -> String {
        let entry =
            |t: &Tunable| json!({"value": t.value, "min": t.min, "max": t.max, "units": t.units, "docs": t.docs});
        let map: Map<String, Json> = self.values.iter().map(|t| (t.name.clone(), entry(t))).collect();
        let mut text = serde_json::to_string_pretty(&Json::Object(map)).expect("plain data");
        text.push('\n');
        text
    }

    /// Every value, in name order.
    pub fn values(&self) -> &[Tunable] {
        &self.values
    }

    /// The value called `name`.
    pub fn get(&self, name: &str) -> Option<f64> {
        self.values.iter().find(|t| t.name == name).map(|t| t.value)
    }

    /// Takes over a changed tuning file. A value stays as it is now unless the file says
    /// something else than `before` did. Returns what could not be carried over.
    ///
    /// ```
    /// use valkyrie_engine::Tuning;
    ///
    /// let file = |v: f64| format!(r#"{{"a": {{"value": {v}, "min": 0, "max": 9, "units": "m", "docs": "."}}}}"#);
    /// let before = Tuning::from_json(&file(1.0))?;
    /// let mut live = before.clone();
    /// live.set("a", 2.0)?;
    /// live.adopt(&before, Tuning::from_json(&file(1.0))?);
    /// assert_eq!(live.get("a"), Some(2.0));
    /// live.adopt(&before, Tuning::from_json(&file(3.0))?);
    /// assert_eq!(live.get("a"), Some(3.0));
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn adopt(&mut self, before: &Tuning, mut file: Tuning) -> Vec<String> {
        let mut report = Vec::new();
        for gone in self.values.iter().filter(|t| file.get(&t.name).is_none()) {
            report.push(format!("tuning `{}`: dropped", gone.name));
        }
        for next in file.values.clone() {
            let Some(live) = self.get(&next.name) else { continue };
            if before.get(&next.name) != Some(next.value) {
                continue;
            }
            if file.set(&next.name, live).is_err() {
                report.push(format!("tuning `{}`: {live} is outside the new range, now {}", next.name, next.value));
            }
        }
        *self = file;
        report
    }

    /// Changes a value, within its range.
    pub fn set(&mut self, name: &str, value: f64) -> Result<()> {
        let known: Vec<&str> = self.values.iter().map(|t| t.name.as_str()).collect();
        let fix = if known.is_empty() {
            "give the game a tuning file".to_string()
        } else {
            format!("there is: {}", known.join(", "))
        };
        let found = self.values.iter_mut().find(|t| t.name == name);
        let tunable =
            found.ok_or_else(|| Error::new("tuning.no_such_value", format!("there is no value `{name}`"), fix))?;
        if !(tunable.min..=tunable.max).contains(&value) {
            let message = format!("`{name}` cannot be {value} {}", tunable.units);
            let fix = format!("give {} to {}", tunable.min, tunable.max);
            return Err(Error::new("tuning.out_of_range", message, fix));
        }
        tunable.value = value;
        let hash = hash_str(name);
        let at = self.records.binary_search_by_key(&hash, |r| r.name).expect("every value has a record");
        self.records[at].value = value;
        Ok(())
    }
}

impl Resource for Tuning {
    const NAME: &'static str = "Tuning";

    fn hash(&self, hasher: &mut Hasher64) {
        for record in &self.records {
            hasher.write_u64(record.name);
            hasher.write_u64(record.value.to_bits());
        }
    }
}

impl Record for TunedValue {
    const NAME: &'static str = "Tunable";
    const FIELDS: &'static [(&'static str, FieldKind)] = &[("name", FieldKind::U64), ("value", FieldKind::F64)];

    fn put(&self, field: usize, out: &mut [u8]) {
        match field {
            0 => out.copy_from_slice(&self.name.to_le_bytes()),
            _ => out.copy_from_slice(&self.value.to_le_bytes()),
        }
    }
}

impl Records for Tuning {
    type Record = TunedValue;

    fn records(&self) -> &[TunedValue] {
        &self.records
    }
}
