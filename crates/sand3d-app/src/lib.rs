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

    use sand3d_core::{raycast, Material, WorldCommand, WorldConfig};
    use sand3d_render_wgpu::{Camera, Renderer, create_instance, request_adapter, request_device};
    use sand3d_runtime::SandRuntime;
    use winit::application::ApplicationHandler;
    use winit::dpi::LogicalSize;
    use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};
    use winit::window::{CursorGrabMode, Window, WindowId};

    const BRUSH_RADIUS: u32 = 1;
    const REACH: f32 = 64.0;
    const LOOK_SENSITIVITY: f32 = 0.0025;

    /// Windowed Sand3D demo.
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
        camera_pos: glam::Vec3,
        camera_yaw: f32,
        camera_pitch: f32,
        cursor_captured: bool,
        move_fwd: bool,
        move_back: bool,
        move_left: bool,
        move_right: bool,
        move_up: bool,
        move_down: bool,
        fps_frames: u32,
        fps_last: Option<Instant>,
        fps: f32,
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

            let center = world.size[0] as f32 * 0.5;
            self.camera_pos = glam::Vec3::new(center, center + 20.0, center + 120.0);
            self.camera_yaw = -std::f32::consts::FRAC_PI_2;
            self.camera_pitch = -0.2;

            self.window = Some(window);
            self.renderer = Some(renderer);
            self.instance = Some(instance);
            self.runtime = Some(runtime);
            self.fps_last = Some(Instant::now());
            Ok(())
        }

        fn forward(&self) -> glam::Vec3 {
            let pitch = self.camera_pitch.clamp(-1.45, 1.45);
            let cp = pitch.cos();
            glam::Vec3::new(
                self.camera_yaw.cos() * cp,
                pitch.sin(),
                self.camera_yaw.sin() * cp,
            )
            .normalize_or_zero()
        }

        fn update_camera(&mut self, dt: f32) {
            let speed = 60.0 * dt;
            let fwd = self.forward();
            let flat_fwd = glam::Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero();
            let right = glam::Vec3::new(-flat_fwd.z, 0.0, flat_fwd.x);
            let mut delta = glam::Vec3::ZERO;
            if self.move_fwd {
                delta += flat_fwd;
            }
            if self.move_back {
                delta -= flat_fwd;
            }
            if self.move_right {
                delta += right;
            }
            if self.move_left {
                delta -= right;
            }
            if self.move_up {
                delta += glam::Vec3::Y;
            }
            if self.move_down {
                delta -= glam::Vec3::Y;
            }
            if delta.length_squared() > 0.0 {
                self.camera_pos += delta.normalize() * speed;
            }
        }

        fn camera(&self) -> Camera {
            let eye = self.camera_pos;
            Camera::look_at(eye, eye + self.forward(), glam::Vec3::Y, 55f32.to_radians())
        }

        fn set_cursor_captured(&mut self, captured: bool) {
            self.cursor_captured = captured;
            if let Some(window) = &self.window {
                let _ = window.set_cursor_grab(if captured {
                    CursorGrabMode::Locked
                } else {
                    CursorGrabMode::None
                })
                .or_else(|_| {
                    window.set_cursor_grab(if captured {
                        CursorGrabMode::Confined
                    } else {
                        CursorGrabMode::None
                    })
                });
                window.set_cursor_visible(!captured);
            }
        }

        fn apply_raycast_brush(&mut self, material: Material) {
            let origin = self.camera_pos.to_array();
            let dir = self.forward().to_array();
            let fallback = {
                let p = self.camera_pos + self.forward() * 8.0;
                [p.x, p.y, p.z]
            };
            let Some(runtime) = &mut self.runtime else { return };
            let hit = raycast(runtime.world(), origin, dir, REACH);
            let center = match material {
                Material::Empty => hit.map(|h| [h.voxel[0] as i32, h.voxel[1] as i32, h.voxel[2] as i32]),
                Material::Sand => hit.and_then(|h| h.previous.map(|p| [p[0] as i32, p[1] as i32, p[2] as i32])),
                _ => None,
            };
            let center = center.or_else(|| {
                if material == Material::Sand {
                    let size = runtime.world().config().size;
                    Some([
                        (fallback[0].round() as i32).clamp(1, size[0] as i32 - 2),
                        (fallback[1].round() as i32).clamp(1, size[1] as i32 - 2),
                        (fallback[2].round() as i32).clamp(1, size[2] as i32 - 2),
                    ])
                } else {
                    None
                }
            });
            if let Some(center) = center {
                runtime.push(WorldCommand::Brush {
                    center,
                    radius: BRUSH_RADIUS,
                    material,
                });
            }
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

        fn device_event(
            &mut self,
            _event_loop: &ActiveEventLoop,
            _device_id: winit::event::DeviceId,
            event: DeviceEvent,
        ) {
            if !self.cursor_captured {
                return;
            }
            if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
                self.camera_yaw += dx as f32 * LOOK_SENSITIVITY;
                self.camera_pitch =
                    (self.camera_pitch - dy as f32 * LOOK_SENSITIVITY).clamp(-1.45, 1.45);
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
                    let pressed = event.state == ElementState::Pressed;
                    match event.physical_key {
                        PhysicalKey::Code(KeyCode::Escape) if pressed => {
                            if self.cursor_captured {
                                self.set_cursor_captured(false);
                            } else {
                                event_loop.exit();
                            }
                        }
                        PhysicalKey::Code(KeyCode::KeyW) => self.move_fwd = pressed,
                        PhysicalKey::Code(KeyCode::KeyS) => self.move_back = pressed,
                        PhysicalKey::Code(KeyCode::KeyA) => self.move_left = pressed,
                        PhysicalKey::Code(KeyCode::KeyD) => self.move_right = pressed,
                        PhysicalKey::Code(KeyCode::Space) => self.move_up = pressed,
                        PhysicalKey::Code(KeyCode::ShiftLeft | KeyCode::ShiftRight) => {
                            self.move_down = pressed
                        }
                        PhysicalKey::Code(KeyCode::KeyB) if pressed => {
                            if let Some(runtime) = &mut self.runtime {
                                let size = runtime.world().config().size;
                                runtime.push(WorldCommand::Brush {
                                    center: [
                                        (size[0] / 2) as i32,
                                        (size[1] / 2) as i32,
                                        (size[2] / 2) as i32,
                                    ],
                                    radius: 4,
                                    material: Material::Sand,
                                });
                            }
                        }
                        PhysicalKey::Code(KeyCode::KeyC) if pressed => {
                            if let Some(runtime) = &mut self.runtime {
                                runtime.push(WorldCommand::Clear);
                            }
                        }
                        _ => {}
                    }
                }
                WindowEvent::MouseInput { state, button, .. } => {
                    if state == ElementState::Pressed && !self.cursor_captured {
                        self.set_cursor_captured(true);
                        return;
                    }
                    if state == ElementState::Pressed && self.cursor_captured {
                        match button {
                            MouseButton::Left => self.apply_raycast_brush(Material::Empty),
                            MouseButton::Right => self.apply_raycast_brush(Material::Sand),
                            _ => {}
                        }
                    }
                }
                WindowEvent::Focused(false) => {
                    if self.cursor_captured {
                        self.set_cursor_captured(false);
                    }
                }
                WindowEvent::RedrawRequested => {
                    let now = Instant::now();
                    let elapsed = self
                        .last_frame
                        .map_or(Duration::ZERO, |last| now.duration_since(last));
                    self.last_frame = Some(now);
                    let capped = elapsed.min(Duration::from_millis(250));
                    self.update_camera(capped.as_secs_f32());
                    self.simulation_accumulator += capped;

                    if let Some(runtime) = &mut self.runtime {
                        const STEP: Duration = Duration::from_micros(16_667);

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

                    let camera = self.camera();
                    if let (Some(renderer), Some(runtime)) = (&mut self.renderer, &self.runtime) {
                        let world = runtime.world();
                        if let Err(err) = renderer.render_world(world, &camera) {
                            log::error!("Frame failed: {err}");
                        }
                    }

                    self.fps_frames += 1;
                    let fps_now = Instant::now();
                    if let Some(last) = self.fps_last {
                        let elapsed = fps_now.duration_since(last);
                        if elapsed >= Duration::from_secs(1) {
                            self.fps = self.fps_frames as f32 / elapsed.as_secs_f32();
                            self.fps_frames = 0;
                            self.fps_last = Some(fps_now);
                            if let Some(window) = &self.window {
                                window.set_title(&format!(
                                    "Sand3D - {:.0} FPS - tick {}",
                                    self.fps, self.tick_count
                                ));
                            }
                        }
                    } else {
                        self.fps_last = Some(fps_now);
                    }
                }
                _ => {}
            }
        }

        fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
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
