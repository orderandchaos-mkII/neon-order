// ============================================================================
// NEON ORDER — Exhaustive Map Geometry Auditor & Zoomed Screenshot Inspector
// Scans all 3 maps for river/road/field/airstrip/urban-feature collisions and
// exports high-res regional + annotated overview PNGs for visual inspection.
// ============================================================================

use std::collections::BTreeSet;
use std::path::Path;

use neon_order::engine::maps::{
    dist_point_to_seg, map_farm_parcels, map_farmsteads, map_pylon_corridors, map_road_splines,
    map_ruin_landmarks, map_urban_features, point_in_poly_world, resolve_pylon_tile, FeatureKind,
    MAP2_RUNWAY_CROSS, MAP2_RUNWAY_MAIN, MAPS,
};
use neon_order::engine::replay::GameSession;
use neon_order::engine::types::*;
use neon_order::render::font::draw_text;
use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};
use neon_order::render::png_io::write_rgb_png;

#[derive(Clone)]
struct Issue {
    id: usize,
    category: &'static str,
    wx: i32,
    wy: i32,
    w_px: i32,
    h_px: i32,
    desc: String,
    col: u32,
}

fn draw_box(fb: &mut [u32], fw: usize, fh: usize, x0: i32, y0: i32, x1: i32, y1: i32, col: u32, thick: i32) {
    let fw_i = fw as i32;
    let fh_i = fh as i32;
    for t in 0..thick {
        let xa = (x0 - t).clamp(0, fw_i - 1);
        let xb = (x1 + t).clamp(0, fw_i - 1);
        let ya = (y0 - t).clamp(0, fh_i - 1);
        let yb = (y1 + t).clamp(0, fh_i - 1);
        for x in xa..=xb {
            if ya >= 0 && ya < fh_i { fb[(ya as usize) * fw + x as usize] = col; }
            if yb >= 0 && yb < fh_i { fb[(yb as usize) * fw + x as usize] = col; }
        }
        for y in ya..=yb {
            if xa >= 0 && xa < fw_i { fb[(y as usize) * fw + xa as usize] = col; }
            if xb >= 0 && xb < fw_i { fb[(y as usize) * fw + xb as usize] = col; }
        }
    }
}

fn fill_bg(fb: &mut [u32], fw: usize, fh: usize, x0: i32, y0: i32, w: i32, h: i32, col: u32) {
    let xa = x0.clamp(0, fw as i32);
    let xb = (x0 + w).clamp(0, fw as i32);
    let ya = y0.clamp(0, fh as i32);
    let yb = (y0 + h).clamp(0, fh as i32);
    for y in ya..yb {
        let row = (y as usize) * fw;
        for x in xa..xb {
            fb[row + x as usize] = col;
        }
    }
}

fn audit_map(map_id: i32) -> (GameSession, Vec<Issue>) {
    let mut sess = GameSession::new_on_map(0xA0D1_0000 + map_id as u32, 0, map_id);
    sess.sim.enable_red_ai = false;
    sess.state.phase = PHASE_BATTLE;
    // Clear units so terrain & infrastructure issues are 100% unobstructed
    for i in 0..MAX_UNITS {
        sess.state.u_active[i] = 0;
    }
    sess.state.unit_alive = 0;

    let s = &sess.state;
    let splines = map_road_splines(map_id);
    let feats = map_urban_features(map_id);
    let parcels = map_farm_parcels(map_id);

    let mut issues: Vec<Issue> = Vec::new();
    let mut next_id = 1usize;

    // 1. Check UrbanFeatures for Water or Road intrusions!
    for (fi, f) in feats.iter().enumerate() {
        let kind_name = match f.kind {
            FeatureKind::MainSquare => "MainSquare",
            FeatureKind::CarPark => "CarPark",
            FeatureKind::JunkYard => "JunkYard",
            FeatureKind::PocketPark => "PocketPark",
        };
        let mut water_tiles = 0usize;
        let mut road_tiles = 0usize;
        for ty in f.y0..(f.y0 + f.h) {
            for tx in f.x0..(f.x0 + f.w) {
                if tx < 0 || ty < 0 || tx >= MAP_W as i32 || ty >= MAP_H as i32 { continue; }
                let t = s.tile_type[(ty as usize) * MAP_W + tx as usize];
                if t == TERRAIN_WATER || t == TERRAIN_FORD { water_tiles += 1; }
                if t == TERRAIN_ROAD { road_tiles += 1; }
            }
        }
        // Also check spline geometry passing through the UrbanFeature rectangle!
        let fx0 = (f.x0 * TILE_PX) as f32;
        let fy0 = (f.y0 * TILE_PX) as f32;
        let fx1 = ((f.x0 + f.w) * TILE_PX) as f32;
        let fy1 = ((f.y0 + f.h) * TILE_PX) as f32;
        let mut spline_hits = Vec::new();
        for (si, sp) in splines.iter().enumerate() {
            let mut hit = false;
            for &(px, py) in &sp.pts {
                if px >= fx0 - sp.half_w_px * 0.4
                    && px <= fx1 + sp.half_w_px * 0.4
                    && py >= fy0 - sp.half_w_px * 0.4
                    && py <= fy1 + sp.half_w_px * 0.4
                {
                    hit = true;
                    break;
                }
            }
            if hit { spline_hits.push(si); }
        }
        if water_tiles > 0 {
            issues.push(Issue {
                id: next_id,
                category: "RIVER x URBAN",
                wx: (f.x0 + f.w / 2) * TILE_PX,
                wy: (f.y0 + f.h / 2) * TILE_PX,
                w_px: f.w * TILE_PX + 24,
                h_px: f.h * TILE_PX + 24,
                desc: format!(
                    "River cuts across {kind_name} #{fi} at ({},{}) {}x{} ({water_tiles} water tiles!)",
                    f.x0, f.y0, f.w, f.h
                ),
                col: 0xff2244,
            });
            next_id += 1;
        }
        if road_tiles > 0 || !spline_hits.is_empty() {
            issues.push(Issue {
                id: next_id,
                category: "ROAD x URBAN",
                wx: (f.x0 + f.w / 2) * TILE_PX,
                wy: (f.y0 + f.h / 2) * TILE_PX,
                w_px: f.w * TILE_PX + 24,
                h_px: f.h * TILE_PX + 24,
                desc: format!(
                    "Road spline {:?} clips/crosses {kind_name} #{fi} at ({},{}) ({road_tiles} road tiles)",
                    spline_hits, f.x0, f.y0
                ),
                col: 0xff8800,
            });
            next_id += 1;
        }
    }

    // 2. Check Road Splines crossing Water WITHOUT bridge/ford capability, OR crossing Tarmac Airstrip!
    for (si, sp) in splines.iter().enumerate() {
        let mut unbridged_water_pts: Vec<(f32, f32)> = Vec::new();
        let mut tarmac_pts: Vec<(f32, f32)> = Vec::new();
        let mut water_spans = 0usize;
        let mut in_water = false;
        let mut cur_water_len = 0usize;
        let mut long_water_pts: Vec<(f32, f32)> = Vec::new();

        for &(px, py) in &sp.pts {
            let tx = (px / 16.0).floor() as i32;
            let ty = (py / 16.0).floor() as i32;
            if tx < 0 || ty < 0 || tx >= MAP_W as i32 || ty >= MAP_H as i32 { continue; }
            let idx = (ty as usize) * MAP_W + tx as usize;
            let t = s.tile_type[idx];
            // Check original water (including elev==0 under bridges/fords!)
            let is_water_tile = t == TERRAIN_WATER || (s.tile_elev[idx] == 0 && (t == TERRAIN_ROAD || t == TERRAIN_FORD));
            if is_water_tile {
                if !in_water {
                    in_water = true;
                    water_spans += 1;
                    cur_water_len = 0;
                }
                cur_water_len += 1;
                if !sp.is_bridge_capable && !sp.is_ford_capable {
                    unbridged_water_pts.push((px, py));
                }
                if cur_water_len > 14 {
                    long_water_pts.push((px, py));
                }
            } else {
                in_water = false;
                cur_water_len = 0;
            }
            if t == TERRAIN_TARMAC {
                tarmac_pts.push((px, py));
            }
            // Also check immediate adjacent tarmac if spline overwrote tarmac to TERRAIN_ROAD!
            if map_id == 2 && !sp.is_dirt {
                let (ax, ay, bx, by, rhw) = MAP2_RUNWAY_MAIN;
                let (cx0, cy0, cx1, cy1, chw) = MAP2_RUNWAY_CROSS;
                let d_main = dist_point_to_seg(px, py, ax * 16.0, ay * 16.0, bx * 16.0, by * 16.0);
                let d_cross = dist_point_to_seg(px, py, cx0 * 16.0, cy0 * 16.0, cx1 * 16.0, cy1 * 16.0);
                if d_main < (rhw - 0.5) * 16.0 || d_cross < (chw - 0.5) * 16.0 {
                    tarmac_pts.push((px, py));
                }
            }
        }
        if !unbridged_water_pts.is_empty() {
            let mid = unbridged_water_pts[unbridged_water_pts.len() / 2];
            issues.push(Issue {
                id: next_id,
                category: "RIVER x ROAD (NO BRIDGE!)",
                wx: mid.0 as i32,
                wy: mid.1 as i32,
                w_px: 140,
                h_px: 140,
                desc: format!(
                    "Road spline #{si} ({}) hits river/lake with NO bridge/ford at tile ({},{}) ({} pts!)",
                    if sp.is_dirt { "dirt" } else { "hwy" },
                    (mid.0 / 16.0) as i32,
                    (mid.1 / 16.0) as i32,
                    unbridged_water_pts.len()
                ),
                col: 0xff2244,
            });
            next_id += 1;
        }
        if !long_water_pts.is_empty() || water_spans >= 2 {
            let mid = if !long_water_pts.is_empty() {
                long_water_pts[long_water_pts.len() / 2]
            } else {
                sp.pts[sp.pts.len() / 2]
            };
            issues.push(Issue {
                id: next_id,
                category: "AWKWARD RIVER-ROAD",
                wx: mid.0 as i32,
                wy: mid.1 as i32,
                w_px: 180,
                h_px: 160,
                desc: format!(
                    "Road spline #{si} crosses/scrapes water {water_spans} times (long_span={} pts) near ({},{})",
                    long_water_pts.len(),
                    (mid.0 / 16.0) as i32,
                    (mid.1 / 16.0) as i32
                ),
                col: 0xff44aa,
            });
            next_id += 1;
        }
        if !tarmac_pts.is_empty() {
            let mid = tarmac_pts[tarmac_pts.len() / 2];
            issues.push(Issue {
                id: next_id,
                category: "ROAD x AIRSTRIP",
                wx: mid.0 as i32,
                wy: mid.1 as i32,
                w_px: 220,
                h_px: 160,
                desc: format!(
                    "Highway spline #{si} cuts straight across airfield runway/taxiway near tile ({},{}) ({} pts!)",
                    (mid.0 / 16.0) as i32,
                    (mid.1 / 16.0) as i32,
                    tarmac_pts.len()
                ),
                col: 0xfacc15,
            });
            next_id += 1;
        }
    }

    // 3. Check FarmParcels crossed by Roads OR Rivers!
    let mut farm_road_clusters: Vec<(i32, i32, usize, usize)> = Vec::new();
    let mut farm_water_clusters: Vec<(i32, i32, usize)> = Vec::new();
    for (pi, p) in parcels.iter().enumerate() {
        let mut road_hit_splines: Vec<usize> = Vec::new();
        for (si, sp) in splines.iter().enumerate() {
            let mut hits = 0usize;
            for &(px, py) in &sp.pts {
                let dx = px - p.cx;
                let dy = py - p.cy;
                let lu = dx * p.cos_a + dy * p.sin_a;
                let lv = -dx * p.sin_a + dy * p.cos_a;
                if lu.abs() <= p.hw - 12.0 && lv.abs() <= p.hh - 12.0 {
                    hits += 1;
                }
            }
            if hits >= 2 {
                road_hit_splines.push(si);
            }
        }
        // Check water inside parcel interior
        let ext_x = p.hw * p.cos_a.abs() + p.hh * p.sin_a.abs();
        let ext_y = p.hw * p.sin_a.abs() + p.hh * p.cos_a.abs();
        let tx0 = (((p.cx - ext_x) / 16.0).floor() as i32).clamp(0, MAP_W as i32 - 1);
        let tx1 = (((p.cx + ext_x) / 16.0).ceil() as i32).clamp(0, MAP_W as i32 - 1);
        let ty0 = (((p.cy - ext_y) / 16.0).floor() as i32).clamp(0, MAP_H as i32 - 1);
        let ty1 = (((p.cy + ext_y) / 16.0).ceil() as i32).clamp(0, MAP_H as i32 - 1);
        let mut water_hits = 0usize;
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let dx = (tx * 16 + 8) as f32 - p.cx;
                let dy = (ty * 16 + 8) as f32 - p.cy;
                let lu = dx * p.cos_a + dy * p.sin_a;
                let lv = -dx * p.sin_a + dy * p.cos_a;
                if lu.abs() <= p.hw - 10.0 && lv.abs() <= p.hh - 10.0 {
                    let t = s.tile_type[(ty as usize) * MAP_W + tx as usize];
                    if t == TERRAIN_WATER || t == TERRAIN_FORD {
                        water_hits += 1;
                    }
                }
            }
        }
        if !road_hit_splines.is_empty() {
            farm_road_clusters.push((p.cx as i32, p.cy as i32, pi, road_hit_splines[0]));
        }
        if water_hits >= 3 {
            farm_water_clusters.push((p.cx as i32, p.cy as i32, pi));
        }
    }
    for &(wx, wy, pi, si) in &farm_road_clusters {
        issues.push(Issue {
            id: next_id,
            category: "ROAD x FIELD",
            wx,
            wy,
            w_px: 190,
            h_px: 160,
            desc: format!(
                "Road spline #{si} cuts across FarmParcel #{pi} centered at tile ({},{})",
                wx / 16, wy / 16
            ),
            col: 0x00ffaa,
        });
        next_id += 1;
    }
    for &(wx, wy, pi) in &farm_water_clusters {
        issues.push(Issue {
            id: next_id,
            category: "RIVER x FIELD",
            wx,
            wy,
            w_px: 190,
            h_px: 160,
            desc: format!(
                "River/Lake cuts through FarmParcel #{pi} centered at tile ({},{})",
                wx / 16, wy / 16
            ),
            col: 0x38bdf8,
        });
        next_id += 1;
    }

    // 4. Check Map 2 Airstrip for River/Water overlap!
    if map_id == 2 {
        let (ax, ay, bx, by, rhw) = MAP2_RUNWAY_MAIN;
        let (cx0, cy0, cx1, cy1, chw) = MAP2_RUNWAY_CROSS;
        let mut strip_water = Vec::new();
        for ty in 0..MAP_H as i32 {
            for tx in 0..MAP_W as i32 {
                let px = (tx * 16 + 8) as f32;
                let py = (ty * 16 + 8) as f32;
                let d_main = dist_point_to_seg(px, py, ax * 16.0, ay * 16.0, bx * 16.0, by * 16.0);
                let d_cross = dist_point_to_seg(px, py, cx0 * 16.0, cy0 * 16.0, cx1 * 16.0, cy1 * 16.0);
                if d_main <= (rhw + 1.0) * 16.0 || d_cross <= (chw + 1.0) * 16.0 {
                    let t = s.tile_type[(ty as usize) * MAP_W + tx as usize];
                    if t == TERRAIN_WATER || t == TERRAIN_FORD {
                        strip_water.push((tx, ty));
                    }
                }
            }
        }
        if !strip_water.is_empty() {
            let mid = strip_water[strip_water.len() / 2];
            issues.push(Issue {
                id: next_id,
                category: "RIVER x AIRSTRIP",
                wx: mid.0 * 16,
                wy: mid.1 * 16,
                w_px: 200,
                h_px: 160,
                desc: format!("River overlaps Map 2 airstrip near ({},{}) ({} tiles)", mid.0, mid.1, strip_water.len()),
                col: 0xff2244,
            });
            next_id += 1;
        }
    }

    // 5. Check buildings overlapping roads, water, or urban features!
    let nb = (s.bldg_count as usize).min(MAX_BUILDINGS);
    for b in 0..nb {
        if s.b_active[b] == 0 { continue; }
        let bx0 = (s.b_x[b] as i32 * 16) as f32;
        let by0 = (s.b_y[b] as i32 * 16) as f32;
        let bx1 = ((s.b_x[b] + s.b_w[b]) as i32 * 16) as f32;
        let by1 = ((s.b_y[b] + s.b_h[b]) as i32 * 16) as f32;
        for (si, sp) in splines.iter().enumerate() {
            let mut hit = false;
            for &(px, py) in &sp.pts {
                if px >= bx0 - sp.half_w_px * 0.5
                    && px <= bx1 + sp.half_w_px * 0.5
                    && py >= by0 - sp.half_w_px * 0.5
                    && py <= by1 + sp.half_w_px * 0.5
                {
                    hit = true;
                    break;
                }
            }
            if hit {
                issues.push(Issue {
                    id: next_id,
                    category: "ROAD x BLDG",
                    wx: ((bx0 + bx1) * 0.5) as i32,
                    wy: ((by0 + by1) * 0.5) as i32,
                    w_px: 100,
                    h_px: 100,
                    desc: format!(
                        "Road spline #{si} clips building #{b} at ({},{}) {}x{}",
                        s.b_x[b], s.b_y[b], s.b_w[b], s.b_h[b]
                    ),
                    col: 0xff5500,
                });
                next_id += 1;
                break;
            }
        }
    }

    // 6. Check EVERY road spline endpoint: must terminate at map edge, another road, OR an UrbanFeature entrance!
    //    AND check that ZERO trees (`TERRAIN_DENSE_COVER`/`TERRAIN_LIGHT_COVER`) grow over dirt tracks!
    for (si, sp) in splines.iter().enumerate() {
        if sp.pts.len() < 2 { continue; }
        for &(label, (ex, ey)) in &[("start", sp.pts[0]), ("end", *sp.pts.last().unwrap())] {
            let at_edge = ex <= 24.0 || ey <= 24.0 || ex >= (WORLD_W_PX as f32 - 24.0) || ey >= (WORLD_H_PX as f32 - 24.0);
            if at_edge { continue; }
            let mut connected = false;
            for (sj, other) in splines.iter().enumerate() {
                if sj == si { continue; }
                for &(ox, oy) in &other.pts {
                    if (ex - ox).hypot(ey - oy) <= 36.0 {
                        connected = true;
                        break;
                    }
                }
                if connected { break; }
            }
            if !connected {
                for f in feats {
                    let fx0 = (f.x0 * TILE_PX) as f32;
                    let fy0 = (f.y0 * TILE_PX) as f32;
                    let fx1 = ((f.x0 + f.w) * TILE_PX) as f32;
                    let fy1 = ((f.y0 + f.h) * TILE_PX) as f32;
                    let cx = ex.clamp(fx0, fx1);
                    let cy = ey.clamp(fy0, fy1);
                    if (ex - cx).hypot(ey - cy) <= 28.0 {
                        connected = true;
                        break;
                    }
                }
            }
            if !connected {
                for fs in map_farmsteads(map_id) {
                    let fcx = (fs.cx * TILE_PX + 8) as f32;
                    let fcy = (fs.cy * TILE_PX + 8) as f32;
                    if (ex - fcx).abs() <= 132.0 && (ey - fcy).abs() <= 120.0 {
                        connected = true;
                        break;
                    }
                }
            }
            if !connected {
                issues.push(Issue {
                    id: next_id,
                    category: "LOOSE ROAD END",
                    wx: ex as i32,
                    wy: ey as i32,
                    w_px: 120,
                    h_px: 120,
                    desc: format!(
                        "Road spline #{si} ({}) {label} dead-ends in open ground at ({},{})!",
                        if sp.is_dirt { "dirt" } else { "hwy" },
                        (ex / 16.0) as i32,
                        (ey / 16.0) as i32
                    ),
                    col: 0xf472b6,
                });
                next_id += 1;
            }
        }

        // Check that forest trees do NOT cover dirt tracks!
        if sp.is_dirt {
            let mut tree_hits = 0usize;
            let mut sample_pt = (0.0f32, 0.0f32);
            for &(px, py) in &sp.pts {
                let tx = (px / 16.0).floor() as i32;
                let ty = (py / 16.0).floor() as i32;
                if tx < 0 || ty < 0 || tx >= MAP_W as i32 || ty >= MAP_H as i32 { continue; }
                let t = s.tile_type[(ty as usize) * MAP_W + tx as usize];
                if t == TERRAIN_DENSE_COVER || t == TERRAIN_LIGHT_COVER {
                    if tree_hits == 0 { sample_pt = (px, py); }
                    tree_hits += 1;
                }
            }
            if tree_hits > 0 {
                issues.push(Issue {
                    id: next_id,
                    category: "TREES ON TRACK",
                    wx: sample_pt.0 as i32,
                    wy: sample_pt.1 as i32,
                    w_px: 140,
                    h_px: 140,
                    desc: format!(
                        "Forest trees overgrow dirt track #{si} ({tree_hits} pts) near ({},{})!",
                        (sample_pt.0 / 16.0) as i32,
                        (sample_pt.1 / 16.0) as i32
                    ),
                    col: 0x4ade80,
                });
                next_id += 1;
            }
        }
    }

    // 7. Check EVERY CarPark has a connecting paved access road within 24px of its perimeter!
    for (fi, f) in feats.iter().enumerate() {
        if f.kind != FeatureKind::CarPark { continue; }
        let fx0 = (f.x0 * TILE_PX) as f32;
        let fy0 = (f.y0 * TILE_PX) as f32;
        let fx1 = ((f.x0 + f.w) * TILE_PX) as f32;
        let fy1 = ((f.y0 + f.h) * TILE_PX) as f32;
        let mut has_access = false;
        for sp in &splines {
            if sp.is_dirt { continue; }
            for &(px, py) in &sp.pts {
                let cx = px.clamp(fx0, fx1);
                let cy = py.clamp(fy0, fy1);
                if (px - cx).hypot(py - cy) <= 24.0 {
                    has_access = true;
                    break;
                }
            }
            if has_access { break; }
        }
        if !has_access {
            issues.push(Issue {
                id: next_id,
                category: "ISOLATED CARPARK",
                wx: (f.x0 + f.w / 2) * TILE_PX,
                wy: (f.y0 + f.h / 2) * TILE_PX,
                w_px: f.w * TILE_PX + 24,
                h_px: f.h * TILE_PX + 24,
                desc: format!("CarPark #{fi} at ({},{}) has NO connecting road access!", f.x0, f.y0),
                col: 0x38bdf8,
            });
            next_id += 1;
        }
        // 8. Check EVERY CarPark is directly paired with a real host building within 5 tiles of its curb!
        let mut has_host_bldg = false;
        let nb = s.bldg_count as usize;
        for b in 0..nb {
            if s.b_active[b] == 0 { continue; }
            let bx0 = s.b_x[b] as i32;
            let by0 = s.b_y[b] as i32;
            let bx1 = bx0 + s.b_w[b] as i32;
            let by1 = by0 + s.b_h[b] as i32;
            let dx = (f.x0 - bx1).max(bx0 - (f.x0 + f.w)).max(0);
            let dy = (f.y0 - by1).max(by0 - (f.y0 + f.h)).max(0);
            if dx <= 5 && dy <= 5 {
                has_host_bldg = true;
                break;
            }
        }
        if !has_host_bldg {
            issues.push(Issue {
                id: next_id,
                category: "ORPHAN CARPARK",
                wx: (f.x0 + f.w / 2) * TILE_PX,
                wy: (f.y0 + f.h / 2) * TILE_PX,
                w_px: f.w * TILE_PX + 24,
                h_px: f.h * TILE_PX + 24,
                desc: format!("CarPark #{fi} at ({},{}) has NO adjacent host building!", f.x0, f.y0),
                col: 0xfb923c,
            });
            next_id += 1;
        }
    }

    // 9. Check ZERO power pylons collide with CarParks, Farmsteads, or Landmarks!
    let farms = map_farmsteads(map_id);
    let landmarks = map_ruin_landmarks(map_id);
    for (li, line) in map_pylon_corridors(map_id).iter().enumerate() {
        for (ni, node) in line.iter().enumerate() {
            if let Some((ptx, pty)) = resolve_pylon_tile(s, node.tx, node.ty) {
                let in_feat = feats.iter().any(|f| ptx >= f.x0 && ptx < f.x0 + f.w && pty >= f.y0 && pty < f.y0 + f.h);
                let in_farm = farms.iter().any(|fs| (ptx - fs.cx).abs() <= 7 && (pty - fs.cy).abs() <= 6);
                let on_lm = landmarks.iter().any(|lm| (ptx - lm.tx).abs() <= 2 && (pty - lm.ty).abs() <= 2);
                if in_feat || in_farm || on_lm {
                    issues.push(Issue {
                        id: next_id,
                        category: "PYLON OVERLAP",
                        wx: ptx * TILE_PX + 8,
                        wy: pty * TILE_PX + 8,
                        w_px: 96,
                        h_px: 96,
                        desc: format!("Pylon line #{li} node #{ni} at ({ptx},{pty}) overlaps feature/farm/landmark!"),
                        col: 0xef4444,
                    });
                    next_id += 1;
                }
            }
        }
    }

    // 10. Check EVERY Farmstead actually built >= 2 buildings (farmhouse + barn, ZERO empty slabs!)
    for (fi, fs) in farms.iter().enumerate() {
        let mut cnt = 0usize;
        let nb = s.bldg_count as usize;
        for b in 0..nb {
            if s.b_active[b] == 0 { continue; }
            let bcx = s.b_x[b] as i32 + s.b_w[b] as i32 / 2;
            let bcy = s.b_y[b] as i32 + s.b_h[b] as i32 / 2;
            if (bcx - fs.cx).abs() <= 7 && (bcy - fs.cy).abs() <= 6 {
                cnt += 1;
            }
        }
        if cnt < 2 {
            issues.push(Issue {
                id: next_id,
                category: "EMPTY FARMSTEAD",
                wx: fs.cx * TILE_PX + 8,
                wy: fs.cy * TILE_PX + 8,
                w_px: 180,
                h_px: 140,
                desc: format!("Farmstead #{fi} at ({},{}) only built {cnt}/2 buildings!", fs.cx, fs.cy),
                col: 0xfacc15,
            });
            next_id += 1;
        }
    }

    // 10b. Check Map 2 runway thresholds are 100% clear of ALL utility landmarks (`COVER 109..=118`)!
    if (map_id as usize) % NUM_MAPS == 2 {
        let (ax, ay, bx, by, rhw) = MAP2_RUNWAY_MAIN;
        let (cx0, cy0, cx1, cy1, chw) = MAP2_RUNWAY_CROSS;
        for lm in landmarks {
            if matches!(lm.cover_idx, 109..=118) {
                let dm = dist_point_to_seg(lm.tx as f32, lm.ty as f32, ax, ay, bx, by);
                let dc = dist_point_to_seg(lm.tx as f32, lm.ty as f32, cx0, cy0, cx1, cy1);
                if dm <= rhw + 2.0 || dc <= chw + 2.0 {
                    issues.push(Issue {
                        id: next_id,
                        category: "RUNWAY LANDMARK",
                        wx: lm.tx * TILE_PX + 8,
                        wy: lm.ty * TILE_PX + 8,
                        w_px: 120,
                        h_px: 120,
                        desc: format!("Utility landmark cover {} at ({},{}) encroaches Map 2 runway!", lm.cover_idx, lm.tx, lm.ty),
                        col: 0xef4444,
                    });
                    next_id += 1;
                }
            }
        }
    }

    // 11. Check ZERO overlapping capture zone polygons on EVERY map!
    let spec_map = &MAPS[(map_id as usize) % NUM_MAPS];
    for i in 0..spec_map.sectors.len() {
        for j in (i + 1)..spec_map.sectors.len() {
            let mut ov_cnt = 0usize;
            let mut sum_x = 0i64;
            let mut sum_y = 0i64;
            for ty in 0..MAP_H as i32 {
                let wy = (ty * TILE_PX + 8) as f32;
                for tx in 0..MAP_W as i32 {
                    let wx = (tx * TILE_PX + 8) as f32;
                    if point_in_poly_world(wx, wy, spec_map.sectors[i].poly)
                        && point_in_poly_world(wx, wy, spec_map.sectors[j].poly)
                    {
                        ov_cnt += 1;
                        sum_x += tx as i64;
                        sum_y += ty as i64;
                    }
                }
            }
            if ov_cnt > 0 {
                let cx = (sum_x / ov_cnt as i64) as i32;
                let cy = (sum_y / ov_cnt as i64) as i32;
                issues.push(Issue {
                    id: next_id,
                    category: "ZONE OVERLAP",
                    wx: cx * TILE_PX + 8,
                    wy: cy * TILE_PX + 8,
                    w_px: 240,
                    h_px: 180,
                    desc: format!(
                        "Capture zones '{}' and '{}' overlap on {} tiles around ({},{})!",
                        spec_map.sectors[i].name, spec_map.sectors[j].name, ov_cnt, cx, cy
                    ),
                    col: 0xef4444,
                });
                next_id += 1;
            }
        }
    }

    let _ = next_id;
    (sess, issues)
}

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/map_audit".to_string());
    std::fs::create_dir_all(&out_dir).expect("create map_audit dir");

    let mut renderer = PixelRenderer::with_size(1920, 1080);
    renderer.show_launch_menu = false;
    renderer.fog_of_war = false;
    renderer.rain_fx = false;
    let disp = DisplaySettings { win_w: 1920, win_h: 1080, ..DisplaySettings::default() };
    let empty = BTreeSet::new();

    for map_id in 0..NUM_MAPS as i32 {
        let (sess, issues) = audit_map(map_id);
        let spec = &MAPS[map_id as usize];
        println!("========================================================================");
        println!("MAP {map_id}: {} ({} programmatic issues found)", spec.name, issues.len());
        println!("========================================================================");
        for iss in &issues {
            println!("  #{:02} [{}] ({},{}) — {}", iss.id, iss.category, iss.wx / 16, iss.wy / 16, iss.desc);
        }

        // 1. Full Overview with numbered highlight boxes for EVERY issue!
        renderer.clear_cosmetics();
        renderer.set_zoom_instant(renderer.fit_overview_zoom());
        renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
        renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);

        let fw = renderer.fb_w;
        let fh = renderer.fb_h;
        for iss in &issues {
            let (sx, sy) = renderer.world_to_fb(iss.wx, iss.wy);
            let rx = ((iss.w_px as f32) * renderer.zoom * 0.55).max(16.0) as i32;
            let ry = ((iss.h_px as f32) * renderer.zoom * 0.35).max(12.0) as i32;
            draw_box(&mut renderer.fb, fw, fh, sx - rx, sy - ry, sx + rx, sy + ry, iss.col, 2);
            let tag = format!("#{}", iss.id);
            let tw = (tag.len() as i32) * 6 + 4;
            fill_bg(&mut renderer.fb, fw, fh, sx - rx, sy - ry - 11, tw, 10, 0x05080f);
            draw_text(&mut renderer.fb, fw, fh, sx - rx + 2, sy - ry - 10, &tag, iss.col, 1);
        }
        // Legend strip in top-left of overview
        fill_bg(&mut renderer.fb, fw, fh, 12, 34, 430, 14 * (issues.len().min(32) as i32 + 2), 0x070b14);
        draw_text(
            &mut renderer.fb, fw, fh, 18, 40,
            &format!("MAP {} AUDIT: {} ({} ISSUES)", map_id, spec.code, issues.len()),
            0xffffff, 1,
        );
        for (idx, iss) in issues.iter().take(32).enumerate() {
            let line = format!("#{:02} {}: ({},{})", iss.id, iss.category, iss.wx / 16, iss.wy / 16);
            draw_text(&mut renderer.fb, fw, fh, 18, 56 + (idx as i32) * 12, &line, iss.col, 1);
        }
        let ov_path = format!("{out_dir}/map{map_id}_overview_annotated.png");
        write_rgb_png(Path::new(&ov_path), fw, fh, &renderer.fb).expect("write overview");

        // 2. 4 High-Res Zoomed Regional Closeups (NW, NE, SW, SE + Center) at zoom 0.85x so we visually inspect EVERY corner!
        let regions: [(&str, i32, i32); 5] = [
            ("nw",     68 * 16,  68 * 16),
            ("ne",    172 * 16,  68 * 16),
            ("center",120 * 16, 120 * 16),
            ("sw",     68 * 16, 174 * 16),
            ("se",    172 * 16, 174 * 16),
        ];
        for &(rname, rx_w, ry_w) in &regions {
            renderer.set_zoom_instant(0.85);
            renderer.center_camera_on_world(rx_w, ry_w);
            renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
            // Annotate any issues visible in this regional closeup!
            for iss in &issues {
                let (sx, sy) = renderer.world_to_fb(iss.wx, iss.wy);
                if sx < -40 || sx > fw as i32 + 40 || sy < 30 || sy > fh as i32 - 80 { continue; }
                let bx = ((iss.w_px as f32) * renderer.zoom * 0.5).clamp(24.0, 140.0) as i32;
                let by = ((iss.h_px as f32) * renderer.zoom * 0.35).clamp(18.0, 100.0) as i32;
                draw_box(&mut renderer.fb, fw, fh, sx - bx, sy - by, sx + bx, sy + by, iss.col, 2);
                let tag = format!("#{} {}", iss.id, iss.category);
                let tw = (tag.len() as i32) * 6 + 6;
                fill_bg(&mut renderer.fb, fw, fh, sx - bx, sy - by - 12, tw, 11, 0x05080f);
                draw_text(&mut renderer.fb, fw, fh, sx - bx + 3, sy - by - 10, &tag, iss.col, 1);
            }
            let rp = format!("{out_dir}/map{map_id}_{rname}.png");
            write_rgb_png(Path::new(&rp), fw, fh, &renderer.fb).expect("write region");
        }
    }
    println!("Wrote annotated overviews + 15 zoomed regional closeups to {out_dir}");
}
