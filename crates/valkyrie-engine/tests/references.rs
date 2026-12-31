//! Pictures that were accepted, in `tests/images/`, against what is drawn now. A difference
//! leaves the new picture and the difference beside the build, never in the repository.
//! `cargo xtask pictures --accept` writes the references anew.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use valkyrie_engine::{Camera, Empty, Engine, Image, Look, SceneSource, Settings, Shot};
use valkyrie_render::{Comparison, Tolerance, compare};

fn images() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/images")
}

fn room(edit: impl Fn(String) -> String) -> Engine {
    let mut scene = SceneSource::read(&images().join("room.valk")).unwrap();
    scene.text = edit(scene.text);
    Engine::start(Settings { scene: Some(scene), ..Settings::default() }, Arc::new(Empty)).unwrap()
}

/// Every accepted picture: its name, where it is looked from and what it shows.
fn shots() -> [(&'static str, Shot); 3] {
    let camera = Camera::looking_at([1.0, 4.0, 7.5], [0.0, 0.8, -1.0], 65.0);
    let of = |look| Shot { camera: Some(camera), size: [480, 270], look, show: Vec::new() };
    [("room-lit", of(Look::Lit)), ("room-normal", of(Look::Normal)), ("room-depth", of(Look::Depth))]
}

fn draw(engine: &mut Engine, shot: &Shot) -> Image {
    engine.capture(shot).unwrap().capture.image
}

/// Compares with the accepted picture, and leaves both new pictures where they can be seen.
fn against_reference(name: &str, found: &Image) -> Comparison {
    let path = images().join(format!("{name}.png"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}; accept the pictures first", path.display()));
    let expected = Image::from_png(&bytes).unwrap();
    let result = compare(&expected, found, Tolerance::default()).unwrap();
    if !result.same {
        let out = Path::new(env!("CARGO_TARGET_TMPDIR"));
        std::fs::write(out.join(format!("{name}.png")), found.to_png()).unwrap();
        std::fs::write(out.join(format!("{name}-difference.png")), result.difference.to_png()).unwrap();
    }
    result
}

#[test]
fn the_pictures_are_as_accepted() {
    let mut engine = room(|text| text);
    let mut wrong = Vec::new();
    for (name, shot) in shots() {
        let found = draw(&mut engine, &shot);
        if std::env::var("VALKYRIE_ACCEPT_PICTURES").is_ok_and(|v| v == "1") {
            std::fs::write(images().join(format!("{name}.png")), found.to_png()).unwrap();
        }
        let result = against_reference(name, &found);
        if !result.same {
            let Comparison { share, largest, worst, worst_share, .. } = result;
            wrong.push(format!(
                "{name}: {share} of the pixels differ by up to {largest}; worst {worst:?} {worst_share}"
            ));
        }
    }
    let out = env!("CARGO_TARGET_TMPDIR");
    assert!(
        wrong.is_empty(),
        "{wrong:#?}\nthe new pictures and differences are in {out}; if the change is meant, `cargo xtask pictures --accept`"
    );
}

#[test]
fn a_moved_wall_is_noticed_and_two_equal_runs_are_not() {
    let [(_, shot), ..] = shots();
    let first = draw(&mut room(|text| text), &shot);
    let again = draw(&mut room(|text| text), &shot);
    let noise = compare(&first, &again, Tolerance::default()).unwrap();
    assert_eq!((noise.same, noise.share, noise.largest), (true, 0.0, 0));

    // A quarter of a metre to the side.
    let mut moved = room(|text| text.replace("[0, 1.5, -5]", "[0.25, 1.5, -5]"));
    let found = compare(&first, &draw(&mut moved, &shot), Tolerance::default()).unwrap();
    assert!(!found.same, "share {} worst {}", found.share, found.worst_share);
}
