//! Web entrypoint for Sand3D.
//!
//! Phase 1 compiles the crate and installs the panic hook. The full WGPU +
//! Web Worker bootstrap is completed in Phase 5, when the renderer exists.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    sand3d_app::run();
    web_sys::console::log_1(&"Sand3D web bootstrap: Phase 1 OK".into());
    Ok(())
}

/// Native stub so the workspace can be checked on Windows without a browser.
#[cfg(not(target_arch = "wasm32"))]
pub fn start() {}
