//! Executable demo client for Sand3D.
//!
//! The native shell wires `winit` to the reusable WGPU renderer. It deliberately
//! contains no simulation logic: input, game tools and the future editor talk to
//! the runtime through commands, never by mutating the renderer.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::error::Error;
    use std::sync::Arc;

    use sand3d_render_wgpu::{Renderer, create_instance, request_adapter, request_device};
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
    }

    impl Sand3dApp {
        fn initialize(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Box<dyn Error>> {
            let world = sand3d_core::WorldConfig::DEFAULT;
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

            self.window = Some(window);
            self.renderer = Some(renderer);
            self.instance = Some(instance);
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
            // Phase 1 uses a continuous redraw loop so the clear pass stays
            // visible and the surface lifecycle is exercised. The fixed-tick
            // simulation and frame pacing arrive in later phases.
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
