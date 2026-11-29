//! Minimalist **Tessera v2** Client UI — Quiet Frameless Main Menu, Story/Freeplay Modes,
//! Clean 3D-Icon Hotbar & Survival Bars, Main-Menu-Only Skin Studio Host, Minimalist Modals,
//! and `F3` Telemetry.
//!
//! Built strictly on [`crate::ui_theme`] (embedded IBM Plex typography, `6 px` rounded
//! smoked-obsidian panels, velvety gradient scrims, calm custom controls, zero default egui
//! widgets, zero sci-fi chamfers, and zero unsupported Unicode glyphs) and
//! [`crate::block_icons::BlockIconCache`] (real `64×64` 3D isometric PBR block thumbnails).

use crate::block_icons::BlockIconCache;
use crate::brand::BrandTextures;
use crate::chat::{draw_chat_overlay, ChatState};
use crate::intro::draw_devand_intro;
use crate::inventory::{draw_inventory_overlay, InventoryAction, InventoryState, HOTBAR_SIZE};
use crate::keybind::{pretty_key_name, ControlAction};
use crate::skin_studio::SkinStudioState;
use crate::ui_theme;
use devand_core::config::{
    CloudQuality, FpsLimit, GameSettings, KeyBindings, Language, QualityPreset, ShaderQuality,
    ShadowQuality,
};
use devand_core::time::FrameMetrics;
use devand_core::world_meta::{GameMode, WorldMeta};
use devand_core::{ENGINE_NAME, ENGINE_VERSION, GAME_NAME};
use devand_render::cloud_layer_at_pos;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, StrokeKind};
use tessera_sim::{TesseraSim, WORLD_MAX_Y, WORLD_MIN_Y};

/// Duration (in seconds) that the active hotbar item title stays visible after switching slots.
pub const HOTBAR_LABEL_HOLD_SECS: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenState {
    DevandIntro,
    MainMenu,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuSubPanel {
    Home,
    Worlds,
    SkinStudio,
    Settings,
    Controls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Graphics,
    Atmosphere,
    Audio,
}

impl SettingsTab {
    const ALL: &'static [Self] = &[Self::Graphics, Self::Atmosphere, Self::Audio];

    fn label(self) -> &'static str {
        match self {
            Self::Graphics => "Graphics",
            Self::Atmosphere => "Atmosphere",
            Self::Audio => "Audio",
        }
    }
}

#[derive(Debug, Clone)]
pub enum UiAction {
    IntroFinished,
    Play,
    Resume,
    SetGameMode(GameMode),
    SaveWorld,
    ResetWorld,
    SwitchWorld(WorldMeta),
    CreateWorld {
        name: String,
        seed: u64,
        game_mode: GameMode,
    },
    ReturnToMainMenu,
    SettingsChanged,
    SkinConfigChanged,
    SkinLiveRgbaChanged,
    ChatSubmitted(String),
    CloseInventory,
    SelectHotbarSlot(usize),
    UiClick,
    Quit,
}

/// Strictly enforces that `MainMenu`, `DevandIntro`, and `Paused` NEVER render gameplay HUD,
/// `F3` diagnostics, chat console, or inventory overlays — even when launched with `--debug-hud`.
#[inline]
pub fn allows_gameplay_overlays(screen: ScreenState) -> bool {
    matches!(screen, ScreenState::Playing)
}

pub struct ClientUiState {
    pub screen: ScreenState,
    pub after_intro_screen: ScreenState,
    pub intro_elapsed: f32,
    pub sub_panel: MenuSubPanel,
    pub settings_tab: SettingsTab,
    pub listening_rebind: Option<ControlAction>,
    pub show_debug_hud: bool,
    pub hide_hud: bool,
    pub new_world_name: String,
    pub new_world_seed: String,
    pub new_world_game_mode: GameMode,
    pub hotbar_label_timer: f32,
    pub toast_message: Option<(String, f32)>,
}

impl ClientUiState {
    pub fn new(skip_intro: bool, skip_menu: bool, show_debug_hud: bool) -> Self {
        let after_intro = if skip_menu {
            ScreenState::Playing
        } else {
            ScreenState::MainMenu
        };
        Self {
            screen: if skip_intro {
                after_intro
            } else {
                ScreenState::DevandIntro
            },
            after_intro_screen: after_intro,
            intro_elapsed: 0.0,
            sub_panel: MenuSubPanel::Home,
            settings_tab: SettingsTab::Graphics,
            listening_rebind: None,
            show_debug_hud,
            hide_hud: false,
            new_world_name: "New Flat World".to_string(),
            new_world_seed: "20261127".to_string(),
            new_world_game_mode: GameMode::Freeplay,
            hotbar_label_timer: HOTBAR_LABEL_HOLD_SECS,
            toast_message: None,
        }
    }

    /// True ONLY when the Live 3D Turntable Skin Studio is open from the Main Menu.
    #[inline]
    pub fn is_skin_studio_open(&self) -> bool {
        self.screen == ScreenState::MainMenu && self.sub_panel == MenuSubPanel::SkinStudio
    }

    pub fn bump_hotbar_label(&mut self) {
        self.hotbar_label_timer = HOTBAR_LABEL_HOLD_SECS;
    }

    pub fn notify(&mut self, msg: impl Into<String>) {
        self.toast_message = Some((msg.into(), 2.6));
    }

    pub fn tick_timers(&mut self, dt: f32) {
        if self.screen == ScreenState::DevandIntro {
            self.intro_elapsed += dt;
        }
        if self.screen == ScreenState::Playing && self.hotbar_label_timer > 0.0 {
            self.hotbar_label_timer = (self.hotbar_label_timer - dt).max(0.0);
        }
        if let Some((_, ttl)) = &mut self.toast_message {
            *ttl -= dt;
            if *ttl <= 0.0 {
                self.toast_message = None;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_client_ui(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    chat: &mut ChatState,
    inventory: &mut InventoryState,
    skin_studio: &mut SkinStudioState,
    icon_cache: &mut BlockIconCache,
    brand: &BrandTextures,
    settings: &mut GameSettings,
    sim: &TesseraSim,
    metrics: &FrameMetrics,
    elapsed_secs: f32,
) -> Vec<UiAction> {
    let mut actions = Vec::new();

    match ui_state.screen {
        ScreenState::DevandIntro => {
            if draw_devand_intro(ctx, brand, ui_state.intro_elapsed) {
                actions.push(UiAction::IntroFinished);
            }
            return actions;
        }
        ScreenState::MainMenu => {
            draw_main_menu(
                ctx,
                ui_state,
                skin_studio,
                brand,
                settings,
                sim,
                &mut actions,
            );
        }
        ScreenState::Paused => {
            draw_pause_menu(ctx, ui_state, settings, &mut actions);
        }
        ScreenState::Playing => {
            if allows_gameplay_overlays(ui_state.screen) {
                if !ui_state.hide_hud {
                    draw_gameplay_hud(
                        ctx,
                        sim,
                        inventory,
                        icon_cache,
                        chat.open,
                        inventory.open,
                        ui_state.hotbar_label_timer,
                    );
                    if !inventory.open
                        && let Some(submitted) = draw_chat_overlay(ctx, chat)
                    {
                        actions.push(UiAction::ChatSubmitted(submitted));
                    }
                }
                if inventory.open {
                    for inv_action in
                        draw_inventory_overlay(ctx, inventory, sim.selected_slot, icon_cache)
                    {
                        match inv_action {
                            InventoryAction::Close => actions.push(UiAction::CloseInventory),
                            InventoryAction::SelectSlot(slot) => {
                                actions.push(UiAction::SelectHotbarSlot(slot));
                            }
                            InventoryAction::Equipped { slot, block } => {
                                actions.push(UiAction::SelectHotbarSlot(slot));
                                ui_state.notify(format!(
                                    "Slot {} · {}",
                                    slot + 1,
                                    block.def().display_name
                                ));
                            }
                        }
                    }
                }
                if ui_state.show_debug_hud {
                    draw_voxium_debug_hud(ctx, settings, sim, metrics, elapsed_secs, &mut actions);
                }
            }
        }
    }

    if let Some((msg, _)) = &ui_state.toast_message {
        egui::Area::new(egui::Id::new("toast_banner"))
            .movable(false)
            .anchor(Align2::CENTER_TOP, vec2(0.0, 16.0))
            .show(ctx, |ui| {
                let resp = egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(16, 8))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(msg)
                                .font(ui_theme::font_regular(13.0))
                                .color(ui_theme::HUESO),
                        );
                    });
                let bg = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Middle,
                    egui::Id::new("toast_banner_bg"),
                ));
                ui_theme::paint_chamfered_panel(
                    &bg,
                    resp.response.rect,
                    6.0,
                    ui_theme::with_alpha(ui_theme::BASALTO, 226),
                    ui_theme::BORDER_SUBTLE,
                    None,
                );
            });
    }

    actions
}

// ============================================================================
// MINIMALIST FRAMELESS MAIN MENU
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_main_menu(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    skin_studio: &mut SkinStudioState,
    brand: &BrandTextures,
    settings: &mut GameSettings,
    sim: &TesseraSim,
    actions: &mut Vec<UiAction>,
) {
    match ui_state.sub_panel {
        MenuSubPanel::SkinStudio => {
            dispatch_skin_studio(ctx, ui_state, skin_studio, settings, actions);
            return;
        }
        MenuSubPanel::Settings => {
            draw_settings_modal(ctx, ui_state, settings, actions);
            return;
        }
        MenuSubPanel::Worlds => {
            draw_worlds_modal(ctx, ui_state, sim, actions);
            return;
        }
        MenuSubPanel::Controls => {
            draw_controls_modal(ctx, ui_state, settings, actions);
            return;
        }
        MenuSubPanel::Home => {}
    }

    let screen = ctx.screen_rect();
    let bg_painter = ctx.layer_painter(egui::LayerId::background());
    // Smooth horizontal gradient scrim fading cleanly into the sunlit plaza
    ui_theme::paint_horizontal_scrim(&bg_painter, screen, 286.0, 248.0, 218);

    egui::Area::new(egui::Id::new("main_menu_editorial"))
        .movable(false)
        .anchor(Align2::LEFT_CENTER, vec2(52.0, -4.0))
        .show(ctx, |ui| {
            let col_w = 286.0;
            ui.set_width(col_w);
            ui.vertical(|ui| {
                // Crisp Tessera Imagotipo only (no redundant studio eyebrow, tagline, or seed badge)
                if let Some((tex, [tw, th])) = &brand.tessera_imagotipo {
                    let w = 248.0;
                    let h = w * (*th / tw.max(1.0));
                    ui.image(egui::load::SizedTexture::new(tex.id(), vec2(w, h)));
                } else {
                    ui.label(
                        egui::RichText::new(GAME_NAME.to_uppercase())
                            .font(ui_theme::font_semibold(40.0))
                            .color(ui_theme::HUESO),
                    );
                }

                ui.add_space(22.0);

                // Minimal Story | Freeplay mode selector right above Play CTA
                let active_mode = sim.game_mode();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for &mode in GameMode::ALL {
                        if ui_theme::pill_tab(ui, mode.label(), active_mode == mode).clicked() {
                            actions.push(UiAction::SetGameMode(mode));
                        }
                    }
                });

                ui.add_space(10.0);

                // Primary Play CTA
                if ui_theme::cta_button(ui, "Play", vec2(col_w, 42.0)).clicked() {
                    actions.push(UiAction::Play);
                }

                ui.add_space(14.0);

                // Clean subtitle-free minimalist navigation stack
                if ui_theme::nav_item(ui, "Worlds", None, false, false, col_w).clicked() {
                    actions.push(UiAction::UiClick);
                    ui_state.new_world_game_mode = sim.game_mode();
                    ui_state.sub_panel = MenuSubPanel::Worlds;
                }
                if ui_theme::nav_item(ui, "Skin", None, false, false, col_w).clicked() {
                    actions.push(UiAction::UiClick);
                    skin_studio.sync_from_config(&settings.player_skin);
                    ui_state.sub_panel = MenuSubPanel::SkinStudio;
                }
                if ui_theme::nav_item(ui, "Settings", None, false, false, col_w).clicked() {
                    actions.push(UiAction::UiClick);
                    ui_state.sub_panel = MenuSubPanel::Settings;
                }
                if ui_theme::nav_item(ui, "Controls", None, false, false, col_w).clicked() {
                    actions.push(UiAction::UiClick);
                    ui_state.sub_panel = MenuSubPanel::Controls;
                }

                ui.add_space(8.0);
                let (sep_r, _) = ui.allocate_exact_size(vec2(col_w, 2.0), Sense::hover());
                ui.painter().line_segment(
                    [
                        pos2(sep_r.min.x, sep_r.center().y),
                        pos2(sep_r.min.x + col_w * 0.65, sep_r.center().y),
                    ],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(241, 233, 214, 18)),
                );
                ui.add_space(6.0);

                if ui_theme::nav_item(ui, "Quit", None, false, true, col_w).clicked() {
                    actions.push(UiAction::Quit);
                }
            });
        });

    // Bottom-left quiet version whisper (~35% alpha, zero engine/stack clutter)
    let whisper = format!("v{ENGINE_VERSION}");
    bg_painter.text(
        pos2(screen.min.x + 28.0, screen.max.y - 20.0),
        Align2::LEFT_BOTTOM,
        whisper,
        ui_theme::font_mono(10.0),
        ui_theme::with_alpha(ui_theme::HUESO, 90),
    );
}

// ============================================================================
// MINIMALIST PAUSE MENU (ZERO LOGOS, ZERO SUBTITLES, NO SKIN STUDIO)
// ============================================================================

fn draw_pause_menu(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    settings: &mut GameSettings,
    actions: &mut Vec<UiAction>,
) {
    match ui_state.sub_panel {
        MenuSubPanel::Settings => {
            draw_settings_modal(ctx, ui_state, settings, actions);
            return;
        }
        MenuSubPanel::Controls => {
            draw_controls_modal(ctx, ui_state, settings, actions);
            return;
        }
        _ => {}
    }

    let screen = ctx.screen_rect();
    let bg_painter = ctx.layer_painter(egui::LayerId::background());
    ui_theme::paint_radial_vignette(&bg_painter, screen, 138);

    let card_w = 268.0;
    egui::Area::new(egui::Id::new("pause_menu"))
        .movable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let resp = egui::Frame::NONE
                .inner_margin(egui::Margin::same(18))
                .show(ui, |ui| {
                    let inner_w = card_w - 36.0;
                    ui.set_width(inner_w);

                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("Paused")
                                .font(ui_theme::font_semibold(17.0))
                                .color(ui_theme::HUESO),
                        );
                    });

                    ui.add_space(8.0);
                    let (div_rect, _) = ui.allocate_exact_size(vec2(inner_w, 4.0), Sense::hover());
                    ui_theme::paint_incision_divider(ui.painter(), div_rect, ui_theme::PATINA);
                    ui.add_space(10.0);

                    if ui_theme::cta_button(ui, "Resume", vec2(inner_w, 38.0)).clicked() {
                        actions.push(UiAction::Resume);
                    }

                    ui.add_space(8.0);
                    if ui_theme::nav_item(ui, "Settings", None, false, false, inner_w).clicked() {
                        actions.push(UiAction::UiClick);
                        ui_state.sub_panel = MenuSubPanel::Settings;
                    }
                    if ui_theme::nav_item(ui, "Controls", None, false, false, inner_w).clicked() {
                        actions.push(UiAction::UiClick);
                        ui_state.sub_panel = MenuSubPanel::Controls;
                    }
                    if ui_theme::nav_item(ui, "Save World", None, false, false, inner_w).clicked() {
                        actions.push(UiAction::SaveWorld);
                    }
                    if ui_theme::nav_item(ui, "Reset World", None, false, false, inner_w).clicked()
                    {
                        actions.push(UiAction::ResetWorld);
                    }
                    if ui_theme::nav_item(ui, "Main Menu", None, false, false, inner_w).clicked() {
                        actions.push(UiAction::ReturnToMainMenu);
                    }

                    ui.add_space(6.0);
                    let (sep_r, _) = ui.allocate_exact_size(vec2(inner_w, 2.0), Sense::hover());
                    ui.painter().line_segment(
                        [
                            pos2(sep_r.min.x, sep_r.center().y),
                            pos2(sep_r.max.x, sep_r.center().y),
                        ],
                        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(241, 233, 214, 18)),
                    );
                    ui.add_space(4.0);

                    if ui_theme::nav_item(ui, "Quit", None, false, true, inner_w).clicked() {
                        actions.push(UiAction::Quit);
                    }
                });

            let card_bg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::new("pause_menu_card_bg"),
            ));
            ui_theme::paint_chamfered_panel(
                &card_bg,
                resp.response.rect,
                6.0,
                ui_theme::with_alpha(ui_theme::BASALTO, 236),
                ui_theme::BORDER_SUBTLE,
                None,
            );
        });
}

fn dispatch_skin_studio(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    skin_studio: &mut SkinStudioState,
    settings: &mut GameSettings,
    actions: &mut Vec<UiAction>,
) {
    let out = skin_studio.draw_skin_studio(ctx, &mut settings.player_skin);
    if out.live_rgba_changed {
        actions.push(UiAction::SkinLiveRgbaChanged);
    }
    if out.config_changed {
        actions.push(UiAction::SkinConfigChanged);
    }
    if out.close_requested {
        actions.push(UiAction::UiClick);
        ui_state.sub_panel = MenuSubPanel::Home;
    }
}

// ============================================================================
// MINIMALIST TABBED SETTINGS MODAL
// ============================================================================

fn draw_settings_modal(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    settings: &mut GameSettings,
    actions: &mut Vec<UiAction>,
) {
    let screen = ctx.screen_rect();
    let bg_painter = ctx.layer_painter(egui::LayerId::background());
    ui_theme::paint_radial_vignette(&bg_painter, screen, 138);

    let modal_w = (screen.width() - 80.0).clamp(480.0, 560.0);
    let inner_w = modal_w - 40.0;
    let body_h = (screen.height() - 220.0).clamp(280.0, 440.0);

    egui::Area::new(egui::Id::new("tessera_settings_modal"))
        .movable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let mut changed = false;
            let mut custom_tweaked = false;

            let resp = egui::Frame::NONE
                .inner_margin(egui::Margin::same(20))
                .show(ui, |ui| {
                    ui.set_width(inner_w);

                    // Clean Header (no eyebrow, no top-right quality badge)
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Settings")
                                .font(ui_theme::font_semibold(19.0))
                                .color(ui_theme::HUESO),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for &tab in SettingsTab::ALL.iter().rev() {
                                if ui_theme::pill_tab(
                                    ui,
                                    tab.label(),
                                    ui_state.settings_tab == tab,
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::UiClick);
                                    ui_state.settings_tab = tab;
                                }
                            }
                        });
                    });

                    ui.add_space(8.0);
                    let (div_r, _) = ui.allocate_exact_size(vec2(inner_w, 4.0), Sense::hover());
                    ui_theme::paint_incision_divider(ui.painter(), div_r, ui_theme::PATINA);
                    ui.add_space(10.0);

                    egui::ScrollArea::vertical()
                        .id_salt(("settings_scroll", ui_state.settings_tab as u8))
                        .max_height(body_h)
                        .show(ui, |ui| {
                            ui.set_width(inner_w - 8.0);
                            match ui_state.settings_tab {
                                SettingsTab::Graphics => {
                                    // Single-row Quality pill selector (Low | Medium | High | Ultra)
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new("Quality")
                                                .font(ui_theme::font_regular(13.5))
                                                .color(ui_theme::HUESO),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
                                                for &preset in QualityPreset::SELECTABLE.iter().rev()
                                                {
                                                    if ui_theme::pill_tab(
                                                        ui,
                                                        preset.label(),
                                                        settings.quality_preset == preset,
                                                    )
                                                    .clicked()
                                                    {
                                                        settings.apply_quality_preset(preset);
                                                        actions.push(UiAction::UiClick);
                                                        changed = true;
                                                    }
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(8.0);

                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new("Shaders")
                                                .font(ui_theme::font_regular(13.5))
                                                .color(ui_theme::HUESO),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
                                                for &sq in ShaderQuality::ALL.iter().rev() {
                                                    if draw_mini_choice(
                                                        ui,
                                                        sq.label(),
                                                        settings.shader_quality == sq,
                                                    )
                                                    .clicked()
                                                    {
                                                        settings.shader_quality = sq;
                                                        custom_tweaked = true;
                                                        actions.push(UiAction::UiClick);
                                                    }
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(6.0);

                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new("Shadows")
                                                .font(ui_theme::font_regular(13.5))
                                                .color(ui_theme::HUESO),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                for &sh in ShadowQuality::ALL.iter().rev() {
                                                    if draw_mini_choice(
                                                        ui,
                                                        sh.label(),
                                                        settings.shadow_quality == sh,
                                                    )
                                                    .clicked()
                                                    {
                                                        settings.shadow_quality = sh;
                                                        custom_tweaked = true;
                                                        actions.push(UiAction::UiClick);
                                                    }
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(6.0);

                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new("Clouds")
                                                .font(ui_theme::font_regular(13.5))
                                                .color(ui_theme::HUESO),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                for &cq in CloudQuality::ALL.iter().rev() {
                                                    if draw_mini_choice(
                                                        ui,
                                                        cq.label(),
                                                        settings.cloud_quality == cq,
                                                    )
                                                    .clicked()
                                                    {
                                                        settings.cloud_quality = cq;
                                                        custom_tweaked = true;
                                                        actions.push(UiAction::UiClick);
                                                    }
                                                }
                                            },
                                        );
                                    });

                                    ui.add_space(10.0);
                                    let mut rd = settings.render_distance as f32;
                                    if ui_theme::slider_row(
                                        ui,
                                        "Render Distance",
                                        &mut rd,
                                        4.0..=20.0,
                                        " chunks",
                                        0,
                                    )
                                    .changed()
                                    {
                                        settings.render_distance = rd.round() as u32;
                                        custom_tweaked = true;
                                    }

                                    changed |= ui_theme::slider_row(
                                        ui,
                                        "Field of View",
                                        &mut settings.fov_degrees,
                                        60.0..=110.0,
                                        "°",
                                        0,
                                    )
                                    .changed();

                                    if ui_theme::toggle_switch(
                                        ui,
                                        "HDR Bloom",
                                        &mut settings.bloom_enabled,
                                    )
                                    .changed()
                                    {
                                        custom_tweaked = true;
                                    }
                                    changed |=
                                        ui_theme::toggle_switch(ui, "VSync", &mut settings.vsync)
                                            .changed();
                                    changed |= ui_theme::toggle_switch(
                                        ui,
                                        "Head Bob",
                                        &mut settings.head_bob,
                                    )
                                    .changed();

                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new("FPS Limit")
                                                .font(ui_theme::font_regular(13.5))
                                                .color(ui_theme::HUESO),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                for &preset in FpsLimit::PRESETS.iter().rev() {
                                                    let short = match preset {
                                                        FpsLimit::Unlimited => "Max".to_string(),
                                                        FpsLimit::Cap(v) => format!("{v}"),
                                                    };
                                                    if draw_mini_choice(
                                                        ui,
                                                        &short,
                                                        settings.fps_limit == preset,
                                                    )
                                                    .clicked()
                                                    {
                                                        settings.fps_limit = preset;
                                                        actions.push(UiAction::UiClick);
                                                        changed = true;
                                                    }
                                                }
                                            },
                                        );
                                    });

                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new("Language")
                                                .font(ui_theme::font_regular(13.5))
                                                .color(ui_theme::HUESO),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                if draw_mini_choice(
                                                    ui,
                                                    "Español",
                                                    settings.language == Language::Es,
                                                )
                                                .clicked()
                                                {
                                                    settings.language = Language::Es;
                                                    actions.push(UiAction::UiClick);
                                                    changed = true;
                                                }
                                                if draw_mini_choice(
                                                    ui,
                                                    "English",
                                                    settings.language == Language::En,
                                                )
                                                .clicked()
                                                {
                                                    settings.language = Language::En;
                                                    actions.push(UiAction::UiClick);
                                                    changed = true;
                                                }
                                            },
                                        );
                                    });
                                }
                                SettingsTab::Atmosphere => {
                                    changed |= ui_theme::toggle_switch(
                                        ui,
                                        "Day / Night Cycle",
                                        &mut settings.day_cycle_enabled,
                                    )
                                    .changed();
                                    if settings.day_cycle_enabled {
                                        changed |= ui_theme::slider_row(
                                            ui,
                                            "Cycle Speed",
                                            &mut settings.day_cycle_speed,
                                            0.2..=6.0,
                                            "×",
                                            1,
                                        )
                                        .changed();
                                    }
                                    changed |= ui_theme::slider_row(
                                        ui,
                                        "Sun Elevation",
                                        &mut settings.sun_elevation,
                                        -12.0..=82.0,
                                        "°",
                                        0,
                                    )
                                    .changed();
                                    changed |= ui_theme::slider_row(
                                        ui,
                                        "Sun Azimuth",
                                        &mut settings.sun_azimuth,
                                        0.0..=360.0,
                                        "°",
                                        0,
                                    )
                                    .changed();

                                    ui.add_space(6.0);
                                    if ui_theme::slider_row(
                                        ui,
                                        "God Rays",
                                        &mut settings.god_rays_strength,
                                        0.0..=1.5,
                                        "",
                                        2,
                                    )
                                    .changed()
                                    {
                                        custom_tweaked = true;
                                    }
                                    if ui_theme::slider_row(
                                        ui,
                                        "Cloud Shadows",
                                        &mut settings.cloud_shadow_strength,
                                        0.0..=1.0,
                                        "",
                                        2,
                                    )
                                    .changed()
                                    {
                                        custom_tweaked = true;
                                    }
                                    if settings.bloom_enabled
                                        && ui_theme::slider_row(
                                            ui,
                                            "Bloom Strength",
                                            &mut settings.bloom_strength,
                                            0.0..=1.2,
                                            "",
                                            2,
                                        )
                                        .changed()
                                    {
                                        custom_tweaked = true;
                                    }
                                }
                                SettingsTab::Audio => {
                                    changed |= ui_theme::toggle_switch(
                                        ui,
                                        "Mute Audio",
                                        &mut settings.audio_muted,
                                    )
                                    .changed();

                                    let mut master_pct = settings.master_volume * 100.0;
                                    if ui_theme::slider_row(
                                        ui,
                                        "Master Volume",
                                        &mut master_pct,
                                        0.0..=100.0,
                                        "%",
                                        0,
                                    )
                                    .changed()
                                    {
                                        settings.master_volume = (master_pct / 100.0).clamp(0.0, 1.0);
                                        changed = true;
                                    }

                                    let mut music_pct = settings.music_volume * 100.0;
                                    if ui_theme::slider_row(
                                        ui,
                                        "Music Volume",
                                        &mut music_pct,
                                        0.0..=100.0,
                                        "%",
                                        0,
                                    )
                                    .changed()
                                    {
                                        settings.music_volume = (music_pct / 100.0).clamp(0.0, 1.0);
                                        changed = true;
                                    }

                                    let mut sfx_pct = settings.sfx_volume * 100.0;
                                    if ui_theme::slider_row(
                                        ui,
                                        "SFX Volume",
                                        &mut sfx_pct,
                                        0.0..=100.0,
                                        "%",
                                        0,
                                    )
                                    .changed()
                                    {
                                        settings.sfx_volume = (sfx_pct / 100.0).clamp(0.0, 1.0);
                                        changed = true;
                                    }

                                    ui.add_space(6.0);
                                    changed |= ui_theme::slider_row(
                                        ui,
                                        "Mouse Sensitivity",
                                        &mut settings.mouse_sensitivity,
                                        0.04..=0.45,
                                        "",
                                        2,
                                    )
                                    .changed();
                                }
                            }
                        });

                    if custom_tweaked {
                        settings.quality_preset = QualityPreset::Custom;
                        changed = true;
                    }
                    if changed {
                        actions.push(UiAction::SettingsChanged);
                    }

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui_theme::cta_button(ui, "Done", vec2(124.0, 34.0)).clicked() {
                                actions.push(UiAction::UiClick);
                                ui_state.sub_panel = MenuSubPanel::Home;
                            }
                        });
                    });
                });

            let card_bg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::new("settings_modal_bg"),
            ));
            ui_theme::paint_chamfered_panel(
                &card_bg,
                resp.response.rect,
                6.0,
                ui_theme::with_alpha(ui_theme::BASALTO, 240),
                ui_theme::BORDER_SUBTLE,
                None,
            );
        });
}

// ============================================================================
// MINIMALIST WORLDS & CONTROLS MODALS
// ============================================================================

fn draw_worlds_modal(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    sim: &TesseraSim,
    actions: &mut Vec<UiAction>,
) {
    let screen = ctx.screen_rect();
    let bg_painter = ctx.layer_painter(egui::LayerId::background());
    ui_theme::paint_radial_vignette(&bg_painter, screen, 138);

    let modal_w = (screen.width() - 80.0).clamp(460.0, 540.0);
    let inner_w = modal_w - 40.0;

    egui::Area::new(egui::Id::new("tessera_worlds_modal"))
        .movable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let resp = egui::Frame::NONE
                .inner_margin(egui::Margin::same(20))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.label(
                        egui::RichText::new("Worlds")
                            .font(ui_theme::font_semibold(19.0))
                            .color(ui_theme::HUESO),
                    );
                    ui.add_space(6.0);
                    let (div_r, _) = ui.allocate_exact_size(vec2(inner_w, 4.0), Sense::hover());
                    ui_theme::paint_incision_divider(ui.painter(), div_r, ui_theme::PATINA);
                    ui.add_space(10.0);

                    // Create World section
                    ui.label(
                        egui::RichText::new("New World")
                            .font(ui_theme::font_semibold(12.0))
                            .color(ui_theme::HUESO_DIM),
                    );
                    ui.add_space(5.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Name")
                                .font(ui_theme::font_regular(12.5))
                                .color(ui_theme::HUESO_DIM),
                        );
                        ui.add_space(6.0);
                        draw_modal_text_input(
                            ui,
                            "world_name_in",
                            &mut ui_state.new_world_name,
                            inner_w - 72.0,
                        );
                    });
                    ui.add_space(5.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Seed")
                                .font(ui_theme::font_regular(12.5))
                                .color(ui_theme::HUESO_DIM),
                        );
                        ui.add_space(10.0);
                        draw_modal_text_input(
                            ui,
                            "world_seed_in",
                            &mut ui_state.new_world_seed,
                            (inner_w - 236.0).max(110.0),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            for &mode in GameMode::ALL.iter().rev() {
                                if ui_theme::pill_tab(
                                    ui,
                                    mode.label(),
                                    ui_state.new_world_game_mode == mode,
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::UiClick);
                                    ui_state.new_world_game_mode = mode;
                                }
                            }
                        });
                    });
                    ui.add_space(8.0);
                    if ui_theme::cta_button(ui, "Create World", vec2(inner_w, 34.0)).clicked() {
                        let seed = ui_state
                            .new_world_seed
                            .trim()
                            .parse::<u64>()
                            .unwrap_or(20261127);
                        actions.push(UiAction::CreateWorld {
                            name: ui_state.new_world_name.clone(),
                            seed,
                            game_mode: ui_state.new_world_game_mode,
                        });
                        ui_state.sub_panel = MenuSubPanel::Home;
                    }

                    ui.add_space(14.0);
                    ui.label(
                        egui::RichText::new("Saved")
                            .font(ui_theme::font_semibold(12.0))
                            .color(ui_theme::HUESO_DIM),
                    );
                    ui.add_space(6.0);

                    egui::ScrollArea::vertical().max_height(210.0).show(ui, |ui| {
                        ui.set_width(inner_w - 8.0);
                        for w in sim.list_available_worlds() {
                            let active = w.id == sim.world_meta.id;
                            let row_w = inner_w - 10.0;
                            let (card_r, _) =
                                ui.allocate_exact_size(vec2(row_w, 50.0), Sense::hover());
                            let fill = if active {
                                ui_theme::lerp_color(ui_theme::PIZARRA_SOFT, ui_theme::PATINA, 0.08)
                            } else {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 8)
                            };
                            let border = if active {
                                ui_theme::with_alpha(ui_theme::PATINA, 165)
                            } else {
                                ui_theme::BORDER_SUBTLE
                            };
                            ui.painter()
                                .rect_filled(card_r, CornerRadius::same(6), fill);
                            ui.painter().rect_stroke(
                                card_r,
                                CornerRadius::same(6),
                                Stroke::new(1.0_f32, border),
                                StrokeKind::Inside,
                            );

                            ui.painter().text(
                                pos2(card_r.min.x + 12.0, card_r.min.y + 17.0),
                                Align2::LEFT_CENTER,
                                &w.name,
                                ui_theme::font_semibold(13.5),
                                ui_theme::HUESO,
                            );
                            ui.painter().text(
                                pos2(card_r.min.x + 12.0, card_r.min.y + 34.0),
                                Align2::LEFT_CENTER,
                                format!("{}  ·  Seed {}", w.game_mode.label(), w.seed),
                                ui_theme::font_mono(10.0),
                                ui_theme::HUESO_DIM,
                            );

                            let right_r = Rect::from_min_max(
                                pos2(card_r.max.x - 148.0, card_r.min.y + 12.0),
                                pos2(card_r.max.x - 10.0, card_r.max.y - 12.0),
                            );
                            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_r), |ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if active {
                                            ui.label(
                                                egui::RichText::new("Active")
                                                    .font(ui_theme::font_semibold(11.5))
                                                    .color(ui_theme::PATINA),
                                            );
                                        } else if ui_theme::action_button(
                                            ui,
                                            "Load",
                                            true,
                                            vec2(64.0, 26.0),
                                        )
                                        .clicked()
                                        {
                                            actions.push(UiAction::UiClick);
                                            actions.push(UiAction::SwitchWorld(w.clone()));
                                            ui_state.sub_panel = MenuSubPanel::Home;
                                        }
                                        let mode_col = if w.game_mode.is_story() {
                                            ui_theme::BRONCE
                                        } else {
                                            ui_theme::PATINA
                                        };
                                        draw_mode_pill(ui, w.game_mode.label(), mode_col);
                                    },
                                );
                            });
                            ui.add_space(5.0);
                        }
                    });

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui_theme::action_button(ui, "Reset World", false, vec2(118.0, 34.0))
                            .clicked()
                        {
                            actions.push(UiAction::ResetWorld);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui_theme::cta_button(ui, "Back", vec2(112.0, 34.0)).clicked() {
                                actions.push(UiAction::UiClick);
                                ui_state.sub_panel = MenuSubPanel::Home;
                            }
                        });
                    });
                });

            let card_bg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::new("worlds_modal_bg"),
            ));
            ui_theme::paint_chamfered_panel(
                &card_bg,
                resp.response.rect,
                6.0,
                ui_theme::with_alpha(ui_theme::BASALTO, 240),
                ui_theme::BORDER_SUBTLE,
                None,
            );
        });
}

fn draw_controls_modal(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    settings: &mut GameSettings,
    actions: &mut Vec<UiAction>,
) {
    let screen = ctx.screen_rect();
    let bg_painter = ctx.layer_painter(egui::LayerId::background());
    ui_theme::paint_radial_vignette(&bg_painter, screen, 138);

    let modal_w = (screen.width() - 80.0).clamp(460.0, 540.0);
    let inner_w = modal_w - 40.0;
    let body_h = (screen.height() - 220.0).clamp(260.0, 420.0);

    egui::Area::new(egui::Id::new("tessera_controls_modal"))
        .movable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let resp = egui::Frame::NONE
                .inner_margin(egui::Margin::same(20))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.label(
                        egui::RichText::new("Controls")
                            .font(ui_theme::font_semibold(19.0))
                            .color(ui_theme::HUESO),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("Click a key to rebind (Esc cancels).")
                            .font(ui_theme::font_regular(12.0))
                            .color(ui_theme::HUESO_DIM),
                    );
                    ui.add_space(8.0);
                    let (div_r, _) = ui.allocate_exact_size(vec2(inner_w, 4.0), Sense::hover());
                    ui_theme::paint_incision_divider(ui.painter(), div_r, ui_theme::PATINA);
                    ui.add_space(8.0);

                    egui::ScrollArea::vertical().max_height(body_h).show(ui, |ui| {
                        ui.set_width(inner_w - 8.0);
                        for &action in ControlAction::ALL {
                            let listening = ui_state.listening_rebind == Some(action);
                            let key_label = if listening {
                                "Press key...".to_string()
                            } else {
                                pretty_key_name(action.get_key_name(&settings.keybindings))
                            };
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(action.label())
                                        .font(ui_theme::font_regular(13.5))
                                        .color(ui_theme::HUESO),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui_theme::action_button(
                                            ui,
                                            &key_label,
                                            listening,
                                            vec2(114.0, 26.0),
                                        )
                                        .clicked()
                                        {
                                            actions.push(UiAction::UiClick);
                                            ui_state.listening_rebind = Some(action);
                                        }
                                    },
                                );
                            });
                            ui.add_space(4.0);
                        }

                        ui.add_space(8.0);
                        let (s_div, _) =
                            ui.allocate_exact_size(vec2(inner_w - 8.0, 4.0), Sense::hover());
                        ui_theme::paint_incision_divider(ui.painter(), s_div, ui_theme::PATINA);
                        ui.add_space(8.0);

                        for (desc, keys) in [
                            ("Fly (Freeplay)", "Double Space / F"),
                            ("Inventory", "E / I"),
                            ("Hotbar", "1–9 / Wheel"),
                            ("Chat & Commands", "T / /"),
                            ("Swim Up / Dive", "Space / L-Shift"),
                            ("Pause / Close", "ESC"),
                            ("Screenshot", "F2"),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(desc)
                                        .font(ui_theme::font_regular(13.0))
                                        .color(ui_theme::HUESO_DIM),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        draw_keycap_pill(ui, keys);
                                    },
                                );
                            });
                            ui.add_space(4.0);
                        }
                    });

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui_theme::action_button(ui, "Reset", false, vec2(96.0, 34.0)).clicked() {
                            settings.keybindings = KeyBindings::default();
                            ui_state.listening_rebind = None;
                            actions.push(UiAction::UiClick);
                            actions.push(UiAction::SettingsChanged);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui_theme::cta_button(ui, "Done", vec2(112.0, 34.0)).clicked() {
                                actions.push(UiAction::UiClick);
                                ui_state.listening_rebind = None;
                                ui_state.sub_panel = MenuSubPanel::Home;
                            }
                        });
                    });
                });

            let card_bg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::new("controls_modal_bg"),
            ));
            ui_theme::paint_chamfered_panel(
                &card_bg,
                resp.response.rect,
                6.0,
                ui_theme::with_alpha(ui_theme::BASALTO, 240),
                ui_theme::BORDER_SUBTLE,
                None,
            );
        });
}

// ============================================================================
// MINIMALIST GAMEPLAY HUD, 3D-ICON HOTBAR & STORY SURVIVAL BARS
// ============================================================================

fn draw_gameplay_hud(
    ctx: &egui::Context,
    sim: &TesseraSim,
    inventory: &InventoryState,
    icon_cache: &mut BlockIconCache,
    chat_open: bool,
    inventory_open: bool,
    hotbar_label_timer: f32,
) {
    let player = sim.player();
    let screen = ctx.screen_rect();
    let center = screen.center();
    let is_story = sim.game_mode().is_story();
    let fg_painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("hud_foreground"),
    ));

    // 1. Delicate Hairline Crosshair + Story Progressive Mining Arc
    if player.camera_mode == devand_physics::CameraMode::FirstPerson
        && !chat_open
        && !inventory_open
    {
        let halo = Stroke::new(3.0_f32, Color32::from_rgba_unmultiplied(10, 14, 16, 128));
        let line = Stroke::new(1.5_f32, ui_theme::with_alpha(ui_theme::HUESO, 232));
        let gap = 3.0;
        let len = 7.5;
        for s in [halo, line] {
            fg_painter.line_segment(
                [pos2(center.x - len, center.y), pos2(center.x - gap, center.y)],
                s,
            );
            fg_painter.line_segment(
                [pos2(center.x + gap, center.y), pos2(center.x + len, center.y)],
                s,
            );
            fg_painter.line_segment(
                [pos2(center.x, center.y - len), pos2(center.x, center.y - gap)],
                s,
            );
            fg_painter.line_segment(
                [pos2(center.x, center.y + gap), pos2(center.x, center.y + len)],
                s,
            );
        }
        if sim.aimed_hit.is_some() {
            fg_painter.circle_filled(center, 2.2, Color32::from_rgba_unmultiplied(10, 14, 16, 160));
            fg_painter.circle_filled(center, 1.3, ui_theme::PATINA);
        }

        // Minimalist circular mining progress arc around center crosshair (Story + Freeplay)
        let progress = sim.mining_progress().clamp(0.0, 1.0);
        if progress > 0.02 {
            let radius = 13.5_f32;
            fg_painter.circle_stroke(
                center,
                radius,
                Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(10, 14, 16, 130)),
            );
            let steps = ((progress * 28.0).ceil() as usize).max(2);
            let mut pts = Vec::with_capacity(steps + 1);
            let start_ang = -std::f32::consts::FRAC_PI_2;
            let sweep = progress * std::f32::consts::TAU;
            for s in 0..=steps {
                let a = start_ang + sweep * (s as f32 / steps as f32);
                pts.push(pos2(center.x + a.cos() * radius, center.y + a.sin() * radius));
            }
            fg_painter.add(Shape::line(pts, Stroke::new(2.0_f32, ui_theme::PATINA)));
        }
    }

    // Hide hotbar & survival bars while Inventory modal renders its own synced 9-slot dock
    if inventory_open {
        return;
    }

    let slot_sz = 46.0_f32;
    let slot_gap = 5.0_f32;
    let pad_x = 8.0_f32;
    let pad_y = 7.0_f32;
    let tray_w =
        HOTBAR_SIZE as f32 * slot_sz + (HOTBAR_SIZE - 1) as f32 * slot_gap + pad_x * 2.0;
    let tray_h = slot_sz + pad_y * 2.0;
    let tray_bottom = screen.max.y - 14.0;
    let tray_top = tray_bottom - tray_h;
    let tray_left = (screen.center().x - tray_w * 0.5).round();
    let tray_right = tray_left + tray_w;

    // 2. Story Mode Survival Bars (Health on left, Air Bubbles on right when < 9.95; hidden in Freeplay!)
    if is_story {
        let bar_y = tray_top - 15.0;
        draw_story_health_hearts(&fg_painter, pos2(tray_left + 4.0, bar_y), sim.player_health());
        let air = sim.player_air();
        if air < 9.95 {
            draw_story_air_bubbles(&fg_painter, pos2(tray_right - 4.0, bar_y), air);
        }
    }

    // 3. Auto-Fading Active Hotbar Item Name (fades cleanly to 0 after 2.0 s)
    let active_slot = sim.selected_slot.min(HOTBAR_SIZE - 1);
    let selected_block = inventory.selected_block(active_slot);
    if hotbar_label_timer > 0.01 {
        let fade = (hotbar_label_timer / 0.5).clamp(0.0, 1.0);
        let text_a = (242.0 * fade).round().clamp(0.0, 255.0) as u8;
        let shadow_a = (195.0 * fade).round().clamp(0.0, 255.0) as u8;
        let label_y = if is_story {
            tray_top - 32.0
        } else {
            tray_top - 10.0
        };
        let item_label = selected_block.def().display_name;
        let name_pos = pos2(screen.center().x, label_y);
        let name_font = ui_theme::font_semibold(13.0);
        fg_painter.text(
            name_pos + vec2(1.0, 1.2),
            Align2::CENTER_BOTTOM,
            item_label,
            name_font.clone(),
            Color32::from_rgba_unmultiplied(8, 12, 14, shadow_a),
        );
        fg_painter.text(
            name_pos,
            Align2::CENTER_BOTTOM,
            item_label,
            name_font,
            ui_theme::with_alpha(ui_theme::HUESO, text_a),
        );
    }

    // 4. Clean Minimalist 9-Slot Smoked-Obsidian Hotbar (46×46 slots, 5 px radius, 1.5 px Hueso active)
    egui::Area::new(egui::Id::new("hotbar"))
        .movable(false)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -14.0))
        .show(ctx, |ui| {
            let (tray_rect, _) = ui.allocate_exact_size(vec2(tray_w, tray_h), Sense::hover());
            ui_theme::paint_chamfered_panel(
                ui.painter(),
                tray_rect,
                6.0,
                ui_theme::with_alpha(ui_theme::BASALTO, 212),
                ui_theme::BORDER_SUBTLE,
                None,
            );

            let slot_radius = CornerRadius::same(5);
            for (i, &block) in inventory.hotbar.iter().enumerate() {
                let active = i == active_slot;
                let sx = tray_rect.min.x + pad_x + i as f32 * (slot_sz + slot_gap);
                let sy = tray_rect.min.y + pad_y;
                let rect = Rect::from_min_size(pos2(sx, sy), vec2(slot_sz, slot_sz));

                let fill = if active {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 22)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 8)
                };
                let stroke = if active {
                    Stroke::new(1.5_f32, ui_theme::HUESO)
                } else {
                    Stroke::new(1.0_f32, ui_theme::BORDER_SUBTLE)
                };
                ui.painter().rect_filled(rect, slot_radius, fill);
                ui.painter()
                    .rect_stroke(rect, slot_radius, stroke, StrokeKind::Inside);

                let count = sim.block_count(block);
                let icon_tint = if is_story && count == 0 {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 86)
                } else {
                    Color32::WHITE
                };
                let icon_rect = rect.shrink(4.5);
                icon_cache.paint_icon(ui, icon_rect, block, icon_tint);

                // Quiet tiny top-left slot digit
                let num_pos = rect.left_top() + vec2(4.5, 3.0);
                ui.painter().text(
                    num_pos,
                    Align2::LEFT_TOP,
                    format!("{}", i + 1),
                    ui_theme::font_mono(8.5),
                    if active {
                        ui_theme::with_alpha(ui_theme::HUESO, 205)
                    } else {
                        ui_theme::with_alpha(ui_theme::HUESO_DIM, 115)
                    },
                );

                // Crisp bottom-right stack count strictly in Story mode when count > 0
                if is_story && count > 0 {
                    let count_str = count.to_string();
                    let count_pos = rect.right_bottom() + vec2(-4.0, -2.5);
                    ui.painter().text(
                        count_pos + vec2(0.8, 0.8),
                        Align2::RIGHT_BOTTOM,
                        &count_str,
                        ui_theme::font_mono(10.0),
                        Color32::from_rgba_unmultiplied(8, 12, 14, 210),
                    );
                    ui.painter().text(
                        count_pos,
                        Align2::RIGHT_BOTTOM,
                        count_str,
                        ui_theme::font_mono(10.0),
                        ui_theme::HUESO,
                    );
                }
            }
        });
}

/// Paints 10 crisp vector hearts (`2.0 HP` each, supporting full/half/empty) using pure painter
/// geometry — zero Unicode heart glyphs, zero tofu risk.
fn draw_story_health_hearts(painter: &egui::Painter, left_center: Pos2, health: f32) {
    let hp = health.clamp(0.0, 20.0);
    let step = 14.0_f32;
    let empty_fill = Color32::from_rgba_unmultiplied(10, 14, 16, 170);
    let empty_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(241, 233, 214, 52));
    let full_fill = Color32::from_rgb(224, 92, 86);
    let glint = Color32::from_rgba_unmultiplied(255, 224, 218, 130);

    for i in 0..10 {
        let c = pos2(left_center.x + 5.5 + i as f32 * step, left_center.y);
        let fill_amt = (hp - i as f32 * 2.0).clamp(0.0, 2.0);
        paint_vector_heart(painter, c, 5.2, empty_fill, Some(empty_stroke));
        if fill_amt >= 1.5 {
            paint_vector_heart(painter, c, 4.4, full_fill, None);
            painter.circle_filled(pos2(c.x - 1.8, c.y - 1.6), 1.0, glint);
        } else if fill_amt >= 0.5 {
            let clip = Rect::from_min_max(pos2(c.x - 7.0, c.y - 7.0), pos2(c.x, c.y + 7.0));
            let clipped = painter.with_clip_rect(clip);
            paint_vector_heart(&clipped, c, 4.4, full_fill, None);
            clipped.circle_filled(pos2(c.x - 1.8, c.y - 1.6), 1.0, glint);
        }
    }
}

fn paint_vector_heart(
    painter: &egui::Painter,
    c: Pos2,
    r: f32,
    fill: Color32,
    outline: Option<Stroke>,
) {
    let lobe_r = r * 0.54;
    let left_lobe = pos2(c.x - r * 0.44, c.y - r * 0.24);
    let right_lobe = pos2(c.x + r * 0.44, c.y - r * 0.24);
    let tri = vec![
        pos2(c.x - r * 0.94, c.y - r * 0.04),
        pos2(c.x + r * 0.94, c.y - r * 0.04),
        pos2(c.x, c.y + r * 0.98),
    ];
    painter.circle_filled(left_lobe, lobe_r, fill);
    painter.circle_filled(right_lobe, lobe_r, fill);
    painter.add(Shape::convex_polygon(tri, fill, Stroke::NONE));

    if let Some(stroke) = outline {
        let contour = vec![
            pos2(c.x, c.y - r * 0.30),
            pos2(c.x - r * 0.44, c.y - r * 0.78),
            pos2(c.x - r * 0.96, c.y - r * 0.30),
            pos2(c.x - r * 0.88, c.y + r * 0.14),
            pos2(c.x, c.y + r * 0.98),
            pos2(c.x + r * 0.88, c.y + r * 0.14),
            pos2(c.x + r * 0.96, c.y - r * 0.30),
            pos2(c.x + r * 0.44, c.y - r * 0.78),
        ];
        painter.add(Shape::closed_line(contour, stroke));
    }
}

/// Paints 10 crisp sky-cyan air bubbles right-aligned above the hotbar whenever underwater air drains.
fn draw_story_air_bubbles(painter: &egui::Painter, right_center: Pos2, air: f32) {
    let a = air.clamp(0.0, 10.0);
    let step = 12.5_f32;
    let fill_col = Color32::from_rgba_unmultiplied(108, 206, 240, 205);
    let rim_col = Color32::from_rgb(198, 242, 255);
    let empty_fill = Color32::from_rgba_unmultiplied(10, 14, 16, 130);
    let empty_rim = Color32::from_rgba_unmultiplied(165, 217, 232, 65);
    let glint = Color32::from_rgba_unmultiplied(255, 255, 255, 195);

    for i in 0..10 {
        let c = pos2(right_center.x - 5.0 - i as f32 * step, right_center.y);
        let filled = a > (i as f32 + 0.35);
        if filled {
            painter.circle_filled(c, 4.3, fill_col);
            painter.circle_stroke(c, 4.3, Stroke::new(1.0_f32, rim_col));
            painter.circle_filled(pos2(c.x - 1.3, c.y - 1.4), 1.1, glint);
        } else {
            painter.circle_filled(c, 4.0, empty_fill);
            painter.circle_stroke(c, 4.0, Stroke::new(0.9_f32, empty_rim));
        }
    }
}

// ============================================================================
// F3 TELEMETRY OVERLAY
// ============================================================================

fn draw_voxium_debug_hud(
    ctx: &egui::Context,
    settings: &mut GameSettings,
    sim: &TesseraSim,
    metrics: &FrameMetrics,
    elapsed_secs: f32,
    actions: &mut Vec<UiAction>,
) {
    let player = sim.player();
    let block_pos = player.pos.floor().as_ivec3();
    let chunk_pos = glam::IVec3::new(
        block_pos.x.div_euclid(devand_voxel::CHUNK_SIZE as i32),
        block_pos.y.div_euclid(devand_voxel::CHUNK_SIZE as i32),
        block_pos.z.div_euclid(devand_voxel::CHUNK_SIZE as i32),
    );
    let fps_color = if metrics.fps >= 120.0 {
        ui_theme::PATINA
    } else if metrics.fps >= 60.0 {
        ui_theme::BRONCE
    } else {
        ui_theme::BRASA
    };

    // LEFT COLUMN: Performance, 120-Frame Sparkline, Renderer & Spatial Telemetry
    egui::Area::new(egui::Id::new("f3_left_diagnostics"))
        .movable(false)
        .constrain(true)
        .anchor(Align2::LEFT_TOP, vec2(14.0, 14.0))
        .show(ctx, |ui| {
            let left_resp = egui::Frame::NONE
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(378.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{GAME_NAME} {ENGINE_VERSION}  ·  {ENGINE_NAME}"
                            ))
                            .font(ui_theme::font_semibold(12.5))
                            .color(ui_theme::HUESO),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            draw_keycap_pill(ui, "F3");
                        });
                    });

                    ui.add_space(4.0);
                    ui_theme::section_label(ui, "PERFORMANCE", None);
                    ui.add_space(3.0);

                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{:.0} FPS", metrics.fps))
                                .font(ui_theme::font_mono(22.0))
                                .color(fps_color),
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "1% Low: {:>5.0} FPS  ·  Avg: {:.2} ms",
                                    metrics.fps_1_percent_low, metrics.frame_ms
                                ))
                                .font(ui_theme::font_mono(11.0))
                                .color(ui_theme::HUESO),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "Min: {:.2} ms  ·  Peak: {:.2} ms  ·  Sim: {:.2} ms",
                                    metrics.min_frame_ms, metrics.peak_frame_ms, metrics.sim_ms
                                ))
                                .font(ui_theme::font_mono(11.0))
                                .color(ui_theme::HUESO_DIM),
                            );
                        });
                    });

                    // Live 120-frame Frametime Sparkline
                    ui.add_space(5.0);
                    let (graph_rect, _) =
                        ui.allocate_exact_size(vec2(374.0, 48.0), Sense::hover());
                    let painter = ui.painter();
                    painter.rect_filled(
                        graph_rect,
                        CornerRadius::same(4),
                        ui_theme::BASALTO_DEEP,
                    );
                    let max_ms = metrics.peak_frame_ms.clamp(16.7, 50.0);
                    for (ref_ms, label, col) in [
                        (16.67_f32, "60", ui_theme::with_alpha(ui_theme::BRONCE, 110)),
                        (6.94_f32, "144", ui_theme::with_alpha(ui_theme::PATINA, 115)),
                    ] {
                        let y = graph_rect.max.y
                            - (ref_ms / max_ms).clamp(0.0, 1.0) * graph_rect.height();
                        painter.line_segment(
                            [pos2(graph_rect.min.x + 1.0, y), pos2(graph_rect.max.x - 1.0, y)],
                            Stroke::new(1.0_f32, col),
                        );
                        painter.text(
                            pos2(graph_rect.max.x - 4.0, (y - 1.0).max(graph_rect.min.y + 9.0)),
                            Align2::RIGHT_BOTTOM,
                            label,
                            ui_theme::font_mono(8.5),
                            col,
                        );
                    }
                    let hist = metrics.frame_history();
                    if !hist.is_empty() {
                        let bar_w = graph_rect.width() / 120.0;
                        let start_idx = 120usize.saturating_sub(hist.len());
                        for (i, &ms) in hist.iter().enumerate() {
                            let h = (ms / max_ms).clamp(0.04, 1.0) * (graph_rect.height() - 3.0);
                            let x = graph_rect.min.x + ((start_idx + i) as f32) * bar_w;
                            let bar_col = if ms <= 8.4 {
                                ui_theme::PATINA
                            } else if ms <= 16.7 {
                                ui_theme::BRONCE
                            } else {
                                ui_theme::BRASA
                            };
                            painter.rect_filled(
                                Rect::from_min_max(
                                    pos2(x, graph_rect.max.y - h - 1.0),
                                    pos2((x + bar_w - 0.5).max(x + 1.0), graph_rect.max.y - 1.0),
                                ),
                                0.0,
                                bar_col,
                            );
                        }
                    }
                    painter.rect_stroke(
                        graph_rect,
                        CornerRadius::same(4),
                        Stroke::new(1.0_f32, ui_theme::BORDER_SUBTLE),
                        StrokeKind::Inside,
                    );

                    ui.add_space(6.0);
                    ui_theme::section_label(ui, "RENDERER & PIPELINE", None);
                    ui.add_space(2.0);
                    for line in [
                        format!("GPU: {} (Vulkan {})", metrics.gpu_name, metrics.vulkan_version),
                        format!(
                            "Display: {}x{}  ·  {}",
                            metrics.swapchain_extent[0],
                            metrics.swapchain_extent[1],
                            metrics.present_mode
                        ),
                        "Pipeline: HDR 16F · 4x MSAA · PBR · Bloom · AgX".to_string(),
                        format!(
                            "Chunks: {} vis / {} loaded  ·  Draws: {}",
                            metrics.visible_chunks, metrics.loaded_chunks, metrics.draw_calls
                        ),
                        format!(
                            "Triangles: {:>8}  ·  Lights: {}",
                            metrics.rendered_triangles, metrics.active_lights
                        ),
                        format!(
                            "GPU: {:>5.2} ms  ·  CPU: {:>5.2} ms  ·  Sim: {:>4.2} ms",
                            metrics.gpu_ms, metrics.render_cpu_ms, metrics.sim_ms
                        ),
                    ] {
                        ui.label(
                            egui::RichText::new(line)
                                .font(ui_theme::font_mono(11.0))
                                .color(ui_theme::HUESO_DIM),
                        );
                    }

                    ui.add_space(6.0);
                    ui_theme::section_label(ui, "WORLD & PLAYER", None);
                    ui.add_space(2.0);
                    let cloud_zone = cloud_layer_at_pos(
                        player.pos + glam::Vec3::Y * player.eye_height,
                        elapsed_secs,
                    )
                    .map(|l| format!("INSIDE {}", l.name))
                    .unwrap_or_else(|| "Clear Sky".to_string());
                    let state_str = format!(
                        "{} · {} · {} · {}{}",
                        sim.game_mode().label(),
                        if player.flying {
                            "Flying"
                        } else if player.eyes_underwater {
                            "Underwater"
                        } else if player.in_water {
                            "Swimming"
                        } else if player.on_ground {
                            "Grounded"
                        } else {
                            "Airborne"
                        },
                        if player.sneaking {
                            "Sneak"
                        } else if player.sprinting {
                            "Sprint"
                        } else {
                            "Walk"
                        },
                        player.camera_mode.label(),
                        if player.in_water {
                            format!(" (Subm {:.0}%)", player.water_submersion * 100.0)
                        } else {
                            String::new()
                        }
                    );
                    let fluid_str = if player.in_water || player.water_submersion > 0.03 {
                        format!(
                            "Fluid: {} active  ·  Submerged {:.0}%",
                            sim.active_fluid_cells(),
                            player.water_submersion * 100.0
                        )
                    } else {
                        format!("Fluid: {} active", sim.active_fluid_cells())
                    };
                    let target_str = if let Some(hit) = sim.aimed_hit {
                        let mat = hit.block_id.material().label();
                        let hard = match sim.aimed_hardness_secs() {
                            Some(secs) => format!("{secs:.2}s"),
                            None => "Unbreakable".to_string(),
                        };
                        format!(
                            "Target: {} [{mat} · {hard}] ({},{},{})",
                            hit.block_id.def().display_name,
                            hit.block_pos.x,
                            hit.block_pos.y,
                            hit.block_pos.z
                        )
                    } else {
                        "Target: None".to_string()
                    };
                    for line in [
                        format!(
                            "World: {} (Seed {} · Y {WORLD_MIN_Y}..={WORLD_MAX_Y})",
                            sim.world_meta.name, sim.world_meta.seed
                        ),
                        format!(
                            "Atmosphere: {cloud_zone}  ·  Sky: {:.0}%",
                            sim.player_sky_light() * 100.0
                        ),
                        format!(
                            "XYZ:   {:>7.2} / {:>6.2} / {:>7.2}",
                            player.pos.x, player.pos.y, player.pos.z
                        ),
                        format!(
                            "Block: {:>4}, {:>3}, {:>4}  ·  Chunk: {}, {}, {}",
                            block_pos.x,
                            block_pos.y,
                            block_pos.z,
                            chunk_pos.x,
                            chunk_pos.y,
                            chunk_pos.z
                        ),
                        format!(
                            "Facing: {}  (Yaw {:>5.1}°  Pitch {:>5.1}°)",
                            player.cardinal_facing(),
                            player.yaw.to_degrees(),
                            player.pitch.to_degrees()
                        ),
                        format!(
                            "Speed: {:>5.2} m/s  ·  Vel Y: {:>5.2} m/s",
                            player.horiz_speed, player.vel.y
                        ),
                        format!("State: {state_str}"),
                        fluid_str,
                        target_str,
                    ] {
                        ui.label(
                            egui::RichText::new(line)
                                .font(ui_theme::font_mono(11.0))
                                .color(ui_theme::HUESO),
                        );
                    }
                });

            let bg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::new("f3_left_bg"),
            ));
            ui_theme::paint_chamfered_panel(
                &bg,
                left_resp.response.rect,
                6.0,
                ui_theme::with_alpha(ui_theme::BASALTO, 224),
                ui_theme::BORDER_SUBTLE,
                None,
            );
        });

    // RIGHT COLUMN: Live Atmosphere, Quality & FPS Tuning
    egui::Area::new(egui::Id::new("f3_right_tuning"))
        .movable(false)
        .constrain(true)
        .anchor(Align2::RIGHT_TOP, vec2(-14.0, 14.0))
        .show(ctx, |ui| {
            let right_resp = egui::Frame::NONE
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(280.0);
                    ui_theme::section_label(
                        ui,
                        "QUALITY",
                        Some(settings.quality_preset.label()),
                    );
                    ui.add_space(5.0);

                    let mut changed = false;
                    let mut custom_tweaked = false;

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        for &preset in QualityPreset::SELECTABLE {
                            let active = settings.quality_preset == preset;
                            let short = match preset {
                                QualityPreset::Low => "Low",
                                QualityPreset::Medium => "Med",
                                QualityPreset::High => "High",
                                QualityPreset::Ultra => "Ultra",
                                QualityPreset::Custom => "Custom",
                            };
                            if draw_mini_choice(ui, short, active).clicked() {
                                settings.apply_quality_preset(preset);
                                actions.push(UiAction::UiClick);
                                changed = true;
                            }
                        }
                    });

                    ui.add_space(6.0);
                    ui_theme::section_label(ui, "ATMOSPHERE & POST", None);
                    ui.add_space(2.0);
                    changed |= ui_theme::slider_row(
                        ui,
                        "Sun Elevation",
                        &mut settings.sun_elevation,
                        -12.0..=82.0,
                        "°",
                        0,
                    )
                    .changed();
                    changed |= ui_theme::slider_row(
                        ui,
                        "Sun Azimuth",
                        &mut settings.sun_azimuth,
                        0.0..=360.0,
                        "°",
                        0,
                    )
                    .changed();
                    if ui_theme::slider_row(
                        ui,
                        "God Rays",
                        &mut settings.god_rays_strength,
                        0.0..=1.5,
                        "",
                        2,
                    )
                    .changed()
                    {
                        custom_tweaked = true;
                    }
                    if ui_theme::slider_row(
                        ui,
                        "Cloud Shadow",
                        &mut settings.cloud_shadow_strength,
                        0.0..=1.0,
                        "",
                        2,
                    )
                    .changed()
                    {
                        custom_tweaked = true;
                    }
                    if ui_theme::toggle_switch(ui, "HDR Bloom", &mut settings.bloom_enabled)
                        .changed()
                    {
                        custom_tweaked = true;
                    }
                    if settings.bloom_enabled
                        && ui_theme::slider_row(
                            ui,
                            "Bloom Strength",
                            &mut settings.bloom_strength,
                            0.0..=1.2,
                            "",
                            2,
                        )
                        .changed()
                    {
                        custom_tweaked = true;
                    }
                    changed |= ui_theme::toggle_switch(
                        ui,
                        "Day / Night Cycle",
                        &mut settings.day_cycle_enabled,
                    )
                    .changed();

                    ui.add_space(6.0);
                    ui_theme::section_label(ui, "DISPLAY & FPS", None);
                    ui.add_space(2.0);
                    changed |= ui_theme::slider_row(
                        ui,
                        "FOV",
                        &mut settings.fov_degrees,
                        60.0..=110.0,
                        "°",
                        0,
                    )
                    .changed();
                    let mut rd = settings.render_distance as f32;
                    if ui_theme::slider_row(ui, "Radius", &mut rd, 4.0..=20.0, " ch", 0).changed() {
                        settings.render_distance = rd.round() as u32;
                        custom_tweaked = true;
                    }
                    changed |= ui_theme::toggle_switch(ui, "VSync", &mut settings.vsync).changed();
                    ui.add_space(4.0);
                    let max_on = settings.fps_limit == FpsLimit::Unlimited && !settings.vsync;
                    if ui_theme::action_button(
                        ui,
                        if max_on { "Max FPS: ON" } else { "Unlock Max FPS" },
                        max_on,
                        vec2(280.0, 28.0),
                    )
                    .clicked()
                    {
                        settings.vsync = false;
                        settings.fps_limit = FpsLimit::Unlimited;
                        changed = true;
                    }

                    if custom_tweaked {
                        settings.quality_preset = QualityPreset::Custom;
                        changed = true;
                    }
                    if changed {
                        actions.push(UiAction::SettingsChanged);
                    }
                });

            let bg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::new("f3_right_bg"),
            ));
            ui_theme::paint_chamfered_panel(
                &bg,
                right_resp.response.rect,
                6.0,
                ui_theme::with_alpha(ui_theme::BASALTO, 224),
                ui_theme::BORDER_SUBTLE,
                None,
            );
        });
}

// ============================================================================
// MINIMALIST ROUNDED HELPERS (ZERO SCI-FI CHAMFERS)
// ============================================================================

fn draw_keycap_pill(ui: &mut egui::Ui, label: &str) {
    let font = ui_theme::font_mono(10.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), ui_theme::HUESO_DIM);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 14.0, 22.0), Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(5),
        Color32::from_rgba_unmultiplied(255, 255, 255, 10),
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, ui_theme::BORDER_SUBTLE),
        StrokeKind::Inside,
    );
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, ui_theme::HUESO);
}

fn draw_mode_pill(ui: &mut egui::Ui, label: &str, accent: Color32) {
    let font = ui_theme::font_mono(10.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), accent);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 14.0, 20.0), Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(5),
        ui_theme::with_alpha(accent, 24),
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, ui_theme::with_alpha(accent, 115)),
        StrokeKind::Inside,
    );
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, accent);
}

fn draw_mini_choice(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let font = if active {
        ui_theme::font_semibold(11.5)
    } else {
        ui_theme::font_regular(11.5)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), ui_theme::font_semibold(11.5), ui_theme::HUESO);
    let (rect, resp) =
        ui.allocate_exact_size(vec2((galley.size().x + 14.0).max(40.0), 25.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(5);
        let (fill, border, text_col) = if active {
            (
                ui_theme::with_alpha(ui_theme::PATINA, 38),
                ui_theme::with_alpha(ui_theme::PATINA, 155),
                ui_theme::HUESO,
            )
        } else if resp.hovered() {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                ui_theme::HUESO,
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 9),
                ui_theme::BORDER_SUBTLE,
                ui_theme::HUESO_DIM,
            )
        };
        ui.painter().rect_filled(rect, radius, fill);
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, label, font, text_col);
    }
    resp
}

fn draw_modal_text_input(ui: &mut egui::Ui, id_salt: &str, text: &mut String, width: f32) {
    egui::Frame::NONE
        .fill(ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 215))
        .stroke(Stroke::new(1.0_f32, ui_theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .id_salt(id_salt)
                    .desired_width(width)
                    .font(ui_theme::font_mono(12.0))
                    .text_color(ui_theme::HUESO)
                    .frame(false),
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use devand_core::world_meta::WorldMeta;

    fn run_ui_frame_with_mode(
        screen: ScreenState,
        sub_panel: MenuSubPanel,
        show_debug_hud: bool,
        chat_open: bool,
        inventory_open: bool,
        mode: GameMode,
    ) -> egui::FullOutput {
        let tmp = std::env::temp_dir().join(format!(
            "tessera_ui_test_{:?}_{:?}_{:?}",
            screen, sub_panel, mode
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut meta = WorldMeta::default();
        meta.game_mode = mode;
        let sim = TesseraSim::new(tmp.clone(), meta, 2);
        let mut settings = GameSettings::default();
        let mut ui_state = ClientUiState::new(true, false, show_debug_hud);
        ui_state.screen = screen;
        ui_state.sub_panel = sub_panel;
        let mut chat = ChatState::default();
        chat.open = chat_open;
        let mut inventory = InventoryState::default();
        inventory.open = inventory_open;
        inventory.is_story_mode = mode.is_story();
        inventory.survival_counts = sim.all_survival_counts();
        let mut skin_studio = SkinStudioState::new(&settings.player_skin);
        let mut icon_cache = BlockIconCache::new();
        let brand = BrandTextures::default();
        let metrics = FrameMetrics::default();

        let ctx = egui::Context::default();
        ui_theme::install_tessera_theme(&ctx);
        let mut raw_input = egui::RawInput::default();
        raw_input.screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0)));
        let output = ctx.run(raw_input, |ctx| {
            let _ = draw_client_ui(
                ctx,
                &mut ui_state,
                &mut chat,
                &mut inventory,
                &mut skin_studio,
                &mut icon_cache,
                &brand,
                &mut settings,
                &sim,
                &metrics,
                1.5,
            );
        });
        let _ = std::fs::remove_dir_all(&tmp);
        output
    }

    #[test]
    fn main_menu_and_intro_never_allow_gameplay_overlays() {
        assert!(!allows_gameplay_overlays(ScreenState::MainMenu));
        assert!(!allows_gameplay_overlays(ScreenState::DevandIntro));
        assert!(!allows_gameplay_overlays(ScreenState::Paused));
        assert!(allows_gameplay_overlays(ScreenState::Playing));

        for screen in [ScreenState::MainMenu, ScreenState::DevandIntro] {
            let ctx_check = run_ui_frame_with_mode(
                screen,
                MenuSubPanel::Home,
                true,
                true,
                true,
                GameMode::Freeplay,
            );
            assert!(
                !ctx_check.shapes.is_empty(),
                "{screen:?} should still render its own screen UI"
            );
            let clean = run_ui_frame_with_mode(
                screen,
                MenuSubPanel::Home,
                false,
                false,
                false,
                GameMode::Freeplay,
            );
            assert_eq!(
                ctx_check.shapes.len(),
                clean.shapes.len(),
                "{screen:?} leaked F3/chat/inventory shapes when flags were true!"
            );
        }

        let playing_plain = run_ui_frame_with_mode(
            ScreenState::Playing,
            MenuSubPanel::Home,
            false,
            false,
            false,
            GameMode::Freeplay,
        );
        let playing_overlays = run_ui_frame_with_mode(
            ScreenState::Playing,
            MenuSubPanel::Home,
            true,
            false,
            true,
            GameMode::Freeplay,
        );
        assert!(
            playing_overlays.shapes.len() > playing_plain.shapes.len(),
            "Playing screen should render F3 and Inventory overlays when toggled on"
        );
    }

    #[test]
    fn skin_studio_is_strictly_main_menu_only_and_absent_from_pause() {
        let mut ui_state = ClientUiState::new(true, false, false);
        ui_state.screen = ScreenState::MainMenu;
        ui_state.sub_panel = MenuSubPanel::SkinStudio;
        assert!(
            ui_state.is_skin_studio_open(),
            "MainMenu + SkinStudio must report is_skin_studio_open() == true"
        );

        ui_state.screen = ScreenState::Paused;
        ui_state.sub_panel = MenuSubPanel::SkinStudio;
        assert!(
            !ui_state.is_skin_studio_open(),
            "Paused + SkinStudio must NEVER open Skin Studio!"
        );

        // Even if sub_panel were somehow SkinStudio while Paused, Pause Menu renders Home card
        let pause_home = run_ui_frame_with_mode(
            ScreenState::Paused,
            MenuSubPanel::Home,
            false,
            false,
            false,
            GameMode::Freeplay,
        );
        let pause_forced = run_ui_frame_with_mode(
            ScreenState::Paused,
            MenuSubPanel::SkinStudio,
            false,
            false,
            false,
            GameMode::Freeplay,
        );
        assert_eq!(
            pause_home.shapes.len(),
            pause_forced.shapes.len(),
            "Pause menu must ignore SkinStudio sub_panel and never render the Skin Creator"
        );

        // Main Menu Skin Studio & Settings render cleanly with zero gameplay leakage
        for panel in [MenuSubPanel::SkinStudio, MenuSubPanel::Settings, MenuSubPanel::Worlds] {
            let dirty = run_ui_frame_with_mode(
                ScreenState::MainMenu,
                panel,
                true,
                true,
                true,
                GameMode::Freeplay,
            );
            let clean = run_ui_frame_with_mode(
                ScreenState::MainMenu,
                panel,
                false,
                false,
                false,
                GameMode::Freeplay,
            );
            assert!(!clean.shapes.is_empty());
            assert_eq!(dirty.shapes.len(), clean.shapes.len());
        }
    }

    #[test]
    fn story_mode_hud_renders_survival_bars_hidden_in_freeplay_and_hotbar_label_fades() {
        let freeplay_hud = run_ui_frame_with_mode(
            ScreenState::Playing,
            MenuSubPanel::Home,
            false,
            false,
            false,
            GameMode::Freeplay,
        );
        let story_hud = run_ui_frame_with_mode(
            ScreenState::Playing,
            MenuSubPanel::Home,
            false,
            false,
            false,
            GameMode::Story,
        );
        assert!(
            story_hud.shapes.len() > freeplay_hud.shapes.len(),
            "Story mode HUD must draw survival hearts & stack counts hidden in Freeplay"
        );

        let mut ui_state = ClientUiState::new(true, true, false);
        assert_eq!(ui_state.hotbar_label_timer, HOTBAR_LABEL_HOLD_SECS);
        ui_state.tick_timers(1.5);
        assert!((ui_state.hotbar_label_timer - 0.5).abs() < 1e-4);
        ui_state.tick_timers(1.0);
        assert_eq!(ui_state.hotbar_label_timer, 0.0);
        ui_state.bump_hotbar_label();
        assert_eq!(ui_state.hotbar_label_timer, HOTBAR_LABEL_HOLD_SECS);
    }

    #[test]
    fn mining_progress_ring_renders_in_both_story_and_freeplay() {
        for mode in [GameMode::Freeplay, GameMode::Story] {
            let tmp = std::env::temp_dir().join(format!("tessera_ui_mining_ring_{:?}", mode));
            let _ = std::fs::remove_dir_all(&tmp);
            let mut meta = WorldMeta::default();
            meta.game_mode = mode;
            let mut sim = TesseraSim::new(tmp.clone(), meta, 2);
            let mut settings = GameSettings::default();
            let mut ui_state = ClientUiState::new(true, true, false);
            let mut chat = ChatState::default();
            let mut inventory = InventoryState::default();
            inventory.is_story_mode = mode.is_story();
            inventory.survival_counts = sim.all_survival_counts();
            let mut skin_studio = SkinStudioState::new(&settings.player_skin);
            let mut icon_cache = BlockIconCache::new();
            let brand = BrandTextures::default();
            let metrics = FrameMetrics::default();

            let run_once = |sim: &TesseraSim,
                            ui_state: &mut ClientUiState,
                            chat: &mut ChatState,
                            inventory: &mut InventoryState,
                            skin_studio: &mut SkinStudioState,
                            icon_cache: &mut BlockIconCache,
                            settings: &mut GameSettings| {
                let ctx = egui::Context::default();
                ui_theme::install_tessera_theme(&ctx);
                let mut raw_input = egui::RawInput::default();
                raw_input.screen_rect =
                    Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0)));
                ctx.run(raw_input, |ctx| {
                    let _ = draw_client_ui(
                        ctx,
                        ui_state,
                        chat,
                        inventory,
                        skin_studio,
                        icon_cache,
                        &brand,
                        settings,
                        sim,
                        &metrics,
                        1.5,
                    );
                })
            };

            let idle_out = run_once(
                &sim,
                &mut ui_state,
                &mut chat,
                &mut inventory,
                &mut skin_studio,
                &mut icon_cache,
                &mut settings,
            );
            sim.set_mining_progress_preview(0.65);
            let mining_out = run_once(
                &sim,
                &mut ui_state,
                &mut chat,
                &mut inventory,
                &mut skin_studio,
                &mut icon_cache,
                &mut settings,
            );
            assert!(
                mining_out.shapes.len() > idle_out.shapes.len(),
                "{mode:?} HUD must render circular mining progress ring when progress > 0.02"
            );
            let _ = std::fs::remove_dir_all(&tmp);
        }
    }
}
