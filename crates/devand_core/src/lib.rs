pub mod config;
pub mod day_cycle;
pub mod i18n;
pub mod keybindings;
pub mod launch;
pub mod paths;
pub mod time;
pub mod world_meta;

pub use glam;

pub const STUDIO_NAME: &str = "Devand";
pub const STUDIO_DOMAIN: &str = "devand.net";
pub const ENGINE_NAME: &str = "Devand Engine";
pub const GAME_NAME: &str = "Tessera";
pub const ENGINE_VERSION: &str = "0.1.0";
pub const SIM_TICK_HZ: f64 = 60.0;
pub const SIM_DT: f32 = 1.0 / 60.0;
