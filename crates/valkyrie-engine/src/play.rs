//! Running a game in a window: what it needs, how to ask for it and the free camera. The
//! window itself is in `window.rs`, which only exists on Windows.

use crate::devices::key_code;
use crate::{Binding, Engine, Input, Look, snapshot};
use std::collections::BTreeSet;
use std::time::Duration;
use valkyrie_core::Result;
use valkyrie_core::{Vec2, Vec3};
use valkyrie_render::{Camera, Snapshot};

/// What a window runs: the engine itself, or a session that also records what was pressed.
///
/// ```
/// use valkyrie_engine::{Empty, Engine, Playable, Settings};
///
/// let mut engine = Engine::start(Settings::default(), std::sync::Arc::new(Empty))?;
/// assert_eq!((engine.rate(), engine.bindings().len()), (60, 0));
/// Playable::tick(&mut engine)?;
/// assert_eq!(Playable::snapshot(&mut engine)?.tick, 1);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub trait Playable {
    /// Ticks in a second.
    fn rate(&self) -> u32;
    /// The game's controls.
    fn bindings(&self) -> Vec<Binding>;
    /// Holds an action at `value`, -1 to 1, from the next tick on.
    fn press(&mut self, action: &str, value: f32) -> Result<()>;
    /// Runs one tick.
    fn tick(&mut self) -> Result<()>;
    /// What there is to draw now.
    fn snapshot(&mut self) -> Result<Snapshot>;
}

impl Playable for Engine {
    fn rate(&self) -> u32 {
        self.world().clock().rate()
    }

    fn bindings(&self) -> Vec<Binding> {
        self.world().resource::<Input>().map(|i| i.bindings().to_vec()).unwrap_or_default()
    }

    fn press(&mut self, action: &str, value: f32) -> Result<()> {
        match self.world_mut().resource_mut::<Input>() {
            Some(input) => input.set(action, value),
            None => Ok(()),
        }
    }

    fn tick(&mut self) -> Result<()> {
        Engine::tick(self)
    }

    fn snapshot(&mut self) -> Result<Snapshot> {
        snapshot(self.world_mut())
    }
}

/// How to run a game in a window.
///
/// ```
/// let play = valkyrie_engine::Play::default();
/// assert_eq!((play.size, play.wait_for_screen, play.hidden), ([1280, 720], true, false));
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct Play {
    /// The window's title.
    pub title: String,
    /// Width and height of the picture in the screen's pixels, 1 to 8192.
    pub size: [u32; 2],
    /// Start covering the whole monitor. F11 or Alt+Enter changes it while running.
    pub full_screen: bool,
    /// Show a new picture only when the screen refreshes. Off, the picture may tear; it is for
    /// measuring.
    pub wait_for_screen: bool,
    /// What to show.
    pub look: Look,
    /// Never show the window, for checks.
    pub hidden: bool,
    /// Stop after this many ticks. None: run until the window is closed.
    pub ticks: Option<u64>,
}

impl Default for Play {
    fn default() -> Self {
        Play {
            title: "Valkyrie".into(),
            size: [1280, 720],
            full_screen: false,
            wait_for_screen: true,
            look: Look::Lit,
            hidden: false,
            ticks: None,
        }
    }
}

/// What happened while a window ran.
///
/// ```
/// assert_eq!(valkyrie_engine::Played::default().ticks, 0);
/// ```
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Played {
    /// Ticks run.
    pub ticks: u64,
    /// Pictures shown.
    pub frames: u64,
    /// The longest time from one picture to the next.
    pub slowest_frame: Duration,
    /// Time given up because the ticks could not keep up, as while the window was dragged.
    pub dropped: Duration,
}

/// The free camera: flies where the player likes and changes nothing in the World.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fly {
    pub camera: Camera,
    /// Radians: 0 looks north, positive turns east.
    yaw: f32,
    /// Radians, positive up.
    pitch: f32,
}

/// Metres a second, and four times that with Shift.
const FLY: f32 = 8.0;
/// Radians for each pixel the mouse moves.
const TURN: f32 = 0.003;

impl Fly {
    /// Starts where the game's camera was.
    pub(crate) fn from(camera: Camera) -> Fly {
        let forward = camera.forward.normalize_or(Vec3::NEG_Z);
        let pitch = forward.y.clamp(-1.0, 1.0).asin();
        Fly { camera, yaw: forward.x.atan2(-forward.z), pitch }
    }

    /// Moves by the keys held for `seconds`, and turns by the mouse's way in pixels.
    pub(crate) fn update(&mut self, keys: &BTreeSet<u16>, mouse: Vec2, seconds: f32) {
        let held = |name: &str| f32::from(u8::from(key_code(name).is_some_and(|k| keys.contains(&k))));
        self.yaw += mouse.x * TURN;
        // Stops short of straight up and down, where left and right are not defined.
        self.pitch = (self.pitch - mouse.y * TURN).clamp(-1.55, 1.55);
        let (sin, cos) = self.yaw.sin_cos();
        let (up, level) = self.pitch.sin_cos();
        let forward = Vec3::new(sin * level, up, -cos * level);
        let right = Vec3::new(cos, 0.0, sin);
        let way =
            forward * (held("W") - held("S")) + right * (held("D") - held("A")) + Vec3::Y * (held("E") - held("Q"));
        let step = way.normalize_or_zero() * FLY * (1.0 + 3.0 * held("Shift")) * seconds;
        for (at, along) in self.camera.position.iter_mut().zip(step.to_array()) {
            *at += f64::from(along);
        }
        self.camera.forward = forward;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_free_camera_flies_where_it_looks() {
        let start = Camera::looking_at([0.0, 2.0, 0.0], [10.0, 2.0, 0.0], 60.0);
        let mut fly = Fly::from(start);
        fly.update(&BTreeSet::new(), Vec2::ZERO, 1.0);
        assert!(fly.camera.forward.abs_diff_eq(start.forward, 1e-5), "starts where it was looking");
        assert_eq!(fly.camera.position, start.position);

        let keys = |names: &[&str]| names.iter().map(|n| key_code(n).unwrap()).collect::<BTreeSet<u16>>();
        fly.update(&keys(&["W"]), Vec2::ZERO, 0.5);
        assert!((fly.camera.position[0] - 4.0).abs() < 1e-4, "{:?}", fly.camera.position);
        fly.update(&keys(&["D", "Shift"]), Vec2::ZERO, 0.25);
        // Looking east, right is south, which is +z.
        assert!((fly.camera.position[2] - 8.0).abs() < 1e-4, "{:?}", fly.camera.position);
        fly.update(&keys(&["E"]), Vec2::ZERO, 1.0);
        assert!((fly.camera.position[1] - 10.0).abs() < 1e-4);

        // The mouse to the right turns towards the south; down looks down, but never past.
        fly.update(&BTreeSet::new(), Vec2::new(100.0, 0.0), 0.0);
        assert!(fly.camera.forward.z > 0.2);
        fly.update(&BTreeSet::new(), Vec2::new(0.0, 1.0e6), 0.0);
        assert!(fly.camera.forward.y < -0.99 && fly.camera.forward.y > -1.0);
    }
}
