//! Pictures of the World without a window.

use crate::Engine;
#[cfg(not(windows))]
use valkyrie_core::Error;
use valkyrie_core::{Result, StableId};
use valkyrie_render::{Camera, Capture, Look, Snapshot};

/// The picture that is asked for.
///
/// ```
/// let shot = valkyrie_engine::Shot::default();
/// assert_eq!((shot.size, shot.camera), ([640, 360], None));
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct Shot {
    /// Where to look from. None: the game's [`Viewpoint`](crate::Viewpoint), and without one a
    /// view from the south and above that takes in everything.
    pub camera: Option<Camera>,
    /// Width and height in pixels, 1 to 8192.
    pub size: [u32; 2],
    /// What to show.
    pub look: Look,
    /// Views to draw over it, by name, such as `collision`; a later one over an earlier one.
    /// See `World::view_names`.
    pub show: Vec<String>,
}

impl Default for Shot {
    fn default() -> Self {
        Shot { camera: None, size: [640, 360], look: Look::Lit, show: Vec::new() }
    }
}

/// A picture and what is in it.
///
/// ```no_run
/// # fn show(photo: valkyrie_engine::Photo) {
/// if let Some((instance, distance)) = photo.capture.at(10, 10) {
///     println!("{} at {distance} m", photo.things[instance].0);
/// }
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct Photo {
    /// The pixels, and what each shows.
    pub capture: Capture,
    /// Where it was looked from.
    pub camera: Camera,
    /// The tick that will run next.
    pub tick: u64,
    /// The entity and place of each instance the capture's numbers stand for.
    pub things: Vec<(StableId, [f64; 3])>,
    /// Lines and words of views and drawings that were left out, when there were too many.
    pub left_out: u64,
}

/// A camera for a game that has none: from the south and above, far enough to see everything.
pub(crate) fn framing(snapshot: &Snapshot) -> Camera {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for thing in &snapshot.things {
        let reach = f64::from(thing.scale.abs().max_element()) * 0.5;
        for i in 0..3 {
            low[i] = low[i].min(thing.position[i] - reach);
            high[i] = high[i].max(thing.position[i] + reach);
        }
    }
    if snapshot.things.is_empty() {
        (low, high) = ([-5.0; 3], [5.0; 3]);
    }
    let centre = [0, 1, 2].map(|i| (low[i] + high[i]) * 0.5);
    let span = (0..3).map(|i| high[i] - low[i]).fold(1.0, f64::max);
    let from = [centre[0], centre[1] + span * 0.6, centre[2] + span * 0.9];
    Camera::looking_at(from, centre, 60.0)
}

#[cfg(windows)]
pub(crate) mod darkroom {
    //! A thread that owns the card, so that the engine itself can move between threads.

    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::thread::JoinHandle;
    use valkyrie_core::{Error, Result};
    use valkyrie_render::{Blender, Camera, Capture, Look, Offscreen, Snapshot};

    struct Order {
        snapshot: Snapshot,
        camera: Camera,
        size: [u32; 2],
        look: Look,
    }

    pub(crate) struct Darkroom {
        orders: Option<Sender<Order>>,
        done: Mutex<Receiver<Result<Capture>>>,
        thread: Option<JoinHandle<()>>,
    }

    fn gone() -> Error {
        Error::new("engine.no_pictures", "the drawing thread stopped", "see the panic above; start again")
    }

    impl Darkroom {
        pub(crate) fn open() -> Result<Darkroom> {
            let (orders, asked) = channel::<Order>();
            let (answer, done) = channel();
            let (ready, opened) = channel();
            let thread = std::thread::Builder::new()
                .name("valkyrie pictures".into())
                .spawn(move || {
                    let mut card = match Offscreen::open(&Default::default()) {
                        Ok(card) => card,
                        Err(e) => return drop(ready.send(Err(e))),
                    };
                    let _ = ready.send(Ok(()));
                    for order in asked {
                        // One state, standing still: nothing moves in it.
                        let picture = Blender::default().picture(card.shapes(), &order.snapshot, &order.snapshot, 1.0);
                        let taken = card.capture(&picture, &order.camera, order.size, order.look);
                        if answer.send(taken).is_err() {
                            break;
                        }
                    }
                })
                .map_err(|e| Error::new("engine.no_thread", e.to_string(), "close programs that use many threads"))?;
            opened.recv().map_err(|_| gone())??;
            Ok(Darkroom { orders: Some(orders), done: Mutex::new(done), thread: Some(thread) })
        }

        pub(crate) fn take(&self, snapshot: Snapshot, camera: Camera, size: [u32; 2], look: Look) -> Result<Capture> {
            let order = Order { snapshot, camera, size, look };
            self.orders.as_ref().and_then(|o| o.send(order).ok()).ok_or_else(gone)?;
            self.done.lock().map_err(|_| gone())?.recv().map_err(|_| gone())?
        }
    }

    impl Drop for Darkroom {
        fn drop(&mut self) {
            // The thread ends when no more orders can come; the card is closed before we go on.
            self.orders = None;
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

impl Engine {
    /// Draws the World as it is now, without a window. The first call opens the graphics card
    /// (the offscreen mode does that at start). The World is not changed.
    ///
    /// ```no_run
    /// use valkyrie_engine::{Engine, Settings, Shot};
    ///
    /// let mut engine = Engine::start(Settings::default(), std::sync::Arc::new(valkyrie_engine::Empty))?;
    /// let photo = engine.capture(&Shot::default())?;
    /// std::fs::write("picture.png", photo.capture.image.to_png()).unwrap();
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn capture(&mut self, shot: &Shot) -> Result<Photo> {
        let (mut snapshot, mut left_out) = crate::view::snapshot_and_left_out(self.world_mut())?;
        let camera = shot.camera.or(snapshot.camera).unwrap_or_else(|| framing(&snapshot));
        let mut show: Vec<&str> = Vec::new();
        if shot.look == Look::Collision {
            // What collides instead of what is seen.
            snapshot.things.clear();
            show.push("collision");
        }
        for name in shot.show.iter().map(String::as_str) {
            if !show.contains(&name) {
                show.push(name);
            }
        }
        let mut drawings = Vec::new();
        for name in show {
            self.world_mut().view(name, &mut drawings)?;
        }
        left_out += crate::view::add_drawings(&mut snapshot, &drawings);
        let tick = snapshot.tick;
        // A patch is drawn among the things and is no entity: a pixel of one names nothing. A
        // picture numbers what it draws from 1, so the entities are numbered again without them.
        let mut things = Vec::new();
        let mut numbers = vec![0u32];
        for thing in &snapshot.things {
            let id = StableId::new(thing.id);
            if self.world().entity(id).is_some() {
                things.push((id, thing.position));
                numbers.push(things.len() as u32);
            } else {
                numbers.push(0);
            }
        }
        let mut capture = self.take(snapshot, camera, shot.size, shot.look)?;
        capture.ids.iter_mut().for_each(|id| *id = numbers.get(*id as usize).copied().unwrap_or(0));
        Ok(Photo { capture, camera, tick, things, left_out })
    }

    #[cfg(windows)]
    fn take(&mut self, snapshot: Snapshot, camera: Camera, size: [u32; 2], look: Look) -> Result<Capture> {
        if self.darkroom.is_none() {
            self.darkroom = Some(darkroom::Darkroom::open()?);
        }
        self.darkroom.as_ref().expect("opened above").take(snapshot, camera, size, look)
    }

    #[cfg(not(windows))]
    fn take(&mut self, _: Snapshot, _: Camera, _: [u32; 2], _: Look) -> Result<Capture> {
        let message = "pictures need Windows and a DirectX 12 card";
        Err(Error::new("engine.no_pictures", message, "take pictures on a Windows PC"))
    }
}
