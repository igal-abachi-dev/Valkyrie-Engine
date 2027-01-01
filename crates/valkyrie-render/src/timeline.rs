//! What drawing needs of each finished tick, and which of them to show when. Drawing runs
//! beside the simulation and at its own pace: each picture is a blend of two finished ticks, a
//! little in the past, so that there is always a later one to move towards.
//!
//! Time is passed in and never read here.

use crate::{Camera, Decal, Instance, Shape, Shapes};
use crate::{FogVolume, Grade, Lamp, Lens, Material, Sky, Sun};
use crate::{Line, Note};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;
use valkyrie_core::{Quat, Vec3};

/// One thing to draw, as a finished tick left it.
///
/// ```
/// use valkyrie_render::Thing;
///
/// assert_eq!(Thing::default().scale, valkyrie_core::Vec3::ONE);
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Thing {
    /// Tells it apart from the others and from tick to tick, such as its `StableId`.
    pub id: u64,
    /// What it looks like.
    pub shape: Shape,
    /// Where, in m.
    pub position: [f64; 3],
    /// How it is turned.
    pub rotation: Quat,
    /// Its size along its own axes, in m.
    pub scale: Vec3,
    /// Red, green and blue, each 0 to 1. It multiplies the material's colour.
    pub colour: [f32; 3],
    /// What it is made of.
    pub material: Material,
}

impl Default for Thing {
    fn default() -> Thing {
        Thing {
            id: 0,
            shape: Shape::Box,
            position: [0.0; 3],
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            colour: [0.8; 3],
            material: Material::default(),
        }
    }
}

/// Everything drawing needs of one finished tick.
///
/// ```
/// let empty = valkyrie_render::Snapshot::default();
/// assert!(empty.things.is_empty() && empty.camera.is_none());
/// ```
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Snapshot {
    /// The tick that will run next.
    pub tick: u64,
    /// The game's eye, if it has one.
    pub camera: Option<Camera>,
    /// Which eye that is, such as its entity's ID. When it changes from one snapshot to the
    /// next, the view is cut to the new one and not moved there.
    pub eye: u64,
    /// In the order of their IDs, each ID once.
    pub things: Vec<Thing>,
    /// Lines drawn into the picture, which stand for nothing.
    pub lines: Vec<Line>,
    /// Words drawn into the picture.
    pub notes: Vec<Note>,
    /// The sun.
    pub sun: Sun,
    /// The lamps, wherever they are.
    pub lamps: Vec<Lamp>,
    /// Pictures laid onto surfaces; of those that overlap, a later one lies on top.
    pub decals: Vec<Decal>,
    /// Banks of fog, wherever they are.
    pub fog_volumes: Vec<FogVolume>,
    /// The sky, the air and the time they move by.
    pub sky: Sky,
    /// What the eye does to the light.
    pub lens: Lens,
    /// The colour and feel the picture is given.
    pub grade: Grade,
}

/// What to draw in one picture.
///
/// ```
/// assert!(valkyrie_render::Picture::default().instances.is_empty());
/// ```
#[derive(Clone, Default, Debug)]
pub struct Picture {
    /// The game's eye, if it has one.
    pub camera: Option<Camera>,
    /// What to hand to the visibility buffer.
    pub instances: Vec<Instance>,
    /// The ID of each instance, at the same place.
    pub ids: Vec<u64>,
    /// The colour of each instance, at the same place.
    pub colours: Vec<[f32; 3]>,
    /// Lines to draw over the instances.
    pub lines: Vec<Line>,
    /// Words to draw.
    pub notes: Vec<Note>,
    /// The sun.
    pub sun: Sun,
    /// The lamps, wherever they are.
    pub lamps: Vec<Lamp>,
    /// Pictures laid onto surfaces; of those that overlap, a later one lies on top.
    pub decals: Vec<Decal>,
    /// Banks of fog, wherever they are.
    pub fog_volumes: Vec<FogVolume>,
    /// The sky, the air and the time they move by.
    pub sky: Sky,
    /// What the eye does to the light.
    pub lens: Lens,
    /// The colour and feel the picture is given.
    pub grade: Grade,
}

/// Blends two ticks into a picture and remembers where each thing was drawn, so that motion is
/// that of one picture to the next.
///
/// ```no_run
/// use valkyrie_render::{Blender, Shapes, Snapshot};
///
/// # fn show(shapes: Shapes, older: &Snapshot, newer: &Snapshot) {
/// let mut blender = Blender::default();
/// let halfway = blender.picture(&shapes, older, newer, 0.5);
/// # }
/// ```
#[derive(Default)]
pub struct Blender {
    drawn: BTreeMap<u64, ([f64; 3], Quat)>,
}

impl Blender {
    /// The picture `alpha` of the way from `older` (0) to `newer` (1). What is in `newer` is
    /// drawn; what is new there stands where it is.
    ///
    /// ```no_run
    /// # fn show(b: &mut valkyrie_render::Blender, shapes: valkyrie_render::Shapes, a: &valkyrie_render::Snapshot) {
    /// let still = b.picture(&shapes, a, a, 1.0);
    /// # }
    /// ```
    pub fn picture(&mut self, shapes: &Shapes, older: &Snapshot, newer: &Snapshot, alpha: f32) -> Picture {
        let alpha = alpha.clamp(0.0, 1.0);
        let between = |a: [f64; 3], b: [f64; 3]| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * f64::from(alpha));
        let mut picture = Picture {
            camera: newer.camera.map(|to| match older.camera.filter(|_| older.eye == newer.eye) {
                Some(from) => Camera {
                    position: between(from.position, to.position),
                    forward: from.forward.lerp(to.forward, alpha).normalize_or(to.forward),
                    fov_degrees: from.fov_degrees + (to.fov_degrees - from.fov_degrees) * alpha,
                    near: to.near,
                },
                None => to,
            }),
            ..Picture::default()
        };
        let mut drawn = BTreeMap::new();
        // Both lists are in the order of the IDs: one walk through each finds the pairs.
        let mut old = older.things.iter().peekable();
        for to in &newer.things {
            while old.next_if(|o| o.id < to.id).is_some() {}
            let from = old.next_if(|o| o.id == to.id).unwrap_or(to);
            let position = between(from.position, to.position);
            let rotation = from.rotation.lerp(to.rotation, alpha);
            let (previous_position, previous_rotation) =
                self.drawn.get(&to.id).copied().unwrap_or((position, rotation));
            drawn.insert(to.id, (position, rotation));
            picture.instances.push(Instance {
                mesh: shapes.mesh(to.shape),
                coarse: None,
                position,
                rotation,
                scale: from.scale.lerp(to.scale, alpha),
                previous_position,
                previous_rotation,
                material: Material {
                    colour: [0, 1, 2].map(|i| (to.colour[i] * to.material.colour[i]).clamp(0.0, 1.0)),
                    ..to.material
                },
                // The same thing keeps its variation for as long as it lives.
                variation: (to.id ^ (to.id >> 32)) as u32,
            });
            picture.ids.push(to.id);
            picture.colours.push(to.colour);
        }
        self.drawn = drawn;
        // What is drawn for finding faults is as the newer tick has it.
        picture.lines.clone_from(&newer.lines);
        picture.notes.clone_from(&newer.notes);
        picture.sun = newer.sun;
        picture.sky = newer.sky;
        picture.lens = newer.lens;
        picture.grade = newer.grade;
        picture.lamps.clone_from(&newer.lamps);
        picture.decals.clone_from(&newer.decals);
        picture.fog_volumes.clone_from(&newer.fog_volumes);
        picture
    }

    /// Forgets where things were drawn, as after a jump to another place or time.
    ///
    /// ```
    /// valkyrie_render::Blender::default().forget();
    /// ```
    pub fn forget(&mut self) {
        self.drawn.clear();
    }
}

/// Which two ticks to blend, and how far.
#[derive(Clone, Debug)]
pub struct Blend {
    /// The one before.
    pub older: Arc<Snapshot>,
    /// The one after.
    pub newer: Arc<Snapshot>,
    /// From 0, at the older, to 1, at the newer.
    pub alpha: f32,
    /// The moment of simulated time shown, on the same scale as the `due` times given.
    pub shown: Duration,
}

/// Ticks kept: enough to cover a delay of several.
const KEPT: usize = 16;
/// Ticks whose cost decides how far behind to draw.
const COSTS: usize = 120;

/// The last few finished ticks and when they were due.
///
/// ```
/// use std::sync::Arc;
/// use std::time::Duration;
/// use valkyrie_render::{Snapshot, Timeline};
///
/// let step = Duration::from_millis(10);
/// let mut timeline = Timeline::new(step);
/// for tick in 1..=3 {
///     let due = step * tick;
///     timeline.push(Arc::new(Snapshot::default()), due, due + Duration::from_millis(2));
/// }
/// // Drawn a tick and the 2 ms it takes behind: at 35 ms, the state of 23 ms.
/// let blend = timeline.at(Duration::from_millis(35)).unwrap();
/// assert_eq!(blend.shown, Duration::from_millis(23));
/// assert!((blend.alpha - 0.3).abs() < 1e-6);
/// ```
pub struct Timeline {
    step: Duration,
    kept: VecDeque<(Duration, Arc<Snapshot>)>,
    costs: VecDeque<Duration>,
    /// Behind by this much now; moves towards what the costs ask for.
    delay: Option<Duration>,
    shown: Duration,
    asked: Duration,
}

impl Timeline {
    /// For ticks `step` apart.
    ///
    /// ```
    /// let timeline = valkyrie_render::Timeline::new(std::time::Duration::from_nanos(16_666_667));
    /// ```
    pub fn new(step: Duration) -> Timeline {
        Timeline {
            step: step.max(Duration::from_micros(1)),
            kept: VecDeque::new(),
            costs: VecDeque::new(),
            delay: None,
            shown: Duration::ZERO,
            asked: Duration::ZERO,
        }
    }

    /// Takes in a finished tick: when it was due and when it was done. `due` grows from tick
    /// to tick.
    ///
    /// ```no_run
    /// # fn done(t: &mut valkyrie_render::Timeline, s: std::sync::Arc<valkyrie_render::Snapshot>, due: std::time::Duration, now: std::time::Duration) {
    /// t.push(s, due, now);
    /// # }
    /// ```
    pub fn push(&mut self, snapshot: Arc<Snapshot>, due: Duration, done: Duration) {
        if self.kept.back().is_some_and(|(last, _)| due <= *last) {
            // The clock was set anew, as after a pause: what is kept has nothing to do with it.
            self.clear();
        }
        self.kept.push_back((due, snapshot));
        self.costs.push_back(done.saturating_sub(due));
        while self.kept.len() > KEPT {
            self.kept.pop_front();
        }
        while self.costs.len() > COSTS {
            self.costs.pop_front();
        }
    }

    /// Forgets every tick, as after loading another state.
    ///
    /// ```
    /// valkyrie_render::Timeline::new(std::time::Duration::from_millis(10)).clear();
    /// ```
    pub fn clear(&mut self) {
        self.kept.clear();
        self.costs.clear();
        self.delay = None;
        self.shown = Duration::ZERO;
    }

    /// How far behind the simulation a picture is: one tick, and as long as the slowest of the
    /// last 120 took to be done, at most four ticks in all.
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// let step = Duration::from_millis(10);
    /// assert_eq!(valkyrie_render::Timeline::new(step).delay(), step);
    /// ```
    pub fn delay(&self) -> Duration {
        self.delay.unwrap_or(self.wanted())
    }

    fn wanted(&self) -> Duration {
        let slowest = self.costs.iter().copied().max().unwrap_or_default();
        (self.step + slowest).min(self.step * 4)
    }

    /// What to draw at `now`. `None` until a tick is in. Never goes back in time, never more
    /// than a tenth faster than real time, and never beyond the newest tick: when the
    /// simulation is late, the picture stands still.
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// let mut timeline = valkyrie_render::Timeline::new(Duration::from_millis(10));
    /// assert!(timeline.at(Duration::ZERO).is_none());
    /// ```
    pub fn at(&mut self, now: Duration) -> Option<Blend> {
        let newest = self.kept.back()?.0;
        let wanted = self.wanted();
        let passed = now.saturating_sub(self.asked);
        self.asked = now;
        // Falling further behind or catching up is spread out, so that motion does not jerk:
        // a tenth faster or slower than real time.
        let slack = passed / 10;
        let (delay, most) = match self.delay {
            None => (wanted, newest),
            // Catching up after a stall is at the same gentle speed, not in one leap.
            Some(delay) => (wanted.clamp(delay.saturating_sub(slack), delay + slack), self.shown + passed + slack),
        };
        self.delay = Some(delay);
        let most = most.min(newest);
        self.shown = now.saturating_sub(delay).clamp(self.shown.min(most), most);
        let after = self.kept.iter().position(|(due, _)| *due >= self.shown).unwrap_or(self.kept.len() - 1);
        let (newer_due, newer) = &self.kept[after];
        let (older_due, older) = &self.kept[after.saturating_sub(1)];
        let span = newer_due.saturating_sub(*older_due).as_secs_f32();
        let into = self.shown.saturating_sub(*older_due).as_secs_f32();
        let alpha = if span > 0.0 { (into / span).clamp(0.0, 1.0) } else { 1.0 };
        Some(Blend { older: older.clone(), newer: newer.clone(), alpha, shown: self.shown })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Meshes;

    const STEP: Duration = Duration::from_millis(10);
    const MS: Duration = Duration::from_millis(1);

    fn thing(id: u64, x: f64) -> Thing {
        Thing { id, position: [x, 0.0, 0.0], ..Thing::default() }
    }

    fn snapshot(tick: u64, things: Vec<Thing>) -> Arc<Snapshot> {
        Arc::new(Snapshot { tick, things, ..Snapshot::default() })
    }

    fn shapes() -> Shapes {
        Shapes::add_to(&mut Meshes::new()).unwrap()
    }

    #[test]
    fn a_picture_lies_between_its_ticks_and_moves_from_the_last_picture() {
        let shapes = shapes();
        let mut blender = Blender::default();
        let older = snapshot(1, vec![thing(1, 0.0), thing(2, 5.0), thing(4, 0.0)]);
        // 2 is gone and 3 is new.
        let newer = snapshot(2, vec![thing(1, 1.0), thing(3, 7.0), thing(4, 2.0)]);
        let first = blender.picture(&shapes, &older, &newer, 0.25);
        assert_eq!(first.ids, [1, 3, 4]);
        let x: Vec<f64> = first.instances.iter().map(|i| i.position[0]).collect();
        assert_eq!(x, [0.25, 7.0, 0.5]);
        // Nothing was drawn before: nothing moved.
        assert!(first.instances.iter().all(|i| i.previous_position == i.position));
        let second = blender.picture(&shapes, &older, &newer, 0.75);
        assert_eq!(second.instances[0].position[0], 0.75);
        assert_eq!(second.instances[0].previous_position[0], 0.25);
        blender.forget();
        let third = blender.picture(&shapes, &older, &newer, 1.0);
        assert_eq!(third.instances[0].previous_position, third.instances[0].position);
    }

    /// Draws every `frame` while ticks that take `cost` come in, and returns the time shown.
    fn run(frame: Duration, cost: impl Fn(u32) -> Duration, frames: u32) -> Vec<(Duration, Duration)> {
        let mut timeline = Timeline::new(STEP);
        let mut next = 1;
        let mut shown = Vec::new();
        for n in 1..=frames {
            let now = frame * n;
            while STEP * next + cost(next) <= now {
                timeline.push(snapshot(u64::from(next), Vec::new()), STEP * next, STEP * next + cost(next));
                next += 1;
            }
            if let Some(blend) = timeline.at(now) {
                assert!(blend.alpha >= 0.0 && blend.alpha <= 1.0);
                shown.push((now, blend.shown));
            }
        }
        shown
    }

    fn steps(shown: &[(Duration, Duration)]) -> Vec<f64> {
        shown.windows(2).map(|w| w[1].1.as_secs_f64() * 1000.0 - w[0].1.as_secs_f64() * 1000.0).collect()
    }

    #[test]
    fn ticks_run_before_their_picture_keep_it_one_step_behind() {
        // As a game that ticks and draws on one thread does it: every tick due is taken in as
        // done when it was due, and the picture is asked for right after.
        for frame in [4 * MS, 10 * MS, 27 * MS] {
            let mut timeline = Timeline::new(STEP);
            let mut next = 1;
            for n in 1..=200 {
                let now = frame * n;
                while STEP * next <= now {
                    timeline.push(snapshot(u64::from(next), Vec::new()), STEP * next, STEP * next);
                    next += 1;
                }
                if let Some(blend) = timeline.at(now).filter(|_| now >= STEP * 2) {
                    assert_eq!(now - blend.shown, STEP, "frames {frame:?} apart");
                }
            }
        }
    }

    #[test]
    fn a_change_of_eye_is_a_cut_and_not_a_move() {
        let shapes = shapes();
        let at = |x: f64, eye: u64| {
            let camera = Camera::looking_at([x, 1.0, 0.0], [x, 1.0, -5.0], 60.0);
            Snapshot { camera: Some(camera), eye, ..Snapshot::default() }
        };
        let mut blender = Blender::default();
        let moved = blender.picture(&shapes, &at(0.0, 1), &at(100.0, 1), 0.5);
        assert_eq!(moved.camera.expect("an eye").position[0], 50.0);
        let cut = blender.picture(&shapes, &at(0.0, 1), &at(100.0, 2), 0.5);
        assert_eq!(cut.camera.expect("an eye").position[0], 100.0);
    }

    #[test]
    fn steady_frames_show_steady_time_whatever_a_tick_costs() {
        // Ticks that take from 1 to 8 ms, drawn every 7 ms.
        let shown = run(7 * MS, |tick| MS * (1 + tick * 3 % 8), 600);
        // After the delay has settled, every frame moves on by the time of a frame.
        for step in &steps(&shown)[100..] {
            assert!((step - 7.0).abs() < 0.001, "{step}");
        }
        let (now, last) = *shown.last().unwrap();
        assert_eq!(now - last, STEP + 8 * MS, "a tick and the slowest");
    }

    #[test]
    fn a_late_simulation_holds_the_picture_and_never_turns_it_back() {
        // Ticks 100 to 110 take 60 ms.
        let shown = run(5 * MS, |tick| if (100..110).contains(&tick) { 60 * MS } else { MS }, 700);
        let moved = steps(&shown);
        assert!(moved.iter().all(|s| (0.0..=5.6).contains(s)), "never back, never a leap");
        assert!(moved.contains(&0.0), "it stood still while there was nothing to move towards");
        // Long after, the delay has come down again.
        let (now, last) = *shown.last().unwrap();
        assert!(now - last <= STEP + 2 * MS, "{:?}", now - last);
    }

    #[test]
    fn a_clock_set_anew_starts_over() {
        let mut timeline = Timeline::new(STEP);
        timeline.push(snapshot(1, Vec::new()), 100 * STEP, 100 * STEP);
        timeline.at(101 * STEP);
        timeline.push(snapshot(2, Vec::new()), STEP, STEP);
        assert_eq!(timeline.at(2 * STEP).unwrap().shown, STEP);
    }
}
