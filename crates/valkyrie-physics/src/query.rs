//! Questions to the physics world, many at once. Answers come in the order asked, whatever the
//! thread count; of two hits at the same distance the smaller entity ID wins.

use crate::ffi;
use crate::sync::{Cache, world_position};
use valkyrie_core::{StableId, Vec3, WorldPos};

/// A line to look or sweep along.
///
/// ```
/// use valkyrie_physics::Ray;
///
/// let down = Ray { direction: [0.0, -1.0, 0.0], distance: 10.0, ..Ray::default() };
/// assert_eq!(down.layers, u32::MAX);
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ray {
    /// Where it starts.
    pub from: WorldPos,
    /// Which way it goes; any length above 0.
    pub direction: [f32; 3],
    /// How far it goes, in metres.
    pub distance: f32,
    /// An entity to pass through, such as the one asking.
    pub ignore: StableId,
    /// One bit for each collision layer to hit: bit 3 is layer 3.
    pub layers: u32,
}

impl Default for Ray {
    fn default() -> Self {
        Ray {
            from: WorldPos::default(),
            direction: [0.0, -1.0, 0.0],
            distance: 100.0,
            ignore: StableId::default(),
            layers: u32::MAX,
        }
    }
}

/// What was met first. Triggers are never hit.
///
/// ```
/// use valkyrie_physics::Hit;
///
/// assert!(Hit::default().entity.is_none());
/// ```
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Hit {
    /// What was hit.
    pub entity: StableId,
    /// Where.
    pub position: WorldPos,
    /// A unit vector out of its surface.
    pub normal: [f32; 3],
    /// How far along the ray, in metres. 0 when it started inside.
    pub distance: f32,
}

/// A shape to sweep or to test for overlap. It is not turned; capsules stand upright.
///
/// ```
/// use valkyrie_physics::Probe;
///
/// let ball = Probe::Sphere { radius: 0.2 };
/// assert_ne!(ball, Probe::Box { half: [1.0; 3] });
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Probe {
    /// A ball.
    Sphere {
        /// In metres.
        radius: f32,
    },
    /// A box.
    Box {
        /// Half the width, height and depth, in metres.
        half: [f32; 3],
    },
    /// An upright capsule.
    Capsule {
        /// In metres.
        radius: f32,
        /// Half the length of the cylinder, in metres.
        half_height: f32,
    },
}

impl Probe {
    fn ffi(self) -> Option<ffi::Probe> {
        let mut out = ffi::Probe { kind: ffi::BOX, half: [0.0; 3], radius: 0.0, half_height: 0.0 };
        let good = |x: f32| x.is_finite() && x > 0.0;
        match self {
            Probe::Sphere { radius } if good(radius) => (out.kind, out.radius) = (ffi::SPHERE, radius),
            Probe::Box { half } if half.iter().all(|&x| good(x)) => out.half = half,
            Probe::Capsule { radius, half_height } if good(radius) && good(half_height) => {
                (out.kind, out.radius, out.half_height) = (ffi::CAPSULE, radius, half_height);
            }
            _ => return None,
        }
        Some(out)
    }
}

/// One cast of every ray over every area, keeping the closest.
fn cast(cache: &mut Cache, probe: Option<&ffi::Probe>, rays: &[Ray], also: StableId) -> Vec<Option<Hit>> {
    let mut found: Vec<Option<Hit>> = vec![None; rays.len()];
    for area in cache.areas.values_mut() {
        let local: Vec<ffi::Ray> = rays
            .iter()
            .map(|ray| {
                let usable = ray.distance.is_finite()
                    && ray.distance >= 0.0
                    && ray.direction.iter().all(|x| x.is_finite())
                    && ray.direction != [0.0; 3];
                ffi::Ray {
                    from: ray.from.to_local(area.origin),
                    direction: Vec3::from(ray.direction).normalize_or(Vec3::new(0.0, -1.0, 0.0)).to_array(),
                    distance: if usable { ray.distance } else { 0.0 },
                    ignore: ray.ignore.get(),
                    also: also.get(),
                    layers: if usable { ray.layers } else { 0 },
                }
            })
            .collect();
        let hits = match probe {
            Some(probe) => area.scene.sweeps(probe, &local),
            None => area.scene.raycasts(&local),
        };
        for (best, hit) in found.iter_mut().zip(hits) {
            if hit.key == 0 {
                continue;
            }
            let at = world_position(area.origin, hit.position);
            let hit = Hit {
                entity: StableId::new(hit.key),
                position: WorldPos::new(at[0], at[1], at[2]),
                normal: hit.normal,
                distance: hit.distance,
            };
            if best.is_none_or(|b| (hit.distance, hit.entity) < (b.distance, b.entity)) {
                *best = Some(hit);
            }
        }
    }
    found
}

pub(crate) fn raycasts(cache: &mut Cache, rays: &[Ray]) -> Vec<Option<Hit>> {
    cast(cache, None, rays, StableId::default())
}

pub(crate) fn sweeps(cache: &mut Cache, probe: Probe, rays: &[Ray]) -> Vec<Option<Hit>> {
    match probe.ffi() {
        Some(probe) => cast(cache, Some(&probe), rays, StableId::default()),
        None => vec![None; rays.len()],
    }
}

/// A sweep that passes through `also` as well as what the ray ignores, as between two fighters.
pub(crate) fn sweep_past(cache: &mut Cache, probe: Probe, ray: Ray, also: StableId) -> Option<Hit> {
    probe.ffi().and_then(|probe| cast(cache, Some(&probe), &[ray], also)[0])
}

pub(crate) fn overlaps(cache: &mut Cache, probe: Probe, at: &[WorldPos], layers: u32) -> Vec<Vec<StableId>> {
    let mut found = vec![Vec::new(); at.len()];
    let Some(probe) = probe.ffi() else { return found };
    for area in cache.areas.values_mut() {
        for (list, at) in found.iter_mut().zip(at) {
            let keys = area.scene.overlap(&probe, at.to_local(area.origin), 0, layers);
            list.extend(keys.into_iter().map(StableId::new));
        }
    }
    found.iter_mut().for_each(|list| list.sort_unstable());
    found
}
