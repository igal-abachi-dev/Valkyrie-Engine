//! What physics sees, drawn over a picture: `collision`, `sleep`, `joints` and `areas`.

use crate::{
    BallJoint, BoxShape, CapsuleShape, Character, DistanceJoint, GravityArea, HeightFieldShape, HingeJoint, HullShape,
    Joint, MassProperties, MeshShape, PhysicsArea, RigidBody, Sleep, SliderJoint, SphereShape, Trigger,
};
use std::collections::BTreeSet;
use valkyrie_core::{Drawing, Mark, Quat, Result, StableId, Vec3};
use valkyrie_ecs::{Component, DRAWN_LINES, Entity, World};
use valkyrie_scene::{GlobalTransform, Parent};

const FIXED: [f32; 3] = [1.0, 0.55, 0.0];
const MOVING: [f32; 3] = [0.1, 1.0, 0.2];
const KINEMATIC: [f32; 3] = [0.2, 0.6, 1.0];
const TRIGGER: [f32; 3] = [1.0, 1.0, 0.0];
const PERSON: [f32; 3] = [1.0, 0.2, 1.0];
const ASLEEP: [f32; 3] = [0.3, 0.3, 1.0];
const AWAKE: [f32; 3] = [1.0, 0.25, 0.1];
const JOINT: [f32; 3] = [0.2, 1.0, 1.0];

/// The most points a hull's edges are worked out from, and grid cells along a height field.
const HULL_POINTS: usize = 32;
const GRID: u32 = 64;

pub(crate) fn add(world: &mut World) {
    world.add_view("collision", collision);
    world.add_view("sleep", sleep);
    world.add_view("joints", joints);
    world.add_view("areas", areas);
}

/// Collects the marks of one view.
struct Pen<'a>(&'a mut Vec<Drawing>);

impl Pen<'_> {
    fn mark(&mut self, mark: Mark, colour: [f32; 3]) {
        self.0.push(Drawing { mark, colour, ticks: 1 });
    }
}

/// Where a shape is: its entity's place, turn and size.
#[derive(Clone, Copy)]
struct Frame {
    position: [f64; 3],
    turn: Quat,
    scale: Vec3,
}

impl Frame {
    fn of(place: &GlobalTransform) -> Frame {
        Frame {
            position: place.position,
            turn: Quat::from_array(place.rotation).normalize(),
            scale: Vec3::from_array(place.scale).abs(),
        }
    }

    /// A point given along the entity's axes, in m, not scaled.
    fn at(&self, local: Vec3) -> [f64; 3] {
        let turned = self.turn * local;
        [0, 1, 2].map(|i| self.position[i] + f64::from(turned[i]))
    }

    fn line(&self, pen: &mut Pen<'_>, from: Vec3, to: Vec3, colour: [f32; 3]) {
        pen.mark(Mark::Line { from: self.at(from), to: self.at(to) }, colour);
    }
}

/// The entities with a component, with their places, in the order of their IDs.
fn placed<C: Component>(world: &mut World) -> Result<Vec<(StableId, Entity, Frame, C)>> {
    let mut found = Vec::new();
    world.query::<(StableId, Entity, &GlobalTransform, &C)>()?.for_each_page(|(ids, entities, places, all)| {
        for row in 0..ids.len() {
            found.push((ids[row], entities[row], Frame::of(&places[row]), all[row]));
        }
    });
    found.sort_unstable_by_key(|f| f.0);
    Ok(found)
}

/// The body a shape belongs to: its own, or that of the entity it hangs on.
fn body(world: &World, entity: Entity) -> Option<(Entity, RigidBody)> {
    let mut at = entity;
    for _ in 0..64 {
        if let Some(body) = world.get::<RigidBody>(at) {
            return Some((at, *body));
        }
        at = world.get::<Parent>(at).and_then(|p| world.entity(p.entity))?;
    }
    None
}

fn colour_of(world: &World, entity: Entity) -> [f32; 3] {
    if world.get::<Trigger>(entity).is_some() {
        return TRIGGER;
    }
    match body(world, entity) {
        Some((_, body)) if body.kinematic => KINEMATIC,
        Some(_) => MOVING,
        None => FIXED,
    }
}

/// Part of a circle of `radius` around `centre`, from the axis `u` towards `v`.
#[allow(clippy::too_many_arguments)]
fn arc(pen: &mut Pen<'_>, frame: &Frame, centre: Vec3, [u, v]: [Vec3; 2], radius: f32, turns: f32, colour: [f32; 3]) {
    let steps = (turns * 24.0).ceil() as u32;
    let at = |n: u32| {
        let angle = turns * std::f32::consts::TAU * n as f32 / steps as f32;
        centre + (u * angle.cos() + v * angle.sin()) * radius
    };
    (0..steps).for_each(|n| frame.line(pen, at(n), at(n + 1), colour));
}

/// An upright capsule around `centre`, its axis along `up`.
fn capsule(pen: &mut Pen<'_>, frame: &Frame, centre: Vec3, up: Vec3, radius: f32, half: f32, colour: [f32; 3]) {
    let side = up.any_orthonormal_vector();
    let other = up.cross(side);
    let (top, bottom) = (centre + up * half, centre - up * half);
    for end in [top, bottom] {
        arc(pen, frame, end, [side, other], radius, 1.0, colour);
    }
    for out in [side, -side, other, -other] {
        frame.line(pen, bottom + out * radius, top + out * radius, colour);
    }
    for flat in [side, other] {
        arc(pen, frame, top, [flat, up], radius, 0.5, colour);
        arc(pen, frame, bottom, [flat, -up], radius, 0.5, colour);
    }
}

/// The edges of the convex hull of a few points: a pair of points on two faces that do not lie in
/// one plane.
fn hull_edges(points: &[Vec3]) -> BTreeSet<(usize, usize)> {
    let count = points.len();
    let mut faces: std::collections::BTreeMap<(usize, usize), Vec<Vec3>> = Default::default();
    for a in 0..count {
        for b in a + 1..count {
            for c in b + 1..count {
                let Some(mut normal) = (points[b] - points[a]).cross(points[c] - points[a]).try_normalize() else {
                    continue;
                };
                let slack = 1e-4;
                let sides = points.iter().map(|p| normal.dot(*p - points[a]));
                let (low, high) = sides.fold((0.0_f32, 0.0_f32), |(l, h), d| (l.min(d), h.max(d)));
                if low < -slack && high > slack {
                    continue;
                }
                // Outwards.
                if high > slack {
                    normal = -normal;
                }
                for edge in [(a, b), (b, c), (a, c)] {
                    let normals = faces.entry(edge).or_default();
                    if normals.iter().all(|n| n.dot(normal) < 0.999) {
                        normals.push(normal);
                    }
                }
            }
        }
    }
    // A diagonal across a face touches one plane only. Between points of one face that are not
    // neighbours nothing else separates them.
    faces.into_iter().filter(|(_, normals)| normals.len() >= 2).map(|(edge, _)| edge).collect()
}

/// The lines of a box.
const BOX: usize = 12;

/// Grid lines of a height field, every `step` points and the last one.
fn lines_of_field(points: u32, step: u32) -> Vec<u32> {
    let mut lines: Vec<u32> = (0..points).step_by(step as usize).collect();
    if lines.last().is_some_and(|&last| last + 1 < points) {
        lines.push(points - 1);
    }
    lines
}

/// The step of a field's grid lines, when its list has the heights it says it has.
fn grid_step(world: &World, h: &HeightFieldShape) -> Option<u32> {
    let points = u64::from(h.columns) * u64::from(h.rows);
    let heights = world.stores().list(h.heights).map_or(0, <[f32]>::len);
    (h.columns >= 2 && h.rows >= 2 && heights as u64 == points).then(|| h.columns.max(h.rows).div_ceil(GRID).max(1))
}

/// About how many lines the outline of an entity's shape takes.
fn cost(world: &World, entity: Entity) -> usize {
    let stores = world.stores();
    if world.get::<BoxShape>(entity).is_some() {
        BOX
    } else if world.get::<SphereShape>(entity).is_some() {
        72
    } else if world.get::<CapsuleShape>(entity).is_some() {
        100
    } else if let Some(h) = world.get::<HullShape>(entity) {
        stores.list(h.points).map_or(0, <[_]>::len).min(HULL_POINTS) * 3
    } else if let Some(m) = world.get::<MeshShape>(entity) {
        stores.list(m.triangles).map_or(0, <[_]>::len)
    } else if let Some(h) = world.get::<HeightFieldShape>(entity) {
        grid_step(world, h).map_or(0, |step| {
            let lines = |points: u32| (points.div_ceil(step) as usize) + 1;
            lines(h.rows) * lines(h.columns) * 2
        })
    } else {
        0
    }
}

/// The box around some points, in its entity's axes.
fn around(pen: &mut Pen<'_>, frame: &Frame, points: impl Iterator<Item = Vec3>, colour: [f32; 3]) -> [f64; 3] {
    let low_high = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    let (low, high) = points.fold(low_high, |(low, high), p| (low.min(p), high.max(p)));
    if !(high - low).is_finite() {
        return frame.position;
    }
    let (centre, half) = (frame.at((low + high) * 0.5), ((high - low) * 0.5).to_array());
    pen.mark(Mark::Box { centre, half, turn: frame.turn.to_array() }, colour);
    centre
}

/// Draws every shape of a list: each in full while there is room for it, and as the box around it
/// once there is not, so that none is left out for another.
fn all_shapes(world: &World, pen: &mut Pen<'_>, list: &[(Entity, Frame, [f32; 3])]) {
    let mut spare = DRAWN_LINES.saturating_sub(list.len() * BOX);
    for &(entity, ref frame, colour) in list {
        let more = cost(world, entity).saturating_sub(BOX);
        let full = more <= spare;
        if full {
            spare -= more;
        }
        shapes(world, pen, entity, frame, colour, full);
    }
}

/// The shapes of one entity; when not `full`, only the box around them.
fn shapes(world: &World, pen: &mut Pen<'_>, entity: Entity, frame: &Frame, colour: [f32; 3], full: bool) {
    let stores = world.stores();
    let s = frame.scale;
    let largest = s.max_element();
    let stretch = |v: [f32; 3]| Vec3::from_array(v) * s;
    if let Some(b) = world.get::<BoxShape>(entity) {
        let (centre, half) = (frame.at(stretch(b.offset)), stretch(b.half).to_array());
        pen.mark(Mark::Box { centre, half, turn: frame.turn.to_array() }, colour);
    } else if let Some(b) = world.get::<SphereShape>(entity) {
        let (centre, radius) = (frame.at(stretch(b.offset)), b.radius * largest);
        if full {
            pen.mark(Mark::Sphere { centre, radius }, colour);
        } else {
            pen.mark(Mark::Box { centre, half: [radius; 3], turn: frame.turn.to_array() }, colour);
        }
    } else if let Some(c) = world.get::<CapsuleShape>(entity) {
        let (radius, half) = (c.radius * largest, c.half_height * largest);
        if full {
            capsule(pen, frame, stretch(c.offset), Vec3::Y, radius, half, colour);
        } else {
            let half = [radius, half + radius, radius];
            pen.mark(Mark::Box { centre: frame.at(stretch(c.offset)), half, turn: frame.turn.to_array() }, colour);
        }
    } else if let Some(h) = world.get::<HullShape>(entity) {
        let points: Vec<Vec3> = stores.list(h.points).unwrap_or_default().iter().map(|p| stretch(*p)).collect();
        if full && points.len() <= HULL_POINTS {
            for (a, b) in hull_edges(&points) {
                frame.line(pen, points[a], points[b], colour);
            }
        } else {
            // Too many to work out, or to draw: the box around them, and a word saying so.
            let count = points.len();
            let centre = around(pen, frame, points.into_iter(), colour);
            pen.mark(Mark::Text { at: centre, text: format!("hull of {count}") }, colour);
        }
    } else if let Some(m) = world.get::<MeshShape>(entity) {
        let points = stores.list(m.points).unwrap_or_default();
        if !full {
            let centre = around(pen, frame, points.iter().map(|p| stretch(*p)), colour);
            let text = "mesh too large to outline".to_string();
            return pen.mark(Mark::Text { at: centre, text }, colour);
        }
        let mut edges = BTreeSet::new();
        let (triangles, _) = stores.list(m.triangles).unwrap_or_default().as_chunks::<3>();
        for &[first, second, third] in triangles {
            for (a, b) in [(first, second), (second, third), (third, first)] {
                edges.insert((a.min(b) as usize, a.max(b) as usize));
            }
        }
        for (a, b) in edges {
            if let (Some(a), Some(b)) = (points.get(a), points.get(b)) {
                frame.line(pen, stretch(*a), stretch(*b), colour);
            }
        }
    } else if let Some(h) = world.get::<HeightFieldShape>(entity) {
        let Some(step) = grid_step(world, h) else {
            let text = "height field without its heights".to_string();
            return pen.mark(Mark::Text { at: frame.position, text }, colour);
        };
        let heights = stores.list(h.heights).unwrap_or_default();
        let (columns, rows) = (h.columns, h.rows);
        let at = |x: u32, z: u32| {
            let y = heights[z as usize * columns as usize + x as usize] * s.y;
            Vec3::new(x as f32 * h.spacing, y, z as f32 * h.spacing)
        };
        // Every line of a small field; of a larger one every few, and always the edges.
        let (across, along) = (lines_of_field(columns, step), lines_of_field(rows, step));
        if !full {
            let corners = along.iter().flat_map(|&z| across.iter().map(move |&x| at(x, z)));
            around(pen, frame, corners, colour);
            return;
        }
        for &z in &along {
            for pair in across.windows(2) {
                frame.line(pen, at(pair[0], z), at(pair[1], z), colour);
            }
        }
        for &x in &across {
            for pair in along.windows(2) {
                frame.line(pen, at(x, pair[0]), at(x, pair[1]), colour);
            }
        }
    }
}

/// Every entity that has a shape, once, in the order of their IDs.
fn solid(world: &mut World) -> Result<Vec<(Entity, Frame)>> {
    fn of<C: Component>(
        world: &mut World,
        into: &mut std::collections::BTreeMap<StableId, (Entity, Frame)>,
    ) -> Result<()> {
        for (id, entity, frame, _) in placed::<C>(world)? {
            into.insert(id, (entity, frame));
        }
        Ok(())
    }
    let mut all = Default::default();
    of::<BoxShape>(world, &mut all)?;
    of::<SphereShape>(world, &mut all)?;
    of::<CapsuleShape>(world, &mut all)?;
    of::<HullShape>(world, &mut all)?;
    of::<MeshShape>(world, &mut all)?;
    of::<HeightFieldShape>(world, &mut all)?;
    Ok(all.into_values().collect())
}

/// A small cross, to mark a point.
fn cross(pen: &mut Pen<'_>, at: [f64; 3], size: f64, colour: [f32; 3]) {
    for axis in 0..3 {
        let (mut from, mut to) = (at, at);
        from[axis] -= size;
        to[axis] += size;
        pen.mark(Mark::Line { from, to }, colour);
    }
}

/// Every shape, coloured by how it moves, characters, and the centres of mass that were given.
fn collision(world: &mut World, out: &mut Vec<Drawing>) -> Result<()> {
    let mut pen = Pen(out);
    let list: Vec<_> = solid(world)?.into_iter().map(|(e, f)| (e, f, colour_of(world, e))).collect();
    all_shapes(world, &mut pen, &list);
    for (_, _, frame, c) in placed::<Character>(world)? {
        // A character stays upright however its entity is turned.
        let upright = Frame { turn: Quat::IDENTITY, ..frame };
        let up = Vec3::from_array(c.up).try_normalize().unwrap_or(Vec3::Y);
        capsule(&mut pen, &upright, Vec3::ZERO, up, c.radius, c.half_height, PERSON);
    }
    for (_, _, frame, mass) in placed::<MassProperties>(world)? {
        cross(&mut pen, frame.at(Vec3::from_array(mass.centre)), 0.15, AWAKE);
    }
    Ok(())
}

/// The bodies, red when awake and blue when asleep.
fn sleep(world: &mut World, out: &mut Vec<Drawing>) -> Result<()> {
    let mut pen = Pen(out);
    let mut list = Vec::new();
    let mut sleepers = Vec::new();
    for (entity, frame) in solid(world)? {
        let Some((owner, body)) = body(world, entity) else { continue };
        if body.kinematic {
            continue;
        }
        let asleep = world.get::<Sleep>(owner).is_some_and(|s| s.asleep);
        list.push((entity, frame, if asleep { ASLEEP } else { AWAKE }));
        if asleep && owner == entity {
            sleepers.push(frame.position);
        }
    }
    all_shapes(world, &mut pen, &list);
    for at in sleepers {
        pen.mark(Mark::Text { at, text: "asleep".into() }, ASLEEP);
    }
    Ok(())
}

/// A line between the two points a joint holds together, and what kind it is.
fn joints(world: &mut World, out: &mut Vec<Drawing>) -> Result<()> {
    let mut all = Vec::new();
    world.query::<(StableId, Entity, &Joint)>()?.for_each_page(|(ids, entities, joints)| {
        all.extend((0..ids.len()).map(|row| (ids[row], entities[row], joints[row])));
    });
    all.sort_unstable_by_key(|j| j.0);
    let mut pen = Pen(out);
    let frame_of =
        |world: &World, id: StableId| world.entity(id).and_then(|e| world.get::<GlobalTransform>(e)).map(Frame::of);
    for (_, entity, joint) in all {
        let Some(first) = frame_of(world, joint.first) else { continue };
        let from = first.at(Vec3::from_array(joint.anchor_first));
        let to = match frame_of(world, joint.second) {
            Some(second) => second.at(Vec3::from_array(joint.anchor_second.map(|v| v as f32))),
            // Fixed to the world: the anchor is a place of it.
            None if joint.second == StableId::default() => joint.anchor_second,
            None => continue,
        };
        let kind = if world.get::<HingeJoint>(entity).is_some() {
            "hinge"
        } else if world.get::<SliderJoint>(entity).is_some() {
            "slider"
        } else if world.get::<BallJoint>(entity).is_some() {
            "ball"
        } else if world.get::<DistanceJoint>(entity).is_some() {
            "distance"
        } else {
            "fixed"
        };
        pen.mark(Mark::Line { from, to }, JOINT);
        cross(&mut pen, from, 0.1, JOINT);
        cross(&mut pen, to, 0.1, JOINT);
        pen.mark(Mark::Text { at: from, text: kind.into() }, JOINT);
    }
    Ok(())
}

/// Triggers, and the reach of areas of gravity and of physics.
fn areas(world: &mut World, out: &mut Vec<Drawing>) -> Result<()> {
    let mut pen = Pen(out);
    let triggers: Vec<_> = placed::<Trigger>(world)?.into_iter().map(|(_, e, f, _)| (e, f, TRIGGER)).collect();
    all_shapes(world, &mut pen, &triggers);
    for (_, _, frame, area) in placed::<GravityArea>(world)? {
        let text = if area.radius > 0.0 {
            pen.mark(Mark::Sphere { centre: frame.position, radius: area.radius }, PERSON);
            "gravity"
        } else {
            "gravity everywhere"
        };
        pen.mark(Mark::Text { at: frame.position, text: text.into() }, PERSON);
    }
    for (_, _, frame, area) in placed::<PhysicsArea>(world)? {
        let followed = world.entity(area.follow).and_then(|e| world.get::<GlobalTransform>(e));
        let centre = followed.map_or(frame.position, |p| p.position);
        pen.mark(Mark::Sphere { centre, radius: area.radius }, KINEMATIC);
        pen.mark(Mark::Text { at: centre, text: "physics area".into() }, KINEMATIC);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hull_is_drawn_by_its_edges_not_its_diagonals() {
        let cube: Vec<Vec3> =
            (0..8_u32).map(|n| Vec3::new((n & 1) as f32, ((n >> 1) & 1) as f32, ((n >> 2) & 1) as f32)).collect();
        let edges = hull_edges(&cube);
        assert_eq!(edges.len(), 12);
        assert!(edges.iter().all(|&(a, b)| (cube[a] - cube[b]).length() == 1.0));
        // A point inside belongs to no edge.
        let mut with_middle = cube.clone();
        with_middle.push(Vec3::splat(0.5));
        assert_eq!(hull_edges(&with_middle), edges);
    }
}
