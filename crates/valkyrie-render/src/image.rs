//! A picture in memory, and PNG files of it. The files are written without compression, which
//! every program reads and needs no code we do not have.

use crate::deflate::{compress, expand};
use valkyrie_core::{Error, Result};

/// Red, green, blue and alpha, 8 bits each, row by row from the top.
///
/// ```
/// use valkyrie_render::Image;
///
/// let image = Image::filled(2, 1, [255, 0, 0, 255]);
/// assert_eq!(Image::from_png(&image.to_png())?, image);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Image {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub pixels: Vec<u8>,
}

const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg()))
    })
}

fn chunk(into: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    into.extend((data.len() as u32).to_be_bytes());
    let start = into.len();
    into.extend(name);
    into.extend(data);
    let sum = crc(&into[start..]);
    into.extend(sum.to_be_bytes());
}

fn bad(what: &str) -> Error {
    let fix = "give a PNG that the engine wrote";
    Error::new("render.bad_picture", what.to_string(), fix)
}

impl Image {
    /// A picture of one colour.
    ///
    /// ```
    /// assert_eq!(valkyrie_render::Image::filled(3, 2, [0; 4]).pixels.len(), 24);
    /// ```
    pub fn filled(width: u32, height: u32, colour: [u8; 4]) -> Image {
        Image { width, height, pixels: colour.repeat(width as usize * height as usize) }
    }

    /// The colour at `x` from the left and `y` from the top, if that is inside.
    ///
    /// ```
    /// let image = valkyrie_render::Image::filled(1, 1, [1, 2, 3, 4]);
    /// assert_eq!((image.at(0, 0), image.at(1, 0)), (Some([1, 2, 3, 4]), None));
    /// ```
    pub fn at(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = 4 * (y as usize * self.width as usize + x as usize);
        self.pixels.get(at..at + 4)?.try_into().ok()
    }

    /// The bytes of a PNG file of it.
    ///
    /// ```
    /// assert!(valkyrie_render::Image::filled(4, 4, [9; 4]).to_png().starts_with(b"\x89PNG"));
    /// ```
    pub fn to_png(&self) -> Vec<u8> {
        let row = (self.width as usize * 4).max(1);
        let mut lines = Vec::with_capacity(self.height as usize * (row + 1));
        let mut above = vec![0; row];
        for line in self.pixels.chunks_exact(row) {
            // Each byte as its difference from the one to the left or the one above, whichever
            // leaves less.
            let left = |i: usize| line[i].wrapping_sub(if i < 4 { 0 } else { line[i - 4] });
            let up = |i: usize| line[i].wrapping_sub(above[i]);
            let size = |way: &dyn Fn(usize) -> u8| {
                (0..line.len()).map(|i| u64::from((way(i) as i8).unsigned_abs())).sum::<u64>()
            };
            let (filter, way): (u8, &dyn Fn(usize) -> u8) =
                if size(&left) <= size(&up) { (1, &left) } else { (2, &up) };
            lines.push(filter);
            lines.extend((0..line.len()).map(way));
            above.copy_from_slice(line);
        }
        let stream = compress(&lines);

        let mut header = Vec::new();
        header.extend(self.width.to_be_bytes());
        header.extend(self.height.to_be_bytes());
        // 8 bits, RGBA, and the only methods there are.
        header.extend([8, 6, 0, 0, 0]);
        let mut file = SIGNATURE.to_vec();
        chunk(&mut file, b"IHDR", &header);
        chunk(&mut file, b"IDAT", &stream);
        chunk(&mut file, b"IEND", &[]);
        file
    }

    /// Writes `number` in a small dark box with light digits, its middle at `x`, `y`, as far as
    /// it lies inside the picture.
    ///
    /// ```
    /// let mut image = valkyrie_render::Image::filled(32, 32, [0, 0, 0, 255]);
    /// image.mark(16, 16, 7);
    /// assert!(image.pixels.contains(&255));
    /// ```
    pub fn mark(&mut self, x: u32, y: u32, number: u32) {
        // Three wide and five high, a bit for each dot, top row first.
        const DIGITS: [u16; 10] = [
            0b111_101_101_101_111,
            0b010_110_010_010_111,
            0b111_001_111_100_111,
            0b111_001_111_001_111,
            0b101_101_111_001_001,
            0b111_100_111_001_111,
            0b111_100_111_101_111,
            0b111_001_001_001_001,
            0b111_101_111_101_111,
            0b111_101_111_001_111,
        ];
        let digits: Vec<u32> = number.to_string().bytes().map(|b| u32::from(b - b'0')).collect();
        // Each dot is two by two pixels, with a dot between digits and around them all.
        let (wide, high) = (8 * digits.len() as u32 + 2, 14);
        let (left, top) = (i64::from(x) - i64::from(wide / 2), i64::from(y) - i64::from(high / 2));
        for dy in 0..high {
            for dx in 0..wide {
                let (column, row) = (dx as i64 - 2, dy as i64 - 2);
                let lit = column >= 0 && (0..10).contains(&row) && column % 8 < 6 && {
                    let digit = digits.get((column / 8) as usize);
                    digit.is_some_and(|&d| DIGITS[d as usize] >> (14 - (row / 2 * 3 + column % 8 / 2)) & 1 == 1)
                };
                let (at_x, at_y) = (left + i64::from(dx), top + i64::from(dy));
                if at_x < 0 || at_y < 0 || at_x >= i64::from(self.width) || at_y >= i64::from(self.height) {
                    continue;
                }
                let at = 4 * (at_y as usize * self.width as usize + at_x as usize);
                let shade = if lit { 255 } else { 20 };
                self.pixels[at..at + 4].copy_from_slice(&[shade, shade, shade, 255]);
            }
        }
    }

    /// Reads a PNG that [`Image::to_png`] wrote, and checks that it is whole.
    ///
    /// ```
    /// let error = valkyrie_render::Image::from_png(b"not one").unwrap_err();
    /// assert_eq!(error.code(), "render.bad_picture");
    /// ```
    pub fn from_png(bytes: &[u8]) -> Result<Image> {
        let mut rest = bytes.strip_prefix(&SIGNATURE).ok_or_else(|| bad("this is not a PNG"))?;
        let (mut size, mut stream) = (None, Vec::new());
        loop {
            let length = rest.get(..4).ok_or_else(|| bad("the file is cut off"))?;
            let length = u32::from_be_bytes(length.try_into().expect("four")) as usize;
            let end =
                length.checked_add(8).filter(|&end| end + 4 <= rest.len()).ok_or_else(|| bad("the file is cut off"))?;
            let (name, data) = (&rest[4..8], &rest[8..end]);
            if crc(&rest[4..end]).to_be_bytes() != rest[end..end + 4] {
                return Err(bad("the file is damaged"));
            }
            rest = &rest[end + 4..];
            match name {
                b"IHDR" if data.len() == 13 && data[8..] == [8, 6, 0, 0, 0] => {
                    let word = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().expect("four"));
                    size = Some((word(0), word(4)));
                }
                b"IHDR" => return Err(bad("the picture is not plain 8-bit RGBA")),
                b"IDAT" => stream.extend_from_slice(data),
                b"IEND" => break,
                _ => {}
            }
        }
        let (width, height) = size.ok_or_else(|| bad("the file has no header"))?;
        let row = (width as usize).checked_mul(4).ok_or_else(|| bad("the picture is too large"))?;
        let wanted = (row + 1).checked_mul(height as usize).ok_or_else(|| bad("the picture is too large"))?;
        let lines = expand(&stream, wanted).filter(|l| l.len() == wanted);
        let lines = lines.ok_or_else(|| bad("the data is damaged or compressed in a way we do not write"))?;
        let mut pixels: Vec<u8> = Vec::with_capacity(row * height as usize);
        for line in lines.chunks_exact(row + 1) {
            let start = pixels.len();
            for (i, &byte) in line[1..].iter().enumerate() {
                let before = match line[0] {
                    0 => 0,
                    1 if i < 4 => 0,
                    1 => pixels[start + i - 4],
                    2 if start == 0 => 0,
                    2 => pixels[start + i - row],
                    _ => return Err(bad("the rows are filtered in a way we do not write")),
                };
                pixels.push(byte.wrapping_add(before));
            }
        }
        Ok(Image { width, height, pixels })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checksums_are_those_of_the_standard() {
        assert_eq!(crc(b"123456789"), 0xcbf4_3926);
        assert_eq!(crate::deflate::adler(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn a_picture_comes_back_small_and_damage_is_seen() {
        let mut image = Image::filled(200, 150, [1, 2, 3, 255]);
        image.pixels[77_000] = 9;
        image.mark(100, 75, 42);
        assert!(image.to_png().len() < 2000, "{}", image.to_png().len());
        let mut file = image.to_png();
        assert_eq!(Image::from_png(&file).unwrap(), image);
        let middle = file.len() / 2;
        file[middle] ^= 1;
        assert_eq!(Image::from_png(&file).unwrap_err().code(), "render.bad_picture");
        for cut in [0, 8, 20, file.len() - 1] {
            assert!(Image::from_png(&file[..cut]).is_err(), "{cut}");
        }
    }
}
