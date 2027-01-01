//! How a game asks for an asset. Signatures only: M7-06 builds what does it.

use crate::{AssetId, Header};
use valkyrie_core::{Error, Result};

/// How soon an asset is wanted. Of two requests the more urgent is read first; of two as urgent,
/// the earlier.
///
/// ```
/// use valkyrie_asset::Urgency;
///
/// assert!(Urgency::Seen > Urgency::Coming);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Urgency {
    /// It will likely be needed: what lies ahead of the eye.
    Coming,
    /// It is in view now.
    Seen,
}

/// How far along an asset is. It may differ from run to run, so only what is for show may look.
///
/// | State | A mesh shows | A texture shows |
/// |---|---|---|
/// | `Waiting` | a grey box of its bounds | flat grey |
/// | `Rough` | its coarsest level | its smallest sizes |
/// | `Ready` | itself | itself |
/// | `Refused` | a magenta box of its bounds | magenta |
///
/// ```
/// use valkyrie_asset::AssetState;
///
/// assert_ne!(AssetState::Waiting, AssetState::Ready);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AssetState {
    /// No asset has this ID.
    Unknown,
    /// Known, and nothing of it has arrived.
    Waiting,
    /// Its coarsest level is in place.
    Rough,
    /// As much of it as was wanted is in place.
    Ready,
    /// It could not be read; [`Assets::refused`] says why.
    Refused,
}

/// The assets of a game. The heads of all of them are read when the game starts, so that what an
/// asset is, what it needs and how large it is are known before any of it has arrived.
///
/// ```no_run
/// use valkyrie_asset::{AssetId, AssetState, Assets, Urgency};
///
/// fn show(assets: &mut dyn Assets, car: AssetId) -> bool {
///     assets.want(car, Urgency::Seen);
///     matches!(assets.state(car), AssetState::Rough | AssetState::Ready)
/// }
/// ```
pub trait Assets {
    /// What its head says.
    fn head(&self, id: AssetId) -> Option<&Header>;

    /// Asks for it and for all it needs. To be asked again in every frame it is wanted in: what
    /// is no longer asked for may be dropped when room runs short, and a request not yet started
    /// is withdrawn.
    fn want(&mut self, id: AssetId, urgency: Urgency);

    /// How far along it is.
    fn state(&self, id: AssetId) -> AssetState;

    /// Why it was refused.
    fn refused(&self, id: AssetId) -> Option<&Error>;

    /// For the simulation: returns once all of it, and all it needs, is in memory, and keeps it
    /// there. It waits if it must, so that what the simulation does never depends on the disk. The
    /// loading of chunks asks for their collision some ticks ahead, at a tick the journal records,
    /// so that this seldom waits.
    fn require(&mut self, id: AssetId) -> Result<()>;
}
