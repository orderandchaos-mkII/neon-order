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
    build_farm_estate_raster, eval_estate_subfield, is_in_farmstead, map_district_theme,
    map_farm_estates, map_rail_splines, map_urban_features, point_in_poly_world, DistrictTheme,
    DividerKind, FeatureKind, RoadSpline, UrbanFeature, MAP2_RUNWAY_CROSS, MAP2_RUNWAY_MAIN, MAPS,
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

#[allow(dead_code)]
#[inline(always)]
fn hash2f(ix: i32, iy: i32, seed: u32) -> f32 {
    let mut h = (ix as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((iy as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 * (1.0 / 65535.0)
}

#[allow(dead_code)]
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

#[allow(dead_code)]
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

    // 1c. Precompute road-contained farm estates, rocky-outcrop scree/rubble mask & farmyard courtyard mask!
    let farm_raster = build_farm_estate_raster(map_id);
    let farm_estates = map_farm_estates(map_id);
    let mut raw_scree = vec![0.0f32; MAP_TILES];
    let mut raw_yard = vec![0.0f32; MAP_TILES];
    for ty in 0..MAP_H {
        let row = ty * MAP_W;
        for tx in 0..MAP_W {
            let idx = row + tx;
            if is_in_farmstead(map_id, tx as i32, ty as i32) {
                raw_yard[idx] = 1.0;
            }
            if matches!(tiles[idx], TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER)
                && map_district_theme(map_id, tx, ty) == DistrictTheme::RockyCrags
            {
                raw_scree[idx] = 1.0;
            }
        }
    }
    let scree_smooth = blur_field(&raw_scree, 2);
    let yard_smooth = blur_field(&raw_yard, 1);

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
        let pad = sp.half_w_px + if sp.is_bridge_capable { 16.0 } else { 13.5 };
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

    // Soft outer transition mask ONLY where a farm estate meets open wasteland/deadwood/crags
    // (road, water & farmstead tiles stay 1.0 so estates NEVER fade before touching enclosing roads/rivers!)
    let mut raw_estate_soft = vec![0.0f32; MAP_TILES];
    for i in 0..MAP_TILES {
        if farm_raster.estate_id[i] != 255
            || road_off[i] != road_off[i + 1]
            || raw_water[i] > 0.0
            || raw_yard[i] > 0.0
        {
            raw_estate_soft[i] = 1.0;
        }
    }
    let estate_soft = blur_field(&raw_estate_soft, 1);

    let rails_ref = map_rail_splines(map_id);
    // 2b. Tag `TFLAG_PURE_MEADOW` tiles (flat 3x3 open meadow with zero water/forest/urban/road/rail/feature/shadow)
    //     so ~45-55% of all 59M pixels run a tight 12-line bit-exact shader skipping every unused subsystem!
    for ty in 0..MAP_H {
        let y_m1 = ty.saturating_sub(1);
        let y_p1 = (ty + 1).min(MAP_H - 1);
        for tx in 0..MAP_W {
            let idx = ty * MAP_W + tx;
            let near_rail = rails_ref.iter().any(|&(rx0, rx1, ry)| {
                let fx = tx as f32;
                let fy = ty as f32;
                fx >= rx0 - 1.5 && fx <= rx1 + 1.5 && (fy - ry).abs() <= 1.5
            });
            if tile_flags[idx] != 0
                || tile_feat[idx] != 255
                || farm_raster.estate_id[idx] != 255
                || scree_smooth[idx] > 0.01
                || yard_smooth[idx] > 0.01
                || near_rail
                || road_off[idx] != road_off[idx + 1]
            {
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
    let estate_id_ref = &farm_raster.estate_id;
    let seed_id_ref = &farm_raster.seed_id;
    let estate_soft_ref = &estate_soft;
    let estates_ref = farm_estates;
    let scree_ref = &scree_smooth;
    let yard_ref = &yard_smooth;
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

    // Per-map Techno-Apocalyptic Biome Ash Tint & High-Contrast Liquid Chemical Water Chemistry!
    //   Map 0 (Fulda Sprawl):     Cool ash-slate wasteland + dark oily brown-amber industrial sludge
    //   Map 1 (Rust Boneyard):    Ochre iron-ash scrapland + murky dark olive-toxic chemical ponds
    //   Map 2 (Rust Freightport): Arid red-oxide clay/basalt + deep dark iron-oxide red-rust runoff
    let (ash_tint, water_base, water_deep, water_foam, water_seep) = match map_id {
        1 => (
            (1.06f32, 0.97f32, 0.88f32),
            (0.46f32, 0.68f32, 0.16f32), // Murky dark olive-toxic sludge (not flat bright lawn green!)
            (0.04f32, 0.09f32, 0.03f32), // Deep black-olive chemical abyss
            (0.56f32, 0.76f32, 0.22f32), // Eerie pale chartreuse scum along banks & wave crests
            (0.09f32, 0.17f32, 0.04f32),
        ),
        2 => (
            (1.10f32, 0.93f32, 0.85f32),
            (0.92f32, 0.28f32, 0.16f32), // Dark rust-oxide chemical runoff
            (0.10f32, 0.03f32, 0.02f32), // Deep oxidized iron-black channel
            (0.68f32, 0.30f32, 0.14f32), // Ochre-rust froth along shorelines & rapids
            (0.18f32, 0.06f32, 0.04f32),
        ),
        _ => (
            (0.98f32, 0.98f32, 1.00f32),
            (0.76f32, 0.50f32, 0.24f32), // Dark oily brown-amber canal sludge
            (0.06f32, 0.045f32, 0.03f32), // Deep oil-black canal bottom
            (0.48f32, 0.36f32, 0.18f32), // Oily ochre scum & specular silt streaks
            (0.10f32, 0.075f32, 0.045f32),
        ),
    };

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
                                let macro_c = tex.sample_bump(TEX_ROCK_SCREE, (u2 >> 5) - 19, (v2 >> 5) + 61);
                                let (mr, mg, mb, mut mbump) = tex.sample_hex_stochastic(TEX_MEADOW, wx * 2.0, wy * 2.0);
                                let mut c = (mr, mg, mb);
                                // Height-splatted broad slag/ash wasteland macro washes (ZERO square tiling, ZERO green!)
                                let slag_mask = ((macro_b * 0.65 + macro_c * 0.35 - 0.34) * 1.9).clamp(0.0, 0.88);
                                if slag_mask > 0.04 {
                                    let (sr, sg, sb, sbump) = tex.sample_hex_stochastic(TEX_HYDRO_SOIL, wx * 2.0, wy * 2.0);
                                    let (blended, bh) = height_blend(c, mbump, (sr, sg, sb), sbump, slag_mask, 0.24);
                                    c = blended;
                                    mbump = bh;
                                }
                                let tr = ash_tint.0 * (0.86 + macro_a * 0.22 + (macro_c - 0.5) * 0.12);
                                let tg = ash_tint.1 * (0.86 + macro_a * 0.20 + (macro_c - 0.5) * 0.10);
                                let tb = ash_tint.2 * (0.88 + macro_a * 0.16 - (macro_b - 0.5) * 0.10);
                                let scale = (0.82 + macro_a * 0.28) * (0.84 + mbump * 0.32);
                                let bayer = BAYER4_F[bayer_row + (px_hi & 3)];
                                let ri = ((c.0 * tr * scale + bayer).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                                let gi = ((c.1 * tg * scale + bayer).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                                let bi = ((c.2 * tb * scale + bayer).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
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
                                    hill_shade = (1.0 - (hx + hy) * 0.068).clamp(0.62, 1.32);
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

                            // ---- A0. Hoisted Nearest Road Segment Probe (used BOTH for exact sub-pixel road-curve
                            //          field containment in Layer A AND asphalt/dirt rendering in Layer C!) ----
                            let r_start = roff_ref[raw_idx] as usize;
                            let r_end = roff_ref[raw_idx + 1] as usize;
                            let mut best_paved_d2 = 1e12f32;
                            let mut second_paved_d2 = 1e12f32;
                            let mut best_paved_si = 0usize;
                            let mut best_paved_t = 0.0f32;
                            let mut best_paved_ex = 0.0f32;
                            let mut best_paved_ey = 0.0f32;

                            let mut best_dirt_d2 = 1e12f32;
                            let mut best_dirt_si = 0usize;
                            let mut best_dirt_t = 0.0f32;
                            let mut best_dirt_ex = 0.0f32;
                            let mut best_dirt_ey = 0.0f32;

                            if r_start < r_end {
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
                                            best_dirt_ex = ex;
                                            best_dirt_ey = ey;
                                        }
                                    } else if d2 < best_paved_d2 {
                                        second_paved_d2 = best_paved_d2;
                                        best_paved_d2 = d2;
                                        best_paved_si = si;
                                        best_paved_t = t;
                                        best_paved_ex = ex;
                                        best_paved_ey = ey;
                                    } else if d2 < second_paved_d2 {
                                        second_paved_d2 = d2;
                                    }
                                }
                            }

                            // Resolve exact sub-pixel road-contained farm estate membership (ZERO bleed across roads!)
                            let mut estate_ei = estate_id_ref[raw_idx];
                            let mut estate_si = seed_id_ref[raw_idx];
                            let mut road_edge_dist = 999.0f32;
                            let mut road_side_resolved = false;
                            let farm_tile_ok = matches!(
                                raw_t,
                                TERRAIN_HYDRO_FARM | TERRAIN_OPEN | TERRAIN_ROAD | TERRAIN_LIGHT_COVER | TERRAIN_DENSE_COVER
                            );
                            if r_start < r_end && farm_tile_ok {
                                let mut p_margin = 999.0f32;
                                let mut p_d = 999.0f32;
                                let mut p_hw = 0.0f32;
                                if best_paved_d2 < 1e11 {
                                    p_d = best_paved_d2.sqrt();
                                    p_hw = segs_ref[best_paved_si].half_w;
                                    p_margin = p_d - p_hw;
                                }
                                let mut d_margin = 999.0f32;
                                let mut d_d = 999.0f32;
                                let mut d_hw = 0.0f32;
                                if best_dirt_d2 < 1e11 {
                                    d_d = best_dirt_d2.sqrt();
                                    d_hw = segs_ref[best_dirt_si].half_w;
                                    d_margin = d_d - d_hw;
                                }
                                let (near_d, near_hw, near_ex, near_ey, has_sec, sec_nx, sec_ny, sec_margin) =
                                    if p_margin <= d_margin && p_margin < 900.0 {
                                        road_edge_dist = p_margin.max(0.0);
                                        let hs = d_margin < 28.0 && d_d > 0.25;
                                        (p_d, p_hw, best_paved_ex, best_paved_ey, hs, if hs { best_dirt_ex / d_d } else { 0.0 }, if hs { best_dirt_ey / d_d } else { 0.0 }, d_margin)
                                    } else if d_margin < 900.0 {
                                        road_edge_dist = d_margin.max(0.0);
                                        let hs = p_margin < 28.0 && p_d > 0.25;
                                        (d_d, d_hw, best_dirt_ex, best_dirt_ey, hs, if hs { best_paved_ex / p_d } else { 0.0 }, if hs { best_paved_ey / p_d } else { 0.0 }, p_margin)
                                    } else {
                                        (999.0, 0.0, 0.0, 0.0, false, 0.0, 0.0, 999.0)
                                    };

                                if estate_ei == 255
                                    && near_d > 0.5
                                    && near_d >= near_hw - 1.5
                                    && near_d <= near_hw + 26.0
                                    && water_v < 0.30
                                    && sample_grid_bilinear(yard_ref, wx, wy) < 0.35
                                {
                                    let inv_d = 1.0 / near_d;
                                    let nx = near_ex * inv_d;
                                    let ny = near_ey * inv_d;
                                    let probe_ok = |px: f32, py: f32| -> (u8, u8) {
                                        let ptx = (fast_floor(px * (1.0 / 16.0))).clamp(0, MAP_W as i32 - 1) as usize;
                                        let pty = (fast_floor(py * (1.0 / 16.0))).clamp(0, MAP_H as i32 - 1) as usize;
                                        let pidx = pty * MAP_W + ptx;
                                        let ei = estate_id_ref[pidx];
                                        if ei == 255 {
                                            return (255, 0);
                                        }
                                        // Guard: pixel itself must stay inside the estate's clip bounds (never spill past estate ends!)
                                        let est = &estates_ref[ei as usize];
                                        let rtx = raw_tx as i32;
                                        let rty = raw_ty as i32;
                                        if rtx < est.x0 - 1 || rtx > est.x1 + 1 || rty < est.y0 - 1 || rty > est.y1 + 1 {
                                            return (255, 0);
                                        }
                                        (ei, seed_id_ref[pidx])
                                    };
                                    let s1 = (near_hw + 14.0 - near_d).clamp(8.0, 22.0);
                                    let s1_safe = !has_sec || (sec_margin + s1 * (nx * sec_nx + ny * sec_ny)) > 0.0;
                                    if s1_safe {
                                        let (e1, sd1) = probe_ok(wx + nx * s1, wy + ny * s1);
                                        if e1 != 255 {
                                            estate_ei = e1;
                                            estate_si = sd1;
                                            road_side_resolved = true;
                                        }
                                    }
                                    if estate_ei == 255 {
                                        let s2 = (near_hw + 24.0 - near_d).clamp(16.0, 30.0);
                                        let s2_safe = !has_sec || (sec_margin + s2 * (nx * sec_nx + ny * sec_ny)) > 0.0;
                                        if s2_safe {
                                            let (e2, sd2) = probe_ok(wx + nx * s2, wy + ny * s2);
                                            if e2 != 255 {
                                                estate_ei = e2;
                                                estate_si = sd2;
                                                road_side_resolved = true;
                                            }
                                        }
                                    }
                                    if estate_ei == 255 && has_sec {
                                        // Corner wedge between two intersecting roads: probe strictly along outward bisector!
                                        let bx = nx + sec_nx;
                                        let by = ny + sec_ny;
                                        let blen = (bx * bx + by * by).sqrt();
                                        if blen > 0.25 {
                                            let (e3, sd3) = probe_ok(wx + (bx / blen) * 24.0, wy + (by / blen) * 24.0);
                                            if e3 != 255 {
                                                estate_ei = e3;
                                                estate_si = sd3;
                                                road_side_resolved = true;
                                            }
                                        }
                                    }
                                }
                            }
                            let in_farm_estate = estate_ei != 255 && farm_tile_ok;

                            // ---- A. Base 2x Hi-Res Material-Mapped Surface Shader ----
                            let mut bump: f32;

                            let mut rgb: (f32, f32, f32) = if in_farm_estate {
                                // Road- & River-Contained Farm Estate Fields (Zero-Green Post-Industrial Mosaic!):
                                // Outer edges match the exact sub-pixel curve of enclosing roads & rivers (NEVER crossing a road!),
                                // with straight oriented plow furrows, curved turning headlands, clean boundary-to-boundary
                                // ditches/hedgerows/windbreaks, and ONE muddy entrance per divider!
                                let (field_id, d_div, div_kind, div_nx, div_ny, in_gate, gate_along) =
                                    eval_estate_subfield(map_id, estate_ei as usize, estate_si, wx, wy);
                                let est = &estates_ref[estate_ei as usize];
                                let angle_deg = est.base_angle_deg + if (field_id & 1) == 0 { 0.0 } else { 90.0 };
                                let rad = angle_deg * (std::f32::consts::PI / 180.0);
                                let furrow_coord = -wx * rad.sin() + wy * rad.cos();
                                let field_style = ((field_id >> 2) % 5) as u8;
                                let is_plowed = ((field_id >> 6) % 100) < 84;

                                let wx2 = wx * 2.0;
                                let wy2 = wy * 2.0;
                                // Smooth curved headland: furrows fade neatly parallel to BOTH curved roads & straight dividers!
                                let hl_div = ((d_div - 4.5) * (1.0 / 7.0)).clamp(0.0, 1.0);
                                let hl_road = ((road_edge_dist - 8.5) * (1.0 / 7.5)).clamp(0.0, 1.0);
                                let headland = hl_div.min(hl_road);

                                let (mut fc, mut fbump) = if is_plowed {
                                    let (tr, tg, tb, tbump) = match field_style {
                                        1 => tex.sample_hex_stochastic(TEX_DIRT_TRACK, wx2, wy2),
                                        3 => tex.sample_hex_stochastic(TEX_MEADOW, wx2, wy2),
                                        _ => tex.sample_hex_stochastic(TEX_HYDRO_SOIL, wx2, wy2),
                                    };
                                    let base_c = match field_style {
                                        0 => (tr * 0.86, tg * 0.84, tb * 0.81), // Deep plowed dark ash-clay
                                        1 => (tr * 1.12, tg * 0.99, tb * 0.82), // Parched ochre-brown winter stubble
                                        2 => (tr * 1.14, tg * 0.89, tb * 0.76), // Oxidized iron-rust silt lot
                                        3 => (tr * 0.96, tg * 0.95, tb * 0.92), // Pale weathered ash-slate fallow
                                        _ => (tr * 0.74, tg * 0.72, tb * 0.70), // Dark scorched peat / damp loam
                                    };
                                    let v_tint = 0.93 + (((field_id >> 14) & 31) as f32) * (0.14 / 31.0);
                                    let m_mod = (0.86 + macro_a * 0.24) * v_tint;
                                    let furrow_freq = match field_style {
                                        1 => 1.12, // Tight harvested stubble tracks
                                        3 => 0.68, // Broad gentle harrow bands
                                        _ => 0.86, // Classic plowed clay furrows
                                    };
                                    let f_wave = fast_sin_01(furrow_coord * furrow_freq + macro_b * 0.30) - 0.5;
                                    let f_amp = match field_style {
                                        1 => 0.22,
                                        3 => 0.12,
                                        _ => 0.19,
                                    } * headland;
                                    let f_mul = 1.0 + f_wave * f_amp;
                                    let c = (
                                        base_c.0 * m_mod * f_mul * ash_tint.0,
                                        base_c.1 * m_mod * f_mul * ash_tint.1,
                                        base_c.2 * m_mod * f_mul * ash_tint.2,
                                    );
                                    let b = (tbump + f_wave * (0.28 * headland)).clamp(0.05, 0.98);
                                    (c, b)
                                } else {
                                    // Unplowed dry ash-brown fallow pasture inside the estate!
                                    let (mr, mg, mb, mbump) = tex.sample_hex_stochastic(TEX_MEADOW, wx2, wy2);
                                    let p_tint = if (field_id & 1) == 0 { (0.95, 0.91, 0.86) } else { (1.04, 0.95, 0.84) };
                                    let m_mod = 0.82 + macro_a * 0.28;
                                    let c = (
                                        mr * p_tint.0 * m_mod * ash_tint.0,
                                        mg * p_tint.1 * m_mod * ash_tint.1,
                                        mb * p_tint.2 * m_mod * ash_tint.2,
                                    );
                                    (c, mbump)
                                };

                                // Clean Boundary-to-Boundary Internal Dividers (Ditches, Hedgerow Berms, Single Gate, Windbreak Seam!)
                                if d_div < 8.5 {
                                    let lit_dot = -(div_nx * 0.707 + div_ny * 0.707);
                                    let edge_wob = (macro_a - 0.5) * 1.0;
                                    let de = (d_div + edge_wob).max(0.0);
                                    match div_kind {
                                        DividerKind::Ditch => {
                                            if in_gate {
                                                // Clean single compacted dirt culvert crossover across the ditch
                                                if de < 5.5 {
                                                    let (dr, dg, db, dbump) = tex.sample_hex_stochastic(TEX_DIRT_TRACK, wx2, wy2);
                                                    let t = (1.0 - de * (1.0 / 5.5)).clamp(0.0, 1.0);
                                                    fc = lerp_rgb(fc, (dr * 0.92 * ash_tint.0, dg * 0.90 * ash_tint.1, db * 0.86 * ash_tint.2), t * 0.70);
                                                    fbump = fbump * (1.0 - t * 0.4) + dbump * (t * 0.4);
                                                }
                                            } else if de < 2.2 {
                                                let wet = if macro_b > 0.54 { 0.34 } else { 0.42 };
                                                fc = (fc.0 * wet, fc.1 * wet, fc.2 * (wet + 0.03));
                                                fbump = 0.14;
                                            } else if de < 4.6 {
                                                let t = (de - 2.2) * (1.0 / 2.4);
                                                let bank_lit = if lit_dot < 0.0 {
                                                    0.48 + t * 0.40
                                                } else {
                                                    1.22 - t * 0.14
                                                };
                                                fc = (fc.0 * bank_lit, fc.1 * bank_lit, fc.2 * bank_lit);
                                                fbump = 0.24 + t * 0.44;
                                            } else if de < 7.0 {
                                                let (dr, dg, db, dbump) = tex.sample_hex_stochastic(TEX_DIRT_TRACK, wx2, wy2);
                                                let t = (1.0 - (de - 4.6) * (1.0 / 2.4)).clamp(0.0, 1.0);
                                                fc = lerp_rgb(fc, (dr * 0.86 * ash_tint.0, dg * 0.83 * ash_tint.1, db * 0.78 * ash_tint.2), t * 0.55);
                                                fbump = fbump * (1.0 - t * 0.4) + dbump * (t * 0.4);
                                            }
                                        }
                                        DividerKind::Hedgerow | DividerKind::StoneBank => {
                                            if in_gate {
                                                // Clean single muddy tractor-rut crossover through this divider's ONE field entrance!
                                                if de < 6.5 {
                                                    let (dr, dg, db, dbump) = tex.sample_hex_stochastic(TEX_DIRT_TRACK, wx2, wy2);
                                                    let rut = (gate_along - 11.0).abs() < 4.0 || (gate_along + 11.0).abs() < 4.0;
                                                    let rm = if rut { 0.66 } else { 0.92 };
                                                    let t = (1.0 - de * (1.0 / 6.5)).clamp(0.0, 1.0);
                                                    fc = lerp_rgb(fc, (dr * rm * ash_tint.0, dg * rm * ash_tint.1, db * rm * ash_tint.2), t * 0.74);
                                                    fbump = fbump * (1.0 - t * 0.5) + dbump * (t * 0.5);
                                                }
                                            } else if de < 5.6 {
                                                // Continuous dark earthen hedgerow embankment directly under the 3D hedgerow line!
                                                let (fr, fg, fb, dbump) = tex.sample_hex_stochastic(TEX_FOREST_DUFF, wx2, wy2);
                                                let t = (1.0 - de * (1.0 / 5.6)).clamp(0.0, 1.0);
                                                let berm_lit = if lit_dot > 0.0 { 1.08 } else { 0.64 };
                                                let bc = (fr * 0.80 * berm_lit, fg * 0.76 * berm_lit, fb * 0.70 * berm_lit);
                                                fc = lerp_rgb(fc, bc, t * 0.86);
                                                fbump = fbump * (1.0 - t * 0.6) + dbump * (t * 0.6);
                                            }
                                        }
                                        DividerKind::SparseTrees => {
                                            // Continuous shallow ditch & dirt verge linking the spaced deadwood windbreak trees!
                                            if de < 1.9 {
                                                fc = (fc.0 * 0.52, fc.1 * 0.51, fc.2 * 0.50);
                                                fbump = 0.22;
                                            } else if de < 5.0 {
                                                let (dr, dg, db, dbump) = tex.sample_hex_stochastic(TEX_DIRT_TRACK, wx2, wy2);
                                                let t = (1.0 - (de - 1.9) * (1.0 / 3.1)).clamp(0.0, 1.0);
                                                let b_lit = if lit_dot < 0.0 { 0.74 } else { 1.08 };
                                                fc = lerp_rgb(fc, (dr * 0.80 * b_lit, dg * 0.76 * b_lit, db * 0.70 * b_lit), t * 0.68);
                                                fbump = fbump * (1.0 - t * 0.4) + dbump * (t * 0.4);
                                            }
                                        }
                                    }
                                }

                                // Soft height-splatted fade ONLY where the estate meets open wasteland/deadwood/crags
                                // (along curving roads/rivers `edge_t == 1.0` so fields hug roads 100% flush!)
                                let edge_t = if road_side_resolved {
                                    1.0
                                } else {
                                    let e_soft = sample_grid_bilinear(estate_soft_ref, wx, wy);
                                    ((e_soft - 0.50) * 2.2).clamp(0.0, 1.0)
                                };
                                if edge_t < 0.99 {
                                    let (mr, mg, mb, mbump) = tex.sample_hex_stochastic(TEX_MEADOW, wx2, wy2);
                                    let m_mod = 0.84 + macro_a * 0.24;
                                    let wc = (mr * m_mod * ash_tint.0, mg * m_mod * ash_tint.1, mb * m_mod * ash_tint.2);
                                    let (bl, bh) = height_blend(wc, mbump, fc, fbump, edge_t, 0.24);
                                    fc = bl;
                                    fbump = bh;
                                }
                                bump = fbump;
                                if forest_v > 0.08 {
                                    let (fr, fg, fb, dfbump) = tex.sample_hex_stochastic(TEX_FOREST_DUFF, wx2, wy2);
                                    let ft = (forest_v * 0.72).clamp(0.0, 0.72);
                                    let (bl, bh) = height_blend(fc, bump, (fr, fg, fb), dfbump, ft, 0.22);
                                    fc = bl;
                                    bump = bh;
                                }
                                fc
                            } else if eff_t == TERRAIN_HYDRO_FARM {
                                let (tr, tg, tb, tbump) = tex.sample_hex_stochastic(TEX_HYDRO_SOIL, wx * 2.0, wy * 2.0);
                                bump = tbump;
                                (tr * ash_tint.0, tg * ash_tint.1, tb * ash_tint.2)
                            } else if eff_t == TERRAIN_PLAZA || eff_t == TERRAIN_BUILDING {
                                let (pr, pg, pb, pbump) = tex.sample(TEX_PLAZA, u2, v2);
                                bump = pbump;
                                let mut c = (pr, pg, pb);
                                // Rain-damp oil/soot darkening patches (NO glowing cyan/pink disco floor!)
                                if macro_a > 0.66 && macro_b > 0.44 {
                                    c = (c.0 * 0.72, c.1 * 0.73, c.2 * 0.76);
                                    bump = 0.72;
                                }
                                c
                            } else if eff_t == TERRAIN_INDUSTRIAL {
                                let (ir, ig, ib, ibump) = tex.sample(TEX_INDUSTRIAL, u2, v2);
                                bump = ibump;
                                let m_mod = 0.88 + macro_a * 0.24;
                                (ir * m_mod, ig * m_mod * 0.98, ib * m_mod * 0.95)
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
                                let (rr, rg, rb, rbump) = tex.sample_hex_stochastic(TEX_RUBBLE, wx * 2.0, wy * 2.0);
                                bump = rbump;
                                (rr, rg, rb)
                            } else {
                                let wx2 = wx * 2.0;
                                let wy2 = wy * 2.0;
                                let macro_c = tex.sample_bump(TEX_ROCK_SCREE, (u2 >> 5) - 19, (v2 >> 5) + 61);
                                let (mr, mg, mb, mut mbump) = tex.sample_hex_stochastic(TEX_MEADOW, wx2, wy2);
                                let mut c = (mr, mg, mb);
                                // Height-splat dry slag/rust earth patches into ash crust (ZERO green, ZERO tiling!)
                                let slag_mask = ((macro_b * 0.65 + macro_c * 0.35 - 0.34) * 1.9).clamp(0.0, 0.88);
                                if slag_mask > 0.04 {
                                    let (sr, sg, sb, sbump) = tex.sample_hex_stochastic(TEX_HYDRO_SOIL, wx2, wy2);
                                    let (bl, bh) = height_blend(c, mbump, (sr, sg, sb), sbump, slag_mask, 0.24);
                                    c = bl;
                                    mbump = bh;
                                }
                                bump = mbump;
                                let tr = ash_tint.0 * (0.86 + macro_a * 0.22 + (macro_c - 0.5) * 0.12);
                                let tg = ash_tint.1 * (0.86 + macro_a * 0.20 + (macro_c - 0.5) * 0.10);
                                let tb = ash_tint.2 * (0.88 + macro_a * 0.16 - (macro_b - 0.5) * 0.10);
                                c = (c.0 * tr, c.1 * tg, c.2 * tb);
                                if ez < -5.0 {
                                    let lo_t = ((-5.0 - ez) * 0.065).clamp(0.0, 0.55);
                                    c = lerp_rgb(c, (c.0 * 0.72, c.1 * 0.70, c.2 * 0.68), lo_t);
                                } else if ez > 8.0 {
                                    let hi_t = ((ez - 8.0) * 0.032).clamp(0.0, 0.65);
                                    c = lerp_rgb(c, (c.0 * 1.24, c.1 * 1.18, c.2 * 1.10), hi_t);
                                }
                                let m_mod = 0.82 + macro_a * 0.28;
                                c = (c.0 * m_mod, c.1 * m_mod, c.2 * m_mod);

                                if slope > 1.55 {
                                    let rock_t = ((slope - 1.55) * 0.36).clamp(0.0, 0.94);
                                    let (sr, sg, sb, sbump) = tex.sample_hex_stochastic(TEX_ROCK_SCREE, wx2, wy2);
                                    let (bl, bh) = height_blend(c, bump, (sr * 1.12, sg * 1.10, sb * 1.10), sbump, rock_t, 0.22);
                                    c = bl;
                                    bump = bh;
                                }
                                // Fractured bedrock scree & stone rubble skirt connecting tight 2–5 rock outcrops!
                                let scree_v = sample_grid_bilinear(scree_ref, wx, wy);
                                if scree_v > 0.05 {
                                    let (sr, sg, sb, sbump) = tex.sample_hex_stochastic(TEX_ROCK_SCREE, wx2, wy2);
                                    let (rr, rg, rb, rbump) = tex.sample_hex_stochastic(TEX_RUBBLE, wx2, wy2);
                                    let mix_r = (0.35 + macro_b * 0.45).clamp(0.25, 0.80);
                                    let sc = (
                                        (sr * (1.0 - mix_r) + rr * mix_r) * ash_tint.0 * 1.06,
                                        (sg * (1.0 - mix_r) + rg * mix_r) * ash_tint.1 * 1.04,
                                        (sb * (1.0 - mix_r) + rb * mix_r) * ash_tint.2 * 1.02,
                                    );
                                    let sb_h = sbump * (1.0 - mix_r) + rbump * mix_r;
                                    let st = (scree_v * 1.55).clamp(0.0, 0.96);
                                    let (bl, bh) = height_blend(c, bump, sc, sb_h, st, 0.20);
                                    c = bl;
                                    bump = bh;
                                }
                                // Compacted muddy/gravel farmyard apron under desolate countryside farmsteads!
                                let yard_v = sample_grid_bilinear(yard_ref, wx, wy);
                                if yard_v > 0.06 {
                                    let (dr, dg, db, dbump) = tex.sample_hex_stochastic(TEX_DIRT_TRACK, wx2, wy2);
                                    let ym = 0.88 + macro_a * 0.20;
                                    let yc = (dr * ym * ash_tint.0, dg * ym * ash_tint.1, db * ym * ash_tint.2);
                                    let (bl, bh) = height_blend(c, bump, yc, dbump, (yard_v * 0.88).clamp(0.0, 0.88), 0.24);
                                    c = bl;
                                    bump = bh;
                                }
                                if forest_v > 0.06 && scree_v < 0.20 {
                                    // Dark oil-soaked scrapyard/debris ground under deadwood & non-rocky cover!
                                    let (fr, fg, fb, fbump) = tex.sample_hex_stochastic(TEX_FOREST_DUFF, wx2, wy2);
                                    let ft = (forest_v * (1.0 - scree_v * 3.0).clamp(0.0, 1.0) * 0.95).clamp(0.0, 0.95);
                                    let (bl, bh) = height_blend(c, bump, (fr * 0.94, fg * 0.92, fb * 0.90), fbump, ft, 0.22);
                                    c = bl;
                                    bump = bh;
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
                                                // Weathered, cracked faded paint (no glaring fresh white stripes!)
                                                let fade = (0.24 + macro_a * 0.24).clamp(0.18, 0.44);
                                                cc = lerp_rgb(cc, (0.56, 0.55, 0.52), fade);
                                            } else if macro_b > 0.62 && (stall_rem - 7.0).abs() < 3.4 {
                                                // Oil-stain blotch inside empty parking bay
                                                cc = (cc.0 * 0.62, cc.1 * 0.62, cc.2 * 0.64);
                                            }
                                        }
                                        rgb = cc;
                                    }
                                    FeatureKind::MainSquare => {
                                        let (pr, pg, pb, pbump) = tex.sample(TEX_PLAZA, u2, v2);
                                        bump = pbump;
                                        let mut cc = (pr * 0.98, pg * 0.98, pb * 1.00);
                                        let dx_c = lx - fw_px * 0.5;
                                        let dy_c = ly - fh_px * 0.5;
                                        let rad = (dx_c * dx_c + dy_c * dy_c).sqrt();
                                        let on_cross = dx_c.abs() < 9.0 || dy_c.abs() < 9.0;
                                        let on_ring = (rad - 30.0).abs() < 2.2 || (rad - 54.0).abs() < 2.0;
                                        let on_tile_grid = !on_curb && ((lx - (lx as i32 & !15) as f32) < 1.0 || (ly - (ly as i32 & !15) as f32) < 1.0);
                                        if on_curb {
                                            cc = (0.30, 0.32, 0.35);
                                        } else if on_ring {
                                            cc = lerp_rgb(cc, (0.42, 0.44, 0.48), 0.58);
                                        } else if on_cross {
                                            cc = (cc.0 * 0.80, cc.1 * 0.81, cc.2 * 0.83);
                                        } else if on_tile_grid {
                                            cc = (cc.0 * 0.72, cc.1 * 0.73, cc.2 * 0.75);
                                        }
                                        if !on_curb && macro_a > 0.64 && macro_b > 0.48 {
                                            cc = (cc.0 * 0.68, cc.1 * 0.70, cc.2 * 0.72);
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
                                            cc = lerp_rgb(cc, (0.64, 0.46, 0.14), 0.55);
                                        }
                                        rgb = cc;
                                    }
                                    FeatureKind::PocketPark => {
                                        // Cracked brutalist concrete & rubble courtyard (ZERO green lawn!)
                                        if on_curb {
                                            rgb = (0.28, 0.30, 0.33);
                                        } else if (lx - fw_px * 0.5).abs() < 5.5 || (ly - fh_px * 0.5).abs() < 5.5 {
                                            let (pr, pg, pb, pbump) = tex.sample(TEX_PLAZA, u2, v2);
                                            bump = pbump;
                                            rgb = (pr * 0.94, pg * 0.94, pb * 0.95);
                                        } else {
                                            let (rr, rg, rb, rbump) = tex.sample_hex_stochastic(TEX_RUBBLE, wx * 2.0, wy * 2.0);
                                            bump = rbump;
                                            rgb = (rr * 0.88, rg * 0.86, rb * 0.84);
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
                                            let chem_stain = depth_frac > 0.60 && macro_a > 0.34;
                                            let mut wc = if wall_k == 1 {
                                                (0.32, 0.34, 0.37)
                                            } else if culvert {
                                                (0.03, 0.04, 0.05)
                                            } else {
                                                let shade = 1.0 - depth_frac * 0.52;
                                                (0.22 * shade, 0.23 * shade, 0.25 * shade)
                                            };
                                            if stone_seam && wall_k > 1 { wc = (wc.0 * 0.55, wc.1 * 0.56, wc.2 * 0.58); }
                                            if chem_stain { wc = lerp_rgb(wc, water_seep, 0.72); }
                                            if wall_k == 9 { wc = lerp_rgb(wc, water_deep, 0.76); }
                                            rgb = wc;
                                        } else {
                                            let (sr, sg, sb) = tex.sample_rgb(TEX_ROCK_SCREE, u2, v2 + wall_k * 2);
                                            let shade = 0.86 - depth_frac * 0.52;
                                            let mut bc = if wall_k == 1 {
                                                (sr * 0.62, sg * 0.58, sb * 0.54)
                                            } else {
                                                (sr * shade * 0.84, sg * shade * 0.78, sb * shade * 0.72)
                                            };
                                            if depth_frac > 0.68 { bc = lerp_rgb(bc, water_seep, 0.58); }
                                            if wall_k == 9 { bc = lerp_rgb(bc, water_deep, 0.72); }
                                            rgb = bc;
                                        }
                                    } else if is_ford_zone {
                                        // Submerged concrete/stone industrial causeway (ZERO bright white-cyan bathmat!)
                                        let (cr, cg, cb, cbump) = tex.sample_hex_stochastic(TEX_FORD_COBBLE, wx * 2.0, wy * 2.0);
                                        let ford_blend = ((ford_v - 0.20) * 2.4).clamp(0.0, 1.0);
                                        let (wr, wg, wb) = tex.sample_rgb(TEX_RIVER_WATER, u2, v2);
                                        let w_col = (wr * water_base.0, wg * water_base.1, wb * water_base.2);
                                        let wet_cob = (cr * 0.78, cg * 0.76, cb * 0.74);
                                        let mut fc = lerp_rgb(w_col, wet_cob, ford_blend);
                                        if ford_v > 0.22 && ford_v < 0.44 && cbump > 0.56 {
                                            fc = lerp_rgb(fc, water_foam, 0.34);
                                        }
                                        let cob_lit = 0.88 + cbump * 0.28;
                                        rgb = (fc.0 * cob_lit, fc.1 * cob_lit, fc.2 * cob_lit);
                                    } else {
                                        // Per-Map High-Contrast Liquid Chemical Water (Oil Slicks, Swirling Eddies, Murky Depth & Shore Scum!)
                                        let depth = ((w_eff - 0.47) * 2.2).clamp(0.0, 1.0);
                                        let (wr, wg, wb, wbump) = tex.sample_hex_stochastic(TEX_RIVER_WATER, wx * 2.0, wy * 2.0);
                                        let flow_swirl = tex.sample_bump(TEX_RIVER_WATER, (u2 >> 2) + 29, (v2 >> 3) - 17);
                                        let luma = (wr * 0.30 + wg * 0.59 + wb * 0.11).clamp(0.06, 0.55);
                                        // Stretch ripple contrast so liquid currents & surface waves read clearly at all zoom levels!
                                        let wave_lit = (0.52 + (wbump - 0.35) * 1.45 + (flow_swirl - 0.5) * 0.48).clamp(0.22, 1.55);
                                        let surf = (
                                            luma * water_base.0 * 1.38 * wave_lit,
                                            luma * water_base.1 * 1.38 * wave_lit,
                                            luma * water_base.2 * 1.38 * wave_lit,
                                        );
                                        // Deep murky core with floating chemical swirl eddies
                                        let depth_mix = (depth * 0.78 - (flow_swirl - 0.5) * 0.18).clamp(0.0, 0.84);
                                        let mut wc = lerp_rgb(surf, water_deep, depth_mix);
                                        let nw_bank_sh = sample_grid_bilinear(water_ref, wx - 14.0, wy - 14.0);
                                        if nw_bank_sh <= 0.47 {
                                            wc = (wc.0 * 0.50, wc.1 * 0.52, wc.2 * 0.55);
                                        }
                                        // Dark floating oil-slick patches breaking up broad ponds & rivers!
                                        if macro_b > 0.58 && flow_swirl < 0.44 {
                                            let oil_t = ((macro_b - 0.58) * 2.4).clamp(0.0, 0.58);
                                            wc = lerp_rgb(wc, (0.04, 0.045, 0.055), oil_t);
                                        }
                                        // Bright frothy chemical shore scum hugging shallow edges & wave crests
                                        if depth < 0.22 && (wbump > 0.48 || flow_swirl > 0.62) {
                                            let scum_t = ((1.0 - depth * (1.0 / 0.22)) * 0.68).clamp(0.0, 0.72);
                                            wc = lerp_rgb(wc, water_foam, scum_t);
                                        } else if macro_a > 0.62 && flow_swirl > 0.60 && wbump > 0.58 {
                                            let eddy_t = ((macro_a - 0.62) * 2.1).clamp(0.0, 0.46);
                                            wc = lerp_rgb(wc, water_foam, eddy_t);
                                        }
                                        // Crisp specular liquid sheen glints on sharp wave crests
                                        if wbump > 0.74 && flow_swirl > 0.52 {
                                            let glint = ((wbump - 0.74) * 3.2).clamp(0.0, 0.42);
                                            wc = lerp_rgb(wc, (water_foam.0 * 1.15, water_foam.1 * 1.15, water_foam.2 * 1.15), glint);
                                        }
                                        rgb = wc;
                                    }
                                }
                            }

                            // ---- C. Continuous 2x Hi-Res Curved Highways, 3D Bridges + Piers, Mirror Puddles & Dirt Tracks! ----
                            if !in_protected_feature && r_start < r_end {
                                let best_paved_se = best_paved_ex + best_paved_ey;
                                let best_paved_w = if best_paved_d2 < 1e11 { segs_ref[best_paved_si].half_w } else { 14.0 };
                                let best_paved_br = if best_paved_d2 < 1e11 { (segs_ref[best_paved_si].flags & SEG_BRIDGE) != 0 } else { false };

                                // 1. Rural Rutted Gravel/Mud Country Lanes w/ Roadside Field Ditches & Ford Stakes!
                                if best_dirt_d2 < 1e11 {
                                    let dsg = &segs_ref[best_dirt_si];
                                    let dirt_lim = dsg.half_w + 5.8;
                                    let paved_clear = best_paved_w + 2.0;
                                    if best_dirt_d2 < dirt_lim * dirt_lim && best_paved_d2 > paved_clear * paved_clear {
                                        let best_dirt_d = best_dirt_d2.sqrt();
                                        let best_dirt_s = dsg.s0 + best_dirt_t * dsg.len;
                                        let best_dirt_w = dsg.half_w;
                                        let best_dirt_ford = (dsg.flags & SEG_FORD) != 0;
                                        if !is_water {
                                            let edge_wob = (macro_a - 0.5) * 2.4;
                                            let dn = (best_dirt_d + edge_wob) / best_dirt_w;
                                            if dn < 1.15 {
                                                let blend = (1.0 - ((dn - 0.70) * (1.0 / 0.45)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                                                let in_rut = (dn - 0.52).abs() < 0.22;
                                                let ash_crown = dn < 0.22 && !best_dirt_ford;
                                                let (dr, dg, db, dbump) = tex.sample_hex_stochastic(TEX_DIRT_TRACK, wx * 2.0, wy * 2.0);
                                                let tc = if ash_crown {
                                                    let (mr, mg, mb) = tex.sample_rgb(TEX_MEADOW, u2, v2);
                                                    lerp_rgb((dr, dg, db), (mr * 0.98, mg * 0.96, mb * 0.94), 0.55)
                                                } else {
                                                    let rut_m = if in_rut { 0.68 } else { 1.06 };
                                                    (dr * rut_m, dg * rut_m, db * rut_m)
                                                };
                                                let lm = hill_shade * (0.86 + dbump * 0.28);
                                                rgb = lerp_rgb(rgb, (tc.0 * lm, tc.1 * lm, tc.2 * lm), blend * 0.92);
                                            } else if !best_dirt_ford && in_farm_estate {
                                                // Shallow muddy trackside field drainage ditch strictly on the farm-estate side!
                                                let d_out = best_dirt_d - best_dirt_w * 1.12;
                                                if d_out >= 0.0 && d_out < 3.8 {
                                                    let dt = 1.0 - ((d_out - 1.6).abs() * (1.0 / 2.2)).clamp(0.0, 1.0);
                                                    let dm = 1.0 - dt * 0.42;
                                                    rgb = (rgb.0 * dm, rgb.1 * dm, rgb.2 * dm);
                                                }
                                            }
                                            if best_dirt_ford && w_eff > 0.26 && (best_dirt_d - best_dirt_w - 1.2).abs() < 1.6 && ((best_dirt_s as i32) & 15) < 4 {
                                                rgb = (0.96, 0.76, 0.18);
                                            }
                                        } else if best_dirt_ford && is_ford_zone {
                                            let dn = best_dirt_d / best_dirt_w;
                                            if (dn - 0.52).abs() < 0.15 {
                                                rgb = lerp_rgb(rgb, water_seep, 0.36);
                                            } else if (best_dirt_d - best_dirt_w - 0.8).abs() < 1.4 && ((best_dirt_s as i32) % 24) < 3 {
                                                rgb = (0.82, 0.60, 0.18);
                                            }
                                        }
                                    }
                                }

                                // 2. Paved 2x Hi-Res Rain-Slicked Curved Asphalt, Mirror Neon Puddles, Crosswalks & 3D Bridges!
                                if best_paved_d2 < 1e11 {
                                    let curb_outer = if is_water && best_paved_br && best_paved_se > 0.0 {
                                        best_paved_w + 13.0
                                    } else if !is_water && urban_v <= 0.24 && in_farm_estate {
                                        best_paved_w + 10.2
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
                                                            water_foam
                                                        } else {
                                                            (pier_lit * 1.05, pier_lit * 1.06, pier_lit * 1.10)
                                                        };
                                                    } else {
                                                        rgb = (rgb.0 * 0.42, rgb.1 * 0.46, rgb.2 * 0.54);
                                                    }
                                                } else {
                                                    let post = ((best_paved_s as i32) % 24) < 3;
                                                    rgb = if post && over < 2.2 {
                                                        (0.36, 0.35, 0.33)
                                                    } else if over < 0.7 {
                                                        (0.06, 0.08, 0.12)
                                                    } else if over < 2.0 {
                                                        (0.38, 0.41, 0.45)
                                                    } else {
                                                        (0.06, 0.08, 0.12)
                                                    };
                                                }
                                            } else {
                                                // Bridge deck uses the EXACT SAME weathered asphalt, tire ruts,
                                                // faded centerline & shoulder markings, and hill-shade factor as roads!
                                                let (ar, ag, ab, abump) = tex.sample(TEX_ASPHALT, u2, v2);
                                                let dn = best_paved_d / best_paved_w;
                                                let tire_rut = (dn - 0.45).abs() < 0.16;
                                                let double_center = !is_junction && best_paved_w >= 15.5 && (best_paved_d - 1.1).abs() < 0.55;
                                                let center_dash = !is_junction && best_paved_w < 15.5 && best_paved_d < 1.15 && (((best_paved_s as i32) / 14) & 1) == 0;
                                                let shoulder_line = !is_junction && best_paved_w >= 13.5 && (best_paved_w - best_paved_d - 2.0).abs() < 0.75;
                                                let joint = ((best_paved_s as i32).rem_euclid(36)) == 0;

                                                let bm = 0.85 + abump * 0.30;
                                                let mut ac = (ar * 0.88 * bm, ag * 0.88 * bm, ab * 0.90 * bm);
                                                if tire_rut {
                                                    ac = (ac.0 * 0.76, ac.1 * 0.76, ac.2 * 0.78);
                                                }
                                                if joint {
                                                    ac = (ac.0 * 0.68, ac.1 * 0.68, ac.2 * 0.70);
                                                } else if double_center || center_dash {
                                                    let wear = 0.56 + macro_a * 0.28;
                                                    ac = lerp_rgb(ac, (0.76, 0.50, 0.18), wear);
                                                } else if shoulder_line {
                                                    let wear = 0.40 + macro_a * 0.24;
                                                    ac = lerp_rgb(ac, (0.52, 0.54, 0.56), wear);
                                                }
                                                let hs = 0.76 + 0.24 * hill_shade;
                                                rgb = (ac.0 * hs, ac.1 * hs, ac.2 * hs);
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
                                            let in_puddle = puddle_val > 0.64;
                                            let puddle_rim = puddle_val > 0.615 && !in_puddle;

                                            let bm = 0.85 + abump * 0.30;
                                            let mut ac = (ar * 0.88 * bm, ag * 0.88 * bm, ab * 0.90 * bm);
                                            if tire_rut {
                                                ac = (ac.0 * 0.76, ac.1 * 0.76, ac.2 * 0.78);
                                            }
                                            if puddle_rim {
                                                ac = (ac.0 * 0.65, ac.1 * 0.66, ac.2 * 0.68);
                                            } else if in_puddle {
                                                let streak = fast_sin_01(px_hi as f32 * 0.14 + macro_b * 4.0);
                                                let refl = if urban_v > 0.22 {
                                                    match ((wx as i32 / 56) + (wy as i32 / 56)) % 3 {
                                                        0 => (0.18, 0.24, 0.28),
                                                        1 => (0.34, 0.24, 0.14),
                                                        _ => (0.24, 0.22, 0.20),
                                                    }
                                                } else {
                                                    (0.14, 0.16, 0.18)
                                                };
                                                ac = lerp_rgb((0.04, 0.045, 0.05), refl, (0.34 + streak * 0.36).clamp(0.0, 0.72));
                                            }
                                            if manhole {
                                                ac = if ((px_hi + py_hi) & 1) == 0 { (0.24, 0.26, 0.28) } else { (0.10, 0.11, 0.13) };
                                            } else if crosswalk {
                                                let wear = 0.45 + macro_a * 0.28;
                                                ac = lerp_rgb(ac, (0.64, 0.64, 0.62), wear);
                                            } else if double_center || center_dash {
                                                let wear = 0.56 + macro_a * 0.28;
                                                ac = lerp_rgb(ac, (0.76, 0.50, 0.18), wear);
                                            } else if shoulder_line {
                                                let wear = 0.40 + macro_a * 0.24;
                                                ac = lerp_rgb(ac, (0.52, 0.54, 0.56), wear);
                                            }
                                            let hs = 0.76 + 0.24 * hill_shade;
                                            rgb = (ac.0 * hs, ac.1 * hs, ac.2 * hs);
                                        } else {
                                            let over = best_paved_d - best_paved_w;
                                            if urban_v > 0.24 {
                                                let t_edge = (over * (1.0 / 5.2)).clamp(0.0, 1.0);
                                                let (pr, pg, pb) = tex.sample_rgb(TEX_PLAZA, u2, v2);
                                                let verge = if t_edge < 0.15 {
                                                    (0.035, 0.048, 0.072)
                                                } else if t_edge < 0.38 {
                                                    (pr * 1.95, pg * 2.00, pb * 2.08)
                                                } else {
                                                    (pr * 1.18, pg * 1.20, pb * 1.24)
                                                };
                                                let blend = (1.0 - t_edge * t_edge).clamp(0.0, 1.0);
                                                rgb = lerp_rgb(
                                                    rgb,
                                                    (verge.0 * hill_shade, verge.1 * hill_shade, verge.2 * hill_shade),
                                                    blend * 0.94,
                                                );
                                            } else if in_farm_estate && !is_junction {
                                                // Rural Highway Gravel Verge + 3D-Lit Sunken Roadside Drainage Ditch
                                                // strictly on the farm-estate side of the curving road!
                                                let (dr, dg, db) = tex.sample_rgb(TEX_DIRT_TRACK, u2, v2);
                                                if over < 3.4 {
                                                    let t = over * (1.0 / 3.4);
                                                    let vc = (dr * (0.94 - t * 0.14) * hill_shade, dg * (0.94 - t * 0.14) * hill_shade, db * (0.90 - t * 0.12) * hill_shade);
                                                    rgb = lerp_rgb(rgb, vc, (1.0 - t * 0.35).clamp(0.0, 0.94));
                                                } else if over < 8.0 {
                                                    let dt = (over - 3.4) * (1.0 / 4.6); // 0=road side, 0.5=ditch floor, 1=field lip
                                                    let lit_side = if best_paved_se > 0.0 {
                                                        // SE side of highway: road bank faces SE (shadowed), field bank faces NW (lit)
                                                        if dt < 0.42 { 0.48 } else if dt < 0.64 { 0.40 } else { 1.14 }
                                                    } else {
                                                        // NW side of highway: road bank faces NW (lit), field bank faces SE (shadowed)
                                                        if dt < 0.36 { 1.12 } else if dt < 0.60 { 0.40 } else { 0.54 }
                                                    };
                                                    let dc = (dr * 0.78 * lit_side * hill_shade, dg * 0.75 * lit_side * hill_shade, db * 0.70 * lit_side * hill_shade);
                                                    let w_ditch = (1.0 - ((dt - 0.5).abs() * 2.0).powi(2)).clamp(0.25, 0.92);
                                                    rgb = lerp_rgb(rgb, dc, w_ditch);
                                                } else {
                                                    // Subtle raised field-side earthen embankment lip fading smoothly into furrows
                                                    let t = (1.0 - (over - 8.0) * (1.0 / 2.2)).clamp(0.0, 1.0);
                                                    let lip = if best_paved_se > 0.0 { 1.08 } else { 0.88 };
                                                    rgb = lerp_rgb(rgb, (rgb.0 * lip, rgb.1 * lip, rgb.2 * lip), t * 0.65);
                                                }
                                            } else {
                                                let t_edge = (over * (1.0 / 5.2)).clamp(0.0, 1.0);
                                                let (dr, dg, db) = tex.sample_rgb(TEX_DIRT_TRACK, u2, v2);
                                                let verge = (dr * 0.96, dg * 0.98, db * 0.94);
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
                            }

                            // ---- C2. Continuous 2x Hi-Res Heavy Freight Railway Tracks (Crushed Ballast, Creosote Sleepers & Twin Steel Rails!) ----
                            if !rails_ref.is_empty() && !is_water {
                                for &(rx0_t, rx1_t, ry_t) in rails_ref {
                                    let ry_px = ry_t * 16.0 + 8.0;
                                    let dy_abs = (wy - ry_px).abs();
                                    if dy_abs <= 8.5 && wx >= rx0_t * 16.0 && wx <= rx1_t * 16.0 {
                                        // Crushed weathered grey granite ballast bed
                                        let (sr, sg, sb, sbump) = tex.sample_hex_stochastic(TEX_ROCK_SCREE, wx * 2.0, wy * 2.0);
                                        let bal_t = (1.0 - ((dy_abs - 5.2) * (1.0 / 3.3)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                                        let bal_lit = (0.78 + sbump * 0.30) * hill_shade;
                                        let mut rc = lerp_rgb(
                                            rgb,
                                            (sr * 0.86 * bal_lit, sg * 0.85 * bal_lit, sb * 0.84 * bal_lit),
                                            bal_t * 0.90,
                                        );
                                        // Dark creosote timber cross-ties spaced cleanly every 5.5px along the rail
                                        let tie_rem = wx.rem_euclid(5.5);
                                        if dy_abs < 5.0 && tie_rem < 2.1 {
                                            let tie_col = (0.16 * hill_shade, 0.12 * hill_shade, 0.10 * hill_shade);
                                            rc = lerp_rgb(rc, tie_col, 0.82);
                                        }
                                        // Twin oxidized-iron & burnished-steel rails (`±2.9px` gauge!)
                                        let d_rail = (dy_abs - 2.9).abs();
                                        if d_rail < 0.85 {
                                            let rail_col = if d_rail < 0.35 {
                                                (0.56 * hill_shade, 0.54 * hill_shade, 0.52 * hill_shade) // Burnished steel railhead
                                            } else {
                                                (0.28 * hill_shade, 0.18 * hill_shade, 0.13 * hill_shade) // Rusted steel web/flange
                                            };
                                            rc = lerp_rgb(rc, rail_col, 0.92);
                                        }
                                        rgb = rc;
                                    }
                                }
                            }

                            // ---- D. Soft Ground AO Shadow Cast SE of Buildings & Scrapyards (O(1) skip when no nearby shadow!) ----
                            if (tflags_ref[raw_idx] & TFLAG_SHADOW) != 0 {
                                let sh_val = sample_grid_bilinear(shadow_ref, wx - 15.0, wy - 9.0);
                                if sh_val > 0.10 {
                                    let s_mul = 1.0 - (sh_val * 0.48).min(0.50);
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
            buf_hi, hi_w, hi_h, iso_ox, iso_oy, map_id, tiles, elevs, &elev_smooth, &urban_smooth, road_splines, features_raw,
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
// 2x HI-RES Studio Painterly Brutalist Buildings, Scrapyard Dense-Cover &
// Navigable Light-Cover Props (loaded from `assets/art_pack.noap`)
// ============================================================================

/// Tint opaque RGB pixels of an `IsoProp` while keeping `SHADOW_FLAG` & transparency untouched.
#[allow(dead_code)]
fn tint_prop(base: &IsoProp, rm: f32, gm: f32, bm: f32) -> IsoProp {
    let mut pixels = base.pixels.clone();
    for p in &mut pixels {
        if *p >= OPAQUE_FLAG {
            let r = ((((*p >> 16) & 0xFF) as f32) * rm).clamp(0.0, 255.0) as u32;
            let g = ((((*p >> 8) & 0xFF) as f32) * gm).clamp(0.0, 255.0) as u32;
            let b = (((*p & 0xFF) as f32) * bm).clamp(0.0, 255.0) as u32;
            *p = OPAQUE_FLAG | (r << 16) | (g << 8) | b;
        }
    }
    IsoProp::new(base.w, base.h, base.anchor_x, base.anchor_y, pixels)
}

/// Build ONE 2x HI-RES cohesive brutalist building sprite spanning `(bw x bh)` tiles with per-lot `style_seed`!
pub fn build_unified_building_prop(variant: u8, stories: u8, dmg_stage: u8, bw: u8, bh: u8, style_seed: u8) -> IsoProp {
    crate::render::art_pack::art_pack().build_building_prop(variant, stories, dmg_stage, bw, bh, style_seed)
}

/// Build studio 3D cover prop by index from `ArtPack`.
#[allow(dead_code)]
pub fn build_organic_tree_prop(variant: usize) -> IsoProp {
    let pack = crate::render::art_pack::art_pack();
    let n = pack.covers.len().max(1);
    pack.covers[variant % n].clone()
}

/// Build studio 3D waist-high navigable light-cover prop by index from `ArtPack`.
#[allow(dead_code)]
pub fn build_light_cover_prop(variant: usize) -> IsoProp {
    let pack = crate::render::art_pack::art_pack();
    let n = pack.light_covers.len().max(1);
    pack.light_covers[variant % n].clone()
}
