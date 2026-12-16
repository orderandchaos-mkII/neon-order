// ============================================================================
// NEON ORDER (Rust) — Zero-Allocation Fixed-Point Deterministic Simulation
// ============================================================================

use crate::engine::actions::{unit_action_spec, ActionId};
use crate::engine::formation::{
    find_clear_formation_slot, plan_building_perimeter_guard, plan_deploy_formation,
    plan_move_formation, plan_oriented_formation,
};
use crate::engine::maps::deploy_max_x;
use crate::engine::math::*;
use crate::engine::pathfinding::{
    can_step_elevation, is_tile_passable, norm_path_class, unit_nav_move_class, FlowFieldCache,
    MOVE_WHEEL_AMPHIB,
};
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
        lut[d] = (1u64 << 40).div_ceil(d as u64);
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

#[inline(always)]
fn is_woods_tile(tt: u8) -> bool {
    matches!(tt, TERRAIN_LIGHT_COVER | TERRAIN_DENSE_COVER)
}

#[inline(always)]
fn is_rubble_tile(tt: u8) -> bool {
    matches!(tt, TERRAIN_RUIN | TERRAIN_WRECK)
}

#[inline(always)]
fn is_urban_tile(tt: u8, garrisoned: bool) -> bool {
    garrisoned || matches!(tt, TERRAIN_BUILDING | TERRAIN_RUIN | TERRAIN_PLAZA | TERRAIN_INDUSTRIAL | TERRAIN_WRECK)
}

#[inline(always)]
fn is_open_tile(tt: u8) -> bool {
    matches!(tt, TERRAIN_OPEN | TERRAIN_ROAD | TERRAIN_TARMAC | TERRAIN_HYDRO_FARM)
}

#[inline(always)]
fn is_burrowable_soil(tt: u8) -> bool {
    matches!(tt, TERRAIN_OPEN | TERRAIN_LIGHT_COVER | TERRAIN_HYDRO_FARM)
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

impl Default for Simulation {
    fn default() -> Self {
        Self::new()
    }
}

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
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_event(&mut self, kind: u8, team: u8, x0: i32, y0: i32, x1: i32, y1: i32, val: i16, text: &'static str) {
        self.push_event_unit(kind, team, x0, y0, x1, y1, val, -1, text);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_event_unit(&mut self, kind: u8, team: u8, x0: i32, y0: i32, x1: i32, y1: i32, val: i16, src_unit: i16, text: &'static str) {
        if !self.emit_visual_events || self.ev_count >= MAX_EVENTS {
            return;
        }
        self.events[self.ev_count] = VisualEvent {
            kind, team, x0: x0 as i16, y0: y0 as i16, x1: x1 as i16, y1: y1 as i16, val, src_unit, text,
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
    ///   - Law 7 `AFFINITY_OPEN` (+15% effective range on open ground/roads/tarmac/farms!)
    #[inline]
    pub fn unit_effective_range_px(s: &SimState, u: usize, target_terrain_elev: u8) -> i32 {
        let def = &UNIT_DEFS[s.u_type[u] as usize];
        if def.range_px <= 0 { return 0; }
        if def.is_air || (def.traits & TRAIT_INDIRECT_ARTY) != 0 {
            return def.range_px;
        }

        let stories = Self::unit_garrison_stories(s, u);
        let mut rng = (def.range_px * BLDG_RANGE_PCT[stories]) / 100;

        let tx = ((s.u_x[u] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let ty = ((s.u_y[u] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let idx = ty * MAP_W + tx;
        let cur_tile = s.tile_type[idx];
        let cur_elev = s.tile_elev[idx] as i32;
        if def.terrain_affinity == AFFINITY_OPEN && stories == 0 && is_open_tile(cur_tile) {
            rng = (rng * 115) / 100;
        }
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

    /// Effective optical strength of unit `u` (matching `update_spotting`: faction + building + hilltop + traits + EW jam).
    #[inline]
    pub fn unit_effective_optics(s: &SimState, u: usize) -> i32 {
        let def = &UNIT_DEFS[s.u_type[u] as usize];
        let fac = &FACTIONS[s.team_faction_id(s.u_team[u]) as usize];
        let stories = Self::unit_garrison_stories(s, u);
        let mut optics = (def.optics * fac.optics_bonus_pct) / 100;
        if stories > 0 {
            optics = (optics * BLDG_OPTICS_PCT[stories]) / 100;
        }
        if (def.traits & TRAIT_SPECIAL_FORCES) != 0 {
            optics = (optics * 115) / 100;
        }
        let stationary = s.u_vx[u] == 0 && s.u_vy[u] == 0;
        if stationary {
            if (def.traits & TRAIT_GSR) != 0 {
                optics = (optics * 145) / 100;
            } else if (def.traits & TRAIT_SECURITY) != 0 {
                optics = (optics * 125) / 100;
            }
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
    #[allow(clippy::too_many_arguments)]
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
            if !(0..WORLD_W_PX).contains(&px) || !(0..WORLD_H_PX).contains(&py) {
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

    /// True for bipedal, quad, and spider mech walkers (separate legs + upper torso with ±90° waist twist).
    #[inline]
    pub fn is_mech_walker(def: &UnitDef) -> bool {
        matches!(
            def.chassis_kind,
            CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER
        )
    }

    /// True if this unit has a separate powered rotating turret or mech upper torso
    /// (matches our 137 3D sprite recipes 1-to-1: 56 armed ground vehicles + 11 walkers).
    #[inline]
    pub fn unit_has_independent_turret(def: &UnitDef) -> bool {
        !def.is_air
            && def.move_class != MOVE_INFANTRY
            && (Self::is_mech_walker(def) || def.range_px > 0)
    }

    /// Per-tick (20 Hz) hull / body / leg turning speed in 256-angle units (`1 unit/tick = 28.125 deg/sec`).
    /// Foot troops pivot rapidly; light scouts/IFVs nimble; heavy tanks, SPH & walkers turn noticeably slower!
    #[inline]
    pub fn hull_turn_rate_256(def: &UnitDef) -> i16 {
        if def.move_class == MOVE_INFANTRY {
            return match def.chassis_kind {
                CHASSIS_INF_MG | CHASSIS_INF_ATGM | CHASSIS_INF_SNIPER | CHASSIS_INF_EXOSUIT => 18,
                _ => 24,
            };
        }
        if def.is_air {
            return match def.chassis_kind {
                CHASSIS_AIR_SWARM | CHASSIS_AIR_RECON => 12,
                CHASSIS_AIR_GUNSHIP => 8,
                _ => 7,
            };
        }
        match def.chassis_kind {
            CHASSIS_VEH_SCOUT | CHASSIS_VEH_HOVER | CHASSIS_VEH_APC | CHASSIS_LOG_TRUCK => 8,
            CHASSIS_VEH_IFV | CHASSIS_AA_RADAR | CHASSIS_AA_SAM | CHASSIS_ART_MORTAR | CHASSIS_VEH_EW | CHASSIS_CMD_MAST => 6,
            CHASSIS_MECH_SPIDER => 6,
            CHASSIS_MECH_STRIDER => 5,
            CHASSIS_MECH_QUAD
            | CHASSIS_VEH_MBT
            | CHASSIS_VEH_TD
            | CHASSIS_VEH_FLAME
            | CHASSIS_VEH_DRILL
            | CHASSIS_ART_SPH
            | CHASSIS_ART_MLRS
            | CHASSIS_LOG_CRANE => 4,
            _ if def.front_armor >= 14 => 4,
            _ => 6,
        }
    }

    /// Per-tick (20 Hz) powered turret / mech torso traverse rate in 256-angle units.
    #[inline]
    pub fn turret_turn_rate_256(def: &UnitDef) -> i16 {
        if !Self::unit_has_independent_turret(def) {
            return Self::hull_turn_rate_256(def);
        }
        match def.chassis_kind {
            CHASSIS_AA_RADAR | CHASSIS_AA_SAM => 13,
            CHASSIS_VEH_SCOUT | CHASSIS_VEH_HOVER | CHASSIS_VEH_APC => 10,
            CHASSIS_VEH_IFV => 9,
            CHASSIS_MECH_SPIDER => 8,
            CHASSIS_MECH_STRIDER => 7,
            CHASSIS_VEH_MBT | CHASSIS_VEH_TD | CHASSIS_VEH_FLAME | CHASSIS_VEH_DRILL => 6,
            CHASSIS_MECH_QUAD | CHASSIS_ART_SPH | CHASSIS_ART_MLRS | CHASSIS_ART_MORTAR => 5,
            _ => 7,
        }
    }

    /// Tight weapon field-of-fire half-angle in 256-angle units, calibrated with a clean ~2.8° seam overlap
    /// past each sprite facing's half-step so there are ZERO blind spots across all 360° while eliminating 90° shots!
    ///   - 16-facing vehicles / tanks / walkers / artillery / aircraft (22.5° step, ±11.25° seam): `10` (±14.1°, 28° cone)
    ///   - 8-facing foot infantry (45.0° step, ±22.5° seam): `18` (±25.3°, 50.6° cone)
    #[inline]
    pub fn weapon_firing_arc_half_256(def: &UnitDef) -> i16 {
        if def.move_class == MOVE_INFANTRY {
            18 // ±25.3° (overlaps 8-way 45° sprite seams by +2.8° each side -> zero blind spots!)
        } else {
            10 // ±14.1° (overlaps 16-way 22.5° sprite seams by +2.8° each side -> zero blind spots!)
        }
    }

    /// Exact weapon muzzle world coordinates `(mx_fp, my_fp, mz_px)` aligned with the unit's
    /// rendered 16-way turret/walker pod or 8-way infantry barrel tip (deterministic integer Q24.8!).
    pub fn unit_muzzle_world(s: &SimState, u: usize, shot_seq: u32, fam: u8) -> (i32, i32, i16) {
        let base_x = s.u_x[u];
        let base_y = s.u_y[u];
        let tx = ((base_x >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let ty = ((base_y >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let el_z = if s.tile_elev[ty * MAP_W + tx] == 0 { -6 } else { 0 };
        let ut = s.u_type[u];
        let def = &UNIT_DEFS[ut as usize];

        let stories = Self::unit_garrison_stories(s, u);
        if stories > 0 {
            return (base_x, base_y, (el_z + BLDG_ROOF_Z_PX[stories]) as i16);
        }

        let alt_sign: i32 = if (shot_seq & 1) == 0 { 1 } else { -1 };

        // Determine facing angle quantized cleanly to match the rendered 3D sprite sheet facings!
        let is_mech = Self::is_mech_walker(def);
        let uses_turret = Self::unit_has_independent_turret(def);
        let raw_hdg = if uses_turret { s.u_turret_heading[u] } else { s.u_heading[u] };
        let q_step: i32 = if def.move_class == MOVE_INFANTRY { 32 } else { 16 };
        let q_hdg = (((((raw_hdg as i32) + q_step / 2) & 255) / q_step) * q_step) as i16;

        // Quarter-pixel (q2) barrel forward reach & lateral right-side offset + Z height!
        let (fwd_q2, rgt_q2, z_add): (i32, i32, i32) = if def.is_air {
            (60, alt_sign * 30, 32)
        } else if def.move_class == MOVE_INFANTRY {
            match def.chassis_kind {
                CHASSIS_INF_ATGM => (34, 9, 10),
                CHASSIS_INF_SNIPER => (36, 7, 8),
                CHASSIS_INF_EXOSUIT | CHASSIS_INF_OVERSEER => (32, 9, 9),
                _ => (28, 7, 8),
            }
        } else if is_mech {
            // Pod-mounted shoulder weapon walkers vs centerline-turret quad/spider walkers!
            match ut {
                // Gorgon (131) & Mantis-Prime (80): Right pod = Heavy Railgun, Left pod = Missile/Sonic
                131 | 80 => {
                    let side = if fam == DMG_KINETIC_AP { 34 } else { -34 };
                    (70, side, 24)
                }
                // Dual-pod walkers (Vanguard 7, Warden 11, Bastion 21, Goliath 51, Flayer 82)
                7 | 11 | 21 | 51 | 82 => (66, alt_sign * 34, 24),
                // Turreted quad/spider walkers (Thor Quad 102, Sovereign 63, Tachikoma 77, Stalker TD 79)
                _ => (72, 0, 20),
            }
        } else {
            match def.chassis_kind {
                CHASSIS_ART_SPH => (76, 0, 15),
                CHASSIS_VEH_MBT | CHASSIS_VEH_TD | CHASSIS_VEH_HOVER => {
                    let lat = if matches!(ut, 132 | 81) { alt_sign * 10 } else { 0 };
                    (70, lat, 12)
                }
                CHASSIS_ART_MLRS | CHASSIS_AA_SAM | CHASSIS_ART_MORTAR => (34, alt_sign * 12, 16),
                CHASSIS_VEH_IFV | CHASSIS_VEH_APC | CHASSIS_VEH_FLAME | CHASSIS_VEH_SCOUT | CHASSIS_AA_RADAR => {
                    let lat = if matches!(ut, 6 | 10 | 27 | 42 | 43 | 58 | 87 | 98 | 116) {
                        alt_sign * 10
                    } else {
                        0
                    };
                    (54, lat, 11)
                }
                _ => (44, 0, 10),
            }
        };

        let fx = cos_256(q_hdg) as i32; // Q24.8
        let fy = sin_256(q_hdg) as i32;
        let rx = -fy;
        let ry = fx;
        let mx_fp = base_x + ((fwd_q2 * fx + rgt_q2 * rx) >> 2);
        let my_fp = base_y + ((fwd_q2 * fy + rgt_q2 * ry) >> 2);
        (mx_fp, my_fp, (el_z + z_add) as i16)
    }

    /// Visual firing altitude in isometric Z pixels (for rooftop tracers & muzzle VFX!)
    #[inline]
    pub fn unit_firing_z_px(s: &SimState, u: usize) -> i16 {
        Self::unit_muzzle_world(s, u, 0, 0).2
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
        can_step_elevation(norm_path_class(move_class), tt_a, el_a, tt_b, el_b)
    }

    #[inline(always)]
    fn is_solid_obstacle_for(move_class: u8, tt: u8) -> bool {
        matches!(tt, TERRAIN_BUILDING | TERRAIN_WALL)
            || (move_class != MOVE_INFANTRY && move_class != MOVE_AIR_DRONE && !is_tile_passable(move_class, tt))
    }

    #[inline(always)]
    fn can_step_tile_safe(
        s: &SimState,
        move_class: u8,
        cur_tx: usize,
        cur_ty: usize,
        cur_tile: u8,
        cur_elev: u8,
        ntx: usize,
        nty: usize,
    ) -> bool {
        let n_idx = nty * MAP_W + ntx;
        if !Self::can_step_tile(move_class, cur_tile, cur_elev, s.tile_type[n_idx], s.tile_elev[n_idx]) {
            return false;
        }
        // Strict corner-clip guard: diagonal steps across 1-tile walls/sandbags require BOTH orthogonal flanks passable!
        if ntx != cur_tx && nty != cur_ty {
            let c1 = cur_ty * MAP_W + ntx;
            let c2 = nty * MAP_W + cur_tx;
            if !Self::can_step_tile(move_class, cur_tile, cur_elev, s.tile_type[c1], s.tile_elev[c1])
                || !Self::can_step_tile(move_class, cur_tile, cur_elev, s.tile_type[c2], s.tile_elev[c2])
            {
                return false;
            }
        }
        true
    }

    #[inline]
    fn is_heavy_slow_terrain(move_class: u8, tt: u8) -> bool {
        match move_class {
            MOVE_INFANTRY => matches!(tt, TERRAIN_FORD | TERRAIN_DENSE_COVER | TERRAIN_RUIN | TERRAIN_WRECK),
            MOVE_WALKER => matches!(tt, TERRAIN_WATER | TERRAIN_FORD),
            MOVE_WHEEL_AMPHIB => matches!(tt, TERRAIN_WATER | TERRAIN_HYDRO_FARM),
            MOVE_WHEEL => matches!(tt, TERRAIN_FORD | TERRAIN_HYDRO_FARM),
            _ => false,
        }
    }

    /// Strict WARNO Target Domain Gating + Radar Mute + Subterranean Gate (Laws 2, 3, 6).
    #[inline]
    pub fn can_engage_target(s: &SimState, src: usize, tgt: usize) -> bool {
        let def = &UNIT_DEFS[s.u_type[src] as usize];
        let t_def = &UNIT_DEFS[s.u_type[tgt] as usize];
        if def.range_px <= 0 {
            return false;
        }
        if (def.traits & TRAIT_RADAR_AA) != 0 && s.u_radar_off[src] != 0 {
            return false;
        }
        if s.u_sub_depth[src] > 0 || s.u_sub_depth[tgt] > 0 {
            return false;
        }
        match def.target_domain {
            TARGET_GROUND => !t_def.is_air,
            TARGET_AIR => t_def.is_air,
            TARGET_BOTH => true,
            TARGET_SEAD => (t_def.traits & TRAIT_RADAR_AA) != 0 && s.u_radar_off[tgt] == 0,
            _ => !t_def.is_air,
        }
    }

    /// Law 5: True if any active friendly Recon / GSR unit has direct 3D LOS within 260 px of `(ix_fp, iy_fp)`.
    fn has_recon_corrected_los(&self, s: &SimState, team: u8, ix_fp: i32, iy_fp: i32) -> bool {
        let itx = ((ix_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let ity = ((iy_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let tgt_el = s.tile_elev[ity * MAP_W + itx];
        let tgt_b = s.tile_bldg[ity * MAP_W + itx];
        let tgt_bldg = if tgt_b != BLDG_NONE { tgt_b as i16 } else { -1 };

        let cx = (ix_fp >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
        let cy = (iy_fp >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);
        let team_grid = &self.cell_head_t[(team as usize) & 1];

        for gy in (cy - 2).max(0)..=(cy + 2).min(GRID_H as i32 - 1) {
            let row = (gy as usize) * GRID_W;
            for gx in (cx - 2).max(0)..=(cx + 2).min(GRID_W as i32 - 1) {
                let mut o = team_grid[row + (gx as usize)];
                while o != -1 {
                    let oi = o as usize;
                    if s.u_active[oi] != 0 && s.u_state[oi] != STATE_ROUTED {
                        let od = &UNIT_DEFS[s.u_type[oi] as usize];
                        if od.tab == TAB_REC || (od.traits & TRAIT_GSR) != 0 || od.optics >= 6000 {
                            let dx = (s.u_x[oi] - ix_fp) >> FP_SHIFT;
                            let dy = (s.u_y[oi] - iy_fp) >> FP_SHIFT;
                            if dx * dx + dy * dy <= 260 * 260 {
                                let o_el = Self::unit_optical_elev(s, oi);
                                if Self::has_line_of_sight_ext(
                                    s,
                                    s.u_x[oi], s.u_y[oi], o_el, s.u_garrison_bldg[oi],
                                    ix_fp, iy_fp, tgt_el, tgt_bldg,
                                    od.is_air, false,
                                ) {
                                    return true;
                                }
                            }
                        }
                    }
                    o = self.unit_next_t[oi];
                }
            }
        }
        false
    }

    /// Ultra-fast NavGrid-accelerated Bresenham walkability check (1 bit test per step vs 3 can_step_tile calls!).
    #[inline]
    #[allow(clippy::too_many_arguments)]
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
                if Self::is_solid_obstacle_for(move_class, ftt0) || ftt0 == TERRAIN_WRECK {
                    return false;
                }
                let fx1 = (px + nx_fp).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                let fy1 = (py + ny_fp).clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                let ftt1 = s.tile_type[((fy1 >> (FP_SHIFT + 4)) as usize) * MAP_W + ((fx1 >> (FP_SHIFT + 4)) as usize)];
                if Self::is_solid_obstacle_for(move_class, ftt1) || ftt1 == TERRAIN_WRECK {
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
                    if best.is_none_or(|b| d2 < b.2) {
                        best = Some((nx, ny, d2));
                    }
                }
            }
            if best.is_some() { break; }
        }
        best.map(|(nx, ny, _)| (((nx * TILE_PX) + 8) << FP_SHIFT, ((ny * TILE_PX) + 8) << FP_SHIFT))
    }

    /// Returns true if `(wx_fp, wy_fp)` is within `margin_fp` of an adjacent solid obstacle tile for `move_class`.
    #[inline]
    fn too_close_to_building(s: &SimState, move_class: u8, wx_fp: i32, wy_fp: i32, margin_fp: i32) -> bool {
        let tx = ((wx_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let ty = ((wy_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let lx = wx_fp & ((TILE_PX << FP_SHIFT) - 1);
        let ly = wy_fp & ((TILE_PX << FP_SHIFT) - 1);
        let hi = (TILE_PX << FP_SHIFT) - margin_fp;
        if lx >= hi && tx + 1 < MAP_W && Self::is_solid_obstacle_for(move_class, s.tile_type[ty * MAP_W + tx + 1]) {
            return true;
        }
        if lx < margin_fp && tx > 0 && Self::is_solid_obstacle_for(move_class, s.tile_type[ty * MAP_W + tx - 1]) {
            return true;
        }
        if ly >= hi && ty + 1 < MAP_H && Self::is_solid_obstacle_for(move_class, s.tile_type[(ty + 1) * MAP_W + tx]) {
            return true;
        }
        if ly < margin_fp && ty > 0 && Self::is_solid_obstacle_for(move_class, s.tile_type[(ty - 1) * MAP_W + tx]) {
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
            s.u_fire_pos_active[i] = 0;
            s.u_stealth_mode[i] = 0; // Explicit demolition springs ambush!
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

    fn apply_active_special(
        &mut self,
        s: &mut SimState,
        team: u8,
        forced_action: Option<ActionId>,
        unit_ids: &[u16],
        x_fp: i32,
        y_fp: i32,
    ) {
        for &uid in unit_ids {
            let i = uid as usize;
            if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
            let st = s.u_state[i];
            if st == STATE_ROUTED || st == STATE_EMBARKED { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let act = match forced_action.or_else(|| ActionId::from_special_kind(def.special)) {
                Some(a) => a,
                None => continue,
            };
            let spec = match unit_action_spec(def, act) {
                Some(sp) => sp,
                None => continue,
            };

            // Allow burrowed Subterranean units (Mole Drill-APC) to surface immediately anytime!
            if spec.action == ActionId::Burrow && s.u_sub_depth[i] > 0 {
                s.u_sub_depth[i] = 0;
                s.u_state[i] = STATE_IDLE;
                s.u_target_x[i] = s.u_x[i];
                s.u_target_y[i] = s.u_y[i];
                let cur_cd = s.action_cd(i, spec.slot);
                s.set_action_cd(i, spec.slot, cur_cd.max(30));
                self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 12, 0, 0, 0, "SURFACED!");
                continue;
            }
            if s.action_cd(i, spec.slot) > 0 { continue; }
            if spec.range_px <= 0 || s.u_energy[i] < spec.energy { continue; }

            let dx_px = (x_fp - s.u_x[i]) >> FP_SHIFT;
            let dy_px = (y_fp - s.u_y[i]) >> FP_SHIFT;
            let dist_px = isqrt((dx_px as i64) * (dx_px as i64) + (dy_px as i64) * (dy_px as i64)).max(1);
            let max_r = spec.range_px;
            let (mut dest_x, mut dest_y) = (x_fp, y_fp);
            if dist_px > max_r {
                dest_x = s.u_x[i] + (((x_fp - s.u_x[i]) as i64 * max_r as i64) / dist_px as i64) as i32;
                dest_y = s.u_y[i] + (((y_fp - s.u_y[i]) as i64 * max_r as i64) / dist_px as i64) as i32;
            }
            dest_x = dest_x.clamp(TILE_FP, WORLD_W_FP - TILE_FP);
            dest_y = dest_y.clamp(TILE_FP, WORLD_H_FP - TILE_FP);
            let dt_idx = ((dest_y >> (FP_SHIFT + 4)) as usize) * MAP_W + ((dest_x >> (FP_SHIFT + 4)) as usize);
            let dt = s.tile_type[dt_idx];
            let target_b = s.tile_bldg[dt_idx];

            match spec.action {
                ActionId::Burrow => {
                    let cur_tx = ((s.u_x[i] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                    let cur_ty = ((s.u_y[i] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                    let cur_tt = s.tile_type[cur_ty * MAP_W + cur_tx];
                    if !is_burrowable_soil(cur_tt) {
                        self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 12, 0, 0, 0, "BLOCKED BY PAVING!");
                        continue;
                    }
                    if dist_px >= 20 && !is_burrowable_soil(dt) {
                        self.push_event(VEV_FLOAT_TEXT, team, dest_x >> FP_SHIFT, (dest_y >> FP_SHIFT) - 12, 0, 0, 0, "BLOCKED BY PAVING!");
                        continue;
                    }
                    s.u_sub_depth[i] = 20;
                    s.u_energy[i] -= spec.energy;
                    s.u_target_unit[i] = -1;
                    s.u_target_bldg[i] = BLDG_NONE;
                    s.u_fire_pos_active[i] = 0;
                    s.u_order_flags[i] &= !FLAG_ATTACK_BLDG;
                    if dist_px >= 20 {
                        s.u_target_x[i] = dest_x;
                        s.u_target_y[i] = dest_y;
                        s.u_state[i] = STATE_MOVE;
                        s.set_action_cd(i, spec.slot, spec.cd_ticks);
                    } else {
                        s.u_target_x[i] = s.u_x[i];
                        s.u_target_y[i] = s.u_y[i];
                        s.u_state[i] = STATE_IDLE;
                        s.set_action_cd(i, spec.slot, 20);
                    }
                    self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 12, 0, 0, 0, "BURROWED!");
                }
                ActionId::Jetpack => {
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
                    s.set_action_cd(i, spec.slot, spec.cd_ticks);
                    s.u_energy[i] -= spec.energy;
                    s.u_heading[i] = atan2_256(dest_y - s.u_y[i], dest_x - s.u_x[i]);
                    if team == 0 { s.obj_flags |= OBJ_JETPACK_VAULT; }
                    self.push_event(VEV_JUMP_TAKEOFF, team, s.u_x[i] >> FP_SHIFT, s.u_y[i] >> FP_SHIFT, dest_x >> FP_SHIFT, dest_y >> FP_SHIFT, 0, "");
                    self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 10, 0, 0, 0, "JUMP!");
                }
                ActionId::Phase => {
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
                    s.set_action_cd(i, spec.slot, spec.cd_ticks);
                    s.u_energy[i] -= spec.energy;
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
                ActionId::Smoke => {
                    self.spawn_smoke(s, dest_x, dest_y, 58, 320);
                    s.set_action_cd(i, spec.slot, spec.cd_ticks);
                    s.u_energy[i] -= spec.energy;
                    if team == 0 { s.obj_flags |= OBJ_SMOKE_OR_DROP; }
                    self.push_event(VEV_SMOKE_POP, team, dest_x >> FP_SHIFT, dest_y >> FP_SHIFT, 58, 0, 0, "");
                    self.push_event(VEV_FLOAT_TEXT, team, dest_x >> FP_SHIFT, (dest_y >> FP_SHIFT) - 10, 0, 0, 0, "SMOKE!");
                }
                _ => {}
            }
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
            CMD_SET_AI_DIFF => {
                s.ai_difficulty = (cmd.flags as i32).clamp(0, (NUM_AI_DIFFS - 1) as i32);
            }
            CMD_SET_DEPLOY_PACE => {
                s.deploy_pace_ticks = (cmd.flags as i32).clamp(0, 40);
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
                    s.u_fire_pos_active[i] = 0;
                    s.u_stall_ticks[i] = 0;
                    s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST);
                    if (cmd.flags & 1) != 0 {
                        s.u_stealth_mode[i] = 0; // Attack-Move breaks Stealth Mode to engage!
                    }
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
                    s.u_fire_pos_active[i] = 0;
                    s.u_stall_ticks[i] = 0;
                    s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST);
                    if (cmd.flags & 1) != 0 {
                        s.u_stealth_mode[i] = 0; // Attack-Move breaks Stealth Mode to engage!
                    }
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
                    s.u_fire_pos_active[i] = 0;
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
                        s.u_fire_pos_active[u] = 0;
                        s.u_order_flags[u] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE | FLAG_UNLOAD_AT_DEST);
                        let (min_tx, max_tx) = deploy_max_x(team, UNIT_DEFS[s.u_type[u] as usize].deploy_tier);
                        let b_tx = bcx / TILE_PX;
                        let instant_garrison = s.is_near_building_perimeter(u, b)
                            || (s.phase == PHASE_DEPLOY && b_tx >= min_tx && b_tx <= max_tx);
                        if instant_garrison && s.garrison_unit_into_building(u, b) {
                            let st_tier = s.b_stories[b].min(3) as usize;
                            let lbl = match st_tier {
                                3 => "SPIRE +45% RNG!",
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
                    if !Self::can_engage_target(s, i, tgt) { continue; }
                    s.u_target_unit[i] = cmd.target_id;
                    s.u_target_bldg[i] = BLDG_NONE;
                    s.u_load_target[i] = -1;
                    s.u_unload_bldg[i] = -1;
                    s.u_fire_pos_active[i] = 0;
                    s.u_stealth_mode[i] = 0; // Explicit attack breaks Stealth Mode to spring ambush!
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
                    s.u_fire_pos_active[i] = 0;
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
                        s.u_fire_pos_active[i] = 0;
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
                if let Some(inf_u) = first_approaching
                    && s.u_state[carrier] == STATE_IDLE
                    && s.phase != PHASE_DEPLOY
                {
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
                    s.u_fire_pos_active[carrier] = 0;
                    s.u_stall_ticks[carrier] = 0;
                    s.u_order_flags[carrier] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE | FLAG_UNLOAD_AT_DEST);
                    s.u_state[carrier] = STATE_MOVE;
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
                        s.u_fire_pos_active[t] = 0;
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
                        s.u_fire_pos_active[t] = 0;
                        s.u_stall_ticks[t] = 0;
                        s.u_order_flags[t] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE);
                        s.u_order_flags[t] |= FLAG_UNLOAD_AT_DEST;
                        s.u_state[t] = STATE_MOVE;
                    }
                }
            }
            CMD_SPECIAL => {
                self.apply_active_special(s, team, None, &cmd.unit_ids, cmd.x_fp, cmd.y_fp);
            }
            CMD_ACTION => {
                let Some(act) = ActionId::from_u8(cmd.unit_type) else { return; };
                match act {
                    ActionId::Jetpack | ActionId::Phase | ActionId::Burrow | ActionId::Smoke => {
                        self.apply_active_special(s, team, Some(act), &cmd.unit_ids, cmd.x_fp, cmd.y_fp);
                    }
                    ActionId::RadarToggle => {
                        let c = Command::toggle_radar(team, cmd.unit_ids.clone());
                        self.apply_command(s, &c);
                    }
                    ActionId::FirePosHe => {
                        let c = Command::fire_pos(team, cmd.unit_ids.clone(), cmd.x_fp, cmd.y_fp, false);
                        self.apply_command(s, &c);
                    }
                    ActionId::FirePosSmoke => {
                        let c = Command::fire_pos(team, cmd.unit_ids.clone(), cmd.x_fp, cmd.y_fp, true);
                        self.apply_command(s, &c);
                    }
                    ActionId::StealthToggle => {
                        let c = Command::toggle_stealth(team, cmd.unit_ids.clone(), cmd.flags);
                        self.apply_command(s, &c);
                    }
                    ActionId::UnloadNow => {
                        let c = Command::unload(team, cmd.unit_ids.clone());
                        self.apply_command(s, &c);
                    }
                    ActionId::UnloadAt => {
                        let c = Command::unload_at(team, cmd.unit_ids.clone(), cmd.x_fp, cmd.y_fp, cmd.target_id);
                        self.apply_command(s, &c);
                    }
                    ActionId::Board => {
                        let c = Command::load(team, cmd.unit_ids.clone(), cmd.target_id);
                        self.apply_command(s, &c);
                    }
                    ActionId::Evacuate => {
                        let c = Command::evacuate(team, cmd.unit_ids.clone());
                        self.apply_command(s, &c);
                    }
                    ActionId::AttackMove => {
                        let c = Command::move_units(team, cmd.unit_ids.clone(), cmd.x_fp, cmd.y_fp, 1);
                        self.apply_command(s, &c);
                    }
                    ActionId::Stop => {
                        let c = Command::stop(team, cmd.unit_ids.clone());
                        self.apply_command(s, &c);
                    }
                    ActionId::ReverseToggle => {}
                }
            }
            CMD_TOGGLE_RADAR => {
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                    let def = &UNIT_DEFS[s.u_type[i] as usize];
                    if (def.traits & TRAIT_RADAR_AA) == 0 { continue; }
                    let now_off = if s.u_radar_off[i] == 0 { 1u8 } else { 0u8 };
                    s.u_radar_off[i] = now_off;
                    if now_off != 0 {
                        s.u_order_flags[i] |= FLAG_RADAR_OFF;
                        s.u_target_unit[i] = -1;
                        s.u_aim_timer[i] = 0;
                        self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 12, 0, 0, 0, "RADAR OFF");
                    } else {
                        s.u_order_flags[i] &= !FLAG_RADAR_OFF;
                        self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 12, 0, 0, 0, "RADAR ON");
                    }
                }
            }
            CMD_TOGGLE_STEALTH => {
                // Toggle or set Stealth Mode ([H]): hold fire silently, zero AoC/zone influence,
                // ultra-close spotting distance (especially when hiding in buildings or woods!).
                let mut valid_ids: Vec<usize> = Vec::with_capacity(cmd.unit_ids.len());
                let mut any_unstealthed = false;
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                    let st = s.u_state[i];
                    if matches!(st, STATE_ROUTED | STATE_EMBARKED | STATE_JUMPING) { continue; }
                    if UNIT_DEFS[s.u_type[i] as usize].is_air { continue; }
                    if s.u_stealth_mode[i] == 0 {
                        any_unstealthed = true;
                    }
                    valid_ids.push(i);
                }
                let target_on: u8 = match cmd.flags {
                    1 => 1,
                    2 => 0,
                    _ => if any_unstealthed { 1 } else { 0 },
                };
                for (k_idx, i) in valid_ids.into_iter().enumerate() {
                    if s.u_stealth_mode[i] == target_on { continue; }
                    s.u_stealth_mode[i] = target_on;
                    if target_on != 0 {
                        s.u_target_unit[i] = -1;
                        s.u_aim_timer[i] = 0;
                        s.u_fire_pos_active[i] = 0;
                        s.u_order_flags[i] &= !FLAG_ATTACK_BLDG;
                        if s.u_state[i] == STATE_ATTACK_MOVE {
                            s.u_state[i] = STATE_MOVE;
                        }
                    }
                    if k_idx < 4 {
                        self.push_event(
                            VEV_FLOAT_TEXT,
                            team,
                            s.u_x[i] >> FP_SHIFT,
                            (s.u_y[i] >> FP_SHIFT) - 12,
                            0,
                            0,
                            0,
                            if target_on != 0 { "STEALTH ON" } else { "STEALTH OFF" },
                        );
                    }
                }
            }
            CMD_FIRE_POS => {
                let fx = cmd.x_fp.clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                let fy = cmd.y_fp.clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                for &uid in &cmd.unit_ids {
                    let i = uid as usize;
                    if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                    let st = s.u_state[i];
                    if matches!(st, STATE_ROUTED | STATE_EMBARKED | STATE_JUMPING) { continue; }
                    let def = &UNIT_DEFS[s.u_type[i] as usize];
                    if def.range_px <= 0 || ((def.traits & TRAIT_INDIRECT_ARTY) == 0 && def.splash_px <= 0) {
                        continue;
                    }
                    let want_smoke = (cmd.flags & 1) != 0 || (def.traits & TRAIT_SMOKE_ARTY) != 0;
                    s.u_fire_pos_x[i] = fx;
                    s.u_fire_pos_y[i] = fy;
                    s.u_fire_pos_active[i] = if want_smoke { 2 } else { 1 };
                    s.u_stealth_mode[i] = 0; // Explicit Fire-Position breaks Stealth Mode!
                    s.u_target_unit[i] = -1;
                    s.u_target_bldg[i] = BLDG_NONE;
                    s.u_load_target[i] = -1;
                    s.u_unload_bldg[i] = -1;
                    s.u_order_flags[i] &= !(FLAG_ATTACK_BLDG | FLAG_UNLOAD_AT_DEST | FLAG_REVERSE);
                    if st != STATE_GARRISONED {
                        s.u_state[i] = STATE_IDLE;
                        s.u_target_x[i] = s.u_x[i];
                        s.u_target_y[i] = s.u_y[i];
                    }
                }
            }
            CMD_SPAWN_CARD => {
                let t_idx = (team as usize) & 1;
                let slot = cmd.unit_type as usize;
                let card_cnt = (s.deck_card_cnt[t_idx].max(0) as usize).min(MAX_DECK_CARDS);
                if slot >= card_cnt || s.deck_rem[t_idx][slot] == 0 {
                    return;
                }
                let ut = s.deck_unit[t_idx][slot];
                if (ut as usize) >= NUM_UNIT_TYPES {
                    return;
                }
                let vet = s.deck_vet[t_idx][slot].min(3);
                let trn = s.deck_trn[t_idx][slot];
                let has_trn = trn != NO_TRANSPORT
                    && (trn as usize) < NUM_UNIT_TYPES
                    && UNIT_DEFS[trn as usize].transport_cap > 0;
                let def = &UNIT_DEFS[ut as usize];
                let total_cost = def.cost + if has_trn { UNIT_DEFS[trn as usize].cost } else { 0 };
                let need_slots = if has_trn { 2 } else { 1 };
                if s.req[t_idx] < total_cost || s.unit_alive + need_slots > MAX_UNITS as i32 {
                    return;
                }

                if s.phase == PHASE_DEPLOY {
                    let eff_tier = if has_trn {
                        def.deploy_tier.min(UNIT_DEFS[trn as usize].deploy_tier)
                    } else {
                        def.deploy_tier
                    };
                    let lead_ut = if has_trn { trn } else { ut };
                    let lead_def = &UNIT_DEFS[lead_ut as usize];
                    let lead_nav_mc = unit_nav_move_class(lead_ut);
                    let (min_tx, max_tx) = deploy_max_x(team, eff_tier);
                    let tx = (cmd.x_fp >> (FP_SHIFT + 4)).clamp(min_tx, max_tx) as usize;
                    let ty = (cmd.y_fp >> (FP_SHIFT + 4)).clamp(2, MAP_H as i32 - 3) as usize;
                    let tb = s.tile_bldg[ty * MAP_W + tx];
                    if !has_trn
                        && def.can_garrison
                        && tb != BLDG_NONE
                        && s.b_active[tb as usize] != 0
                        && (s.b_team[tb as usize] == -1 || s.b_team[tb as usize] == team as i8)
                        && s.b_occ_cnt[tb as usize] < s.b_cap[tb as usize]
                    {
                        let (px, py) = s.nearest_building_perimeter_fp(tb as usize, cmd.x_fp, cmd.y_fp, MOVE_INFANTRY);
                        let uid = s.spawn_unit(team, ut, px, py, vet);
                        if uid >= 0 {
                            s.u_platoon[uid as usize] = s.deck_platoon[t_idx][slot];
                            s.garrison_unit_into_building(uid as usize, tb as usize);
                            s.req[t_idx] -= total_cost;
                            s.deck_rem[t_idx][slot] -= 1;
                            let (bx, by) = s.building_center_px(tb as usize);
                            self.push_event(VEV_FLOAT_TEXT, team, bx, by - 10, 0, 0, 0, "GARRISONED");
                        }
                        return;
                    }
                    let tile_tt = s.tile_type[ty * MAP_W + tx];
                    let (sx, sy) = if Self::can_traverse_tile(lead_nav_mc, tile_tt) {
                        find_clear_formation_slot(
                            s,
                            (tx as i32) * TILE_PX + 8,
                            (ty as i32) * TILE_PX + 8,
                            s.tile_elev[ty * MAP_W + tx],
                            lead_def.move_class,
                            &[],
                            false,
                        )
                    } else {
                        return;
                    };
                    let sx_fp = sx << FP_SHIFT;
                    let sy_fp = sy << FP_SHIFT;
                    let plt = s.deck_platoon[t_idx][slot];
                    if has_trn {
                        let tid = s.spawn_unit(team, trn, sx_fp, sy_fp, vet);
                        let uid = s.spawn_unit(team, ut, sx_fp, sy_fp, vet);
                        if tid >= 0 && uid >= 0 {
                            s.u_platoon[tid as usize] = plt;
                            s.u_platoon[uid as usize] = plt;
                            s.embark_unit(uid as usize, tid as usize);
                            s.req[t_idx] -= total_cost;
                            s.deck_rem[t_idx][slot] -= 1;
                            self.push_event(VEV_FLOAT_TEXT, team, sx, sy - 10, 0, 0, 0, "DEPLOYED");
                        } else {
                            if tid >= 0 { s.u_active[tid as usize] = 0; s.unit_alive -= 1; }
                            if uid >= 0 { s.u_active[uid as usize] = 0; s.unit_alive -= 1; }
                        }
                    } else {
                        let uid = s.spawn_unit(team, ut, sx_fp, sy_fp, vet);
                        if uid >= 0 {
                            s.u_platoon[uid as usize] = plt;
                            s.req[t_idx] -= total_cost;
                            s.deck_rem[t_idx][slot] -= 1;
                            self.push_event(VEV_FLOAT_TEXT, team, sx, sy - 10, 0, 0, 0, "DEPLOYED");
                        }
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
                    let plt = s.deck_platoon[t_idx][slot];
                    if has_trn {
                        let tid = s.spawn_unit(team, trn, sx, sy, vet);
                        let uid = s.spawn_unit(team, ut, sx, sy, vet);
                        if tid >= 0 && uid >= 0 {
                            s.u_platoon[tid as usize] = plt;
                            s.u_platoon[uid as usize] = plt;
                            s.embark_unit(uid as usize, tid as usize);
                            s.req[t_idx] -= total_cost;
                            s.deck_rem[t_idx][slot] -= 1;
                            let slots = plan_move_formation(s, team, &[tid as u16], cmd.x_fp, cmd.y_fp);
                            for (u, tx, ty) in slots {
                                s.u_target_x[u] = tx;
                                s.u_target_y[u] = ty;
                                s.u_state[u] = STATE_ATTACK_MOVE;
                            }
                        } else {
                            if tid >= 0 { s.u_active[tid as usize] = 0; s.unit_alive -= 1; }
                            if uid >= 0 { s.u_active[uid as usize] = 0; s.unit_alive -= 1; }
                        }
                    } else {
                        let uid = s.spawn_unit(team, ut, sx, sy, vet);
                        if uid >= 0 {
                            s.u_platoon[uid as usize] = plt;
                            s.req[t_idx] -= total_cost;
                            s.deck_rem[t_idx][slot] -= 1;
                            let slots = plan_move_formation(s, team, &[uid as u16], cmd.x_fp, cmd.y_fp);
                            for (u, tx, ty) in slots {
                                s.u_target_x[u] = tx;
                                s.u_target_y[u] = ty;
                                s.u_state[u] = STATE_ATTACK_MOVE;
                            }
                        }
                    }
                }
            }
            CMD_SPAWN_PLATOON => {
                // 1-Click Regiment Platoon Wave Call-In! Deploys up to 1 unit (+ paired transport) per card
                // assigned to `platoon` (0..9) while REQ & card availability permit, moving/staging in that
                // Platoon's configured doctrine formation!
                let t_idx = (team as usize) & 1;
                let platoon = cmd.flags;
                if (platoon as usize) >= MAX_PLATOONS {
                    return;
                }
                let card_cnt = (s.deck_card_cnt[t_idx].max(0) as usize).min(MAX_DECK_CARDS);
                let face: i16 = if team == 0 { 0 } else { 128 };
                let shape = s.platoon_form[t_idx][platoon as usize];
                let spec = s.map_spec();
                let entries = if team == 0 { &spec.blue_entry } else { &spec.red_entry };
                let target_ty = cmd.y_fp >> (FP_SHIFT + 4);
                let mut best_e = entries[1];
                let mut best_d = i32::MAX;
                for &e in entries {
                    let d = (e.1 - target_ty).abs();
                    if d < best_d { best_d = d; best_e = e; }
                }
                let entry_x = (best_e.0 * TILE_PX + 8) << FP_SHIFT;
                let entry_y = (best_e.1 * TILE_PX + 8) << FP_SHIFT;

                let mut spawned_leads: Vec<u16> = Vec::with_capacity(6);
                for slot in 0..card_cnt {
                    if spawned_leads.len() >= 6 { break; }
                    if s.deck_platoon[t_idx][slot] != platoon || s.deck_rem[t_idx][slot] == 0 {
                        continue;
                    }
                    let ut = s.deck_unit[t_idx][slot];
                    if (ut as usize) >= NUM_UNIT_TYPES { continue; }
                    let vet = s.deck_vet[t_idx][slot].min(3);
                    let trn = s.deck_trn[t_idx][slot];
                    let has_trn = trn != NO_TRANSPORT
                        && (trn as usize) < NUM_UNIT_TYPES
                        && UNIT_DEFS[trn as usize].transport_cap > 0;
                    let def = &UNIT_DEFS[ut as usize];
                    let total_cost = def.cost + if has_trn { UNIT_DEFS[trn as usize].cost } else { 0 };
                    let need_slots = if has_trn { 2 } else { 1 };
                    if s.req[t_idx] < total_cost || s.unit_alive + need_slots > MAX_UNITS as i32 {
                        continue;
                    }
                    let (sx_fp, sy_fp) = if s.phase == PHASE_DEPLOY {
                        let eff_tier = if has_trn {
                            def.deploy_tier.min(UNIT_DEFS[trn as usize].deploy_tier)
                        } else {
                            def.deploy_tier
                        };
                        let (min_tx, max_tx) = deploy_max_x(team, eff_tier);
                        let dx_t = ((cmd.x_fp >> (FP_SHIFT + 4)).clamp(min_tx, max_tx) + (spawned_leads.len() as i32 % 3 - 1) * 2).clamp(min_tx, max_tx);
                        let dy_t = ((cmd.y_fp >> (FP_SHIFT + 4)).clamp(4, MAP_H as i32 - 5) + (spawned_leads.len() as i32 / 3 - 1) * 3).clamp(4, MAP_H as i32 - 5);
                        ((dx_t * TILE_PX + 8) << FP_SHIFT, (dy_t * TILE_PX + 8) << FP_SHIFT)
                    } else {
                        let off_y = ((spawned_leads.len() as i32) - 2) * (TILE_PX * 2);
                        (entry_x, (entry_y + (off_y << FP_SHIFT)).clamp(2 * TILE_FP, WORLD_H_FP - 2 * TILE_FP))
                    };
                    if has_trn {
                        let tid = s.spawn_unit(team, trn, sx_fp, sy_fp, vet);
                        let uid = s.spawn_unit(team, ut, sx_fp, sy_fp, vet);
                        if tid >= 0 && uid >= 0 {
                            s.u_platoon[tid as usize] = platoon;
                            s.u_platoon[uid as usize] = platoon;
                            s.embark_unit(uid as usize, tid as usize);
                            s.req[t_idx] -= total_cost;
                            s.deck_rem[t_idx][slot] -= 1;
                            spawned_leads.push(tid as u16);
                        } else {
                            if tid >= 0 { s.u_active[tid as usize] = 0; s.unit_alive -= 1; }
                            if uid >= 0 { s.u_active[uid as usize] = 0; s.unit_alive -= 1; }
                        }
                    } else {
                        let uid = s.spawn_unit(team, ut, sx_fp, sy_fp, vet);
                        if uid >= 0 {
                            s.u_platoon[uid as usize] = platoon;
                            s.req[t_idx] -= total_cost;
                            s.deck_rem[t_idx][slot] -= 1;
                            spawned_leads.push(uid as u16);
                        }
                    }
                }
                if !spawned_leads.is_empty() {
                    if s.phase == PHASE_DEPLOY {
                        let slots = plan_deploy_formation(s, team, &spawned_leads, cmd.x_fp, cmd.y_fp, face, shape << 2);
                        for (u, tx, ty) in slots {
                            let d = &UNIT_DEFS[s.u_type[u] as usize];
                            let (min_tx, max_tx) = deploy_max_x(team, d.deploy_tier);
                            let cx = tx.clamp((min_tx * TILE_PX) << FP_SHIFT, ((max_tx + 1) * TILE_PX - 1) << FP_SHIFT);
                            let cy = ty.clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                            s.u_x[u] = cx;
                            s.u_y[u] = cy;
                            s.u_prev_x[u] = cx;
                            s.u_prev_y[u] = cy;
                            s.u_target_x[u] = cx;
                            s.u_target_y[u] = cy;
                            s.u_heading[u] = face;
                            s.u_turret_heading[u] = face;
                        }
                        self.push_event(VEV_FLOAT_TEXT, team, cmd.x_fp >> FP_SHIFT, (cmd.y_fp >> FP_SHIFT) - 12, 0, 0, 0, "PLATOON DEPLOYED!");
                    } else {
                        let slots = plan_oriented_formation(s, team, &spawned_leads, cmd.x_fp, cmd.y_fp, face, shape);
                        for (u, tx, ty) in slots {
                            s.u_target_x[u] = tx;
                            s.u_target_y[u] = ty;
                            s.u_state[u] = STATE_ATTACK_MOVE;
                        }
                        self.push_event(VEV_FLOAT_TEXT, team, cmd.x_fp >> FP_SHIFT, (cmd.y_fp >> FP_SHIFT) - 12, 0, 0, 0, "PLATOON WAVE!");
                    }
                }
            }
            CMD_SPAWN => {
                if (cmd.unit_type as usize) >= UNIT_DEFS.len() { return; }
                let def = &UNIT_DEFS[cmd.unit_type as usize];
                let t_idx = (team as usize) & 1;
                let fac = &FACTIONS[s.team_faction_id(team) as usize];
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
                    let nav_mc = unit_nav_move_class(cmd.unit_type);
                    if !Self::can_traverse_tile(nav_mc, s.tile_type[ty * MAP_W + tx]) { return; }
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
                let legacy_types: [u8; 14] = [0, 0, 0, 1, 2, 3, 4, 5, 6, 6, 7, 8, 9, 10];
                let sectors = s.map_spec().sectors;
                for side in 0..2u8 {
                    let t_idx = side as usize;
                    let card_cnt = (s.deck_card_cnt[t_idx].max(0) as usize).min(MAX_DECK_CARDS);
                    // Build deterministic availability-weighted draw table directly from this side's selected ArmyDeck!
                    // Keep CMD & Supply cards at realistic low Regiment ratios (weight 1) so combat arms dominate.
                    let mut weighted_slots: Vec<usize> = Vec::with_capacity(160);
                    for slot in 0..card_cnt {
                        let ut = s.deck_unit[t_idx][slot];
                        if (ut as usize) >= NUM_UNIT_TYPES {
                            continue;
                        }
                        let d = &UNIT_DEFS[ut as usize];
                        let avail = (s.deck_max[t_idx][slot].max(1) as usize).min(12);
                        let w = if d.is_command || d.is_supply { 1 } else { avail };
                        for _ in 0..w {
                            weighted_slots.push(slot);
                        }
                    }

                    let mut spawned_side = 0usize;
                    let max_attempts = per_side * 2;
                    for _ in 0..max_attempts {
                        if spawned_side >= per_side || s.unit_alive >= (MAX_UNITS as i32) - 4 {
                            break;
                        }
                        let (ut, vet, trn_opt, plt) = if !weighted_slots.is_empty() {
                            let slot = weighted_slots[s.rand_int(weighted_slots.len() as i32) as usize];
                            let base_ut = s.deck_unit[t_idx][slot];
                            let trn = s.deck_trn[t_idx][slot];
                            let trn_valid = if trn != NO_TRANSPORT
                                && (trn as usize) < NUM_UNIT_TYPES
                                && UNIT_DEFS[trn as usize].transport_cap > 0
                                && spawned_side + 2 <= per_side
                                && s.unit_alive + 2 < (MAX_UNITS as i32) - 2
                            {
                                Some(trn)
                            } else {
                                None
                            };
                            (
                                base_ut,
                                s.deck_vet[t_idx][slot].min(3),
                                trn_valid,
                                s.deck_platoon[t_idx][slot],
                            )
                        } else {
                            (
                                legacy_types[s.rand_int(legacy_types.len() as i32) as usize],
                                s.rand_int(3) as u8,
                                None,
                                NO_PLATOON,
                            )
                        };
                        let lead_ut = trn_opt.unwrap_or(ut);
                        let tx = if side == 0 { 6 + s.rand_int(26) } else { (MAP_W as i32) - 32 + s.rand_int(26) } as usize;
                        let ty = (6 + s.rand_int((MAP_H as i32) - 12)) as usize;
                        let tt = s.tile_type[ty * MAP_W + tx];
                        if TERRAIN_PROPS[tt as usize].blocks_veh && UNIT_DEFS[lead_ut as usize].move_class != MOVE_AIR_DRONE {
                            continue;
                        }
                        let sx_fp = ((tx as i32) * TILE_PX + 8) << FP_SHIFT;
                        let sy_fp = ((ty as i32) * TILE_PX + 8) << FP_SHIFT;
                        let lane = 1 + s.rand_int(3) as usize;
                        let sec = &sectors[lane];
                        let tgt_x = ((sec.x_tiles + s.rand_int(11) - 5) * TILE_PX) << FP_SHIFT;
                        let tgt_y = ((sec.y_tiles + s.rand_int(11) - 5) * TILE_PX) << FP_SHIFT;

                        if let Some(trn_ut) = trn_opt {
                            let tid = s.spawn_unit(side, trn_ut, sx_fp, sy_fp, vet);
                            let pid = s.spawn_unit(side, ut, sx_fp, sy_fp, vet);
                            if tid >= 0 && pid >= 0 {
                                s.u_platoon[tid as usize] = plt;
                                s.u_platoon[pid as usize] = plt;
                                s.embark_unit(pid as usize, tid as usize);
                                let tu = tid as usize;
                                s.u_target_x[tu] = tgt_x;
                                s.u_target_y[tu] = tgt_y;
                                s.u_state[tu] = STATE_ATTACK_MOVE;
                                spawned_side += 2;
                            } else {
                                if tid >= 0 { s.u_active[tid as usize] = 0; s.unit_alive -= 1; }
                                if pid >= 0 { s.u_active[pid as usize] = 0; s.unit_alive -= 1; }
                            }
                        } else {
                            let uid = s.spawn_unit(side, ut, sx_fp, sy_fp, vet);
                            if uid >= 0 {
                                let u = uid as usize;
                                s.u_platoon[u] = plt;
                                s.u_target_x[u] = tgt_x;
                                s.u_target_y[u] = tgt_y;
                                s.u_state[u] = STATE_ATTACK_MOVE;
                                spawned_side += 1;
                            }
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
        // Deduplicate nearby active fires so sustained salvos feed one organic fire instead of stacking 5 bonfires!
        for k in 0..MAX_FIRES {
            if s.f_active[k] != 0 {
                let dx = (s.f_x[k] - x_fp) >> FP_SHIFT;
                let dy = (s.f_y[k] - y_fp) >> FP_SHIFT;
                if dx * dx + dy * dy <= 22 * 22 {
                    s.f_radius[k] = s.f_radius[k].max(radius_px);
                    s.f_ttl[k] = s.f_ttl[k].max(ttl);
                    return;
                }
            }
        }
        for k in 0..MAX_FIRES {
            if s.f_active[k] == 0 {
                s.f_active[k] = 1;
                s.f_age[k] = 0;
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
        let slot = s.w_active.iter().position(|&a| a == 0);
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
        let w_def = &UNIT_DEFS[(unit_type as usize).min(NUM_UNIT_TYPES - 1)];
        let burn_ttl: i16 = if w_def.is_supply {
            460 // ~23s ammo/fuel cookoff blaze
        } else if w_def.move_class == MOVE_WALKER || w_def.front_armor >= 14 {
            420 // ~21s roaring reactor & armor flames
        } else if w_def.transport_cap >= 2 {
            340 // ~17s APC engine & troop-bay fire
        } else {
            360 // ~18s IFV/vehicle turret & engine fire
        };
        let smoke_ttl: i16 = if w_def.is_supply {
            860
        } else if w_def.move_class == MOVE_WALKER || w_def.front_armor >= 14 {
            840 // ~42s billowing oily black smoke plume
        } else if w_def.transport_cap >= 2 {
            720 // ~36s smoke plume
        } else {
            760 // ~38s smoke plume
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
        self.spawn_projectile_ext(s, src, tgt_unit, tgt_bldg, tx_fp, ty_fp, fam, dmg, supp, pen, spd, 0, 0, 48);
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_projectile_ext(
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
        p_flags: u8,
        splash_px: i16,
        max_ttl: i32,
    ) {
        for i in 0..MAX_PROJ {
            if s.p_active[i] == 0 {
                let shot_seq = (s.tick as u32).wrapping_add(src as u32).wrapping_add(s.u_ammo[src] as u32);
                let (sx, sy, src_z) = Self::unit_muzzle_world(s, src, shot_seq, fam);
                let dx = (tx_fp - sx) >> FP_SHIFT;
                let dy = (ty_fp - sy) >> FP_SHIFT;
                let dist = isqrt((dx as i64) * (dx as i64) + (dy as i64) * (dy as i64)).max(1);
                let min_ttl = if (p_flags & PFLAG_INDIRECT) != 0 { 6 } else { 2 };
                let ttl = ((dist + spd - 1) / spd + if (p_flags & PFLAG_INDIRECT) != 0 { 1 } else { 2 })
                    .clamp(min_ttl, max_ttl) as i16;
                s.p_active[i] = 1;
                s.p_team[i] = s.u_team[src];
                s.p_dmg_family[i] = fam;
                s.p_source_type[i] = s.u_type[src];
                s.p_flags[i] = p_flags;
                s.p_source_unit[i] = src as i16;
                s.p_target_unit[i] = tgt_unit;
                s.p_target_bldg[i] = tgt_bldg;
                s.p_src_z[i] = src_z;
                s.p_damage[i] = dmg;
                s.p_suppress[i] = supp;
                s.p_pen[i] = pen;
                s.p_ttl[i] = ttl;
                s.p_splash[i] = splash_px;
                s.p_x[i] = sx;
                s.p_y[i] = sy;
                s.p_start_x[i] = sx;
                s.p_start_y[i] = sy;
                s.p_target_x[i] = tx_fp;
                s.p_target_y[i] = ty_fp;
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
                let pace = s.deploy_pace_ticks;
                if pace <= 0 {
                    // Instantaneous headless/test deploy path (100% backward-compatible!)
                    if s.blue_ai == 1 && (s.deploy_ai_done & 1) == 0 {
                        crate::engine::ai::run_deploy_phase_ai(self, s, 0);
                        s.deploy_ai_done |= 1;
                    }
                    if self.enable_red_ai && (s.deploy_ai_done & 2) == 0 {
                        crate::engine::ai::run_deploy_phase_ai(self, s, 1);
                        s.deploy_ai_done |= 2;
                    }
                } else {
                    // Paced-out live AI deployment! Blue & Red alternate smoothly by half-pace stagger!
                    let stagger = (pace / 2).max(1);
                    if s.blue_ai == 1 && (s.deploy_ai_done & 1) == 0 && (s.tick - 1) % pace == 0 {
                        crate::engine::ai::step_deploy_phase_ai(self, s, 0);
                    }
                    if self.enable_red_ai
                        && (s.deploy_ai_done & 2) == 0
                        && s.tick >= 1 + stagger
                        && (s.tick - 1 - stagger) % pace == 0
                    {
                        crate::engine::ai::step_deploy_phase_ai(self, s, 1);
                    }
                }
            }
            self.rebuild_spatial_grid(s);
            self.update_spotting(s, s.tick);
            if s.tick <= 2 || s.tick % 5 == 0 {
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
                s.f_age[k] = s.f_age[k].saturating_add(1);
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
        for &u_idx in &self.active_units[..self.active_count] {
            let i = u_idx as usize;
            if s.u_active[i] == 0 { continue; }
            s.u_order_flags[i] &= !(FLAG_LEADER_AURA | FLAG_JAMMED | FLAG_OVERSEER_BUFF);
            if s.u_state[i] != STATE_EMBARKED && s.u_state[i] != STATE_ROUTED {
                let def = &UNIT_DEFS[s.u_type[i] as usize];
                if def.is_command
                    || def.is_supply
                    || def.is_jammer
                    || (def.traits & (TRAIT_OVERSEER | TRAIT_TERROR_AURA | TRAIT_SALVAGE | TRAIT_EW_JAMMER)) != 0
                {
                    emitters[em_cnt] = i as u16;
                    em_cnt += 1;
                }
            }
        }
        for &em_idx in &emitters[..em_cnt] {
            let i = em_idx as usize;
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let team = s.u_team[i];
            let ux = s.u_x[i];
            let uy = s.u_y[i];
            let cx = (ux >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
            let cy = (uy >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);

            let has_overseer = (def.traits & TRAIT_OVERSEER) != 0;
            let has_jammer = def.is_jammer || (def.traits & TRAIT_EW_JAMMER) != 0;
            let has_terror = (def.traits & TRAIT_TERROR_AURA) != 0;
            let has_salvage = (def.traits & TRAIT_SALVAGE) != 0;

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

            // Law 6 (`TRAIT_SALVAGE`): Reclaim nearby `w_active` wrecks within 80 px -> +35 REQ & clear lane!
            if has_salvage && s.wreck_alive > 0 && (tick & 15) == 0 {
                let ux_px = ux >> FP_SHIFT;
                let uy_px = uy >> FP_SHIFT;
                for k in 0..MAX_WRECKS {
                    if s.w_active[k] == 0 { continue; }
                    let wx_px = s.w_x[k] >> FP_SHIFT;
                    let wy_px = s.w_y[k] >> FP_SHIFT;
                    let dx = wx_px - ux_px;
                    let dy = wy_px - uy_px;
                    if dx * dx + dy * dy <= 80 * 80 {
                        s.w_active[k] = 0;
                        s.wreck_alive = (s.wreck_alive - 1).max(0);
                        if s.w_orig_tile[k] != 0xFF {
                            let wtx = ((s.w_x[k] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                            let wty = ((s.w_y[k] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                            let widx = wty * MAP_W + wtx;
                            if s.tile_type[widx] == TERRAIN_WRECK {
                                s.tile_type[widx] = s.w_orig_tile[k];
                                s.terrain_ver += 1;
                            }
                            s.w_orig_tile[k] = 0xFF;
                        }
                        let t_idx = (team as usize) & 1;
                        s.req[t_idx] = (s.req[t_idx] + 35).min(MAX_REQ_BANK);
                        self.push_event(VEV_SALVAGE, team, ux_px, uy_px, wx_px, wy_px, 35, "");
                        self.push_event(VEV_FLOAT_TEXT, team, wx_px, wy_px - 12, 0, 0, 35, "+35 REQ SALVAGE");
                        break;
                    }
                }
            }

            // Friendly Auras: Command (+1 Vet, 120px), Overseer MP (cancels EXPENDABLE, 160px), Supply (105px)
            if def.is_command || has_overseer || def.is_supply {
                let friend_team = (team as usize) & 1;
                for gy in (cy - 2).max(0)..=(cy + 2).min(GRID_H as i32 - 1) {
                    for gx in (cx - 2).max(0)..=(cx + 2).min(GRID_W as i32 - 1) {
                        let mut j = self.cell_head_t[friend_team][(gy as usize) * GRID_W + (gx as usize)];
                        while j != -1 {
                            let ji = j as usize;
                            if ji != i {
                                let dx = (s.u_x[ji] - ux) >> FP_SHIFT;
                                let dy = (s.u_y[ji] - uy) >> FP_SHIFT;
                                let d2 = dx * dx + dy * dy;
                                if def.is_command && d2 <= 120 * 120 {
                                    s.u_order_flags[ji] |= FLAG_LEADER_AURA;
                                    s.u_stress[ji] = (s.u_stress[ji] - 12).max(0);
                                }
                                if has_overseer && d2 <= 160 * 160 {
                                    s.u_order_flags[ji] |= FLAG_OVERSEER_BUFF;
                                    s.u_stress[ji] = (s.u_stress[ji] - 10).max(0);
                                }
                                if def.is_supply && s.u_ammo[i] > 0 && d2 <= 115 * 115 {
                                    let jd = &UNIT_DEFS[s.u_type[ji] as usize];
                                    if !jd.is_supply {
                                        let mut used = 0i16;
                                        if s.u_hp[ji] < s.u_max_hp[ji] { s.u_hp[ji] = (s.u_hp[ji] + 9).min(s.u_max_hp[ji]); used += 2; }
                                        if s.u_ammo[ji] < jd.ammo { s.u_ammo[ji] = (s.u_ammo[ji] + 8).min(jd.ammo); used += 1; }
                                        if s.u_energy[ji] < 1000 { s.u_energy[ji] = (s.u_energy[ji] + 90).min(1000); used += 1; }
                                        if jd.era > 0 && s.u_era[ji] < jd.era && s.u_hp[ji] >= (s.u_max_hp[ji] * 9) / 10 && s.u_ammo[i] >= 25 && (tick & 15) == 0 {
                                            s.u_era[ji] += 1;
                                            used += 20;
                                        }
                                        s.u_stress[ji] = (s.u_stress[ji] - 36).max(0);
                                        if used > 0 {
                                            s.u_ammo[i] = (s.u_ammo[i] - used).max(0);
                                            if (tick & 7) == 0 {
                                                self.push_event(VEV_RESUPPLY, team, ux >> FP_SHIFT, uy >> FP_SHIFT, s.u_x[ji] >> FP_SHIFT, s.u_y[ji] >> FP_SHIFT, used, "");
                                            }
                                        }
                                    }
                                }
                            }
                            j = self.unit_next_t[ji];
                        }
                    }
                }
            }

            // Enemy Debuff Auras: EW Jammer (145px) & Terror Aura (120px)
            if has_jammer || has_terror {
                let enemy_team = ((team ^ 1) as usize) & 1;
                for gy in (cy - 2).max(0)..=(cy + 2).min(GRID_H as i32 - 1) {
                    for gx in (cx - 2).max(0)..=(cx + 2).min(GRID_W as i32 - 1) {
                        let mut j = self.cell_head_t[enemy_team][(gy as usize) * GRID_W + (gx as usize)];
                        while j != -1 {
                            let ji = j as usize;
                            let dx = (s.u_x[ji] - ux) >> FP_SHIFT;
                            let dy = (s.u_y[ji] - uy) >> FP_SHIFT;
                            let d2 = dx * dx + dy * dy;
                            let jd = &UNIT_DEFS[s.u_type[ji] as usize];
                            if has_jammer && d2 <= 145 * 145 {
                                s.u_order_flags[ji] |= FLAG_JAMMED;
                                if jd.is_air
                                    || jd.front_armor >= 12
                                    || jd.special == SpecialKind::Phase
                                    || (jd.traits & (TRAIT_RADAR_AA | TRAIT_GSR)) != 0
                                {
                                    s.u_stress[ji] = (s.u_stress[ji] + 18).min(1000);
                                }
                            }
                            if has_terror && d2 <= 120 * 120 {
                                let mut drain = 22i32;
                                if (jd.traits & TRAIT_RESOLUTE) != 0 { drain = (drain * 75) / 100; }
                                if (jd.traits & TRAIT_SPECIAL_FORCES) != 0 { drain = (drain * 80) / 100; }
                                if (jd.traits & TRAIT_EXPENDABLE) != 0 && (s.u_order_flags[ji] & FLAG_OVERSEER_BUFF) == 0 {
                                    drain = (drain * 150) / 100;
                                }
                                s.u_stress[ji] = (s.u_stress[ji] + drain as i16).min(1000);
                            }
                            j = self.unit_next_t[ji];
                        }
                    }
                }
            }
        }
    }

    fn update_spotting(&mut self, s: &mut SimState, tick: i32) {
        let mask = if s.unit_alive > 96 { 3 } else { 1 };
        let active_cnt = self.active_count;

        // Precompute observer optics * 22, 3D optical elevation & SEAD/CB/GSR lists ONCE per tick!
        let mut max_team_opt = [0i32; 2];
        let mut sead_units = [[0u16; 16]; 2];
        let mut sead_cnt = [0usize; 2];
        let mut has_cb_sensor = [false; 2];
        let mut has_stat_gsr = [false; 2];
        let mut has_air_radar = [false; 2];

        for a in 0..active_cnt {
            let u = self.active_units[a] as usize;
            if s.u_active[u] == 0 || s.u_state[u] == STATE_EMBARKED { continue; }
            let ut = (s.u_team[u] as usize) & 1;
            let def = &UNIT_DEFS[s.u_type[u] as usize];
            if (def.traits & TRAIT_RADAR_AA) != 0 && s.u_radar_off[u] == 0 {
                has_air_radar[ut] = true;
            }
            let fac = &FACTIONS[s.team_faction_id(s.u_team[u]) as usize];
            let stories = Self::unit_garrison_stories(s, u);
            let mut optics = (def.optics * fac.optics_bonus_pct) / 100;
            if stories > 0 {
                optics = (optics * BLDG_OPTICS_PCT[stories]) / 100;
            }
            if (def.traits & TRAIT_SPECIAL_FORCES) != 0 {
                optics = (optics * 115) / 100;
            }
            let stationary = s.u_vx[u] == 0 && s.u_vy[u] == 0;
            if stationary {
                if (def.traits & TRAIT_GSR) != 0 {
                    optics = (optics * 145) / 100;
                    has_stat_gsr[ut] = true;
                } else if (def.traits & TRAIT_SECURITY) != 0 {
                    optics = (optics * 125) / 100;
                }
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

            if (def.traits & TRAIT_SEAD) != 0 && sead_cnt[ut] < 16 {
                sead_units[ut][sead_cnt[ut]] = u as u16;
                sead_cnt[ut] += 1;
            }
            if (def.traits & (TRAIT_GSR | TRAIT_INDIRECT_ARTY)) != 0 {
                has_cb_sensor[ut] = true;
            }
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
            let in_woods = is_woods_tile(tile);

            let mut seen = false;
            let mut spotted_by_blue_drone = false;

            // Law 3: Active Radar AA (`u_radar_off == 0`) emits electromagnetic signature automatically
            // detectable by enemy `TRAIT_SEAD` out to `sead.range_px`!
            if (my_def.traits & TRAIT_RADAR_AA) != 0 && s.u_radar_off[i] == 0 && sead_cnt[enemy_idx] > 0 {
                for &su_raw in &sead_units[enemy_idx][..sead_cnt[enemy_idx]] {
                    let su = su_raw as usize;
                    let sdef = &UNIT_DEFS[s.u_type[su] as usize];
                    let dx = (s.u_x[su] - ux) >> FP_SHIFT;
                    let dy = (s.u_y[su] - uy) >> FP_SHIFT;
                    if dx * dx + dy * dy <= sdef.range_px * sdef.range_px {
                        seen = true;
                        break;
                    }
                }
            }

            // Law 5: Active Counter-Battery Ping (`u_cb_ping_ttl > 0`) briefly reveals firing battery
            // to enemy counter-battery / GSR sensors!
            if !seen && s.u_cb_ping_ttl[i] > 0 && has_cb_sensor[enemy_idx] {
                seen = true;
            }

            if !seen {
                let mut stealth10 = my_def.stealth10;
                let in_air = my_def.is_air || s.u_state[i] == STATE_JUMPING;
                let stealth_on = s.u_stealth_mode[i] != 0 && !in_air;
                if !in_air {
                    let conceal = if s.u_state[i] == STATE_GARRISONED { 34 } else { TERRAIN_PROPS[tile as usize].conceal_mul10 };
                    stealth10 = (stealth10 * conceal) / 10;
                    // Law 7: `AFFINITY_WOODS` (+35% stealth inside forest/hedgerow!)
                    if my_def.terrain_affinity == AFFINITY_WOODS && in_woods {
                        stealth10 = (stealth10 * 135) / 100;
                    }
                    if stealth_on {
                        let in_cov = s.u_state[i] == STATE_GARRISONED
                            || matches!(tile, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER | TERRAIN_RUIN | TERRAIN_WRECK);
                        stealth10 = (stealth10 * if in_cov { 24 } else { 18 }) / 10;
                    }
                    if Self::is_in_smoke(s, ux, uy) { stealth10 = (stealth10 * 45) / 10; }
                }
                if s.u_state[i] == STATE_PHASING { stealth10 *= 2; }
                if s.u_sub_depth[i] > 0 { stealth10 *= 5; }
                // WARNO Stationary `TRAIT_SNIPER` (`Exceptional+` stealth tier while stationary & silent!)
                if !in_air
                    && (my_def.traits & TRAIT_SNIPER) != 0
                    && s.u_vx[i] == 0
                    && s.u_vy[i] == 0
                    && s.u_noise_timer[i] == 0
                {
                    stealth10 = (stealth10 * 135) / 100;
                }
                if s.u_noise_timer[i] > 0 {
                    // Suppressed Sniper rifles degrade stealth less severely (68%) than unsuppressed guns (50%)!
                    stealth10 = if (my_def.traits & TRAIT_SNIPER) != 0 {
                        ((stealth10 * 68) / 100).max(10)
                    } else {
                        (stealth10 >> 1).max(8)
                    };
                } else if s.u_vx[i] != 0 || s.u_vy[i] != 0 {
                    stealth10 = if stealth_on {
                        ((stealth10 * 92) / 100).max(12)
                    } else {
                        ((stealth10 * 8) / 10).max(10)
                    };
                }

                let min_spot_r = if stealth_on { 26 } else { 36 };
                // Stealth air recon (OWL / NIGHTJAR, stealth10 >= 20) evades casual ground vision down to 195px,
                // while active Radar AA / stationary GSR still lock them out to 340px!
                let base_air_floor = if my_def.is_air && my_def.stealth10 >= 20 { 195 } else { 320 };
                let max_air_floor = if has_air_radar[enemy_idx] || has_stat_gsr[enemy_idx] { 340 } else { base_air_floor };
                let stealth_denom = (stealth10 * 10).max(10);
                // Account for stationary GSR piercing woods concealment when computing spatial search radius!
                let search_denom = if in_woods && has_stat_gsr[enemy_idx] {
                    ((stealth_denom * 40) / 100).max(10)
                } else {
                    stealth_denom
                };
                let mut max_spot_r = (max_team_opt[enemy_idx] * 22) / search_denom;
                if in_air { max_spot_r = max_spot_r.max(max_air_floor); }
                if s.u_sub_depth[i] > 0 && has_stat_gsr[enemy_idx] {
                    max_spot_r = max_spot_r.max(120);
                }
                max_spot_r = max_spot_r.clamp(min_spot_r, 480);
                let max_spot_sq = max_spot_r * max_spot_r;
                let span = ((max_spot_r >> 7) + 1).min(3);

                let cx = (ux >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
                let cy = (uy >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);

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
                                let obs_def = &UNIT_DEFS[s.u_type[oi] as usize];
                                let obs_stat_gsr = (obs_def.traits & TRAIT_GSR) != 0 && s.u_vx[oi] == 0 && s.u_vy[oi] == 0;
                                // Subterranean burrowed units can ONLY be sensed by stationary seismic GSR within 120px!
                                if s.u_sub_depth[i] > 0 {
                                    if obs_stat_gsr && d2 <= 120 * 120 {
                                        seen = true;
                                        break 'outer;
                                    }
                                    obs = self.unit_next_t[oi];
                                    continue;
                                }
                                let eff_denom = if obs_stat_gsr && in_woods {
                                    ((stealth_denom * 40) / 100).max(10)
                                } else {
                                    stealth_denom
                                };
                                let mut spot_dist = self.obs_optics[oi] / eff_denom;
                                if in_air {
                                    let obs_radar_air = ((obs_def.traits & TRAIT_RADAR_AA) != 0 && s.u_radar_off[oi] == 0) || obs_stat_gsr;
                                    spot_dist = spot_dist.max(if obs_radar_air { 340 } else { base_air_floor });
                                }
                                spot_dist = spot_dist.clamp(min_spot_r, 480);

                                if d2 <= spot_dist * spot_dist {
                                    let los_ok = if obs_stat_gsr && in_woods && d2 <= 220 * 220 {
                                        // Stationary GSR ground-radar pierces forest foliage cleanly!
                                        !Self::is_in_smoke(s, ux, uy)
                                    } else {
                                        Self::has_line_of_sight_ext(
                                            s,
                                            s.u_x[oi], s.u_y[oi], self.obs_el[oi], s.u_garrison_bldg[oi],
                                            ux, uy, tgt_el, tgt_bldg,
                                            obs_def.is_air, in_air,
                                        )
                                    };
                                    if los_ok {
                                        seen = true;
                                        if enemy_team == 0 && obs_def.is_air && obs_def.tab == TAB_REC {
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
            let nav_mc = unit_nav_move_class(s.u_type[i]);
            let team = s.u_team[i];
            let fac = &FACTIONS[s.team_faction_id(team) as usize];
            let enemy_team = team ^ 1;
            s.u_prev_x[i] = s.u_x[i];
            s.u_prev_y[i] = s.u_y[i];
            s.u_vx[i] = 0;
            s.u_vy[i] = 0;

            if s.u_reload_timer[i] > 0 { s.u_reload_timer[i] -= 1; }
            if (s.u_order_flags[i] & FLAG_JAMMED) == 0 || (tick & 1) == 0 {
                for slot in 0..MAX_ACTION_SLOTS {
                    if s.u_act_cd[i][slot] > 0 {
                        s.u_act_cd[i][slot] -= 1;
                    }
                }
                s.u_special_cd[i] = s.u_act_cd[i][0];
            }
            if s.u_noise_timer[i] > 0 { s.u_noise_timer[i] -= 1; }
            if s.u_cb_ping_ttl[i] > 0 { s.u_cb_ping_ttl[i] -= 1; }
            if s.u_energy[i] < 1000 {
                let regen = if (s.u_order_flags[i] & FLAG_JAMMED) != 0 { 1 } else { 3 + fac.energy_regen_add };
                s.u_energy[i] = (s.u_energy[i] + regen).min(1000);
            }

            let eff_vet = ((s.u_vet[i] as usize) + if (s.u_order_flags[i] & FLAG_LEADER_AURA) != 0 { 1 } else { 0 }).min(3);
            if s.u_stress[i] > 0 {
                let mut stress_regen = VET_REGEN_PER_TICK[eff_vet] as i32;
                if (def.traits & TRAIT_RESOLUTE) != 0 {
                    stress_regen = (stress_regen * 150) / 100;
                }
                s.u_stress[i] = (s.u_stress[i] - stress_regen.max(1) as i16).max(0);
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
                s.u_fire_pos_active[i] = 0;
                s.u_sub_depth[i] = 0;
                s.u_stealth_mode[i] = 0;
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
                            3 => "SPIRE +45% RNG!",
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

            // Target acquisition (enemies — honoring Laws 2, 3, 5, 6!)
            let is_indirect_arty = (def.traits & TRAIT_INDIRECT_ARTY) != 0;
            let mut tgt = s.u_target_unit[i];
            if tgt >= 0 {
                let tu = tgt as usize;
                if s.u_active[tu] == 0
                    || s.u_state[tu] == STATE_EMBARKED
                    || (s.u_spotted[tu] & (1 << team)) == 0
                    || !Self::can_engage_target(s, i, tu)
                {
                    tgt = -1;
                    s.u_target_unit[i] = -1;
                }
            }
            if tgt == -1
                && bldg_attack_target < 0
                && s.u_fire_pos_active[i] == 0
                && s.u_stealth_mode[i] == 0
                && def.range_px > 0
                && coh < 4
                && s.u_sub_depth[i] == 0
                && ((def.traits & TRAIT_RADAR_AA) == 0 || s.u_radar_off[i] == 0)
                && ((((i as i32) + tick) & 3) == 0 || s.u_state[i] == STATE_IDLE || s.u_state[i] == STATE_GARRISONED)
            {
                tgt = self.find_best_target(s, i, def, team, enemy_team);
                if tgt >= 0 { s.u_target_unit[i] = tgt; }
            }

            let my_obs_el = cur_elev.saturating_add(cur_stories as u8);
            let mut can_fire_unit = false;
            let mut can_fire_bldg = false;
            let mut can_fire_pos = false;
            let mut dist_to_tgt = 9999i32;

            // Ground Fire-Position check (`CMD_FIRE_POS`, Law 5!)
            if s.u_fire_pos_active[i] != 0
                && def.range_px > 0
                && s.u_ammo[i] > 0
                && coh < 4
                && s.u_sub_depth[i] == 0
                && s.u_vx[i] == 0
                && s.u_vy[i] == 0
            {
                let dx_px = (s.u_fire_pos_x[i] - s.u_x[i]) >> FP_SHIFT;
                let dy_px = (s.u_fire_pos_y[i] - s.u_y[i]) >> FP_SHIFT;
                let fp_dist = isqrt((dx_px as i64) * (dx_px as i64) + (dy_px as i64) * (dy_px as i64));
                let eff_r = Self::unit_effective_range_px(s, i, cur_elev);
                if fp_dist >= def.min_range_px
                    && fp_dist <= eff_r
                    && (is_indirect_arty
                        || Self::has_line_of_sight_ext(
                            s,
                            s.u_x[i], s.u_y[i], my_obs_el, s.u_garrison_bldg[i],
                            s.u_fire_pos_x[i], s.u_fire_pos_y[i], cur_elev, -1,
                            def.is_air, false,
                        ))
                {
                    can_fire_pos = true;
                    dist_to_tgt = fp_dist;
                }
            }

            if !can_fire_pos && tgt >= 0 && def.range_px > 0 && s.u_ammo[i] > 0 && coh < 4 && Self::can_engage_target(s, i, tgt as usize) {
                let tu = tgt as usize;
                let dx_px = (s.u_x[tu] - s.u_x[i]) >> FP_SHIFT;
                let dy_px = (s.u_y[tu] - s.u_y[i]) >> FP_SHIFT;
                dist_to_tgt = isqrt((dx_px as i64) * (dx_px as i64) + (dy_px as i64) * (dy_px as i64));
                let tgt_air = UNIT_DEFS[s.u_type[tu] as usize].is_air || s.u_state[tu] == STATE_JUMPING;
                let t_tx = ((s.u_x[tu] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                let t_ty = ((s.u_y[tu] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                let t_el_base = s.tile_elev[t_ty * MAP_W + t_tx];
                let eff_range = Self::unit_effective_range_px(s, i, t_el_base);
                if dist_to_tgt >= def.min_range_px && dist_to_tgt <= eff_range {
                    let tgt_obs_el = t_el_base.saturating_add(Self::unit_garrison_stories(s, tu) as u8);
                    let los_ok = is_indirect_arty
                        || def.target_domain == TARGET_SEAD
                        || Self::has_line_of_sight_ext(
                            s,
                            s.u_x[i], s.u_y[i], my_obs_el, s.u_garrison_bldg[i],
                            s.u_x[tu], s.u_y[tu], tgt_obs_el, s.u_garrison_bldg[tu],
                            def.is_air, tgt_air,
                        );
                    if los_ok {
                        can_fire_unit = true;
                    }
                }
            }

            // Direct building demolition check (CMD_ATTACK_BLDG!)
            if !can_fire_pos && !can_fire_unit && bldg_attack_target >= 0 && def.range_px > 0 && s.u_ammo[i] > 0 && coh < 4 && s.u_sub_depth[i] == 0 {
                let tb = bldg_attack_target as usize;
                let (bcx, bcy) = s.building_center_px(tb);
                let dx_px = bcx - (s.u_x[i] >> FP_SHIFT);
                let dy_px = bcy - (s.u_y[i] >> FP_SHIFT);
                dist_to_tgt = isqrt((dx_px as i64) * (dx_px as i64) + (dy_px as i64) * (dy_px as i64));
                let b_el = s.building_base_elev(tb);
                let eff_range = Self::unit_effective_range_px(s, i, b_el) + 14;
                if dist_to_tgt >= def.min_range_px
                    && dist_to_tgt <= eff_range
                    && (is_indirect_arty
                        || Self::has_line_of_sight_ext(
                            s,
                            s.u_x[i], s.u_y[i], my_obs_el, s.u_garrison_bldg[i],
                            bcx << FP_SHIFT, bcy << FP_SHIFT, b_el.saturating_add(s.b_stories[tb]), tb as i16,
                            def.is_air, false,
                        ))
                {
                    can_fire_bldg = true;
                }
            }

            let can_fire = can_fire_pos || can_fire_unit || can_fire_bldg;
            // Halt cleanly at standoff range when executing an explicit Attack-Unit order (where the move destination
            // is the enemy unit's own coordinates), and halt at physical contact (`<= 28px`) on general Attack-Move
            // so advancing tanks still push into woods/ambushes while NEVER driving into or colliding with enemies!
            let marching_onto_target = can_fire_unit && tgt >= 0 && {
                let tu = tgt as usize;
                let gdx = ((s.u_target_x[i] - s.u_x[tu]) >> FP_SHIFT).abs();
                let gdy = ((s.u_target_y[i] - s.u_y[tu]) >> FP_SHIFT).abs();
                gdx <= 20 && gdy <= 20
            };
            let explicit_atk_standoff = marching_onto_target
                && s.u_state[i] == STATE_ATTACK_MOVE
                && !def.is_air
                && dist_to_tgt <= ((def.range_px * 88) / 100).max(52);
            let close_combat_halt = can_fire_unit
                && s.u_state[i] == STATE_ATTACK_MOVE
                && !def.is_air
                && dist_to_tgt <= 28;
            // Hovering gunships/VTOLs & SEAD on Attack-Move halt at firing standoff so they pivot nose onto target!
            let air_atk_standoff = can_fire_unit
                && def.is_air
                && s.u_state[i] == STATE_ATTACK_MOVE
                && dist_to_tgt <= ((def.range_px * 86) / 100).max(48);
            // Mech walkers with a target behind their ±90° waist arc halt on Attack-Move to pivot legs toward the threat!
            let mech_rear_pivot = can_fire_unit
                && Self::is_mech_walker(def)
                && s.u_state[i] == STATE_ATTACK_MOVE
                && tgt >= 0
                && {
                    let tu = tgt as usize;
                    let a_t = atan2_256(s.u_y[tu] - s.u_y[i], s.u_x[tu] - s.u_x[i]);
                    angle_diff_256(s.u_heading[i], a_t).abs() > 60
                };
            let stop_to_fire = can_fire_pos
                || (can_fire_unit && s.u_state[i] == STATE_ATTACK_MOVE && (def.move_class == MOVE_INFANTRY || is_indirect_arty))
                || explicit_atk_standoff
                || close_combat_halt
                || air_atk_standoff
                || mech_rear_pivot
                || can_fire_bldg;

            // Flow-Field Driven Movement (garrisoned units stay put inside their building!)
            let (orig_target_x, orig_target_y) = (s.u_target_x[i], s.u_target_y[i]);
            let mut move_dist_px = 9999i32;
            if !stop_to_fire && (s.u_state[i] == STATE_MOVE || s.u_state[i] == STATE_ATTACK_MOVE || s.u_state[i] == STATE_ROUTED) {
                // Law 6 (`TRAIT_SUBTERRANEAN`): Burrowed Mole Drill-APC tunnels directly beneath open soil,
                // blocked by concrete/tarmac/plaza/water, and surfaces on arrival!
                if s.u_sub_depth[i] > 0 {
                    let dx_goal = s.u_target_x[i] - s.u_x[i];
                    let dy_goal = s.u_target_y[i] - s.u_y[i];
                    let gx_px = (dx_goal >> FP_SHIFT) as i64;
                    let gy_px = (dy_goal >> FP_SHIFT) as i64;
                    let dist_px = isqrt(gx_px * gx_px + gy_px * gy_px);
                    move_dist_px = dist_px;
                    if dist_px <= 8 {
                        s.u_sub_depth[i] = 0;
                        s.u_state[i] = STATE_IDLE;
                        s.u_target_x[i] = s.u_x[i];
                        s.u_target_y[i] = s.u_y[i];
                        s.u_stall_ticks[i] = 0;
                        self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 12, 0, 0, 0, "SURFACED!");
                    } else {
                        let spd_fp = (((def.speed_fp * 85) / 100) * COHESION_SPEED_PCT[coh] / 100).max(32);
                        let eff_spd_fp = spd_fp.min((dist_px << FP_SHIFT).max(32));
                        let step_x = (((dx_goal as i64) * (eff_spd_fp as i64)) / ((dist_px as i64) << FP_SHIFT)) as i32;
                        let step_y = (((dy_goal as i64) * (eff_spd_fp as i64)) / ((dist_px as i64) << FP_SHIFT)) as i32;
                        let nx = (s.u_x[i] + step_x).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                        let ny = (s.u_y[i] + step_y).clamp(TILE_FP, WORLD_H_FP - TILE_FP);
                        let n_idx = ((ny >> (FP_SHIFT + 4)) as usize) * MAP_W + ((nx >> (FP_SHIFT + 4)) as usize);
                        if is_burrowable_soil(s.tile_type[n_idx]) {
                            s.u_x[i] = nx;
                            s.u_y[i] = ny;
                            s.u_vx[i] = step_x;
                            s.u_vy[i] = step_y;
                            s.u_heading[i] = atan2_256(step_y, step_x);
                            s.u_turret_heading[i] = s.u_heading[i];
                        } else {
                            // Blocked by concrete/tarmac/plaza/water/building!
                            s.u_state[i] = STATE_IDLE;
                            s.u_target_x[i] = s.u_x[i];
                            s.u_target_y[i] = s.u_y[i];
                            self.push_event(VEV_FLOAT_TEXT, team, s.u_x[i] >> FP_SHIFT, (s.u_y[i] >> FP_SHIFT) - 12, 0, 0, 0, "BLOCKED BY PAVING!");
                        }
                    }
                } else {
                // Target sanitization: never let a non-garrison/non-boarding ground target stay trapped inside a building/wall!
                if !def.is_air && s.u_target_bldg[i] == BLDG_NONE && s.u_load_target[i] < 0 {
                    let tg_tx = ((s.u_target_x[i] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                    let tg_ty = ((s.u_target_y[i] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                    if !is_tile_passable(nav_mc, s.tile_type[tg_ty * MAP_W + tg_tx])
                        && let Some((sx_fp, sy_fp)) = Self::snap_passable_target(
                            s, nav_mc, tg_tx as i32, tg_ty as i32, cur_tx as i32, cur_ty as i32,
                        )
                    {
                        s.u_target_x[i] = sx_fp;
                        s.u_target_y[i] = sy_fp;
                    }
                }

                let dx_goal = s.u_target_x[i] - s.u_x[i];
                let dy_goal = s.u_target_y[i] - s.u_y[i];
                let gx_px = (dx_goal >> FP_SHIFT) as i64;
                let gy_px = (dy_goal >> FP_SHIFT) as i64;
                let dist_px = isqrt(gx_px * gx_px + gy_px * gy_px);
                move_dist_px = dist_px;

                let adj_wall = !def.is_air && (
                    (cur_tx + 1 < MAP_W && Self::is_solid_obstacle_for(nav_mc, s.tile_type[cur_ty * MAP_W + cur_tx + 1]))
                    || (cur_tx > 0 && Self::is_solid_obstacle_for(nav_mc, s.tile_type[cur_ty * MAP_W + cur_tx - 1]))
                    || (cur_ty + 1 < MAP_H && Self::is_solid_obstacle_for(nav_mc, s.tile_type[(cur_ty + 1) * MAP_W + cur_tx]))
                    || (cur_ty > 0 && Self::is_solid_obstacle_for(nav_mc, s.tile_type[(cur_ty - 1) * MAP_W + cur_tx]))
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
                            MOVE_WHEEL => if nav_mc == MOVE_WHEEL_AMPHIB && cur_tile == TERRAIN_WATER { 52 } else { tp.speed_whl_pct },
                            MOVE_WALKER => tp.speed_wlk_pct,
                            _ => 100,
                        };
                        if t_spd <= 0 && def.move_class != MOVE_AIR_DRONE { t_spd = 35; }
                        // Law 7: Terrain Affinity Mastery speed modifiers!
                        if !def.is_air {
                            match def.terrain_affinity {
                                AFFINITY_WOODS if is_woods_tile(cur_tile) => {
                                    t_spd = (t_spd * 125) / 100;
                                }
                                AFFINITY_URBAN if is_rubble_tile(cur_tile) => {
                                    t_spd = t_spd.max(95);
                                }
                                AFFINITY_OPEN if is_woods_tile(cur_tile) || is_rubble_tile(cur_tile) => {
                                    t_spd = (t_spd * 75) / 100;
                                }
                                AFFINITY_AMP if cur_tile == TERRAIN_FORD => {
                                    t_spd = t_spd.max(85);
                                }
                                _ => {}
                            }
                            if nav_mc == MOVE_WHEEL_AMPHIB && cur_tile == TERRAIN_FORD {
                                t_spd = t_spd.max(85);
                            }
                            if (def.traits & TRAIT_SPECIAL_FORCES) != 0 {
                                t_spd = (t_spd * 115) / 100;
                            }
                        }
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
                        if s.u_stealth_mode[i] != 0 && !def.is_air {
                            t_spd = (t_spd * 72) / 100; // Silent cautious creep while in Stealth Mode!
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
                            Self::can_step_tile(nav_mc, cur_tile, cur_elev, s.tile_type[p_idx], s.tile_elev[p_idx])
                        };
                        let nav_pclass = if !def.is_air {
                            self.flow_cache.ensure_nav(&s.tile_type, &s.tile_elev, terrain_ver, nav_mc)
                        } else {
                            0
                        };
                        let direct_walk_ok = def.is_air
                            || (dist_px <= 512
                                && direct_px_clear
                                && Self::has_clear_walk_line_nav(
                                    s, nav_mc, self.flow_cache.nav_adj_mask(nav_pclass),
                                    cur_tx as i32, cur_ty as i32, g_tx as i32, g_ty as i32, true,
                                )
                                && Self::has_clear_subtile_ray(s, nav_mc, s.u_x[i], s.u_y[i], s.u_target_x[i], s.u_target_y[i]));

                        if !direct_walk_ok {
                            // 2A. Exact 1-tile local 23x23 obstacle avoidance when close to a building/wall:
                            // eliminates coarse 8x8 bucket-sink traps & corner ping-pong around urban blocks!
                            let mut used_local = false;
                            if (cur_tx as i32 - g_tx as i32).abs() <= 10 && (cur_ty as i32 - g_ty as i32).abs() <= 10 {
                                let (l_cnt, l_pts) = self.flow_cache.local_obstacle_lookahead(
                                    &s.tile_type, &s.tile_elev, terrain_ver, nav_mc,
                                    cur_tx as i32, cur_ty as i32, g_tx as i32, g_ty as i32,
                                );
                                if l_cnt > 0 {
                                    let mut chosen = l_pts[0];
                                    for k in (1..l_cnt).rev() {
                                        let (lx, ly) = l_pts[k];
                                        let wpx = (lx * TILE_PX + 8) << FP_SHIFT;
                                        let wpy = (ly * TILE_PX + 8) << FP_SHIFT;
                                        if Self::has_clear_subtile_ray(s, nav_mc, s.u_x[i], s.u_y[i], wpx, wpy) {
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
                                    &s.tile_type, &s.tile_elev, terrain_ver, nav_mc,
                                    if dist_px > 420 { ((g_tx & !15) + 8).min(MAP_W - 1) } else { g_tx },
                                    if dist_px > 420 { ((g_ty & !15) + 8).min(MAP_H - 1) } else { g_ty },
                                    use_fine,
                                );

                                let (svx, svy) = self.flow_cache.sample_smooth_dir(
                                    slot, s.u_x[i], s.u_y[i], &s.tile_type, &s.tile_elev, nav_mc,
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
                                        if Self::has_clear_walk_line_nav(s, nav_mc, adj_m, cur_tx as i32, cur_ty as i32, lx, ly, false)
                                            && Self::has_clear_subtile_ray(s, nav_mc, s.u_x[i], s.u_y[i], wpx, wpy)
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
                                    if !Self::can_step_tile(nav_mc, cur_tile, cur_elev, s.tile_type[test_idx], s.tile_elev[test_idx]) {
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
                            let east_blk = cur_tx + 1 < MAP_W && Self::is_solid_obstacle_for(nav_mc, s.tile_type[cur_ty * MAP_W + cur_tx + 1]);
                            let west_blk = cur_tx > 0 && Self::is_solid_obstacle_for(nav_mc, s.tile_type[cur_ty * MAP_W + cur_tx - 1]);
                            let south_blk = cur_ty + 1 < MAP_H && Self::is_solid_obstacle_for(nav_mc, s.tile_type[(cur_ty + 1) * MAP_W + cur_tx]);
                            let north_blk = cur_ty > 0 && Self::is_solid_obstacle_for(nav_mc, s.tile_type[(cur_ty - 1) * MAP_W + cur_tx]);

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
                        let ntx = (nx >> (FP_SHIFT + 4)) as usize;
                        let nty = (ny >> (FP_SHIFT + 4)) as usize;
                        if Self::can_step_tile_safe(s, nav_mc, cur_tx, cur_ty, cur_tile, cur_elev, ntx, nty) {
                            s.u_x[i] = nx; s.u_y[i] = ny;
                            s.u_vx[i] = step_x; s.u_vy[i] = step_y;
                        } else {
                            wall_clipped = true;
                            let min_slide = (eff_spd_fp / 5).max(24);
                            let ix_only = cur_ty * MAP_W + ntx;
                            let iy_only = nty * MAP_W + cur_tx;
                            if step_x.abs() >= min_slide
                                && Self::can_step_tile(nav_mc, cur_tile, cur_elev, s.tile_type[ix_only], s.tile_elev[ix_only])
                            {
                                s.u_x[i] = nx; s.u_vx[i] = step_x; s.u_vy[i] = 0;
                            } else if step_y.abs() >= min_slide
                                && Self::can_step_tile(nav_mc, cur_tile, cur_elev, s.tile_type[iy_only], s.tile_elev[iy_only])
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
                        let min_turn_fp = if wall_clipped { 72 } else if def.move_class == MOVE_WALKER { 28 } else { 44 };
                        if moved_fp >= min_turn_fp && (s.u_vx[i] != 0 || s.u_vy[i] != 0) {
                            let move_ang = atan2_256(s.u_vy[i], s.u_vx[i]);
                            let desired = if (s.u_order_flags[i] & FLAG_REVERSE) != 0 { (move_ang + 128) & 255 } else { move_ang };
                            let diff = angle_diff_256(s.u_heading[i], desired);
                            if diff.abs() >= if wall_clipped { 10 } else { 3 } {
                                let base_tr = Self::hull_turn_rate_256(def);
                                let tr = if wall_clipped { (base_tr / 2).max(2) } else { base_tr };
                                s.u_heading[i] = if diff > tr { (s.u_heading[i] + tr) & 255 }
                                    else if diff < -tr { (s.u_heading[i] - tr) & 255 }
                                    else { desired };
                                if !Self::unit_has_independent_turret(def) {
                                    s.u_turret_heading[i] = s.u_heading[i];
                                }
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
                }
            } else {
                s.u_stall_ticks[i] = 0;
                // Autonomous Tactical Duck-to-Cover for stationary foot infantry under contact/fire:
                // If an idle squad is exposed on open ground while fighting or suppressed, it automatically
                // hustles up to 4 tiles (~64px) into the nearest uncrowded ground cover (sandbag battlement,
                // pillbox, oil barrels, low wall, burnt car, deadwood, or ruin) without leaving its sector!
                if s.phase == PHASE_BATTLE
                    && s.u_state[i] == STATE_IDLE
                    && def.move_class == MOVE_INFANTRY
                    && !def.is_air
                    && !def.is_command
                    && s.u_garrison_bldg[i] < 0
                    && s.u_load_target[i] < 0
                    && s.u_target_bldg[i] == BLDG_NONE
                    && s.u_fire_pos_active[i] == 0
                    && coh < 4
                    && (tgt >= 0 || s.u_stress[i] > 0)
                    && (((i as i32) + tick) & 15) == 0
                    && !matches!(cur_tile, TERRAIN_LIGHT_COVER | TERRAIN_DENSE_COVER | TERRAIN_RUIN | TERRAIN_WRECK)
                {
                    let cur_z = s.tile_zone[cur_ty * MAP_W + cur_tx];
                    let ux_px = s.u_x[i] >> FP_SHIFT;
                    let uy_px = s.u_y[i] >> FP_SHIFT;
                    let foe_xy = if tgt >= 0 && (tgt as usize) < MAX_UNITS && s.u_active[tgt as usize] != 0 {
                        Some((s.u_x[tgt as usize] >> FP_SHIFT, s.u_y[tgt as usize] >> FP_SHIFT))
                    } else {
                        None
                    };
                    let mut best_cov: Option<(i32, i32, i32)> = None;
                    for dy in -4..=4i32 {
                        for dx in -4..=4i32 {
                            let d2 = dx * dx + dy * dy;
                            if d2 == 0 || d2 > 16 { continue; }
                            let tx = (cur_tx as i32) + dx;
                            let ty = (cur_ty as i32) + dy;
                            if tx < 3 || tx >= MAP_W as i32 - 3 || ty < 3 || ty >= MAP_H as i32 - 3 { continue; }
                            let tidx = (ty as usize) * MAP_W + (tx as usize);
                            let tt = s.tile_type[tidx];
                            if !matches!(tt, TERRAIN_LIGHT_COVER | TERRAIN_DENSE_COVER | TERRAIN_RUIN | TERRAIN_WRECK) {
                                continue;
                            }
                            if cur_z >= 0 && s.tile_zone[tidx] != cur_z { continue; }
                            let wx = tx * TILE_PX + 8;
                            let wy = ty * TILE_PX + 8;
                            // Skip cover tiles already occupied by another friendly squad so squads fan out!
                            let gcx = ((wx << FP_SHIFT) >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1) as usize;
                            let gcy = ((wy << FP_SHIFT) >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1) as usize;
                            let mut occupied = false;
                            let mut o = self.cell_head_t[(team as usize) & 1][gcy * GRID_W + gcx];
                            while o != -1 {
                                let oi = o as usize;
                                if oi != i && !UNIT_DEFS[s.u_type[oi] as usize].is_air {
                                    let odx = (s.u_x[oi] >> FP_SHIFT) - wx;
                                    let ody = (s.u_y[oi] >> FP_SHIFT) - wy;
                                    if odx * odx + ody * ody < 20 * 20 {
                                        occupied = true;
                                        break;
                                    }
                                }
                                o = self.unit_next_t[oi];
                            }
                            if occupied { continue; }
                            // Don't sprint straight toward an enemy if retreating/sidestepping is available
                            let mut foe_bias = 0i32;
                            if let Some((fx, fy)) = foe_xy {
                                let d2_cur = ((ux_px - fx) as i64).pow(2) + ((uy_px - fy) as i64).pow(2);
                                let d2_new = ((wx - fx) as i64).pow(2) + ((wy - fy) as i64).pow(2);
                                if d2_new + 32 * 32 < d2_cur {
                                    foe_bias = -25;
                                }
                            }
                            let base_val = if tt == TERRAIN_DENSE_COVER { 90 } else { 85 };
                            let sc = base_val + foe_bias - d2 * 5;
                            if best_cov.is_none_or(|(_, _, bs)| sc > bs) {
                                best_cov = Some((wx, wy, sc));
                            }
                        }
                    }
                    if let Some((cx_px, cy_px, _)) = best_cov {
                        s.u_state[i] = STATE_MOVE;
                        s.u_target_x[i] = cx_px << FP_SHIFT;
                        s.u_target_y[i] = cy_px << FP_SHIFT;
                    }
                }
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
            if !def.is_air && s.u_state[i] != STATE_GARRISONED && s.u_sub_depth[i] == 0 {
                // Units halted to aim/fire or standing idle MUST NOT spread out!
                let is_idle = s.u_state[i] == STATE_IDLE;
                let is_holding = is_idle || (s.u_vx[i].abs() + s.u_vy[i].abs()) < 28;
                let near_front = !is_holding
                    && ((tgt >= 0 && dist_to_tgt <= 360)
                        || cur_tile == TERRAIN_ROAD && s.aoc_at_world(s.u_x[i] >> FP_SHIFT, s.u_y[i] >> FP_SHIFT).abs() <= 180);
                let sep_r_q4: i32 = if is_holding { 12 * 16 } else if near_front { 24 * 16 } else { 18 * 16 };
                let cx = ((s.u_x[i] >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1)) as usize;
                let cy = ((s.u_y[i] >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1)) as usize;
                let mut o = self.cell_head[cy * GRID_W + cx];
                let mut push_x: i32 = 0;
                let mut push_y: i32 = 0;
                let mut pushed = 0;
                while o != -1 && pushed < 4 {
                    let oi = o as usize;
                    let o_def = &UNIT_DEFS[s.u_type[oi] as usize];
                    if oi != i && s.u_state[oi] != STATE_GARRISONED && !o_def.is_air {
                        let is_enemy_pair = s.u_team[oi] != team;
                        let eff_sep_q4 = if is_enemy_pair {
                            let either_veh = def.squad_size == 1 || o_def.squad_size == 1;
                            sep_r_q4.max(if either_veh { 28 * 16 } else { 18 * 16 })
                        } else {
                            sep_r_q4
                        };
                        let eff_sep_sq: i64 = (eff_sep_q4 as i64) * (eff_sep_q4 as i64);
                        let ddx = (s.u_x[i] - s.u_x[oi]) / 16; // symmetric Q4 (1/16 px)!
                        let ddy = (s.u_y[i] - s.u_y[oi]) / 16;
                        let d_sq = (ddx as i64) * (ddx as i64) + (ddy as i64) * (ddy as i64);
                        if d_sq < eff_sep_sq {
                            if d_sq == 0 {
                                push_x += if (i & 1) == 0 { 48 } else { -48 };
                                push_y += if (i & 2) == 0 { 48 } else { -48 };
                            } else {
                                let d = isqrt(d_sq).max(1);
                                let overlap = eff_sep_q4 - d;
                                let mag = ((overlap * 9) / 16).clamp(16, if is_enemy_pair { 112 } else if near_front { 96 } else { 72 });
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
                    let ntx = (nx >> (FP_SHIFT + 4)) as usize;
                    let nty = (ny >> (FP_SHIFT + 4)) as usize;
                    let mut final_x = s.u_x[i];
                    let mut final_y = s.u_y[i];
                    // Never jam a unit within 2px of a solid wall/barrier; slide smoothly along the open axis instead!
                    if Self::can_step_tile_safe(s, nav_mc, cur_tx, cur_ty, cur_tile, cur_elev, ntx, nty)
                        && !Self::too_close_to_building(s, nav_mc, nx, ny, 512)
                    {
                        final_x = nx;
                        final_y = ny;
                    } else {
                        let ix_only = cur_ty * MAP_W + ntx;
                        let iy_only = nty * MAP_W + cur_tx;
                        if px_clamped.abs() >= 18
                            && Self::can_step_tile(nav_mc, cur_tile, cur_elev, s.tile_type[ix_only], s.tile_elev[ix_only])
                            && !Self::too_close_to_building(s, nav_mc, nx, s.u_y[i], 512)
                        {
                            final_x = nx;
                        } else if py_clamped.abs() >= 18
                            && Self::can_step_tile(nav_mc, cur_tile, cur_elev, s.tile_type[iy_only], s.tile_elev[iy_only])
                            && !Self::too_close_to_building(s, nav_mc, s.u_x[i], ny, 512)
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

            // Combat & Firing (class-calibrated hull/turret turn rates & strict narrow field-of-fire gating!)
            let has_turret = Self::unit_has_independent_turret(def);
            let is_mech = Self::is_mech_walker(def);
            if can_fire {
                let (aim_tx, aim_ty) = if can_fire_pos {
                    (s.u_fire_pos_x[i], s.u_fire_pos_y[i])
                } else if can_fire_unit {
                    let tu = tgt as usize;
                    (s.u_x[tu], s.u_y[tu])
                } else {
                    let (bcx, bcy) = s.building_center_px(bldg_attack_target as usize);
                    (bcx << FP_SHIFT, bcy << FP_SHIFT)
                };
                let aim_ang = atan2_256(aim_ty - s.u_y[i], aim_tx - s.u_x[i]);

                // 1. Stationary hull / infantry body / aircraft nose / walker legs turn toward target at true hull turn speed!
                if s.u_vx[i] == 0 && s.u_vy[i] == 0 {
                    let diff = angle_diff_256(s.u_heading[i], aim_ang);
                    if diff != 0 {
                        let tr_hull = Self::hull_turn_rate_256(def);
                        s.u_heading[i] = if diff > tr_hull {
                            (s.u_heading[i] + tr_hull) & 255
                        } else if diff < -tr_hull {
                            (s.u_heading[i] - tr_hull) & 255
                        } else {
                            aim_ang
                        };
                    }
                }

                // 2. Powered turret / mech torso traverse (respecting realistic ±90° waist stop on walkers!)
                if has_turret {
                    let tr_tur = Self::turret_turn_rate_256(def);
                    if is_mech {
                        // Mech upper torso smoothly slews within ±90° (±64) of legs without ever twisting 180° backwards!
                        let cur_rel = angle_diff_256(s.u_heading[i], s.u_turret_heading[i]).clamp(-64, 64);
                        let tgt_rel = angle_diff_256(s.u_heading[i], aim_ang).clamp(-64, 64);
                        let r_diff = tgt_rel - cur_rel;
                        let next_rel = if r_diff > tr_tur {
                            cur_rel + tr_tur
                        } else if r_diff < -tr_tur {
                            cur_rel - tr_tur
                        } else {
                            tgt_rel
                        };
                        s.u_turret_heading[i] = (s.u_heading[i] + next_rel) & 255;
                    } else {
                        let t_diff = angle_diff_256(s.u_turret_heading[i], aim_ang);
                        if t_diff != 0 {
                            s.u_turret_heading[i] = if t_diff > tr_tur {
                                (s.u_turret_heading[i] + tr_tur) & 255
                            } else if t_diff < -tr_tur {
                                (s.u_turret_heading[i] - tr_tur) & 255
                            } else {
                                aim_ang
                            };
                        }
                    }
                } else {
                    s.u_turret_heading[i] = s.u_heading[i];
                }

                // 3. STRICT Field-of-Fire Gate: NO unit (infantry, tank, walker, artillery, or aircraft!)
                //    may release a shot unless the target lies inside its narrow weapon firing cone!
                //    (Only infantry garrisoned inside a multi-window building have 360° loophole fire.)
                let garrisoned = s.u_state[i] == STATE_GARRISONED || s.u_garrison_bldg[i] >= 0;
                let active_weapon_hdg = if has_turret { s.u_turret_heading[i] } else { s.u_heading[i] };
                let fof_half = Self::weapon_firing_arc_half_256(def);
                let weapon_in_arc = garrisoned
                    || angle_diff_256(active_weapon_hdg, aim_ang).abs() <= fof_half;

                if s.u_reload_timer[i] == 0 {
                    if s.u_aim_timer[i] == 0 {
                        let mut aim_t = ((def.aim_ticks as i32) * COHESION_RELOAD_PCT[coh]) / 100;
                        if ((def.traits & TRAIT_SHOCK) != 0 || def.special == SpecialKind::Shock) && dist_to_tgt <= 140 {
                            aim_t = (aim_t * 85) / 100;
                        }
                        s.u_aim_timer[i] = aim_t.max(2) as i16;
                    } else if weapon_in_arc {
                        s.u_aim_timer[i] -= 1;
                        if s.u_aim_timer[i] == 0 {
                            if can_fire_pos {
                                let smoke = s.u_fire_pos_active[i] == 2 || (def.traits & TRAIT_SMOKE_ARTY) != 0;
                                self.fire_indirect_artillery(s, i, aim_tx, aim_ty, def, coh, eff_vet, smoke);
                            } else if can_fire_unit && is_indirect_arty {
                                let smoke = (def.traits & TRAIT_SMOKE_ARTY) != 0;
                                self.fire_indirect_artillery(s, i, aim_tx, aim_ty, def, coh, eff_vet, smoke);
                            } else if can_fire_unit {
                                self.fire_weapon(s, i, tgt as usize, def, dist_to_tgt, coh, eff_vet);
                            } else if is_indirect_arty {
                                let smoke = (def.traits & TRAIT_SMOKE_ARTY) != 0;
                                self.fire_indirect_artillery(s, i, aim_tx, aim_ty, def, coh, eff_vet, smoke);
                            } else {
                                self.fire_weapon_at_building(s, i, bldg_attack_target as usize, def, coh, eff_vet);
                            }
                        }
                    }
                }
            } else {
                s.u_aim_timer[i] = 0;
                // When marching without an active target, smoothly recenter turrets & mech torsos forward along hull/legs!
                if has_turret && (s.u_vx[i] != 0 || s.u_vy[i] != 0) {
                    let tr_rec = (Self::turret_turn_rate_256(def) * 3 / 4).max(3);
                    if is_mech {
                        let cur_rel = angle_diff_256(s.u_heading[i], s.u_turret_heading[i]).clamp(-64, 64);
                        let next_rel = if cur_rel > tr_rec {
                            cur_rel - tr_rec
                        } else if cur_rel < -tr_rec {
                            cur_rel + tr_rec
                        } else {
                            0
                        };
                        s.u_turret_heading[i] = (s.u_heading[i] + next_rel) & 255;
                    } else {
                        let t_diff = angle_diff_256(s.u_turret_heading[i], s.u_heading[i]);
                        if t_diff != 0 {
                            s.u_turret_heading[i] = if t_diff > tr_rec {
                                (s.u_turret_heading[i] + tr_rec) & 255
                            } else if t_diff < -tr_rec {
                                (s.u_turret_heading[i] - tr_rec) & 255
                            } else {
                                s.u_heading[i]
                            };
                        }
                    }
                } else if !has_turret {
                    s.u_turret_heading[i] = s.u_heading[i];
                }
            }
        }
    }

    fn find_best_target(&self, s: &SimState, unit_id: usize, def: &UnitDef, my_team: u8, enemy_team: u8) -> i16 {
        if def.range_px <= 0
            || s.u_stealth_mode[unit_id] != 0
            || ((def.traits & TRAIT_RADAR_AA) != 0 && s.u_radar_off[unit_id] != 0)
            || s.u_sub_depth[unit_id] > 0
        {
            return -1;
        }
        let ux = s.u_x[unit_id];
        let uy = s.u_y[unit_id];
        let cx = (ux >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
        let cy = (uy >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);
        let stories = Self::unit_garrison_stories(s, unit_id);
        let my_tx = ((ux >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let my_ty = ((uy >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let cur_idx = my_ty * MAP_W + my_tx;
        let cur_tile = s.tile_type[cur_idx];
        let cur_elev = s.tile_elev[cur_idx];
        let obs_el = cur_elev.saturating_add(stories as u8);
        let obs_bldg = s.u_garrison_bldg[unit_id];
        let spot_mask = 1u8 << my_team;
        let is_indirect = (def.traits & TRAIT_INDIRECT_ARTY) != 0;
        let is_sead = def.target_domain == TARGET_SEAD;
        let min_r_sq: i64 = (def.min_range_px as i64) * (def.min_range_px as i64);

        // Hoist all 4 possible elevation-scaled squared weapon ranges ONCE before scanning!
        let mut eff_r_sq_by_el = [0i64; 4];
        let mut max_r_px = def.range_px;
        let mut max_r_sq: i64 = 0;
        if def.is_air || is_indirect {
            let r2 = (def.range_px as i64) * (def.range_px as i64);
            eff_r_sq_by_el = [r2; 4];
            max_r_sq = r2;
        } else {
            let mut base_rng = (def.range_px * BLDG_RANGE_PCT[stories]) / 100;
            if def.terrain_affinity == AFFINITY_OPEN && stories == 0 && is_open_tile(cur_tile) {
                base_rng = (base_rng * 115) / 100;
            }
            for (te, slot_r2) in eff_r_sq_by_el.iter_mut().enumerate() {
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
                if r > max_r_px { max_r_px = r; }
                let r2 = (r as i64) * (r as i64);
                *slot_r2 = r2;
                if r2 > max_r_sq { max_r_sq = r2; }
            }
        }

        let has_aa = def.target_domain == TARGET_AIR
            || def.dmg_family == DMG_AA_FLAK
            || def.alt_dmg_family == DMG_AA_FLAK;
        let has_at = matches!(def.dmg_family, DMG_KINETIC_AP | DMG_HEAT_AT)
            || matches!(def.alt_dmg_family, DMG_KINETIC_AP | DMG_HEAT_AT);
        let is_sniper = (def.traits & TRAIT_SNIPER) != 0 || def.id == UTYPE_SNIPER;
        let is_cb_arty = is_indirect && (def.traits & TRAIT_GSR) != 0;

        let mut best: i16 = -1;
        let mut best_score = i64::MIN;

        let mut eval_cand = |ei: usize| {
            if (s.u_spotted[ei] & spot_mask) == 0 { return; }
            if !Self::can_engage_target(s, unit_id, ei) { return; }
            let dx = ((s.u_x[ei] - ux) >> FP_SHIFT) as i64;
            let dy = ((s.u_y[ei] - uy) >> FP_SHIFT) as i64;
            let d_sq = dx * dx + dy * dy;
            if d_sq > max_r_sq || d_sq < min_r_sq { return; }
            let e_tx = ((s.u_x[ei] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
            let e_ty = ((s.u_y[ei] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
            let e_el = s.tile_elev[e_ty * MAP_W + e_tx];
            if d_sq > eff_r_sq_by_el[(e_el as usize).min(3)] { return; }

            let e_def = &UNIT_DEFS[s.u_type[ei] as usize];
            let e_air = e_def.is_air || s.u_state[ei] == STATE_JUMPING;
            let mut score = 5_000_000 - d_sq;
            if e_air && has_aa { score += 400_000; }
            if e_def.front_armor >= 5 && has_at { score += 200_000; }
            if (e_def.is_command || (e_def.traits & TRAIT_OVERSEER) != 0) && is_sniper { score += 350_000; }
            if is_cb_arty && s.u_cb_ping_ttl[ei] > 0 { score += 900_000; }
            if is_sead && (e_def.traits & TRAIT_RADAR_AA) != 0 { score += 600_000; }
            if score > best_score {
                let los_ok = is_indirect || is_sead || {
                    let tgt_el = e_el.saturating_add(Self::unit_garrison_stories(s, ei) as u8);
                    Self::has_line_of_sight_ext(
                        s,
                        ux, uy, obs_el, obs_bldg,
                        s.u_x[ei], s.u_y[ei], tgt_el, s.u_garrison_bldg[ei],
                        def.is_air, e_air,
                    )
                };
                if los_ok {
                    best_score = score;
                    best = ei as i16;
                }
            }
        };

        let span = (max_r_px >> 7) + 1;
        if span >= 7 {
            // Long-range indirect artillery / SEAD: scanning active units directly is O(active) << O(grid)!
            for &ei_raw in &self.active_units[..self.active_count] {
                let ei = ei_raw as usize;
                if s.u_active[ei] != 0 && s.u_team[ei] == enemy_team && s.u_state[ei] != STATE_EMBARKED {
                    eval_cand(ei);
                }
            }
        } else {
            let enemy_grid = &self.cell_head_t[(enemy_team as usize) & 1];
            for gy in (cy - span).max(0)..=(cy + span).min(GRID_H as i32 - 1) {
                let row_g = (gy as usize) * GRID_W;
                for gx in (cx - span).max(0)..=(cx + span).min(GRID_W as i32 - 1) {
                    let mut e = enemy_grid[row_g + (gx as usize)];
                    while e != -1 {
                        let ei = e as usize;
                        eval_cand(ei);
                        e = self.unit_next_t[ei];
                    }
                }
            }
        }
        best
    }

    /// Dual-weapon auto-selector (Law 1): chooses optimal primary vs alt weapon for target armor/cover/domain.
    #[inline]
    fn select_weapon(
        def: &UnitDef,
        tgt_def: &UnitDef,
        tgt_garrisoned: bool,
        tgt_air: bool,
        tgt_era: u8,
        dist_px: i32,
    ) -> (u8, i32, i16) {
        if tgt_air {
            if def.dmg_family == DMG_AA_FLAK {
                return (def.dmg_family, def.damage as i32, def.pen);
            }
            if def.alt_dmg_family == DMG_AA_FLAK {
                return (def.alt_dmg_family, def.alt_damage as i32, def.alt_pen);
            }
            return (def.dmg_family, def.damage as i32, def.pen);
        }

        if tgt_def.front_armor >= 3 {
            // Dual KE + GLATGM tanks (e.g. Moloch-80U): prefer KE vs ERA or inside 65% range, HEAT at long standoff!
            if def.dmg_family == DMG_KINETIC_AP && def.alt_dmg_family == DMG_HEAT_AT {
                if tgt_era > 0 || dist_px <= (def.range_px * 65) / 100 {
                    return (def.dmg_family, def.damage as i32, def.pen);
                }
                return (def.alt_dmg_family, def.alt_damage as i32, def.alt_pen);
            }
            // Infantry rifle -> LAW, IFV autocannon -> ATGM, Flayer toxin -> autocannon, etc.
            if def.alt_pen > def.pen
                && (def.pen < tgt_def.front_armor
                    || tgt_def.front_armor >= 5
                    || matches!(
                        def.dmg_family,
                        DMG_SMALL_ARMS | DMG_THERMOBARIC | DMG_NEURO_TOXIN | DMG_HE_BLAST | DMG_AA_FLAK
                    ))
            {
                return (def.alt_dmg_family, def.alt_damage as i32, def.alt_pen);
            }
            return (def.dmg_family, def.damage as i32, def.pen);
        }

        // Soft targets (`front_armor < 3` — infantry, unarmored trucks):
        if tgt_garrisoned
            && matches!(def.alt_dmg_family, DMG_THERMOBARIC | DMG_NEURO_TOXIN | DMG_HE_BLAST)
        {
            return (def.alt_dmg_family, def.alt_damage as i32, def.alt_pen);
        }
        if matches!(def.dmg_family, DMG_KINETIC_AP | DMG_HEAT_AT)
            && matches!(
                def.alt_dmg_family,
                DMG_HE_BLAST | DMG_AUTOCANNON | DMG_SMALL_ARMS | DMG_THERMOBARIC | DMG_NEURO_TOXIN
            )
        {
            return (def.alt_dmg_family, def.alt_damage as i32, def.alt_pen);
        }
        if def.dmg_family == DMG_AA_FLAK && def.alt_dmg_family != DMG_AA_FLAK {
            return (def.alt_dmg_family, def.alt_damage as i32, def.alt_pen);
        }
        (def.dmg_family, def.damage as i32, def.pen)
    }

    #[allow(clippy::too_many_arguments)]
    fn fire_weapon(&mut self, s: &mut SimState, src: usize, tgt: usize, def: &UnitDef, dist_px: i32, coh: usize, eff_vet: usize) {
        let tgt_def = &UNIT_DEFS[s.u_type[tgt] as usize];
        let tgt_air = tgt_def.is_air;
        let tgt_garrisoned = s.u_state[tgt] == STATE_GARRISONED;

        let (fam, mut base_dmg, pen) =
            Self::select_weapon(def, tgt_def, tgt_garrisoned, tgt_air, s.u_era[tgt], dist_px);
        let mut base_supp = def.suppress as i32;

        if def.squad_size > 1 {
            let max_hp = s.u_max_hp[src].max(1) as i32;
            let sz = def.squad_size as i32;
            let alive_men = (((s.u_hp[src] as i32) * sz + max_hp - 1) / max_hp).clamp(1, sz);
            base_dmg = ((base_dmg * alive_men) / sz).max(2);
        }

        // Law 6 (`TRAIT_SHOCK`): <=140px grants +15% dmg, -15% reload/aim, +20% supp!
        let shock_cqb = ((def.traits & TRAIT_SHOCK) != 0 || def.special == SpecialKind::Shock) && dist_px <= 140;
        if shock_cqb {
            base_dmg = (base_dmg * 115) / 100;
            base_supp = (base_supp * 120) / 100;
        }

        // Law 6 (`TRAIT_SNIPER`): +65% damage vs enemy Command Units (`is_command`) & Overseers (`TRAIT_OVERSEER`),
        // PLUS WARNO Stationary Sniper first-shot ambush bonus (+25% dmg & +12% acc when stationary & silent)!
        let stationary_sniper_ambush = (def.traits & TRAIT_SNIPER) != 0
            && s.u_vx[src] == 0
            && s.u_vy[src] == 0
            && s.u_noise_timer[src] == 0;
        if stationary_sniper_ambush {
            base_dmg = (base_dmg * 125) / 100;
        }
        if (def.traits & TRAIT_SNIPER) != 0
            && (tgt_def.is_command || (tgt_def.traits & TRAIT_OVERSEER) != 0)
        {
            base_dmg = (base_dmg * 165) / 100;
        }

        // Law 7 (`AFFINITY_URBAN`): +25% dmg & +30% supp inside buildings/urban/rubble!
        let src_tx = ((s.u_x[src] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
        let src_ty = ((s.u_y[src] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
        let src_tile = s.tile_type[src_ty * MAP_W + src_tx];
        let src_garrisoned = s.u_state[src] == STATE_GARRISONED;
        if def.terrain_affinity == AFFINITY_URBAN && is_urban_tile(src_tile, src_garrisoned) {
            base_dmg = (base_dmg * 125) / 100;
            base_supp = (base_supp * 130) / 100;
        }

        let mut extra_supp = 0i32;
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
        if stationary_sniper_ambush {
            acc += 12;
        }
        let ratio100 = (dist_px * 100) / eff_max_r;
        if ratio100 <= 20 { acc += 40; } else if ratio100 <= 45 { acc += 22; } else if ratio100 <= 70 { acc += 10; }
        // Law 6 (`TRAIT_STABILIZED`): 0% moving accuracy penalty vs -25% unstabilized!
        if (s.u_vx[src] != 0 || s.u_vy[src] != 0) && (def.traits & TRAIT_STABILIZED) == 0 && !def.is_air {
            acc -= 25;
        }
        // Law 6 (`TRAIT_EXPENDABLE`): -10% accuracy unless linked to friendly `TRAIT_OVERSEER`!
        if (def.traits & TRAIT_EXPENDABLE) != 0 && (s.u_order_flags[src] & FLAG_OVERSEER_BUFF) == 0 {
            acc -= 10;
        }
        // Law 7: Terrain Affinity accuracy bonuses & penalties!
        if !def.is_air {
            match def.terrain_affinity {
                AFFINITY_WOODS => {
                    if is_woods_tile(src_tile) {
                        acc = (acc * 120) / 100;
                    } else if !src_garrisoned && is_open_tile(src_tile) {
                        acc = (acc * 90) / 100;
                    }
                }
                AFFINITY_OPEN => {
                    if !src_garrisoned && is_open_tile(src_tile) {
                        acc = (acc * 115) / 100;
                    } else if is_woods_tile(src_tile) || is_rubble_tile(src_tile) {
                        acc = (acc * 80) / 100;
                    }
                }
                _ => {}
            }
        }
        if (s.u_order_flags[src] & FLAG_JAMMED) != 0 { acc -= 20; }
        let s_el = Self::unit_optical_elev(s, src);
        let t_el = Self::unit_optical_elev(s, tgt);
        if !def.is_air && s_el > t_el { acc += 10; }
        acc = ((acc * COHESION_ACC_PCT[coh]) / 100).clamp(10, 96);

        let hit = s.rand_int(100) < acc;
        let mut reload = ((def.reload_ticks as i32) * COHESION_RELOAD_PCT[coh] * VET_RELOAD_PCT[eff_vet]) / 10000;
        if shock_cqb { reload = (reload * 85) / 100; }
        if (s.u_order_flags[src] & FLAG_JAMMED) != 0 { reload = (reload * 125) / 100; }
        s.u_reload_timer[src] = reload.max(4) as i16;
        s.u_ammo[src] = (s.u_ammo[src] - 1).max(0);
        s.u_noise_timer[src] = def.noise_ticks;

        let proj_spd = if fam == DMG_KINETIC_AP || fam == DMG_SMALL_ARMS || fam == DMG_SEAD_ARM { 18 } else { 12 };
        let dmg_out = if hit { base_dmg as i16 } else { 0 };
        let supp_out = if hit {
            (base_supp + extra_supp).min(1000) as i16
        } else {
            ((base_supp * 35) / 100) as i16
        };
        let mut p_flags = 0u8;
        let splash = if hit && def.splash_px > 0 && matches!(fam, DMG_HE_BLAST | DMG_THERMOBARIC | DMG_NEURO_TOXIN | DMG_EMP_PHASE) {
            p_flags |= PFLAG_SPLASH;
            def.splash_px
        } else {
            0
        };
        if fam == DMG_SEAD_ARM || def.target_domain == TARGET_SEAD {
            p_flags |= PFLAG_SEAD;
        }
        self.spawn_projectile_ext(
            s, src, tgt as i16, -1, s.u_x[tgt], s.u_y[tgt],
            fam, dmg_out, supp_out, pen, proj_spd, p_flags, splash, 56,
        );
        let shot_seq = (s.tick as u32).wrapping_add(src as u32).wrapping_add(s.u_ammo[src] as u32);
        let (mx, my, _) = Self::unit_muzzle_world(s, src, shot_seq, fam);
        self.push_event_unit(VEV_MUZZLE, s.u_team[src], mx >> FP_SHIFT, my >> FP_SHIFT, s.u_x[tgt] >> FP_SHIFT, s.u_y[tgt] >> FP_SHIFT, fam as i16, src as i16, "");
    }

    /// Law 5: Indirect Artillery / Mortar / MLRS / Smoke Barrage with Recon Corrected Shot & Counter-Battery Ping!
    #[allow(clippy::too_many_arguments)]
    fn fire_indirect_artillery(
        &mut self,
        s: &mut SimState,
        src: usize,
        aim_x_fp: i32,
        aim_y_fp: i32,
        def: &UnitDef,
        coh: usize,
        eff_vet: usize,
        is_smoke: bool,
    ) {
        let team = s.u_team[src];
        let corrected = self.has_recon_corrected_los(s, team, aim_x_fp, aim_y_fp);
        let mut scat = def.scatter_px as i32;
        if corrected {
            scat = (scat * 55) / 100; // -45% tighter scatter on Recon Corrected Shot!
        }
        if (s.u_order_flags[src] & FLAG_JAMMED) != 0 {
            scat = (scat * 135) / 100; // EW Jammer degrades enemy artillery accuracy!
        }
        scat = (scat * (100 - (eff_vet as i32) * 8)) / 100;

        let (land_x_fp, land_y_fp) = if scat > 0 {
            let ang = s.rand_int(256) as i16;
            let r_px = (s.rand_int(scat + 1) + s.rand_int(scat + 1)) / 2;
            let ox_fp = (cos_256(ang) as i32) * r_px;
            let oy_fp = (sin_256(ang) as i32) * r_px;
            (
                (aim_x_fp + ox_fp).clamp(TILE_FP, WORLD_W_FP - TILE_FP),
                (aim_y_fp + oy_fp).clamp(TILE_FP, WORLD_H_FP - TILE_FP),
            )
        } else {
            (aim_x_fp, aim_y_fp)
        };

        let mut reload = ((def.reload_ticks as i32) * COHESION_RELOAD_PCT[coh] * VET_RELOAD_PCT[eff_vet]) / 10000;
        if (s.u_order_flags[src] & FLAG_JAMMED) != 0 { reload = (reload * 125) / 100; }
        s.u_reload_timer[src] = reload.max(6) as i16;
        s.u_ammo[src] = (s.u_ammo[src] - 1).max(0);
        s.u_noise_timer[src] = def.noise_ticks;

        // Law 5: Counter-Battery Radar Ping (`u_cb_ping_ttl = 90` + `VEV_CB_PING`)!
        if (def.traits & TRAIT_INDIRECT_ARTY) != 0 {
            s.u_cb_ping_ttl[src] = 90;
            self.push_event(VEV_CB_PING, team, s.u_x[src] >> FP_SHIFT, s.u_y[src] >> FP_SHIFT, 0, 0, 90, "");
        }

        let mut p_flags = PFLAG_INDIRECT | PFLAG_SPLASH;
        if is_smoke { p_flags |= PFLAG_SMOKE; }
        if corrected { p_flags |= PFLAG_CORRECTED; }

        let splash = def.splash_px.max(32);
        let dmg = if is_smoke { 0 } else { def.damage };
        let supp = if is_smoke { 25 } else { def.suppress };

        self.spawn_projectile_ext(
            s, src, -1, -1, land_x_fp, land_y_fp,
            def.dmg_family, dmg, supp, def.pen, 16, p_flags, splash, 150,
        );
        let shot_seq = (s.tick as u32).wrapping_add(src as u32).wrapping_add(s.u_ammo[src] as u32);
        let (mx, my, _) = Self::unit_muzzle_world(s, src, shot_seq, def.dmg_family);
        self.push_event_unit(
            VEV_MUZZLE, team,
            mx >> FP_SHIFT, my >> FP_SHIFT,
            land_x_fp >> FP_SHIFT, land_y_fp >> FP_SHIFT,
            def.dmg_family as i16, src as i16, "",
        );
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
        let shot_seq = (s.tick as u32).wrapping_add(src as u32).wrapping_add(s.u_ammo[src] as u32);
        let (mx, my, _) = Self::unit_muzzle_world(s, src, shot_seq, fam);
        self.push_event_unit(VEV_MUZZLE, s.u_team[src], mx >> FP_SHIFT, my >> FP_SHIFT, bcx, bcy, fam as i16, src as i16, "");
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
            let p_flags = s.p_flags[i];
            let tgt_u = s.p_target_unit[i];
            let tgt_b = s.p_target_bldg[i];

            if (p_flags & PFLAG_INDIRECT) != 0 {
                // Law 5: Indirect arcing artillery / mortar / smoke shell lands at `(p_target_x, p_target_y)`!
                let dx = (s.p_target_x[i] - s.p_x[i]) >> FP_SHIFT;
                let dy = (s.p_target_y[i] - s.p_y[i]) >> FP_SHIFT;
                if s.p_ttl[i] <= 0 || dx * dx + dy * dy <= 16 * 16 {
                    let ix_fp = s.p_target_x[i];
                    let iy_fp = s.p_target_y[i];
                    if (p_flags & PFLAG_SMOKE) != 0 {
                        let rad = s.p_splash[i].clamp(46, 72);
                        let team = s.p_team[i];
                        self.spawn_smoke(s, ix_fp, iy_fp, rad, 340);
                        self.push_event(VEV_SMOKE_POP, team, ix_fp >> FP_SHIFT, iy_fp >> FP_SHIFT, rad as i32, 0, 0, "");
                        // Shroud Wide-Curtain Projector (ID 25) drops flanking puffs for a wide smoke wall!
                        if s.p_source_type[i] == 25 {
                            let off = 42 << FP_SHIFT;
                            let lx = (ix_fp - off).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                            let rx = (ix_fp + off).clamp(TILE_FP, WORLD_W_FP - TILE_FP);
                            self.spawn_smoke(s, lx, iy_fp, (rad - 8).max(40), 340);
                            self.spawn_smoke(s, rx, iy_fp, (rad - 8).max(40), 340);
                        }
                    } else {
                        self.resolve_aoe_impact(s, i, ix_fp, iy_fp);
                    }
                    hit_now = true;
                }
            } else if tgt_u >= 0 {
                let tu = tgt_u as usize;
                if s.u_active[tu] != 0 && s.u_state[tu] != STATE_EMBARKED {
                    // Law 3: SEAD missile loses homing lock if target Radar AA toggles radar OFF mid-flight!
                    if (p_flags & PFLAG_SEAD) != 0 && s.u_radar_off[tu] != 0 {
                        self.push_event(VEV_FLOAT_TEXT, s.p_team[i], s.p_x[i] >> FP_SHIFT, (s.p_y[i] >> FP_SHIFT) - 10, 0, 0, 0, "SEAD LOST LOCK");
                        hit_now = true;
                    } else {
                        let dx = (s.u_x[tu] - s.p_x[i]) >> FP_SHIFT;
                        let dy = (s.u_y[tu] - s.p_y[i]) >> FP_SHIFT;
                        if dx * dx + dy * dy <= 14 * 14 {
                            self.resolve_projectile_impact(s, i, tu);
                            hit_now = true;
                        }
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
            DMG_HE_BLAST    => ((raw_dmg * 150) / 100).max(28) as i16,
            DMG_KINETIC_AP  => ((raw_dmg * 135) / 100).max(24) as i16,
            DMG_HEAT_AT     => ((raw_dmg * 130) / 100).max(22) as i16,
            DMG_THERMOBARIC => ((raw_dmg * 115) / 100).max(16) as i16,
            DMG_AUTOCANNON  => ((raw_dmg * 95) / 100).max(14) as i16,
            DMG_EMP_PHASE   => ((raw_dmg * 60) / 100).max(8) as i16,
            DMG_NEURO_TOXIN => ((raw_dmg * 20) / 100).max(2) as i16,
            _               => ((raw_dmg * 25) / 100).max(3) as i16,
        };

        self.push_event(VEV_BLDG_HIT, attacker_team, ix, iy, 0, 0, struct_dmg, "");

        // Direct structural bombardment also concusses / flushes any enemy garrison taking shelter inside!
        if splash_garrison && s.b_occ_cnt[b] > 0 && s.b_team[b] != attacker_team as i8 {
            let (splash_pct, gar_stress) = match fam {
                DMG_THERMOBARIC => (70, 140),
                DMG_NEURO_TOXIN => (80, 170),
                _ => (30, 55),
            };
            let splash_dmg = ((raw_dmg * splash_pct) / 100).max(3) as i16;
            for u in 0..MAX_UNITS {
                if s.u_active[u] != 0 && s.u_state[u] == STATE_GARRISONED && s.u_garrison_bldg[u] == b as i16 {
                    let final_s = Self::scale_supp_taken(s, u, gar_stress);
                    s.u_stress[u] = (s.u_stress[u] + final_s).min(1000);
                    self.damage_unit(s, u, splash_dmg, src_unit);
                }
            }
        }
        if fam == DMG_THERMOBARIC {
            self.spawn_fire(s, ix << FP_SHIFT, iy << FP_SHIFT, 28, 220);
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
            if matches!(fam, DMG_HE_BLAST | DMG_HEAT_AT)
                && s.b_hp[b] < (s.b_max_hp[b] * 3) / 4
                && s.rand_int(100) < 8
            {
                self.spawn_fire(s, ix << FP_SHIFT, iy << FP_SHIFT, 20, 120);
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

    /// Compute final incoming suppression on `tgt` honoring Veterancy, Leader aura,
    /// `TRAIT_RESOLUTE` (-25%), `TRAIT_SPECIAL_FORCES` (-20%), and unlinked `TRAIT_EXPENDABLE` (+50%).
    #[inline]
    fn scale_supp_taken(s: &SimState, tgt: usize, raw_supp: i32) -> i16 {
        let tgt_def = &UNIT_DEFS[s.u_type[tgt] as usize];
        let eff_vet = ((s.u_vet[tgt] as usize) + if (s.u_order_flags[tgt] & FLAG_LEADER_AURA) != 0 { 1 } else { 0 }).min(3);
        let mut supp = (raw_supp * VET_SUPP_TAKEN_PCT[eff_vet]) / 100;
        if (tgt_def.traits & TRAIT_RESOLUTE) != 0 {
            supp = (supp * 75) / 100;
        }
        if (tgt_def.traits & TRAIT_SPECIAL_FORCES) != 0 {
            supp = (supp * 80) / 100;
        }
        if (tgt_def.traits & TRAIT_EXPENDABLE) != 0 && (s.u_order_flags[tgt] & FLAG_OVERSEER_BUFF) == 0 {
            supp = (supp * 150) / 100;
        }
        supp.clamp(0, 1000) as i16
    }

    /// Law 5: Resolve indirect AoE artillery / mortar / MLRS / thermobaric / toxin ground impact!
    fn resolve_aoe_impact(&mut self, s: &mut SimState, p_idx: usize, ix_fp: i32, iy_fp: i32) {
        let fam = s.p_dmg_family[p_idx];
        let src_type = s.p_source_type[p_idx] as usize;
        let src_def = &UNIT_DEFS[src_type.min(NUM_UNIT_TYPES - 1)];
        let base_dmg = s.p_damage[p_idx] as i32;
        let base_supp = s.p_suppress[p_idx] as i32;
        let base_pen = s.p_pen[p_idx] as i32;
        let splash = (s.p_splash[p_idx] as i32).max(24);
        let splash_sq = splash * splash;
        let team = s.p_team[p_idx];
        let src_u = s.p_source_unit[p_idx];
        let ix = ix_fp >> FP_SHIFT;
        let iy = iy_fp >> FP_SHIFT;

        self.push_event(VEV_EXPLOSION, team, ix, iy, splash.clamp(18, 64), src_type as i32, 0, "");

        // Law 4: Thermobaric ignites persistent fire on flammable terrain/structures, and brief fuel-flare on wet stone!
        let tidx = ((iy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize) * MAP_W
            + ((ix / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize);
        let flam = TERRAIN_PROPS[s.tile_type[tidx] as usize].flammability_pct;
        if fam == DMG_THERMOBARIC || (src_def.traits & TRAIT_THERMOBARIC) != 0 {
            if flam >= 20 || s.building_at_world(ix, iy) >= 0 {
                self.spawn_fire(s, ix_fp, iy_fp, splash.clamp(22, 38) as i16, 200);
            } else {
                self.spawn_fire(s, ix_fp, iy_fp, 14, 52);
            }
        } else if flam >= 20 && fam == DMG_HE_BLAST && s.rand_int(100) < (flam / 5) {
            self.spawn_fire(s, ix_fp, iy_fp, 20, 130);
        }

        // Damage & suppress all ground units inside splash radius with smooth linear falloff!
        let cx = (ix_fp >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
        let cy = (iy_fp >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);
        let mut hit_list = [0u16; 64];
        let mut hit_dist = [0i32; 64];
        let mut hit_cnt = 0usize;

        for gy in (cy - 1).max(0)..=(cy + 1).min(GRID_H as i32 - 1) {
            let row = (gy as usize) * GRID_W;
            for gx in (cx - 1).max(0)..=(cx + 1).min(GRID_W as i32 - 1) {
                let mut u = self.cell_head[row + (gx as usize)];
                while u != -1 {
                    let ui = u as usize;
                    if s.u_active[ui] != 0 && s.u_state[ui] != STATE_EMBARKED && !UNIT_DEFS[s.u_type[ui] as usize].is_air {
                        let dx = (s.u_x[ui] >> FP_SHIFT) - ix;
                        let dy = (s.u_y[ui] >> FP_SHIFT) - iy;
                        let d2 = dx * dx + dy * dy;
                        if d2 <= splash_sq && hit_cnt < 64 {
                            hit_list[hit_cnt] = ui as u16;
                            hit_dist[hit_cnt] = isqrt(d2 as i64);
                            hit_cnt += 1;
                        }
                    }
                    u = self.unit_next[ui];
                }
            }
        }

        for k in 0..hit_cnt {
            let tgt = hit_list[k] as usize;
            if s.u_active[tgt] == 0 { continue; }
            let falloff_pct = (100 - (hit_dist[k] * 65) / splash.max(1)).clamp(35, 100);
            let mut dmg = (base_dmg * falloff_pct) / 100;
            let mut supp = (base_supp * falloff_pct) / 100;
            let tgt_def = &UNIT_DEFS[s.u_type[tgt] as usize];
            let garrison_b = s.u_garrison_bldg[tgt];
            let t_idx = ((s.u_y[tgt] >> (FP_SHIFT + 4)) as usize).min(MAP_H - 1) * MAP_W
                + ((s.u_x[tgt] >> (FP_SHIFT + 4)) as usize).min(MAP_W - 1);
            let tile = s.tile_type[t_idx];

            // Law 1 & Law 4 armor vs AoE shell: top/side blast resistance!
            if tgt_def.front_armor > 0 {
                let eff_armor = tgt_def.front_armor as i32;
                if matches!(fam, DMG_THERMOBARIC | DMG_NEURO_TOXIN) {
                    if eff_armor >= 10 {
                        dmg = 0;
                        supp = (supp * 25) / 100;
                    } else if eff_armor >= 5 {
                        dmg = (dmg * 15) / 100;
                        supp = (supp * 55) / 100;
                    } else {
                        dmg = (dmg * 70) / 100;
                    }
                } else if fam == DMG_HE_BLAST {
                    if base_pen < eff_armor {
                        dmg = if eff_armor >= 14 && base_pen <= 3 { 0 } else { ((dmg * 28) / 100).max(1) };
                    }
                } else if fam == DMG_EMP_PHASE {
                    s.u_energy[tgt] = (s.u_energy[tgt] - 200).max(0);
                    if eff_armor >= 10 { dmg = (dmg * 15) / 100; }
                }
            }

            // Cover mitigation (bypassed completely by Thermobaric & Neuro-Toxin!)
            if dmg > 0
                && tgt_def.move_class == MOVE_INFANTRY
                && s.u_state[tgt] != STATE_JUMPING
                && !matches!(fam, DMG_THERMOBARIC | DMG_NEURO_TOXIN)
            {
                let cov_pct = if garrison_b >= 0 { 40 } else { TERRAIN_PROPS[tile as usize].inf_dmg_pct };
                dmg = ((dmg * cov_pct) / 100).max(1);
            }
            if garrison_b >= 0 && matches!(fam, DMG_THERMOBARIC | DMG_NEURO_TOXIN) {
                supp = (supp * 160) / 100; // Law 4: +60% suppression vs garrisoned squads!
            }

            let final_supp = Self::scale_supp_taken(s, tgt, supp);
            s.u_stress[tgt] = (s.u_stress[tgt] + final_supp).min(1000);
            if dmg > 0 && s.u_active[tgt] != 0 {
                let utx = s.u_x[tgt] >> FP_SHIFT;
                let uty = s.u_y[tgt] >> FP_SHIFT;
                self.push_event(VEV_HIT, team, utx, uty, 0, 0, dmg as i16, "");
                self.damage_unit(s, tgt, dmg as i16, src_u);
            }
        }

        // Collateral structural damage to standing building at ground impact point!
        let b_hit = s.building_at_world(ix, iy);
        if b_hit >= 0 && matches!(fam, DMG_HE_BLAST | DMG_THERMOBARIC | DMG_NEURO_TOXIN) {
            self.damage_building(s, b_hit as usize, base_dmg.max(12), fam, team, src_u, ix, iy, false);
        }
    }

    fn resolve_projectile_impact(&mut self, s: &mut SimState, p_idx: usize, tgt: usize) {
        let tgt_def = &UNIT_DEFS[s.u_type[tgt] as usize];
        let src_type = s.p_source_type[p_idx] as usize;
        let src_def = &UNIT_DEFS[src_type.min(NUM_UNIT_TYPES - 1)];
        let fam = s.p_dmg_family[p_idx];
        let mut dmg = s.p_damage[p_idx] as i32;
        let mut supp = s.p_suppress[p_idx] as i32;
        let mut eff_pen = s.p_pen[p_idx] as i32;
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
            let (eff_armor, arc_lbl) = if diff > 92 { (tgt_def.rear_armor as i32, "REAR PEN!") }
                else if diff > 42 { (tgt_def.side_armor as i32, "SIDE PEN!") }
                else { (tgt_def.front_armor as i32, "") };

            // Law 1: Kinetic (`DMG_KINETIC_AP`) gains +1 AP per 45 px closer than max range & IGNORES `u_era`!
            if fam == DMG_KINETIC_AP {
                let sx = (s.p_start_x[p_idx] - s.u_x[tgt]) >> FP_SHIFT;
                let sy = (s.p_start_y[p_idx] - s.u_y[tgt]) >> FP_SHIFT;
                let d_px = isqrt((sx as i64) * (sx as i64) + (sy as i64) * (sy as i64));
                let src_max = src_def.range_px;
                if d_px < src_max { eff_pen += (src_max - d_px) / 45; }
            }

            // Law 1: `DMG_HEAT_AT` loses 1 ERA charge & suffers 50% pen/damage reduction on `u_era > 0`!
            let mut era_reduced = false;
            if fam == DMG_HEAT_AT && s.u_era[tgt] > 0 {
                s.u_era[tgt] -= 1;
                eff_pen = (eff_pen * 50) / 100;
                era_reduced = true;
                self.push_event(VEV_FLOAT_TEXT, team, tx, ty - 10, 0, 0, 0, "ERA BLOCK!");
            }

            if fam == DMG_SMALL_ARMS {
                // Law 1: Hard Armor Threshold — Small Arms deal 0 HP (bounce + minor supp) vs armor >= 5!
                if eff_armor >= 5 || (eff_armor >= 3 && eff_pen < eff_armor) {
                    dmg = 0;
                    supp = (supp * 30) / 100;
                    self.push_event(VEV_BOUNCE, team, tx, ty, 0, 0, 0, "");
                    self.push_event(VEV_FLOAT_TEXT, team, tx, ty - 10, 0, 0, 0, "BOUNCE");
                } else if eff_armor >= 3 {
                    dmg = ((dmg * 35) / 100).max(1);
                } else {
                    dmg = ((dmg * 50) / 100).max(1);
                }
            } else if fam == DMG_KINETIC_AP || fam == DMG_HEAT_AT {
                if eff_pen < eff_armor {
                    dmg = 0;
                    supp = (supp * 40) / 100;
                    if !era_reduced {
                        self.push_event(VEV_BOUNCE, team, tx, ty, 0, 0, 0, "");
                        self.push_event(VEV_FLOAT_TEXT, team, tx, ty - 10, 0, 0, 0, "BOUNCE");
                    }
                } else {
                    // Authentic WARNO AP scaling: `((eff_pen - eff_armor) / 2 + 1) * 24`
                    // with over-pen dampening on HEAT vs soft armor (`eff_armor <= 3`)!
                    let ap_diff = eff_pen - eff_armor;
                    let scaled_diff = if fam == DMG_HEAT_AT && eff_armor <= 3 {
                        ap_diff.min(6) + (ap_diff - 6).max(0) / 3
                    } else {
                        ap_diff
                    };
                    let nominal = if fam == src_def.dmg_family {
                        (src_def.damage as i32).max(1)
                    } else {
                        (src_def.alt_damage as i32).max(1)
                    };
                    let mult_pct = ((dmg * 100) / nominal).clamp(35, 220);
                    let mut ap_dmg = (((scaled_diff / 2) + 1) * 24 * mult_pct) / 100;
                    if era_reduced {
                        ap_dmg = (ap_dmg / 2).max(4);
                    }
                    dmg = ap_dmg.max(4);
                    if !arc_lbl.is_empty() {
                        if team == 0 { s.obj_flags |= OBJ_PHASE_FLANK; }
                        self.push_event(VEV_FLOAT_TEXT, team, tx, ty - 10, 0, 0, 0, arc_lbl);
                    }
                }
            } else if fam == DMG_AUTOCANNON {
                if eff_pen < eff_armor {
                    dmg = 0;
                    supp = (supp * 40) / 100;
                    self.push_event(VEV_BOUNCE, team, tx, ty, 0, 0, 0, "");
                    self.push_event(VEV_FLOAT_TEXT, team, tx, ty - 10, 0, 0, 0, "BOUNCE");
                } else {
                    let over = (eff_pen - eff_armor).min(6);
                    dmg = (dmg * (100 + over * 12)) / 100;
                    if !arc_lbl.is_empty() {
                        if team == 0 { s.obj_flags |= OBJ_PHASE_FLANK; }
                        self.push_event(VEV_FLOAT_TEXT, team, tx, ty - 10, 0, 0, 0, arc_lbl);
                    }
                }
            } else if matches!(fam, DMG_THERMOBARIC | DMG_NEURO_TOXIN) {
                // Law 4: Near-zero (<=5% / bounce) HP damage vs sealed armor (`eff_armor >= 10`)!
                if eff_armor >= 10 {
                    dmg = 0;
                    supp = (supp * 25) / 100;
                    self.push_event(VEV_BOUNCE, team, tx, ty, 0, 0, 0, "");
                    self.push_event(VEV_FLOAT_TEXT, team, tx, ty - 10, 0, 0, 0, "SEALED ARMOR");
                } else if eff_armor >= 5 {
                    dmg = (dmg * 15) / 100;
                    supp = (supp * 55) / 100;
                } else {
                    dmg = (dmg * 70) / 100;
                }
            } else if fam == DMG_HE_BLAST {
                if eff_pen < eff_armor {
                    dmg = if eff_armor >= 14 && eff_pen <= 3 { 0 } else { ((dmg * 25) / 100).max(1) };
                }
            } else if fam == DMG_AA_FLAK {
                if tgt_def.is_air {
                    dmg = (dmg * (100 - eff_armor * 5).max(70)) / 100;
                } else if eff_pen < eff_armor {
                    dmg = 0;
                    supp = (supp * 40) / 100;
                    self.push_event(VEV_BOUNCE, team, tx, ty, 0, 0, 0, "");
                }
            } else if fam == DMG_EMP_PHASE {
                s.u_energy[tgt] = (s.u_energy[tgt] - 250).max(0);
                supp += 120;
                if eff_armor >= 10 && eff_pen < eff_armor {
                    dmg = (dmg * 20) / 100;
                }
            }
            // Note: `DMG_SEAD_ARM` penetrates light radar hulls (armor 3-4 vs pen 14-15) for full missile damage!
        }

        // Cover reduction (garrisoned troops enjoy 45% dmg taken = 55% fortified cover;
        // Law 4: `DMG_THERMOBARIC` & `DMG_NEURO_TOXIN` bypass cover completely + deal +60% garrison supp!)
        let garrison_b = s.u_garrison_bldg[tgt];
        if dmg > 0
            && tgt_def.move_class == MOVE_INFANTRY
            && s.u_state[tgt] != STATE_JUMPING
            && !matches!(fam, DMG_THERMOBARIC | DMG_NEURO_TOXIN)
        {
            let cov_pct = if garrison_b >= 0 { 45 } else { TERRAIN_PROPS[tile as usize].inf_dmg_pct };
            dmg = ((dmg * cov_pct) / 100).max(1);
        }
        if garrison_b >= 0 && matches!(fam, DMG_THERMOBARIC | DMG_NEURO_TOXIN) {
            supp = (supp * 160) / 100;
        }

        let final_supp = Self::scale_supp_taken(s, tgt, supp);
        s.u_stress[tgt] = (s.u_stress[tgt] + final_supp).min(1000);

        // Collateral structural damage to the building when firing heavy ordnance at garrisoned troops!
        if garrison_b >= 0 && matches!(fam, DMG_HE_BLAST | DMG_AUTOCANNON | DMG_KINETIC_AP | DMG_HEAT_AT | DMG_THERMOBARIC | DMG_NEURO_TOXIN) {
            self.damage_building(s, garrison_b as usize, dmg.max(14), fam, team, src_u, tx, ty, false);
        }

        // Law 4: Thermobaric ignites persistent fire zones in woods/cover/buildings; brief compact flare on wet concrete!
        let flam = TERRAIN_PROPS[tile as usize].flammability_pct;
        if fam == DMG_THERMOBARIC || (s.p_damage[p_idx] > 0 && (src_def.traits & TRAIT_THERMOBARIC) != 0 && fam == DMG_HE_BLAST) {
            if garrison_b >= 0 || flam >= 20 {
                self.spawn_fire(s, s.u_x[tgt], s.u_y[tgt], s.p_splash[p_idx].clamp(20, 34), 200);
            } else if src_def.faction != FACTION_AEGIS {
                // Fuel-based flamethrowers leave a brief, compact burning fuel patch on wet asphalt/concrete
                self.spawn_fire(s, s.u_x[tgt], s.u_y[tgt], 15, 58);
            }
        } else if flam >= 20 && (fam == DMG_HE_BLAST || fam == DMG_HEAT_AT) && s.rand_int(100) < (flam / 8) {
            self.spawn_fire(s, s.u_x[tgt], s.u_y[tgt], 20, 125);
        }

        let impact_x_fp = s.u_x[tgt];
        let impact_y_fp = s.u_y[tgt];
        if dmg > 0 && s.u_active[tgt] != 0 {
            self.push_event(VEV_HIT, team, tx, ty, 0, 0, dmg as i16, "");
            self.damage_unit(s, tgt, dmg as i16, src_u);
        }

        // Secondary direct-fire splash for blast/thermobaric/neuro-toxin weapons (`PFLAG_SPLASH`)!
        if (s.p_flags[p_idx] & PFLAG_SPLASH) != 0 && s.p_splash[p_idx] > 0 && s.p_damage[p_idx] > 0 {
            let rad = s.p_splash[p_idx] as i32;
            let rad_sq = rad * rad;
            let cx = (impact_x_fp >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
            let cy = (impact_y_fp >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);
            let enemy_grid_idx = ((team ^ 1) as usize) & 1;
            let mut sp_units = [0u16; 16];
            let mut sp_cnt = 0usize;
            for gy in (cy - 1).max(0)..=(cy + 1).min(GRID_H as i32 - 1) {
                let row = (gy as usize) * GRID_W;
                for gx in (cx - 1).max(0)..=(cx + 1).min(GRID_W as i32 - 1) {
                    let mut u = self.cell_head_t[enemy_grid_idx][row + (gx as usize)];
                    while u != -1 {
                        let ui = u as usize;
                        if ui != tgt && s.u_active[ui] != 0 && s.u_state[ui] != STATE_EMBARKED && !UNIT_DEFS[s.u_type[ui] as usize].is_air {
                            let dx = (s.u_x[ui] - impact_x_fp) >> FP_SHIFT;
                            let dy = (s.u_y[ui] - impact_y_fp) >> FP_SHIFT;
                            if dx * dx + dy * dy <= rad_sq && sp_cnt < 16 {
                                sp_units[sp_cnt] = ui as u16;
                                sp_cnt += 1;
                            }
                        }
                        u = self.unit_next_t[ui];
                    }
                }
            }
            for &ui_raw in &sp_units[..sp_cnt] {
                let ui = ui_raw as usize;
                if s.u_active[ui] == 0 { continue; }
                let udef = &UNIT_DEFS[s.u_type[ui] as usize];
                let mut sd = ((s.p_damage[p_idx] as i32) * 55) / 100;
                let mut ss = ((s.p_suppress[p_idx] as i32) * 55) / 100;
                if udef.front_armor >= 10 && matches!(fam, DMG_THERMOBARIC | DMG_NEURO_TOXIN) {
                    sd = 0;
                    ss = (ss * 25) / 100;
                } else if udef.front_armor >= 5 {
                    sd = (sd * 25) / 100;
                }
                if s.u_garrison_bldg[ui] >= 0 && matches!(fam, DMG_THERMOBARIC | DMG_NEURO_TOXIN) {
                    ss = (ss * 160) / 100;
                }
                let fs = Self::scale_supp_taken(s, ui, ss);
                s.u_stress[ui] = (s.u_stress[ui] + fs).min(1000);
                if sd > 0 {
                    self.damage_unit(s, ui, sd as i16, src_u);
                }
            }
        }
    }

    fn damage_unit(&mut self, s: &mut SimState, tgt: usize, dmg: i16, src_id: i16) {
        if s.u_active[tgt] == 0 { return; }
        // Law 6 (`TRAIT_SUBTERRANEAN`): Burrowed Mole Drill-APC takes -80% damage!
        let eff_dmg = if s.u_sub_depth[tgt] > 0 && dmg > 0 {
            (((dmg as i32) * 20) / 100).max(1) as i16
        } else {
            dmg
        };
        s.u_hp[tgt] -= eff_dmg;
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
            if !dead_def.is_air && dead_def.move_class != MOVE_INFANTRY {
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
        if st == STATE_ROUTED || st == STATE_EMBARKED || s.u_stealth_mode[i] != 0 {
            return (0, false);
        }
        let ut = s.u_type[i];
        let def = &UNIT_DEFS[(ut as usize).min(NUM_UNIT_TYPES - 1)];
        // WARNO Recon Doctrine: Recon units (`TAB_REC`) NEVER push frontline AoC / zone influence
        // so scouts can infiltrate buildings & treelines completely unseen!
        if def.tab == TAB_REC {
            return (0, false);
        }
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
            UTYPE_SUPPLY => 0,
            _ => {
                if def.is_supply {
                    0
                } else if def.is_command {
                    if def.front_armor >= 10 { 48 } else { 32 }
                } else if def.tab == TAB_ARM {
                    if def.front_armor >= 14 { 55 } else if def.front_armor >= 10 { 42 } else { 34 }
                } else if def.tab == TAB_INF {
                    if def.transport_cap > 0 {
                        if def.front_armor >= 5 { 34 } else { 22 }
                    } else if def.cost >= 70 {
                        28
                    } else {
                        24
                    }
                } else if def.tab == TAB_REC {
                    if def.is_air { 12 } else { 18 }
                } else if def.tab == TAB_AA {
                    22
                } else if def.tab == TAB_ART {
                    18
                } else {
                    20
                }
            }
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
        const RECIP_37: u64 = (1u64 << 32).div_ceil(37);
        const RECIP_50: u64 = (1u64 << 32).div_ceil(50);
        const RECIP_65: u64 = (1u64 << 32).div_ceil(65);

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
            let udef = &UNIT_DEFS[(ut as usize).min(NUM_UNIT_TYPES - 1)];
            let (r_cells, recip): (i32, u64) = if udef.is_command {
                (8, RECIP_65)
            } else if udef.front_armor >= 14 || udef.tab == TAB_REC || fortified {
                (7, RECIP_50)
            } else {
                (6, RECIP_37)
            };
            let r_sq = r_cells * r_cells;
            let cx = (s.u_x[i] >> (FP_SHIFT + 4 + AOC_TILE_SHIFT)).clamp(0, AOC_W as i32 - 1);
            let cy = (s.u_y[i] >> (FP_SHIFT + 4 + AOC_TILE_SHIFT)).clamp(0, AOC_H as i32 - 1);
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
        for &u_idx in &self.active_units[..self.active_count] {
            let i = u_idx as usize;
            if s.u_active[i] == 0 { continue; }
            let team = (s.u_team[i] as usize) & 1;
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            if s.u_state[i] == STATE_ROUTED || s.u_state[i] == STATE_EMBARKED || s.u_stealth_mode[i] != 0 || def.tab == TAB_REC {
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
                    // Strict Command-Unit Rule: an area is NEVER contested or neutralized without a
                    // Command Unit inside the zone — sticky ownership holds untouched!
                    s.sec_contested[k] = 0;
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
            let lbl = match s.team_faction_id(win_team) {
                FACTION_AEGIS => "AEGIS VICTORY!",
                FACTION_FERRUM => "FERRUM-9 VICTORY!",
                FACTION_CHIMERA => "CHIMERA VICTORY!",
                _ => if s.winner == 0 { "AEGIS VICTORY!" } else { "IRON VICTORY!" },
            };
            self.push_event(VEV_FLOAT_TEXT, win_team, cx, cy, 0, 0, 0, lbl);
        }
    }
}

#[cfg(test)]
mod warno_rps_tests {
    use super::*;
    use crate::engine::deck::ArmyDeck;
    use crate::engine::replay::GameSession;

    /// Build an isolated, deterministic flat open-ground test arena (`60..130, 60..130`, elev=1).
    fn blank_arena(seed: u32) -> GameSession {
        let mut sess = GameSession::new_on_map(seed, 0, 0);
        sess.sim.emit_visual_events = true;
        sess.sim.enable_red_ai = false;
        sess.state.blue_ai = 0;
        for i in 0..MAX_UNITS {
            sess.state.u_active[i] = 0;
            sess.state.u_garrison_bldg[i] = -1;
            sess.state.u_loaded_in[i] = -1;
            sess.state.u_passenger[i] = -1;
            sess.state.u_passenger_cnt[i] = 0;
        }
        sess.state.unit_alive = 0;
        for b in 0..MAX_BUILDINGS {
            sess.state.b_active[b] = 0;
            sess.state.b_occ_cnt[b] = 0;
            sess.state.b_team[b] = -1;
        }
        sess.state.bldg_count = 0;
        for ty in 55..135 {
            for tx in 55..135 {
                let idx = ty * MAP_W + tx;
                sess.state.tile_type[idx] = TERRAIN_OPEN;
                sess.state.tile_elev[idx] = 1;
                sess.state.tile_bldg[idx] = BLDG_NONE;
            }
        }
        sess.state.terrain_ver += 1;
        sess
    }

    #[test]
    fn test_warno_law1_armor_ke_heat_era_and_dual_weapon() {
        // 1A. Pure Small Arms (`Rivet-Husk` ID 35, `pen = 2`, no AT alt) deal 0 HP (bounce) + minor supp vs armor >= 5!
        let mut sess = blank_arena(0x1a01_0001);
        let rifle = sess.state.spawn_unit(0, 35, (80 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 2) as usize;
        let tank = sess.state.spawn_unit(1, 19, (86 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 1) as usize;
        sess.state.u_ammo[tank] = 0; // target doesn't shoot back
        let hp0 = sess.state.u_hp[tank];
        let mut max_stress_seen = 0i16;
        for _ in 0..60 {
            sess.step_live();
            if sess.state.u_stress[tank] > max_stress_seen {
                max_stress_seen = sess.state.u_stress[tank];
            }
        }
        assert!(sess.state.u_ammo[rifle] < UNIT_DEFS[35].ammo, "Rivet-Husk should fire small arms");
        assert_eq!(sess.state.u_hp[tank], hp0, "Law 1: Small arms must deal 0 HP vs armor >= 5");
        assert!(max_stress_seen > 0, "Law 1: Bounced small arms should still apply minor suppression");

        // 1B. KE (`DMG_KINETIC_AP`) ignores `u_era` & gains +1 AP / 45px close-range pen!
        let mut ke_sess = blank_arena(0x1a01_0002);
        let paladin = ke_sess.state.spawn_unit(0, 19, (80 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 3) as usize;
        let moloch = ke_sess.state.spawn_unit(1, 50, (85 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 1) as usize;
        ke_sess.state.u_ammo[moloch] = 0;
        let mol_hp0 = ke_sess.state.u_hp[moloch];
        assert_eq!(ke_sess.state.u_era[moloch], 2, "Moloch-80U starts with 2 ERA charges");
        for _ in 0..45 {
            ke_sess.step_live();
            if ke_sess.state.u_hp[moloch] < mol_hp0 { break; }
        }
        assert!(ke_sess.state.u_hp[moloch] < mol_hp0, "Law 1: Close-range KE (+AP/45px) must penetrate Moloch front armor");
        assert_eq!(ke_sess.state.u_era[moloch], 2, "Law 1: Kinetic rounds must completely IGNORE u_era!");
        let _ = paladin;

        // 1C. HEAT/ATGM loses 1 ERA charge & suffers 50% pen reduction (bounces vs Moloch front armor 18)!
        let mut heat_sess = blank_arena(0x1a01_0003);
        let atgm = heat_sess.state.spawn_unit(0, 14, (75 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 3) as usize;
        let moloch2 = heat_sess.state.spawn_unit(1, 50, (86 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 1) as usize;
        heat_sess.state.u_ammo[moloch2] = 0;
        let m2_hp0 = heat_sess.state.u_hp[moloch2];
        for _ in 0..80 {
            heat_sess.step_live();
            if heat_sess.state.u_era[moloch2] < 2 { break; }
        }
        assert!(heat_sess.state.u_ammo[atgm] < UNIT_DEFS[14].ammo);
        assert_eq!(heat_sess.state.u_era[moloch2], 1, "Law 1: HEAT/ATGM impact must consume 1 ERA charge");
        assert_eq!(heat_sess.state.u_hp[moloch2], m2_hp0, "Law 1: ERA-halved HEAT pen (8 < 18) must bounce for 0 HP!");

        // 1D. Dual-weapon auto-select: Razorback IFV switches Autocannon (vs soft) <-> ATGM HEAT (vs heavy armor)!
        let ifv_def = &UNIT_DEFS[UTYPE_IFV as usize];
        let (fam_arm, _, pen_arm) = Simulation::select_weapon(ifv_def, &UNIT_DEFS[49], false, false, 0, 160);
        let (fam_inf, _, _) = Simulation::select_weapon(ifv_def, &UNIT_DEFS[35], false, false, 0, 160);
        assert_eq!(fam_arm, DMG_HEAT_AT, "IFV must auto-switch to ATGM vs armored Crusher-72");
        assert_eq!(pen_arm, ifv_def.alt_pen);
        assert_eq!(fam_inf, DMG_AUTOCANNON, "IFV must use autocannon vs soft infantry");
    }

    #[test]
    fn test_warno_law2_and_law3_domains_radar_toggle_and_sead() {
        let mut sess = blank_arena(0x1a02_0001);
        let paladin = sess.state.spawn_unit(0, 19, (70 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 1) as usize;
        let osam = sess.state.spawn_unit(0, 28, (72 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 1) as usize;
        let sead = sess.state.spawn_unit(0, 30, (70 * TILE_PX) << FP_SHIFT, (94 * TILE_PX) << FP_SHIFT, 2) as usize;

        let tank_red = sess.state.spawn_unit(1, 49, (80 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 1) as usize;
        let vtol_red = sess.state.spawn_unit(1, 61, (80 * TILE_PX) << FP_SHIFT, (86 * TILE_PX) << FP_SHIFT, 1) as usize;
        let pike_rad = sess.state.spawn_unit(1, 59, (98 * TILE_PX) << FP_SHIFT, (94 * TILE_PX) << FP_SHIFT, 1) as usize; // ~448px from SEAD!
        let osam_red = sess.state.spawn_unit(1, 28, (96 * TILE_PX) << FP_SHIFT, (98 * TILE_PX) << FP_SHIFT, 1) as usize;

        // Law 2: Strict Target Domain Gating
        assert!(!Simulation::can_engage_target(&sess.state, paladin, vtol_red), "TARGET_GROUND cannot target air VTOL");
        assert!(Simulation::can_engage_target(&sess.state, paladin, tank_red), "TARGET_GROUND targets ground tank");
        assert!(!Simulation::can_engage_target(&sess.state, osam, tank_red), "TARGET_AIR cannot target ground tank");
        assert!(Simulation::can_engage_target(&sess.state, osam, vtol_red), "TARGET_AIR targets air VTOL");
        assert!(!Simulation::can_engage_target(&sess.state, sead, osam_red), "TARGET_SEAD cannot target non-radar Optical SAM");
        assert!(!Simulation::can_engage_target(&sess.state, sead, tank_red), "TARGET_SEAD cannot target ground tank");
        assert!(Simulation::can_engage_target(&sess.state, sead, pike_rad), "TARGET_SEAD targets active Radar AA");

        // Law 3: Active Radar AA is automatically detected by enemy SEAD out to sead.range_px!
        for _ in 0..4 {
            sess.step_live();
        }
        assert_ne!(sess.state.u_spotted[pike_rad] & 1, 0, "Law 3: Active Radar AA must be auto-spotted by enemy SEAD!");

        // Law 3: `[R]` CMD_TOGGLE_RADAR mutes Radar AA -> cannot fire AND invisible/untargetable by SEAD!
        sess.enqueue_command(Command::toggle_radar(1, vec![pike_rad as u16]));
        sess.step_live();
        assert_eq!(sess.state.u_radar_off[pike_rad], 1);
        assert_ne!(sess.state.u_order_flags[pike_rad] & FLAG_RADAR_OFF, 0);
        assert!(!Simulation::can_engage_target(&sess.state, pike_rad, sead), "Muted Radar AA cannot fire");
        assert!(!Simulation::can_engage_target(&sess.state, sead, pike_rad), "Muted Radar AA is untargetable by SEAD");
    }

    #[test]
    fn test_warno_law4_thermobaric_toxin_cover_bypass_and_sealed_armor() {
        let mut sess = blank_arena(0x1a04_0001);
        let b = sess.state.register_building(90, 88, 2, 2, 2, 0, 420);
        assert!(b >= 0);
        sess.state.terrain_ver += 1;

        let furnace = sess.state.spawn_unit(0, 38, (85 * TILE_PX) << FP_SHIFT, (89 * TILE_PX) << FP_SHIFT, 2) as usize;
        let gar_sq = sess.state.spawn_unit(1, 13, (90 * TILE_PX) << FP_SHIFT, (89 * TILE_PX) << FP_SHIFT, 1) as usize;
        assert!(sess.state.garrison_unit_into_building(gar_sq, b as usize));
        sess.state.u_ammo[gar_sq] = 0;
        let gar_hp0 = sess.state.u_hp[gar_sq];

        for _ in 0..45 {
            sess.step_live();
            if sess.state.u_hp[gar_sq] < gar_hp0 && sess.state.fire_alive > 0 { break; }
        }
        assert!(sess.state.u_ammo[furnace] < UNIT_DEFS[38].ammo);
        assert!(sess.state.u_hp[gar_sq] < gar_hp0, "Thermobaric must damage garrisoned squad bypassing cover");
        assert!(sess.state.u_stress[gar_sq] >= 120, "Law 4: Thermobaric must deal heavy +60% garrison suppression");
        assert!(sess.state.fire_alive > 0, "Law 4: Thermobaric must ignite persistent fire zone");

        // Sealed heavy armor (`eff_armor >= 10`) takes 0 HP vs Thermobaric & Neuro-Toxin!
        let mut arm_sess = blank_arena(0x1a04_0002);
        let viper = arm_sess.state.spawn_unit(0, 69, (84 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 3) as usize;
        let paladin = arm_sess.state.spawn_unit(1, 19, (88 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 1) as usize;
        arm_sess.state.u_ammo[paladin] = 0;
        let p_hp0 = arm_sess.state.u_hp[paladin];
        for _ in 0..45 {
            arm_sess.step_live();
        }
        assert!(arm_sess.state.u_ammo[viper] < UNIT_DEFS[69].ammo);
        assert_eq!(arm_sess.state.u_hp[paladin], p_hp0, "Law 4: Neuro-Toxin must deal 0 HP vs sealed armor >= 10!");
    }

    #[test]
    fn test_warno_law5_indirect_artillery_corrected_smoke_and_cb_ping() {
        let mut sess = blank_arena(0x1a05_0001);
        let sph = sess.state.spawn_unit(0, 24, (65 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 1) as usize; // min_range=260, range=1050
        let gsr = sess.state.spawn_unit(0, 17, (88 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 1) as usize; // Recon spotter!
        let _ = gsr;

        // Inside min_range (160px < 260px) -> must NOT fire!
        let ammo0 = sess.state.u_ammo[sph];
        sess.enqueue_command(Command::fire_pos(0, vec![sph as u16], (75 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, false));
        for _ in 0..50 { sess.step_live(); }
        assert_eq!(sess.state.u_ammo[sph], ammo0, "Law 5: Indirect arty must respect min_range_px");

        // Valid range (400px) with friendly Argus GSR within 100px -> PFLAG_CORRECTED + CB ping + VEV_CB_PING!
        sess.enqueue_command(Command::fire_pos(0, vec![sph as u16], (90 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, false));
        let mut saw_corrected = false;
        let mut saw_cb_ev = false;
        for _ in 0..60 {
            sess.step_live();
            for ev in &sess.sim.events[..sess.sim.ev_count] {
                if ev.kind == VEV_CB_PING {
                    saw_cb_ev = true;
                }
            }
            for p in 0..MAX_PROJ {
                if sess.state.p_active[p] != 0
                    && (sess.state.p_flags[p] & PFLAG_INDIRECT) != 0
                    && (sess.state.p_flags[p] & PFLAG_CORRECTED) != 0
                {
                    saw_corrected = true;
                }
            }
            if saw_corrected && saw_cb_ev { break; }
        }
        assert!(saw_corrected, "Law 5: Friendly Recon LOS within 260px must trigger PFLAG_CORRECTED!");
        assert!(saw_cb_ev, "Law 5: Firing indirect artillery must emit VEV_CB_PING!");
        assert!(sess.state.u_cb_ping_ttl[sph] > 0, "Law 5: Firing indirect artillery must set u_cb_ping_ttl!");

        // Smoke shell (`smoke = true`) spawns smoke cloud on impact! (Allow reload 68 + aim 42 + flight 28 = ~140 ticks!)
        sess.enqueue_command(Command::fire_pos(0, vec![sph as u16], (92 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, true));
        for _ in 0..170 {
            sess.step_live();
            if sess.state.smoke_alive > 0 { break; }
        }
        assert!(sess.state.smoke_alive > 0, "Law 5: Smoke fire-pos shell must spawn smoke cloud on impact!");
    }

    #[test]
    fn test_warno_law6_traits_overseer_terror_salvage_and_mole() {
        // 6A. TRAIT_OVERSEER buffs TRAIT_EXPENDABLE within 160px; TRAIT_TERROR_AURA stresses enemy within 120px!
        let mut sess = blank_arena(0x1a06_0001);
        let husk = sess.state.spawn_unit(0, 35, (80 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 0) as usize;
        let overseer = sess.state.spawn_unit(0, 36, (85 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 1) as usize; // 80px away
        let banshee = sess.state.spawn_unit(1, 67, (80 * TILE_PX) << FP_SHIFT, (94 * TILE_PX) << FP_SHIFT, 1) as usize; // 64px away
        sess.state.u_ammo[husk] = 0;
        sess.state.u_ammo[overseer] = 0;
        sess.state.u_ammo[banshee] = 0;

        for _ in 0..8 { sess.step_live(); }
        assert_ne!(sess.state.u_order_flags[husk] & FLAG_OVERSEER_BUFF, 0, "Law 6: Overseer within 160px must set FLAG_OVERSEER_BUFF");
        assert!(sess.state.u_stress[husk] > 0, "Law 6: Enemy Banshee TRAIT_TERROR_AURA within 120px must inflict stress");

        // Move Overseer > 160px away -> FLAG_OVERSEER_BUFF clears!
        sess.state.u_x[overseer] = (100 * TILE_PX) << FP_SHIFT;
        for _ in 0..8 { sess.step_live(); }
        assert_eq!(sess.state.u_order_flags[husk] & FLAG_OVERSEER_BUFF, 0, "Law 6: Moving Overseer out of 160px must clear FLAG_OVERSEER_BUFF");

        // 6B. TRAIT_SALVAGE reclaims wreck within 80px -> removes wreck, restores tile, grants +35 REQ, emits VEV_SALVAGE!
        let mut slv_sess = blank_arena(0x1a06_0002);
        let crane = slv_sess.state.spawn_unit(0, 34, (80 * TILE_PX) << FP_SHIFT, (90 * TILE_PX) << FP_SHIFT, 0) as usize;
        let _ = crane;
        let wx_fp = (82 * TILE_PX + 8) << FP_SHIFT;
        let wy_fp = (90 * TILE_PX + 8) << FP_SHIFT;
        slv_sess.sim.spawn_vehicle_wreck(&mut slv_sess.state, 49, 1, wx_fp, wy_fp, 0, 0);
        assert_eq!(slv_sess.state.wreck_alive, 1);
        assert_eq!(slv_sess.state.tile_type[90 * MAP_W + 82], TERRAIN_WRECK);
        let req_before = slv_sess.state.req[0];
        let mut saw_salvage_ev = false;
        for _ in 0..12 {
            slv_sess.step_live();
            for ev in &slv_sess.sim.events[..slv_sess.sim.ev_count] {
                if ev.kind == VEV_SALVAGE {
                    saw_salvage_ev = true;
                }
            }
            if slv_sess.state.wreck_alive == 0 { break; }
        }
        assert_eq!(slv_sess.state.wreck_alive, 0, "Law 6: Salvage Crane must reclaim wreck within 80px");
        assert_eq!(slv_sess.state.tile_type[90 * MAP_W + 82], TERRAIN_OPEN, "Law 6: Salvaged wreck tile must restore");
        assert!(slv_sess.state.req[0] >= req_before + 35, "Law 6: Salvage must grant +35 REQ");
        assert!(saw_salvage_ev, "Law 6: Salvage must emit VEV_SALVAGE");

        // 6C. TRAIT_SUBTERRANEAN (Mole Drill-APC): blocked on tarmac/road, burrows on open soil, takes -80% damage!
        let mut mole_sess = blank_arena(0x1a06_0003);
        mole_sess.state.tile_type[90 * MAP_W + 80] = TERRAIN_TARMAC;
        let mole = mole_sess.state.spawn_unit(0, 44, (80 * TILE_PX + 8) << FP_SHIFT, (90 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
        mole_sess.enqueue_command(Command::special(0, vec![mole as u16], (80 * TILE_PX + 8) << FP_SHIFT, (90 * TILE_PX + 8) << FP_SHIFT));
        mole_sess.step_live();
        assert_eq!(mole_sess.state.u_sub_depth[mole], 0, "Law 6: Mole must be blocked from burrowing on tarmac/paving");

        mole_sess.state.tile_type[90 * MAP_W + 80] = TERRAIN_OPEN;
        mole_sess.enqueue_command(Command::special(0, vec![mole as u16], (80 * TILE_PX + 8) << FP_SHIFT, (90 * TILE_PX + 8) << FP_SHIFT));
        mole_sess.step_live();
        assert!(mole_sess.state.u_sub_depth[mole] > 0, "Law 6: Mole must burrow cleanly under open soil");
        let hp_before = mole_sess.state.u_hp[mole];
        mole_sess.sim.damage_unit(&mut mole_sess.state, mole, 50, -1);
        assert_eq!(hp_before - mole_sess.state.u_hp[mole], 10, "Law 6: Burrowed Mole must take -80% damage (50 -> 10)");

        // Surface again
        mole_sess.enqueue_command(Command::special(0, vec![mole as u16], (80 * TILE_PX + 8) << FP_SHIFT, (90 * TILE_PX + 8) << FP_SHIFT));
        mole_sess.step_live();
        assert_eq!(mole_sess.state.u_sub_depth[mole], 0, "Law 6: Second special order must surface Mole cleanly");
    }

    #[test]
    fn test_warno_law7_terrain_affinity_and_amphibious_crossing() {
        // 7A. AFFINITY_OPEN grants +15% effective range on open vs woods!
        let mut sess = blank_arena(0x1a07_0001);
        let pal = sess.state.spawn_unit(0, 19, (80 * TILE_PX + 8) << FP_SHIFT, (90 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
        let rng_open = Simulation::unit_effective_range_px(&sess.state, pal, 1);
        sess.state.tile_type[90 * MAP_W + 80] = TERRAIN_DENSE_COVER;
        let rng_woods = Simulation::unit_effective_range_px(&sess.state, pal, 1);
        assert_eq!(rng_open, (rng_woods * 115) / 100, "Law 7: AFFINITY_OPEN must grant +15% range on open terrain");

        // 7B. TRAIT_AMPHIBIOUS (`Lancer Hover-Tank` ID 20) crosses deep TERRAIN_WATER river cleanly without ford!
        let mut riv = blank_arena(0x1a07_0002);
        for ty in 60..120 {
            for tx in 84..88 {
                riv.state.tile_type[ty * MAP_W + tx] = TERRAIN_WATER;
            }
        }
        riv.state.terrain_ver += 1;
        assert!(is_tile_passable(unit_nav_move_class(20), TERRAIN_WATER), "Amphibious Lancer must traverse deep water");
        assert!(!is_tile_passable(unit_nav_move_class(19), TERRAIN_WATER), "Non-amphibious Paladin must NOT enter deep water");

        let lancer = riv.state.spawn_unit(0, 20, (80 * TILE_PX + 8) << FP_SHIFT, (90 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
        riv.enqueue_command(Command::move_units(0, vec![lancer as u16], (92 * TILE_PX + 8) << FP_SHIFT, (90 * TILE_PX + 8) << FP_SHIFT, 0));
        let mut touched_water = false;
        for _ in 0..160 {
            riv.step_live();
            let tx = (riv.state.u_x[lancer] >> (FP_SHIFT + 4)) as usize;
            let ty = (riv.state.u_y[lancer] >> (FP_SHIFT + 4)) as usize;
            if riv.state.tile_type[ty * MAP_W + tx] == TERRAIN_WATER {
                touched_water = true;
            }
            if (riv.state.u_x[lancer] >> (FP_SHIFT + 4)) >= 90 {
                break;
            }
        }
        assert!(touched_water, "Law 7: Amphibious Lancer must actually cross TERRAIN_WATER");
        assert!((riv.state.u_x[lancer] >> (FP_SHIFT + 4)) >= 90, "Law 7: Amphibious Lancer must reach far bank across river!");
    }

    #[test]
    fn test_cmd_spawn_card_and_ferrum_vs_chimera_determinism() {
        // 1. CMD_SPAWN_CARD validates deck_rem, deducts unit+transport REQ, applies vet, & auto-embarks!
        let mut sess = GameSession::new_on_map(0x1a08_0001, 1, 0); // Deploy phase, Blue = Aegis starter deck
        sess.sim.emit_visual_events = false;
        sess.sim.enable_red_ai = false;
        // Find Praetor CMD CV (8, cost 85) + Bulwark APC (10, cost 40), vet 1 -> total 125 REQ in Aegis starter deck!
        let slot = (0..sess.state.deck_card_cnt[0] as usize)
            .find(|&s| sess.state.deck_unit[0][s] == 8 && sess.state.deck_trn[0][s] == 10)
            .expect("Praetor CMD + Bulwark APC card in Aegis starter deck");
        let exp_ut = sess.state.deck_unit[0][slot];
        let exp_trn = sess.state.deck_trn[0][slot];
        assert_eq!(exp_ut, 8);
        assert_eq!(exp_trn, 10);
        let exp_cost = UNIT_DEFS[exp_ut as usize].cost + UNIT_DEFS[exp_trn as usize].cost;
        let req0 = sess.state.req[0];
        let rem0 = sess.state.deck_rem[0][slot];
        let alive0 = sess.state.unit_alive;
        let deploy_y = sess.state.map_spec().blue_entry[1].1;
        sess.enqueue_command(Command::spawn_card(0, slot as u8, (36 * TILE_PX) << FP_SHIFT, (deploy_y * TILE_PX) << FP_SHIFT));
        sess.step_live();
        assert_eq!(sess.state.req[0], req0 - exp_cost, "CMD_SPAWN_CARD must deduct combined unit+transport REQ");
        assert_eq!(sess.state.deck_rem[0][slot], rem0 - 1, "CMD_SPAWN_CARD must decrement deck_rem by 1");
        assert_eq!(sess.state.unit_alive, alive0 + 2, "Paired transport card must spawn transport + infantry");
        let mut found_embarked_inf = false;
        for u in 0..MAX_UNITS {
            if sess.state.u_active[u] != 0 && sess.state.u_team[u] == 0 && sess.state.u_type[u] == exp_ut && sess.state.u_state[u] == STATE_EMBARKED {
                found_embarked_inf = true;
                assert_eq!(sess.state.u_vet[u], 1);
                let tr = sess.state.u_loaded_in[u] as usize;
                assert_eq!(sess.state.u_type[tr], exp_trn);
            }
        }
        assert!(found_embarked_inf, "CMD_SPAWN_CARD must auto-embark infantry inside paired transport");

        // Zero availability rejects spawning!
        sess.state.deck_rem[0][slot] = 0;
        let alive_after = sess.state.unit_alive;
        sess.enqueue_command(Command::spawn_card(0, slot as u8, (38 * TILE_PX) << FP_SHIFT, (deploy_y * TILE_PX) << FP_SHIFT));
        sess.step_live();
        assert_eq!(sess.state.unit_alive, alive_after, "CMD_SPAWN_CARD must reject spawning when deck_rem == 0");

        // 2. Full Multi-Faction AI vs AI Skirmish (FERRUM-9 vs CHIMERA) + bit-for-bit NOR4 Replay Determinism!
        let mut vs = GameSession::new_on_map(0x1a08_0002, 2, 0);
        vs.sim.emit_visual_events = false;
        vs.init_custom_match(
            0x1a08_0002,
            2,
            0,
            ArmyDeck::starter_deck(FACTION_FERRUM),
            ArmyDeck::starter_deck(FACTION_CHIMERA),
        );
        assert_eq!(vs.state.team_faction_id(0), FACTION_FERRUM);
        assert_eq!(vs.state.team_faction_id(1), FACTION_CHIMERA);
        assert!(vs.state.unit_alive >= 30, "FERRUM vs CHIMERA starting force should have >= 30 units, got {}", vs.state.unit_alive);

        for _ in 0..160 {
            vs.step_live();
        }
        let ver = vs.verify_determinism();
        assert!(ver.ok, "FERRUM-9 vs CHIMERA deck-driven AI match must be 100% bit-for-bit deterministic!");
        let bin = vs.export_binary_replay();
        let mut dec = GameSession::new_on_map(1, 0, 0);
        let (et, _, h, _) = dec.load_binary_replay(&bin).expect("decode NOR4 multi-faction replay");
        assert_eq!(et, vs.state.tick);
        assert_eq!(h, vs.state.checksum());
    }
}
