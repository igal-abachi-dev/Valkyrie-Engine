//! Drawing from systems. Like the log, what systems running side by side draw is kept in the
//! order of the schedule.

use crate::resource::Resource;
use crate::system::{Setup, SystemParam};
use crate::world::World;
use std::collections::BTreeMap;
use valkyrie_core::{Drawing, Error, Hasher64, Mark, Result};

/// The most drawings a World holds. What is drawn beyond that is only counted.
///
/// ```
/// assert_eq!(valkyrie_ecs::DRAWINGS, 20_000);
/// ```
pub const DRAWINGS: usize = 20_000;

/// The most lines one picture draws over the World. A view that has more to show than this
/// shows each thing more coarsely rather than leaving some out.
///
/// ```
/// assert_eq!(valkyrie_ecs::DRAWN_LINES, 20_000);
/// ```
pub const DRAWN_LINES: usize = 20_000;

/// The most letters of one drawn line of words; the rest are cut off.
const LETTERS: usize = 80;

/// What one system drew in one tick, held to the same limits as the World.
#[derive(Default)]
pub(crate) struct DrawBuffer {
    pub(crate) items: Vec<Drawing>,
    pub(crate) dropped: u64,
}

impl DrawBuffer {
    pub(crate) fn push(&mut self, mut drawing: Drawing) {
        if !drawing.finite() {
            return;
        }
        if self.items.len() >= DRAWINGS {
            self.dropped += 1;
            return;
        }
        if let Mark::Text { text, .. } = &mut drawing.mark
            && let Some((end, _)) = text.char_indices().nth(LETTERS)
        {
            text.truncate(end);
            text.shrink_to_fit();
        }
        drawing.ticks = drawing.ticks.max(1);
        self.items.push(drawing);
    }
}

/// The most marks on surfaces (patches and decals) kept, apart from the other drawings: of more,
/// the oldest go first. Trimmed a few hundred at a time.
const PATCHES: usize = 6_000;
const PATCH_SLACK: usize = 256;

/// What is drawn over the World just now. Marks on surfaces, such as skid marks and bullet holes,
/// have room of their own, so that they never crowd out lines and words: the newest 6,000 are
/// kept. Not part of the state hash.
///
/// ```
/// let world = valkyrie_ecs::World::new(0);
/// assert!(world.drawings().items().is_empty());
/// ```
#[derive(Clone, Default)]
pub struct Drawings {
    items: Vec<Drawing>,
    patches: usize,
    dropped: u64,
}

fn is_patch(drawing: &Drawing) -> bool {
    matches!(drawing.mark, Mark::Patch { .. } | Mark::Decal { .. })
}

impl Drawings {
    /// Takes what one system drew.
    pub(crate) fn take(&mut self, drawn: DrawBuffer) {
        self.dropped += drawn.dropped;
        for drawing in drawn.items {
            if is_patch(&drawing) {
                self.patches += 1;
            } else if self.items.len() - self.patches >= DRAWINGS {
                self.dropped += 1;
                continue;
            }
            self.items.push(drawing);
        }
        if self.patches > PATCHES + PATCH_SLACK {
            let mut old = self.patches - PATCHES;
            self.items.retain(|d| {
                let go = old > 0 && is_patch(d);
                old -= usize::from(go);
                !go
            });
            self.patches = PATCHES;
        }
    }
}

impl Drawings {
    /// In the order drawn.
    pub fn items(&self) -> &[Drawing] {
        &self.items
    }

    /// How many were not kept in the last tick because there was no room.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

impl Resource for Drawings {
    const NAME: &'static str = "Drawings";

    fn hash(&self, _: &mut Hasher64) {}

    fn start_tick(&mut self) {
        self.dropped = 0;
        self.items.retain_mut(|d| {
            d.ticks -= 1;
            d.ticks > 0
        });
        self.patches = self.items.iter().filter(|d| is_patch(d)).count();
    }
}

/// Draws what one view shows, from the World as it is. It must change nothing.
pub type View = fn(&mut World, &mut Vec<Drawing>) -> Result<()>;

/// The views a World offers, such as `collision`, by name. Plugins add theirs.
#[derive(Clone, Default)]
struct Views(BTreeMap<&'static str, View>);

impl Resource for Views {
    const NAME: &'static str = "Views";

    fn hash(&self, _: &mut Hasher64) {}
}

/// Draws lines and words into pictures, to show what a system is thinking. A drawing is seen
/// after the tick it was made in, until the next one has run, or for longer with
/// [`lasting`](Draw::lasting).
///
/// ```
/// use valkyrie_ecs::{Draw, Schedule, World};
///
/// fn aim(mut draw: Draw) {
///     draw.lasting(60).line([0.0; 3], [0.0, 0.0, -5.0], [1.0, 0.0, 0.0]);
/// }
///
/// let mut world = World::new(0);
/// let mut schedule = Schedule::new();
/// schedule.add("aim", aim);
/// schedule.run(&mut world)?;
/// assert_eq!(world.drawings().items().len(), 1);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Draw<'w> {
    buffer: &'w mut DrawBuffer,
    ticks: u32,
}

impl<'w> Draw<'w> {
    pub(crate) fn new(buffer: &'w mut DrawBuffer) -> Self {
        Draw { buffer, ticks: 1 }
    }

    /// The same, for drawings that stay for this many ticks.
    pub fn lasting(&mut self, ticks: u32) -> Draw<'_> {
        Draw { buffer: self.buffer, ticks }
    }

    /// Draws any mark, in red, green and blue of 0 to 1.
    pub fn mark(&mut self, mark: Mark, colour: [f32; 3]) {
        self.buffer.push(Drawing { mark, colour, ticks: self.ticks });
    }

    /// A straight line between two places, in m.
    pub fn line(&mut self, from: [f64; 3], to: [f64; 3], colour: [f32; 3]) {
        self.mark(Mark::Line { from, to }, colour);
    }

    /// The edges of a box: its middle in m, half its size in m and its turn as a quaternion.
    pub fn cuboid(&mut self, centre: [f64; 3], half: [f32; 3], turn: [f32; 4], colour: [f32; 3]) {
        self.mark(Mark::Box { centre, half, turn }, colour);
    }

    /// A ball of this radius in m.
    pub fn sphere(&mut self, centre: [f64; 3], radius: f32, colour: [f32; 3]) {
        self.mark(Mark::Sphere { centre, radius }, colour);
    }

    /// Words standing at a place.
    pub fn text(&mut self, at: [f64; 3], text: impl Into<String>, colour: [f32; 3]) {
        self.mark(Mark::Text { at, text: text.into() }, colour);
    }
}

impl SystemParam for Draw<'_> {
    type Item<'w> = Draw<'w>;

    fn setup(setup: &mut Setup<'_>) -> Result<()> {
        setup.take_draw()
    }

    fn take<'w>(given: &mut crate::system::Given<'w>) -> Self::Item<'w> {
        Draw::new(given.draw())
    }
}

impl World {
    /// What is drawn over the World just now.
    pub fn drawings(&self) -> &Drawings {
        static EMPTY: std::sync::LazyLock<Drawings> = std::sync::LazyLock::new(Drawings::default);
        self.resource::<Drawings>().unwrap_or(&EMPTY)
    }

    /// Offers a view under a name, replacing one of the same name.
    ///
    /// ```
    /// use valkyrie_core::{Drawing, Mark};
    ///
    /// fn origin(_: &mut valkyrie_ecs::World, out: &mut Vec<Drawing>) -> valkyrie_core::Result<()> {
    ///     let mark = Mark::Sphere { centre: [0.0; 3], radius: 0.1 };
    ///     out.push(Drawing { mark, colour: [1.0; 3], ticks: 1 });
    ///     Ok(())
    /// }
    ///
    /// let mut world = valkyrie_ecs::World::new(0);
    /// world.add_view("origin", origin);
    /// let mut seen = Vec::new();
    /// world.view("origin", &mut seen)?;
    /// assert_eq!((world.view_names(), seen.len()), (vec!["origin"], 1));
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn add_view(&mut self, name: &'static str, view: View) {
        if self.resource::<Views>().is_none() {
            self.insert_resource(Views::default());
        }
        self.resource_mut::<Views>().expect("inserted above").0.insert(name, view);
    }

    /// The names of the views, in order.
    pub fn view_names(&self) -> Vec<&'static str> {
        self.resource::<Views>().map_or_else(Vec::new, |v| v.0.keys().copied().collect())
    }

    /// Appends what a view shows.
    pub fn view(&mut self, name: &str, out: &mut Vec<Drawing>) -> Result<()> {
        let Some(view) = self.resource::<Views>().and_then(|v| v.0.get(name).copied()) else {
            let known = self.view_names().join(", ");
            let fix =
                if known.is_empty() { "this game has no views".to_string() } else { format!("use one of: {known}") };
            return Err(Error::new("ecs.no_such_view", format!("there is no view `{name}`"), fix));
        };
        view(self, out)
    }

    /// Draws from outside a system.
    ///
    /// ```
    /// use valkyrie_core::{Drawing, Mark};
    ///
    /// let mut world = valkyrie_ecs::World::new(0);
    /// let mark = Mark::Sphere { centre: [0.0; 3], radius: 1.0 };
    /// world.draw(Drawing { mark, colour: [1.0; 3], ticks: 1 });
    /// assert_eq!(world.drawings().items().len(), 1);
    /// ```
    pub fn draw(&mut self, drawing: Drawing) {
        let mut one = DrawBuffer::default();
        one.push(drawing);
        self.take_drawings(one);
    }

    pub(crate) fn take_drawings(&mut self, drawn: DrawBuffer) {
        if drawn.items.is_empty() && drawn.dropped == 0 {
            return;
        }
        if self.resource::<Drawings>().is_none() {
            self.insert_resource(Drawings::default());
        }
        self.resource_mut::<Drawings>().expect("inserted above").take(drawn);
    }
}
