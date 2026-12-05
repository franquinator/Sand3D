

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelPreset {
    Static,
    Powder,
    Liquid,
    Gas,
    Custom,
}

impl KernelPreset {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Static => "Static",
            Self::Powder => "Powder",
            Self::Liquid => "Liquid",
            Self::Gas => "Gas",
            Self::Custom => "Personalizado",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialEntry {
    pub id: u8,
    pub name: String,
    pub color: [u8; 4],
    pub density: u8,
    pub is_builtin: bool,
    pub kernel: [u8; 27],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialDraft {
    pub name: String,
    pub color: [u8; 4],
    pub density: u8,
    pub kernel: [u8; 27],
    pub preset: KernelPreset,
}

impl MaterialDraft {
    pub fn from_entry(entry: &MaterialEntry) -> Self {
        Self {
            name: entry.name.clone(),
            color: entry.color,
            density: entry.density,
            kernel: entry.kernel,
            preset: detect_kernel_preset(entry.kernel),
        }
    }

    pub fn new_blank() -> Self {
        Self {
            name: "nuevo_material".to_owned(),
            color: [200, 200, 200, 255],
            density: 128,
            kernel: [0; 27],
            preset: KernelPreset::Static,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InventoryView {
    Grid,
    Edit { material_id: Option<u8> },
}

#[derive(Clone, Debug)]
pub struct InventoryUiState {
    pub open: bool,
    pub search: String,
    pub view: InventoryView,
    pub draft: MaterialDraft,
    pub status: Option<String>,
}

impl Default for InventoryUiState {
    fn default() -> Self {
        Self {
            open: false,
            search: String::new(),
            view: InventoryView::Grid,
            draft: MaterialDraft::new_blank(),
            status: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct InventoryActions {
    pub select_material: Option<u8>,
    pub assign_hotbar: Option<(usize, u8)>,
    pub create_material: Option<MaterialDraft>,
    pub update_material: Option<(u8, MaterialDraft)>,
    pub delete_material: Option<u8>,
}

pub fn detect_kernel_preset(kernel: [u8; 27]) -> KernelPreset {
    if kernel == kernel_static() {
        KernelPreset::Static
    } else if kernel == kernel_powder() {
        KernelPreset::Powder
    } else if kernel == kernel_liquid() {
        KernelPreset::Liquid
    } else if kernel == kernel_gas() {
        KernelPreset::Gas
    } else {
        KernelPreset::Custom
    }
}

pub fn kernel_for_preset(preset: KernelPreset) -> Option<[u8; 27]> {
    Some(match preset {
        KernelPreset::Static => kernel_static(),
        KernelPreset::Powder => kernel_powder(),
        KernelPreset::Liquid => kernel_liquid(),
        KernelPreset::Gas => kernel_gas(),
        KernelPreset::Custom => return None,
    })
}

fn idx(x: i8, y: i8, z: i8) -> usize {
    ((x + 1) as usize) + 3 * ((y + 1) as usize) + 9 * ((z + 1) as usize)
}

pub fn kernel_static() -> [u8; 27] { [0; 27] }

pub fn kernel_powder() -> [u8; 27] {
    let mut k = [0u8; 27];
    k[idx(0, -1, 0)] = 1;
    for (x, z) in [(-1, 0), (1, 0), (0, -1), (0, 1)] { k[idx(x, -1, z)] = 2; }
    k
}

pub fn kernel_liquid() -> [u8; 27] {
    let mut k = kernel_powder();
    for (x, z) in [(-1, 0), (1, 0), (0, -1), (0, 1)] { k[idx(x, 0, z)] = 3; }
    k
}

pub fn kernel_gas() -> [u8; 27] {
    let mut k = [0u8; 27];
    k[idx(0, 1, 0)] = 1;
    for (x, z) in [(-1, 0), (1, 0), (0, -1), (0, 1)] { k[idx(x, 1, z)] = 2; }
    for (x, z) in [(-1, 0), (1, 0), (0, -1), (0, 1)] { k[idx(x, 0, z)] = 3; }
    k
}
pub fn draw_inventory_window(
    ctx: &egui::Context,
    state: &mut InventoryUiState,
    entries: &[MaterialEntry],
    hotbar_slots: &mut [Option<u8>; 9],
    selected_hotbar_slot: &mut usize,
) -> InventoryActions {
    let mut actions = InventoryActions::default();
    let mut open = state.open;
    egui::Window::new("Inventario / Materiales")
        .open(&mut open)
        .resizable(true)
        .default_width(760.0)
        .default_height(520.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Buscar:");
                ui.text_edit_singleline(&mut state.search);
                if ui.button("+ Nuevo material").clicked() {
                    state.view = InventoryView::Edit { material_id: None };
                    state.draft = MaterialDraft::new_blank();
                    state.status = None;
                }
            });
            if let Some(status) = &state.status {
                ui.colored_label(egui::Color32::from_rgb(120, 220, 120), status);
            }
            ui.separator();

            match state.view {
                InventoryView::Grid => {
                    draw_material_grid(ui, state, entries, &mut actions);
                    ui.separator();
                    draw_hotbar_editor(ui, hotbar_slots, selected_hotbar_slot, entries, &mut actions);
                }
                InventoryView::Edit { material_id } => {
                    draw_material_editor(ui, state, material_id, entries, &mut actions);
                }
            }
        });
    if !open {
        state.open = false;
    }
    actions
}

fn draw_material_grid(
    ui: &mut egui::Ui,
    state: &mut InventoryUiState,
    entries: &[MaterialEntry],
    actions: &mut InventoryActions,
) {
    let search = state.search.to_lowercase();
    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for entry in entries {
                if !search.is_empty() {
                    let hay = format!("{} {}", entry.name.to_lowercase(), entry.id);
                    if !hay.contains(&search) {
                        continue;
                    }
                }
                let frame = egui::Frame::group(ui.style())
                    .fill(egui::Color32::from_rgb(35, 35, 35))
                    .inner_margin(6.0);
                let item_id = ui.make_persistent_id(("mat-item", entry.id));
                let inner = ui.dnd_drag_source(item_id, entry.id, |ui| {
                    frame.show(ui, |ui| {
                        ui.set_min_width(72.0);
                        ui.vertical(|ui| {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(48.0, 48.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 4.0, egui::Color32::from_rgba_unmultiplied(entry.color[0], entry.color[1], entry.color[2], entry.color[3]));
                            ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0, egui::Color32::WHITE), egui::StrokeKind::Inside);
                            ui.label(egui::RichText::new(&entry.name).color(egui::Color32::WHITE));
                            ui.small(format!("#{}", entry.id));
                        });
                    });
                });
                let response = inner.response.interact(egui::Sense::click());
                if response.clicked() {
                    actions.select_material = Some(entry.id);
                }
                response.context_menu(|ui| {
                    if ui.button("Editar").clicked() {
                        state.view = InventoryView::Edit { material_id: Some(entry.id) };
                        state.draft = MaterialDraft::from_entry(entry);
                        state.status = None;
                        ui.close();
                    }
                    if ui.button("Duplicar").clicked() {
                        state.view = InventoryView::Edit { material_id: None };
                        let mut draft = MaterialDraft::from_entry(entry);
                        draft.name = format!("{}_copy", draft.name);
                        state.draft = draft;
                        state.status = None;
                        ui.close();
                    }
                    let delete_btn = ui.add_enabled(!entry.is_builtin, egui::Button::new("Eliminar"));
                    if delete_btn.clicked() {
                        actions.delete_material = Some(entry.id);
                        ui.close();
                    }
                });
                response.on_hover_text(format!("{} (id {}, densidad {})", entry.name, entry.id, entry.density));
            }
        });
    });
}

fn draw_hotbar_editor(
    ui: &mut egui::Ui,
    hotbar_slots: &mut [Option<u8>; 9],
    selected_hotbar_slot: &mut usize,
    entries: &[MaterialEntry],
    actions: &mut InventoryActions,
) {
    ui.label(egui::RichText::new("Hotbar (arrastra materiales aquí)").strong());
    ui.horizontal(|ui| {
        for slot_index in 0..9 {
            let selected = *selected_hotbar_slot == slot_index;
            let frame = egui::Frame::group(ui.style())
                .fill(if selected { egui::Color32::from_rgb(55, 80, 120) } else { egui::Color32::from_rgb(35, 35, 35) })
                .stroke(egui::Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { egui::Color32::WHITE } else { egui::Color32::from_gray(90) }))
                .inner_margin(6.0);
            let (inner, dropped) = ui.dnd_drop_zone::<u8, _>(frame, |ui| {
                ui.set_min_width(64.0);
                ui.set_min_height(52.0);
                ui.vertical(|ui| {
                    ui.small(format!("{}", slot_index + 1));
                    if let Some(mat_id) = hotbar_slots[slot_index] {
                        if let Some(entry) = entries.iter().find(|e| e.id == mat_id) {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 4.0, egui::Color32::from_rgba_unmultiplied(entry.color[0], entry.color[1], entry.color[2], entry.color[3]));
                            ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0, egui::Color32::WHITE), egui::StrokeKind::Inside);
                            ui.small(&entry.name);
                        } else {
                            ui.small("faltante");
                        }
                    } else {
                        ui.small("vacío");
                    }
                });
            });
            if let Some(mat_id) = dropped {
                hotbar_slots[slot_index] = Some(*mat_id);
                actions.assign_hotbar = Some((slot_index, *mat_id));
                *selected_hotbar_slot = slot_index;
                actions.select_material = Some(*mat_id);
            }
            if inner.response.interact(egui::Sense::click()).clicked() {
                *selected_hotbar_slot = slot_index;
                if let Some(mat_id) = hotbar_slots[slot_index] {
                    actions.select_material = Some(mat_id);
                }
            }
            inner.response.context_menu(|ui| {
                if ui.button("Vaciar slot").clicked() {
                    hotbar_slots[slot_index] = None;
                    ui.close();
                }
            });
        }
    });
}
fn draw_material_editor(
    ui: &mut egui::Ui,
    state: &mut InventoryUiState,
    material_id: Option<u8>,
    entries: &[MaterialEntry],
    actions: &mut InventoryActions,
) {
    ui.horizontal(|ui| {
        if ui.button("← Volver al inventario").clicked() {
            state.view = InventoryView::Grid;
            state.status = None;
        }
        if let Some(id) = material_id {
            ui.label(format!("Editando material #{id}"));
            if let Some(entry) = entries.iter().find(|e| e.id == id) {
                if ui.button("Recargar desde actual").clicked() {
                    state.draft = MaterialDraft::from_entry(entry);
                    state.status = None;
                }
            }
        } else {
            ui.label("Nuevo material");
        }
    });
    ui.separator();

    ui.horizontal(|ui| {
        ui.label("Nombre:");
        ui.text_edit_singleline(&mut state.draft.name);
    });
    ui.horizontal(|ui| {
        ui.label("Color:");
        let mut color = egui::Color32::from_rgba_unmultiplied(state.draft.color[0], state.draft.color[1], state.draft.color[2], state.draft.color[3]);
        if egui::color_picker::color_edit_button_srgba(ui, &mut color, egui::color_picker::Alpha::Opaque).changed() {
            let arr = color.to_array();
            state.draft.color = arr;
        }
        ui.label("R"); ui.add(egui::DragValue::new(&mut state.draft.color[0]).speed(1.0));
        ui.label("G"); ui.add(egui::DragValue::new(&mut state.draft.color[1]).speed(1.0));
        ui.label("B"); ui.add(egui::DragValue::new(&mut state.draft.color[2]).speed(1.0));
        ui.label("A"); ui.add(egui::DragValue::new(&mut state.draft.color[3]).speed(1.0));
    });
    ui.horizontal(|ui| {
        ui.label("Densidad:");
        ui.add(egui::DragValue::new(&mut state.draft.density).range(0..=255).speed(1.0));
    });

    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Kernel preset:");
        let current = state.draft.preset;
        egui::ComboBox::from_id_salt("kernel-preset")
            .selected_text(current.label())
            .show_ui(ui, |ui| {
                for preset in [KernelPreset::Static, KernelPreset::Powder, KernelPreset::Liquid, KernelPreset::Gas, KernelPreset::Custom] {
                    if ui.selectable_label(current == preset, preset.label()).clicked() {
                        state.draft.preset = preset;
                        if let Some(kernel) = kernel_for_preset(preset) {
                            state.draft.kernel = kernel;
                        }
                    }
                }
            });
        if state.draft.preset == KernelPreset::Custom {
            ui.colored_label(egui::Color32::YELLOW, "Personalizado");
        }
    });
    ui.label("Cada celda es editable: 0 = no mover, 1..255 = prioridad (menor primero).");
    ui.add_space(4.0);

    // 3 layers: Y=+1, Y=0, Y=-1
    ui.horizontal(|ui| {
        for (label, y) in [("Y = +1 (arriba)", 1i8), ("Y = 0 (medio)", 0i8), ("Y = -1 (abajo)", -1i8)] {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(label).strong());
                egui::Grid::new(format!("kernel-y-{y}")).spacing([4.0, 4.0]).show(ui, |ui| {
                    ui.label(""); ui.label("z-1"); ui.label("z0"); ui.label("z+1"); ui.end_row();
                    for x in [-1i8, 0, 1] {
                        ui.label(format!("x{}", x));
                        for z in [-1i8, 0, 1] {
                            let index = idx(x, y, z);
                            let is_center = x == 0 && y == 0 && z == 0;
                            if is_center {
                                ui.add_enabled(false, egui::DragValue::new(&mut 0u8).prefix("██ "));
                            } else {
                                let mut val = state.draft.kernel[index];
                                let resp = ui.add(egui::DragValue::new(&mut val).range(0..=255).speed(0.1));
                                if resp.changed() {
                                    state.draft.kernel[index] = val;
                                    state.draft.preset = KernelPreset::Custom;
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
            });
            ui.add_space(12.0);
        }
    });

    ui.separator();
    ui.horizontal(|ui| {
        let can_save = !state.draft.name.trim().is_empty();
        if ui.add_enabled(can_save, egui::Button::new("Guardar cambios")).clicked() {
            if let Some(id) = material_id {
                actions.update_material = Some((id, state.draft.clone()));
            } else {
                actions.create_material = Some(state.draft.clone());
            }
        }
        if ui.add_enabled(can_save, egui::Button::new("Crear nuevo")).clicked() {
            actions.create_material = Some(state.draft.clone());
        }
        if let Some(id) = material_id {
            let is_builtin = entries.iter().find(|e| e.id == id).map(|e| e.is_builtin).unwrap_or(true);
            if ui.add_enabled(!is_builtin, egui::Button::new("Eliminar")).clicked() {
                actions.delete_material = Some(id);
            }
        }
        if ui.button("Volver").clicked() {
            state.view = InventoryView::Grid;
            state.status = None;
        }
    });
}

pub fn draft_to_definition(draft: &MaterialDraft) -> (String, [u8; 4], u8, [u8; 27]) {
    (draft.name.clone(), draft.color, draft.density, draft.kernel)
}
