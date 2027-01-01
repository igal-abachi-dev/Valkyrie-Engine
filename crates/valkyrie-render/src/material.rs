//! What surfaces are made of. A material is numbers and textures, read by a few fixed shaders, so
//! a new one needs no new shader and nothing is compiled while a game runs. These need no card.

use crate::shader_struct;
use valkyrie_core::{Error, Result};

/// The largest a texture may be along either side.
pub const TEXTURE_LARGEST: u32 = 2048;

/// Names a texture that was added to the renderer.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct TextureId(pub(crate) u32);

/// What a texture holds. Each is four bytes a texel.
///
/// ```
/// assert_ne!(valkyrie_render::TextureKind::Colour, valkyrie_render::TextureKind::Normal);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextureKind {
    /// Colour as screens show it (sRGB). The fourth byte is how solid a texel is, used by
    /// [`Material::cutout`]: below 128 there is a hole.
    Colour,
    /// The way the surface faces, away from how the triangle does: x to the right of the texture,
    /// y down it, z out of the surface, each -1 to 1 stored as 0 to 255.
    Normal,
    /// Red how open to the sky a point is, green roughness, blue metal.
    Surface,
}

/// What a surface is made of.
///
/// ```
/// use valkyrie_render::Material;
///
/// let gold = Material { colour: [1.0, 0.77, 0.34], metal: 1.0, roughness: 0.3, ..Material::default() };
/// assert!(gold.check().is_ok());
/// assert_eq!(Material::default().glow, [0.0; 3]);
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Material {
    /// Linear red, green and blue that the surface reflects, 0 to 1. Multiplies the colour map.
    pub colour: [f32; 3],
    /// How spread out its reflections are: 0.02 a mirror, 1 chalk. Multiplies the surface map.
    pub roughness: f32,
    /// 0 for what is not metal, 1 for metal. Multiplies the surface map.
    pub metal: f32,
    /// Light it gives off itself, linear red, green and blue, 0 to 1000; 1 is as bright as a
    /// white wall in the sun.
    pub glow: [f32; 3],
    /// Its colour from a texture.
    pub colour_map: Option<TextureId>,
    /// Fine shape from a texture.
    pub normal_map: Option<TextureId>,
    /// Occlusion, roughness and metal from a texture.
    pub surface_map: Option<TextureId>,
    /// How many m one repeat of the maps covers, 0.01 to 1000, laid flat against each face; 0 to
    /// use the coordinates the mesh has.
    pub tile: f32,
    /// How much colour and glow differ from one thing to the next, 0 to 1: with 0.5, up to half
    /// as bright again or half as dim.
    pub vary: f32,
    /// Shown in its own colour and glow, lit by nothing, as a drawn line or a screen is.
    pub unlit: bool,
    /// Water: how high its waves are, in m, 0 to 2. 0 is not water. Its colour is that of the
    /// deep; where it is shallow it foams.
    pub waves: f32,
    /// How wet it is, 0 to 1: darker and smoother, under a clear film. The weather can make it
    /// wetter: see [`Sky::wetness`](crate::Sky::wetness).
    pub wet: f32,
    /// How much of what is behind it hides, 0 to 1. 1, the start, is solid. Below 1 the thing is
    /// see-through: it tints and reflects, casts no shadow, and lit pictures name what is behind it.
    pub opacity: f32,
    /// Whether a see-through box fades to nothing towards its two sides along its own x, as a
    /// tyre mark does.
    pub feather: bool,
    /// Whether the holes of its colour map are holes in the thing, as between leaves and the
    /// wires of a fence: what is behind is seen through them, light and mirrors pass through,
    /// and both sides are drawn. Needs a `colour_map`; does nothing below an `opacity` of 1.
    pub cutout: bool,
}

impl Default for Material {
    fn default() -> Material {
        Material {
            colour: [1.0; 3],
            roughness: 0.8,
            metal: 0.0,
            glow: [0.0; 3],
            colour_map: None,
            normal_map: None,
            surface_map: None,
            tile: 0.0,
            vary: 0.0,
            unlit: false,
            waves: 0.0,
            wet: 0.0,
            opacity: 1.0,
            feather: false,
            cutout: false,
        }
    }
}

impl Material {
    /// Whether every number is in its range; the error names the first that is not.
    ///
    /// ```
    /// let shiny = valkyrie_render::Material { roughness: 0.0, ..Default::default() };
    /// assert_eq!(shiny.check().unwrap_err().code(), "render.bad_material");
    /// ```
    pub fn check(&self) -> Result<()> {
        let within = |name: &str, values: &[f32], low: f32, high: f32| match values
            .iter()
            .find(|v| !(low..=high).contains(*v))
        {
            None => Ok(()),
            Some(value) => {
                let message = format!("a material's {name} is {value}");
                Err(Error::new("render.bad_material", message, format!("give it {low} to {high}")))
            }
        };
        within("colour", &self.colour, 0.0, 1.0)?;
        within("roughness", &[self.roughness], 0.02, 1.0)?;
        within("metal", &[self.metal], 0.0, 1.0)?;
        within("glow", &self.glow, 0.0, 1000.0)?;
        within("vary", &[self.vary], 0.0, 1.0)?;
        within("waves", &[self.waves], 0.0, 2.0)?;
        within("wet", &[self.wet], 0.0, 1.0)?;
        within("opacity", &[self.opacity], 0.0, 1.0)?;
        if self.tile != 0.0 {
            within("tile", &[self.tile], 0.01, 1000.0)?;
        }
        if self.cutout && self.colour_map.is_none() {
            let fix = "give it a colour map whose fourth byte is below 128 where the holes are";
            return Err(Error::new("render.bad_material", "a cut-out material has no colour map", fix));
        }
        Ok(())
    }

    /// What tells two materials apart, so that each is written for the card once.
    pub(crate) fn key(&self) -> [u32; 19] {
        let [r, g, b] = self.colour.map(f32::to_bits);
        let [x, y, z] = self.glow.map(f32::to_bits);
        let map = |m: Option<TextureId>| m.map_or(u32::MAX, |id| id.0);
        let numbers = [self.roughness, self.metal, self.tile, self.vary].map(f32::to_bits);
        let [rough, metal, tile, vary] = numbers;
        let maps = [map(self.colour_map), map(self.normal_map), map(self.surface_map)];
        let flags = [u32::from(self.unlit), self.waves.to_bits()];
        let wet = self.wet.to_bits();
        let [opacity, feather] = [self.opacity.to_bits(), u32::from(self.feather)];
        let [unlit, waves] = flags;
        let cutout = u32::from(self.cutout);
        let numbers = [r, g, b, rough, x, y, z, metal, maps[0], maps[1], maps[2], tile, vary, unlit, waves];
        let mut key = [0; 19];
        key[..15].copy_from_slice(&numbers);
        key[15..].copy_from_slice(&[wet, opacity, feather, cutout]);
        key
    }
}

shader_struct! {
    /// One material, as the card reads it.
    pub(crate) struct MaterialRow {
        colour: [f32; 3],
        roughness: f32,
        glow: [f32; 3],
        metal: f32,
        colour_map: u32,
        normal_map: u32,
        surface_map: u32,
        tile: f32,
        vary: f32,
        unlit: u32,
        waves: f32,
        wet: f32,
        opacity: f32,
        feather: u32,
    }
}

/// One size of a texture: width, height and its texels.
pub(crate) type Level = (u32, u32, Vec<u8>);

/// The light a colour as screens show it stands for.
pub(crate) fn light_of(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn to_light(byte: u8) -> f32 {
    light_of(f32::from(byte) / 255.0)
}

fn from_light(v: f32) -> u8 {
    let v = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The texel that stands for four of the size before it.
fn average(kind: TextureKind, four: [&[u8]; 4]) -> [u8; 4] {
    let mean = |i: usize| four.iter().map(|t| f32::from(t[i])).sum::<f32>() / 4.0;
    let plain = |i: usize| mean(i).round() as u8;
    match kind {
        // Light is what averages, not the numbers it is stored as.
        TextureKind::Colour => {
            // By how solid each is, so that the colour in a hole does not bleed into what is
            // beside it. Where nothing is solid, all count alike.
            let weights = four.map(|t| f32::from(t[3]));
            let weights = if weights == [0.0; 4] { [1.0; 4] } else { weights };
            let all: f32 = weights.iter().sum();
            let light = |i: usize| {
                let sum: f32 = four.iter().zip(weights).map(|(t, weight)| to_light(t[i]) * weight).sum();
                from_light(sum / all)
            };
            [light(0), light(1), light(2), plain(3)]
        }
        TextureKind::Normal => {
            let [x, y, z] = [0, 1, 2].map(|i| mean(i) / 127.5 - 1.0);
            let length = (x * x + y * y + z * z).sqrt();
            let [x, y, z] = if length > 1e-3 { [x / length, y / length, z / length] } else { [0.0, 0.0, 1.0] };
            let byte = |v: f32| ((v + 1.0) * 127.5).round() as u8;
            [byte(x), byte(y), byte(z), plain(3)]
        }
        TextureKind::Surface => [plain(0), plain(1), plain(2), plain(3)],
    }
}

/// Every size of a texture, from the one given down to one texel.
pub(crate) fn levels(kind: TextureKind, width: u32, height: u32, texels: &[u8]) -> Result<Vec<Level>> {
    let sides = 1..=TEXTURE_LARGEST;
    let wanted = u64::from(width) * u64::from(height) * 4;
    if !sides.contains(&width) || !sides.contains(&height) || texels.len() as u64 != wanted {
        let message = format!("a texture of {width} by {height} with {} bytes", texels.len());
        let fix = format!("give 4 bytes a texel, row by row, with sides of 1 to {TEXTURE_LARGEST}");
        return Err(Error::new("render.bad_texture", message, fix));
    }
    let mut levels = vec![(width, height, texels.to_vec())];
    loop {
        let (w, h, from) = levels.last().expect("the full size is in it");
        let (w, h) = (*w, *h);
        if w == 1 && h == 1 {
            if kind == TextureKind::Colour {
                keep_holes(&mut levels);
            }
            return Ok(levels);
        }
        let (next_w, next_h) = ((w / 2).max(1), (h / 2).max(1));
        let at = |x: u32, y: u32| &from[((y.min(h - 1) * w + x.min(w - 1)) * 4) as usize..][..4];
        let mut into = Vec::with_capacity((next_w * next_h * 4) as usize);
        for y in 0..next_h {
            for x in 0..next_w {
                let four = [at(2 * x, 2 * y), at(2 * x + 1, 2 * y), at(2 * x, 2 * y + 1), at(2 * x + 1, 2 * y + 1)];
                into.extend(average(kind, four));
            }
        }
        levels.push((next_w, next_h, into));
    }
}

/// Averaging thins out what a texture with holes is solid in: far off, leaves would vanish.
/// Each smaller size is made as solid on the whole as the full one: as many of its texels as
/// that share, those that average the most solid, are solid and the rest are holes.
fn keep_holes(levels: &mut [Level]) {
    let full = levels[0].2.as_chunks::<4>().0;
    let (wanted, all) = (full.iter().filter(|t| t[3] >= 128).count(), full.len());
    if wanted == all {
        return;
    }
    for (width, _, texels) in &mut levels[1..] {
        let texels = texels.as_chunks_mut::<4>().0;
        let count = (wanted * texels.len() + all / 2) / all;
        let mut order: Vec<(u8, u32, usize)> = texels
            .iter()
            .enumerate()
            .map(|(at, t)| (t[3], spread(at as u32 % *width, at as u32 / *width), at))
            .collect();
        // Among those alike, as in a fence's bars, the ones taken lie spread out evenly.
        order.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (place, &(_, _, at)) in order.iter().enumerate() {
            texels[at][3] = if place < count { 255 } else { 0 };
        }
    }
}

/// The order of a texel in an ordered dither: the first few of any even patch lie far apart.
fn spread(x: u32, y: u32) -> u32 {
    let both = x ^ y;
    (0..16).fold(0, |order, bit| order << 2 | ((both >> bit) & 1) << 1 | ((y >> bit) & 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_is_held_to_its_range() {
        Material::default().check().unwrap();
        let wrong = [
            Material { colour: [0.5, 1.5, 0.5], ..Material::default() },
            Material { roughness: 0.01, ..Material::default() },
            Material { metal: -1.0, ..Material::default() },
            Material { glow: [0.0, f32::NAN, 0.0], ..Material::default() },
            Material { vary: 2.0, ..Material::default() },
            Material { tile: 0.001, ..Material::default() },
        ];
        for material in wrong {
            assert_eq!(material.check().unwrap_err().code(), "render.bad_material", "{material:?}");
        }
    }

    #[test]
    fn smaller_sizes_average_light_not_bytes() {
        // Black and white in a checker: half the light, which sRGB stores as 188, not 128.
        let checker = [0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255];
        let made = levels(TextureKind::Colour, 2, 2, &checker).unwrap();
        assert_eq!((made.len(), made[1].2.clone()), (2, vec![188, 188, 188, 255]));
        let made = levels(TextureKind::Surface, 2, 2, &checker).unwrap();
        assert_eq!(made[1].2, [128, 128, 128, 255]);
    }

    /// The share of a size that is solid.
    fn solid(level: &Level) -> f64 {
        let texels = level.2.as_chunks::<4>().0;
        texels.iter().filter(|t| t[3] >= 128).count() as f64 / texels.len() as f64
    }

    #[test]
    fn smaller_sizes_stay_as_solid_as_the_full_one() {
        // Bars one texel wide, every fourth: a quarter is solid. A plain average would leave no
        // texel solid two sizes down, and making all the alike ones solid would leave a wall.
        let bars: Vec<u8> = (0..16 * 16_u32).flat_map(|i| [9, 9, 9, if i % 4 == 0 { 255 } else { 0 }]).collect();
        let made = levels(TextureKind::Colour, 16, 16, &bars).unwrap();
        for level in &made[..4] {
            assert_eq!(solid(level), 0.25, "{} wide", level.0);
        }
        // A solid texture is not touched.
        let plain = levels(TextureKind::Colour, 2, 2, &[255; 16]).unwrap();
        assert_eq!(plain[1].2, [255; 4]);
    }

    #[test]
    fn the_colour_of_a_hole_does_not_bleed_into_what_is_solid() {
        // White and solid beside black holes.
        let half = [255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255];
        let made = levels(TextureKind::Colour, 2, 2, &half).unwrap();
        assert_eq!(made[1].2[..3], [255, 255, 255]);
    }

    #[test]
    fn normals_stay_one_long_and_odd_sizes_reach_one_texel() {
        // Leaning left and leaning right cancel out to straight up.
        let pair = [37, 128, 218, 255, 218, 128, 218, 255];
        let made = levels(TextureKind::Normal, 2, 1, &pair).unwrap();
        assert_eq!(made[1].2[..3], [128, 128, 255]);
        let sizes: Vec<_> = levels(TextureKind::Colour, 5, 3, &[9; 60]).unwrap().iter().map(|l| (l.0, l.1)).collect();
        assert_eq!(sizes, [(5, 3), (2, 1), (1, 1)]);
        assert_eq!(levels(TextureKind::Colour, 2, 2, &[0; 15]).unwrap_err().code(), "render.bad_texture");
    }
}
