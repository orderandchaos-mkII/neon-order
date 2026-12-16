// ============================================================================
// NEON ORDER — Embedded Menu Artwork & Faction Emblem Loader (`image-webp`)
//
// Decodes all 17 high-res menu WebP plates & emblems lazily once via `OnceLock`
// (Native Desktop + Browser WASM parity, ~836 KB total embedded payload!).
//
// Fast software blitters:
//   - `blit_cover`: aspect-preserving cover crop with optional monochrome
//     desaturation (`sat: 0.0..=1.0`) & brightness/tint scaling (for Wasteland 3
//     monochrome -> full-color glowing vertical cards!)
//   - `blit_emblem`: luminance-masked pure-white stencil tinted to any RGB!
// ============================================================================

use std::io::Cursor;
use std::sync::OnceLock;

use image_webp::WebPDecoder;

use crate::render::framebuffer::Rect;
use crate::render::ui_kit::lerp_rgb;

static IMG_TITLE_HERO: &[u8] = include_bytes!("../../assets/menu/title_hero.webp");
static IMG_END_VICTORY: &[u8] = include_bytes!("../../assets/menu/end_victory.webp");
static IMG_END_DEFEAT: &[u8] = include_bytes!("../../assets/menu/end_defeat.webp");
static IMG_BACKDROP_LORE: &[u8] = include_bytes!("../../assets/menu/backdrop_lore.webp");

static IMG_FAC_AEGIS: &[u8] = include_bytes!("../../assets/menu/faction_aegis.webp");
static IMG_FAC_FERRUM: &[u8] = include_bytes!("../../assets/menu/faction_ferrum.webp");
static IMG_FAC_CHIMERA: &[u8] = include_bytes!("../../assets/menu/faction_chimera.webp");

static IMG_TH_FULDA: &[u8] = include_bytes!("../../assets/menu/theater_fulda.webp");
static IMG_TH_FOREST: &[u8] = include_bytes!("../../assets/menu/theater_black_forest.webp");
static IMG_TH_AIRFIELD: &[u8] = include_bytes!("../../assets/menu/theater_airfield.webp");

static IMG_DIFF_EASY: &[u8] = include_bytes!("../../assets/menu/diff_easy.webp");
static IMG_DIFF_MED: &[u8] = include_bytes!("../../assets/menu/diff_medium.webp");
static IMG_DIFF_HARD: &[u8] = include_bytes!("../../assets/menu/diff_hard.webp");
static IMG_DIFF_BRUTAL: &[u8] = include_bytes!("../../assets/menu/diff_brutal.webp");

static IMG_EMB_AEGIS: &[u8] = include_bytes!("../../assets/menu/emblem_aegis.webp");
static IMG_EMB_FERRUM: &[u8] = include_bytes!("../../assets/menu/emblem_ferrum.webp");
static IMG_EMB_CHIMERA: &[u8] = include_bytes!("../../assets/menu/emblem_chimera.webp");

pub struct DecodedPlate {
    pub w: usize,
    pub h: usize,
    /// Packed `0x00RRGGBB` pixels
    pub rgb: Vec<u32>,
}

pub struct DecodedEmblem {
    pub w: usize,
    pub h: usize,
    /// Luminance alpha mask (`0..=255`)
    pub alpha: Vec<u8>,
}

fn decode_webp_rgb(bytes: &[u8]) -> DecodedPlate {
    let mut dec = WebPDecoder::new(Cursor::new(bytes)).expect("valid menu WebP");
    let (w, h) = dec.dimensions();
    let has_alpha = dec.has_alpha();
    let bpp = if has_alpha { 4usize } else { 3usize };
    let mut raw = vec![0u8; (w as usize) * (h as usize) * bpp];
    dec.read_image(&mut raw).expect("decode menu WebP pixels");
    let n = (w as usize) * (h as usize);
    let mut rgb = Vec::with_capacity(n);
    for i in 0..n {
        let b = i * bpp;
        rgb.push(((raw[b] as u32) << 16) | ((raw[b + 1] as u32) << 8) | (raw[b + 2] as u32));
    }
    DecodedPlate {
        w: w as usize,
        h: h as usize,
        rgb,
    }
}

fn decode_webp_emblem(bytes: &[u8]) -> DecodedEmblem {
    let plate = decode_webp_rgb(bytes);
    let mut alpha = Vec::with_capacity(plate.rgb.len());
    for &p in &plate.rgb {
        let r = (p >> 16) & 0xFF;
        let g = (p >> 8) & 0xFF;
        let b = p & 0xFF;
        let luma = (r * 77 + g * 150 + b * 29) >> 8;
        // Clean threshold so black matte stays 100% transparent
        let a = if luma < 24 { 0 } else if luma > 230 { 255 } else { ((luma - 24) * 255 / 206) as u8 };
        alpha.push(a);
    }
    DecodedEmblem {
        w: plate.w,
        h: plate.h,
        alpha,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlateId {
    TitleHero,
    EndVictory,
    EndDefeat,
    BackdropLore,
    Faction(u8),
    Theater(usize),
    Diff(usize),
}

pub struct MenuArtBank {
    title_hero: OnceLock<DecodedPlate>,
    end_victory: OnceLock<DecodedPlate>,
    end_defeat: OnceLock<DecodedPlate>,
    backdrop_lore: OnceLock<DecodedPlate>,
    factions: [OnceLock<DecodedPlate>; 3],
    theaters: [OnceLock<DecodedPlate>; 3],
    diffs: [OnceLock<DecodedPlate>; 4],
    emblems: [OnceLock<DecodedEmblem>; 3],
}

static MENU_ART: OnceLock<MenuArtBank> = OnceLock::new();

pub fn menu_art() -> &'static MenuArtBank {
    MENU_ART.get_or_init(|| MenuArtBank {
        title_hero: OnceLock::new(),
        end_victory: OnceLock::new(),
        end_defeat: OnceLock::new(),
        backdrop_lore: OnceLock::new(),
        factions: [OnceLock::new(), OnceLock::new(), OnceLock::new()],
        theaters: [OnceLock::new(), OnceLock::new(), OnceLock::new()],
        diffs: [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()],
        emblems: [OnceLock::new(), OnceLock::new(), OnceLock::new()],
    })
}

impl MenuArtBank {
    pub fn plate(&self, id: PlateId) -> &DecodedPlate {
        match id {
            PlateId::TitleHero => self.title_hero.get_or_init(|| decode_webp_rgb(IMG_TITLE_HERO)),
            PlateId::EndVictory => self.end_victory.get_or_init(|| decode_webp_rgb(IMG_END_VICTORY)),
            PlateId::EndDefeat => self.end_defeat.get_or_init(|| decode_webp_rgb(IMG_END_DEFEAT)),
            PlateId::BackdropLore => self.backdrop_lore.get_or_init(|| decode_webp_rgb(IMG_BACKDROP_LORE)),
            PlateId::Faction(f) => {
                let idx = (f as usize) % 3;
                let src = [IMG_FAC_AEGIS, IMG_FAC_FERRUM, IMG_FAC_CHIMERA][idx];
                self.factions[idx].get_or_init(|| decode_webp_rgb(src))
            }
            PlateId::Theater(t) => {
                let idx = t % 3;
                let src = [IMG_TH_FULDA, IMG_TH_FOREST, IMG_TH_AIRFIELD][idx];
                self.theaters[idx].get_or_init(|| decode_webp_rgb(src))
            }
            PlateId::Diff(d) => {
                let idx = d % 4;
                let src = [IMG_DIFF_EASY, IMG_DIFF_MED, IMG_DIFF_HARD, IMG_DIFF_BRUTAL][idx];
                self.diffs[idx].get_or_init(|| decode_webp_rgb(src))
            }
        }
    }

    pub fn emblem(&self, faction_id: u8) -> &DecodedEmblem {
        let idx = (faction_id as usize) % 3;
        let src = [IMG_EMB_AEGIS, IMG_EMB_FERRUM, IMG_EMB_CHIMERA][idx];
        self.emblems[idx].get_or_init(|| decode_webp_emblem(src))
    }
}

/// Aspect-preserving cover-crop blit of a menu artwork plate into `dst` with optional
/// saturation (`0.0` = cold Wasteland monochrome steel, `1.0` = vivid full color) and brightness!
#[allow(clippy::too_many_arguments)]
pub fn blit_plate_cover(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    dst: Rect,
    plate: &DecodedPlate,
    sat: f32,
    brightness: f32,
    focal_y: f32, // 0.0 = top-aligned (portraits!), 0.5 = centered
) {
    if dst.w <= 0 || dst.h <= 0 || plate.w == 0 || plate.h == 0 {
        return;
    }
    let x0 = dst.x.max(0);
    let y0 = dst.y.max(0);
    let x1 = (dst.x + dst.w).min(bw as i32);
    let y1 = (dst.y + dst.h).min(bh as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let sw = plate.w as f32;
    let sh = plate.h as f32;
    let dw = dst.w as f32;
    let dh = dst.h as f32;

    // Cover scaling: crop excess axis cleanly with zero stretching
    let scale = (dw / sw).max(dh / sh);
    let src_vis_w = dw / scale;
    let src_vis_h = dh / scale;
    let sx_off = (sw - src_vis_w) * 0.5;
    let sy_off = (sh - src_vis_h) * focal_y.clamp(0.0, 1.0);
    let inv_scale = 1.0 / scale;

    let sat_fp = (sat.clamp(0.0, 1.0) * 256.0).round() as i32;
    let bri_fp = (brightness.clamp(0.0, 1.5) * 256.0).round() as i32;
    let max_sx = (plate.w - 1) as i32;
    let max_sy = (plate.h - 1) as i32;
    let fast_copy = sat_fp >= 255 && (bri_fp - 256).abs() <= 1;

    for py in y0..y1 {
        let fy = sy_off + ((py - dst.y) as f32 + 0.5) * inv_scale;
        let iy = (fy as i32).clamp(0, max_sy) as usize;
        let src_row = iy * plate.w;
        let dst_row = (py as usize) * bw;

        for px in x0..x1 {
            let fx = sx_off + ((px - dst.x) as f32 + 0.5) * inv_scale;
            let ix = (fx as i32).clamp(0, max_sx) as usize;
            let p = plate.rgb[src_row + ix];
            if fast_copy {
                buf[dst_row + px as usize] = p;
                continue;
            }
            let r = ((p >> 16) & 0xFF) as i32;
            let g = ((p >> 8) & 0xFF) as i32;
            let b = (p & 0xFF) as i32;

            // Cold steel luminance for Wasteland 3 unselected monochrome cards
            let luma = (r * 74 + g * 148 + b * 34) >> 8;
            let mr = (luma * 228) >> 8;
            let mg = (luma * 240) >> 8;
            let mb = ((luma * 256) >> 8).min(255);

            let sr = mr + (((r - mr) * sat_fp) >> 8);
            let sg = mg + (((g - mg) * sat_fp) >> 8);
            let sb = mb + (((b - mb) * sat_fp) >> 8);

            let fr = ((sr * bri_fp) >> 8).clamp(0, 255) as u32;
            let fg = ((sg * bri_fp) >> 8).clamp(0, 255) as u32;
            let fb = ((sb * bri_fp) >> 8).clamp(0, 255) as u32;
            buf[dst_row + px as usize] = (fr << 16) | (fg << 8) | fb;
        }
    }
}

/// Blit a monochrome faction emblem tinted to `color` with smooth alpha blending.
pub fn blit_emblem(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    dst: Rect,
    emblem: &DecodedEmblem,
    color: u32,
    alpha: u8,
) {
    if dst.w <= 0 || dst.h <= 0 || alpha == 0 || emblem.w == 0 || emblem.h == 0 {
        return;
    }
    let x0 = dst.x.max(0);
    let y0 = dst.y.max(0);
    let x1 = (dst.x + dst.w).min(bw as i32);
    let y1 = (dst.y + dst.h).min(bh as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let sx_step = (emblem.w as f32) / (dst.w as f32);
    let sy_step = (emblem.h as f32) / (dst.h as f32);
    let a_mul = alpha as u32;

    for py in y0..y1 {
        let fy0 = ((py - dst.y) as f32) * sy_step;
        let fy1 = ((py - dst.y + 1) as f32) * sy_step;
        let iy0 = (fy0.floor() as usize).min(emblem.h - 1);
        let iy1 = (fy1.ceil() as usize).clamp(iy0 + 1, emblem.h);
        let dst_row = (py as usize) * bw;

        for px in x0..x1 {
            let fx0 = ((px - dst.x) as f32) * sx_step;
            let fx1 = ((px - dst.x + 1) as f32) * sx_step;
            let ix0 = (fx0.floor() as usize).min(emblem.w - 1);
            let ix1 = (fx1.ceil() as usize).clamp(ix0 + 1, emblem.w);

            let mut acc = 0u32;
            let mut cnt = 0u32;
            for sy in iy0..iy1 {
                let srow = sy * emblem.w;
                for sx in ix0..ix1 {
                    acc += emblem.alpha[srow + sx] as u32;
                    cnt += 1;
                }
            }
            let ma = acc / cnt.max(1);
            if ma == 0 {
                continue;
            }
            let eff_a = (ma * a_mul + 127) / 255;
            if eff_a > 0 {
                let di = dst_row + px as usize;
                buf[di] = lerp_rgb(buf[di], color, eff_a);
            }
        }
    }
}
