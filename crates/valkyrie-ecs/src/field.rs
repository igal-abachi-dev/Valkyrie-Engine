//! What a component field may be, and its value when read or written by name.

use crate::store::{List, Marks, Stores, Text};
use std::fmt;
use valkyrie_core::{Hasher64, StableId};

/// The type of a field.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FieldKind {
    /// `bool`.
    Bool,
    /// `u8`.
    U8,
    /// `u16`.
    U16,
    /// `u32`.
    U32,
    /// `u64`.
    U64,
    /// `i8`.
    I8,
    /// `i16`.
    I16,
    /// `i32`.
    I32,
    /// `i64`.
    I64,
    /// `f32`.
    F32,
    /// `f64`.
    F64,
    /// A reference to another entity by its `StableId`.
    Id,
    /// Text kept in a side store.
    Text,
    /// A fixed number of values.
    Array(&'static FieldKind, usize),
    /// Any number of values, kept in a side store.
    List(&'static FieldKind),
}

/// The value of one field, independent of its Rust type. Used by name-based access, scene
/// files and agents.
#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    /// True or false.
    Bool(bool),
    /// A signed whole number.
    Int(i64),
    /// An unsigned whole number.
    UInt(u64),
    /// A 32-bit float.
    F32(f32),
    /// A 64-bit float.
    F64(f64),
    /// A reference to an entity.
    Id(StableId),
    /// Text.
    Text(String),
    /// An array or a list.
    List(Vec<Value>),
}

impl Value {
    /// Any number as a float.
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Value::Int(v) => Some(v as f64),
            Value::UInt(v) => Some(v as f64),
            Value::F32(v) => Some(f64::from(v)),
            Value::F64(v) => Some(v),
            _ => None,
        }
    }

    fn as_i128(&self) -> Option<i128> {
        match *self {
            Value::Int(v) => Some(i128::from(v)),
            Value::UInt(v) => Some(i128::from(v)),
            _ => None,
        }
    }
}

/// Written as in a `.valk` file. Floats print the shortest text that reads back to the same
/// bits.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(v) => write!(f, "{v}"),
            Value::Int(v) => write!(f, "{v}"),
            Value::UInt(v) => write!(f, "{v}"),
            // `nan` alone would lose the bits.
            Value::F32(v) if v.is_nan() => write!(f, "nan:0x{:08x}", v.to_bits()),
            Value::F64(v) if v.is_nan() => write!(f, "nan:0x{:016x}", v.to_bits()),
            Value::F32(v) => write!(f, "{v:?}"),
            Value::F64(v) => write!(f, "{v:?}"),
            Value::Id(v) => write!(f, "@{v}"),
            Value::Text(v) => {
                f.write_str("\"")?;
                for c in v.chars() {
                    match c {
                        '"' => f.write_str("\\\"")?,
                        '\\' => f.write_str("\\\\")?,
                        '\n' => f.write_str("\\n")?,
                        '\r' => f.write_str("\\r")?,
                        '\t' => f.write_str("\\t")?,
                        c if c.is_control() => write!(f, "\\u{{{:x}}}", u32::from(c))?,
                        c => write!(f, "{c}")?,
                    }
                }
                f.write_str("\"")
            }
            Value::List(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_str("]")
            }
        }
    }
}

/// The bytes of one field of every row, one after another. For `#[derive(Component)]`.
#[doc(hidden)]
pub fn column_bytes<C, T: Field>(column: &[C], out: &mut Vec<u8>, field: impl Fn(&C) -> &T) {
    if T::BYTES == 0 {
        return;
    }
    let start = out.len();
    out.resize(start + column.len() * T::BYTES, 0);
    for (row, out) in column.iter().zip(out[start..].chunks_exact_mut(T::BYTES)) {
        field(row).put_bytes(out);
    }
}

/// Stores one field of every row whose bytes in `new` differ from those in `old`, both laid out
/// as [`column_bytes`] gives them. False when some are no value of the field; the rest are stored.
/// For `#[derive(Component)]`.
#[doc(hidden)]
pub fn column_from_bytes<C, T: Field>(
    column: &mut [C],
    new: &[u8],
    old: &[u8],
    field: impl Fn(&mut C) -> &mut T,
) -> bool {
    if T::BYTES == 0 {
        return true;
    }
    let mut fine = true;
    let pairs = new.chunks_exact(T::BYTES).zip(old.chunks_exact(T::BYTES));
    for (row, (new, old)) in column.iter_mut().zip(pairs) {
        if new != old {
            match T::from_bytes(new) {
                Some(value) => *field(row) = value,
                None => fine = false,
            }
        }
    }
    fine
}

/// A type a component field may have: fixed size, no pointers.
pub trait Field: Copy + Default + Send + Sync + 'static {
    /// How the schema and scene files see it.
    const KIND: FieldKind;

    /// The value, with text and lists looked up in their stores.
    fn to_value(&self, stores: &Stores) -> Value;

    /// The field for a value, or `None` when the value has the wrong type or does not fit.
    fn from_value(value: &Value, stores: &mut Stores) -> Option<Self>;

    /// Adds the value to a state hash. Text and lists are hashed by what they hold.
    fn hash(&self, stores: &Stores, hasher: &mut Hasher64);

    /// Notes the side-store entries this value points to, so that they are kept.
    fn mark(&self, _marks: &mut Marks) {}

    #[doc(hidden)]
    /// Bytes of the value as plain data; 0 for text and lists, which are not plain data.
    const BYTES: usize = 0;

    #[doc(hidden)]
    /// Writes the value into `out`, which is `BYTES` long, little-endian.
    #[inline]
    fn put_bytes(&self, _out: &mut [u8]) {}

    #[doc(hidden)]
    /// The value those bytes hold, or `None` when they hold none.
    #[inline]
    fn from_bytes(_bytes: &[u8]) -> Option<Self> {
        None
    }
}

/// A field that points to nothing in a side store, and so may be an element of a [`List`].
pub trait Item: Field {}

impl Field for bool {
    const KIND: FieldKind = FieldKind::Bool;

    fn to_value(&self, _: &Stores) -> Value {
        Value::Bool(*self)
    }

    fn from_value(value: &Value, _: &mut Stores) -> Option<Self> {
        match value {
            Value::Bool(v) => Some(*v),
            _ => None,
        }
    }

    fn hash(&self, _: &Stores, hasher: &mut Hasher64) {
        hasher.write_u64(u64::from(*self));
    }

    const BYTES: usize = 1;

    #[inline]
    fn put_bytes(&self, out: &mut [u8]) {
        out[0] = u8::from(*self);
    }

    #[inline]
    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0] => Some(false),
            [1] => Some(true),
            _ => None,
        }
    }
}

impl Item for bool {}

macro_rules! whole {
    ($($ty:ty => $kind:ident, $variant:ident as $wide:ty;)*) => {$(
        impl Field for $ty {
            const KIND: FieldKind = FieldKind::$kind;

            fn to_value(&self, _: &Stores) -> Value {
                Value::$variant(*self as $wide)
            }

            fn from_value(value: &Value, _: &mut Stores) -> Option<Self> {
                <$ty>::try_from(value.as_i128()?).ok()
            }

            fn hash(&self, _: &Stores, hasher: &mut Hasher64) {
                hasher.write_u64(*self as u64);
            }

            const BYTES: usize = std::mem::size_of::<$ty>();

            #[inline]
            fn put_bytes(&self, out: &mut [u8]) {
                out.copy_from_slice(&self.to_le_bytes());
            }

            #[inline]
            fn from_bytes(bytes: &[u8]) -> Option<Self> {
                Some(<$ty>::from_le_bytes(bytes.try_into().ok()?))
            }
        }

        impl Item for $ty {}
    )*};
}

whole! {
    u8 => U8, UInt as u64;
    u16 => U16, UInt as u64;
    u32 => U32, UInt as u64;
    u64 => U64, UInt as u64;
    i8 => I8, Int as i64;
    i16 => I16, Int as i64;
    i32 => I32, Int as i64;
    i64 => I64, Int as i64;
}

impl Field for f32 {
    const KIND: FieldKind = FieldKind::F32;

    fn to_value(&self, _: &Stores) -> Value {
        Value::F32(*self)
    }

    fn from_value(value: &Value, _: &mut Stores) -> Option<Self> {
        match *value {
            Value::F32(v) => Some(v),
            // A 64-bit number is rounded; one too large for 32 bits is refused.
            _ => value.as_f64().filter(|v| !v.is_finite() || (*v as f32).is_finite()).map(|v| v as f32),
        }
    }

    fn hash(&self, _: &Stores, hasher: &mut Hasher64) {
        hasher.write_f32(*self);
    }

    const BYTES: usize = std::mem::size_of::<f32>();

    #[inline]
    fn put_bytes(&self, out: &mut [u8]) {
        out.copy_from_slice(&self.to_le_bytes());
    }

    #[inline]
    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(<f32>::from_le_bytes(bytes.try_into().ok()?))
    }
}

impl Item for f32 {}

impl Field for f64 {
    const KIND: FieldKind = FieldKind::F64;

    fn to_value(&self, _: &Stores) -> Value {
        Value::F64(*self)
    }

    fn from_value(value: &Value, _: &mut Stores) -> Option<Self> {
        value.as_f64()
    }

    fn hash(&self, _: &Stores, hasher: &mut Hasher64) {
        hasher.write_f64(*self);
    }

    const BYTES: usize = std::mem::size_of::<f64>();

    #[inline]
    fn put_bytes(&self, out: &mut [u8]) {
        out.copy_from_slice(&self.to_le_bytes());
    }

    #[inline]
    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(<f64>::from_le_bytes(bytes.try_into().ok()?))
    }
}

impl Item for f64 {}

impl Field for StableId {
    const KIND: FieldKind = FieldKind::Id;

    fn to_value(&self, _: &Stores) -> Value {
        Value::Id(*self)
    }

    fn from_value(value: &Value, _: &mut Stores) -> Option<Self> {
        match value {
            Value::Id(v) => Some(*v),
            _ => None,
        }
    }

    fn hash(&self, _: &Stores, hasher: &mut Hasher64) {
        hasher.write_u64(self.get());
    }

    const BYTES: usize = 8;

    #[inline]
    fn put_bytes(&self, out: &mut [u8]) {
        out.copy_from_slice(&self.get().to_le_bytes());
    }

    #[inline]
    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(StableId::new(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}

impl Item for StableId {}

impl<T: Field, const N: usize> Field for [T; N]
where
    [T; N]: Default,
{
    const KIND: FieldKind = FieldKind::Array(&T::KIND, N);

    fn to_value(&self, stores: &Stores) -> Value {
        Value::List(self.iter().map(|v| v.to_value(stores)).collect())
    }

    fn from_value(value: &Value, stores: &mut Stores) -> Option<Self> {
        let Value::List(items) = value else { return None };
        if items.len() != N {
            return None;
        }
        let mut out = Self::default();
        for (slot, item) in out.iter_mut().zip(items) {
            *slot = T::from_value(item, stores)?;
        }
        Some(out)
    }

    fn hash(&self, stores: &Stores, hasher: &mut Hasher64) {
        for v in self {
            v.hash(stores, hasher);
        }
    }

    fn mark(&self, marks: &mut Marks) {
        for v in self {
            v.mark(marks);
        }
    }

    const BYTES: usize = T::BYTES * N;

    #[inline]
    fn put_bytes(&self, out: &mut [u8]) {
        if T::BYTES > 0 {
            self.iter().zip(out.chunks_exact_mut(T::BYTES)).for_each(|(v, out)| v.put_bytes(out));
        }
    }

    #[inline]
    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if T::BYTES == 0 || bytes.len() != Self::BYTES {
            return None;
        }
        let mut out = Self::default();
        for (slot, bytes) in out.iter_mut().zip(bytes.chunks_exact(T::BYTES)) {
            *slot = T::from_bytes(bytes)?;
        }
        Some(out)
    }
}

impl<T: Item, const N: usize> Item for [T; N] where [T; N]: Default {}

impl Field for Text {
    const KIND: FieldKind = FieldKind::Text;

    fn to_value(&self, stores: &Stores) -> Value {
        Value::Text(stores.text(*self).unwrap_or_default().to_string())
    }

    fn from_value(value: &Value, stores: &mut Stores) -> Option<Self> {
        match value {
            Value::Text(v) => Some(stores.add_text(v)),
            _ => None,
        }
    }

    fn hash(&self, stores: &Stores, hasher: &mut Hasher64) {
        hasher.write_bytes(stores.text(*self).unwrap_or_default().as_bytes());
    }

    fn mark(&self, marks: &mut Marks) {
        marks.text(*self);
    }
}

impl<T: Item> Field for List<T> {
    const KIND: FieldKind = FieldKind::List(&T::KIND);

    fn to_value(&self, stores: &Stores) -> Value {
        Value::List(stores.list(*self).unwrap_or_default().iter().map(|v| v.to_value(stores)).collect())
    }

    fn from_value(value: &Value, stores: &mut Stores) -> Option<Self> {
        let Value::List(items) = value else { return None };
        let items: Option<Vec<T>> = items.iter().map(|v| T::from_value(v, stores)).collect();
        Some(stores.add_list(&items?))
    }

    fn hash(&self, stores: &Stores, hasher: &mut Hasher64) {
        let items = stores.list(*self).unwrap_or_default();
        hasher.write_u64(items.len() as u64);
        for v in items {
            v.hash(stores, hasher);
        }
    }

    fn mark(&self, marks: &mut Marks) {
        marks.list(*self);
    }
}
