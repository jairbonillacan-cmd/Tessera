pub use crate::config::KeyBindings;
use serde::{Deserialize, Serialize};

/// Canonical rebindable gameplay actions mapped onto `KeyBindings` in `GameSettings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyAction {
    MoveForward,
    MoveBackward,
    MoveLeft,
    MoveRight,
    Jump,
    Sneak,
    Sprint,
    Fly,
    Inventory,
    CycleCamera,
    ToggleDebugHud,
    ToggleHideHud,
    ToggleFullscreen,
}

impl KeyAction {
    pub const ALL: &'static [Self] = &[
        Self::MoveForward,
        Self::MoveBackward,
        Self::MoveLeft,
        Self::MoveRight,
        Self::Jump,
        Self::Sneak,
        Self::Sprint,
        Self::Fly,
        Self::Inventory,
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
            Self::Jump => "Jump / Swim Up / Fly Up",
            Self::Sneak => "Sneak / Dive / Fly Down",
            Self::Sprint => "Sprint",
            Self::Fly => "Toggle Flight",
            Self::Inventory => "Open / Close Inventory",
            Self::CycleCamera => "Cycle Camera (FP / TP / Iso)",
            Self::ToggleDebugHud => "Toggle F3 Telemetry HUD",
            Self::ToggleHideHud => "Hide / Show HUD",
            Self::ToggleFullscreen => "Toggle Fullscreen",
        }
    }

    pub fn default_key_name(self) -> &'static str {
        match self {
            Self::MoveForward => "KeyW",
            Self::MoveBackward => "KeyS",
            Self::MoveLeft => "KeyA",
            Self::MoveRight => "KeyD",
            Self::Jump => "Space",
            Self::Sneak => "ShiftLeft",
            Self::Sprint => "ControlLeft",
            Self::Fly => "KeyF",
            Self::Inventory => "KeyE",
            Self::CycleCamera => "KeyC",
            Self::ToggleDebugHud => "F3",
            Self::ToggleHideHud => "F1",
            Self::ToggleFullscreen => "F11",
        }
    }

    pub fn get_key_name<'a>(self, kb: &'a KeyBindings) -> &'a str {
        match self {
            Self::MoveForward => &kb.move_forward,
            Self::MoveBackward => &kb.move_backward,
            Self::MoveLeft => &kb.move_left,
            Self::MoveRight => &kb.move_right,
            Self::Jump => &kb.jump,
            Self::Sneak => &kb.sneak,
            Self::Sprint => &kb.sprint,
            Self::Fly => &kb.toggle_fly,
            Self::Inventory => &kb.inventory,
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
            Self::Fly => kb.toggle_fly = name,
            Self::Inventory => kb.inventory = name,
            Self::CycleCamera => kb.cycle_camera = name,
            Self::ToggleDebugHud => kb.toggle_debug_hud = name,
            Self::ToggleHideHud => kb.toggle_hide_hud = name,
            Self::ToggleFullscreen => kb.toggle_fullscreen = name,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GameSettings;
    use std::collections::HashSet;

    #[test]
    fn default_keybindings_have_no_collisions_and_match_actions() {
        let kb = KeyBindings::default();
        let mut seen = HashSet::new();
        for &action in KeyAction::ALL {
            let bound = action.get_key_name(&kb);
            assert_eq!(bound, action.default_key_name());
            assert!(
                seen.insert(bound),
                "Duplicate default keybinding `{bound}` for {action:?}"
            );
        }
        assert_eq!(KeyAction::Fly.get_key_name(&kb), "KeyF");
        assert_eq!(KeyAction::Inventory.get_key_name(&kb), "KeyE");
    }

    #[test]
    fn legacy_settings_ron_without_inventory_or_fly_loads_cleanly() {
        let legacy_ron = r#"(
            player_name: "LegacyExplorer",
            keybindings: (
                move_forward: "KeyW",
                move_backward: "KeyS",
                move_left: "KeyA",
                move_right: "KeyD",
                jump: "Space",
            ),
        )"#;
        let parsed: GameSettings = ron::from_str(legacy_ron)
            .expect("Legacy settings.ron missing new keybindings must deserialize cleanly");
        assert_eq!(parsed.player_name, "LegacyExplorer");
        assert_eq!(parsed.keybindings.toggle_fly, "KeyF");
        assert_eq!(parsed.keybindings.inventory, "KeyE");
        assert_eq!(parsed.keybindings.move_forward, "KeyW");
    }
}
