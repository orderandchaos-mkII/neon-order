// ============================================================================
// NEON ORDER — Per-Unit Animated GIF Demo Exporter (QA + X / Social Showcase)
//
// Renders one crisp, real-time, palette-optimized looping GIF per unit against
// authentic in-map NEON ORDER environments (Fulda Sprawl, Black Forest,
// Blackout Airfield), using exact engine animation timing (20 Hz sim + 60 Hz FX
// sampled cleanly at 25 FPS = 40ms/frame with continuous `render_alpha`!).
//
// Usage:
//   cargo run --release --bin export_unit_demos -- --only 13,19,131,93,36
//   cargo run --release --bin export_unit_demos -- --baked
//   cargo run --release --bin export_unit_demos -- --all
// ============================================================================

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcCommand, Stdio};

use neon_order::engine::math::FP_SHIFT;
use neon_order::engine::replay::GameSession;
use neon_order::engine::types::*;
use neon_order::render::framebuffer::*;
use neon_order::render::png_io::write_rgb_png;
use neon_order::render::ttf_font::{draw_ttf, draw_ttf_right, draw_ttf_shadow, measure_ttf, FontFace};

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
    rain: bool,
}

const STAGES: [StageDef; 6] = [
    StageDef {
        map_id: 0,
        seed: 0x3D00_A101,
        theater_label: "FULDA SPRAWL",
        zone_label: "MAG-STREET AVENUE",
        prefer_road: true,
        prefer_forest: false,
        prefer_tarmac: false,
        prefer_industrial: false,
        rain: false,
    },
    StageDef {
        map_id: 0,
        seed: 0x3D00_A101,
        theater_label: "FULDA SPRAWL",
        zone_label: "CIVIC PLAZA RUINS",
        prefer_road: false,
        prefer_forest: false,
        prefer_tarmac: false,
        prefer_industrial: true,
        rain: true,
    },
    StageDef {
        map_id: 1,
        seed: 0x3D00_B202,
        theater_label: "BLACK FOREST",
        zone_label: "PINE HIGHWAY",
        prefer_road: true,
        prefer_forest: true,
        prefer_tarmac: false,
        prefer_industrial: false,
        rain: false,
    },
    StageDef {
        map_id: 1,
        seed: 0x3D00_B202,
        theater_label: "BLACK FOREST",
        zone_label: "WOODLAND CLEARING",
        prefer_road: false,
        prefer_forest: true,
        prefer_tarmac: false,
        prefer_industrial: false,
        rain: true,
    },
    StageDef {
        map_id: 2,
        seed: 0x3D00_C303,
        theater_label: "BLACKOUT AIRFIELD",
        zone_label: "MAIN RUNWAY TARMAC",
        prefer_road: false,
        prefer_forest: false,
        prefer_tarmac: true,
        prefer_industrial: false,
        rain: false,
    },
    StageDef {
        map_id: 2,
        seed: 0x3D00_C303,
        theater_label: "BLACKOUT AIRFIELD",
        zone_label: "FOUNDRY APRON",
        prefer_road: true,
        prefer_forest: false,
        prefer_tarmac: false,
        prefer_industrial: true,
        rain: true,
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
    dir_x: i32, // +1 or 0
    dir_y: i32, // +1 or 0
}

fn is_clear_corridor_tile(sess: &GameSession, tx: i32, ty: i32) -> bool {
    if tx < 16 || tx >= MAP_W as i32 - 16 || ty < 16 || ty >= MAP_H as i32 - 16 {
        return false;
    }
    let idx = (ty as usize) * MAP_W + (tx as usize);
    if sess.state.tile_bldg[idx] != u16::MAX {
        return false;
    }
    matches!(
        sess.state.tile_type[idx],
        TERRAIN_OPEN | TERRAIN_ROAD | TERRAIN_TARMAC | TERRAIN_INDUSTRIAL | TERRAIN_PLAZA
    )
}

/// Find a scenic, guaranteed-unobstructed 12-tile march corridor bordered by real buildings,
/// pine trees, ruins, tarmac stripes, or foundry decks!
fn find_scenic_corridor(sess: &GameSession, st: StageDef, exclude_near: Option<(i32, i32)>) -> StageCorridor {
    let mut best_score = i32::MIN;
    let mut best = StageCorridor {
        start_wx: 96 * TILE_PX,
        start_wy: 96 * TILE_PX,
        mid_wx: 103 * TILE_PX,
        mid_wy: 103 * TILE_PX,
        end_wx: 109 * TILE_PX,
        end_wy: 105 * TILE_PX,
        dir_x: 1,
        dir_y: 1,
    };

    // Scan SE diagonal (+1,+1) and East-ish (+1,0) corridors across the middle 60% of the map
    let dirs = [(1i32, 1i32), (1, 0), (0, 1)];
    for ty in (28..MAP_H as i32 - 28).step_by(3) {
        for tx in (28..MAP_W as i32 - 28).step_by(3) {
            if let Some((ex, ey)) = exclude_near {
                let d2 = (tx - ex).pow(2) + (ty - ey).pow(2);
                if d2 < 24 * 24 {
                    continue;
                }
            }
            for &(dx, dy) in &dirs {
                // Verify 12-tile corridor + 1-tile lateral clearance is 100% unobstructed!
                let mut ok = true;
                let mut lane_score = 0i32;
                let px = -dy;
                let py = dx;
                for step in -2..=11 {
                    let cx = tx + dx * step;
                    let cy = ty + dy * step;
                    for lat in -1..=1 {
                        let lx = cx + px * lat;
                        let ly = cy + py * lat;
                        if !is_clear_corridor_tile(sess, lx, ly) {
                            ok = false;
                            break;
                        }
                        if lat == 0 {
                            let tt = sess.state.tile_type[(ly as usize) * MAP_W + (lx as usize)];
                            if st.prefer_road && tt == TERRAIN_ROAD { lane_score += 24; }
                            if st.prefer_tarmac && tt == TERRAIN_TARMAC { lane_score += 26; }
                            if st.prefer_industrial && (tt == TERRAIN_INDUSTRIAL || tt == TERRAIN_PLAZA) { lane_score += 22; }
                            if tt == TERRAIN_ROAD { lane_score += 6; }
                        }
                    }
                    if !ok { break; }
                }
                if !ok { continue; }

                // Score scenic richness in a ring 2..6 tiles off the corridor (buildings, trees, ruins, cover!)
                let mut scenery = 0i32;
                let mut bldg_hits = 0i32;
                let mut forest_hits = 0i32;
                for step in 0..=9 {
                    let cx = tx + dx * step;
                    let cy = ty + dy * step;
                    for lat in [-5, -4, -3, -2, 2, 3, 4, 5] {
                        let lx = (cx + px * lat).clamp(1, MAP_W as i32 - 2) as usize;
                        let ly = (cy + py * lat).clamp(1, MAP_H as i32 - 2) as usize;
                        let idx = ly * MAP_W + lx;
                        let tt = sess.state.tile_type[idx];
                        if sess.state.tile_bldg[idx] != u16::MAX || tt == TERRAIN_BUILDING {
                            bldg_hits += 1;
                            scenery += if st.prefer_forest { 4 } else { 14 };
                        } else if tt == TERRAIN_DENSE_COVER {
                            forest_hits += 1;
                            // Keep scenic forest lush BEHIND the corridor (lat <= -3), never blocking the foreground camera!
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
                // Mild preference for diagonal SE (+1,+1) so isometric 3/4 silhouette pops!
                let diag_bonus = if dx == 1 && dy == 1 { 40 } else { 0 };
                // Avoid overly boxed-in buildings right in front of camera (south-side occlusion)
                let total = lane_score + scenery.min(480) + diag_bonus + (bldg_hits.min(18) * 3) + (forest_hits.min(28) * 3);
                if total > best_score {
                    best_score = total;
                    let sx = tx * TILE_PX + TILE_PX / 2;
                    let sy = ty * TILE_PX + TILE_PX / 2;
                    let mx = (tx + dx * 6) * TILE_PX + TILE_PX / 2;
                    let my = (ty + dy * 6) * TILE_PX + TILE_PX / 2;
                    // End waypoint curves slightly laterally so the unit showcases multiple headings!
                    let ex = (tx + dx * 10 + px * 1) * TILE_PX + TILE_PX / 2;
                    let ey = (ty + dy * 10 + py * 1) * TILE_PX + TILE_PX / 2;
                    best = StageCorridor {
                        start_wx: sx,
                        start_wy: sy,
                        mid_wx: mx,
                        mid_wy: my,
                        end_wx: ex,
                        end_wy: ey,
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
    s: &neon_order::engine::state::SimState,
    hwx: i32,
    hwy: i32,
    cor: StageCorridor,
    r_dist: i32,
    need_los: bool,
) -> (i32, i32) {
    let base_ang = (cor.dir_y as f32).atan2(cor.dir_x as f32);
    // Try corridor forward first, then slight offsets so direct-fire units NEVER spawn decoys behind buildings!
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

fn assign_stage_idx(uid: usize, def: &UnitDef) -> usize {
    if def.is_air {
        // Aircraft showcase best over Airfield Runway, Black Forest canopy, and Fulda skyline
        match uid % 3 {
            0 => 4, // Blackout Airfield Main Runway
            1 => 2, // Black Forest Pine Highway
            _ => 0, // Fulda Sprawl Mag-Street
        }
    } else if matches!(def.chassis_kind, CHASSIS_INF_SNIPER | CHASSIS_INF_PHASE | CHASSIS_VEH_SCOUT) {
        if uid % 2 == 0 { 2 } else { 3 } // Black Forest stealth/recon Showcase!
    } else {
        (uid + (def.faction as usize) * 2) % STAGES.len()
    }
}

fn faction_info(fac: u8) -> (&'static str, &'static str, u32) {
    match fac {
        FACTION_AEGIS => ("aegis", "AEGIS // PAX-0", 0x38bdf8),
        FACTION_FERRUM => ("ferrum", "FERRUM-9 // FOUNDRY", 0xfb923c),
        FACTION_CHIMERA => ("chimera", "CHIMERA // VELVET NULL", 0xc084fc),
        _ => ("other", "NEON ORDER", 0x94a3b8),
    }
}

fn sanitize_slug(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_u = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_u = false;
        } else if !prev_u && !out.is_empty() {
            out.push('_');
            prev_u = true;
        }
    }
    out.trim_end_matches('_').to_string()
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

/// Stamp sleek, minimal X-ready tactical unit dossier card in top-left & watermark in bottom-right.
fn stamp_x_overlay(
    fb: &mut [u32],
    w: usize,
    h: usize,
    def: &UnitDef,
    stage: StageDef,
    phase_tag: &str,
) {
    let (_, fac_label, accent) = faction_info(def.faction);
    let title = format!("{}  [{}]", def.name, def.code);
    let sub = format!("{}  ·  {}", def.role, stage.theater_label);

    let (tw, _) = measure_ttf(&title, FontFace::GroteskBold, 16.0, 0.35);
    let (sw, _) = measure_ttf(&sub, FontFace::MonoReg, 9.8, 0.25);
    let card_w = (tw.max(sw).max(185) + 26).min(w as i32 - 24);
    let card_h = 58;
    let x0 = 10;
    let y0 = 10;

    // Dark obsidian backing + subtle 1px border + bright faction left bar
    blend_rect_alpha(fb, w, h, x0, y0, card_w, card_h, 0x070a10, 202);
    blend_rect_alpha(fb, w, h, x0, y0, card_w, 1, accent, 110);
    blend_rect_alpha(fb, w, h, x0, y0 + card_h - 1, card_w, 1, 0x334155, 130);
    blend_rect_alpha(fb, w, h, x0, y0, 3, card_h, accent, 255);

    let fac_line = format!("{fac_label}  ·  #{:03}", def.id);
    draw_ttf(fb, w, h, x0 + 11, y0 + 6, &fac_line, FontFace::MonoBold, 9.5, accent, 0.7);
    draw_ttf_shadow(fb, w, h, x0 + 11, y0 + 19, &title, FontFace::GroteskBold, 16.0, 0xf1f5f9, 0.35);
    draw_ttf(fb, w, h, x0 + 11, y0 + 40, &sub, FontFace::MonoReg, 9.8, 0x94a3b8, 0.25);

    // Subtle bottom-left live animation state pill (great for spotting animation timing in QA!)
    let pill_txt = format!("{phase_tag}  ·  {}", stage.zone_label);
    let (pw, _) = measure_ttf(&pill_txt, FontFace::MonoBold, 9.2, 0.5);
    let pill_w = pw + 16;
    let py0 = h as i32 - 27;
    blend_rect_alpha(fb, w, h, 10, py0, pill_w, 17, 0x070a10, 180);
    blend_rect_alpha(fb, w, h, 10, py0, 2, 17, accent, 220);
    draw_ttf(fb, w, h, 17, py0 + 4, &pill_txt, FontFace::MonoBold, 9.2, 0xcbd5e1, 0.5);

    // Bottom-right sleek NEON ORDER watermark
    let wm = "NEON ORDER";
    let (ww, _) = measure_ttf(wm, FontFace::GroteskBold, 11.5, 1.3);
    blend_rect_alpha(fb, w, h, w as i32 - ww - 22, py0 - 1, ww + 12, 18, 0x070a10, 150);
    draw_ttf_right(fb, w, h, w as i32 - 15, py0 + 2, wm, FontFace::GroteskBold, 11.5, 0xe2e8f0, 1.3);

    // Ultra-subtle 1px outer frame edge
    blend_rect_alpha(fb, w, h, 0, 0, w as i32, 1, 0x1e293b, 140);
    blend_rect_alpha(fb, w, h, 0, h as i32 - 1, w as i32, 1, 0x1e293b, 140);
}

fn encode_gif_via_ffmpeg(frames_rgb: &[Vec<u8>], w: usize, h: usize, fps: usize, max_colors: usize, out_gif: &Path) {
    if let Some(p) = out_gif.parent() {
        fs::create_dir_all(p).expect("mkdir out");
    }
    let filter = format!(
        "[0:v]split[s0][s1];[s0]palettegen=max_colors={max_colors}:stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=3:diff_mode=rectangle"
    );
    let mut child = ProcCommand::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            &format!("{w}x{h}"),
            "-r",
            &format!("{fps}"),
            "-i",
            "-",
            "-filter_complex",
            &filter,
            "-gifflags",
            "+transdiff",
            "-loop",
            "0",
            out_gif.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn ffmpeg gif encoder");

    {
        let mut stdin = BufWriter::with_capacity(w * h * 3, child.stdin.take().unwrap());
        for frame in frames_rgb {
            stdin.write_all(frame).expect("write gif frame");
        }
        stdin.flush().unwrap();
    }
    let st = child.wait().expect("wait ffmpeg gif");
    assert!(st.success(), "ffmpeg gif encode failed for {}", out_gif.display());
}

fn find_baked_unit_ids() -> HashSet<usize> {
    let mut out = HashSet::new();
    let dir = PathBuf::from("assets/baked_3d");
    if let Ok(rd) = fs::read_dir(&dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if !p.is_dir() || p.file_name().and_then(|s| s.to_str()) == Some("deaths") {
                continue;
            }
            if !p.join("body.webp").exists() {
                continue;
            }
            if let Ok(txt) = fs::read_to_string(p.join("meta.json")) {
                if let Some(pos) = txt.find("\"unit_id\"") {
                    let rest = &txt[pos + 9..];
                    if let Some(c) = rest.find(':') {
                        let val = rest[c + 1..].trim_start();
                        let end = val.find([',', '}', '\n', '\r']).unwrap_or(val.len());
                        if let Ok(id) = val[..end].trim().parse::<usize>() {
                            out.insert(id);
                        }
                    }
                }
            }
        }
    }
    out
}

fn write_gallery_html(out_root: &Path, items: &[(usize, String, String, String, String, String)]) {
    let mut cards = String::new();
    for (uid, fac_slug, fac_lbl, name, code, rel_gif) in items {
        let def = &UNIT_DEFS[*uid];
        let cat = if def.is_air {
            "air"
        } else if def.squad_size > 1 {
            "infantry"
        } else if matches!(def.chassis_kind, CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER) {
            "walker"
        } else {
            "vehicle"
        };
        cards.push_str(&format!(
            "<div class=\"card\" data-fac=\"{fac_slug}\" data-cat=\"{cat}\">\
             <img src=\"{rel_gif}\" loading=\"lazy\" alt=\"{name}\">\
             <div class=\"meta\"><span class=\"tag {fac_slug}\">{fac_lbl}</span>\
             <strong>#{uid:03} {name} [{code}]</strong>\
             <small>{}</small></div></div>\n",
            def.role
        ));
    }

    let html = format!(r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<title>NEON ORDER — Unit Animation Demo QA &amp; X Gallery</title>
<style>
  body {{ margin:0; background:#090c12; color:#e2e8f0; font-family:system-ui,sans-serif; padding:20px; }}
  h1 {{ margin:0 0 12px; font-size:20px; letter-spacing:0.08em; }}
  .bar {{ display:flex; flex-wrap:wrap; gap:8px; margin-bottom:18px; }}
  button {{ background:#141a24; color:#cbd5e1; border:1px solid #283548; padding:6px 12px; cursor:pointer; font-weight:600; border-radius:4px; }}
  button.on {{ background:#1e293b; border-color:#38bdf8; color:#38bdf8; }}
  .grid {{ display:grid; grid-template-columns:repeat(auto-fill, minmax(290px, 1fr)); gap:14px; }}
  .card {{ background:#0f141d; border:1px solid #1e293b; border-radius:6px; overflow:hidden; }}
  .card img {{ width:100%; display:block; aspect-ratio:1/1; image-rendering:auto; }}
  .meta {{ padding:8px 10px; display:flex; flex-direction:column; gap:3px; font-size:12px; }}
  .tag {{ font-size:10px; font-weight:700; letter-spacing:0.08em; }}
  .tag.aegis {{ color:#38bdf8; }}
  .tag.ferrum {{ color:#fb923c; }}
  .tag.chimera {{ color:#c084fc; }}
  small {{ color:#94a3b8; }}
</style>
</head>
<body>
<h1>NEON ORDER // UNIT ANIMATION DEMO GALLERY ({count} UNITS)</h1>
<div class="bar">
  <button class="on" onclick="fFac('all',this)">ALL FACTIONS</button>
  <button onclick="fFac('aegis',this)">AEGIS</button>
  <button onclick="fFac('ferrum',this)">FERRUM-9</button>
  <button onclick="fFac('chimera',this)">CHIMERA</button>
  <span style="width:16px"></span>
  <button class="on" onclick="fCat('all',this)">ALL TYPES</button>
  <button onclick="fCat('infantry',this)">INFANTRY</button>
  <button onclick="fCat('vehicle',this)">VEHICLES</button>
  <button onclick="fCat('walker',this)">WALKERS</button>
  <button onclick="fCat('air',this)">AIRCRAFT</button>
</div>
<div class="grid">{cards}</div>
<script>
let curF='all', curC='all';
function apply() {{
  document.querySelectorAll('.card').forEach(el => {{
    const okF = curF==='all' || el.dataset.fac===curF;
    const okC = curC==='all' || el.dataset.cat===curC;
    el.style.display = (okF && okC) ? '' : 'none';
  }});
}}
function fFac(v,b) {{ curF=v; b.parentElement.querySelectorAll('button').forEach((x,i)=>{{if(i<4)x.classList.remove('on')}}); b.classList.add('on'); apply(); }}
function fCat(v,b) {{ curC=v; b.parentElement.querySelectorAll('button').forEach((x,i)=>{{if(i>=4)x.classList.remove('on')}}); b.classList.add('on'); apply(); }}
</script>
</body>
</html>
"#, count = items.len());
    fs::write(out_root.join("index.html"), html).expect("write gallery index.html");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut size: usize = 512;
    let mut fps: usize = 20;
    let mut out_dir = PathBuf::from("exports/unit_demos");
    let mut out_mp4: Option<PathBuf> = None;
    let mut only_arg: Option<String> = None;
    let mut baked_only = false;
    let mut overlay = true;
    let mut save_stills = false;
    let mut in_frame_target = false;

    let mut ai = 1;
    while ai < args.len() {
        match args[ai].as_str() {
            "--size" => { ai += 1; size = args[ai].parse().unwrap_or(512); }
            "--fps" => { ai += 1; fps = args[ai].parse().unwrap_or(20); }
            "--out" => { ai += 1; out_dir = PathBuf::from(&args[ai]); }
            "--mp4" => { ai += 1; out_mp4 = Some(PathBuf::from(&args[ai])); }
            "--only" => { ai += 1; only_arg = Some(args[ai].clone()); }
            "--baked" => { baked_only = true; }
            "--all" => { baked_only = false; only_arg = None; }
            "--no-overlay" => { overlay = false; }
            "--stills" => { save_stills = true; }
            "--in-frame-target" => { in_frame_target = true; }
            _ => {}
        }
        ai += 1;
    }

    let mut target_ids: Vec<usize> = if let Some(spec) = only_arg {
        let mut ids = Vec::new();
        for tok in spec.split(',') {
            let t = tok.trim();
            if t.is_empty() { continue; }
            if let Ok(id) = t.parse::<usize>() {
                if id < NUM_UNIT_TYPES { ids.push(id); }
            } else {
                let up = t.to_ascii_uppercase();
                for (i, d) in UNIT_DEFS.iter().enumerate() {
                    if d.code.eq_ignore_ascii_case(&up) || d.name.to_ascii_uppercase().contains(&up) {
                        ids.push(i);
                    }
                }
            }
        }
        ids
    } else if baked_only {
        let mut v: Vec<usize> = find_baked_unit_ids().into_iter().collect();
        v.sort_unstable();
        v
    } else {
        (0..NUM_UNIT_TYPES).collect()
    };

    if target_ids.is_empty() {
        eprintln!("No units selected!");
        return;
    }

    // Group units by stage map_id so PixelRenderer only rebuilds its terrain cache <= 3 times total!
    let mut work: Vec<(usize, usize)> = target_ids
        .drain(..)
        .map(|uid| (assign_stage_idx(uid, &UNIT_DEFS[uid]), uid))
        .collect();
    work.sort_by_key(|&(sidx, uid)| (STAGES[sidx].map_id, sidx, uid));

    println!(
        "[UNIT-DEMOS] Exporting {} unit demo GIFs ({}x{} @ {} FPS) -> {}",
        work.len(),
        size,
        size,
        fps,
        out_dir.display()
    );

    let render_w = size.max(760);
    let render_h = size.max(600);
    let mut renderer = PixelRenderer::with_size(render_w, render_h);
    renderer.set_clean_viewport(true);
    let fb_w = renderer.fb_w;
    let fb_h = renderer.fb_h;
    let crop_x0 = (fb_w.saturating_sub(size)) / 2;
    let crop_y0 = (fb_h.saturating_sub(size)) / 2;
    let mut crop_fb = vec![0u32; size * size];
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.show_video_menu = false;
    renderer.show_keys_overlay = false;
    renderer.show_objectives = false;
    renderer.fog_of_war = false;
    renderer.zone_fill_on = false;

    let disp = DisplaySettings {
        win_w: fb_w,
        win_h: fb_h,
        ..DisplaySettings::default()
    };
    let empty_sel = BTreeSet::new();

    // Pre-build the 3 base maps & find 6 distinct scenic corridors (2 per map)!
    let mut base_sessions: [Option<GameSession>; 3] = [None, None, None];
    let mut corridors: [Option<StageCorridor>; 6] = [None; 6];
    for (si, st) in STAGES.iter().enumerate() {
        let mi = st.map_id as usize;
        if base_sessions[mi].is_none() {
            let mut sess = GameSession::new_on_map(st.seed, 0, st.map_id);
            sess.state.blue_ai = 0;
            sess.enqueue_command(Command::launch_battle());
            sess.step_live();
            base_sessions[mi] = Some(sess);
        }
        let excl = if si % 2 == 1 {
            corridors[si - 1].map(|c| (c.start_wx / TILE_PX, c.start_wy / TILE_PX))
        } else {
            None
        };
        corridors[si] = Some(find_scenic_corridor(base_sessions[mi].as_ref().unwrap(), *st, excl));
    }

    let total_frames: usize = (fps * 46) / 10; // 4.60 seconds -> 115 frames @ 25 FPS (exact 92 sim ticks!)
    let mut gallery_items: Vec<(usize, String, String, String, String, String)> = Vec::new();
    let t_all = std::time::Instant::now();

    for (done_idx, &(sidx, uid)) in work.iter().enumerate() {
        let def = &UNIT_DEFS[uid];
        let st = STAGES[sidx];
        let cor = corridors[sidx].unwrap();
        let (fac_slug, fac_lbl, _) = faction_info(def.faction);
        let slug = sanitize_slug(def.name);
        let rel_gif = format!("{fac_slug}/{uid:03}_{slug}.gif");
        let out_gif = out_dir.join(&rel_gif);

        // Fresh deterministic session on this map with zero clutter units
        let mut sess = GameSession::new_on_map(st.seed, 0, st.map_id);
        sess.state.blue_ai = 0;
        sess.enqueue_command(Command::launch_battle());
        sess.step_live();
        for i in 0..MAX_UNITS {
            sess.state.u_active[i] = 0;
        }
        renderer.clear_cosmetics();
        renderer.rain_fx = false;
        let _ = st.rain;

        let is_inf = def.squad_size > 1;
        let is_mech = matches!(
            def.chassis_kind,
            CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER
        );
        let is_air = def.is_air;
        let has_turret = renderer.atlas.unit_sheet(uid as u8).turret.is_some();
        let can_fire = def.damage > 0 && def.range_px > 0 && !is_air;

        // Spawn hero unit at scenic corridor start
        let hero_id = sess.state.spawn_unit(
            0,
            uid as u8,
            cor.start_wx << FP_SHIFT,
            cor.start_wy << FP_SHIFT,
            1,
        );
        if hero_id < 0 {
            eprintln!("  [SKIP] Failed to spawn unit {uid} ({})", def.name);
            continue;
        }
        let hi = hero_id as usize;
        let init_heading: i16 = match (cor.dir_x, cor.dir_y) {
            (1, 1) => 0,   // SE
            (1, 0) => 224, // E-SE
            _ => 32,       // S-SE
        };
        sess.state.u_heading[hi] = init_heading;
        sess.state.u_turret_heading[hi] = init_heading;

        // Order Phase 1 approach march along the scenic corridor!
        sess.enqueue_command(Command::move_units(
            0,
            vec![hero_id as u16],
            cor.mid_wx << FP_SHIFT,
            cor.mid_wy << FP_SHIFT,
            0,
        ));

        let base_zoom = if is_inf {
            4.10
        } else if is_mech {
            3.35
        } else if is_air {
            2.75
        } else {
            3.20
        };

        // Pre-probe trajectory midpoint on a lightweight dry-run (takes <1ms!) so ALL units (ground & air!)
        // get a ROCK-STEADY TRIPOD CAMERA: 100% true foot-plant & flight-speed QA + sub-1MB 256-color GIFs!
        let (tripod_wx, tripod_wy, zoom) = {
            let mut probe = GameSession::new_on_map(st.seed, 0, st.map_id);
            probe.state.blue_ai = 0;
            probe.enqueue_command(Command::launch_battle());
            probe.step_live();
            for i in 0..MAX_UNITS { probe.state.u_active[i] = 0; }
            let pid = probe.state.spawn_unit(0, uid as u8, cor.start_wx << FP_SHIFT, cor.start_wy << FP_SHIFT, 1);
            let pi = pid.max(0) as usize;
            probe.state.u_heading[pi] = init_heading;
            if is_air {
                // Tight S-curve pass right across the scenic runway/clearing so aircraft & ground shadow stay in frame!
                probe.enqueue_command(Command::move_units(
                    0,
                    vec![pid.max(0) as u16],
                    (cor.start_wx + cor.dir_x * 68 + 16) << FP_SHIFT,
                    (cor.start_wy + cor.dir_y * 68 - 12) << FP_SHIFT,
                    0,
                ));
            } else {
                probe.enqueue_command(Command::move_units(0, vec![pid.max(0) as u16], cor.mid_wx << FP_SHIFT, cor.mid_wy << FP_SHIFT, 0));
            }
            let mut min_ix = f32::MAX;
            let mut max_ix = f32::MIN;
            let mut min_iy = f32::MAX;
            let mut max_iy = f32::MIN;
            let mut sum_wx = 0.0f32;
            let mut sum_wy = 0.0f32;
            let mut cnt = 0.0f32;
            let mut pdummy: i16 = -1;
            for t in 0..92 {
                if is_air && t == 32 {
                    probe.enqueue_command(Command::move_units(
                        0,
                        vec![pid.max(0) as u16],
                        (cor.start_wx + cor.dir_x * 28 - 28) << FP_SHIFT,
                        (cor.start_wy + cor.dir_y * 28 + 38) << FP_SHIFT,
                        0,
                    ));
                } else if is_air && t == 62 {
                    probe.enqueue_command(Command::move_units(
                        0,
                        vec![pid.max(0) as u16],
                        (cor.start_wx + cor.dir_x * 84) << FP_SHIFT,
                        (cor.start_wy + cor.dir_y * 84) << FP_SHIFT,
                        0,
                    ));
                }
                if t == 34 && can_fire && pdummy < 0 {
                    let hwx = probe.state.u_x[pi] >> FP_SHIFT;
                    let hwy = probe.state.u_y[pi] >> FP_SHIFT;
                    let is_arty = (def.traits & TRAIT_INDIRECT_ARTY) != 0 || def.min_range_px > 0;
                    let r_dist = if in_frame_target && !is_arty {
                        92.min((def.range_px - 8).max(65))
                    } else if def.min_range_px > 0 {
                        (def.min_range_px + 90).min(def.range_px - 16).max(220)
                    } else {
                        ((def.range_px * 88) / 100).clamp(195, 260).min((def.range_px - 8).max(115))
                    };
                    let (dwx, dwy) = find_clear_target_pos(&probe.state, hwx, hwy, cor, r_dist, !is_arty);
                    let dt = match def.target_domain {
                        TARGET_AIR => 4,
                        TARGET_SEAD => 27,
                        _ if in_frame_target && def.dmg_family == DMG_KINETIC_AP => 50,
                        _ => UTYPE_BREACHER,
                    };
                    let did = probe.state.spawn_unit(1, dt, dwx << FP_SHIFT, dwy << FP_SHIFT, 1);
                    if did >= 0 {
                        probe.state.u_ammo[did as usize] = 0;
                        probe.state.u_hp[did as usize] = 9999;
                        probe.state.u_max_hp[did as usize] = 9999;
                        pdummy = did;
                        if in_frame_target {
                            let dix = (dwx - dwy) as f32;
                            let diy = ((dwx + dwy) as f32) * 0.5;
                            min_ix = min_ix.min(dix); max_ix = max_ix.max(dix);
                            min_iy = min_iy.min(diy); max_iy = max_iy.max(diy);
                            sum_wx += (dwx as f32) * 32.0; sum_wy += (dwy as f32) * 32.0; cnt += 32.0;
                        }
                        if is_arty {
                            probe.enqueue_command(Command::fire_pos(0, vec![pid.max(0) as u16], dwx << FP_SHIFT, dwy << FP_SHIFT, false));
                        } else {
                            probe.enqueue_command(Command::attack_unit(0, vec![pid.max(0) as u16], did));
                        }
                    }
                }
                if t == 64 {
                    if pdummy >= 0 { probe.state.u_active[pdummy as usize] = 0; pdummy = -1; }
                    if !is_air {
                        probe.enqueue_command(Command::move_units(0, vec![pid.max(0) as u16], cor.end_wx << FP_SHIFT, cor.end_wy << FP_SHIFT, 0));
                    }
                }
                if !can_fire && !is_air && t == 38 {
                    probe.enqueue_command(Command::move_units(0, vec![pid.max(0) as u16], cor.end_wx << FP_SHIFT, cor.end_wy << FP_SHIFT, 0));
                }
                probe.step_live();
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
            let max_allowed = (size as f32) * if in_frame_target { 0.68 } else { 0.56 };
            let min_z = if in_frame_target {
                2.05
            } else if is_air {
                1.85
            } else if can_fire && def.range_px < 175 {
                3.25
            } else {
                2.35
            };
            let fit_z = (max_allowed / span_x).min(max_allowed / span_y).min(base_zoom).max(min_z);
            let cwy = (sum_wy / cnt) - if is_air { 10.0 } else { 0.0 };
            ((sum_wx / cnt).round() as i32, cwy.round() as i32, fit_z)
        };

        if is_air {
            // Re-issue the matching tight scenic flyby S-orbit for aircraft!
            sess.enqueue_command(Command::move_units(
                0,
                vec![hero_id as u16],
                (cor.start_wx + cor.dir_x * 68 + 16) << FP_SHIFT,
                (cor.start_wy + cor.dir_y * 68 - 12) << FP_SHIFT,
                0,
            ));
        }
        let mut sim_ticks_done: i32 = 0;
        let mut fx_steps_done: i32 = 0;
        let mut dummy_id: i16 = -1;
        let mut phase3_issued = false;
        let mut frames_rgb: Vec<Vec<u8>> = Vec::with_capacity(total_frames);

        for f in 0..total_frames {
            // Exact real-time synchronization: 20 Hz sim ticks & 60 Hz FX sampled at `fps` (25 Hz)!
            let sim_t = (f as f32) * (20.0 / fps as f32);
            let target_tick = sim_t.floor() as i32;
            let alpha = sim_t - (target_tick as f32);

            while sim_ticks_done < target_tick {
                if is_air && sim_ticks_done == 32 {
                    sess.enqueue_command(Command::move_units(
                        0,
                        vec![hero_id as u16],
                        (cor.start_wx + cor.dir_x * 28 - 28) << FP_SHIFT,
                        (cor.start_wy + cor.dir_y * 28 + 38) << FP_SHIFT,
                        0,
                    ));
                } else if is_air && sim_ticks_done == 62 {
                    sess.enqueue_command(Command::move_units(
                        0,
                        vec![hero_id as u16],
                        (cor.start_wx + cor.dir_x * 84) << FP_SHIFT,
                        (cor.start_wy + cor.dir_y * 84) << FP_SHIFT,
                        0,
                    ));
                }

                // Phase 2 (ticks 34..64): Live firing engagement against cleanly OFF-FRAME unarmed decoy!
                if sim_ticks_done == 34 && can_fire && dummy_id < 0 {
                    let hwx = sess.state.u_x[hi] >> FP_SHIFT;
                    let hwy = sess.state.u_y[hi] >> FP_SHIFT;
                    let is_arty = (def.traits & TRAIT_INDIRECT_ARTY) != 0 || def.min_range_px > 0;
                    // Keep decoy cleanly outside the 512x512 tripod crop (~195..260px away) by default,
                    // or right inside frame (`~92px` away) when `--in-frame-target` is used for beam impact QA!
                    let r_dist = if in_frame_target && !is_arty {
                        92.min((def.range_px - 8).max(65))
                    } else if def.min_range_px > 0 {
                        (def.min_range_px + 90).min(def.range_px - 16).max(220)
                    } else {
                        ((def.range_px * 88) / 100).clamp(195, 260).min((def.range_px - 8).max(115))
                    };
                    let (dwx, dwy) = find_clear_target_pos(&sess.state, hwx, hwy, cor, r_dist, !is_arty);
                    let dummy_type: u8 = match def.target_domain {
                        TARGET_AIR => 4,   // Kestrel UAV decoy for AA SAMs / Flak
                        TARGET_SEAD => 27, // Halcyon Radar-AA decoy for SEAD
                        _ if in_frame_target && def.dmg_family == DMG_KINETIC_AP => 50, // Moloch tank target so railguns fire primary AP!
                        _ => UTYPE_BREACHER, // Infantry decoy: ZERO vehicle headlight cones bleeding into frame!
                    };
                    let did = sess.state.spawn_unit(1, dummy_type, dwx << FP_SHIFT, dwy << FP_SHIFT, 1);
                    if did >= 0 {
                        let di = did as usize;
                        sess.state.u_ammo[di] = 0; // Unarmed decoy: never shoots back!
                        sess.state.u_hp[di] = 9999;
                        sess.state.u_max_hp[di] = 9999;
                        sess.state.u_spotted[di] = 3; // Always spotted so long-range tanks/snipers engage immediately!
                        sess.state.u_heading[di] = init_heading; // Face away so no light cones ever point at hero
                        dummy_id = did;
                        if is_arty {
                            sess.enqueue_command(Command::fire_pos(0, vec![hero_id as u16], dwx << FP_SHIFT, dwy << FP_SHIFT, false));
                        } else {
                            // Explicitly order attack on the off-frame decoy so combat units immediately lock & fire!
                            sess.enqueue_command(Command::attack_unit(0, vec![hero_id as u16], did));
                        }
                    }
                }

                // End firing window & issue Phase 3 angled flank/turn move!
                if sim_ticks_done == 64 && !phase3_issued {
                    phase3_issued = true;
                    if dummy_id >= 0 {
                        sess.state.u_active[dummy_id as usize] = 0;
                        dummy_id = -1;
                    }
                    if !is_air {
                        sess.enqueue_command(Command::move_units(
                            0,
                            vec![hero_id as u16],
                            cor.end_wx << FP_SHIFT,
                            cor.end_wy << FP_SHIFT,
                            0,
                        ));
                    }
                }

                // For non-firing ground vehicles, issue a graceful midpoint curve at tick 38!
                if !can_fire && !is_air && sim_ticks_done == 38 && !phase3_issued {
                    phase3_issued = true;
                    sess.enqueue_command(Command::move_units(
                        0,
                        vec![hero_id as u16],
                        cor.end_wx << FP_SHIFT,
                        cor.end_wy << FP_SHIFT,
                        0,
                    ));
                }

                // Ensure decoy is 100% spotted & loud BEFORE step_live() so long-range tanks/snipers fire immediately!
                if dummy_id >= 0 {
                    let di = dummy_id as usize;
                    sess.state.u_spotted[di] = 3;
                    sess.state.u_noise_timer[di] = 30;
                }

                sess.step_live();

                // Keep unarmed decoy immobilized, invincible & spotted while alive
                if dummy_id >= 0 {
                    let di = dummy_id as usize;
                    sess.state.u_ammo[di] = 0;
                    sess.state.u_hp[di] = 9999;
                    sess.state.u_spotted[di] = 3;
                    // For slow-aiming indirect artillery (SPH/Mortar/MLRS), compress aim/reload in the 30-tick demo window
                    // so every heavy gun fires 2 full booming parabolic salvos on camera!
                    if def.aim_ticks > 12 {
                        sess.state.u_aim_timer[hi] = sess.state.u_aim_timer[hi].min(7);
                        sess.state.u_reload_timer[hi] = sess.state.u_reload_timer[hi].min(13);
                    }
                }

                // Smooth deterministic turret scan when NOT actively firing at decoy (zero jitter!)
                if has_turret && dummy_id < 0 {
                    let base = sess.state.u_heading[hi] as f32;
                    let sweep = if sim_ticks_done < 34 {
                        let u = (sim_ticks_done as f32) / 34.0;
                        (u * std::f32::consts::TAU).sin() * 48.0
                    } else {
                        let u = ((sim_ticks_done - 64).max(0) as f32) / 28.0;
                        (u * std::f32::consts::PI).sin() * -40.0
                    };
                    sess.state.u_turret_heading[hi] = ((base + sweep).round() as i32 & 255) as i16;
                }

                renderer.ingest_events(&sess.sim, &sess.state);
                sim_ticks_done += 1;
            }

            let target_fx = (((f + 1) as f32) * (60.0 / fps as f32)).floor() as i32;
            while fx_steps_done < target_fx {
                renderer.step_fx();
                fx_steps_done += 1;
            }
            renderer.render_alpha = alpha;

            // Rock-steady tripod camera for ALL units (true foot-plant & flight QA + sub-1MB 256-color GIFs!)
            renderer.zoom = zoom;
            renderer.target_zoom = zoom;
            renderer.center_camera_on_world(tripod_wx, tripod_wy);
            renderer.clamp_camera();

            let hud = AudioHudState {
                muted: true,
                music_on: false,
                active_voices: 0,
            };
            renderer.render(&sess, &empty_sel, false, 1.0, hud, &disp);

            // Extract exact centered `size x size` square from the clean battlefield framebuffer
            for cy in 0..size {
                let src_row = (crop_y0 + cy) * fb_w + crop_x0;
                let dst_row = cy * size;
                crop_fb[dst_row..dst_row + size].copy_from_slice(&renderer.fb[src_row..src_row + size]);
            }

            if overlay {
                let phase_tag = if is_air {
                    if sim_ticks_done < 38 { "CRUISE FLIGHT" } else { "BANKING TURN" }
                } else if dummy_id >= 0 {
                    if is_inf { "FIRE & RECOIL" } else { "LIVE FIRE SALVO" }
                } else if sim_ticks_done < 34 {
                    if is_mech { "STRIDE & TURRET SCAN" } else if is_inf { "SQUAD ADVANCE" } else if has_turret { "ROLL & TURRET SCAN" } else { "TRANSIT ADVANCE" }
                } else {
                    "FLANK MANEUVER"
                };
                stamp_x_overlay(&mut crop_fb, size, size, def, st, phase_tag);
            }

            // Save optional PNG keyframe still for fast visual QA inspection
            if save_stills && f == total_frames / 2 {
                let still_path = out_gif.with_extension("png");
                if let Some(p) = still_path.parent() {
                    let _ = fs::create_dir_all(p);
                }
                let _ = write_rgb_png(still_path.to_str().unwrap(), size, size, &crop_fb);
            }

            let mut rgb = vec![0u8; size * size * 3];
            let mut o = 0usize;
            for &px in &crop_fb {
                rgb[o] = ((px >> 16) & 0xff) as u8;
                rgb[o + 1] = ((px >> 8) & 0xff) as u8;
                rgb[o + 2] = (px & 0xff) as u8;
                o += 3;
            }
            frames_rgb.push(rgb);
        }

        encode_gif_via_ffmpeg(&frames_rgb, size, size, fps, 256, &out_gif);
        let kb = fs::metadata(&out_gif).map(|m| m.len() / 1024).unwrap_or(0);
        println!(
            "  [{:3}/{}] #{:03} {:22} | {:17} | {:4} KB -> {}",
            done_idx + 1,
            work.len(),
            uid,
            def.name,
            st.theater_label,
            kb,
            out_gif.display()
        );
        gallery_items.push((
            uid,
            fac_slug.to_string(),
            fac_lbl.to_string(),
            def.name.to_string(),
            def.code.to_string(),
            rel_gif,
        ));
    }

    gallery_items.sort_by_key(|x| x.0);
    write_gallery_html(&out_dir, &gallery_items);

    if let Some(mp4_path) = out_mp4 {
        if let Some(p) = mp4_path.parent() {
            let _ = fs::create_dir_all(p);
        }
        // Stitch all exported GIFs sorted cleanly by faction (AEGIS -> FERRUM -> CHIMERA) & unit_id!
        let mut ordered = gallery_items.clone();
        ordered.sort_by_key(|x| (UNIT_DEFS[x.0].faction, x.0));
        let mut inputs: Vec<String> = Vec::new();
        let mut fc = String::new();
        for (i, item) in ordered.iter().enumerate() {
            inputs.push("-i".to_string());
            inputs.push(out_dir.join(&item.5).to_string_lossy().to_string());
            fc.push_str(&format!("[{i}:v]fps={fps},scale=720:720:flags=lanczos,setsar=1[v{i}];"));
        }
        for i in 0..ordered.len() {
            fc.push_str(&format!("[v{i}]"));
        }
        fc.push_str(&format!("concat=n={}:v=1:a=0[outv]", ordered.len()));
        let mut cmd = ProcCommand::new("ffmpeg");
        cmd.args(["-y", "-loglevel", "error"]);
        cmd.args(&inputs);
        cmd.args([
            "-filter_complex",
            &fc,
            "-map",
            "[outv]",
            "-c:v",
            "libx264",
            "-preset",
            "fast",
            "-crf",
            "16",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            mp4_path.to_str().unwrap(),
        ]);
        let st = cmd.status().expect("run ffmpeg mp4 stitch");
        assert!(st.success(), "ffmpeg mp4 stitch failed");
        let mb = fs::metadata(&mp4_path).map(|m| m.len() as f64 / (1024.0 * 1024.0)).unwrap_or(0.0);
        println!("[UNIT-DEMOS] Stitched {}-unit MP4 reel ({:.2} MB) -> {}", ordered.len(), mb, mp4_path.display());
    }

    println!(
        "[UNIT-DEMOS] Done! {} GIFs + gallery -> {} ({:.1}s)",
        gallery_items.len(),
        out_dir.join("index.html").display(),
        t_all.elapsed().as_secs_f32()
    );
}
