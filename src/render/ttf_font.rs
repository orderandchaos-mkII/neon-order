// ============================================================================
// NEON ORDER — Crisp Studio TrueType Typography Engine (`ab_glyph`, Pure Rust)
//
// Bundled SIL OFL static weights (Native Desktop + Browser WASM parity):
//   - Space Grotesk (Medium / Bold)  : Display titles, nav, headers, ribbons
//   - IBM Plex Mono (Regular / Bold) : Humanist body copy, dossiers, HUD data
//
// Engineered for razor-crisp game readability at 1:1 native resolution:
//   1. Integer-snapped baseline (`ascent.round()`) so horizontal stems land
//      squarely on pixel scanlines instead of smearing across half-rows.
//   2. 4-phase horizontal subpixel positioning (`0.00 / 0.25 / 0.50 / 0.75`)
//      eliminating uneven inter-letter spacing jitter at small UI sizes.
//   3. Perceptual linear-light gamma (`1.85`, DirectWrite/CoreText sweet spot)
//      via precomputed `sRGB <-> Linear` LUTs — zero spindly light-on-dark
//      starvation AND zero bloated dark-on-light ink on chalk/crimson buttons.
//   4. Optical cap-height metrics (`cap_metrics` / `vcenter_y`) so all-caps
//      labels center dead-on inside buttons, tabs, keycaps, and stat badges.
// ============================================================================

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

use crate::render::framebuffer::Rect;

static SPACE_GROTESK_MED: &[u8] = include_bytes!("../../assets/fonts/SpaceGrotesk-Medium.ttf");
static SPACE_GROTESK_BOLD: &[u8] = include_bytes!("../../assets/fonts/SpaceGrotesk-Bold.ttf");
static IBM_PLEX_MONO_REG: &[u8] = include_bytes!("../../assets/fonts/IBMPlexMono-Regular.ttf");
static IBM_PLEX_MONO_BOLD: &[u8] = include_bytes!("../../assets/fonts/IBMPlexMono-Bold.ttf");

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum FontFace {
    GroteskMed = 0,
    GroteskBold = 1,
    MonoReg = 2,
    MonoBold = 3,
}

struct FontBank {
    faces: [FontRef<'static>; 4],
}

struct GammaLuts {
    to_lin: [u16; 256],   // 0..=4095
    to_srgb: [u8; 4096],  // 0..=255
}

static FONT_BANK: OnceLock<FontBank> = OnceLock::new();
static GAMMA_LUTS: OnceLock<GammaLuts> = OnceLock::new();

fn font_bank() -> &'static FontBank {
    FONT_BANK.get_or_init(|| FontBank {
        faces: [
            FontRef::try_from_slice(SPACE_GROTESK_MED).expect("SpaceGrotesk-Medium.ttf"),
            FontRef::try_from_slice(SPACE_GROTESK_BOLD).expect("SpaceGrotesk-Bold.ttf"),
            FontRef::try_from_slice(IBM_PLEX_MONO_REG).expect("IBMPlexMono-Regular.ttf"),
            FontRef::try_from_slice(IBM_PLEX_MONO_BOLD).expect("IBMPlexMono-Bold.ttf"),
        ],
    })
}

#[inline]
fn gamma_luts() -> &'static GammaLuts {
    GAMMA_LUTS.get_or_init(|| {
        // Effective perceptual text gamma 1.85 (matches DirectWrite / CoreText calibration:
        // preserves stroke crispness on BOTH light-on-dark obsidian AND dark-on-chalk buttons).
        const GAMMA: f64 = 1.85;
        let inv_gamma = 1.0 / GAMMA;
        let mut to_lin = [0u16; 256];
        for (i, slot) in to_lin.iter_mut().enumerate() {
            let n = (i as f64) / 255.0;
            *slot = (n.powf(GAMMA) * 4095.0).round().clamp(0.0, 4095.0) as u16;
        }
        let mut to_srgb = [0u8; 4096];
        for (i, slot) in to_srgb.iter_mut().enumerate() {
            let n = (i as f64) / 4095.0;
            *slot = (n.powf(inv_gamma) * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        GammaLuts { to_lin, to_srgb }
    })
}

struct CachedGlyph {
    w: usize,
    h: usize,
    offset_x: i32,
    offset_y: i32,
    advance: f32,
    alpha: Vec<u8>,
}

const MAX_CACHED_GLYPHS: usize = 16384;

thread_local! {
    static GLYPH_CACHE: RefCell<HashMap<(u8, u16, u8, char), CachedGlyph>> = RefCell::new(HashMap::with_capacity(2048));
    static CAP_CACHE: RefCell<HashMap<(u8, u16), (i32, i32)>> = RefCell::new(HashMap::with_capacity(128));
}

#[inline]
fn clamp_px(size_px: f32) -> u16 {
    // Enforce >= 11px minimum floor so unhinted TrueType glyphs never collapse into mush
    size_px.round().clamp(11.0, 140.0) as u16
}

fn rasterize_glyph(face: FontFace, size_px: u16, sub_x: u8, ch: char) -> CachedGlyph {
    let f = &font_bank().faces[face as usize];
    let scale = PxScale::from(size_px as f32);
    let sf = f.as_scaled(scale);
    let gid = sf.glyph_id(ch);
    let advance = sf.h_advance(gid);
    // Snap baseline to an exact integer scanline so horizontal bars (`E, F, H, T, =`) stay razor-sharp!
    let baseline = sf.ascent().round();
    let frac_x = (sub_x as f32) * 0.25;
    let glyph = gid.with_scale_and_position(scale, ab_glyph::point(frac_x, baseline));

    if let Some(og) = f.outline_glyph(glyph) {
        let bb = og.px_bounds();
        let w = (bb.width().ceil().max(0.0)) as usize;
        let h = (bb.height().ceil().max(0.0)) as usize;
        if w == 0 || h == 0 || w > 512 || h > 512 {
            return CachedGlyph {
                w: 0,
                h: 0,
                offset_x: 0,
                offset_y: 0,
                advance,
                alpha: Vec::new(),
            };
        }
        let mut alpha = vec![0u8; w * h];
        og.draw(|gx, gy, cov| {
            let xi = gx as usize;
            let yi = gy as usize;
            if xi < w && yi < h {
                let c = cov.clamp(0.0, 1.0);
                // Drop tiny sub-3% fringe noise for crisp silhouettes without distorting stroke weight
                let clean = if c < 0.03 { 0.0 } else { c };
                let a = (clean * 255.0 + 0.5) as u8;
                let idx = yi * w + xi;
                if a > alpha[idx] {
                    alpha[idx] = a;
                }
            }
        });
        CachedGlyph {
            w,
            h,
            offset_x: bb.min.x.floor() as i32,
            offset_y: bb.min.y.floor() as i32,
            advance,
            alpha,
        }
    } else {
        CachedGlyph {
            w: 0,
            h: 0,
            offset_x: 0,
            offset_y: 0,
            advance,
            alpha: Vec::new(),
        }
    }
}

#[inline(always)]
fn blend_px_linear(
    dst: u32,
    sr_lin: u32,
    sg_lin: u32,
    sb_lin: u32,
    sr_srgb: u32,
    sg_srgb: u32,
    sb_srgb: u32,
    a: u32,
    luts: &GammaLuts,
) -> u32 {
    if a == 0 {
        return dst;
    }
    if a >= 255 {
        return (sr_srgb << 16) | (sg_srgb << 8) | sb_srgb;
    }
    let inv = 255 - a;
    let dr = luts.to_lin[((dst >> 16) & 0xFF) as usize] as u32;
    let dg = luts.to_lin[((dst >> 8) & 0xFF) as usize] as u32;
    let db = luts.to_lin[(dst & 0xFF) as usize] as u32;
    let lr = ((sr_lin * a + dr * inv + 127) / 255).min(4095) as usize;
    let lg = ((sg_lin * a + dg * inv + 127) / 255).min(4095) as usize;
    let lb = ((sb_lin * a + db * inv + 127) / 255).min(4095) as usize;
    ((luts.to_srgb[lr] as u32) << 16)
        | ((luts.to_srgb[lg] as u32) << 8)
        | (luts.to_srgb[lb] as u32)
}

/// Exact optical cap-height metrics `(cap_top, cap_h)` for `(face, size_px)` measured from `'H'`.
/// Enables mathematically dead-center vertical alignment of uppercase text inside buttons, pills & tabs!
pub fn cap_metrics(face: FontFace, size_px: f32) -> (i32, i32) {
    let sz = clamp_px(size_px);
    CAP_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some(&m) = cache.get(&(face as u8, sz)) {
            return m;
        }
        let g = rasterize_glyph(face, sz, 0, 'H');
        let m = if g.h > 0 {
            (g.offset_y, g.h as i32)
        } else {
            let f = &font_bank().faces[face as usize];
            let sf = f.as_scaled(PxScale::from(sz as f32));
            let asc = sf.ascent().round() as i32;
            let ch = ((asc as f32) * 0.72).round() as i32;
            (asc - ch, ch.max(6))
        };
        cache.insert((face as u8, sz), m);
        m
    })
}

/// Return the exact `y` top-coordinate that optically centers uppercase text vertically inside `r`.
#[inline]
pub fn vcenter_y(r: Rect, face: FontFace, size_px: f32) -> i32 {
    let (cap_top, cap_h) = cap_metrics(face, size_px);
    r.y + (r.h - cap_h) / 2 - cap_top
}

/// Measure width and optical line height of single-line text in `(w, h)`.
pub fn measure_ttf(text: &str, face: FontFace, size_px: f32, tracking_px: f32) -> (i32, i32) {
    let sz = clamp_px(size_px);
    let f = &font_bank().faces[face as usize];
    let sf = f.as_scaled(PxScale::from(sz as f32));
    let mut x = 0.0f32;
    let mut prev: Option<ab_glyph::GlyphId> = None;
    for ch in text.chars() {
        let gid = sf.glyph_id(ch);
        if let Some(p) = prev {
            x += sf.kern(p, gid) + tracking_px;
        }
        x += sf.h_advance(gid);
        prev = Some(gid);
    }
    let h = (sf.ascent() - sf.descent()).ceil().max(sz as f32) as i32;
    (x.ceil() as i32, h)
}

/// Draw anti-aliased TrueType text clipped to `clip` (or full framebuffer if `None`).
/// `y` is the top of the text box (`y + ascent.round()` = integer-snapped baseline).
#[allow(clippy::too_many_arguments)]
pub fn draw_ttf_clipped(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    text: &str,
    face: FontFace,
    size_px: f32,
    color: u32,
    alpha: u8,
    tracking_px: f32,
    clip: Option<Rect>,
) -> i32 {
    if text.is_empty() || alpha == 0 || bw == 0 || bh == 0 {
        return x;
    }
    let sz = clamp_px(size_px);
    let (cx0, cy0, cx1, cy1) = match clip {
        Some(c) => (
            c.x.max(0),
            c.y.max(0),
            (c.x + c.w).min(bw as i32),
            (c.y + c.h).min(bh as i32),
        ),
        None => (0, 0, bw as i32, bh as i32),
    };
    if cx0 >= cx1 || cy0 >= cy1 {
        return x;
    }

    let f = &font_bank().faces[face as usize];
    let sf = f.as_scaled(PxScale::from(sz as f32));
    let luts = gamma_luts();
    let sr_srgb = (color >> 16) & 0xFF;
    let sg_srgb = (color >> 8) & 0xFF;
    let sb_srgb = color & 0xFF;
    let sr_lin = luts.to_lin[sr_srgb as usize] as u32;
    let sg_lin = luts.to_lin[sg_srgb as usize] as u32;
    let sb_lin = luts.to_lin[sb_srgb as usize] as u32;
    let a_scale = alpha as u32;

    let mut pen_x = x as f32;
    let mut prev_gid: Option<ab_glyph::GlyphId> = None;

    GLYPH_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.len() > MAX_CACHED_GLYPHS {
            cache.clear();
        }
        for ch in text.chars() {
            let gid = sf.glyph_id(ch);
            if let Some(p) = prev_gid {
                pen_x += sf.kern(p, gid) + tracking_px;
            }
            let pen_floor = pen_x.floor();
            let sub_x = (((pen_x - pen_floor) * 4.0) as u8).min(3);
            let key = (face as u8, sz, sub_x, ch);
            let entry = cache
                .entry(key)
                .or_insert_with(|| rasterize_glyph(face, sz, sub_x, ch));
            if entry.w > 0 && entry.h > 0 {
                let gx0 = (pen_floor as i32) + entry.offset_x;
                let gy0 = y + entry.offset_y;
                let sx_start = (cx0 - gx0).max(0) as usize;
                let sy_start = (cy0 - gy0).max(0) as usize;
                let sx_end = (cx1 - gx0).min(entry.w as i32).max(0) as usize;
                let sy_end = (cy1 - gy0).min(entry.h as i32).max(0) as usize;
                if sx_start < sx_end && sy_start < sy_end {
                    for gy in sy_start..sy_end {
                        let dst_row = ((gy0 + gy as i32) as usize) * bw;
                        let src_row = gy * entry.w;
                        for gx in sx_start..sx_end {
                            let ga = entry.alpha[src_row + gx] as u32;
                            if ga == 0 {
                                continue;
                            }
                            let eff_a = if a_scale >= 255 {
                                ga
                            } else {
                                (ga * a_scale + 127) / 255
                            };
                            if eff_a == 0 {
                                continue;
                            }
                            let di = dst_row + (gx0 + gx as i32) as usize;
                            buf[di] = blend_px_linear(
                                buf[di],
                                sr_lin,
                                sg_lin,
                                sb_lin,
                                sr_srgb,
                                sg_srgb,
                                sb_srgb,
                                eff_a,
                                luts,
                            );
                        }
                    }
                }
            }
            pen_x += entry.advance;
            prev_gid = Some(gid);
        }
    });

    pen_x.round() as i32
}

#[allow(clippy::too_many_arguments)]
pub fn draw_ttf(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    text: &str,
    face: FontFace,
    size_px: f32,
    color: u32,
    tracking_px: f32,
) -> i32 {
    draw_ttf_clipped(buf, bw, bh, x, y, text, face, size_px, color, 255, tracking_px, None)
}

#[allow(clippy::too_many_arguments)]
pub fn draw_ttf_shadow(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    text: &str,
    face: FontFace,
    size_px: f32,
    color: u32,
    tracking_px: f32,
) -> i32 {
    let off = if size_px >= 28.0 { 2 } else { 1 };
    draw_ttf_clipped(buf, bw, bh, x + off, y + off, text, face, size_px, 0x030508, 185, tracking_px, None);
    draw_ttf_clipped(buf, bw, bh, x, y, text, face, size_px, color, 255, tracking_px, None)
}

#[allow(clippy::too_many_arguments)]
pub fn draw_ttf_centered(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    cx: i32,
    y: i32,
    text: &str,
    face: FontFace,
    size_px: f32,
    color: u32,
    tracking_px: f32,
) {
    let (w, _) = measure_ttf(text, face, size_px, tracking_px);
    draw_ttf(buf, bw, bh, cx - w / 2, y, text, face, size_px, color, tracking_px);
}

/// Draw uppercase label optically centered BOTH horizontally and vertically inside `r`.
#[allow(clippy::too_many_arguments)]
pub fn draw_ttf_rect_centered(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    r: Rect,
    text: &str,
    face: FontFace,
    size_px: f32,
    color: u32,
    tracking_px: f32,
) {
    let (w, _) = measure_ttf(text, face, size_px, tracking_px);
    let ty = vcenter_y(r, face, size_px);
    draw_ttf_clipped(
        buf,
        bw,
        bh,
        r.x + (r.w - w) / 2,
        ty,
        text,
        face,
        size_px,
        color,
        255,
        tracking_px,
        Some(r),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_ttf_right(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    right_x: i32,
    y: i32,
    text: &str,
    face: FontFace,
    size_px: f32,
    color: u32,
    tracking_px: f32,
) {
    let (w, _) = measure_ttf(text, face, size_px, tracking_px);
    draw_ttf(buf, bw, bh, right_x - w, y, text, face, size_px, color, tracking_px);
}

/// Word-wrapped paragraph renderer for body copy (`IBM Plex Mono`). Returns next `y` below last line.
#[allow(clippy::too_many_arguments)]
pub fn draw_ttf_wrapped(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    max_w: i32,
    line_h: i32,
    text: &str,
    face: FontFace,
    size_px: f32,
    color: u32,
    max_lines: usize,
) -> i32 {
    if max_w <= 20 || max_lines == 0 {
        return y;
    }
    let mut cy = y;
    let mut lines_drawn = 0usize;
    for raw_para in text.split('\n') {
        if lines_drawn >= max_lines {
            break;
        }
        if raw_para.trim().is_empty() {
            cy += line_h / 2;
            continue;
        }
        let mut cur = String::new();
        for word in raw_para.split_whitespace() {
            let cand = if cur.is_empty() {
                word.to_string()
            } else {
                format!("{cur} {word}")
            };
            let (cw, _) = measure_ttf(&cand, face, size_px, 0.0);
            if cw <= max_w || cur.is_empty() {
                cur = cand;
            } else {
                draw_ttf(buf, bw, bh, x, cy, &cur, face, size_px, color, 0.0);
                cy += line_h;
                lines_drawn += 1;
                if lines_drawn >= max_lines {
                    cur.clear();
                    break;
                }
                cur = word.to_string();
            }
        }
        if !cur.is_empty() && lines_drawn < max_lines {
            draw_ttf(buf, bw, bh, x, cy, &cur, face, size_px, color, 0.0);
            cy += line_h;
            lines_drawn += 1;
        }
    }
    cy
}
