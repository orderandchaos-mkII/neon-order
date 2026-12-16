// ============================================================================
// NEON ORDER — Binary Studio Art Pack Loader (`assets/art_pack.noap`)
//
// Loads the single zlib-compressed `NOAP` v1 studio asset pack once via
// `OnceLock` on BOTH Native Desktop & Browser WASM (`include_bytes!`):
//   - 12 seamless 256x256 RGBA painterly zero-green terrain tiles + height
//   - 6 jagged 2:1 isometric scrapyard dense-cover `IsoProp` sprites + shadows
//   - 4 navigable 2:1 isometric light-cover `IsoProp` sprites + shadows
//   - 6 brutalist 2:1 isometric master building archetypes (scaled dynamically
//     to exact `(bw, bh, stories, dmg_stage)` footprints with NW->SE shadows!)
//   - 6 top-down 128x128 RGBA battlefield ground decals (craters, oil, rubble)
// ============================================================================

use std::io::Read;
use std::sync::OnceLock;

use flate2::read::ZlibDecoder;

use crate::engine::types::{
    BVAR_AIR_TERMINAL, BVAR_ARCOLOGY, BVAR_BARN, BVAR_COMMERCIAL, BVAR_FACTORY, BVAR_FARMHOUSE,
    BVAR_HYDROPONIC, BVAR_MALL, BVAR_RAIL_STATION, BVAR_RELAY, BVAR_SAWMILL, BVAR_SILO,
    BVAR_TENEMENT, BVAR_TOWER_UTIL, BVAR_UTILITY,
};
use crate::render::iso_baker::{OPAQUE_FLAG, SHADOW_FLAG};
use crate::render::sprites::IsoProp;
use crate::render::textures::{TEX_COUNT, TEX_PIXELS};

static ART_PACK_BYTES: &[u8] = include_bytes!("../../assets/art_pack.noap");
static ART_PACK: OnceLock<ArtPack> = OnceLock::new();

pub const DECAL_SIZE: usize = 128;

pub struct DecalRgba {
    pub w: usize,
    pub h: usize,
    /// Flat RGBA `[r, g, b, a]` bytes (`128 * 128 * 4`).
    pub rgba: Vec<u8>,
}

pub struct ArtPack {
    pub textures: Vec<[u8; 4]>,
    pub covers: Vec<IsoProp>,
    pub light_covers: Vec<IsoProp>,
    pub buildings: Vec<IsoProp>,
    pub decals: Vec<DecalRgba>,
}

pub fn art_pack() -> &'static ArtPack {
    ART_PACK.get_or_init(ArtPack::load)
}

#[inline]
fn read_u16(buf: &[u8], cur: &mut usize) -> u16 {
    let v = u16::from_le_bytes([buf[*cur], buf[*cur + 1]]);
    *cur += 2;
    v
}

#[inline]
fn read_i16(buf: &[u8], cur: &mut usize) -> i16 {
    read_u16(buf, cur) as i16
}

#[inline]
fn read_u32(buf: &[u8], cur: &mut usize) -> u32 {
    let v = u32::from_le_bytes([buf[*cur], buf[*cur + 1], buf[*cur + 2], buf[*cur + 3]]);
    *cur += 4;
    v
}

impl ArtPack {
    fn load() -> Self {
        let mut dec = ZlibDecoder::new(ART_PACK_BYTES);
        let mut raw = Vec::with_capacity(6 * 1024 * 1024);
        dec.read_to_end(&mut raw).expect("decompress art_pack.noap");

        assert!(raw.len() >= 28 && &raw[0..4] == b"NOAP", "invalid art_pack.noap magic");
        let mut cur = 4usize;
        let _ver = read_u32(&raw, &mut cur);
        let n_tex = read_u32(&raw, &mut cur) as usize;
        let n_cov = read_u32(&raw, &mut cur) as usize;
        let n_lcov = read_u32(&raw, &mut cur) as usize;
        let n_bldg = read_u32(&raw, &mut cur) as usize;
        let n_dec = read_u32(&raw, &mut cur) as usize;

        let mut textures = vec![[0u8; 4]; TEX_COUNT * TEX_PIXELS];
        for _ in 0..n_tex {
            let tid = read_u32(&raw, &mut cur) as usize;
            let byte_len = TEX_PIXELS * 4;
            if tid < TEX_COUNT {
                let dst = &mut textures[tid * TEX_PIXELS..(tid + 1) * TEX_PIXELS];
                let src = &raw[cur..cur + byte_len];
                for (i, px) in dst.iter_mut().enumerate() {
                    let b = i * 4;
                    *px = [src[b], src[b + 1], src[b + 2], src[b + 3]];
                }
            }
            cur += byte_len;
        }

        let mut read_prop_vec = |count: usize| -> Vec<IsoProp> {
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                let _id = read_u32(&raw, &mut cur);
                let w = read_u16(&raw, &mut cur) as usize;
                let h = read_u16(&raw, &mut cur) as usize;
                let ax = read_i16(&raw, &mut cur) as i32;
                let ay = read_i16(&raw, &mut cur) as i32;
                let n_px = w * h;
                let mut pixels = Vec::with_capacity(n_px);
                for _ in 0..n_px {
                    pixels.push(read_u32(&raw, &mut cur));
                }
                out.push(IsoProp::new(w, h, ax, ay, pixels));
            }
            out
        };

        let mut covers = read_prop_vec(n_cov);
        // Re-project clean, unified E-NE ground-plane shadows (matching `iso_baker`'s exact sun angle)
        // for tall/open-legged/canopy/landmark covers (deadwood trees, pylons, gantry cranes, pipe bridges,
        // arches, ruins, crags & utility landmarks) with automatic canvas expansion so nothing clips!
        for (cid, pr) in covers.iter_mut().enumerate() {
            let reproject = matches!(cid, 0..=3 | 12..=36 | 61..=68 | 81..=86 | 109..=142);
            if reproject {
                let sh_len = match cid {
                    15 | 23 | 14 | 13 => 0.56,                      // Standing pylons, cranes, skyscrapers & factories
                    0..=3 | 18..=21 | 119..=125 | 127..=140 => 0.48, // Standing trees (all 8 species x 3 variants + deadwood)
                    126 | 141 | 142 => 0.36,                         // Low conifer & juniper scrub understory (3 variants)
                    109..=115 => 0.50,                               // Clarifiers, transformers, switchgear & fuel tanks
                    _ => 0.46,
                };
                reproject_prop_shadow(pr, sh_len);
            }
        }
        let light_covers = read_prop_vec(n_lcov);
        let buildings = read_prop_vec(n_bldg);

        let mut decals = Vec::with_capacity(n_dec);
        let dec_bytes = DECAL_SIZE * DECAL_SIZE * 4;
        for _ in 0..n_dec {
            let _id = read_u32(&raw, &mut cur);
            let rgba = raw[cur..cur + dec_bytes].to_vec();
            cur += dec_bytes;
            decals.push(DecalRgba {
                w: DECAL_SIZE,
                h: DECAL_SIZE,
                rgba,
            });
        }

        Self {
            textures,
            covers,
            light_covers,
            buildings,
            decals,
        }
    }

    /// Build a footprint-exact 2x HI-RES brutalist building `IsoProp` by resampling the
    /// matching painterly master building archetype to `(bw, bh, stories, dmg_stage, style_seed)` and
    /// projecting a razor-sharp NW->SE ground silhouette cast shadow (`SHADOW_FLAG`).
    /// `style_seed` (`0..=3`) breaks architectural repetition across neighboring blocks and
    /// automatically leverages extended master slots (`6..17`) whenever packed into `art_pack.noap`.
    pub fn build_building_prop(
        &self,
        variant: u8,
        stories: u8,
        dmg_stage: u8,
        bw: u8,
        bh: u8,
        style_seed: u8,
    ) -> IsoProp {
        let bw_f = (bw as f32).clamp(1.0, 5.0);
        let bh_f = (bh as f32).clamp(1.0, 5.0);
        let flip_x = false;
        let ss = (style_seed & 3) as usize;
        let has_ext = self.buildings.len() >= 18;
        let has_farm = self.buildings.len() >= 22;
        let has_world = self.buildings.len() >= 30;

        // Pick distinct architectural silhouette & concrete temperature per `(variant, stories, style_seed)`!
        // Base masters (0..=5): 0=tower, 1=foundry, 2=tenement, 3=bunker_relay, 4=silo_refinery, 5=damaged_ruin
        // Extended slots (6..=17): tenements (6..8), towers/civic (9..11), industrial (12..14), mil/ruin (15..17)
        // Farm slots (18..=21): farmhouses (18..19), corrugated barns (20..21)
        // Worldbuilding slots (22..=29): 22=mall, 23=air_terminal, 24=rail_station, 25=pump_house,
        //                                26=cooling_tower, 27=water_tower, 28=office_slab, 29=timber_mill
        let (master_idx, mut tint, sh_len, style_h_mul) = if dmg_stage >= 2 {
            let m = if has_ext && (ss & 1) == 1 { 17usize } else { 5usize };
            (m, (0.75f32, 0.73f32, 0.72f32), 0.36f32, 0.84f32)
        } else {
            match variant {
                BVAR_ARCOLOGY => {
                    // Tall 5F+ urban skyscrapers & dark-slate corporate blocks strictly for stories >= 3
                    let m = if has_world {
                        if stories >= 3 { [0, 28, 11, 9][ss] } else { [28, 10, 7, 6][ss] }
                    } else if has_ext {
                        if stories >= 3 { [0, 9, 11, 9][ss] } else { [10, 7, 6, 2][ss] }
                    } else {
                        [0, 0, 3, 2][ss]
                    };
                    let t = [(0.80, 0.87, 0.96), (0.86, 0.89, 0.94), (0.90, 0.90, 0.91), (0.76, 0.82, 0.90)][ss];
                    let hm = [1.04, 1.00, 1.08, 1.04][ss];
                    (m, t, 0.62, hm)
                }
                BVAR_FACTORY => {
                    let m = if has_world {
                        if stories <= 1 { [12, 25, 1, 14][ss] } else { [1, 12, 25, 4][ss] }
                    } else if has_ext {
                        if stories <= 1 { [12, 14, 1, 13][ss] } else { [1, 12, 14, 4][ss] }
                    } else {
                        [1, 1, 4, 3][ss]
                    };
                    let t = [(1.02, 0.86, 0.78), (0.84, 0.86, 0.90), (0.94, 0.89, 0.84), (0.78, 0.81, 0.85)][ss];
                    let hm = [1.00, 0.96, 1.04, 0.94][ss];
                    (m, t, 0.56, hm)
                }
                BVAR_COMMERCIAL => {
                    // Mix cool dark-slate office slabs (`28`), civic halls (`10`) & glassless towers (`9/11`)!
                    let m = if has_world {
                        if stories >= 3 { [28, 9, 11, 0][ss] }
                        else if stories == 1 { [10, 8, 28, 6][ss] }
                        else { [28, 10, 7, 28][ss] }
                    } else if has_ext {
                        if stories >= 3 { [9, 11, 0, 10][ss] }
                        else if stories == 1 { [8, 10, 6, 7][ss] }
                        else { [10, 7, 6, 2][ss] }
                    } else if stories >= 3 {
                        [0, 0, 2, 3][ss]
                    } else if stories == 1 {
                        [3, 1, 2, 3][ss]
                    } else {
                        [2, 0, 3, 1][ss]
                    };
                    let t = [(0.86, 0.90, 0.96), (0.94, 0.90, 0.85), (0.76, 0.81, 0.88), (0.88, 0.88, 0.88)][ss];
                    let hm = [1.00, 1.04, 0.96, 1.00][ss];
                    (m, t, 0.56, hm)
                }
                BVAR_HYDROPONIC => {
                    let m = if has_ext { [14, 4, 12, 13][ss] } else { [4, 1, 4, 3][ss] };
                    let t = [(0.86, 0.89, 0.90), (0.82, 0.85, 0.87), (0.94, 0.88, 0.82), (0.79, 0.83, 0.88)][ss];
                    let hm = [1.00, 0.94, 1.04, 0.90][ss];
                    (m, t, 0.54, hm)
                }
                BVAR_RELAY => {
                    // Dedicated Military Radar Watchtower (`16`) strictly for lone `stories >= 3` lookouts;
                    // squat command bunker (`15`) / relay (`3`) for 1-2F!
                    let m = if has_ext {
                        if stories >= 3 { [16, 16, 16, 16][ss] }
                        else if stories == 1 { [15, 3, 15, 3][ss] }
                        else { [3, 15, 3, 14][ss] }
                    } else {
                        [3, 3, 0, 4][ss]
                    };
                    let t = [(0.84, 0.89, 0.96), (0.78, 0.82, 0.87), (0.88, 0.90, 0.92), (0.82, 0.86, 0.91)][ss];
                    let hm = [1.00, 0.94, 1.04, 0.96][ss];
                    (m, t, 0.48, hm)
                }
                BVAR_TENEMENT => {
                    // Strongly diversified silhouettes & concrete temperatures (breaks sea-of-beige cloning!)
                    let m = if has_world {
                        if stories >= 3 { [9, 28, 11, 0][ss] }
                        else if stories == 1 { [8, 6, 10, 2][ss] }
                        else { [6, 28, 7, 8][ss] }
                    } else if has_ext {
                        if stories >= 3 { [9, 11, 0, 7][ss] }
                        else if stories == 1 { [8, 2, 6, 10][ss] }
                        else { [2, 6, 7, 8][ss] }
                    } else if stories >= 3 {
                        [0, 2, 0, 3][ss]
                    } else {
                        [2, 3, 1, 0][ss]
                    };
                    // 4 genuinely distinct architectural material palettes: cool slate, dark soot-grey, ochre plaster, weathered terracotta-ash!
                    let t = [(0.78, 0.83, 0.89), (0.96, 0.89, 0.80), (0.74, 0.76, 0.80), (0.93, 0.81, 0.74)][ss];
                    let hm = [1.00, 0.92, 1.05, 0.95][ss];
                    (m, t, 0.54, hm)
                }
                BVAR_SILO => {
                    let m = if has_ext { [4, 4, 14, 12][ss] } else { [4, 4, 1, 3][ss] };
                    let t = [(1.02, 0.90, 0.82), (0.86, 0.88, 0.90), (0.94, 0.85, 0.78), (0.82, 0.84, 0.88)][ss];
                    let hm = [1.02, 0.96, 1.06, 0.96][ss];
                    (m, t, 0.56, hm)
                }
                BVAR_FARMHOUSE => {
                    // Desolate Stone & Patched-Tin Rural Farmhouses (`BLDG 18` 2F stone house, `BLDG 19` 1F cottage!)
                    let m = if has_farm {
                        if stories >= 2 { [18, 18, 19, 18][ss] } else { [19, 18, 19, 19][ss] }
                    } else {
                        2
                    };
                    let t = [(0.98, 0.94, 0.88), (0.92, 0.89, 0.85), (1.02, 0.95, 0.86), (0.88, 0.86, 0.83)][ss];
                    let hm = [0.96, 0.92, 1.00, 0.94][ss];
                    (m, t, 0.50, hm)
                }
                BVAR_BARN => {
                    // Run-Down Corrugated Iron Barns (`BLDG 20`) & Rural Grain Silo Machinery Sheds (`BLDG 21`)!
                    let m = if has_farm {
                        if bw >= 4 { [20, 20, 21, 20][ss] } else { [21, 20, 21, 20][ss] }
                    } else {
                        1
                    };
                    let t = [(0.98, 0.93, 0.87), (0.92, 0.88, 0.84), (1.02, 0.94, 0.85), (0.90, 0.87, 0.82)][ss];
                    let hm = [0.98, 0.94, 1.02, 0.96][ss];
                    (m, t, 0.52, hm)
                }
                BVAR_MALL => {
                    // Wide Brutalist Shopping Mall / Commercial Retail Arcade (`BLDG 22`) fronting civic CarParks!
                    let m = if has_world { 22 } else if has_ext { 10 } else { 2 };
                    let t = [(0.94, 0.94, 0.93), (0.88, 0.90, 0.93), (0.96, 0.92, 0.88), (0.86, 0.88, 0.90)][ss];
                    let hm = if stories <= 1 { 1.14 } else { 1.00 };
                    (m, t, 0.54, hm)
                }
                BVAR_AIR_TERMINAL => {
                    // Wide Brutalist Airbase Passenger & Cargo Terminal Hall (`BLDG 23`)!
                    let m = if has_world { 23 } else if has_ext { 10 } else { 3 };
                    let t = [(0.90, 0.92, 0.95), (0.85, 0.88, 0.92), (0.92, 0.91, 0.90), (0.84, 0.86, 0.90)][ss];
                    let hm = if stories <= 1 { 1.14 } else { 1.02 };
                    (m, t, 0.54, hm)
                }
                BVAR_RAIL_STATION => {
                    // Post-Industrial Commuter & Freight Railhead Terminal Station (`BLDG 24`)!
                    let m = if has_world { 24 } else if has_ext { 12 } else { 1 };
                    let t = [(0.98, 0.93, 0.89), (0.92, 0.88, 0.85), (1.00, 0.92, 0.86), (0.90, 0.87, 0.84)][ss];
                    let hm = if stories <= 1 { 1.14 } else { 1.02 };
                    (m, t, 0.54, hm)
                }
                BVAR_UTILITY => {
                    // 1F -> Brick Municipal Water/Sewage Pump House (`BLDG 25`); 2F+ -> HV Electrical Substation House (`BLDG 14`)!
                    let m = if stories <= 1 && has_world {
                        25
                    } else if has_ext {
                        14
                    } else {
                        3
                    };
                    let t = [(0.96, 0.92, 0.88), (0.88, 0.90, 0.92), (0.94, 0.90, 0.86), (0.86, 0.88, 0.90)][ss];
                    let hm = if stories <= 1 { 1.16 } else { 1.02 };
                    (m, t, 0.52, hm)
                }
                BVAR_TOWER_UTIL => {
                    // 3x3 / 3F -> Hyperbolic Industrial Cooling Tower (`BLDG 26`); 2x2 -> Elevated Rusted Water Tower (`BLDG 27`)!
                    if (bw >= 3 || stories >= 3) && has_world {
                        (26, (0.92, 0.91, 0.89), 0.64, 0.88)
                    } else if has_world {
                        (27, (0.94, 0.92, 0.90), 0.66, 1.02)
                    } else {
                        (4, (0.92, 0.90, 0.88), 0.56, 1.00)
                    }
                }
                BVAR_SAWMILL => {
                    // Corrugated Timber Sawmill & Sawdust Cyclone Processing Hall (`BLDG 29`)!
                    let m = if has_world { 29 } else if has_ext { 12 } else { 1 };
                    let t = [(0.98, 0.94, 0.88), (0.92, 0.89, 0.85), (1.00, 0.93, 0.86), (0.88, 0.86, 0.84)][ss];
                    let hm = if stories <= 1 { 1.15 } else { 1.00 };
                    (m, t, 0.52, hm)
                }
                _ => {
                    // BVAR_HANGAR: STRICTLY arched/industrial aircraft & depot hangars (`BLDG 13`!) —
                    // NEVER squat concrete bunkers (`BLDG 15`) or smokestack factories pretending to be hangars!
                    let m = if has_ext { 13 } else { 1 };
                    let t = [(0.88, 0.91, 0.95), (0.82, 0.85, 0.88), (0.95, 0.89, 0.83), (0.80, 0.84, 0.88)][ss];
                    let hm = [1.04, 1.08, 1.00, 1.06][ss];
                    (m, t, 0.48, hm)
                }
            }
        };

        if dmg_stage == 1 {
            tint = (tint.0 * 0.76, tint.1 * 0.72, tint.2 * 0.69);
        }

        let src = &self.buildings[master_idx.min(self.buildings.len().saturating_sub(1))];
        // Exact 2x HI-RES isometric horizontal footprint width = (bw + bh) * 32 px!
        let target_w = ((bw_f + bh_f) * 32.0 + 4.0).round() as usize;
        let aspect = (src.h as f32) / (src.w.max(1) as f32);
        let story_h_mul = if dmg_stage >= 2 {
            style_h_mul
        } else {
            let base_h = match stories {
                1 => 0.84,
                2 => 0.98,
                _ => 1.12,
            };
            base_h * style_h_mul
        };
        let dw = target_w.clamp(56, 340);
        let dh = (((dw as f32) * aspect * story_h_mul).round() as usize).clamp(44, 340);

        let pad_l = 6usize;
        let pad_t = 6usize;
        let pad_r = ((dh as f32) * sh_len * 1.05) as usize + 20;
        let pad_b = 12usize;
        let ow = dw + pad_l + pad_r;
        let oh = dh + pad_t + pad_b;

        let ax = (pad_l + dw / 2) as i32;
        // Preserve master sprite's exact base-diamond center ratio
        let master_bot_frac = ((src.h as i32 - src.anchor_y) as f32 / (src.h.max(1) as f32)).clamp(0.18, 0.42);
        let ay = (pad_t + dh) as i32 - ((dh as f32) * master_bot_frac).round() as i32;

        let mut pixels = vec![0u32; ow * oh];

        let sx_step = (src.w as f32) / (dw as f32);
        let sy_step = (src.h as f32) / (dh as f32);
        let dmg1_scorch = dmg_stage == 1;

        for py in 0..dh {
            let fy0 = (py as f32) * sy_step;
            let fy1 = ((py + 1) as f32) * sy_step;
            let iy0 = (fy0.floor() as usize).min(src.h - 1);
            let iy1 = (fy1.ceil() as usize).clamp(iy0 + 1, src.h);
            let y_frac = (py as f32) / (dh.max(1) as f32);

            for px in 0..dw {
                let dpx = if flip_x { dw - 1 - px } else { px };
                let fx0 = (dpx as f32) * sx_step;
                let fx1 = ((dpx + 1) as f32) * sx_step;
                let ix0 = (fx0.floor() as usize).min(src.w - 1);
                let ix1 = (fx1.ceil() as usize).clamp(ix0 + 1, src.w);

                let mut r_acc = 0u32;
                let mut g_acc = 0u32;
                let mut b_acc = 0u32;
                let mut hit = 0u32;
                let mut tot = 0u32;
                for sy in iy0..iy1 {
                    let srow = sy * src.w;
                    for sx in ix0..ix1 {
                        let p = src.pixels[srow + sx];
                        tot += 1;
                        if p >= OPAQUE_FLAG {
                            r_acc += (p >> 16) & 0xFF;
                            g_acc += (p >> 8) & 0xFF;
                            b_acc += p & 0xFF;
                            hit += 1;
                        }
                    }
                }
                if hit * 2 >= tot && hit > 0 {
                    let inv = 1.0 / (hit as f32);
                    let mut r = (r_acc as f32) * inv * tint.0;
                    let mut g = (g_acc as f32) * inv * tint.1;
                    let mut b = (b_acc as f32) * inv * tint.2;

                    // Scorch marks & subtle darkened soot bands on damaged (stage 1) structures
                    if dmg1_scorch {
                        let h = ((px as u32).wrapping_mul(73) ^ (py as u32).wrapping_mul(193)) & 31;
                        let scorch = if y_frac < 0.42 && h < 9 { 0.56 } else { 1.0 };
                        r *= scorch;
                        g *= scorch;
                        b *= scorch;
                    }

                    let ox = pad_l + px;
                    let oy = pad_t + py;
                    let ri = r.clamp(0.0, 255.0) as u32;
                    let gi = g.clamp(0.0, 255.0) as u32;
                    let bi = b.clamp(0.0, 255.0) as u32;
                    pixels[oy * ow + ox] = OPAQUE_FLAG | (ri << 16) | (gi << 8) | bi;
                }
            }
        }

        // Project clean, roof-preserving E-NE directional shadow matching `iso_baker`'s exact sun vector
        // (eliminates shredded zebra-stripe water-tower shadows, chimney notches & drooping front triangles!).
        let mut prop = IsoProp::new(ow, oh, ax, ay, pixels);
        reproject_prop_shadow(&mut prop, sh_len);
        prop
    }
}

/// Strip any existing `SHADOW_FLAG` pixels and project a physically grounded 2:1 isometric
/// directional shadow matching `iso_baker.rs`'s exact sun ray (W-SW sun casting toward E-NE,
/// `dy / dx = -0.12`, so shadows hug shaded SE/NE walls cleanly and NEVER droop below front corners!).
///
/// Reconstructs the exact 2:1 base diamond (`y_front(x)` V-edge and `y_back(x)` inverted-V edge)
/// from the structure's ground footprint `[base_min_x..=base_max_x]`, then maps every pixel `(ox, oy)`
/// via `g_y = (oy + h_wall).clamp(y_back(ox), y_front(ox))`:
/// - Vertical walls & legs smoothly taper from `Z = h_wall` down to `Z = 0` at their concrete footings.
/// - Flat roofs, pitched gables & elevated cylindrical water tanks preserve their FULL 2:1 isometric
///   depth (`y_back..y_front`) instead of collapsing into a 1D line or jumping into mid-air over gaps!
/// - Auto-expands canvas right/top/bottom padding if needed so tall landmarks never clip their shadows.
fn reproject_prop_shadow(prop: &mut IsoProp, sh_len: f32) {
    let old_w = prop.w;
    let old_h = prop.h;
    if old_w == 0 || old_h == 0 {
        return;
    }

    let mut col_bot = vec![-1i32; old_w];
    let mut y_bot_global = -1i32;
    let mut min_ox = old_w;
    let mut max_ox = 0usize;
    let mut min_oy = old_h;

    for py in 0..old_h {
        let row = py * old_w;
        for px in 0..old_w {
            let p = prop.pixels[row + px];
            if p == SHADOW_FLAG {
                prop.pixels[row + px] = 0;
            } else if p >= OPAQUE_FLAG {
                let yi = py as i32;
                if yi > col_bot[px] {
                    col_bot[px] = yi;
                }
                if yi > y_bot_global {
                    y_bot_global = yi;
                }
                if px < min_ox { min_ox = px; }
                if px > max_ox { max_ox = px; }
                if py < min_oy { min_oy = py; }
            }
        }
    }
    if y_bot_global < 0 || min_ox >= max_ox {
        return;
    }

    let total_h = (y_bot_global - min_oy as i32 + 1).max(1) as f32;
    let y_apex = y_bot_global as f32;

    // Measure ground footprint `[base_min_x..=base_max_x]` from the lower 42% of the silhouette
    // so wide overhanging tree canopies don't inflate the ground diamond of a narrow trunk!
    let base_cut_y = (y_apex - total_h * 0.42).floor() as i32;
    let mut base_min_x = old_w;
    let mut base_max_x = 0usize;
    for (ox, &bot) in col_bot.iter().enumerate().take(max_ox + 1).skip(min_ox) {
        if bot >= base_cut_y {
            if ox < base_min_x { base_min_x = ox; }
            if ox > base_max_x { base_max_x = ox; }
        }
    }
    if base_max_x <= base_min_x + 4 {
        base_min_x = min_ox;
        base_max_x = max_ox;
    }

    // Exact South front-most ground corner `x_apex` from the bottom-most opaque pixels
    let mut apex_sum = 0.0f32;
    let mut apex_cnt = 0.0f32;
    for (ox, &bot) in col_bot.iter().enumerate().take(max_ox + 1).skip(min_ox) {
        if bot >= y_bot_global - 4 {
            apex_sum += ox as f32;
            apex_cnt += 1.0;
        }
    }
    let x_apex = if apex_cnt > 0.0 {
        (apex_sum / apex_cnt).clamp(base_min_x as f32 + 1.0, base_max_x as f32 - 1.0)
    } else {
        (prop.anchor_x as f32).clamp(base_min_x as f32 + 1.0, base_max_x as f32 - 1.0)
    };

    // Exact 2:1 isometric ground diamond vertices (works for BOTH symmetric & rectangular bw != bh footprints!)
    let w_l = (x_apex - base_min_x as f32).max(2.0);
    let w_r = (base_max_x as f32 - x_apex).max(2.0);
    let base_w = w_l + w_r;
    let d_y = 0.5 * base_w;
    let x_north = base_min_x as f32 + w_r;
    let y_north = y_apex - d_y;
    let y_west = y_apex - 0.5 * w_l;
    let y_east = y_apex - 0.5 * w_r;

    // Vertical wall/tower elevation from back corner `N` up to the roofline / tank top
    let h_wall = (y_north - min_oy as f32).clamp(total_h * 0.24, total_h * 0.92);

    // Unified W-SW sun shining toward E-NE (`dy / dx = -0.12`, exact match to `iso_baker.rs` units!)
    let sun_dx = (sh_len * 0.98).clamp(0.32, 0.72);
    let sun_dy = -sun_dx * 0.12;

    // Precompute exact projected shadow extents so we can expand the canvas cleanly with ZERO clipping!
    let mut max_sh_x = old_w as i32 - 1;
    let mut min_sh_y = 0i32;
    let mut max_sh_y = old_h as i32 - 1;
    let mut y_front_col = vec![y_apex; old_w];
    let mut y_back_col = vec![y_north; old_w];
    for ox in min_ox..=max_ox {
        let oxf = ox as f32;
        let (yf, yb) = if ox < base_min_x {
            (y_west, y_west)
        } else if ox > base_max_x {
            (y_east, y_east)
        } else {
            let yf = y_apex - 0.5 * (oxf - x_apex).abs();
            let yb = y_north + 0.5 * (oxf - x_north).abs();
            (yf, yb.min(yf))
        };
        y_front_col[ox] = yf;
        y_back_col[ox] = yb;
    }

    for ox in min_ox..=max_ox {
        let y_end = (col_bot[ox].max(0) as usize).min(old_h - 1);
        let yf = y_front_col[ox];
        let yb = y_back_col[ox];
        for oy in min_oy..=y_end {
            if prop.pixels[oy * old_w + ox] < OPAQUE_FLAG {
                continue;
            }
            let gy = (oy as f32 + h_wall).clamp(yb, yf);
            let h_px = (gy - oy as f32).max(0.0);
            let sx = (ox as f32 + h_px * sun_dx).round() as i32 + 2;
            let sy = (gy + h_px * sun_dy).round() as i32;
            if sx > max_sh_x { max_sh_x = sx; }
            if sy - 2 < min_sh_y { min_sh_y = sy - 2; }
            if sy + 2 > max_sh_y { max_sh_y = sy + 2; }
        }
    }

    let pad_top = (-min_sh_y).max(0) as usize;
    let new_w = ((max_sh_x + 3).max(old_w as i32) as usize).min(old_w + 180);
    let new_h = ((max_sh_y + 3 + pad_top as i32).max((old_h + pad_top) as i32) as usize).min(old_h + pad_top + 64);
    if new_w != old_w || new_h != old_h || pad_top > 0 {
        let mut expanded = vec![0u32; new_w * new_h];
        for py in 0..old_h {
            let dst_y = py + pad_top;
            if dst_y >= new_h { break; }
            let src_row = py * old_w;
            let dst_row = dst_y * new_w;
            expanded[dst_row..dst_row + old_w].copy_from_slice(&prop.pixels[src_row..src_row + old_w]);
        }
        prop.pixels = expanded;
        prop.w = new_w;
        prop.h = new_h;
        prop.anchor_y += pad_top as i32;
    }

    let ow = prop.w;
    let oh = prop.h;
    let mut sh_mask = vec![0u8; ow * oh];

    for ox in min_ox..=max_ox {
        let y_end = (col_bot[ox].max(0) as usize).min(old_h - 1);
        let yf = y_front_col[ox];
        let yb = y_back_col[ox];
        for oy in min_oy..=y_end {
            let src_y = oy + pad_top;
            if src_y >= oh || prop.pixels[src_y * ow + ox] < OPAQUE_FLAG {
                continue;
            }
            let gy = (oy as f32 + h_wall).clamp(yb, yf);
            let h_px = (gy - oy as f32).max(0.0);
            let sh_x = (ox as f32 + h_px * sun_dx).round() as i32;
            let sh_y = (gy + h_px * sun_dy).round() as i32 + pad_top as i32;
            // Crisp 2x2 footprint keeps water-tower steel legs & roofs sharp while preventing 1px skips
            for dy in 0..=1i32 {
                let ty = sh_y + dy;
                if ty < 0 || ty >= oh as i32 { continue; }
                let trow = (ty as usize) * ow;
                for dx in 0..=1i32 {
                    let tx = sh_x + dx;
                    if tx >= 0 && tx < ow as i32 {
                        sh_mask[trow + (tx as usize)] = 1;
                    }
                }
            }
        }
    }

    // 1-pass 4-neighbor hole-close so diagonal projections never show 1px interior pinholes
    for py in 1..(oh.saturating_sub(1)) {
        let row = py * ow;
        for px in 1..(ow.saturating_sub(1)) {
            let i = row + px;
            if prop.pixels[i] != 0 {
                continue;
            }
            let hit = sh_mask[i] != 0
                || (sh_mask[i - 1] + sh_mask[i + 1] + sh_mask[i - ow] + sh_mask[i + ow]) >= 3;
            if hit {
                prop.pixels[i] = SHADOW_FLAG;
            }
        }
    }
    prop.compute_row_bounds();
}
