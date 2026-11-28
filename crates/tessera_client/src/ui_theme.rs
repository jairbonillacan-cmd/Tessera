//! Handcrafted **Tessera v2** Minimalist Studio UI Theme, Embedded Typography,
//! Smoked-Obsidian Surfaces, and Calm Custom Game Widgets for `egui`.
//!
//! Grounded in the official Tessera v2 palette:
//! - Basalto `#101618`, Pizarra `#232E30`, Hueso `#F1E9D6`, Pátina `#A5D9C2`,
//!   Bronce `#BA9C77`, Brasa `#EF966F`.
//! - Embedded IBM Plex Sans (Regular + SemiBold) and IBM Plex Mono typography.
//! - Clean `6 px` rounded smoked-obsidian panels, whisper-thin `1 px` hairlines,
//!   velvety scrims, slim rails with circular thumbs, and zero sci-fi clutter.

use std::ops::RangeInclusive;
use std::sync::Arc;

use egui::epaint::{Mesh, Vertex};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    Painter, Pos2, Rect, Response, Sense, Shadow, Shape, Stroke, StrokeKind, TextStyle, Ui, Vec2,
    Visuals, pos2, vec2,
};

// ============================================================================
// OFFICIAL TESSERA V2 COLOR PALETTE
// ============================================================================

/// Primary dark smoked-obsidian surface (`#101618`).
pub const BASALTO: Color32 = Color32::from_rgb(16, 22, 24);
/// Deeper obsidian recessed track and outer scrim tone (`#0A0E10`).
pub const BASALTO_DEEP: Color32 = Color32::from_rgb(10, 14, 16);
/// Quiet elevated slate for active cards and selected pills (`#232E30`).
pub const PIZARRA: Color32 = Color32::from_rgb(35, 46, 48);
/// Softer slate tone for subtle resting cards (`#1A2325`).
pub const PIZARRA_SOFT: Color32 = Color32::from_rgb(26, 35, 37);
/// Lifted slate for hovered secondary controls (`#303F42`).
pub const PIZARRA_BRIGHT: Color32 = Color32::from_rgb(48, 63, 66);
/// Warm carved-limestone primary foreground text (`#F1E9D6`).
pub const HUESO: Color32 = Color32::from_rgb(241, 233, 214);
/// Muted limestone secondary copy and subtle metadata (`#B8B3A5`).
pub const HUESO_DIM: Color32 = Color32::from_rgb(184, 179, 165);
/// Calm oxidized-copper primary accent (`#A5D9C2`).
pub const PATINA: Color32 = Color32::from_rgb(165, 217, 194);
/// Gently lifted Pátina for hovered hero CTAs (`#BCE8D4`).
pub const PATINA_BRIGHT: Color32 = Color32::from_rgb(188, 232, 212);
/// Muted oxidized teal for understated accents (`#49645A`).
pub const PATINA_DEEP: Color32 = Color32::from_rgb(73, 100, 90);
/// Subtle translucent Pátina selection highlight (premultiplied `#A5D9C2` @ alpha=48).
pub const PATINA_GLOW: Color32 = Color32::from_rgba_premultiplied(31, 41, 36, 48);
/// Warm bronze for understated editorial metadata (`#BA9C77`).
pub const BRONCE: Color32 = Color32::from_rgb(186, 156, 119);
/// Warm terracotta ember for destructive or quit actions (`#EF966F`).
pub const BRASA: Color32 = Color32::from_rgb(239, 150, 111);
/// Whisper-thin `rgba(255, 255, 255, 22)` hairline border for smoked-obsidian panels.
pub const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);

/// Standard timeless panel/control corner radius (`6 px`).
const PANEL_RADIUS: CornerRadius = CornerRadius::same(6);

// ============================================================================
// EMBEDDED STUDIO TYPOGRAPHY (IBM PLEX SANS + MONO)
// ============================================================================

const FONT_IBM_SANS_REGULAR: &[u8] =
    include_bytes!("../../../assets/launcher/fonts/IBMPlexSans-Regular.ttf");
const FONT_IBM_SANS_SEMIBOLD: &[u8] =
    include_bytes!("../../../assets/launcher/fonts/IBMPlexSans-SemiBold.ttf");
const FONT_IBM_MONO_REGULAR: &[u8] =
    include_bytes!("../../../assets/launcher/fonts/IBMPlexMono-Regular.ttf");

/// Custom `egui::FontFamily::Name` key registered for IBM Plex Sans SemiBold.
pub const FONT_FAMILY_SEMIBOLD: &str = "semibold";

/// Returns a `FontId` for the embedded IBM Plex Sans SemiBold weight.
#[inline]
pub fn font_semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_FAMILY_SEMIBOLD.into()))
}

/// Returns a `FontId` for the embedded IBM Plex Sans Regular body weight.
#[inline]
pub fn font_regular(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Returns a `FontId` for the embedded IBM Plex Mono technical/readout weight.
#[inline]
pub fn font_mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Installs the official **Tessera v2** embedded typography (`IBMPlexSans-Regular`,
/// `IBMPlexSans-SemiBold`, `IBMPlexMono-Regular`) and calm smoked-obsidian `Visuals`
/// onto the `egui::Context`. Call once during startup (idempotent if called again).
pub fn install_tessera_theme(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        "tessera_sans_regular".to_owned(),
        Arc::new(FontData::from_static(FONT_IBM_SANS_REGULAR)),
    );
    fonts.font_data.insert(
        "tessera_sans_semibold".to_owned(),
        Arc::new(FontData::from_static(FONT_IBM_SANS_SEMIBOLD)),
    );
    fonts.font_data.insert(
        "tessera_mono_regular".to_owned(),
        Arc::new(FontData::from_static(FONT_IBM_MONO_REGULAR)),
    );

    if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
        family.insert(0, "tessera_sans_regular".to_owned());
    }
    if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
        family.insert(0, "tessera_mono_regular".to_owned());
    }

    let mut semibold_chain = vec![
        "tessera_sans_semibold".to_owned(),
        "tessera_sans_regular".to_owned(),
    ];
    if let Some(prop) = fonts.families.get(&FontFamily::Proportional) {
        for fallback in prop {
            if !semibold_chain.contains(fallback) {
                semibold_chain.push(fallback.clone());
            }
        }
    }
    fonts
        .families
        .insert(FontFamily::Name(FONT_FAMILY_SEMIBOLD.into()), semibold_chain);

    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(TextStyle::Heading, font_semibold(20.0));
    style.text_styles.insert(TextStyle::Body, font_regular(14.0));
    style.text_styles.insert(TextStyle::Button, font_semibold(13.5));
    style.text_styles.insert(TextStyle::Monospace, font_mono(12.0));
    style.text_styles.insert(TextStyle::Small, font_regular(11.5));

    style.spacing.item_spacing = vec2(8.0, 6.0);
    style.spacing.button_padding = vec2(12.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(14);
    style.spacing.scroll.floating = true;
    style.spacing.scroll.bar_width = 4.0;
    style.spacing.scroll.handle_min_length = 24.0;
    style.spacing.scroll.bar_inner_margin = 4.0;
    style.spacing.scroll.bar_outer_margin = 2.0;

    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(HUESO);
    visuals.hyperlink_color = PATINA;
    visuals.warn_fg_color = BRONCE;
    visuals.error_fg_color = BRASA;

    visuals.window_fill = with_alpha(BASALTO, 232);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.window_corner_radius = PANEL_RADIUS;
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;

    visuals.panel_fill = with_alpha(BASALTO, 228);
    visuals.faint_bg_color = PIZARRA_SOFT;
    visuals.extreme_bg_color = BASALTO_DEEP;
    visuals.code_bg_color = BASALTO_DEEP;

    visuals.selection.bg_fill = PATINA_GLOW;
    visuals.selection.stroke = Stroke::new(1.0_f32, with_alpha(PATINA, 170));

    visuals.widgets.noninteractive.bg_fill = with_alpha(BASALTO, 224);
    visuals.widgets.noninteractive.weak_bg_fill = PIZARRA_SOFT;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, HUESO);
    visuals.widgets.noninteractive.corner_radius = PANEL_RADIUS;

    visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 10);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 8);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, HUESO);
    visuals.widgets.inactive.corner_radius = PANEL_RADIUS;

    visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 18);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 16);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 42));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, HUESO);
    visuals.widgets.hovered.corner_radius = PANEL_RADIUS;

    visuals.widgets.active.bg_fill = PIZARRA;
    visuals.widgets.active.weak_bg_fill = PIZARRA;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, with_alpha(PATINA, 160));
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, HUESO);
    visuals.widgets.active.corner_radius = PANEL_RADIUS;

    visuals.widgets.open.bg_fill = PIZARRA;
    visuals.widgets.open.weak_bg_fill = PIZARRA;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 36));
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, HUESO);
    visuals.widgets.open.corner_radius = PANEL_RADIUS;

    style.visuals = visuals;
    ctx.set_style(style);
}

// ============================================================================
// COLOR & GEOMETRY HELPERS
// ============================================================================

/// Returns `color` with its alpha replaced (unmultiplied sRGBA -> premultiplied `Color32`).
#[inline]
pub fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

/// Linearly interpolates two colors in unmultiplied sRGBA space.
#[inline]
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let mix = |u: u8, v: u8| -> u8 {
        (u as f32 + (v as f32 - u as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(mix(ar, br), mix(ag, bg), mix(ab, bb), mix(aa, ba))
}

// ============================================================================
// SMOKED-OBSIDIAN SURFACES, GEOMETRY & ATMOSPHERIC PRIMITIVES
// ============================================================================

/// Builds a convex clockwise polygon for `rect` with 45-degree corner cuts.
///
/// Retained for full API compatibility; `cut` is clamped to half the shorter side and adjacent
/// duplicate vertices are removed so the polygon is always strictly convex and non-degenerate.
pub fn chamfered_poly(rect: Rect, cut: f32) -> Vec<Pos2> {
    let w = rect.width().max(0.0);
    let h = rect.height().max(0.0);
    let c = cut.clamp(0.0, (w * 0.5).min(h * 0.5));

    if c <= 0.05 {
        return vec![
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ];
    }

    let raw = [
        pos2(rect.min.x + c, rect.min.y),
        pos2(rect.max.x - c, rect.min.y),
        pos2(rect.max.x, rect.min.y + c),
        pos2(rect.max.x, rect.max.y - c),
        pos2(rect.max.x - c, rect.max.y),
        pos2(rect.min.x + c, rect.max.y),
        pos2(rect.min.x, rect.max.y - c),
        pos2(rect.min.x, rect.min.y + c),
    ];

    let mut out = Vec::with_capacity(8);
    for pt in raw {
        if out
            .last()
            .is_none_or(|prev: &Pos2| prev.distance_sq(pt) > 1e-4)
        {
            out.push(pt);
        }
    }
    if out.len() > 2 && out[0].distance_sq(*out.last().unwrap()) <= 1e-4 {
        out.pop();
    }
    out
}

/// Paints a timeless, understated `6 px` rounded smoked-obsidian panel with a soft outer
/// shadow, whisper-thin `1 px` hairline border, and an ultra-faint `1 px` top inner highlight
/// (zero angular bevels, zero heavy neon bars, zero corner triangles).
pub fn paint_chamfered_panel(
    painter: &Painter,
    rect: Rect,
    _cut: f32,
    fill: Color32,
    border: Color32,
    top_accent: Option<Color32>,
) {
    // Soft restrained outer shadow grounding the panel quietly above the live world
    for &(expand, alpha) in &[(7.0_f32, 14_u8), (3.0_f32, 32_u8)] {
        let shadow_rect = rect.expand(expand).translate(vec2(0.0, expand * 0.35));
        painter.rect_filled(
            shadow_rect,
            CornerRadius::same(6 + expand as u8),
            with_alpha(BASALTO_DEEP, alpha),
        );
    }

    // Primary smoked-obsidian rounded fill
    painter.rect_filled(rect, PANEL_RADIUS, fill);

    // Ultra-faint 1px top inner highlight (gently tinted if top_accent is supplied)
    let tx0 = rect.min.x + 6.0;
    let tx1 = rect.max.x - 6.0;
    if tx1 > tx0 {
        let sheen = match top_accent {
            Some(accent) => with_alpha(lerp_color(HUESO, accent, 0.35), 24),
            None => Color32::from_rgba_unmultiplied(255, 255, 255, 16),
        };
        painter.line_segment(
            [pos2(tx0, rect.min.y + 1.0), pos2(tx1, rect.min.y + 1.0)],
            Stroke::new(1.0_f32, sheen),
        );
    }

    // Whisper-thin 1px border (uses caller border or clean rgba(255,255,255,22) fallback)
    let edge = if border == Color32::TRANSPARENT {
        BORDER_SUBTLE
    } else {
        border
    };
    painter.rect_stroke(rect, PANEL_RADIUS, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
}

/// Paints a smooth vertex-colored horizontal scrim fading from velvety Basalto on the left
/// smoothly down to `alpha = 0` over the live sunlit 3D world — zero harsh slab border.
pub fn paint_horizontal_scrim(
    painter: &Painter,
    screen: Rect,
    solid_w: f32,
    fade_w: f32,
    max_alpha: u8,
) {
    if screen.width() <= 0.0 || screen.height() <= 0.0 || max_alpha == 0 {
        return;
    }

    let x0 = screen.min.x;
    let x1 = (x0 + solid_w.max(0.0)).min(screen.max.x);
    let fade = fade_w.max(1.0);
    let stops: [(f32, f32); 6] = [
        (x0, 1.00),
        (x1, 0.94),
        ((x1 + fade * 0.25).min(screen.max.x), 0.72),
        ((x1 + fade * 0.55).min(screen.max.x), 0.36),
        ((x1 + fade * 0.80).min(screen.max.x), 0.11),
        ((x1 + fade).min(screen.max.x), 0.00),
    ];

    let mut mesh = Mesh::default();
    let uv = egui::epaint::WHITE_UV;

    for (i, &(x, frac)) in stops.iter().enumerate() {
        let a = ((max_alpha as f32) * frac).round().clamp(0.0, 255.0) as u8;
        let base = if i == 0 { BASALTO_DEEP } else { BASALTO };
        let col = if a == 0 {
            Color32::TRANSPARENT
        } else {
            with_alpha(base, a)
        };
        mesh.vertices.push(Vertex {
            pos: pos2(x, screen.min.y),
            uv,
            color: col,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(x, screen.max.y),
            uv,
            color: col,
        });
    }

    for i in 0..(stops.len() - 1) {
        let base = (i * 2) as u32;
        mesh.indices
            .extend_from_slice(&[base, base + 2, base + 3, base, base + 3, base + 1]);
    }

    painter.add(Shape::mesh(mesh));
}

/// Paints a subtle cinematic radial edge vignette (transparent center fading smoothly to deep
/// Basalto along screen edges and corners) for Pause, Inventory, and modal overlays.
pub fn paint_radial_vignette(painter: &Painter, screen: Rect, alpha: u8) {
    if screen.width() <= 0.0 || screen.height() <= 0.0 || alpha == 0 {
        return;
    }

    let c = screen.center();
    let hw = screen.width() * 0.5;
    let hh = screen.height() * 0.5;
    let inner_rx = hw * 0.54;
    let inner_ry = hh * 0.52;

    let edge_col = with_alpha(
        BASALTO_DEEP,
        (alpha as f32 * 0.78).round().clamp(0.0, 255.0) as u8,
    );
    let corner_col = with_alpha(BASALTO_DEEP, alpha);
    let center_col = with_alpha(
        BASALTO_DEEP,
        (alpha as f32 * 0.16).round().clamp(0.0, 255.0) as u8,
    );

    let outer = [
        (pos2(screen.min.x, screen.min.y), corner_col),
        (pos2(c.x, screen.min.y), edge_col),
        (pos2(screen.max.x, screen.min.y), corner_col),
        (pos2(screen.max.x, c.y), edge_col),
        (pos2(screen.max.x, screen.max.y), corner_col),
        (pos2(c.x, screen.max.y), edge_col),
        (pos2(screen.min.x, screen.max.y), corner_col),
        (pos2(screen.min.x, c.y), edge_col),
    ];

    let inner = [
        pos2(c.x - inner_rx, c.y - inner_ry),
        pos2(c.x, c.y - inner_ry),
        pos2(c.x + inner_rx, c.y - inner_ry),
        pos2(c.x + inner_rx, c.y),
        pos2(c.x + inner_rx, c.y + inner_ry),
        pos2(c.x, c.y + inner_ry),
        pos2(c.x - inner_rx, c.y + inner_ry),
        pos2(c.x - inner_rx, c.y),
    ];

    let uv = egui::epaint::WHITE_UV;
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: c,
        uv,
        color: center_col,
    });
    for &p in &inner {
        mesh.vertices.push(Vertex {
            pos: p,
            uv,
            color: center_col,
        });
    }
    for &(p, col) in &outer {
        mesh.vertices.push(Vertex {
            pos: p,
            uv,
            color: col,
        });
    }

    for i in 0..8_u32 {
        let next = (i + 1) % 8;
        let i0 = 1 + i;
        let i1 = 1 + next;
        let o0 = 9 + i;
        let o1 = 9 + next;
        mesh.indices.extend_from_slice(&[0, i0, i1]);
        mesh.indices.extend_from_slice(&[i0, o0, o1, i0, o1, i1]);
    }

    painter.add(Shape::mesh(mesh));
}

/// Paints a clean `1 px` horizontal hairline divider (`rgba(241, 233, 214, 20)`).
pub fn paint_incision_divider(painter: &Painter, rect: Rect, _accent: Color32) {
    if rect.width() < 4.0 {
        return;
    }
    let y = rect.center().y.round();
    painter.line_segment(
        [pos2(rect.min.x, y), pos2(rect.max.x, y)],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(241, 233, 214, 20)),
    );
}

/// Paints a crisp custom vector checkmark using pure painter strokes (zero font glyph risk).
pub fn paint_checkmark(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.5;
    let pts = vec![
        pos2(center.x - r * 0.72, center.y + r * 0.05),
        pos2(center.x - r * 0.14, center.y + r * 0.62),
        pos2(center.x + r * 0.80, center.y - r * 0.58),
    ];
    painter.add(Shape::line(
        pts,
        Stroke::new((size * 0.19).clamp(1.4, 2.2), color),
    ));
}

/// Paints a crisp custom vector right-facing chevron (`>`) using pure painter strokes.
pub fn paint_chevron_right(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.5;
    let pts = vec![
        pos2(center.x - r * 0.42, center.y - r * 0.72),
        pos2(center.x + r * 0.48, center.y),
        pos2(center.x - r * 0.42, center.y + r * 0.72),
    ];
    painter.add(Shape::line(
        pts,
        Stroke::new((size * 0.16).clamp(1.2, 2.0), color),
    ));
}

/// Kept as an intentional minimalist no-op so inventory slots and panels stay clean and
/// uncluttered without bracket triangles (preserves full public API compatibility).
pub fn paint_corner_notches(_painter: &Painter, _rect: Rect, _len: f32, _stroke: Stroke) {}

// ============================================================================
// MINIMALIST HAND-PAINTED STUDIO GAME WIDGETS
// ============================================================================

/// Primary `6 px` rounded **Pátina** CTA button with crisp **Basalto** SemiBold typography
/// and a calm hover lift.
pub fn cta_button(ui: &mut Ui, label: &str, size: Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered());
        let press_t = ui.ctx().animate_bool_responsive(
            response.id.with("press"),
            response.is_pointer_button_down_on(),
        );
        let painter = ui.painter();

        let base_fill = lerp_color(PATINA, PATINA_BRIGHT, hover_t);
        let fill = lerp_color(base_fill, Color32::from_rgb(142, 196, 173), press_t * 0.6);
        painter.rect_filled(rect, PANEL_RADIUS, fill);

        // Subtle 1px top highlight sheen
        let tx0 = rect.min.x + 6.0;
        let tx1 = rect.max.x - 6.0;
        if tx1 > tx0 {
            painter.line_segment(
                [pos2(tx0, rect.min.y + 1.0), pos2(tx1, rect.min.y + 1.0)],
                Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(255, 255, 255, (44.0 + 28.0 * hover_t) as u8),
                ),
            );
        }

        let text_size = (rect.height() * 0.37).clamp(13.5, 16.0);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font_semibold(text_size),
            BASALTO,
        );
    }

    response
}

/// Clean minimalist editorial menu row (`6 px` rounded pill, transparent at rest -> soft
/// `rgba(255, 255, 255, 10)` wash on hover, crisp `15 px` Regular -> SemiBold `HUESO` text,
/// and an understated `2 px` left bar strictly when hovered or active).
pub fn nav_item(
    ui: &mut Ui,
    label: &str,
    subtitle: Option<&str>,
    active: bool,
    danger: bool,
    width: f32,
) -> Response {
    let height = if subtitle.is_some() { 44.0 } else { 34.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered());
        let active_t = ui
            .ctx()
            .animate_bool_responsive(response.id.with("act"), active);
        let lit = hover_t.max(active_t);
        let accent = if danger { BRASA } else { PATINA };
        let painter = ui.painter();

        // Transparent at rest; quiet 6px rounded smoked-glass pill on hover/active
        if lit > 0.01 {
            let fill = if danger {
                Color32::from_rgba_unmultiplied(239, 150, 111, (16.0 * lit).round() as u8)
            } else {
                let a = (10.0 * hover_t).max(16.0 * active_t).round() as u8;
                Color32::from_rgba_unmultiplied(255, 255, 255, a)
            };
            painter.rect_filled(rect, PANEL_RADIUS, fill);

            // Clean 2px left vertical indicator strictly on hover/active
            let bar_inset = 7.0;
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(rect.min.x + 2.0, rect.min.y + bar_inset),
                    pos2(rect.min.x + 4.0, rect.max.y - bar_inset),
                ),
                CornerRadius::same(1),
                with_alpha(accent, (230.0 * lit).round().clamp(0.0, 255.0) as u8),
            );
        }

        let text_x = rect.min.x + 14.0;
        let label_col = if danger {
            lerp_color(HUESO_DIM, BRASA, lit)
        } else {
            lerp_color(HUESO_DIM, HUESO, lit)
        };
        let label_font = if lit > 0.35 {
            font_semibold(15.0)
        } else {
            font_regular(15.0)
        };

        if let Some(sub) = subtitle {
            painter.text(
                pos2(text_x, rect.min.y + 15.0),
                Align2::LEFT_CENTER,
                label,
                label_font,
                label_col,
            );
            let sub_col = lerp_color(
                with_alpha(HUESO_DIM, 150),
                if danger {
                    with_alpha(BRASA, 190)
                } else {
                    HUESO_DIM
                },
                lit,
            );
            painter.text(
                pos2(text_x, rect.min.y + 32.0),
                Align2::LEFT_CENTER,
                sub,
                font_regular(11.0),
                sub_col,
            );
        } else {
            painter.text(
                pos2(text_x, rect.center().y),
                Align2::LEFT_CENTER,
                label,
                label_font,
                label_col,
            );
        }
    }

    response
}

/// Clean `6 px` rounded segmented tab pill without oversized glowing bars.
pub fn pill_tab(ui: &mut Ui, label: &str, active: bool) -> Response {
    let measure_font = font_semibold(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), measure_font, HUESO);
    let desired = vec2((galley.size().x + 22.0).max(56.0), 28.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered());
        let active_t = ui
            .ctx()
            .animate_bool_responsive(response.id.with("act"), active);
        let painter = ui.painter();

        if active_t > 0.01 {
            let fill = lerp_color(
                Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                active_t,
            );
            painter.rect_filled(rect, PANEL_RADIUS, fill);
            painter.rect_stroke(
                rect,
                PANEL_RADIUS,
                Stroke::new(1.0_f32, with_alpha(PATINA, (125.0 * active_t).round() as u8)),
                StrokeKind::Inside,
            );
        } else if hover_t > 0.01 {
            painter.rect_filled(
                rect,
                PANEL_RADIUS,
                Color32::from_rgba_unmultiplied(255, 255, 255, (12.0 * hover_t).round() as u8),
            );
        }

        let font = if active {
            font_semibold(12.5)
        } else {
            font_regular(12.5)
        };
        let text_col = lerp_color(lerp_color(HUESO_DIM, HUESO, hover_t), HUESO, active_t);
        painter.text(rect.center(), Align2::CENTER_CENTER, label, font, text_col);
    }

    response
}

/// Compact `6 px` rounded minimalist secondary action button (Done / Reset / Apply / Export).
pub fn action_button(ui: &mut Ui, label: &str, accent: bool, size: Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered());
        let painter = ui.painter();

        let (fill, border, text_col) = if accent {
            let f = lerp_color(
                with_alpha(PATINA, 34),
                with_alpha(PATINA, 56),
                hover_t,
            );
            let b = lerp_color(with_alpha(PATINA, 115), with_alpha(PATINA, 195), hover_t);
            let t = lerp_color(PATINA, HUESO, hover_t * 0.35);
            (f, b, t)
        } else {
            let f = Color32::from_rgba_unmultiplied(
                255,
                255,
                255,
                (10.0 + 12.0 * hover_t).round() as u8,
            );
            let b = Color32::from_rgba_unmultiplied(
                255,
                255,
                255,
                (22.0 + 24.0 * hover_t).round() as u8,
            );
            (f, b, HUESO)
        };

        painter.rect_filled(rect, PANEL_RADIUS, fill);
        painter.rect_stroke(
            rect,
            PANEL_RADIUS,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let text_size = (rect.height() * 0.40).clamp(11.5, 13.5);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font_semibold(text_size),
            text_col,
        );
    }

    response
}

/// Calm modern sliding toggle pill (quiet Basalto track -> soft Pátina when ON, crisp circular
/// Hueso knob) — completely replaces raw default `egui` checkboxes.
pub fn toggle_switch(ui: &mut Ui, label: &str, value: &mut bool) -> Response {
    let row_w = ui.available_width().max(150.0);
    let (rect, mut response) = ui.allocate_exact_size(vec2(row_w, 30.0), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let on_t = ui.ctx().animate_bool_responsive(response.id, *value);
        let hover_t = ui
            .ctx()
            .animate_bool_responsive(response.id.with("hov"), response.hovered());
        let painter = ui.painter();

        if hover_t > 0.01 {
            painter.rect_filled(
                rect,
                PANEL_RADIUS,
                Color32::from_rgba_unmultiplied(255, 255, 255, (10.0 * hover_t).round() as u8),
            );
        }

        let label_col = lerp_color(HUESO_DIM, HUESO, on_t.max(hover_t * 0.85));
        painter.text(
            pos2(rect.min.x + 6.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font_regular(13.5),
            label_col,
        );

        // Quiet rounded switch pill on right
        let pill_w = 36.0;
        let pill_h = 18.0;
        let pill_rect = Rect::from_center_size(
            pos2(rect.max.x - pill_w * 0.5 - 4.0, rect.center().y),
            vec2(pill_w, pill_h),
        );
        let radius = CornerRadius::same(9);

        let track_fill = lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, 18),
            with_alpha(PATINA, 165),
            on_t,
        );
        let track_border = lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, (28.0 + 20.0 * hover_t) as u8),
            PATINA,
            on_t,
        );
        painter.rect_filled(pill_rect, radius, track_fill);
        painter.rect_stroke(
            pill_rect,
            radius,
            Stroke::new(1.0_f32, track_border),
            StrokeKind::Inside,
        );

        let knob_r = 6.2;
        let kx = egui::lerp((pill_rect.min.x + 9.0)..=(pill_rect.max.x - 9.0), on_t);
        let knob_center = pos2(kx, pill_rect.center().y);
        let knob_col = lerp_color(HUESO_DIM, HUESO, on_t.max(hover_t));
        painter.circle_filled(knob_center, knob_r, knob_col);
    }

    response
}

/// Clean minimalist horizontal slider with slim `3 px` rounded rail, calm Pátina active fill,
/// crisp circular Hueso thumb, and right-aligned monospace readout.
pub fn slider_row(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    suffix: &str,
    decimals: usize,
) -> Response {
    let row_w = ui.available_width().max(160.0);
    let (rect, mut response) = ui.allocate_exact_size(vec2(row_w, 40.0), Sense::click_and_drag());
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    let min_v = *range.start();
    let max_v = *range.end();
    let span = (max_v - min_v).abs();

    let pad_x = 7.0;
    let track_left = rect.min.x + pad_x;
    let track_right = rect.max.x - pad_x;
    let track_w = (track_right - track_left).max(1.0);
    let track_y = rect.max.y - 10.0;

    if (response.clicked() || response.dragged())
        && let Some(pointer) = response.interact_pointer_pos()
        && span > f32::EPSILON
    {
        let frac = ((pointer.x - track_left) / track_w).clamp(0.0, 1.0);
        let updated = min_v + frac * (max_v - min_v);
        if (*value - updated).abs() > f32::EPSILON {
            *value = updated;
            response.mark_changed();
        }
    }

    let norm = if span > f32::EPSILON {
        ((*value - min_v) / (max_v - min_v)).clamp(0.0, 1.0)
    } else {
        0.0
    };

    if ui.is_rect_visible(rect) {
        let active_drag = response.dragged() || response.is_pointer_button_down_on();
        let hover_t = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered() || active_drag);
        let drag_t = ui
            .ctx()
            .animate_bool_responsive(response.id.with("drag"), active_drag);
        let painter = ui.painter();

        // Top row: label left, crisp monospace readout right
        let header_y = rect.min.y + 10.0;
        painter.text(
            pos2(rect.min.x + 2.0, header_y),
            Align2::LEFT_CENTER,
            label,
            font_regular(13.0),
            lerp_color(HUESO_DIM, HUESO, 0.55 + 0.45 * hover_t),
        );

        let readout = format!("{:.prec$}{suffix}", *value, prec = decimals);
        let readout_col = lerp_color(HUESO_DIM, HUESO, hover_t.max(drag_t));
        painter.text(
            pos2(rect.max.x - 2.0, header_y),
            Align2::RIGHT_CENTER,
            readout,
            font_mono(11.5),
            readout_col,
        );

        // Slim 3px rounded rail
        let rail_h = 3.0;
        let rail_rect = Rect::from_min_max(
            pos2(track_left, track_y - rail_h * 0.5),
            pos2(track_right, track_y + rail_h * 0.5),
        );
        let rail_radius = CornerRadius::same(2);
        painter.rect_filled(
            rail_rect,
            rail_radius,
            Color32::from_rgba_unmultiplied(255, 255, 255, 26),
        );

        // Calm Pátina active track fill
        let handle_x = track_left + track_w * norm;
        if handle_x > track_left + 0.5 {
            let fill_rect = Rect::from_min_max(
                pos2(track_left, track_y - rail_h * 0.5),
                pos2(handle_x, track_y + rail_h * 0.5),
            );
            painter.rect_filled(
                fill_rect,
                rail_radius,
                lerp_color(PATINA, PATINA_BRIGHT, hover_t * 0.45),
            );
        }

        // Crisp circular Hueso thumb (zero sci-fi diamond!)
        let thumb_r = 5.5 + 0.8 * hover_t + 0.5 * drag_t;
        let thumb_center = pos2(handle_x, track_y);
        painter.circle_filled(
            thumb_center + vec2(0.0, 1.0),
            thumb_r,
            with_alpha(BASALTO_DEEP, 95),
        );
        painter.circle_filled(thumb_center, thumb_r, HUESO);
        painter.circle_stroke(
            thumb_center,
            thumb_r,
            Stroke::new(
                1.0_f32,
                lerp_color(with_alpha(BASALTO, 130), PATINA, drag_t * 0.75),
            ),
        );
    }

    response
}

/// Quiet tracked uppercase monospace section eyebrow (`10.5 px`) with an optional right-aligned
/// hint and a subtle `1 px` hairline beneath.
pub fn section_label(ui: &mut Ui, title: &str, right_hint: Option<&str>) {
    let width = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 19.0), Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let cy = rect.center().y - 1.0;

        painter.text(
            pos2(rect.min.x, cy),
            Align2::LEFT_CENTER,
            title.to_uppercase(),
            font_mono(10.5),
            with_alpha(HUESO_DIM, 210),
        );

        if let Some(hint) = right_hint {
            painter.text(
                pos2(rect.max.x, cy),
                Align2::RIGHT_CENTER,
                hint,
                font_mono(10.5),
                with_alpha(HUESO_DIM, 175),
            );
        }

        painter.line_segment(
            [pos2(rect.min.x, rect.max.y - 1.0), pos2(rect.max.x, rect.max.y - 1.0)],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(241, 233, 214, 18)),
        );
    }
}

/// Crisp `4 px` rounded color swatch tile with dark inner separation and clean Hueso/Pátina
/// outer selection frame.
pub fn color_swatch(
    ui: &mut Ui,
    rgb: [u8; 3],
    selected: bool,
    size: Vec2,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered());
        let sel_t = ui
            .ctx()
            .animate_bool_responsive(response.id.with("sel"), selected);
        let radius = CornerRadius::same(4);
        let painter = ui.painter();

        // Dark separation backing
        painter.rect_filled(rect, radius, BASALTO_DEEP);

        let inner_rect = rect.shrink(1.5);
        let inner_radius = CornerRadius::same(3);
        let swatch_col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        painter.rect_filled(inner_rect, inner_radius, swatch_col);
        painter.rect_stroke(
            inner_rect,
            inner_radius,
            Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 64)),
            StrokeKind::Inside,
        );

        if sel_t > 0.02 || hover_t > 0.02 {
            let ring_col = lerp_color(with_alpha(HUESO, 175), PATINA, sel_t);
            painter.rect_stroke(
                rect.expand(1.0),
                CornerRadius::same(5),
                Stroke::new(1.2_f32 + 0.4 * sel_t, ring_col),
                StrokeKind::Outside,
            );
        }
    }

    if !tooltip.is_empty() {
        response.on_hover_text(tooltip)
    } else {
        response
    }
}

/// Clean `6 px` rounded 2-line quality/template preset card with calm active Pátina border and
/// understated vector check indicator.
pub fn preset_card(
    ui: &mut Ui,
    title: &str,
    subtitle: &str,
    active: bool,
    width: f32,
) -> Response {
    let height = 52.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered());
        let active_t = ui
            .ctx()
            .animate_bool_responsive(response.id.with("act"), active);
        let painter = ui.painter();

        let idle_fill = Color32::from_rgba_unmultiplied(
            255,
            255,
            255,
            (8.0 + 8.0 * hover_t).round() as u8,
        );
        let active_fill = lerp_color(PIZARRA_SOFT, PATINA, 0.09);
        let fill = lerp_color(idle_fill, active_fill, active_t);
        painter.rect_filled(rect, PANEL_RADIUS, fill);

        let border = lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, (20.0 + 18.0 * hover_t) as u8),
            with_alpha(PATINA, 185),
            active_t,
        );
        painter.rect_stroke(
            rect,
            PANEL_RADIUS,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        if active_t > 0.02 {
            let bc = pos2(rect.max.x - 14.0, rect.min.y + 16.0);
            paint_checkmark(
                painter,
                bc,
                8.0,
                with_alpha(PATINA, (240.0 * active_t).round() as u8),
            );
        }

        let text_x = rect.min.x + 12.0;
        let title_col = lerp_color(HUESO, PATINA_BRIGHT, active_t * 0.35);
        painter.text(
            pos2(text_x, rect.min.y + 18.0),
            Align2::LEFT_CENTER,
            title,
            font_semibold(13.5),
            title_col,
        );
        painter.text(
            pos2(text_x, rect.min.y + 36.0),
            Align2::LEFT_CENTER,
            subtitle,
            font_regular(11.5),
            lerp_color(HUESO_DIM, HUESO, active_t * 0.25),
        );
    }

    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_valid_ttf_or_otf(bytes: &[u8]) -> bool {
        if bytes.len() < 12 {
            return false;
        }
        matches!(
            &bytes[0..4],
            [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"ttcf"
        )
    }

    fn cross_2d(a: Pos2, b: Pos2, c: Pos2) -> f32 {
        (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x)
    }

    #[test]
    fn embedded_fonts_are_non_empty_valid_ttf_blobs() {
        for (name, bytes) in [
            ("IBMPlexSans-Regular.ttf", FONT_IBM_SANS_REGULAR),
            ("IBMPlexSans-SemiBold.ttf", FONT_IBM_SANS_SEMIBOLD),
            ("IBMPlexMono-Regular.ttf", FONT_IBM_MONO_REGULAR),
        ] {
            assert!(
                bytes.len() > 8_000,
                "{name} is unexpectedly small ({} B)",
                bytes.len()
            );
            assert!(
                is_valid_ttf_or_otf(bytes),
                "{name} does not carry a valid TTF/OTF header"
            );
        }
    }

    #[test]
    fn chamfered_poly_produces_valid_clockwise_convex_geometry() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 60.0));
        let poly = chamfered_poly(rect, 8.0);
        assert_eq!(poly.len(), 8);

        for i in 0..poly.len() {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            let c = poly[(i + 2) % poly.len()];
            assert!(
                rect.expand(1e-3).contains(a),
                "vertex {a:?} fell outside rect {rect:?}"
            );
            assert!(
                cross_2d(a, b, c) > 0.0,
                "chamfered_poly must remain strictly convex clockwise at vertex {i}"
            );
        }

        let box_poly = chamfered_poly(rect, 0.0);
        assert_eq!(box_poly.len(), 4);

        let diamond = chamfered_poly(Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 40.0)), 100.0);
        assert_eq!(diamond.len(), 4);
        for i in 0..diamond.len() {
            let a = diamond[i];
            let b = diamond[(i + 1) % diamond.len()];
            let c = diamond[(i + 2) % diamond.len()];
            assert!(cross_2d(a, b, c) > 0.0);
        }
    }

    #[test]
    fn theme_and_all_custom_widgets_run_cleanly_in_headless_egui() {
        let ctx = egui::Context::default();
        install_tessera_theme(&ctx);

        let mut toggle_val = true;
        let mut slider_val = 75.0_f32;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
            ..Default::default()
        };

        let output = ctx.run(input, |ctx| {
            let screen = ctx.screen_rect();
            let bg = ctx.layer_painter(egui::LayerId::background());
            paint_horizontal_scrim(&bg, screen, 380.0, 260.0, 232);
            paint_radial_vignette(&bg, screen, 160);
            paint_chamfered_panel(
                &bg,
                Rect::from_min_size(pos2(32.0, 32.0), vec2(360.0, 620.0)),
                6.0,
                with_alpha(BASALTO, 232),
                BORDER_SUBTLE,
                Some(PATINA),
            );
            paint_incision_divider(
                &bg,
                Rect::from_min_size(pos2(48.0, 96.0), vec2(320.0, 12.0)),
                PATINA,
            );
            paint_corner_notches(
                &bg,
                Rect::from_min_size(pos2(420.0, 32.0), vec2(200.0, 120.0)),
                10.0,
                Stroke::new(1.0_f32, BRONCE),
            );
            paint_chevron_right(&bg, pos2(440.0, 60.0), 8.0, HUESO_DIM);

            egui::CentralPanel::default().show(ctx, |ui| {
                section_label(ui, "EXPLORER STUDIO", Some("v0.9.0"));
                let _ = cta_button(ui, "Play", vec2(260.0, 42.0));
                let _ = nav_item(ui, "Worlds", Some("Flat Playground"), true, false, 260.0);
                let _ = nav_item(ui, "Quit", None, false, true, 260.0);
                let _ = pill_tab(ui, "All", true);
                let _ = pill_tab(ui, "Terrain", false);
                let _ = action_button(ui, "Reset", false, vec2(110.0, 30.0));
                let _ = action_button(ui, "Apply", true, vec2(110.0, 30.0));
                let _ = toggle_switch(ui, "Auto-Rotate Turntable", &mut toggle_val);
                let _ = slider_row(ui, "Field of View", &mut slider_val, 55.0..=110.0, "°", 0);
                let _ = color_swatch(ui, [165, 217, 194], true, vec2(26.0, 26.0), "Patina");
                let _ = preset_card(ui, "Cinematic", "Full rays & shadows", true, 260.0);
            });
        });

        assert!(!output.shapes.is_empty(), "expected painted UI shapes");
        assert!(font_semibold(16.0).family == FontFamily::Name(FONT_FAMILY_SEMIBOLD.into()));
    }
}
