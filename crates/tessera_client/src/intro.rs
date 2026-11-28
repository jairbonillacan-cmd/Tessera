use devand_core::{ENGINE_NAME, STUDIO_DOMAIN, STUDIO_NAME};

pub const INTRO_DURATION: f32 = 3.6;

/// Renders the cinematic Devand studio opening animation before the Main Menu appears:
/// - Converging isometric voxel mosaic crest (Obsidian, Warm Amber & Emerald facets)
/// - Luminous energy sweep across the crest
/// - Crisp DEVAND · devand.net studio reveal fading seamlessly into the live 3D world
pub fn draw_devand_intro(ctx: &egui::Context, t: f32) -> bool {
    let rect = ctx.screen_rect();
    let center = rect.center();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("devand_intro_splash"),
    ));

    // Fade out smoothly over final 0.7s straight into the live sunlit woodland!
    let master_alpha = if t < 0.25 {
        (t / 0.25).clamp(0.0, 1.0)
    } else if t > INTRO_DURATION - 0.70 {
        ((INTRO_DURATION - t) / 0.70).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let bg_alpha = if t > INTRO_DURATION - 0.70 {
        ((INTRO_DURATION - t) / 0.70).clamp(0.0, 1.0)
    } else {
        1.0
    };

    // Deep obsidian studio backdrop
    painter.rect_filled(
        rect,
        0.0,
        egui::Color32::from_rgba_unmultiplied(7, 10, 16, (bg_alpha * 255.0) as u8),
    );

    // Subtle warm amber & emerald ambient aura expanding behind the emblem
    let aura_t = ((t - 0.25) / 1.4).clamp(0.0, 1.0);
    let aura_r = 70.0 + ease_out_cubic(aura_t) * 145.0;
    painter.circle_filled(
        center - egui::vec2(0.0, 44.0),
        aura_r,
        egui::Color32::from_rgba_unmultiplied(
            245,
            158,
            11,
            (master_alpha * aura_t * 24.0) as u8,
        ),
    );
    painter.circle_filled(
        center - egui::vec2(0.0, 44.0),
        aura_r * 0.62,
        egui::Color32::from_rgba_unmultiplied(
            16,
            185,
            129,
            (master_alpha * aura_t * 26.0) as u8,
        ),
    );

    // 7 isometric mosaic tessera tiles converging smoothly into a geometric "D" / cube emblem
    let emblem_center = center - egui::vec2(0.0, 48.0);
    let tiles: [(f32, f32, f32, [u8; 3]); 7] = [
        // (target_dx, target_dy, delay, rgb)
        (0.0, -34.0, 0.05, [245, 158, 11]),   // Top crown (Warm Amber)
        (-30.0, -17.0, 0.14, [16, 185, 129]), // Upper-left (Emerald)
        (30.0, -17.0, 0.20, [251, 191, 36]),  // Upper-right (Gold)
        (0.0, 0.0, 0.26, [244, 247, 252]),    // Core keystone (Luminous Ivory)
        (-30.0, 17.0, 0.32, [14, 159, 110]),  // Lower-left (Deep Emerald)
        (30.0, 17.0, 0.38, [217, 119, 6]),    // Lower-right (Burnt Amber)
        (0.0, 34.0, 0.44, [56, 189, 248]),    // Bottom prism accent (Sky Cerulean)
    ];

    for (idx, &(dx, dy, delay, rgb)) in tiles.iter().enumerate() {
        let local = ((t - delay) / 0.85).clamp(0.0, 1.0);
        if local <= 0.0 {
            continue;
        }
        let e = ease_out_cubic(local);
        let spread = (1.0 - e) * 140.0;
        let angle = (idx as f32) * 1.1 + (1.0 - e) * 1.4;
        let pos = emblem_center
            + egui::vec2(dx + angle.cos() * spread, dy + angle.sin() * spread - (1.0 - e) * 35.0);
        let s = 14.5 * (0.45 + 0.55 * e);

        // Specular sheen sweeping across emblem at t=1.2..2.2
        let sheen = ((t - 1.25 - (dx + 40.0) * 0.006) * 4.5).abs();
        let boost = (1.0 - sheen.clamp(0.0, 1.0)) * 0.45;
        let r = (rgb[0] as f32 + (255.0 - rgb[0] as f32) * boost) as u8;
        let g = (rgb[1] as f32 + (255.0 - rgb[1] as f32) * boost) as u8;
        let b = (rgb[2] as f32 + (255.0 - rgb[2] as f32) * boost) as u8;
        let a = (master_alpha * e * 245.0) as u8;

        draw_iso_cube(&painter, pos, s, [r, g, b], a);
    }

    // Studio Wordmark reveal ("DEVAND" + "devand.net")
    let text_t = ease_out_cubic(((t - 0.85) / 0.85).clamp(0.0, 1.0));
    if text_t > 0.01 {
        let slide = (1.0 - text_t) * 18.0;
        let ta = (master_alpha * text_t * 255.0) as u8;

        painter.text(
            center + egui::vec2(0.0, 44.0 + slide),
            egui::Align2::CENTER_CENTER,
            STUDIO_NAME.to_uppercase(),
            egui::FontId::proportional(44.0),
            egui::Color32::from_rgba_unmultiplied(245, 248, 255, ta),
        );

        let sub_t = ease_out_cubic(((t - 1.25) / 0.70).clamp(0.0, 1.0));
        let sa = (master_alpha * sub_t * 245.0) as u8;
        painter.text(
            center + egui::vec2(0.0, 82.0 + (1.0 - sub_t) * 10.0),
            egui::Align2::CENTER_CENTER,
            format!("{}   ·   POWERED BY {} · VULKAN 1.4", STUDIO_DOMAIN.to_uppercase(), ENGINE_NAME.to_uppercase()),
            egui::FontId::monospace(12.5),
            egui::Color32::from_rgba_unmultiplied(245, 168, 36, sa),
        );

        // Clean expanding Amber divider rule
        let line_w = 135.0 * sub_t;
        painter.line_segment(
            [
                center + egui::vec2(-line_w, 65.0),
                center + egui::vec2(line_w, 65.0),
            ],
            egui::Stroke::new(
                1.5_f32,
                egui::Color32::from_rgba_unmultiplied(16, 185, 129, sa),
            ),
        );
    }

    // Subtle skip hint bottom-center
    if t > 0.5 && t < INTRO_DURATION - 0.5 {
        painter.text(
            egui::pos2(center.x, rect.max.y - 28.0),
            egui::Align2::CENTER_CENTER,
            "Press Space or Click to skip",
            egui::FontId::proportional(11.5),
            egui::Color32::from_rgba_unmultiplied(140, 154, 178, (master_alpha * 140.0) as u8),
        );
    }

    t >= INTRO_DURATION
}

fn draw_iso_cube(
    painter: &egui::Painter,
    c: egui::Pos2,
    s: f32,
    rgb: [u8; 3],
    alpha: u8,
) {
    let w = s * 0.866;
    let h = s * 0.5;
    let top = c + egui::vec2(0.0, -s);
    let ul = c + egui::vec2(-w, -h);
    let ur = c + egui::vec2(w, -h);
    let ll = c + egui::vec2(-w, h);
    let lr = c + egui::vec2(w, h);
    let bot = c + egui::vec2(0.0, s);

    let top_col = egui::Color32::from_rgba_unmultiplied(
        (rgb[0] as f32 * 1.12).min(255.0) as u8,
        (rgb[1] as f32 * 1.12).min(255.0) as u8,
        (rgb[2] as f32 * 1.12).min(255.0) as u8,
        alpha,
    );
    let left_col = egui::Color32::from_rgba_unmultiplied(
        (rgb[0] as f32 * 0.72) as u8,
        (rgb[1] as f32 * 0.72) as u8,
        (rgb[2] as f32 * 0.72) as u8,
        alpha,
    );
    let right_col = egui::Color32::from_rgba_unmultiplied(
        (rgb[0] as f32 * 0.52) as u8,
        (rgb[1] as f32 * 0.52) as u8,
        (rgb[2] as f32 * 0.52) as u8,
        alpha,
    );

    painter.add(egui::Shape::convex_polygon(
        vec![top, ur, c, ul],
        top_col,
        egui::Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![ul, c, bot, ll],
        left_col,
        egui::Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![c, ur, lr, bot],
        right_col,
        egui::Stroke::NONE,
    ));
}

fn ease_out_cubic(x: f32) -> f32 {
    let t = 1.0 - x.clamp(0.0, 1.0);
    1.0 - t * t * t
}
