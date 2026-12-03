//! Executable demo client for Sand3D.
//!
//! The native shell wires `winit` to the reusable WGPU renderer. It deliberately
//! contains no simulation logic: input, game tools and the editor talk to the
//! runtime through commands, never by mutating the renderer.

#[cfg(not(target_arch = "wasm32"))]
mod native;

#[cfg(not(target_arch = "wasm32"))]
pub use native::{Sand3dApp, run};

/// WASM builds are driven by the `sand3d-web` entrypoint. Keeping this stub
/// makes the app crate compile for the browser target without a window.
#[cfg(target_arch = "wasm32")]
pub fn run() {
    web_sys::console::log_1(&"Sand3D app: waiting for the web renderer (Phase 5)".into());
}
