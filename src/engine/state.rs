// ============================================================================
// NEON ORDER (Rust) — Flat #[repr(C)] POD SoA World State + Memento Snapshots
//
// Contiguous #[repr(C)] struct (~142 KB) covering:
//   - 128x80 destructible terrain grid + 3-tier elevation heightmap
//   - Up to 128 first-class multi-tile Destructible Buildings (size-based 2-3
//     squad garrison cap, 1-3 story height range/optics bonus, structural HP)
//   - 5 layered Conquest Sectors (+1/+2 weights, CV-only capture, contested)
//   - Paused Deployment Phase + Battle Phase + 3 Strategic Maps
//   - 512 units, 1,024 projectiles, 64 smokes, 64 fires, xoshiro128** PRNG
// ============================================================================

use crate::engine::maps::{build_map, MAPS};
use crate::engine::math::{cos_256, sin_256, FP_SHIFT};
use crate::engine::types::*;

#[repr(C)]
#[derive(Clone)]
pub struct SimState {
    // Header fields (all 4-byte aligned, zero implicit padding!)
    pub tick: i32,
    pub prng: [u32; 4],
    pub next_uid: i32,
    pub unit_alive: i32,
    pub proj_alive: i32,
    pub smoke_alive: i32,
    pub fire_alive: i32,
    pub wreck_alive: i32,
    pub bldg_count: i32,
    pub score: [i32; 2],
    pub req: [i32; 2],
    pub sec_owner: [i32; NUM_SECTORS],      // -1 neutral, 0 blue, 1 red
    pub sec_cap: [i32; NUM_SECTORS],        // -100..+100
    pub sec_contested: [i32; NUM_SECTORS],  // 0 or 1 (contested / overwhelmed)
    pub sec_force_blue: [i32; NUM_SECTORS], // Effective terrain+surrounding Blue combat force power!
    pub sec_force_red: [i32; NUM_SECTORS],  // Effective terrain+surrounding Red combat force power!
    pub sec_fort_bonus: [i32; NUM_SECTORS], // 0 or 1 (+1 VP bonus when owner actively holds fortifications/woods inside!)
    pub sec_encircled: [i32; NUM_SECTORS],  // -1 none, 0 Blue encircling (>=3 quads), 1 Red encircling!
    pub aoc_pct: [i32; 2],                  // 0..100 integer % of passable map Area of Control (Blue, Red)!
    pub kills: [i32; 2],
    pub terrain_ver: i32,
    pub winner: i32,        // -1 ongoing, 0 blue, 1 red
    pub stress_mode: i32,
    pub blue_ai: i32,       // 0 manual, 1 auto-demo tactical AI
    pub scenario_mode: i32, // 0 mission, 1 skirmish (deploy phase!), 2 auto-demo, 3 mega
    pub map_id: i32,        // 0=Fulda Sprawl, 1=Twin Arcologies, 2=Blackout Airfield
    pub phase: i32,         // 0=PHASE_DEPLOY (paused setup), 1=PHASE_BATTLE
    pub obj_flags: i32,
    pub deploy_ai_done: i32, // bitmask: bit 0 = Blue deploy AI done, bit 1 = Red deploy AI done
    pub ai_difficulty: i32,  // 0=EASY, 1=MEDIUM (default), 2=HARD, 3=BRUTAL
    pub deploy_pace_ticks: i32, // 0=instant (headless/tests), >0=paced ticks per AI deploy beat!
    pub deploy_ai_cursor: [u16; 2], // Per-team paced deploy scan cursor within current stage
    pub deploy_ai_steps: [u16; 2],  // Per-team visual deploy placements completed so far
    pub deploy_ai_stage: [u8; 2],   // Per-team paced deploy stage (0=Buy,1=Recon/Air,2=Trn,3=CV/Sup,4=Lanes,5=Done)
    pub deploy_ai_bought: [u8; 2],  // Per-team reinforcements bought during deploy stage 0

    // Active Rogue-AI Factions & WARNO 50-AP Match Battlegroup Pools (zero implicit padding!)
    pub team_faction: [i32; 2],               // 0=AEGIS, 1=FERRUM-9, 2=CHIMERA
    pub deck_card_cnt: [i32; 2],              // 0..=MAX_DECK_CARDS active cards per team
    pub deck_unit: [[u8; MAX_DECK_CARDS]; 2], // card slot -> unit_type (0..NUM_UNIT_TYPES-1)
    pub deck_trn: [[u8; MAX_DECK_CARDS]; 2],  // card slot -> paired transport unit_type or NO_TRANSPORT (255)
    pub deck_vet: [[u8; MAX_DECK_CARDS]; 2],  // card slot -> veterancy 0..=3
    pub deck_rem: [[u8; MAX_DECK_CARDS]; 2],  // live remaining call-in availability per card
    pub deck_max: [[u8; MAX_DECK_CARDS]; 2],  // initial availability per card
    pub deck_platoon: [[u8; MAX_DECK_CARDS]; 2], // card slot -> Regiment Platoon / Control Group 0..9 or NO_PLATOON
    pub platoon_form: [[u8; MAX_PLATOONS]; 2],   // Regiment Platoon 0..9 -> default formation shape!
    pub ai_strategy: [u8; 2],                    // Per-team AI Strategic Doctrine (`AI_STRAT_*`, 0=AUTO flexible!)
    pub ai_axis: [u8; 2],                        // Per-team AI Operational Maneuver/Defense Plan (`AI_AXIS_*`, 0=AUTO flexible!)
    pub ai_dyn_strat: [u8; 2],                   // Dynamically adapted live strategy when `ai_strategy == AUTO`
    pub ai_dyn_axis: [u8; 2],                    // Dynamically adapted live maneuver axis when `ai_axis == AUTO`
    pub ai_deploy_plan: [u8; 2],                 // Pre-battle Deployment Doctrine (`AI_DEPLOY_*`, 0=AUTO!)
    pub ai_dyn_deploy: [u8; 2],                  // Resolved active Deployment Doctrine for HUD/telemetry

    // Destructible terrain + 3-tier elevation + terrain-shaped Control Area masks + O(1) tile->building lookup
    // (57,600 tiles each; divisible by 4, zero implicit padding!)
    pub tile_type: [u8; MAP_TILES],
    pub tile_elev: [u8; MAP_TILES],
    pub tile_zone: [i8; MAP_TILES],      // -1 open map, 0..NUM_SECTORS-1 terrain-shaped Strategic Control Area!
    pub tile_zone_ring: [i8; MAP_TILES], // -1 none/inside, 0..NUM_SECTORS-1 surrounding/encirclement ring!
    pub tile_bldg: [u16; MAP_TILES],     // BLDG_NONE (0xFFFF) or building index 0..MAX_BUILDINGS-1
    pub tile_hp: [u16; MAP_TILES],

    // Dynamic WARNO/SD2 Area-of-Control (AoC) Influence Field (-1000 Red .. +1000 Blue; 3,600 * 2 = 7,200 bytes!)
    pub aoc_val: [i16; AOC_CELLS],

    // Destructible Multi-Tile Buildings SoA (MAX_BUILDINGS = 128; divisible by 4!)
    pub b_active: [u8; MAX_BUILDINGS],  // 1=standing, 0=collapsed/unused
    pub b_x: [u8; MAX_BUILDINGS],       // top-left tile X
    pub b_y: [u8; MAX_BUILDINGS],       // top-left tile Y
    pub b_w: [u8; MAX_BUILDINGS],       // footprint width in tiles (2..4)
    pub b_h: [u8; MAX_BUILDINGS],       // footprint height in tiles (2..3)
    pub b_stories: [u8; MAX_BUILDINGS], // 1=Low (+12% rng), 2=Mid (+24%), 3=Tall Spire (+38%)
    pub b_cap: [u8; MAX_BUILDINGS],     // 2 or 3 garrison squads max (size-dependent!)
    pub b_variant: [u8; MAX_BUILDINGS], // visual architecture style (0..4)
    pub b_team: [i8; MAX_BUILDINGS],    // -1 neutral, 0 blue, 1 red
    pub b_occ_cnt: [u8; MAX_BUILDINGS], // active garrisoned squads inside (0..=b_cap)
    pub _pad_b: [u8; 2 * MAX_BUILDINGS],
    pub b_hp: [i16; MAX_BUILDINGS],
    pub b_max_hp: [i16; MAX_BUILDINGS],

    // Units SoA (MAX_UNITS = 512)
    pub u_active: [u8; MAX_UNITS],
    pub u_team: [u8; MAX_UNITS],
    pub u_type: [u8; MAX_UNITS],
    pub u_vet: [u8; MAX_UNITS],
    pub u_state: [u8; MAX_UNITS],
    pub u_spotted: [u8; MAX_UNITS],
    pub u_era: [u8; MAX_UNITS],
    pub u_successive: [u8; MAX_UNITS],
    pub u_order_flags: [u8; MAX_UNITS],
    pub u_passenger_cnt: [u8; MAX_UNITS], // active embarked squads inside transport (0..=transport_cap)
    pub u_garrison_slot: [u8; MAX_UNITS], // firing-port slot 0..2 inside garrisoned building
    pub u_stall_ticks: [u8; MAX_UNITS],   // consecutive stalled move ticks (anti-jitter settling!)
    pub u_radar_off: [u8; MAX_UNITS],     // 1 = Radar AA manually switched OFF ([R] toggle, immune to SEAD!)
    pub u_sub_depth: [u8; MAX_UNITS],     // 0 = surface, 1..=20 = burrowed subterranean (Mole Drill-APC!)
    pub u_fire_pos_active: [u8; MAX_UNITS], // 1 = indirect artillery / mortar engaging ground Fire Position!
    pub u_cb_ping_ttl: [u8; MAX_UNITS],   // >0 = recently fired indirect artillery counter-battery reveal ticks!
    pub u_platoon: [u8; MAX_UNITS],       // Regiment Platoon / pre-assigned control group 0..9 or NO_PLATOON (255)!
    pub u_stealth_mode: [u8; MAX_UNITS],  // 1 = Stealth Mode active ([H]): hold fire, 0 influence/contest, ultra-close spot!

    pub u_target_bldg: [u16; MAX_UNITS],  // BLDG_NONE (0xFFFF) or 0..479 building to enter/demolish!
    pub u_garrison_bldg: [i16; MAX_UNITS], // -1 outside, 0..479 standing building index
    pub u_passenger: [i16; MAX_UNITS],
    pub u_loaded_in: [i16; MAX_UNITS],
    pub u_load_target: [i16; MAX_UNITS],  // -1 none, else transport unit index infantry is running to board
    pub u_unload_bldg: [i16; MAX_UNITS],  // -1 ground unload, else target building index to auto-garrison on unload
    pub u_heading: [i16; MAX_UNITS],
    pub u_turret_heading: [i16; MAX_UNITS],
    pub u_hp: [i16; MAX_UNITS],
    pub u_max_hp: [i16; MAX_UNITS],
    pub u_stress: [i16; MAX_UNITS],
    pub u_ammo: [i16; MAX_UNITS],
    pub u_energy: [i16; MAX_UNITS],
    pub u_aim_timer: [i16; MAX_UNITS],
    pub u_reload_timer: [i16; MAX_UNITS],
    pub u_special_cd: [i16; MAX_UNITS],
    pub u_act_cd: [[i16; MAX_ACTION_SLOTS]; MAX_UNITS], // Independent multi-slot active action cooldowns (slot 0 mirrors u_special_cd)
    pub u_action_timer: [i16; MAX_UNITS],
    pub u_action_total: [i16; MAX_UNITS],
    pub u_noise_timer: [i16; MAX_UNITS],
    pub u_target_unit: [i16; MAX_UNITS],
    pub u_last_target: [i16; MAX_UNITS],

    pub u_x: [i32; MAX_UNITS],
    pub u_y: [i32; MAX_UNITS],
    pub u_prev_x: [i32; MAX_UNITS],
    pub u_prev_y: [i32; MAX_UNITS],
    pub u_vx: [i32; MAX_UNITS],
    pub u_vy: [i32; MAX_UNITS],
    pub u_target_x: [i32; MAX_UNITS],
    pub u_target_y: [i32; MAX_UNITS],
    pub u_jump_start_x: [i32; MAX_UNITS],
    pub u_jump_start_y: [i32; MAX_UNITS],
    pub u_fire_pos_x: [i32; MAX_UNITS],
    pub u_fire_pos_y: [i32; MAX_UNITS],

    // Projectiles SoA (MAX_PROJ = 1024)
    pub p_active: [u8; MAX_PROJ],
    pub p_team: [u8; MAX_PROJ],
    pub p_dmg_family: [u8; MAX_PROJ],
    pub p_source_type: [u8; MAX_PROJ],
    pub p_flags: [u8; MAX_PROJ],
    pub p_source_unit: [i16; MAX_PROJ],
    pub p_target_unit: [i16; MAX_PROJ],
    pub p_target_bldg: [i16; MAX_PROJ], // -1 if targeting unit, 0..127 if demolishing building!
    pub p_src_z: [i16; MAX_PROJ],       // firing altitude in iso Z px (rooftop firing!)
    pub p_damage: [i16; MAX_PROJ],
    pub p_suppress: [i16; MAX_PROJ],
    pub p_pen: [i16; MAX_PROJ],
    pub p_ttl: [i16; MAX_PROJ],
    pub p_splash: [i16; MAX_PROJ],
    pub p_x: [i32; MAX_PROJ],
    pub p_y: [i32; MAX_PROJ],
    pub p_vx: [i32; MAX_PROJ],
    pub p_vy: [i32; MAX_PROJ],
    pub p_start_x: [i32; MAX_PROJ],
    pub p_start_y: [i32; MAX_PROJ],
    pub p_target_x: [i32; MAX_PROJ],
    pub p_target_y: [i32; MAX_PROJ],

    // Dynamic Smokes SoA (MAX_SMOKES = 64)
    pub s_active: [u8; MAX_SMOKES],
    pub _pad_s: [u8; MAX_SMOKES],
    pub s_radius: [i16; MAX_SMOKES],
    pub s_ttl: [i16; MAX_SMOKES],
    pub s_x: [i32; MAX_SMOKES],
    pub s_y: [i32; MAX_SMOKES],

    // Dynamic Fires SoA (MAX_FIRES = 64)
    pub f_active: [u8; MAX_FIRES],
    pub _pad_f: [u8; MAX_FIRES],
    pub f_radius: [i16; MAX_FIRES],
    pub f_ttl: [i16; MAX_FIRES],
    pub f_x: [i32; MAX_FIRES],
    pub f_y: [i32; MAX_FIRES],

    // Persistent Blocking Destroyed Vehicle Wrecks SoA (MAX_WRECKS = 64)
    pub w_active: [u8; MAX_WRECKS],
    pub w_unit_type: [u8; MAX_WRECKS],
    pub w_team: [u8; MAX_WRECKS],
    pub w_orig_tile: [u8; MAX_WRECKS], // 0xFF if non-blocking (e.g. sunken in water), else original tile_type!
    pub w_heading: [i16; MAX_WRECKS],
    pub w_turret_heading: [i16; MAX_WRECKS],
    pub w_burn_ttl: [i16; MAX_WRECKS],  // active roaring flame tongues duration (ticks)
    pub w_smoke_ttl: [i16; MAX_WRECKS], // active rising oily dark-smoke plume duration (ticks)
    pub w_x: [i32; MAX_WRECKS],
    pub w_y: [i32; MAX_WRECKS],
}

pub const STATE_BYTE_SIZE: usize = std::mem::size_of::<SimState>();

impl SimState {
    pub fn new_boxed() -> Box<Self> {
        unsafe {
            let layout = std::alloc::Layout::new::<Self>();
            let ptr = std::alloc::alloc_zeroed(layout) as *mut Self;
            if ptr.is_null() {
                std::alloc::handle_alloc_error(layout);
            }
            Box::from_raw(ptr)
        }
    }

    #[inline]
    pub fn copy_into(&self, dst: &mut SimState) {
        unsafe {
            std::ptr::copy_nonoverlapping(self as *const SimState, dst as *mut SimState, 1);
        }
    }

    #[inline]
    pub fn restore_from(&mut self, src: &SimState) {
        unsafe {
            std::ptr::copy_nonoverlapping(src as *const SimState, self as *mut SimState, 1);
        }
    }

    /// Read independent cooldown ticks for unit `u`'s active action slot `0..MAX_ACTION_SLOTS`.
    #[inline]
    pub fn action_cd(&self, u: usize, slot: u8) -> i16 {
        let si = slot as usize;
        if u < MAX_UNITS && si < MAX_ACTION_SLOTS {
            if si == 0 {
                self.u_act_cd[u][0].max(self.u_special_cd[u])
            } else {
                self.u_act_cd[u][si]
            }
        } else {
            0
        }
    }

    /// Set independent cooldown ticks for unit `u`'s active action slot `0..MAX_ACTION_SLOTS`
    /// (keeps legacy `u_special_cd[u]` strictly mirrored with slot `0`).
    #[inline]
    pub fn set_action_cd(&mut self, u: usize, slot: u8, cd: i16) {
        let si = slot as usize;
        if u < MAX_UNITS && si < MAX_ACTION_SLOTS {
            let v = cd.max(0);
            self.u_act_cd[u][si] = v;
            if si == 0 {
                self.u_special_cd[u] = v;
            }
        }
    }

    /// True if unit `u` supports active special `id` and is ready (off cooldown + enough energy, or burrowed -> surface).
    #[inline]
    pub fn can_use_action(&self, u: usize, id: crate::engine::actions::ActionId) -> bool {
        if u >= MAX_UNITS || self.u_active[u] == 0 {
            return false;
        }
        let def = &UNIT_DEFS[self.u_type[u] as usize];
        let Some(spec) = crate::engine::actions::unit_action_spec(def, id) else {
            return false;
        };
        if id == crate::engine::actions::ActionId::Burrow && self.u_sub_depth[u] > 0 {
            return true; // Burrowed Mole can surface anytime!
        }
        spec.range_px > 0 && self.action_cd(u, spec.slot) == 0 && self.u_energy[u] >= spec.energy
    }

    /// Ultra-fast 4-lane unrolled 64-bit deterministic POD checksum (~8-10x faster than serial FNV-1a!).
    /// Endian-safe (`u64::from_le_bytes`) over the exact `#[repr(C)]` byte layout with full avalanche mix.
    #[inline]
    pub fn checksum(&self) -> u32 {
        const P0: u64 = 0x9e37_79b9_7f4a_7c15;
        const P1: u64 = 0xbf58_476d_1ce4_e5b9;
        const P2: u64 = 0x94d0_49bb_1331_11eb;
        const P3: u64 = 0x517c_c1b7_2722_0a95;

        let bytes = unsafe {
            std::slice::from_raw_parts(self as *const SimState as *const u8, STATE_BYTE_SIZE)
        };

        let mut h0: u64 = 0xcbf2_9ce4_8422_2325 ^ (STATE_BYTE_SIZE as u64);
        let mut h1: u64 = 0x8422_2325_cbf2_9ce4;
        let mut h2: u64 = 0x243f_6a88_85a3_08d3;
        let mut h3: u64 = 0x1319_8a2e_0370_7344;

        let (chunks64, rem64) = bytes.as_chunks::<64>();
        for c in chunks64 {
            let w0 = u64::from_le_bytes([c[0],  c[1],  c[2],  c[3],  c[4],  c[5],  c[6],  c[7]]);
            let w1 = u64::from_le_bytes([c[8],  c[9],  c[10], c[11], c[12], c[13], c[14], c[15]]);
            let w2 = u64::from_le_bytes([c[16], c[17], c[18], c[19], c[20], c[21], c[22], c[23]]);
            let w3 = u64::from_le_bytes([c[24], c[25], c[26], c[27], c[28], c[29], c[30], c[31]]);
            let w4 = u64::from_le_bytes([c[32], c[33], c[34], c[35], c[36], c[37], c[38], c[39]]);
            let w5 = u64::from_le_bytes([c[40], c[41], c[42], c[43], c[44], c[45], c[46], c[47]]);
            let w6 = u64::from_le_bytes([c[48], c[49], c[50], c[51], c[52], c[53], c[54], c[55]]);
            let w7 = u64::from_le_bytes([c[56], c[57], c[58], c[59], c[60], c[61], c[62], c[63]]);

            h0 = (h0 ^ w0).wrapping_mul(P0) ^ w4.rotate_left(17);
            h1 = (h1 ^ w1).wrapping_mul(P1) ^ w5.rotate_left(23);
            h2 = (h2 ^ w2).wrapping_mul(P2) ^ w6.rotate_left(31);
            h3 = (h3 ^ w3).wrapping_mul(P3) ^ w7.rotate_left(41);
        }

        let (tail8, rem) = rem64.as_chunks::<8>();
        for t in tail8 {
            let w = u64::from_le_bytes(*t);
            h0 = (h0 ^ w).wrapping_mul(P0);
        }
        if !rem.is_empty() {
            let mut last = [0u8; 8];
            last[..rem.len()].copy_from_slice(rem);
            h1 = (h1 ^ u64::from_le_bytes(last)).wrapping_mul(P1);
        }

        // Full 64-bit avalanche fold across all 4 lanes -> u32
        let mut z = h0
            .wrapping_mul(P0)
            ^ h1.rotate_left(13).wrapping_mul(P1)
            ^ h2.rotate_left(29).wrapping_mul(P2)
            ^ h3.rotate_left(47).wrapping_mul(P3);
        z ^= z >> 30;
        z = z.wrapping_mul(P1);
        z ^= z >> 27;
        z = z.wrapping_mul(P2);
        z ^= z >> 31;
        (z ^ (z >> 32)) as u32
    }

    pub fn seed_prng(&mut self, seed: u32) {
        let mut z = seed;
        let mut next = || {
            z = z.wrapping_add(0x9e3779b9);
            let mut t = z ^ (z >> 16);
            t = t.wrapping_mul(0x85ebca6b);
            t ^= t >> 13;
            t = t.wrapping_mul(0xc2b2ae35);
            t ^ (t >> 16)
        };
        self.prng = [next(), next(), next(), next()];
        if (self.prng[0] | self.prng[1] | self.prng[2] | self.prng[3]) == 0 {
            self.prng[0] = 1;
        }
    }

    #[inline]
    pub fn rand_u32(&mut self) -> u32 {
        let [mut s0, mut s1, mut s2, mut s3] = self.prng;
        let res = s1.wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s1 << 9;
        s2 ^= s0;
        s3 ^= s1;
        s1 ^= s2;
        s0 ^= s3;
        s2 ^= t;
        s3 = s3.rotate_left(11);
        self.prng = [s0, s1, s2, s3];
        res
    }

    #[inline]
    pub fn rand_int(&mut self, max: i32) -> i32 {
        if max <= 1 { return 0; }
        (self.rand_u32() % (max as u32)) as i32
    }

    #[inline]
    pub fn map_spec(&self) -> &'static crate::engine::maps::MapSpec {
        &MAPS[(self.map_id as usize) % NUM_MAPS]
    }

    /// O(1) terrain-shaped Strategic Control Area lookup at tile `(tx, ty)` (`-1` if outside all areas).
    #[inline]
    pub fn zone_at_tile(&self, tx: i32, ty: i32) -> i8 {
        if tx < 0 || tx >= MAP_W as i32 || ty < 0 || ty >= MAP_H as i32 {
            return -1;
        }
        self.tile_zone[(ty as usize) * MAP_W + (tx as usize)]
    }

    /// O(1) terrain-shaped Strategic Control Area lookup at world pixel `(wx_px, wy_px)`.
    #[inline]
    pub fn zone_at_world(&self, wx_px: i32, wy_px: i32) -> i8 {
        self.zone_at_tile(wx_px / TILE_PX, wy_px / TILE_PX)
    }

    /// O(1) surrounding/encirclement perimeter ring lookup at world pixel `(wx_px, wy_px)`.
    #[inline]
    pub fn zone_ring_at_world(&self, wx_px: i32, wy_px: i32) -> i8 {
        let tx = wx_px / TILE_PX;
        let ty = wy_px / TILE_PX;
        if tx < 0 || tx >= MAP_W as i32 || ty < 0 || ty >= MAP_H as i32 {
            return -1;
        }
        self.tile_zone_ring[(ty as usize) * MAP_W + (tx as usize)]
    }

    /// O(1) dynamic Area-of-Control influence lookup at world pixel `(wx_px, wy_px)` (`>0` Blue, `<0` Red).
    #[inline]
    pub fn aoc_at_world(&self, wx_px: i32, wy_px: i32) -> i16 {
        let ax = ((wx_px / TILE_PX) >> AOC_TILE_SHIFT).clamp(0, AOC_W as i32 - 1) as usize;
        let ay = ((wy_px / TILE_PX) >> AOC_TILE_SHIFT).clamp(0, AOC_H as i32 - 1) as usize;
        self.aoc_val[ay * AOC_W + ax]
    }

    // ========================================================================
    // Building Entity Helpers (O(1) deterministic lookups & garrison slots!)
    // ========================================================================

    /// Register a multi-tile destructible building.
    /// Size-dependent garrison cap: 2x2 (area<=4) -> 2 squads, 3x2/2x3/4x2 (area>=6) -> 3 squads!
    #[allow(clippy::too_many_arguments)]
    pub fn register_building(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        stories: u8,
        variant: u8,
        max_hp: i16,
    ) -> i16 {
        let idx = self.bldg_count as usize;
        if idx >= MAX_BUILDINGS || x < 1 || y < 1 || x + w >= MAP_W as i32 || y + h >= MAP_H as i32 {
            return -1;
        }
        let area = w * h;
        let cap: u8 = if area >= 6 { 3 } else { 2 };
        let st = stories.clamp(1, 3);

        self.b_active[idx] = 1;
        self.b_x[idx] = x as u8;
        self.b_y[idx] = y as u8;
        self.b_w[idx] = w as u8;
        self.b_h[idx] = h as u8;
        self.b_stories[idx] = st;
        self.b_cap[idx] = cap;
        self.b_variant[idx] = variant % (BLDG_VARIANT_COUNT as u8);
        self.b_team[idx] = -1;
        self.b_occ_cnt[idx] = 0;
        self.b_hp[idx] = max_hp;
        self.b_max_hp[idx] = max_hp;
        self.bldg_count += 1;

        for ty in y..(y + h) {
            for tx in x..(x + w) {
                let tidx = (ty as usize) * MAP_W + (tx as usize);
                self.tile_type[tidx] = TERRAIN_BUILDING;
                self.tile_bldg[tidx] = idx as u16;
                self.tile_hp[tidx] = max_hp.max(1) as u16;
            }
        }
        idx as i16
    }

    /// World pixel center of building `b`
    #[inline]
    pub fn building_center_px(&self, b: usize) -> (i32, i32) {
        let bx = self.b_x[b] as i32;
        let by = self.b_y[b] as i32;
        let bw = self.b_w[b] as i32;
        let bh = self.b_h[b] as i32;
        (bx * TILE_PX + (bw * TILE_PX) / 2, by * TILE_PX + (bh * TILE_PX) / 2)
    }

    /// Distinct firing-port / battlement world pixel coordinate inside building `b` for slot `0..2`.
    #[inline]
    pub fn building_garrison_port_px(&self, b: usize, slot: u8) -> (i32, i32) {
        let bx = self.b_x[b] as i32 * TILE_PX;
        let by = self.b_y[b] as i32 * TILE_PX;
        let pw = self.b_w[b] as i32 * TILE_PX;
        let ph = self.b_h[b] as i32 * TILE_PX;
        let cap = self.b_cap[b].max(1);
        match (cap, slot % cap) {
            (2, 0) => (bx + pw / 3, by + ph / 2),
            (2, _) => (bx + (pw * 2) / 3, by + ph / 2),
            (_, 0) => (bx + pw / 4, by + ph / 3),
            (_, 1) => (bx + (pw * 3) / 4, by + ph / 3),
            _      => (bx + pw / 2, by + (ph * 3) / 4),
        }
    }

    /// Look up active standing building at world pixel `(wx, wy)` (returns -1 if none)
    #[inline]
    pub fn building_at_world(&self, wx_px: i32, wy_px: i32) -> i16 {
        let tx = (wx_px / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
        let ty = (wy_px / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
        let b = self.tile_bldg[ty * MAP_W + tx];
        if b != BLDG_NONE && (b as usize) < MAX_BUILDINGS && self.b_active[b as usize] != 0 {
            b as i16
        } else {
            -1
        }
    }

    /// Base terrain elevation beneath building `b`
    #[inline]
    pub fn building_base_elev(&self, b: usize) -> u8 {
        let tx = (self.b_x[b] as usize).min(MAP_W - 1);
        let ty = (self.b_y[b] as usize).min(MAP_H - 1);
        self.tile_elev[ty * MAP_W + tx]
    }

    /// Check if foot squad `u` is adjacent (within 1.75 tiles of footprint) to building `b`.
    #[inline]
    pub fn is_near_building_perimeter(&self, u: usize, b: usize) -> bool {
        let ux = self.u_x[u] >> FP_SHIFT;
        let uy = self.u_y[u] >> FP_SHIFT;
        let x0 = self.b_x[b] as i32 * TILE_PX;
        let y0 = self.b_y[b] as i32 * TILE_PX;
        let x1 = x0 + self.b_w[b] as i32 * TILE_PX;
        let y1 = y0 + self.b_h[b] as i32 * TILE_PX;
        let dx = if ux < x0 { x0 - ux } else if ux > x1 { ux - x1 } else { 0 };
        let dy = if uy < y0 { y0 - uy } else if uy > y1 { uy - y1 } else { 0 };
        dx * dx + dy * dy <= 26 * 26
    }

    /// Find the nearest walkable perimeter tile center (in FP) around building `b` closest to `(ref_x_fp, ref_y_fp)`.
    pub fn nearest_building_perimeter_fp(&self, b: usize, ref_x_fp: i32, ref_y_fp: i32, move_class: u8) -> (i32, i32) {
        let bx = self.b_x[b] as i32;
        let by = self.b_y[b] as i32;
        let bw = self.b_w[b] as i32;
        let bh = self.b_h[b] as i32;
        let rx = ref_x_fp >> FP_SHIFT;
        let ry = ref_y_fp >> FP_SHIFT;

        let mut best_d = i64::MAX;
        let mut best_pt = self.building_center_px(b);

        for ring in 1..=3i32 {
            for ty in (by - ring).max(1)..=(by + bh - 1 + ring).min(MAP_H as i32 - 2) {
                for tx in (bx - ring).max(1)..=(bx + bw - 1 + ring).min(MAP_W as i32 - 2) {
                    // Only perimeter ring outside the building footprint
                    if tx >= bx && tx < bx + bw && ty >= by && ty < by + bh { continue; }
                    if ring > 1 && tx > bx - ring && tx < bx + bw - 1 + ring && ty > by - ring && ty < by + bh - 1 + ring {
                        continue;
                    }
                    let tt = self.tile_type[(ty as usize) * MAP_W + (tx as usize)];
                    let tp = &TERRAIN_PROPS[tt as usize];
                    let ok = match move_class {
                        MOVE_AIR_DRONE => true,
                        MOVE_INFANTRY => !tp.blocks_inf,
                        MOVE_WALKER => !tp.blocks_walker,
                        _ => !tp.blocks_veh,
                    };
                    if !ok { continue; }
                    let px = tx * TILE_PX + 8;
                    let py = ty * TILE_PX + 8;
                    let dx = (px - rx) as i64;
                    let dy = (py - ry) as i64;
                    let d = dx * dx + dy * dy;
                    if d < best_d {
                        best_d = d;
                        best_pt = (px, py);
                    }
                }
            }
            if best_d < i64::MAX { break; }
        }
        (best_pt.0 << FP_SHIFT, best_pt.1 << FP_SHIFT)
    }

    /// Enter building `b` with foot squad `u`. Enforces size-based `b_cap` (2-3) & team exclusivity!
    pub fn garrison_unit_into_building(&mut self, u: usize, b: usize) -> bool {
        if u >= MAX_UNITS || b >= MAX_BUILDINGS || self.u_active[u] == 0 || self.b_active[b] == 0 {
            return false;
        }
        let def = &UNIT_DEFS[self.u_type[u] as usize];
        if !def.can_garrison { return false; }
        let team = self.u_team[u] as i8;
        if self.b_occ_cnt[b] >= self.b_cap[b] { return false; }
        if self.b_team[b] != -1 && self.b_team[b] != team { return false; }

        // If already garrisoned elsewhere, leave old building cleanly first
        if self.u_garrison_bldg[u] >= 0 && self.u_garrison_bldg[u] as usize != b {
            let old = self.u_garrison_bldg[u] as usize;
            self.decrement_building_occ(old);
        }

        // Find first free firing-port slot 0..b_cap
        let mut used_mask = 0u8;
        for o in 0..MAX_UNITS {
            if self.u_active[o] != 0 && self.u_state[o] == STATE_GARRISONED && self.u_garrison_bldg[o] == b as i16 {
                used_mask |= 1 << (self.u_garrison_slot[o] & 7);
            }
        }
        let mut slot = 0u8;
        for s_idx in 0..self.b_cap[b] {
            if (used_mask & (1 << s_idx)) == 0 {
                slot = s_idx;
                break;
            }
        }

        let (px, py) = self.building_garrison_port_px(b, slot);
        let pxf = px << FP_SHIFT;
        let pyf = py << FP_SHIFT;

        self.u_state[u] = STATE_GARRISONED;
        self.u_garrison_bldg[u] = b as i16;
        self.u_garrison_slot[u] = slot;
        self.u_target_bldg[u] = BLDG_NONE;
        self.u_x[u] = pxf;
        self.u_y[u] = pyf;
        self.u_prev_x[u] = pxf;
        self.u_prev_y[u] = pyf;
        self.u_target_x[u] = pxf;
        self.u_target_y[u] = pyf;
        self.u_vx[u] = 0;
        self.u_vy[u] = 0;

        self.b_team[b] = team;
        self.b_occ_cnt[b] = self.b_occ_cnt[b].saturating_add(1);
        true
    }

    #[inline]
    pub fn decrement_building_occ(&mut self, b: usize) {
        if b < MAX_BUILDINGS {
            self.b_occ_cnt[b] = self.b_occ_cnt[b].saturating_sub(1);
            if self.b_occ_cnt[b] == 0 {
                self.b_team[b] = -1;
            }
        }
    }

    /// Exit garrisoned squad `u` onto the nearest walkable perimeter tile facing `(pref_x_fp, pref_y_fp)`.
    pub fn evacuate_unit_from_building(&mut self, u: usize, pref_x_fp: i32, pref_y_fp: i32) -> bool {
        if u >= MAX_UNITS || self.u_garrison_bldg[u] < 0 { return false; }
        let b = self.u_garrison_bldg[u] as usize;
        self.u_garrison_bldg[u] = -1;
        self.u_garrison_slot[u] = 0;
        if b < MAX_BUILDINGS {
            self.decrement_building_occ(b);
            if self.b_active[b] != 0 {
                let (ex, ey) = self.nearest_building_perimeter_fp(b, pref_x_fp, pref_y_fp, MOVE_INFANTRY);
                self.u_x[u] = ex;
                self.u_y[u] = ey;
                self.u_prev_x[u] = ex;
                self.u_prev_y[u] = ey;
            }
        }
        if self.u_state[u] == STATE_GARRISONED {
            self.u_state[u] = STATE_IDLE;
        }
        true
    }

    // ========================================================================
    // Multi-Passenger WARNO Transport Embark / Disembark Helpers
    // ========================================================================

    /// Board foot infantry squad `inf` into friendly transport `trans` (`IFV` cap 1, `APC` cap 2).
    pub fn embark_unit(&mut self, inf: usize, trans: usize) -> bool {
        if inf >= MAX_UNITS || trans >= MAX_UNITS || inf == trans {
            return false;
        }
        if self.u_active[inf] == 0 || self.u_active[trans] == 0 {
            return false;
        }
        if self.u_team[inf] != self.u_team[trans] {
            return false;
        }
        if UNIT_DEFS[self.u_type[inf] as usize].move_class != MOVE_INFANTRY {
            return false;
        }
        if self.u_state[inf] == STATE_EMBARKED || self.u_state[inf] == STATE_JUMPING {
            return false;
        }
        if self.u_state[trans] == STATE_EMBARKED {
            return false;
        }
        let cap = UNIT_DEFS[self.u_type[trans] as usize].transport_cap;
        if cap == 0 || self.u_passenger_cnt[trans] >= cap {
            return false;
        }

        // Cleanly vacate any garrisoned building before boarding
        if self.u_garrison_bldg[inf] >= 0 {
            let tx = self.u_x[trans];
            let ty = self.u_y[trans];
            self.evacuate_unit_from_building(inf, tx, ty);
        }

        self.u_loaded_in[inf] = trans as i16;
        if self.u_passenger[trans] < 0 {
            self.u_passenger[trans] = inf as i16;
        }
        self.u_passenger_cnt[trans] = self.u_passenger_cnt[trans].saturating_add(1);
        self.u_state[inf] = STATE_EMBARKED;
        self.u_load_target[inf] = -1;
        self.u_target_unit[inf] = -1;
        self.u_target_bldg[inf] = BLDG_NONE;
        self.u_order_flags[inf] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE);
        self.u_x[inf] = self.u_x[trans];
        self.u_y[inf] = self.u_y[trans];
        self.u_prev_x[inf] = self.u_x[trans];
        self.u_prev_y[inf] = self.u_y[trans];
        self.u_target_x[inf] = self.u_x[trans];
        self.u_target_y[inf] = self.u_y[trans];
        self.u_vx[inf] = 0;
        self.u_vy[inf] = 0;
        true
    }

    /// Disembark ALL embarked passengers from transport `trans` onto obstacle-safe ground offsets
    /// around `trans` — or directly garrison into `auto_garrison_bldg` if valid & has room!
    pub fn disembark_all(&mut self, trans: usize, auto_garrison_bldg: i16) -> usize {
        if trans >= MAX_UNITS {
            return 0;
        }

        let mut passengers: Vec<usize> = Vec::with_capacity(4);
        for u in 0..MAX_UNITS {
            if self.u_active[u] != 0 && self.u_loaded_in[u] == trans as i16 {
                passengers.push(u);
            }
        }

        self.u_passenger[trans] = -1;
        self.u_passenger_cnt[trans] = 0;
        self.u_unload_bldg[trans] = -1;
        self.u_order_flags[trans] &= !FLAG_UNLOAD_AT_DEST;

        if passengers.is_empty() {
            return 0;
        }

        let b_opt = if auto_garrison_bldg >= 0
            && (auto_garrison_bldg as usize) < MAX_BUILDINGS
            && self.b_active[auto_garrison_bldg as usize] != 0
        {
            Some(auto_garrison_bldg as usize)
        } else {
            None
        };

        let cx_px = self.u_x[trans] >> FP_SHIFT;
        let cy_px = self.u_y[trans] >> FP_SHIFT;
        let heading = self.u_heading[trans];
        let rear_ang = (heading + 128) & 255;
        let bx = cos_256(rear_ang) as i32;
        let by = sin_256(rear_ang) as i32;
        let rx = -by;
        let ry = bx;

        let base_tx = (cx_px / TILE_PX).clamp(1, MAP_W as i32 - 2);
        let base_ty = (cy_px / TILE_PX).clamp(1, MAP_H as i32 - 2);
        let trans_elev = self.tile_elev[(base_ty as usize) * MAP_W + (base_tx as usize)];

        let mut used_pts: Vec<(i32, i32)> = Vec::with_capacity(passengers.len());
        let mut count = 0usize;
        let total_pass = passengers.len();

        for (k, p) in passengers.into_iter().enumerate() {
            self.u_loaded_in[p] = -1;
            self.u_load_target[p] = -1;
            self.u_state[p] = STATE_IDLE;
            self.u_target_unit[p] = -1;
            self.u_target_bldg[p] = BLDG_NONE;
            self.u_order_flags[p] &= !(FLAG_ATTACK_BLDG | FLAG_REVERSE);
            self.u_vx[p] = 0;
            self.u_vy[p] = 0;

            if let Some(b) = b_opt
                && UNIT_DEFS[self.u_type[p] as usize].can_garrison
                && self.garrison_unit_into_building(p, b)
            {
                count += 1;
                continue;
            }

            let candidates: &[(i32, i32)] = if total_pass == 1 {
                &[(14, 0), (14, 14), (14, -14), (0, 16), (0, -16), (-14, 0), (0, 0)]
            } else if (k & 1) == 0 {
                &[(16, -12), (16, 12), (0, -18), (0, 18), (22, 0), (-14, -12), (0, 0)]
            } else {
                &[(16, 12), (16, -12), (0, 18), (0, -18), (22, 12), (-14, 12), (0, 0)]
            };

            let mut chosen: Option<(i32, i32)> = None;
            for &(back_px, side_px) in candidates {
                let px = (cx_px + ((bx * back_px + rx * side_px) >> 8))
                    .clamp(TILE_PX + 4, WORLD_W_PX - TILE_PX - 4);
                let py = (cy_px + ((by * back_px + ry * side_px) >> 8))
                    .clamp(TILE_PX + 4, WORLD_H_PX - TILE_PX - 4);
                let tx = (px / TILE_PX).clamp(1, MAP_W as i32 - 2) as usize;
                let ty = (py / TILE_PX).clamp(1, MAP_H as i32 - 2) as usize;
                let idx = ty * MAP_W + tx;
                if TERRAIN_PROPS[self.tile_type[idx] as usize].blocks_inf {
                    continue;
                }
                if (self.tile_elev[idx] as i32 - trans_elev as i32).abs() > 1 {
                    continue;
                }
                let sep_ok = used_pts.iter().all(|&(ux, uy)| {
                    let dx = px - ux;
                    let dy = py - uy;
                    dx * dx + dy * dy >= 14 * 14
                });
                if sep_ok {
                    chosen = Some((px, py));
                    break;
                }
            }

            // Fallback radial tile scan if rear/flank offsets were all obstructed
            if chosen.is_none() {
                'ring_search: for r in 0..=4i32 {
                    for dy in -r..=r {
                        for dx in -r..=r {
                            if r > 0 && dx.abs() != r && dy.abs() != r {
                                continue;
                            }
                            let tx = (base_tx + dx).clamp(1, MAP_W as i32 - 2);
                            let ty = (base_ty + dy).clamp(1, MAP_H as i32 - 2);
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            if TERRAIN_PROPS[self.tile_type[idx] as usize].blocks_inf {
                                continue;
                            }
                            let px = tx * TILE_PX + 8;
                            let py = ty * TILE_PX + 8;
                            let sep_ok = used_pts.iter().all(|&(ux, uy)| {
                                let ddx = px - ux;
                                let ddy = py - uy;
                                ddx * ddx + ddy * ddy >= 14 * 14
                            });
                            if sep_ok {
                                chosen = Some((px, py));
                                break 'ring_search;
                            }
                        }
                    }
                }
            }

            let (px, py) = chosen.unwrap_or((cx_px, cy_px));
            let px_fp = px << FP_SHIFT;
            let py_fp = py << FP_SHIFT;
            self.u_x[p] = px_fp;
            self.u_y[p] = py_fp;
            self.u_prev_x[p] = px_fp;
            self.u_prev_y[p] = py_fp;
            self.u_target_x[p] = px_fp;
            self.u_target_y[p] = py_fp;
            self.u_heading[p] = heading;
            self.u_turret_heading[p] = heading;
            used_pts.push((px, py));
            count += 1;
        }
        count
    }

    pub fn reset(&mut self, seed: u32, map_id: i32) {
        unsafe {
            std::ptr::write_bytes(self as *mut SimState as *mut u8, 0, STATE_BYTE_SIZE);
        }
        self.seed_prng(seed);
        self.next_uid = 1;
        self.map_id = map_id.rem_euclid(NUM_MAPS as i32);
        self.phase = PHASE_BATTLE;
        self.req = [320, 320];
        self.sec_owner = [-1; NUM_SECTORS];
        self.sec_cap = [0; NUM_SECTORS];
        self.sec_contested = [0; NUM_SECTORS];
        self.sec_force_blue = [0; NUM_SECTORS];
        self.sec_force_red = [0; NUM_SECTORS];
        self.sec_fort_bonus = [0; NUM_SECTORS];
        self.sec_encircled = [-1; NUM_SECTORS];
        self.aoc_pct = [0, 0];
        self.winner = -1;
        self.terrain_ver = 1;
        self.deploy_ai_done = 0;
        self.deploy_pace_ticks = 0;
        self.deploy_ai_cursor = [0, 0];
        self.deploy_ai_steps = [0, 0];
        self.deploy_ai_stage = [0, 0];
        self.deploy_ai_bought = [0, 0];
        self.ai_difficulty = AI_DIFF_MEDIUM as i32;
        self.ai_strategy = [AI_STRAT_AUTO, AI_STRAT_AUTO];
        self.ai_axis = [AI_AXIS_AUTO, AI_AXIS_AUTO];
        self.ai_dyn_strat = [0, 0];
        self.ai_dyn_axis = [0, 0];
        self.ai_deploy_plan = [AI_DEPLOY_AUTO, AI_DEPLOY_AUTO];
        self.ai_dyn_deploy = [0, 0];
        self.team_faction = [FACTION_AEGIS as i32, FACTION_FERRUM as i32];
        self.deck_card_cnt = [0, 0];
        self.deck_trn[0].fill(NO_TRANSPORT);
        self.deck_trn[1].fill(NO_TRANSPORT);
        self.deck_platoon[0].fill(NO_PLATOON);
        self.deck_platoon[1].fill(NO_PLATOON);
        self.platoon_form[0].fill(FORM_PRESERVE);
        self.platoon_form[1].fill(FORM_PRESERVE);
        self.u_platoon.fill(NO_PLATOON);
        self.u_stealth_mode.fill(0);
        self.apply_deck(0, &crate::engine::deck::ArmyDeck::starter_deck(FACTION_AEGIS));
        self.apply_deck(1, &crate::engine::deck::ArmyDeck::starter_deck(FACTION_FERRUM));
        self.tile_zone.fill(-1);
        self.tile_zone_ring.fill(-1);
        self.tile_bldg.fill(BLDG_NONE);
        self.aoc_val.fill(0);
        self.b_team.fill(-1);
        self.u_target_unit.fill(-1);
        self.u_last_target.fill(-1);
        self.u_target_bldg.fill(BLDG_NONE);
        self.u_garrison_bldg.fill(-1);
        self.u_passenger.fill(-1);
        self.u_loaded_in.fill(-1);
        self.u_load_target.fill(-1);
        self.u_unload_bldg.fill(-1);
        self.p_target_unit.fill(-1);
        self.p_target_bldg.fill(-1);
        self.w_orig_tile.fill(0xFF);
        build_map(self);
    }

    #[inline]
    pub fn team_faction_id(&self, team: u8) -> u8 {
        let raw = self.team_faction[(team as usize) & 1];
        if raw >= 0 && (raw as usize) < NUM_LAUNCH_FACTIONS {
            raw as u8
        } else {
            FACTION_AEGIS
        }
    }

    pub fn apply_deck(&mut self, team: u8, deck: &crate::engine::deck::ArmyDeck) {
        let t = (team as usize) & 1;
        let fac = if (deck.faction as usize) < NUM_LAUNCH_FACTIONS {
            deck.faction
        } else {
            FACTION_AEGIS
        };
        self.team_faction[t] = fac as i32;
        self.deck_unit[t].fill(0);
        self.deck_trn[t].fill(NO_TRANSPORT);
        self.deck_vet[t].fill(0);
        self.deck_rem[t].fill(0);
        self.deck_max[t].fill(0);
        self.deck_platoon[t].fill(NO_PLATOON);
        for p in 0..MAX_PLATOONS {
            self.platoon_form[t][p] = deck.platoons[p].formation.min(FORM_SPREAD);
        }
        let n = deck.cards.len().min(MAX_DECK_CARDS);
        self.deck_card_cnt[t] = n as i32;
        for (slot, c) in deck.cards.iter().take(n).enumerate() {
            let ut = if (c.unit_type as usize) < NUM_UNIT_TYPES { c.unit_type } else { 0 };
            let vet = c.vet.min(3);
            let avail = UNIT_DEFS[ut as usize].avail_by_vet[vet as usize].max(1);
            self.deck_unit[t][slot] = ut;
            self.deck_trn[t][slot] = c.transport_type;
            self.deck_vet[t][slot] = vet;
            self.deck_rem[t][slot] = avail;
            self.deck_max[t][slot] = avail;
            self.deck_platoon[t][slot] = if (c.platoon as usize) < MAX_PLATOONS { c.platoon } else { NO_PLATOON };
        }
    }

    pub fn spawn_unit(&mut self, team: u8, unit_type: u8, x_fp: i32, y_fp: i32, vet: u8) -> i16 {
        let unit_type = if (unit_type as usize) < NUM_UNIT_TYPES { unit_type } else { 0 };
        let def = &UNIT_DEFS[unit_type as usize];
        let fac_idx = self.team_faction_id(team) as usize;
        let fac = &FACTIONS[fac_idx.min(FACTIONS.len() - 1)];
        let eff_vet = if (def.traits & TRAIT_SPECIAL_FORCES) != 0 {
            vet.clamp(2, 3)
        } else {
            vet.min(3)
        };
        let max_hp = if def.front_armor > 0 {
            (((def.hp as i32) * fac.armor_hp_pct) / 100) as i16
        } else {
            def.hp
        };

        // Never drop a non-air unit inside a solid building, wall, or deep water: snap cleanly to nearest passable ground!
        let (mut sx_fp, mut sy_fp) = (
            x_fp.clamp(TILE_FP, WORLD_W_FP - TILE_FP),
            y_fp.clamp(TILE_FP, WORLD_H_FP - TILE_FP),
        );
        if !def.is_air {
            let nav_mc = crate::engine::pathfinding::unit_nav_move_class(unit_type);
            let tx = ((sx_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
            let ty = ((sy_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
            let b = self.tile_bldg[ty * MAP_W + tx];
            if b != BLDG_NONE && (b as usize) < MAX_BUILDINGS && self.b_active[b as usize] != 0 {
                let (px, py) = self.nearest_building_perimeter_fp(b as usize, sx_fp, sy_fp, def.move_class);
                sx_fp = px;
                sy_fp = py;
            }
            let tx2 = (sx_fp >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1);
            let ty2 = (sy_fp >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1);
            let tt2 = self.tile_type[(ty2 as usize) * MAP_W + (tx2 as usize)];
            let blocked = !crate::engine::pathfinding::is_tile_passable(nav_mc, tt2);
            if blocked {
                'find_dry: for r in 1..=14i32 {
                    for dy in -r..=r {
                        for dx in -r..=r {
                            if dx.abs() != r && dy.abs() != r { continue; }
                            let nx = (tx2 + dx).clamp(2, MAP_W as i32 - 3) as usize;
                            let ny = (ty2 + dy).clamp(2, MAP_H as i32 - 3) as usize;
                            let ntt = self.tile_type[ny * MAP_W + nx];
                            if crate::engine::pathfinding::is_tile_passable(nav_mc, ntt) {
                                sx_fp = ((nx as i32) * TILE_PX + 8) << FP_SHIFT;
                                sy_fp = ((ny as i32) * TILE_PX + 8) << FP_SHIFT;
                                break 'find_dry;
                            }
                        }
                    }
                }
            }
        }

        for i in 0..MAX_UNITS {
            if self.u_active[i] == 0 {
                self.u_active[i] = 1;
                self.u_team[i] = team;
                self.u_type[i] = unit_type;
                self.u_vet[i] = eff_vet;
                self.u_state[i] = STATE_IDLE;
                self.u_spotted[i] = 1 << team;
                self.u_era[i] = def.era;
                self.u_successive[i] = 0;
                self.u_order_flags[i] = 0;
                self.u_passenger_cnt[i] = 0;
                self.u_target_bldg[i] = BLDG_NONE;
                self.u_garrison_slot[i] = 0;
                self.u_stall_ticks[i] = 0;
                self.u_radar_off[i] = 0;
                self.u_sub_depth[i] = 0;
                self.u_fire_pos_active[i] = 0;
                self.u_cb_ping_ttl[i] = 0;
                self.u_platoon[i] = NO_PLATOON;
                self.u_stealth_mode[i] = 0;
                self.u_garrison_bldg[i] = -1;
                self.u_passenger[i] = -1;
                self.u_loaded_in[i] = -1;
                self.u_load_target[i] = -1;
                self.u_unload_bldg[i] = -1;
                let h = if team == 0 { 0 } else { 128 };
                self.u_heading[i] = h;
                self.u_turret_heading[i] = h;
                self.u_hp[i] = max_hp;
                self.u_max_hp[i] = max_hp;
                self.u_stress[i] = 0;
                self.u_ammo[i] = def.ammo;
                self.u_energy[i] = 1000;
                self.u_aim_timer[i] = 0;
                self.u_reload_timer[i] = 0;
                self.u_special_cd[i] = 0;
                self.u_act_cd[i] = [0; MAX_ACTION_SLOTS];
                self.u_action_timer[i] = 0;
                self.u_action_total[i] = 0;
                self.u_noise_timer[i] = 0;
                self.u_target_unit[i] = -1;
                self.u_last_target[i] = -1;
                self.u_x[i] = sx_fp;
                self.u_y[i] = sy_fp;
                self.u_prev_x[i] = sx_fp;
                self.u_prev_y[i] = sy_fp;
                self.u_vx[i] = 0;
                self.u_vy[i] = 0;
                self.u_target_x[i] = sx_fp;
                self.u_target_y[i] = sy_fp;
                self.u_jump_start_x[i] = sx_fp;
                self.u_jump_start_y[i] = sy_fp;
                self.u_fire_pos_x[i] = sx_fp;
                self.u_fire_pos_y[i] = sy_fp;
                self.unit_alive += 1;
                return i as i16;
            }
        }
        -1
    }

    /// Mode 0 = Guided Mission ("Operation Fulda Sprawl"), 1 = Conquest Skirmish (with Deploy Phase!),
    /// Mode 2 = Auto-Demo AI vs AI, 3 = Mega-Battle (300+ units)
    pub fn spawn_scenario(&mut self, mode: i32) {
        self.scenario_mode = mode;
        self.blue_ai = if mode == 2 || mode == 3 { 1 } else { 0 };
        self.obj_flags = 0;
        let t = TILE_FP;

        if mode == 0 {
            self.phase = PHASE_BATTLE;
            self.req = [420, 220];
            // Blue AEGIS Combined-Arms Task Force staged along Fulda Sprawl 240x240 West Approaches & Kestrel Ridge!
            self.spawn_unit(0, UTYPE_COMMAND,  42 * t, 134 * t, 2); // 0 (Alpha Home CV)
            self.spawn_unit(0, UTYPE_SUPPLY,   48 * t, 131 * t, 1); // 1 (Supply Rig on Alpha Highway)
            self.spawn_unit(0, UTYPE_BREACHER, 82 * t, 118 * t, 2); // 2
            let embarked = self.spawn_unit(0, UTYPE_BREACHER, 76 * t, 96 * t, 1); // 3 (inside IFV #9!)
            self.spawn_unit(0, UTYPE_JETPACK,  94 * t, 114 * t, 2); // 4 (ready to vault river/wall!)
            self.spawn_unit(0, UTYPE_PHASE,    96 * t, 128 * t, 2); // 5 (ready to phase-flank Strider!)
            self.spawn_unit(0, UTYPE_SNIPER,   86 * t, 54 * t, 2);  // 6 (on NW Kestrel Crag Ridge!)
            self.spawn_unit(0, UTYPE_DRONE,    96 * t, 122 * t, 1); // 7 (Kestrel UAV forward recon!)
            self.spawn_unit(0, UTYPE_JAMMER,   82 * t, 126 * t, 1); // 8
            let ifv = self.spawn_unit(0, UTYPE_IFV, 76 * t, 96 * t, 1); // 9 (6x6 IFV w/ Breacher!)
            self.spawn_unit(0, UTYPE_IFV,      80 * t, 188 * t, 1); // 10 (South Riverbend Hover-IFV!)
            self.spawn_unit(0, UTYPE_WALKER,   84 * t, 122 * t, 2); // 11 (Vanguard Strider approaching river bridge!)
            self.spawn_unit(0, UTYPE_COMMAND,  78 * t, 124 * t, 2); // 12 (Forward Assault CV for Bravo +2!)

            if ifv >= 0 && embarked >= 0 {
                self.embark_unit(embarked as usize, ifv as usize);
            }

            // Red IRON Syndicate entrenched across East-Bank Bravo City, Kestrel Summit, Blackwood & Charlie!
            let rb1 = self.spawn_unit(1, UTYPE_BREACHER, 118 * t, 116 * t, 1);
            let rb2 = self.spawn_unit(1, UTYPE_BREACHER, 120 * t, 130 * t, 1);
            self.spawn_unit(1, UTYPE_WALKER,   126 * t, 122 * t, 1);
            let rsnp = self.spawn_unit(1, UTYPE_SNIPER, 112 * t, 46 * t, 1); // High ground on Kestrel Summit!
            self.spawn_unit(1, UTYPE_DRONE,    132 * t, 120 * t, 1);
            self.spawn_unit(1, UTYPE_JAMMER,   130 * t, 128 * t, 1);
            self.spawn_unit(1, UTYPE_JETPACK,  122 * t, 52 * t, 1);
            self.spawn_unit(1, UTYPE_PHASE,    134 * t, 132 * t, 1);
            self.spawn_unit(1, UTYPE_IFV,      146 * t, 192 * t, 1);
            self.spawn_unit(1, UTYPE_WALKER,   168 * t, 186 * t, 1);
            self.spawn_unit(1, UTYPE_COMMAND,  128 * t, 122 * t, 2); // Contesting Bravo +2!
            self.spawn_unit(1, UTYPE_COMMAND,  198 * t, 108 * t, 2); // Holding Charlie Home!
            self.spawn_unit(1, UTYPE_SUPPLY,   192 * t, 108 * t, 1);

            // Pre-garrison Red Breachers in nearest tall Bravo City spires & Red Sniper in Kestrel Ridge Relay!
            let garrison_nearest = |st: &mut SimState, u_id: i16, wx_t: i32, wy_t: i32| {
                if u_id < 0 { return; }
                let mut best_b: Option<usize> = None;
                let mut best_d = i32::MAX;
                let nb = (st.bldg_count as usize).min(MAX_BUILDINGS);
                for b in 0..nb {
                    if st.b_active[b] == 0 || st.b_occ_cnt[b] >= st.b_cap[b] { continue; }
                    let (bcx, bcy) = st.building_center_px(b);
                    let dx = (bcx / TILE_PX) - wx_t;
                    let dy = (bcy / TILE_PX) - wy_t;
                    let d2 = dx * dx + dy * dy;
                    if d2 < best_d && d2 <= 18 * 18 {
                        best_d = d2;
                        best_b = Some(b);
                    }
                }
                if let Some(b) = best_b {
                    st.garrison_unit_into_building(u_id as usize, b);
                }
            };
            garrison_nearest(self, rb1, 129, 114);
            garrison_nearest(self, rb2, 130, 129);
            garrison_nearest(self, rsnp, 109, 42);
            return;
        }

        // Conquest Skirmish (mode == 1) starts in WARNO Pre-Game DEPLOY PHASE with 650 extra REQ!
        if mode == 1 {
            self.phase = PHASE_DEPLOY;
            self.req = [650, 650];
        } else {
            self.phase = PHASE_BATTLE;
            self.req = [480, 480];
        }

        // Dynamic 3-lane strategic battlegroups scaled to active map's 240x240 asymmetric sectors!
        let spec = self.map_spec();
        let a_sec = spec.sectors[0];
        let c_sec = spec.sectors[4];
        let b_e = spec.blue_entry;
        let r_e = spec.red_entry;
        if self.deck_card_cnt[0] > 0 {
            self.spawn_deck_starting_force(0, mode);
        } else {
            let blue = [
                // Home & Center Core (Main Deploy Belt around Alpha & Entry Highways)
                (UTYPE_COMMAND, a_sec.x_tiles, a_sec.y_tiles, 2),
                (UTYPE_COMMAND, a_sec.x_tiles + 6, a_sec.y_tiles + 4, 1),
                (UTYPE_SUPPLY,  a_sec.x_tiles - 5, a_sec.y_tiles - 2, 1),
                (UTYPE_WALKER,  a_sec.x_tiles + 8, a_sec.y_tiles, 2),
                (UTYPE_WALKER,  46, b_e[2].1, 1),
                (UTYPE_IFV,     48, b_e[0].1, 1),
                (UTYPE_IFV,     48, b_e[2].1 - 3, 1),
                (UTYPE_BREACHER, a_sec.x_tiles + 7, a_sec.y_tiles + 5, 1),
                (UTYPE_BREACHER, 50, b_e[2].1 + 2, 1),
                (UTYPE_JAMMER,   a_sec.x_tiles + 9, a_sec.y_tiles + 1, 1),
                // Recon Forward Belt (~36% depth = x~82) & Deep Infiltration Belt (~43% depth = x~98)
                (UTYPE_DRONE,   82, b_e[1].1, 1),
                (UTYPE_SNIPER,  82, b_e[0].1 + 4, 2),
                (UTYPE_JETPACK, 96, b_e[0].1 + 8, 2),
                (UTYPE_PHASE,   96, b_e[1].1 + 8, 2),
            ];
            for (ut, x, y, v) in blue {
                self.spawn_unit(0, ut, x * t, y * t, v);
            }
            let b_apc1 = self.spawn_unit(0, UTYPE_APC, (a_sec.x_tiles + 6) * t, (a_sec.y_tiles - 5) * t, 1);
            let b_pass1 = self.spawn_unit(0, UTYPE_BREACHER, (a_sec.x_tiles + 6) * t, (a_sec.y_tiles - 5) * t, 1);
            let b_pass2 = self.spawn_unit(0, UTYPE_BREACHER, (a_sec.x_tiles + 6) * t, (a_sec.y_tiles - 5) * t, 1);
            if b_apc1 >= 0 && (mode == 1 || mode == 2) {
                if b_pass1 >= 0 { self.embark_unit(b_pass1 as usize, b_apc1 as usize); }
                if b_pass2 >= 0 { self.embark_unit(b_pass2 as usize, b_apc1 as usize); }
            }
            self.spawn_unit(0, UTYPE_APC, 47 * t, (b_e[2].1 + 4) * t, 1);
        }

        if self.deck_card_cnt[1] > 0 {
            self.spawn_deck_starting_force(1, mode);
        } else {
            let red = [
                (UTYPE_COMMAND, c_sec.x_tiles, c_sec.y_tiles, 2),
                (UTYPE_COMMAND, c_sec.x_tiles - 6, c_sec.y_tiles - 4, 1),
                (UTYPE_SUPPLY,  c_sec.x_tiles + 5, c_sec.y_tiles + 2, 1),
                (UTYPE_WALKER,  c_sec.x_tiles - 8, c_sec.y_tiles, 2),
                (UTYPE_WALKER,  192, r_e[2].1, 1),
                (UTYPE_IFV,     190, r_e[0].1, 1),
                (UTYPE_IFV,     190, r_e[2].1 + 3, 1),
                (UTYPE_BREACHER, c_sec.x_tiles - 7, c_sec.y_tiles + 5, 1),
                (UTYPE_BREACHER, 188, r_e[2].1 - 2, 1),
                (UTYPE_JAMMER,   c_sec.x_tiles - 9, c_sec.y_tiles - 1, 1),
                // Red Forward Deployed Recon & Infiltrators
                (UTYPE_DRONE,   156, r_e[1].1, 1),
                (UTYPE_SNIPER,  156, r_e[0].1 + 4, 2),
                (UTYPE_JETPACK, 142, r_e[0].1 + 8, 2),
                (UTYPE_PHASE,   142, r_e[1].1 + 8, 2),
            ];
            for (ut, x, y, v) in red {
                self.spawn_unit(1, ut, x * t, y * t, v);
            }
            let r_apc1 = self.spawn_unit(1, UTYPE_APC, (c_sec.x_tiles - 6) * t, (c_sec.y_tiles - 5) * t, 1);
            let r_pass1 = self.spawn_unit(1, UTYPE_BREACHER, (c_sec.x_tiles - 6) * t, (c_sec.y_tiles - 5) * t, 1);
            let r_pass2 = self.spawn_unit(1, UTYPE_BREACHER, (c_sec.x_tiles - 6) * t, (c_sec.y_tiles - 5) * t, 1);
            if r_apc1 >= 0 && (mode == 1 || mode == 2) {
                if r_pass1 >= 0 { self.embark_unit(r_pass1 as usize, r_apc1 as usize); }
                if r_pass2 >= 0 { self.embark_unit(r_pass2 as usize, r_apc1 as usize); }
            }
            self.spawn_unit(1, UTYPE_APC, 191 * t, (r_e[2].1 - 4) * t, 1);
        }
    }

    /// Spawn a balanced ~17-19 unit faction-authentic starting battlegroup directly from `team`'s loaded deck!
    fn spawn_deck_starting_force(&mut self, team: u8, mode: i32) {
        let t_idx = (team as usize) & 1;
        let card_cnt = (self.deck_card_cnt[t_idx].max(0) as usize).min(MAX_DECK_CARDS);
        if card_cnt == 0 {
            return;
        }
        let spec = self.map_spec();
        let home_sec = if team == 0 { spec.sectors[0] } else { spec.sectors[4] };
        let entries = if team == 0 { spec.blue_entry } else { spec.red_entry };
        let dir: i32 = if team == 0 { 1 } else { -1 };
        let front_tx: i32 = if team == 0 { 47 } else { 191 };
        let recon_tx: i32 = if team == 0 { 82 } else { 156 };
        let infil_tx: i32 = if team == 0 { 96 } else { 142 };
        let t = TILE_FP;

        let find_slot = |st: &SimState, skip_ut: Option<u8>, pred: &dyn Fn(&UnitDef, u8) -> bool| -> Option<usize> {
            for slot in 0..card_cnt {
                let ut = st.deck_unit[t_idx][slot];
                if (ut as usize) >= NUM_UNIT_TYPES { continue; }
                if skip_ut == Some(ut) { continue; }
                let trn = st.deck_trn[t_idx][slot];
                if pred(&UNIT_DEFS[ut as usize], trn) {
                    return Some(slot);
                }
            }
            None
        };

        let stamp_platoon = |st: &mut SimState, uid: i16, slot_opt: Option<usize>| {
            if uid >= 0 {
                let plt = slot_opt
                    .map(|s| st.deck_platoon[t_idx][s])
                    .unwrap_or(NO_PLATOON);
                st.u_platoon[uid as usize] = plt;
            }
        };

        // 1. Two Command Units (Home CV right inside Home sector + Forward Assault CV!)
        let fac_cmd_fallback = match self.team_faction_id(team) {
            FACTION_FERRUM => 31u8,
            FACTION_CHIMERA => 62u8,
            _ => UTYPE_COMMAND,
        };
        let cmd1_slot = find_slot(self, None, &|d, _| d.is_command);
        let cmd1_ut = cmd1_slot.map(|s| self.deck_unit[t_idx][s]).unwrap_or(fac_cmd_fallback);
        let cmd1_vet = cmd1_slot.map(|s| self.deck_vet[t_idx][s].max(1)).unwrap_or(2);
        let id = self.spawn_unit(team, cmd1_ut, home_sec.x_tiles * t, home_sec.y_tiles * t, cmd1_vet);
        stamp_platoon(self, id, cmd1_slot);

        let cmd2_slot = find_slot(self, Some(cmd1_ut), &|d, _| d.is_command && !d.can_garrison && d.speed_fp >= 390)
            .or_else(|| find_slot(self, Some(cmd1_ut), &|d, _| d.is_command))
            .or(cmd1_slot);
        let cmd2_ut = cmd2_slot.map(|s| self.deck_unit[t_idx][s]).unwrap_or(cmd1_ut);
        let cmd2_vet = cmd2_slot.map(|s| self.deck_vet[t_idx][s]).unwrap_or(1);
        let id = self.spawn_unit(team, cmd2_ut, (home_sec.x_tiles + dir * 6) * t, (home_sec.y_tiles - 4) * t, cmd2_vet);
        stamp_platoon(self, id, cmd2_slot);

        // 2. Logistics: 1 Supply Rig (+ 1 Salvage Crane if faction deck carries `TRAIT_SALVAGE`!)
        let sup_slot = find_slot(self, None, &|d, _| d.is_supply && (d.traits & TRAIT_SALVAGE) == 0)
            .or_else(|| find_slot(self, None, &|d, _| d.is_supply));
        if let Some(s) = sup_slot {
            let id = self.spawn_unit(team, self.deck_unit[t_idx][s], (home_sec.x_tiles - dir * 5) * t, (home_sec.y_tiles + 2) * t, self.deck_vet[t_idx][s]);
            stamp_platoon(self, id, Some(s));
        }
        if let Some(s) = find_slot(self, sup_slot.map(|x| self.deck_unit[t_idx][x]), &|d, _| (d.traits & TRAIT_SALVAGE) != 0) {
            let id = self.spawn_unit(team, self.deck_unit[t_idx][s], (home_sec.x_tiles - dir * 3) * t, (home_sec.y_tiles + 6) * t, self.deck_vet[t_idx][s]);
            stamp_platoon(self, id, Some(s));
        }

        // 3. Heavy Armor (2 distinct armor units across Center & South lanes)
        let arm1 = find_slot(self, None, &|d, _| d.tab == TAB_ARM);
        if let Some(s) = arm1 {
            let ut1 = self.deck_unit[t_idx][s];
            let id = self.spawn_unit(team, ut1, (home_sec.x_tiles + dir * 8) * t, home_sec.y_tiles * t, self.deck_vet[t_idx][s].max(1));
            stamp_platoon(self, id, Some(s));
            let arm2 = find_slot(self, Some(ut1), &|d, _| d.tab == TAB_ARM).or(arm1);
            if let Some(s2) = arm2 {
                let id2 = self.spawn_unit(team, self.deck_unit[t_idx][s2], front_tx * t, entries[2].1 * t, self.deck_vet[t_idx][s2]);
                stamp_platoon(self, id2, Some(s2));
            }
        }

        // 4. AA / EW Umbrella + Indirect Artillery
        if let Some(s) = find_slot(self, None, &|d, _| d.tab == TAB_AA && !d.is_jammer)
            .or_else(|| find_slot(self, None, &|d, _| d.tab == TAB_AA))
        {
            let id = self.spawn_unit(team, self.deck_unit[t_idx][s], (home_sec.x_tiles + dir * 9) * t, (home_sec.y_tiles - 1) * t, self.deck_vet[t_idx][s]);
            stamp_platoon(self, id, Some(s));
        }
        if let Some(s) = find_slot(self, None, &|d, _| d.is_jammer && !d.is_air) {
            let id = self.spawn_unit(team, self.deck_unit[t_idx][s], (home_sec.x_tiles + dir * 7) * t, (home_sec.y_tiles + 4) * t, self.deck_vet[t_idx][s]);
            stamp_platoon(self, id, Some(s));
        }
        if let Some(s) = find_slot(self, None, &|d, _| (d.traits & TRAIT_INDIRECT_ARTY) != 0 && (d.traits & TRAIT_SMOKE_ARTY) == 0)
            .or_else(|| find_slot(self, None, &|d, _| d.tab == TAB_ART))
        {
            let id = self.spawn_unit(team, self.deck_unit[t_idx][s], (home_sec.x_tiles - dir * 7) * t, (home_sec.y_tiles - 5) * t, self.deck_vet[t_idx][s]);
            stamp_platoon(self, id, Some(s));
        }

        // 5. Foot Infantry Core (Overseer first if present, plus 2 line/assault squads!)
        let mut inf1_ut: Option<u8> = None;
        if let Some(s) = find_slot(self, None, &|d, _| (d.traits & TRAIT_OVERSEER) != 0 && !d.is_command)
            .or_else(|| find_slot(self, None, &|d, _| d.tab == TAB_INF && d.can_garrison))
        {
            let ut = self.deck_unit[t_idx][s];
            inf1_ut = Some(ut);
            let id = self.spawn_unit(team, ut, (home_sec.x_tiles + dir * 7) * t, (home_sec.y_tiles + 5) * t, self.deck_vet[t_idx][s]);
            stamp_platoon(self, id, Some(s));
        }
        if let Some(s) = find_slot(self, inf1_ut, &|d, _| d.tab == TAB_INF && d.can_garrison)
            .or_else(|| find_slot(self, None, &|d, _| d.tab == TAB_INF && d.can_garrison))
        {
            let id = self.spawn_unit(team, self.deck_unit[t_idx][s], (front_tx - dir * 3) * t, (entries[2].1 - 2) * t, self.deck_vet[t_idx][s]);
            stamp_platoon(self, id, Some(s));
        }

        // 6. Paired Loaded Transports (Center APC/Transport loaded to capacity + North/South IFV/Transport!)
        let trn1_slot = find_slot(self, None, &|d, trn| {
            d.can_garrison
                && trn != NO_TRANSPORT
                && (trn as usize) < NUM_UNIT_TYPES
                && UNIT_DEFS[trn as usize].transport_cap >= 2
        })
        .or_else(|| {
            find_slot(self, None, &|d, trn| {
                d.can_garrison
                    && trn != NO_TRANSPORT
                    && (trn as usize) < NUM_UNIT_TYPES
                    && UNIT_DEFS[trn as usize].transport_cap > 0
            })
        });

        let mut trn1_type: Option<u8> = None;
        if let Some(s) = trn1_slot {
            let ut = self.deck_unit[t_idx][s];
            let trn = self.deck_trn[t_idx][s];
            let vet = self.deck_vet[t_idx][s];
            trn1_type = Some(trn);
            let tx = (home_sec.x_tiles + dir * 6) * t;
            let ty = (home_sec.y_tiles - 5) * t;
            let tid = self.spawn_unit(team, trn, tx, ty, vet);
            stamp_platoon(self, tid, Some(s));
            let cap = UNIT_DEFS[trn as usize].transport_cap.min(2);
            for _ in 0..cap {
                let pid = self.spawn_unit(team, ut, tx, ty, vet);
                stamp_platoon(self, pid, Some(s));
                if tid >= 0 && pid >= 0 && (mode == 1 || mode == 2 || mode == 4) {
                    self.embark_unit(pid as usize, tid as usize);
                }
            }
            // Extra empty/reserve carrier on South lane ready for deploy AI!
            let id_res = self.spawn_unit(team, trn, front_tx * t, (entries[2].1 + 4) * t, vet);
            stamp_platoon(self, id_res, Some(s));
        }

        let trn2_slot = find_slot(self, None, &|d, trn| {
            d.can_garrison
                && trn != NO_TRANSPORT
                && (trn as usize) < NUM_UNIT_TYPES
                && Some(trn) != trn1_type
                && UNIT_DEFS[trn as usize].transport_cap > 0
        });
        if let Some(s) = trn2_slot {
            let ut = self.deck_unit[t_idx][s];
            let trn = self.deck_trn[t_idx][s];
            let vet = self.deck_vet[t_idx][s];
            let tx = (front_tx - dir) * t;
            let ty = entries[0].1 * t;
            let tid = self.spawn_unit(team, trn, tx, ty, vet);
            stamp_platoon(self, tid, Some(s));
            let pid = self.spawn_unit(team, ut, tx, ty, vet);
            stamp_platoon(self, pid, Some(s));
            if tid >= 0 && pid >= 0 && (mode == 1 || mode == 2 || mode == 4) {
                self.embark_unit(pid as usize, tid as usize);
            }
        }

        // 7. Forward-Deployed Recon (36% Belt) & Deep Infiltrators (43% Belt)!
        let uav_slot = find_slot(self, None, &|d, _| d.tab == TAB_REC && d.is_air);
        if let Some(s) = uav_slot {
            let id = self.spawn_unit(team, self.deck_unit[t_idx][s], recon_tx * t, entries[1].1 * t, self.deck_vet[t_idx][s]);
            stamp_platoon(self, id, Some(s));
        }

        let rec1_slot = find_slot(self, None, &|d, _| d.tab == TAB_REC && !d.is_air && d.can_garrison)
            .or_else(|| find_slot(self, None, &|d, _| d.tab == TAB_REC && !d.is_air));
        let rec1_ut = rec1_slot.map(|s| self.deck_unit[t_idx][s]);
        if let Some(s) = rec1_slot {
            let id = self.spawn_unit(team, self.deck_unit[t_idx][s], recon_tx * t, (entries[0].1 + 4) * t, self.deck_vet[t_idx][s].max(1));
            stamp_platoon(self, id, Some(s));
        }

        let rec2_slot = find_slot(self, rec1_ut, &|d, _| d.tab == TAB_REC && !d.is_air)
            .or_else(|| find_slot(self, rec1_ut, &|d, _| d.deploy_tier == DEPLOY_RECON && !d.is_air && !d.is_command));
        let rec2_ut = rec2_slot.map(|s| self.deck_unit[t_idx][s]);
        if let Some(s) = rec2_slot {
            let id = self.spawn_unit(team, self.deck_unit[t_idx][s], (recon_tx + dir * 2) * t, (entries[2].1 - 4) * t, self.deck_vet[t_idx][s]);
            stamp_platoon(self, id, Some(s));
        }

        let inf_fwd1 = find_slot(self, None, &|d, _| d.deploy_tier == DEPLOY_INFILTRATE && !d.is_air);
        if let Some(s) = inf_fwd1 {
            let u1 = self.deck_unit[t_idx][s];
            let id1 = self.spawn_unit(team, u1, infil_tx * t, (entries[0].1 + 8) * t, self.deck_vet[t_idx][s].max(1));
            stamp_platoon(self, id1, Some(s));
            if let Some(s2) = find_slot(self, Some(u1), &|d, _| d.deploy_tier == DEPLOY_INFILTRATE && !d.is_air) {
                let id2 = self.spawn_unit(team, self.deck_unit[t_idx][s2], infil_tx * t, (entries[1].1 + 8) * t, self.deck_vet[t_idx][s2].max(1));
                stamp_platoon(self, id2, Some(s2));
            }
        } else if let Some(s) = find_slot(self, rec2_ut, &|d, _| d.deploy_tier == DEPLOY_RECON && !d.is_air && !d.is_command) {
            let id = self.spawn_unit(team, self.deck_unit[t_idx][s], recon_tx * t, (entries[1].1 + 8) * t, self.deck_vet[t_idx][s]);
            stamp_platoon(self, id, Some(s));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_checksum_avalanche_and_determinism() {
        let mut a = SimState::new_boxed();
        a.reset(0x51a7_c0de, 0);
        a.spawn_scenario(0);
        let mut b = SimState::new_boxed();
        a.copy_into(&mut b);

        let h0 = a.checksum();
        assert_eq!(h0, b.checksum());

        // Single-bit flips at header, middle terrain, and tail wreck fields must all change checksum!
        b.tick ^= 1;
        assert_ne!(h0, b.checksum());
        b.tick ^= 1;

        b.tile_type[MAP_TILES / 2] ^= 1;
        assert_ne!(h0, b.checksum());
        b.tile_type[MAP_TILES / 2] ^= 1;

        b.w_y[MAX_WRECKS - 1] ^= 1;
        assert_ne!(h0, b.checksum());
        b.w_y[MAX_WRECKS - 1] ^= 1;

        assert_eq!(h0, b.checksum());
    }
}
