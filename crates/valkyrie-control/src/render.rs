//! Looking: a picture with numbered labels, and what is at a pixel.

use crate::session::Session;
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
use valkyrie_core::{Error, Result, StableId};
use valkyrie_ecs::{Value, World};
use valkyrie_engine::{Camera, Image, Look, Model, Photo, Shot};

/// The sizes a picture may have, and those given when none is asked for.
const WIDTHS: (u64, u64, u64) = (16, 1920, 640);
const HEIGHTS: (u64, u64, u64) = (16, 1080, 360);
/// The most views of one contact sheet, and the most labels of one picture.
const VIEWS: usize = 9;
const LABELS: (u64, u64) = (100, 20);
/// An entity seen on fewer pixels than this gets no label.
const SMALLEST: u32 = 4;

fn bad(message: impl Into<String>, fix: &str) -> Error {
    Error::new("api.bad_argument", message.into(), fix.to_string())
}

fn number(args: &Json, key: &str, (low, high, default): (u64, u64, u64)) -> Result<u32> {
    let value = match &args[key] {
        Json::Null => default,
        other => other.as_u64().ok_or_else(|| bad(format!("`{key}` must be a whole number"), "give one"))?,
    };
    if !(low..=high).contains(&value) {
        return Err(bad(format!("`{key}` is {value}"), &format!("give {low} to {high}")));
    }
    Ok(value as u32)
}

fn place(json: &Json, key: &str) -> Result<Option<[f64; 3]>> {
    if json[key].is_null() {
        return Ok(None);
    }
    let parts: Vec<f64> = json[key].as_array().into_iter().flatten().filter_map(Json::as_f64).collect();
    match parts.as_slice() {
        &[x, y, z] if json[key].as_array().is_some_and(|a| a.len() == 3) => Ok(Some([x, y, z])),
        _ => Err(bad(format!("`{key}` must be three numbers, [x, y, z] in m"), "such as [0, 2, 10]")),
    }
}

/// The camera that `from`, `to` and `fov` of `json` describe, if any.
fn camera(json: &Json) -> Result<Option<Camera>> {
    let fov = match &json["fov"] {
        Json::Null => None,
        other => {
            let degrees = other.as_f64().filter(|d| (1.0..=170.0).contains(d));
            Some(degrees.ok_or_else(|| bad("`fov` must be 1 to 170 degrees", "leave it out for 74"))? as f32)
        }
    };
    match (place(json, "from")?, place(json, "to")?) {
        (Some(from), Some(to)) => Ok(Some(Camera::looking_at(from, to, fov.unwrap_or(74.0)))),
        (None, None) if fov.is_none() => Ok(None),
        _ => Err(bad("a view of your own takes both `from` and `to`", "give both, or neither")),
    }
}

fn look(args: &Json) -> Result<Look> {
    Ok(match args["look"].as_str().unwrap_or("lit") {
        "lit" => Look::Lit,
        "depth" => Look::Depth,
        "normal" => Look::Normal,
        "object" => Look::Object,
        "wireframe" => Look::Wireframe,
        "collision" => Look::Collision,
        other => {
            let fix = "lit, depth, normal, object, wireframe or collision";
            return Err(bad(format!("there is no look `{other}`"), fix));
        }
    })
}

fn shot(args: &Json) -> Result<Shot> {
    let size = [number(args, "width", WIDTHS)?, number(args, "height", HEIGHTS)?];
    let names = args["show"].as_array().into_iter().flatten().map(|name| name.as_str().map(str::to_string));
    let show = names.collect::<Option<Vec<_>>>().ok_or_else(|| bad("`show` lists names of views", "give text"))?;
    Ok(Shot { camera: camera(args)?, size, look: look(args)?, show })
}

/// The tick a picture is asked of, if not the present.
fn tick_of(args: &Json) -> Result<Option<u64>> {
    match &args["tick"] {
        Json::Null => Ok(None),
        value => value.as_u64().map(Some).ok_or_else(|| bad("`tick` is a tick that has run", "give 0 or more")),
    }
}

/// What an entity is called, where its game names it with `Name.name`.
fn name_of(world: &World, id: StableId) -> Option<String> {
    let entity = world.entity(id)?;
    match world.field(entity, "Name", "name") {
        Ok(Value::Text(name)) if !name.is_empty() => Some(name),
        _ => None,
    }
}

/// What an entity is, in a few words: the components that tell it apart, or its shape.
fn kind(world: &World, photo: &Photo, instance: usize) -> String {
    let Some(entity) = world.entity(photo.things[instance].0) else { return String::new() };
    let plain = ["Transform", "GlobalTransform", "Model", "Viewpoint", "Parent"];
    let names: Vec<&str> = world.components_of(entity).into_iter().filter(|n| !plain.contains(n)).collect();
    if !names.is_empty() {
        return names.join("+");
    }
    let shape = world.get::<Model>(entity).map_or(0, |m| m.shape);
    ["box", "ball", "cylinder", "square"].get(shape as usize).copied().unwrap_or("box").into()
}

fn rounded(places: [f64; 3]) -> [f64; 3] {
    places.map(|p| (p * 1000.0).round() / 1000.0)
}

fn camera_json(camera: &Camera) -> Json {
    let forward = camera.forward.to_array().map(f64::from);
    json!({"from": rounded(camera.position), "forward": rounded(forward), "fov": camera.fov_degrees})
}

/// What one entity covers in a picture.
struct Cover {
    /// How many pixels are its own.
    count: u32,
    /// The one of them nearest their middle.
    at: [u32; 2],
    /// Its leftmost, top, rightmost and bottom pixel.
    bounds: [u32; 4],
}

/// The pixels of the box `Image::mark` draws for a number with its middle at `at`: left, top,
/// right and bottom.
fn tag_box(at: [i64; 2], number: u32) -> [i64; 4] {
    let (wide, high) = (i64::from(8 * (number.checked_ilog10().unwrap_or(0) + 1) + 2), 14);
    let [left, top] = [at[0] - wide / 2, at[1] - high / 2];
    [left, top, left + wide - 1, top + high - 1]
}

impl Cover {
    /// Whether a number on it would hide it.
    fn small(&self) -> bool {
        let [left, top, right, bottom] = self.bounds;
        // Twice the box of a number of two digits.
        right - left + 1 < 36 || bottom - top + 1 < 28
    }
}

/// Where the middle of the number for an entity goes: on the entity, or, when the entity is so
/// small that the number would hide it, beside it: above, below, right or left. The first of
/// these that lies inside the picture and is not `taken` by another number or a small thing.
fn tag_at(cover: &Cover, number: u32, picture: [u32; 2], taken: impl Fn([i64; 4]) -> bool) -> [u32; 2] {
    let at = cover.at.map(i64::from);
    let [left, top, right, bottom] = cover.bounds.map(i64::from);
    let [box_left, box_top, box_right, box_bottom] = tag_box([0, 0], number);
    let (middle, centre) = ((left + right) / 2, (top + bottom) / 2);
    let beside = [
        [middle, top - 2 - box_bottom],
        [middle, bottom + 2 - box_top],
        [right + 2 - box_left, centre],
        [left - 2 - box_right, centre],
    ];
    let on = (!cover.small()).then_some(at);
    let inside = |spot: &[i64; 2]| {
        let [l, t, r, b] = tag_box(*spot, number);
        l >= 0 && t >= 0 && r < i64::from(picture[0]) && b < i64::from(picture[1])
    };
    let spots = || on.into_iter().chain(beside).filter(inside);
    let spot = spots().find(|&spot| !taken(tag_box(spot, number))).or_else(|| spots().next()).unwrap_or(at);
    spot.map(|v| v.max(0) as u32)
}

/// What each entity covers in the picture.
fn covered(photo: &Photo) -> BTreeMap<usize, Cover> {
    let width = photo.capture.image.width;
    let all = || photo.capture.ids.iter().zip(0_u32..).filter(|p| *p.0 != 0);
    let mut sums: BTreeMap<usize, (u32, u64, u64)> = BTreeMap::new();
    for (&id, pixel) in all() {
        let sum = sums.entry(id as usize - 1).or_default();
        *sum = (sum.0 + 1, sum.1 + u64::from(pixel % width), sum.2 + u64::from(pixel / width));
    }
    let mut best: BTreeMap<usize, (u64, Cover)> = BTreeMap::new();
    for (&id, pixel) in all() {
        let (count, x_sum, y_sum) = sums[&(id as usize - 1)];
        let at = [pixel % width, pixel / width];
        let middle = [x_sum / u64::from(count), y_sum / u64::from(count)];
        let away = [0, 1].map(|i| u64::from(at[i]).abs_diff(middle[i]).pow(2)).iter().sum();
        let [x, y] = at;
        let first = || (away, Cover { count, at, bounds: [x, y, x, y] });
        let (nearest, cover) = best.entry(id as usize - 1).or_insert_with(first);
        if away < *nearest {
            (*nearest, cover.at) = (away, at);
        }
        let [left, top, right, bottom] = cover.bounds;
        cover.bounds = [left.min(x), top.min(y), right.max(x), bottom.max(y)];
    }
    best.into_iter().map(|(instance, (_, cover))| (instance, cover)).collect()
}

/// Numbers the nearest entities in the picture and lists what the numbers stand for.
fn label(world: &World, photo: &Photo, image: &mut Image, most: usize) -> (usize, Vec<Json>) {
    let width = photo.capture.image.width;
    let covered = covered(photo);
    let mut seen: Vec<(f32, usize, &Cover)> = covered
        .iter()
        .filter(|(_, cover)| cover.count >= SMALLEST)
        .map(|(&instance, cover)| {
            let [x, y] = cover.at;
            (photo.capture.distance[(y * width + x) as usize], instance, cover)
        })
        .collect();
    seen.sort_by(|a, b| a.0.total_cmp(&b.0).then(photo.things[a.1].0.cmp(&photo.things[b.1].0)));
    let total = seen.len();
    // What a number must not lie on: the small things, and the numbers already written.
    let small: BTreeSet<usize> =
        covered.iter().filter(|(_, c)| c.count >= SMALLEST && c.small()).map(|(&i, _)| i).collect();
    let mut written: Vec<[i64; 4]> = Vec::new();
    let labels = seen
        .into_iter()
        .take(most)
        .zip(1_u32..)
        .map(|((distance, instance, cover), n)| {
            let at = cover.at;
            let tag = tag_at(cover, n, [image.width, image.height], |[left, top, right, bottom]| {
                let meets = |w: &[i64; 4]| left <= w[2] && right >= w[0] && top <= w[3] && bottom >= w[1];
                let thing = |x: i64, y: i64| photo.capture.ids[(y * i64::from(width) + x) as usize] as usize;
                written.iter().any(meets)
                    || (top..=bottom).any(|y| {
                        (left..=right).any(|x| {
                            let id = thing(x, y);
                            id != 0 && id - 1 != instance && small.contains(&(id - 1))
                        })
                    })
            });
            written.push(tag_box(tag.map(i64::from), n));
            image.mark(tag[0], tag[1], n);
            let (id, position) = photo.things[instance];
            let mut label = json!({
                "n": n, "id": id.to_string(), "kind": kind(world, photo, instance), "pixel": at,
                "position": rounded(position), "distance": (f64::from(distance) * 1000.0).round() / 1000.0,
            });
            if let Some(name) = name_of(world, id) {
                label["name"] = json!(name);
            }
            label
        })
        .collect();
    (total, labels)
}

/// The picture and the answer about it, without the picture's bytes.
pub(crate) fn capture(session: &mut Session, args: &Json) -> Result<(Json, Image)> {
    let base = shot(args)?;
    let tick = tick_of(args)?;
    let views = args["views"].as_array();
    let Some(views) = views else {
        let most = number(args, "labels", (0, LABELS.0, LABELS.1))? as usize;
        return session.photograph(tick, &base, |world, photo| {
            let mut image = photo.capture.image.clone();
            let (seen, labels) = label(world, &photo, &mut image, most);
            let mut out = json!({
                "tick": photo.tick, "width": image.width, "height": image.height,
                "camera": camera_json(&photo.camera), "seen": seen, "labels": labels,
            });
            if photo.left_out > 0 {
                out["drawings_left_out"] = json!(photo.left_out);
            }
            (out, image)
        });
    };
    if views.is_empty() || views.len() > VIEWS || base.camera.is_some() {
        let message = format!("`views` holds 1 to {VIEWS} views, each with its own `from` and `to`");
        return Err(bad(message, "leave `from` and `to` outside it"));
    }
    let columns = (1..).find(|c| c * c >= views.len()).expect("there is one") as u32;
    let rows = (views.len() as u32).div_ceil(columns);
    let [w, h] = base.size;
    // A light line between the views.
    let mut sheet = Image::filled(columns * (w + 2) - 2, rows * (h + 2) - 2, [230, 230, 230, 255]);
    let (mut ticks, mut cameras, mut left_out) = (Vec::new(), Vec::new(), 0);
    for (view, n) in views.iter().zip(0_u32..) {
        let shot = Shot { camera: camera(view)?, ..base.clone() };
        let photo = session.photograph(tick_of(view)?.or(tick), &shot, |_, photo| photo)?;
        let (left, top) = (n % columns * (w + 2), n / columns * (h + 2));
        for y in 0..h {
            let from = (y * w * 4) as usize;
            let into = (((top + y) * sheet.width + left) * 4) as usize;
            let row = (w * 4) as usize;
            sheet.pixels[into..into + row].copy_from_slice(&photo.capture.image.pixels[from..from + row]);
        }
        sheet.mark(left + 12, top + 10, n + 1);
        left_out += photo.left_out;
        ticks.push(photo.tick);
        cameras.push(camera_json(&photo.camera));
    }
    let mut out = json!({"ticks": ticks, "width": sheet.width, "height": sheet.height, "views": cameras});
    if left_out > 0 {
        out["drawings_left_out"] = json!(left_out);
    }
    Ok((out, sheet))
}

/// What is at a pixel of the picture that `render_capture` takes with the same arguments.
pub(crate) fn pick(session: &mut Session, args: &Json) -> Result<Json> {
    let shot = shot(args)?;
    let pixel: Vec<u64> = args["pixel"].as_array().into_iter().flatten().filter_map(Json::as_u64).collect();
    let inside = pixel.len() == 2 && pixel[0] < u64::from(shot.size[0]) && pixel[1] < u64::from(shot.size[1]);
    if !inside {
        let message = format!("`pixel` must be [x, y] within {} by {}", shot.size[0], shot.size[1]);
        return Err(bad(message, "give it from the left and top of the picture"));
    }
    let pixel = [pixel[0] as u32, pixel[1] as u32];
    session.photograph(tick_of(args)?, &shot, |world, photo| {
        let Some((instance, distance)) = photo.capture.at(pixel[0], pixel[1]) else {
            return json!({"id": null, "tick": photo.tick});
        };
        let (id, position) = photo.things[instance];
        let point = photo.camera.point(shot.size, pixel, distance);
        let mut out = json!({
            "id": id.to_string(), "kind": kind(world, &photo, instance), "tick": photo.tick,
            "point": rounded(point), "position": rounded(position),
            "distance": (f64::from(distance) * 1000.0).round() / 1000.0,
        });
        if let Some(name) = name_of(world, id) {
            out["name"] = json!(name);
        }
        out
    })
}

/// Base64, as a picture travels in text.
pub(crate) fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let three = [0, 1, 2].map(|i| u32::from(part.get(i).copied().unwrap_or(0)));
        let all = three[0] << 16 | three[1] << 8 | three[2];
        for i in 0..4 {
            let letter = LETTERS[(all >> (18 - 6 * i)) as usize & 63] as char;
            text.push(if i <= part.len() { letter } else { '=' });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_is_that_of_the_standard() {
        let pairs = [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")];
        for (plain, coded) in pairs {
            assert_eq!(super::base64(plain.as_bytes()), coded);
        }
    }

    #[test]
    fn a_number_does_not_hide_the_thing_it_names() {
        use super::{Cover, tag_at, tag_box};

        let cover = |at: [u32; 2], bounds: [u32; 4]| Cover { count: 100, at, bounds };
        let picture = [640, 360];
        let free = |_: [i64; 4]| false;
        // A large thing carries its number.
        assert_eq!(tag_at(&cover([100, 100], [60, 60, 140, 140]), 3, picture, free), [100, 100]);
        // A small one has it above, clear of itself.
        let small = cover([394, 196], [388, 190, 400, 202]);
        let tag = tag_at(&small, 3, picture, free);
        assert!(tag[0] == 394 && tag_box(tag.map(i64::from), 3)[3] < 190, "{tag:?}");
        // At the top of the picture it goes below.
        let top = tag_at(&cover([50, 4], [44, 0, 56, 9]), 3, picture, free);
        assert!(tag_box(top.map(i64::from), 3)[1] > 9, "{top:?}");
        // With another small thing just above, it goes below and not over that one.
        let lower = cover([106, 116], [100, 110, 112, 122]);
        let above = |[l, t, r, b]: [i64; 4]| l <= 112 && r >= 100 && t <= 108 && b >= 96;
        let tag = tag_at(&lower, 3, picture, above);
        assert!(tag_box(tag.map(i64::from), 3)[1] > 122, "{tag:?}");
    }
}
