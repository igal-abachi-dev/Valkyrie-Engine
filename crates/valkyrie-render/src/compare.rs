//! Comparing two pictures: how much differs, where it differs most, and a picture of it.

use crate::Image;
use valkyrie_core::{Error, Result};

/// Side of the squares a picture is searched in, in pixels.
const TILE: u32 = 32;

/// How much two pictures may differ and still count as the same.
///
/// ```
/// let strict = valkyrie_render::Tolerance::default();
/// assert_eq!((strict.channel, strict.share, strict.tile), (8, 0.001, 0.05));
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tolerance {
    /// The difference of red, green or blue, 0 to 255, up to which a pixel counts as equal.
    pub channel: u8,
    /// The share of all pixels, 0 to 1, that may differ by more.
    pub share: f32,
    /// The share of any one square of 32 pixels a side, 0 to 1, that may differ by more: a
    /// small thing that moved is a large part of its square and a small part of the picture.
    pub tile: f32,
}

impl Default for Tolerance {
    fn default() -> Self {
        Tolerance { channel: 8, share: 0.001, tile: 0.05 }
    }
}

/// What [`compare`] found.
///
/// ```
/// use valkyrie_render::{Image, Tolerance, compare};
///
/// let black = Image::filled(64, 64, [0, 0, 0, 255]);
/// let white = Image::filled(64, 64, [255; 4]);
/// let found = compare(&black, &white, Tolerance::default())?;
/// assert_eq!((found.share, found.same), (1.0, false));
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Debug)]
pub struct Comparison {
    /// Whether they are the same within the tolerance.
    pub same: bool,
    /// The share of pixels that differ, 0 to 1.
    pub share: f32,
    /// The largest difference of any channel, 0 to 255.
    pub largest: u8,
    /// The square with the most differing pixels: left, top, width and height. None when no
    /// pixel differs.
    pub worst: Option<[u32; 4]>,
    /// The share of that square that differs, 0 to 1.
    pub worst_share: f32,
    /// The first picture, faded, with every differing pixel in red.
    pub difference: Image,
}

/// Compares two pictures of the same size, pixel by pixel. Alpha is left out.
///
/// Errors: `render.bad_picture` when the sizes differ.
///
/// ```
/// use valkyrie_render::{Image, Tolerance, compare};
///
/// let one = Image::filled(8, 8, [10, 20, 30, 255]);
/// assert!(compare(&one, &one, Tolerance::default())?.same);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn compare(expected: &Image, found: &Image, tolerance: Tolerance) -> Result<Comparison> {
    let whole = |i: &Image| i.pixels.len() == 4 * i.width as usize * i.height as usize;
    if (expected.width, expected.height) != (found.width, found.height) || !whole(expected) || !whole(found) {
        let message = format!(
            "a picture of {} by {} cannot be compared with one of {} by {}",
            found.width, found.height, expected.width, expected.height
        );
        return Err(Error::new("render.bad_picture", message, "compare pictures of one size"));
    }
    let across = expected.width.div_ceil(TILE).max(1);
    let mut tiles = vec![0_u32; (across * expected.height.div_ceil(TILE).max(1)) as usize];
    let mut difference = expected.clone();
    let (mut differing, mut largest) = (0_u64, 0_u8);
    let pairs = expected.pixels.as_chunks::<4>().0.iter().zip(found.pixels.as_chunks::<4>().0);
    for ((at, (a, b)), shown) in (0_u32..).zip(pairs).zip(difference.pixels.as_chunks_mut::<4>().0) {
        let off = (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
        largest = largest.max(off);
        if off > tolerance.channel {
            differing += 1;
            tiles[(at / expected.width / TILE * across + at % expected.width / TILE) as usize] += 1;
            *shown = [255, 0, 0, 255];
        } else {
            // Faded, so that the red stands out and the place can still be found.
            *shown = [a[0] / 4 + 96, a[1] / 4 + 96, a[2] / 4 + 96, 255];
        }
    }
    // Each square's own size: those at the right and bottom edges may be cut.
    let square = |at: usize| {
        let (x, y) = (at as u32 % across * TILE, at as u32 / across * TILE);
        [x, y, TILE.min(expected.width - x), TILE.min(expected.height - y)]
    };
    let mut worst = None;
    let mut worst_share = 0.0_f32;
    for (at, &count) in tiles.iter().enumerate().filter(|t| *t.1 > 0) {
        let [x, y, width, height] = square(at);
        let share = count as f32 / (width * height) as f32;
        if share > worst_share {
            (worst, worst_share) = (Some([x, y, width, height]), share);
        }
    }
    let share = differing as f32 / (u64::from(expected.width) * u64::from(expected.height)).max(1) as f32;
    let same = share <= tolerance.share && worst_share <= tolerance.tile;
    Ok(Comparison { same, share, largest, worst, worst_share, difference })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(image: &Image, at: [u32; 2], size: u32, colour: [u8; 4]) -> Image {
        let mut out = image.clone();
        for y in at[1]..at[1] + size {
            for x in at[0]..at[0] + size {
                let i = 4 * (y * out.width + x) as usize;
                out.pixels[i..i + 4].copy_from_slice(&colour);
            }
        }
        out
    }

    #[test]
    fn small_noise_passes_and_a_small_thing_that_moved_does_not() {
        let base = Image::filled(640, 360, [100, 100, 100, 255]);
        let faint = with(&base, [0, 0], 360, [108, 100, 100, 255]);
        let found = compare(&base, &faint, Tolerance::default()).unwrap();
        assert!(found.same && found.share == 0.0 && found.largest == 8);

        // A dozen stray pixels spread thin.
        let mut stray = base.clone();
        for i in 0..12 {
            stray = with(&stray, [i * 50, i * 25], 1, [255; 4]);
        }
        assert!(compare(&base, &stray, Tolerance::default()).unwrap().same);

        // A thing of 12 by 12 pixels is a fifteenth of a thousandth of the picture, and a
        // seventh of its square.
        let moved = with(&base, [100, 200], 12, [200, 50, 50, 255]);
        let found = compare(&base, &moved, Tolerance::default()).unwrap();
        assert!(!found.same && found.share < 0.001, "{}", found.share);
        assert_eq!(found.worst, Some([96, 192, 32, 32]));
        assert!((found.worst_share - 144.0 / 1024.0).abs() < 1e-6);
        assert_eq!(found.difference.at(100, 200), Some([255, 0, 0, 255]));
        assert_eq!(found.difference.at(0, 0), Some([121, 121, 121, 255]));
    }

    #[test]
    fn cut_squares_at_the_edge_count_their_own_size() {
        let base = Image::filled(40, 40, [0, 0, 0, 255]);
        let corner = with(&base, [32, 32], 8, [255; 4]);
        let found = compare(&base, &corner, Tolerance::default()).unwrap();
        assert_eq!((found.worst, found.worst_share), (Some([32, 32, 8, 8]), 1.0));
    }

    #[test]
    fn sizes_must_match() {
        let found = compare(&Image::filled(2, 2, [0; 4]), &Image::filled(2, 3, [0; 4]), Tolerance::default());
        assert_eq!(found.unwrap_err().code(), "render.bad_picture");
    }
}
