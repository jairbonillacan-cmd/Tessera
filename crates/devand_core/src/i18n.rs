use crate::config::Language;

/// Lightweight localization table (English default, Spanish ready).
pub struct Strings {
    pub play: &'static str,
    pub continue_game: &'static str,
    pub worlds: &'static str,
    pub settings: &'static str,
    pub console: &'static str,
    pub resume: &'static str,
    pub save_and_menu: &'static str,
    pub reset_world: &'static str,
    pub quit: &'static str,
}

impl Strings {
    pub fn for_lang(lang: Language) -> Self {
        match lang {
            Language::En => Self {
                play: "Play",
                continue_game: "Play World",
                worlds: "Worlds",
                settings: "Settings",
                console: "Console",
                resume: "Resume",
                save_and_menu: "Save & Main Menu",
                reset_world: "Reset Flat World",
                quit: "Quit to Desktop",
            },
            Language::Es => Self {
                play: "Jugar",
                continue_game: "Entrar al Mundo",
                worlds: "Mundos",
                settings: "Ajustes",
                console: "Consola",
                resume: "Reanudar",
                save_and_menu: "Guardar y Menú",
                reset_world: "Reiniciar Mundo Plano",
                quit: "Salir al Escritorio",
            },
        }
    }
}
