//! Looking: a picture with numbered labels, and what is at a pixel.

use crate::session::Session;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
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

/// What each entity covers: how many pixels, and the one of its own nearest their middle.
fn covered(photo: &Photo) -> BTreeMap<usize, (u32, [u32; 2])> {
    let width = photo.capture.image.width;
    let all = || photo.capture.ids.iter().zip(0_u32..).filter(|p| *p.0 != 0);
    let mut sums: BTreeMap<usize, (u32, u64, u64)> = BTreeMap::new();
    for (&id, pixel) in all() {
        let sum = sums.entry(id as usize - 1).or_default();
        *sum = (sum.0 + 1, sum.1 + u64::from(pixel % width), sum.2 + u64::from(pixel / width));
    }
    let mut best: BTreeMap<usize, (u64, u32, [u32; 2])> = BTreeMap::new();
    for (&id, pixel) in all() {
        let (count, x_sum, y_sum) = sums[&(id as usize - 1)];
        let at = [pixel % width, pixel / width];
        let middle = [x_sum / u64::from(count), y_sum / u64::from(count)];
        let away = [0, 1].map(|i| u64::from(at[i]).abs_diff(middle[i]).pow(2)).iter().sum();
        let entry = best.entry(id as usize - 1).or_insert((away, count, at));
        if away < entry.0 {
            *entry = (away, count, at);
        }
    }
    best.into_iter().map(|(instance, (_, count, at))| (instance, (count, at))).collect()
}

/// Numbers the nearest entities in the picture and lists what the numbers stand for.
fn label(world: &World, photo: &Photo, image: &mut Image, most: usize) -> (usize, Vec<Json>) {
    let width = photo.capture.image.width;
    let covered = covered(photo);
    let mut seen: Vec<(f32, usize, [u32; 2])> = covered
        .iter()
        .filter(|(_, (count, _))| *count >= SMALLEST)
        .map(|(&instance, &(_, at))| (photo.capture.distance[(at[1] * width + at[0]) as usize], instance, at))
        .collect();
    seen.sort_by(|a, b| a.0.total_cmp(&b.0).then(photo.things[a.1].0.cmp(&photo.things[b.1].0)));
    let total = seen.len();
    let labels = seen
        .into_iter()
        .take(most)
        .zip(1_u32..)
        .map(|((distance, instance, at), n)| {
            image.mark(at[0], at[1], n);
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
}
