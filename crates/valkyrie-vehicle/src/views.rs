//! The `wheels` view: each wheel where it is, the suspension it hangs on and where it touches.

use crate::{Wheel, WheelState};
use std::collections::BTreeMap;
use valkyrie_core::{Drawing, Mark, Quat, Result, StableId, Vec3};
use valkyrie_ecs::World;
use valkyrie_scene::{GlobalTransform, Parent};

const TOUCHING: [f32; 3] = [0.1, 1.0, 0.2];
const IN_AIR: [f32; 3] = [1.0, 0.25, 0.1];
const SPRING: [f32; 3] = [1.0, 1.0, 0.0];

pub(crate) fn wheels(world: &mut World, out: &mut Vec<Drawing>) -> Result<()> {
    let mut all = BTreeMap::new();
    world.query::<(StableId, &Parent, &Wheel, &WheelState)>()?.for_each_page(|(ids, parents, wheels, states)| {
        for row in 0..ids.len() {
            all.insert(ids[row], (parents[row].entity, wheels[row], states[row]));
        }
    });
    let mut mark = |mark: Mark, colour: [f32; 3]| out.push(Drawing { mark, colour, ticks: 1 });
    for (owner, w, state) in all.into_values() {
        let Some(vehicle) = world.entity(owner).and_then(|e| world.get::<GlobalTransform>(e)) else { continue };
        let (place, turn) = (vehicle.position, Quat::from_array(vehicle.rotation).normalize());
        let at = |local: Vec3| {
            let turned = turn * local;
            [0, 1, 2].map(|i| place[i] + f64::from(turned[i]))
        };
        let attached = Vec3::from(w.position);
        let centre = attached + Vec3::from(w.suspension_direction) * state.suspension_length;
        let steer = Quat::from_axis_angle(Vec3::from(w.steering_axis).normalize_or(Vec3::Y), state.steer);
        let up = steer * Vec3::from(w.wheel_up).normalize_or(Vec3::Y);
        let forward = steer * Vec3::from(w.wheel_forward).normalize_or(Vec3::NEG_Z);
        let axle = up.cross(forward).normalize_or(Vec3::X);
        let colour = if state.on_ground { TOUCHING } else { IN_AIR };
        // A circle on each side, and a spoke that shows how far the wheel has turned.
        for side in [-0.5, 0.5] {
            let middle = centre + axle * (w.width * side);
            let rim = |angle: f32| at(middle + (forward * angle.cos() + up * angle.sin()) * w.radius);
            let part = std::f32::consts::TAU / 24.0;
            for n in 0..24 {
                mark(Mark::Line { from: rim(n as f32 * part), to: rim((n + 1) as f32 * part) }, colour);
            }
            mark(Mark::Line { from: at(middle), to: rim(-state.angle) }, colour);
        }
        mark(Mark::Line { from: at(attached), to: at(centre) }, SPRING);
        if state.on_ground {
            let point = state.point;
            let normal = state.normal;
            let above = [0, 1, 2].map(|i| point[i] + f64::from(normal[i]) * 0.4);
            mark(Mark::Line { from: point, to: above }, SPRING);
        }
    }
    Ok(())
}
