// ============================================================================
// NEON ORDER (Rust) — High-Resolution Full-Rotation Isometric Sprite Atlas &
// Lived-In 2:1 Isometric World Terrain / Architecture Generator
//
// Parallel-bakes all 11 unit archetypes across both factions (AEGIS / IRON)
// at 2x native high resolution with authentic human-to-building scaling:
//   - Heavy/Vehicle units: 32 full rotations (11.25 deg) + separate 32-way
//     independent turrets + multi-frame walk/hover/rotor cycles (68..116 px)
//   - Infantry squads    : 8 full rotations (45 deg) x 6 animation frames
//     (46..50 px baked, rendered at 0.34-0.35x scale so foot troops stay
//      authentically human-sized next to 20-52px buildings & 58px mechs!)
// Renders 13 lived-in 2:1 isometric terrain biomes (including futuristic
// hydroponic farms, industrial foundries & civic plazas) and 8 distinct
// architectural building styles x 3 heights x 3 damage stages.
// ============================================================================

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use crate::engine::types::*;
use crate::render::font::draw_text;
use crate::render::iso_baker::{bake_iso_frame, frame_to_argb, BakedFrame, ModelKind, OPAQUE_FLAG, SHADOW_FLAG};
use crate::render::landscape::{build_organic_tree_prop, build_unified_building_prop};
use crate::render::png_io::write_argb_png;

pub struct Sprite {
    pub w: usize,
    pub h: usize,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub pixels: Vec<u32>,
    /// Per-row `(x_start, x_end)` exclusive bounds of non-zero pixels (`p != 0`), or `(0, 0)` if empty.
    pub row_bounds: Vec<(u16, u16)>,
    /// True if any pixel has partial alpha (`1..=254`), false if pure binary alpha (`0` or `255`).
    pub has_partial_alpha: bool,
}

impl Sprite {
    pub fn new(w: usize, h: usize, anchor_x: i32, anchor_y: i32, pixels: Vec<u32>) -> Self {
        let mut s = Self {
            w,
            h,
            anchor_x,
            anchor_y,
            pixels,
            row_bounds: Vec::new(),
            has_partial_alpha: false,
        };
        s.compute_row_bounds();
        s
    }

    pub fn compute_row_bounds(&mut self) {
        let w = self.w;
        let h = self.h;
        self.row_bounds.clear();
        self.row_bounds.reserve(h);
        let mut partial = false;
        for y in 0..h {
            let row = &self.pixels[y * w..(y + 1) * w];
            if let Some(x0) = row.iter().position(|&p| p != 0) {
                let x1 = x0 + 1 + row[x0..].iter().rposition(|&p| p != 0).unwrap_or(0);
                self.row_bounds.push((x0 as u16, x1 as u16));
                if !partial {
                    for &p in &row[x0..x1] {
                        let a = p >> 24;
                        if a != 0 && a != 255 {
                            partial = true;
                            break;
                        }
                    }
                }
            } else {
                self.row_bounds.push((0, 0));
            }
        }
        self.has_partial_alpha = partial;
    }
}

impl From<BakedFrame> for Sprite {
    fn from(f: BakedFrame) -> Self {
        Self::new(f.w, f.h, f.anchor_x, f.anchor_y, f.pixels)
    }
}

pub struct UnitSheet {
    pub code: &'static str,
    pub name: &'static str,
    pub facings: usize,       // 32 for vehicles/mechs/drones, 8 for infantry
    pub anim_frames: usize,   // 4 walker stride, 2 hover/rotor/beacon, 6 infantry
    pub frame_w: usize,
    pub frame_h: usize,
    /// Display scale at camera zoom=1.0 (baked at 2x+ hi-res so close-up zooms stay razor-sharp!)
    pub render_scale: f32,
    /// `[team][anim * facings + facing]`
    pub body: [Vec<Sprite>; 2],
    /// Optional independent 32-facing turret sheet `[team][facing]` (MCH & IFV)
    pub turret: Option<[Vec<Sprite>; 2]>,
}

pub struct IsoProp {
    pub w: usize,
    pub h: usize,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub pixels: Vec<u32>,
    /// Per-row `(x_start, x_end)` exclusive bounds of non-zero pixels (`p != 0`), or `(0, 0)` if empty.
    pub row_bounds: Vec<(u16, u16)>,
}

impl IsoProp {
    pub fn new(w: usize, h: usize, anchor_x: i32, anchor_y: i32, pixels: Vec<u32>) -> Self {
        let mut p = Self {
            w,
            h,
            anchor_x,
            anchor_y,
            pixels,
            row_bounds: Vec::new(),
        };
        p.compute_row_bounds();
        p
    }

    pub fn compute_row_bounds(&mut self) {
        let w = self.w;
        let h = self.h;
        self.row_bounds.clear();
        self.row_bounds.reserve(h);
        for y in 0..h {
            let row = &self.pixels[y * w..(y + 1) * w];
            if let Some(x0) = row.iter().position(|&px| px != 0) {
                let x1 = x0 + 1 + row[x0..].iter().rposition(|&px| px != 0).unwrap_or(0);
                self.row_bounds.push((x0 as u16, x1 as u16));
            } else {
                self.row_bounds.push((0, 0));
            }
        }
    }
}

pub struct SpriteAtlas {
    pub units: Vec<UnitSheet>,
    /// Unified cohesive multi-tile brutalist Blade Runner buildings cached by
    /// `(variant, stories, dmg_stage, bw_tiles, bh_tiles)` — zero internal voxel seams!
    pub prop_bldg_cache: HashMap<(u8, u8, u8, u8, u8), IsoProp>,
    pub prop_wall: IsoProp,
    /// 8 varied 2x HI-RES illustrated alpine pines, spruces & broadleaf woodland trees!
    pub prop_trees: [IsoProp; 8],
    /// Pre-baked 64x64 3D-lit volumetric billowing pixel-art smoke puffs (alpha<<24 | rgb)!
    pub smoke_puffs: [Sprite; 6],
    /// Oily charcoal smoke puffs with bottom ember bounce for fires & burning ruins!
    pub dark_smoke_puffs: [Sprite; 4],
    /// 8 seamless looping 48x64 pixel-art animated multi-tongue fire frames (alpha<<24 | rgb)!
    pub fire_frames: [Sprite; 8],
    /// 12-frame 96x96 Metal-Slug / Brigador volumetric plasma & soot explosion sequence!
    pub explosion_frames: [Sprite; 12],
    /// 12-frame 112x112 diffused subsurface-scattering blast sequence for detonations INSIDE smoke!
    pub in_smoke_blast_frames: [Sprite; 12],
    /// Pre-baked 2x hi-res charred & blast-breached destroyed vehicle hulks [IFV, MCH, SUP, APC][team][facing]!
    pub wreck_bodies: [[Vec<Sprite>; 2]; 4],
    pub wreck_turrets: [Option<[Vec<Sprite>; 2]>; 4],
}

#[derive(Clone, Copy)]
struct UnitBakeSpec {
    code: &'static str,
    name: &'static str,
    body_kind: ModelKind,
    turret_kind: Option<ModelKind>,
    facings: usize,
    anim_frames: usize,
    w: usize,
    h: usize,
    world_span: f32,
    anchor_y_frac: f32,
    render_scale: f32,
    cast_shadow: bool,
}

const BAKE_SPECS: [UnitBakeSpec; 11] = [
    // 0: Breacher Trooper (5-man squad — heroic 58px native w/ riot shield, ~18.0px @ zoom 1.0!)
    UnitBakeSpec {
        code: "BRC", name: "BREACHER SQUAD",
        body_kind: ModelKind::InfBreacher, turret_kind: None,
        facings: 8, anim_frames: 6, w: 58, h: 58, world_span: 1.98, anchor_y_frac: 0.78, render_scale: 0.31, cast_shadow: true,
    },
    // 1: Valkyrie Jet-Jumper (3-man squad — 62px native w/ trenchcoat + twin thrusters, ~18.6px @ zoom 1.0!)
    UnitBakeSpec {
        code: "JMP", name: "VALKYRIE JUMPERS",
        body_kind: ModelKind::InfJetpack, turret_kind: None,
        facings: 8, anim_frames: 6, w: 62, h: 62, world_span: 2.18, anchor_y_frac: 0.77, render_scale: 0.30, cast_shadow: true,
    },
    // 2: Wraith Phase-Cell (2-man squad — 58px native w/ Blade Runner duster + phase spine, ~18.0px @ zoom 1.0!)
    UnitBakeSpec {
        code: "PHS", name: "WRAITH PHASE-CELL",
        body_kind: ModelKind::InfPhase, turret_kind: None,
        facings: 8, anim_frames: 6, w: 58, h: 58, world_span: 1.98, anchor_y_frac: 0.78, render_scale: 0.31, cast_shadow: true,
    },
    // 3: Ghost Spotter (2-man sniper squad — 62px native w/ extra-long rail-sniper, ~18.6px @ zoom 1.0!)
    UnitBakeSpec {
        code: "SNP", name: "GHOST SPOTTERS",
        body_kind: ModelKind::InfSniper, turret_kind: None,
        facings: 8, anim_frames: 6, w: 62, h: 62, world_span: 2.28, anchor_y_frac: 0.78, render_scale: 0.30, cast_shadow: true,
    },
    // 4: Kestrel Recon Spinner Drone (32-way twin-duct VTOL gunship — 84px native, ~33.6px @ zoom 1.0!)
    UnitBakeSpec {
        code: "UAV", name: "KESTREL DRONE",
        body_kind: ModelKind::ReconDrone, turret_kind: None,
        facings: 32, anim_frames: 2, w: 84, h: 84, world_span: 2.20, anchor_y_frac: 0.62, render_scale: 0.40, cast_shadow: false,
    },
    // 5: Static EW Team (2-man jammer/flak — 62px native w/ angled radar dish tower, ~18.6px @ zoom 1.0!)
    UnitBakeSpec {
        code: "ECM", name: "STATIC EW TEAM",
        body_kind: ModelKind::InfJammer, turret_kind: None,
        facings: 8, anim_frames: 6, w: 62, h: 62, world_span: 2.24, anchor_y_frac: 0.80, render_scale: 0.30, cast_shadow: true,
    },
    // 6: Razorback 6x6 Cyber-IFV (32-way hull + 32-way turret — 112px native, ~49.3px @ zoom 1.0!)
    UnitBakeSpec {
        code: "IFV", name: "RAZORBACK IFV",
        body_kind: ModelKind::IfvHull, turret_kind: Some(ModelKind::IfvTurret),
        facings: 32, anim_frames: 2, w: 112, h: 112, world_span: 2.75, anchor_y_frac: 0.66, render_scale: 0.44, cast_shadow: true,
    },
    // 7: Vanguard Strider Mech Walker (32-way x 4 stride legs + 32-way torso — 132px native, ~60.7px @ zoom 1.0!)
    UnitBakeSpec {
        code: "MCH", name: "VANGUARD STRIDER",
        body_kind: ModelKind::WalkerLegs, turret_kind: Some(ModelKind::WalkerTorso),
        facings: 32, anim_frames: 4, w: 132, h: 132, world_span: 3.30, anchor_y_frac: 0.78, render_scale: 0.46, cast_shadow: true,
    },
    // 8: Command Link CV (3-man officer squad — 62px native w/ golden holo-halo, ~18.6px @ zoom 1.0!)
    UnitBakeSpec {
        code: "CMD", name: "COMMAND LINK CV",
        body_kind: ModelKind::InfCommand, turret_kind: None,
        facings: 8, anim_frames: 6, w: 62, h: 62, world_span: 2.26, anchor_y_frac: 0.80, render_scale: 0.30, cast_shadow: true,
    },
    // 9: Mule 6x6 Supply Rig (32-way armored truck — 108px native, ~47.5px @ zoom 1.0!)
    UnitBakeSpec {
        code: "SUP", name: "MULE SUPPLY RIG",
        body_kind: ModelKind::SupplyRig, turret_kind: None,
        facings: 32, anim_frames: 2, w: 108, h: 108, world_span: 2.72, anchor_y_frac: 0.68, render_scale: 0.44, cast_shadow: true,
    },
    // 10: Stryker 8x8 Armored Personnel Carrier (32-way 8x8 troop carrier w/ rear hazard ramp & RWS MG — 112px native!)
    UnitBakeSpec {
        code: "APC", name: "STRYKER APC",
        body_kind: ModelKind::Apc, turret_kind: None,
        facings: 32, anim_frames: 2, w: 112, h: 112, world_span: 2.86, anchor_y_frac: 0.67, render_scale: 0.45, cast_shadow: true,
    },
];

/// Parallel-bake ALL 11 unit archetypes across a single flat worker pool sized to CPU cores
/// (eliminates nested `thread::scope` OS thread oversubscription on cold launches!).
fn bake_all_unit_sheets(scale_hi: usize) -> Vec<UnitSheet> {
    #[derive(Clone, Copy)]
    enum BakeJob {
        Body { ui: usize, team: usize, anim: usize },
        Turret { ui: usize, team: usize },
    }

    let mut jobs = Vec::with_capacity(96);
    for (ui, spec) in BAKE_SPECS.iter().enumerate() {
        for team in 0..2usize {
            for anim in 0..spec.anim_frames {
                jobs.push(BakeJob::Body { ui, team, anim });
            }
            if spec.turret_kind.is_some() {
                jobs.push(BakeJob::Turret { ui, team });
            }
        }
    }

    let job_q = Mutex::new(jobs.into_iter());
    let n_threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);

    // Collect results keyed by job
    let results: Vec<(BakeJob, Vec<Sprite>)> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(n_threads);
        for _ in 0..n_threads {
            let q = &job_q;
            handles.push(scope.spawn(move || {
                let mut local = Vec::new();
                loop {
                    let job = { q.lock().unwrap().next() };
                    let Some(job) = job else { break; };
                    match job {
                        BakeJob::Body { ui, team, anim } => {
                            let spec = BAKE_SPECS[ui];
                            let fw = spec.w * scale_hi;
                            let fh = spec.h * scale_hi;
                            let mut v = Vec::with_capacity(spec.facings);
                            for f in 0..spec.facings {
                                let yaw = (f as f32) * TAU / (spec.facings as f32);
                                v.push(bake_iso_frame(
                                    spec.body_kind, team as u8, yaw, anim as u8,
                                    fw, fh, spec.world_span, spec.anchor_y_frac, spec.cast_shadow,
                                ).into());
                            }
                            local.push((job, v));
                        }
                        BakeJob::Turret { ui, team } => {
                            let spec = BAKE_SPECS[ui];
                            let tk = spec.turret_kind.unwrap();
                            let fw = spec.w * scale_hi;
                            let fh = spec.h * scale_hi;
                            let mut tv = Vec::with_capacity(spec.facings);
                            for f in 0..spec.facings {
                                let yaw = (f as f32) * TAU / (spec.facings as f32);
                                tv.push(bake_iso_frame(
                                    tk, team as u8, yaw, 0,
                                    fw, fh, spec.world_span, spec.anchor_y_frac, false,
                                ).into());
                            }
                            local.push((job, tv));
                        }
                    }
                }
                local
            }));
        }
        handles.into_iter().flat_map(|h| h.join().expect("unit bake worker")).collect()
    });

    let mut body_slots: Vec<[Vec<Option<Vec<Sprite>>>; 2]> = BAKE_SPECS
        .iter()
        .map(|s| {
            [
                (0..s.anim_frames).map(|_| None).collect(),
                (0..s.anim_frames).map(|_| None).collect(),
            ]
        })
        .collect();
    let mut tur_slots: Vec<[Option<Vec<Sprite>>; 2]> = BAKE_SPECS.iter().map(|_| [None, None]).collect();

    for (job, sprites) in results {
        match job {
            BakeJob::Body { ui, team, anim } => body_slots[ui][team][anim] = Some(sprites),
            BakeJob::Turret { ui, team } => tur_slots[ui][team] = Some(sprites),
        }
    }

    BAKE_SPECS
        .iter()
        .enumerate()
        .zip(body_slots)
        .zip(tur_slots)
        .map(|((( _ui, spec), [mut b0s, mut b1s]), [t0, t1])| {
            let fw = spec.w * scale_hi;
            let fh = spec.h * scale_hi;
            let rscale = spec.render_scale / (scale_hi as f32);
            let mut b0 = Vec::with_capacity(spec.facings * spec.anim_frames);
            let mut b1 = Vec::with_capacity(spec.facings * spec.anim_frames);
            for slot in b0s.drain(..) { b0.extend(slot.expect("missing b0 anim")); }
            for slot in b1s.drain(..) { b1.extend(slot.expect("missing b1 anim")); }
            UnitSheet {
                code: spec.code,
                name: spec.name,
                facings: spec.facings,
                anim_frames: spec.anim_frames,
                frame_w: fw,
                frame_h: fh,
                render_scale: rscale,
                body: [b0, b1],
                turret: match (t0, t1) {
                    (Some(a), Some(b)) => Some([a, b]),
                    _ => None,
                },
            }
        })
        .collect()
}

const ATLAS_CACHE_MAGIC_V6: &[u8; 8] = b"NOA6_APC";
const ATLAS_CACHE_MAGIC_V7: &[u8; 8] = b"NOA7_PAR";

fn atlas_cache_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("neon-order"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return Some(PathBuf::from(home).join(".cache").join("neon-order"));
        }
    }
    None
}

fn atlas_cache_path_v6() -> Option<PathBuf> {
    Some(atlas_cache_dir()?.join("atlas_hires_v6_apc.zlib"))
}

fn atlas_cache_path_v7() -> Option<PathBuf> {
    Some(atlas_cache_dir()?.join("atlas_hires_v7_par.zlib"))
}

fn read_u16_le(cur: &mut &[u8]) -> Option<u16> {
    if cur.len() < 2 { return None; }
    let v = u16::from_le_bytes([cur[0], cur[1]]);
    *cur = &cur[2..];
    Some(v)
}

fn read_u32_le(cur: &mut &[u8]) -> Option<u32> {
    if cur.len() < 4 { return None; }
    let v = u32::from_le_bytes([cur[0], cur[1], cur[2], cur[3]]);
    *cur = &cur[4..];
    Some(v)
}

fn read_i32_le(cur: &mut &[u8]) -> Option<i32> {
    read_u32_le(cur).map(|u| u as i32)
}

fn read_sprite(cur: &mut &[u8]) -> Option<Sprite> {
    let w = read_u32_le(cur)? as usize;
    let h = read_u32_le(cur)? as usize;
    let anchor_x = read_i32_le(cur)?;
    let anchor_y = read_i32_le(cur)?;
    let n = w.checked_mul(h)?;
    let byte_len = n.checked_mul(4)?;
    if cur.len() < byte_len { return None; }
    let bytes = &cur[..byte_len];
    *cur = &cur[byte_len..];
    let mut pixels = vec![0u32; n];
    for (dst, chunk) in pixels.iter_mut().zip(bytes.chunks_exact(4)) {
        *dst = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    Some(Sprite::new(w, h, anchor_x, anchor_y, pixels))
}

fn write_sprite(out: &mut Vec<u8>, sp: &Sprite) {
    out.extend_from_slice(&(sp.w as u32).to_le_bytes());
    out.extend_from_slice(&(sp.h as u32).to_le_bytes());
    out.extend_from_slice(&sp.anchor_x.to_le_bytes());
    out.extend_from_slice(&sp.anchor_y.to_le_bytes());
    for &p in &sp.pixels {
        out.extend_from_slice(&p.to_le_bytes());
    }
}

fn parse_unit_sheet_slice(spec: &UnitBakeSpec, mut cur: &[u8]) -> Option<UnitSheet> {
    let fw = read_u32_le(&mut cur)? as usize;
    let fh = read_u32_le(&mut cur)? as usize;
    let has_tur = read_u32_le(&mut cur)? != 0;
    if fw != spec.w || fh != spec.h || has_tur != spec.turret_kind.is_some() { return None; }
    let n_body = spec.facings * spec.anim_frames;
    let mut b0 = Vec::with_capacity(n_body);
    let mut b1 = Vec::with_capacity(n_body);
    for _ in 0..n_body { b0.push(read_sprite(&mut cur)?); }
    for _ in 0..n_body { b1.push(read_sprite(&mut cur)?); }
    let turret = if has_tur {
        let mut t0 = Vec::with_capacity(spec.facings);
        let mut t1 = Vec::with_capacity(spec.facings);
        for _ in 0..spec.facings { t0.push(read_sprite(&mut cur)?); }
        for _ in 0..spec.facings { t1.push(read_sprite(&mut cur)?); }
        Some([t0, t1])
    } else {
        None
    };
    Some(UnitSheet {
        code: spec.code,
        name: spec.name,
        facings: spec.facings,
        anim_frames: spec.anim_frames,
        frame_w: fw,
        frame_h: fh,
        render_scale: spec.render_scale,
        body: [b0, b1],
        turret,
    })
}

/// Multi-core parallel block-compressed disk cache loader (`NOA7_PAR`):
/// Decompresses all ~100 independent `(unit, team, anim/turret)` zlib blocks + builds `row_bounds`
/// simultaneously across all CPU cores (~5x faster than monolithic single-threaded inflate!).
fn load_cached_units_v7() -> Option<Vec<UnitSheet>> {
    let path = atlas_cache_path_v7()?;
    let data = fs::read(&path).ok()?;
    if data.len() < 16 || &data[0..8] != ATLAS_CACHE_MAGIC_V7 { return None; }
    let mut cur = &data[8..];
    let unit_cnt = read_u32_le(&mut cur)? as usize;
    if unit_cnt != BAKE_SPECS.len() { return None; }
    let block_cnt = read_u32_le(&mut cur)? as usize;

    let expected_blocks: usize = BAKE_SPECS
        .iter()
        .map(|s| 2 * s.anim_frames + if s.turret_kind.is_some() { 2 } else { 0 })
        .sum();
    if block_cnt != expected_blocks { return None; }

    #[derive(Clone, Copy)]
    struct BlockDesc {
        ui: usize,
        team: usize,
        tag: u8, // 0..127 = body anim, 0x80 = turret
        raw_len: usize,
        comp_off: usize,
        comp_len: usize,
    }

    let mut descs = Vec::with_capacity(block_cnt);
    let mut payload_off = 16 + block_cnt * 12;
    if payload_off > data.len() { return None; }
    for _ in 0..block_cnt {
        let ui = read_u16_le(&mut cur)? as usize;
        if cur.len() < 2 { return None; }
        let team = cur[0] as usize;
        let tag = cur[1];
        cur = &cur[2..];
        let raw_len = read_u32_le(&mut cur)? as usize;
        let comp_len = read_u32_le(&mut cur)? as usize;
        if ui >= BAKE_SPECS.len() || team >= 2 || payload_off + comp_len > data.len() {
            return None;
        }
        descs.push(BlockDesc { ui, team, tag, raw_len, comp_off: payload_off, comp_len });
        payload_off += comp_len;
    }

    // Sort largest blocks first so 132x132 Mech blocks start immediately across all cores!
    descs.sort_unstable_by(|a, b| b.raw_len.cmp(&a.raw_len));

    let data_ref = &data;
    let q = Mutex::new(descs.into_iter());
    let n_threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);

    let decoded: Vec<Option<(BlockDesc, Vec<Sprite>)>> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(n_threads);
        for _ in 0..n_threads {
            let q_ref = &q;
            handles.push(scope.spawn(move || {
                let mut local = Vec::new();
                let mut raw_buf = Vec::with_capacity(2 * 1024 * 1024);
                loop {
                    let job = { q_ref.lock().unwrap().next() };
                    let Some(bd) = job else { break; };
                    raw_buf.clear();
                    if raw_buf.capacity() < bd.raw_len {
                        raw_buf.reserve(bd.raw_len - raw_buf.capacity());
                    }
                    let slice = &data_ref[bd.comp_off..(bd.comp_off + bd.comp_len)];
                    if ZlibDecoder::new(slice).read_to_end(&mut raw_buf).is_err() {
                        local.push(None);
                        continue;
                    }
                    let spec = &BAKE_SPECS[bd.ui];
                    let mut c = &raw_buf[..];
                    let mut sprites = Vec::with_capacity(spec.facings);
                    let mut ok = true;
                    for _ in 0..spec.facings {
                        if let Some(sp) = read_sprite(&mut c) {
                            if sp.w != spec.w || sp.h != spec.h {
                                ok = false;
                                break;
                            }
                            sprites.push(sp);
                        } else {
                            ok = false;
                            break;
                        }
                    }
                    local.push(if ok { Some((bd, sprites)) } else { None });
                }
                local
            }));
        }
        handles.into_iter().flat_map(|h| h.join().ok().unwrap_or_default()).collect()
    });

    let mut body_slots: Vec<[Vec<Option<Vec<Sprite>>>; 2]> = BAKE_SPECS
        .iter()
        .map(|s| [
            (0..s.anim_frames).map(|_| None).collect(),
            (0..s.anim_frames).map(|_| None).collect(),
        ])
        .collect();
    let mut tur_slots: Vec<[Option<Vec<Sprite>>; 2]> = BAKE_SPECS.iter().map(|_| [None, None]).collect();

    for entry in decoded {
        let (bd, sprites) = entry?;
        if bd.tag == 0x80 {
            tur_slots[bd.ui][bd.team] = Some(sprites);
        } else {
            let anim = bd.tag as usize;
            if anim >= BAKE_SPECS[bd.ui].anim_frames { return None; }
            body_slots[bd.ui][bd.team][anim] = Some(sprites);
        }
    }

    let mut units = Vec::with_capacity(BAKE_SPECS.len());
    for ((spec, [mut b0s, mut b1s]), [t0, t1]) in BAKE_SPECS.iter().zip(body_slots).zip(tur_slots) {
        let mut b0 = Vec::with_capacity(spec.facings * spec.anim_frames);
        let mut b1 = Vec::with_capacity(spec.facings * spec.anim_frames);
        for slot in b0s.drain(..) { b0.extend(slot?); }
        for slot in b1s.drain(..) { b1.extend(slot?); }
        let turret = if spec.turret_kind.is_some() {
            Some([t0?, t1?])
        } else {
            None
        };
        units.push(UnitSheet {
            code: spec.code,
            name: spec.name,
            facings: spec.facings,
            anim_frames: spec.anim_frames,
            frame_w: spec.w,
            frame_h: spec.h,
            render_scale: spec.render_scale,
            body: [b0, b1],
            turret,
        });
    }
    Some(units)
}

/// Legacy single-stream `NOA6_APC` fallback loader (auto-migrates cleanly to parallel `NOA7_PAR`!).
fn load_cached_units_v6() -> Option<Vec<UnitSheet>> {
    let path = atlas_cache_path_v6()?;
    let compressed = fs::read(&path).ok()?;
    let mut raw = Vec::with_capacity((compressed.len() * 10).max(40 * 1024 * 1024));
    ZlibDecoder::new(&compressed[..]).read_to_end(&mut raw).ok()?;
    if raw.len() < 12 || &raw[0..8] != ATLAS_CACHE_MAGIC_V6 { return None; }
    let mut cur = &raw[8..];
    let count = read_u32_le(&mut cur)? as usize;
    if count != BAKE_SPECS.len() { return None; }

    let mut sheet_slices: Vec<&[u8]> = Vec::with_capacity(count);
    let mut off = 12usize;
    for spec in &BAKE_SPECS {
        let n_sprites = 2 * spec.facings * spec.anim_frames + if spec.turret_kind.is_some() { 2 * spec.facings } else { 0 };
        let sprite_bytes = 16 + spec.w * spec.h * 4;
        let sheet_len = 12 + n_sprites * sprite_bytes;
        if off + sheet_len > raw.len() { return None; }
        sheet_slices.push(&raw[off..(off + sheet_len)]);
        off += sheet_len;
    }

    let parsed: Vec<Option<UnitSheet>> = std::thread::scope(|scope| {
        let handles: Vec<_> = BAKE_SPECS
            .iter()
            .zip(sheet_slices)
            .map(|(spec, slice)| scope.spawn(move || parse_unit_sheet_slice(spec, slice)))
            .collect();
        handles.into_iter().map(|h| h.join().ok().flatten()).collect()
    });

    let mut units = Vec::with_capacity(count);
    for opt in parsed {
        units.push(opt?);
    }
    Some(units)
}

/// Save parallel block-compressed `NOA7_PAR` cache across all CPU cores!
fn save_cached_units_v7(units: &[UnitSheet]) {
    let Some(path) = atlas_cache_path_v7() else { return; };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    #[derive(Clone, Copy)]
    struct SaveJob {
        idx: usize,
        ui: usize,
        team: usize,
        tag: u8,
    }
    let mut jobs = Vec::with_capacity(110);
    for (ui, sheet) in units.iter().enumerate() {
        for team in 0..2usize {
            for anim in 0..sheet.anim_frames {
                jobs.push(SaveJob { idx: jobs.len(), ui, team, tag: anim as u8 });
            }
            if sheet.turret.is_some() {
                jobs.push(SaveJob { idx: jobs.len(), ui, team, tag: 0x80 });
            }
        }
    }
    let block_cnt = jobs.len();
    let q = Mutex::new(jobs.into_iter());
    let n_threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);

    let compressed_blocks: Vec<(SaveJob, u32, Vec<u8>)> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(n_threads);
        for _ in 0..n_threads {
            let q_ref = &q;
            handles.push(scope.spawn(move || {
                let mut local = Vec::new();
                let mut raw = Vec::with_capacity(2 * 1024 * 1024);
                loop {
                    let job = { q_ref.lock().unwrap().next() };
                    let Some(j) = job else { break; };
                    raw.clear();
                    let sheet = &units[j.ui];
                    if j.tag == 0x80 {
                        let t = sheet.turret.as_ref().unwrap();
                        for sp in &t[j.team] { write_sprite(&mut raw, sp); }
                    } else {
                        let start = (j.tag as usize) * sheet.facings;
                        let end = start + sheet.facings;
                        for sp in &sheet.body[j.team][start..end] { write_sprite(&mut raw, sp); }
                    }
                    let raw_len = raw.len() as u32;
                    let mut enc = ZlibEncoder::new(Vec::with_capacity(raw.len() / 6), Compression::fast());
                    if enc.write_all(&raw).is_ok() {
                        if let Ok(comp) = enc.finish() {
                            local.push((j, raw_len, comp));
                        }
                    }
                }
                local
            }));
        }
        handles.into_iter().flat_map(|h| h.join().ok().unwrap_or_default()).collect()
    });

    if compressed_blocks.len() != block_cnt { return; }
    let mut ordered: Vec<Option<(SaveJob, u32, Vec<u8>)>> = (0..block_cnt).map(|_| None).collect();
    let mut total_payload = 0usize;
    for item in compressed_blocks {
        total_payload += item.2.len();
        let slot_idx = item.0.idx;
        ordered[slot_idx] = Some(item);
    }

    let mut out = Vec::with_capacity(16 + block_cnt * 12 + total_payload);
    out.extend_from_slice(ATLAS_CACHE_MAGIC_V7);
    out.extend_from_slice(&(units.len() as u32).to_le_bytes());
    out.extend_from_slice(&(block_cnt as u32).to_le_bytes());
    for slot in &ordered {
        let (j, raw_len, comp) = slot.as_ref().unwrap();
        out.extend_from_slice(&(j.ui as u16).to_le_bytes());
        out.push(j.team as u8);
        out.push(j.tag);
        out.extend_from_slice(&raw_len.to_le_bytes());
        out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
    }
    for slot in ordered {
        let (_, _, comp) = slot.unwrap();
        out.extend_from_slice(&comp);
    }

    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    if fs::write(&tmp, &out).is_ok() {
        let _ = fs::rename(&tmp, &path);
    }
}

fn load_or_bake_units(scale_hi: usize) -> Vec<UnitSheet> {
    if scale_hi == 1 {
        if let Some(cached) = load_cached_units_v7() {
            return cached;
        }
        if let Some(legacy) = load_cached_units_v6() {
            save_cached_units_v7(&legacy);
            return legacy;
        }
        let baked = bake_all_unit_sheets(1);
        save_cached_units_v7(&baked);
        baked
    } else {
        bake_all_unit_sheets(scale_hi)
    }
}

impl SpriteAtlas {
    /// Load cached 2x hi-res sprite atlas (~30 ms parallel!) or parallel-bake & cache on first launch!
    pub fn new() -> Self {
        Self::new_with_scale(1)
    }

    pub fn new_with_scale(scale_hi: usize) -> Self {
        let n_threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);

        // 1. Parallel-decompress `NOA7_PAR` (or cold-bake) across ALL CPU cores!
        let units = load_or_bake_units(scale_hi);

        // 2. Parallel-bake ALL FX, smoke puffs, trees, wall AND 384 vehicle wrecks in ONE unified work-stealing pool!
        let wreck_types = [UTYPE_IFV, UTYPE_WALKER, UTYPE_SUPPLY, UTYPE_APC];

        #[derive(Clone, Copy)]
        enum AssetJob {
            Fire(usize),
            Explosion(usize),
            InSmoke(usize),
            SmokePuff(usize),
            DarkSmokePuff(usize),
            Tree(usize),
            Wall,
            WreckBody { wi: usize, team: usize },
            WreckTurret { wi: usize, team: usize },
        }
        enum AssetOut {
            Fire(usize, Sprite),
            Explosion(usize, Sprite),
            InSmoke(usize, Sprite),
            SmokePuff(usize, Sprite),
            DarkSmokePuff(usize, Sprite),
            Tree(usize, IsoProp),
            Wall(IsoProp),
            WreckBody { wi: usize, team: usize, sprites: Vec<Sprite> },
            WreckTurret { wi: usize, team: usize, sprites: Vec<Sprite> },
        }

        let mut jobs = Vec::with_capacity(64);
        // Heaviest tasks first for minimal tail latency!
        for wi in 0..4usize {
            let ut = wreck_types[wi] as usize;
            for team in 0..2usize {
                jobs.push(AssetJob::WreckBody { wi, team });
                if units[ut].turret.is_some() {
                    jobs.push(AssetJob::WreckTurret { wi, team });
                }
            }
        }
        for i in 0..12 { jobs.push(AssetJob::InSmoke(i)); }
        for i in 0..12 { jobs.push(AssetJob::Explosion(i)); }
        for i in 0..8 { jobs.push(AssetJob::Tree(i)); }
        for i in 0..6 { jobs.push(AssetJob::SmokePuff(i)); }
        for i in 0..4 { jobs.push(AssetJob::DarkSmokePuff(i)); }
        for i in 0..8 { jobs.push(AssetJob::Fire(i)); }
        jobs.push(AssetJob::Wall);

        let q = Mutex::new(jobs.into_iter());
        let units_ref = &units;
        let results: Vec<AssetOut> = std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(n_threads);
            for _ in 0..n_threads {
                let q_ref = &q;
                handles.push(s.spawn(move || {
                    let mut out = Vec::new();
                    loop {
                        let job = { q_ref.lock().unwrap().next() };
                        let Some(job) = job else { break; };
                        let item = match job {
                            AssetJob::Fire(f) => AssetOut::Fire(f, build_pixel_fire_frame(f)),
                            AssetJob::Explosion(f) => AssetOut::Explosion(f, build_pixel_explosion_frame(f)),
                            AssetJob::InSmoke(f) => AssetOut::InSmoke(f, build_in_smoke_explosion_frame(f)),
                            AssetJob::SmokePuff(v) => AssetOut::SmokePuff(v, build_volumetric_smoke_puff(v as u32, false)),
                            AssetJob::DarkSmokePuff(v) => AssetOut::DarkSmokePuff(v, build_volumetric_smoke_puff(v as u32 + 10, true)),
                            AssetJob::Tree(v) => AssetOut::Tree(v, build_organic_tree_prop(v)),
                            AssetJob::Wall => AssetOut::Wall(build_blast_wall_prop()),
                            AssetJob::WreckBody { wi, team } => {
                                let ut = wreck_types[wi] as usize;
                                let sheet = &units_ref[ut];
                                let slump_y = if wreck_types[wi] == UTYPE_WALKER { 5 } else { 2 };
                                let sprites = (0..sheet.facings)
                                    .map(|f| build_charred_wreck_sprite(
                                        &sheet.body[team][f],
                                        (wi as u32) * 97 + (f as u32) * 13 + (team as u32) * 7,
                                        slump_y,
                                        false,
                                    ))
                                    .collect();
                                AssetOut::WreckBody { wi, team, sprites }
                            }
                            AssetJob::WreckTurret { wi, team } => {
                                let ut = wreck_types[wi] as usize;
                                let sheet = &units_ref[ut];
                                let turrets = sheet.turret.as_ref().unwrap();
                                let slump_y = if wreck_types[wi] == UTYPE_WALKER { 6 } else { 3 };
                                let sprites = (0..sheet.facings)
                                    .map(|f| build_charred_wreck_sprite(
                                        &turrets[team][f],
                                        (wi as u32) * 131 + (f as u32) * 19 + (team as u32) * 11,
                                        slump_y,
                                        true,
                                    ))
                                    .collect();
                                AssetOut::WreckTurret { wi, team, sprites }
                            }
                        };
                        out.push(item);
                    }
                    out
                }));
            }
            handles.into_iter().flat_map(|h| h.join().expect("asset bake")).collect()
        });

        let mut fire_opt: [Option<Sprite>; 8] = std::array::from_fn(|_| None);
        let mut exp_opt: [Option<Sprite>; 12] = std::array::from_fn(|_| None);
        let mut smk_opt: [Option<Sprite>; 12] = std::array::from_fn(|_| None);
        let mut puff_opt: [Option<Sprite>; 6] = std::array::from_fn(|_| None);
        let mut dpuff_opt: [Option<Sprite>; 4] = std::array::from_fn(|_| None);
        let mut tree_opt: [Option<IsoProp>; 8] = std::array::from_fn(|_| None);
        let mut wall_opt: Option<IsoProp> = None;
        let mut wb: [[Vec<Sprite>; 2]; 4] = std::array::from_fn(|_| [Vec::new(), Vec::new()]);
        let mut wt: [Option<[Vec<Sprite>; 2]>; 4] = std::array::from_fn(|_| None);

        for item in results {
            match item {
                AssetOut::Fire(i, sp) => fire_opt[i] = Some(sp),
                AssetOut::Explosion(i, sp) => exp_opt[i] = Some(sp),
                AssetOut::InSmoke(i, sp) => smk_opt[i] = Some(sp),
                AssetOut::SmokePuff(i, sp) => puff_opt[i] = Some(sp),
                AssetOut::DarkSmokePuff(i, sp) => dpuff_opt[i] = Some(sp),
                AssetOut::Tree(i, pr) => tree_opt[i] = Some(pr),
                AssetOut::Wall(pr) => wall_opt = Some(pr),
                AssetOut::WreckBody { wi, team, sprites } => wb[wi][team] = sprites,
                AssetOut::WreckTurret { wi, team, sprites } => {
                    let pair = wt[wi].get_or_insert_with(|| [Vec::new(), Vec::new()]);
                    pair[team] = sprites;
                }
            }
        }

        Self {
            units,
            prop_bldg_cache: HashMap::with_capacity(96),
            prop_wall: wall_opt.expect("wall prop"),
            prop_trees: tree_opt.map(|o| o.expect("tree prop")),
            smoke_puffs: puff_opt.map(|o| o.expect("smoke puff")),
            dark_smoke_puffs: dpuff_opt.map(|o| o.expect("dark smoke puff")),
            fire_frames: fire_opt.map(|o| o.expect("fire frame")),
            explosion_frames: exp_opt.map(|o| o.expect("explosion frame")),
            in_smoke_blast_frames: smk_opt.map(|o| o.expect("in-smoke blast frame")),
            wreck_bodies: wb,
            wreck_turrets: wt,
        }
    }

    /// Fetch (or lazily bake & cache once) a unified cohesive multi-tile `(bw x bh)` building sprite!
    pub fn get_building_prop(&mut self, variant: u8, stories: u8, dmg_stage: u8, bw: u8, bh: u8) -> &IsoProp {
        let key = (variant % (BLDG_VARIANT_COUNT as u8), stories.clamp(1, 3), dmg_stage.min(2), bw.clamp(1, 5), bh.clamp(1, 5));
        self.prop_bldg_cache
            .entry(key)
            .or_insert_with(|| build_unified_building_prop(key.0, key.1, key.2, key.3, key.4))
    }

    /// Pre-warm ALL 3 damage stages (`0=intact, 1=damaged, 2=critical`) for every building archetype
    /// present on the active map IN PARALLEL during map load so explosions/damage NEVER stutter!
    pub fn prewarm_map_buildings(&mut self, s: &crate::engine::state::SimState) {
        let mut missing: Vec<(u8, u8, u8, u8, u8)> = Vec::with_capacity(64);
        let nb = (s.bldg_count as usize).min(MAX_BUILDINGS);
        for b in 0..nb {
            if s.b_active[b] == 0 { continue; }
            let var = s.b_variant[b] % (BLDG_VARIANT_COUNT as u8);
            let st = s.b_stories[b].clamp(1, 3);
            let bw = s.b_w[b].clamp(1, 5);
            let bh = s.b_h[b].clamp(1, 5);
            for dmg in 0..=2u8 {
                let key = (var, st, dmg, bw, bh);
                if !self.prop_bldg_cache.contains_key(&key) && !missing.contains(&key) {
                    missing.push(key);
                }
            }
        }
        if missing.is_empty() { return; }
        let n_threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
        let chunk_sz = (missing.len() + n_threads - 1) / n_threads;
        let built: Vec<((u8, u8, u8, u8, u8), IsoProp)> = std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for chunk in missing.chunks(chunk_sz) {
                handles.push(scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|&k| (k, build_unified_building_prop(k.0, k.1, k.2, k.3, k.4)))
                        .collect::<Vec<_>>()
                }));
            }
            handles.into_iter().flat_map(|h| h.join().expect("bldg prewarm")).collect()
        });
        for (k, prop) in built {
            self.prop_bldg_cache.insert(k, prop);
        }
    }

    #[inline]
    pub fn unit_sheet(&self, unit_type: u8) -> &UnitSheet {
        let idx = unit_type as usize;
        if idx < self.units.len() {
            &self.units[idx]
        } else {
            let def = &UNIT_DEFS[idx.min(NUM_UNIT_TYPES - 1)];
            let fallback = match def.chassis_kind {
                CHASSIS_INF_SHIELD => UTYPE_BREACHER,
                CHASSIS_INF_JETPACK => UTYPE_JETPACK,
                CHASSIS_INF_PHASE => UTYPE_PHASE,
                CHASSIS_INF_SNIPER => UTYPE_SNIPER,
                CHASSIS_AIR_RECON | CHASSIS_AIR_GUNSHIP | CHASSIS_AIR_SEAD | CHASSIS_AIR_SWARM => UTYPE_DRONE,
                CHASSIS_VEH_EW | CHASSIS_AA_RADAR | CHASSIS_AA_SAM => UTYPE_JAMMER,
                CHASSIS_VEH_IFV | CHASSIS_VEH_SCOUT | CHASSIS_VEH_HOVER | CHASSIS_VEH_MBT | CHASSIS_VEH_TD | CHASSIS_VEH_FLAME | CHASSIS_ART_MORTAR | CHASSIS_ART_SPH | CHASSIS_ART_MLRS => UTYPE_IFV,
                CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER => UTYPE_WALKER,
                CHASSIS_CMD_MAST | CHASSIS_INF_OVERSEER => UTYPE_COMMAND,
                CHASSIS_LOG_TRUCK | CHASSIS_LOG_CRANE => UTYPE_SUPPLY,
                CHASSIS_VEH_APC | CHASSIS_VEH_DRILL => UTYPE_APC,
                _ => UTYPE_BREACHER,
            };
            &self.units[(fallback as usize).min(self.units.len() - 1)]
        }
    }

    #[inline]
    pub fn get_body(&self, team: u8, unit_type: u8, heading256: i16, anim: usize) -> &Sprite {
        let sheet = self.unit_sheet(unit_type);
        let f_cnt = sheet.facings;
        let step = 256 / f_cnt;
        let dir = ((((heading256 as i32) + (step as i32 / 2)) & 255) as usize) / step;
        let a = anim % sheet.anim_frames;
        &sheet.body[(team as usize) & 1][a * f_cnt + (dir % f_cnt)]
    }

    #[inline]
    pub fn get_turret(&self, team: u8, unit_type: u8, heading256: i16) -> Option<&Sprite> {
        let sheet = self.unit_sheet(unit_type);
        let turrets = sheet.turret.as_ref()?;
        let f_cnt = sheet.facings;
        let step = 256 / f_cnt;
        let dir = ((((heading256 as i32) + (step as i32 / 2)) & 255) as usize) / step;
        Some(&turrets[(team as usize) & 1][dir % f_cnt])
    }

    #[inline]
    pub fn wreck_slot(unit_type: u8) -> Option<usize> {
        let def = &UNIT_DEFS[(unit_type as usize).min(NUM_UNIT_TYPES - 1)];
        match def.chassis_kind {
            CHASSIS_VEH_IFV | CHASSIS_VEH_SCOUT | CHASSIS_VEH_HOVER | CHASSIS_VEH_MBT | CHASSIS_VEH_TD | CHASSIS_VEH_FLAME | CHASSIS_ART_MORTAR | CHASSIS_ART_SPH | CHASSIS_ART_MLRS | CHASSIS_AA_RADAR | CHASSIS_AA_SAM | CHASSIS_VEH_EW => Some(0),
            CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER => Some(1),
            CHASSIS_LOG_TRUCK | CHASSIS_LOG_CRANE => Some(2),
            CHASSIS_VEH_APC | CHASSIS_VEH_DRILL => Some(3),
            _ => None,
        }
    }

    #[inline]
    pub fn get_wreck_body(&self, team: u8, unit_type: u8, heading256: i16) -> Option<&Sprite> {
        let slot = Self::wreck_slot(unit_type)?;
        let vec = &self.wreck_bodies[slot][(team as usize) & 1];
        let f_cnt = vec.len();
        if f_cnt == 0 { return None; }
        let step = 256 / f_cnt;
        let dir = ((((heading256 as i32) + (step as i32 / 2)) & 255) as usize) / step;
        Some(&vec[dir % f_cnt])
    }

    #[inline]
    pub fn get_wreck_turret(&self, team: u8, unit_type: u8, heading256: i16) -> Option<&Sprite> {
        let slot = Self::wreck_slot(unit_type)?;
        let turrets = self.wreck_turrets[slot].as_ref()?;
        let vec = &turrets[(team as usize) & 1];
        let f_cnt = vec.len();
        if f_cnt == 0 { return None; }
        let step = 256 / f_cnt;
        let dir = ((((heading256 as i32) + (step as i32 / 2)) & 255) as usize) / step;
        Some(&vec[dir % f_cnt])
    }

    /// Write a clean QA contact sheet PNG showing:
    ///   - Open-air 12-frame HE explosions (F00..F11, 96x96)
    ///   - In-smoke 12-frame diffused subsurface-scatter blasts (F00..F11, 112x112)
    ///   - 8-frame looping fire sequence (F0..F7, 48x64)
    /// so open-air vs in-smoke explosions can be visually QA-inspected side by side!
    pub fn write_fx_contact_sheet(&self, path: &str) -> std::io::Result<()> {
        let cols = 6usize;
        let cell_w = 112usize;
        let cell_e_h = 96usize;
        let cell_s_h = 112usize;
        let pad = 12usize;
        let sw = cols * (cell_w + pad) + pad;

        let y_open = 28usize;
        let row_open_step = cell_e_h + 22;
        let y_smk_hdr = y_open + 2 * row_open_step + 4;
        let y_smk = y_smk_hdr + 16;
        let row_smk_step = cell_s_h + 22;
        let y_fire_hdr = y_smk + 2 * row_smk_step + 4;
        let y_fire = y_fire_hdr + 16;
        let sh = y_fire + 84 + pad;
        let mut rgb = vec![0x11161eu32; sw * sh];

        let alpha_blit = |dst_buf: &mut [u32], ox: usize, oy: usize, sp: &Sprite| {
            for py in 0..sp.h {
                for px in 0..sp.w {
                    let p = sp.pixels[py * sp.w + px];
                    let sa = p >> 24;
                    if sa < 6 { continue; }
                    let idx = (oy + py) * sw + (ox + px);
                    let dst = dst_buf[idx];
                    let inv = 256 - sa;
                    let r = ((((dst >> 16) & 0xff) * inv) + (((p >> 16) & 0xff) * sa)) >> 8;
                    let g = ((((dst >> 8) & 0xff) * inv) + (((p >> 8) & 0xff) * sa)) >> 8;
                    let b = (((dst & 0xff) * inv) + ((p & 0xff) * sa)) >> 8;
                    dst_buf[idx] = (r << 16) | (g << 8) | b;
                }
            }
        };

        // Section 1: Open-Air 12-Frame Volumetric HE Explosions (0..11)
        draw_text(&mut rgb, sw, sh, 12, 8, "NEON ORDER // OPEN-AIR HE EXPLOSIONS (F00..F11, 96X96)", 0x38bdf8, 1);
        for f in 0..12usize {
            let cx = pad + (f % cols) * (cell_w + pad);
            let cy = y_open + (f / cols) * row_open_step;
            for y in cy..(cy + cell_e_h) {
                for x in cx..(cx + cell_w) {
                    let checker = (((x >> 3) ^ (y >> 3)) & 1) as u32;
                    rgb[y * sw + x] = if checker == 0 { 0x181f28 } else { 0x1c242e };
                }
            }
            let sp = &self.explosion_frames[f];
            let ox = cx + (cell_w - sp.w) / 2;
            alpha_blit(&mut rgb, ox, cy, sp);
            draw_text(&mut rgb, sw, sh, (cx + 4) as i32, (cy + cell_e_h + 3) as i32, &format!("OPEN F{:02}", f), 0xcbd5e1, 1);
        }

        // Section 2: In-Smoke Diffused Subsurface-Scatter Blasts (0..11)
        draw_text(&mut rgb, sw, sh, 12, y_smk_hdr as i32, "IN-SMOKE DIFFUSED SUBSURFACE-SCATTER BLASTS (F00..F11, 112X112)", 0xfb923c, 1);
        for f in 0..12usize {
            let cx = pad + (f % cols) * (cell_w + pad);
            let cy = y_smk + (f / cols) * row_smk_step;
            // Subtle cool tactical-smoke atmospheric backdrop so subsurface scattering & soot rings pop clearly!
            for y in cy..(cy + cell_s_h) {
                for x in cx..(cx + cell_w) {
                    let checker = (((x >> 3) ^ (y >> 3)) & 1) as u32;
                    rgb[y * sw + x] = if checker == 0 { 0x222b38 } else { 0x273140 };
                }
            }
            let sp = &self.in_smoke_blast_frames[f];
            alpha_blit(&mut rgb, cx, cy, sp);
            draw_text(&mut rgb, sw, sh, (cx + 4) as i32, (cy + cell_s_h + 3) as i32, &format!("SMOKE F{:02}", f), 0xfdba74, 1);
        }

        // Section 3: 8-Frame Animated Fire (0..7)
        draw_text(&mut rgb, sw, sh, 12, y_fire_hdr as i32, "ANIMATED MULTI-TONGUE FIRE (F0..F7, 48X64)", 0xf59e0b, 1);
        for f in 0..8usize {
            let cx = pad + f * (64 + pad);
            for y in y_fire..(y_fire + 68) {
                for x in cx..(cx + 64) {
                    rgb[y * sw + x] = 0x161c24;
                }
            }
            let sp = &self.fire_frames[f];
            alpha_blit(&mut rgb, cx + 8, y_fire + 2, sp);
            draw_text(&mut rgb, sw, sh, (cx + 6) as i32, (y_fire + 70) as i32, &format!("FIRE {}", f), 0xf59e0b, 1);
        }

        let argb: Vec<u32> = rgb.into_iter().map(|c| 0xff00_0000 | c).collect();
        write_argb_png(path, sw, sh, &argb)
    }

    /// Export standalone PNG rotation sprite sheets for ALL 10 units (+ manifest.json
    /// + master high-contrast rotation showcase sheet) into `out_dir`.
    pub fn export_all_sheets(&self, out_dir: &str) -> std::io::Result<usize> {
        fs::create_dir_all(out_dir)?;
        let mut count = 0usize;
        let mut manifest = String::from("{\n  \"projection\": \"2:1_isometric_dimetric_30deg\",\n  \"style\": \"DORF_x_CnC_cyberpunk_hi_res_pixel_art\",\n  \"sheets\": [\n");

        let team_names = ["aegis", "iron"];
        let mut first = true;

        for sheet in &self.units {
            let cols = if sheet.facings == 32 { 8 } else { sheet.facings };
            let dir_rows = sheet.facings / cols;
            let total_rows = dir_rows * sheet.anim_frames;
            let sw = cols * sheet.frame_w;
            let sh = total_rows * sheet.frame_h;

            for t in 0..2 {
                let mut argb = vec![0u32; sw * sh];
                for a in 0..sheet.anim_frames {
                    for f in 0..sheet.facings {
                        let sp = &sheet.body[t][a * sheet.facings + f];
                        let gx = (f % cols) * sheet.frame_w;
                        let gy = (a * dir_rows + (f / cols)) * sheet.frame_h;
                        for py in 0..sp.h {
                            for px in 0..sp.w {
                                argb[(gy + py) * sw + (gx + px)] = frame_to_argb(sp.pixels[py * sp.w + px]);
                            }
                        }
                    }
                }
                let fname = format!("{}_{}_body_{}dir_x{}anim.png", team_names[t], sheet.code.to_lowercase(), sheet.facings, sheet.anim_frames);
                write_argb_png(Path::new(out_dir).join(&fname), sw, sh, &argb)?;
                count += 1;

                if !first { manifest.push_str(",\n"); }
                first = false;
                manifest.push_str(&format!(
                    "    {{\"file\": \"{}\", \"unit\": \"{}\", \"team\": \"{}\", \"layer\": \"body\", \"facings\": {}, \"anim_frames\": {}, \"frame_w\": {}, \"frame_h\": {}, \"render_scale\": {:.2}, \"cols\": {}, \"rows\": {}}}",
                    fname, sheet.code, team_names[t], sheet.facings, sheet.anim_frames, sheet.frame_w, sheet.frame_h, sheet.render_scale, cols, total_rows
                ));

                if let Some(turrets) = &sheet.turret {
                    let t_rows = sheet.facings / cols;
                    let tsh = t_rows * sheet.frame_h;
                    let mut targb = vec![0u32; sw * tsh];
                    for f in 0..sheet.facings {
                        let sp = &turrets[t][f];
                        let gx = (f % cols) * sheet.frame_w;
                        let gy = (f / cols) * sheet.frame_h;
                        for py in 0..sp.h {
                            for px in 0..sp.w {
                                targb[(gy + py) * sw + (gx + px)] = frame_to_argb(sp.pixels[py * sp.w + px]);
                            }
                        }
                    }
                    let tfname = format!("{}_{}_turret_{}dir.png", team_names[t], sheet.code.to_lowercase(), sheet.facings);
                    write_argb_png(Path::new(out_dir).join(&tfname), sw, tsh, &targb)?;
                    count += 1;

                    manifest.push_str(&format!(
                        ",\n    {{\"file\": \"{}\", \"unit\": \"{}\", \"team\": \"{}\", \"layer\": \"turret\", \"facings\": {}, \"anim_frames\": 1, \"frame_w\": {}, \"frame_h\": {}, \"render_scale\": {:.2}, \"cols\": {}, \"rows\": {}}}",
                        tfname, sheet.code, team_names[t], sheet.facings, sheet.frame_w, sheet.frame_h, sheet.render_scale, cols, t_rows
                    ));
                }
            }
        }
        manifest.push_str("\n  ]\n}\n");
        fs::write(Path::new(out_dir).join("manifest.json"), manifest)?;

        self.write_master_showcase(&format!("{out_dir}/master_rotation_showcase.png"))?;
        count += 1;
        Ok(count)
    }

    pub fn write_master_showcase(&self, path: &str) -> std::io::Result<()> {
        let label_w = 210usize;
        let cell = 140usize;
        let cols = 10usize;
        let header_h = 60usize;
        let w = label_w + cols * cell + 16;
        let h = header_h + self.units.len() * cell + 16;
        let mut buf = vec![0xff0c_1018u32; w * h];

        draw_text(&mut buf, w, h, 14, 10, "NEON ORDER // ILLUSTRATED TECH-NOIR ISOMETRIC ROTATION SHEETS (BRIGADOR X AKIO X DOTA2)", 0xff22_e5e5, 1);
        draw_text(&mut buf, w, h, 14, 24, "32-WAY MECHS/VEHICLES (84-132PX) + 8-WAY HEROIC CYBER-INFANTRY (58-62PX) | INK CREASES & WEATHERING", 0xff94_a3b8, 1);
        let dir_labels = ["SE(0)", "S(32)", "SW(64)", "W(96)", "NW(128)", "N(160)", "NE(192)", "E(224)", "IRON SE", "IRON NW"];
        for (c, dl) in dir_labels.iter().enumerate() {
            draw_text(&mut buf, w, h, (label_w + c * cell + 28) as i32, 42, dl, if c >= 8 { 0xfff8_7171 } else { 0xff67_e8f9 }, 1);
        }

        for (r, sheet) in self.units.iter().enumerate() {
            let y0 = header_h + r * cell;
            for py in y0..(y0 + cell - 2) {
                for px in 8..(w - 8) {
                    buf[py * w + px] = if (r & 1) == 0 { 0xff19_212e } else { 0xff15_1c27 };
                }
            }
            for c in 0..cols {
                let cx = label_w + c * cell;
                for py in y0..(y0 + cell - 2) {
                    buf[py * w + cx] = 0xff24_3044;
                }
            }
            draw_text(&mut buf, w, h, 14, (y0 + 34) as i32, sheet.name, 0xffe2_e8f0, 1);
            let meta = if sheet.turret.is_some() {
                format!("{} | {}D+{}T X{}A", sheet.code, sheet.facings, sheet.facings, sheet.anim_frames)
            } else {
                format!("{} | {}DIR X{}ANIM", sheet.code, sheet.facings, sheet.anim_frames)
            };
            draw_text(&mut buf, w, h, 14, (y0 + 50) as i32, &meta, 0xfffa_cc15, 1);
            draw_text(&mut buf, w, h, 14, (y0 + 64) as i32, &format!("{}X{} PX (SCALE {:.2}X)", sheet.frame_w, sheet.frame_h, sheet.render_scale), 0xff7c_8ea6, 1);

            for c in 0..cols {
                let (team, heading, anim) = if c < 8 {
                    (0u8, (c * 32) as i16, if sheet.anim_frames >= 6 && c % 2 == 1 { 1 } else if sheet.anim_frames >= 4 { c % 4 } else { 0 })
                } else if c == 8 {
                    (1u8, 0i16, if sheet.anim_frames >= 6 { 5 } else { 0 })
                } else {
                    (1u8, 128i16, 0)
                };
                let cx = (label_w + c * cell + cell / 2) as i32;
                let cy = (y0 + (cell * 7) / 10) as i32;
                let scale = if sheet.frame_w <= 64 { 2 } else { 1 };
                let body = self.get_body(team, r as u8, heading, anim);
                blit_argb_scaled(&mut buf, w, h, body, cx, cy, scale);
                if let Some(tur) = self.get_turret(team, r as u8, (heading + if c == 8 { 32 } else { 0 }) & 255) {
                    blit_argb_scaled(&mut buf, w, h, tur, cx, cy, scale);
                }
            }
        }
        write_argb_png(path, w, h, &buf)
    }
}

fn blit_argb_scaled(dst: &mut [u32], dw: usize, dh: usize, sp: &Sprite, cx: i32, cy: i32, scale: i32) {
    let x0 = cx - sp.anchor_x * scale;
    let y0 = cy - sp.anchor_y * scale;
    for sy in 0..sp.h {
        for sx in 0..sp.w {
            let p = sp.pixels[sy * sp.w + sx];
            if p == 0 { continue; }
            let is_sh = p == SHADOW_FLAG;
            for oy in 0..scale {
                let py = y0 + (sy as i32) * scale + oy;
                if py < 0 || py >= dh as i32 { continue; }
                for ox in 0..scale {
                    let px = x0 + (sx as i32) * scale + ox;
                    if px < 0 || px >= dw as i32 { continue; }
                    let idx = (py as usize) * dw + (px as usize);
                    if is_sh {
                        let d = dst[idx];
                        let r = (((d >> 16) & 0xff) * 130) >> 8;
                        let g = (((d >> 8) & 0xff) * 130) >> 8;
                        let b = ((d & 0xff) * 130) >> 8;
                        dst[idx] = 0xff00_0000 | (r << 16) | (g << 8) | b;
                    } else {
                        dst[idx] = 0xff00_0000 | (p & 0x00ff_ffff);
                    }
                }
            }
        }
    }
}

// ============================================================================
// 2:1 Isometric Diamond Ground Tiles (32x16) & Extruded 3D Lived-In Props
// ============================================================================

#[inline(always)]
pub fn tile_hash(x: usize, y: usize, salt: u32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(salt.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h ^ (h >> 16)) % 100
}

#[inline(always)]
fn set_px_raw(buf: &mut [u32], bw: usize, bh: usize, x: i32, y: i32, col: u32) {
    if x >= 0 && x < bw as i32 && y >= 0 && y < bh as i32 {
        buf[(y as usize) * bw + (x as usize)] = col;
    }
}

#[inline(always)]
pub fn elev_z_px(elev: u8) -> i32 {
    match elev {
        0 => -6, // Sunken rivers, lakes & roadside drainage ditches
        _ => 0,  // Clean level tactical ground (no artificial hill warp)
    }
}

#[inline(always)]
fn scale_rgb_prop(col: u32, mul_256: u32) -> u32 {
    let r = ((((col >> 16) & 0xff) * mul_256) >> 8).min(255);
    let g = ((((col >> 8) & 0xff) * mul_256) >> 8).min(255);
    let b = (((col & 0xff) * mul_256) >> 8).min(255);
    (r << 16) | (g << 8) | b
}

/// Build a textured Blade Runner brutalist 3D isometric diamond prism with subtle vertical
/// rain-grime streaks, floor-slab concrete ribs, roof bevel patina & bottom ground AO!
fn draw_iso_prism(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: i32,
    base_y: i32,
    half_w: i32,
    height_px: i32,
    col_top: u32,
    col_left: u32,
    col_right: u32,
    col_edge: u32,
) {
    let half_h = half_w / 2;
    let top_y = base_y - height_px;

    // Left vertical face (SW — catches cool moonlight & neon bounce + vertical rain weathering!)
    for dy in 0..height_px {
        let slab_rib = height_px >= 14 && (dy % 5 == 0) && dy > 0 && dy < height_px - 1;
        let ao_mul: u32 = if dy >= height_px - 3 { 195 } else if dy <= 1 { 280 } else if slab_rib { 218 } else { 256 };
        for dx in -half_w..0 {
            let slope_y = ((dx + half_w) * half_h) / half_w.max(1);
            let py = top_y + slope_y + dy;
            let px = cx + dx;
            let rain_streak = (((dx.abs() * 19 + (dy / 6) * 7) & 15) == 0) && dy > 2;
            let grit = (((dx * 31 ^ dy * 17) & 7) == 0) && !slab_rib;
            let c = if dx == -half_w || dx == -1 || dy == height_px - 1 {
                col_edge
            } else if rain_streak {
                scale_rgb_prop(col_left, 206)
            } else if grit {
                scale_rgb_prop(col_left, (ao_mul * 242) >> 8)
            } else {
                scale_rgb_prop(col_left, ao_mul)
            };
            set_px_raw(buf, w, h, px, py, OPAQUE_FLAG | c);
        }
    }
    // Right vertical face (SE — deep Blade Runner shadow side + architectural concrete ribs)
    for dy in 0..height_px {
        let slab_rib = height_px >= 14 && (dy % 5 == 0) && dy > 0 && dy < height_px - 1;
        let ao_mul: u32 = if dy >= height_px - 3 { 188 } else if dy <= 1 { 274 } else if slab_rib { 214 } else { 256 };
        for dx in 0..half_w {
            let slope_y = ((half_w - 1 - dx) * half_h) / half_w.max(1);
            let py = top_y + slope_y + dy;
            let px = cx + dx;
            let rain_streak = (((dx * 23 + (dy / 6) * 11) & 15) == 0) && dy > 2;
            let c = if dx == half_w - 1 || dy == height_px - 1 {
                col_edge
            } else if rain_streak {
                scale_rgb_prop(col_right, 200)
            } else {
                scale_rgb_prop(col_right, ao_mul)
            };
            set_px_raw(buf, w, h, px, py, OPAQUE_FLAG | c);
        }
    }
    // Top wet roof diamond with crisp parapet catchlight rim & subtle tar/gravel grain
    for r in 0..(half_h * 2) {
        let m = if r < half_h { r } else { half_h * 2 - 1 - r };
        let span = ((m + 1) * half_w) / half_h.max(1);
        let py = top_y - half_h + r;
        for dx in -span..span {
            let px = cx + dx;
            let on_rim = dx == -span || dx == span - 1 || r == 0 || r == half_h * 2 - 1;
            let inner_parapet = !on_rim && (dx == -span + 1 || dx == span - 2 || r == 1 || r == half_h * 2 - 2);
            let roof_grain = ((dx * 13 ^ r * 29) & 7) == 0;
            let c = if on_rim {
                col_edge
            } else if inner_parapet && r < half_h {
                scale_rgb_prop(col_top, 295) // subtle rain-wet parapet catchlight!
            } else if roof_grain {
                scale_rgb_prop(col_top, 232)
            } else {
                col_top
            };
            set_px_raw(buf, w, h, px, py, OPAQUE_FLAG | c);
        }
    }
}

fn build_blast_wall_prop() -> IsoProp {
    // 2x HI-RES Armored Concrete Arcology Blast Wall (72x68 px, blitted @ zoom * 0.5!)
    let w = 72usize;
    let h = 68usize;
    let cx = 36i32;
    let base_y = 52i32;
    let mut pixels = vec![0u32; w * h];

    // Heavy beveled concrete fortress block + raised armored cap + diagonal hazard chevrons!
    draw_iso_prism(&mut pixels, w, h, cx, base_y, 30, 28, 0x5c6b7e, 0x424f60, 0x28303d, 0x080b12);
    draw_iso_prism(&mut pixels, w, h, cx, base_y - 26, 25, 6, 0x76879c, 0x526175, 0x343f4f, 0x0a0e16);
    // Vertical structural armored blast ribs + rivets on both faces
    for dx in (-24..=24i32).step_by(8) {
        let slope = if dx < 0 { (dx + 30) / 2 } else { (29 - dx) / 2 };
        let col = if dx < 0 { 0x627387 } else { 0x354050 };
        for z in 5..24i32 {
            set_px_raw(&mut pixels, w, h, cx + dx, base_y - z + slope, OPAQUE_FLAG | col);
            set_px_raw(&mut pixels, w, h, cx + dx + 1, base_y - z + slope, OPAQUE_FLAG | 0x0c1018);
        }
    }
    // Crisp 2x diagonal black-and-amber hazard warning stripe band along lower skirt!
    for dx in -27..27i32 {
        let slope = if dx < 0 { (dx + 30) / 2 } else { (29 - dx) / 2 };
        let py = base_y - 9 + slope;
        for row in 0..4i32 {
            let diag = ((dx + row + 60) / 4) & 1;
            let col = if diag == 0 { 0xeab308 } else { 0x11151d };
            set_px_raw(&mut pixels, w, h, cx + dx, py + row, OPAQUE_FLAG | col);
        }
        set_px_raw(&mut pixels, w, h, cx + dx, py - 1, OPAQUE_FLAG | 0x090c12);
        set_px_raw(&mut pixels, w, h, cx + dx, py + 4, OPAQUE_FLAG | 0x090c12);
    }
    IsoProp::new(w, h, cx, base_y, pixels)
}

// ============================================================================
// High-Quality 3D-Lit Volumetric Billowing Pixel-Art Smoke Puff Baker
// (Metal Slug / D.O.R.F. / WARNO multi-lobe cauliflower clouds w/ Bayer grit!)
// ============================================================================

#[inline(always)]
fn fast_floor(x: f32) -> i32 {
    let i = x as i32;
    i - ((x < i as f32) as i32)
}

struct FxPowLuts {
    p058: [f32; 256],
    p066: [f32; 256],
    p078: [f32; 256],
    p095: [f32; 256],
    p120: [f32; 256],
    p180: [f32; 256],
    p190: [f32; 256],
}

static FX_POW_LUTS: OnceLock<FxPowLuts> = OnceLock::new();

#[inline(always)]
fn fx_pow_luts() -> &'static FxPowLuts {
    FX_POW_LUTS.get_or_init(|| {
        let mut l = FxPowLuts {
            p058: [0.0; 256],
            p066: [0.0; 256],
            p078: [0.0; 256],
            p095: [0.0; 256],
            p120: [0.0; 256],
            p180: [0.0; 256],
            p190: [0.0; 256],
        };
        for i in 0..256 {
            let x = (i as f32) * (1.0 / 255.0);
            l.p058[i] = x.powf(0.58);
            l.p066[i] = x.powf(0.66);
            l.p078[i] = x.powf(0.78);
            l.p095[i] = x.powf(0.95);
            l.p120[i] = x.powf(1.20);
            l.p180[i] = x.powf(1.80);
            l.p190[i] = x.powf(1.90);
        }
        l
    })
}

#[inline(always)]
fn lut_pow(lut: &[f32; 256], x: f32) -> f32 {
    let idx = (x.clamp(0.0, 1.0) * 255.0 + 0.5) as usize;
    lut[idx.min(255)]
}

#[inline(always)]
fn smoke_hash2(ix: i32, iy: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(374_761_393)
        .wrapping_add((iy as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 * (1.0 / 65535.0)
}

#[inline(always)]
fn smoke_vnoise(x: f32, y: f32, seed: u32) -> f32 {
    let ix = fast_floor(x);
    let iy = fast_floor(y);
    let fx = x - (ix as f32);
    let fy = y - (iy as f32);
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = smoke_hash2(ix, iy, seed);
    let b = smoke_hash2(ix + 1, iy, seed);
    let c = smoke_hash2(ix, iy + 1, seed);
    let d = smoke_hash2(ix + 1, iy + 1, seed);
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

#[inline(always)]
fn smoke_fbm(x: f32, y: f32, seed: u32) -> f32 {
    let n1 = smoke_vnoise(x, y, seed);
    let n2 = smoke_vnoise(x * 2.07 + 3.1, y * 2.07 - 1.7, seed + 31);
    let n3 = smoke_vnoise(x * 4.19 - 2.3, y * 4.19 + 4.9, seed + 73);
    n1 * 0.56 + n2 * 0.30 + n3 * 0.14
}

#[derive(Clone, Copy)]
struct SmokeLobe {
    cx: f32,
    cy: f32,
    rad: f32,
    r2: f32,
    inv_r2: f32,
}

#[inline(always)]
fn smoke_height(u: f32, v: f32, lobes: &[SmokeLobe; 7], seed: u32) -> f32 {
    let mut best = 0.0f32;
    for l in lobes {
        let dx = u - l.cx;
        let dy = v - l.cy;
        let d2 = dx * dx + dy * dy;
        if d2 < l.r2 {
            let h = (1.0 - d2 * l.inv_r2).sqrt() * l.rad;
            let diff = (best - h).abs();
            let sm = (0.14 - diff).max(0.0);
            best = best.max(h) + sm * sm * 1.4;
        }
    }
    if best <= 0.0 {
        return 0.0;
    }
    let fbm = smoke_fbm(u * 2.85 + 4.0, v * 2.85 + 4.0, seed);
    let edge_erode = (fbm - 0.48) * 0.36;
    (best + edge_erode).max(0.0)
}

fn build_volumetric_smoke_puff(variant: u32, dark_soot: bool) -> Sprite {
    const BAYER4: [f32; 16] = [
        0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
    ];
    let luts = fx_pow_luts();
    let w = 64usize;
    let h = 64usize;
    let mut pixels = vec![0u32; w * h];

    let mut lobes = [SmokeLobe { cx: 0.0, cy: 0.0, rad: 0.56, r2: 0.56 * 0.56, inv_r2: 1.0 / (0.56 * 0.56) }; 7];
    lobes[0] = SmokeLobe { cx: 0.0, cy: -0.02, rad: 0.54, r2: 0.54 * 0.54, inv_r2: 1.0 / (0.54 * 0.54) };
    for k in 1..7 {
        let ang = ((k - 1) as f32) * (TAU / 6.0) + (variant as f32) * 0.77;
        let dist = 0.28 + smoke_hash2(k as i32, variant as i32, 11) * 0.20;
        let rad = 0.30 + smoke_hash2(k as i32, variant as i32, 29) * 0.16;
        let r2 = rad * rad;
        lobes[k] = SmokeLobe {
            cx: ang.cos() * dist,
            cy: ang.sin() * dist * 0.86 - 0.04,
            rad,
            r2,
            inv_r2: 1.0 / r2,
        };
    }

    let (lx, ly, lz) = (-0.56f32, -0.56f32, 0.61f32);
    let seed = variant * 97 + 19;

    // Precompute heightfield ONCE on a padded 68x68 grid -> 5x fewer `smoke_height` calls!
    const PAD: usize = 2;
    const GW: usize = 64 + PAD * 2;
    const GH: usize = 64 + PAD * 2;
    let mut h_grid = [0.0f32; GW * GH];
    let step = 2.0 / 64.0;
    for gy in 0..GH {
        let py_f = (gy as i32 - PAD as i32) as f32;
        let v = (py_f + 0.5) * step - 1.0;
        let row = gy * GW;
        for gx in 0..GW {
            let px_f = (gx as i32 - PAD as i32) as f32;
            let u = (px_f + 0.5) * step - 1.0;
            h_grid[row + gx] = smoke_height(u, v, &lobes, seed);
        }
    }

    // e = 0.045, pixel step = 0.03125 -> e/step = 1.44 px -> interpolate 0.56*d1 + 0.44*d2!
    let inv_2e = 1.0 / (2.0 * 0.045);

    for py in 0..h {
        let v = ((py as f32 + 0.5) * step) - 1.0;
        let top_bias = (0.52 - v * 0.36).clamp(0.10, 1.0);
        let gy = py + PAD;
        let g_row = gy * GW;
        let p_row = py * w;
        let bayer_row = (py & 3) * 4;
        for px in 0..w {
            let gx_i = px + PAD;
            let zc = h_grid[g_row + gx_i];
            if zc <= 0.015 { continue; }
            let u = ((px as f32 + 0.5) * step) - 1.0;

            let hx_p = 0.56 * h_grid[g_row + gx_i + 1] + 0.44 * h_grid[g_row + gx_i + 2];
            let hx_m = 0.56 * h_grid[g_row + gx_i - 1] + 0.44 * h_grid[g_row + gx_i - 2];
            let hy_p = 0.56 * h_grid[g_row + GW + gx_i] + 0.44 * h_grid[g_row + 2 * GW + gx_i];
            let hy_m = 0.56 * h_grid[g_row - GW + gx_i] + 0.44 * h_grid[g_row - 2 * GW + gx_i];
            let gx = (hx_p - hx_m) * inv_2e;
            let gy_v = (hy_p - hy_m) * inv_2e;
            let inv_nl = 1.0 / (gx * gx + gy_v * gy_v + 1.0).sqrt();
            let (nx, ny, nz) = (-gx * inv_nl, -gy_v * inv_nl, inv_nl);

            let raw_dot = nx * lx + ny * ly + nz * lz;
            let ndl = raw_dot.clamp(0.0, 1.0);
            let wrap = (raw_dot * 0.55 + 0.45).clamp(0.0, 1.0);
            let rim_scatter = lut_pow(&luts.p180, 1.0 - nz) * ndl * 0.24;
            let fbm_tex = (smoke_fbm(u * 5.2 + 9.0, v * 5.2 - 3.0, seed + 5) - 0.5) * 0.16;
            let bayer = (BAYER4[bayer_row + (px & 3)] * (1.0 / 16.0) - 0.5) * 0.065;

            let shade = ((wrap * 0.58 + ndl * 0.38) * top_bias + rim_scatter * 1.25 + fbm_tex + bayer).clamp(0.0, 1.0);
            let q = ((shade * 9.0 + 0.5) as i32 as f32) * (1.0 / 9.0);

            let (r, g, b) = if dark_soot {
                let ember = ((v - 0.08).max(0.0) * (1.0 - q) * 0.82).clamp(0.0, 0.55);
                let rr = (0.10 + q * 0.38 + ember * 0.82).clamp(0.0, 1.0);
                let gg = (0.11 + q * 0.38 + ember * 0.30).clamp(0.0, 1.0);
                let bb = (0.14 + q * 0.41 + ember * 0.06).clamp(0.0, 1.0);
                (rr, gg, bb)
            } else {
                let rr = (0.20 + q * 0.79).clamp(0.0, 1.0);
                let gg = (0.25 + q * 0.74).clamp(0.0, 1.0);
                let bb = (0.35 + q * 0.64).clamp(0.0, 1.0);
                (rr, gg, bb)
            };

            let alpha_f = lut_pow(&luts.p066, ((zc - 0.012) * 3.7).clamp(0.0, 1.0));
            let alpha = (alpha_f * 252.0 + 0.5) as u32;
            if alpha < 8 { continue; }
            let alpha = alpha.min(252);

            let ri = (r * 255.0 + 0.5) as u32;
            let gi = (g * 255.0 + 0.5) as u32;
            let bi = (b * 255.0 + 0.5) as u32;
            pixels[p_row + px] = (alpha << 24) | (ri << 16) | (gi << 8) | bi;
        }
    }

    Sprite::new(w, h, (w / 2) as i32, (h / 2) as i32, pixels)
}

#[inline(always)]
fn fire_periodic_fbm(x: f32, y: f32, phase: f32, seed: u32) -> f32 {
    let a = phase;
    let b = (phase + 0.5) - fast_floor(phase + 0.5) as f32;
    let wa = 1.0 - (a * 2.0 - 1.0).abs();
    let wb = 1.0 - wa;
    let na = smoke_fbm(x, y + a * 3.8, seed);
    let nb = smoke_fbm(x + 4.3, y + b * 3.8, seed + 41);
    na * wa + nb * wb
}

/// Bake ONE frame (`0..8`) of a razor-crisp 48x64 Metal-Slug / Brigador pixel-art animated flame!
fn build_pixel_fire_frame(frame: usize) -> Sprite {
    const BAYER4: [f32; 16] = [
        0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
    ];
    let w = 48usize;
    let h = 64usize;
    let mut pixels = vec![0u32; w * h];
    let phase = (frame as f32) * (1.0 / 8.0);
    let ang = phase * TAU;

    let tongues: [(f32, f32, f32, f32, f32); 3] = [
        (0.00 + ang.sin() * 0.08, 0.36, 0.96, 1.00, 0.0),
        (-0.27 + (ang + 2.1).sin() * 0.09, 0.25, 0.74, 0.86, 1.7),
        (0.26 + (ang + 4.2).sin() * 0.09, 0.24, 0.70, 0.84, 3.3),
    ];

    for py in 0..h {
        let y_up = ((56.0 - py as f32) * (1.0 / 52.0)).clamp(-0.25, 1.25);
        let base_round = if y_up < 0.0 { let t = -y_up * 10.0; t * t } else { 0.0 };
        let core_y2 = ((y_up - 0.14) * 2.7) * ((y_up - 0.14) * 2.7);
        let bayer_row = (py & 3) * 4;
        let row = py * w;

        // Hoist row-invariant tongue trig & taper geometry OUTSIDE `for px in 0..w` (48x fewer sin/cos)!
        let mut t_active = [false; 3];
        let mut t_cx_base = [0.0f32; 3];
        let mut t_inv_hw = [0.0f32; 3];
        let mut t_ht = [0.0f32; 3];
        let mut t_base_shape = [0.0f32; 3];
        let mut t_turb_mul = [0.0f32; 3];
        let mut t_lick_mul = [0.0f32; 3];
        let mut t_scale = [0.0f32; 3];
        let mut any_tongue = false;

        for (ti, &(cx0, base_w, max_h, power, ph_off)) in tongues.iter().enumerate() {
            if y_up < -0.14 || y_up > max_h + 0.16 { continue; }
            any_tongue = true;
            t_active[ti] = true;
            let h_t = (y_up / max_h).clamp(0.0, 1.15);
            let sway = (ang + y_up * 5.2 + ph_off).sin() * (0.11 + h_t * 0.16)
                + (ang * 2.0 + y_up * 9.0 + ph_off).cos() * 0.045 * h_t;
            let half_w = base_w * (1.0 - h_t * 0.86).max(0.04) * (0.88 + (1.0 - h_t) * 0.18);
            t_cx_base[ti] = cx0 + sway;
            t_inv_hw[ti] = 1.0 / half_w;
            t_ht[ti] = h_t;
            t_base_shape[ti] = 1.0 - (h_t * h_t * 0.56 + base_round);
            t_turb_mul[ti] = (0.28 + h_t * 0.34) * 0.45;
            t_lick_mul[ti] = 0.42 + h_t * 0.38;
            t_scale[ti] = power * (1.0 - (h_t - 0.85).max(0.0) * 3.2);
        }

        if !any_tongue && core_y2 >= 1.0 {
            continue;
        }

        let y_t34 = y_up * 3.4;
        let y_l50 = y_up * 5.0;

        for px in 0..w {
            let x_n = ((px as f32 + 0.5) * (2.0 / 48.0)) - 1.0;
            let bayer = (BAYER4[bayer_row + (px & 3)] * (1.0 / 16.0) - 0.5) * 0.085;

            let mut heat = 0.0f32;
            if any_tongue {
                // Hoist `lick_n` ONCE per pixel instead of 3x (identical across all 3 tongues)!
                let lick_n = fire_periodic_fbm(x_n * 4.4 + 2.0, y_l50, phase, 307) - 0.46;
                for ti in 0..3 {
                    if !t_active[ti] { continue; }
                    let ph_off = tongues[ti].4;
                    let turb = (fire_periodic_fbm(x_n * 3.1 + ph_off, y_t34, phase, 211) - 0.5) * t_turb_mul[ti];
                    let dx = (x_n - (t_cx_base[ti] + turb)) * t_inv_hw[ti];
                    let shape = t_base_shape[ti] - dx * dx * 0.96;
                    let local_h = (shape + lick_n * t_lick_mul[ti]) * t_scale[ti];
                    if local_h > heat {
                        heat = local_h;
                    }
                }
            }

            let core_d2 = (x_n * 2.4) * (x_n * 2.4) + core_y2;
            if core_d2 < 1.0 {
                heat = heat.max((1.0 - core_d2) * 1.08);
            }

            let h_val = (heat + bayer).clamp(0.0, 1.2);
            if h_val < 0.14 { continue; }

            let (col, alpha): (u32, u32) = if h_val >= 0.90 {
                (0xfff4e0, 252)
            } else if h_val >= 0.74 {
                (0xf7cc7f, 245)
            } else if h_val >= 0.58 {
                (0xe89438, 236)
            } else if h_val >= 0.42 {
                (0xcc4f18, 224)
            } else if h_val >= 0.28 {
                (0x942410, 204)
            } else if h_val >= 0.19 {
                (0x52150e, 172)
            } else {
                (0x211414, 130)
            };
            pixels[row + px] = (alpha << 24) | col;
        }
    }

    for s in 0..7usize {
        let sp = (phase + (s as f32) * 0.143).fract();
        let sy = (44.0 - sp * 38.0).round() as i32;
        let drift = ((s as f32 * 2.3 + ang).sin() * (4.0 + sp * 9.0)).round() as i32;
        let sx = 24 + (((s as i32 % 3) - 1) * 7) + drift;
        if sx >= 2 && sx < (w as i32 - 2) && sy >= 2 && sy < (h as i32 - 2) {
            let col = if sp < 0.45 { 0xfad28c } else if sp < 0.75 { 0xd96122 } else { 0x8f2210 };
            let a = ((1.0 - sp * 0.75) * 235.0) as u32;
            pixels[(sy as usize) * w + (sx as usize)] = (a << 24) | col;
            if sp < 0.55 {
                pixels[((sy + 1) as usize) * w + (sx as usize)] = ((a * 155 / 255) << 24) | 0x9c2d12;
            }
        }
    }

    Sprite::new(w, h, 24, 56, pixels)
}

#[inline(always)]
fn blast_fbm4(x: f32, y: f32, seed: u32) -> f32 {
    let n1 = smoke_vnoise(x, y, seed);
    let n2 = smoke_vnoise(x * 2.11 + 3.7, y * 2.11 - 1.9, seed + 29);
    let n3 = smoke_vnoise(x * 4.29 - 2.4, y * 4.29 + 5.1, seed + 67);
    let n4 = smoke_vnoise(x * 8.43 + 1.3, y * 8.43 - 4.7, seed + 113);
    n1 * 0.48 + n2 * 0.27 + n3 * 0.16 + n4 * 0.09
}

#[derive(Clone, Copy)]
struct BlastLobe {
    cx: f32,
    cy: f32,
    rad: f32,
    r2: f32,
    inv_r2: f32,
    heat_w: f32,
}

#[inline(always)]
fn blast_plume_field(
    u: f32,
    v: f32,
    lobes: &[BlastLobe],
    warp_amp: f32,
    t: f32,
    seed: u32,
) -> (f32, f32, f32) {
    let wx = (blast_fbm4(u * 3.2 + 2.1, v * 3.2 + t * 2.4, seed + 7) - 0.5) * warp_amp;
    let wy = (blast_fbm4(u * 3.2 - 5.4, v * 3.2 + t * 2.4 + 3.8, seed + 43) - 0.5) * warp_amp;
    let uw = u + wx;
    let vw = v + wy;

    let mut best = 0.0f32;
    let mut second = 0.0f32;
    let mut hot_sum = 0.0f32;
    let mut w_sum = 0.0f32;
    for l in lobes {
        let dx = uw - l.cx;
        let dy = vw - l.cy;
        let d2 = dx * dx + dy * dy;
        if d2 < l.r2 {
            let h = (1.0 - d2 * l.inv_r2).sqrt() * l.rad;
            if h > best {
                second = best;
                best = h;
            } else if h > second {
                second = h;
            }
            hot_sum += h * l.heat_w;
            w_sum += h;
        }
    }
    if best <= 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let diff = (best - second).abs();
    let sm = (0.14 - diff).max(0.0);
    let fused = best + sm * sm * 1.25;
    let crevice = if second > 0.015 { (1.0 - (diff * (1.0 / 0.18)).min(1.0)).clamp(0.0, 1.0) } else { 0.0 };
    let detail = (blast_fbm4(uw * 6.4 + 9.2, vw * 6.4 + t * 3.0, seed + 89) - 0.48) * 0.20;
    let heat_avg = if w_sum > 0.001 { hot_sum / w_sum } else { 0.0 };
    ((fused + detail).max(0.0), crevice, heat_avg)
}

#[inline(always)]
fn blackbody_fire_rgb(temp: f32) -> (f32, f32, f32) {
    let x = temp.clamp(0.0, 1.0);
    if x < 0.25 {
        let k = x * 4.0;
        (0.14 + k * 0.44, 0.06 + k * 0.08, 0.05 + k * 0.02)
    } else if x < 0.55 {
        let k = (x - 0.25) * (1.0 / 0.30);
        (0.58 + k * 0.34, 0.14 + k * 0.30, 0.07 + k * 0.06)
    } else if x < 0.82 {
        let k = (x - 0.55) * (1.0 / 0.27);
        (0.92 + k * 0.07, 0.44 + k * 0.38, 0.13 + k * 0.39)
    } else {
        let k = (x - 0.82) * (1.0 / 0.18);
        (0.99 + k * 0.01, 0.82 + k * 0.16, 0.52 + k * 0.40)
    }
}

/// Bake ONE frame (`0..12`) of a gritty, domain-warped WARNO / Brigador / D.O.R.F. 96x96 HE detonation!
fn build_pixel_explosion_frame(frame: usize) -> Sprite {
    const BAYER4: [f32; 16] = [
        0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
    ];
    let luts = fx_pow_luts();
    let w = 96usize;
    let h = 96usize;
    let mut pixels = vec![0u32; w * h];
    let t = (frame as f32) * (1.0 / 11.0);
    let base_seed = 947u32;

    let mut lobes: Vec<BlastLobe> = Vec::with_capacity(20);
    let expand = 0.28 + t.powf(0.46) * 0.64;
    let rise = t.powf(0.75) * 0.48;
    let core_y = -0.10 - rise * 0.68;

    let mut push_lobe = |cx: f32, cy: f32, rad: f32, heat_w: f32| {
        let r2 = rad * rad;
        lobes.push(BlastLobe { cx, cy, rad, r2, inv_r2: 1.0 / r2, heat_w });
    };

    let base_spread = 0.14 + t.powf(0.52) * 0.34;
    for k in 0..7usize {
        let frac = (k as f32) / 6.0 - 0.5;
        let jx = (smoke_hash2(k as i32, 1, 41) - 0.5) * 0.10;
        let jy = (smoke_hash2(k as i32, 2, 67) - 0.5) * 0.07;
        let sx = frac * base_spread * 2.1 + jx;
        let sy = 0.02 + jy - (1.0 - frac.abs() * 2.0) * 0.06;
        let rad = (0.14 + (1.0 - frac.abs()) * 0.08) * (0.65 + t.powf(0.5) * 0.52);
        let hw = (0.65 - frac.abs() * 0.95).clamp(0.12, 0.72);
        push_lobe(sx, sy, rad, hw);
    }

    let col_r = 0.22 + expand * 0.20;
    push_lobe(0.00, core_y + 0.05, col_r * 0.96, 1.00);
    push_lobe(-0.07 * expand, core_y - 0.11 - rise * 0.22, col_r * 0.88, 0.92);
    push_lobe(0.08 * expand, core_y - 0.06 - rise * 0.15, col_r * 0.84, 0.88);
    push_lobe(-0.02, core_y - 0.24 - rise * 0.36, col_r * 0.76, 0.72);

    for k in 0..8usize {
        let a = (k as f32) * (TAU / 8.0) + 0.35 + (smoke_hash2(k as i32, 9, 131) - 0.5) * 0.32;
        let d_mul = 0.14 + smoke_hash2(k as i32, 4, 73) * 0.18;
        let dist = d_mul * (0.55 + expand * 1.25);
        let ox = a.cos() * dist * 1.08;
        let oy = core_y - 0.08 - rise * 0.20 + a.sin() * dist * 0.76;
        let rad = (0.15 + smoke_hash2(k as i32, 5, 97) * 0.09) * (0.62 + expand * 0.65);
        let hw = 0.36 + (1.0 - (oy - core_y).abs().min(0.6)) * 0.18;
        push_lobe(ox, oy, rad, hw.clamp(0.14, 0.55));
    }

    let warp_amp = 0.18 + t * 0.16;
    let max_warp = warp_amp * 0.55;
    let mut u_min = 1e6f32;
    let mut u_max = -1e6f32;
    let mut v_min = 1e6f32;
    let mut v_max = -1e6f32;
    for l in &lobes {
        u_min = u_min.min(l.cx - l.rad - max_warp);
        u_max = u_max.max(l.cx + l.rad + max_warp);
        v_min = v_min.min(l.cy - l.rad - max_warp);
        v_max = v_max.max(l.cy + l.rad + max_warp);
    }

    // Precompute plume field ONCE on padded 100x100 grid -> 5x fewer `blast_plume_field` calls!
    const PAD: usize = 2;
    const GW: usize = 96 + PAD * 2;
    const GH: usize = 96 + PAD * 2;
    let mut zc_grid = vec![0.0f32; GW * GH];
    let mut crev_grid = vec![0.0f32; GW * GH];
    let mut lheat_grid = vec![0.0f32; GW * GH];

    let inv_48 = 1.0 / 48.0;
    for gy in 0..GH {
        let py_i = gy as i32 - PAD as i32;
        let v = (py_i as f32 - 68.0) * inv_48;
        if v < v_min || v > v_max { continue; }
        let g_row = gy * GW;
        for gx in 0..GW {
            let px_i = gx as i32 - PAD as i32;
            let u = (px_i as f32 - 48.0) * inv_48;
            if u < u_min || u > u_max { continue; }
            let (zc, cr, lh) = blast_plume_field(u, v, &lobes, warp_amp, t, base_seed);
            let gi = g_row + gx;
            zc_grid[gi] = zc;
            crev_grid[gi] = cr;
            lheat_grid[gi] = lh;
        }
    }

    let (lx, ly, lz) = (-0.54f32, -0.56f32, 0.62f32);
    let ring_r = 0.22 + t.powf(0.55) * 0.74;
    let ring_w = 0.042 * (1.0 - t * 0.60);
    let inv_ring_w = 1.0 / ring_w.max(1e-5);
    let heat_time = (1.0 - t * 1.18).clamp(0.0, 1.0).powf(0.92);
    let core_rad = 0.34 + expand * 0.46;
    let inv_core_rad = 1.0 / core_rad;
    let fade_end = if frame >= 8 { 1.0 - ((frame - 7) as f32) * 0.14 } else { 1.0 };
    // e = 0.036, 1px = 1/48 = 0.020833 -> e/1px = 1.728 -> 0.272*d1 + 0.728*d2
    let inv_2e = 1.0 / (2.0 * 0.036);
    let late_erode_t = (t - 0.55).max(0.0);
    let ej_scale = 0.62 + (frame as f32) * 0.28;
    let ej_max_d = 0.72 * ej_scale;

    for py in 0..h {
        let v = (py as f32 - 68.0) * inv_48;
        let dc_v = v - core_y;
        let dc_v2 = dc_v * dc_v;
        let v_iso2 = (v * 1.95) * (v * 1.95);
        let top_lit = (0.56 - (v + rise * 0.4) * 0.32).clamp(0.14, 1.0);
        let dust_mix = ((v + 0.22) * 2.2).clamp(0.0, 1.0) * (1.0 - t * 0.45);
        let under_v = ((v - core_y + 0.16).max(0.0) * 1.15).clamp(0.0, 1.0);
        let g_row = (py + PAD) * GW;
        let p_row = py * w;
        let bayer_row = (py & 3) * 4;

        for px in 0..w {
            let u = (px as f32 - 48.0) * inv_48;
            let gx_i = px + PAD;
            let zc = zc_grid[g_row + gx_i];

            // Fast skip completely empty pixels when outside ring & ejecta!
            if zc <= 0.02 && frame > 3 {
                continue;
            }

            let bayer = (BAYER4[bayer_row + (px & 3)] * (1.0 / 16.0) - 0.5) * 0.068;

            let mut ring_col = 0u32;
            let mut ring_a = 0u32;
            if frame <= 3 && zc < 0.028 {
                let r_iso = (u * u + v_iso2).sqrt();
                let d_ring = (r_iso - ring_r).abs();
                if d_ring < ring_w {
                    let s = 1.0 - d_ring * inv_ring_w;
                    let fade = 1.0 - (frame as f32) * 0.25;
                    let n_ring = smoke_vnoise(u * 14.0 + 3.0, v * 14.0, base_seed + 5);
                    ring_a = (s * fade * (0.55 + n_ring * 0.45) * 195.0) as u32;
                    ring_col = if frame == 0 { 0xf5e2c6 } else { 0xb59c84 };
                }
            }

            let mut ejecta_px = 0u32;
            if frame <= 2 && zc < 0.028 {
                let dv_ej = v - 0.02;
                let dist2 = u * u + dv_ej * dv_ej;
                if dist2 > 0.04 * 0.04 && dist2 < ej_max_d * ej_max_d {
                    const JETS: [(f32, f32, f32); 7] = [
                        (-1.57, 0.72, 0.095),
                        (-2.06, 0.64, 0.082),
                        (-1.08, 0.62, 0.082),
                        (-2.48, 0.54, 0.070),
                        (-0.66, 0.52, 0.070),
                        (-2.86, 0.46, 0.055),
                        (-0.28, 0.46, 0.055),
                    ];
                    let ang = dv_ej.atan2(u);
                    let dist = dist2.sqrt();
                    for (ji, &(jang, jlen, jw)) in JETS.iter().enumerate() {
                        let max_d = jlen * ej_scale;
                        if dist < max_d {
                            let mut da = (ang - jang).abs();
                            if da > std::f32::consts::PI { da = TAU - da; }
                            let frac = dist / max_d;
                            let cone_w = jw * (1.0 - frac * 0.78);
                            if da * dist < cone_w * 1.45 {
                                let jn = blast_fbm4(u * 10.0 + ji as f32 * 4.3, v * 10.0 + t * 4.0, base_seed + 31);
                                if da * dist < cone_w * (0.48 + jn * 0.95) {
                                    let fade_f = 1.0 - (frame as f32) * 0.28;
                                    let hot_tip = (1.0 - frac) * (1.0 - (frame as f32) * 0.32);
                                    let a = ((1.0 - frac * 0.72) * fade_f * 238.0) as u32;
                                    let col = if hot_tip > 0.62 {
                                        0xfff2dc
                                    } else if hot_tip > 0.36 {
                                        0xd96b27
                                    } else if hot_tip > 0.20 {
                                        0x6b2010
                                    } else if jn > 0.55 {
                                        0x3b3533
                                    } else {
                                        0x1b1818
                                    };
                                    if a >= 18 {
                                        ejecta_px = (a << 24) | col;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if zc > 0.02 {
                let erode_cut = if late_erode_t > 0.0 {
                    let erode_noise = blast_fbm4(u * 5.2 - 1.7, v * 5.2 + t * 2.5, base_seed + 151);
                    0.02 + late_erode_t * (0.28 + (1.0 - erode_noise) * 0.30)
                } else {
                    0.02
                };

                if zc > erode_cut {
                    let crevice = crev_grid[g_row + gx_i];
                    let lobe_heat = lheat_grid[g_row + gx_i];
                    let zx1 = 0.272 * zc_grid[g_row + gx_i + 1] + 0.728 * zc_grid[g_row + gx_i + 2];
                    let zx0 = 0.272 * zc_grid[g_row + gx_i - 1] + 0.728 * zc_grid[g_row + gx_i - 2];
                    let zy1 = 0.272 * zc_grid[g_row + GW + gx_i] + 0.728 * zc_grid[g_row + 2 * GW + gx_i];
                    let zy0 = 0.272 * zc_grid[g_row - GW + gx_i] + 0.728 * zc_grid[g_row - 2 * GW + gx_i];
                    let gx = (zx1 - zx0) * inv_2e;
                    let gy = (zy1 - zy0) * inv_2e;
                    let inv_nl = 1.0 / (gx * gx + gy * gy + 1.0).sqrt();
                    let (nx, ny, nz) = (-gx * inv_nl, -gy * inv_nl, inv_nl);

                    let ndl_ext = (nx * lx + ny * ly + nz * lz).clamp(0.0, 1.0);
                    let r_core2 = u * u + dc_v2;
                    let r_core = r_core2.sqrt();
                    let inv_clen = 1.0 / (r_core2 + 0.03).sqrt();
                    let ndl_core = (nx * (-u * inv_clen) + ny * (-dc_v * inv_clen) + 0.32 * (1.0 - nz)).clamp(0.0, 1.0);
                    let fbm_crack = blast_fbm4(u * 7.2 + 3.4, v * 7.2 + t * 3.8, base_seed + 19);

                    let smoke_val = ((ndl_ext * 0.68 + 0.20) * top_lit + (fbm_crack - 0.5) * 0.22 + bayer).clamp(0.0, 1.0);
                    let sq = ((smoke_val * 8.0 + 0.5) as i32 as f32) * 0.125;
                    let sr_base = (0.07 + sq * 0.30) * (1.0 - dust_mix) + (0.14 + sq * 0.31) * dust_mix;
                    let sg_base = (0.07 + sq * 0.29) * (1.0 - dust_mix) + (0.12 + sq * 0.27) * dust_mix;
                    let sb_base = (0.08 + sq * 0.31) * (1.0 - dust_mix) + (0.11 + sq * 0.24) * dust_mix;

                    let radial = (1.0 - r_core * inv_core_rad).clamp(0.0, 1.0);
                    let turb_fire = (fbm_crack - 0.34) * 0.68 + crevice * 0.34;
                    let temp = ((radial * (0.45 + lobe_heat * 0.55) + turb_fire * radial * 0.72)
                        * (0.10 + heat_time * 1.28)
                        + bayer * 0.55)
                        .clamp(0.0, 1.0);

                    let under_bounce = under_v * (1.0 - sq * 0.55);
                    let glow_amp = (ndl_core * radial * 0.85 + under_bounce * 0.38) * heat_time;
                    let sr = (sr_base + glow_amp * 0.72).clamp(0.0, 1.0);
                    let sg = (sg_base + glow_amp * 0.25).clamp(0.0, 1.0);
                    let sb = (sb_base + glow_amp * 0.05).clamp(0.0, 1.0);

                    let fire_mix = ((temp - 0.24) * (1.0 / 0.32)).clamp(0.0, 1.0);
                    let (fr, fg, fb) = blackbody_fire_rgb(temp);
                    let fire_3d = (0.72 + ndl_core * 0.18 + (fbm_crack - 0.4) * 0.22 + nz * 0.12).clamp(0.55, 1.12);
                    let r = (sr * (1.0 - fire_mix) + (fr * fire_3d) * fire_mix).clamp(0.0, 1.0);
                    let g = (sg * (1.0 - fire_mix) + (fg * fire_3d) * fire_mix).clamp(0.0, 1.0);
                    let b = (sb * (1.0 - fire_mix) + (fb * fire_3d) * fire_mix).clamp(0.0, 1.0);

                    let alpha_f = lut_pow(&luts.p058, ((zc - erode_cut) * 5.8).clamp(0.0, 1.0)) * fade_end;
                    let a = ((alpha_f * 252.0 + 0.5) as u32).min(252);
                    if a >= 10 {
                        let ri = (r * 255.0) as u32;
                        let gi = (g * 255.0) as u32;
                        let bi = (b * 255.0) as u32;
                        pixels[p_row + px] = (a << 24) | (ri << 16) | (gi << 8) | bi;
                        continue;
                    }
                }
            }

            if ejecta_px != 0 {
                pixels[p_row + px] = ejecta_px;
            } else if ring_a >= 12 {
                pixels[p_row + px] = (ring_a << 24) | ring_col;
            }
        }
    }

    if frame <= 1 {
        let f_rad = if frame == 0 { 22.0f32 } else { 15.0f32 };
        let f_pow = if frame == 0 { 1.0f32 } else { 0.62f32 };
        for py in 38..84 {
            let dy = (py as f32) - 61.0;
            for px in 24..72 {
                let dx = (px as f32) - 48.0;
                let d = (dx * dx + (dy * 1.15) * (dy * 1.15)).sqrt();
                if d > f_rad * 1.35 { continue; }
                let ang = dy.atan2(dx);
                let jitter = (smoke_vnoise(ang * 3.0 + 2.0, (frame as f32) * 2.0, base_seed + 199) - 0.45) * 0.45;
                let r_eff = f_rad * (0.85 + jitter);
                if d < r_eff {
                    let s = ((1.0 - d / r_eff).powf(1.35)) * f_pow;
                    let a = (s * 255.0) as u32;
                    if a > 28 {
                        let col = if s > 0.65 { 0xfff8ec } else if s > 0.35 { 0xfad29e } else { 0xc95e22 };
                        let cur = pixels[py * w + px];
                        let ca = cur >> 24;
                        let na = ca.max(a);
                        let mix = a.min(255);
                        let inv = 256 - mix;
                        let r = ((((cur >> 16) & 0xff) * inv + ((col >> 16) & 0xff) * mix) >> 8).min(255);
                        let g = ((((cur >> 8) & 0xff) * inv + ((col >> 8) & 0xff) * mix) >> 8).min(255);
                        let b = (((cur & 0xff) * inv + (col & 0xff) * mix) >> 8).min(255);
                        pixels[py * w + px] = (na << 24) | (r << 16) | (g << 8) | b;
                    }
                }
            }
        }
    }

    if frame <= 8 {
        let ft = ((frame as f32) + 0.5) / 8.5;
        for k in 0..18usize {
            let a = (k as f32) * (TAU / 18.0) + 0.14 + smoke_hash2(k as i32, 3, 521) * 0.28;
            let spd = 20.0 + smoke_hash2(k as i32, 11, 503) * 28.0;
            let sx = 48.0 + a.cos() * spd * ft;
            let sy = 64.0 + a.sin() * spd * ft * 0.52 - (ft * 38.0 - ft * ft * 36.0);
            let ix = sx.round() as i32;
            let iy = sy.round() as i32;
            if ix >= 2 && ix < (w as i32 - 2) && iy >= 2 && iy < (h as i32 - 2) {
                let is_dark_chunk = (k % 3) == 0;
                let col = if is_dark_chunk {
                    0x171414
                } else if frame <= 2 {
                    0xffebd2
                } else if frame <= 5 {
                    0xd96b27
                } else {
                    0x802410
                };
                let a_px = ((1.0 - ft * 0.62) * 245.0) as u32;
                pixels[(iy as usize) * w + (ix as usize)] = (a_px << 24) | col;
                if is_dark_chunk {
                    pixels[(iy as usize) * w + ((ix + 1) as usize)] = ((a_px * 210 / 255) << 24) | 0x2b2524;
                } else if frame <= 5 {
                    let tx = (ix as f32 - a.cos() * 2.0).round() as i32;
                    let ty = (iy as f32 - a.sin() * 1.1 + 1.3).round() as i32;
                    if tx >= 1 && tx < (w as i32 - 1) && ty >= 1 && ty < (h as i32 - 1) {
                        pixels[(ty as usize) * w + (tx as usize)] = ((a_px * 145 / 255) << 24) | 0xaa3c12;
                    }
                }
            }
        }
    }

    Sprite::new(w, h, 48, 68, pixels)
}

#[inline(always)]
fn in_smoke_scatter_rgb(val: f32) -> (f32, f32, f32) {
    let x = val.clamp(0.0, 1.0);
    if x < 0.24 {
        let k = x * (1.0 / 0.24);
        (0.22 + k * 0.38, 0.08 + k * 0.06, 0.09 - k * 0.02)
    } else if x < 0.52 {
        let k = (x - 0.24) * (1.0 / 0.28);
        (0.60 + k * 0.34, 0.14 + k * 0.28, 0.07 + k * 0.04)
    } else if x < 0.80 {
        let k = (x - 0.52) * (1.0 / 0.28);
        (0.94 + k * 0.05, 0.42 + k * 0.34, 0.11 + k * 0.27)
    } else {
        let k = (x - 0.80) * 5.0;
        (0.99 + k * 0.01, 0.76 + k * 0.14, 0.38 + k * 0.28)
    }
}

/// Bake ONE frame (`0..12`) of a dedicated 112x112 **IN-SMOKE** subsurface-scattering blast (`anchor: 56, 66`)!
fn build_in_smoke_explosion_frame(frame: usize) -> Sprite {
    const BAYER4: [f32; 16] = [
        0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
    ];
    let luts = fx_pow_luts();
    let w = 112usize;
    let h = 112usize;
    let mut pixels = vec![0u32; w * h];
    let t = (frame as f32) * (1.0 / 11.0);
    let base_seed = 1621u32;

    let core_v = -0.05 - t.powf(0.72) * 0.22;
    let glow_rad = 0.58 + t.powf(0.42) * 0.38;
    let inv_glow_rad = 1.0 / glow_rad;
    let pr_r = 0.22 + t.powf(0.55) * 0.66;
    let pr_w = 0.15 + t * 0.10;
    let inv_pr_w = 1.0 / pr_w;
    let flash_t = (1.0 - t * 1.02).clamp(0.0, 1.0).powf(1.05);
    let ring_life = (1.0 - ((t - 0.12).max(0.0) * (1.0 / 0.88))).clamp(0.0, 1.0);
    let late_fade = if frame >= 8 { 1.0 - ((frame - 7) as f32) * 0.17 } else { 1.0 };
    let gr_r = 0.24 + (frame as f32) * 0.14;
    let gr_w = 0.085 * (1.0 - (frame as f32) * 0.12);
    let inv_gr_w = 1.0 / gr_w;
    let inv_eddy_r = 1.0 / (0.64 + t * 0.30);
    let eddy_cut = 0.46 + ((t - 0.58).max(0.0)) * 0.44;
    let inv_eddy_span = 1.0 / (1.0 - eddy_cut + 0.01);
    let inv_56 = 1.0 / 56.0;
    let inv_097 = 1.0 / 0.97;

    for py in 0..h {
        let v = (py as f32 - 66.0) * inv_56;
        let dv = v - core_v;
        let dv108_2 = (dv * 1.08) * (dv * 1.08);
        if dv108_2 > 0.99 * 0.99 { continue; }
        let dv2 = dv * dv;
        let v_iso2 = ((v + 0.04) * 1.85) * ((v + 0.04) * 1.85);
        let p_row = py * w;
        let bayer_row = (py & 3) * 4;

        for px in 0..w {
            let u = (px as f32 - 56.0) * inv_56;
            let r_core2 = u * u + dv108_2;
            if r_core2 > 0.99 * 0.99 { continue; }
            let r_core = r_core2.sqrt();

            let bayer = (BAYER4[bayer_row + (px & 3)] * (1.0 / 16.0) - 0.5) * 0.058;

            // Exact rotation identity eliminating `atan2f`, `sinf` & `cosf`!
            let theta = t * 1.35 - r_core * 1.45;
            let t2 = theta * theta;
            let s_th = theta * (1.0 - t2 * (0.166_666_67 - t2 * 0.008_333_33));
            let c_th = 1.0 - t2 * (0.5 - t2 * (0.041_666_67 - t2 * 0.001_388_89));
            let r_e = (u * u + dv2).sqrt().max(1e-6);
            let sc = r_core / r_e;
            let sw_u = (u * c_th - dv * s_th) * sc;
            let sw_v = (u * s_th + dv * c_th) * sc;

            let wx = (blast_fbm4(u * 2.7 + 2.3, v * 2.7 + t * 1.8, base_seed + 11) - 0.5) * 0.26;
            let wy = (blast_fbm4(u * 2.7 - 4.1, v * 2.7 + t * 1.8 + 3.7, base_seed + 43) - 0.5) * 0.26;
            let cloud_dens = blast_fbm4((u + wx) * 3.4 + 5.5, (v + wy) * 3.4 + t * 2.1, base_seed + 79);
            let fine_wisp = blast_fbm4((sw_u + wx) * 5.8 - 2.1, (sw_v + wy) * 5.8 + t * 2.9, base_seed + 131);

            let rn = (r_core * inv_glow_rad).clamp(0.0, 1.0);
            let rad_bell = lut_pow(&luts.p190, 1.0 - rn * rn);
            let transmit = (1.24 - cloud_dens * 0.68).clamp(0.42, 1.15);
            let scatter_temp = (rad_bell * (0.64 + fine_wisp * 0.36) * transmit * (0.12 + flash_t * 1.14) + bayer * 0.55)
                .clamp(0.0, 1.0);
            let (mut r, mut g, mut b) = in_smoke_scatter_rgb(scatter_temp);

            let mut alpha_f = lut_pow(&luts.p078, rad_bell) * (0.48 + cloud_dens * 0.52) * (0.24 + flash_t * 0.72) * 0.86;

            let warped_r = r_core + (cloud_dens - 0.5) * 0.19 + (fine_wisp - 0.5) * 0.10;
            let d_ring = (warped_r - pr_r).abs();
            if d_ring < pr_w && ring_life > 0.02 {
                let rr_n = r_core * inv_097;
                let rr2 = rr_n * rr_n;
                let ring_s = lut_pow(&luts.p120, 1.0 - d_ring * inv_pr_w)
                    * (0.42 + cloud_dens * 0.68)
                    * ring_life
                    * (1.0 - rr2 * rr2).max(0.0);
                let inner_lit = if warped_r < pr_r {
                    ((pr_r - warped_r) * inv_pr_w).clamp(0.0, 1.0) * flash_t
                } else {
                    0.0
                };
                let soot_r = 0.09 + fine_wisp * 0.08 + inner_lit * 0.74;
                let soot_g = 0.08 + fine_wisp * 0.07 + inner_lit * 0.28;
                let soot_b = 0.10 + fine_wisp * 0.08 + inner_lit * 0.07;

                let soot_w = (ring_s * (0.42 + t * 0.52)).clamp(0.0, 0.86);
                let inv_sw = 1.0 - soot_w;
                r = r * inv_sw + soot_r * soot_w;
                g = g * inv_sw + soot_g * soot_w;
                b = b * inv_sw + soot_b * soot_w;
                alpha_f = alpha_f.max(ring_s * (0.64 + (1.0 - t) * 0.24));
            }

            if frame <= 4 {
                let r_iso = (u * u + v_iso2).sqrt();
                let dg = (r_iso - gr_r + (fine_wisp - 0.5) * 0.07).abs();
                if dg < gr_w {
                    let gs = (1.0 - dg * inv_gr_w) * (1.0 - (frame as f32) * 0.18) * (0.55 + cloud_dens * 0.45);
                    let gw = (gs * 0.60).clamp(0.0, 0.60);
                    let inv_gw = 1.0 - gw;
                    r = r * inv_gw + 0.96 * gw;
                    g = g * inv_gw + 0.46 * gw;
                    b = b * inv_gw + 0.14 * gw;
                    alpha_f = alpha_f.max(gs * 0.70);
                }
            }

            if frame >= 3 && fine_wisp > eddy_cut {
                let re = r_core * inv_eddy_r;
                let env_in = (1.0 - re * re).max(0.0);
                if env_in > 0.05 {
                    let eddy_env = lut_pow(&luts.p095, env_in);
                    if eddy_env > 0.05 {
                        let es = ((fine_wisp - eddy_cut) * inv_eddy_span).clamp(0.0, 1.0) * eddy_env;
                        let sw_mix = (es * 0.72).clamp(0.0, 0.72);
                        let inv_sm = 1.0 - sw_mix;
                        let ember_rim = (1.0 - es) * flash_t * 0.65;
                        r = r * inv_sm + (0.09 + ember_rim * 0.72) * sw_mix;
                        g = g * inv_sm + (0.08 + ember_rim * 0.22) * sw_mix;
                        b = b * inv_sm + (0.10 + ember_rim * 0.05) * sw_mix;
                        alpha_f = alpha_f.max(es * 0.78);
                    }
                }
            }

            let a = ((alpha_f * late_fade * 246.0 + 0.5) as u32).min(246);
            if a < 7 { continue; }
            let b45 = bayer * 0.45;
            let q_r = (((r + b45).clamp(0.0, 1.0) * 14.0 + 0.5) as i32 as f32) * (1.0 / 14.0);
            let q_g = (((g + b45).clamp(0.0, 1.0) * 14.0 + 0.5) as i32 as f32) * (1.0 / 14.0);
            let q_b = (((b + b45).clamp(0.0, 1.0) * 14.0 + 0.5) as i32 as f32) * (1.0 / 14.0);
            let ri = (q_r.min(1.0) * 255.0) as u32;
            let gi = (q_g.min(1.0) * 255.0) as u32;
            let bi = (q_b.min(1.0) * 255.0) as u32;
            pixels[p_row + px] = (a << 24) | (ri << 16) | (gi << 8) | bi;
        }
    }

    if frame <= 10 {
        let ft = ((frame as f32) + 0.45) / 10.5;
        let ft_pow = ft.powf(0.82);
        for k in 0..26usize {
            let a = (k as f32) * (TAU / 26.0) + 0.21 + smoke_hash2(k as i32, 7, 733) * 0.34;
            let spd = 24.0 + smoke_hash2(k as i32, 13, 619) * 34.0;
            let rise_k = 24.0 + smoke_hash2(k as i32, 19, 809) * 26.0;
            let ca = a.cos();
            let sa = a.sin();
            let sx = 56.0 + ca * spd * ft_pow;
            let sy = 64.0 + sa * spd * ft_pow * 0.62 - (ft * rise_k - ft * ft * (rise_k * 0.85));
            let ix = sx.round() as i32;
            let iy = sy.round() as i32;
            if ix >= 3 && ix < (w as i32 - 3) && iy >= 3 && iy < (h as i32 - 3) {
                let hot_fade = (1.0 - ft * 0.72).clamp(0.18, 1.0);
                let col = if frame <= 2 && (k & 1) == 0 {
                    0xffebd0
                } else if frame <= 5 {
                    0xff9d33
                } else {
                    0xcf3e14
                };
                let sa_px = (hot_fade * 250.0) as u32;
                pixels[(iy as usize) * w + (ix as usize)] = (sa_px << 24) | col;
                if frame <= 7 {
                    for step in 1..=2i32 {
                        let tx = (ix as f32 - ca * (step as f32) * 1.6).round() as i32;
                        let ty = (iy as f32 - sa * (step as f32) * 1.0 + (step as f32) * 0.9).round() as i32;
                        if tx >= 1 && tx < (w as i32 - 1) && ty >= 1 && ty < (h as i32 - 1) {
                            let ta = ((sa_px * if step == 1 { 175 } else { 95 }) >> 8).max(16);
                            let tcol = if step == 1 { 0xd9561c } else { 0x7c1d0e };
                            let cur = pixels[(ty as usize) * w + (tx as usize)];
                            if (cur >> 24) < ta {
                                pixels[(ty as usize) * w + (tx as usize)] = (ta << 24) | tcol;
                            }
                        }
                    }
                }
            }
        }
    }

    Sprite::new(w, h, 56, 66, pixels)
}

/// Convert a 2x hi-res baked vehicle sprite into a charred, blast-breached, slumped burnt-out wreck!
/// Uses `src.row_bounds` to skip transparent margins completely!
fn build_charred_wreck_sprite(src: &Sprite, seed: u32, slump_y: i32, is_turret: bool) -> Sprite {
    let w = src.w;
    let h = src.h;
    let mut pixels = vec![0u32; w * h];
    let tilt_x = if is_turret { if (seed & 1) == 0 { 3 } else { -3 } } else { 0 };
    let cx = (w as i32) / 2;
    let cy = (h as i32) / 2;
    let inv_rx = 1.0 / ((w as f32) * 0.34);
    let inv_ry = 1.0 / ((h as f32) * 0.34);

    for py in 0..h {
        let sy_i = (py as i32) - slump_y;
        if sy_i < 0 || sy_i >= h as i32 { continue; }
        let sy = sy_i as usize;
        let (rx0, rx1) = src.row_bounds[sy];
        if rx0 >= rx1 { continue; }

        let px_min = ((rx0 as i32) + tilt_x).max(0) as usize;
        let px_max = ((rx1 as i32) + tilt_x).min(w as i32) as usize;
        if px_min >= px_max { continue; }

        let dy = (py as i32 - cy) as f32 * inv_ry;
        let dy2 = dy * dy;
        let py_f = (py as f32) * 0.16;
        let src_row = sy * w;
        let dst_row = py * w;

        for px in px_min..px_max {
            let sx = ((px as i32) - tilt_x) as usize;
            let p = src.pixels[src_row + sx];
            if p == 0 { continue; }
            if p == SHADOW_FLAG {
                pixels[src_row + px] = SHADOW_FLAG;
                continue;
            }
            if (p & OPAQUE_FLAG) != OPAQUE_FLAG { continue; }

            let n_scorch = smoke_fbm((px as f32) * 0.16, py_f, seed);
            let dx = (px as i32 - cx) as f32 * inv_rx;
            let d_center = (dx * dx + dy2).sqrt();

            if dy < -0.25 && n_scorch > 0.72 && ((px + py + seed as usize) & 3) == 0 {
                continue;
            }

            let r = ((p >> 16) & 0xff) as f32;
            let g = ((p >> 8) & 0xff) as f32;
            let b = (p & 0xff) as f32;
            let luma = r * 0.299 + g * 0.587 + b * 0.114;

            let (nr, ng, nb) = if luma < 28.0 {
                (10.0, 9.0, 10.0)
            } else {
                let soot = (0.28 + n_scorch * 0.32).clamp(0.18, 0.58);
                let blast_center = (1.0 - d_center * 0.65).clamp(0.0, 1.0);
                let char_l = (luma * soot * (1.0 - blast_center * 0.36)).clamp(14.0, 96.0);
                let rust = if n_scorch > 0.56 { (n_scorch - 0.56) * 58.0 } else { 0.0 };
                let rr = (char_l * 1.08 + rust * 1.15).clamp(12.0, 118.0);
                let gg = (char_l * 0.96 + rust * 0.52).clamp(11.0, 98.0);
                let bb = (char_l * 0.90 + rust * 0.22).clamp(11.0, 92.0);
                (rr, gg, bb)
            };

            let (fr, fg, fb) = if d_center < 0.28 && n_scorch < 0.44 {
                (14u32, 11u32, 11u32)
            } else {
                (nr as u32, ng as u32, nb as u32)
            };
            pixels[dst_row + px] = OPAQUE_FLAG | (fr << 16) | (fg << 8) | fb;
        }
    }

    Sprite::new(w, h, src.anchor_x, src.anchor_y, pixels)
}
