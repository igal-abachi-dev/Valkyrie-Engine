//! Drawing the engine's shapes: into pictures that are read back, or onto a window. Both go
//! through the same passes, so that they cannot differ.

use crate::{
    Camera, Capture, Executor, Geometry, Graph, Image, Look, Meshes, Paint, Painter, Picture, Shapes, Visibility,
};
use valkyrie_core::{Error, Result};
use valkyrie_gpu::{Gpu, Settings, State, Surface, Texture};

/// The largest a picture may be along either side.
const LARGEST: u32 = 8192;

/// The card and all that drawing keeps from frame to frame.
struct Drawer {
    gpu: Gpu,
    shapes: Shapes,
    geometry: Geometry,
    visibility: Visibility,
    painter: Painter,
    executor: Executor,
}

impl Drawer {
    fn open(settings: &Settings) -> Result<Drawer> {
        let mut gpu = Gpu::open(settings)?;
        let mut meshes = Meshes::new();
        let shapes = Shapes::add_to(&mut meshes)?;
        let geometry = Geometry::upload(&mut gpu, &meshes)?;
        let visibility = Visibility::new(&mut gpu, Visibility::SHADERS)?;
        let painter = Painter::new(&mut gpu, Visibility::SHADERS)?;
        Ok(Drawer { gpu, shapes, geometry, visibility, painter, executor: Executor::new() })
    }

    /// Records the drawing of `picture` into the open frame, and gives the painted texture.
    fn record(&mut self, picture: &Picture, camera: &Camera, size: [u32; 2], look: Look) -> Result<Texture> {
        let paints: Vec<Paint> = (picture.colours.iter().zip(&picture.ids))
            .map(|(&colour, &id)| Paint { colour, key: (id ^ (id >> 32)) as u32 })
            .collect();
        let mut graph = Graph::new();
        let gpu = &mut self.gpu;
        let seen = self.visibility.draw(gpu, &mut graph, &self.geometry, camera, size, &picture.instances)?;
        self.painter.paint(gpu, &mut graph, seen, &paints, size, look)?;
        self.executor.run(gpu, graph)?;
        Ok(self.painter.picture().expect("painted above"))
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
        self.0.visibility.reset_history();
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
        let ids = numbers(self.0.gpu.take(ids)?).into_iter().step_by(2).collect();
        let near = camera.near;
        let distance = numbers(self.0.gpu.take(depth)?)
            .into_iter()
            .map(f32::from_bits)
            .map(|depth| if depth > 0.0 { near / depth } else { 0.0 })
            .collect();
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
        if size.contains(&0) || size == self.surface.size() {
            return Ok(());
        }
        let size = size.map(|s| s.min(LARGEST));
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
        let shown = self.draw(picture, camera, look, false, true)?;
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
