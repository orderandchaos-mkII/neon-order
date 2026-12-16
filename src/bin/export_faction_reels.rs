// ============================================================================
// NEON ORDER — Per-Faction Studio Showcase MP4 Exporter
//
// Renders 3 native 720x720 @ 25 FPS H.264 showcase reels (one per faction):
//   - AEGIS // PAX-0       (46 units) + "ASHES OF SECTOR 07" (Fulda Sprawl)
//   - FERRUM-9 // FOUNDRY  (46 units) + "RUST & JET WASH"    (Blackout Airfield)
//   - CHIMERA // VELVET NULL (45 units) + "DARK TIMBER"      (Black Forest)
//
// Each clip includes:
//   1. Native 720x720 true 24-bit RGB rendering (zero GIF dithering or upscale)
//   2. Live visual acid-rain streaks (`renderer.rain_fx = true`)
//   3. Real game stereo `RainAmbience` + frame-synchronized in-game weapon SFX
//      mixed cleanly beneath the faction's dedicated master `.ogg` map music
//   4. Smooth fade-to-black -> pure obsidian Faction Emblem End Title Card
//      (zero distracting battlefield behind title art!) -> smooth audio/video fadeout
//
// Usage:
//   cargo run --release --bin export_faction_reels
//   cargo run --release --bin export_faction_reels -- --faction aegis
// ============================================================================

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufWriter, Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcCommand, Stdio};
use std::time::Instant;

use image_webp::WebPDecoder;

use neon_order::audio::SoundEngine;
use neon_order::engine::math::FP_SHIFT;
use neon_order::engine::replay::GameSession;
use neon_order::engine::state::SimState;
use neon_order::engine::types::*;
use neon_order::render::framebuffer::*;
use neon_order::render::png_io::write_rgb_png;
use neon_order::render::ttf_font::{draw_ttf, draw_ttf_right, draw_ttf_shadow, measure_ttf, FontFace};

const SIZE: usize = 720;
const FPS: usize = 25;
const SR: u32 = 44_100;
const SAMPLES_PER_FRAME: usize = (SR as usize) / FPS; // Exact 1764 stereo frames/video frame!

#[derive(Clone, Copy)]
struct StageDef {
    map_id: i32,
    seed: u32,
    theater_label: &'static str,
    zone_label: &'static str,
    prefer_road: bool,
    prefer_forest: bool,
    prefer_tarmac: bool,
    prefer_industrial: bool,
}

const STAGES: [StageDef; 6] = [
    StageDef {
        map_id: 0,
        seed: 0x3D00_A101,
        theater_label: "FULDA SPRAWL",
        zone_label: "MAG-STREET CORRIDOR",
        prefer_road: true,
        prefer_forest: false,
        prefer_tarmac: false,
        prefer_industrial: false,
    },
    StageDef {
        map_id: 0,
        seed: 0x3D00_A102,
        theater_label: "FULDA SPRAWL",
        zone_label: "CIVIC PLAZA RUINS",
        prefer_road: false,
        prefer_forest: false,
        prefer_tarmac: false,
        prefer_industrial: true,
    },
    StageDef {
        map_id: 1,
        seed: 0x3D00_B201,
        theater_label: "BLACK FOREST",
        zone_label: "PINE HIGHWAY RIDGE",
        prefer_road: true,
        prefer_forest: true,
        prefer_tarmac: false,
        prefer_industrial: false,
    },
    StageDef {
        map_id: 1,
        seed: 0x3D00_B202,
        theater_label: "BLACK FOREST",
        zone_label: "TIMBERLINE CLEARING",
        prefer_road: false,
        prefer_forest: true,
        prefer_tarmac: false,
        prefer_industrial: false,
    },
    StageDef {
        map_id: 2,
        seed: 0x3D00_C301,
        theater_label: "BLACKOUT AIRFIELD",
        zone_label: "MAIN TARMAC RUNWAY",
        prefer_road: false,
        prefer_forest: false,
        prefer_tarmac: true,
        prefer_industrial: false,
    },
    StageDef {
        map_id: 2,
        seed: 0x3D00_C302,
        theater_label: "BLACKOUT AIRFIELD",
        zone_label: "HANGAR APRON",
        prefer_road: true,
        prefer_forest: false,
        prefer_tarmac: false,
        prefer_industrial: true,
    },
];

#[derive(Clone, Copy)]
struct FactionReelSpec {
    faction: u8,
    slug: &'static str,
    title: &'static str,
    doctrine: &'static str,
    accent: u32,
    music_path: &'static str,
    music_credit: &'static str,
    emblem_path: &'static str,
    out_filename: &'static str,
}

const FACTION_REELS: [FactionReelSpec; 3] = [
    FactionReelSpec {
        faction: FACTION_AEGIS,
        slug: "aegis",
        title: "AEGIS // PAX-0",
        doctrine: "PRECISION RAIL-ARMOR  ·  DRONE RECON",
        accent: 0x38bdf8,
        music_path: "assets/music/map0_fulda_sprawl.ogg",
        music_credit: "MUSIC: ASHES OF SECTOR 07  ·  FULDA SPRAWL",
        emblem_path: "assets/menu/emblem_aegis.webp",
        out_filename: "neon_order_aegis_46_units.mp4",
    },
    FactionReelSpec {
        faction: FACTION_FERRUM,
        slug: "ferrum",
        title: "FERRUM-9 // FOUNDRY",
        doctrine: "HEAVY STEEL  ·  THERMOBARIC ARTILLERY",
        accent: 0xfb923c,
        music_path: "assets/music/map2_blackout_airfield.ogg",
        music_credit: "MUSIC: RUST & JET WASH  ·  BLACKOUT AIRFIELD",
        emblem_path: "assets/menu/emblem_ferrum.webp",
        out_filename: "neon_order_ferrum_46_units.mp4",
    },
    FactionReelSpec {
        faction: FACTION_CHIMERA,
        slug: "chimera",
        title: "CHIMERA // VELVET NULL",
        doctrine: "STEALTH AMBUSH  ·  BIO-SONIC TERROR",
        accent: 0xc084fc,
        music_path: "assets/music/map1_black_forest.ogg",
        music_credit: "MUSIC: DARK TIMBER  ·  BLACK FOREST",
        emblem_path: "assets/menu/emblem_chimera.webp",
        out_filename: "neon_order_chimera_45_units.mp4",
    },
];

#[derive(Clone, Copy)]
struct StageCorridor {
    start_wx: i32,
    start_wy: i32,
    mid_wx: i32,
    mid_wy: i32,
    end_wx: i32,
    end_wy: i32,
    dir_x: i32,
    dir_y: i32,
}

fn is_tile_open_for_unit(sess: &GameSession, tx: i32, ty: i32) -> bool {
    if tx < 14 || ty < 14 || tx >= MAP_W as i32 - 14 || ty >= MAP_H as i32 - 14 {
        return false;
    }
    let idx = (ty as usize) * MAP_W + (tx as usize);
    if sess.state.tile_bldg[idx] != u16::MAX {
        return false;
    }
    let tt = sess.state.tile_type[idx];
    matches!(
        tt,
        TERRAIN_ROAD | TERRAIN_OPEN | TERRAIN_TARMAC | TERRAIN_INDUSTRIAL | TERRAIN_RUIN
    )
}

fn find_scenic_corridor(sess: &GameSession, st: StageDef) -> StageCorridor {
    let mut best_score = i32::MIN;
    let mut best = StageCorridor {
        start_wx: 90 * TILE_PX,
        start_wy: 54 * TILE_PX,
        mid_wx: 98 * TILE_PX,
        mid_wy: 62 * TILE_PX,
        end_wx: 103 * TILE_PX,
        end_wy: 67 * TILE_PX,
        dir_x: 1,
        dir_y: 1,
    };

    let dirs = [(1i32, 1i32), (1, 0), (0, 1)];
    for ty in (22..(MAP_H as i32 - 26)).step_by(3) {
        for tx in (22..(MAP_W as i32 - 26)).step_by(3) {
            for &(dx, dy) in &dirs {
                let mut ok = true;
                let mut lane_score = 0i32;
                let px = -dy;
                let py = dx;
                for step in -2..=12 {
                    let cx = tx + dx * step;
                    let cy = ty + dy * step;
                    if !is_tile_open_for_unit(sess, cx, cy) {
                        ok = false;
                        break;
                    }
                    for lat in -1..=1 {
                        if !is_tile_open_for_unit(sess, cx + px * lat, cy + py * lat) {
                            ok = false;
                            break;
                        }
                    }
                    if !ok {
                        break;
                    }
                    let tt = sess.state.tile_type[(cy as usize) * MAP_W + (cx as usize)];
                    if st.prefer_road && tt == TERRAIN_ROAD { lane_score += 24; }
                    if st.prefer_tarmac && tt == TERRAIN_TARMAC { lane_score += 26; }
                    if st.prefer_industrial && tt == TERRAIN_INDUSTRIAL { lane_score += 20; }
                    if !st.prefer_road && !st.prefer_tarmac && tt == TERRAIN_OPEN { lane_score += 10; }
                }
                if !ok {
                    continue;
                }
                let mut scenery = 0i32;
                let mut bldg_hits = 0i32;
                let mut forest_hits = 0i32;
                for step in -2..=11 {
                    for lat in -8i32..=8 {
                        if lat.abs() <= 1 { continue; }
                        let sx = tx + dx * step + px * lat;
                        let sy = ty + dy * step + py * lat;
                        if sx < 4 || sy < 4 || sx >= MAP_W as i32 - 4 || sy >= MAP_H as i32 - 4 { continue; }
                        let idx = (sy as usize) * MAP_W + (sx as usize);
                        let tt = sess.state.tile_type[idx];
                        if sess.state.tile_bldg[idx] != u16::MAX || tt == TERRAIN_BUILDING {
                            bldg_hits += 1;
                            scenery += if st.prefer_forest { 4 } else { 14 };
                        } else if tt == TERRAIN_DENSE_COVER {
                            forest_hits += 1;
                            let is_foreground = (px * lat + py * lat) >= 0;
                            if lat.abs() <= 2 || (is_foreground && lat.abs() <= 4) {
                                scenery -= 32;
                            } else {
                                scenery += if st.prefer_forest { 24 } else { 7 };
                            }
                        } else if tt == TERRAIN_RUIN || tt == TERRAIN_LIGHT_COVER {
                            scenery += 10;
                        } else if tt == TERRAIN_WATER || tt == TERRAIN_FORD {
                            scenery += 8;
                        } else if tt == TERRAIN_TARMAC && st.prefer_tarmac {
                            scenery += 10;
                        } else if tt == TERRAIN_INDUSTRIAL && st.prefer_industrial {
                            scenery += 12;
                        }
                    }
                }
                let diag_bonus = if dx == 1 && dy == 1 { 40 } else { 0 };
                let total = lane_score + scenery.min(480) + diag_bonus + (bldg_hits.min(18) * 3) + (forest_hits.min(28) * 3);
                if total > best_score {
                    best_score = total;
                    best = StageCorridor {
                        start_wx: tx * TILE_PX + TILE_PX / 2,
                        start_wy: ty * TILE_PX + TILE_PX / 2,
                        mid_wx: (tx + dx * 6) * TILE_PX + TILE_PX / 2,
                        mid_wy: (ty + dy * 6) * TILE_PX + TILE_PX / 2,
                        end_wx: (tx + dx * 10 + px) * TILE_PX + TILE_PX / 2,
                        end_wy: (ty + dy * 10 + py) * TILE_PX + TILE_PX / 2,
                        dir_x: dx,
                        dir_y: dy,
                    };
                }
            }
        }
    }
    best
}

fn find_clear_target_pos(
    s: &SimState,
    hwx: i32,
    hwy: i32,
    cor: StageCorridor,
    r_dist: i32,
    need_los: bool,
) -> (i32, i32) {
    let base_ang = (cor.dir_y as f32).atan2(cor.dir_x as f32);
    let offsets = [0.0f32, 0.35, -0.35, 0.70, -0.70, 1.10, -1.10, 1.55, -1.55, 2.1, -2.1, 2.7, -2.7, 3.14];
    for &da in &offsets {
        let a = base_ang + da;
        let dwx = (hwx + (a.cos() * (r_dist as f32)).round() as i32)
            .clamp(16 * TILE_PX, (MAP_W as i32 - 16) * TILE_PX);
        let dwy = (hwy + (a.sin() * (r_dist as f32)).round() as i32)
            .clamp(16 * TILE_PX, (MAP_H as i32 - 16) * TILE_PX);
        let actual_d = ((dwx - hwx) as f32).hypot((dwy - hwy) as f32) as i32;
        if actual_d < (r_dist * 82) / 100 {
            continue;
        }
        if !need_los {
            return (dwx, dwy);
        }
        let mut clear = true;
        let steps = (actual_d / 10).clamp(6, 48);
        for st in 1..=steps {
            let wx = hwx + ((dwx - hwx) * st) / steps;
            let wy = hwy + ((dwy - hwy) * st) / steps;
            let tx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
            let ty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
            let idx = ty * MAP_W + tx;
            let tt = s.tile_type[idx];
            if s.tile_bldg[idx] != u16::MAX
                || tt == TERRAIN_BUILDING
                || tt == TERRAIN_WALL
                || tt == TERRAIN_DENSE_COVER
                || tt == TERRAIN_WATER
            {
                clear = false;
                break;
            }
        }
        if clear {
            return (dwx, dwy);
        }
    }
    let dwx = (hwx + (base_ang.cos() * (r_dist as f32)).round() as i32)
        .clamp(16 * TILE_PX, (MAP_W as i32 - 16) * TILE_PX);
    let dwy = (hwy + (base_ang.sin() * (r_dist as f32)).round() as i32)
        .clamp(16 * TILE_PX, (MAP_H as i32 - 16) * TILE_PX);
    (dwx, dwy)
}

fn corridor_init_heading(cor: StageCorridor) -> i16 {
    match (cor.dir_x, cor.dir_y) {
        (1, 0) => 0,
        (1, 1) => 32,
        (0, 1) => 64,
        (-1, 1) => 96,
        (-1, 0) => 128,
        (-1, -1) => 160,
        (0, -1) => 192,
        (1, -1) => 224,
        _ => 32,
    }
}

/// Guaranteed cross-faction enemy target selection for ALL 137 unit clips & reels.
/// Never pits a faction against itself, and matches target domain (AIR / SEAD / Armor / Infantry)!
fn pick_rival_target_type(def: &UnitDef) -> u8 {
    let is_anti_armor = matches!(def.dmg_family, DMG_KINETIC_AP | DMG_HEAT_AT);
    let dt = match (def.faction, def.target_domain) {
        // AEGIS fights FERRUM-9 (high-contrast rust-orange/steel rival!)
        (FACTION_AEGIS, TARGET_AIR) => 45,   // FERRUM Moth Survey Drone
        (FACTION_AEGIS, TARGET_SEAD) => 58,  // FERRUM Shredder Quad-23 Radar AA
        (FACTION_AEGIS, _) => if is_anti_armor { 50 } else { 35 }, // FERRUM Moloch-80U MBT / Rivet-Husk Swarm
        // FERRUM-9 fights AEGIS (high-contrast ceramic-white/cyan rival!)
        (FACTION_FERRUM, TARGET_AIR) => 4,   // AEGIS Kestrel Drone
        (FACTION_FERRUM, TARGET_SEAD) => 27, // AEGIS Halcyon 35mm Flak Radar AA
        (FACTION_FERRUM, _) => if is_anti_armor { 19 } else { UTYPE_BREACHER }, // AEGIS Paladin MBT / Breachers
        // CHIMERA fights AEGIS armor/air/radar & FERRUM infantry (zero Chimera-on-Chimera!)
        (_, TARGET_AIR) => 4,                // AEGIS Kestrel Drone
        (_, TARGET_SEAD) => 27,              // AEGIS Halcyon 35mm Flak Radar AA
        (_, _) => if is_anti_armor { 19 } else { 35 }, // AEGIS Paladin MBT / FERRUM Rivet-Husk Swarm
    };
    debug_assert_ne!(UNIT_DEFS[dt as usize].faction, def.faction, "rival target must be a different faction");
    dt
}

/// Minimum distance from point `(px, py)` to line segment `(ax, ay) -> (bx, by)`.
fn point_seg_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let len2 = abx * abx + aby * aby;
    if len2 < 1e-3 {
        return (px - ax).hypot(py - ay);
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len2).clamp(0.0, 1.0);
    (px - (ax + abx * t)).hypot(py - (ay + aby * t))
}

/// Phase-1 advance waypoint clamped cleanly short of any enemy unit so fast tanks/APCs NEVER drive into it.
fn safe_advance_waypoint(cor: StageCorridor, target_spec: Option<(i32, i32, u8)>) -> (i32, i32) {
    let Some((dwx, dwy, _)) = target_spec else {
        return (cor.mid_wx, cor.mid_wy);
    };
    let dx = (cor.mid_wx - cor.start_wx) as f32;
    let dy = (cor.mid_wy - cor.start_wy) as f32;
    // Keep Phase 1 march waypoint at least 66px clear of the enemy target!
    let mut best_t = 1.0f32;
    for step in (2..=10).rev() {
        let t = (step as f32) / 10.0;
        let wx = cor.start_wx as f32 + dx * t;
        let wy = cor.start_wy as f32 + dy * t;
        let d_end = (wx - dwx as f32).hypot(wy - dwy as f32);
        let d_seg = point_seg_dist(dwx as f32, dwy as f32, cor.start_wx as f32, cor.start_wy as f32, wx, wy);
        if d_end >= 66.0 && d_seg >= 62.0 {
            best_t = t;
            break;
        }
        best_t = 0.25;
    }
    (
        (cor.start_wx as f32 + dx * best_t).round() as i32,
        (cor.start_wy as f32 + dy * best_t).round() as i32,
    )
}

/// Phase-3 flank maneuver waypoint: peels laterally/obliquely clear of buildings & water AND keeps
/// the entire travel path >= 60px away from any defending enemy target (zero drive-through collisions!).
fn safe_flank_waypoint(
    s: &SimState,
    hero_wx: i32,
    hero_wy: i32,
    cor: StageCorridor,
    target_spec: Option<(i32, i32, u8)>,
) -> (i32, i32) {
    let Some((dwx, dwy, _)) = target_spec else {
        return (cor.end_wx, cor.end_wy);
    };
    let seg_clear_of_enemy = |tx: i32, ty: i32| -> bool {
        let d_seg = point_seg_dist(dwx as f32, dwy as f32, hero_wx as f32, hero_wy as f32, tx as f32, ty as f32);
        let d_end = ((tx - dwx) as f32).hypot((ty - dwy) as f32);
        d_seg >= 60.0 && d_end >= 64.0
    };
    let path_passable = |tx: i32, ty: i32| -> bool {
        for st in 1..=8 {
            let wx = hero_wx + ((tx - hero_wx) * st) / 8;
            let wy = hero_wy + ((ty - hero_wy) * st) / 8;
            let gx = wx / TILE_PX;
            let gy = wy / TILE_PX;
            if gx < 14 || gy < 14 || gx >= MAP_W as i32 - 14 || gy >= MAP_H as i32 - 14 {
                return false;
            }
            let idx = (gy as usize) * MAP_W + (gx as usize);
            let tt = s.tile_type[idx];
            if s.tile_bldg[idx] != u16::MAX
                || matches!(tt, TERRAIN_BUILDING | TERRAIN_WALL | TERRAIN_WATER)
            {
                return false;
            }
        }
        true
    };

    // If the standard corridor end doesn't come anywhere near the enemy (e.g. off-screen long-range target), use it!
    if seg_clear_of_enemy(cor.end_wx, cor.end_wy) && path_passable(cor.end_wx, cor.end_wy) {
        return (cor.end_wx, cor.end_wy);
    }

    // Otherwise peel off laterally / obliquely at 55-80px keeping standoff distance from the enemy!
    let base_ang = (cor.dir_y as f32).atan2(cor.dir_x as f32);
    let cand_angles = [1.15f32, -1.15, 1.55, -1.55, 2.05, -2.05, 0.85, -0.85, 2.65, -2.65];
    for &dist in &[68.0f32, 54.0, 44.0] {
        for &da in &cand_angles {
            let a = base_ang + da;
            let wx = (hero_wx + (a.cos() * dist).round() as i32)
                .clamp(16 * TILE_PX, (MAP_W as i32 - 16) * TILE_PX);
            let wy = (hero_wy + (a.sin() * dist).round() as i32)
                .clamp(16 * TILE_PX, (MAP_H as i32 - 16) * TILE_PX);
            if seg_clear_of_enemy(wx, wy) && path_passable(wx, wy) {
                return (wx, wy);
            }
        }
    }
    // Fallback: tactical pull-back along reverse corridor vector
    let rx = (hero_wx - cor.dir_x * 42).clamp(16 * TILE_PX, (MAP_W as i32 - 16) * TILE_PX);
    let ry = (hero_wy - cor.dir_y * 42).clamp(16 * TILE_PX, (MAP_H as i32 - 16) * TILE_PX);
    (rx, ry)
}

fn assign_stage_idx(uid: usize, def: &UnitDef) -> usize {
    if def.is_air {
        match uid % 3 {
            0 => 4,
            1 => 2,
            _ => 0,
        }
    } else if matches!(def.chassis_kind, CHASSIS_INF_SNIPER | CHASSIS_INF_PHASE | CHASSIS_VEH_SCOUT) {
        if uid % 2 == 0 { 2 } else { 3 }
    } else {
        (uid + (def.faction as usize) * 2) % STAGES.len()
    }
}

fn blend_rect_alpha(fb: &mut [u32], w: usize, h: usize, x0: i32, y0: i32, rw: i32, rh: i32, rgb: u32, alpha: u32) {
    let rx0 = x0.max(0) as usize;
    let ry0 = y0.max(0) as usize;
    let rx1 = (x0 + rw).min(w as i32).max(0) as usize;
    let ry1 = (y0 + rh).min(h as i32).max(0) as usize;
    let sr = (rgb >> 16) & 0xff;
    let sg = (rgb >> 8) & 0xff;
    let sb = rgb & 0xff;
    let inv = 255 - alpha;
    for y in ry0..ry1 {
        let row = y * w;
        for x in rx0..rx1 {
            let dst = fb[row + x];
            let dr = (dst >> 16) & 0xff;
            let dg = (dst >> 8) & 0xff;
            let db = dst & 0xff;
            let rr = (dr * inv + sr * alpha) >> 8;
            let rg = (dg * inv + sg * alpha) >> 8;
            let rb = (db * inv + sb * alpha) >> 8;
            fb[row + x] = (rr << 16) | (rg << 8) | rb;
        }
    }
}

fn draw_ttf_centered(
    fb: &mut [u32],
    w: usize,
    h: usize,
    y: i32,
    text: &str,
    face: FontFace,
    px: f32,
    rgb: u32,
    tracking: f32,
    shadow: bool,
) {
    let (tw, _) = measure_ttf(text, face, px, tracking);
    let x = ((w as i32) - tw) / 2;
    if shadow {
        draw_ttf_shadow(fb, w, h, x, y, text, face, px, rgb, tracking);
    } else {
        draw_ttf(fb, w, h, x, y, text, face, px, rgb, tracking);
    }
}

fn stamp_dossier_overlay(
    fb: &mut [u32],
    w: usize,
    h: usize,
    def: &UnitDef,
    fac: &FactionReelSpec,
    stage: StageDef,
    phase_tag: &str,
    unit_ord: usize,
    unit_total: usize,
) {
    let title = format!("{}  [{}]", def.name, def.code);
    let sub = format!("{}  ·  {}", def.role, stage.theater_label);

    let (tw, _) = measure_ttf(&title, FontFace::GroteskBold, 21.0, 0.45);
    let (sw, _) = measure_ttf(&sub, FontFace::MonoReg, 12.2, 0.30);
    let card_w = (tw.max(sw).max(260) + 34).min(w as i32 - 32);
    let card_h = 74;
    let x0 = 14;
    let y0 = 14;

    blend_rect_alpha(fb, w, h, x0, y0, card_w, card_h, 0x070a10, 206);
    blend_rect_alpha(fb, w, h, x0, y0, card_w, 1, fac.accent, 118);
    blend_rect_alpha(fb, w, h, x0, y0 + card_h - 1, card_w, 1, 0x334155, 130);
    blend_rect_alpha(fb, w, h, x0, y0, 4, card_h, fac.accent, 255);

    let fac_line = format!("{}  ·  #{:03}  ({:02}/{:02})", fac.title, def.id, unit_ord, unit_total);
    draw_ttf(fb, w, h, x0 + 14, y0 + 8, &fac_line, FontFace::MonoBold, 11.8, fac.accent, 0.75);
    draw_ttf_shadow(fb, w, h, x0 + 14, y0 + 24, &title, FontFace::GroteskBold, 21.0, 0xf1f5f9, 0.45);
    draw_ttf(fb, w, h, x0 + 14, y0 + 51, &sub, FontFace::MonoReg, 12.2, 0x94a3b8, 0.30);

    let pill_txt = format!("{phase_tag}  ·  {}", stage.zone_label);
    let (pw, _) = measure_ttf(&pill_txt, FontFace::MonoBold, 11.5, 0.55);
    let pill_w = pw + 20;
    let py0 = h as i32 - 36;
    blend_rect_alpha(fb, w, h, 14, py0, pill_w, 22, 0x070a10, 188);
    blend_rect_alpha(fb, w, h, 14, py0, 3, 22, fac.accent, 230);
    draw_ttf(fb, w, h, 23, py0 + 5, &pill_txt, FontFace::MonoBold, 11.5, 0xcbd5e1, 0.55);

    let wm = "NEON ORDER";
    let (ww, _) = measure_ttf(wm, FontFace::GroteskBold, 15.0, 1.5);
    blend_rect_alpha(fb, w, h, w as i32 - ww - 28, py0 - 1, ww + 16, 24, 0x070a10, 160);
    draw_ttf_right(fb, w, h, w as i32 - 20, py0 + 3, wm, FontFace::GroteskBold, 15.0, 0xe2e8f0, 1.5);

    blend_rect_alpha(fb, w, h, 0, 0, w as i32, 1, 0x1e293b, 140);
    blend_rect_alpha(fb, w, h, 0, h as i32 - 1, w as i32, 1, 0x1e293b, 140);
}

fn load_webp_rgb(path: &str) -> Option<(usize, usize, Vec<u8>)> {
    let bytes = fs::read(path).ok()?;
    let mut dec = WebPDecoder::new(Cursor::new(bytes)).ok()?;
    let (w, h) = dec.dimensions();
    let has_a = dec.has_alpha();
    let mut buf = vec![0u8; dec.output_buffer_size()?];
    dec.read_image(&mut buf).ok()?;
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    if has_a {
        for ch in buf.chunks_exact(4) {
            rgb.push(ch[0]);
            rgb.push(ch[1]);
            rgb.push(ch[2]);
        }
    } else {
        rgb = buf;
    }
    Some((w as usize, h as usize, rgb))
}

fn blit_emblem_medallion(
    fb: &mut [u32],
    w: usize,
    _h: usize,
    emblem: &(usize, usize, Vec<u8>),
    emb_cx: i32,
    emb_cy: i32,
    emb_sz: i32,
    accent: u32,
    pulse: f32,
) {
    let (ew, eh, ergb) = emblem;
    let ar = ((accent >> 16) & 0xff) as f32;
    let ag = ((accent >> 8) & 0xff) as f32;
    let ab = (accent & 0xff) as f32;
    let emb_r = (emb_sz as f32) * 0.48;
    let x0 = emb_cx - emb_sz / 2;
    let y0 = emb_cy - emb_sz / 2;
    for py in 0..emb_sz {
        let dy = (py as f32 + 0.5) - (emb_sz as f32) * 0.5;
        let sy_f = (py as f32 + 0.5) * (*eh as f32) / (emb_sz as f32) - 0.5;
        let sy0 = (sy_f.floor() as i32).clamp(0, *eh as i32 - 1) as usize;
        let sy1 = (sy0 + 1).min(*eh - 1);
        let fy = (sy_f - sy0 as f32).clamp(0.0, 1.0);
        let dst_y = (y0 + py) as usize;
        let row = dst_y * w;
        for px in 0..emb_sz {
            let dx = (px as f32 + 0.5) - (emb_sz as f32) * 0.5;
            let dist = dx.hypot(dy);
            if dist > emb_r + 3.0 {
                continue;
            }
            let sx_f = (px as f32 + 0.5) * (*ew as f32) / (emb_sz as f32) - 0.5;
            let sx0 = (sx_f.floor() as i32).clamp(0, *ew as i32 - 1) as usize;
            let sx1 = (sx0 + 1).min(*ew - 1);
            let fx = (sx_f - sx0 as f32).clamp(0.0, 1.0);

            let samp = |xx: usize, yy: usize, c: usize| -> f32 {
                ergb[(yy * (*ew) + xx) * 3 + c] as f32
            };
            let bilerp = |c: usize| -> f32 {
                let a = samp(sx0, sy0, c) * (1.0 - fx) + samp(sx1, sy0, c) * fx;
                let b = samp(sx0, sy1, c) * (1.0 - fx) + samp(sx1, sy1, c) * fx;
                a * (1.0 - fy) + b * fy
            };
            let sr = bilerp(0);
            let sg = bilerp(1);
            let sb = bilerp(2);

            let circ = ((emb_r - dist) / 8.0).clamp(0.0, 1.0);
            let lum = (sr + sg + sb) * (1.0 / 765.0);
            let alpha = (circ * (0.45 + 0.55 * (lum * 4.5).clamp(0.0, 1.0))).clamp(0.0, 1.0);

            let dst = fb[row + (x0 + px) as usize];
            let dr = ((dst >> 16) & 0xff) as f32;
            let dg = ((dst >> 8) & 0xff) as f32;
            let db = (dst & 0xff) as f32;
            let mut rr = dr * (1.0 - alpha) + sr * alpha;
            let mut rg = dg * (1.0 - alpha) + sg * alpha;
            let mut rb = db * (1.0 - alpha) + sb * alpha;

            let ring_d = (dist - (emb_r - 1.0)).abs();
            if ring_d < 2.2 {
                let ri = (1.0 - ring_d / 2.2) * 0.72 * pulse;
                rr = (rr + ar * ri).min(255.0);
                rg = (rg + ag * ri).min(255.0);
                rb = (rb + ab * ri).min(255.0);
            }

            fb[row + (x0 + px) as usize] =
                ((rr as u32) << 16) | ((rg as u32) << 8) | (rb as u32);
        }
    }
}

/// Crisp obsidian-black Faction Section Split Card (used between factions in the 30s showreel!).
fn render_faction_split_card(
    fac: &FactionReelSpec,
    emblem: Option<&(usize, usize, Vec<u8>)>,
    pulse_phase: f32,
) -> Vec<u32> {
    let w = SIZE;
    let h = SIZE;
    let mut fb = vec![0x05080fu32; w * h];
    let ar = ((fac.accent >> 16) & 0xff) as f32;
    let ag = ((fac.accent >> 8) & 0xff) as f32;
    let ab = (fac.accent & 0xff) as f32;
    let pulse = 0.90 + 0.10 * pulse_phase.sin();

    let gx = (w as f32) * 0.5;
    let gy = 278.0f32;
    for y in 0..h {
        let dy = (y as f32) - gy;
        let row = y * w;
        for x in 0..w {
            let dx = (x as f32) - gx;
            let radial = (1.0 - dx.hypot(dy) / 280.0).max(0.0).powf(2.1) * 0.18 * pulse;
            let r = (5.0 + ar * radial).clamp(0.0, 255.0) as u32;
            let g = (8.0 + ag * radial).clamp(0.0, 255.0) as u32;
            let b = (15.0 + ab * radial).clamp(0.0, 255.0) as u32;
            fb[row + x] = (r << 16) | (g << 8) | b;
        }
    }

    let m = 28i32;
    let fw = (w as i32) - m * 2;
    let fh = (h as i32) - m * 2;
    blend_rect_alpha(&mut fb, w, h, m, m, fw, 1, 0x334155, 130);
    blend_rect_alpha(&mut fb, w, h, m, m + fh - 1, fw, 1, 0x334155, 130);
    blend_rect_alpha(&mut fb, w, h, m, m, 1, fh, 0x334155, 130);
    blend_rect_alpha(&mut fb, w, h, m + fw - 1, m, 1, fh, 0x334155, 130);
    let cl = 28i32;
    for &(cx, cy, dx, dy) in &[(m, m, 1, 1), (m + fw - 1, m, -1, 1), (m, m + fh - 1, 1, -1), (m + fw - 1, m + fh - 1, -1, -1)] {
        let hx = if dx > 0 { cx } else { cx - cl + 1 };
        let vy = if dy > 0 { cy } else { cy - cl + 1 };
        blend_rect_alpha(&mut fb, w, h, hx, cy, cl, 2, fac.accent, 240);
        blend_rect_alpha(&mut fb, w, h, cx, vy, 2, cl, fac.accent, 240);
    }

    if let Some(emb) = emblem {
        blit_emblem_medallion(&mut fb, w, h, emb, (w as i32) / 2, 266, 204, fac.accent, pulse);
    }

    let bar_w = 240i32;
    let bar_x = (w as i32 - bar_w) / 2;
    draw_ttf_centered(&mut fb, w, h, 404, fac.title, FontFace::GroteskBold, 42.0, 0xf8fafc, 3.0, true);
    blend_rect_alpha(&mut fb, w, h, bar_x, 464, bar_w, 3, fac.accent, 240);
    draw_ttf_centered(&mut fb, w, h, 486, fac.doctrine, FontFace::MonoBold, 14.5, fac.accent, 1.1, false);
    fb
}

/// Pure obsidian-black Grand End Title Screen featuring ALL 3 Faction Emblems + NEON ORDER!
fn render_grand_end_title_screen(
    emblems: &[Option<(usize, usize, Vec<u8>)>; 3],
    pulse_phase: f32,
) -> Vec<u32> {
    let w = SIZE;
    let h = SIZE;
    let mut fb = vec![0x05080fu32; w * h];
    let pulse = 0.90 + 0.10 * pulse_phase.sin();

    // Subtle tri-faction ambient glow behind the three emblems
    let centers = [(186.0f32, 214.0f32, 0x38bdf8u32), (360.0, 214.0, 0xfb923c), (534.0, 214.0, 0xc084fc)];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut r = 5.0f32;
            let mut g = 8.0f32;
            let mut b = 15.0f32;
            for &(cx, cy, col) in &centers {
                let d = (x as f32 - cx).hypot(y as f32 - cy);
                let g_w = (1.0 - d / 195.0).max(0.0).powf(2.3) * 0.13 * pulse;
                r += ((col >> 16) & 0xff) as f32 * g_w;
                g += ((col >> 8) & 0xff) as f32 * g_w;
                b += (col & 0xff) as f32 * g_w;
            }
            fb[row + x] = ((r.min(255.0) as u32) << 16) | ((g.min(255.0) as u32) << 8) | (b.min(255.0) as u32);
        }
    }

    let m = 28i32;
    let fw = (w as i32) - m * 2;
    let fh = (h as i32) - m * 2;
    blend_rect_alpha(&mut fb, w, h, m, m, fw, 1, 0x334155, 130);
    blend_rect_alpha(&mut fb, w, h, m, m + fh - 1, fw, 1, 0x334155, 130);
    blend_rect_alpha(&mut fb, w, h, m, m, 1, fh, 0x334155, 130);
    blend_rect_alpha(&mut fb, w, h, m + fw - 1, m, 1, fh, 0x334155, 130);
    let cl = 26i32;
    for &(cx, cy, dx, dy, col) in &[
        (m, m, 1, 1, 0x38bdf8u32),
        (m + fw - 1, m, -1, 1, 0xc084fc),
        (m, m + fh - 1, 1, -1, 0x38bdf8),
        (m + fw - 1, m + fh - 1, -1, -1, 0xc084fc),
    ] {
        let hx = if dx > 0 { cx } else { cx - cl + 1 };
        let vy = if dy > 0 { cy } else { cy - cl + 1 };
        blend_rect_alpha(&mut fb, w, h, hx, cy, cl, 2, col, 235);
        blend_rect_alpha(&mut fb, w, h, cx, vy, 2, cl, col, 235);
    }

    draw_ttf_centered(&mut fb, w, h, 62, "THREE FACTIONS  ·  ONE BATTLEFIELD", FontFace::MonoBold, 12.5, 0x94a3b8, 1.8, false);

    // Three luminous faction medallions side-by-side!
    let emb_specs = [(186i32, 0x38bdf8u32, "AEGIS"), (360, 0xfb923c, "FERRUM-9"), (534, 0xc084fc, "CHIMERA")];
    for (i, &(ecx, col, lbl)) in emb_specs.iter().enumerate() {
        if let Some(ref emb) = emblems[i] {
            blit_emblem_medallion(&mut fb, w, h, emb, ecx, 206, 134, col, pulse);
        }
        let (lw, _) = measure_ttf(lbl, FontFace::MonoBold, 11.5, 1.4);
        draw_ttf(&mut fb, w, h, ecx - lw / 2, 286, lbl, FontFace::MonoBold, 11.5, col, 1.4);
    }

    draw_ttf_centered(&mut fb, w, h, 344, "NEON ORDER", FontFace::GroteskBold, 66.0, 0xf8fafc, 5.2, true);

    // Tri-color neon divider bar (AEGIS cyan | FERRUM amber | CHIMERA violet)
    let seg_w = 104i32;
    let bx0 = (w as i32 - seg_w * 3 - 12) / 2;
    blend_rect_alpha(&mut fb, w, h, bx0, 428, seg_w, 3, 0x38bdf8, 240);
    blend_rect_alpha(&mut fb, w, h, bx0 + seg_w + 6, 428, seg_w, 3, 0xfb923c, 240);
    blend_rect_alpha(&mut fb, w, h, bx0 + (seg_w + 6) * 2, 428, seg_w, 3, 0xc084fc, 240);

    draw_ttf_centered(&mut fb, w, h, 452, "137 UNITS  ·  COMBINED-ARMS TACTICAL RTS", FontFace::GroteskBold, 19.5, 0xe2e8f0, 1.1, true);
    draw_ttf_centered(&mut fb, w, h, 492, "REAL-TIME BALLISTICS  ·  3D-TO-2D SPRITES  ·  ZERO-LAG SIM", FontFace::MonoReg, 12.0, 0x94a3b8, 0.7, false);

    blend_rect_alpha(&mut fb, w, h, 140, 610, w as i32 - 280, 1, 0x1e293b, 190);
    draw_ttf_centered(&mut fb, w, h, 632, "NATIVE RUST  ·  PLAY FREE IN BROWSER (WASM)", FontFace::MonoBold, 12.5, 0x38bdf8, 1.2, false);
    fb
}

/// Build the pure obsidian-black 720x720 Faction End Title Card with official faction emblem
/// (zero battlefield image behind it!).
fn render_faction_title_card(
    fac: &FactionReelSpec,
    unit_count: usize,
    emblem: Option<&(usize, usize, Vec<u8>)>,
    pulse_phase: f32,
) -> Vec<u32> {
    let w = SIZE;
    let h = SIZE;
    let mut fb = vec![0x05080fu32; w * h];

    let ar = ((fac.accent >> 16) & 0xff) as f32;
    let ag = ((fac.accent >> 8) & 0xff) as f32;
    let ab = (fac.accent & 0xff) as f32;
    let pulse = 0.88 + 0.12 * pulse_phase.sin();

    // 1. Subtle deep obsidian radial glow centered behind emblem (clean dark backdrop, zero clutter!)
    let gx = (w as f32) * 0.5;
    let gy = 212.0f32;
    let g_rad = 265.0f32;
    for y in 0..h {
        let dy = (y as f32) - gy;
        let row = y * w;
        for x in 0..w {
            let dx = (x as f32) - gx;
            let d = dx.hypot(dy);
            let radial = (1.0 - d / g_rad).max(0.0).powf(2.2) * 0.16 * pulse;
            // Subtle dark vignette near extreme corners
            let vx = (x as f32 / w as f32 - 0.5) * 2.0;
            let vy = (y as f32 / h as f32 - 0.5) * 2.0;
            let vig = (1.0 - (vx * vx + vy * vy) * 0.24).clamp(0.55, 1.0);
            let r = ((5.0 * vig) + ar * radial).clamp(0.0, 255.0) as u32;
            let g = ((8.0 * vig) + ag * radial).clamp(0.0, 255.0) as u32;
            let b = ((15.0 * vig) + ab * radial).clamp(0.0, 255.0) as u32;
            fb[row + x] = (r << 16) | (g << 8) | b;
        }
    }

    // 2. Crisp tactical inset frame + neon corner L-brackets
    let m = 28i32;
    let fw = (w as i32) - m * 2;
    let fh = (h as i32) - m * 2;
    blend_rect_alpha(&mut fb, w, h, m, m, fw, 1, 0x334155, 130);
    blend_rect_alpha(&mut fb, w, h, m, m + fh - 1, fw, 1, 0x334155, 130);
    blend_rect_alpha(&mut fb, w, h, m, m, 1, fh, 0x334155, 130);
    blend_rect_alpha(&mut fb, w, h, m + fw - 1, m, 1, fh, 0x334155, 130);
    let cl = 26i32;
    for &(cx, cy, dx, dy) in &[
        (m, m, 1, 1),
        (m + fw - 1, m, -1, 1),
        (m, m + fh - 1, 1, -1),
        (m + fw - 1, m + fh - 1, -1, -1),
    ] {
        let hx = if dx > 0 { cx } else { cx - cl + 1 };
        let vy = if dy > 0 { cy } else { cy - cl + 1 };
        blend_rect_alpha(&mut fb, w, h, hx, cy, cl, 2, fac.accent, 235);
        blend_rect_alpha(&mut fb, w, h, cx, vy, 2, cl, fac.accent, 235);
    }

    // 3. Top header tag
    draw_ttf_centered(
        &mut fb, w, h, 56,
        "FACTION DOSSIER  ·  COMPLETE UNIT ROSTER",
        FontFace::MonoBold, 12.0, fac.accent, 1.4, false,
    );

    // 4. Centered Official Faction Emblem (`184x184` circularly feathered medallion + subtle neon ring!)
    let emb_sz = 184i32;
    let emb_cx = (w as i32) / 2;
    let emb_cy = 204i32;
    let emb_r = (emb_sz as f32) * 0.48;
    if let Some((ew, eh, ergb)) = emblem {
        let x0 = emb_cx - emb_sz / 2;
        let y0 = emb_cy - emb_sz / 2;
        for py in 0..emb_sz {
            let dy = (py as f32 + 0.5) - (emb_sz as f32) * 0.5;
            let sy_f = (py as f32 + 0.5) * (*eh as f32) / (emb_sz as f32) - 0.5;
            let sy0 = (sy_f.floor() as i32).clamp(0, *eh as i32 - 1) as usize;
            let sy1 = (sy0 + 1).min(*eh - 1);
            let fy = (sy_f - sy0 as f32).clamp(0.0, 1.0);
            let dst_y = (y0 + py) as usize;
            let row = dst_y * w;
            for px in 0..emb_sz {
                let dx = (px as f32 + 0.5) - (emb_sz as f32) * 0.5;
                let dist = dx.hypot(dy);
                if dist > emb_r + 3.0 {
                    continue;
                }
                let sx_f = (px as f32 + 0.5) * (*ew as f32) / (emb_sz as f32) - 0.5;
                let sx0 = (sx_f.floor() as i32).clamp(0, *ew as i32 - 1) as usize;
                let sx1 = (sx0 + 1).min(*ew - 1);
                let fx = (sx_f - sx0 as f32).clamp(0.0, 1.0);

                let samp = |xx: usize, yy: usize, c: usize| -> f32 {
                    ergb[(yy * (*ew) + xx) * 3 + c] as f32
                };
                let bilerp = |c: usize| -> f32 {
                    let a = samp(sx0, sy0, c) * (1.0 - fx) + samp(sx1, sy0, c) * fx;
                    let b = samp(sx0, sy1, c) * (1.0 - fx) + samp(sx1, sy1, c) * fx;
                    a * (1.0 - fy) + b * fy
                };
                let sr = bilerp(0);
                let sg = bilerp(1);
                let sb = bilerp(2);

                // Smooth circular mask + dark-matte edge feather so emblem blends seamlessly!
                let circ = ((emb_r - dist) / 8.0).clamp(0.0, 1.0);
                let lum = (sr + sg + sb) * (1.0 / 765.0);
                let alpha = (circ * (0.45 + 0.55 * (lum * 4.5).clamp(0.0, 1.0))).clamp(0.0, 1.0);

                let dst = fb[row + (x0 + px) as usize];
                let dr = ((dst >> 16) & 0xff) as f32;
                let dg = ((dst >> 8) & 0xff) as f32;
                let db = (dst & 0xff) as f32;
                let mut rr = dr * (1.0 - alpha) + sr * alpha;
                let mut rg = dg * (1.0 - alpha) + sg * alpha;
                let mut rb = db * (1.0 - alpha) + sb * alpha;

                // Subtle neon perimeter ring around the medallion
                let ring_d = (dist - (emb_r - 1.0)).abs();
                if ring_d < 2.2 {
                    let ri = (1.0 - ring_d / 2.2) * 0.72 * pulse;
                    rr = (rr + ar * ri).min(255.0);
                    rg = (rg + ag * ri).min(255.0);
                    rb = (rb + ab * ri).min(255.0);
                }

                fb[row + (x0 + px) as usize] =
                    ((rr as u32) << 16) | ((rg as u32) << 8) | (rb as u32);
            }
        }
    }

    // 5. Bold Title, Neon Accent Divider, Faction Name, Roster & Soundtrack Credit
    draw_ttf_centered(&mut fb, w, h, 326, "NEON ORDER", FontFace::GroteskBold, 58.0, 0xf8fafc, 4.8, true);

    let bar_w = 248i32;
    let bar_x = (w as i32 - bar_w) / 2;
    blend_rect_alpha(&mut fb, w, h, bar_x, 404, bar_w, 3, fac.accent, (235.0 * pulse) as u32);
    blend_rect_alpha(&mut fb, w, h, bar_x - 36, 405, 28, 1, fac.accent, 110);
    blend_rect_alpha(&mut fb, w, h, bar_x + bar_w + 8, 405, 28, 1, fac.accent, 110);

    draw_ttf_centered(&mut fb, w, h, 426, fac.title, FontFace::GroteskBold, 27.0, fac.accent, 2.0, true);

    let roster_line = format!("{unit_count} COMBAT UNITS  ·  {}", fac.doctrine);
    draw_ttf_centered(&mut fb, w, h, 472, &roster_line, FontFace::MonoBold, 13.5, 0xe2e8f0, 0.7, false);

    draw_ttf_centered(&mut fb, w, h, 506, fac.music_credit, FontFace::MonoReg, 12.0, 0x94a3b8, 0.6, false);

    // Bottom tagline divider + footer
    blend_rect_alpha(&mut fb, w, h, 140, 616, w as i32 - 280, 1, 0x1e293b, 190);
    draw_ttf_centered(
        &mut fb, w, h, 634,
        "COMBINED-ARMS TACTICAL RTS  ·  NATIVE RUST + BROWSER WASM",
        FontFace::MonoBold, 11.5, 0x64748b, 0.9, false,
    );

    fb
}

fn fade_frame_into_rgb(src: &[u32], rgb_out: &mut [u8], brightness: f32) {
    let b = brightness.clamp(0.0, 1.0);
    let mut o = 0usize;
    if (b - 1.0).abs() < 1e-4 {
        for &p in src {
            rgb_out[o] = ((p >> 16) & 0xff) as u8;
            rgb_out[o + 1] = ((p >> 8) & 0xff) as u8;
            rgb_out[o + 2] = (p & 0xff) as u8;
            o += 3;
        }
    } else if b <= 1e-4 {
        rgb_out.fill(0);
    } else {
        for &p in src {
            rgb_out[o] = (((p >> 16) & 0xff) as f32 * b) as u8;
            rgb_out[o + 1] = (((p >> 8) & 0xff) as f32 * b) as u8;
            rgb_out[o + 2] = ((p & 0xff) as f32 * b) as u8;
            o += 3;
        }
    }
}

fn write_wav_stereo_16(path: &Path, samples_f32: &[f32], sample_rate: u32) {
    let mut f = BufWriter::new(fs::File::create(path).expect("create wav"));
    let data_bytes = (samples_f32.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let byte_rate = sample_rate * 4;
    f.write_all(b"RIFF").unwrap();
    f.write_all(&riff_size.to_le_bytes()).unwrap();
    f.write_all(b"WAVE").unwrap();
    f.write_all(b"fmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&2u16.to_le_bytes()).unwrap();
    f.write_all(&sample_rate.to_le_bytes()).unwrap();
    f.write_all(&byte_rate.to_le_bytes()).unwrap();
    f.write_all(&4u16.to_le_bytes()).unwrap();
    f.write_all(&16u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&data_bytes.to_le_bytes()).unwrap();
    for &s in samples_f32 {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        f.write_all(&v.to_le_bytes()).unwrap();
    }
    f.flush().unwrap();
}

struct RawVideoPipe {
    child: std::process::Child,
    stdin: BufWriter<std::process::ChildStdin>,
    rgb: Vec<u8>,
}

impl RawVideoPipe {
    fn open_sized(path: &Path, w: usize, h: usize, crf: &str, preset: &str) -> Self {
        let mut child = ProcCommand::new("ffmpeg")
            .args([
                "-y", "-loglevel", "error",
                "-f", "rawvideo", "-pix_fmt", "rgb24",
                "-s", &format!("{w}x{h}"),
                "-r", &format!("{FPS}"),
                "-i", "-",
                "-c:v", "libx264", "-preset", preset, "-crf", crf,
                "-pix_fmt", "yuv420p",
                path.to_str().unwrap(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn ffmpeg raw video pipe");
        let stdin = BufWriter::with_capacity(w * h * 3, child.stdin.take().unwrap());
        Self {
            child,
            stdin,
            rgb: vec![0u8; w * h * 3],
        }
    }

    fn open(path: &Path) -> Self {
        Self::open_sized(path, SIZE, SIZE, "15", "fast")
    }

    fn push_fb(&mut self, fb: &[u32], brightness: f32) {
        fade_frame_into_rgb(fb, &mut self.rgb, brightness);
        self.stdin.write_all(&self.rgb).expect("write video frame");
    }

    fn finish(mut self) {
        self.stdin.flush().unwrap();
        drop(self.stdin);
        let st = self.child.wait().expect("wait ffmpeg video pipe");
        assert!(st.success(), "ffmpeg video pipe failed: {st}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut out_dir = PathBuf::from("exports/unit_demos");
    let mut only_fac: Option<String> = None;
    let mut preview_cards_dir: Option<PathBuf> = None;
    let mut showreel_30s: Option<PathBuf> = None;
    let mut unit_clips_dir: Option<PathBuf> = None;
    let mut uid_range: (usize, usize) = (0, NUM_UNIT_TYPES);

    let mut ai = 1;
    while ai < args.len() {
        match args[ai].as_str() {
            "--out" => { ai += 1; out_dir = PathBuf::from(&args[ai]); }
            "--faction" => { ai += 1; only_fac = Some(args[ai].to_ascii_lowercase()); }
            "--preview-cards" => { ai += 1; preview_cards_dir = Some(PathBuf::from(&args[ai])); }
            "--showreel-30s" => { ai += 1; showreel_30s = Some(PathBuf::from(&args[ai])); }
            "--unit-clips" => { ai += 1; unit_clips_dir = Some(PathBuf::from(&args[ai])); }
            "--range" => {
                ai += 1;
                if let Some((a, b)) = args[ai].split_once("..") {
                    let s = a.parse::<usize>().unwrap_or(0).min(NUM_UNIT_TYPES);
                    let e = b.parse::<usize>().unwrap_or(NUM_UNIT_TYPES).min(NUM_UNIT_TYPES);
                    uid_range = (s, e);
                }
            }
            _ => {}
        }
        ai += 1;
    }
    fs::create_dir_all(&out_dir).expect("create out_dir");

    // === PER-UNIT CLICK-TO-PLAY MP4 CLIPS (512x512 @ 25fps, SOUND ONLY — RAIN + WEAPON SFX, NO MUSIC!) ===
    if let Some(clips_dir) = unit_clips_dir {
        fs::create_dir_all(&clips_dir).expect("create unit_clips_dir");
        const CLIP_SZ: usize = 512;
        const CLIP_FRAMES: usize = 105; // 4.20s @ 25 FPS (84 sim ticks)
        const CLIP_TICKS: i32 = 86;

        let mut u_renderer = PixelRenderer::with_size(760, 520);
        u_renderer.set_clean_viewport(true);
        u_renderer.show_launch_menu = false;
        u_renderer.show_armory = false;
        u_renderer.show_video_menu = false;
        u_renderer.show_keys_overlay = false;
        u_renderer.show_objectives = false;
        u_renderer.fog_of_war = false;
        u_renderer.zone_fill_on = false;
        let u_fb_w = u_renderer.fb_w;
        let u_fb_h = u_renderer.fb_h;
        let u_cx0 = (u_fb_w.saturating_sub(CLIP_SZ)) / 2;
        let u_cy0 = (u_fb_h.saturating_sub(CLIP_SZ)) / 2;
        let mut u_crop = vec![0u32; CLIP_SZ * CLIP_SZ];
        let u_disp = DisplaySettings { win_w: u_fb_w, win_h: u_fb_h, ..DisplaySettings::default() };
        let empty_sel = BTreeSet::new();

        let mut u_base: [Option<GameSession>; 3] = [None, None, None];
        let mut u_cors: [Option<StageCorridor>; 6] = [None; 6];
        for (si, st) in STAGES.iter().enumerate() {
            let mi = st.map_id as usize;
            if u_base[mi].is_none() {
                let mut s = GameSession::new_on_map(st.seed, 0, st.map_id);
                s.state.blue_ai = 0;
                s.sim.enable_red_ai = false;
                s.enqueue_command(Command::launch_battle());
                s.step_live();
                u_base[mi] = Some(s);
            }
            u_cors[si] = Some(find_scenic_corridor(u_base[mi].as_ref().unwrap(), *st));
        }

        let t_all = Instant::now();
        let mut frame_audio = vec![0.0f32; SAMPLES_PER_FRAME * 2];
        let mut audio_out: Vec<f32> = Vec::with_capacity((CLIP_FRAMES + 4) * SAMPLES_PER_FRAME * 2);

        for uid in uid_range.0..uid_range.1 {
            let def = &UNIT_DEFS[uid];
            let sidx = assign_stage_idx(uid, def);
            let st = STAGES[sidx];
            let cor = u_cors[sidx].unwrap();

            let mut sess = GameSession::new_on_map(st.seed, 0, st.map_id);
            sess.state.blue_ai = 0;
            sess.sim.enable_red_ai = false;
            sess.enqueue_command(Command::launch_battle());
            sess.step_live();
            for i in 0..MAX_UNITS { sess.state.u_active[i] = 0; }
            for i in 0..MAX_PROJ { sess.state.p_active[i] = 0; }
            for i in 0..MAX_WRECKS { sess.state.w_active[i] = 0; }
            u_renderer.clear_cosmetics();
            u_renderer.rain_fx = true;

            let is_inf = def.squad_size > 1;
            let is_mech = matches!(def.chassis_kind, CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER);
            let is_air = def.is_air;
            let has_turret = u_renderer.atlas.unit_sheet(uid as u8).turret.is_some();
            let can_fire = def.damage > 0 && def.range_px > 0 && !is_air;
            let is_arty = (def.traits & TRAIT_INDIRECT_ARTY) != 0 || def.min_range_px > 0;
            // Show close-range flamers/plasma/CQB targets cleanly in-frame from frame 0; longer-range targets off-frame!
            let in_frame_tgt = can_fire && !is_arty && def.target_domain == TARGET_GROUND && def.range_px <= 195;

            let hero_id = sess.state.spawn_unit(0, uid as u8, cor.start_wx << FP_SHIFT, cor.start_wy << FP_SHIFT, 1);
            if hero_id < 0 { continue; }
            let hi = hero_id as usize;
            let init_heading: i16 = corridor_init_heading(cor);
            let opp_heading: i16 = ((init_heading as i32 + 128) & 255) as i16;
            sess.state.u_heading[hi] = init_heading;
            sess.state.u_turret_heading[hi] = init_heading;

            // Pre-place defending RIVAL-FACTION enemy target BEFORE frame 0 (zero pop-in, zero same-faction!)
            let target_spec: Option<(i32, i32, u8)> = if can_fire {
                let anchor_wx = cor.start_wx + cor.dir_x * 20;
                let anchor_wy = cor.start_wy + cor.dir_y * 20;
                let r_dist = if in_frame_tgt {
                    96.min((def.range_px - 18).max(68))
                } else if def.min_range_px > 0 {
                    (def.min_range_px + 90).min(def.range_px - 16).max(220)
                } else {
                    ((def.range_px * 88) / 100).clamp(195, 260).min((def.range_px - 8).max(115))
                };
                let (dwx, dwy) = find_clear_target_pos(&sess.state, anchor_wx, anchor_wy, cor, r_dist, !is_arty);
                let dt = pick_rival_target_type(def);
                Some((dwx, dwy, dt))
            } else {
                None
            };
            let (adv_wx, adv_wy) = safe_advance_waypoint(cor, target_spec);

            let base_zoom: f32 = if is_inf { 4.00 } else if is_mech { 3.30 } else if is_air { 2.70 } else { 3.15 };

            // Pre-probe steady tripod camera cleanly framing the entire 4.20s showcase!
            let (tripod_wx, tripod_wy, zoom) = {
                let mut probe = GameSession::new_on_map(st.seed, 0, st.map_id);
                probe.state.blue_ai = 0;
                probe.sim.enable_red_ai = false;
                probe.enqueue_command(Command::launch_battle());
                probe.step_live();
                for i in 0..MAX_UNITS { probe.state.u_active[i] = 0; }
                let pid = probe.state.spawn_unit(0, uid as u8, cor.start_wx << FP_SHIFT, cor.start_wy << FP_SHIFT, 1);
                let pi = pid.max(0) as usize;
                probe.state.u_heading[pi] = init_heading;
                probe.state.u_turret_heading[pi] = init_heading;

                let (mut min_ix, mut max_ix, mut min_iy, mut max_iy) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                let (mut sum_wx, mut sum_wy, mut cnt) = (0.0f32, 0.0f32, 0.0f32);
                let mut pdummy: i16 = -1;
                if let Some((dwx, dwy, dt)) = target_spec {
                    let did = probe.state.spawn_unit(1, dt, dwx << FP_SHIFT, dwy << FP_SHIFT, 1);
                    if did >= 0 {
                        let di = did as usize;
                        probe.state.u_ammo[di] = 0;
                        probe.state.u_hp[di] = 9999;
                        probe.state.u_max_hp[di] = 9999;
                        probe.state.u_spotted[di] = 3;
                        probe.state.u_noise_timer[di] = 30;
                        probe.state.u_heading[di] = opp_heading;
                        probe.state.u_turret_heading[di] = opp_heading;
                        pdummy = did;
                        if in_frame_tgt {
                            let dix = (dwx - dwy) as f32;
                            let diy = ((dwx + dwy) as f32) * 0.5;
                            min_ix = min_ix.min(dix); max_ix = max_ix.max(dix);
                            min_iy = min_iy.min(diy); max_iy = max_iy.max(diy);
                            sum_wx += (dwx as f32) * 24.0; sum_wy += (dwy as f32) * 24.0; cnt += 24.0;
                        }
                    }
                }
                if is_air {
                    probe.enqueue_command(Command::move_units(
                        0, vec![pid.max(0) as u16],
                        (cor.start_wx + cor.dir_x * 68 + 16) << FP_SHIFT,
                        (cor.start_wy + cor.dir_y * 68 - 12) << FP_SHIFT, 0,
                    ));
                } else {
                    probe.enqueue_command(Command::move_units(0, vec![pid.max(0) as u16], adv_wx << FP_SHIFT, adv_wy << FP_SHIFT, 0));
                }
                for t in 0..CLIP_TICKS {
                    if is_air && t == 30 {
                        probe.enqueue_command(Command::move_units(
                            0, vec![pid.max(0) as u16],
                            (cor.start_wx + cor.dir_x * 26 - 24) << FP_SHIFT,
                            (cor.start_wy + cor.dir_y * 26 + 34) << FP_SHIFT, 0,
                        ));
                    } else if is_air && t == 58 {
                        probe.enqueue_command(Command::move_units(
                            0, vec![pid.max(0) as u16],
                            (cor.start_wx + cor.dir_x * 80) << FP_SHIFT,
                            (cor.start_wy + cor.dir_y * 80) << FP_SHIFT, 0,
                        ));
                    }
                    if t == 18 && pdummy >= 0 {
                        if let Some((dwx, dwy, _)) = target_spec {
                            if is_arty {
                                probe.enqueue_command(Command::fire_pos(0, vec![pid.max(0) as u16], dwx << FP_SHIFT, dwy << FP_SHIFT, false));
                            } else {
                                probe.enqueue_command(Command::attack_unit(0, vec![pid.max(0) as u16], pdummy));
                            }
                        }
                    }
                    if !is_air && t == 62 {
                        let (fwx, fwy) = safe_flank_waypoint(&probe.state, probe.state.u_x[pi] >> FP_SHIFT, probe.state.u_y[pi] >> FP_SHIFT, cor, target_spec);
                        probe.enqueue_command(Command::move_units(0, vec![pid.max(0) as u16], fwx << FP_SHIFT, fwy << FP_SHIFT, 0));
                    }
                    if pdummy >= 0 {
                        let di = pdummy as usize;
                        probe.state.u_spotted[di] = 3;
                        probe.state.u_noise_timer[di] = 30;
                    }
                    probe.step_live();
                    if pdummy >= 0 {
                        let di = pdummy as usize;
                        probe.state.u_ammo[di] = 0;
                        probe.state.u_hp[di] = 9999;
                        probe.state.u_spotted[di] = 3;
                    }
                    let wx = (probe.state.u_x[pi] as f32) / ((1 << FP_SHIFT) as f32);
                    let wy = (probe.state.u_y[pi] as f32) / ((1 << FP_SHIFT) as f32);
                    let ix = wx - wy;
                    let iy = (wx + wy) * 0.5;
                    min_ix = min_ix.min(ix); max_ix = max_ix.max(ix);
                    min_iy = min_iy.min(iy); max_iy = max_iy.max(iy);
                    sum_wx += wx; sum_wy += wy; cnt += 1.0;
                }
                let span_x = (max_ix - min_ix).max(1.0);
                let span_y = (max_iy - min_iy).max(1.0);
                let max_allowed = (CLIP_SZ as f32) * if in_frame_tgt { 0.64 } else { 0.56 };
                let min_z = if in_frame_tgt { 2.25 } else if is_air { 1.85 } else if can_fire && def.range_px < 175 { 3.10 } else { 2.35 };
                let fit_z = (max_allowed / span_x).min(max_allowed / span_y).min(base_zoom).max(min_z);
                let cwy = (sum_wy / cnt) - if is_air { 10.0 } else { 0.0 };
                ((sum_wx / cnt).round() as i32, cwy.round() as i32, fit_z)
            };

            let mut dummy_id: i16 = -1;
            if let Some((dwx, dwy, dt)) = target_spec {
                let did = sess.state.spawn_unit(1, dt, dwx << FP_SHIFT, dwy << FP_SHIFT, 1);
                if did >= 0 {
                    let di = did as usize;
                    sess.state.u_ammo[di] = 0;
                    sess.state.u_hp[di] = 9999;
                    sess.state.u_max_hp[di] = 9999;
                    sess.state.u_spotted[di] = 3;
                    sess.state.u_noise_timer[di] = 30;
                    sess.state.u_heading[di] = opp_heading;
                    sess.state.u_turret_heading[di] = opp_heading;
                    dummy_id = did;
                }
            }
            if is_air {
                sess.enqueue_command(Command::move_units(
                    0, vec![hero_id as u16],
                    (cor.start_wx + cor.dir_x * 68 + 16) << FP_SHIFT,
                    (cor.start_wy + cor.dir_y * 68 - 12) << FP_SHIFT, 0,
                ));
            } else {
                sess.enqueue_command(Command::move_units(0, vec![hero_id as u16], adv_wx << FP_SHIFT, adv_wy << FP_SHIFT, 0));
            }

            u_renderer.set_zoom_instant(zoom);
            u_renderer.center_camera_on_world(tripod_wx, tripod_wy);

            let tmp_vid = PathBuf::from(format!("/tmp/neon_uclip_{uid:03}.mp4"));
            let tmp_wav = PathBuf::from(format!("/tmp/neon_uclip_{uid:03}.wav"));
            let out_mp4 = clips_dir.join(format!("u{uid:03}.mp4"));
            let mut pipe = RawVideoPipe::open_sized(&tmp_vid, CLIP_SZ, CLIP_SZ, "24", "medium");

            // Real game sound ONLY — stereo RainAmbience + frame-synced spatial weapon SFX, NO music!
            let mut audio = SoundEngine::new(false);
            audio.set_music_enabled(false);
            audio.set_sfx_volume(1.12);
            audio.set_rain_volume(0.92);
            audio.set_rain_level(0.76);
            let mut mixer = audio.create_offline_mixer(SR);
            audio_out.clear();

            let mut sim_ticks_done: i32 = 0;
            let mut fx_steps_done: i32 = 0;
            let mut engage_issued = false;
            let mut exit_issued = false;
            let mut shots_fired: usize = 0;

            for f in 0..CLIP_FRAMES {
                let sim_t = (f as f32) * (20.0 / FPS as f32);
                let target_tick = sim_t.floor() as i32;
                let alpha = sim_t - (target_tick as f32);

                while sim_ticks_done < target_tick {
                    if is_air && sim_ticks_done == 30 {
                        sess.enqueue_command(Command::move_units(
                            0, vec![hero_id as u16],
                            (cor.start_wx + cor.dir_x * 26 - 24) << FP_SHIFT,
                            (cor.start_wy + cor.dir_y * 26 + 34) << FP_SHIFT, 0,
                        ));
                    } else if is_air && sim_ticks_done == 58 {
                        sess.enqueue_command(Command::move_units(
                            0, vec![hero_id as u16],
                            (cor.start_wx + cor.dir_x * 80) << FP_SHIFT,
                            (cor.start_wy + cor.dir_y * 80) << FP_SHIFT, 0,
                        ));
                    }
                    if sim_ticks_done == 18 && !engage_issued && dummy_id >= 0 {
                        engage_issued = true;
                        if let Some((dwx, dwy, _)) = target_spec {
                            if is_arty {
                                sess.enqueue_command(Command::fire_pos(0, vec![hero_id as u16], dwx << FP_SHIFT, dwy << FP_SHIFT, false));
                            } else {
                                sess.enqueue_command(Command::attack_unit(0, vec![hero_id as u16], dummy_id));
                            }
                        }
                    }
                    if !is_air && sim_ticks_done == 62 && !exit_issued {
                        exit_issued = true;
                        let (fwx, fwy) = safe_flank_waypoint(&sess.state, sess.state.u_x[hi] >> FP_SHIFT, sess.state.u_y[hi] >> FP_SHIFT, cor, target_spec);
                        sess.enqueue_command(Command::move_units(0, vec![hero_id as u16], fwx << FP_SHIFT, fwy << FP_SHIFT, 0));
                    }
                    if dummy_id >= 0 {
                        let di = dummy_id as usize;
                        sess.state.u_spotted[di] = 3;
                        sess.state.u_noise_timer[di] = 30;
                    }
                    sess.step_live();
                    if dummy_id >= 0 {
                        let di = dummy_id as usize;
                        sess.state.u_ammo[di] = 0;
                        sess.state.u_hp[di] = 9999;
                        sess.state.u_spotted[di] = 3;
                        if def.aim_ticks > 10 {
                            sess.state.u_aim_timer[hi] = sess.state.u_aim_timer[hi].min(6);
                            sess.state.u_reload_timer[hi] = sess.state.u_reload_timer[hi].min(13);
                        }
                    }
                    if has_turret && (!can_fire || (!engage_issued && sim_ticks_done < 18)) {
                        let base = sess.state.u_heading[hi] as f32;
                        let u = (sim_ticks_done as f32) / 36.0;
                        sess.state.u_turret_heading[hi] = ((base + (u * std::f32::consts::TAU).sin() * 28.0).round() as i32 & 255) as i16;
                    }
                    shots_fired += sess.sim.events[..sess.sim.ev_count].iter().filter(|e| e.kind == VEV_MUZZLE).count();
                    u_renderer.ingest_events(&sess.sim, &sess.state);
                    let r_ref = &u_renderer;
                    audio.ingest_sim_events(
                        &sess.sim,
                        &sess.state,
                        |wx, wy| r_ref.world_to_fb(wx, wy),
                        r_ref.layout.view_w, r_ref.layout.view_h, r_ref.zoom, false,
                    );
                    sim_ticks_done += 1;
                }

                let target_fx = ((f as f32) * (60.0 / FPS as f32)).floor() as i32;
                while fx_steps_done < target_fx {
                    u_renderer.step_fx();
                    fx_steps_done += 1;
                }

                u_renderer.render_alpha = alpha;
                u_renderer.render(&sess, &empty_sel, false, 1.0, AudioHudState::default(), &u_disp);
                for y in 0..CLIP_SZ {
                    let src_row = (u_cy0 + y) * u_fb_w + u_cx0;
                    u_crop[y * CLIP_SZ..(y + 1) * CLIP_SZ].copy_from_slice(&u_renderer.fb[src_row..src_row + CLIP_SZ]);
                }
                let bright = if f < 4 {
                    (f as f32 + 1.0) / 4.0
                } else if f + 4 >= CLIP_FRAMES {
                    ((CLIP_FRAMES - f) as f32) / 4.0
                } else {
                    1.0
                };
                pipe.push_fb(&u_crop, bright);
                mixer.render_interleaved(&mut frame_audio, 2);
                audio_out.extend_from_slice(&frame_audio);
            }
            pipe.finish();

            // Clean soft-limit & fade-in/out on sound-only WAV (rain + spatial weapon SFX, zero music!)
            let n_sf = audio_out.len() / 2;
            let fi_n = ((SR as f32) * 0.18) as usize;
            let fo_n = ((SR as f32) * 0.35) as usize;
            for s in 0..n_sf {
                let mut g = 1.18f32;
                if s < fi_n { g *= (s as f32) / (fi_n.max(1) as f32); }
                if s + fo_n >= n_sf {
                    let t = (n_sf.saturating_sub(s) as f32 / fo_n.max(1) as f32).clamp(0.0, 1.0);
                    g *= t * t;
                }
                for ch in 0..2 {
                    let x = audio_out[s * 2 + ch] * g;
                    audio_out[s * 2 + ch] = if x.abs() > 0.85 { x.signum() * (0.85 + 0.10 * ((x.abs() - 0.85) * 4.0).tanh()) } else { x };
                }
            }
            write_wav_stereo_16(&tmp_wav, &audio_out, SR);

            let st_mux = ProcCommand::new("ffmpeg")
                .args([
                    "-y", "-loglevel", "error",
                    "-i", tmp_vid.to_str().unwrap(),
                    "-i", tmp_wav.to_str().unwrap(),
                    "-map", "0:v", "-map", "1:a",
                    "-c:v", "copy",
                    "-af", "volume=8.5dB,alimiter=limit=0.88:attack=3:release=50",
                    "-c:a", "aac", "-b:a", "96k", "-ar", "44100",
                    "-shortest",
                    "-movflags", "+faststart",
                    out_mp4.to_str().unwrap(),
                ])
                .status()
                .expect("mux unit clip mp4");
            assert!(st_mux.success(), "ffmpeg mux failed for u{uid:03}");
            let _ = fs::remove_file(&tmp_vid);
            let _ = fs::remove_file(&tmp_wav);

            if (uid + 1 - uid_range.0) % 10 == 0 || uid + 1 == uid_range.1 {
                let kb = fs::metadata(&out_mp4).map(|m| m.len() / 1024).unwrap_or(0);
                println!(
                    "  [UNIT-CLIPS] u{:03} ({:<22}) shots={:2} {:3} KB | elapsed {:.1}s",
                    uid, def.name, shots_fired, kb, t_all.elapsed().as_secs_f32()
                );
            }
        }
        println!("[UNIT-CLIPS DONE] {}..{} in {:.1}s -> {}", uid_range.0, uid_range.1, t_all.elapsed().as_secs_f32(), clips_dir.display());
        return;
    }

    let render_w = SIZE.max(760);
    let render_h = SIZE.max(720);
    let mut renderer = PixelRenderer::with_size(render_w, render_h);
    renderer.set_clean_viewport(true);
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.show_video_menu = false;
    renderer.show_keys_overlay = false;
    renderer.show_objectives = false;
    renderer.fog_of_war = false;
    renderer.zone_fill_on = false;
    let fb_w = renderer.fb_w;
    let fb_h = renderer.fb_h;
    let crop_x0 = (fb_w.saturating_sub(SIZE)) / 2;
    let crop_y0 = (fb_h.saturating_sub(SIZE)) / 2;
    let mut crop_fb = vec![0u32; SIZE * SIZE];
    let disp = DisplaySettings {
        win_w: fb_w,
        win_h: fb_h,
        ..DisplaySettings::default()
    };
    let empty_sel = BTreeSet::new();

    // Pre-build the 3 base maps & find 6 scenic corridors once across all factions!
    let mut base_sessions: [Option<GameSession>; 3] = [None, None, None];
    let mut corridors: [Option<StageCorridor>; 6] = [None; 6];
    for (si, st) in STAGES.iter().enumerate() {
        let mi = st.map_id as usize;
        if base_sessions[mi].is_none() {
            let mut s = GameSession::new_on_map(st.seed, 0, st.map_id);
            s.state.blue_ai = 0;
            s.sim.enable_red_ai = false;
            s.enqueue_command(Command::launch_battle());
            s.step_live();
            base_sessions[mi] = Some(s);
        }
        let cor = find_scenic_corridor(base_sessions[mi].as_ref().unwrap(), *st);
        corridors[si] = Some(cor);
    }

    let scale_vs_512 = (SIZE as f32) / 512.0;

    // === 30.00-SECOND PUNCHY 3-FACTION SHOWREEL MODE (`--showreel-30s <out.mp4>`) ===
    if let Some(out_mp4) = showreel_30s {
        if let Some(p) = out_mp4.parent() {
            let _ = fs::create_dir_all(p);
        }
        let t0 = Instant::now();
        let emblems = [
            load_webp_rgb(FACTION_REELS[0].emblem_path),
            load_webp_rgb(FACTION_REELS[1].emblem_path),
            load_webp_rgb(FACTION_REELS[2].emblem_path),
        ];
        if let Some(ref pdir) = preview_cards_dir {
            let _ = fs::create_dir_all(pdir);
            for (fi, fac) in FACTION_REELS.iter().enumerate() {
                let c = render_faction_split_card(fac, emblems[fi].as_ref(), 0.5);
                write_rgb_png(pdir.join(format!("split_{}.png", fac.slug)).to_str().unwrap(), SIZE, SIZE, &c).unwrap();
            }
            let end_c = render_grand_end_title_screen(&emblems, 0.5);
            write_rgb_png(pdir.join("grand_end_title.png").to_str().unwrap(), SIZE, SIZE, &end_c).unwrap();
        }

        // 3 select hero units per faction (exact 750 frames = 30.00s @ 25 FPS!):
        //   Faction cards: 52f (AEGIS, 2.08s) + 46f (FERRUM, 1.84s) + 46f (CHIMERA, 1.84s) = 144f
        //   Unit clips:    8 x 51f (2.04s) + 1 x 47f (1.88s) = 455f
        //   Transitions:   3f + 3f + 7f = 13f
        //   Grand End Card: 3f black + 135f (5.40s) = 138f  -->  144 + 455 + 13 + 138 = 750f = 30.00s!
        let acts: [(usize, [(usize, usize, bool); 3]); 3] = [
            // ACT I — AEGIS: Cyan Railgun Tank + Blue Plasma Squad + 155mm SPH Artillery!
            (0, [(19, 51, true), (97, 51, true), (24, 51, false)]),
            // ACT II — FERRUM: Heavy Quad Siege Walker + Roaring Flame Tank + 220mm Saturation MLRS!
            (1, [(51, 51, false), (52, 51, true), (56, 51, false)]),
            // ACT III — CHIMERA: Violet Railgun Terror Mech + Bio-Sonic Psy-Squad + Stealth VTOL!
            (2, [(131, 51, true), (67, 51, true), (89, 47, false)]),
        ];

        let tmp_vid = PathBuf::from("/tmp/neon_showreel_30s_vid.mp4");
        let tmp_wav = PathBuf::from("/tmp/neon_showreel_30s_sfx_rain.wav");
        let mut pipe = RawVideoPipe::open(&tmp_vid);
        let mut audio = SoundEngine::new(false);
        audio.set_music_enabled(false);
        audio.set_sfx_volume(1.00);
        audio.set_rain_volume(1.15);
        audio.set_rain_level(0.88);
        let mut mixer = audio.create_offline_mixer(SR);
        let mut audio_out: Vec<f32> = Vec::with_capacity(760 * SAMPLES_PER_FRAME * 2);
        let mut frame_audio = vec![0.0f32; SAMPLES_PER_FRAME * 2];
        let black_fb = vec![0u32; SIZE * SIZE];
        let mut last_battle_fb = vec![0u32; SIZE * SIZE];

        println!("[SHOWREEL-30S] Rendering 30.00s (750 frames @ 720x720 25fps) -> {}", out_mp4.display());

        for (act_i, &(fac_idx, clips)) in acts.iter().enumerate() {
            let fac = &FACTION_REELS[fac_idx];
            // 1. Faction Split Card (Act I: 52f = 2.08s w/ 1.60s solid hold; Act II/III: 46f = 1.84s w/ 1.44s hold!)
            let card_frames: usize = if act_i == 0 { 52 } else { 46 };
            let fin_f: usize = if act_i == 0 { 6 } else { 5 };
            let fout_f: usize = if act_i == 0 { 6 } else { 5 };
            for k in 0..card_frames {
                let card = render_faction_split_card(fac, emblems[fac_idx].as_ref(), (k as f32) * 0.11);
                let bright = if k < fin_f {
                    (k as f32 + 1.0) / (fin_f as f32)
                } else if k >= card_frames - fout_f {
                    1.0 - ((k - (card_frames - fout_f)) as f32 + 1.0) / (fout_f as f32)
                } else {
                    1.0
                };
                pipe.push_fb(&card, bright);
                mixer.render_interleaved(&mut frame_audio, 2);
                audio_out.extend_from_slice(&frame_audio);
            }

            // 2. Three high-action hero unit clips for this faction!
            for (ci, &(uid, clip_frames, in_frame_tgt)) in clips.iter().enumerate() {
                let def = &UNIT_DEFS[uid];
                let sidx = assign_stage_idx(uid, def);
                let st = STAGES[sidx];
                let cor = corridors[sidx].unwrap();

                let mut sess = GameSession::new_on_map(st.seed, 0, st.map_id);
                sess.state.blue_ai = 0;
                sess.sim.enable_red_ai = false;
                sess.enqueue_command(Command::launch_battle());
                sess.step_live();
                for i in 0..MAX_UNITS { sess.state.u_active[i] = 0; }
                for i in 0..MAX_PROJ { sess.state.p_active[i] = 0; }
                for i in 0..MAX_WRECKS { sess.state.w_active[i] = 0; }
                renderer.clear_cosmetics();
                renderer.rain_fx = true;

                let is_inf = def.squad_size > 1;
                let is_mech = matches!(def.chassis_kind, CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER);
                let is_air = def.is_air;
                let can_fire = def.damage > 0 && def.range_px > 0 && !is_air;
                let is_arty = (def.traits & TRAIT_INDIRECT_ARTY) != 0 || def.min_range_px > 0;

                let hero_id = sess.state.spawn_unit(0, uid as u8, cor.start_wx << FP_SHIFT, cor.start_wy << FP_SHIFT, 1);
                let hi = hero_id.max(0) as usize;
                let init_heading: i16 = corridor_init_heading(cor);
                let opp_heading: i16 = ((init_heading as i32 + 128) & 255) as i16;
                sess.state.u_heading[hi] = init_heading;
                sess.state.u_turret_heading[hi] = init_heading;

                // Pre-place defending RIVAL-FACTION enemy target BEFORE frame 0 so ZERO enemy units ever pop/flash in!
                let target_spec: Option<(i32, i32, u8)> = if can_fire {
                    let anchor_wx = cor.start_wx + cor.dir_x * 16;
                    let anchor_wy = cor.start_wy + cor.dir_y * 16;
                    let r_dist = if in_frame_tgt && !is_arty {
                        96.min((def.range_px - 18).max(68))
                    } else if def.min_range_px > 0 {
                        (def.min_range_px + 90).min(def.range_px - 16).max(220)
                    } else {
                        ((def.range_px * 88) / 100).clamp(195, 255).min((def.range_px - 8).max(115))
                    };
                    let (dwx, dwy) = find_clear_target_pos(&sess.state, anchor_wx, anchor_wy, cor, r_dist, !is_arty);
                    let dt = pick_rival_target_type(def);
                    Some((dwx, dwy, dt))
                } else {
                    None
                };
                let (adv_wx, adv_wy) = safe_advance_waypoint(cor, target_spec);

                // Fast action timing: enemy already deployed from frame 0; hero advances 8 ticks (0.40s) then engages!
                let clip_ticks = ((clip_frames * 20) / FPS) as i32 + 2;
                let base_zoom = (if is_inf { 3.95 } else if is_mech { 3.25 } else if is_air { 2.75 } else { 3.10 }) * scale_vs_512;

                // Pre-probe camera centroid cleanly framing hero (and in-frame enemy target from frame 0!)
                let (tripod_wx, tripod_wy, zoom) = {
                    let mut probe = GameSession::new_on_map(st.seed, 0, st.map_id);
                    probe.state.blue_ai = 0;
                    probe.sim.enable_red_ai = false;
                    probe.enqueue_command(Command::launch_battle());
                    probe.step_live();
                    for i in 0..MAX_UNITS { probe.state.u_active[i] = 0; }
                    let pid = probe.state.spawn_unit(0, uid as u8, cor.start_wx << FP_SHIFT, cor.start_wy << FP_SHIFT, 1);
                    let pi = pid.max(0) as usize;
                    probe.state.u_heading[pi] = init_heading;
                    probe.state.u_turret_heading[pi] = init_heading;

                    let (mut min_ix, mut max_ix, mut min_iy, mut max_iy) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                    let (mut sum_wx, mut sum_wy, mut cnt) = (0.0f32, 0.0f32, 0.0f32);
                    let mut pdummy: i16 = -1;
                    if let Some((dwx, dwy, dt)) = target_spec {
                        let did = probe.state.spawn_unit(1, dt, dwx << FP_SHIFT, dwy << FP_SHIFT, 1);
                        if did >= 0 {
                            let di = did as usize;
                            probe.state.u_ammo[di] = 0;
                            probe.state.u_hp[di] = 9999;
                            probe.state.u_max_hp[di] = 9999;
                            probe.state.u_spotted[di] = 3;
                            probe.state.u_noise_timer[di] = 30;
                            probe.state.u_heading[di] = opp_heading;
                            probe.state.u_turret_heading[di] = opp_heading;
                            pdummy = did;
                            if in_frame_tgt {
                                let dix = (dwx - dwy) as f32;
                                let diy = ((dwx + dwy) as f32) * 0.5;
                                min_ix = min_ix.min(dix); max_ix = max_ix.max(dix);
                                min_iy = min_iy.min(diy); max_iy = max_iy.max(diy);
                                sum_wx += (dwx as f32) * 24.0; sum_wy += (dwy as f32) * 24.0; cnt += 24.0;
                            }
                        }
                    }

                    if is_air {
                        probe.enqueue_command(Command::move_units(
                            0, vec![pid.max(0) as u16],
                            (cor.start_wx + cor.dir_x * 76 + 14) << FP_SHIFT,
                            (cor.start_wy + cor.dir_y * 76 - 10) << FP_SHIFT, 0,
                        ));
                    } else {
                        probe.enqueue_command(Command::move_units(0, vec![pid.max(0) as u16], adv_wx << FP_SHIFT, adv_wy << FP_SHIFT, 0));
                    }
                    for t in 0..clip_ticks {
                        if t == 8 && pdummy >= 0 {
                            if let Some((dwx, dwy, _)) = target_spec {
                                if is_arty {
                                    probe.enqueue_command(Command::fire_pos(0, vec![pid.max(0) as u16], dwx << FP_SHIFT, dwy << FP_SHIFT, false));
                                } else {
                                    probe.enqueue_command(Command::attack_unit(0, vec![pid.max(0) as u16], pdummy));
                                }
                            }
                        }
                        if pdummy >= 0 {
                            let di = pdummy as usize;
                            probe.state.u_spotted[di] = 3;
                            probe.state.u_noise_timer[di] = 30;
                        }
                        probe.step_live();
                        if pdummy >= 0 {
                            let di = pdummy as usize;
                            probe.state.u_ammo[di] = 0;
                            probe.state.u_hp[di] = 9999;
                            probe.state.u_spotted[di] = 3;
                        }
                        let wx = (probe.state.u_x[pi] as f32) / ((1 << FP_SHIFT) as f32);
                        let wy = (probe.state.u_y[pi] as f32) / ((1 << FP_SHIFT) as f32);
                        let ix = wx - wy;
                        let iy = (wx + wy) * 0.5;
                        min_ix = min_ix.min(ix); max_ix = max_ix.max(ix);
                        min_iy = min_iy.min(iy); max_iy = max_iy.max(iy);
                        sum_wx += wx; sum_wy += wy; cnt += 1.0;
                    }
                    let span_x = (max_ix - min_ix).max(1.0);
                    let span_y = (max_iy - min_iy).max(1.0);
                    let max_allowed = (SIZE as f32) * if in_frame_tgt { 0.64 } else { 0.56 };
                    let min_z = (if in_frame_tgt { 2.25 } else if is_air { 2.05 } else { 2.65 }) * scale_vs_512;
                    let fit_z = (max_allowed / span_x).min(max_allowed / span_y).min(base_zoom).max(min_z);
                    let cwy = (sum_wy / cnt) - if is_air { 10.0 } else { 0.0 };
                    ((sum_wx / cnt).round() as i32, cwy.round() as i32, fit_z)
                };

                // Spawn defending enemy unit BEFORE frame 0 in live session so it is already present from frame 0!
                let mut dummy_id: i16 = -1;
                if let Some((dwx, dwy, dt)) = target_spec {
                    let did = sess.state.spawn_unit(1, dt, dwx << FP_SHIFT, dwy << FP_SHIFT, 1);
                    if did >= 0 {
                        let di = did as usize;
                        sess.state.u_ammo[di] = 0;
                        sess.state.u_hp[di] = 9999;
                        sess.state.u_max_hp[di] = 9999;
                        sess.state.u_spotted[di] = 3;
                        sess.state.u_noise_timer[di] = 30;
                        sess.state.u_heading[di] = opp_heading;
                        sess.state.u_turret_heading[di] = opp_heading;
                        dummy_id = did;
                    }
                }

                if is_air {
                    sess.enqueue_command(Command::move_units(
                        0, vec![hero_id as u16],
                        (cor.start_wx + cor.dir_x * 76 + 14) << FP_SHIFT,
                        (cor.start_wy + cor.dir_y * 76 - 10) << FP_SHIFT, 0,
                    ));
                } else {
                    sess.enqueue_command(Command::move_units(0, vec![hero_id as u16], adv_wx << FP_SHIFT, adv_wy << FP_SHIFT, 0));
                }

                renderer.set_zoom_instant(zoom);
                renderer.center_camera_on_world(tripod_wx, tripod_wy);

                let mut sim_ticks_done: i32 = 0;
                let mut fx_steps_done: i32 = 0;
                let mut engage_issued = false;
                let mut shots_fired: usize = 0;

                for f in 0..clip_frames {
                    let sim_t = (f as f32) * (20.0 / FPS as f32);
                    let target_tick = sim_t.floor() as i32;
                    let alpha = sim_t - (target_tick as f32);

                    while sim_ticks_done < target_tick {
                        if sim_ticks_done == 6 && !engage_issued && dummy_id >= 0 {
                            engage_issued = true;
                            if let Some((dwx, dwy, _)) = target_spec {
                                if is_arty {
                                    sess.enqueue_command(Command::fire_pos(0, vec![hero_id as u16], dwx << FP_SHIFT, dwy << FP_SHIFT, false));
                                } else {
                                    sess.enqueue_command(Command::attack_unit(0, vec![hero_id as u16], dummy_id));
                                }
                            }
                        }
                        if dummy_id >= 0 {
                            let di = dummy_id as usize;
                            sess.state.u_spotted[di] = 3;
                            sess.state.u_noise_timer[di] = 30;
                        }
                        sess.step_live();
                        if dummy_id >= 0 {
                            let di = dummy_id as usize;
                            sess.state.u_ammo[di] = 0;
                            sess.state.u_hp[di] = 9999;
                            sess.state.u_spotted[di] = 3;
                            // Fast-paced showreel cadence so EVERY heavy gun fires 2–3 dramatic shots on screen!
                            if def.aim_ticks > 8 {
                                sess.state.u_aim_timer[hi] = sess.state.u_aim_timer[hi].min(5);
                                sess.state.u_reload_timer[hi] = sess.state.u_reload_timer[hi].min(12);
                            }
                        }
                        shots_fired += sess.sim.events[..sess.sim.ev_count].iter().filter(|e| e.kind == VEV_MUZZLE).count();
                        renderer.ingest_events(&sess.sim, &sess.state);
                        let r_ref = &renderer;
                        audio.ingest_sim_events(
                            &sess.sim,
                            &sess.state,
                            |wx, wy| r_ref.world_to_fb(wx, wy),
                            r_ref.layout.view_w, r_ref.layout.view_h, r_ref.zoom, false,
                        );
                        sim_ticks_done += 1;
                    }

                    let target_fx = ((f as f32) * (60.0 / FPS as f32)).floor() as i32;
                    while fx_steps_done < target_fx {
                        renderer.step_fx();
                        fx_steps_done += 1;
                    }

                    renderer.render_alpha = alpha;
                    renderer.render(&sess, &empty_sel, false, 1.0, AudioHudState::default(), &disp);
                    for y in 0..SIZE {
                        let src_row = (crop_y0 + y) * fb_w + crop_x0;
                        crop_fb[y * SIZE..(y + 1) * SIZE].copy_from_slice(&renderer.fb[src_row..src_row + SIZE]);
                    }
                    let phase_tag = if is_air { "AIR SUPERIORITY" } else if engage_issued || shots_fired > 0 { "LIVE ENGAGEMENT" } else { "ADVANCE" };
                    stamp_dossier_overlay(&mut crop_fb, SIZE, SIZE, def, fac, st, phase_tag, ci + 1, 3);

                    let bright = if ci == 0 && f < 4 { (f as f32 + 1.0) / 4.0 } else { 1.0 };
                    pipe.push_fb(&crop_fb, bright);
                    if act_i == 2 && ci == 2 && f + 1 == clip_frames {
                        last_battle_fb.copy_from_slice(&crop_fb);
                    }
                    mixer.render_interleaved(&mut frame_audio, 2);
                    audio_out.extend_from_slice(&frame_audio);
                }
                println!("  [SHOWREEL] {} clip {}/3 -> #{:03} {} (shots={}, in_frame_tgt={})", fac.slug.to_uppercase(), ci + 1, uid, def.name, shots_fired, in_frame_tgt);
            }

            // 3. Clean fade-to-black beat before next faction card (or before grand end title!)
            if act_i < 2 {
                for _ in 0..3 {
                    pipe.push_fb(&black_fb, 0.0);
                    mixer.render_interleaved(&mut frame_audio, 2);
                    audio_out.extend_from_slice(&frame_audio);
                }
            } else {
                for k in 0..7 {
                    let b = 1.0 - ((k as f32 + 1.0) / 7.0);
                    pipe.push_fb(&last_battle_fb, b);
                    mixer.render_interleaved(&mut frame_audio, 2);
                    audio_out.extend_from_slice(&frame_audio);
                }
            }
        }

        // 4. Pure obsidian Grand End Title Screen (138 frames = 5.52s: 3f black, 10f fade in, 107f = 4.28s solid hold, 18f fade out!)
        for _ in 0..3 {
            pipe.push_fb(&black_fb, 0.0);
            mixer.render_interleaved(&mut frame_audio, 2);
            audio_out.extend_from_slice(&frame_audio);
        }
        for k in 0..135 {
            let card = render_grand_end_title_screen(&emblems, (k as f32) * 0.08);
            let bright = if k < 10 {
                (k as f32 + 1.0) / 10.0
            } else if k >= 117 {
                1.0 - ((k - 117) as f32 + 1.0) / 18.0
            } else {
                1.0
            };
            pipe.push_fb(&card, bright);
            mixer.render_interleaved(&mut frame_audio, 2);
            audio_out.extend_from_slice(&frame_audio);
        }

        pipe.finish();

        // Smooth 0.4s fade-in and 2.0s fade-out on SFX+Rain WAV
        let total_stereo_frames = audio_out.len() / 2;
        let fi_n = ((SR as f32) * 0.40) as usize;
        let fo_n = ((SR as f32) * 2.00) as usize;
        for s in 0..total_stereo_frames {
            let mut g = 1.0f32;
            if s < fi_n { g *= (s as f32) / (fi_n.max(1) as f32); }
            if s + fo_n >= total_stereo_frames {
                let t = (total_stereo_frames.saturating_sub(s) as f32 / fo_n.max(1) as f32).clamp(0.0, 1.0);
                g *= t * t;
            }
            audio_out[s * 2] *= g;
            audio_out[s * 2 + 1] *= g;
        }
        write_wav_stereo_16(&tmp_wav, &audio_out, SR);

        // Mux epic climax section (20s..50s) of `menu_command_grid.ogg` + Rain & Weapon SFX WAV, mastered -13.5 LUFS!
        let dur_sec = (total_stereo_frames as f64) / (SR as f64);
        let fade_out_start = (dur_sec - 2.2).max(1.0);
        let af = format!(
            "[1:a]volume=0.82,afade=t=in:st=0:d=0.6,afade=t=out:st={fade_out_start:.3}:d=2.1[mus];\
             [2:a]volume=1.35[sfx];\
             [mus][sfx]amix=inputs=2:duration=shortest:normalize=0,alimiter=limit=0.84:attack=3:release=50[aout]"
        );
        let st_mux = ProcCommand::new("ffmpeg")
            .args([
                "-y", "-loglevel", "error",
                "-i", tmp_vid.to_str().unwrap(),
                "-ss", "20.0", "-i", "assets/music/menu_command_grid.ogg",
                "-i", tmp_wav.to_str().unwrap(),
                "-filter_complex", &af,
                "-map", "0:v", "-map", "[aout]",
                "-c:v", "copy",
                "-c:a", "aac", "-b:a", "256k", "-ar", "44100",
                "-shortest",
                "-movflags", "+faststart",
                out_mp4.to_str().unwrap(),
            ])
            .status()
            .expect("mux 30s showreel mp4");
        assert!(st_mux.success(), "ffmpeg 30s showreel mux failed");
        let _ = fs::remove_file(&tmp_vid);
        let _ = fs::remove_file(&tmp_wav);
        let mb = fs::metadata(&out_mp4).map(|m| m.len() as f64 / (1024.0 * 1024.0)).unwrap_or(0.0);
        println!(
            "[SHOWREEL-30S DONE] {:.2}s | {:.2} MB -> {} ({:.1}s render)",
            dur_sec, mb, out_mp4.display(), t0.elapsed().as_secs_f32()
        );
        return;
    }
    let total_frames_per_unit: usize = (92 * FPS) / 20; // 115 frames = 4.60s per unit @ 25 FPS

    for fac in &FACTION_REELS {
        if let Some(ref f) = only_fac {
            if f != "all" && f != fac.slug {
                continue;
            }
        }
        let t_fac = Instant::now();
        let unit_ids: Vec<usize> = (0..NUM_UNIT_TYPES)
            .filter(|&uid| UNIT_DEFS[uid].faction == fac.faction)
            .collect();

        let emblems_all = [
            load_webp_rgb(FACTION_REELS[0].emblem_path),
            load_webp_rgb(FACTION_REELS[1].emblem_path),
            load_webp_rgb(FACTION_REELS[2].emblem_path),
        ];
        // Save end title card preview PNG if requested
        let emblem = load_webp_rgb(fac.emblem_path);
        if let Some(ref pdir) = preview_cards_dir {
            let _ = fs::create_dir_all(pdir);
            let card = render_faction_title_card(fac, unit_ids.len(), emblem.as_ref(), 0.4);
            let cp = pdir.join(format!("title_card_{}.png", fac.slug));
            write_rgb_png(cp.to_str().unwrap(), SIZE, SIZE, &card).expect("write title card png");
        }

        // Order cleanly by unit_id (matching army roster) — terrain cache rebuilds only on map change!
        let tmp_vid = PathBuf::from(format!("/tmp/neon_reel_{}_video.mp4", fac.slug));
        let tmp_wav = PathBuf::from(format!("/tmp/neon_reel_{}_sfx_rain.wav", fac.slug));
        let final_mp4 = out_dir.join(fac.out_filename);

        let mut pipe = RawVideoPipe::open(&tmp_vid);
        let mut audio = SoundEngine::new(false);
        audio.set_music_enabled(false); // Master `.ogg` map soundtrack muxed cleanly at full fidelity via ffmpeg!
        audio.set_sfx_volume(1.02);
        audio.set_rain_volume(1.12);
        audio.set_rain_level(0.86);
        let mut mixer = audio.create_offline_mixer(SR);
        let mut audio_out: Vec<f32> = Vec::with_capacity((unit_ids.len() * total_frames_per_unit + 240) * SAMPLES_PER_FRAME * 2);
        let mut frame_audio = vec![0.0f32; SAMPLES_PER_FRAME * 2];
        let black_fb = vec![0u32; SIZE * SIZE];

        println!(
            "\n[FACTION-REEL] === Rendering {} ({} units @ {}x{} {}fps + Intro/End Cards + Rain + SFX + {}) ===",
            fac.title, unit_ids.len(), SIZE, SIZE, FPS, fac.music_path
        );

        // === 0. PURE OBSIDIAN FACTION INTRO CARD (72 frames = 2.88s: 10f fade in, 52f = 2.08s solid hold, 10f fade out + 5f black) ===
        for k in 0..72usize {
            let card = render_faction_split_card(fac, emblem.as_ref(), (k as f32) * 0.10);
            let bright = if k < 10 {
                (k as f32 + 1.0) / 10.0
            } else if k >= 62 {
                1.0 - ((k - 62) as f32 + 1.0) / 10.0
            } else {
                1.0
            };
            pipe.push_fb(&card, bright);
            mixer.render_interleaved(&mut frame_audio, 2);
            audio_out.extend_from_slice(&frame_audio);
        }
        for _ in 0..5 {
            pipe.push_fb(&black_fb, 0.0);
            mixer.render_interleaved(&mut frame_audio, 2);
            audio_out.extend_from_slice(&frame_audio);
        }

        let mut last_frame_fb = vec![0u32; SIZE * SIZE];
        for (ord, &uid) in unit_ids.iter().enumerate() {
            let def = &UNIT_DEFS[uid];
            let sidx = assign_stage_idx(uid, def);
            let st = STAGES[sidx];
            let cor = corridors[sidx].unwrap();

            let mut sess = GameSession::new_on_map(st.seed, 0, st.map_id);
            sess.state.blue_ai = 0;
            sess.sim.enable_red_ai = false;
            sess.enqueue_command(Command::launch_battle());
            sess.step_live();
            for i in 0..MAX_UNITS { sess.state.u_active[i] = 0; }
            for i in 0..MAX_PROJ { sess.state.p_active[i] = 0; }
            for i in 0..MAX_WRECKS { sess.state.w_active[i] = 0; }
            renderer.clear_cosmetics();
            renderer.rain_fx = true; // Live Blade Runner acid rain falling across every stage!

            let is_inf = def.squad_size > 1;
            let is_mech = matches!(
                def.chassis_kind,
                CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER
            );
            let is_air = def.is_air;
            let has_turret = renderer.atlas.unit_sheet(uid as u8).turret.is_some();
            let can_fire = def.damage > 0 && def.range_px > 0 && !is_air;
            let is_arty = (def.traits & TRAIT_INDIRECT_ARTY) != 0 || def.min_range_px > 0;
            let in_frame_tgt = can_fire && !is_arty && def.target_domain == TARGET_GROUND && def.range_px <= 195;

            let hero_id = sess.state.spawn_unit(
                0, uid as u8, cor.start_wx << FP_SHIFT, cor.start_wy << FP_SHIFT, 1,
            );
            if hero_id < 0 { continue; }
            let hi = hero_id as usize;
            let init_heading: i16 = corridor_init_heading(cor);
            let opp_heading: i16 = ((init_heading as i32 + 128) & 255) as i16;
            sess.state.u_heading[hi] = init_heading;
            sess.state.u_turret_heading[hi] = init_heading;

            // Pre-place defending RIVAL-FACTION enemy target BEFORE frame 0 (zero pop-in, zero same-faction!)
            let target_spec: Option<(i32, i32, u8)> = if can_fire {
                let anchor_wx = cor.start_wx + cor.dir_x * 20;
                let anchor_wy = cor.start_wy + cor.dir_y * 20;
                let r_dist = if in_frame_tgt {
                    96.min((def.range_px - 18).max(68))
                } else if def.min_range_px > 0 {
                    (def.min_range_px + 90).min(def.range_px - 16).max(220)
                } else {
                    ((def.range_px * 88) / 100).clamp(195, 260).min((def.range_px - 8).max(115))
                };
                let (dwx, dwy) = find_clear_target_pos(&sess.state, anchor_wx, anchor_wy, cor, r_dist, !is_arty);
                let dt = pick_rival_target_type(def);
                Some((dwx, dwy, dt))
            } else {
                None
            };
            let (adv_wx, adv_wy) = safe_advance_waypoint(cor, target_spec);

            let base_zoom = (if is_inf { 4.10 } else if is_mech { 3.35 } else if is_air { 2.75 } else { 3.20 }) * scale_vs_512;

            // Pre-probe rock-steady tripod camera (< 1ms)
            let (tripod_wx, tripod_wy, zoom) = {
                let mut probe = GameSession::new_on_map(st.seed, 0, st.map_id);
                probe.state.blue_ai = 0;
                probe.sim.enable_red_ai = false;
                probe.enqueue_command(Command::launch_battle());
                probe.step_live();
                for i in 0..MAX_UNITS { probe.state.u_active[i] = 0; }
                let pid = probe.state.spawn_unit(0, uid as u8, cor.start_wx << FP_SHIFT, cor.start_wy << FP_SHIFT, 1);
                let pi = pid.max(0) as usize;
                probe.state.u_heading[pi] = init_heading;
                probe.state.u_turret_heading[pi] = init_heading;

                let (mut min_ix, mut max_ix, mut min_iy, mut max_iy) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                let (mut sum_wx, mut sum_wy, mut cnt) = (0.0f32, 0.0f32, 0.0f32);
                let mut pdummy: i16 = -1;
                if let Some((dwx, dwy, dt)) = target_spec {
                    let did = probe.state.spawn_unit(1, dt, dwx << FP_SHIFT, dwy << FP_SHIFT, 1);
                    if did >= 0 {
                        let di = did as usize;
                        probe.state.u_ammo[di] = 0;
                        probe.state.u_hp[di] = 9999;
                        probe.state.u_max_hp[di] = 9999;
                        probe.state.u_spotted[di] = 3;
                        probe.state.u_noise_timer[di] = 30;
                        probe.state.u_heading[di] = opp_heading;
                        probe.state.u_turret_heading[di] = opp_heading;
                        pdummy = did;
                        if in_frame_tgt {
                            let dix = (dwx - dwy) as f32;
                            let diy = ((dwx + dwy) as f32) * 0.5;
                            min_ix = min_ix.min(dix); max_ix = max_ix.max(dix);
                            min_iy = min_iy.min(diy); max_iy = max_iy.max(diy);
                            sum_wx += (dwx as f32) * 24.0; sum_wy += (dwy as f32) * 24.0; cnt += 24.0;
                        }
                    }
                }
                if is_air {
                    probe.enqueue_command(Command::move_units(
                        0, vec![pid.max(0) as u16],
                        (cor.start_wx + cor.dir_x * 68 + 16) << FP_SHIFT,
                        (cor.start_wy + cor.dir_y * 68 - 12) << FP_SHIFT, 0,
                    ));
                } else {
                    probe.enqueue_command(Command::move_units(0, vec![pid.max(0) as u16], adv_wx << FP_SHIFT, adv_wy << FP_SHIFT, 0));
                }
                for t in 0..92 {
                    if is_air && t == 32 {
                        probe.enqueue_command(Command::move_units(
                            0, vec![pid.max(0) as u16],
                            (cor.start_wx + cor.dir_x * 28 - 28) << FP_SHIFT,
                            (cor.start_wy + cor.dir_y * 28 + 38) << FP_SHIFT, 0,
                        ));
                    } else if is_air && t == 62 {
                        probe.enqueue_command(Command::move_units(
                            0, vec![pid.max(0) as u16],
                            (cor.start_wx + cor.dir_x * 84) << FP_SHIFT,
                            (cor.start_wy + cor.dir_y * 84) << FP_SHIFT, 0,
                        ));
                    }
                    if t == 24 && pdummy >= 0 {
                        if let Some((dwx, dwy, _)) = target_spec {
                            if is_arty {
                                probe.enqueue_command(Command::fire_pos(0, vec![pid.max(0) as u16], dwx << FP_SHIFT, dwy << FP_SHIFT, false));
                            } else {
                                probe.enqueue_command(Command::attack_unit(0, vec![pid.max(0) as u16], pdummy));
                            }
                        }
                    }
                    if !is_air && t == 64 {
                        let (fwx, fwy) = safe_flank_waypoint(&probe.state, probe.state.u_x[pi] >> FP_SHIFT, probe.state.u_y[pi] >> FP_SHIFT, cor, target_spec);
                        probe.enqueue_command(Command::move_units(0, vec![pid.max(0) as u16], fwx << FP_SHIFT, fwy << FP_SHIFT, 0));
                    }
                    if pdummy >= 0 {
                        let di = pdummy as usize;
                        probe.state.u_spotted[di] = 3;
                        probe.state.u_noise_timer[di] = 30;
                    }
                    probe.step_live();
                    if pdummy >= 0 {
                        let di = pdummy as usize;
                        probe.state.u_ammo[di] = 0;
                        probe.state.u_hp[di] = 9999;
                        probe.state.u_spotted[di] = 3;
                    }
                    let wx = (probe.state.u_x[pi] as f32) / ((1 << FP_SHIFT) as f32);
                    let wy = (probe.state.u_y[pi] as f32) / ((1 << FP_SHIFT) as f32);
                    let ix = wx - wy;
                    let iy = (wx + wy) * 0.5;
                    min_ix = min_ix.min(ix); max_ix = max_ix.max(ix);
                    min_iy = min_iy.min(iy); max_iy = max_iy.max(iy);
                    sum_wx += wx; sum_wy += wy; cnt += 1.0;
                }
                let span_x = (max_ix - min_ix).max(1.0);
                let span_y = (max_iy - min_iy).max(1.0);
                let max_allowed = (SIZE as f32) * if in_frame_tgt { 0.64 } else { 0.56 };
                let min_z = (if in_frame_tgt { 2.25 } else if is_air { 1.85 } else if can_fire && def.range_px < 175 { 3.25 } else { 2.35 }) * scale_vs_512;
                let fit_z = (max_allowed / span_x).min(max_allowed / span_y).min(base_zoom).max(min_z);
                let cwy = (sum_wy / cnt) - if is_air { 10.0 } else { 0.0 };
                ((sum_wx / cnt).round() as i32, cwy.round() as i32, fit_z)
            };

            let mut dummy_id: i16 = -1;
            if let Some((dwx, dwy, dt)) = target_spec {
                let did = sess.state.spawn_unit(1, dt, dwx << FP_SHIFT, dwy << FP_SHIFT, 1);
                if did >= 0 {
                    let di = did as usize;
                    sess.state.u_ammo[di] = 0;
                    sess.state.u_hp[di] = 9999;
                    sess.state.u_max_hp[di] = 9999;
                    sess.state.u_spotted[di] = 3;
                    sess.state.u_noise_timer[di] = 30;
                    sess.state.u_heading[di] = opp_heading;
                    sess.state.u_turret_heading[di] = opp_heading;
                    dummy_id = did;
                }
            }

            if is_air {
                sess.enqueue_command(Command::move_units(
                    0, vec![hero_id as u16],
                    (cor.start_wx + cor.dir_x * 68 + 16) << FP_SHIFT,
                    (cor.start_wy + cor.dir_y * 68 - 12) << FP_SHIFT, 0,
                ));
            } else {
                sess.enqueue_command(Command::move_units(0, vec![hero_id as u16], adv_wx << FP_SHIFT, adv_wy << FP_SHIFT, 0));
            }

            renderer.set_zoom_instant(zoom);
            renderer.center_camera_on_world(tripod_wx, tripod_wy);

            let mut sim_ticks_done: i32 = 0;
            let mut fx_steps_done: i32 = 0;
            let mut engage_issued = false;
            let mut phase3_issued = false;

            for f in 0..total_frames_per_unit {
                let sim_t = (f as f32) * (20.0 / FPS as f32);
                let target_tick = sim_t.floor() as i32;
                let alpha = sim_t - (target_tick as f32);

                while sim_ticks_done < target_tick {
                    if is_air && sim_ticks_done == 32 {
                        sess.enqueue_command(Command::move_units(
                            0, vec![hero_id as u16],
                            (cor.start_wx + cor.dir_x * 28 - 28) << FP_SHIFT,
                            (cor.start_wy + cor.dir_y * 28 + 38) << FP_SHIFT, 0,
                        ));
                    } else if is_air && sim_ticks_done == 62 {
                        sess.enqueue_command(Command::move_units(
                            0, vec![hero_id as u16],
                            (cor.start_wx + cor.dir_x * 84) << FP_SHIFT,
                            (cor.start_wy + cor.dir_y * 84) << FP_SHIFT, 0,
                        ));
                    }

                    if sim_ticks_done == 24 && !engage_issued && dummy_id >= 0 {
                        engage_issued = true;
                        if let Some((dwx, dwy, _)) = target_spec {
                            if is_arty {
                                sess.enqueue_command(Command::fire_pos(0, vec![hero_id as u16], dwx << FP_SHIFT, dwy << FP_SHIFT, false));
                            } else {
                                sess.enqueue_command(Command::attack_unit(0, vec![hero_id as u16], dummy_id));
                            }
                        }
                    }

                    if sim_ticks_done == 64 && !phase3_issued {
                        phase3_issued = true;
                        if !is_air {
                            let (fwx, fwy) = safe_flank_waypoint(&sess.state, sess.state.u_x[hi] >> FP_SHIFT, sess.state.u_y[hi] >> FP_SHIFT, cor, target_spec);
                            sess.enqueue_command(Command::move_units(0, vec![hero_id as u16], fwx << FP_SHIFT, fwy << FP_SHIFT, 0));
                        }
                    }

                    if dummy_id >= 0 {
                        let di = dummy_id as usize;
                        sess.state.u_spotted[di] = 3;
                        sess.state.u_noise_timer[di] = 30;
                    }

                    sess.step_live();

                    if dummy_id >= 0 {
                        let di = dummy_id as usize;
                        sess.state.u_ammo[di] = 0;
                        sess.state.u_hp[di] = 9999;
                        sess.state.u_spotted[di] = 3;
                        if def.aim_ticks > 12 {
                            sess.state.u_aim_timer[hi] = sess.state.u_aim_timer[hi].min(7);
                            sess.state.u_reload_timer[hi] = sess.state.u_reload_timer[hi].min(13);
                        }
                    }

                    if has_turret && (!can_fire || (!engage_issued && sim_ticks_done < 24)) {
                        let base = sess.state.u_heading[hi] as f32;
                        let u = (sim_ticks_done as f32) / 40.0;
                        let sweep = (u * std::f32::consts::TAU).sin() * 28.0;
                        sess.state.u_turret_heading[hi] = ((base + sweep).round() as i32 & 255) as i16;
                    }

                    renderer.ingest_events(&sess.sim, &sess.state);
                    // Feed real in-game spatial weapon SFX into our offline mixer!
                    let r_ref = &renderer;
                    let vw = r_ref.layout.view_w;
                    let vh = r_ref.layout.view_h;
                    let z = r_ref.zoom;
                    audio.ingest_sim_events(
                        &sess.sim,
                        &sess.state,
                        |wx, wy| r_ref.world_to_fb(wx, wy),
                        vw, vh, z, false,
                    );
                    sim_ticks_done += 1;
                }

                let target_fx = ((f as f32) * (60.0 / FPS as f32)).floor() as i32;
                while fx_steps_done < target_fx {
                    renderer.step_fx();
                    fx_steps_done += 1;
                }

                renderer.render_alpha = alpha;
                renderer.render(&sess, &empty_sel, false, 1.0, AudioHudState::default(), &disp);

                for y in 0..SIZE {
                    let src_row = (crop_y0 + y) * fb_w + crop_x0;
                    let dst_row = y * SIZE;
                    crop_fb[dst_row..dst_row + SIZE].copy_from_slice(&renderer.fb[src_row..src_row + SIZE]);
                }

                let phase_tag = if is_air {
                    "FLIGHT PASS"
                } else if phase3_issued {
                    "FLANK MANEUVER"
                } else if engage_issued {
                    "LIVE ENGAGEMENT"
                } else {
                    "ADVANCE MARCH"
                };
                stamp_dossier_overlay(
                    &mut crop_fb, SIZE, SIZE, def, fac, st, phase_tag, ord + 1, unit_ids.len(),
                );

                // Smooth fade-in on very first unit right after the intro faction card!
                let bright = if ord == 0 && f < 8 {
                    (f as f32 + 1.0) / 8.0
                } else {
                    1.0
                };
                pipe.push_fb(&crop_fb, bright);
                if ord + 1 == unit_ids.len() && f + 1 == total_frames_per_unit {
                    last_frame_fb.copy_from_slice(&crop_fb);
                }

                mixer.render_interleaved(&mut frame_audio, 2);
                audio_out.extend_from_slice(&frame_audio);
            }

            if (ord + 1) % 10 == 0 || ord + 1 == unit_ids.len() {
                println!(
                    "  [{}] {:2}/{:2} rendered (#{:03} {})  elapsed {:.1}s",
                    fac.slug.to_uppercase(), ord + 1, unit_ids.len(), uid, def.name,
                    t_fac.elapsed().as_secs_f32()
                );
            }
        }

        // === CLEAN FADE TO PURE BLACK -> FACTION ROSTER CARD -> NEON ORDER GRAND END CARD ===
        // 1. Fade last battlefield frame cleanly to pure #000000 (15 frames = 0.60s)
        for k in 0..15 {
            let b = 1.0 - ((k as f32 + 1.0) / 15.0);
            pipe.push_fb(&last_frame_fb, b);
            mixer.render_interleaved(&mut frame_audio, 2);
            audio_out.extend_from_slice(&frame_audio);
        }
        // 2. Clean black pause beat (5 frames = 0.20s — zero battlefield behind title card!)
        for _ in 0..5 {
            pipe.push_fb(&black_fb, 0.0);
            mixer.render_interleaved(&mut frame_audio, 2);
            audio_out.extend_from_slice(&frame_audio);
        }
        // 3. Pure obsidian NEON ORDER Grand End Title Card (140 frames = 5.60s: 12f fade in, 108f = 4.32s solid hold, 20f fade out!)
        let title_total = 12 + 108 + 20;
        for k in 0..title_total {
            let phase = (k as f32) * 0.08;
            let card_fb = render_grand_end_title_screen(&emblems_all, phase);
            let bright = if k < 12 {
                (k as f32 + 1.0) / 12.0
            } else if k >= 12 + 108 {
                1.0 - ((k - (12 + 108)) as f32 + 1.0) / 20.0
            } else {
                1.0
            };
            pipe.push_fb(&card_fb, bright);
            mixer.render_interleaved(&mut frame_audio, 2);
            audio_out.extend_from_slice(&frame_audio);
        }

        pipe.finish();

        // Apply gentle 0.6s fade-in and 2.4s smooth fade-out to SFX+Rain WAV
        let total_stereo_frames = audio_out.len() / 2;
        let fi_n = ((SR as f32) * 0.60) as usize;
        let fo_n = ((SR as f32) * 2.40) as usize;
        for s in 0..total_stereo_frames {
            let mut g = 1.0f32;
            if s < fi_n {
                g *= (s as f32) / (fi_n.max(1) as f32);
            }
            if s + fo_n >= total_stereo_frames {
                let rem = total_stereo_frames.saturating_sub(s) as f32;
                let t = (rem / fo_n.max(1) as f32).clamp(0.0, 1.0);
                g *= t * t;
            }
            audio_out[s * 2] *= g;
            audio_out[s * 2 + 1] *= g;
        }
        write_wav_stereo_16(&tmp_wav, &audio_out, SR);

        // Final studio mux: H.264 video (stream copy!) + looped master `.ogg` map music + Rain & Weapon SFX WAV!
        let dur_sec = (total_stereo_frames as f64) / (SR as f64);
        let fade_out_start = (dur_sec - 2.6).max(0.5);
        let af = format!(
            "[1:a]volume=0.72,afade=t=in:st=0:d=0.8,afade=t=out:st={fade_out_start:.3}:d=2.5[mus];\
             [2:a]volume=1.35[sfx];\
             [mus][sfx]amix=inputs=2:duration=shortest:normalize=0,alimiter=limit=0.86:attack=3:release=50[aout]"
        );
        let st_mux = ProcCommand::new("ffmpeg")
            .args([
                "-y", "-loglevel", "error",
                "-i", tmp_vid.to_str().unwrap(),
                "-stream_loop", "-1", "-i", fac.music_path,
                "-i", tmp_wav.to_str().unwrap(),
                "-filter_complex", &af,
                "-map", "0:v",
                "-map", "[aout]",
                "-c:v", "copy",
                "-c:a", "aac", "-b:a", "256k", "-ar", "44100",
                "-shortest",
                "-movflags", "+faststart",
                final_mp4.to_str().unwrap(),
            ])
            .status()
            .expect("mux final faction mp4");
        assert!(st_mux.success(), "ffmpeg mux failed for {}", fac.slug);

        let _ = fs::remove_file(&tmp_vid);
        let _ = fs::remove_file(&tmp_wav);
        let mb = fs::metadata(&final_mp4).map(|m| m.len() as f64 / (1024.0 * 1024.0)).unwrap_or(0.0);
        println!(
            "[FACTION-REEL DONE] {} | {:.1}s | {:.2} MB -> {} ({:.1}s render)",
            fac.title, dur_sec, mb, final_mp4.display(), t_fac.elapsed().as_secs_f32()
        );
    }
}
