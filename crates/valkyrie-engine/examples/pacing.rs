//! Do the simulation and the drawing run side by side? Each gets a load of a chosen size, and
//! the time from frame to frame and from a press to the picture are measured. No window:
//! "shown" is when the card has finished the picture.
//!
//! ```text
//! cargo run --release -p valkyrie-engine --example pacing
//! ```

#[cfg(windows)]
mod pacing {
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};
    use valkyrie_ecs::{Query, Schedule, World};
    use valkyrie_engine::{Engine, Game, Live, Model, Settings, Viewpoint};
    use valkyrie_gpu::{BufferDesc, Gpu, Profile, Shaders, State};
    use valkyrie_render::{Blender, Camera, Executor, Geometry, Graph, Meshes, Shapes, Visibility};
    use valkyrie_scene::Transform;

    /// A game whose every tick takes `cost`, and whose boxes all move.
    struct Busy {
        cost: Duration,
    }

    impl Game for Busy {
        fn name(&self) -> &str {
            "busy"
        }

        fn register(&self, _: &mut World) -> valkyrie_core::Result<()> {
            Ok(())
        }

        fn systems(&self, schedule: &mut Schedule) {
            let cost = self.cost;
            schedule.add("busy", move |mut boxes: Query<(&mut Transform, &Model)>| {
                let start = Instant::now();
                boxes.for_each_page(|(mut places, _)| {
                    for place in places.iter_mut() {
                        place.position[1] = (place.position[1] + 0.01) % 2.0;
                    }
                });
                // Time on a processor, for measuring only: a game never reads a clock.
                while start.elapsed() < cost {
                    std::hint::spin_loop();
                }
            });
        }
    }

    fn game(cost: Duration) -> valkyrie_core::Result<Engine> {
        let mut engine = Engine::start(Settings::default(), Arc::new(Busy { cost }))?;
        let world = engine.world_mut();
        world.spawn((Transform { position: [0.0, 30.0, 90.0], ..Transform::default() }, Viewpoint::default()))?;
        for n in 0..10_000_u32 {
            let position = [f64::from(n % 100) * 1.5 - 75.0, 0.0, -f64::from(n / 100) * 1.5];
            world.spawn((Transform { position, ..Transform::default() }, Model::default()))?;
        }
        Ok(engine)
    }

    fn percentile(values: &mut [f64], at: f64) -> f64 {
        values.sort_by(f64::total_cmp);
        values.get(((values.len() as f64 - 1.0) * at) as usize).copied().unwrap_or(0.0)
    }

    struct Card {
        gpu: Gpu,
        visibility: Visibility,
        geometry: Geometry,
        shapes: Shapes,
        executor: Executor,
        spin: valkyrie_gpu::Pipeline,
        spun: valkyrie_gpu::Buffer,
        /// Turns of the spin shader for one millisecond.
        turns_a_ms: f64,
    }

    impl Card {
        fn new() -> valkyrie_core::Result<Card> {
            let mut gpu = Gpu::open(&Default::default())?;
            let mut meshes = Meshes::new();
            let shapes = Shapes::add_to(&mut meshes)?;
            let geometry = Geometry::upload(&mut gpu, &meshes)?;
            let visibility = Visibility::new(&mut gpu, Visibility::SHADERS)?;
            let shaders = Shaders::new(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/shaders"))?;
            let code = shaders.compile("spin.hlsl", "spin", Profile::Compute).expect("our shader");
            let spin = gpu.compute_pipeline("spin", &code)?;
            let spun = gpu.create_buffer(&BufferDesc::new("spun", 4096 * 4, 4))?;
            let executor = Executor::new();
            Ok(Card { gpu, visibility, geometry, shapes, executor, spin, spun, turns_a_ms: 5000.0 })
        }

        /// One frame of `picture`, with `load` milliseconds of work added on the card.
        fn frame(
            &mut self,
            camera: &Camera,
            instances: &[valkyrie_render::Instance],
            load: f64,
        ) -> valkyrie_core::Result<()> {
            let turns = (load * self.turns_a_ms) as u32;
            self.gpu.begin_frame()?;
            let mut graph = Graph::new();
            let size = [2560, 1440];
            self.visibility.draw(&mut self.gpu, &mut graph, &self.geometry, camera, size, instances)?;
            let (spin, spun) = (self.spin, graph.import("spun", self.spun));
            graph.pass("load").writes(spun, State::Storage).run(move |pass| {
                let into = pass.storage_index(spun)?;
                pass.commands.dispatch(spin, &[into, turns], [64, 1, 1])
            });
            self.executor.run(&mut self.gpu, graph)?;
            self.gpu.end_frame()
        }

        fn load_time(&self) -> f64 {
            self.gpu.pass_times().iter().filter(|p| p.name == "load").map(|p| p.milliseconds).sum()
        }

        /// All the card's work of one frame.
        fn card_time(&self) -> f64 {
            self.gpu.pass_times().iter().map(|p| p.milliseconds).sum()
        }

        /// Finds how many turns make a millisecond at the card's working speed.
        fn calibrate(&mut self) -> valkyrie_core::Result<()> {
            let camera = Camera::looking_at([0.0, 5.0, 20.0], [0.0; 3], 74.0);
            for _ in 0..6 {
                for _ in 0..120 {
                    self.frame(&camera, &[], 8.0)?;
                }
                let measured = self.load_time();
                if measured > 0.1 {
                    self.turns_a_ms *= 8.0 / measured;
                }
            }
            Ok(())
        }
    }

    fn measure(card: &mut Card, cost_ms: u64, load_ms: f64) -> valkyrie_core::Result<()> {
        let live = Live::start(game(Duration::from_millis(cost_ms))?, 60)?;
        let mut blender = Blender::default();
        card.visibility.reset_history();
        let (mut frames, mut gaps, mut delays) = (0_u32, Vec::new(), Vec::new());
        let (pressed, told) = channel();
        // Presses not yet seen: when each was made and when its tick was due.
        let mut waiting: VecDeque<(Instant, Duration)> = VecDeque::new();
        // For each frame still on the card, the presses it is the first to show.
        let mut on_card: VecDeque<Vec<Instant>> = VecDeque::new();
        let mut last = Instant::now();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(8) {
            let Some(blend) = live.blend() else {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            };
            let measuring = start.elapsed() > Duration::from_secs(2);
            if frames.is_multiple_of(10) {
                let (pressed, at) = (pressed.clone(), Instant::now());
                live.send(move |_, due| {
                    let _ = pressed.send((at, due));
                });
            }
            waiting.extend(told.try_iter());
            let mut first_shown = Vec::new();
            while waiting.front().is_some_and(|(_, due)| blend.shown >= *due) {
                first_shown.extend(waiting.pop_front().map(|(at, _)| at));
            }
            on_card.push_back(first_shown);
            let picture = blender.picture(&card.shapes, &blend.older, &blend.newer, blend.alpha);
            let camera = picture.camera.expect("the game has an eye");
            // Waits while two frames are already on the card: their pictures are then done.
            card.frame(&camera, &picture.instances, load_ms)?;
            frames += 1;
            let now = Instant::now();
            if on_card.len() > 2 {
                // Finished when this frame could begin: two frames after it was sent.
                for at in on_card.pop_front().expect("more than two") {
                    if measuring {
                        delays.push((now - at).as_secs_f64() * 1000.0);
                    }
                }
            }
            if measuring {
                gaps.push((now - last).as_secs_f64() * 1000.0);
            }
            last = now;
        }
        let (pace, failed) = live.pace();
        assert!(failed.is_none(), "{failed:?}");
        let (load, work) = (card.load_time(), card.card_time());
        println!(
            "{cost_ms},{load:.1},{work:.1},{:.2},{:.2},{:.2},{:.1},{:.1},{:.1}",
            percentile(&mut gaps, 0.5),
            percentile(&mut gaps, 0.99),
            pace.slowest.as_secs_f64() * 1000.0,
            percentile(&mut delays, 0.5),
            percentile(&mut delays, 0.99),
            pace.dropped.as_secs_f64() * 1000.0,
        );
        Ok(())
    }

    pub fn run() -> valkyrie_core::Result<()> {
        let mut card = Card::new()?;
        card.calibrate()?;
        println!(
            "tick_cost_ms,card_load_ms,card_work_ms,frame_ms,frame_slowest_1pct_ms,tick_slowest_ms,press_to_picture_ms,press_to_picture_slowest_1pct_ms,time_given_up_ms"
        );
        for (cost, load) in [(12, 12.0), (12, 4.0), (4, 14.0), (25, 8.0), (1, 1.0)] {
            measure(&mut card, cost, load)?;
        }
        Ok(())
    }
}

fn main() -> valkyrie_core::Result<()> {
    #[cfg(windows)]
    pacing::run()?;
    Ok(())
}
