use super::*;

pub(super) struct App {
    pub(super) canvas: HtmlCanvasElement,
    pub(super) renderer: Renderer,
    pub(super) runtime: SandRuntime,
    pub(super) camera_pos: glam::Vec3,
    pub(super) camera_yaw: f32,
    pub(super) camera_pitch: f32,
    pub(super) move_fwd: bool,
    pub(super) move_back: bool,
    pub(super) move_left: bool,
    pub(super) move_right: bool,
    pub(super) move_up: bool,
    pub(super) move_down: bool,
    pub(super) last_ms: f64,
    pub(super) sim_accum_ms: f64,
    pub(super) tick_count: u64,
    pub(super) fps_frames: u32,
    pub(super) fps_last_ms: f64,
    pub(super) fps: f32,
    pub(super) brush_radius: u32,
    pub(super) brush_is_custom: bool,
    pub(super) custom_brush_radius: u32,
    pub(super) edit_mode: EditMode,
    pub(super) selected_material: Material,
    pub(super) selected_hotbar_slot: usize,
    pub(super) hotbar_slots: [Option<u8>; 9],
    pub(super) inventory: sand3d_ui::inventory::InventoryUiState,
    pub(super) tick_hz: f32,
    pub(super) camera_speed: f32,
    pub(super) look_sensitivity: f32,
    pub(super) fov_degrees: f32,
    pub(super) menu_open: bool,
    pub(super) auto_paused_for_menu: bool,
    pub(super) uniform_world_size: bool,
    pub(super) world_size_draft: [u32; 3],
    pub(super) material_counts: Option<(u64, u64)>,
    pub(super) egui_ctx: egui::Context,
    pub(super) egui_renderer: EguiRenderer,
    pub(super) egui_events: Vec<egui::Event>,
    pub(super) egui_modifiers: egui::Modifiers,
    pub(super) pointer_pos: Option<egui::Pos2>,
    pub(super) pixels_per_point: f32,
}

impl App {
    pub(super) fn forward(&self) -> glam::Vec3 {
        let pitch = self.camera_pitch.clamp(-1.45, 1.45);
        let cp = pitch.cos();
        glam::Vec3::new(
            self.camera_yaw.cos() * cp,
            pitch.sin(),
            self.camera_yaw.sin() * cp,
        )
        .normalize_or_zero()
    }

    pub(super) fn update_camera(&mut self, dt: f32) {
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

    pub(super) fn camera(&self) -> Camera {
        let eye = self.camera_pos;
        Camera::look_at(
            eye,
            eye + self.forward(),
            glam::Vec3::Y,
            self.fov_degrees.to_radians(),
        )
    }

    pub(super) fn resize_to_window(&mut self, window: &Window) {
        let dpr = window.device_pixel_ratio().max(1.0) as f32;
        self.pixels_per_point = dpr;
        let width = (window
            .inner_width()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(1280.0)
            * dpr as f64) as u32;
        let height = (window
            .inner_height()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(720.0)
            * dpr as f64) as u32;
        let width = width.max(1);
        let height = height.max(1);
        if self.canvas.width() != width || self.canvas.height() != height {
            self.canvas.set_width(width);
            self.canvas.set_height(height);
            let _ = self
                .canvas
                .style()
                .set_property("width", &format!("{}px", (width as f32 / dpr) as u32));
            let _ = self
                .canvas
                .style()
                .set_property("height", &format!("{}px", (height as f32 / dpr) as u32));
            self.renderer.resize(width, height);
        }
    }

    pub(super) fn reset_movement(&mut self) {
        self.move_fwd = false;
        self.move_back = false;
        self.move_left = false;
        self.move_right = false;
        self.move_up = false;
        self.move_down = false;
    }

    pub(super) fn open_menu(&mut self) {
        if self.menu_open {
            return;
        }
        self.menu_open = true;
        let _ = document().exit_pointer_lock();
        self.reset_movement();
        self.refresh_material_counts();
        if self.runtime.is_paused() {
            self.auto_paused_for_menu = false;
        } else {
            self.runtime.pause();
            self.auto_paused_for_menu = true;
        }
    }

    pub(super) fn close_menu(&mut self) {
        if !self.menu_open {
            return;
        }
        self.menu_open = false;
        if self.auto_paused_for_menu {
            self.runtime.resume();
            self.auto_paused_for_menu = false;
        }
    }

    pub(super) fn refresh_material_counts(&mut self) {
        let world = self.runtime.world();
        self.material_counts = Some((
            world.count_material(Material::Sand),
            world.count_material(Material::Wall),
        ));
    }

    pub(super) fn clamp_camera_to_world(&mut self, size: [u32; 3]) {
        let max = |dimension: u32| (dimension as f32 - 1.0).max(1.0);
        self.camera_pos.x = self.camera_pos.x.clamp(0.0, max(size[0]));
        self.camera_pos.y = self.camera_pos.y.clamp(0.0, max(size[1]));
        self.camera_pos.z = self.camera_pos.z.clamp(0.0, max(size[2]));
    }

    pub(super) fn apply_raycast_brush(&mut self, material: Material) {
        let origin = self.camera_pos.to_array();
        let dir = self.forward().to_array();
        let radius = self.brush_radius;
        let fallback = {
            let p = self.camera_pos + self.forward() * 8.0;
            [p.x, p.y, p.z]
        };
        let hit = raycast(self.runtime.world(), origin, dir, REACH);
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
            let size = self.runtime.world().config().size;
            Some([
                (fallback[0].round() as i32).clamp(1, size[0] as i32 - 2),
                (fallback[1].round() as i32).clamp(1, size[1] as i32 - 2),
                (fallback[2].round() as i32).clamp(1, size[2] as i32 - 2),
            ])
        });
        if let Some(center) = center {
            self.runtime.push(WorldCommand::Brush {
                center,
                radius,
                material,
            });
        }
    }

    pub(super) fn place_selected_at_center(&mut self) {
        let radius = self.brush_radius;
        let material = self.selected_material;
        let size = self.runtime.world().config().size;
        self.runtime.push(WorldCommand::Brush {
            center: [
                (size[0] / 2) as i32,
                (size[1] / 2) as i32,
                (size[2] / 2) as i32,
            ],
            radius,
            material,
        });
    }

    pub(super) fn material_entries(&self) -> Vec<sand3d_ui::inventory::MaterialEntry> {
        self.runtime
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

    pub(super) fn ensure_hotbar_defaults(&mut self) {
        if self.hotbar_slots.iter().any(|s| s.is_some()) { return; }
        let entries = self.material_entries();
        for (i, entry) in entries.into_iter().take(9).enumerate() {
            self.hotbar_slots[i] = Some(entry.id);
        }
    }

    pub(super) fn selected_material_from_hotbar(&mut self) {
        if let Some(Some(id)) = self.hotbar_slots.get(self.selected_hotbar_slot) {
            self.selected_material = Material::from_u8(*id);
        }
    }

    /// Selects a hotbar slot by index.
    pub(super) fn select_material_slot(&mut self, display_slot: usize) {
        if display_slot < 9 {
            self.selected_hotbar_slot = display_slot;
            self.selected_material_from_hotbar();
        }
    }

    pub(super) fn selected_material_name(&self) -> &str {
        self.runtime
            .world()
            .material_definition(self.selected_material)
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

    pub(super) fn apply_inventory_actions(&mut self, actions: sand3d_ui::inventory::InventoryActions) {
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
            let def = sand3d_core::MaterialDefinition::new(
                draft.name,
                sand3d_core::material::Rgba8::new(draft.color[0], draft.color[1], draft.color[2], draft.color[3]),
                draft.density,
                Self::kernel_from_cells(draft.kernel),
            );
            match self.runtime.create_material(def) {
                Ok(mat) => {
                    self.inventory.status = Some(format!("Material creado: #{}", mat.as_u8()));
                    self.selected_material = mat;
                    if let Some(slot) = self.hotbar_slots.iter().position(|s| s.is_none()) {
                        self.hotbar_slots[slot] = Some(mat.as_u8());
                        self.selected_hotbar_slot = slot;
                    }
                }
                Err(err) => { self.inventory.status = Some(format!("Error: {err}")); }
            }
        }
        if let Some((id, draft)) = actions.update_material {
            let def = sand3d_core::MaterialDefinition::new(
                draft.name,
                sand3d_core::material::Rgba8::new(draft.color[0], draft.color[1], draft.color[2], draft.color[3]),
                draft.density,
                Self::kernel_from_cells(draft.kernel),
            );
            match self.runtime.update_material(Material::from_u8(id), def) {
                Ok(()) => { self.inventory.status = Some("Material actualizado".to_owned()); }
                Err(err) => { self.inventory.status = Some(format!("Error: {err}")); }
            }
        }
        if let Some(id) = actions.delete_material {
            match self.runtime.remove_material(Material::from_u8(id)) {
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

    pub(super) fn open_inventory(&mut self) {
        if self.inventory.open { return; }
        self.inventory.open = true;
        self.reset_movement();
        self.ensure_hotbar_defaults();
        if self.runtime.is_paused() { self.auto_paused_for_menu = false; }
        else { self.runtime.pause(); self.auto_paused_for_menu = true; }
    }

    pub(super) fn close_inventory(&mut self) {
        if !self.inventory.open { return; }
        self.inventory.open = false;
        if self.auto_paused_for_menu && !self.menu_open {
            self.runtime.resume();
            self.auto_paused_for_menu = false;
        }
    }

    pub(super) fn apply_ui_settings(&mut self, settings: UiSettings, paused_before: bool) {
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
            if settings.paused {
                self.runtime.pause();
            } else {
                self.runtime.resume();
            }
            self.auto_paused_for_menu = false;
        }

        if settings.clear_world {
            self.runtime.push(WorldCommand::Clear);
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
                match self.runtime.resize_world(config) {
                    Ok(()) => {
                        self.world_size_draft = config.size;
                        self.material_counts = None;
                        self.clamp_camera_to_world(config.size);
                        self.renderer.invalidate_world_cache();
                    }
                    Err(err) => {
                        web_sys::console::warn_1(&JsValue::from_str(&format!(
                            "World resize failed: {err}"
                        )));
                    }
                }
            }
        }

        if settings.reload_demo {
            match self.runtime.reload_demo_scene() {
                Ok(()) => {
                    self.material_counts = None;
                    self.renderer.invalidate_world_cache();
                }
                Err(err) => {
                    web_sys::console::warn_1(&JsValue::from_str(&format!(
                        "Demo scene rebuild failed: {err}"
                    )));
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
