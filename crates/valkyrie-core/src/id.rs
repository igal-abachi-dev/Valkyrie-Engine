//! Persistent IDs that survive save, load, merge and branch.

use crate::{Error, mix64};
use std::fmt;
use std::str::FromStr;

/// A 64-bit ID of an entity, written as 16 hex digits. Zero means "no entity".
///
/// ```
/// use valkyrie_core::StableId;
///
/// let id = StableId::new(0x3f2a_91c0_7be4_d815);
/// assert_eq!(id.to_string().parse::<StableId>()?, id);
/// assert!(StableId::NONE.is_none());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct StableId(u64);

impl StableId {
    /// No entity: what an unset reference holds.
    pub const NONE: StableId = StableId(0);

    /// Any 64-bit value; zero is [`StableId::NONE`].
    pub const fn new(value: u64) -> Self {
        StableId(value)
    }

    /// The raw value.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// True for [`StableId::NONE`].
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// The ID of the entity `inner` of the copy `self` of a prefab. The same pair always gives
    /// the same ID, so a copy keeps its IDs on every load.
    pub fn derive(self, inner: StableId) -> StableId {
        let id = mix64(mix64(self.0) ^ inner.0);
        StableId(id.max(1))
    }
}

impl fmt::Display for StableId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

impl fmt::Debug for StableId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StableId({self})")
    }
}

impl FromStr for StableId {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        let valid = s.len() == 16 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        match u64::from_str_radix(s, 16) {
            Ok(value) if valid => Ok(StableId(value)),
            _ => Err(Error::new(
                "core.bad_id",
                format!("{s:?} is not an ID"),
                "write 16 lower-case hex digits, such as 3f2a91c07be4d815",
            )),
        }
    }
}

/// Makes the IDs of things spawned during play: from a seed and a counter, never from chance.
/// Its state is part of the World, so saves and replays continue the same sequence.
///
/// ```
/// use valkyrie_core::IdSource;
///
/// let mut a = IdSource::new(7);
/// let mut b = IdSource::new(7);
/// assert_eq!(a.next_id(), b.next_id());
/// assert_ne!(a.next_id(), a.next_id());
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IdSource {
    seed: u64,
    count: u64,
}

impl IdSource {
    /// Two sources with the same seed give the same IDs in the same order.
    pub fn new(seed: u64) -> Self {
        IdSource { seed: mix64(seed), count: 0 }
    }

    /// The next ID, never [`StableId::NONE`]. No two calls on one source return the same ID.
    pub fn next_id(&mut self) -> StableId {
        loop {
            // A bijection of the counter, so IDs cannot repeat.
            let id = mix64(self.seed ^ self.count);
            self.count += 1;
            if id != 0 {
                return StableId(id);
            }
        }
    }

    /// Seed and counter, for saving.
    pub fn state(&self) -> (u64, u64) {
        (self.seed, self.count)
    }
}
