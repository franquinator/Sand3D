//! Web entrypoint for Sand3D.
//!
//! Phase 3 compiles the crate, installs the panic hook and runs the native
//! stub. The `WasmCoordinator` contract lives in `sand3d-runtime`; the actual
//! Web Worker transport and the WGPU bootstrap land in Phase 6.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    sand3d_app::run();
    web_sys::console::log_1(&"Sand3D web bootstrap: Phase 3 OK".into());
    Ok(())
}

/// Native stub so the workspace can be checked on Windows without a browser.
#[cfg(not(target_arch = "wasm32"))]
pub fn start() {}
