//! Drawing the engine's shapes: into pictures that are read back, or onto a window. Both go
//! through the same passes, so that they cannot differ.

use crate::rays::Rays;
use crate::shading::{Lit, Shading};
use crate::{
    Camera, Capture, Executor, Geometry, Graph, Image, Instance, Look, Meshes, Paint, Painter, Picture, Shape,
};
use crate::{Material, Shapes, TextureId, TextureKind, Visibility, overlay};
use valkyrie_core::{Error, Result};
use valkyrie_gpu::{Gpu, PassTime, Settings, State, Surface, Texture};

#[cfg(test)]
mod frame_speed;

/// The largest a picture may be along either side.
const LARGEST: u32 = 8192;
/// How often a still lit picture is drawn over itself, so that the noise of its single shadow
/// rays averages out.
const STILL_FRAMES: u32 = 32;
/// The points of a pixel that upscaled frames look through in turn.
const JITTERS: u32 = 16;

/// The `number`th of points that stay spread evenly however many are taken, from 0 to 1.
fn halton(mut number: u32, base: u32) -> f32 {
    let (mut share, mut sum) = (1.0, 0.0);
    while number > 0 {
        share /= base as f32;
        sum += share * (number % base) as f32;
        number /= base;
    }
    sum
}

/// A picture of one value a pixel, stretched from one size to another by taking the nearest.
fn stretched<T: Copy>(values: Vec<T>, from: [u32; 2], to: [u32; 2]) -> Vec<T> {
    if from == to {
        return values;
    }
    let at = |out: u32, i: usize| (u64::from(out) * u64::from(from[i]) / u64::from(to[i])) as usize;
    let mut made = Vec::with_capacity(to[0] as usize * to[1] as usize);
    for y in 0..to[1] {
        for x in 0..to[0] {
            made.push(values[at(y, 1) * from[0] as usize + at(x, 0)]);
        }
    }
    made
}

/// A render scale within what upscaling can make something of; `None` is no upscaling.
fn scale_of(scale: Option<f32>) -> Option<f32> {
    scale.filter(|s| s.is_finite()).map(|s| s.clamp(0.25, 1.0))
}
/// How many frames a reference picture adds up.
const REFERENCE_FRAMES: u32 = 4096;

/// `picture` with nothing moving in it.
fn still(picture: &Picture) -> Picture {
    let mut still = picture.clone();
    for instance in &mut still.instances {
        (instance.previous_position, instance.previous_rotation) = (instance.position, instance.rotation);
    }
    still
}

/// The card and all that drawing keeps from frame to frame.
struct Drawer {
    gpu: Gpu,
    shapes: Shapes,
    geometry: Geometry,
    visibility: Visibility,
    painter: Painter,
    shading: Shading,
    rays: Rays,
    /// Light is to be worked out the slow way.
    reference: bool,
    /// The share of each side the picture is worked out at, before it is upscaled.
    scale: Option<f32>,
    /// Which point of the pixels the next upscaled frame looks through, and the last did.
    jitters: u32,
    jitter_before: Option<[f32; 2]>,
    executor: Executor,
    /// Room for a picture's things and its drawn lines together, kept from frame to frame.
    joined: Vec<Instance>,
}

impl Drawer {
    fn open(settings: &Settings) -> Result<Drawer> {
        let mut gpu = Gpu::open(settings)?;
        let mut meshes = Meshes::new();
        let shapes = Shapes::add_to(&mut meshes)?;
        let geometry = Geometry::upload(&mut gpu, &meshes)?;
        let visibility = Visibility::new(&mut gpu, Visibility::SHADERS)?;
        let painter = Painter::new(&mut gpu, Visibility::SHADERS)?;
        let shading = Shading::new(&mut gpu, Visibility::SHADERS)?;
        Ok(Drawer {
            gpu,
            shapes,
            geometry,
            visibility,
            painter,
            shading,
            rays: Rays::new(),
            reference: false,
            scale: None,
            jitters: 0,
            jitter_before: None,
            executor: Executor::new(),
            joined: Vec::new(),
        })
    }

    /// Records the drawing of `picture` into the open frame, and gives the painted texture.
    /// The size a picture shown at `size` is worked out at.
    fn worked_at(&self, size: [u32; 2], look: Look) -> [u32; 2] {
        match self.scale.filter(|_| look == Look::Lit && !self.reference) {
            Some(scale) => size.map(|side| ((side as f32 * scale).round() as u32).max(1)),
            None => size,
        }
    }

    /// Forgets the frames before, as after a jump.
    fn forget(&mut self) {
        self.visibility.reset_history();
        self.shading.forget();
        (self.jitters, self.jitter_before) = (0, None);
    }

    fn record(&mut self, picture: &Picture, camera: &Camera, size: [u32; 2], look: Look) -> Result<Texture> {
        // With upscaling the light is worked out smaller, each frame through another point of
        // the pixels, and gathered at the size shown.
        let upscale = self.scale.is_some() && look == Look::Lit && !self.reference;
        let worked = self.worked_at(size, look);
        let jitter = if upscale {
            let number = self.jitters % JITTERS + 1;
            self.jitters = self.jitters.wrapping_add(1);
            [halton(number, 2) - 0.5, halton(number, 3) - 0.5]
        } else {
            [0.0; 2]
        };
        let moved = self.jitter_before.map_or([0.0; 2], |before| [before[0] - jitter[0], before[1] - jitter[1]]);
        self.jitter_before = Some(jitter);
        self.visibility.jitter = jitter;
        self.visibility.hide_see_through = look == Look::Lit;
        self.visibility.sharper = worked[0] as f32 / size[0] as f32;

        // Lines and words come after the things: what a pixel of theirs stands for is nothing.
        let cube = self.shapes.mesh(Shape::Box);
        let drawn = overlay::boxes(&picture.lines, &picture.notes, camera, worked, cube);
        // A city's things are many megabytes, so they are copied only to have lines after them.
        let instances: &[Instance] = if drawn.is_empty() {
            &picture.instances
        } else {
            self.joined.clear();
            self.joined.extend_from_slice(&picture.instances);
            self.joined.extend(drawn.iter().map(|(instance, colour)| {
                // A drawn colour is what the screen is to show, so the light for it is worked back.
                let colour = colour.map(|c| crate::material::light_of(c.clamp(0.0, 1.0)));
                Instance { material: Material { colour, unlit: true, ..Material::default() }, ..*instance }
            }));
            &self.joined
        };
        let mut graph = Graph::new();
        let gpu = &mut self.gpu;
        self.visibility.maps = self.shading.texture_indices(gpu)?;
        let seen = self.visibility.draw(gpu, &mut graph, &self.geometry, camera, worked, instances)?;
        // The picture as it is seen is lit from the materials; the others are drawn to be read.
        if look == Look::Lit {
            let coarse_below = self.visibility.coarse_below;
            let traced = self.rays.update(gpu, &mut graph, &self.geometry, camera, worked, coarse_below, instances)?;
            let (sun, sky, lamps) = (picture.sun, picture.sky, picture.lamps.as_slice());
            let decals = picture.decals.as_slice();
            let lens = picture.lens;
            let grade = picture.grade;
            let (fog_volumes, eye) = (picture.fog_volumes.as_slice(), camera.position);
            let (reference, overlay_from) = (self.reference, picture.instances.len() as u32);
            let lit = Lit { sun, sky, lamps, decals, fog_volumes, lens, grade, eye, reference, overlay_from };
            let materials = self.visibility.materials();
            self.shading.draw(
                gpu,
                &mut graph,
                seen,
                materials,
                traced,
                &lit,
                worked,
                size,
                upscale.then_some(moved),
            )?;
            self.executor.run(gpu, graph)?;
            Ok(self.shading.picture().expect("drawn above"))
        } else {
            let things = (picture.colours.iter().zip(&picture.ids)).map(|(&colour, &id)| Paint {
                colour,
                key: (id ^ (id >> 32)) as u32,
                flat: false,
            });
            let lines = drawn.iter().map(|&(_, colour)| Paint { colour, key: 0, flat: true });
            let paints: Vec<Paint> = things.chain(lines).collect();
            self.painter.paint(gpu, &mut graph, seen, &paints, size, look)?;
            self.executor.run(gpu, graph)?;
            Ok(self.painter.picture().expect("painted above"))
        }
    }

    fn messages(&mut self) -> Result<Vec<String>> {
        self.gpu.wait_idle()?;
        Ok(self.gpu.messages())
    }
}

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
pub struct Offscreen(Drawer);

impl Offscreen {
    /// Opens a card and compiles what drawing needs.
    ///
    /// ```no_run
    /// let offscreen = valkyrie_render::Offscreen::open(&Default::default())?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn open(settings: &Settings) -> Result<Offscreen> {
        Drawer::open(settings).map(Offscreen)
    }

    /// The shapes it draws, for making the [`Picture`] to hand to [`Offscreen::capture`].
    ///
    /// ```no_run
    /// # fn show(offscreen: &valkyrie_render::Offscreen) {
    /// let shapes = offscreen.shapes();
    /// # }
    /// ```
    pub fn shapes(&self) -> &Shapes {
        &self.0.shapes
    }

    /// Adds a texture that materials of later pictures may name: `texels` are 4 bytes each, row
    /// by row, with sides of 1 to [`TEXTURE_LARGEST`](crate::TEXTURE_LARGEST).
    ///
    /// ```no_run
    /// use valkyrie_render::{Material, Offscreen, TextureKind};
    ///
    /// let mut offscreen = Offscreen::open(&Default::default())?;
    /// let checker = [255, 255, 255, 255, 40, 40, 40, 255, 40, 40, 40, 255, 255, 255, 255, 255];
    /// let map = offscreen.add_texture(TextureKind::Colour, 2, 2, &checker)?;
    /// let tiles = Material { colour_map: Some(map), tile: 1.0, ..Material::default() };
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn add_texture(&mut self, kind: TextureKind, width: u32, height: u32, texels: &[u8]) -> Result<TextureId> {
        self.0.shading.add_texture(&mut self.0.gpu, kind, width, height, texels)
    }

    /// The time each pass took on the card, for the newest finished frame: a frame or two old,
    /// and empty before there is one.
    ///
    /// ```no_run
    /// # fn cost(offscreen: &valkyrie_render::Offscreen) {
    /// let total: f64 = offscreen.pass_times().iter().map(|pass| pass.milliseconds).sum();
    /// # }
    /// ```
    pub fn pass_times(&self) -> &[PassTime] {
        self.0.gpu.pass_times()
    }

    /// How much of the picture to work out.
    /// `Some(scale)` works each side out at that share, 0.25 to 1, and gathers frames into the
    /// size shown, which also smooths edges; 0.75 gives 1440p from 1080p. `None`, the start,
    /// works out every pixel.
    ///
    /// ```no_run
    /// # fn choose(offscreen: &mut valkyrie_render::Offscreen) {
    /// offscreen.set_render_scale(Some(0.75));
    /// # }
    /// ```
    pub fn set_render_scale(&mut self, scale: Option<f32>) {
        self.0.scale = scale_of(scale);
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
        self.0.messages()
    }

    /// The lit picture worked out the slow way: every lamp asked whether it can be seen, nothing
    /// smoothed, added up over many frames. It takes the same short cuts in what light does as
    /// [`Offscreen::capture`], so the difference between the two is what smoothing and sampling
    /// cost. For checks; a large picture takes long.
    ///
    /// ```no_run
    /// # fn check(offscreen: &mut valkyrie_render::Offscreen, picture: &valkyrie_render::Picture, camera: valkyrie_render::Camera) -> valkyrie_core::Result<()> {
    /// let truth = offscreen.capture_reference(picture, &camera, [256, 128])?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn capture_reference(&mut self, picture: &Picture, camera: &Camera, size: [u32; 2]) -> Result<Capture> {
        self.0.reference = true;
        let taken = self.capture(picture, camera, size, Look::Lit);
        self.0.reference = false;
        taken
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
        // Nothing of the frame before: what was drawn last has no say in this picture.
        self.0.forget();
        let moving = picture;
        let still = still(picture);
        let picture = &still;
        let frames = match (look, self.0.reference) {
            (Look::Lit, true) => REFERENCE_FRAMES,
            (Look::Lit, false) => STILL_FRAMES,
            _ => 1,
        };
        for _ in 1..frames {
            self.0.gpu.begin_frame()?;
            let drawn = self.0.record(picture, camera, size, look);
            self.0.gpu.end_frame()?;
            drawn?;
        }
        // The last frame has the movement in it where the lens is to show it.
        let last = if moving.lens.motion_blur > 0.0 { moving } else { picture };
        self.read_frame(last, camera, size, look)
    }

    /// Draws one more frame after the last one of this card, as a window does, and reads it
    /// back. What moved since is followed, so a series of these shows what a player would see;
    /// each depends on those before it. Arguments as for [`Offscreen::capture`].
    ///
    /// ```no_run
    /// # fn take(offscreen: &mut valkyrie_render::Offscreen, pictures: &[valkyrie_render::Picture], camera: valkyrie_render::Camera) -> valkyrie_core::Result<()> {
    /// for picture in pictures {
    ///     let frame = offscreen.capture_next(picture, &camera, [1280, 720], valkyrie_render::Look::Lit)?;
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn capture_next(&mut self, picture: &Picture, camera: &Camera, size: [u32; 2], look: Look) -> Result<Capture> {
        if size.iter().any(|&s| s == 0 || s > LARGEST) {
            let message = format!("a picture of {} by {} pixels", size[0], size[1]);
            return Err(Error::new("render.bad_size", message, "ask for 1 to 8192 pixels along each side"));
        }
        self.read_frame(picture, camera, size, look)
    }

    /// Draws a frame and reads back its colours, and what is where in it.
    fn read_frame(&mut self, picture: &Picture, camera: &Camera, size: [u32; 2], look: Look) -> Result<Capture> {
        self.0.gpu.begin_frame()?;
        let tickets = self.0.record(picture, camera, size, look).and_then(|painted| {
            let seen = self.0.visibility.pictures().expect("drawn above");
            let mut read = |texture| self.0.gpu.read_texture(texture);
            Ok([read(painted)?, read(seen.ids)?, read(seen.depth)?])
        });
        // The frame is closed whatever happened, so that the next call can open one.
        let ended = self.0.gpu.end_frame();
        let [colours, ids, depth] = tickets?;
        ended?;
        let pixels = self.0.gpu.take(colours)?;
        let numbers = |bytes: Vec<u8>| {
            let (all, _) = bytes.as_chunks::<4>();
            all.iter().map(|&n| u32::from_le_bytes(n)).collect::<Vec<u32>>()
        };
        let things = picture.instances.len() as u32;
        let ids = numbers(self.0.gpu.take(ids)?).into_iter().step_by(2).map(|id| if id > things { 0 } else { id });
        let ids: Vec<u32> = ids.collect();
        let near = camera.near;
        let distance: Vec<f32> = numbers(self.0.gpu.take(depth)?)
            .into_iter()
            .map(f32::from_bits)
            .map(|depth| if depth > 0.0 { near / depth } else { 0.0 })
            .collect();
        // What is where was found at the size worked at: each pixel shown takes the nearest.
        let worked = self.0.worked_at(size, look);
        let (ids, distance) = (stretched(ids, worked, size), stretched(distance, worked, size));
        Ok(Capture { image: Image { width: size[0], height: size[1], pixels }, ids, distance })
    }
}

/// A window's pictures, drawn as [`Offscreen`] draws them.
///
/// ```no_run
/// # fn run(window: isize, picture: valkyrie_render::Picture, camera: valkyrie_render::Camera) -> valkyrie_core::Result<()> {
/// use valkyrie_render::{Look, Screen};
///
/// let mut screen = Screen::open(window, [1280, 720], &Default::default())?;
/// loop {
///     screen.wait();
///     screen.show(&picture, &camera, Look::Lit, true)?;
/// }
/// # }
/// ```
pub struct Screen {
    drawer: Drawer,
    surface: Surface,
}

impl Screen {
    /// Opens a card for the window with this `HWND`, `size` pixels inside. The window must
    /// outlive the screen.
    ///
    /// ```no_run
    /// # fn open(window: isize) -> valkyrie_core::Result<()> {
    /// let screen = valkyrie_render::Screen::open(window, [1280, 720], &Default::default())?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn open(window: isize, size: [u32; 2], settings: &Settings) -> Result<Screen> {
        let mut drawer = Drawer::open(settings)?;
        let surface = drawer.gpu.create_surface(window, size)?;
        Ok(Screen { drawer, surface })
    }

    /// The shapes it draws.
    ///
    /// ```no_run
    /// # fn show(screen: &valkyrie_render::Screen) {
    /// let shapes = screen.shapes();
    /// # }
    /// ```
    pub fn shapes(&self) -> &Shapes {
        &self.drawer.shapes
    }

    /// Adds a texture that materials of later frames may name, as
    /// [`Offscreen::add_texture`] does.
    ///
    /// ```no_run
    /// # fn add(screen: &mut valkyrie_render::Screen) -> valkyrie_core::Result<()> {
    /// let map = screen.add_texture(valkyrie_render::TextureKind::Surface, 1, 1, &[255, 128, 0, 0])?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn add_texture(&mut self, kind: TextureKind, width: u32, height: u32, texels: &[u8]) -> Result<TextureId> {
        self.drawer.shading.add_texture(&mut self.drawer.gpu, kind, width, height, texels)
    }

    /// Width and height of the pictures in pixels.
    ///
    /// ```no_run
    /// # fn show(screen: &valkyrie_render::Screen) {
    /// let [width, height] = screen.size();
    /// # }
    /// ```
    pub fn size(&self) -> [u32; 2] {
        self.surface.size()
    }

    /// Follows the window to another size. A size of nothing, as of a minimised window, keeps
    /// the old one.
    ///
    /// ```no_run
    /// # fn resized(screen: &mut valkyrie_render::Screen) -> valkyrie_core::Result<()> {
    /// screen.resize([1920, 1080])?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn resize(&mut self, size: [u32; 2]) -> Result<()> {
        let size = size.map(|s| s.min(LARGEST));
        if size.contains(&0) || size == self.surface.size() {
            return Ok(());
        }
        self.drawer.gpu.resize_surface(&mut self.surface, size)
    }

    /// Waits until the screen can take another frame. Call it before reading input, so that the
    /// picture shows the latest.
    ///
    /// ```no_run
    /// # fn frame(screen: &valkyrie_render::Screen) {
    /// screen.wait();
    /// # }
    /// ```
    pub fn wait(&self) {
        self.surface.wait();
    }

    /// Draws `picture` and shows it. With `wait_for_screen` it changes with the screen's
    /// refresh; without, at once, which may tear and is for measuring.
    ///
    /// ```no_run
    /// # fn frame(screen: &mut valkyrie_render::Screen, picture: &valkyrie_render::Picture, camera: valkyrie_render::Camera) -> valkyrie_core::Result<()> {
    /// screen.show(picture, &camera, valkyrie_render::Look::Lit, true)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn show(&mut self, picture: &Picture, camera: &Camera, look: Look, wait_for_screen: bool) -> Result<()> {
        self.draw(picture, camera, look, wait_for_screen, false).map(drop)
    }

    /// As [`Screen::show`], and gives back the pixels that were put on the screen. It waits for
    /// the card, so it is for checks.
    ///
    /// ```no_run
    /// # fn check(screen: &mut valkyrie_render::Screen, picture: &valkyrie_render::Picture, camera: valkyrie_render::Camera) -> valkyrie_core::Result<()> {
    /// let shown = screen.show_and_read(picture, &camera, valkyrie_render::Look::Lit)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn show_and_read(&mut self, picture: &Picture, camera: &Camera, look: Look) -> Result<Image> {
        // As `Offscreen::capture` draws, so that the two give the same pixels.
        self.drawer.forget();
        let still = still(picture);
        let frames = if look == Look::Lit { STILL_FRAMES } else { 1 };
        for _ in 1..frames {
            self.draw(&still, camera, look, false, false)?;
        }
        let shown = self.draw(&still, camera, look, false, true)?;
        Ok(shown.expect("asked for"))
    }

    fn draw(
        &mut self,
        picture: &Picture,
        camera: &Camera,
        look: Look,
        wait_for_screen: bool,
        read: bool,
    ) -> Result<Option<Image>> {
        let size = self.surface.size();
        self.drawer.gpu.begin_frame()?;
        let recorded = self.drawer.record(picture, camera, size, look).and_then(|painted| {
            let into = self.surface.back_buffer()?;
            let gpu = &mut self.drawer.gpu;
            gpu.copy_texture(painted, into)?;
            let ticket = read.then(|| gpu.read_texture(into)).transpose()?;
            gpu.transition(into, State::Present)?;
            Ok(ticket)
        });
        let ended = self.drawer.gpu.end_frame();
        let ticket = recorded?;
        ended?;
        let pixels = ticket.map(|t| self.drawer.gpu.take(t)).transpose()?;
        self.drawer.gpu.present(&mut self.surface, wait_for_screen)?;
        Ok(pixels.map(|pixels| Image { width: size[0], height: size[1], pixels }))
    }

    /// The time each pass took on the card, for the newest finished frame: a frame or two old,
    /// and empty before there is one.
    ///
    /// ```no_run
    /// # fn cost(screen: &valkyrie_render::Screen) {
    /// let total: f64 = screen.pass_times().iter().map(|pass| pass.milliseconds).sum();
    /// # }
    /// ```
    pub fn pass_times(&self) -> &[PassTime] {
        self.drawer.gpu.pass_times()
    }

    /// How much of the picture to work out.
    /// `Some(scale)` works each side out at that share, 0.25 to 1, and gathers frames into the
    /// size shown, which also smooths edges; 0.75 gives 1440p from 1080p. `None`, the start,
    /// works out every pixel.
    ///
    /// ```no_run
    /// # fn choose(screen: &mut valkyrie_render::Screen) {
    /// screen.set_render_scale(Some(0.75));
    /// # }
    /// ```
    pub fn set_render_scale(&mut self, scale: Option<f32>) {
        self.drawer.scale = scale_of(scale);
    }

    /// What the card's debug layer has said, if it was opened with one.
    ///
    /// ```no_run
    /// # fn check(screen: &mut valkyrie_render::Screen) -> valkyrie_core::Result<()> {
    /// assert!(screen.messages()?.is_empty());
    /// # Ok(())
    /// # }
    /// ```
    pub fn messages(&mut self) -> Result<Vec<String>> {
        self.drawer.messages()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Blender, Lens, Material, Shape, Snapshot, Thing, daylight};
    use valkyrie_core::{Quat, Vec3};

    /// One frame after what was drawn before, as on a screen, and how bright it is.
    fn next(offscreen: &mut Offscreen, picture: &Picture, camera: &Camera) -> u64 {
        offscreen.0.gpu.begin_frame().unwrap();
        let painted = offscreen.0.record(picture, camera, [128, 64], Look::Lit).unwrap();
        let ticket = offscreen.0.gpu.read_texture(painted).unwrap();
        offscreen.0.gpu.end_frame().unwrap();
        let pixels = offscreen.0.gpu.take(ticket).unwrap();
        let (pixels, _) = pixels.as_chunks::<4>();
        pixels.iter().map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])).sum::<u64>() / pixels.len() as u64
    }

    #[test]
    fn the_eye_is_settled_a_second_after_the_light_changes() {
        let mut offscreen = Offscreen::open(&Default::default()).expect("a graphics card");
        let floor = Thing {
            id: 1,
            shape: Shape::Box,
            position: [0.0, -0.5, 0.0],
            rotation: Quat::IDENTITY,
            scale: Vec3::new(60.0, 1.0, 60.0),
            colour: [0.5, 0.5, 0.5],
            material: Default::default(),
        };
        let at = |offscreen: &Offscreen, hour: f32| {
            let (sun, night) = daylight(hour);
            let sky = crate::Sky { night, ..Default::default() };
            let lens = Lens::default();
            let snapshot = Snapshot { things: vec![floor], sun, sky, lens, ..Snapshot::default() };
            Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0)
        };
        let camera = Camera::looking_at([0.0, 4.0, 6.0], [0.0, 0.5, -1.0], 60.0);
        let (night, noon) = (at(&offscreen, 23.0), at(&offscreen, 12.0));
        let of_noon = |offscreen: &mut Offscreen| {
            let captured = offscreen.capture(&noon, &camera, [128, 64], Look::Lit).unwrap();
            let (pixels, _) = captured.image.pixels.as_chunks::<4>();
            pixels.iter().map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])).sum::<u64>()
                / pixels.len() as u64
        };
        let settled = of_noon(&mut offscreen);
        // Out of the dark into the day, as out of a tunnel.
        offscreen.capture(&night, &camera, [128, 64], Look::Lit).unwrap();
        let after: Vec<u64> = (0..90).map(|_| next(&mut offscreen, &noon, &camera)).collect();
        assert!(after[0] > settled + 15, "dazzled at first: {} then {settled}", after[0]);
        assert!(after[59].abs_diff(settled) <= 6, "after a second: {} against {settled}", after[59]);
        // From then on it holds still.
        let steady = &after[60..];
        assert!(steady.iter().max().unwrap() - steady.iter().min().unwrap() <= 4, "{steady:?}");
    }

    #[test]
    fn things_far_down_a_long_list_are_drawn_as_at_its_start() {
        let mut offscreen = Offscreen::open(&Default::default()).expect("a graphics card");
        let thing = |id: u64, position: [f64; 3], size: [f32; 3], colour: [f32; 3], glow: f32| Thing {
            id,
            shape: Shape::Box,
            position,
            rotation: Quat::IDENTITY,
            scale: Vec3::from_array(size),
            colour,
            material: Material { glow: [glow; 3], ..Default::default() },
        };
        let near = [
            thing(5001, [0.0, -0.5, 0.0], [20.0, 1.0, 20.0], [0.5, 0.5, 0.5], 0.0),
            thing(5002, [-1.0, 0.5, 0.0], [1.0; 3], [0.7, 0.1, 0.1], 0.0),
            thing(5003, [1.5, 0.5, 0.0], [0.5; 3], [1.0, 0.8, 0.5], 4.0),
        ];
        // Several jobs' worth of things far behind the eye, of materials the near ones do not have.
        let far = (0..3 * crate::visibility::PIECE as u64).map(|n| {
            let colour = [(n % 7) as f32 / 7.0, 0.3, 0.9];
            thing(n + 1, [(n % 50) as f64, 0.0, 500.0 + (n / 50) as f64], [0.5; 3], colour, 0.0)
        });
        let (sun, night) = daylight(20.0);
        let camera = Camera::looking_at([0.0, 2.0, 5.0], [0.0, 0.3, 0.0], 60.0);
        let mut capture = |things: Vec<Thing>, look| {
            let sky = crate::Sky { night, ..Default::default() };
            let snapshot = Snapshot { things, sun, sky, lens: Lens::default(), ..Snapshot::default() };
            let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
            offscreen.capture(&picture, &camera, [160, 90], look).unwrap().image.pixels
        };
        let long: Vec<Thing> = far.chain(near).collect();
        for look in [Look::Lit, Look::Normal, Look::Object] {
            let (short, long) = (capture(near.to_vec(), look), capture(long.clone(), look));
            let different = short.iter().zip(&long).filter(|(a, b)| a != b).count();
            assert_eq!(different, 0, "{look:?}");
        }
    }
}
