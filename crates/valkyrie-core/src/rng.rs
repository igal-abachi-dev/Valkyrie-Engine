//! Our own random numbers: xoshiro256** seeded by SplitMix64 (Blackman and Vigna, public
//! domain). The generator's name belongs in saves and replays.

use crate::hash_str;

/// The finishing step of SplitMix64: spreads any 64-bit value over all 64 bits, one to one.
pub const fn mix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// The small generator that turns one seed into the state of [`Rng`].
#[derive(Clone, Copy, Debug)]
pub struct SplitMix64(pub u64);

impl SplitMix64 {
    /// The next value.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix64(self.0)
    }
}

/// A seeded stream of random numbers (xoshiro256**). One stream per system, by name, so that
/// one system drawing more numbers does not change what another gets.
///
/// ```
/// use valkyrie_core::Rng;
///
/// let mut a = Rng::stream(1, "traffic");
/// let mut b = Rng::from_state(a.state());
/// assert_eq!(a.range_u32(0, 10), b.range_u32(0, 10));
/// assert!((0.0..1.0).contains(&a.unit_f32()));
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rng {
    state: [u64; 4],
}

impl Rng {
    /// The name of the generator, recorded in saves and replays.
    pub const ALGORITHM: &'static str = "xoshiro256**";

    /// A stream from one number.
    pub fn from_seed(seed: u64) -> Self {
        let mut split = SplitMix64(seed);
        Rng { state: [split.next_u64(), split.next_u64(), split.next_u64(), split.next_u64()] }
    }

    /// The stream called `name` of a world with this seed.
    pub fn stream(world_seed: u64, name: &str) -> Self {
        Rng::from_seed(mix64(world_seed) ^ hash_str(name))
    }

    /// Continues a saved stream. An all-zero state would only give zeros, so it is replaced
    /// by the state of seed 0.
    pub fn from_state(state: [u64; 4]) -> Self {
        if state == [0; 4] { Rng::from_seed(0) } else { Rng { state } }
    }

    /// The whole state, for saving.
    pub fn state(&self) -> [u64; 4] {
        self.state
    }

    /// The next 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        let s = &mut self.state;
        let result = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }

    /// The next 32 bits.
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// From 0 up to, not including, 1.
    pub fn unit_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 * (1.0 / (1u32 << 24) as f32)
    }

    /// From 0 up to, not including, 1.
    pub fn unit_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    /// From `low` up to, not including, `high`, every value equally likely. `low` when the
    /// range is empty.
    pub fn range_u32(&mut self, low: u32, high: u32) -> u32 {
        let width = high.saturating_sub(low);
        if width == 0 {
            return low;
        }
        // Lemire's method: reject the few values that would favour some results.
        let threshold = width.wrapping_neg() % width;
        loop {
            let product = u64::from(self.next_u32()) * u64::from(width);
            if product as u32 >= threshold {
                return low + (product >> 32) as u32;
            }
        }
    }

    /// From `low` up to `high`.
    pub fn range_f32(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit_f32()
    }
}
