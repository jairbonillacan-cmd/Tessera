use devand_core::config::KeyBindings;
use winit::keyboard::KeyCode;

/// All user-rebindable game control actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlAction {
    MoveForward,
    MoveBackward,
    MoveLeft,
    MoveRight,
    Jump,
    Sneak,
    Sprint,
    ToggleFly,
    Inventory,
    CycleCamera,
    ToggleDebugHud,
    ToggleHideHud,
    ToggleFullscreen,
    DropItem,
}

impl ControlAction {
    pub const ALL: &'static [Self] = &[
        Self::MoveForward,
        Self::MoveBackward,
        Self::MoveLeft,
        Self::MoveRight,
        Self::Jump,
        Self::Sneak,
        Self::Sprint,
        Self::ToggleFly,
        Self::Inventory,
        Self::DropItem,
        Self::CycleCamera,
        Self::ToggleDebugHud,
        Self::ToggleHideHud,
        Self::ToggleFullscreen,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MoveForward => "Move Forward",
            Self::MoveBackward => "Move Backward",
            Self::MoveLeft => "Move Left",
            Self::MoveRight => "Move Right",
            Self::Jump => "Jump / Fly Up",
            Self::Sneak => "Sneak / Fly Down",
            Self::Sprint => "Sprint",
            Self::ToggleFly => "Toggle Flight (Fly)",
            Self::Inventory => "Open / Close Inventory",
            Self::DropItem => "Drop Held Item (Ctrl = Stack)",
            Self::CycleCamera => "Cycle Camera (FP / TP / Iso)",
            Self::ToggleDebugHud => "Toggle F3 Telemetry HUD",
            Self::ToggleHideHud => "Hide / Show HUD",
            Self::ToggleFullscreen => "Toggle Fullscreen",
        }
    }

    pub fn get_key_name(self, kb: &KeyBindings) -> &str {
        match self {
            Self::MoveForward => &kb.move_forward,
            Self::MoveBackward => &kb.move_backward,
            Self::MoveLeft => &kb.move_left,
            Self::MoveRight => &kb.move_right,
            Self::Jump => &kb.jump,
            Self::Sneak => &kb.sneak,
            Self::Sprint => &kb.sprint,
            Self::ToggleFly => &kb.toggle_fly,
            Self::Inventory => &kb.inventory,
            Self::DropItem => &kb.drop_item,
            Self::CycleCamera => &kb.cycle_camera,
            Self::ToggleDebugHud => &kb.toggle_debug_hud,
            Self::ToggleHideHud => &kb.toggle_hide_hud,
            Self::ToggleFullscreen => &kb.toggle_fullscreen,
        }
    }

    pub fn set_key_name(self, kb: &mut KeyBindings, name: String) {
        match self {
            Self::MoveForward => kb.move_forward = name,
            Self::MoveBackward => kb.move_backward = name,
            Self::MoveLeft => kb.move_left = name,
            Self::MoveRight => kb.move_right = name,
            Self::Jump => kb.jump = name,
            Self::Sneak => kb.sneak = name,
            Self::Sprint => kb.sprint = name,
            Self::ToggleFly => kb.toggle_fly = name,
            Self::Inventory => kb.inventory = name,
            Self::DropItem => kb.drop_item = name,
            Self::CycleCamera => kb.cycle_camera = name,
            Self::ToggleDebugHud => kb.toggle_debug_hud = name,
            Self::ToggleHideHud => kb.toggle_hide_hud = name,
            Self::ToggleFullscreen => kb.toggle_fullscreen = name,
        }
    }

    pub fn keycode(self, kb: &KeyBindings) -> Option<KeyCode> {
        str_to_keycode(self.get_key_name(kb))
    }
}

pub fn keycode_to_str(code: KeyCode) -> Option<&'static str> {
    Some(match code {
        KeyCode::KeyA => "KeyA",
        KeyCode::KeyB => "KeyB",
        KeyCode::KeyC => "KeyC",
        KeyCode::KeyD => "KeyD",
        KeyCode::KeyE => "KeyE",
        KeyCode::KeyF => "KeyF",
        KeyCode::KeyG => "KeyG",
        KeyCode::KeyH => "KeyH",
        KeyCode::KeyI => "KeyI",
        KeyCode::KeyJ => "KeyJ",
        KeyCode::KeyK => "KeyK",
        KeyCode::KeyL => "KeyL",
        KeyCode::KeyM => "KeyM",
        KeyCode::KeyN => "KeyN",
        KeyCode::KeyO => "KeyO",
        KeyCode::KeyP => "KeyP",
        KeyCode::KeyQ => "KeyQ",
        KeyCode::KeyR => "KeyR",
        KeyCode::KeyS => "KeyS",
        KeyCode::KeyT => "KeyT",
        KeyCode::KeyU => "KeyU",
        KeyCode::KeyV => "KeyV",
        KeyCode::KeyW => "KeyW",
        KeyCode::KeyX => "KeyX",
        KeyCode::KeyY => "KeyY",
        KeyCode::KeyZ => "KeyZ",
        KeyCode::Digit0 => "Digit0",
        KeyCode::Digit1 => "Digit1",
        KeyCode::Digit2 => "Digit2",
        KeyCode::Digit3 => "Digit3",
        KeyCode::Digit4 => "Digit4",
        KeyCode::Digit5 => "Digit5",
        KeyCode::Digit6 => "Digit6",
        KeyCode::Digit7 => "Digit7",
        KeyCode::Digit8 => "Digit8",
        KeyCode::Digit9 => "Digit9",
        KeyCode::Space => "Space",
        KeyCode::ShiftLeft => "ShiftLeft",
        KeyCode::ShiftRight => "ShiftRight",
        KeyCode::ControlLeft => "ControlLeft",
        KeyCode::ControlRight => "ControlRight",
        KeyCode::AltLeft => "AltLeft",
        KeyCode::AltRight => "AltRight",
        KeyCode::SuperLeft => "SuperLeft",
        KeyCode::SuperRight => "SuperRight",
        KeyCode::Tab => "Tab",
        KeyCode::Enter => "Enter",
        KeyCode::Backspace => "Backspace",
        KeyCode::ArrowUp => "ArrowUp",
        KeyCode::ArrowDown => "ArrowDown",
        KeyCode::ArrowLeft => "ArrowLeft",
        KeyCode::ArrowRight => "ArrowRight",
        KeyCode::F1 => "F1",
        KeyCode::F2 => "F2",
        KeyCode::F3 => "F3",
        KeyCode::F4 => "F4",
        KeyCode::F5 => "F5",
        KeyCode::F6 => "F6",
        KeyCode::F7 => "F7",
        KeyCode::F8 => "F8",
        KeyCode::F9 => "F9",
        KeyCode::F10 => "F10",
        KeyCode::F11 => "F11",
        KeyCode::F12 => "F12",
        _ => return None,
    })
}

pub fn str_to_keycode(s: &str) -> Option<KeyCode> {
    Some(match s {
        "KeyA" => KeyCode::KeyA,
        "KeyB" => KeyCode::KeyB,
        "KeyC" => KeyCode::KeyC,
        "KeyD" => KeyCode::KeyD,
        "KeyE" => KeyCode::KeyE,
        "KeyF" => KeyCode::KeyF,
        "KeyG" => KeyCode::KeyG,
        "KeyH" => KeyCode::KeyH,
        "KeyI" => KeyCode::KeyI,
        "KeyJ" => KeyCode::KeyJ,
        "KeyK" => KeyCode::KeyK,
        "KeyL" => KeyCode::KeyL,
        "KeyM" => KeyCode::KeyM,
        "KeyN" => KeyCode::KeyN,
        "KeyO" => KeyCode::KeyO,
        "KeyP" => KeyCode::KeyP,
        "KeyQ" => KeyCode::KeyQ,
        "KeyR" => KeyCode::KeyR,
        "KeyS" => KeyCode::KeyS,
        "KeyT" => KeyCode::KeyT,
        "KeyU" => KeyCode::KeyU,
        "KeyV" => KeyCode::KeyV,
        "KeyW" => KeyCode::KeyW,
        "KeyX" => KeyCode::KeyX,
        "KeyY" => KeyCode::KeyY,
        "KeyZ" => KeyCode::KeyZ,
        "Digit0" => KeyCode::Digit0,
        "Digit1" => KeyCode::Digit1,
        "Digit2" => KeyCode::Digit2,
        "Digit3" => KeyCode::Digit3,
        "Digit4" => KeyCode::Digit4,
        "Digit5" => KeyCode::Digit5,
        "Digit6" => KeyCode::Digit6,
        "Digit7" => KeyCode::Digit7,
        "Digit8" => KeyCode::Digit8,
        "Digit9" => KeyCode::Digit9,
        "Space" => KeyCode::Space,
        "ShiftLeft" => KeyCode::ShiftLeft,
        "ShiftRight" => KeyCode::ShiftRight,
        "ControlLeft" => KeyCode::ControlLeft,
        "ControlRight" => KeyCode::ControlRight,
        "AltLeft" => KeyCode::AltLeft,
        "AltRight" => KeyCode::AltRight,
        "SuperLeft" => KeyCode::SuperLeft,
        "SuperRight" => KeyCode::SuperRight,
        "Tab" => KeyCode::Tab,
        "Enter" => KeyCode::Enter,
        "Backspace" => KeyCode::Backspace,
        "ArrowUp" => KeyCode::ArrowUp,
        "ArrowDown" => KeyCode::ArrowDown,
        "ArrowLeft" => KeyCode::ArrowLeft,
        "ArrowRight" => KeyCode::ArrowRight,
        "F1" => KeyCode::F1,
        "F2" => KeyCode::F2,
        "F3" => KeyCode::F3,
        "F4" => KeyCode::F4,
        "F5" => KeyCode::F5,
        "F6" => KeyCode::F6,
        "F7" => KeyCode::F7,
        "F8" => KeyCode::F8,
        "F9" => KeyCode::F9,
        "F10" => KeyCode::F10,
        "F11" => KeyCode::F11,
        "F12" => KeyCode::F12,
        _ => return None,
    })
}

pub fn pretty_key_name(canonical: &str) -> String {
    pretty_key_name_for_platform(canonical, cfg!(target_os = "macos"))
}

pub fn pretty_key_name_for_platform(canonical: &str, is_macos: bool) -> String {
    if let Some(letter) = canonical.strip_prefix("Key") {
        return letter.to_string();
    }
    if let Some(digit) = canonical.strip_prefix("Digit") {
        return digit.to_string();
    }
    match canonical {
        "ShiftLeft" => "L-Shift".to_string(),
        "ShiftRight" => "R-Shift".to_string(),
        "ControlLeft" => "L-Ctrl".to_string(),
        "ControlRight" => "R-Ctrl".to_string(),
        "AltLeft" => if is_macos { "L-Option" } else { "L-Alt" }.to_string(),
        "AltRight" => if is_macos { "R-Option" } else { "R-Alt" }.to_string(),
        "SuperLeft" => if is_macos { "L-Cmd" } else { "L-Super" }.to_string(),
        "SuperRight" => if is_macos { "R-Cmd" } else { "R-Super" }.to_string(),
        "ArrowUp" => "Up".to_string(),
        "ArrowDown" => "Down".to_string(),
        "ArrowLeft" => "Left".to_string(),
        "ArrowRight" => "Right".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn super_and_alt_modifiers_roundtrip_and_format_for_macos_and_desktop() {
        assert_eq!(keycode_to_str(KeyCode::SuperLeft), Some("SuperLeft"));
        assert_eq!(keycode_to_str(KeyCode::SuperRight), Some("SuperRight"));
        assert_eq!(str_to_keycode("SuperLeft"), Some(KeyCode::SuperLeft));
        assert_eq!(str_to_keycode("SuperRight"), Some(KeyCode::SuperRight));

        assert_eq!(pretty_key_name_for_platform("SuperLeft", true), "L-Cmd");
        assert_eq!(pretty_key_name_for_platform("SuperRight", true), "R-Cmd");
        assert_eq!(pretty_key_name_for_platform("AltLeft", true), "L-Option");
        assert_eq!(pretty_key_name_for_platform("AltRight", true), "R-Option");

        assert_eq!(pretty_key_name_for_platform("SuperLeft", false), "L-Super");
        assert_eq!(pretty_key_name_for_platform("AltLeft", false), "L-Alt");
    }
}
