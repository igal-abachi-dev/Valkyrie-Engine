//! The compression inside a PNG: zlib with one block of deflate's fixed codes, and repeats of
//! what came before. Flat pictures, as ours are, shrink to a small part.

/// How far back a repeat may start, and how long it may be.
const WINDOW: usize = 32768;
const LONGEST: usize = 258;
const LENGTH_BASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

pub(crate) fn adler(bytes: &[u8]) -> u32 {
    let (a, b) = bytes.chunks(5552).fold((1_u32, 0_u32), |(mut a, mut b), part| {
        for &byte in part {
            a += u32::from(byte);
            b += a;
        }
        (a % 65521, b % 65521)
    });
    b << 16 | a
}

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    held: u32,
    count: u32,
}

impl Bits {
    /// The low `count` bits of `value`, lowest first.
    fn put(&mut self, value: u32, count: u32) {
        self.held |= value << self.count;
        self.count += count;
        while self.count >= 8 {
            self.bytes.push(self.held as u8);
            self.held >>= 8;
            self.count -= 8;
        }
    }

    /// A Huffman code, which is read highest bit first.
    fn code(&mut self, code: u32, count: u32) {
        self.put(code.reverse_bits() >> (32 - count), count);
    }

    /// A literal byte, the end (256) or a length code.
    fn symbol(&mut self, symbol: u32) {
        match symbol {
            0..=143 => self.code(0x30 + symbol, 8),
            144..=255 => self.code(0x190 + symbol - 144, 9),
            256..=279 => self.code(symbol - 256, 7),
            _ => self.code(0xc0 + symbol - 280, 8),
        }
    }
}

/// A zlib stream holding `data`.
pub(crate) fn compress(data: &[u8]) -> Vec<u8> {
    let mut bits = Bits { bytes: vec![0x78, 0x01], ..Bits::default() };
    // The last block, with the fixed codes.
    bits.put(0b011, 3);
    // Where each three bytes were last seen, plus one; 0 for never.
    let mut seen = vec![0_usize; 1 << 16];
    let hash = |at: usize| {
        let three = u32::from_le_bytes([data[at], data[at + 1], data[at + 2], 0]);
        (three.wrapping_mul(2_654_435_761) >> 16) as usize
    };
    let mut at = 0;
    while at < data.len() {
        let most = LONGEST.min(data.len() - at);
        let same = |from: usize| (0..most).take_while(|&i| data[from + i] == data[at + i]).count();
        let (mut length, mut back) = (0, 0);
        if most >= 3 {
            // The byte before, for runs, and the last place these three were.
            let slot = hash(at);
            for from in [at.checked_sub(1), seen[slot].checked_sub(1)].into_iter().flatten() {
                if at - from <= WINDOW {
                    let found = same(from);
                    if found > length {
                        (length, back) = (found, at - from);
                    }
                }
            }
            seen[slot] = at + 1;
        }
        if length < 3 {
            bits.symbol(u32::from(data[at]));
            at += 1;
            continue;
        }
        let code = LENGTH_BASE.iter().rposition(|&b| usize::from(b) <= length).expect("3 or more");
        bits.symbol(257 + code as u32);
        bits.put((length - usize::from(LENGTH_BASE[code])) as u32, u32::from(LENGTH_EXTRA[code]));
        let code = DISTANCE_BASE.iter().rposition(|&b| usize::from(b) <= back).expect("1 or more");
        bits.code(code as u32, 5);
        bits.put((back - usize::from(DISTANCE_BASE[code])) as u32, u32::from(DISTANCE_EXTRA[code]));
        // Places inside the repeat can be repeated from too.
        for inside in (at + 1..at + length).step_by(if length > 64 { 8 } else { 1 }) {
            if inside + 3 <= data.len() {
                seen[hash(inside)] = inside + 1;
            }
        }
        at += length;
    }
    bits.symbol(256);
    bits.put(0, 7);
    let mut stream = bits.bytes;
    stream.extend(adler(data).to_be_bytes());
    stream
}

struct Source<'a> {
    bytes: &'a [u8],
    bit: usize,
}

impl Source<'_> {
    fn take(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for i in 0..count {
            let byte = self.bytes.get(self.bit / 8)?;
            value |= u32::from((byte >> (self.bit % 8)) & 1) << i;
            self.bit += 1;
        }
        Some(value)
    }

    /// `count` bits of a Huffman code, highest first.
    fn code(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0, |code, _| Some(code << 1 | self.take(1)?))
    }

    fn symbol(&mut self) -> Option<u32> {
        let mut code = self.code(7)?;
        if code < 0x18 {
            return Some(256 + code);
        }
        code = code << 1 | self.take(1)?;
        match code {
            0x30..=0xbf => Some(code - 0x30),
            0xc0..=0xc7 => Some(280 + code - 0xc0),
            _ => Some(144 + (code << 1 | self.take(1)?) - 0x190),
        }
    }
}

/// What a zlib stream of stored or fixed-code blocks holds, at most `limit` bytes. None when it
/// is cut off, damaged, longer, or compressed in the third way, which we do not write.
pub(crate) fn expand(stream: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut source = Source { bytes: stream.get(2..)?, bit: 0 };
    let mut data = Vec::new();
    loop {
        let last = source.take(1)?;
        match source.take(2)? {
            0 => {
                let at = source.bit.div_ceil(8);
                let head = source.bytes.get(at..at + 4)?;
                let length = usize::from(u16::from_le_bytes([head[0], head[1]]));
                data.extend_from_slice(source.bytes.get(at + 4..at + 4 + length)?);
                source.bit = (at + 4 + length) * 8;
            }
            1 => loop {
                let symbol = source.symbol()?;
                match symbol {
                    0..=255 => data.push(symbol as u8),
                    256 => break,
                    _ => {
                        let code = symbol as usize - 257;
                        let extra = source.take(u32::from(*LENGTH_EXTRA.get(code)?))?;
                        let length = usize::from(LENGTH_BASE[code]) + extra as usize;
                        let code = source.code(5)? as usize;
                        let extra = source.take(u32::from(*DISTANCE_EXTRA.get(code)?))?;
                        let back = usize::from(DISTANCE_BASE[code]) + extra as usize;
                        let from = data.len().checked_sub(back)?;
                        for i in 0..length {
                            data.push(data[from + i]);
                        }
                    }
                }
                if data.len() > limit {
                    return None;
                }
            },
            _ => return None,
        }
        if data.len() > limit {
            return None;
        }
        if last == 1 {
            break;
        }
    }
    let at = 2 + source.bit.div_ceil(8);
    (stream.get(at..at + 4)? == adler(&data).to_be_bytes()).then_some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back(data: &[u8]) -> usize {
        let packed = compress(data);
        assert_eq!(expand(&packed, data.len()).as_deref(), Some(data), "{} bytes", data.len());
        packed.len()
    }

    #[test]
    fn what_is_compressed_comes_back() {
        there_and_back(b"");
        there_and_back(b"a");
        there_and_back(b"abcabcabcabcabcabc");
        // Every byte value, noise, long runs, and repeats from further back than the window.
        there_and_back(&(0..=255).collect::<Vec<u8>>());
        let noise: Vec<u8> = (0..100_000_u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        assert!(there_and_back(&noise) < noise.len() * 9 / 8 + 16);
        assert!(there_and_back(&vec![7; 1 << 20]) < 8000);
        let stripes: Vec<u8> = (0..200_000_usize).map(|i| (i % 1000) as u8 ^ (i / 50_000) as u8).collect();
        assert!(there_and_back(&stripes) < stripes.len() / 20);
    }

    #[test]
    fn damage_and_overlong_streams_are_refused() {
        let packed = compress(&[5; 1000]);
        assert_eq!(expand(&packed, 999), None);
        for cut in 0..packed.len() {
            assert_eq!(expand(&packed[..cut], 1000), None, "{cut}");
        }
        let mut damaged = packed.clone();
        *damaged.last_mut().unwrap() ^= 1;
        assert_eq!(expand(&damaged, 1000), None);
        // A block that repeats from before the start.
        assert_eq!(expand(&[0x78, 0x01, 0x03, 0x02, 0x00, 0, 0, 0, 0], 100), None);
    }
}
