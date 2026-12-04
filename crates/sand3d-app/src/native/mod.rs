use std::error::Error;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_wgpu::{Renderer as EguiRenderer, RendererOptions, ScreenDescriptor};
use egui_winit::State as EguiState;
use sand3d_core::{Material, WorldCommand, WorldConfig, raycast};
use sand3d_render_wgpu::{Camera, Renderer, create_instance, request_adapter, request_device};
use sand3d_runtime::SandRuntime;
use sand3d_ui::{
    cycle_slot, draw_hotbar, draw_hud, draw_menu, material_slot_for_digit, EditMode, MaterialSlot,
    UiSettings, UiStats, DEFAULT_CAMERA_SPEED, DEFAULT_CUSTOM_BRUSH_RADIUS, DEFAULT_FOV_DEGREES,
    DEFAULT_LOOK_SENSITIVITY, DEFAULT_TICK_HZ, MAX_WORLD_SIZE, MIN_WORLD_SIZE, WORLD_CHUNK_SIZE,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

const REACH: f32 = 64.0;

mod egui_overlay;

use egui_overlay::{EguiPaintFrame, paint_egui};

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
    edit_mode: EditMode,
    selected_material: Material,
    selected_hotbar_slot: usize,
    hotbar_slots: [Option<u8>; 9],
    inventory: sand3d_ui::inventory::InventoryUiState,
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
            edit_mode: EditMode::default(),
            selected_material: Material::Sand,
            selected_hotbar_slot: 0,
            hotbar_slots: [Some(Material::Sand.as_u8()), Some(Material::Wall.as_u8()), None, None, None, None, None, None, None],
            inventory: sand3d_ui::inventory::InventoryUiState::default(),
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
        let renderer = Renderer::new(surface, &adapter, device, queue, size.width, size.height)?;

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

    fn open_inventory(&mut self) {
        if self.inventory.open {
            return;
        }
        self.inventory.open = true;
        self.set_cursor_captured(false);
        self.reset_movement();
        self.ensure_hotbar_defaults();
        if let Some(runtime) = &mut self.runtime {
            if runtime.is_paused() {
                self.auto_paused_for_menu = false;
            } else {
                runtime.pause();
                self.auto_paused_for_menu = true;
            }
        }
    }

    fn close_inventory(&mut self) {
        if !self.inventory.open {
            return;
        }
        self.inventory.open = false;
        if self.auto_paused_for_menu && !self.menu_open {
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
        let center = if material.is_empty() {
            // Erasing targets the voxel that was hit.
            hit.map(|h| [h.voxel[0] as i32, h.voxel[1] as i32, h.voxel[2] as i32])
        } else {
            // Any solid material is placed in the empty voxel before the hit.
            hit.and_then(|h| h.previous.map(|p| [p[0] as i32, p[1] as i32, p[2] as i32]))
        };
        let center = center.or_else(|| {
            if material.is_empty() {
                return None;
            }
            let size = runtime.world().config().size;
            Some([
                (fallback[0].round() as i32).clamp(1, size[0] as i32 - 2),
                (fallback[1].round() as i32).clamp(1, size[1] as i32 - 2),
                (fallback[2].round() as i32).clamp(1, size[2] as i32 - 2),
            ])
        });
        if let Some(center) = center {
            runtime.push(WorldCommand::Brush {
                center,
                radius,
                material,
            });
        }
    }

    fn place_selected_at_center(&mut self) {
        let radius = self.brush_radius;
        let material = self.selected_material;
        if let Some(runtime) = &mut self.runtime {
            let size = runtime.world().config().size;
            runtime.push(WorldCommand::Brush {
                center: [
                    (size[0] / 2) as i32,
                    (size[1] / 2) as i32,
                    (size[2] / 2) as i32,
                ],
                radius,
                material,
            });
        }
    }

    fn material_entries(&self) -> Vec<sand3d_ui::inventory::MaterialEntry> {
        let Some(runtime) = &self.runtime else {
            return Vec::new();
        };
        runtime
            .materials()
            .iter()
            .filter(|(material, _)| !material.is_empty())
            .map(|(material, def)| sand3d_ui::inventory::MaterialEntry {
                id: material.as_u8(),
                name: def.name.clone(),
                color: [def.color.r, def.color.g, def.color.b, def.color.a],
                density: def.density,
                is_builtin: material.is_builtin(),
                kernel: *def.kernel.cells(),
            })
            .collect()
    }

    fn ensure_hotbar_defaults(&mut self) {
        if self.hotbar_slots.iter().any(|s| s.is_some()) {
            return;
        }
        let entries = self.material_entries();
        for (i, entry) in entries.into_iter().take(9).enumerate() {
            self.hotbar_slots[i] = Some(entry.id);
        }
    }

    fn selected_material_from_hotbar(&mut self) {
        if let Some(Some(id)) = self.hotbar_slots.get(self.selected_hotbar_slot) {
            self.selected_material = Material::from_u8(*id);
        }
    }

    /// Selects a hotbar slot by index.
    fn select_material_slot(&mut self, display_slot: usize) {
        if display_slot < 9 {
            self.selected_hotbar_slot = display_slot;
            self.selected_material_from_hotbar();
        }
    }

    fn selected_material_name(&self) -> &str {
        self.runtime
            .as_ref()
            .and_then(|runtime| runtime.world().material_definition(self.selected_material))
            .map(|definition| definition.name.as_str())
            .unwrap_or("?")
    }

    fn kernel_from_cells(cells: [u8; 27]) -> sand3d_core::MovementKernel {
        let mut kernel = sand3d_core::MovementKernel::default();
        for (index, &priority) in cells.iter().enumerate() {
            if priority == 0 { continue; }
            let (dx, dy, dz) = sand3d_core::MovementKernel::coords_of(index);
            kernel.set_priority(dx, dy, dz, priority);
        }
        kernel
    }

    fn apply_inventory_actions(&mut self, actions: sand3d_ui::inventory::InventoryActions) {
        if let Some(id) = actions.select_material {
            self.selected_material = Material::from_u8(id);
            if let Some((slot, _)) = self.hotbar_slots.iter().enumerate().find(|(_, s)| **s == Some(id)) {
                self.selected_hotbar_slot = slot;
            }
        }
        if let Some((slot, id)) = actions.assign_hotbar {
            if slot < 9 {
                self.hotbar_slots[slot] = Some(id);
                self.selected_hotbar_slot = slot;
                self.selected_material = Material::from_u8(id);
            }
        }
        if let Some(draft) = actions.create_material {
            if let Some(runtime) = &mut self.runtime {
                let def = sand3d_core::MaterialDefinition::new(
                    draft.name,
                    sand3d_core::material::Rgba8::new(draft.color[0], draft.color[1], draft.color[2], draft.color[3]),
                    draft.density,
                    Self::kernel_from_cells(draft.kernel),
                );
                match runtime.create_material(def) {
                    Ok(mat) => {
                        self.inventory.status = Some(format!("Material creado: #{}", mat.as_u8()));
                        self.selected_material = mat;
                        // put in first empty hotbar slot
                        if let Some(slot) = self.hotbar_slots.iter().position(|s| s.is_none()) {
                            self.hotbar_slots[slot] = Some(mat.as_u8());
                            self.selected_hotbar_slot = slot;
                        }
                    }
                    Err(err) => { self.inventory.status = Some(format!("Error: {err}")); }
                }
            }
        }
        if let Some((id, draft)) = actions.update_material {
            if let Some(runtime) = &mut self.runtime {
                let def = sand3d_core::MaterialDefinition::new(
                    draft.name,
                    sand3d_core::material::Rgba8::new(draft.color[0], draft.color[1], draft.color[2], draft.color[3]),
                    draft.density,
                    Self::kernel_from_cells(draft.kernel),
                );
                match runtime.update_material(Material::from_u8(id), def) {
                    Ok(()) => { self.inventory.status = Some("Material actualizado".to_owned()); }
                    Err(err) => { self.inventory.status = Some(format!("Error: {err}")); }
                }
            }
        }
        if let Some(id) = actions.delete_material {
            if let Some(runtime) = &mut self.runtime {
                match runtime.remove_material(Material::from_u8(id)) {
                    Ok(()) => {
                        for slot in &mut self.hotbar_slots {
                            if *slot == Some(id) { *slot = None; }
                        }
                        if self.selected_material.as_u8() == id {
                            self.selected_material = Material::Sand;
                            self.selected_hotbar_slot = 0;
                        }
                        self.inventory.status = Some("Material eliminado".to_owned());
                        self.inventory.view = sand3d_ui::inventory::InventoryView::Grid;
                    }
                    Err(err) => { self.inventory.status = Some(format!("Error: {err}")); }
                }
            }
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
                    let average_us =
                        self.tick_time.as_secs_f64() * 1e6 / f64::from(self.tick_samples.max(1));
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

        self.ensure_hotbar_defaults();
        self.selected_material_from_hotbar();
        let entries = self.material_entries();
        let selected_name = self.selected_material_name().to_owned();
        let mut settings = UiSettings {
            menu_open: self.menu_open,
            brush_radius: self.brush_radius,
            brush_is_custom: self.brush_is_custom,
            custom_brush_radius: self.custom_brush_radius,
            edit_mode: self.edit_mode,
            selected_material_slot: self.selected_hotbar_slot,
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

        let mut inventory_state = self.inventory.clone();
        let mut hotbar_slots = self.hotbar_slots;
        let mut hotbar_actions = sand3d_ui::inventory::InventoryActions::default();
        let mut inventory_actions = sand3d_ui::inventory::InventoryActions::default();
        let ctx = self.egui_ctx.clone();
        let full_output = ctx.run_pass(raw_input, |ctx| {
            draw_hud(ctx, &stats, &settings, &selected_name);
            hotbar_actions = draw_hotbar(ctx, &mut settings, &mut hotbar_slots, &entries);
            if settings.menu_open {
                draw_menu(ctx, &mut settings, &stats);
            }
            if inventory_state.open {
                inventory_actions = sand3d_ui::inventory::draw_inventory_window(
                    ctx,
                    &mut inventory_state,
                    &entries,
                    &mut hotbar_slots,
                    &mut settings.selected_material_slot,
                );
            }
        });

        self.inventory = inventory_state;
        self.hotbar_slots = hotbar_slots;
        self.selected_hotbar_slot = settings.selected_material_slot;
        self.apply_ui_settings(settings, paused);
        self.apply_inventory_actions(hotbar_actions);
        self.apply_inventory_actions(inventory_actions);

        let egui::FullOutput {
            platform_output,
            mut textures_delta,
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
        // epaint 0.38 panics if a non-empty TexturesDelta is dropped without being cleared.
        textures_delta.clear();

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
                        "Sand3D - {:.0} FPS - tick {} - {} - {}",
                        self.fps,
                        tick,
                        self.edit_mode.label(),
                        self.selected_material_name()
                    ));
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
        self.edit_mode = settings.edit_mode;
        self.select_material_slot(settings.selected_material_slot);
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
                match runtime.reload_demo_scene() {
                    Ok(()) => {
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
                        PhysicalKey::Code(KeyCode::Escape | KeyCode::KeyI | KeyCode::KeyE)
                    )
        );
        if (self.menu_open || self.inventory.open) && egui_response.consumed && !menu_shortcut {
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
                            } else if self.inventory.open {
                                self.close_inventory();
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
                                self.inventory.open = false;
                                self.open_menu();
                            }
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyE) => {
                            if self.inventory.open {
                                self.close_inventory();
                            } else {
                                if self.menu_open {
                                    self.close_menu();
                                }
                                self.open_inventory();
                            }
                            return;
                        }
                        _ => {}
                    }
                }

                if self.menu_open || self.inventory.open {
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
                        self.place_selected_at_center();
                    }
                    PhysicalKey::Code(KeyCode::KeyC) if pressed => {
                        if let Some(runtime) = &mut self.runtime {
                            runtime.push(WorldCommand::Clear);
                        }
                        self.material_counts = Some((0, 0));
                    }
                    PhysicalKey::Code(code) if pressed => {
                        let logical_plus = matches!(event.logical_key.as_ref(), winit::keyboard::Key::Character("+" | "="));
                        let logical_minus = matches!(event.logical_key.as_ref(), winit::keyboard::Key::Character("-" | "_"));
                        if matches!(code, KeyCode::Digit0 | KeyCode::Numpad0) {
                            self.brush_radius = self.custom_brush_radius;
                            self.brush_is_custom = true;
                        } else if logical_plus || matches!(code, KeyCode::NumpadAdd | KeyCode::Equal | KeyCode::BracketRight) {
                            self.brush_radius = sand3d_ui::next_brush_radius(self.brush_radius);
                            self.brush_is_custom = false;
                        } else if logical_minus || matches!(code, KeyCode::NumpadSubtract | KeyCode::Minus | KeyCode::Slash) {
                            self.brush_radius = sand3d_ui::prev_brush_radius(self.brush_radius);
                            self.brush_is_custom = false;
                        } else if let Some(slot) =
                            digit_for_keycode(code).and_then(material_slot_for_digit)
                        {
                            self.select_material_slot(slot);
                        }
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.menu_open || self.inventory.open {
                    return;
                }
                let amount = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pos) => (pos.y as f32) / 120.0,
                };
                if amount.abs() < f32::EPSILON {
                    return;
                }
                let forward = amount > 0.0;
                let mut next = self.selected_hotbar_slot;
                for _ in 0..9 {
                    next = if forward { (next + 1) % 9 } else if next == 0 { 8 } else { next - 1 };
                    if self.hotbar_slots[next].is_some() {
                        self.selected_hotbar_slot = next;
                        self.selected_material_from_hotbar();
                        break;
                    }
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
                        MouseButton::Right => self.apply_raycast_brush(self.selected_material),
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

/// Runs the native demo until the user closes the window or presses Escape.
pub fn run() -> Result<(), Box<dyn Error>> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = Sand3dApp::default();
    event_loop.run_app(&mut app)?;
    Ok(())
}

fn digit_for_keycode(code: KeyCode) -> Option<u32> {
    Some(match code {
        KeyCode::Digit1 | KeyCode::Numpad1 => 1,
        KeyCode::Digit2 | KeyCode::Numpad2 => 2,
        KeyCode::Digit3 | KeyCode::Numpad3 => 3,
        KeyCode::Digit4 | KeyCode::Numpad4 => 4,
        KeyCode::Digit5 | KeyCode::Numpad5 => 5,
        KeyCode::Digit6 | KeyCode::Numpad6 => 6,
        KeyCode::Digit7 | KeyCode::Numpad7 => 7,
        KeyCode::Digit8 | KeyCode::Numpad8 => 8,
        KeyCode::Digit9 | KeyCode::Numpad9 => 9,
        _ => return None,
    })
}


