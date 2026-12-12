//! Translate winit's keyboard and mouse events into the events Servo expects.

use std::str::FromStr;

use servo::{
    Code, InputEvent, Key, KeyState, KeyboardEvent, Location, Modifiers, MouseButton,
    MouseButtonAction, MouseButtonEvent, NamedKey,
};
use winit::event::{ElementState, KeyEvent, MouseButton as WinitButton};
use winit::keyboard::{
    Key as WinitKey, KeyLocation, ModifiersState, NamedKey as WinitNamed, PhysicalKey,
};

pub fn modifiers(state: ModifiersState) -> Modifiers {
    let mut m = Modifiers::empty();
    m.set(Modifiers::SHIFT, state.shift_key());
    m.set(Modifiers::CONTROL, state.control_key());
    m.set(Modifiers::ALT, state.alt_key());
    // The Windows key and the Mac Command key are "Meta" on the web.
    m.set(Modifiers::META, state.super_key());
    m
}

/// A key press or release, as a web page sees it.
pub fn keyboard(event: &KeyEvent, mods: ModifiersState) -> InputEvent {
    let state = match event.state {
        ElementState::Pressed => KeyState::Down,
        ElementState::Released => KeyState::Up,
    };
    let location = match event.location {
        KeyLocation::Standard => Location::Standard,
        KeyLocation::Left => Location::Left,
        KeyLocation::Right => Location::Right,
        KeyLocation::Numpad => Location::Numpad,
    };
    InputEvent::Keyboard(KeyboardEvent::new_without_event(
        state,
        key(&event.logical_key),
        code(event.physical_key),
        location,
        modifiers(mods),
        event.repeat,
        false,
    ))
}

/// winit and the web share key names (both follow the W3C list), apart from a few.
fn key(key: &WinitKey) -> Key {
    match key {
        WinitKey::Character(text) => Key::Character(text.to_string()),
        WinitKey::Named(WinitNamed::Space) => Key::Character(" ".into()),
        WinitKey::Named(WinitNamed::Super) => Key::Named(NamedKey::Meta),
        WinitKey::Named(named) => {
            Key::Named(NamedKey::from_str(&format!("{named:?}")).unwrap_or(NamedKey::Unidentified))
        }
        WinitKey::Dead(_) => Key::Named(NamedKey::Dead),
        WinitKey::Unidentified(_) => Key::Named(NamedKey::Unidentified),
    }
}

/// The physical key, such as `KeyA` or `ShiftLeft`, whatever the keyboard layout.
fn code(key: PhysicalKey) -> Code {
    let PhysicalKey::Code(code) = key else {
        return Code::Unidentified;
    };
    let name = format!("{code:?}");
    let name = match name.as_str() {
        "SuperLeft" => "MetaLeft",
        "SuperRight" => "MetaRight",
        other => other,
    };
    Code::from_str(name).unwrap_or(Code::Unidentified)
}

/// A mouse button press or release at `point` (physical pixels from the page's top-left).
pub fn mouse_button(
    state: ElementState,
    button: WinitButton,
    point: servo::DevicePoint,
) -> InputEvent {
    let action = match state {
        ElementState::Pressed => MouseButtonAction::Down,
        ElementState::Released => MouseButtonAction::Up,
    };
    let button = match button {
        WinitButton::Left => MouseButton::Primary,
        WinitButton::Middle => MouseButton::Auxiliary,
        WinitButton::Right => MouseButton::Secondary,
        WinitButton::Back => MouseButton::Back,
        WinitButton::Forward => MouseButton::Forward,
        WinitButton::Other(n) => MouseButton::Other(n),
    };
    InputEvent::MouseButton(MouseButtonEvent::new(action, button, point.into()))
}

/// The mouse pointer shape a page asked for, in egui's terms.
pub fn cursor_icon(cursor: servo::Cursor) -> egui::CursorIcon {
    use egui::CursorIcon as E;
    use servo::Cursor as S;
    match cursor {
        S::None => E::None,
        S::Default => E::Default,
        S::Pointer => E::PointingHand,
        S::ContextMenu => E::ContextMenu,
        S::Help => E::Help,
        S::Progress => E::Progress,
        S::Wait => E::Wait,
        S::Cell => E::Cell,
        S::Crosshair => E::Crosshair,
        S::Text => E::Text,
        S::VerticalText => E::VerticalText,
        S::Alias => E::Alias,
        S::Copy => E::Copy,
        S::Move => E::Move,
        S::NoDrop => E::NoDrop,
        S::NotAllowed => E::NotAllowed,
        S::Grab => E::Grab,
        S::Grabbing => E::Grabbing,
        S::EResize => E::ResizeEast,
        S::NResize => E::ResizeNorth,
        S::NeResize => E::ResizeNorthEast,
        S::NwResize => E::ResizeNorthWest,
        S::SResize => E::ResizeSouth,
        S::SeResize => E::ResizeSouthEast,
        S::SwResize => E::ResizeSouthWest,
        S::WResize => E::ResizeWest,
        S::EwResize => E::ResizeHorizontal,
        S::NsResize => E::ResizeVertical,
        S::NeswResize => E::ResizeNeSw,
        S::NwseResize => E::ResizeNwSe,
        S::ColResize => E::ResizeColumn,
        S::RowResize => E::ResizeRow,
        S::AllScroll => E::AllScroll,
        S::ZoomIn => E::ZoomIn,
        S::ZoomOut => E::ZoomOut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::KeyCode;

    #[test]
    fn key_names_match_the_web() {
        assert_eq!(
            key(&WinitKey::Named(WinitNamed::Enter)),
            Key::Named(NamedKey::Enter)
        );
        assert_eq!(
            key(&WinitKey::Named(WinitNamed::ArrowLeft)),
            Key::Named(NamedKey::ArrowLeft)
        );
        assert_eq!(
            key(&WinitKey::Named(WinitNamed::Backspace)),
            Key::Named(NamedKey::Backspace)
        );
        assert_eq!(
            key(&WinitKey::Named(WinitNamed::Tab)),
            Key::Named(NamedKey::Tab)
        );
        assert_eq!(
            key(&WinitKey::Named(WinitNamed::Space)),
            Key::Character(" ".into())
        );
        assert_eq!(
            key(&WinitKey::Named(WinitNamed::Super)),
            Key::Named(NamedKey::Meta)
        );
        assert_eq!(
            key(&WinitKey::Character("é".into())),
            Key::Character("é".into())
        );
    }

    #[test]
    fn code_names_match_the_web() {
        assert_eq!(code(PhysicalKey::Code(KeyCode::KeyA)), Code::KeyA);
        assert_eq!(code(PhysicalKey::Code(KeyCode::Digit1)), Code::Digit1);
        assert_eq!(code(PhysicalKey::Code(KeyCode::ShiftLeft)), Code::ShiftLeft);
        assert_eq!(code(PhysicalKey::Code(KeyCode::SuperLeft)), Code::MetaLeft);
        assert_eq!(code(PhysicalKey::Code(KeyCode::Enter)), Code::Enter);
    }
}
