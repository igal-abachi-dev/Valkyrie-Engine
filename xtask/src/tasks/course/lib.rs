//! A driving course: the player steers a car over ramps to a finish line, against the clock.

use valkyrie_game::{Actions, Events, Id, Query, Time, TriggerEvent, component, game, system};

/// The state of the run, on one entity.
#[component]
struct Course {
    /// Since the start; stops at the finish.
    #[field(units = "s")]
    time: f32,
    /// The car has crossed the finish line.
    finished: bool,
}

/// A loose thing to drive around.
#[component]
struct Cone {}

/// Something to drive over.
#[component]
struct Ramp {}

/// The finish line's trigger.
#[component]
struct Finish {}

#[component(engine = "VehicleInput")]
struct Pedals {
    throttle: f32,
    brake: f32,
    steer: f32,
}

#[system]
fn drive(cars: Query<&mut Pedals>, actions: Actions) {
    for pedals in cars {
        pedals.throttle = actions.value("accelerate");
        pedals.brake = actions.value("brake");
        pedals.steer = actions.value("steer");
    }
}

#[system]
fn clock(courses: Query<&mut Course>, time: Time) {
    for course in courses {
        if !course.finished {
            course.time += time.step_seconds;
        }
    }
}

#[system(stage = "post_physics")]
fn finish(courses: Query<&mut Course>, lines: Query<(Id, &Finish)>, events: Events<TriggerEvent>) {
    let crossed = lines.into_iter().any(|(line, _)| events.read().iter().any(|e| e.entered && e.trigger == line));
    for course in courses {
        course.finished |= crossed;
    }
}

game! {
    components: [Course, Cone, Ramp, Finish],
    systems: [drive, clock, finish],
}
