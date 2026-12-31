//! Characters: moved by their own rules before the step, against the scene as the last step
//! left it.

use crate::components::{Character, CharacterControl, CharacterMotion, CharacterState};
use crate::ffi;
use crate::sync::{Cache, Places, world_position};
use std::collections::{BTreeMap, BTreeSet};
use valkyrie_core::{Error, Result, StableId, Vec3, WorldPos};
use valkyrie_ecs::World;
use valkyrie_scene::Transform;

struct Tracked {
    handle: i32,
    area: StableId,
    make: ffi::Character,
    /// Where the World had it when PhysX last agreed.
    position: [f64; 3],
}

#[derive(Default)]
pub(crate) struct Characters(BTreeMap<StableId, Tracked>);

impl Characters {
    pub(crate) fn has(&self, id: StableId) -> bool {
        self.0.contains_key(&id)
    }

    fn remove(&mut self, id: StableId, cache_areas: &mut BTreeMap<StableId, crate::sync::Area>) {
        if let Some(one) = self.0.remove(&id)
            && let Some(area) = cache_areas.get_mut(&one.area)
        {
            area.scene.remove_character(one.handle);
        }
    }
}

pub(crate) struct Wanted {
    id: StableId,
    character: Character,
    control: CharacterControl,
    state: CharacterState,
    motion: CharacterMotion,
    position: [f64; 3],
}

/// Gives every character its controller, where the World has it, and takes away those of
/// characters that are gone. Returns the characters in ID order.
pub(crate) fn sync(world: &mut World, cache: &mut Cache, places: &Places) -> Result<Vec<Wanted>> {
    let mut wanted: Vec<Wanted> = Vec::new();
    world
        .query::<(
            StableId,
            &Transform,
            &Character,
            Option<&CharacterControl>,
            Option<&CharacterState>,
            Option<&CharacterMotion>,
        )>()?
        .for_each_page(|(ids, at, characters, controls, states, motions)| {
            wanted.extend((0..ids.len()).map(|row| Wanted {
                id: ids[row],
                character: characters[row],
                control: controls.as_ref().map_or_else(CharacterControl::default, |c| c[row]),
                state: states.as_ref().map_or_else(CharacterState::default, |s| s[row]),
                motion: motions.as_ref().map_or_else(CharacterMotion::default, |m| m[row]),
                position: at[row].position,
            }));
        });
    wanted.sort_by_key(|w| w.id);
    let present: BTreeSet<StableId> = wanted.iter().map(|w| w.id).collect();
    let gone: Vec<StableId> = cache.characters.0.keys().filter(|id| !present.contains(id)).copied().collect();
    for id in gone {
        cache.characters.remove(id, &mut cache.areas);
        cache.gone.insert(id);
    }

    for w in &wanted {
        let c = w.character;
        let numbers = [c.radius, c.half_height, c.step_height, c.slope_limit, c.gravity];
        let input = w.control.walk.iter().chain(&w.motion.velocity).chain([&w.control.jump, &w.state.rise]);
        if !numbers.iter().chain(&c.up).chain(input).all(|x| x.is_finite()) || !(c.radius > 0.0 && c.half_height > 0.0)
        {
            let fix = "set Character and CharacterControl to real numbers, with sizes above 0";
            return Err(Error::new("physics.bad_character", "the character cannot be moved", fix).with_entity(w.id));
        }
        let up = Vec3::from(c.up).normalize_or(Vec3::Y).to_array();
        let make = ffi::Character {
            radius: c.radius,
            half_height: c.half_height,
            step_height: c.step_height.max(0.0),
            slope_limit: c.slope_limit.clamp(0.0, 1.57),
            up,
            layer: 0,
            ignores: 0,
        };
        let key = places.area_of(w.position);
        if cache.characters.0.get(&w.id).is_some_and(|t| t.make != make || t.area != key) {
            cache.characters.remove(w.id, &mut cache.areas);
            cache.gone.insert(w.id);
        }
        cache.area(key, places, world.shared_pool(), w.position)?;
        let area = cache.areas.get_mut(&key).expect("made above");
        let origin = area.origin;
        let local = |p: [f64; 3]| WorldPos::new(p[0], p[1], p[2]).to_local(origin);
        let tracked = match cache.characters.0.entry(w.id) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let handle = area.scene.add_character(w.id.get(), &make, local(w.position)).ok_or_else(|| {
                    let said = area.scene.complaint().map_or_else(|| "no reason given".into(), |c| c.0);
                    let message = format!("PhysX cannot make the character: {said}");
                    Error::new("physics.bad_character", message, "check its sizes").with_entity(w.id)
                })?;
                e.insert(Tracked { handle, area: key, make, position: w.position })
            }
        };
        if tracked.position != w.position {
            area.scene.place_character(tracked.handle, local(w.position));
            tracked.position = w.position;
        }
    }
    Ok(wanted)
}

/// Moves every character, in ID order, against the scene as the last step left it.
pub(crate) fn step(world: &mut World, cache: &mut Cache, places: &Places, seconds: f32) -> Result<()> {
    // Read again: a driver may have changed what a character is to do.
    for w in sync(world, cache, places)? {
        let c = w.character;
        let up = Vec3::from(c.up).normalize_or(Vec3::Y).to_array();
        let tracked = cache.characters.0.get_mut(&w.id).expect("made by `sync`");
        let area = cache.areas.get_mut(&tracked.area).expect("a character's area exists");
        let origin = area.origin;
        let mut rise = w.state.rise;
        let driven = w.motion.active;
        let jumping = !driven && w.state.grounded && w.control.jump > 0.0;
        let displacement = if driven {
            rise = Vec3::from(w.motion.velocity).dot(Vec3::from(up));
            w.motion.velocity.map(|v| v * seconds)
        } else {
            if jumping {
                rise = w.control.jump;
            }
            rise -= c.gravity * seconds;
            let along = Vec3::from(w.control.walk).dot(Vec3::from(up));
            std::array::from_fn(|i| (w.control.walk[i] - up[i] * along) * seconds + up[i] * rise * seconds)
        };
        let before = tracked.position;
        let moved = area.scene.move_character(tracked.handle, displacement, seconds);
        let grounded = moved.grounded != 0 && !jumping;
        if grounded && rise < 0.0 {
            rise = 0.0;
        }
        if moved.ceiling != 0 && rise > 0.0 {
            rise = 0.0;
        }
        tracked.position = world_position(origin, moved.position);
        let position = tracked.position;

        let Some(entity) = world.entity(w.id) else { continue };
        if let Some(at) = world.get_mut::<Transform>(entity) {
            at.position = position;
        }
        let state = CharacterState {
            rise,
            grounded,
            ceiling: moved.ceiling != 0,
            wall: moved.sides != 0,
            standing_on: StableId::new(moved.standing_on),
            velocity: std::array::from_fn(|i| ((position[i] - before[i]) / f64::from(seconds)) as f32),
        };
        world.insert(entity, state)?;
        if driven && let Some(motion) = world.get_mut::<CharacterMotion>(entity) {
            motion.active = false;
        }
        if jumping && let Some(control) = world.get_mut::<CharacterControl>(entity) {
            control.jump = 0.0;
        }
    }
    Ok(())
}
