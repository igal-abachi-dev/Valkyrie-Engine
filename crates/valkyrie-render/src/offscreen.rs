//! Pictures without a window: of any size, of any moment, for tools and tests.

use crate::{
    Camera, Capture, Executor, Geometry, Graph, Image, Look, Meshes, Paint, Painter, Picture, Shapes, Visibility,
};
use valkyrie_core::{Error, Result};
use valkyrie_gpu::{Gpu, Settings, Texture};

/// The largest a picture may be along either side.
const LARGEST: u32 = 8192;

/// A card that draws the engine's shapes into pictures that are read back. Each call waits for
/// the card, so it is for tools and tests, not for a game's frames.
///
/// ```no_run
/// use valkyrie_render::{Blender, Look, Offscreen, Snapshot};
///
/// let mut offscreen = Offscreen::open(&Default::default())?;
/// let picture = Blender::default().picture(offscreen.shapes(), &Snapshot::default(), &Snapshot::default(), 1.0);
/// let camera = valkyrie_render::Camera::looking_at([0.0, 2.0, 5.0], [0.0; 3], 74.0);
/// let capture = offscreen.capture(&picture, &camera, [640, 360], Look::Lit)?;
/// std::fs::write("picture.png", capture.image.to_png()).unwrap();
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Offscreen {
    gpu: Gpu,
    shapes: Shapes,
    geometry: Geometry,
    visibility: Visibility,
    painter: Painter,
    executor: Executor,
}

impl Offscreen {
    /// Opens a card and compiles what drawing needs.
    ///
    /// ```no_run
    /// let offscreen = valkyrie_render::Offscreen::open(&Default::default())?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn open(settings: &Settings) -> Result<Offscreen> {
        let mut gpu = Gpu::open(settings)?;
        let mut meshes = Meshes::new();
        let shapes = Shapes::add_to(&mut meshes)?;
        let geometry = Geometry::upload(&mut gpu, &meshes)?;
        let visibility = Visibility::new(&mut gpu, Visibility::SHADERS)?;
        let painter = Painter::new(&mut gpu, Visibility::SHADERS)?;
        Ok(Offscreen { gpu, shapes, geometry, visibility, painter, executor: Executor::new() })
    }

    /// The shapes it draws, for making the [`Picture`] to hand to [`Offscreen::capture`].
    ///
    /// ```no_run
    /// # fn show(offscreen: &valkyrie_render::Offscreen) {
    /// let shapes = offscreen.shapes();
    /// # }
    /// ```
    pub fn shapes(&self) -> &Shapes {
        &self.shapes
    }

    /// What the card's debug layer has said, if it was opened with one.
    ///
    /// ```no_run
    /// # fn check(offscreen: &mut valkyrie_render::Offscreen) -> valkyrie_core::Result<()> {
    /// assert!(offscreen.messages()?.is_empty());
    /// # Ok(())
    /// # }
    /// ```
    pub fn messages(&mut self) -> Result<Vec<String>> {
        self.gpu.wait_idle()?;
        Ok(self.gpu.messages())
    }

    /// Draws `picture` as `camera` sees it, `size` pixels wide and high (1 to 8192). The same
    /// arguments give the same result, whatever was drawn before.
    ///
    /// ```no_run
    /// # fn take(offscreen: &mut valkyrie_render::Offscreen, picture: &valkyrie_render::Picture, camera: valkyrie_render::Camera) -> valkyrie_core::Result<()> {
    /// let normals = offscreen.capture(picture, &camera, [1280, 720], valkyrie_render::Look::Normal)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn capture(&mut self, picture: &Picture, camera: &Camera, size: [u32; 2], look: Look) -> Result<Capture> {
        if size.iter().any(|&s| s == 0 || s > LARGEST) {
            let message = format!("a picture of {} by {} pixels", size[0], size[1]);
            return Err(Error::new("render.bad_size", message, "ask for 1 to 8192 pixels along each side"));
        }
        let paints: Vec<Paint> = (picture.colours.iter().zip(&picture.ids))
            .map(|(&colour, &id)| Paint { colour, key: (id ^ (id >> 32)) as u32 })
            .collect();
        // Nothing of the frame before: what was drawn last has no say in this picture.
        self.visibility.reset_history();
        self.gpu.begin_frame()?;
        let mut graph = Graph::new();
        let drawn = self.visibility.draw(&mut self.gpu, &mut graph, &self.geometry, camera, size, &picture.instances);
        let painted = drawn.and_then(|seen| self.painter.paint(&mut self.gpu, &mut graph, seen, &paints, size, look));
        let ran = painted.and_then(|_| self.executor.run(&mut self.gpu, graph));
        let mut read = |texture: Option<Texture>| self.gpu.read_texture(texture.expect("drawn into above"));
        let tickets = ran.and_then(|()| {
            let seen = self.visibility.pictures().expect("drawn above");
            Ok([read(self.painter.picture())?, read(Some(seen.ids))?, read(Some(seen.depth))?])
        });
        // The frame is closed whatever happened, so that the next call can open one.
        let ended = self.gpu.end_frame();
        let [colours, ids, depth] = tickets?;
        ended?;
        let pixels = self.gpu.take(colours)?;
        let numbers = |bytes: Vec<u8>| {
            let (all, _) = bytes.as_chunks::<4>();
            all.iter().map(|&n| u32::from_le_bytes(n)).collect::<Vec<u32>>()
        };
        let ids = numbers(self.gpu.take(ids)?).into_iter().step_by(2).collect();
        let near = camera.near;
        let distance = numbers(self.gpu.take(depth)?)
            .into_iter()
            .map(f32::from_bits)
            .map(|depth| if depth > 0.0 { near / depth } else { 0.0 })
            .collect();
        Ok(Capture { image: Image { width: size[0], height: size[1], pixels }, ids, distance })
    }
}
