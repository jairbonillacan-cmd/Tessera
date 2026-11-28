use crate::intro::draw_devand_intro;
use crate::keybind::{pretty_key_name, ControlAction};
use devand_core::config::{FpsLimit, GameSettings, KeyBindings, Language};
use devand_core::i18n::Strings;
use devand_core::time::FrameMetrics;
use devand_core::world_meta::WorldMeta;
use devand_core::{ENGINE_NAME, ENGINE_VERSION, GAME_NAME, STUDIO_DOMAIN, STUDIO_NAME};
use devand_voxel::HOTBAR_BLOCKS;
use tessera_sim::TesseraSim;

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
    Quit,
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
    visuals.window_fill = egui::Color32::from_rgba_unmultiplied(10, 14, 22, 236);
    visuals.panel_fill = egui::Color32::from_rgba_unmultiplied(10, 14, 22, 230);
    visuals.override_text_color = Some(egui::Color32::from_rgb(228, 236, 248));
    visuals.window_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(44, 54, 74));
    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(20, 26, 38);
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(26, 34, 48);
    visuals.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(26, 34, 48);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(38, 48, 68);
    visuals.widgets.hovered.bg_stroke =
        egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(245, 158, 11));
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(16, 185, 129);
    visuals.selection.bg_fill = egui::Color32::from_rgba_unmultiplied(245, 158, 11, 70);
    visuals.selection.stroke = egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(245, 158, 11));
    ctx.set_visuals(visuals);
}

pub fn draw_client_ui(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    settings: &mut GameSettings,
    sim: &TesseraSim,
    metrics: &FrameMetrics,
) -> Vec<UiAction> {
    let mut actions = Vec::new();
    let strings = Strings::for_lang(settings.language);

    match ui_state.screen {
        ScreenState::DevandIntro => {
            if draw_devand_intro(ctx, ui_state.intro_elapsed) {
                actions.push(UiAction::IntroFinished);
            }
            return actions;
        }
        ScreenState::MainMenu => {
            draw_main_menu(ctx, ui_state, settings, sim, &strings, &mut actions);
        }
        ScreenState::Paused => {
            draw_pause_menu(ctx, ui_state, settings, &strings, &mut actions);
        }
        ScreenState::Playing => {
            if !ui_state.hide_hud {
                draw_gameplay_hud(ctx, sim, ui_state.show_debug_hud);
            }
        }
    }

    if ui_state.show_debug_hud {
        draw_voxium_debug_hud(ctx, settings, sim, metrics, &mut actions);
    }

    if let Some((msg, _)) = &ui_state.toast_message {
        egui::Area::new(egui::Id::new("toast_banner"))
            .movable(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 18.0))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(15, 22, 34, 235))
                    .stroke(egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(16, 185, 129)))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(16, 8))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(msg)
                                .size(14.0)
                                .strong()
                                .color(egui::Color32::from_rgb(235, 248, 242)),
                        );
                    });
            });
    }

    actions
}

fn draw_main_menu(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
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
        egui::Color32::from_rgba_unmultiplied(9, 12, 19, 212),
    );

    egui::Area::new(egui::Id::new("main_menu_panel"))
        .movable(false)
        .anchor(egui::Align2::LEFT_CENTER, egui::vec2(44.0, 0.0))
        .show(ctx, |ui| {
            ui.set_width(405.0);
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(format!("{}  ·  {}", STUDIO_NAME.to_uppercase(), STUDIO_DOMAIN))
                        .size(12.0)
                        .strong()
                        .color(egui::Color32::from_rgb(245, 158, 11)),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(GAME_NAME.to_uppercase())
                        .size(46.0)
                        .strong()
                        .color(egui::Color32::from_rgb(244, 247, 252)),
                );
                ui.label(
                    egui::RichText::new(format!("{ENGINE_NAME} {ENGINE_VERSION} · Vulkan 1.4 · 4× MSAA"))
                        .size(12.5)
                        .color(egui::Color32::from_rgb(148, 163, 184)),
                );
                ui.add_space(20.0);

                match ui_state.sub_panel {
                    MenuSubPanel::Home => {
                        egui::Frame::NONE
                            .fill(egui::Color32::from_rgba_unmultiplied(22, 29, 44, 220))
                            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(45, 58, 82)))
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.set_width(366.0);
                                ui.label(
                                    egui::RichText::new("ACTIVE WORLD")
                                        .size(10.5)
                                        .color(egui::Color32::from_rgb(148, 163, 184)),
                                );
                                ui.label(
                                    egui::RichText::new(&sim.world_meta.name)
                                        .size(16.0)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Woodland Playground · Seed {} · {}",
                                        sim.world_meta.seed,
                                        if settings.vsync {
                                            "VSync".to_string()
                                        } else {
                                            settings.fps_limit.label()
                                        }
                                    ))
                                    .size(12.0)
                                    .color(egui::Color32::from_rgb(160, 174, 196)),
                                );
                            });

                        ui.add_space(16.0);

                        let play_btn = egui::Button::new(
                            egui::RichText::new(format!("▶  {}", strings.continue_game))
                                .size(18.0)
                                .strong()
                                .color(egui::Color32::from_rgb(8, 22, 18)),
                        )
                        .fill(egui::Color32::from_rgb(16, 185, 129))
                        .min_size(egui::vec2(394.0, 48.0))
                        .corner_radius(8.0);
                        if ui.add(play_btn).clicked() {
                            actions.push(UiAction::Play);
                        }

                        ui.add_space(10.0);
                        if menu_secondary_button(ui, strings.worlds).clicked() {
                            ui_state.sub_panel = MenuSubPanel::Worlds;
                        }
                        ui.add_space(8.0);
                        if menu_secondary_button(ui, "Graphics & Atmosphere").clicked() {
                            ui_state.sub_panel = MenuSubPanel::OptionsGraphics;
                        }
                        ui.add_space(8.0);
                        if menu_secondary_button(ui, "Controls & Keybindings").clicked() {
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
        egui::RichText::new("GRAPHICS, PERFORMANCE & ATMOSPHERE")
            .size(13.0)
            .strong()
            .color(egui::Color32::from_rgb(245, 158, 11)),
    );
    ui.add_space(8.0);

    let mut changed = false;
    egui::Frame::NONE
        .fill(egui::Color32::from_rgba_unmultiplied(18, 24, 36, 238))
        .corner_radius(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(372.0);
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
                                .selectable_value(&mut settings.fps_limit, preset, preset.label())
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
                    egui::Slider::new(&mut settings.render_distance, 4..=16)
                        .text("Render Distance"),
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
            changed |= ui
                .add(
                    egui::Slider::new(&mut settings.god_rays_strength, 0.0..=1.5)
                        .text("Volumetric God Rays"),
                )
                .changed();
            changed |= ui
                .add(
                    egui::Slider::new(&mut settings.cloud_shadow_strength, 0.0..=1.0)
                        .text("3D Cloud Shadows"),
                )
                .changed();
            changed |= ui
                .add(
                    egui::Slider::new(&mut settings.bloom_strength, 0.0..=1.2)
                        .text("HDR Bloom"),
                )
                .changed();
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
            changed |= ui.checkbox(&mut settings.head_bob, "Head-Bob Motion").changed();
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
        });

    if changed {
        actions.push(UiAction::SettingsChanged);
    }

    ui.add_space(12.0);
    if menu_secondary_button(ui, "← Back").clicked() {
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
            .strong()
            .color(egui::Color32::from_rgb(245, 158, 11)),
    );
    ui.label(
        egui::RichText::new("Click any key button and press a new key to rebind (ESC cancels).")
            .size(11.5)
            .color(egui::Color32::from_rgb(148, 163, 184)),
    );
    ui.add_space(8.0);

    egui::Frame::NONE
        .fill(egui::Color32::from_rgba_unmultiplied(18, 24, 36, 238))
        .corner_radius(8.0)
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
                                .color(egui::Color32::from_rgb(224, 232, 242)),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let btn = egui::Button::new(
                                egui::RichText::new(key_label)
                                    .size(12.5)
                                    .strong()
                                    .color(if listening {
                                        egui::Color32::from_rgb(14, 18, 26)
                                    } else {
                                        egui::Color32::WHITE
                                    }),
                            )
                            .fill(if listening {
                                egui::Color32::from_rgb(245, 158, 11)
                            } else {
                                egui::Color32::from_rgb(32, 42, 60)
                            })
                            .min_size(egui::vec2(104.0, 26.0))
                            .corner_radius(5.0);
                            if ui.add(btn).clicked() {
                                ui_state.listening_rebind = Some(action);
                            }
                        });
                    });
                    ui.add_space(3.0);
                }
            });
        });

    ui.add_space(10.0);
    if ui
        .add(
            egui::Button::new(
                egui::RichText::new("Reset Controls to Defaults")
                    .size(13.5)
                    .color(egui::Color32::from_rgb(248, 224, 174)),
            )
            .fill(egui::Color32::from_rgb(44, 34, 20))
            .min_size(egui::vec2(394.0, 34.0))
            .corner_radius(8.0),
        )
        .clicked()
    {
        settings.keybindings = KeyBindings::default();
        ui_state.listening_rebind = None;
        actions.push(UiAction::SettingsChanged);
    }

    ui.add_space(8.0);
    if menu_secondary_button(ui, "← Back").clicked() {
        ui_state.listening_rebind = None;
        ui_state.sub_panel = MenuSubPanel::Home;
    }
}

fn draw_pause_menu(
    ctx: &egui::Context,
    ui_state: &mut ClientUiState,
    settings: &mut GameSettings,
    strings: &Strings,
    actions: &mut Vec<UiAction>,
) {
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(
        ctx.screen_rect(),
        0.0,
        egui::Color32::from_rgba_unmultiplied(6, 9, 15, 165),
    );

    egui::Area::new(egui::Id::new("pause_menu"))
        .movable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(egui::Color32::from_rgba_unmultiplied(14, 19, 29, 245))
                .stroke(egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(52, 66, 92)))
                .corner_radius(12.0)
                .inner_margin(24.0)
                .show(ui, |ui| {
                    ui.set_width(396.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("PAUSED")
                                .size(24.0)
                                .strong()
                                .color(egui::Color32::WHITE),
                        );
                        ui.label(
                            egui::RichText::new(format!("{STUDIO_NAME} · {GAME_NAME}"))
                                .size(12.0)
                                .color(egui::Color32::from_rgb(245, 158, 11)),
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
                            .color(egui::Color32::from_rgb(8, 22, 18)),
                    )
                    .fill(egui::Color32::from_rgb(16, 185, 129))
                    .min_size(egui::vec2(394.0, 42.0))
                    .corner_radius(8.0);
                    if ui.add(resume_btn).clicked() {
                        actions.push(UiAction::Resume);
                    }
                    ui.add_space(8.0);
                    if menu_secondary_button(ui, "Graphics & Atmosphere").clicked() {
                        ui_state.sub_panel = MenuSubPanel::OptionsGraphics;
                    }
                    ui.add_space(8.0);
                    if menu_secondary_button(ui, "Controls & Keybindings").clicked() {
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

fn draw_gameplay_hud(ctx: &egui::Context, sim: &TesseraSim, debug_open: bool) {
    let player = sim.player();
    let center = ctx.screen_rect().center();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("crosshair"),
    ));

    if player.camera_mode == devand_physics::CameraMode::FirstPerson {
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
            || player.camera_mode != devand_physics::CameraMode::FirstPerson)
    {
        egui::Area::new(egui::Id::new("movement_status_pill"))
            .movable(false)
            .anchor(egui::Align2::LEFT_TOP, egui::vec2(14.0, 14.0))
            .show(ctx, |ui| {
                let mut tags = vec![format!("Camera: {}", player.camera_mode.label())];
                if player.flying {
                    tags.push("FLYING".to_string());
                } else if player.sneaking {
                    tags.push("SNEAK (Edge Lock)".to_string());
                }
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(12, 16, 24, 200))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(245, 158, 11)))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(tags.join("  ·  "))
                                .size(12.0)
                                .strong()
                                .color(egui::Color32::from_rgb(248, 224, 174)),
                        );
                    });
            });
    }

    let selected_block = HOTBAR_BLOCKS[sim.selected_slot.min(HOTBAR_BLOCKS.len() - 1)];
    egui::Area::new(egui::Id::new("hotbar"))
        .movable(false)
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -16.0))
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(selected_block.def().display_name)
                        .size(13.0)
                        .strong()
                        .color(egui::Color32::from_rgb(246, 248, 252)),
                );
                ui.add_space(5.0);
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(11, 15, 22, 225))
                    .stroke(egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(46, 58, 80)))
                    .corner_radius(10.0)
                    .inner_margin(egui::Margin::symmetric(8, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for (i, block) in HOTBAR_BLOCKS.iter().enumerate() {
                                let def = block.def();
                                let active = i == sim.selected_slot;
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(48.0, 48.0),
                                    egui::Sense::hover(),
                                );
                                let p = ui.painter();
                                p.rect_filled(
                                    rect,
                                    6.0,
                                    if active {
                                        egui::Color32::from_rgb(34, 44, 62)
                                    } else {
                                        egui::Color32::from_rgb(18, 24, 34)
                                    },
                                );
                                p.rect_stroke(
                                    rect,
                                    6.0,
                                    egui::Stroke::new(
                                        if active { 2.2_f32 } else { 1.0_f32 },
                                        if active {
                                            egui::Color32::from_rgb(245, 158, 11)
                                        } else {
                                            egui::Color32::from_rgb(44, 54, 72)
                                        },
                                    ),
                                    egui::StrokeKind::Inside,
                                );

                                let swatch = rect.shrink(11.0);
                                let col = egui::Color32::from_rgb(
                                    def.hud_rgb[0],
                                    def.hud_rgb[1],
                                    def.hud_rgb[2],
                                );
                                if def.subvoxel {
                                    let stem = egui::Rect::from_min_max(
                                        egui::pos2(swatch.center().x - 3.0, swatch.center().y - 2.0),
                                        egui::pos2(swatch.center().x + 3.0, swatch.max.y),
                                    );
                                    p.rect_filled(stem, 1.0, egui::Color32::from_rgb(122, 84, 50));
                                    let leaf = egui::Rect::from_min_max(
                                        egui::pos2(swatch.min.x + 2.0, swatch.min.y + 1.0),
                                        egui::pos2(swatch.max.x - 2.0, swatch.center().y + 3.0),
                                    );
                                    p.rect_filled(leaf, 3.0, col);
                                } else {
                                    p.rect_filled(swatch, 3.0, col);
                                    if def.light_radius > 0.0 {
                                        p.rect_filled(
                                            swatch.shrink(5.0),
                                            2.0,
                                            egui::Color32::from_rgb(255, 242, 180),
                                        );
                                    }
                                }

                                p.text(
                                    rect.left_top() + egui::vec2(5.0, 3.0),
                                    egui::Align2::LEFT_TOP,
                                    format!("{}", i + 1),
                                    egui::FontId::monospace(10.0),
                                    egui::Color32::from_rgb(190, 202, 220),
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
        egui::Color32::from_rgb(52, 211, 153) // Emerald
    } else if metrics.fps >= 60.0 {
        egui::Color32::from_rgb(251, 191, 36) // Warm Amber
    } else {
        egui::Color32::from_rgb(248, 113, 113) // Coral
    };

    // LEFT COLUMN: Complete Performance, Frametime Graph, Engine, World & Player Diagnostics
    egui::Area::new(egui::Id::new("f3_left_diagnostics"))
        .movable(false)
        .constrain(true)
        .anchor(egui::Align2::LEFT_TOP, egui::vec2(12.0, 12.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(egui::Color32::from_rgba_unmultiplied(9, 13, 21, 218))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(46, 60, 84)))
                .corner_radius(8.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(372.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{GAME_NAME} {ENGINE_VERSION}  ·  {ENGINE_NAME}"
                            ))
                            .size(12.5)
                            .strong()
                            .color(egui::Color32::from_rgb(245, 158, 11)),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new("[F3]")
                                    .size(11.0)
                                    .monospace()
                                    .color(egui::Color32::from_rgb(148, 163, 184)),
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
                        egui::vec2(364.0, 46.0),
                        egui::Sense::hover(),
                    );
                    let painter = ui.painter();
                    painter.rect_filled(
                        graph_rect,
                        4.0,
                        egui::Color32::from_rgba_unmultiplied(6, 9, 15, 220),
                    );
                    let max_ms = metrics.peak_frame_ms.clamp(16.7, 50.0);
                    // 60 FPS (16.67ms) & 144 FPS (6.94ms) reference guide lines
                    for (ref_ms, col) in [
                        (16.67f32, egui::Color32::from_rgba_unmultiplied(245, 158, 11, 70)),
                        (6.94f32, egui::Color32::from_rgba_unmultiplied(16, 185, 129, 75)),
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
                                egui::Color32::from_rgb(16, 185, 129)
                            } else if ms <= 16.7 {
                                egui::Color32::from_rgb(245, 158, 11)
                            } else {
                                egui::Color32::from_rgb(239, 68, 68)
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
                        "World: {} (Seed {})",
                        sim.world_meta.name, sim.world_meta.seed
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
                        "State: {} · {} · {}",
                        if player.flying {
                            "Flying"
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
                        player.camera_mode.label()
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
                .fill(egui::Color32::from_rgba_unmultiplied(9, 13, 21, 218))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(46, 60, 84)))
                .corner_radius(8.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(276.0);
                    ui.label(
                        egui::RichText::new("LIVE ATMOSPHERE & FPS TUNING")
                            .size(11.0)
                            .strong()
                            .color(egui::Color32::from_rgb(16, 185, 129)),
                    );
                    ui.add_space(4.0);
                    let mut changed = false;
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
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut settings.god_rays_strength, 0.0..=1.5)
                                .text("God Rays"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut settings.cloud_shadow_strength, 0.0..=1.0)
                                .text("Cloud Shadow"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut settings.bloom_strength, 0.0..=1.2)
                                .text("HDR Bloom"),
                        )
                        .changed();
                    changed |= ui
                        .checkbox(&mut settings.day_cycle_enabled, "Day / Night Cycle")
                        .changed();
                    changed |= ui
                        .add(egui::Slider::new(&mut settings.fov_degrees, 60.0..=110.0).text("FOV"))
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut settings.render_distance, 4..=16)
                                .text("Radius"),
                        )
                        .changed();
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
                .size(15.0)
                .color(egui::Color32::from_rgb(226, 232, 240)),
        )
        .fill(egui::Color32::from_rgb(24, 32, 46))
        .min_size(egui::vec2(394.0, 38.0))
        .corner_radius(8.0),
    )
}

fn menu_danger_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .size(14.5)
                .color(egui::Color32::from_rgb(252, 165, 165)),
        )
        .fill(egui::Color32::from_rgb(44, 22, 28))
        .min_size(egui::vec2(394.0, 36.0))
        .corner_radius(8.0),
    )
}
