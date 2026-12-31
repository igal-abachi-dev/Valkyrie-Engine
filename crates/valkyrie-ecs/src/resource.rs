//! Single values that belong to the World, and events.

use crate::store::Stores;
use std::any::Any;
use valkyrie_core::Hasher64;

/// A value of which the World holds one, such as gravity or a score. It is copied by snapshots
/// and counted in the state hash.
///
/// ```
/// use valkyrie_core::Hasher64;
/// use valkyrie_ecs::{Resource, World};
///
/// #[derive(Clone)]
/// struct Score(u32);
///
/// impl Resource for Score {
///     const NAME: &'static str = "Score";
///     fn hash(&self, hasher: &mut Hasher64) {
///         hasher.write_u64(u64::from(self.0));
///     }
/// }
///
/// let mut world = World::new(1);
/// world.insert_resource(Score(3));
/// assert_eq!(world.resource::<Score>().unwrap().0, 3);
/// ```
pub trait Resource: Clone + Send + Sync + 'static {
    /// The name in errors and difference reports.
    const NAME: &'static str;

    /// Adds everything that affects the simulation to the state hash. A value that only
    /// affects what is shown adds nothing. Never walk a `HashMap` here.
    fn hash(&self, hasher: &mut Hasher64);

    /// Drops what this value holds that can be built again from the World, such as a physics
    /// scene, and says whether there was anything. A copy of the World does not carry such a
    /// cache over, so cloning the value must leave it out too.
    fn drop_cache(&mut self) -> bool {
        false
    }

    /// Called when a tick starts. Only [`Events`] need it.
    #[doc(hidden)]
    fn start_tick(&mut self) {}

    /// True for [`Events`], which hold nothing from one tick to the next.
    #[doc(hidden)]
    fn lasts_one_tick(&self) -> bool {
        false
    }
}

impl Resource for Stores {
    const NAME: &'static str = "Stores";

    // What the stores hold is hashed through the components that point to it.
    fn hash(&self, _: &mut Hasher64) {}
}

/// What one kind of event holds during one tick, in the order it was sent.
///
/// Register it with `world.insert_resource(Events::<Hit>::default())`. Writers are systems, so
/// their order is the schedule's order. Events are cleared when the next tick starts and are
/// not part of the state hash.
#[derive(Clone)]
pub struct Events<E> {
    events: Vec<E>,
}

impl<E> Default for Events<E> {
    fn default() -> Self {
        Events { events: Vec::new() }
    }
}

impl<E> Events<E> {
    /// Adds an event at the end.
    pub fn send(&mut self, event: E) {
        self.events.push(event);
    }

    /// The events of this tick, oldest first.
    pub fn read(&self) -> &[E] {
        &self.events
    }
}

impl<E: Clone + Send + Sync + 'static> Resource for Events<E> {
    const NAME: &'static str = "Events";

    fn hash(&self, _: &mut Hasher64) {}

    fn start_tick(&mut self) {
        self.events.clear();
    }

    fn lasts_one_tick(&self) -> bool {
        true
    }
}

/// A resource behind a common interface.
pub(crate) trait AnyResource: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn boxed_clone(&self) -> Box<dyn AnyResource>;
    fn name(&self) -> &'static str;
    fn hash_into(&self, hasher: &mut Hasher64);
    fn start_tick(&mut self);
    fn lasts_one_tick(&self) -> bool;
    fn drop_cache(&mut self) -> bool;
}

impl<R: Resource> AnyResource for R {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn boxed_clone(&self) -> Box<dyn AnyResource> {
        Box::new(self.clone())
    }

    fn name(&self) -> &'static str {
        R::NAME
    }

    fn hash_into(&self, hasher: &mut Hasher64) {
        self.hash(hasher);
    }

    fn start_tick(&mut self) {
        Resource::start_tick(self);
    }

    fn lasts_one_tick(&self) -> bool {
        Resource::lasts_one_tick(self)
    }

    fn drop_cache(&mut self) -> bool {
        Resource::drop_cache(self)
    }
}

impl Clone for Box<dyn AnyResource> {
    fn clone(&self) -> Self {
        (**self).boxed_clone()
    }
}
