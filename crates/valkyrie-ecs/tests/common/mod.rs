//! Components the tests share.

use valkyrie_ecs::{Component, List, StableId, Text};

/// Where it is.
#[derive(Component, Clone, Copy, Default, Debug, PartialEq)]
pub struct Position {
    /// Metres from the centre.
    #[field(units = "m")]
    pub at: [f32; 3],
}

/// How fast it goes.
#[derive(Component, Clone, Copy, Default, Debug, PartialEq)]
pub struct Velocity {
    /// Metres per second.
    #[field(units = "m/s", min = -100.0, max = 100.0)]
    pub by: [f32; 3],
}

/// How hurt it is.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Health {
    /// Points left.
    #[field(units = "points", min = 0.0, max = 1000.0)]
    pub points: i32,
}

impl Default for Health {
    fn default() -> Self {
        Health { points: 100 }
    }
}

/// It is on fire.
#[derive(Component, Clone, Copy, Default, Debug, PartialEq)]
pub struct Burning;

/// What it is called and where it has been.
#[derive(Component, Clone, Copy, Default, Debug, PartialEq)]
#[component(name = "Label", version = 2)]
pub struct Label {
    /// Its name.
    pub name: Text,
    /// Numbers that belong to it.
    #[field(units = "1")]
    pub notes: List<u32>,
    /// Another entity, or none.
    pub friend: StableId,
    /// True when it may be seen.
    pub seen: bool,
}
