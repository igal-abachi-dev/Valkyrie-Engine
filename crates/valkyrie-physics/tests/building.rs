//! The building of spike 13 with its truck: it breaks the same way on any number of threads,
//! its people do not come apart, and nothing gives way before something hits it.

mod town;

use town::*;

#[test]
fn the_building_stands_until_it_is_hit() {
    let mut e = town(8, Vehicle::None);
    assert!(welds(&e) >= 660, "{} welds", welds(&e));
    e.step(180).unwrap();
    assert_eq!((broken_welds(&e), loose(&e).0), (0, 0));
}

#[test]
fn the_truck_breaks_the_same_welds_on_1_and_8_threads() {
    let (mut one, mut eight) = (town(1, Vehicle::Truck), town(8, Vehicle::Truck));
    let mut worst = 0.0f64;
    for tick in 0..150 {
        one.tick().unwrap();
        eight.tick().unwrap();
        assert_eq!(one.world().state_hash(), eight.world().state_hash(), "tick {tick}");
        worst = worst.max(stretch(&eight));
    }
    let (free, all) = loose(&eight);
    assert_eq!(broken_welds(&one), broken_welds(&eight));
    assert!(broken_welds(&eight) >= 10, "only {} welds broke", broken_welds(&eight));
    println!("welds broken {}, limbs let go {}, worst stretch {worst} m", broken_welds(&eight), loose_limbs(&eight));
    assert!(free > 0 && free < all, "{free} of {all} pieces are loose");
    assert!(loose_limbs(&eight) >= 5, "only {} limbs were let go", loose_limbs(&eight));
    assert!(worst <= 0.04, "a ragdoll stretched {worst} m");
}
