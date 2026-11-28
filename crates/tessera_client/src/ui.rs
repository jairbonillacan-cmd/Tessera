use crate::brand::{colors, BrandTextures};
use crate::chat::{draw_chat_overlay, ChatState};
use crate::intro::draw_devand_intro;
use crate::inventory::{
    draw_block_icon, draw_inventory_overlay, InventoryAction, InventoryState, HOTBAR_SIZE,
};
use crate::keybind::{pretty_key_name, ControlAction};
use devand_core::config::{
    CloudQuality, FpsLimit, GameSettings, KeyBindings, Language, QualityPreset, ShaderQuality,
    ShadowQuality,
};
use devand_core::i18n::Strings;
use devand_core::time::FrameMetrics;
use devand_core::world_meta::WorldMeta;
use devand_core::{ENGINE_NAME, ENGINE_VERSION, GAME_NAME, STUDIO_DOMAIN, STUDIO_NAME};
use devand_render::cloud_layer_at_pos;
use tessera_sim::{TesseraSim, WORLD_MAX_Y, WORLD_MIN_Y};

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
    OptionsGraphics,
    OptionsControls,
}

#[derive(Debug, Clone)]
pub enum UiAction {
    IntroFinished,
    Play,
    Resume,
    SaveWorld,
    ResetWorld,
    SwitchWorld(WorldMeta),
    CreateWorld { name: String, seed: u64 },
    ReturnToMainMenu,
    SettingsChanged,
    ChatSubmitted(String),
    CloseInventory,
    SelectHotbarSlot(usize),
    UiClick,
    Quit,
}

/// Strictly enforces that `MainMenu` and `DevandIntro` (and `Paused`) NEVER render
/// gameplay HUD, F3 diagnostics, chat console, or inventory overlays — even when launched
/// with `--debug-hud` or returning from gameplay with F3 open.
#[inline]
pub fn allows_gameplay_overlays(screen: ScreenState) -> bool {
    matches!(screen, ScreenState::Playing)
}

pub struct ClientUiState {
    pub screen: ScreenState,
    pub after_intro_screen: ScreenState,
    pub intro_elapsed: f32,
    pub sub_panel: MenuSubPanel,
    pub listening_rebind: Option<ControlAction>,
    pub show_debug_hud: bool,
    pub hide_hud: bool,
    pub new_world_name: String,
    pub new_world_seed: String,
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
            listening_rebind: None,
            show_debug_hud,
            hide_hud: false,
            new_world_name: "New Flat World".to_string(),
            new_world_seed: "20261127".to_string(),
            toast_message: None,
        }
    }

    pub fn notify(&mut self, msg: impl Into<String>) {
        self.toast_message = Some((msg.into(), 3.0));
    }

    pub fn tick_timers(&mut self, dt: f32) {
        if self.screen == ScreenState::DevandIntro {
            self.intro_elapsed += dt;
        }
        if let Some((_, ttl)) = &mut self.toast_message {
            *ttl -= dt;
            if *ttl <= 0.0 {
                self.toast_message = None;
            }
        }
    }
}

pub fn configure_devand_egui_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = egui::Color32::from_rgba_unmultiplied(
        colors::BASALTO.r(),
        colors::BASALTO.g(),
        colors::BASALTO.b(),
        238,
    );
    visuals.panel_fill = egui::Color32::from_rgba_unmultiplied(
        colors::BASALTO.r(),
        colors::BASALTO.g(),
        colors::BASALTO.b(),
        232,
    );
    visuals.override_text_color = Some(colors::HUESO);
    visuals.window_stroke = egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT);
    visuals.widgets.noninteractive.bg_fill = colors::BASALTO;
    visuals.widgets.inactive.bg_fill = colors::PIZARRA;
    visuals.widgets.inactive.weak_bg_fill = colors::PIZARRA;
    visuals.widgets.hovered.bg_fill = colors::PIZARRA_LIGHT;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.2_f32, colors::PATINA);
    visuals.widgets.active.bg_fill = colors::PATINA;
    visuals.selection.bg_fill = egui::Color32::from_rgba_unmultiplied(
        colors::PATINA.r(),
        colors::PATINA.g(),
        colors::PATINA.b(),
        72,
    );
    visuals.selection.stroke = egui::Stroke::new(1.2_f32, colors::PATINA);
    ctx.set_visuals(visuals);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_client_ui(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    chat: &mut ChatState,
    inventory: &mut InventoryState,
    brand: &BrandTextures,
    settings: &mut GameSettings,
    sim: &TesseraSim,
    metrics: &FrameMetrics,
    elapsed_secs: f32,
) -> Vec<UiAction> {
    let mut actions = Vec::new();
    let strings = Strings::for_lang(settings.language);

    match ui_state.screen {
        ScreenState::DevandIntro => {
            if draw_devand_intro(ctx, brand, ui_state.intro_elapsed) {
                actions.push(UiAction::IntroFinished);
            }
            return actions;
        }
        ScreenState::MainMenu => {
            draw_main_menu(ctx, ui_state, brand, settings, sim, &strings, &mut actions);
        }
        ScreenState::Paused => {
            draw_pause_menu(ctx, ui_state, brand, settings, &strings, &mut actions);
        }
        ScreenState::Playing => {
            if allows_gameplay_overlays(ui_state.screen) {
                if !ui_state.hide_hud {
                    draw_gameplay_hud(
                        ctx,
                        sim,
                        inventory,
                        ui_state.show_debug_hud,
                        chat.open,
                        inventory.open,
                    );
                    if !inventory.open {
                        if let Some(submitted) = draw_chat_overlay(ctx, chat) {
                            actions.push(UiAction::ChatSubmitted(submitted));
                        }
                    }
                }
                if inventory.open {
                    for inv_action in draw_inventory_overlay(ctx, inventory, sim.selected_slot) {
                        match inv_action {
                            InventoryAction::Close => actions.push(UiAction::CloseInventory),
                            InventoryAction::SelectSlot(slot) => {
                                actions.push(UiAction::SelectHotbarSlot(slot));
                            }
                            InventoryAction::Equipped { slot, block } => {
                                actions.push(UiAction::SelectHotbarSlot(slot));
                                ui_state.notify(format!(
                                    "Slot {} ← {}",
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
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 18.0))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(
                        colors::BASALTO.r(),
                        colors::BASALTO.g(),
                        colors::BASALTO.b(),
                        238,
                    ))
                    .stroke(egui::Stroke::new(1.2_f32, colors::PATINA))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(16, 8))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(msg)
                                .size(13.5)
                                .strong()
                                .color(colors::HUESO),
                        );
                    });
            });
    }

    actions
}

fn draw_main_menu(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    brand: &BrandTextures,
    settings: &mut GameSettings,
    sim: &TesseraSim,
    strings: &Strings,
    actions: &mut Vec<UiAction>,
) {
    let screen_rect = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(
        egui::Rect::from_min_max(
            screen_rect.min,
            egui::pos2(screen_rect.min.x + 500.0, screen_rect.max.y),
        ),
        0.0,
        egui::Color32::from_rgba_unmultiplied(
            colors::BASALTO.r(),
            colors::BASALTO.g(),
            colors::BASALTO.b(),
            224,
        ),
    );
    painter.line_segment(
        [
            egui::pos2(screen_rect.min.x + 500.0, screen_rect.min.y),
            egui::pos2(screen_rect.min.x + 500.0, screen_rect.max.y),
        ],
        egui::Stroke::new(1.0_f32, colors::PIZARRA),
    );

    egui::Area::new(egui::Id::new("main_menu_panel"))
        .movable(false)
        .anchor(egui::Align2::LEFT_CENTER, egui::vec2(44.0, 0.0))
        .show(ctx, |ui| {
            ui.set_width(405.0);
            ui.vertical(|ui| {
                // Official Devand v2 Isologo badge
                if let Some((tex, [tw, th])) = &brand.devand_isologo {
                    let h = 15.0;
                    let w = h * (*tw / th.max(1.0));
                    ui.horizontal(|ui| {
                        ui.image(egui::load::SizedTexture::new(tex.id(), egui::vec2(w, h)));
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(format!("·  {STUDIO_DOMAIN}"))
                                .size(11.5)
                                .monospace()
                                .color(colors::BRONCE),
                        );
                    });
                } else {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}  ·  {}",
                            STUDIO_NAME.to_uppercase(),
                            STUDIO_DOMAIN
                        ))
                        .size(12.0)
                        .strong()
                        .color(colors::BRONCE),
                    );
                }
                ui.add_space(10.0);

                // Official Tessera v2 Horizontal Imagotipo (`T TESSERA`)
                if let Some((tex, [tw, th])) = &brand.tessera_imagotipo {
                    let w = 290.0;
                    let h = w * (*th / tw.max(1.0));
                    ui.image(egui::load::SizedTexture::new(tex.id(), egui::vec2(w, h)));
                } else {
                    ui.label(
                        egui::RichText::new(GAME_NAME.to_uppercase())
                            .size(46.0)
                            .strong()
                            .color(colors::HUESO),
                    );
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!(
                        "SURVIVE WHAT YOU AWAKEN  ·  {ENGINE_NAME} · Y {WORLD_MIN_Y}..={WORLD_MAX_Y}"
                    ))
                    .size(11.0)
                    .monospace()
                    .color(colors::PATINA),
                );
                ui.add_space(20.0);

                match ui_state.sub_panel {
                    MenuSubPanel::Home => {
                        egui::Frame::NONE
                            .fill(egui::Color32::from_rgba_unmultiplied(
                                colors::PIZARRA.r(),
                                colors::PIZARRA.g(),
                                colors::PIZARRA.b(),
                                210,
                            ))
                            .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT))
                            .corner_radius(4.0)
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.set_width(366.0);
                                ui.label(
                                    egui::RichText::new("ACTIVE WORLD")
                                        .size(10.5)
                                        .monospace()
                                        .color(colors::BRONCE),
                                );
                                ui.label(
                                    egui::RichText::new(&sim.world_meta.name)
                                        .size(16.0)
                                        .strong()
                                        .color(colors::HUESO),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Seed {} · Y {WORLD_MIN_Y}..={WORLD_MAX_Y} · {}",
                                        sim.world_meta.seed,
                                        if settings.vsync {
                                            "VSync".to_string()
                                        } else {
                                            settings.fps_limit.label()
                                        }
                                    ))
                                    .size(11.5)
                                    .monospace()
                                    .color(colors::HUESO_MUTED),
                                );
                            });

                        ui.add_space(16.0);

                        let play_btn = egui::Button::new(
                            egui::RichText::new(format!("▶  {}", strings.continue_game))
                                .size(17.5)
                                .strong()
                                .color(colors::BASALTO),
                        )
                        .fill(colors::PATINA)
                        .min_size(egui::vec2(394.0, 48.0))
                        .corner_radius(4.0);
                        if ui.add(play_btn).clicked() {
                            actions.push(UiAction::Play);
                        }

                        ui.add_space(10.0);
                        if menu_secondary_button(ui, strings.worlds).clicked() {
                            actions.push(UiAction::UiClick);
                            ui_state.sub_panel = MenuSubPanel::Worlds;
                        }
                        ui.add_space(8.0);
                        if menu_secondary_button(ui, "Graphics, Atmosphere & Audio").clicked() {
                            actions.push(UiAction::UiClick);
                            ui_state.sub_panel = MenuSubPanel::OptionsGraphics;
                        }
                        ui.add_space(8.0);
                        if menu_secondary_button(ui, "Controls & Keybindings").clicked() {
                            actions.push(UiAction::UiClick);
                            ui_state.sub_panel = MenuSubPanel::OptionsControls;
                        }
                        ui.add_space(8.0);
                        if menu_secondary_button(ui, strings.reset_world).clicked() {
                            actions.push(UiAction::ResetWorld);
                        }
                        ui.add_space(14.0);
                        if menu_danger_button(ui, strings.quit).clicked() {
                            actions.push(UiAction::Quit);
                        }
                    }
                    MenuSubPanel::Worlds => {
                        draw_worlds_panel(ui, ui_state, sim, actions);
                    }
                    MenuSubPanel::OptionsGraphics => {
                        draw_graphics_options_panel(ui, settings, actions, || {
                            ui_state.sub_panel = MenuSubPanel::Home;
                        });
                    }
                    MenuSubPanel::OptionsControls => {
                        draw_controls_panel(ui, ui_state, settings, actions);
                    }
                }
            });
        });
}

fn draw_worlds_panel(
    ui: &mut egui::Ui,
    ui_state: &mut ClientUiState,
    sim: &TesseraSim,
    actions: &mut Vec<UiAction>,
) {
    ui.label(
        egui::RichText::new("WORLDS (ZSTD DISK STORAGE)")
            .size(13.0)
            .strong()
            .color(egui::Color32::from_rgb(245, 158, 11)),
    );
    ui.add_space(8.0);

    egui::Frame::NONE
        .fill(egui::Color32::from_rgba_unmultiplied(18, 24, 36, 230))
        .corner_radius(8.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(374.0);
            ui.horizontal(|ui| {
                ui.label("Name:");
                ui.text_edit_singleline(&mut ui_state.new_world_name);
            });
            ui.horizontal(|ui| {
                ui.label("Seed: ");
                ui.text_edit_singleline(&mut ui_state.new_world_seed);
            });
            ui.add_space(6.0);
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("+ Create & Load Flat World")
                            .strong()
                            .color(egui::Color32::from_rgb(10, 22, 18)),
                    )
                    .fill(egui::Color32::from_rgb(16, 185, 129))
                    .min_size(egui::vec2(364.0, 32.0)),
                )
                .clicked()
            {
                let seed = ui_state.new_world_seed.trim().parse::<u64>().unwrap_or(20261127);
                actions.push(UiAction::CreateWorld {
                    name: ui_state.new_world_name.clone(),
                    seed,
                });
                ui_state.sub_panel = MenuSubPanel::Home;
            }
        });

    ui.add_space(10.0);
    egui::ScrollArea::vertical().max_height(210.0).show(ui, |ui| {
        for w in sim.list_available_worlds() {
            let active = w.id == sim.world_meta.id;
            egui::Frame::NONE
                .fill(if active {
                    egui::Color32::from_rgba_unmultiplied(30, 42, 62, 240)
                } else {
                    egui::Color32::from_rgba_unmultiplied(18, 24, 36, 220)
                })
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    if active {
                        egui::Color32::from_rgb(245, 158, 11)
                    } else {
                        egui::Color32::from_rgb(42, 52, 72)
                    },
                ))
                .corner_radius(6.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.set_width(370.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(&w.name).strong().color(egui::Color32::WHITE),
                            );
                            ui.label(
                                egui::RichText::new(format!("id: {} · seed {}", w.id, w.seed))
                                    .size(11.0)
                                    .color(egui::Color32::from_rgb(148, 163, 184)),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if active {
                                ui.label(
                                    egui::RichText::new("ACTIVE")
                                        .size(11.0)
                                        .strong()
                                        .color(egui::Color32::from_rgb(16, 185, 129)),
                                );
                            } else if ui.button("Load").clicked() {
                                actions.push(UiAction::SwitchWorld(w.clone()));
                                ui_state.sub_panel = MenuSubPanel::Home;
                            }
                        });
                    });
                });
            ui.add_space(5.0);
        }
    });

    ui.add_space(10.0);
    if menu_secondary_button(ui, "← Back").clicked() {
        actions.push(UiAction::UiClick);
        ui_state.sub_panel = MenuSubPanel::Home;
    }
}

fn draw_graphics_options_panel(
    ui: &mut egui::Ui,
    settings: &mut GameSettings,
    actions: &mut Vec<UiAction>,
    on_back: impl FnOnce(),
) {
    ui.label(
        egui::RichText::new("GRAPHICS, ATMOSPHERE & AUDIO")
            .size(13.0)
            .monospace()
            .strong()
            .color(colors::BRONCE),
    );
    ui.add_space(8.0);

    let mut changed = false;
    egui::Frame::NONE
        .fill(egui::Color32::from_rgba_unmultiplied(
            colors::BASALTO_DEEP.r(),
            colors::BASALTO_DEEP.g(),
            colors::BASALTO_DEEP.b(),
            238,
        ))
        .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT))
        .corner_radius(6.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(372.0);
            egui::ScrollArea::vertical().max_height(375.0).show(ui, |ui| {
                // 1. GRAPHICS QUALITY PRESETS & GRANULAR TIERS
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("QUALITY PRESET")
                            .size(10.5)
                            .monospace()
                            .strong()
                            .color(colors::PATINA),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let is_custom = settings.quality_preset == QualityPreset::Custom;
                        egui::Frame::NONE
                            .fill(colors::PIZARRA)
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                if is_custom {
                                    colors::BRONCE
                                } else {
                                    colors::PATINA
                                },
                            ))
                            .corner_radius(3.0)
                            .inner_margin(egui::Margin::symmetric(7, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(
                                        settings.quality_preset.label().to_uppercase(),
                                    )
                                    .size(9.5)
                                    .monospace()
                                    .strong()
                                    .color(if is_custom {
                                        colors::BRONCE
                                    } else {
                                        colors::PATINA
                                    }),
                                );
                            });
                    });
                });
                ui.add_space(5.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for &preset in QualityPreset::SELECTABLE {
                        let active = settings.quality_preset == preset;
                        let btn = egui::Button::new(
                            egui::RichText::new(preset.label())
                                .size(12.0)
                                .strong()
                                .color(if active { colors::BASALTO } else { colors::HUESO }),
                        )
                        .fill(if active {
                            colors::PATINA
                        } else {
                            colors::PIZARRA
                        })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if active {
                                colors::PATINA
                            } else {
                                colors::PIZARRA_LIGHT
                            },
                        ))
                        .min_size(egui::vec2(82.0, 26.0))
                        .corner_radius(4.0);
                        if ui.add(btn).clicked() {
                            settings.apply_quality_preset(preset);
                            actions.push(UiAction::UiClick);
                            changed = true;
                        }
                    }
                });

                ui.add_space(6.0);
                let mut custom_tweaked = false;

                ui.horizontal(|ui| {
                    ui.label("Shader Quality:");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        for &sq in ShaderQuality::ALL.iter().rev() {
                            if ui
                                .selectable_label(settings.shader_quality == sq, sq.label())
                                .clicked()
                            {
                                settings.shader_quality = sq;
                                custom_tweaked = true;
                                actions.push(UiAction::UiClick);
                            }
                        }
                    });
                });

                ui.horizontal(|ui| {
                    ui.label("Shadow Quality:");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("shadow_quality_combo")
                            .selected_text(settings.shadow_quality.label())
                            .width(142.0)
                            .show_ui(ui, |ui| {
                                for &sh in ShadowQuality::ALL {
                                    if ui
                                        .selectable_value(
                                            &mut settings.shadow_quality,
                                            sh,
                                            sh.label(),
                                        )
                                        .changed()
                                    {
                                        custom_tweaked = true;
                                    }
                                }
                            });
                    });
                });

                ui.horizontal(|ui| {
                    ui.label("Cloud Quality:");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        for &cq in CloudQuality::ALL.iter().rev() {
                            if ui
                                .selectable_label(settings.cloud_quality == cq, cq.label())
                                .clicked()
                            {
                                settings.cloud_quality = cq;
                                custom_tweaked = true;
                                actions.push(UiAction::UiClick);
                            }
                        }
                    });
                });

                if ui
                    .checkbox(&mut settings.bloom_enabled, "HDR Bloom Enabled")
                    .changed()
                {
                    custom_tweaked = true;
                }
                if ui
                    .add(
                        egui::Slider::new(&mut settings.render_distance, 4..=20)
                            .text("Render Distance (Chunks)"),
                    )
                    .changed()
                {
                    custom_tweaked = true;
                }

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                // 2. AUDIO
                ui.label(
                    egui::RichText::new("AUDIO")
                        .size(10.5)
                        .monospace()
                        .strong()
                        .color(colors::PATINA),
                );
                ui.add_space(4.0);
                changed |= ui
                    .checkbox(&mut settings.audio_muted, "Mute Audio")
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut settings.master_volume, 0.0..=1.0)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                            .text("Master Volume"),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut settings.sfx_volume, 0.0..=1.0)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                            .text("SFX Volume"),
                    )
                    .changed();

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                // 3. DISPLAY, CAMERA & ATMOSPHERE
                ui.label(
                    egui::RichText::new("DISPLAY & ATMOSPHERE")
                        .size(10.5)
                        .monospace()
                        .strong()
                        .color(colors::PATINA),
                );
                ui.add_space(4.0);

                changed |= ui
                    .checkbox(&mut settings.vsync, "VSync (uncheck to unlock Max FPS)")
                    .changed();

                ui.horizontal(|ui| {
                    ui.label("FPS Limit:");
                    egui::ComboBox::from_id_salt("fps_limit_combo")
                        .selected_text(settings.fps_limit.label())
                        .show_ui(ui, |ui| {
                            for &preset in FpsLimit::PRESETS {
                                if ui
                                    .selectable_value(
                                        &mut settings.fps_limit,
                                        preset,
                                        preset.label(),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                });

                ui.add_space(4.0);
                changed |= ui
                    .add(egui::Slider::new(&mut settings.fov_degrees, 60.0..=110.0).text("FOV"))
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut settings.mouse_sensitivity, 0.04..=0.45)
                            .text("Mouse Sensitivity"),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut settings.sun_elevation, -12.0..=82.0)
                            .text("Sun Elevation (°)"),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut settings.sun_azimuth, 0.0..=360.0)
                            .text("Sun Azimuth (°)"),
                    )
                    .changed();
                if ui
                    .add(
                        egui::Slider::new(&mut settings.god_rays_strength, 0.0..=1.5)
                            .text("Volumetric God Rays"),
                    )
                    .changed()
                {
                    custom_tweaked = true;
                }
                if ui
                    .add(
                        egui::Slider::new(&mut settings.cloud_shadow_strength, 0.0..=1.0)
                            .text("3D Cloud Shadows"),
                    )
                    .changed()
                {
                    custom_tweaked = true;
                }
                if settings.bloom_enabled
                    && ui
                        .add(
                            egui::Slider::new(&mut settings.bloom_strength, 0.0..=1.2)
                                .text("Bloom Strength"),
                        )
                        .changed()
                {
                    custom_tweaked = true;
                }
                changed |= ui
                    .checkbox(&mut settings.day_cycle_enabled, "Dynamic Day / Night Cycle")
                    .changed();
                if settings.day_cycle_enabled {
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut settings.day_cycle_speed, 0.2..=6.0)
                                .text("Day Cycle Speed"),
                        )
                        .changed();
                }
                ui.add_space(4.0);
                changed |= ui
                    .checkbox(&mut settings.head_bob, "Head-Bob Motion")
                    .changed();
                ui.horizontal(|ui| {
                    ui.label("Language:");
                    if ui
                        .selectable_label(settings.language == Language::En, "English")
                        .clicked()
                    {
                        settings.language = Language::En;
                        changed = true;
                    }
                    if ui
                        .selectable_label(settings.language == Language::Es, "Español")
                        .clicked()
                    {
                        settings.language = Language::Es;
                        changed = true;
                    }
                });

                if custom_tweaked {
                    settings.quality_preset = QualityPreset::Custom;
                    changed = true;
                }
            });
        });

    if changed {
        actions.push(UiAction::SettingsChanged);
    }

    ui.add_space(12.0);
    if menu_secondary_button(ui, "← Back").clicked() {
        actions.push(UiAction::UiClick);
        on_back();
    }
}

fn draw_controls_panel(
    ui: &mut egui::Ui,
    ui_state: &mut ClientUiState,
    settings: &mut GameSettings,
    actions: &mut Vec<UiAction>,
) {
    ui.label(
        egui::RichText::new("CONTROLS & KEYBINDINGS")
            .size(13.0)
            .monospace()
            .strong()
            .color(colors::BRONCE),
    );
    ui.label(
        egui::RichText::new("Click any key button and press a new key to rebind (ESC cancels).")
            .size(11.5)
            .color(colors::HUESO_MUTED),
    );
    ui.add_space(8.0);

    egui::Frame::NONE
        .fill(egui::Color32::from_rgba_unmultiplied(
            colors::BASALTO_DEEP.r(),
            colors::BASALTO_DEEP.g(),
            colors::BASALTO_DEEP.b(),
            238,
        ))
        .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT))
        .corner_radius(6.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(374.0);
            egui::ScrollArea::vertical().max_height(290.0).show(ui, |ui| {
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
                                .size(13.0)
                                .color(colors::HUESO),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let btn = egui::Button::new(
                                egui::RichText::new(key_label)
                                    .size(12.0)
                                    .monospace()
                                    .strong()
                                    .color(if listening {
                                        colors::BASALTO
                                    } else {
                                        colors::HUESO
                                    }),
                            )
                            .fill(if listening {
                                colors::PATINA
                            } else {
                                colors::PIZARRA
                            })
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                if listening {
                                    colors::PATINA
                                } else {
                                    colors::PIZARRA_LIGHT
                                },
                            ))
                            .min_size(egui::vec2(104.0, 26.0))
                            .corner_radius(4.0);
                            if ui.add(btn).clicked() {
                                actions.push(UiAction::UiClick);
                                ui_state.listening_rebind = Some(action);
                            }
                        });
                    });
                    ui.add_space(3.0);
                }

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("ESSENTIAL SHORTCUTS")
                        .size(10.5)
                        .monospace()
                        .strong()
                        .color(colors::PATINA),
                );
                ui.add_space(4.0);

                for (desc, keys) in [
                    ("Inventory (Alternate Key)", "I"),
                    ("Select Hotbar Slot", "1–9 / Wheel"),
                    ("Chat & Commands", "T / /"),
                    ("Swim Up / Dive Down", "Space / L-Shift"),
                    ("Pause / Close Modal", "ESC"),
                    ("Save Screenshot", "F2"),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(desc)
                                .size(12.5)
                                .color(colors::HUESO_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::Frame::NONE
                                .fill(colors::PIZARRA)
                                .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT))
                                .corner_radius(3.0)
                                .inner_margin(egui::Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(keys)
                                            .size(11.0)
                                            .monospace()
                                            .color(colors::BRONCE),
                                    );
                                });
                        });
                    });
                    ui.add_space(2.0);
                }
            });
        });

    ui.add_space(10.0);
    if ui
        .add(
            egui::Button::new(
                egui::RichText::new("Reset Controls to Defaults")
                    .size(13.5)
                    .color(colors::BRONCE),
            )
            .fill(colors::PIZARRA)
            .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT))
            .min_size(egui::vec2(394.0, 34.0))
            .corner_radius(4.0),
        )
        .clicked()
    {
        settings.keybindings = KeyBindings::default();
        ui_state.listening_rebind = None;
        actions.push(UiAction::UiClick);
        actions.push(UiAction::SettingsChanged);
    }

    ui.add_space(8.0);
    if menu_secondary_button(ui, "← Back").clicked() {
        actions.push(UiAction::UiClick);
        ui_state.listening_rebind = None;
        ui_state.sub_panel = MenuSubPanel::Home;
    }
}

fn draw_pause_menu(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    brand: &BrandTextures,
    settings: &mut GameSettings,
    strings: &Strings,
    actions: &mut Vec<UiAction>,
) {
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(
        ctx.screen_rect(),
        0.0,
        egui::Color32::from_rgba_unmultiplied(12, 16, 17, 178),
    );

    egui::Area::new(egui::Id::new("pause_menu"))
        .movable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(egui::Color32::from_rgba_unmultiplied(
                    colors::BASALTO.r(),
                    colors::BASALTO.g(),
                    colors::BASALTO.b(),
                    246,
                ))
                .stroke(egui::Stroke::new(1.2_f32, colors::PIZARRA_LIGHT))
                .corner_radius(8.0)
                .inner_margin(24.0)
                .show(ui, |ui| {
                    ui.set_width(396.0);
                    ui.vertical_centered(|ui| {
                        if let Some((tex, [tw, th])) = &brand.tessera_imagotipo {
                            let w = 210.0;
                            let h = w * (*th / tw.max(1.0));
                            ui.image(egui::load::SizedTexture::new(tex.id(), egui::vec2(w, h)));
                            ui.add_space(6.0);
                        }
                        ui.label(
                            egui::RichText::new("PAUSED")
                                .size(13.0)
                                .monospace()
                                .strong()
                                .color(colors::BRONCE),
                        );
                    });
                    ui.add_space(16.0);

                    match ui_state.sub_panel {
                        MenuSubPanel::OptionsGraphics => {
                            draw_graphics_options_panel(ui, settings, actions, || {
                                ui_state.sub_panel = MenuSubPanel::Home;
                            });
                            return;
                        }
                        MenuSubPanel::OptionsControls => {
                            draw_controls_panel(ui, ui_state, settings, actions);
                            return;
                        }
                        _ => {}
                    }

                    let resume_btn = egui::Button::new(
                        egui::RichText::new(strings.resume)
                            .size(16.0)
                            .strong()
                            .color(colors::BASALTO),
                    )
                    .fill(colors::PATINA)
                    .min_size(egui::vec2(394.0, 42.0))
                    .corner_radius(4.0);
                    if ui.add(resume_btn).clicked() {
                        actions.push(UiAction::Resume);
                    }
                    ui.add_space(8.0);
                    if menu_secondary_button(ui, "Graphics, Atmosphere & Audio").clicked() {
                        actions.push(UiAction::UiClick);
                        ui_state.sub_panel = MenuSubPanel::OptionsGraphics;
                    }
                    ui.add_space(8.0);
                    if menu_secondary_button(ui, "Controls & Keybindings").clicked() {
                        actions.push(UiAction::UiClick);
                        ui_state.sub_panel = MenuSubPanel::OptionsControls;
                    }
                    ui.add_space(8.0);
                    if menu_secondary_button(ui, "Save World Now").clicked() {
                        actions.push(UiAction::SaveWorld);
                    }
                    ui.add_space(8.0);
                    if menu_secondary_button(ui, strings.reset_world).clicked() {
                        actions.push(UiAction::ResetWorld);
                    }
                    ui.add_space(8.0);
                    if menu_secondary_button(ui, strings.save_and_menu).clicked() {
                        actions.push(UiAction::ReturnToMainMenu);
                    }
                    ui.add_space(12.0);
                    if menu_danger_button(ui, strings.quit).clicked() {
                        actions.push(UiAction::Quit);
                    }
                });
        });
}

fn draw_gameplay_hud(
    ctx: &egui::Context,
    sim: &TesseraSim,
    inventory: &InventoryState,
    debug_open: bool,
    chat_open: bool,
    inventory_open: bool,
) {
    let player = sim.player();
    let center = ctx.screen_rect().center();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("crosshair"),
    ));

    if player.camera_mode == devand_physics::CameraMode::FirstPerson
        && !chat_open
        && !inventory_open
    {
        let stroke =
            egui::Stroke::new(2.0_f32, egui::Color32::from_rgba_unmultiplied(245, 248, 255, 225));
        let shadow =
            egui::Stroke::new(4.0_f32, egui::Color32::from_rgba_unmultiplied(8, 10, 16, 140));
        let gap = 3.0;
        let len = 8.0;
        for s in [shadow, stroke] {
            painter.line_segment(
                [egui::pos2(center.x - len, center.y), egui::pos2(center.x - gap, center.y)],
                s,
            );
            painter.line_segment(
                [egui::pos2(center.x + gap, center.y), egui::pos2(center.x + len, center.y)],
                s,
            );
            painter.line_segment(
                [egui::pos2(center.x, center.y - len), egui::pos2(center.x, center.y - gap)],
                s,
            );
            painter.line_segment(
                [egui::pos2(center.x, center.y + gap), egui::pos2(center.x, center.y + len)],
                s,
            );
        }
    }

    if !debug_open
        && (player.flying
            || player.sneaking
            || player.in_water
            || player.eyes_underwater
            || player.camera_mode != devand_physics::CameraMode::FirstPerson)
    {
        egui::Area::new(egui::Id::new("movement_status_pill"))
            .movable(false)
            .anchor(egui::Align2::LEFT_TOP, egui::vec2(14.0, 14.0))
            .show(ctx, |ui| {
                let mut tags = vec![format!("Camera: {}", player.camera_mode.label())];
                if player.flying {
                    tags.push("FLYING [F]".to_string());
                } else if player.eyes_underwater {
                    tags.push("UNDERWATER".to_string());
                } else if player.in_water {
                    tags.push("SWIMMING".to_string());
                } else if player.sneaking {
                    tags.push("SNEAK (Edge Lock)".to_string());
                }
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(18, 24, 25, 215))
                    .stroke(egui::Stroke::new(1.0_f32, colors::PATINA))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(tags.join("  ·  "))
                                .size(12.0)
                                .strong()
                                .color(colors::HUESO),
                        );
                    });
            });
    }

    // Crisp top-right in-game version badge (`Tessera - <ENGINE_VERSION>`).
    // Strictly rendered ONLY during `ScreenState::Playing` and hidden while `F3` is open
    // so it never overlaps the right-side F3 tuning panel (which already displays the version).
    if !debug_open {
        egui::Area::new(egui::Id::new("in_game_version_badge"))
            .movable(false)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-14.0, 14.0))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(
                        colors::BASALTO.r(),
                        colors::BASALTO.g(),
                        colors::BASALTO.b(),
                        214,
                    ))
                    .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let (dot_rect, _) = ui.allocate_exact_size(
                                egui::vec2(10.0, 12.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                egui::Rect::from_center_size(
                                    egui::pos2(dot_rect.min.x + 2.5, dot_rect.center().y),
                                    egui::vec2(4.0, 4.0),
                                ),
                                1.0,
                                colors::PATINA,
                            );
                            ui.label(
                                egui::RichText::new(GAME_NAME)
                                    .size(11.5)
                                    .strong()
                                    .color(colors::HUESO),
                            );
                            ui.label(
                                egui::RichText::new(" - ")
                                    .size(11.5)
                                    .color(colors::HUESO_MUTED),
                            );
                            ui.label(
                                egui::RichText::new(ENGINE_VERSION)
                                    .size(11.5)
                                    .monospace()
                                    .color(colors::PATINA),
                            );
                        });
                    });
            });
    }

    // Hide the bottom gameplay hotbar while the Inventory modal is open (it renders its own 9-slot dock).
    if inventory_open {
        return;
    }

    let active_slot = sim.selected_slot.min(HOTBAR_SIZE - 1);
    let selected_block = inventory.selected_block(active_slot);
    egui::Area::new(egui::Id::new("hotbar"))
        .movable(false)
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -14.0))
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(selected_block.def().display_name)
                            .size(13.0)
                            .strong()
                            .color(colors::HUESO),
                    );
                    ui.label(
                        egui::RichText::new("  ·  [E] Inventory  ·  [F] Fly")
                            .size(10.5)
                            .monospace()
                            .color(colors::HUESO_MUTED),
                    );
                });
                ui.add_space(5.0);
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(18, 24, 25, 228))
                    .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(8, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for (i, &block) in inventory.hotbar.iter().enumerate() {
                                let active = i == active_slot;
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(48.0, 48.0),
                                    egui::Sense::hover(),
                                );
                                let p = ui.painter();
                                p.rect_filled(
                                    rect,
                                    3.0,
                                    if active {
                                        colors::PIZARRA
                                    } else {
                                        colors::BASALTO_DEEP
                                    },
                                );
                                p.rect_stroke(
                                    rect,
                                    3.0,
                                    egui::Stroke::new(
                                        if active { 2.0_f32 } else { 1.0_f32 },
                                        if active {
                                            colors::PATINA
                                        } else {
                                            colors::PIZARRA_LIGHT
                                        },
                                    ),
                                    egui::StrokeKind::Inside,
                                );

                                draw_block_icon(p, rect.shrink(11.0), block);

                                p.text(
                                    rect.left_top() + egui::vec2(5.0, 3.0),
                                    egui::Align2::LEFT_TOP,
                                    format!("{}", i + 1),
                                    egui::FontId::monospace(10.0),
                                    if active { colors::PATINA } else { colors::HUESO_MUTED },
                                );
                            }
                        });
                    });
            });
        });
}

/// Full Minecraft + Voxium-style F3 Diagnostic Screen:
/// - Left Column: FPS, 1% Low FPS, live 120-frame frametime sparkline graph, CPU/Sim ms,
///   GPU/Vulkan/Present Mode, chunk/triangle/draw/light stats, exact XYZ/Block/Chunk/Facing/Speed/Aimed block.
/// - Right Column: Live Atmosphere, Shadows, Clouds & Unlocked FPS controls.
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
        colors::PATINA
    } else if metrics.fps >= 60.0 {
        colors::BRONCE
    } else {
        colors::BRASA
    };

    // LEFT COLUMN: Complete Performance, Frametime Graph, Engine, World & Player Diagnostics
    egui::Area::new(egui::Id::new("f3_left_diagnostics"))
        .movable(false)
        .constrain(true)
        .anchor(egui::Align2::LEFT_TOP, egui::vec2(12.0, 12.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(egui::Color32::from_rgba_unmultiplied(15, 20, 21, 224))
                .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT))
                .corner_radius(4.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(376.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{GAME_NAME} {ENGINE_VERSION}  ·  {ENGINE_NAME}"
                            ))
                            .size(12.5)
                            .strong()
                            .color(colors::PATINA),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new("[F3]")
                                    .size(11.0)
                                    .monospace()
                                    .color(colors::BRONCE),
                            );
                        });
                    });

                    // Big live FPS & 1% Low banner
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{:.0} FPS", metrics.fps))
                                .size(22.0)
                                .strong()
                                .monospace()
                                .color(fps_color),
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.monospace(format!(
                                "1% Low: {:>5.0} FPS  |  Avg: {:.2} ms",
                                metrics.fps_1_percent_low, metrics.frame_ms
                            ));
                            ui.monospace(format!(
                                "Min: {:.2} ms  |  Peak: {:.2} ms  |  Sim: {:.2} ms",
                                metrics.min_frame_ms, metrics.peak_frame_ms, metrics.sim_ms
                            ));
                        });
                    });

                    // Live 120-frame Frametime Sparkline Graph
                    ui.add_space(4.0);
                    let (graph_rect, _) = ui.allocate_exact_size(
                        egui::vec2(368.0, 46.0),
                        egui::Sense::hover(),
                    );
                    let painter = ui.painter();
                    painter.rect_filled(
                        graph_rect,
                        2.0,
                        egui::Color32::from_rgba_unmultiplied(11, 15, 16, 232),
                    );
                    let max_ms = metrics.peak_frame_ms.clamp(16.7, 50.0);
                    // 60 FPS (16.67ms) & 144 FPS (6.94ms) reference guide lines
                    for (ref_ms, col) in [
                        (16.67f32, egui::Color32::from_rgba_unmultiplied(186, 156, 119, 85)),
                        (6.94f32, egui::Color32::from_rgba_unmultiplied(165, 217, 194, 90)),
                    ] {
                        let y = graph_rect.max.y - (ref_ms / max_ms).clamp(0.0, 1.0) * graph_rect.height();
                        painter.line_segment(
                            [egui::pos2(graph_rect.min.x, y), egui::pos2(graph_rect.max.x, y)],
                            egui::Stroke::new(1.0_f32, col),
                        );
                    }
                    let hist = metrics.frame_history();
                    if !hist.is_empty() {
                        let bar_w = graph_rect.width() / 120.0;
                        let start_idx = 120usize.saturating_sub(hist.len());
                        for (i, &ms) in hist.iter().enumerate() {
                            let h = (ms / max_ms).clamp(0.04, 1.0) * (graph_rect.height() - 2.0);
                            let x = graph_rect.min.x + ((start_idx + i) as f32) * bar_w;
                            let bar_col = if ms <= 8.4 {
                                colors::PATINA
                            } else if ms <= 16.7 {
                                colors::BRONCE
                            } else {
                                colors::BRASA
                            };
                            painter.rect_filled(
                                egui::Rect::from_min_max(
                                    egui::pos2(x, graph_rect.max.y - h),
                                    egui::pos2((x + bar_w - 0.5).max(x + 1.0), graph_rect.max.y),
                                ),
                                0.0,
                                bar_col,
                            );
                        }
                    }
                    ui.separator();

                    // GPU, Vulkan & Renderer stats
                    ui.monospace(format!(
                        "GPU: {} (Vulkan {})",
                        metrics.gpu_name, metrics.vulkan_version
                    ));
                    ui.monospace(format!(
                        "Display: {}x{}  |  {}",
                        metrics.swapchain_extent[0],
                        metrics.swapchain_extent[1],
                        metrics.present_mode
                    ));
                    ui.monospace("Pipeline: HDR 16F | 4x MSAA | PBR | Bloom | AgX");
                    ui.monospace(format!(
                        "Chunks: {} vis / {} loaded  |  Draws: {}",
                        metrics.visible_chunks, metrics.loaded_chunks, metrics.draw_calls
                    ));
                    ui.monospace(format!(
                        "Triangles: {:>8}  |  Point Lights: {}",
                        metrics.rendered_triangles, metrics.active_lights
                    ));
                    ui.monospace(format!(
                        "GPU: {:>5.2} ms  |  CPU: {:>5.2} ms  |  Sim: {:>4.2} ms",
                        metrics.gpu_ms, metrics.render_cpu_ms, metrics.sim_ms
                    ));
                    ui.separator();

                    // Spatial World & Player Telemetry
                    ui.monospace(format!(
                        "World: {} (Seed {} · Y {WORLD_MIN_Y}..={WORLD_MAX_Y})",
                        sim.world_meta.name, sim.world_meta.seed
                    ));
                    let cloud_zone = cloud_layer_at_pos(
                        player.pos + glam::Vec3::Y * player.eye_height,
                        elapsed_secs,
                    )
                    .map(|l| format!("INSIDE {}", l.name))
                    .unwrap_or_else(|| "Clear Sky".to_string());
                    ui.monospace(format!(
                        "Atmosphere: {cloud_zone}  |  Sky: {:.0}%",
                        sim.player_sky_light() * 100.0
                    ));
                    ui.monospace(format!(
                        "XYZ:   {:>7.2} / {:>6.2} / {:>7.2}",
                        player.pos.x, player.pos.y, player.pos.z
                    ));
                    ui.monospace(format!(
                        "Block: {:>4}, {:>3}, {:>4}  |  Chunk: {}, {}, {}",
                        block_pos.x, block_pos.y, block_pos.z,
                        chunk_pos.x, chunk_pos.y, chunk_pos.z
                    ));
                    ui.monospace(format!(
                        "Facing: {}  (Yaw {:>5.1}°  Pitch {:>5.1}°)",
                        player.cardinal_facing(),
                        player.yaw.to_degrees(),
                        player.pitch.to_degrees()
                    ));
                    ui.monospace(format!(
                        "Speed: {:>5.2} m/s  |  Vel Y: {:>5.2} m/s",
                        player.horiz_speed, player.vel.y
                    ));
                    ui.monospace(format!(
                        "State: {} · {} · {}{}",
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
                    ));
                    if let Some(hit) = sim.aimed_hit {
                        ui.monospace(format!(
                            "Target: {} ({},{},{})  Face ({},{},{})",
                            hit.block_id.def().key,
                            hit.block_pos.x,
                            hit.block_pos.y,
                            hit.block_pos.z,
                            hit.normal.x,
                            hit.normal.y,
                            hit.normal.z
                        ));
                    } else {
                        ui.monospace("Target: None");
                    }
                });
        });

    // RIGHT COLUMN: Live Atmosphere, Shadows, Clouds & Unlocked FPS Controls
    egui::Area::new(egui::Id::new("f3_right_tuning"))
        .movable(false)
        .constrain(true)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, 12.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(egui::Color32::from_rgba_unmultiplied(15, 20, 21, 224))
                .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT))
                .corner_radius(4.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(276.0);
                    ui.label(
                        egui::RichText::new("LIVE QUALITY, ATMOSPHERE & FPS")
                            .size(11.0)
                            .strong()
                            .color(colors::PATINA),
                    );
                    ui.add_space(4.0);
                    let mut changed = false;
                    let mut custom_tweaked = false;

                    // Quick Quality Preset switcher
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for &preset in QualityPreset::SELECTABLE {
                            let active = settings.quality_preset == preset;
                            let short = match preset {
                                QualityPreset::Low => "Low",
                                QualityPreset::Medium => "Med",
                                QualityPreset::High => "High",
                                QualityPreset::Ultra => "Ultra",
                                QualityPreset::Custom => "Custom",
                            };
                            let btn = egui::Button::new(
                                egui::RichText::new(short)
                                    .size(10.5)
                                    .strong()
                                    .color(if active { colors::BASALTO } else { colors::HUESO }),
                            )
                            .fill(if active {
                                colors::PATINA
                            } else {
                                colors::PIZARRA
                            })
                            .min_size(egui::vec2(52.0, 22.0))
                            .corner_radius(3.0);
                            if ui.add(btn).clicked() {
                                settings.apply_quality_preset(preset);
                                actions.push(UiAction::UiClick);
                                changed = true;
                            }
                        }
                        if settings.quality_preset == QualityPreset::Custom {
                            ui.label(
                                egui::RichText::new("CUSTOM")
                                    .size(9.5)
                                    .monospace()
                                    .color(colors::BRONCE),
                            );
                        }
                    });
                    ui.add_space(4.0);

                    changed |= ui
                        .add(
                            egui::Slider::new(&mut settings.sun_elevation, -12.0..=82.0)
                                .text("Sun Elev"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut settings.sun_azimuth, 0.0..=360.0)
                                .text("Sun Azim"),
                        )
                        .changed();
                    if ui
                        .add(
                            egui::Slider::new(&mut settings.god_rays_strength, 0.0..=1.5)
                                .text("God Rays"),
                        )
                        .changed()
                    {
                        custom_tweaked = true;
                    }
                    if ui
                        .add(
                            egui::Slider::new(&mut settings.cloud_shadow_strength, 0.0..=1.0)
                                .text("Cloud Shadow"),
                        )
                        .changed()
                    {
                        custom_tweaked = true;
                    }
                    if ui
                        .checkbox(&mut settings.bloom_enabled, "HDR Bloom")
                        .changed()
                    {
                        custom_tweaked = true;
                    }
                    if settings.bloom_enabled
                        && ui
                            .add(
                                egui::Slider::new(&mut settings.bloom_strength, 0.0..=1.2)
                                    .text("Bloom Amt"),
                            )
                            .changed()
                    {
                        custom_tweaked = true;
                    }
                    changed |= ui
                        .checkbox(&mut settings.day_cycle_enabled, "Day / Night Cycle")
                        .changed();
                    changed |= ui
                        .add(egui::Slider::new(&mut settings.fov_degrees, 60.0..=110.0).text("FOV"))
                        .changed();
                    if ui
                        .add(
                            egui::Slider::new(&mut settings.render_distance, 4..=20)
                                .text("Radius"),
                        )
                        .changed()
                    {
                        custom_tweaked = true;
                    }
                    if custom_tweaked {
                        settings.quality_preset = QualityPreset::Custom;
                        changed = true;
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        changed |= ui.checkbox(&mut settings.vsync, "VSync").changed();
                        if ui
                            .button(if settings.fps_limit == FpsLimit::Unlimited && !settings.vsync {
                                "Max FPS: ON"
                            } else {
                                "Unlock Max FPS"
                            })
                            .clicked()
                        {
                            settings.vsync = false;
                            settings.fps_limit = FpsLimit::Unlimited;
                            changed = true;
                        }
                    });
                    if changed {
                        actions.push(UiAction::SettingsChanged);
                    }
                });
        });
}

fn menu_secondary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .size(14.5)
                .color(colors::HUESO),
        )
        .fill(colors::PIZARRA)
        .min_size(egui::vec2(394.0, 38.0))
        .corner_radius(4.0),
    )
}

fn menu_danger_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .size(14.0)
                .color(colors::BRASA),
        )
        .fill(egui::Color32::from_rgb(42, 24, 22))
        .min_size(egui::vec2(394.0, 36.0))
        .corner_radius(4.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use devand_core::world_meta::WorldMeta;

    fn run_ui_frame(
        screen: ScreenState,
        show_debug_hud: bool,
        chat_open: bool,
        inventory_open: bool,
    ) -> egui::FullOutput {
        let tmp = std::env::temp_dir().join(format!("tessera_ui_test_{:?}", screen));
        let _ = std::fs::remove_dir_all(&tmp);
        let sim = TesseraSim::new(tmp.clone(), WorldMeta::default(), 2);
        let mut settings = GameSettings::default();
        let mut ui_state = ClientUiState::new(true, false, show_debug_hud);
        ui_state.screen = screen;
        let mut chat = ChatState::default();
        chat.open = chat_open;
        let mut inventory = InventoryState::default();
        inventory.open = inventory_open;
        let brand = BrandTextures::default();
        let metrics = FrameMetrics::default();

        let ctx = egui::Context::default();
        let mut raw_input = egui::RawInput::default();
        raw_input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 720.0),
        ));
        let output = ctx.run(raw_input, |ctx| {
            let _ = draw_client_ui(
                ctx,
                &mut ui_state,
                &mut chat,
                &mut inventory,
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

        // Even with --debug-hud + chat open + inventory open, MainMenu & DevandIntro
        // must produce ZERO F3 / hotbar / chat / inventory layers!
        for screen in [ScreenState::MainMenu, ScreenState::DevandIntro] {
            let ctx_check = run_ui_frame(screen, true, true, true);
            assert!(
                !ctx_check.shapes.is_empty(),
                "{screen:?} should still render its own screen UI"
            );
            // Verify zero gameplay area IDs exist by comparing with debug/chat/inv all OFF
            let clean = run_ui_frame(screen, false, false, false);
            assert_eq!(
                ctx_check.shapes.len(),
                clean.shapes.len(),
                "{screen:?} leaked F3/chat/inventory shapes when flags were true!"
            );
        }

        // In Playing, enabling debug HUD + inventory MUST emit additional overlay shapes
        let playing_plain = run_ui_frame(ScreenState::Playing, false, false, false);
        let playing_overlays = run_ui_frame(ScreenState::Playing, true, false, true);
        assert!(
            playing_overlays.shapes.len() > playing_plain.shapes.len(),
            "Playing screen should render F3 and Inventory overlays when toggled on"
        );
    }
}
