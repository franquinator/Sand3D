use std::cell::RefCell;
use std::rc::Rc;

use egui_wgpu::{Renderer as EguiRenderer, RendererOptions, ScreenDescriptor};
use sand3d_core::{Material, WorldCommand, WorldConfig, raycast};
use sand3d_render_wgpu::{Camera, Renderer, create_instance, request_adapter, request_device};
use sand3d_runtime::SandRuntime;
use sand3d_ui::{
    draw_hotbar, draw_hud, draw_menu, material_slot_for_digit, EditMode,
    UiSettings, UiStats, DEFAULT_CAMERA_SPEED, DEFAULT_CUSTOM_BRUSH_RADIUS, DEFAULT_FOV_DEGREES,
    DEFAULT_LOOK_SENSITIVITY, DEFAULT_TICK_HZ, MAX_WORLD_SIZE, MIN_WORLD_SIZE, WORLD_CHUNK_SIZE,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{Document, HtmlCanvasElement, KeyboardEvent, MouseEvent, WheelEvent, Window};

pub(super) const REACH: f32 = 64.0;

pub(super) mod app;
mod egui_overlay;
mod input;

pub(in crate::web) use app::App;

pub(super) fn window() -> Window {
    web_sys::window().expect("window")
}

pub(super) fn document() -> Document {
    window().document().expect("document")
}

pub(super) fn performance_now() -> f64 {
    window().performance().expect("performance").now()
}

pub(super) fn request_animation_frame(f: &Closure<dyn FnMut(f64)>) {
    window()
        .request_animation_frame(f.as_ref().unchecked_ref())
        .expect("requestAnimationFrame");
}

async fn run_async() -> Result<(), JsValue> {
    let window = window();
    let document = document();
    let canvas = document
        .get_element_by_id("canvas")
        .ok_or_else(|| JsValue::from_str("missing #canvas element"))?
        .dyn_into::<HtmlCanvasElement>()?;

    let dpr = window.device_pixel_ratio().max(1.0);
    let width = (window.inner_width()?.as_f64().unwrap_or(1280.0) * dpr) as u32;
    let height = (window.inner_height()?.as_f64().unwrap_or(720.0) * dpr) as u32;
    canvas.set_width(width.max(1));
    canvas.set_height(height.max(1));
    canvas.style().set_property("width", "100vw")?;
    canvas.style().set_property("height", "100vh")?;
    canvas.style().set_property("display", "block")?;

    let world = WorldConfig::DEFAULT;
    let runtime =
        SandRuntime::with_demo_scene(world).map_err(|e| JsValue::from_str(&e.to_string()))?;

    let instance = create_instance();
    let surface = instance
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    let adapter = request_adapter(&instance, &surface)
        .await
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    let (device, queue) = request_device(&adapter)
        .await
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    let renderer = Renderer::new(
        surface,
        &adapter,
        device,
        queue,
        width.max(1),
        height.max(1),
    )
    .map_err(|e| JsValue::from_str(&e.to_string()))?;

    let egui_ctx = egui::Context::default();
    egui_ctx.set_visuals(egui::Visuals::dark());
    let egui_renderer = EguiRenderer::new(
        renderer.device(),
        renderer.format(),
        RendererOptions::default(),
    );

    let center = world.size[0] as f32 * 0.5;
    let now = performance_now();
    let app = Rc::new(RefCell::new(App {
        canvas: canvas.clone(),
        renderer,
        runtime,
        camera_pos: glam::Vec3::new(center, center + 20.0, center + 120.0),
        camera_yaw: -std::f32::consts::FRAC_PI_2,
        camera_pitch: -0.2,
        move_fwd: false,
        move_back: false,
        move_left: false,
        move_right: false,
        move_up: false,
        move_down: false,
        last_ms: now,
        sim_accum_ms: 0.0,
        tick_count: 0,
        fps_frames: 0,
        fps_last_ms: now,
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
        world_size_draft: world.size,
        material_counts: None,
        egui_ctx,
        egui_renderer,
        egui_events: Vec::new(),
        egui_modifiers: egui::Modifiers::default(),
        pointer_pos: None,
        pixels_per_point: dpr as f32,
    }));

    input::install_input_handlers(&app, &canvas)?;

    let f: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::new(RefCell::new(None));
    let g = f.clone();
    let app_for_frame = app.clone();
    *g.borrow_mut() = Some(Closure::wrap(Box::new(move |_ts: f64| {
        let now = performance_now();
        {
            let mut app = app_for_frame.borrow_mut();
            let app = &mut *app;
            let win = web_sys::window().expect("window");
            app.resize_to_window(&win);
            let dt_ms = (now - app.last_ms).clamp(0.0, 250.0);
            app.last_ms = now;
            app.update_camera((dt_ms / 1000.0) as f32);

            let step_ms = 1000.0 / f64::from(app.tick_hz.max(1.0));
            app.sim_accum_ms = (app.sim_accum_ms + dt_ms).min(250.0);
            while app.sim_accum_ms >= step_ms {
                app.sim_accum_ms -= step_ms;
                let _ = app.runtime.tick();
                app.tick_count += 1;
            }

            let (tick, active_chunks, dirty_chunks, paused, world_size) = {
                let snapshot = app.runtime.snapshot();
                (
                    snapshot.tick,
                    snapshot.active_chunks,
                    snapshot.dirty_chunks,
                    app.runtime.is_paused(),
                    app.runtime.world().config().size,
                )
            };

            let (width, height) = app.renderer.size();
            let screen_rect = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(
                    width as f32 / app.pixels_per_point,
                    height as f32 / app.pixels_per_point,
                ),
            );
            let raw_input = egui::RawInput {
                screen_rect: Some(screen_rect),
                max_texture_side: Some(
                    app.renderer.device().limits().max_texture_dimension_2d as usize,
                ),
                time: Some(now / 1000.0),
                predicted_dt: (dt_ms / 1000.0) as f32,
                focused: true,
                events: std::mem::take(&mut app.egui_events),
                ..Default::default()
            };

            app.ensure_hotbar_defaults();
            app.selected_material_from_hotbar();
            let entries = app.material_entries();
            let selected_name = app.selected_material_name().to_owned();

            let mut settings = UiSettings {
                menu_open: app.menu_open,
                brush_radius: app.brush_radius,
                brush_is_custom: app.brush_is_custom,
                custom_brush_radius: app.custom_brush_radius,
                edit_mode: app.edit_mode,
                selected_material_slot: app.selected_hotbar_slot,
                tick_hz: app.tick_hz,
                camera_speed: app.camera_speed,
                look_sensitivity: app.look_sensitivity,
                fov_degrees: app.fov_degrees,
                paused,
                world_size,
                world_size_draft: app.world_size_draft,
                uniform_size: app.uniform_world_size,
                close_menu: false,
                apply_resize: false,
                refresh_stats: false,
                clear_world: false,
                reload_demo: false,
            };
            let stats = UiStats {
                fps: app.fps,
                tick,
                active_chunks,
                dirty_chunks,
                materials: app.material_counts,
            };

            let mut inventory_state = app.inventory.clone();
            let mut hotbar_slots = app.hotbar_slots;
            let mut hotbar_actions = sand3d_ui::inventory::InventoryActions::default();
            let mut inventory_actions = sand3d_ui::inventory::InventoryActions::default();
            let ctx = app.egui_ctx.clone();
            ctx.set_pixels_per_point(app.pixels_per_point);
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

            app.inventory = inventory_state;
            app.hotbar_slots = hotbar_slots;
            app.selected_hotbar_slot = settings.selected_material_slot;
            app.apply_ui_settings(settings, paused);
            app.apply_inventory_actions(hotbar_actions);
            app.apply_inventory_actions(inventory_actions);
            if !app.inventory.open && !app.menu_open && app.auto_paused_for_menu {
                app.runtime.resume();
                app.auto_paused_for_menu = false;
            }

            let egui::FullOutput {
                platform_output: _,
                mut textures_delta,
                shapes,
                pixels_per_point,
                ..
            } = full_output;
            app.pixels_per_point = pixels_per_point;
            let paint_jobs = ctx.tessellate(shapes, pixels_per_point);

            let camera = app.camera();
            let render_err = {
                let world = app.runtime.world();
                let screen = ScreenDescriptor {
                    size_in_pixels: [width, height],
                    pixels_per_point,
                };
                let egui_renderer = &mut app.egui_renderer;
                app.renderer
                    .render_world_with_overlay(world, &camera, |device, queue, encoder, view| {
                        egui_overlay::paint_egui(
                            egui_renderer,
                            device,
                            queue,
                            encoder,
                            view,
                            egui_overlay::EguiPaintFrame {
                                paint_jobs: &paint_jobs,
                                textures_delta: &textures_delta,
                                screen: &screen,
                            },
                        );
                    })
                    .err()
            };
            if let Some(err) = render_err {
                web_sys::console::error_1(&JsValue::from_str(&err.to_string()));
            }
            // epaint 0.38 panics if a non-empty TexturesDelta is dropped without being cleared.
            textures_delta.clear();

            app.fps_frames += 1;
            if now - app.fps_last_ms >= 1000.0 {
                let fps = app.fps_frames as f64 / ((now - app.fps_last_ms) / 1000.0);
                app.fps = fps as f32;
                if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                    doc.set_title(&format!(
                        "Sand3D - {:.0} FPS - tick {} - {} - {}",
                        fps,
                        app.tick_count,
                        app.edit_mode.label(),
                        app.selected_material_name()
                    ));
                }
                app.fps_frames = 0;
                app.fps_last_ms = now;
            }
        }
        request_animation_frame(f.borrow().as_ref().unwrap());
    }) as Box<dyn FnMut(f64)>));
    request_animation_frame(g.borrow().as_ref().unwrap());

    web_sys::console::log_1(&"Sand3D web demo: running".into());
    Ok(())
}

pub fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    wasm_bindgen_futures::spawn_local(async {
        if let Err(e) = run_async().await {
            web_sys::console::error_1(&e);
        }
    });
    Ok(())
}
