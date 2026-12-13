// ============================================================================
// NEON ORDER (Rust) — Zero-Allocation Fixed-Point Deterministic Simulation
// ============================================================================

use crate::engine::formation::{
    find_clear_formation_slot, plan_building_perimeter_guard, plan_deploy_formation,
    plan_move_formation, plan_oriented_formation,
};
use crate::engine::maps::deploy_max_x;
use crate::engine::math::*;
use crate::engine::pathfinding::{can_step_elevation, is_tile_passable, FlowFieldCache};
use crate::engine::state::SimState;
use crate::engine::types::*;

pub struct Simulation {
    pub cell_head: [i16; GRID_CELLS],
    pub unit_next: [i16; MAX_UNITS],
    pub cell_head_t: [[i16; GRID_CELLS]; 2],
    pub unit_next_t: [i16; MAX_UNITS],
    pub active_units: [u16; MAX_UNITS],
    pub active_count: usize,
    obs_optics: [i32; MAX_UNITS],
    obs_el: [u8; MAX_UNITS],
    last_sim_tick: i32,
    pub flow_cache: FlowFieldCache,

    pub emit_visual_events: bool,
    pub ev_count: usize,
    pub events: [VisualEvent; MAX_EVENTS],
    pub enable_red_ai: bool,

    // Deterministic non-SimState AI command-rate telemetry (zero SimState bloat!)
    pub last_ai_cmds_issued: [u16; 2],
    pub total_ai_cmds_issued: [u32; 2],
}

// Precomputed 40-bit reciprocals for exact truncating division by d in 1..=28 (zero `idiv` in subtile raycast!)
const RECIP40_STEP: [u64; 29] = {
    let mut lut = [0u64; 29];
    let mut d = 1usize;
    while d <= 28 {
        lut[d] = ((1u64 << 40) + (d as u64) - 1) / (d as u64);
        d += 1;
    }
    lut
};

#[inline(always)]
fn div_step_exact(v: i32, d: usize) -> i32 {
    let m = RECIP40_STEP[d];
    if v >= 0 {
        (((v as u64) * m) >> 40) as i32
    } else {
        -(((((-v) as u64) * m) >> 40) as i32)
    }
}

// Maps (dx + 1) + (dy + 1) * 3 for dx,dy in -1..=+1 to NavGrid::adj_mask bit!
const DELTA_TO_ADJ_BIT: [u8; 9] = [
    1 << 7, // (-1, -1) NW
    1 << 3, // ( 0, -1) N
    1 << 6, // (+1, -1) NE
    1 << 1, // (-1,  0) W
    0,      // ( 0,  0)
    1 << 0, // (+1,  0) E
    1 << 5, // (-1, +1) SW
    1 << 2, // ( 0, +1) S
    1 << 4, // (+1, +1) SE
];

impl Simulation {
    pub fn new() -> Self {
        Self {
            cell_head: [-1; GRID_CELLS],
            unit_next: [-1; MAX_UNITS],
            cell_head_t: [[-1; GRID_CELLS]; 2],
            unit_next_t: [-1; MAX_UNITS],
            active_units: [0; MAX_UNITS],
            active_count: 0,
            obs_optics: [0; MAX_UNITS],
            obs_el: [0; MAX_UNITS],
            last_sim_tick: -1,
            flow_cache: FlowFieldCache::new(),
            emit_visual_events: true,
            ev_count: 0,
            events: [VisualEvent::default(); MAX_EVENTS],
            enable_red_ai: true,
            last_ai_cmds_issued: [0; 2],
            total_ai_cmds_issued: [0; 2],
        }
    }

    #[inline]
    fn push_event(&mut self, kind: u8, team: u8, x0: i32, y0: i32, x1: i32, y1: i32, val: i16, text: &'static str) {
        if !self.emit_visual_events || self.ev_count >= MAX_EVENTS {
            return;
        }
        self.events[self.ev_count] = VisualEvent {
            kind, team, x0: x0 as i16, y0: y0 as i16, x1: x1 as i16, y1: y1 as i16, val, text,
        };
        self.ev_count += 1;
    }

    /// Building story tier if unit `u` is currently garrisoned in a standing building (0..=3).
    #[inline]
    pub fn unit_garrison_stories(s: &SimState, u: usize) -> usize {
        if u < MAX_UNITS && s.u_state[u] == STATE_GARRISONED && s.u_garrison_bldg[u] >= 0 {
            let b = s.u_garrison_bldg[u] as usize;
            if b < MAX_BUILDINGS && s.b_active[b] != 0 {
                return (s.b_stories[b] as usize).min(3);
            }
        }
        0
    }

    /// Full 3D optical elevation of unit `u`: terrain datum (0..2) + garrisoned building stories (0..3)!
    #[inline]
    pub fn unit_optical_elev(s: &SimState, u: usize) -> u8 {
        let tx = ((s.u_x[u] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let ty = ((s.u_y[u] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let base = s.tile_elev[ty * MAP_W + tx];
        base.saturating_add(Self::unit_garrison_stories(s, u) as u8)
    }

    /// Effective weapon range in world px, combining:
    ///   - Building height story bonus (+12% Low 1-2F, +24% Mid 3-4F, +38% Tall Spire 5F+!)
    ///   - True 4-tier 3D terrain elevation scaling (+12% 1-tier downhill, +22% 2+ tiers downhill,
    ///     -6% firing uphill, -12% firing steeply uphill out of sunken valleys onto summits!)
    #[inline]
    pub fn unit_effective_range_px(s: &SimState, u: usize, target_terrain_elev: u8) -> i32 {
        let def = &UNIT_DEFS[s.u_type[u] as usize];
        if def.range_px <= 0 { return 0; }
        if def.is_air { return def.range_px; }

        let stories = Self::unit_garrison_stories(s, u);
        let mut rng = (def.range_px * BLDG_RANGE_PCT[stories]) / 100;

        let tx = ((s.u_x[u] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let ty = ((s.u_y[u] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let cur_elev = s.tile_elev[ty * MAP_W + tx] as i32;
        let ediff = cur_elev - (target_terrain_elev as i32);
        let elev_pct = if ediff >= 2 {
            122
        } else if ediff == 1 {
            112
        } else if ediff == -1 {
            94
        } else if ediff <= -2 {
            88
        } else {
            100
        };
        rng = (rng * elev_pct) / 100;
        rng
    }

    /// Effective optical strength of unit `u` (matching `update_spotting`: faction + building + hilltop vantage + EW jam).
    #[inline]
    pub fn unit_effective_optics(s: &SimState, u: usize) -> i32 {
        let def = &UNIT_DEFS[s.u_type[u] as usize];
        let fac = &FACTIONS[(s.u_team[u] as usize) & 1];
        let stories = Self::unit_garrison_stories(s, u);
        let mut optics = (def.optics * fac.optics_bonus_pct) / 100;
        if stories > 0 {
            optics = (optics * BLDG_OPTICS_PCT[stories]) / 100;
        }
        if !def.is_air {
            let tx = ((s.u_x[u] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
            let ty = ((s.u_y[u] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
            match s.tile_elev[ty * MAP_W + tx] {
                0 => optics = (optics * 92) / 100,
                2 => optics = (optics * 112) / 100,
                e if e >= 3 => optics = (optics * 124) / 100,
                _ => {}
            }
        }
        if (s.u_order_flags[u] & FLAG_JAMMED) != 0 {
            optics = (optics - 1519).max(900);
        }
        optics
    }

    /// Tactical optical Field-of-View / Fog-of-War vision radius in world px (155..620 px).
    /// Scaled directly to WARNO's optics hierarchy (`SUP 167 < MCH 260 < BRC/IFV 334 < SNP 520-620 < UAV 580`)
    /// so heavy Striders visibly need Recon Drones & Spotters to unlock max-range firing!
    #[inline]
    pub fn unit_vision_radius_px(s: &SimState, u: usize) -> i32 {
        let optics = Self::unit_effective_optics(s, u);
        let def = &UNIT_DEFS[s.u_type[u] as usize];
        let base = (optics * 10) / 100;
        let max_cap = if def.is_air { 580 } else if Self::unit_garrison_stories(s, u) >= 3 { 620 } else { 520 };
        base.clamp(155, max_cap)
    }

    /// Distance in world px at which unit `u` detects covered infantry in forests/buildings (WARNO Golden Optics Law!).
    #[inline]
    pub fn unit_cover_spot_radius_px(s: &SimState, u: usize) -> i32 {
        let optics = Self::unit_effective_optics(s, u);
        ((optics * 22) / 600).clamp(36, 480)
    }

    /// Fast O(R) single-pass 3D LOS raymarch (buildings, elevation cliffs, dense forests & active smoke!).
    /// Returns exact unobstructed distance in world px (`0..=max_dist_px`).
    pub fn cast_los_ray_px(
        s: &SimState,
        ox_px: i32,
        oy_px: i32,
        obs_el: u8,
        obs_bldg: i16,
        is_air_obs: bool,
        cos_a: i32,
        sin_a: i32,
        max_dist_px: i32,
    ) -> i32 {
        if max_dist_px <= 0 { return 0; }
        let start_tx = (ox_px / TILE_PX).clamp(0, MAP_W as i32 - 1);
        let start_ty = (oy_px / TILE_PX).clamp(0, MAP_H as i32 - 1);
        let mut last_tx = start_tx;
        let mut last_ty = start_ty;
        let mut d = 8i32;
        while d <= max_dist_px {
            let px = ox_px + ((cos_a * d) >> 8);
            let py = oy_px + ((sin_a * d) >> 8);
            if px < 0 || px >= WORLD_W_PX || py < 0 || py >= WORLD_H_PX {
                return (d - 8).max(0);
            }
            if !is_air_obs {
                let tx = px / TILE_PX;
                let ty = py / TILE_PX;
                if tx != last_tx || ty != last_ty {
                    last_tx = tx;
                    last_ty = ty;
                    let idx = (ty as usize) * MAP_W + (tx as usize);
                    let tb = s.tile_bldg[idx];
                    let own_bldg = tb != BLDG_NONE && (tb as i16) == obs_bldg;
                    if !own_bldg {
                        let tt = s.tile_type[idx];
                        let el = s.tile_elev[idx];
                        let tp = &TERRAIN_PROPS[tt as usize];
                        let opt_h = if tt == TERRAIN_BUILDING && tb != BLDG_NONE && (tb as usize) < MAX_BUILDINGS && s.b_active[tb as usize] != 0 {
                            s.b_stories[tb as usize]
                        } else {
                            tp.optical_height
                        };
                        let occ_h = el.saturating_add(opt_h);
                        if occ_h > obs_el || (tp.blocks_vision && occ_h >= obs_el) {
                            return d;
                        }
                    }
                }
            }
            // Active smoke clouds blind optical sightlines cleanly!
            if s.smoke_alive > 0 {
                for k in 0..MAX_SMOKES {
                    if s.s_active[k] == 0 { continue; }
                    let sx = s.s_x[k] >> FP_SHIFT;
                    let sy = s.s_y[k] >> FP_SHIFT;
                    let r = s.s_radius[k] as i32;
                    let dx = px - sx;
                    let dy = py - sy;
                    if dx * dx + dy * dy <= r * r {
                        return d;
                    }
                }
            }
            d += 8;
        }
        max_dist_px
    }

    /// Visual firing altitude in isometric Z pixels (for rooftop tracers & muzzle VFX!)
    #[inline]
    pub fn unit_firing_z_px(s: &SimState, u: usize) -> i16 {
        let tx = ((s.u_x[u] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let ty = ((s.u_y[u] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let el_z = if s.tile_elev[ty * MAP_W + tx] == 0 { -6 } else { 0 };
        let def = &UNIT_DEFS[s.u_type[u] as usize];
        if def.is_air {
            (el_z + 32) as i16
        } else {
            let stories = Self::unit_garrison_stories(s, u);
            if stories > 0 {
                (el_z + BLDG_ROOF_Z_PX[stories]) as i16
            } else if def.id == UTYPE_WALKER {
                (el_z + 20) as i16
            } else {
                (el_z + 9) as i16
            }
        }
    }

    fn rebuild_spatial_grid(&mut self, s: &SimState) {
        self.cell_head.fill(-1);
        self.cell_head_t[0].fill(-1);
        self.cell_head_t[1].fill(-1);
        let mut cnt = 0usize;
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 {
                continue;
            }
            self.active_units[cnt] = i as u16;
            cnt += 1;
            if s.u_state[i] == STATE_EMBARKED {
                continue;
            }
            let cx = ((s.u_x[i] >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1)) as usize;
            let cy = ((s.u_y[i] >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1)) as usize;
            let cell = cy * GRID_W + cx;
            self.unit_next[i] = self.cell_head[cell];
            self.cell_head[cell] = i as i16;
            let t = (s.u_team[i] as usize) & 1;
            self.unit_next_t[i] = self.cell_head_t[t][cell];
            self.cell_head_t[t][cell] = i as i16;
        }
        self.active_count = cnt;
    }

    /// Full 3D Building-Height & Elevation-Aware Integer Bresenham LOS + Smoke occlusion.
    /// Skips tiles belonging to `obs_bldg` and `tgt_bldg` so garrisoned squads freely fire
    /// out of their own building and can be engaged back!
    #[allow(clippy::too_many_arguments)]
    pub fn has_line_of_sight_ext(
        s: &SimState,
        x0_fp: i32,
        y0_fp: i32,
        obs_el: u8,
        obs_bldg: i16,
        x1_fp: i32,
        y1_fp: i32,
        tgt_el: u8,
        tgt_bldg: i16,
        is_air_obs: bool,
        is_air_tgt: bool,
    ) -> bool {
        if !is_air_obs && !is_air_tgt {
            let tx0 = (x0_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1);
            let ty0 = (y0_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1);
            let tx1 = (x1_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1);
            let ty1 = (y1_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1);

            let dx = (tx1 - tx0).abs();
            let dy = (ty1 - ty0).abs();
            let total_steps = dx.max(dy).max(1);
            let sx = if tx0 < tx1 { 1 } else { -1 };
            let sy = if ty0 < ty1 { 1 } else { -1 };
            let mut err = dx - dy;
            let (mut x, mut y) = (tx0, ty0);

            let min_el = obs_el.min(tgt_el);
            let same_el = obs_el == tgt_el;
            let obs_h256 = (obs_el as i32) * 256 + 128;
            let tgt_h256 = (tgt_el as i32) * 256 + 128;
            let delta_h = tgt_h256 - obs_h256;

            for step in 1..=220i32 {
                if x == tx1 && y == ty1 { break; }
                let e2 = err << 1;
                if e2 > -dy { err -= dy; x += sx; }
                if e2 < dx  { err += dx; y += sy; }
                if x == tx1 && y == ty1 { break; }
                let idx = (y as usize) * MAP_W + (x as usize);
                let el = s.tile_elev[idx];
                let tt = s.tile_type[idx];
                // Fast-skip ~88% of map tiles: only DENSE_COVER, BUILDING, WALL have optical_height > 0 or blocks_vision!
                if el <= min_el && tt != TERRAIN_DENSE_COVER && tt != TERRAIN_BUILDING && tt != TERRAIN_WALL {
                    continue;
                }
                let tb = s.tile_bldg[idx];
                // Never self-occlude observer's own garrison building or target's building!
                if tb != BLDG_NONE {
                    let tbi = tb as i16;
                    if tbi == obs_bldg || tbi == tgt_bldg {
                        continue;
                    }
                }
                let tp = &TERRAIN_PROPS[tt as usize];
                let opt_h = if tt == TERRAIN_BUILDING && tb != BLDG_NONE && (tb as usize) < MAX_BUILDINGS && s.b_active[tb as usize] != 0 {
                    s.b_stories[tb as usize]
                } else {
                    tp.optical_height
                };
                if same_el {
                    let occ_el = el.saturating_add(opt_h);
                    if occ_el > obs_el || (tp.blocks_vision && occ_el == obs_el) {
                        return false;
                    }
                } else {
                    // Division-free exact equivalent of `occ_h256 > obs_h256 + (delta_h * st) / total_steps`!
                    let occ_h256 = ((el.saturating_add(opt_h)) as i32) * 256 + if tp.blocks_vision { 192 } else { 0 };
                    let st = step.min(total_steps);
                    let blocked = if delta_h > 0 {
                        occ_h256 > obs_h256 && delta_h * st < (occ_h256 - obs_h256) * total_steps
                    } else {
                        occ_h256 > obs_h256 || (-delta_h) * st >= (obs_h256 - occ_h256 + 1) * total_steps
                    };
                    if blocked {
                        return false;
                    }
                }
            }
        }

        if s.smoke_alive > 0 {
            let ax = (x0_fp >> FP_SHIFT) as i64;
            let ay = (y0_fp >> FP_SHIFT) as i64;
            let bx = (x1_fp >> FP_SHIFT) as i64;
            let by = (y1_fp >> FP_SHIFT) as i64;
            let abx = bx - ax;
            let aby = by - ay;
            let ab_len_sq = abx * abx + aby * aby;
            if ab_len_sq > 0 {
                let min_x = ax.min(bx);
                let max_x = ax.max(bx);
                let min_y = ay.min(by);
                let max_y = ay.max(by);
                let mut seen_smokes = 0i32;
                for k in 0..MAX_SMOKES {
                    if s.s_active[k] == 0 { continue; }
                    seen_smokes += 1;
                    let cx = (s.s_x[k] >> FP_SHIFT) as i64;
                    let cy = (s.s_y[k] >> FP_SHIFT) as i64;
                    let r = s.s_radius[k] as i64;
                    // Fast AABB reject skips 98% of distant smoke clouds before 64-bit dot/div!
                    if cx + r >= min_x && cx - r <= max_x && cy + r >= min_y && cy - r <= max_y {
                        let dot = ((cx - ax) * abx + (cy - ay) * aby).clamp(0, ab_len_sq);
                        let px = ax + (abx * dot) / ab_len_sq;
                        let py = ay + (aby * dot) / ab_len_sq;
                        let ddx = cx - px;
                        let ddy = cy - py;
                        if ddx * ddx + ddy * ddy <= r * r {
                            return false;
                        }
                    }
                    if seen_smokes >= s.smoke_alive {
                        break;
                    }
                }
            }
        }
        true
    }

    /// Standard tile-to-tile 3D Elevation LOS (backwards-compatible wrapper!)
    pub fn has_line_of_sight(s: &SimState, x0_fp: i32, y0_fp: i32, x1_fp: i32, y1_fp: i32, is_air_obs: bool, is_air_tgt: bool) -> bool {
        let tx0 = (x0_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1) as usize;
        let ty0 = (y0_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1) as usize;
        let tx1 = (x1_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1) as usize;
        let ty1 = (y1_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1) as usize;
        let el0 = s.tile_elev[ty0 * MAP_W + tx0];
        let el1 = s.tile_elev[ty1 * MAP_W + tx1];
        Self::has_line_of_sight_ext(s, x0_fp, y0_fp, el0, -1, x1_fp, y1_fp, el1, -1, is_air_obs, is_air_tgt)
    }

    #[inline]
    fn is_in_smoke(s: &SimState, x_fp: i32, y_fp: i32) -> bool {
        if s.smoke_alive == 0 { return false; }
        let px = x_fp >> FP_SHIFT;
        let py = y_fp >> FP_SHIFT;
        for k in 0..MAX_SMOKES {
            if s.s_active[k] == 0 { continue; }
            let dx = px - (s.s_x[k] >> FP_SHIFT);
            let dy = py - (s.s_y[k] >> FP_SHIFT);
            let r = s.s_radius[k] as i32;
            if dx * dx + dy * dy <= r * r { return true; }
        }
        false
    }

    #[inline(always)]
    fn can_traverse_tile(move_class: u8, tile_type: u8) -> bool {
        is_tile_passable(move_class, tile_type)
    }

    #[inline(always)]
    fn can_step_tile(move_class: u8, tt_a: u8, el_a: u8, tt_b: u8, el_b: u8) -> bool {
        if move_class == MOVE_AIR_DRONE { return true; }
        if !is_tile_passable(move_class, tt_b) { return false; }
        if el_a == el_b { return true; }
        let p_class = match move_class {
            MOVE_INFANTRY => 0,
            MOVE_WALKER => 2,
            _ => 1,
        };
        can_step_elevation(p_class, tt_a, el_a, tt_b, el_b)
    }

    #[inline]
    fn is_heavy_slow_terrain(move_class: u8, tt: u8) -> bool {
        match move_class {
            MOVE_INFANTRY => matches!(tt, TERRAIN_FORD | TERRAIN_DENSE_COVER | TERRAIN_RUIN | TERRAIN_WRECK),
            MOVE_WALKER => matches!(tt, TERRAIN_WATER | TERRAIN_FORD | TERRAIN_LIGHT_COVER),
            MOVE_WHEEL => matches!(tt, TERRAIN_FORD | TERRAIN_LIGHT_COVER | TERRAIN_HYDRO_FARM),
            _ => false,
        }
    }

    /// Ultra-fast NavGrid-accelerated Bresenham walkability check (1 bit test per step vs 3 can_step_tile calls!).
    #[inline]
    fn has_clear_walk_line_nav(
        s: &SimState,
        move_class: u8,
        adj_mask: &[u8; MAP_TILES],
        tx0: i32,
        ty0: i32,
        tx1: i32,
        ty1: i32,
        avoid_slow: bool,
    ) -> bool {
        if move_class == MOVE_AIR_DRONE { return true; }
        let dx = (tx1 - tx0).abs();
        let dy = (ty1 - ty0).abs();
        let steps_limit = (dx + dy + 2).min(96);
        let sx = if tx0 < tx1 { 1 } else { -1 };
        let sy = if ty0 < ty1 { 1 } else { -1 };
        let mut err = dx - dy;
        let (mut x, mut y) = (tx0, ty0);
        let mut prev_idx = (y as usize) * MAP_W + (x as usize);
        let start_tt = s.tile_type[prev_idx];
        let goal_tt = s.tile_type[(ty1.clamp(0, MAP_H as i32 - 1) as usize) * MAP_W + (tx1.clamp(0, MAP_W as i32 - 1) as usize)];

        for _ in 0..steps_limit {
            if x == tx1 && y == ty1 { return true; }
            let e2 = err << 1;
            let (ox, oy) = (x, y);
            if e2 > -dy { err -= dy; x += sx; }
            if e2 < dx  { err += dx; y += sy; }
            if x < 0 || x >= MAP_W as i32 || y < 0 || y >= MAP_H as i32 { return false; }
            let bit = DELTA_TO_ADJ_BIT[((x - ox + 1) + (y - oy + 1) * 3) as usize];
            if (adj_mask[prev_idx] & bit) == 0 {
                return false;
            }
            let n_idx = (y as usize) * MAP_W + (x as usize);
            if avoid_slow {
                let n_tt = s.tile_type[n_idx];
                if n_tt != start_tt && n_tt != goal_tt && Self::is_heavy_slow_terrain(move_class, n_tt) {
                    return false;
                }
            }
            prev_idx = n_idx;
        }
        false
    }

    /// Sub-tile clearance check along a world fixed-point ray `(x0, y0) -> (x1, y1)` with `±2.5 px`
    /// lateral body clearance off solid buildings/walls/wrecks so string-pulling NEVER scrapes corners!
    /// Uses precomputed exact reciprocal multiplies (zero `idiv` instructions inside step loop!).
    fn has_clear_subtile_ray(s: &SimState, move_class: u8, x0_fp: i32, y0_fp: i32, x1_fp: i32, y1_fp: i32) -> bool {
        if move_class == MOVE_AIR_DRONE {
            return true;
        }
        let dx_fp = x1_fp - x0_fp;
        let dy_fp = y1_fp - y0_fp;
        let dx_px = dx_fp >> FP_SHIFT;
        let dy_px = dy_fp >> FP_SHIFT;
        let dist = isqrt((dx_px as i64) * (dx_px as i64) + (dy_px as i64) * (dy_px as i64));
        if dist <= 2 {
            return true;
        }
        let steps = ((dist + 3) / 4).clamp(2, 28);
        let steps_u = steps as usize;
        // ±2.5 px (640 FP) perpendicular body margin
        let nx_fp = (-(dy_px as i64) * 640 / (dist as i64)) as i32;
        let ny_fp = ((dx_px as i64) * 640 / (dist as i64)) as i32;

        let mut prev_tx = ((x0_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let mut prev_ty = ((y0_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let mut prev_idx = prev_ty * MAP_W + prev_tx;
        let mut acc_x = 0i32;
        let mut acc_y = 0i32;

        for k in 1..=steps {
            acc_x += dx_fp;
            acc_y += dy_fp;
            let px = (x0_fp + div_step_exact(acc_x, steps_u)).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
            let py = (y0_fp + div_step_exact(acc_y, steps_u)).clamp(TILE_FP, WORLD_H_FP - TILE_FP);
            let tx = ((px >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
            let ty = ((py >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
            let idx = ty * MAP_W + tx;
            if idx != prev_idx {
                if !Self::can_step_tile(move_class, s.tile_type[prev_idx], s.tile_elev[prev_idx], s.tile_type[idx], s.tile_elev[idx]) {
                    return false;
                }
                if tx != prev_tx && ty != prev_ty {
                    let c1 = prev_ty * MAP_W + tx;
                    let c2 = ty * MAP_W + prev_tx;
                    if !Self::can_step_tile(move_class, s.tile_type[prev_idx], s.tile_elev[prev_idx], s.tile_type[c1], s.tile_elev[c1])
                        || !Self::can_step_tile(move_class, s.tile_type[prev_idx], s.tile_elev[prev_idx], s.tile_type[c2], s.tile_elev[c2])
                    {
                        return false;
                    }
                }
                prev_tx = tx;
                prev_ty = ty;
                prev_idx = idx;
            }
            if k >= 2 && k < steps {
                let fx0 = (px - nx_fp).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                let fy0 = (py - ny_fp).clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                let ftt0 = s.tile_type[((fy0 >> (FP_SHIFT + 4)) as usize) * MAP_W + ((fx0 >> (FP_SHIFT + 4)) as usize)];
                if matches!(ftt0, TERRAIN_BUILDING | TERRAIN_WALL | TERRAIN_WRECK) {
                    return false;
                }
                let fx1 = (px + nx_fp).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                let fy1 = (py + ny_fp).clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                let ftt1 = s.tile_type[((fy1 >> (FP_SHIFT + 4)) as usize) * MAP_W + ((fx1 >> (FP_SHIFT + 4)) as usize)];
                if matches!(ftt1, TERRAIN_BUILDING | TERRAIN_WALL | TERRAIN_WRECK) {
                    return false;
                }
            }
        }
        true
    }

    /// Find the closest passable tile center when a non-garrison move target lands inside a building/wall.
    fn snap_passable_target(s: &SimState, move_class: u8, g_tx: i32, g_ty: i32, from_tx: i32, from_ty: i32) -> Option<(i32, i32)> {
        let mut best: Option<(i32, i32, i32)> = None;
        for r in 1..=4i32 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r { continue; }
                    let nx = g_tx + dx;
                    let ny = g_ty + dy;
                    if nx < 1 || nx >= MAP_W as i32 - 1 || ny < 1 || ny >= MAP_H as i32 - 1 { continue; }
                    let tt = s.tile_type[(ny as usize) * MAP_W + (nx as usize)];
                    if !is_tile_passable(move_class, tt) { continue; }
                    let d2 = (nx - from_tx) * (nx - from_tx) + (ny - from_ty) * (ny - from_ty);
                    if best.map_or(true, |b| d2 < b.2) {
                        best = Some((nx, ny, d2));
                    }
                }
            }
            if best.is_some() { break; }
        }
        best.map(|(nx, ny, _)| (((nx * TILE_PX) + 8) << FP_SHIFT, ((ny * TILE_PX) + 8) << FP_SHIFT))
    }

    /// Returns true if `(wx_fp, wy_fp)` is within `margin_fp` of an adjacent solid building/wall tile.
    #[inline]
    fn too_close_to_building(s: &SimState, wx_fp: i32, wy_fp: i32, margin_fp: i32) -> bool {
        let tx = ((wx_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let ty = ((wy_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let lx = wx_fp & ((TILE_PX << FP_SHIFT) - 1);
        let ly = wy_fp & ((TILE_PX << FP_SHIFT) - 1);
        let hi = (TILE_PX << FP_SHIFT) - margin_fp;
        if lx >= hi && tx + 1 < MAP_W && matches!(s.tile_type[ty * MAP_W + tx + 1], TERRAIN_BUILDING | TERRAIN_WALL) {
            return true;
        }
        if lx < margin_fp && tx > 0 && matches!(s.tile_type[ty * MAP_W + tx - 1], TERRAIN_BUILDING | TERRAIN_WALL) {
            return true;
        }
        if ly >= hi && ty + 1 < MAP_H && matches!(s.tile_type[(ty + 1) * MAP_W + tx], TERRAIN_BUILDING | TERRAIN_WALL) {
            return true;
        }
        if ly < margin_fp && ty > 0 && matches!(s.tile_type[(ty - 1) * MAP_W + tx], TERRAIN_BUILDING | TERRAIN_WALL) {
            return true;
        }
        false
    }

    fn order_attack_building(&mut self, s: &mut SimState, team: u8, unit_ids: &[u16], b: usize) {
        if b >= MAX_BUILDINGS || s.b_active[b] == 0 { return; }
        let mut movers: Vec<usize> = Vec::with_capacity(unit_ids.len());
        for &uid in unit_ids {
            let i = uid as usize;
            if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
            let st = s.u_state[i];
            if st == STATE_ROUTED || st == STATE_EMBARKED || st == STATE_JUMPING { continue; }
            if UNIT_DEFS[s.u_type[i] as usize].range_px <= 0 { continue; }
            // Never attack the building you are currently standing inside!
            if s.u_garrison_bldg[i] == b as i16 { continue; }
            s.u_target_bldg[i] = b as u16;
            s.u_target_unit[i] = -1;
            s.u_load_target[i] = -1;
            s.u_unload_bldg[i] = -1;
            s.u_order_flags[i] &= !FLAG_UNLOAD_AT_DEST;
            s.u_order_flags[i] |= FLAG_ATTACK_BLDG;
            if st != STATE_GARRISONED {
                movers.push(i);
            }
        }
        // Spread approaching demolition squads neatly around the target building's perimeter!
        let slots = plan_building_perimeter_guard(s, team, &movers, b);
        for (i, tx, ty) in slots {
            s.u_target_x[i] = tx;
            s.u_target_y[i] = ty;
            s.u_state[i] = STATE_ATTACK_MOVE;
        }
    }

    pub fn apply_command(&mut self, s: &mut SimState, cmd: &Command) {
        let team = cmd.team;
        match cmd.op {
            CMD_LAUNCH_BATTLE => {
                if s.phase == PHASE_DEPLOY {
                    if s.blue_ai == 1 && (s.deploy_ai_done & 1) == 0 {
                        crate::engine::ai::run_deploy_phase_ai(self, s, 0);
                        s.deploy_ai_done |= 1;
                    }
                    if self.enable_red_ai && (s.deploy_ai_done & 2) == 0 {
                        crate::engine::ai::run_deploy_phase_ai(self, s, 1);
                        s.deploy_ai_done |= 2;
                    }
                    s.phase = PHASE_BATTLE;
                    self.push_event(VEV_FLOAT_TEXT, 0, (MAP_W as i32 * TILE_PX) / 2, (MAP_H as i32 * TILE_PX) / 2, 0, 0, 0, "BATTLE LAUNCHED!");
                }
            }
            CMD_SET_BLUE_AI => {
                s.blue_ai = if cmd.flags != 0 { 1 } else { 0 };
            }
            CMD_MOVE => {
                if cmd.unit_ids.is_empty() { return; }
                // Cleanly evacuate any garrisoned squads first so they march out of their building!
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i < MAX_UNITS && s.u_active[i] != 0 && s.u_team[i] == team && s.u_garrison_bldg[i] >= 0 {
                        s.evacuate_unit_from_building(i, cmd.x_fp, cmd.y_fp);
                    }
                }
                // Deterministic obstacle-wrapping tactical formation around buildings, walls & allies!
                let slots = plan_move_formation(s, team, &cmd.unit_ids, cmd.x_fp, cmd.y_fp);
                for (i, tx, ty) in slots {
                    s.u_target_x[i] = tx;
                    s.u_target_y[i] = ty;
                    s.u_target_unit[i] = -1;
                    s.u_target_bldg[i] = BLDG_NONE;
                    s.u_load_target[i] = -1;
                    s.u_unload_bldg[i] = -1;
                    s.u_stall_ticks[i] = 0;
                    s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST);
                    s.u_state[i] = if (cmd.flags & 1) != 0 { STATE_ATTACK_MOVE } else { STATE_MOVE };
                    if (cmd.flags & 2) != 0 { s.u_order_flags[i] |= FLAG_REVERSE; }
                    else { s.u_order_flags[i] &= !FLAG_REVERSE; }
                }
            }
            CMD_MOVE_FORM => {
                if cmd.unit_ids.is_empty() { return; }
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i < MAX_UNITS && s.u_active[i] != 0 && s.u_team[i] == team && s.u_garrison_bldg[i] >= 0 {
                        s.evacuate_unit_from_building(i, cmd.x_fp, cmd.y_fp);
                    }
                }
                let shape = (cmd.flags >> 2) & 7;
                let slots = plan_oriented_formation(s, team, &cmd.unit_ids, cmd.x_fp, cmd.y_fp, cmd.target_id, shape);
                for (i, tx, ty) in slots {
                    s.u_target_x[i] = tx;
                    s.u_target_y[i] = ty;
                    s.u_target_unit[i] = -1;
                    s.u_target_bldg[i] = BLDG_NONE;
                    s.u_load_target[i] = -1;
                    s.u_unload_bldg[i] = -1;
                    s.u_stall_ticks[i] = 0;
                    s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST);
                    s.u_state[i] = if (cmd.flags & 1) != 0 { STATE_ATTACK_MOVE } else { STATE_MOVE };
                    if (cmd.flags & 2) != 0 { s.u_order_flags[i] |= FLAG_REVERSE; }
                    else { s.u_order_flags[i] &= !FLAG_REVERSE; }
                }
            }
            CMD_DEPLOY_PLACE => {
                if s.phase != PHASE_DEPLOY || cmd.unit_ids.is_empty() { return; }
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i < MAX_UNITS && s.u_active[i] != 0 && s.u_team[i] == team && s.u_garrison_bldg[i] >= 0 {
                        s.evacuate_unit_from_building(i, cmd.x_fp, cmd.y_fp);
                    }
                }
                let slots = plan_deploy_formation(s, team, &cmd.unit_ids, cmd.x_fp, cmd.y_fp, cmd.target_id, cmd.flags);
                let face = if cmd.target_id >= 0 {
                    cmd.target_id & 255
                } else if team == 0 {
                    0
                } else {
                    128
                };
                for (i, tx, ty) in slots {
                    let def = &UNIT_DEFS[s.u_type[i] as usize];
                    let (min_tx, max_tx) = deploy_max_x(team, def.deploy_tier);
                    let min_x_fp = (min_tx * TILE_PX) << FP_SHIFT;
                    let max_x_fp = ((max_tx + 1) * TILE_PX - 1) << FP_SHIFT;
                    let cx = tx.clamp(min_x_fp, max_x_fp);
                    let cy = ty.clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                    s.u_x[i] = cx;
                    s.u_y[i] = cy;
                    s.u_prev_x[i] = cx;
                    s.u_prev_y[i] = cy;
                    s.u_target_x[i] = cx;
                    s.u_target_y[i] = cy;
                    s.u_vx[i] = 0;
                    s.u_vy[i] = 0;
                    s.u_heading[i] = face;
                    s.u_turret_heading[i] = face;
                    s.u_target_unit[i] = -1;
                    s.u_target_bldg[i] = BLDG_NONE;
                    s.u_load_target[i] = -1;
                    s.u_unload_bldg[i] = -1;
                    s.u_stall_ticks[i] = 0;
                    s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE | FLAG_UNLOAD_AT_DEST);
                    s.u_state[i] = STATE_IDLE;
                    if s.u_passenger_cnt[i] > 0 {
                        for p in 0..MAX_UNITS {
                            if s.u_active[p] != 0 && s.u_loaded_in[p] == i as i16 {
                                s.u_x[p] = cx;
                                s.u_y[p] = cy;
                                s.u_prev_x[p] = cx;
                                s.u_prev_y[p] = cy;
                                s.u_target_x[p] = cx;
                                s.u_target_y[p] = cy;
                            }
                        }
                    }
                }
            }
            CMD_GARRISON => {
                let b = cmd.target_id as usize;
                if cmd.target_id < 0 || b >= MAX_BUILDINGS || s.b_active[b] == 0 { return; }

                // If building is held by the enemy -> automatically attack/demolish it instead!
                if s.b_team[b] != -1 && s.b_team[b] != team as i8 {
                    self.order_attack_building(s, team, &cmd.unit_ids, b);
                    return;
                }

                let (bcx, bcy) = s.building_center_px(b);
                let mut foot_candidates: Vec<(i64, usize)> = Vec::new();
                let mut overflow: Vec<usize> = Vec::new();

                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                    let st = s.u_state[i];
                    if st == STATE_JUMPING || st == STATE_ROUTED || st == STATE_EMBARKED { continue; }
                    if s.u_garrison_bldg[i] == b as i16 { continue; } // already inside this building!
                    let def = &UNIT_DEFS[s.u_type[i] as usize];
                    if def.can_garrison {
                        let dx = ((s.u_x[i] >> FP_SHIFT) - bcx) as i64;
                        let dy = ((s.u_y[i] >> FP_SHIFT) - bcy) as i64;
                        foot_candidates.push((dx * dx + dy * dy, i));
                    } else {
                        overflow.push(i); // Vehicles / drones wrap around as perimeter escort!
                    }
                }
                foot_candidates.sort_unstable();

                // Count how many squads are already inside OR already en-route to enter `b`
                let mut reserved = s.b_occ_cnt[b] as usize;
                for o in 0..MAX_UNITS {
                    if s.u_active[o] != 0
                        && s.u_team[o] == team
                        && s.u_target_bldg[o] == b as u16
                        && (s.u_order_flags[o] & FLAG_ATTACK_BLDG) == 0
                        && !cmd.unit_ids.contains(&(o as u16))
                    {
                        reserved += 1;
                    }
                }
                let free_slots = (s.b_cap[b] as usize).saturating_sub(reserved);
                let mut foot_overflow_hit = false;

                for (idx_c, (_, u)) in foot_candidates.into_iter().enumerate() {
                    if idx_c < free_slots {
                        if s.u_garrison_bldg[u] >= 0 {
                            s.evacuate_unit_from_building(u, bcx << FP_SHIFT, bcy << FP_SHIFT);
                        }
                        s.u_target_unit[u] = -1;
                        s.u_load_target[u] = -1;
                        s.u_unload_bldg[u] = -1;
                        s.u_order_flags[u] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE | FLAG_UNLOAD_AT_DEST);
                        let (min_tx, max_tx) = deploy_max_x(team, UNIT_DEFS[s.u_type[u] as usize].deploy_tier);
                        let b_tx = bcx / TILE_PX;
                        let instant_garrison = s.is_near_building_perimeter(u, b)
                            || (s.phase == PHASE_DEPLOY && b_tx >= min_tx && b_tx <= max_tx);
                        if instant_garrison && s.garrison_unit_into_building(u, b) {
                            let st_tier = s.b_stories[b].min(3) as usize;
                            let lbl = match st_tier {
                                3 => "SPIRE +38% RNG!",
                                2 => "GARRISON +24% RNG",
                                _ => "GARRISON +12% RNG",
                            };
                            self.push_event(VEV_GARRISON, team, bcx, bcy, st_tier as i32, 0, 0, "");
                            self.push_event(VEV_FLOAT_TEXT, team, bcx, bcy - 12, 0, 0, 0, lbl);
                        } else {
                            let (px, py) = s.nearest_building_perimeter_fp(b, s.u_x[u], s.u_y[u], MOVE_INFANTRY);
                            s.u_target_bldg[u] = b as u16;
                            s.u_target_x[u] = px;
                            s.u_target_y[u] = py;
                            s.u_state[u] = STATE_MOVE;
                        }
                    } else {
                        foot_overflow_hit = true;
                        overflow.push(u);
                    }
                }

                // Wrap overflow foot squads + escort vehicles smoothly around the building in guard formation!
                if !overflow.is_empty() {
                    for &u in &overflow {
                        if s.u_garrison_bldg[u] >= 0 {
                            s.evacuate_unit_from_building(u, bcx << FP_SHIFT, bcy << FP_SHIFT);
                        }
                    }
                    let guard_slots = plan_building_perimeter_guard(s, team, &overflow, b);
                    for (u, tx, ty) in guard_slots {
                        s.u_target_bldg[u] = BLDG_NONE;
                        s.u_target_unit[u] = -1;
                        s.u_load_target[u] = -1;
                        s.u_unload_bldg[u] = -1;
                        s.u_order_flags[u] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST);
                        s.u_target_x[u] = tx;
                        s.u_target_y[u] = ty;
                        s.u_state[u] = STATE_ATTACK_MOVE;
                    }
                    if foot_overflow_hit {
                        self.push_event(VEV_FLOAT_TEXT, team, bcx, bcy - 18, 0, 0, 0, "BLDG FULL -> GUARD");
                    }
                }
            }
            CMD_EVACUATE => {
                // Evacuate garrisoned squads cleanly into perimeter guard slots around their building!
                let mut by_bldg: Vec<(usize, Vec<usize>)> = Vec::new();
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                    if s.u_garrison_bldg[i] >= 0 {
                        let b = s.u_garrison_bldg[i] as usize;
                        if let Some(entry) = by_bldg.iter_mut().find(|(bid, _)| *bid == b) {
                            entry.1.push(i);
                        } else {
                            by_bldg.push((b, vec![i]));
                        }
                    }
                }
                for (b, units) in by_bldg {
                    let (bcx, bcy) = s.building_center_px(b);
                    for &u in &units {
                        s.evacuate_unit_from_building(u, bcx << FP_SHIFT, bcy << FP_SHIFT);
                    }
                    let slots = plan_building_perimeter_guard(s, team, &units, b);
                    for (u, tx, ty) in slots {
                        s.u_x[u] = tx; s.u_y[u] = ty;
                        s.u_prev_x[u] = tx; s.u_prev_y[u] = ty;
                        s.u_target_x[u] = tx; s.u_target_y[u] = ty;
                        s.u_target_bldg[u] = BLDG_NONE;
                        s.u_state[u] = STATE_IDLE;
                    }
                    self.push_event(VEV_FLOAT_TEXT, team, bcx, bcy - 12, 0, 0, 0, "EVACUATED!");
                }
            }
            CMD_ATTACK_BLDG => {
                if cmd.target_id >= 0 {
                    self.order_attack_building(s, team, &cmd.unit_ids, cmd.target_id as usize);
                }
            }
            CMD_ATTACK_UNIT => {
                let tgt = cmd.target_id as usize;
                if cmd.target_id < 0 || tgt >= MAX_UNITS || s.u_active[tgt] == 0 { return; }
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                    if s.u_state[i] == STATE_ROUTED || s.u_state[i] == STATE_EMBARKED { continue; }
                    s.u_target_unit[i] = cmd.target_id;
                    s.u_target_bldg[i] = BLDG_NONE;
                    s.u_load_target[i] = -1;
                    s.u_unload_bldg[i] = -1;
                    s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST);
                    if s.u_state[i] != STATE_GARRISONED {
                        s.u_target_x[i] = s.u_x[tgt];
                        s.u_target_y[i] = s.u_y[tgt];
                        s.u_state[i] = STATE_ATTACK_MOVE;
                    }
                }
            }
            CMD_STOP => {
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                    let st = s.u_state[i];
                    if st == STATE_JUMPING || st == STATE_ROUTED || st == STATE_EMBARKED { continue; }
                    s.u_target_x[i] = s.u_x[i];
                    s.u_target_y[i] = s.u_y[i];
                    s.u_target_unit[i] = -1;
                    s.u_target_bldg[i] = BLDG_NONE;
                    s.u_load_target[i] = -1;
                    s.u_unload_bldg[i] = -1;
                    s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST);
                    s.u_state[i] = if s.u_garrison_bldg[i] >= 0 { STATE_GARRISONED } else { STATE_IDLE };
                }
            }
            CMD_LOAD => {
                let carrier = cmd.target_id as usize;
                if cmd.target_id < 0 || carrier >= MAX_UNITS || s.u_active[carrier] == 0 || s.u_team[carrier] != team { return; }
                let cap = UNIT_DEFS[s.u_type[carrier] as usize].transport_cap;
                if cap == 0 || s.u_passenger_cnt[carrier] >= cap || s.u_state[carrier] == STATE_EMBARKED { return; }

                let carrier_x = s.u_x[carrier];
                let carrier_y = s.u_y[carrier];
                let carrier_tx = carrier_x >> (FP_SHIFT + 4);

                let mut candidates: Vec<(i64, usize)> = Vec::new();
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i >= MAX_UNITS || i == carrier || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                    if UNIT_DEFS[s.u_type[i] as usize].move_class != MOVE_INFANTRY { continue; }
                    if matches!(s.u_state[i], STATE_EMBARKED | STATE_JUMPING | STATE_ROUTED) { continue; }
                    if candidates.iter().any(|&(_, u)| u == i) { continue; }
                    let dx = ((carrier_x - s.u_x[i]) >> FP_SHIFT) as i64;
                    let dy = ((carrier_y - s.u_y[i]) >> FP_SHIFT) as i64;
                    candidates.push((dx * dx + dy * dy, i));
                }
                candidates.sort_unstable();

                let remaining = (cap - s.u_passenger_cnt[carrier]) as usize;
                let mut assigned = 0usize;
                let mut first_approaching: Option<usize> = None;

                for (d2, i) in candidates {
                    if assigned >= remaining { break; }
                    let (min_tx, max_tx) = deploy_max_x(team, UNIT_DEFS[s.u_type[i] as usize].deploy_tier);
                    let instant_deploy = s.phase == PHASE_DEPLOY && carrier_tx >= min_tx && carrier_tx <= max_tx;
                    if d2 <= 30 * 30 || instant_deploy {
                        if s.embark_unit(i, carrier) {
                            assigned += 1;
                            self.push_event(
                                VEV_FLOAT_TEXT,
                                team,
                                carrier_x >> FP_SHIFT,
                                (carrier_y >> FP_SHIFT) - 12,
                                0, 0, 0,
                                "BOARDED!",
                            );
                        }
                    } else {
                        if s.u_garrison_bldg[i] >= 0 {
                            s.evacuate_unit_from_building(i, carrier_x, carrier_y);
                        }
                        s.u_load_target[i] = carrier as i16;
                        s.u_target_x[i] = carrier_x;
                        s.u_target_y[i] = carrier_y;
                        s.u_target_unit[i] = -1;
                        s.u_target_bldg[i] = BLDG_NONE;
                        s.u_unload_bldg[i] = -1;
                        s.u_stall_ticks[i] = 0;
                        s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE | FLAG_UNLOAD_AT_DEST);
                        s.u_state[i] = STATE_MOVE;
                        assigned += 1;
                        if first_approaching.is_none() {
                            first_approaching = Some(i);
                        }
                    }
                }

                // If carrier is idle during battle, roll carrier toward first approaching infantry to rendezvous!
                if let Some(inf_u) = first_approaching {
                    if s.u_state[carrier] == STATE_IDLE && s.phase != PHASE_DEPLOY {
                        let itx = ((s.u_x[inf_u] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                        let ity = ((s.u_y[inf_u] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                        let it_idx = ity * MAP_W + itx;
                        let carrier_mc = UNIT_DEFS[s.u_type[carrier] as usize].move_class;
                        let (rx, ry) = if !Self::can_traverse_tile(carrier_mc, s.tile_type[it_idx]) {
                            let (sx, sy) = find_clear_formation_slot(
                                s,
                                s.u_x[inf_u] >> FP_SHIFT,
                                s.u_y[inf_u] >> FP_SHIFT,
                                s.tile_elev[it_idx],
                                carrier_mc,
                                &[],
                                false,
                            );
                            (sx << FP_SHIFT, sy << FP_SHIFT)
                        } else {
                            (s.u_x[inf_u], s.u_y[inf_u])
                        };
                        s.u_target_x[carrier] = rx;
                        s.u_target_y[carrier] = ry;
                        s.u_target_unit[carrier] = -1;
                        s.u_target_bldg[carrier] = BLDG_NONE;
                        s.u_unload_bldg[carrier] = -1;
                        s.u_stall_ticks[carrier] = 0;
                        s.u_order_flags[carrier] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE | FLAG_UNLOAD_AT_DEST);
                        s.u_state[carrier] = STATE_MOVE;
                    }
                }
            }
            CMD_UNLOAD => {
                for &uid in &cmd.unit_ids {
                    let c = uid as usize;
                    if c >= MAX_UNITS || s.u_active[c] == 0 || s.u_team[c] != team { continue; }
                    if s.u_passenger_cnt[c] == 0 && s.u_passenger[c] < 0 { continue; }
                    let cx = s.u_x[c] >> FP_SHIFT;
                    let cy = s.u_y[c] >> FP_SHIFT;
                    let dropped = s.disembark_all(c, -1);
                    if dropped > 0 {
                        if team == 0 { s.obj_flags |= OBJ_SMOKE_OR_DROP; }
                        self.push_event(VEV_UNLOAD, team, cx, cy, dropped as i32, 0, 0, "");
                        self.push_event(VEV_FLOAT_TEXT, team, cx, cy - 12, 0, 0, 0, "UNLOADED!");
                    }
                }
            }
            CMD_UNLOAD_AT => {
                if cmd.unit_ids.is_empty() { return; }
                let valid_bldg = if cmd.target_id >= 0
                    && (cmd.target_id as usize) < MAX_BUILDINGS
                    && s.b_active[cmd.target_id as usize] != 0
                {
                    cmd.target_id
                } else {
                    -1
                };

                let mut transports: Vec<u16> = Vec::with_capacity(cmd.unit_ids.len());
                for &uid in &cmd.unit_ids {
                    let t = uid as usize;
                    if t >= MAX_UNITS || s.u_active[t] == 0 || s.u_team[t] != team { continue; }
                    if UNIT_DEFS[s.u_type[t] as usize].transport_cap == 0 { continue; }
                    if matches!(s.u_state[t], STATE_ROUTED | STATE_EMBARKED | STATE_JUMPING) { continue; }
                    if !transports.contains(&uid) {
                        transports.push(uid);
                    }
                }
                if transports.is_empty() { return; }

                if valid_bldg >= 0 {
                    let b = valid_bldg as usize;
                    for &uid in &transports {
                        let t = uid as usize;
                        let mc = UNIT_DEFS[s.u_type[t] as usize].move_class;
                        let (px, py) = s.nearest_building_perimeter_fp(b, s.u_x[t], s.u_y[t], mc);
                        s.u_target_x[t] = px;
                        s.u_target_y[t] = py;
                        s.u_target_unit[t] = -1;
                        s.u_target_bldg[t] = BLDG_NONE;
                        s.u_load_target[t] = -1;
                        s.u_unload_bldg[t] = valid_bldg;
                        s.u_stall_ticks[t] = 0;
                        s.u_order_flags[t] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE);
                        s.u_order_flags[t] |= FLAG_UNLOAD_AT_DEST;
                        s.u_state[t] = STATE_MOVE;
                    }
                } else {
                    let slots = plan_move_formation(s, team, &transports, cmd.x_fp, cmd.y_fp);
                    for (t, tx, ty) in slots {
                        s.u_target_x[t] = tx;
                        s.u_target_y[t] = ty;
                        s.u_target_unit[t] = -1;
                        s.u_target_bldg[t] = BLDG_NONE;
                        s.u_load_target[t] = -1;
                        s.u_unload_bldg[t] = -1;
                        s.u_stall_ticks[t] = 0;
                        s.u_order_flags[t] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE);
                        s.u_order_flags[t] |= FLAG_UNLOAD_AT_DEST;
                        s.u_state[t] = STATE_MOVE;
                    }
                }
            }
            CMD_SPECIAL => {
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                    let st = s.u_state[i];
                    if st == STATE_ROUTED || st == STATE_EMBARKED || s.u_special_cd[i] > 0 { continue; }
                    let def = &UNIT_DEFS[s.u_type[i] as usize];
                    if def.special_range_px == 0 || s.u_energy[i] < def.special_energy { continue; }

                    let dx_px = (cmd.x_fp - s.u_x[i]) >> FP_SHIFT;
                    let dy_px = (cmd.y_fp - s.u_y[i]) >> FP_SHIFT;
                    let dist_px = isqrt((dx_px as i64) * (dx_px as i64) + (dy_px as i64) * (dy_px as i64)).max(1);
                    let max_r = def.special_range_px;
                    let (mut dest_x, mut dest_y) = (cmd.x_fp, cmd.y_fp);
                    if dist_px > max_r {
                        dest_x = s.u_x[i] + (((cmd.x_fp - s.u_x[i]) as i64 * max_r as i64) / dist_px as i64) as i32;
                        dest_y = s.u_y[i] + (((cmd.y_fp - s.u_y[i]) as i64 * max_r as i64) / dist_px as i64) as i32;
                    }
                    dest_x = dest_x.clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                    dest_y = dest_y.clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                    let dt_idx = ((dest_y >> (FP_SHIFT + 4)) as usize) * MAP_W + ((dest_x >> (FP_SHIFT + 4)) as usize);
                    let dt = s.tile_type[dt_idx];
                    let target_b = s.tile_bldg[dt_idx];

                    match def.special {
                        SpecialKind::Jetpack => {
                            let mut roof_bldg: u16 = BLDG_NONE;
                            if dt == TERRAIN_BUILDING && target_b != BLDG_NONE && s.b_active[target_b as usize] != 0 {
                                let tb = target_b as usize;
                                if (s.b_team[tb] == -1 || s.b_team[tb] == team as i8) && s.b_occ_cnt[tb] < s.b_cap[tb] {
                                    roof_bldg = target_b;
                                    let (bx, by) = s.building_center_px(tb);
                                    dest_x = bx << FP_SHIFT;
                                    dest_y = by << FP_SHIFT;
                                } else {
                                    let (px, py) = s.nearest_building_perimeter_fp(tb, s.u_x[i], s.u_y[i], MOVE_INFANTRY);
                                    dest_x = px; dest_y = py;
                                }
                            } else if TERRAIN_PROPS[dt as usize].blocks_inf {
                                continue;
                            }
                            if s.u_garrison_bldg[i] >= 0 {
                                s.evacuate_unit_from_building(i, dest_x, dest_y);
                            }
                            s.u_jump_start_x[i] = s.u_x[i];
                            s.u_jump_start_y[i] = s.u_y[i];
                            s.u_target_x[i] = dest_x;
                            s.u_target_y[i] = dest_y;
                            s.u_target_bldg[i] = roof_bldg;
                            s.u_load_target[i] = -1;
                            s.u_unload_bldg[i] = -1;
                            s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST);
                            s.u_state[i] = STATE_JUMPING;
                            s.u_action_total[i] = 18;
                            s.u_action_timer[i] = 18;
                            s.u_special_cd[i] = def.special_cd;
                            s.u_energy[i] -= def.special_energy;
                            s.u_heading[i] = atan2_256(dest_y - s.u_y[i], dest_x - s.u_x[i]);
                            if team == 0 { s.obj_flags |= OBJ_JETPACK_VAULT; }
                            self.push_event(VEV_JUMP_TAKEOFF, team, s.u_x[i] >> FP_SHIFT, s.u_y[i] >> FP_SHIFT, dest_x >> FP_SHIFT, dest_y >> FP_SHIFT, 0, "");
                            self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 10, 0, 0, 0, "JUMP!");
                        }
                        SpecialKind::Phase => {
                            let mut blink_bldg: Option<usize> = None;
                            if dt == TERRAIN_BUILDING && target_b != BLDG_NONE && s.b_active[target_b as usize] != 0 {
                                let tb = target_b as usize;
                                if (s.b_team[tb] == -1 || s.b_team[tb] == team as i8) && s.b_occ_cnt[tb] < s.b_cap[tb] {
                                    blink_bldg = Some(tb);
                                } else {
                                    let (px, py) = s.nearest_building_perimeter_fp(tb, s.u_x[i], s.u_y[i], MOVE_INFANTRY);
                                    dest_x = px; dest_y = py;
                                }
                            } else if TERRAIN_PROPS[dt as usize].blocks_inf {
                                continue;
                            }
                            if s.u_garrison_bldg[i] >= 0 {
                                s.evacuate_unit_from_building(i, dest_x, dest_y);
                            }
                            let old_x = s.u_x[i] >> FP_SHIFT;
                            let old_y = s.u_y[i] >> FP_SHIFT;
                            s.u_target_bldg[i] = BLDG_NONE;
                            s.u_load_target[i] = -1;
                            s.u_unload_bldg[i] = -1;
                            s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST);
                            s.u_special_cd[i] = def.special_cd;
                            s.u_energy[i] -= def.special_energy;
                            if let Some(tb) = blink_bldg {
                                s.garrison_unit_into_building(i, tb);
                                let (bx, by) = s.building_center_px(tb);
                                self.push_event(VEV_PHASE_BLINK, team, old_x, old_y, bx, by, 0, "");
                                self.push_event(VEV_FLOAT_TEXT, team, bx, by - 10, 0, 0, 0, "PHASE GARRISON!");
                            } else {
                                s.u_x[i] = dest_x; s.u_y[i] = dest_y;
                                s.u_prev_x[i] = dest_x; s.u_prev_y[i] = dest_y;
                                s.u_target_x[i] = dest_x; s.u_target_y[i] = dest_y;
                                s.u_state[i] = STATE_PHASING;
                                s.u_action_total[i] = 28;
                                s.u_action_timer[i] = 28;
                                s.u_heading[i] = atan2_256(dest_y - (old_y << FP_SHIFT), dest_x - (old_x << FP_SHIFT));
                                self.push_event(VEV_PHASE_BLINK, team, old_x, old_y, dest_x >> FP_SHIFT, dest_y >> FP_SHIFT, 0, "");
                                self.push_event(VEV_FLOAT_TEXT, team, dest_x >> FP_SHIFT, (dest_y >> FP_SHIFT) - 10, 0, 0, 0, "PHASED!");
                            }
                            if team == 0 { s.obj_flags |= OBJ_PHASE_FLANK; }
                        }
                        SpecialKind::Smoke => {
                            self.spawn_smoke(s, dest_x, dest_y, 58, 320);
                            s.u_special_cd[i] = def.special_cd;
                            s.u_energy[i] -= def.special_energy;
                            if team == 0 { s.obj_flags |= OBJ_SMOKE_OR_DROP; }
                            self.push_event(VEV_SMOKE_POP, team, dest_x >> FP_SHIFT, dest_y >> FP_SHIFT, 58, 0, 0, "");
                            self.push_event(VEV_FLOAT_TEXT, team, dest_x >> FP_SHIFT, (dest_y >> FP_SHIFT) - 10, 0, 0, 0, "SMOKE!");
                        }
                        _ => {}
                    }
                }
            }
            CMD_SPAWN => {
                if (cmd.unit_type as usize) >= UNIT_DEFS.len() { return; }
                let def = &UNIT_DEFS[cmd.unit_type as usize];
                let t_idx = (team as usize) & 1;
                let fac = &FACTIONS[t_idx];
                let final_cost = if def.move_class == MOVE_INFANTRY {
                    (def.cost * fac.inf_cost_pct) / 100
                } else {
                    def.cost
                };
                if s.req[t_idx] < final_cost { return; }

                if s.phase == PHASE_DEPLOY {
                    let (min_tx, max_tx) = deploy_max_x(team, def.deploy_tier);
                    let tx = (cmd.x_fp >> (FP_SHIFT + 4)).clamp(min_tx, max_tx) as usize;
                    let ty = (cmd.y_fp >> (FP_SHIFT + 4)).clamp(2, MAP_H as i32 - 3) as usize;
                    // Allow deploying infantry directly into a standing friendly/empty building inside deploy zone!
                    let tb = s.tile_bldg[ty * MAP_W + tx];
                    if def.can_garrison && tb != BLDG_NONE && s.b_active[tb as usize] != 0
                        && (s.b_team[tb as usize] == -1 || s.b_team[tb as usize] == team as i8)
                        && s.b_occ_cnt[tb as usize] < s.b_cap[tb as usize]
                    {
                        let (px, py) = s.nearest_building_perimeter_fp(tb as usize, cmd.x_fp, cmd.y_fp, MOVE_INFANTRY);
                        let uid = s.spawn_unit(team, cmd.unit_type, px, py, 1);
                        if uid >= 0 {
                            s.garrison_unit_into_building(uid as usize, tb as usize);
                            s.req[t_idx] -= final_cost;
                            let (bx, by) = s.building_center_px(tb as usize);
                            self.push_event(VEV_FLOAT_TEXT, team, bx, by - 10, 0, 0, 0, "GARRISONED");
                        }
                        return;
                    }
                    if !Self::can_traverse_tile(def.move_class, s.tile_type[ty * MAP_W + tx]) { return; }
                    let (sx, sy) = find_clear_formation_slot(
                        s,
                        (tx as i32) * TILE_PX + 8,
                        (ty as i32) * TILE_PX + 8,
                        s.tile_elev[ty * MAP_W + tx],
                        def.move_class,
                        &[],
                        false,
                    );
                    let uid = s.spawn_unit(team, cmd.unit_type, sx << FP_SHIFT, sy << FP_SHIFT, 1);
                    if uid >= 0 {
                        s.req[t_idx] -= final_cost;
                        self.push_event(VEV_FLOAT_TEXT, team, sx, sy - 10, 0, 0, 0, "DEPLOYED");
                    }
                } else {
                    let spec = s.map_spec();
                    let entries = if team == 0 { &spec.blue_entry } else { &spec.red_entry };
                    let target_ty = cmd.y_fp >> (FP_SHIFT + 4);
                    let mut best_e = entries[1];
                    let mut best_d = i32::MAX;
                    for &e in entries {
                        let d = (e.1 - target_ty).abs();
                        if d < best_d { best_d = d; best_e = e; }
                    }
                    let sx = (best_e.0 * TILE_PX + 8) << FP_SHIFT;
                    let sy = (best_e.1 * TILE_PX + 8) << FP_SHIFT;
                    let uid = s.spawn_unit(team, cmd.unit_type, sx, sy, 1);
                    if uid >= 0 {
                        s.req[t_idx] -= final_cost;
                        let slots = plan_move_formation(s, team, &[uid as u16], cmd.x_fp, cmd.y_fp);
                        for (u, tx, ty) in slots {
                            s.u_target_x[u] = tx;
                            s.u_target_y[u] = ty;
                            s.u_state[u] = STATE_ATTACK_MOVE;
                        }
                    }
                }
            }
            CMD_STRESS_TEST => {
                let per_side = if cmd.count > 0 { cmd.count as usize } else { 145 };
                s.stress_mode = 1;
                s.phase = PHASE_BATTLE;
                let types: [u8; 14] = [0, 0, 0, 1, 2, 3, 4, 5, 6, 6, 7, 8, 9, 10];
                let sectors = s.map_spec().sectors;
                for side in 0..2u8 {
                    for _ in 0..per_side {
                        let ut = types[s.rand_int(types.len() as i32) as usize];
                        let tx = if side == 0 { 6 + s.rand_int(26) } else { (MAP_W as i32) - 32 + s.rand_int(26) } as usize;
                        let ty = (6 + s.rand_int((MAP_H as i32) - 12)) as usize;
                        let tt = s.tile_type[ty * MAP_W + tx];
                        if TERRAIN_PROPS[tt as usize].blocks_veh && UNIT_DEFS[ut as usize].move_class != MOVE_AIR_DRONE {
                            continue;
                        }
                        let vet = s.rand_int(3) as u8;
                        let uid = s.spawn_unit(side, ut, ((tx as i32) * TILE_PX + 8) << FP_SHIFT, ((ty as i32) * TILE_PX + 8) << FP_SHIFT, vet);
                        if uid >= 0 {
                            let u = uid as usize;
                            let lane = 1 + s.rand_int(3) as usize;
                            let sec = &sectors[lane];
                            s.u_target_x[u] = ((sec.x_tiles + s.rand_int(11) - 5) * TILE_PX) << FP_SHIFT;
                            s.u_target_y[u] = ((sec.y_tiles + s.rand_int(11) - 5) * TILE_PX) << FP_SHIFT;
                            s.u_state[u] = STATE_ATTACK_MOVE;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn spawn_smoke(&mut self, s: &mut SimState, x_fp: i32, y_fp: i32, radius_px: i16, ttl: i16) {
        for k in 0..MAX_SMOKES {
            if s.s_active[k] == 0 {
                s.s_active[k] = 1;
                s.s_x[k] = x_fp;
                s.s_y[k] = y_fp;
                s.s_radius[k] = radius_px;
                s.s_ttl[k] = ttl;
                s.smoke_alive += 1;
                return;
            }
        }
    }

    fn spawn_fire(&mut self, s: &mut SimState, x_fp: i32, y_fp: i32, radius_px: i16, ttl: i16) {
        for k in 0..MAX_FIRES {
            if s.f_active[k] == 0 {
                s.f_active[k] = 1;
                s.f_x[k] = x_fp;
                s.f_y[k] = y_fp;
                s.f_radius[k] = radius_px;
                s.f_ttl[k] = ttl;
                s.fire_alive += 1;
                return;
            }
        }
    }

    /// Spawn a persistent charred vehicle wreck hulk that physically blocks vehicles/mechs,
    /// grants infantry cover, and burns with rising animated flames & oily dark smoke!
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_vehicle_wreck(
        &mut self,
        s: &mut SimState,
        unit_type: u8,
        team: u8,
        x_fp: i32,
        y_fp: i32,
        heading: i16,
        turret_heading: i16,
    ) {
        // Find free slot, or recycle the oldest cooled-down wreck if all 64 slots are full.
        let mut slot = None;
        for k in 0..MAX_WRECKS {
            if s.w_active[k] == 0 {
                slot = Some(k);
                break;
            }
        }
        let k = if let Some(idx) = slot {
            s.wreck_alive += 1;
            idx
        } else {
            let mut best_k = 0usize;
            let mut best_ttl = i32::MAX;
            for j in 0..MAX_WRECKS {
                let score = (s.w_smoke_ttl[j] as i32) + (s.w_burn_ttl[j] as i32) * 2;
                if score < best_ttl {
                    best_ttl = score;
                    best_k = j;
                }
            }
            // Restore recycled wreck's blocking tile cleanly so no ghost blocker remains
            if s.w_orig_tile[best_k] != 0xFF {
                let otx = ((s.w_x[best_k] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                let oty = ((s.w_y[best_k] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                let oidx = oty * MAP_W + otx;
                if s.tile_type[oidx] == TERRAIN_WRECK {
                    s.tile_type[oidx] = s.w_orig_tile[best_k];
                    s.terrain_ver += 1;
                }
            }
            best_k
        };

        let tx = ((x_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let ty = ((y_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let tidx = ty * MAP_W + tx;
        let cur_tt = s.tile_type[tidx];

        let mut orig_tile = 0xFFu8;
        if !matches!(cur_tt, TERRAIN_WATER | TERRAIN_BUILDING | TERRAIN_WALL | TERRAIN_WRECK) {
            orig_tile = cur_tt;
            s.tile_type[tidx] = TERRAIN_WRECK;
            s.terrain_ver += 1;

            // Nudge any surviving ground vehicle standing on the exact same tile onto an adjacent clear tile
            let cur_el = s.tile_elev[tidx];
            for u in 0..MAX_UNITS {
                if s.u_active[u] == 0 || s.u_state[u] == STATE_EMBARKED { continue; }
                let mc = UNIT_DEFS[s.u_type[u] as usize].move_class;
                if mc != MOVE_WHEEL && mc != MOVE_WALKER { continue; }
                let utx = ((s.u_x[u] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                let uty = ((s.u_y[u] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                if utx == tx && uty == ty {
                    for (dx, dy) in [(1i32, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)] {
                        let nx = tx as i32 + dx;
                        let ny = ty as i32 + dy;
                        if nx >= 1 && nx < MAP_W as i32 - 1 && ny >= 1 && ny < MAP_H as i32 - 1 {
                            let nidx = (ny as usize) * MAP_W + (nx as usize);
                            if Self::can_step_tile(mc, orig_tile, cur_el, s.tile_type[nidx], s.tile_elev[nidx]) {
                                let px = (nx * TILE_PX + 8) << FP_SHIFT;
                                let py = (ny * TILE_PX + 8) << FP_SHIFT;
                                s.u_x[u] = px;
                                s.u_y[u] = py;
                                s.u_prev_x[u] = px;
                                s.u_prev_y[u] = py;
                                break;
                            }
                        }
                    }
                }
            }
        }

        // Twist blown turret dramatically off hull axis for unmistakable destroyed silhouette!
        let twist = (28 + s.rand_int(44)) as i16 * if (s.rand_u32() & 1) == 0 { 1 } else { -1 };
        let burn_ttl: i16 = match unit_type {
            UTYPE_WALKER => 420, // ~21s roaring reactor & armor flames
            UTYPE_SUPPLY => 460, // ~23s ammo/fuel cookoff blaze
            UTYPE_APC => 340,    // ~17s APC engine & troop-bay fire
            _ => 360,            // ~18s IFV turret & engine fire
        };
        let smoke_ttl: i16 = match unit_type {
            UTYPE_WALKER => 840, // ~42s billowing oily black smoke plume
            UTYPE_SUPPLY => 860,
            UTYPE_APC => 720,    // ~36s smoke plume
            _ => 760,            // ~38s smoke plume
        };
        let sunken = cur_tt == TERRAIN_WATER;

        s.w_active[k] = 1;
        s.w_unit_type[k] = unit_type;
        s.w_team[k] = team;
        s.w_orig_tile[k] = orig_tile;
        s.w_heading[k] = heading;
        s.w_turret_heading[k] = (turret_heading + twist) & 255;
        s.w_burn_ttl[k] = if sunken { 90 } else { burn_ttl };
        s.w_smoke_ttl[k] = if sunken { 280 } else { smoke_ttl };
        s.w_x[k] = x_fp;
        s.w_y[k] = y_fp;
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_projectile(
        &mut self,
        s: &mut SimState,
        src: usize,
        tgt_unit: i16,
        tgt_bldg: i16,
        tx_fp: i32,
        ty_fp: i32,
        fam: u8,
        dmg: i16,
        supp: i16,
        pen: i16,
        spd: i32,
    ) {
        for i in 0..MAX_PROJ {
            if s.p_active[i] == 0 {
                let sx = s.u_x[src];
                let sy = s.u_y[src];
                let dx = (tx_fp - sx) >> FP_SHIFT;
                let dy = (ty_fp - sy) >> FP_SHIFT;
                let dist = isqrt((dx as i64) * (dx as i64) + (dy as i64) * (dy as i64)).max(1);
                let ttl = ((dist + spd - 1) / spd + 2).clamp(2, 48) as i16;
                s.p_active[i] = 1;
                s.p_team[i] = s.u_team[src];
                s.p_dmg_family[i] = fam;
                s.p_source_type[i] = s.u_type[src];
                s.p_source_unit[i] = src as i16;
                s.p_target_unit[i] = tgt_unit;
                s.p_target_bldg[i] = tgt_bldg;
                s.p_src_z[i] = Self::unit_firing_z_px(s, src);
                s.p_damage[i] = dmg;
                s.p_suppress[i] = supp;
                s.p_pen[i] = pen;
                s.p_ttl[i] = ttl;
                s.p_x[i] = sx;
                s.p_y[i] = sy;
                s.p_start_x[i] = sx;
                s.p_start_y[i] = sy;
                s.p_vx[i] = (((tx_fp - sx) as i64 * spd as i64) / dist as i64) as i32;
                s.p_vy[i] = (((ty_fp - sy) as i64 * spd as i64) / dist as i64) as i32;
                s.proj_alive += 1;
                return;
            }
        }
    }

    fn run_team_ai(&mut self, s: &mut SimState, team: u8) {
        crate::engine::ai::run_team_ai(self, s, team);
    }

    /// Execute ONE deterministic 20 Hz simulation tick!
    pub fn step_tick(&mut self, s: &mut SimState, commands: &[Command]) {
        self.ev_count = 0;

        if s.tick == 0 {
            self.last_ai_cmds_issued = [0; 2];
            self.total_ai_cmds_issued = [0; 2];
        }
        if s.tick <= self.last_sim_tick {
            self.flow_cache.invalidate_nav();
        }
        self.last_sim_tick = s.tick;

        for cmd in commands {
            self.apply_command(s, cmd);
        }

        if s.phase == PHASE_DEPLOY {
            if s.tick >= 1 && s.winner == -1 {
                if s.blue_ai == 1 && (s.deploy_ai_done & 1) == 0 {
                    crate::engine::ai::run_deploy_phase_ai(self, s, 0);
                    s.deploy_ai_done |= 1;
                }
                if self.enable_red_ai && (s.deploy_ai_done & 2) == 0 {
                    crate::engine::ai::run_deploy_phase_ai(self, s, 1);
                    s.deploy_ai_done |= 2;
                }
            }
            self.rebuild_spatial_grid(s);
            self.update_spotting(s, s.tick);
            if s.tick <= 2 || s.tick % 10 == 0 {
                Self::update_aoc_frontline_active(s, &self.active_units[..self.active_count]);
            }
            s.tick = s.tick.wrapping_add(1);
            return;
        }

        let tick = s.tick;

        // Cleanly freeze live battlefield simulation once a winner is decided while keeping
        // `s.tick` advancing so deterministic replay timelines and keyframe scrubbing stay contiguous.
        if s.winner != -1 {
            s.tick = tick.wrapping_add(1);
            return;
        }

        if s.blue_ai == 1 { self.run_team_ai(s, 0); }
        if self.enable_red_ai { self.run_team_ai(s, 1); }

        if tick > 0 && tick % INCOME_PULSE_TICKS == 0 {
            s.req[0] = (s.req[0] + INCOME_PULSE_REQ).min(MAX_REQ_BANK);
            s.req[1] = (s.req[1] + INCOME_PULSE_REQ).min(MAX_REQ_BANK);
        }

        self.rebuild_spatial_grid(s);
        self.update_smokes_and_fires(s);
        self.update_auras(s, tick);
        self.update_spotting(s, tick);
        self.update_units(s, tick);
        self.update_projectiles(s);

        if tick == 0 || tick % 20 == 0 {
            Self::update_aoc_frontline_active(s, &self.active_units[..self.active_count]);
        }
        if tick % 20 == 0 {
            self.update_sectors(s);
        }

        s.tick = tick.wrapping_add(1);
    }

    fn update_smokes_and_fires(&mut self, s: &mut SimState) {
        if s.smoke_alive > 0 {
            let mut rem = s.smoke_alive;
            for k in 0..MAX_SMOKES {
                if s.s_active[k] == 0 { continue; }
                rem -= 1;
                s.s_ttl[k] -= 1;
                if s.s_ttl[k] <= 0 {
                    s.s_active[k] = 0;
                    s.smoke_alive -= 1;
                }
                if rem <= 0 { break; }
            }
        }
        if s.fire_alive > 0 {
            let tick = s.tick;
            let mut rem = s.fire_alive;
            for k in 0..MAX_FIRES {
                if s.f_active[k] == 0 { continue; }
                rem -= 1;
                s.f_ttl[k] -= 1;
                if (tick & 7) == 0 {
                    let fx = s.f_x[k];
                    let fy = s.f_y[k];
                    let r_sq = (s.f_radius[k] as i32) * (s.f_radius[k] as i32);
                    let cx = (fx >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
                    let cy = (fy >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);
                    for gy in (cy - 1).max(0)..=(cy + 1).min(GRID_H as i32 - 1) {
                        for gx in (cx - 1).max(0)..=(cx + 1).min(GRID_W as i32 - 1) {
                            let mut u = self.cell_head[(gy as usize) * GRID_W + (gx as usize)];
                            while u != -1 {
                                let ui = u as usize;
                                let def = &UNIT_DEFS[s.u_type[ui] as usize];
                                if !def.is_air {
                                    let dx = (s.u_x[ui] - fx) >> FP_SHIFT;
                                    let dy = (s.u_y[ui] - fy) >> FP_SHIFT;
                                    if dx * dx + dy * dy <= r_sq {
                                        s.u_stress[ui] = (s.u_stress[ui] + 35).min(1000);
                                        if def.move_class == MOVE_INFANTRY {
                                            self.damage_unit(s, ui, 4, -1);
                                        }
                                    }
                                }
                                u = self.unit_next[ui];
                            }
                        }
                    }
                }
                if s.f_ttl[k] <= 0 {
                    s.f_active[k] = 0;
                    s.fire_alive -= 1;
                }
                if rem <= 0 { break; }
            }
        }
        if s.wreck_alive > 0 {
            let mut rem = s.wreck_alive;
            for k in 0..MAX_WRECKS {
                if s.w_active[k] == 0 { continue; }
                rem -= 1;
                if s.w_burn_ttl[k] > 0 {
                    s.w_burn_ttl[k] -= 1;
                }
                if s.w_smoke_ttl[k] > 0 {
                    s.w_smoke_ttl[k] -= 1;
                }
                if rem <= 0 { break; }
            }
        }
    }

    fn update_auras(&mut self, s: &mut SimState, tick: i32) {
        if (tick & 3) != 0 { return; }
        let mut emitters = [0u16; MAX_UNITS];
        let mut em_cnt = 0usize;
        for a in 0..self.active_count {
            let i = self.active_units[a] as usize;
            if s.u_active[i] == 0 { continue; }
            s.u_order_flags[i] &= !(FLAG_LEADER_AURA | FLAG_JAMMED);
            if s.u_state[i] != STATE_EMBARKED {
                let def = &UNIT_DEFS[s.u_type[i] as usize];
                if def.is_command || def.is_supply || def.is_jammer {
                    emitters[em_cnt] = i as u16;
                    em_cnt += 1;
                }
            }
        }
        for e_idx in 0..em_cnt {
            let i = emitters[e_idx] as usize;
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let team = s.u_team[i];
            let ux = s.u_x[i];
            let uy = s.u_y[i];
            let cx = (ux >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
            let cy = (uy >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);
            let rad = if def.is_jammer { 145 } else if def.is_command { 120 } else { 105 };
            let rad_sq = rad * rad;

            // Home Logistics Depot Restock: SUP rigs refill supply cargo inside their team's home hub!
            if def.is_supply && s.u_ammo[i] < def.ammo {
                let home = &s.map_spec().sectors[if team == 0 { 0 } else { 4 }];
                let hdx = (ux >> FP_SHIFT) - (home.x_tiles * TILE_PX + 8);
                let hdy = (uy >> FP_SHIFT) - (home.y_tiles * TILE_PX + 8);
                let hr = home.radius_tiles * TILE_PX + 24;
                if hdx * hdx + hdy * hdy <= hr * hr {
                    s.u_ammo[i] = (s.u_ammo[i] + 18).min(def.ammo);
                }
            }

            let target_team = if def.is_jammer { (team ^ 1) as usize } else { (team as usize) & 1 };
            for gy in (cy - 2).max(0)..=(cy + 2).min(GRID_H as i32 - 1) {
                for gx in (cx - 2).max(0)..=(cx + 2).min(GRID_W as i32 - 1) {
                    let mut j = self.cell_head_t[target_team][(gy as usize) * GRID_W + (gx as usize)];
                    while j != -1 {
                        let ji = j as usize;
                        if ji != i {
                            let dx = (s.u_x[ji] - ux) >> FP_SHIFT;
                            let dy = (s.u_y[ji] - uy) >> FP_SHIFT;
                            if dx * dx + dy * dy <= rad_sq {
                                if def.is_command {
                                    s.u_order_flags[ji] |= FLAG_LEADER_AURA;
                                    s.u_stress[ji] = (s.u_stress[ji] - 12).max(0);
                                } else if def.is_supply && s.u_ammo[i] > 0 {
                                    let jd = &UNIT_DEFS[s.u_type[ji] as usize];
                                    if !jd.is_supply {
                                        let mut used = 0i16;
                                        if s.u_hp[ji] < s.u_max_hp[ji] { s.u_hp[ji] = (s.u_hp[ji] + 6).min(s.u_max_hp[ji]); used += 2; }
                                        if s.u_ammo[ji] < jd.ammo { s.u_ammo[ji] = (s.u_ammo[ji] + 5).min(jd.ammo); used += 1; }
                                        if s.u_energy[ji] < 1000 { s.u_energy[ji] = (s.u_energy[ji] + 75).min(1000); used += 1; }
                                        if jd.era > 0 && s.u_era[ji] < jd.era && s.u_hp[ji] == s.u_max_hp[ji] && s.u_ammo[i] >= 30 && (tick & 31) == 0 {
                                            s.u_era[ji] += 1;
                                            used += 25;
                                        }
                                        s.u_stress[ji] = (s.u_stress[ji] - 28).max(0);
                                        if used > 0 {
                                            s.u_ammo[i] = (s.u_ammo[i] - used).max(0);
                                            if (tick & 7) == 0 {
                                                self.push_event(VEV_RESUPPLY, team, ux >> FP_SHIFT, uy >> FP_SHIFT, s.u_x[ji] >> FP_SHIFT, s.u_y[ji] >> FP_SHIFT, used, "");
                                            }
                                        }
                                    }
                                } else if def.is_jammer {
                                    s.u_order_flags[ji] |= FLAG_JAMMED;
                                    let jt = s.u_type[ji];
                                    if jt == UTYPE_DRONE || jt == UTYPE_WALKER || jt == UTYPE_PHASE {
                                        s.u_stress[ji] = (s.u_stress[ji] + 18).min(1000);
                                    }
                                }
                            }
                        }
                        j = self.unit_next_t[ji];
                    }
                }
            }
        }
    }

    fn update_spotting(&mut self, s: &mut SimState, tick: i32) {
        let mask = if s.unit_alive > 96 { 3 } else { 1 };
        let active_cnt = self.active_count;

        // Precompute observer optics * 22 & 3D optical elevation ONCE per tick for all active units!
        let mut max_team_opt = [0i32; 2];
        for a in 0..active_cnt {
            let u = self.active_units[a] as usize;
            if s.u_active[u] == 0 || s.u_state[u] == STATE_EMBARKED { continue; }
            let ut = (s.u_team[u] as usize) & 1;
            let def = &UNIT_DEFS[s.u_type[u] as usize];
            let fac = &FACTIONS[ut];
            let stories = Self::unit_garrison_stories(s, u);
            let mut optics = (def.optics * fac.optics_bonus_pct) / 100;
            if stories > 0 {
                optics = (optics * BLDG_OPTICS_PCT[stories]) / 100;
            }
            if (s.u_order_flags[u] & FLAG_JAMMED) != 0 {
                optics = (optics - 1519).max(900);
            }
            self.obs_optics[u] = optics * 22;
            if optics > max_team_opt[ut] {
                max_team_opt[ut] = optics;
            }
            let tx = ((s.u_x[u] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
            let ty = ((s.u_y[u] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
            self.obs_el[u] = s.tile_elev[ty * MAP_W + tx].saturating_add(stories as u8);
        }

        for a in 0..active_cnt {
            let i = self.active_units[a] as usize;
            if s.u_active[i] == 0 || s.u_state[i] == STATE_EMBARKED { continue; }
            if (((i as i32) + tick) & mask) != 0 { continue; }

            let my_team = s.u_team[i];
            let enemy_team = my_team ^ 1;
            let enemy_idx = (enemy_team as usize) & 1;
            let my_def = &UNIT_DEFS[s.u_type[i] as usize];
            let ux = s.u_x[i];
            let uy = s.u_y[i];
            let tile = s.tile_type[((uy >> (FP_SHIFT + 4)) as usize).min(MAP_H - 1) * MAP_W + ((ux >> (FP_SHIFT + 4)) as usize).min(MAP_W - 1)];
            let tgt_el = self.obs_el[i];
            let tgt_bldg = s.u_garrison_bldg[i];

            let mut stealth10 = my_def.stealth10;
            let in_air = my_def.is_air || s.u_state[i] == STATE_JUMPING;
            if !in_air {
                let conceal = if s.u_state[i] == STATE_GARRISONED { 30 } else { TERRAIN_PROPS[tile as usize].conceal_mul10 };
                stealth10 = (stealth10 * conceal) / 10;
                if Self::is_in_smoke(s, ux, uy) { stealth10 = (stealth10 * 45) / 10; }
            }
            if s.u_state[i] == STATE_PHASING { stealth10 *= 2; }
            if s.u_noise_timer[i] > 0 { stealth10 = (stealth10 >> 1).max(8); }
            else if s.u_vx[i] != 0 || s.u_vy[i] != 0 { stealth10 = ((stealth10 * 8) / 10).max(10); }

            let stealth_denom = stealth10 * 10;
            let mut max_spot_r = (max_team_opt[enemy_idx] * 22) / stealth_denom;
            if in_air { max_spot_r = max_spot_r.max(320); }
            max_spot_r = max_spot_r.clamp(36, 480);
            let max_spot_sq = max_spot_r * max_spot_r;
            // Tight spatial cell search radius derived from max enemy optics!
            let span = ((max_spot_r >> 7) + 1).min(3);

            let cx = (ux >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
            let cy = (uy >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);
            let mut seen = false;
            let mut spotted_by_blue_drone = false;

            let enemy_grid = &self.cell_head_t[enemy_idx];
            'outer: for gy in (cy - span).max(0)..=(cy + span).min(GRID_H as i32 - 1) {
                let row_g = (gy as usize) * GRID_W;
                for gx in (cx - span).max(0)..=(cx + span).min(GRID_W as i32 - 1) {
                    let mut obs = enemy_grid[row_g + (gx as usize)];
                    while obs != -1 {
                        let oi = obs as usize;
                        let dx = (s.u_x[oi] - ux) >> FP_SHIFT;
                        let dy = (s.u_y[oi] - uy) >> FP_SHIFT;
                        let d2 = dx * dx + dy * dy;
                        if d2 <= max_spot_sq {
                            let mut spot_dist = self.obs_optics[oi] / stealth_denom;
                            if in_air { spot_dist = spot_dist.max(320); }
                            spot_dist = spot_dist.clamp(36, 480);

                            if d2 <= spot_dist * spot_dist {
                                let obs_def = &UNIT_DEFS[s.u_type[oi] as usize];
                                if Self::has_line_of_sight_ext(
                                    s,
                                    s.u_x[oi], s.u_y[oi], self.obs_el[oi], s.u_garrison_bldg[oi],
                                    ux, uy, tgt_el, tgt_bldg,
                                    obs_def.is_air, in_air,
                                ) {
                                    seen = true;
                                    if enemy_team == 0 && obs_def.id == UTYPE_DRONE {
                                        spotted_by_blue_drone = true;
                                    }
                                    break 'outer;
                                }
                            }
                        }
                        obs = self.unit_next_t[oi];
                    }
                }
            }

            if seen {
                s.u_spotted[i] = 3;
                if spotted_by_blue_drone { s.obj_flags |= OBJ_SPOT_ENEMY; }
            } else {
                s.u_spotted[i] = 1 << my_team;
            }
        }
    }

    fn update_units(&mut self, s: &mut SimState, tick: i32) {
        let terrain_ver = s.terrain_ver;
        let active_cnt = self.active_count;

        for a in 0..active_cnt {
            let i = self.active_units[a] as usize;
            if s.u_active[i] == 0 { continue; }

            if s.u_state[i] == STATE_EMBARKED {
                let carrier = s.u_loaded_in[i];
                if carrier >= 0 && s.u_active[carrier as usize] != 0 {
                    let c = carrier as usize;
                    s.u_x[i] = s.u_x[c]; s.u_y[i] = s.u_y[c];
                    s.u_prev_x[i] = s.u_x[c]; s.u_prev_y[i] = s.u_y[c];
                    s.u_stress[i] = (s.u_stress[i] - 3).max(0);
                } else {
                    s.u_state[i] = STATE_IDLE;
                    s.u_loaded_in[i] = -1;
                }
                continue;
            }

            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let team = s.u_team[i];
            let fac = &FACTIONS[(team as usize) & 1];
            let enemy_team = team ^ 1;
            s.u_prev_x[i] = s.u_x[i];
            s.u_prev_y[i] = s.u_y[i];
            s.u_vx[i] = 0;
            s.u_vy[i] = 0;

            if s.u_reload_timer[i] > 0 { s.u_reload_timer[i] -= 1; }
            if s.u_special_cd[i] > 0 && ((s.u_order_flags[i] & FLAG_JAMMED) == 0 || (tick & 1) == 0) {
                s.u_special_cd[i] -= 1;
            }
            if s.u_noise_timer[i] > 0 { s.u_noise_timer[i] -= 1; }
            if s.u_energy[i] < 1000 {
                let regen = if (s.u_order_flags[i] & FLAG_JAMMED) != 0 { 1 } else { 3 + fac.energy_regen_add };
                s.u_energy[i] = (s.u_energy[i] + regen).min(1000);
            }

            let eff_vet = ((s.u_vet[i] as usize) + if (s.u_order_flags[i] & FLAG_LEADER_AURA) != 0 { 1 } else { 0 }).min(3);
            if s.u_stress[i] > 0 {
                s.u_stress[i] = (s.u_stress[i] - VET_REGEN_PER_TICK[eff_vet]).max(0);
            }

            if s.u_stress[i] >= 950 && s.u_state[i] != STATE_ROUTED && s.u_state[i] != STATE_JUMPING {
                let flee_x = if team == 0 { 2 * TILE_FP } else { ((MAP_W as i32) - 3) * TILE_FP };
                if s.u_garrison_bldg[i] >= 0 {
                    s.evacuate_unit_from_building(i, flee_x, s.u_y[i]);
                }
                s.u_state[i] = STATE_ROUTED;
                s.u_target_x[i] = flee_x;
                s.u_target_y[i] = s.u_y[i];
                s.u_target_unit[i] = -1;
                s.u_target_bldg[i] = BLDG_NONE;
                s.u_load_target[i] = -1;
                s.u_unload_bldg[i] = -1;
                s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST);
                self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 10, 0, 0, 0, "ROUTED!");
            } else if s.u_state[i] == STATE_ROUTED && s.u_stress[i] < 520 {
                s.u_state[i] = STATE_IDLE;
            }

            let st_val = s.u_stress[i];
            let coh: usize = if st_val < 250 { 0 } else if st_val < 500 { 1 } else if st_val < 750 { 2 } else if st_val < 950 { 3 } else { 4 };

            // Jetpack jump arc (supports rooftop garrison landing!)
            if s.u_state[i] == STATE_JUMPING {
                s.u_action_timer[i] -= 1;
                let total = (s.u_action_total[i].max(1)) as i64;
                let done = total - (s.u_action_timer[i] as i64);
                let sx = s.u_jump_start_x[i] as i64;
                let sy = s.u_jump_start_y[i] as i64;
                s.u_x[i] = (sx + (((s.u_target_x[i] as i64 - sx) * done) / total)) as i32;
                s.u_y[i] = (sy + (((s.u_target_y[i] as i64 - sy) * done) / total)) as i32;
                if s.u_action_timer[i] <= 0 {
                    s.u_x[i] = s.u_target_x[i];
                    s.u_y[i] = s.u_target_y[i];
                    s.u_state[i] = STATE_IDLE;
                    let rb = s.u_target_bldg[i];
                    s.u_target_bldg[i] = BLDG_NONE;
                    if rb != BLDG_NONE && s.garrison_unit_into_building(i, rb as usize) {
                        self.push_event(VEV_GARRISON, team, s.u_x[i] >> FP_SHIFT, s.u_y[i] >> FP_SHIFT, s.b_stories[rb as usize] as i32, 0, 0, "");
                        self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 12, 0, 0, 0, "ROOF DROP!");
                    }
                    self.push_event(VEV_JUMP_LAND, team, s.u_x[i] >> FP_SHIFT, s.u_y[i] >> FP_SHIFT, 40, 0, 0, "");
                    let cx = (s.u_x[i] >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
                    let cy = (s.u_y[i] >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);
                    let e_grid = &self.cell_head_t[(enemy_team as usize) & 1];
                    for gy in (cy - 1).max(0)..=(cy + 1).min(GRID_H as i32 - 1) {
                        for gx in (cx - 1).max(0)..=(cx + 1).min(GRID_W as i32 - 1) {
                            let mut e = e_grid[(gy as usize) * GRID_W + (gx as usize)];
                            while e != -1 {
                                let ei = e as usize;
                                let dx = (s.u_x[ei] - s.u_x[i]) >> FP_SHIFT;
                                let dy = (s.u_y[ei] - s.u_y[i]) >> FP_SHIFT;
                                if dx * dx + dy * dy <= 44 * 44 {
                                    s.u_stress[ei] = (s.u_stress[ei] + 195).min(1000);
                                }
                                e = self.unit_next_t[ei];
                            }
                        }
                    }
                }
                continue;
            }

            if s.u_state[i] == STATE_PHASING {
                s.u_action_timer[i] -= 1;
                if s.u_action_timer[i] <= 0 { s.u_state[i] = STATE_IDLE; }
            }

            let cur_tx = ((s.u_x[i] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
            let cur_ty = ((s.u_y[i] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
            let cur_tile_idx = cur_ty * MAP_W + cur_tx;
            let cur_tile = s.tile_type[cur_tile_idx];
            let cur_elev = s.tile_elev[cur_tile_idx];
            let cur_stories = Self::unit_garrison_stories(s, i);
            if cur_elev >= 2 || cur_stories >= 2 { s.u_order_flags[i] |= FLAG_HIGH_GROUND; }
            else { s.u_order_flags[i] &= !FLAG_HIGH_GROUND; }

            // Safety check: if a garrisoned unit's building collapsed, eject cleanly
            if s.u_state[i] == STATE_GARRISONED {
                let gb = s.u_garrison_bldg[i];
                if gb < 0 || (gb as usize) >= MAX_BUILDINGS || s.b_active[gb as usize] == 0 {
                    s.u_garrison_bldg[i] = -1;
                    s.u_state[i] = STATE_IDLE;
                }
            }

            // Check pending building entry (CMD_GARRISON arrival!)
            let mut bldg_attack_target: i16 = -1;
            if s.u_target_bldg[i] != BLDG_NONE {
                let tb = s.u_target_bldg[i] as usize;
                if tb >= MAX_BUILDINGS || s.b_active[tb] == 0 {
                    s.u_target_bldg[i] = BLDG_NONE;
                    s.u_order_flags[i] &= !FLAG_ATTACK_BLDG;
                    if s.u_state[i] == STATE_MOVE || s.u_state[i] == STATE_ATTACK_MOVE {
                        s.u_state[i] = STATE_IDLE;
                    }
                } else if (s.u_order_flags[i] & FLAG_ATTACK_BLDG) != 0 {
                    bldg_attack_target = tb as i16;
                } else if def.can_garrison && s.is_near_building_perimeter(i, tb) {
                    if s.garrison_unit_into_building(i, tb) {
                        let (bcx, bcy) = s.building_center_px(tb);
                        let st_tier = s.b_stories[tb].min(3) as usize;
                        let lbl = match st_tier {
                            3 => "SPIRE +38% RNG!",
                            2 => "GARRISON +24% RNG",
                            _ => "GARRISON +12% RNG",
                        };
                        self.push_event(VEV_GARRISON, team, bcx, bcy, st_tier as i32, 0, 0, "");
                        self.push_event(VEV_FLOAT_TEXT, team, bcx, bcy - 12, 0, 0, 0, lbl);
                    } else {
                        // Building filled up or became enemy-held while squad was en route!
                        s.u_target_bldg[i] = BLDG_NONE;
                        s.u_state[i] = STATE_IDLE;
                        self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 10, 0, 0, 0, "BLDG FULL!");
                    }
                }
            }

            // Pending WARNO Transport Boarding (auto-approach & auto-embark within 30 px!)
            if s.u_load_target[i] >= 0 {
                let trans = s.u_load_target[i] as usize;
                if trans >= MAX_UNITS
                    || s.u_active[trans] == 0
                    || s.u_team[trans] != team
                    || s.u_state[trans] == STATE_EMBARKED
                    || s.u_passenger_cnt[trans] >= UNIT_DEFS[s.u_type[trans] as usize].transport_cap
                {
                    s.u_load_target[i] = -1;
                    if s.u_state[i] == STATE_MOVE {
                        s.u_state[i] = STATE_IDLE;
                        s.u_target_x[i] = s.u_x[i];
                        s.u_target_y[i] = s.u_y[i];
                    }
                } else {
                    let dx = (s.u_x[trans] - s.u_x[i]) >> FP_SHIFT;
                    let dy = (s.u_y[trans] - s.u_y[i]) >> FP_SHIFT;
                    if dx * dx + dy * dy <= 30 * 30 {
                        if s.embark_unit(i, trans) {
                            self.push_event(
                                VEV_FLOAT_TEXT,
                                team,
                                s.u_x[trans] >> FP_SHIFT,
                                (s.u_y[trans] >> FP_SHIFT) - 12,
                                0, 0, 0,
                                "BOARDED!",
                            );
                            let more_loaders = s.u_passenger_cnt[trans] < UNIT_DEFS[s.u_type[trans] as usize].transport_cap
                                && (0..MAX_UNITS).any(|o| s.u_active[o] != 0 && s.u_load_target[o] == trans as i16);
                            if !more_loaders
                                && s.u_state[trans] == STATE_MOVE
                                && (s.u_order_flags[trans] & FLAG_UNLOAD_AT_DEST) == 0
                            {
                                let tdx = (s.u_target_x[trans] - s.u_x[trans]) >> FP_SHIFT;
                                let tdy = (s.u_target_y[trans] - s.u_y[trans]) >> FP_SHIFT;
                                if tdx * tdx + tdy * tdy <= 64 * 64 {
                                    s.u_state[trans] = STATE_IDLE;
                                    s.u_target_x[trans] = s.u_x[trans];
                                    s.u_target_y[trans] = s.u_y[trans];
                                }
                            }
                            continue;
                        }
                    } else {
                        s.u_target_x[i] = s.u_x[trans];
                        s.u_target_y[i] = s.u_y[trans];
                        if s.u_state[i] == STATE_IDLE {
                            s.u_state[i] = STATE_MOVE;
                        }
                    }
                }
            }

            // Target acquisition (enemies)
            let mut tgt = s.u_target_unit[i];
            if tgt >= 0 {
                let tu = tgt as usize;
                if s.u_active[tu] == 0 || s.u_state[tu] == STATE_EMBARKED || (s.u_spotted[tu] & (1 << team)) == 0 {
                    tgt = -1;
                    s.u_target_unit[i] = -1;
                }
            }
            if tgt == -1 && bldg_attack_target < 0 && def.range_px > 0 && coh < 4
                && ((((i as i32) + tick) & 3) == 0 || s.u_state[i] == STATE_IDLE || s.u_state[i] == STATE_GARRISONED)
            {
                tgt = self.find_best_target(s, i, def, team, enemy_team);
                if tgt >= 0 { s.u_target_unit[i] = tgt; }
            }

            let my_obs_el = cur_elev.saturating_add(cur_stories as u8);
            let mut can_fire_unit = false;
            let mut can_fire_bldg = false;
            let mut dist_to_tgt = 9999i32;

            if tgt >= 0 && def.range_px > 0 && s.u_ammo[i] > 0 && coh < 4 {
                let tu = tgt as usize;
                let dx_px = (s.u_x[tu] - s.u_x[i]) >> FP_SHIFT;
                let dy_px = (s.u_y[tu] - s.u_y[i]) >> FP_SHIFT;
                dist_to_tgt = isqrt((dx_px as i64) * (dx_px as i64) + (dy_px as i64) * (dy_px as i64));
                let tgt_air = UNIT_DEFS[s.u_type[tu] as usize].is_air || s.u_state[tu] == STATE_JUMPING;
                let t_tx = ((s.u_x[tu] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                let t_ty = ((s.u_y[tu] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                let t_el_base = s.tile_elev[t_ty * MAP_W + t_tx];
                let eff_range = if def.is_air {
                    def.range_px
                } else {
                    let base_r = (def.range_px * BLDG_RANGE_PCT[cur_stories]) / 100;
                    let ediff = (cur_elev as i32) - (t_el_base as i32);
                    let elev_pct = if ediff >= 2 { 122 } else if ediff == 1 { 112 } else if ediff == -1 { 94 } else if ediff <= -2 { 88 } else { 100 };
                    (base_r * elev_pct) / 100
                };
                if dist_to_tgt <= eff_range {
                    let tgt_obs_el = t_el_base.saturating_add(Self::unit_garrison_stories(s, tu) as u8);
                    if Self::has_line_of_sight_ext(
                        s,
                        s.u_x[i], s.u_y[i], my_obs_el, s.u_garrison_bldg[i],
                        s.u_x[tu], s.u_y[tu], tgt_obs_el, s.u_garrison_bldg[tu],
                        def.is_air, tgt_air,
                    ) {
                        can_fire_unit = true;
                    }
                }
            }

            // Direct building demolition check (CMD_ATTACK_BLDG!)
            if !can_fire_unit && bldg_attack_target >= 0 && def.range_px > 0 && s.u_ammo[i] > 0 && coh < 4 {
                let tb = bldg_attack_target as usize;
                let (bcx, bcy) = s.building_center_px(tb);
                let dx_px = bcx - (s.u_x[i] >> FP_SHIFT);
                let dy_px = bcy - (s.u_y[i] >> FP_SHIFT);
                dist_to_tgt = isqrt((dx_px as i64) * (dx_px as i64) + (dy_px as i64) * (dy_px as i64));
                let b_el = s.building_base_elev(tb);
                let eff_range = Self::unit_effective_range_px(s, i, b_el) + 14;
                if dist_to_tgt <= eff_range
                    && Self::has_line_of_sight_ext(
                        s,
                        s.u_x[i], s.u_y[i], my_obs_el, s.u_garrison_bldg[i],
                        bcx << FP_SHIFT, bcy << FP_SHIFT, b_el.saturating_add(s.b_stories[tb]), tb as i16,
                        def.is_air, false,
                    )
                {
                    can_fire_bldg = true;
                }
            }

            let can_fire = can_fire_unit || can_fire_bldg;
            let stop_to_fire = (can_fire_unit && s.u_state[i] == STATE_ATTACK_MOVE && def.move_class == MOVE_INFANTRY)
                || can_fire_bldg;

            // Flow-Field Driven Movement (garrisoned units stay put inside their building!)
            let (orig_target_x, orig_target_y) = (s.u_target_x[i], s.u_target_y[i]);
            let mut move_dist_px = 9999i32;
            if !stop_to_fire && (s.u_state[i] == STATE_MOVE || s.u_state[i] == STATE_ATTACK_MOVE || s.u_state[i] == STATE_ROUTED) {
                // Target sanitization: never let a non-garrison/non-boarding ground target stay trapped inside a building/wall!
                if !def.is_air && s.u_target_bldg[i] == BLDG_NONE && s.u_load_target[i] < 0 {
                    let tg_tx = ((s.u_target_x[i] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                    let tg_ty = ((s.u_target_y[i] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                    if !is_tile_passable(def.move_class, s.tile_type[tg_ty * MAP_W + tg_tx]) {
                        if let Some((sx_fp, sy_fp)) = Self::snap_passable_target(
                            s, def.move_class, tg_tx as i32, tg_ty as i32, cur_tx as i32, cur_ty as i32,
                        ) {
                            s.u_target_x[i] = sx_fp;
                            s.u_target_y[i] = sy_fp;
                        }
                    }
                }

                let dx_goal = s.u_target_x[i] - s.u_x[i];
                let dy_goal = s.u_target_y[i] - s.u_y[i];
                let gx_px = (dx_goal >> FP_SHIFT) as i64;
                let gy_px = (dy_goal >> FP_SHIFT) as i64;
                let dist_px = isqrt(gx_px * gx_px + gy_px * gy_px);
                move_dist_px = dist_px;

                let adj_wall = !def.is_air && (
                    (cur_tx + 1 < MAP_W && matches!(s.tile_type[cur_ty * MAP_W + cur_tx + 1], TERRAIN_BUILDING | TERRAIN_WALL))
                    || (cur_tx > 0 && matches!(s.tile_type[cur_ty * MAP_W + cur_tx - 1], TERRAIN_BUILDING | TERRAIN_WALL))
                    || (cur_ty + 1 < MAP_H && matches!(s.tile_type[(cur_ty + 1) * MAP_W + cur_tx], TERRAIN_BUILDING | TERRAIN_WALL))
                    || (cur_ty > 0 && matches!(s.tile_type[(cur_ty - 1) * MAP_W + cur_tx], TERRAIN_BUILDING | TERRAIN_WALL))
                );

                if dist_px <= 5 {
                    if s.u_state[i] != STATE_ROUTED {
                        s.u_state[i] = STATE_IDLE;
                        s.u_target_x[i] = s.u_x[i];
                        s.u_target_y[i] = s.u_y[i];
                        s.u_stall_ticks[i] = 0;
                    }
                } else {
                    // Anti-jitter crowd settling: if close to destination and an idle friendly squad
                    // already occupies the target spot (and we aren't trying to enter a building), settle cleanly!
                    let settle_r = if adj_wall { 28 } else { 22 };
                    let mut goal_occupied = false;
                    if !def.is_air && s.u_state[i] != STATE_ROUTED && s.u_target_bldg[i] == BLDG_NONE && s.u_load_target[i] < 0 && dist_px <= settle_r {
                        let cx = ((s.u_target_x[i] >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1)) as usize;
                        let cy = ((s.u_target_y[i] >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1)) as usize;
                        let mut o = self.cell_head_t[(team as usize) & 1][cy * GRID_W + cx];
                        while o != -1 {
                            let oi = o as usize;
                            if oi != i && s.u_state[oi] == STATE_IDLE && !UNIT_DEFS[s.u_type[oi] as usize].is_air {
                                let odx = (s.u_x[oi] - s.u_target_x[i]) >> FP_SHIFT;
                                let ody = (s.u_y[oi] - s.u_target_y[i]) >> FP_SHIFT;
                                if odx * odx + ody * ody < 18 * 18 {
                                    goal_occupied = true;
                                    break;
                                }
                            }
                            o = self.unit_next_t[oi];
                        }
                    }
                    if goal_occupied {
                        s.u_state[i] = STATE_IDLE;
                        s.u_target_x[i] = s.u_x[i];
                        s.u_target_y[i] = s.u_y[i];
                        s.u_stall_ticks[i] = 0;
                    } else {
                        let tp = &TERRAIN_PROPS[cur_tile as usize];
                        let mut t_spd = match def.move_class {
                            MOVE_INFANTRY => tp.speed_inf_pct,
                            MOVE_WHEEL => tp.speed_whl_pct,
                            MOVE_WALKER => tp.speed_wlk_pct,
                            _ => 100,
                        };
                        if t_spd <= 0 && def.move_class != MOVE_AIR_DRONE { t_spd = 35; }
                        // Authentic uphill slope drag when climbing onto ridges/plateaus!
                        if !def.is_air {
                            let probe_tx = ((s.u_x[i] + s.u_vx[i] * 3) >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1) as usize;
                            let probe_ty = ((s.u_y[i] + s.u_vy[i] * 3) >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1) as usize;
                            if s.tile_elev[probe_ty * MAP_W + probe_tx] > cur_elev {
                                let slope_pct = match def.move_class {
                                    MOVE_WHEEL => 78,
                                    MOVE_INFANTRY => 85,
                                    MOVE_WALKER => 88,
                                    _ => 100,
                                };
                                t_spd = (t_spd * slope_pct) / 100;
                            }
                        }
                        let spd_fp = ((def.speed_fp * t_spd * COHESION_SPEED_PCT[coh]) / 10000).max(32);
                        // Prevent final-approach overshoot oscillation
                        let eff_spd_fp = spd_fp.min((dist_px << FP_SHIFT).max(32));

                        let mut step_x = 0i32;
                        let mut step_y = 0i32;

                        // True 360-degree Any-Angle Navigation (Zero Building Jitter!):
                        //   1. Unobstructed sub-tile-clear line of sight (<= 512px) -> direct any-angle straight march!
                        //   2. Nearby obstacle (<= 10 tiles) -> Zero-alloc exact 1-tile 23x23 local Octile Dijkstra + sub-tile string pull!
                        //   3. Long-range -> 8x8/16x16 Smooth Octile Flow-Field + sub-tile-safe string-pulling lookahead!
                        let direct_sx = (((dx_goal as i64) * (eff_spd_fp as i64)) / ((dist_px as i64) << FP_SHIFT)) as i32;
                        let direct_sy = (((dy_goal as i64) * (eff_spd_fp as i64)) / ((dist_px as i64) << FP_SHIFT)) as i32;
                        let g_tx = ((s.u_target_x[i] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                        let g_ty = ((s.u_target_y[i] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;

                        let direct_px_clear = {
                            let pnx = (s.u_x[i] + direct_sx * 3).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                            let pny = (s.u_y[i] + direct_sy * 3).clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                            let p_idx = ((pny >> (FP_SHIFT + 4)) as usize) * MAP_W + ((pnx >> (FP_SHIFT + 4)) as usize);
                            Self::can_step_tile(def.move_class, cur_tile, cur_elev, s.tile_type[p_idx], s.tile_elev[p_idx])
                        };
                        let nav_pclass = if !def.is_air {
                            self.flow_cache.ensure_nav(&s.tile_type, &s.tile_elev, terrain_ver, def.move_class)
                        } else {
                            0
                        };
                        let direct_walk_ok = def.is_air
                            || (dist_px <= 512
                                && direct_px_clear
                                && Self::has_clear_walk_line_nav(
                                    s, def.move_class, self.flow_cache.nav_adj_mask(nav_pclass),
                                    cur_tx as i32, cur_ty as i32, g_tx as i32, g_ty as i32, true,
                                )
                                && Self::has_clear_subtile_ray(s, def.move_class, s.u_x[i], s.u_y[i], s.u_target_x[i], s.u_target_y[i]));

                        if !direct_walk_ok {
                            // 2A. Exact 1-tile local 23x23 obstacle avoidance when close to a building/wall:
                            // eliminates coarse 8x8 bucket-sink traps & corner ping-pong around urban blocks!
                            let mut used_local = false;
                            if (cur_tx as i32 - g_tx as i32).abs() <= 10 && (cur_ty as i32 - g_ty as i32).abs() <= 10 {
                                let (l_cnt, l_pts) = self.flow_cache.local_obstacle_lookahead(
                                    &s.tile_type, &s.tile_elev, terrain_ver, def.move_class,
                                    cur_tx as i32, cur_ty as i32, g_tx as i32, g_ty as i32,
                                );
                                if l_cnt > 0 {
                                    let mut chosen = l_pts[0];
                                    for k in (1..l_cnt).rev() {
                                        let (lx, ly) = l_pts[k];
                                        let wpx = (lx * TILE_PX + 8) << FP_SHIFT;
                                        let wpy = (ly * TILE_PX + 8) << FP_SHIFT;
                                        if Self::has_clear_subtile_ray(s, def.move_class, s.u_x[i], s.u_y[i], wpx, wpy) {
                                            chosen = (lx, ly);
                                            break;
                                        }
                                    }
                                    let wpx = (chosen.0 * TILE_PX + 8) << FP_SHIFT;
                                    let wpy = (chosen.1 * TILE_PX + 8) << FP_SHIFT;
                                    let ldx = wpx - s.u_x[i];
                                    let ldy = wpy - s.u_y[i];
                                    let ldx_q4 = ldx >> 4;
                                    let ldy_q4 = ldy >> 4;
                                    let llen = isqrt((ldx_q4 as i64) * (ldx_q4 as i64) + (ldy_q4 as i64) * (ldy_q4 as i64)).max(1);
                                    step_x = (((ldx_q4 as i64) * (eff_spd_fp as i64)) / (llen as i64)) as i32;
                                    step_y = (((ldy_q4 as i64) * (eff_spd_fp as i64)) / (llen as i64)) as i32;
                                    used_local = true;
                                }
                            }

                            if !used_local {
                                // 2B. Long-range 8x8 / 16x16 Smooth Octile Flow-Field + sub-tile-safe string pull!
                                let use_fine = false;
                                let slot = self.flow_cache.get_field_slot(
                                    &s.tile_type, &s.tile_elev, terrain_ver, def.move_class,
                                    if dist_px > 420 { ((g_tx & !15) + 8).min(MAP_W - 1) } else { g_tx },
                                    if dist_px > 420 { ((g_ty & !15) + 8).min(MAP_H - 1) } else { g_ty },
                                    use_fine,
                                );

                                let (svx, svy) = self.flow_cache.sample_smooth_dir(
                                    slot, s.u_x[i], s.u_y[i], &s.tile_type, &s.tile_elev, def.move_class,
                                );

                                let (la_cnt, la_pts) = self.flow_cache.trace_lookahead(slot, cur_tx as i32, cur_ty as i32, 8);
                                let mut steer_vx = svx;
                                let mut steer_vy = svy;
                                if la_cnt >= 2 {
                                    let adj_m = self.flow_cache.nav_adj_mask(nav_pclass);
                                    for k in (1..la_cnt).rev() {
                                        let (lx, ly) = la_pts[k];
                                        let wpx = (lx * TILE_PX + 8) << FP_SHIFT;
                                        let wpy = (ly * TILE_PX + 8) << FP_SHIFT;
                                        if Self::has_clear_walk_line_nav(s, def.move_class, adj_m, cur_tx as i32, cur_ty as i32, lx, ly, false)
                                            && Self::has_clear_subtile_ray(s, def.move_class, s.u_x[i], s.u_y[i], wpx, wpy)
                                        {
                                            let ldx = (wpx - s.u_x[i]) >> 4;
                                            let ldy = (wpy - s.u_y[i]) >> 4;
                                            let llen = isqrt((ldx as i64) * (ldx as i64) + (ldy as i64) * (ldy as i64)).max(1);
                                            let pvx = (ldx * 120) / llen;
                                            let pvy = (ldy * 120) / llen;
                                            steer_vx = (pvx * 3 + svx) / 4;
                                            steer_vy = (pvy * 3 + svy) / 4;
                                            break;
                                        }
                                    }
                                }

                                let vlen = isqrt((steer_vx as i64) * (steer_vx as i64) + (steer_vy as i64) * (steer_vy as i64));
                                if vlen > 0 {
                                    step_x = (((steer_vx as i64) * (eff_spd_fp as i64)) / (vlen as i64)) as i32;
                                    step_y = (((steer_vy as i64) * (eff_spd_fp as i64)) / (vlen as i64)) as i32;
                                    let test_nx = (s.u_x[i] + step_x).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                                    let test_ny = (s.u_y[i] + step_y).clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                                    let test_idx = ((test_ny >> (FP_SHIFT + 4)) as usize) * MAP_W + ((test_nx >> (FP_SHIFT + 4)) as usize);
                                    if !Self::can_step_tile(def.move_class, cur_tile, cur_elev, s.tile_type[test_idx], s.tile_elev[test_idx]) {
                                        let (fdx_i8, fdy_i8) = self.flow_cache.step_at(slot, cur_tile_idx);
                                        let fdx = fdx_i8 as i32;
                                        let fdy = fdy_i8 as i32;
                                        if fdx != 0 || fdy != 0 {
                                            let ncx = (((cur_tx as i32 + fdx) * TILE_PX) + 8) << FP_SHIFT;
                                            let ncy = (((cur_ty as i32 + fdy) * TILE_PX) + 8) << FP_SHIFT;
                                            let ndx = ncx - s.u_x[i];
                                            let ndy = ncy - s.u_y[i];
                                            let nd_px = isqrt(((ndx >> FP_SHIFT) as i64).pow(2) + ((ndy >> FP_SHIFT) as i64).pow(2)).max(1);
                                            step_x = (((ndx as i64) * (eff_spd_fp as i64)) / ((nd_px as i64) << FP_SHIFT)) as i32;
                                            step_y = (((ndy as i64) * (eff_spd_fp as i64)) / ((nd_px as i64) << FP_SHIFT)) as i32;
                                        }
                                    }
                                }
                            }
                        }

                        if step_x == 0 && step_y == 0 {
                            step_x = direct_sx;
                            step_y = direct_sy;
                        }

                        // Smooth Sub-Tile Building Wall-Gliding Cushion (3 px soft margin):
                        // Projects inward wall velocity cleanly along the facade so units glide past
                        // buildings instead of scraping, bouncing, or flickering headings!
                        let mut wall_clipped = false;
                        if adj_wall {
                            let lx_fp = s.u_x[i] & ((TILE_PX << FP_SHIFT) - 1);
                            let ly_fp = s.u_y[i] & ((TILE_PX << FP_SHIFT) - 1);
                            let east_blk = cur_tx + 1 < MAP_W && matches!(s.tile_type[cur_ty * MAP_W + cur_tx + 1], TERRAIN_BUILDING | TERRAIN_WALL);
                            let west_blk = cur_tx > 0 && matches!(s.tile_type[cur_ty * MAP_W + cur_tx - 1], TERRAIN_BUILDING | TERRAIN_WALL);
                            let south_blk = cur_ty + 1 < MAP_H && matches!(s.tile_type[(cur_ty + 1) * MAP_W + cur_tx], TERRAIN_BUILDING | TERRAIN_WALL);
                            let north_blk = cur_ty > 0 && matches!(s.tile_type[(cur_ty - 1) * MAP_W + cur_tx], TERRAIN_BUILDING | TERRAIN_WALL);

                            if east_blk && lx_fp >= 3328 && step_x > 0 {
                                step_x = if lx_fp >= 3648 && !west_blk { -20 } else { 0 };
                                wall_clipped = true;
                            } else if west_blk && lx_fp < 768 && step_x < 0 {
                                step_x = if lx_fp < 448 && !east_blk { 20 } else { 0 };
                                wall_clipped = true;
                            }
                            if south_blk && ly_fp >= 3328 && step_y > 0 {
                                step_y = if ly_fp >= 3648 && !north_blk { -20 } else { 0 };
                                wall_clipped = true;
                            } else if north_blk && ly_fp < 768 && step_y < 0 {
                                step_y = if ly_fp < 448 && !south_blk { 20 } else { 0 };
                                wall_clipped = true;
                            }
                        }

                        let nx = (s.u_x[i] + step_x).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                        let ny = (s.u_y[i] + step_y).clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                        let n_idx = ((ny >> (FP_SHIFT + 4)) as usize) * MAP_W + ((nx >> (FP_SHIFT + 4)) as usize);
                        if Self::can_step_tile(def.move_class, cur_tile, cur_elev, s.tile_type[n_idx], s.tile_elev[n_idx]) {
                            s.u_x[i] = nx; s.u_y[i] = ny;
                            s.u_vx[i] = step_x; s.u_vy[i] = step_y;
                        } else {
                            wall_clipped = true;
                            let min_slide = (eff_spd_fp / 5).max(24);
                            let ix_only = cur_ty * MAP_W + ((nx >> (FP_SHIFT + 4)) as usize);
                            let iy_only = ((ny >> (FP_SHIFT + 4)) as usize) * MAP_W + cur_tx;
                            if step_x.abs() >= min_slide
                                && Self::can_step_tile(def.move_class, cur_tile, cur_elev, s.tile_type[ix_only], s.tile_elev[ix_only])
                            {
                                s.u_x[i] = nx; s.u_vx[i] = step_x; s.u_vy[i] = 0;
                            } else if step_y.abs() >= min_slide
                                && Self::can_step_tile(def.move_class, cur_tile, cur_elev, s.tile_type[iy_only], s.tile_elev[iy_only])
                            {
                                s.u_y[i] = ny; s.u_vx[i] = 0; s.u_vy[i] = step_y;
                            } else {
                                s.u_vx[i] = 0; s.u_vy[i] = 0;
                            }
                        }

                        // Real-progress stall & damped heading updates (eliminates alternating wall-bounce jitter!)
                        let moved_fp = (s.u_x[i] - s.u_prev_x[i]).abs() + (s.u_y[i] - s.u_prev_y[i]).abs();
                        let ax_after = ((s.u_target_x[i] - s.u_x[i]) >> FP_SHIFT) as i64;
                        let ay_after = ((s.u_target_y[i] - s.u_y[i]) >> FP_SHIFT) as i64;
                        let dist_after_px = isqrt(ax_after * ax_after + ay_after * ay_after);
                        move_dist_px = dist_after_px;

                        let made_real_progress = dist_after_px < dist_px || (!wall_clipped && moved_fp >= 56);
                        let min_turn_fp = if wall_clipped { 72 } else { 48 };
                        if moved_fp >= min_turn_fp && (s.u_vx[i] != 0 || s.u_vy[i] != 0) {
                            let move_ang = atan2_256(s.u_vy[i], s.u_vx[i]);
                            let desired = if (s.u_order_flags[i] & FLAG_REVERSE) != 0 { (move_ang + 128) & 255 } else { move_ang };
                            let diff = angle_diff_256(s.u_heading[i], desired);
                            if diff.abs() >= if wall_clipped { 10 } else { 6 } {
                                let tr = if wall_clipped { 6 } else if def.id == UTYPE_WALKER { 8 } else { 14 };
                                s.u_heading[i] = if diff > tr { (s.u_heading[i] + tr) & 255 }
                                    else if diff < -tr { (s.u_heading[i] - tr) & 255 }
                                    else { desired };
                            }
                        }

                        if made_real_progress {
                            s.u_stall_ticks[i] = 0;
                        } else if s.u_state[i] != STATE_ROUTED && s.u_target_bldg[i] == BLDG_NONE && s.u_load_target[i] < 0 {
                            s.u_stall_ticks[i] = s.u_stall_ticks[i].saturating_add(1);
                            let stall_limit = if dist_after_px <= 56 {
                                10
                            } else if (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) != 0 {
                                60
                            } else if wall_clipped {
                                22
                            } else {
                                32
                            };
                            if s.u_stall_ticks[i] >= stall_limit {
                                s.u_state[i] = STATE_IDLE;
                                s.u_target_x[i] = s.u_x[i];
                                s.u_target_y[i] = s.u_y[i];
                                s.u_vx[i] = 0;
                                s.u_vy[i] = 0;
                                s.u_stall_ticks[i] = 0;
                            }
                        }
                    }
                }
            } else {
                s.u_stall_ticks[i] = 0;
            }

            // Pending WARNO Unload-At-Position / Auto-Garrison Arrival (`CMD_UNLOAD_AT`)!
            if (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) != 0 {
                let udx = (orig_target_x - s.u_x[i]) >> FP_SHIFT;
                let udy = (orig_target_y - s.u_y[i]) >> FP_SHIFT;
                let u_dist_sq = (udx as i64) * (udx as i64) + (udy as i64) * (udy as i64);
                let ub = s.u_unload_bldg[i];
                let near_bldg = if ub >= 0 && (ub as usize) < MAX_BUILDINGS && s.b_active[ub as usize] != 0 {
                    let b = ub as usize;
                    let ux = s.u_x[i] >> FP_SHIFT;
                    let uy = s.u_y[i] >> FP_SHIFT;
                    let x0 = s.b_x[b] as i32 * TILE_PX;
                    let y0 = s.b_y[b] as i32 * TILE_PX;
                    let x1 = x0 + s.b_w[b] as i32 * TILE_PX;
                    let y1 = y0 + s.b_h[b] as i32 * TILE_PX;
                    let bx_d = if ux < x0 { x0 - ux } else if ux > x1 { ux - x1 } else { 0 };
                    let by_d = if uy < y0 { y0 - uy } else if uy > y1 { uy - y1 } else { 0 };
                    bx_d * bx_d + by_d * by_d <= 32 * 32
                } else {
                    false
                };
                let stopped_near = s.u_state[i] == STATE_IDLE && u_dist_sq <= 56 * 56;
                if u_dist_sq <= 26 * 26 || near_bldg || stopped_near {
                    let target_b = if ub >= 0 && (ub as usize) < MAX_BUILDINGS && s.b_active[ub as usize] != 0 {
                        ub
                    } else {
                        -1
                    };
                    let dropped = s.disembark_all(i, target_b);
                    s.u_state[i] = STATE_IDLE;
                    s.u_target_x[i] = s.u_x[i];
                    s.u_target_y[i] = s.u_y[i];
                    s.u_stall_ticks[i] = 0;
                    if dropped > 0 {
                        let px = s.u_x[i] >> FP_SHIFT;
                        let py = s.u_y[i] >> FP_SHIFT;
                        if team == 0 { s.obj_flags |= OBJ_SMOKE_OR_DROP; }
                        self.push_event(VEV_UNLOAD, team, px, py, dropped as i32, 0, 0, "");
                        let lbl = if target_b >= 0 && s.b_team[target_b as usize] == team as i8 {
                            "DROP & GARRISON!"
                        } else {
                            "UNLOADED!"
                        };
                        self.push_event(VEV_FLOAT_TEXT, team, px, py - 12, 0, 0, 0, lbl);
                    }
                }
            }

            // Proportional Dead-Zoned Soft Separation + Frontline Combat Dispersion:
            //   - Idle units only separate if genuinely overlapping (< 12px), then sleep dead-still!
            //   - Moving units hitting enemy contact or the shifting AoC frontline widen separation
            //     (28px) so advancing battlegroups automatically fan off roads into broad skirmish lines!
            if !def.is_air && s.u_state[i] != STATE_GARRISONED {
                let is_idle = s.u_state[i] == STATE_IDLE;
                let near_front = !is_idle
                    && ((tgt >= 0 && dist_to_tgt <= 360)
                        || cur_tile == TERRAIN_ROAD && s.aoc_at_world(s.u_x[i] >> FP_SHIFT, s.u_y[i] >> FP_SHIFT).abs() <= 180);
                let sep_r_q4: i32 = if is_idle { 12 * 16 } else if near_front { 28 * 16 } else { 18 * 16 };
                let sep_r_sq: i64 = (sep_r_q4 as i64) * (sep_r_q4 as i64);
                let cx = ((s.u_x[i] >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1)) as usize;
                let cy = ((s.u_y[i] >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1)) as usize;
                let mut o = self.cell_head[cy * GRID_W + cx];
                let mut push_x: i32 = 0;
                let mut push_y: i32 = 0;
                let mut pushed = 0;
                while o != -1 && pushed < 4 {
                    let oi = o as usize;
                    if oi != i && s.u_state[oi] != STATE_GARRISONED && !UNIT_DEFS[s.u_type[oi] as usize].is_air {
                        let ddx = (s.u_x[i] - s.u_x[oi]) / 16; // symmetric Q4 (1/16 px)!
                        let ddy = (s.u_y[i] - s.u_y[oi]) / 16;
                        let d_sq = (ddx as i64) * (ddx as i64) + (ddy as i64) * (ddy as i64);
                        if d_sq < sep_r_sq {
                            if d_sq == 0 {
                                push_x += if (i & 1) == 0 { 48 } else { -48 };
                                push_y += if (i & 2) == 0 { 48 } else { -48 };
                            } else {
                                let d = isqrt(d_sq).max(1);
                                let overlap = sep_r_q4 - d;
                                let mag = ((overlap * 9) / 16).clamp(16, if near_front { 96 } else { 72 });
                                push_x += (ddx * mag) / d;
                                push_y += (ddy * mag) / d;
                            }
                            pushed += 1;
                        }
                    }
                    o = self.unit_next[oi];
                }
                if push_x != 0 || push_y != 0 {
                    // Damp separation near final arrival so it never fights the goal into a pull-push loop!
                    let cap = if !is_idle && move_dist_px <= 26 { 32 } else { 88 };
                    let px_clamped = push_x.clamp(-cap, cap);
                    let py_clamped = push_y.clamp(-cap, cap);
                    let nx = (s.u_x[i] + px_clamped).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                    let ny = (s.u_y[i] + py_clamped).clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                    let nt_idx = ((ny >> (FP_SHIFT + 4)) as usize) * MAP_W + ((nx >> (FP_SHIFT + 4)) as usize);
                    let mut final_x = s.u_x[i];
                    let mut final_y = s.u_y[i];
                    // Never jam a unit within 2px of a building wall; slide smoothly along the open axis instead!
                    if Self::can_step_tile(def.move_class, cur_tile, cur_elev, s.tile_type[nt_idx], s.tile_elev[nt_idx])
                        && !Self::too_close_to_building(s, nx, ny, 512)
                    {
                        final_x = nx;
                        final_y = ny;
                    } else {
                        let ix_only = cur_ty * MAP_W + ((nx >> (FP_SHIFT + 4)) as usize);
                        let iy_only = ((ny >> (FP_SHIFT + 4)) as usize) * MAP_W + cur_tx;
                        if px_clamped.abs() >= 18
                            && Self::can_step_tile(def.move_class, cur_tile, cur_elev, s.tile_type[ix_only], s.tile_elev[ix_only])
                            && !Self::too_close_to_building(s, nx, s.u_y[i], 512)
                        {
                            final_x = nx;
                        } else if py_clamped.abs() >= 18
                            && Self::can_step_tile(def.move_class, cur_tile, cur_elev, s.tile_type[iy_only], s.tile_elev[iy_only])
                            && !Self::too_close_to_building(s, s.u_x[i], ny, 512)
                        {
                            final_y = ny;
                        }
                    }
                    if final_x != s.u_x[i] || final_y != s.u_y[i] {
                        s.u_x[i] = final_x;
                        s.u_y[i] = final_y;
                        // Keep idle target synced so idle separation never creates fake drift!
                        if is_idle {
                            s.u_target_x[i] = final_x;
                            s.u_target_y[i] = final_y;
                        }
                    }
                }
            }

            // Combat & Firing (both enemy squads and direct building demolition!)
            if can_fire {
                let (aim_tx, aim_ty) = if can_fire_unit {
                    let tu = tgt as usize;
                    (s.u_x[tu], s.u_y[tu])
                } else {
                    let (bcx, bcy) = s.building_center_px(bldg_attack_target as usize);
                    (bcx << FP_SHIFT, bcy << FP_SHIFT)
                };
                let aim_ang = atan2_256(aim_ty - s.u_y[i], aim_tx - s.u_x[i]);
                if angle_diff_256(s.u_turret_heading[i], aim_ang).abs() >= 3 {
                    s.u_turret_heading[i] = aim_ang;
                }
                if s.u_vx[i] == 0 && s.u_vy[i] == 0 {
                    let diff = angle_diff_256(s.u_heading[i], aim_ang);
                    if diff.abs() >= 5 {
                        let tr = if def.id == UTYPE_WALKER { 6 } else { 14 };
                        s.u_heading[i] = if diff > tr { (s.u_heading[i] + tr) & 255 }
                            else if diff < -tr { (s.u_heading[i] - tr) & 255 }
                            else { aim_ang };
                    }
                }

                if s.u_reload_timer[i] == 0 {
                    if s.u_aim_timer[i] == 0 {
                        s.u_aim_timer[i] = (((def.aim_ticks as i32) * COHESION_RELOAD_PCT[coh]) / 100).max(2) as i16;
                    } else {
                        s.u_aim_timer[i] -= 1;
                        if s.u_aim_timer[i] == 0 {
                            if can_fire_unit {
                                self.fire_weapon(s, i, tgt as usize, def, dist_to_tgt, coh, eff_vet);
                            } else {
                                self.fire_weapon_at_building(s, i, bldg_attack_target as usize, def, coh, eff_vet);
                            }
                        }
                    }
                }
            } else {
                s.u_aim_timer[i] = 0;
            }
        }
    }

    fn find_best_target(&self, s: &SimState, unit_id: usize, def: &UnitDef, my_team: u8, enemy_team: u8) -> i16 {
        let ux = s.u_x[unit_id];
        let uy = s.u_y[unit_id];
        let cx = (ux >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
        let cy = (uy >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);
        let stories = Self::unit_garrison_stories(s, unit_id);
        let max_eff_r = ((def.range_px * BLDG_RANGE_PCT[stories]) / 100) * 110 / 100;
        let span = (max_eff_r >> 7) + 1;
        let my_tx = ((ux >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let my_ty = ((uy >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let cur_elev = s.tile_elev[my_ty * MAP_W + my_tx];
        let obs_el = cur_elev.saturating_add(stories as u8);
        let obs_bldg = s.u_garrison_bldg[unit_id];
        let spot_mask = 1u8 << my_team;

        // Hoist all 4 possible elevation-scaled squared weapon ranges ONCE before scanning cells!
        let mut eff_r_sq_by_el = [0i32; 4];
        let mut max_r_sq = 0i32;
        if def.is_air {
            let r2 = def.range_px * def.range_px;
            eff_r_sq_by_el = [r2; 4];
            max_r_sq = r2;
        } else {
            let base_rng = (def.range_px * BLDG_RANGE_PCT[stories]) / 100;
            for te in 0..4usize {
                let ediff = (cur_elev as i32) - (te as i32);
                let elev_pct = if ediff >= 2 {
                    122
                } else if ediff == 1 {
                    112
                } else if ediff == -1 {
                    94
                } else if ediff <= -2 {
                    88
                } else {
                    100
                };
                let r = (base_rng * elev_pct) / 100;
                let r2 = r * r;
                eff_r_sq_by_el[te] = r2;
                if r2 > max_r_sq { max_r_sq = r2; }
            }
        }

        let has_aa = def.dmg_family == DMG_AA_FLAK || def.alt_dmg_family == DMG_AA_FLAK;
        let has_at = def.dmg_family == DMG_KINETIC_AP || def.alt_dmg_family == DMG_HEAT_AT;
        let is_sniper = def.id == UTYPE_SNIPER;

        let mut best: i16 = -1;
        let mut best_score = -1i32;
        let enemy_grid = &self.cell_head_t[(enemy_team as usize) & 1];

        for gy in (cy - span).max(0)..=(cy + span).min(GRID_H as i32 - 1) {
            let row_g = (gy as usize) * GRID_W;
            for gx in (cx - span).max(0)..=(cx + span).min(GRID_W as i32 - 1) {
                let mut e = enemy_grid[row_g + (gx as usize)];
                while e != -1 {
                    let ei = e as usize;
                    if (s.u_spotted[ei] & spot_mask) != 0 {
                        let dx = (s.u_x[ei] - ux) >> FP_SHIFT;
                        let dy = (s.u_y[ei] - uy) >> FP_SHIFT;
                        let d_sq = dx * dx + dy * dy;
                        if d_sq <= max_r_sq {
                            let e_tx = ((s.u_x[ei] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                            let e_ty = ((s.u_y[ei] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                            let e_el = s.tile_elev[e_ty * MAP_W + e_tx];
                            if d_sq <= eff_r_sq_by_el[(e_el as usize).min(3)] {
                                let e_def = &UNIT_DEFS[s.u_type[ei] as usize];
                                let e_air = e_def.is_air || s.u_state[ei] == STATE_JUMPING;
                                // Compute score BEFORE expensive 3D Bresenham LOS — skips ~80% of LOS raycasts!
                                let mut score = 80000 - d_sq;
                                if e_air && has_aa { score += 40000; }
                                if e_def.front_armor > 0 && has_at { score += 20000; }
                                if e_def.is_command && is_sniper { score += 35000; }
                                if score > best_score {
                                    let tgt_el = e_el.saturating_add(Self::unit_garrison_stories(s, ei) as u8);
                                    if Self::has_line_of_sight_ext(
                                        s,
                                        ux, uy, obs_el, obs_bldg,
                                        s.u_x[ei], s.u_y[ei], tgt_el, s.u_garrison_bldg[ei],
                                        def.is_air, e_air,
                                    ) {
                                        best_score = score;
                                        best = e;
                                    }
                                }
                            }
                        }
                    }
                    e = self.unit_next_t[ei];
                }
            }
        }
        best
    }

    fn fire_weapon(&mut self, s: &mut SimState, src: usize, tgt: usize, def: &UnitDef, dist_px: i32, coh: usize, eff_vet: usize) {
        let tgt_def = &UNIT_DEFS[s.u_type[tgt] as usize];
        let tgt_air = tgt_def.is_air || s.u_state[tgt] == STATE_JUMPING;

        let (mut fam, mut base_dmg, mut pen) = (def.dmg_family, def.damage as i32, def.pen);
        if (tgt_def.front_armor > 0 || s.u_state[tgt] == STATE_GARRISONED) && def.alt_pen > def.pen {
            // Use heavy HE / AT munitions against armor OR fortified garrisoned buildings!
            fam = def.alt_dmg_family; base_dmg = def.alt_damage as i32; pen = def.alt_pen;
        } else if tgt_air && def.alt_dmg_family == DMG_AA_FLAK {
            fam = def.alt_dmg_family; base_dmg = def.alt_damage as i32; pen = def.alt_pen;
        }

        if def.squad_size > 1 {
            let max_hp = s.u_max_hp[src].max(1) as i32;
            let sz = def.squad_size as i32;
            let alive_men = (((s.u_hp[src] as i32) * sz + max_hp - 1) / max_hp).clamp(1, sz);
            base_dmg = ((base_dmg * alive_men) / sz).max(2);
        }

        let shock_cqb = def.special == SpecialKind::Shock && dist_px <= 55;
        if shock_cqb { base_dmg = (base_dmg * 115) / 100; }

        let mut extra_supp = 0i16;
        if s.u_state[src] == STATE_PHASING {
            base_dmg = (base_dmg * 130) / 100;
            extra_supp = 110;
            s.u_state[src] = STATE_IDLE;
        }

        if s.u_last_target[src] == tgt as i16 {
            s.u_successive[src] = (s.u_successive[src] + 1).min(10);
        } else {
            s.u_last_target[src] = tgt as i16;
            s.u_successive[src] = 0;
        }

        let stories = Self::unit_garrison_stories(s, src);
        let eff_max_r = Self::unit_effective_range_px(s, src, 1).max(1);
        let mut acc = def.base_acc + VET_ACC_ADD[eff_vet] + BLDG_ACC_ADD[stories] + (s.u_successive[src] as i32) * 3;
        let ratio100 = (dist_px * 100) / eff_max_r;
        if ratio100 <= 20 { acc += 40; } else if ratio100 <= 45 { acc += 22; } else if ratio100 <= 70 { acc += 10; }
        if s.u_vx[src] != 0 || s.u_vy[src] != 0 {
            acc -= if def.id == UTYPE_WALKER || def.id == UTYPE_IFV || def.id == UTYPE_APC || def.is_air { 10 } else { 28 };
        }
        if (s.u_order_flags[src] & FLAG_JAMMED) != 0 { acc -= 20; }
        let s_el = Self::unit_optical_elev(s, src);
        let t_el = Self::unit_optical_elev(s, tgt);
        if !def.is_air && s_el > t_el { acc += 10; }
        acc = ((acc * COHESION_ACC_PCT[coh]) / 100).clamp(10, 96);

        let hit = s.rand_int(100) < acc;
        let mut reload = ((def.reload_ticks as i32) * COHESION_RELOAD_PCT[coh] * VET_RELOAD_PCT[eff_vet]) / 10000;
        if shock_cqb { reload = (reload * 85) / 100; }
        s.u_reload_timer[src] = reload.max(4) as i16;
        s.u_ammo[src] = (s.u_ammo[src] - 1).max(0);
        s.u_noise_timer[src] = def.noise_ticks;

        let proj_spd = if fam == DMG_KINETIC_AP || fam == DMG_SMALL_ARMS { 18 } else { 11 };
        let dmg_out = if hit { base_dmg as i16 } else { 0 };
        let supp_out = if hit { def.suppress + extra_supp } else { (((def.suppress as i32) * 35) / 100) as i16 };
        self.spawn_projectile(s, src, tgt as i16, -1, s.u_x[tgt], s.u_y[tgt], fam, dmg_out, supp_out, pen, proj_spd);
        self.push_event(VEV_MUZZLE, s.u_team[src], s.u_x[src] >> FP_SHIFT, s.u_y[src] >> FP_SHIFT, s.u_x[tgt] >> FP_SHIFT, s.u_y[tgt] >> FP_SHIFT, fam as i16, "");
    }

    /// Direct demolition fire against a standing building (uses unit's heaviest explosive/AT/AP round!)
    fn fire_weapon_at_building(&mut self, s: &mut SimState, src: usize, b: usize, def: &UnitDef, coh: usize, eff_vet: usize) {
        if b >= MAX_BUILDINGS || s.b_active[b] == 0 { return; }
        let (fam, base_dmg, pen) = if matches!(def.alt_dmg_family, DMG_HE_BLAST | DMG_HEAT_AT | DMG_KINETIC_AP | DMG_AUTOCANNON) {
            (def.alt_dmg_family, def.alt_damage as i32, def.alt_pen)
        } else {
            (def.dmg_family, def.damage as i32, def.pen)
        };
        let reload = ((def.reload_ticks as i32) * COHESION_RELOAD_PCT[coh] * VET_RELOAD_PCT[eff_vet]) / 10000;
        s.u_reload_timer[src] = reload.max(4) as i16;
        s.u_ammo[src] = (s.u_ammo[src] - 1).max(0);
        s.u_noise_timer[src] = def.noise_ticks;

        let (bcx, bcy) = s.building_center_px(b);
        let proj_spd = if fam == DMG_KINETIC_AP || fam == DMG_SMALL_ARMS { 18 } else { 11 };
        self.spawn_projectile(
            s, src, -1, b as i16,
            bcx << FP_SHIFT, bcy << FP_SHIFT,
            fam, base_dmg.max(6) as i16, def.suppress, pen, proj_spd,
        );
        self.push_event(VEV_MUZZLE, s.u_team[src], s.u_x[src] >> FP_SHIFT, s.u_y[src] >> FP_SHIFT, bcx, bcy, fam as i16, "");
    }

    fn update_projectiles(&mut self, s: &mut SimState) {
        if s.proj_alive == 0 { return; }
        let mut rem = s.proj_alive;
        for i in 0..MAX_PROJ {
            if s.p_active[i] == 0 { continue; }
            rem -= 1;
            s.p_x[i] += s.p_vx[i];
            s.p_y[i] += s.p_vy[i];
            s.p_ttl[i] -= 1;

            let mut hit_now = false;
            let tgt_u = s.p_target_unit[i];
            let tgt_b = s.p_target_bldg[i];

            if tgt_u >= 0 {
                let tu = tgt_u as usize;
                if s.u_active[tu] != 0 && s.u_state[tu] != STATE_EMBARKED {
                    let dx = (s.u_x[tu] - s.p_x[i]) >> FP_SHIFT;
                    let dy = (s.u_y[tu] - s.p_y[i]) >> FP_SHIFT;
                    if dx * dx + dy * dy <= 14 * 14 {
                        self.resolve_projectile_impact(s, i, tu);
                        hit_now = true;
                    }
                }
            } else if tgt_b >= 0 {
                let tb = tgt_b as usize;
                if tb < MAX_BUILDINGS && s.b_active[tb] != 0 {
                    let (bcx, bcy) = s.building_center_px(tb);
                    let dx = bcx - (s.p_x[i] >> FP_SHIFT);
                    let dy = bcy - (s.p_y[i] >> FP_SHIFT);
                    if dx * dx + dy * dy <= 20 * 20 {
                        let fam = s.p_dmg_family[i];
                        let dmg = s.p_damage[i] as i32;
                        let team = s.p_team[i];
                        let src_u = s.p_source_unit[i];
                        self.damage_building(s, tb, dmg, fam, team, src_u, bcx, bcy, true);
                        hit_now = true;
                    }
                } else {
                    hit_now = true;
                }
            }

            if hit_now || s.p_ttl[i] <= 0 || s.p_x[i] < 0 || s.p_x[i] >= WORLD_W_FP || s.p_y[i] < 0 || s.p_y[i] >= WORLD_H_FP {
                s.p_active[i] = 0;
                s.proj_alive -= 1;
            }
            if rem <= 0 { break; }
        }
    }

    /// Apply structural damage to multi-tile building `b`; collapses entire building into
    /// smoking `TERRAIN_RUIN` rubble at 0 HP and crushes/ejects all garrisoned squads!
    #[allow(clippy::too_many_arguments)]
    fn damage_building(
        &mut self,
        s: &mut SimState,
        b: usize,
        raw_dmg: i32,
        fam: u8,
        attacker_team: u8,
        src_unit: i16,
        ix: i32,
        iy: i32,
        splash_garrison: bool,
    ) {
        if b >= MAX_BUILDINGS || s.b_active[b] == 0 { return; }

        let struct_dmg: i16 = match fam {
            DMG_HE_BLAST   => ((raw_dmg * 150) / 100).max(28) as i16,
            DMG_KINETIC_AP => ((raw_dmg * 135) / 100).max(24) as i16,
            DMG_HEAT_AT    => ((raw_dmg * 130) / 100).max(22) as i16,
            DMG_AUTOCANNON => ((raw_dmg * 95) / 100).max(14) as i16,
            DMG_EMP_PHASE  => ((raw_dmg * 60) / 100).max(8) as i16,
            _              => ((raw_dmg * 25) / 100).max(3) as i16,
        };

        self.push_event(VEV_BLDG_HIT, attacker_team, ix, iy, 0, 0, struct_dmg, "");

        // Direct structural bombardment also concusses any enemy garrison taking shelter inside!
        if splash_garrison && s.b_occ_cnt[b] > 0 && s.b_team[b] != attacker_team as i8 {
            let splash_dmg = ((raw_dmg * 30) / 100).max(3) as i16;
            for u in 0..MAX_UNITS {
                if s.u_active[u] != 0 && s.u_state[u] == STATE_GARRISONED && s.u_garrison_bldg[u] == b as i16 {
                    s.u_stress[u] = (s.u_stress[u] + 55).min(1000);
                    self.damage_unit(s, u, splash_dmg, src_unit);
                }
            }
        }

        if s.b_hp[b] > struct_dmg {
            s.b_hp[b] -= struct_dmg;
            // Sync tile_hp across footprint for consistency
            let bx = s.b_x[b] as usize;
            let by = s.b_y[b] as usize;
            let bw = s.b_w[b] as usize;
            let bh = s.b_h[b] as usize;
            let hp_u16 = s.b_hp[b].max(1) as u16;
            for ty in by..(by + bh) {
                for tx in bx..(bx + bw) {
                    s.tile_hp[ty * MAP_W + tx] = hp_u16;
                }
            }
            if matches!(fam, DMG_HE_BLAST | DMG_HEAT_AT) && s.rand_int(100) < 18 {
                self.spawn_fire(s, ix << FP_SHIFT, iy << FP_SHIFT, 22, 140);
            }
        } else {
            // CATASTROPHIC WHOLE-BUILDING COLLAPSE!
            let (bcx, bcy) = s.building_center_px(b);
            let bx = s.b_x[b] as usize;
            let by = s.b_y[b] as usize;
            let bw = s.b_w[b] as usize;
            let bh = s.b_h[b] as usize;

            s.b_active[b] = 0;
            s.b_hp[b] = 0;
            s.b_occ_cnt[b] = 0;
            s.b_team[b] = -1;

            for ty in by..(by + bh) {
                for tx in bx..(bx + bw) {
                    let tidx = ty * MAP_W + tx;
                    s.tile_type[tidx] = TERRAIN_RUIN;
                    s.tile_bldg[tidx] = BLDG_NONE;
                    s.tile_hp[tidx] = 0;
                }
            }
            s.terrain_ver += 1;

            // Eject & crush every squad garrisoned inside + clear orders targeting this building!
            for u in 0..MAX_UNITS {
                if s.u_active[u] == 0 { continue; }
                if s.u_unload_bldg[u] == b as i16 {
                    s.u_unload_bldg[u] = -1;
                }
                if s.u_target_bldg[u] == b as u16 {
                    s.u_target_bldg[u] = BLDG_NONE;
                    s.u_order_flags[u] &= !FLAG_ATTACK_BLDG;
                    if s.u_state[u] == STATE_MOVE || s.u_state[u] == STATE_ATTACK_MOVE {
                        s.u_state[u] = STATE_IDLE;
                    }
                }
                if s.u_garrison_bldg[u] == b as i16 {
                    s.u_garrison_bldg[u] = -1;
                    s.u_garrison_slot[u] = 0;
                    s.u_state[u] = STATE_IDLE;
                    s.u_stress[u] = (s.u_stress[u] + 450).min(1000);
                    let crush = (((s.u_max_hp[u] as i32) * 45) / 100).max(20) as i16;
                    self.damage_unit(s, u, crush, src_unit);
                }
            }

            // Spawn smoking collapse dust cloud + rubble fire + collapse audio/VFX!
            self.spawn_fire(s, bcx << FP_SHIFT, bcy << FP_SHIFT, 26, 180);
            self.spawn_smoke(s, bcx << FP_SHIFT, bcy << FP_SHIFT, 38, 110);
            self.push_event(VEV_BUILDING_COLLAPSE, attacker_team, bcx, bcy, (bw * TILE_PX as usize) as i32, 0, 0, "");
            self.push_event(VEV_FLOAT_TEXT, attacker_team, bcx, bcy - 14, 0, 0, 0, "COLLAPSED!");
        }
    }

    fn resolve_projectile_impact(&mut self, s: &mut SimState, p_idx: usize, tgt: usize) {
        let tgt_def = &UNIT_DEFS[s.u_type[tgt] as usize];
        let fam = s.p_dmg_family[p_idx];
        let mut dmg = s.p_damage[p_idx] as i32;
        let mut supp = s.p_suppress[p_idx] as i32;
        let mut pen = s.p_pen[p_idx] as i32;
        let team = s.p_team[p_idx];
        let src_u = s.p_source_unit[p_idx];
        let tx = s.u_x[tgt] >> FP_SHIFT;
        let ty = s.u_y[tgt] >> FP_SHIFT;
        let tile_idx = ((s.u_y[tgt] >> (FP_SHIFT + 4)) as usize).min(MAP_H - 1) * MAP_W
            + ((s.u_x[tgt] >> (FP_SHIFT + 4)) as usize).min(MAP_W - 1);
        let tile = s.tile_type[tile_idx];

        if dmg > 0 && tgt_def.front_armor > 0 {
            let incoming = atan2_256(s.p_start_y[p_idx] - s.u_y[tgt], s.p_start_x[p_idx] - s.u_x[tgt]);
            let diff = angle_diff_256(s.u_heading[tgt], incoming).abs();
            let (armor, arc_lbl) = if diff > 92 { (tgt_def.rear_armor as i32, "REAR PEN!") }
                else if diff > 42 { (tgt_def.side_armor as i32, "SIDE PEN!") }
                else { (tgt_def.front_armor as i32, "") };

            if fam == DMG_KINETIC_AP {
                let sx = (s.p_start_x[p_idx] - s.u_x[tgt]) >> FP_SHIFT;
                let sy = (s.p_start_y[p_idx] - s.u_y[tgt]) >> FP_SHIFT;
                let d_px = isqrt((sx as i64) * (sx as i64) + (sy as i64) * (sy as i64));
                let src_max = UNIT_DEFS[s.p_source_type[p_idx] as usize].range_px;
                if d_px < src_max { pen += (src_max - d_px) / 32; }
            }

            if fam == DMG_HEAT_AT && s.u_era[tgt] > 0 {
                s.u_era[tgt] -= 1;
                dmg = (dmg >> 1).max(4);
                self.push_event(VEV_FLOAT_TEXT, team, tx, ty - 10, 0, 0, 0, "ERA BLOCK!");
            }

            if fam == DMG_SMALL_ARMS {
                dmg = if armor >= 3 { 0 } else { (dmg >> 2).max(1) };
            } else if fam == DMG_KINETIC_AP || fam == DMG_HEAT_AT || fam == DMG_AUTOCANNON {
                if pen < armor {
                    dmg = 0;
                    supp = (supp * 40) / 100;
                    self.push_event(VEV_BOUNCE, team, tx, ty, 0, 0, 0, "");
                    self.push_event(VEV_FLOAT_TEXT, team, tx, ty - 10, 0, 0, 0, "BOUNCE");
                } else {
                    let over = (pen - armor).min(8);
                    dmg = (dmg * (100 + over * 10)) / 100;
                    if !arc_lbl.is_empty() {
                        if team == 0 { s.obj_flags |= OBJ_PHASE_FLANK; }
                        self.push_event(VEV_FLOAT_TEXT, team, tx, ty - 10, 0, 0, 0, arc_lbl);
                    }
                }
            } else if fam == DMG_EMP_PHASE {
                s.u_energy[tgt] = (s.u_energy[tgt] - 250).max(0);
                supp += 120;
            }
        }

        // Cover reduction (garrisoned troops enjoy 45% dmg taken = 55% fortified cover!)
        let garrison_b = s.u_garrison_bldg[tgt];
        if dmg > 0 && tgt_def.move_class == MOVE_INFANTRY && s.u_state[tgt] != STATE_JUMPING {
            let cov_pct = if garrison_b >= 0 { 45 } else { TERRAIN_PROPS[tile as usize].inf_dmg_pct };
            dmg = ((dmg * cov_pct) / 100).max(1);
        }

        let eff_vet = ((s.u_vet[tgt] as usize) + if (s.u_order_flags[tgt] & FLAG_LEADER_AURA) != 0 { 1 } else { 0 }).min(3);
        let final_supp = ((supp * VET_SUPP_TAKEN_PCT[eff_vet]) / 100) as i16;
        s.u_stress[tgt] = (s.u_stress[tgt] + final_supp).min(1000);

        // Collateral structural damage to the building when firing heavy ordnance at garrisoned troops!
        if garrison_b >= 0 && matches!(fam, DMG_HE_BLAST | DMG_AUTOCANNON | DMG_KINETIC_AP | DMG_HEAT_AT) {
            self.damage_building(s, garrison_b as usize, dmg.max(14), fam, team, src_u, tx, ty, false);
        }

        let flam = TERRAIN_PROPS[tile as usize].flammability_pct;
        if flam > 0 && (fam == DMG_HE_BLAST || fam == DMG_HEAT_AT) && s.rand_int(100) < (flam >> 2) {
            self.spawn_fire(s, s.u_x[tgt], s.u_y[tgt], 24, 160);
        }

        if dmg > 0 && s.u_active[tgt] != 0 {
            self.push_event(VEV_HIT, team, tx, ty, 0, 0, dmg as i16, "");
            self.damage_unit(s, tgt, dmg as i16, src_u);
        }
    }

    fn damage_unit(&mut self, s: &mut SimState, tgt: usize, dmg: i16, src_id: i16) {
        if s.u_active[tgt] == 0 { return; }
        s.u_hp[tgt] -= dmg;
        if s.u_hp[tgt] <= 0 {
            let dead_team = s.u_team[tgt];
            let tx = s.u_x[tgt] >> FP_SHIFT;
            let ty = s.u_y[tgt] >> FP_SHIFT;
            let dead_def = &UNIT_DEFS[s.u_type[tgt] as usize];
            let is_heavy = dead_def.front_armor > 0;

            // Free garrison slot cleanly if unit died inside a standing building!
            if s.u_garrison_bldg[tgt] >= 0 {
                let gb = s.u_garrison_bldg[tgt] as usize;
                s.u_garrison_bldg[tgt] = -1;
                s.decrement_building_occ(gb);
            }

            // Bail out ALL embarked passengers if a transport dies!
            if s.u_passenger_cnt[tgt] > 0 || s.u_passenger[tgt] >= 0 {
                let mut bailed: Vec<usize> = Vec::with_capacity(4);
                for u in 0..MAX_UNITS {
                    if s.u_active[u] != 0 && s.u_loaded_in[u] == tgt as i16 {
                        bailed.push(u);
                    }
                }
                s.disembark_all(tgt, -1);
                if !bailed.is_empty() {
                    for p in bailed {
                        s.u_hp[p] = (((s.u_hp[p] as i32) * 45) / 100).max(10) as i16;
                        s.u_stress[p] = (s.u_stress[p] + 550).min(1000);
                    }
                    self.push_event(VEV_FLOAT_TEXT, dead_team, tx, ty - 12, 0, 0, 0, "BAILED OUT!");
                }
            }
            // Clear any infantry that were running to board this destroyed transport
            for u in 0..MAX_UNITS {
                if s.u_active[u] != 0 && s.u_load_target[u] == tgt as i16 {
                    s.u_load_target[u] = -1;
                }
            }

            let dead_x_fp = s.u_x[tgt];
            let dead_y_fp = s.u_y[tgt];
            let dead_heading = s.u_heading[tgt];
            let dead_turret = s.u_turret_heading[tgt];
            let dead_ammo = s.u_ammo[tgt];

            s.u_active[tgt] = 0;
            s.u_hp[tgt] = 0;
            s.unit_alive -= 1;
            s.kills[(dead_team ^ 1) as usize] += 1;
            self.push_event(VEV_EXPLOSION, dead_team ^ 1, tx, ty, if is_heavy { 28 } else { 14 }, dead_def.id as i32, 0, "");
            if matches!(dead_def.id, UTYPE_IFV | UTYPE_WALKER | UTYPE_SUPPLY | UTYPE_APC) {
                self.spawn_vehicle_wreck(s, dead_def.id, dead_team, dead_x_fp, dead_y_fp, dead_heading, dead_turret);
            }
            if dead_def.is_supply && dead_ammo > 100 {
                self.spawn_fire(s, dead_x_fp, dead_y_fp, 30, 180);
            }
            if src_id >= 0 {
                let su = src_id as usize;
                if s.u_active[su] != 0 && s.u_vet[su] < 3 && (is_heavy || s.rand_int(3) == 0) {
                    s.u_vet[su] += 1;
                }
            }
        }
    }

    /// Tactical control force weight for unit `i`, rewarding fortified buildings, wooded strongpoints,
    /// and elevated ridge positions while penalizing exposed highway stacking!
    /// Returns `(power, is_fortified_in_terrain)`.
    #[inline]
    pub fn unit_control_power(s: &SimState, i: usize) -> (i32, bool) {
        if i >= MAX_UNITS || s.u_active[i] == 0 {
            return (0, false);
        }
        let st = s.u_state[i];
        if st == STATE_ROUTED || st == STATE_EMBARKED {
            return (0, false);
        }
        let ut = s.u_type[i];
        let base = match ut {
            UTYPE_WALKER => 55,
            UTYPE_IFV => 34,
            UTYPE_COMMAND => 32,
            UTYPE_PHASE | UTYPE_JETPACK => 26,
            UTYPE_BREACHER => 24,
            UTYPE_APC => 22,
            UTYPE_JAMMER => 20,
            UTYPE_SNIPER => 18,
            UTYPE_DRONE => 12,
            _ => 0, // Unarmed Supply Rig does not project combat Area of Control
        };
        if base == 0 {
            return (0, false);
        }
        let hp_pct = (45 + (55 * s.u_hp[i].max(1) as i32) / s.u_max_hp[i].max(1) as i32).clamp(45, 100);
        let coh_pct = if s.u_stress[i] < 300 {
            100
        } else if s.u_stress[i] < 650 {
            82
        } else {
            55
        };
        let mut pwr = (base * hp_pct * coh_pct) / 10000;
        let tx = ((s.u_x[i] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let ty = ((s.u_y[i] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let idx = ty * MAP_W + tx;
        let tt = s.tile_type[idx];
        let el = s.tile_elev[idx];
        let mut fortified = false;

        if st == STATE_GARRISONED {
            pwr = (pwr * 165) / 100;
            fortified = true;
        } else if !UNIT_DEFS[ut as usize].is_air {
            match tt {
                TERRAIN_DENSE_COVER => {
                    pwr = (pwr * 145) / 100;
                    fortified = true;
                }
                TERRAIN_LIGHT_COVER | TERRAIN_RUIN | TERRAIN_WRECK => {
                    pwr = (pwr * 125) / 100;
                    if UNIT_DEFS[ut as usize].move_class == MOVE_INFANTRY {
                        fortified = true;
                    }
                }
                TERRAIN_ROAD => {
                    pwr = (pwr * 90) / 100;
                }
                _ => {}
            }
            if el >= 2 {
                pwr = (pwr * 120) / 100;
                fortified = true;
            }
        }
        (pwr.max(1), fortified)
    }

    /// Deterministic fixed-point update of the WARNO/SD2 Dynamic Area-of-Control (AoC) grid (`60x60`)
    /// around EVERY encroaching unit + owned strategic areas -> produces a live shifting frontline!
    fn update_aoc_frontline_active(s: &mut SimState, active: &[u16]) {
        // Exact 32-bit reciprocal multipliers for denom in {37, 50, 65} (zero `idiv` inside AoC splatter!)
        const RECIP_37: u64 = ((1u64 << 32) + 36) / 37;
        const RECIP_50: u64 = ((1u64 << 32) + 49) / 50;
        const RECIP_65: u64 = ((1u64 << 32) + 64) / 65;

        let mut field = [0i32; AOC_CELLS];

        // 1. Owned uncontested Strategic Control Areas provide a mild territorial baseline anchor
        for ay in 0..AOC_H {
            let ty = (ay << AOC_TILE_SHIFT) + 2;
            let row_t = ty * MAP_W;
            let row_a = ay * AOC_W;
            for ax in 0..AOC_W {
                let tx = (ax << AOC_TILE_SHIFT) + 2;
                let z = s.tile_zone[row_t + tx];
                if z >= 0 {
                    let k = z as usize;
                    if s.sec_contested[k] == 0 {
                        if s.sec_owner[k] == 0 {
                            field[row_a + ax] += 110;
                        } else if s.sec_owner[k] == 1 {
                            field[row_a + ax] -= 110;
                        }
                    }
                }
            }
        }

        // 2. Every active non-routed combat/recon/command unit projects dynamic Area of Control around itself!
        for &u16_idx in active {
            let i = u16_idx as usize;
            if s.u_active[i] == 0 { continue; }
            let (pwr, fortified) = Self::unit_control_power(s, i);
            if pwr <= 0 { continue; }
            let sign = if s.u_team[i] == 0 { 1i32 } else { -1i32 };
            let ut = s.u_type[i];
            let (r_cells, recip): (i32, u64) = match ut {
                UTYPE_COMMAND => (8, RECIP_65),
                UTYPE_WALKER | UTYPE_DRONE | UTYPE_SNIPER => (7, RECIP_50),
                _ => if fortified { (7, RECIP_50) } else { (6, RECIP_37) },
            };
            let r_sq = r_cells * r_cells;
            let cx = ((s.u_x[i] >> (FP_SHIFT + 4 + AOC_TILE_SHIFT)).clamp(0, AOC_W as i32 - 1)) as i32;
            let cy = ((s.u_y[i] >> (FP_SHIFT + 4 + AOC_TILE_SHIFT)).clamp(0, AOC_H as i32 - 1)) as i32;
            let y0 = (cy - r_cells).max(0);
            let y1 = (cy + r_cells).min(AOC_H as i32 - 1);
            let x0 = (cx - r_cells).max(0);
            let x1 = (cx + r_cells).min(AOC_W as i32 - 1);
            let peak = (pwr * 18) as u64;
            let denom = r_sq + 1;

            for ay in y0..=y1 {
                let dy = ay - cy;
                let dy2 = dy * dy;
                let row_a = (ay as usize) * AOC_W;
                for ax in x0..=x1 {
                    let dx = ax - cx;
                    let d2 = dx * dx + dy2;
                    if d2 > r_sq { continue; }
                    let falloff = ((peak * ((denom - d2) as u64) * recip) >> 32) as i32;
                    field[row_a + (ax as usize)] += sign * falloff;
                }
            }
        }

        // 3. Smooth deterministic temporal blend & compute map territory control % (`s.aoc_pct`)
        let snap = s.tick <= 2 || s.phase == PHASE_DEPLOY;
        let mut blue_cells = 0i32;
        let mut red_cells = 0i32;
        for idx in 0..AOC_CELLS {
            let tgt = field[idx].clamp(-1000, 1000);
            let blended = if snap {
                tgt
            } else {
                (s.aoc_val[idx] as i32 * 2 + tgt) / 3
            };
            let v = blended.clamp(-1000, 1000) as i16;
            s.aoc_val[idx] = v;
            if v >= 24 {
                blue_cells += 1;
            } else if v <= -24 {
                red_cells += 1;
            }
        }
        s.aoc_pct[0] = ((blue_cells * 100) / (AOC_CELLS as i32)).clamp(0, 100);
        s.aoc_pct[1] = ((red_cells * 100) / (AOC_CELLS as i32)).clamp(0, 100);
    }

    /// Live WARNO Conquest Victory Point gain per second for `(Blue, Red)`:
    /// Pure net Control-Zone value difference (`weight_blue - weight_red` VP/s) across uncontested
    /// sectors (`+1 / +2 / +3 / +4`), with ZERO phantom off-zone points and ZERO hidden multipliers!
    ///   - Equal zone value held -> `(0, 0)` deadlock (neither side scores until gaining a real edge!)
    ///   - `+1` net edge -> `+1 VP/s` (~33m to 2000); `+3` upper hand -> `+3 VP/s` (~11m);
    ///     `+5..+7` dominance -> `+5..+7 VP/s` (~5-7m); Total Conquest (all 5/5 zones) adds `+5 VP/s` finish!
    pub fn conquest_vp_rates(s: &SimState) -> (i32, i32) {
        let sectors = s.map_spec().sectors;
        let mut weight_held = [0i32; 2];
        let mut owned_cnt = [0usize; 2];
        for (k, sec) in sectors.iter().enumerate() {
            if s.sec_contested[k] == 0 {
                if s.sec_owner[k] == 0 {
                    weight_held[0] += sec.vp_weight;
                    owned_cnt[0] += 1;
                } else if s.sec_owner[k] == 1 {
                    weight_held[1] += sec.vp_weight;
                    owned_cnt[1] += 1;
                }
            }
        }

        let diff = weight_held[0] - weight_held[1];
        if diff > 0 {
            let bonus = if owned_cnt[0] == NUM_SECTORS { 5 } else { 0 };
            (diff + bonus, 0)
        } else if diff < 0 {
            let bonus = if owned_cnt[1] == NUM_SECTORS { 5 } else { 0 };
            (0, (-diff) + bonus)
        } else {
            (0, 0)
        }
    }

    fn update_sectors(&mut self, s: &mut SimState) {
        let sectors = s.map_spec().sectors;
        let mut cv_in = [[0i32; 2]; NUM_SECTORS];
        let mut in_force = [[0i32; 2]; NUM_SECTORS];
        let mut ring_force = [[0i32; 2]; NUM_SECTORS];
        let mut ring_quads = [[0u8; 2]; NUM_SECTORS];
        let mut fort_cnt = [[0i32; 2]; NUM_SECTORS];

        // Single-pass O(active) census of all units against exact flat-edged Control Areas (`tile_zone`)
        // AND their 14-tile surrounding encirclement rings (`tile_zone_ring`)!
        for a in 0..self.active_count {
            let i = self.active_units[a] as usize;
            if s.u_active[i] == 0 { continue; }
            let team = (s.u_team[i] as usize) & 1;
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            if s.u_state[i] == STATE_ROUTED || s.u_state[i] == STATE_EMBARKED {
                continue;
            }
            let ux = s.u_x[i] >> FP_SHIFT;
            let uy = s.u_y[i] >> FP_SHIFT;
            let (pwr, fortified) = Self::unit_control_power(s, i);

            let z = s.zone_at_world(ux, uy);
            if z >= 0 && (z as usize) < NUM_SECTORS {
                let k = z as usize;
                if def.is_command {
                    cv_in[k][team] += 1;
                }
                in_force[k][team] += pwr;
                if fortified {
                    fort_cnt[k][team] += 1;
                }
            } else {
                let rz = s.zone_ring_at_world(ux, uy);
                if rz >= 0 && (rz as usize) < NUM_SECTORS && pwr > 0 {
                    let k = rz as usize;
                    // Flanking / surrounding force projects 45% tactical pressure onto the Control Area!
                    ring_force[k][team] += (pwr * 45) / 100;
                    let sx = sectors[k].x_tiles * TILE_PX + 8;
                    let sy = sectors[k].y_tiles * TILE_PX + 8;
                    let dx = ux - sx;
                    let dy = uy - sy;
                    let qbit: u8 = if dx.abs() >= dy.abs() {
                        if dx >= 0 { 1 } else { 2 }
                    } else if dy >= 0 {
                        4
                    } else {
                        8
                    };
                    ring_quads[k][team] |= qbit;
                }
            }
        }

        for (k, sec) in sectors.iter().enumerate() {
            let sx = sec.x_tiles * TILE_PX + 8;
            let sy = sec.y_tiles * TILE_PX + 8;

            // Encirclement Overmatch: holding >= 3 cardinal sides around a Control Area grants +35% force pressure!
            let b_quads = ring_quads[k][0].count_ones();
            let r_quads = ring_quads[k][1].count_ones();
            let mut eff_b = in_force[k][0] + ring_force[k][0];
            let mut eff_r = in_force[k][1] + ring_force[k][1];
            s.sec_encircled[k] = -1;
            if b_quads >= 3 && eff_b > eff_r {
                eff_b = (eff_b * 135) / 100;
                s.sec_encircled[k] = 0;
            } else if r_quads >= 3 && eff_r > eff_b {
                eff_r = (eff_r * 135) / 100;
                s.sec_encircled[k] = 1;
            }

            s.sec_force_blue[k] = eff_b;
            s.sec_force_red[k] = eff_r;

            let b_cv = cv_in[k][0] > 0;
            let r_cv = cv_in[k][1] > 0;

            match (b_cv, r_cv) {
                (true, false) => {
                    // Blue has a Command Unit inside (zero Red CVs):
                    // Area control is determined by ALL units in the sector (`eff_b` vs `eff_r`)!
                    if eff_b >= eff_r {
                        s.sec_contested[k] = 0;
                        let step = (34 + (eff_b - eff_r) / 6 + (cv_in[k][0] - 1) * 12).clamp(34, 68);
                        s.sec_cap[k] = (s.sec_cap[k] + step).min(100);
                        if s.sec_owner[k] == 1 && s.sec_cap[k] >= 0 {
                            s.sec_owner[k] = -1;
                            self.push_event(VEV_FLOAT_TEXT, 0, sx, sy - 14, 0, 0, 0, "ZONE NEUTRALIZED!");
                        }
                        if s.sec_cap[k] >= 100 && s.sec_owner[k] != 0 {
                            s.sec_owner[k] = 0;
                            self.push_event(VEV_FLOAT_TEXT, 0, sx, sy - 14, 0, 0, 0, "SECTOR CAPTURED!");
                        }
                    } else {
                        // Red combat forces still hold more of the area: contested until Blue troops take control
                        // (and Red cannot strip Blue's ownership until Red hunts down Blue's CV!).
                        s.sec_contested[k] = 1;
                    }
                }
                (false, true) => {
                    // Red has a Command Unit inside (zero Blue CVs):
                    // Area control is determined by ALL units in the sector (`eff_r` vs `eff_b`)!
                    if eff_r >= eff_b {
                        s.sec_contested[k] = 0;
                        let step = (34 + (eff_r - eff_b) / 6 + (cv_in[k][1] - 1) * 12).clamp(34, 68);
                        s.sec_cap[k] = (s.sec_cap[k] - step).max(-100);
                        if s.sec_owner[k] == 0 && s.sec_cap[k] <= 0 {
                            s.sec_owner[k] = -1;
                            self.push_event(VEV_FLOAT_TEXT, 1, sx, sy - 14, 0, 0, 0, "ZONE NEUTRALIZED!");
                        }
                        if s.sec_cap[k] <= -100 && s.sec_owner[k] != 1 {
                            s.sec_owner[k] = 1;
                            self.push_event(VEV_FLOAT_TEXT, 1, sx, sy - 14, 0, 0, 0, "SECTOR LOST!");
                        }
                    } else {
                        // Blue combat forces outmatch Red, halting Red's VP, but Red's CV still anchors the zone:
                        // Blue must hunt down the hiding Red CV (and bring a Blue CV) to capture!
                        s.sec_contested[k] = 1;
                    }
                }
                (true, true) => {
                    // WARNO Hunt-the-CV Lockout: BOTH teams have active Command Units inside!
                    // Zone is strictly CONTESTED (0 capture progress, 0 VP ticked) regardless of troop count
                    // until one side hunts down and eliminates (or drives out/routs) the enemy Command Unit!
                    s.sec_contested[k] = 1;
                }
                (false, false) => {
                    // No CV inside: sticky ownership holds UNLESS an overwhelming enemy force occupies/surrounds it
                    // -> neutralizes back to 0 (still strictly requires a friendly Command Unit to claim ownership!).
                    s.sec_contested[k] = 0;
                    if s.sec_owner[k] == 0 && eff_r >= eff_b * 2 + 45 && eff_r >= 60 {
                        s.sec_contested[k] = 1;
                        let step = (10 + (eff_r - eff_b) / 14).clamp(10, 28);
                        s.sec_cap[k] = (s.sec_cap[k] - step).max(0);
                        if s.sec_cap[k] <= 0 {
                            s.sec_owner[k] = -1;
                            self.push_event(VEV_FLOAT_TEXT, 1, sx, sy - 14, 0, 0, 0, "ZONE NEUTRALIZED!");
                        }
                    } else if s.sec_owner[k] == 1 && eff_b >= eff_r * 2 + 45 && eff_b >= 60 {
                        s.sec_contested[k] = 1;
                        let step = (10 + (eff_b - eff_r) / 14).clamp(10, 28);
                        s.sec_cap[k] = (s.sec_cap[k] + step).min(0);
                        if s.sec_cap[k] >= 0 {
                            s.sec_owner[k] = -1;
                            self.push_event(VEV_FLOAT_TEXT, 0, sx, sy - 14, 0, 0, 0, "ZONE NEUTRALIZED!");
                        }
                    }
                }
            }

            // Track active fortified defense presence inside owned sector (tactical defense status, zero phantom VP!)
            s.sec_fort_bonus[k] = if s.sec_contested[k] == 0 && s.sec_owner[k] >= 0 {
                if fort_cnt[k][s.sec_owner[k] as usize] > 0 { 1 } else { 0 }
            } else {
                0
            };

            if s.sec_contested[k] == 0 && s.sec_owner[k] == 0 && k == 2 {
                s.obj_flags |= OBJ_CAP_BRAVO;
            }
        }

        let (blue_vp_s, red_vp_s) = Self::conquest_vp_rates(s);
        if blue_vp_s > 0 {
            s.score[0] = (s.score[0] + blue_vp_s).min(CONQUEST_WIN_VP);
        } else if red_vp_s > 0 {
            s.score[1] = (s.score[1] + red_vp_s).min(CONQUEST_WIN_VP);
        }

        // Authentic WARNO Conquest victory: ONLY reaching CONQUEST_WIN_VP (2000) ends the match!
        // Losing active CVs on the field NEVER triggers instant sudden-death — call in fresh CMD reinforcements!
        let prev_winner = s.winner;
        if s.score[0] >= CONQUEST_WIN_VP {
            s.winner = 0;
        } else if s.score[1] >= CONQUEST_WIN_VP {
            s.winner = 1;
        }

        if prev_winner == -1 && s.winner != -1 {
            // Freeze interpolation positions cleanly on the victory transition tick
            for i in 0..MAX_UNITS {
                if s.u_active[i] != 0 {
                    s.u_prev_x[i] = s.u_x[i];
                    s.u_prev_y[i] = s.u_y[i];
                    s.u_vx[i] = 0;
                    s.u_vy[i] = 0;
                }
            }
            let cx = (MAP_W as i32 * TILE_PX) / 2;
            let cy = (MAP_H as i32 * TILE_PX) / 2;
            let win_team = s.winner as u8;
            let lbl = if s.winner == 0 { "AEGIS VICTORY!" } else { "IRON VICTORY!" };
            self.push_event(VEV_FLOAT_TEXT, win_team, cx, cy, 0, 0, 0, lbl);
        }
    }
}
