//! Native entrypoint for the Sand3D demo.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    if let Err(err) = sand3d_app::run() {
        log::error!("Sand3D terminated with an error: {err}");
        std::process::exit(1);
    }
}

/// The browser is driven by `sand3d-web`, so the native binary is intentionally
/// empty when checked for `wasm32-unknown-unknown`.
#[cfg(target_arch = "wasm32")]
fn main() {}
