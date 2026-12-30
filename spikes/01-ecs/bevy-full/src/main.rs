use bevy::ecs;
use bevy::tasks as ecs_tasks;

#[path = "../../shared/bevy_sim.rs"]
mod sim;

fn main() {
    // Touch the whole engine the way a game would, so link time is honest.
    if std::env::args().any(|a| a == "--app") {
        bevy::app::App::new().add_plugins(bevy::DefaultPlugins).run();
        return;
    }
    sim::run("bevy-full");
}
