//! What a component is, the columns that hold them, and the registry that names them.

use crate::field::{FieldKind, Value};
use crate::store::{Marks, Stores};
use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::sync::Arc;
use valkyrie_core::{Error, Hasher64, Result, hash_str};

/// Plain data of fixed size that entities are made of. Implement it with
/// `#[derive(Component)]`.
///
/// Attributes: `#[component(name = "Body", version = 2)]` on the struct (both optional), and
/// `#[field(units = "kg", min = 0.0, max = 100.0)]` on fields. Numbers need `units`; use
/// `"1"` for a number without one. The struct and every field need a doc comment. Its
/// `Default` is the value of a field that a scene does not set.
///
/// A reference to another entity is a `StableId`, text is a [`crate::Text`] and a list is a
/// [`crate::List`].
///
/// ```
/// use valkyrie_ecs::{Component, World};
///
/// /// Something heavy.
/// #[derive(Component, Clone, Copy, Default)]
/// struct Body {
///     /// Weight of the whole thing.
///     #[field(units = "kg", min = 0.0)]
///     mass: f32,
/// }
///
/// let mut world = World::new(1);
/// let car = world.spawn((Body { mass: 1200.0 },))?;
/// assert_eq!(world.get::<Body>(car).unwrap().mass, 1200.0);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
///
/// A number without a unit does not compile:
///
/// ```compile_fail
/// /// A thing.
/// #[derive(valkyrie_ecs::Component, Clone, Copy, Default)]
/// struct Thing {
///     /// How heavy.
///     mass: f32,
/// }
/// ```
///
/// Nor does a field that points into memory:
///
/// ```compile_fail
/// /// A thing.
/// #[derive(valkyrie_ecs::Component, Clone, Copy, Default)]
/// struct Thing {
///     /// Its name.
///     name: &'static str,
/// }
/// ```
pub trait Component: Copy + Default + Send + Sync + 'static {
    /// The name in scene files, commands and the schema. It never changes once released.
    const NAME: &'static str;
    /// Raised when the fields change in a way that old data must be upgraded for.
    const VERSION: u32;
    /// What it is.
    const DOCS: &'static str;
    /// The fields in declaration order.
    const FIELDS: &'static [FieldInfo];

    /// The value of field `index`.
    fn get_field(&self, index: usize, stores: &Stores) -> Option<Value>;
    /// Sets field `index`; false when the value does not fit.
    fn set_field(&mut self, index: usize, value: &Value, stores: &mut Stores) -> bool;
    /// Adds every field to a state hash.
    fn hash_fields(&self, stores: &Stores, hasher: &mut Hasher64);
    /// Notes the side-store entries in use.
    fn mark_handles(&self, marks: &mut Marks);

    #[doc(hidden)]
    /// Appends the bytes of field `index` of every value, for code that knows the component
    /// only by name.
    fn field_bytes(_column: &[Self], _index: usize, _out: &mut Vec<u8>) {}

    #[doc(hidden)]
    /// Sets field `index` from its bytes; false when they do not fit.
    fn set_field_bytes(&mut self, _index: usize, _bytes: &[u8]) -> bool {
        false
    }

    #[doc(hidden)]
    /// Stores field `index` of every value whose bytes in `new` differ from those in `old`, both
    /// laid out as [`field_bytes`](Self::field_bytes) gives them. False when some are no value of
    /// the field; the rest are stored.
    fn set_column_bytes(column: &mut [Self], index: usize, new: &[u8], old: &[u8]) -> bool {
        if column.is_empty() || new.is_empty() {
            return true;
        }
        let size = new.len() / column.len();
        let mut fine = true;
        for (row, (new, old)) in column.iter_mut().zip(new.chunks_exact(size).zip(old.chunks_exact(size))) {
            if new != old {
                fine &= row.set_field_bytes(index, new);
            }
        }
        fine
    }
}

/// The description of one field.
#[derive(Clone, Copy, Debug)]
pub struct FieldInfo {
    /// Its name in scene files and commands.
    pub name: &'static str,
    /// What it is.
    pub docs: &'static str,
    /// Its type.
    pub kind: FieldKind,
    /// The unit of a number; empty for other fields.
    pub units: &'static str,
    /// The smallest allowed number, for each element.
    pub min: Option<f64>,
    /// The largest allowed number, for each element.
    pub max: Option<f64>,
}

impl FieldInfo {
    /// An error when a number in `value` is outside the range. NaN is outside every range.
    pub fn check_range(&self, value: &Value) -> Result<()> {
        if self.min.is_none() && self.max.is_none() {
            return Ok(());
        }
        if let Value::List(items) = value {
            return items.iter().try_for_each(|v| self.check_range(v));
        }
        let Some(number) = value.as_f64() else { return Ok(()) };
        // A limit such as 0.1 means the nearest value of the field's own type.
        let narrow = |limit: f64| match value {
            Value::F32(_) => f64::from(limit as f32),
            _ => limit,
        };
        let low = self.min.map_or(f64::NEG_INFINITY, narrow);
        let high = self.max.map_or(f64::INFINITY, narrow);
        if number >= low && number <= high {
            Ok(())
        } else {
            Err(Error::new(
                "ecs.out_of_range",
                format!("{value} is outside the range of `{}`", self.name),
                format!("use a number from {low} to {high} {}", self.units),
            ))
        }
    }
}

/// The number of a component type in one World. It depends on the order of registration, so it
/// is never saved.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct ComponentId(pub(crate) u32);

/// A vector of one component type behind a common interface.
pub(crate) trait Column: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn copy(&self) -> Arc<dyn Column>;
    fn push_from(&mut self, source: &dyn Column, row: usize);
    fn copy_from(&mut self, row: usize, source: &dyn Column, source_row: usize);
    fn swap_remove_row(&mut self, row: usize);
    fn pop_row(&mut self);
    fn field(&self, row: usize, field: usize, stores: &Stores) -> Option<Value>;
    fn set_field(&mut self, row: usize, field: usize, value: &Value, stores: &mut Stores) -> bool;
    fn hash_row(&self, row: usize, stores: &Stores, hasher: &mut Hasher64);
    fn mark(&self, marks: &mut Marks);
    fn read_bytes(&self, field: usize, out: &mut Vec<u8>);
    fn write_bytes(&mut self, row: usize, field: usize, bytes: &[u8]) -> bool;
    /// Stores the field of every row whose bytes in `new` differ from those in `old`, both laid
    /// out as [`Column::read_bytes`] gives them. False when some are no value of the field.
    fn write_rows(&mut self, field: usize, size: usize, new: &[u8], old: &[u8]) -> bool {
        let mut fine = true;
        for (row, (new, old)) in new.chunks_exact(size).zip(old.chunks_exact(size)).enumerate() {
            if new != old {
                fine &= self.write_bytes(row, field, new);
            }
        }
        fine
    }
}

pub(crate) fn typed<C: Component>(column: &dyn Column) -> &Vec<C> {
    column.as_any().downcast_ref::<Vec<C>>().expect("a column holds the type of its component id")
}

pub(crate) fn typed_mut<C: Component>(column: &mut dyn Column) -> &mut Vec<C> {
    column.as_any_mut().downcast_mut::<Vec<C>>().expect("a column holds the type of its component id")
}

/// The column, made this owner's own first when a snapshot shares it.
pub(crate) fn unshare(column: &mut Arc<dyn Column>) -> &mut dyn Column {
    if Arc::get_mut(column).is_none() {
        *column = column.copy();
    }
    Arc::get_mut(column).expect("the only owner of a fresh copy")
}

impl<C: Component> Column for Vec<C> {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn copy(&self) -> Arc<dyn Column> {
        Arc::new(self.clone())
    }

    fn push_from(&mut self, source: &dyn Column, row: usize) {
        self.push(typed::<C>(source)[row]);
    }

    fn copy_from(&mut self, row: usize, source: &dyn Column, source_row: usize) {
        self[row] = typed::<C>(source)[source_row];
    }

    fn swap_remove_row(&mut self, row: usize) {
        self.swap_remove(row);
    }

    fn pop_row(&mut self) {
        self.pop();
    }

    fn field(&self, row: usize, field: usize, stores: &Stores) -> Option<Value> {
        self[row].get_field(field, stores)
    }

    fn set_field(&mut self, row: usize, field: usize, value: &Value, stores: &mut Stores) -> bool {
        self[row].set_field(field, value, stores)
    }

    fn hash_row(&self, row: usize, stores: &Stores, hasher: &mut Hasher64) {
        self[row].hash_fields(stores, hasher);
    }

    fn mark(&self, marks: &mut Marks) {
        for value in self {
            value.mark_handles(marks);
        }
    }

    fn read_bytes(&self, field: usize, out: &mut Vec<u8>) {
        C::field_bytes(self, field, out);
    }

    fn write_bytes(&mut self, row: usize, field: usize, bytes: &[u8]) -> bool {
        self[row].set_field_bytes(field, bytes)
    }

    fn write_rows(&mut self, field: usize, _size: usize, new: &[u8], old: &[u8]) -> bool {
        C::set_column_bytes(self, field, new, old)
    }
}

/// The description of one registered component.
#[derive(Clone)]
pub struct ComponentInfo {
    /// Its stable name.
    pub name: &'static str,
    /// Its data version.
    pub version: u32,
    /// What it is.
    pub docs: &'static str,
    /// Its fields.
    pub fields: &'static [FieldInfo],
    /// Bytes of one value.
    pub size: usize,
    pub(crate) name_hash: u64,
    pub(crate) new_column: NewColumn,
    pub(crate) default_column: NewColumn,
    /// Set for a component made at run time.
    pub(crate) dynamic: bool,
}

pub(crate) type NewColumn = Arc<dyn Fn() -> Box<dyn Column> + Send + Sync>;

impl ComponentInfo {
    /// The position of a field, or an error that names the closest one.
    pub fn field_index(&self, field: &str) -> Result<usize> {
        self.fields.iter().position(|f| f.name == field).ok_or_else(|| {
            let fix = match nearest(field, self.fields.iter().map(|f| f.name)) {
                Some(close) => format!("did you mean `{close}`?"),
                None if self.fields.is_empty() => format!("`{}` has no fields", self.name),
                None => {
                    let names: Vec<&str> = self.fields.iter().map(|f| f.name).collect();
                    format!("`{}` has: {}", self.name, names.join(", "))
                }
            };
            Error::new("ecs.unknown_field", format!("`{}` has no field `{field}`", self.name), fix)
        })
    }

    /// The value field `index` has in a new component. Text and lists are read from `stores`.
    pub fn default_value(&self, index: usize, stores: &mut Stores) -> Option<Value> {
        (self.default_column)().field(0, index, stores)
    }

    /// A column holding one default value.
    pub(crate) fn one_default(&self) -> Box<dyn Column> {
        (self.default_column)()
    }
}

/// The known name closest to `wanted`, when one is close at all.
pub fn nearest<'a>(wanted: &str, known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let wanted = wanted.to_lowercase();
    known
        .map(|name| (distance(&wanted, &name.to_lowercase()), name))
        .min()
        .filter(|(d, name)| *d <= 1 + name.len() / 3)
        .map(|(_, name)| name)
}

/// The number of single-letter changes between two words.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (diagonal + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// Every component type a World knows, by type and by stable name.
#[derive(Default, Clone)]
pub struct Registry {
    infos: Vec<ComponentInfo>,
    by_type: BTreeMap<TypeId, ComponentId>,
    by_name: BTreeMap<&'static str, ComponentId>,
}

impl Registry {
    /// Adds a component type; adding it again returns the same number. Two types with one name
    /// are an error.
    pub fn register<C: Component>(&mut self) -> Result<ComponentId> {
        if let Some(id) = self.by_type.get(&TypeId::of::<C>()) {
            return Ok(*id);
        }
        if self.by_name.contains_key(C::NAME) {
            return Err(Error::new(
                "ecs.duplicate_component",
                format!("two component types are called `{}`", C::NAME),
                "rename one with #[component(name = \"...\")]",
            ));
        }
        let id = ComponentId(self.infos.len() as u32);
        self.infos.push(ComponentInfo {
            name: C::NAME,
            version: C::VERSION,
            docs: C::DOCS,
            fields: C::FIELDS,
            size: std::mem::size_of::<C>(),
            name_hash: hash_str(C::NAME),
            new_column: Arc::new(|| Box::new(Vec::<C>::new())),
            default_column: Arc::new(|| Box::new(vec![C::default()])),
            dynamic: false,
        });
        self.by_type.insert(TypeId::of::<C>(), id);
        self.by_name.insert(C::NAME, id);
        Ok(id)
    }

    /// Adds a component that only has a name and fields, known at run time.
    pub(crate) fn add_info(&mut self, info: ComponentInfo) -> ComponentId {
        let id = ComponentId(self.infos.len() as u32);
        self.by_name.insert(info.name, id);
        self.infos.push(info);
        id
    }

    pub(crate) fn info_mut(&mut self, id: ComponentId) -> &mut ComponentInfo {
        &mut self.infos[id.0 as usize]
    }

    /// The number of a registered type.
    pub fn id<C: Component>(&self) -> Option<ComponentId> {
        self.by_type.get(&TypeId::of::<C>()).copied()
    }

    /// The number of a component by name, or an error that names the closest one.
    pub fn named(&self, name: &str) -> Result<ComponentId> {
        self.by_name.get(name).copied().ok_or_else(|| {
            let fix = match nearest(name, self.by_name.keys().copied()) {
                Some(close) => format!("did you mean `{close}`?"),
                None => "register the component, or see the schema for the known ones".into(),
            };
            Error::new("ecs.unknown_component", format!("unknown component `{name}`"), fix)
        })
    }

    /// The description of a registered component.
    pub fn info(&self, id: ComponentId) -> &ComponentInfo {
        &self.infos[id.0 as usize]
    }

    /// All components, sorted by name.
    pub fn components(&self) -> impl Iterator<Item = &ComponentInfo> {
        self.by_name.values().map(|id| self.info(*id))
    }

    /// Every component as JSON Schema, with units, ranges, defaults and docs, for agents and
    /// tools.
    pub fn schema(&self) -> String {
        use serde_json::{Map, json};

        let stores = Stores::default();
        let mut components = Map::new();
        for info in self.components() {
            let default = info.one_default();
            let mut properties = Map::new();
            for (index, field) in info.fields.iter().enumerate() {
                let mut property = schema_of(field.kind);
                property["description"] = json!(field.docs);
                if !field.units.is_empty() {
                    property["x-units"] = json!(field.units);
                }
                // A range applies to each element of an array.
                let target = if property["items"].is_object() { &mut property["items"] } else { &mut property };
                if let Some(min) = field.min {
                    target["minimum"] = json!(min);
                }
                if let Some(max) = field.max {
                    target["maximum"] = json!(max);
                }
                if let Some(value) = default.field(0, index, &stores) {
                    property["default"] = json_value(&value);
                }
                properties.insert(field.name.into(), property);
            }
            components.insert(
                info.name.into(),
                json!({
                    "type": "object",
                    "description": info.docs,
                    "x-version": info.version,
                    "properties": properties,
                    "additionalProperties": false,
                }),
            );
        }
        let schema = json!({ "$schema": "https://json-schema.org/draft/2020-12/schema", "components": components });
        serde_json::to_string_pretty(&schema).expect("plain JSON")
    }
}

/// The JSON Schema of one field type.
fn schema_of(kind: FieldKind) -> serde_json::Value {
    use serde_json::json;

    match kind {
        FieldKind::Bool => json!({ "type": "boolean" }),
        FieldKind::U8 | FieldKind::U16 | FieldKind::U32 | FieldKind::U64 => {
            json!({ "type": "integer", "minimum": 0 })
        }
        FieldKind::I8 | FieldKind::I16 | FieldKind::I32 | FieldKind::I64 => json!({ "type": "integer" }),
        FieldKind::F32 | FieldKind::F64 => json!({ "type": "number" }),
        FieldKind::Id => json!({ "type": "string", "pattern": "^[0-9a-f]{16}$" }),
        FieldKind::Text => json!({ "type": "string" }),
        FieldKind::Array(item, n) => {
            json!({ "type": "array", "items": schema_of(*item), "minItems": n, "maxItems": n })
        }
        FieldKind::List(item) => json!({ "type": "array", "items": schema_of(*item) }),
    }
}

fn json_value(value: &Value) -> serde_json::Value {
    use serde_json::json;
    match value {
        Value::Bool(v) => json!(v),
        Value::Int(v) => json!(v),
        Value::UInt(v) => json!(v),
        Value::F32(v) => json!(v),
        Value::F64(v) => json!(v),
        Value::Id(v) => json!(v.to_string()),
        Value::Text(v) => json!(v),
        Value::List(items) => serde_json::Value::Array(items.iter().map(json_value).collect()),
    }
}
