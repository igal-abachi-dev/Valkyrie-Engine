//! The bytes that pass between the engine and game code in Wasm (`docs/game-boundary.md`).
//! Both sides use this module, so the layout is written once. All numbers are little-endian.
//!
//! What a module sends is not trusted: every read is bounds-checked, and a count is never
//! believed before the bytes it promises are there.

use crate::error::{Error, Result};

/// The version of the boundary. It changes when bytes are laid out differently.
pub const VERSION: u32 = 2;

/// The type of a field, as far as plain data goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scalar {
    /// One byte, 0 or 1.
    Bool,
    /// Whole numbers.
    U8,
    /// Whole numbers.
    U16,
    /// Whole numbers.
    U32,
    /// Whole numbers.
    U64,
    /// Whole numbers with a sign.
    I8,
    /// Whole numbers with a sign.
    I16,
    /// Whole numbers with a sign.
    I32,
    /// Whole numbers with a sign.
    I64,
    /// A number.
    F32,
    /// A number in double precision.
    F64,
    /// The ID of an entity.
    Id,
}

const SCALARS: [Scalar; 12] = [
    Scalar::Bool,
    Scalar::U8,
    Scalar::U16,
    Scalar::U32,
    Scalar::U64,
    Scalar::I8,
    Scalar::I16,
    Scalar::I32,
    Scalar::I64,
    Scalar::F32,
    Scalar::F64,
    Scalar::Id,
];

impl Scalar {
    /// Bytes of one value.
    pub const fn size(self) -> usize {
        match self {
            Scalar::Bool | Scalar::U8 | Scalar::I8 => 1,
            Scalar::U16 | Scalar::I16 => 2,
            Scalar::U32 | Scalar::I32 | Scalar::F32 => 4,
            Scalar::U64 | Scalar::I64 | Scalar::F64 | Scalar::Id => 8,
        }
    }
}

/// A field's type: one value, or a fixed array of them.
///
/// ```
/// use valkyrie_core::abi::{Kind, Scalar};
///
/// assert_eq!(Kind::array(Scalar::F32, 3).size(), 12);
/// assert_eq!(Kind::one(Scalar::Bool).size(), 1);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Kind {
    /// What each element is.
    pub scalar: Scalar,
    /// How many elements an array has; 0 for a single value.
    pub count: u32,
}

impl Kind {
    /// A single value.
    pub const fn one(scalar: Scalar) -> Kind {
        Kind { scalar, count: 0 }
    }

    /// A fixed array.
    pub const fn array(scalar: Scalar, count: u32) -> Kind {
        Kind { scalar, count }
    }

    /// Bytes of one value of the field.
    pub const fn size(self) -> usize {
        self.scalar.size() * if self.count == 0 { 1 } else { self.count as usize }
    }
}

/// Appends values to a byte buffer.
#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    /// One byte.
    pub fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    /// Four bytes.
    pub fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    /// Eight bytes.
    pub fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    /// Four bytes.
    pub fn f32(&mut self, value: f32) {
        self.u32(value.to_bits());
    }

    /// Eight bytes.
    pub fn f64(&mut self, value: f64) {
        self.u64(value.to_bits());
    }

    /// Bytes whose number the reader already knows.
    pub fn raw(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    /// Bytes with their number before them.
    pub fn bytes(&mut self, bytes: &[u8]) {
        self.u32(bytes.len() as u32);
        self.raw(bytes);
    }

    /// A string.
    pub fn str(&mut self, text: &str) {
        self.bytes(text.as_bytes());
    }

    /// A field type.
    pub fn kind(&mut self, kind: Kind) {
        self.u8(SCALARS.iter().position(|s| *s == kind.scalar).expect("every scalar is listed") as u8);
        self.u32(kind.count);
    }

    /// A list, one element after another.
    pub fn list<T>(&mut self, items: &[T], mut each: impl FnMut(&mut Self, &T)) {
        self.u32(items.len() as u32);
        items.iter().for_each(|item| each(self, item));
    }
}

/// Takes values back out of bytes.
///
/// ```
/// use valkyrie_core::abi::{Reader, Writer};
///
/// let mut writer = Writer::default();
/// writer.str("lamp");
/// writer.u32(3);
///
/// let mut reader = Reader::new(&writer.0);
/// assert_eq!((reader.str()?, reader.u32()?), ("lamp".to_string(), 3));
/// assert!(reader.u8().is_err());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Reader<'a>(&'a [u8]);

/// The most a list may claim, whatever its bytes are.
const LONGEST: usize = 1 << 20;

fn short() -> Error {
    Error::new(
        "script.bad_bytes",
        "game code and engine disagree about the bytes between them",
        "build the module with this engine's `valkyrie-game`",
    )
}

impl<'a> Reader<'a> {
    /// Reads from the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Self {
        Reader(bytes)
    }

    /// The next `count` bytes.
    pub fn raw(&mut self, count: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or_else(short)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.raw(N)?.try_into().expect("as long as asked"))
    }

    /// One byte.
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    /// Four bytes.
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    /// Eight bytes.
    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// Four bytes.
    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }

    /// Eight bytes.
    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_bits(self.u64()?))
    }

    /// Bytes with their number before them.
    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let count = self.u32()? as usize;
        self.raw(count)
    }

    /// A string.
    pub fn str(&mut self) -> Result<String> {
        std::str::from_utf8(self.bytes()?).map(str::to_string).map_err(|_| short())
    }

    /// A field type.
    pub fn kind(&mut self) -> Result<Kind> {
        let scalar = *SCALARS.get(usize::from(self.u8()?)).ok_or_else(short)?;
        let count = self.u32()?;
        if count as usize > LONGEST {
            return Err(short());
        }
        Ok(Kind { scalar, count })
    }

    /// A list written by [`Writer::list`].
    pub fn list<T>(&mut self, mut each: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let count = self.u32()? as usize;
        // Every element takes at least a byte, so a count beyond what is left is a lie.
        if count > self.0.len() || count > LONGEST {
            return Err(short());
        }
        (0..count).map(|_| each(self)).collect()
    }

    /// An error unless every byte was read.
    pub fn end(&self) -> Result<()> {
        if self.0.is_empty() { Ok(()) } else { Err(short()) }
    }
}

/// One field of a component that game code defines.
#[derive(Clone, PartialEq, Debug)]
pub struct FieldDef {
    /// Its name.
    pub name: String,
    /// What it is.
    pub docs: String,
    /// Its type.
    pub kind: Kind,
    /// The unit of a number; empty for other fields.
    pub units: String,
    /// The smallest allowed number.
    pub min: Option<f64>,
    /// The largest allowed number.
    pub max: Option<f64>,
    /// The value in a new component, as bytes of its kind; empty for zero.
    pub default: Vec<u8>,
}

/// A component that game code defines.
#[derive(Clone, PartialEq, Debug)]
pub struct ComponentDef {
    /// The name in scene files and commands.
    pub name: String,
    /// Its data version.
    pub version: u32,
    /// What it is.
    pub docs: String,
    /// Its fields.
    pub fields: Vec<FieldDef>,
}

/// The fields of one component that a query takes.
#[derive(Clone, PartialEq, Debug)]
pub struct ColumnDef {
    /// The component.
    pub component: String,
    /// The fields and the types the game takes them to be.
    pub fields: Vec<(String, Kind)>,
    /// Whether the system writes them.
    pub write: bool,
}

/// One query.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct QueryDef {
    /// What it takes.
    pub columns: Vec<ColumnDef>,
    /// Components an entity must also have.
    pub with: Vec<String>,
    /// Components an entity must not have.
    pub without: Vec<String>,
}

/// One list the engine publishes, such as contacts.
#[derive(Clone, PartialEq, Debug)]
pub struct RecordDef {
    /// Its name.
    pub name: String,
    /// The fields the game takes.
    pub fields: Vec<(String, Kind)>,
}

/// One system of a game.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct SystemDef {
    /// Its name, unique in the game.
    pub name: String,
    /// The part of the tick it runs in, such as `game` or `post_physics`.
    pub stage: String,
    /// Systems it runs after.
    pub after: Vec<String>,
    /// Systems it runs before.
    pub before: Vec<String>,
    /// Its queries.
    pub queries: Vec<QueryDef>,
    /// Published lists it reads.
    pub records: Vec<RecordDef>,
    /// Whether it draws random numbers.
    pub random: bool,
}

/// What a module has.
///
/// ```
/// use valkyrie_core::abi::Manifest;
///
/// let empty = Manifest::default();
/// assert_eq!(Manifest::decode(&empty.encode())?, empty);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Manifest {
    /// The components it defines.
    pub components: Vec<ComponentDef>,
    /// Its systems.
    pub systems: Vec<SystemDef>,
}

fn write_named(writer: &mut Writer, fields: &[(String, Kind)]) {
    writer.list(fields, |w, (name, kind)| {
        w.str(name);
        w.kind(*kind);
    });
}

fn read_named(reader: &mut Reader<'_>) -> Result<Vec<(String, Kind)>> {
    reader.list(|r| Ok((r.str()?, r.kind()?)))
}

fn write_strings(writer: &mut Writer, strings: &[String]) {
    writer.list(strings, |w, s| w.str(s));
}

fn write_limit(writer: &mut Writer, limit: Option<f64>) {
    writer.u8(u8::from(limit.is_some()));
    writer.f64(limit.unwrap_or(0.0));
}

fn read_limit(reader: &mut Reader<'_>) -> Result<Option<f64>> {
    let set = reader.u8()? != 0;
    let value = reader.f64()?;
    Ok(set.then_some(value))
}

impl Manifest {
    /// The bytes of the manifest.
    pub fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::default();
        writer.list(&self.components, |w, c| {
            w.str(&c.name);
            w.u32(c.version);
            w.str(&c.docs);
            w.list(&c.fields, |w, f| {
                w.str(&f.name);
                w.str(&f.docs);
                w.kind(f.kind);
                w.str(&f.units);
                write_limit(w, f.min);
                write_limit(w, f.max);
                w.bytes(&f.default);
            });
        });
        writer.list(&self.systems, |w, s| {
            w.str(&s.name);
            w.str(&s.stage);
            write_strings(w, &s.after);
            write_strings(w, &s.before);
            w.list(&s.queries, |w, q| {
                w.list(&q.columns, |w, c| {
                    w.str(&c.component);
                    write_named(w, &c.fields);
                    w.u8(u8::from(c.write));
                });
                write_strings(w, &q.with);
                write_strings(w, &q.without);
            });
            w.list(&s.records, |w, r| {
                w.str(&r.name);
                write_named(w, &r.fields);
            });
            w.u8(u8::from(s.random));
        });
        writer.0
    }

    /// The manifest those bytes hold.
    pub fn decode(bytes: &[u8]) -> Result<Manifest> {
        let mut reader = Reader::new(bytes);
        let components = reader.list(|r| {
            Ok(ComponentDef {
                name: r.str()?,
                version: r.u32()?,
                docs: r.str()?,
                fields: r.list(|r| {
                    Ok(FieldDef {
                        name: r.str()?,
                        docs: r.str()?,
                        kind: r.kind()?,
                        units: r.str()?,
                        min: read_limit(r)?,
                        max: read_limit(r)?,
                        default: r.bytes()?.to_vec(),
                    })
                })?,
            })
        })?;
        let systems = reader.list(|r| {
            Ok(SystemDef {
                name: r.str()?,
                stage: r.str()?,
                after: r.list(Reader::str)?,
                before: r.list(Reader::str)?,
                queries: r.list(|r| {
                    Ok(QueryDef {
                        columns: r.list(|r| {
                            Ok(ColumnDef { component: r.str()?, fields: read_named(r)?, write: r.u8()? != 0 })
                        })?,
                        with: r.list(Reader::str)?,
                        without: r.list(Reader::str)?,
                    })
                })?,
                records: r.list(|r| Ok(RecordDef { name: r.str()?, fields: read_named(r)? }))?,
                random: r.u8()? != 0,
            })
        })?;
        reader.end()?;
        Ok(Manifest { components, systems })
    }
}
