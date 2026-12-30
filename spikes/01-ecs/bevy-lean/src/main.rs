use bevy_ecs as ecs;
use bevy_tasks as ecs_tasks;

#[path = "../../shared/bevy_sim.rs"]
mod sim;

fn main() {
    sim::run("bevy-lean");
}
