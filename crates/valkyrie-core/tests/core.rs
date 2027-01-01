//! What the core promises: published random sequences, exact round trips and no drift.

use std::time::Duration;
use valkyrie_core::{Clock, Error, Hasher64, IdSource, Origin, Rng, SplitMix64, StableId, ThreadPool, WorldPos};

#[test]
fn splitmix_matches_the_published_values() {
    let mut split = SplitMix64(0);
    let expected = [
        0xe220_a839_7b1d_cdaf,
        0x6e78_9e6a_a1b9_65f4,
        0x06c4_5d18_8009_454f,
        0xf88b_b8a8_724c_81ec,
        0x1b39_896a_51a8_749b,
    ];
    for value in expected {
        assert_eq!(split.next_u64(), value);
    }
}

#[test]
fn xoshiro_matches_the_published_values() {
    let mut rng = Rng::from_state([1, 2, 3, 4]);
    let expected: [u64; 10] = [
        11520,
        0,
        1_509_978_240,
        1_215_971_899_390_074_240,
        1_216_172_134_540_287_360,
        607_988_272_756_665_600,
        16_172_922_978_634_559_625,
        8_476_171_486_693_032_832,
        10_595_114_339_597_558_777,
        2_904_607_092_377_533_576,
    ];
    for value in expected {
        assert_eq!(rng.next_u64(), value);
    }
}

#[test]
fn the_same_seed_gives_the_same_ten_thousand_numbers() {
    let draw = |mut rng: Rng| (0..10_000).map(|_| rng.next_u64()).collect::<Vec<_>>();
    assert_eq!(draw(Rng::stream(5, "a")), draw(Rng::stream(5, "a")));
    assert_ne!(draw(Rng::stream(5, "a")), draw(Rng::stream(5, "b")));
    assert_ne!(draw(Rng::stream(5, "a")), draw(Rng::stream(6, "a")));
    let mut digest = Hasher64::new();
    for value in draw(Rng::from_seed(1)) {
        digest.write_u64(value);
    }
    // Fixed once. A change here breaks every saved replay.
    assert_eq!(digest.finish(), 2_697_959_437_362_930_071);
}

#[test]
fn ranges_stay_inside_and_reach_every_value() {
    let mut rng = Rng::from_seed(3);
    let mut seen = [false; 5];
    for _ in 0..1_000 {
        let n = rng.range_u32(10, 15);
        seen[(n - 10) as usize] = true;
        let f = rng.unit_f32();
        assert!((0.0..1.0).contains(&f));
        assert!((0.0..1.0).contains(&rng.unit_f64()));
    }
    assert_eq!(seen, [true; 5]);
    assert_eq!(rng.range_u32(4, 4), 4);
}

#[test]
fn ids_are_16_hex_digits_and_do_not_repeat() {
    for bad in ["", "3f2a", "3F2A91C07BE4D815", "3f2a91c07be4d815 ", "+f2a91c07be4d815", "zzzzzzzzzzzzzzzz"] {
        assert_eq!(bad.parse::<StableId>().unwrap_err().code(), "core.bad_id", "{bad:?}");
    }
    let mut source = IdSource::new(1);
    let mut ids: Vec<StableId> = (0..100_000).map(|_| source.next_id()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 100_000);
    let copy = StableId::new(7);
    assert_eq!(copy.derive(StableId::new(9)), copy.derive(StableId::new(9)));
    assert_ne!(copy.derive(StableId::new(9)), StableId::new(8).derive(StableId::new(9)));
}

#[test]
fn local_positions_round_trip_exactly() {
    let mut rng = Rng::from_seed(11);
    for _ in 0..100_000 {
        let origin = Origin::near(WorldPos::new(
            f64::from(rng.range_f32(-1.0e6, 1.0e6)),
            f64::from(rng.range_f32(-1.0e4, 1.0e4)),
            f64::from(rng.range_f32(-1.0e6, 1.0e6)),
        ));
        let size = [0.001, 1.0, 100.0, 5_000.0][rng.range_u32(0, 4) as usize];
        let local = [(); 3].map(|()| {
            let v = rng.range_f32(1.0, 2.0) * size;
            if rng.next_u32() & 1 == 0 { v } else { -v }
        });
        assert_eq!(WorldPos::from_local(origin, local).to_local(origin), local, "{origin:?}");
    }
}

#[test]
fn an_hour_of_uneven_frames_loses_no_time() {
    let mut clock = Clock::new(60).unwrap();
    let mut rng = Rng::from_seed(2);
    let (mut passed, mut steps) = (Duration::ZERO, 0u64);
    while passed < Duration::from_secs(3600) {
        let frame = Duration::from_nanos(u64::from(rng.range_u32(1_000_000, 40_000_000)));
        passed += frame;
        let run = clock.advance(frame);
        assert_eq!(run.dropped, Duration::ZERO);
        steps += u64::from(run.steps);
    }
    assert_eq!(u128::from(steps), passed.as_nanos() * 60 / 1_000_000_000);
    assert!(Clock::new(0).is_err() && Clock::new(1001).is_err());
}

#[test]
fn errors_say_where_and_how_to_fix() {
    let error = Error::new("test.thing", "broke", "mend it").with_entity(StableId::new(5));
    assert!(error.file().ends_with("tests/core.rs"), "{}", error.file());
    let text = error.to_string();
    for part in ["test.thing", "broke", "mend it", "0000000000000005", "core.rs"] {
        assert!(text.contains(part), "{part} missing from {text}");
    }
    let json: serde_json::Value = serde_json::from_str(&error.to_json()).unwrap();
    assert_eq!(json["code"], "test.thing");
    assert_eq!(json["entity"], "0000000000000005");
}

#[test]
fn results_keep_their_order_on_any_number_of_threads() {
    let items: Vec<u32> = (0..10_000).collect();
    for threads in [1, 8, 16] {
        let pool = ThreadPool::new(threads).unwrap();
        assert_eq!(pool.threads(), threads);
        assert_eq!(pool.map(items.clone(), |n| n + 1), (1..=10_000).collect::<Vec<_>>());
    }
    assert!(ThreadPool::new(0).is_err());
}

#[test]
fn a_patch_crosses_from_game_code_as_it_was() {
    use valkyrie_core::abi::{Reader, Writer};
    use valkyrie_core::{Drawing, Mark};
    let mark =
        Mark::Patch { from: [1.0, 2.0, 3.0], to: [4.0, 5.0, 6.0], normal: [0.0, 1.0, 0.0], width: 0.25, cover: 0.5 };
    let shape = valkyrie_core::DecalShape::Splat;
    let decal = Mark::Decal { at: [1.0, 2.0, 3.0], normal: [0.0, 0.0, 1.0], size: 0.3, turn: 1.5, shape, cover: 0.9 };
    for mark in [mark, decal] {
        let drawn = Drawing { mark, colour: [0.1, 0.2, 0.3], ticks: 7 };
        assert!(drawn.finite());
        let mut bytes = Writer::default();
        drawn.encode(&mut bytes);
        assert_eq!(Drawing::decode(&mut Reader::new(&bytes.0)).unwrap(), drawn);
    }
}
