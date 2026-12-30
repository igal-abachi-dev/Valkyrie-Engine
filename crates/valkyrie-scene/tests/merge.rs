//! Two agents edit one scene. The 800 cases of spike 7, with the expected result built from
//! the edits themselves, and patches that refuse to overwrite unseen work.

use valkyrie_core::{Rng, StableId};
use valkyrie_scene::{Block, Document, Path, Raw, diff, merge};

const FIELDS: [&str; 6] =
    ["Info.name", "Transform.position", "Transform.rotation", "Transform.scale", "Mesh.asset", "Body.mass"];
const EXTRA: [&str; 3] = ["Light.lumens", "Script.module", "Audio.clip"];

fn value(rng: &mut Rng) -> Raw {
    // Every value is new, so two edits never agree by chance.
    Raw::Word(format!("{}", rng.next_u64()))
}

fn new_entity(rng: &mut Rng) -> (Path, Block) {
    let mut block = Block::default();
    for field in FIELDS {
        block.set(field, Some(value(rng)));
    }
    (Path::of(StableId::new(rng.next_u64() | 1)), block)
}

fn scene(rng: &mut Rng) -> Document {
    Document { entities: (0..40).map(|_| new_entity(rng)).collect(), ..Document::default() }
}

#[derive(Clone)]
enum Edit {
    Set(Path, &'static str, Raw),
    Add(Path, Block),
    Delete(Path),
}

fn run(scene: &mut Document, edit: &Edit) {
    match edit {
        Edit::Set(at, field, value) => {
            if let Some(block) = scene.entities.get_mut(at) {
                block.set(field, Some(value.clone()));
            }
        }
        Edit::Add(at, block) => drop(scene.entities.insert(at.clone(), block.clone())),
        Edit::Delete(at) => drop(scene.entities.remove(at)),
    }
}

fn pick<T: Copy>(rng: &mut Rng, from: &[T]) -> T {
    from[rng.range_u32(0, from.len() as u32) as usize]
}

/// Two different ones.
fn pick_two<T: Copy + PartialEq>(rng: &mut Rng, from: &[T]) -> (T, T) {
    let a = pick(rng, from);
    loop {
        let b = pick(rng, from);
        if a != b {
            return (a, b);
        }
    }
}

/// One edit for each side, and whether they conflict.
fn scenario(number: usize, rng: &mut Rng, base: &Document) -> (Edit, Edit, bool) {
    let ids: Vec<usize> = (0..base.entities.len()).collect();
    let at = |i: usize| base.entities.keys().nth(i).unwrap().clone();
    let set = |rng: &mut Rng, i: usize, field| Edit::Set(at(i), field, value(rng));
    match number {
        // Same entity, different fields.
        0 => {
            let (i, (f, g)) = (pick(rng, &ids), pick_two(rng, &FIELDS));
            (set(rng, i, f), set(rng, i, g), false)
        }
        // Neighbouring entities.
        1 => {
            let i = rng.range_u32(0, 39) as usize;
            let (f, g) = (pick(rng, &FIELDS), pick(rng, &FIELDS));
            (set(rng, i, f), set(rng, i + 1, g), false)
        }
        // Entities anywhere.
        2 => {
            let (i, k) = pick_two(rng, &ids);
            let (f, g) = (pick(rng, &FIELDS), pick(rng, &FIELDS));
            (set(rng, i, f), set(rng, k, g), false)
        }
        // Both add an entity.
        3 => {
            let (a, b) = (new_entity(rng), new_entity(rng));
            (Edit::Add(a.0, a.1), Edit::Add(b.0, b.1), false)
        }
        // Both add a different component to one entity.
        4 => {
            let (i, (f, g)) = (pick(rng, &ids), pick_two(rng, &EXTRA));
            (set(rng, i, f), set(rng, i, g), false)
        }
        // One deletes, the other edits another entity.
        5 => {
            let (i, k) = pick_two(rng, &ids);
            let f = pick(rng, &FIELDS);
            (Edit::Delete(at(i)), set(rng, k, f), false)
        }
        // One deletes what the other edits.
        6 => {
            let (i, f) = (pick(rng, &ids), pick(rng, &FIELDS));
            (Edit::Delete(at(i)), set(rng, i, f), true)
        }
        // Both change one field.
        _ => {
            let (i, f) = (pick(rng, &ids), pick(rng, &FIELDS));
            (set(rng, i, f), set(rng, i, f), true)
        }
    }
}

#[test]
fn all_800_merge_cases_give_the_expected_scene() {
    let mut rng = Rng::from_seed(7);
    let mut passed = 0;
    for number in 0..8 {
        for case in 0..100 {
            let base = scene(&mut rng);
            let (first, second, conflicting) = scenario(number, &mut rng, &base);
            let (mut ours, mut theirs) = (base.clone(), base.clone());
            run(&mut ours, &first);
            run(&mut theirs, &second);
            // Through the file format, as two agents would.
            let read = |d: &Document| Document::parse("merge.valk", &d.to_text()).unwrap();
            let merged = merge(&read(&base), &read(&ours), &read(&theirs));

            assert_eq!(!merged.conflicts.is_empty(), conflicting, "case {number}/{case}: {:?}", merged.conflicts);
            let mut expected = base.clone();
            run(&mut expected, &first);
            run(&mut expected, &second);
            if conflicting {
                // Our side stands, and nothing that was edited is thrown away.
                expected = if number == 6 { theirs.clone() } else { ours.clone() };
            }
            assert_eq!(merged.document, expected, "case {number}/{case}");
            if conflicting && number == 7 {
                let conflict = &merged.conflicts[0];
                assert!(conflict.to_string().contains("ours") && conflict.ours != conflict.theirs);
            }
            passed += 1;
        }
    }
    assert_eq!(passed, 800);
}

#[test]
fn a_patch_checks_first_and_refuses_what_it_has_not_seen() {
    let mut rng = Rng::from_seed(9);
    let base = scene(&mut rng);
    let mut edited = base.clone();
    let paths: Vec<Path> = base.entities.keys().cloned().collect();
    let (added, block) = new_entity(&mut rng);
    for edit in [
        Edit::Set(paths[0].clone(), "Body.mass", value(&mut rng)),
        Edit::Set(paths[0].clone(), "Audio.clip", value(&mut rng)),
        Edit::Delete(paths[1].clone()),
        Edit::Add(added, block),
    ] {
        run(&mut edited, &edit);
    }
    let patch = diff(&base, &edited);
    assert_eq!(patch.changes.len(), 4);
    assert!(diff(&base, &base).changes.is_empty());

    let mut scene = base.clone();
    assert!(patch.check(&scene).is_ok());
    assert_eq!(scene, base, "checking changes nothing");
    patch.apply(&mut scene).unwrap();
    assert_eq!(scene, edited);

    // Someone else changed one of the fields first: nothing at all is applied.
    let mut other = base.clone();
    run(&mut other, &Edit::Set(paths[0].clone(), "Body.mass", Raw::Word("5".into())));
    let before = other.clone();
    let errors = patch.apply(&mut other).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message().contains("is now 5"), "{}", errors[0]);
    assert_eq!(other, before);

    // Work on another field is no obstacle.
    let mut unrelated = base.clone();
    run(&mut unrelated, &Edit::Set(paths[2].clone(), "Body.mass", Raw::Word("5".into())));
    patch.apply(&mut unrelated).unwrap();

    // With a revision the whole scene must be as it was.
    let mut strict = patch.clone();
    strict.revision = Some(base.revision());
    assert!(strict.check(&base).is_ok());
    let mut unrelated = base.clone();
    run(&mut unrelated, &Edit::Set(paths[2].clone(), "Body.mass", Raw::Word("5".into())));
    assert!(strict.check(&unrelated).unwrap_err()[0].message().contains("revision"));
}
