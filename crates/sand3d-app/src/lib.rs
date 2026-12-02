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

    use sand3d_core::{Material, WorldCommand, WorldConfig};
    use sand3d_render_wgpu::{Camera, Renderer, create_instance, request_adapter, request_device};
    use sand3d_runtime::SandRuntime;
    use winit::application::ApplicationHandler;
    use winit::dpi::LogicalSize;
    use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};
    use winit::window::{Window, WindowId};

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
        camera_yaw: f32,
        camera_pitch: f32,
        camera_distance: f32,
        camera_target: glam::Vec3,
        orbiting: bool,
        last_cursor: Option<(f64, f64)>,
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
            self.camera_yaw = 0.8;
            self.camera_pitch = 0.55;
            self.camera_distance = world.size[0] as f32 * 1.8;
            self.camera_target = glam::Vec3::splat(center);

            self.window = Some(window);
            self.renderer = Some(renderer);
            self.instance = Some(instance);
            self.runtime = Some(runtime);
            self.fps_last = Some(Instant::now());
            Ok(())
        }

        fn update_camera(&mut self, dt: f32) {
            let speed = self.camera_distance * 0.6 * dt;
            let view_fwd = -glam::Vec3::new(self.camera_yaw.cos(), 0.0, self.camera_yaw.sin())
                .normalize_or_zero();
            let right = glam::Vec3::new(-view_fwd.z, 0.0, view_fwd.x);
            let mut delta = glam::Vec3::ZERO;
            if self.move_fwd {
                delta += view_fwd;
            }
            if self.move_back {
                delta -= view_fwd;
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
                self.camera_target += delta.normalize() * speed;
            }
        }

        fn camera(&self) -> Camera {
            let pitch = self.camera_pitch.clamp(-1.45, 1.45);
            let cos_pitch = pitch.cos();
            let offset = glam::Vec3::new(
                self.camera_yaw.cos() * cos_pitch,
                pitch.sin(),
                self.camera_yaw.sin() * cos_pitch,
            ) * self.camera_distance;
            let eye = self.camera_target + offset;
            Camera::look_at(eye, self.camera_target, glam::Vec3::Y, 55f32.to_radians())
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
                    let pressed = event.state == ElementState::Pressed;
                    match event.physical_key {
                        PhysicalKey::Code(KeyCode::Escape) if pressed => event_loop.exit(),
                        PhysicalKey::Code(KeyCode::Space) if pressed => {
                            if let Some(runtime) = &mut self.runtime {
                                let size = runtime.world().config().size;
                                runtime.push(WorldCommand::Brush {
                                    center: [
                                        (size[0] / 2) as i32,
                                        (size[1] as i32 - 8).max(1),
                                        (size[2] / 2) as i32,
                                    ],
                                    radius: 3,
                                    material: Material::Sand,
                                });
                            }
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
                        PhysicalKey::Code(KeyCode::KeyW) => self.move_fwd = pressed,
                        PhysicalKey::Code(KeyCode::KeyS) => self.move_back = pressed,
                        PhysicalKey::Code(KeyCode::KeyA) => self.move_left = pressed,
                        PhysicalKey::Code(KeyCode::KeyD) => self.move_right = pressed,
                        PhysicalKey::Code(KeyCode::KeyE) => self.move_up = pressed,
                        PhysicalKey::Code(KeyCode::KeyQ) => self.move_down = pressed,
                        _ => {}
                    }
                }
                WindowEvent::MouseInput { state, button, .. } => {
                    if button == MouseButton::Right {
                        self.orbiting = state == ElementState::Pressed;
                        if !self.orbiting {
                            self.last_cursor = None;
                        }
                    }
                    if button == MouseButton::Left && state == ElementState::Pressed {
                        let pitch = self.camera_pitch.clamp(-1.45, 1.45);
                        let cos_pitch = pitch.cos();
                        let offset = glam::Vec3::new(
                            self.camera_yaw.cos() * cos_pitch,
                            pitch.sin(),
                            self.camera_yaw.sin() * cos_pitch,
                        ) * self.camera_distance;
                        let eye = self.camera_target + offset;
                        let forward = (self.camera_target - eye).normalize_or_zero();
                        if let Some(runtime) = &mut self.runtime {
                            let size = runtime.world().config().size;
                            let spawn =
                                ray_world_spawn(eye, forward, size).unwrap_or(glam::Vec3::new(
                                    size[0] as f32 * 0.5,
                                    size[1] as f32 * 0.75,
                                    size[2] as f32 * 0.5,
                                ));
                            runtime.push(WorldCommand::Brush {
                                center: [
                                    spawn.x.round() as i32,
                                    spawn.y.round() as i32,
                                    spawn.z.round() as i32,
                                ],
                                radius: 3,
                                material: Material::Sand,
                            });
                        }
                    }
                }
                WindowEvent::CursorMoved { position, .. } => {
                    if self.orbiting {
                        if let Some((lx, ly)) = self.last_cursor {
                            let dx = (position.x - lx) as f32;
                            let dy = (position.y - ly) as f32;
                            self.camera_yaw -= dx * 0.005;
                            self.camera_pitch = (self.camera_pitch + dy * 0.005).clamp(-1.45, 1.45);
                        }
                        self.last_cursor = Some((position.x, position.y));
                    } else {
                        self.last_cursor = Some((position.x, position.y));
                    }
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    let scroll = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y,
                        MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / 120.0,
                    };
                    self.camera_distance =
                        (self.camera_distance * (1.0 - scroll * 0.1)).clamp(32.0, 600.0);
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

    fn ray_world_spawn(eye: glam::Vec3, dir: glam::Vec3, size: [u32; 3]) -> Option<glam::Vec3> {
        let min = glam::Vec3::ZERO;
        let max = glam::Vec3::new(size[0] as f32, size[1] as f32, size[2] as f32);
        let mut tmin = 0.0f32;
        let mut tmax = f32::INFINITY;

        for axis in 0..3 {
            let origin = eye[axis];
            let direction = dir[axis];
            let min_a = min[axis];
            let max_a = max[axis];
            if direction.abs() < 1e-6 {
                if origin < min_a || origin > max_a {
                    return None;
                }
            } else {
                let inv_d = 1.0 / direction;
                let mut t1 = (min_a - origin) * inv_d;
                let mut t2 = (max_a - origin) * inv_d;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                tmin = tmin.max(t1);
                tmax = tmax.min(t2);
                if tmin > tmax {
                    return None;
                }
            }
        }

        let inside = eye.x >= min.x
            && eye.x <= max.x
            && eye.y >= min.y
            && eye.y <= max.y
            && eye.z >= min.z
            && eye.z <= max.z;
        let t = if inside { 8.0 } else { tmin + 4.0 };
        if t < 0.0 || t > tmax {
            return None;
        }
        let p = eye + dir * t;
        Some(glam::Vec3::new(
            p.x.clamp(1.0, max.x - 2.0),
            p.y.clamp(1.0, max.y - 2.0),
            p.z.clamp(1.0, max.z - 2.0),
        ))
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
