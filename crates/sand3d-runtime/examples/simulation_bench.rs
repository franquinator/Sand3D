//! Benchmark del autómata de arena sobre la escena demo determinista.
//!
//! Run with:
//!
//! ```text
//! cargo run --release --example simulation_bench -p sand3d-runtime
//! ```
//!
//! Measures whole ticks on the real 128³ demo scene, including both checkerboard
//! phases, outbox merging, conflict resolution and buffer swap. Thread spawn
//! overhead is included because it is part of the native backend.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::time::Instant;

    use sand3d_core::WorldConfig;
    use sand3d_runtime::{SandRuntime, SchedulerConfig};

    const TICKS: u64 = 120;

    let mut thread_counts = vec![1usize, 2, 4];
    let available = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    if available >= 8 {
        thread_counts.push(8);
    }

    for threads in thread_counts {
        let config = SchedulerConfig {
            worker_threads: threads,
            alternate_phase_order: true,
        };
        let mut runtime = SandRuntime::with_demo_scene_and_scheduler(WorldConfig::DEFAULT, config)
            .expect("demo runtime");

        let started = Instant::now();
        for _ in 0..TICKS {
            runtime.tick();
        }
        let elapsed = started.elapsed();

        let stats = runtime.last_stats();
        println!(
            "{threads:>2} threads: {:>10.3} ms total, {:>9.1} us/tick; applied={}, proposed={}, blocked={}, simulated={}",
            elapsed.as_secs_f64() * 1e3,
            elapsed.as_secs_f64() * 1e6 / TICKS as f64,
            stats.moves_applied,
            stats.moves_proposed,
            stats.moves_blocked,
            stats.simulated_chunks,
        );
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    println!("simulation_bench is a native-only example");
}
