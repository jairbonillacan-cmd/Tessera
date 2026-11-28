use crate::brand::{colors, BrandTextures};
use devand_core::{ENGINE_NAME, STUDIO_DOMAIN};

pub const INTRO_DURATION: f32 = 3.4;

/// Official **Devand v2 (`devand.net`)** studio opening animation:
/// - Pure `#090909` obsidian canvas with signature radial halftone dot matrix (`#7D7D7D`)
/// - Interlocking geometric Devand L-brackets locking cleanly into place, revealing the official
///   `devand-isologo-blanco.png` horizontal signature & `devand.net` rule
/// - Clean diagonal curtain reveal straight into the live 3D Tessera world
pub fn draw_devand_intro(ctx: &egui::Context, brand: &BrandTextures, t: f32) -> bool {
    let rect = ctx.screen_rect();
    let center = rect.center();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("devand_intro_splash"),
    ));

    let master_alpha = if t < 0.25 {
        (t / 0.25).clamp(0.0, 1.0)
    } else if t > INTRO_DURATION - 0.65 {
        ((INTRO_DURATION - t) / 0.65).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let bg_alpha = if t > INTRO_DURATION - 0.65 {
        ((INTRO_DURATION - t) / 0.65).clamp(0.0, 1.0)
    } else {
        1.0
    };

    // Pure Devand v2 `#090909` studio entry screen
    painter.rect_filled(
        rect,
        0.0,
        egui::Color32::from_rgba_unmultiplied(
            colors::DEVAND_BG.r(),
            colors::DEVAND_BG.g(),
            colors::DEVAND_BG.b(),
            (bg_alpha * 255.0) as u8,
        ),
    );

    // Signature devand.net radial halftone dot grid
    let spacing = 18.0f32;
    let max_rx = rect.width() * 0.44;
    let max_ry = rect.height() * 0.44;
    let cols = (rect.width() / spacing).ceil() as i32;
    let rows = (rect.height() / spacing).ceil() as i32;
    let halftone_t = ease_out_cubic((t / 0.9).clamp(0.0, 1.0));
    for r in 0..=rows {
        let py = rect.min.y + r as f32 * spacing;
        let dy = (py - center.y) / max_ry.max(1.0);
        if dy * dy > 1.15 {
            continue;
        }
        for c in 0..=cols {
            let px = rect.min.x + c as f32 * spacing;
            let dx = (px - center.x) / max_rx.max(1.0);
            let d2 = dx * dx + dy * dy;
            if d2 > 1.15 {
                continue;
            }
            let radial = (1.0 - (d2 / 1.15).sqrt()).clamp(0.0, 1.0);
            let a = (radial * radial * 105.0 * halftone_t * master_alpha) as u8;
            if a > 3 {
                painter.circle_filled(
                    egui::pos2(px, py),
                    1.25 + radial * 0.55,
                    egui::Color32::from_rgba_unmultiplied(0x7D, 0x7D, 0x7D, a),
                );
            }
        }
    }

    // Phase 1 (0.10..1.15s): Two interlocking white geometric Devand L-brackets converge cleanly!
    let lock_t = ease_out_cubic(((t - 0.12) / 0.78).clamp(0.0, 1.0));
    let logo_reveal_t = ease_out_cubic(((t - 0.85) / 0.65).clamp(0.0, 1.0));

    if let Some((tex, [tw, th])) = &brand.devand_isologo {
        // Draw animated interlocking L-brackets briefly before seamlessly locking into the full official isologo
        let bracket_fade = (1.0 - logo_reveal_t).clamp(0.0, 1.0) * master_alpha;
        if bracket_fade > 0.02 {
            draw_devand_brackets(
                &painter,
                center - egui::vec2(0.0, 18.0),
                1.0,
                (1.0 - lock_t) * 44.0,
                (bracket_fade * 255.0) as u8,
            );
        }

        // Official horizontal Devand v2 Isologo (`devand-isologo-blanco.png`)
        if logo_reveal_t > 0.01 {
            let target_w = 340.0f32.min(rect.width() * 0.45);
            let aspect = (*th / tw.max(1.0)).max(0.05);
            let target_h = target_w * aspect;
            let slide_y = (1.0 - logo_reveal_t) * 14.0;
            let logo_rect = egui::Rect::from_center_size(
                center + egui::vec2(0.0, -14.0 + slide_y),
                egui::vec2(target_w, target_h),
            );
            let a = (logo_reveal_t * master_alpha * 255.0) as u8;
            painter.image(
                tex.id(),
                logo_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::from_rgba_unmultiplied(
                    colors::DEVAND_TEXT.r(),
                    colors::DEVAND_TEXT.g(),
                    colors::DEVAND_TEXT.b(),
                    a,
                ),
            );
        }
    } else {
        // Vector fallback using exact Devand v2 interlocking L-brackets + bold lowercase wordmark
        draw_devand_brackets(
            &painter,
            center - egui::vec2(0.0, 44.0),
            1.1,
            (1.0 - lock_t) * 42.0,
            (lock_t * master_alpha * 255.0) as u8,
        );
        if logo_reveal_t > 0.01 {
            painter.text(
                center + egui::vec2(0.0, 26.0 + (1.0 - logo_reveal_t) * 12.0),
                egui::Align2::CENTER_CENTER,
                "devand",
                egui::FontId::proportional(44.0),
                egui::Color32::from_rgba_unmultiplied(
                    colors::DEVAND_TEXT.r(),
                    colors::DEVAND_TEXT.g(),
                    colors::DEVAND_TEXT.b(),
                    (logo_reveal_t * master_alpha * 255.0) as u8,
                ),
            );
        }
    }

    // Minimalist monochrome divider rule & `devand.net` technical colophon
    let sub_t = ease_out_cubic(((t - 1.15) / 0.65).clamp(0.0, 1.0));
    if sub_t > 0.01 {
        let sa = (master_alpha * sub_t * 255.0) as u8;
        let half_w = 165.0 * sub_t;
        painter.line_segment(
            [
                center + egui::vec2(-half_w, 46.0),
                center + egui::vec2(half_w, 46.0),
            ],
            egui::Stroke::new(
                1.0_f32,
                egui::Color32::from_rgba_unmultiplied(
                    colors::DEVAND_RULE.r().saturating_add(30),
                    colors::DEVAND_RULE.g().saturating_add(30),
                    colors::DEVAND_RULE.b().saturating_add(30),
                    sa,
                ),
            ),
        );
        painter.text(
            center + egui::vec2(0.0, 68.0 + (1.0 - sub_t) * 8.0),
            egui::Align2::CENTER_CENTER,
            format!(
                "{}   /   {} · VULKAN 1.4",
                STUDIO_DOMAIN,
                ENGINE_NAME.to_uppercase()
            ),
            egui::FontId::monospace(12.0),
            egui::Color32::from_rgba_unmultiplied(
                colors::DEVAND_MUTED.r(),
                colors::DEVAND_MUTED.g(),
                colors::DEVAND_MUTED.b(),
                sa,
            ),
        );
    }

    if t > 0.45 && t < INTRO_DURATION - 0.45 {
        painter.text(
            egui::pos2(center.x, rect.max.y - 28.0),
            egui::Align2::CENTER_CENTER,
            "Press Space or Click to skip",
            egui::FontId::monospace(11.0),
            egui::Color32::from_rgba_unmultiplied(112, 112, 112, (master_alpha * 180.0) as u8),
        );
    }

    t >= INTRO_DURATION
}

/// Draws the signature geometric interlocking L-brackets of Devand v2 (`devand-isotipo-blanco`).
fn draw_devand_brackets(
    painter: &egui::Painter,
    center: egui::Pos2,
    scale: f32,
    offset: f32,
    alpha: u8,
) {
    let col = egui::Color32::from_rgba_unmultiplied(0xF4, 0xF4, 0xF4, alpha);
    let thick = 16.0 * scale;
    let arm_w = 50.0 * scale;
    let arm_h = 40.0 * scale;

    // Upper-left L-bracket (`┌`) sliding in from top-left
    let ul = center + egui::vec2(-38.0 * scale - offset, -30.0 * scale - offset * 0.6);
    painter.rect_filled(
        egui::Rect::from_min_size(ul, egui::vec2(arm_w, thick)),
        0.0,
        col,
    );
    painter.rect_filled(
        egui::Rect::from_min_size(ul, egui::vec2(thick, arm_h)),
        0.0,
        col,
    );

    // Lower-right L-bracket (`┘`) sliding in from bottom-right
    let lr = center + egui::vec2(38.0 * scale + offset, 30.0 * scale + offset * 0.6);
    painter.rect_filled(
        egui::Rect::from_min_max(lr - egui::vec2(arm_w, thick), lr),
        0.0,
        col,
    );
    painter.rect_filled(
        egui::Rect::from_min_max(lr - egui::vec2(thick, arm_h), lr),
        0.0,
        col,
    );
}

fn ease_out_cubic(x: f32) -> f32 {
    let t = 1.0 - x.clamp(0.0, 1.0);
    1.0 - t * t * t
}
