//! Minimalist Full-Freedom **Tessera v2 Skin Studio** (`Builder` + Live `64×64` `Paint` + `Saved`).
//!
//! Built strictly on [`crate::ui_theme`] (embedded IBM Plex typography, `6 px` rounded
//! smoked-obsidian panels, velvety horizontal scrims, calm custom pills/toggles/swatches, zero
//! default egui widgets, and zero unsupported Unicode glyphs). Every color change or pixel stroke
//! updates `canvas_rgba` in real time so the host can push
//! `TesseraRenderer::update_player_skin_rgba(64, 64, &rgba)` directly to GPU `uSkinTex`.

use crate::ui_theme;
use devand_core::config::{
    EyeColor, EyeStyle, FacialHairStyle, HairColor, HairStyle, HeadgearStyle, OutfitColor,
    OutfitStyle, PlayerSkinConfig, ScarfColor, SkinPreset, SkinTone,
};
use devand_render::skin::{
    build_player_skin_rgba, build_procedural_skin_rgba, extract_head_preview_rgba, load_skin_png,
    save_skin_png, SkinUvGuide, ARM_UV_GUIDES, HEAD_UV_GUIDES, LEG_UV_GUIDES, SKIN_SIZE,
    TORSO_UV_GUIDES,
};
use egui::epaint::{Mesh, Vertex};
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, CornerRadius, CursorIcon, Rect, Sense, Shape, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

const MAX_UNDO_HISTORY: usize = 64;
const MAX_RECENT_COLORS: usize = 10;
const SKIN_BYTE_LEN: usize = (SKIN_SIZE * SKIN_SIZE * 4) as usize;
const STUDIO_PANEL_MAX_W: f32 = 458.0;

/// Active workspace tab inside the left-docked Skin Studio panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkinStudioTab {
    #[default]
    Builder,
    Paint,
    Library,
}

impl SkinStudioTab {
    pub const ALL: &'static [Self] = &[Self::Builder, Self::Paint, Self::Library];

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn label(self) -> &'static str {
        match self {
            Self::Builder => "Builder",
            Self::Paint => "Paint",
            Self::Library => "Saved",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Builder => "Creador",
            Self::Paint => "Pintar",
            Self::Library => "Guardados",
        }
    }
}

/// Camera focus preset for the Live 3D Turntable Explorer preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TurntableCameraMode {
    #[default]
    FullBody,
    HeadCloseUp,
    BackView,
}

impl TurntableCameraMode {
    pub const ALL: &'static [Self] = &[Self::FullBody, Self::HeadCloseUp, Self::BackView];

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn label(self) -> &'static str {
        match self {
            Self::FullBody => "Body",
            Self::HeadCloseUp => "Face",
            Self::BackView => "Back",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::FullBody => "Cuerpo",
            Self::HeadCloseUp => "Rostro",
            Self::BackView => "Espalda",
        }
    }
}

/// Optional item held in the Explorer's hand on the Live 3D Turntable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TurntableHeldPreview {
    #[default]
    None,
    Stick,
    Lantern,
    Grass,
}

impl TurntableHeldPreview {
    pub const ALL: &'static [Self] = &[Self::None, Self::Stick, Self::Lantern, Self::Grass];

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Empty",
            Self::Stick => "Stick",
            Self::Lantern => "Lantern",
            Self::Grass => "Grass",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::None => "Mano",
            Self::Stick => "Palo",
            Self::Lantern => "Farol",
            Self::Grass => "Pasto",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BuilderCategory {
    #[default]
    Headgear,
    Hair,
    Beard,
    Eyes,
    Outfit,
    Details,
    Templates,
}

impl BuilderCategory {
    const ALL: &'static [Self] = &[
        Self::Templates,
        Self::Hair,
        Self::Beard,
        Self::Headgear,
        Self::Eyes,
        Self::Outfit,
        Self::Details,
    ];

    fn short_label(self) -> &'static str {
        match self {
            Self::Templates => "Base",
            Self::Hair => "Pelo",
            Self::Beard => "Barba",
            Self::Headgear => "Gafas",
            Self::Eyes => "Ojos",
            Self::Outfit => "Ropa",
            Self::Details => "Extra",
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Self::Templates => "ARQUETIPO BASE",
            Self::Hair => "CABEZA > CABELLO 3D",
            Self::Beard => "ROSTRO > BARBA Y BIGOTE",
            Self::Headgear => "CABEZA > ANTIPARRAS Y ACCESORIOS",
            Self::Eyes => "ROSTRO > EXPRESIÓN DE OJOS",
            Self::Outfit => "ATUENDO > ESTILO DE TÚNICA",
            Self::Details => "EQUIPO > DETALLES DEL EXPLORADOR",
        }
    }
}

/// Frame result returned by [`SkinStudioState::draw_skin_studio`] for the client host to act on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SkinStudioOutput {
    /// True when `PlayerSkinConfig` changed and should be persisted (and rebuilt if not custom-painted).
    pub config_changed: bool,
    /// True when `canvas_rgba` changed and should be pushed immediately via `update_player_skin_rgba`.
    pub live_rgba_changed: bool,
    /// True when the player clicked `Done` to leave the Skin Studio.
    pub close_requested: bool,
}

/// Free-RGB editable color zone inside the `Builder` tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ColorZone {
    #[default]
    Skin,
    Hair,
    Eyes,
    Shirt,
    Trim,
    Pants,
    Boots,
    Scarf,
}

impl ColorZone {
    const ALL: &'static [Self] = &[
        Self::Skin,
        Self::Hair,
        Self::Eyes,
        Self::Shirt,
        Self::Trim,
        Self::Pants,
        Self::Boots,
        Self::Scarf,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Skin => "Piel",
            Self::Hair => "Pelo",
            Self::Eyes => "Ojos",
            Self::Shirt => "Túnica",
            Self::Trim => "Adorno",
            Self::Pants => "Pantalón",
            Self::Boots => "Botas",
            Self::Scarf => "Capa",
        }
    }

    fn get_rgb(self, cfg: &PlayerSkinConfig) -> [u8; 3] {
        match self {
            Self::Skin => cfg.skin_rgb,
            Self::Hair => cfg.hair_rgb,
            Self::Eyes => cfg.eye_rgb,
            Self::Shirt => cfg.shirt_rgb,
            Self::Trim => cfg.trim_rgb,
            Self::Pants => cfg.pants_rgb,
            Self::Boots => cfg.boots_rgb,
            Self::Scarf => cfg.scarf_rgb,
        }
    }

    fn set_rgb(self, cfg: &mut PlayerSkinConfig, rgb: [u8; 3]) {
        match self {
            Self::Skin => cfg.skin_rgb = rgb,
            Self::Hair => cfg.hair_rgb = rgb,
            Self::Eyes => cfg.eye_rgb = rgb,
            Self::Shirt => cfg.shirt_rgb = rgb,
            Self::Trim => cfg.trim_rgb = rgb,
            Self::Pants => cfg.pants_rgb = rgb,
            Self::Boots => cfg.boots_rgb = rgb,
            Self::Scarf => {
                cfg.scarf_rgb = rgb;
                cfg.show_scarf = true;
            }
        }
        cfg.preset = SkinPreset::Custom;
        cfg.custom_skin_path.clear();
        cfg.active_skin_name.clear();
    }
}

/// Zoomable region of the `64×64` pixel-art skin sheet in the `Paint` tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaintRegion {
    #[default]
    Head,
    Torso,
    Arms,
    Legs,
    Full,
}

impl PaintRegion {
    const ALL: &'static [Self] = &[Self::Head, Self::Torso, Self::Arms, Self::Legs, Self::Full];

    fn label(self) -> &'static str {
        match self {
            Self::Head => "Head",
            Self::Torso => "Torso",
            Self::Arms => "Arms",
            Self::Legs => "Legs",
            Self::Full => "Full",
        }
    }

    /// Returns `(x0, y0, width, height)` in `64×64` texel coordinates.
    pub fn bounds(self) -> (u32, u32, u32, u32) {
        match self {
            Self::Head => (0, 0, 32, 16),
            Self::Torso => (16, 16, 24, 16),
            Self::Arms => (40, 16, 16, 16),
            Self::Legs => (0, 16, 16, 16),
            Self::Full => (0, 0, 64, 64),
        }
    }

    fn guides(self) -> &'static [SkinUvGuide] {
        match self {
            Self::Head => HEAD_UV_GUIDES,
            Self::Torso => TORSO_UV_GUIDES,
            Self::Arms => ARM_UV_GUIDES,
            Self::Legs => LEG_UV_GUIDES,
            Self::Full => &[],
        }
    }
}

/// Active brush tool inside the `64×64` Pixel Painter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaintTool {
    #[default]
    Pencil,
    Fill,
    Dropper,
    Shade,
    Lighten,
    Eraser,
}

impl PaintTool {
    const ALL: &'static [Self] = &[
        Self::Pencil,
        Self::Fill,
        Self::Dropper,
        Self::Shade,
        Self::Lighten,
        Self::Eraser,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Pencil => "Pencil",
            Self::Fill => "Fill",
            Self::Dropper => "Dropper",
            Self::Shade => "Shade",
            Self::Lighten => "Light",
            Self::Eraser => "Erase",
        }
    }
}

/// Cached saved skin entry discovered inside `config/skins/*.png`.
struct SavedSkinEntry {
    name: String,
    path: PathBuf,
    thumb_rgba: Vec<u8>,
    thumb_tex: Option<TextureHandle>,
}

/// Persistent interactive state for the Full-Freedom **Tessera v2 Skin Studio**.
pub struct SkinStudioState {
    pub active_tab: SkinStudioTab,
    pub camera_mode: TurntableCameraMode,
    pub held_preview: TurntableHeldPreview,
    pub turntable_yaw: f32,
    pub auto_spin: bool,
    /// Live `64×64` RGBA8 pixel buffer (`16,384` bytes) pushed directly to GPU `uSkinTex`.
    pub canvas_rgba: Vec<u8>,
    /// True once the user has painted custom pixels or loaded a custom PNG onto the canvas.
    pub has_custom_paint: bool,

    base_procedural_rgba: Vec<u8>,
    undo_stack: Vec<Vec<u8>>,
    redo_stack: Vec<Vec<u8>>,

    // Builder state
    builder_category: BuilderCategory,
    color_zone: ColorZone,
    builder_hsv: [f32; 3],
    builder_hex: String,
    randomize_counter: u64,

    // Pixel Painter state
    pub paint_region: PaintRegion,
    pub paint_tool: PaintTool,
    pub brush_size: u8,
    pub mirror_x: bool,
    show_grid: bool,
    show_guides: bool,
    pub paint_rgb: [u8; 3],
    paint_hsv: [f32; 3],
    paint_hex: String,
    recent_colors: Vec<[u8; 3]>,
    stroke_active: bool,
    last_paint_px: Option<(i32, i32)>,
    canvas_tex: Option<TextureHandle>,
    canvas_tex_dirty: bool,

    // Saved Library state
    saved_skins: Vec<SavedSkinEntry>,
    library_loaded: bool,
    save_name_input: String,
    import_path_input: String,
    status_message: Option<(String, bool)>,
}

impl SkinStudioState {
    /// Creates a new Skin Studio synced to `initial_cfg`.
    pub fn new(initial_cfg: &PlayerSkinConfig) -> Self {
        let (_, _, rgba) = build_player_skin_rgba(initial_cfg);
        let procedural = build_procedural_skin_rgba(initial_cfg);
        let init_zone_rgb = ColorZone::Skin.get_rgb(initial_cfg);
        let default_paint_rgb = [165, 217, 194];
        let save_name = if !initial_cfg.active_skin_name.trim().is_empty() {
            initial_cfg.active_skin_name.clone()
        } else {
            "my_explorer".to_string()
        };

        Self {
            active_tab: SkinStudioTab::Builder,
            camera_mode: TurntableCameraMode::FullBody,
            held_preview: TurntableHeldPreview::None,
            turntable_yaw: 0.24,
            auto_spin: true,
            canvas_rgba: ensure_64x64_rgba(rgba),
            has_custom_paint: !initial_cfg.custom_skin_path.trim().is_empty(),
            base_procedural_rgba: ensure_64x64_rgba(procedural),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            builder_category: BuilderCategory::Headgear,
            color_zone: ColorZone::Skin,
            builder_hsv: rgb_to_hsv(init_zone_rgb),
            builder_hex: format_hex(init_zone_rgb),
            randomize_counter: 1,
            paint_region: PaintRegion::Head,
            paint_tool: PaintTool::Pencil,
            brush_size: 1,
            mirror_x: true,
            show_grid: true,
            show_guides: true,
            paint_rgb: default_paint_rgb,
            paint_hsv: rgb_to_hsv(default_paint_rgb),
            paint_hex: format_hex(default_paint_rgb),
            recent_colors: vec![
                [165, 217, 194], // Patina
                [186, 156, 119], // Bronce
                [239, 150, 111], // Brasa
                [241, 233, 214], // Hueso
                [35, 46, 48],    // Pizarra
                [16, 22, 24],    // Basalto
                [104, 66, 44],   // Chestnut
                [235, 198, 168], // Warm Fair
                [58, 112, 188],  // Cobalt
                [214, 148, 48],  // Amber Gold
            ],
            stroke_active: false,
            last_paint_px: None,
            canvas_tex: None,
            canvas_tex_dirty: true,
            saved_skins: Vec::new(),
            library_loaded: false,
            save_name_input: save_name,
            import_path_input: String::new(),
            status_message: None,
        }
    }

    /// Rebuilds `canvas_rgba` directly from `cfg` (loading `custom_skin_path` if valid,
    /// otherwise synthesizing the procedural skin) and syncs picker state cleanly.
    pub fn sync_from_config(&mut self, cfg: &PlayerSkinConfig) {
        let (_, _, rgba) = build_player_skin_rgba(cfg);
        self.canvas_rgba = ensure_64x64_rgba(rgba);
        self.base_procedural_rgba = ensure_64x64_rgba(build_procedural_skin_rgba(cfg));
        self.has_custom_paint = !cfg.custom_skin_path.trim().is_empty();
        self.canvas_tex_dirty = true;
        let zone_rgb = self.color_zone.get_rgb(cfg);
        self.builder_hsv = rgb_to_hsv(zone_rgb);
        self.builder_hex = format_hex(zone_rgb);
    }

    /// Paints a subtle warm explorer cheek mark and collar detail onto `canvas_rgba`
    /// and focuses the `Paint` tab + `HeadCloseUp` view (for `--open-skin-painter` showcase).
    pub fn apply_demo_paint_mark(&mut self) {
        self.active_tab = SkinStudioTab::Paint;
        self.paint_region = PaintRegion::Head;
        self.camera_mode = TurntableCameraMode::HeadCloseUp;
        self.auto_spin = false;
        self.turntable_yaw = 0.24;
        self.push_undo_snapshot();
        // Warm explorer cheek accent on right cheekbone inside HEAD_FRONT (8..16, 8..16)
        self.set_px_rgba(10, 12, [214, 136, 98, 255]);
        self.set_px_rgba(10, 13, [186, 156, 119, 255]);
        // Subtle bronze & patina neckline accent on TORSO_FRONT (20..28, 20..32)
        self.set_px_rgba(23, 21, [186, 156, 119, 255]);
        self.set_px_rgba(24, 21, [165, 217, 194, 255]);
        self.has_custom_paint = true;
        self.canvas_tex_dirty = true;
    }

    /// Renders the left-docked Hytale-inspired Tessera Customizer panel + top-right quick preset
    /// chip + floating bottom-center 3D Turntable bar.
    pub fn draw_skin_studio(
        &mut self,
        ctx: &egui::Context,
        skin: &mut PlayerSkinConfig,
    ) -> SkinStudioOutput {
        let mut out = SkinStudioOutput::default();
        let screen = ctx.screen_rect();

        // Velvety horizontal scrim fading smoothly into the sunlit live 3D Explorer
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        let panel_w = STUDIO_PANEL_MAX_W.min((screen.width() * 0.43).max(368.0));
        ui_theme::paint_horizontal_scrim(&bg_painter, screen, panel_w * 0.92, 185.0, 224);

        let top_bar_offset = 66.0;
        let panel_margin = 16.0;
        let panel_h = (screen.height() - top_bar_offset - panel_margin).max(430.0);
        let panel_rect = Rect::from_min_size(
            pos2(screen.min.x + panel_margin, screen.min.y + top_bar_offset),
            vec2(panel_w, panel_h),
        );
        ui_theme::paint_chamfered_panel(
            &bg_painter,
            panel_rect,
            6.0,
            Color32::from_rgba_unmultiplied(15, 22, 30, 236),
            Color32::from_rgba_unmultiplied(245, 200, 102, 58),
            Some(Color32::from_rgb(245, 200, 102)),
        );

        let content_pad = 14.0;
        let content_w = (panel_w - content_pad * 2.0).max(320.0);
        let inner_h = (panel_h - content_pad * 2.0).max(380.0);

        // Keyboard Undo/Redo shortcuts in Paint tab when no text input is focused
        if self.active_tab == SkinStudioTab::Paint && !ctx.wants_keyboard_input() {
            let (want_undo, want_redo) = ctx.input(|i| {
                let cmd = i.modifiers.command || i.modifiers.ctrl;
                let undo = cmd && i.key_pressed(egui::Key::Z) && !i.modifiers.shift;
                let redo = cmd
                    && (i.key_pressed(egui::Key::Y)
                        || (i.key_pressed(egui::Key::Z) && i.modifiers.shift));
                (undo, redo)
            });
            if want_undo && self.undo() {
                out.live_rgba_changed = true;
            } else if want_redo && self.redo() {
                out.live_rgba_changed = true;
            }
        }

        egui::Area::new(egui::Id::new("tessera_skin_studio_panel"))
            .movable(false)
            .fixed_pos(panel_rect.min + vec2(content_pad, content_pad))
            .show(ctx, |ui| {
                ui.set_width(content_w);
                ui.set_max_height(inner_h);

                // 1. Clean Top Header: "MI EXPLORADOR" + Segmented Tabs
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("MI EXPLORADOR")
                            .font(ui_theme::font_semibold(14.0))
                            .color(Color32::from_rgb(245, 200, 102)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        for &tab in SkinStudioTab::ALL.iter().rev() {
                            if ui_theme::pill_tab(ui, tab.label_es(), self.active_tab == tab)
                                .clicked()
                            {
                                if tab == SkinStudioTab::Library {
                                    self.refresh_library(&PlayerSkinConfig::skins_dir());
                                }
                                self.active_tab = tab;
                            }
                        }
                    });
                });

                ui.add_space(6.0);
                let (div_rect, _) =
                    ui.allocate_exact_size(vec2(content_w, 3.0), Sense::hover());
                ui_theme::paint_incision_divider(
                    ui.painter(),
                    div_rect,
                    Color32::from_rgb(245, 200, 102),
                );
                ui.add_space(6.0);

                // 2. Main Tab Workspace
                let scroll_h = (inner_h - 42.0).max(240.0);
                egui::ScrollArea::vertical()
                    .id_salt(("skin_studio_scroll", self.active_tab as u8))
                    .max_height(scroll_h)
                    .show(ui, |ui| {
                        ui.set_width(content_w - 6.0);
                        match self.active_tab {
                            SkinStudioTab::Builder => {
                                self.draw_builder_tab(ui, skin, &mut out);
                            }
                            SkinStudioTab::Paint => {
                                self.draw_paint_tab(ui, ctx, skin, &mut out);
                            }
                            SkinStudioTab::Library => {
                                self.draw_library_tab(ui, ctx, skin, &mut out);
                            }
                        }
                    });
            });

        // 3. Quick Preset Switcher pill docked top-right beside the 3D Explorer
        egui::Area::new(egui::Id::new("tessera_skin_preset_chip"))
            .movable(false)
            .anchor(Align2::RIGHT_TOP, vec2(-22.0, 68.0))
            .show(ctx, |ui| {
                let resp = egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                egui::RichText::new("PREAJUSTE")
                                    .font(ui_theme::font_mono(10.0))
                                    .color(ui_theme::HUESO_DIM),
                            );
                            let idx = SkinPreset::SELECTABLE
                                .iter()
                                .position(|&p| p == skin.preset);
                            if ui_theme::action_button(ui, "◀", false, vec2(24.0, 24.0)).clicked() {
                                let cur = idx.unwrap_or(0);
                                let prev = (cur + SkinPreset::SELECTABLE.len() - 1)
                                    % SkinPreset::SELECTABLE.len();
                                skin.apply_preset(SkinPreset::SELECTABLE[prev]);
                                self.sync_from_config(skin);
                                out.config_changed = true;
                                out.live_rgba_changed = true;
                            }
                            ui.label(
                                egui::RichText::new(skin.preset.label())
                                    .font(ui_theme::font_semibold(12.5))
                                    .color(ui_theme::HUESO),
                            );
                            if ui_theme::action_button(ui, "▶", false, vec2(24.0, 24.0)).clicked() {
                                let cur = idx.unwrap_or(0);
                                let next = (cur + 1) % SkinPreset::SELECTABLE.len();
                                skin.apply_preset(SkinPreset::SELECTABLE[next]);
                                self.sync_from_config(skin);
                                out.config_changed = true;
                                out.live_rgba_changed = true;
                            }
                        });
                    });
                let bg = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Background,
                    egui::Id::new("tessera_skin_preset_chip_bg"),
                ));
                ui_theme::paint_chamfered_panel(
                    &bg,
                    resp.response.rect,
                    6.0,
                    Color32::from_rgba_unmultiplied(15, 22, 30, 224),
                    ui_theme::BORDER_SUBTLE,
                    None,
                );
            });

        // 4. Floating Bottom-Right 3D Turntable + Save / Reset / Randomize Action Bar
        self.draw_turntable_hud_strip(ctx, skin, &mut out);

        out
    }

    // ========================================================================
    // TAB 1: HYTALE-INSPIRED CATEGORY BUILDER + CIRCULAR COLOR SWATCHES
    // ========================================================================

    fn draw_builder_tab(
        &mut self,
        ui: &mut Ui,
        skin: &mut PlayerSkinConfig,
        out: &mut SkinStudioOutput,
    ) {
        let w = ui.available_width();
        let rail_w = 68.0_f32;
        let gap = 10.0_f32;
        let body_w = (w - rail_w - gap).max(220.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left Vertical Category Rail (Preajustes, Pelo, Barba, Gafas, Ojos, Ropa, Extra)
            ui.allocate_ui_with_layout(
                vec2(rail_w, 292.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for &cat in BuilderCategory::ALL {
                        let active = self.builder_category == cat;
                        let (r, resp) = ui.allocate_exact_size(vec2(rail_w, 36.0), Sense::click());
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if ui.is_rect_visible(r) {
                            let fill = if active {
                                Color32::from_rgba_unmultiplied(245, 200, 102, 28)
                            } else if resp.hovered() {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 16)
                            } else {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 6)
                            };
                            let border = if active {
                                Color32::from_rgb(245, 200, 102)
                            } else {
                                ui_theme::BORDER_SUBTLE
                            };
                            ui.painter().rect_filled(r, CornerRadius::same(5), fill);
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(5),
                                Stroke::new(if active { 1.3_f32 } else { 1.0_f32 }, border),
                                StrokeKind::Inside,
                            );
                            if active {
                                let bar = Rect::from_min_max(
                                    r.min + vec2(1.0, 6.0),
                                    pos2(r.min.x + 4.0, r.max.y - 6.0),
                                );
                                ui.painter().rect_filled(
                                    bar,
                                    CornerRadius::same(2),
                                    Color32::from_rgb(245, 200, 102),
                                );
                            }
                            ui.painter().text(
                                r.center() + vec2(if active { 2.0 } else { 0.0 }, 0.0),
                                Align2::CENTER_CENTER,
                                cat.short_label(),
                                if active {
                                    ui_theme::font_semibold(11.5)
                                } else {
                                    ui_theme::font_regular(11.5)
                                },
                                if active {
                                    Color32::from_rgb(245, 200, 102)
                                } else {
                                    ui_theme::HUESO_DIM
                                },
                            );
                        }
                        if resp.clicked() {
                            self.builder_category = cat;
                        }
                    }
                },
            );

            // Right Style Tiles Area + Pinned Color Section
            ui.vertical(|ui| {
                ui.set_width(body_w);
                draw_section_heading(ui, self.builder_category.heading());
                ui.add_space(5.0);

                let cols = 3_usize;
                let t_gap = 6.0_f32;
                let tile_w = ((body_w - t_gap * (cols as f32 - 1.0)) / cols as f32).max(64.0);
                let tile_h = 54.0_f32;

                match self.builder_category {
                    BuilderCategory::Templates => {
                        for row in SkinPreset::SELECTABLE.chunks(2) {
                            let chip_w = ((body_w - 6.0) * 0.5).max(110.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                for &preset in row {
                                    let active = skin.preset == preset && !self.has_custom_paint;
                                    if draw_template_chip(
                                        ui,
                                        preset.label(),
                                        preset.rgb(),
                                        active,
                                        chip_w,
                                    )
                                    .clicked()
                                    {
                                        skin.apply_preset(preset);
                                        self.sync_from_config(skin);
                                        out.config_changed = true;
                                        out.live_rgba_changed = true;
                                    }
                                }
                            });
                            ui.add_space(4.0);
                        }
                    }
                    BuilderCategory::Hair => {
                        for row in HairStyle::ALL.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = t_gap;
                                for &style in row {
                                    let active = skin.hair_style == style;
                                    let accent = skin.hair_rgb;
                                    if draw_style_tile(
                                        ui,
                                        style.label(),
                                        style == HairStyle::None,
                                        accent,
                                        active,
                                        vec2(tile_w, tile_h),
                                    )
                                    .clicked()
                                    {
                                        skin.hair_style = style;
                                        skin.preset = SkinPreset::Custom;
                                        skin.custom_skin_path.clear();
                                        self.rebuild_procedural_canvas(skin);
                                        out.config_changed = true;
                                        out.live_rgba_changed = true;
                                    }
                                }
                            });
                            ui.add_space(5.0);
                        }
                    }
                    BuilderCategory::Beard => {
                        for row in FacialHairStyle::ALL.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = t_gap;
                                for &style in row {
                                    let active = skin.facial_hair == style;
                                    if draw_style_tile(
                                        ui,
                                        style.label_es(),
                                        style == FacialHairStyle::None,
                                        skin.hair_rgb,
                                        active,
                                        vec2(tile_w, tile_h),
                                    )
                                    .clicked()
                                    {
                                        skin.facial_hair = style;
                                        skin.preset = SkinPreset::Custom;
                                        skin.custom_skin_path.clear();
                                        self.rebuild_procedural_canvas(skin);
                                        out.config_changed = true;
                                        out.live_rgba_changed = true;
                                    }
                                }
                            });
                            ui.add_space(5.0);
                        }
                    }
                    BuilderCategory::Headgear => {
                        for row in HeadgearStyle::ALL.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = t_gap;
                                for &style in row {
                                    let active = skin.headgear == style;
                                    let pip = match style {
                                        HeadgearStyle::BrassMonocle
                                        | HeadgearStyle::GogglesAndMonocle => [68, 178, 240],
                                        HeadgearStyle::ExplorerBandana => skin.scarf_rgb,
                                        _ => [186, 156, 119],
                                    };
                                    if draw_style_tile(
                                        ui,
                                        style.label_es(),
                                        style == HeadgearStyle::None,
                                        pip,
                                        active,
                                        vec2(tile_w, tile_h),
                                    )
                                    .clicked()
                                    {
                                        skin.headgear = style;
                                        skin.show_glasses = matches!(
                                            style,
                                            HeadgearStyle::Eyeglasses
                                                | HeadgearStyle::GogglesAndMonocle
                                        );
                                        skin.preset = SkinPreset::Custom;
                                        skin.custom_skin_path.clear();
                                        self.rebuild_procedural_canvas(skin);
                                        out.config_changed = true;
                                        out.live_rgba_changed = true;
                                    }
                                }
                            });
                            ui.add_space(5.0);
                        }
                    }
                    BuilderCategory::Eyes => {
                        for row in EyeStyle::ALL.chunks(2) {
                            let tw = ((body_w - 6.0) * 0.5).max(100.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                for &style in row {
                                    let active = skin.eye_style == style;
                                    if draw_style_tile(
                                        ui,
                                        style.label(),
                                        false,
                                        skin.eye_rgb,
                                        active,
                                        vec2(tw, 52.0),
                                    )
                                    .clicked()
                                    {
                                        skin.eye_style = style;
                                        skin.preset = SkinPreset::Custom;
                                        skin.custom_skin_path.clear();
                                        self.rebuild_procedural_canvas(skin);
                                        out.config_changed = true;
                                        out.live_rgba_changed = true;
                                    }
                                }
                            });
                            ui.add_space(5.0);
                        }
                    }
                    BuilderCategory::Outfit => {
                        for row in OutfitStyle::ALL.chunks(2) {
                            let tw = ((body_w - 6.0) * 0.5).max(100.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                for &style in row {
                                    let active = skin.outfit_style == style;
                                    if draw_style_tile(
                                        ui,
                                        style.label(),
                                        false,
                                        skin.shirt_rgb,
                                        active,
                                        vec2(tw, 50.0),
                                    )
                                    .clicked()
                                    {
                                        skin.outfit_style = style;
                                        skin.preset = SkinPreset::Custom;
                                        skin.custom_skin_path.clear();
                                        self.rebuild_procedural_canvas(skin);
                                        out.config_changed = true;
                                        out.live_rgba_changed = true;
                                    }
                                }
                            });
                            ui.add_space(5.0);
                        }
                    }
                    BuilderCategory::Details => {
                        let mut toggle_dirty = false;
                        toggle_dirty |= ui_theme::toggle_switch(
                            ui,
                            "Bufanda y Manto de Hombros",
                            &mut skin.show_scarf,
                        )
                        .changed();
                        toggle_dirty |= ui_theme::toggle_switch(
                            ui,
                            "Mochila de Explorador",
                            &mut skin.show_backpack,
                        )
                        .changed();
                        toggle_dirty |=
                            ui_theme::toggle_switch(ui, "Gafas Clásicas", &mut skin.show_glasses)
                                .changed();
                        toggle_dirty |= ui_theme::toggle_switch(
                            ui,
                            "Brazos Delgados",
                            &mut skin.slim_arms,
                        )
                        .changed();
                        if toggle_dirty {
                            skin.preset = SkinPreset::Custom;
                            skin.custom_skin_path.clear();
                            self.rebuild_procedural_canvas(skin);
                            out.config_changed = true;
                            out.live_rgba_changed = true;
                        }
                    }
                }
            });
        });

        ui.add_space(8.0);
        let (sep, _) = ui.allocate_exact_size(vec2(w, 2.0), Sense::hover());
        ui.painter().line_segment(
            [pos2(sep.min.x, sep.center().y), pos2(sep.max.x, sep.center().y)],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 200, 102, 34)),
        );
        ui.add_space(6.0);

        // Pinned Color Section (Zone Selector + Circular Swatches + HSV & Hex Picker)
        draw_section_heading(ui, "COLOR Y TONALIDAD");
        ui.add_space(4.0);

        let z_cols = 4_usize;
        let z_gap = 4.0;
        let z_w = ((w - z_gap * (z_cols as f32 - 1.0)) / z_cols as f32).max(70.0);
        for row in ColorZone::ALL.chunks(z_cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = z_gap;
                for &zone in row {
                    let active = self.color_zone == zone;
                    let rgb = zone.get_rgb(skin);
                    if draw_zone_chip(ui, zone.label(), rgb, active, z_w).clicked() {
                        self.color_zone = zone;
                        self.builder_hsv = rgb_to_hsv(rgb);
                        self.builder_hex = format_hex(rgb);
                    }
                }
            });
            ui.add_space(4.0);
        }

        ui.add_space(3.0);

        let current_rgb = self.color_zone.get_rgb(skin);
        let mut hsv = self.builder_hsv;
        let mut hex = self.builder_hex.clone();
        let mut picked_rgb: Option<[u8; 3]> = None;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if draw_hsv_picker(ui, "builder_hsv", &mut hsv, vec2(114.0, 82.0), 12.0) {
                picked_rgb = Some(hsv_to_rgb(hsv[0], hsv[1], hsv[2]));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    draw_color_preview_chip(ui, current_rgb, vec2(22.0, 22.0));
                    let hex_box_w = (w - 196.0).max(84.0);
                    if draw_hex_input(ui, "builder_hex_in", &mut hex, hex_box_w)
                        && let Some(parsed) = parse_hex(&hex)
                    {
                        hsv = rgb_to_hsv(parsed);
                        picked_rgb = Some(parsed);
                    }
                });

                let quick_list = quick_swatches_for_zone(self.color_zone);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for &(label, rgb) in quick_list {
                        let is_sel = current_rgb == rgb;
                        if draw_circular_swatch(ui, rgb, is_sel, label).clicked() {
                            hsv = rgb_to_hsv(rgb);
                            picked_rgb = Some(rgb);
                        }
                    }
                });
            });
        });

        self.builder_hsv = hsv;
        self.builder_hex = hex;

        if let Some(new_rgb) = picked_rgb {
            self.color_zone.set_rgb(skin, new_rgb);
            self.builder_hex = format_hex(new_rgb);
            self.rebuild_procedural_canvas(skin);
            out.config_changed = true;
            out.live_rgba_changed = true;
        }
    }

    // ========================================================================
    // TAB 2: INTERACTIVE 64×64 PIXEL PAINTER
    // ========================================================================

    fn draw_paint_tab(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        skin: &mut PlayerSkinConfig,
        out: &mut SkinStudioOutput,
    ) {
        let w = ui.available_width();

        // 1. Region Zoom Bar: Head | Torso | Arms | Legs | Full
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for &reg in PaintRegion::ALL {
                if draw_compact_pill(ui, reg.label(), self.paint_region == reg).clicked() {
                    self.paint_region = reg;
                    if reg == PaintRegion::Head {
                        self.camera_mode = TurntableCameraMode::HeadCloseUp;
                    } else if self.camera_mode == TurntableCameraMode::HeadCloseUp {
                        self.camera_mode = TurntableCameraMode::FullBody;
                    }
                }
            }
        });

        ui.add_space(5.0);

        // 2. Tools Bar: Pencil | Fill | Dropper | Shade | Light | Erase
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for &tool in PaintTool::ALL {
                if draw_compact_pill(ui, tool.label(), self.paint_tool == tool).clicked() {
                    self.paint_tool = tool;
                }
            }
        });

        ui.add_space(5.0);

        // 3. Brush Size + Mirror + Grid + Undo / Redo
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for &sz in &[1_u8, 2, 3] {
                let lbl = format!("{sz}px");
                if draw_compact_pill(ui, &lbl, self.brush_size == sz).clicked() {
                    self.brush_size = sz;
                }
            }
            ui.add_space(2.0);
            if draw_compact_pill(ui, "Mirror", self.mirror_x).clicked() {
                self.mirror_x = !self.mirror_x;
            }
            if draw_compact_pill(ui, "Grid", self.show_grid).clicked() {
                self.show_grid = !self.show_grid;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if draw_history_button(ui, "Redo", !self.redo_stack.is_empty()).clicked()
                    && self.redo()
                {
                    out.live_rgba_changed = true;
                }
                if draw_history_button(ui, "Undo", !self.undo_stack.is_empty()).clicked()
                    && self.undo()
                {
                    out.live_rgba_changed = true;
                }
            });
        });

        ui.add_space(7.0);

        // 4. Crisp Interactive Pixel Canvas (NEAREST 64×64 GPU texture)
        self.ensure_canvas_texture(ctx);
        let (rx0, ry0, rw, rh) = self.paint_region.bounds();
        let aspect = rw as f32 / rh as f32;
        let max_canvas_w = w;
        let max_canvas_h = if self.paint_region == PaintRegion::Full {
            240.0
        } else {
            204.0
        };
        let (canvas_w, canvas_h) = if max_canvas_w / aspect <= max_canvas_h {
            (max_canvas_w, max_canvas_w / aspect)
        } else {
            (max_canvas_h * aspect, max_canvas_h)
        };
        let cell_px = (canvas_w / rw as f32).min(canvas_h / rh as f32).floor().max(3.0);
        let draw_w = cell_px * rw as f32;
        let draw_h = cell_px * rh as f32;

        ui.vertical_centered(|ui| {
            let frame_size = vec2(draw_w + 4.0, draw_h + 4.0);
            let (outer_rect, response) = ui.allocate_exact_size(frame_size, Sense::click_and_drag());
            let canvas_rect = outer_rect.shrink(2.0);
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }

            let painter = ui.painter();
            painter.rect_filled(outer_rect, CornerRadius::same(5), ui_theme::BASALTO_DEEP);
            paint_checkerboard(painter, canvas_rect, (cell_px * 0.5).clamp(4.0, 10.0));

            if let Some(tex) = &self.canvas_tex {
                let inv = 1.0 / SKIN_SIZE as f32;
                let uv = Rect::from_min_max(
                    pos2(rx0 as f32 * inv, ry0 as f32 * inv),
                    pos2((rx0 + rw) as f32 * inv, (ry0 + rh) as f32 * inv),
                );
                painter.image(tex.id(), canvas_rect, uv, Color32::WHITE);
            }

            if self.show_grid && cell_px >= 6.0 {
                let grid_stroke =
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(241, 233, 214, 18));
                for gx in 1..rw {
                    let x = canvas_rect.min.x + gx as f32 * cell_px;
                    painter.line_segment(
                        [pos2(x, canvas_rect.min.y), pos2(x, canvas_rect.max.y)],
                        grid_stroke,
                    );
                }
                for gy in 1..rh {
                    let y = canvas_rect.min.y + gy as f32 * cell_px;
                    painter.line_segment(
                        [pos2(canvas_rect.min.x, y), pos2(canvas_rect.max.x, y)],
                        grid_stroke,
                    );
                }
            }

            if self.show_guides {
                let guide_stroke =
                    Stroke::new(1.0_f32, ui_theme::with_alpha(ui_theme::PATINA, 125));
                for g in self.paint_region.guides() {
                    if g.x < rx0
                        || g.y < ry0
                        || g.x + g.w > rx0 + rw
                        || g.y + g.h > ry0 + rh
                    {
                        continue;
                    }
                    let gr = Rect::from_min_size(
                        pos2(
                            canvas_rect.min.x + (g.x - rx0) as f32 * cell_px,
                            canvas_rect.min.y + (g.y - ry0) as f32 * cell_px,
                        ),
                        vec2(g.w as f32 * cell_px, g.h as f32 * cell_px),
                    );
                    painter.rect_stroke(gr, 0.0, guide_stroke, StrokeKind::Inside);
                    let short = short_guide_tag(g.label);
                    if gr.width() >= 30.0 {
                        let tag_rect =
                            Rect::from_min_size(gr.min + vec2(1.0, 1.0), vec2(32.0, 11.0));
                        painter.rect_filled(
                            tag_rect,
                            CornerRadius::same(2),
                            ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 180),
                        );
                        painter.text(
                            tag_rect.left_center() + vec2(2.0, 0.0),
                            Align2::LEFT_CENTER,
                            short,
                            ui_theme::font_mono(7.5),
                            ui_theme::with_alpha(ui_theme::PATINA, 220),
                        );
                    }
                }
            }

            painter.rect_stroke(
                outer_rect,
                CornerRadius::same(5),
                Stroke::new(1.0_f32, ui_theme::BORDER_SUBTLE),
                StrokeKind::Inside,
            );

            // Pointer hover + Mirror X preview + interactive painting
            let pointer_pos = response
                .interact_pointer_pos()
                .or_else(|| response.hover_pos());
            let hovered_px = pointer_pos.and_then(|p| {
                if !canvas_rect.contains(p) {
                    return None;
                }
                let lx = ((p.x - canvas_rect.min.x) / cell_px).floor() as i32;
                let ly = ((p.y - canvas_rect.min.y) / cell_px).floor() as i32;
                if lx >= 0 && lx < rw as i32 && ly >= 0 && ly < rh as i32 {
                    Some((rx0 as i32 + lx, ry0 as i32 + ly))
                } else {
                    None
                }
            });

            if let Some((px, py)) = hovered_px {
                let hl = Rect::from_min_size(
                    pos2(
                        canvas_rect.min.x + (px - rx0 as i32) as f32 * cell_px,
                        canvas_rect.min.y + (py - ry0 as i32) as f32 * cell_px,
                    ),
                    vec2(cell_px, cell_px),
                );
                painter.rect_stroke(
                    hl,
                    0.0,
                    Stroke::new(1.4_f32, ui_theme::HUESO),
                    StrokeKind::Inside,
                );
                if self.mirror_x
                    && let Some((mx, my)) = self.mirror_pixel(px, py)
                    && mx >= rx0 as i32
                    && mx < (rx0 + rw) as i32
                    && my >= ry0 as i32
                    && my < (ry0 + rh) as i32
                {
                    let mrect = Rect::from_min_size(
                        pos2(
                            canvas_rect.min.x + (mx - rx0 as i32) as f32 * cell_px,
                            canvas_rect.min.y + (my - ry0 as i32) as f32 * cell_px,
                        ),
                        vec2(cell_px, cell_px),
                    );
                    painter.rect_stroke(
                        mrect,
                        0.0,
                        Stroke::new(1.2_f32, ui_theme::PATINA),
                        StrokeKind::Inside,
                    );
                }
            }

            // Right-click anywhere on canvas -> instant eyedropper
            if response.secondary_clicked()
                && let Some((px, py)) = hovered_px
            {
                let sampled = self.get_px_rgb(px as u32, py as u32);
                self.set_active_paint_color(sampled);
            }

            // Primary click / drag stroke handling
            let primary_down = response.is_pointer_button_down_on()
                && ui.input(|i| i.pointer.primary_down());
            if primary_down {
                if let Some((px, py)) = hovered_px {
                    if !self.stroke_active {
                        self.stroke_active = true;
                        self.last_paint_px = None;
                        match self.paint_tool {
                            PaintTool::Dropper => {
                                let sampled = self.get_px_rgb(px as u32, py as u32);
                                self.set_active_paint_color(sampled);
                            }
                            PaintTool::Fill => {
                                self.push_undo_snapshot();
                                if self.flood_fill(px, py, self.paint_rgb) {
                                    self.push_recent_color(self.paint_rgb);
                                    self.has_custom_paint = true;
                                    self.canvas_tex_dirty = true;
                                    out.live_rgba_changed = true;
                                }
                            }
                            PaintTool::Pencil
                            | PaintTool::Shade
                            | PaintTool::Lighten
                            | PaintTool::Eraser => {
                                self.push_undo_snapshot();
                                if self.paint_tool == PaintTool::Pencil {
                                    self.push_recent_color(self.paint_rgb);
                                }
                                self.paint_line(px, py, px, py);
                                self.last_paint_px = Some((px, py));
                                self.has_custom_paint = true;
                                self.canvas_tex_dirty = true;
                                out.live_rgba_changed = true;
                            }
                        }
                    } else if matches!(
                        self.paint_tool,
                        PaintTool::Pencil
                            | PaintTool::Shade
                            | PaintTool::Lighten
                            | PaintTool::Eraser
                    ) {
                        let (lx, ly) = self.last_paint_px.unwrap_or((px, py));
                        if lx != px || ly != py {
                            self.paint_line(lx, ly, px, py);
                            self.last_paint_px = Some((px, py));
                            self.has_custom_paint = true;
                            self.canvas_tex_dirty = true;
                            out.live_rgba_changed = true;
                        }
                    }
                }
            } else {
                self.stroke_active = false;
                self.last_paint_px = None;
            }
        });

        ui.add_space(8.0);

        // 5. Compact Inline HSV Picker + Hex + 10 Recent Colors (zero instructional clutter)
        let mut hsv = self.paint_hsv;
        let mut hex = self.paint_hex.clone();
        let mut picked: Option<[u8; 3]> = None;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if draw_hsv_picker(ui, "painter_hsv", &mut hsv, vec2(94.0, 74.0), 12.0) {
                picked = Some(hsv_to_rgb(hsv[0], hsv[1], hsv[2]));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    draw_color_preview_chip(ui, self.paint_rgb, vec2(24.0, 24.0));
                    let hex_w = (w - 172.0).max(84.0);
                    if draw_hex_input(ui, "painter_hex_in", &mut hex, hex_w)
                        && let Some(parsed) = parse_hex(&hex)
                    {
                        hsv = rgb_to_hsv(parsed);
                        picked = Some(parsed);
                    }
                });
                let recent_snapshot = self.recent_colors.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                    for &rgb in &recent_snapshot {
                        let is_sel = self.paint_rgb == rgb;
                        if ui_theme::color_swatch(ui, rgb, is_sel, vec2(22.0, 19.0), "").clicked() {
                            hsv = rgb_to_hsv(rgb);
                            picked = Some(rgb);
                        }
                    }
                });
            });
        });

        self.paint_hsv = hsv;
        self.paint_hex = hex;
        if let Some(rgb) = picked {
            self.paint_rgb = rgb;
            self.paint_hex = format_hex(rgb);
        }

        ui.add_space(8.0);

        // 6. Quick Actions: Save + Reset
        let btn_w = ((w - 8.0) * 0.5).max(110.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui_theme::action_button(ui, "Save", true, vec2(btn_w, 28.0)).clicked() {
                self.refresh_library(&PlayerSkinConfig::skins_dir());
                self.active_tab = SkinStudioTab::Library;
            }
            if ui_theme::action_button(ui, "Reset", false, vec2(btn_w, 28.0)).clicked() {
                self.push_undo_snapshot();
                self.base_procedural_rgba = ensure_64x64_rgba(build_procedural_skin_rgba(skin));
                self.canvas_rgba = self.base_procedural_rgba.clone();
                self.has_custom_paint = false;
                self.canvas_tex_dirty = true;
                skin.custom_skin_path.clear();
                skin.active_skin_name.clear();
                out.config_changed = true;
                out.live_rgba_changed = true;
            }
        });
    }

    // ========================================================================
    // TAB 3: SAVED PNG GALLERY & EXTERNAL IMPORT
    // ========================================================================

    fn draw_library_tab(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        skin: &mut PlayerSkinConfig,
        out: &mut SkinStudioOutput,
    ) {
        let skins_dir = PlayerSkinConfig::skins_dir();
        if !self.library_loaded {
            self.refresh_library(&skins_dir);
        }
        let w = ui.available_width();

        // 1. Save Current Skin
        draw_section_heading(ui, "Save");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let input_w = (w - 88.0).max(120.0);
            draw_styled_text_input(
                ui,
                "save_skin_name",
                &mut self.save_name_input,
                "skin_name",
                input_w,
            );
            if ui_theme::action_button(ui, "Save", true, vec2(74.0, 28.0)).clicked() {
                let name = self.save_name_input.clone();
                match self.save_current_to_dir(&skins_dir, &name, skin) {
                    Ok(saved_path) => {
                        let fname = saved_path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("skin.png");
                        self.status_message = Some((format!("Saved {fname}"), false));
                        self.refresh_library(&skins_dir);
                        out.config_changed = true;
                        out.live_rgba_changed = true;
                    }
                    Err(err) => {
                        self.status_message = Some((err, true));
                    }
                }
            }
        });

        ui.add_space(8.0);

        // 2. Import External PNG
        draw_section_heading(ui, "Import");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let input_w = (w - 88.0).max(120.0);
            draw_styled_text_input(
                ui,
                "import_skin_path",
                &mut self.import_path_input,
                "Path to 64x64 or 64x32 .png",
                input_w,
            );
            if ui_theme::action_button(ui, "Import", false, vec2(74.0, 28.0)).clicked() {
                let raw_path = self.import_path_input.trim().to_string();
                match self.import_png_to_dir(&skins_dir, Path::new(&raw_path), skin) {
                    Ok(dest) => {
                        let fname = dest
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("imported.png");
                        self.status_message = Some((format!("Imported {fname}"), false));
                        self.import_path_input.clear();
                        self.refresh_library(&skins_dir);
                        out.config_changed = true;
                        out.live_rgba_changed = true;
                    }
                    Err(err) => {
                        self.status_message = Some((err, true));
                    }
                }
            }
        });

        if let Some((msg, is_err)) = &self.status_message {
            ui.add_space(5.0);
            ui.label(
                egui::RichText::new(msg)
                    .font(ui_theme::font_regular(11.5))
                    .color(if *is_err {
                        ui_theme::BRASA
                    } else {
                        ui_theme::PATINA
                    }),
            );
        }

        ui.add_space(10.0);

        // 3. Saved Skins List
        ui.horizontal(|ui| {
            let count_title = if self.saved_skins.is_empty() {
                "Saved".to_string()
            } else {
                format!("Saved ({})", self.saved_skins.len())
            };
            ui.label(
                egui::RichText::new(count_title)
                    .font(ui_theme::font_semibold(12.0))
                    .color(ui_theme::with_alpha(ui_theme::HUESO_DIM, 215)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui_theme::action_button(ui, "Refresh", false, vec2(66.0, 22.0)).clicked() {
                    self.refresh_library(&skins_dir);
                }
            });
        });
        ui.add_space(5.0);

        if self.saved_skins.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(w, 52.0), Sense::hover());
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(6),
                Color32::from_rgba_unmultiplied(255, 255, 255, 7),
            );
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, ui_theme::BORDER_SUBTLE),
                StrokeKind::Inside,
            );
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "No saved skins yet.",
                ui_theme::font_regular(12.5),
                ui_theme::HUESO_DIM,
            );
            return;
        }

        let mut equip_idx: Option<usize> = None;
        let mut edit_idx: Option<usize> = None;
        let mut delete_idx: Option<usize> = None;

        for (idx, entry) in self.saved_skins.iter_mut().enumerate() {
            if entry.thumb_tex.is_none() && entry.thumb_rgba.len() == 8 * 8 * 4 {
                let img = ColorImage::from_rgba_unmultiplied([8, 8], &entry.thumb_rgba);
                entry.thumb_tex = Some(ctx.load_texture(
                    format!("skin_lib_thumb_{}", entry.name),
                    img,
                    TextureOptions::NEAREST,
                ));
            }
            let is_equipped = !skin.custom_skin_path.is_empty()
                && Path::new(&skin.custom_skin_path) == entry.path.as_path();

            let card_h = 52.0;
            let (card_rect, _) = ui.allocate_exact_size(vec2(w, card_h), Sense::hover());
            let card_fill = if is_equipped {
                ui_theme::lerp_color(ui_theme::PIZARRA_SOFT, ui_theme::PATINA, 0.08)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 8)
            };
            let card_border = if is_equipped {
                ui_theme::with_alpha(ui_theme::PATINA, 165)
            } else {
                ui_theme::BORDER_SUBTLE
            };
            ui.painter()
                .rect_filled(card_rect, CornerRadius::same(6), card_fill);
            ui.painter().rect_stroke(
                card_rect,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, card_border),
                StrokeKind::Inside,
            );

            // 40×40 crisp NEAREST face portrait on left
            let thumb_rect =
                Rect::from_min_size(card_rect.min + vec2(6.0, 6.0), vec2(40.0, 40.0));
            ui.painter()
                .rect_filled(thumb_rect, CornerRadius::same(4), ui_theme::BASALTO_DEEP);
            if let Some(tex) = &entry.thumb_tex {
                ui.painter().image(
                    tex.id(),
                    thumb_rect.shrink(1.0),
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            ui.painter().rect_stroke(
                thumb_rect,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, ui_theme::BORDER_SUBTLE),
                StrokeKind::Inside,
            );

            // Clean name + optional quiet Active status
            let text_x = thumb_rect.max.x + 10.0;
            if is_equipped {
                ui.painter().text(
                    pos2(text_x, card_rect.min.y + 18.0),
                    Align2::LEFT_CENTER,
                    &entry.name,
                    ui_theme::font_semibold(13.0),
                    ui_theme::HUESO,
                );
                ui.painter().text(
                    pos2(text_x, card_rect.min.y + 34.0),
                    Align2::LEFT_CENTER,
                    "Active",
                    ui_theme::font_regular(11.0),
                    ui_theme::PATINA,
                );
            } else {
                ui.painter().text(
                    pos2(text_x, card_rect.center().y),
                    Align2::LEFT_CENTER,
                    &entry.name,
                    ui_theme::font_semibold(13.0),
                    ui_theme::HUESO,
                );
            }

            // Action buttons right-aligned inside card
            let btn_rect = Rect::from_min_max(
                pos2(card_rect.max.x - 152.0, card_rect.min.y + 14.0),
                pos2(card_rect.max.x - 8.0, card_rect.max.y - 14.0),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(btn_rect), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if ui_theme::action_button(ui, "Equip", !is_equipped, vec2(48.0, 24.0))
                        .clicked()
                    {
                        equip_idx = Some(idx);
                    }
                    if ui_theme::action_button(ui, "Edit", false, vec2(42.0, 24.0)).clicked() {
                        edit_idx = Some(idx);
                    }
                    if ui_theme::action_button(ui, "Del", false, vec2(38.0, 24.0)).clicked() {
                        delete_idx = Some(idx);
                    }
                });
            });

            ui.add_space(5.0);
        }

        if let Some(i) = equip_idx {
            let path = self.saved_skins[i].path.clone();
            let name = self.saved_skins[i].name.clone();
            if let Some(rgba) = load_skin_png(&path) {
                self.canvas_rgba = ensure_64x64_rgba(rgba);
                self.has_custom_paint = true;
                self.canvas_tex_dirty = true;
                skin.custom_skin_path = path.to_string_lossy().to_string();
                skin.active_skin_name = name.clone();
                skin.preset = SkinPreset::Custom;
                self.status_message = Some((format!("Equipped {name}"), false));
                out.config_changed = true;
                out.live_rgba_changed = true;
            }
        }
        if let Some(i) = edit_idx {
            let path = self.saved_skins[i].path.clone();
            let name = self.saved_skins[i].name.clone();
            if let Some(rgba) = load_skin_png(&path) {
                self.push_undo_snapshot();
                self.canvas_rgba = ensure_64x64_rgba(rgba);
                self.has_custom_paint = true;
                self.canvas_tex_dirty = true;
                self.save_name_input = name.clone();
                self.active_tab = SkinStudioTab::Paint;
                self.paint_region = PaintRegion::Head;
                self.status_message = Some((format!("Editing {name}"), false));
                out.live_rgba_changed = true;
            }
        }
        if let Some(i) = delete_idx {
            let path = self.saved_skins[i].path.clone();
            let name = self.saved_skins[i].name.clone();
            if std::fs::remove_file(&path).is_ok() {
                if Path::new(&skin.custom_skin_path) == path.as_path() {
                    skin.custom_skin_path.clear();
                    skin.active_skin_name.clear();
                    self.sync_from_config(skin);
                    out.config_changed = true;
                    out.live_rgba_changed = true;
                }
                self.status_message = Some((format!("Deleted {name}"), false));
                self.refresh_library(&skins_dir);
            }
        }
    }

    // ========================================================================
    // FLOATING BOTTOM-RIGHT 3D TURNTABLE HUD & SAVE BAR
    // ========================================================================

    fn draw_turntable_hud_strip(
        &mut self,
        ctx: &egui::Context,
        skin: &mut PlayerSkinConfig,
        out: &mut SkinStudioOutput,
    ) {
        egui::Area::new(egui::Id::new("tessera_skin_turntable_hud"))
            .movable(false)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -16.0))
            .show(ctx, |ui| {
                let resp = egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            // Rotation: ◀ | Giro | ▶
                            if ui_theme::action_button(ui, "◀", false, vec2(26.0, 26.0)).clicked() {
                                self.turntable_yaw -= 0.45;
                                self.auto_spin = false;
                            }
                            if draw_compact_pill(ui, "Giro", self.auto_spin).clicked() {
                                self.auto_spin = !self.auto_spin;
                            }
                            if ui_theme::action_button(ui, "▶", false, vec2(26.0, 26.0)).clicked() {
                                self.turntable_yaw += 0.45;
                                self.auto_spin = false;
                            }
                            ui.label(
                                egui::RichText::new("·")
                                    .font(ui_theme::font_regular(12.0))
                                    .color(ui_theme::with_alpha(ui_theme::HUESO_DIM, 115)),
                            );
                            // Camera focus: Cuerpo | Rostro | Espalda
                            for &mode in TurntableCameraMode::ALL {
                                if draw_compact_pill(ui, mode.label_es(), self.camera_mode == mode)
                                    .clicked()
                                {
                                    self.camera_mode = mode;
                                    match mode {
                                        TurntableCameraMode::BackView => {
                                            self.turntable_yaw = std::f32::consts::PI;
                                            self.auto_spin = false;
                                        }
                                        TurntableCameraMode::HeadCloseUp => {
                                            self.turntable_yaw = -0.22;
                                            self.auto_spin = false;
                                        }
                                        TurntableCameraMode::FullBody => {
                                            self.turntable_yaw = 0.24;
                                        }
                                    }
                                }
                            }
                            ui.label(
                                egui::RichText::new("·")
                                    .font(ui_theme::font_regular(12.0))
                                    .color(ui_theme::with_alpha(ui_theme::HUESO_DIM, 115)),
                            );
                            // Held preview: Mano | Palo | Farol | Pasto
                            for &item in TurntableHeldPreview::ALL {
                                if draw_compact_pill(ui, item.label_es(), self.held_preview == item)
                                    .clicked()
                                {
                                    self.held_preview = item;
                                }
                            }
                            ui.label(
                                egui::RichText::new("·")
                                    .font(ui_theme::font_regular(12.0))
                                    .color(ui_theme::with_alpha(ui_theme::HUESO_DIM, 115)),
                            );
                            // Randomize | Reset | Primary Guardar CTA
                            if ui_theme::action_button(ui, "Azar", false, vec2(52.0, 26.0))
                                .clicked()
                            {
                                self.randomize_counter = self.randomize_counter.wrapping_add(1);
                                let seed = 0x7E55_E2A1_u64
                                    ^ self.randomize_counter.wrapping_mul(0x9E37_79B9_7F4A_7C15);
                                skin.randomize(seed);
                                self.sync_from_config(skin);
                                out.config_changed = true;
                                out.live_rgba_changed = true;
                            }
                            if ui_theme::action_button(ui, "Restablecer", false, vec2(88.0, 26.0))
                                .clicked()
                            {
                                *skin = PlayerSkinConfig::default();
                                self.sync_from_config(skin);
                                self.turntable_yaw = 0.24;
                                self.status_message =
                                    Some(("Restablecido al predeterminado".to_string(), false));
                                out.config_changed = true;
                                out.live_rgba_changed = true;
                            }
                            if ui_theme::cta_button(ui, "GUARDAR", vec2(96.0, 28.0)).clicked() {
                                out.config_changed = true;
                                out.close_requested = true;
                            }
                        });
                    });
                let bg = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Background,
                    egui::Id::new("tessera_skin_turntable_hud_bg"),
                ));
                ui_theme::paint_chamfered_panel(
                    &bg,
                    resp.response.rect,
                    6.0,
                    Color32::from_rgba_unmultiplied(15, 22, 30, 234),
                    Color32::from_rgba_unmultiplied(245, 200, 102, 52),
                    None,
                );
            });
    }

    // ========================================================================
    // PIXEL PAINTER ENGINE (Bresenham, Bounded Flood Fill, Mirror X, Undo/Redo)
    // ========================================================================

    fn rebuild_procedural_canvas(&mut self, skin: &PlayerSkinConfig) {
        self.base_procedural_rgba = ensure_64x64_rgba(build_procedural_skin_rgba(skin));
        self.canvas_rgba = self.base_procedural_rgba.clone();
        self.has_custom_paint = false;
        self.canvas_tex_dirty = true;
    }

    fn ensure_canvas_texture(&mut self, ctx: &egui::Context) {
        if !self.canvas_tex_dirty && self.canvas_tex.is_some() {
            return;
        }
        let img = ColorImage::from_rgba_unmultiplied(
            [SKIN_SIZE as usize, SKIN_SIZE as usize],
            &self.canvas_rgba,
        );
        match &mut self.canvas_tex {
            Some(tex) => tex.set(img, TextureOptions::NEAREST),
            None => {
                self.canvas_tex = Some(ctx.load_texture(
                    "tessera_skin_painter_canvas",
                    img,
                    TextureOptions::NEAREST,
                ));
            }
        }
        self.canvas_tex_dirty = false;
    }

    /// Pushes a deep snapshot of `canvas_rgba` onto the 64-step undo stack.
    pub fn push_undo_snapshot(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.canvas_rgba.clone());
        self.redo_stack.clear();
    }

    /// Reverts `canvas_rgba` to the previous undo snapshot. Returns `true` if restored.
    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack
                .push(std::mem::replace(&mut self.canvas_rgba, prev));
            self.canvas_tex_dirty = true;
            true
        } else {
            false
        }
    }

    /// Reapplies a previously undone canvas state. Returns `true` if restored.
    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack
                .push(std::mem::replace(&mut self.canvas_rgba, next));
            self.canvas_tex_dirty = true;
            true
        } else {
            false
        }
    }

    /// Paints a continuous Bresenham stroke between `(x0, y0)` and `(x1, y1)` respecting
    /// `paint_tool`, `brush_size`, and `mirror_x` symmetry.
    pub fn paint_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let mut cx = x0;
        let mut cy = y0;
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;

        loop {
            self.apply_brush_at(cx, cy);
            if self.mirror_x
                && let Some((mx, my)) = self.mirror_pixel(cx, cy)
                && (mx != cx || my != cy)
            {
                self.apply_brush_at(mx, my);
            }
            if cx == x1 && cy == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                cx += sx;
            }
            if e2 <= dx {
                err += dx;
                cy += sy;
            }
        }
    }

    fn apply_brush_at(&mut self, cx: i32, cy: i32) {
        let span = self.brush_size.clamp(1, 3) as i32;
        let start = -(span / 2);
        let end = start + span - 1;
        for oy in start..=end {
            for ox in start..=end {
                let px = cx + ox;
                let py = cy + oy;
                if !(0..SKIN_SIZE as i32).contains(&px) || !(0..SKIN_SIZE as i32).contains(&py) {
                    continue;
                }
                let ux = px as u32;
                let uy = py as u32;
                match self.paint_tool {
                    PaintTool::Pencil => {
                        let c = self.paint_rgb;
                        self.set_px_rgba(ux, uy, [c[0], c[1], c[2], 255]);
                    }
                    PaintTool::Shade => {
                        let cur = self.get_px_rgba(ux, uy);
                        let dark = [
                            ((cur[0] as f32) * 0.88).round().clamp(0.0, 255.0) as u8,
                            ((cur[1] as f32) * 0.88).round().clamp(0.0, 255.0) as u8,
                            ((cur[2] as f32) * 0.88).round().clamp(0.0, 255.0) as u8,
                            cur[3].max(255),
                        ];
                        self.set_px_rgba(ux, uy, dark);
                    }
                    PaintTool::Lighten => {
                        let cur = self.get_px_rgba(ux, uy);
                        let lit = [
                            ((cur[0] as f32) * 1.12 + 4.0).round().clamp(0.0, 255.0) as u8,
                            ((cur[1] as f32) * 1.12 + 4.0).round().clamp(0.0, 255.0) as u8,
                            ((cur[2] as f32) * 1.12 + 4.0).round().clamp(0.0, 255.0) as u8,
                            cur[3].max(255),
                        ];
                        self.set_px_rgba(ux, uy, lit);
                    }
                    PaintTool::Eraser => {
                        let idx = ((uy * SKIN_SIZE + ux) * 4) as usize;
                        if idx + 4 <= self.base_procedural_rgba.len() {
                            let base = [
                                self.base_procedural_rgba[idx],
                                self.base_procedural_rgba[idx + 1],
                                self.base_procedural_rgba[idx + 2],
                                self.base_procedural_rgba[idx + 3],
                            ];
                            self.set_px_rgba(ux, uy, base);
                        }
                    }
                    PaintTool::Fill | PaintTool::Dropper => {}
                }
            }
        }
    }

    /// Computes horizontal Mirror-X coordinate reflected strictly across the clicked `SkinUvGuide`
    /// face's horizontal axis (or the active `PaintRegion` horizontal center if outside any guide).
    pub fn mirror_pixel(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        if let Some(guide) = find_uv_guide_at(x, y) {
            let mx = guide.x as i32 + guide.w as i32 - 1 - (x - guide.x as i32);
            return Some((mx, y));
        }
        let (rx0, _, rw, _) = self.paint_region.bounds();
        let mx = rx0 as i32 + rw as i32 - 1 - (x - rx0 as i32);
        if (0..SKIN_SIZE as i32).contains(&mx) {
            Some((mx, y))
        } else {
            None
        }
    }

    /// 4-connected flood-fill strictly bounded to the `SkinUvGuide` face containing `(start_x, start_y)`
    /// (never leaks across UV seams onto unrelated body parts!).
    pub fn flood_fill(&mut self, start_x: i32, start_y: i32, fill_rgb: [u8; 3]) -> bool {
        if !(0..SKIN_SIZE as i32).contains(&start_x) || !(0..SKIN_SIZE as i32).contains(&start_y) {
            return false;
        }
        let (bx0, by0, bx1, by1) = if let Some(g) = find_uv_guide_at(start_x, start_y) {
            (
                g.x as i32,
                g.y as i32,
                (g.x + g.w) as i32,
                (g.y + g.h) as i32,
            )
        } else {
            let (rx0, ry0, rw, rh) = self.paint_region.bounds();
            (
                rx0 as i32,
                ry0 as i32,
                (rx0 + rw) as i32,
                (ry0 + rh) as i32,
            )
        };

        let target = self.get_px_rgba(start_x as u32, start_y as u32);
        let replacement = [fill_rgb[0], fill_rgb[1], fill_rgb[2], 255];
        if target == replacement {
            return false;
        }

        let mut visited = vec![false; (SKIN_SIZE * SKIN_SIZE) as usize];
        let mut queue = VecDeque::new();
        queue.push_back((start_x, start_y));
        visited[(start_y as u32 * SKIN_SIZE + start_x as u32) as usize] = true;
        let mut changed = false;

        while let Some((px, py)) = queue.pop_front() {
            if self.get_px_rgba(px as u32, py as u32) != target {
                continue;
            }
            self.set_px_rgba(px as u32, py as u32, replacement);
            changed = true;
            for (nx, ny) in [(px - 1, py), (px + 1, py), (px, py - 1), (px, py + 1)] {
                if nx < bx0 || nx >= bx1 || ny < by0 || ny >= by1 {
                    continue;
                }
                let vi = (ny as u32 * SKIN_SIZE + nx as u32) as usize;
                if !visited[vi] {
                    visited[vi] = true;
                    queue.push_back((nx, ny));
                }
            }
        }
        changed
    }

    fn set_active_paint_color(&mut self, rgb: [u8; 3]) {
        self.paint_rgb = rgb;
        self.paint_hsv = rgb_to_hsv(rgb);
        self.paint_hex = format_hex(rgb);
        self.push_recent_color(rgb);
    }

    fn push_recent_color(&mut self, rgb: [u8; 3]) {
        self.recent_colors.retain(|&c| c != rgb);
        self.recent_colors.insert(0, rgb);
        if self.recent_colors.len() > MAX_RECENT_COLORS {
            self.recent_colors.truncate(MAX_RECENT_COLORS);
        }
    }

    #[inline]
    pub fn get_px_rgba(&self, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * SKIN_SIZE + x) * 4) as usize;
        [
            self.canvas_rgba[idx],
            self.canvas_rgba[idx + 1],
            self.canvas_rgba[idx + 2],
            self.canvas_rgba[idx + 3],
        ]
    }

    #[inline]
    pub fn get_px_rgb(&self, x: u32, y: u32) -> [u8; 3] {
        let p = self.get_px_rgba(x, y);
        [p[0], p[1], p[2]]
    }

    #[inline]
    pub fn set_px_rgba(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        let idx = ((y * SKIN_SIZE + x) * 4) as usize;
        if idx + 4 <= self.canvas_rgba.len() {
            self.canvas_rgba[idx..idx + 4].copy_from_slice(&rgba);
        }
    }

    // ========================================================================
    // PNG LIBRARY PERSISTENCE & IMPORT
    // ========================================================================

    /// Scans `dir` for `.png` skins and caches their `8×8` face thumbnails.
    pub fn refresh_library(&mut self, dir: &Path) {
        self.library_loaded = true;
        self.saved_skins.clear();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
            })
            .collect();
        paths.sort();

        for path in paths {
            let Some(rgba) = load_skin_png(&path) else {
                continue;
            };
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("skin")
                .to_string();
            let thumb_rgba = extract_head_preview_rgba(&rgba);
            self.saved_skins.push(SavedSkinEntry {
                name,
                path,
                thumb_rgba,
                thumb_tex: None,
            });
        }
    }

    /// Saves `canvas_rgba` into `dir/<sanitized_name>.png` and equips it on `skin`.
    pub fn save_current_to_dir(
        &mut self,
        dir: &Path,
        raw_name: &str,
        skin: &mut PlayerSkinConfig,
    ) -> Result<PathBuf, String> {
        let clean = sanitize_skin_name(raw_name);
        let dest = dir.join(format!("{clean}.png"));
        save_skin_png(&dest, &self.canvas_rgba).map_err(|e| format!("Save failed: {e}"))?;
        skin.custom_skin_path = dest.to_string_lossy().to_string();
        skin.active_skin_name = clean;
        skin.preset = SkinPreset::Custom;
        self.has_custom_paint = true;
        Ok(dest)
    }

    /// Loads an external `64×64` or `64×32` PNG via `load_skin_png`, saves a normalized copy into
    /// `dir/`, loads it into `canvas_rgba`, and equips it immediately.
    pub fn import_png_to_dir(
        &mut self,
        dir: &Path,
        src_path: &Path,
        skin: &mut PlayerSkinConfig,
    ) -> Result<PathBuf, String> {
        if src_path.as_os_str().is_empty() {
            return Err("Enter a .png file path first.".to_string());
        }
        let rgba = load_skin_png(src_path)
            .ok_or_else(|| "Could not load PNG (must be 64x64 or 64x32).".to_string())?;
        let stem = src_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("imported_skin");
        let clean = sanitize_skin_name(stem);
        let dest = dir.join(format!("{clean}.png"));
        save_skin_png(&dest, &rgba).map_err(|e| format!("Copy failed: {e}"))?;
        self.push_undo_snapshot();
        self.canvas_rgba = ensure_64x64_rgba(rgba);
        self.has_custom_paint = true;
        self.canvas_tex_dirty = true;
        skin.custom_skin_path = dest.to_string_lossy().to_string();
        skin.active_skin_name = clean;
        skin.preset = SkinPreset::Custom;
        Ok(dest)
    }
}

// ============================================================================
// MINIMALIST STUDIO WIDGETS & COLOR MATH
// ============================================================================

fn ensure_64x64_rgba(mut rgba: Vec<u8>) -> Vec<u8> {
    if rgba.len() != SKIN_BYTE_LEN {
        rgba.resize(SKIN_BYTE_LEN, 255);
    }
    rgba
}

fn find_uv_guide_at(x: i32, y: i32) -> Option<SkinUvGuide> {
    if x < 0 || y < 0 {
        return None;
    }
    let ux = x as u32;
    let uy = y as u32;
    for list in [
        HEAD_UV_GUIDES,
        TORSO_UV_GUIDES,
        ARM_UV_GUIDES,
        LEG_UV_GUIDES,
    ] {
        for &g in list {
            if ux >= g.x && ux < g.x + g.w && uy >= g.y && uy < g.y + g.h {
                return Some(g);
            }
        }
    }
    None
}

fn short_guide_tag(label: &str) -> &'static str {
    match label {
        "Face" => "FRONT",
        "Head Top" | "Hat Top" | "Torso Top" | "R Arm Top" | "L Arm Top" | "R Leg Top"
        | "L Leg Top" => "TOP",
        "Head Bottom" | "Torso Bottom" | "R Hand" | "L Hand" | "R Sole" | "L Sole" => "BOT",
        "Head Back" | "Hat Back" | "Torso Back" | "R Arm Back" | "L Arm Back" | "R Leg Back"
        | "L Leg Back" => "BACK",
        "Head Left" | "Hat Left" | "Torso Left" | "R Arm In" | "L Arm Out" | "R Leg In"
        | "L Leg Out" => "L",
        "Head Right" | "Hat Right" | "Torso Right" | "R Arm Out" | "L Arm In" | "R Leg Out"
        | "L Leg In" => "R",
        "Hat Front" => "HAT",
        "Torso Front" | "R Arm Front" | "L Arm Front" | "R Leg Front" | "L Leg Front" => "FRONT",
        "Scarf" => "SCARF",
        "Pack" => "PACK",
        _ => "UV",
    }
}

fn sanitize_skin_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "custom_skin".to_string()
    } else {
        trimmed.chars().take(32).collect()
    }
}

fn quick_swatches_for_zone(zone: ColorZone) -> &'static [(&'static str, [u8; 3])] {
    const SKIN_Q: &[(&str, [u8; 3])] = &[
        ("Porcelain", [246, 224, 206]),
        ("Warm Fair", [235, 198, 168]),
        ("Golden Tan", [212, 166, 126]),
        ("Olive", [188, 152, 114]),
        ("Warm Brown", [146, 98, 66]),
        ("Espresso", [92, 60, 42]),
    ];
    const HAIR_Q: &[(&str, [u8; 3])] = &[
        ("Chestnut", [104, 66, 44]),
        ("Obsidian", [32, 34, 38]),
        ("Copper", [176, 88, 48]),
        ("Ash Blonde", [206, 184, 134]),
        ("Birch Silver", [198, 206, 210]),
        ("Moss Teal", [64, 118, 108]),
    ];
    const EYE_Q: &[(&str, [u8; 3])] = &[
        ("Basalt Teal", [54, 132, 126]),
        ("Amber Gold", [214, 148, 48]),
        ("Forest Green", [72, 136, 78]),
        ("Deep Slate", [64, 78, 92]),
        ("Cobalt", [58, 112, 188]),
        ("Warm Hazel", [142, 98, 56]),
    ];
    const SHIRT_Q: &[(&str, [u8; 3])] = &[
        ("Pizarra", [42, 55, 56]),
        ("Forest Moss", [62, 92, 66]),
        ("Basalt Night", [29, 38, 39]),
        ("Bronce", [156, 118, 82]),
        ("Hueso Linen", [218, 208, 188]),
        ("Brasa Rust", [168, 82, 56]),
    ];
    const TRIM_Q: &[(&str, [u8; 3])] = &[
        ("Patina", [165, 217, 194]),
        ("Bronce", [186, 156, 119]),
        ("Hueso", [241, 233, 214]),
        ("Brasa", [239, 150, 111]),
        ("Amber", [228, 174, 76]),
        ("Silver", [188, 198, 204]),
    ];
    const PANTS_Q: &[(&str, [u8; 3])] = &[
        ("Slate", [30, 38, 44]),
        ("Basalto", [22, 28, 30]),
        ("Woodland", [54, 62, 50]),
        ("Denim", [54, 72, 98]),
        ("Leather", [86, 62, 44]),
        ("Linen", [176, 166, 146]),
    ];
    const BOOTS_Q: &[(&str, [u8; 3])] = &[
        ("Saddle", [114, 76, 48]),
        ("Dark Hide", [68, 48, 34]),
        ("Iron", [84, 92, 98]),
        ("Obsidian", [32, 36, 38]),
        ("Sand", [162, 134, 98]),
        ("Russet", [134, 68, 46]),
    ];
    const SCARF_Q: &[(&str, [u8; 3])] = &[
        ("Patina", [140, 200, 174]),
        ("Bronce", [186, 156, 119]),
        ("Brasa", [239, 150, 111]),
        ("Hueso", [241, 233, 214]),
        ("Obsidian", [34, 42, 44]),
        ("Crimson", [188, 66, 62]),
    ];
    let _ = (
        SkinTone::WarmFair,
        HairColor::Chestnut,
        EyeColor::BasaltTeal,
        OutfitColor::PizarraSlate,
        ScarfColor::Patina,
    );
    match zone {
        ColorZone::Skin => SKIN_Q,
        ColorZone::Hair => HAIR_Q,
        ColorZone::Eyes => EYE_Q,
        ColorZone::Shirt => SHIRT_Q,
        ColorZone::Trim => TRIM_Q,
        ColorZone::Pants => PANTS_Q,
        ColorZone::Boots => BOOTS_Q,
        ColorZone::Scarf => SCARF_Q,
    }
}

/// Clean single-row editorial heading (no uppercase mono shouting, no redundant value echoes).
fn draw_section_heading(ui: &mut Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .font(ui_theme::font_semibold(12.0))
            .color(ui_theme::with_alpha(ui_theme::HUESO_DIM, 215)),
    );
}

fn draw_color_preview_chip(ui: &mut Ui, rgb: [u8; 3], size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(5),
        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 42)),
        StrokeKind::Inside,
    );
}

fn draw_compact_pill(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    let font = if active {
        ui_theme::font_semibold(11.5)
    } else {
        ui_theme::font_regular(11.5)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), ui_theme::font_semibold(11.5), ui_theme::HUESO);
    let (rect, resp) =
        ui.allocate_exact_size(vec2((galley.size().x + 14.0).max(34.0), 23.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(5);
        let (fill, border, text_col) = if active {
            (
                ui_theme::with_alpha(ui_theme::PATINA, 40),
                ui_theme::with_alpha(ui_theme::PATINA, 165),
                ui_theme::HUESO,
            )
        } else if resp.hovered() {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                Color32::from_rgba_unmultiplied(255, 255, 255, 40),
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

fn draw_history_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let font = ui_theme::font_regular(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), ui_theme::HUESO);
    let (rect, resp) =
        ui.allocate_exact_size(vec2((galley.size().x + 14.0).max(42.0), 23.0), Sense::click());
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(5);
        let (fill, border, text_col) = if !enabled {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 5),
                Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                ui_theme::with_alpha(ui_theme::HUESO_DIM, 95),
            )
        } else if resp.hovered() {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                Color32::from_rgba_unmultiplied(255, 255, 255, 42),
                ui_theme::HUESO,
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                ui_theme::BORDER_SUBTLE,
                ui_theme::HUESO,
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

fn draw_template_chip(
    ui: &mut Ui,
    label: &str,
    pip_rgb: [u8; 3],
    active: bool,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(6);
        let (fill, border, text_col) = if active {
            (
                ui_theme::lerp_color(ui_theme::PIZARRA_SOFT, ui_theme::PATINA, 0.12),
                ui_theme::with_alpha(ui_theme::PATINA, 175),
                ui_theme::HUESO,
            )
        } else if resp.hovered() {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                ui_theme::HUESO,
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 8),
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

        let pip = Rect::from_center_size(pos2(rect.min.x + 12.0, rect.center().y), vec2(9.0, 9.0));
        ui.painter().rect_filled(
            pip,
            CornerRadius::same(2),
            Color32::from_rgb(pip_rgb[0], pip_rgb[1], pip_rgb[2]),
        );
        ui.painter().rect_stroke(
            pip,
            CornerRadius::same(2),
            Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 44)),
            StrokeKind::Inside,
        );
        let font = if active {
            ui_theme::font_semibold(11.5)
        } else {
            ui_theme::font_regular(11.5)
        };
        ui.painter().text(
            pos2(rect.min.x + 23.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            text_col,
        );
    }
    resp
}

fn draw_zone_chip(
    ui: &mut Ui,
    label: &str,
    rgb: [u8; 3],
    active: bool,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(5);
        let (fill, border, text_col) = if active {
            (
                ui_theme::with_alpha(ui_theme::PATINA, 34),
                ui_theme::with_alpha(ui_theme::PATINA, 165),
                ui_theme::HUESO,
            )
        } else if resp.hovered() {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                ui_theme::HUESO,
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 8),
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

        let dot = Rect::from_center_size(pos2(rect.min.x + 10.0, rect.center().y), vec2(8.0, 8.0));
        ui.painter().rect_filled(
            dot,
            CornerRadius::same(2),
            Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
        );
        ui.painter().rect_stroke(
            dot,
            CornerRadius::same(2),
            Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 42)),
            StrokeKind::Inside,
        );
        let font = if active {
            ui_theme::font_semibold(11.0)
        } else {
            ui_theme::font_regular(11.0)
        };
        ui.painter().text(
            pos2(rect.min.x + 19.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            text_col,
        );
    }
    resp
}

fn draw_style_tile(
    ui: &mut Ui,
    label: &str,
    is_none: bool,
    accent_rgb: [u8; 3],
    active: bool,
    size: Vec2,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(6);
        let gold = Color32::from_rgb(245, 200, 102);
        let (fill, border, bw) = if active {
            (
                Color32::from_rgba_unmultiplied(245, 200, 102, 24),
                gold,
                1.5_f32,
            )
        } else if resp.hovered() {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                Color32::from_rgba_unmultiplied(255, 255, 255, 48),
                1.0_f32,
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(24, 34, 46, 210),
                ui_theme::BORDER_SUBTLE,
                1.0_f32,
            )
        };
        ui.painter().rect_filled(rect, radius, fill);
        ui.painter()
            .rect_stroke(rect, radius, Stroke::new(bw, border), StrokeKind::Inside);

        let icon_center = pos2(rect.center().x, rect.min.y + size.y * 0.36);
        if is_none {
            let d = 7.0_f32;
            let stroke = Stroke::new(2.2_f32, ui_theme::HUESO_DIM);
            ui.painter()
                .line_segment([icon_center - vec2(d, d), icon_center + vec2(d, d)], stroke);
            ui.painter().line_segment(
                [icon_center + vec2(-d, d), icon_center + vec2(d, -d)],
                stroke,
            );
        } else {
            let col = Color32::from_rgb(accent_rgb[0], accent_rgb[1], accent_rgb[2]);
            let badge = Rect::from_center_size(icon_center, vec2(26.0, 14.0));
            ui.painter().rect_filled(badge, CornerRadius::same(4), col);
            ui.painter().rect_stroke(
                badge,
                CornerRadius::same(4),
                Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 65)),
                StrokeKind::Inside,
            );
        }

        if active {
            let chk_center = pos2(rect.center().x, rect.min.y + 10.0);
            ui.painter()
                .circle_filled(chk_center, 6.5, ui_theme::PATINA);
            ui.painter().line_segment(
                [chk_center + vec2(-3.0, 0.2), chk_center + vec2(-0.5, 2.6)],
                Stroke::new(1.5_f32, ui_theme::BASALTO_DEEP),
            );
            ui.painter().line_segment(
                [chk_center + vec2(-0.5, 2.6), chk_center + vec2(3.2, -2.2)],
                Stroke::new(1.5_f32, ui_theme::BASALTO_DEEP),
            );
        }

        ui.painter().text(
            pos2(rect.center().x, rect.max.y - 11.0),
            Align2::CENTER_CENTER,
            label,
            if active {
                ui_theme::font_semibold(10.0)
            } else {
                ui_theme::font_regular(10.0)
            },
            if active { ui_theme::HUESO } else { ui_theme::HUESO_DIM },
        );
    }
    resp
}

fn draw_circular_swatch(
    ui: &mut Ui,
    rgb: [u8; 3],
    selected: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(21.0, 21.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let center = rect.center();
        let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        if selected {
            ui.painter().circle_stroke(
                center,
                9.8,
                Stroke::new(2.0_f32, Color32::from_rgb(245, 200, 102)),
            );
        } else if resp.hovered() {
            ui.painter().circle_stroke(
                center,
                9.6,
                Stroke::new(1.4_f32, Color32::from_rgba_unmultiplied(241, 233, 214, 150)),
            );
        }
        ui.painter().circle_filled(center, 7.6, col);
        ui.painter().circle_stroke(
            center,
            7.6,
            Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 48)),
        );
    }
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

/// Custom hand-painted 2D HSV Saturation/Value square + Vertical Hue Bar (`Mesh`-shaded, zero popup).
fn draw_hsv_picker(
    ui: &mut Ui,
    id_salt: &str,
    hsv: &mut [f32; 3],
    sv_size: Vec2,
    hue_w: f32,
) -> bool {
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            // 1. 2D Saturation/Value Square (8×8 vertex-colored Mesh)
            let (sv_rect, sv_resp) = ui.allocate_exact_size(sv_size, Sense::click_and_drag());
            if sv_resp.hovered() || sv_resp.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            if (sv_resp.clicked() || sv_resp.dragged())
                && let Some(p) = sv_resp.interact_pointer_pos()
            {
                hsv[1] = ((p.x - sv_rect.min.x) / sv_rect.width()).clamp(0.0, 1.0);
                hsv[2] = (1.0 - (p.y - sv_rect.min.y) / sv_rect.height()).clamp(0.0, 1.0);
                changed = true;
            }
            if ui.is_rect_visible(sv_rect) {
                let mut mesh = Mesh::default();
                let uv = egui::epaint::WHITE_UV;
                let steps = 8_u32;
                for gy in 0..=steps {
                    let v = 1.0 - gy as f32 / steps as f32;
                    let y = sv_rect.min.y + (gy as f32 / steps as f32) * sv_rect.height();
                    for gx in 0..=steps {
                        let s = gx as f32 / steps as f32;
                        let x = sv_rect.min.x + s * sv_rect.width();
                        let [r, g, b] = hsv_to_rgb(hsv[0], s, v);
                        mesh.vertices.push(Vertex {
                            pos: pos2(x, y),
                            uv,
                            color: Color32::from_rgb(r, g, b),
                        });
                    }
                }
                let stride = steps + 1;
                for gy in 0..steps {
                    for gx in 0..steps {
                        let i0 = gy * stride + gx;
                        let i1 = i0 + 1;
                        let i2 = i0 + stride;
                        let i3 = i2 + 1;
                        mesh.indices.extend_from_slice(&[i0, i1, i3, i0, i3, i2]);
                    }
                }
                ui.painter().add(Shape::mesh(mesh));
                ui.painter().rect_stroke(
                    sv_rect,
                    CornerRadius::same(3),
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 32)),
                    StrokeKind::Inside,
                );
                let cx = sv_rect.min.x + hsv[1].clamp(0.0, 1.0) * sv_rect.width();
                let cy = sv_rect.min.y + (1.0 - hsv[2].clamp(0.0, 1.0)) * sv_rect.height();
                ui.painter().circle_stroke(
                    pos2(cx, cy),
                    4.5,
                    Stroke::new(1.5_f32, ui_theme::BASALTO_DEEP),
                );
                ui.painter().circle_stroke(
                    pos2(cx, cy),
                    3.2,
                    Stroke::new(1.3_f32, ui_theme::HUESO),
                );
            }

            // 2. Vertical Hue Bar (0°..360°)
            let (hue_rect, hue_resp) =
                ui.allocate_exact_size(vec2(hue_w, sv_size.y), Sense::click_and_drag());
            if hue_resp.hovered() || hue_resp.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            }
            if (hue_resp.clicked() || hue_resp.dragged())
                && let Some(p) = hue_resp.interact_pointer_pos()
            {
                let frac = ((p.y - hue_rect.min.y) / hue_rect.height()).clamp(0.0, 1.0);
                hsv[0] = (frac * 360.0).clamp(0.0, 359.9);
                changed = true;
            }
            if ui.is_rect_visible(hue_rect) {
                let stops: [(f32, Color32); 7] = [
                    (0.0 / 6.0, Color32::from_rgb(255, 0, 0)),
                    (1.0 / 6.0, Color32::from_rgb(255, 255, 0)),
                    (2.0 / 6.0, Color32::from_rgb(0, 255, 0)),
                    (3.0 / 6.0, Color32::from_rgb(0, 255, 255)),
                    (4.0 / 6.0, Color32::from_rgb(0, 0, 255)),
                    (5.0 / 6.0, Color32::from_rgb(255, 0, 255)),
                    (6.0 / 6.0, Color32::from_rgb(255, 0, 0)),
                ];
                let mut mesh = Mesh::default();
                let uv = egui::epaint::WHITE_UV;
                for &(frac, col) in &stops {
                    let y = hue_rect.min.y + frac * hue_rect.height();
                    mesh.vertices.push(Vertex {
                        pos: pos2(hue_rect.min.x, y),
                        uv,
                        color: col,
                    });
                    mesh.vertices.push(Vertex {
                        pos: pos2(hue_rect.max.x, y),
                        uv,
                        color: col,
                    });
                }
                for i in 0..6_u32 {
                    let b = i * 2;
                    mesh.indices
                        .extend_from_slice(&[b, b + 1, b + 3, b, b + 3, b + 2]);
                }
                ui.painter().add(Shape::mesh(mesh));
                ui.painter().rect_stroke(
                    hue_rect,
                    CornerRadius::same(3),
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 32)),
                    StrokeKind::Inside,
                );
                let hy =
                    hue_rect.min.y + (hsv[0].clamp(0.0, 360.0) / 360.0) * hue_rect.height();
                let cursor_r =
                    Rect::from_center_size(pos2(hue_rect.center().x, hy), vec2(hue_w + 2.0, 4.0));
                ui.painter().rect_stroke(
                    cursor_r,
                    CornerRadius::same(2),
                    Stroke::new(1.4_f32, ui_theme::HUESO),
                    StrokeKind::Outside,
                );
            }
        });
    });
    changed
}

fn draw_hex_input(ui: &mut Ui, id_salt: &str, hex: &mut String, width: f32) -> bool {
    let mut submitted = false;
    egui::Frame::NONE
        .fill(ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 215))
        .stroke(Stroke::new(1.0_f32, ui_theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(hex)
                    .id_salt(id_salt)
                    .desired_width(width)
                    .font(ui_theme::font_mono(11.5))
                    .text_color(ui_theme::HUESO)
                    .frame(false)
                    .hint_text("#RRGGBB"),
            );
            if resp.changed() && parse_hex(hex).is_some() {
                submitted = true;
            }
        });
    submitted
}

fn draw_styled_text_input(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut String,
    hint: &str,
    width: f32,
) {
    egui::Frame::NONE
        .fill(ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 215))
        .stroke(Stroke::new(1.0_f32, ui_theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(value)
                    .id_salt(id_salt)
                    .desired_width(width)
                    .font(ui_theme::font_mono(11.0))
                    .text_color(ui_theme::HUESO)
                    .frame(false)
                    .hint_text(hint),
            );
        });
}

fn paint_checkerboard(painter: &egui::Painter, rect: Rect, tile: f32) {
    let dark = Color32::from_rgb(18, 24, 26);
    let lite = Color32::from_rgb(28, 36, 39);
    painter.rect_filled(rect, 0.0, dark);
    let cols = (rect.width() / tile).ceil() as i32;
    let rows = (rect.height() / tile).ceil() as i32;
    for r in 0..rows {
        for c in 0..cols {
            if (r + c) % 2 == 1 {
                let cell = Rect::from_min_max(
                    pos2(rect.min.x + c as f32 * tile, rect.min.y + r as f32 * tile),
                    pos2(
                        (rect.min.x + (c + 1) as f32 * tile).min(rect.max.x),
                        (rect.min.y + (r + 1) as f32 * tile).min(rect.max.y),
                    ),
                );
                painter.rect_filled(cell, 0.0, lite);
            }
        }
    }
}

/// Converts sRGB `[0..255; 3]` to HSV `[hue 0..360, sat 0..1, val 0..1]`.
pub fn rgb_to_hsv(rgb: [u8; 3]) -> [f32; 3] {
    let r = rgb[0] as f32 / 255.0;
    let g = rgb[1] as f32 / 255.0;
    let b = rgb[2] as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta < 1e-6 {
        0.0
    } else if (max - r).abs() < 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    let s = if max < 1e-6 { 0.0 } else { delta / max };
    [h, s, max]
}

/// Converts HSV `(hue 0..360, sat 0..1, val 0..1)` to sRGB `[0..255; 3]`.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn format_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

// ============================================================================
// UNIT TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bresenham_painting_and_mirror_x_symmetry_work() {
        let cfg = PlayerSkinConfig::default();
        let mut studio = SkinStudioState::new(&cfg);
        studio.paint_region = PaintRegion::Head;
        studio.paint_tool = PaintTool::Pencil;
        studio.brush_size = 1;
        studio.mirror_x = true;
        studio.paint_rgb = [250, 40, 120];

        // Paint diagonal across Face (`HEAD_FRONT` is x = 8..16, y = 8..16)
        studio.paint_line(8, 8, 10, 10);

        for step in 0..=2_u32 {
            assert_eq!(studio.get_px_rgb(8 + step, 8 + step), [250, 40, 120]);
            let mirrored_x = 15 - step;
            assert_eq!(studio.get_px_rgb(mirrored_x, 8 + step), [250, 40, 120]);
        }
    }

    #[test]
    fn flood_fill_is_strictly_bounded_to_clicked_uv_guide() {
        let cfg = PlayerSkinConfig::default();
        let mut studio = SkinStudioState::new(&cfg);
        for y in 0..SKIN_SIZE {
            for x in 0..SKIN_SIZE {
                studio.set_px_rgba(x, y, [40, 50, 60, 255]);
            }
        }
        assert!(studio.flood_fill(10, 10, [165, 217, 194]));
        assert_eq!(studio.get_px_rgb(8, 8), [165, 217, 194]);
        assert_eq!(studio.get_px_rgb(15, 15), [165, 217, 194]);
        assert_eq!(studio.get_px_rgb(7, 10), [40, 50, 60]);
        assert_eq!(studio.get_px_rgb(16, 10), [40, 50, 60]);
        assert_eq!(studio.get_px_rgb(10, 7), [40, 50, 60]);
    }

    #[test]
    fn undo_and_redo_stack_preserve_exact_history_and_cap_at_64() {
        let cfg = PlayerSkinConfig::default();
        let mut studio = SkinStudioState::new(&cfg);
        let original = studio.get_px_rgb(10, 10);

        studio.push_undo_snapshot();
        studio.set_px_rgba(10, 10, [11, 22, 33, 255]);
        studio.push_undo_snapshot();
        studio.set_px_rgba(10, 10, [44, 55, 66, 255]);

        assert!(studio.undo());
        assert_eq!(studio.get_px_rgb(10, 10), [11, 22, 33]);
        assert!(studio.undo());
        assert_eq!(studio.get_px_rgb(10, 10), original);
        assert!(!studio.undo());

        assert!(studio.redo());
        assert_eq!(studio.get_px_rgb(10, 10), [11, 22, 33]);
        assert!(studio.redo());
        assert_eq!(studio.get_px_rgb(10, 10), [44, 55, 66]);
        assert!(!studio.redo());

        for i in 0..80_u8 {
            studio.push_undo_snapshot();
            studio.set_px_rgba(10, 10, [i, i, i, 255]);
        }
        assert_eq!(studio.undo_stack.len(), MAX_UNDO_HISTORY);
    }

    #[test]
    fn png_library_save_refresh_and_import_roundtrip() {
        let tmp = std::env::temp_dir().join("tessera_skin_studio_lib_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let mut cfg = PlayerSkinConfig::default();
        let mut studio = SkinStudioState::new(&cfg);
        studio.set_px_rgba(12, 12, [199, 88, 77, 255]);

        let saved = studio
            .save_current_to_dir(&tmp, "My Custom Ranger!", &mut cfg)
            .expect("save_current_to_dir should succeed");
        assert!(saved.is_file());
        assert_eq!(cfg.active_skin_name, "my_custom_ranger");

        studio.refresh_library(&tmp);
        assert_eq!(studio.saved_skins.len(), 1);
        assert_eq!(studio.saved_skins[0].name, "my_custom_ranger");
        assert_eq!(studio.saved_skins[0].thumb_rgba.len(), 8 * 8 * 4);

        let tmp2 = std::env::temp_dir().join("tessera_skin_studio_lib_import_test");
        let _ = std::fs::remove_dir_all(&tmp2);
        let mut studio2 = SkinStudioState::new(&PlayerSkinConfig::default());
        let imported = studio2
            .import_png_to_dir(&tmp2, &saved, &mut cfg)
            .expect("import_png_to_dir should succeed");
        assert!(imported.is_file());
        assert_eq!(studio2.get_px_rgb(12, 12), [199, 88, 77]);

        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_dir_all(&tmp2);
    }

    #[test]
    fn hsv_and_hex_roundtrip_and_headless_ui_render_all_tabs() {
        assert_eq!(SkinStudioTab::Builder.label(), "Builder");
        assert_eq!(SkinStudioTab::Paint.label(), "Paint");
        assert_eq!(SkinStudioTab::Library.label(), "Saved");
        assert_eq!(TurntableCameraMode::FullBody.label(), "Body");
        assert_eq!(TurntableCameraMode::HeadCloseUp.label(), "Face");
        assert_eq!(TurntableCameraMode::BackView.label(), "Back");
        assert_eq!(TurntableHeldPreview::Stick.label(), "Stick");
        assert_eq!(TurntableHeldPreview::Stick.label_es(), "Palo");

        for rgb in [[165, 217, 194], [186, 156, 119], [239, 150, 111], [16, 22, 24]] {
            let [h, s, v] = rgb_to_hsv(rgb);
            let back = hsv_to_rgb(h, s, v);
            for ch in 0..3 {
                assert!(
                    (rgb[ch] as i32 - back[ch] as i32).abs() <= 1,
                    "HSV roundtrip mismatch: {:?} -> {:?}",
                    rgb,
                    back
                );
            }
            assert_eq!(parse_hex(&format_hex(rgb)), Some(rgb));
        }

        let ctx = egui::Context::default();
        ui_theme::install_tessera_theme(&ctx);
        let mut cfg = PlayerSkinConfig::default();
        let mut studio = SkinStudioState::new(&cfg);
        studio.apply_demo_paint_mark();

        for tab in SkinStudioTab::ALL {
            studio.active_tab = *tab;
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0)));
            let out = ctx.run(input, |ctx| {
                let _ = studio.draw_skin_studio(ctx, &mut cfg);
            });
            assert!(!out.shapes.is_empty(), "{tab:?} tab emitted no shapes");
        }
    }
}
