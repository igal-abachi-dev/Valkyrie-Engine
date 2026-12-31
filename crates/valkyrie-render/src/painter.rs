//! From the visibility buffer to a picture to look at.

use crate::{Graph, Look, Reloaded, ResourceId, Seen, ShaderSet};
use valkyrie_core::Result;
use valkyrie_gpu::{Buffer, BufferDesc, Format, Gpu, Pipeline, State, Texture, TextureDesc};

/// How one instance is coloured.
///
/// ```
/// let red = valkyrie_render::Paint { colour: [0.8, 0.1, 0.1], key: 7, flat: false };
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Paint {
    /// Red, green and blue of the light it gives back, each 0 to 1.
    pub colour: [f32; 3],
    /// Chooses its colour in [`Look::Object`]: give the same thing the same key.
    pub key: u32,
    /// Show `colour` as it is in every look, with no light or depth on it: for drawn lines.
    pub flat: bool,
}

/// Paints what a [`Visibility`](crate::Visibility) saw.
///
/// ```no_run
/// use valkyrie_render::{Painter, Visibility};
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// let painter = Painter::new(&mut gpu, Visibility::SHADERS)?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Painter {
    shaders: ShaderSet,
    pipeline: Pipeline,
    paints: Option<(Buffer, usize)>,
    picture: Option<(Texture, [u32; 2])>,
}

impl Painter {
    /// Compiles the pass from the shaders in `folder`.
    ///
    /// ```no_run
    /// # fn open(gpu: &mut valkyrie_gpu::Gpu) -> valkyrie_core::Result<()> {
    /// let painter = valkyrie_render::Painter::new(gpu, valkyrie_render::Visibility::SHADERS)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn new(gpu: &mut Gpu, folder: &str) -> Result<Painter> {
        let mut shaders = ShaderSet::new(folder)?;
        let pipeline = shaders.compute(gpu, "paint", "paint.hlsl", "paint")?;
        Ok(Painter { shaders, pipeline, paints: None, picture: None })
    }

    /// Compiles changed shaders again; see [`ShaderSet::reload`].
    ///
    /// ```no_run
    /// # fn frame(painter: &mut valkyrie_render::Painter, gpu: &mut valkyrie_gpu::Gpu) -> valkyrie_core::Result<()> {
    /// painter.reload(gpu)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn reload(&mut self, gpu: &mut Gpu) -> Result<Reloaded> {
        self.shaders.reload(gpu)
    }

    /// The picture of the last [`Painter::paint`], RGBA8 as a screen takes it.
    ///
    /// ```no_run
    /// # fn read(painter: &valkyrie_render::Painter, gpu: &mut valkyrie_gpu::Gpu) -> valkyrie_core::Result<()> {
    /// if let Some(picture) = painter.picture() {
    ///     let coming = gpu.read_texture(picture)?;
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn picture(&self) -> Option<Texture> {
        self.picture.map(|p| p.0)
    }

    /// Adds the pass that paints `seen` to the graph of the frame being recorded, and gives the
    /// picture. `paints` holds one entry for each instance that was drawn, in the same order;
    /// `size` is the size given to the drawing.
    ///
    /// ```no_run
    /// # fn frame(p: &mut valkyrie_render::Painter, gpu: &mut valkyrie_gpu::Gpu, graph: &mut valkyrie_render::Graph, seen: valkyrie_render::Seen) -> valkyrie_core::Result<()> {
    /// let picture = p.paint(gpu, graph, seen, &[], [1280, 720], valkyrie_render::Look::Normal)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn paint(
        &mut self,
        gpu: &mut Gpu,
        graph: &mut Graph<'_>,
        seen: Seen,
        paints: &[Paint],
        size: [u32; 2],
        look: Look,
    ) -> Result<ResourceId> {
        let needed = paints.len().max(1);
        if self.paints.is_none_or(|(_, room)| room < needed) {
            if let Some((old, _)) = self.paints.take() {
                gpu.destroy_buffer(old)?;
            }
            let room = needed.next_power_of_two();
            let desc = BufferDesc::new("paints", room as u64 * 16, 16);
            self.paints = Some((gpu.create_buffer(&desc)?, room));
        }
        if self.picture.is_none_or(|(_, of)| of != size) {
            if let Some((old, _)) = self.picture.take() {
                gpu.destroy_texture(old)?;
            }
            let desc = TextureDesc::new("picture", size[0], size[1], Format::Rgba8).storage();
            self.picture = Some((gpu.create_texture(&desc)?, size));
        }
        let (buffer, picture) = (self.paints.expect("made above").0, self.picture.expect("made above").0);
        let mut bytes = Vec::with_capacity(paints.len() * 16);
        for paint in paints {
            for part in paint.colour {
                // Below zero means flat; `paint.hlsl` turns it back.
                let part = if paint.flat { -1.0 - part } else { part };
                bytes.extend(part.to_le_bytes());
            }
            bytes.extend(paint.key.to_le_bytes());
        }
        if !bytes.is_empty() {
            gpu.write_buffer(buffer, 0, &bytes)?;
        }

        let colours = graph.import("paints", buffer);
        let into = graph.import("picture", picture);
        let pipeline = self.pipeline;
        let reads = [seen.frame, seen.placed, seen.vertices, seen.indices, seen.ids, seen.depth, colours];
        let mut pass = graph.pass("paint").writes(into, State::Storage);
        for read in reads {
            pass = pass.reads(read, State::ShaderRead);
        }
        pass.run(move |pass| {
            let mut constants = [0; 9];
            for (slot, read) in constants.iter_mut().zip(reads) {
                *slot = pass.read_index(read)?;
            }
            constants[7] = pass.storage_index(into)?;
            constants[8] = match look {
                Look::Collision => Look::Lit as u32,
                other => other as u32,
            };
            pass.commands.dispatch(pipeline, &constants, [size[0].div_ceil(8), size[1].div_ceil(8), 1])
        });
        Ok(into)
    }

    /// Frees what it made.
    ///
    /// ```no_run
    /// # fn done(painter: valkyrie_render::Painter, gpu: &mut valkyrie_gpu::Gpu) -> valkyrie_core::Result<()> {
    /// painter.destroy(gpu)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn destroy(self, gpu: &mut Gpu) -> Result<()> {
        if let Some((buffer, _)) = self.paints {
            gpu.destroy_buffer(buffer)?;
        }
        if let Some((texture, _)) = self.picture {
            gpu.destroy_texture(texture)?;
        }
        Ok(())
    }
}
