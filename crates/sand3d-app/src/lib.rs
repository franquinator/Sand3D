//! Executable demo client for Sand3D.
//!
//! The native shell wires `winit` to the reusable WGPU renderer. It deliberately
//! contains no simulation logic: input, game tools and the future editor talk to
//! the runtime through commands, never by mutating the renderer.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::error::Error;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use sand3d_core::{Material, WorldConfig};
    use sand3d_render_wgpu::{Renderer, create_instance, request_adapter, request_device};
    use sand3d_runtime::SandRuntime;
    use winit::application::ApplicationHandler;
    use winit::dpi::LogicalSize;
    use winit::event::{ElementState, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};
    use winit::window::{Window, WindowId};

    /// Windowed Sand3D demo.
    ///
    /// Fields are ordered so the renderer (and therefore the surface and the
    /// GPU objects) is dropped before the WGPU instance that created it.
    #[derive(Default)]
    pub struct Sand3dApp {
        window: Option<Arc<Window>>,
        renderer: Option<Renderer>,
        instance: Option<wgpu::Instance>,
        runtime: Option<SandRuntime>,
        tick_count: u64,
        tick_time: Duration,
        tick_samples: u32,
        last_frame: Option<Instant>,
        simulation_accumulator: Duration,
    }

    impl Sand3dApp {
        fn initialize(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Box<dyn Error>> {
            let world = WorldConfig::DEFAULT;
            let attributes = Window::default_attributes()
                .with_title(format!(
                    "Sand3D - {}x{}x{} sandbox",
                    world.size[0], world.size[1], world.size[2]
                ))
                .with_inner_size(LogicalSize::new(1280.0, 720.0))
                .with_min_inner_size(LogicalSize::new(320.0, 240.0));

            let window = Arc::new(event_loop.create_window(attributes)?);
            let instance = create_instance();
            let surface = instance.create_surface(window.clone())?;
            let adapter = pollster::block_on(request_adapter(&instance, &surface))?;

            let info = adapter.get_info();
            log::info!(
                "Using GPU: {} ({:?}, {:?})",
                info.name,
                info.backend,
                info.device_type
            );

            let (device, queue) = pollster::block_on(request_device(&adapter))?;
            let size = window.inner_size();
            let renderer =
                Renderer::new(surface, &adapter, device, queue, size.width, size.height)?;

            // Phase 4: build the real world headlessly and advance it at a
            // fixed 60 Hz while the renderer keeps drawing. The instanced voxel
            // pass lands in Phase 5; the fixed step already keeps the sand
            // speed independent of monitor refresh rate.
            let runtime = SandRuntime::with_demo_scene(world)?;
            let world_ref = runtime.world();
            log::info!(
                "World {}x{}x{}: {} chunks, {} sand, {} wall, {} MiB per buffer",
                world_ref.config().size[0],
                world_ref.config().size[1],
                world_ref.config().size[2],
                world_ref.chunk_count(),
                world_ref.count_material(Material::Sand),
                world_ref.count_material(Material::Wall),
                world_ref.buffer_bytes() / (1024 * 1024),
            );

            self.window = Some(window);
            self.renderer = Some(renderer);
            self.instance = Some(instance);
            self.runtime = Some(runtime);
            Ok(())
        }
    }

    impl ApplicationHandler for Sand3dApp {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }

            if let Err(err) = self.initialize(event_loop) {
                log::error!("Failed to initialize Sand3D: {err}");
                event_loop.exit();
            }
        }

        fn window_event(
            &mut self,
            event_loop: &ActiveEventLoop,
            window_id: WindowId,
            event: WindowEvent,
        ) {
            if self.window.as_ref().map(|window| window.id()) != Some(window_id) {
                return;
            }

            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Resized(size) => {
                    if let Some(renderer) = &mut self.renderer {
                        renderer.resize(size.width, size.height);
                    }
                }
                WindowEvent::ScaleFactorChanged { .. } => {
                    if let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) {
                        let size = window.inner_size();
                        renderer.resize(size.width, size.height);
                    }
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    if event.state == ElementState::Pressed
                        && event.physical_key == PhysicalKey::Code(KeyCode::Escape)
                    {
                        event_loop.exit();
                    }
                }
                WindowEvent::RedrawRequested => {
                    if let Some(runtime) = &mut self.runtime {
                        const STEP: Duration = Duration::from_micros(16_667);
                        const MAX_CATCH_UP: Duration = Duration::from_millis(250);

                        let now = Instant::now();
                        let elapsed = self
                            .last_frame
                            .map_or(Duration::ZERO, |last| now.duration_since(last));
                        self.last_frame = Some(now);
                        self.simulation_accumulator += elapsed.min(MAX_CATCH_UP);

                        while self.simulation_accumulator >= STEP {
                            self.simulation_accumulator -= STEP;

                            let started = Instant::now();
                            let stats = runtime.tick();
                            self.tick_time += started.elapsed();
                            self.tick_samples += 1;
                            self.tick_count += 1;

                            if self.tick_count.is_multiple_of(120) {
                                let average_us = self.tick_time.as_secs_f64() * 1e6
                                    / f64::from(self.tick_samples.max(1));
                                log::info!(
                                    "tick={} avg={average_us:.1}us sim_chunks={} moves={}/{} blocked={} dirty={} active={} front={}",
                                    stats.tick,
                                    stats.simulated_chunks,
                                    stats.moves_applied,
                                    stats.moves_proposed,
                                    stats.moves_blocked,
                                    stats.dirty_chunks,
                                    stats.active_chunks,
                                    runtime.snapshot().front_buffer,
                                );
                                self.tick_time = Duration::ZERO;
                                self.tick_samples = 0;
                            }
                        }
                    }

                    if let Some(renderer) = &mut self.renderer {
                        if let Err(err) = renderer.render() {
                            log::error!("Frame failed: {err}");
                        }
                    }
                }
                _ => {}
            }
        }

        fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
            // Render continuously; RedrawRequested advances the simulation on a
            // fixed 60 Hz accumulator so sand speed does not depend on display
            // refresh rate. Frame pacing and presentation policy belong to the
            // final game renderer.
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }

    /// Runs the native demo until the user closes the window or presses Escape.
    pub fn run() -> Result<(), Box<dyn Error>> {
        let event_loop = EventLoop::new()?;
        event_loop.set_control_flow(ControlFlow::Poll);

        let mut app = Sand3dApp::default();
        event_loop.run_app(&mut app)?;
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::{Sand3dApp, run};

/// WASM builds are driven by the `sand3d-web` entrypoint. Keeping this stub
/// makes the app crate compile for the browser target without a window.
#[cfg(target_arch = "wasm32")]
pub fn run() {
    web_sys::console::log_1(&"Sand3D app: waiting for the web renderer (Phase 5)".into());
}
