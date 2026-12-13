// ============================================================================
// NEON ORDER (Rust) — Deterministic Role-Based Combined-Arms Tactical AI
//
// Zero floats, O(N) pre-indexed census (microseconds even at 350+ units!),
// 100% deterministic integer math (GGPO Rollback & Replay Safe!).
// Authentic WARNO doctrine for all 11 archetypes + Pre-Battle Deploy Setup:
//   - Pre-Battle Deploy AI (`run_deploy_phase_ai`):
//       * Spends up to ~65% of starting deploy REQ on a map-tailored combined-
//         arms battlegroup (APC + Breacher, Recon Sniper/Drone, Heavy Walker).
//       * Forward-deploys Recon Snipers into highest-story (3F/2F) buildings /
//         elevated overlooks inside the 36% Recon belt, and places UAVs &
//         JMP/PHS infiltrators along asymmetric flanking seams (up to 43%!).
//       * Boards infantry into APC/IFV transports and queues opening
//         `CMD_UNLOAD_AT` highway rushes to contested sector towns/buildings!
//       * Arranges Walkers, CVs, ECM & SUP into staggered 3-lane main screens.
//   - Live Battle AI (`run_team_ai`):
//       * SUP : Active frontline logistics — repairs/rearms allies, restocks!
//       * CMD : Captures & holds Home + Bravo (+2) + flanks from cover!
//       * UAV : High-optics air recon screening; kites enemy ECM AA flak!
//       * SNP : Hunts tallest 3F/2F overwatch towers; kites & auto-evacuates!
//       * MCH : Heavy spearhead — demolishes enemy buildings, reverse retreats!
//       * IFV : Mechanized fire-support carrier — dismounts & pops smoke!
//       * APC : Dedicated 2-squad troop carrier — delivers Breachers to towns,
//               unloads on contact, retreats from heavy Striders & shuttles!
//       * BRC : Urban assault — garrisons contested buildings, pushes mid!
//       * JMP : Vertical shock flanker — vaults walls/cliffs or roof-drops!
//       * PHS : Stealth armor assassin — blinks behind heavy rear armor (R3)!
//       * ECM : Mobile AA & Jamming umbrella escorting ~75px behind front!
// ============================================================================

use crate::engine::formation::find_clear_deploy_slot;
use crate::engine::maps::deploy_max_x;
use crate::engine::math::*;
use crate::engine::sim::Simulation;
use crate::engine::state::SimState;
use crate::engine::types::*;

struct AiIndex {
    spotted_enemies: Vec<usize>,
    spotted_heavy_armor: Vec<usize>,
    spotted_aa: Vec<usize>,
    friendly_sup: Vec<usize>,
    needy_allies: Vec<(usize, i32)>, // (unit_idx, raw_need_score)
    threatened_hvts: Vec<usize>,     // friendly Walkers/CVs needing smoke cover
    spotted_enemy_bldgs: Vec<usize>,
    open_bldgs: Vec<usize>,          // healthy unoccupied or friendly-owned non-full buildings
}

/// Deterministic asymmetric WARNO pre-battle deployment & opening-order planner.
/// Runs ONCE per team during `PHASE_DEPLOY` (guarded by `s.deploy_ai_done` bit `1 << team`).
pub fn run_deploy_phase_ai(sim: &mut Simulation, s: &mut SimState, team: u8) {
    if s.phase != PHASE_DEPLOY {
        return;
    }
    let t_idx = (team as usize) & 1;
    let bit = 1i32 << t_idx;
    if (s.deploy_ai_done & bit) != 0 {
        return;
    }
    s.deploy_ai_done |= bit;

    let push_dir: i32 = if team == 0 { 1 } else { -1 };
    let face_enemy: i16 = if team == 0 { 0 } else { 128 };
    let spec = s.map_spec();
    let sectors = spec.sectors;
    let entries = if team == 0 { spec.blue_entry } else { spec.red_entry };
    let home_sec = if team == 0 { 0usize } else { 4usize };

    let (main_min_tx, main_max_tx) = deploy_max_x(team, DEPLOY_MAIN);
    let (recon_min_tx, recon_max_tx) = deploy_max_x(team, DEPLOY_RECON);
    let (infil_min_tx, infil_max_tx) = deploy_max_x(team, DEPLOY_INFILTRATE);

    let main_front_tx = if team == 0 { main_max_tx - 4 } else { main_min_tx + 4 };
    let main_mid_tx = (main_min_tx + main_max_tx) / 2;
    let recon_front_tx = if team == 0 { recon_max_tx - 3 } else { recon_min_tx + 3 };
    let infil_front_tx = if team == 0 { infil_max_tx - 3 } else { infil_min_tx + 3 };

    // ------------------------------------------------------------------------
    // 1. Spend up to ~65% of starting deploy REQ on a map-tailored force mix!
    // ------------------------------------------------------------------------
    let start_req = s.req[t_idx];
    let min_reserve = (start_req * 35) / 100;
    let shopping_list: [u8; 7] = match (s.map_id as usize) % NUM_MAPS {
        // Map 0 (Fulda Sprawl): Urban riverbend + ridge + Blackwood timber
        0 => [UTYPE_APC, UTYPE_BREACHER, UTYPE_BREACHER, UTYPE_SNIPER, UTYPE_WALKER, UTYPE_DRONE, UTYPE_JAMMER],
        // Map 1 (Twin Arcologies): Two lakes + high ridge + diagonal autobahn
        1 => [UTYPE_APC, UTYPE_BREACHER, UTYPE_SNIPER, UTYPE_DRONE, UTYPE_WALKER, UTYPE_JETPACK, UTYPE_BREACHER],
        // Map 2 (Blackout Airfield): Long-range tarmac duel + canyon flank
        _ => [UTYPE_APC, UTYPE_BREACHER, UTYPE_SNIPER, UTYPE_WALKER, UTYPE_PHASE, UTYPE_DRONE, UTYPE_JAMMER],
    };

    let fac = &FACTIONS[t_idx];
    for (k, &pick) in shopping_list.iter().enumerate() {
        if s.unit_alive >= (MAX_UNITS as i32) - 8 {
            break;
        }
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
        let ideal_ty = entries[k % 3].1;
        let (sx, sy) = find_clear_deploy_slot(
            s,
            team,
            def.deploy_tier,
            ideal_tx * TILE_PX + 8,
            ideal_ty * TILE_PX + 8,
            def.move_class,
            &[],
        );
        let cmd = Command::spawn(team, pick, sx << FP_SHIFT, sy << FP_SHIFT);
        sim.apply_command(s, &cmd);
    }

    // ------------------------------------------------------------------------
    // 2. Inventory active team units by tactical role
    // ------------------------------------------------------------------------
    let mut snipers: Vec<usize> = Vec::new();
    let mut drones: Vec<usize> = Vec::new();
    let mut infiltrators: Vec<usize> = Vec::new();
    let mut apcs: Vec<usize> = Vec::new();
    let mut ifvs: Vec<usize> = Vec::new();
    let mut breachers: Vec<usize> = Vec::new();
    let mut commands: Vec<usize> = Vec::new();
    let mut supplies: Vec<usize> = Vec::new();
    let mut walkers: Vec<usize> = Vec::new();
    let mut jammers: Vec<usize> = Vec::new();

    for i in 0..MAX_UNITS {
        if s.u_active[i] == 0 || s.u_team[i] != team {
            continue;
        }
        if s.u_state[i] == STATE_EMBARKED || s.u_state[i] == STATE_ROUTED {
            continue;
        }
        match s.u_type[i] {
            UTYPE_SNIPER => snipers.push(i),
            UTYPE_DRONE => drones.push(i),
            UTYPE_JETPACK | UTYPE_PHASE => infiltrators.push(i),
            UTYPE_APC => apcs.push(i),
            UTYPE_IFV => ifvs.push(i),
            UTYPE_BREACHER => breachers.push(i),
            UTYPE_COMMAND => commands.push(i),
            UTYPE_SUPPLY => supplies.push(i),
            UTYPE_WALKER => walkers.push(i),
            UTYPE_JAMMER => jammers.push(i),
            _ => {}
        }
    }

    let nb = (s.bldg_count as usize).min(MAX_BUILDINGS);

    // ------------------------------------------------------------------------
    // 3. Forward-Deploy Recon (36% Belt: SNP in 3F/2F towers + UAV scouts)
    //    and Deep Infiltrators (43% Belt: JMP/PHS on asymmetric flank seams!)
    // ------------------------------------------------------------------------
    let mut used_recon_bldgs: Vec<usize> = Vec::new();
    let recon_lanes = [sectors[1].y_tiles, sectors[2].y_tiles, sectors[3].y_tiles];
    for (k, &u) in snipers.iter().enumerate() {
        let lane_y = recon_lanes[k % 3] * TILE_PX;
        let mut best_b: Option<(usize, i32)> = None;
        for b in 0..nb {
            if s.b_active[b] == 0 || s.b_occ_cnt[b] >= s.b_cap[b] {
                continue;
            }
            if s.b_team[b] != -1 && s.b_team[b] != team as i8 {
                continue;
            }
            if used_recon_bldgs.contains(&b) {
                continue;
            }
            let bx0 = s.b_x[b] as i32;
            let bx1 = bx0 + s.b_w[b] as i32 - 1;
            if bx0 < recon_min_tx || bx1 > recon_max_tx {
                continue;
            }
            let (bcx, bcy) = s.building_center_px(b);
            let btx = bcx / TILE_PX;
            let fwd_depth = if team == 0 { btx } else { MAP_W as i32 - 1 - btx };
            // Strongly prefer buildings in the 22%..36% forward recon band + tallest 3F/2F towers + ridges!
            let fwd_band = if fwd_depth >= 54 { 3600 } else { 0 };
            let stories = s.b_stories[b] as i32;
            let elev = s.building_base_elev(b) as i32;
            let score = fwd_band + stories * 2600 + elev * 1900 + fwd_depth * 65 - (bcy - lane_y).abs() * 3;
            if best_b.map_or(true, |(_, bs)| score > bs) {
                best_b = Some((b, score));
            }
        }

        if let Some((b, _)) = best_b {
            // Approach from our friendly side so perimeter tile is strictly inside the Recon belt!
            let ref_x_fp = (main_mid_tx * TILE_PX) << FP_SHIFT;
            let (_, bcy) = s.building_center_px(b);
            let (px_fp, py_fp) = s.nearest_building_perimeter_fp(b, ref_x_fp, bcy << FP_SHIFT, MOVE_INFANTRY);
            let place = Command::deploy_place(team, vec![u as u16], px_fp, py_fp, face_enemy, FORM_LINE);
            sim.apply_command(s, &place);
            let gar = Command::garrison(team, vec![u as u16], b as i16);
            sim.apply_command(s, &gar);
            used_recon_bldgs.push(b);
        } else {
            // Fallback: elevated woodland/ridge overlook near forward edge of 36% Recon belt
            let (otx, oty) = find_best_forward_overlook(
                s,
                team,
                if team == 0 { 66 } else { recon_min_tx + 1 },
                if team == 0 { recon_max_tx - 1 } else { 173 },
                recon_lanes[k % 3],
            );
            let place = Command::deploy_place(
                team,
                vec![u as u16],
                (otx * TILE_PX + 8) << FP_SHIFT,
                (oty * TILE_PX + 8) << FP_SHIFT,
                face_enemy,
                FORM_LINE,
            );
            sim.apply_command(s, &place);
        }
    }

    // Forward-deploy UAV Recon Drones along the 36% seam & queue opening recon patrol!
    let drone_lanes = [sectors[2].y_tiles, sectors[1].y_tiles, sectors[3].y_tiles];
    for (k, &u) in drones.iter().enumerate() {
        let dy = (drone_lanes[k % 3] * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        let dx = recon_front_tx * TILE_PX + 8;
        let place = Command::deploy_place(team, vec![u as u16], dx << FP_SHIFT, dy << FP_SHIFT, face_enemy, FORM_LINE);
        sim.apply_command(s, &place);
        let patrol_x = (dx + push_dir * 16 * TILE_PX).clamp(16 * TILE_PX, WORLD_W_PX - 16 * TILE_PX);
        let mv = Command::move_units(team, vec![u as u16], patrol_x << FP_SHIFT, dy << FP_SHIFT, 0);
        sim.apply_command(s, &mv);
    }

    // Deep-deploy JMP/PHS Infiltrators right up to the 43% infiltration seam on asymmetric ridges/woods!
    let infil_band_lo = if team == 0 { 88.max(infil_min_tx) } else { infil_min_tx + 1 };
    let infil_band_hi = if team == 0 { infil_max_tx - 1 } else { 151.min(infil_max_tx) };
    let infil_lanes = [sectors[1].y_tiles, sectors[3].y_tiles, sectors[2].y_tiles];
    let infil_sec_targets = [1usize, 3usize, 2usize];
    for (k, &u) in infiltrators.iter().enumerate() {
        let lane_ty = infil_lanes[k % 3];
        let (otx, oty) = find_best_forward_overlook(s, team, infil_band_lo, infil_band_hi, lane_ty);
        let place = Command::deploy_place(
            team,
            vec![u as u16],
            (otx * TILE_PX + 8) << FP_SHIFT,
            (oty * TILE_PX + 8) << FP_SHIFT,
            face_enemy,
            FORM_LINE,
        );
        sim.apply_command(s, &place);

        // Queue opening flank advance toward the corresponding asymmetric flank sector!
        let sec = &sectors[infil_sec_targets[k % 3]];
        let fx = ((sec.x_tiles - push_dir * 6) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
        let fy = (sec.y_tiles * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        let mv = Command::move_units(team, vec![u as u16], fx << FP_SHIFT, fy << FP_SHIFT, 1);
        sim.apply_command(s, &mv);
    }

    // ------------------------------------------------------------------------
    // 4. Stage APC/IFV Transports, Embark Breachers, and Queue CMD_UNLOAD_AT!
    // ------------------------------------------------------------------------
    let mut transports: Vec<usize> = Vec::with_capacity(apcs.len() + ifvs.len());
    // Load 2x-capacity dedicated APCs first, then combat IFVs!
    transports.extend_from_slice(&apcs);
    transports.extend_from_slice(&ifvs);

    // Stage transports forward on the 3 highway staging corridors inside the Main Deploy Belt
    let trans_lanes = [1usize, 0usize, 2usize]; // Center Autobahn, North Highway, South Highway
    for (k, &tr) in transports.iter().enumerate() {
        let lane = trans_lanes[k % 3];
        let stx = main_front_tx * TILE_PX + 8;
        let sty = (entries[lane].1 * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        let place = Command::deploy_place(team, vec![tr as u16], stx << FP_SHIFT, sty << FP_SHIFT, face_enemy, FORM_LINE);
        sim.apply_command(s, &place);
    }

    // Board available un-garrisoned Breachers into idle APC/IFV seats
    let mut free_breachers: Vec<usize> = breachers
        .into_iter()
        .filter(|&u| s.u_state[u] != STATE_EMBARKED && s.u_state[u] != STATE_GARRISONED)
        .collect();

    for &tr in &transports {
        let cap = UNIT_DEFS[s.u_type[tr] as usize].transport_cap as usize;
        if cap == 0 {
            continue;
        }
        let mut cur = s.u_passenger_cnt[tr] as usize;
        while cur < cap {
            let Some(inf) = free_breachers.pop() else { break };
            // Place infantry cleanly next to transport inside main belt, then immediately board!
            let place = Command::deploy_place(team, vec![inf as u16], s.u_x[tr], s.u_y[tr], face_enemy, FORM_LINE);
            sim.apply_command(s, &place);
            let load = Command::load(team, vec![inf as u16], tr as i16);
            sim.apply_command(s, &load);
            let after = s.u_passenger_cnt[tr] as usize;
            if after > cur {
                cur = after;
            } else {
                // Failed to board (e.g. unexpected state) — keep inf available for main screen
                free_breachers.push(inf);
                break;
            }
        }
    }

    // Queue opening `Command::unload_at` highway rush orders for every loaded transport!
    let mut empty_transports: Vec<usize> = Vec::new();
    let mut used_drop_bldgs: Vec<usize> = Vec::new();
    let drop_sectors = [2usize, 1usize, 3usize]; // Bravo (+2) first, then North & South!
    let mut loaded_idx = 0usize;

    for &tr in &transports {
        if s.u_passenger_cnt[tr] == 0 {
            empty_transports.push(tr);
            continue;
        }
        let sec_idx = drop_sectors[loaded_idx % 3];
        loaded_idx += 1;
        let sec = &sectors[sec_idx];
        let sx = sec.x_tiles * TILE_PX + 8;
        let sy = sec.y_tiles * TILE_PX + 8;

        // Pick best unoccupied standing town/urban building inside or adjacent to target sector!
        let mut best_drop_b: Option<(usize, i32)> = None;
        for b in 0..nb {
            if s.b_active[b] == 0 || s.b_occ_cnt[b] >= s.b_cap[b] {
                continue;
            }
            if s.b_team[b] != -1 && s.b_team[b] != team as i8 {
                continue;
            }
            if used_drop_bldgs.contains(&b) {
                continue;
            }
            let (bcx, bcy) = s.building_center_px(b);
            let d2 = dist_sq_px(bcx, bcy, sx, sy);
            if d2 > (22 * TILE_PX as i64) * (22 * TILE_PX as i64) {
                continue;
            }
            // Prefer taller buildings on our approach side of the contested town!
            let approach_bonus = if (team == 0 && bcx <= sx) || (team == 1 && bcx >= sx) { 600 } else { 0 };
            let score = (s.b_stories[b] as i32) * 1800 + approach_bonus - (isqrt(d2) * 8);
            if best_drop_b.map_or(true, |(_, bs)| score > bs) {
                best_drop_b = Some((b, score));
            }
        }

        if let Some((b, _)) = best_drop_b {
            let (bcx, bcy) = s.building_center_px(b);
            let cmd = Command::unload_at(team, vec![tr as u16], bcx << FP_SHIFT, bcy << FP_SHIFT, b as i16);
            sim.apply_command(s, &cmd);
            used_drop_bldgs.push(b);
        } else {
            let dx = ((sec.x_tiles - push_dir * 4) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
            let dy = (sec.y_tiles * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
            let cmd = Command::unload_at(team, vec![tr as u16], dx << FP_SHIFT, dy << FP_SHIFT, -1);
            sim.apply_command(s, &cmd);
        }
    }

    // ------------------------------------------------------------------------
    // 5. Position Main Line Combined-Arms Screens Across All 3 Asymmetric Lanes!
    // ------------------------------------------------------------------------
    // 5A. Home Command Vehicle -> garrison inside Home sector building if available, else center of Home!
    if let Some(&home_cv) = commands.first() {
        let hsec = &sectors[home_sec];
        let hx = hsec.x_tiles * TILE_PX + 8;
        let hy = hsec.y_tiles * TILE_PX + 8;
        let hr_sq = ((hsec.radius_tiles - 2).max(4) * TILE_PX) as i64;
        let hr_sq = hr_sq * hr_sq;
        let mut home_b: Option<(usize, i32)> = None;
        for b in 0..nb {
            if s.b_active[b] == 0 || s.b_occ_cnt[b] >= s.b_cap[b] {
                continue;
            }
            if s.b_team[b] != -1 && s.b_team[b] != team as i8 {
                continue;
            }
            let bx0 = s.b_x[b] as i32;
            let bx1 = bx0 + s.b_w[b] as i32 - 1;
            if bx0 < main_min_tx || bx1 > main_max_tx {
                continue;
            }
            let (bcx, bcy) = s.building_center_px(b);
            let d2 = dist_sq_px(bcx, bcy, hx, hy);
            if d2 <= hr_sq {
                let score = (s.b_stories[b] as i32) * 1000 - isqrt(d2) * 5;
                if home_b.map_or(true, |(_, bs)| score > bs) {
                    home_b = Some((b, score));
                }
            }
        }
        if let Some((b, _)) = home_b {
            let (px_fp, py_fp) = s.nearest_building_perimeter_fp(b, hx << FP_SHIFT, hy << FP_SHIFT, MOVE_INFANTRY);
            sim.apply_command(s, &Command::deploy_place(team, vec![home_cv as u16], px_fp, py_fp, face_enemy, FORM_LINE));
            sim.apply_command(s, &Command::garrison(team, vec![home_cv as u16], b as i16));
        } else {
            sim.apply_command(s, &Command::deploy_place(team, vec![home_cv as u16], hx << FP_SHIFT, hy << FP_SHIFT, face_enemy, FORM_LINE));
        }
    }

    // 5B. Forward Assault CVs -> staged just behind center spearhead with opening capture order toward Bravo!
    for (k, &cv) in commands.iter().skip(1).enumerate() {
        let lane = if k == 0 { 1 } else if k % 2 == 1 { 0 } else { 2 };
        let cx_px = (main_front_tx - push_dir * 6) * TILE_PX + 8;
        let cy_px = entries[lane].1 * TILE_PX + 8;
        sim.apply_command(s, &Command::deploy_place(team, vec![cv as u16], cx_px << FP_SHIFT, cy_px << FP_SHIFT, face_enemy, FORM_LINE));
        let tgt_sec = match lane {
            1 => 2,
            0 => 1,
            _ => 3,
        };
        let sec = &sectors[tgt_sec];
        let gx = ((sec.x_tiles - push_dir * 4) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
        let gy = (sec.y_tiles * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        sim.apply_command(s, &Command::move_units(team, vec![cv as u16], gx << FP_SHIFT, gy << FP_SHIFT, 1));
    }

    // 5C. Supply Rigs -> safely staged in rear logistics corridor inside Main Deploy Belt
    if !supplies.is_empty() {
        let sup_ids: Vec<u16> = supplies.iter().map(|&u| u as u16).collect();
        let sup_x = (main_mid_tx * TILE_PX + 8) << FP_SHIFT;
        let sup_y = (sectors[home_sec].y_tiles * TILE_PX + 8) << FP_SHIFT;
        sim.apply_command(s, &Command::deploy_place(team, sup_ids, sup_x, sup_y, face_enemy, FORM_LINE));
    }

    // 5D. Stagger remaining Walkers, Jammers, un-embarked Breachers & empty transports across all 3 lanes!
    let mut lane_groups: [Vec<u16>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let mut rr = 0usize;
    let lane_cycle = [1usize, 0usize, 2usize]; // Center Bravo +2 weighted first, then North, then South

    // Distribute Walkers across Center + Flanks
    for &w in &walkers {
        lane_groups[lane_cycle[rr % 3]].push(w as u16);
        rr += 1;
    }
    // Place first ECM Jammer in Center umbrella, remaining on flanks
    for (k, &j) in jammers.iter().enumerate() {
        lane_groups[lane_cycle[k % 3]].push(j as u16);
    }
    // Distribute remaining foot Breachers & empty escort vehicles across lanes
    for &u in free_breachers.iter().chain(empty_transports.iter()) {
        lane_groups[lane_cycle[rr % 3]].push(u as u16);
        rr += 1;
    }

    let lane_target_sec = [1usize, 2usize, 3usize]; // lane 0->North, lane 1->Bravo, lane 2->South
    for lane_idx in 0..3 {
        if lane_groups[lane_idx].is_empty() {
            continue;
        }
        let shape = if lane_idx == 1 { FORM_WEDGE } else { FORM_LINE };
        let anchor_tx = if lane_idx == 1 { main_front_tx } else { main_front_tx - push_dir * 3 };
        let anchor_ty = entries[lane_idx].1;
        let place = Command::deploy_place(
            team,
            lane_groups[lane_idx].clone(),
            (anchor_tx * TILE_PX + 8) << FP_SHIFT,
            (anchor_ty * TILE_PX + 8) << FP_SHIFT,
            face_enemy,
            shape,
        );
        sim.apply_command(s, &place);

        // Queue cohesive opening formation advance toward each lane's contested sector!
        let sec = &sectors[lane_target_sec[lane_idx]];
        let gx = ((sec.x_tiles - push_dir * 5) * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
        let gy = (sec.y_tiles * TILE_PX + 8).clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        let move_flags = 1u8 | ((shape & 7) << 2); // Attack-Move honoring formation shape!
        let opener = Command::move_formation(
            team,
            lane_groups[lane_idx].clone(),
            gx << FP_SHIFT,
            gy << FP_SHIFT,
            face_enemy,
            move_flags,
        );
        sim.apply_command(s, &opener);
    }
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
/// - In `human_fair` mode (`team == 1 && s.blue_ai == 0`):
///     * Hard-capped at 3 commands per 40-tick (2.0s) cycle (= 90 peak APM / ~45-65 EPM).
///     * Virtual camera focus window (`radius = 680 px`, ~1 screen); outside focus at most
///       1 urgent off-focus alert token is permitted (CV/base defense/crumbling building).
/// - In AI-vs-AI mode (`!human_fair`): uncapped so demos & `test_12`/`test_22` stay crisp!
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
    fn new(human_fair: bool, focus_x: i32, focus_y: i32) -> Self {
        if human_fair {
            Self {
                human_fair: true,
                remaining: 3,
                off_focus_remaining: 1,
                issued: 0,
                focus_x,
                focus_y,
                focus_r_sq: 680 * 680,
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

/// Deterministic target sector chooser for idle combat squads.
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
    if home_under_threat {
        home_sec
    } else if mid_all_owned && s.sec_owner[enemy_home] != team_i {
        enemy_home
    } else if owned_cnt >= 3 && s.sec_owner[enemy_home] != team_i {
        let rem_flank = if s.sec_owner[2] != team_i {
            Some(2)
        } else if s.sec_owner[1] != team_i {
            Some(1)
        } else if s.sec_owner[3] != team_i {
            Some(3)
        } else {
            None
        };
        match rem_flank {
            Some(flank) if (i & 1) == 0 => flank,
            _ => enemy_home,
        }
    } else {
        match ut {
            UTYPE_SNIPER | UTYPE_JETPACK => {
                if s.sec_owner[1] != team_i { 1 }
                else if s.sec_owner[3] != team_i { 3 }
                else if s.sec_owner[2] != team_i { 2 }
                else { enemy_home }
            }
            UTYPE_WALKER | UTYPE_IFV => {
                if s.sec_owner[2] != team_i && s.rand_int(3) < 2 { 2 }
                else if s.sec_owner[3] != team_i { 3 }
                else if s.sec_owner[1] != team_i { 1 }
                else { enemy_home }
            }
            _ => {
                if s.sec_owner[2] != team_i && s.rand_int(2) == 0 { 2 }
                else if s.sec_owner[1] != team_i && s.rand_int(2) == 0 { 1 }
                else if s.sec_owner[3] != team_i { 3 }
                else if s.sec_owner[2] != team_i { 2 }
                else { enemy_home }
            }
        }
    }
}

/// Execute one deterministic tactical decision pass for `team` (0 = Blue, 1 = Red).
pub fn run_team_ai(sim: &mut Simulation, s: &mut SimState, team: u8) {
    let tick = s.tick;
    let human_fair = team == 1 && s.blue_ai == 0;
    if human_fair {
        if tick % 40 != 20 {
            return;
        }
    } else {
        let phase_mod = if team == 0 { 5 } else { 15 };
        if tick % 30 != phase_mod {
            return;
        }
    }

    let t_idx = (team as usize) & 1;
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
    let mut role_cnt = [0i32; UNIT_DEFS.len()];
    let mut active_sup_with_cargo = 0i32;
    let mut enemy_air_spotted = 0i32;
    let mut enemy_armor_spotted = 0i32;
    let mut enemy_bldg_seen = [false; MAX_BUILDINGS];

    let mut idx = AiIndex {
        spotted_enemies: Vec::with_capacity(64),
        spotted_heavy_armor: Vec::with_capacity(24),
        spotted_aa: Vec::with_capacity(16),
        friendly_sup: Vec::with_capacity(8),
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
            role_cnt[ut] += 1;
            if ut == UTYPE_SUPPLY as usize && s.u_ammo[i] > 20 {
                if s.u_ammo[i] > 80 { active_sup_with_cargo += 1; }
                idx.friendly_sup.push(i);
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
                    if (ut == UTYPE_WALKER as usize || ut == UTYPE_COMMAND as usize)
                        && (s.u_stress[i] > 280 || s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 60)
                    {
                        idx.threatened_hvts.push(i);
                    }
                }
                if !def.is_supply && !def.is_air && ut != UTYPE_COMMAND as usize && ut != UTYPE_APC as usize {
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
            if def.front_armor >= 6 { idx.spotted_heavy_armor.push(i); }
            if def.dmg_family == DMG_AA_FLAK || def.alt_dmg_family == DMG_AA_FLAK {
                idx.spotted_aa.push(i);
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

    // Deterministic Virtual Camera Attention Focal Point (rotates across contested/frontline/home hotspots!)
    let cycle = (tick / 40).max(0) as usize;
    let (focus_x, focus_y) = if human_fair {
        if home_under_threat && (cycle & 1) == 0 {
            (hm_x, hm_y)
        } else {
            let mut hotspots = [(0i32, 0i32); 8];
            let mut hs_cnt = 0usize;
            if front_cnt > 0 {
                hotspots[hs_cnt] = (front_cx, front_cy);
                hs_cnt += 1;
            }
            for &k in &[2usize, 1, 3, home_sec, enemy_home] {
                if s.sec_contested[k] != 0 && hs_cnt < 7 {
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

    let mut budget = AiBudget::new(human_fair, focus_x, focus_y);

    // ------------------------------------------------------------------------
    // 2. Smart Combined-Arms Force-Composition Purchasing (costs 1 APM token!)
    // ------------------------------------------------------------------------
    let needy_cnt = idx.needy_allies.len() as i32;
    if !budget.exhausted() && s.req[t_idx] >= 50 && s.unit_alive < 440 && (!is_mission_red || tick > 180) {
        let pick_opt: Option<u8> = if role_cnt[UTYPE_COMMAND as usize] < 2 {
            Some(UTYPE_COMMAND)
        } else if (active_sup_with_cargo == 0 && needy_cnt >= 1) || (role_cnt[UTYPE_SUPPLY as usize] < 2 && needy_cnt >= 4) {
            Some(UTYPE_SUPPLY)
        } else if role_cnt[UTYPE_DRONE as usize] < 1 {
            Some(UTYPE_DRONE)
        } else if role_cnt[UTYPE_JAMMER as usize] < 1 && (enemy_air_spotted > 0 || enemy_armor_spotted >= 2) {
            Some(UTYPE_JAMMER)
        } else if role_cnt[UTYPE_BREACHER as usize] < 3 {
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
            let fac = &FACTIONS[t_idx];
            let cost = if def.move_class == MOVE_INFANTRY { (def.cost * fac.inf_cost_pct) / 100 } else { def.cost };
            if s.req[t_idx] >= cost {
                let (rx, ry) = if pick == UTYPE_SUPPLY || pick == UTYPE_APC {
                    ((front_cx - push_dir * 95).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX), front_cy)
                } else {
                    let sec_idx = match pick {
                        UTYPE_COMMAND => {
                            if sector_needs_cv(s, home_sec, team) { home_sec }
                            else if sector_needs_cv(s, 2, team) { 2 }
                            else if sector_needs_cv(s, 1, team) { 1 }
                            else if sector_needs_cv(s, 3, team) { 3 }
                            else { enemy_home }
                        }
                        _ if home_under_threat => home_sec,
                        _ if mid_all_owned && s.sec_owner[enemy_home] != team_i => enemy_home,
                        UTYPE_SNIPER | UTYPE_JETPACK => {
                            if s.sec_owner[1] != team_i { 1 }
                            else if s.sec_owner[3] != team_i { 3 }
                            else if s.sec_owner[2] != team_i { 2 }
                            else { enemy_home }
                        }
                        UTYPE_WALKER | UTYPE_IFV => {
                            if s.sec_owner[2] != team_i { 2 }
                            else if s.sec_owner[3] != team_i { 3 }
                            else if s.sec_owner[1] != team_i { 1 }
                            else { enemy_home }
                        }
                        _ => {
                            if s.sec_owner[2] != team_i && s.rand_int(2) == 0 { 2 }
                            else if owned_cnt >= 3 && s.sec_owner[enemy_home] != team_i && s.rand_int(2) == 0 { enemy_home }
                            else { 1 + s.rand_int(3) as usize }
                        }
                    };
                    let (tx_t, ty_t) = pick_frontline_spread_target(s, sec_idx, (s.tick as usize).wrapping_add(pick as usize), pick, team, push_dir);
                    (tx_t * TILE_PX + 8, ty_t * TILE_PX + 8)
                };
                let cmd = Command::spawn(team, pick, rx << FP_SHIFT, ry << FP_SHIFT);
                // Macro HUD call-in costs 1 normal command token (does not consume off-focus micro alert)
                budget.try_issue(sim, s, &cmd, budget.focus_x, budget.focus_y, false);
            }
        }
    }

    // ------------------------------------------------------------------------
    // 3. Per-Role Tactical Unit Micro & Doctrine
    //    - In `human_fair` mode:
    //        3P1: Urgent Survival & CV Priority Pass (rotating cursor `start_u`)
    //        3P2: Human Box-Select Group-Move Batching (up to 4 nearby idle squads = 1 APM!)
    //        3P3: Rotating Unit Attention Cursor micro inside camera focus window
    //    - In `!human_fair` (AI-vs-AI): uncapped 0..MAX_UNITS pass!
    // ------------------------------------------------------------------------
    let start_u = if human_fair {
        (cycle * 37) % MAX_UNITS
    } else {
        0
    };
    let mut handled = [false; MAX_UNITS];

    if human_fair && !budget.exhausted() {
        // Pass 3P1: Urgent survival (crumbling buildings, endangered CVs / heavy armor / loaded transports)
        for step in 0..MAX_UNITS {
            if budget.exhausted() { break; }
            let i = (start_u + step) % MAX_UNITS;
            if s.u_active[i] == 0 || s.u_team[i] != team { continue; }
            let st = s.u_state[i];
            if st == STATE_JUMPING || st == STATE_ROUTED || st == STATE_EMBARKED { continue; }
            if is_mission_red && (13..=17).contains(&i) && tick < 200 { continue; }

            let ut = s.u_type[i];
            let ux = s.u_x[i] >> FP_SHIFT;
            let uy = s.u_y[i] >> FP_SHIFT;

            if st == STATE_GARRISONED {
                let gb = s.u_garrison_bldg[i];
                if gb >= 0 && (gb as usize) < MAX_BUILDINGS && s.b_active[gb as usize] != 0 {
                    let b = gb as usize;
                    let hp_pct = (s.b_hp[b] as i32 * 100) / s.b_max_hp[b].max(1) as i32;
                    if hp_pct <= 28 {
                        let cmd = Command::evacuate(team, vec![i as u16]);
                        if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                            handled[i] = true;
                        }
                        continue;
                    }
                    if ut == UTYPE_COMMAND {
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
                            if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                                handled[i] = true;
                            }
                        }
                    }
                }
                continue;
            }

            if ut == UTYPE_COMMAND {
                let prev = budget.issued;
                ai_step_command(sim, s, &idx, &mut budget, i, team, push_dir, home_sec, enemy_home, mid_all_owned, friendly_near_enemy_home);
                if budget.issued > prev {
                    handled[i] = true;
                }
            } else if ut == UTYPE_APC && (s.u_passenger_cnt[i] > 0 || s.u_passenger[i] >= 0) {
                let prev = budget.issued;
                ai_step_apc(sim, s, &idx, &mut budget, i, team, push_dir, home_sec, enemy_home, home_under_threat, front_cx, front_cy, front_cnt);
                if budget.issued > prev {
                    handled[i] = true;
                }
            } else if ut == UTYPE_WALKER {
                let hp_pct = (s.u_hp[i] as i32 * 100) / s.u_max_hp[i].max(1) as i32;
                if hp_pct <= 45 {
                    let prev = budget.issued;
                    ai_step_walker(sim, s, &idx, &mut budget, i, team, push_dir);
                    if budget.issued > prev {
                        handled[i] = true;
                    }
                }
            }
        }

        // Pass 3P2: Human Box-Select Group-Move Batching (batch up to 4 nearby idle combat squads into ONE move!)
        for _batch_try in 0..2 {
            if budget.exhausted() { break; }
            let mut anchor_opt: Option<usize> = None;
            let mut fallback_opt: Option<usize> = None;
            for step in 0..MAX_UNITS {
                let i = (start_u + step) % MAX_UNITS;
                if handled[i] || s.u_active[i] == 0 || s.u_team[i] != team { continue; }
                if s.u_state[i] != STATE_IDLE { continue; }
                if is_mission_red && (13..=17).contains(&i) && tick < 200 { continue; }
                let ut = s.u_type[i];
                if matches!(ut, UTYPE_COMMAND | UTYPE_SUPPLY | UTYPE_APC | UTYPE_DRONE) { continue; }
                let ux = s.u_x[i] >> FP_SHIFT;
                let uy = s.u_y[i] >> FP_SHIFT;
                if budget.in_focus(ux, uy) {
                    anchor_opt = Some(i);
                    break;
                } else if fallback_opt.is_none() && home_under_threat && budget.off_focus_remaining > 0 {
                    fallback_opt = Some(i);
                }
            }
            let Some(anchor) = anchor_opt.or(fallback_opt) else { break };
            let ax = s.u_x[anchor] >> FP_SHIFT;
            let ay = s.u_y[anchor] >> FP_SHIFT;
            let mut group_ids: Vec<u16> = Vec::with_capacity(4);
            group_ids.push(anchor as u16);

            for step in 0..MAX_UNITS {
                if group_ids.len() >= 4 { break; }
                let j = (start_u + step) % MAX_UNITS;
                if j == anchor || handled[j] || s.u_active[j] == 0 || s.u_team[j] != team { continue; }
                if s.u_state[j] != STATE_IDLE { continue; }
                if is_mission_red && (13..=17).contains(&j) && tick < 200 { continue; }
                let ut = s.u_type[j];
                if matches!(ut, UTYPE_COMMAND | UTYPE_SUPPLY | UTYPE_APC | UTYPE_DRONE) { continue; }
                let jx = s.u_x[j] >> FP_SHIFT;
                let jy = s.u_y[j] >> FP_SHIFT;
                if dist_sq_px(ax, ay, jx, jy) <= 320 * 320 {
                    group_ids.push(j as u16);
                }
            }

            if group_ids.len() >= 2 {
                let sec_idx = pick_idle_combat_sector(
                    s, anchor, s.u_type[anchor], team_i, home_sec, enemy_home, owned_cnt, mid_all_owned, home_under_threat,
                );
                let (tx_t, ty_t) = pick_frontline_spread_target(s, sec_idx, anchor, s.u_type[anchor], team, push_dir);
                let cmd = Command::move_units(
                    team,
                    group_ids.clone(),
                    (tx_t * TILE_PX + 8) << FP_SHIFT,
                    (ty_t * TILE_PX + 8) << FP_SHIFT,
                    1,
                );
                if budget.try_issue(sim, s, &cmd, ax, ay, home_under_threat) {
                    for &uid in &group_ids {
                        handled[uid as usize] = true;
                    }
                } else {
                    break;
                }
            } else {
                break;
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
                    // Sticky WARNO capture: once the terrain-shaped Control Area our garrisoned CV is inside
                    // is 100% owned, uncontested & safely held, evacuate to capture remaining Control Areas!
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
                } else if ut != UTYPE_SNIPER {
                    let near_enemy = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 460);
                    let cur_z = s.zone_at_world(ux, uy);
                    // Stay to anchor the Fortification Bonus (+1 VP) inside contested/mid/owned Control Areas!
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

        if ut == UTYPE_SUPPLY {
            ai_step_supply(sim, s, &idx, &mut budget, i, team, push_dir, home_sec, front_cx, front_cy);
            continue;
        }
        if ut == UTYPE_DRONE {
            ai_step_drone(sim, s, &idx, &mut budget, i, team, push_dir, front_lead_x, front_cy, enemy_home, mid_all_owned);
            continue;
        }
        if ut == UTYPE_COMMAND {
            ai_step_command(sim, s, &idx, &mut budget, i, team, push_dir, home_sec, enemy_home, mid_all_owned, friendly_near_enemy_home);
            continue;
        }
        if ut == UTYPE_APC {
            ai_step_apc(sim, s, &idx, &mut budget, i, team, push_dir, home_sec, enemy_home, home_under_threat, front_cx, front_cy, front_cnt);
            continue;
        }
        if ut == UTYPE_IFV && ai_step_ifv(sim, s, &idx, &mut budget, i, team, push_dir) {
            continue;
        }
        if ut == UTYPE_WALKER && ai_step_walker(sim, s, &idx, &mut budget, i, team, push_dir) {
            continue;
        }
        if ut == UTYPE_SNIPER && ai_step_sniper(sim, s, &idx, &mut budget, i, team, push_dir) {
            continue;
        }
        if ut == UTYPE_JAMMER && ai_step_jammer(sim, s, &idx, &mut budget, i, team, push_dir, front_cx, front_cy) {
            continue;
        }
        if ut == UTYPE_PHASE && ai_step_phase(sim, s, &idx, &mut budget, i, team) {
            continue;
        }
        if ut == UTYPE_JETPACK && ai_step_jetpack(sim, s, &idx, &mut budget, i, team, push_dir) {
            continue;
        }

        // Active Frontline Contact Fan-Out (wherever the frontline forms!):
        // Staggered by `(i + tick/8) & 3 == 0` so units cleanly fan off highways into woods/flanks
        // without thrashing flow-field targets every AI cycle!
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
            // Skip if already heading to a short-range off-road fan-out position!
            if dist_to_goal_sq > 140 * 140 || on_road || tgt_on_road {
                let near_enemy_opt = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 330);
                let aoc_here = s.aoc_at_world(ux, uy);
                let near_frontline = near_enemy_opt.is_some()
                    || (aoc_here.abs() <= 140 && (aoc_here != 0 || tick > 140))
                    || (team == 0 && aoc_here < 0)
                    || (team == 1 && aoc_here > 0);
                if near_frontline {
                    // O(1) per-team spatial hash grid crowd check!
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
                    if (on_road && (crowd_cnt >= 1 || near_enemy_opt.is_some())) || crowd_cnt >= 3 {
                        if let Some((fx, fy)) = find_frontline_fanout_pos(s, i, ut, team, push_dir, near_enemy_opt) {
                            let cmd = Command::move_units(team, vec![i as u16], fx << FP_SHIFT, fy << FP_SHIFT, 1);
                            budget.try_issue(sim, s, &cmd, ux, uy, false);
                            continue;
                        }
                    }
                }
            }
        }

        // Idle Urban Assault / Wide Tactical Sector Push & Flanking Encirclement
        if st == STATE_IDLE && budget.can_issue(ux, uy, false) {
            let sec_idx = pick_idle_combat_sector(
                s, i, ut, team_i, home_sec, enemy_home, owned_cnt, mid_all_owned, home_under_threat,
            );
            let sec = &sectors[sec_idx];

            // Opportunistically garrison nearby buildings when in combat or inside/near our target sector
            // (garrisoned buildings grant +65% control power + Fortification VP bonus!)
            if def.can_garrison {
                let sec_cx = sec.x_tiles * TILE_PX + 8;
                let sec_cy = sec.y_tiles * TILE_PX + 8;
                let near_target_or_fight = s.zone_at_world(ux, uy) == sec_idx as i8
                    || dist_sq_px(ux, uy, sec_cx, sec_cy) <= 400 * 400
                    || nearest_from_list(s, &idx.spotted_enemies, ux, uy, 420).is_some();
                if near_target_or_fight {
                    if let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, ux, uy, 280, false) {
                        let cmd = Command::garrison(team, vec![i as u16], b);
                        budget.try_issue(sim, s, &cmd, ux, uy, false);
                        continue;
                    }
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

    // Record exact deterministic command telemetry on Simulation (zero SimState bloat!)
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
    let is_inf = def.move_class == MOVE_INFANTRY;
    // Spread deterministically across 7 wide lateral lanes (-24..+24 tiles) + flanking ring slots!
    let lane = ((unit_idx as i32 * 5 + (s.tick / 120)) % 7) - 3; // -3..=+3
    let depth_off = (((unit_idx as i32) % 3) - 1) * 7 - push_dir * 4;
    let base_tx = (sec.x_tiles + depth_off + s.rand_int(7) - 3).clamp(4, MAP_W as i32 - 5);
    let base_ty = (sec.y_tiles + lane * 8 + s.rand_int(7) - 3).clamp(4, MAP_H as i32 - 5);

    let mut best = (base_tx, base_ty);
    let mut best_score = i32::MIN;
    let target_z = sec_idx as i8;

    // Sample 12 terrain candidates around the assigned wide lane -> snap into woods, high ground,
    // cover & off-road positions inside the Control Area or its surrounding flanking ring!
    for step in 0..12i32 {
        let ox = ((step % 4) - 1) * 4 - 2;
        let oy = ((step / 4) - 1) * 4;
        let tx = (base_tx + ox).clamp(4, MAP_W as i32 - 5);
        let ty = (base_ty + oy).clamp(4, MAP_H as i32 - 5);
        let idx = (ty as usize) * MAP_W + (tx as usize);
        let tt = s.tile_type[idx];
        let tp = &TERRAIN_PROPS[tt as usize];
        let passable = match def.move_class {
            MOVE_INFANTRY => !tp.blocks_inf,
            MOVE_WALKER => !tp.blocks_walker,
            MOVE_AIR_DRONE => true,
            _ => !tp.blocks_veh,
        };
        if !passable { continue; }

        let mut score = 0i32;
        if s.tile_zone[idx] == target_z {
            score += 40; // Inside the sculpted Control Area!
        } else if s.tile_zone_ring[idx] == target_z {
            score += if !is_inf && (unit_idx % 3 == 0) { 36 } else { 18 }; // Surrounding flank pressure!
        }
        if is_inf {
            if tt == TERRAIN_DENSE_COVER { score += 55; }
            else if matches!(tt, TERRAIN_LIGHT_COVER | TERRAIN_RUIN | TERRAIN_WRECK) { score += 45; }
            else if tt == TERRAIN_ROAD { score -= 40; } // Keep infantry OFF exposed roads!
            if s.tile_elev[idx] >= 2 { score += 28; }
        } else {
            if tt == TERRAIN_ROAD { score -= 22; } // Don't park armor stacked on the highway!
            else if matches!(tt, TERRAIN_OPEN | TERRAIN_PLAZA | TERRAIN_INDUSTRIAL | TERRAIN_TARMAC) { score += 22; }
            else if tt == TERRAIN_LIGHT_COVER { score += 16; }
            if s.tile_elev[idx] >= 2 { score += 18; }
        }
        // Mild preference for advancing the frontline AoC edge
        let aoc = s.aoc_at_world(tx * TILE_PX + 8, ty * TILE_PX + 8);
        if (team == 0 && aoc <= 80) || (team == 1 && aoc >= -80) {
            score += 12;
        }
        if score > best_score {
            best_score = score;
            best = (tx, ty);
        }
    }
    best
}

/// Lateral tactical fan-out when a combat squad hits enemy contact or the AoC frontline while
/// stacked on a road or bunched with friendly squads — spreads them perpendicularly off the road!
fn find_frontline_fanout_pos(
    s: &SimState,
    i: usize,
    ut: u8,
    _team: u8,
    push_dir: i32,
    near_enemy: Option<(usize, i32)>,
) -> Option<(i32, i32)> {
    let def = &UNIT_DEFS[ut as usize];
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    // Compute forward axis toward enemy (or toward target / push_dir) and perpendicular lateral axis!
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
    // Perpendicular vector (side alternates deterministically by unit index so half fan left, half right!)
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
        let tp = &TERRAIN_PROPS[tt as usize];
        let ok = match def.move_class {
            MOVE_INFANTRY => !tp.blocks_inf,
            MOVE_WALKER => !tp.blocks_walker,
            _ => !tp.blocks_veh,
        };
        if !ok || tt == TERRAIN_WATER { continue; }
        let mut sc = 0i32;
        if tt == TERRAIN_ROAD { sc -= 50; }
        if def.move_class == MOVE_INFANTRY && matches!(tt, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER | TERRAIN_RUIN) {
            sc += 60;
        }
        if s.tile_elev[idx] >= 2 { sc += 25; }
        if best.map_or(true, |(_, _, bs)| sc > bs) {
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
        if d2 <= max_sq && best.map_or(true, |(_, bd)| d2 < bd) {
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
        if d2 <= max_sq && best.map_or(true, |(_, bd)| d2 < bd) {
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

/// Dedicated WARNO Troop Carrier (`UTYPE_APC`, `transport_cap == 2`) Doctrine:
///   - When loaded: rushes passengers to contested sector towns/buildings (`CMD_UNLOAD_AT`),
///     and immediately disembarks on enemy contact, heavy armor ambush, or hull damage!
///   - When empty: NEVER charges suicidally into heavy Striders! Reverses out of heavy AT
///     sightlines, repairs at SUP, picks up rear straggling Breachers, or holds safely in
///     anti-infantry fire-support overwatch ~110px behind the active front line!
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
) {
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    let carrying = s.u_passenger_cnt[i] > 0 || s.u_passenger[i] >= 0;

    // 1. Loaded APC: disembark immediately on imminent danger / contact, else deliver via CMD_UNLOAD_AT!
    if carrying {
        let tx = ux / TILE_PX;
        let near_heavy = nearest_from_list(s, &idx.spotted_heavy_armor, ux, uy, 270).is_some();
        let near_contact = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 210).is_some();
        let past_mid = (team == 0 && tx >= (MAP_W as i32 * 7) / 16)
            || (team == 1 && tx <= (MAP_W as i32 * 9) / 16);
        if near_heavy || near_contact || s.u_hp[i] < s.u_max_hp[i] || (past_mid && (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) == 0) {
            let cmd = Command::unload(team, vec![i as u16]);
            budget.try_issue(sim, s, &cmd, ux, uy, true);
            return;
        }
        // If not already executing an unload-at delivery, plot a highway drop into a contested/unowned sector!
        if (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) == 0 || s.u_state[i] == STATE_IDLE {
            let sectors = s.map_spec().sectors;
            let team_i = team as i32;
            let sec_idx = if home_under_threat {
                home_sec
            } else if s.sec_owner[2] != team_i || s.sec_contested[2] != 0 {
                2
            } else if s.sec_owner[1] != team_i || s.sec_contested[1] != 0 {
                1
            } else if s.sec_owner[3] != team_i || s.sec_contested[3] != 0 {
                3
            } else {
                enemy_home
            };
            let sec = &sectors[sec_idx];
            let sx = sec.x_tiles * TILE_PX + 8;
            let sy = sec.y_tiles * TILE_PX + 8;
            if let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, sx, sy, 280, false) {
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

    // 2. Empty APC: NEVER duel heavy Striders or IFVs — immediately reverse-disengage!
    if let Some((e_id, edist)) = nearest_from_list(s, &idx.spotted_heavy_armor, ux, uy, 285) {
        let ex = s.u_x[e_id] >> FP_SHIFT;
        let ey = s.u_y[e_id] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 145) / edist.max(1) - push_dir * 65).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + ((uy - ey) * 110) / edist.max(1)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 2);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    // 3. Damaged empty APC -> reverse back to SUP rig or safe rear!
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

    // 4. Opportunistic shuttle pickup: if safe and a friendly Breacher is nearby in the rear, board it!
    if s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, false) && nearest_from_list(s, &idx.spotted_enemies, ux, uy, 290).is_none() {
        let cap = UNIT_DEFS[UTYPE_APC as usize].transport_cap;
        if s.u_passenger_cnt[i] < cap {
            let mut best_inf: Option<(usize, i64)> = None;
            for j in 0..MAX_UNITS {
                if s.u_active[j] == 0 || s.u_team[j] != team || s.u_type[j] != UTYPE_BREACHER {
                    continue;
                }
                if s.u_state[j] != STATE_IDLE || s.u_load_target[j] >= 0 {
                    continue;
                }
                let jx = s.u_x[j] >> FP_SHIFT;
                let jy = s.u_y[j] >> FP_SHIFT;
                let behind_front = (team == 0 && jx < front_cx - 220) || (team == 1 && jx > front_cx + 220);
                if !behind_front {
                    continue;
                }
                let d2 = dist_sq_px(ux, uy, jx, jy);
                if d2 <= 220 * 220 && best_inf.map_or(true, |(_, bd)| d2 < bd) {
                    best_inf = Some((j, d2));
                }
            }
            if let Some((inf, _)) = best_inf {
                let cmd = Command::load(team, vec![inf as u16], i as i16);
                budget.try_issue(sim, s, &cmd, ux, uy, false);
                return;
            }
        }

        // Otherwise hold a safe anti-infantry fire-support screen ~115px behind friendly front!
        let (stage_x, stage_y) = if front_cnt > 0 {
            (
                (front_cx - push_dir * 115).clamp(6 * TILE_PX, WORLD_W_PX - 6 * TILE_PX),
                front_cy.clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX),
            )
        } else {
            let home = &s.map_spec().sectors[home_sec];
            (home.x_tiles * TILE_PX, home.y_tiles * TILE_PX)
        };
        if dist_sq_px(ux, uy, stage_x, stage_y) > 96 * 96 {
            let cmd = Command::move_units(team, vec![i as u16], stage_x << FP_SHIFT, stage_y << FP_SHIFT, 0);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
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
    let home = &s.map_spec().sectors[home_sec];
    let hx = home.x_tiles * TILE_PX;
    let hy = home.y_tiles * TILE_PX;

    // 1. Self-preservation: pull back if enemy closes within 165px!
    if let Some((e_id, edist)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, 165) {
        if edist < 130 || s.u_hp[i] < s.u_max_hp[i] {
            let ex = s.u_x[e_id] >> FP_SHIFT;
            let ey = s.u_y[e_id] >> FP_SHIFT;
            let rx = (ux + (ux - ex).clamp(-90, 90) - push_dir * 70).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
            let ry = (uy + (uy - ey).clamp(-70, 70)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
            let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 0);
            budget.try_issue(sim, s, &cmd, ux, uy, true);
            return;
        }
    }

    // 2. Empty supply cargo -> cycle back to Home Depot to restock!
    if s.u_ammo[i] < 35 {
        let dh = isqrt(dist_sq_px(ux, uy, hx, hy));
        if dh > 64 {
            let cmd = Command::move_units(team, vec![i as u16], hx << FP_SHIFT, hy << FP_SHIFT, 0);
            budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
        return;
    }

    // 3. Pick highest-priority needy ally from pre-indexed list!
    let mut best_ally: Option<(usize, i32)> = None;
    for &(j, need) in &idx.needy_allies {
        if j == i || s.u_active[j] == 0 { continue; }
        let ax = s.u_x[j] >> FP_SHIFT;
        let ay = s.u_y[j] >> FP_SHIFT;
        if let Some((_, ed)) = nearest_from_list(s, &idx.spotted_enemies, ax, ay, 80) {
            if ed < 75 { continue; }
        }
        let jd = &UNIT_DEFS[s.u_type[j] as usize];
        let value_w = if jd.front_armor >= 10 { 220 } else if jd.is_command { 200 } else if jd.front_armor > 0 { 160 } else { 110 };
        let dist_px = isqrt(dist_sq_px(ux, uy, ax, ay));
        let score = need * value_w / 100 - dist_px / 3;
        if best_ally.map_or(true, |(_, bs)| score > bs) {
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

    // 4. Stage forward ~110px behind the active frontline!
    let stage_x = (front_cx - push_dir * 110).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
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

    if let Some((j, d)) = nearest_from_list(s, &idx.spotted_aa, ux, uy, 235) {
        let ex = s.u_x[j] >> FP_SHIFT;
        let ey = s.u_y[j] >> FP_SHIFT;
        let rx = (ux + ((ux - ex) * 140) / d.max(1) - push_dir * 40).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let ry = (uy + ((uy - ey) * 140) / d.max(1)).clamp(4 * TILE_PX, WORLD_H_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, ry << FP_SHIFT, 0);
        budget.try_issue(sim, s, &cmd, ux, uy, true);
        return;
    }

    if s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, false) {
        let sectors = s.map_spec().sectors;
        let lane = if mid_all_owned && s.sec_owner[enemy_home] != team as i32 {
            enemy_home
        } else {
            1 + ((s.tick / 180 + i as i32) as usize % 3)
        };
        let target_x = ((front_lead_x + push_dir * 120 + sectors[lane].x_tiles * TILE_PX) / 2)
            .clamp(8 * TILE_PX, WORLD_W_PX - 8 * TILE_PX);
        let target_y = ((sectors[lane].y_tiles * TILE_PX + front_cy) / 2 + (s.rand_int(7) - 3) * TILE_PX)
            .clamp(8 * TILE_PX, WORLD_H_PX - 8 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], target_x << FP_SHIFT, target_y << FP_SHIFT, 0);
        budget.try_issue(sim, s, &cmd, ux, uy, false);
    }
}

/// Returns true if sector `k` still needs a friendly CV (not fully captured at ±100, or contested!).
#[inline]
fn sector_needs_cv(s: &SimState, k: usize, team: u8) -> bool {
    let target_cap = if team == 0 { 100 } else { -100 };
    s.sec_owner[k] != team as i32 || s.sec_contested[k] != 0 || s.sec_cap[k] != target_cap
}

/// Check if another friendly CV (other than `self_u`) is already inside or heading into Control Area `k`.
fn other_cv_assigned_to_sector(s: &SimState, team: u8, self_u: usize, k: usize) -> bool {
    let sec = &s.map_spec().sectors[k];
    let sx = sec.x_tiles * TILE_PX + 8;
    let sy = sec.y_tiles * TILE_PX + 8;
    let r = (sec.radius_tiles + 4) * TILE_PX;
    let r_sq = (r as i64) * (r as i64);
    for o in 0..MAX_UNITS {
        if o == self_u || s.u_active[o] == 0 || s.u_team[o] != team { continue; }
        if s.u_type[o] != UTYPE_COMMAND { continue; }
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

/// Choose next uncaptured sector for CV `self_u` (`home_sec -> 2 -> 1 -> 3 -> enemy_home`),
/// preferring sectors without another friendly CV already assigned and only advancing into
/// `enemy_home` once mid sectors are held or friendly combat squads are pushing into `enemy_home`.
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
    let order = [home_sec, 2, 1, 3, enemy_home];

    // Pass 1: highest-priority uncaptured sector without another CV already heading there
    for &k in &order {
        if k == enemy_home && !can_push_enemy_home { continue; }
        if sector_needs_cv(s, k, team) && !other_cv_assigned_to_sector(s, team, self_u, k) {
            return Some(k);
        }
    }
    // Pass 2: reinforce highest-priority uncaptured sector even if another CV is assigned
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

    if s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 55 {
        if nearest_from_list(s, &idx.spotted_enemies, ux, uy, 145).is_some() {
            let rx = (ux - push_dir * 120).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
            let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, uy << FP_SHIFT, 0);
            budget.try_issue(sim, s, &cmd, ux, uy, true);
            return;
        }
    }

    if s.u_state[i] != STATE_IDLE { return; }

    let sectors = s.map_spec().sectors;
    let cur_z = s.zone_at_world(ux, uy);
    let mut inside_owned_sec: Option<usize> = None;
    if cur_z >= 0 {
        let k = cur_z as usize;
        if sector_needs_cv(s, k, team) {
            // Stay inside this terrain-shaped Control Area while capturing, neutralizing, or contesting it!
            // Prefer garrisoning a building inside the Control Area for protection + Fortification VP bonus!
            for &b in &idx.open_bldgs {
                if s.b_active[b] == 0 || s.b_occ_cnt[b] >= s.b_cap[b] { continue; }
                let (bcx, bcy) = s.building_center_px(b);
                if s.zone_at_world(bcx, bcy) == cur_z {
                    let cmd = Command::garrison(team, vec![i as u16], b as i16);
                    budget.try_issue(sim, s, &cmd, ux, uy, true);
                    return;
                }
            }
            return;
        }
        // Sticky WARNO capture: sector `k` is already 100% owned & uncontested — advance if other sectors remain!
        inside_owned_sec = Some(k);
    }

    let Some(target_sec) = pick_command_sector(
        s, team, i, home_sec, enemy_home, mid_all_owned, friendly_near_enemy_home,
    ) else {
        // All 5 Control Areas captured (or enemy_home awaiting frontline push): shelter inside current friendly area!
        if let Some(k) = inside_owned_sec {
            for &b in &idx.open_bldgs {
                if s.b_active[b] == 0 || s.b_occ_cnt[b] >= s.b_cap[b] { continue; }
                let (bcx, bcy) = s.building_center_px(b);
                if s.zone_at_world(bcx, bcy) == k as i8 {
                    let cmd = Command::garrison(team, vec![i as u16], b as i16);
                    budget.try_issue(sim, s, &cmd, ux, uy, false);
                    return;
                }
            }
        }
        return;
    };

    // Move CV into covered/fortified interior of target terrain-shaped Control Area (never right onto exposed highway!)
    let sec = &sectors[target_sec];
    let mut goal_x = (sec.x_tiles - push_dir * 4) * TILE_PX + 8;
    let mut goal_y = sec.y_tiles * TILE_PX + 8;
    if s.zone_at_world(goal_x, goal_y) != target_sec as i8 {
        goal_x = sec.x_tiles * TILE_PX + 8;
        goal_y = sec.y_tiles * TILE_PX + 8;
    }
    let cmd = Command::move_units(team, vec![i as u16], goal_x << FP_SHIFT, goal_y << FP_SHIFT, 1);
    budget.try_issue(sim, s, &cmd, ux, uy, true);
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
    let def = &UNIT_DEFS[UTYPE_IFV as usize];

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
            // Let active CMD_UNLOAD_AT rush complete without interruption unless under fire!
            return true;
        }
    }

    if s.u_special_cd[i] == 0 && s.u_energy[i] >= def.special_energy {
        let mut need_smoke_pos: Option<(i32, i32)> = None;
        if s.u_stress[i] > 240 || s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 60 {
            need_smoke_pos = Some((ux, uy));
        } else if let Some((hvt, _)) = nearest_from_list(s, &idx.threatened_hvts, ux, uy, 135) {
            need_smoke_pos = Some((s.u_x[hvt] >> FP_SHIFT, s.u_y[hvt] >> FP_SHIFT));
        }
        if let Some((sx, sy)) = need_smoke_pos {
            if let Some((eid, _)) = nearest_from_list(s, &idx.spotted_enemies, sx, sy, 320) {
                let ex = s.u_x[eid] >> FP_SHIFT;
                let ey = s.u_y[eid] >> FP_SHIFT;
                let mx = sx + ((ex - sx) / 3).clamp(-48, 48);
                let my = sy + ((ey - sy) / 3).clamp(-48, 48);
                let cmd = Command::special(team, vec![i as u16], mx << FP_SHIFT, my << FP_SHIFT);
                if budget.try_issue(sim, s, &cmd, ux, uy, true) {
                    return true;
                }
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

    if s.u_target_bldg[i] == BLDG_NONE && budget.can_issue(ux, uy, false) {
        if let Some(eb) = nearest_enemy_bldg(s, &idx.spotted_enemy_bldgs, ux, uy, 270) {
            let cmd = Command::attack_building(team, vec![i as u16], eb);
            if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                return true;
            }
        }
    }
    false
}

fn ai_step_walker(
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
    let hp_pct = (s.u_hp[i] as i32 * 100) / s.u_max_hp[i].max(1) as i32;

    if hp_pct <= 45 || (s.u_era[i] == 0 && hp_pct <= 58 && s.u_stress[i] > 350) {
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

    if s.u_target_bldg[i] == BLDG_NONE && budget.can_issue(ux, uy, false) {
        if let Some(eb) = nearest_enemy_bldg(s, &idx.spotted_enemy_bldgs, ux, uy, 350) {
            let cmd = Command::attack_building(team, vec![i as u16], eb);
            if budget.try_issue(sim, s, &cmd, ux, uy, false) {
                return true;
            }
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

    if s.u_state[i] == STATE_IDLE && s.u_target_bldg[i] == BLDG_NONE && budget.can_issue(ux, uy, false) {
        if let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, ux, uy, 360, true) {
            let cmd = Command::garrison(team, vec![i as u16], b);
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

    if s.u_hp[i] * 100 < s.u_max_hp[i].max(1) * 70 && nearest_from_list(s, &idx.spotted_enemies, ux, uy, 90).is_some() {
        let rx = (ux - push_dir * 100).clamp(4 * TILE_PX, WORLD_W_PX - 4 * TILE_PX);
        let cmd = Command::move_units(team, vec![i as u16], rx << FP_SHIFT, uy << FP_SHIFT, 0);
        if budget.try_issue(sim, s, &cmd, ux, uy, true) {
            return true;
        }
    }

    if s.u_state[i] == STATE_IDLE && budget.can_issue(ux, uy, false) {
        if let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, front_cx - push_dir * 40, front_cy, 200, true) {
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
    let def = &UNIT_DEFS[UTYPE_PHASE as usize];
    if s.u_special_cd[i] > 0 || s.u_energy[i] < def.special_energy {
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
        let prio = if jd.id == UTYPE_WALKER { 1000 } else if jd.is_command { 850 } else if jd.front_armor > 0 { 700 } else { 300 };
        let score = prio - d;
        if best_tgt.map_or(true, |(_, bs)| score > bs) {
            best_tgt = Some((j, score));
        }
    }

    if let Some((tu, _)) = best_tgt {
        let rear_ang = (s.u_heading[tu] + 128) & 255;
        let bx = ((s.u_x[tu] >> FP_SHIFT) + ((cos_256(rear_ang) as i32 * 36) >> 8)).clamp(2 * TILE_PX, WORLD_W_PX - 2 * TILE_PX);
        let by = ((s.u_y[tu] >> FP_SHIFT) + ((sin_256(rear_ang) as i32 * 36) >> 8)).clamp(2 * TILE_PX, WORLD_H_PX - 2 * TILE_PX);
        let cmd = Command::special(team, vec![i as u16], bx << FP_SHIFT, by << FP_SHIFT);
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
    let def = &UNIT_DEFS[UTYPE_JETPACK as usize];
    if s.u_special_cd[i] > 0 || s.u_energy[i] < def.special_energy {
        return false;
    }
    let ux = s.u_x[i] >> FP_SHIFT;
    let uy = s.u_y[i] >> FP_SHIFT;
    if !budget.can_issue(ux, uy, false) {
        return false;
    }

    if let Some((tu, d)) = nearest_from_list(s, &idx.spotted_enemies, ux, uy, def.special_range_px) {
        if d >= 64 && !UNIT_DEFS[s.u_type[tu] as usize].is_air {
            let fx = ((s.u_x[tu] >> FP_SHIFT) + push_dir * 26).clamp(2 * TILE_PX, WORLD_W_PX - 2 * TILE_PX);
            let fy = ((s.u_y[tu] >> FP_SHIFT) + (s.rand_int(3) - 1) * 24).clamp(2 * TILE_PX, WORLD_H_PX - 2 * TILE_PX);
            let cmd = Command::special(team, vec![i as u16], fx << FP_SHIFT, fy << FP_SHIFT);
            return budget.try_issue(sim, s, &cmd, ux, uy, false);
        }
    }

    if s.u_state[i] == STATE_IDLE {
        if let Some(b) = find_best_tactical_building(s, &idx.open_bldgs, ux + push_dir * 120, uy, 160, true) {
            let (bcx, bcy) = s.building_center_px(b as usize);
            if dist_sq_px(ux, uy, bcx, bcy) <= (def.special_range_px as i64) * (def.special_range_px as i64) {
                let cmd = Command::special(team, vec![i as u16], bcx << FP_SHIFT, bcy << FP_SHIFT);
                return budget.try_issue(sim, s, &cmd, ux, uy, false);
            }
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
        // Step 1 deploy tick so deploy AI sets up, then launch battle
        sess.step_live();
        sess.enqueue_command(Command::launch_battle());
        sess.step_live();

        // Add extra units so both sides have 30+ active squads across sectors
        let mut extra = 0;
        for k in 0..8i32 {
            if sess.state.spawn_unit(1, UTYPE_BREACHER, ((170 + (k % 3) * 2) * TILE_PX) << FP_SHIFT, ((90 + k * 8) * TILE_PX) << FP_SHIFT, 1) >= 0 {
                extra += 1;
            }
        }
        assert!(extra >= 6);
        assert!(sess.state.unit_alive >= 30);

        // Run 320 live battle ticks (8 Red AI cycles at 40 ticks/cycle)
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

        // Clean command-only Skirmish session: verify bit-for-bit live + NOR3 replay determinism!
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
        let (et, _, h, _) = reloaded.load_binary_replay(&bin).expect("decode NOR3");
        assert_eq!(et, clean.state.tick);
        assert_eq!(h, clean.state.checksum());
    }
}
