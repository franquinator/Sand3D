//! Executable demo client for Sand3D.
//!
//! The native shell wires `winit` to the reusable WGPU renderer. It deliberately
//! contains no simulation logic: input, game tools and the editor talk to the
//! runtime through commands, never by mutating the renderer.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::error::Error;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use egui_wgpu::{Renderer as EguiRenderer, RendererOptions, ScreenDescriptor};
    use egui_winit::State as EguiState;
    use sand3d_core::{raycast, Material, World, WorldCommand, WorldConfig};
    use sand3d_render_wgpu::{create_instance, request_adapter, request_device, Camera, Renderer};
    use sand3d_runtime::SandRuntime;
    use winit::application::ApplicationHandler;
    use winit::dpi::LogicalSize;
    use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};
    use winit::window::{CursorGrabMode, Window, WindowId};

    const REACH: f32 = 64.0;
    const DEFAULT_CUSTOM_BRUSH_RADIUS: u32 = 96;
    const DEFAULT_TICK_HZ: f32 = 60.0;
    const DEFAULT_CAMERA_SPEED: f32 = 60.0;
    const DEFAULT_LOOK_SENSITIVITY: f32 = 0.0025;
    const DEFAULT_FOV_DEGREES: f32 = 55.0;
    const MIN_WORLD_SIZE: u32 = 16;
    const MAX_WORLD_SIZE: u32 = 256;
    const WORLD_CHUNK_SIZE: u32 = 8;

    /// Values copied out of the runtime for one frame of UI.
    #[derive(Clone, Copy, Default)]
    struct UiStats {
        fps: f32,
        tick: u64,
        active_chunks: u32,
        dirty_chunks: u32,
        materials: Option<(u64, u64)>,
    }

    /// Editable settings and one-shot actions produced by the UI.
    struct UiSettings {
        menu_open: bool,
        brush_radius: u32,
        brush_is_custom: bool,
        custom_brush_radius: u32,
        tick_hz: f32,
        camera_speed: f32,
        look_sensitivity: f32,
        fov_degrees: f32,
        paused: bool,
        world_size: [u32; 3],
        world_size_draft: [u32; 3],
        uniform_size: bool,
        close_menu: bool,
        apply_resize: bool,
        refresh_stats: bool,
        clear_world: bool,
        reload_demo: bool,
    }

    /// Windowed Sand3D demo.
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
        brush_radius: u32,
        brush_is_custom: bool,
        custom_brush_radius: u32,
        tick_hz: f32,
        camera_speed: f32,
        look_sensitivity: f32,
        fov_degrees: f32,
        menu_open: bool,
        auto_paused_for_menu: bool,
        uniform_world_size: bool,
        world_size_draft: [u32; 3],
        material_counts: Option<(u64, u64)>,
        egui_ctx: egui::Context,
        egui_state: Option<EguiState>,
        egui_renderer: Option<EguiRenderer>,
    }

    impl Default for Sand3dApp {
        fn default() -> Self {
            Self {
                window: None,
                renderer: None,
                instance: None,
                runtime: None,
                tick_count: 0,
                tick_time: Duration::ZERO,
                tick_samples: 0,
                last_frame: None,
                simulation_accumulator: Duration::ZERO,
                camera_pos: glam::Vec3::ZERO,
                camera_yaw: 0.0,
                camera_pitch: 0.0,
                cursor_captured: false,
                move_fwd: false,
                move_back: false,
                move_left: false,
                move_right: false,
                move_up: false,
                move_down: false,
                fps_frames: 0,
                fps_last: None,
                fps: 0.0,
                brush_radius: 1,
                brush_is_custom: false,
                custom_brush_radius: DEFAULT_CUSTOM_BRUSH_RADIUS,
                tick_hz: DEFAULT_TICK_HZ,
                camera_speed: DEFAULT_CAMERA_SPEED,
                look_sensitivity: DEFAULT_LOOK_SENSITIVITY,
                fov_degrees: DEFAULT_FOV_DEGREES,
                menu_open: false,
                auto_paused_for_menu: false,
                uniform_world_size: true,
                world_size_draft: WorldConfig::DEFAULT.size,
                material_counts: None,
                egui_ctx: egui::Context::default(),
                egui_state: None,
                egui_renderer: None,
            }
        }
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

            let egui_renderer = EguiRenderer::new(
                renderer.device(),
                renderer.format(),
                RendererOptions::default(),
            );
            let egui_ctx = self.egui_ctx.clone();
            egui_ctx.set_visuals(egui::Visuals::dark());
            let egui_state = EguiState::new(
                egui_ctx,
                egui::ViewportId::ROOT,
                window.as_ref(),
                Some(window.scale_factor() as f32),
                window.theme(),
                Some(renderer.device().limits().max_texture_dimension_2d as usize),
            );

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
            self.world_size_draft = world.size;

            self.window = Some(window);
            self.renderer = Some(renderer);
            self.instance = Some(instance);
            self.runtime = Some(runtime);
            self.egui_state = Some(egui_state);
            self.egui_renderer = Some(egui_renderer);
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
            if self.menu_open {
                return;
            }
            let speed = self.camera_speed * dt;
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
            Camera::look_at(
                eye,
                eye + self.forward(),
                glam::Vec3::Y,
                self.fov_degrees.to_radians(),
            )
        }

        fn set_cursor_captured(&mut self, captured: bool) {
            self.cursor_captured = captured;
            if let Some(window) = &self.window {
                let _ = window
                    .set_cursor_grab(if captured {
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

        fn reset_movement(&mut self) {
            self.move_fwd = false;
            self.move_back = false;
            self.move_left = false;
            self.move_right = false;
            self.move_up = false;
            self.move_down = false;
        }

        fn open_menu(&mut self) {
            if self.menu_open {
                return;
            }
            self.menu_open = true;
            self.set_cursor_captured(false);
            self.reset_movement();
            self.refresh_material_counts();
            if let Some(runtime) = &mut self.runtime {
                if runtime.is_paused() {
                    self.auto_paused_for_menu = false;
                } else {
                    runtime.pause();
                    self.auto_paused_for_menu = true;
                }
            }
        }

        fn close_menu(&mut self) {
            if !self.menu_open {
                return;
            }
            self.menu_open = false;
            if self.auto_paused_for_menu {
                if let Some(runtime) = &mut self.runtime {
                    runtime.resume();
                }
                self.auto_paused_for_menu = false;
            }
        }

        fn refresh_material_counts(&mut self) {
            if let Some(runtime) = &self.runtime {
                let world = runtime.world();
                self.material_counts = Some((
                    world.count_material(Material::Sand),
                    world.count_material(Material::Wall),
                ));
            }
        }

        fn clamp_camera_to_world(&mut self, size: [u32; 3]) {
            let max = |dimension: u32| (dimension as f32 - 1.0).max(1.0);
            self.camera_pos.x = self.camera_pos.x.clamp(0.0, max(size[0]));
            self.camera_pos.y = self.camera_pos.y.clamp(0.0, max(size[1]));
            self.camera_pos.z = self.camera_pos.z.clamp(0.0, max(size[2]));
        }

        fn apply_raycast_brush(&mut self, material: Material) {
            let origin = self.camera_pos.to_array();
            let dir = self.forward().to_array();
            let radius = self.brush_radius;
            let fallback = {
                let p = self.camera_pos + self.forward() * 8.0;
                [p.x, p.y, p.z]
            };
            let Some(runtime) = &mut self.runtime else {
                return;
            };
            let hit = raycast(runtime.world(), origin, dir, REACH);
            let center = match material {
                Material::Empty => {
                    hit.map(|h| [h.voxel[0] as i32, h.voxel[1] as i32, h.voxel[2] as i32])
                }
                Material::Sand => {
                    hit.and_then(|h| h.previous.map(|p| [p[0] as i32, p[1] as i32, p[2] as i32]))
                }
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
                    radius,
                    material,
                });
            }
        }

        fn place_sand_at_center(&mut self) {
            let radius = self.brush_radius;
            if let Some(runtime) = &mut self.runtime {
                let size = runtime.world().config().size;
                runtime.push(WorldCommand::Brush {
                    center: [
                        (size[0] / 2) as i32,
                        (size[1] / 2) as i32,
                        (size[2] / 2) as i32,
                    ],
                    radius,
                    material: Material::Sand,
                });
            }
        }

        fn redraw(&mut self) {
            let Some(window) = self.window.clone() else {
                return;
            };
            let now = Instant::now();
            let elapsed = self
                .last_frame
                .map_or(Duration::ZERO, |last| now.duration_since(last));
            self.last_frame = Some(now);
            let capped = elapsed.min(Duration::from_millis(250));
            self.update_camera(capped.as_secs_f32());

            if let Some(runtime) = &mut self.runtime {
                let step = Duration::from_secs_f64(1.0 / f64::from(self.tick_hz.max(1.0)));
                self.simulation_accumulator =
                    (self.simulation_accumulator + capped).min(Duration::from_millis(250));

                while self.simulation_accumulator >= step {
                    self.simulation_accumulator -= step;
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

            let (tick, active_chunks, dirty_chunks, paused, world_size) = match &self.runtime {
                Some(runtime) => {
                    let snapshot = runtime.snapshot();
                    (
                        snapshot.tick,
                        snapshot.active_chunks,
                        snapshot.dirty_chunks,
                        runtime.is_paused(),
                        runtime.world().config().size,
                    )
                }
                None => (0, 0, 0, false, [0; 3]),
            };

            let raw_input = if let Some(state) = &mut self.egui_state {
                state.take_egui_input(window.as_ref())
            } else {
                egui::RawInput::default()
            };

            let mut settings = UiSettings {
                menu_open: self.menu_open,
                brush_radius: self.brush_radius,
                brush_is_custom: self.brush_is_custom,
                custom_brush_radius: self.custom_brush_radius,
                tick_hz: self.tick_hz,
                camera_speed: self.camera_speed,
                look_sensitivity: self.look_sensitivity,
                fov_degrees: self.fov_degrees,
                paused,
                world_size,
                world_size_draft: self.world_size_draft,
                uniform_size: self.uniform_world_size,
                close_menu: false,
                apply_resize: false,
                refresh_stats: false,
                clear_world: false,
                reload_demo: false,
            };
            let stats = UiStats {
                fps: self.fps,
                tick,
                active_chunks,
                dirty_chunks,
                materials: self.material_counts,
            };

            let ctx = self.egui_ctx.clone();
            let full_output = ctx.run_pass(raw_input, |ctx| {
                draw_hud(ctx, &stats, &settings);
                if settings.menu_open {
                    draw_menu(ctx, &mut settings, &stats);
                }
            });

            self.apply_ui_settings(settings, paused);

            let egui::FullOutput {
                platform_output,
                textures_delta,
                shapes,
                pixels_per_point,
                ..
            } = full_output;

            if self.menu_open {
                if let (Some(window), Some(state)) = (&self.window, &mut self.egui_state) {
                    state.handle_platform_output(window.as_ref(), platform_output);
                }
            }
            let paint_jobs = ctx.tessellate(shapes, pixels_per_point);

            let camera = self.camera();
            {
                let Sand3dApp {
                    renderer,
                    runtime,
                    egui_renderer,
                    ..
                } = &mut *self;
                if let (Some(renderer), Some(runtime)) = (renderer.as_mut(), runtime.as_ref()) {
                    let world = runtime.world();
                    let (width, height) = renderer.size();
                    let screen = ScreenDescriptor {
                        size_in_pixels: [width, height],
                        pixels_per_point,
                    };
                    let result = if let Some(egui_renderer) = egui_renderer.as_mut() {
                        renderer.render_world_with_overlay(
                            world,
                            &camera,
                            |device, queue, encoder, view| {
                                paint_egui(
                                    egui_renderer,
                                    device,
                                    queue,
                                    encoder,
                                    view,
                                    EguiPaintFrame {
                                        paint_jobs: &paint_jobs,
                                        textures_delta: &textures_delta,
                                        screen: &screen,
                                    },
                                );
                            },
                        )
                    } else {
                        renderer.render_world(world, &camera)
                    };
                    if let Err(err) = result {
                        log::error!("Frame failed: {err}");
                    }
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
                        window.set_title(&format!("Sand3D - {:.0} FPS - tick {}", self.fps, tick));
                    }
                }
            } else {
                self.fps_last = Some(fps_now);
            }
        }

        fn apply_ui_settings(&mut self, settings: UiSettings, paused_before: bool) {
            self.brush_is_custom = settings.brush_is_custom;
            self.custom_brush_radius = settings.custom_brush_radius.clamp(1, MAX_WORLD_SIZE);
            self.brush_radius = if self.brush_is_custom {
                self.custom_brush_radius
            } else {
                settings.brush_radius
            };
            self.tick_hz = settings.tick_hz.clamp(1.0, 240.0);
            self.camera_speed = settings.camera_speed.clamp(1.0, 500.0);
            self.look_sensitivity = settings.look_sensitivity.clamp(0.0001, 0.02);
            self.fov_degrees = settings.fov_degrees.clamp(30.0, 110.0);
            self.uniform_world_size = settings.uniform_size;
            self.world_size_draft = settings.world_size_draft;

            if settings.paused != paused_before {
                if let Some(runtime) = &mut self.runtime {
                    if settings.paused {
                        runtime.pause();
                    } else {
                        runtime.resume();
                    }
                }
                self.auto_paused_for_menu = false;
            }

            if settings.clear_world {
                if let Some(runtime) = &mut self.runtime {
                    runtime.push(WorldCommand::Clear);
                }
                self.material_counts = Some((0, 0));
            }

            if settings.apply_resize {
                let size = [
                    settings.world_size_draft[0].clamp(MIN_WORLD_SIZE, MAX_WORLD_SIZE),
                    settings.world_size_draft[1].clamp(MIN_WORLD_SIZE, MAX_WORLD_SIZE),
                    settings.world_size_draft[2].clamp(MIN_WORLD_SIZE, MAX_WORLD_SIZE),
                ];
                let config = WorldConfig::new(size, WORLD_CHUNK_SIZE);
                if config.validate().is_ok() {
                    if let Some(runtime) = &mut self.runtime {
                        match runtime.resize_world(config) {
                            Ok(()) => {
                                self.world_size_draft = config.size;
                                self.material_counts = None;
                                self.clamp_camera_to_world(config.size);
                                if let Some(renderer) = &mut self.renderer {
                                    renderer.invalidate_world_cache();
                                }
                            }
                            Err(err) => log::warn!("World resize failed: {err}"),
                        }
                    }
                }
            }

            if settings.reload_demo {
                if let Some(runtime) = &mut self.runtime {
                    let config = runtime.world().config();
                    match World::with_demo_scene(config) {
                        Ok(world) => {
                            runtime.replace_world(world);
                            self.material_counts = None;
                            if let Some(renderer) = &mut self.renderer {
                                renderer.invalidate_world_cache();
                            }
                        }
                        Err(err) => log::warn!("Demo scene rebuild failed: {err}"),
                    }
                }
            }

            if settings.refresh_stats {
                self.refresh_material_counts();
            }

            if settings.close_menu {
                self.close_menu();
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
            if !self.cursor_captured || self.menu_open {
                return;
            }
            if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
                self.camera_yaw += dx as f32 * self.look_sensitivity;
                self.camera_pitch =
                    (self.camera_pitch - dy as f32 * self.look_sensitivity).clamp(-1.45, 1.45);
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

            // egui sees every event so it can track pointer, modifiers and focus.
            let egui_response = match (&self.window, &mut self.egui_state) {
                (Some(window), Some(state)) => state.on_window_event(window.as_ref(), &event),
                _ => egui_winit::EventResponse {
                    consumed: false,
                    repaint: false,
                },
            };

            match &event {
                WindowEvent::CloseRequested => {
                    event_loop.exit();
                    return;
                }
                WindowEvent::Resized(size) => {
                    let size = *size;
                    if let Some(renderer) = &mut self.renderer {
                        renderer.resize(size.width, size.height);
                    }
                    return;
                }
                WindowEvent::ScaleFactorChanged { .. } => {
                    if let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) {
                        let size = window.inner_size();
                        renderer.resize(size.width, size.height);
                    }
                    return;
                }
                WindowEvent::RedrawRequested => {
                    self.redraw();
                    return;
                }
                WindowEvent::Focused(false) => {
                    if self.cursor_captured {
                        self.set_cursor_captured(false);
                    }
                    self.reset_movement();
                    return;
                }
                _ => {}
            }

            // The menu shortcuts must work even when egui consumes the key
            // because it has focus inside the settings window.
            let menu_shortcut = matches!(
                &event,
                WindowEvent::KeyboardInput { event, .. }
                    if event.state == ElementState::Pressed
                        && matches!(
                            event.physical_key,
                            PhysicalKey::Code(KeyCode::Escape | KeyCode::KeyI)
                        )
            );
            if self.menu_open && egui_response.consumed && !menu_shortcut {
                return;
            }

            match event {
                WindowEvent::KeyboardInput { event, .. } => {
                    let pressed = event.state == ElementState::Pressed;

                    if pressed {
                        match event.physical_key {
                            PhysicalKey::Code(KeyCode::Escape) => {
                                if self.menu_open {
                                    self.close_menu();
                                } else if self.cursor_captured {
                                    self.set_cursor_captured(false);
                                } else {
                                    event_loop.exit();
                                }
                                return;
                            }
                            PhysicalKey::Code(KeyCode::KeyI) => {
                                if self.menu_open {
                                    self.close_menu();
                                } else {
                                    self.open_menu();
                                }
                                return;
                            }
                            _ => {}
                        }
                    }

                    if self.menu_open {
                        return;
                    }

                    match event.physical_key {
                        PhysicalKey::Code(KeyCode::KeyW) => self.move_fwd = pressed,
                        PhysicalKey::Code(KeyCode::KeyS) => self.move_back = pressed,
                        PhysicalKey::Code(KeyCode::KeyA) => self.move_left = pressed,
                        PhysicalKey::Code(KeyCode::KeyD) => self.move_right = pressed,
                        PhysicalKey::Code(KeyCode::Space) => self.move_up = pressed,
                        PhysicalKey::Code(KeyCode::ShiftLeft | KeyCode::ShiftRight) => {
                            self.move_down = pressed
                        }
                        PhysicalKey::Code(KeyCode::KeyB) if pressed => {
                            self.place_sand_at_center();
                        }
                        PhysicalKey::Code(KeyCode::KeyC) if pressed => {
                            if let Some(runtime) = &mut self.runtime {
                                runtime.push(WorldCommand::Clear);
                            }
                            self.material_counts = Some((0, 0));
                        }
                        PhysicalKey::Code(code) if pressed => {
                            if let Some(radius) = fixed_brush_radius(code) {
                                self.brush_radius = radius;
                                self.brush_is_custom = false;
                            } else if matches!(code, KeyCode::Digit0 | KeyCode::Numpad0) {
                                self.brush_radius = self.custom_brush_radius;
                                self.brush_is_custom = true;
                            }
                        }
                        _ => {}
                    }
                }
                WindowEvent::MouseInput { state, button, .. } => {
                    if self.menu_open {
                        return;
                    }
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
                _ => {}
            }
        }

        fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }

    /// Maps the fixed numeric brush keys to their radius.
    fn fixed_brush_radius(code: KeyCode) -> Option<u32> {
        Some(match code {
            KeyCode::Digit1 | KeyCode::Numpad1 => 1,
            KeyCode::Digit2 | KeyCode::Numpad2 => 2,
            KeyCode::Digit3 | KeyCode::Numpad3 => 4,
            KeyCode::Digit4 | KeyCode::Numpad4 => 8,
            KeyCode::Digit5 | KeyCode::Numpad5 => 16,
            KeyCode::Digit6 | KeyCode::Numpad6 => 24,
            KeyCode::Digit7 | KeyCode::Numpad7 => 32,
            KeyCode::Digit8 | KeyCode::Numpad8 => 48,
            KeyCode::Digit9 | KeyCode::Numpad9 => 64,
            _ => return None,
        })
    }

    fn validate_world_size(size: [u32; 3]) -> Result<(), &'static str> {
        if size.contains(&0) {
            return Err("Las dimensiones deben ser mayores que cero.");
        }
        if size
            .iter()
            .any(|&dimension| dimension % WORLD_CHUNK_SIZE != 0)
        {
            return Err("Las dimensiones deben ser múltiplos de 8.");
        }
        let volume = size[0] as u64 * size[1] as u64 * size[2] as u64;
        if volume > u32::MAX as u64 {
            return Err("El volumen supera u32::MAX.");
        }
        Ok(())
    }

    fn draw_hud(ctx: &egui::Context, stats: &UiStats, settings: &UiSettings) {
        egui::Window::new("Sand3D HUD")
            .title_bar(false)
            .resizable(false)
            .movable(false)
            .interactable(false)
            .anchor(egui::Align2::LEFT_TOP, egui::vec2(12.0, 12.0))
            .show(ctx, |ui| {
                ui.label(format!(
                    "Brocha: {}{}",
                    settings.brush_radius,
                    if settings.brush_is_custom {
                        " (custom)"
                    } else {
                        ""
                    }
                ));
                ui.label(format!("FPS: {:.0}", stats.fps));
                ui.label(format!("Tick: {}", stats.tick));
                ui.label(format!(
                    "Activos: {}  Dirty: {}",
                    stats.active_chunks, stats.dirty_chunks
                ));
                ui.label(format!(
                    "Mundo: {}x{}x{}",
                    settings.world_size[0], settings.world_size[1], settings.world_size[2]
                ));
                ui.label(if settings.paused {
                    "Pausa: sí"
                } else {
                    "Pausa: no"
                });
                ui.label("I: configuración   C: limpiar   B: arena");
            });
    }

    fn draw_menu(ctx: &egui::Context, settings: &mut UiSettings, stats: &UiStats) {
        let mut open = settings.menu_open;
        egui::Window::new("Configuración")
            .open(&mut open)
            .resizable(true)
            .default_width(340.0)
            .show(ctx, |ui| {
                ui.heading("Brocha");
                ui.add(
                    egui::Slider::new(&mut settings.custom_brush_radius, 1..=MAX_WORLD_SIZE)
                        .text("Radio custom (tecla 0)"),
                );
                if ui.button("Usar radio custom").clicked() {
                    settings.brush_is_custom = true;
                    settings.brush_radius = settings.custom_brush_radius;
                }
                ui.label(format!(
                    "Activa: {}{}",
                    settings.brush_radius,
                    if settings.brush_is_custom {
                        " (custom)"
                    } else {
                        ""
                    }
                ));
                ui.label("Teclas 1–9: 1, 2, 4, 8, 16, 24, 32, 48, 64");
                ui.separator();

                ui.heading("Mundo");
                ui.checkbox(&mut settings.uniform_size, "Tamaño uniforme");
                if settings.uniform_size {
                    let mut size = settings.world_size_draft[0];
                    if ui
                        .add(
                            egui::Slider::new(&mut size, MIN_WORLD_SIZE..=MAX_WORLD_SIZE)
                                .step_by(8.0)
                                .text("X/Y/Z"),
                        )
                        .changed()
                    {
                        settings.world_size_draft = [size; 3];
                    }
                } else {
                    for (axis, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                        ui.add(
                            egui::Slider::new(
                                &mut settings.world_size_draft[axis],
                                MIN_WORLD_SIZE..=MAX_WORLD_SIZE,
                            )
                            .step_by(8.0)
                            .text(label),
                        );
                    }
                }
                ui.horizontal(|ui| {
                    for preset in [64u32, 128, 256] {
                        if ui.button(preset.to_string()).clicked() {
                            settings.world_size_draft = [preset; 3];
                            settings.uniform_size = true;
                        }
                    }
                });
                match validate_world_size(settings.world_size_draft) {
                    Ok(()) => {
                        if ui.button("Aplicar tamaño").clicked() {
                            settings.apply_resize = true;
                        }
                    }
                    Err(err) => {
                        ui.colored_label(egui::Color32::RED, err);
                    }
                }
                ui.separator();

                ui.heading("Simulación");
                ui.add(
                    egui::Slider::new(&mut settings.tick_hz, 1.0..=240.0).text("Tick rate (Hz)"),
                );
                ui.checkbox(&mut settings.paused, "Pausa");

                ui.separator();
                ui.heading("Cámara");
                ui.add(
                    egui::Slider::new(&mut settings.camera_speed, 1.0..=500.0).text("Velocidad"),
                );
                ui.add(
                    egui::Slider::new(&mut settings.look_sensitivity, 0.0001..=0.02)
                        .logarithmic(true)
                        .text("Sensibilidad"),
                );
                ui.add(egui::Slider::new(&mut settings.fov_degrees, 30.0..=110.0).text("FOV (°)"));

                ui.separator();
                ui.heading("Acciones");
                ui.horizontal(|ui| {
                    if ui.button("Limpiar mundo").clicked() {
                        settings.clear_world = true;
                    }
                    if ui.button("Recargar demo").clicked() {
                        settings.reload_demo = true;
                    }
                });

                ui.separator();
                ui.heading("Estadísticas");
                if let Some((sand, wall)) = stats.materials {
                    ui.label(format!("Arena: {sand}   Muro: {wall}"));
                } else {
                    ui.label("Sin datos.");
                }
                if ui.button("Actualizar").clicked() {
                    settings.refresh_stats = true;
                }

                ui.separator();
                if ui.button("Cerrar (I / Esc)").clicked() {
                    settings.close_menu = true;
                }
            });
        if !open {
            settings.close_menu = true;
        }
    }

    /// Everything egui needs to paint one frame.
    struct EguiPaintFrame<'a> {
        paint_jobs: &'a [egui::ClippedPrimitive],
        textures_delta: &'a egui::TexturesDelta,
        screen: &'a ScreenDescriptor,
    }

    fn paint_egui(
        egui_renderer: &mut EguiRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        frame: EguiPaintFrame<'_>,
    ) {
        let EguiPaintFrame {
            paint_jobs,
            textures_delta,
            screen,
        } = frame;

        for (id, image_deltas) in &textures_delta.set {
            for image_delta in image_deltas {
                egui_renderer.update_texture(device, queue, *id, image_delta);
            }
        }
        for id in &textures_delta.free {
            egui_renderer.free_texture(id);
        }

        let command_buffers =
            egui_renderer.update_buffers(device, queue, encoder, paint_jobs, screen);
        if !command_buffers.is_empty() {
            queue.submit(command_buffers);
        }

        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("sand3d-egui-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            egui_renderer.render(&mut pass, paint_jobs, screen);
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
pub use native::{run, Sand3dApp};

/// WASM builds are driven by the `sand3d-web` entrypoint. Keeping this stub
/// makes the app crate compile for the browser target without a window.
#[cfg(target_arch = "wasm32")]
pub fn run() {
    web_sys::console::log_1(&"Sand3D app: waiting for the web renderer (Phase 5)".into());
}
