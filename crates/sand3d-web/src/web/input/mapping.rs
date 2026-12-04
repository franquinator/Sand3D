use super::super::*;

pub(super) fn canvas_pos(
    canvas: &HtmlCanvasElement,
    e: &MouseEvent,
    pixels_per_point: f32,
) -> egui::Pos2 {
    let rect = canvas.get_bounding_client_rect();
    let x = ((e.client_x() as f64 - rect.left()) * canvas.width() as f64 / rect.width()) as f32;
    let y = ((e.client_y() as f64 - rect.top()) * canvas.height() as f64 / rect.height()) as f32;
    egui::pos2(x / pixels_per_point, y / pixels_per_point)
}

pub(super) fn egui_pointer_button(button: i16) -> Option<egui::PointerButton> {
    Some(match button {
        0 => egui::PointerButton::Primary,
        1 => egui::PointerButton::Middle,
        2 => egui::PointerButton::Secondary,
        3 => egui::PointerButton::Extra1,
        4 => egui::PointerButton::Extra2,
        _ => return None,
    })
}

pub(super) fn update_modifiers(modifiers: &mut egui::Modifiers, e: &KeyboardEvent, pressed: bool) {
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

pub(super) fn egui_key(code: &str) -> Option<egui::Key> {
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

pub(super) fn digit_for_code(code: &str) -> Option<u32> {
    Some(match code {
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
    })
}

pub(super) fn brush_radius_for_code(code: &str) -> Option<u32> {
    brush_radius_for_digit(digit_for_code(code)?)
}
