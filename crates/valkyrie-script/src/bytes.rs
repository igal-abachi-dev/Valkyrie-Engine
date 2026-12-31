//! What goes into a call and what may come out of it. Everything a module sends is checked
//! before any of it is applied, so that a call either counts as a whole or not at all.

use valkyrie_core::Drawing;
use valkyrie_core::abi::{Kind, Reader, Scalar, SystemDef, Writer};
use valkyrie_core::{Error, Result, Rng, StableId};
use valkyrie_ecs::DRAWINGS;
use valkyrie_ecs::{DynPages, DynRun, FieldKind, Level, Named, Value};

/// The most entities one call may create or change by command, and the most lines it may log.
const MOST_COMMANDS: usize = 100_000;
const MOST_LINES: usize = 100;
const LONGEST_LINE: usize = 1000;

/// The bytes of one call, laid out as `valkyrie_core::abi` says.
pub(crate) fn input(system: &SystemDef, run: &DynRun<'_, '_>) -> Vec<u8> {
    let mut writer = Writer::default();
    writer.u64(run.time.tick.0);
    writer.f32(run.time.step_seconds);
    if let Some(random) = &run.random {
        random.state().iter().for_each(|&word| writer.u64(word));
    }
    let mut ids = Vec::new();
    // Room for all the columns at once: growing on the way copies what is there again and again.
    let bytes_of = |columns: &[valkyrie_core::abi::ColumnDef]| {
        columns.iter().flat_map(|c| &c.fields).map(|(_, kind)| kind.size()).sum::<usize>() + size_of::<u64>()
    };
    writer.0.reserve(system.queries.iter().zip(&run.queries).map(|(q, p)| p.len() * bytes_of(&q.columns) + 4).sum());
    for (query, pages) in system.queries.iter().zip(&run.queries) {
        ids.clear();
        pages.ids(&mut ids);
        writer.u32(ids.len() as u32);
        ids.iter().for_each(|id| writer.u64(id.get()));
        for (column, asked) in query.columns.iter().enumerate() {
            for field in 0..asked.fields.len() {
                pages.read(column, field, &mut writer.0);
            }
        }
    }
    let mut values = Vec::new();
    for list in 0..system.records.len() {
        values.clear();
        let count = run.records(list, &mut values);
        writer.u32(count as u32);
        writer.raw(&values);
    }
    writer.0
}

enum Command {
    Spawn(Vec<Named>),
    Despawn(StableId),
    Insert(StableId, Named),
    Remove(StableId, String),
}

/// What a call did, checked and not yet applied.
pub(crate) struct Output {
    random: Option<Rng>,
    /// Query, column, field and the new bytes of every written field.
    writes: Vec<(usize, usize, usize, Vec<u8>)>,
    commands: Vec<Command>,
    lines: Vec<(Level, Option<StableId>, String)>,
    drawings: Vec<Drawing>,
    /// Marks past what the World holds: read, and only counted.
    undrawn: u64,
}

fn wrong(message: String, fix: &str) -> Error {
    Error::new("script.bad_value", message, fix)
}

/// Numbers that are not numbers would stop physics, and so the engine, long after their writer.
fn check(kind: Kind, bytes: &[u8], field: impl Fn() -> String) -> Result<()> {
    let size = kind.scalar.size();
    let fine = match kind.scalar {
        Scalar::Bool => bytes.iter().all(|&b| b <= 1),
        Scalar::F32 => bytes.chunks_exact(size).all(|b| f32::from_le_bytes(b.try_into().expect("4")).is_finite()),
        Scalar::F64 => bytes.chunks_exact(size).all(|b| f64::from_le_bytes(b.try_into().expect("8")).is_finite()),
        _ => true,
    };
    if fine {
        return Ok(());
    }
    let fix = "look for a division by zero or a value not yet set";
    Err(wrong(format!("it wrote something that is no number or flag to {}", field()), fix))
}

fn named(reader: &mut Reader<'_>) -> Result<Named> {
    let component = reader.str()?;
    let fields = reader.list(|r| {
        let field = r.str()?;
        let kind = r.kind()?;
        let bytes = r.raw(kind.size())?;
        check(kind, bytes, || format!("`{component}.{field}`"))?;
        let value: Option<Value> = FieldKind::from(kind).read(bytes);
        let value = value.ok_or_else(|| wrong(format!("`{component}.{field}` has no value"), "give it one"))?;
        Ok((field, value))
    })?;
    Ok(Named { component, fields })
}

impl Output {
    /// Reads what `system` put out, given what each of its queries saw.
    pub(crate) fn parse(system: &SystemDef, queries: &[DynPages<'_, '_>], bytes: &[u8]) -> Result<Output> {
        let mut reader = Reader::new(bytes);
        let random = if system.random {
            Some(Rng::from_state([reader.u64()?, reader.u64()?, reader.u64()?, reader.u64()?]))
        } else {
            None
        };
        let mut writes = Vec::new();
        for (q, (query, pages)) in system.queries.iter().zip(queries).enumerate() {
            let rows = pages.len();
            for (c, column) in query.columns.iter().enumerate().filter(|c| c.1.write) {
                for (f, (name, kind)) in column.fields.iter().enumerate() {
                    let new = reader.raw(rows * kind.size())?;
                    check(*kind, new, || format!("`{}.{name}`", column.component))?;
                    if let Some(refused) = pages.out_of_range(c, f, new) {
                        let message = format!("`{}.{name}`: {}", column.component, refused.message());
                        let error = Error::new("script.out_of_range", message, refused.fix());
                        return Err(match refused.entity() {
                            Some(id) => error.with_entity(id),
                            None => error,
                        });
                    }
                    writes.push((q, c, f, new.to_vec()));
                }
            }
        }
        let count = reader.u32()? as usize;
        let too_many = || wrong(format!("it asked for {count} changes at once"), "spread them over ticks");
        if count > MOST_COMMANDS {
            return Err(too_many());
        }
        let mut commands = Vec::new();
        for _ in 0..count {
            commands.push(match reader.u8()? {
                0 => Command::Spawn(reader.list(named)?),
                1 => Command::Despawn(StableId::new(reader.u64()?)),
                2 => Command::Insert(StableId::new(reader.u64()?), named(&mut reader)?),
                3 => Command::Remove(StableId::new(reader.u64()?), reader.str()?),
                _ => return Err(wrong("it asked for a change there is no such kind of".into(), "rebuild it")),
            });
        }
        let count = reader.u32()? as usize;
        let mut lines = Vec::new();
        for at in 0..count {
            let level = match reader.u8()? {
                0 => Level::Info,
                1 => Level::Warn,
                _ => Level::Error,
            };
            let entity = Some(StableId::new(reader.u64()?)).filter(|id| *id != StableId::default());
            let mut said = reader.str()?;
            if at < MOST_LINES {
                if let Some((end, _)) = said.char_indices().nth(LONGEST_LINE) {
                    said.truncate(end);
                }
                lines.push((level, entity, said));
            }
        }
        let count = reader.u32()? as usize;
        // Drawing is only for show: too much of it must not change what the call does.
        let mut drawings = Vec::new();
        let mut undrawn = 0;
        for _ in 0..count {
            let drawing = Drawing::decode(&mut reader)?;
            // A place that is not a number would spoil the whole picture.
            if drawing.finite() {
                if drawings.len() < DRAWINGS {
                    drawings.push(drawing);
                } else {
                    undrawn += 1;
                }
            }
        }
        reader.end()?;
        Ok(Output { random, writes, commands, lines, drawings, undrawn })
    }

    /// Stores what the call did. Nothing here can fail: all of it was checked.
    pub(crate) fn apply(self, run: &mut DynRun<'_, '_>) {
        if let (Some(to), Some(from)) = (run.random.as_deref_mut(), self.random) {
            *to = from;
        }
        for (query, column, field, bytes) in self.writes {
            let stored = run.queries[query].write(column, field, &bytes);
            debug_assert!(stored, "the bytes were checked");
        }
        for command in self.commands {
            match command {
                Command::Spawn(parts) => run.commands().spawn_named(parts),
                Command::Despawn(id) => run.commands().despawn_id(id),
                Command::Insert(id, part) => run.commands().insert_named(id, part),
                Command::Remove(id, component) => run.commands().remove_named(id, component),
            }
        }
        for (level, entity, message) in self.lines {
            run.log(level, entity, None, message);
        }
        self.drawings.into_iter().for_each(|d| run.draw(d));
        run.left_undrawn(self.undrawn);
    }
}
