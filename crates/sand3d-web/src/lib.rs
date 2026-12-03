//! Web entrypoint for Sand3D.
//!
//! Runs the single-threaded WASM runtime with the WGPU renderer on an HTML
//! canvas. The real Web Worker transport remains Phase 6; this build already
//! executes simulation + rendering in browser.

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    web::start()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn start() {}
