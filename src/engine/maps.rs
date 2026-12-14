// ============================================================================
// NEON ORDER (Rust) — 3 WARNO 3x3-Scale (240x240 Square) Asymmetric Battlefields
//
// Designed around true European WARNO operational scale & genuine asymmetry:
//   - 240 x 240 square tiles (3,840 x 3,840 world px = 2.68x prior area!),
//     projecting to a full 2:1 widescreen landscape diamond (7,680 x 3,968 iso).
//   - ZERO West/East terrain mirroring! Each flank presents distinct tactical
//     problems (plateaus vs dense timber, asymmetric river bends, offset lakes,
//     diagonal airfield kill-zones vs canyon rivers) while synchronizing road
//     arrival tempo to contested mid-zones!
//   - ZERO rigid X/Y grid roads: sweeping diagonal autobahns, contour mountain
//     switchbacks, curved parkways & rural dirt tracks with mathematically
//     exact 90-degree perpendicular shallow rocky RIVER FORDS (`TERRAIN_FORD`)!
// ============================================================================

use crate::engine::state::SimState;
use crate::engine::types::*;

pub struct MapSpec {
    pub id: usize,
    pub code: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub sectors: [SectorDef; NUM_SECTORS],
    pub blue_entry: [(i32, i32); 3], // 3 reinforcement entry highways (West)
    pub red_entry: [(i32, i32); 3],  // 3 reinforcement entry highways (East)
}

/// Continuous world-space curved road / highway / country-ford-track spline (100% off-grid!).
/// Used identically by `build_map` (for exact tile speed/bridge/ford rasterization) AND
/// `render_continuous_iso_terrain` (for 2x hi-res curved asphalt, bridges, curbs & rocky fords!).
#[derive(Clone)]
pub struct RoadSpline {
    pub pts: Vec<(f32, f32)>,   // Dense Catmull-Rom polyline in world pixels
    pub half_w_px: f32,         // Half-width in world px (~17 highway, ~13 avenue, ~9.5 dirt/ford)
    pub is_dirt: bool,          // true = rutted mud/gravel rural lane; false = wet paved asphalt
    pub is_bridge_capable: bool,// true = spans deep water with a concrete parapet bridge
    pub is_ford_capable: bool,  // true = dips across deep water as a shallow rocky RIVER FORD!
}

/// Sample a silky-smooth Catmull-Rom spline through control waypoints given in tile coordinates.
fn sample_catmull_rom(ctrl_tiles: &[(f32, f32)], segs_per_span: usize) -> Vec<(f32, f32)> {
    let n = ctrl_tiles.len();
    if n < 2 { return Vec::new(); }
    let mut out = Vec::with_capacity((n - 1) * segs_per_span + 1);
    let get = |idx: isize| -> (f32, f32) {
        let clamped = idx.clamp(0, (n as isize) - 1) as usize;
        (ctrl_tiles[clamped].0 * (TILE_PX as f32) + 8.0, ctrl_tiles[clamped].1 * (TILE_PX as f32) + 8.0)
    };
    for i in 0..(n - 1) {
        let p0 = get(i as isize - 1);
        let p1 = get(i as isize);
        let p2 = get(i as isize + 1);
        let p3 = get(i as isize + 2);
        let steps = segs_per_span.max(2);
        for s in 0..steps {
            let t = (s as f32) / (steps as f32);
            let t2 = t * t;
            let t3 = t2 * t;
            let x = 0.5 * (
                (2.0 * p1.0)
                + (-p0.0 + p2.0) * t
                + (2.0 * p0.0 - 5.0 * p1.0 + 4.0 * p2.0 - p3.0) * t2
                + (-p0.0 + 3.0 * p1.0 - 3.0 * p2.0 + p3.0) * t3
            );
            let y = 0.5 * (
                (2.0 * p1.1)
                + (-p0.1 + p2.1) * t
                + (2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1) * t2
                + (-p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1) * t3
            );
            out.push((x.clamp(0.0, (WORLD_W_PX - 1) as f32), y.clamp(0.0, (WORLD_H_PX - 1) as f32)));
        }
    }
    out.push(get((n - 1) as isize));
    out
}

// ============================================================================
// Exact Analytic River Centerlines & 90-Degree Perpendicular Ford Generators!
// ============================================================================

/// Map 2 (`BLACKOUT AIRFIELD`) shared diagonal runway & cross-taxiway geometry (tiles: x0, y0, x1, y1, half_w_tiles).
/// Shared identically by `maps.rs` (tarmac + parcel exclusion), `landscape.rs` (aligned diagonal
/// centerline/threshold markings), `audit_maps.rs` & `tests/determinism.rs`!
pub const MAP2_RUNWAY_MAIN: (f32, f32, f32, f32, f32) = (58.0, 82.0, 172.0, 140.0, 10.0);
pub const MAP2_RUNWAY_CROSS: (f32, f32, f32, f32, f32) = (84.0, 128.0, 138.0, 86.0, 6.0);

#[inline]
pub fn dist_point_to_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len2 = (dx * dx + dy * dy).max(1e-6);
    let t = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
    (px - (ax + dx * t)).hypot(py - (ay + dy * t))
}

/// Map 0 (`FULDA SPRAWL`) asymmetric diagonal S-river: NE `(164, 0)` -> Center-West `(98, 122)` -> SW `(66, 239)`.
#[inline]
fn map0_river_x(y: f32) -> f32 {
    162.0 - (y * 94.0 / 240.0) - (y * 0.036 - 0.85).sin() * 14.0 + (y * 0.078).cos() * 4.5
}

/// Map 1 (`BLACK FOREST // DARK STREAM`) northern inlet river feeding NW Dark Forest Lake (`y = 0..56`).
#[inline]
fn map1_north_inlet_x(y: f32) -> f32 {
    108.0 - (y * 10.0 / 56.0) + (y * 0.08).sin() * 6.0
}

/// Map 1 (`BLACK FOREST // DARK STREAM`) southern outflow river draining SE Mill Pond (`y = 186..239`).
#[inline]
fn map1_south_outflow_x(y: f32) -> f32 {
    144.0 - ((y - 186.0) * 16.0 / 54.0) + ((y - 186.0) * 0.09).sin() * 5.0
}

/// Map 2 (`BLACKOUT AIRFIELD`) winding southern canyon river running W -> E (`x = 0..239`, `y ~ 166..204`).
#[inline]
fn map2_canyon_y(x: f32) -> f32 {
    174.0 + (x * 16.0 / 240.0) + (x * 0.038 - 0.6).sin() * 14.0 - (x * 0.085).cos() * 4.0
}

/// Compute 3 waypoints crossing a N->S river `x = f(y)` at an EXACT 90-degree perpendicular angle!
fn perp_ford_ns<F: Fn(f32) -> f32>(river_x: F, yc: f32, span: f32) -> [(f32, f32); 3] {
    let xc = river_x(yc);
    let dx_dy = (river_x(yc + 1.0) - river_x(yc - 1.0)) * 0.5;
    let len = (1.0 + dx_dy * dx_dy).sqrt();
    let nx = 1.0 / len;
    let ny = -dx_dy / len;
    [(xc - nx * span, yc - ny * span), (xc, yc), (xc + nx * span, yc + ny * span)]
}

/// Compute 3 waypoints crossing a W->E river `y = f(x)` at an EXACT 90-degree perpendicular angle!
fn perp_ford_ew<F: Fn(f32) -> f32>(river_y: F, xc: f32, span: f32) -> [(f32, f32); 3] {
    let yc = river_y(xc);
    let dy_dx = (river_y(xc + 1.0) - river_y(xc - 1.0)) * 0.5;
    let len = (1.0 + dy_dx * dy_dx).sqrt();
    let nx = -dy_dx / len;
    let ny = 1.0 / len;
    [(xc - nx * span, yc - ny * span), (xc, yc), (xc + nx * span, yc + ny * span)]
}

/// Handcrafted localized urban fighting-area archetypes (used identically by `build_map` for
/// exact cover/clearance tiles AND by `landscape.rs` + `doodads.rs` for 2x hi-res street markings,
/// parked car rows, shattered square monuments, stacked scrapyard containers & park walkways!).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FeatureKind {
    MainSquare, // Desolate brutalist civic square framed by key 3F overwatch towers!
    CarPark,    // Multi-row painted asphalt car park with abandoned vehicles & mid-range CQB cover!
    JunkYard,   // Gritty fenced industrial scrap / mech-breaker yard with containers & CQB maze!
    PocketPark, // Overgrown urban memorial park / green stepping-stone cover inside the city!
}

#[derive(Clone, Copy)]
pub struct UrbanFeature {
    pub kind: FeatureKind,
    pub x0: i32,
    pub y0: i32,
    pub w: i32,
    pub h: i32,
    pub along_x: bool, // Parking stall / container bay orientation
}

const MAP0_FEATURES: [UrbanFeature; 7] = [
    // 1. Bravo Desolate Civic Main Square (cleanly south of Main Autobahn y=111, framed by 3F spires!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 133, y0: 116, w: 10, h: 9, along_x: true },
    // 2. Riverbend West-Bank Transit Car Park (cleanly west of S-river x~116 & south of Autobahn y=123!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 88,  y0: 129, w: 12, h: 8, along_x: true },
    // 3. West-Bank Breaker Scrap & Junk Yard (cleanly north of Autobahn y=128!)
    UrbanFeature { kind: FeatureKind::JunkYard,   x0: 60,  y0: 109, w: 13, h: 11, along_x: false },
    // 4. East Railhead Salvage & Container Junk Yard (south of Charlie Autobahn y=108!)
    UrbanFeature { kind: FeatureKind::JunkYard,   x0: 183, y0: 122, w: 13, h: 10, along_x: true },
    // 5. Alpha Depot Motor Pool Car Park (north of Alpha Autobahn y=134!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 24,  y0: 114, w: 11, h: 8, along_x: true },
    // 6. Charlie Railhead Commuter Car Park (north of Charlie Hwy y=108!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 196, y0: 89,  w: 11, h: 8, along_x: true },
    // 7. Bravo East Memorial Pocket Park (east of East Cross-Street x=147!)
    UrbanFeature { kind: FeatureKind::PocketPark, x0: 151, y0: 118, w: 8,  h: 7, along_x: true },
];

const MAP1_FEATURES: [UrbanFeature; 7] = [
    // 1. Alpha West Sawmill Main Square (cleanly north of West Sawmill Hwy y=166!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 41,  y0: 152, w: 10, h: 8, along_x: true },
    // 2. Charlie Forest Outpost Main Square (cleanly north of NE Hwy y=76!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 191, y0: 60,  w: 10, h: 8, along_x: true },
    // 3. Darkwood Hub Central Market Square (cleanly north of Central Timber Hwy y=120!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 127, y0: 104, w: 10, h: 8, along_x: true },
    // 4. Darkwood Timber Mill Car Park (cleanly south of Hwy #0, east of Spine #5, north of Side-Street #13!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 125, y0: 124, w: 11, h: 7, along_x: true },
    // 5. South Quarry Sawmill & Logging Junk Yard (cleanly north of S Shore Hwy y=198!)
    UrbanFeature { kind: FeatureKind::JunkYard,   x0: 92,  y0: 183, w: 12, h: 10, along_x: true },
    // 6. North Timber Dam Salvage Yard (cleanly south of North Ford #6 & north of N Shore Hwy y=38!)
    UrbanFeature { kind: FeatureKind::JunkYard,   x0: 124, y0: 25,  w: 11, h: 8, along_x: true },
    // 7. West Sawmill Memorial Clearing Park (cleanly west of West Arterial x=38!)
    UrbanFeature { kind: FeatureKind::PocketPark, x0: 22,  y0: 174, w: 8,  h: 7, along_x: true },
];

const MAP2_FEATURES: [UrbanFeature; 6] = [
    // 1. Airbase Terminal Car Park (cleanly south of Main Runway & north of South Perimeter Hwy #0!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 94,  y0: 138, w: 13, h: 8, along_x: true },
    // 2. West Hangar Operations Parade Square (cleanly east of West Connector #3 & south of Hwy #0!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 32,  y0: 110, w: 10, h: 8, along_x: true },
    // 3. Eastern Airbase Boneyard & Mech Scrap Junk Yard (cleanly NE of Main Runway & west of NE Loop #7!)
    UrbanFeature { kind: FeatureKind::JunkYard,   x0: 156, y0: 90,  w: 13, h: 9, along_x: true },
    // 4. East Radar Base Motor Pool Car Park (cleanly south of East Hwy #0 & east of East Service Rd #4!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 210, y0: 152, w: 11, h: 8, along_x: true },
    // 5. North Fuel Village Market Square (cleanly north of North Timber Hwy y=46!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 134, y0: 30,  w: 10, h: 8, along_x: true },
    // 6. South Canyon Bridgehead Scrap & Salvage Yard (cleanly south of Canyon River & north of S Rim Hwy #2!)
    UrbanFeature { kind: FeatureKind::JunkYard,   x0: 94,  y0: 194, w: 11, h: 8, along_x: false },
];

pub fn map_urban_features(map_id: i32) -> &'static [UrbanFeature] {
    match (map_id as usize) % NUM_MAPS {
        0 => &MAP0_FEATURES,
        1 => &MAP1_FEATURES,
        _ => &MAP2_FEATURES,
    }
}

/// Single source of truth for an oriented European/WARNO agricultural field parcel!
/// Shared identically by `maps.rs` (stamping `TERRAIN_HYDRO_FARM`, exact aligned rotated boundary
/// hedgerow tree-lines & corner farmsteads) AND by `landscape.rs` (rendering sub-pixel aligned
/// crop edges, earthen headlands & crop furrows strictly parallel to each field's own hedgerows!).
/// Different farm clusters use distinct natural compass angles so fields NEVER share one uniform grid!
#[derive(Clone, Copy)]
pub struct FarmParcel {
    pub cx: f32,
    pub cy: f32,
    pub hw: f32,
    pub hh: f32,
    pub cos_a: f32,
    pub sin_a: f32,
    pub crop_style: u8,
    pub hedge_mask: u8,
    pub is_crop: bool,
    pub farmstead: bool,
    pub salt: u32,
}

fn push_oriented_farm_cluster(
    out: &mut Vec<FarmParcel>,
    origin_tx: f32,
    origin_ty: f32,
    angle_deg: f32,
    col_widths_tiles: &[f32],
    row_heights_tiles: &[f32],
    salt: u32,
) {
    let rad = angle_deg * (std::f32::consts::PI / 180.0);
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let ox = origin_tx * (TILE_PX as f32);
    let oy = origin_ty * (TILE_PX as f32);

    let mut v_cursor = 0.0f32;
    for (r, &rh_t) in row_heights_tiles.iter().enumerate() {
        let rh = rh_t * (TILE_PX as f32);
        let hh = rh * 0.5;
        let vc = v_cursor + hh;
        let mut u_cursor = 0.0f32;
        for (c, &cw_t) in col_widths_tiles.iter().enumerate() {
            let cw = cw_t * (TILE_PX as f32);
            let hw = cw * 0.5;
            let uc = u_cursor + hw;

            let cx = ox + uc * cos_a - vc * sin_a;
            let cy = oy + uc * sin_a + vc * cos_a;
            let ph = det_hash(
                (c as i32) * 19 + (origin_tx as i32),
                (r as i32) * 23 + (origin_ty as i32),
                salt,
            );
            let is_crop = (ph % 100) < 74;
            let crop_style = (((ph >> 4) % 6) as u8) | ((((ph >> 11) & 1) as u8) << 4);
            // Hedgerows along parcel edges (~78% N/W internal boundaries + outer rim edges!)
            let mut hedge_mask = 0u8;
            if ((ph >> 2) % 100) < 78 { hedge_mask |= 1; } // North (-V)
            if r + 1 == row_heights_tiles.len() && ((ph >> 5) % 100) < 62 { hedge_mask |= 2; } // Outer South (+V)
            if ((ph >> 8) % 100) < 76 { hedge_mask |= 4; } // West (-U)
            if c + 1 == col_widths_tiles.len() && ((ph >> 12) % 100) < 62 { hedge_mask |= 8; } // Outer East (+U)
            let farmstead = ((ph >> 15) % 5) == 0;

            out.push(FarmParcel {
                cx,
                cy,
                hw,
                hh,
                cos_a,
                sin_a,
                crop_style,
                hedge_mask,
                is_crop,
                farmstead,
                salt: salt.wrapping_add((r as u32) * 31 + (c as u32) * 17),
            });
            u_cursor += cw;
        }
        v_cursor += rh;
    }
}

/// Exact analytic water test (matching carved rivers & organic lakes with a safety margin in tiles)
/// so farm parcel sanitization guarantees ZERO rivers/lakes ever slice through agricultural fields!
fn is_analytic_water(map_id: i32, tx: i32, ty: i32, margin_tiles: i32) -> bool {
    let m = margin_tiles.max(0);
    match (map_id as usize) % NUM_MAPS {
        0 => {
            let cx = map0_river_x(ty as f32).round() as i32;
            let hw = if ty > 170 { 3 } else { 2 };
            (tx - cx).abs() <= hw + m
        }
        1 => {
            if ty >= 0 && ty < 56 + m {
                let cx = map1_north_inlet_x((ty.clamp(0, 55)) as f32).round() as i32;
                if (tx - cx).abs() <= 2 + m {
                    return true;
                }
            }
            if ty >= 186 - m && ty < MAP_H as i32 {
                let cx = map1_south_outflow_x((ty.clamp(186, MAP_H as i32 - 1)) as f32).round() as i32;
                if (tx - cx).abs() <= 2 + m {
                    return true;
                }
            }
            // Exact organic lake checks matching `build_black_forest` (expanded by `m` tiles)
            let in_lake = |cx: i32, cy: i32, rx: i32, ry: i32, salt: u32| -> bool {
                let erx = rx + m;
                let ery = ry + m;
                let dx = tx - cx;
                let dy = ty - cy;
                if dx.abs() > erx + 7 || dy.abs() > ery + 7 {
                    return false;
                }
                let ph = (salt as f32) * 0.89;
                let wob = (((tx as f32 * 0.095 + ph).sin() * (ty as f32 * 0.11 - ph).cos() * 28.0)
                    + ((tx as f32 * 0.19 + ty as f32 * 0.14).sin() * 14.0)) as i32;
                let norm = (dx * dx * 100) / (erx * erx).max(1) + (dy * dy * 100) / (ery * ery).max(1) + wob;
                norm <= 104
            };
            in_lake(86, 70, 23, 18, 13) || in_lake(154, 174, 24, 18, 37)
        }
        _ => {
            let cy = map2_canyon_y(tx as f32).round() as i32;
            let hh = if tx > 140 { 3 } else { 2 };
            (ty - cy).abs() <= hh + m
        }
    }
}

/// Exact Oriented-Bounding-Box overlap check (Separating Axis Theorem on both parcels' axes!)
/// so two differently angled agricultural field clusters NEVER overlap each other!
fn farm_parcels_overlap(a: &FarmParcel, b: &FarmParcel, pad_px: f32) -> bool {
    let ext_ax = a.hw * a.cos_a.abs() + a.hh * a.sin_a.abs();
    let ext_ay = a.hw * a.sin_a.abs() + a.hh * a.cos_a.abs();
    let ext_bx = b.hw * b.cos_a.abs() + b.hh * b.sin_a.abs();
    let ext_by = b.hw * b.sin_a.abs() + b.hh * b.cos_a.abs();
    if (a.cx - b.cx).abs() > ext_ax + ext_bx + pad_px
        || (a.cy - b.cy).abs() > ext_ay + ext_by + pad_px
    {
        return false;
    }
    let dx = b.cx - a.cx;
    let dy = b.cy - a.cy;
    let axes = [
        (a.cos_a, a.sin_a),
        (-a.sin_a, a.cos_a),
        (b.cos_a, b.sin_a),
        (-b.sin_a, b.cos_a),
    ];
    for &(ux, uy) in &axes {
        let dist = (dx * ux + dy * uy).abs();
        let proj_a = a.hw * (a.cos_a * ux + a.sin_a * uy).abs()
            + a.hh * (-a.sin_a * ux + a.cos_a * uy).abs();
        let proj_b = b.hw * (b.cos_a * ux + b.sin_a * uy).abs()
            + b.hh * (-b.sin_a * ux + b.cos_a * uy).abs();
        if dist >= proj_a + proj_b + pad_px {
            return false;
        }
    }
    true
}

/// Filter candidate `FarmParcel`s so ZERO roads, ZERO rivers/lakes, ZERO urban features,
/// ZERO Map 2 airstrip tarmacs, and ZERO overlapping differently-angled farm clusters ever collide!
fn sanitize_farm_parcels(map_id: i32, candidates: Vec<FarmParcel>) -> Vec<FarmParcel> {
    let splines = map_road_splines(map_id);
    let feats = map_urban_features(map_id);
    let mut kept: Vec<FarmParcel> = Vec::with_capacity(candidates.len());

    'cand: for p in candidates {
        // 1. Keep all 4 rotated corners safely inside the playable theater border
        let corners = [
            (-p.hw, -p.hh),
            ( p.hw, -p.hh),
            ( p.hw,  p.hh),
            (-p.hw,  p.hh),
        ];
        for &(lu, lv) in &corners {
            let wx = p.cx + lu * p.cos_a - lv * p.sin_a;
            let wy = p.cy + lu * p.sin_a + lv * p.cos_a;
            if wx < 56.0 || wy < 56.0 || wx > (WORLD_W_PX as f32 - 56.0) || wy > (WORLD_H_PX as f32 - 56.0) {
                continue 'cand;
            }
        }

        // 2. Reject any parcel hit or encroached by ANY road spline (paved or dirt!)
        let rad = p.hw.hypot(p.hh) + 32.0;
        let rad2 = rad * rad;
        for sp in &splines {
            let pad_u = p.hw + sp.half_w_px * 0.35;
            let pad_v = p.hh + sp.half_w_px * 0.35;
            for &(px, py) in &sp.pts {
                let dx = px - p.cx;
                let dy = py - p.cy;
                if dx * dx + dy * dy > rad2 {
                    continue;
                }
                let lu = dx * p.cos_a + dy * p.sin_a;
                let lv = -dx * p.sin_a + dy * p.cos_a;
                if lu.abs() <= pad_u && lv.abs() <= pad_v {
                    continue 'cand;
                }
            }
        }

        // 3. Reject any parcel overlapping an UrbanFeature (MainSquare, CarPark, JunkYard, PocketPark)
        for f in feats {
            let fcx = ((f.x0 as f32) + (f.w as f32) * 0.5) * (TILE_PX as f32);
            let fcy = ((f.y0 as f32) + (f.h as f32) * 0.5) * (TILE_PX as f32);
            let fhw = (f.w as f32) * 8.0 + 20.0;
            let fhh = (f.h as f32) * 8.0 + 20.0;
            let f_box = FarmParcel {
                cx: fcx, cy: fcy, hw: fhw, hh: fhh,
                cos_a: 1.0, sin_a: 0.0, crop_style: 0, hedge_mask: 0,
                is_crop: false, farmstead: false, salt: 0,
            };
            if farm_parcels_overlap(&p, &f_box, 0.0) {
                continue 'cand;
            }
        }

        // 4. Reject any parcel overlapping analytic river/lake OR Map 2's diagonal airstrip!
        for sy in -3..=3 {
            let fv = (sy as f32) / 3.0;
            for sx in -3..=3 {
                let fu = (sx as f32) / 3.0;
                let lu = fu * p.hw;
                let lv = fv * p.hh;
                let wx = p.cx + lu * p.cos_a - lv * p.sin_a;
                let wy = p.cy + lu * p.sin_a + lv * p.cos_a;
                let tx = (wx / (TILE_PX as f32)).floor() as i32;
                let ty = (wy / (TILE_PX as f32)).floor() as i32;
                if is_analytic_water(map_id, tx, ty, 2) {
                    continue 'cand;
                }
                if (map_id as usize) % NUM_MAPS == 2 {
                    let (ax, ay, bx, by, rhw) = MAP2_RUNWAY_MAIN;
                    let (cx0, cy0, cx1, cy1, chw) = MAP2_RUNWAY_CROSS;
                    let d_main = dist_point_to_seg(wx, wy, ax * 16.0, ay * 16.0, bx * 16.0, by * 16.0);
                    let d_cross = dist_point_to_seg(wx, wy, cx0 * 16.0, cy0 * 16.0, cx1 * 16.0, cy1 * 16.0);
                    if d_main <= (rhw + 3.0) * 16.0 || d_cross <= (chw + 3.0) * 16.0 {
                        continue 'cand;
                    }
                }
            }
        }

        // 5. Reject any parcel overlapping an already-kept parcel from another angled cluster!
        //    (Adjacent parcels in the SAME cluster touch edge-to-edge -> use `-4.0` px tolerance so
        //     same-cluster neighbors stay snug while cross-cluster overlaps are cleanly rejected!)
        for prev in &kept {
            let same_angle = (prev.cos_a - p.cos_a).abs() < 1e-3 && (prev.sin_a - p.sin_a).abs() < 1e-3;
            let pad = if same_angle { -4.0 } else { 4.0 };
            if farm_parcels_overlap(&p, prev, pad) {
                continue 'cand;
            }
        }

        kept.push(p);
    }

    kept
}

/// Varied-orientation European/WARNO agricultural field clusters for every map!
/// Automatically sanitized so ZERO roads, rivers, lakes, airstrips, urban squares or angled
/// clusters ever intersect or overlap!
pub fn map_farm_parcels(map_id: i32) -> Vec<FarmParcel> {
    let mut out = Vec::with_capacity(96);
    match (map_id as usize) % NUM_MAPS {
        0 => {
            // Far-NW Corner Fields (+14 deg above Dirt #10 & +6 deg strip between Dirt #10 and Hwy #1)
            push_oriented_farm_cluster(&mut out, 10.0, 5.0,  14.0, &[14.0, 15.0, 14.0, 15.0, 14.0], &[10.0], 804);
            push_oriented_farm_cluster(&mut out, 8.0,  26.0,  6.0, &[14.0, 13.0, 15.0, 13.0, 14.0], &[13.0], 806);
            // West-of-Connector Open Valley Fields (-12 deg west of Hwy #3)
            push_oriented_farm_cluster(&mut out, 6.0,  60.0, -12.0, &[12.0, 11.0], &[13.0, 12.0, 13.0], 807);
            // Mid-NW Pocket North of North Ford #6 (-8 deg) & Between North/Mid Fords (+11 deg)
            push_oriented_farm_cluster(&mut out, 44.0, 52.0,  -8.0, &[14.0, 15.0, 14.0, 13.0], &[14.0], 801);
            push_oriented_farm_cluster(&mut out, 46.0, 78.0,  11.0, &[14.0, 15.0, 13.0, 13.0], &[13.0], 808);
            // North-Central Kestrel Approach Pocket (+9 deg north of Hwy #1)
            push_oriented_farm_cluster(&mut out, 84.0, 26.0,   9.0, &[14.0, 14.0], &[12.0], 805);
            // Mid-NE Riverbend Fields (+22 deg inside upper river bend & -19 deg east of East Ring #4!)
            push_oriented_farm_cluster(&mut out, 134.0, 50.0,  22.0, &[14.0, 13.0], &[13.0], 802);
            push_oriented_farm_cluster(&mut out, 176.0, 48.0, -19.0, &[15.0, 15.0, 14.0], &[13.0, 12.0], 809);
            // SW Hydro-Valley Fields (distinct natural angles framing highways & lower S-river!)
            push_oriented_farm_cluster(&mut out, 10.0, 146.0,  18.0, &[14.0, 13.0], &[13.0, 13.0], 810);
            push_oriented_farm_cluster(&mut out, 52.0, 138.0, -16.0, &[14.0, 14.0, 13.0], &[13.0], 811);
            push_oriented_farm_cluster(&mut out, 54.0, 166.0, -14.0, &[14.0, 15.0, 14.0], &[13.0], 803);
            // South-of-South-Highway Terrace Fields (+12 deg west of river, -21 deg east of river!)
            push_oriented_farm_cluster(&mut out, 14.0, 204.0,  12.0, &[14.0, 15.0, 14.0], &[13.0, 13.0], 812);
            push_oriented_farm_cluster(&mut out, 88.0, 202.0, -21.0, &[15.0, 15.0, 14.0], &[13.0, 12.0], 813);
        }
        1 => {
            // West-NW Forest Clearings (+15 deg west of arterial, +19 deg / -18 deg east of arterial!)
            push_oriented_farm_cluster(&mut out, 6.0,  50.0,  15.0, &[12.0, 12.0], &[12.0, 12.0], 1701);
            push_oriented_farm_cluster(&mut out, 6.0,  86.0, -12.0, &[13.0, 12.0], &[12.0, 11.0], 1703);
            push_oriented_farm_cluster(&mut out, 42.0, 44.0,  19.0, &[13.0, 12.0], &[12.0, 12.0], 1704);
            push_oriented_farm_cluster(&mut out, 42.0, 84.0, -18.0, &[13.0, 13.0, 12.0], &[12.0, 12.0], 1705);
            // East-Central Clearing Plots (-23 deg & +16 deg cleanly inside the open meadow pocket!)
            push_oriented_farm_cluster(&mut out, 146.0, 50.0, -23.0, &[13.0, 14.0, 13.0], &[13.0, 12.0], 1702);
            push_oriented_farm_cluster(&mut out, 152.0, 74.0,  14.0, &[14.0, 14.0, 13.0], &[13.0, 12.0], 1706);
            // Far-East Pine Outpost Meadow Clearings (-15 deg south of Charlie Hwy #0!)
            push_oriented_farm_cluster(&mut out, 210.0, 76.0, -15.0, &[13.0, 12.0], &[13.0, 13.0], 1708);
            // SW Sawmill Meadow Clearing (+24 deg)
            push_oriented_farm_cluster(&mut out, 60.0, 162.0,  24.0, &[13.0, 13.0], &[12.0], 1707);
        }
        _ => {
            // NW Perimeter Fields (+19 deg north of North Hwy #1, +16 deg west of West Connector #3!)
            push_oriented_farm_cluster(&mut out, 6.0,   8.0,  19.0, &[14.0, 14.0, 13.0], &[13.0, 12.0], 2604);
            push_oriented_farm_cluster(&mut out, 4.0,  52.0,  16.0, &[12.0], &[14.0, 13.0, 13.0], 2605);
            push_oriented_farm_cluster(&mut out, 4.0, 110.0,  -8.0, &[12.0], &[13.0, 13.0, 13.0], 2603);
            // North Airbase Approach Fields (+26 deg parallel to the diagonal runway!)
            push_oriented_farm_cluster(&mut out, 74.0, 48.0,  26.0, &[14.0, 14.0, 14.0], &[13.0], 2606);
            // Mid-West & South-Runway Approach Fields (+14 deg & -11 deg north of Canyon River!)
            push_oriented_farm_cluster(&mut out, 32.0, 134.0,  14.0, &[13.0, 13.0, 13.0], &[13.0, 13.0], 2607);
            push_oriented_farm_cluster(&mut out, 82.0, 160.0, -11.0, &[13.0, 13.0, 12.0], &[12.0], 2608);
            // SW & South-Central Canyon Terrace Farmland (sweeping between Canyon River & South Rim Hwy #2!)
            push_oriented_farm_cluster(&mut out, 40.0, 194.0,  15.0, &[14.0, 13.0], &[11.0], 2601);
            push_oriented_farm_cluster(&mut out, 130.0, 180.0, -17.0, &[13.0, 13.0], &[12.0, 12.0], 2602);
            push_oriented_farm_cluster(&mut out, 154.0, 182.0,  22.0, &[12.0, 12.0], &[12.0, 12.0], 2609);
            // Far-South Rim Fields (south of South Rim Hwy #2!)
            push_oriented_farm_cluster(&mut out, 14.0, 214.0,  14.0, &[15.0, 14.0, 15.0, 14.0], &[11.0], 2610);
            push_oriented_farm_cluster(&mut out, 132.0, 218.0, -15.0, &[15.0, 14.0, 15.0, 14.0], &[12.0], 2611);
        }
    }
    sanitize_farm_parcels(map_id, out)
}

/// Completely asymmetric off-grid curved highway, urban collector street & 90-deg river-ford networks!
pub fn map_road_splines(map_id: i32) -> Vec<RoadSpline> {
    let hwy = |ctrl: &[(f32, f32)], half_w_px: f32, bridge: bool| RoadSpline {
        pts: sample_catmull_rom(ctrl, 18),
        half_w_px,
        is_dirt: false,
        is_bridge_capable: bridge,
        is_ford_capable: false,
    };
    let dirt = |ctrl: &[(f32, f32)], half_w_px: f32, ford: bool| RoadSpline {
        pts: sample_catmull_rom(ctrl, 18),
        half_w_px,
        is_dirt: true,
        is_bridge_capable: false,
        is_ford_capable: ford,
    };

    match (map_id as usize) % NUM_MAPS {
        0 => {
            // Exact 90-deg perpendicular river fords along Map 0's sweeping asymmetric NE->SW river!
            let f_north = perp_ford_ns(map0_river_x, 70.0, 9.0);
            let f_mid   = perp_ford_ns(map0_river_x, 100.0, 9.0);
            let f_south = perp_ford_ns(map0_river_x, 158.0, 9.0);
            vec![
                // 1. Main Cross-Theater Autobahn: skirts NORTH of Bravo Main Square (y=111) — NEVER cuts across square!
                hwy(&[
                    (0.0, 138.0), (22.0, 134.0), (42.0, 134.0), (68.0, 128.0), (96.0, 122.0),
                    (112.0, 117.0), (126.0, 111.0), (149.0, 111.0), (176.0, 111.0), (198.0, 108.0), (239.0, 106.0),
                ], 17.0, true),
                // 2. Sweeping North Kestrel Fields Highway (crosses upper river bridge -> NE!)
                hwy(&[
                    (0.0, 48.0), (26.0, 56.0), (54.0, 48.0), (80.0, 42.0), (108.0, 46.0),
                    (134.0, 42.0), (154.0, 46.0), (184.0, 38.0), (212.0, 46.0), (239.0, 42.0),
                ], 15.0, true),
                // 3. Southern Riverbend -> Blackwood Timber Highway (crosses lower river bridge -> SE forest!)
                hwy(&[
                    (0.0, 200.0), (28.0, 194.0), (58.0, 190.0), (82.0, 188.0), (114.0, 196.0),
                    (144.0, 194.0), (174.0, 184.0), (206.0, 196.0), (239.0, 192.0),
                ], 15.0, true),
                // 4. West-Side Diagonal Connector: Alpha Depot -> Kestrel & SW Foundry
                hwy(&[
                    (26.0, 56.0), (36.0, 90.0), (42.0, 134.0), (48.0, 166.0), (58.0, 190.0),
                ], 13.5, false),
                // 5. East-Side Asymmetric Ring Boulevard: NE -> Bravo East -> Blackwood!
                hwy(&[
                    (184.0, 38.0), (168.0, 74.0), (164.0, 111.0), (166.0, 158.0), (174.0, 184.0),
                ], 13.5, false),
                // 6. Central North-South Spine: frames WEST side of Bravo Main Square & EAST side of Car Park!
                hwy(&[
                    (108.0, 46.0), (118.0, 78.0), (126.0, 111.0), (126.0, 141.0), (134.0, 168.0), (144.0, 194.0),
                ], 13.0, true),
                // 6. Country Dirt Track -> NORTH PERPENDICULAR ROCKY RIVER FORD (y~70, West Connector #3 -> East Edge!)
                dirt(&[
                    (31.0, 74.0), (64.0, 74.0), (96.0, 74.0), f_north[0], f_north[1], f_north[2],
                    (168.0, 74.0), (198.0, 82.0), (239.0, 82.0),
                ], 9.5, true),
                // 7. Country Dirt Track -> MID PERPENDICULAR ROCKY RIVER FORD (y~100, West Connector #3 -> East Ring #4!)
                dirt(&[
                    (37.5, 100.0), (58.0, 100.0), (84.0, 96.0), f_mid[0], f_mid[1], f_mid[2],
                    (126.0, 102.0), (150.0, 94.0), (166.0, 92.0),
                ], 9.5, true),
                // 8. Country Farm Track -> SOUTH PERPENDICULAR ROCKY RIVER FORD (y~158, #3 -> #5 -> East Ring #4!)
                dirt(&[
                    (48.0, 166.0), (80.0, 158.0), f_south[0], f_south[1], f_south[2],
                    (134.0, 166.0), (150.0, 164.0), (166.0, 158.0),
                ], 9.5, true),
                // 9-11. Forest Logging Lanes & NW Farm Track (all cleanly terminated at roads/edges, cutting through woods!)
                dirt(&[(144.0, 194.0), (168.0, 214.0), (202.0, 222.0), (224.0, 208.0), (239.0, 192.0)], 8.5, false),
                dirt(&[(0.0, 20.0), (48.0, 22.0), (82.0, 18.0), (102.0, 28.0), (108.0, 46.0)], 8.5, false),
                dirt(&[(166.0, 142.0), (188.0, 140.0), (212.0, 148.0), (228.0, 166.0), (239.0, 174.0)], 8.5, false),
                // 12-16. Inner-City Boulevards & Collectors (every end cleanly joined to bounding highways!)
                hwy(&[(126.0, 103.5), (147.0, 103.5), (165.0, 105.0)], 10.0, false), // Bravo North Side-Street (#5 -> #4)
                hwy(&[(126.0, 141.0), (147.0, 140.0), (165.0, 134.0)], 10.0, false), // Bravo South Ave (#5 -> #4)
                hwy(&[(147.0, 103.5), (147.0, 120.0), (147.0, 140.0)], 10.0, false), // Bravo East Square Blvd (#12 -> #13)
                hwy(&[(22.0, 134.0), (26.0, 126.0), (41.0, 126.0), (56.0, 130.0)], 10.0, false),    // Alpha Collector (#0 -> #3 -> #0)
                hwy(&[(166.0, 97.0), (186.0, 100.0), (204.0, 102.0), (222.0, 107.0)], 10.0, false), // Charlie Collector (#4 -> #0)
                // 17-19. Narrow Paved CarPark Access Driveways (connecting every CarPark directly to its street!)
                hwy(&[(94.0, 122.2), (94.0, 127.9)], 9.0, false),   // West-Bank CarPark (#0 -> CarPark N entrance)
                hwy(&[(29.5, 126.0), (29.5, 122.8)], 9.0, false),   // Alpha CarPark (#15 -> CarPark S entrance)
                hwy(&[(201.5, 101.8), (201.5, 97.8)], 9.0, false),  // Charlie CarPark (#16 -> CarPark S entrance)
            ]
        }
        1 => {
            // Exact 90-deg perpendicular fords across Map 1's asymmetric Northern Inlet & Southern Outflow!
            let f_inlet   = perp_ford_ns(map1_north_inlet_x, 22.0, 9.0);
            let f_outflow = perp_ford_ns(map1_south_outflow_x, 220.0, 9.0);
            vec![
                // 0. Grand SW -> NE Diagonal Timber Highway: skirts SOUTH of Darkwood Square (y=120) & NORTH of Car Park!
                hwy(&[
                    (0.0, 176.0), (24.0, 168.0), (42.0, 166.0), (74.0, 150.0), (102.0, 134.0),
                    (124.0, 120.0), (152.0, 108.0), (176.0, 92.0), (198.0, 76.0), (239.0, 68.0),
                ], 16.5, true),
                // 1. North Shore Timber Dam Highway
                hwy(&[
                    (0.0, 48.0), (32.0, 40.0), (66.0, 34.0), (104.0, 38.0), (136.0, 38.0),
                    (168.0, 44.0), (198.0, 56.0), (239.0, 48.0),
                ], 14.5, true),
                // 2. South Shore Quarry & Sawmill Highway
                hwy(&[
                    (0.0, 206.0), (34.0, 198.0), (72.0, 196.0), (108.0, 198.0), (144.0, 204.0),
                    (180.0, 206.0), (212.0, 194.0), (239.0, 190.0),
                ], 14.5, true),
                // 3. West Forest Logging Arterial (cleanly west of Alpha Main Square x=41!)
                hwy(&[
                    (32.0, 40.0), (36.0, 84.0), (36.0, 126.0), (36.0, 166.0), (44.0, 198.0),
                ], 13.5, false),
                // 4. East Pine Outpost Highway (#1 -> #2, cleanly east of Charlie Square x=191..201!)
                hwy(&[
                    (205.0, 54.5), (205.0, 76.0), (206.0, 118.0), (202.0, 158.0), (196.0, 200.0),
                ], 13.5, false),
                // 5. Central Timber Causeway (#1 -> #2, cleanly skirts WEST of Darkwood Square!)
                hwy(&[
                    (136.0, 38.0), (138.0, 66.0), (121.0, 96.0), (121.0, 120.0), (106.0, 160.0), (108.0, 198.0),
                ], 13.0, true),
                // 6. Far-North Forest Track -> PERPENDICULAR INLET ROCKY FORD (#1 -> NE woods -> #1!)
                dirt(&[
                    (66.0, 34.0), (78.0, 19.0), f_inlet[0], f_inlet[1], f_inlet[2],
                    (138.0, 16.0), (170.0, 22.0), (182.0, 49.0),
                ], 9.5, true),
                // 7. Far-South Quarry Smuggler Track -> PERPENDICULAR OUTFLOW ROCKY FORD (#2 -> S woods -> #2!)
                dirt(&[
                    (72.0, 196.0), (80.0, 222.0), (108.0, 220.0), f_outflow[0], f_outflow[1], f_outflow[2],
                    (172.0, 222.0), (204.0, 214.0), (212.0, 194.0),
                ], 9.5, true),
                // 8-11. Deep-Forest Logging Corridors (cutting cleanly through old-growth woods, edge/road terminated!)
                dirt(&[(0.0, 116.0), (26.0, 118.0), (54.0, 112.0), (86.0, 118.0), (102.0, 134.0)], 9.0, false),
                dirt(&[(152.0, 108.0), (176.0, 120.0), (206.0, 118.0), (239.0, 126.0)], 9.0, false),
                dirt(&[(0.0, 82.0), (36.0, 82.0), (48.0, 82.0), (56.0, 112.0)], 8.5, false),
                dirt(&[(176.0, 120.0), (172.0, 146.0), (202.0, 158.0), (239.0, 164.0)], 8.5, false),
                // 12-14. Clean Village Side-Streets (every end cleanly joined to bounding highways!)
                hwy(&[(36.0, 147.0), (54.0, 147.0), (72.0, 151.0)], 10.0, false),
                hwy(&[(102.0, 134.0), (112.0, 140.0), (130.0, 140.0), (146.0, 126.0), (152.0, 108.0)], 10.0, false),
                hwy(&[(184.0, 51.0), (194.0, 56.0), (205.0, 56.0), (224.0, 71.0)], 10.0, false),
                // 15. Darkwood CarPark Access Driveway (#13 -> CarPark S entrance!)
                hwy(&[(130.5, 139.6), (130.5, 131.8)], 9.0, false),
            ]
        }
        _ => {
            // Exact 90-deg perpendicular fords across Map 2's winding W->E Southern Canyon River!
            let f_west = perp_ford_ew(map2_canyon_y, 76.0, 9.0);
            let f_mid  = perp_ford_ew(map2_canyon_y, 138.0, 8.0);
            let f_east = perp_ford_ew(map2_canyon_y, 180.0, 9.0);
            vec![
                // 0. South Airbase Perimeter Expressway: sweeps cleanly AROUND the south rim of the diagonal runway!
                hwy(&[
                    (0.0, 100.0), (24.0, 102.0), (44.0, 102.0), (56.0, 132.0), (84.0, 152.0),
                    (122.0, 156.0), (174.0, 156.0), (200.0, 142.0), (239.0, 146.0),
                ], 17.0, false),
                // 1. North Timber & Fuel Depot Perimeter Highway (skirts northern hangars -> NE woods!)
                hwy(&[
                    (0.0, 46.0), (36.0, 42.0), (74.0, 38.0), (112.0, 44.0), (138.0, 46.0),
                    (174.0, 50.0), (208.0, 44.0), (239.0, 48.0),
                ], 15.0, false),
                // 2. Southern Canyon Rim Highway (stays cleanly south of canyon river across the entire theater!)
                hwy(&[
                    (0.0, 198.0), (36.0, 208.0), (76.0, 212.0), (126.0, 212.0),
                    (168.0, 214.0), (204.0, 216.0), (239.0, 216.0),
                ], 14.5, true),
                // 3. West Cross-Base Connector (single clean canyon bridge, cleanly west of runway & MainSquare!)
                hwy(&[
                    (36.0, 42.0), (26.0, 74.0), (24.0, 102.0), (26.0, 148.0), (32.0, 180.0), (36.0, 208.0),
                ], 13.5, true),
                // 4. East Radar Service Road (single clean canyon bridge, cleanly east of runway & west of CarPark!)
                hwy(&[
                    (208.0, 44.0), (204.0, 92.0), (200.0, 142.0), (204.0, 178.0), (204.0, 216.0),
                ], 13.5, true),
                // 5. Central Canyon Bridge Connector (South Airbase Perimeter -> single clean canyon bridge -> South Town!)
                hwy(&[
                    (122.0, 156.0), (124.0, 174.0), (126.0, 212.0),
                ], 13.0, true),
                // 6. NW Airfield Perimeter Loop (North Hwy -> West Hangar Perimeter, zero runway overlap!)
                hwy(&[
                    (74.0, 38.0), (48.0, 56.0), (42.0, 80.0), (44.0, 102.0),
                ], 12.5, false),
                // 7. NE Airfield Perimeter Loop (North Hwy -> East Radar Perimeter, zero runway overlap!)
                hwy(&[
                    (174.0, 50.0), (188.0, 92.0), (200.0, 142.0),
                ], 12.5, false),
                // 8-10. Three Dead-Perpendicular Rocky Canyon River Fords (W ~76, Mid ~138, E ~180!)
                dirt(&[
                    (82.0, 151.5), f_west[0], f_west[1], f_west[2], (76.0, 212.0),
                ], 9.5, true),
                dirt(&[
                    (138.0, 156.0), f_mid[0], f_mid[1], f_mid[2], (140.0, 213.0),
                ], 9.5, true),
                dirt(&[
                    (180.0, 156.0), f_east[0], f_east[1], f_east[2], (182.0, 215.0),
                ], 9.5, true),
                // 11-12. NE Forest Logging Track (cuts RIGHT THROUGH NE Pine Forest to East edge!) & SW Farm Lane
                dirt(&[(174.0, 50.0), (194.0, 26.0), (222.0, 30.0), (239.0, 34.0)], 8.5, false),
                dirt(&[(0.0, 226.0), (36.0, 228.0), (76.0, 228.0), (106.0, 224.0), (126.0, 212.0)], 8.5, false),
                // 13-14. Clean Base Collector Streets (both ends cleanly joined to bounding highways!)
                hwy(&[(25.0, 124.0), (42.0, 124.0), (55.0, 130.5)], 10.0, false),
                hwy(&[(201.0, 130.0), (216.0, 133.0), (226.0, 144.8)], 10.0, false),
                // 15-16. Narrow Paved CarPark Access Driveways (connecting BOTH CarParks directly to Hwy #0!)
                hwy(&[(100.5, 154.0), (100.5, 146.8)], 9.0, false), // Airbase Terminal CarPark (#0 -> CarPark S entrance)
                hwy(&[(215.5, 143.6), (215.5, 150.9)], 9.0, false), // East Radar CarPark (#0 -> CarPark N entrance)
            ]
        }
    }
}

pub const MAPS: [MapSpec; NUM_MAPS] = [
    MapSpec {
        id: 0,
        code: "FULDA SPRAWL",
        name: "SECTOR 07 // FULDA SPRAWL",
        subtitle: "KESTREL FIELDS +3 (N) | RIVERBEND CITADEL +4 (C) | BLACKWOOD +3 (SE)",
        sectors: [
            SectorDef {
                code: "A", name: "ALPHA // WEST DEPOT", terrain_tag: "LOGISTICS SECTOR",
                x_tiles: 42, y_tiles: 134, radius_tiles: 28, vp_weight: 1,
                poly: &[(12, 100), (68, 98), (74, 144), (62, 174), (12, 172)],
            },
            SectorDef {
                code: "N", name: "NORTH // KESTREL FIELDS", terrain_tag: "HEDGEROW FARMS",
                x_tiles: 96, y_tiles: 46, radius_tiles: 34, vp_weight: 3,
                poly: &[(58, 14), (138, 14), (144, 62), (118, 78), (56, 72)],
            },
            SectorDef {
                code: "B", name: "BRAVO // RIVERBEND", terrain_tag: "URBAN CITADEL",
                x_tiles: 119, y_tiles: 122, radius_tiles: 36, vp_weight: 4,
                poly: &[(82, 86), (156, 86), (158, 152), (98, 156), (82, 132)],
            },
            SectorDef {
                code: "S", name: "SOUTH // BLACKWOOD", terrain_tag: "TIMBER SECTOR",
                x_tiles: 142, y_tiles: 196, radius_tiles: 34, vp_weight: 3,
                poly: &[(102, 166), (180, 164), (182, 228), (106, 228), (92, 196)],
            },
            SectorDef {
                code: "C", name: "CHARLIE // EAST RAIL", terrain_tag: "RAILHEAD YARD",
                x_tiles: 198, y_tiles: 108, radius_tiles: 28, vp_weight: 1,
                poly: &[(178, 76), (228, 76), (228, 150), (178, 152), (174, 114)],
            },
        ],
        blue_entry: [(4, 48), (4, 138), (4, 200)],
        red_entry:  [(235, 42), (235, 106), (235, 192)],
    },
    MapSpec {
        id: 1,
        code: "BLACK FOREST",
        name: "BLACK FOREST // DARK STREAM",
        subtitle: "HEAVY WOODLAND CQB & STEALTH | TIMBER DAM +3 | DARKWOOD HUB +5 | QUARRY WOODS +3",
        sectors: [
            SectorDef {
                code: "A", name: "ALPHA // WEST SAWMILL", terrain_tag: "SAWMILL TOWN",
                x_tiles: 44, y_tiles: 166, radius_tiles: 30, vp_weight: 1,
                poly: &[(12, 134), (76, 134), (80, 198), (12, 198)],
            },
            SectorDef {
                code: "N", name: "NORTH // TIMBER DAM", terrain_tag: "FOREST DAM",
                x_tiles: 132, y_tiles: 38, radius_tiles: 32, vp_weight: 3,
                poly: &[(104, 12), (174, 12), (176, 62), (106, 66)],
            },
            SectorDef {
                code: "B", name: "BRAVO // DARKWOOD HUB", terrain_tag: "FOREST CROSSROADS",
                x_tiles: 118, y_tiles: 120, radius_tiles: 28, vp_weight: 5,
                poly: &[(92, 94), (144, 94), (144, 146), (92, 146)],
            },
            SectorDef {
                code: "S", name: "SOUTH // QUARRY WOODS", terrain_tag: "DEEP TIMBER",
                x_tiles: 108, y_tiles: 198, radius_tiles: 32, vp_weight: 3,
                poly: &[(64, 170), (138, 170), (138, 228), (64, 228)],
            },
            SectorDef {
                code: "C", name: "CHARLIE // PINE OUTPOST", terrain_tag: "WOODLAND BASE",
                x_tiles: 196, y_tiles: 76, radius_tiles: 30, vp_weight: 1,
                poly: &[(164, 44), (228, 44), (228, 114), (160, 114)],
            },
        ],
        blue_entry: [(4, 48), (4, 176), (4, 206)],
        red_entry:  [(235, 48), (235, 68), (235, 190)],
    },
    MapSpec {
        id: 2,
        code: "BLACKOUT AIRFIELD",
        name: "BLACKOUT AIRFIELD // CANYON",
        subtitle: "TIMBER DEPOT +3 (N) | DIAGONAL RUNWAY +4 (C) | CANYON CROSSING +3 (S)",
        sectors: [
            SectorDef {
                code: "A", name: "ALPHA // WEST HANGAR", terrain_tag: "HANGAR BASE",
                x_tiles: 44, y_tiles: 102, radius_tiles: 28, vp_weight: 1,
                poly: &[(12, 70), (72, 70), (74, 136), (12, 136)],
            },
            SectorDef {
                code: "N", name: "NORTH // TIMBER DEPOT", terrain_tag: "FOREST DEPOT",
                x_tiles: 115, y_tiles: 46, radius_tiles: 34, vp_weight: 3,
                poly: &[(78, 14), (158, 14), (160, 72), (80, 72)],
            },
            SectorDef {
                code: "B", name: "BRAVO // RUNWAY HUB", terrain_tag: "AIRFIELD APRON",
                x_tiles: 120, y_tiles: 120, radius_tiles: 32, vp_weight: 4,
                poly: &[(88, 84), (152, 84), (152, 152), (88, 152)],
            },
            SectorDef {
                code: "S", name: "SOUTH // CANYON CROSS", terrain_tag: "RIVER CROSSING",
                x_tiles: 130, y_tiles: 204, radius_tiles: 34, vp_weight: 3,
                poly: &[(84, 172), (170, 172), (170, 228), (84, 228)],
            },
            SectorDef {
                code: "C", name: "CHARLIE // EAST RADAR", terrain_tag: "RADAR SECTOR",
                x_tiles: 198, y_tiles: 142, radius_tiles: 28, vp_weight: 1,
                poly: &[(170, 108), (228, 108), (228, 174), (170, 174)],
            },
        ],
        blue_entry: [(4, 46), (4, 100), (4, 198)],
        red_entry:  [(235, 48), (235, 146), (235, 216)],
    },
];

/// Deployment X boundaries in tiles on 240-wide battlefield (WARNO 22% / 36% / 43% depth!)
pub fn deploy_max_x(team: u8, tier: u8) -> (i32, i32) {
    let depth = match tier {
        DEPLOY_RECON => 86,       // ~36% depth (WARNO Recon forward deploy!)
        DEPLOY_INFILTRATE => 103, // ~43% depth (WARNO Airborne/Deep forward deploy!)
        _ => 53,                  // ~22% depth (Main battlegroup deploy zone)
    };
    if team == 0 {
        (4, depth)
    } else {
        (MAP_W as i32 - 1 - depth, MAP_W as i32 - 5)
    }
}

#[inline(always)]
fn det_hash(x: i32, y: i32, salt: u32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(salt.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}

struct MapWriter<'a> {
    s: &'a mut SimState,
    /// Non-zero for every tile touched by ANY road or dirt spline (including shoulder clearance)
    /// so buildings & hedgerows NEVER clip onto paved roads or dirt tracks!
    road_mask: Vec<u8>,
}

impl<'a> MapWriter<'a> {
    fn new(s: &'a mut SimState) -> Self {
        s.tile_type.fill(TERRAIN_OPEN);
        s.tile_elev.fill(1);
        s.tile_hp.fill(0);
        s.tile_bldg.fill(BLDG_NONE);
        s.bldg_count = 0;
        s.b_active.fill(0);
        s.b_team.fill(-1);
        s.b_occ_cnt.fill(0);
        Self { s, road_mask: vec![0u8; MAP_TILES] }
    }

    #[inline]
    fn set(&mut self, x: i32, y: i32, kind: u8, hp: u16) {
        if x >= 0 && x < MAP_W as i32 && y >= 0 && y < MAP_H as i32 {
            let idx = (y as usize) * MAP_W + (x as usize);
            self.s.tile_type[idx] = kind;
            self.s.tile_hp[idx] = hp;
            if kind != TERRAIN_BUILDING {
                self.s.tile_bldg[idx] = BLDG_NONE;
            }
        }
    }

    #[inline]
    fn set_elev(&mut self, x: i32, y: i32, elev: u8) {
        if x >= 0 && x < MAP_W as i32 && y >= 0 && y < MAP_H as i32 {
            self.s.tile_elev[(y as usize) * MAP_W + (x as usize)] = elev;
        }
    }

    fn rect(&mut self, x0: i32, y0: i32, w: i32, h: i32, kind: u8, hp: u16) {
        for y in y0..(y0 + h) {
            for x in x0..(x0 + w) {
                self.set(x, y, kind, hp);
            }
        }
    }

    fn rect_if_open(&mut self, x0: i32, y0: i32, w: i32, h: i32, kind: u8, hp: u16) {
        for y in y0..(y0 + h) {
            for x in x0..(x0 + w) {
                if x >= 0 && x < MAP_W as i32 && y >= 0 && y < MAP_H as i32 {
                    let idx = (y as usize) * MAP_W + (x as usize);
                    if self.s.tile_type[idx] == TERRAIN_OPEN {
                        self.s.tile_type[idx] = kind;
                        self.s.tile_hp[idx] = hp;
                    }
                }
            }
        }
    }

    /// Carve an irregular natural deep-water lake / coolant reservoir (elev 0, TERRAIN_WATER).
    fn organic_lake(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, salt: u32) {
        let ph = (salt as f32) * 0.89;
        for y in (cy - ry - 7)..=(cy + ry + 7) {
            for x in (cx - rx - 7)..=(cx + rx + 7) {
                if x < 1 || x >= MAP_W as i32 - 1 || y < 1 || y >= MAP_H as i32 - 1 { continue; }
                let dx = x - cx;
                let dy = y - cy;
                let wob = (((x as f32 * 0.095 + ph).sin() * (y as f32 * 0.11 - ph).cos() * 28.0)
                    + ((x as f32 * 0.19 + y as f32 * 0.14).sin() * 14.0)) as i32;
                let norm = (dx * dx * 100) / (rx * rx).max(1) + (dy * dy * 100) / (ry * ry).max(1) + wob;
                if norm <= 98 {
                    self.set_elev(x, y, 0);
                    self.set(x, y, TERRAIN_WATER, 0);
                }
            }
        }
    }

    /// Paint a sweeping angled diagonal military airfield tarmac strip between `(x0, y0)` and `(x1, y1)`!
    fn diagonal_tarmac_strip(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, half_w_tiles: f32) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len_sq = (dx * dx + dy * dy).max(1.0);
        let pad = (half_w_tiles + 3.0) as i32;
        let min_x = (x0.min(x1) as i32 - pad).max(2);
        let max_x = (x0.max(x1) as i32 + pad).min(MAP_W as i32 - 3);
        let min_y = (y0.min(y1) as i32 - pad).max(2);
        let max_y = (y0.max(y1) as i32 + pad).min(MAP_H as i32 - 3);
        for ty in min_y..=max_y {
            for tx in min_x..=max_x {
                let px = tx as f32 + 0.5;
                let py = ty as f32 + 0.5;
                let t = (((px - x0) * dx + (py - y0) * dy) / len_sq).clamp(0.0, 1.0);
                let cx = x0 + dx * t;
                let cy = y0 + dy * t;
                let d = (px - cx).hypot(py - cy);
                if d <= half_w_tiles {
                    let idx = (ty as usize) * MAP_W + (tx as usize);
                    if self.s.tile_type[idx] != TERRAIN_WATER {
                        self.s.tile_type[idx] = TERRAIN_TARMAC;
                        self.s.tile_elev[idx] = 1;
                    }
                }
            }
        }
    }

    /// Rasterize curved off-grid Catmull-Rom roads into the tile grid:
    ///   - Paved highways stamp fast `TERRAIN_ROAD` (175% wheeled!) & span water with level-1 BRIDGES!
    ///   - Dirt lanes stamp country paths & carve shallow rocky `TERRAIN_FORD` crossings at 90 degrees!
    ///   - Also populates `self.road_mask` for EVERY spline (paved + dirt) so ZERO buildings/hedges clip roads!
    fn stamp_road_splines(&mut self, splines: &[RoadSpline]) {
        // Pass 0: Populate exact road/track shoulder clearance mask (`road_mask`) for ALL splines
        for sp in splines {
            let pad_px = sp.half_w_px * 0.55 + 3.0;
            for &(wx, wy) in &sp.pts {
                let tx0 = (((wx - pad_px) / (TILE_PX as f32)).floor() as i32).clamp(0, MAP_W as i32 - 1);
                let tx1 = (((wx + pad_px) / (TILE_PX as f32)).floor() as i32).clamp(0, MAP_W as i32 - 1);
                let ty0 = (((wy - pad_px) / (TILE_PX as f32)).floor() as i32).clamp(0, MAP_H as i32 - 1);
                let ty1 = (((wy + pad_px) / (TILE_PX as f32)).floor() as i32).clamp(0, MAP_H as i32 - 1);
                for ty in ty0..=ty1 {
                    let row = (ty as usize) * MAP_W;
                    for tx in tx0..=tx1 {
                        self.road_mask[row + (tx as usize)] = 1;
                    }
                }
            }
        }

        // Pass 1: Paved highways & curved spline bridges
        for sp in splines {
            if sp.is_dirt { continue; }
            let r_tiles = ((sp.half_w_px / (TILE_PX as f32)) + 0.35).clamp(0.85, 1.45);
            let r_sq = r_tiles * r_tiles;
            let ri = r_tiles.ceil() as i32;
            for &(wx, wy) in &sp.pts {
                let cx = wx / (TILE_PX as f32);
                let cy = wy / (TILE_PX as f32);
                let cxi = cx.floor() as i32;
                let cyi = cy.floor() as i32;
                for dy in -ri..=ri {
                    for dx in -ri..=ri {
                        let tx = cxi + dx;
                        let ty = cyi + dy;
                        if tx < 0 || tx >= MAP_W as i32 || ty < 0 || ty >= MAP_H as i32 { continue; }
                        let ddx = (tx as f32 + 0.5) - cx;
                        let ddy = (ty as f32 + 0.5) - cy;
                        if ddx * ddx + ddy * ddy <= r_sq {
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            let cur = self.s.tile_type[idx];
                            if cur == TERRAIN_WATER || cur == TERRAIN_FORD {
                                if sp.is_bridge_capable {
                                    self.s.tile_elev[idx] = 1;
                                    self.s.tile_type[idx] = TERRAIN_ROAD;
                                    self.s.tile_bldg[idx] = BLDG_NONE;
                                }
                            } else if cur != TERRAIN_WALL {
                                self.s.tile_type[idx] = TERRAIN_ROAD;
                                self.s.tile_bldg[idx] = BLDG_NONE;
                            }
                        }
                    }
                }
            }
        }

        // Pass 2: Country dirt tracks carving shallow rocky RIVER FORDS (`TERRAIN_FORD`) across water!
        for sp in splines {
            if !sp.is_dirt { continue; }
            let r_tiles = ((sp.half_w_px / (TILE_PX as f32)) + 0.38).clamp(0.85, 1.30);
            let r_sq = r_tiles * r_tiles;
            let ri = r_tiles.ceil() as i32;
            for &(wx, wy) in &sp.pts {
                let cx = wx / (TILE_PX as f32);
                let cy = wy / (TILE_PX as f32);
                let cxi = cx.floor() as i32;
                let cyi = cy.floor() as i32;
                for dy in -ri..=ri {
                    for dx in -ri..=ri {
                        let tx = cxi + dx;
                        let ty = cyi + dy;
                        if tx < 0 || tx >= MAP_W as i32 || ty < 0 || ty >= MAP_H as i32 { continue; }
                        let ddx = (tx as f32 + 0.5) - cx;
                        let ddy = (ty as f32 + 0.5) - cy;
                        if ddx * ddx + ddy * ddy <= r_sq {
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            let cur = self.s.tile_type[idx];
                            if cur == TERRAIN_WATER {
                                if sp.is_ford_capable {
                                    self.s.tile_elev[idx] = 0;
                                    self.s.tile_type[idx] = TERRAIN_FORD;
                                }
                            } else if matches!(cur, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER | TERRAIN_HYDRO_FARM) {
                                self.s.tile_type[idx] = TERRAIN_OPEN;
                            }
                        }
                    }
                }
            }
        }

        // Pass 3: Grade every paved road tile crossing an elevation step into `TERRAIN_RAMP`
        let mut ramp_coords = Vec::new();
        for ty in 1..(MAP_H - 1) {
            for tx in 1..(MAP_W - 1) {
                let idx = ty * MAP_W + tx;
                if self.s.tile_type[idx] != TERRAIN_ROAD { continue; }
                let el = self.s.tile_elev[idx];
                let diff_n = (self.s.tile_elev[(ty - 1) * MAP_W + tx] as i32 - el as i32).abs() == 1
                    && self.s.tile_type[(ty - 1) * MAP_W + tx] != TERRAIN_WATER;
                let diff_s = (self.s.tile_elev[(ty + 1) * MAP_W + tx] as i32 - el as i32).abs() == 1
                    && self.s.tile_type[(ty + 1) * MAP_W + tx] != TERRAIN_WATER;
                let diff_w = (self.s.tile_elev[ty * MAP_W + (tx - 1)] as i32 - el as i32).abs() == 1
                    && self.s.tile_type[ty * MAP_W + (tx - 1)] != TERRAIN_WATER;
                let diff_e = (self.s.tile_elev[ty * MAP_W + (tx + 1)] as i32 - el as i32).abs() == 1
                    && self.s.tile_type[ty * MAP_W + (tx + 1)] != TERRAIN_WATER;
                if diff_n || diff_s || diff_w || diff_e {
                    ramp_coords.push(idx);
                }
            }
        }
        for idx in ramp_coords {
            self.s.tile_type[idx] = TERRAIN_RAMP;
        }
    }

    /// Carve a dramatically meandering curved sunken river along `y0..y1` using `center_x(y)`.
    fn curved_river<F: Fn(i32) -> (i32, i32)>(&mut self, y0: i32, y1: i32, river_fn: F) {
        for y in y0..y1 {
            let (cx, half_w) = river_fn(y);
            for dx in -half_w..=half_w {
                self.set_elev(cx + dx, y, 0);
                self.set(cx + dx, y, TERRAIN_WATER, 0);
            }
        }
    }

    /// Carve a winding east-west river/canyon along `x0..x1` using `center_y(x)`.
    fn curved_creek_ew<F: Fn(i32) -> (i32, i32)>(&mut self, x0: i32, x1: i32, creek_fn: F) {
        for x in x0..x1 {
            let (cy, half_h) = creek_fn(x);
            for dy in -half_h..=half_h {
                self.set_elev(x, cy + dy, 0);
                self.set(x, cy + dy, TERRAIN_WATER, 0);
            }
        }
    }

    /// Stamp a WARNO hedgerow / windbreak tree-line between farm fields!
    fn hedgerow(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, dense_core: bool) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for s in 0..=steps {
            let x = x0 + ((x1 - x0) * s) / steps;
            let y = y0 + ((y1 - y0) * s) / steps;
            if x < 1 || x >= MAP_W as i32 - 1 || y < 1 || y >= MAP_H as i32 - 1 { continue; }
            let idx = (y as usize) * MAP_W + (x as usize);
            let cur = self.s.tile_type[idx];
            if matches!(cur, TERRAIN_OPEN | TERRAIN_HYDRO_FARM) && self.road_mask[idx] == 0 {
                let is_dense = dense_core && (det_hash(x, y, 41) % 100) < 40;
                self.s.tile_type[idx] = if is_dense { TERRAIN_DENSE_COVER } else { TERRAIN_LIGHT_COVER };
            }
        }
    }

    /// Stamp a natural organic European/WARNO woodland (ZERO ruler-straight polygon edges AND
    /// ZERO uniform circles!): multi-octave sinusoidal domain warping carves sweeping forest coves,
    /// protruding timber peninsulas, irregular clearings/glades & feathered scrub fringes while
    /// conforming cleanly around roads, rivers, towns & urban fighting areas!
    fn shaped_woodland_poly(&mut self, poly: &[(i16, i16)], dense_pct: u32, salt: u32) {
        if poly.len() < 3 { return; }
        let mut min_x = MAP_W as i32 - 2;
        let mut max_x = 2i32;
        let mut min_y = MAP_H as i32 - 2;
        let mut max_y = 2i32;
        for &(vx, vy) in poly {
            min_x = min_x.min(vx as i32);
            max_x = max_x.max(vx as i32);
            min_y = min_y.min(vy as i32);
            max_y = max_y.max(vy as i32);
        }
        min_x = (min_x - 14).clamp(2, MAP_W as i32 - 3);
        max_x = (max_x + 14).clamp(2, MAP_W as i32 - 3);
        min_y = (min_y - 14).clamp(2, MAP_H as i32 - 3);
        max_y = (max_y + 14).clamp(2, MAP_H as i32 - 3);

        let ph = (salt as f32) * 0.73;
        for y in min_y..=max_y {
            let fy = y as f32;
            for x in min_x..=max_x {
                let fx = x as f32;
                let h = det_hash(x, y, salt);
                // 3-octave smooth domain warp (~6-11 tile organic bays, coves, tree tongues & natural scallops!)
                let wx_warp = ((fy * 0.082 + ph).sin() * 5.6
                    + (fx * 0.058 - fy * 0.073 + ph * 1.7).cos() * 4.2
                    + (fy * 0.21 + fx * 0.15 - ph * 0.6).sin() * 2.3)
                    .round() as i32;
                let wy_warp = ((fx * 0.079 - ph * 1.3).cos() * 5.6
                    + (fy * 0.064 + fx * 0.071 + ph * 0.9).sin() * 4.2
                    + (fx * 0.19 - fy * 0.17 + ph * 1.1).cos() * 2.3)
                    .round() as i32;
                let jx = x + wx_warp + ((h & 3) as i32) - 1;
                let jy = y + wy_warp + (((h >> 2) & 3) as i32) - 1;
                if !point_in_poly_tiles(jx, jy, poly) {
                    continue;
                }
                let idx = (y as usize) * MAP_W + (x as usize);
                if !matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                    || self.road_mask[idx] != 0
                {
                    continue;
                }
                if self.overlaps_urban_feature(self.s.map_id, x, y, 1, 1) {
                    continue;
                }
                // Detect natural outer 3-tile feathered woodland rim using warped coordinates
                let deep = point_in_poly_tiles(jx - 3, jy, poly)
                    && point_in_poly_tiles(jx + 3, jy, poly)
                    && point_in_poly_tiles(jx, jy - 3, poly)
                    && point_in_poly_tiles(jx, jy + 3, poly);
                // Carve occasional tiny organic woodland clearings / glades inside huge deep forests!
                let glade_wave = (fx * 0.115 + ph * 0.4).sin() * (fy * 0.11 - ph * 0.8).cos()
                    + (fx * 0.055 + fy * 0.065 + ph).sin() * 0.35;
                if deep && glade_wave > 0.96 {
                    continue;
                }
                let roll = (h >> 5) % 100;
                if deep && roll < dense_pct {
                    self.s.tile_type[idx] = TERRAIN_DENSE_COVER;
                } else {
                    self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
                }
            }
        }
    }

    /// Cut a realistic narrow forestry firebreak clearing (`TERRAIN_OPEN`) through dense woodland
    /// with gentle organic edge irregularity so timber edges stay natural!
    fn firebreak_cut(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, half_w: i32) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for s in 0..=steps {
            let wob = (((s as f32) * 0.14).sin() * 1.4).round() as i32;
            let horiz = (x1 - x0).abs() >= (y1 - y0).abs();
            let cx = x0 + ((x1 - x0) * s) / steps + if horiz { 0 } else { wob };
            let cy = y0 + ((y1 - y0) * s) / steps + if horiz { wob } else { 0 };
            for dy in -half_w..=half_w {
                for dx in -half_w..=half_w {
                    let x = cx + dx;
                    let y = cy + dy;
                    if x < 2 || y < 2 || x >= MAP_W as i32 - 2 || y >= MAP_H as i32 - 2 { continue; }
                    let idx = (y as usize) * MAP_W + (x as usize);
                    if matches!(self.s.tile_type[idx], TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER) {
                        self.s.tile_type[idx] = TERRAIN_OPEN;
                    }
                }
            }
        }
    }

    /// Stamp all oriented `FarmParcel` crop interiors, EXACTLY-ALIGNED rotated boundary tree-line
    /// hedgerows (with farm-gate openings!), and tucked corner farmsteads for `map_id`!
    fn stamp_farm_parcels(&mut self, map_id: i32) {
        let parcels = map_farm_parcels(map_id);
        for p in &parcels {
            let ext_x = p.hw * p.cos_a.abs() + p.hh * p.sin_a.abs() + 24.0;
            let ext_y = p.hw * p.sin_a.abs() + p.hh * p.cos_a.abs() + 24.0;
            let tx0 = (((p.cx - ext_x) / (TILE_PX as f32)).floor() as i32).clamp(3, MAP_W as i32 - 4);
            let tx1 = (((p.cx + ext_x) / (TILE_PX as f32)).ceil() as i32).clamp(3, MAP_W as i32 - 4);
            let ty0 = (((p.cy - ext_y) / (TILE_PX as f32)).floor() as i32).clamp(3, MAP_H as i32 - 4);
            let ty1 = (((p.cy + ext_y) / (TILE_PX as f32)).ceil() as i32).clamp(3, MAP_H as i32 - 4);

            // 1. Stamp rotated crop interior (`TERRAIN_HYDRO_FARM`) cleanly inside the parcel margins
            if p.is_crop {
                let inner_u = (p.hw - 9.0).max(16.0);
                let inner_v = (p.hh - 9.0).max(16.0);
                for ty in ty0..=ty1 {
                    let py = (ty * TILE_PX + 8) as f32;
                    let dy = py - p.cy;
                    let row = (ty as usize) * MAP_W;
                    for tx in tx0..=tx1 {
                        let px = (tx * TILE_PX + 8) as f32;
                        let dx = px - p.cx;
                        let lu = dx * p.cos_a + dy * p.sin_a;
                        let lv = -dx * p.sin_a + dy * p.cos_a;
                        if lu.abs() <= inner_u && lv.abs() <= inner_v {
                            let idx = row + (tx as usize);
                            if self.s.tile_type[idx] == TERRAIN_OPEN
                                && self.road_mask[idx] == 0
                                && !self.overlaps_urban_feature(map_id, tx, ty, 1, 1)
                            {
                                self.s.tile_type[idx] = TERRAIN_HYDRO_FARM;
                            }
                        }
                    }
                }
            }

            // 2. Stamp rotated boundary hedgerow tree-lines along the EXACT edges of this parcel!
            //    Leaves clean ~3-tile farm-gate openings centered on each hedged side.
            if p.hedge_mask != 0 {
                let thick_n = ((p.salt >> 2) & 3) == 0;
                let thick_w = ((p.salt >> 5) & 3) == 0;
                let band_n = if thick_n { 13.5f32 } else { 9.5f32 };
                let band_w = if thick_w { 13.5f32 } else { 9.5f32 };
                for ty in ty0..=ty1 {
                    let py = (ty * TILE_PX + 8) as f32;
                    let dy = py - p.cy;
                    let row = (ty as usize) * MAP_W;
                    for tx in tx0..=tx1 {
                        let px = (tx * TILE_PX + 8) as f32;
                        let dx = px - p.cx;
                        let lu = dx * p.cos_a + dy * p.sin_a;
                        let lv = -dx * p.sin_a + dy * p.cos_a;
                        let on_n = (p.hedge_mask & 1) != 0 && (lv + p.hh).abs() <= band_n && lu.abs() <= p.hw + 4.0 && lu.abs() > 24.0;
                        let on_s = (p.hedge_mask & 2) != 0 && (lv - p.hh).abs() <= band_n && lu.abs() <= p.hw + 4.0 && lu.abs() > 24.0;
                        let on_w = (p.hedge_mask & 4) != 0 && (lu + p.hw).abs() <= band_w && lv.abs() <= p.hh + 4.0 && lv.abs() > 24.0;
                        let on_e = (p.hedge_mask & 8) != 0 && (lu - p.hw).abs() <= band_w && lv.abs() <= p.hh + 4.0 && lv.abs() > 24.0;
                        if on_n || on_s || on_w || on_e {
                            let idx = row + (tx as usize);
                            if matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                                && self.road_mask[idx] == 0
                                && !self.overlaps_urban_feature(map_id, tx, ty, 1, 1)
                            {
                                let th = det_hash(tx, ty, p.salt + 19);
                                self.s.tile_type[idx] = if (th % 100) < 42 {
                                    TERRAIN_DENSE_COVER
                                } else {
                                    TERRAIN_LIGHT_COVER
                                };
                            }
                        }
                    }
                }
            }

            // 3. Occasional rustic Bio-Dome / Silo farmstead tucked neatly inside a parcel corner!
            if p.farmstead {
                let lu_f = -p.hw * 0.48;
                let lv_f = -p.hh * 0.42;
                let fwx = p.cx + lu_f * p.cos_a - lv_f * p.sin_a;
                let fwy = p.cy + lu_f * p.sin_a + lv_f * p.cos_a;
                let fx = (fwx / (TILE_PX as f32)).round() as i32;
                let fy = (fwy / (TILE_PX as f32)).round() as i32;
                if fx >= 5 && fy >= 5 && fx + 7 < MAP_W as i32 - 5 && fy + 4 < MAP_H as i32 - 5 {
                    if self.try_building(fx, fy, 3, 2, 1, BVAR_HYDROPONIC, 275) {
                        let partner = if (p.salt & 1) == 0 { BVAR_SILO } else { BVAR_TENEMENT };
                        self.try_building(fx + 4, fy, 2, 2, 1, partner, 255);
                    }
                }
            }
        }
    }

    /// Riparian alder/willow tree-line hugging ONE curved bank of a N->S river (skipping bridges/fords!).
    fn riverbank_treeline<F: Fn(i32) -> (i32, i32)>(&mut self, y0: i32, y1: i32, river_fn: F, side: i32, salt: u32) {
        for y in y0.max(3)..y1.min(MAP_H as i32 - 3) {
            let h = det_hash(y, side, salt);
            if (y % 15) < 3 { continue; } // Natural clearings & sightline windows along the bank
            let (cx, hw) = river_fn(y);
            let width = 1 + ((h & 1) as i32);
            for w in 1..=width {
                let x = cx + side * (hw + w);
                if x < 3 || x >= MAP_W as i32 - 3 { continue; }
                let idx = (y as usize) * MAP_W + (x as usize);
                if matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                    && self.road_mask[idx] == 0
                    && !self.overlaps_urban_feature(self.s.map_id, x, y, 1, 1)
                {
                    self.s.tile_type[idx] = if ((h >> 3) % 100) < 38 { TERRAIN_DENSE_COVER } else { TERRAIN_LIGHT_COVER };
                }
            }
        }
    }

    /// Riparian tree-line hugging ONE curved bank of a W->E creek/canyon river!
    fn creekbank_treeline_ew<F: Fn(i32) -> (i32, i32)>(&mut self, x0: i32, x1: i32, creek_fn: F, side: i32, salt: u32) {
        for x in x0.max(3)..x1.min(MAP_W as i32 - 3) {
            let h = det_hash(x, side, salt);
            if (x % 15) < 3 { continue; }
            let (cy, hh) = creek_fn(x);
            let width = 1 + ((h & 1) as i32);
            for w in 1..=width {
                let y = cy + side * (hh + w);
                if y < 3 || y >= MAP_H as i32 - 3 { continue; }
                let idx = (y as usize) * MAP_W + (x as usize);
                if matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                    && self.road_mask[idx] == 0
                    && !self.overlaps_urban_feature(self.s.map_id, x, y, 1, 1)
                {
                    self.s.tile_type[idx] = if ((h >> 3) % 100) < 42 { TERRAIN_DENSE_COVER } else { TERRAIN_LIGHT_COVER };
                }
            }
        }
    }

    /// Small, sensible irregular copse or scrub thicket (tucked into field corners, forks & bends — NEVER giant circles!).
    fn copse_cluster(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, salt: u32) {
        let rx = rx.clamp(3, 8);
        let ry = ry.clamp(3, 8);
        for y in (cy - ry)..=(cy + ry) {
            for x in (cx - rx)..=(cx + rx) {
                if x < 3 || y < 3 || x >= MAP_W as i32 - 3 || y >= MAP_H as i32 - 3 { continue; }
                let dx = x - cx;
                let dy = y - cy;
                let h = det_hash(x, y, salt);
                let norm = (dx * dx * 100) / (rx * rx).max(1) + (dy * dy * 100) / (ry * ry).max(1) + ((h % 45) as i32 - 22);
                if norm <= 86 {
                    let idx = (y as usize) * MAP_W + (x as usize);
                    if matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                        && self.road_mask[idx] == 0
                        && !self.overlaps_urban_feature(self.s.map_id, x, y, 1, 1)
                    {
                        self.s.tile_type[idx] = if norm <= 42 && (h & 3) != 0 {
                            TERRAIN_DENSE_COVER
                        } else {
                            TERRAIN_LIGHT_COVER
                        };
                    }
                }
            }
        }
    }

    /// Safely stamp a building ONLY if its footprint is completely clear and level!
    fn try_building(&mut self, x: i32, y: i32, w: i32, h: i32, stories: u8, variant: u8, hp: i16) -> bool {
        if (self.s.bldg_count as usize) >= MAX_BUILDINGS { return false; }
        if x < 2 || y < 2 || x + w >= MAP_W as i32 - 2 || y + h >= MAP_H as i32 - 2 { return false; }
        let base_el = self.s.tile_elev[(y as usize) * MAP_W + (x as usize)];
        for ty in y..(y + h) {
            for tx in x..(x + w) {
                let idx = (ty as usize) * MAP_W + (tx as usize);
                if self.road_mask[idx] != 0 {
                    return false;
                }
                let t = self.s.tile_type[idx];
                if matches!(t, TERRAIN_ROAD | TERRAIN_RAMP | TERRAIN_WATER | TERRAIN_FORD | TERRAIN_WALL | TERRAIN_BUILDING) {
                    return false;
                }
                if self.s.tile_elev[idx] != base_el {
                    return false;
                }
            }
        }
        self.s.register_building(x, y, w, h, stories, variant, hp);
        true
    }

    /// Crisp rectilinear architectural lot / sidewalk / courtyard paver (NEVER circular blobs!).
    /// Only paves level `TERRAIN_OPEN` / `TERRAIN_HYDRO_FARM` tiles at `base_elev`, respecting
    /// rivers, highways, ramps, cliffs & existing buildings so urban concrete hugs exact city geometry!
    fn pave_lot(&mut self, x0: i32, y0: i32, w: i32, h: i32, kind: u8, base_elev: u8) {
        for y in y0..(y0 + h) {
            if y < 2 || y >= MAP_H as i32 - 2 { continue; }
            let row = (y as usize) * MAP_W;
            for x in x0..(x0 + w) {
                if x < 2 || x >= MAP_W as i32 - 2 { continue; }
                let idx = row + (x as usize);
                if self.s.tile_elev[idx] != base_elev { continue; }
                let cur = self.s.tile_type[idx];
                if matches!(cur, TERRAIN_OPEN | TERRAIN_HYDRO_FARM) {
                    self.s.tile_type[idx] = kind;
                }
            }
        }
    }

    /// Returns true if `(x..x+w, y..y+h)` overlaps any reserved handcrafted urban fighting area
    /// (Main Square, Car Park, Junk Yard, or Pocket Park) so buildings frame them instead of clogging them!
    fn overlaps_urban_feature(&self, map_id: i32, x: i32, y: i32, w: i32, h: i32) -> bool {
        for f in map_urban_features(map_id) {
            if x < f.x0 + f.w && x + w > f.x0 && y < f.y0 + f.h && y + h > f.y0 {
                return true;
            }
        }
        false
    }

    /// Stamp handcrafted Main Squares, Car Parks, Junk Yards & Pocket Parks with authentic tactical cover
    /// lanes, sightlines & perimeter framing!
    fn stamp_urban_features(&mut self, map_id: i32) {
        let feats = map_urban_features(map_id);
        for f in feats {
            let cx = (f.x0 + f.w / 2).clamp(2, MAP_W as i32 - 3);
            let cy = (f.y0 + f.h / 2).clamp(2, MAP_H as i32 - 3);
            let base_el = self.s.tile_elev[(cy as usize) * MAP_W + (cx as usize)];
            match f.kind {
                FeatureKind::MainSquare => {
                    // Open brutalist civic plaza (exposed kill-zone across the center, framed by key towers!)
                    self.pave_lot(f.x0, f.y0, f.w, f.h, TERRAIN_PLAZA, base_el);
                    // Corner tactical cover islands / sandbag check-points on perimeter
                    let mx = f.x0 + f.w / 2;
                    let my = f.y0 + f.h / 2;
                    // Central ruined monument plinth gives 1-tile micro-cover at the heart of the square
                    self.rect_if_open(mx - 1, my - 1, 2, 2, TERRAIN_RUIN, 0);
                    // Place 1-2 tactical blast walls or rubble corners without sealing sightlines
                    if f.w >= 10 {
                        let idx_w = ((my as usize) * MAP_W) + ((f.x0 + 1) as usize);
                        if self.s.tile_type[idx_w] == TERRAIN_PLAZA {
                            self.s.tile_type[idx_w] = TERRAIN_RUIN;
                        }
                    }
                }
                FeatureKind::CarPark => {
                    // Crisp rectilinear asphalt/concrete parking lot with waist-high vehicle cover bays!
                    self.pave_lot(f.x0, f.y0, f.w, f.h, TERRAIN_TARMAC, base_el);
                    // Scatter waist-high soft cover pockets (`TERRAIN_LIGHT_COVER`) along parked car rows
                    // while keeping central driving aisles completely open for flanking armor & infantry!
                    for dy in 1..(f.h - 1) {
                        for dx in 1..(f.w - 1) {
                            let is_aisle = if f.along_x {
                                dy == f.h / 2 || dy == f.h / 2 - 1
                            } else {
                                dx == f.w / 2 || dx == f.w / 2 - 1
                            };
                            if is_aisle { continue; }
                            let tx = f.x0 + dx;
                            let ty = f.y0 + dy;
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            if self.s.tile_type[idx] == TERRAIN_TARMAC
                                && (det_hash(tx, ty, 313) % 7) == 0
                            {
                                self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
                            }
                        }
                    }
                }
                FeatureKind::JunkYard => {
                    // Gritty fenced industrial scrap/mech-breaker yard: tight CQB maze of rubble & scrap heaps!
                    self.pave_lot(f.x0, f.y0, f.w, f.h, TERRAIN_INDUSTRIAL, base_el);
                    // Perimeter partial blast walls with wide entry gates on opposite sides!
                    let mid_x = f.x0 + f.w / 2;
                    let mid_y = f.y0 + f.h / 2;
                    for dx in 0..f.w {
                        if (f.x0 + dx - mid_x).abs() <= 2 { continue; } // wide north/south gates
                        for ty in [f.y0, f.y0 + f.h - 1] {
                            let idx = (ty as usize) * MAP_W + ((f.x0 + dx) as usize);
                            if matches!(self.s.tile_type[idx], TERRAIN_INDUSTRIAL | TERRAIN_OPEN)
                                && (dx % 3 != 0)
                            {
                                self.s.tile_type[idx] = TERRAIN_WALL;
                            }
                        }
                    }
                    // Interior scrap piles (`TERRAIN_RUIN` / `TERRAIN_LIGHT_COVER`) forming tight infantry CQB lanes!
                    for dy in 2..(f.h - 2) {
                        for dx in 2..(f.w - 2) {
                            if (f.x0 + dx - mid_x).abs() <= 1 || (f.y0 + dy - mid_y).abs() <= 1 {
                                continue; // clear cross haul-lane through the yard!
                            }
                            let tx = f.x0 + dx;
                            let ty = f.y0 + dy;
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            if self.s.tile_type[idx] != TERRAIN_INDUSTRIAL { continue; }
                            let h = det_hash(tx, ty, 547);
                            if (h % 9) == 0 {
                                self.s.tile_type[idx] = TERRAIN_RUIN;
                            } else if (h % 5) == 0 {
                                self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
                            }
                        }
                    }
                }
                FeatureKind::PocketPark => {
                    // Overgrown urban memorial park: lush green cover island nestled inside the concrete city!
                    for dy in 0..f.h {
                        for dx in 0..f.w {
                            let tx = f.x0 + dx;
                            let ty = f.y0 + dy;
                            if tx < 2 || ty < 2 || tx >= MAP_W as i32 - 2 || ty >= MAP_H as i32 - 2 { continue; }
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            if !matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_PLAZA | TERRAIN_HYDRO_FARM) {
                                continue;
                            }
                            let on_rim = dx == 0 || dy == 0 || dx == f.w - 1 || dy == f.h - 1;
                            let on_path = dx == f.w / 2 || dy == f.h / 2;
                            if on_rim {
                                self.s.tile_type[idx] = TERRAIN_PLAZA; // crisp granite sidewalk border!
                            } else if on_path {
                                self.s.tile_type[idx] = TERRAIN_OPEN;  // gravel park walkway!
                            } else if (det_hash(tx, ty, 619) % 3) == 0 {
                                self.s.tile_type[idx] = TERRAIN_DENSE_COVER;
                            } else {
                                self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Stamp a building and pave a tight 1-tile rectilinear architectural sidewalk apron hugging its lot!
    fn try_building_paved(&mut self, x: i32, y: i32, w: i32, h: i32, stories: u8, variant: u8, hp: i16, pad_kind: u8) -> bool {
        if self.overlaps_urban_feature(self.s.map_id, x, y, w, h) {
            return false;
        }
        if !self.try_building(x, y, w, h, stories, variant, hp) {
            return false;
        }
        let base_el = self.s.tile_elev[(y as usize) * MAP_W + (x as usize)];
        self.pave_lot(x - 1, y - 1, w + 2, h + 2, pad_kind, base_el);
        true
    }

    /// True Urban-Planned City / Town District (ZERO circular concrete blobs!):
    ///   - Organizes quarters into a stepped, cross-axial street-and-block grid (civic core,
    ///     courtyard perimeter blocks with pocket parks, commercial avenue fronts & suburban lanes).
    ///   - Concrete (`TERRAIN_PLAZA`) strictly hugs actually-built city blocks, sidewalks,
    ///     courtyards & connecting street corridors — blending cleanly into parks, riverbanks & yards!
    fn planned_city_district(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, urban_core: bool, salt: u32) {
        let base_el = self.s.tile_elev[(cy.clamp(2, MAP_H as i32 - 3) as usize) * MAP_W + (cx.clamp(2, MAP_W as i32 - 3) as usize)];
        // Block grid cell pitch: 8x7 tiles (building block + 2-tile paved street corridor between blocks!)
        let cell_w = 9i32;
        let cell_h = 8i32;
        let cols_half = (rx / cell_w).max(1);
        let rows_half = (ry / cell_h).max(1);

        // Determine asymmetric cross-axial / stepped L-shaped city block mask (NEVER a round ellipse!)
        let mut built_cells: Vec<(i32, i32, i32, i32)> = Vec::new();
        for gy in -rows_half..=rows_half {
            for gx in -cols_half..=cols_half {
                let h = det_hash(cx + gx * 13, cy + gy * 17, salt);
                let manhattan = gx.abs() + gy.abs();
                let max_m = (cols_half + rows_half).max(2);
                // Keep dense cross-axis along main streets (`gx == 0 || gy == 0`), step off outer corners asymmetrically!
                let on_axis = gx == 0 || gy == 0;
                let include = if manhattan <= 1 {
                    true
                } else if on_axis && manhattan <= max_m {
                    (h % 100) >= 12
                } else if manhattan < max_m {
                    (h % 100) >= if urban_core { 24 } else { 36 }
                } else {
                    (h % 100) >= if urban_core { 62 } else { 76 }
                };
                if !include {
                    continue;
                }

                let bx0 = cx + gx * cell_w - cell_w / 2;
                let by0 = cy + gy * cell_h - cell_h / 2;
                if bx0 < 4 || by0 < 4 || bx0 + cell_w >= MAP_W as i32 - 4 || by0 + cell_h >= MAP_H as i32 - 4 {
                    continue;
                }

                // Skip blocks sitting mostly on water or wrong elevation plateau
                let mid_idx = ((by0 + cell_h / 2) as usize) * MAP_W + ((bx0 + cell_w / 2) as usize);
                if self.s.tile_type[mid_idx] == TERRAIN_WATER || self.s.tile_elev[mid_idx] != base_el {
                    continue;
                }

                let is_center = gx == 0 && gy == 0;
                let is_inner = manhattan <= 1;
                let block_style = (h >> 5) % 4;
                let mut placed_any = false;

                if is_center && urban_core {
                    // 1. Central Civic Plaza Square: paved promenade framed by tall corner towers + pocket trees!
                    let slots: [(i32, i32, i32, i32, u8, u8); 4] = [
                        (bx0,     by0,     3, 2, 3, BVAR_ARCOLOGY),
                        (bx0 + 4, by0,     3, 2, 3, BVAR_COMMERCIAL),
                        (bx0,     by0 + 4, 2, 2, 2, BVAR_RELAY),
                        (bx0 + 5, by0 + 4, 2, 2, 3, BVAR_COMMERCIAL),
                    ];
                    for (sx, sy, sw, sh, st, var) in slots {
                        if self.try_building_paved(sx, sy, sw, sh, st, var, if st == 3 { 360 } else { 300 }, TERRAIN_PLAZA) {
                            placed_any = true;
                        }
                    }
                    if placed_any {
                        self.pave_lot(bx0, by0, 7, 6, TERRAIN_PLAZA, base_el);
                        // Small planted civic plaza island in the center
                        self.rect_if_open(bx0 + 3, by0 + 2, 1, 2, TERRAIN_LIGHT_COVER, 0);
                    }
                } else if is_inner || (urban_core && block_style != 3) {
                    // 2. European / Cyberpunk Perimeter Courtyard Block (L- or U-shaped buildings around courtyard/park!)
                    let (v_main, v_side) = match (h >> 8) % 4 {
                        0 => (BVAR_COMMERCIAL, BVAR_TENEMENT),
                        1 => (BVAR_ARCOLOGY, BVAR_COMMERCIAL),
                        2 => (BVAR_TENEMENT, BVAR_COMMERCIAL),
                        _ => (BVAR_TENEMENT, BVAR_RELAY),
                    };
                    let st_hi: u8 = if urban_core && is_inner { 3 } else { 2 };
                    let st_lo: u8 = if urban_core { 2 } else { 1 };
                    let layout: [(i32, i32, i32, i32, u8, u8); 4] = match block_style {
                        0 => [
                            (bx0,     by0,     3, 2, st_hi, v_main),
                            (bx0 + 4, by0,     3, 2, st_lo, v_side),
                            (bx0,     by0 + 3, 2, 3, st_lo, BVAR_TENEMENT),
                            (bx0 + 4, by0 + 4, 3, 2, st_lo, v_side),
                        ],
                        1 => [
                            (bx0,     by0,     2, 3, st_hi, v_main),
                            (bx0 + 3, by0,     3, 2, st_lo, v_side),
                            (bx0 + 4, by0 + 3, 3, 2, st_hi, v_main),
                            (bx0,     by0 + 4, 3, 2, st_lo, BVAR_TENEMENT),
                        ],
                        _ => [
                            (bx0,     by0,     3, 2, st_hi, v_main),
                            (bx0 + 4, by0 + 1, 2, 3, st_lo, v_side),
                            (bx0,     by0 + 3, 3, 2, st_lo, BVAR_TENEMENT),
                            (bx0 + 4, by0 + 4, 2, 2, st_lo, BVAR_HYDROPONIC),
                        ],
                    };
                    let mut cnt = 0;
                    for (sx, sy, sw, sh, st, var) in layout {
                        let hp = match st { 1 => 270, 2 => 300, _ => 355 };
                        if self.try_building_paved(sx, sy, sw, sh, st, var, hp, TERRAIN_PLAZA) {
                            cnt += 1;
                            placed_any = true;
                        }
                    }
                    if cnt >= 3 {
                        // Compact courtyard pavement ONLY when a dense 3+ building block formed (zero wasted concrete!)
                        self.pave_lot(bx0, by0, 7, 6, TERRAIN_PLAZA, base_el);
                        // Green planted pocket courtyard inside dense blocks!
                        for py in (by0 + 2)..(by0 + 4) {
                            for px in (bx0 + 2)..(bx0 + 4) {
                                let idx = (py as usize) * MAP_W + (px as usize);
                                if self.s.tile_type[idx] == TERRAIN_PLAZA {
                                    self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
                                }
                            }
                        }
                    }
                } else {
                    // 3. Outer Suburban / Town Street Block: houses on natural grass yards & garden bushes (ZERO blank concrete slabs!)
                    let house_slots: [(i32, i32, i32, i32, u8, u8); 3] = if gx.abs() >= gy.abs() {
                        [
                            (bx0,     by0 + 1, 2, 2, 2, BVAR_TENEMENT),
                            (bx0 + 4, by0,     2, 2, 1, BVAR_TENEMENT),
                            (bx0 + 3, by0 + 4, 3, 2, 1, if (h & 2) == 0 { BVAR_HYDROPONIC } else { BVAR_COMMERCIAL }),
                        ]
                    } else {
                        [
                            (bx0,     by0,     3, 2, 2, BVAR_TENEMENT),
                            (bx0 + 4, by0 + 1, 2, 2, 1, BVAR_COMMERCIAL),
                            (bx0 + 1, by0 + 4, 2, 2, 1, BVAR_TENEMENT),
                        ]
                    };
                    for (idx_h, &(sx, sy, sw, sh, st, var)) in house_slots.iter().enumerate() {
                        if idx_h == 2 && (h % 3) == 0 { continue; }
                        let hp = if st == 2 { 285 } else { 260 };
                        // Suburban houses sit naturally on grassy gardens without giant concrete pads!
                        if self.try_building(sx, sy, sw, sh, st, var, hp) {
                            placed_any = true;
                        }
                    }
                    if placed_any && (h & 3) == 0 {
                        self.rect_if_open(bx0 + 5, by0 + 4, 2, 2, TERRAIN_LIGHT_COVER, 0);
                    }
                }

                if placed_any {
                    built_cells.push((gx, gy, bx0, by0));
                }
            }
        }
        let _ = built_cells;
    }

    /// Authentic WARNO roadside cover strip: staggered scrub thickets, hedgerow bushes, and optional
    /// sunken drainage ditch (`elev 0` defilade!) tucked asymmetrically along ONE shoulder of a highway!
    /// Infantry can bound safely down the roadside ditch/thickets while armor must screen every treeline!
    fn roadside_thicket_and_ditch(
        &mut self,
        sp: &RoadSpline,
        start_frac: f32,
        end_frac: f32,
        side: f32,
        with_ditch: bool,
        salt: u32,
    ) {
        if sp.pts.len() < 4 { return; }
        let i0 = ((sp.pts.len() as f32) * start_frac) as usize;
        let i1 = ((sp.pts.len() as f32) * end_frac).min((sp.pts.len() - 2) as f32) as usize;
        for idx in i0..i1 {
            let (x0, y0) = sp.pts[idx];
            let (x1, y1) = sp.pts[idx + 1];
            let dx = x1 - x0;
            let dy = y1 - y0;
            let len = dx.hypot(dy);
            if len < 0.5 { continue; }
            let nx = -dy / len;
            let ny = dx / len;
            let h = det_hash(x0 as i32, y0 as i32, salt);
            // Leave intentional tactical sightline & crossing gaps (~28% open) so it's never a solid wall!
            if ((idx as u32 + (h & 3)) % 11) < 3 { continue; }

            // 1. Sunken roadside drainage ditch / defilade verge immediately off the road shoulder
            let ditch_off = sp.half_w_px + 13.0;
            let dtx = ((x0 + nx * side * ditch_off) / 16.0).round() as i32;
            let dty = ((y0 + ny * side * ditch_off) / 16.0).round() as i32;
            if dtx >= 3 && dtx < MAP_W as i32 - 3 && dty >= 3 && dty < MAP_H as i32 - 3 {
                let di = (dty as usize) * MAP_W + (dtx as usize);
                if matches!(self.s.tile_type[di], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                    && self.road_mask[di] == 0
                    && self.s.tile_elev[di] == 1
                    && !self.overlaps_urban_feature(self.s.map_id, dtx, dty, 1, 1)
                {
                    self.s.tile_type[di] = TERRAIN_LIGHT_COVER;
                    if with_ditch && ((h >> 4) % 3) != 0 {
                        self.s.tile_elev[di] = 0; // Sunken roadside drainage ditch (breaks flat tank LOS!)
                    }
                }
            }

            // 2. Staggered roadside thicket / hedgerow bushes 1-2 tiles behind the ditch
            let bush_off = sp.half_w_px + 25.0 + ((h & 7) as f32);
            let btx = ((x0 + nx * side * bush_off) / 16.0).round() as i32;
            let bty = ((y0 + ny * side * bush_off) / 16.0).round() as i32;
            if btx >= 3 && btx < MAP_W as i32 - 3 && bty >= 3 && bty < MAP_H as i32 - 3 {
                let bi = (bty as usize) * MAP_W + (btx as usize);
                if matches!(self.s.tile_type[bi], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                    && self.road_mask[bi] == 0
                    && !self.overlaps_urban_feature(self.s.map_id, btx, bty, 1, 1)
                {
                    self.s.tile_type[bi] = if ((h >> 6) % 5) == 0 {
                        TERRAIN_DENSE_COVER // Dense roadside ambush thicket!
                    } else {
                        TERRAIN_LIGHT_COVER // Roadside hedgerow brush!
                    };
                }
            }
        }
    }

    /// Scatter authentic European WARNO roadside village houses & shops hugging a curving spline road!
    fn ribbon_hamlet_along_spline(&mut self, sp: &RoadSpline, start_frac: f32, end_frac: f32, step_pts: usize, salt: u32) {
        if sp.pts.len() < 4 { return; }
        let i0 = ((sp.pts.len() as f32) * start_frac) as usize;
        let i1 = ((sp.pts.len() as f32) * end_frac).min((sp.pts.len() - 2) as f32) as usize;
        let mut idx = i0;
        let mut k = 0u32;
        while idx < i1 {
            let (x0, y0) = sp.pts[idx];
            let (x1, y1) = sp.pts[(idx + 2).min(sp.pts.len() - 1)];
            let dx = x1 - x0;
            let dy = y1 - y0;
            let len = dx.hypot(dy).max(1.0);
            let nx = -dy / len;
            let ny = dx / len;
            let side = if (det_hash(idx as i32, k as i32, salt) & 1) == 0 { 1.0 } else { -1.0 };
            let off = sp.half_w_px + 26.0;
            let bx = ((x0 + nx * side * off) / 16.0).round() as i32 - 1;
            let by = ((y0 + ny * side * off) / 16.0).round() as i32 - 1;
            let h = det_hash(bx, by, salt + k);
            let (bw, bh, st, var) = match h % 5 {
                0 => (3, 2, 1, BVAR_HYDROPONIC),
                1 => (2, 2, 2, BVAR_COMMERCIAL),
                2 => (2, 2, 1, BVAR_TENEMENT),
                3 => (2, 2, 2, BVAR_TENEMENT),
                _ => (2, 2, 1, BVAR_SILO),
            };
            // Crisp rectilinear 1-tile sidewalk/driveway apron hugging ONLY the house footprint!
            self.try_building_paved(bx, by, bw, bh, st, var, 270, TERRAIN_PLAZA);
            idx += step_pts.max(4);
            k += 1;
        }
    }

    /// Planned Rectilinear Industrial Foundry, Freight Hangar & Tank-Farm Yard (ZERO circular pads!):
    /// Lays out parallel factory bays, crane aprons & silo rows with crisp paved yards ONLY under built bays!
    fn planned_industrial_yard(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, salt: u32) {
        let base_el = self.s.tile_elev[(cy.clamp(2, MAP_H as i32 - 3) as usize) * MAP_W + (cx.clamp(2, MAP_W as i32 - 3) as usize)];
        let x0 = (cx - rx + 2).max(4);
        let x1 = (cx + rx - 2).min(MAP_W as i32 - 5);
        let y0 = (cy - ry + 2).max(4);
        let y1 = (cy + ry - 2).min(MAP_H as i32 - 5);

        // Two or three structured parallel industrial loading bays separated by a central freight lane
        let row_ys: [i32; 3] = [
            (cy - ry / 2 - 1).clamp(y0, y1 - 3),
            (cy - 1).clamp(y0, y1 - 3),
            (cy + ry / 2 - 1).clamp(y0, y1 - 3),
        ];
        for (ri, &ry_base) in row_ys.iter().enumerate() {
            if ry < 9 && ri == 2 { continue; }
            let mut bx = x0 + ((ri as i32) * 2);
            let mut k = (ri as u32) * 7;
            let mut row_min_x = i32::MAX;
            let mut row_max_x = i32::MIN;
            while bx + 4 <= x1 {
                let h = det_hash(bx, ry_base, salt + k);
                // Stepped rectangular yard boundary (clip only far corners asymmetrically)
                if (bx - cx).abs() > rx - 3 && (ry_base - cy).abs() > ry - 4 && (h & 1) == 0 {
                    bx += 5;
                    k += 1;
                    continue;
                }
                let (bw, bh, st, var): (i32, i32, u8, u8) = match (k + (h & 3)) % 5 {
                    0 => (3, 2, 2, BVAR_FACTORY),
                    1 => (2, 2, 2, BVAR_SILO),
                    2 => (4, 2, 1, BVAR_HANGAR),
                    3 => (3, 2, 3, BVAR_FACTORY),
                    _ => (2, 2, 1, BVAR_SILO),
                };
                let hp = if var == BVAR_HANGAR { 360 } else if st == 3 { 340 } else { 305 };
                if self.try_building_paved(bx, ry_base, bw, bh, st, var, hp, TERRAIN_INDUSTRIAL) {
                    row_min_x = row_min_x.min(bx - 1);
                    row_max_x = row_max_x.max(bx + bw + 1);
                }
                bx += bw + 2 + ((h >> 4) as i32 & 1);
                k += 1;
            }
            // Tight 1-tile loading lane ONLY connecting buildings actually built in this bay (zero wasted concrete!)
            let _ = (row_min_x, row_max_x, base_el);
        }
    }
}

pub fn build_map(s: &mut SimState) {
    match (s.map_id as usize) % NUM_MAPS {
        0 => build_fulda_sprawl(s),
        1 => build_black_forest(s),
        _ => build_blackout_airfield(s),
    }
    rasterize_control_zones(s);
}

/// Deterministic integer ray-casting point-in-polygon test in tile coordinates (2x scaled for exact half-tile centers).
#[inline]
fn point_in_poly_tiles(tx: i32, ty: i32, poly: &[(i16, i16)]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let px = tx * 2 + 1;
    let py = ty * 2 + 1;
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let xi = (poly[i].0 as i32) * 2;
        let yi = (poly[i].1 as i32) * 2;
        let xj = (poly[j].0 as i32) * 2;
        let yj = (poly[j].1 as i32) * 2;
        if (yi > py) != (yj > py) {
            let dy = yj - yi;
            let lhs = (px - xi) as i64 * (dy as i64);
            let rhs = (xj - xi) as i64 * ((py - yi) as i64);
            let cross = if dy > 0 { lhs < rhs } else { lhs > rhs };
            if cross {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Exact sub-pixel point-in-polygon test in world px against a sector's crisp flat-edged
/// 4-5 vertex tile polygon (vertices at tile centers `vx * 16 + 8, vy * 16 + 8`).
#[inline]
pub fn point_in_poly_world(wx: f32, wy: f32, poly: &[(i16, i16)]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let xi = (poly[i].0 as f32) * (TILE_PX as f32) + 8.0;
        let yi = (poly[i].1 as f32) * (TILE_PX as f32) + 8.0;
        let xj = (poly[j].0 as f32) * (TILE_PX as f32) + 8.0;
        let yj = (poly[j].1 as f32) * (TILE_PX as f32) + 8.0;
        if (yi > wy) != (yj > wy) {
            let x_int = xi + (wy - yi) * (xj - xi) / (yj - yi);
            if wx < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Rasterize crisp flat-edged 4-5 sided WARNO Strategic Control Zones (`tile_zone`) + 14-tile
/// surrounding encirclement rings (`tile_zone_ring`). Pure straight-edged polygons with ZERO
/// wobbly river cutouts or organic grid holes!
fn rasterize_control_zones(s: &mut SimState) {
    s.tile_zone.fill(-1);
    s.tile_zone_ring.fill(-1);

    let spec = &MAPS[(s.map_id as usize) % NUM_MAPS];
    for (k, sec) in spec.sectors.iter().enumerate() {
        let mut min_x = MAP_W as i32 - 1;
        let mut max_x = 0i32;
        let mut min_y = MAP_H as i32 - 1;
        let mut max_y = 0i32;
        for &(vx, vy) in sec.poly {
            min_x = min_x.min(vx as i32);
            max_x = max_x.max(vx as i32);
            min_y = min_y.min(vy as i32);
            max_y = max_y.max(vy as i32);
        }
        min_x = min_x.clamp(1, MAP_W as i32 - 2);
        max_x = max_x.clamp(1, MAP_W as i32 - 2);
        min_y = min_y.clamp(1, MAP_H as i32 - 2);
        max_y = max_y.clamp(1, MAP_H as i32 - 2);

        for ty in min_y..=max_y {
            let row = (ty as usize) * MAP_W;
            for tx in min_x..=max_x {
                let idx = row + (tx as usize);
                if point_in_poly_tiles(tx, ty, sec.poly) {
                    s.tile_zone[idx] = k as i8;
                }
            }
        }
    }

    // Multi-source BFS up to ZONE_RING_TILES (14 tiles) outward from every zone perimeter to compute
    // O(1) surrounding-force / encirclement ring membership (`tile_zone_ring`)!
    let mut dist = vec![255u8; MAP_TILES];
    let mut queue: Vec<u32> = Vec::with_capacity(MAP_TILES / 3);
    for ty in 1..(MAP_H - 1) {
        let row = ty * MAP_W;
        for tx in 1..(MAP_W - 1) {
            let idx = row + tx;
            let z = s.tile_zone[idx];
            if z < 0 {
                continue;
            }
            if s.tile_zone[idx - 1] != z
                || s.tile_zone[idx + 1] != z
                || s.tile_zone[idx - MAP_W] != z
                || s.tile_zone[idx + MAP_W] != z
            {
                dist[idx] = 0;
                queue.push(idx as u32);
            }
        }
    }

    let mut head = 0usize;
    let max_d = ZONE_RING_TILES as u8;
    const D4: [isize; 4] = [1, -1, MAP_W as isize, -(MAP_W as isize)];
    while head < queue.len() {
        let cur = queue[head] as usize;
        head += 1;
        let cd = dist[cur];
        if cd >= max_d {
            continue;
        }
        let z = if s.tile_zone[cur] >= 0 {
            s.tile_zone[cur]
        } else {
            s.tile_zone_ring[cur]
        };
        let cx = (cur % MAP_W) as isize;
        let cy = (cur / MAP_W) as isize;
        for &off in &D4 {
            let nx = cx + if off == 1 { 1 } else if off == -1 { -1 } else { 0 };
            let ny = cy + if off == MAP_W as isize { 1 } else if off == -(MAP_W as isize) { -1 } else { 0 };
            if nx < 1 || nx >= (MAP_W as isize - 1) || ny < 1 || ny >= (MAP_H as isize - 1) {
                continue;
            }
            let ni = (cur as isize + off) as usize;
            if s.tile_zone[ni] >= 0 || dist[ni] <= cd + 1 {
                continue;
            }
            dist[ni] = cd + 1;
            s.tile_zone_ring[ni] = z;
            queue.push(ni as u32);
        }
    }
}

// ============================================================================
// MAP 0: SECTOR 07 // FULDA SPRAWL (240x240 Asymmetric WARNO Combined-Arms!)
//   - ZERO circular tree blobs, ZERO unmotivated concrete slabs, ZERO roads
//     cutting town squares, clean level ground + sunken winding river!
//   - Boundary-aligned European agricultural field hedgerows & roadside tree
//     avenues, curved riparian riverbank tree lines, shaped SE Blackwood timber,
//     and clean urban fighting areas (Bravo Square, Riverbend Car Park, Junk Yards)!
// ============================================================================
fn build_fulda_sprawl(s: &mut SimState) {
    let mut m = MapWriter::new(s);

    // 1. Sweeping Asymmetric Diagonal S-River (NE -> Center-West -> SW, 5-6 tiles wide, sunken elev 0!)
    m.curved_river(0, MAP_H as i32, |y| {
        let cx = map0_river_x(y as f32).round() as i32;
        let hw = if y > 170 { 3 } else { 2 };
        (cx, hw)
    });

    // 2. Curved Highways, Bridges, 3 Perpendicular Rocky Fords & Clean Urban Fighting Areas
    //    (ZERO giant empty concrete slabs! Highways skirt cleanly AROUND Bravo Main Square!)
    let splines = map_road_splines(0);
    m.stamp_road_splines(&splines);
    m.stamp_urban_features(0);

    // 3. Key Overwatch Buildings framing BOTH West-Bank & East-Bank Bravo, Riverbend Car Park, Bridges & Junk Yards!
    let landmarks: [(i32, i32, i32, i32, u8, u8); 19] = [
        (128, 113, 3, 2, 3, BVAR_ARCOLOGY),   // East-Bank Bravo 3F Spire overlooking Main Bridge & Square!
        (129, 128, 3, 2, 3, BVAR_COMMERCIAL), // Southern Bravo 3F Tower overlooking Riverbend Car Park!
        (134, 108, 2, 2, 2, BVAR_TENEMENT),   // Clean 2x2 2F Hab-Block (center 135,109 -> cap 2!)
        (136, 128, 3, 2, 3, BVAR_COMMERCIAL), // South Rim Square Overwatch Tower
        (144, 115, 2, 3, 3, BVAR_ARCOLOGY),   // East Rim Bravo Civic Square 3F Overwatch Tower!
        (144, 127, 2, 3, 2, BVAR_TENEMENT),
        (138, 101, 2, 2, 2, BVAR_TENEMENT),
        (128, 136, 2, 2, 2, BVAR_COMMERCIAL),
        (106, 111, 3, 2, 3, BVAR_ARCOLOGY),   // West-Bank Bravo 3F Bridgehead Spire (balances East-Bank Bravo!)
        (105, 125, 3, 2, 3, BVAR_COMMERCIAL), // West-Bank South Bridge 3F Tower overlooking Main Crossing!
        (94,  41,  3, 2, 3, BVAR_RELAY),      // Kestrel Fields Radar Tower (centered on Sector N!)
        (86,  49,  2, 2, 2, BVAR_TENEMENT),
        (104, 49,  2, 2, 2, BVAR_HANGAR),
        (78,  116, 3, 2, 3, BVAR_FACTORY),    // West-Bank Bridgehead Foundry (3F overwatch balancing Bravo!)
        (77,  132, 3, 2, 1, BVAR_HANGAR),     // Clean 3x2 1F Hangar (center 78,133!)
        (142, 188, 3, 2, 2, BVAR_HYDROPONIC), // Blackwood Hydro-Mill Center
        (194, 103, 3, 2, 3, BVAR_ARCOLOGY),   // Charlie Railhead 3F Boulevard Overwatch Tower!
        (46,  129, 3, 2, 3, BVAR_RELAY),      // Alpha West Depot 3F Highway Overwatch Spire!
        (166, 179, 3, 2, 3, BVAR_RELAY),      // Blackwood East Highway Overwatch Tower!
    ];
    for &(bx, by, bw, bh, st, var) in &landmarks {
        let hp = match st { 1 => 290, 2 => 310, _ => 370 };
        let pad = if matches!(var, BVAR_FACTORY | BVAR_HANGAR | BVAR_SILO) { TERRAIN_INDUSTRIAL } else { TERRAIN_PLAZA };
        m.try_building_paved(bx, by, bw, bh, st, var, hp, pad);
    }

    // 4. Urban-Planned Asymmetric Quarters & Compact Industrial Yards (balanced West-Bank & East-Bank Bravo!)
    m.planned_city_district(135, 122, 20, 17, true, 101);  // East-Bank Bravo Metropolis
    m.planned_city_district(102, 115, 9,  8,  true, 155);  // West-Bank Riverbend Bridgehead Quarter!
    m.planned_city_district(42, 136, 16, 14, false, 202);  // Blue West Alpha Town
    m.planned_city_district(204, 108, 17, 15, false, 303); // Red East Charlie Town
    m.planned_city_district(98,  46, 13, 10, false, 404);  // Kestrel Fields Village (centered on Sector N!)
    m.planned_industrial_yard(76, 126, 14, 13, 505);       // West-Bank River Dockyards
    m.planned_industrial_yard(192, 132, 15, 12, 606);      // East Freight Railhead
    m.planned_industrial_yard(34, 196, 13, 10, 707);       // SW Foundry Works

    // 5. Varied-Orientation European Agricultural Parcels w/ Exact Aligned Boundary Hedgerow Tree-Lines!
    m.stamp_farm_parcels(0);

    // 6. Terrain-Conforming Shaped Woodlands (ZERO circular blobs! Bound cleanly to highways & borders!)
    //    - SE Blackwood Timber Polygon hugging South Hwy & East flank!
    m.shaped_woodland_poly(&[(148, 166), (226, 158), (232, 232), (126, 232), (134, 198)], 78, 901);
    //    - NW Kestrel Timber Belt (balances SE Blackwood Timber for North Sector cover!)
    m.shaped_woodland_poly(&[(56, 10), (96, 10), (90, 36), (54, 34)], 76, 906);
    //    - West-Central Screening Woodland (balances Bravo-SE Screening Woodland!)
    m.shaped_woodland_poly(&[(54, 146), (82, 148), (78, 176), (50, 174)], 74, 907);
    //    - NE Reserve Timber Polygon hugging North Hwy & East map edge!
    m.shaped_woodland_poly(&[(186, 10), (234, 10), (234, 72), (180, 68), (168, 40)], 76, 902);
    //    - Upper River Bend Woodland hugging curved east riverbank!
    m.shaped_woodland_poly(&[(126, 8), (176, 8), (162, 34), (128, 34)], 72, 903);
    //    - Bravo-SE Screening Woodland (tucked neatly between Bravo East & South Hwy!)
    m.shaped_woodland_poly(&[(162, 138), (186, 140), (182, 168), (156, 162)], 72, 904);
    //    - SW Corner River Timber
    m.shaped_woodland_poly(&[(8, 152), (40, 156), (34, 186), (8, 184)], 70, 905);

    // 7. Curved Riparian Riverbank Tree Lines + Linear Roadside Tree Avenues & Drainage Ditches!
    m.riverbank_treeline(12, 104, |y| (map0_river_x(y as f32).round() as i32, 2), -1, 1001);
    m.riverbank_treeline(148, 228, |y| (map0_river_x(y as f32).round() as i32, 3), 1, 1002);
    m.roadside_thicket_and_ditch(&splines[0], 0.14, 0.36, -1.0, true,  1901);
    m.roadside_thicket_and_ditch(&splines[0], 0.66, 0.84,  1.0, true,  1902);
    m.roadside_thicket_and_ditch(&splines[1], 0.12, 0.44,  1.0, false, 1903);
    m.roadside_thicket_and_ditch(&splines[2], 0.16, 0.46, -1.0, true,  1904);
    m.roadside_thicket_and_ditch(&splines[5], 0.16, 0.44,  1.0, false, 1905);
    // Sensible small copses tucked neatly into road forks & field corners
    m.copse_cluster(74, 88, 6, 5, 1911);
    m.copse_cluster(84, 160, 6, 5, 1913);
    m.copse_cluster(172, 92, 5, 5, 1914);

    // 8. Roadside European Ribbon Villages + Tactical Ruins (open West-Bank bridgehead!)
    m.ribbon_hamlet_along_spline(&splines[0], 0.14, 0.32, 15, 911);
    m.ribbon_hamlet_along_spline(&splines[0], 0.68, 0.86, 15, 922);
    m.ribbon_hamlet_along_spline(&splines[1], 0.18, 0.38, 16, 933);
    m.ribbon_hamlet_along_spline(&splines[2], 0.56, 0.80, 16, 944);

    for &(rx, ry, rw, rh) in &[(104, 110, 4, 3), (103, 131, 4, 3), (128, 178, 5, 3), (88, 60, 4, 3)] {
        m.rect(rx, ry, rw, rh, TERRAIN_RUIN, 0);
    }
}

// ============================================================================
// MAP 1: BLACK FOREST // DARK STREAM (240x240 WARNO Heavy-Forest Stealth & CQB!)
//   - Dedicated WARNO heavily forested map where CLOSE COMBAT & STEALTH are key!
//   - Massive interconnected old-growth woodland (~45%+ forest coverage, ZERO
//     circular blobs!) carved by logging roads, narrow straight forestry
//     firebreaks, Dark Stream creek, two woodland lakes & logging towns!
// ============================================================================
fn build_black_forest(s: &mut SimState) {
    let mut m = MapWriter::new(s);

    // 1. Two Offset Woodland Lakes (balanced size & center distance!) + Dark Stream Inlet & Outflow Creeks!
    m.organic_lake(86, 70, 23, 18, 13);        // NW Dark Forest Lake
    m.organic_lake(154, 174, 24, 18, 37);      // SE Mill Pond Lake
    m.curved_river(0, 56, |y| (map1_north_inlet_x(y as f32).round() as i32, 2));
    m.curved_river(186, MAP_H as i32, |y| (map1_south_outflow_x(y as f32).round() as i32, 2));

    // 2. Winding Forest Highways, Logging Tracks, Bridges & Perpendicular Rocky Fords
    //    (ZERO giant empty concrete slabs! Cleanly skirts all town squares & car parks!)
    let splines = map_road_splines(1);
    m.stamp_road_splines(&splines);
    m.stamp_urban_features(1);

    // 3. Key Overwatch Timber Towers, Sawmills & Forest Crossroads Strongpoints (balanced West/East Bravo!)
    let map1_overwatch: [(i32, i32, i32, i32, u8, u8); 10] = [
        (37,  153, 3, 2, 3, BVAR_ARCOLOGY),   // Alpha West Sawmill Overwatch Tower
        (53,  152, 3, 2, 3, BVAR_COMMERCIAL), // Alpha East Boulevard Tower
        (106, 114, 3, 2, 3, BVAR_RELAY),      // West-Bravo Darkwood Watchtower (balances East-Bravo!)
        (108, 128, 3, 2, 2, BVAR_COMMERCIAL), // West-Bravo Crossroads Block
        (122, 108, 3, 2, 3, BVAR_RELAY),      // Darkwood Hub Central Forest Watchtower (3F!)
        (138, 106, 3, 2, 2, BVAR_COMMERCIAL), // Darkwood Square East Corner Block
        (186, 62,  3, 2, 3, BVAR_ARCOLOGY),   // Charlie Pine Outpost Square Tower
        (136, 42,  3, 2, 3, BVAR_RELAY),      // North Timber Dam Control Tower
        (108, 186, 3, 2, 2, BVAR_FACTORY),    // South Quarry Sawmill Foundry
        (78,  134, 3, 2, 2, BVAR_FACTORY),    // West-Approach Timber Mill
    ];
    for &(bx, by, bw, bh, st, var) in &map1_overwatch {
        let pad = if var == BVAR_FACTORY { TERRAIN_INDUSTRIAL } else { TERRAIN_PLAZA };
        m.try_building_paved(bx, by, bw, bh, st, var, 355, pad);
    }

    // 4. Forest Crossroads Towns, Ranger Villages & Compact Sawmill Yards (centered Bravo!)
    m.planned_city_district(48, 164, 21, 18, true, 1101);  // Alpha West Sawmill Town
    m.planned_city_district(198, 76, 19, 16, true, 1202);  // Charlie Pine Outpost
    m.planned_city_district(116, 120, 18, 15, true, 1303); // Bravo Darkwood Hub Village (centered!)
    m.planned_industrial_yard(138, 38, 15, 9, 1404);       // North Timber Dam Yard
    m.planned_industrial_yard(106, 198, 15, 11, 1505);     // South Quarry Sawmill Yard
    m.planned_city_district(180, 136, 12, 10, false, 1606);// East Forest Clearing Hamlet
    m.planned_city_district(72, 186, 11, 9, false, 1655);  // SW Lakeshore Hamlet

    // 5. Varied-Orientation Forest Clearing Agricultural Parcels w/ Aligned Boundary Hedgerows!
    m.stamp_farm_parcels(1);

    // 6. MASSIVE INTERCONNECTED OLD-GROWTH FORESTS (~45%+ woodland coverage — ZERO circular blobs!):
    //    Terrain-hugging timber expanses creating genuine WARNO heavy-forest stealth & CQB warfare!
    //    - Huge Western & Central-West Darkwood Ambush Timber (flanking Alpha -> Darkwood Hub!)
    m.shaped_woodland_poly(&[(6, 8), (94, 8), (82, 46), (56, 52), (6, 46)], 84, 1801);
    m.shaped_woodland_poly(&[(6, 98), (98, 98), (88, 146), (64, 138), (6, 136)], 82, 1802);
    //    - Giant Northern & North-East Deep Spruce Forest (flanking Timber Dam -> Charlie!)
    m.shaped_woodland_poly(&[(114, 8), (234, 8), (234, 52), (174, 54), (156, 36)], 84, 1803);
    //    - Huge Central-East & South-East Black Pine Sanctuary (massive stealth infantry corridor!)
    m.shaped_woodland_poly(&[(154, 102), (234, 100), (234, 232), (168, 232), (174, 162), (144, 146)], 86, 1804);
    //    - Huge Southern Quarry & SW Timber Belt (flanking South Quarry Woods!)
    m.shaped_woodland_poly(&[(6, 198), (154, 196), (162, 234), (6, 234)], 84, 1805);
    //    - Central Between-Lakes Ambush Forest Tongue (presses right against Bravo Darkwood Hub!)
    m.shaped_woodland_poly(&[(118, 60), (158, 58), (154, 96), (112, 92)], 80, 1806);
    m.shaped_woodland_poly(&[(76, 150), (122, 152), (118, 182), (72, 180)], 80, 1807);

    // 7. Authentic German Wald / WARNO Forestry Firebreaks (narrow straight stealth-ambush sightlines!)
    m.firebreak_cut(18, 108, 98, 108, 1);   // West Ambush Firebreak
    m.firebreak_cut(162, 128, 228, 128, 1); // East Deep-Spruce Firebreak
    m.firebreak_cut(188, 106, 188, 224, 1); // SE Sanctuary N-S Firebreak
    m.firebreak_cut(28, 214, 148, 214, 1);  // South Quarry Timber Firebreak
    m.firebreak_cut(128, 62, 152, 92, 1);   // Central Lake-Tongue Diagonal Firebreak

    // 8. Roadside Tree Avenues, Drainage Ditches & Forest Ribbon Hamlets!
    m.roadside_thicket_and_ditch(&splines[0], 0.24, 0.46,  1.0, true,  2901);
    m.roadside_thicket_and_ditch(&splines[0], 0.56, 0.78, -1.0, true,  2902);
    m.roadside_thicket_and_ditch(&splines[1], 0.14, 0.46,  1.0, false, 2903);
    m.roadside_thicket_and_ditch(&splines[2], 0.52, 0.82, -1.0, true,  2904);
    m.ribbon_hamlet_along_spline(&splines[0], 0.26, 0.44, 16, 1811);
    m.ribbon_hamlet_along_spline(&splines[0], 0.58, 0.78, 16, 1812);
    m.ribbon_hamlet_along_spline(&splines[2], 0.18, 0.42, 16, 1813);

    for &(rx, ry, rw, rh) in &[(118, 104, 4, 3), (140, 125, 4, 3), (104, 178, 4, 3), (144, 52, 4, 3)] {
        m.rect(rx, ry, rw, rh, TERRAIN_RUIN, 0);
    }
}

// ============================================================================
// MAP 2: BLACKOUT AIRFIELD // CANYON (240x240 WARNO Airport + Canyon River!)
//   - Sweeping DIAGONAL Military Airfield Runway & Cross-Taxiway ONLY (zero
//     unmotivated concrete slabs!) + winding Southern Canyon River!
//   - Boundary-hedgerow SW Agricultural Farmland + dense shaped NE Timber
//     Forest flanking the hangars & boneyard + riparian canyon tree lines!
// ============================================================================
fn build_blackout_airfield(s: &mut SimState) {
    let mut m = MapWriter::new(s);

    // 1. Winding Deep Southern Canyon River (W -> E across full width, sunken elev 0!)
    m.curved_creek_ew(0, MAP_W as i32, |x| {
        let cy = map2_canyon_y(x as f32).round() as i32;
        let hh = if x > 140 { 3 } else { 2 };
        (cy, hh)
    });

    // 2. Sweeping DIAGONAL Airbase Runway + Cross-Taxiway Apron (purposeful tarmac ONLY!)
    m.diagonal_tarmac_strip(
        MAP2_RUNWAY_MAIN.0, MAP2_RUNWAY_MAIN.1, MAP2_RUNWAY_MAIN.2, MAP2_RUNWAY_MAIN.3, MAP2_RUNWAY_MAIN.4,
    );
    m.diagonal_tarmac_strip(
        MAP2_RUNWAY_CROSS.0, MAP2_RUNWAY_CROSS.1, MAP2_RUNWAY_CROSS.2, MAP2_RUNWAY_CROSS.3, MAP2_RUNWAY_CROSS.4,
    );

    // 3. Curved Highways, Canyon Bridges, 3 Perpendicular Fords & Clean Urban Fighting Areas!
    //    (ZERO highways crossing the airstrip! ZERO giant blank industrial concrete slabs!)
    let splines = map_road_splines(2);
    m.stamp_road_splines(&splines);
    m.stamp_urban_features(2);

    // 4. Staggered Airbase Hangars, Control Tower, Radar Arrays & Fuel Tank Farm (all clear of runways!)
    let base_bldgs: [(i32, i32, i32, i32, u8, u8); 18] = [
        (114, 88,  3, 2, 3, BVAR_RELAY),    // Main Airfield Control Tower Spire overlooking X-runway!
        (82,  76,  4, 2, 1, BVAR_HANGAR),   // NW Armored Fighter Hangars
        (94,  82,  4, 2, 1, BVAR_HANGAR),
        (106, 88,  4, 2, 1, BVAR_HANGAR),
        (78,  118, 4, 2, 1, BVAR_HANGAR),   // South Apron Heavy Transport Hangars
        (98,  126, 4, 2, 1, BVAR_HANGAR),
        (142, 126, 4, 2, 1, BVAR_HANGAR),   // East-South Alert Hangar (balances West Apron!)
        (152, 96,  4, 2, 1, BVAR_HANGAR),   // East-North Alert Hangar (balances NW Apron!)
        (146, 106, 4, 2, 1, BVAR_HANGAR),   // East Alert Hangars
        (158, 114, 4, 2, 1, BVAR_HANGAR),
        (96,  48,  3, 2, 2, BVAR_FACTORY),  // West-North Timber Depot Warehouse (balances Sector N for Blue!)
        (104, 48,  3, 2, 2, BVAR_SILO),     // West-North Timber Depot Silo
        (134, 42,  3, 2, 2, BVAR_SILO),     // North Fuel Depot Tank Farm
        (142, 46,  3, 2, 2, BVAR_SILO),
        (126, 48,  3, 2, 2, BVAR_FACTORY),
        (196, 134, 3, 2, 3, BVAR_RELAY),    // East Radar Complex
        (38,  96,  4, 2, 2, BVAR_HANGAR),   // West Base Logistics Hangar
        (194, 204, 3, 2, 3, BVAR_ARCOLOGY), // SE Canyon Command Bunker
    ];
    for &(bx, by, bw, bh, st, var) in &base_bldgs {
        let hp = if var == BVAR_HANGAR { 380 } else if st == 3 { 360 } else { 310 };
        let pad = if matches!(var, BVAR_HANGAR | BVAR_SILO | BVAR_FACTORY) { TERRAIN_INDUSTRIAL } else { TERRAIN_PLAZA };
        m.try_building_paved(bx, by, bw, bh, st, var, hp, pad);
    }

    // 5. Compact Base Quarters & Industrial Yards (no wasted concrete expanses!)
    m.planned_industrial_yard(44, 102, 15, 12, 2101);       // West Hangar Yard
    m.planned_industrial_yard(200, 142, 17, 13, 2202);      // East Radar Yard
    m.planned_city_district(140, 46, 18, 13, true, 2303);   // North Fuel Village
    m.planned_city_district(126, 206, 17, 13, true, 2404);  // South Canyon Bridgehead Town
    m.planned_city_district(36, 42, 13, 10, false, 2505);   // NW Railhead Village
    m.planned_city_district(176, 174, 13, 10, false, 2555); // SE Perimeter Outpost

    // 6. Varied-Orientation SW Canyon-Valley Agricultural Parcels w/ Aligned Boundary Hedgerows!
    m.stamp_farm_parcels(2);

    // 7. Terrain-Conforming Shaped Woodlands (ZERO circular blobs!)
    //    - Massive NE Pine Timber Polygon hugging the airbase perimeter & North Highway!
    m.shaped_woodland_poly(&[(154, 8), (234, 8), (234, 104), (176, 102), (160, 74)], 80, 2701);
    //    - NW Perimeter Spruce Belt hugging north edge!
    m.shaped_woodland_poly(&[(54, 8), (124, 8), (118, 34), (58, 36)], 76, 2702);
    //    - SE Canyon Rim Forest hugging south-east edge (keeps Red's South Rim Hwy corridor clear!)
    m.shaped_woodland_poly(&[(198, 202), (234, 200), (234, 234), (190, 234)], 78, 2703);
    //    - South-East Runway Fringe Woods (screening Boneyard approach!)
    m.shaped_woodland_poly(&[(152, 152), (180, 150), (176, 172), (146, 168)], 72, 2704);

    // 8. Riparian Canyon Riverbank Tree Lines, Roadside Windbreaks & Sensible Copses!
    m.creekbank_treeline_ew(16, 118, |x| (map2_canyon_y(x as f32).round() as i32, 2), -1, 2801);
    m.creekbank_treeline_ew(142, 226, |x| (map2_canyon_y(x as f32).round() as i32, 3), 1, 2802);
    m.roadside_thicket_and_ditch(&splines[0], 0.16, 0.36,  1.0, true,  3901);
    m.roadside_thicket_and_ditch(&splines[0], 0.66, 0.86, -1.0, true,  3902);
    m.roadside_thicket_and_ditch(&splines[1], 0.16, 0.48,  1.0, false, 3903);
    m.roadside_thicket_and_ditch(&splines[2], 0.18, 0.46,  1.0, true,  3904);
    m.copse_cluster(84, 152, 6, 5, 3912);
    m.copse_cluster(164, 88, 6, 5, 3911);
    m.hedgerow(66, 134, 94, 144, true);

    // 9. Roadside Hamlets, Blast Revetments & Ruins
    m.ribbon_hamlet_along_spline(&splines[1], 0.16, 0.36, 16, 2711);
    m.ribbon_hamlet_along_spline(&splines[2], 0.56, 0.80, 16, 2712);

    // Blast revetments tucked cleanly on the grass apron shoulders (100% off the runway tarmac!)
    m.rect(96, 87, 6, 1, TERRAIN_WALL, 0);
    m.rect(130, 136, 6, 1, TERRAIN_WALL, 0);
    for &(rx, ry, rw, rh) in &[(130, 104, 4, 3), (104, 132, 4, 3), (168, 162, 5, 3)] {
        m.rect(rx, ry, rw, rh, TERRAIN_RUIN, 0);
    }
}
