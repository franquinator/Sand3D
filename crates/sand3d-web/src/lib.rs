//! Web entrypoint for Sand3D.
//!
//! Runs the single-threaded WASM runtime with the WGPU renderer on an HTML
//! canvas. The real Web Worker transport remains Phase 6; this build already
//! executes simulation + rendering in browser.

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::RefCell;
    use std::rc::Rc;

    use sand3d_core::{Material, WorldCommand, WorldConfig};
    use sand3d_render_wgpu::{Camera, Renderer, create_instance, request_adapter, request_device};
    use sand3d_runtime::SandRuntime;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;
    use web_sys::{Document, HtmlCanvasElement, KeyboardEvent, MouseEvent, WheelEvent, Window};

    struct App {
        canvas: HtmlCanvasElement,
        renderer: Renderer,
        runtime: SandRuntime,
        camera_yaw: f32,
        camera_pitch: f32,
        camera_distance: f32,
        camera_target: glam::Vec3,
        orbiting: bool,
        last_cursor: Option<(f64, f64)>,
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
        fn update_camera(&mut self, dt: f32) {
            let speed = self.camera_distance * 0.6 * dt;
            let view_fwd = -glam::Vec3::new(self.camera_yaw.cos(), 0.0, self.camera_yaw.sin())
                .normalize_or_zero();
            let right = glam::Vec3::new(-view_fwd.z, 0.0, view_fwd.x);
            let mut delta = glam::Vec3::ZERO;
            if self.move_fwd {
                delta += view_fwd;
            }
            if self.move_back {
                delta -= view_fwd;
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
                self.camera_target += delta.normalize() * speed;
            }
        }

        fn camera(&self) -> Camera {
            let pitch = self.camera_pitch.clamp(-1.45, 1.45);
            let cos_pitch = pitch.cos();
            let offset = glam::Vec3::new(
                self.camera_yaw.cos() * cos_pitch,
                pitch.sin(),
                self.camera_yaw.sin() * cos_pitch,
            ) * self.camera_distance;
            let eye = self.camera_target + offset;
            Camera::look_at(eye, self.camera_target, glam::Vec3::Y, 55f32.to_radians())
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

        fn spawn_in_front(&mut self) {
            let cam = self.camera_state_vectors();
            let (eye, forward) = cam;
            let size = self.runtime.world().config().size;
            let spawn = ray_world_spawn(eye, forward, size).unwrap_or(glam::Vec3::new(
                size[0] as f32 * 0.5,
                size[1] as f32 * 0.75,
                size[2] as f32 * 0.5,
            ));
            self.runtime.push(WorldCommand::Brush {
                center: [
                    spawn.x.round() as i32,
                    spawn.y.round() as i32,
                    spawn.z.round() as i32,
                ],
                radius: 3,
                material: Material::Sand,
            });
        }

        fn camera_state_vectors(&self) -> (glam::Vec3, glam::Vec3) {
            let pitch = self.camera_pitch.clamp(-1.45, 1.45);
            let cos_pitch = pitch.cos();
            let offset = glam::Vec3::new(
                self.camera_yaw.cos() * cos_pitch,
                pitch.sin(),
                self.camera_yaw.sin() * cos_pitch,
            ) * self.camera_distance;
            let eye = self.camera_target + offset;
            let forward = (self.camera_target - eye).normalize_or_zero();
            (eye, forward)
        }
    }

    fn ray_world_spawn(eye: glam::Vec3, dir: glam::Vec3, size: [u32; 3]) -> Option<glam::Vec3> {
        let min = glam::Vec3::ZERO;
        let max = glam::Vec3::new(size[0] as f32, size[1] as f32, size[2] as f32);
        let mut tmin = 0.0f32;
        let mut tmax = f32::INFINITY;
        for axis in 0..3 {
            let origin = eye[axis];
            let direction = dir[axis];
            let min_a = min[axis];
            let max_a = max[axis];
            if direction.abs() < 1e-6 {
                if origin < min_a || origin > max_a {
                    return None;
                }
            } else {
                let inv_d = 1.0 / direction;
                let mut t1 = (min_a - origin) * inv_d;
                let mut t2 = (max_a - origin) * inv_d;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                tmin = tmin.max(t1);
                tmax = tmax.min(t2);
                if tmin > tmax {
                    return None;
                }
            }
        }
        let inside = eye.cmpge(min).all() && eye.cmple(max).all();
        let t = if inside { 8.0 } else { tmin + 4.0 };
        if t < 0.0 || t > tmax {
            return None;
        }
        let p = eye + dir * t;
        Some(glam::Vec3::new(
            p.x.clamp(1.0, max.x - 2.0),
            p.y.clamp(1.0, max.y - 2.0),
            p.z.clamp(1.0, max.z - 2.0),
        ))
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
        let body = document.body().expect("body");
        body.style().set_property("margin", "0")?;
        body.style().set_property("overflow", "hidden")?;
        body.style().set_property("background", "#0b0f14")?;

        let canvas: HtmlCanvasElement = document
            .create_element("canvas")?
            .dyn_into::<HtmlCanvasElement>()?;
        canvas.set_id("sand3d-canvas");
        body.append_child(&canvas)?;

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

        let dpr = window.device_pixel_ratio().max(1.0);
        let width = (window.inner_width()?.as_f64().unwrap_or(1280.0) * dpr) as u32;
        let height = (window.inner_height()?.as_f64().unwrap_or(720.0) * dpr) as u32;
        canvas.set_width(width.max(1));
        canvas.set_height(height.max(1));
        canvas.style().set_property("width", "100vw")?;
        canvas.style().set_property("height", "100vh")?;
        canvas.style().set_property("display", "block")?;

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
            canvas,
            renderer,
            runtime,
            camera_yaw: 0.8,
            camera_pitch: 0.55,
            camera_distance: world.size[0] as f32 * 1.8,
            camera_target: glam::Vec3::splat(center),
            orbiting: false,
            last_cursor: None,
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

        install_input_handlers(&app)?;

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

    fn install_input_handlers(app: &Rc<RefCell<App>>) -> Result<(), JsValue> {
        let window = window();
        let document = document();

        {
            let app = app.clone();
            let on_mouse_down = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
                let mut app = app.borrow_mut();
                if e.button() == 2 {
                    app.orbiting = true;
                    app.last_cursor = Some((e.client_x() as f64, e.client_y() as f64));
                } else if e.button() == 0 {
                    app.spawn_in_front();
                }
            });
            document.add_event_listener_with_callback(
                "mousedown",
                on_mouse_down.as_ref().unchecked_ref(),
            )?;
            on_mouse_down.forget();
        }
        {
            let app = app.clone();
            let on_mouse_up = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
                if e.button() == 2 {
                    let mut app = app.borrow_mut();
                    app.orbiting = false;
                    app.last_cursor = None;
                }
            });
            window.add_event_listener_with_callback(
                "mouseup",
                on_mouse_up.as_ref().unchecked_ref(),
            )?;
            on_mouse_up.forget();
        }
        {
            let app = app.clone();
            let on_mouse_move = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
                let mut app = app.borrow_mut();
                let x = e.client_x() as f64;
                let y = e.client_y() as f64;
                if app.orbiting {
                    if let Some((lx, ly)) = app.last_cursor {
                        let dx = (x - lx) as f32;
                        let dy = (y - ly) as f32;
                        app.camera_yaw -= dx * 0.005;
                        app.camera_pitch = (app.camera_pitch + dy * 0.005).clamp(-1.45, 1.45);
                    }
                    app.last_cursor = Some((x, y));
                }
            });
            window.add_event_listener_with_callback(
                "mousemove",
                on_mouse_move.as_ref().unchecked_ref(),
            )?;
            on_mouse_move.forget();
        }
        {
            let app = app.clone();
            let on_wheel = Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
                e.prevent_default();
                let mut app = app.borrow_mut();
                let delta = (-e.delta_y() as f32 / 120.0).clamp(-2.0, 2.0);
                app.camera_distance =
                    (app.camera_distance * (1.0 - delta * 0.1)).clamp(32.0, 600.0);
            });
            let opts = web_sys::AddEventListenerOptions::new();
            opts.set_passive(false);
            window.add_event_listener_with_callback_and_add_event_listener_options(
                "wheel",
                on_wheel.as_ref().unchecked_ref(),
                &opts,
            )?;
            on_wheel.forget();
        }
        {
            let app = app.clone();
            let on_key_down = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
                let mut app = app.borrow_mut();
                match e.code().as_str() {
                    "KeyW" => app.move_fwd = true,
                    "KeyS" => app.move_back = true,
                    "KeyA" => app.move_left = true,
                    "KeyD" => app.move_right = true,
                    "KeyE" => app.move_up = true,
                    "KeyQ" => app.move_down = true,
                    "Space" => {
                        let size = app.runtime.world().config().size;
                        app.runtime.push(WorldCommand::Brush {
                            center: [
                                (size[0] / 2) as i32,
                                (size[1] as i32 - 8).max(1),
                                (size[2] / 2) as i32,
                            ],
                            radius: 3,
                            material: Material::Sand,
                        });
                    }
                    "KeyB" => {
                        let size = app.runtime.world().config().size;
                        app.runtime.push(WorldCommand::Brush {
                            center: [
                                (size[0] / 2) as i32,
                                (size[1] / 2) as i32,
                                (size[2] / 2) as i32,
                            ],
                            radius: 4,
                            material: Material::Sand,
                        });
                    }
                    "KeyC" => app.runtime.push(WorldCommand::Clear),
                    _ => {}
                }
            });
            window.add_event_listener_with_callback(
                "keydown",
                on_key_down.as_ref().unchecked_ref(),
            )?;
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
                    "KeyE" => app.move_up = false,
                    "KeyQ" => app.move_down = false,
                    _ => {}
                }
            });
            window.add_event_listener_with_callback("keyup", on_key_up.as_ref().unchecked_ref())?;
            on_key_up.forget();
        }

        let _ = document;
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
