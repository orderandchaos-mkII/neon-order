// ============================================================================
// NEON ORDER — Interactive Per-Angle Muzzle Firing-Offset Viewer & Calibrator
//
// Shared precision tool for visually verifying & hand-tuning each unit's exact
// per-angle firing coordinates (`assets/muzzle_offsets.json`), which load into
// `UnitSheet::muzzle_offsets` as an O(1) flat array lookup (~0.3ns, Native+WASM).
//
// Features:
//   - Thin full-canvas vertical (top-to-bottom) + horizontal (left-to-right)
//     crosshair lines with open center reticle so the exact barrel tip pixel is
//     clearly visible underneath!
//   - Step cleanly through every firing frame angle (`0..7` inf, `0..15` veh/mech)
//   - Click / drag crosshair directly on the zoomed firing frame, or Arrow Keys +-1px
//   - Live in-game Muzzle Flash & 3-Part Repeating Beam preview straight off crosshair
//   - Primary (`B1`) & Twin/Secondary (`B2`) barrel support
//   - Instant save (`[S]` + auto-save on exit) directly to `assets/muzzle_offsets.json`
//
// CLI Modes:
//   cargo run --release --bin muzzle_editor
//   cargo run --release --bin muzzle_editor -- --unit 131
//   cargo run --release --bin muzzle_editor -- --seed-all
//   cargo run --release --bin muzzle_editor -- --qa-sheet /tmp/muzzle_qa.png --only 19,24,38,50,96,97,116,131
// ============================================================================

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use neon_order::engine::factions::{NUM_UNIT_TYPES, UNIT_DEFS};
use neon_order::engine::types::*;
use neon_order::render::font::{draw_text, draw_text_centered, draw_text_shadow};
use neon_order::render::png_io::write_argb_png;
use neon_order::render::sprites::{
    load_muzzle_offsets_table, save_muzzle_offsets_file, Sprite, SpriteAtlas,
};
use neon_order::render::weapon_fx::{self, BeamStyle, WeaponVfxKind};

const WIN_W: usize = 1280;
const WIN_H: usize = 780;
const LEFT_W: usize = 290;
const RIGHT_W: usize = 290;
const TOP_H: usize = 46;
const BOT_H: usize = 78;

const COMPASS_8: [&str; 8] = ["SE", "S", "SW", "W", "NW", "N", "NE", "E"];
const COMPASS_16: [&str; 16] = [
    "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW",
    "NW", "NNW", "N", "NNE", "NE", "ENE", "E", "ESE",
];

fn dir_label(dir: usize, facings: usize) -> &'static str {
    if facings == 8 {
        COMPASS_8[dir % 8]
    } else if facings == 16 {
        COMPASS_16[dir % 16]
    } else {
        COMPASS_16[((dir * 16) / facings.max(1)) % 16]
    }
}

fn find_baked_3d_ids() -> BTreeSet<usize> {
    let mut ids = BTreeSet::new();
    let base = Path::new("assets/baked_3d");
    if let Ok(entries) = fs::read_dir(base) {
        for e in entries.flatten() {
            let mp = e.path().join("meta.json");
            if let Ok(txt) = fs::read_to_string(mp) {
                if let Some(p) = txt.find("\"unit_id\"") {
                    let after = &txt[p + 9..];
                    if let Some(c) = after.find(':') {
                        let s = after[c + 1..].trim_start();
                        let end = s.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(s.len());
                        if let Ok(id) = s[..end].parse::<usize>() {
                            ids.insert(id);
                        }
                    }
                }
            }
        }
    }
    ids
}

fn fill_rect(fb: &mut [u32], bw: usize, bh: usize, x0: i32, y0: i32, rw: i32, rh: i32, col: u32) {
    let rx0 = x0.max(0) as usize;
    let ry0 = y0.max(0) as usize;
    let rx1 = (x0 + rw).min(bw as i32).max(0) as usize;
    let ry1 = (y0 + rh).min(bh as i32).max(0) as usize;
    if rx0 >= rx1 || ry0 >= ry1 {
        return;
    }
    for y in ry0..ry1 {
        let row = y * bw;
        fb[row + rx0..row + rx1].fill(col);
    }
}

fn blend_pixel(fb: &mut [u32], bw: usize, bh: usize, x: i32, y: i32, rgb: u32, alpha: u32) {
    if x < 0 || y < 0 || x >= bw as i32 || y >= bh as i32 {
        return;
    }
    let idx = (y as usize) * bw + (x as usize);
    let dst = fb[idx];
    let inv = 255 - alpha;
    let dr = (dst >> 16) & 0xff;
    let dg = (dst >> 8) & 0xff;
    let db = dst & 0xff;
    let sr = (rgb >> 16) & 0xff;
    let sg = (rgb >> 8) & 0xff;
    let sb = rgb & 0xff;
    let rr = (dr * inv + sr * alpha) >> 8;
    let rg = (dg * inv + sg * alpha) >> 8;
    let rb = (db * inv + sb * alpha) >> 8;
    fb[idx] = (rr << 16) | (rg << 8) | rb;
}

fn draw_rect_outline(fb: &mut [u32], bw: usize, bh: usize, x0: i32, y0: i32, rw: i32, rh: i32, col: u32) {
    fill_rect(fb, bw, bh, x0, y0, rw, 1, col);
    fill_rect(fb, bw, bh, x0, y0 + rh - 1, rw, 1, col);
    fill_rect(fb, bw, bh, x0, y0, 1, rh, col);
    fill_rect(fb, bw, bh, x0 + rw - 1, y0, 1, rh, col);
}

fn draw_line_alpha(
    fb: &mut [u32],
    bw: usize,
    bh: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    rgb: u32,
    alpha: u32,
) {
    let dx = (x1 - x0) as f32;
    let dy = (y1 - y0) as f32;
    let steps = dx.abs().max(dy.abs()).ceil() as i32;
    if steps <= 0 {
        blend_pixel(fb, bw, bh, x0, y0, rgb, alpha);
        return;
    }
    for s in 0..=steps {
        let t = s as f32 / steps as f32;
        let px = (x0 as f32 + dx * t).round() as i32;
        let py = (y0 as f32 + dy * t).round() as i32;
        blend_pixel(fb, bw, bh, px, py, rgb, alpha);
    }
}

/// Draw crisp nearest-neighbor zoomed RGBA sprite centered so `(anchor_x, anchor_y)` sits at `(dst_ax, dst_ay)`.
fn blit_sprite_zoomed(
    fb: &mut [u32],
    bw: usize,
    _bh: usize,
    clip: (i32, i32, i32, i32),
    sp: &Sprite,
    dst_ax: i32,
    dst_ay: i32,
    scale: i32,
) {
    let (cx0, cy0, cx1, cy1) = clip;
    for sy in 0..sp.h {
        let py0 = dst_ay + (sy as i32 - sp.anchor_y) * scale;
        let py1 = py0 + scale;
        if py1 <= cy0 || py0 >= cy1 {
            continue;
        }
        let row_src = &sp.pixels[sy * sp.w..(sy + 1) * sp.w];
        for sx in 0..sp.w {
            let p = row_src[sx];
            let a = (p >> 24) & 0xff;
            if a < 4 {
                continue;
            }
            let px0 = dst_ax + (sx as i32 - sp.anchor_x) * scale;
            let px1 = px0 + scale;
            if px1 <= cx0 || px0 >= cx1 {
                continue;
            }
            let x_start = px0.max(cx0) as usize;
            let x_end = px1.min(cx1) as usize;
            let y_start = py0.max(cy0) as usize;
            let y_end = py1.min(cy1) as usize;
            if a >= 252 {
                let rgb = p & 0x00ff_ffff;
                for y in y_start..y_end {
                    let row = y * bw;
                    fb[row + x_start..row + x_end].fill(rgb);
                }
            } else {
                let sr = (p >> 16) & 0xff;
                let sg = (p >> 8) & 0xff;
                let sb = p & 0xff;
                let inv = 255 - a;
                for y in y_start..y_end {
                    let row = y * bw;
                    for x in x_start..x_end {
                        let dst = fb[row + x];
                        let dr = (dst >> 16) & 0xff;
                        let dg = (dst >> 8) & 0xff;
                        let db = dst & 0xff;
                        let rr = (dr * inv + sr * a) >> 8;
                        let rg = (dg * inv + sg * a) >> 8;
                        let rb = (db * inv + sb * a) >> 8;
                        fb[row + x] = (rr << 16) | (rg << 8) | rb;
                    }
                }
            }
        }
    }
}

/// Draw thin full-canvas top-to-bottom vertical + left-to-right horizontal crosshair lines!
/// Leaves a crisp open gap right around `(cx, cy)` so you see the exact barrel tip pixel underneath!
fn draw_full_crosshair(
    fb: &mut [u32],
    bw: usize,
    bh: usize,
    clip: (i32, i32, i32, i32),
    cx: i32,
    cy: i32,
    rgb: u32,
    alpha: u32,
    active: bool,
) {
    let (x0, y0, x1, y1) = clip;
    let gap = if active { 4 } else { 2 };
    // Edge-to-edge thin 1px vertical line (top -> bottom)
    for y in y0..y1 {
        if (y - cy).abs() < gap {
            continue;
        }
        blend_pixel(fb, bw, bh, cx, y, rgb, alpha);
    }
    // Edge-to-edge thin 1px horizontal line (left -> right)
    for x in x0..x1 {
        if (x - cx).abs() < gap {
            continue;
        }
        blend_pixel(fb, bw, bh, x, cy, rgb, alpha);
    }
    if active {
        // Subtle 1px dark contrast halo ticks near center + crisp corner brackets around center pixel
        for d in [-gap, gap] {
            blend_pixel(fb, bw, bh, cx + d, cy - 1, 0x05080d, 190);
            blend_pixel(fb, bw, bh, cx + d, cy + 1, 0x05080d, 190);
            blend_pixel(fb, bw, bh, cx - 1, cy + d, 0x05080d, 190);
            blend_pixel(fb, bw, bh, cx + 1, cy + d, 0x05080d, 190);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilterTab {
    Baked3D,
    All,
    Infantry,
    Vehicles,
    Walkers,
    Air,
}

impl FilterTab {
    fn label(self) -> &'static str {
        match self {
            FilterTab::Baked3D => "3D",
            FilterTab::All => "ALL",
            FilterTab::Infantry => "INF",
            FilterTab::Vehicles => "VEH",
            FilterTab::Walkers => "MECH",
            FilterTab::Air => "AIR",
        }
    }
}

struct EditorState {
    atlas: SpriteAtlas,
    baked_ids: BTreeSet<usize>,
    /// Canonical editable per-unit map (`unit_id -> Vec<[(dx1, dy1), (dx2, dy2)]>`)
    offsets: BTreeMap<usize, Vec<[(i32, i32); 2]>>,
    modified_units: BTreeSet<usize>,
    filter: FilterTab,
    filtered_units: Vec<usize>,
    list_scroll: usize,
    unit_id: usize,
    dir: usize,
    active_barrel: usize, // 0 = Primary B1, 1 = Twin/Secondary B2
    preview_fx: bool,
    show_grid: bool,
    fx_tick: i32,
    fx_burst_timer: i32,
    dragging: bool,
    mouse_x: i32,
    mouse_y: i32,
    shift_down: bool,
    dirty: bool,
    toast: String,
    toast_until: Instant,
    window: Option<Rc<Window>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    fb: Vec<u32>,
    fb_w: usize,
    fb_h: usize,
    last_tick: Instant,
}

impl EditorState {
    fn new(start_unit: Option<usize>) -> Self {
        let atlas = SpriteAtlas::new();
        let baked_ids = find_baked_3d_ids();
        let saved = load_muzzle_offsets_table();
        let mut offsets = BTreeMap::new();
        let mut modified_units = BTreeSet::new();

        for uid in 0..NUM_UNIT_TYPES {
            let sheet = atlas.unit_sheet(uid as u8);
            if let Some(tbl) = saved.get(&uid) {
                if tbl.len() == sheet.facings {
                    offsets.insert(uid, tbl.clone());
                    modified_units.insert(uid);
                    continue;
                }
            }
            let px = if sheet.muzzle_px.len() == sheet.facings {
                sheet.muzzle_px.clone()
            } else {
                sheet.compute_auto_muzzle_px(uid as u8)
            };
            offsets.insert(uid, px);
        }

        let mut st = Self {
            atlas,
            baked_ids,
            offsets,
            modified_units,
            filter: FilterTab::Baked3D,
            filtered_units: Vec::new(),
            list_scroll: 0,
            unit_id: start_unit.unwrap_or(131),
            dir: 0,
            active_barrel: 0,
            preview_fx: true,
            show_grid: false,
            fx_tick: 0,
            fx_burst_timer: 0,
            dragging: false,
            mouse_x: 0,
            mouse_y: 0,
            shift_down: false,
            dirty: false,
            toast: String::new(),
            toast_until: Instant::now(),
            window: None,
            surface: None,
            fb: vec![0u32; WIN_W * WIN_H],
            fb_w: WIN_W,
            fb_h: WIN_H,
            last_tick: Instant::now(),
        };
        st.rebuild_filter();
        if let Some(u) = start_unit {
            if !st.filtered_units.contains(&u) {
                st.filter = FilterTab::All;
                st.rebuild_filter();
            }
            st.select_unit(u);
        } else if !st.filtered_units.contains(&st.unit_id) {
            if let Some(&first) = st.filtered_units.first() {
                st.select_unit(first);
            }
        }
        st
    }

    fn rebuild_filter(&mut self) {
        self.filtered_units.clear();
        for uid in 0..NUM_UNIT_TYPES {
            let def = &UNIT_DEFS[uid];
            let is_inf = def.squad_size > 1;
            let is_mech = matches!(
                def.chassis_kind,
                CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER
            );
            let ok = match self.filter {
                FilterTab::Baked3D => self.baked_ids.contains(&uid),
                FilterTab::All => true,
                FilterTab::Infantry => is_inf,
                FilterTab::Vehicles => !is_inf && !is_mech && !def.is_air,
                FilterTab::Walkers => is_mech,
                FilterTab::Air => def.is_air,
            };
            if ok {
                self.filtered_units.push(uid);
            }
        }
        if self.filtered_units.is_empty() {
            self.filtered_units = (0..NUM_UNIT_TYPES).collect();
        }
        self.list_scroll = 0;
    }

    fn select_unit(&mut self, uid: usize) {
        self.unit_id = uid.min(NUM_UNIT_TYPES - 1);
        let fac = self.atlas.unit_sheet(self.unit_id as u8).facings.max(1);
        self.dir %= fac;
        self.active_barrel = 0;
        if let Some(pos) = self.filtered_units.iter().position(|&id| id == self.unit_id) {
            let vis_rows = self.list_visible_rows();
            if pos < self.list_scroll {
                self.list_scroll = pos;
            } else if pos >= self.list_scroll + vis_rows {
                self.list_scroll = pos + 1 - vis_rows;
            }
        }
    }

    fn step_unit(&mut self, delta: i32) {
        if self.filtered_units.is_empty() {
            return;
        }
        let cur = self
            .filtered_units
            .iter()
            .position(|&id| id == self.unit_id)
            .unwrap_or(0) as i32;
        let n = self.filtered_units.len() as i32;
        let next = (cur + delta).rem_euclid(n) as usize;
        let next_uid = self.filtered_units[next];
        self.select_unit(next_uid);
    }

    fn step_angle(&mut self, delta: i32) {
        let fac = self.atlas.unit_sheet(self.unit_id as u8).facings.max(1) as i32;
        self.dir = ((self.dir as i32) + delta).rem_euclid(fac) as usize;
    }

    fn stage_rect(&self) -> (i32, i32, i32, i32) {
        let x0 = LEFT_W as i32;
        let y0 = TOP_H as i32;
        let x1 = (self.fb_w as i32 - RIGHT_W as i32).max(x0 + 200);
        let y1 = (self.fb_h as i32 - BOT_H as i32).max(y0 + 200);
        (x0, y0, x1, y1)
    }

    fn stage_zoom_and_anchor(&self) -> (i32, i32, i32) {
        let (x0, y0, x1, y1) = self.stage_rect();
        let sheet = self.atlas.unit_sheet(self.unit_id as u8);
        let sw = (x1 - x0).max(1);
        let sh = (y1 - y0).max(1);
        let fit = ((sw - 40) / sheet.frame_w.max(1) as i32)
            .min((sh - 40) / sheet.frame_h.max(1) as i32)
            .clamp(2, 6);
        // Center the sprite frame neatly inside the canvas!
        let sp = sheet.firing_sprite_for_dir(self.dir);
        let (fw, fh, ax, ay) = if let Some(s) = sp {
            (s.w as i32, s.h as i32, s.anchor_x, s.anchor_y)
        } else {
            (sheet.frame_w as i32, sheet.frame_h as i32, sheet.frame_w as i32 / 2, sheet.frame_h as i32 / 2)
        };
        let cx = (x0 + x1) / 2;
        let cy = (y0 + y1) / 2;
        let dst_ax = cx - (fw / 2 - ax) * fit;
        let dst_ay = cy - (fh / 2 - ay) * fit;
        (fit, dst_ax, dst_ay)
    }

    fn current_pair(&self) -> [(i32, i32); 2] {
        self.offsets
            .get(&self.unit_id)
            .and_then(|v| v.get(self.dir).copied())
            .unwrap_or([(0, -10), (0, -10)])
    }

    fn set_current_pt(&mut self, dx: i32, dy: i32, sync_both_if_single: bool) {
        let uid = self.unit_id;
        let d = self.dir;
        let b = self.active_barrel & 1;
        if let Some(tbl) = self.offsets.get_mut(&uid) {
            if let Some(pair) = tbl.get_mut(d) {
                let was_same = pair[0] == pair[1];
                pair[b] = (dx.clamp(-96, 96), dy.clamp(-110, 96));
                if sync_both_if_single && b == 0 && was_same {
                    pair[1] = pair[0];
                }
            }
            let clone_tbl = tbl.clone();
            self.atlas.unit_sheet_mut(uid as u8).set_muzzle_px(clone_tbl);
            self.modified_units.insert(uid);
            self.dirty = true;
        }
    }

    fn nudge_current(&mut self, ddx: i32, ddy: i32) {
        let cur = self.current_pair()[self.active_barrel & 1];
        self.set_current_pt(cur.0 + ddx, cur.1 + ddy, true);
    }

    fn set_from_canvas_mouse(&mut self, mx: i32, my: i32) {
        let (x0, y0, x1, y1) = self.stage_rect();
        if mx < x0 || mx >= x1 || my < y0 || my >= y1 {
            return;
        }
        let (zoom, dst_ax, dst_ay) = self.stage_zoom_and_anchor();
        let dx = ((mx - dst_ax) as f32 / zoom as f32).floor() as i32;
        let dy = ((my - dst_ay) as f32 / zoom as f32).floor() as i32;
        self.set_current_pt(dx, dy, true);
    }

    fn auto_detect_current(&mut self) {
        let uid = self.unit_id;
        let auto = self.atlas.unit_sheet(uid as u8).compute_auto_muzzle_px(uid as u8);
        self.atlas.unit_sheet_mut(uid as u8).set_muzzle_px(auto.clone());
        self.offsets.insert(uid, auto);
        self.modified_units.insert(uid);
        self.dirty = true;
        self.show_toast("AUTO-DETECTED ALL ANGLES FROM 3D PIXELS");
    }

    fn propagate_from_cardinals(&mut self) {
        let uid = self.unit_id;
        let b = self.active_barrel & 1;
        let prop = self.atlas.unit_sheet(uid as u8).propagate_muzzle_px_from_cardinals(b);
        if let Some(tbl) = self.offsets.get_mut(&uid) {
            let sync_all = b == 0 && tbl.iter().all(|p| p[0] == p[1]);
            for (k, &pt) in prop.iter().enumerate() {
                if let Some(pair) = tbl.get_mut(k) {
                    pair[b] = pt;
                    if sync_all {
                        pair[1] = pt;
                    }
                }
            }
            let clone_tbl = tbl.clone();
            self.atlas.unit_sheet_mut(uid as u8).set_muzzle_px(clone_tbl);
            self.modified_units.insert(uid);
            self.dirty = true;
            self.show_toast("PROPAGATED 3D FIT FROM CARDINAL ANGLES");
        }
    }

    fn sync_b1_to_b2(&mut self, all_angles: bool) {
        let uid = self.unit_id;
        if let Some(tbl) = self.offsets.get_mut(&uid) {
            if all_angles {
                for p in tbl.iter_mut() {
                    p[1] = p[0];
                }
            } else if let Some(p) = tbl.get_mut(self.dir) {
                p[1] = p[0];
            }
            let clone_tbl = tbl.clone();
            self.atlas.unit_sheet_mut(uid as u8).set_muzzle_px(clone_tbl);
            self.modified_units.insert(uid);
            self.dirty = true;
            self.show_toast(if all_angles { "SYNCED B2=B1 (ALL ANGLES)" } else { "SYNCED B2=B1 (ANGLE)" });
        }
    }

    fn save_json(&mut self) {
        let mut out: BTreeMap<usize, (&'static str, Vec<[(i32, i32); 2]>)> = BTreeMap::new();
        for (&uid, tbl) in &self.offsets {
            if uid < NUM_UNIT_TYPES {
                out.insert(uid, (UNIT_DEFS[uid].name, tbl.clone()));
            }
        }
        let path = PathBuf::from("assets/muzzle_offsets.json");
        match save_muzzle_offsets_file(&path, &out) {
            Ok(()) => {
                self.dirty = false;
                self.show_toast(&format!("SAVED {} UNITS -> assets/muzzle_offsets.json", out.len()));
            }
            Err(e) => {
                self.show_toast(&format!("SAVE FAILED: {e}"));
            }
        }
    }

    fn show_toast(&mut self, msg: &str) {
        self.toast = msg.to_string();
        self.toast_until = Instant::now() + std::time::Duration::from_secs(3);
    }

    fn list_visible_rows(&self) -> usize {
        let h = self.fb_h.saturating_sub(TOP_H + 54);
        (h / 22).max(5)
    }

    fn render(&mut self) {
        let bw = self.fb_w;
        let bh = self.fb_h;
        if self.fb.len() != bw * bh {
            self.fb.resize(bw * bh, 0x0b0f17);
        }
        self.fb.fill(0x0b0f17);

        // Top Bar
        fill_rect(&mut self.fb, bw, bh, 0, 0, bw as i32, TOP_H as i32, 0x111827);
        fill_rect(&mut self.fb, bw, bh, 0, TOP_H as i32 - 1, bw as i32, 1, 0x263449);
        draw_text_shadow(
            &mut self.fb, bw, bh, 14, 15,
            "NEON ORDER // MUZZLE FIRING-OFFSET CALIBRATOR",
            0x38bdf8, 2,
        );
        let status_txt = if self.dirty { "UNSAVED CHANGES [S]" } else { "SAVED (assets/muzzle_offsets.json)" };
        let status_col = if self.dirty { 0xfbbf24 } else { 0x4ade80 };
        draw_text_shadow(
            &mut self.fb, bw, bh, bw as i32 - (status_txt.len() as i32 * 6 + 18), 19,
            status_txt, status_col, 1,
        );

        // Left Sidebar — Filter Tabs + Unit List
        fill_rect(&mut self.fb, bw, bh, 0, TOP_H as i32, LEFT_W as i32, (bh - TOP_H) as i32, 0x0e1420);
        fill_rect(&mut self.fb, bw, bh, LEFT_W as i32 - 1, TOP_H as i32, 1, (bh - TOP_H) as i32, 0x223044);

        let tabs = [
            FilterTab::Baked3D, FilterTab::All, FilterTab::Infantry,
            FilterTab::Vehicles, FilterTab::Walkers, FilterTab::Air,
        ];
        let tab_w = (LEFT_W as i32 - 16) / tabs.len() as i32;
        for (ti, tab) in tabs.iter().enumerate() {
            let tx = 8 + (ti as i32) * tab_w;
            let ty = TOP_H as i32 + 8;
            let active = self.filter == *tab;
            fill_rect(&mut self.fb, bw, bh, tx, ty, tab_w - 3, 22, if active { 0x1e3a5f } else { 0x151e2e });
            draw_rect_outline(&mut self.fb, bw, bh, tx, ty, tab_w - 3, 22, if active { 0x38bdf8 } else { 0x273549 });
            draw_text_centered(&mut self.fb, bw, bh, tx + (tab_w - 3) / 2, ty + 8, tab.label(), if active { 0xe0f2fe } else { 0x94a3b8 }, 1);
        }

        let vis_rows = self.list_visible_rows();
        let list_y0 = TOP_H as i32 + 38;
        for row_i in 0..vis_rows {
            let idx = self.list_scroll + row_i;
            if idx >= self.filtered_units.len() {
                break;
            }
            let uid = self.filtered_units[idx];
            let def = &UNIT_DEFS[uid];
            let ry = list_y0 + (row_i as i32) * 22;
            let sel = uid == self.unit_id;
            let bg = if sel { 0x1d3557 } else if (row_i & 1) == 0 { 0x111927 } else { 0x0e1522 };
            fill_rect(&mut self.fb, bw, bh, 6, ry, LEFT_W as i32 - 14, 20, bg);
            if sel {
                fill_rect(&mut self.fb, bw, bh, 6, ry, 3, 20, 0x38bdf8);
            }
            let fac_col = match def.faction {
                FACTION_AEGIS => 0x38bdf8,
                FACTION_FERRUM => 0xfb923c,
                _ => 0xc084fc,
            };
            fill_rect(&mut self.fb, bw, bh, 12, ry + 6, 6, 8, fac_col);
            let mut label = format!("{:03} {}", uid, def.name);
            if label.len() > 29 {
                label.truncate(29);
            }
            draw_text(&mut self.fb, bw, bh, 22, ry + 7, &label, if sel { 0xffffff } else { 0xcbd5e1 }, 1);
            if self.baked_ids.contains(&uid) {
                draw_text(&mut self.fb, bw, bh, LEFT_W as i32 - 34, ry + 7, "3D", 0x4ade80, 1);
            }
        }

        // Center Stage Canvas
        let stage = self.stage_rect();
        let (sx0, sy0, sx1, sy1) = stage;
        // Subtle dark checkerboard so sprite transparency & dark edges stand out clearly
        let tile_sz = 16i32;
        for y in (sy0..sy1).step_by(tile_sz as usize) {
            for x in (sx0..sx1).step_by(tile_sz as usize) {
                let c = if (((x - sx0) / tile_sz + (y - sy0) / tile_sz) & 1) == 0 { 0x121824 } else { 0x161d2b };
                fill_rect(&mut self.fb, bw, bh, x, y, tile_sz.min(sx1 - x), tile_sz.min(sy1 - y), c);
            }
        }

        let (zoom, dst_ax, dst_ay) = self.stage_zoom_and_anchor();
        let sheet = self.atlas.unit_sheet(self.unit_id as u8);
        let fac = sheet.facings.max(1);
        let dir = self.dir % fac;
        let def = &UNIT_DEFS[self.unit_id];

        // Optional 1-sprite-pixel grid overlay
        if self.show_grid && zoom >= 3 {
            let mut gx = dst_ax % zoom;
            while gx < sx0 { gx += zoom; }
            while gx < sx1 {
                for y in sy0..sy1 { blend_pixel(&mut self.fb, bw, bh, gx, y, 0x334155, 42); }
                gx += zoom;
            }
            let mut gy = dst_ay % zoom;
            while gy < sy0 { gy += zoom; }
            while gy < sy1 {
                for x in sx0..sx1 { blend_pixel(&mut self.fb, bw, bh, x, gy, 0x334155, 42); }
                gy += zoom;
            }
        }

        // Subtle ground-anchor cross `(anchor_x, anchor_y)`
        draw_line_alpha(&mut self.fb, bw, bh, dst_ax - 10, dst_ay, dst_ax + 10, dst_ay, 0x38bdf8, 120);
        draw_line_alpha(&mut self.fb, bw, bh, dst_ax, dst_ay - 10, dst_ax, dst_ay + 10, 0x38bdf8, 120);

        // Draw assembled firing frame: body firing pose + turret (if turreted)!
        let body_row = if sheet.turret.is_some() { 0 } else { sheet.anim_frames.saturating_sub(1) };
        if let Some(body_sp) = sheet.body[0].get(body_row * fac + dir) {
            blit_sprite_zoomed(&mut self.fb, bw, bh, stage, body_sp, dst_ax, dst_ay, zoom);
        }
        if let Some(ref tur) = sheet.turret {
            if let Some(tur_sp) = tur[0].get(dir) {
                blit_sprite_zoomed(&mut self.fb, bw, bh, stage, tur_sp, dst_ax, dst_ay, zoom);
            }
        }

        // Exact firing direction vector in screen space for this facing `dir`
        let h_rad = (dir as f32) * (std::f32::consts::TAU / fac as f32);
        let fx = h_rad.cos();
        let fy = h_rad.sin();
        let sdx = fx - fy;
        let sdy = 0.5 * (fx + fy);
        let slen = sdx.hypot(sdy).max(1e-4);
        let (ux, uy) = (sdx / slen, sdy / slen);

        let pair = self.current_pair();
        let b1_sx = dst_ax + pair[0].0 * zoom + zoom / 2;
        let b1_sy = dst_ay + pair[0].1 * zoom + zoom / 2;
        let b2_sx = dst_ax + pair[1].0 * zoom + zoom / 2;
        let b2_sy = dst_ay + pair[1].1 * zoom + zoom / 2;
        let act_sx = if self.active_barrel == 0 { b1_sx } else { b2_sx };
        let act_sy = if self.active_barrel == 0 { b1_sy } else { b2_sy };

        // Faint aim guide ray projecting forward from active crosshair along facing direction
        draw_line_alpha(
            &mut self.fb, bw, bh,
            act_sx, act_sy,
            act_sx + (ux * 180.0).round() as i32,
            act_sy + (uy * 180.0).round() as i32,
            0xfde047, 80,
        );

        // Live Weapon VFX Preview directly off the active crosshair tip!
        if self.preview_fx || self.fx_burst_timer > 0 {
            let is_ind = matches!(def.chassis_kind, CHASSIS_ART_SPH | CHASSIS_ART_MORTAR | CHASSIS_ART_MLRS);
            let (vfx_kind, vfx_scale, _core_rgb, glow_rgb) =
                weapon_fx::classify_weapon_vfx(def, def.dmg_family, is_ind);
            let cycle = (self.fx_tick / 5) % 8; // 0..3 = animated shot, 4..7 = clean pause to inspect barrel!
            if cycle < 4 || self.fx_burst_timer > 0 {
                let frame = if self.fx_burst_timer > 0 {
                    ((16 - self.fx_burst_timer) / 4).clamp(0, 3) as usize
                } else {
                    cycle as usize
                };
                let eff_zoom = (zoom as f32) * sheet.render_scale;
                let tx = act_sx as f32 + ux * 175.0;
                let ty = act_sy as f32 + uy * 175.0;
                match vfx_kind {
                    WeaponVfxKind::RailgunPlasma => {
                        let bs = (0.36 + vfx_scale * 0.24) * eff_zoom * 0.56;
                        weapon_fx::blit_segmented_beam(
                            &mut self.fb, bw, bh, sy0, sy1,
                            BeamStyle::Railgun,
                            act_sx as f32, act_sy as f32, tx, ty,
                            bs, frame, (self.fx_tick as f32) * 1.4, glow_rgb, 0.92, true,
                        );
                    }
                    WeaponVfxKind::Flamer => {
                        let bs = (0.42 + vfx_scale * 0.26) * eff_zoom * 0.54;
                        weapon_fx::blit_segmented_beam(
                            &mut self.fb, bw, bh, sy0, sy1,
                            BeamStyle::Flamer,
                            act_sx as f32, act_sy as f32, tx, ty,
                            bs, frame, (self.fx_tick as f32) * 2.0, glow_rgb, 0.92, true,
                        );
                    }
                    WeaponVfxKind::BioSonic => {
                        let bs = (0.38 + vfx_scale * 0.25) * eff_zoom * 0.54;
                        weapon_fx::blit_segmented_beam(
                            &mut self.fb, bw, bh, sy0, sy1,
                            BeamStyle::BioSonic,
                            act_sx as f32, act_sy as f32, tx, ty,
                            bs, frame, (self.fx_tick as f32) * 1.7, glow_rgb, 0.92, true,
                        );
                    }
                    _ => {
                        let sp = &weapon_fx::flash_bank().flashes[vfx_kind as usize][0][frame];
                        let sc_f = vfx_scale * eff_zoom * 0.46;
                        weapon_fx::blit_directional_flash(
                            &mut self.fb, bw, bh, sy0, sy1,
                            sp, act_sx as f32, act_sy as f32, ux * 16.0, uy * 16.0,
                            sc_f, glow_rgb, 0.95,
                        );
                    }
                }
            }
        }

        // Draw Secondary (B2) full thin crosshair if distinct or selected, then Active Primary (B1)!
        if pair[1] != pair[0] || self.active_barrel == 1 {
            draw_full_crosshair(
                &mut self.fb, bw, bh, stage, b2_sx, b2_sy,
                0x22d3ee, if self.active_barrel == 1 { 220 } else { 115 }, self.active_barrel == 1,
            );
        }
        draw_full_crosshair(
            &mut self.fb, bw, bh, stage, b1_sx, b1_sy,
            0xff4444, if self.active_barrel == 0 { 230 } else { 115 }, self.active_barrel == 0,
        );

        // Stage header overlay badge
        let badge = format!(
            "#{:03} {}  |  ANGLE {:02}/{} ({})  |  ZOOM {}x",
            self.unit_id, def.name, dir + 1, fac, dir_label(dir, fac), zoom
        );
        fill_rect(&mut self.fb, bw, bh, sx0 + 10, sy0 + 10, (badge.len() as i32 * 6 + 16).min(sx1 - sx0 - 20), 22, 0x090d14);
        draw_rect_outline(&mut self.fb, bw, bh, sx0 + 10, sy0 + 10, (badge.len() as i32 * 6 + 16).min(sx1 - sx0 - 20), 22, 0x334155);
        draw_text_shadow(&mut self.fb, bw, bh, sx0 + 18, sy0 + 17, &badge, 0xfde047, 1);

        // Bottom Angle Stepper Strip (`0..facings`)
        fill_rect(&mut self.fb, bw, bh, sx0, sy1, sx1 - sx0, BOT_H as i32, 0x0f1624);
        fill_rect(&mut self.fb, bw, bh, sx0, sy1, sx1 - sx0, 1, 0x263449);
        draw_text(&mut self.fb, bw, bh, sx0 + 12, sy1 + 8, "FIRING FRAME ANGLES  ([Q]/[E] OR WHEEL OR CLICK):", 0x94a3b8, 1);
        let btn_area_w = (sx1 - sx0 - 24).max(160);
        let bw_btn = (btn_area_w / fac as i32).max(26);
        for a in 0..fac {
            let bx = sx0 + 12 + (a as i32) * bw_btn;
            let by = sy1 + 24;
            let active = a == dir;
            fill_rect(&mut self.fb, bw, bh, bx, by, bw_btn - 3, 42, if active { 0x1e3a5f } else { 0x161f30 });
            draw_rect_outline(&mut self.fb, bw, bh, bx, by, bw_btn - 3, 42, if active { 0x38bdf8 } else { 0x2a3950 });
            draw_text_centered(&mut self.fb, bw, bh, bx + (bw_btn - 3) / 2, by + 9, &format!("{:02}", a), if active { 0xffffff } else { 0x94a3b8 }, 1);
            draw_text_centered(&mut self.fb, bw, bh, bx + (bw_btn - 3) / 2, by + 24, dir_label(a, fac), if active { 0xfde047 } else { 0x64748b }, 1);
        }

        // Right Inspector & Controls Panel
        let rx0 = sx1;
        fill_rect(&mut self.fb, bw, bh, rx0, TOP_H as i32, RIGHT_W as i32, (bh - TOP_H) as i32, 0x0e1420);
        fill_rect(&mut self.fb, bw, bh, rx0, TOP_H as i32, 1, (bh - TOP_H) as i32, 0x223044);

        let mut ry = TOP_H as i32 + 14;
        let is_ind = matches!(def.chassis_kind, CHASSIS_ART_SPH | CHASSIS_ART_MORTAR | CHASSIS_ART_MLRS);
        let (vfx_kind, vfx_scale, _, _) = weapon_fx::classify_weapon_vfx(def, def.dmg_family, is_ind);
        draw_text_shadow(&mut self.fb, bw, bh, rx0 + 14, ry, "UNIT INSPECTOR", 0x38bdf8, 1); ry += 18;
        draw_text(&mut self.fb, bw, bh, rx0 + 14, ry, &format!("ID: #{:03}  CODE: {}", self.unit_id, def.code), 0xe2e8f0, 1); ry += 14;
        draw_text(&mut self.fb, bw, bh, rx0 + 14, ry, &format!("VFX: {:?} ({:.2}x)", vfx_kind, vfx_scale), 0xfde047, 1); ry += 14;
        draw_text(&mut self.fb, bw, bh, rx0 + 14, ry, &format!("SHEET: {}x{}  FACINGS: {}", sheet.frame_w, sheet.frame_h, fac), 0x94a3b8, 1); ry += 14;
        draw_text(&mut self.fb, bw, bh, rx0 + 14, ry, &format!("TURRET: {}  SCALE: {:.3}", if sheet.turret.is_some() { "YES" } else { "NO" }, sheet.render_scale), 0x94a3b8, 1); ry += 22;

        // Barrel Coordinates Box
        fill_rect(&mut self.fb, bw, bh, rx0 + 12, ry, RIGHT_W as i32 - 24, 64, 0x131c2c);
        draw_rect_outline(&mut self.fb, bw, bh, rx0 + 12, ry, RIGHT_W as i32 - 24, 64, 0x2a3950);
        let b1_col = if self.active_barrel == 0 { 0xff6b6b } else { 0x94a3b8 };
        let b2_col = if self.active_barrel == 1 { 0x22d3ee } else { 0x94a3b8 };
        draw_text(&mut self.fb, bw, bh, rx0 + 20, ry + 10, &format!("{} [1] B1 PRIMARY:  ({:+3}, {:+3}) PX", if self.active_barrel == 0 { ">" } else { " " }, pair[0].0, pair[0].1), b1_col, 1);
        draw_text(&mut self.fb, bw, bh, rx0 + 20, ry + 28, &format!("{} [2] B2 TWIN/ALT: ({:+3}, {:+3}) PX", if self.active_barrel == 1 { ">" } else { " " }, pair[1].0, pair[1].1), b2_col, 1);
        let iso_p = self.atlas.muzzle_iso_offset(self.unit_id as u8, ((dir * 256) / fac) as i16, self.active_barrel);
        draw_text(&mut self.fb, bw, bh, rx0 + 20, ry + 46, &format!("WORLD-ISO O(1): ({:+.1}, {:+.1})", iso_p.0, iso_p.1), 0x64748b, 1);
        ry += 78;

        // Clickable Tool Action Buttons
        let buttons: [(&str, &str, u32); 7] = [
            ("SAVE", "[S] SAVE MUZZLE_OFFSETS.JSON", if self.dirty { 0x166534 } else { 0x1e293b }),
            ("FX",   if self.preview_fx { "[F] LIVE VFX PREVIEW: ON" } else { "[F] LIVE VFX PREVIEW: OFF" }, if self.preview_fx { 0x1e3a5f } else { 0x1e293b }),
            ("AUTO", "[Z] AUTO-DETECT ALL ANGLES", 0x1e293b),
            ("PROP", "[P] PROPAGATE FROM CARDINALS", 0x1e293b),
            ("SYNC", "[C] SYNC B2 = B1 (THIS ANGLE)", 0x1e293b),
            ("GRID", if self.show_grid { "[G] PIXEL GRID: ON" } else { "[G] PIXEL GRID: OFF" }, 0x1e293b),
            ("FIRE", "[SPACE] TRIGGER FLASH PULSE", 0x3b2f16),
        ];
        for (bi, &(_id, lbl, bg)) in buttons.iter().enumerate() {
            let by = ry + (bi as i32) * 32;
            fill_rect(&mut self.fb, bw, bh, rx0 + 12, by, RIGHT_W as i32 - 24, 26, bg);
            draw_rect_outline(&mut self.fb, bw, bh, rx0 + 12, by, RIGHT_W as i32 - 24, 26, 0x3b4d68);
            draw_text(&mut self.fb, bw, bh, rx0 + 20, by + 9, lbl, 0xf1f5f9, 1);
        }
        ry += (buttons.len() as i32) * 32 + 16;

        // Quick Controls Cheat Sheet
        draw_text_shadow(&mut self.fb, bw, bh, rx0 + 14, ry, "CONTROLS", 0x38bdf8, 1); ry += 16;
        let help = [
            "LMB CLICK/DRAG : MOVE CROSSHAIR",
            "ARROWS         : NUDGE +-1 PX",
            "SHIFT + ARROWS : NUDGE +-4 PX",
            "Q / E / WHEEL  : STEP ANGLE",
            "TAB / PGUP/DN  : STEP UNIT",
            "1 / 2          : BARREL B1 / B2",
            "SHIFT + C      : SYNC B2 ALL",
            "ESC            : SAVE & QUIT",
        ];
        for line in help {
            draw_text(&mut self.fb, bw, bh, rx0 + 14, ry, line, 0x94a3b8, 1);
            ry += 14;
        }

        // Toast Banner
        if Instant::now() < self.toast_until && !self.toast.is_empty() {
            let tw = (self.toast.len() as i32 * 6 + 24).min(sx1 - sx0 - 20);
            let tx = (sx0 + sx1 - tw) / 2;
            let ty = sy1 - 38;
            fill_rect(&mut self.fb, bw, bh, tx, ty, tw, 26, 0x064e3b);
            draw_rect_outline(&mut self.fb, bw, bh, tx, ty, tw, 26, 0x34d399);
            draw_text_centered(&mut self.fb, bw, bh, tx + tw / 2, ty + 9, &self.toast, 0xecfdf5, 1);
        }

        // Present to softbuffer
        if let Some(surface) = self.surface.as_mut() {
            let _ = surface.resize(
                NonZeroU32::new(bw as u32).unwrap_or(NonZeroU32::MIN),
                NonZeroU32::new(bh as u32).unwrap_or(NonZeroU32::MIN),
            );
            if let Ok(mut buf) = surface.buffer_mut() {
                let n = buf.len().min(self.fb.len());
                buf[..n].copy_from_slice(&self.fb[..n]);
                let _ = buf.present();
            }
        }
    }

    fn handle_left_click(&mut self, mx: i32, my: i32) {
        let stage = self.stage_rect();
        let (sx0, sy0, sx1, sy1) = stage;

        // 1. Stage Canvas click -> position crosshair & begin drag!
        if mx >= sx0 && mx < sx1 && my >= sy0 && my < sy1 {
            self.dragging = true;
            self.set_from_canvas_mouse(mx, my);
            return;
        }

        // 2. Left Sidebar Filter Tabs
        if mx < LEFT_W as i32 && my >= TOP_H as i32 + 8 && my < TOP_H as i32 + 30 {
            let tabs = [
                FilterTab::Baked3D, FilterTab::All, FilterTab::Infantry,
                FilterTab::Vehicles, FilterTab::Walkers, FilterTab::Air,
            ];
            let tab_w = (LEFT_W as i32 - 16) / tabs.len() as i32;
            let ti = ((mx - 8) / tab_w).clamp(0, tabs.len() as i32 - 1) as usize;
            self.filter = tabs[ti];
            self.rebuild_filter();
            if let Some(&first) = self.filtered_units.first() {
                self.select_unit(first);
            }
            return;
        }

        // 3. Left Sidebar Unit List
        let list_y0 = TOP_H as i32 + 38;
        if mx < LEFT_W as i32 && my >= list_y0 {
            let row = ((my - list_y0) / 22) as usize;
            let idx = self.list_scroll + row;
            if let Some(&uid) = self.filtered_units.get(idx) {
                self.select_unit(uid);
            }
            return;
        }

        // 4. Bottom Angle Stepper Strip
        if mx >= sx0 && mx < sx1 && my >= sy1 + 24 && my < sy1 + 66 {
            let fac = self.atlas.unit_sheet(self.unit_id as u8).facings.max(1);
            let btn_area_w = (sx1 - sx0 - 24).max(160);
            let bw_btn = (btn_area_w / fac as i32).max(26);
            let a = ((mx - (sx0 + 12)) / bw_btn).clamp(0, fac as i32 - 1) as usize;
            self.dir = a;
            return;
        }

        // 5. Right Panel Action Buttons
        let rx0 = sx1;
        if mx >= rx0 + 12 && mx < rx0 + RIGHT_W as i32 - 12 {
            // Barrel selector box clicks
            let box_y0 = TOP_H as i32 + 92;
            if my >= box_y0 && my < box_y0 + 26 {
                self.active_barrel = 0;
                return;
            }
            if my >= box_y0 + 26 && my < box_y0 + 48 {
                self.active_barrel = 1;
                return;
            }
            let btn_y0 = TOP_H as i32 + 170;
            if my >= btn_y0 {
                let bi = ((my - btn_y0) / 32) as usize;
                match bi {
                    0 => self.save_json(),
                    1 => self.preview_fx = !self.preview_fx,
                    2 => self.auto_detect_current(),
                    3 => self.propagate_from_cardinals(),
                    4 => self.sync_b1_to_b2(self.shift_down),
                    5 => self.show_grid = !self.show_grid,
                    6 => self.fx_burst_timer = 16,
                    _ => {}
                }
            }
        }
    }
}

impl ApplicationHandler for EditorState {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let attrs = Window::default_attributes()
                .with_title("NEON ORDER — Muzzle Firing-Offset Crosshair Calibrator")
                .with_inner_size(LogicalSize::new(WIN_W as f64, WIN_H as f64));
            let win = Rc::new(event_loop.create_window(attrs).expect("create muzzle editor window"));
            let ctx = Context::new(win.clone()).expect("softbuffer context");
            let surf = Surface::new(&ctx, win.clone()).expect("softbuffer surface");
            let sz = win.inner_size();
            self.fb_w = (sz.width as usize).max(860);
            self.fb_h = (sz.height as usize).max(580);
            self.fb.resize(self.fb_w * self.fb_h, 0x0b0f17);
            self.window = Some(win);
            self.surface = Some(surf);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if self.dirty {
                    self.save_json();
                }
                event_loop.exit();
            }
            WindowEvent::Resized(sz) => {
                if sz.width > 100 && sz.height > 100 {
                    self.fb_w = sz.width as usize;
                    self.fb_h = sz.height as usize;
                    self.fb.resize(self.fb_w * self.fb_h, 0x0b0f17);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse_x = position.x.round() as i32;
                self.mouse_y = position.y.round() as i32;
                if self.dragging {
                    self.set_from_canvas_mouse(self.mouse_x, self.mouse_y);
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                if state == ElementState::Pressed {
                    self.handle_left_click(self.mouse_x, self.mouse_y);
                } else {
                    self.dragging = false;
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y as f32) * 0.05,
                };
                if self.mouse_x < LEFT_W as i32 {
                    let vis = self.list_visible_rows();
                    let max_sc = self.filtered_units.len().saturating_sub(vis);
                    if dy > 0.0 {
                        self.list_scroll = self.list_scroll.saturating_sub(3);
                    } else if dy < 0.0 {
                        self.list_scroll = (self.list_scroll + 3).min(max_sc);
                    }
                } else if dy.abs() > 0.05 {
                    self.step_angle(if dy > 0.0 { -1 } else { 1 });
                }
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.shift_down = mods.state().shift_key();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                if let PhysicalKey::Code(code) = event.physical_key {
                    let step = if self.shift_down { 4 } else { 1 };
                    match code {
                        KeyCode::Escape => {
                            if self.dirty { self.save_json(); }
                            event_loop.exit();
                        }
                        KeyCode::ArrowLeft => self.nudge_current(-step, 0),
                        KeyCode::ArrowRight => self.nudge_current(step, 0),
                        KeyCode::ArrowUp => self.nudge_current(0, -step),
                        KeyCode::ArrowDown => self.nudge_current(0, step),
                        KeyCode::KeyQ | KeyCode::Comma => self.step_angle(-1),
                        KeyCode::KeyE | KeyCode::Period => self.step_angle(1),
                        KeyCode::Tab => self.step_unit(if self.shift_down { -1 } else { 1 }),
                        KeyCode::PageUp | KeyCode::BracketLeft => self.step_unit(-1),
                        KeyCode::PageDown | KeyCode::BracketRight => self.step_unit(1),
                        KeyCode::Digit1 => self.active_barrel = 0,
                        KeyCode::Digit2 => self.active_barrel = 1,
                        KeyCode::KeyS => self.save_json(),
                        KeyCode::KeyF => self.preview_fx = !self.preview_fx,
                        KeyCode::KeyG => self.show_grid = !self.show_grid,
                        KeyCode::KeyZ => self.auto_detect_current(),
                        KeyCode::KeyP => self.propagate_from_cardinals(),
                        KeyCode::KeyC => self.sync_b1_to_b2(self.shift_down),
                        KeyCode::Space => self.fx_burst_timer = 16,
                        _ => {}
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.render();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if self.last_tick.elapsed().as_millis() >= 33 {
            self.last_tick = Instant::now();
            self.fx_tick = self.fx_tick.wrapping_add(1);
            if self.fx_burst_timer > 0 {
                self.fx_burst_timer -= 1;
            }
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }
}

/// Headless first-pass seeder: auto-detects per-angle muzzle coordinates for ALL 137 units
/// from solid 3D pixels and writes `assets/muzzle_offsets.json`!
fn run_seed_all(overwrite_existing: bool) {
    let atlas = SpriteAtlas::new();
    let existing = if overwrite_existing {
        std::collections::HashMap::new()
    } else {
        load_muzzle_offsets_table()
    };
    let mut out: BTreeMap<usize, (&'static str, Vec<[(i32, i32); 2]>)> = BTreeMap::new();
    let mut kept = 0usize;
    let mut seeded = 0usize;
    for uid in 0..NUM_UNIT_TYPES {
        let sheet = atlas.unit_sheet(uid as u8);
        if let Some(tbl) = existing.get(&uid) {
            if tbl.len() == sheet.facings {
                out.insert(uid, (UNIT_DEFS[uid].name, tbl.clone()));
                kept += 1;
                continue;
            }
        }
        let auto = sheet.compute_auto_muzzle_px(uid as u8);
        out.insert(uid, (UNIT_DEFS[uid].name, auto));
        seeded += 1;
    }
    let path = PathBuf::from("assets/muzzle_offsets.json");
    save_muzzle_offsets_file(&path, &out).expect("save assets/muzzle_offsets.json");
    println!(
        "[MUZZLE-EDITOR] Seeded {} units (kept {} existing) -> {}",
        seeded,
        kept,
        path.display()
    );
}

/// Headless QA contact sheet generator: renders thin full-canvas crosshairs across key angles
/// for visual verification before handing over to manual adjustment!
fn run_qa_sheet(out_png: &str, only_ids: &[usize]) {
    let atlas = SpriteAtlas::new();
    let saved = load_muzzle_offsets_table();
    let tile_sz = 192usize;
    let cols = 4usize; // 4 key angles per unit: SE (0), S (fac/8), SW (fac/4), NW (fac/2)
    let rows = only_ids.len().max(1);
    let bw = cols * tile_sz;
    let bh = rows * tile_sz;
    let mut fb = vec![0x101520u32; bw * bh];

    for (ri, &uid) in only_ids.iter().enumerate() {
        let sheet = atlas.unit_sheet(uid as u8);
        let fac = sheet.facings.max(1);
        let tbl = saved
            .get(&uid)
            .filter(|t| t.len() == fac)
            .cloned()
            .unwrap_or_else(|| sheet.compute_auto_muzzle_px(uid as u8));
        let dirs = [0usize, (fac / 8).max(1), fac / 4, fac / 2];
        let body_row = if sheet.turret.is_some() { 0 } else { sheet.anim_frames.saturating_sub(1) };

        for (ci, &di) in dirs.iter().enumerate() {
            let x0 = (ci * tile_sz) as i32;
            let y0 = (ri * tile_sz) as i32;
            let clip = (x0 + 1, y0 + 1, x0 + tile_sz as i32 - 1, y0 + tile_sz as i32 - 1);
            fill_rect(&mut fb, bw, bh, x0 + 1, y0 + 1, tile_sz as i32 - 2, tile_sz as i32 - 2, 0x141b28);
            draw_rect_outline(&mut fb, bw, bh, x0, y0, tile_sz as i32, tile_sz as i32, 0x263449);

            let sp = sheet.firing_sprite_for_dir(di);
            let (fw, fh, ax, ay) = sp
                .map(|s| (s.w as i32, s.h as i32, s.anchor_x, s.anchor_y))
                .unwrap_or((sheet.frame_w as i32, sheet.frame_h as i32, sheet.frame_w as i32 / 2, sheet.frame_h as i32 / 2));
            let zoom = ((tile_sz as i32 - 16) / fw.max(fh).max(1)).clamp(1, 2);
            let dst_ax = x0 + (tile_sz as i32) / 2 - (fw / 2 - ax) * zoom;
            let dst_ay = y0 + (tile_sz as i32) / 2 - (fh / 2 - ay) * zoom;

            if let Some(bsp) = sheet.body[0].get(body_row * fac + (di % fac)) {
                blit_sprite_zoomed(&mut fb, bw, bh, clip, bsp, dst_ax, dst_ay, zoom);
            }
            if let Some(ref tur) = sheet.turret {
                if let Some(tsp) = tur[0].get(di % fac) {
                    blit_sprite_zoomed(&mut fb, bw, bh, clip, tsp, dst_ax, dst_ay, zoom);
                }
            }
            let pair = tbl[di % fac];
            let b1x = dst_ax + pair[0].0 * zoom + zoom / 2;
            let b1y = dst_ay + pair[0].1 * zoom + zoom / 2;
            if pair[1] != pair[0] {
                let b2x = dst_ax + pair[1].0 * zoom + zoom / 2;
                let b2y = dst_ay + pair[1].1 * zoom + zoom / 2;
                draw_full_crosshair(&mut fb, bw, bh, clip, b2x, b2y, 0x22d3ee, 185, false);
            }
            draw_full_crosshair(&mut fb, bw, bh, clip, b1x, b1y, 0xff4444, 215, true);

            let lbl = format!("#{:03} {} ({})", uid, UNIT_DEFS[uid].code, dir_label(di, fac));
            draw_text_shadow(&mut fb, bw, bh, x0 + 6, y0 + 6, &lbl, 0xfde047, 1);
            let coord = format!("B1:({:+},{:+})", pair[0].0, pair[0].1);
            draw_text_shadow(&mut fb, bw, bh, x0 + 6, y0 + tile_sz as i32 - 14, &coord, 0x94a3b8, 1);
        }
    }

    // `write_argb_png` expects opaque 0xFFRRGGBB pixels
    for p in &mut fb {
        *p |= 0xff00_0000;
    }
    write_argb_png(out_png, bw, bh, &fb).expect("write QA PNG");
    println!("[MUZZLE-EDITOR] Wrote QA crosshair sheet ({bw}x{bh}) -> {out_png}");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--seed-all") {
        let force = args.iter().any(|a| a == "--force");
        run_seed_all(force);
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--qa-sheet") {
        let out = args.get(pos + 1).map(|s| s.as_str()).unwrap_or("/tmp/muzzle_qa.png");
        let ids: Vec<usize> = if let Some(op) = args.iter().position(|a| a == "--only") {
            args.get(op + 1)
                .map(|s| s.split(',').filter_map(|t| t.trim().parse::<usize>().ok()).collect())
                .unwrap_or_else(|| vec![13, 19, 24, 36, 38, 50, 67, 96, 97, 116, 131])
        } else {
            vec![13, 19, 24, 36, 38, 50, 67, 96, 97, 116, 131]
        };
        run_qa_sheet(out, &ids);
        return;
    }

    let start_unit = args
        .iter()
        .position(|a| a == "--unit")
        .and_then(|p| args.get(p + 1))
        .and_then(|s| s.parse::<usize>().ok());

    let event_loop = EventLoop::new().expect("create event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = EditorState::new(start_unit);
    event_loop.run_app(&mut app).expect("run muzzle editor");
}
