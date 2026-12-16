// ============================================================================
// NEON ORDER — Unified UI Design System & Drawing Primitives
//
// Design Language: Wasteland 3 Atmospheric Framing x Citizen Sleeper Graphic
// Precision x WARNO Operational Clarity.
//
// Shared across BOTH Full-Screen Menus AND the Live In-Game Tactical HUD:
//   - 5-Layer Obsidian & Chromatic Palette (85% neutrals / 10% accent / 5% sem)
//   - Smoked obsidian glass panels + 1px steel hairlines + 2px faction edges
//   - Wasteland 3 multi-pass luminous outer+inner focus glow borders
//   - Wasteland 3 high-contrast solid chalk slash nav bar
//   - Citizen Sleeper 4 corner registration triangles, solid inverted buttons,
//     chromatic ribbons, boxed stat badges & numbered circular callout badges
//   - Fast 2-pass separable box blur for frosted Pause backdrop
// ============================================================================

use crate::engine::factions::{FACTION_CHIMERA, FACTION_FERRUM};
use crate::render::framebuffer::Rect;
use crate::render::ttf_font::{
    draw_ttf, draw_ttf_rect_centered, measure_ttf, vcenter_y, FontFace,
};

// ----------------------------------------------------------------------------
// 5-Layer Colour Palette Tokens
// ----------------------------------------------------------------------------

// Layer 1: Obsidian & Smoked-Glass Surfaces (85%)
pub const COL_VOID: u32 = 0x05070A;
pub const COL_GLASS: u32 = 0x0B0F15;
pub const COL_ELEV: u32 = 0x121821;
pub const COL_RECESS: u32 = 0x070A0F;
pub const COL_PAPER_INVERT: u32 = 0xEAEFF5;

// Layer 2: Wireframes & Hairlines
pub const COL_LINE_HAIR: u32 = 0x1C2430;
pub const COL_LINE_FRAME: u32 = 0x2D3A4B;
pub const COL_LINE_HOVER: u32 = 0x566A82;

// Layer 3: Typography Ink
pub const COL_INK_PRIMARY: u32 = 0xEEF2F7;
pub const COL_INK_BODY: u32 = 0xB8C4D4;
pub const COL_INK_MUTED: u32 = 0x6F7F94;
pub const COL_INK_DIM: u32 = 0x414E60;
pub const COL_INK_INVERT: u32 = 0x06090E;

// Layer 4: Focus Glow, Signal CTA & Faction Chromatics (10%)
pub const COL_FOCUS_CORE: u32 = 0x7CE8FF;
pub const COL_FOCUS_GLOW: u32 = 0x28B8E8;
pub const COL_FOCUS_WASH: u32 = 0x0C2536;

pub const COL_SIGNAL: u32 = 0xF43F5E;
pub const COL_SIGNAL_HI: u32 = 0xFDA4AF;
pub const COL_SIGNAL_WASH: u32 = 0x3B0D18;

pub const COL_AEGIS: u32 = 0x38BDF8;
pub const COL_AEGIS_HI: u32 = 0xBAE6FD;
pub const COL_AEGIS_WASH: u32 = 0x0C293D;

pub const COL_FERRUM: u32 = 0xF97316;
pub const COL_FERRUM_HI: u32 = 0xFDBA74;
pub const COL_FERRUM_WASH: u32 = 0x381B09;

pub const COL_CHIMERA: u32 = 0xE879F9;
pub const COL_CHIMERA_HI: u32 = 0xF5D0FE;
pub const COL_CHIMERA_WASH: u32 = 0x34103B;

// Layer 5: Tactical Semantics (5%)
pub const COL_SEM_ALLY: u32 = 0x38BDF8;
pub const COL_SEM_HOSTILE: u32 = 0xF43F5E;
pub const COL_SEM_READY: u32 = 0x34D399;
pub const COL_SEM_REQ: u32 = 0xEAB308;
pub const COL_SEM_STEALTH: u32 = 0xA78BFA;

#[inline]
pub fn faction_palette(faction_id: u8) -> (u32, u32, u32) {
    match faction_id {
        FACTION_FERRUM => (COL_FERRUM, COL_FERRUM_HI, COL_FERRUM_WASH),
        FACTION_CHIMERA => (COL_CHIMERA, COL_CHIMERA_HI, COL_CHIMERA_WASH),
        _ => (COL_AEGIS, COL_AEGIS_HI, COL_AEGIS_WASH),
    }
}

// ----------------------------------------------------------------------------
// Pixel Blending Helpers
// ----------------------------------------------------------------------------

#[inline(always)]
pub fn lerp_rgb(dst: u32, src: u32, alpha: u32) -> u32 {
    if alpha == 0 {
        return dst;
    }
    if alpha >= 255 {
        return src;
    }
    let inv = 255 - alpha;
    let r = (((src >> 16) & 0xFF) * alpha + ((dst >> 16) & 0xFF) * inv + 127) / 255;
    let g = (((src >> 8) & 0xFF) * alpha + ((dst >> 8) & 0xFF) * inv + 127) / 255;
    let b = ((src & 0xFF) * alpha + (dst & 0xFF) * inv + 127) / 255;
    (r << 16) | (g << 8) | b
}

#[inline(always)]
pub fn add_rgb(dst: u32, src: u32, alpha: u32) -> u32 {
    if alpha == 0 {
        return dst;
    }
    let r = (((dst >> 16) & 0xFF) + (((src >> 16) & 0xFF) * alpha) / 255).min(255);
    let g = (((dst >> 8) & 0xFF) + (((src >> 8) & 0xFF) * alpha) / 255).min(255);
    let b = ((dst & 0xFF) + ((src & 0xFF) * alpha) / 255).min(255);
    (r << 16) | (g << 8) | b
}

pub fn fill_rect_a(buf: &mut [u32], bw: usize, bh: usize, x: i32, y: i32, w: i32, h: i32, col: u32, alpha: u32) {
    if w <= 0 || h <= 0 || alpha == 0 {
        return;
    }
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = (x + w).min(bw as i32).max(0) as usize;
    let y1 = (y + h).min(bh as i32).max(0) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    if alpha >= 255 {
        for py in y0..y1 {
            let off = py * bw;
            buf[off + x0..off + x1].fill(col);
        }
        return;
    }
    let sr = (col >> 16) & 0xFF;
    let sg = (col >> 8) & 0xFF;
    let sb = col & 0xFF;
    let inv = 255 - alpha;
    for py in y0..y1 {
        let off = py * bw;
        for px in x0..x1 {
            let d = buf[off + px];
            let r = (sr * alpha + ((d >> 16) & 0xFF) * inv + 127) / 255;
            let g = (sg * alpha + ((d >> 8) & 0xFF) * inv + 127) / 255;
            let b = (sb * alpha + (d & 0xFF) * inv + 127) / 255;
            buf[off + px] = (r << 16) | (g << 8) | b;
        }
    }
}

pub fn stroke_rect_a(buf: &mut [u32], bw: usize, bh: usize, x: i32, y: i32, w: i32, h: i32, col: u32, alpha: u32) {
    if w <= 0 || h <= 0 || alpha == 0 {
        return;
    }
    fill_rect_a(buf, bw, bh, x, y, w, 1, col, alpha);
    if h > 1 {
        fill_rect_a(buf, bw, bh, x, y + h - 1, w, 1, col, alpha);
    }
    if h > 2 {
        fill_rect_a(buf, bw, bh, x, y + 1, 1, h - 2, col, alpha);
        if w > 1 {
            fill_rect_a(buf, bw, bh, x + w - 1, y + 1, 1, h - 2, col, alpha);
        }
    }
}

/// Vertical alpha-gradient wash (e.g., moody dark fade at bottom/top of artwork).
#[allow(clippy::too_many_arguments)]
pub fn fill_vgrad_alpha(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    col: u32,
    alpha_top: u32,
    alpha_bot: u32,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let x0 = x.max(0) as usize;
    let x1 = (x + w).min(bw as i32).max(0) as usize;
    let y0 = y.max(0) as usize;
    let y1 = (y + h).min(bh as i32).max(0) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let denom = (h - 1).max(1) as f32;
    for py in y0..y1 {
        let t = ((py as i32 - y) as f32 / denom).clamp(0.0, 1.0);
        let a = (alpha_top as f32 + (alpha_bot as f32 - alpha_top as f32) * t).round() as u32;
        if a == 0 {
            continue;
        }
        let off = py * bw;
        for px in x0..x1 {
            buf[off + px] = lerp_rgb(buf[off + px], col, a);
        }
    }
}

/// Horizontal alpha-gradient wash (e.g., left-side Wasteland 3 title readability scrim).
#[allow(clippy::too_many_arguments)]
pub fn fill_hgrad_alpha(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    col: u32,
    alpha_left: u32,
    alpha_right: u32,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let x0 = x.max(0) as usize;
    let x1 = (x + w).min(bw as i32).max(0) as usize;
    let y0 = y.max(0) as usize;
    let y1 = (y + h).min(bh as i32).max(0) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let denom = (w - 1).max(1) as f32;
    for py in y0..y1 {
        let off = py * bw;
        for px in x0..x1 {
            let t = ((px as i32 - x) as f32 / denom).clamp(0.0, 1.0);
            let a = (alpha_left as f32 + (alpha_right as f32 - alpha_left as f32) * t).round() as u32;
            if a > 0 {
                buf[off + px] = lerp_rgb(buf[off + px], col, a);
            }
        }
    }
}

// ----------------------------------------------------------------------------
// Signature Visual Motifs (Citizen Sleeper x Wasteland 3)
// ----------------------------------------------------------------------------

/// Citizen Sleeper 4 corner registration triangles framing full-screen views.
pub fn draw_corner_ticks(buf: &mut [u32], bw: usize, bh: usize, margin: i32, size: i32, col: u32, alpha: u32) {
    let w = bw as i32;
    let h = bh as i32;
    for dy in 0..size {
        let span = size - dy;
        // Top-left triangle pointing SE
        fill_rect_a(buf, bw, bh, margin, margin + dy, span, 1, col, alpha);
        // Top-right triangle pointing SW
        fill_rect_a(buf, bw, bh, w - margin - span, margin + dy, span, 1, col, alpha);
        // Bottom-left triangle pointing NE
        fill_rect_a(buf, bw, bh, margin, h - margin - 1 - dy, span, 1, col, alpha);
        // Bottom-right triangle pointing NW
        fill_rect_a(buf, bw, bh, w - margin - span, h - margin - 1 - dy, span, 1, col, alpha);
    }
}

/// Wasteland 3 multi-pass luminous icy-cyan / faction outer+inner focus glow border.
pub fn draw_glow_rect(buf: &mut [u32], bw: usize, bh: usize, r: Rect, core_col: u32, glow_col: u32) {
    // 3 soft outer bloom rings (additive)
    for (pad, alpha) in [(3i32, 34u32), (2, 62), (1, 118)] {
        let rx = r.x - pad;
        let ry = r.y - pad;
        let rw = r.w + pad * 2;
        let rh = r.h + pad * 2;
        stroke_rect_add(buf, bw, bh, rx, ry, rw, rh, glow_col, alpha);
    }
    // Crisp 1px core edge
    stroke_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, core_col, 245);
    // Subtle inner frost rim
    if r.w > 4 && r.h > 4 {
        stroke_rect_add(buf, bw, bh, r.x + 1, r.y + 1, r.w - 2, r.h - 2, glow_col, 68);
    }
}

fn stroke_rect_add(buf: &mut [u32], bw: usize, bh: usize, x: i32, y: i32, w: i32, h: i32, col: u32, alpha: u32) {
    let add_span = |buf: &mut [u32], sx: i32, sy: i32, sw: i32, sh: i32| {
        if sw <= 0 || sh <= 0 {
            return;
        }
        let x0 = sx.max(0) as usize;
        let y0 = sy.max(0) as usize;
        let x1 = (sx + sw).min(bw as i32).max(0) as usize;
        let y1 = (sy + sh).min(bh as i32).max(0) as usize;
        for py in y0..y1 {
            let off = py * bw;
            for px in x0..x1 {
                buf[off + px] = add_rgb(buf[off + px], col, alpha);
            }
        }
    };
    add_span(buf, x, y, w, 1);
    if h > 1 {
        add_span(buf, x, y + h - 1, w, 1);
    }
    if h > 2 {
        add_span(buf, x, y + 1, 1, h - 2);
        if w > 1 {
            add_span(buf, x + w - 1, y + 1, 1, h - 2);
        }
    }
}

/// Smoked obsidian glass panel with 1px steel wireframe + optional 2px left/top faction accent bar.
pub fn draw_glass_panel(buf: &mut [u32], bw: usize, bh: usize, r: Rect, alpha: u32, accent_top: Option<u32>) {
    fill_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, COL_GLASS, alpha);
    stroke_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, COL_LINE_FRAME, 220);
    if let Some(ac) = accent_top {
        fill_rect_a(buf, bw, bh, r.x + 1, r.y + 1, r.w - 2, 2, ac, 240);
    }
}

/// Wasteland 3 brushed/tapered high-contrast white active nav bar (sharp left anchor, subtle torn/stepped right edge).
pub fn draw_slash_bar(buf: &mut [u32], bw: usize, bh: usize, r: Rect, col: u32) {
    for dy in 0..r.h {
        let h_hash = (((dy as u32).wrapping_mul(1103515245) ^ 0x5bd1e995) >> 24) as i32;
        // Subtle crisp jagged stencil brush edge on the last 14px (Wasteland 3 signature!)
        let taper = if dy <= 1 || dy >= r.h - 2 {
            10 + (h_hash % 8)
        } else {
            (h_hash % 11) - 2
        };
        let row_w = (r.w - taper.max(0)).max(8);
        fill_rect_a(buf, bw, bh, r.x, r.y + dy, row_w, 1, col, 245);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtnStyle {
    /// Wasteland 3 dark steel plate with 1px hairline -> luminous icy glow on hover/active
    DarkPlate,
    /// Citizen Sleeper solid pure-chalk button with dark ink
    SolidLight,
    /// Citizen Sleeper solid signal/chromatic CTA with dark ink
    SolidAccent(u32),
}

/// Unified studio button supporting Citizen Sleeper solid blocks and Wasteland 3 glowing dark plates.
pub fn draw_ui_btn(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    r: Rect,
    label: &str,
    style: BtnStyle,
    hovered: bool,
    active: bool,
    font_px: f32,
) {
    let (bg, fg, glow) = match style {
        BtnStyle::DarkPlate => {
            if active || hovered {
                (COL_ELEV, COL_INK_PRIMARY, Some((COL_FOCUS_CORE, COL_FOCUS_GLOW)))
            } else {
                (COL_GLASS, COL_INK_BODY, None)
            }
        }
        BtnStyle::SolidLight => {
            if hovered {
                (0xFFFFFF, COL_INK_INVERT, Some((0xFFFFFF, COL_FOCUS_GLOW)))
            } else {
                (COL_PAPER_INVERT, COL_INK_INVERT, None)
            }
        }
        BtnStyle::SolidAccent(ac) => {
            if hovered {
                (lerp_rgb(ac, 0xFFFFFF, 42), COL_INK_INVERT, Some((ac, ac)))
            } else {
                (ac, COL_INK_INVERT, None)
            }
        }
    };

    let bg_alpha = match style {
        BtnStyle::DarkPlate => if active || hovered { 242 } else { 222 },
        _ => 255,
    };
    fill_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, bg, bg_alpha);

    if let Some((core, halo)) = glow {
        draw_glow_rect(buf, bw, bh, r, core, halo);
    } else if matches!(style, BtnStyle::DarkPlate) {
        stroke_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, COL_LINE_FRAME, 210);
    }

    draw_ttf_rect_centered(buf, bw, bh, r, label, FontFace::GroteskBold, font_px, fg, 1.2);
}

/// Citizen Sleeper numbered circle badge (`1`, `2`, `3`) for Field Manual & Steps.
pub fn draw_numbered_circle(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    cx: i32,
    cy: i32,
    radius: i32,
    label: &str,
    bg: u32,
    fg: u32,
) {
    let r2 = (radius * radius) as f32;
    let r_out2 = ((radius + 1) as f32).powi(2);
    for dy in -(radius + 1)..=(radius + 1) {
        let py = cy + dy;
        if py < 0 || py >= bh as i32 {
            continue;
        }
        let off = (py as usize) * bw;
        for dx in -(radius + 1)..=(radius + 1) {
            let px = cx + dx;
            if px < 0 || px >= bw as i32 {
                continue;
            }
            let d2 = (dx * dx + dy * dy) as f32;
            if d2 <= r2 {
                buf[off + px as usize] = bg;
            } else if d2 <= r_out2 {
                let d = d2.sqrt();
                let a = ((radius as f32 + 1.0 - d).clamp(0.0, 1.0) * 255.0) as u32;
                buf[off + px as usize] = lerp_rgb(buf[off + px as usize], bg, a);
            }
        }
    }
    let fpx = (radius as f32 * 1.15).clamp(11.0, 20.0);
    let box_r = Rect::new(cx - radius, cy - radius, radius * 2, radius * 2);
    draw_ttf_rect_centered(buf, bw, bh, box_r, label, FontFace::GroteskBold, fpx, fg, 0.0);
}

/// Citizen Sleeper boxed stat badge (e.g. `[50 AP]`, `[+1]`, `[29C]`).
pub fn draw_stat_badge(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    label: &str,
    val: &str,
    accent: u32,
    filled: bool,
) -> i32 {
    let (lw, _) = measure_ttf(label, FontFace::MonoReg, 11.5, 0.5);
    let (vw, _) = measure_ttf(val, FontFace::MonoBold, 12.5, 0.4);
    let pad = 8;
    let h = 24;
    let total_w = if label.is_empty() { vw + pad * 2 } else { lw + vw + pad * 3 };
    let r = Rect::new(x, y, total_w, h);
    let ly = vcenter_y(r, FontFace::MonoReg, 11.5);
    let vy = vcenter_y(r, FontFace::MonoBold, 12.5);
    if filled {
        fill_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, accent, 255);
        if !label.is_empty() {
            draw_ttf(buf, bw, bh, r.x + pad, ly, label, FontFace::MonoReg, 11.5, COL_INK_INVERT, 0.5);
            draw_ttf(buf, bw, bh, r.x + pad * 2 + lw, vy, val, FontFace::MonoBold, 12.5, COL_INK_INVERT, 0.4);
        } else {
            draw_ttf_rect_centered(buf, bw, bh, r, val, FontFace::MonoBold, 12.5, COL_INK_INVERT, 0.4);
        }
    } else {
        fill_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, COL_RECESS, 220);
        stroke_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, accent, 210);
        if !label.is_empty() {
            draw_ttf(buf, bw, bh, r.x + pad, ly, label, FontFace::MonoReg, 11.5, COL_INK_MUTED, 0.5);
            draw_ttf(buf, bw, bh, r.x + pad * 2 + lw, vy, val, FontFace::MonoBold, 12.5, COL_INK_PRIMARY, 0.4);
        } else {
            draw_ttf_rect_centered(buf, bw, bh, r, val, FontFace::MonoBold, 12.5, accent, 0.4);
        }
    }
    x + total_w
}

/// Crisp keycap badge (`[SPACE]`, `[ESC]`, `[R]`), returning right-edge x.
pub fn draw_keycap(buf: &mut [u32], bw: usize, bh: usize, x: i32, y: i32, key: &str, accent: u32) -> i32 {
    let (kw, _) = measure_ttf(key, FontFace::MonoBold, 11.5, 0.5);
    let w = (kw + 14).max(26);
    let h = 22;
    let r = Rect::new(x, y, w, h);
    fill_rect_a(buf, bw, bh, x, y, w, h, COL_ELEV, 235);
    stroke_rect_a(buf, bw, bh, x, y, w, h, accent, 210);
    draw_ttf_rect_centered(buf, bw, bh, r, key, FontFace::MonoBold, 11.5, COL_INK_PRIMARY, 0.5);
    x + w
}

/// Interactive Settings horizontal slider track (0.0..=1.0).
pub fn draw_slider(buf: &mut [u32], bw: usize, bh: usize, r: Rect, value: f32, accent: u32, focused: bool) {
    let v = value.clamp(0.0, 1.0);
    let ty = r.y + r.h / 2 - 2;
    fill_rect_a(buf, bw, bh, r.x, ty, r.w, 4, COL_LINE_FRAME, 220);
    let fw = ((r.w as f32) * v).round() as i32;
    if fw > 0 {
        fill_rect_a(buf, bw, bh, r.x, ty, fw, 4, accent, 250);
    }
    let knob_x = r.x + fw - 4;
    let knob = Rect::new(knob_x.clamp(r.x, r.x + r.w - 8), r.y + r.h / 2 - 7, 8, 14);
    fill_rect_a(buf, bw, bh, knob.x, knob.y, knob.w, knob.h, if focused { 0xFFFFFF } else { COL_PAPER_INVERT }, 255);
    if focused {
        draw_glow_rect(buf, bw, bh, knob, COL_FOCUS_CORE, COL_FOCUS_GLOW);
    }
}

/// Subtle animated cinematic rain streaks over full-screen Title & Epilogue plates.
pub fn draw_menu_rain(buf: &mut [u32], bw: usize, bh: usize, time_s: f32, count: usize) {
    let w = bw as i32;
    let h = bh as i32;
    for i in 0..count {
        let seed = (i as u32).wrapping_mul(2654435761) ^ 0x9e3779b9;
        let speed = 520.0 + ((seed & 255) as f32) * 2.4;
        let x_base = ((seed >> 8) % (bw.max(1) as u32)) as f32;
        let y_off = ((seed >> 16) % (bh.max(1) as u32)) as f32;
        let y = (y_off + time_s * speed) % (h as f32 + 40.0) - 20.0;
        let x = (x_base - time_s * speed * 0.14).rem_euclid(w as f32);
        let len = 14 + ((seed >> 24) % 18) as i32;
        let alpha = 22 + ((seed >> 4) % 30);
        for k in 0..len {
            let px = x as i32 - (k / 5);
            let py = y as i32 + k;
            if px >= 0 && px < w && py >= 0 && py < h {
                let idx = (py as usize) * bw + (px as usize);
                buf[idx] = add_rgb(buf[idx], 0x94B8D4, alpha);
            }
        }
    }
}

/// Ultra-fast 2x-downsampled separable box blur for Citizen Sleeper's frosted Pause backdrop (<2ms @ 1080p!).
pub fn blur_framebuffer_frosted(buf: &mut [u32], bw: usize, bh: usize, darken_alpha: u32) {
    if bw < 8 || bh < 8 {
        return;
    }
    let dw = (bw / 2).max(1);
    let dh = (bh / 2).max(1);
    let mut small = vec![0u32; dw * dh];
    for sy in 0..dh {
        let src_row = (sy * 2) * bw;
        let dst_row = sy * dw;
        for sx in 0..dw {
            small[dst_row + sx] = buf[src_row + sx * 2];
        }
    }
    let mut tmp = vec![0u32; dw * dh];
    let rad: i32 = 8;
    let span = (rad * 2 + 1) as u32;

    // 2 passes of separable box blur = smooth Gaussian-like frosted glass
    for _ in 0..2 {
        // Horizontal
        for y in 0..dh {
            let row = y * dw;
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            for dx in -rad..=rad {
                let px = small[row + dx.clamp(0, dw as i32 - 1) as usize];
                r += (px >> 16) & 0xFF;
                g += (px >> 8) & 0xFF;
                b += px & 0xFF;
            }
            for x in 0..dw {
                tmp[row + x] = ((r / span) << 16) | ((g / span) << 8) | (b / span);
                let out_x = (x as i32 - rad).clamp(0, dw as i32 - 1) as usize;
                let in_x = (x as i32 + rad + 1).clamp(0, dw as i32 - 1) as usize;
                let p_out = small[row + out_x];
                let p_in = small[row + in_x];
                r = r + ((p_in >> 16) & 0xFF) - ((p_out >> 16) & 0xFF);
                g = g + ((p_in >> 8) & 0xFF) - ((p_out >> 8) & 0xFF);
                b = b + (p_in & 0xFF) - (p_out & 0xFF);
            }
        }
        // Vertical
        for x in 0..dw {
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            for dy in -rad..=rad {
                let px = tmp[(dy.clamp(0, dh as i32 - 1) as usize) * dw + x];
                r += (px >> 16) & 0xFF;
                g += (px >> 8) & 0xFF;
                b += px & 0xFF;
            }
            for y in 0..dh {
                small[y * dw + x] = ((r / span) << 16) | ((g / span) << 8) | (b / span);
                let out_y = (y as i32 - rad).clamp(0, dh as i32 - 1) as usize;
                let in_y = (y as i32 + rad + 1).clamp(0, dh as i32 - 1) as usize;
                let p_out = tmp[out_y * dw + x];
                let p_in = tmp[in_y * dw + x];
                r = r + ((p_in >> 16) & 0xFF) - ((p_out >> 16) & 0xFF);
                g = g + ((p_in >> 8) & 0xFF) - ((p_out >> 8) & 0xFF);
                b = b + (p_in & 0xFF) - (p_out & 0xFF);
            }
        }
    }

    // Upsample back with cool obsidian darkening veil
    for y in 0..bh {
        let sy = (y / 2).min(dh - 1) * dw;
        let dy = y * bw;
        for x in 0..bw {
            let c = small[sy + (x / 2).min(dw - 1)];
            buf[dy + x] = lerp_rgb(c, COL_VOID, darken_alpha);
        }
    }
}

fn sprite_opaque_bounds(sp: &crate::render::sprites::Sprite) -> (i32, i32, i32, i32) {
    use crate::render::iso_baker::OPAQUE_FLAG;
    let mut min_x = sp.w as i32;
    let mut max_x = 0i32;
    let mut min_y = sp.h as i32;
    let mut max_y = 0i32;
    for y in 0..sp.h {
        let row = &sp.pixels[y * sp.w..(y + 1) * sp.w];
        for (x, &p) in row.iter().enumerate() {
            if p >= OPAQUE_FLAG {
                let xi = x as i32;
                let yi = y as i32;
                if xi < min_x { min_x = xi; }
                if xi + 1 > max_x { max_x = xi + 1; }
                if yi < min_y { min_y = yi; }
                if yi + 1 > max_y { max_y = yi + 1; }
            }
        }
    }
    (min_x, min_y, max_x, max_y)
}

fn blit_sprite_anchored_clipped(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    sp: &crate::render::sprites::Sprite,
    dst_ax: i32,
    dst_ay: i32,
    scale: f32,
    clip: Rect,
) {
    use crate::render::iso_baker::OPAQUE_FLAG;
    if sp.w == 0 || sp.h == 0 || scale <= 0.01 {
        return;
    }
    let dx0 = dst_ax - ((sp.anchor_x as f32) * scale).round() as i32;
    let dy0 = dst_ay - ((sp.anchor_y as f32) * scale).round() as i32;
    let dw = ((sp.w as f32) * scale).round() as i32;
    let dh = ((sp.h as f32) * scale).round() as i32;

    let cx0 = clip.x.max(0);
    let cy0 = clip.y.max(0);
    let cx1 = (clip.x + clip.w).min(bw as i32);
    let cy1 = (clip.y + clip.h).min(bh as i32);
    let inv = 1.0 / scale;

    for py in dy0.max(cy0)..(dy0 + dh).min(cy1) {
        let sy = (((py - dy0) as f32) * inv).floor() as i32;
        if sy < 0 || sy >= sp.h as i32 {
            continue;
        }
        let srow = (sy as usize) * sp.w;
        let drow = (py as usize) * bw;
        for px in dx0.max(cx0)..(dx0 + dw).min(cx1) {
            let sx = (((px - dx0) as f32) * inv).floor() as i32;
            if sx < 0 || sx >= sp.w as i32 {
                continue;
            }
            let p = sp.pixels[srow + sx as usize];
            if p >= OPAQUE_FLAG {
                buf[drow + px as usize] = p & 0x00FF_FFFF;
            }
        }
    }
}

/// Composite and center a full baked isometric unit (hull + optional turret!) cleanly inside `box_r`.
#[allow(clippy::too_many_arguments)]
pub fn blit_unit_in_box(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    atlas: &crate::render::sprites::SpriteAtlas,
    team: u8,
    ut: u8,
    heading256: i16,
    anim: usize,
    box_r: Rect,
    max_scale: f32,
) {
    if box_r.w <= 6 || box_r.h <= 6 || (ut as usize) >= crate::engine::factions::NUM_UNIT_TYPES {
        return;
    }
    let body = atlas.get_body(team, ut, heading256, anim);
    let (bx0, by0, bx1, by1) = sprite_opaque_bounds(body);
    if bx0 >= bx1 || by0 >= by1 {
        return;
    }
    let mut ux0 = bx0 - body.anchor_x;
    let mut uy0 = by0 - body.anchor_y;
    let mut ux1 = bx1 - body.anchor_x;
    let mut uy1 = by1 - body.anchor_y;
    let tur = atlas.get_turret(team, ut, heading256);
    if let Some(t) = tur {
        let (tx0, ty0, tx1, ty1) = sprite_opaque_bounds(t);
        if tx0 < tx1 && ty0 < ty1 {
            ux0 = ux0.min(tx0 - t.anchor_x);
            uy0 = uy0.min(ty0 - t.anchor_y);
            ux1 = ux1.max(tx1 - t.anchor_x);
            uy1 = uy1.max(ty1 - t.anchor_y);
        }
    }
    let cw = (ux1 - ux0).max(8) as f32;
    let ch = (uy1 - uy0).max(8) as f32;
    let pad_x = (box_r.w - 6).max(6) as f32;
    let pad_y = (box_r.h - 4).max(6) as f32;
    let scale = (pad_x / cw).min(pad_y / ch).clamp(0.22, max_scale);
    let mid_ox = ((ux0 + ux1) as f32) * 0.5;
    let mid_oy = ((uy0 + uy1) as f32) * 0.5;
    let dst_ax = box_r.x + box_r.w / 2 - (mid_ox * scale).round() as i32;
    let dst_ay = box_r.y + box_r.h / 2 - (mid_oy * scale).round() as i32;

    blit_sprite_anchored_clipped(buf, bw, bh, body, dst_ax, dst_ay, scale, box_r);
    if let Some(t) = tur {
        blit_sprite_anchored_clipped(buf, bw, bh, t, dst_ax, dst_ay, scale, box_r);
    }
}
