// ============================================================================
// NEON ORDER (Rust) — High-Fidelity Continuous WARNO x Blade Runner Landscape,
// Curved Spline Roads, Unified Multi-Tile Brutalist Architecture & Organic Woods
//
// Completely ditches coarse diamond-tile voxel grids in favor of:
//   1. Continuous world-space DEM hill-shaded terrain (smooth rolling ridges,
//      fBm-warped organic shorelines, tilted irregular patchwork hydro-farms,
//      graded forest duff transitions, zero per-tile borders!)
//   2. 1-pixel continuous Catmull-Rom curved asphalt highways, concrete curbs,
//      tire-wear tracks, wet neon puddle reflections, parapet bridges & rutted
//      rural farm tracks (completely off the coarse grid!)
//   3. Unified multi-tile (bw x bh) brutalist Blade Runner buildings (single
//      cohesive illustrated structures with pilasters, rain-stained concrete,
//      recessed glowing amber/CRT window bays, vertical neon signs, vaulted
//      glass hydroponic greenhouse halls, twin silos & sawtooth foundries!)
//   4. Organic multi-clustered dark pine & rain-wet woodland canopies (zero
//      geometric lollipop trees!)
//
// Performance architecture (ZERO visual quality sacrifice):
//   - Flat AoS `[water, ford, forest, urban]` quad grid + 1-byte per-tile/quad
//     presence bitmasks so flat open tiles skip DEM iterations, hill-shade
//     samples, water/quay checks, shadow probes & urban feature loops in O(1)!
//   - 16px (1-tile) flat CSR road-segment spatial index with squared-distance
//     comparisons (`sqrt` deferred once after the loop!)
//   - Dynamic 64-row work-stealing across CPU cores to eliminate isometric
//     diamond strip imbalance, plus SWAR 2-channel 2x2 mipmap downsampling
//   - Zero per-pixel libm `floorf` / `roundf` / `sinf` calls!
// ============================================================================

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Mutex;

use crate::engine::maps::{
    map_farm_parcels, map_urban_features, point_in_poly_world, FarmParcel, FeatureKind, RoadSpline,
    UrbanFeature, MAP2_RUNWAY_CROSS, MAP2_RUNWAY_MAIN, MAPS,
};
use crate::engine::types::*;
use crate::render::iso_baker::OPAQUE_FLAG;
use crate::render::sprites::IsoProp;
use crate::render::textures::*;

const BAYER4_F: [f32; 16] = [
    (0.0 / 16.0 - 0.5) * 0.014,  0.0,                         (2.0 / 16.0 - 0.5) * 0.014,  (10.0 / 16.0 - 0.5) * 0.014,
    (12.0 / 16.0 - 0.5) * 0.014, (4.0 / 16.0 - 0.5) * 0.014,  (14.0 / 16.0 - 0.5) * 0.014, (6.0 / 16.0 - 0.5) * 0.014,
    (3.0 / 16.0 - 0.5) * 0.014,  (11.0 / 16.0 - 0.5) * 0.014, (1.0 / 16.0 - 0.5) * 0.014,  (9.0 / 16.0 - 0.5) * 0.014,
    (15.0 / 16.0 - 0.5) * 0.014, (7.0 / 16.0 - 0.5) * 0.014,  (13.0 / 16.0 - 0.5) * 0.014, (5.0 / 16.0 - 0.5) * 0.014,
];

#[inline(always)]
fn fast_floor(x: f32) -> i32 {
    let i = x as i32;
    i - ((x < i as f32) as i32)
}

#[inline(always)]
fn fast_sin_01(x: f32) -> f32 {
    // Fast periodic sine in 0..1 (replaces libm `sinf` for puddle streaks & pine fronds!)
    let t = x * std::f32::consts::FRAC_1_PI * 0.5;
    let f = t - (fast_floor(t) as f32);
    // f in [0, 1) -> map to [-1, 1] triangle then cubic parabola approximation of sin(2*pi*f)
    let p = f * 4.0;
    let s = if p < 2.0 { p - 1.0 } else { 3.0 - p }; // [-1, 1]
    // Bhaskara/parabolic sine: 1.5*s - 0.5*s^3 is smooth C1 and peaks at +-1
    let tri = 1.0 - s.abs();
    let v = if f < 0.5 { tri * (2.0 - tri) } else { -(tri * (2.0 - tri)) };
    v * 0.5 + 0.5
}

#[inline(always)]
fn hash2f(ix: i32, iy: i32, seed: u32) -> f32 {
    let mut h = (ix as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((iy as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 * (1.0 / 65535.0)
}

#[inline(always)]
fn vnoise(x: f32, y: f32, seed: u32) -> f32 {
    let ix = fast_floor(x);
    let iy = fast_floor(y);
    let fx = x - (ix as f32);
    let fy = y - (iy as f32);
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash2f(ix, iy, seed);
    let b = hash2f(ix + 1, iy, seed);
    let c = hash2f(ix, iy + 1, seed);
    let d = hash2f(ix + 1, iy + 1, seed);
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

#[inline(always)]
fn fbm2(x: f32, y: f32, seed: u32) -> f32 {
    vnoise(x, y, seed) * 0.65 + vnoise(x * 2.13 + 7.1, y * 2.13 - 3.7, seed + 29) * 0.35
}

#[inline(always)]
fn lerp_rgb(a: (f32, f32, f32), b: (f32, f32, f32), t: f32) -> (f32, f32, f32) {
    let tc = t.clamp(0.0, 1.0);
    (a.0 + (b.0 - a.0) * tc, a.1 + (b.1 - a.1) * tc, a.2 + (b.2 - a.2) * tc)
}

#[inline(always)]
fn sample_grid_bilinear(grid: &[f32], wx: f32, wy: f32) -> f32 {
    let gx = (wx * (1.0 / 16.0) - 0.5).clamp(0.0, (MAP_W - 1) as f32 - 0.001);
    let gy = (wy * (1.0 / 16.0) - 0.5).clamp(0.0, (MAP_H - 1) as f32 - 0.001);
    let x0 = gx as usize;
    let y0 = gy as usize;
    let x1 = (x0 + 1).min(MAP_W - 1);
    let y1 = (y0 + 1).min(MAP_H - 1);
    let fx = gx - (x0 as f32);
    let fy = gy - (y0 as f32);
    let r0 = y0 * MAP_W;
    let r1 = y1 * MAP_W;
    let g00 = grid[r0 + x0];
    let g10 = grid[r0 + x1];
    let g01 = grid[r1 + x0];
    let g11 = grid[r1 + x1];
    let top = g00 + (g10 - g00) * fx;
    let bot = g01 + (g11 - g01) * fx;
    top + (bot - top) * fy
}

fn blur_field(src: &[f32], passes: usize) -> Vec<f32> {
    let mut cur = src.to_vec();
    let mut next = vec![0.0f32; MAP_TILES];
    for _ in 0..passes {
        // Interior fast path (zero clamp branches!)
        for ty in 1..(MAP_H - 1) {
            let yu = (ty - 1) * MAP_W;
            let yc = ty * MAP_W;
            let yd = (ty + 1) * MAP_W;
            // Left border tx = 0
            next[yc] = (cur[yc] * 4.0
                + (cur[yu] + cur[yd] + cur[yc] + cur[yc + 1]) * 2.0
                + (cur[yu] + cur[yu + 1] + cur[yd] + cur[yd + 1]))
                * (1.0 / 16.0);
            for tx in 1..(MAP_W - 1) {
                let sum = cur[yc + tx] * 4.0
                    + (cur[yu + tx] + cur[yd + tx] + cur[yc + tx - 1] + cur[yc + tx + 1]) * 2.0
                    + (cur[yu + tx - 1] + cur[yu + tx + 1] + cur[yd + tx - 1] + cur[yd + tx + 1]);
                next[yc + tx] = sum * (1.0 / 16.0);
            }
            // Right border tx = MAP_W - 1
            let xr = MAP_W - 1;
            let xl = xr - 1;
            next[yc + xr] = (cur[yc + xr] * 4.0
                + (cur[yu + xr] + cur[yd + xr] + cur[yc + xl] + cur[yc + xr]) * 2.0
                + (cur[yu + xl] + cur[yu + xr] + cur[yd + xl] + cur[yd + xr]))
                * (1.0 / 16.0);
        }
        // Top & bottom border rows
        for &ty in &[0usize, MAP_H - 1] {
            let yu = ty.saturating_sub(1) * MAP_W;
            let yc = ty * MAP_W;
            let yd = (ty + 1).min(MAP_H - 1) * MAP_W;
            for tx in 0..MAP_W {
                let xl = tx.saturating_sub(1);
                let xr = (tx + 1).min(MAP_W - 1);
                let sum = cur[yc + tx] * 4.0
                    + (cur[yu + tx] + cur[yd + tx] + cur[yc + xl] + cur[yc + xr]) * 2.0
                    + (cur[yu + xl] + cur[yu + xr] + cur[yd + xl] + cur[yd + xr]);
                next[yc + tx] = sum * (1.0 / 16.0);
            }
        }
        std::mem::swap(&mut cur, &mut next);
    }
    cur
}

const SEG_DIRT: u8 = 1;
const SEG_BRIDGE: u8 = 2;
const SEG_FORD: u8 = 4;

#[derive(Clone, Copy)]
struct RoadSeg {
    x0: f32,
    y0: f32,
    dx: f32,
    dy: f32,
    inv_len2: f32,
    len: f32,
    s0: f32,
    half_w: f32,
    flags: u8,
}

#[derive(Clone, Copy)]
struct PrecompFeature {
    fx0: f32,
    fy0: f32,
    fw_px: f32,
    fh_px: f32,
    kind: FeatureKind,
    along_x: bool,
}

// Per-tile bitflags (`tile_flags[ty * MAP_W + tx]`) for O(1) fast-path pruning:
const TFLAG_ELEV: u8 = 1 << 0;        // Any tile in 3x3 neighborhood has non-zero elev_smooth
const TFLAG_SHADOW: u8 = 1 << 1;      // Any tile in shadow sample footprint has shadow_smooth > 0.12
const TFLAG_PURE_MEADOW: u8 = 1 << 2; // 3x3 all TERRAIN_OPEN, flat elev, zero water/ford/forest/urban/shadow/road/feature!

// Per-bilinear-quad bitflags (`quad_flags[y0 * MAP_W + x0]`):
const QFLAG_ANY4: u8 = 1 << 0;   // Any of [water, ford, forest, urban] > 0 in this 2x2 quad

const ZONE_BOUNDARY: i8 = -2;

/// Render the ENTIRE battlefield at 2x HI-RES SUPERSAMPLED resolution (`2*iso_w x 2*iso_h` = 4x pixels!)
/// using the pre-baked 256x256 seamless `GroundTextureBank`, then box-filter downsample into `buf_lo`
/// (`iso_w x iso_h`) for crisp zero-shimmer zoomed-out overview!
#[allow(clippy::too_many_arguments)]
pub fn render_continuous_iso_terrain(
    buf_hi: &mut [u32],
    buf_lo: &mut [u32],
    zone_mask_half: &mut [i8],
    iso_w: usize,
    iso_h: usize,
    iso_ox: i32,
    iso_oy: i32,
    map_id: i32,
    tiles: &[u8; MAP_TILES],
    elevs: &[u8; MAP_TILES],
    _tile_zone: &[i8; MAP_TILES],
    road_splines: &[RoadSpline],
    tex: &GroundTextureBank,
) {
    let hi_w = iso_w * 2;
    let hi_h = iso_h * 2;
    let mask_w = iso_w / 2;
    let mask_h = iso_h / 2;
    let has_mask = zone_mask_half.len() == mask_w * mask_h;
    if has_mask {
        zone_mask_half.fill(-1);
    }

    // 1. Precompute smooth continuous DEM elevation, river water, rocky ford, woodland, urban & AO fields
    let mut raw_elev = vec![0.0f32; MAP_TILES];
    let mut raw_water = vec![0.0f32; MAP_TILES];
    let mut raw_ford = vec![0.0f32; MAP_TILES];
    let mut raw_forest = vec![0.0f32; MAP_TILES];
    let mut raw_urban = vec![0.0f32; MAP_TILES];
    let mut raw_shadow = vec![0.0f32; MAP_TILES];

    for ty in 0..MAP_H {
        let row = ty * MAP_W;
        for tx in 0..MAP_W {
            let i = row + tx;
            if elevs[i] == 0 {
                raw_elev[i] = -6.0;
            }
            let t = tiles[i];
            if t == TERRAIN_WATER {
                raw_water[i] = 1.0;
            } else if t == TERRAIN_FORD {
                raw_water[i] = 1.0;
                raw_ford[i] = 1.0;
            } else if t == TERRAIN_ROAD {
                let mut w_n = false;
                let mut w_s = false;
                let mut w_w = false;
                let mut w_e = false;
                for d in 1..=5usize {
                    if ty >= d && matches!(tiles[(ty - d) * MAP_W + tx], TERRAIN_WATER | TERRAIN_FORD) { w_n = true; }
                    if ty + d < MAP_H && matches!(tiles[(ty + d) * MAP_W + tx], TERRAIN_WATER | TERRAIN_FORD) { w_s = true; }
                    if tx >= d && matches!(tiles[row + (tx - d)], TERRAIN_WATER | TERRAIN_FORD) { w_w = true; }
                    if tx + d < MAP_W && matches!(tiles[row + (tx + d)], TERRAIN_WATER | TERRAIN_FORD) { w_e = true; }
                }
                if (w_n && w_s) || (w_w && w_e) {
                    raw_water[i] = 1.0;
                }
            }
            if t == TERRAIN_DENSE_COVER {
                raw_forest[i] = 1.0;
                raw_shadow[i] = 0.72;
            } else if t == TERRAIN_LIGHT_COVER {
                raw_forest[i] = 0.50;
            }
            if matches!(t, TERRAIN_PLAZA | TERRAIN_BUILDING) {
                raw_urban[i] = 1.0;
            } else if matches!(t, TERRAIN_INDUSTRIAL | TERRAIN_TARMAC) {
                raw_urban[i] = 0.65;
            }
            if matches!(t, TERRAIN_BUILDING | TERRAIN_WALL) {
                raw_shadow[i] = 1.0;
            }
        }
    }

    // Parallelize the field blurs across threads on native (sequential on wasm32)
    #[cfg(not(target_arch = "wasm32"))]
    let (elev_smooth, water_smooth, ford_smooth, forest_smooth, urban_smooth, shadow_smooth) =
        std::thread::scope(|s| {
            let h_el = s.spawn(|| blur_field(&raw_elev, 2));
            let h_wa = s.spawn(|| blur_field(&raw_water, 1));
            let h_fo = s.spawn(|| blur_field(&raw_ford, 1));
            let h_fr = s.spawn(|| blur_field(&raw_forest, 1));
            let h_ur = s.spawn(|| blur_field(&raw_urban, 1));
            let h_sh = s.spawn(|| blur_field(&raw_shadow, 1));
            (
                h_el.join().unwrap(),
                h_wa.join().unwrap(),
                h_fo.join().unwrap(),
                h_fr.join().unwrap(),
                h_ur.join().unwrap(),
                h_sh.join().unwrap(),
            )
        });
    #[cfg(target_arch = "wasm32")]
    let (elev_smooth, water_smooth, ford_smooth, forest_smooth, urban_smooth, shadow_smooth) = (
        blur_field(&raw_elev, 2),
        blur_field(&raw_water, 1),
        blur_field(&raw_ford, 1),
        blur_field(&raw_forest, 1),
        blur_field(&raw_urban, 1),
        blur_field(&raw_shadow, 1),
    );
    let zone_sectors = &MAPS[(map_id as usize) % NUM_MAPS].sectors;

    // Pack `[water, ford, forest, urban]` into a single cache-friendly AoS `[f32; 4]` array!
    // One bilinear coordinate computation + 4-wide SIMD lerp replaces 4 separate grid lookups!
    let mut fields4: Vec<[f32; 4]> = Vec::with_capacity(MAP_TILES);
    for i in 0..MAP_TILES {
        fields4.push([water_smooth[i], ford_smooth[i], forest_smooth[i], urban_smooth[i]]);
    }

    // Precompute per-tile fast-path flags (`TFLAG_ELEV`, `TFLAG_SHADOW`) and per-quad flags (`QFLAG_ANY4`, `zone_quad`)
    let mut tile_flags = vec![0u8; MAP_TILES];
    let mut quad_flags = vec![0u8; MAP_TILES];
    let mut zone_quad = vec![ZONE_BOUNDARY; MAP_TILES];
    for ty in 0..MAP_H {
        let y_m1 = ty.saturating_sub(1);
        let y_p1 = (ty + 1).min(MAP_H - 1);
        for tx in 0..MAP_W {
            let x_m1 = tx.saturating_sub(1);
            let x_p1 = (tx + 1).min(MAP_W - 1);
            let idx = ty * MAP_W + tx;

            // TFLAG_ELEV: any tile in 3x3 neighborhood has non-zero elev_smooth
            let mut tf = 0u8;
            'el_chk: for ny in y_m1..=y_p1 {
                let r = ny * MAP_W;
                for nx in x_m1..=x_p1 {
                    if elev_smooth[r + nx] != 0.0 {
                        tf |= TFLAG_ELEV;
                        break 'el_chk;
                    }
                }
            }
            // TFLAG_SHADOW: shadow sample is at (wx - 11, wy - 7), touching {tx-2..=tx} x {ty-1..=ty+1}
            let sx0 = tx.saturating_sub(2);
            'sh_chk: for ny in y_m1..=y_p1 {
                let r = ny * MAP_W;
                for nx in sx0..=tx {
                    if shadow_smooth[r + nx] > 0.12 {
                        tf |= TFLAG_SHADOW;
                        break 'sh_chk;
                    }
                }
            }
            tile_flags[idx] = tf;

            // Quad (x0=tx, y0=ty) corners: (tx,ty), (x_p1,ty), (tx,y_p1), (x_p1,y_p1)
            let i00 = idx;
            let i10 = ty * MAP_W + x_p1;
            let i01 = y_p1 * MAP_W + tx;
            let i11 = y_p1 * MAP_W + x_p1;
            let f00 = fields4[i00];
            let f10 = fields4[i10];
            let f01 = fields4[i01];
            let f11 = fields4[i11];
            if (f00[0] + f10[0] + f01[0] + f11[0]
                + f00[1] + f10[1] + f01[1] + f11[1]
                + f00[2] + f10[2] + f01[2] + f11[2]
                + f00[3] + f10[3] + f01[3] + f11[3])
                > 0.0
            {
                quad_flags[idx] = QFLAG_ANY4;
            }

            // Crisp flat-edged 4-5 sided polygon fast-path: classify tile exterior (-1), interior (k), or edge (-2)
            let wx0 = (tx * TILE_PX as usize) as f32;
            let wy0 = (ty * TILE_PX as usize) as f32;
            let wx1 = wx0 + (TILE_PX as f32);
            let wy1 = wy0 + (TILE_PX as f32);
            let mut pos_mask = 0u8;
            let mut all_pos_z: i8 = -1;
            for (zk, sec) in zone_sectors.iter().enumerate() {
                let c0 = point_in_poly_world(wx0, wy0, sec.poly);
                let c1 = point_in_poly_world(wx1, wy0, sec.poly);
                let c2 = point_in_poly_world(wx0, wy1, sec.poly);
                let c3 = point_in_poly_world(wx1, wy1, sec.poly);
                if c0 || c1 || c2 || c3 {
                    pos_mask |= 1u8 << zk;
                    if c0 && c1 && c2 && c3 {
                        all_pos_z = zk as i8;
                    }
                }
            }
            zone_quad[idx] = if pos_mask == 0 {
                -1
            } else if pos_mask.count_ones() == 1 && all_pos_z >= 0 {
                all_pos_z
            } else {
                ZONE_BOUNDARY
            };
        }
    }
    // Guarantee exact analytic sub-pixel clipping around every polygon corner vertex
    for sec in zone_sectors.iter() {
        for &(vx, vy) in sec.poly {
            for dy in -1..=1i32 {
                let ny = (vy as i32 + dy).clamp(0, MAP_H as i32 - 1) as usize;
                for dx in -1..=1i32 {
                    let nx = (vx as i32 + dx).clamp(0, MAP_W as i32 - 1) as usize;
                    zone_quad[ny * MAP_W + nx] = ZONE_BOUNDARY;
                }
            }
        }
    }

    // 1b. Precompute O(1) per-tile UrbanFeature lookup table (replaces looping `features_ref` per pixel!)
    let features_raw: &[UrbanFeature] = map_urban_features(map_id);
    let precomp_feats: Vec<PrecompFeature> = features_raw
        .iter()
        .map(|f| PrecompFeature {
            fx0: (f.x0 * TILE_PX) as f32,
            fy0: (f.y0 * TILE_PX) as f32,
            fw_px: (f.w * TILE_PX) as f32,
            fh_px: (f.h * TILE_PX) as f32,
            kind: f.kind,
            along_x: f.along_x,
        })
        .collect();
    let mut tile_feat = vec![255u8; MAP_TILES];
    for (fi, feat) in features_raw.iter().enumerate().rev() {
        let tx0 = feat.x0.clamp(0, MAP_W as i32) as usize;
        let ty0 = feat.y0.clamp(0, MAP_H as i32) as usize;
        let tx1 = (feat.x0 + feat.w).clamp(0, MAP_W as i32) as usize;
        let ty1 = (feat.y0 + feat.h).clamp(0, MAP_H as i32) as usize;
        for ty in ty0..ty1 {
            let row = ty * MAP_W;
            for tx in tx0..tx1 {
                tile_feat[row + tx] = fi as u8;
            }
        }
    }

    // 1c. Precompute O(1) per-tile oriented FarmParcel lookup table (matches `maps.rs` hedgerows 1:1!)
    let farm_parcels: Vec<FarmParcel> = map_farm_parcels(map_id);
    let mut tile_farm = vec![u16::MAX; MAP_TILES];
    for (pi, p) in farm_parcels.iter().enumerate() {
        let ext_x = p.hw * p.cos_a.abs() + p.hh * p.sin_a.abs() + 18.0;
        let ext_y = p.hw * p.sin_a.abs() + p.hh * p.cos_a.abs() + 18.0;
        let tx0 = (((p.cx - ext_x) * (1.0 / 16.0)).floor() as i32).clamp(0, MAP_W as i32 - 1) as usize;
        let tx1 = (((p.cx + ext_x) * (1.0 / 16.0)).ceil() as i32).clamp(0, MAP_W as i32 - 1) as usize;
        let ty0 = (((p.cy - ext_y) * (1.0 / 16.0)).floor() as i32).clamp(0, MAP_H as i32 - 1) as usize;
        let ty1 = (((p.cy + ext_y) * (1.0 / 16.0)).ceil() as i32).clamp(0, MAP_H as i32 - 1) as usize;
        let pad_u = p.hw + 14.0;
        let pad_v = p.hh + 14.0;
        for ty in ty0..=ty1 {
            let py = (ty * 16 + 8) as f32;
            let dy = py - p.cy;
            let row = ty * MAP_W;
            for tx in tx0..=tx1 {
                let px = (tx * 16 + 8) as f32;
                let dx = px - p.cx;
                let lu = dx * p.cos_a + dy * p.sin_a;
                let lv = -dx * p.sin_a + dy * p.cos_a;
                if lu.abs() <= pad_u && lv.abs() <= pad_v {
                    let cur = tile_farm[row + tx];
                    if cur == u16::MAX || (p.is_crop && !farm_parcels[cur as usize].is_crop) {
                        tile_farm[row + tx] = pi as u16;
                    }
                }
            }
        }
    }

    // 2. Build 16px (1-tile) flat CSR spatial acceleration grid for curved spline road & ford-track segments!
    //    Shrinks candidates per road pixel by ~5-8x and eliminates empty-cell overhead!
    let mut segs: Vec<RoadSeg> = Vec::with_capacity(1536);
    let mut cell_counts = vec![0u32; MAP_TILES];
    let mut seg_bboxes: Vec<(usize, usize, usize, usize)> = Vec::with_capacity(1536);
    for sp in road_splines {
        let mut s_acc = 0.0f32;
        let mut flags = 0u8;
        if sp.is_dirt { flags |= SEG_DIRT; }
        if sp.is_bridge_capable { flags |= SEG_BRIDGE; }
        if sp.is_ford_capable { flags |= SEG_FORD; }
        let pad = sp.half_w_px + if sp.is_bridge_capable { 14.0 } else { 10.0 };
        for win in sp.pts.windows(2) {
            let (x0, y0) = win[0];
            let (x1, y1) = win[1];
            let dx = x1 - x0;
            let dy = y1 - y0;
            let len2 = dx * dx + dy * dy;
            if len2 < 1e-4 { continue; }
            let len = len2.sqrt();
            segs.push(RoadSeg {
                x0, y0, dx, dy,
                inv_len2: 1.0 / len2,
                len,
                s0: s_acc,
                half_w: sp.half_w_px,
                flags,
            });
            s_acc += len;

            let min_tx = (fast_floor((x0.min(x1) - pad) * (1.0 / 16.0))).clamp(0, MAP_W as i32 - 1) as usize;
            let max_tx = (fast_floor((x0.max(x1) + pad) * (1.0 / 16.0))).clamp(0, MAP_W as i32 - 1) as usize;
            let min_ty = (fast_floor((y0.min(y1) - pad) * (1.0 / 16.0))).clamp(0, MAP_H as i32 - 1) as usize;
            let max_ty = (fast_floor((y0.max(y1) + pad) * (1.0 / 16.0))).clamp(0, MAP_H as i32 - 1) as usize;
            seg_bboxes.push((min_tx, max_tx, min_ty, max_ty));
            for ty in min_ty..=max_ty {
                let row = ty * MAP_W;
                for tx in min_tx..=max_tx {
                    cell_counts[row + tx] += 1;
                }
            }
        }
    }
    let mut road_off = vec![0u32; MAP_TILES + 1];
    let mut total_refs = 0u32;
    for i in 0..MAP_TILES {
        road_off[i] = total_refs;
        total_refs += cell_counts[i];
    }
    road_off[MAP_TILES] = total_refs;
    let mut road_data = vec![0u16; total_refs as usize];
    let mut write_cur = road_off[..MAP_TILES].to_vec();
    for (seg_idx, &(min_tx, max_tx, min_ty, max_ty)) in seg_bboxes.iter().enumerate() {
        let si = seg_idx as u16;
        for ty in min_ty..=max_ty {
            let row = ty * MAP_W;
            for tx in min_tx..=max_tx {
                let c = row + tx;
                let dst = write_cur[c] as usize;
                road_data[dst] = si;
                write_cur[c] = (dst + 1) as u32;
            }
        }
    }

    // 2b. Tag `TFLAG_PURE_MEADOW` tiles (flat 3x3 open meadow with zero water/forest/urban/road/feature/shadow)
    //     so ~35-45% of all 59M pixels run a tight 12-line bit-exact shader skipping every unused subsystem!
    for ty in 0..MAP_H {
        let y_m1 = ty.saturating_sub(1);
        let y_p1 = (ty + 1).min(MAP_H - 1);
        for tx in 0..MAP_W {
            let idx = ty * MAP_W + tx;
            if tile_flags[idx] != 0 || tile_feat[idx] != 255 || tile_farm[idx] != u16::MAX || road_off[idx] != road_off[idx + 1] {
                continue;
            }
            let x_m1 = tx.saturating_sub(1);
            let x_p1 = (tx + 1).min(MAP_W - 1);
            // All 4 bilinear quads touching tile (tx, ty) must have QFLAG_ANY4 == 0
            if (quad_flags[y_m1 * MAP_W + x_m1]
                | quad_flags[y_m1 * MAP_W + tx]
                | quad_flags[ty * MAP_W + x_m1]
                | quad_flags[idx])
                != 0
            {
                continue;
            }
            // All 9 surrounding tiles must be TERRAIN_OPEN so domain warp stays strictly TERRAIN_OPEN
            let mut all_open = true;
            'open_chk: for ny in y_m1..=y_p1 {
                let r = ny * MAP_W;
                for nx in x_m1..=x_p1 {
                    if tiles[r + nx] != TERRAIN_OPEN {
                        all_open = false;
                        break 'open_chk;
                    }
                }
            }
            if all_open {
                tile_flags[idx] |= TFLAG_PURE_MEADOW;
            }
        }
    }

    // 3. Dynamically load-balanced multi-threaded 2x HI-RES scanline landscape shader
    //    (or direct 1x `buf_lo` shader on wasm32 when `buf_hi` is omitted to save ~200 MB RAM!).
    #[cfg(not(target_arch = "wasm32"))]
    let n_threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);
    let use_hi = buf_hi.len() == hi_w * hi_h;
    let out_w = if use_hi { hi_w } else { iso_w };
    let out_h = if use_hi { hi_h } else { iso_h };
    let scale_f = if use_hi { 2.0f32 } else { 1.0f32 };
    let inv_scale = if use_hi { 0.5f32 } else { 1.0f32 };
    let step_w = 0.5 * inv_scale;
    let mask_shift: usize = if use_hi { 2 } else { 1 };
    let mask_bit: usize = (1usize << mask_shift) - 1;
    let chunk_rows_cfg: usize = if use_hi { 64 } else { 32 };
    let chunk_mask_rows: usize = chunk_rows_cfg >> mask_shift;

    let ox_f = iso_ox as f32;
    let oy_f = iso_oy as f32;
    let world_wf = WORLD_W_PX as f32;
    let world_hf = WORLD_H_PX as f32;

    let elev_ref = &elev_smooth;
    let water_ref = &water_smooth;
    let fields4_ref = &fields4;
    let tflags_ref = &tile_flags;
    let qflags_ref = &quad_flags;
    let zquad_ref = &zone_quad;
    let zone_sectors_ref = zone_sectors;
    let tfeat_ref = &tile_feat;
    let feats_ref = &precomp_feats;
    let tfarm_ref = &tile_farm;
    let farms_ref = &farm_parcels;
    let shadow_ref = &shadow_smooth;
    let segs_ref = &segs;
    let roff_ref = &road_off;
    let rdata_ref = &road_data;

    // Precompute Map 2 diagonal runway & cross-taxiway unit frames ONCE outside the pixel loop!
    let is_airfield_map = (map_id as usize) % NUM_MAPS == 2;
    let (r_x0, r_y0, r_ux, r_uy, r_nx, r_ny, r_len, r_hw) = {
        let (ax, ay, bx, by, hwt) = MAP2_RUNWAY_MAIN;
        let x0 = ax * (TILE_PX as f32);
        let y0 = ay * (TILE_PX as f32);
        let dx = (bx - ax) * (TILE_PX as f32);
        let dy = (by - ay) * (TILE_PX as f32);
        let len = dx.hypot(dy).max(1.0);
        let ux = dx / len;
        let uy = dy / len;
        (x0, y0, ux, uy, -uy, ux, len, hwt * (TILE_PX as f32))
    };
    let (cx_x0, cx_y0, cx_ux, cx_uy, cx_nx, cx_ny, cx_len, cx_hw) = {
        let (ax, ay, bx, by, hwt) = MAP2_RUNWAY_CROSS;
        let x0 = ax * (TILE_PX as f32);
        let y0 = ay * (TILE_PX as f32);
        let dx = (bx - ax) * (TILE_PX as f32);
        let dy = (by - ay) * (TILE_PX as f32);
        let len = dx.hypot(dy).max(1.0);
        let ux = dx / len;
        let uy = dy / len;
        (x0, y0, ux, uy, -uy, ux, len, hwt * (TILE_PX as f32))
    };

    let target_buf: &mut [u32] = if use_hi { buf_hi } else { buf_lo };
    let mut work_items: Vec<(usize, &mut [u32], Option<&mut [i8]>)> = Vec::with_capacity((out_h + chunk_rows_cfg - 1) / chunk_rows_cfg);
    let mut mask_iter = zone_mask_half.chunks_mut(chunk_mask_rows * mask_w);
    for (ci, chunk) in target_buf.chunks_mut(chunk_rows_cfg * out_w).enumerate() {
        let y_start = ci * chunk_rows_cfg;
        let m_chunk = if has_mask { mask_iter.next() } else { None };
        work_items.push((y_start, chunk, m_chunk));
    }

    let process_chunk = |y_start: usize, chunk: &mut [u32], mut m_chunk: Option<&mut [i8]>| {
                    let chunk_rows = (chunk.len() / out_w).min(out_h - y_start);

                    for local_y in 0..chunk_rows {
                        let py_hi = y_start + local_y;
                        let row = local_y * out_w;
                        let iy_f = (py_hi as f32) * inv_scale;
                        let dy_base = iy_f - oy_f;
                        let void_base = if (py_hi & 31) == 0 { 0x080c14 } else { 0x05080d };

                        // Tight exact horizontal bounding interval of the isometric world diamond!
                        // `elev_smooth` is strictly in [-6.0, 0.0], so `s = dy_base + ez` in [dy_base-8 .. dy_base+2].
                        let s_lo = dy_base - 8.0;
                        let s_hi = dy_base + 2.0;
                        if s_hi < -2.0 || s_lo > (world_wf + world_hf) * 0.5 + 2.0 {
                            chunk[row..(row + out_w)].fill(void_base);
                            continue;
                        }
                        let dx0_min = (-2.0 * s_hi).max(2.0 * (s_lo - world_hf)) - 10.0;
                        let dx0_max = (2.0 * (world_wf - s_lo)).min(2.0 * s_hi) + 10.0;
                        let px_min = (fast_floor((ox_f + dx0_min) * scale_f)).clamp(0, out_w as i32) as usize;
                        let px_max = (fast_floor((ox_f + dx0_max) * scale_f) + 1).clamp(0, out_w as i32) as usize;

                        if px_min > 0 {
                            chunk[row..(row + px_min)].fill(void_base);
                        }
                        if px_max < out_w {
                            chunk[(row + px_max)..(row + out_w)].fill(void_base);
                        }
                        let write_mask_row = (py_hi & mask_bit) == 0 && m_chunk.is_some();
                        let mask_row_off = if write_mask_row { (local_y >> mask_shift) * mask_w } else { 0 };
                        let bayer_row = (py_hi & 3) * 4;
                        let row_out = &mut chunk[row..(row + out_w)];

                        // Linear scanline stepping: as `px_hi` += 1, `dx0` += inv_scale -> `wx0` += step_w, `wy0` -= step_w!
                        let dx0_start = (px_min as f32) * inv_scale - ox_f;
                        let mut wx0 = dy_base + dx0_start * 0.5;
                        let mut wy0 = dy_base - dx0_start * 0.5;

                        for px_hi in px_min..px_max {
                            let mut wx = wx0;
                            let mut wy = wy0;
                            wx0 += step_w;
                            wy0 -= step_w;

                            // Quick rejection outside world + max 6px sunken river border
                            if wx < 0.0 || wy < 0.0 || wx >= world_wf + 7.0 || wy >= world_hf + 7.0 {
                                row_out[px_hi] = void_base;
                                continue;
                            }

                            // ---- Fast-Path DEM Intersection & Hill-Shading ----
                            // 85-90% of tiles have completely flat 0.0 elevation in their 3x3 neighborhood:
                            // skip ALL 7 bilinear DEM reads + `sqrt` with 100% mathematical exactness!
                            let mut ez = 0.0f32;
                            let mut slope = 0.0f32;
                            let mut hill_shade = 1.0f32;

                            let mut raw_idx_fast = 0usize;
                            let mut tflag_fast = TFLAG_ELEV;
                            if wx < world_wf && wy < world_hf {
                                let tx0 = (wx as usize) >> 4;
                                let ty0 = (wy as usize) >> 4;
                                raw_idx_fast = ty0 * MAP_W + tx0;
                                tflag_fast = tflags_ref[raw_idx_fast];
                            }

                            // ULTRA-FAST BIT-EXACT PATH: Pure flat open meadow tile (skips DEM, domain warp,
                            // fields4, urban features, riverbanks, roads & shadows in ONE branch!)
                            if (tflag_fast & TFLAG_PURE_MEADOW) != 0 {
                                if write_mask_row && (px_hi & mask_bit) == 0 {
                                    let mx = px_hi >> mask_shift;
                                    if mx < mask_w {
                                        let zq = zquad_ref[raw_idx_fast];
                                        let best_z = if zq != ZONE_BOUNDARY {
                                            zq
                                        } else {
                                            let mut bz: i8 = -1;
                                            for (zk, sec) in zone_sectors_ref.iter().enumerate() {
                                                if point_in_poly_world(wx, wy, sec.poly) {
                                                    bz = zk as i8;
                                                    break;
                                                }
                                            }
                                            bz
                                        };
                                        if let Some(mc) = m_chunk.as_deref_mut() {
                                            if mask_row_off + mx < mc.len() {
                                                mc[mask_row_off + mx] = best_z;
                                            }
                                        }
                                    }
                                }
                                let u2 = (wx * 2.0) as i32;
                                let v2 = (wy * 2.0) as i32;
                                let macro_a = tex.sample_bump(TEX_MEADOW, u2 >> 3, v2 >> 3);
                                let macro_b = tex.sample_bump(TEX_FOREST_DUFF, (u2 >> 4) + 37, (v2 >> 4) - 29);
                                let (mr, mg, mb, mbump) = tex.sample(TEX_MEADOW, u2, v2);
                                // Smooth organic meadow tonal drift (ZERO artificial rectangular grid patches!)
                                let tr = 0.88 + macro_a * 0.24 + (macro_b - 0.5) * 0.14;
                                let tg = 0.96 + macro_a * 0.14 - (macro_b - 0.5) * 0.06;
                                let tb = 1.06 - macro_a * 0.22 + (macro_b - 0.5) * 0.12;
                                let scale = (0.84 + macro_a * 0.32) * (0.85 + mbump * 0.30);
                                let bayer = BAYER4_F[bayer_row + (px_hi & 3)];
                                let ri = ((mr * tr * scale + bayer).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                                let gi = ((mg * tg * scale + bayer).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                                let bi = ((mb * tb * scale + bayer).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                                row_out[px_hi] = (ri << 16) | (gi << 8) | bi;
                                continue;
                            }

                            if (tflag_fast & TFLAG_ELEV) != 0 {
                                let dx0_h = (wx - wy) * 0.5;
                                ez = sample_grid_bilinear(elev_ref, wx, wy);
                                if ez != 0.0 {
                                    wx = (dy_base + ez) + dx0_h;
                                    wy = (dy_base + ez) - dx0_h;
                                    let ez2 = sample_grid_bilinear(elev_ref, wx, wy);
                                    if (ez2 - ez).abs() > 1e-4 {
                                        ez = ez2;
                                        wx = (dy_base + ez) + dx0_h;
                                        wy = (dy_base + ez) - dx0_h;
                                        ez = sample_grid_bilinear(elev_ref, wx, wy);
                                        wx = (dy_base + ez) + dx0_h;
                                        wy = (dy_base + ez) - dx0_h;
                                    }
                                }
                                if wx < 0.0 || wx >= world_wf || wy < 0.0 || wy >= world_hf {
                                    row_out[px_hi] = void_base;
                                    continue;
                                }
                                let hx = sample_grid_bilinear(elev_ref, wx + 5.0, wy)
                                    - sample_grid_bilinear(elev_ref, wx - 5.0, wy);
                                let hy = sample_grid_bilinear(elev_ref, wx, wy + 5.0)
                                    - sample_grid_bilinear(elev_ref, wx, wy - 5.0);
                                if hx != 0.0 || hy != 0.0 {
                                    slope = (hx * hx + hy * hy).sqrt();
                                    hill_shade = (1.0 - (hx + hy) * 0.045).clamp(0.76, 1.24);
                                }
                            } else if wx >= world_wf || wy >= world_hf {
                                row_out[px_hi] = void_base;
                                continue;
                            }
                            let _ = raw_idx_fast;

                            // Precompute shared bilinear quad `(qx0, qy0, fx, fy)` ONCE for zone mask + `[water, ford, forest, urban]`!
                            let gx = (wx * (1.0 / 16.0) - 0.5).clamp(0.0, (MAP_W - 1) as f32 - 0.001);
                            let gy = (wy * (1.0 / 16.0) - 0.5).clamp(0.0, (MAP_H - 1) as f32 - 0.001);
                            let qx0 = gx as usize;
                            let qy0 = gy as usize;
                            let qidx = qy0 * MAP_W + qx0;
                            let qfx = gx - (qx0 as f32);
                            let qfy = gy - (qy0 as f32);

                            // Record exact hard-edged 4-5 sided WARNO polygon zone ID at 1/2-iso resolution (O(1) on 97% of pixels!)
                            if write_mask_row && (px_hi & mask_bit) == 0 {
                                let mx = px_hi >> mask_shift;
                                if mx < mask_w {
                                    let z_tx = ((wx as i32) >> 4).clamp(0, MAP_W as i32 - 1) as usize;
                                    let z_ty = ((wy as i32) >> 4).clamp(0, MAP_H as i32 - 1) as usize;
                                    let zq = zquad_ref[z_ty * MAP_W + z_tx];
                                    let best_z = if zq != ZONE_BOUNDARY {
                                        zq
                                    } else {
                                        let mut bz: i8 = -1;
                                        for (zk, sec) in zone_sectors_ref.iter().enumerate() {
                                            if point_in_poly_world(wx, wy, sec.poly) {
                                                bz = zk as i8;
                                                break;
                                            }
                                        }
                                        bz
                                    };
                                    if let Some(mc) = m_chunk.as_deref_mut() {
                                        if mask_row_off + mx < mc.len() {
                                            mc[mask_row_off + mx] = best_z;
                                        }
                                    }
                                }
                            }

                            // Native 2x world-space texel coordinates (0.5 world-px precision!)
                            let u2 = (wx * 2.0) as i32;
                            let v2 = (wy * 2.0) as i32;

                            // Fast L3-cached organic low-frequency variation (1-byte bump lookup -> ZERO wasted RGB unpack!)
                            let macro_a = tex.sample_bump(TEX_MEADOW, u2 >> 3, v2 >> 3);
                            let macro_b = tex.sample_bump(TEX_FOREST_DUFF, (u2 >> 2) + 73, (v2 >> 2) - 41);

                            // Organic domain warp so natural terrain transitions NEVER look square!
                            let wwx = (wx + (macro_a - 0.5) * 16.0).clamp(0.0, world_wf - 1.0);
                            let wwy = (wy + (macro_b - 0.5) * 16.0).clamp(0.0, world_hf - 1.0);
                            let raw_tx = (wx as usize) >> 4;
                            let raw_ty = (wy as usize) >> 4;
                            let raw_idx = raw_ty * MAP_W + raw_tx;
                            let w_tx = (wwx as usize) >> 4;
                            let w_ty = (wwy as usize) >> 4;
                            let raw_t = tiles[raw_idx];
                            let w_t = tiles[w_ty * MAP_W + w_tx];

                            let eff_t = if matches!(raw_t, TERRAIN_TARMAC | TERRAIN_BUILDING | TERRAIN_WALL | TERRAIN_RAMP | TERRAIN_HYDRO_FARM) {
                                raw_t
                            } else if matches!(
                                w_t,
                                TERRAIN_OPEN
                                    | TERRAIN_LIGHT_COVER
                                    | TERRAIN_DENSE_COVER
                                    | TERRAIN_RUIN
                                    | TERRAIN_PLAZA
                                    | TERRAIN_INDUSTRIAL
                            ) {
                                w_t
                            } else {
                                raw_t
                            };

                            // Single 4-wide AoS bilinear lookup for `[water, ford, forest, urban]` (or instant 0.0 on open quads!)
                            let (water_v, ford_v, forest_v, urban_v) = if qflags_ref[qidx] != 0 {
                                let qx1 = (qx0 + 1).min(MAP_W - 1);
                                let qy1 = (qy0 + 1).min(MAP_H - 1);
                                let r0 = qy0 * MAP_W;
                                let r1 = qy1 * MAP_W;
                                let a = fields4_ref[r0 + qx0];
                                let b = fields4_ref[r0 + qx1];
                                let c = fields4_ref[r1 + qx0];
                                let d = fields4_ref[r1 + qx1];
                                let omx = 1.0 - qfx;
                                let omy = 1.0 - qfy;
                                let w00 = omx * omy;
                                let w10 = qfx * omy;
                                let w01 = omx * qfy;
                                let w11 = qfx * qfy;
                                (
                                    a[0] * w00 + b[0] * w10 + c[0] * w01 + d[0] * w11,
                                    a[1] * w00 + b[1] * w10 + c[1] * w01 + d[1] * w11,
                                    a[2] * w00 + b[2] * w10 + c[2] * w01 + d[2] * w11,
                                    a[3] * w00 + b[3] * w10 + c[3] * w01 + d[3] * w11,
                                )
                            } else {
                                (0.0, 0.0, 0.0, 0.0)
                            };

                            // ---- A. Base 2x Hi-Res Material-Mapped Surface Shader ----
                            let mut bump: f32;
                            // Exact sub-pixel check against this pixel's oriented FarmParcel (100% aligned with rotated hedgerows!)
                            let farm_hit: Option<(usize, f32, f32)> = if matches!(raw_t, TERRAIN_HYDRO_FARM | TERRAIN_OPEN) {
                                let fi = tfarm_ref[raw_idx];
                                if fi != u16::MAX {
                                    let p = &farms_ref[fi as usize];
                                    let dx = wx - p.cx;
                                    let dy = wy - p.cy;
                                    let lu = dx * p.cos_a + dy * p.sin_a;
                                    let lv = -dx * p.sin_a + dy * p.cos_a;
                                    if lu.abs() <= p.hw - 7.5 && lv.abs() <= p.hh - 7.5 {
                                        Some((fi as usize, lu, lv))
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            } else {
                                None
                            };

                            let mut rgb: (f32, f32, f32) = if let Some((fi, lu, lv)) = farm_hit {
                                let p = &farms_ref[fi];
                                let edge_u = (p.hw - 7.5) - lu.abs();
                                let edge_v = (p.hh - 7.5) - lv.abs();
                                let edge_d = edge_u.min(edge_v);
                                if p.is_crop {
                                    let perp_furrows = (p.crop_style & 16) != 0;
                                    let (fu, fv) = if perp_furrows { (lv, lu) } else { (lu, lv) };
                                    let (tr, tg, tb, tbump) = tex.sample(TEX_HYDRO_SOIL, (fu * 2.0) as i32, (fv * 2.0) as i32);
                                    bump = tbump;
                                    let mut c = if edge_d < 5.0 {
                                        // Compacted dark-loam farm headland hugging the exact rotated hedgerow edge!
                                        let (dr, dg, db, dbump) = tex.sample(TEX_DIRT_TRACK, u2, v2);
                                        bump = dbump * 0.9;
                                        (dr * 0.72, dg * 0.74, db * 0.66)
                                    } else {
                                        let style = p.crop_style & 7;
                                        let mut base_c = match style {
                                            0 => (tr * 0.80, tg * 1.16, tb * 0.88), // Lush winter wheat
                                            1 => (tr * 1.28, tg * 1.08, tb * 0.64), // Golden ochre barley stubble
                                            2 => (tr * 0.78, tg * 0.74, tb * 0.68), // Dark freshly-plowed peat loam
                                            3 => (tr * 0.70, tg * 1.02, tb * 1.22), // Cool teal-green brassica hydro-rows
                                            4 => (tr * 0.98, tg * 1.10, tb * 0.74), // Olive-sage clover field
                                            _ => (tr * 0.88, tg * 0.86, tb * 0.98), // Dusk bio-crop bed
                                        };
                                        // Subtle hydroponic grow-emitter glint strictly along style 5 furrows
                                        if style == 5 && (fv.rem_euclid(26.0) < 1.8) && (fu.rem_euclid(14.0) < 4.5) && macro_b > 0.42 {
                                            base_c = (0.58, 0.22, 0.48);
                                        }
                                        let m_mod = 0.90 + macro_a * 0.22;
                                        (base_c.0 * m_mod, base_c.1 * m_mod, base_c.2 * m_mod)
                                    };
                                    if forest_v > 0.08 {
                                        let (fr, fg, fb, fbump) = tex.sample(TEX_FOREST_DUFF, u2, v2);
                                        let ft = (forest_v * 0.92).clamp(0.0, 0.92);
                                        c = lerp_rgb(c, (fr, fg, fb), ft);
                                        bump = bump + (fbump - bump) * ft;
                                    }
                                    c
                                } else {
                                    // Enclosed grazing pasture paddock aligned cleanly with its own hedgerows!
                                    let (mr, mg, mb, mbump) = tex.sample(TEX_MEADOW, (lu * 2.0) as i32, (lv * 2.0) as i32);
                                    bump = mbump;
                                    let p_tint = if (p.crop_style & 1) == 0 { (0.94, 1.06, 0.86) } else { (1.06, 1.02, 0.82) };
                                    let m_mod = 0.86 + macro_a * 0.28;
                                    let mut c = (mr * p_tint.0 * m_mod, mg * p_tint.1 * m_mod, mb * p_tint.2 * m_mod);
                                    if edge_d < 4.0 {
                                        c = (c.0 * 0.84, c.1 * 0.86, c.2 * 0.82);
                                    }
                                    if forest_v > 0.08 {
                                        let (fr, fg, fb, fbump) = tex.sample(TEX_FOREST_DUFF, u2, v2);
                                        let ft = (forest_v * 0.90).clamp(0.0, 0.90);
                                        c = lerp_rgb(c, (fr, fg, fb), ft);
                                        bump = bump + (fbump - bump) * ft;
                                    }
                                    c
                                }
                            } else if eff_t == TERRAIN_HYDRO_FARM {
                                // Fallback for standalone/synthetic TERRAIN_HYDRO_FARM tiles (e.g. unit tests)
                                let (tr, tg, tb, tbump) = tex.sample(TEX_HYDRO_SOIL, u2, v2);
                                bump = tbump;
                                (tr * 0.88, tg * 1.12, tb * 0.92)
                            } else if eff_t == TERRAIN_PLAZA || eff_t == TERRAIN_BUILDING {
                                let (pr, pg, pb, pbump) = tex.sample(TEX_PLAZA, u2, v2);
                                bump = pbump;
                                let mut c = (pr, pg, pb);
                                if macro_a > 0.68 && macro_b > 0.46 {
                                    let tint = if ((wx as i32 / 52 + wy as i32 / 52) & 1) == 0 {
                                        (0.11, 0.28, 0.36)
                                    } else {
                                        (0.28, 0.16, 0.26)
                                    };
                                    c = lerp_rgb(c, tint, 0.45);
                                    bump = 0.78;
                                }
                                c
                            } else if eff_t == TERRAIN_INDUSTRIAL {
                                let (ir, ig, ib, ibump) = tex.sample(TEX_INDUSTRIAL, u2, v2);
                                bump = ibump;
                                (ir, ig, ib)
                            } else if eff_t == TERRAIN_TARMAC {
                                let (tr, tg, tb, tbump) = tex.sample(TEX_TARMAC, u2, v2);
                                bump = tbump;
                                let mut c = (tr, tg, tb);
                                // True diagonal NATO runway centerline, edge lines, tire touchdown skids & zebra
                                // piano-key thresholds strictly aligned to Map 2's diagonal runway (NEVER on CarParks!)
                                if is_airfield_map && tfeat_ref[raw_idx] == u8::MAX {
                                    let rx = wx - r_x0;
                                    let ry = wy - r_y0;
                                    let along = rx * r_ux + ry * r_uy;
                                    let across = rx * r_nx + ry * r_ny;
                                    let a_abs = across.abs();
                                    let on_main = along >= -18.0 && along <= r_len + 18.0 && a_abs <= r_hw + 6.0;
                                    if on_main {
                                        // Rubber touchdown skid streaks near both thresholds
                                        let in_td = ((along > 78.0 && along < 225.0)
                                            || (along > r_len - 225.0 && along < r_len - 78.0))
                                            && a_abs < 36.0;
                                        if in_td {
                                            let sk = 1.0 - ((1.0 - a_abs / 36.0) * (0.28 + macro_b * 0.22));
                                            c = (c.0 * sk, c.1 * sk, c.2 * sk);
                                        }
                                        // Solid white runway side edge stripes
                                        let edge_line = (a_abs - (r_hw - 16.0)).abs() < 2.2
                                            && along > 14.0
                                            && along < r_len - 14.0;
                                        // Dashed runway centerline
                                        let center_dash = a_abs < 2.6
                                            && along > 66.0
                                            && along < r_len - 66.0
                                            && (((along as i32) / 36) & 1) == 0;
                                        // Zebra piano-key threshold bars at both ends of the runway
                                        let in_thresh = ((along > 20.0 && along < 58.0)
                                            || (along > r_len - 58.0 && along < r_len - 20.0))
                                            && a_abs < (r_hw - 22.0)
                                            && ((((across + 400.0) as i32) / 11) & 1) == 0;
                                        // Aiming-point touchdown blocks
                                        let in_aim = ((along > 110.0 && along < 152.0)
                                            || (along > r_len - 152.0 && along < r_len - 110.0))
                                            && a_abs > 38.0
                                            && a_abs < 58.0;
                                        if center_dash || edge_line || in_thresh || in_aim {
                                            let wear = 0.78 + macro_a * 0.22;
                                            c = lerp_rgb(c, (0.64 * wear, 0.68 * wear, 0.72 * wear), 0.78);
                                            bump = 0.65;
                                        }
                                    } else {
                                        // Cross-taxiway warm amber taxi centerline & side guidance lines
                                        let crx = wx - cx_x0;
                                        let cry = wy - cx_y0;
                                        let c_along = crx * cx_ux + cry * cx_uy;
                                        let c_across = (crx * cx_nx + cry * cx_ny).abs();
                                        if c_along > 12.0 && c_along < cx_len - 12.0 && c_across <= cx_hw {
                                            if c_across < 2.0 {
                                                c = lerp_rgb(c, (0.78, 0.54, 0.16), 0.78);
                                                bump = 0.65;
                                            } else if (c_across - (cx_hw - 12.0)).abs() < 1.6 {
                                                c = lerp_rgb(c, (0.56, 0.44, 0.18), 0.55);
                                                bump = 0.62;
                                            }
                                        }
                                    }
                                }
                                c
                            } else if eff_t == TERRAIN_RAMP {
                                let (dr, dg, db, dbump) = tex.sample(TEX_DIRT_TRACK, u2, v2);
                                let (tr, tg, tb) = tex.sample_rgb(TEX_TARMAC, u2, v2);
                                bump = dbump;
                                lerp_rgb((dr, dg, db), (tr, tg, tb), 0.45)
                            } else if eff_t == TERRAIN_RUIN {
                                let (rr, rg, rb, rbump) = tex.sample(TEX_RUBBLE, u2, v2);
                                bump = rbump;
                                (rr, rg, rb)
                            } else {
                                let (mr, mg, mb, mbump) = tex.sample(TEX_MEADOW, u2, v2);
                                bump = mbump;
                                // Smooth organic continuous meadow variation (ZERO misaligned tilted grid rectangles!)
                                let tr = 0.88 + macro_a * 0.24 + (macro_b - 0.5) * 0.14;
                                let tg = 0.96 + macro_a * 0.14 - (macro_b - 0.5) * 0.06;
                                let tb = 1.06 - macro_a * 0.22 + (macro_b - 0.5) * 0.12;
                                let mut c = (mr * tr, mg * tg, mb * tb);
                                if ez < -5.0 {
                                    let lo_t = ((-5.0 - ez) * 0.065).clamp(0.0, 0.55);
                                    c = lerp_rgb(c, (c.0 * 0.72, c.1 * 0.80, c.2 * 0.94), lo_t);
                                } else if ez > 8.0 {
                                    let hi_t = ((ez - 8.0) * 0.032).clamp(0.0, 0.65);
                                    c = lerp_rgb(c, (c.0 * 1.36, c.1 * 1.24, c.2 * 0.96), hi_t);
                                }
                                let m_mod = 0.84 + macro_a * 0.32;
                                c = (c.0 * m_mod, c.1 * m_mod, c.2 * m_mod);

                                if slope > 1.75 {
                                    let rock_t = ((slope - 1.75) * 0.32).clamp(0.0, 0.92);
                                    let (sr, sg, sb, sbump) = tex.sample(TEX_ROCK_SCREE, u2, v2);
                                    c = lerp_rgb(c, (sr * 1.15, sg * 1.14, sb * 1.16), rock_t);
                                    bump = bump + (sbump - bump) * rock_t;
                                }
                                if forest_v > 0.08 {
                                    let (fr, fg, fb, fbump) = tex.sample(TEX_FOREST_DUFF, u2, v2);
                                    let ft = (forest_v * 0.90).clamp(0.0, 0.90);
                                    c = lerp_rgb(c, (fr, fg, fb), ft);
                                    bump = bump + (fbump - bump) * ft;
                                }
                                c
                            };

                            // ---- A2. O(1) Bespoke Urban Fighting-Area Markings (Car Parks, Main Squares, Junk Yards!) ----
                            let mut in_protected_feature = false;
                            let fidx = tfeat_ref[raw_idx];
                            if fidx != 255 && eff_t != TERRAIN_WATER && eff_t != TERRAIN_BUILDING && eff_t != TERRAIN_WALL {
                                let feat = &feats_ref[fidx as usize];
                                in_protected_feature = matches!(
                                    feat.kind,
                                    FeatureKind::MainSquare | FeatureKind::CarPark | FeatureKind::PocketPark
                                );
                                let lx = wx - feat.fx0;
                                let ly = wy - feat.fy0;
                                let fw_px = feat.fw_px;
                                let fh_px = feat.fh_px;
                                let on_curb = lx < 3.0 || ly < 3.0 || lx > fw_px - 3.0 || ly > fh_px - 3.0;
                                match feat.kind {
                                    FeatureKind::CarPark => {
                                        let (ar, ag, ab, abump) = tex.sample(TEX_ASPHALT, u2, v2);
                                        let mut cc = (ar * 0.86, ag * 0.88, ab * 0.92);
                                        bump = abump;
                                        let (u_ax, v_ax, u_len, v_len) = if feat.along_x {
                                            (lx, ly, fw_px, fh_px)
                                        } else {
                                            (ly, lx, fh_px, fw_px)
                                        };
                                        let mid_u = u_len * 0.5;
                                        let mid_v = v_len * 0.5;
                                        // Narrow realistic parking-lot aisle (~23 px, narrower than streets/highways, ZERO road dashes!)
                                        let in_aisle = (v_ax - mid_v).abs() < 11.5;
                                        // Centered 19px driveway entry gate through curb & stall apron so access driveways enter cleanly!
                                        let in_gate = (u_ax - mid_u).abs() < 9.5;
                                        let on_curb_edge = u_ax < 3.0
                                            || u_ax > u_len - 3.0
                                            || (!in_gate && (v_ax < 3.0 || v_ax > v_len - 3.0));
                                        if on_curb_edge {
                                            cc = (0.34, 0.39, 0.46);
                                        } else if in_aisle || in_gate {
                                            // Subtle worn tire-track tone inside narrow car-park aisle (NO yellow highway markings!)
                                            let aisle_edge = !in_gate
                                                && ((v_ax - (mid_v - 11.2)).abs() < 1.0
                                                    || (v_ax - (mid_v + 11.2)).abs() < 1.0)
                                                && u_ax > 8.0
                                                && u_ax < u_len - 8.0;
                                            if aisle_edge {
                                                cc = lerp_rgb(cc, (0.58, 0.64, 0.70), 0.52);
                                            } else {
                                                cc = (cc.0 * 0.92, cc.1 * 0.94, cc.2 * 0.96);
                                            }
                                        } else if u_ax > 7.0 && u_ax < u_len - 7.0 {
                                            let stall_rem = (u_ax - 7.0) % 14.0;
                                            let stall_back = (v_ax - (mid_v - 11.5)).abs() < 1.1
                                                || (v_ax - (mid_v + 11.5)).abs() < 1.1
                                                || (v_ax - 5.5).abs() < 1.1
                                                || (v_ax - (v_len - 5.5)).abs() < 1.1;
                                            if stall_rem < 1.15 || stall_back {
                                                cc = lerp_rgb(cc, (0.68, 0.74, 0.80), 0.68);
                                            } else if macro_b > 0.68 && (stall_rem - 7.0).abs() < 3.0 {
                                                // Subtle oil-stain blotch inside empty parking bay
                                                cc = (cc.0 * 0.64, cc.1 * 0.66, cc.2 * 0.70);
                                            }
                                        }
                                        rgb = cc;
                                    }
                                    FeatureKind::MainSquare => {
                                        let (pr, pg, pb, pbump) = tex.sample(TEX_PLAZA, u2, v2);
                                        bump = pbump;
                                        let mut cc = (pr * 1.06, pg * 1.08, pb * 1.12);
                                        let dx_c = lx - fw_px * 0.5;
                                        let dy_c = ly - fh_px * 0.5;
                                        let rad = (dx_c * dx_c + dy_c * dy_c).sqrt();
                                        let on_cross = dx_c.abs() < 9.0 || dy_c.abs() < 9.0;
                                        let on_ring = (rad - 30.0).abs() < 2.2 || (rad - 54.0).abs() < 2.0;
                                        let on_tile_grid = !on_curb && ((lx - (lx as i32 & !15) as f32) < 1.0 || (ly - (ly as i32 & !15) as f32) < 1.0);
                                        if on_curb {
                                            cc = (0.36, 0.42, 0.50);
                                        } else if on_ring {
                                            cc = lerp_rgb(cc, (0.48, 0.55, 0.64), 0.72);
                                        } else if on_cross {
                                            cc = (cc.0 * 0.80, cc.1 * 0.84, cc.2 * 0.90);
                                        } else if on_tile_grid {
                                            cc = (cc.0 * 0.72, cc.1 * 0.74, cc.2 * 0.78);
                                        }
                                        if !on_curb && macro_a > 0.64 && macro_b > 0.48 {
                                            cc = lerp_rgb(cc, (0.12, 0.34, 0.44), 0.48);
                                        }
                                        rgb = cc;
                                    }
                                    FeatureKind::JunkYard => {
                                        let (ir, ig, ib, ibump) = tex.sample(TEX_INDUSTRIAL, u2, v2);
                                        bump = ibump;
                                        let mut cc = (ir * 0.88, ig * 0.84, ib * 0.80);
                                        let (u_ax, v_ax) = if feat.along_x { (lx, ly) } else { (ly, lx) };
                                        let v_other = if feat.along_x { fh_px } else { fw_px } - 22.0;
                                        let crane_rail = ((v_ax - 22.0).abs() < 1.3 || (v_ax - v_other).abs() < 1.3) && u_ax > 8.0;
                                        if crane_rail {
                                            cc = (0.46, 0.34, 0.24);
                                        } else if macro_a > 0.56 {
                                            cc = lerp_rgb(cc, (0.32, 0.16, 0.09), ((macro_a - 0.56) * 1.4).clamp(0.0, 0.55));
                                        }
                                        if on_curb && (((lx + ly) as i32 / 6) & 1) == 0 {
                                            cc = lerp_rgb(cc, (0.68, 0.48, 0.14), 0.60);
                                        }
                                        rgb = cc;
                                    }
                                    FeatureKind::PocketPark => {
                                        if on_curb {
                                            rgb = (0.32, 0.37, 0.44);
                                        } else if (lx - fw_px * 0.5).abs() < 5.5 || (ly - fh_px * 0.5).abs() < 5.5 {
                                            let (dr, dg, db, dbump) = tex.sample(TEX_DIRT_TRACK, u2, v2);
                                            bump = dbump;
                                            rgb = (dr * 1.05, dg * 1.05, db * 1.02);
                                        }
                                    }
                                }
                            }

                            // Apply subtle terrain shading + crisp micro-bump relief!
                            let relief = hill_shade * (0.85 + bump * 0.30);
                            rgb = (rgb.0 * relief, rgb.1 * relief, rgb.2 * relief);

                            // ---- B. True 3D Vertical River Quay Walls, Undercut Earth Banks & Rocky River Fords! ----
                            let mut is_water = false;
                            let mut is_ford_zone = false;
                            let mut w_eff = 0.0f32;
                            if water_v > 0.22 {
                                w_eff = water_v + (macro_b - 0.5) * 0.15;
                                is_water = w_eff > 0.47;
                                is_ford_zone = ford_v > 0.23;

                                if w_eff > 0.30 && !is_water {
                                    let bank_t = ((w_eff - 0.30) * (1.0 / 0.17)).clamp(0.0, 1.0);
                                    let bank_col = if is_ford_zone {
                                        let (dr, dg, db) = tex.sample_rgb(TEX_DIRT_TRACK, u2, v2);
                                        (dr * 1.22, dg * 1.20, db * 1.15)
                                    } else if urban_v > 0.24 {
                                        let (pr, pg, pb) = tex.sample_rgb(TEX_PLAZA, u2, v2);
                                        if bank_t > 0.72 { (pr * 1.85, pg * 1.92, pb * 2.02) }
                                        else if bank_t > 0.58 { (0.04, 0.06, 0.09) }
                                        else { (pr * 1.25, pg * 1.32, pb * 1.38) }
                                    } else {
                                        let (sr, sg, sb) = tex.sample_rgb(TEX_ROCK_SCREE, u2, v2);
                                        (sr * 0.72, sg * 0.80, sb * 0.78)
                                    };
                                    rgb = lerp_rgb(rgb, bank_col, bank_t * 0.94);
                                } else if is_water {
                                    let mut wall_k: i32 = 0;
                                    if !is_ford_zone {
                                        // Quick rejection: if both 9px and 5px NW are still deep water, skip all intermediate probes
                                        let w_bias = (macro_b - 0.5) * 0.15;
                                        if sample_grid_bilinear(water_ref, wx - 9.0, wy - 9.0) + w_bias <= 0.47
                                            || sample_grid_bilinear(water_ref, wx - 5.0, wy - 5.0) + w_bias <= 0.47
                                        {
                                            for k in 1..=9i32 {
                                                let kf = k as f32;
                                                let nw_w = sample_grid_bilinear(water_ref, wx - kf, wy - kf) + w_bias;
                                                if nw_w <= 0.47 {
                                                    wall_k = k;
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                    if wall_k > 0 {
                                        let depth_frac = (wall_k as f32) * (1.0 / 9.0);
                                        if urban_v > 0.22 {
                                            let wx_m_wy = (wx as i32) - (wy as i32);
                                            let stone_seam = (wall_k == 3 || wall_k == 6) || ((wx_m_wy / 9) % 3 == 0 && (wall_k & 1) == 0);
                                            let culvert = wall_k >= 5 && wall_k <= 7 && (wx_m_wy.rem_euclid(44) < 5);
                                            let moss = depth_frac > 0.66 && macro_a > 0.36;
                                            let mut wc = if wall_k == 1 {
                                                (0.32, 0.39, 0.48)
                                            } else if culvert {
                                                (0.03, 0.05, 0.08)
                                            } else {
                                                let shade = 1.0 - depth_frac * 0.52;
                                                (0.20 * shade, 0.25 * shade, 0.31 * shade)
                                            };
                                            if stone_seam && wall_k > 1 { wc = (wc.0 * 0.55, wc.1 * 0.58, wc.2 * 0.62); }
                                            if moss { wc = lerp_rgb(wc, (0.06, 0.18, 0.14), 0.65); }
                                            if wall_k == 9 { wc = lerp_rgb(wc, (0.04, 0.13, 0.18), 0.70); }
                                            rgb = wc;
                                        } else {
                                            let (sr, sg, sb) = tex.sample_rgb(TEX_ROCK_SCREE, u2, v2 + wall_k * 2);
                                            let shade = 0.86 - depth_frac * 0.50;
                                            let mut bc = if wall_k == 1 {
                                                (0.08, 0.16, 0.11)
                                            } else {
                                                (sr * shade * 0.85, sg * shade * 0.78, sb * shade * 0.70)
                                            };
                                            if wall_k == 9 { bc = lerp_rgb(bc, (0.05, 0.18, 0.24), 0.65); }
                                            rgb = bc;
                                        }
                                    } else if is_ford_zone {
                                        let (cr, cg, cb, cbump) = tex.sample(TEX_FORD_COBBLE, u2, v2);
                                        let ford_blend = ((ford_v - 0.22) * 2.5).clamp(0.0, 1.0);
                                        let (wr, wg, wb) = tex.sample_rgb(TEX_RIVER_WATER, u2, v2);
                                        let mut fc = lerp_rgb((wr, wg, wb), (cr, cg, cb), ford_blend);
                                        if ford_v > 0.22 && ford_v < 0.46 && cbump > 0.50 {
                                            fc = lerp_rgb(fc, (0.66, 0.90, 0.96), 0.58);
                                        }
                                        let cob_lit = 0.90 + cbump * 0.28;
                                        rgb = (fc.0 * cob_lit, fc.1 * cob_lit, fc.2 * cob_lit);
                                    } else {
                                        let depth = ((w_eff - 0.47) * 2.5).clamp(0.0, 1.0);
                                        let (wr, wg, wb, wbump) = tex.sample(TEX_RIVER_WATER, u2, v2);
                                        let d_mul = 1.22 - depth * 0.48;
                                        let mut wc = (wr * d_mul, wg * d_mul, wb * d_mul);
                                        let nw_bank_sh = sample_grid_bilinear(water_ref, wx - 13.0, wy - 13.0);
                                        if nw_bank_sh <= 0.47 {
                                            wc = (wc.0 * 0.56, wc.1 * 0.62, wc.2 * 0.70);
                                        }
                                        if depth < 0.14 && wbump > 0.52 {
                                            wc = lerp_rgb(wc, (0.34, 0.64, 0.72), (1.0 - depth * (1.0 / 0.14)) * 0.60);
                                        }
                                        if urban_v > 0.18 && wbump > 0.72 && (px_hi & 1) == 0 {
                                            let nc = match ((wx as i32 / 52) + (wy as i32 / 52)) % 3 {
                                                0 => (0.10, 0.56, 0.68),
                                                1 => (0.58, 0.16, 0.38),
                                                _ => (0.56, 0.34, 0.12),
                                            };
                                            wc = lerp_rgb(wc, nc, 0.54);
                                        }
                                        rgb = wc;
                                    }
                                }
                            }

                            // ---- C. Continuous 2x Hi-Res Curved Highways, 3D Bridges + Piers, Mirror Puddles & Dirt Tracks! ----
                            let r_start = roff_ref[raw_idx] as usize;
                            let r_end = roff_ref[raw_idx + 1] as usize;
                            if !in_protected_feature && r_start < r_end {
                                let mut best_paved_d2 = 1e12f32;
                                let mut second_paved_d2 = 1e12f32;
                                let mut best_paved_si = 0usize;
                                let mut best_paved_t = 0.0f32;
                                let mut best_paved_se = 0.0f32;

                                let mut best_dirt_d2 = 1e12f32;
                                let mut best_dirt_si = 0usize;
                                let mut best_dirt_t = 0.0f32;

                                // ZERO `sqrt()` inside the segment loop!
                                for &si_u16 in &rdata_ref[r_start..r_end] {
                                    let si = si_u16 as usize;
                                    let sg = &segs_ref[si];
                                    let rx = wx - sg.x0;
                                    let ry = wy - sg.y0;
                                    let t = ((rx * sg.dx + ry * sg.dy) * sg.inv_len2).clamp(0.0, 1.0);
                                    let ex = rx - sg.dx * t;
                                    let ey = ry - sg.dy * t;
                                    let d2 = ex * ex + ey * ey;
                                    if (sg.flags & SEG_DIRT) != 0 {
                                        if d2 < best_dirt_d2 {
                                            best_dirt_d2 = d2;
                                            best_dirt_si = si;
                                            best_dirt_t = t;
                                        }
                                    } else if d2 < best_paved_d2 {
                                        second_paved_d2 = best_paved_d2;
                                        best_paved_d2 = d2;
                                        best_paved_si = si;
                                        best_paved_t = t;
                                        best_paved_se = ex + ey;
                                    } else if d2 < second_paved_d2 {
                                        second_paved_d2 = d2;
                                    }
                                }

                                let best_paved_w = if best_paved_d2 < 1e11 { segs_ref[best_paved_si].half_w } else { 14.0 };
                                let best_paved_br = if best_paved_d2 < 1e11 { (segs_ref[best_paved_si].flags & SEG_BRIDGE) != 0 } else { false };

                                // 1. Rural Rutted Gravel/Mud Country Lanes w/ Grassy Center Crown Strip & Ford Stakes!
                                if best_dirt_d2 < 1e11 {
                                    let dsg = &segs_ref[best_dirt_si];
                                    let dirt_lim = dsg.half_w + 4.0;
                                    let paved_clear = best_paved_w + 2.0;
                                    if best_dirt_d2 < dirt_lim * dirt_lim && best_paved_d2 > paved_clear * paved_clear {
                                        let best_dirt_d = best_dirt_d2.sqrt();
                                        let best_dirt_s = dsg.s0 + best_dirt_t * dsg.len;
                                        let best_dirt_w = dsg.half_w;
                                        let best_dirt_ford = (dsg.flags & SEG_FORD) != 0;
                                        if !is_water {
                                            let edge_wob = (macro_a - 0.5) * 2.6;
                                            let dn = (best_dirt_d + edge_wob) / best_dirt_w;
                                            if dn < 1.15 {
                                                let blend = (1.0 - ((dn - 0.70) * (1.0 / 0.45)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                                                let in_rut = (dn - 0.52).abs() < 0.22;
                                                let grass_crown = dn < 0.22 && !best_dirt_ford;
                                                let (dr, dg, db, dbump) = tex.sample(TEX_DIRT_TRACK, u2, v2);
                                                let tc = if grass_crown {
                                                    let (mr, mg, mb) = tex.sample_rgb(TEX_MEADOW, u2, v2);
                                                    lerp_rgb((dr, dg, db), (mr * 1.05, mg * 1.12, mb * 0.95), 0.65)
                                                } else {
                                                    let rut_m = if in_rut { 0.68 } else { 1.08 };
                                                    (dr * rut_m, dg * rut_m, db * rut_m)
                                                };
                                                let lm = hill_shade * (0.86 + dbump * 0.28);
                                                rgb = lerp_rgb(rgb, (tc.0 * lm, tc.1 * lm, tc.2 * lm), blend * 0.92);
                                            }
                                            if best_dirt_ford && w_eff > 0.26 && (best_dirt_d - best_dirt_w - 1.2).abs() < 1.6 && ((best_dirt_s as i32) & 15) < 4 {
                                                rgb = (0.96, 0.76, 0.18);
                                            }
                                        } else if best_dirt_ford && is_ford_zone {
                                            let dn = best_dirt_d / best_dirt_w;
                                            if (dn - 0.52).abs() < 0.15 {
                                                rgb = lerp_rgb(rgb, (0.14, 0.42, 0.48), 0.26);
                                            } else if (best_dirt_d - best_dirt_w - 0.8).abs() < 1.4 && ((best_dirt_s as i32) % 24) < 3 {
                                                rgb = (0.94, 0.72, 0.18);
                                            }
                                        }
                                    }
                                }

                                // 2. Paved 2x Hi-Res Rain-Slicked Curved Asphalt, Mirror Neon Puddles, Crosswalks & 3D Bridges!
                                if best_paved_d2 < 1e11 {
                                    let curb_outer = if is_water && best_paved_br && best_paved_se > 0.0 {
                                        best_paved_w + 13.0
                                    } else {
                                        best_paved_w + 5.2
                                    };
                                    if best_paved_d2 <= curb_outer * curb_outer && (!is_water || best_paved_br) {
                                        let psg = &segs_ref[best_paved_si];
                                        let best_paved_d = best_paved_d2.sqrt();
                                        let best_paved_s = psg.s0 + best_paved_t * psg.len;
                                        let junc_lim = best_paved_w + 5.0;
                                        let is_junction = second_paved_d2 < junc_lim * junc_lim;
                                        if is_water && best_paved_br {
                                            if best_paved_d >= best_paved_w - 0.5 {
                                                let over = best_paved_d - best_paved_w;
                                                if best_paved_se > 0.0 && over >= 2.2 {
                                                    let pier_s = (best_paved_s as i32).rem_euclid(34);
                                                    let in_pier = pier_s < 7;
                                                    if over < 5.6 {
                                                        let rib = (best_paved_s as i32) % 10 < 2;
                                                        rgb = if over < 2.9 {
                                                            (0.08, 0.10, 0.15)
                                                        } else if rib {
                                                            (0.28, 0.34, 0.42)
                                                        } else {
                                                            (0.16, 0.20, 0.27)
                                                        };
                                                    } else if in_pier && over < 11.2 {
                                                        let is_foam = over >= 10.0;
                                                        let pier_lit = if pier_s < 3 { 0.24 } else { 0.13 };
                                                        rgb = if is_foam {
                                                            (0.46, 0.78, 0.86)
                                                        } else {
                                                            (pier_lit, pier_lit * 1.18, pier_lit * 1.38)
                                                        };
                                                    } else {
                                                        rgb = (rgb.0 * 0.42, rgb.1 * 0.46, rgb.2 * 0.54);
                                                    }
                                                } else {
                                                    let post = ((best_paved_s as i32) % 24) < 3;
                                                    rgb = if post && over < 2.2 {
                                                        (0.98, 0.68, 0.18)
                                                    } else if over < 0.7 {
                                                        (0.06, 0.08, 0.12)
                                                    } else if over < 2.0 {
                                                        (0.42, 0.50, 0.60)
                                                    } else {
                                                        (0.06, 0.08, 0.12)
                                                    };
                                                }
                                            } else {
                                                // Bridge deck seamlessly matches connected road asphalt, tire ruts & lane markings!
                                                let (ar, ag, ab, abump) = tex.sample(TEX_ASPHALT, u2, v2);
                                                let dn = best_paved_d / best_paved_w;
                                                let tire_rut = (dn - 0.45).abs() < 0.16;
                                                let double_center = best_paved_w >= 15.5 && (best_paved_d - 1.1).abs() < 0.55;
                                                let center_dash = best_paved_w < 15.5 && best_paved_d < 1.15 && (((best_paved_s as i32) / 14) & 1) == 0;
                                                let shoulder_line = best_paved_w >= 13.5 && (best_paved_w - best_paved_d - 2.0).abs() < 0.75;
                                                let joint = ((best_paved_s as i32).rem_euclid(36)) == 0;

                                                let bm = 0.85 + abump * 0.30;
                                                let mut ac = (ar * 0.88 * bm, ag * 0.90 * bm, ab * 0.94 * bm);
                                                if tire_rut {
                                                    ac = (ac.0 * 0.76, ac.1 * 0.78, ac.2 * 0.85);
                                                }
                                                if joint {
                                                    ac = (ac.0 * 0.58, ac.1 * 0.60, ac.2 * 0.65);
                                                } else if double_center || center_dash {
                                                    ac = lerp_rgb(ac, (0.90, 0.58, 0.18), 0.92);
                                                } else if shoulder_line {
                                                    ac = lerp_rgb(ac, (0.56, 0.64, 0.72), 0.74);
                                                }
                                                rgb = ac;
                                            }
                                        } else if best_paved_d < best_paved_w {
                                            let (ar, ag, ab, abump) = tex.sample(TEX_ASPHALT, u2, v2);
                                            let dn = best_paved_d / best_paved_w;
                                            let tire_rut = (dn - 0.45).abs() < 0.16;
                                            let double_center = !is_junction && best_paved_w >= 15.5 && (best_paved_d - 1.1).abs() < 0.55;
                                            let center_dash = !is_junction && best_paved_w < 15.5 && best_paved_d < 1.15 && (((best_paved_s as i32) / 14) & 1) == 0;
                                            let shoulder_line = !is_junction && best_paved_w >= 13.5 && (best_paved_w - best_paved_d - 2.0).abs() < 0.75;
                                            let crosswalk = is_junction
                                                && urban_v > 0.20
                                                && (second_paved_d2.sqrt() - best_paved_w - 2.6).abs() < 2.8
                                                && (((best_paved_d as i32) / 3) & 1) == 0;
                                            let manhole = urban_v > 0.25 && best_paved_d < 2.6 && ((best_paved_s as i32).rem_euclid(76) < 4);

                                            let puddle_val = macro_a * 0.65 + macro_b * 0.35;
                                            let in_puddle = puddle_val > 0.61;
                                            let puddle_rim = puddle_val > 0.585 && !in_puddle;

                                            let bm = 0.85 + abump * 0.30;
                                            let mut ac = (ar * 0.86 * bm, ag * 0.88 * bm, ab * 0.92 * bm);
                                            if tire_rut {
                                                ac = (ac.0 * 0.74, ac.1 * 0.76, ac.2 * 0.84);
                                            }
                                            if puddle_rim {
                                                ac = (ac.0 * 0.62, ac.1 * 0.66, ac.2 * 0.74);
                                            } else if in_puddle {
                                                let streak = fast_sin_01(px_hi as f32 * 0.14 + macro_b * 4.0);
                                                let refl = if urban_v > 0.22 {
                                                    match ((wx as i32 / 46) + (wy as i32 / 46)) % 3 {
                                                        0 => (0.10, 0.58, 0.72),
                                                        1 => (0.64, 0.16, 0.42),
                                                        _ => (0.68, 0.40, 0.12),
                                                    }
                                                } else {
                                                    (0.14, 0.23, 0.34)
                                                };
                                                ac = lerp_rgb((0.03, 0.045, 0.07), refl, (0.38 + streak * 0.44).clamp(0.0, 0.84));
                                            }
                                            if manhole {
                                                ac = if ((px_hi + py_hi) & 1) == 0 { (0.24, 0.29, 0.36) } else { (0.10, 0.13, 0.17) };
                                            } else if crosswalk {
                                                ac = lerp_rgb(ac, (0.76, 0.82, 0.88), 0.86);
                                            } else if double_center || center_dash {
                                                ac = lerp_rgb(ac, (0.90, 0.58, 0.18), 0.92);
                                            } else if shoulder_line {
                                                ac = lerp_rgb(ac, (0.56, 0.64, 0.72), 0.74);
                                            }
                                            let hs = 0.76 + 0.24 * hill_shade;
                                            rgb = (ac.0 * hs, ac.1 * hs, ac.2 * hs);
                                        } else {
                                            let t_edge = ((best_paved_d - best_paved_w) * (1.0 / 5.2)).clamp(0.0, 1.0);
                                            let verge = if urban_v > 0.24 {
                                                let (pr, pg, pb) = tex.sample_rgb(TEX_PLAZA, u2, v2);
                                                if t_edge < 0.15 {
                                                    (0.035, 0.048, 0.072)
                                                } else if t_edge < 0.38 {
                                                    (pr * 1.95, pg * 2.00, pb * 2.08)
                                                } else {
                                                    (pr * 1.18, pg * 1.20, pb * 1.24)
                                                }
                                            } else {
                                                let (dr, dg, db) = tex.sample_rgb(TEX_DIRT_TRACK, u2, v2);
                                                (dr * 0.96, dg * 0.98, db * 0.94)
                                            };
                                            let blend = (1.0 - t_edge * t_edge).clamp(0.0, 1.0);
                                            rgb = lerp_rgb(
                                                rgb,
                                                (verge.0 * hill_shade, verge.1 * hill_shade, verge.2 * hill_shade),
                                                blend * 0.94,
                                            );
                                        }
                                    }
                                }
                            }

                            // ---- D. Soft Ground AO Shadow Cast SE of Buildings & Tall Woods (O(1) skip when no nearby shadow!) ----
                            if (tflags_ref[raw_idx] & TFLAG_SHADOW) != 0 {
                                let sh_val = sample_grid_bilinear(shadow_ref, wx - 11.0, wy - 7.0);
                                if sh_val > 0.12 {
                                    let s_mul = 1.0 - (sh_val * 0.38).min(0.42);
                                    rgb = (rgb.0 * s_mul, rgb.1 * s_mul, rgb.2 * s_mul);
                                }
                            }

                            // ---- E. Subtle 4x4 Bayer Ordered Dithering (ZERO `roundf` calls!) ----
                            let bayer = BAYER4_F[bayer_row + (px_hi & 3)];
                            let ri = ((rgb.0 + bayer).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                            let gi = ((rgb.1 + bayer).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                            let bi = ((rgb.2 + bayer).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                            row_out[px_hi] = (ri << 16) | (gi << 8) | bi;
                        }
                    }
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        let work_q = Mutex::new(work_items.into_iter());
        let proc_ref = &process_chunk;
        std::thread::scope(|scope| {
            for _ in 0..n_threads {
                let q_ref = &work_q;
                scope.spawn(move || {
                    loop {
                        let next_item = {
                            let mut guard = q_ref.lock().unwrap();
                            guard.next()
                        };
                        let Some((y_start, chunk, m_chunk)) = next_item else {
                            break;
                        };
                        proc_ref(y_start, chunk, m_chunk);
                    }
                });
            }
        });
    }
    #[cfg(target_arch = "wasm32")]
    {
        for (y_start, chunk, m_chunk) in work_items {
            process_chunk(y_start, chunk, m_chunk);
        }
    }

    if use_hi {
        // 3b. Stamp 1,000+ crisp 2x HI-RES Lived-In Environmental Micro-Props directly onto `buf_hi`
        crate::render::doodads::stamp_world_doodads(
            buf_hi, hi_w, hi_h, iso_ox, iso_oy, tiles, elevs, &elev_smooth, &urban_smooth, road_splines, features_raw,
        );

        // 4. Parallel SWAR 2x2 Box-Filtered Anti-Aliased 1x Mipmap Downsample (`buf_hi` -> `buf_lo`)!
        #[cfg(not(target_arch = "wasm32"))]
        {
            let lo_rows_per = (iso_h + n_threads - 1) / n_threads;
            let hi_ref: &[u32] = &*buf_hi;
            std::thread::scope(|scope| {
                for (strip_i, lo_chunk) in buf_lo.chunks_mut(lo_rows_per * iso_w).enumerate() {
                    let y0 = strip_i * lo_rows_per;
                    let y1 = (y0 + lo_rows_per).min(iso_h);
                    scope.spawn(move || {
                        for ly in y0..y1 {
                            let dst_row = &mut lo_chunk[(ly - y0) * iso_w..(ly - y0 + 1) * iso_w];
                            let src_r0 = &hi_ref[(ly * 2) * hi_w..(ly * 2 + 1) * hi_w];
                            let src_r1 = &hi_ref[(ly * 2 + 1) * hi_w..(ly * 2 + 2) * hi_w];
                            for ((dst, p01), p23) in dst_row
                                .iter_mut()
                                .zip(src_r0.chunks_exact(2))
                                .zip(src_r1.chunks_exact(2))
                            {
                                let p0 = p01[0];
                                let p1 = p01[1];
                                let p2 = p23[0];
                                let p3 = p23[1];
                                let rb = ((p0 & 0x00ff_00ff) + (p1 & 0x00ff_00ff) + (p2 & 0x00ff_00ff) + (p3 & 0x00ff_00ff)) >> 2;
                                let g = ((p0 & 0x0000_ff00) + (p1 & 0x0000_ff00) + (p2 & 0x0000_ff00) + (p3 & 0x0000_ff00)) >> 2;
                                *dst = (rb & 0x00ff_00ff) | (g & 0x0000_ff00);
                            }
                        }
                    });
                }
            });
        }
    }
}

/// Ultra-fast (< 0.03 ms!) localized dirty-tile rubble patch for collapsed buildings!
#[allow(clippy::too_many_arguments)]
pub fn patch_rubble_tile_2x(
    buf_hi: &mut [u32],
    buf_lo: &mut [u32],
    iso_w: usize,
    iso_h: usize,
    iso_ox: i32,
    iso_oy: i32,
    tx: usize,
    ty: usize,
    elev: u8,
    tex: &GroundTextureBank,
) {
    let hi_w = iso_w * 2;
    let hi_h = iso_h * 2;
    let use_hi = buf_hi.len() == hi_w * hi_h;
    let ez = if elev == 0 { -6.0f32 } else { 0.0f32 };
    let cx_w = (tx as f32) * 16.0 + 8.0;
    let cy_w = (ty as f32) * 16.0 + 8.0;
    let ix_c = (cx_w - cy_w) + (iso_ox as f32);
    let iy_c = (cx_w + cy_w) * 0.5 + (iso_oy as f32) - ez;

    let ox_f = iso_ox as f32;
    let oy_f = iso_oy as f32;

    if !use_hi {
        let pad_x = 24i32;
        let pad_y = 14i32;
        let lx0 = (ix_c as i32 - pad_x).clamp(0, iso_w as i32 - 1) as usize;
        let lx1 = (ix_c as i32 + pad_x).clamp(0, iso_w as i32 - 1) as usize;
        let ly0 = (iy_c as i32 - pad_y).clamp(0, iso_h as i32 - 1) as usize;
        let ly1 = (iy_c as i32 + pad_y).clamp(0, iso_h as i32 - 1) as usize;
        let dx0_start = (lx0 as f32) - ox_f;
        for py in ly0..=ly1 {
            let dy_base = (py as f32) - oy_f + ez;
            let row = &mut buf_lo[py * iso_w..(py + 1) * iso_w];
            let mut wx = dy_base + dx0_start * 0.5;
            let mut wy = dy_base - dx0_start * 0.5;
            for px in lx0..=lx1 {
                let edge_d = (wx - cx_w).abs().max((wy - cy_w).abs());
                if edge_d <= 11.5 {
                    let (rr, rg, rb, rbump) = tex.sample(TEX_RUBBLE, (wx * 2.0) as i32, (wy * 2.0) as i32);
                    let lit = 0.85 + rbump * 0.30;
                    let sr = ((rr * lit).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                    let sg = ((rg * lit).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                    let sb = ((rb * lit).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                    if edge_d <= 8.2 {
                        row[px] = (sr << 16) | (sg << 8) | sb;
                    } else {
                        let a256 = (((11.5 - edge_d) * (1.0 / 3.3)).clamp(0.0, 1.0) * 256.0 + 0.5) as u32;
                        let inv256 = 256 - a256;
                        let dst = row[px];
                        let out_rb = (((dst & 0x00ff_00ff) * inv256 + ((sr << 16) | sb) * a256) >> 8) & 0x00ff_00ff;
                        let out_g = (((dst & 0x0000_ff00) * inv256 + (sg << 8) * a256) >> 8) & 0x0000_ff00;
                        row[px] = out_rb | out_g;
                    }
                }
                wx += 0.5;
                wy -= 0.5;
            }
        }
        return;
    }

    let pad_x = 46i32;
    let pad_y = 26i32;
    let hx0 = ((ix_c * 2.0) as i32 - pad_x).clamp(0, hi_w as i32 - 1) as usize;
    let hx1 = ((ix_c * 2.0) as i32 + pad_x).clamp(0, hi_w as i32 - 1) as usize;
    let hy0 = ((iy_c * 2.0) as i32 - pad_y).clamp(0, hi_h as i32 - 1) as usize;
    let hy1 = ((iy_c * 2.0) as i32 + pad_y).clamp(0, hi_h as i32 - 1) as usize;

    let dx0_start = (hx0 as f32) * 0.5 - ox_f;
    for py_hi in hy0..=hy1 {
        let dy_base = (py_hi as f32) * 0.5 - oy_f + ez;
        let row = &mut buf_hi[py_hi * hi_w..(py_hi + 1) * hi_w];
        let mut wx = dy_base + dx0_start * 0.5;
        let mut wy = dy_base - dx0_start * 0.5;
        for px_hi in hx0..=hx1 {
            let ldx = (wx - cx_w).abs();
            let ldy = (wy - cy_w).abs();
            let edge_d = ldx.max(ldy);
            if edge_d <= 11.5 {
                let u2 = (wx * 2.0) as i32;
                let v2 = (wy * 2.0) as i32;
                let (rr, rg, rb, rbump) = tex.sample(TEX_RUBBLE, u2, v2);
                let lit = 0.85 + rbump * 0.30;
                let col_r = (rr * lit).clamp(0.0, 1.0);
                let col_g = (rg * lit).clamp(0.0, 1.0);
                let col_b = (rb * lit).clamp(0.0, 1.0);
                if edge_d <= 8.2 {
                    let ri = (col_r * 255.0 + 0.5) as u32;
                    let gi = (col_g * 255.0 + 0.5) as u32;
                    let bi = (col_b * 255.0 + 0.5) as u32;
                    row[px_hi] = (ri << 16) | (gi << 8) | bi;
                } else {
                    let alpha = ((11.5 - edge_d) * (1.0 / 3.3)).clamp(0.0, 1.0);
                    let a256 = (alpha * 256.0 + 0.5) as u32;
                    let inv256 = 256 - a256;
                    let dst = row[px_hi];
                    let sr = (col_r * 255.0 + 0.5) as u32;
                    let sg = (col_g * 255.0 + 0.5) as u32;
                    let sb = (col_b * 255.0 + 0.5) as u32;
                    let src_rb = (sr << 16) | sb;
                    let src_g = sg << 8;
                    let dst_rb = dst & 0x00ff_00ff;
                    let dst_g = dst & 0x0000_ff00;
                    let out_rb = ((dst_rb * inv256 + src_rb * a256) >> 8) & 0x00ff_00ff;
                    let out_g = ((dst_g * inv256 + src_g * a256) >> 8) & 0x0000_ff00;
                    row[px_hi] = out_rb | out_g;
                }
            }
            wx += 0.25;
            wy -= 0.25;
        }
    }

    // Update ONLY the tiny affected dirty rectangle in the 1x SWAR box-filtered mipmap!
    let lx0 = hx0 / 2;
    let lx1 = (hx1 / 2).min(iso_w - 1);
    let ly0 = hy0 / 2;
    let ly1 = (hy1 / 2).min(iso_h - 1);
    for ly in ly0..=ly1 {
        let src_r0 = (ly * 2) * hi_w;
        let src_r1 = src_r0 + hi_w;
        let dst_row = ly * iso_w;
        for lx in lx0..=lx1 {
            let sx = lx * 2;
            let p0 = buf_hi[src_r0 + sx];
            let p1 = buf_hi[src_r0 + sx + 1];
            let p2 = buf_hi[src_r1 + sx];
            let p3 = buf_hi[src_r1 + sx + 1];
            let rb = ((p0 & 0x00ff_00ff) + (p1 & 0x00ff_00ff) + (p2 & 0x00ff_00ff) + (p3 & 0x00ff_00ff)) >> 2;
            let g = ((p0 & 0x0000_ff00) + (p1 & 0x0000_ff00) + (p2 & 0x0000_ff00) + (p3 & 0x0000_ff00)) >> 2;
            buf_lo[dst_row + lx] = (rb & 0x00ff_00ff) | (g & 0x0000_ff00);
        }
    }
}

// ============================================================================
// 2x HI-RES Unified Multi-Tile Illustrated Blade Runner Architecture Generator
// ============================================================================

#[inline(always)]
fn put_px(buf: &mut [u32], w: usize, h: usize, x: i32, y: i32, col: u32) {
    if x >= 0 && x < w as i32 && y >= 0 && y < h as i32 {
        buf[(y as usize) * w + (x as usize)] = col;
    }
}

#[inline(always)]
fn mul_rgb(c: u32, mul_256: u32) -> u32 {
    let r = ((((c >> 16) & 0xff) * mul_256) >> 8).min(255);
    let g = ((((c >> 8) & 0xff) * mul_256) >> 8).min(255);
    let b = (((c & 0xff) * mul_256) >> 8).min(255);
    (r << 16) | (g << 8) | b
}

#[inline(always)]
fn mix_rgb(a: u32, b: u32, t256: u32) -> u32 {
    let inv = 256 - t256;
    let rb = (((a & 0x00ff_00ff) * inv + (b & 0x00ff_00ff) * t256) >> 8) & 0x00ff_00ff;
    let g = (((a & 0x0000_ff00) * inv + (b & 0x0000_ff00) * t256) >> 8) & 0x0000_ff00;
    rb | g
}

#[allow(clippy::too_many_arguments)]
fn draw_arch_volume(
    buf: &mut [u32],
    w: usize,
    h: usize,
    ax: i32,
    ay: i32,
    u_off: i32,
    v_off: i32,
    z_base: i32,
    hx: i32,
    hy: i32,
    bh_px: i32,
    top_c: u32,
    left_c: u32,
    right_c: u32,
    edge_c: u32,
    rust_c: u32,
    draw_windows: bool,
    neon_c: u32,
    win_warm: u32,
    variant: u8,
    dmg: u8,
) {
    if hx <= 2 || hy <= 2 || bh_px <= 2 { return; }

    // 1. SW Front-Left Wall (`v = v_off + hy`)
    let v_sw = v_off + hy;
    let wall_len_sw = hx * 2;
    let sw_seed = 71 + variant as u32 * 13;
    for u_loc in 0..=wall_len_sw {
        let u = u_off - hx + u_loc;
        let sx = ax + (u - v_sw);
        let sy_ground = ay + ((u + v_sw) >> 1) - z_base;
        let on_corner = u_loc == 0 || u_loc == wall_len_sw;
        let corner_bevel = u_loc == 1 || u_loc == wall_len_sw - 1;
        let is_pilaster = wall_len_sw >= 40 && (u_loc % 24 <= 2);
        let pil_bevel = wall_len_sw >= 40 && (u_loc % 24 == 1);
        let rain_streak = hash2f(u_loc / 2, variant as i32, 31) > 0.78;
        let drain_pipe = draw_windows && wall_len_sw >= 46 && (u_loc == 4 || u_loc == 5 || u_loc == wall_len_sw - 5);
        let u_loc_f = u_loc as f32 * 0.14;
        let wx_in = u_loc % 24;
        let u_bay = u_loc / 24;
        let u_form = u_loc % 12 == 0;

        for z in 0..=bh_px {
            let sy = sy_ground - z;
            let on_bot = z == 0;
            let on_top = z == bh_px;
            let top_cornice = z == bh_px - 1 || z == bh_px - 2;
            let floor_ledge = bh_px >= 28 && z > 5 && z < bh_px - 4 && (z % 20 == 0 || z % 20 == 1);

            // Check window / ground-floor shopfront first so we skip `fbm2` on pixels overwritten by windows!
            let mut c_override: Option<u32> = None;
            if draw_windows && !on_corner && !is_pilaster && !drain_pipe && !floor_ledge && !top_cornice && z >= 10 && z < bh_px - 5 {
                let wz_in = z % 20;
                if wx_in >= 6 && wx_in <= 18 && wz_in >= 5 && wz_in <= 15 {
                    let bay_id = u_bay * 13 + (z / 20) * 7 + (variant as i32) * 5;
                    let is_frame_top = wz_in == 15 || wz_in == 14;
                    let is_frame_left = wx_in == 6 || wx_in == 7;
                    let is_sill = wz_in == 5;
                    let is_mullion = wx_in == 12 || wz_in == 10;
                    c_override = Some(if is_frame_top || is_frame_left {
                        0x070a10
                    } else if is_sill {
                        mul_rgb(left_c, 340)
                    } else if is_mullion {
                        0x161d29
                    } else if variant == BVAR_HYDROPONIC && dmg == 0 {
                        let grad = if wz_in >= 12 { 0x8bf7ff } else if (bay_id & 1) == 0 { 0x22c58a } else { 0x34d399 };
                        if wx_in == 17 { mul_rgb(grad, 195) } else { grad }
                    } else if dmg >= 2 && (bay_id % 3 == 0) {
                        if wz_in <= 9 { 0xf97316 } else { 0x9a3412 }
                    } else if dmg == 0 && (bay_id % 3 != 0) {
                        let room = match bay_id % 5 {
                            0 | 1 | 2 => win_warm,
                            3 => neon_c,
                            _ => mul_rgb(win_warm, 185),
                        };
                        let blinds = (bay_id & 1) == 1 && wz_in >= 12 && (wz_in & 1) == 0;
                        if blinds { mul_rgb(room, 110) }
                        else if wz_in >= 12 { mul_rgb(room, 195) }
                        else if wz_in <= 7 { mul_rgb(room, 285) }
                        else { room }
                    } else {
                        if ((wx_in + wz_in) & 7) == 0 { 0x24344c } else { 0x0d131e }
                    });
                } else if wx_in >= 19 && wx_in <= 22 && wz_in >= 5 && wz_in <= 9 && (u_bay + z / 20) % 3 == 0 && dmg == 0 {
                    c_override = Some(if wz_in == 9 || wx_in == 19 { 0x5c6d80 }
                        else if wz_in == 5 || wx_in == 22 { 0x0a0e16 }
                        else if (wx_in == 20 || wx_in == 21) && (wz_in == 7 || wz_in == 8) { 0x161d28 }
                        else { 0x3b4756 });
                }
            }
            if c_override.is_none() && draw_windows && dmg == 0 && z >= 1 && z <= 9 && u_loc >= 8 && u_loc <= 26 {
                if variant == BVAR_FACTORY || variant == BVAR_HANGAR {
                    c_override = Some(if z == 9 { 0xeab308 }
                        else if z == 8 { 0x0a0d14 }
                        else if (z & 1) == 0 { 0x232b36 } else { 0x131820 });
                } else if variant == BVAR_COMMERCIAL || variant == BVAR_TENEMENT {
                    if z == 9 { c_override = Some(0x090d14); }
                    else if z == 8 || z == 7 {
                        c_override = Some(if ((u_loc / 3) & 1) == 0 { neon_c } else { mul_rgb(neon_c, 150) });
                    } else if z == 6 {
                        c_override = Some(0x111622);
                    } else if u_loc >= 10 && u_loc <= 24 {
                        c_override = Some(if u_loc == 16 || u_loc == 17 { 0x1e2636 } else if z >= 4 { 0xf9bc56 } else { 0x9c551c });
                    }
                }
            }

            let c = if let Some(co) = c_override {
                co
            } else if on_corner || on_bot || on_top {
                edge_c
            } else if drain_pipe && z < bh_px - 3 {
                if z % 12 == 0 { 0x090d14 } else if u_loc == 4 { 0x627488 } else { 0x303b48 }
            } else if top_cornice {
                if z == bh_px - 1 { mul_rgb(left_c, 345) } else { mul_rgb(left_c, 220) }
            } else if floor_ledge {
                if z % 20 == 1 { mul_rgb(left_c, 310) } else { mul_rgb(left_c, 165) }
            } else if is_pilaster {
                if pil_bevel { mul_rgb(left_c, 315) } else { mul_rgb(left_c, 252) }
            } else if corner_bevel {
                if u_loc == 1 { mul_rgb(left_c, 330) } else { mul_rgb(left_c, 190) }
            } else {
                let n_tex = fbm2(u_loc_f, z as f32 * 0.14, sw_seed);
                let mut m: u32 = if z <= 6 { 176 + (z as u32) * 12 } else if z >= bh_px - 5 { 276 } else { 256 };
                let tex_mod = ((n_tex - 0.5) * 44.0) as i32;
                m = ((m as i32) + tex_mod).clamp(140, 320) as u32;
                if (z % 10 == 0) || u_form { m = (m * 222) >> 8; }
                let mut base = mul_rgb(left_c, m);
                if rain_streak && z < bh_px - 5 && n_tex > 0.42 {
                    let st = ((n_tex - 0.42) * 260.0).clamp(40.0, 145.0) as u32;
                    base = mix_rgb(base, rust_c, st);
                }
                base
            };

            put_px(buf, w, h, sx, sy, OPAQUE_FLAG | c);
        }
    }

    // 2. SE Front-Right Wall (`u = u_off + hx`)
    let u_se = u_off + hx;
    let wall_len_se = hy * 2;
    let se_seed = 107 + variant as u32 * 17;
    for v_loc in 0..=wall_len_se {
        let v = v_off - hy + v_loc;
        let sx = ax + (u_se - v);
        let sy_ground = ay + ((u_se + v) >> 1) - z_base;
        let on_corner = v_loc == 0 || v_loc == wall_len_se;
        let is_pilaster = wall_len_se >= 40 && (v_loc % 24 <= 2);
        let pipe_col = wall_len_se >= 40 && (v_loc >= 9 && v_loc <= 11);
        let rain_streak = hash2f(v_loc / 2, variant as i32 + 19, 53) > 0.78;
        let v_loc_f = v_loc as f32 * 0.14;
        let wy_in = v_loc % 24;
        let v_bay = v_loc / 24;
        let v_form = v_loc % 12 == 0;

        for z in 0..=bh_px {
            let sy = sy_ground - z;
            let on_bot = z == 0;
            let on_top = z == bh_px;
            let top_cornice = z == bh_px - 1 || z == bh_px - 2;
            let floor_ledge = bh_px >= 28 && z > 5 && z < bh_px - 4 && (z % 20 == 0 || z % 20 == 1);

            let mut c_override: Option<u32> = None;
            if draw_windows && !on_corner && !is_pilaster && !pipe_col && !floor_ledge && !top_cornice && z >= 10 && z < bh_px - 5 {
                let wz_in = z % 20;
                if wy_in >= 6 && wy_in <= 18 && wz_in >= 5 && wz_in <= 15 {
                    let bay_id = v_bay * 17 + (z / 20) * 11 + (variant as i32) * 3;
                    c_override = Some(if wz_in >= 14 || wy_in <= 7 {
                        0x060910
                    } else if wz_in == 5 {
                        mul_rgb(right_c, 290)
                    } else if wy_in == 12 || wz_in == 10 {
                        0x111722
                    } else if variant == BVAR_HYDROPONIC && dmg == 0 {
                        if wz_in >= 12 { 0x55d8e0 } else { 0x168a5c }
                    } else if dmg == 0 && (bay_id % 4 == 0) {
                        mul_rgb(win_warm, if wz_in <= 8 { 230 } else { 175 })
                    } else if dmg >= 2 && (bay_id % 4 == 0) {
                        0xc2410c
                    } else {
                        if ((wy_in + wz_in) & 7) == 0 { 0x1a2638 } else { 0x0a0f18 }
                    });
                }
            }

            let c = if let Some(co) = c_override {
                co
            } else if on_corner || on_bot || on_top {
                edge_c
            } else if pipe_col && z < bh_px - 3 {
                if z % 10 == 0 { 0x080b12 }
                else if v_loc == 9 { mix_rgb(rust_c, 0x8ea2b8, 90) }
                else if v_loc == 10 { rust_c }
                else { mul_rgb(rust_c, 150) }
            } else if top_cornice {
                if z == bh_px - 1 { mul_rgb(right_c, 295) } else { mul_rgb(right_c, 185) }
            } else if floor_ledge {
                if z % 20 == 1 { mul_rgb(right_c, 285) } else { mul_rgb(right_c, 160) }
            } else if is_pilaster {
                mul_rgb(right_c, 275)
            } else {
                let n_tex = fbm2(v_loc_f, z as f32 * 0.14, se_seed);
                let mut m: u32 = if z <= 6 { 172 + (z as u32) * 12 } else if z >= bh_px - 5 { 270 } else { 256 };
                let tex_mod = ((n_tex - 0.5) * 38.0) as i32;
                m = ((m as i32) + tex_mod).clamp(135, 305) as u32;
                if (z % 10 == 0) || v_form { m = (m * 224) >> 8; }
                let mut base = mul_rgb(right_c, m);
                if rain_streak && z < bh_px - 5 && n_tex > 0.45 {
                    base = mix_rgb(base, rust_c, 95);
                }
                base
            };

            put_px(buf, w, h, sx, sy, OPAQUE_FLAG | c);
        }
    }

    // 3. 2x HI-RES Tar-and-Gravel Parapet Roof Surface (exact inverse scanline fill — ZERO holes!)
    let roof_y_center = ay - z_base - bh_px;
    let min_sx = ax + (u_off - hx) - (v_off + hy) - 2;
    let max_sx = ax + (u_off + hx) - (v_off - hy) + 2;
    let min_sy = roof_y_center + ((u_off - hx + v_off - hy) >> 1) - 2;
    let max_sy = roof_y_center + ((u_off + hx + v_off + hy) >> 1) + 2;
    let roof_seed = 149 + variant as u32 * 7;

    for sy in min_sy..=max_sy {
        let dv = (sy - roof_y_center) * 2;
        for sx in min_sx..=max_sx {
            let du = sx - ax;
            let u = (dv + du) / 2;
            let v = (dv - du) / 2;
            let lu = u - u_off;
            let lv = v - v_off;
            if lu.abs() <= hx && lv.abs() <= hy {
                let on_rim = lu.abs() >= hx - 1 || lv.abs() >= hy - 1;
                let parapet_top = !on_rim && (lu.abs() >= hx - 4 || lv.abs() >= hy - 4);
                let inner_drop = !on_rim && !parapet_top && (lu <= -(hx - 6) || lv <= -(hy - 6));
                let seam = (lu % 22 == 0 || lv % 22 == 0) && !on_rim && !parapet_top;
                let c = if on_rim {
                    edge_c
                } else if parapet_top {
                    if lu < 0 || lv < 0 { mul_rgb(top_c, 345) } else { mul_rgb(top_c, 225) }
                } else if inner_drop {
                    mul_rgb(top_c, 155)
                } else if seam {
                    mul_rgb(top_c, 195)
                } else {
                    let n_r = fbm2(lu as f32 * 0.16, lv as f32 * 0.16, roof_seed);
                    let gravel = (((lu * 37) ^ (lv * 73)) & 15) as u32;
                    let m = (232 + ((n_r * 52.0) as u32) - gravel).clamp(160, 300);
                    let base = mul_rgb(top_c, m);
                    if n_r > 0.72 { mix_rgb(base, rust_c, 55) } else { base }
                };
                put_px(buf, w, h, sx, sy, OPAQUE_FLAG | c);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_hvac_unit(buf: &mut [u32], w: usize, h: usize, ax: i32, ay: i32, u: i32, v: i32, z_base: i32, hx: i32, hy: i32, hh: i32) {
    draw_arch_volume(buf, w, h, ax, ay, u, v, z_base, hx, hy, hh, 0x566475, 0x3e4a58, 0x262e39, 0x070a10, 0x4e3222, false, 0x22e5e5, 0xf7b553, 0, 0);
    let fcx = ax + (u - v);
    let fcy = ay + ((u + v) >> 1) - z_base - hh;
    let rx = (hx.min(hy) - 2).clamp(3, 6);
    let ry = (rx / 2).max(2);
    for dy in -ry..=ry {
        for dx in -rx..=rx {
            let norm = (dx * dx) * (ry * ry) + (dy * dy) * (rx * rx);
            if norm <= rx * rx * ry * ry {
                let blade = dx == 0 || dy == 0;
                put_px(buf, w, h, fcx + dx, fcy + dy, OPAQUE_FLAG | if blade { 0x475569 } else { 0x0b0f17 });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_arch_cyl(
    buf: &mut [u32],
    w: usize,
    h: usize,
    ax: i32,
    ay: i32,
    u: i32,
    v: i32,
    z_base: i32,
    rad: i32,
    height_px: i32,
    top_c: u32,
    hi_c: u32,
    mid_c: u32,
    dark_c: u32,
    edge_c: u32,
    band_c: u32,
) {
    let cx = ax + (u - v);
    let cy = ay + ((u + v) >> 1) - z_base;
    let ry = (rad / 2).max(3);
    // Precompute cylinder horizontal curve offset once instead of per-row!
    let mut y_offs = [0i32; 65];
    let inv_rad = 1.0 / (rad.max(1) as f32);
    for dx in -rad..=rad {
        let curve = ((rad * rad - dx * dx).max(0) as f32).sqrt() * inv_rad;
        y_offs[(dx + rad) as usize] = (curve * (ry as f32) + 0.5) as i32;
    }
    for dy in 0..height_px {
        let py_base = cy - dy;
        let is_band = height_px >= 24 && ((dy >= height_px / 2 - 1 && dy <= height_px / 2 + 2) || dy == height_px - 4);
        let is_seam = (dy % 14) == 0 && dy > 2;
        for dx in -rad..=rad {
            let y_off = y_offs[(dx + rad) as usize];
            let spec = (dx + rad / 2).abs() <= 1 && !is_band;
            let ladder = rad >= 8 && (dx == rad / 2 || dx == rad / 2 + 2 || (dx == rad / 2 + 1 && (dy & 3) == 0));
            let c = if dx == -rad || dx == rad || dy == 0 {
                edge_c
            } else if ladder {
                0x8ea2b8
            } else if is_band {
                if dx < 0 { band_c } else { mul_rgb(band_c, 165) }
            } else if is_seam {
                edge_c
            } else if spec {
                mul_rgb(hi_c, 320)
            } else if dx < -rad / 3 {
                hi_c
            } else if dx < rad / 3 {
                mid_c
            } else {
                dark_c
            };
            put_px(buf, w, h, cx + dx, py_base + y_off, OPAQUE_FLAG | c);
        }
    }
    let top_y = cy - height_px;
    let rx2 = rad * rad;
    let ry2 = ry * ry;
    let lim = rx2 * ry2;
    let rim_lim = (lim * 82) / 100;
    let bev_lim = (lim * 64) / 100;
    for dy in -ry..=ry {
        let dy2_rx2 = dy * dy * rx2;
        for dx in -rad..=rad {
            let val = dx * dx * ry2 + dy2_rx2;
            if val <= lim {
                let c = if val > rim_lim { edge_c } else if val > bev_lim && dx < 0 { hi_c } else { top_c };
                put_px(buf, w, h, cx + dx, top_y + dy, OPAQUE_FLAG | c);
            }
        }
    }
}

/// Build ONE 2x HI-RES cohesive Blade Runner building sprite spanning `(bw x bh)` tiles!
pub fn build_unified_building_prop(variant: u8, stories: u8, dmg_stage: u8, bw: u8, bh: u8) -> IsoProp {
    let bw_i = (bw as i32).clamp(1, 5);
    let bh_i = (bh as i32).clamp(1, 5);
    let hx = bw_i * 16 - 2;
    let hy = bh_i * 16 - 2;

    let raw_h = match stories {
        1 => BLDG_ROOF_Z_PX[1] * 2,
        2 => BLDG_ROOF_Z_PX[2] * 2,
        _ => BLDG_ROOF_Z_PX[3] * 2,
    };
    let bldg_h = match dmg_stage {
        0 => raw_h,
        1 => (raw_h - 8).max(24),
        _ => (raw_h - 20).max(20),
    };

    let span_x = hx + hy + 28;
    let w = (span_x * 2) as usize;
    let top_pad = bldg_h + (hx + hy) / 2 + 56;
    let bot_pad = (hx + hy) / 2 + 20;
    let h = (top_pad + bot_pad) as usize;
    let ax = span_x;
    let ay = top_pad;
    let mut pixels = vec![0u32; w * h];

    let (mut top_c, mut left_c, mut right_c, neon_c, win_warm, rust_c) = match variant {
        BVAR_ARCOLOGY   => (0x2a384c, 0x223042, 0x141d2a, 0x22e5e5, 0xf7b553, 0x4b2e22),
        BVAR_FACTORY    => (0x38322e, 0x2d2724, 0x1b1817, 0xd97324, 0xf7b553, 0x643620),
        BVAR_COMMERCIAL => (0x2d2a40, 0x232035, 0x151423, 0xf43f7e, 0xf7b553, 0x522e28),
        BVAR_HYDROPONIC => (0x203c40, 0x193135, 0x0f1f22, 0x22e5a8, 0x6ee7b7, 0x354538),
        BVAR_RELAY      => (0x333c4a, 0x272f3b, 0x181e27, 0xf7b553, 0x22e5e5, 0x503624),
        BVAR_TENEMENT   => (0x3c3631, 0x302b28, 0x1e1a19, 0xd97324, 0xf9bc56, 0x5f3824),
        BVAR_SILO       => (0x394350, 0x2c3440, 0x1b212a, 0x22e5e5, 0xd97324, 0x603822),
        _               => (0x323c4a, 0x262f3b, 0x181e27, 0xf7b553, 0x22e5e5, 0x543624),
    };
    if dmg_stage == 1 {
        top_c = 0x282d35; left_c = 0x1e222a; right_c = 0x13161c;
    } else if dmg_stage >= 2 {
        top_c = 0x1e2026; left_c = 0x16181e; right_c = 0x0e1015;
    }
    let edge_c = 0x070a10;

    if variant == BVAR_SILO {
        draw_arch_volume(&mut pixels, w, h, ax, ay, 0, 0, 0, hx, hy, 12, 0x2d3540, 0x222933, 0x151a22, edge_c, rust_c, false, neon_c, win_warm, variant, dmg_stage);
        let sh = (bldg_h - 8).max(28);
        let rad = (hy.min(hx) / 2 + 4).clamp(12, 24);
        let off = (hx - rad - 4).max(12);
        draw_arch_cyl(&mut pixels, w, h, ax, ay, -off / 2, -4, 12, rad, sh, top_c, 0x5c6e84, left_c, right_c, edge_c, 0xd98a24);
        draw_arch_cyl(&mut pixels, w, h, ax, ay, off / 2, 4, 12, rad, sh - 4, top_c, 0x5c6e84, left_c, right_c, edge_c, 0xd98a24);
        if dmg_stage == 0 {
            let p0x = ax + (-off / 2 + 4);
            let p0y = ay + ((-off / 2 - 4) >> 1) - 12 - sh + 4;
            let p1x = ax + (off / 2 - 4);
            let p1y = ay + ((off / 2 + 4) >> 1) - 12 - sh + 8;
            let steps = (p1x - p0x).abs().max((p1y - p0y).abs()).max(1);
            for s in 0..=steps {
                let x = p0x + ((p1x - p0x) * s) / steps;
                let y = p0y + ((p1y - p0y) * s) / steps;
                put_px(&mut pixels, w, h, x, y - 3, OPAQUE_FLAG | if (s % 5) == 0 { 0x8ea2b8 } else { 0x475569 });
                put_px(&mut pixels, w, h, x, y - 1, OPAQUE_FLAG | 0x94a3b8);
                put_px(&mut pixels, w, h, x, y,     OPAQUE_FLAG | 0x526173);
                put_px(&mut pixels, w, h, x, y + 1, OPAQUE_FLAG | 0x26303d);
                put_px(&mut pixels, w, h, x, y + 2, OPAQUE_FLAG | edge_c);
            }
            for dy in -1..=1 { for dx in -1..=1 {
                put_px(&mut pixels, w, h, p0x + dx, p0y - 6 + dy, OPAQUE_FLAG | neon_c);
                put_px(&mut pixels, w, h, p1x + dx, p1y - 6 + dy, OPAQUE_FLAG | 0xf97316);
            }}
        }
    } else if variant == BVAR_HYDROPONIC {
        let base_wall = (bldg_h / 2).clamp(18, 44);
        draw_arch_volume(&mut pixels, w, h, ax, ay, 0, 0, 0, hx, hy, base_wall, top_c, left_c, right_c, edge_c, rust_c, true, neon_c, win_warm, variant, dmg_stage);
        if dmg_stage == 0 {
            let arch_h = (bldg_h - base_wall + 10).clamp(20, 44);
            let ahx = (hx - 4).max(10);
            let ahy = (hy - 4).max(10);
            let inv_ahy = 1.0 / (ahy as f32);
            // Precompute arch_z(v) once instead of per (u, v)!
            let mut arch_zs = Vec::with_capacity((2 * ahy + 1) as usize);
            for v in -ahy..=ahy {
                let vn = (v as f32) * inv_ahy;
                arch_zs.push((((1.0 - vn * vn).max(0.0).sqrt() * (arch_h as f32)) + 0.5) as i32);
            }
            for u in -ahx..=ahx {
                let rib = (u + ahx) % 12 == 0 || (u + ahx) % 12 == 1 || u == -ahx || u == ahx;
                for (vi, v) in (-ahy..=ahy).enumerate() {
                    let vn = (v as f32) * inv_ahy;
                    let arch_z = arch_zs[vi];
                    let sx = ax + (u - v);
                    let sy = ay + ((u + v) >> 1) - base_wall - arch_z;
                    let purlin = (v.abs() == ahy / 2) || (v.abs() <= 1);
                    let c = if v.abs() >= ahy - 1 {
                        edge_c
                    } else if rib || purlin {
                        if vn < 0.0 { 0x9cf7ff } else { 0x4caab5 }
                    } else if arch_z > (arch_h * 72) / 100 && vn < 0.2 {
                        0x6cf2cc
                    } else if ((u / 3 + v / 3) & 1) == 0 && (v.abs() < ahy - 4) {
                        0x26c788
                    } else {
                        0x146e52
                    };
                    put_px(&mut pixels, w, h, sx, sy, OPAQUE_FLAG | c);
                    if arch_z > 0 {
                        put_px(&mut pixels, w, h, sx, sy + 1, OPAQUE_FLAG | c);
                    }
                }
            }
        }
    } else {
        draw_arch_volume(&mut pixels, w, h, ax, ay, 0, 0, 0, hx, hy, bldg_h, top_c, left_c, right_c, edge_c, rust_c, true, neon_c, win_warm, variant, dmg_stage);

        if dmg_stage == 0 {
            draw_hvac_unit(&mut pixels, w, h, ax, ay, hx / 2 - 4, -(hy / 3), bldg_h, 7, 6, 7);
            if hx >= 38 {
                draw_hvac_unit(&mut pixels, w, h, ax, ay, -(hx / 2) + 6, hy / 3, bldg_h, 6, 5, 6);
            }

            match variant {
                BVAR_ARCOLOGY | BVAR_COMMERCIAL => {
                    if stories >= 2 {
                        let phx = (hx * 52) / 100;
                        let phy = (hy * 52) / 100;
                        let ph = if stories >= 3 { 24 } else { 14 };
                        draw_arch_volume(&mut pixels, w, h, ax, ay, -6, -6, bldg_h, phx, phy, ph, mul_rgb(top_c, 285), mul_rgb(left_c, 285), mul_rgb(right_c, 285), edge_c, rust_c, false, neon_c, win_warm, variant, dmg_stage);
                        draw_hvac_unit(&mut pixels, w, h, ax, ay, -6, -6, bldg_h + ph, 6, 5, 6);
                        let mx = ax - 4;
                        let my = ay - bldg_h - ph - 6;
                        for k in 1..=28 {
                            put_px(&mut pixels, w, h, mx, my - k, OPAQUE_FLAG | if (k & 3) == 0 { 0xcbd5e1 } else { 0x64748b });
                            if k < 14 { put_px(&mut pixels, w, h, mx + 1, my - k, OPAQUE_FLAG | 0x263242); }
                        }
                        for dy in -1..=1 { for dx in -1..=1 {
                            put_px(&mut pixels, w, h, mx + dx, my - 29 + dy, OPAQUE_FLAG | if dx == 0 && dy == 0 { 0xffffff } else { neon_c });
                        }}
                    }
                    let sign_h = (bldg_h * 56 / 100).clamp(20, 52);
                    let su = 4;
                    let sv = hy + 3;
                    let ssx = ax + (su - sv);
                    let ssy_bot = ay + ((su + sv) >> 1) - 10;
                    for &sy_off in &[6, sign_h - 6] {
                        for k in 0..5 { put_px(&mut pixels, w, h, ssx + 3 + k, ssy_bot - sy_off, OPAQUE_FLAG | 0x475569); }
                    }
                    for dy in 0..sign_h {
                        let py = ssy_bot - dy;
                        let is_border = dy == 0 || dy == sign_h - 1;
                        let glyph_row = (dy % 6) != 0 && (dy % 6) != 5;
                        for dx in -4..=4i32 {
                            let c = if is_border || dx.abs() == 4 {
                                0x070a10
                            } else if dx.abs() == 3 {
                                mul_rgb(neon_c, 190)
                            } else if glyph_row && (((dx + dy * 3 + variant as i32) & 3) != 0) {
                                0xf8fafc
                            } else {
                                neon_c
                            };
                            put_px(&mut pixels, w, h, ssx + dx, py, OPAQUE_FLAG | c);
                        }
                    }
                }
                BVAR_FACTORY => {
                    draw_arch_volume(&mut pixels, w, h, ax, ay, -4, 0, bldg_h, (hx * 62) / 100, (hy * 46) / 100, 12, 0x48403b, 0x36302d, 0x201c1b, edge_c, rust_c, false, neon_c, win_warm, variant, dmg_stage);
                    for su in [-(hx / 2), hx / 3] {
                        draw_arch_cyl(&mut pixels, w, h, ax, ay, su, -(hy / 3), bldg_h + 4, 6, 36, 0x22262e, 0x76889c, 0x4e5a6b, 0x252b35, edge_c, 0xd97324);
                        let tx = ax + (su + hy / 3);
                        let ty = ay + ((su - hy / 3) >> 1) - bldg_h - 41;
                        for dx in -2..=2 { put_px(&mut pixels, w, h, tx + dx, ty, OPAQUE_FLAG | 0xf97316); }
                    }
                }
                BVAR_HANGAR => {
                    let rcy = ay - bldg_h;
                    for dy in -5..=5i32 {
                        for dx in -10..=10i32 {
                            let on_h = (dx.abs() >= 7 && dx.abs() <= 9) || (dy.abs() <= 1 && dx.abs() <= 9);
                            if on_h {
                                put_px(&mut pixels, w, h, ax + dx, rcy + dy / 2, OPAQUE_FLAG | 0xeab308);
                            }
                        }
                    }
                    for &ox in &[-22, 22] {
                        for dy in -1..=1 { for dx in -1..=1 {
                            put_px(&mut pixels, w, h, ax + ox + dx, rcy + dy, OPAQUE_FLAG | 0x22e5e5);
                        }}
                    }
                }
                BVAR_TENEMENT => {
                    draw_arch_cyl(&mut pixels, w, h, ax, ay, -(hx / 2) + 6, -(hy / 2) + 6, bldg_h + 4, 8, 16, 0x73523a, 0x946d50, 0x6b4d37, 0x3f2e20, edge_c, 0x222831);
                    draw_arch_volume(&mut pixels, w, h, ax, ay, hx / 3, 4, bldg_h, 10, 8, 9, 0x4f5c6e, 0x394452, 0x232b36, edge_c, rust_c, false, neon_c, win_warm, variant, dmg_stage);
                    let sign_col = if stories >= 2 { 0x22e5e5 } else { 0xf43f7e };
                    let ssx = ax + (-hx + 4 - hy);
                    let ssy = ay + ((-hx + 4 + hy) >> 1) - 8;
                    for dy in 0..18i32 {
                        put_px(&mut pixels, w, h, ssx - 1, ssy - dy, OPAQUE_FLAG | 0x070a10);
                        put_px(&mut pixels, w, h, ssx,     ssy - dy, OPAQUE_FLAG | sign_col);
                        put_px(&mut pixels, w, h, ssx + 1, ssy - dy, OPAQUE_FLAG | if (dy % 3) != 0 { 0xf0fdff } else { sign_col });
                        put_px(&mut pixels, w, h, ssx + 2, ssy - dy, OPAQUE_FLAG | 0x070a10);
                    }
                }
                BVAR_RELAY => {
                    draw_arch_volume(&mut pixels, w, h, ax, ay, 0, 0, bldg_h, (hx * 48) / 100, (hy * 48) / 100, 12, 0x4b596c, 0x374354, 0x222b38, edge_c, rust_c, false, neon_c, win_warm, variant, dmg_stage);
                    let mx = ax + 8;
                    let my = ay - bldg_h - 12;
                    for k in 1..=28 { put_px(&mut pixels, w, h, mx, my - k, OPAQUE_FLAG | 0x94a3b8); }
                    for dy in -1..=1 { for dx in -1..=1 {
                        put_px(&mut pixels, w, h, mx + dx, my - 29 + dy, OPAQUE_FLAG | 0xf7b553);
                    }}
                    for dy in -8..=8i32 {
                        for dx in -10..=10i32 {
                            let d2 = dx * dx + dy * dy;
                            if d2 <= 68 {
                                let rim = d2 >= 50;
                                let c = if rim { 0x070a10 } else if dx < -2 { 0xb8cce0 } else if dx < 3 { 0x7a90a6 } else { 0x47586b };
                                put_px(&mut pixels, w, h, ax - 12 + dx, my - 10 + dy, OPAQUE_FLAG | c);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if dmg_stage > 0 {
        let rcy = ay - bldg_h;
        let r2 = if dmg_stage >= 2 { 170 } else { 90 };
        for dy in -10..=10i32 {
            for dx in -20..=20i32 {
                let d = dx * dx + dy * dy * 4;
                if d <= r2 {
                    let rebar = ((dx + dy) & 7) == 0 && d > r2 / 3;
                    let c = if dmg_stage >= 2 && d <= 28 { 0xf97316 }
                        else if rebar { 0x52362a }
                        else { 0x0a0d13 };
                    put_px(&mut pixels, w, h, ax + dx, rcy + dy, OPAQUE_FLAG | c);
                }
            }
        }
    }

    IsoProp::new(w, h, ax, ay, pixels)
}

/// Build 8 rich 2x HI-RES (`104x112 px`, blitted @ `zoom * 0.5`) illustrated European WARNO
/// Alpine Pines, Tall Spruces & Rain-Wet Deciduous Oaks/Birches (ZERO bubble/broccoli blobs!).
pub fn build_organic_tree_prop(variant: usize) -> IsoProp {
    let w = 104usize;
    let h = 112usize;
    let cx = 52i32;
    let base_y = 92i32;
    let mut pixels = vec![0u32; w * h];
    let seed = (variant as u32) * 193 + 57;

    let is_conifer = variant < 4;

    if is_conifer {
        let trees: [(i32, i32, i32, f32); 3] = match variant % 4 {
            0 => [(-15, -4, 46, 0.96), (13, -6, 56, 1.12), (-1, 5, 42, 0.92)],
            1 => [(-17, 2, 44, 0.94), (-2, -8, 60, 1.16), (16, 1, 48, 1.00)],
            2 => [(-13, -6, 52, 1.06), (14, -2, 44, 0.92), (2, 6, 50, 1.04)],
            _ => [(-16, -1, 48, 1.00), (4, -9, 58, 1.14), (15, 4, 40, 0.88)],
        };

        for (ti, &(ox, oy, th, sc)) in trees.iter().enumerate() {
            let tx = cx + ox;
            let ty = base_y + oy;

            for dy in -4..=4i32 {
                for dx in -12..=12i32 {
                    if dx * dx * 9 + dy * dy * 81 <= 12 * 12 * 9 {
                        put_px(&mut pixels, w, h, tx + dx + 4, ty + dy + 2, crate::render::iso_baker::SHADOW_FLAG);
                    }
                }
            }

            let trunk_vis = (th / 3).max(12);
            for k in 0..trunk_vis {
                let half_t = if k < 4 { 3 } else { 2 };
                for dx in -half_t..=half_t {
                    let c = if dx == -half_t || dx == half_t { 0x0b0e12 }
                        else if dx < 0 { 0x45382f } else { 0x261e1a };
                    put_px(&mut pixels, w, h, tx + dx, ty - k, OPAQUE_FLAG | c);
                }
            }

            let n_tiers = 6i32;
            let crown_bot = ty - (trunk_vis - 5);
            let crown_top = ty - th;
            for tier in 0..n_tiers {
                let tf = (tier as f32) / ((n_tiers - 1) as f32);
                let tier_y = crown_bot - ((tf * (crown_bot - crown_top) as f32) + 0.5) as i32;
                let tier_w = ((19.5 * (1.0 - tf * 0.72)) * sc).max(5.0);
                let tier_h = ((12.5 * (1.0 - tf * 0.42)) * sc).max(6.0);
                let inv_th145 = 1.0 / (tier_h * 1.45);
                let phase_base = (tier as f32) * 1.9 + (ti as f32) * 2.7;

                // Precompute frond_wave(dx) for this tier once!
                let max_rw = (tier_w * 1.15) as i32 + 1;
                let mut fwave = [0.0f32; 80];
                for dx in -max_rw..=max_rw {
                    fwave[(dx + max_rw) as usize] = (dx as f32 * 0.65 + phase_base).sin();
                }

                for dy in (-(tier_h as i32))..=((tier_h * 0.45) as i32) {
                    let ny = (dy as f32 + tier_h) * inv_th145;
                    let row_w = (tier_w * (0.18 + ny * 0.92)) as i32;
                    let inv_rw = 1.0 / (row_w.max(1) as f32);
                    for dx in -row_w..=row_w {
                        let nx = (dx as f32) * inv_rw;
                        let frond_wave = fwave[(dx + max_rw) as usize];
                        let droop = (nx.abs() * 0.5 + 0.5) * frond_wave * 2.8;
                        let n_val = hash2f(dx + tier * 17, dy + ti as i32 * 31, seed + tier as u32);
                        if (dy as f32) > tier_h * 0.25 + droop + (n_val - 0.5) * 3.0 {
                            continue;
                        }
                        if ny < 0.15 && nx.abs() > 0.45 + n_val * 0.3 {
                            continue;
                        }

                        let lit = (0.58 - nx * 0.38 - ny * 0.32 + tf * 0.28) + (n_val - 0.5) * 0.32;
                        let edge = dx.abs() >= row_w - 1 || (dy as f32) >= tier_h * 0.15 + droop;
                        let col = if edge && lit < 0.62 {
                            0x060d10
                        } else if lit > 0.84 {
                            0x3a6b58
                        } else if lit > 0.66 {
                            0x264d3f
                        } else if lit > 0.46 {
                            0x17332b
                        } else {
                            0x0c1d1c
                        };
                        put_px(&mut pixels, w, h, tx + dx, tier_y + dy, OPAQUE_FLAG | col);
                    }
                }
            }
            for k in 0..5 {
                put_px(&mut pixels, w, h, tx, crown_top - k, OPAQUE_FLAG | if k < 2 { 0x3a6b58 } else { 0x17332b });
            }
        }
    } else {
        let is_autumn = variant == 6 || variant == 7;
        let trees: [(i32, i32, i32, f32); 2] = match variant % 2 {
            0 => [(-13, -2, 40, 1.08), (14, 3, 34, 0.94)],
            _ => [(-11, 4, 35, 0.96), (11, -4, 44, 1.12)],
        };

        for (ti, &(ox, oy, th, sc)) in trees.iter().enumerate() {
            let tx = cx + ox;
            let ty = base_y + oy;

            for dy in -5..=5i32 {
                for dx in -16..=16i32 {
                    if dx * dx * 9 + dy * dy * 81 <= 16 * 16 * 9 {
                        put_px(&mut pixels, w, h, tx + dx + 5, ty + dy + 2, crate::render::iso_baker::SHADOW_FLAG);
                    }
                }
            }

            let fork_y = th / 2;
            for k in 0..fork_y {
                let half_t = if k < 5 { 3 } else { 2 };
                for dx in -half_t..=half_t {
                    let c = if dx == -half_t || dx == half_t { 0x0b0e12 } else if dx < 0 { 0x4d3f35 } else { 0x2a221d };
                    put_px(&mut pixels, w, h, tx + dx, ty - k, OPAQUE_FLAG | c);
                }
            }
            for k in 0..(th / 3) {
                put_px(&mut pixels, w, h, tx - k / 2, ty - fork_y - k, OPAQUE_FLAG | 0x3c3129);
                put_px(&mut pixels, w, h, tx + k / 2, ty - fork_y - k, OPAQUE_FLAG | 0x261f1a);
            }

            let lobes: [(f32, f32, f32); 9] = [
                (-11.0,  2.0, 10.5), ( 11.0,  3.0, 10.0), (  0.0,  5.0, 11.0),
                (-13.0, -6.0, 10.0), ( 12.0, -5.0, 10.5), ( -5.0, -9.0, 11.5),
                (  6.0, -9.0, 11.0), (  0.0, -14.0, 10.5), ( -1.0, -2.0, 12.0),
            ];
            let c_cy = ty - th + 6;
            for (li, &(lx, ly, lr)) in lobes.iter().enumerate() {
                let lcx = tx + (lx * sc) as i32;
                let lcy = c_cy + (ly * sc) as i32;
                let r = (lr * sc) as i32;
                let inv_r = 1.0 / (r.max(1) as f32);
                let l_lit_base = 0.52 - (lx * (1.0 / 24.0)) * 0.25 - (ly * (1.0 / 22.0)) * 0.30;
                let l_seed = seed + li as u32 * 11;
                let lx_off = li as f32 * 3.1;
                let ly_off = -(ti as f32 * 4.7);
                for dy in -r..=r {
                    let v = (dy as f32) * inv_r;
                    let v2 = v * v;
                    let ny_c = dy as f32 * 0.28 + ly_off;
                    for dx in -r..=r {
                        let u = (dx as f32) * inv_r;
                        let r2 = u * u + v2;
                        // Early reject corners where even min noise (-0.36) can't bring d <= 0.76
                        if r2 > 1.13 { continue; }
                        let n = fbm2(dx as f32 * 0.28 + lx_off, ny_c, l_seed);
                        let d = r2 + (n - 0.5) * 0.72;
                        if d > 0.76 { continue; }
                        let global_lit = l_lit_base - u * 0.34 - v * 0.34 + (n - 0.5) * 0.42;
                        let rim = d > 0.63;
                        let col = if rim && global_lit < 0.58 {
                            0x071011
                        } else if is_autumn {
                            if global_lit > 0.80 { 0x6b5c34 }
                            else if global_lit > 0.60 { 0x4b4829 }
                            else if global_lit > 0.40 { 0x2c3322 }
                            else { 0x141d19 }
                        } else {
                            if global_lit > 0.80 { 0x375f48 }
                            else if global_lit > 0.60 { 0x244636 }
                            else if global_lit > 0.40 { 0x162f26 }
                            else { 0x0b1b18 }
                        };
                        put_px(&mut pixels, w, h, lcx + dx, lcy + dy, OPAQUE_FLAG | col);
                    }
                }
            }
        }
    }

    IsoProp::new(w, h, cx, base_y, pixels)
}
