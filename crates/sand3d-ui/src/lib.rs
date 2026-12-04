//! Shared egui UI for Sand3D native and web clients.

pub const DEFAULT_CUSTOM_BRUSH_RADIUS: u32 = 96;
pub const DEFAULT_TICK_HZ: f32 = 60.0;
pub const DEFAULT_CAMERA_SPEED: f32 = 60.0;
pub const DEFAULT_LOOK_SENSITIVITY: f32 = 0.0025;
pub const DEFAULT_FOV_DEGREES: f32 = 55.0;
pub const MIN_WORLD_SIZE: u32 = 16;
pub const MAX_WORLD_SIZE: u32 = 256;
pub const WORLD_CHUNK_SIZE: u32 = 8;

pub const FIXED_BRUSH_RADII: [(u32, u32); 9] = [
    (1, 1),
    (2, 2),
    (3, 4),
    (4, 8),
    (5, 16),
    (6, 24),
    (7, 32),
    (8, 48),
    (9, 64),
];

/// Returns the fixed brush radius for a numeric key `1..=9`.
pub fn brush_radius_for_digit(digit: u32) -> Option<u32> {
    FIXED_BRUSH_RADII
        .iter()
        .find_map(|(key, radius)| (*key == digit).then_some(*radius))
}

/// Returns the zero-based material slot for a numeric key `1..=9`.
pub fn material_slot_for_digit(digit: u32) -> Option<usize> {
    if (1..=9).contains(&digit) {
        Some((digit - 1) as usize)
    } else {
        None
    }
}

/// Editing mode toggled with `M` while the menu is closed.
///
/// There is no inventory UI yet. The mode decides what the number keys do:
/// select the brush radius or select a registered material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditMode {
    /// Number keys select the brush radius; clicks paint the active material.
    #[default]
    Brush,
    /// Number keys select the active material from the registry.
    Material,
}

impl EditMode {
    /// Returns the other mode.
    #[inline]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Brush => Self::Material,
            Self::Material => Self::Brush,
        }
    }

    /// Short label for status output.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Brush => "brocha",
            Self::Material => "material",
        }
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

pub fn draw_hud(ctx: &egui::Context, stats: &UiStats, settings: &UiSettings) {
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

pub fn draw_menu(ctx: &egui::Context, settings: &mut UiSettings, stats: &UiStats) {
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
            ui.add(egui::Slider::new(&mut settings.tick_hz, 1.0..=240.0).text("Tick rate (Hz)"));
            ui.checkbox(&mut settings.paused, "Pausa");

            ui.separator();
            ui.heading("Cámara");
            ui.add(egui::Slider::new(&mut settings.camera_speed, 1.0..=500.0).text("Velocidad"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_mode_toggles_between_brush_and_material() {
        assert_eq!(EditMode::default(), EditMode::Brush);
        assert_eq!(EditMode::Brush.toggled(), EditMode::Material);
        assert_eq!(EditMode::Material.toggled(), EditMode::Brush);
    }

    #[test]
    fn material_slots_start_at_one_and_stop_at_nine() {
        assert_eq!(material_slot_for_digit(0), None);
        assert_eq!(material_slot_for_digit(1), Some(0));
        assert_eq!(material_slot_for_digit(9), Some(8));
        assert_eq!(material_slot_for_digit(10), None);
    }
}
