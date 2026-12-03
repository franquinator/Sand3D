//! Web entrypoint for Sand3D.
//!
//! Runs the single-threaded WASM runtime with the WGPU renderer on an HTML
//! canvas. The real Web Worker transport remains Phase 6; this build already
//! executes simulation + rendering in browser.

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::RefCell;
    use std::rc::Rc;

    use sand3d_core::{raycast, Material, WorldCommand, WorldConfig};
    use sand3d_render_wgpu::{Camera, Renderer, create_instance, request_adapter, request_device};
    use sand3d_runtime::SandRuntime;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;
    use web_sys::{Document, HtmlCanvasElement, KeyboardEvent, MouseEvent, Window};

    const BRUSH_RADIUS: u32 = 1;
    const REACH: f32 = 64.0;
    const LOOK_SENSITIVITY: f32 = 0.0025;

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
            let speed = 60.0 * dt;
            let fwd = self.forward();
            let flat_fwd = glam::Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero();
            let right = glam::Vec3::new(-flat_fwd.z, 0.0, flat_fwd.x);
            let mut delta = glam::Vec3::ZERO;
            if self.move_fwd { delta += flat_fwd; }
            if self.move_back { delta -= flat_fwd; }
            if self.move_right { delta += right; }
            if self.move_left { delta -= right; }
            if self.move_up { delta += glam::Vec3::Y; }
            if self.move_down { delta -= glam::Vec3::Y; }
            if delta.length_squared() > 0.0 {
                self.camera_pos += delta.normalize() * speed;
            }
        }

        fn camera(&self) -> Camera {
            let eye = self.camera_pos;
            Camera::look_at(eye, eye + self.forward(), glam::Vec3::Y, 55f32.to_radians())
        }

        fn resize_to_window(&mut self, window: &Window) {
            let dpr = window.device_pixel_ratio().max(1.0);
            let width = (window
                .inner_width()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(1280.0)
                * dpr) as u32;
            let height = (window
                .inner_height()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(720.0)
                * dpr) as u32;
            let width = width.max(1);
            let height = height.max(1);
            if self.canvas.width() != width || self.canvas.height() != height {
                self.canvas.set_width(width);
                self.canvas.set_height(height);
                let _ = self
                    .canvas
                    .style()
                    .set_property("width", &format!("{}px", (width as f64 / dpr) as u32));
                let _ = self
                    .canvas
                    .style()
                    .set_property("height", &format!("{}px", (height as f64 / dpr) as u32));
                self.renderer.resize(width, height);
            }
        }

        fn apply_raycast_brush(&mut self, material: Material) {
            let origin = self.camera_pos.to_array();
            let dir = self.forward().to_array();
            let hit = raycast(self.runtime.world(), origin, dir, REACH);
            let center = match material {
                Material::Empty => hit.map(|h| [h.voxel[0] as i32, h.voxel[1] as i32, h.voxel[2] as i32]),
                Material::Sand => hit.and_then(|h| h.previous.map(|p| [p[0] as i32, p[1] as i32, p[2] as i32])),
                _ => None,
            };
            let center = center.or_else(|| {
                if material == Material::Sand {
                    let p = self.camera_pos + self.forward() * 8.0;
                    let size = self.runtime.world().config().size;
                    Some([
                        (p.x.round() as i32).clamp(1, size[0] as i32 - 2),
                        (p.y.round() as i32).clamp(1, size[1] as i32 - 2),
                        (p.z.round() as i32).clamp(1, size[2] as i32 - 2),
                    ])
                } else {
                    None
                }
            });
            if let Some(center) = center {
                self.runtime.push(WorldCommand::Brush {
                    center,
                    radius: BRUSH_RADIUS,
                    material,
                });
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

        let width = window.inner_width()?.as_f64().unwrap_or(1280.0) as u32;
        let height = window.inner_height()?.as_f64().unwrap_or(720.0) as u32;
        canvas.set_width(width.max(1));
        canvas.set_height(height.max(1));
        canvas.style().set_property("width", "100vw")?;
        canvas.style().set_property("height", "100vh")?;
        canvas.style().set_property("display", "block")?;

        let world = WorldConfig::DEFAULT;
        let runtime = SandRuntime::with_demo_scene(world)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;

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
        }));

        install_input_handlers(&app, &canvas)?;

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
                app.sim_accum_ms += dt_ms;
                while app.sim_accum_ms >= 16.667 {
                    app.sim_accum_ms -= 16.667;
                    let _ = app.runtime.tick();
                    app.tick_count += 1;
                }

                let camera = app.camera();
                let render_err = {
                    let renderer = &mut app.renderer;
                    let runtime = &app.runtime;
                    renderer.render_world(runtime.world(), &camera).err()
                };
                if let Some(err) = render_err {
                    web_sys::console::error_1(&JsValue::from_str(&err.to_string()));
                }

                app.fps_frames += 1;
                if now - app.fps_last_ms >= 1000.0 {
                    let fps = app.fps_frames as f64 / ((now - app.fps_last_ms) / 1000.0);
                    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                        doc.set_title(&format!("Sand3D - {:.0} FPS - tick {}", fps, app.tick_count));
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

    fn is_pointer_locked(canvas: &HtmlCanvasElement) -> bool {
        document()
            .pointer_lock_element()
            .map(|e| e == *AsRef::<web_sys::Element>::as_ref(canvas))
            .unwrap_or(false)
    }

    fn install_input_handlers(app: &Rc<RefCell<App>>, canvas: &HtmlCanvasElement) -> Result<(), JsValue> {
        let window = window();
        let document = document();

        // Click to capture pointer lock
        {
            let canvas_for_closure = canvas.clone();
            let app = app.clone();
            let on_mouse_down = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
                if !is_pointer_locked(&canvas_for_closure) {
                    let _ = canvas_for_closure.request_pointer_lock();
                    return;
                }
                let mut app = app.borrow_mut();
                match e.button() {
                    0 => app.apply_raycast_brush(Material::Empty),
                    2 => app.apply_raycast_brush(Material::Sand),
                    _ => {}
                }
            });
            canvas.add_event_listener_with_callback("mousedown", on_mouse_down.as_ref().unchecked_ref())?;
            on_mouse_down.forget();
        }

        // Mouse look via movementX/Y when pointer locked
        {
            let app = app.clone();
            let canvas = canvas.clone();
            let on_mouse_move = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
                if !is_pointer_locked(&canvas) {
                    return;
                }
                let mut app = app.borrow_mut();
                app.camera_yaw += e.movement_x() as f32 * LOOK_SENSITIVITY;
                app.camera_pitch =
                    (app.camera_pitch - e.movement_y() as f32 * LOOK_SENSITIVITY).clamp(-1.45, 1.45);
            });
            document.add_event_listener_with_callback("mousemove", on_mouse_move.as_ref().unchecked_ref())?;
            on_mouse_move.forget();
        }

        // Prevent context menu on right click
        {
            let on_context = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
                e.prevent_default();
            });
            canvas.add_event_listener_with_callback("contextmenu", on_context.as_ref().unchecked_ref())?;
            on_context.forget();
        }

        // Keyboard
        {
            let app = app.clone();
            let on_key_down = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
                let mut app = app.borrow_mut();
                match e.code().as_str() {
                    "KeyW" => app.move_fwd = true,
                    "KeyS" => app.move_back = true,
                    "KeyA" => app.move_left = true,
                    "KeyD" => app.move_right = true,
                    "Space" => { e.prevent_default(); app.move_up = true; }
                    "ShiftLeft" | "ShiftRight" => app.move_down = true,
                    "KeyB" => {
                        let size = app.runtime.world().config().size;
                        app.runtime.push(WorldCommand::Brush {
                            center: [(size[0] / 2) as i32, (size[1] / 2) as i32, (size[2] / 2) as i32],
                            radius: 4,
                            material: Material::Sand,
                        });
                    }
                    "KeyC" => app.runtime.push(WorldCommand::Clear),
                    _ => {}
                }
            });
            window.add_event_listener_with_callback("keydown", on_key_down.as_ref().unchecked_ref())?;
            on_key_down.forget();
        }
        {
            let app = app.clone();
            let on_key_up = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
                let mut app = app.borrow_mut();
                match e.code().as_str() {
                    "KeyW" => app.move_fwd = false,
                    "KeyS" => app.move_back = false,
                    "KeyA" => app.move_left = false,
                    "KeyD" => app.move_right = false,
                    "Space" => app.move_up = false,
                    "ShiftLeft" | "ShiftRight" => app.move_down = false,
                    _ => {}
                }
            });
            window.add_event_listener_with_callback("keyup", on_key_up.as_ref().unchecked_ref())?;
            on_key_up.forget();
        }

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
}

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    web::start()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn start() {}
