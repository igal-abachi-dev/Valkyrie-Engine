//! Lines and words drawn into the World's picture, for finding out what is going on. A line is
//! a thin box, so that it goes through the same passes as everything else: it is hidden by what
//! is in front of it, and a window and a windowless picture show it alike.

use crate::{Camera, Instance, MeshId};
use valkyrie_core::{Quat, Vec3};

/// A straight line between two places of the World.
///
/// ```
/// let up = valkyrie_render::Line { from: [0.0; 3], to: [0.0, 1.0, 0.0], colour: [0.0, 1.0, 0.0] };
/// assert_eq!(up.to[1], 1.0);
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Line {
    /// One end, in m.
    pub from: [f64; 3],
    /// The other, in m.
    pub to: [f64; 3],
    /// Red, green and blue as seen, each 0 to 1; no light falls on it.
    pub colour: [f32; 3],
}

/// Words standing at a place of the World, facing the eye, ten pixels high however far away,
/// and in front of everything, so that words inside a thing can be read. Letters, digits and
/// simple signs; small letters are drawn as capitals.
///
/// ```
/// let note = valkyrie_render::Note { at: [0.0; 3], text: "door 2".into(), colour: [1.0; 3] };
/// assert_eq!(note.text.len(), 6);
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct Note {
    /// Where its lower left corner is, in m.
    pub at: [f64; 3],
    /// What it says, one line.
    pub text: String,
    /// Red, green and blue, each 0 to 1.
    pub colour: [f32; 3],
}

/// Width of a line, and of one dot of a letter, in pixels.
const LINE: f32 = 1.6;
const DOT: f32 = 2.0;
/// The most pieces a long line is cut into, so that its near and far ends are equally wide.
const PIECES: u32 = 32;
/// The most letters of one note.
const LETTERS: usize = 80;
/// The most boxes of all lines, and of lines and notes together: what the card takes in a frame
/// beside the World itself. What is drawn past that is left out.
const LINE_BOXES: usize = 80_000;
const MOST_BOXES: usize = 120_000;

/// A letter as five rows of three dots, one octal digit a row from the top, the left dot first.
fn glyph(letter: char) -> u16 {
    const CAPITALS: [u16; 26] = [
        0o25755, 0o65656, 0o34443, 0o65556, 0o74647, 0o74644, 0o34553, 0o55755, 0o72227, 0o11152, 0o55655, 0o44447,
        0o57755, 0o65555, 0o25552, 0o65644, 0o25563, 0o65655, 0o34216, 0o72222, 0o55557, 0o55552, 0o55775, 0o55255,
        0o55222, 0o71247,
    ];
    const DIGITS: [u16; 10] =
        [0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71111, 0o75757, 0o75717];
    match letter.to_ascii_uppercase() {
        c @ 'A'..='Z' => CAPITALS[(c as u8 - b'A') as usize],
        c @ '0'..='9' => DIGITS[(c as u8 - b'0') as usize],
        ' ' => 0,
        '.' => 0o00002,
        ',' => 0o00024,
        ':' => 0o02020,
        '-' => 0o00700,
        '_' => 0o00007,
        '+' => 0o02720,
        '/' => 0o11244,
        '(' => 0o24442,
        ')' => 0o21112,
        '[' => 0o64446,
        ']' => 0o31113,
        '=' => 0o07070,
        '%' => 0o51245,
        '#' => 0o57575,
        '!' => 0o22202,
        '\'' => 0o22000,
        _ => 0o61202,
    }
}

/// The boxes that show the lines and notes from this eye, each with its colour. `cube` is the
/// mesh of a box one unit a side.
pub(crate) fn boxes(
    lines: &[Line],
    notes: &[Note],
    camera: &Camera,
    size: [u32; 2],
    cube: MeshId,
) -> Vec<(Instance, [f32; 3])> {
    let (right, up, forward) = camera.basis(size[0], size[1]);
    let from_eye = |p: [f64; 3]| Vec3::from_array([0, 1, 2].map(|i| (p[i] - camera.position[i]) as f32));
    // The width in m of one pixel at a depth.
    let pixel = |depth: f32| 2.0 * right.length() * depth / size[0].max(1) as f32;
    let mut out = Vec::new();
    let add = |out: &mut Vec<_>, position: [f64; 3], rotation: Quat, scale: Vec3, colour: [f32; 3]| {
        let mut one = Instance::new(cube, position);
        (one.rotation, one.previous_rotation, one.scale) = (rotation, rotation, scale);
        out.push((one, colour));
    };
    // Of very many lines each is cut into fewer pieces, so that all of them are drawn.
    let most_pieces = (LINE_BOXES / lines.len().max(1)).clamp(1, PIECES as usize) as u32;
    for line in lines.iter().take(LINE_BOXES) {
        let way = Vec3::from_array([0, 1, 2].map(|i| (line.to[i] - line.from[i]) as f32));
        let length = way.length();
        let ends = [from_eye(line.from).dot(forward), from_eye(line.to).dot(forward)];
        if !length.is_finite() || length == 0.0 || (ends[0] < camera.near && ends[1] < camera.near) {
            continue;
        }
        let nearest = ends[0].min(ends[1]).max(camera.near);
        let pieces = ((length / (nearest * 0.25).max(0.5)).ceil() as u32).clamp(1, most_pieces);
        let turn = Quat::from_rotation_arc(Vec3::Z, way / length);
        for piece in 0..pieces {
            let middle = (f64::from(piece) + 0.5) / f64::from(pieces);
            let at = [0, 1, 2].map(|i| line.from[i] + (line.to[i] - line.from[i]) * middle);
            let depth = from_eye(at).dot(forward);
            if depth < camera.near {
                continue;
            }
            let thick = pixel(depth) * LINE;
            add(&mut out, at, turn, Vec3::new(thick, thick, length / pieces as f32 + thick), line.colour);
        }
    }
    let (across, above) = (right.normalize_or(Vec3::X), up.normalize_or(Vec3::Y));
    let facing = Quat::from_mat3(valkyrie_core::Mat3::from_cols(across, above, across.cross(above)));
    for note in notes {
        let away = from_eye(note.at);
        let depth = away.dot(forward);
        if depth.is_nan() || depth < camera.near {
            continue;
        }
        // Drawn small, just before the eye and in the same direction: the same on screen, and
        // nothing is in front of it.
        let near = camera.near * 2.0;
        let shrunk = (away * (near / depth)).to_array();
        let base = [0, 1, 2].map(|i| camera.position[i] + f64::from(shrunk[i]));
        let dot = pixel(near) * DOT;
        for (column, letter) in note.text.chars().take(LETTERS).enumerate() {
            // A letter is at most ten boxes.
            if out.len() + 10 > MOST_BOXES {
                break;
            }
            let dots = glyph(letter);
            for row in 0..5_u16 {
                let line = (dots >> (12 - 3 * row)) & 7;
                // Dots side by side are one box.
                let mut x = 0;
                while x < 3 {
                    let lit = |x: u16| x < 3 && line & (4 >> x) != 0;
                    if !lit(x) {
                        x += 1;
                        continue;
                    }
                    let mut end = x + 1;
                    while lit(end) {
                        end += 1;
                    }
                    let along = (column as f32 * 4.0 + f32::from(x + end) * 0.5) * dot;
                    let height = (4.5 - f32::from(row)) * dot;
                    let offset = (across * along + above * height).to_array();
                    let at = [0, 1, 2].map(|i| base[i] + f64::from(offset[i]));
                    add(&mut out, at, facing, Vec3::new(f32::from(end - x) * dot, dot, dot * 0.5), note.colour);
                    x = end;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eye() -> Camera {
        Camera::looking_at([0.0, 0.0, 10.0], [0.0; 3], 90.0)
    }

    fn cube() -> MeshId {
        let mut meshes = crate::Meshes::new();
        crate::Shapes::add_to(&mut meshes).unwrap().mesh(crate::Shape::Box)
    }

    #[test]
    fn a_line_is_as_wide_in_pixels_however_far_away() {
        let line = |z: f64| Line { from: [-1.0, 0.0, z], to: [1.0, 0.0, z], colour: [1.0; 3] };
        let near = boxes(&[line(0.0)], &[], &eye(), [200, 100], cube());
        let far = boxes(&[line(-90.0)], &[], &eye(), [200, 100], cube());
        // At 10 m with 90 degrees over 200 pixels, one pixel is 0.1 m.
        assert!((near[0].0.scale.x - 0.16).abs() < 1e-4, "{}", near[0].0.scale.x);
        assert!((far[0].0.scale.x - 1.6).abs() < 1e-3, "{}", far[0].0.scale.x);
        // Its pieces cover all of it, along x.
        let covered: f32 = near.iter().map(|b| b.0.scale.z - b.0.scale.x).sum();
        assert!((covered - 2.0).abs() < 1e-4);
        assert!((near[0].0.rotation * Vec3::Z).dot(Vec3::X) > 0.9999);
    }

    #[test]
    fn what_is_behind_the_eye_or_has_no_length_is_left_out() {
        let behind = Line { from: [0.0, 0.0, 20.0], to: [1.0, 0.0, 20.0], colour: [1.0; 3] };
        let point = Line { from: [0.0; 3], to: [0.0; 3], colour: [1.0; 3] };
        let note = Note { at: [0.0, 0.0, 30.0], text: "behind".into(), colour: [1.0; 3] };
        assert!(boxes(&[behind, point], &[note], &eye(), [200, 100], cube()).is_empty());
    }

    #[test]
    fn letters_face_the_eye_and_read_from_the_left() {
        let note = Note { at: [0.0; 3], text: "l".into(), colour: [1.0; 3] };
        let made = boxes(&[], &[note], &eye(), [200, 100], cube());
        // An L: one dot in each of four rows and a row of three at the bottom.
        assert_eq!(made.len(), 5);
        let bottom = made.iter().min_by(|a, b| a.0.position[1].total_cmp(&b.0.position[1])).unwrap();
        // Three dots of two pixels: 6 of the 200 pixels across 90 degrees, wherever it is drawn.
        let depth = 10.0 - bottom.0.position[2] as f32;
        assert!((bottom.0.scale.x / depth - 0.06).abs() < 1e-4, "{}", bottom.0.scale.x);
        // Before anything that could be in the way.
        assert!(depth < 0.25, "{depth}");
        assert!(made.iter().all(|b| b.0.position[0] >= 0.0 && b.0.position[1] >= 0.0));
    }

    #[test]
    fn however_much_is_drawn_the_boxes_fit_the_card() {
        // Long lines past the eye would each be cut into the most pieces.
        let long = Line { from: [0.0, -1.0, 100.0], to: [0.0, -1.0, -100.0], colour: [1.0; 3] };
        let made = boxes(&vec![long; 20_000], &[], &eye(), [200, 100], cube());
        assert!(made.len() <= MOST_BOXES && made.len() >= 20_000, "{}", made.len());
        let note = Note { at: [0.0; 3], text: "#".repeat(80), colour: [1.0; 3] };
        let made = boxes(&[], &vec![note; 2_000], &eye(), [200, 100], cube());
        assert!(made.len() <= MOST_BOXES, "{}", made.len());
    }
}
