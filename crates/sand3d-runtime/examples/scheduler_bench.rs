//! Scaling benchmark for the checkerboard backends.
//!
//! Run with:
//!
//! ```text
//! cargo run --release --example scheduler_bench -p sand3d-runtime
//! ```
//!
//! The per-chunk task does a fixed amount of integer work and folds the result
//! into an atomic sink, so the optimizer cannot remove it. It is not a model of
//! the automaton; it only measures dispatch overhead and thread scaling.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::hint::black_box;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;

    use sand3d_runtime::{
        ChunkScheduler, NativeScheduler, Phase, SingleThreadScheduler, chunks_for_phase,
    };

    const ITERATIONS: u64 = 100;
    const WORK: u64 = 1024;

    let sink = AtomicU64::new(0);
    let task = |chunk: u32, _scratch: &mut sand3d_core::ChunkScratch| {
        let mut acc = u64::from(chunk).wrapping_add(1);
        for step in 0..WORK {
            acc = black_box(acc.wrapping_mul(6364136223846793005).wrapping_add(step));
        }
        sink.fetch_add(acc, Ordering::Relaxed);
    };

    let red = chunks_for_phase(Phase::Red);
    let black = chunks_for_phase(Phase::Black);

    let mut single = SingleThreadScheduler;
    let started = Instant::now();
    for tick in 0..ITERATIONS {
        let [first, second] = Phase::order(tick, true);
        for phase in [first, second] {
            let chunks = if phase == Phase::Red { &red } else { &black };
            single.execute(phase, chunks, task);
        }
    }
    let single_time = started.elapsed();
    println!(
        "{:>2} threads: {:>10.3} ms total, {:>8.1} us/tick",
        1,
        single_time.as_secs_f64() * 1e3,
        single_time.as_secs_f64() * 1e6 / ITERATIONS as f64
    );

    let available = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let mut thread_counts = vec![2usize, 4];
    if available >= 8 {
        thread_counts.push(8);
    }

    for threads in thread_counts {
        let mut scheduler = NativeScheduler::new(threads);
        let started = Instant::now();
        for tick in 0..ITERATIONS {
            let [first, second] = Phase::order(tick, true);
            for phase in [first, second] {
                let chunks = if phase == Phase::Red { &red } else { &black };
                scheduler.execute(phase, chunks, task);
            }
        }
        let elapsed = started.elapsed();
        let speedup = single_time.as_secs_f64() / elapsed.as_secs_f64();
        println!(
            "{threads:>2} threads: {:>10.3} ms total, {:>8.1} us/tick, {speedup:>5.2}x",
            elapsed.as_secs_f64() * 1e3,
            elapsed.as_secs_f64() * 1e6 / ITERATIONS as f64
        );
    }

    println!("sink={}", sink.load(Ordering::Relaxed));
}

#[cfg(target_arch = "wasm32")]
fn main() {
    println!("scheduler_bench is a native-only example");
}
