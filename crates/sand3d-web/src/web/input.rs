use super::*;

pub(super) fn is_pointer_locked(canvas: &HtmlCanvasElement) -> bool {
    document()
        .pointer_lock_element()
        .map(|e| e == *AsRef::<web_sys::Element>::as_ref(canvas))
        .unwrap_or(false)
}

pub(super) fn install_input_handlers(
    app: &Rc<RefCell<App>>,
    canvas: &HtmlCanvasElement,
) -> Result<(), JsValue> {
    let window = window();
    let document = document();

    // Pointer lock change: sync egui pointer state.
    {
        let app = app.clone();
        let canvas = canvas.clone();
        let on_lock_change =
            Closure::<dyn FnMut(web_sys::Event)>::new(move |_e: web_sys::Event| {
                let mut app = app.borrow_mut();
                if is_pointer_locked(&canvas) {
                    app.pointer_pos = None;
                    app.egui_events.push(egui::Event::PointerGone);
                }
            });
        document.add_event_listener_with_callback(
            "pointerlockchange",
            on_lock_change.as_ref().unchecked_ref(),
        )?;
        on_lock_change.forget();
    }

    // Mouse down/up: UI when menu open, otherwise pointer lock / brush.
    {
        let app = app.clone();
        let canvas_for_closure = canvas.clone();
        let on_mouse_down = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
            let mut app = app.borrow_mut();
            let pos = canvas_pos(&canvas_for_closure, &e, app.pixels_per_point);
            app.pointer_pos = Some(pos);
            let button = egui_pointer_button(e.button());
            let modifiers = app.egui_modifiers;

            if app.menu_open {
                if let Some(button) = button {
                    app.egui_events.push(egui::Event::PointerButton {
                        pos,
                        button,
                        pressed: true,
                        modifiers,
                    });
                }
                return;
            }

            if !is_pointer_locked(&canvas_for_closure) {
                let _ = canvas_for_closure.request_pointer_lock();
                return;
            }

            match e.button() {
                0 => app.apply_raycast_brush(Material::Empty),
                2 => app.apply_raycast_brush(Material::Sand),
                _ => {}
            }
        });
        canvas.add_event_listener_with_callback(
            "mousedown",
            on_mouse_down.as_ref().unchecked_ref(),
        )?;
        on_mouse_down.forget();
    }
    {
        let app = app.clone();
        let canvas = canvas.clone();
        let on_mouse_up = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
            let mut app = app.borrow_mut();
            let pos = canvas_pos(&canvas, &e, app.pixels_per_point);
            app.pointer_pos = Some(pos);
            if app.menu_open {
                if let Some(button) = egui_pointer_button(e.button()) {
                    let modifiers = app.egui_modifiers;
                    app.egui_events.push(egui::Event::PointerButton {
                        pos,
                        button,
                        pressed: false,
                        modifiers,
                    });
                }
            }
        });
        window.add_event_listener_with_callback("mouseup", on_mouse_up.as_ref().unchecked_ref())?;
        on_mouse_up.forget();
    }

    // Mouse move: camera look when locked, egui pointer when menu open.
    {
        let app = app.clone();
        let canvas = canvas.clone();
        let on_mouse_move = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
            let mut app = app.borrow_mut();
            let pos = canvas_pos(&canvas, &e, app.pixels_per_point);
            if is_pointer_locked(&canvas) && !app.menu_open {
                app.camera_yaw += e.movement_x() as f32 * app.look_sensitivity;
                app.camera_pitch = (app.camera_pitch
                    - e.movement_y() as f32 * app.look_sensitivity)
                    .clamp(-1.45, 1.45);
                return;
            }
            app.pointer_pos = Some(pos);
            app.egui_events.push(egui::Event::PointerMoved(pos));
        });
        window.add_event_listener_with_callback(
            "mousemove",
            on_mouse_move.as_ref().unchecked_ref(),
        )?;
        on_mouse_move.forget();
    }

    // Wheel: feed egui (useful for menu scrolling).
    {
        let app = app.clone();
        let on_wheel = Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
            let mut app = app.borrow_mut();
            let unit = match e.delta_mode() {
                0 => egui::MouseWheelUnit::Point,
                1 => egui::MouseWheelUnit::Line,
                2 => egui::MouseWheelUnit::Page,
                _ => egui::MouseWheelUnit::Point,
            };
            // Browser wheel delta is content scroll; egui expects same convention.
            let delta = egui::vec2(-(e.delta_x() as f32), -(e.delta_y() as f32));
            let modifiers = app.egui_modifiers;
            app.egui_events.push(egui::Event::MouseWheel {
                unit,
                delta,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers,
            });
            if app.menu_open {
                e.prevent_default();
            }
        });
        canvas.add_event_listener_with_callback("wheel", on_wheel.as_ref().unchecked_ref())?;
        on_wheel.forget();
    }

    // Prevent context menu on right click.
    {
        let on_context = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
            e.prevent_default();
        });
        canvas
            .add_event_listener_with_callback("contextmenu", on_context.as_ref().unchecked_ref())?;
        on_context.forget();
    }

    // Keyboard.
    {
        let app = app.clone();
        let canvas = canvas.clone();
        let on_key_down = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
            let mut app = app.borrow_mut();
            update_modifiers(&mut app.egui_modifiers, &e, true);

            let pressed = !e.repeat();
            if let Some(key) = egui_key(&e.code()) {
                let modifiers = app.egui_modifiers;
                app.egui_events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: e.repeat(),
                    modifiers,
                });
            }

            if pressed {
                match e.code().as_str() {
                    "Escape" => {
                        if app.menu_open {
                            app.close_menu();
                        } else if is_pointer_locked(&canvas) {
                            if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                                let _ = doc.exit_pointer_lock();
                            }
                        }
                        e.prevent_default();
                        return;
                    }
                    "KeyI" => {
                        if app.menu_open {
                            app.close_menu();
                        } else {
                            app.open_menu();
                        }
                        e.prevent_default();
                        return;
                    }
                    _ => {}
                }
            }

            if app.menu_open {
                return;
            }

            match e.code().as_str() {
                "KeyW" => app.move_fwd = true,
                "KeyS" => app.move_back = true,
                "KeyA" => app.move_left = true,
                "KeyD" => app.move_right = true,
                "Space" => {
                    e.prevent_default();
                    app.move_up = true;
                }
                "ShiftLeft" | "ShiftRight" => app.move_down = true,
                "KeyB" if pressed => app.place_sand_at_center(),
                "KeyC" if pressed => {
                    app.runtime.push(WorldCommand::Clear);
                    app.material_counts = Some((0, 0));
                }
                code if pressed => {
                    if let Some(radius) = brush_radius_for_code(code) {
                        app.brush_radius = radius;
                        app.brush_is_custom = false;
                    } else if matches!(code, "Digit0" | "Numpad0") {
                        app.brush_radius = app.custom_brush_radius;
                        app.brush_is_custom = true;
                    }
                }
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
            update_modifiers(&mut app.egui_modifiers, &e, false);
            if let Some(key) = egui_key(&e.code()) {
                let modifiers = app.egui_modifiers;
                app.egui_events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers,
                });
            }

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

fn canvas_pos(canvas: &HtmlCanvasElement, e: &MouseEvent, pixels_per_point: f32) -> egui::Pos2 {
    let rect = canvas.get_bounding_client_rect();
    let x = ((e.client_x() as f64 - rect.left()) * canvas.width() as f64 / rect.width()) as f32;
    let y = ((e.client_y() as f64 - rect.top()) * canvas.height() as f64 / rect.height()) as f32;
    egui::pos2(x / pixels_per_point, y / pixels_per_point)
}

fn egui_pointer_button(button: i16) -> Option<egui::PointerButton> {
    Some(match button {
        0 => egui::PointerButton::Primary,
        1 => egui::PointerButton::Middle,
        2 => egui::PointerButton::Secondary,
        3 => egui::PointerButton::Extra1,
        4 => egui::PointerButton::Extra2,
        _ => return None,
    })
}

fn update_modifiers(modifiers: &mut egui::Modifiers, e: &KeyboardEvent, pressed: bool) {
    match e.code().as_str() {
        "ShiftLeft" | "ShiftRight" => modifiers.shift = pressed,
        "ControlLeft" | "ControlRight" => {
            modifiers.ctrl = pressed;
            modifiers.command = pressed;
        }
        "AltLeft" | "AltRight" => modifiers.alt = pressed,
        "MetaLeft" | "MetaRight" => {
            modifiers.mac_cmd = pressed;
            modifiers.command = pressed;
        }
        _ => {}
    }
    // Keep in sync with actual event flags when available.
    modifiers.shift = e.shift_key();
    modifiers.alt = e.alt_key();
    modifiers.ctrl = e.ctrl_key();
    modifiers.mac_cmd = e.meta_key();
    modifiers.command = e.ctrl_key() || e.meta_key();
}

fn egui_key(code: &str) -> Option<egui::Key> {
    Some(match code {
        "ArrowDown" => egui::Key::ArrowDown,
        "ArrowLeft" => egui::Key::ArrowLeft,
        "ArrowRight" => egui::Key::ArrowRight,
        "ArrowUp" => egui::Key::ArrowUp,
        "Escape" => egui::Key::Escape,
        "Tab" => egui::Key::Tab,
        "Backspace" => egui::Key::Backspace,
        "Enter" | "NumpadEnter" => egui::Key::Enter,
        "Space" => egui::Key::Space,
        "Insert" => egui::Key::Insert,
        "Delete" => egui::Key::Delete,
        "Home" => egui::Key::Home,
        "End" => egui::Key::End,
        "PageUp" => egui::Key::PageUp,
        "PageDown" => egui::Key::PageDown,
        "Minus" => egui::Key::Minus,
        "Equal" => egui::Key::Equals,
        "Digit0" | "Numpad0" => egui::Key::Num0,
        "Digit1" | "Numpad1" => egui::Key::Num1,
        "Digit2" | "Numpad2" => egui::Key::Num2,
        "Digit3" | "Numpad3" => egui::Key::Num3,
        "Digit4" | "Numpad4" => egui::Key::Num4,
        "Digit5" | "Numpad5" => egui::Key::Num5,
        "Digit6" | "Numpad6" => egui::Key::Num6,
        "Digit7" | "Numpad7" => egui::Key::Num7,
        "Digit8" | "Numpad8" => egui::Key::Num8,
        "Digit9" | "Numpad9" => egui::Key::Num9,
        "KeyA" => egui::Key::A,
        "KeyB" => egui::Key::B,
        "KeyC" => egui::Key::C,
        "KeyD" => egui::Key::D,
        "KeyE" => egui::Key::E,
        "KeyF" => egui::Key::F,
        "KeyG" => egui::Key::G,
        "KeyH" => egui::Key::H,
        "KeyI" => egui::Key::I,
        "KeyJ" => egui::Key::J,
        "KeyK" => egui::Key::K,
        "KeyL" => egui::Key::L,
        "KeyM" => egui::Key::M,
        "KeyN" => egui::Key::N,
        "KeyO" => egui::Key::O,
        "KeyP" => egui::Key::P,
        "KeyQ" => egui::Key::Q,
        "KeyR" => egui::Key::R,
        "KeyS" => egui::Key::S,
        "KeyT" => egui::Key::T,
        "KeyU" => egui::Key::U,
        "KeyV" => egui::Key::V,
        "KeyW" => egui::Key::W,
        "KeyX" => egui::Key::X,
        "KeyY" => egui::Key::Y,
        "KeyZ" => egui::Key::Z,
        _ => return None,
    })
}

fn brush_radius_for_code(code: &str) -> Option<u32> {
    let digit = match code {
        "Digit1" | "Numpad1" => 1,
        "Digit2" | "Numpad2" => 2,
        "Digit3" | "Numpad3" => 3,
        "Digit4" | "Numpad4" => 4,
        "Digit5" | "Numpad5" => 5,
        "Digit6" | "Numpad6" => 6,
        "Digit7" | "Numpad7" => 7,
        "Digit8" | "Numpad8" => 8,
        "Digit9" | "Numpad9" => 9,
        _ => return None,
    };
    brush_radius_for_digit(digit)
}
