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
use crate::inventory::{
    draw_inventory_overlay, InventoryAction, InventoryState, SlotTarget, HOTBAR_SIZE,
};
use crate::keybind::{pretty_key_name, ControlAction};
use crate::skin_studio::SkinStudioState;
use crate::ui_theme;
use devand_core::config::{
    CloudQuality, FpsLimit, GameSettings, Language, QualityPreset, ShaderQuality, ShadowQuality,
};
use devand_core::time::FrameMetrics;
use devand_core::world_meta::{unix_now, GameMode, WorldMeta};
use devand_core::{ENGINE_VERSION, GAME_NAME};
use devand_render::skin::extract_head_preview_rgba;
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, CornerRadius, CursorIcon, Pos2, Rect, Sense, Shape,
    Stroke, StrokeKind, TextureHandle, TextureOptions,
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use tessera_sim::{ItemStack, TesseraSim};

const MENU_GOLD: Color32 = Color32::from_rgb(245, 200, 102);
const MENU_NAVY: Color32 = Color32::from_rgb(15, 22, 31);
const MENU_NAVY_DEEP: Color32 = Color32::from_rgb(10, 15, 22);
const MENU_CTA_BLUE: Color32 = Color32::from_rgb(76, 134, 186);
const MENU_CTA_BLUE_HI: Color32 = Color32::from_rgb(98, 156, 208);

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
    CreateWorld,
    SkinStudio,
    Settings,
    #[allow(dead_code)]
    Controls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    General,
    #[default]
    Graphics,
    Atmosphere,
    Audio,
    Controls,
}

impl SettingsTab {
    const ALL: &'static [Self] = &[
        Self::General,
        Self::Graphics,
        Self::Atmosphere,
        Self::Audio,
        Self::Controls,
    ];

    fn label_es(self) -> &'static str {
        match self {
            Self::General => "GENERAL",
            Self::Graphics => "GRÁFICOS",
            Self::Atmosphere => "ATMÓSFERA",
            Self::Audio => "SONIDO",
            Self::Controls => "CONTROLES",
        }
    }
}

#[derive(Debug, Clone)]
pub enum UiAction {
    IntroFinished,
    Play,
    Resume,
    #[allow(dead_code)]
    SetGameMode(GameMode),
    SaveWorld,
    ResetWorld,
    DeleteWorld(String),
    SwitchWorld(WorldMeta),
    CreateWorld {
        name: String,
        seed: u64,
        game_mode: GameMode,
    },
    ReturnToMainMenu,
    SettingsChanged,
    DayCycleToggled,
    SunManualChanged,
    SkinConfigChanged,
    SkinLiveRgbaChanged,
    ChatSubmitted(String),
    CloseInventory,
    InventorySetHotbar {
        slot: usize,
        stack: Option<ItemStack>,
    },
    InventorySetBackpack {
        slot: usize,
        stack: Option<ItemStack>,
    },
    InventoryQuickMove(SlotTarget),
    InventoryDropStack(ItemStack),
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
    pub selected_world_id: Option<String>,
    pub home_avatar_yaw: f32,
    pub profile_head_hash: u64,
    pub profile_head_tex: Option<TextureHandle>,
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
            settings_tab: SettingsTab::General,
            listening_rebind: None,
            show_debug_hud,
            hide_hud: false,
            new_world_name: "Valle Dorado".to_string(),
            new_world_seed: "20261127".to_string(),
            new_world_game_mode: GameMode::Story,
            selected_world_id: None,
            home_avatar_yaw: -0.24,
            profile_head_hash: 0,
            profile_head_tex: None,
            hotbar_label_timer: HOTBAR_LABEL_HOLD_SECS,
            toast_message: None,
        }
    }

    /// True ONLY when the Live 3D Turntable Skin Studio is open from the Main Menu.
    #[inline]
    pub fn is_skin_studio_open(&self) -> bool {
        self.screen == ScreenState::MainMenu && self.sub_panel == MenuSubPanel::SkinStudio
    }

    /// True when the Main Menu Home clearing is showing the live draggable 3D Explorer.
    #[inline]
    pub fn is_home_menu_open(&self) -> bool {
        self.screen == ScreenState::MainMenu && self.sub_panel == MenuSubPanel::Home
    }

    fn ensure_profile_head_tex(&mut self, ctx: &egui::Context, skin_rgba: &[u8]) {
        let mut h = DefaultHasher::new();
        skin_rgba.hash(&mut h);
        let digest = h.finish();
        if self.profile_head_tex.is_some() && self.profile_head_hash == digest {
            return;
        }
        let thumb = extract_head_preview_rgba(skin_rgba);
        if thumb.len() == 8 * 8 * 4 {
            let img = ColorImage::from_rgba_unmultiplied([8, 8], &thumb);
            match &mut self.profile_head_tex {
                Some(tex) => tex.set(img, TextureOptions::NEAREST),
                None => {
                    self.profile_head_tex = Some(ctx.load_texture(
                        "tessera_profile_head_badge",
                        img,
                        TextureOptions::NEAREST,
                    ));
                }
            }
            self.profile_head_hash = digest;
        }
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
    _elapsed_secs: f32,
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
                            InventoryAction::SetHotbarSlot { slot, stack } => {
                                actions.push(UiAction::InventorySetHotbar { slot, stack });
                            }
                            InventoryAction::SetBackpackSlot { slot, stack } => {
                                actions.push(UiAction::InventorySetBackpack { slot, stack });
                            }
                            InventoryAction::QuickMove(target) => {
                                actions.push(UiAction::InventoryQuickMove(target));
                            }
                            InventoryAction::DropStack(stack) => {
                                actions.push(UiAction::InventoryDropStack(stack));
                            }
                        }
                    }
                }
                if ui_state.show_debug_hud {
                    draw_voxium_debug_hud(ctx, settings, sim, metrics);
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
// ORIGINAL HYTALE-INSPIRED TESSERA MAIN MENU & SHARED TOP BAR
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
    ui_state.ensure_profile_head_tex(ctx, &skin_studio.canvas_rgba);

    if ui_state.sub_panel != MenuSubPanel::Home {
        draw_main_menu_top_bar(ctx, ui_state, skin_studio, brand, settings, sim, actions);
    }

    match ui_state.sub_panel {
        MenuSubPanel::SkinStudio => {
            dispatch_skin_studio(ctx, ui_state, skin_studio, settings, actions);
            return;
        }
        MenuSubPanel::Settings => {
            draw_settings_modal(ctx, ui_state, settings, true, actions);
            return;
        }
        MenuSubPanel::Controls => {
            ui_state.settings_tab = SettingsTab::Controls;
            ui_state.sub_panel = MenuSubPanel::Settings;
            draw_settings_modal(ctx, ui_state, settings, true, actions);
            return;
        }
        MenuSubPanel::Worlds => {
            draw_worlds_screen(ctx, ui_state, sim, actions);
            return;
        }
        MenuSubPanel::CreateWorld => {
            draw_create_world_screen(ctx, ui_state, sim, actions);
            return;
        }
        MenuSubPanel::Home => {}
    }

    let screen = ctx.screen_rect();
    let bg_painter = ctx.layer_painter(egui::LayerId::background());
    ui_theme::paint_horizontal_scrim(&bg_painter, screen, 286.0, 260.0, 224);

    // Top-right Explorer Profile Pill on Home (click jumps cleanly into Mi Explorador)
    egui::Area::new(egui::Id::new("home_profile_pill"))
        .movable(false)
        .anchor(Align2::RIGHT_TOP, vec2(-22.0, 18.0))
        .show(ctx, |ui| {
            if draw_explorer_profile_pill(ui, ui_state, settings).clicked() {
                actions.push(UiAction::UiClick);
                skin_studio.sync_from_config(&settings.player_skin);
                ui_state.sub_panel = MenuSubPanel::SkinStudio;
            }
        });

    // Left Hero Navigation Column
    egui::Area::new(egui::Id::new("main_menu_editorial"))
        .movable(false)
        .anchor(Align2::LEFT_CENTER, vec2(52.0, -8.0))
        .show(ctx, |ui| {
            let col_w = 278.0;
            ui.set_width(col_w);
            ui.vertical(|ui| {
                if let Some((tex, [tw, th])) = &brand.tessera_imagotipo {
                    let w = 244.0;
                    let h = w * (*th / tw.max(1.0));
                    ui.image(egui::load::SizedTexture::new(tex.id(), vec2(w, h)));
                } else {
                    ui.label(
                        egui::RichText::new(GAME_NAME.to_uppercase())
                            .font(ui_theme::font_semibold(40.0))
                            .color(ui_theme::HUESO),
                    );
                }

                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("MUNDOS VOXEL  ·  v{ENGINE_VERSION}"))
                        .font(ui_theme::font_mono(10.5))
                        .color(ui_theme::BRONCE),
                );

                ui.add_space(16.0);

                // Active world quick pill + mode indicator
                let active_mode = sim.game_mode();
                let mode_label_es = if active_mode.is_story() {
                    "Historia"
                } else {
                    "Modo Libre"
                };
                let (world_chip_r, _) = ui.allocate_exact_size(vec2(col_w, 34.0), Sense::hover());
                ui.painter().rect_filled(
                    world_chip_r,
                    CornerRadius::same(6),
                    Color32::from_rgba_unmultiplied(15, 22, 31, 210),
                );
                ui.painter().rect_stroke(
                    world_chip_r,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 200, 102, 55)),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    pos2(world_chip_r.min.x + 12.0, world_chip_r.center().y),
                    Align2::LEFT_CENTER,
                    &sim.world_meta.name,
                    ui_theme::font_semibold(12.5),
                    ui_theme::HUESO,
                );
                ui.painter().text(
                    pos2(world_chip_r.max.x - 12.0, world_chip_r.center().y),
                    Align2::RIGHT_CENTER,
                    mode_label_es,
                    ui_theme::font_mono(10.0),
                    if active_mode.is_story() {
                        MENU_GOLD
                    } else {
                        ui_theme::PATINA
                    },
                );

                ui.add_space(10.0);

                // Primary Play CTA
                if ui_theme::cta_button(ui, "JUGAR", vec2(col_w, 44.0)).clicked() {
                    actions.push(UiAction::Play);
                }

                ui.add_space(16.0);

                // Honest Hytale-inspired vertical navigation stack (strictly implemented screens!)
                if draw_hero_nav_row(ui, "MUNDOS", Some("Gestionar y crear mundos"), col_w).clicked()
                {
                    actions.push(UiAction::UiClick);
                    ui_state.new_world_game_mode = sim.game_mode();
                    ui_state.selected_world_id = Some(sim.world_meta.id.clone());
                    ui_state.sub_panel = MenuSubPanel::Worlds;
                }
                ui.add_space(4.0);
                if draw_hero_nav_row(
                    ui,
                    "MI EXPLORADOR",
                    Some("Cabello, barba, gafas y skin 64×64"),
                    col_w,
                )
                .clicked()
                {
                    actions.push(UiAction::UiClick);
                    skin_studio.sync_from_config(&settings.player_skin);
                    ui_state.sub_panel = MenuSubPanel::SkinStudio;
                }
                ui.add_space(4.0);
                if draw_hero_nav_row(ui, "AJUSTES", Some("Gráficos, audio y controles"), col_w)
                    .clicked()
                {
                    actions.push(UiAction::UiClick);
                    ui_state.sub_panel = MenuSubPanel::Settings;
                }

                ui.add_space(10.0);
                let (sep_r, _) = ui.allocate_exact_size(vec2(col_w, 2.0), Sense::hover());
                ui.painter().line_segment(
                    [
                        pos2(sep_r.min.x, sep_r.center().y),
                        pos2(sep_r.min.x + col_w * 0.72, sep_r.center().y),
                    ],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 200, 102, 40)),
                );
                ui.add_space(8.0);

                if ui_theme::nav_item(ui, "SALIR", None, false, true, col_w).clicked() {
                    actions.push(UiAction::Quit);
                }
            });
        });

    // Subtle bottom-right interactive explorer whisper + clean version stamp
    bg_painter.text(
        pos2(screen.max.x - 24.0, screen.max.y - 20.0),
        Align2::RIGHT_BOTTOM,
        format!("Arrastra sobre el escenario para rotar  ·  {GAME_NAME} v{ENGINE_VERSION}"),
        ui_theme::font_mono(10.0),
        ui_theme::with_alpha(ui_theme::HUESO, 125),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_main_menu_top_bar(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    skin_studio: &mut SkinStudioState,
    brand: &BrandTextures,
    settings: &GameSettings,
    sim: &TesseraSim,
    actions: &mut Vec<UiAction>,
) {
    let screen = ctx.screen_rect();
    let bar_h = 54.0_f32;
    let bar_rect = Rect::from_min_size(screen.min, vec2(screen.width(), bar_h));
    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::new("main_menu_topbar_bg"),
    ));
    bg.rect_filled(bar_rect, 0.0, Color32::from_rgba_unmultiplied(12, 18, 26, 240));
    bg.line_segment(
        [pos2(bar_rect.min.x, bar_rect.max.y), pos2(bar_rect.max.x, bar_rect.max.y)],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 200, 102, 52)),
    );

    egui::Area::new(egui::Id::new("main_menu_topbar_items"))
        .movable(false)
        .fixed_pos(pos2(screen.min.x + 18.0, screen.min.y + 7.0))
        .show(ctx, |ui| {
            ui.set_width((screen.width() - 36.0).max(400.0));
            ui.set_height(40.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;

                // Clickable Tessera crest -> returns to Home
                let (crest_r, crest_resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
                if crest_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let crest_fill = if crest_resp.hovered() {
                    Color32::from_rgba_unmultiplied(245, 200, 102, 26)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 10)
                };
                ui.painter()
                    .rect_filled(crest_r, CornerRadius::same(6), crest_fill);
                ui.painter().rect_stroke(
                    crest_r,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 200, 102, 85)),
                    StrokeKind::Inside,
                );
                if let Some((tex, _)) = &brand.tessera_icono {
                    ui.painter().image(
                        tex.id(),
                        crest_r.shrink(5.0),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter().text(
                        crest_r.center(),
                        Align2::CENTER_CENTER,
                        "T",
                        ui_theme::font_semibold(18.0),
                        MENU_GOLD,
                    );
                }
                if crest_resp.clicked() {
                    actions.push(UiAction::UiClick);
                    ui_state.listening_rebind = None;
                    ui_state.sub_panel = MenuSubPanel::Home;
                }

                let tabs = [
                    ("INICIO", false, MenuSubPanel::Home),
                    (
                        "MUNDOS",
                        matches!(ui_state.sub_panel, MenuSubPanel::Worlds | MenuSubPanel::CreateWorld),
                        MenuSubPanel::Worlds,
                    ),
                    (
                        "MI EXPLORADOR",
                        ui_state.sub_panel == MenuSubPanel::SkinStudio,
                        MenuSubPanel::SkinStudio,
                    ),
                    (
                        "AJUSTES",
                        matches!(ui_state.sub_panel, MenuSubPanel::Settings | MenuSubPanel::Controls),
                        MenuSubPanel::Settings,
                    ),
                ];

                for (label, active, target) in tabs {
                    if draw_top_nav_tab(ui, label, active).clicked() {
                        actions.push(UiAction::UiClick);
                        ui_state.listening_rebind = None;
                        if target == MenuSubPanel::Worlds {
                            ui_state.new_world_game_mode = sim.game_mode();
                            ui_state.selected_world_id = Some(sim.world_meta.id.clone());
                        } else if target == MenuSubPanel::SkinStudio {
                            skin_studio.sync_from_config(&settings.player_skin);
                        }
                        ui_state.sub_panel = target;
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if draw_explorer_profile_pill(ui, ui_state, settings).clicked() {
                        actions.push(UiAction::UiClick);
                        skin_studio.sync_from_config(&settings.player_skin);
                        ui_state.sub_panel = MenuSubPanel::SkinStudio;
                    }
                    ui.label(
                        egui::RichText::new(format!("v{ENGINE_VERSION}"))
                            .font(ui_theme::font_mono(10.5))
                            .color(ui_theme::with_alpha(ui_theme::HUESO_DIM, 150)),
                    );
                });
            });
        });
}

fn draw_explorer_profile_pill(
    ui: &mut egui::Ui,
    ui_state: &ClientUiState,
    settings: &GameSettings,
) -> egui::Response {
    let name = if settings.player_name.trim().is_empty() {
        "Explorador"
    } else {
        settings.player_name.trim()
    };
    let font = ui_theme::font_semibold(12.5);
    let galley = ui.painter().layout_no_wrap(name.to_string(), font.clone(), ui_theme::HUESO);
    let w = (galley.size().x + 56.0).clamp(132.0, 220.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let fill = if resp.hovered() {
            Color32::from_rgba_unmultiplied(30, 42, 56, 238)
        } else {
            Color32::from_rgba_unmultiplied(18, 27, 38, 225)
        };
        let border = if resp.hovered() {
            MENU_GOLD
        } else {
            Color32::from_rgba_unmultiplied(245, 200, 102, 72)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(18), fill);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(18),
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let head_c = pos2(rect.min.x + 18.0, rect.center().y);
        ui.painter().circle_filled(head_c, 13.0, MENU_NAVY_DEEP);
        if let Some(tex) = &ui_state.profile_head_tex {
            let head_r = Rect::from_center_size(head_c, vec2(20.0, 20.0));
            ui.painter().image(
                tex.id(),
                head_r,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        ui.painter()
            .circle_stroke(head_c, 13.0, Stroke::new(1.2_f32, MENU_GOLD));
        ui.painter().text(
            pos2(rect.min.x + 38.0, rect.center().y),
            Align2::LEFT_CENTER,
            name,
            font,
            ui_theme::HUESO,
        );
    }
    resp
}

fn draw_top_nav_tab(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let font = ui_theme::font_semibold(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), ui_theme::HUESO);
    let (rect, resp) =
        ui.allocate_exact_size(vec2((galley.size().x + 28.0).max(82.0), 38.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        if active {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(5),
                Color32::from_rgba_unmultiplied(245, 200, 102, 22),
            );
            ui.painter().line_segment(
                [pos2(rect.min.x + 8.0, rect.max.y - 1.0), pos2(rect.max.x - 8.0, rect.max.y - 1.0)],
                Stroke::new(2.0_f32, MENU_GOLD),
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(5),
                Color32::from_rgba_unmultiplied(255, 255, 255, 12),
            );
        }
        let col = if active {
            MENU_GOLD
        } else if resp.hovered() {
            ui_theme::HUESO
        } else {
            ui_theme::HUESO_DIM
        };
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, label, font, col);
    }
    resp
}

fn draw_hero_nav_row(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: Option<&str>,
    width: f32,
) -> egui::Response {
    let h = if subtitle.is_some() { 46.0 } else { 36.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let hover_t = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
        if hover_t > 0.01 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(6),
                Color32::from_rgba_unmultiplied(245, 200, 102, (24.0 * hover_t).round() as u8),
            );
            ui.painter().rect_filled(
                Rect::from_min_max(
                    rect.min + vec2(0.0, 6.0),
                    pos2(rect.min.x + 3.0, rect.max.y - 6.0),
                ),
                CornerRadius::same(2),
                ui_theme::with_alpha(MENU_GOLD, (230.0 * hover_t).round() as u8),
            );
        }
        let title_col = ui_theme::lerp_color(ui_theme::HUESO, MENU_GOLD, hover_t);
        if let Some(sub) = subtitle {
            ui.painter().text(
                pos2(rect.min.x + 12.0, rect.min.y + 15.0),
                Align2::LEFT_CENTER,
                title,
                ui_theme::font_semibold(16.0),
                title_col,
            );
            ui.painter().text(
                pos2(rect.min.x + 12.0, rect.min.y + 33.0),
                Align2::LEFT_CENTER,
                sub,
                ui_theme::font_regular(11.0),
                ui_theme::HUESO_DIM,
            );
        } else {
            ui.painter().text(
                pos2(rect.min.x + 12.0, rect.center().y),
                Align2::LEFT_CENTER,
                title,
                ui_theme::font_semibold(16.0),
                title_col,
            );
        }
    }
    resp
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
            draw_settings_modal(ctx, ui_state, settings, false, actions);
            return;
        }
        MenuSubPanel::Controls => {
            ui_state.settings_tab = SettingsTab::Controls;
            ui_state.sub_panel = MenuSubPanel::Settings;
            draw_settings_modal(ctx, ui_state, settings, false, actions);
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
                            egui::RichText::new("Pausa")
                                .font(ui_theme::font_semibold(17.0))
                                .color(ui_theme::HUESO),
                        );
                    });

                    ui.add_space(8.0);
                    let (div_rect, _) = ui.allocate_exact_size(vec2(inner_w, 4.0), Sense::hover());
                    ui_theme::paint_incision_divider(ui.painter(), div_rect, ui_theme::PATINA);
                    ui.add_space(10.0);

                    if ui_theme::cta_button(ui, "Reanudar", vec2(inner_w, 38.0)).clicked() {
                        actions.push(UiAction::Resume);
                    }

                    ui.add_space(8.0);
                    if ui_theme::nav_item(ui, "Ajustes", None, false, false, inner_w).clicked() {
                        actions.push(UiAction::UiClick);
                        ui_state.sub_panel = MenuSubPanel::Settings;
                    }
                    if ui_theme::nav_item(ui, "Controles", None, false, false, inner_w).clicked() {
                        actions.push(UiAction::UiClick);
                        ui_state.settings_tab = SettingsTab::Controls;
                        ui_state.sub_panel = MenuSubPanel::Settings;
                    }
                    if ui_theme::nav_item(ui, "Guardar Mundo", None, false, false, inner_w).clicked()
                    {
                        actions.push(UiAction::SaveWorld);
                    }
                    if ui_theme::nav_item(ui, "Reiniciar Mundo", None, false, false, inner_w)
                        .clicked()
                    {
                        actions.push(UiAction::ResetWorld);
                    }
                    if ui_theme::nav_item(ui, "Menú Principal", None, false, false, inner_w)
                        .clicked()
                    {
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

                    if ui_theme::nav_item(ui, "Salir", None, false, true, inner_w).clicked() {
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
// HYTALE-INSPIRED TWO-COLUMN AJUSTES (GENERAL, GRÁFICOS, ATMÓSFERA, SONIDO, CONTROLES)
// ============================================================================

fn draw_settings_modal(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    settings: &mut GameSettings,
    in_main_menu: bool,
    actions: &mut Vec<UiAction>,
) {
    let screen = ctx.screen_rect();
    let bg_painter = ctx.layer_painter(egui::LayerId::background());
    ui_theme::paint_radial_vignette(&bg_painter, screen, if in_main_menu { 172 } else { 142 });

    let top_pad = if in_main_menu { 74.0 } else { 36.0 };
    let modal_w = (screen.width() - 96.0).clamp(540.0, 820.0);
    let inner_w = modal_w - 44.0;
    let body_h = (screen.height() - top_pad - 175.0).clamp(260.0, 440.0);
    let center_y_offset = if in_main_menu { 24.0 } else { 0.0 };

    egui::Area::new(egui::Id::new("tessera_settings_modal"))
        .movable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, center_y_offset))
        .show(ctx, |ui| {
            let mut changed = false;
            let mut custom_tweaked = false;

            let resp = egui::Frame::NONE
                .inner_margin(egui::Margin::same(22))
                .show(ui, |ui| {
                    ui.set_width(inner_w);

                    // Header + Horizontal Sub-Navigation Tabs
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("AJUSTES")
                                .font(ui_theme::font_semibold(20.0))
                                .color(MENU_GOLD),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for &tab in SettingsTab::ALL.iter().rev() {
                                if draw_top_nav_tab(ui, tab.label_es(), ui_state.settings_tab == tab)
                                    .clicked()
                                {
                                    actions.push(UiAction::UiClick);
                                    ui_state.listening_rebind = None;
                                    ui_state.settings_tab = tab;
                                }
                            }
                        });
                    });

                    ui.add_space(6.0);
                    let (div_r, _) = ui.allocate_exact_size(vec2(inner_w, 3.0), Sense::hover());
                    ui_theme::paint_incision_divider(ui.painter(), div_r, MENU_GOLD);
                    ui.add_space(10.0);

                    let row_w = inner_w - 10.0;
                    egui::ScrollArea::vertical()
                        .id_salt(("settings_scroll", ui_state.settings_tab as u8))
                        .max_height(body_h)
                        .show(ui, |ui| {
                            ui.set_width(row_w);
                            match ui_state.settings_tab {
                                SettingsTab::General => {
                                    draw_settings_section_title(ui, "GENERAL Y PERFIL");
                                    draw_two_col_row(ui, row_w, "Idioma", |ui, _| {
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
                                    });
                                    draw_two_col_row(
                                        ui,
                                        row_w,
                                        "Nombre de Explorador",
                                        |ui, cell_w| {
                                            draw_modal_text_input(
                                                ui,
                                                "settings_player_name",
                                                &mut settings.player_name,
                                                (cell_w - 28.0).max(120.0),
                                            );
                                        },
                                    );

                                    ui.add_space(8.0);
                                    draw_settings_section_title(ui, "CÁMARA Y JUGABILIDAD");
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Campo de Visión",
                                        &mut settings.fov_degrees,
                                        60.0..=110.0,
                                        "°",
                                        0,
                                        &mut changed,
                                    );
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Sensibilidad del Ratón",
                                        &mut settings.mouse_sensitivity,
                                        0.04..=0.45,
                                        "",
                                        2,
                                        &mut changed,
                                    );
                                    draw_two_col_bool(
                                        ui,
                                        row_w,
                                        "Balanceo de Cámara",
                                        &mut settings.head_bob,
                                        &mut changed,
                                    );
                                    draw_two_col_bool(
                                        ui,
                                        row_w,
                                        "Mostrar HUD F3 al Iniciar",
                                        &mut settings.show_debug_hud,
                                        &mut changed,
                                    );
                                }
                                SettingsTab::Graphics => {
                                    draw_settings_section_title(ui, "RENDIMIENTO Y CALIDAD VISUAL");
                                    draw_two_col_row(ui, row_w, "Calidad Global", |ui, _| {
                                        for &preset in QualityPreset::SELECTABLE {
                                            if draw_mini_choice(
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
                                    });
                                    draw_two_col_row(ui, row_w, "Shaders", |ui, _| {
                                        for &sq in ShaderQuality::ALL {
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
                                    });
                                    draw_two_col_row(ui, row_w, "Sombras", |ui, _| {
                                        for &sh in ShadowQuality::ALL {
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
                                    });
                                    draw_two_col_row(ui, row_w, "Nubes Volumétricas", |ui, _| {
                                        for &cq in CloudQuality::ALL {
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
                                    });
                                    let mut rd = settings.render_distance as f32;
                                    let mut rd_changed = false;
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Distancia de Renderizado",
                                        &mut rd,
                                        4.0..=20.0,
                                        " chunks",
                                        0,
                                        &mut rd_changed,
                                    );
                                    if rd_changed {
                                        settings.render_distance = rd.round() as u32;
                                        changed = true;
                                        custom_tweaked = true;
                                    }

                                    let mut scale_pct = (settings.render_scale * 100.0).round();
                                    let mut sc_changed = false;
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Escala de Renderizado",
                                        &mut scale_pct,
                                        50.0..=100.0,
                                        "%",
                                        0,
                                        &mut sc_changed,
                                    );
                                    if sc_changed {
                                        settings.render_scale = (scale_pct / 100.0).clamp(0.45, 1.0);
                                        changed = true;
                                        custom_tweaked = true;
                                    }

                                    let mut bloom_ch = false;
                                    draw_two_col_bool(
                                        ui,
                                        row_w,
                                        "Bloom HDR",
                                        &mut settings.bloom_enabled,
                                        &mut bloom_ch,
                                    );
                                    custom_tweaked |= bloom_ch;

                                    draw_two_col_bool(
                                        ui,
                                        row_w,
                                        "VSync",
                                        &mut settings.vsync,
                                        &mut changed,
                                    );
                                    draw_two_col_row(ui, row_w, "Límite de FPS", |ui, _| {
                                        for &preset in FpsLimit::PRESETS {
                                            let short = match preset {
                                                FpsLimit::Unlimited => "Max".to_string(),
                                                FpsLimit::Cap(v) => format!("{v}"),
                                            };
                                            let is_active =
                                                !settings.vsync && settings.fps_limit == preset;
                                            if draw_mini_choice(ui, &short, is_active).clicked() {
                                                settings.fps_limit = preset;
                                                settings.vsync = false;
                                                actions.push(UiAction::UiClick);
                                                changed = true;
                                            }
                                        }
                                    });
                                }
                                SettingsTab::Atmosphere => {
                                    draw_settings_section_title(ui, "ILUMINACIÓN SOLAR Y CLIMA");
                                    let mut cycle_toggled = false;
                                    draw_two_col_bool(
                                        ui,
                                        row_w,
                                        "Ciclo Día / Noche",
                                        &mut settings.day_cycle_enabled,
                                        &mut cycle_toggled,
                                    );
                                    if cycle_toggled {
                                        actions.push(UiAction::DayCycleToggled);
                                        changed = true;
                                    }
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Velocidad del Ciclo",
                                        &mut settings.day_cycle_speed,
                                        devand_core::day_cycle::DAY_CYCLE_SPEED_MIN
                                            ..=devand_core::day_cycle::DAY_CYCLE_SPEED_MAX,
                                        "×",
                                        1,
                                        &mut changed,
                                    );
                                    let mut sun_manual_ch = false;
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Elevación Solar",
                                        &mut settings.sun_elevation,
                                        devand_core::day_cycle::CYCLE_MIN_ELEVATION_DEG..=82.0,
                                        "°",
                                        0,
                                        &mut sun_manual_ch,
                                    );
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Azimut Solar",
                                        &mut settings.sun_azimuth,
                                        0.0..=360.0,
                                        "°",
                                        0,
                                        &mut sun_manual_ch,
                                    );
                                    if sun_manual_ch {
                                        settings.day_cycle_enabled = false;
                                        actions.push(UiAction::SunManualChanged);
                                        changed = true;
                                    }
                                    let mut gr_ch = false;
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Rayos de Luz (God Rays)",
                                        &mut settings.god_rays_strength,
                                        0.0..=1.5,
                                        "",
                                        2,
                                        &mut gr_ch,
                                    );
                                    custom_tweaked |= gr_ch;

                                    let mut cs_ch = false;
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Sombras de Nubes",
                                        &mut settings.cloud_shadow_strength,
                                        0.0..=1.0,
                                        "",
                                        2,
                                        &mut cs_ch,
                                    );
                                    custom_tweaked |= cs_ch;

                                    if settings.bloom_enabled {
                                        let mut bl_ch = false;
                                        draw_two_col_slider(
                                            ui,
                                            row_w,
                                            "Intensidad de Bloom",
                                            &mut settings.bloom_strength,
                                            0.0..=1.2,
                                            "",
                                            2,
                                            &mut bl_ch,
                                        );
                                        custom_tweaked |= bl_ch;
                                    }
                                }
                                SettingsTab::Audio => {
                                    draw_settings_section_title(ui, "MEZCLA PROCEDURAL Y MÚSICA");
                                    draw_two_col_bool(
                                        ui,
                                        row_w,
                                        "Silenciar Audio",
                                        &mut settings.audio_muted,
                                        &mut changed,
                                    );
                                    let mut master_pct = settings.master_volume * 100.0;
                                    let mut m_ch = false;
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Volumen Maestro",
                                        &mut master_pct,
                                        0.0..=100.0,
                                        "%",
                                        0,
                                        &mut m_ch,
                                    );
                                    if m_ch {
                                        settings.master_volume = (master_pct / 100.0).clamp(0.0, 1.0);
                                        changed = true;
                                    }

                                    let mut music_pct = settings.music_volume * 100.0;
                                    let mut mu_ch = false;
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Volumen de Música",
                                        &mut music_pct,
                                        0.0..=100.0,
                                        "%",
                                        0,
                                        &mut mu_ch,
                                    );
                                    if mu_ch {
                                        settings.music_volume = (music_pct / 100.0).clamp(0.0, 1.0);
                                        changed = true;
                                    }

                                    let mut sfx_pct = settings.sfx_volume * 100.0;
                                    let mut sx_ch = false;
                                    draw_two_col_slider(
                                        ui,
                                        row_w,
                                        "Volumen de Efectos",
                                        &mut sfx_pct,
                                        0.0..=100.0,
                                        "%",
                                        0,
                                        &mut sx_ch,
                                    );
                                    if sx_ch {
                                        settings.sfx_volume = (sfx_pct / 100.0).clamp(0.0, 1.0);
                                        changed = true;
                                    }
                                }
                                SettingsTab::Controls => {
                                    draw_settings_section_title(
                                        ui,
                                        "TECLAS REASIGNABLES (CLIC PARA CAMBIAR · ESC CANCELA)",
                                    );
                                    for &action in ControlAction::ALL {
                                        let listening = ui_state.listening_rebind == Some(action);
                                        let key_label = if listening {
                                            "Presiona tecla...".to_string()
                                        } else {
                                            pretty_key_name(action.get_key_name(&settings.keybindings))
                                        };
                                        draw_two_col_row(ui, row_w, action.label(), |ui, _| {
                                            if ui_theme::action_button(
                                                ui,
                                                &key_label,
                                                listening,
                                                vec2(138.0, 26.0),
                                            )
                                            .clicked()
                                            {
                                                actions.push(UiAction::UiClick);
                                                ui_state.listening_rebind = Some(action);
                                            }
                                        });
                                    }
                                    ui.add_space(8.0);
                                    draw_settings_section_title(ui, "ATAJOS RÁPIDOS");
                                    for (desc, keys) in [
                                        ("Volar (Modo Libre)", "Doble Espacio / F"),
                                        ("Soltar Ítem / Pila", "Q / Ctrl+Q"),
                                        ("Inventario", "E / I"),
                                        ("Barra Rápida", "1–9 / Rueda"),
                                        ("Chat y Comandos", "T / /"),
                                        ("Nadar / Bucear", "Espacio / Shift Izq."),
                                        ("Captura de Pantalla", "F2"),
                                    ] {
                                        draw_two_col_row(ui, row_w, desc, |ui, _| {
                                            draw_keycap_pill(ui, keys);
                                        });
                                    }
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
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if draw_blue_cta_button(ui, "GUARDAR CAMBIOS", vec2(158.0, 34.0))
                                .clicked()
                            {
                                actions.push(UiAction::UiClick);
                                actions.push(UiAction::SettingsChanged);
                                ui_state.listening_rebind = None;
                                ui_state.sub_panel = MenuSubPanel::Home;
                            }
                            if ui_theme::action_button(
                                ui,
                                "RESTABLECER VALORES",
                                false,
                                vec2(174.0, 34.0),
                            )
                            .clicked()
                            {
                                let keep_skin = settings.player_skin.clone();
                                let keep_world = settings.last_world_id.clone();
                                *settings = GameSettings::default();
                                settings.player_skin = keep_skin;
                                settings.last_world_id = keep_world;
                                ui_state.listening_rebind = None;
                                actions.push(UiAction::UiClick);
                                actions.push(UiAction::SettingsChanged);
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
                Color32::from_rgba_unmultiplied(15, 22, 31, 240),
                Color32::from_rgba_unmultiplied(245, 200, 102, 48),
                Some(MENU_GOLD),
            );
        });
}

// ============================================================================
// MUNDOS: TARJETAS VISUALES CON ARTE PROCEDURAL POR SEMILLA Y MODO
// ============================================================================

fn draw_worlds_screen(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    sim: &TesseraSim,
    actions: &mut Vec<UiAction>,
) {
    let screen = ctx.screen_rect();
    let bg_painter = ctx.layer_painter(egui::LayerId::background());
    ui_theme::paint_radial_vignette(&bg_painter, screen, 178);

    let worlds = sim.list_available_worlds();
    if ui_state
        .selected_world_id
        .as_ref()
        .is_none_or(|id| !worlds.iter().any(|w| w.id == *id))
    {
        ui_state.selected_world_id = Some(sim.world_meta.id.clone());
    }
    let selected_id = ui_state
        .selected_world_id
        .clone()
        .unwrap_or_else(|| sim.world_meta.id.clone());

    let content_w = (screen.width() - 96.0).clamp(640.0, 960.0);
    let now_unix = unix_now();

    egui::Area::new(egui::Id::new("tessera_worlds_screen"))
        .movable(false)
        .anchor(Align2::CENTER_TOP, vec2(0.0, 82.0))
        .show(ctx, |ui| {
            ui.set_width(content_w);

            ui.label(
                egui::RichText::new("SELECCIONA UN MUNDO")
                    .font(ui_theme::font_semibold(24.0))
                    .color(MENU_GOLD),
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("ELIGE UN MUNDO GUARDADO O INICIA UNO NUEVO")
                    .font(ui_theme::font_mono(11.0))
                    .color(ui_theme::HUESO_DIM),
            );
            ui.add_space(8.0);
            let (div_r, _) = ui.allocate_exact_size(vec2(content_w, 2.0), Sense::hover());
            ui.painter().line_segment(
                [pos2(div_r.min.x, div_r.center().y), pos2(div_r.max.x, div_r.center().y)],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 200, 102, 36)),
            );
            ui.add_space(12.0);

            let cols = if content_w >= 840.0 { 4_usize } else { 3_usize };
            let gap = 12.0_f32;
            let card_w = ((content_w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            let card_h = 204.0_f32;
            let max_slots = (cols * 2).max(worlds.len());

            let scroll_h = (screen.height() - 255.0).clamp(240.0, 440.0);
            egui::ScrollArea::vertical()
                .id_salt("worlds_card_grid_scroll")
                .max_height(scroll_h)
                .show(ui, |ui| {
                    ui.set_width(content_w);
                    for row_start in (0..max_slots).step_by(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for col in 0..cols {
                                let idx = row_start + col;
                                if let Some(w) = worlds.get(idx) {
                                    let is_selected = w.id == selected_id;
                                    let is_active = w.id == sim.world_meta.id;
                                    let resp = draw_visual_world_card(
                                        ui,
                                        w,
                                        is_selected,
                                        is_active,
                                        now_unix,
                                        vec2(card_w, card_h),
                                    );
                                    if resp.clicked() {
                                        actions.push(UiAction::UiClick);
                                        ui_state.selected_world_id = Some(w.id.clone());
                                    }
                                    if resp.double_clicked() {
                                        actions.push(UiAction::UiClick);
                                        if !is_active {
                                            actions.push(UiAction::SwitchWorld(w.clone()));
                                        }
                                        actions.push(UiAction::Play);
                                    }
                                } else {
                                    draw_empty_world_slot(ui, vec2(card_w, card_h));
                                }
                            }
                        });
                        ui.add_space(gap);
                    }
                });

            ui.add_space(10.0);
            let selected_world = worlds
                .iter()
                .find(|w| w.id == selected_id)
                .cloned();
            let can_delete = worlds.len() > 1 && selected_id != sim.world_meta.id;

            ui.horizontal(|ui| {
                if ui_theme::action_button(ui, "ESC  Volver", false, vec2(118.0, 36.0)).clicked() {
                    actions.push(UiAction::UiClick);
                    ui_state.sub_panel = MenuSubPanel::Home;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if draw_blue_cta_button(ui, "CREAR MUNDO", vec2(154.0, 36.0)).clicked() {
                        actions.push(UiAction::UiClick);
                        ui_state.sub_panel = MenuSubPanel::CreateWorld;
                    }
                    if ui_theme::cta_button(ui, "ENTRAR AL MUNDO", vec2(168.0, 36.0)).clicked() {
                        actions.push(UiAction::UiClick);
                        if let Some(w) = &selected_world
                            && w.id != sim.world_meta.id
                        {
                            actions.push(UiAction::SwitchWorld(w.clone()));
                        }
                        actions.push(UiAction::Play);
                    }
                    if ui_theme::action_button(ui, "Reiniciar", false, vec2(98.0, 36.0)).clicked()
                    {
                        if let Some(w) = &selected_world
                            && w.id != sim.world_meta.id
                        {
                            actions.push(UiAction::SwitchWorld(w.clone()));
                        }
                        actions.push(UiAction::ResetWorld);
                    }
                    if can_delete
                        && ui_theme::action_button(ui, "Eliminar", false, vec2(92.0, 36.0))
                            .clicked()
                    {
                        actions.push(UiAction::DeleteWorld(selected_id.clone()));
                    }
                });
            });
        });
}

// ============================================================================
// CREAR MUNDO: TARJETAS ILUSTRADAS HISTORIA vs MODO LIBRE
// ============================================================================

fn draw_create_world_screen(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    sim: &TesseraSim,
    actions: &mut Vec<UiAction>,
) {
    let screen = ctx.screen_rect();
    let bg_painter = ctx.layer_painter(egui::LayerId::background());
    ui_theme::paint_radial_vignette(&bg_painter, screen, 182);

    let area_w = (screen.width() - 96.0).clamp(620.0, 740.0);

    egui::Area::new(egui::Id::new("tessera_create_world_screen"))
        .movable(false)
        .anchor(Align2::CENTER_TOP, vec2(0.0, 84.0))
        .show(ctx, |ui| {
            ui.set_width(area_w);

            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("CREAR MUNDO")
                        .font(ui_theme::font_semibold(26.0))
                        .color(MENU_GOLD),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Elige las reglas de tu mundo antes de comenzar")
                        .font(ui_theme::font_regular(12.5))
                        .color(ui_theme::HUESO_DIM),
                );
            });

            ui.add_space(14.0);
            let (div_r, _) = ui.allocate_exact_size(vec2(area_w, 2.0), Sense::hover());
            ui.painter().line_segment(
                [pos2(div_r.min.x, div_r.center().y), pos2(div_r.max.x, div_r.center().y)],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 200, 102, 40)),
            );
            ui.add_space(18.0);

            // Two large illustrated mode cards side-by-side: HISTORIA vs MODO LIBRE
            let gap = 18.0_f32;
            let card_w = ((area_w - gap) * 0.5).floor();
            let card_h = 286.0_f32;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &mode in GameMode::ALL {
                    let active = ui_state.new_world_game_mode == mode;
                    if draw_mode_selection_card(ui, mode, active, vec2(card_w, card_h)).clicked() {
                        actions.push(UiAction::UiClick);
                        ui_state.new_world_game_mode = mode;
                    }
                }
            });

            ui.add_space(18.0);

            // Clean World Name + Seed + Primary Create CTA
            let input_w = (area_w * 0.44).max(200.0);
            let seed_w = (area_w * 0.28).max(120.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("NOMBRE DEL MUNDO")
                            .font(ui_theme::font_mono(10.0))
                            .color(ui_theme::HUESO_DIM),
                    );
                    ui.add_space(3.0);
                    draw_modal_text_input(
                        ui,
                        "create_world_name",
                        &mut ui_state.new_world_name,
                        input_w,
                    );
                });
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("SEMILLA")
                            .font(ui_theme::font_mono(10.0))
                            .color(ui_theme::HUESO_DIM),
                    );
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        draw_modal_text_input(
                            ui,
                            "create_world_seed",
                            &mut ui_state.new_world_seed,
                            seed_w,
                        );
                        if ui_theme::action_button(ui, "Azar", false, vec2(58.0, 28.0)).clicked()
                        {
                            let s = unix_now() ^ ((sim.list_available_worlds().len() as u64 + 1) * 97);
                            ui_state.new_world_seed = s.to_string();
                        }
                    });
                });
            });

            ui.add_space(14.0);

            ui.horizontal(|ui| {
                if ui_theme::action_button(ui, "ESC  Volver", false, vec2(124.0, 38.0)).clicked() {
                    actions.push(UiAction::UiClick);
                    ui_state.sub_panel = MenuSubPanel::Worlds;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if draw_blue_cta_button(ui, "CREAR MUNDO", vec2(210.0, 38.0)).clicked() {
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
                        ui_state.sub_panel = MenuSubPanel::Worlds;
                    }
                });
            });
        });
}

fn draw_visual_world_card(
    ui: &mut egui::Ui,
    w: &WorldMeta,
    is_selected: bool,
    is_active: bool,
    now_unix: u64,
    size: egui::Vec2,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(6);
        let art_h = (size.y * 0.66).round();
        let art_rect = Rect::from_min_size(rect.min, vec2(size.x, art_h));
        let footer_rect = Rect::from_min_max(pos2(rect.min.x, art_rect.max.y), rect.max);

        ui.painter().rect_filled(rect, radius, MENU_NAVY);
        let clipped = ui.painter().with_clip_rect(art_rect.shrink(1.0));
        paint_world_card_art(&clipped, art_rect, w.seed, w.game_mode);

        // Footer panel gradient
        ui.painter().rect_filled(
            footer_rect,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 6,
                se: 6,
            },
            Color32::from_rgb(20, 29, 41),
        );
        ui.painter().line_segment(
            [pos2(footer_rect.min.x, footer_rect.min.y), pos2(footer_rect.max.x, footer_rect.min.y)],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 200, 102, 42)),
        );

        let border = if is_selected {
            MENU_GOLD
        } else if resp.hovered() {
            Color32::from_rgba_unmultiplied(245, 200, 102, 145)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 34)
        };
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(if is_selected { 2.0_f32 } else { 1.0_f32 }, border),
            StrokeKind::Inside,
        );

        if is_active {
            let tag_r = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(58.0, 18.0));
            ui.painter()
                .rect_filled(tag_r, CornerRadius::same(4), ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 210));
            ui.painter().rect_stroke(
                tag_r,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, ui_theme::PATINA),
                StrokeKind::Inside,
            );
            ui.painter().text(
                tag_r.center(),
                Align2::CENTER_CENTER,
                "ACTIVO",
                ui_theme::font_mono(8.5),
                ui_theme::PATINA,
            );
        }

        // World Name + Relative Timestamp + Mode Emblem
        ui.painter().text(
            pos2(footer_rect.min.x + 12.0, footer_rect.min.y + 20.0),
            Align2::LEFT_CENTER,
            &w.name,
            ui_theme::font_semibold(14.0),
            ui_theme::HUESO,
        );
        ui.painter().text(
            pos2(footer_rect.min.x + 12.0, footer_rect.min.y + 40.0),
            Align2::LEFT_CENTER,
            format_relative_time_es(now_unix, w.last_played_unix),
            ui_theme::font_mono(9.0),
            ui_theme::HUESO_DIM,
        );
        ui.painter().text(
            pos2(footer_rect.min.x + 12.0, footer_rect.min.y + 54.0),
            Align2::LEFT_CENTER,
            format!("Semilla {}", w.seed),
            ui_theme::font_mono(8.5),
            ui_theme::with_alpha(ui_theme::HUESO_DIM, 140),
        );

        draw_mode_hexagon_badge(
            ui.painter(),
            pos2(footer_rect.max.x - 24.0, footer_rect.center().y),
            15.0,
            w.game_mode,
        );
    }
    resp
}

fn draw_empty_world_slot(ui: &mut egui::Ui, size: egui::Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(6),
            Color32::from_rgba_unmultiplied(14, 20, 28, 130),
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 16)),
            StrokeKind::Inside,
        );
    }
}

fn draw_mode_selection_card(
    ui: &mut egui::Ui,
    mode: GameMode,
    active: bool,
    size: egui::Vec2,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(8);
        ui.painter()
            .rect_filled(rect, radius, Color32::from_rgb(19, 27, 38));

        let art_rect = Rect::from_min_size(rect.min, vec2(size.x, size.y * 0.56));
        let clipped = ui.painter().with_clip_rect(art_rect.shrink(2.0));
        paint_mode_card_art(&clipped, art_rect, mode);

        // Top Hexagon Crest overlapping art edge cleanly
        draw_mode_hexagon_badge(
            ui.painter(),
            pos2(rect.center().x, rect.min.y + 4.0),
            18.0,
            mode,
        );

        let body_top = art_rect.max.y + 18.0;
        let title = if mode.is_story() {
            "HISTORIA"
        } else {
            "MODO LIBRE"
        };
        let desc = if mode.is_story() {
            "Comienza con el inventario vacío. Recolecta bloques, rompe ramas para conseguir palos y cuida tu salud y aire."
        } else {
            "Vuela libremente por el mundo y accede al catálogo creativo completo con buscador e IDs de nombre y número."
        };

        ui.painter().text(
            pos2(rect.center().x, body_top),
            Align2::CENTER_CENTER,
            title,
            ui_theme::font_semibold(17.5),
            if active { MENU_GOLD } else { ui_theme::HUESO },
        );

        let desc_rect = Rect::from_min_max(
            pos2(rect.min.x + 22.0, body_top + 18.0),
            pos2(rect.max.x - 22.0, rect.max.y - 14.0),
        );
        let desc_galley = ui.painter().layout(
            desc.to_string(),
            ui_theme::font_regular(12.0),
            ui_theme::HUESO_DIM,
            desc_rect.width(),
        );
        ui.painter().galley(
            pos2(
                rect.center().x - desc_galley.size().x * 0.5,
                desc_rect.min.y + 4.0,
            ),
            desc_galley,
            ui_theme::HUESO_DIM,
        );

        let border = if active {
            MENU_GOLD
        } else if resp.hovered() {
            Color32::from_rgba_unmultiplied(245, 200, 102, 130)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 36)
        };
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(if active { 2.2_f32 } else { 1.0_f32 }, border),
            StrokeKind::Inside,
        );
    }
    resp
}

fn paint_world_card_art(
    painter: &egui::Painter,
    rect: Rect,
    seed: u64,
    mode: GameMode,
) {
    let mut h = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mix = |s: &mut u64| -> f32 {
        *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((*s >> 40) as f32) / ((1u32 << 24) as f32)
    };
    let shift = mix(&mut h);
    let (sky_top, sky_bot, hill_col, grass_col, tree_col, water_col) = if mode.is_story() {
        (
            Color32::from_rgb(38, 66, 98),
            Color32::from_rgb(138, 166, 152),
            Color32::from_rgb(46, 86, 62),
            Color32::from_rgb(76, 128, 62),
            Color32::from_rgb(44, 96, 44),
            Color32::from_rgb(56, 134, 178),
        )
    } else {
        (
            Color32::from_rgb(44, 114, 186),
            Color32::from_rgb(164, 212, 240),
            Color32::from_rgb(66, 126, 108),
            Color32::from_rgb(92, 156, 74),
            Color32::from_rgb(58, 120, 56),
            Color32::from_rgb(58, 162, 212),
        )
    };

    // Sky vertical gradient bands
    let bands = 5;
    for i in 0..bands {
        let t0 = i as f32 / bands as f32;
        let t1 = (i + 1) as f32 / bands as f32;
        let col = ui_theme::lerp_color(sky_top, sky_bot, t0);
        let r = Rect::from_min_max(
            pos2(rect.min.x, rect.min.y + rect.height() * t0 * 0.72),
            pos2(rect.max.x, rect.min.y + rect.height() * t1 * 0.72 + 1.0),
        );
        painter.rect_filled(r, 0.0, col);
    }

    // Sun glow
    let sun_c = pos2(
        rect.min.x + rect.width() * (0.25 + shift * 0.52),
        rect.min.y + rect.height() * 0.28,
    );
    painter.circle_filled(sun_c, 16.0, Color32::from_rgba_unmultiplied(255, 224, 150, 55));
    painter.circle_filled(sun_c, 8.0, Color32::from_rgb(255, 236, 180));

    // Distant plateau hills & voxel meadow
    let horizon = rect.min.y + rect.height() * 0.58;
    painter.rect_filled(
        Rect::from_min_max(pos2(rect.min.x, horizon), rect.max),
        0.0,
        grass_col,
    );
    for i in 0..4 {
        let x0 = rect.min.x + rect.width() * (i as f32 * 0.25);
        let h_peak = 12.0 + mix(&mut h) * 18.0;
        painter.rect_filled(
            Rect::from_min_max(
                pos2(x0, horizon - h_peak),
                pos2(x0 + rect.width() * 0.28, horizon + 4.0),
            ),
            CornerRadius::same(2),
            hill_col,
        );
    }

    // Winding water strip across meadow
    let river_y = rect.min.y + rect.height() * 0.78;
    painter.rect_filled(
        Rect::from_min_max(
            pos2(rect.min.x + rect.width() * (0.12 + shift * 0.2), river_y),
            pos2(rect.max.x - rect.width() * 0.08, rect.max.y),
        ),
        CornerRadius::same(3),
        water_col,
    );

    // Stylized voxel tree silhouettes
    for i in 0..4 {
        let tx = rect.min.x + rect.width() * (0.14 + i as f32 * 0.22 + mix(&mut h) * 0.08);
        let ty = horizon + mix(&mut h) * 18.0;
        painter.rect_filled(
            Rect::from_center_size(pos2(tx, ty + 6.0), vec2(4.0, 12.0)),
            0.0,
            Color32::from_rgb(86, 56, 34),
        );
        painter.rect_filled(
            Rect::from_center_size(pos2(tx, ty - 4.0), vec2(16.0, 14.0)),
            CornerRadius::same(2),
            tree_col,
        );
    }
}

fn paint_mode_card_art(painter: &egui::Painter, rect: Rect, mode: GameMode) {
    paint_world_card_art(
        painter,
        rect,
        if mode.is_story() { 717 } else { 20261127 },
        mode,
    );
    if mode.is_story() {
        // Warm golden lantern clearing glow
        let glow_c = pos2(rect.center().x, rect.max.y - 28.0);
        painter.circle_filled(glow_c, 28.0, Color32::from_rgba_unmultiplied(255, 180, 82, 48));
        painter.circle_filled(glow_c, 7.0, Color32::from_rgb(255, 206, 108));
    } else {
        // Floating creative prism island silhouette
        let isl_c = pos2(rect.center().x, rect.center().y - 12.0);
        painter.circle_filled(isl_c, 26.0, Color32::from_rgba_unmultiplied(128, 224, 255, 42));
        painter.rect_filled(
            Rect::from_center_size(isl_c, vec2(32.0, 16.0)),
            CornerRadius::same(3),
            Color32::from_rgb(82, 162, 92),
        );
    }
}

fn draw_mode_hexagon_badge(painter: &egui::Painter, center: Pos2, radius: f32, mode: GameMode) {
    let mut pts = Vec::with_capacity(6);
    for i in 0..6 {
        let a = std::f32::consts::FRAC_PI_6 + i as f32 * (std::f32::consts::TAU / 6.0);
        pts.push(pos2(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    let accent = if mode.is_story() {
        MENU_GOLD
    } else {
        ui_theme::PATINA
    };
    painter.add(Shape::convex_polygon(
        pts.clone(),
        MENU_NAVY_DEEP,
        Stroke::new(1.5_f32, accent),
    ));
    if mode.is_story() {
        // Inner stylized diamond star / compass glyph
        let d = radius * 0.48;
        let dia = vec![
            pos2(center.x, center.y - d),
            pos2(center.x + d * 0.72, center.y),
            pos2(center.x, center.y + d),
            pos2(center.x - d * 0.72, center.y),
        ];
        painter.add(Shape::convex_polygon(dia, accent, Stroke::NONE));
    } else {
        // Inner stylized isometric voxel cube emblem
        let s = radius * 0.44;
        painter.rect_filled(
            Rect::from_center_size(center, vec2(s * 1.4, s * 1.4)),
            CornerRadius::same(2),
            accent,
        );
    }
}

fn format_relative_time_es(now_unix: u64, then_unix: u64) -> String {
    let diff = now_unix.saturating_sub(then_unix);
    if diff < 60 {
        "HACE MENOS DE UN MINUTO".to_string()
    } else if diff < 3600 {
        let m = diff / 60;
        if m == 1 {
            "HACE 1 MINUTO".to_string()
        } else {
            format!("HACE {m} MINUTOS")
        }
    } else if diff < 86_400 {
        let h = diff / 3600;
        if h == 1 {
            "HACE 1 HORA".to_string()
        } else {
            format!("HACE {h} HORAS")
        }
    } else {
        let d = diff / 86_400;
        if d == 1 {
            "HACE 1 DÍA".to_string()
        } else {
            format!("HACE {d} DÍAS")
        }
    }
}

fn draw_settings_section_title(ui: &mut egui::Ui, label: &str) {
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(label)
            .font(ui_theme::font_mono(10.5))
            .color(MENU_GOLD),
    );
    ui.add_space(4.0);
}

fn draw_two_col_row(
    ui: &mut egui::Ui,
    row_w: f32,
    label: &str,
    right_fn: impl FnOnce(&mut egui::Ui, f32),
) {
    let left_w = (row_w * 0.48).round();
    let right_w = (row_w - left_w - 6.0).round();
    let row_h = 34.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (l_rect, _) = ui.allocate_exact_size(vec2(left_w, row_h), Sense::hover());
        ui.painter().rect_filled(
            l_rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(24, 34, 48, 210),
        );
        ui.painter().rect_stroke(
            l_rect,
            CornerRadius::same(5),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 16)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            pos2(l_rect.min.x + 12.0, l_rect.center().y),
            Align2::LEFT_CENTER,
            label,
            ui_theme::font_regular(13.0),
            ui_theme::HUESO,
        );

        let (r_rect, _) = ui.allocate_exact_size(vec2(right_w, row_h), Sense::hover());
        ui.painter().rect_filled(
            r_rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(28, 40, 56, 224),
        );
        ui.painter().rect_stroke(
            r_rect,
            CornerRadius::same(5),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 24)),
            StrokeKind::Inside,
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r_rect.shrink2(vec2(10.0, 4.0))), |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                right_fn(ui, right_w - 20.0);
            });
        });
    });
    ui.add_space(4.0);
}

fn draw_two_col_bool(
    ui: &mut egui::Ui,
    row_w: f32,
    label: &str,
    val: &mut bool,
    changed: &mut bool,
) {
    draw_two_col_row(ui, row_w, label, |ui, _| {
        if draw_mini_choice(ui, "DESACTIVADO", !*val).clicked() && *val {
            *val = false;
            *changed = true;
        }
        if draw_mini_choice(ui, "ACTIVADO", *val).clicked() && !*val {
            *val = true;
            *changed = true;
        }
    });
}

fn draw_two_col_slider(
    ui: &mut egui::Ui,
    row_w: f32,
    label: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
    decimals: usize,
    changed: &mut bool,
) {
    let left_w = (row_w * 0.48).round();
    let right_w = (row_w - left_w - 6.0).round();
    let row_h = 34.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (l_rect, _) = ui.allocate_exact_size(vec2(left_w, row_h), Sense::hover());
        ui.painter().rect_filled(
            l_rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(24, 34, 48, 210),
        );
        ui.painter().rect_stroke(
            l_rect,
            CornerRadius::same(5),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 16)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            pos2(l_rect.min.x + 12.0, l_rect.center().y),
            Align2::LEFT_CENTER,
            label,
            ui_theme::font_regular(13.0),
            ui_theme::HUESO,
        );

        let (r_rect, resp) = ui.allocate_exact_size(vec2(right_w, row_h), Sense::click_and_drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let min_v = *range.start();
        let max_v = *range.end();
        let span = (max_v - min_v).max(1e-5);
        let track_left = r_rect.min.x + 16.0;
        let track_right = r_rect.max.x - 68.0;
        let track_w = (track_right - track_left).max(40.0);
        let track_y = r_rect.center().y;

        if (resp.clicked() || resp.dragged())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let frac = ((p.x - track_left) / track_w).clamp(0.0, 1.0);
            let updated = min_v + frac * span;
            if (*val - updated).abs() > f32::EPSILON {
                *val = updated;
                *changed = true;
            }
        }
        let norm = ((*val - min_v) / span).clamp(0.0, 1.0);

        if ui.is_rect_visible(r_rect) {
            ui.painter().rect_filled(
                r_rect,
                CornerRadius::same(5),
                Color32::from_rgba_unmultiplied(28, 40, 56, 224),
            );
            ui.painter().rect_stroke(
                r_rect,
                CornerRadius::same(5),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 24)),
                StrokeKind::Inside,
            );
            ui.painter().rect_filled(
                Rect::from_min_max(pos2(track_left, track_y - 2.0), pos2(track_right, track_y + 2.0)),
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(255, 255, 255, 28),
            );
            let hx = track_left + track_w * norm;
            if hx > track_left + 0.5 {
                ui.painter().rect_filled(
                    Rect::from_min_max(pos2(track_left, track_y - 2.0), pos2(hx, track_y + 2.0)),
                    CornerRadius::same(2),
                    MENU_GOLD,
                );
            }
            // Diamond thumb
            let dr = 6.0_f32;
            let dia = vec![
                pos2(hx, track_y - dr),
                pos2(hx + dr, track_y),
                pos2(hx, track_y + dr),
                pos2(hx - dr, track_y),
            ];
            ui.painter().add(Shape::convex_polygon(
                dia,
                ui_theme::HUESO,
                Stroke::new(1.0_f32, MENU_GOLD),
            ));
            let readout = format!("{:.prec$}{suffix}", *val, prec = decimals);
            ui.painter().text(
                pos2(r_rect.max.x - 12.0, track_y),
                Align2::RIGHT_CENTER,
                readout,
                ui_theme::font_mono(11.5),
                ui_theme::HUESO,
            );
        }
    });
    ui.add_space(4.0);
}

fn draw_blue_cta_button(ui: &mut egui::Ui, label: &str, size: egui::Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let hover_t = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
        let fill = ui_theme::lerp_color(MENU_CTA_BLUE, MENU_CTA_BLUE_HI, hover_t);
        ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 65)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            ui_theme::font_semibold(13.0),
            Color32::WHITE,
        );
    }
    resp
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

        // Subtle background-free ground drop label below crosshair when aiming at a dropped item
        let eye = player.pos + glam::Vec3::Y * (player.eye_height + player.step_visual_offset);
        if let Some(drop) = sim.aimed_dropped_item(eye, player.look_direction(), 5.2) {
            let label = if drop.count > 1 {
                format!("{} ×{}", drop.block.def().display_name, drop.count)
            } else {
                drop.block.def().display_name.to_string()
            };
            let label_pos = pos2(center.x, center.y + 18.0);
            let font = ui_theme::font_regular(10.0);
            fg_painter.text(
                label_pos + vec2(1.0, 1.0),
                Align2::CENTER_TOP,
                &label,
                font.clone(),
                Color32::from_rgba_unmultiplied(8, 10, 14, 185),
            );
            fg_painter.text(
                label_pos,
                Align2::CENTER_TOP,
                label,
                font,
                ui_theme::with_alpha(ui_theme::HUESO, 224),
            );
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

    // 3. Auto-Fading Active Hotbar Item Name (ONLY shown when active slot actually owns an item!)
    let active_slot = sim.selected_slot.min(HOTBAR_SIZE - 1);
    let selected_stack = inventory.selected_stack(active_slot);
    if hotbar_label_timer > 0.01
        && let Some(stack) = selected_stack
    {
        let fade = (hotbar_label_timer / 0.5).clamp(0.0, 1.0);
        let text_a = (242.0 * fade).round().clamp(0.0, 255.0) as u8;
        let shadow_a = (195.0 * fade).round().clamp(0.0, 255.0) as u8;
        let label_y = if is_story {
            tray_top - 32.0
        } else {
            tray_top - 10.0
        };
        let item_label = format!(
            "{} · #{}",
            stack.item.def().display_name,
            stack.item.numeric_id()
        );
        let name_pos = pos2(screen.center().x, label_y);
        let name_font = ui_theme::font_semibold(13.0);
        fg_painter.text(
            name_pos + vec2(1.0, 1.2),
            Align2::CENTER_BOTTOM,
            &item_label,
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

    // 4. Clean Minimalist 9-Slot Smoked-Obsidian Hotbar (strict empty-when-unowned slots: zero ghost icons!)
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
            for (i, &slot_opt) in inventory.hotbar.iter().enumerate() {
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

                if let Some(stack) = slot_opt.filter(|s| s.count > 0 && !s.item.is_air()) {
                    let icon_rect = rect.shrink(4.5);
                    icon_cache.paint_icon(ui, icon_rect, stack.item, Color32::WHITE);

                    if is_story || stack.count > 1 {
                        let count_str = stack.count.to_string();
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

fn paint_plain_hud_line(painter: &egui::Painter, x: f32, y: &mut f32, text: &str, color: Color32) {
    let font = ui_theme::font_mono(10.0);
    let shadow = Color32::from_rgba_unmultiplied(0, 0, 0, 185);
    painter.text(
        pos2(x + 1.0, *y + 1.0),
        Align2::LEFT_TOP,
        text,
        font.clone(),
        shadow,
    );
    let rect = painter.text(pos2(x, *y), Align2::LEFT_TOP, text, font, color);
    *y = rect.max.y + 1.5;
}

fn draw_voxium_debug_hud(
    ctx: &egui::Context,
    settings: &GameSettings,
    sim: &TesseraSim,
    metrics: &FrameMetrics,
) {
    let player = sim.player();
    let block_pos = player.pos.floor().as_ivec3();
    let chunk_pos = glam::IVec3::new(
        block_pos.x.div_euclid(devand_voxel::CHUNK_SIZE as i32),
        block_pos.y.div_euclid(devand_voxel::CHUNK_SIZE as i32),
        block_pos.z.div_euclid(devand_voxel::CHUNK_SIZE as i32),
    );
    let header = if metrics.gpu_name.is_empty() {
        format!("{GAME_NAME} {ENGINE_VERSION}")
    } else {
        format!(
            "{GAME_NAME} {ENGINE_VERSION} · {} (Vulkan {})",
            metrics.gpu_name, metrics.vulkan_version
        )
    };
    let move_state = if player.flying {
        "fly"
    } else if player.eyes_underwater {
        "underwater"
    } else if player.in_water {
        "swim"
    } else if player.sneaking {
        "sneak"
    } else if player.sprinting {
        "sprint"
    } else {
        "walk"
    };

    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("f3_telemetry"),
    ));
    let x = 8.0_f32;
    let mut y = 8.0_f32;

    paint_plain_hud_line(&painter, x, &mut y, &header, ui_theme::HUESO);
    paint_plain_hud_line(
        &painter,
        x,
        &mut y,
        &format!(
            "{:.0} fps ({:.2} ms · 1% {:.0}) · gpu {:.2} ms · sim {:.2} ms",
            metrics.fps,
            metrics.frame_ms,
            metrics.fps_1_percent_low,
            metrics.gpu_ms,
            metrics.sim_ms
        ),
        ui_theme::HUESO,
    );
    paint_plain_hud_line(
        &painter,
        x,
        &mut y,
        &format!(
            "{}x{} ({:.0}%) · {} · rd {} · chunks {}/{} · draws {} · tris {}",
            metrics.swapchain_extent[0],
            metrics.swapchain_extent[1],
            settings.render_scale * 100.0,
            metrics.present_mode,
            settings.render_distance,
            metrics.visible_chunks,
            metrics.loaded_chunks,
            metrics.draw_calls,
            metrics.rendered_triangles
        ),
        ui_theme::HUESO_DIM,
    );
    paint_plain_hud_line(
        &painter,
        x,
        &mut y,
        &format!(
            "xyz {:.2} / {:.2} / {:.2} · blk {}, {}, {} · chk {}, {}, {}",
            player.pos.x,
            player.pos.y,
            player.pos.z,
            block_pos.x,
            block_pos.y,
            block_pos.z,
            chunk_pos.x,
            chunk_pos.y,
            chunk_pos.z
        ),
        ui_theme::HUESO,
    );
    paint_plain_hud_line(
        &painter,
        x,
        &mut y,
        &format!(
            "{} ({:.1} / {:.1}) · {:.2} m/s · {} · {} · sky {:.0}%",
            player.cardinal_facing(),
            player.yaw.to_degrees(),
            player.pitch.to_degrees(),
            player.horiz_speed,
            sim.game_mode().label(),
            move_state,
            sim.player_sky_light() * 100.0
        ),
        ui_theme::HUESO_DIM,
    );
    let day_state = sim.day_cycle_state();
    let cycle_status = if settings.day_cycle_enabled {
        format!("{:.1}x", settings.day_cycle_speed)
    } else {
        "paused".to_string()
    };
    paint_plain_hud_line(
        &painter,
        x,
        &mut y,
        &format!(
            "time {} · {} · sun {:.1}° / {:.0}° · cycle {}",
            day_state.clock_hh_mm,
            day_state.phase.label(settings.language),
            settings.sun_elevation,
            settings.sun_azimuth,
            cycle_status
        ),
        ui_theme::HUESO,
    );
    if let Some(held) = sim.selected_stack() {
        paint_plain_hud_line(
            &painter,
            x,
            &mut y,
            &format!(
                "held: {} ({}) ×{}",
                held.item.def().display_name,
                held.item.format_id_badge(),
                held.count
            ),
            ui_theme::HUESO_DIM,
        );
    }
    if let Some(hit) = sim.aimed_hit {
        paint_plain_hud_line(
            &painter,
            x,
            &mut y,
            &format!(
                "target: {} ({}) ({}, {}, {})",
                hit.block_id.def().display_name,
                hit.block_id.format_id_badge(),
                hit.block_pos.x,
                hit.block_pos.y,
                hit.block_pos.z
            ),
            ui_theme::HUESO_DIM,
        );
    }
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
        inventory.sync_from_sim(&sim);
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

        // Main Menu Skin Studio, Worlds, CreateWorld & Settings render cleanly with zero gameplay leakage
        for panel in [
            MenuSubPanel::SkinStudio,
            MenuSubPanel::Worlds,
            MenuSubPanel::CreateWorld,
            MenuSubPanel::Settings,
        ] {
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
    fn story_mode_hud_renders_survival_bars_hidden_in_freeplay_and_hotbar_empty_when_unowned() {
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
        // Frame 1 uploads only egui's font atlas (1 texture) when Story hotbar is 100% empty,
        // whereas Freeplay's 9 populated hotbar slots upload 9 additional block icons (10 total)!
        assert_eq!(
            story_hud.textures_delta.set.len(),
            1,
            "Empty Story hotbar must upload ZERO block icon textures when player owns no items"
        );
        assert_eq!(
            freeplay_hud.textures_delta.set.len(),
            10,
            "Freeplay populated hotbar must upload font atlas + 9 3D block icon textures"
        );
        assert!(
            story_hud.shapes.len() > freeplay_hud.shapes.len(),
            "Story mode HUD must draw survival hearts hidden in Freeplay"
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
            inventory.sync_from_sim(&sim);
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

    #[test]
    fn f3_debug_hud_renders_text_only_without_background_panels() {
        fn count_shapes(shapes: &[egui::epaint::ClippedShape]) -> (usize, usize) {
            fn walk(shape: &Shape, texts: &mut usize, panels: &mut usize) {
                match shape {
                    Shape::Text(_) => *texts += 1,
                    Shape::Rect(_) | Shape::Path(_) | Shape::Mesh(_) => *panels += 1,
                    Shape::Vec(v) => {
                        for child in v {
                            walk(child, texts, panels);
                        }
                    }
                    _ => {}
                }
            }
            let (mut texts, mut panels) = (0, 0);
            for cs in shapes {
                walk(&cs.shape, &mut texts, &mut panels);
            }
            (texts, panels)
        }

        let plain = run_ui_frame_with_mode(
            ScreenState::Playing,
            MenuSubPanel::Home,
            false,
            false,
            false,
            GameMode::Freeplay,
        );
        let with_f3 = run_ui_frame_with_mode(
            ScreenState::Playing,
            MenuSubPanel::Home,
            true,
            false,
            false,
            GameMode::Freeplay,
        );
        let (plain_texts, plain_panels) = count_shapes(&plain.shapes);
        let (f3_texts, f3_panels) = count_shapes(&with_f3.shapes);

        assert!(
            f3_texts > plain_texts,
            "F3 debug HUD must render text lines (plain={plain_texts}, with_f3={f3_texts})"
        );
        assert_eq!(
            f3_panels, plain_panels,
            "F3 debug HUD must emit zero background rectangles/panels (plain={plain_panels}, with_f3={f3_panels})"
        );

        // Verify F3 HUD prints world clock HH:MM and current phase label
        fn collect_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
            fn walk(shape: &Shape, out: &mut Vec<String>) {
                match shape {
                    Shape::Text(t) => out.push(t.galley.job.text.clone()),
                    Shape::Vec(v) => {
                        for c in v {
                            walk(c, out);
                        }
                    }
                    _ => {}
                }
            }
            for cs in shapes {
                walk(&cs.shape, out);
            }
        }
        let mut texts = Vec::new();
        collect_texts(&with_f3.shapes, &mut texts);
        assert!(
            texts
                .iter()
                .any(|t| t.contains("time 07:30") && t.contains("Day")),
            "F3 HUD must show HH:MM and phase label, got: {texts:?}"
        );
    }
}
