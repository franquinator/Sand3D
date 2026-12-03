//! Simple lag benchmark: drop N sand grains and measure 100 simulation steps.
//!
//! Run:
//!   cargo run --release -p sand3d-runtime --example sand_lag -- 50000 5

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::env;
    use std::time::Instant;

    use sand3d_core::{Material, WorldConfig};
    use sand3d_runtime::{SandRuntime, SchedulerConfig};

    let n: usize = env::args()
        .nth(1)
        .and_then(|s| s.replace('_', "").parse().ok())
        .unwrap_or(10_000);
    let attempts: usize = env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .filter(|&v| v > 0)
        .unwrap_or(5);
    let name: String = env::args().nth(3).unwrap_or_default();
    let worker_threads: Option<usize> = env::args()
        .nth(4)
        .and_then(|s| s.parse().ok())
        .filter(|&v| v > 0);

    let config = WorldConfig::DEFAULT;
    let [w, h, d] = [
        config.size[0] as usize,
        config.size[1] as usize,
        config.size[2] as usize,
    ];
    let available = (w.saturating_sub(2)) * (h.saturating_sub(2)) * (d.saturating_sub(2));
    let placed = n.min(available);
    if !name.is_empty() {
        println!("nombre={name}");
    }
    let mut sc = SchedulerConfig::default();
    if let Some(w) = worker_threads {
        sc.worker_threads = w;
    }
    println!("granos_solicitados={n}");
    println!("granos_colocados={placed}");
    println!("intentos={attempts}");
    println!("steps_por_intento=100");
    println!("worker_threads={}", sc.worker_threads);
    println!();
    println!(
        "{:>8} {:>12} {:>12} {:>12} {:>12} {:>12}",
        "intento", "total_ms", "avg_ms", "p50_ms", "p95_ms", "max_ms"
    );

    let mut attempt_avgs: Vec<f64> = Vec::new();
    let mut attempt_totals: Vec<f64> = Vec::new();

    for attempt in 1..=attempts {
        let mut runtime = SandRuntime::with_scheduler(config, sc).expect("valid world config");
        let mut placed2 = 0usize;
        'place: for y in (1..h.saturating_sub(1)).rev() {
            for z in 1..d.saturating_sub(1) {
                for x in 1..w.saturating_sub(1) {
                    if placed2 >= n {
                        break 'place;
                    }
                    runtime.push(sand3d_core::WorldCommand::SetVoxel {
                        x: x as u32,
                        y: y as u32,
                        z: z as u32,
                        material: Material::Sand,
                    });
                    placed2 += 1;
                }
            }
        }
        runtime.pause();
        runtime.tick();
        runtime.resume();

        let mut times_ms: Vec<f64> = Vec::with_capacity(100);
        for _ in 0..100 {
            let t0 = Instant::now();
            let _stats = runtime.tick();
            times_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }

        let total: f64 = times_ms.iter().sum();
        let avg = total / times_ms.len() as f64;
        let max = times_ms.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let mut sorted = times_ms.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p50 = sorted[sorted.len() / 2];
        let p95 = sorted[(sorted.len() * 95) / 100];

        println!(
            "{:>8} {:>12.3} {:>12.3} {:>12.3} {:>12.3} {:>12.3}",
            attempt, total, avg, p50, p95, max
        );
        attempt_avgs.push(avg);
        attempt_totals.push(total);
    }

    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let promedio_total = mean(&attempt_totals);
    let promedio_avg = mean(&attempt_avgs);
    println!();
    println!("promedio_total_ms={promedio_total:.3}");
    println!("promedio_avg_ms={promedio_avg:.3}");

    // Append CSV log
    let log_path = "lag-arena-log.csv";
    let new_file = !std::path::Path::new(log_path).exists();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        use std::io::Write;
        if new_file {
            let _ = writeln!(
                f,
                "nombre,granos,intentos,steps,worker_threads,promedio_total_ms,promedio_avg_ms"
            );
        }
        let safe_name = name.replace(',', ";");
        let wt = sc.worker_threads;
        let _ = writeln!(
            f,
            "{safe_name},{n},{attempts},100,{wt},{promedio_total:.3},{promedio_avg:.3}"
        );
        println!("log={log_path}");
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    println!("sand_lag is a native-only example");
}
