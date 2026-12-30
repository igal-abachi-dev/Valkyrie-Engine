//! The file format: the same bytes back, numbers bit for bit, every mistake named, and no
//! crash on broken text.

mod common;

use common::*;
use std::collections::BTreeMap;
use valkyrie_core::Rng;
use valkyrie_ecs::{Value, World};
use valkyrie_scene::{Document, Raw, Upgrades, load, save};

const SCENE: &str = "valk 1\n\n\
use Body 2\n\n\
entity 0000000000000001\n\n\
\x20 Body.bounce = 0.1\n\n\
\x20 Body.mass = 1200.0\n\n\
\x20 Mesh.asset = \"cars/\\\"big\\\"\\n\\u{1}שלום\"\n\n\
\x20 Mesh.materials = [3, 1, 4]\n\n\
\x20 Mesh.visible = true\n\n\
\x20 Parked\n\n\
\x20 Transform.position = [412.5, 0.0, -88.25]\n\n\
\x20 Transform.rotation = [0.0, 0.0, 0.0, 1.0]\n\n\
\x20 Transform.scale = [1.0, 1.0, 1.0]\n\n\
entity 0000000000000002\n\n\
\x20 Light.count = 18446744073709551615\n\n\
\x20 Light.lumens = inf\n\n\
\x20 Light.precise = -0.0\n\n\
\x20 Light.whole = [-9223372036854775808, 9223372036854775807]\n\n\
\x20 Parent.entity = @0000000000000001\n\n";

#[test]
fn load_and_save_gives_the_same_bytes() {
    assert_eq!(parse(SCENE).to_text(), SCENE, "parse and write");
    let none = BTreeMap::new();
    let world = loaded(SCENE, &none);
    assert_eq!(save(&world, &none, &Upgrades::default()).unwrap().to_text(), SCENE, "through the World");
    let windows = format!("\u{feff}{}", SCENE.replace('\n', "\r\n"));
    assert_eq!(parse(&windows).to_text(), SCENE, "a BOM and Windows line ends are accepted");
}

#[test]
fn the_writer_does_not_depend_on_the_order_of_the_file() {
    let shuffled = "valk 1\nentity 0000000000000002\n  Parked\nentity 0000000000000001\n  Parked\n  Body.mass = 2\n";
    let tidy =
        "valk 1\n\nentity 0000000000000001\n\n  Body.mass = 2\n\n  Parked\n\nentity 0000000000000002\n\n  Parked\n\n";
    assert_eq!(parse(shuffled).to_text(), tidy);
}

#[test]
fn every_float_reads_back_to_the_same_bits() {
    let mut rng = Rng::from_seed(4);
    let mut world = world();
    let special32 = [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.0, f32::MIN_POSITIVE, 1e-45, f32::MAX];
    let mut wanted = Vec::new();
    for i in 0..3000u64 {
        let lumens = special32.get(i as usize).copied().unwrap_or_else(|| f32::from_bits(rng.next_u32()));
        let precise = if i == 0 { f64::from_bits(0x7ff8_0000_0000_0123) } else { f64::from_bits(rng.next_u64()) };
        let light = Light { lumens, precise, ..Light::default() };
        world.spawn_with_id(id(i + 1), (light,)).unwrap();
        wanted.push(light);
    }
    let none = BTreeMap::new();
    let text = save(&world, &none, &Upgrades::default()).unwrap().to_text();
    let mut back = World::new(1);
    back.register::<Light>().unwrap();
    // Ranges do not allow negative lumens, so read the values without checking them.
    let document = parse(&text);
    for (i, light) in wanted.iter().enumerate() {
        let block = &document.entities[&valkyrie_scene::Path::of(id(i as u64 + 1))];
        let Some(Raw::Word(lumens)) = block.value("Light.lumens") else { panic!() };
        let Some(Raw::Word(precise)) = block.value("Light.precise") else { panic!() };
        let lumens = match lumens.strip_prefix("nan:0x") {
            Some(bits) => u32::from_str_radix(bits, 16).unwrap(),
            None => lumens.parse::<f32>().unwrap().to_bits(),
        };
        let precise = match precise.strip_prefix("nan:0x") {
            Some(bits) => u64::from_str_radix(bits, 16).unwrap(),
            None => precise.parse::<f64>().unwrap().to_bits(),
        };
        assert_eq!(lumens, light.lumens.to_bits(), "{text}");
        assert_eq!(precise, light.precise.to_bits());
    }
}

/// Each file in `tests/broken` has an entry here: the line of every mistake and a word its
/// message must hold.
#[test]
fn every_broken_file_names_the_right_line_and_field() {
    let cases: &[(&str, &[(u32, &str)])] = &[
        ("no_header", &[(1, "valk 1")]),
        ("newer_format", &[(1, "format 2")]),
        ("syntax", &[(5, "entry"), (7, "Body.mass"), (9, "no closing quote"), (11, "unexpected")]),
        ("duplicates", &[(7, "`Body.mass` is written twice"), (9, "appears twice")]),
        ("conflict", &[(5, "merge conflict"), (7, "merge conflict"), (9, "merge conflict")]),
        ("bad_header", &[(3, "not an entity ID"), (7, "cannot read `rubbish`")]),
        ("unknown_component", &[(5, "Bodyy")]),
        ("unknown_field", &[(5, "Body` has no field `mas")]),
        ("wrong_type", &[(5, "Body.mass"), (7, "Mesh.visible"), (9, "Transform.position"), (11, "Light.count")]),
        ("out_of_range", &[(5, "range of `bounce`")]),
        ("too_large", &[(5, "Body.mass")]),
        ("parents", &[(5, "no parent 00000000000000ff"), (11, "loop"), (17, "loop")]),
    ];
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/broken");
    // The samples have no `use` lines, so their data counts as version 1.
    let mut upgrades = Upgrades::default();
    upgrades.add("Body", 1, |_| {});
    let mut seen = 0;
    for (name, expected) in cases {
        let text = std::fs::read_to_string(folder.join(format!("{name}.valk"))).unwrap();
        let file = format!("{name}.valk");
        let mut world = world();
        let none = BTreeMap::new();
        let errors = match Document::parse(&file, &text) {
            Err(errors) => errors,
            Ok(document) => load(&mut world, &document, &none, &upgrades).expect_err(name),
        };
        assert!(world.is_empty(), "{name}: nothing may be created");
        let found: Vec<(u32, String)> = errors.iter().map(|e| (e.line(), e.to_string())).collect();
        assert_eq!(found.len(), expected.len(), "{name}: {found:#?}");
        for ((line, message), (expected_line, word)) in found.iter().zip(*expected) {
            assert_eq!(line, expected_line, "{name}: {message}");
            assert!(message.contains(word), "{name}: `{word}` missing from {message}");
            assert!(message.contains(&file), "{name}: {message}");
        }
        seen += 1;
    }
    assert_eq!(seen, std::fs::read_dir(folder).unwrap().count(), "a sample without a test");
}

#[test]
fn an_unknown_component_suggests_the_nearest_name() {
    let mut world = world();
    let document = parse("valk 1\nentity 0000000000000001\n  Bodyy.mass = 1.0\n");
    let errors = load(&mut world, &document, &BTreeMap::new(), &Upgrades::default()).unwrap_err();
    assert_eq!(errors[0].fix(), "did you mean `Body`?");
}

#[test]
fn old_data_is_upgraded_in_scenes_and_prefabs() {
    let mut upgrades = Upgrades::default();
    upgrades.add("Body", 1, |fields| {
        if let Some(value) = fields.remove("weight") {
            fields.insert("mass".into(), value);
        }
    });
    let old = prefabs(&[("rock", "valk 1\nentity 0000000000000001\n  Body.weight = 7.0\n")]);
    let text = "valk 1\nentity 0000000000000002\n  Body.weight = 3.0\nentity 0000000000000003\n  prefab = \"rock\"\n";
    let mut world = world();
    load(&mut world, &parse(text), &old, &upgrades).unwrap();
    let mass = |n| world.get::<Body>(world.entity(id(n)).unwrap()).unwrap().mass;
    assert_eq!((mass(2), mass(3)), (3.0, 7.0));
    let saved = save(&world, &old, &upgrades).unwrap().to_text();
    assert!(saved.contains("use Body 2") && saved.contains("Body.mass = 3.0"), "{saved}");
    assert!(!saved.contains("weight"), "{saved}");

    let mut fresh = common::world();
    let errors = load(&mut fresh, &parse(text), &old, &Upgrades::default()).unwrap_err();
    assert_eq!(errors[0].code(), "scene.no_upgrade");
    let newer = parse("valk 1\nuse Body 9\nentity 0000000000000001\n  Body.mass = 1.0\n");
    let errors = load(&mut fresh, &newer, &old, &upgrades).unwrap_err();
    assert_eq!(errors[0].code(), "scene.newer_data");
}

/// A thousand broken variants of a good file and as much pure noise: errors, never a crash.
#[test]
fn broken_and_random_text_never_crashes_the_reader() {
    let mut rng = Rng::from_seed(8);
    let pieces = [
        "valk 1",
        "\n",
        "  ",
        "entity ",
        "=",
        "\"",
        "[",
        "]",
        "@",
        "\\",
        "u{",
        "}",
        ".",
        "-",
        "/",
        "nan:0x",
        "1e999",
        "Body.mass",
        "prefab",
        "use ",
        "#",
        "<<<<<<<",
        "\u{feff}",
        "é",
        "0000000000000001",
        ",",
    ];
    let mut world = world();
    let none = BTreeMap::new();
    for round in 0..4000 {
        let text = if round % 2 == 0 {
            let mut bytes = SCENE.as_bytes().to_vec();
            for _ in 0..rng.range_u32(1, 8) {
                if bytes.is_empty() {
                    break;
                }
                let at = rng.range_u32(0, bytes.len() as u32) as usize;
                match rng.range_u32(0, 4) {
                    0 => bytes[at] = rng.next_u32() as u8,
                    1 => drop(bytes.drain(at..(at + rng.range_u32(1, 30) as usize).min(bytes.len()))),
                    2 => bytes.truncate(at.max(1)),
                    _ => {
                        let piece = pieces[rng.range_u32(0, pieces.len() as u32) as usize];
                        bytes.splice(at..at, piece.bytes());
                    }
                }
            }
            String::from_utf8_lossy(&bytes).into_owned()
        } else {
            (0..rng.range_u32(0, 60)).map(|_| pieces[rng.range_u32(0, pieces.len() as u32) as usize]).collect()
        };
        if let Ok(document) = Document::parse("fuzz.valk", &text) {
            // What parses must write and parse back to itself, and loading must not crash.
            let again = Document::parse("fuzz.valk", &document.to_text()).expect("own output");
            assert_eq!(again, document, "{text:?}");
            if load(&mut world, &document, &none, &Upgrades::default()).is_ok() {
                world = common::world();
            }
        }
    }
    let deep = format!("valk 1\nentity 0000000000000001\n  A.b = {}\n", "[".repeat(100_000));
    assert!(Document::parse("deep.valk", &deep).is_err());
}

#[test]
fn values_keep_their_text_and_world_values_their_type() {
    let document = parse("valk 1\nentity 0000000000000001\n  Body.mass = 1.50\n");
    assert!(document.to_text().contains("Body.mass = 1.50\n"));
    assert_eq!(Raw::from(&Value::F32(1.5)).to_string(), "1.5");
}
