use crate::brand::{colors, BrandTextures};
use std::f32::consts::PI;

pub const INTRO_DURATION: f32 = 4.2;

// Exact normalized bounds of the geometric interlocking bracket mark inside
// `assets/brand/devand/devand-isologo-blanco.png` (1924 x 334 px):
//   x in [26..417]  -> u in [0.01351..0.21674], width = 0.20322, center = 0.11512
//   y in [36..309]  -> v in [0.10778..0.92515], height = 0.81737, center = 0.51647
const MARK_U_CENTER: f32 = 0.11512;
const MARK_V_CENTER: f32 = 0.51647;
const MARK_U_W: f32 = 0.20322;
const MARK_V_H: f32 = 0.81737;
const ISOLOGO_FALLBACK_ASPECT: f32 = 334.0 / 1924.0;
const SOLO_MARK_SCALE: f32 = 1.24;

/// Official **Devand v2** studio opening sequence — pure visual logo choreography, zero text:
/// - `0.00..4.20 s`: Obsidian `#090909` canvas with living outward-blooming radial halftone ripple
/// - `0.22..1.35 s`: Geometric interlocking L-brackets arc smoothly along opposing diagonals with
///   translucent motion-echo trails, lock with subtle spring settle, and trigger an expanding
///   monochrome architectural frame pulse + soft studio bloom
/// - `1.25..2.35 s`: Locked mark glides into exact alignment inside `devand-isologo-blanco.png`
///   while the full official white isologo unveils via clipped horizontal sweep + slanted light sheen
/// - `2.25..3.45 s`: Calm uncluttered studio hero hold with subtle `1.00 -> 1.025` optical breath
/// - `3.45..4.20 s`: Graceful cubic ease-out dissolve unveiling the sunlit live Tessera Main Menu
pub fn draw_devand_intro(ctx: &egui::Context, brand: &BrandTextures, t: f32) -> bool {
    let rect = ctx.screen_rect();
    let center = rect.center();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("devand_intro_splash"),
    ));

    // Phase 4 (3.45..4.20 s): Smooth cubic ease-out dissolve of logo, halftone, and obsidian canvas.
    let logo_exit = 1.0 - ease_out_cubic(((t - 3.45) / 0.58).clamp(0.0, 1.0));
    let halftone_exit = 1.0 - ease_out_cubic(((t - 3.38) / 0.72).clamp(0.0, 1.0));
    let bg_exit = 1.0 - ease_out_cubic(((t - 3.52) / (INTRO_DURATION - 3.52)).clamp(0.0, 1.0));

    // 1. Pure obsidian `#090909` studio canvas
    painter.rect_filled(
        rect,
        0.0,
        egui::Color32::from_rgba_unmultiplied(
            colors::DEVAND_BG.r(),
            colors::DEVAND_BG.g(),
            colors::DEVAND_BG.b(),
            alpha_u8(bg_exit),
        ),
    );

    // 2. Living radial halftone ripple field (outward bloom + lock-impact wave + gentle shimmer)
    draw_halftone_field(&painter, rect, center, t, halftone_exit);

    // Hero isologo target geometry with slow Phase 3 optical breath (1.000 -> 1.025)
    let breath_t = ((t - 1.88) / (3.45 - 1.88)).clamp(0.0, 1.0);
    let dissolve_drift = ease_out_cubic(((t - 3.45) / 0.75).clamp(0.0, 1.0));
    let optical_scale = 1.0 + 0.025 * ease_in_out_sine(breath_t) + 0.007 * dissolve_drift;

    let base_logo_w = 380.0_f32.min(rect.width() * 0.46);
    let aspect = brand
        .devand_isologo
        .as_ref()
        .map(|(_, [tw, th])| (*th / tw.max(1.0)).max(0.05))
        .unwrap_or(ISOLOGO_FALLBACK_ASPECT);
    let base_logo_h = base_logo_w * aspect;
    let logo_w = base_logo_w * optical_scale;
    let logo_h = base_logo_h * optical_scale;
    let logo_rect = egui::Rect::from_center_size(center, egui::vec2(logo_w, logo_h));

    let final_mark_w = logo_w * MARK_U_W;
    let final_mark_h = logo_h * MARK_V_H;
    let final_mark_center = egui::pos2(
        logo_rect.min.x + logo_w * MARK_U_CENTER,
        logo_rect.min.y + logo_h * MARK_V_CENTER,
    );
    let solo_mark_w = base_logo_w * MARK_U_W * SOLO_MARK_SCALE;
    let solo_mark_h = base_logo_h * MARK_V_H * SOLO_MARK_SCALE;

    // 3. Phase 1 Lock Moment (1.04..1.64 s): Expanding monochrome architectural frame pulse
    if t >= 1.04 && t <= 1.66 {
        draw_lock_frame_pulse(&painter, center, solo_mark_w, solo_mark_h, t, logo_exit);
    }

    // Phase 1 entry progress (0.22..1.06 s)
    let lock_raw = ((t - 0.22) / 0.84).clamp(0.0, 1.0);
    let bracket_in = ease_out_cubic(((t - 0.20) / 0.34).clamp(0.0, 1.0));
    let entry_scale = 0.88 + 0.12 * ease_out_cubic(lock_raw);

    if let Some((tex, _)) = &brand.devand_isologo {
        // Phase 2 slide (1.24..1.72 s): locked brackets glide left to exact isologo mark position
        let slide_t = ease_in_out_cubic(((t - 1.24) / 0.48).clamp(0.0, 1.0));
        let mark_center = lerp_pos(center, final_mark_center, slide_t);
        let mark_w = lerp(solo_mark_w, final_mark_w, slide_t) * entry_scale;
        let mark_h = lerp(solo_mark_h, final_mark_h, slide_t) * entry_scale;

        // Subtle translucent motion-echo trails during Phase 1 diagonal approach
        if t >= 0.24 && t <= 1.18 {
            draw_bracket_echo_trails(
                &painter,
                center,
                solo_mark_w,
                solo_mark_h,
                t,
                lock_raw,
                logo_exit,
            );
        }

        let uv_full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let logo_tint = |alpha_f: f32| {
            egui::Color32::from_rgba_unmultiplied(
                colors::DEVAND_TEXT.r(),
                colors::DEVAND_TEXT.g(),
                colors::DEVAND_TEXT.b(),
                alpha_u8(alpha_f),
            )
        };

        if t >= 1.80 {
            // Phase 3 & 4: Unified, spotless, razor-sharp official white Devand isologo
            if logo_exit > 0.005 {
                painter.image(tex.id(), logo_rect, uv_full, logo_tint(logo_exit));
            }
        } else {
            // Split region at u = 0.245 (cleanly inside the empty gap between brackets & 'd')
            let split_x = logo_rect.min.x + logo_w * 0.245;

            // Left mark texture fades in cleanly underneath right as brackets lock into place
            let mark_tex_alpha = smoothstep(1.60, 1.72, t) * logo_exit;
            if mark_tex_alpha > 0.01 {
                let mark_clip = egui::Rect::from_min_max(
                    egui::pos2(logo_rect.min.x - 4.0, logo_rect.min.y - 4.0),
                    egui::pos2(split_x, logo_rect.max.y + 4.0),
                );
                painter
                    .with_clip_rect(mark_clip)
                    .image(tex.id(), logo_rect, uv_full, logo_tint(mark_tex_alpha));
            }

            // Clipped horizontal wordmark unveil (1.34..1.78 s) + ultra-thin 1.5px pure-white laser cursor hairline
            let reveal_t = ease_out_cubic(((t - 1.34) / 0.44).clamp(0.0, 1.0));
            if reveal_t > 0.005 {
                let reveal_right = lerp(split_x, logo_rect.max.x + 6.0, reveal_t);
                let word_clip = egui::Rect::from_min_max(
                    egui::pos2(split_x, logo_rect.min.y - 6.0),
                    egui::pos2(reveal_right, logo_rect.max.y + 6.0),
                );
                painter
                    .with_clip_rect(word_clip)
                    .image(tex.id(), logo_rect, uv_full, logo_tint(logo_exit));

                // Razor-thin vertical pure-white laser hairline dissolving completely to 0 by t = 1.80 s
                let cursor_in = smoothstep(1.34, 1.40, t);
                let cursor_out = 1.0 - smoothstep(1.68, 1.80, t);
                let cursor_alpha = cursor_in * cursor_out * logo_exit;
                if cursor_alpha > 0.01 {
                    draw_reveal_laser_hairline(&painter, reveal_right, logo_rect, cursor_alpha);
                }
            }

            // Crisp geometric brackets crossfade seamlessly out once texture mark is opaque beneath
            let bracket_fade = bracket_in * (1.0 - smoothstep(1.70, 1.79, t)) * logo_exit;
            if bracket_fade > 0.01 {
                let arc_offset = bracket_arc_offset(t, solo_mark_w / 92.0);
                draw_devand_brackets(
                    &painter,
                    mark_center,
                    mark_w,
                    mark_h,
                    arc_offset,
                    alpha_u8(bracket_fade),
                );
            }
        }
    } else {
        // Pure geometric vector fallback — iconic Devand L-brackets only, zero text
        if t >= 0.24 && t <= 1.18 {
            draw_bracket_echo_trails(
                &painter,
                center,
                solo_mark_w,
                solo_mark_h,
                t,
                lock_raw,
                logo_exit,
            );
        }
        let fallback_alpha = bracket_in * logo_exit;
        if fallback_alpha > 0.01 {
            let arc_offset = bracket_arc_offset(t, solo_mark_w / 92.0);
            draw_devand_brackets(
                &painter,
                center,
                solo_mark_w * entry_scale * optical_scale,
                solo_mark_h * entry_scale * optical_scale,
                arc_offset,
                alpha_u8(fallback_alpha),
            );
        }
    }

    t >= INTRO_DURATION
}

/// Living radial halftone dot matrix with outward bloom ripple, lock-impact pulse, and calm breathing.
fn draw_halftone_field(
    painter: &egui::Painter,
    rect: egui::Rect,
    center: egui::Pos2,
    t: f32,
    exit_alpha: f32,
) {
    if exit_alpha <= 0.005 {
        return;
    }

    let spacing = 18.0_f32;
    let max_rx = (rect.width() * 0.45).max(1.0);
    let max_ry = (rect.height() * 0.47).max(1.0);
    let half_cols = (max_rx * 1.08 / spacing).ceil() as i32;
    let half_rows = (max_ry * 1.08 / spacing).ceil() as i32;

    for iy in -half_rows..=half_rows {
        let py = center.y + iy as f32 * spacing;
        let dy = (py - center.y) / max_ry;
        let dy2 = dy * dy;
        if dy2 > 1.12 {
            continue;
        }
        for ix in -half_cols..=half_cols {
            let px = center.x + ix as f32 * spacing;
            let dx = (px - center.x) / max_rx;
            let r2 = dx * dx + dy2;
            if r2 > 1.12 {
                continue;
            }

            let r_norm = (r2 / 1.12).sqrt().clamp(0.0, 1.0);
            let edge = 1.0 - r_norm;

            // Outward concentric bloom wave (0.00..1.10 s)
            let bloom = ease_out_cubic(((t - r_norm * 0.56) / 0.54).clamp(0.0, 1.0));
            if bloom <= 0.01 {
                continue;
            }
            let bloom_crest = (-((t - (0.08 + r_norm * 0.72)) / 0.14).powi(2)).exp();

            // Subtle concentric ripple triggered when the brackets lock (t ~= 1.05 s)
            let impact_crest = if t > 0.96 && t < 2.25 {
                (-(((t - 1.05) - r_norm * 0.64) / 0.13).powi(2)).exp()
            } else {
                0.0
            };

            // Gentle living shimmer breath while on screen
            let shimmer = 0.87 + 0.13 * (t * 1.85 - r_norm * 4.4).sin();

            let base_alpha = edge * edge * 88.0 * shimmer;
            let crest_boost = (bloom_crest * 24.0 + impact_crest * 28.0) * edge;
            let a = ((base_alpha + crest_boost) * bloom * exit_alpha).clamp(0.0, 102.0) as u8;
            if a > 3 {
                let radius = 1.15 + edge * 0.55 + (bloom_crest * 0.35 + impact_crest * 0.42) * edge;
                painter.circle_filled(
                    egui::pos2(px, py),
                    radius,
                    egui::Color32::from_rgba_unmultiplied(
                        colors::DEVAND_MUTED.r(),
                        colors::DEVAND_MUTED.g(),
                        colors::DEVAND_MUTED.b(),
                        a,
                    ),
                );
            }
        }
    }
}

/// Two translucent motion-echo afterimages trailing behind the interlocking brackets during Phase 1.
fn draw_bracket_echo_trails(
    painter: &egui::Painter,
    center: egui::Pos2,
    solo_w: f32,
    solo_h: f32,
    t: f32,
    lock_raw: f32,
    exit_alpha: f32,
) {
    let trail_env =
        smoothstep(0.22, 0.36, t) * (1.0 - smoothstep(0.68, 1.0, lock_raw)) * exit_alpha;
    if trail_env <= 0.01 {
        return;
    }

    let echoes: [(f32, f32); 2] = [(0.105, 0.11), (0.052, 0.23)];
    for (lag, weight) in echoes {
        let sample_t = (t - lag).max(0.22);
        let sample_raw = ((sample_t - 0.22) / 0.84).clamp(0.0, 1.0);
        let sample_scale = 0.88 + 0.12 * ease_out_cubic(sample_raw);
        let offset = bracket_arc_offset(sample_t, solo_w / 92.0);
        draw_devand_brackets(
            painter,
            center,
            solo_w * sample_scale,
            solo_h * sample_scale,
            offset,
            alpha_u8(trail_env * weight),
        );
    }
}

/// Expanding monochrome architectural hairline frame + crisp corner ticks at the lock moment.
fn draw_lock_frame_pulse(
    painter: &egui::Painter,
    center: egui::Pos2,
    mark_w: f32,
    mark_h: f32,
    t: f32,
    exit_alpha: f32,
) {
    let pulses: [(f32, f32, f32, f32); 2] = [
        (1.04, 0.54, 1.15, 0.62), // primary crisp hairline
        (1.11, 0.50, 0.75, 0.30), // subtle secondary echo
    ];

    for (start_t, dur, stroke_w, peak_alpha) in pulses {
        if t < start_t {
            continue;
        }
        let p = ((t - start_t) / dur).clamp(0.0, 1.0);
        if p >= 1.0 {
            continue;
        }
        let expand = ease_out_quart(p);
        let fade = (1.0 - ease_out_cubic(p)).powf(1.35) * peak_alpha * exit_alpha;
        let a = alpha_u8(fade);
        if a < 2 {
            continue;
        }

        let fw = lerp(mark_w + 14.0, mark_w * 2.28 + 38.0, expand);
        let fh = lerp(mark_h + 14.0, mark_h * 2.38 + 34.0, expand);
        let frame = egui::Rect::from_center_size(center, egui::vec2(fw, fh));

        let frame_rgb = if stroke_w > 1.0 {
            colors::DEVAND_TEXT
        } else {
            colors::DEVAND_RULE
        };
        let frame_a = if stroke_w > 1.0 {
            a
        } else {
            alpha_u8((fade * 2.2).min(0.85))
        };
        painter.rect_stroke(
            frame,
            0.0,
            egui::Stroke::new(
                stroke_w,
                egui::Color32::from_rgba_unmultiplied(
                    frame_rgb.r(),
                    frame_rgb.g(),
                    frame_rgb.b(),
                    frame_a,
                ),
            ),
            egui::StrokeKind::Middle,
        );

        // Crisp architectural corner ticks on the primary pulse
        if stroke_w > 1.0 {
            let tick_len = lerp(7.0, 13.0, expand);
            let tick_a = alpha_u8((fade * 1.45).min(0.85));
            let tick_stroke = egui::Stroke::new(
                1.6_f32,
                egui::Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, tick_a),
            );
            let corners = [
                (frame.left_top(), egui::vec2(tick_len, 0.0), egui::vec2(0.0, tick_len)),
                (frame.right_top(), egui::vec2(-tick_len, 0.0), egui::vec2(0.0, tick_len)),
                (frame.left_bottom(), egui::vec2(tick_len, 0.0), egui::vec2(0.0, -tick_len)),
                (frame.right_bottom(), egui::vec2(-tick_len, 0.0), egui::vec2(0.0, -tick_len)),
            ];
            for (corner, dx, dy) in corners {
                painter.line_segment([corner, corner + dx], tick_stroke);
                painter.line_segment([corner, corner + dy], tick_stroke);
            }
        }
    }
}

/// Ultra-thin 1.5 px pure-white vertical laser hairline tracking the horizontal clip reveal
/// edge and dissolving cleanly to alpha 0 before the Phase 3 hero hold.
fn draw_reveal_laser_hairline(
    painter: &egui::Painter,
    x: f32,
    logo_rect: egui::Rect,
    alpha: f32,
) {
    let a = alpha_u8(alpha * 0.92);
    if a < 2 {
        return;
    }
    let pad = logo_rect.height() * 0.14;
    let top = logo_rect.min.y - pad;
    let bot = logo_rect.max.y + pad;

    // Crisp 1.5 px pure-white vertical core hairline
    painter.line_segment(
        [egui::pos2(x, top), egui::pos2(x, bot)],
        egui::Stroke::new(1.5_f32, egui::Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, a)),
    );

    // Subtle tapered end extensions for optical delicacy (zero blocky polygons)
    let tip_a = alpha_u8(alpha * 0.34);
    if tip_a >= 2 {
        let tip_len = logo_rect.height() * 0.12;
        let tip_stroke = egui::Stroke::new(
            1.0_f32,
            egui::Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, tip_a),
        );
        painter.line_segment([egui::pos2(x, top - tip_len), egui::pos2(x, top)], tip_stroke);
        painter.line_segment([egui::pos2(x, bot), egui::pos2(x, bot + tip_len)], tip_stroke);
    }
}

/// Opposing curved diagonal approach trajectory with critically-damped subtle overshoot settle.
fn bracket_arc_offset(sample_t: f32, unit_scale: f32) -> egui::Vec2 {
    let raw = ((sample_t - 0.22) / 0.84).clamp(0.0, 1.0);
    let spring = ease_out_back_subtle(raw);
    let rem = 1.0 - spring;
    let arc = (raw * PI).sin() * (1.0 - raw);
    egui::vec2(
        (-rem * 92.0 - arc * 16.0) * unit_scale,
        (-rem * 58.0 + arc * 12.0) * unit_scale,
    )
}

/// Draws the signature geometric interlocking L-brackets of Devand v2 matching the exact pixel
/// proportions of `devand-isologo-blanco.png` (`392 x 274` mark ratio).
fn draw_devand_brackets(
    painter: &egui::Painter,
    center: egui::Pos2,
    mark_w: f32,
    mark_h: f32,
    arc_offset: egui::Vec2,
    alpha: u8,
) {
    if alpha == 0 {
        return;
    }

    let col = egui::Color32::from_rgba_unmultiplied(
        colors::DEVAND_TEXT.r(),
        colors::DEVAND_TEXT.g(),
        colors::DEVAND_TEXT.b(),
        alpha,
    );

    // Exact proportions measured from `devand-isologo-blanco.png` (mark 392 x 274 px)
    let arm_w = mark_w * 0.630;
    let arm_h = mark_h * 0.699;
    let h_thick = mark_h * 0.274;
    let v_thick = mark_w * 0.225;

    let half = egui::vec2(mark_w * 0.5, mark_h * 0.5);

    // Upper-left L-bracket (`┌`) gliding along top-left diagonal arc
    let ul = center - half + arc_offset;
    painter.rect_filled(egui::Rect::from_min_size(ul, egui::vec2(arm_w, h_thick)), 0.0, col);
    painter.rect_filled(egui::Rect::from_min_size(ul, egui::vec2(v_thick, arm_h)), 0.0, col);

    // Lower-right L-bracket (`┘`) gliding symmetrically along bottom-right diagonal arc
    let lr = center + half - arc_offset;
    painter.rect_filled(
        egui::Rect::from_min_max(lr - egui::vec2(arm_w, h_thick), lr),
        0.0,
        col,
    );
    painter.rect_filled(
        egui::Rect::from_min_max(lr - egui::vec2(v_thick, arm_h), lr),
        0.0,
        col,
    );
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_pos(a: egui::Pos2, b: egui::Pos2, t: f32) -> egui::Pos2 {
    egui::pos2(lerp(a.x, b.x, t), lerp(a.y, b.y, t))
}

fn alpha_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ease_out_cubic(x: f32) -> f32 {
    let t = 1.0 - x.clamp(0.0, 1.0);
    1.0 - t * t * t
}

fn ease_out_quart(x: f32) -> f32 {
    let t = 1.0 - x.clamp(0.0, 1.0);
    1.0 - t * t * t * t
}

fn ease_in_out_cubic(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) * 0.5
    }
}

fn ease_in_out_sine(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    0.5 * (1.0 - (PI * x).cos())
}

/// Critically-damped subtle overshoot settle (peaks gently around ~1.035 before locking cleanly at 1.0).
fn ease_out_back_subtle(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    const C1: f32 = 1.12;
    const C3: f32 = C1 + 1.0;
    let t = x - 1.0;
    1.0 + C3 * t * t * t + C1 * t * t
}
