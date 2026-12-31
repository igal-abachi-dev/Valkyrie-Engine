//! One cart that rolls forward while `accelerate` is held.

use valkyrie_game::{Actions, Query, Time, Tuning, component, game, system};

/// Rolls along z.
#[component]
struct Cart {
    /// How far it has come.
    #[field(units = "m")]
    travelled: f64,
}

/// The part of the engine's `Transform` this game uses.
#[component(engine = "Transform")]
struct Place {
    position: [f64; 3],
}

#[system]
fn drive(carts: Query<(&mut Cart, &mut Place)>, actions: Actions, tuning: Tuning, time: Time) {
    let step = f64::from(actions.value("accelerate") * tuning.get("cart_speed") * time.step_seconds);
    for (cart, place) in carts {
        place.position[2] += step;
        cart.travelled += step;
    }
}

game! {
    components: [Cart],
    systems: [drive],
}
