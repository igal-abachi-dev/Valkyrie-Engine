//! Components and systems that are only known by name when the program runs, such as those of
//! game code compiled to Wasm. They are ordinary components and ordinary systems to everything
//! else: saved, hashed, scheduled and reached by commands like the rest.

use crate::component::{Column, ComponentId, ComponentInfo, FieldInfo, Registry, unshare};
use crate::field::{Field, FieldKind, Value};
use crate::query::{ColumnRef, PageView, QueryPlan, Wanted};
use crate::resource::{AnyResource, Events, Resource};
use crate::store::{Marks, Stores};
use crate::system::{Access, Given, Grant, Setup, System, Time};
use crate::world::World;
use std::any::Any;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use valkyrie_core::{Error, Hasher64, Result, Rng, StableId, abi, hash_str};

/// Names and docs of run-time components live as long as the program, like the compiled ones.
/// Each distinct text is kept once, however often code is loaded again.
fn keep(text: &str) -> &'static str {
    static KEPT: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut kept = KEPT.lock().expect("nothing panics while holding it");
    if let Some(found) = kept.get(text) {
        return found;
    }
    let new: &'static str = Box::leak(text.into());
    kept.insert(new);
    new
}

/// The most one row of a run-time component may take. Every entity that has the component
/// pays it, so a mistake in a module must not ask for gigabytes.
const MOST_ROW: usize = 64 * 1024;

/// Field lists live as long as the program too, and each distinct one is kept once.
fn keep_fields(fields: Vec<FieldInfo>) -> &'static [FieldInfo] {
    static KEPT: Mutex<Vec<&'static [FieldInfo]>> = Mutex::new(Vec::new());
    let bits = |limit: Option<f64>| limit.map(f64::to_bits);
    let same = |a: &FieldInfo, b: &FieldInfo| {
        (a.name, a.docs, a.kind, a.units, bits(a.min), bits(a.max))
            == (b.name, b.docs, b.kind, b.units, bits(b.min), bits(b.max))
    };
    let mut kept = KEPT.lock().expect("nothing panics while holding it");
    let alike = |k: &&&[FieldInfo]| k.len() == fields.len() && k.iter().zip(&fields).all(|(a, b)| same(a, b));
    if let Some(found) = kept.iter().find(alike) {
        return found;
    }
    let new: &'static [FieldInfo] = Box::leak(fields.into_boxed_slice());
    kept.push(new);
    new
}

/// The type game code gives a field at the boundary, as the ECS has it.
impl From<abi::Kind> for FieldKind {
    fn from(kind: abi::Kind) -> Self {
        let item: &'static FieldKind = match kind.scalar {
            abi::Scalar::Bool => &FieldKind::Bool,
            abi::Scalar::U8 => &FieldKind::U8,
            abi::Scalar::U16 => &FieldKind::U16,
            abi::Scalar::U32 => &FieldKind::U32,
            abi::Scalar::U64 => &FieldKind::U64,
            abi::Scalar::I8 => &FieldKind::I8,
            abi::Scalar::I16 => &FieldKind::I16,
            abi::Scalar::I32 => &FieldKind::I32,
            abi::Scalar::I64 => &FieldKind::I64,
            abi::Scalar::F32 => &FieldKind::F32,
            abi::Scalar::F64 => &FieldKind::F64,
            abi::Scalar::Id => &FieldKind::Id,
        };
        match kind.count {
            0 => *item,
            count => FieldKind::Array(item, count as usize),
        }
    }
}

impl FieldKind {
    /// Bytes of a value as plain data, or `None` for text and lists, which are not.
    pub fn bytes(self) -> Option<usize> {
        match self {
            FieldKind::Bool | FieldKind::U8 | FieldKind::I8 => Some(1),
            FieldKind::U16 | FieldKind::I16 => Some(2),
            FieldKind::U32 | FieldKind::I32 | FieldKind::F32 => Some(4),
            FieldKind::U64 | FieldKind::I64 | FieldKind::F64 | FieldKind::Id => Some(8),
            FieldKind::Array(item, n) => item.bytes().map(|b| b * n),
            FieldKind::Text | FieldKind::List(_) => None,
        }
    }

    /// Whether every pattern of the right number of bytes is a value of this kind, so that
    /// there is nothing to check.
    fn takes_any_bytes(self) -> bool {
        match self {
            FieldKind::Bool | FieldKind::Text | FieldKind::List(_) => false,
            FieldKind::Array(item, _) => item.takes_any_bytes(),
            _ => true,
        }
    }

    /// The value those bytes hold, or `None` when they are not a value of this kind.
    pub fn read(self, bytes: &[u8]) -> Option<Value> {
        fn whole<T: Field>(bytes: &[u8]) -> Option<Value> {
            Some(T::from_bytes(bytes)?.to_value(&Stores::default()))
        }
        match self {
            FieldKind::Bool => whole::<bool>(bytes),
            FieldKind::U8 => whole::<u8>(bytes),
            FieldKind::U16 => whole::<u16>(bytes),
            FieldKind::U32 => whole::<u32>(bytes),
            FieldKind::U64 => whole::<u64>(bytes),
            FieldKind::I8 => whole::<i8>(bytes),
            FieldKind::I16 => whole::<i16>(bytes),
            FieldKind::I32 => whole::<i32>(bytes),
            FieldKind::I64 => whole::<i64>(bytes),
            FieldKind::F32 => whole::<f32>(bytes),
            FieldKind::F64 => whole::<f64>(bytes),
            FieldKind::Id => whole::<StableId>(bytes),
            FieldKind::Array(item, n) => {
                let size = item.bytes()?;
                if size == 0 || bytes.len() != size * n {
                    return None;
                }
                Some(Value::List(bytes.chunks_exact(size).map(|b| item.read(b)).collect::<Option<_>>()?))
            }
            FieldKind::Text | FieldKind::List(_) => None,
        }
    }

    /// Writes `value` as bytes of this kind, which `out` is exactly long enough for; false when
    /// the value does not fit.
    pub fn write(self, value: &Value, out: &mut [u8]) -> bool {
        fn whole<T: Field>(value: &Value, out: &mut [u8]) -> bool {
            T::from_value(value, &mut Stores::default()).is_some_and(|v| {
                v.put_bytes(out);
                true
            })
        }
        match self {
            FieldKind::Bool => whole::<bool>(value, out),
            FieldKind::U8 => whole::<u8>(value, out),
            FieldKind::U16 => whole::<u16>(value, out),
            FieldKind::U32 => whole::<u32>(value, out),
            FieldKind::U64 => whole::<u64>(value, out),
            FieldKind::I8 => whole::<i8>(value, out),
            FieldKind::I16 => whole::<i16>(value, out),
            FieldKind::I32 => whole::<i32>(value, out),
            FieldKind::I64 => whole::<i64>(value, out),
            FieldKind::F32 => whole::<f32>(value, out),
            FieldKind::F64 => whole::<f64>(value, out),
            FieldKind::Id => whole::<StableId>(value, out),
            FieldKind::Array(item, n) => {
                let (Some(size), Value::List(items)) = (item.bytes(), value) else { return false };
                size > 0
                    && items.len() == n
                    && items.iter().zip(out.chunks_exact_mut(size)).all(|(v, out)| item.write(v, out))
            }
            FieldKind::Text | FieldKind::List(_) => false,
        }
    }

    /// Adds a value of this kind to a state hash exactly as a compiled component would.
    fn hash(self, bytes: &[u8], hasher: &mut Hasher64) {
        fn whole<T: Field>(bytes: &[u8], hasher: &mut Hasher64) {
            T::from_bytes(bytes).unwrap_or_default().hash(&Stores::default(), hasher);
        }
        match self {
            FieldKind::Bool => whole::<bool>(bytes, hasher),
            FieldKind::U8 => whole::<u8>(bytes, hasher),
            FieldKind::U16 => whole::<u16>(bytes, hasher),
            FieldKind::U32 => whole::<u32>(bytes, hasher),
            FieldKind::U64 => whole::<u64>(bytes, hasher),
            FieldKind::I8 => whole::<i8>(bytes, hasher),
            FieldKind::I16 => whole::<i16>(bytes, hasher),
            FieldKind::I32 => whole::<i32>(bytes, hasher),
            FieldKind::I64 => whole::<i64>(bytes, hasher),
            FieldKind::F32 => whole::<f32>(bytes, hasher),
            FieldKind::F64 => whole::<f64>(bytes, hasher),
            FieldKind::Id => whole::<StableId>(bytes, hasher),
            FieldKind::Array(item, _) => {
                let size = item.bytes().unwrap_or(1).max(1);
                bytes.chunks_exact(size).for_each(|b| item.hash(b, hasher));
            }
            FieldKind::Text | FieldKind::List(_) => {}
        }
    }
}

/// One field of a component described at run time.
#[derive(Clone, PartialEq, Debug)]
pub struct FieldSpec {
    /// Its name in scene files and commands.
    pub name: String,
    /// What it is.
    pub docs: String,
    /// Its type: a number, a flag, an ID, or a fixed array of one of those.
    pub kind: FieldKind,
    /// The unit of a number; empty for other fields.
    pub units: String,
    /// The smallest allowed number, for each element.
    pub min: Option<f64>,
    /// The largest allowed number, for each element.
    pub max: Option<f64>,
    /// The value in a new component; zero when `None`.
    pub default: Option<Value>,
}

/// A component described at run time.
///
/// ```
/// use valkyrie_ecs::{ComponentSpec, FieldKind, FieldSpec, Value, World};
///
/// let fuel = FieldSpec {
///     name: "litres".into(),
///     docs: "What is left.".into(),
///     kind: FieldKind::F32,
///     units: "l".into(),
///     min: Some(0.0),
///     max: None,
///     default: Some(Value::F32(40.0)),
/// };
/// let tank = ComponentSpec { name: "Tank".into(), version: 1, docs: "Holds fuel.".into(), fields: vec![fuel] };
///
/// let mut world = World::new(1);
/// world.register_dynamic(&tank)?;
/// let car = world.spawn(())?;
/// world.add_named(car, "Tank")?;
/// assert_eq!(world.field(car, "Tank", "litres")?, Value::F32(40.0));
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct ComponentSpec {
    /// The name in scene files and commands.
    pub name: String,
    /// Raised when the fields change in a way that old data must be upgraded for.
    pub version: u32,
    /// What it is.
    pub docs: String,
    /// The fields in their order.
    pub fields: Vec<FieldSpec>,
}

#[derive(PartialEq)]
struct Layout {
    stride: usize,
    /// Kind, place and size of each field within a row.
    fields: Vec<(FieldKind, usize, usize)>,
    default: Vec<u8>,
}

/// Rows of a run-time component, packed one after another.
struct DynColumn {
    layout: Arc<Layout>,
    rows: usize,
    bytes: Vec<u8>,
}

impl DynColumn {
    fn row(&self, row: usize) -> &[u8] {
        &self.bytes[row * self.layout.stride..][..self.layout.stride]
    }

    fn cell(&self, row: usize, field: usize) -> Option<(FieldKind, &[u8])> {
        let &(kind, at, size) = self.layout.fields.get(field)?;
        Some((kind, &self.row(row)[at..at + size]))
    }

    fn cell_mut(&mut self, row: usize, field: usize) -> Option<(FieldKind, &mut [u8])> {
        let &(kind, at, size) = self.layout.fields.get(field)?;
        let start = row * self.layout.stride + at;
        Some((kind, &mut self.bytes[start..start + size]))
    }

    fn other(source: &dyn Column) -> &DynColumn {
        source.as_any().downcast_ref().expect("a column holds the type of its component id")
    }
}

impl Column for DynColumn {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn copy(&self) -> Arc<dyn Column> {
        Arc::new(DynColumn { layout: self.layout.clone(), rows: self.rows, bytes: self.bytes.clone() })
    }

    fn push_from(&mut self, source: &dyn Column, row: usize) {
        self.bytes.extend_from_slice(Self::other(source).row(row));
        self.rows += 1;
    }

    fn copy_from(&mut self, row: usize, source: &dyn Column, source_row: usize) {
        let stride = self.layout.stride;
        self.bytes[row * stride..][..stride].copy_from_slice(Self::other(source).row(source_row));
    }

    fn swap_remove_row(&mut self, row: usize) {
        let stride = self.layout.stride;
        let last = (self.rows - 1) * stride;
        self.bytes.copy_within(last..last + stride, row * stride);
        self.pop_row();
    }

    fn pop_row(&mut self) {
        self.rows -= 1;
        self.bytes.truncate(self.rows * self.layout.stride);
    }

    fn field(&self, row: usize, field: usize, _: &Stores) -> Option<Value> {
        let (kind, bytes) = self.cell(row, field)?;
        kind.read(bytes)
    }

    fn set_field(&mut self, row: usize, field: usize, value: &Value, _: &mut Stores) -> bool {
        let Some((kind, at)) = self.cell_mut(row, field) else { return false };
        // Written aside first: a value that fits only partly must not leave a trace.
        let mut fresh = at.to_vec();
        let fits = kind.write(value, &mut fresh);
        if fits {
            at.copy_from_slice(&fresh);
        }
        fits
    }

    fn hash_row(&self, row: usize, _: &Stores, hasher: &mut Hasher64) {
        for field in 0..self.layout.fields.len() {
            let (kind, bytes) = self.cell(row, field).expect("in range");
            kind.hash(bytes, hasher);
        }
    }

    fn mark(&self, _: &mut Marks) {}

    fn read_bytes(&self, field: usize, out: &mut Vec<u8>) {
        let Some(&(_, at, size)) = self.layout.fields.get(field) else { return };
        let stride = self.layout.stride;
        // A component of one field is a column of it already.
        if size == stride {
            out.extend_from_slice(&self.bytes);
        } else {
            out.reserve(self.rows * size);
            self.bytes.chunks_exact(stride).for_each(|row| out.extend_from_slice(&row[at..at + size]));
        }
    }

    fn write_rows(&mut self, field: usize, size: usize, new: &[u8], old: &[u8]) -> bool {
        let Some(&(kind, at, width)) = self.layout.fields.get(field) else { return false };
        if width != size {
            return false;
        }
        // Rows that are the same get the bytes they have, so numbers need no look at each.
        if kind.takes_any_bytes() {
            if size == self.layout.stride && new.len() == self.bytes.len() {
                self.bytes.copy_from_slice(new);
            } else {
                let rows = self.bytes.chunks_exact_mut(self.layout.stride);
                rows.zip(new.chunks_exact(size)).for_each(|(row, new)| row[at..at + size].copy_from_slice(new));
            }
            return true;
        }
        let mut fine = true;
        let rows = self.bytes.chunks_exact_mut(self.layout.stride);
        for (row, (new, old)) in rows.zip(new.chunks_exact(size).zip(old.chunks_exact(size))) {
            if new == old {
                continue;
            }
            if kind.read(new).is_some() {
                row[at..at + size].copy_from_slice(new);
            } else {
                fine = false;
            }
        }
        fine
    }

    fn write_bytes(&mut self, row: usize, field: usize, bytes: &[u8]) -> bool {
        match self.cell_mut(row, field) {
            Some((kind, at)) if at.len() == bytes.len() && kind.read(bytes).is_some() => {
                at.copy_from_slice(bytes);
                true
            }
            _ => false,
        }
    }
}

/// What the registry keeps of a spec, and the column maker for it.
fn info_of(spec: &ComponentSpec) -> Result<(ComponentInfo, Arc<Layout>)> {
    let bad = |what: String| Error::new("ecs.bad_component", what, "fix the component's definition");
    let mut fields = Vec::new();
    let mut layout = Layout { stride: 0, fields: Vec::new(), default: Vec::new() };
    for field in &spec.fields {
        if spec.fields.iter().filter(|f| f.name == field.name).count() > 1 {
            return Err(bad(format!("`{}` has two fields called `{}`", spec.name, field.name)));
        }
        let size = field.kind.bytes().filter(|&s| s > 0).ok_or_else(|| {
            bad(format!("`{}.{}` is text or a list, which only compiled components have", spec.name, field.name))
        })?;
        layout.fields.push((field.kind, layout.stride, size));
        if layout.stride + size > MOST_ROW {
            let size = layout.stride + size;
            return Err(bad(format!("`{}` takes {size} bytes an entity, more than {MOST_ROW}", spec.name)));
        }
        layout.default.resize(layout.stride + size, 0);
        let info = FieldInfo {
            name: keep(&field.name),
            docs: keep(&field.docs),
            kind: field.kind,
            units: keep(&field.units),
            min: field.min,
            max: field.max,
        };
        if let Some(value) = &field.default {
            info.check_range(value)?;
            if !field.kind.write(value, &mut layout.default[layout.stride..]) {
                return Err(bad(format!("`{value}` is not a default for `{}.{}`", spec.name, field.name)));
            }
        }
        layout.stride += size;
        fields.push(info);
    }
    let fields = keep_fields(fields);
    let layout = Arc::new(layout);
    let (empty, one) = (layout.clone(), layout.clone());
    let info = ComponentInfo {
        name: keep(&spec.name),
        version: spec.version,
        docs: keep(&spec.docs),
        fields,
        size: layout.stride,
        name_hash: hash_str(&spec.name),
        new_column: Arc::new(move || Box::new(DynColumn { layout: empty.clone(), rows: 0, bytes: Vec::new() })),
        default_column: Arc::new(move || {
            Box::new(DynColumn { layout: one.clone(), rows: 1, bytes: one.default.clone() })
        }),
        dynamic: true,
    };
    Ok((info, layout))
}

fn same_shape(a: &ComponentInfo, b: &ComponentInfo) -> bool {
    a.fields.len() == b.fields.len() && a.fields.iter().zip(b.fields).all(|(a, b)| (a.name, a.kind) == (b.name, b.kind))
}

impl Registry {
    /// Adds a component described at run time. The same description again gives the same number.
    ///
    /// ```
    /// use valkyrie_ecs::{ComponentSpec, Registry};
    ///
    /// let tag = ComponentSpec { name: "Tag".into(), version: 1, docs: "A mark.".into(), fields: Vec::new() };
    /// let mut registry = Registry::default();
    /// assert_eq!(registry.register_dynamic(&tag)?, registry.register_dynamic(&tag)?);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn register_dynamic(&mut self, spec: &ComponentSpec) -> Result<ComponentId> {
        let (info, _) = info_of(spec)?;
        let Ok(id) = self.named(&spec.name) else { return Ok(self.add_info(info)) };
        let known = self.info(id);
        if !known.dynamic {
            return Err(Error::new(
                "ecs.duplicate_component",
                format!("the engine already has a component called `{}`", spec.name),
                "give the game's component another name, or make it a view of the engine's",
            ));
        }
        if !same_shape(known, &info) {
            return Err(Error::new(
                "ecs.layout_changed",
                format!("`{}` is registered with other fields", spec.name),
                "change its layout with World::change_component",
            ));
        }
        // Docs, units, ranges and defaults may have changed.
        *self.info_mut(id) = info;
        Ok(id)
    }
}

impl World {
    /// Adds a component described at run time; see [`ComponentSpec`].
    pub fn register_dynamic(&mut self, spec: &ComponentSpec) -> Result<ComponentId> {
        self.registry.register_dynamic(spec)
    }

    /// Gives a run-time component new fields, converting every value by field name, and returns
    /// what could not be carried over: one line per field that was dropped or filled in.
    /// Snapshots taken before belong to the old layout and must not be restored.
    pub fn change_component(&mut self, spec: &ComponentSpec) -> Result<Vec<String>> {
        let Ok(id) = self.registry.named(&spec.name) else {
            self.registry.register_dynamic(spec)?;
            return Ok(Vec::new());
        };
        if !self.registry.info(id).dynamic {
            return self.registry.register_dynamic(spec).map(|_| Vec::new());
        }
        let (info, layout) = info_of(spec)?;
        let old: Vec<FieldInfo> = self.registry.info(id).fields.to_vec();
        // Nothing to convert: what may have changed is docs, units and defaults, which no
        // stored value depends on.
        let limits = |f: &FieldInfo| (f.min.map(f64::to_bits), f.max.map(f64::to_bits));
        if same_shape(self.registry.info(id), &info) && old.iter().zip(info.fields).all(|(a, b)| limits(a) == limits(b))
        {
            *self.registry.info_mut(id) = info;
            return Ok(Vec::new());
        }
        let mut report = BTreeSet::new();
        for field in &old {
            if !info.fields.iter().any(|f| f.name == field.name) {
                report.insert(format!("{}.{}: dropped", spec.name, field.name));
            }
        }
        let stamp = self.next_stamp();
        for table in &mut self.state.tables {
            let Some(column) = table.column_of(id) else { continue };
            for page in &mut table.pages {
                let slot = &mut page.slots[column];
                let source = DynColumn::other(&*slot.data);
                let mut fresh = DynColumn { layout: layout.clone(), rows: 0, bytes: Vec::new() };
                for row in 0..source.rows {
                    fresh.bytes.extend_from_slice(&layout.default);
                    fresh.rows += 1;
                    for (index, field) in info.fields.iter().enumerate() {
                        let carried = old.iter().position(|f| f.name == field.name).and_then(|was| {
                            let value = source.field(row, was, &Stores::default())?;
                            field.check_range(&value).ok()?;
                            fresh.set_field(row, index, &value, &mut Stores::default()).then_some(())
                        });
                        if carried.is_none() {
                            report.insert(format!("{}.{}: filled with its default", spec.name, field.name));
                        }
                    }
                }
                slot.data = Arc::new(fresh);
                slot.touch(stamp);
            }
        }
        *self.registry.info_mut(id) = info;
        self.drop_caches();
        Ok(report.into_iter().collect())
    }
}

/// A type whose values code that only knows names can read, such as an event.
///
/// ```
/// use valkyrie_ecs::{Events, FieldKind, Record, World};
///
/// #[derive(Clone)]
/// struct Hit {
///     strength: f32,
/// }
///
/// impl Record for Hit {
///     const NAME: &'static str = "Hit";
///     const FIELDS: &'static [(&'static str, FieldKind)] = &[("strength", FieldKind::F32)];
///     fn put(&self, _field: usize, out: &mut [u8]) {
///         out.copy_from_slice(&self.strength.to_le_bytes());
///     }
/// }
///
/// let mut world = World::new(1);
/// world.insert_resource(Events::<Hit>::default());
/// world.publish::<Events<Hit>>()?;
/// assert_eq!(world.published("Hit")?, Hit::FIELDS);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub trait Record: Clone + Send + Sync + 'static {
    /// The name code asks for it by.
    const NAME: &'static str;
    /// The fields and their types, none of them text or a list.
    const FIELDS: &'static [(&'static str, FieldKind)];
    /// Writes field `field` into `out`, which is exactly as long as its kind.
    fn put(&self, field: usize, out: &mut [u8]);
}

/// A resource that holds a list of [`Record`]s.
pub trait Records: Resource {
    /// What it holds.
    type Record: Record;
    /// The values, in a fixed order.
    fn records(&self) -> &[Self::Record];
}

impl<E: Record> Records for Events<E> {
    type Record = E;

    fn records(&self) -> &[E] {
        self.read()
    }
}

/// How to reach one published resource without knowing its type.
#[derive(Clone, Copy)]
pub(crate) struct Published {
    pub fields: &'static [(&'static str, FieldKind)],
    setup: fn(&mut Setup<'_>) -> Result<()>,
    read: fn(&dyn AnyResource, usize, &mut Vec<u8>) -> usize,
}

fn want_records<R: Records>(setup: &mut Setup<'_>) -> Result<()> {
    crate::system::want_resource::<R>(setup, false)
}

fn read_records<R: Records>(resource: &dyn AnyResource, field: usize, out: &mut Vec<u8>) -> usize {
    let records = resource.as_any().downcast_ref::<R>().expect("the resource it was published as").records();
    let size = <R::Record>::FIELDS[field].1.bytes().expect("checked when published");
    let start = out.len();
    out.resize(start + records.len() * size, 0);
    records.iter().zip(out[start..].chunks_exact_mut(size)).for_each(|(r, out)| r.put(field, out));
    records.len()
}

impl World {
    /// Lets code that only knows names read a resource that is already inserted.
    pub fn publish<R: Records>(&mut self) -> Result<()> {
        let name = <R::Record>::NAME;
        if <R::Record>::FIELDS.iter().any(|f| f.1.bytes().is_none_or(|b| b == 0)) {
            return Err(Error::new(
                "ecs.bad_record",
                format!("`{name}` has a field that is not plain data"),
                "use numbers, flags, IDs and fixed arrays of those",
            ));
        }
        if self.resource::<R>().is_none() {
            return Err(Error::new(
                "ecs.no_resource",
                format!("`{name}` was not inserted before publishing"),
                "call insert_resource first",
            ));
        }
        let entry = Published { fields: <R::Record>::FIELDS, setup: want_records::<R>, read: read_records::<R> };
        self.published.insert(name, entry);
        Ok(())
    }

    /// The fields of a published list, or an error that names the closest one.
    pub fn published(&self, name: &str) -> Result<&'static [(&'static str, FieldKind)]> {
        self.find_published(name).map(|p| p.fields)
    }

    fn find_published(&self, name: &str) -> Result<Published> {
        self.published.get(name).copied().ok_or_else(|| {
            let known: Vec<&str> = self.published.keys().copied().collect();
            let fix = match crate::component::nearest(name, known.iter().copied()) {
                Some(close) => format!("did you mean `{close}`?"),
                None => format!("there is: {}", known.join(", ")),
            };
            Error::new("ecs.unknown_record", format!("nothing called `{name}` can be read"), fix)
        })
    }
}

/// The fields of one component a run-time query asks for.
#[derive(Clone, Debug)]
pub struct DynColumnAsk {
    /// The component.
    pub component: String,
    /// The fields and the kinds the caller takes them to be; a difference is an error.
    pub fields: Vec<(String, FieldKind)>,
    /// Whether it writes them.
    pub write: bool,
}

/// One query of a run-time system.
#[derive(Clone, Default, Debug)]
pub struct DynQuery {
    /// What it reads and writes, in the order it takes them.
    pub columns: Vec<DynColumnAsk>,
    /// Components an entity must also have.
    pub with: Vec<String>,
    /// Components an entity must not have.
    pub without: Vec<String>,
}

/// Everything a run-time system touches. The scheduler orders it by this, like any system.
#[derive(Clone, Default, Debug)]
pub struct DynAccess {
    /// Its queries.
    pub queries: Vec<DynQuery>,
    /// Published lists it reads, with the fields it takes, by name.
    pub records: Vec<(String, Vec<(String, FieldKind)>)>,
    /// Whether it draws random numbers from the stream of its own name.
    pub random: bool,
    /// Whether it keeps a number between ticks. A system described at run time has nowhere else
    /// to keep anything that a copy of the World would carry over.
    pub memory: bool,
}

/// A system that is described at run time.
pub trait DynSystem: Send + Sync + 'static {
    /// What it touches. Asked when the schedule is built.
    fn access(&self) -> DynAccess;
    /// One call per tick.
    fn run(&mut self, run: &mut DynRun<'_, '_>);
    /// The most memory of its own it has used, in bytes, when it has some. For reports only.
    fn memory_used(&self) -> Option<u64> {
        None
    }
}

/// Where the fields of one asked component are.
struct Asked {
    /// Their places in the component.
    fields: Vec<usize>,
    /// What each may hold.
    limits: Vec<FieldInfo>,
    sizes: Vec<usize>,
}

/// The pages one query sees this tick.
pub struct DynPages<'a, 'w> {
    pages: Vec<PageView<'w>>,
    asked: &'a [Asked],
    stamp: u64,
}

impl DynPages<'_, '_> {
    /// How many entities the query sees.
    pub fn len(&self) -> usize {
        self.pages.iter().map(|p| p.ids.len()).sum()
    }

    /// True when it sees none.
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// Appends their IDs, in the order every column is read in.
    pub fn ids(&self, out: &mut Vec<StableId>) {
        self.pages.iter().for_each(|p| out.extend_from_slice(p.ids));
    }

    /// Appends the bytes of one field of one asked component, an entity after another.
    pub fn read(&self, column: usize, field: usize, out: &mut Vec<u8>) {
        let index = self.asked[column].fields[field];
        for page in &self.pages {
            match page.columns[column].as_ref().expect("a required column") {
                ColumnRef::Read(slot) => slot.data.read_bytes(index, out),
                ColumnRef::Write(slot) => slot.data.read_bytes(index, out),
            }
        }
    }

    /// An error when [`DynPages::write`] with these bytes would put a number outside its
    /// field's range. Rows that keep the value they have are not asked about.
    pub fn out_of_range(&self, column: usize, field: usize, bytes: &[u8]) -> Option<Error> {
        let asked = &self.asked[column];
        let (index, size, limits) = (asked.fields[field], asked.sizes[field], asked.limits[field]);
        if limits.min.is_none() && limits.max.is_none() {
            return None;
        }
        let (mut at, mut old) = (0, Vec::new());
        for page in &self.pages {
            old.clear();
            match page.columns[column].as_ref()? {
                ColumnRef::Read(slot) => slot.data.read_bytes(index, &mut old),
                ColumnRef::Write(slot) => slot.data.read_bytes(index, &mut old),
            }
            let new = bytes.get(at..at + old.len())?;
            at += old.len();
            for (row, (new, old)) in new.chunks_exact(size).zip(old.chunks_exact(size)).enumerate() {
                let refused = (new != old).then(|| limits.kind.read(new)).flatten();
                if let Some(error) = refused.and_then(|value| limits.check_range(&value).err()) {
                    return Some(error.with_entity(page.ids[row]));
                }
            }
        }
        None
    }

    /// Takes new bytes for a field that was read, laid out the same way, and stores those rows
    /// that differ. Pages with none are left unchanged. Returns false, having stored the rest,
    /// when some bytes are no value of the field.
    pub fn write(&mut self, column: usize, field: usize, bytes: &[u8]) -> bool {
        let index = self.asked[column].fields[field];
        let size = self.asked[column].sizes[field];
        let (mut at, mut fine) = (0, true);
        let mut old = Vec::new();
        for page in &mut self.pages {
            let rows = page.ids.len();
            let Some(new) = bytes.get(at..at + rows * size) else { return false };
            at += rows * size;
            let Some(ColumnRef::Write(slot)) = &mut page.columns[column] else { return false };
            old.clear();
            slot.data.read_bytes(index, &mut old);
            if old == new {
                continue;
            }
            fine &= unshare(&mut slot.data).write_rows(index, size, new, &old);
            slot.touch(self.stamp);
        }
        fine && at == bytes.len()
    }
}

/// What a run-time system is given for one tick.
pub struct DynRun<'a, 'w> {
    /// The tick.
    pub time: Time,
    /// One for each query, in order.
    pub queries: Vec<DynPages<'a, 'w>>,
    /// The system's random stream, when it asked for one.
    pub random: Option<&'w mut Rng>,
    /// The system's number, when it asked for one: 0 at first, and part of the World's state.
    pub memory: Option<&'w mut u64>,
    records: Vec<(&'w dyn AnyResource, Published, &'a [usize])>,
    commands: Option<crate::commands::Commands<'w>>,
    log: &'w mut crate::log::LogBuffer,
    draw: &'w mut crate::draw::DrawBuffer,
}

impl<'w> DynRun<'_, 'w> {
    /// Appends the bytes of the asked fields of one published list, field after field, and
    /// returns how many values it holds.
    pub fn records(&self, which: usize, out: &mut Vec<u8>) -> usize {
        let (resource, published, fields) = &self.records[which];
        let mut count = 0;
        for &field in *fields {
            count = (published.read)(*resource, field, out);
        }
        count
    }

    /// The queue for changes to what entities there are, applied at the end of the tick.
    pub fn commands(&mut self) -> &mut crate::commands::Commands<'w> {
        self.commands.as_mut().expect("every run-time system has a queue")
    }

    /// Writes a line to the World's log.
    pub fn log(
        &mut self,
        level: crate::log::Level,
        entity: Option<StableId>,
        code: Option<&'static str>,
        text: String,
    ) {
        self.log.push((level, entity, code, text));
    }

    /// Draws into pictures of the World, as [`Draw`](crate::Draw) does.
    pub fn draw(&mut self, drawing: valkyrie_core::Drawing) {
        self.draw.push(drawing);
    }

    /// Counts drawings that were not kept, as those past [`DRAWINGS`](crate::DRAWINGS).
    pub fn left_undrawn(&mut self, count: u64) {
        self.draw.dropped += count;
    }
}

/// The scheduler's side of a [`DynSystem`].
pub(crate) struct DynNode {
    system: Box<dyn DynSystem>,
    access: DynAccess,
    queries: Vec<Vec<Asked>>,
    records: Vec<(Published, Vec<usize>)>,
}

impl DynNode {
    pub fn new(system: Box<dyn DynSystem>) -> Self {
        DynNode { system, access: DynAccess::default(), queries: Vec::new(), records: Vec::new() }
    }
}

/// The field's place, when it has the kind the caller takes it to be.
fn place(what: &str, field: &str, kind: FieldKind, found: Option<(usize, FieldKind)>, known: String) -> Result<usize> {
    let (index, real) = found.ok_or_else(|| {
        Error::new("ecs.unknown_field", format!("`{what}` has no field `{field}`"), format!("`{what}` has: {known}"))
    })?;
    if real != kind {
        return Err(Error::new(
            "ecs.wrong_field_type",
            format!("`{what}.{field}` is {real:?}, not {kind:?}"),
            "use the type the schema gives",
        ));
    }
    Ok(index)
}

impl System for DynNode {
    fn memory_used(&self) -> Option<u64> {
        self.system.memory_used()
    }

    fn setup(&mut self, setup: &mut Setup<'_>) -> Result<()> {
        self.access = self.system.access();
        self.queries.clear();
        self.records.clear();
        setup.take_log()?;
        setup.take_draw()?;
        for (name, fields) in &self.access.records {
            let published = setup.world.find_published(name)?;
            let known: Vec<&str> = published.fields.iter().map(|f| f.0).collect();
            let places = fields
                .iter()
                .map(|(field, kind)| {
                    let found = published.fields.iter().position(|f| f.0 == field).map(|i| (i, published.fields[i].1));
                    place(name, field, *kind, found, known.join(", "))
                })
                .collect::<Result<Vec<usize>>>()?;
            (published.setup)(setup)?;
            self.records.push((published, places));
        }
        for query in &self.access.queries {
            let mut plan = QueryPlan::default();
            let mut asked = Vec::new();
            for column in &query.columns {
                let id = setup.world.registry.named(&column.component)?;
                let info = setup.world.registry.info(id);
                let known: Vec<&str> = info.fields.iter().map(|f| f.name).collect();
                let mut one = Asked { fields: Vec::new(), sizes: Vec::new(), limits: Vec::new() };
                for (field, kind) in &column.fields {
                    let found = info.fields.iter().position(|f| f.name == field).map(|i| (i, info.fields[i].kind));
                    let at = place(&column.component, field, *kind, found, known.join(", "))?;
                    one.fields.push(at);
                    one.limits.push(info.fields[at]);
                    one.sizes.push(kind.bytes().filter(|&b| b > 0).ok_or_else(|| {
                        Error::new(
                            "ecs.not_plain_data",
                            format!("`{}.{field}` is text or a list, which game code cannot take", column.component),
                            "leave the field out",
                        )
                    })?);
                }
                if plan.wanted.iter().any(|w| w.component == id) {
                    return Err(Error::new(
                        "ecs.aliasing_query",
                        format!("a query asks twice for `{}`", column.component),
                        "ask for each component once",
                    ));
                }
                plan.wanted.push(Wanted { component: id, write: column.write, optional: false });
                asked.push(one);
            }
            for (names, into) in [(&query.with, &mut plan.with), (&query.without, &mut plan.without)] {
                for name in names {
                    into.push(setup.world.registry.named(name)?);
                }
            }
            setup.add_query(plan)?;
            self.queries.push(asked);
        }
        if self.access.random {
            setup.world.stream(setup.name);
            setup.access.push(Access::Stream(setup.name.to_string()));
        }
        if self.access.memory {
            setup.world.keep_system_memory(setup.name);
            setup.access.push(Access::Memory(setup.name.to_string()));
        }
        Ok(())
    }

    fn run(&mut self, mut given: Given<'_>) {
        let records = self
            .records
            .iter()
            .map(|(published, fields)| match given.grant() {
                Grant::Read(resource) => (resource, *published, fields.as_slice()),
                _ => unreachable!("grants follow access"),
            })
            .collect();
        let stamp = given.stamp;
        let queries = self
            .queries
            .iter()
            .map(|asked| match given.grant() {
                Grant::Query(pages) => DynPages { pages, asked, stamp },
                _ => unreachable!("grants follow access"),
            })
            .collect();
        let random = self.access.random.then(|| match given.grant() {
            Grant::Stream(rng) => rng,
            _ => unreachable!("grants follow access"),
        });
        let memory = self.access.memory.then(|| match given.grant() {
            Grant::Memory(number) => number,
            _ => unreachable!("grants follow access"),
        });
        let commands = Some(given.commands());
        let time = given.time;
        let (log, draw) = (given.log(), given.draw());
        self.system.run(&mut DynRun { time, queries, random, memory, records, commands, log, draw });
    }
}

impl World {
    /// The number a system described at run time keeps between ticks; 0 if it keeps none.
    ///
    /// ```
    /// use valkyrie_ecs::World;
    ///
    /// assert_eq!(World::new(1).system_memory("drive"), 0);
    /// ```
    pub fn system_memory(&self, system: &str) -> u64 {
        self.state.memories.get(system).copied().unwrap_or(0)
    }

    /// Sets the number a system keeps back to 0, as when its code is loaded again.
    ///
    /// ```
    /// use valkyrie_ecs::World;
    ///
    /// let mut world = World::new(1);
    /// world.forget_system_memory("drive");
    /// assert_eq!(world.system_memory("drive"), 0);
    /// ```
    pub fn forget_system_memory(&mut self, system: &str) {
        self.state.memories.remove(system);
    }

    pub(crate) fn keep_system_memory(&mut self, system: &str) {
        self.state.memories.entry(system.to_string()).or_insert(0);
    }
}
