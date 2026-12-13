// ============================================================================
// NEON ORDER (Rust) — Deterministic Obstacle-Aware Tactical Formation Planner
//
// Zero floats, 100% deterministic integer math:
//   - Spreads multi-squad AND sequential same-point orders into clean tactical
//     firing lines / combined-arms echelons perpendicular to approach heading.
//   - Supports 6 oriented formation shapes (AUTO, LINE, WEDGE, COLUMN, SPREAD,
//     and PRESERVE which honors a squad's existing relative formation offsets
//     and rotates them smoothly into any dragged facing angle!).
//   - Supports WARNO pre-battle deployment clamping per unit forward-deploy
//     tier (`DEPLOY_MAIN` 22%, `DEPLOY_RECON` 36%, `DEPLOY_INFILTRATE` 43%).
//   - Automatically wraps formation slots around Buildings, Blast Walls,
//     Canals, Cliffs, and Vehicle Wrecks (never piles squads inside obstacles
//     or onto a single pixel).
// ============================================================================

use crate::engine::maps::deploy_max_x;
use crate::engine::math::*;
use crate::engine::state::SimState;
use crate::engine::types::*;

/// Minimum pixel separation between assigned ground formation slots (wide frontline dispersion!)
const MIN_SLOT_SEP_PX: i32 = 28;
/// Maximum preserved offset radius from squad centroid in `FORM_PRESERVE` (stragglers rejoin cleanly!)
const MAX_PRESERVE_OFFSET_PX: i32 = 180;

/// Tactical rank priority (0 = frontline armor/assault, 1 = fire support, 2 = HQ/supply/air)
#[inline]
fn formation_rank(unit_type: u8) -> u8 {
    match unit_type {
        UTYPE_WALKER | UTYPE_IFV | UTYPE_APC | UTYPE_BREACHER | UTYPE_JETPACK => 0,
        UTYPE_PHASE | UTYPE_SNIPER | UTYPE_JAMMER => 1,
        UTYPE_DRONE | UTYPE_COMMAND | UTYPE_SUPPLY => 2,
        _ => {
            let d = &UNIT_DEFS[(unit_type as usize).min(NUM_UNIT_TYPES - 1)];
            if d.is_command || d.is_supply || d.is_air || (d.traits & TRAIT_INDIRECT_ARTY) != 0 {
                2
            } else if d.tab == TAB_ARM || d.transport_cap > 0 || (d.tab == TAB_INF && d.range_px <= 210 && d.target_domain != TARGET_AIR) {
                0
            } else {
                1
            }
        }
    }
}

/// Fine-grained rank for combined-arms firing lines & dispersed formations
#[inline]
fn line_rank(unit_type: u8) -> u8 {
    match unit_type {
        UTYPE_WALKER => 0,
        UTYPE_IFV | UTYPE_BREACHER | UTYPE_JETPACK => 1,
        UTYPE_APC => 2,
        UTYPE_PHASE | UTYPE_SNIPER | UTYPE_JAMMER => 3,
        UTYPE_COMMAND => 4,
        UTYPE_DRONE | UTYPE_SUPPLY => 5,
        _ => {
            let d = &UNIT_DEFS[(unit_type as usize).min(NUM_UNIT_TYPES - 1)];
            if d.tab == TAB_ARM && d.front_armor >= 10 {
                0
            } else if d.tab == TAB_ARM || (d.transport_cap == 1 && d.front_armor >= 5) || (d.tab == TAB_INF && d.range_px <= 210 && d.target_domain != TARGET_AIR) {
                1
            } else if d.transport_cap > 0 {
                2
            } else if d.is_command {
                4
            } else if d.is_supply || d.is_air || (d.traits & TRAIT_INDIRECT_ARTY) != 0 {
                5
            } else {
                3
            }
        }
    }
}

/// Spearhead rank for armored wedges & road-march columns (heaviest armor at tip/point!)
#[inline]
fn wedge_rank(unit_type: u8) -> u8 {
    match unit_type {
        UTYPE_WALKER => 0,
        UTYPE_IFV => 1,
        UTYPE_APC => 2,
        UTYPE_BREACHER | UTYPE_JETPACK => 3,
        UTYPE_PHASE | UTYPE_SNIPER | UTYPE_JAMMER => 4,
        UTYPE_COMMAND => 5,
        UTYPE_DRONE | UTYPE_SUPPLY => 6,
        _ => {
            let d = &UNIT_DEFS[(unit_type as usize).min(NUM_UNIT_TYPES - 1)];
            if d.tab == TAB_ARM && d.front_armor >= 10 {
                0
            } else if d.tab == TAB_ARM || (d.transport_cap == 1 && d.front_armor >= 5) {
                1
            } else if d.transport_cap > 0 {
                2
            } else if d.tab == TAB_INF && d.range_px <= 210 && d.target_domain != TARGET_AIR {
                3
            } else if d.is_command {
                5
            } else if d.is_supply || d.is_air || (d.traits & TRAIT_INDIRECT_ARTY) != 0 {
                6
            } else {
                4
            }
        }
    }
}

#[inline]
fn tile_walkable_for(move_class: u8, tile_type: u8) -> bool {
    if move_class == MOVE_AIR_DRONE {
        return true;
    }
    let tp = &TERRAIN_PROPS[tile_type as usize];
    match move_class {
        MOVE_INFANTRY => !tp.blocks_inf,
        MOVE_WALKER => !tp.blocks_walker,
        _ => !tp.blocks_veh,
    }
}

#[inline]
fn tile_hugs_building(s: &SimState, tx: i32, ty: i32) -> bool {
    const D: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    for (dx, dy) in D {
        let nx = tx + dx;
        let ny = ty + dy;
        if nx >= 0 && nx < MAP_W as i32 && ny >= 0 && ny < MAP_H as i32 {
            if s.tile_type[(ny as usize) * MAP_W + (nx as usize)] == TERRAIN_BUILDING {
                return true;
            }
        }
    }
    false
}

#[inline]
fn is_far_enough_sq(px: i32, py: i32, claimed: &[(i32, i32)], min_sep_sq: i32) -> bool {
    for &(cx, cy) in claimed {
        let dx = px - cx;
        let dy = py - cy;
        if dx * dx + dy * dy < min_sep_sq {
            return false;
        }
    }
    true
}

/// Symmetric integer rounding division by 256 (zero floor-bias on negative coordinates).
#[inline]
const fn round_div_256(v: i32) -> i32 {
    if v >= 0 {
        (v + 128) / 256
    } else {
        (v - 128) / 256
    }
}

/// Internal obstacle-wrapping slot finder with explicit X-tile bounds `[min_tx, max_tx]`
/// and configurable minimum separation `min_sep_px`.
#[allow(clippy::too_many_arguments)]
fn find_clear_formation_slot_clamped(
    s: &SimState,
    ideal_x_px: i32,
    ideal_y_px: i32,
    goal_elev: u8,
    move_class: u8,
    claimed: &[(i32, i32)],
    prefer_bldg_hug: bool,
    min_tx: i32,
    max_tx: i32,
    min_sep_px: i32,
) -> (i32, i32) {
    let lo_tx = min_tx.clamp(1, MAP_W as i32 - 2);
    let hi_tx = max_tx.clamp(lo_tx, MAP_W as i32 - 2);
    let min_x_px = (lo_tx * TILE_PX + 4).max(TILE_PX + 4);
    let max_x_px = (hi_tx * TILE_PX + 12).min(WORLD_W_PX - TILE_PX - 4);
    let clamped_x = ideal_x_px.clamp(min_x_px, max_x_px);
    let clamped_y = ideal_y_px.clamp(TILE_PX + 4, WORLD_H_PX - TILE_PX - 4);
    let min_sep_sq = min_sep_px * min_sep_px;

    if move_class == MOVE_AIR_DRONE {
        if is_far_enough_sq(clamped_x, clamped_y, claimed, min_sep_sq) {
            return (clamped_x, clamped_y);
        }
    } else {
        let tx = (clamped_x / TILE_PX).clamp(lo_tx, hi_tx) as usize;
        let ty = (clamped_y / TILE_PX).clamp(1, MAP_H as i32 - 2) as usize;
        let idx = ty * MAP_W + tx;
        if tile_walkable_for(move_class, s.tile_type[idx])
            && s.tile_elev[idx] == goal_elev
            && is_far_enough_sq(clamped_x, clamped_y, claimed, min_sep_sq)
        {
            return (clamped_x, clamped_y);
        }
    }

    // Deterministic outward tile search wrapping around buildings, walls, wrecks & existing squads!
    let base_tx = (clamped_x / TILE_PX).clamp(lo_tx, hi_tx);
    let base_ty = (clamped_y / TILE_PX).clamp(1, MAP_H as i32 - 2);
    let mut best_score = i64::MAX;
    let mut best_pt = (clamped_x, clamped_y);
    let mut found_any = false;

    for radius in 0..=14i32 {
        let mut found_in_ring = false;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if radius > 0 && dx.abs() != radius && dy.abs() != radius {
                    continue;
                }
                let tx = base_tx + dx;
                let ty = base_ty + dy;
                if tx < lo_tx || tx > hi_tx || ty < 1 || ty >= MAP_H as i32 - 1 {
                    continue;
                }
                let idx = (ty as usize) * MAP_W + (tx as usize);
                if !tile_walkable_for(move_class, s.tile_type[idx]) {
                    continue;
                }
                let px = tx * TILE_PX + 8;
                let py = ty * TILE_PX + 8;
                if !is_far_enough_sq(px, py, claimed, min_sep_sq) {
                    continue;
                }

                let ddx = (px - clamped_x) as i64;
                let ddy = (py - clamped_y) as i64;
                let mut score = ddx * ddx + ddy * ddy;

                // Keep formation on the same elevation plateau when possible
                let el_diff = (s.tile_elev[idx] as i64 - goal_elev as i64).abs();
                score += el_diff * 900;

                // Tactically hug woods, fortifications & micro-cover instead of parking exposed on highways!
                let tt = s.tile_type[idx];
                if tt == TERRAIN_WATER {
                    score += 800; // Prefer dry bank unless player directly clicked into the river
                } else if matches!(tt, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER | TERRAIN_RUIN | TERRAIN_WRECK) {
                    score -= if move_class == MOVE_INFANTRY { 260 } else { 110 };
                } else if tt == TERRAIN_ROAD && move_class == MOVE_INFANTRY {
                    score += 180; // Keep foot infantry off exposed asphalt!
                }
                if prefer_bldg_hug && tile_hugs_building(s, tx, ty) {
                    score -= 180;
                }

                if score < best_score {
                    best_score = score;
                    best_pt = (px, py);
                    found_in_ring = true;
                    found_any = true;
                }
            }
        }
        // Once we have a clean same-elevation match and searched one extra ring for better hug/corners, stop!
        if found_in_ring && radius >= 2 && best_score < 2200 {
            break;
        }
    }

    // Wide shoreline fallback for giant water bodies (e.g. Twin Arcologies lakes) strictly inside [lo_tx, hi_tx]!
    if !found_any {
        for relax in 0..2 {
            let sep_sq = if relax == 0 { min_sep_sq } else { 0 };
            let mut radius = 16i32;
            while radius <= 48 {
                let mut ring_found = false;
                let mut dy = -radius;
                while dy <= radius {
                    let mut dx = -radius;
                    while dx <= radius {
                        if dx.abs() != radius && dy.abs() != radius {
                            dx += 2;
                            continue;
                        }
                        let tx = base_tx + dx;
                        let ty = base_ty + dy;
                        if tx >= lo_tx && tx <= hi_tx && ty >= 2 && ty < MAP_H as i32 - 2 {
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            if tile_walkable_for(move_class, s.tile_type[idx]) {
                                let px = tx * TILE_PX + 8;
                                let py = ty * TILE_PX + 8;
                                if sep_sq == 0 || is_far_enough_sq(px, py, claimed, sep_sq) {
                                    let ddx = (px - clamped_x) as i64;
                                    let ddy = (py - clamped_y) as i64;
                                    let mut score = ddx * ddx + ddy * ddy;
                                    if s.tile_type[idx] == TERRAIN_WATER {
                                        score += 12_000;
                                    }
                                    if score < best_score {
                                        best_score = score;
                                        best_pt = (px, py);
                                        ring_found = true;
                                        found_any = true;
                                    }
                                }
                            }
                        }
                        dx += 2;
                    }
                    dy += 2;
                }
                if ring_found {
                    break;
                }
                radius += 2;
            }
            if found_any {
                break;
            }
        }
    }

    best_pt
}

/// Find the closest valid walkable tile center near `(ideal_x, ideal_y)` that does not
/// collide with buildings, walls, water, cliffs, wrecks, or any already-claimed slot.
pub fn find_clear_formation_slot(
    s: &SimState,
    ideal_x_px: i32,
    ideal_y_px: i32,
    goal_elev: u8,
    move_class: u8,
    claimed: &[(i32, i32)],
    prefer_bldg_hug: bool,
) -> (i32, i32) {
    find_clear_formation_slot_clamped(
        s,
        ideal_x_px,
        ideal_y_px,
        goal_elev,
        move_class,
        claimed,
        prefer_bldg_hug,
        1,
        MAP_W as i32 - 2,
        MIN_SLOT_SEP_PX,
    )
}

/// Find the closest valid walkable tile center near `(ideal_x_px, ideal_y_px)` strictly inside
/// the team's WARNO deployment belt for `deploy_tier` (`DEPLOY_MAIN`, `DEPLOY_RECON`, `DEPLOY_INFILTRATE`).
pub fn find_clear_deploy_slot(
    s: &SimState,
    team: u8,
    deploy_tier: u8,
    ideal_x_px: i32,
    ideal_y_px: i32,
    move_class: u8,
    claimed: &[(i32, i32)],
) -> (i32, i32) {
    let (min_tx, max_tx) = deploy_max_x(team, deploy_tier);
    let cx = ideal_x_px.clamp(min_tx * TILE_PX + 4, max_tx * TILE_PX + 12);
    let cy = ideal_y_px.clamp(2 * TILE_PX + 4, WORLD_H_PX - 2 * TILE_PX - 4);
    let tx = (cx / TILE_PX).clamp(min_tx, max_tx) as usize;
    let ty = (cy / TILE_PX).clamp(1, MAP_H as i32 - 2) as usize;
    let elev = s.tile_elev[ty * MAP_W + tx];
    find_clear_formation_slot_clamped(
        s,
        cx,
        cy,
        elev,
        move_class,
        claimed,
        false,
        min_tx,
        max_tx,
        MIN_SLOT_SEP_PX,
    )
}

/// Seed `claimed` with nearby friendly ground units (NOT in `moving_ids`) that are idle or
/// already heading toward the same destination cluster, so sequential clicks to the same spot
/// ALSO spread cleanly into formation instead of stacking!
fn collect_nearby_friendly_anchors(
    s: &SimState,
    team: u8,
    moving_ids: &[usize],
    goal_x_px: i32,
    goal_y_px: i32,
    claimed: &mut Vec<(i32, i32)>,
) {
    let cluster_r_sq = 84 * 84;
    for i in 0..MAX_UNITS {
        if s.u_active[i] == 0 || s.u_team[i] != team {
            continue;
        }
        let st = s.u_state[i];
        if st == STATE_EMBARKED || st == STATE_GARRISONED || st == STATE_ROUTED {
            continue;
        }
        if UNIT_DEFS[s.u_type[i] as usize].is_air {
            continue;
        }
        if moving_ids.contains(&i) {
            continue;
        }
        let (ax, ay) = if st == STATE_MOVE || st == STATE_ATTACK_MOVE {
            (s.u_target_x[i] >> FP_SHIFT, s.u_target_y[i] >> FP_SHIFT)
        } else {
            (s.u_x[i] >> FP_SHIFT, s.u_y[i] >> FP_SHIFT)
        };
        let dx = ax - goal_x_px;
        let dy = ay - goal_y_px;
        if dx * dx + dy * dy <= cluster_r_sq {
            claimed.push((ax, ay));
        }
    }
}

/// Seed `claimed` with ALL stationary friendly ground units of `team` outside `moving_ids`
/// (used during `PHASE_DEPLOY` so separately placed squads never overlap inside the belt!).
fn collect_all_friendly_deploy_anchors(
    s: &SimState,
    team: u8,
    moving_ids: &[usize],
    claimed: &mut Vec<(i32, i32)>,
) {
    for i in 0..MAX_UNITS {
        if s.u_active[i] == 0 || s.u_team[i] != team {
            continue;
        }
        let st = s.u_state[i];
        if st == STATE_EMBARKED || st == STATE_GARRISONED || st == STATE_ROUTED {
            continue;
        }
        if UNIT_DEFS[s.u_type[i] as usize].is_air {
            continue;
        }
        if moving_ids.contains(&i) {
            continue;
        }
        claimed.push((s.u_x[i] >> FP_SHIFT, s.u_y[i] >> FP_SHIFT));
    }
}

/// Collect valid active movable unit indices for `team` (deduplicated).
fn filter_movers(s: &SimState, team: u8, unit_ids: &[u16]) -> Vec<usize> {
    let mut movers: Vec<usize> = Vec::with_capacity(unit_ids.len());
    for &uid in unit_ids {
        let i = uid as usize;
        if i >= MAX_UNITS || s.u_active[i] == 0 || s.u_team[i] != team {
            continue;
        }
        let st = s.u_state[i];
        if st == STATE_JUMPING || st == STATE_ROUTED || st == STATE_EMBARKED {
            continue;
        }
        if !movers.contains(&i) {
            movers.push(i);
        }
    }
    movers
}

/// Compute deterministic obstacle-wrapping formation targets `(unit_idx, target_x_fp, target_y_fp)`
/// for a group of squads ordered to `(goal_x_fp, goal_y_fp)`.
pub fn plan_move_formation(
    s: &SimState,
    team: u8,
    unit_ids: &[u16],
    goal_x_fp: i32,
    goal_y_fp: i32,
) -> Vec<(usize, i32, i32)> {
    let mut movers = filter_movers(s, team, unit_ids);
    if movers.is_empty() {
        return Vec::new();
    }

    // Sort deterministically by tactical rank (armor/assault front, support mid, HQ/supply rear) then ID
    movers.sort_unstable_by_key(|&i| (formation_rank(s.u_type[i]), i));

    let goal_x = (goal_x_fp >> FP_SHIFT).clamp(TILE_PX + 4, WORLD_W_PX - TILE_PX - 4);
    let goal_y = (goal_y_fp >> FP_SHIFT).clamp(TILE_PX + 4, WORLD_H_PX - TILE_PX - 4);

    // Determine effective goal elevation (if clicked on a building, use its base elevation!)
    let g_tx = (goal_x / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
    let g_ty = (goal_y / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
    let goal_elev = s.tile_elev[g_ty * MAP_W + g_tx];
    let clicked_bldg = s.tile_type[g_ty * MAP_W + g_tx] == TERRAIN_BUILDING;

    // Group centroid -> approach vector (fx, fy) and perpendicular right vector (rx, ry) in Q8 (-256..256)
    let mut sum_x: i64 = 0;
    let mut sum_y: i64 = 0;
    for &i in &movers {
        sum_x += (s.u_x[i] >> FP_SHIFT) as i64;
        sum_y += (s.u_y[i] >> FP_SHIFT) as i64;
    }
    let cx = (sum_x / movers.len() as i64) as i32;
    let cy = (sum_y / movers.len() as i64) as i32;
    let dx = goal_x - cx;
    let dy = goal_y - cy;
    let heading = if dx * dx + dy * dy >= 16 * 16 {
        atan2_256(dy, dx)
    } else if team == 0 {
        0 // Face East
    } else {
        128 // Face West
    };
    let fx = cos_256(heading) as i32;
    let fy = sin_256(heading) as i32;
    let rx = -fy; // 90 deg right perpendicular
    let ry = fx;

    let mut claimed: Vec<(i32, i32)> = Vec::with_capacity(movers.len() + 16);
    collect_nearby_friendly_anchors(s, team, &movers, goal_x, goal_y, &mut claimed);

    // Tactical formation grid: wide firing line (up to 5 squads per rank), clean 30px lateral / 32px depth
    let n = movers.len() as i32;
    let cols = if n <= 5 { n } else { (isqrt(n as i64) + 1).clamp(3, 6) };
    let rows = (n + cols - 1) / cols;
    let lat_step = 30i32;
    let dep_step = 32i32;

    let mut out = Vec::with_capacity(movers.len());
    for (k, &u) in movers.iter().enumerate() {
        let ki = k as i32;
        let row = ki / cols;
        let col = ki - row * cols;
        let row_cnt = if row == rows - 1 { n - row * cols } else { cols };
        // Center each rank symmetrically around 0 (using *2 to avoid half-pixel skew on even counts)
        let lat_px = ((col * 2 - (row_cnt - 1)) * lat_step) / 2;
        let dep_px = -row * dep_step + ((rows - 1) * dep_step) / 4;

        let ideal_x = goal_x + ((rx * lat_px + fx * dep_px) >> 8);
        let ideal_y = goal_y + ((ry * lat_px + fy * dep_px) >> 8);

        let def = &UNIT_DEFS[s.u_type[u] as usize];
        let (sx, sy) = find_clear_formation_slot(
            s,
            ideal_x,
            ideal_y,
            goal_elev,
            def.move_class,
            &claimed,
            clicked_bldg || movers.len() > 1,
        );
        if !def.is_air {
            claimed.push((sx, sy));
        }
        out.push((u, sx << FP_SHIFT, sy << FP_SHIFT));
    }
    out
}

/// Compute deterministic oriented tactical formation targets `(unit_idx, target_x_fp, target_y_fp)`
/// supporting all 6 formation shapes (`FORM_AUTO`, `FORM_LINE`, `FORM_WEDGE`, `FORM_COLUMN`,
/// `FORM_SPREAD`, `FORM_PRESERVE`) with pure integer trigonometry (zero floats!).
///
/// - If `facing256 < 0`, derives heading from the squad centroid toward `(goal_x_fp, goal_y_fp)`.
/// - In `FORM_PRESERVE`, honors each unit's existing relative offset from the squad centroid
///   (clamped within `180 px` so stragglers rejoin cleanly), rotates smoothly from the group's
///   current mean heading to `facing256` when `facing256 >= 0`, and wraps every slot gracefully
///   around buildings, rivers, walls, and vehicle wrecks!
pub fn plan_oriented_formation(
    s: &SimState,
    team: u8,
    unit_ids: &[u16],
    goal_x_fp: i32,
    goal_y_fp: i32,
    facing256: i16,
    shape: u8,
) -> Vec<(usize, i32, i32)> {
    let mut movers = filter_movers(s, team, unit_ids);
    if movers.is_empty() {
        return Vec::new();
    }

    let goal_x = (goal_x_fp >> FP_SHIFT).clamp(TILE_PX + 4, WORLD_W_PX - TILE_PX - 4);
    let goal_y = (goal_y_fp >> FP_SHIFT).clamp(TILE_PX + 4, WORLD_H_PX - TILE_PX - 4);
    let g_tx = (goal_x / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
    let g_ty = (goal_y / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
    let goal_elev = s.tile_elev[g_ty * MAP_W + g_tx];
    let clicked_bldg = s.tile_type[g_ty * MAP_W + g_tx] == TERRAIN_BUILDING;

    // Group centroid (pure integer)
    let mut sum_x: i64 = 0;
    let mut sum_y: i64 = 0;
    for &i in &movers {
        sum_x += (s.u_x[i] >> FP_SHIFT) as i64;
        sum_y += (s.u_y[i] >> FP_SHIFT) as i64;
    }
    let cx = (sum_x / movers.len() as i64) as i32;
    let cy = (sum_y / movers.len() as i64) as i32;

    // Target facing angle: explicit dragged facing if `facing256 >= 0`, else centroid -> goal
    let heading: i16 = if facing256 >= 0 {
        facing256 & 255
    } else {
        let dx = goal_x - cx;
        let dy = goal_y - cy;
        if dx * dx + dy * dy >= 16 * 16 {
            atan2_256(dy, dx)
        } else if team == 0 {
            0
        } else {
            128
        }
    };
    let fx = cos_256(heading) as i32;
    let fy = sin_256(heading) as i32;
    let rx = -fy;
    let ry = fx;

    let mut claimed: Vec<(i32, i32)> = Vec::with_capacity(movers.len() + 16);
    collect_nearby_friendly_anchors(s, team, &movers, goal_x, goal_y, &mut claimed);

    // Check whether FORM_PRESERVE actually has meaningful spread (if all units are stacked on
    // the exact same pixel, fall back cleanly to FORM_LINE so they separate properly).
    let effective_shape = if shape == FORM_PRESERVE && movers.len() > 1 {
        let mut max_off_sq: i64 = 0;
        for &u in &movers {
            let ox = ((s.u_x[u] >> FP_SHIFT) - cx) as i64;
            let oy = ((s.u_y[u] >> FP_SHIFT) - cy) as i64;
            let d2 = ox * ox + oy * oy;
            if d2 > max_off_sq {
                max_off_sq = d2;
            }
        }
        if max_off_sq < 10 * 10 {
            FORM_LINE
        } else {
            FORM_PRESERVE
        }
    } else {
        shape
    };

    // Deterministic rank ordering appropriate to the chosen formation shape
    match effective_shape {
        FORM_WEDGE | FORM_COLUMN => {
            movers.sort_unstable_by_key(|&i| (wedge_rank(s.u_type[i]), i));
        }
        FORM_PRESERVE => {
            movers.sort_unstable_by_key(|&i| (formation_rank(s.u_type[i]), i));
        }
        _ => {
            movers.sort_unstable_by_key(|&i| (line_rank(s.u_type[i]), i));
        }
    }

    let n = movers.len() as i32;
    let mut out = Vec::with_capacity(movers.len());

    if effective_shape == FORM_PRESERVE {
        // Circular vector mean of current unit headings (immune to 0/255 wrap-around!)
        let mut h_cos_sum: i64 = 0;
        let mut h_sin_sum: i64 = 0;
        for &u in &movers {
            let h = s.u_heading[u] & 255;
            h_cos_sum += cos_256(h) as i64;
            h_sin_sum += sin_256(h) as i64;
        }
        let mean_heading: i16 = if h_cos_sum.abs() + h_sin_sum.abs() >= 32 {
            atan2_256(h_sin_sum as i32, h_cos_sum as i32)
        } else if team == 0 {
            0
        } else {
            128
        };

        // Explicit dragged facing rotates preserved formation smoothly; plain click keeps exact offsets!
        let rot_delta: i16 = if facing256 >= 0 {
            angle_diff_256(mean_heading, heading)
        } else {
            0
        };
        let rc = cos_256(rot_delta) as i32;
        let rs = sin_256(rot_delta) as i32;
        let max_r_sq = (MAX_PRESERVE_OFFSET_PX as i64) * (MAX_PRESERVE_OFFSET_PX as i64);

        for &u in &movers {
            let mut ox = (s.u_x[u] >> FP_SHIFT) - cx;
            let mut oy = (s.u_y[u] >> FP_SHIFT) - cy;
            let d2 = (ox as i64) * (ox as i64) + (oy as i64) * (oy as i64);
            if d2 > max_r_sq {
                let d = isqrt(d2).max(1) as i64;
                ox = ((ox as i64 * MAX_PRESERVE_OFFSET_PX as i64) / d) as i32;
                oy = ((oy as i64 * MAX_PRESERVE_OFFSET_PX as i64) / d) as i32;
            }
            let rot_x = round_div_256(ox * rc - oy * rs);
            let rot_y = round_div_256(ox * rs + oy * rc);
            let ideal_x = goal_x + rot_x;
            let ideal_y = goal_y + rot_y;

            let def = &UNIT_DEFS[s.u_type[u] as usize];
            let (sx, sy) = find_clear_formation_slot(
                s,
                ideal_x,
                ideal_y,
                goal_elev,
                def.move_class,
                &claimed,
                clicked_bldg || movers.len() > 1,
            );
            if !def.is_air {
                claimed.push((sx, sy));
            }
            out.push((u, sx << FP_SHIFT, sy << FP_SHIFT));
        }
        return out;
    }

    // Parametric geometric shapes: AUTO/LINE, WEDGE, COLUMN, SPREAD
    for (k, &u) in movers.iter().enumerate() {
        let ki = k as i32;
        let (lat_px, dep_px) = match effective_shape {
            FORM_WEDGE => {
                // Armored spearhead V pointing along `facing256` (heaviest armor at tip, wings swept back!)
                let dep_bias = ((n / 4) * 26).min(52);
                if ki == 0 {
                    (0, dep_bias)
                } else {
                    let step = (ki + 1) / 2;
                    let sign = if (ki & 1) == 1 { 1 } else { -1 };
                    (sign * step * 28, dep_bias - step * 26)
                }
            }
            FORM_COLUMN => {
                // Road-march convoy column trailing cleanly behind `facing256`
                (0, -ki * 28)
            }
            FORM_SPREAD => {
                // Wide anti-artillery dispersed checkerboard (42 px spacing!)
                let cols = if n <= 4 { n } else { (isqrt(n as i64) + 1).clamp(3, 6) };
                let rows = (n + cols - 1) / cols;
                let row = ki / cols;
                let col = ki - row * cols;
                let row_cnt = if row == rows - 1 { n - row * cols } else { cols };
                let lat_step = 42i32;
                let dep_step = 42i32;
                let checker = if rows > 1 {
                    if (row & 1) == 1 { lat_step / 4 } else { -(lat_step / 4) }
                } else {
                    0
                };
                let lat = ((col * 2 - (row_cnt - 1)) * lat_step) / 2 + checker;
                let dep = ((rows - 1) * dep_step) / 2 - row * dep_step;
                (lat, dep)
            }
            _ => {
                // FORM_AUTO (0) / FORM_LINE (1): combined-arms firing line perpendicular to `facing256`
                let cols = if n <= 6 { n } else { (isqrt(n as i64) + 2).clamp(4, 7) };
                let rows = (n + cols - 1) / cols;
                let row = ki / cols;
                let col = ki - row * cols;
                let row_cnt = if row == rows - 1 { n - row * cols } else { cols };
                let lat_step = 30i32;
                let dep_step = 32i32;
                let lat = ((col * 2 - (row_cnt - 1)) * lat_step) / 2;
                let dep = ((rows - 1) * dep_step) / 2 - row * dep_step;
                (lat, dep)
            }
        };

        let ideal_x = goal_x + round_div_256(rx * lat_px + fx * dep_px);
        let ideal_y = goal_y + round_div_256(ry * lat_px + fy * dep_px);

        let def = &UNIT_DEFS[s.u_type[u] as usize];
        let (sx, sy) = find_clear_formation_slot(
            s,
            ideal_x,
            ideal_y,
            goal_elev,
            def.move_class,
            &claimed,
            clicked_bldg || movers.len() > 1,
        );
        if !def.is_air {
            claimed.push((sx, sy));
        }
        out.push((u, sx << FP_SHIFT, sy << FP_SHIFT));
    }
    out
}

/// Compute WARNO pre-battle deployment formation targets `(unit_idx, target_x_fp, target_y_fp)`:
///   1. Computes ideal oriented formation slots via `plan_oriented_formation`.
///   2. Strictly clamps EACH INDIVIDUAL UNIT inside its own forward deployment belt via
///      `deploy_max_x(team, def.deploy_tier)` (`DEPLOY_MAIN` 22%, `DEPLOY_RECON` 36% for `SNP`/`UAV`,
///      `DEPLOY_INFILTRATE` 43% for `JMP`/`PHS`!).
///   3. Resolves each unit to the nearest clear passable non-overlapping tile strictly inside that belt!
pub fn plan_deploy_formation(
    s: &SimState,
    team: u8,
    unit_ids: &[u16],
    goal_x_fp: i32,
    goal_y_fp: i32,
    facing256: i16,
    shape: u8,
) -> Vec<(usize, i32, i32)> {
    let base_slots = plan_oriented_formation(s, team, unit_ids, goal_x_fp, goal_y_fp, facing256, shape);
    if base_slots.is_empty() {
        return base_slots;
    }

    let moving_ids: Vec<usize> = base_slots.iter().map(|&(u, _, _)| u).collect();
    let mut deploy_claimed: Vec<(i32, i32)> = Vec::with_capacity(base_slots.len() + 32);
    collect_all_friendly_deploy_anchors(s, team, &moving_ids, &mut deploy_claimed);

    let mut out = Vec::with_capacity(base_slots.len());
    for (u, sx_fp, sy_fp) in base_slots {
        let def = &UNIT_DEFS[s.u_type[u] as usize];
        let (min_tx, max_tx) = deploy_max_x(team, def.deploy_tier);
        let min_x_px = min_tx * TILE_PX + 4;
        let max_x_px = max_tx * TILE_PX + 12;

        let ideal_x = (sx_fp >> FP_SHIFT).clamp(min_x_px, max_x_px);
        let ideal_y = (sy_fp >> FP_SHIFT).clamp(2 * TILE_PX + 4, WORLD_H_PX - 2 * TILE_PX - 4);
        let itx = (ideal_x / TILE_PX).clamp(min_tx, max_tx) as usize;
        let ity = (ideal_y / TILE_PX).clamp(1, MAP_H as i32 - 2) as usize;
        let belt_elev = s.tile_elev[ity * MAP_W + itx];

        let (rx, ry) = find_clear_formation_slot_clamped(
            s,
            ideal_x,
            ideal_y,
            belt_elev,
            def.move_class,
            &deploy_claimed,
            false,
            min_tx,
            max_tx,
            MIN_SLOT_SEP_PX,
        );
        if !def.is_air {
            deploy_claimed.push((rx, ry));
        }
        out.push((u, rx << FP_SHIFT, ry << FP_SHIFT));
    }
    out
}

/// Wrap excess foot squads or escort vehicles cleanly around a specific building `b`
/// in a perimeter guard formation!
pub fn plan_building_perimeter_guard(
    s: &SimState,
    team: u8,
    unit_ids: &[usize],
    b: usize,
) -> Vec<(usize, i32, i32)> {
    if unit_ids.is_empty() || b >= MAX_BUILDINGS || s.b_active[b] == 0 {
        return Vec::new();
    }
    let (bcx, bcy) = s.building_center_px(b);
    let bw_px = (s.b_w[b] as i32) * TILE_PX;
    let bh_px = (s.b_h[b] as i32) * TILE_PX;
    let ring_rx = bw_px / 2 + 20;
    let ring_ry = bh_px / 2 + 20;
    let goal_elev = s.building_base_elev(b);

    let mut claimed: Vec<(i32, i32)> = Vec::with_capacity(unit_ids.len() + 12);
    collect_nearby_friendly_anchors(s, team, unit_ids, bcx, bcy, &mut claimed);

    let mut sorted = unit_ids.to_vec();
    sorted.sort_unstable_by_key(|&i| (formation_rank(s.u_type[i]), i));

    let base_ang: i32 = if team == 0 { 0 } else { 128 }; // Face enemy side of building first!
    let n = sorted.len() as i32;
    let mut out = Vec::with_capacity(sorted.len());

    for (k, &u) in sorted.iter().enumerate() {
        // Fan out around the front and flanks of the building first, then rear
        let ki = k as i32;
        let sign = if (ki & 1) == 0 { 1 } else { -1 };
        let step_idx = (ki + 1) / 2;
        let ang_off = sign * ((step_idx * 256) / n.max(4));
        let ang = ((base_ang + ang_off) & 255) as i16;
        let ix = bcx + ((cos_256(ang) as i32 * ring_rx) >> 8);
        let iy = bcy + ((sin_256(ang) as i32 * ring_ry) >> 8);

        let def = &UNIT_DEFS[s.u_type[u] as usize];
        let (sx, sy) = find_clear_formation_slot(s, ix, iy, goal_elev, def.move_class, &claimed, true);
        if !def.is_air {
            claimed.push((sx, sy));
        }
        out.push((u, sx << FP_SHIFT, sy << FP_SHIFT));
    }
    out
}
