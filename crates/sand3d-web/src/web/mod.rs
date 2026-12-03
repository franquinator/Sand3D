use std::cell::RefCell;
use std::rc::Rc;

use egui_wgpu::{Renderer as EguiRenderer, RendererOptions, ScreenDescriptor};
use sand3d_core::{Material, World, WorldCommand, WorldConfig, raycast};
use sand3d_render_wgpu::{Camera, Renderer, create_instance, request_adapter, request_device};
use sand3d_runtime::SandRuntime;
use sand3d_ui::{
    DEFAULT_CAMERA_SPEED, DEFAULT_CUSTOM_BRUSH_RADIUS, DEFAULT_FOV_DEGREES,
    DEFAULT_LOOK_SENSITIVITY, DEFAULT_TICK_HZ, MAX_WORLD_SIZE, MIN_WORLD_SIZE, UiSettings, UiStats,
    WORLD_CHUNK_SIZE, brush_radius_for_digit, draw_hud, draw_menu,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{Document, HtmlCanvasElement, KeyboardEvent, MouseEvent, WheelEvent, Window};

const REACH: f32 = 64.0;

mod egui_overlay;
mod input;

struct App {
    canvas: HtmlCanvasElement,
    renderer: Renderer,
    runtime: SandRuntime,
    camera_pos: glam::Vec3,
    camera_yaw: f32,
    camera_pitch: f32,
    move_fwd: bool,
    move_back: bool,
    move_left: bool,
    move_right: bool,
    move_up: bool,
    move_down: bool,
    last_ms: f64,
    sim_accum_ms: f64,
    tick_count: u64,
    fps_frames: u32,
    fps_last_ms: f64,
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
    egui_renderer: EguiRenderer,
    egui_events: Vec<egui::Event>,
    egui_modifiers: egui::Modifiers,
    pointer_pos: Option<egui::Pos2>,
    pixels_per_point: f32,
}

impl App {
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

    fn resize_to_window(&mut self, window: &Window) {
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

    fn close_menu(&mut self) {
        if !self.menu_open {
            return;
        }
        self.menu_open = false;
        if self.auto_paused_for_menu {
            self.runtime.resume();
            self.auto_paused_for_menu = false;
        }
    }

    fn refresh_material_counts(&mut self) {
        let world = self.runtime.world();
        self.material_counts = Some((
            world.count_material(Material::Sand),
            world.count_material(Material::Wall),
        ));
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
        let hit = raycast(self.runtime.world(), origin, dir, REACH);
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
                let size = self.runtime.world().config().size;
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
            self.runtime.push(WorldCommand::Brush {
                center,
                radius,
                material,
            });
        }
    }

    fn place_sand_at_center(&mut self) {
        let radius = self.brush_radius;
        let size = self.runtime.world().config().size;
        self.runtime.push(WorldCommand::Brush {
            center: [
                (size[0] / 2) as i32,
                (size[1] / 2) as i32,
                (size[2] / 2) as i32,
            ],
            radius,
            material: Material::Sand,
        });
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
            let config = self.runtime.world().config();
            match World::with_demo_scene(config) {
                Ok(world) => {
                    self.runtime.replace_world(world);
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

fn window() -> Window {
    web_sys::window().expect("window")
}

fn document() -> Document {
    window().document().expect("document")
}

fn performance_now() -> f64 {
    window().performance().expect("performance").now()
}

fn request_animation_frame(f: &Closure<dyn FnMut(f64)>) {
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

            let mut settings = UiSettings {
                menu_open: app.menu_open,
                brush_radius: app.brush_radius,
                brush_is_custom: app.brush_is_custom,
                custom_brush_radius: app.custom_brush_radius,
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

            let ctx = app.egui_ctx.clone();
            ctx.set_pixels_per_point(app.pixels_per_point);
            let full_output = ctx.run_pass(raw_input, |ctx| {
                draw_hud(ctx, &stats, &settings);
                if settings.menu_open {
                    draw_menu(ctx, &mut settings, &stats);
                }
            });

            app.apply_ui_settings(settings, paused);

            let egui::FullOutput {
                platform_output: _,
                textures_delta,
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

            app.fps_frames += 1;
            if now - app.fps_last_ms >= 1000.0 {
                let fps = app.fps_frames as f64 / ((now - app.fps_last_ms) / 1000.0);
                app.fps = fps as f32;
                if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                    doc.set_title(&format!(
                        "Sand3D - {:.0} FPS - tick {}",
                        fps, app.tick_count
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
