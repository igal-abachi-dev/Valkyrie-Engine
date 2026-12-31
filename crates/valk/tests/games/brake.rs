//! The brake example of PLAN.md 4.7: cars that drive themselves and stop short of what is
//! ahead of them. Each needs an `Autopilot` and a `RayProbe` looking forward.

use valkyrie_game::{Query, component, game, system};

/// Drives itself.
#[component]
struct Autopilot {
    /// Stop with at least this much left to what is ahead, from the middle of the car.
    #[field(units = "m", min = 0.0, default = 5.0)]
    margin: f32,
    /// The accelerator while the way is clear.
    #[field(units = "1", min = 0.0, max = 1.0, default = 0.5)]
    throttle: f32,
}

#[component(engine = "RayProbe")]
struct Ahead {
    distance: f32,
}

#[component(engine = "Velocity")]
struct Speed {
    linear: [f32; 3],
}

#[component(engine = "VehicleInput")]
struct Pedals {
    throttle: f32,
    brake: f32,
}

/// How hard a car is taken to brake, m/s^2.
const BRAKING: f32 = 6.0;

#[system(stage = "game")]
fn brake_for_obstacles(cars: Query<(&Autopilot, &Speed, &Ahead, &mut Pedals)>) {
    for (pilot, speed, ahead, pedals) in cars {
        let [x, y, z] = speed.linear;
        let stopping = (x * x + y * y + z * z) / (2.0 * BRAKING);
        let close = ahead.distance - pilot.margin < stopping;
        pedals.throttle = if close { 0.0 } else { pilot.throttle };
        pedals.brake = if close { 1.0 } else { 0.0 };
    }
}

game! {
    components: [Autopilot],
    systems: [brake_for_obstacles],
}
