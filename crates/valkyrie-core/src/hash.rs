//! A hash of plain data that is the same on every PC and every build, used to compare worlds.
//! It is not safe against someone who makes collisions on purpose.

use crate::mix64;

/// The bits a float is hashed by: `-0.0` as `0.0` and every NaN as one NaN, so that equal
/// values give equal hashes.
pub fn canonical_f32(value: f32) -> u32 {
    if value.is_nan() {
        0x7fc0_0000
    } else if value == 0.0 {
        0
    } else {
        value.to_bits()
    }
}

/// [`canonical_f32`] for 64-bit floats.
pub fn canonical_f64(value: f64) -> u64 {
    if value.is_nan() {
        0x7ff8_0000_0000_0000
    } else if value == 0.0 {
        0
    } else {
        value.to_bits()
    }
}

/// Feeds values in one after another. The order matters.
///
/// ```
/// use valkyrie_core::Hasher64;
///
/// let mut a = Hasher64::new();
/// a.write_f32(0.0);
/// let mut b = Hasher64::new();
/// b.write_f32(-0.0);
/// assert_eq!(a.finish(), b.finish());
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Hasher64 {
    state: u64,
}

impl Hasher64 {
    /// An empty hash.
    pub const fn new() -> Self {
        Hasher64 { state: 0x6a09_e667_f3bc_c908 }
    }

    /// Adds 64 bits.
    pub fn write_u64(&mut self, value: u64) {
        self.state = mix64(self.state ^ value).wrapping_add(0x9e37_79b9_7f4a_7c15);
    }

    /// Adds bytes and their number.
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.write_u64(bytes.len() as u64);
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            self.write_u64(u64::from_le_bytes(chunk.try_into().expect("8 bytes")));
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.write_u64(u64::from_le_bytes(last));
        }
    }

    /// Adds a float by [`canonical_f32`].
    pub fn write_f32(&mut self, value: f32) {
        self.write_u64(u64::from(canonical_f32(value)));
    }

    /// Adds a float by [`canonical_f64`].
    pub fn write_f64(&mut self, value: f64) {
        self.write_u64(canonical_f64(value));
    }

    /// The hash of everything written so far.
    pub fn finish(&self) -> u64 {
        mix64(self.state)
    }
}

impl Default for Hasher64 {
    fn default() -> Self {
        Self::new()
    }
}

/// The hash of a name.
pub fn hash_str(text: &str) -> u64 {
    let mut hasher = Hasher64::new();
    hasher.write_bytes(text.as_bytes());
    hasher.finish()
}
