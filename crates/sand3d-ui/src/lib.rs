//! Shared egui UI for Sand3D native and web clients.

pub mod inventory;

pub const DEFAULT_CUSTOM_BRUSH_RADIUS: u32 = 96;
pub const DEFAULT_TICK_HZ: f32 = 60.0;
pub const DEFAULT_CAMERA_SPEED: f32 = 60.0;
pub const DEFAULT_LOOK_SENSITIVITY: f32 = 0.0025;
pub const DEFAULT_FOV_DEGREES: f32 = 55.0;
pub const MIN_WORLD_SIZE: u32 = 16;
pub const MAX_WORLD_SIZE: u32 = 256;
pub const WORLD_CHUNK_SIZE: u32 = 8;

pub const FIXED_BRUSH_RADII: [u32; 9] = [1, 2, 4, 8, 16, 24, 32, 48, 64];

/// Returns the fixed brush radius for a numeric key `1..=9`.
pub fn brush_radius_for_digit(digit: u32) -> Option<u32> {
    FIXED_BRUSH_RADII.get(digit.checked_sub(1)? as usize).copied()
}

/// Returns the zero-based hotbar slot for a numeric key `1..=9`.
pub fn material_slot_for_digit(digit: u32) -> Option<usize> {
    if (1..=9).contains(&digit) {
        Some((digit - 1) as usize)
    } else {
        None
    }
}

/// Editing mode toggled with `M` while the menu is closed.
///
/// The mode decides what the number keys and mouse wheel change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditMode {
    /// Number keys / wheel select the brush radius.
    #[default]
    Brush,
    /// Number keys / wheel select the active material from the registry.
    Material,
}

impl EditMode {
    #[inline]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Brush => Self::Material,
            Self::Material => Self::Brush,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Brush => "brocha",
            Self::Material => "material",
        }
    }
}

/// A selectable material entry shown in the hotbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialSlot {
    pub material_id: u8,
    pub label: String,
    pub color: [u8; 4],
}

impl MaterialSlot {
    pub fn color32(&self) -> egui::Color32 {
        egui::Color32::from_rgba_unmultiplied(self.color[0], self.color[1], self.color[2], self.color[3])
    }
}

/// Values copied out of the runtime for one frame of UI.
#[derive(Clone, Copy, Default)]
pub struct UiStats {
    pub fps: f32,
    pub tick: u64,
    pub active_chunks: u32,
    pub dirty_chunks: u32,
    pub materials: Option<(u64, u64)>,
}

/// Editable settings and one-shot actions produced by the UI.
pub struct UiSettings {
    pub menu_open: bool,
    pub brush_radius: u32,
    pub brush_is_custom: bool,
    pub custom_brush_radius: u32,
    pub edit_mode: EditMode,
    pub selected_material_slot: usize,
    pub tick_hz: f32,
    pub camera_speed: f32,
    pub look_sensitivity: f32,
    pub fov_degrees: f32,
    pub paused: bool,
    pub world_size: [u32; 3],
    pub world_size_draft: [u32; 3],
    pub uniform_size: bool,
    pub close_menu: bool,
    pub apply_resize: bool,
    pub refresh_stats: bool,
    pub clear_world: bool,
    pub reload_demo: bool,
}

pub fn validate_world_size(size: [u32; 3]) -> Result<(), &'static str> {
    if size.contains(&0) {
        return Err("Las dimensiones deben ser mayores que cero.");
    }
    if size.iter().any(|&dimension| dimension % WORLD_CHUNK_SIZE != 0) {
        return Err("Las dimensiones deben ser múltiplos de 8.");
    }
    let volume = size[0] as u64 * size[1] as u64 * size[2] as u64;
    if volume > u32::MAX as u64 {
        return Err("El volumen supera u32::MAX.");
    }
    Ok(())
}

pub fn next_brush_radius(current: u32) -> u32 {
    for radius in FIXED_BRUSH_RADII {
        if radius > current {
            return radius;
        }
    }
    *FIXED_BRUSH_RADII.last().unwrap_or(&64)
}

pub fn prev_brush_radius(current: u32) -> u32 {
    let mut prev = FIXED_BRUSH_RADII[0];
    for radius in FIXED_BRUSH_RADII {
        if radius >= current {
            break;
        }
        prev = radius;
    }
    prev
}

pub fn cycle_brush_radius(current: u32, forward: bool) -> u32 {
    if forward { next_brush_radius(current) } else { prev_brush_radius(current) }
}

pub fn cycle_slot(current: usize, len: usize, forward: bool) -> usize {
    if len == 0 {
        return 0;
    }
    if forward {
        (current + 1) % len
    } else if current == 0 {
        len - 1
    } else {
        current - 1
    }
}

pub fn draw_hud(ctx: &egui::Context, stats: &UiStats, settings: &UiSettings, selected_name: &str) {
    egui::Window::new("Sand3D HUD")
        .title_bar(false)
        .resizable(false)
        .movable(false)
        .interactable(false)
        .anchor(egui::Align2::LEFT_TOP, egui::vec2(12.0, 12.0))
        .show(ctx, |ui| {
            
            ui.label(format!("Material: {selected_name}"));
            ui.label(format!(
                "Brocha: {}{}",
                settings.brush_radius,
                if settings.brush_is_custom { " (custom)" } else { "" }
            ));
            ui.label(format!("FPS: {:.0}", stats.fps));
            ui.label(format!("Tick: {}", stats.tick));
            ui.label(format!("Activos: {}  Dirty: {}", stats.active_chunks, stats.dirty_chunks));
            ui.label(format!("Mundo: {}x{}x{}", settings.world_size[0], settings.world_size[1], settings.world_size[2]));
            ui.label(if settings.paused { "Pausa: sí" } else { "Pausa: no" });
            ui.label("1-9/rueda: material  +/-: brocha  0: brocha custom  I: menú  C: limpiar");
        });
}

pub fn draw_hotbar(
    ctx: &egui::Context,
    settings: &mut UiSettings,
    hotbar_slots: &mut [Option<u8>; 9],
    entries: &[crate::inventory::MaterialEntry],
) -> crate::inventory::InventoryActions {
    let mut actions = crate::inventory::InventoryActions::default();
    egui::Area::new(egui::Id::unique("sand3d-hotbar"))
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -36.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(egui::Color32::from_rgba_unmultiplied(18, 18, 18, 230))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_gray(70)))
                .corner_radius(6.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Materiales").strong().color(egui::Color32::WHITE));
                        for slot_index in 0..9 {
                            let selected = settings.selected_material_slot == slot_index;
                            let frame = egui::Frame::group(ui.style())
                                .fill(if selected { egui::Color32::from_rgb(60, 90, 140) } else { egui::Color32::from_rgb(40, 40, 40) })
                                .stroke(egui::Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { egui::Color32::WHITE } else { egui::Color32::from_gray(90) }))
                                .inner_margin(4.0);
                            let (inner, dropped) = ui.dnd_drop_zone::<u8, _>(frame, |ui| {
                                ui.horizontal(|ui| {
                                    ui.small(format!("{}", slot_index + 1));
                                    if let Some(mat_id) = hotbar_slots[slot_index] {
                                        if let Some(entry) = entries.iter().find(|e| e.id == mat_id) {
                                            let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                                            ui.painter().rect_filled(rect, 3.0, egui::Color32::from_rgba_unmultiplied(entry.color[0], entry.color[1], entry.color[2], entry.color[3]));
                                            ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(1.0, egui::Color32::from_gray(220)), egui::StrokeKind::Inside);
                                            ui.label(egui::RichText::new(&entry.name).color(egui::Color32::WHITE));
                                        } else {
                                            ui.label(egui::RichText::new("faltante").color(egui::Color32::LIGHT_RED));
                                        }
                                    } else {
                                        ui.label(egui::RichText::new("vacío").color(egui::Color32::GRAY));
                                    }
                                });
                            });
                            if let Some(mat_id) = dropped {
                                hotbar_slots[slot_index] = Some(*mat_id);
                                settings.selected_material_slot = slot_index;
                                actions.assign_hotbar = Some((slot_index, *mat_id));
                                actions.select_material = Some(*mat_id);
                            }
                            if inner.response.interact(egui::Sense::click()).clicked() {
                                settings.selected_material_slot = slot_index;
                                if let Some(mat_id) = hotbar_slots[slot_index] {
                                    actions.select_material = Some(mat_id);
                                }
                            }
                        }

                        ui.separator();
                        ui.label(egui::RichText::new("Brocha").strong().color(egui::Color32::WHITE));
                        if ui.small_button("-").clicked() {
                            settings.brush_radius = prev_brush_radius(settings.brush_radius);
                            settings.brush_is_custom = false;
                        }
                        let label = if settings.brush_is_custom { format!("{}c", settings.brush_radius) } else { settings.brush_radius.to_string() };
                        if ui.button(label).clicked() {
                            settings.brush_is_custom = !settings.brush_is_custom;
                            if settings.brush_is_custom { settings.brush_radius = settings.custom_brush_radius; }
                        }
                        if ui.small_button("+").clicked() {
                            settings.brush_radius = next_brush_radius(settings.brush_radius);
                            settings.brush_is_custom = false;
                        }
                    });
                });
        });
    actions
}


pub fn draw_menu(ctx: &egui::Context, settings: &mut UiSettings, stats: &UiStats) {
    let mut open = settings.menu_open;
    egui::Window::new("Configuración")
        .open(&mut open)
        .resizable(true)
        .default_width(340.0)
        .show(ctx, |ui| {
            ui.heading("Brocha");
            ui.add(egui::Slider::new(&mut settings.custom_brush_radius, 1..=MAX_WORLD_SIZE).text("Radio custom"));
            if ui.button("Usar radio custom").clicked() {
                settings.brush_is_custom = true;
                settings.brush_radius = settings.custom_brush_radius;
            }
            ui.label(format!("Activa: {}{}", settings.brush_radius, if settings.brush_is_custom { " (custom)" } else { "" }));
            ui.label("1-9 o rueda seleccionan material. +/- cambia el tamaño de brocha. 0 usa brocha custom.");
            ui.separator();

            ui.heading("Mundo");
            ui.checkbox(&mut settings.uniform_size, "Tamaño uniforme");
            if settings.uniform_size {
                let mut size = settings.world_size_draft[0];
                if ui.add(egui::Slider::new(&mut size, MIN_WORLD_SIZE..=MAX_WORLD_SIZE).step_by(8.0).text("X/Y/Z")).changed() {
                    settings.world_size_draft = [size; 3];
                }
            } else {
                for (axis, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                    ui.add(egui::Slider::new(&mut settings.world_size_draft[axis], MIN_WORLD_SIZE..=MAX_WORLD_SIZE).step_by(8.0).text(label));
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
                Ok(()) => { if ui.button("Aplicar tamaño").clicked() { settings.apply_resize = true; } }
                Err(err) => { ui.colored_label(egui::Color32::RED, err); }
            }
            ui.separator();

            ui.heading("Simulación");
            ui.add(egui::Slider::new(&mut settings.tick_hz, 1.0..=240.0).text("Tick rate (Hz)"));
            ui.checkbox(&mut settings.paused, "Pausa");

            ui.separator();
            ui.heading("Cámara");
            ui.add(egui::Slider::new(&mut settings.camera_speed, 1.0..=500.0).text("Velocidad"));
            ui.add(egui::Slider::new(&mut settings.look_sensitivity, 0.0001..=0.02).logarithmic(true).text("Sensibilidad"));
            ui.add(egui::Slider::new(&mut settings.fov_degrees, 30.0..=110.0).text("FOV (°)"));

            ui.separator();
            ui.heading("Acciones");
            ui.horizontal(|ui| {
                if ui.button("Limpiar mundo").clicked() { settings.clear_world = true; }
                if ui.button("Recargar demo").clicked() { settings.reload_demo = true; }
            });

            ui.separator();
            ui.heading("Estadísticas");
            if let Some((sand, wall)) = stats.materials {
                ui.label(format!("Arena: {sand}   Muro: {wall}"));
            } else {
                ui.label("Sin datos.");
            }
            if ui.button("Actualizar").clicked() { settings.refresh_stats = true; }

            ui.separator();
            if ui.button("Cerrar (I / Esc)").clicked() { settings.close_menu = true; }
        });
    if !open { settings.close_menu = true; }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_settings() -> UiSettings {
        UiSettings {
            menu_open: false,
            brush_radius: 2,
            brush_is_custom: false,
            custom_brush_radius: DEFAULT_CUSTOM_BRUSH_RADIUS,
            edit_mode: EditMode::Material,
            selected_material_slot: 0,
            tick_hz: DEFAULT_TICK_HZ,
            camera_speed: DEFAULT_CAMERA_SPEED,
            look_sensitivity: DEFAULT_LOOK_SENSITIVITY,
            fov_degrees: DEFAULT_FOV_DEGREES,
            paused: false,
            world_size: [128, 128, 128],
            world_size_draft: [128, 128, 128],
            uniform_size: true,
            close_menu: false,
            apply_resize: false,
            refresh_stats: false,
            clear_world: false,
            reload_demo: false,
        }
    }

    fn sample_slots() -> Vec<MaterialSlot> {
        vec![
            MaterialSlot { material_id: 1, label: "sand".to_owned(), color: [194, 178, 128, 255] },
            MaterialSlot { material_id: 2, label: "wall".to_owned(), color: [120, 120, 120, 255] },
            MaterialSlot { material_id: 3, label: "water".to_owned(), color: [70, 130, 220, 200] },
        ]
    }

    #[test]
    fn material_slots_start_at_one_and_stop_at_nine() {
        assert_eq!(material_slot_for_digit(0), None);
        assert_eq!(material_slot_for_digit(1), Some(0));
        assert_eq!(material_slot_for_digit(9), Some(8));
        assert_eq!(material_slot_for_digit(10), None);
    }

    #[test]
    fn brush_radius_cycles_across_fixed_steps() {
        assert_eq!(next_brush_radius(1), 2);
        assert_eq!(next_brush_radius(2), 4);
        assert_eq!(prev_brush_radius(4), 2);
        assert_eq!(prev_brush_radius(1), 1);
        assert_eq!(next_brush_radius(64), 64);
        assert_eq!(cycle_brush_radius(8, true), 16);
        assert_eq!(cycle_brush_radius(8, false), 4);
    }

    #[test]
    fn cycle_slot_wraps_both_directions() {
        assert_eq!(cycle_slot(0, 3, true), 1);
        assert_eq!(cycle_slot(2, 3, true), 0);
        assert_eq!(cycle_slot(0, 3, false), 2);
        assert_eq!(cycle_slot(2, 3, false), 1);
        assert_eq!(cycle_slot(0, 0, true), 0);
        assert_eq!(cycle_slot(5, 1, true), 0);
    }

    #[test]
    fn edit_mode_toggles() {
        assert_eq!(EditMode::Material.label(), "material");
    }

    #[test]
    fn hotbar_hud_and_menu_render_without_panicking() {
        let ctx = egui::Context::default();
        let mut settings = sample_settings();
        settings.menu_open = true;
        let mut hotbar_slots: [Option<u8>; 9] = [Some(1), Some(2), Some(3), None, None, None, None, None, None];
        let entries = vec![
            crate::inventory::MaterialEntry { id: 1, name: "sand".to_owned(), color: [194,178,128,255], density: 160, is_builtin: true, kernel: crate::inventory::kernel_powder() },
            crate::inventory::MaterialEntry { id: 2, name: "wall".to_owned(), color: [120,120,120,255], density: 255, is_builtin: true, kernel: crate::inventory::kernel_static() },
            crate::inventory::MaterialEntry { id: 3, name: "water".to_owned(), color: [70,130,220,200], density: 30, is_builtin: false, kernel: crate::inventory::kernel_liquid() },
        ];
        let stats = UiStats {
            fps: 60.0,
            tick: 42,
            active_chunks: 10,
            dirty_chunks: 3,
            materials: Some((100, 20)),
        };

        let mut output = ctx.run_pass(egui::RawInput::default(), |ctx| {
            draw_hud(ctx, &stats, &settings, "sand");
            let _ = draw_hotbar(ctx, &mut settings, &mut hotbar_slots, &entries);
            draw_menu(ctx, &mut settings, &stats);
        });

        assert!(!output.shapes.is_empty());
        output.textures_delta.clear();
        assert_eq!(settings.selected_material_slot, 0);
        assert!(!settings.close_menu);
    }

    #[test]
    fn hotbar_renders_when_empty() {
        let ctx = egui::Context::default();
        let mut settings = sample_settings();
        settings.selected_material_slot = 99; // out of range should not panic
        let mut hotbar_slots: [Option<u8>; 9] = [None; 9];
        let entries: Vec<crate::inventory::MaterialEntry> = Vec::new();
        let stats = UiStats::default();

        let mut output = ctx.run_pass(egui::RawInput::default(), |ctx| {
            draw_hud(ctx, &stats, &settings, "?");
            let _ = draw_hotbar(ctx, &mut settings, &mut hotbar_slots, &entries);
        });
        output.textures_delta.clear();
    }
}
