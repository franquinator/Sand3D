use super::{MAX_WORLD_SIZE, MIN_WORLD_SIZE, WORLD_CHUNK_SIZE};

/// Values copied out of the runtime for one frame of UI.
#[derive(Clone, Copy, Default)]
pub(super) struct UiStats {
    pub(super) fps: f32,
    pub(super) tick: u64,
    pub(super) active_chunks: u32,
    pub(super) dirty_chunks: u32,
    pub(super) materials: Option<(u64, u64)>,
}

/// Editable settings and one-shot actions produced by the UI.
pub(super) struct UiSettings {
    pub(super) menu_open: bool,
    pub(super) brush_radius: u32,
    pub(super) brush_is_custom: bool,
    pub(super) custom_brush_radius: u32,
    pub(super) tick_hz: f32,
    pub(super) camera_speed: f32,
    pub(super) look_sensitivity: f32,
    pub(super) fov_degrees: f32,
    pub(super) paused: bool,
    pub(super) world_size: [u32; 3],
    pub(super) world_size_draft: [u32; 3],
    pub(super) uniform_size: bool,
    pub(super) close_menu: bool,
    pub(super) apply_resize: bool,
    pub(super) refresh_stats: bool,
    pub(super) clear_world: bool,
    pub(super) reload_demo: bool,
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

pub(super) fn draw_hud(ctx: &egui::Context, stats: &UiStats, settings: &UiSettings) {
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

pub(super) fn draw_menu(ctx: &egui::Context, settings: &mut UiSettings, stats: &UiStats) {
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
