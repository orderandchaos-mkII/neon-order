// ============================================================================
// NEON ORDER (Rust) — Deterministic Multi-Faction Deck-Driven Tactical AI
//
// Zero floats, O(N) pre-indexed census (microseconds even at 350+ units!),
// 100% deterministic integer math (GGPO Rollback & Replay Safe!).
// Supports ALL 3 Launch Factions (AEGIS, FERRUM-9, CHIMERA) & ALL 92 Units
// via trait/tab/property-based doctrine + Deck-Driven `CMD_SPAWN_CARD`:
//   - Pre-Battle Deploy AI (`run_deploy_phase_ai`):
//       * Spends up to ~65% of starting deploy REQ via `CMD_SPAWN_CARD`
//         respecting `deck_rem` & combined unit+transport costs!
//       * Forward-deploys Recon Snipers/Spotters/GSR/UAVs into the 36% Recon
//         belt and Deep Infiltrators (Jetpack/Phase/Stealth) into the 43% belt.
//       * Stages APC/IFV/Mole transports, embarks foot infantry, and queues
//         opening `CMD_UNLOAD_AT` highway rushes to contested sector towns!
//       * Stages Artillery in rear fire-support corridors, CVs on Home & push
//         lanes, and combined-arms screens across all 3 asymmetric lanes.
//   - Live Battle AI (`run_team_ai`):
//       * LOG/SUP  : Frontline repair/rearm, Home restock, `TRAIT_SALVAGE` wreck reclaim!
//       * CMD      : Sticky WARNO capture of Home + Bravo + Flanks + Enemy Home!
//       * REC/UAV  : High-optics scouting, 3F spire overlooks, AA-kiting!
//       * RADAR AA : Dynamic `[R]` Radar Toggle OFF vs spotted enemy SEAD, ON when clear!
//       * SEAD     : Standoff hunter of active enemy Radar AA; kites Optical/Laser SAMs!
//       * VTL      : Attack gunship kiting AA and striking isolated armor/artillery!
//       * ART      : Indirect `CMD_FIRE_POS` on CB pings / enemy garrisons / clusters,
//                    Smoke barrages (`TRAIT_SMOKE_ARTY`), min-range safety & shoot-and-scoot!
//       * OVERSEER : Escorts friendly `TRAIT_EXPENDABLE` squads to maintain `FLAG_OVERSEER_BUFF`!
//       * THERMO/TX: Flushes & incinerates enemy garrisoned buildings (`CMD_ATTACK_BLDG`)!
//       * ARM/IFV/APC/MOLE/PHS/JMP/ECM: Full WARNO combined-arms micro!
// ============================================================================

use crate::engine::actions::ActionId;
use crate::engine::deck::default_platoon_for_unit;
use crate::engine::formation::find_clear_deploy_slot;
use crate::engine::maps::deploy_max_x;
use crate::engine::math::*;
use crate::engine::pathfinding::{is_tile_passable, unit_nav_move_class};
use crate::engine::sim::Simulation;
use crate::engine::state::SimState;
use crate::engine::types::*;

struct AiIndex {
    spotted_enemies: Vec<usize>,
    spotted_heavy_armor: Vec<usize>,
    spotted_aa: Vec<usize>,
    spotted_nonradar_aa: Vec<usize>,
    spotted_active_radar: Vec<usize>,
    spotted_enemy_sead: Vec<usize>,
    spotted_cb_arty: Vec<usize>,
    spotted_enemy_logistics: Vec<usize>, // Enemy Supply, Overseer, Indirect Arty, isolated CVs!
    friendly_sup: Vec<usize>,
    friendly_expendables: Vec<usize>,
    needy_allies: Vec<(usize, i32)>, // (unit_idx, raw_need_score)
    threatened_hvts: Vec<usize>,     // friendly Heavy Armor/CVs needing smoke cover
    spotted_enemy_bldgs: Vec<usize>,
    open_bldgs: Vec<usize>,          // healthy unoccupied or friendly-owned non-full buildings
}

// ============================================================================
// Studio-Grade Modular Tactical Influence Maps (30x30 Integer Grid, <20 us!)
// Derived strictly from Fog-of-War-honest spotted intel + known map geometry.
// ============================================================================

const INF_W: usize = 30;
const INF_H: usize = 30;
const INF_CELLS: usize = INF_W * INF_H; // 900 cells (8 tiles = 128px per cell)
const INF_CELL_PX: i32 = 128;

#[derive(Clone, Copy)]
struct ChokePoint {
    x_px: i32,
    y_px: i32,
    strategic_score: i32,
    friendly_defenders: i32,
    spotted_threats: i32,
}

struct InfluenceGrid {
    ally_power: [i32; INF_CELLS],
    enemy_ground: [i32; INF_CELLS],
    enemy_aa: [i32; INF_CELLS],
    vision_cov: [i32; INF_CELLS],
    logistics_val: [i32; INF_CELLS],
    strategic_val: [i32; INF_CELLS],
}

impl InfluenceGrid {
    fn new() -> Self {
        Self {
            ally_power: [0; INF_CELLS],
            enemy_ground: [0; INF_CELLS],
            enemy_aa: [0; INF_CELLS],
            vision_cov: [0; INF_CELLS],
            logistics_val: [0; INF_CELLS],
            strategic_val: [0; INF_CELLS],
        }
    }

    #[inline]
    fn cell_of(wx: i32, wy: i32) -> (usize, usize) {
        let cx = (wx / INF_CELL_PX).clamp(0, (INF_W - 1) as i32) as usize;
        let cy = (wy / INF_CELL_PX).clamp(0, (INF_H - 1) as i32) as usize;
        (cx, cy)
    }

    #[inline]
    fn cell_center_px(cx: usize, cy: usize) -> (i32, i32) {
        ((cx as i32) * INF_CELL_PX + INF_CELL_PX / 2, (cy as i32) * INF_CELL_PX + INF_CELL_PX / 2)
    }

    #[inline]
    fn splat(arr: &mut [i32; INF_CELLS], wx: i32, wy: i32, val: i32) {
        let (cx, cy) = Self::cell_of(wx, wy);
        let idx = cy * INF_W + cx;
        arr[idx] = arr[idx].saturating_add(val);
        let half = val / 2;
        if half != 0 {
            if cx > 0 { arr[idx - 1] = arr[idx - 1].saturating_add(half); }
            if cx + 1 < INF_W { arr[idx + 1] = arr[idx + 1].saturating_add(half); }
            if cy > 0 { arr[idx - INF_W] = arr[idx - INF_W].saturating_add(half); }
            if cy + 1 < INF_H { arr[idx + INF_W] = arr[idx + INF_W].saturating_add(half); }
        }
    }

    /// Higher-Order Tactical Tension: where opposing forces actively clash!
    #[inline]
    fn tension(&self, cx: usize, cy: usize) -> i32 {
        let i = cy * INF_W + cx;
        self.ally_power[i].min(self.enemy_ground[i])
    }

    /// Higher-Order Vulnerability: high strategic/logistics value with LOW local enemy defense!
    #[inline]
    fn vulnerability(&self, cx: usize, cy: usize) -> i32 {
        let i = cy * INF_W + cx;
        let reward = self.strategic_val[i] * 14 + self.logistics_val[i] * 26;
        if reward <= 0 {
            return 0;
        }
        (reward * 10) / (10 + self.enemy_ground[i] / 12)
    }

    /// Higher-Order Scout Interest: high strategic/flank value sitting inside dark fog!
    #[inline]
    fn scout_interest(&self, cx: usize, cy: usize) -> i32 {
        let i = cy * INF_W + cx;
        let base = self.strategic_val[i] * 12 + 35;
        (base * 12) / (4 + self.vision_cov[i] / 8)
    }

    #[inline]
    fn enemy_threat_at_px(&self, wx: i32, wy: i32) -> i32 {
        let (cx, cy) = Self::cell_of(wx, wy);
        self.enemy_ground[cy * INF_W + cx]
    }

    #[inline]
    fn enemy_aa_at_px(&self, wx: i32, wy: i32) -> i32 {
        let (cx, cy) = Self::cell_of(wx, wy);
        self.enemy_aa[cy * INF_W + cx]
    }
}

/// Shared per-cycle Art-of-War Tactical Blackboard (zero heap bloat, 100% deterministic!).
struct TacticalBlackboard {
    lane_enemy_threat: [i32; 3], // 0=North, 1=Center, 2=South
    lane_ally_power: [i32; 3],
    pinning_lane: usize,         // Lane carrying primary frontline clash/sector pressure
    flank_lane: usize,           // Weakest outer flank (0=North or 2=South) for pincer maneuver!
    scout_targets: [(i32, i32); 3],
    chokes: [ChokePoint; 12],
    primary_choke: Option<usize>,
    raid_target: Option<(usize, i32, i32, i32)>, // (unit_idx, x_px, y_px, priority)
    enemy_arty_active: bool,
}

#[derive(Clone, Copy)]
struct AiStrategyProfile {
    wave_req_thresh: i32,
    live_save_target: i32,
    live_reserve_floor: i32,
    desired_cvs: i32,
    max_arty: i32,
    max_aa: i32,
    max_recon: i32,
    max_vtl: i32,
    choke_min_defenders: i32,
    flank_min_squad: usize,
    min_assault_size: usize,
    tab_weights: [i32; NUM_TABS], // [LOG, INF, REC, ARM, ART, AA, VTL]
    counter_armor_thresh: i32,
}

/// Compute baseline strategic doctrine purely from the team's loaded `ArmyDeck` composition.
pub fn base_deck_strategy(s: &SimState, team: u8) -> u8 {
    let t_idx = (team as usize) & 1;
    let card_cnt = (s.deck_card_cnt[t_idx].max(0) as usize).min(MAX_DECK_CARDS);
    if card_cnt == 0 {
        return AI_STRAT_BALANCED;
    }
    let mut tab_val = [0i32; NUM_TABS];
    let mut total_val = 0i32;
    let mut infil_val = 0i32;
    let mut terror_cards = 0i32;
    let mut dedicated_at_cards = 0i32;
    let mut dedicated_aa_cards = 0i32;
    for slot in 0..card_cnt {
        let ut = s.deck_unit[t_idx][slot];
        if (ut as usize) >= NUM_UNIT_TYPES {
            continue;
        }
        let d = &UNIT_DEFS[ut as usize];
        let avail = s.deck_max[t_idx][slot].max(1) as i32;
        let v = d.cost * avail;
        tab_val[d.tab as usize] += v;
        total_val += v;
        if d.deploy_tier == DEPLOY_INFILTRATE {
            infil_val += v;
        }
        if (d.traits & (TRAIT_TERROR_AURA | TRAIT_NEURO_TOXIN)) != 0 {
            terror_cards += 1;
        }
        if matches!(d.code, "ATGM" | "RZR" | "HMR" | "KRT" | "ATD" | "ANV" | "STK" | "ATGMV") {
            dedicated_at_cards += 1;
        }
        if d.target_domain == TARGET_AIR || d.tab == TAB_AA {
            dedicated_aa_cards += 1;
        }
    }
    let tv = total_val.max(1);
    let arm_pct = (tab_val[TAB_ARM as usize] * 100) / tv;
    let art_pct = (tab_val[TAB_ART as usize] * 100) / tv;
    let aa_pct = (tab_val[TAB_AA as usize] * 100) / tv;
    let vtl_pct = (tab_val[TAB_VTL as usize] * 100) / tv;
    let air_rec_pct = ((tab_val[TAB_VTL as usize] + tab_val[TAB_REC as usize] + infil_val / 2) * 100) / tv;

    let fac = s.team_faction_id(team);
    // Distinct Regiment Doctrine Auto-Classification across ALL 36 Official Regiments (12 per Faction!)
    if art_pct >= 14 || (art_pct >= 11 && terror_cards >= 6) {
        AI_STRAT_ATTRITION
    } else if vtl_pct >= 16 || (air_rec_pct >= 26 && arm_pct < 19) {
        AI_STRAT_FLANK_RAID
    } else if arm_pct >= 28 || (fac == FACTION_CHIMERA && arm_pct >= 18 && dedicated_aa_cards < 6) {
        AI_STRAT_BLITZ
    } else if dedicated_aa_cards >= 6 || (aa_pct >= 13 && dedicated_aa_cards >= 5) || dedicated_at_cards >= 5 {
        AI_STRAT_COUNTER_TECH
    } else if dedicated_at_cards >= 4 && arm_pct < 28 {
        AI_STRAT_COUNTER_TECH
    } else {
        AI_STRAT_BALANCED
    }
}

/// Resolve active strategic doctrine for `team`: obeys explicit `s.ai_strategy` override if pinned,
/// otherwise returns the live dynamically-adapted `s.ai_dyn_strat` (or deck baseline before adaptation)!
pub fn resolve_team_strategy(s: &SimState, team: u8) -> u8 {
    let t_idx = (team as usize) & 1;
    let explicit = s.ai_strategy[t_idx];
    if (AI_STRAT_BALANCED..=AI_STRAT_COUNTER_TECH).contains(&explicit) {
        return explicit;
    }
    let dyn_s = s.ai_dyn_strat[t_idx];
    if (AI_STRAT_BALANCED..=AI_STRAT_COUNTER_TECH).contains(&dyn_s) {
        return dyn_s;
    }
    base_deck_strategy(s, team)
}

#[inline]
fn strategy_profile(strat: u8) -> AiStrategyProfile {
    match strat {
        AI_STRAT_BLITZ => AiStrategyProfile {
            wave_req_thresh: 210,
            live_save_target: 185,
            live_reserve_floor: 20,
            desired_cvs: 3,
            max_arty: 1,
            max_aa: 2,
            max_recon: 3,
            max_vtl: 3,
            choke_min_defenders: 1,
            flank_min_squad: 2,
            min_assault_size: 3,
            tab_weights: [0, 26, 10, 44, 5, 7, 8],
            counter_armor_thresh: 2,
        },
        AI_STRAT_ATTRITION => AiStrategyProfile {
            wave_req_thresh: 190,
            live_save_target: 165,
            live_reserve_floor: 25,
            desired_cvs: 3,
            max_arty: 2,
            max_aa: 3,
            max_recon: 4,
            max_vtl: 2,
            choke_min_defenders: 2,
            flank_min_squad: 2,
            min_assault_size: 3,
            tab_weights: [0, 28, 12, 30, 14, 10, 6],
            counter_armor_thresh: 2,
        },
        AI_STRAT_FLANK_RAID => AiStrategyProfile {
            wave_req_thresh: 180,
            live_save_target: 155,
            live_reserve_floor: 25,
            desired_cvs: 3,
            max_arty: 1,
            max_aa: 3,
            max_recon: 5,
            max_vtl: 4,
            choke_min_defenders: 2,
            flank_min_squad: 2,
            min_assault_size: 3,
            tab_weights: [0, 27, 16, 28, 6, 10, 13],
            counter_armor_thresh: 2,
        },
        AI_STRAT_COUNTER_TECH => AiStrategyProfile {
            wave_req_thresh: 185,
            live_save_target: 165,
            live_reserve_floor: 22,
            desired_cvs: 3,
            max_arty: 2,
            max_aa: 4,
            max_recon: 4,
            max_vtl: 3,
            choke_min_defenders: 2,
            flank_min_squad: 2,
            min_assault_size: 3,
            tab_weights: [0, 28, 14, 30, 8, 12, 8],
            counter_armor_thresh: 1,
        },
        _ => AiStrategyProfile {
            wave_req_thresh: 195,
            live_save_target: 165,
            live_reserve_floor: 25,
            desired_cvs: 3,
            max_arty: 2,
            max_aa: 3,
            max_recon: 4,
            max_vtl: 3,
            choke_min_defenders: 2,
            flank_min_squad: 2,
            min_assault_size: 3,
            tab_weights: [0, 30, 16, 28, 10, 8, 8],
            counter_armor_thresh: 2,
        },
    }
}

#[derive(Clone, Copy)]
struct AiDifficultyProfile {
    cycle_ticks: i32,
    cycle_phase: i32,
    max_cmds: i32,
    off_focus: i32,
    focus_r: i32,
    allow_squad_form: bool,
    allow_choke_anchors: bool,
    allow_flanking: bool,
    allow_raiding: bool,
    allow_smoke_breach: bool,
    allow_radar_micro: bool,
    allow_reverse_retreat: bool,
    max_squad_size: usize,
}

#[inline]
pub fn ai_difficulty_profile_caps(diff: u8) -> (i32, i32) {
    match diff {
        AI_DIFF_EASY => (60, 2),
        AI_DIFF_MEDIUM => (40, 3),
        AI_DIFF_HARD => (28, 4),
        _ => (20, 6),
    }
}

#[inline]
fn diff_profile(diff_i32: i32) -> AiDifficultyProfile {
    match diff_i32.clamp(0, (NUM_AI_DIFFS - 1) as i32) as u8 {
        AI_DIFF_EASY => AiDifficultyProfile {
            cycle_ticks: 60,
            cycle_phase: 20,
            max_cmds: 2,
            off_focus: 0,
            focus_r: 560,
            allow_squad_form: false,
            allow_choke_anchors: false,
            allow_flanking: false,
            allow_raiding: false,
            allow_smoke_breach: false,
            allow_radar_micro: false,
            allow_reverse_retreat: false,
            max_squad_size: 3,
        },
        AI_DIFF_MEDIUM => AiDifficultyProfile {
            cycle_ticks: 40,
            cycle_phase: 20,
            max_cmds: 3,
            off_focus: 1,
            focus_r: 680,
            allow_squad_form: true,
            allow_choke_anchors: true,
            allow_flanking: true,
            allow_raiding: false,
            allow_smoke_breach: false,
            allow_radar_micro: true,
            allow_reverse_retreat: true,
            max_squad_size: 5,
        },
        AI_DIFF_HARD => AiDifficultyProfile {
            cycle_ticks: 28,
            cycle_phase: 14,
            max_cmds: 4,
            off_focus: 2,
            focus_r: 860,
            allow_squad_form: true,
            allow_choke_anchors: true,
            allow_flanking: true,
            allow_raiding: true,
            allow_smoke_breach: true,
            allow_radar_micro: true,
            allow_reverse_retreat: true,
            max_squad_size: 6,
        },
        _ => AiDifficultyProfile {
            cycle_ticks: 20,
            cycle_phase: 10,
            max_cmds: 6,
            off_focus: 3,
            focus_r: 1200,
            allow_squad_form: true,
            allow_choke_anchors: true,
            allow_flanking: true,
            allow_raiding: true,
            allow_smoke_breach: true,
            allow_radar_micro: true,
            allow_reverse_retreat: true,
            max_squad_size: 7,
        },
    }
}

/// Deterministic fast scan of live map tiles to discover Bridges, Fords & Sector Choke Gateways (<12 us!).
fn scan_map_choke_points(
    s: &SimState,
    team: u8,
    inf: &InfluenceGrid,
    out: &mut [ChokePoint; 12],
) -> usize {
    let mut cnt = 0usize;
    let sectors = s.map_spec().sectors;
    let push_dir: i32 = if team == 0 { 1 } else { -1 };

    // 1. Cluster bridges & fords across the 240x240 theater on a 4-tile stride (60x60 = 3600 checks)
    let mut ty = 8usize;
    while ty < MAP_H - 8 {
        let mut tx = 16usize;
        while tx < MAP_W - 16 {
            let tt = s.tile_type[ty * MAP_W + tx];
            let is_bridge = tt == TERRAIN_ROAD
                && (s.tile_type[(ty.saturating_sub(3)) * MAP_W + tx] == TERRAIN_WATER
                    || s.tile_type[(ty + 3).min(MAP_H - 1) * MAP_W + tx] == TERRAIN_WATER
                    || s.tile_type[ty * MAP_W + tx.saturating_sub(3)] == TERRAIN_WATER
                    || s.tile_type[ty * MAP_W + (tx + 3).min(MAP_W - 1)] == TERRAIN_WATER);
            if is_bridge || tt == TERRAIN_FORD {
                let wx = (tx as i32) * TILE_PX + 8;
                let wy = (ty as i32) * TILE_PX + 8;
                let mut merged = false;
                for c in out.iter_mut().take(cnt) {
                    if dist_sq_px(c.x_px, c.y_px, wx, wy) <= (18 * TILE_PX as i64) * (18 * TILE_PX as i64) {
                        merged = true;
                        break;
                    }
                }
                if !merged && cnt < 9 {
                    // Score by proximity to the 3 contested mid-sectors + bridge priority!
                    let mut best_sec_d = i32::MAX;
                    for &k in &[1usize, 2, 3] {
                        let d = isqrt(dist_sq_px(wx, wy, sectors[k].x_tiles * TILE_PX, sectors[k].y_tiles * TILE_PX));
                        if d < best_sec_d {
                            best_sec_d = d;
                        }
                    }
                    let base = if is_bridge { 950 } else { 780 };
                    let (cx, cy) = InfluenceGrid::cell_of(wx, wy);
                    let score = base - best_sec_d / 3 + inf.tension(cx, cy) / 4;
                    out[cnt] = ChokePoint {
                        x_px: wx,
                        y_px: wy,
                        strategic_score: score,
                        friendly_defenders: 0,
                        spotted_threats: 0,
                    };
                    cnt += 1;
                }
            }
            tx += 4;
        }
        ty += 4;
    }

    // 2. Add forward approach gateways to the 3 mid-sectors (so maps with fewer rivers like Black Forest still have tactical choke anchors!)
    for &k in &[2usize, 1, 3] {
        if cnt >= 12 { break; }
        let sec = &sectors[k];
        let gx = ((sec.x_tiles - push_dir * 12).clamp(12, MAP_W as i32 - 13)) * TILE_PX + 8;
        let gy = (sec.y_tiles.clamp(12, MAP_H as i32 - 13)) * TILE_PX + 8;
        let dup = out.iter().take(cnt).any(|c| dist_sq_px(c.x_px, c.y_px, gx, gy) <= (16 * TILE_PX as i64) * (16 * TILE_PX as i64));
        if !dup {
            let (cx, cy) = InfluenceGrid::cell_of(gx, gy);
            let unowned_bonus = if s.sec_owner[k] != team as i32 { 220 } else { 80 };
            out[cnt] = ChokePoint {
                x_px: gx,
                y_px: gy,
                strategic_score: 640 + sec.vp_weight * 90 + unowned_bonus + inf.tension(cx, cy) / 4,
                friendly_defenders: 0,
                spotted_threats: 0,
            };
            cnt += 1;
        }
    }
    cnt
}

/// Build the Modular Tactical Influence Grid & Shared Blackboard from FOW-honest census data!
fn build_influence_and_blackboard(
    s: &SimState,
    idx: &AiIndex,
    team: u8,
    home_sec: usize,
    enemy_home: usize,
) -> (InfluenceGrid, TacticalBlackboard) {
    let mut inf = InfluenceGrid::new();
    let sectors = s.map_spec().sectors;
    let team_i = team as i32;
    let push_dir: i32 = if team == 0 { 1 } else { -1 };

    // 1. Seed Strategic Value on sectors (unowned & contested mid-sectors highest) + outer flank corridors
    for (k, sec) in sectors.iter().enumerate() {
        let sx = sec.x_tiles * TILE_PX + 8;
        let sy = sec.y_tiles * TILE_PX + 8;
        let mut w = 60 + sec.vp_weight * 35;
        if s.sec_owner[k] != team_i { w += 75; }
        if s.sec_contested[k] != 0 { w += 65; }
        if k == home_sec && s.sec_owner[k] != team_i { w += 120; }
        if k == enemy_home && s.sec_owner[1] == team_i && s.sec_owner[2] == team_i && s.sec_owner[3] == team_i {
            w += 140;
        }
        InfluenceGrid::splat(&mut inf.strategic_val, sx, sy, w);
    }

    // 2. Splat Friendly Power & Vision Coverage
    for i in 0..MAX_UNITS {
        if s.u_active[i] == 0 || s.u_team[i] != team || s.u_state[i] == STATE_EMBARKED {
            continue;
        }
        let def = &UNIT_DEFS[s.u_type[i] as usize];
        let ux = s.u_x[i] >> FP_SHIFT;
        let uy = s.u_y[i] >> FP_SHIFT;
        let pwr = if def.is_supply || is_apc_carrier(def) {
            10
        } else if def.tab == TAB_ARM {
            110
        } else if def.tab == TAB_INF || is_combat_ifv(def) {
            65
        } else {
            45
        };
        InfluenceGrid::splat(&mut inf.ally_power, ux, uy, pwr);
        let vis = (def.optics / 4).max(20);
        InfluenceGrid::splat(&mut inf.vision_cov, ux, uy, vis);
    }

    // 3. Splat Spotted Enemy Threat, AA Umbrella & Soft Logistics/Arty Value (100% FOW-Honest!)
    for &j in &idx.spotted_enemies {
        if s.u_active[j] == 0 { continue; }
        let def = &UNIT_DEFS[s.u_type[j] as usize];
        let ex = s.u_x[j] >> FP_SHIFT;
        let ey = s.u_y[j] >> FP_SHIFT;
        let threat = if def.tab == TAB_ARM {
            130
        } else if is_combat_ifv(def) || def.pen >= 10 {
            85
        } else if def.is_supply || is_indirect_arty(def) {
            15
        } else {
            55
        };
        InfluenceGrid::splat(&mut inf.enemy_ground, ex, ey, threat);
        if def.target_domain == TARGET_AIR || def.dmg_family == DMG_AA_FLAK || def.alt_dmg_family == DMG_AA_FLAK {
            if (def.traits & TRAIT_RADAR_AA) == 0 || s.u_radar_off[j] == 0 {
                InfluenceGrid::splat(&mut inf.enemy_aa, ex, ey, 110);
            }
        }
        if def.is_supply {
            InfluenceGrid::splat(&mut inf.logistics_val, ex, ey, 140);
        } else if is_indirect_arty(def) {
            InfluenceGrid::splat(&mut inf.logistics_val, ex, ey, 130);
        } else if (def.traits & TRAIT_OVERSEER) != 0 {
            InfluenceGrid::splat(&mut inf.logistics_val, ex, ey, 110);
        } else if def.is_command {
            InfluenceGrid::splat(&mut inf.logistics_val, ex, ey, 100);
        }
    }
    // Counter-battery radar pings also mark enemy artillery backline on logistics_val (fair radar detection!)
    for &j in &idx.spotted_cb_arty {
        if s.u_active[j] == 0 { continue; }
        InfluenceGrid::splat(&mut inf.logistics_val, s.u_x[j] >> FP_SHIFT, s.u_y[j] >> FP_SHIFT, 135);
    }

    // 4. Scan Map Choke Points & Count Friendly Defenders vs Spotted Threats on each Choke!
    let mut chokes = [ChokePoint {
        x_px: 0, y_px: 0,
        strategic_score: 0, friendly_defenders: 0, spotted_threats: 0,
    }; 12];
    let choke_cnt = scan_map_choke_points(s, team, &inf, &mut chokes);
    for c in chokes.iter_mut().take(choke_cnt) {
        InfluenceGrid::splat(&mut inf.strategic_val, c.x_px, c.y_px, 45);
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_team[i] != team || s.u_state[i] == STATE_EMBARKED { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            if def.is_supply || def.is_air { continue; }
            if dist_sq_px(s.u_x[i] >> FP_SHIFT, s.u_y[i] >> FP_SHIFT, c.x_px, c.y_px) <= 230 * 230 {
                c.friendly_defenders += 1;
            }
        }
        for &j in &idx.spotted_enemies {
            if s.u_active[j] == 0 { continue; }
            if dist_sq_px(s.u_x[j] >> FP_SHIFT, s.u_y[j] >> FP_SHIFT, c.x_px, c.y_px) <= 320 * 320 {
                c.spotted_threats += 1;
            }
        }
    }

    // 5. Aggregate 3 Lateral Lanes (North y<10, Center 10..20, South y>=20 in 30x30 grid)
    let mut lane_enemy_threat = [0i32; 3];
    let mut lane_ally_power = [0i32; 3];
    let mut lane_tension = [0i32; 3];
    let mut lane_vuln = [0i32; 3];
    for cy in 0..INF_H {
        let lane = if cy < 10 { 0 } else if cy < 20 { 1 } else { 2 };
        for cx in 0..INF_W {
            let i = cy * INF_W + cx;
            lane_enemy_threat[lane] += inf.enemy_ground[i];
            lane_ally_power[lane] += inf.ally_power[i];
            lane_tension[lane] += inf.tension(cx, cy);
            lane_vuln[lane] += inf.vulnerability(cx, cy);
        }
    }

    // Pinning lane = highest frontline tension (or Center Bravo if early game with no contact)
    let pinning_lane = if lane_tension[0] + lane_tension[1] + lane_tension[2] > 0 {
        if lane_tension[1] >= lane_tension[0] && lane_tension[1] >= lane_tension[2] {
            1
        } else if lane_tension[0] >= lane_tension[2] {
            0
        } else {
            2
        }
    } else {
        1
    };

    // Flank lane = outer lane (0=North or 2=South) with HIGHEST Vulnerability & LOWEST Enemy Threat!
    // Respect asymmetric map geometry: prefer securing our own near flank first rather than marching
    // blindly across the map into the enemy's home sector lane!
    let (near_f, _far_f) = near_far_flanks(s, home_sec);
    let north_flank_score = lane_vuln[0] * 3 - lane_enemy_threat[0] * 2
        + if s.sec_owner[1] != team_i { 900 + if near_f == 1 { 360 } else { 0 } } else { 0 }
        + if pinning_lane == 0 { -1200 } else { 0 };
    let south_flank_score = lane_vuln[2] * 3 - lane_enemy_threat[2] * 2
        + if s.sec_owner[3] != team_i { 900 + if near_f == 3 { 360 } else { 0 } } else { 0 }
        + if pinning_lane == 2 { -1200 } else { 0 };
    let flank_lane = if north_flank_score > south_flank_score
        || (north_flank_score == south_flank_score && near_f == 1)
    {
        0
    } else {
        2
    };

    // 6. Pick Top Dark Scout Targets per Lateral Lane from `ScoutMap`!
    let mut scout_targets = [
        (sectors[1].x_tiles * TILE_PX + 8, sectors[1].y_tiles * TILE_PX + 8),
        (sectors[2].x_tiles * TILE_PX + 8, sectors[2].y_tiles * TILE_PX + 8),
        (sectors[3].x_tiles * TILE_PX + 8, sectors[3].y_tiles * TILE_PX + 8),
    ];
    for lane in 0..3usize {
        let y_lo = lane * 10 + 1;
        let y_hi = (lane * 10 + 9).min(INF_H - 2);
        let x_lo = if team == 0 { 8 } else { 4 };
        let x_hi = if team == 0 { INF_W - 5 } else { INF_W - 9 };
        let mut best_sc = i32::MIN;
        for cy in y_lo..=y_hi {
            for cx in x_lo..=x_hi {
                let mut sc = inf.scout_interest(cx, cy);
                // Prefer forward/mid cells over deep rear base
                let (wx, wy) = InfluenceGrid::cell_center_px(cx, cy);
                let mid_dist = (wx - WORLD_W_PX / 2).abs();
                sc -= mid_dist / 18;
                // Avoid sending frail scouts directly into heavy AA/armor kill-zones
                sc -= inf.enemy_ground[cy * INF_W + cx] / 2;
                sc -= inf.enemy_aa[cy * INF_W + cx];
                if sc > best_sc {
                    best_sc = sc;
                    scout_targets[lane] = (wx, wy);
                }
            }
        }
    }

    // 7. Pick Highest-Priority Choke Point Needing an Anchor Squad (<2 defenders)
    let mut primary_choke: Option<usize> = None;
    let mut best_choke_sc = i32::MIN;
    for (ci, c) in chokes.iter().enumerate().take(choke_cnt) {
        if c.friendly_defenders >= 2 {
            continue;
        }
        let mut sc = c.strategic_score + c.spotted_threats * 140 - c.friendly_defenders * 240;
        // Prefer chokes on or forward of friendly midline (not way behind home!)
        let fwd = if push_dir > 0 { c.x_px } else { WORLD_W_PX - c.x_px };
        if fwd < 650 {
            sc -= 500;
        }
        if sc > best_choke_sc {
            best_choke_sc = sc;
            primary_choke = Some(ci);
        }
    }

    // 8. Pick Best Logistics / Backline Harassment Target (Supply > Arty CB > Overseer > Isolated CV)
    let mut raid_target: Option<(usize, i32, i32, i32)> = None;
    for &j in &idx.spotted_enemy_logistics {
        if s.u_active[j] == 0 { continue; }
        let def = &UNIT_DEFS[s.u_type[j] as usize];
        let ex = s.u_x[j] >> FP_SHIFT;
        let ey = s.u_y[j] >> FP_SHIFT;
        let base_val = if def.is_supply {
            1350
        } else if is_indirect_arty(def) {
            1250
        } else if (def.traits & TRAIT_OVERSEER) != 0 {
            1050
        } else {
            950 // isolated CV
        };
        let local_def = inf.enemy_threat_at_px(ex, ey);
        let score = base_val - local_def * 2;
        if score > 250 && raid_target.is_none_or(|(_, _, _, bs)| score > bs) {
            raid_target = Some((j, ex, ey, score));
        }
    }
    if raid_target.is_none() {
        for &j in &idx.spotted_cb_arty {
            if s.u_active[j] == 0 { continue; }
            let ex = s.u_x[j] >> FP_SHIFT;
            let ey = s.u_y[j] >> FP_SHIFT;
            let sc = 1200 - inf.enemy_threat_at_px(ex, ey) * 2;
            if sc > 200 && raid_target.is_none_or(|(_, _, _, bs)| sc > bs) {
                raid_target = Some((j, ex, ey, sc));
            }
        }
    }

    let bb = TacticalBlackboard {
        lane_enemy_threat,
        lane_ally_power,
        pinning_lane,
        flank_lane,
        scout_targets,
        chokes,
        primary_choke,
        raid_target,
        enemy_arty_active: !idx.spotted_cb_arty.is_empty(),
    };
    (inf, bb)
}

/// Law T4: WARNO Hard-Counter Matchup Multiplier (`100` = neutral, `>180` = hard counter, `<30` = bounced/ineffective).
#[inline]
pub fn matchup_multiplier_pct(atk: &UnitDef, def: &UnitDef, def_in_bldg: bool, def_in_woods: bool) -> i32 {
    // 1. Strict Domain Gating (Law 2)
    if def.is_air {
        if atk.target_domain == TARGET_GROUND {
            return 0;
        }
        if is_sead_unit(atk) && (def.traits & TRAIT_RADAR_AA) == 0 {
            return 25;
        }
        if atk.target_domain == TARGET_AIR || atk.dmg_family == DMG_AA_FLAK || atk.alt_dmg_family == DMG_AA_FLAK {
            return 250;
        }
        return 115;
    } else if atk.target_domain == TARGET_AIR {
        return 0;
    }

    // 2. SEAD vs Active Radar AA (Law 3)
    if is_sead_unit(atk) {
        return if (def.traits & TRAIT_RADAR_AA) != 0 { 260 } else { 30 };
    }

    // 3. Thermobaric & Neuro-Toxin Cover Bypass vs Sealed Armor (Law 4)
    let is_flusher = (atk.traits & (TRAIT_THERMOBARIC | TRAIT_NEURO_TOXIN)) != 0
        || matches!(atk.dmg_family, DMG_THERMOBARIC | DMG_NEURO_TOXIN);
    if is_flusher {
        if def.front_armor >= 6 {
            return 15;
        }
        if def.can_garrison && (def_in_bldg || def_in_woods) {
            return 235;
        }
        if def.front_armor == 0 {
            return 175;
        }
        return 85;
    }

    let max_pen = atk.pen.max(atk.alt_pen);
    let def_max_pen = def.pen.max(def.alt_pen);

    // 4. Small Arms Bounce vs Heavy Armor (Law 1)
    if def.front_armor >= 5 && max_pen <= 3 {
        return 15;
    }

    // 5. Heavy Armor Crushing Outnumbered Small-Arms Infantry (Law T4)
    if atk.front_armor >= 10 && def.front_armor == 0 && def_max_pen <= 4 {
        return 230;
    }

    // 6. Dedicated Anti-Armor (ATGM / Rail-TD / Heavy KE) vs Armor
    if def.front_armor >= 6 && (atk.dmg_family == DMG_HEAT_AT || max_pen >= 14) {
        return 210;
    }

    // 7. Heavy Suppression Autocannon / HMG vs Unarmored Infantry
    if def.front_armor == 0 && (atk.suppress >= 45 || atk.dmg_family == DMG_AUTOCANNON || atk.code == "HMG") {
        return 165;
    }

    100
}

/// Law T3 + T5: Effective defensive/combat cover multiplier (`100` = open, `165-235` = woods/buildings + terrain affinity!).
#[inline]
fn unit_cover_multiplier_pct(s: &SimState, u: usize) -> (i32, bool) {
    let def = &UNIT_DEFS[s.u_type[u] as usize];
    if def.is_air {
        return (100, false);
    }
    if s.u_state[u] == STATE_GARRISONED {
        let gb = s.u_garrison_bldg[u];
        let stories = if gb >= 0 && (gb as usize) < MAX_BUILDINGS {
            s.b_stories[gb as usize].clamp(1, 3) as i32
        } else {
            1
        };
        let mut mul = 175 + (stories - 1) * 18;
        if def.terrain_affinity == AFFINITY_URBAN {
            mul += 20;
        }
        return (mul, true);
    }
    let tx = (s.u_x[u] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1) as usize;
    let ty = (s.u_y[u] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1) as usize;
    let tt = s.tile_type[ty * MAP_W + tx];
    match tt {
        TERRAIN_DENSE_COVER => {
            if def.can_garrison {
                let mul = if def.terrain_affinity == AFFINITY_WOODS { 190 } else { 165 };
                (mul, true)
            } else if def.terrain_affinity == AFFINITY_OPEN {
                (80, false)
            } else {
                (115, true)
            }
        }
        TERRAIN_LIGHT_COVER | TERRAIN_RUIN | TERRAIN_WRECK => {
            if def.can_garrison {
                let mul = if def.terrain_affinity == AFFINITY_URBAN && tt == TERRAIN_RUIN { 150 } else { 132 };
                (mul, true)
            } else {
                (108, false)
            }
        }
        TERRAIN_OPEN | TERRAIN_HYDRO_FARM => {
            if def.terrain_affinity == AFFINITY_OPEN {
                (115, false)
            } else {
                (100, false)
            }
        }
        _ => (100, false),
    }
}

struct LocalEngagement {
    foe_cnt: i32,
    odds_pct: i32,
    in_cover: bool,
    foe_flusher_near: bool,
    avg_foe_x: i32,
    avg_foe_y: i32,
}

/// Deterministic, 100% Fog-of-War-honest Commander Local Engagement Odds Evaluator (Laws T2, T3, T4, T6).
fn eval_local_engagement(
    s: &SimState,
    team: u8,
    focus_u: usize,
    idx: &AiIndex,
) -> LocalEngagement {
    let cx = s.u_x[focus_u] >> FP_SHIFT;
    let cy = s.u_y[focus_u] >> FP_SHIFT;
    let (_, focus_in_cover) = unit_cover_multiplier_pct(s, focus_u);

    let mut allies: [usize; 12] = [0; 12];
    let mut a_cnt = 0usize;
    let mut foes: [usize; 12] = [0; 12];
    let mut f_cnt = 0usize;
    let mut foe_flusher_near = false;
    let mut fx_sum = 0i64;
    let mut fy_sum = 0i64;

    for &e in &idx.spotted_enemies {
        let ex = s.u_x[e] >> FP_SHIFT;
        let ey = s.u_y[e] >> FP_SHIFT;
        let d2 = dist_sq_px(cx, cy, ex, ey);
        if d2 <= 440 * 440 {
            let ed = &UNIT_DEFS[s.u_type[e] as usize];
            if ((ed.traits & (TRAIT_THERMOBARIC | TRAIT_NEURO_TOXIN)) != 0
                || matches!(ed.dmg_family, DMG_THERMOBARIC | DMG_NEURO_TOXIN))
                && d2 <= 230 * 230
            {
                foe_flusher_near = true;
            }
            if f_cnt < 12 {
                foes[f_cnt] = e;
                f_cnt += 1;
            }
            fx_sum += ex as i64;
            fy_sum += ey as i64;
        }
    }
    if f_cnt == 0 {
        return LocalEngagement {
            foe_cnt: 0,
            odds_pct: 200,
            in_cover: focus_in_cover,
            foe_flusher_near: false,
            avg_foe_x: cx,
            avg_foe_y: cy,
        };
    }

    for i in 0..MAX_UNITS {
        if a_cnt >= 12 { break; }
        if s.u_active[i] == 0 || s.u_team[i] != team { continue; }
        if matches!(s.u_state[i], STATE_EMBARKED | STATE_ROUTED) { continue; }
        let d = &UNIT_DEFS[s.u_type[i] as usize];
        if d.is_supply || is_indirect_arty(d) { continue; }
        let ax = s.u_x[i] >> FP_SHIFT;
        let ay = s.u_y[i] >> FP_SHIFT;
        if dist_sq_px(cx, cy, ax, ay) <= 340 * 340 {
            allies[a_cnt] = i;
            a_cnt += 1;
        }
    }
    if a_cnt == 0 {
        allies[0] = focus_u;
        a_cnt = 1;
    }

    let unit_base_pow = |u: usize| -> i32 {
        let d = &UNIT_DEFS[s.u_type[u] as usize];
        let hp_f = ((s.u_hp[u].max(1) as i32) * 100) / s.u_max_hp[u].max(1) as i32;
        ((d.cost.max(30) * (35 + hp_f)) / 135).max(15)
    };
    let tile_is_woods = |u: usize| -> bool {
        let tx = (s.u_x[u] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1) as usize;
        let ty = (s.u_y[u] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1) as usize;
        s.tile_type[ty * MAP_W + tx] == TERRAIN_DENSE_COVER
    };

    let mut my_pow: i64 = 0;
    for &a in &allies[..a_cnt] {
        let ad = &UNIT_DEFS[s.u_type[a] as usize];
        let (acov, _) = unit_cover_multiplier_pct(s, a);
        let mut best_m = 20i32;
        for &e in &foes[..f_cnt] {
            let ed = &UNIT_DEFS[s.u_type[e] as usize];
            let m = matchup_multiplier_pct(ad, ed, s.u_state[e] == STATE_GARRISONED, tile_is_woods(e));
            if m > best_m { best_m = m; }
        }
        my_pow += ((unit_base_pow(a) as i64) * (acov as i64) * (best_m as i64)) / 10_000;
    }

    let mut foe_pow: i64 = 0;
    for &e in &foes[..f_cnt] {
        let ed = &UNIT_DEFS[s.u_type[e] as usize];
        let (ecov, _) = unit_cover_multiplier_pct(s, e);
        let mut best_m = 20i32;
        for &a in &allies[..a_cnt] {
            let ad = &UNIT_DEFS[s.u_type[a] as usize];
            let m = matchup_multiplier_pct(ed, ad, s.u_state[a] == STATE_GARRISONED, tile_is_woods(a));
            if m > best_m { best_m = m; }
        }
        foe_pow += ((unit_base_pow(e) as i64) * (ecov as i64) * (best_m as i64)) / 10_000;
    }

    let odds_pct = ((my_pow * 100) / foe_pow.max(1)).clamp(0, 600) as i32;
    LocalEngagement {
        foe_cnt: f_cnt as i32,
        odds_pct,
        in_cover: focus_in_cover,
        foe_flusher_near,
        avg_foe_x: (fx_sum / f_cnt as i64) as i32,
        avg_foe_y: (fy_sum / f_cnt as i64) as i32,
    }
}

#[inline]
fn is_ground_cover_tile(tt: u8) -> bool {
    matches!(tt, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER | TERRAIN_RUIN | TERRAIN_WRECK)
}

/// Find the best available nearby ground cover tile (`TERRAIN_LIGHT_COVER` battlements/pillboxes/barrels/low-walls/cars,
/// `TERRAIN_DENSE_COVER` deadwood/crags/yards, `TERRAIN_RUIN`, `TERRAIN_WRECK`) within `max_r_tiles` for stationary
/// or fighting infantry! Respects control-zone membership (`stay_in_zone`), avoids stacking on top of friendly squads,
/// prefers enemy-facing deadwood rims & open-LOS waist-high cover, and never sprints closer into enemy point-blank fire.
#[allow(clippy::too_many_arguments)]
fn find_nearest_ground_cover(
    s: &SimState,
    team: u8,
    unit_idx: usize,
    ux: i32,
    uy: i32,
    max_r_tiles: i32,
    foe_opt: Option<(i32, i32)>,
    push_dir: i32,
    stay_in_zone: i8,
) -> Option<(i32, i32)> {
    let btx = (ux / TILE_PX).clamp(4, MAP_W as i32 - 5);
    let bty = (uy / TILE_PX).clamp(4, MAP_H as i32 - 5);
    let def = &UNIT_DEFS[s.u_type[unit_idx] as usize];
    let nav_mc = unit_nav_move_class(s.u_type[unit_idx]);
    let r = max_r_tiles.clamp(2, 12);
    let r2_max = r * r;

    // Gather nearby friendly ground units once so squads fan out across cover instead of stacking on 1 tile!
    let mut friend_pos: [(i32, i32); 24] = [(0, 0); 24];
    let mut friend_cnt = 0usize;
    let scan_r_sq = ((r + 3) * TILE_PX) as i64;
    let scan_r_sq = scan_r_sq * scan_r_sq;
    for m in 0..MAX_UNITS {
        if m == unit_idx || s.u_active[m] == 0 || s.u_team[m] != team { continue; }
        if matches!(s.u_state[m], STATE_EMBARKED | STATE_GARRISONED) { continue; }
        if UNIT_DEFS[s.u_type[m] as usize].is_air { continue; }
        let fx = s.u_x[m] >> FP_SHIFT;
        let fy = s.u_y[m] >> FP_SHIFT;
        if dist_sq_px(ux, uy, fx, fy) <= scan_r_sq {
            friend_pos[friend_cnt] = (fx, fy);
            friend_cnt += 1;
            if friend_cnt >= friend_pos.len() { break; }
        }
    }

    let cur_foe_d2 = foe_opt.map(|(fx, fy)| dist_sq_px(ux, uy, fx, fy)).unwrap_or(0);
    let mut best: Option<(i32, i32, i32)> = None;

    for dy in -r..=r {
        for dx in -r..=r {
            let d2_t = dx * dx + dy * dy;
            if d2_t == 0 || d2_t > r2_max { continue; }
            let tx = btx + dx;
            let ty = bty + dy;
            if tx < 4 || tx >= MAP_W as i32 - 4 || ty < 4 || ty >= MAP_H as i32 - 4 { continue; }
            let tidx = (ty as usize) * MAP_W + (tx as usize);
            let tt = s.tile_type[tidx];
            if !is_ground_cover_tile(tt) || !is_tile_passable(nav_mc, tt) {
                continue;
            }
            if stay_in_zone >= 0 && s.tile_zone[tidx] != stay_in_zone {
                continue;
            }
            let wx = tx * TILE_PX + 8;
            let wy = ty * TILE_PX + 8;

            // Avoid dashing significantly closer into enemy point-blank fire (allow tiny <=3 tile sidesteps!)
            if let Some((fx, fy)) = foe_opt {
                let d2_f = dist_sq_px(wx, wy, fx, fy);
                if d2_t > 9 && d2_f + 48 * 48 < cur_foe_d2 {
                    continue;
                }
            }

            // Prefer outer rim of TERRAIN_DENSE_COVER (keeps clean LOS out of deadwood/crags!)
            // and reward waist-high TERRAIN_LIGHT_COVER (sandbags/pillboxes/barrels/low walls/cars) cleanly!
            let mut cov_val = match tt {
                TERRAIN_DENSE_COVER => {
                    let is_rim = s.tile_type[tidx - 1] != TERRAIN_DENSE_COVER
                        || s.tile_type[tidx + 1] != TERRAIN_DENSE_COVER
                        || s.tile_type[tidx - MAP_W] != TERRAIN_DENSE_COVER
                        || s.tile_type[tidx + MAP_W] != TERRAIN_DENSE_COVER;
                    let base = if is_rim { 165 } else { 128 };
                    base + if def.terrain_affinity == AFFINITY_WOODS { 28 } else { 0 }
                }
                TERRAIN_RUIN => 145 + if def.terrain_affinity == AFFINITY_URBAN { 28 } else { 0 },
                TERRAIN_LIGHT_COVER | TERRAIN_WRECK => 142,
                _ => 0,
            };
            cov_val += (s.tile_elev[tidx] as i32) * 14;
            if foe_opt.is_some() && (wx - ux) * push_dir <= 0 {
                cov_val += 18;
            }

            // Penalize tiles already crowded by a friendly squad so troops spread along cover lines!
            let mut crowded = false;
            for &(fx, fy) in &friend_pos[..friend_cnt] {
                if dist_sq_px(wx, wy, fx, fy) <= 22 * 22 {
                    crowded = true;
                    break;
                }
            }
            if crowded {
                cov_val -= 125;
            }

            let dist_px = isqrt((d2_t * 256) as i64);
            let sc = cov_val - (dist_px * 13) / 10;
            if sc > 15 && best.is_none_or(|(_, _, bs)| sc > bs) {
                best = Some((wx, wy, sc));
            }
        }
    }
    best.map(|(x, y, _)| (x, y))
}

/// Find nearest woods/light-cover tile away from enemy fire for outnumbered infantry seeking cover!
fn find_nearest_cover_tile(
    s: &SimState,
    ux: i32,
    uy: i32,
    foe_x: i32,
    foe_y: i32,
    push_dir: i32,
) -> Option<(i32, i32)> {
    let btx = (ux / TILE_PX).clamp(4, MAP_W as i32 - 5);
    let bty = (uy / TILE_PX).clamp(4, MAP_H as i32 - 5);
    let mut best: Option<(i32, i32, i32)> = None;
    for dy in -12..=12i32 {
        for dx in -12..=12i32 {
            let d2_t = dx * dx + dy * dy;
            if !(2..=144).contains(&d2_t) { continue; }
            let tx = (btx + dx).clamp(4, MAP_W as i32 - 5);
            let ty = (bty + dy).clamp(4, MAP_H as i32 - 5);
            let tt = s.tile_type[(ty as usize) * MAP_W + (tx as usize)];
            if !is_ground_cover_tile(tt) {
                continue;
            }
            let wx = tx * TILE_PX + 8;
            let wy = ty * TILE_PX + 8;
            // Don't run closer into the enemy guns to reach cover!
            if dist_sq_px(wx, wy, foe_x, foe_y) < dist_sq_px(ux, uy, foe_x, foe_y) - 64 * 64 {
                continue;
            }
            let cov_val = if tt == TERRAIN_DENSE_COVER { 160 } else { 125 };
            let retreat_bias = if (wx - ux) * push_dir <= 0 { 25 } else { 0 };
            let sc = cov_val + retreat_bias - isqrt((d2_t * 256) as i64);
            if best.is_none_or(|(_, _, bs)| sc > bs) {
                best = Some((wx, wy, sc));
            }
        }
    }
    best.map(|(x, y, _)| (x, y))
}

#[inline]
fn is_flanker_role(def: &UnitDef) -> bool {
    if def.is_command
        || def.is_supply
        || def.is_air
        || is_indirect_arty(def)
        || is_apc_carrier(def)
        || is_dedicated_aa(def)
        || is_standoff_td_role(def)
        || (def.traits & TRAIT_GSR) != 0
    {
        return false;
    }
    def.special == SpecialKind::Jetpack
        || def.special == SpecialKind::Phase
        || def.special == SpecialKind::Subterranean
        || (def.traits & TRAIT_AMPHIBIOUS) != 0
        || (def.tab == TAB_ARM && def.speed_fp >= 390)
        || (def.tab == TAB_REC && !def.is_air && !def.can_garrison && def.speed_fp >= 390)
        || (is_combat_ifv(def) && def.speed_fp >= 390)
}

#[inline]
fn is_raider_role(def: &UnitDef) -> bool {
    if def.is_command
        || def.is_supply
        || is_indirect_arty(def)
        || is_apc_carrier(def)
        || is_dedicated_aa(def)
        || (def.traits & TRAIT_GSR) != 0
    {
        return false;
    }
    def.special == SpecialKind::Phase
        || def.special == SpecialKind::Jetpack
        || is_attack_vtol(def)
        || ((def.traits & TRAIT_SNIPER) != 0 && def.deploy_tier >= DEPLOY_RECON)
        || (def.tab == TAB_REC && !def.is_air && !def.can_garrison && def.speed_fp >= 420)
        || (def.tab == TAB_INF && (def.traits & TRAIT_SPECIAL_FORCES) != 0)
}

#[inline]
fn is_choke_anchor_role(def: &UnitDef) -> bool {
    if def.is_command
        || def.is_supply
        || def.is_air
        || is_indirect_arty(def)
        || is_apc_carrier(def)
        || (is_dedicated_aa(def) && def.target_domain == TARGET_AIR)
    {
        return false;
    }
    (def.tab == TAB_INF && def.can_garrison && (def.pen >= 10 || def.range_px >= 200 || (def.traits & (TRAIT_SECURITY | TRAIT_RESOLUTE)) != 0))
        || (def.tab == TAB_AA && def.target_domain == TARGET_BOTH && !is_sead_unit(def))
        || is_standoff_td_role(def)
}

/// Find the best defensive cover tile on the friendly side of a Choke Point (`TERRAIN_DENSE_COVER` / `LIGHT_COVER` / `RUIN`, off-road!).
fn find_choke_cover_anchor(s: &SimState, choke_x: i32, choke_y: i32, push_dir: i32, nav_mc: u8) -> (i32, i32) {
    let base_tx = ((choke_x / TILE_PX) - push_dir * 6).clamp(6, MAP_W as i32 - 7);
    let base_ty = (choke_y / TILE_PX).clamp(6, MAP_H as i32 - 7);
    let mut best = (base_tx * TILE_PX + 8, base_ty * TILE_PX + 8);
    let mut best_sc = i32::MIN;
    for dy in [-6i32, -3, 0, 3, 6] {
        for dx in [-4i32, -2, 0, 2] {
            let tx = (base_tx + dx * push_dir).clamp(4, MAP_W as i32 - 5);
            let ty = (base_ty + dy).clamp(4, MAP_H as i32 - 5);
            let idx = (ty as usize) * MAP_W + (tx as usize);
            let tt = s.tile_type[idx];
            if !is_tile_passable(nav_mc, tt) || tt == TERRAIN_WATER { continue; }
            let mut sc = match tt {
                TERRAIN_DENSE_COVER => 90,
                TERRAIN_LIGHT_COVER | TERRAIN_RUIN | TERRAIN_WRECK => 70,
                TERRAIN_INDUSTRIAL | TERRAIN_PLAZA => 45,
                TERRAIN_ROAD => -50,
                _ => 15,
            };
            sc += (s.tile_elev[idx] as i32) * 20 - dy.abs() * 4;
            if sc > best_sc {
                best_sc = sc;
                best = (tx * TILE_PX + 8, ty * TILE_PX + 8);
            }
        }
    }
    best
}

/// Find a wide flanking maneuver waypoint in `flank_lane` (0=North, 2=South) leveraging outer space,
/// forest edges, or amphibious river crossings while avoiding high-threat frontal cells!
fn compute_flank_maneuver_point(
    s: &SimState,
    inf: &InfluenceGrid,
    team: u8,
    flank_lane: usize,
    anchor_x: i32,
    push_dir: i32,
    nav_mc: u8,
) -> (i32, i32) {
    let target_sec = if flank_lane == 0 { 1usize } else { 3usize };
    let sec = s.map_spec().sectors[target_sec];
    let outer_y_t = if flank_lane == 0 {
        (sec.y_tiles - 14).clamp(16, 68)
    } else {
        (sec.y_tiles + 14).clamp(172, 224)
    };
    let anchor_tx = anchor_x / TILE_PX;
    let enemy_home_tx = s.map_spec().sectors[if team == 0 { 4 } else { 0 }].x_tiles;
    // Stage forward toward outer flank first; once abreast of mid-map, hook inward behind enemy flank!
    let target_tx = if (push_dir > 0 && anchor_tx < sec.x_tiles - 6) || (push_dir < 0 && anchor_tx > sec.x_tiles + 6) {
        (sec.x_tiles + push_dir * 6).clamp(18, MAP_W as i32 - 19)
    } else {
        ((sec.x_tiles + enemy_home_tx) / 2).clamp(18, MAP_W as i32 - 19)
    };
    let mut best = (target_tx * TILE_PX + 8, outer_y_t * TILE_PX + 8);
    let mut best_sc = i32::MIN;
    for dy in [-10i32, -4, 0, 4, 10] {
        for dx in [-8i32, 0, 8] {
            let tx = (target_tx + dx).clamp(8, MAP_W as i32 - 9);
            let ty = (outer_y_t + dy).clamp(8, MAP_H as i32 - 9);
            let tt = s.tile_type[(ty as usize) * MAP_W + (tx as usize)];
            if !is_tile_passable(nav_mc, tt) { continue; }
            let wx = tx * TILE_PX + 8;
            let wy = ty * TILE_PX + 8;
            let mut sc = 100 - inf.enemy_threat_at_px(wx, wy) * 2;
            if matches!(tt, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER) { sc += 35; }
            if tt == TERRAIN_ROAD { sc -= 20; }
            if sc > best_sc {
                best_sc = sc;
                best = (wx, wy);
            }
        }
    }
    best
}

// ============================================================================
// Role Predicates (Generalizes across ALL 92 Units & 3 Launch Factions!)
// ============================================================================

#[inline]
fn is_recon_uav(def: &UnitDef) -> bool {
    def.is_air && def.tab == TAB_REC
}

#[inline]
fn is_sead_unit(def: &UnitDef) -> bool {
    (def.traits & TRAIT_SEAD) != 0 || def.target_domain == TARGET_SEAD
}

#[inline]
fn is_attack_vtol(def: &UnitDef) -> bool {
    def.is_air && def.tab == TAB_VTL && !is_sead_unit(def) && def.target_domain != TARGET_AIR
}

#[inline]
fn is_air_interceptor(def: &UnitDef) -> bool {
    def.is_air && def.target_domain == TARGET_AIR
}

#[inline]
fn is_indirect_arty(def: &UnitDef) -> bool {
    (def.traits & TRAIT_INDIRECT_ARTY) != 0
}

#[inline]
fn is_radar_aa(def: &UnitDef) -> bool {
    (def.traits & TRAIT_RADAR_AA) != 0
}

/// All dedicated ground anti-air units across all 3 factions: Radar SAMs, Optical SAMs
/// (`AEGIS-SAM`, `ARROW-10`, `NEEDLE`), SPAAGs (`HALCYON`, `SHREDDER`, `BASILISK`), and Foot MANPADS (`LANCE`, `STING`, `VESPA`).
#[inline]
fn is_dedicated_aa(def: &UnitDef) -> bool {
    !def.is_air
        && (is_radar_aa(def)
            || (def.tab == TAB_AA && !def.is_jammer)
            || def.target_domain == TARGET_AIR)
}

#[inline]
fn is_jammer_role(def: &UnitDef) -> bool {
    def.is_jammer && !is_sead_unit(def) && !def.is_air
}

#[inline]
fn is_apc_carrier(def: &UnitDef) -> bool {
    // True unarmed/light troop buses: cap>=2 APCs (Bulwark, Box-Hauler, Carapace) OR cheap MG buggies (Fang).
    // Dedicated Combat IFVs (Razorback, Striker, Boar-2, Mole, AND Chimera Shade Hover-IFV!) are NOT APC buses!
    def.transport_cap >= 2
        || (def.transport_cap == 1
            && def.pen <= 4
            && def.cost < 70
            && def.special != SpecialKind::Subterranean)
}

#[inline]
fn is_combat_ifv(def: &UnitDef) -> bool {
    def.transport_cap > 0 && !is_apc_carrier(def)
}

#[inline]
fn is_heavy_armor(def: &UnitDef) -> bool {
    def.tab == TAB_ARM && !is_standoff_td_role(def)
}

#[inline]
fn is_foot_atgm(def: &UnitDef) -> bool {
    def.tab == TAB_INF && def.can_garrison && def.range_px >= 300 && def.pen >= 16
}

#[inline]
fn is_standoff_at(def: &UnitDef) -> bool {
    is_standoff_td_role(def) || is_foot_atgm(def)
}

#[inline]
fn is_recon_inf(def: &UnitDef) -> bool {
    (def.traits & TRAIT_SNIPER) != 0 || (def.tab == TAB_REC && def.can_garrison)
}

#[inline]
fn is_recon_veh(def: &UnitDef) -> bool {
    def.tab == TAB_REC && !def.is_air && !def.can_garrison
}

#[inline]
fn is_soft_target_weapon(def: &UnitDef) -> bool {
    matches!(def.dmg_family, DMG_NEURO_TOXIN | DMG_THERMOBARIC | DMG_EMP_PHASE)
        || (def.dmg_family == DMG_HE_BLAST && def.pen <= 5)
}

#[inline]
fn is_overseer_role(def: &UnitDef) -> bool {
    (def.traits & TRAIT_OVERSEER) != 0 && !def.is_command
}

#[inline]
fn is_anti_garrison_role(def: &UnitDef) -> bool {
    (def.traits & (TRAIT_THERMOBARIC | TRAIT_NEURO_TOXIN)) != 0 && !is_indirect_arty(def)
}

#[inline]
fn is_burrowable_soil(tt: u8) -> bool {
    matches!(tt, TERRAIN_OPEN | TERRAIN_LIGHT_COVER | TERRAIN_HYDRO_FARM)
}

/// Deterministic Deck Card Selector: returns `(card_slot, total_cost, lead_ut)` for highest-scoring
/// available card (`deck_rem > 0`, `cost <= max_cost`, `score > 0`).
fn pick_deck_card(
    s: &SimState,
    team: u8,
    max_cost: i32,
    score_fn: impl Fn(&UnitDef, Option<&UnitDef>) -> i32,
) -> Option<(usize, i32, u8)> {
    let t_idx = (team as usize) & 1;
    let card_cnt = (s.deck_card_cnt[t_idx].max(0) as usize).min(MAX_DECK_CARDS);
    let mut best: Option<(usize, i32, u8, i32)> = None;
    for slot in 0..card_cnt {
        if s.deck_rem[t_idx][slot] == 0 {
            continue;
        }
        let ut = s.deck_unit[t_idx][slot];
        if (ut as usize) >= NUM_UNIT_TYPES {
            continue;
        }
        let def = &UNIT_DEFS[ut as usize];
        let trn = s.deck_trn[t_idx][slot];
        let trn_def = if trn != NO_TRANSPORT
            && (trn as usize) < NUM_UNIT_TYPES
            && UNIT_DEFS[trn as usize].transport_cap > 0
        {
            Some(&UNIT_DEFS[trn as usize])
        } else {
            None
        };
        let total_cost = def.cost + trn_def.map_or(0, |td| td.cost);
        if total_cost > max_cost {
            continue;
        }
        let sc = score_fn(def, trn_def);
        if sc <= 0 {
            continue;
        }
        if best.is_none_or(|(_, _, _, bs)| sc > bs) {
            let lead_ut = trn_def.map_or(ut, |td| td.id);
            best = Some((slot, total_cost, lead_ut, sc));
        }
    }
    best.map(|(slot, cost, lead_ut, _)| (slot, cost, lead_ut))
}

enum BuyDecision {
    Buy(usize, i32, u8),
    Save,
    Skip,
}

/// Smart Economy Decision: buy highest-scoring affordable matching card now, OR deliberately
/// hold REQ (`Save`) if an important counter/signature unit in this deck is within `save_window` REQ!
fn pick_card_or_save(
    s: &SimState,
    team: u8,
    avail_req: i32,
    save_window: i32,
    score_fn: impl Fn(&UnitDef, Option<&UnitDef>) -> i32,
) -> BuyDecision {
    if let Some((slot, cost, lead)) = pick_deck_card(s, team, avail_req, &score_fn) {
        return BuyDecision::Buy(slot, cost, lead);
    }
    if save_window > 0 && avail_req < 230 {
        if pick_deck_card(s, team, avail_req + save_window, &score_fn).is_some() {
            return BuyDecision::Save;
        }
    }
    BuyDecision::Skip
}

// ============================================================================
// 10 Terrain-Driven, Platoon-Cohesive WARNO AI Deployment Doctrines
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
enum PltRole {
    ArmorFist,
    UrbanAssault,
    WoodsAmbush,
    RidgeOverwatch,
    RiverCav,
    ArtyHq,
    AirIads,
    ReconScreen,
}

#[derive(Clone, Copy)]
struct DeployProfile {
    reserve_req_pct: i32,       // % of 650 starting REQ kept banked for live counter-buys
    platoon_reserve_max: usize, // Max maneuver units per combat platoon held in rear cover reserve (0..=2)
    role_order: [u8; 9],        // Opening deck card purchase role priority
    stealth_overwatch: bool,    // Garrison/treeline stealth [H] for foot ATGM/MANPADS/HMG/Snipers
    cautious_depth: i32,        // Tile back-off from target sector center (3=aggressive .. 10=killbox)
    anchor_setback: i32,        // Tile setback from main_front_tx (0=forward .. 6=standoff)
    focus_terrain: u8,          // 0=MatchEach, 1=OpenHwy, 2=WoodsEdge, 3=UrbanBldg, 4=RidgeChoke, 5=RiverFlank, 6=FwdBlitz
}

#[inline]
fn is_foot_overwatch_role(def: &UnitDef) -> bool {
    def.can_garrison
        && !def.is_command
        && !def.is_supply
        && (def.target_domain == TARGET_AIR
            || def.dmg_family == DMG_HEAT_AT
            || matches!(def.code, "ATGM" | "RZR" | "HMR" | "KRT" | "LAT" | "IGLA" | "WSP" | "HMG" | "AGS" | "FLSH"))
}

#[inline]
fn is_standoff_td_role(def: &UnitDef) -> bool {
    def.tab == TAB_ARM
        && (def.chassis_kind == CHASSIS_VEH_TD
            || matches!(def.code, "ATD" | "ANV" | "STK" | "ATGMV")
            || (def.range_px >= 370 && def.front_armor <= 10))
}

#[inline]
fn eff_unit_platoon(s: &SimState, u: usize) -> usize {
    let p = s.u_platoon[u] as usize;
    if p < MAX_PLATOONS {
        p
    } else {
        default_platoon_for_unit(s.u_type[u]) as usize
    }
}

/// Resolve active Pre-Battle Deployment Doctrine (`AI_DEPLOY_*`, `1..=10`).
/// Obeys explicit `s.ai_deploy_plan[team]` if pinned; otherwise selects the best terrain & platoon
/// doctrine from `(map_id, my_faction, opponent_faction, deck_composition)` with ZERO maphack!
pub fn resolve_team_deploy_plan(s: &SimState, team: u8) -> u8 {
    let t_idx = (team as usize) & 1;
    let explicit = s.ai_deploy_plan[t_idx];
    if (1..NUM_AI_DEPLOYS as u8).contains(&explicit) {
        return explicit;
    }
    let card_cnt = (s.deck_card_cnt[t_idx].max(0) as usize).min(MAX_DECK_CARDS);
    if card_cnt == 0 {
        return match s.map_id % (NUM_MAPS as i32) {
            1 => AI_DEPLOY_WOODS_STALK,
            2 => AI_DEPLOY_RIDGE_OVW,
            _ => AI_DEPLOY_BROAD_FRONT,
        };
    }

    let mut tab_val = [0i32; NUM_TABS];
    let mut aff_val = [0i32; 5];
    let mut total_val = 0i32;
    let mut td_atgm_cards = 0i32;
    let mut infil_cards = 0i32;
    let mut air_aa_cards = 0i32;
    for slot in 0..card_cnt {
        let ut = s.deck_unit[t_idx][slot];
        if (ut as usize) >= NUM_UNIT_TYPES {
            continue;
        }
        let d = &UNIT_DEFS[ut as usize];
        let avail = s.deck_max[t_idx][slot].max(1) as i32;
        let v = d.cost * avail;
        tab_val[d.tab as usize] += v;
        aff_val[(d.terrain_affinity as usize).min(4)] += v;
        total_val += v;
        if is_standoff_td_role(d) || matches!(d.code, "ATGM" | "RZR" | "HMR" | "KRT") {
            td_atgm_cards += 1;
        }
        if d.deploy_tier == DEPLOY_INFILTRATE {
            infil_cards += 1;
        }
        if d.tab == TAB_AA || d.target_domain == TARGET_AIR {
            air_aa_cards += 1;
        }
    }
    let tv = total_val.max(1);
    let arm_pct = (tab_val[TAB_ARM as usize] * 100) / tv;
    let art_pct = (tab_val[TAB_ART as usize] * 100) / tv;
    let vtl_pct = (tab_val[TAB_VTL as usize] * 100) / tv;
    let wds_pct = (aff_val[AFFINITY_WOODS as usize] * 100) / tv;
    let urb_pct = (aff_val[AFFINITY_URBAN as usize] * 100) / tv;
    let amp_pct = (aff_val[AFFINITY_AMP as usize] * 100) / tv;
    let enemy_fac = s.team_faction_id(1 - team);
    let my_fac = s.team_faction_id(team);
    let map_mod = (s.map_id.max(0) as usize) % NUM_MAPS;

    // Empirically tuned from the 540-match 10x10 Deployment Strategy Round-Robin (`DS1`)!
    // Uses ONLY deck archetype, map geometry, and lobby-known opponent faction (ZERO maphack!).
    match my_fac {
        FACTION_CHIMERA => {
            // Match each Chimera specialist Regiment to its proven high-tempo terrain doctrine:
            // - Map 0 (Fulda Sprawl Urban Citadel): URBAN-FORT contests Bravo's +4 VP urban core cleanly!
            // - Map 1 (Black Forest): WOODS-STALK / BROAD-FRONT dominates dense timber!
            // - Map 2 (Blackout Airfield): RIVER-HOOK / BROAD-FRONT exploits open flank & canyon hooks!
            if vtl_pct >= 17 {
                AI_DEPLOY_AIR_CAV
            } else if art_pct >= 15 {
                AI_DEPLOY_SIEGE_PREP
            } else if map_mod == 0 {
                AI_DEPLOY_URBAN_FORT
            } else if map_mod == 2 && (amp_pct >= 16 || arm_pct >= 20) {
                AI_DEPLOY_RIVER_HOOK
            } else if wds_pct >= 28 && map_mod == 1 {
                AI_DEPLOY_WOODS_STALK
            } else {
                AI_DEPLOY_BROAD_FRONT
            }
        }
        FACTION_AEGIS => {
            // Empirically proven from DS1 + Gen 4 A/B runs:
            //  - URBAN-FORT scores 51% vs Chimera & 66% overall in Gen 4!
            //  - SIEGE-PREP & RES-ELASTIC hold Ferrum-9 spearheads without over-extending wheeled units into rivers!
            if vtl_pct >= 17 {
                AI_DEPLOY_AIR_CAV
            } else if art_pct >= 14 || (enemy_fac == FACTION_FERRUM && art_pct >= 11) {
                AI_DEPLOY_SIEGE_PREP
            } else if enemy_fac == FACTION_CHIMERA && map_mod != 1 {
                AI_DEPLOY_URBAN_FORT
            } else if arm_pct >= 30 && map_mod != 1 {
                AI_DEPLOY_SPEARHEAD
            } else if urb_pct >= 32 {
                AI_DEPLOY_URBAN_FORT
            } else if wds_pct >= 30 && map_mod == 1 {
                AI_DEPLOY_WOODS_STALK
            } else if enemy_fac == FACTION_FERRUM && map_mod == 0 {
                AI_DEPLOY_URBAN_FORT
            } else if enemy_fac == FACTION_FERRUM {
                AI_DEPLOY_RESERVE_ELAST
            } else {
                AI_DEPLOY_BROAD_FRONT
            }
        }
        _ => {
            // FERRUM-9: DS1 proved URBAN-FORT (62% vs AEGIS, 77% vs Chimera), SPEARHEAD (87% Fulda),
            // BROAD-FRONT (75% Forest), and SIEGE-PREP (68-72% Siege Regiments) lead Ferrum!
            if art_pct >= 14 {
                AI_DEPLOY_SIEGE_PREP
            } else if arm_pct >= 31 && map_mod == 0 {
                AI_DEPLOY_SPEARHEAD
            } else if urb_pct >= 34 || (enemy_fac == FACTION_AEGIS && map_mod != 1) {
                AI_DEPLOY_URBAN_FORT
            } else if map_mod == 1 {
                AI_DEPLOY_BROAD_FRONT
            } else if td_atgm_cards >= 6 && arm_pct < 26 {
                AI_DEPLOY_RIDGE_OVW
            } else if infil_cards >= 4 {
                AI_DEPLOY_FWD_BLITZ
            } else if air_aa_cards >= 6 {
                AI_DEPLOY_URBAN_FORT
            } else {
                AI_DEPLOY_SPEARHEAD
            }
        }
    }
}

/// Build the opening procurement & terrain-posture profile for `plan_id`, with honest lobby-level
/// opponent-faction tuning (ZERO maphack: only uses opponent faction identity!).
fn deploy_profile(plan_id: u8, enemy_fac: u8) -> DeployProfile {
    // Role IDs for Stage 0 buys:
    //  0=Mechanized Inf+Transport, 1=Ground Recon/Sniper/GSR, 2=Heavy Armor/MBT,
    //  3=Foot CQB/Overseer/Woods Inf, 4=Recon UAV, 5=AA/SAM/MANPADS,
    //  6=Indirect Arty / Infiltrator, 7=Attack VTOL/CAP/SEAD, 8=KE-TD / ATGM Anti-Armor, 9=Command CV
    let mut dp = match plan_id {
        AI_DEPLOY_SPEARHEAD => DeployProfile {
            reserve_req_pct: 14,
            platoon_reserve_max: 1,
            role_order: [2, 0, 2, 5, 1, 9, 8, 3, 4],
            stealth_overwatch: false,
            cautious_depth: 3,
            anchor_setback: 0,
            focus_terrain: 1,
        },
        AI_DEPLOY_WOODS_STALK => DeployProfile {
            reserve_req_pct: 15,
            platoon_reserve_max: 1,
            role_order: [0, 2, 1, 9, 8, 5, 3, 4, 6],
            stealth_overwatch: false,
            cautious_depth: 2,
            anchor_setback: 0,
            focus_terrain: 2,
        },
        AI_DEPLOY_URBAN_FORT => DeployProfile {
            reserve_req_pct: 16,
            platoon_reserve_max: 1,
            role_order: [0, 2, 3, 5, 8, 1, 6, 9, 4],
            stealth_overwatch: true,
            cautious_depth: 4,
            anchor_setback: 1,
            focus_terrain: 3,
        },
        AI_DEPLOY_RIDGE_OVW => DeployProfile {
            reserve_req_pct: 18,
            platoon_reserve_max: 1,
            role_order: [2, 0, 8, 5, 1, 8, 9, 4, 6],
            stealth_overwatch: true,
            cautious_depth: 4,
            anchor_setback: 1,
            focus_terrain: 4,
        },
        AI_DEPLOY_RIVER_HOOK => DeployProfile {
            reserve_req_pct: 16,
            platoon_reserve_max: 1,
            role_order: [2, 0, 5, 9, 1, 8, 6, 7, 4],
            stealth_overwatch: false,
            cautious_depth: 3,
            anchor_setback: 1,
            focus_terrain: 5,
        },
        AI_DEPLOY_FWD_BLITZ => DeployProfile {
            reserve_req_pct: 14,
            platoon_reserve_max: 0,
            role_order: [0, 2, 6, 0, 5, 1, 9, 7, 4],
            stealth_overwatch: false,
            cautious_depth: 3,
            anchor_setback: 0,
            focus_terrain: 6,
        },
        AI_DEPLOY_AIR_CAV => DeployProfile {
            reserve_req_pct: 16,
            platoon_reserve_max: 1,
            role_order: [2, 0, 7, 5, 4, 1, 7, 9, 8],
            stealth_overwatch: true,
            cautious_depth: 4,
            anchor_setback: 1,
            focus_terrain: 0,
        },
        AI_DEPLOY_SIEGE_PREP => DeployProfile {
            reserve_req_pct: 15,
            platoon_reserve_max: 1,
            role_order: [2, 0, 5, 6, 1, 9, 8, 3, 4],
            stealth_overwatch: false,
            cautious_depth: 3,
            anchor_setback: 0,
            focus_terrain: 3,
        },
        AI_DEPLOY_RESERVE_ELAST => DeployProfile {
            reserve_req_pct: 22,
            platoon_reserve_max: 2,
            role_order: [2, 0, 8, 5, 1, 9, 4, 3, 6],
            stealth_overwatch: true,
            cautious_depth: 4,
            anchor_setback: 1,
            focus_terrain: 0,
        },
        _ => DeployProfile {
            // AI_DEPLOY_BROAD_FRONT (terrain-matched combined-arms across all 3 lanes!)
            reserve_req_pct: 18,
            platoon_reserve_max: 1,
            role_order: [0, 2, 1, 5, 8, 3, 4, 9, 6],
            stealth_overwatch: true,
            cautious_depth: 4,
            anchor_setback: 1,
            focus_terrain: 0,
        },
    };

    // Opponent-faction lobby intelligence (authentic WARNO pre-battle intel, zero maphack!):
    match enemy_fac {
        FACTION_CHIMERA => {
            // Expect stealth woods infiltrators & Nightjar/Locust air -> bump GSR/Recon (1) & Flak/Optical AA (5)!
            if dp.role_order[2] != 1 && dp.role_order[2] != 5 {
                dp.role_order[6] = 1;
            }
            if dp.role_order[3] != 5 {
                dp.role_order[7] = 5;
            }
        }
        FACTION_FERRUM => {
            // Expect heavy ERA Moloch armor & Husk swarms -> bump KE-TD/ATGM (8) & CQB/Anti-horde (3)!
            if dp.role_order[1] != 8 && dp.role_order[2] != 8 {
                dp.role_order[5] = 8;
            }
        }
        _ => {
            // vs AEGIS: expect precision rail-armor, smoke & Kestrel gunships -> keep AA (5) & KE-AP/Arty (8/6) live!
            if dp.role_order[3] != 5 && dp.role_order[4] != 5 {
                dp.role_order[6] = 5;
            }
        }
    }
    dp
}

/// Classify a Platoon's organic combined-arms tactical role from its active member units.
fn classify_platoon_role(s: &SimState, units: &[usize], plt_idx: usize) -> PltRole {
    let mut armor_v = 0i32;
    let mut urban_v = 0i32;
    let mut woods_v = 0i32;
    let mut ovw_v = 0i32;
    let mut cav_v = 0i32;
    let mut air_v = 0i32;
    let mut rec_v = 0i32;
    let mut arty_v = 0i32;

    for &u in units {
        let d = &UNIT_DEFS[s.u_type[u] as usize];
        if is_indirect_arty(d) || d.is_supply {
            arty_v += 90;
        }
        if d.is_air && d.tab == TAB_VTL {
            air_v += 130;
        } else if d.tab == TAB_REC {
            rec_v += 95;
            if d.terrain_affinity == AFFINITY_WOODS { woods_v += 45; }
            if d.terrain_affinity == AFFINITY_AMP || d.speed_fp >= 440 { cav_v += 45; }
        }
        if is_standoff_td_role(d) || is_foot_overwatch_role(d) || is_jammer_role(d) {
            ovw_v += 105;
        }
        if d.tab == TAB_ARM && !is_standoff_td_role(d) {
            if d.front_armor >= 11 || d.cost >= 145 {
                armor_v += 135;
            } else if d.terrain_affinity == AFFINITY_AMP || d.speed_fp >= 440 {
                cav_v += 110;
            } else if d.terrain_affinity == AFFINITY_URBAN || d.dmg_family == DMG_THERMOBARIC {
                urban_v += 95;
            } else if d.terrain_affinity == AFFINITY_WOODS {
                woods_v += 85;
                armor_v += 55;
            } else {
                armor_v += 130;
            }
        }
        if d.tab == TAB_INF {
            if d.deploy_tier == DEPLOY_INFILTRATE || d.special == SpecialKind::Subterranean {
                cav_v += 85;
                woods_v += 45;
            } else if d.terrain_affinity == AFFINITY_WOODS {
                woods_v += 100;
            } else if d.terrain_affinity == AFFINITY_URBAN || is_apc_carrier(d) || is_combat_ifv(d) {
                urban_v += 95;
            } else if d.terrain_affinity == AFFINITY_AMP {
                cav_v += 75;
            }
        }
    }

    let scores = [
        (armor_v + if plt_idx == 0 { 35 } else { 0 }, PltRole::ArmorFist),
        (urban_v + if plt_idx == 1 { 35 } else { 0 }, PltRole::UrbanAssault),
        (woods_v + if plt_idx == 2 { 30 } else { 0 }, PltRole::WoodsAmbush),
        (ovw_v + if plt_idx == 3 { 35 } else { 0 }, PltRole::RidgeOverwatch),
        (cav_v + if plt_idx == 4 { 20 } else { 0 }, PltRole::RiverCav),
        (arty_v + if plt_idx == 5 { 30 } else { 0 }, PltRole::ArtyHq),
        (air_v + if plt_idx == 6 { 35 } else { 0 }, PltRole::AirIads),
        (rec_v, PltRole::ReconScreen),
    ];
    scores.into_iter().max_by_key(|&(sc, _)| sc).map(|(_, r)| r).unwrap_or(PltRole::ArmorFist)
}

/// Map a Platoon's organic role + active Deployment Doctrine onto the best lane (`0=N, 1=C, 2=S`)
/// of the active 240x240 theater — combining authentic terrain-affinity matching with team-symmetric
/// near-flank (`near_lane`) vs far-flank (`far_lane`) awareness so neither side throws its Armor/CV
/// blindly into the enemy's backyard!
fn pick_platoon_lane(
    map_id: i32,
    role: PltRole,
    deploy_plan: u8,
    axis_lanes: [usize; 3],
    near_lane: usize,
    far_lane: usize,
    plt_idx: usize,
) -> usize {
    let m = (map_id.max(0) as usize) % NUM_MAPS;
    let (open_lane, urban_lane, woods_lane, river_lane) = match m {
        0 => (0usize, 1usize, 2usize, 2usize),
        1 => (near_lane, 1usize, near_lane, far_lane),
        _ => (1usize, 1usize, 0usize, 2usize),
    };
    let armor_open = if open_lane == far_lane { 1 } else { open_lane };
    // Never march slow foot Woodland Ambush squads 100 tiles into the enemy's backyard (`far_lane`)!
    // When a map's primary forest flank lies on the opponent's home corner, anchor Woodland Ambush on
    // our own side's near-flank or central forest treelines so both sides stay 100% symmetric!
    let safe_woods = if woods_lane == far_lane { near_lane } else { woods_lane };
    let safe_river = if river_lane == far_lane { far_lane } else { river_lane };

    match deploy_plan {
        AI_DEPLOY_SPEARHEAD => match role {
            PltRole::ArmorFist => if axis_lanes[0] != far_lane { axis_lanes[0] } else { 1 },
            PltRole::UrbanAssault => urban_lane,
            PltRole::WoodsAmbush => safe_woods,
            PltRole::RiverCav => far_lane,
            PltRole::RidgeOverwatch => near_lane,
            PltRole::AirIads => axis_lanes[0],
            _ => axis_lanes[plt_idx % 3],
        },
        AI_DEPLOY_WOODS_STALK => match role {
            PltRole::WoodsAmbush => safe_woods,
            PltRole::ArmorFist => urban_lane,
            PltRole::UrbanAssault => urban_lane,
            PltRole::RidgeOverwatch => near_lane,
            PltRole::RiverCav => far_lane,
            PltRole::ReconScreen => safe_woods,
            _ => near_lane,
        },
        AI_DEPLOY_URBAN_FORT => match role {
            PltRole::UrbanAssault => urban_lane,
            PltRole::ArmorFist => near_lane,
            PltRole::RidgeOverwatch => urban_lane,
            PltRole::WoodsAmbush => safe_woods,
            PltRole::RiverCav => far_lane,
            _ => urban_lane,
        },
        AI_DEPLOY_RIDGE_OVW => match role {
            PltRole::RidgeOverwatch => near_lane,
            PltRole::ArmorFist => 1,
            PltRole::UrbanAssault => urban_lane,
            PltRole::WoodsAmbush => safe_woods,
            PltRole::RiverCav => far_lane,
            _ => axis_lanes[plt_idx % 3],
        },
        AI_DEPLOY_RIVER_HOOK => match role {
            PltRole::RiverCav => safe_river,
            PltRole::AirIads => urban_lane,
            PltRole::WoodsAmbush => safe_woods,
            PltRole::UrbanAssault => urban_lane,
            PltRole::ArmorFist => urban_lane,
            PltRole::RidgeOverwatch => near_lane,
            _ => axis_lanes[plt_idx % 3],
        },
        AI_DEPLOY_FWD_BLITZ => match role {
            PltRole::UrbanAssault => urban_lane,
            PltRole::ArmorFist => near_lane,
            PltRole::WoodsAmbush => safe_woods,
            PltRole::RidgeOverwatch => near_lane,
            PltRole::RiverCav => far_lane,
            _ => axis_lanes[plt_idx % 3],
        },
        AI_DEPLOY_AIR_CAV => match role {
            PltRole::AirIads | PltRole::ReconScreen => urban_lane,
            PltRole::RiverCav => far_lane,
            PltRole::UrbanAssault => urban_lane,
            PltRole::WoodsAmbush => safe_woods,
            PltRole::ArmorFist => urban_lane,
            _ => near_lane,
        },
        AI_DEPLOY_SIEGE_PREP => match role {
            PltRole::UrbanAssault => urban_lane,
            PltRole::ArmorFist => near_lane,
            PltRole::RidgeOverwatch => urban_lane,
            PltRole::ReconScreen => axis_lanes[0],
            PltRole::WoodsAmbush => safe_woods,
            PltRole::RiverCav => far_lane,
            _ => 1,
        },
        _ => match role {
            PltRole::ArmorFist => near_lane,
            PltRole::UrbanAssault => urban_lane,
            PltRole::WoodsAmbush => safe_woods,
            PltRole::RidgeOverwatch => armor_open,
            PltRole::RiverCav => far_lane,
            PltRole::AirIads => axis_lanes[0],
            PltRole::ReconScreen => axis_lanes[plt_idx % 3],
            PltRole::ArtyHq => 1,
        },
    }
}

/// Find the best enemy-facing woodland treeline edge (`TERRAIN_DENSE_COVER`/`LIGHT_COVER`) with open sightline ahead!
fn find_woods_edge_anchor(s: &SimState, team: u8, min_tx: i32, max_tx: i32, lane_ty: i32, nav_mc: u8) -> (i32, i32) {
    let lo_tx = min_tx.clamp(4, MAP_W as i32 - 5);
    let hi_tx = max_tx.clamp(lo_tx, MAP_W as i32 - 5);
    let lo_ty = (lane_ty - 24).clamp(6, MAP_H as i32 - 7);
    let hi_ty = (lane_ty + 24).clamp(lo_ty, MAP_H as i32 - 7);
    let push_dir: i32 = if team == 0 { 1 } else { -1 };

    let mut best = (((lo_tx + hi_tx) / 2) * TILE_PX + 8, lane_ty.clamp(6, MAP_H as i32 - 7) * TILE_PX + 8);
    let mut best_sc = i32::MIN;
    let mut ty = lo_ty;
    while ty <= hi_ty {
        let mut tx = lo_tx;
        while tx <= hi_tx {
            let idx = (ty as usize) * MAP_W + (tx as usize);
            let tt = s.tile_type[idx];
            if is_tile_passable(nav_mc, tt) && tt != TERRAIN_WATER {
                let cov = match tt {
                    TERRAIN_DENSE_COVER => 950,
                    TERRAIN_LIGHT_COVER => 680,
                    TERRAIN_RUIN => 420,
                    _ => 0,
                };
                // Reward true treeline edges: tile 3 steps toward enemy is open/road (clear firing lane!)
                let ahead_tx = (tx + push_dir * 3).clamp(2, MAP_W as i32 - 3) as usize;
                let ahead_tt = s.tile_type[(ty as usize) * MAP_W + ahead_tx];
                let edge_sight = if cov > 0 && matches!(ahead_tt, TERRAIN_OPEN | TERRAIN_ROAD | TERRAIN_HYDRO_FARM | TERRAIN_PLAZA) {
                    460
                } else {
                    0
                };
                let fwd = if team == 0 { tx } else { MAP_W as i32 - 1 - tx };
                let sc = cov + edge_sight + (s.tile_elev[idx] as i32) * 280 + fwd * 24 - (ty - lane_ty).abs() * 14;
                if sc > best_sc {
                    best_sc = sc;
                    best = (tx * TILE_PX + 8, ty * TILE_PX + 8);
                }
            }
            tx += 2;
        }
        ty += 2;
    }
    best
}

/// Find the best elevated ridge / choke-overlook cover anchor inside `[min_tx, max_tx]`!
fn find_ridge_choke_anchor(s: &SimState, team: u8, min_tx: i32, max_tx: i32, lane_ty: i32, nav_mc: u8) -> (i32, i32) {
    let lo_tx = min_tx.clamp(4, MAP_W as i32 - 5);
    let hi_tx = max_tx.clamp(lo_tx, MAP_W as i32 - 5);
    let lo_ty = (lane_ty - 26).clamp(6, MAP_H as i32 - 7);
    let hi_ty = (lane_ty + 26).clamp(lo_ty, MAP_H as i32 - 7);

    let mut best = (((lo_tx + hi_tx) / 2) * TILE_PX + 8, lane_ty.clamp(6, MAP_H as i32 - 7) * TILE_PX + 8);
    let mut best_sc = i32::MIN;
    let mut ty = lo_ty;
    while ty <= hi_ty {
        let mut tx = lo_tx;
        while tx <= hi_tx {
            let idx = (ty as usize) * MAP_W + (tx as usize);
            let tt = s.tile_type[idx];
            if is_tile_passable(nav_mc, tt) && tt != TERRAIN_WATER {
                let elev = (s.tile_elev[idx] as i32) * 1150;
                let cov = match tt {
                    TERRAIN_DENSE_COVER => 560,
                    TERRAIN_LIGHT_COVER | TERRAIN_RUIN => 460,
                    TERRAIN_ROAD => -120,
                    _ => 120,
                };
                // Bonus if overlooking a nearby road/ford/water choke within 6 tiles
                let mut near_choke = 0;
                for &dy in &[-5i32, 0, 5] {
                    let cy = (ty + dy).clamp(2, MAP_H as i32 - 3) as usize;
                    let ctt = s.tile_type[cy * MAP_W + (tx as usize)];
                    if matches!(ctt, TERRAIN_ROAD | TERRAIN_FORD | TERRAIN_WATER) {
                        near_choke = 340;
                        break;
                    }
                }
                let fwd = if team == 0 { tx } else { MAP_W as i32 - 1 - tx };
                let sc = elev + cov + near_choke + fwd * 18 - (ty - lane_ty).abs() * 14;
                if sc > best_sc {
                    best_sc = sc;
                    best = (tx * TILE_PX + 8, ty * TILE_PX + 8);
                }
            }
            tx += 2;
        }
        ty += 2;
    }
    best
}

/// Occupancy-aware dispersed cover anchor for live mid-battle positioning (empty APCs, AA, TDs, GSR):
/// - Searches a disciplined `±12` tile vertical band so North/Center/South lane dispersion is actually honored.
/// - Strongly penalizes any tile within `min_sep_px` of another friendly ground vehicle's position OR move target,
///   eliminating single-tile cover magnets and bridgehead parking-lot pile-ups!
#[allow(clippy::too_many_arguments)]
fn find_dispersed_cover_anchor(
    s: &SimState,
    team: u8,
    exclude_u: usize,
    min_tx: i32,
    max_tx: i32,
    lane_ty: i32,
    nav_mc: u8,
    prefer_ridge: bool,
    min_sep_px: i32,
) -> (i32, i32) {
    let lo_tx = min_tx.clamp(5, MAP_W as i32 - 6);
    let hi_tx = max_tx.clamp(lo_tx, MAP_W as i32 - 6);
    let lo_ty = (lane_ty - 12).clamp(6, MAP_H as i32 - 7);
    let hi_ty = (lane_ty + 12).clamp(lo_ty, MAP_H as i32 - 7);
    let push_dir: i32 = if team == 0 { 1 } else { -1 };

    // Collect friendly ground vehicle positions & active destinations in this broad neighborhood once!
    let box_min_x = lo_tx * TILE_PX - min_sep_px - 32;
    let box_max_x = hi_tx * TILE_PX + min_sep_px + 32;
    let box_min_y = lo_ty * TILE_PX - min_sep_px - 32;
    let box_max_y = hi_ty * TILE_PX + min_sep_px + 32;
    let mut occupied: [(i32, i32, bool); 48] = [(0, 0, false); 48];
    let mut occ_cnt = 0usize;
    let self_is_apc = is_apc_carrier(&UNIT_DEFS[s.u_type[exclude_u] as usize]);
    for o in 0..MAX_UNITS {
        if o == exclude_u || s.u_active[o] == 0 || s.u_team[o] != team { continue; }
        if matches!(s.u_state[o], STATE_EMBARKED | STATE_GARRISONED | STATE_ROUTED) { continue; }
        let od = &UNIT_DEFS[s.u_type[o] as usize];
        if od.is_air || od.move_class == MOVE_INFANTRY { continue; }
        let same_apc = self_is_apc && is_apc_carrier(od);
        let ox = s.u_x[o] >> FP_SHIFT;
        let oy = s.u_y[o] >> FP_SHIFT;
        if ox >= box_min_x && ox <= box_max_x && oy >= box_min_y && oy <= box_max_y && occ_cnt < 48 {
            occupied[occ_cnt] = (ox, oy, same_apc);
            occ_cnt += 1;
        }
        if matches!(s.u_state[o], STATE_MOVE | STATE_ATTACK_MOVE) && occ_cnt < 48 {
            let txp = s.u_target_x[o] >> FP_SHIFT;
            let typ = s.u_target_y[o] >> FP_SHIFT;
            if dist_sq_px(ox, oy, txp, typ) > 40 * 40
                && txp >= box_min_x && txp <= box_max_x && typ >= box_min_y && typ <= box_max_y
            {
                occupied[occ_cnt] = (txp, typ, same_apc);
                occ_cnt += 1;
            }
        }
    }

    let sep_sq = (min_sep_px as i64) * (min_sep_px as i64);
    let tight_sq = ((min_sep_px * 3 / 5).max(68) as i64).pow(2);

    let mut best = (((lo_tx + hi_tx) / 2) * TILE_PX + 8, lane_ty.clamp(6, MAP_H as i32 - 7) * TILE_PX + 8);
    let mut best_sc = i32::MIN;
    let mut ty = lo_ty;
    while ty <= hi_ty {
        let mut tx = lo_tx;
        while tx <= hi_tx {
            let idx = (ty as usize) * MAP_W + (tx as usize);
            let tt = s.tile_type[idx];
            if is_tile_passable(nav_mc, tt) && tt != TERRAIN_WATER && tt != TERRAIN_FORD {
                let px = tx * TILE_PX + 8;
                let py = ty * TILE_PX + 8;
                let mut sc = if prefer_ridge {
                    let elev = (s.tile_elev[idx] as i32) * 900;
                    let cov = match tt {
                        TERRAIN_DENSE_COVER => 520,
                        TERRAIN_LIGHT_COVER | TERRAIN_RUIN => 420,
                        TERRAIN_ROAD => -220,
                        _ => 110,
                    };
                    elev + cov
                } else {
                    let cov = match tt {
                        TERRAIN_DENSE_COVER => 780,
                        TERRAIN_LIGHT_COVER => 560,
                        TERRAIN_RUIN => 380,
                        TERRAIN_ROAD => -240,
                        _ => 60,
                    };
                    let ahead_tx = (tx + push_dir * 3).clamp(2, MAP_W as i32 - 3) as usize;
                    let ahead_tt = s.tile_type[(ty as usize) * MAP_W + ahead_tx];
                    let edge_sight = if cov > 200 && matches!(ahead_tt, TERRAIN_OPEN | TERRAIN_ROAD | TERRAIN_HYDRO_FARM | TERRAIN_PLAZA) {
                        340
                    } else {
                        0
                    };
                    cov + edge_sight + (s.tile_elev[idx] as i32) * 240
                };
                // Avoid hugging deep riverbanks/bridges when parking idle support/APC vehicles!
                let mut near_water = false;
                for &(dx, dy) in &[(2i32, 0i32), (-2, 0), (0, 2), (0, -2)] {
                    let nx = (tx + dx).clamp(0, MAP_W as i32 - 1) as usize;
                    let ny = (ty + dy).clamp(0, MAP_H as i32 - 1) as usize;
                    if s.tile_type[ny * MAP_W + nx] == TERRAIN_WATER {
                        near_water = true;
                        break;
                    }
                }
                if near_water {
                    sc -= 380;
                }
                // Deterministic per-unit tie-breaker so siblings never tie on the exact same pixel
                let unit_jitter = ((((exclude_u as i32).wrapping_mul(37) ^ (tx * 13 + ty * 29)) & 31) - 16) * 4;
                sc += unit_jitter - (ty - lane_ty).abs() * 24 - (tx - (lo_tx + hi_tx) / 2).abs() * 14;

                // Strong anti-clump occupancy penalty against all friendly ground vehicles & active targets!
                for k in 0..occ_cnt {
                    let (ox, oy, same_apc) = occupied[k];
                    let d2 = dist_sq_px(px, py, ox, oy);
                    if d2 < tight_sq {
                        sc -= if same_apc { 3800 } else { 2200 };
                    } else if d2 < sep_sq {
                        sc -= if same_apc { 1850 } else { 950 };
                    }
                }

                if sc > best_sc {
                    best_sc = sc;
                    best = (px, py);
                }
            }
            tx += 2;
        }
        ty += 2;
    }
    best
}

/// Find a wide, unobstructed highway/open-ground armor staging anchor (avoids dense forest bottlenecks!).
fn find_highway_open_anchor(s: &SimState, team: u8, min_tx: i32, max_tx: i32, lane_ty: i32, nav_mc: u8) -> (i32, i32) {
    let lo_tx = min_tx.clamp(4, MAP_W as i32 - 5);
    let hi_tx = max_tx.clamp(lo_tx, MAP_W as i32 - 5);
    let lo_ty = (lane_ty - 20).clamp(6, MAP_H as i32 - 7);
    let hi_ty = (lane_ty + 20).clamp(lo_ty, MAP_H as i32 - 7);

    let mut best = (((lo_tx + hi_tx) / 2) * TILE_PX + 8, lane_ty.clamp(6, MAP_H as i32 - 7) * TILE_PX + 8);
    let mut best_sc = i32::MIN;
    let mut ty = lo_ty;
    while ty <= hi_ty {
        let mut tx = lo_tx;
        while tx <= hi_tx {
            let idx = (ty as usize) * MAP_W + (tx as usize);
            let tt = s.tile_type[idx];
            if is_tile_passable(nav_mc, tt) && tt != TERRAIN_WATER {
                let open_val = match tt {
                    TERRAIN_ROAD => 720,
                    TERRAIN_OPEN | TERRAIN_PLAZA | TERRAIN_INDUSTRIAL => 520,
                    TERRAIN_HYDRO_FARM => 360,
                    TERRAIN_DENSE_COVER => -550,
                    _ => 120,
                };
                let fwd = if team == 0 { tx } else { MAP_W as i32 - 1 - tx };
                let sc = open_val + (s.tile_elev[idx] as i32) * 260 + fwd * 28 - (ty - lane_ty).abs() * 16;
                if sc > best_sc {
                    best_sc = sc;
                    best = (tx * TILE_PX + 8, ty * TILE_PX + 8);
                }
            }
            tx += 2;
        }
        ty += 2;
    }
    best
}

/// Find the best unoccupied/friendly multi-story overwatch building inside `[min_tx, max_tx]` near `lane_ty`.
fn find_overwatch_building(
    s: &SimState,
    team: u8,
    min_tx: i32,
    max_tx: i32,
    lane_ty: i32,
    prefer_fwd: bool,
) -> Option<usize> {
    let nb = (s.bldg_count as usize).min(MAX_BUILDINGS);
    let lane_y = lane_ty * TILE_PX;
    let mut best: Option<(usize, i32)> = None;
    for b in 0..nb {
        if s.b_active[b] == 0 || s.b_occ_cnt[b] >= s.b_cap[b] { continue; }
        if s.b_team[b] != -1 && s.b_team[b] != team as i8 { continue; }
        let bx0 = s.b_x[b] as i32;
        let bx1 = bx0 + s.b_w[b] as i32 - 1;
        if bx0 < min_tx || bx1 > max_tx { continue; }
        let (bcx, bcy) = s.building_center_px(b);
        let btx = bcx / TILE_PX;
        let fwd_depth = if team == 0 { btx } else { MAP_W as i32 - 1 - btx };
        let fwd_band = if prefer_fwd && fwd_depth >= 50 { 3200 } else { 0 };
        let stories = s.b_stories[b] as i32;
        let elev = s.building_base_elev(b) as i32;
        let occ_pen = if s.b_occ_cnt[b] > 0 { 1600 } else { 0 };
        let score = fwd_band + stories * 2500 + elev * 1800 + fwd_depth * 62 - (bcy - lane_y).abs() * 4 - occ_pen;
        if best.is_none_or(|(_, bs)| score > bs) {
            best = Some((b, score));
        }
    }
    best.map(|(b, _)| b)
}

/// Deterministic asymmetric WARNO pre-battle deployment & opening-order planner.
/// Flushes ALL remaining deployment steps instantaneously (used by headless tests, `balance_sim`,
/// and when `[SPACE] LAUNCH BATTLE` is pressed early before paced AI deployment finishes!).
pub fn run_deploy_phase_ai(sim: &mut Simulation, s: &mut SimState, team: u8) {
    if s.phase != PHASE_DEPLOY {
        return;
    }
    let t_idx = (team as usize) & 1;
    let bit = 1i32 << t_idx;
    if (s.deploy_ai_done & bit) != 0 {
        return;
    }
    for _ in 0..96 {
        if (s.deploy_ai_done & bit) != 0 {
            break;
        }
        step_deploy_phase_ai(sim, s, team);
    }
    s.deploy_ai_done |= bit;
}

/// Emit a subtle deploy pulse ring + tactical label during paced live AI deployment.
#[inline]
fn emit_deploy_ping(sim: &mut Simulation, s: &SimState, team: u8, wx: i32, wy: i32, label: &'static str) {
    if s.deploy_pace_ticks > 0 && sim.emit_visual_events {
        sim.push_event(VEV_GARRISON, team, wx, wy, 0, 0, 0, "");
        if !label.is_empty() {
            sim.push_event(VEV_FLOAT_TEXT, team, wx, wy, 0, 0, 0, label);
        }
    }
}

/// Execute ONE visible, deterministic paced deployment step for `team` during `PHASE_DEPLOY`!
/// Live-state 4-stage Platoon-Cohesive Terrain Deployment Machine stored directly in `SimState`:
///   Stage 0: Doctrine + Opponent-Aware Deck Call-In Reinforcements (1 card per beat, preserving platoon reserves!)
///   Stage 1: Home HQ CV Garrison + Rear Artillery/Supply/Radar-SAM Firebase (1 beat each)
///   Stage 2: Platoon-by-Platoon Combined-Arms Placement (`0..MAX_PLATOONS`, 1 active Platoon per beat!):
///            Each Platoon stays TOGETHER on its advantageous terrain anchor (`[WDS]` treeline, `[URB]` town,
///            `[OPN]` highway, `RIDGE` choke, `[AMP]` river flank) with internal combined-arms echelons:
///            (A) Forward Recon/Infil & Stealth ATGM/MANPADS Overwatch,
///            (B) Same-Platoon Embarked Transports (`CMD_UNLOAD_AT`) + Assault Core in `platoon_form` + staggered KE-TDs,
///            (C) Organic Platoon Support (`AA`, `EW`, `CV`, `Overseer`, `Field Supply/Salvage`) trailing 5-7 tiles behind,
///            (D) Staged Platoon Tactical Reserve (`0..=2` units max per combat platoon, tucked 11-14 tiles behind in cover!)
///   Stage 3: Cleanup / Safety Finish (`deploy_ai_done |= 1 << team`)!
pub fn step_deploy_phase_ai(sim: &mut Simulation, s: &mut SimState, team: u8) {
    if s.phase != PHASE_DEPLOY {
        return;
    }
    let t_idx = (team as usize) & 1;
    let bit = 1i32 << t_idx;
    if (s.deploy_ai_done & bit) != 0 {
        return;
    }

    let strat_id = resolve_team_strategy(s, team);
    let deploy_plan = resolve_team_deploy_plan(s, team);
    s.ai_dyn_deploy[t_idx] = deploy_plan;
    let enemy_fac = s.team_faction_id(1 - team);
    let dp = deploy_profile(deploy_plan, enemy_fac);

    let push_dir: i32 = if team == 0 { 1 } else { -1 };
    let face_enemy: i16 = if team == 0 { 0 } else { 128 };
    let spec = s.map_spec();
    let sectors = spec.sectors;
    let entries = if team == 0 { spec.blue_entry } else { spec.red_entry };
    let home_sec = if team == 0 { 0usize } else { 4usize };
    let axis_id = resolve_team_axis(s, team, strat_id);
    let axis_secs = axis_sector_order(s, team, home_sec, axis_id);
    let axis_lanes = [
        sector_to_entry_lane(axis_secs[0]),
        sector_to_entry_lane(axis_secs[1]),
        sector_to_entry_lane(axis_secs[2]),
    ];

    let (main_min_tx, main_max_tx) = deploy_max_x(team, DEPLOY_MAIN);
    let (recon_min_tx, recon_max_tx) = deploy_max_x(team, DEPLOY_RECON);
    let (infil_min_tx, infil_max_tx) = deploy_max_x(team, DEPLOY_INFILTRATE);

    let main_front_tx = if team == 0 { main_max_tx - 4 } else { main_min_tx + 4 };
    let main_mid_tx = (main_min_tx + main_max_tx) / 2;
    let recon_front_tx = if team == 0 { recon_max_tx - 3 } else { recon_min_tx + 3 };
    let infil_front_tx = if team == 0 { infil_max_tx - 3 } else { infil_min_tx + 3 };
    let nb = (s.bldg_count as usize).min(MAX_BUILDINGS);

    // Deterministically identify Home HQ CV & Rear Firebase units so Stage 1 & Stage 2 never fight over them!
    let mut all_cmds: Vec<usize> = Vec::new();
    for i in 0..MAX_UNITS {
        if s.u_active[i] != 0 && s.u_team[i] == team && s.u_state[i] != STATE_EMBARKED && UNIT_DEFS[s.u_type[i] as usize].is_command {
            all_cmds.push(i);
        }
    }
    all_cmds.sort_by_key(|&u| {
        let d = &UNIT_DEFS[s.u_type[u] as usize];
        // NEVER pull Platoon 0's near-flank CV to guard rear home_sec!
        // Prefer Platoon 4 (flank cav CV, e.g. Justicar) or Platoon 1 (Foreman/Praetor/Veil) to cap home_sec
        // at t=0 and roll straight into Bravo at t=120, while Platoon 0 ALWAYS captures near_lane!
        let plt = eff_unit_platoon(s, u);
        let plt_home_prio = match plt {
            4 => 0,
            1 => 1,
            0 => 3,
            _ => 2,
        };
        (plt_home_prio, d.front_armor, d.speed_fp, u)
    });
    let home_cv_opt = all_cmds.first().copied();

    // ------------------------------------------------------------------------
    // STAGE 0: Doctrine & Opponent-Aware Deploy REQ Procurement (1 beat/card!)
    // ------------------------------------------------------------------------
    if s.deploy_ai_stage[t_idx] == 0 {
        let min_reserve = (650 * dp.reserve_req_pct) / 100;
        let map_mod = (s.map_id.max(0) as usize) % NUM_MAPS;

        if s.deck_card_cnt[t_idx] > 0 {
            let mut k = s.deploy_ai_cursor[t_idx] as usize;
            while k < dp.role_order.len() && (s.deploy_ai_bought[t_idx] as usize) < 8 && s.unit_alive < (MAX_UNITS as i32) - 8 {
                let role_id = dp.role_order[k];
                k += 1;
                let max_spend = s.req[t_idx] - min_reserve;
                if max_spend < 25 {
                    break;
                }
                let pick = pick_deck_card(s, team, max_spend, |d, trn| {
                    let base = match role_id {
                        0 => {
                            if d.tab == TAB_INF && trn.is_some() {
                                100 + trn.map_or(0, |td| td.transport_cap as i32 * 25)
                                    + if deploy_plan == AI_DEPLOY_URBAN_FORT && d.terrain_affinity == AFFINITY_URBAN { 35 } else { 0 }
                                    + if deploy_plan == AI_DEPLOY_WOODS_STALK && d.terrain_affinity == AFFINITY_WOODS { 35 } else { 0 }
                                    + if deploy_plan == AI_DEPLOY_FWD_BLITZ && d.deploy_tier != DEPLOY_MAIN { 40 } else { 0 }
                            } else {
                                0
                            }
                        }
                        1 => {
                            if d.tab == TAB_REC && !d.is_air {
                                100 + if (d.traits & TRAIT_SNIPER) != 0 { 42 } else if (d.traits & TRAIT_GSR) != 0 { 38 } else { 18 }
                                    + if enemy_fac == FACTION_CHIMERA && (d.traits & TRAIT_GSR) != 0 { 35 } else { 0 }
                                    + if deploy_plan == AI_DEPLOY_WOODS_STALK && d.terrain_affinity == AFFINITY_WOODS { 25 } else { 0 }
                            } else {
                                0
                            }
                        }
                        2 => {
                            if d.tab == TAB_ARM {
                                100 + d.front_armor as i32 * 4 + (d.pen as i32) * 2
                                    + if deploy_plan == AI_DEPLOY_RIVER_HOOK && d.terrain_affinity == AFFINITY_AMP { 55 } else { 0 }
                                    + if deploy_plan == AI_DEPLOY_WOODS_STALK && d.terrain_affinity == AFFINITY_WOODS { 40 } else { 0 }
                                    + if deploy_plan == AI_DEPLOY_URBAN_FORT && d.terrain_affinity == AFFINITY_URBAN { 40 } else { 0 }
                            } else {
                                0
                            }
                        }
                        3 => {
                            if d.tab == TAB_INF && d.can_garrison && trn.is_none() {
                                100 + if (d.traits & TRAIT_OVERSEER) != 0 { 50 } else if (d.traits & (TRAIT_SHOCK | TRAIT_THERMOBARIC | TRAIT_NEURO_TOXIN)) != 0 { 38 } else { 14 }
                                    + if deploy_plan == AI_DEPLOY_WOODS_STALK && d.terrain_affinity == AFFINITY_WOODS { 35 } else { 0 }
                            } else if d.tab == TAB_INF && d.can_garrison {
                                65
                            } else {
                                0
                            }
                        }
                        4 => {
                            if d.tab == TAB_REC && d.is_air { 125 } else { 0 }
                        }
                        5 => {
                            if d.tab == TAB_AA || d.target_domain == TARGET_AIR {
                                100 + if (d.traits & TRAIT_RADAR_AA) != 0 { 22 } else if d.is_jammer { 18 } else { 30 }
                                    + if deploy_plan == AI_DEPLOY_WOODS_STALK && d.can_garrison { 30 } else { 0 }
                            } else {
                                0
                            }
                        }
                        6 => {
                            if deploy_plan == AI_DEPLOY_SIEGE_PREP || strat_id == AI_STRAT_ATTRITION {
                                if is_indirect_arty(d) && (d.traits & TRAIT_SMOKE_ARTY) == 0 {
                                    150 + d.damage as i32
                                } else {
                                    0
                                }
                            } else if d.deploy_tier == DEPLOY_INFILTRATE {
                                145
                            } else if is_indirect_arty(d) && (d.traits & TRAIT_SMOKE_ARTY) == 0 {
                                100
                            } else {
                                0
                            }
                        }
                        7 => {
                            if d.tab == TAB_VTL && !is_sead_unit(d) {
                                135 + d.damage as i32 + if deploy_plan == AI_DEPLOY_AIR_CAV { 35 } else { 0 }
                            } else if deploy_plan == AI_DEPLOY_AIR_CAV && is_sead_unit(d) {
                                120
                            } else {
                                0
                            }
                        }
                        8 => {
                            if d.tab == TAB_ARM && d.dmg_family == DMG_KINETIC_AP && d.pen >= 20 {
                                160 + d.pen as i32 * 3 // ERA-ignoring KE Tank Destroyers!
                            } else if d.dmg_family == DMG_HEAT_AT
                                || d.code == "KRT"
                                || (d.tab == TAB_ARM && d.pen >= 13 && d.range_px >= 320)
                            {
                                125 + d.pen as i32 * 3
                            } else {
                                0
                            }
                        }
                        _ => {
                            if d.is_command { 120 + d.front_armor as i32 * 4 } else { 0 }
                        }
                    };
                    base
                });

                if let Some((slot, _cost, lead_ut)) = pick {
                    let ut = s.deck_unit[t_idx][slot];
                    let trn = s.deck_trn[t_idx][slot];
                    let has_trn = trn != NO_TRANSPORT && (trn as usize) < NUM_UNIT_TYPES;
                    let eff_tier = if has_trn {
                        UNIT_DEFS[ut as usize].deploy_tier.min(UNIT_DEFS[trn as usize].deploy_tier)
                    } else {
                        UNIT_DEFS[ut as usize].deploy_tier
                    };
                    let ideal_tx = match eff_tier {
                        DEPLOY_RECON => recon_front_tx,
                        DEPLOY_INFILTRATE => infil_front_tx,
                        _ => main_front_tx,
                    };
                    let ideal_ty = entries[(k - 1) % 3].1;
                    let lead_def = &UNIT_DEFS[lead_ut as usize];
                    let (sx, sy) = find_clear_deploy_slot(
                        s,
                        team,
                        eff_tier,
                        ideal_tx * TILE_PX + 8,
                        ideal_ty * TILE_PX + 8,
                        lead_def.move_class,
                        &[],
                    );
                    let cmd = Command::spawn_card(team, slot as u8, sx << FP_SHIFT, sy << FP_SHIFT);
                    sim.apply_command(s, &cmd);
                    emit_deploy_ping(sim, s, team, sx, sy, UNIT_DEFS[ut as usize].code);
                    s.deploy_ai_bought[t_idx] = s.deploy_ai_bought[t_idx].saturating_add(1);
                    s.deploy_ai_cursor[t_idx] = k as u16;
                    s.deploy_ai_steps[t_idx] = s.deploy_ai_steps[t_idx].saturating_add(1);
                    return;
                }
            }
        } else {
            let shopping_list: [u8; 7] = match map_mod {
                0 => [UTYPE_APC, UTYPE_BREACHER, UTYPE_BREACHER, UTYPE_SNIPER, UTYPE_WALKER, UTYPE_DRONE, UTYPE_JAMMER],
                1 => [UTYPE_APC, UTYPE_BREACHER, UTYPE_SNIPER, UTYPE_DRONE, UTYPE_WALKER, UTYPE_JETPACK, UTYPE_BREACHER],
                _ => [UTYPE_APC, UTYPE_BREACHER, UTYPE_SNIPER, UTYPE_WALKER, UTYPE_PHASE, UTYPE_DRONE, UTYPE_JAMMER],
            };
            let fac = &FACTIONS[s.team_faction_id(team) as usize];
            let mut k = s.deploy_ai_cursor[t_idx] as usize;
            while k < shopping_list.len() && s.unit_alive < (MAX_UNITS as i32) - 8 {
                let pick = shopping_list[k];
                k += 1;
                let def = &UNIT_DEFS[pick as usize];
                let cost = if def.move_class == MOVE_INFANTRY {
                    (def.cost * fac.inf_cost_pct) / 100
                } else {
                    def.cost
                };
                if s.req[t_idx] - cost < min_reserve || s.req[t_idx] < cost {
                    continue;
                }
                let ideal_tx = match def.deploy_tier {
                    DEPLOY_RECON => recon_front_tx,
                    DEPLOY_INFILTRATE => infil_front_tx,
                    _ => main_front_tx,
                };
                let ideal_ty = entries[(k - 1) % 3].1;
                let (sx, sy) = find_clear_deploy_slot(
                    s, team, def.deploy_tier, ideal_tx * TILE_PX + 8, ideal_ty * TILE_PX + 8, def.move_class, &[],
                );
                let cmd = Command::spawn(team, pick, sx << FP_SHIFT, sy << FP_SHIFT);
                sim.apply_command(s, &cmd);
                emit_deploy_ping(sim, s, team, sx, sy, def.code);
                s.deploy_ai_bought[t_idx] = s.deploy_ai_bought[t_idx].saturating_add(1);
                s.deploy_ai_cursor[t_idx] = k as u16;
                s.deploy_ai_steps[t_idx] = s.deploy_ai_steps[t_idx].saturating_add(1);
                return;
            }
        }
        s.deploy_ai_stage[t_idx] = 1;
        s.deploy_ai_cursor[t_idx] = 0;
    }

    // ------------------------------------------------------------------------
    // STAGE 1: Home Sector HQ CV + Rear Artillery / Supply / Radar-SAM Firebase
    // ------------------------------------------------------------------------
    if s.deploy_ai_stage[t_idx] == 1 {
        let cur = s.deploy_ai_cursor[t_idx] as usize;
        if cur == 0 {
            if let Some(home_cv) = home_cv_opt {
                let hdef = &UNIT_DEFS[s.u_type[home_cv] as usize];
                let hsec = &sectors[home_sec];
                let hx = hsec.x_tiles * TILE_PX + 8;
                let hy = hsec.y_tiles * TILE_PX + 8;
                let mut garrisoned_home = false;
                if hdef.can_garrison {
                    let hr_sq = ((hsec.radius_tiles - 2).max(4) * TILE_PX) as i64;
                    let hr_sq = hr_sq * hr_sq;
                    let mut home_b: Option<(usize, i32)> = None;
                    for b in 0..nb {
                        if s.b_active[b] == 0 || s.b_occ_cnt[b] >= s.b_cap[b] { continue; }
                        if s.b_team[b] != -1 && s.b_team[b] != team as i8 { continue; }
                        let bx0 = s.b_x[b] as i32;
                        let bx1 = bx0 + s.b_w[b] as i32 - 1;
                        if bx0 < main_min_tx || bx1 > main_max_tx { continue; }
                        let (bcx, bcy) = s.building_center_px(b);
                        let d2 = dist_sq_px(bcx, bcy, hx, hy);
                        if d2 <= hr_sq {
                            let score = (s.b_stories[b] as i32) * 1000 - isqrt(d2) * 5;
                            if home_b.is_none_or(|(_, bs)| score > bs) {
                                home_b = Some((b, score));
                            }
                        }
                    }
                    if let Some((b, _)) = home_b {
                        let (px_fp, py_fp) = s.nearest_building_perimeter_fp(b, hx << FP_SHIFT, hy << FP_SHIFT, MOVE_INFANTRY);
                        sim.apply_command(s, &Command::deploy_place(team, vec![home_cv as u16], px_fp, py_fp, face_enemy, FORM_LINE));
                        sim.apply_command(s, &Command::garrison(team, vec![home_cv as u16], b as i16));
                        garrisoned_home = true;
                    }
                }
                if !garrisoned_home {
                    sim.apply_command(s, &Command::deploy_place(team, vec![home_cv as u16], hx << FP_SHIFT, hy << FP_SHIFT, face_enemy, FORM_LINE));
                }
                emit_deploy_ping(sim, s, team, hx, hy, "HQ CMD");
                s.deploy_ai_cursor[t_idx] = 1;
                s.deploy_ai_steps[t_idx] = s.deploy_ai_steps[t_idx].saturating_add(1);
                return;
            }
            s.deploy_ai_cursor[t_idx] = 1;
        }

        // Beat 2 of Stage 1: Stage Rear Artillery Battery + Forward-Deploy Mortars + Depot Supply + Rear Radar SAM Guard!
        let mut rear_arty: Vec<u16> = Vec::new();
        let mut fwd_arty: Vec<u16> = Vec::new();
        let mut depot_sup: Vec<u16> = Vec::new();
        let mut rear_sam: Vec<u16> = Vec::new();
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_team[i] != team || s.u_state[i] == STATE_EMBARKED { continue; }
            if Some(i) == home_cv_opt { continue; }
            let d = &UNIT_DEFS[s.u_type[i] as usize];
            if is_indirect_arty(d) {
                if d.deploy_tier >= DEPLOY_RECON && d.range_px <= 900 {
                    fwd_arty.push(i as u16);
                } else {
                    rear_arty.push(i as u16);
                }
            } else if d.is_supply && (d.traits & TRAIT_SALVAGE) == 0 && (eff_unit_platoon(s, i) == 5 || s.u_platoon[i] == NO_PLATOON) {
                depot_sup.push(i as u16);
            } else if is_radar_aa(d) && d.range_px >= 460 {
                rear_sam.push(i as u16);
            }
        }
        if !rear_arty.is_empty() || !fwd_arty.is_empty() || !depot_sup.is_empty() || !rear_sam.is_empty() {
            let fire_tx = (main_mid_tx - push_dir * 4).clamp(main_min_tx + 2, main_max_tx - 2);
            let fire_ty = entries[1].1;
            let (fx, fy) = find_clear_deploy_slot(s, team, DEPLOY_MAIN, fire_tx * TILE_PX + 8, fire_ty * TILE_PX + 8, MOVE_WHEEL, &[]);
            if !rear_arty.is_empty() {
                sim.apply_command(s, &Command::deploy_place(team, rear_arty, fx << FP_SHIFT, fy << FP_SHIFT, face_enemy, FORM_SPREAD));
            }
            if !fwd_arty.is_empty() {
                // Deploy short-range DEPLOY_RECON mortars (e.g. Stinger Mortar Buggy, 720px) forward in woods cover!
                let f_tx = (main_front_tx + push_dir * 10).clamp(recon_min_tx + 2, recon_max_tx - 3);
                let (mfx, mfy) = find_woods_edge_anchor(s, team, f_tx - 4, f_tx + 4, entries[1].1, MOVE_WHEEL);
                sim.apply_command(s, &Command::deploy_place(team, fwd_arty, mfx << FP_SHIFT, mfy << FP_SHIFT, face_enemy, FORM_SPREAD));
            }
            if !depot_sup.is_empty() {
                let sx = (main_mid_tx * TILE_PX + 8).clamp(main_min_tx * TILE_PX + 16, main_max_tx * TILE_PX - 16);
                let sy = sectors[home_sec].y_tiles * TILE_PX + 8;
                sim.apply_command(s, &Command::deploy_place(team, depot_sup, sx << FP_SHIFT, sy << FP_SHIFT, face_enemy, FORM_LINE));
            }
            if !rear_sam.is_empty() {
                let sam_tx = (main_mid_tx + push_dir * 2).clamp(main_min_tx + 2, main_max_tx - 2);
                let (rx, ry) = find_woods_edge_anchor(s, team, sam_tx - 4, sam_tx + 4, entries[1].1, MOVE_WHEEL);
                sim.apply_command(s, &Command::deploy_place(team, rear_sam, rx << FP_SHIFT, ry << FP_SHIFT, face_enemy, FORM_LINE));
            }
            emit_deploy_ping(sim, s, team, fx, fy, "FIREBASE HQ");
            s.deploy_ai_stage[t_idx] = 2;
            s.deploy_ai_cursor[t_idx] = 0;
            s.deploy_ai_steps[t_idx] = s.deploy_ai_steps[t_idx].saturating_add(1);
            return;
        }
        s.deploy_ai_stage[t_idx] = 2;
        s.deploy_ai_cursor[t_idx] = 0;
    }

    // ------------------------------------------------------------------------
    // STAGE 2: Platoon-by-Platoon Combined-Arms Terrain Deployment (1 Platoon/Beat!)
    // Every Platoon stays TOGETHER on its advantageous terrain anchor with:
    //   (A) Forward Eyes & Stealth Overwatch (Recon/Infil/ATGM/MANPADS/HMG)
    //   (B) Loaded Transports (`CMD_UNLOAD_AT`) + Combat Core (`platoon_form`) + Standoff TDs
    //   (C) Organic Support (`Mobile AA`, `EW`, `Forward CV`, `Overseer`, `Field Supply/Salvage`)
    //   (D) Staged Platoon Tactical Reserve (`0..=2` units max, 11-14 tiles behind in cover!)
    // ------------------------------------------------------------------------
    if s.deploy_ai_stage[t_idx] == 2 {
        let mut plt_idx = s.deploy_ai_cursor[t_idx] as usize;
        let plt_labels: [&str; MAX_PLATOONS] = [
            "PLT 1 ARMOR",
            "PLT 2 URBAN",
            "PLT 3 WOODS",
            "PLT 4 OVERWATCH",
            "PLT 5 CAVALRY",
            "PLT 6 SUPPORT",
            "PLT 7 AIR-IADS",
            "PLT 8 RESERVE",
            "PLT 9 RESERVE",
            "PLT 0 RESERVE",
        ];

        while plt_idx < MAX_PLATOONS {
            let cur_plt = plt_idx;
            plt_idx += 1;

            // Gather all active non-embarked units belonging to `cur_plt` (excluding Stage 1 Home CV & Rear Firebase!)
            let mut members: Vec<usize> = Vec::new();
            for i in 0..MAX_UNITS {
                if s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                if matches!(s.u_state[i], STATE_EMBARKED | STATE_ROUTED) { continue; }
                if Some(i) == home_cv_opt { continue; }
                let d = &UNIT_DEFS[s.u_type[i] as usize];
                if is_indirect_arty(d) { continue; }
                if d.is_supply && (d.traits & TRAIT_SALVAGE) == 0 && (eff_unit_platoon(s, i) == 5 || s.u_platoon[i] == NO_PLATOON) { continue; }
                if is_radar_aa(d) && d.range_px >= 460 { continue; }
                if eff_unit_platoon(s, i) == cur_plt {
                    members.push(i);
                }
            }
            if members.is_empty() {
                continue;
            }

            let role = classify_platoon_role(s, &members, cur_plt);
            let (near_f, far_f) = near_far_flanks(s, home_sec);
            let near_lane = sector_to_entry_lane(near_f);
            let far_lane = sector_to_entry_lane(far_f);
            let lane = pick_platoon_lane(s.map_id, role, deploy_plan, axis_lanes, near_lane, far_lane, cur_plt);
            let lane_sec = match lane {
                0 => 1usize,
                2 => 3usize,
                _ => 2usize,
            };
            let lane_ty = sectors[lane_sec].y_tiles;
            let plt_form = {
                let f = s.platoon_form[t_idx][cur_plt];
                if f == FORM_AUTO || f == FORM_PRESERVE { FORM_WEDGE } else { f }
            };

            // 1. Same-Platoon Embarkation First: load Platoon `cur_plt`'s foot line/assault infantry into Platoon `cur_plt`'s transports!
            let mut plt_transports: Vec<usize> = Vec::new();
            for &u in &members {
                let d = &UNIT_DEFS[s.u_type[u] as usize];
                if is_apc_carrier(d) || is_combat_ifv(d) {
                    plt_transports.push(u);
                }
            }
            for &tr in &plt_transports {
                let cap = UNIT_DEFS[s.u_type[tr] as usize].transport_cap as usize;
                let mut cur_p = s.u_passenger_cnt[tr] as usize;
                if cur_p >= cap { continue; }
                for &inf in &members {
                    if cur_p >= cap { break; }
                    if inf == tr || s.u_active[inf] == 0 || matches!(s.u_state[inf], STATE_EMBARKED | STATE_GARRISONED) { continue; }
                    let id = &UNIT_DEFS[s.u_type[inf] as usize];
                    if !id.can_garrison || id.is_command || id.is_supply || id.is_jammer || id.tab == TAB_AA || id.tab == TAB_REC || id.deploy_tier == DEPLOY_INFILTRATE {
                        continue;
                    }
                    // Keep foot overwatch specialists on foot to garrison forward buildings/treelines unless FWD-BLITZ!
                    if dp.stealth_overwatch && deploy_plan != AI_DEPLOY_FWD_BLITZ && is_foot_overwatch_role(id) {
                        continue;
                    }
                    sim.apply_command(s, &Command::deploy_place(team, vec![inf as u16], s.u_x[tr], s.u_y[tr], face_enemy, FORM_LINE));
                    sim.apply_command(s, &Command::load(team, vec![inf as u16], tr as i16));
                    let after = s.u_passenger_cnt[tr] as usize;
                    if after > cur_p { cur_p = after; }
                }
            }

            // 2. Partition Platoon `cur_plt`'s remaining surface/air units into its 4 Combined-Arms Echelons!
            let mut ech_recon_inf: Vec<usize> = Vec::new();
            let mut ech_recon_veh: Vec<usize> = Vec::new();
            let mut ech_recon_uav: Vec<usize> = Vec::new();
            let mut ech_infil: Vec<usize> = Vec::new();
            let mut ech_foot_ovw: Vec<usize> = Vec::new();
            let mut ech_loaded_trn: Vec<usize> = Vec::new();
            let mut ech_standoff_td: Vec<usize> = Vec::new();
            let mut ech_core: Vec<usize> = Vec::new();
            let mut ech_aa_ew: Vec<usize> = Vec::new();
            let mut ech_fwd_cv: Vec<usize> = Vec::new();
            let mut ech_support: Vec<usize> = Vec::new(); // Overseer / Field Supply / Salvage
            let mut ech_air_wing: Vec<usize> = Vec::new();

            for &u in &members {
                if s.u_active[u] == 0 || matches!(s.u_state[u], STATE_EMBARKED | STATE_ROUTED) { continue; }
                let d = &UNIT_DEFS[s.u_type[u] as usize];
                if d.is_command {
                    ech_fwd_cv.push(u);
                } else if is_recon_uav(d) {
                    ech_recon_uav.push(u);
                } else if d.is_air {
                    ech_air_wing.push(u);
                } else if d.is_supply || is_overseer_role(d) {
                    ech_support.push(u);
                } else if d.deploy_tier == DEPLOY_INFILTRATE && !(is_recon_inf(d) && (d.traits & TRAIT_SNIPER) != 0) {
                    ech_infil.push(u);
                } else if is_recon_inf(d) {
                    ech_recon_inf.push(u);
                } else if d.tab == TAB_REC {
                    ech_recon_veh.push(u);
                } else if (is_apc_carrier(d) || is_combat_ifv(d)) && s.u_passenger_cnt[u] > 0 {
                    ech_loaded_trn.push(u);
                } else if dp.stealth_overwatch && is_foot_overwatch_role(d) {
                    ech_foot_ovw.push(u);
                } else if d.tab == TAB_AA || is_jammer_role(d) {
                    ech_aa_ew.push(u);
                } else if is_standoff_td_role(d) {
                    ech_standoff_td.push(u);
                } else {
                    ech_core.push(u);
                }
            }

            // 3. Pick ONE Advantageous Terrain Anchor for Platoon `cur_plt` inside its assigned lane!
            //    Respect TRUE legal `DEPLOY_RECON` forward-deploy for ALL factions (Chimera's 26 forward units,
            //    Aegis Sylvan Jaegers/Justicar/Dragoon, Ferrum Desant VDV/Commissar/Caiman)!
            let plt_has_maneuver = !ech_core.is_empty() || !ech_loaded_trn.is_empty() || !ech_standoff_td.is_empty();
            let plt_all_recon = plt_has_maneuver
                && ech_core.iter().chain(ech_loaded_trn.iter()).chain(ech_standoff_td.iter())
                    .all(|&u| UNIT_DEFS[s.u_type[u] as usize].deploy_tier >= DEPLOY_RECON);
            let (belt_min_tx, belt_max_tx, belt_front_tx) = if plt_all_recon {
                (recon_min_tx, recon_max_tx, recon_front_tx - push_dir * 3)
            } else {
                (main_min_tx, main_max_tx, main_front_tx)
            };
            let base_front = (belt_front_tx - push_dir * dp.anchor_setback).clamp(belt_min_tx + 3, belt_max_tx - 3);
            let band_lo = (base_front - 8).clamp(belt_min_tx + 2, belt_max_tx - 2);
            let band_hi = (base_front + 8).clamp(band_lo, belt_max_tx - 2);
            let plt_has_veh = ech_core.iter().chain(ech_loaded_trn.iter()).any(|&u| UNIT_DEFS[s.u_type[u] as usize].move_class != MOVE_INFANTRY);
            let anchor_mc = if plt_has_veh { MOVE_WHEEL } else { MOVE_INFANTRY };
            let anchor_tier = if plt_all_recon { DEPLOY_RECON } else { DEPLOY_MAIN };
            let (anchor_x, anchor_y) = match (dp.focus_terrain, role) {
                (2, _) | (_, PltRole::WoodsAmbush) => {
                    find_woods_edge_anchor(s, team, band_lo, band_hi, lane_ty, anchor_mc)
                }
                (4, _) | (_, PltRole::RidgeOverwatch) => {
                    find_ridge_choke_anchor(s, team, band_lo, band_hi, lane_ty, anchor_mc)
                }
                (1, _) | (_, PltRole::ArmorFist) => {
                    find_highway_open_anchor(s, team, band_lo, band_hi, lane_ty, anchor_mc)
                }
                (5, _) | (_, PltRole::RiverCav) => {
                    let flank_ty = if lane == 0 { (lane_ty - 8).clamp(16, MAP_H as i32 - 17) } else if lane == 2 { (lane_ty + 8).clamp(16, MAP_H as i32 - 17) } else { lane_ty };
                    find_woods_edge_anchor(s, team, band_lo, band_hi, flank_ty, anchor_mc)
                }
                _ => {
                    // Urban / Broad-Front / Fwd-Blitz: anchor directly behind forward town approach road
                    find_clear_deploy_slot(s, team, anchor_tier, base_front * TILE_PX + 8, entries[lane].1 * TILE_PX + 8, anchor_mc, &[])
                }
            };
            let anchor_tx = (anchor_x / TILE_PX).clamp(belt_min_tx + 2, belt_max_tx - 2);
            let anchor_ty = (anchor_y / TILE_PX).clamp(6, MAP_H as i32 - 7);

            // 4. ECHELON A: Platoon Forward Recon, Infiltrators, UAVs & Stealth Foot Overwatch!
            for (rk, &u) in ech_recon_inf.iter().enumerate() {
                let d = &UNIT_DEFS[s.u_type[u] as usize];
                let (u_min_tx, u_max_tx) = deploy_max_x(team, d.deploy_tier);
                let l_ty = (lane_ty + if rk % 2 == 0 { 0 } else { 10 } - 5).clamp(8, MAP_H as i32 - 9);
                if let Some(b) = find_overwatch_building(s, team, u_min_tx, u_max_tx, l_ty, true) {
                    let (bcx, bcy) = s.building_center_px(b);
                    let (px_fp, py_fp) = s.nearest_building_perimeter_fp(b, (main_mid_tx * TILE_PX) << FP_SHIFT, bcy << FP_SHIFT, MOVE_INFANTRY);
                    sim.apply_command(s, &Command::deploy_place(team, vec![u as u16], px_fp, py_fp, face_enemy, FORM_LINE));
                    sim.apply_command(s, &Command::garrison(team, vec![u as u16], b as i16));
                    sim.apply_command(s, &Command::toggle_stealth(team, vec![u as u16], 1));
                    let _ = bcx;
                } else {
                    let (wx, wy) = find_woods_edge_anchor(
                        s, team,
                        if team == 0 { (u_max_tx - 16).max(u_min_tx + 1) } else { u_min_tx + 1 },
                        if team == 0 { u_max_tx - 1 } else { (u_min_tx + 16).min(u_max_tx - 1) },
                        l_ty,
                        MOVE_INFANTRY,
                    );
                    sim.apply_command(s, &Command::deploy_place(team, vec![u as u16], wx << FP_SHIFT, wy << FP_SHIFT, face_enemy, FORM_LINE));
                    sim.apply_command(s, &Command::toggle_stealth(team, vec![u as u16], 1));
                }
            }

            for (rk, &u) in ech_recon_veh.iter().enumerate() {
                let d = &UNIT_DEFS[s.u_type[u] as usize];
                let (u_min_tx, u_max_tx) = deploy_max_x(team, d.deploy_tier);
                let rx_tx = if team == 0 { u_max_tx - 3 } else { u_min_tx + 3 };
                let ry_ty = (lane_ty + (rk as i32) * 6 - 3).clamp(8, MAP_H as i32 - 9);
                let (sx, sy) = find_clear_deploy_slot(s, team, d.deploy_tier, rx_tx * TILE_PX + 8, ry_ty * TILE_PX + 8, d.move_class, &[]);
                sim.apply_command(s, &Command::deploy_place(team, vec![u as u16], sx << FP_SHIFT, sy << FP_SHIFT, face_enemy, FORM_LINE));
            }

            for (uk, &u) in ech_recon_uav.iter().enumerate() {
                let uy = ((lane_ty + (uk as i32) * 14 - 7) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
                let ux = recon_front_tx * TILE_PX + 8;
                sim.apply_command(s, &Command::deploy_place(team, vec![u as u16], ux << FP_SHIFT, uy << FP_SHIFT, face_enemy, FORM_LINE));
                let patrol_x = (ux + push_dir * 16 * TILE_PX).clamp(16 * TILE_PX, WORLD_W_PX - 16 * TILE_PX);
                sim.apply_command(s, &Command::move_units(team, vec![u as u16], patrol_x << FP_SHIFT, uy << FP_SHIFT, 0));
            }

            let infil_band_lo = if team == 0 { 88.max(infil_min_tx) } else { infil_min_tx + 1 };
            let infil_band_hi = if team == 0 { infil_max_tx - 1 } else { 151.min(infil_max_tx) };
            for (ik, &u) in ech_infil.iter().enumerate() {
                let l_ty = (lane_ty + (ik as i32) * 8 - 4).clamp(8, MAP_H as i32 - 9);
                let (otx, oty) = find_best_forward_overlook(s, team, infil_band_lo, infil_band_hi, l_ty);
                let wx = otx * TILE_PX + 8;
                let wy = oty * TILE_PX + 8;
                sim.apply_command(s, &Command::deploy_place(team, vec![u as u16], wx << FP_SHIFT, wy << FP_SHIFT, face_enemy, FORM_LINE));
                let sec = &sectors[lane_sec];
                let fx = ((sec.x_tiles - push_dir * 6) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
                let fy = (sec.y_tiles * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
                sim.apply_command(s, &Command::move_units(team, vec![u as u16], fx << FP_SHIFT, fy << FP_SHIFT, 0));
                sim.apply_command(s, &Command::toggle_stealth(team, vec![u as u16], 1));
            }

            // Foot Overwatch (ATGM / MANPADS / HMG / AGS): weapons-FREE from forward treeline/buildings!
            // If `DEPLOY_RECON` forward-deployed -> garrison/treeline right in forward belt (ready to ambush!).
            // If `DEPLOY_MAIN` -> stage at treeline/approach edge and queue cover-to-cover advance to overlook `lane_sec`!
            let sec_ovw = &sectors[lane_sec];
            for (ok, &u) in ech_foot_ovw.iter().enumerate() {
                let d = &UNIT_DEFS[s.u_type[u] as usize];
                let (u_min_tx, u_max_tx) = deploy_max_x(team, d.deploy_tier);
                let l_ty = (anchor_ty + (ok as i32) * 7 - 4).clamp(8, MAP_H as i32 - 9);
                let prefer_bldg = deploy_plan == AI_DEPLOY_URBAN_FORT || deploy_plan == AI_DEPLOY_RIDGE_OVW || role == PltRole::UrbanAssault;
                let mut placed_ovw = false;
                if d.deploy_tier != DEPLOY_MAIN && (prefer_bldg || d.terrain_affinity != AFFINITY_WOODS) {
                    if let Some(b) = find_overwatch_building(s, team, u_min_tx, u_max_tx, l_ty, true) {
                        let (_, bcy) = s.building_center_px(b);
                        let (px_fp, py_fp) = s.nearest_building_perimeter_fp(b, (main_mid_tx * TILE_PX) << FP_SHIFT, bcy << FP_SHIFT, MOVE_INFANTRY);
                        sim.apply_command(s, &Command::deploy_place(team, vec![u as u16], px_fp, py_fp, face_enemy, FORM_LINE));
                        sim.apply_command(s, &Command::garrison(team, vec![u as u16], b as i16));
                        placed_ovw = true;
                    }
                }
                if !placed_ovw {
                    let lo = if team == 0 { (u_max_tx - 10).max(u_min_tx + 1) } else { u_min_tx + 1 };
                    let hi = if team == 0 { u_max_tx - 1 } else { (u_min_tx + 10).min(u_max_tx - 1) };
                    let (wx, wy) = find_woods_edge_anchor(s, team, lo, hi, l_ty, MOVE_INFANTRY);
                    sim.apply_command(s, &Command::deploy_place(team, vec![u as u16], wx << FP_SHIFT, wy << FP_SHIFT, face_enemy, FORM_LINE));
                    // Advance weapons-free into mid-sector treeline/overlook so ATGM/MANPADS cover the actual fight!
                    let ovw_tx = (sec_ovw.x_tiles - push_dir * (dp.cautious_depth + 4)).clamp(10, MAP_W as i32 - 11);
                    let (gx, gy) = find_woods_edge_anchor(s, team, ovw_tx - 6, ovw_tx + 6, sec_ovw.y_tiles, MOVE_INFANTRY);
                    sim.apply_command(s, &Command::move_units(team, vec![u as u16], gx << FP_SHIFT, gy << FP_SHIFT, 1));
                }
            }

            // 5. ECHELON B & D: Split 0..=2 Tactical Reserve units per Combat Platoon BEFORE placing Assault Core!
            //    ("platoons may leave some units in reserve but only one or two typically")
            let mut ech_reserve: Vec<u16> = Vec::new();
            let mut active_core: Vec<u16> = Vec::new();
            let total_maneuver = ech_core.len() + ech_standoff_td.len();
            let want_reserve = if total_maneuver >= 3 && dp.platoon_reserve_max > 0 {
                dp.platoon_reserve_max.min((total_maneuver - 2).min(2))
            } else {
                0
            };
            // Sort core so heavy/adaptable punchers can cleanly split into Front + 1-2 Reserve!
            ech_core.sort_by_key(|&u| (std::cmp::Reverse(UNIT_DEFS[s.u_type[u] as usize].front_armor), u));
            for &u in &ech_core {
                if ech_reserve.len() < want_reserve && active_core.len() >= 1 {
                    ech_reserve.push(u as u16);
                } else {
                    active_core.push(u as u16);
                }
            }

            // Place Loaded Transports at Platoon's anchor (or forward Recon edge if BOTH transport & passengers are DEPLOY_RECON!)
            for (tk, &tr) in ech_loaded_trn.iter().enumerate() {
                let tr_def = &UNIT_DEFS[s.u_type[tr] as usize];
                let tr_is_fwd = tr_def.deploy_tier >= DEPLOY_RECON
                    && (0..MAX_UNITS).all(|pi| {
                        s.u_active[pi] == 0
                            || s.u_state[pi] != STATE_EMBARKED
                            || s.u_load_target[pi] != tr as i16
                            || UNIT_DEFS[s.u_type[pi] as usize].deploy_tier >= DEPLOY_RECON
                    });
                let tx_px = if tr_is_fwd {
                    let fwd_tx = if deploy_plan == AI_DEPLOY_FWD_BLITZ {
                        recon_front_tx
                    } else {
                        (recon_front_tx - push_dir * (dp.anchor_setback + 4)).clamp(recon_min_tx + 2, recon_max_tx - 2)
                    };
                    fwd_tx * TILE_PX + 8
                } else {
                    anchor_x
                };
                let ty_px = (anchor_y + ((tk as i32) * 3 - 1) * TILE_PX).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
                let (sx, sy) = find_clear_deploy_slot(s, team, tr_def.deploy_tier, tx_px, ty_px, tr_def.move_class, &[]);
                sim.apply_command(s, &Command::deploy_place(team, vec![tr as u16], sx << FP_SHIFT, sy << FP_SHIFT, face_enemy, FORM_LINE));

                let drop_sec = if deploy_plan == AI_DEPLOY_FWD_BLITZ && tk > 0 {
                    axis_secs[tk % 3]
                } else {
                    lane_sec
                };
                let sec = &sectors[drop_sec];
                let scx = sec.x_tiles * TILE_PX + 8;
                let scy = sec.y_tiles * TILE_PX + 8;
                let mut best_drop_b: Option<(usize, i32)> = None;
                for b in 0..nb {
                    if s.b_active[b] == 0 || s.b_occ_cnt[b] >= s.b_cap[b] { continue; }
                    if s.b_team[b] != -1 && s.b_team[b] != team as i8 { continue; }
                    let (bcx, bcy) = s.building_center_px(b);
                    if s.zone_at_world(bcx, bcy) != drop_sec as i8 { continue; }
                    let d2 = dist_sq_px(bcx, bcy, scx, scy);
                    if d2 > (24 * TILE_PX as i64) * (24 * TILE_PX as i64) { continue; }
                    let approach_bonus = if (team == 0 && bcx <= scx) || (team == 1 && bcx >= scx) { 2400 } else { 0 };
                    let score = (s.b_stories[b] as i32) * 1850 + approach_bonus - (isqrt(d2) * 8);
                    if best_drop_b.is_none_or(|(_, bs)| score > bs) {
                        best_drop_b = Some((b, score));
                    }
                }
                if let Some((b, _)) = best_drop_b {
                    let (bcx, bcy) = s.building_center_px(b);
                    sim.apply_command(s, &Command::unload_at(team, vec![tr as u16], bcx << FP_SHIFT, bcy << FP_SHIFT, b as i16));
                } else {
                    let dx = ((sec.x_tiles - push_dir * 4) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
                    let dy = (sec.y_tiles * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
                    sim.apply_command(s, &Command::unload_at(team, vec![tr as u16], dx << FP_SHIFT, dy << FP_SHIFT, -1));
                }
            }

            // Place Active Combat Core TOGETHER in `plt_form` at Platoon's terrain anchor!
            // If a mixed Platoon has `DEPLOY_RECON` core units (e.g. Chimera Kraken/Replicants, Aegis Jaegers, Ferrum VDV)
            // alongside `DEPLOY_MAIN` heavy armor, stage the `DEPLOY_RECON` skirmishers 10-14 tiles ahead on the same lane!
            let sec = &sectors[lane_sec];
            let gx = ((sec.x_tiles - push_dir * dp.cautious_depth) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
            let gy = (sec.y_tiles * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
            if !active_core.is_empty() {
                if !plt_all_recon {
                    let mut fwd_core: Vec<u16> = Vec::new();
                    let mut main_core: Vec<u16> = Vec::new();
                    for &uid in &active_core {
                        if UNIT_DEFS[s.u_type[uid as usize] as usize].deploy_tier >= DEPLOY_RECON {
                            fwd_core.push(uid);
                        } else {
                            main_core.push(uid);
                        }
                    }
                    let move_flags = 1u8 | ((plt_form & 7) << 2);
                    if !main_core.is_empty() {
                        sim.apply_command(s, &Command::deploy_place(team, main_core.clone(), anchor_x << FP_SHIFT, anchor_y << FP_SHIFT, face_enemy, plt_form));
                        sim.apply_command(s, &Command::move_formation(team, main_core, gx << FP_SHIFT, gy << FP_SHIFT, face_enemy, move_flags));
                    }
                    if !fwd_core.is_empty() {
                        let fc_tx = (recon_front_tx - push_dir * (dp.anchor_setback + 5)).clamp(recon_min_tx + 2, recon_max_tx - 3);
                        let fc_mc = if fwd_core.iter().any(|&uid| UNIT_DEFS[s.u_type[uid as usize] as usize].move_class != MOVE_INFANTRY) {
                            MOVE_WHEEL
                        } else {
                            MOVE_INFANTRY
                        };
                        let (fx_px, fy_px) = find_woods_edge_anchor(s, team, fc_tx - 5, fc_tx + 5, anchor_ty, fc_mc);
                        sim.apply_command(s, &Command::deploy_place(team, fwd_core.clone(), fx_px << FP_SHIFT, fy_px << FP_SHIFT, face_enemy, plt_form));
                        sim.apply_command(s, &Command::move_formation(team, fwd_core, gx << FP_SHIFT, gy << FP_SHIFT, face_enemy, move_flags));
                    }
                } else {
                    sim.apply_command(s, &Command::deploy_place(team, active_core.clone(), anchor_x << FP_SHIFT, anchor_y << FP_SHIFT, face_enemy, plt_form));
                    let move_flags = 1u8 | ((plt_form & 7) << 2);
                    sim.apply_command(s, &Command::move_formation(team, active_core, gx << FP_SHIFT, gy << FP_SHIFT, face_enemy, move_flags));
                }
            }

            // Place Standoff KE Tank Destroyers in high-ground/treeline overwatch (honoring `DEPLOY_RECON` for Stalker TD!)
            if !ech_standoff_td.is_empty() {
                let td_all_recon = ech_standoff_td.iter().all(|&u| UNIT_DEFS[s.u_type[u] as usize].deploy_tier >= DEPLOY_RECON);
                let td_ids: Vec<u16> = ech_standoff_td.iter().map(|&u| u as u16).collect();
                let (td_min, td_max, td_tx) = if td_all_recon {
                    (recon_min_tx, recon_max_tx, (recon_front_tx - push_dir * 7).clamp(recon_min_tx + 2, recon_max_tx - 3))
                } else {
                    (main_min_tx, main_max_tx, (anchor_tx - push_dir * 5).clamp(main_min_tx + 2, main_max_tx - 2))
                };
                let (tx_px, ty_px) = find_ridge_choke_anchor(s, team, (td_tx - 4).max(td_min + 2), (td_tx + 4).min(td_max - 2), anchor_ty, MOVE_WHEEL);
                sim.apply_command(s, &Command::deploy_place(team, td_ids.clone(), tx_px << FP_SHIFT, ty_px << FP_SHIFT, face_enemy, FORM_LINE));
                let td_gx = ((sec.x_tiles - push_dir * (dp.cautious_depth + 6)) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
                sim.apply_command(s, &Command::move_formation(team, td_ids, td_gx << FP_SHIFT, gy << FP_SHIFT, face_enemy, 1u8 | (FORM_LINE << 2)));
            }

            // 6. ECHELON C: Platoon Organic Support (AA Umbrella, EW Jammer, Forward CV, Overseer, Field Supply/Salvage)
            //    Deployed 5-7 tiles directly behind THEIR OWN PLATOON (honoring `DEPLOY_RECON` forward belts for Recon AA/CVs!)
            let sup_tx = (anchor_tx - push_dir * 6).clamp(belt_min_tx + 2, belt_max_tx - 2);
            if !ech_aa_ew.is_empty() {
                for &aa_u in &ech_aa_ew {
                    let ad = &UNIT_DEFS[s.u_type[aa_u] as usize];
                    let (a_min, a_max) = deploy_max_x(team, ad.deploy_tier);
                    let a_tx = if ad.deploy_tier >= DEPLOY_RECON {
                        (recon_front_tx - push_dir * 9).clamp(a_min + 2, a_max - 3)
                    } else {
                        sup_tx.clamp(a_min + 2, a_max - 2)
                    };
                    let (ax, ay) = find_woods_edge_anchor(s, team, (a_tx - 4).max(a_min + 2), (a_tx + 3).min(a_max - 2), anchor_ty, ad.move_class);
                    sim.apply_command(s, &Command::deploy_place(team, vec![aa_u as u16], ax << FP_SHIFT, ay << FP_SHIFT, face_enemy, FORM_LINE));
                    let aa_gx = ((sec.x_tiles - push_dir * (dp.cautious_depth + 7)) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
                    sim.apply_command(s, &Command::move_units(team, vec![aa_u as u16], aa_gx << FP_SHIFT, gy << FP_SHIFT, 1));
                }
            }
            if !ech_support.is_empty() {
                let sp_ids: Vec<u16> = ech_support.iter().map(|&u| u as u16).collect();
                let sp_tx = sup_tx.clamp(main_min_tx + 2, main_max_tx - 2);
                let (sx, sy) = find_clear_deploy_slot(s, team, DEPLOY_MAIN, sp_tx * TILE_PX + 8, anchor_y, MOVE_WHEEL, &[]);
                sim.apply_command(s, &Command::deploy_place(team, sp_ids.clone(), sx << FP_SHIFT, sy << FP_SHIFT, face_enemy, FORM_LINE));
                let sp_gx = ((sec.x_tiles - push_dir * (dp.cautious_depth + 5)) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
                sim.apply_command(s, &Command::move_units(team, sp_ids, sp_gx << FP_SHIFT, gy << FP_SHIFT, 1));
            }
            for &cv in &ech_fwd_cv {
                let cv_def = &UNIT_DEFS[s.u_type[cv] as usize];
                let nav_mc = unit_nav_move_class(s.u_type[cv]);
                let cv_is_recon = cv_def.deploy_tier >= DEPLOY_RECON;
                let cv_is_fragile = cv_def.front_armor <= 10 || cv_def.terrain_affinity == AFFINITY_WOODS || cv_def.can_garrison;
                let (cv_min, cv_max) = deploy_max_x(team, cv_def.deploy_tier);
                let mut raw_cv_tx = if cv_is_recon {
                    (recon_front_tx - push_dir * 6).clamp(cv_min + 2, cv_max - 3)
                } else {
                    sup_tx.clamp(cv_min + 2, cv_max - 2)
                };
                let mut raw_cx = raw_cv_tx * TILE_PX + 8;
                let mut raw_cy = anchor_y;
                // Keep DEPLOY_RECON flank CVs on their OWN lane highway! If forward recon X lands inside
                // a neutral flank sector, step X back behind the sector border instead of teleporting Y 90 tiles away!
                let mut step_tries = 0;
                while step_tries < 14 {
                    let z_chk = s.zone_at_world(raw_cx, raw_cy);
                    if z_chk < 0 || z_chk as usize == home_sec {
                        break;
                    }
                    raw_cv_tx = (raw_cv_tx - push_dir * 4).clamp(cv_min + 2, cv_max - 2);
                    raw_cx = raw_cv_tx * TILE_PX + 8;
                    step_tries += 1;
                }
                let z_chk = s.zone_at_world(raw_cx, raw_cy);
                if z_chk >= 0 && z_chk as usize != home_sec {
                    raw_cy = sectors[home_sec].y_tiles * TILE_PX + 8;
                }
                let (cx_px, cy_px) = if cv_is_fragile {
                    // Place fragile / woodland / foot CVs (Wraith, Sovereign, Veil, Justicar, Commissar, Praetor)
                    // in woods/cover inside their true legal belt (strictly outside neutral sectors)!
                    let (wx, wy) = find_woods_edge_anchor(s, team, (raw_cv_tx - 5).max(cv_min + 2), (raw_cv_tx + 4).min(cv_max - 2), (raw_cy / TILE_PX).clamp(6, MAP_H as i32 - 7), nav_mc);
                    let wz = s.zone_at_world(wx, wy);
                    if wz >= 0 && wz as usize != home_sec {
                        find_clear_deploy_slot(s, team, cv_def.deploy_tier, raw_cx, raw_cy, nav_mc, &[])
                    } else {
                        (wx, wy)
                    }
                } else {
                    find_road_deploy_slot(s, team, home_sec, raw_cx, raw_cy, nav_mc)
                        .unwrap_or_else(|| find_clear_deploy_slot(s, team, cv_def.deploy_tier, raw_cx, raw_cy, cv_def.move_class, &[]))
                };
                sim.apply_command(s, &Command::deploy_place(team, vec![cv as u16], cx_px << FP_SHIFT, cy_px << FP_SHIFT, face_enemy, FORM_LINE));
                let cv_back = if cv_is_fragile { (dp.cautious_depth + 2).clamp(5, 8) } else { (dp.cautious_depth - 1).clamp(3, 7) };
                let (cgx, cgy) = find_passable_sector_point(s, lane_sec, nav_mc, push_dir, cv_back, cv_is_fragile);
                // Fragile/woodland CVs use fast normal Move (`0`) into cover instead of Attack-Move (`1`) stopping in open fire!
                let cv_mflag = if cv_def.front_armor <= 10 { 0u8 } else { 1u8 };
                sim.apply_command(s, &Command::move_units(team, vec![cv as u16], cgx << FP_SHIFT, cgy << FP_SHIFT, cv_mflag));
            }
            if !ech_air_wing.is_empty() {
                let air_ids: Vec<u16> = ech_air_wing.iter().map(|&u| u as u16).collect();
                let vx = main_mid_tx * TILE_PX + 8;
                let vy = (lane_ty * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
                sim.apply_command(s, &Command::deploy_place(team, air_ids, vx << FP_SHIFT, vy << FP_SHIFT, face_enemy, FORM_WEDGE));
            }

            // 7. ECHELON D: Staged Platoon Tactical Reserve (`1..=2` units tucked 10-12 tiles behind Platoon anchor in cover!)
            //    Holds fresh behind the front line (`STATE_IDLE` facing enemy) until enemy effort is spotted!
            if !ech_reserve.is_empty() {
                let res_all_recon = ech_reserve.iter().all(|&uid| UNIT_DEFS[s.u_type[uid as usize] as usize].deploy_tier >= DEPLOY_RECON);
                let (r_min, r_max) = if res_all_recon { (recon_min_tx, recon_max_tx) } else { (main_min_tx, main_max_tx) };
                let res_tx = (anchor_tx - push_dir * 10).clamp(r_min + 2, r_max - 2);
                let (rx, ry) = find_woods_edge_anchor(s, team, (res_tx - 4).max(r_min + 2), (res_tx + 4).min(r_max - 2), anchor_ty, MOVE_WHEEL);
                sim.apply_command(s, &Command::deploy_place(team, ech_reserve, rx << FP_SHIFT, ry << FP_SHIFT, face_enemy, FORM_LINE));
            }

            emit_deploy_ping(sim, s, team, anchor_x, anchor_y, plt_labels[cur_plt % MAX_PLATOONS]);
            s.deploy_ai_cursor[t_idx] = plt_idx as u16;
            s.deploy_ai_steps[t_idx] = s.deploy_ai_steps[t_idx].saturating_add(1);
            return;
        }

        s.deploy_ai_stage[t_idx] = 3;
        s.deploy_ai_cursor[t_idx] = 0;
    }

    // ------------------------------------------------------------------------
    // STAGE 3: Safety Pass (Guarantee loaded transports have opening drop orders & finish!)
    // ------------------------------------------------------------------------
    let mut fixed_any = false;
    for tr in 0..MAX_UNITS {
        if s.u_active[tr] == 0 || s.u_team[tr] != team { continue; }
        if matches!(s.u_state[tr], STATE_EMBARKED | STATE_ROUTED) { continue; }
        let d = &UNIT_DEFS[s.u_type[tr] as usize];
        if !(is_apc_carrier(d) || is_combat_ifv(d)) { continue; }
        // If empty carrier still has available foot infantry from any platoon, load 1 and queue drop!
        if s.u_passenger_cnt[tr] == 0 {
            for inf in (0..MAX_UNITS).rev() {
                if s.u_active[inf] == 0 || s.u_team[inf] != team { continue; }
                if matches!(s.u_state[inf], STATE_EMBARKED | STATE_GARRISONED | STATE_ROUTED) { continue; }
                let id = &UNIT_DEFS[s.u_type[inf] as usize];
                if !id.can_garrison || id.is_command || id.is_supply || id.is_jammer || id.tab == TAB_AA || id.tab == TAB_REC || id.deploy_tier == DEPLOY_INFILTRATE || is_foot_overwatch_role(id) {
                    continue;
                }
                sim.apply_command(s, &Command::deploy_place(team, vec![inf as u16], s.u_x[tr], s.u_y[tr], face_enemy, FORM_LINE));
                sim.apply_command(s, &Command::load(team, vec![inf as u16], tr as i16));
                if s.u_passenger_cnt[tr] > 0 { break; }
            }
        }
        if s.u_passenger_cnt[tr] > 0 && (s.u_order_flags[tr] & FLAG_UNLOAD_AT_DEST) == 0 {
            let sec = &sectors[axis_secs[0]];
            let dx = ((sec.x_tiles - push_dir * 4) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
            let dy = (sec.y_tiles * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
            sim.apply_command(s, &Command::unload_at(team, vec![tr as u16], dx << FP_SHIFT, dy << FP_SHIFT, -1));
            fixed_any = true;
        }
    }
    if fixed_any {
        s.deploy_ai_steps[t_idx] = s.deploy_ai_steps[t_idx].saturating_add(1);
    }
    s.deploy_ai_stage[t_idx] = 5;
    s.deploy_ai_done |= bit;
}

/// Find the highest-value forward overlook tile (ridge elevation + forest/ruin cover) inside `[min_tx, max_tx]`.
fn find_best_forward_overlook(s: &SimState, team: u8, min_tx: i32, max_tx: i32, lane_ty: i32) -> (i32, i32) {
    let lo_tx = min_tx.clamp(2, MAP_W as i32 - 3);
    let hi_tx = max_tx.clamp(lo_tx, MAP_W as i32 - 3);
    let lo_ty = (lane_ty - 28).clamp(4, MAP_H as i32 - 5);
    let hi_ty = (lane_ty + 28).clamp(lo_ty, MAP_H as i32 - 5);

    let mut best_tx = (lo_tx + hi_tx) / 2;
    let mut best_ty = lane_ty.clamp(4, MAP_H as i32 - 5);
    let mut best_score = i32::MIN;

    let mut ty = lo_ty;
    while ty <= hi_ty {
        let mut tx = lo_tx;
        while tx <= hi_tx {
            let idx = (ty as usize) * MAP_W + (tx as usize);
            let tt = s.tile_type[idx];
            if !TERRAIN_PROPS[tt as usize].blocks_inf {
                let elev = s.tile_elev[idx] as i32;
                let cover = match tt {
                    TERRAIN_DENSE_COVER => 820,
                    TERRAIN_LIGHT_COVER => 620,
                    TERRAIN_RUIN => 480,
                    TERRAIN_HYDRO_FARM => 180,
                    _ => 0,
                };
                let fwd = if team == 0 { tx } else { MAP_W as i32 - 1 - tx };
                let score = elev * 950 + cover + fwd * 30 - (ty - lane_ty).abs() * 14;
                if score > best_score {
                    best_score = score;
                    best_tx = tx;
                    best_ty = ty;
                }
            }
            tx += 2;
        }
        ty += 2;
    }
    (best_tx, best_ty)
}

/// Deterministic Human-vs-AI APM & Virtual Camera Attention Budget (zero SimState bloat!).
struct AiBudget {
    human_fair: bool,
    remaining: i32,
    off_focus_remaining: i32,
    issued: u16,
    focus_x: i32,
    focus_y: i32,
    focus_r_sq: i64,
}

impl AiBudget {
    fn new(human_fair: bool, profile: AiDifficultyProfile, focus_x: i32, focus_y: i32) -> Self {
        if human_fair {
            let r = profile.focus_r as i64;
            Self {
                human_fair: true,
                remaining: profile.max_cmds,
                off_focus_remaining: profile.off_focus,
                issued: 0,
                focus_x,
                focus_y,
                focus_r_sq: r * r,
            }
        } else {
            Self {
                human_fair: false,
                remaining: i32::MAX,
                off_focus_remaining: i32::MAX,
                issued: 0,
                focus_x,
                focus_y,
                focus_r_sq: i64::MAX,
            }
        }
    }

    #[inline]
    fn exhausted(&self) -> bool {
        self.remaining <= 0
    }

    #[inline]
    fn in_focus(&self, x: i32, y: i32) -> bool {
        if !self.human_fair {
            return true;
        }
        dist_sq_px(x, y, self.focus_x, self.focus_y) <= self.focus_r_sq
    }

    #[inline]
    fn can_issue(&self, ux: i32, uy: i32, critical: bool) -> bool {
        if self.remaining <= 0 {
            return false;
        }
        if !self.human_fair {
            return true;
        }
        if self.in_focus(ux, uy) {
            true
        } else {
            critical && self.off_focus_remaining > 0
        }
    }

    fn try_issue(
        &mut self,
        sim: &mut Simulation,
        s: &mut SimState,
        cmd: &Command,
        ux: i32,
        uy: i32,
        critical: bool,
    ) -> bool {
        if !self.can_issue(ux, uy, critical) {
            return false;
        }
        let in_foc = self.in_focus(ux, uy);
        sim.apply_command(s, cmd);
        self.issued = self.issued.saturating_add(1);
        if self.human_fair {
            self.remaining -= 1;
            if !in_foc {
                self.off_focus_remaining -= 1;
            }
        }
        true
    }
}

/// Deterministic target sector chooser for idle combat squads (role-generalized for all 92 units).
#[inline]
fn near_far_flanks(s: &SimState, home_sec: usize) -> (usize, usize) {
    let secs = s.map_spec().sectors;
    let hx = secs[home_sec].x_tiles;
    let hy = secs[home_sec].y_tiles;
    let d1 = (secs[1].x_tiles - hx).pow(2) + (secs[1].y_tiles - hy).pow(2);
    let d3 = (secs[3].x_tiles - hx).pow(2) + (secs[3].y_tiles - hy).pow(2);
    if d1 <= d3 { (1, 3) } else { (3, 1) }
}

#[inline]
pub fn sector_to_entry_lane(sec_idx: usize) -> usize {
    match sec_idx {
        1 => 0, // North lane
        3 => 2, // South lane
        _ => 1, // Center lane
    }
}

/// Resolve Team's Left/Right flank sector IDs from that Commander's perspective looking toward the enemy!
/// - Team 0 (Blue, West looking East): Left = North (`1`), Right = South (`3`).
/// - Team 1 (Red, East looking West): Left = South (`3`), Right = North (`1`).
#[inline]
pub fn team_left_right_flanks(team: u8) -> (usize, usize) {
    if team == 0 { (1, 3) } else { (3, 1) }
}

/// Baseline map+doctrine maneuver axis before live mid-match adaptation (100% faction-fair & Blue/Red symmetric!).
fn base_map_axis(s: &SimState, _team: u8, strat_id: u8) -> u8 {
    match (s.map_id, strat_id) {
        (_, AI_STRAT_ATTRITION) => AI_AXIS_DEF_DEPTH,
        // Map 0 (Fulda Sprawl): Urban Citadel — all doctrines anchor near-flank + Bravo cleanly!
        (0, _) => AI_AXIS_DEF_DEPTH,
        // Map 1 (Black Forest): Dense woodland CQB — BLITZ pushes Center Darkwood Hub, others hold DEF-DEPTH!
        (1, AI_STRAT_BLITZ) => AI_AXIS_CENTER,
        (1, _) => AI_AXIS_DEF_DEPTH,
        // Map 2 (Blackout Airfield): Open runway & canyon — FLANK-RAID uses FLANK-DENY, others hold DEF-DEPTH!
        (2, AI_STRAT_FLANK_RAID) => AI_AXIS_FLANK_DENY,
        (2, _) => AI_AXIS_DEF_DEPTH,
        _ => AI_AXIS_DEF_DEPTH,
    }
}

/// Resolve active Operational Maneuver / Defense Axis (`AI_AXIS_*`).
/// Obeys explicit `s.ai_axis` override if pinned; otherwise returns dynamically adapted `s.ai_dyn_axis`!
pub fn resolve_team_axis(s: &SimState, team: u8, strat_id: u8) -> u8 {
    let t_idx = (team as usize) & 1;
    let raw = s.ai_axis[t_idx];
    if raw >= 1 && (raw as usize) < NUM_AI_AXES {
        return raw;
    }
    let dyn_a = s.ai_dyn_axis[t_idx];
    if dyn_a >= 1 && (dyn_a as usize) < NUM_AI_AXES {
        return dyn_a;
    }
    base_map_axis(s, team, strat_id)
}

/// Flexible Mid-Match AI Strategy & Maneuver Axis Adaptation (100% Fog-of-War Honest & Deterministic!).
/// Re-evaluates periodically during live combat whenever `s.ai_strategy[t]` / `s.ai_axis[t]` is `AUTO`:
/// - Trailing in VP or sector count -> pivots from passive defense into `BLITZ` / `FLANK-RAID` & weak-flank axis!
/// - Commanding lead (`+260 VP`, `>= 3` sectors) -> shifts to `COUNTER-TECH` + `DEF-DEPTH`/`FLANK-DENY`!
/// - Enemy Armor/Air surge spotted -> pivots to `COUNTER-TECH` anti-armor/IADS production!
/// - Enemy brick-walls one lane while a flank is lightly defended -> pivots maneuver axis around the defense!
#[allow(clippy::too_many_arguments)]
fn update_dynamic_doctrine(
    s: &mut SimState,
    team: u8,
    bb: &TacticalBlackboard,
    owned_cnt: usize,
    home_under_threat: bool,
    enemy_armor_spotted: i32,
    enemy_air_spotted: i32,
    anti_armor_cnt: i32,
    enemy_garrisons: i32,
) -> (u8, u8) {
    let t_idx = (team as usize) & 1;
    let enemy_idx = 1 - t_idx;
    let base_s = base_deck_strategy(s, team);
    let cur_s = resolve_team_strategy(s, team);
    let cur_a = resolve_team_axis(s, team, cur_s);

    // Respect explicit strategy/axis locks when set by tests or tournaments!
    let auto_s = s.ai_strategy[t_idx] == AI_STRAT_AUTO;
    let auto_a = s.ai_axis[t_idx] == AI_AXIS_AUTO;
    if !auto_s && !auto_a {
        return (cur_s, cur_a);
    }

    // Initialize dynamic fields cleanly on first live pass; re-evaluate every ~80-100 ticks (4-5s hysteresis!)
    let uninit = (auto_s && s.ai_dyn_strat[t_idx] == 0) || (auto_a && s.ai_dyn_axis[t_idx] == 0);
    let should_reeval = uninit || (s.tick >= 120 && ((s.tick / 20) % 5 == team as i32));
    if !should_reeval {
        return (cur_s, cur_a);
    }

    let my_vp = s.score[t_idx];
    let foe_vp = s.score[enemy_idx];
    let vp_diff = my_vp - foe_vp;
    let team_i = team as i32;
    let enemy_owned = (0..NUM_SECTORS).filter(|&k| s.sec_owner[k] == (enemy_idx as i32)).count();
    let fac = s.team_faction_id(team);

    let new_strat = if !auto_s {
        cur_s
    } else if home_under_threat || enemy_air_spotted >= 2 || (enemy_armor_spotted >= 4 && anti_armor_cnt < 3) {
        // Urgent reactive counter-tech pivot against air wings, mass heavy armor, or home assault!
        AI_STRAT_COUNTER_TECH
    } else if vp_diff <= -100 || (s.tick >= 320 && owned_cnt <= 1 && enemy_owned >= 3) {
        // Trailing badly -> break out of passive/raiding posture with decisive offensive counter-punch!
        let _ = fac;
        AI_STRAT_BLITZ
    } else if vp_diff >= 260 && owned_cnt >= 3 {
        // Commanding lead -> consolidate & trade efficiently instead of over-extending!
        if base_s == AI_STRAT_ATTRITION {
            AI_STRAT_ATTRITION
        } else {
            AI_STRAT_COUNTER_TECH
        }
    } else if enemy_garrisons >= 2 && base_s == AI_STRAT_ATTRITION {
        AI_STRAT_ATTRITION
    } else {
        base_s
    };

    let (left_sec, right_sec) = team_left_right_flanks(team);
    let left_lane = sector_to_entry_lane(left_sec);
    let right_lane = sector_to_entry_lane(right_sec);
    let t_left = bb.lane_enemy_threat[left_lane];
    let t_ctr = bb.lane_enemy_threat[1];
    let t_right = bb.lane_enemy_threat[right_lane];
    let p_left = bb.lane_ally_power[left_lane];
    let p_right = bb.lane_ally_power[right_lane];

    let new_axis = if !auto_a {
        cur_a
    } else if home_under_threat {
        AI_AXIS_DEF_DEPTH
    } else if (s.sec_owner[left_sec] == team_i && (s.sec_contested[left_sec] != 0 || t_left > p_left + 80))
        || (s.sec_owner[right_sec] == team_i && (s.sec_contested[right_sec] != 0 || t_right > p_right + 80))
    {
        // Enemy flank hook threatening our wing -> swing into active Flank Denial!
        AI_AXIS_FLANK_DENY
    } else if vp_diff >= 240 && owned_cnt >= 3 {
        // Protect winning lead with elastic defense in depth!
        AI_AXIS_DEF_DEPTH
    } else if vp_diff <= -120 || owned_cnt < 2 {
        // Need sectors! Probe spotted threat across all 3 lanes & exploit the weakest unowned approach!
        let left_open = s.sec_owner[left_sec] != team_i && t_left + 70 < t_ctr && t_left <= t_right;
        let right_open = s.sec_owner[right_sec] != team_i && t_right + 70 < t_ctr && t_right < t_left;
        let ctr_open = s.sec_owner[2] != team_i && t_ctr + 70 < t_left.min(t_right);
        let both_flanks_open = s.sec_owner[left_sec] != team_i
            && s.sec_owner[right_sec] != team_i
            && t_ctr >= 170
            && t_left < 110
            && t_right < 110;
        if both_flanks_open {
            AI_AXIS_PINCER
        } else if left_open {
            AI_AXIS_LEFT
        } else if right_open {
            AI_AXIS_RIGHT
        } else if ctr_open {
            AI_AXIS_CENTER
        } else if s.sec_owner[2] != team_i && t_ctr <= 130 {
            AI_AXIS_CENTER
        } else {
            base_map_axis(s, team, new_strat)
        }
    } else {
        base_map_axis(s, team, new_strat)
    };

    if auto_s { s.ai_dyn_strat[t_idx] = new_strat; }
    if auto_a { s.ai_dyn_axis[t_idx] = new_axis; }
    (new_strat, new_axis)
}

/// Priority ordering of the 3 mid-map sectors `[primary, secondary, tertiary]` for `axis_id`.
#[inline]
fn axis_sector_order(s: &SimState, team: u8, home_sec: usize, axis_id: u8) -> [usize; 3] {
    let (near_f, far_f) = near_far_flanks(s, home_sec);
    let (left_f, right_f) = team_left_right_flanks(team);
    match axis_id {
        AI_AXIS_CENTER => [2, near_f, far_f],
        AI_AXIS_LEFT => [left_f, 2, right_f],
        AI_AXIS_RIGHT => [right_f, 2, left_f],
        AI_AXIS_PINCER => [near_f, far_f, 2],
        AI_AXIS_DEF_DEPTH => [near_f, 2, far_f],
        AI_AXIS_FLANK_DENY => [near_f, 2, far_f],
        _ => [2, near_f, far_f],
    }
}

#[allow(clippy::too_many_arguments)]
fn pick_idle_combat_sector(
    s: &mut SimState,
    i: usize,
    ut: u8,
    team_i: i32,
    home_sec: usize,
    enemy_home: usize,
    owned_cnt: usize,
    mid_all_owned: bool,
    home_under_threat: bool,
) -> usize {
    let team = (team_i as u8) & 1;
    let strat_id = resolve_team_strategy(s, team);
    let axis_id = resolve_team_axis(s, team, strat_id);
    let [p0, p1, p2] = axis_sector_order(s, team, home_sec, axis_id);
    if home_under_threat {
        home_sec
    } else if mid_all_owned && s.sec_owner[enemy_home] != team_i {
        enemy_home
    } else if owned_cnt >= 3 && s.sec_owner[enemy_home] != team_i {
        let rem_flank = if s.sec_owner[p0] != team_i {
            Some(p0)
        } else if s.sec_owner[p1] != team_i {
            Some(p1)
        } else if s.sec_owner[p2] != team_i {
            Some(p2)
        } else {
            None
        };
        match rem_flank {
            Some(flank) if (i & 1) == 0 => flank,
            _ => enemy_home,
        }
    } else {
        let def = &UNIT_DEFS[ut as usize];
        // Defensive Doctrines hold strongpoints early (tick < 420) before counter-punching outward!
        if axis_id == AI_AXIS_DEF_DEPTH && s.tick < 420 {
            if s.sec_owner[p0] != team_i || s.sec_contested[p0] != 0 { return p0; }
            if s.sec_owner[2] != team_i || s.sec_contested[2] != 0 { return 2; }
            return p0;
        }
        if axis_id == AI_AXIS_FLANK_DENY {
            // Defend our own near flank (`p0`), contest high-value Bravo (`2`), and raid far flank (`p2`) only when contested or after securing p0+Bravo!
            if s.sec_contested[p0] != 0 || s.sec_owner[p0] == (team ^ 1) as i32 { return p0; }
            if s.sec_owner[2] != team_i || s.sec_contested[2] != 0 { return 2; }
            if s.sec_contested[p2] != 0 || s.sec_owner[p2] != team_i { return p2; }
        }
        // Main Effort Axis (Schwerpunkt): commit 75% of spearhead units to `p0` until captured!
        if matches!(axis_id, AI_AXIS_LEFT | AI_AXIS_RIGHT | AI_AXIS_CENTER) {
            if s.sec_owner[p0] != team_i && (i % 4 != 3) {
                return p0;
            }
            if s.sec_owner[p1] != team_i { return p1; }
            if s.sec_owner[p2] != team_i { return p2; }
            return enemy_home;
        }
        if axis_id == AI_AXIS_PINCER {
            let wing = if (i & 1) == 0 { p0 } else { p1 };
            if s.sec_owner[wing] != team_i { return wing; }
            let other = if wing == p0 { p1 } else { p0 };
            if s.sec_owner[other] != team_i { return other; }
            if s.sec_owner[2] != team_i { return 2; }
            return enemy_home;
        }
        if is_recon_inf(def) || def.special == SpecialKind::Jetpack || def.terrain_affinity == AFFINITY_WOODS {
            if s.sec_owner[p0] != team_i { p0 }
            else if s.sec_owner[p1] != team_i { p1 }
            else if s.sec_owner[p2] != team_i { p2 }
            else { enemy_home }
        } else if s.sec_owner[p0] != team_i && s.rand_int(3) < 2 {
            p0
        } else if s.sec_owner[p1] != team_i && s.rand_int(2) == 0 {
            p1
        } else if s.sec_owner[p2] != team_i {
            p2
        } else if s.sec_owner[p0] != team_i {
            p0
        } else {
            enemy_home
        }
    }
}

/// Execute one deterministic Art-of-War operational squad decision pass for `team` (0 = Blue, 1 = Red).
pub fn run_team_ai(sim: &mut Simulation, s: &mut SimState, team: u8) {
    let tick = s.tick;
    let profile = diff_profile(s.ai_difficulty);
    // Apply selected AI Commander Difficulty (cycle cadence, APM cap, focus radius & Art-of-War playbook)
    // in BOTH Human-vs-AI AND AI-vs-AI modes! Stagger Blue half a cycle from Red so both never spike together.
    let human_fair = true;
    let team_phase = if team == 1 {
        profile.cycle_phase
    } else {
        (profile.cycle_phase / 2).max(1)
    };
    if tick % profile.cycle_ticks != team_phase {
        return;
    }

    let t_idx = (team as usize) & 1;
    let fac_id = s.team_faction_id(team);
    let team_i = team as i32;
    let enemy_team = team ^ 1;
    let push_dir: i32 = if team == 0 { 1 } else { -1 };
    let home_sec = if team == 0 { 0usize } else { 4usize };
    let enemy_home = if team == 0 { 4usize } else { 0usize };
    let is_mission_red = team == 1 && s.scenario_mode == 0;
    let sectors = s.map_spec().sectors;
    let owned_cnt = (0..NUM_SECTORS).filter(|&k| s.sec_owner[k] == team_i).count();
    let mid_all_owned = s.sec_owner[1] == team_i && s.sec_owner[2] == team_i && s.sec_owner[3] == team_i;
    let eh_x = sectors[enemy_home].x_tiles * TILE_PX + 8;
    let eh_y = sectors[enemy_home].y_tiles * TILE_PX + 8;
    let hm_x = sectors[home_sec].x_tiles * TILE_PX + 8;
    let hm_y = sectors[home_sec].y_tiles * TILE_PX + 8;

    // ------------------------------------------------------------------------
    // 1. Single-Pass O(N) Tactical Census & Spatial Pre-Indexing!
    // ------------------------------------------------------------------------
    let mut cmd_cnt = 0i32;
    let mut sup_cnt = 0i32;
    let mut salvage_cnt = 0i32;
    let mut uav_cnt = 0i32;
    let mut recon_cnt = 0i32;
    let mut aa_cnt = 0i32;
    let mut intc_cnt = 0i32;
    let mut sead_cnt = 0i32;
    let mut arty_cnt = 0i32;
    let mut inf_cnt = 0i32;
    let mut empty_apc_cnt = 0i32;
    let mut vtl_cnt = 0i32;
    let mut anti_armor_cnt = 0i32;
    let mut overseer_cnt = 0i32;
    let mut expendable_cnt = 0i32;
    let mut active_sup_with_cargo = 0i32;
    let mut enemy_air_spotted = 0i32;
    let mut enemy_armor_spotted = 0i32;
    let mut enemy_inf_spotted = 0i32;
    let mut enemy_bldg_seen = [false; MAX_BUILDINGS];

    let mut idx = AiIndex {
        spotted_enemies: Vec::with_capacity(64),
        spotted_heavy_armor: Vec::with_capacity(24),
        spotted_aa: Vec::with_capacity(16),
        spotted_nonradar_aa: Vec::with_capacity(12),
        spotted_active_radar: Vec::with_capacity(8),
        spotted_enemy_sead: Vec::with_capacity(8),
        spotted_cb_arty: Vec::with_capacity(8),
        spotted_enemy_logistics: Vec::with_capacity(16),
        friendly_sup: Vec::with_capacity(8),
        friendly_expendables: Vec::with_capacity(16),
        needy_allies: Vec::with_capacity(32),
        threatened_hvts: Vec::with_capacity(16),
        spotted_enemy_bldgs: Vec::with_capacity(16),
        open_bldgs: Vec::with_capacity(64),
    };

    let mut front_x_sum: i64 = 0;
    let mut front_y_sum: i64 = 0;
    let mut front_cnt: i64 = 0;
    let mut front_lead_x: i32 = if team == 0 { sectors[0].x_tiles * TILE_PX } else { sectors[4].x_tiles * TILE_PX };
    let mut friendly_near_enemy_home: i32 = 0;
    let mut enemy_near_home: bool = false;

    for i in 0..MAX_UNITS {
        if s.u_active[i] == 0 { continue; }
        let ut = s.u_type[i] as usize;
        if ut >= UNIT_DEFS.len() { continue; }
        let def = &UNIT_DEFS[ut];
        if s.u_team[i] == team {
            if def.is_command { cmd_cnt += 1; }
            if def.is_supply {
                sup_cnt += 1;
                if s.u_ammo[i] > 20 {
                    if s.u_ammo[i] > 80 { active_sup_with_cargo += 1; }
                    idx.friendly_sup.push(i);
                }
            }
            if (def.traits & TRAIT_SALVAGE) != 0 { salvage_cnt += 1; }
            if is_recon_uav(def) { uav_cnt += 1; }
            if def.tab == TAB_REC { recon_cnt += 1; }
            if def.tab == TAB_AA || def.is_jammer || def.target_domain == TARGET_AIR { aa_cnt += 1; }
            if is_air_interceptor(def) { intc_cnt += 1; }
            if is_sead_unit(def) { sead_cnt += 1; }
            if is_indirect_arty(def) { arty_cnt += 1; }
            if def.tab == TAB_INF && def.can_garrison { inf_cnt += 1; }
            if is_apc_carrier(def) && s.u_state[i] != STATE_EMBARKED && s.u_passenger_cnt[i] == 0 {
                empty_apc_cnt += 1;
            }
            if def.tab == TAB_VTL { vtl_cnt += 1; }
            if def.dmg_family == DMG_HEAT_AT || def.pen >= 12 || def.alt_pen >= 12 { anti_armor_cnt += 1; }
            if (def.traits & TRAIT_OVERSEER) != 0 { overseer_cnt += 1; }
            if (def.traits & TRAIT_EXPENDABLE) != 0 {
                expendable_cnt += 1;
                if s.u_state[i] != STATE_EMBARKED && s.u_state[i] != STATE_ROUTED {
                    idx.friendly_expendables.push(i);
                }
            }
            if s.u_state[i] != STATE_EMBARKED {
                if !def.is_supply && !def.is_air && s.u_state[i] != STATE_ROUTED {
                    let hp_miss = ((s.u_max_hp[i] - s.u_hp[i]).max(0) as i32 * 100) / s.u_max_hp[i].max(1) as i32;
                    let ammo_miss = if def.ammo > 0 { ((def.ammo - s.u_ammo[i]).max(0) as i32 * 100) / def.ammo as i32 } else { 0 };
                    let stress_need = if s.u_stress[i] > 280 { (s.u_stress[i] as i32) / 15 } else { 0 };
                    let need = hp_miss * 3 + ammo_miss * 2 + stress_need;
                    if need >= 24 {
                        idx.needy_allies.push((i, need));
                    }
                    if (def.tab == TAB_ARM || def.is_command)
                        && (s.u_stress[i] > 280 || s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 60)
                    {
                        idx.threatened_hvts.push(i);
                    }
                }
                if !def.is_supply && !def.is_air && !def.is_command && !is_apc_carrier(def) && !is_indirect_arty(def) {
                    let ux = s.u_x[i] >> FP_SHIFT;
                    let uy = s.u_y[i] >> FP_SHIFT;
                    front_x_sum += ux as i64;
                    front_y_sum += uy as i64;
                    front_cnt += 1;
                    if (team == 0 && ux > front_lead_x) || (team == 1 && ux < front_lead_x) {
                        front_lead_x = ux;
                    }
                    if dist_sq_px(ux, uy, eh_x, eh_y) <= 620 * 620 {
                        friendly_near_enemy_home += 1;
                    }
                }
            }
        } else if s.u_state[i] != STATE_EMBARKED && (s.u_spotted[i] & (1 << team)) != 0 {
            idx.spotted_enemies.push(i);
            if dist_sq_px(s.u_x[i] >> FP_SHIFT, s.u_y[i] >> FP_SHIFT, hm_x, hm_y) <= 380 * 380 {
                enemy_near_home = true;
            }
            if def.is_air { enemy_air_spotted += 1; }
            if def.front_armor > 0 { enemy_armor_spotted += 1; }
            if def.can_garrison { enemy_inf_spotted += 1; }
            if def.front_armor >= 6 { idx.spotted_heavy_armor.push(i); }
            let is_aa_threat = def.dmg_family == DMG_AA_FLAK
                || def.alt_dmg_family == DMG_AA_FLAK
                || def.target_domain == TARGET_AIR;
            if is_aa_threat && ((def.traits & TRAIT_RADAR_AA) == 0 || s.u_radar_off[i] == 0) {
                idx.spotted_aa.push(i);
                if (def.traits & TRAIT_RADAR_AA) == 0 {
                    idx.spotted_nonradar_aa.push(i);
                }
            }
            if (def.traits & TRAIT_RADAR_AA) != 0 && s.u_radar_off[i] == 0 {
                idx.spotted_active_radar.push(i);
            }
            if is_sead_unit(def) {
                idx.spotted_enemy_sead.push(i);
            }
            if (def.traits & TRAIT_INDIRECT_ARTY) != 0 && s.u_cb_ping_ttl[i] > 0 {
                idx.spotted_cb_arty.push(i);
            }
            if def.is_supply || def.is_command || is_indirect_arty(def) || (def.traits & TRAIT_OVERSEER) != 0 {
                idx.spotted_enemy_logistics.push(i);
            }
            let gb = s.u_garrison_bldg[i];
            if gb >= 0 && (gb as usize) < MAX_BUILDINGS {
                enemy_bldg_seen[gb as usize] = true;
            }
        }
    }

    let nb = (s.bldg_count as usize).min(MAX_BUILDINGS);
    for b in 0..nb {
        if s.b_active[b] == 0 { continue; }
        if enemy_bldg_seen[b] && s.b_team[b] == enemy_team as i8 && s.b_occ_cnt[b] > 0 {
            idx.spotted_enemy_bldgs.push(b);
        } else if (s.b_team[b] == -1 || s.b_team[b] == team as i8)
            && s.b_occ_cnt[b] < s.b_cap[b]
            && (s.b_hp[b] as i32 * 100) >= (s.b_max_hp[b].max(1) as i32 * 40)
        {
            idx.open_bldgs.push(b);
        }
    }

    let (front_cx, front_cy) = if front_cnt > 0 {
        ((front_x_sum / front_cnt) as i32, (front_y_sum / front_cnt) as i32)
    } else {
        (sectors[2].x_tiles * TILE_PX, sectors[2].y_tiles * TILE_PX)
    };
    let home_under_threat = s.sec_contested[home_sec] != 0
        || s.sec_owner[home_sec] == enemy_team as i32
        || (s.sec_owner[home_sec] != team_i && tick >= 200)
        || enemy_near_home;

    let (inf, bb) = build_influence_and_blackboard(s, &idx, team, home_sec, enemy_home);

    // Dynamically adapt Strategy & Maneuver Axis in real time based on Fog-of-War-honest battlefield intel!
    let (strat_id, axis_id) = update_dynamic_doctrine(
        s,
        team,
        &bb,
        owned_cnt,
        home_under_threat,
        enemy_armor_spotted,
        enemy_air_spotted,
        anti_armor_cnt,
        idx.spotted_enemy_bldgs.len() as i32,
    );
    let sp = strategy_profile(strat_id);
    let is_defensive_axis = matches!(axis_id, AI_AXIS_DEF_DEPTH | AI_AXIS_FLANK_DENY);

    // Compute Safe Forward Assembly / Staging Point aligned to dynamically chosen Maneuver/Defense Axis!
    let axis_secs = axis_sector_order(s, team, home_sec, axis_id);
    let (near_f, far_f) = near_far_flanks(s, home_sec);
    let stage_lane_sec = if home_under_threat {
        home_sec
    } else if axis_id == AI_AXIS_FLANK_DENY {
        // Active Flank Denial stages mobile central reserve ready to swing near-flank, center, or far-flank symmetrically!
        if s.sec_contested[near_f] != 0 { near_f } else if s.sec_contested[far_f] != 0 { far_f } else { 2 }
    } else if axis_id == AI_AXIS_DEF_DEPTH {
        // Defense in Depth stages just behind near stronghold before counter-punching!
        if s.sec_owner[axis_secs[0]] != team_i { axis_secs[0] } else { 2 }
    } else if matches!(axis_id, AI_AXIS_LEFT | AI_AXIS_RIGHT | AI_AXIS_CENTER) {
        if s.sec_owner[axis_secs[0]] != team_i {
            axis_secs[0]
        } else if s.sec_owner[axis_secs[1]] != team_i {
            axis_secs[1]
        } else {
            axis_secs[2]
        }
    } else if axis_id == AI_AXIS_PINCER || strat_id == AI_STRAT_FLANK_RAID {
        if s.sec_owner[axis_secs[0]] != team_i { axis_secs[0] }
        else if s.sec_owner[axis_secs[1]] != team_i { axis_secs[1] }
        else { 2 }
    } else {
        [1usize, 2, 3][bb.pinning_lane.min(2)]
    };
    let stage_raw_x = if team == 0 {
        (front_cx - 240).clamp(hm_x + 48, (WORLD_W_PX / 2) - 168)
    } else {
        (front_cx + 240).clamp((WORLD_W_PX / 2) + 168, hm_x - 48)
    };
    let stage_raw_y = ((sectors[stage_lane_sec].y_tiles * TILE_PX + 8) + front_cy) / 2;
    let (stage_tx, stage_ty) = {
        let btx = (stage_raw_x / TILE_PX).clamp(8, MAP_W as i32 - 9);
        let bty = (stage_raw_y / TILE_PX).clamp(8, MAP_H as i32 - 9);
        let mut best = (btx, bty);
        'st_find: for r in 0..=8i32 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if r > 0 && dx.abs() != r && dy.abs() != r { continue; }
                    let tx = (btx + dx).clamp(8, MAP_W as i32 - 9);
                    let ty = (bty + dy).clamp(8, MAP_H as i32 - 9);
                    let tt = s.tile_type[(ty as usize) * MAP_W + (tx as usize)];
                    if is_tile_passable(MOVE_WHEEL, tt) && inf.enemy_threat_at_px(tx * TILE_PX, ty * TILE_PX) == 0 {
                        best = (tx, ty);
                        break 'st_find;
                    }
                }
            }
        }
        best
    };
    let stage_x = stage_tx * TILE_PX + 8;
    let stage_y = stage_ty * TILE_PX + 8;

    let cycle = (tick / profile.cycle_ticks.max(1)).max(0) as usize;
    let (focus_x, focus_y) = if human_fair {
        if home_under_threat && (cycle & 1) == 0 {
            (hm_x, hm_y)
        } else {
            let mut hotspots = [(0i32, 0i32); 11];
            let mut hs_cnt = 0usize;
            if front_cnt > 0 {
                hotspots[hs_cnt] = (front_cx, front_cy);
                hs_cnt += 1;
            }
            // Always check our Forward Assembly Point so staged combined-arms waves launch cleanly!
            hotspots[hs_cnt] = (stage_x, stage_y);
            hs_cnt += 1;
            if profile.allow_choke_anchors
                && let Some(ci) = bb.primary_choke
                && hs_cnt < 10
            {
                hotspots[hs_cnt] = (bb.chokes[ci].x_px, bb.chokes[ci].y_px);
                hs_cnt += 1;
            }
            if profile.allow_raiding
                && let Some((_, rx, ry, _)) = bb.raid_target
                && hs_cnt < 10
            {
                hotspots[hs_cnt] = (rx, ry);
                hs_cnt += 1;
            }
            for &k in &[2usize, 1, 3, home_sec, enemy_home] {
                if s.sec_contested[k] != 0 && hs_cnt < 10 {
                    hotspots[hs_cnt] = (sectors[k].x_tiles * TILE_PX + 8, sectors[k].y_tiles * TILE_PX + 8);
                    hs_cnt += 1;
                }
            }
            let rot_sec = &sectors[cycle % NUM_SECTORS];
            hotspots[hs_cnt] = (rot_sec.x_tiles * TILE_PX + 8, rot_sec.y_tiles * TILE_PX + 8);
            hs_cnt += 1;
            hotspots[cycle % hs_cnt]
        }
    } else {
        (front_cx, front_cy)
    };

    let mut budget = AiBudget::new(human_fair, profile, focus_x, focus_y);

    // ------------------------------------------------------------------------
    // 2. Anti-Trickle Wave & Priority Counter-Buy Requisition Economy!
    //    - Urgent needs (CV < 2, Home Threatened, 0 Recon, 0 AA vs Air, Supply) buy immediately.
    //    - Combat reinforcements BANK REQ to Wave Threshold (`180-235 REQ`) then deploy as a
    //      cohesive Combined-Arms Platoon Wave (`CMD_SPAWN_PLATOON` = 1 cmd!) or 2-3 card wave
    //      staged at the Forward Assembly Point `(stage_x, stage_y)` — NEVER 1-by-1 trickle feeding!
    // ------------------------------------------------------------------------
    let needy_cnt = idx.needy_allies.len() as i32;
    let enemy_garrisons = idx.spotted_enemy_bldgs.len() as i32;
    let enemy_radars = idx.spotted_active_radar.len() as i32;
    let (b_vp_rate, r_vp_rate) = Simulation::conquest_vp_rates(s);
    let my_vp_rate = if team == 0 { b_vp_rate } else { r_vp_rate };
    let foe_vp_rate = if team == 0 { r_vp_rate } else { b_vp_rate };
    let vp_diff = s.score[t_idx] - s.score[enemy_team as usize];
    let losing_vp = foe_vp_rate > my_vp_rate || vp_diff < -120;
    let winning_vp = my_vp_rate > foe_vp_rate && vp_diff > 180;
    let target_cvs = if (losing_vp && tick > 180) || (tick > 220 && owned_cnt < 3) {
        sp.desired_cvs.max(3)
    } else if tick > 450 && owned_cnt >= 2 {
        sp.desired_cvs
    } else {
        2
    };

    if !budget.exhausted() && s.req[t_idx] >= 45 && s.unit_alive < 440 && (!is_mission_red || tick > 180) {
        if s.deck_card_cnt[t_idx] > 0 {
            let eff_wave_thresh = if home_under_threat {
                80
            } else if losing_vp {
                (sp.wave_req_thresh - 40).max(135)
            } else {
                sp.wave_req_thresh
            };

            // A. Cohesive 1-Command Platoon Wave (`CMD_SPAWN_PLATOON`) when Wave REQ is banked!
            //    ONLY true survival emergencies (`cmd_cnt == 0`, `home_under_threat`, `recon_cnt == 0`,
            //    `enemy_air >= 2 && aa == 0`, or zero supply with >=3 wounded) interrupt reserve wave banking!
            let emergency_need = cmd_cnt == 0
                || home_under_threat
                || (active_sup_with_cargo == 0 && needy_cnt >= 3 && sup_cnt < 3)
                || recon_cnt == 0
                || (enemy_air_spotted >= 2 && aa_cnt == 0);
            let mut spawned_platoon_wave = false;
            if !emergency_need
                && profile.allow_squad_form
                && s.req[t_idx] >= eff_wave_thresh
                && s.unit_alive < 410
            {
                let pref_plts: [u8; 5] = match strat_id {
                    AI_STRAT_BLITZ => [0, 1, 2, 3, 6],
                    AI_STRAT_ATTRITION => [3, 5, 1, 0, 6],
                    AI_STRAT_FLANK_RAID => [0, 1, 2, 4, 6],
                    AI_STRAT_COUNTER_TECH => [3, 1, 0, 6, 2],
                    _ => [0, 1, 2, 3, 6],
                };
                let heavy_enemy_aa = idx.spotted_aa.len() >= 2;
                let avail_req = s.req[t_idx];
                let card_cnt = (s.deck_card_cnt[t_idx].max(0) as usize).min(MAX_DECK_CARDS);
                let mut best_plt: Option<(u8, i32)> = None;
                let rot_off = ((tick / 60) as usize) % pref_plts.len();
                for (rank, idx_p) in (0..pref_plts.len()).enumerate() {
                    let p = pref_plts[(idx_p + rot_off) % pref_plts.len()];
                    let mut rem_r = avail_req;
                    let mut cnt = 0i32;
                    let mut combat_val = 0i32;
                    for slot in 0..card_cnt {
                        if s.deck_platoon[t_idx][slot] != p || s.deck_rem[t_idx][slot] == 0 {
                            continue;
                        }
                        let ut = s.deck_unit[t_idx][slot];
                        if (ut as usize) >= NUM_UNIT_TYPES { continue; }
                        let d = &UNIT_DEFS[ut as usize];
                        if d.is_command && cmd_cnt > target_cvs { continue; }
                        if is_indirect_arty(d) && arty_cnt >= sp.max_arty { continue; }
                        let trn = s.deck_trn[t_idx][slot];
                        let tcost = if trn != NO_TRANSPORT && (trn as usize) < NUM_UNIT_TYPES { UNIT_DEFS[trn as usize].cost } else { 0 };
                        let cost = d.cost + tcost;
                        if rem_r >= cost {
                            rem_r -= cost;
                            cnt += 1;
                            combat_val += cost;
                            if empty_apc_cnt >= 3 && trn != NO_TRANSPORT && (trn as usize) < NUM_UNIT_TYPES && is_apc_carrier(&UNIT_DEFS[trn as usize]) {
                                combat_val -= 85; // Already have >=3 idle APC shuttles — favor foot troops, armor & fire support!
                            }
                            if heavy_enemy_aa && is_attack_vtol(d) {
                                combat_val -= 110; // Don't feed attack VTOLs into an active enemy IADS wall!
                            }
                            if enemy_armor_spotted >= 2 && (d.pen >= 12 || d.dmg_family == DMG_HEAT_AT) {
                                combat_val += 80;
                            }
                            if enemy_air_spotted > 0 && d.tab == TAB_AA {
                                combat_val += 90;
                            }
                            if enemy_garrisons > 0 && (d.traits & (TRAIT_THERMOBARIC | TRAIT_NEURO_TOXIN)) != 0 {
                                combat_val += 80;
                            }
                        }
                    }
                    if cnt >= 2 && combat_val >= 115 {
                        let score = combat_val + (5 - rank as i32) * 35;
                        if best_plt.is_none_or(|(_, bs)| score > bs) {
                            best_plt = Some((p, score));
                        }
                    }
                }
                if let Some((plt, _)) = best_plt {
                    let (wx, wy) = if home_under_threat { (hm_x, hm_y) } else { (stage_x, stage_y) };
                    let cmd = Command::spawn_platoon(team, plt, wx << FP_SHIFT, wy << FP_SHIFT);
                    if budget.try_issue(sim, s, &cmd, budget.focus_x, budget.focus_y, false) {
                        spawned_platoon_wave = true;
                    }
                }
            }

            // B. Priority Emergency Counters OR Multi-Card Combined-Arms Reserve Wave (3 cards in 1 burst)!
            //    NEVER drain bank below wave threshold for non-urgent dribbles — bank reserves to bolster!
            if !spawned_platoon_wave && (emergency_need || s.req[t_idx] >= eff_wave_thresh || !profile.allow_squad_form) {
                let max_buys = if s.req[t_idx] >= eff_wave_thresh && s.unit_alive < 410 {
                    3
                } else {
                    1
                };
                for buy_pass in 0..max_buys {
                    if budget.exhausted() || s.req[t_idx] < 45 || s.unit_alive >= 440 {
                        break;
                    }
                    let avail_req = s.req[t_idx];
                    let roll = s.rand_int(100);
                    let mut decision = BuyDecision::Skip;
                    let mut is_urgent = false;

                    if cmd_cnt < target_cvs {
                        is_urgent = cmd_cnt < 2;
                        decision = pick_card_or_save(s, team, avail_req, 85, |d, trn| {
                            if d.is_command {
                                // Prefer armored CVs (Sovereign/Warden/Foundry) or garrisonable CVs (Veil/Praetor/Commissar)
                                // over ultra-fragile 80-HP bikes when reinforcing under combat attrition!
                                let mob_bonus = if trn.is_some() { 45 } else if d.can_garrison { 48 } else { 32 };
                                let arm_bonus = d.front_armor as i32 * 4 + if strat_id == AI_STRAT_BLITZ { d.front_armor as i32 * 2 } else { 0 };
                                220 + mob_bonus + arm_bonus - d.cost / 3
                            } else {
                                0
                            }
                        });
                    }
                    if matches!(decision, BuyDecision::Skip)
                        && ((active_sup_with_cargo == 0 && needy_cnt >= 2 && sup_cnt < 3)
                            || (sup_cnt < 2 && needy_cnt >= 5))
                    {
                        is_urgent = true;
                        decision = pick_card_or_save(s, team, avail_req, 40, |d, _| {
                            if d.is_supply {
                                150 + if (d.traits & TRAIT_SALVAGE) != 0 && s.wreck_alive > 0 { 35 } else { 0 }
                            } else {
                                0
                            }
                        });
                    }
                    if matches!(decision, BuyDecision::Skip) && salvage_cnt == 0 && s.wreck_alive >= 2 && sup_cnt < 3 {
                        decision = pick_card_or_save(s, team, avail_req, 35, |d, _| {
                            if (d.traits & TRAIT_SALVAGE) != 0 { 160 } else { 0 }
                        });
                    }
                    if matches!(decision, BuyDecision::Skip)
                        && (recon_cnt == 0 || (uav_cnt == 0 && recon_cnt < 2) || (strat_id == AI_STRAT_FLANK_RAID && recon_cnt < 3))
                        && recon_cnt < sp.max_recon
                    {
                        is_urgent = recon_cnt == 0;
                        decision = pick_card_or_save(s, team, avail_req, 45, |d, _| {
                            if d.tab == TAB_REC {
                                120 + if d.is_air { 40 } else if (d.traits & TRAIT_GSR) != 0 { 25 } else { 15 }
                            } else {
                                0
                            }
                        });
                    }
                    if matches!(decision, BuyDecision::Skip)
                        && enemy_air_spotted > 0
                        && intc_cnt == 0
                        && vtl_cnt < sp.max_vtl
                        && aa_cnt >= 1
                    {
                        decision = pick_card_or_save(s, team, avail_req, 70, |d, _| {
                            if is_air_interceptor(d) { 240 } else { 0 }
                        });
                    }
                    if matches!(decision, BuyDecision::Skip)
                        && enemy_air_spotted > 0
                        && aa_cnt < (enemy_air_spotted + 1).min(sp.max_aa)
                    {
                        is_urgent = aa_cnt == 0;
                        decision = pick_card_or_save(s, team, avail_req, 75, |d, _| {
                            if is_air_interceptor(d) && (aa_cnt >= 1 || enemy_air_spotted >= 2) {
                                235 // Scramble Air-Superiority Interceptors (Falcon/Raven) once SAM net is online!
                            } else if (d.tab == TAB_AA || d.target_domain == TARGET_AIR) && !d.is_jammer {
                                160 + d.range_px / 10
                            } else if d.tab == TAB_AA {
                                110
                            } else {
                                0
                            }
                        });
                    }
                    if matches!(decision, BuyDecision::Skip) && enemy_radars > 0 && sead_cnt == 0 && vtl_cnt < sp.max_vtl {
                        decision = pick_card_or_save(s, team, avail_req, 75, |d, _| {
                            if is_sead_unit(d) { 185 } else { 0 }
                        });
                    }
                    if matches!(decision, BuyDecision::Skip)
                        && enemy_armor_spotted >= sp.counter_armor_thresh
                        && anti_armor_cnt < enemy_armor_spotted.min(5)
                        && (avail_req >= eff_wave_thresh || home_under_threat || anti_armor_cnt == 0)
                    {
                        decision = pick_card_or_save(s, team, avail_req, 85, |d, _| {
                            if d.tab == TAB_ARM && d.dmg_family == DMG_KINETIC_AP && d.pen >= 20 {
                                180 + (d.pen as i32) * 5 // Prefer KE-21/23 ERA-piercing Tank Destroyers vs Heavy ERA!
                            } else if d.dmg_family == DMG_HEAT_AT || d.code == "KRT" || (d.tab == TAB_ARM && d.pen >= 13) {
                                140 + (d.pen as i32) * 5 + if strat_id == AI_STRAT_COUNTER_TECH && d.cost <= 135 { 25 } else { 0 }
                            } else {
                                0
                            }
                        });
                    }
                    if matches!(decision, BuyDecision::Skip) && expendable_cnt >= 2 && overseer_cnt == 0 {
                        is_urgent = true;
                        decision = pick_card_or_save(s, team, avail_req, 45, |d, _| {
                            if is_overseer_role(d) { 170 } else { 0 }
                        });
                    }

                    let wave_ready = buy_pass > 0
                        || avail_req >= eff_wave_thresh
                        || home_under_threat
                        || !profile.allow_squad_form;

                    if matches!(decision, BuyDecision::Skip) && wave_ready && inf_cnt < 6 {
                        decision = pick_card_or_save(s, team, avail_req, 45, |d, trn| {
                            if d.tab == TAB_INF && d.can_garrison && !is_dedicated_aa(d) {
                                // When >= 2 empty APCs are already on the map, strongly prefer cheap ON-FOOT
                                // infantry (`trn.is_none()`) so carriers have fresh troops to shuttle forward!
                                let trn_adj = if empty_apc_cnt >= 2 {
                                    if trn.is_none() { 40 } else if trn.is_some_and(is_apc_carrier) { -28 } else { 5 }
                                } else if trn.is_some() {
                                    22
                                } else {
                                    10
                                };
                                let line_bonus = if !is_foot_atgm(d) { 18 } else { 0 };
                                100 + trn_adj + line_bonus
                                    + if enemy_garrisons > 0 && (d.traits & (TRAIT_THERMOBARIC | TRAIT_NEURO_TOXIN)) != 0 { 45 } else { 0 }
                            } else {
                                0
                            }
                        });
                    }
                    if matches!(decision, BuyDecision::Skip)
                        && wave_ready
                        && (enemy_garrisons >= 1 || enemy_inf_spotted >= 5 || (strat_id == AI_STRAT_ATTRITION && tick > 220))
                        && arty_cnt < sp.max_arty
                    {
                        decision = pick_card_or_save(s, team, avail_req, 70, |d, _| {
                            if is_indirect_arty(d) && (d.traits & TRAIT_SMOKE_ARTY) == 0 {
                                135 + if enemy_garrisons > 0 && (d.traits & (TRAIT_THERMOBARIC | TRAIT_NEURO_TOXIN)) != 0 { 45 } else { 0 }
                            } else {
                                0
                            }
                        });
                    }

                    if matches!(decision, BuyDecision::Skip) && wave_ready {
                        let eff_floor = if losing_vp || home_under_threat {
                            15
                        } else if winning_vp {
                            sp.live_reserve_floor + 20
                        } else {
                            sp.live_reserve_floor
                        };
                        if avail_req >= eff_floor + 45 {
                            let mut w = sp.tab_weights;
                            match fac_id {
                                FACTION_FERRUM => { w[TAB_ARM as usize] += 6; w[TAB_INF as usize] += 6; w[TAB_ART as usize] += 4; }
                                FACTION_CHIMERA => { w[TAB_ARM as usize] += 5; w[TAB_INF as usize] += 5; w[TAB_REC as usize] += 3; w[TAB_VTL as usize] += 3; }
                                _ => { w[TAB_ARM as usize] += 5; w[TAB_AA as usize] += 4; w[TAB_REC as usize] += 4; }
                            }
                            if inf_cnt < 8 {
                                w[TAB_INF as usize] += if empty_apc_cnt >= 2 { 16 } else { 10 };
                            }
                            if idx.spotted_aa.len() >= 2 {
                                // Enemy has an active IADS net: stop buying extra Attack VTOLs unless SEAD/CAP!
                                w[TAB_VTL as usize] = (w[TAB_VTL as usize] / 4).max(1);
                                w[TAB_ARM as usize] += 6;
                                w[TAB_ART as usize] += 4;
                            }
                            if losing_vp {
                                w[TAB_ARM as usize] += 12;
                                w[TAB_INF as usize] += 10;
                                w[TAB_ART as usize] = (w[TAB_ART as usize] / 2).max(2);
                            } else if winning_vp {
                                w[TAB_AA as usize] += 8;
                                w[TAB_ART as usize] += 8;
                                w[TAB_INF as usize] += 6;
                            }
                            if arty_cnt >= sp.max_arty { w[TAB_ART as usize] = 0; }
                            if aa_cnt >= sp.max_aa { w[TAB_AA as usize] = 0; }
                            if recon_cnt >= sp.max_recon { w[TAB_REC as usize] = 0; }
                            if vtl_cnt >= sp.max_vtl { w[TAB_VTL as usize] = 0; }

                            let w_sum: i32 = w.iter().sum::<i32>().max(1);
                            let mut target = (roll * w_sum) / 100;
                            let mut want_tab = TAB_INF;
                            for (ti, &wt) in w.iter().enumerate() {
                                if target < wt {
                                    want_tab = ti as u8;
                                    break;
                                }
                                target -= wt;
                            }

                            let salt = (tick / 20 + roll + buy_pass * 13) as usize;
                            let save_win = if (want_tab == TAB_ARM || want_tab == TAB_VTL || want_tab == TAB_ART)
                                && avail_req < eff_wave_thresh
                                && avail_req < sp.live_save_target
                                && !home_under_threat
                                && buy_pass == 0
                            {
                                65
                            } else {
                                0
                            };
                            let score_core = |d: &UnitDef, trn: Option<&UnitDef>| -> i32 {
                                if d.is_supply || d.is_command {
                                    return 0;
                                }
                                if d.tab == TAB_ART && arty_cnt >= sp.max_arty { return 0; }
                                if d.tab == TAB_AA && aa_cnt >= sp.max_aa { return 0; }
                                if d.tab == TAB_REC && recon_cnt >= sp.max_recon { return 0; }
                                if d.tab == TAB_VTL && vtl_cnt >= sp.max_vtl { return 0; }
                                let mut sc = if d.tab == want_tab { 130 } else { 25 };
                                if idx.spotted_aa.len() >= 2 && is_attack_vtol(d) {
                                    return 0; // Never feed attack VTOLs into a spotted multi-AA flak wall!
                                }
                                if enemy_armor_spotted >= 2 && (d.pen.max(d.alt_pen) >= 12) {
                                    sc += 32;
                                }
                                if enemy_garrisons > 0 && (d.traits & (TRAIT_THERMOBARIC | TRAIT_NEURO_TOXIN)) != 0 {
                                    sc += 38;
                                }
                                if strat_id == AI_STRAT_BLITZ && d.tab == TAB_ARM {
                                    sc += d.front_armor as i32 * 2;
                                }
                                if d.tab == TAB_INF {
                                    if empty_apc_cnt >= 2 {
                                        if trn.is_none() {
                                            sc += 36; // Buy cheap foot troops to fill existing empty APC shuttles!
                                        } else if trn.is_some_and(is_apc_carrier) {
                                            sc -= 26;
                                        }
                                    } else if trn.is_some() {
                                        sc += 14;
                                    }
                                }
                                sc + (((d.id as usize).wrapping_mul(17).wrapping_add(salt)) % 23) as i32
                            };
                            if save_win > 0
                                && pick_deck_card(s, team, avail_req, |d, _| if d.tab == want_tab && d.cost >= 115 { 100 } else { 0 }).is_none()
                                && pick_deck_card(s, team, avail_req + save_win, |d, _| if d.tab == want_tab && d.cost >= 115 { 100 } else { 0 }).is_some()
                            {
                                decision = BuyDecision::Save;
                            } else {
                                decision = pick_card_or_save(s, team, avail_req, 0, score_core);
                            }
                        }
                    }

                    let BuyDecision::Buy(slot, _cost, lead_ut) = decision else {
                        break;
                    };

                    let ut = s.deck_unit[t_idx][slot];
                    let def = &UNIT_DEFS[ut as usize];
                    let (rx, ry) = if def.is_supply || is_indirect_arty(def) {
                        ((stage_x - push_dir * 96).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX), stage_y)
                    } else if def.is_command {
                        let sec_idx = if sector_needs_cv(s, home_sec, team) { home_sec }
                            else if sector_needs_cv(s, 2, team) { 2 }
                            else if sector_needs_cv(s, near_f, team) { near_f }
                            else if sector_needs_cv(s, far_f, team) { far_f }
                            else { enemy_home };
                        let (tx_t, ty_t) = pick_frontline_spread_target(s, sec_idx, (s.tick as usize).wrapping_add(lead_ut as usize), lead_ut, team, push_dir);
                        (tx_t * TILE_PX + 8, ty_t * TILE_PX + 8)
                    } else if home_under_threat {
                        let (tx_t, ty_t) = pick_frontline_spread_target(s, home_sec, (s.tick as usize).wrapping_add(lead_ut as usize), lead_ut, team, push_dir);
                        (tx_t * TILE_PX + 8, ty_t * TILE_PX + 8)
                    } else if !is_urgent && !def.is_air && def.tab != TAB_REC && profile.allow_squad_form {
                        let salt_y = ((s.tick as i32 / 15) + (buy_pass as i32) * 2 + (slot as i32)) % 5 - 2;
                        let jitter_y = (salt_y * 64).clamp(-128, 128);
                        let jitter_x = if def.tab == TAB_ARM { push_dir * 42 } else { -push_dir * 32 };
                        (
                            (stage_x + jitter_x).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX),
                            (stage_y + jitter_y).clamp(6 * TILE_PX, WORLD_H_PX - 6 * TILE_PX),
                        )
                    } else {
                        let sec_idx = if mid_all_owned && s.sec_owner[enemy_home] != team_i {
                            enemy_home
                        } else if is_recon_inf(def) || def.special == SpecialKind::Jetpack || (strat_id == AI_STRAT_FLANK_RAID && def.speed_fp >= 440) {
                            let flank_sec = if bb.flank_lane == 0 { 1 } else { 3 };
                            if s.sec_owner[flank_sec] != team_i { flank_sec }
                            else if s.sec_owner[near_f] != team_i { near_f }
                            else if s.sec_owner[2] != team_i { 2 }
                            else if s.sec_owner[far_f] != team_i { far_f }
                            else { enemy_home }
                        } else if s.sec_owner[2] != team_i {
                            2
                        } else {
                            1 + s.rand_int(3) as usize
                        };
                        let (tx_t, ty_t) = pick_frontline_spread_target(s, sec_idx, (s.tick as usize).wrapping_add(lead_ut as usize), lead_ut, team, push_dir);
                        (tx_t * TILE_PX + 8, ty_t * TILE_PX + 8)
                    };
                    let cmd = Command::spawn_card(team, slot as u8, rx << FP_SHIFT, ry << FP_SHIFT);
                    if budget.try_issue(sim, s, &cmd, budget.focus_x, budget.focus_y, false) {
                        if def.is_command { cmd_cnt += 1; }
                        if def.is_supply { sup_cnt += 1; active_sup_with_cargo += 1; }
                        if def.tab == TAB_REC { recon_cnt += 1; if def.is_air { uav_cnt += 1; } }
                        if def.tab == TAB_AA || def.target_domain == TARGET_AIR { aa_cnt += 1; }
                        if is_air_interceptor(def) { intc_cnt += 1; }
                        if is_sead_unit(def) { sead_cnt += 1; }
                        if is_indirect_arty(def) { arty_cnt += 1; }
                        if def.tab == TAB_INF && def.can_garrison { inf_cnt += 1; }
                        if def.tab == TAB_VTL { vtl_cnt += 1; }
                        if def.dmg_family == DMG_HEAT_AT || def.pen >= 12 { anti_armor_cnt += 1; }
                        if is_overseer_role(def) { overseer_cnt += 1; }
                    } else {
                        break;
                    }
                }
            }
        } else {
            // Legacy deckless fallback
            let pick_opt: Option<u8> = if cmd_cnt < 2 {
                Some(UTYPE_COMMAND)
            } else if (active_sup_with_cargo == 0 && needy_cnt >= 1) || (sup_cnt < 2 && needy_cnt >= 4) {
                Some(UTYPE_SUPPLY)
            } else if uav_cnt < 1 {
                Some(UTYPE_DRONE)
            } else if aa_cnt < 1 && (enemy_air_spotted > 0 || enemy_armor_spotted >= 2) {
                Some(UTYPE_JAMMER)
            } else if inf_cnt < 3 {
                Some(UTYPE_BREACHER)
            } else if s.req[t_idx] >= 95 {
                let pool: [u8; 11] = if enemy_armor_spotted >= 2 {
                    [UTYPE_WALKER, UTYPE_WALKER, UTYPE_PHASE, UTYPE_IFV, UTYPE_APC, UTYPE_BREACHER, UTYPE_SNIPER, UTYPE_JETPACK, UTYPE_JAMMER, UTYPE_DRONE, UTYPE_COMMAND]
                } else {
                    [UTYPE_BREACHER, UTYPE_BREACHER, UTYPE_APC, UTYPE_IFV, UTYPE_WALKER, UTYPE_SNIPER, UTYPE_JETPACK, UTYPE_PHASE, UTYPE_JAMMER, UTYPE_DRONE, UTYPE_COMMAND]
                };
                Some(pool[s.rand_int(pool.len() as i32) as usize])
            } else {
                None
            };
            if let Some(pick) = pick_opt {
                let def = &UNIT_DEFS[pick as usize];
                let fac = &FACTIONS[fac_id as usize];
                let cost = if def.move_class == MOVE_INFANTRY { (def.cost * fac.inf_cost_pct) / 100 } else { def.cost };
                if s.req[t_idx] >= cost {
                    let sec_idx = if home_under_threat { home_sec } else if s.sec_owner[2] != team_i { 2 } else { 1 + s.rand_int(3) as usize };
                    let (tx_t, ty_t) = pick_frontline_spread_target(s, sec_idx, (s.tick as usize).wrapping_add(pick as usize), pick, team, push_dir);
                    let cmd = Command::spawn(team, pick, (tx_t * TILE_PX + 8) << FP_SHIFT, (ty_t * TILE_PX + 8) << FP_SHIFT);
                    budget.try_issue(sim, s, &cmd, budget.focus_x, budget.focus_y, false);
                }
            }
        }
    }

    // ------------------------------------------------------------------------
    // 3. Per-Role Tactical Unit Micro & Doctrine
    // ------------------------------------------------------------------------
    let start_u = if human_fair {
        (cycle * 37) % MAX_UNITS
    } else {
        0
    };
    let mut handled = [false; MAX_UNITS];
    let mut claimed_shuttle_inf = [false; MAX_UNITS];

    if human_fair && !budget.exhausted() {
        // Pass 3P1: Urgent survival (crumbling buildings, Radar AA vs SEAD, CVs, loaded carriers, low-HP armor)
        for step in 0..MAX_UNITS {
            if budget.exhausted() { break; }
            let i = (start_u + step) % MAX_UNITS;
            if s.u_active[i] == 0 || s.u_team[i] != team { continue; }
            let st = s.u_state[i];
            if st == STATE_JUMPING || st == STATE_ROUTED || st == STATE_EMBARKED { continue; }
            if is_mission_red && (13..=17).contains(&i) && tick < 200 { continue; }

            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let ux = s.u_x[i] >> FP_SHIFT;
            let uy = s.u_y[i] >> FP_SHIFT;

            if st == STATE_GARRISONED {
                let gb = s.u_garrison_bldg[i];
                if gb >= 0 && (gb as usize) < MAX_BUILDINGS && s.b_active[gb as usize] != 0 {
                    let b = gb as usize;
                    let hp_pct = (s.b_hp[b] as i32 * 100) / s.b_max_hp[b].max(1) as i32;
                    let ev = eval_local_engagement(s, team, i, &idx);
                    // Law T6: Evacuate crumbling building OR when enemy Thermobaric/Neuro-Toxin flusher closes in!
                    if hp_pct <= 28 || (profile.allow_reverse_retreat && ev.foe_flusher_near) {
                        let cmd = Command::evacuate(team, vec![i as u16]);
                        if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                            handled[i] = true;
                        }
                        continue;
                    }
                    // Law T3: Garrisoned combat squad holding cover advantage (odds >= 72%) stays put & ambushes!
                    if !def.is_command && ev.foe_cnt > 0 && ev.odds_pct >= 72 {
                        handled[i] = true;
                        continue;
                    }
                    if def.is_command {
                        let cur_z = s.zone_at_world(ux, uy);
                        let in_needed_sec = cur_z >= 0 && sector_needs_cv(s, cur_z as usize, team);
                        // Keep slow foot Command Squads safely garrisoned inside Home Sector when we have >= 2 CVs
                        // rather than marching 1,600 ticks across the map on foot!
                        let slow_home_anchor = cur_z == home_sec as i8 && def.speed_fp <= 280 && cmd_cnt >= 2;
                        let next_cv_target = pick_command_sector(
                            s, team, i, home_sec, enemy_home, mid_all_owned, friendly_near_enemy_home,
                        );
                        if !in_needed_sec
                            && !slow_home_anchor
                            && next_cv_target.is_some()
                            && nearest_from_list(s, &idx.spotted_enemies, ux, uy, 280).is_none()
                        {
                            let cmd = Command::evacuate(team, vec![i as u16]);
                            if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                                handled[i] = true;
                            }
                        }
                    }
                }
                continue;
            }

            // Urgent Law 3 Radar AA SEAD counterplay (unlocked on MEDIUM+!)
            if profile.allow_radar_micro && is_radar_aa(def) && !idx.spotted_enemy_sead.is_empty() {
                let sead_near = nearest_from_list(s, &idx.spotted_enemy_sead, ux, uy, 590).is_some();
                if sead_near && s.u_radar_off[i] == 0 {
                    let cmd = Command::toggle_radar(team, vec![i as u16]);
                    if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                        handled[i] = true;
                        continue;
                    }
                }
            }

            // Stealth Mode ([H]) Ambush & Concealment Discipline (100% via player Commands!):
            // - Stealthed scouts/ambushers hold silence while hidden in cover unless they have a
            //   prime ambush shot on their intended prey (Air for MANPADS, Armor/CV for ATGM/Close-AT/Phase,
            //   Infantry for HMG/AGL/Flechette/Shock, or CV/Overseer/Arty/soft kill for Snipers!) OR are spotted!
            // - Phase-Blink (`NULL-SEC`, `MANTIS`) and Jetpack (`SERAPH`, `HARPY`) infiltrators spring their
            //   special directly out of stealth instead of freezing in permanent hold-fire!
            if !def.is_air && !def.is_command && !def.is_supply && !is_indirect_arty(def) {
                let is_manpads_ambush = def.target_domain == TARGET_AIR;
                let max_pen = def.pen.max(def.alt_pen);
                let is_at_ambush = def.dmg_family == DMG_HEAT_AT || max_pen >= 14;
                let is_mg_ambush = matches!(def.code, "HMG" | "AGS" | "FLSH");
                let is_sniper_amb = (def.traits & TRAIT_SNIPER) != 0;
                let is_shock_infil = def.deploy_tier == DEPLOY_INFILTRATE && !is_sniper_amb;
                let ev_stl = eval_local_engagement(s, team, i, &idx);
                if s.u_stealth_mode[i] != 0 {
                    // Spring Phase-Blink (`NULL-SEC`, `MANTIS`) or Jetpack (`SERAPH`, `HARPY`) directly out of stealth!
                    if def.special == SpecialKind::Phase
                        && ai_step_phase(sim, s, &idx, &mut budget, i, team)
                    {
                        handled[i] = true;
                        continue;
                    }
                    if def.special == SpecialKind::Jetpack
                        && ai_step_jetpack(sim, s, &idx, &mut budget, i, team, push_dir)
                    {
                        handled[i] = true;
                        continue;
                    }
                    let spotted_by_foe = (s.u_spotted[i] & (1 << enemy_team)) != 0;
                    let prime_ambush = if def.range_px > 0 {
                        let r_sq = (def.range_px as i64) * (def.range_px as i64);
                        let mut best_amb: Option<(usize, i32)> = None;
                        for &eu in &idx.spotted_enemies {
                            let edef = &UNIT_DEFS[s.u_type[eu] as usize];
                            if is_manpads_ambush && !edef.is_air { continue; }
                            if def.target_domain == TARGET_GROUND && edef.is_air { continue; }
                            let d2 = dist_sq_px(ux, uy, s.u_x[eu] >> FP_SHIFT, s.u_y[eu] >> FP_SHIFT);
                            if d2 > r_sq { continue; }
                            let e_bldg = s.u_state[eu] == STATE_GARRISONED;
                            let etx = (s.u_x[eu] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1) as usize;
                            let ety = (s.u_y[eu] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1) as usize;
                            let e_woods = matches!(s.tile_type[ety * MAP_W + etx], TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER);
                            let mult = matchup_multiplier_pct(def, edef, e_bldg, e_woods);
                            let valid_prey = if is_manpads_ambush {
                                true
                            } else if is_at_ambush {
                                (edef.front_armor >= 4 || edef.is_command) && (ev_stl.in_cover || ev_stl.odds_pct >= 45)
                            } else if is_mg_ambush {
                                edef.front_armor == 0 && (ev_stl.in_cover || ev_stl.odds_pct >= 55)
                            } else if is_sniper_amb {
                                let hv = edef.is_command
                                    || (edef.traits & (TRAIT_OVERSEER | TRAIT_INDIRECT_ARTY)) != 0
                                    || edef.front_armor == 0;
                                hv && (ev_stl.in_cover || ev_stl.odds_pct >= 55)
                            } else if is_shock_infil {
                                (edef.front_armor <= 3 || edef.is_command || mult >= 100) && ev_stl.odds_pct >= 62
                            } else {
                                let hv = edef.is_command
                                    || (edef.traits & (TRAIT_OVERSEER | TRAIT_INDIRECT_ARTY)) != 0
                                    || mult >= 120;
                                hv && ev_stl.odds_pct >= 78
                            };
                            if valid_prey {
                                let sc = mult + if edef.is_command { 90 } else { 0 } + edef.cost / 2;
                                if best_amb.is_none_or(|(_, bs)| sc > bs) {
                                    best_amb = Some((eu, sc));
                                }
                            }
                        }
                        best_amb.map(|(eu, _)| eu)
                    } else {
                        None
                    };
                    if let Some(eu) = prime_ambush {
                        // Spring the ambush via explicit attack command (clears Stealth Mode cleanly)!
                        let atk = Command::attack_unit(team, vec![i as u16], eu as i16);
                        if budget.try_issue(sim, s, &atk, ux, uy, false) {
                            handled[i] = true;
                            continue;
                        }
                    } else if spotted_by_foe && (ev_stl.odds_pct >= 65 || is_at_ambush || is_mg_ambush || is_shock_infil) {
                        let unstl = Command::toggle_stealth(team, vec![i as u16], 2);
                        if budget.try_issue(sim, s, &unstl, ux, uy, false) {
                            handled[i] = true;
                            continue;
                        }
                    } else if ev_stl.in_cover && ev_stl.foe_cnt > 0 && !ev_stl.foe_flusher_near {
                        // Hold stealth position unseen in building/woods!
                        handled[i] = true;
                        continue;
                    } else if !is_recon_inf(def) && ev_stl.foe_cnt == 0 && s.u_state[i] == STATE_IDLE {
                        // Threat passed — exit Stealth Mode so squad rejoins battle!
                        let unstl = Command::toggle_stealth(team, vec![i as u16], 2);
                        budget.try_issue(sim, s, &unstl, ux, uy, false);
                    }
                } else if ev_stl.in_cover
                    && ev_stl.foe_cnt > 0
                    && ev_stl.odds_pct < 55
                    && !ev_stl.foe_flusher_near
                    && def.can_garrison
                    && !is_manpads_ambush
                    && !is_at_ambush
                    && !is_mg_ambush
                    && !is_shock_infil
                    && s.u_noise_timer[i] == 0
                {
                    // Trapped in building/woods vs unstoppable heavy armor -> go dark in Stealth Mode!
                    let stl = Command::toggle_stealth(team, vec![i as u16], 1);
                    if budget.try_issue(sim, s, &stl, ux, uy, false) {
                        handled[i] = true;
                        continue;
                    }
                }
            }

            // Universal Defensive Smoke (`ActionId::Smoke`) for ALL equipped ground units
            // (Bulwark, Carapace, Pacifier, Dragoon, Caiman, Lynx, Shade, Razorback, Boar-2, Lancer, Scorpion, Hydra)!
            if !def.is_air
                && !is_indirect_arty(def)
                && s.can_use_action(i, ActionId::Smoke)
                && ((s.u_hp[i] as i32 * 100) / s.u_max_hp[i].max(1) as i32 <= 55 || s.u_stress[i] > 380)
                && let Some((eid, _)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 340)
            {
                let mx = (ux + (s.u_x[eid] >> FP_SHIFT)) / 2;
                let my = (uy + (s.u_y[eid] >> FP_SHIFT)) / 2;
                let smk = Command::action(team, ActionId::Smoke, vec![i as u16], mx << FP_SHIFT, my << FP_SHIFT, -1, 0);
                budget.try_issue(sim, s, &smk, ux, uy, true);
            }

            // Troop Preservation & Field-Hospital Medevac Discipline (100% via player Commands!):
            // 1) If already beside a friendly Supply Truck with cargo while wounded/stressed/low-ammo,
            //    HOLD AT SUPPLY TO FINISH REPAIRING & REARMING (`hp < 72%` / `stress > 300` / `ammo < 45%`)!
            // 2) If critically wounded (`hp <= 40%` armor/IFV, `<= 36%` or `stress >= 760` infantry, or `ammo <= 12%`),
            //    pop Smoke + Reverse/Withdraw to nearest friendly Supply Truck or Forward Assembly cover!
            if !def.is_air && !def.is_command && !def.is_supply && !is_indirect_arty(def) {
                let hp_pct = (s.u_hp[i] as i32 * 100) / s.u_max_hp[i].max(1) as i32;
                let ammo_pct = if def.ammo > 0 { (s.u_ammo[i] as i32 * 100) / def.ammo as i32 } else { 100 };
                if let Some((_, sup_d)) = nearest_from_list(s, &idx.friendly_sup, ux, uy, 115) {
                    if sup_d <= 112 && (hp_pct < 72 || s.u_stress[i] > 300 || ammo_pct < 45) {
                        if s.u_state[i] != STATE_IDLE && nearest_from_list(s, &idx.spotted_enemies, ux, uy, 200).is_none() {
                            let stp = Command::stop(team, vec![i as u16]);
                            budget.try_issue(sim, s, &stp, ux, uy, false);
                        }
                        handled[i] = true;
                        continue;
                    }
                }
                let need_medevac = if is_heavy_armor(def) || is_combat_ifv(def) {
                    hp_pct <= 40 || ammo_pct <= 12
                } else if def.can_garrison && s.u_state[i] != STATE_GARRISONED {
                    hp_pct <= 36 || s.u_stress[i] >= 760 || ammo_pct <= 12
                } else {
                    false
                };
                if need_medevac && !home_under_threat && !is_mission_red {
                    if s.can_use_action(i, ActionId::Smoke)
                        && let Some((eid, _)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 360)
                    {
                        let mx = (ux + (s.u_x[eid] >> FP_SHIFT)) / 2;
                        let my = (uy + (s.u_y[eid] >> FP_SHIFT)) / 2;
                        let smk = Command::action(team, ActionId::Smoke, vec![i as u16], mx << FP_SHIFT, my << FP_SHIFT, -1, 0);
                        budget.try_issue(sim, s, &smk, ux, uy, true);
                    }
                    if !budget.exhausted() {
                        let rev_flag: u8 = if def.front_armor >= 4 { 2 } else { 0 };
                        let (rx, ry) = if let Some((sup_id, _)) = nearest_from_list(s, &idx.friendly_sup, ux, uy, 2200) {
                            (s.u_x[sup_id] >> FP_SHIFT, s.u_y[sup_id] >> FP_SHIFT)
                        } else {
                            (stage_x, stage_y)
                        };
                        if dist_sq_px(ux, uy, rx, ry) > 105 * 105 {
                            let mv = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, rev_flag);
                            if budget.try_issue(sim, s, &mv, ux, uy, true) {
                                handled[i] = true;
                                continue;
                            }
                        }
                    }
                }
            }

            if def.is_command {
                let prev = budget.issued;
                ai_step_command(sim, s, &idx, &mut budget, i, team, push_dir, home_sec, enemy_home, mid_all_owned, friendly_near_enemy_home);
                if budget.issued > prev {
                    handled[i] = true;
                }
            } else if is_apc_carrier(def) && (s.u_passenger_cnt[i] > 0 || s.u_passenger[i] >= 0) {
                let prev = budget.issued;
                ai_step_apc(sim, s, &idx, &mut budget, i, team, push_dir, home_sec, enemy_home, home_under_threat, front_cx, front_cy, front_cnt, &mut claimed_shuttle_inf);
                if budget.issued > prev {
                    handled[i] = true;
                }
            } else if profile.allow_reverse_retreat
                && !def.is_air
                && !def.is_supply
                && !is_indirect_arty(def)
                && !home_under_threat
                && !is_mission_red
            {
                // Laws T2, T3, T4, T7: Commander Tactical Engagement Discipline (via player Commands!)
                // - Outnumbered in the open (`odds < 70` & `!in_cover`): seek building/woods OR Smoke + Reverse-Move!
                // - Outnumbered in cover (`in_cover` & `odds >= 70`): HOLD COVER & ambush!
                // - Outnumbered vs weaker counter (`odds >= 100`): KEEP FIGHTING / PRESS!
                let ev = eval_local_engagement(s, team, i, &idx);
                if ev.foe_cnt > 0 {
                    if ev.in_cover && ev.odds_pct >= 70 && !ev.foe_flusher_near {
                        // Law T3: Hold advantageous woods/cover ambush — don't step into open fire!
                        handled[i] = true;
                    } else if !ev.in_cover && ev.odds_pct < 68 {
                        if def.can_garrison {
                            let cur_z = s.zone_at_world(ux, uy);
                            // Seek nearest building or ground cover via player Garrison/Move command!
                            if let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, ux, uy, 240, false) {
                                let cmd = Command::garrison(team, vec![i as u16], b);
                                if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                                    handled[i] = true;
                                }
                            } else if let Some((cx_cov, cy_cov)) = find_nearest_ground_cover(
                                s, team, i, ux, uy, 10, Some((ev.avg_foe_x, ev.avg_foe_y)), push_dir, cur_z,
                            ).or_else(|| find_nearest_cover_tile(s, ux, uy, ev.avg_foe_x, ev.avg_foe_y, push_dir)) {
                                let cmd = Command::move_units(team, vec![i as u16], cx_cov << FP_SHIFT, cy_cov << FP_SHIFT, 0);
                                if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                                    handled[i] = true;
                                }
                            }
                        } else if is_heavy_armor(def) || is_combat_ifv(def) {
                            // Law T7: Pop Smoke if equipped + Reverse-Move (`FLAG_REVERSE`) keeping front armor facing enemy!
                            if s.can_use_action(i, ActionId::Smoke) {
                                let smk = Command::action(team, ActionId::Smoke, vec![i as u16], ((ux + ev.avg_foe_x) / 2) << FP_SHIFT, ((uy + ev.avg_foe_y) / 2) << FP_SHIFT, -1, 0);
                                budget.try_issue(sim, s, &smk, ux, uy, false);
                            }
                            if !budget.exhausted() {
                                let rx = (ux - push_dir * 135).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX);
                                let ry = ((uy * 2 + stage_y) / 3).clamp(6 * TILE_PX, WORLD_H_PX - 6 * TILE_PX);
                                let rev = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 2);
                                if budget.try_issue(sim, s, &rev, ux, uy, false) {
                                    handled[i] = true;
                                }
                            }
                        }
                    } else if !ev.in_cover && def.move_class == MOVE_INFANTRY && s.u_state[i] == STATE_IDLE {
                        // Even in a fair firefight, stationary infantry duck into nearby battlements/barrels/walls/deadwood!
                        let cur_z = s.zone_at_world(ux, uy);
                        if let Some((cx_cov, cy_cov)) = find_nearest_ground_cover(
                            s, team, i, ux, uy, 6, Some((ev.avg_foe_x, ev.avg_foe_y)), push_dir, cur_z,
                        ) {
                            let cmd = Command::move_units(team, vec![i as u16], cx_cov << FP_SHIFT, cy_cov << FP_SHIFT, 1);
                            if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                                handled[i] = true;
                            }
                        }
                    } else if is_heavy_armor(def) && (s.u_hp[i] as i32 * 100) / s.u_max_hp[i].max(1) as i32 <= 45 {
                        let prev = budget.issued;
                        ai_step_armor(sim, s, &idx, &mut budget, i, team, push_dir);
                        if budget.issued > prev {
                            handled[i] = true;
                        }
                    }
                }
            }
        }
    }

    // Pass 3P1.5: Dedicated Indirect Artillery Fire-Support Priority (1 order/cycle so SPH/Mortars/MLRS never starve for APM!)
    if !budget.exhausted() && arty_cnt > 0 {
        let mut arty_ordered = false;
        for step in 0..MAX_UNITS {
            if budget.exhausted() || arty_ordered { break; }
            let i = (start_u + step) % MAX_UNITS;
            if handled[i] || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
            if matches!(s.u_state[i], STATE_EMBARKED | STATE_ROUTED) { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            if !is_indirect_arty(def) { continue; }
            let prev = budget.issued;
            ai_step_indirect_arty(sim, s, &idx, &mut budget, i, team, push_dir, front_lead_x, front_cy);
            if budget.issued > prev {
                handled[i] = true;
                arty_ordered = true;
            }
        }
    }

    // ------------------------------------------------------------------------
    // 3S. Art-of-War Operational Squad Managers (Shared Tactical Blackboard!)
    //     Controls cohesive multi-unit formations with 1 group command each:
    //       S1: Recon Screen (`ScoutMap` lateral fanning)
    //       S2: Choke-Point Anchor Squad (Bridges / Fords / Sector Gates)
    //       S3: Harassment & Logistics Disruption Raiders (Supply / Arty / CV)
    //       S4: Flank & Out-Maneuver Strike Group (`VulnerabilityMap` outer arc)
    //       S5: Main Combined-Arms Assault Fist (`CMD_MOVE_FORM` Wedge/Line/Spread)
    // ------------------------------------------------------------------------
    let face_enemy: i16 = if team == 0 { 0 } else { 128 };

    // Pass S1: Recon Screen — fan idle Recon Scouts across dark `ScoutMap` corridors!
    if !budget.exhausted() {
        let mut scout_dispatched = 0usize;
        let max_scouts = if human_fair { 1 } else { 3 };
        for step in 0..MAX_UNITS {
            if budget.exhausted() || scout_dispatched >= max_scouts { break; }
            let i = (start_u + step) % MAX_UNITS;
            if handled[i] || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
            if s.u_state[i] != STATE_IDLE { continue; }
            if is_mission_red && (13..=17).contains(&i) && tick < 200 { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            if def.tab != TAB_REC { continue; }
            let ux = s.u_x[i] >> FP_SHIFT;
            let uy = s.u_y[i] >> FP_SHIFT;
            // Don't pull a recon sniper out of a good overlook if enemies are already spotted nearby
            // OR if a tall overwatch spire right beside them is available for `ai_step_sniper`!
            if nearest_from_list(s, &idx.spotted_enemies, ux, uy, 340).is_some() { continue; }
            if def.can_garrison && find_best_tactical_building(s, &idx.open_bldgs, ux, uy, 340, true).is_some() {
                continue;
            }

            let lane = (i + cycle) % 3;
            let (sx, sy) = bb.scout_targets[lane];
            if dist_sq_px(ux, uy, sx, sy) <= 180 * 180 { continue; }
            // Keep frail UAVs out of spotted heavy AA umbrellas
            if def.is_air && inf.enemy_aa_at_px(sx, sy) >= 80 { continue; }

            let issued = if def.can_garrison
                && let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, sx, sy, 240, true)
            {
                let cmd = Command::garrison(team, vec![i as u16], b);
                budget.try_issue(sim, s, &cmd, ux, uy, false)
            } else {
                let cmd = Command::move_units(team, vec![i as u16], sx << FP_SHIFT, sy << FP_SHIFT, 0);
                budget.try_issue(sim, s, &cmd, ux, uy, false)
            };
            if issued {
                handled[i] = true;
                scout_dispatched += 1;
            }
        }
    }

    // Pass S2: Choke-Point Anchor Squad — claim strategic bridges/fords/gates in interlocking cover!
    // Skip anchoring mid-map chokes when all mid sectors are owned (push enemy home!) or force is tiny.
    if profile.allow_choke_anchors
        && !budget.exhausted()
        && !home_under_threat
        && !(mid_all_owned && s.sec_owner[enemy_home] != team_i)
        && front_cnt >= 4
        && let Some(ci) = bb.primary_choke
        && bb.chokes[ci].friendly_defenders < sp.choke_min_defenders
    {
        let choke = bb.chokes[ci];
        let mut choke_squad: Vec<u16> = Vec::with_capacity(4);
        let mut anchor_pos = (choke.x_px, choke.y_px);
        let mut first_nav_mc = MOVE_INFANTRY;
        let mut has_gar_inf = false;
        for step in 0..MAX_UNITS {
            if choke_squad.len() >= 3 { break; }
            let i = (start_u + step) % MAX_UNITS;
            if handled[i] || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
            if s.u_state[i] != STATE_IDLE { continue; }
            if is_mission_red && (13..=17).contains(&i) && tick < 200 { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            if !is_choke_anchor_role(def) { continue; }
            let ux = s.u_x[i] >> FP_SHIFT;
            let uy = s.u_y[i] >> FP_SHIFT;
            if dist_sq_px(ux, uy, choke.x_px, choke.y_px) > 1350 * 1350 { continue; }
            if choke_squad.is_empty() {
                anchor_pos = (ux, uy);
                first_nav_mc = unit_nav_move_class(s.u_type[i]);
            }
            if def.can_garrison { has_gar_inf = true; }
            choke_squad.push(i as u16);
        }
        if !choke_squad.is_empty() {
            // Prefer garrisoning an overlooking building right beside the choke for foot anchors!
            let issued = if choke_squad.len() == 1
                && has_gar_inf
                && let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, choke.x_px, choke.y_px, 240, true)
            {
                let cmd = Command::garrison(team, choke_squad.clone(), b);
                budget.try_issue(sim, s, &cmd, anchor_pos.0, anchor_pos.1, false)
            } else {
                let (cx_px, cy_px) = find_choke_cover_anchor(s, choke.x_px, choke.y_px, push_dir, first_nav_mc);
                let flags = 1u8 | ((FORM_LINE & 7) << 2);
                let cmd = Command::move_formation(
                    team,
                    choke_squad.clone(),
                    cx_px << FP_SHIFT,
                    cy_px << FP_SHIFT,
                    face_enemy,
                    flags,
                );
                budget.try_issue(sim, s, &cmd, anchor_pos.0, anchor_pos.1, false)
            };
            if issued {
                for &uid in &choke_squad {
                    handled[uid as usize] = true;
                }
            }
        }
    }

    // Pass S3: Harassment & Logistics Disruption Raider Squad (Supply / CB-Arty / Overseer / Isolated CV!)
    if profile.allow_raiding
        && !budget.exhausted()
        && !home_under_threat
        && let Some((tgt_id, tx_px, ty_px, _prio)) = bb.raid_target
    {
        let mut raiders: Vec<u16> = Vec::with_capacity(3);
        let mut r_anchor = (tx_px, ty_px);
        let target_aa = inf.enemy_aa_at_px(tx_px, ty_px);
        for step in 0..MAX_UNITS {
            if raiders.len() >= 3 { break; }
            let i = (start_u + step) % MAX_UNITS;
            if handled[i] || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
            if !matches!(s.u_state[i], STATE_IDLE | STATE_MOVE) { continue; }
            if is_mission_red && (13..=17).contains(&i) && tick < 200 { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            if !is_raider_role(def) { continue; }
            // Hit-and-run preservation: injured raiders pull back instead of suiciding!
            if s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 55 { continue; }
            if def.is_air && target_aa >= 90 { continue; }
            let ux = s.u_x[i] >> FP_SHIFT;
            let uy = s.u_y[i] >> FP_SHIFT;
            if dist_sq_px(ux, uy, tx_px, ty_px) > 1500 * 1500 { continue; }
            if raiders.is_empty() { r_anchor = (ux, uy); }
            raiders.push(i as u16);
        }
        if !raiders.is_empty() {
            let close_enough = dist_sq_px(r_anchor.0, r_anchor.1, tx_px, ty_px) <= 420 * 420;
            let cmd = if close_enough {
                Command::attack_unit(team, raiders.clone(), tgt_id as i16)
            } else {
                // Approach via outer low-threat offset rather than straight through enemy midline!
                let flank_y_off = if bb.flank_lane == 0 { -96 } else { 96 };
                let wx = tx_px.clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX);
                let wy = (ty_px + flank_y_off).clamp(6 * TILE_PX, WORLD_H_PX - 6 * TILE_PX);
                Command::move_units(team, raiders.clone(), wx << FP_SHIFT, wy << FP_SHIFT, 1)
            };
            if budget.try_issue(sim, s, &cmd, r_anchor.0, r_anchor.1, false) {
                for &uid in &raiders {
                    handled[uid as usize] = true;
                }
            }
        }
    }

    // Pass S4: Flank & Out-Maneuver Strike Squad — sweep wide around weakest `VulnerabilityMap` flank!
    // Skip outer mid-flank maneuvers once all mid sectors are owned so all combat forces push enemy home!
    if profile.allow_flanking
        && !budget.exhausted()
        && !home_under_threat
        && !(mid_all_owned && s.sec_owner[enemy_home] != team_i)
    {
        let mut flank_squad: Vec<u16> = Vec::with_capacity(4);
        let mut f_anchor = (front_cx, front_cy);
        let mut first_nav_mc = MOVE_WHEEL;
        for step in 0..MAX_UNITS {
            if flank_squad.len() >= 4 { break; }
            let i = (start_u + step) % MAX_UNITS;
            if handled[i] || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
            if s.u_state[i] != STATE_IDLE { continue; }
            if is_mission_red && (13..=17).contains(&i) && tick < 200 { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            if !is_flanker_role(def) { continue; }
            let ux = s.u_x[i] >> FP_SHIFT;
            let uy = s.u_y[i] >> FP_SHIFT;
            if flank_squad.is_empty() {
                if human_fair && !budget.in_focus(ux, uy) && budget.off_focus_remaining <= 0 {
                    continue;
                }
                f_anchor = (ux, uy);
                first_nav_mc = unit_nav_move_class(s.u_type[i]);
                flank_squad.push(i as u16);
            } else if dist_sq_px(f_anchor.0, f_anchor.1, ux, uy) <= 440 * 440 {
                flank_squad.push(i as u16);
            }
        }
        if flank_squad.len() >= sp.flank_min_squad {
            let (fx, fy) = compute_flank_maneuver_point(
                s, &inf, team, bb.flank_lane, f_anchor.0, push_dir, first_nav_mc,
            );
            let shape = if bb.enemy_arty_active { FORM_SPREAD } else { FORM_WEDGE };
            let flags = 1u8 | ((shape & 7) << 2);
            let cmd = Command::move_formation(
                team,
                flank_squad.clone(),
                fx << FP_SHIFT,
                fy << FP_SHIFT,
                face_enemy,
                flags,
            );
            if budget.try_issue(sim, s, &cmd, f_anchor.0, f_anchor.1, false) {
                for &uid in &flank_squad {
                    handled[uid as usize] = true;
                }
            }
        }
    }

    // Pass S5: Main Combined-Arms Assault Fist — cohesive `CMD_MOVE_FORM` squad movement!
    if profile.allow_squad_form && !budget.exhausted() {
        let max_batches = if human_fair { 2 } else { 4 };
        for _batch_try in 0..max_batches {
            if budget.exhausted() { break; }
            let mut anchor_opt: Option<usize> = None;
            let mut fallback_opt: Option<usize> = None;
            for step in 0..MAX_UNITS {
                let i = (start_u + step) % MAX_UNITS;
                if handled[i] || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                if s.u_state[i] != STATE_IDLE { continue; }
                if is_mission_red && (13..=17).contains(&i) && tick < 200 { continue; }
                let def = &UNIT_DEFS[s.u_type[i] as usize];
                if def.is_command
                    || def.is_supply
                    || is_apc_carrier(def)
                    || def.is_air
                    || is_indirect_arty(def)
                    || is_dedicated_aa(def)
                    || is_standoff_at(def)
                    || (def.traits & TRAIT_GSR) != 0
                    || is_overseer_role(def)
                    || is_recon_inf(def)
                {
                    continue;
                }
                let ux = s.u_x[i] >> FP_SHIFT;
                let uy = s.u_y[i] >> FP_SHIFT;
                if !human_fair || budget.in_focus(ux, uy) {
                    anchor_opt = Some(i);
                    break;
                } else if fallback_opt.is_none() && home_under_threat && budget.off_focus_remaining > 0 {
                    fallback_opt = Some(i);
                }
            }
            let Some(anchor) = anchor_opt.or(fallback_opt) else { break };
            let ax = s.u_x[anchor] >> FP_SHIFT;
            let ay = s.u_y[anchor] >> FP_SHIFT;
            let mut group_ids: Vec<u16> = Vec::with_capacity(profile.max_squad_size);
            group_ids.push(anchor as u16);
            let mut has_armor = UNIT_DEFS[s.u_type[anchor] as usize].tab == TAB_ARM;
            let mut smoker_u: Option<usize> = if UNIT_DEFS[s.u_type[anchor] as usize].special == SpecialKind::Smoke {
                Some(anchor)
            } else {
                None
            };

            for step in 0..MAX_UNITS {
                if group_ids.len() >= profile.max_squad_size { break; }
                let j = (start_u + step) % MAX_UNITS;
                if j == anchor || handled[j] || s.u_active[j] == 0 || s.u_team[j] != team { continue; }
                if s.u_state[j] != STATE_IDLE { continue; }
                if is_mission_red && (13..=17).contains(&j) && tick < 200 { continue; }
                let def = &UNIT_DEFS[s.u_type[j] as usize];
                if def.is_command
                    || def.is_supply
                    || is_apc_carrier(def)
                    || def.is_air
                    || is_indirect_arty(def)
                    || is_dedicated_aa(def)
                    || is_standoff_at(def)
                    || (def.traits & TRAIT_GSR) != 0
                    || is_overseer_role(def)
                    || is_recon_inf(def)
                {
                    continue;
                }
                let jx = s.u_x[j] >> FP_SHIFT;
                let jy = s.u_y[j] >> FP_SHIFT;
                if dist_sq_px(ax, ay, jx, jy) <= 480 * 480 {
                    if def.tab == TAB_ARM { has_armor = true; }
                    if smoker_u.is_none() && def.special == SpecialKind::Smoke { smoker_u = Some(j); }
                    group_ids.push(j as u16);
                }
            }

            let min_fist = if home_under_threat || mid_all_owned {
                2
            } else if is_defensive_axis && tick < 420 {
                sp.min_assault_size + 1
            } else {
                sp.min_assault_size
            };
            if group_ids.len() >= min_fist {
                // Choose primary objective aligned to Maneuver/Defense Axis Schwerpunkt!
                let sec_idx = if home_under_threat {
                    home_sec
                } else if mid_all_owned && s.sec_owner[enemy_home] != team_i {
                    enemy_home
                } else if matches!(axis_id, AI_AXIS_LEFT | AI_AXIS_RIGHT | AI_AXIS_CENTER | AI_AXIS_PINCER | AI_AXIS_DEF_DEPTH | AI_AXIS_FLANK_DENY) {
                    pick_idle_combat_sector(
                        s, anchor, s.u_type[anchor], team_i, home_sec, enemy_home, owned_cnt, mid_all_owned, home_under_threat,
                    )
                } else {
                    let pin_sec = [1usize, 2, 3][bb.pinning_lane.min(2)];
                    if s.sec_owner[pin_sec] != team_i && bb.lane_ally_power[bb.pinning_lane] < bb.lane_enemy_threat[bb.pinning_lane] + 180 {
                        pin_sec
                    } else {
                        pick_idle_combat_sector(
                            s, anchor, s.u_type[anchor], team_i, home_sec, enemy_home, owned_cnt, mid_all_owned, home_under_threat,
                        )
                    }
                };
                let (tx_t, ty_t) = pick_frontline_spread_target(s, sec_idx, anchor, s.u_type[anchor], team, push_dir);
                let shape = if bb.enemy_arty_active {
                    FORM_SPREAD
                } else if has_armor || s.map_id == 2 {
                    FORM_WEDGE
                } else {
                    FORM_LINE
                };
                let flags = 1u8 | ((shape & 7) << 2);
                let cmd = Command::move_formation(
                    team,
                    group_ids.clone(),
                    (tx_t * TILE_PX + 8) << FP_SHIFT,
                    (ty_t * TILE_PX + 8) << FP_SHIFT,
                    face_enemy,
                    flags,
                );
                if budget.try_issue(sim, s, &cmd, ax, ay, home_under_threat) {
                    for &uid in &group_ids {
                        handled[uid as usize] = true;
                    }
                    // Smoke-screened assault breach on HARD/BRUTAL when facing heavy armor or garrisons!
                    if profile.allow_smoke_breach
                        && !budget.exhausted()
                        && let Some(su) = smoker_u
                        && s.can_use_action(su, ActionId::Smoke)
                        && let Some((eid, _)) = nearest_from_list(s, &idx.spotted_heavy_armor, ax, ay, 360)
                    {
                        let sx = s.u_x[su] >> FP_SHIFT;
                        let sy = s.u_y[su] >> FP_SHIFT;
                        let ex = s.u_x[eid] >> FP_SHIFT;
                        let ey = s.u_y[eid] >> FP_SHIFT;
                        let mx = (sx + ex) / 2;
                        let my = (sy + ey) / 2;
                        let smk = Command::action(team, ActionId::Smoke, vec![su as u16], mx << FP_SHIFT, my << FP_SHIFT, -1, 0);
                        budget.try_issue(sim, s, &smk, sx, sy, false);
                    }
                } else {
                    break;
                }
            } else {
                break;
            }
        }
    }

    // Pass S6: Flexible Mid-Flight Reserve & Troop Diversion!
    // Re-routes uncommitted moving squads (`STATE_MOVE | STATE_ATTACK_MOVE`, not firing, no enemy within 270px)
    // when an owned sector is suddenly contested/overrun OR when their current lane is secure/stalled while
    // an adaptive axis flank/sector urgently needs reinforcement!
    if profile.allow_squad_form && !budget.exhausted() && ((tick / 10) % 4 == team as i32 || home_under_threat) {
        let mut divert_sec: Option<(usize, bool)> = None; // (sector_idx, is_emergency)
        if home_under_threat {
            divert_sec = Some((home_sec, true));
        } else {
            // Priority 1: Emergency rescue of any owned/contested sector under heavy enemy pressure!
            let mut worst_deficit = 45i32;
            for sec_i in [1usize, 2, 3] {
                let lane = sector_to_entry_lane(sec_i);
                let contested = s.sec_contested[sec_i] != 0;
                let threat = bb.lane_enemy_threat[lane];
                let power = bb.lane_ally_power[lane];
                if (s.sec_owner[sec_i] == team_i || contested) && (contested || threat > power + 50) {
                    let deficit = (threat - power) + if contested { 90 } else { 0 };
                    if deficit > worst_deficit {
                        worst_deficit = deficit;
                        divert_sec = Some((sec_i, true));
                    }
                }
            }
            // Priority 2: Opportunity pivot to the adapted primary axis sector if unowned & weakly defended!
            if divert_sec.is_none() {
                let pri = axis_secs[0];
                let pri_lane = sector_to_entry_lane(pri);
                if s.sec_owner[pri] != team_i
                    && bb.lane_enemy_threat[pri_lane] < 140
                    && bb.lane_ally_power[pri_lane] < 150
                {
                    divert_sec = Some((pri, false));
                }
            }
        }

        if let Some((dsec, is_emerg)) = divert_sec {
            let dsec_x = sectors[dsec].x_tiles * TILE_PX + 8;
            let dsec_y = sectors[dsec].y_tiles * TILE_PX + 8;
            let mut div_squad: Vec<u16> = Vec::with_capacity(4);
            let mut div_anchor = (dsec_x, dsec_y);
            let mut has_arm = false;

            for step in 0..MAX_UNITS {
                if div_squad.len() >= 4 { break; }
                let i = (start_u + step) % MAX_UNITS;
                if handled[i] || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                if !matches!(s.u_state[i], STATE_MOVE | STATE_ATTACK_MOVE) { continue; }
                if s.u_noise_timer[i] > 0 || s.u_load_target[i] >= 0 || (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) != 0 {
                    continue;
                }
                if is_mission_red && (13..=17).contains(&i) && tick < 200 { continue; }
                let def = &UNIT_DEFS[s.u_type[i] as usize];
                if def.is_command
                    || def.is_supply
                    || def.is_air
                    || is_apc_carrier(def)
                    || is_indirect_arty(def)
                    || is_dedicated_aa(def)
                    || is_standoff_at(def)
                    || (def.traits & TRAIT_GSR) != 0
                    || is_overseer_role(def)
                    || is_recon_inf(def)
                {
                    continue;
                }
                let ux = s.u_x[i] >> FP_SHIFT;
                let uy = s.u_y[i] >> FP_SHIFT;
                // Never pull a unit already actively fighting or close to spotted enemies!
                if nearest_from_list(s, &idx.spotted_enemies, ux, uy, 270).is_some() { continue; }
                // Skip units already heading near `dsec` (prevents ping-ponging!)
                let tx_cur = s.u_target_x[i] >> FP_SHIFT;
                let ty_cur = s.u_target_y[i] >> FP_SHIFT;
                if dist_sq_px(tx_cur, ty_cur, dsec_x, dsec_y) <= 340 * 340 { continue; }
                // For non-emergency pivots, only divert squads marching toward a secure or heavily stalled lane!
                if !is_emerg {
                    let cur_z = s.zone_at_world(tx_cur, ty_cur);
                    let cur_lane = if cur_z == 1 || ty_cur < WORLD_H_PX / 3 { 0 } else if cur_z == 3 || ty_cur > (WORLD_H_PX * 2) / 3 { 2 } else { 1 };
                    let cur_sec_id = [1usize, 2, 3][cur_lane];
                    let lane_already_won = s.sec_owner[cur_sec_id] == team_i && s.sec_contested[cur_sec_id] == 0 && bb.lane_enemy_threat[cur_lane] < 60;
                    let lane_stalled = s.sec_owner[cur_sec_id] != team_i && bb.lane_enemy_threat[cur_lane] >= 200;
                    if !lane_already_won && !lane_stalled {
                        continue;
                    }
                }
                if div_squad.is_empty() {
                    if human_fair && !is_emerg && !budget.in_focus(ux, uy) && budget.off_focus_remaining <= 0 {
                        continue;
                    }
                    div_anchor = (ux, uy);
                    if def.tab == TAB_ARM { has_arm = true; }
                    div_squad.push(i as u16);
                } else if dist_sq_px(div_anchor.0, div_anchor.1, ux, uy) <= 440 * 440 {
                    if def.tab == TAB_ARM { has_arm = true; }
                    div_squad.push(i as u16);
                }
            }

            if div_squad.len() >= if is_emerg { 1 } else { 2 } {
                let lead = div_squad[0] as usize;
                let (tx_t, ty_t) = pick_frontline_spread_target(s, dsec, lead, s.u_type[lead], team, push_dir);
                let shape = if bb.enemy_arty_active { FORM_SPREAD } else if has_arm { FORM_WEDGE } else { FORM_LINE };
                let flags = 1u8 | ((shape & 7) << 2);
                let cmd = Command::move_formation(
                    team,
                    div_squad.clone(),
                    (tx_t * TILE_PX + 8) << FP_SHIFT,
                    (ty_t * TILE_PX + 8) << FP_SHIFT,
                    face_enemy,
                    flags,
                );
                if budget.try_issue(sim, s, &cmd, div_anchor.0, div_anchor.1, is_emerg) {
                    for &uid in &div_squad {
                        handled[uid as usize] = true;
                    }
                }
            }
        }
    }

    // Pass 3P3 (or full pass in AI-vs-AI): Per-unit tactical micro starting at `start_u`!
    for step in 0..MAX_UNITS {
        if budget.exhausted() { break; }
        let i = if human_fair { (start_u + step) % MAX_UNITS } else { step };
        if handled[i] || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
        let st = s.u_state[i];
        if st == STATE_JUMPING || st == STATE_ROUTED || st == STATE_EMBARKED { continue; }
        if is_mission_red && (13..=17).contains(&i) && tick < 200 { continue; }

        let ut = s.u_type[i];
        let def = &UNIT_DEFS[ut as usize];
        let ux = s.u_x[i] >> FP_SHIFT;
        let uy = s.u_y[i] >> FP_SHIFT;

        // 3A. Universal Garrison Survival & Redeployment
        if st == STATE_GARRISONED {
            let gb = s.u_garrison_bldg[i];
            if gb >= 0 && (gb as usize) < MAX_BUILDINGS && s.b_active[gb as usize] != 0 {
                let b = gb as usize;
                let hp_pct = (s.b_hp[b] as i32 * 100) / s.b_max_hp[b].max(1) as i32;
                if hp_pct <= 28 {
                    let cmd = Command::evacuate(team, vec![i as u16]);
                    budget.try_issue(sim, s, &cmd, ux, uy, true);
                    continue;
                }
                if def.is_command {
                    let cur_z = s.zone_at_world(ux, uy);
                    let in_needed_sec = cur_z >= 0 && sector_needs_cv(s, cur_z as usize, team);
                    let next_cv_target = pick_command_sector(
                        s, team, i, home_sec, enemy_home, mid_all_owned, friendly_near_enemy_home,
                    );
                    if !in_needed_sec
                        && next_cv_target.is_some()
                        && nearest_from_list(s, &idx.spotted_enemies, ux, uy, 280).is_none()
                    {
                        let cmd = Command::evacuate(team, vec![i as u16]);
                        budget.try_issue(sim, s, &cmd, ux, uy, true);
                    }
                } else if !is_recon_inf(def) {
                    let near_enemy = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 460);
                    let cur_z = s.zone_at_world(ux, uy);
                    let anchoring_zone = cur_z >= 0 && cur_z as usize != home_sec
                        && (s.sec_owner[cur_z as usize] == team_i || s.sec_contested[cur_z as usize] != 0);
                    let dist_to_mid = (ux - sectors[2].x_tiles * TILE_PX).abs();
                    let push_final = mid_all_owned
                        && s.sec_owner[enemy_home] != team_i
                        && dist_sq_px(ux, uy, eh_x, eh_y) > 360 * 360;
                    if !anchoring_zone && near_enemy.is_none() && (dist_to_mid > 380 || push_final) && s.rand_int(4) == 0 {
                        let cmd = Command::evacuate(team, vec![i as u16]);
                        budget.try_issue(sim, s, &cmd, ux, uy, false);
                    }
                }
            }
            continue;
        }

        // 3B. Dedicated Role Handlers (all 137 units across all 3 factions!)
        if def.is_supply {
            ai_step_supply(sim, s, &idx, &mut budget, i, team, push_dir, home_sec, front_cx, front_cy);
            continue;
        }
        if is_recon_uav(def) {
            ai_step_drone(sim, s, &idx, &mut budget, i, team, push_dir, front_lead_x, front_cy, enemy_home, mid_all_owned);
            continue;
        }
        if is_sead_unit(def) {
            ai_step_sead(sim, s, &idx, &mut budget, i, team, push_dir, front_cx, front_cy);
            continue;
        }
        if is_attack_vtol(def) || is_air_interceptor(def) {
            ai_step_attack_vtol(sim, s, &idx, &mut budget, i, team, push_dir, front_cx, front_cy);
            continue;
        }
        if def.is_command {
            ai_step_command(sim, s, &idx, &mut budget, i, team, push_dir, home_sec, enemy_home, mid_all_owned, friendly_near_enemy_home);
            continue;
        }
        if is_indirect_arty(def) {
            ai_step_indirect_arty(sim, s, &idx, &mut budget, i, team, push_dir, front_lead_x, front_cy);
            continue;
        }
        if is_dedicated_aa(def) {
            ai_step_aa(sim, s, &idx, &mut budget, i, team, push_dir, front_cx, front_cy, profile.allow_radar_micro);
            continue;
        }
        if is_apc_carrier(def) {
            ai_step_apc(sim, s, &idx, &mut budget, i, team, push_dir, home_sec, enemy_home, home_under_threat, front_cx, front_cy, front_cnt, &mut claimed_shuttle_inf);
            continue;
        }
        if is_combat_ifv(def) && ai_step_ifv(sim, s, &idx, &mut budget, i, team, push_dir) {
            continue;
        }
        if is_standoff_at(def) && ai_step_standoff_at(sim, s, &idx, &mut budget, i, team, push_dir, front_cx, front_cy) {
            continue;
        }
        if is_recon_veh(def) && ai_step_recon_veh(sim, s, &idx, &mut budget, i, team, push_dir, front_cx, front_cy) {
            continue;
        }
        if profile.allow_reverse_retreat && is_heavy_armor(def) && ai_step_armor(sim, s, &idx, &mut budget, i, team, push_dir) {
            continue;
        }
        if is_recon_inf(def) && ai_step_sniper(sim, s, &idx, &mut budget, i, team, push_dir) {
            continue;
        }
        if is_jammer_role(def) && ai_step_jammer(sim, s, &idx, &mut budget, i, team, push_dir, front_cx, front_cy) {
            continue;
        }
        if def.special == SpecialKind::Phase && ai_step_phase(sim, s, &idx, &mut budget, i, team) {
            continue;
        }
        if def.special == SpecialKind::Jetpack && ai_step_jetpack(sim, s, &idx, &mut budget, i, team, push_dir) {
            continue;
        }
        if is_overseer_role(def) && ai_step_overseer(sim, s, &idx, &mut budget, i, team, push_dir) {
            continue;
        }
        if (def.traits & TRAIT_SALVAGE) != 0 && ai_step_salvage_wreck(sim, s, &idx, &mut budget, i, team) {
            continue;
        }
        if is_anti_garrison_role(def)
            && s.u_target_bldg[i] == BLDG_NONE
            && budget.can_issue(ux, uy, false)
            && let Some(eb) = nearest_enemy_bldg(s, &idx.spotted_enemy_bldgs, ux, uy, 320)
        {
            let cmd = Command::attack_building(team, vec![i as u16], eb);
            if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                continue;
            }
        }

        // Active Frontline Contact Fan-Out
        if (st == STATE_MOVE || st == STATE_ATTACK_MOVE)
            && (((i as i32) + (tick >> 3)) & 3) == 0
            && !def.is_air
            && !def.is_supply
            && !def.is_command
            && s.u_load_target[i] < 0
            && (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) == 0
            && s.u_target_bldg[i] == BLDG_NONE
            && budget.can_issue(ux, uy, false)
        {
            let cur_tx = (ux / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
            let cur_ty = (uy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
            let tgt_tx = ((s.u_target_x[i] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
            let tgt_ty = ((s.u_target_y[i] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
            let on_road = s.tile_type[cur_ty * MAP_W + cur_tx] == TERRAIN_ROAD;
            let tgt_on_road = s.tile_type[tgt_ty * MAP_W + tgt_tx] == TERRAIN_ROAD;
            let dist_to_goal_sq = dist_sq_px(ux, uy, s.u_target_x[i] >> FP_SHIFT, s.u_target_y[i] >> FP_SHIFT);
            if dist_to_goal_sq > 140 * 140 || on_road || tgt_on_road {
                let near_enemy_opt = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 330);
                let aoc_here = s.aoc_at_world(ux, uy);
                let near_frontline = near_enemy_opt.is_some()
                    || (aoc_here.abs() <= 140 && (aoc_here != 0 || tick > 140))
                    || (team == 0 && aoc_here < 0)
                    || (team == 1 && aoc_here > 0);
                if near_frontline {
                    let mut crowd_cnt = 0i32;
                    let gcx = (s.u_x[i] >> GRID_SHIFT).clamp(0, GRID_W as i32 - 1);
                    let gcy = (s.u_y[i] >> GRID_SHIFT).clamp(0, GRID_H as i32 - 1);
                    let team_grid = &sim.cell_head_t[t_idx];
                    'crowd: for gy in (gcy - 1).max(0)..=(gcy + 1).min(GRID_H as i32 - 1) {
                        for gx in (gcx - 1).max(0)..=(gcx + 1).min(GRID_W as i32 - 1) {
                            let mut o = team_grid[(gy as usize) * GRID_W + (gx as usize)];
                            while o != -1 {
                                let oi = o as usize;
                                if oi != i
                                    && !matches!(s.u_state[oi], STATE_EMBARKED | STATE_GARRISONED)
                                    && !UNIT_DEFS[s.u_type[oi] as usize].is_air
                                    && dist_sq_px(ux, uy, s.u_x[oi] >> FP_SHIFT, s.u_y[oi] >> FP_SHIFT) <= 56 * 56
                                {
                                    crowd_cnt += 1;
                                    if crowd_cnt >= 3 { break 'crowd; }
                                }
                                o = sim.unit_next_t[oi];
                            }
                        }
                    }
                    if ((on_road && (crowd_cnt >= 1 || near_enemy_opt.is_some())) || crowd_cnt >= 3)
                        && let Some((fx, fy)) = find_frontline_fanout_pos(s, i, ut, team, push_dir, near_enemy_opt)
                    {
                        let cmd = Command::move_units(team, vec![i as u16], fx << FP_SHIFT, fy << FP_SHIFT, 1);
                        budget.try_issue(sim, s, &cmd, ux, uy, false);
                        continue;
                    }
                }
            }
        }

        // Anti-Trickle Idle Assault & Forward Assembly Staging!
        // Never feed lone combat units 1-by-1 into enemy fire — rally solitary rear units
        // to the Forward Assembly Point `(stage_x, stage_y)` so Pass S5 launches them in formation!
        if st == STATE_IDLE && budget.can_issue(ux, uy, false) {
            let sec_idx = pick_idle_combat_sector(
                s, i, ut, team_i, home_sec, enemy_home, owned_cnt, mid_all_owned, home_under_threat,
            );
            let sec = &sectors[sec_idx];

            if def.can_garrison {
                let cur_tx = (ux / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
                let cur_ty = (uy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
                let cur_tt = s.tile_type[cur_ty * MAP_W + cur_tx];
                let cur_z = s.zone_at_world(ux, uy);
                let sec_cx = sec.x_tiles * TILE_PX + 8;
                let sec_cy = sec.y_tiles * TILE_PX + 8;
                let near_foe = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 420);
                let near_target_or_fight = cur_z == sec_idx as i8
                    || dist_sq_px(ux, uy, sec_cx, sec_cy) <= 400 * 400
                    || near_foe.is_some();
                if near_target_or_fight {
                    if let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, ux, uy, 280, false) {
                        let cmd = Command::garrison(team, vec![i as u16], b);
                        budget.try_issue(sim, s, &cmd, ux, uy, false);
                        continue;
                    }
                    // Stationary infantry near objective/frontline take nearest available ground cover!
                    if !is_ground_cover_tile(cur_tt) {
                        let foe_xy = near_foe.map(|(eid, _)| (s.u_x[eid] >> FP_SHIFT, s.u_y[eid] >> FP_SHIFT));
                        if let Some((cx_cov, cy_cov)) = find_nearest_ground_cover(
                            s, team, i, ux, uy, 8, foe_xy, push_dir, cur_z,
                        ) {
                            let cmd = Command::move_units(team, vec![i as u16], cx_cov << FP_SHIFT, cy_cov << FP_SHIFT, 1);
                            budget.try_issue(sim, s, &cmd, ux, uy, false);
                            continue;
                        }
                    } else if near_foe.is_some() || cur_z == sec_idx as i8 {
                        // Already anchored in ground cover inside the target sector or facing contact -> hold!
                        continue;
                    }
                }
            }

            // Check whether this combat unit is isolated behind the frontline (avoid solo trickle-feeding!)
            let is_line_combat = !def.is_command
                && !def.is_supply
                && !def.is_air
                && !is_apc_carrier(def)
                && !is_indirect_arty(def)
                && !is_recon_inf(def)
                && !is_overseer_role(def);
            let in_rear_half = (team == 0 && ux < (WORLD_W_PX / 2) - 180)
                || (team == 1 && ux > (WORLD_W_PX / 2) + 180);
            if is_line_combat
                && in_rear_half
                && profile.allow_squad_form
                && !home_under_threat
                && !mid_all_owned
                && s.zone_at_world(ux, uy) < 0
                && nearest_from_list(s, &idx.spotted_enemies, ux, uy, 420).is_none()
            {
                let mut nearby_combat_mates = 0usize;
                for m in 0..MAX_UNITS {
                    if m == i || s.u_active[m] == 0 || s.u_team[m] != team { continue; }
                    if matches!(s.u_state[m], STATE_EMBARKED | STATE_ROUTED) { continue; }
                    let md = &UNIT_DEFS[s.u_type[m] as usize];
                    if md.is_supply || md.is_air || md.is_command || is_indirect_arty(md) { continue; }
                    if dist_sq_px(ux, uy, s.u_x[m] >> FP_SHIFT, s.u_y[m] >> FP_SHIFT) <= 420 * 420 {
                        nearby_combat_mates += 1;
                        if nearby_combat_mates >= 2 { break; }
                    }
                }
                if nearby_combat_mates < 2 {
                    // Rally lone rear reserves to the Forward Assembly / Repair Hub `(stage_x, stage_y)`
                    // so reserves ALWAYS bolster existing forces into a cohesive wave instead of trickling 1-by-1!
                    if dist_sq_px(ux, uy, stage_x, stage_y) > 170 * 170 {
                        let cmd = Command::move_units(team, vec![i as u16], stage_x << FP_SHIFT, stage_y << FP_SHIFT, 1);
                        budget.try_issue(sim, s, &cmd, ux, uy, false);
                    } else if def.move_class == MOVE_INFANTRY {
                        // Stationary staging infantry step into nearby ground cover while awaiting the wave!
                        let cur_tx = (ux / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
                        let cur_ty = (uy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
                        if !is_ground_cover_tile(s.tile_type[cur_ty * MAP_W + cur_tx])
                            && let Some((cx_cov, cy_cov)) = find_nearest_ground_cover(s, team, i, ux, uy, 8, None, push_dir, -1)
                        {
                            let cmd = Command::move_units(team, vec![i as u16], cx_cov << FP_SHIFT, cy_cov << FP_SHIFT, 1);
                            budget.try_issue(sim, s, &cmd, ux, uy, false);
                        }
                    }
                    continue;
                }
            }

            let (tx_t, ty_t) = pick_frontline_spread_target(s, sec_idx, i, ut, team, push_dir);
            let cmd = Command::move_units(
                team,
                vec![i as u16],
                (tx_t * TILE_PX + 8) << FP_SHIFT,
                (ty_t * TILE_PX + 8) << FP_SHIFT,
                1,
            );
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
    }

    sim.last_ai_cmds_issued[t_idx] = budget.issued;
    sim.total_ai_cmds_issued[t_idx] = sim.total_ai_cmds_issued[t_idx].saturating_add(budget.issued as u32);
}

#[inline]
fn dist_sq_px(ax: i32, ay: i32, bx: i32, by: i32) -> i64 {
    let dx = (ax - bx) as i64;
    let dy = (ay - by) as i64;
    dx * dx + dy * dy
}

/// Spread AI combat squads wide across the terrain-shaped Control Area AND its wooded/fortified
/// perimeter flanks instead of clumping on the central highway crossroads!
fn pick_frontline_spread_target(
    s: &mut SimState,
    sec_idx: usize,
    unit_idx: usize,
    ut: u8,
    team: u8,
    push_dir: i32,
) -> (i32, i32) {
    let sec = s.map_spec().sectors[sec_idx];
    let def = &UNIT_DEFS[ut as usize];
    let nav_mc = unit_nav_move_class(ut);
    let is_inf = def.move_class == MOVE_INFANTRY;
    let lane = ((unit_idx as i32 * 5 + (s.tick / 120)) % 7) - 3;
    let depth_off = (((unit_idx as i32) % 3) - 1) * 7 - push_dir * 4;
    let base_tx = (sec.x_tiles + depth_off + s.rand_int(7) - 3).clamp(4, MAP_W as i32 - 5);
    let base_ty = (sec.y_tiles + lane * 8 + s.rand_int(7) - 3).clamp(4, MAP_H as i32 - 5);

    let mut best = (base_tx, base_ty);
    let mut best_score = i32::MIN;
    let target_z = sec_idx as i8;

    for step in 0..12i32 {
        let ox = ((step % 4) - 1) * 4 - 2;
        let oy = ((step / 4) - 1) * 4;
        let tx = (base_tx + ox).clamp(4, MAP_W as i32 - 5);
        let ty = (base_ty + oy).clamp(4, MAP_H as i32 - 5);
        let idx = (ty as usize) * MAP_W + (tx as usize);
        let tt = s.tile_type[idx];
        if !def.is_air && !is_tile_passable(nav_mc, tt) {
            continue;
        }

        let mut score = 0i32;
        if s.tile_zone[idx] == target_z {
            score += 40;
        } else if s.tile_zone_ring[idx] == target_z {
            score += if !is_inf && unit_idx.is_multiple_of(3) { 36 } else { 18 };
        }
        if is_inf || def.terrain_affinity == AFFINITY_WOODS {
            if tt == TERRAIN_DENSE_COVER { score += 55; }
            else if matches!(tt, TERRAIN_LIGHT_COVER | TERRAIN_RUIN | TERRAIN_WRECK) { score += 45; }
            else if tt == TERRAIN_ROAD { score -= 40; }
            if s.tile_elev[idx] >= 2 { score += 28; }
        } else {
            if tt == TERRAIN_ROAD { score -= 22; }
            else if matches!(tt, TERRAIN_OPEN | TERRAIN_PLAZA | TERRAIN_INDUSTRIAL | TERRAIN_TARMAC) { score += 22; }
            else if tt == TERRAIN_LIGHT_COVER { score += 16; }
            if s.tile_elev[idx] >= 2 { score += 18; }
        }
        let aoc = s.aoc_at_world(tx * TILE_PX + 8, ty * TILE_PX + 8);
        if (team == 0 && aoc <= 80) || (team == 1 && aoc >= -80) {
            score += 12;
        }
        if score > best_score {
            best_score = score;
            best = (tx, ty);
        }
    }
    // Fine cover-snap for infantry: if any ground cover tile sits within ±3 tiles of the chosen sector spot,
    // snap right onto it so advancing squads land behind battlements, barrels, walls, ruins, or deadwood!
    if is_inf {
        let (bx, by) = best;
        let b_idx = (by as usize) * MAP_W + (bx as usize);
        if !is_ground_cover_tile(s.tile_type[b_idx]) {
            let mut best_cov: Option<(i32, i32, i32)> = None;
            for dy in -3..=3i32 {
                for dx in -3..=3i32 {
                    let tx = (bx + dx).clamp(4, MAP_W as i32 - 5);
                    let ty = (by + dy).clamp(4, MAP_H as i32 - 5);
                    let idx = (ty as usize) * MAP_W + (tx as usize);
                    let tt = s.tile_type[idx];
                    if !is_ground_cover_tile(tt) || !is_tile_passable(nav_mc, tt) { continue; }
                    let zone_b = if s.tile_zone[idx] == target_z { 40 } else if s.tile_zone_ring[idx] == target_z { 16 } else { 0 };
                    let sc = zone_b + if tt == TERRAIN_DENSE_COVER { 36 } else { 30 } - (dx * dx + dy * dy) * 4;
                    if best_cov.is_none_or(|(_, _, bs)| sc > bs) {
                        best_cov = Some((tx, ty, sc));
                    }
                }
            }
            if let Some((cx, cy, _)) = best_cov {
                best = (cx, cy);
            }
        }
    }
    best
}

fn find_frontline_fanout_pos(
    s: &SimState,
    i: usize,
    ut: u8,
    _team: u8,
    push_dir: i32,
    near_enemy: Option<(usize, i32)>,
) -> Option<(i32, i32)> {
    let def = &UNIT_DEFS[ut as usize];
    let nav_mc = unit_nav_move_class(ut);
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let (fx, fy) = if let Some((eid, _)) = near_enemy {
        ((s.u_x[eid] >> FP_SHIFT) - ux, (s.u_y[eid] >> FP_SHIFT) - uy)
    } else {
        let tx = (s.u_target_x[i] >> FP_SHIFT) - ux;
        let ty = (s.u_target_y[i] >> FP_SHIFT) - uy;
        if tx.abs() + ty.abs() > 16 { (tx, ty) } else { (push_dir * 64, 0) }
    };
    let flen = isqrt((fx as i64) * (fx as i64) + (fy as i64) * (fy as i64)).max(1);
    let nx = (fx * 64) / flen;
    let ny = (fy * 64) / flen;
    let side = if (i & 1) == 0 { 1 } else { -1 };
    let px = -ny * side;
    let py = nx * side;

    let mut best: Option<(i32, i32, i32)> = None;
    for &(lat_step, fwd_step) in &[(72, 18), (112, 24), (144, 10), (-76, 18), (-118, 22)] {
        let cx = (ux + (px * lat_step) / 64 + (nx * fwd_step) / 64).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let cy = (uy + (py * lat_step) / 64 + (ny * fwd_step) / 64).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let tx = (cx / TILE_PX) as usize;
        let ty = (cy / TILE_PX) as usize;
        let idx = ty * MAP_W + tx;
        let tt = s.tile_type[idx];
        if !is_tile_passable(nav_mc, tt) || tt == TERRAIN_WATER { continue; }
        let mut sc = 0i32;
        if tt == TERRAIN_ROAD { sc -= 50; }
        if def.move_class == MOVE_INFANTRY && matches!(tt, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER | TERRAIN_RUIN) {
            sc += 60;
        }
        if s.tile_elev[idx] >= 2 { sc += 25; }
        if best.is_none_or(|(_, _, bs)| sc > bs) {
            best = Some((cx, cy, sc));
        }
    }
    best.map(|(x, y, _)| (x, y))
}

fn nearest_from_list(s: &SimState, list: &[usize], ux: i32, uy: i32, max_r: i32) -> Option<(usize, i32)> {
    let max_sq = (max_r as i64) * (max_r as i64);
    let mut best: Option<(usize, i64)> = None;
    for &j in list {
        if s.u_active[j] == 0 { continue; }
        let d2 = dist_sq_px(ux, uy, s.u_x[j] >> FP_SHIFT, s.u_y[j] >> FP_SHIFT);
        if d2 <= max_sq && best.is_none_or(|(_, bd)| d2 < bd) {
            best = Some((j, d2));
        }
    }
    best.map(|(id, d2)| (id, isqrt(d2)))
}

fn nearest_enemy_bldg(s: &SimState, bldgs: &[usize], ux: i32, uy: i32, max_r: i32) -> Option<i16> {
    let max_sq = (max_r as i64) * (max_r as i64);
    let mut best: Option<(i16, i64)> = None;
    for &b in bldgs {
        if s.b_active[b] == 0 { continue; }
        let (bcx, bcy) = s.building_center_px(b);
        let d2 = dist_sq_px(ux, uy, bcx, bcy);
        if d2 <= max_sq && best.is_none_or(|(_, bd)| d2 < bd) {
            best = Some((b as i16, d2));
        }
    }
    best.map(|(b, _)| b)
}

fn find_best_tactical_building(
    s: &SimState,
    open_bldgs: &[usize],
    ux: i32,
    uy: i32,
    max_r: i32,
    prefer_tall: bool,
) -> Option<i16> {
    let max_sq = (max_r as i64) * (max_r as i64);
    let mid_x = s.map_spec().sectors[2].x_tiles * TILE_PX;
    let mut best_b: Option<i16> = None;
    let mut best_score = i32::MIN;

    for &b in open_bldgs {
        if s.b_active[b] == 0 || s.b_occ_cnt[b] >= s.b_cap[b] { continue; }
        let (bcx, bcy) = s.building_center_px(b);
        let d2 = dist_sq_px(ux, uy, bcx, bcy);
        if d2 > max_sq { continue; }

        let stories = s.b_stories[b] as i32;
        let elev = s.building_base_elev(b) as i32;
        let dist_mid = (bcx - mid_x).abs();
        let height_w = if prefer_tall { 18000 } else { 7000 };
        let score = stories * height_w + elev * 5000 - (d2 as i32) / 10 - dist_mid * 8;
        if score > best_score {
            best_score = score;
            best_b = Some(b as i16);
        }
    }
    best_b
}

// ============================================================================
// Specialized WARNO Unit AI Step Handlers
// ============================================================================

/// Range-aware AA threat scanner for ALL air units (Attack VTOLs, CAP, Drones, Air Supply!).
/// Checks every spotted enemy AA unit against its ACTUAL firing range (`range_px + margin`),
/// skipping Radar SAMs that currently have radar toggled OFF (`u_radar_off != 0`).
fn nearest_aa_threat(s: &SimState, aa_list: &[usize], ux: i32, uy: i32, margin_px: i32) -> Option<(usize, i32)> {
    let mut best: Option<(usize, i64)> = None;
    for &aa in aa_list {
        if s.u_active[aa] == 0 { continue; }
        let ad = &UNIT_DEFS[s.u_type[aa] as usize];
        if (ad.traits & TRAIT_RADAR_AA) != 0 && s.u_radar_off[aa] != 0 {
            continue;
        }
        let eff_r = (ad.range_px + margin_px).max(240) as i64;
        let d2 = dist_sq_px(ux, uy, s.u_x[aa] >> FP_SHIFT, s.u_y[aa] >> FP_SHIFT);
        if d2 <= eff_r * eff_r && best.is_none_or(|(_, bd)| d2 < bd) {
            best = Some((aa, d2));
        }
    }
    best.map(|(id, d2)| (id, isqrt(d2)))
}

/// Universal Ground Anti-Air Handler (ALL Radar SAMs, Optical SAMs, SPAAGs, Laser AA & Foot MANPADS!):
/// - Radar AA toggles radar OFF vs SEAD within 590px and back ON when airspace clears (> 630px).
/// - Withdraws from ground armor/infantry closing inside 220px (especially air-only SAMs/MANPADS!).
/// - Foot MANPADS (`LANCE`, `STING`, `VESPA`) garrison forward overlooking buildings/woods behind the front.
/// - Vehicle SAMs (`AEGIS-SAM`, `ARROW-10`, `NEEDLE`, `BASILISK`, `PATRIOT`, `PIKE`, `MEDUSA`) screen
///   in cover 115-155px behind friendly armor so their 360-510px AA umbrella protects the front safely!
#[allow(clippy::too_many_arguments)]
fn ai_step_aa(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    front_cx: i32,
    front_cy: i32,
    allow_radar_micro: bool,
) {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let def = &UNIT_DEFS[s.u_type[i] as usize];

    if allow_radar_micro && is_radar_aa(def) {
        let sead_threat = nearest_from_list(s, &idx.spotted_enemy_sead, ux, uy, 590).is_some();
        if sead_threat && s.u_radar_off[i] == 0 {
            let cmd = Command::toggle_radar(team, vec![i as u16]);
            budget.try_issue(sim, s, &cmd, ux, uy, true);
            return;
        }
        if s.u_radar_off[i] != 0 && nearest_from_list(s, &idx.spotted_enemy_sead, ux, uy, 630).is_none() {
            let cmd = Command::toggle_radar(team, vec![i as u16]);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
            return;
        }
    }

    // Air-only SAMs/MANPADS withdraw from ANY ground enemy within 215px; dual-purpose SPAAGs withdraw from heavy armor within 225px!
    let threat_opt = if def.target_domain == TARGET_AIR {
        nearest_from_list(s, &idx.spotted_enemies, ux, uy, 215)
            .filter(|&(eid, _)| !UNIT_DEFS[s.u_type[eid] as usize].is_air)
    } else {
        nearest_from_list(s, &idx.spotted_heavy_armor, ux, uy, 225)
    };
    if let Some((e_id, edist)) = threat_opt {
        let ex = s.u_x[e_id] >> FP_SHIFT;
        let ey = s.u_y[e_id] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 130) / edist.max(1) - push_dir * 65).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + ((uy - ey) * 95) / edist.max(1)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let rev = if def.front_armor >= 2 { 2 } else { 0 };
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, rev);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    if s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, false) {
        let screen_back = if def.range_px >= 460 {
            165
        } else if def.target_domain == TARGET_BOTH {
            95
        } else {
            125
        };
        let sx = (front_cx - push_dir * screen_back).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX);
        let sy = (front_cy + ((i as i32 % 3) - 1) * 85).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        if def.can_garrison
            && let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, sx, sy, 230, true)
        {
            let cmd = Command::garrison(team, vec![i as u16], b);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
            return;
        }
        if dist_sq_px(ux, uy, sx, sy) > 105 * 105 {
            let stx = (sx / TILE_PX).clamp(6, MAP_W as i32 - 7);
            let sty = (sy / TILE_PX).clamp(6, MAP_H as i32 - 7);
            let nav_mc = unit_nav_move_class(s.u_type[i]);
            let (cx, cy) = find_dispersed_cover_anchor(s, team, i, stx - 6, stx + 6, sty, nav_mc, false, 96);
            let cmd = Command::move_units(team, vec![i as u16], cx << FP_SHIFT, cy << FP_SHIFT, 1);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        } else if def.move_class == MOVE_INFANTRY {
            let cur_tx = (ux / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
            let cur_ty = (uy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
            if !is_ground_cover_tile(s.tile_type[cur_ty * MAP_W + cur_tx])
                && let Some((cx, cy)) = find_nearest_ground_cover(s, team, i, ux, uy, 8, None, push_dir, s.zone_at_world(ux, uy))
            {
                let cmd = Command::move_units(team, vec![i as u16], cx << FP_SHIFT, cy << FP_SHIFT, 1);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
            }
        }
    }
}

/// Dedicated Standoff Anti-Tank Handler (`JAVELIN`, `VIPER-AT SHTURM`, `STALKER TRI-LEG TD`, `SENTINEL`, `HAMMER`, `RAZOR`):
/// - Never charges point-blank into 150px tank brawls!
/// - Reverse-kites enemies closing inside 225px (exploiting full 365-415px standoff range!).
/// - Garrisons overlooking buildings (foot ATGM) or holds ridge/woods overwatch ~260-320px from the frontline.
#[allow(clippy::too_many_arguments)]
fn ai_step_standoff_at(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    front_cx: i32,
    front_cy: i32,
) -> bool {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let def = &UNIT_DEFS[s.u_type[i] as usize];

    // Kite enemies closing well inside our 365-415px standoff envelope!
    if let Some((e_id, ed)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 225)
        && !UNIT_DEFS[s.u_type[e_id] as usize].is_air
    {
        let ex = s.u_x[e_id] >> FP_SHIFT;
        let ey = s.u_y[e_id] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 140) / ed.max(1) - push_dir * 70).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + ((uy - ey) * 95) / ed.max(1)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let rev = if def.move_class == MOVE_INFANTRY { 0 } else { 2 };
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, rev);
        if budget.try_issue(sim, s, &cmd, ux, uy, true) {
            return true;
        }
    }

    // Hold ground & shoot if any valid armor/ground target is already inside our sweet-spot standoff range (225..range_px)!
    if let Some((_, ed)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, def.range_px)
        && ed >= 210
    {
        return true;
    }

    if s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, false) {
        let ovw_x = (front_cx - push_dir * 130).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX);
        let ovw_y = (front_cy + ((i as i32 % 3) - 1) * 95).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        if def.can_garrison
            && let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, ovw_x, ovw_y, 260, true)
        {
            let cmd = Command::garrison(team, vec![i as u16], b);
            if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                return true;
            }
        }
        if dist_sq_px(ux, uy, ovw_x, ovw_y) > 110 * 110 {
            let nav_mc = unit_nav_move_class(s.u_type[i]);
            let otx = (ovw_x / TILE_PX).clamp(6, MAP_W as i32 - 7);
            let oty = (ovw_y / TILE_PX).clamp(6, MAP_H as i32 - 7);
            let prefer_ridge = !(def.terrain_affinity == AFFINITY_WOODS || def.can_garrison);
            let (wx, wy) = find_dispersed_cover_anchor(s, team, i, otx - 6, otx + 6, oty, nav_mc, prefer_ridge, 96);
            let cmd = Command::move_units(team, vec![i as u16], wx << FP_SHIFT, wy << FP_SHIFT, 1);
            if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                return true;
            }
        } else if def.move_class == MOVE_INFANTRY {
            let cur_tx = (ux / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
            let cur_ty = (uy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
            if !is_ground_cover_tile(s.tile_type[cur_ty * MAP_W + cur_tx])
                && let Some((cx, cy)) = find_nearest_ground_cover(s, team, i, ux, uy, 8, None, push_dir, s.zone_at_world(ux, uy))
            {
                let cmd = Command::move_units(team, vec![i as u16], cx << FP_SHIFT, cy << FP_SHIFT, 1);
                if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                    return true;
                }
            }
        }
        return true;
    }
    false
}

/// Dedicated Ground Recon Vehicle Handler (`ARGUS GSR`, `HOUND GSR`, `SPIDER-EYE GSR`, `DRAGOON`, `CAIMAN`, `LYNX`, `JACKAL`):
/// - GSR Radar Scouts hold safe cover standoff ~190-260px behind the front to expose enemy stealth without dying!
/// - Armed Recon Tanks (`DRAGOON`, `CAIMAN`, `LYNX`) kite heavy MBTs within 255px instead of face-tanking them.
#[allow(clippy::too_many_arguments)]
fn ai_step_recon_veh(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    front_cx: i32,
    front_cy: i32,
) -> bool {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let def = &UNIT_DEFS[s.u_type[i] as usize];
    let is_gsr = (def.traits & TRAIT_GSR) != 0;

    let danger_r = if is_gsr { 225 } else { 255 };
    let danger_opt = if is_gsr {
        nearest_from_list(s, &idx.spotted_enemies, ux, uy, danger_r)
            .filter(|&(eid, _)| !UNIT_DEFS[s.u_type[eid] as usize].is_air)
    } else {
        nearest_from_list(s, &idx.spotted_heavy_armor, ux, uy, danger_r)
    };
    if let Some((e_id, ed)) = danger_opt {
        let ex = s.u_x[e_id] >> FP_SHIFT;
        let ey = s.u_y[e_id] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 135) / ed.max(1) - push_dir * 60).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + ((uy - ey) * 105) / ed.max(1)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 2);
        if budget.try_issue(sim, s, &cmd, ux, uy, true) {
            return true;
        }
    }

    if is_gsr && s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, false) {
        let sx = (front_cx - push_dir * 80).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX);
        let sy = (front_cy + ((i as i32 % 3) - 1) * 110).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        if dist_sq_px(ux, uy, sx, sy) > 105 * 105 {
            let nav_mc = unit_nav_move_class(s.u_type[i]);
            let (wx, wy) = find_dispersed_cover_anchor(s, team, i, (sx / TILE_PX) - 6, (sx / TILE_PX) + 6, sy / TILE_PX, nav_mc, false, 96);
            let cmd = Command::move_units(team, vec![i as u16], wx << FP_SHIFT, wy << FP_SHIFT, 0);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
        return true;
    }
    false
}

/// Law 3 SEAD Hunter: hunts active enemy `TRAIT_RADAR_AA` (`u_radar_off == 0`) from standoff,
/// kites non-radar Optical/Laser SAMs!
#[allow(clippy::too_many_arguments)]
fn ai_step_sead(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    front_cx: i32,
    front_cy: i32,
) {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let def = &UNIT_DEFS[s.u_type[i] as usize];

    if let Some((aa, d)) = nearest_from_list(s, &idx.spotted_nonradar_aa, ux, uy, 290) {
        let ex = s.u_x[aa] >> FP_SHIFT;
        let ey = s.u_y[aa] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 160) / d.max(1) - push_dir * 60).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX);
        let ry = (uy + ((uy - ey) * 140) / d.max(1)).clamp(6 * TILE_PX, WORLD_H_PX - 6 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 0);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    if let Some((rad, d)) = nearest_from_list(s, &idx.spotted_active_radar, ux, uy, 1600) {
        if d <= def.range_px {
            if s.u_target_unit[i] != rad as i16 {
                let cmd = Command::attack_unit(team, vec![i as u16], rad as i16);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
            }
        } else if s.u_state[i] == STATE_IDLE {
            let rx = ((s.u_x[rad] >> FP_SHIFT) - push_dir * (def.range_px - 70)).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
            let ry = (s.u_y[rad] >> FP_SHIFT).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
            let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 1);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
        return;
    }

    if s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, false) {
        let sx = (front_cx - push_dir * 160).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
        let sy = (front_cy + ((i as i32 % 3) - 1) * 90).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        if dist_sq_px(ux, uy, sx, sy) > 110 * 110 {
            let cmd = Command::move_units(team, vec![i as u16], sx << FP_SHIFT, sy << FP_SHIFT, 0);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
    }
}

/// Attack VTOL Gunship & CAP Interceptor: range-aware SAM/AA kiting + role-matched target scoring!
/// - Soft-target CAS/Toxin VTOLs (`SERPENT`, `LOCUST`, `HORNET`, `SERAPHIM`, `WASP`) hunt infantry,
///   garrisons, weapon teams & artillery instead of bouncing off sealed heavy MBTs!
/// - AT Gunships (`VALKYRIE`, `NIGHTJAR`, `SCORPION-50`) hunt heavy armor, CVs & artillery outside SAM range!
#[allow(clippy::too_many_arguments)]
fn ai_step_attack_vtol(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    front_cx: i32,
    front_cy: i32,
) {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;

    if let Some((aa, d)) = nearest_aa_threat(s, &idx.spotted_aa, ux, uy, 35) {
        let ex = s.u_x[aa] >> FP_SHIFT;
        let ey = s.u_y[aa] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 185) / d.max(1) - push_dir * 75).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX);
        let ry = (uy + ((uy - ey) * 160) / d.max(1)).clamp(6 * TILE_PX, WORLD_H_PX - 6 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 0);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    if s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 55 {
        let rx = (ux - push_dir * 190).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, uy << FP_SHIFT, 0);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    if s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, false) {
        let def = &UNIT_DEFS[s.u_type[i] as usize];
        if def.target_domain == TARGET_AIR {
            // Air-Superiority Interceptor CAP: hunt spotted enemy air outside enemy SAM bubbles!
            let mut best_air: Option<(usize, i64)> = None;
            for &eu in &idx.spotted_enemies {
                if !UNIT_DEFS[s.u_type[eu] as usize].is_air {
                    continue;
                }
                let ex = s.u_x[eu] >> FP_SHIFT;
                let ey = s.u_y[eu] >> FP_SHIFT;
                let d2 = dist_sq_px(ux, uy, ex, ey);
                if d2 <= 1400 * 1400 && nearest_aa_threat(s, &idx.spotted_aa, ex, ey, 15).is_none() {
                    if best_air.is_none_or(|(_, bd2)| d2 < bd2) {
                        best_air = Some((eu, d2));
                    }
                }
            }
            if let Some((tu, _)) = best_air {
                let cmd = Command::attack_unit(team, vec![i as u16], tu as i16);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
                return;
            }
        } else if is_soft_target_weapon(def) {
            // CAS / Toxin / Rocket-Swarm VTOLs: target enemy garrisons, infantry, weapon teams & arty (NOT sealed FA>=10 MBTs!)
            if (def.traits & (TRAIT_NEURO_TOXIN | TRAIT_THERMOBARIC)) != 0
                && let Some(eb) = nearest_enemy_bldg(s, &idx.spotted_enemy_bldgs, ux, uy, 850)
            {
                let (bx, by) = s.building_center_px(eb as usize);
                if nearest_aa_threat(s, &idx.spotted_aa, bx, by, 20).is_none() {
                    let cmd = Command::attack_building(team, vec![i as u16], eb);
                    budget.try_issue(sim, s, &cmd, ux, uy, false);
                    return;
                }
            }
            let mut best_soft: Option<(usize, i32)> = None;
            for &eu in &idx.spotted_enemies {
                let ed = &UNIT_DEFS[s.u_type[eu] as usize];
                if ed.is_air || ed.front_armor >= 8 { continue; }
                let ex = s.u_x[eu] >> FP_SHIFT;
                let ey = s.u_y[eu] >> FP_SHIFT;
                let d2 = dist_sq_px(ux, uy, ex, ey);
                if d2 > 920 * 920 { continue; }
                if nearest_aa_threat(s, &idx.spotted_aa, ex, ey, 20).is_some() { continue; }
                let sc = 300 - (isqrt(d2) / 4)
                    + if ed.is_command { 140 } else { 0 }
                    + if is_indirect_arty(ed) || ed.is_supply { 120 } else { 0 }
                    + if ed.front_armor == 0 { 90 } else { 30 };
                if best_soft.is_none_or(|(_, bs)| sc > bs) {
                    best_soft = Some((eu, sc));
                }
            }
            if let Some((tu, _)) = best_soft {
                let cmd = Command::attack_unit(team, vec![i as u16], tu as i16);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
                return;
            }
        } else {
            // Heavy AT Gunships (`VALKYRIE`, `NIGHTJAR`, `SCORPION-50`): strike AA-free heavy armor, CVs & arty!
            let mut best_at: Option<(usize, i32)> = None;
            for &eu in &idx.spotted_enemies {
                let ed = &UNIT_DEFS[s.u_type[eu] as usize];
                if ed.is_air { continue; }
                if ed.front_armor < 4 && !ed.is_command && !is_indirect_arty(ed) { continue; }
                let ex = s.u_x[eu] >> FP_SHIFT;
                let ey = s.u_y[eu] >> FP_SHIFT;
                let d2 = dist_sq_px(ux, uy, ex, ey);
                if d2 > 960 * 960 { continue; }
                if nearest_aa_threat(s, &idx.spotted_aa, ex, ey, 25).is_some() { continue; }
                let sc = 260 - (isqrt(d2) / 4)
                    + (ed.front_armor as i32) * 8
                    + ed.cost / 2
                    + if ed.is_command { 120 } else { 0 };
                if best_at.is_none_or(|(_, bs)| sc > bs) {
                    best_at = Some((eu, sc));
                }
            }
            if let Some((tu, _)) = best_at {
                let cmd = Command::attack_unit(team, vec![i as u16], tu as i16);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
                return;
            }
        }
        let sx = (front_cx - push_dir * 165).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
        let sy = front_cy.clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        if dist_sq_px(ux, uy, sx, sy) > 110 * 110 {
            let cmd = Command::move_units(team, vec![i as u16], sx << FP_SHIFT, sy << FP_SHIFT, 1);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
    }
}

/// Law 5 Indirect Artillery: Counter-Battery fire, anti-garrison barrages, smoke curtains,
/// min-range disengagement & shoot-and-scoot!
#[allow(clippy::too_many_arguments)]
fn ai_step_indirect_arty(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    front_cx: i32,
    front_cy: i32,
) {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let def = &UNIT_DEFS[s.u_type[i] as usize];
    let min_r = def.min_range_px.max(110);
    let max_r = def.range_px;

    // 1. Disengage if enemy closes inside/near min-range!
    if let Some((e_id, ed)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, min_r + 70) {
        let ex = s.u_x[e_id] >> FP_SHIFT;
        let ey = s.u_y[e_id] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 140) / ed.max(1) - push_dir * 80).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + ((uy - ey) * 100) / ed.max(1)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 2);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    // 2. Shoot-and-scoot lateral relocation after firing a salvo (`u_cb_ping_ttl` active & reloading)!
    if s.u_cb_ping_ttl[i] > 0 && s.u_cb_ping_ttl[i] < 45 && s.u_reload_timer[i] > 12 && s.u_state[i] == STATE_IDLE {
        let side = if (i & 1) == 0 { 1 } else { -1 };
        let sx = (ux - push_dir * 28).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let sy = (uy + side * 72).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], sx << FP_SHIFT, sy << FP_SHIFT, 0);
        budget.try_issue(sim, s, &cmd, ux, uy, false);
        return;
    }

    // 3. Urgent Counter-Battery interrupt + stale fire-pos cleanup!
    if s.u_fire_pos_active[i] != 0 {
        let fx = s.u_fire_pos_x[i] >> FP_SHIFT;
        let fy = s.u_fire_pos_y[i] >> FP_SHIFT;
        let is_smoke = s.u_fire_pos_active[i] == 2;
        // Heavy long-range SPH / CB batteries immediately pivot off frontline targets to snipe pinged enemy artillery!
        if !is_smoke && !is_soft_target_weapon(def) && max_r >= 1400 && !idx.spotted_cb_arty.is_empty() {
            let already_on_cb = idx.spotted_cb_arty.iter().any(|&cb| {
                dist_sq_px(fx, fy, s.u_x[cb] >> FP_SHIFT, s.u_y[cb] >> FP_SHIFT) <= 64 * 64
            });
            if !already_on_cb {
                for &cb in &idx.spotted_cb_arty {
                    let cx = s.u_x[cb] >> FP_SHIFT;
                    let cy = s.u_y[cb] >> FP_SHIFT;
                    let d = isqrt(dist_sq_px(ux, uy, cx, cy));
                    if d >= min_r + 16 && d <= max_r - 16 && budget.can_issue(cx, cy, true) {
                        let cmd = Command::fire_pos(team, vec![i as u16], cx << FP_SHIFT, cy << FP_SHIFT, false);
                        budget.try_issue(sim, s, &cmd, cx, cy, true);
                        return;
                    }
                }
            }
        }
        if !is_smoke
            && nearest_from_list(s, &idx.spotted_enemies, fx, fy, 140).is_none()
            && nearest_enemy_bldg(s, &idx.spotted_enemy_bldgs, fx, fy, 140).is_none()
        {
            let cmd = Command::stop(team, vec![i as u16]);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
            return;
        }
        return;
    }

    if s.u_ammo[i] == 0 {
        if let Some((sup_id, sd)) = nearest_from_list(s, &idx.friendly_sup, ux, uy, 2500)
            && sd > 75
        {
            let cmd = Command::move_units(team, vec![i as u16], s.u_x[sup_id], s.u_y[sup_id], 0);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
        return;
    }

    // 4. Dedicated Smoke Artillery (`TRAIT_SMOKE_ARTY`) drops screening curtain for threatened HVTs!
    if (def.traits & TRAIT_SMOKE_ARTY) != 0 {
        if let Some((hvt, _)) = nearest_from_list(s, &idx.threatened_hvts, ux, uy, max_r)
            && let Some((eid, _)) = nearest_from_list(s, &idx.spotted_enemies, s.u_x[hvt] >> FP_SHIFT, s.u_y[hvt] >> FP_SHIFT, 380)
        {
            let hx = s.u_x[hvt] >> FP_SHIFT;
            let hy = s.u_y[hvt] >> FP_SHIFT;
            let ex = s.u_x[eid] >> FP_SHIFT;
            let ey = s.u_y[eid] >> FP_SHIFT;
            let mx = (hx + ex) / 2;
            let my = (hy + ey) / 2;
            let d = isqrt(dist_sq_px(ux, uy, mx, my));
            if d >= min_r && d <= max_r && budget.can_issue(mx, my, false) {
                let cmd = Command::fire_pos(team, vec![i as u16], mx << FP_SHIFT, my << FP_SHIFT, true);
                budget.try_issue(sim, s, &cmd, mx, my, false);
                return;
            }
        }
        return;
    }

    // 5. Offensive Indirect Barrage Scoring (ALL 3 Factions!):
    //    - Soft-target / Toxin / Thermobaric / Panic-MLRS (`VENOM`, `SHRIEK`, `SMELTER TOS`, `BRIMSTONE`, Mortars)
    //      heavily prioritize enemy garrisons & soft infantry/weapon teams and NEVER waste shells on sealed FA>=10 MBTs!
    //    - Heavy HE SPH / Counter-Battery (`COLOSSUS`, `VERDICT`, `LANCE`, `VULCAN`, `REAPER`, `ARROWHEAD`)
    //      prioritize CB pings, enemy garrisons, CVs & high-value formations!
    let soft_only = is_soft_target_weapon(def);
    let toxin_or_panic = matches!(def.dmg_family, DMG_NEURO_TOXIN | DMG_EMP_PHASE) || (def.dmg_family == DMG_THERMOBARIC && def.pen <= 3);
    let mut best_pt: Option<(i32, i32, i32)> = None;
    let mut out_of_range_tgt: Option<(i32, i32)> = None;

    for &cb in &idx.spotted_cb_arty {
        let cx = s.u_x[cb] >> FP_SHIFT;
        let cy = s.u_y[cb] >> FP_SHIFT;
        let d = isqrt(dist_sq_px(ux, uy, cx, cy));
        if d >= min_r + 16 && d <= max_r - 16 && budget.can_issue(cx, cy, true) {
            let sc = if soft_only { 240 } else { 680 };
            if best_pt.is_none_or(|(_, _, bs)| sc > bs) {
                best_pt = Some((cx, cy, sc));
            }
        } else if d > max_r - 16 && out_of_range_tgt.is_none() {
            out_of_range_tgt = Some((cx, cy));
        }
    }
    for &b in &idx.spotted_enemy_bldgs {
        let (bx, by) = s.building_center_px(b);
        let d = isqrt(dist_sq_px(ux, uy, bx, by));
        if d >= min_r + 16 && d <= max_r - 16 && budget.can_issue(bx, by, true) {
            let sc = if soft_only { 410 } else { 320 } + (s.b_occ_cnt[b] as i32) * 45;
            if best_pt.is_none_or(|(_, _, bs)| sc > bs) {
                best_pt = Some((bx, by, sc));
            }
        } else if d > max_r - 16 && out_of_range_tgt.is_none() {
            out_of_range_tgt = Some((bx, by));
        }
    }
    for &e in &idx.spotted_enemies {
        let ed = &UNIT_DEFS[s.u_type[e] as usize];
        if ed.is_air { continue; }
        // Never waste PEN 1-3 Neuro-Toxin / Panic / Thermobaric ammo on sealed heavy MBTs (0 HP)!
        if toxin_or_panic && ed.front_armor >= 8 { continue; }
        let ex = s.u_x[e] >> FP_SHIFT;
        let ey = s.u_y[e] >> FP_SHIFT;
        let d = isqrt(dist_sq_px(ux, uy, ex, ey));
        if d >= min_r + 16 && d <= max_r - 16 && budget.can_issue(ex, ey, true) {
            let sc = if soft_only {
                if ed.front_armor == 0 {
                    290 + if ed.is_command { 90 } else { 0 } + ed.cost / 2
                } else if ed.front_armor <= 4 {
                    210 + if ed.is_command { 80 } else { 0 } + ed.cost / 3
                } else {
                    60
                }
            } else {
                200 + if ed.is_command { 120 } else { 0 } + ed.cost / 2 + if ed.front_armor <= 4 { 40 } else { 0 }
            };
            if best_pt.is_none_or(|(_, _, bs)| sc > bs) {
                best_pt = Some((ex, ey, sc));
            }
        } else if d > max_r - 16 && out_of_range_tgt.is_none() {
            out_of_range_tgt = Some((ex, ey));
        }
    }
    let fire_pt = best_pt.map(|(x, y, _)| (x, y));

    if let Some((fx, fy)) = fire_pt {
        let cmd = Command::fire_pos(team, vec![i as u16], fx << FP_SHIFT, fy << FP_SHIFT, false);
        budget.try_issue(sim, s, &cmd, fx, fy, true);
    } else if s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, true) {
        // Position battery IN RANGE of spotted enemy/garrison or Bravo Center (never backing out of range to map edge!)
        let mid_sec = s.map_spec().sectors[2];
        let (tgt_x, tgt_y) = out_of_range_tgt.unwrap_or((mid_sec.x_tiles * TILE_PX + 8, mid_sec.y_tiles * TILE_PX + 8));
        let ideal_dist = ((max_r * 66) / 100).max(min_r + 120);
        let safe_behind_front = front_cx - push_dir * (min_r + 80);
        let desired_x = tgt_x - push_dir * ideal_dist;
        let sx = if team == 0 {
            desired_x.min(safe_behind_front).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX)
        } else {
            desired_x.max(safe_behind_front).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX)
        };
        let sy = ((tgt_y + front_cy) / 2).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        if dist_sq_px(ux, uy, sx, sy) > 130 * 130 {
            let cmd = Command::move_units(team, vec![i as u16], sx << FP_SHIFT, sy << FP_SHIFT, 0);
            budget.try_issue(sim, s, &cmd, ux, uy, true);
        }
    }
}

/// Law 6 Overseer MP-Node: escorts friendly `TRAIT_EXPENDABLE` squads to keep `FLAG_OVERSEER_BUFF` active!
fn ai_step_overseer(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
) -> bool {
    if idx.friendly_expendables.is_empty() || s.u_state[i] != STATE_IDLE {
        return false;
    }
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    if let Some((exp, d)) = nearest_from_list(s, &idx.friendly_expendables, ux, uy, 420)
        && d > 95
    {
        let ex = ((s.u_x[exp] >> FP_SHIFT) - push_dir * 36).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ey = (s.u_y[exp] >> FP_SHIFT).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], ex << FP_SHIFT, ey << FP_SHIFT, 1);
        return budget.try_issue(sim, s, &cmd, ux, uy, false);
    }
    false
}

/// Law 6 Salvage (`TRAIT_SALVAGE`): moves to safe nearby `w_active` wrecks to reclaim `+35 REQ`!
fn ai_step_salvage_wreck(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
) -> bool {
    if s.wreck_alive == 0 || s.u_state[i] != STATE_IDLE {
        return false;
    }
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    if !budget.can_issue(ux, uy, false) {
        return false;
    }
    let mut best_w: Option<(i32, i32, i64)> = None;
    for w in 0..MAX_WRECKS {
        if s.w_active[w] == 0 { continue; }
        let wx = s.w_x[w] >> FP_SHIFT;
        let wy = s.w_y[w] >> FP_SHIFT;
        let d2 = dist_sq_px(ux, uy, wx, wy);
        if d2 > 440 * 440 || d2 <= 55 * 55 { continue; }
        if nearest_from_list(s, &idx.spotted_enemies, wx, wy, 200).is_some() { continue; }
        if best_w.is_none_or(|(_, _, bd)| d2 < bd) {
            best_w = Some((wx, wy, d2));
        }
    }
    if let Some((wx, wy, _)) = best_w {
        let cmd = Command::move_units(team, vec![i as u16], wx << FP_SHIFT, wy << FP_SHIFT, 0);
        return budget.try_issue(sim, s, &cmd, ux, uy, false);
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn ai_step_apc(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    home_sec: usize,
    enemy_home: usize,
    home_under_threat: bool,
    front_cx: i32,
    front_cy: i32,
    front_cnt: i64,
    claimed_shuttle_inf: &mut [bool; MAX_UNITS],
) {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let carrying = s.u_passenger_cnt[i] > 0 || s.u_passenger[i] >= 0;

    if carrying {
        let tx = ux / TILE_PX;
        let near_heavy = nearest_from_list(s, &idx.spotted_heavy_armor, ux, uy, 270).is_some();
        let near_contact = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 210).is_some();
        let past_mid = (team == 0 && tx >= (MAP_W as i32 * 7) / 16)
            || (team == 1 && tx <= (MAP_W as i32 * 9) / 16);
        if near_heavy || near_contact || s.u_hp[i] < s.u_max_hp[i] || (past_mid && (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) == 0) {
            if (near_heavy || near_contact)
                && s.can_use_action(i, ActionId::Smoke)
                && let Some((eid, _)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 300)
            {
                let mx = (ux + (s.u_x[eid] >> FP_SHIFT)) / 2;
                let my = (uy + (s.u_y[eid] >> FP_SHIFT)) / 2;
                let smk = Command::action(team, ActionId::Smoke, vec![i as u16], mx << FP_SHIFT, my << FP_SHIFT, -1, 0);
                budget.try_issue(sim, s, &smk, ux, uy, true);
            }
            let cmd = Command::unload(team, vec![i as u16]);
            budget.try_issue(sim, s, &cmd, ux, uy, true);
            return;
        }
        if (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) == 0 || s.u_state[i] == STATE_IDLE {
            let sectors = s.map_spec().sectors;
            let team_i = team as i32;
            let (near_f, far_f) = near_far_flanks(s, home_sec);
            let sec_idx = if home_under_threat {
                home_sec
            } else if s.sec_owner[2] != team_i || s.sec_contested[2] != 0 {
                2
            } else if s.sec_owner[near_f] != team_i || s.sec_contested[near_f] != 0 {
                near_f
            } else if s.sec_owner[far_f] != team_i || s.sec_contested[far_f] != 0 {
                far_f
            } else {
                enemy_home
            };
            let sec = &sectors[sec_idx];
            // Fan drop queries laterally so multiple loaded APCs drop at distinct buildings/flanks instead of piling on one bridgehead!
            let drop_off_y = (((i as i32) % 3) - 1) * 96;
            let sx = ((sec.x_tiles - push_dir * 6).clamp(8, MAP_W as i32 - 9)) * TILE_PX + 8;
            let sy = (sec.y_tiles * TILE_PX + 8 + drop_off_y).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
            if let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, sx, sy, 320, false) {
                let (bcx, bcy) = s.building_center_px(b as usize);
                let cmd = Command::unload_at(team, vec![i as u16], bcx << FP_SHIFT, bcy << FP_SHIFT, b);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
            } else {
                let dx = ((sec.x_tiles - push_dir * 4) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
                let cmd = Command::unload_at(team, vec![i as u16], dx << FP_SHIFT, sy << FP_SHIFT, -1);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
            }
        }
        return;
    }

    if let Some((e_id, edist)) = nearest_from_list(s, &idx.spotted_heavy_armor, ux, uy, 285) {
        let ex = s.u_x[e_id] >> FP_SHIFT;
        let ey = s.u_y[e_id] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 145) / edist.max(1) - push_dir * 65).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + ((uy - ey) * 110) / edist.max(1)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 2);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    if s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 58 {
        if let Some((sup_id, sd)) = nearest_from_list(s, &idx.friendly_sup, ux, uy, 2500) {
            if sd > 70 {
                let cmd = Command::move_units(team, vec![i as u16], s.u_x[sup_id], s.u_y[sup_id], 2);
                budget.try_issue(sim, s, &cmd, ux, uy, true);
            }
        } else {
            let rx = (ux - push_dir * 150).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
            let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, uy << FP_SHIFT, 2);
            budget.try_issue(sim, s, &cmd, ux, uy, true);
        }
        return;
    }

    let def = &UNIT_DEFS[s.u_type[i] as usize];

    // Empty Smoke-equipped APCs (`BULWARK`, `CARAPACE`) screen threatened friendly HVTs when nearby!
    if s.can_use_action(i, ActionId::Smoke)
        && let Some((hvt, _)) = nearest_from_list(s, &idx.threatened_hvts, ux, uy, 175)
        && let Some((eid, _)) = nearest_from_list(s, &idx.spotted_enemies, s.u_x[hvt] >> FP_SHIFT, s.u_y[hvt] >> FP_SHIFT, 340)
    {
        let hx = s.u_x[hvt] >> FP_SHIFT;
        let hy = s.u_y[hvt] >> FP_SHIFT;
        let mx = hx + (((s.u_x[eid] >> FP_SHIFT) - hx) / 3).clamp(-52, 52);
        let my = hy + (((s.u_y[eid] >> FP_SHIFT) - hy) / 3).clamp(-52, 52);
        let smk = Command::action(team, ActionId::Smoke, vec![i as u16], mx << FP_SHIFT, my << FP_SHIFT, -1, 0);
        budget.try_issue(sim, s, &smk, ux, uy, true);
        return;
    }

    // Compute deterministic empty-APC ordinal (`0, 1, 2, ...`) AND detect any APC-to-APC crowding!
    // Checking BOTH current positions AND move destinations catches mid-flight pile-ups before they form!
    let mut apc_ord = 0usize;
    let mut crowded_here = false;
    let mut crowded_tgt = false;
    let mut peer_apcs: [(usize, i32, i32, i32, i32); 16] = [(0, 0, 0, 0, 0); 16];
    let mut peer_cnt = 0usize;
    let my_tx = s.u_target_x[i] >> FP_SHIFT;
    let my_ty = s.u_target_y[i] >> FP_SHIFT;
    for o in 0..MAX_UNITS {
        if o == i || s.u_active[o] == 0 || s.u_team[o] != team { continue; }
        if matches!(s.u_state[o], STATE_EMBARKED | STATE_ROUTED) { continue; }
        let od = &UNIT_DEFS[s.u_type[o] as usize];
        if !is_apc_carrier(od) { continue; }
        let o_empty = s.u_passenger_cnt[o] == 0 && s.u_passenger[o] < 0;
        if o_empty && o < i {
            apc_ord += 1;
        }
        let ox = s.u_x[o] >> FP_SHIFT;
        let oy = s.u_y[o] >> FP_SHIFT;
        let otx = if matches!(s.u_state[o], STATE_MOVE | STATE_ATTACK_MOVE) { s.u_target_x[o] >> FP_SHIFT } else { ox };
        let oty = if matches!(s.u_state[o], STATE_MOVE | STATE_ATTACK_MOVE) { s.u_target_y[o] >> FP_SHIFT } else { oy };
        if o_empty && peer_cnt < 16 {
            peer_apcs[peer_cnt] = (o, ox, oy, otx, oty);
            peer_cnt += 1;
        }
        if dist_sq_px(ux, uy, ox, oy) < 104 * 104 {
            crowded_here = true;
        }
        if o_empty && o < i && (dist_sq_px(my_tx, my_ty, otx, oty) < 92 * 92 || dist_sq_px(my_tx, my_ty, ox, oy) < 92 * 92) {
            crowded_tgt = true;
        }
    }

    // Break up mid-flight pile-ups too: if moving toward the exact same spot as an older empty APC, re-task!
    let needs_reposition = s.u_state[i] == STATE_IDLE
        || (matches!(s.u_state[i], STATE_MOVE | STATE_ATTACK_MOVE) && crowded_tgt);

    if needs_reposition && budget.can_issue(ux, uy, false) {
        // 1. Real Mechanized Taxi Shuttle (STRICT 1-APC-per-squad reservation — ZERO clown-car taxi swarms!):
        //    Only dispatch ONE empty APC per waiting rear foot infantry squad!
        let cap = def.transport_cap;
        if s.u_passenger_cnt[i] < cap && nearest_from_list(s, &idx.spotted_enemies, ux, uy, 240).is_none() {
            let max_fetch_r = if apc_ord < 2 { 1150 } else { 640 };
            let mut best_inf: Option<(usize, i64)> = None;
            for j in 0..MAX_UNITS {
                if claimed_shuttle_inf[j] || s.u_active[j] == 0 || s.u_team[j] != team { continue; }
                let jdef = &UNIT_DEFS[s.u_type[j] as usize];
                if jdef.tab != TAB_INF || !jdef.can_garrison {
                    continue;
                }
                if !matches!(s.u_state[j], STATE_IDLE | STATE_MOVE | STATE_ATTACK_MOVE) || s.u_load_target[j] >= 0 {
                    continue;
                }
                let jx = s.u_x[j] >> FP_SHIFT;
                let jy = s.u_y[j] >> FP_SHIFT;
                let dist_behind = if team == 0 { front_cx - jx } else { jx - front_cx };
                // Shuttle line infantry whenever > 150px behind the front; also ferry slow weapon teams if > 360px back!
                let min_behind = if is_foot_atgm(jdef) || is_dedicated_aa(jdef) { 360 } else { 150 };
                if dist_behind < min_behind { continue; }
                if nearest_from_list(s, &idx.spotted_enemies, jx, jy, 260).is_some() { continue; }
                let d2 = dist_sq_px(ux, uy, jx, jy);
                if d2 > (max_fetch_r as i64) * (max_fetch_r as i64) { continue; }
                // Skip if ANY other friendly empty APC is already en route to or much closer to this foot squad!
                let mut already_served = false;
                for p in 0..peer_cnt {
                    let (po, pox, poy, potx, poty) = peer_apcs[p];
                    let pd_cur = dist_sq_px(pox, poy, jx, jy);
                    let pd_tgt = dist_sq_px(potx, poty, jx, jy);
                    if pd_tgt <= 155 * 155 || (pd_cur < d2 && (s.u_state[po] == STATE_IDLE || pd_cur <= 220 * 220)) {
                        already_served = true;
                        break;
                    }
                }
                if already_served { continue; }
                if best_inf.is_none_or(|(_, bd)| d2 < bd) {
                    best_inf = Some((j, d2));
                }
            }
            if let Some((inf, d2)) = best_inf {
                claimed_shuttle_inf[inf] = true;
                if d2 <= 185 * 185 {
                    let cmd = Command::load(team, vec![inf as u16], i as i16);
                    budget.try_issue(sim, s, &cmd, ux, uy, false);
                } else {
                    let cmd = Command::move_units(team, vec![i as u16], s.u_x[inf], s.u_y[inf], 0);
                    budget.try_issue(sim, s, &cmd, ux, uy, false);
                }
                return;
            }
        }

        // 2. Dispersed HMG Fire Support vs Exposed Infantry / Enemy Garrisons (max 2 APCs per target, NEVER clumped!):
        if def.range_px >= 170
            && s.u_ammo[i] > 6
            && s.u_hp[i] * 100 >= s.u_max_hp[i].max(1) * 70
            && nearest_from_list(s, &idx.spotted_heavy_armor, ux, uy, 320).is_none()
        {
            let mut soft_tgt: Option<(i32, i32, i64)> = None;
            for &eu in &idx.spotted_enemies {
                let ed = &UNIT_DEFS[s.u_type[eu] as usize];
                if ed.is_air || ed.front_armor > 2 { continue; }
                let ex = s.u_x[eu] >> FP_SHIFT;
                let ey = s.u_y[eu] >> FP_SHIFT;
                let d2 = dist_sq_px(ux, uy, ex, ey);
                if d2 > 440 * 440 { continue; }
                if nearest_from_list(s, &idx.spotted_heavy_armor, ex, ey, 285).is_some() { continue; }
                // Cap at 2 empty APCs supporting the same soft enemy cluster — excess APCs disperse to flanks/shuttles!
                let mut peers_on_tgt = 0usize;
                for p in 0..peer_cnt {
                    let (po, pox, poy, potx, poty) = peer_apcs[p];
                    if po < i && (dist_sq_px(pox, poy, ex, ey) <= 270 * 270 || dist_sq_px(potx, poty, ex, ey) <= 250 * 250) {
                        peers_on_tgt += 1;
                    }
                }
                if peers_on_tgt >= 2 { continue; }
                if soft_tgt.is_none_or(|(_, _, bd)| d2 < bd) {
                    soft_tgt = Some((ex, ey, d2));
                }
            }
            if let Some((ex, ey, d2)) = soft_tgt {
                let stand = (def.range_px - 22).max(145);
                // If already in standoff firing range AND NOT crowded with another APC -> hold & suppress!
                if d2 <= (stand as i64) * (stand as i64) && !crowded_here && !crowded_tgt {
                    return;
                }
                let lat_off = if (apc_ord & 1) == 0 { -115 } else { 115 };
                let fx = (ex - push_dir * stand).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX);
                let fy = (ey + lat_off).clamp(6 * TILE_PX, WORLD_H_PX - 6 * TILE_PX);
                let nav_mc = unit_nav_move_class(s.u_type[i]);
                let ftx = (fx / TILE_PX).clamp(6, MAP_W as i32 - 7);
                let fty = (fy / TILE_PX).clamp(6, MAP_H as i32 - 7);
                let (wx, wy) = find_dispersed_cover_anchor(s, team, i, ftx - 5, ftx + 5, fty, nav_mc, false, 136);
                let cmd = Command::move_units(team, vec![i as u16], wx << FP_SHIFT, wy << FP_SHIFT, 1);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
                return;
            }
        }

        // 3. Round-Robin Anti-Clump Dispersed Flank Overwatch & Rear Shuttle Staging:
        //    Uses `apc_ord` (guaranteed 0, 1, 2, 3, ...) + occupancy-aware `find_dispersed_cover_anchor`
        //    so even 6-8 empty APCs spread cleanly across distinct flanks/corridors (>= 140px apart)!
        let sectors = s.map_spec().sectors;
        let (raw_sx, raw_sy) = match apc_ord % 6 {
            0 if front_cnt > 0 => (
                // Primary Center Rear Shuttle waiting along friendly supply corridor for new foot troops!
                (front_cx - push_dir * 420).clamp(12 * TILE_PX, WORLD_W_PX - 12 * TILE_PX),
                (front_cy).clamp(12 * TILE_PX, WORLD_H_PX - 12 * TILE_PX),
            ),
            1 => {
                // North Sector Flank Overwatch / Shuttle
                let sec = &sectors[1];
                let sx = if front_cnt > 0 {
                    ((front_cx + sec.x_tiles * TILE_PX) / 2 - push_dir * 160).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX)
                } else {
                    (sec.x_tiles * TILE_PX - push_dir * 90).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX)
                };
                let sy = (sec.y_tiles * TILE_PX - 90).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
                (sx, sy)
            }
            2 => {
                // South Sector Flank Overwatch / Shuttle
                let sec = &sectors[3];
                let sx = if front_cnt > 0 {
                    ((front_cx + sec.x_tiles * TILE_PX) / 2 - push_dir * 160).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX)
                } else {
                    (sec.x_tiles * TILE_PX - push_dir * 90).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX)
                };
                let sy = (sec.y_tiles * TILE_PX + 90).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
                (sx, sy)
            }
            3 => {
                // Home-North Rear Flank Anti-Infiltration & Shuttle
                let hm = &sectors[home_sec];
                let sx = (hm.x_tiles * TILE_PX + push_dir * 220).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
                let sy = (hm.y_tiles * TILE_PX - 260).clamp(10 * TILE_PX, WORLD_H_PX - 10 * TILE_PX);
                (sx, sy)
            }
            4 => {
                // Home-South Rear Flank Anti-Infiltration & Shuttle
                let hm = &sectors[home_sec];
                let sx = (hm.x_tiles * TILE_PX + push_dir * 220).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
                let sy = (hm.y_tiles * TILE_PX + 260).clamp(10 * TILE_PX, WORLD_H_PX - 10 * TILE_PX);
                (sx, sy)
            }
            _ => {
                // Mid-Rear Deep Reserve Shuttle (staggered well back from bridge/river chokes!)
                let sec = &sectors[2];
                let lane_sign = if (apc_ord / 6) % 2 == 0 { -1 } else { 1 };
                let sx = (sec.x_tiles * TILE_PX - push_dir * 320).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
                let sy = (sec.y_tiles * TILE_PX + lane_sign * 210).clamp(10 * TILE_PX, WORLD_H_PX - 10 * TILE_PX);
                (sx, sy)
            }
        };

        if crowded_here || crowded_tgt || dist_sq_px(ux, uy, raw_sx, raw_sy) > 160 * 160 {
            let nav_mc = unit_nav_move_class(s.u_type[i]);
            let stx = (raw_sx / TILE_PX).clamp(7, MAP_W as i32 - 8);
            let sty = (raw_sy / TILE_PX).clamp(7, MAP_H as i32 - 8);
            let (wx, wy) = find_dispersed_cover_anchor(s, team, i, stx - 8, stx + 8, sty, nav_mc, false, 148);
            if dist_sq_px(ux, uy, wx, wy) > 42 * 42 {
                let cmd = Command::move_units(team, vec![i as u16], wx << FP_SHIFT, wy << FP_SHIFT, 1);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn ai_step_supply(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    home_sec: usize,
    front_cx: i32,
    front_cy: i32,
) {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let def = &UNIT_DEFS[s.u_type[i] as usize];
    let home = &s.map_spec().sectors[home_sec];
    let hx = home.x_tiles * TILE_PX;
    let hy = home.y_tiles * TILE_PX;

    // 1. Self-preservation: Air Supply (`PELICAN`, `PARASITE`) evades AA bubbles; ground supply pulls back inside 165px!
    if def.is_air
        && let Some((aa, d)) = nearest_aa_threat(s, &idx.spotted_aa, ux, uy, 45)
    {
        let ex = s.u_x[aa] >> FP_SHIFT;
        let ey = s.u_y[aa] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 175) / d.max(1) - push_dir * 70).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + ((uy - ey) * 150) / d.max(1)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 0);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }
    if let Some((e_id, edist)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 165)
        && (edist < 130 || s.u_hp[i] < s.u_max_hp[i])
    {
        let ex = s.u_x[e_id] >> FP_SHIFT;
        let ey = s.u_y[e_id] >> FP_SHIFT;
        let rx = (ux + (ux - ex).clamp(-90, 90) - push_dir * 70).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + (uy - ey).clamp(-70, 70)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 0);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    // 2. Salvage Crane (`TRAIT_SALVAGE`): prioritize safe nearby wrecks for +35 REQ!
    if (def.traits & TRAIT_SALVAGE) != 0 && ai_step_salvage_wreck(sim, s, idx, budget, i, team) {
        return;
    }

    // 3. Empty supply cargo -> cycle back to Home Depot to restock!
    if s.u_ammo[i] < 35 {
        let dh = isqrt(dist_sq_px(ux, uy, hx, hy));
        if dh > 64 {
            let cmd = Command::move_units(team, vec![i as u16], hx << FP_SHIFT, hy << FP_SHIFT, 0);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
        return;
    }

    // 4. Pick highest-priority needy ally from pre-indexed list!
    let mut best_ally: Option<(usize, i32)> = None;
    for &(j, need) in &idx.needy_allies {
        if j == i || s.u_active[j] == 0 { continue; }
        let ax = s.u_x[j] >> FP_SHIFT;
        let ay = s.u_y[j] >> FP_SHIFT;
        if def.is_air && nearest_aa_threat(s, &idx.spotted_aa, ax, ay, 25).is_some() {
            continue;
        }
        if let Some((_, ed)) = nearest_from_list(s, &idx.spotted_enemies, ax, ay, 80)
            && ed < 75
        {
            continue;
        }
        let jd = &UNIT_DEFS[s.u_type[j] as usize];
        let value_w = if jd.front_armor >= 10 { 220 } else if jd.is_command { 200 } else if jd.front_armor > 0 { 160 } else { 110 };
        let dist_px = isqrt(dist_sq_px(ux, uy, ax, ay));
        let score = need * value_w / 100 - dist_px / 3;
        if best_ally.is_none_or(|(_, bs)| score > bs) {
            best_ally = Some((j, score));
        }
    }

    if let Some((ally, _)) = best_ally {
        let ax = s.u_x[ally] >> FP_SHIFT;
        let ay = s.u_y[ally] >> FP_SHIFT;
        let cur_dist = isqrt(dist_sq_px(ux, uy, ax, ay));
        if cur_dist <= 82 {
            if s.u_state[i] != STATE_IDLE {
                let cmd = Command::stop(team, vec![i as u16]);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
            }
            return;
        }
        let dest_x = (ax - push_dir * 48).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let dest_y = ay.clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cur_tgt_d = isqrt(dist_sq_px(s.u_target_x[i] >> FP_SHIFT, s.u_target_y[i] >> FP_SHIFT, dest_x, dest_y));
        if s.u_state[i] == STATE_IDLE || cur_tgt_d > 56 {
            let cmd = Command::move_units(team, vec![i as u16], dest_x << FP_SHIFT, dest_y << FP_SHIFT, 0);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
        return;
    }

    // 5. Stage forward ~190px behind the active frontline as a safe Field-Hospital & Bolster Hub!
    let stage_x = (front_cx - push_dir * 190).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
    let stage_y = front_cy.clamp(6 * TILE_PX, WORLD_H_PX - 6 * TILE_PX);
    let dist_stage = isqrt(dist_sq_px(ux, uy, stage_x, stage_y));
    if s.u_state[i] == STATE_IDLE && dist_stage > 96 {
        let cmd = Command::move_units(team, vec![i as u16], stage_x << FP_SHIFT, stage_y << FP_SHIFT, 0);
        budget.try_issue(sim, s, &cmd, ux, uy, false);
    }
}

#[allow(clippy::too_many_arguments)]
fn ai_step_drone(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    front_lead_x: i32,
    front_cy: i32,
    enemy_home: usize,
    mid_all_owned: bool,
) {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;

    if let Some((j, d)) = nearest_aa_threat(s, &idx.spotted_aa, ux, uy, 35) {
        let ex = s.u_x[j] >> FP_SHIFT;
        let ey = s.u_y[j] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 170) / d.max(1) - push_dir * 55).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + ((uy - ey) * 155) / d.max(1)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 0);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    if s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, false) {
        let def = &UNIT_DEFS[s.u_type[i] as usize];
        let sectors = s.map_spec().sectors;
        let (target_x, target_y) = if def.is_jammer {
            // ECM Recon Drone (`ECHO SONAR-DRONE`): orbit right over/behind the frontline outside AA bubbles to jam enemy optics!
            (
                (front_lead_x - push_dir * 75).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX),
                (front_cy + ((i as i32 % 3) - 1) * 90).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX),
            )
        } else {
            let lane = if mid_all_owned && s.sec_owner[enemy_home] != team as i32 {
                enemy_home
            } else {
                1 + ((s.tick / 180 + i as i32) as usize % 3)
            };
            (
                ((front_lead_x + push_dir * 120 + sectors[lane].x_tiles * TILE_PX) / 2)
                    .clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX),
                ((sectors[lane].y_tiles * TILE_PX + front_cy) / 2 + (s.rand_int(7) - 3) * TILE_PX)
                    .clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX),
            )
        };
        if nearest_aa_threat(s, &idx.spotted_aa, target_x, target_y, 20).is_none() {
            let cmd = Command::move_units(team, vec![i as u16], target_x << FP_SHIFT, target_y << FP_SHIFT, 0);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
    }
}

#[inline]
fn sector_needs_cv(s: &SimState, k: usize, team: u8) -> bool {
    let target_cap = if team == 0 { 100 } else { -100 };
    s.sec_owner[k] != team as i32 || s.sec_contested[k] != 0 || s.sec_cap[k] != target_cap
}

fn other_cv_assigned_to_sector(s: &SimState, team: u8, self_u: usize, k: usize) -> bool {
    let sec = &s.map_spec().sectors[k];
    let sx = sec.x_tiles * TILE_PX + 8;
    let sy = sec.y_tiles * TILE_PX + 8;
    let r = (sec.radius_tiles + 4) * TILE_PX;
    let r_sq = (r as i64) * (r as i64);
    for o in 0..MAX_UNITS {
        if o == self_u || s.u_active[o] == 0 || s.u_team[o] != team { continue; }
        if !UNIT_DEFS[s.u_type[o] as usize].is_command { continue; }
        if matches!(s.u_state[o], STATE_ROUTED | STATE_EMBARKED) { continue; }
        let (ox, oy) = if matches!(s.u_state[o], STATE_MOVE | STATE_ATTACK_MOVE) {
            (s.u_target_x[o] >> FP_SHIFT, s.u_target_y[o] >> FP_SHIFT)
        } else {
            (s.u_x[o] >> FP_SHIFT, s.u_y[o] >> FP_SHIFT)
        };
        if s.zone_at_world(ox, oy) == k as i8 || dist_sq_px(ox, oy, sx, sy) <= r_sq {
            return true;
        }
    }
    false
}

fn pick_command_sector(
    s: &SimState,
    team: u8,
    self_u: usize,
    home_sec: usize,
    enemy_home: usize,
    mid_all_owned: bool,
    friendly_near_enemy_home: i32,
) -> Option<usize> {
    let can_push_enemy_home = mid_all_owned || friendly_near_enemy_home > 0;
    let strat_id = resolve_team_strategy(s, team);
    let axis_id = resolve_team_axis(s, team, strat_id);
    let [p0, p1, p2] = axis_sector_order(s, team, home_sec, axis_id);
    let order = [home_sec, p0, p1, p2, enemy_home];

    for &k in &order {
        if k == enemy_home && !can_push_enemy_home { continue; }
        if sector_needs_cv(s, k, team) && !other_cv_assigned_to_sector(s, team, self_u, k) {
            return Some(k);
        }
    }
    for &k in &order {
        if k == enemy_home && !can_push_enemy_home { continue; }
        if sector_needs_cv(s, k, team) {
            return Some(k);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn ai_step_command(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    home_sec: usize,
    enemy_home: usize,
    mid_all_owned: bool,
    friendly_near_enemy_home: i32,
) {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let def = &UNIT_DEFS[s.u_type[i] as usize];

    // Active CV Preservation: pull back if HP < 65% under fire OR any non-air combat enemy closes within 145px!
    // (Never flee from passing recon UAVs or distant scouts outside 145px so CVs hold their capture zones!)
    let close_ground_foe = idx.spotted_enemies.iter().any(|&e| {
        let ed = &UNIT_DEFS[s.u_type[e] as usize];
        !ed.is_air && ed.damage > 0 && dist_sq_px(ux, uy, s.u_x[e] >> FP_SHIFT, s.u_y[e] >> FP_SHIFT) <= 145 * 145
    });
    if (s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 65
        && nearest_from_list(s, &idx.spotted_enemies, ux, uy, 240).is_some())
        || (s.u_state[i] != STATE_GARRISONED && close_ground_foe)
    {
        let (rx, ry) = if s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 65
            && let Some((sup_id, _)) = nearest_from_list(s, &idx.friendly_sup, ux, uy, 1600)
        {
            (s.u_x[sup_id] >> FP_SHIFT, s.u_y[sup_id] >> FP_SHIFT)
        } else {
            ((ux - push_dir * 115).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX), uy)
        };
        let rev = if def.front_armor >= 4 { 2 } else { 0 };
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, rev);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    let is_garrisoned = s.u_state[i] == STATE_GARRISONED;
    if s.u_state[i] != STATE_IDLE && !is_garrisoned { return; }

    let cur_z = s.zone_at_world(ux, uy);
    let mut inside_owned_sec: Option<usize> = None;
    let pick_friendly_bldg_in_zone = |zone_id: i8| -> Option<usize> {
        let z_sec = &s.map_spec().sectors[(zone_id.max(0) as usize).min(NUM_SECTORS - 1)];
        let zcx = z_sec.x_tiles * TILE_PX + 8;
        let mut best: Option<(usize, i32)> = None;
        for &b in &idx.open_bldgs {
            if s.b_active[b] == 0 || s.b_occ_cnt[b] >= s.b_cap[b] { continue; }
            let (bcx, bcy) = s.building_center_px(b);
            if s.zone_at_world(bcx, bcy) != zone_id { continue; }
            let d = isqrt(dist_sq_px(ux, uy, bcx, bcy));
            let side_bonus = if (team == 0 && bcx <= zcx) || (team == 1 && bcx >= zcx) { 900 } else { 0 };
            let sc = side_bonus + (s.b_stories[b] as i32) * 140 - d;
            if best.is_none_or(|(_, bs)| sc > bs) {
                best = Some((b, sc));
            }
        }
        best.map(|(b, _)| b)
    };
    if cur_z >= 0 {
        let k = cur_z as usize;
        // A garrisoned foot CV inside any frontline capture zone (North/Bravo/South) holds its building safely.
        // Only evacuate a garrisoned CV if stuck outside all zones (`cur_z < 0`) OR once rear `home_sec` is already secured!
        if is_garrisoned && k != home_sec { return; }
        if sector_needs_cv(s, k, team) {
            if is_garrisoned { return; }
            if def.can_garrison {
                if let Some(b) = pick_friendly_bldg_in_zone(cur_z) {
                    let cmd = Command::garrison(team, vec![i as u16], b as i16);
                    budget.try_issue(sim, s, &cmd, ux, uy, true);
                    return;
                }
                let cur_tx = (ux / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
                let cur_ty = (uy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
                if !is_ground_cover_tile(s.tile_type[cur_ty * MAP_W + cur_tx])
                    && let Some((cx, cy)) = find_nearest_ground_cover(s, team, i, ux, uy, 9, None, push_dir, cur_z)
                {
                    let cmd = Command::move_units(team, vec![i as u16], cx << FP_SHIFT, cy << FP_SHIFT, 0);
                    budget.try_issue(sim, s, &cmd, ux, uy, false);
                }
            }
            return;
        }
        inside_owned_sec = Some(k);
    }

    let Some(target_sec) = pick_command_sector(
        s, team, i, home_sec, enemy_home, mid_all_owned, friendly_near_enemy_home,
    ) else {
        if is_garrisoned { return; }
        if def.can_garrison
            && let Some(k) = inside_owned_sec
            && let Some(b) = pick_friendly_bldg_in_zone(k as i8)
        {
            let cmd = Command::garrison(team, vec![i as u16], b as i16);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
            return;
        }
        return;
    };

    let nav_mc = unit_nav_move_class(s.u_type[i]);
    let prefer_cover = def.front_armor <= 10 || def.terrain_affinity == AFFINITY_WOODS || def.can_garrison;
    // Garrisonable CVs (`PRAETOR`, `COMMISSAR`, `VEIL`) directly occupy the nearest friendly-side open building inside `target_sec`!
    if def.can_garrison
        && let Some(b) = pick_friendly_bldg_in_zone(target_sec as i8)
    {
        let cmd = Command::garrison(team, vec![i as u16], b as i16);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }
    let back_off = if prefer_cover { 11 } else { 8 };
    let (goal_x, goal_y) = find_passable_sector_point(s, target_sec, nav_mc, push_dir, back_off, prefer_cover);
    // Light/woodland CVs (`FA <= 10`, e.g. Wraith Bike, Justicar, Sovereign) use Move (`0`) into cover instead of Attack-Move (`1`)!
    let mflag = if def.front_armor <= 10 { 0u8 } else { 1u8 };
    let cmd = Command::move_units(team, vec![i as u16], goal_x << FP_SHIFT, goal_y << FP_SHIFT, mflag);
    budget.try_issue(sim, s, &cmd, ux, uy, true);
}

/// Find a road-connected tile inside `team`'s main deploy zone (outside non-home sectors) so heavy armored CVs never spawn trapped in woods!
fn find_road_deploy_slot(s: &SimState, team: u8, home_sec: usize, raw_cx: i32, raw_cy: i32, nav_mc: u8) -> Option<(i32, i32)> {
    let (min_tx, max_tx) = deploy_max_x(team, DEPLOY_MAIN);
    let btx = (raw_cx / TILE_PX).clamp(min_tx + 2, max_tx - 2);
    let bty = (raw_cy / TILE_PX).clamp(6, MAP_H as i32 - 7);
    for r in 0..=18i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if r > 0 && dx.abs() != r && dy.abs() != r { continue; }
                let tx = (btx + dx).clamp(min_tx + 2, max_tx - 2);
                let ty = (bty + dy).clamp(6, MAP_H as i32 - 7);
                let tt = s.tile_type[(ty as usize) * MAP_W + (tx as usize)];
                if tt != TERRAIN_ROAD || !is_tile_passable(nav_mc, tt) { continue; }
                let wx = tx * TILE_PX + 8;
                let wy = ty * TILE_PX + 8;
                let z = s.zone_at_world(wx, wy);
                if z >= 0 && z as usize != home_sec { continue; }
                return Some((wx, wy));
            }
        }
    }
    None
}

/// Find a guaranteed passable waypoint inside `sec_idx` for `nav_mc`.
/// When `prefer_cover` is true (light/woodland/foot CVs: Wraith, Sovereign, Justicar, Veil, Commissar, Praetor),
/// strongly prefers woods/ruin cover over exposed highways!
fn find_passable_sector_point(s: &SimState, sec_idx: usize, nav_mc: u8, push_dir: i32, back_off: i32, prefer_cover: bool) -> (i32, i32) {
    let sec = &s.map_spec().sectors[sec_idx];
    let btx = (sec.x_tiles - push_dir * back_off).clamp(6, MAP_W as i32 - 7);
    let bty = sec.y_tiles.clamp(6, MAP_H as i32 - 7);
    let mut best: Option<(i32, i32, i32)> = None;
    for r in 0..=14i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if r > 0 && dx.abs() != r && dy.abs() != r { continue; }
                let tx = (btx + dx).clamp(6, MAP_W as i32 - 7);
                let ty = (bty + dy).clamp(6, MAP_H as i32 - 7);
                let idx = (ty as usize) * MAP_W + (tx as usize);
                if s.tile_zone[idx] != sec_idx as i8 { continue; }
                let tt = s.tile_type[idx];
                if !is_tile_passable(nav_mc, tt) || tt == TERRAIN_WATER { continue; }
                let friendly_side_bonus = ((sec.x_tiles - tx) * push_dir).clamp(-16, 16) * 5;
                let sc = if prefer_cover {
                    match tt {
                        TERRAIN_DENSE_COVER => 135,
                        TERRAIN_LIGHT_COVER | TERRAIN_RUIN | TERRAIN_WRECK => 120,
                        TERRAIN_OPEN | TERRAIN_PLAZA | TERRAIN_INDUSTRIAL | TERRAIN_TARMAC => 65,
                        TERRAIN_ROAD => 15,
                        _ => 45,
                    }
                } else {
                    match tt {
                        TERRAIN_ROAD if nav_mc != MOVE_INFANTRY => 120,
                        TERRAIN_OPEN | TERRAIN_PLAZA | TERRAIN_INDUSTRIAL | TERRAIN_TARMAC => 95,
                        TERRAIN_LIGHT_COVER | TERRAIN_RUIN => if nav_mc == MOVE_INFANTRY { 115 } else { 70 },
                        TERRAIN_DENSE_COVER => if nav_mc == MOVE_INFANTRY { 125 } else { 20 },
                        _ => 50,
                    }
                } + friendly_side_bonus - r * 6;
                if best.is_none_or(|(_, _, bs)| sc > bs) {
                    best = Some((tx * TILE_PX + 8, ty * TILE_PX + 8, sc));
                }
            }
        }
        if best.is_some() && r >= 5 {
            break;
        }
    }
    best.map(|(x, y, _)| (x, y))
        .unwrap_or((sec.x_tiles * TILE_PX + 8, sec.y_tiles * TILE_PX + 8))
}

fn ai_step_ifv(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
) -> bool {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;

    // Subterranean Mole Drill-APC (`ActionId::Burrow`): burrow under open soil toward flank!
    if s.u_sub_depth[i] == 0
        && s.can_use_action(i, ActionId::Burrow)
        && (s.u_passenger_cnt[i] > 0 || s.u_passenger[i] >= 0)
    {
        let tx = (ux / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
        let ty = (uy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
        if is_burrowable_soil(s.tile_type[ty * MAP_W + tx])
            && let Some((_, ed)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 460)
            && ed >= 190
        {
            let dx = (ux + push_dir * 180).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX);
            let dy = uy.clamp(6 * TILE_PX, WORLD_H_PX - 6 * TILE_PX);
            let dtx = (dx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
            let dty = (dy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
            if is_burrowable_soil(s.tile_type[dty * MAP_W + dtx]) {
                let cmd = Command::action(team, ActionId::Burrow, vec![i as u16], dx << FP_SHIFT, dy << FP_SHIFT, -1, 0);
                if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                    return true;
                }
            }
        }
    }

    if s.u_passenger_cnt[i] > 0 || s.u_passenger[i] >= 0 {
        let tx = ux / TILE_PX;
        let near_contact = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 220).is_some();
        let past_mid = (team == 0 && tx >= (MAP_W as i32 * 3) / 8)
            || (team == 1 && tx <= (MAP_W as i32 * 5) / 8);
        let has_unload_order = (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) != 0;
        if near_contact || s.u_hp[i] < s.u_max_hp[i] || (past_mid && !has_unload_order) {
            let cmd = Command::unload(team, vec![i as u16]);
            budget.try_issue(sim, s, &cmd, ux, uy, true);
        } else if has_unload_order && s.u_state[i] != STATE_IDLE {
            return true;
        }
    }

    if s.can_use_action(i, ActionId::Smoke) {
        let mut need_smoke_pos: Option<(i32, i32)> = None;
        if s.u_stress[i] > 240 || s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 60 {
            need_smoke_pos = Some((ux, uy));
        } else if let Some((hvt, _)) = nearest_from_list(s, &idx.threatened_hvts, ux, uy, 135) {
            need_smoke_pos = Some((s.u_x[hvt] >> FP_SHIFT, s.u_y[hvt] >> FP_SHIFT));
        }
        if let Some((sx, sy)) = need_smoke_pos
            && let Some((eid, _)) = nearest_from_list(s, &idx.spotted_enemies, sx, sy, 320)
        {
            let ex = s.u_x[eid] >> FP_SHIFT;
            let ey = s.u_y[eid] >> FP_SHIFT;
            let mx = sx + ((ex - sx) / 3).clamp(-48, 48);
            let my = sy + ((ey - sy) / 3).clamp(-48, 48);
            let cmd = Command::action(team, ActionId::Smoke, vec![i as u16], mx << FP_SHIFT, my << FP_SHIFT, -1, 0);
            if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                return true;
            }
        }
    }

    if s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 42 {
        if let Some((sup_id, sd)) = nearest_from_list(s, &idx.friendly_sup, ux, uy, 2500) {
            if sd > 70 {
                let cmd = Command::move_units(team, vec![i as u16], s.u_x[sup_id], s.u_y[sup_id], 2);
                if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                    return true;
                }
            }
        } else {
            let rx = (ux - push_dir * 130).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
            let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, uy << FP_SHIFT, 2);
            if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                return true;
            }
        }
    }

    if s.u_target_bldg[i] == BLDG_NONE
        && budget.can_issue(ux, uy, false)
        && let Some(eb) = nearest_enemy_bldg(s, &idx.spotted_enemy_bldgs, ux, uy, 270)
    {
        let cmd = Command::attack_building(team, vec![i as u16], eb);
        if budget.try_issue(sim, s, &cmd, ux, uy, false) {
            return true;
        }
    }
    false
}

fn ai_step_armor(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
) -> bool {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let def = &UNIT_DEFS[s.u_type[i] as usize];
    let hp_pct = (s.u_hp[i] as i32 * 100) / s.u_max_hp[i].max(1) as i32;

    if s.can_use_action(i, ActionId::Smoke)
        && (hp_pct <= 52 || s.u_stress[i] > 420)
        && let Some((eid, _)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 360)
    {
        let ex = s.u_x[eid] >> FP_SHIFT;
        let ey = s.u_y[eid] >> FP_SHIFT;
        let mx = ux + ((ex - ux) / 3).clamp(-48, 48);
        let my = uy + ((ey - uy) / 3).clamp(-48, 48);
        let cmd = Command::action(team, ActionId::Smoke, vec![i as u16], mx << FP_SHIFT, my << FP_SHIFT, -1, 0);
        if budget.try_issue(sim, s, &cmd, ux, uy, true) {
            return true;
        }
    }

    if hp_pct <= 45 || (def.era > 0 && s.u_era[i] == 0 && hp_pct <= 58 && s.u_stress[i] > 350) {
        if let Some((sup_id, sd)) = nearest_from_list(s, &idx.friendly_sup, ux, uy, 2500) {
            if sd > 68 {
                let cmd = Command::move_units(team, vec![i as u16], s.u_x[sup_id], s.u_y[sup_id], 2);
                if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                    return true;
                }
            }
        } else if nearest_from_list(s, &idx.spotted_enemies, ux, uy, 320).is_some() {
            let rx = (ux - push_dir * 140).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
            let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, uy << FP_SHIFT, 2);
            if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                return true;
            }
        }
    }

    if s.u_target_bldg[i] == BLDG_NONE
        && budget.can_issue(ux, uy, false)
        && let Some(eb) = nearest_enemy_bldg(s, &idx.spotted_enemy_bldgs, ux, uy, 350)
    {
        let cmd = Command::attack_building(team, vec![i as u16], eb);
        if budget.try_issue(sim, s, &cmd, ux, uy, false) {
            return true;
        }
    }
    false
}

fn ai_step_sniper(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
) -> bool {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;

    if let Some((eid, ed)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 120) {
        let ex = s.u_x[eid] >> FP_SHIFT;
        let ey = s.u_y[eid] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 110) / ed.max(1) - push_dir * 30).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + ((uy - ey) * 110) / ed.max(1)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 0);
        if budget.try_issue(sim, s, &cmd, ux, uy, true) {
            return true;
        }
    }

    if s.u_state[i] == STATE_IDLE
        && s.u_target_bldg[i] == BLDG_NONE
        && budget.can_issue(ux, uy, false)
    {
        if let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, ux, uy, 360, true) {
            let cmd = Command::garrison(team, vec![i as u16], b);
            if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                return true;
            }
        }
        let cur_tx = (ux / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
        let cur_ty = (uy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
        if !is_ground_cover_tile(s.tile_type[cur_ty * MAP_W + cur_tx])
            && let Some((cx, cy)) = find_nearest_ground_cover(s, team, i, ux, uy, 10, None, push_dir, s.zone_at_world(ux, uy))
        {
            let cmd = Command::move_units(team, vec![i as u16], cx << FP_SHIFT, cy << FP_SHIFT, 0);
            if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                return true;
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn ai_step_jammer(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
    front_cx: i32,
    front_cy: i32,
) -> bool {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let def = &UNIT_DEFS[s.u_type[i] as usize];

    if s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 70 && nearest_from_list(s, &idx.spotted_enemies, ux, uy, 90).is_some() {
        let rx = (ux - push_dir * 100).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, uy << FP_SHIFT, 0);
        if budget.try_issue(sim, s, &cmd, ux, uy, true) {
            return true;
        }
    }

    if s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, false) {
        if def.can_garrison
            && let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, front_cx - push_dir * 40, front_cy, 200, true)
        {
            let cmd = Command::garrison(team, vec![i as u16], b);
            if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                return true;
            }
        }
        let ex = (front_cx - push_dir * 75).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ey = front_cy.clamp(6 * TILE_PX, WORLD_H_PX - 6 * TILE_PX);
        if dist_sq_px(ux, uy, ex, ey) > 68 * 68 {
            let cmd = Command::move_units(team, vec![i as u16], ex << FP_SHIFT, ey << FP_SHIFT, 1);
            if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                return true;
            }
        }
    }
    false
}

fn ai_step_phase(sim: &mut Simulation, s: &mut SimState, idx: &AiIndex, budget: &mut AiBudget, i: usize, team: u8) -> bool {
    let def = &UNIT_DEFS[s.u_type[i] as usize];
    if !s.can_use_action(i, ActionId::Phase) {
        return false;
    }
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    if !budget.can_issue(ux, uy, false) {
        return false;
    }

    let mut best_tgt: Option<(usize, i32)> = None;
    for &j in &idx.spotted_enemies {
        if s.u_active[j] == 0 { continue; }
        let jd = &UNIT_DEFS[s.u_type[j] as usize];
        if jd.is_air { continue; }
        let d = isqrt(dist_sq_px(ux, uy, s.u_x[j] >> FP_SHIFT, s.u_y[j] >> FP_SHIFT));
        if d > def.special_range_px + 30 { continue; }
        let prio = if jd.front_armor >= 10 { 1000 } else if jd.is_command { 850 } else if jd.front_armor > 0 { 700 } else { 300 };
        let score = prio - d;
        if best_tgt.is_none_or(|(_, bs)| score > bs) {
            best_tgt = Some((j, score));
        }
    }

    if let Some((tu, _)) = best_tgt {
        let rear_ang = (s.u_heading[tu] + 128) & 255;
        let bx = ((s.u_x[tu] >> FP_SHIFT) + ((cos_256(rear_ang) as i32 * 36) >> 8)).clamp(2 * TILE_PX, WORLD_W_PX - 2 * TILE_PX);
        let by = ((s.u_y[tu] >> FP_SHIFT) + ((sin_256(rear_ang) as i32 * 36) >> 8)).clamp(2 * TILE_PX, WORLD_H_PX - 2 * TILE_PX);
        let cmd = Command::action(team, ActionId::Phase, vec![i as u16], bx << FP_SHIFT, by << FP_SHIFT, -1, 0);
        return budget.try_issue(sim, s, &cmd, ux, uy, false);
    }
    false
}

fn ai_step_jetpack(
    sim: &mut Simulation,
    s: &mut SimState,
    idx: &AiIndex,
    budget: &mut AiBudget,
    i: usize,
    team: u8,
    push_dir: i32,
) -> bool {
    let def = &UNIT_DEFS[s.u_type[i] as usize];
    if !s.can_use_action(i, ActionId::Jetpack) {
        return false;
    }
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    if !budget.can_issue(ux, uy, false) {
        return false;
    }

    if let Some((tu, d)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, def.special_range_px)
        && d >= 64
        && !UNIT_DEFS[s.u_type[tu] as usize].is_air
    {
        let fx = ((s.u_x[tu] >> FP_SHIFT) + push_dir * 26).clamp(2 * TILE_PX, WORLD_W_PX - 2 * TILE_PX);
        let fy = ((s.u_y[tu] >> FP_SHIFT) + (s.rand_int(3) - 1) * 24).clamp(2 * TILE_PX, WORLD_H_PX - 2 * TILE_PX);
        let cmd = Command::action(team, ActionId::Jetpack, vec![i as u16], fx << FP_SHIFT, fy << FP_SHIFT, -1, 0);
        return budget.try_issue(sim, s, &cmd, ux, uy, false);
    }

    if s.u_state[i] == STATE_IDLE
        && let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, ux + push_dir * 120, uy, 160, true)
    {
        let (bcx, bcy) = s.building_center_px(b as usize);
        if dist_sq_px(ux, uy, bcx, bcy) <= (def.special_range_px as i64) * (def.special_range_px as i64) {
            let cmd = Command::action(team, ActionId::Jetpack, vec![i as u16], bcx << FP_SHIFT, bcy << FP_SHIFT, -1, 0);
            return budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::replay::GameSession;

    #[test]
    fn test_human_fair_ai_apm_cap_and_determinism() {
        let mut sess = GameSession::new_on_map(0x4a1f_0001, 1, 0);
        sess.sim.emit_visual_events = false;
        assert_eq!(sess.state.blue_ai, 0);
        sess.step_live();
        sess.enqueue_command(Command::launch_battle());
        sess.step_live();

        let mut extra = 0;
        for k in 0..8i32 {
            if sess.state.spawn_unit(1, UTYPE_BREACHER, ((170 + (k % 3) * 2) * TILE_PX) << FP_SHIFT, ((90 + k * 8) * TILE_PX) << FP_SHIFT, 1) >= 0 {
                extra += 1;
            }
        }
        assert!(extra >= 6);
        assert!(sess.state.unit_alive >= 30);

        for _ in 0..320 {
            sess.step_live();
            assert!(
                sess.sim.last_ai_cmds_issued[1] <= 3,
                "Red AI exceeded human-fair 3-cmd cap: {}",
                sess.sim.last_ai_cmds_issued[1]
            );
        }
        assert!(
            sess.sim.total_ai_cmds_issued[1] > 0 && sess.sim.total_ai_cmds_issued[1] <= 24,
            "Total Red AI cmds over 320 ticks must be in 1..=24, got {}",
            sess.sim.total_ai_cmds_issued[1]
        );

        let mut clean = GameSession::new_on_map(0x4a1f_0002, 1, 0);
        clean.sim.emit_visual_events = false;
        clean.step_live();
        clean.enqueue_command(Command::launch_battle());
        for _ in 0..320 {
            clean.step_live();
            assert!(clean.sim.last_ai_cmds_issued[1] <= 3);
        }
        assert!(clean.sim.total_ai_cmds_issued[1] > 0 && clean.sim.total_ai_cmds_issued[1] <= 24);
        let ver = clean.verify_determinism();
        assert!(ver.ok, "Human-fair AI must be 100% deterministic!");
        let bin = clean.export_binary_replay();
        let mut reloaded = GameSession::new_on_map(1, 0, 0);
        let (et, _, h, _) = reloaded.load_binary_replay(&bin).expect("decode NOR3/NOR4");
        assert_eq!(et, clean.state.tick);
        assert_eq!(h, clean.state.checksum());
    }
}
