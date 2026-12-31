//! Save files: MessagePack, LZ4 and an HMAC-SHA256 tag, replaced in one step, with one backup.
//!
//! A Rust port of Helix-Save (github.com/igal-abachi-dev/Helix-Save, by the same owner). The
//! files are not compatible with the .NET library's.
//!
//! Layout, little-endian:
//! `"VSAV" | format u16 | flags u8 | kind [32] | schema u32 | saved_at_ms u64 |
//!  raw_len u32 | stored_len u32 | payload | tag [32]`. The tag covers every byte before it.
//!
//! The tag catches damage and casual editing. It does not stop a determined cheater: the key
//! is on the player's machine. The payload is compressed and signed, not encrypted.
//!
//! On Windows the key can also be sealed to the player's account ([`Store::machine`]). Other
//! systems have no DPAPI: there that call is refused, and saves with a shared key work.
//!
//! ```
//! use valkyrie_save::Store;
//!
//! let path = std::env::temp_dir().join(format!("valkyrie-save-doc-{}.sav", std::process::id()));
//! let store = Store::shared([7; 32]);
//! store.save(&path, "player", 1, &("Noa", 50_u32))?;
//! let (name, gold): (String, u32) = store.load(&path, "player")?.decode()?;
//! assert_eq!((name.as_str(), gold), ("Noa", 50));
//! # std::fs::remove_file(&path)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

// The only unsafe code here: three Windows calls, each with its reason.
#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

use hmac::{Hmac, KeyInit, Mac};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};

const MAGIC: &[u8; 4] = b"VSAV";
const FORMAT: u16 = 1;
const LZ4: u8 = 1;
const HEADER: usize = 4 + 2 + 1 + 32 + 4 + 8 + 4 + 4;
const TAG: usize = 32;
/// Larger saves should be split into several files.
const LARGEST: usize = 512 << 20;

/// Why a save could not be written or read. No variant means "start a new game" except `Missing`.
#[derive(Debug)]
pub enum SaveError {
    /// Neither the file nor its backup exists. Only now is it right to start a new game.
    Missing,
    /// A file exists but cannot be trusted: cut short, edited, or written with another key.
    Damaged(&'static str),
    /// A good file that holds something else.
    WrongKind,
    /// Written by a newer version of this format.
    TooNew,
    /// More than 512 MiB of data. Split the save into several files.
    TooLarge,
    /// The value could not be turned into MessagePack.
    Encode(String),
    /// The payload does not match the type asked for.
    Decode(String),
    /// The system refused to read or write.
    Io(io::Error),
    /// This system cannot do what was asked. Nothing was written.
    Unsupported(&'static str),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for SaveError {}
impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        SaveError::Io(e)
    }
}

/// Which file a load came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// The file itself.
    Primary,
    /// The file itself was missing or damaged. Tell the player.
    Backup,
}

/// A verified file. The payload is decoded on request, so that a game can read `schema`
/// first and choose the matching type.
#[derive(Debug)]
pub struct Loaded {
    /// The game's own version number for the payload's layout.
    pub schema: u32,
    /// When it was saved, in milliseconds since 1970 (UTC), by the player's clock.
    pub saved_at_ms: u64,
    /// The file or its backup.
    pub source: Source,
    payload: Vec<u8>,
}

impl Loaded {
    /// Fields added later need `#[serde(default)]`; unknown fields are ignored.
    pub fn decode<T: DeserializeOwned>(&self) -> Result<T, SaveError> {
        rmp_serde::from_slice(&self.payload).map_err(|e| SaveError::Decode(e.to_string()))
    }

    /// For repair and debugging. Fails on byte-array fields.
    pub fn to_json(&self) -> Result<String, SaveError> {
        let value: serde_json::Value = self.decode()?;
        serde_json::to_string_pretty(&value).map_err(|e| SaveError::Decode(e.to_string()))
    }
}

/// Reads and writes saves signed with one key.
#[derive(Clone)]
pub struct Store {
    key: [u8; 32],
}

impl Store {
    /// A key the game ships with: saves move between machines (cloud saves).
    pub fn shared(key: [u8; 32]) -> Self {
        Store { key }
    }

    /// Windows only. Elsewhere it returns [`SaveError::Unsupported`] and makes no file, rather
    /// than keep the key unsealed.
    #[cfg(not(windows))]
    pub fn machine(key_file: &Path) -> Result<Self, SaveError> {
        let _ = key_file;
        Err(SaveError::Unsupported("Store::machine seals its key with DPAPI, which needs Windows; use Store::shared"))
    }

    /// A random key for this Windows user, kept in `key_file` under DPAPI: saves made here
    /// do not load elsewhere. An unreadable key file is an error, never silently replaced.
    #[cfg(windows)]
    pub fn machine(key_file: &Path) -> Result<Self, SaveError> {
        if let Some(dir) = key_file.parent() {
            fs::create_dir_all(dir)?;
        }
        if !key_file.exists() {
            let sealed = windows::protect(&windows::random_key()?)?;
            match fs::OpenOptions::new().write(true).create_new(true).open(key_file) {
                Ok(mut f) => {
                    f.write_all(&sealed)?;
                    f.sync_all()?;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {} // another instance won
                Err(e) => return Err(e.into()),
            }
        }
        let opened = windows::unprotect(&fs::read(key_file)?)?;
        let key = opened.try_into().map_err(|_| SaveError::Damaged("key file"))?;
        Ok(Store { key })
    }

    fn tag(&self, bytes: &[u8]) -> Hmac<Sha256> {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&self.key).expect("any length is a key");
        mac.update(bytes);
        mac
    }

    /// Serialise on the thread that owns the game state; the bytes are a consistent snapshot
    /// that any thread can then `write`. `kind` is a name the game chooses, not a type name,
    /// so that renaming a type does not orphan old saves.
    pub fn encode<T: Serialize>(&self, kind: &str, schema: u32, value: &T) -> Result<Vec<u8>, SaveError> {
        let raw = rmp_serde::to_vec_named(value).map_err(|e| SaveError::Encode(e.to_string()))?;
        if raw.len() > LARGEST {
            return Err(SaveError::TooLarge);
        }
        let packed = lz4_flex::compress(&raw);
        let (flags, stored) = if packed.len() < raw.len() { (LZ4, &packed) } else { (0, &raw) };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let mut out = Vec::with_capacity(HEADER + stored.len() + TAG);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FORMAT.to_le_bytes());
        out.push(flags);
        out.extend_from_slice(&Sha256::digest(kind.as_bytes()));
        out.extend_from_slice(&schema.to_le_bytes());
        out.extend_from_slice(&now.to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
        out.extend_from_slice(stored);
        let tag = self.tag(&out).finalize().into_bytes();
        out.extend_from_slice(&tag);
        Ok(out)
    }

    /// Checks the tag before believing anything else in the file.
    fn verify<'a>(&self, all: &'a [u8]) -> Result<&'a [u8], SaveError> {
        if all.len() < HEADER + TAG || &all[..4] != MAGIC {
            return Err(SaveError::Damaged("not a save file, or cut short"));
        }
        let (body, tag) = all.split_at(all.len() - TAG);
        self.tag(body).verify_slice(tag).map_err(|_| SaveError::Damaged("tag does not match"))?;
        Ok(body)
    }

    fn open(&self, path: &Path, kind: &str, source: Source) -> Result<Loaded, SaveError> {
        let size = fs::metadata(path).map_err(missing)?.len();
        if size > (LARGEST + HEADER + TAG) as u64 {
            return Err(SaveError::TooLarge);
        }
        let all = fs::read(path).map_err(missing)?;
        let body = self.verify(&all)?;
        let u32_at = |i: usize| u32::from_le_bytes(body[i..i + 4].try_into().unwrap());
        if u16::from_le_bytes([body[4], body[5]]) > FORMAT {
            return Err(SaveError::TooNew);
        }
        if body[7..39] != Sha256::digest(kind.as_bytes())[..] {
            return Err(SaveError::WrongKind);
        }
        let (flags, raw_len, stored_len) = (body[6], u32_at(51) as usize, u32_at(55) as usize);
        let stored = &body[HEADER..];
        if stored.len() != stored_len || raw_len > LARGEST {
            return Err(SaveError::Damaged("lengths disagree"));
        }
        let payload = if flags & LZ4 != 0 {
            lz4_flex::decompress(stored, raw_len).map_err(|_| SaveError::Damaged("compressed data"))?
        } else {
            stored.to_vec()
        };
        Ok(Loaded {
            schema: u32_at(39),
            saved_at_ms: u64::from_le_bytes(body[43..51].try_into().unwrap()),
            source,
            payload,
        })
    }

    /// The file, or the backup if the file is missing or damaged.
    pub fn load(&self, path: &Path, kind: &str) -> Result<Loaded, SaveError> {
        let first = match self.open(path, kind, Source::Primary) {
            Ok(found) => return Ok(found),
            // A good file of another kind or a newer format: an older backup is not the answer.
            Err(e @ (SaveError::WrongKind | SaveError::TooNew)) => return Err(e),
            Err(e) => e,
        };
        match self.open(&beside(path, "bak"), kind, Source::Backup) {
            Ok(found) => Ok(found),
            Err(SaveError::Missing) => Err(first),
            Err(second) => Err(if matches!(first, SaveError::Missing) { second } else { first }),
        }
    }

    /// Replaces the file in one step. The previous file becomes the backup only if it still
    /// verifies; a damaged one is set aside as `.damaged`, so it never overwrites a good backup.
    pub fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), SaveError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        let tmp = beside(path, &format!("{}-{}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
        let result = (|| -> Result<(), SaveError> {
            let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            match fs::read(path) {
                Ok(old) if self.verify(&old).is_ok() => {
                    // A second name for the old data becomes the backup, so that the file
                    // itself is never absent. Drives without hard links get a copy.
                    let keep = beside(&tmp, "old");
                    if fs::hard_link(path, &keep).is_err() {
                        fs::copy(path, &keep)?;
                    }
                    replace(&keep, &beside(path, "bak"))?;
                }
                Ok(_) => replace(path, &beside(path, "damaged"))?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            replace(&tmp, path)?;
            remove_leftovers(path);
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }

    /// `encode` and `write` in one call, for tools and tests. A game should use [`Writer`].
    pub fn save<T: Serialize>(&self, path: &Path, kind: &str, schema: u32, value: &T) -> Result<(), SaveError> {
        self.write(path, &self.encode(kind, schema, value)?)
    }

    /// Turns edited JSON back into a save. Call it only for files players may edit.
    pub fn from_json(&self, path: &Path, kind: &str, schema: u32, json: &str) -> Result<(), SaveError> {
        let value: serde_json::Value = serde_json::from_str(json).map_err(|e| SaveError::Decode(e.to_string()))?;
        self.save(path, kind, schema, &value)
    }
}

#[cfg(windows)]
use windows::replace;

/// Renames over the destination and returns once the change is on disk.
#[cfg(not(windows))]
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)?;
    let dir = to.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::File::open(dir)?.sync_all()
}

/// Temporary files of a game that was killed while saving, once they are ten minutes old.
fn remove_leftovers(path: &Path) {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return };
    let prefix = format!("{name}.");
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let other = entry.file_name();
        let Some(other) = other.to_str() else { continue };
        let ours = other.starts_with(&prefix) && (other.ends_with(".tmp") || other.ends_with(".tmp.old"));
        let old =
            entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a.as_secs() > 600));
        if ours && old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn missing(e: io::Error) -> SaveError {
    if e.kind() == io::ErrorKind::NotFound { SaveError::Missing } else { SaveError::Io(e) }
}

/// `slot1.sav` with `bak` gives `slot1.sav.bak`.
fn beside(path: &Path, extension: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(extension);
    PathBuf::from(name)
}

type Job = (PathBuf, Vec<u8>);

/// Writes saves on its own thread, in order, so that the disk never stalls a frame. If
/// several saves of one file are waiting, only the newest is written.
pub struct Writer {
    jobs: Option<mpsc::Sender<Job>>,
    errors: mpsc::Receiver<(PathBuf, SaveError)>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Writer {
    /// Starts the writing thread. It stops when the `Writer` is dropped.
    pub fn new(store: Store) -> Self {
        let (jobs, incoming) = mpsc::channel::<Job>();
        let (report, errors) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            while let Ok(first) = incoming.recv() {
                let mut waiting = vec![first];
                for (path, bytes) in incoming.try_iter() {
                    waiting.retain(|(p, _)| *p != path);
                    waiting.push((path, bytes));
                }
                for (path, bytes) in waiting {
                    if let Err(e) = store.write(&path, &bytes) {
                        let _ = report.send((path, e));
                    }
                }
            }
        });
        Writer { jobs: Some(jobs), errors, thread: Some(thread) }
    }

    /// Hands over bytes from [`Store::encode`]. Returns at once.
    pub fn queue(&self, path: impl Into<PathBuf>, bytes: Vec<u8>) {
        let _ = self.jobs.as_ref().expect("open until finish").send((path.into(), bytes));
    }

    /// Failed writes so far. The game should check this and warn the player.
    pub fn errors(&self) -> Vec<(PathBuf, SaveError)> {
        self.errors.try_iter().collect()
    }

    /// Writes everything still waiting, for quitting. Returns any failures.
    pub fn finish(mut self) -> Vec<(PathBuf, SaveError)> {
        self.close();
        self.errors()
    }

    fn close(&mut self) {
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.close();
    }
}
