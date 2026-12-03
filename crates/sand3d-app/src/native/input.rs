use winit::keyboard::KeyCode;

/// Maps the fixed numeric brush keys to their radius.
pub(super) fn fixed_brush_radius(code: KeyCode) -> Option<u32> {
    Some(match code {
        KeyCode::Digit1 | KeyCode::Numpad1 => 1,
        KeyCode::Digit2 | KeyCode::Numpad2 => 2,
        KeyCode::Digit3 | KeyCode::Numpad3 => 4,
        KeyCode::Digit4 | KeyCode::Numpad4 => 8,
        KeyCode::Digit5 | KeyCode::Numpad5 => 16,
        KeyCode::Digit6 | KeyCode::Numpad6 => 24,
        KeyCode::Digit7 | KeyCode::Numpad7 => 32,
        KeyCode::Digit8 | KeyCode::Numpad8 => 48,
        KeyCode::Digit9 | KeyCode::Numpad9 => 64,
        _ => return None,
    })
}
