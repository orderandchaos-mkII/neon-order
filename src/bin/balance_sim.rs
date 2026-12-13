// ============================================================================
// NEON ORDER — Headless Empirical Balance & Role-Fitness Telemetry Simulator
//
// Studio-style 2-stage balance pipeline (non-homogenizing, role-purity first):
//   Stage A: Isolated Role-Fitness Counter Matrix (Scouts measured on vision
//            advantage, NEVER raw K/D; Specialists measured on intended job!)
//   Stage B: 18-Match 3-Faction x 3-Map Tournament using the Art-of-War Squad
//            AI (`AI_DIFF_HARD`), reporting win rates by matchup & biome plus
//            per-unit REQ cost-efficiency outliers.
// ============================================================================

use std::time::Instant;

use neon_order::engine::ai::{
    matchup_multiplier_pct, resolve_team_axis, resolve_team_deploy_plan, resolve_team_strategy,
};
use neon_order::engine::deck::{ArmyDeck, OFFICIAL_REGIMENTS_PER_FACTION};
use neon_order::engine::factions::*;
use neon_order::engine::maps::deploy_max_x;
use neon_order::engine::math::FP_SHIFT;
use neon_order::engine::replay::GameSession;
use neon_order::engine::sim::Simulation;
use neon_order::engine::state::SimState;
use neon_order::engine::types::*;

fn setup_arena(seed: u32, terrain: u8) -> Box<SimState> {
    let mut s = SimState::new_boxed();
    s.reset(seed, 0);
    s.phase = PHASE_BATTLE;
    s.tile_type.fill(terrain);
    s.tile_elev.fill(1);
    s.tile_bldg.fill(BLDG_NONE);
    s.bldg_count = 0;
    s.b_active.fill(0);
    s.terrain_ver += 1;
    s
}

struct DuelSummary {
    blue_hp_pct: i32,
    red_hp_pct: i32,
    blue_alive: usize,
    red_alive: usize,
    ticks: i32,
}

#[allow(clippy::too_many_arguments)]
fn run_duel(
    seed: u32,
    terrain: u8,
    blue_units: &[(u8, i32, i32, u8)], // (ut, tx, ty, vet)
    red_units: &[(u8, i32, i32, u8)],
    forest_band_x: Option<(usize, usize)>,
    max_ticks: i32,
    advance_red_to_x: Option<i32>,
    advance_blue_to_x: Option<i32>,
) -> DuelSummary {
    let mut s = setup_arena(seed, terrain);
    if let Some((x0, x1)) = forest_band_x {
        for y in 95..145 {
            for x in x0..=x1 {
                s.tile_type[y * MAP_W + x] = TERRAIN_DENSE_COVER;
            }
        }
    }
    let mut b_ids = Vec::new();
    let mut r_ids = Vec::new();
    let mut b_max = 0i32;
    let mut r_max = 0i32;
    for &(ut, tx, ty, vet) in blue_units {
        let u = s.spawn_unit(0, ut, tx * TILE_FP, ty * TILE_FP, vet) as usize;
        s.u_heading[u] = 0;
        s.u_turret_heading[u] = 0;
        b_max += s.u_max_hp[u] as i32;
        b_ids.push(u as u16);
    }
    for &(ut, tx, ty, vet) in red_units {
        let u = s.spawn_unit(1, ut, tx * TILE_FP, ty * TILE_FP, vet) as usize;
        s.u_heading[u] = 128;
        s.u_turret_heading[u] = 128;
        r_max += s.u_max_hp[u] as i32;
        r_ids.push(u as u16);
    }

    let mut sim = Simulation::new();
    sim.enable_red_ai = false;
    sim.emit_visual_events = false;

    let mut init_cmds = Vec::new();
    if let Some(rx) = advance_red_to_x {
        init_cmds.push(Command::move_units(1, r_ids.clone(), rx * TILE_FP, 120 * TILE_FP, 1));
    }
    if let Some(bx) = advance_blue_to_x {
        init_cmds.push(Command::move_units(0, b_ids.clone(), bx * TILE_FP, 120 * TILE_FP, 1));
    }

    let mut ticks = 0;
    for t in 0..max_ticks {
        sim.step_tick(&mut s, if t == 0 { &init_cmds } else { &[] });
        ticks = t + 1;
        let ba = b_ids.iter().filter(|&&id| s.u_active[id as usize] != 0).count();
        let ra = r_ids.iter().filter(|&&id| s.u_active[id as usize] != 0).count();
        if ba == 0 || ra == 0 {
            break;
        }
    }
    let b_hp: i32 = b_ids.iter().filter(|&&id| s.u_active[id as usize] != 0).map(|&id| s.u_hp[id as usize].max(0) as i32).sum();
    let r_hp: i32 = r_ids.iter().filter(|&&id| s.u_active[id as usize] != 0).map(|&id| s.u_hp[id as usize].max(0) as i32).sum();
    let b_alive = b_ids.iter().filter(|&&id| s.u_active[id as usize] != 0).count();
    let r_alive = r_ids.iter().filter(|&&id| s.u_active[id as usize] != 0).count();
    DuelSummary {
        blue_hp_pct: (b_hp * 100) / b_max.max(1),
        red_hp_pct: (r_hp * 100) / r_max.max(1),
        blue_alive: b_alive,
        red_alive: r_alive,
        ticks,
    }
}

fn check_scout_vision(seed: u32, scout_ut: u8, target_ut: u8) -> (i32, i32) {
    let mut s = setup_arena(seed, TERRAIN_OPEN);
    // Put ground recon on the forward forest edge (1 tile of cover so it sees out cleanly!)
    if !UNIT_DEFS[scout_ut as usize].is_air {
        for y in 116..=124 {
            for x in 86..=90 {
                s.tile_type[y * MAP_W + x] = TERRAIN_DENSE_COVER;
            }
        }
        s.terrain_ver += 1;
    }
    let sc = s.spawn_unit(0, scout_ut, 90 * TILE_FP, 120 * TILE_FP, 1) as usize;
    let tg = s.spawn_unit(1, target_ut, 125 * TILE_FP, 120 * TILE_FP, 1) as usize;
    s.u_ammo[sc] = 0; // pure reconnaissance check (hold fire!)
    s.u_ammo[tg] = 0;

    let mut sim = Simulation::new();
    sim.enable_red_ai = false;
    sim.emit_visual_events = false;

    let mv = [Command::move_units(1, vec![tg as u16], 90 * TILE_FP, 120 * TILE_FP, 0)];
    let mut scout_spot_dist = 0i32;
    let mut enemy_spot_dist = 0i32;
    for t in 0..420 {
        sim.step_tick(&mut s, if t == 0 { &mv } else { &[] });
        let d = ((s.u_x[tg] - s.u_x[sc]) >> FP_SHIFT).abs();
        if scout_spot_dist == 0 && (s.u_spotted[tg] & 1) != 0 {
            scout_spot_dist = d;
        }
        if enemy_spot_dist == 0 && (s.u_spotted[sc] & 2) != 0 {
            enemy_spot_dist = d;
        }
        if d <= 24 { break; }
    }
    (scout_spot_dist, enemy_spot_dist)
}

fn run_role_fitness_suite() {
    println!("=============================================================================");
    println!(" STAGE A: ROLE-FITNESS COUNTER MATRIX (ROLE PURITY — ZERO HOMOGENIZATION)");
    println!("=============================================================================");

    // 1. Scout Vision Advantage (Utility role — judged on optics/stealth advantage, NOT combat K/D!)
    println!("\n[1] SCOUT VISION ADVANTAGE (vs Approaching MBT / Line Inf, hold-fire recon):");
    let scouts = [
        (4u8, 49u8),  // AEGIS Kestrel UAV vs Crusher-72
        (3u8, 49u8),  // AEGIS Eidolon Sniper vs Crusher-72
        (17u8, 49u8), // AEGIS Argus GSR vs Crusher-72
        (45u8, 19u8), // FERRUM Moth UAV vs Paladin
        (46u8, 19u8), // FERRUM Bore-Sight vs Paladin
        (48u8, 19u8), // FERRUM Hound GSR vs Paladin
        (75u8, 19u8), // CHIMERA Owl UAV vs Paladin
        (76u8, 19u8), // CHIMERA Widow vs Paladin
        (77u8, 19u8), // CHIMERA Spider-Eye GSR vs Paladin
    ];
    for (idx, &(sc, tg)) in scouts.iter().enumerate() {
        let (sd, ed) = check_scout_vision(0xA100 + idx as u32, sc, tg);
        let adv = sd - ed;
        let status = if adv >= 100 { "PASS" } else { "WARN" };
        println!(
            "  [{status}] {:<6} ({:<18}) spots {:<5} @ {:>3}px | spotted @ {:>3}px | Vision Adv: {:>+4}px",
            UNIT_DEFS[sc as usize].code, UNIT_DEFS[sc as usize].name, UNIT_DEFS[tg as usize].code, sd, ed, adv
        );
    }

    // 2. ATGM Ambush from Forest Edge vs Advancing Heavy MBT (Cost-Adjusted)
    println!("\n[2] ATGM AMBUSH FROM WOODS EDGE vs ADVANCING MBT (2x ATGM vs 1x MBT):");
    let atgm_cases = [
        ("AEGIS ATGM vs FERRUM T72", 14u8, 49u8),
        ("FERRUM HMR vs AEGIS PALADIN", 39u8, 19u8),
        ("CHIMERA RZR vs FERRUM MOLOCH", 70u8, 50u8),
    ];
    for (k, &(label, atgm, mbt)) in atgm_cases.iter().enumerate() {
        let res = run_duel(
            0xA200 + k as u32,
            TERRAIN_OPEN,
            &[(atgm, 90, 117, 1), (atgm, 90, 123, 1)],
            &[(mbt, 116, 120, 1)],
            Some((84, 90)),
            420,
            Some(92),
            None,
        );
        let status = if res.red_alive == 0 { "PASS" } else { "FAIL" };
        println!(
            "  [{status}] {:<28} | ATGM: {}u ({:>3}% HP) vs MBT: {}u ({:>3}% HP) in {:>3}t",
            label, res.blue_alive, res.blue_hp_pct, res.red_alive, res.red_hp_pct, res.ticks
        );
    }

    // 3. Heavy Armor vs IFV in Open Terrain
    println!("\n[3] HEAVY ARMOR vs COMBAT IFV IN OPEN FIELD (1x MBT vs 1x IFV):");
    let mbt_ifv = [
        ("AEGIS PALADIN vs FERRUM BOAR", 19u8, 43u8),
        ("FERRUM MOLOCH vs AEGIS IFV", 50u8, 6u8),
        ("CHIMERA MANTIS-P vs AEGIS IFV", 80u8, 6u8),
        ("CHIMERA SCORPION vs FERRUM BOAR", 81u8, 43u8),
    ];
    for (k, &(label, mbt, ifv)) in mbt_ifv.iter().enumerate() {
        let res = run_duel(
            0xA300 + k as u32,
            TERRAIN_OPEN,
            &[(mbt, 90, 120, 1)],
            &[(ifv, 112, 120, 1)],
            None,
            400,
            Some(94),
            Some(108),
        );
        let status = if res.blue_alive > 0 && res.red_alive == 0 { "PASS" } else { "FAIL" };
        println!(
            "  [{status}] {:<31} | ARM: {}u ({:>3}% HP) vs IFV: {}u ({:>3}% HP) in {:>3}t",
            label, res.blue_alive, res.blue_hp_pct, res.red_alive, res.red_hp_pct, res.ticks
        );
    }

    // 4. Anti-Air vs Attack VTOLs & Swarm Drones
    println!("\n[4] ANTI-AIR (FLAK / SAM) vs ATTACK VTOLs & SWARM DRONES:");
    let aa_cases = [
        ("AEGIS HALCYON vs FERRUM WASP", 27u8, 61u8),
        ("AEGIS OSAM vs CHIMERA NIGHTJAR", 28u8, 89u8),
        ("FERRUM SHREDDER vs AEGIS GUNSHIP", 58u8, 29u8),
        ("FERRUM PIKE SAM vs AEGIS GUNSHIP", 59u8, 29u8),
        ("CHIMERA NEEDLE vs AEGIS GUNSHIP", 86u8, 29u8),
        ("CHIMERA BASILISK vs FERRUM WASP", 87u8, 61u8),
        ("AEGIS HALCYON vs CHIMERA LOCUST", 27u8, 90u8),
    ];
    for (k, &(label, aa, vtol)) in aa_cases.iter().enumerate() {
        let res = run_duel(
            0xA400 + k as u32,
            TERRAIN_OPEN,
            &[(aa, 90, 120, 1)],
            &[(vtol, 118, 120, 1)],
            None,
            400,
            Some(92),
            None,
        );
        let status = if res.blue_alive > 0 && res.red_alive == 0 { "PASS" } else { "FAIL" };
        println!(
            "  [{status}] {:<33} | AA: {}u ({:>3}% HP) vs VTL: {}u ({:>3}% HP) in {:>3}t",
            label, res.blue_alive, res.blue_hp_pct, res.red_alive, res.red_hp_pct, res.ticks
        );
    }

    // 5. SEAD vs Active Radar AA & Optical SAM Counter-SEAD
    println!("\n[5] SEAD vs ACTIVE RADAR AA & OPTICAL SAM COUNTER-SEAD:");
    let sead_cases = [
        ("AEGIS PEREGRINE vs FERRUM PIKE", 30u8, 59u8, true),
        ("CHIMERA HARBINGER vs AEGIS HALCYON", 91u8, 27u8, true),
        ("AEGIS OSAM vs CHIMERA HARBINGER", 28u8, 91u8, true),
    ];
    for (k, &(label, blue, red, expect_blue)) in sead_cases.iter().enumerate() {
        let res = run_duel(
            0xA500 + k as u32,
            TERRAIN_OPEN,
            &[(blue, 86, 120, 1)],
            &[(red, 112, 120, 1)],
            None,
            350,
            None,
            Some(104),
        );
        let ok = if expect_blue { res.red_alive == 0 } else { res.blue_alive == 0 };
        let status = if ok { "PASS" } else { "FAIL" };
        println!(
            "  [{status}] {:<35} | B: {}u ({:>3}% HP) vs R: {}u ({:>3}% HP) in {:>3}t",
            label, res.blue_alive, res.blue_hp_pct, res.red_alive, res.red_hp_pct, res.ticks
        );
    }

    // 6. Overseer + Rivet-Husk Synergy vs Unsupported Rivet-Husks
    println!("\n[6] OVERSEER + EXPENDABLE SYNERGY (2x HSK Solo vs 2x HSK+OVR vs 2x PKP):");
    let solo = run_duel(
        0xA601, TERRAIN_OPEN,
        &[(35, 92, 118, 1), (35, 92, 122, 1)],
        &[(13, 102, 118, 1), (13, 102, 122, 1)],
        None, 360, Some(94), Some(100),
    );
    let with_ovr = run_duel(
        0xA602, TERRAIN_OPEN,
        &[(35, 92, 118, 1), (35, 92, 122, 1), (36, 90, 120, 1)],
        &[(13, 102, 118, 1), (13, 102, 122, 1)],
        None, 360, Some(94), Some(100),
    );
    println!(
        "  [INFO] 2x HSK solo  vs 2x PKP | HSK: {}u ({:>3}% HP) vs PKP: {}u ({:>3}% HP) in {}t",
        solo.blue_alive, solo.blue_hp_pct, solo.red_alive, solo.red_hp_pct, solo.ticks
    );
    println!(
        "  [INFO] 2x HSK + OVR vs 2x PKP | HSK+OVR: {}u ({:>3}% HP) vs PKP: {}u ({:>3}% HP) in {}t",
        with_ovr.blue_alive, with_ovr.blue_hp_pct, with_ovr.red_alive, with_ovr.red_hp_pct, with_ovr.ticks
    );

    // 7. Heavy Armor Head-to-Head Cross-Faction Reference
    println!("\n[7] HEAVY ARMOR & MECH CROSS-FACTION HEAD-TO-HEAD (OPEN):");
    let armor_duels = [
        ("AEGIS PALADIN vs FERRUM MOLOCH", 19u8, 50u8),
        ("AEGIS PALADIN vs FERRUM T72", 19u8, 49u8),
        ("AEGIS VANGUARD vs FERRUM GOLIATH", 7u8, 51u8),
        ("AEGIS PALADIN vs CHIMERA MANTIS-P", 19u8, 80u8),
        ("FERRUM MOLOCH vs CHIMERA STALKER-TD", 50u8, 79u8),
        ("AEGIS LANCER vs CHIMERA SCORPION", 20u8, 81u8),
    ];
    for (k, &(label, b, r)) in armor_duels.iter().enumerate() {
        let res = run_duel(
            0xA700 + k as u32,
            TERRAIN_OPEN,
            &[(b, 90, 120, 1)],
            &[(r, 114, 120, 1)],
            None,
            460,
            Some(95),
            Some(109),
        );
        println!(
            "  [DUEL] {:<40} ({:>3} vs {:>3} REQ) | B: {}u ({:>3}% HP) vs R: {}u ({:>3}% HP) in {:>3}t",
            label, UNIT_DEFS[b as usize].cost, UNIT_DEFS[r as usize].cost,
            res.blue_alive, res.blue_hp_pct, res.red_alive, res.red_hp_pct, res.ticks
        );
    }

    // 8. Indirect Artillery & MLRS vs Static Clumped Infantry (Recon Corrected Shot!)
    println!("\n[8] INDIRECT ARTILLERY vs STATIC CLUMPED INFANTRY (with Recon Spotter):");
    let arty_cases = [
        ("AEGIS WHISPER MORTAR", 23u8),
        ("AEGIS VERDICT 155 SPH", 24u8),
        ("FERRUM SLEDGE MORTAR", 54u8),
        ("FERRUM BRIMSTONE MLRS", 56u8),
        ("CHIMERA STINGER MORTAR", 83u8),
        ("CHIMERA VENOM TOXIN ARTY", 84u8),
    ];
    for (k, &(label, arty_ut)) in arty_cases.iter().enumerate() {
        let mut s = setup_arena(0xA800 + k as u32, TERRAIN_OPEN);
        let a = s.spawn_unit(0, arty_ut, 60 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let _rec = s.spawn_unit(0, 3, 92 * TILE_FP, 120 * TILE_FP, 1) as usize;
        s.u_ammo[_rec] = 0;
        let t1 = s.spawn_unit(1, 13, 100 * TILE_FP, 119 * TILE_FP, 1) as usize;
        let t2 = s.spawn_unit(1, 13, 100 * TILE_FP, 121 * TILE_FP, 1) as usize;
        s.u_ammo[t1] = 0;
        s.u_ammo[t2] = 0;
        let mut sim = Simulation::new();
        sim.enable_red_ai = false;
        sim.emit_visual_events = false;
        let fp = [Command::fire_pos(0, vec![a as u16], 100 * TILE_FP, 120 * TILE_FP, false)];
        for t in 0..320 {
            sim.step_tick(&mut s, if t == 0 { &fp } else { &[] });
        }
        let rem_hp = (if s.u_active[t1] != 0 { s.u_hp[t1].max(0) } else { 0 })
            + (if s.u_active[t2] != 0 { s.u_hp[t2].max(0) } else { 0 });
        let rem_pct = (rem_hp as i32 * 100) / ((s.u_max_hp[t1] + s.u_max_hp[t2]).max(1) as i32);
        let max_st = s.u_stress[t1].max(s.u_stress[t2]);
        let alive = (s.u_active[t1] != 0) as u8 + (s.u_active[t2] != 0) as u8;
        let status = if rem_pct < 75 || max_st >= 400 { "PASS" } else { "WARN" };
        println!(
            "  [{status}] {:<26} | 2x Clumped PKP -> {}u alive ({:>3}% HP, max stress {:>4})",
            label, alive, rem_pct, max_st
        );
    }
}

#[derive(Default, Clone, Copy)]
struct UnitTelemetry {
    spawned: u32,
    lost: u32,
    dmg_dealt: i64,
    kills_est: u32,
    req_lost: i64,
    req_dealt_val: i64,
}

fn run_tournament() {
    println!("\n=============================================================================");
    println!(" STAGE B: 18-MATCH 3-FACTION x 3-MAP ART-OF-WAR SQUAD AI TOURNAMENT");
    println!("=============================================================================");

    let matchups: [(u8, u8); 6] = [
        (FACTION_AEGIS, FACTION_FERRUM),
        (FACTION_FERRUM, FACTION_AEGIS),
        (FACTION_FERRUM, FACTION_CHIMERA),
        (FACTION_CHIMERA, FACTION_FERRUM),
        (FACTION_CHIMERA, FACTION_AEGIS),
        (FACTION_AEGIS, FACTION_CHIMERA),
    ];

    let mut fac_wins = [0i32; 3];
    let mut fac_losses = [0i32; 3];
    let mut fac_draws = [0i32; 3];
    let mut fac_vp_diff = [0i64; 3];
    let mut map_fac_wins = [[0i32; 3]; 3];
    let mut pair_wins = [[0i32; 3]; 3]; // [winner][loser]
    let mut ut_stats = [UnitTelemetry::default(); NUM_UNIT_TYPES];

    let map_names = ["FULDA SPRAWL", "BLACK FOREST", "BLACKOUT AIR"];
    let t0 = Instant::now();

    for map_id in 0..NUM_MAPS {
        for &(bfac, rfac) in &matchups {
            let seed = 0xB000_0000u32 + (map_id as u32) * 100 + (bfac as u32) * 10 + (rfac as u32);
            let b_deck = ArmyDeck::starter_deck(bfac);
            let r_deck = ArmyDeck::starter_deck(rfac);
            let mut sess = GameSession::new_on_map(seed, 2, map_id as i32);
            sess.init_custom_match_with_diff(seed, 2, map_id as i32, b_deck, r_deck, AI_DIFF_HARD);
            sess.sim.emit_visual_events = false;

            // Track unit lifetimes & approximate damage/REQ trades
            let mut was_active = [false; MAX_UNITS];
            let mut prev_hp = [0i16; MAX_UNITS];
            let mut prev_ut = [0u8; MAX_UNITS];
            for u in 0..MAX_UNITS {
                if sess.state.u_active[u] != 0 {
                    was_active[u] = true;
                    prev_hp[u] = sess.state.u_hp[u];
                    prev_ut[u] = sess.state.u_type[u];
                    ut_stats[prev_ut[u] as usize].spawned += 1;
                }
            }

            let max_ticks = 2400;
            for _ in 0..max_ticks {
                if sess.state.winner != -1 {
                    break;
                }
                sess.step_live();
                for u in 0..MAX_UNITS {
                    let now_act = sess.state.u_active[u] != 0;
                    if now_act && !was_active[u] {
                        let ut = sess.state.u_type[u];
                        was_active[u] = true;
                        prev_hp[u] = sess.state.u_hp[u];
                        prev_ut[u] = ut;
                        ut_stats[ut as usize].spawned += 1;
                    } else if !now_act && was_active[u] {
                        let lost_ut = prev_ut[u] as usize;
                        ut_stats[lost_ut].lost += 1;
                        ut_stats[lost_ut].req_lost += UNIT_DEFS[lost_ut].cost as i64;
                        // Attribute kill credit: check recently impacted indirect artillery or nearest targeting enemy!
                        let killer_team = sess.state.u_team[u] ^ 1;
                        let lx = sess.state.u_x[u] >> FP_SHIFT;
                        let ly = sess.state.u_y[u] >> FP_SHIFT;
                        let mut best_k: Option<(usize, i64)> = None;
                        for k in 0..MAX_UNITS {
                            if sess.state.u_active[k] == 0 || sess.state.u_team[k] != killer_team { continue; }
                            let dx = ((sess.state.u_x[k] >> FP_SHIFT) - lx) as i64;
                            let dy = ((sess.state.u_y[k] >> FP_SHIFT) - ly) as i64;
                            let d2 = dx * dx + dy * dy;
                            let indirect_match = sess.state.u_fire_pos_active[k] != 0 && {
                                let fx = (sess.state.u_fire_pos_x[k] >> FP_SHIFT) - lx;
                                let fy = (sess.state.u_fire_pos_y[k] >> FP_SHIFT) - ly;
                                fx * fx + fy * fy <= 110 * 110
                            };
                            let targeting_bonus = if indirect_match {
                                -100_000
                            } else if sess.state.u_target_unit[k] == u as i16 || sess.state.u_last_target[k] == u as i16 {
                                0
                            } else {
                                400_000
                            };
                            let sc = d2 + targeting_bonus;
                            if best_k.is_none_or(|(_, bs)| sc < bs) {
                                best_k = Some((k, sc));
                            }
                        }
                        if let Some((ku, _)) = best_k {
                            let kut = sess.state.u_type[ku] as usize;
                            ut_stats[kut].kills_est += 1;
                            ut_stats[kut].req_dealt_val += UNIT_DEFS[lost_ut].cost as i64;
                        }
                        was_active[u] = false;
                        prev_hp[u] = 0;
                    } else if now_act && was_active[u] {
                        let cur_hp = sess.state.u_hp[u];
                        if cur_hp < prev_hp[u] {
                            let dmg = (prev_hp[u] - cur_hp) as i64;
                            let killer_team = sess.state.u_team[u] ^ 1;
                            for k in 0..MAX_UNITS {
                                if sess.state.u_active[k] != 0
                                    && sess.state.u_team[k] == killer_team
                                    && sess.state.u_target_unit[k] == u as i16
                                {
                                    ut_stats[sess.state.u_type[k] as usize].dmg_dealt += dmg;
                                    break;
                                }
                            }
                        }
                        prev_hp[u] = cur_hp;
                    }
                }
            }

            let bvp = sess.state.score[0];
            let rvp = sess.state.score[1];
            let winner_fac = if sess.state.winner == 0 || (sess.state.winner == -1 && bvp > rvp + 60) {
                Some(bfac)
            } else if sess.state.winner == 1 || (sess.state.winner == -1 && rvp > bvp + 60) {
                Some(rfac)
            } else {
                None
            };
            let diff = (bvp - rvp) as i64;
            fac_vp_diff[bfac as usize] += diff;
            fac_vp_diff[rfac as usize] -= diff;
            match winner_fac {
                Some(wf) => {
                    let lf = if wf == bfac { rfac } else { bfac };
                    fac_wins[wf as usize] += 1;
                    fac_losses[lf as usize] += 1;
                    map_fac_wins[map_id][wf as usize] += 1;
                    pair_wins[wf as usize][lf as usize] += 1;
                }
                None => {
                    fac_draws[bfac as usize] += 1;
                    fac_draws[rfac as usize] += 1;
                }
            }
            println!(
                "  [M{} {:<12}] {:<8} (B) vs {:<8} (R) | T:{:>4} | VP {:>4}:{:<4} | K {:>2}:{:<2} | AoC {:>2}%:{:<2}% | WIN: {}",
                map_id,
                map_names[map_id],
                FACTION_META[bfac as usize].code,
                FACTION_META[rfac as usize].code,
                sess.state.tick,
                bvp, rvp,
                sess.state.kills[0], sess.state.kills[1],
                sess.state.aoc_pct[0], sess.state.aoc_pct[1],
                winner_fac.map_or("DRAW", |w| FACTION_META[w as usize].code),
            );
        }
    }

    let elapsed = t0.elapsed().as_secs_f64();
    println!("\n--- FACTION TOURNAMENT SUMMARY ({elapsed:.1}s for 18 matches) ---");
    for f in 0..3usize {
        let total = (fac_wins[f] + fac_losses[f] + fac_draws[f]).max(1);
        let wr = (fac_wins[f] * 100) / total;
        println!(
            "  {:<9}: {:>2}W - {:>2}L - {:>2}D ({:>3}% WR) | Avg VP Diff: {:>+5} | By Map [Fulda:{}W, Forest:{}W, Airfield:{}W]",
            FACTION_META[f].code,
            fac_wins[f], fac_losses[f], fac_draws[f], wr,
            fac_vp_diff[f] / total as i64,
            map_fac_wins[0][f], map_fac_wins[1][f], map_fac_wins[2][f],
        );
    }
    println!("\n--- HEAD-TO-HEAD MATRIX (Row Beats Col, out of 6 matches each) ---");
    println!("             AEGIS  FERRUM  CHIMERA");
    for a in 0..3usize {
        println!(
            "  {:<9}   {:>2}      {:>2}      {:>2}",
            FACTION_META[a].code, pair_wins[a][0], pair_wins[a][1], pair_wins[a][2]
        );
    }

    println!("\n--- COMBAT UNIT COST-EFFICIENCY OUTLIERS (REQ-Killed / REQ-Lost; Utility Exempt!) ---");
    let mut rows: Vec<(usize, f64, UnitTelemetry)> = Vec::new();
    for (ut, st) in ut_stats.iter().enumerate() {
        let def = &UNIT_DEFS[ut];
        // Exempt pure utility/support/scout/transport roles from raw K/D outlier flags!
        let is_utility = def.is_supply || def.is_command || def.tab == TAB_REC || def.is_jammer
            || (def.traits & TRAIT_SMOKE_ARTY) != 0 || (def.traits & TRAIT_OVERSEER) != 0
            || def.transport_cap >= 2;
        if is_utility || st.spawned < 4 {
            continue;
        }
        let denom = st.req_lost.max(def.cost as i64);
        let eff = (st.req_dealt_val as f64) / (denom as f64);
        rows.push((ut, eff, *st));
    }
    rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    println!("  TOP PERFORMERS (check for OP > 2.6x):");
    for &(ut, eff, st) in rows.iter().take(12) {
        let d = &UNIT_DEFS[ut];
        let flag = if eff >= 2.6 { "!! OP ??" } else { "   OK   " };
        println!(
            "    [{flag}] [{:>2}] {:<8} {:<5} {:<20} | Cost:{:>3} | Spw:{:>3} Lost:{:>3} Kill:{:>3} | Eff:{:>5.2}x",
            ut, FACTION_META[d.faction as usize].code, d.code, d.name, d.cost, st.spawned, st.lost, st.kills_est, eff
        );
    }
    println!("  LOWEST PERFORMERS (check for Role-Fail < 0.35x):");
    for &(ut, eff, st) in rows.iter().rev().take(12) {
        let d = &UNIT_DEFS[ut];
        let flag = if eff <= 0.35 { "!! LOW ??" } else { "   OK    " };
        println!(
            "    [{flag}] [{:>2}] {:<8} {:<5} {:<20} | Cost:{:>3} | Spw:{:>3} Lost:{:>3} Kill:{:>3} | Eff:{:>5.2}x",
            ut, FACTION_META[d.faction as usize].code, d.code, d.name, d.cost, st.spawned, st.lost, st.kills_est, eff
        );
    }
}

fn run_economy_ap_avail_audit() {
    println!("\n=============================================================================");
    println!(" STAGE C: AP-SLOT, CARD REQ COST, AVAILABILITY & COMMAND POOL ECONOMY AUDIT");
    println!("=============================================================================");
    for fac in 0..NUM_LAUNCH_FACTIONS as u8 {
        let deck = ArmyDeck::starter_deck(fac);
        let meta = &FACTION_META[fac as usize];
        let mut total_req_pool = 0i64;
        let mut total_cmd_avail = 0u32;
        let mut tab_ap = [0u16; NUM_TABS];
        let mut tab_units = [0u32; NUM_TABS];
        let mut tab_req = [0i64; NUM_TABS];
        let mut tab_cnt = [0usize; NUM_TABS];
        for c in &deck.cards {
            let t = c.tab() as usize;
            let sc = deck.slot_cost(c.tab(), tab_cnt[t]).unwrap_or(0) as u16;
            tab_cnt[t] += 1;
            tab_ap[t] += sc;
            let av = c.availability() as u32;
            tab_units[t] += av;
            let val = (c.deploy_cost() as i64) * (av as i64);
            tab_req[t] += val;
            total_req_pool += val;
            if UNIT_DEFS[c.unit_type as usize].is_command {
                total_cmd_avail += av;
            }
        }
        let max_cmd_possible: u32 = UNIT_DEFS
            .iter()
            .filter(|d| d.faction == fac && d.is_command)
            .map(|d| (d.max_cards as u32) * (d.avail_by_vet.iter().copied().max().unwrap_or(0) as u32))
            .sum();
        println!(
            "\n  [{}] {} | AP:{}/50 | Cards:{} | Units:{} | PoolValue:{} REQ ({:.0} REQ/AP) | Starter CVs:{} (Max Deck CVs:{})",
            meta.code,
            deck.name,
            deck.used_ap(),
            deck.cards.len(),
            deck.total_units(),
            total_req_pool,
            (total_req_pool as f64) / (deck.used_ap().max(1) as f64),
            total_cmd_avail,
            max_cmd_possible
        );
        for t in 0..NUM_TABS {
            println!(
                "    {:<5}: {:>2}/{} slots | {:>2} AP | {:>3} units | {:>5} REQ pool | Avg {:>4} REQ/AP",
                TAB_NAMES[t],
                tab_cnt[t],
                meta.slot_costs[t].len(),
                tab_ap[t],
                tab_units[t],
                tab_req[t],
                if tab_ap[t] > 0 { tab_req[t] / (tab_ap[t] as i64) } else { 0 }
            );
        }
    }
}

fn run_tactical_proof_suite() {
    println!("\n=============================================================================");
    println!(" STAGE E: EMPIRICAL TACTICAL DOCTRINE & STEALTH PROOFS (LAWS T1 - T9)");
    println!("=============================================================================");

    let mut passed = 0usize;
    let mut total = 0usize;

    // -------------------------------------------------------------------------
    // E1 (Law T1): Anti-Trickle Wave vs 1-by-1 Piece-Meal Feeding!
    // -------------------------------------------------------------------------
    println!("\n[E1] LAW T1 — ANTI-TRICKLE WAVE (4x-5x Wave Together vs Sent 1-by-1 into 3x Defenders):");
    for &(fac_name, atk_ut, def_ut, n_atk) in &[
        ("AEGIS  (4x PKP vs 3x PKP)", 13u8, 13u8, 4usize),
        ("FERRUM (5x T72 vs 3x T72)", 49u8, 49u8, 5usize),
        ("CHIMERA (4x REP vs 3x REP)", 66u8, 66u8, 4usize),
    ] {
        // Wave: all attackers advance together
        let mut wave_blues = Vec::with_capacity(n_atk);
        for k in 0..n_atk {
            let y_off = (k as i32) * 4 - ((n_atk as i32 - 1) * 2);
            wave_blues.push((atk_ut, 88, 120 + y_off, 1));
        }
        let wave = run_duel(
            0xE100 + atk_ut as u32,
            TERRAIN_OPEN,
            &wave_blues,
            &[(def_ut, 108, 116, 1), (def_ut, 108, 120, 1), (def_ut, 108, 124, 1)],
            None,
            560,
            None,
            Some(108),
        );
        // Trickle: send 1 attacker every 120 ticks into the same 3 defenders!
        let mut s = setup_arena(0xE150 + atk_ut as u32, TERRAIN_OPEN);
        let mut d_ids = Vec::new();
        for &dy in &[116, 120, 124] {
            let d = s.spawn_unit(1, def_ut, 108 * TILE_FP, dy * TILE_FP, 1) as usize;
            s.u_heading[d] = 128;
            s.u_turret_heading[d] = 128;
            d_ids.push(d);
        }
        let mut sim = Simulation::new();
        sim.enable_red_ai = false;
        sim.emit_visual_events = false;
        let mut a_ids = Vec::new();
        for t in 0..1020 {
            let mut cmds = Vec::new();
            if t % 195 == 0 && a_ids.len() < n_atk {
                let a = s.spawn_unit(0, atk_ut, 88 * TILE_FP, 120 * TILE_FP, 1) as usize;
                s.u_heading[a] = 0;
                s.u_turret_heading[a] = 0;
                a_ids.push(a);
                cmds.push(Command::move_units(0, vec![a as u16], 108 * TILE_FP, 120 * TILE_FP, 1));
            }
            sim.step_tick(&mut s, &cmds);
            if d_ids.iter().all(|&id| s.u_active[id] == 0) { break; }
        }
        let trk_atk_alive = a_ids.iter().filter(|&&id| s.u_active[id] != 0).count();
        let trk_def_alive = d_ids.iter().filter(|&&id| s.u_active[id] != 0).count();
        let ok = wave.blue_alive > trk_atk_alive && wave.red_alive < trk_def_alive;
        total += 1;
        if ok { passed += 1; }
        println!(
            "  [{}] {:<28} | WAVE: {}A vs {}D ({:>3}%:{:>3}% HP) | TRICKLE: {}A vs {}D",
            if ok { "PASS" } else { "FAIL" },
            fac_name, wave.blue_alive, wave.red_alive, wave.blue_hp_pct, wave.red_hp_pct,
            trk_atk_alive, trk_def_alive
        );
    }

    // -------------------------------------------------------------------------
    // E2 (Laws T2 & T3): Outnumbered 1v2 in Open (LOSE) vs 3F Building / Dense Woods (ADVANTAGE)!
    // -------------------------------------------------------------------------
    println!("\n[E2] LAWS T2 & T3 — 1v2 OUTNUMBERED IN OPEN vs 3F BUILDING & DENSE WOODS:");
    for &(label, ut) in &[
        ("AEGIS PKP", 13u8),
        ("FERRUM RIVET-HUSKS", 35u8),
        ("CHIMERA REP", 66u8),
    ] {
        // Open 1v2
        let open = run_duel(
            0xE200 + ut as u32,
            TERRAIN_OPEN,
            &[(ut, 94, 120, 1)],
            &[(ut, 102, 118, 1), (ut, 102, 122, 1)],
            None,
            420,
            Some(95),
            None,
        );
        // 3F Building 1v2 (Defender garrisoned inside 3F spire vs 2 open attackers!)
        let mut sb = setup_arena(0xE240 + ut as u32, TERRAIN_OPEN);
        let b = sb.register_building(92, 119, 2, 2, 3, 0, 620);
        sb.terrain_ver += 1;
        let db = sb.spawn_unit(0, ut, 92 * TILE_FP, 120 * TILE_FP, 1) as usize;
        sb.garrison_unit_into_building(db, b as usize);
        let a1 = sb.spawn_unit(1, ut, 100 * TILE_FP, 118 * TILE_FP, 1) as usize;
        let a2 = sb.spawn_unit(1, ut, 100 * TILE_FP, 122 * TILE_FP, 1) as usize;
        let mut sim_b = Simulation::new();
        sim_b.enable_red_ai = false;
        sim_b.emit_visual_events = false;
        let cmds_b = [Command::move_units(1, vec![a1 as u16, a2 as u16], 94 * TILE_FP, 120 * TILE_FP, 1)];
        for t in 0..520 {
            sim_b.step_tick(&mut sb, if t == 0 { &cmds_b } else { &[] });
            if sb.u_active[db] == 0 || (sb.u_active[a1] == 0 && sb.u_active[a2] == 0) { break; }
        }
        let bldg_d_hp = if sb.u_active[db] != 0 { (sb.u_hp[db].max(0) as i32 * 100) / sb.u_max_hp[db].max(1) as i32 } else { 0 };
        let bldg_a_hp = (((if sb.u_active[a1] != 0 { sb.u_hp[a1].max(0) } else { 0 })
            + (if sb.u_active[a2] != 0 { sb.u_hp[a2].max(0) } else { 0 })) as i32 * 100)
            / ((sb.u_max_hp[a1] + sb.u_max_hp[a2]).max(1) as i32);

        // Dense Woods 1v2 (Defender on treeline edge vs 2 attackers in open!)
        let woods = run_duel(
            0xE280 + ut as u32,
            TERRAIN_OPEN,
            &[(ut, 94, 120, 1)],
            &[(ut, 102, 118, 1), (ut, 102, 122, 1)],
            Some((90, 94)),
            520,
            Some(95),
            None,
        );

        let open_net = open.blue_hp_pct - open.red_hp_pct;
        let bldg_net = bldg_d_hp - bldg_a_hp;
        let woods_net = woods.blue_hp_pct - woods.red_hp_pct;
        let ok = open.blue_alive == 0 && bldg_net > open_net + 45 && woods_net > open_net + 25;
        total += 1;
        if ok { passed += 1; }
        println!(
            "  [{}] {:<20} | OPEN 1v2: {:>3}%:{:>3}% | 3F BLDG 1v2: {:>3}%:{:>3}% (swing {:>+4}) | WOODS 1v2: {:>3}%:{:>3}% (swing {:>+4})",
            if ok { "PASS" } else { "FAIL" },
            label, open.blue_hp_pct, open.red_hp_pct,
            bldg_d_hp, bldg_a_hp, bldg_net - open_net,
            woods.blue_hp_pct, woods.red_hp_pct, woods_net - open_net
        );
    }

    // -------------------------------------------------------------------------
    // E3 (Law T4): Fighting Weaker Hard-Counters While Outnumbered (1v2 / 1v3)!
    // -------------------------------------------------------------------------
    println!("\n[E3] LAW T4 — OUTNUMBERED HARD-COUNTER WINS (Proving Matchup Calculus):");
    #[allow(clippy::type_complexity)]
    let counter_cases: [(&str, Vec<(u8, i32, i32, u8)>, Vec<(u8, i32, i32, u8)>, Option<(usize, usize)>); 5] = [
        (
            "1x PALADIN MBT vs 3x PKP RIFLES (Open)",
            vec![(19, 92, 120, 1)],
            vec![(13, 108, 116, 1), (13, 108, 120, 1), (13, 108, 124, 1)],
            None,
        ),
        (
            "1x PIKE SAM vs 2x WASP GUNSHIPS",
            vec![(59, 92, 120, 1)],
            vec![(61, 118, 117, 1), (61, 118, 123, 1)],
            None,
        ),
        (
            "1x ARBITER HMG vs 2x RIVET-HUSKS (Open)",
            vec![(15, 92, 120, 1)],
            vec![(35, 106, 118, 1), (35, 106, 122, 1)],
            None,
        ),
        (
            "1x BOAR IFV vs 2x RIVET-HUSKS (Open)",
            vec![(43, 92, 120, 1)],
            vec![(35, 106, 118, 1), (35, 106, 122, 1)],
            None,
        ),
        (
            "2x SENTINEL ATGM (Woods) vs 2x T72 MBT",
            vec![(14, 90, 117, 1), (14, 90, 123, 1)],
            vec![(49, 116, 118, 1), (49, 116, 122, 1)],
            Some((84, 90)),
        ),
    ];
    for (k, (label, blues, reds, forest)) in counter_cases.iter().enumerate() {
        let res = run_duel(
            0xE300 + k as u32,
            TERRAIN_OPEN,
            blues,
            reds,
            *forest,
            560,
            Some(94),
            None,
        );
        let mul = matchup_multiplier_pct(
            &UNIT_DEFS[blues[0].0 as usize],
            &UNIT_DEFS[reds[0].0 as usize],
            false,
            false,
        );
        let ok = res.blue_alive > 0 && res.red_alive == 0;
        total += 1;
        if ok { passed += 1; }
        println!(
            "  [{}] {:<40} | Matchup:{:>3}% | B: {}u ({:>3}% HP) vs R: {}u ({:>3}% HP) in {:>3}t",
            if ok { "PASS" } else { "FAIL" },
            label, mul, res.blue_alive, res.blue_hp_pct, res.red_alive, res.red_hp_pct, res.ticks
        );
    }

    // -------------------------------------------------------------------------
    // E4 (Laws T8 & T9): WARNO Stealth Mode [H], Cover Concealment, Recon Zero-AoC & Strict CV Contest!
    // -------------------------------------------------------------------------
    println!("\n[E4] LAWS T8 & T9 — COVER CONCEALMENT, [H] STEALTH MODE, WARNO RECON & ZERO INFLUENCE:");
    let measure_spot = |seed: u32, hider_ut: u8, in_bldg: bool, in_woods: bool, stealth_on: bool, seeker_ut: u8| -> i32 {
        let mut s = setup_arena(seed, TERRAIN_OPEN);
        if in_woods {
            for y in 116..=124 {
                for x in 86..=90 {
                    s.tile_type[y * MAP_W + x] = TERRAIN_DENSE_COVER;
                }
            }
            s.terrain_ver += 1;
        }
        let b_id = if in_bldg {
            let b = s.register_building(89, 119, 2, 2, 2, 0, 420);
            s.terrain_ver += 1;
            b
        } else {
            -1
        };
        let h = s.spawn_unit(0, hider_ut, 90 * TILE_FP, 120 * TILE_FP, 1) as usize;
        if b_id >= 0 {
            s.garrison_unit_into_building(h, b_id as usize);
        }
        let sk = s.spawn_unit(1, seeker_ut, 118 * TILE_FP, 120 * TILE_FP, 1) as usize;
        s.u_ammo[h] = 0;
        s.u_ammo[sk] = 0;
        let mut sim = Simulation::new();
        sim.enable_red_ai = false;
        sim.emit_visual_events = false;
        let mut c0 = vec![Command::move_units(1, vec![sk as u16], 90 * TILE_FP, 120 * TILE_FP, 0)];
        if stealth_on {
            c0.push(Command::toggle_stealth(0, vec![h as u16], 1));
        }
        let mut spot_d = 0i32;
        for t in 0..420 {
            sim.step_tick(&mut s, if t == 0 { &c0 } else { &[] });
            let d = ((s.u_x[sk] - s.u_x[h]) >> FP_SHIFT).abs();
            if spot_d == 0 && (s.u_spotted[h] & 2) != 0 {
                spot_d = d;
                break;
            }
            if d <= 20 { break; }
        }
        spot_d
    };

    let d_open = measure_spot(0xE401, 13, false, false, false, 13);
    let d_woods = measure_spot(0xE402, 13, false, true, false, 13);
    let d_bldg = measure_spot(0xE403, 13, true, false, false, 13);
    let d_bldg_stl = measure_spot(0xE404, 13, true, false, true, 13);
    let d_snp_bldg_stl = measure_spot(0xE405, 3, true, false, true, 13);
    let d_owl_mbt = measure_spot(0xE406, 75, false, false, false, 19);
    let d_owl_radar = measure_spot(0xE407, 75, false, false, false, 27);
    let ok_cov = d_open > d_woods && d_woods >= d_bldg && d_bldg > d_bldg_stl && d_bldg_stl <= 46 && d_snp_bldg_stl <= 32;
    let ok_owl = d_owl_mbt <= 245 && d_owl_radar >= 380 && (d_owl_radar - d_owl_mbt) >= 140;
    total += 2;
    if ok_cov { passed += 1; }
    if ok_owl { passed += 1; }
    println!(
        "  [{}] PKP Spot Dist vs PKP: Open={:>3}px -> Woods={:>3}px -> Bldg={:>3}px -> Bldg+[H]Stealth={:>3}px | SNP Bldg+[H]={:>3}px",
        if ok_cov { "PASS" } else { "FAIL" },
        d_open, d_woods, d_bldg, d_bldg_stl, d_snp_bldg_stl
    );
    println!(
        "  [{}] CHIMERA OWL Stealth-Air Spot Dist: vs Non-Radar MBT={:>3}px | vs Active Radar AA={:>3}px",
        if ok_owl { "PASS" } else { "FAIL" },
        d_owl_mbt, d_owl_radar
    );

    // Zero-influence check for Recon & [H] Stealth units inside enemy Control Zone!
    let mut sess = GameSession::new_on_map(0xE410, 0, 0);
    sess.sim.enable_red_ai = false;
    sess.sim.emit_visual_events = false;
    for i in 0..MAX_UNITS {
        if sess.state.u_active[i] != 0 {
            if sess.state.u_garrison_bldg[i] >= 0 {
                sess.state.evacuate_unit_from_building(i, 40 * TILE_FP, 40 * TILE_FP);
            }
            sess.state.u_active[i] = 0;
        }
    }
    sess.state.unit_alive = 0;
    sess.state.sec_owner = [0, -1, 0, -1, 1];
    sess.state.sec_cap = [100, 0, 100, 0, -100];
    sess.state.sec_contested = [0; NUM_SECTORS];
    sess.state.aoc_val.fill(0);
    let r_snp = sess.state.spawn_unit(1, 3, 130 * TILE_FP, 122 * TILE_FP, 1) as usize;
    let r_cv = sess.state.spawn_unit(1, 8, 132 * TILE_FP, 122 * TILE_FP, 1) as usize;
    sess.enqueue_command(Command::toggle_stealth(1, vec![r_cv as u16], 1));
    for _ in 0..60 { sess.step_live(); }
    let ok_zero_inf = sess.state.sec_contested[2] == 0
        && sess.state.sec_force_red[2] == 0
        && sess.state.aoc_at_world(130 * TILE_PX, 122 * TILE_PX) >= 0;
    let _ = r_snp;
    total += 1;
    if ok_zero_inf { passed += 1; }
    println!(
        "  [{}] Recon + Stealthed CV inside Blue Bravo -> sec_contested={}, red_force={}, aoc_bravo={}",
        if ok_zero_inf { "PASS" } else { "FAIL" },
        sess.state.sec_contested[2], sess.state.sec_force_red[2],
        sess.state.aoc_at_world(130 * TILE_PX, 122 * TILE_PX)
    );
    println!("\n  >>> STAGE E RESULT: {passed}/{total} EMPIRICAL TACTICAL PROOFS PASSED!");
}

struct MatchSpec {
    seed: u32,
    map_id: usize,
    b_fac: u8,
    r_fac: u8,
    b_reg: usize,
    r_reg: usize,
    b_strat: u8,
    r_strat: u8,
    b_axis: u8,
    r_axis: u8,
    b_deploy: u8,
    r_deploy: u8,
    b_deck: ArmyDeck,
    r_deck: ArmyDeck,
}

struct MatchResult {
    map_id: usize,
    b_fac: u8,
    r_fac: u8,
    b_reg: usize,
    r_reg: usize,
    b_strat_eff: u8,
    r_strat_eff: u8,
    b_axis_eff: u8,
    r_axis_eff: u8,
    b_deploy_eff: u8,
    r_deploy_eff: u8,
    winner_team: i8, // 0=Blue, 1=Red, -1=Draw
    b_vp: i32,
    r_vp: i32,
    early_vp_600: [i32; 2],
    _ticks: i32,
    deploy_spend_pct: [i32; 2],
    deploy_reserve: [i32; 2],
    avg_unspent_req: [i32; 2],
    reinf_units: [i32; 2],
    end_alive: [i32; 2],
    cvs_lost: [i32; 2],
    ut_stats: [UnitTelemetry; NUM_UNIT_TYPES],
}

fn run_single_core_match(spec: &MatchSpec) -> MatchResult {
    let mut sess = GameSession::new_on_map(spec.seed, 1, spec.map_id as i32);
    sess.init_custom_match_with_diff(
        spec.seed,
        1, // Core Game Mode: Pre-Battle Deploy Phase -> Live Conquest!
        spec.map_id as i32,
        spec.b_deck.clone(),
        spec.r_deck.clone(),
        AI_DIFF_HARD,
    );
    sess.sim.emit_visual_events = false;
    sess.state.blue_ai = 1;
    sess.state.ai_strategy = [spec.b_strat, spec.r_strat];
    sess.state.ai_axis = [spec.b_axis, spec.r_axis];
    sess.state.ai_deploy_plan = [spec.b_deploy, spec.r_deploy];

    let b_strat_eff = resolve_team_strategy(&sess.state, 0);
    let r_strat_eff = resolve_team_strategy(&sess.state, 1);
    let b_axis_eff = resolve_team_axis(&sess.state, 0, b_strat_eff);
    let r_axis_eff = resolve_team_axis(&sess.state, 1, r_strat_eff);
    let b_deploy_eff = resolve_team_deploy_plan(&sess.state, 0);
    let r_deploy_eff = resolve_team_deploy_plan(&sess.state, 1);
    let req0 = sess.state.req;

    // Launch Battle -> runs BOTH Blue & Red Deploy-Phase AI (`run_deploy_phase_ai`) cleanly via Commands!
    sess.enqueue_command(Command::launch_battle());
    sess.step_live();

    let deploy_reserve = sess.state.req;
    let deploy_spend_pct = [
        (((req0[0] - deploy_reserve[0]).max(0) * 100) / req0[0].max(1)).clamp(0, 100),
        (((req0[1] - deploy_reserve[1]).max(0) * 100) / req0[1].max(1)).clamp(0, 100),
    ];

    let mut ut_stats = [UnitTelemetry::default(); NUM_UNIT_TYPES];
    let mut was_active = [false; MAX_UNITS];
    let mut prev_ut = [0u8; MAX_UNITS];
    let mut prev_team = [0u8; MAX_UNITS];
    for u in 0..MAX_UNITS {
        if sess.state.u_active[u] != 0 {
            was_active[u] = true;
            prev_ut[u] = sess.state.u_type[u];
            prev_team[u] = sess.state.u_team[u];
            ut_stats[prev_ut[u] as usize].spawned += 1;
        }
    }

    let mut unspent_sum = [0i64; 2];
    let mut unspent_samples = 0i64;
    let mut reinf_units = [0i32; 2];
    let mut cvs_lost = [0i32; 2];
    let mut early_vp_600 = [0i32; 2];
    let mut captured_600 = false;

    let max_ticks = 2200;
    for t in 0..max_ticks {
        if sess.state.winner != -1 {
            break;
        }
        sess.step_live();
        if t == 599 {
            early_vp_600 = sess.state.score;
            captured_600 = true;
        }
        if t % 100 == 0 {
            unspent_sum[0] += sess.state.req[0] as i64;
            unspent_sum[1] += sess.state.req[1] as i64;
            unspent_samples += 1;
        }
        for u in 0..MAX_UNITS {
            let now_act = sess.state.u_active[u] != 0;
            if now_act && !was_active[u] {
                let ut = sess.state.u_type[u];
                let tm = (sess.state.u_team[u] as usize) & 1;
                was_active[u] = true;
                prev_ut[u] = ut;
                prev_team[u] = sess.state.u_team[u];
                ut_stats[ut as usize].spawned += 1;
                reinf_units[tm] += 1;
            } else if !now_act && was_active[u] {
                let lost_ut = prev_ut[u] as usize;
                let tm = (prev_team[u] as usize) & 1;
                ut_stats[lost_ut].lost += 1;
                ut_stats[lost_ut].req_lost += UNIT_DEFS[lost_ut].cost as i64;
                if UNIT_DEFS[lost_ut].is_command {
                    cvs_lost[tm] += 1;
                }
                let killer_team = prev_team[u] ^ 1;
                let lx = sess.state.u_x[u] >> FP_SHIFT;
                let ly = sess.state.u_y[u] >> FP_SHIFT;
                let mut best_k: Option<(usize, i64)> = None;
                for k in 0..MAX_UNITS {
                    if sess.state.u_active[k] == 0 || sess.state.u_team[k] != killer_team { continue; }
                    let dx = ((sess.state.u_x[k] >> FP_SHIFT) - lx) as i64;
                    let dy = ((sess.state.u_y[k] >> FP_SHIFT) - ly) as i64;
                    let d2 = dx * dx + dy * dy;
                    let indirect_match = (sess.state.u_fire_pos_active[k] != 0 || sess.state.u_cb_ping_ttl[k] > 0)
                        && (UNIT_DEFS[sess.state.u_type[k] as usize].traits & TRAIT_INDIRECT_ARTY) != 0
                        && {
                            let fx = (sess.state.u_fire_pos_x[k] >> FP_SHIFT) - lx;
                            let fy = (sess.state.u_fire_pos_y[k] >> FP_SHIFT) - ly;
                            fx * fx + fy * fy <= 145 * 145
                        };
                    let sc = if indirect_match {
                        // Active firing indirect battery whose impact zone covers the kill gets credit!
                        if sess.state.u_cb_ping_ttl[k] > 0 { 0 } else { 15_000 }
                    } else if sess.state.u_target_unit[k] == u as i16 || sess.state.u_last_target[k] == u as i16 {
                        d2
                    } else {
                        d2 + 400_000
                    };
                    if best_k.is_none_or(|(_, bs)| sc < bs) {
                        best_k = Some((k, sc));
                    }
                }
                if let Some((ku, _)) = best_k {
                    let kut = sess.state.u_type[ku] as usize;
                    ut_stats[kut].kills_est += 1;
                    ut_stats[kut].req_dealt_val += UNIT_DEFS[lost_ut].cost as i64;
                }
                was_active[u] = false;
            }
        }
    }

    let b_vp = sess.state.score[0];
    let r_vp = sess.state.score[1];
    let winner_team: i8 = if sess.state.winner == 0 || (sess.state.winner == -1 && b_vp > r_vp + 60) {
        0
    } else if sess.state.winner == 1 || (sess.state.winner == -1 && r_vp > b_vp + 60) {
        1
    } else {
        -1
    };

    let mut end_alive = [0i32; 2];
    for u in 0..MAX_UNITS {
        if sess.state.u_active[u] != 0 {
            end_alive[(sess.state.u_team[u] as usize) & 1] += 1;
        }
    }

    if !captured_600 {
        early_vp_600 = sess.state.score;
    }

    MatchResult {
        map_id: spec.map_id,
        b_fac: spec.b_fac,
        r_fac: spec.r_fac,
        b_reg: spec.b_reg,
        r_reg: spec.r_reg,
        b_strat_eff,
        r_strat_eff,
        b_axis_eff,
        r_axis_eff,
        b_deploy_eff,
        r_deploy_eff,
        winner_team,
        b_vp,
        r_vp,
        early_vp_600,
        _ticks: sess.state.tick,
        deploy_spend_pct,
        deploy_reserve,
        avg_unspent_req: [
            (unspent_sum[0] / unspent_samples.max(1)) as i32,
            (unspent_sum[1] / unspent_samples.max(1)) as i32,
        ],
        reinf_units,
        end_alive,
        cvs_lost,
        ut_stats,
    }
}

fn run_parallel_matches(specs: &[MatchSpec]) -> Vec<MatchResult> {
    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 12))
        .unwrap_or(4);
    let chunk_sz = specs.len().div_ceil(n_threads).max(1);
    let mut all_out: Vec<Vec<MatchResult>> = Vec::new();
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for chunk in specs.chunks(chunk_sz) {
            handles.push(scope.spawn(move || {
                chunk.iter().map(run_single_core_match).collect::<Vec<_>>()
            }));
        }
        for h in handles {
            all_out.push(h.join().expect("match worker thread panicked"));
        }
    });
    all_out.into_iter().flatten().collect()
}

fn run_grand_regiment_and_strategy_tournament() {
    const N_REGS: usize = OFFICIAL_REGIMENTS_PER_FACTION;
    println!("\n=============================================================================");
    println!(" STAGE D: {}-REGIMENT ({}/FACTION) + 5x5 STRATEGY CORE-MODE GRAND TOURNAMENT", N_REGS * 3, N_REGS);
    println!("=============================================================================");

    let regs: [Vec<ArmyDeck>; 3] = [
        ArmyDeck::faction_regiments(FACTION_AEGIS),
        ArmyDeck::faction_regiments(FACTION_FERRUM),
        ArmyDeck::faction_regiments(FACTION_CHIMERA),
    ];

    // Validate all Official Regiments first!
    for (f, fac_regs) in regs.iter().enumerate() {
        assert_eq!(fac_regs.len(), N_REGS, "Faction {f} must provide {N_REGS} distinct Regiments!");
        for (ri, d) in fac_regs.iter().enumerate() {
            if let Err(e) = d.validate() {
                panic!("Regiment [F{f} R{ri}] {} invalid: {e}", d.name);
            }
        }
    }

    // -------------------------------------------------------------------------
    // D1: Side-Swapped 30-Regiment Cross-Faction Round-Robin (Deploy + Live Conquest!)
    // -------------------------------------------------------------------------
    let mut d1_specs: Vec<MatchSpec> = Vec::with_capacity(3 * N_REGS * N_REGS * 2);
    let fac_pairs = [(0usize, 1usize), (1, 2), (2, 0)];
    for (pidx, &(fa, fb)) in fac_pairs.iter().enumerate() {
        for ra in 0..N_REGS {
            for rb in 0..N_REGS {
                for side in 0..2usize {
                    let map_id = (ra + rb + pidx + side) % NUM_MAPS;
                    let (b_fac, b_reg, r_fac, r_reg) = if side == 0 {
                        (fa as u8, ra, fb as u8, rb)
                    } else {
                        (fb as u8, rb, fa as u8, ra)
                    };
                    let seed = 0xD100_0000u32
                        + (pidx as u32) * 2000
                        + (ra as u32) * 64
                        + (rb as u32) * 4
                        + (side as u32);
                    d1_specs.push(MatchSpec {
                        seed,
                        map_id,
                        b_fac,
                        r_fac,
                        b_reg,
                        r_reg,
                        b_strat: AI_STRAT_AUTO,
                        r_strat: AI_STRAT_AUTO,
                        b_axis: AI_AXIS_AUTO,
                        r_axis: AI_AXIS_AUTO,
                        b_deploy: AI_DEPLOY_AUTO,
                        r_deploy: AI_DEPLOY_AUTO,
                        b_deck: regs[b_fac as usize][b_reg].clone(),
                        r_deck: regs[r_fac as usize][r_reg].clone(),
                    });
                }
            }
        }
    }

    let t0 = Instant::now();
    let d1_res = run_parallel_matches(&d1_specs);
    let el1 = t0.elapsed().as_secs_f64();

    let mut fac_w = [0i32; 3];
    let mut fac_l = [0i32; 3];
    let mut fac_d = [0i32; 3];
    let mut fac_vp = [0i64; 3];
    let mut map_fw = [[0i32; 3]; 3];
    let mut pair_w = [[0i32; 3]; 3];
    let mut side_w = [0i32; 2];

    // Per-Regiment [fac][reg_idx] telemetry (including Blue/Red side splits & per-Map wins!)
    let mut reg_w = [[0i32; N_REGS]; 3];
    let mut reg_l = [[0i32; N_REGS]; 3];
    let mut reg_d = [[0i32; N_REGS]; 3];
    let mut reg_bw = [[0i32; N_REGS]; 3];
    let mut reg_rw = [[0i32; N_REGS]; 3];
    let mut reg_map_w = [[[0i32; NUM_MAPS]; N_REGS]; 3];
    let mut reg_map_n = [[[0i32; NUM_MAPS]; N_REGS]; 3];
    let mut reg_vp = [[0i64; N_REGS]; 3];
    let mut reg_dep_pct = [[0i64; N_REGS]; 3];
    let mut reg_dep_res = [[0i64; N_REGS]; 3];
    let mut reg_unspent = [[0i64; N_REGS]; 3];
    let mut reg_reinf = [[0i64; N_REGS]; 3];
    let mut reg_alive = [[0i64; N_REGS]; 3];
    let mut reg_cv_lost = [[0i64; N_REGS]; 3];
    let mut reg_strat = [[0u8; N_REGS]; 3];
    let mut ut_all = [UnitTelemetry::default(); NUM_UNIT_TYPES];

    for r in &d1_res {
        let bf = r.b_fac as usize;
        let rf = r.r_fac as usize;
        let diff = (r.b_vp - r.r_vp) as i64;
        fac_vp[bf] += diff;
        fac_vp[rf] -= diff;
        reg_vp[bf][r.b_reg] += diff;
        reg_vp[rf][r.r_reg] -= diff;
        reg_strat[bf][r.b_reg] = r.b_strat_eff;
        reg_strat[rf][r.r_reg] = r.r_strat_eff;
        reg_map_n[bf][r.b_reg][r.map_id] += 1;
        reg_map_n[rf][r.r_reg][r.map_id] += 1;

        reg_dep_pct[bf][r.b_reg] += r.deploy_spend_pct[0] as i64;
        reg_dep_pct[rf][r.r_reg] += r.deploy_spend_pct[1] as i64;
        reg_dep_res[bf][r.b_reg] += r.deploy_reserve[0] as i64;
        reg_dep_res[rf][r.r_reg] += r.deploy_reserve[1] as i64;
        reg_unspent[bf][r.b_reg] += r.avg_unspent_req[0] as i64;
        reg_unspent[rf][r.r_reg] += r.avg_unspent_req[1] as i64;
        reg_reinf[bf][r.b_reg] += r.reinf_units[0] as i64;
        reg_reinf[rf][r.r_reg] += r.reinf_units[1] as i64;
        reg_alive[bf][r.b_reg] += r.end_alive[0] as i64;
        reg_alive[rf][r.r_reg] += r.end_alive[1] as i64;
        reg_cv_lost[bf][r.b_reg] += r.cvs_lost[0] as i64;
        reg_cv_lost[rf][r.r_reg] += r.cvs_lost[1] as i64;

        match r.winner_team {
            0 => {
                side_w[0] += 1;
                fac_w[bf] += 1;
                fac_l[rf] += 1;
                map_fw[r.map_id][bf] += 1;
                pair_w[bf][rf] += 1;
                reg_w[bf][r.b_reg] += 1;
                reg_bw[bf][r.b_reg] += 1;
                reg_map_w[bf][r.b_reg][r.map_id] += 1;
                reg_l[rf][r.r_reg] += 1;
            }
            1 => {
                side_w[1] += 1;
                fac_w[rf] += 1;
                fac_l[bf] += 1;
                map_fw[r.map_id][rf] += 1;
                pair_w[rf][bf] += 1;
                reg_w[rf][r.r_reg] += 1;
                reg_rw[rf][r.r_reg] += 1;
                reg_map_w[rf][r.r_reg][r.map_id] += 1;
                reg_l[bf][r.b_reg] += 1;
            }
            _ => {
                fac_d[bf] += 1;
                fac_d[rf] += 1;
                reg_d[bf][r.b_reg] += 1;
                reg_d[rf][r.r_reg] += 1;
            }
        }
        for ut in 0..NUM_UNIT_TYPES {
            ut_all[ut].spawned += r.ut_stats[ut].spawned;
            ut_all[ut].lost += r.ut_stats[ut].lost;
            ut_all[ut].kills_est += r.ut_stats[ut].kills_est;
            ut_all[ut].req_lost += r.ut_stats[ut].req_lost;
            ut_all[ut].req_dealt_val += r.ut_stats[ut].req_dealt_val;
        }
    }

    println!("\n[D1] {}-MATCH SIDE-SWAPPED {}-REGIMENT CROSS-FACTION ROUND-ROBIN ({el1:.1}s, Blue {}W vs Red {}W):", d1_res.len(), N_REGS * 3, side_w[0], side_w[1]);
    for f in 0..3usize {
        let tot = (fac_w[f] + fac_l[f] + fac_d[f]).max(1);
        let wr = ((fac_w[f] * 100) + (fac_d[f] * 50)) / tot;
        println!(
            "  {:<9}: {:>3}W - {:>3}L - {:>2}D ({:>3}% Score) | Avg VP: {:>+5} | Maps [Fulda:{:>2}W, Forest:{:>2}W, Airfield:{:>2}W]",
            FACTION_META[f].code, fac_w[f], fac_l[f], fac_d[f], wr,
            fac_vp[f] / tot as i64,
            map_fw[0][f], map_fw[1][f], map_fw[2][f]
        );
    }
    println!("\n  Head-to-Head Wins (out of {} side-swapped matches per pair):", N_REGS * N_REGS * 2);
    println!("               AEGIS  FERRUM  CHIMERA");
    for a in 0..3usize {
        println!("    {:<9}   {:>3}     {:>3}     {:>3}", FACTION_META[a].code, pair_w[a][0], pair_w[a][1], pair_w[a][2]);
    }

    println!("\n  ALL {} REGIMENTS LEADERBOARD ({} matches each | Per-Map, Economy & Army Health):", N_REGS * 3, N_REGS * 4);
    println!("  FAC      REGIMENT               STRAT        W-L-D   B/R-W   WR   VP   M0/M1/M2   DEP% RES REQ REINF END-U CVL");
    for f in 0..3usize {
        for ri in 0..N_REGS {
            let tot = (reg_w[f][ri] + reg_l[f][ri] + reg_d[f][ri]).max(1);
            let wr = ((reg_w[f][ri] * 100) + (reg_d[f][ri] * 50)) / tot;
            let m0p = (reg_map_w[f][ri][0] * 100) / reg_map_n[f][ri][0].max(1);
            let m1p = (reg_map_w[f][ri][1] * 100) / reg_map_n[f][ri][1].max(1);
            let m2p = (reg_map_w[f][ri][2] * 100) / reg_map_n[f][ri][2].max(1);
            println!(
                "  {:<8} {:<22} {:<11} {:>2}-{:>2}-{:>1} {:>2}/{:>2}  {:>3}% {:>+5} {:>2}/{:>2}/{:>2}%  {:>3}% {:>3} {:>3} {:>4}  {:>4} {:>3.1}",
                FACTION_META[f].code,
                regs[f][ri].name,
                AI_STRAT_NAMES[(reg_strat[f][ri] as usize).min(NUM_AI_STRATS - 1)],
                reg_w[f][ri], reg_l[f][ri], reg_d[f][ri],
                reg_bw[f][ri], reg_rw[f][ri],
                wr,
                reg_vp[f][ri] / tot as i64,
                m0p.min(99), m1p.min(99), m2p.min(99),
                reg_dep_pct[f][ri] / tot as i64,
                reg_dep_res[f][ri] / tot as i64,
                reg_unspent[f][ri] / tot as i64,
                reg_reinf[f][ri] / tot as i64,
                reg_alive[f][ri] / tot as i64,
                (reg_cv_lost[f][ri] as f64) / (tot as f64),
            );
        }
    }

    // Combat Unit Outliers across all 216 matches
    println!("\n  TOP & LOWEST COMBAT UNIT EFFICIENCY ACROSS 216 MATCHES (Utility Exempt):");
    let mut rows: Vec<(usize, f64, UnitTelemetry)> = Vec::new();
    for (ut, st) in ut_all.iter().enumerate() {
        let def = &UNIT_DEFS[ut];
        let is_utility = def.is_supply || def.is_command || def.tab == TAB_REC || def.is_jammer
            || (def.traits & TRAIT_SMOKE_ARTY) != 0 || (def.traits & TRAIT_OVERSEER) != 0
            || def.transport_cap >= 2;
        if is_utility || st.spawned < 16 { continue; }
        let denom = st.req_lost.max(def.cost as i64);
        let eff = (st.req_dealt_val as f64) / (denom as f64);
        rows.push((ut, eff, *st));
    }
    rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    for &(ut, eff, st) in rows.iter().take(8) {
        let d = &UNIT_DEFS[ut];
        println!(
            "    [TOP {:>5.2}x] [{:>2}] {:<8} {:<5} {:<20} | Cost:{:>3} | Spw:{:>4} Lost:{:>4} Kill:{:>4}",
            eff, ut, FACTION_META[d.faction as usize].code, d.code, d.name, d.cost, st.spawned, st.lost, st.kills_est
        );
    }
    for &(ut, eff, st) in rows.iter().rev().take(8) {
        let d = &UNIT_DEFS[ut];
        println!(
            "    [LOW {:>5.2}x] [{:>2}] {:<8} {:<5} {:<20} | Cost:{:>3} | Spw:{:>4} Lost:{:>4} Kill:{:>4}",
            eff, ut, FACTION_META[d.faction as usize].code, d.code, d.name, d.cost, st.spawned, st.lost, st.kills_est
        );
    }

    // -------------------------------------------------------------------------
    // D2: 180-Match Side-Swapped MAP x FACTION x STRATEGY Discovery Tournament!
    //     For every (Map 0..3) x (Faction 0..3) x (Strategy 1..5), play against BOTH enemy
    //     factions (running BALANCED baseline) from BOTH Blue (West) and Red (East) sides!
    //     Teases out exact map-specific optimal strategies per faction with zero side bias!
    // -------------------------------------------------------------------------
    let mut d2_specs: Vec<MatchSpec> = Vec::with_capacity(180);
    for map_id in 0..NUM_MAPS {
        for fac in 0..3usize {
            let foes = [(fac + 1) % 3, (fac + 2) % 3];
            for strat in 1..NUM_AI_STRATS as u8 {
                for (fi, &foe) in foes.iter().enumerate() {
                    // Use varied Regiment per faction (0 = balanced starter, 1..5 rotated by fi/map)
                    let my_reg = 0usize;
                    let foe_reg = (map_id + fi) % 3; // tests against diverse enemy regiments too!
                    for side in 0..2usize {
                        let (b_fac, r_fac, b_reg, r_reg, b_strat, r_strat) = if side == 0 {
                            (fac as u8, foe as u8, my_reg, foe_reg, strat, AI_STRAT_BALANCED)
                        } else {
                            (foe as u8, fac as u8, foe_reg, my_reg, AI_STRAT_BALANCED, strat)
                        };
                        let seed = 0xD200_0000u32
                            + (map_id as u32) * 10000
                            + (fac as u32) * 1000
                            + (strat as u32) * 100
                            + (fi as u32) * 10
                            + (side as u32);
                        d2_specs.push(MatchSpec {
                            seed,
                            map_id,
                            b_fac,
                            r_fac,
                            b_reg,
                            r_reg,
                            b_strat,
                            r_strat,
                            b_axis: AI_AXIS_AUTO,
                            r_axis: AI_AXIS_AUTO,
                            b_deploy: AI_DEPLOY_AUTO,
                            r_deploy: AI_DEPLOY_AUTO,
                            b_deck: regs[b_fac as usize][b_reg].clone(),
                            r_deck: regs[r_fac as usize][r_reg].clone(),
                        });
                    }
                }
            }
        }
    }

    let t1 = Instant::now();
    let d2_res = run_parallel_matches(&d2_specs);
    let el2 = t1.elapsed().as_secs_f64();

    // Aggregate [map][fac][strat] score & VP diff (strictly for the focal tested strategy side!)
    let mut mfs_w = [[[0i32; NUM_AI_STRATS]; 3]; NUM_MAPS];
    let mut mfs_d = [[[0i32; NUM_AI_STRATS]; 3]; NUM_MAPS];
    let mut mfs_n = [[[0i32; NUM_AI_STRATS]; 3]; NUM_MAPS];
    let mut mfs_vp = [[[0i64; NUM_AI_STRATS]; 3]; NUM_MAPS];

    let mut sw = [0i32; NUM_AI_STRATS];
    let mut sl = [0i32; NUM_AI_STRATS];
    let mut sd = [0i32; NUM_AI_STRATS];
    let mut svp = [0i64; NUM_AI_STRATS];
    let mut s_dep = [0i64; NUM_AI_STRATS];
    let mut s_res = [0i64; NUM_AI_STRATS];
    let mut s_req = [0i64; NUM_AI_STRATS];
    let mut s_reinf = [0i64; NUM_AI_STRATS];
    let mut d2_side_w = [0i32; 2];

    for (idx, r) in d2_res.iter().enumerate() {
        let side = idx & 1; // 0 = focal strategy was Blue, 1 = focal strategy was Red
        let (fac, st, won, drew, vpd, dep, res, req, reinf) = if side == 0 {
            (
                r.b_fac as usize,
                r.b_strat_eff as usize,
                r.winner_team == 0,
                r.winner_team == -1,
                (r.b_vp - r.r_vp) as i64,
                r.deploy_spend_pct[0] as i64,
                r.deploy_reserve[0] as i64,
                r.avg_unspent_req[0] as i64,
                r.reinf_units[0] as i64,
            )
        } else {
            (
                r.r_fac as usize,
                r.r_strat_eff as usize,
                r.winner_team == 1,
                r.winner_team == -1,
                (r.r_vp - r.b_vp) as i64,
                r.deploy_spend_pct[1] as i64,
                r.deploy_reserve[1] as i64,
                r.avg_unspent_req[1] as i64,
                r.reinf_units[1] as i64,
            )
        };
        if r.winner_team == 0 { d2_side_w[0] += 1; } else if r.winner_team == 1 { d2_side_w[1] += 1; }

        mfs_n[r.map_id][fac][st] += 1;
        mfs_vp[r.map_id][fac][st] += vpd;
        if won { mfs_w[r.map_id][fac][st] += 1; sw[st] += 1; }
        else if drew { mfs_d[r.map_id][fac][st] += 1; sd[st] += 1; }
        else { sl[st] += 1; }

        svp[st] += vpd;
        s_dep[st] += dep;
        s_res[st] += res;
        s_req[st] += req;
        s_reinf[st] += reinf;
    }

    println!("\n[D2] 180-MATCH SIDE-SWAPPED MAP x FACTION x STRATEGY DISCOVERY ({el2:.1}s, Blue {}W vs Red {}W):", d2_side_w[0], d2_side_w[1]);
    println!("  GLOBAL STRATEGY AVERAGES (36 side-swapped cross-faction matches each):");
    println!("  STRATEGY      W - L - D    WR    AVG-VP  DEP%  RES  LIVE-REQ  REINF");
    for s_idx in 1..NUM_AI_STRATS {
        let tot = (sw[s_idx] + sl[s_idx] + sd[s_idx]).max(1);
        let wr = ((sw[s_idx] * 100) + (sd[s_idx] * 50)) / tot;
        println!(
            "  {:<12} {:>2} - {:>2} - {:>2}  {:>3}%  {:>+6}   {:>3}%  {:>3}    {:>4}     {:>4}",
            AI_STRAT_NAMES[s_idx],
            sw[s_idx], sl[s_idx], sd[s_idx], wr,
            svp[s_idx] / tot as i64,
            s_dep[s_idx] / tot as i64,
            s_res[s_idx] / tot as i64,
            s_req[s_idx] / tot as i64,
            s_reinf[s_idx] / tot as i64,
        );
    }

    let map_labels = ["MAP 0: FULDA SPRAWL (Urban+Fields)", "MAP 1: BLACK FOREST (Dense Woods)", "MAP 2: BLACKOUT AIRFIELD (Open/Air)"];
    println!("\n  MAP-SPECIFIC OPTIMAL STRATEGY PER FACTION (Score% / AvgVP across 4 side-swapped matches per cell):");
    for m in 0..NUM_MAPS {
        println!("\n  --- {} ---", map_labels[m]);
        println!("    FACTION     BALANCED       BLITZ          ATTRITION      FLANK_RAID     COUNTER_TECH   -> BEST");
        for f in 0..3usize {
            let mut best_s = 1usize;
            let mut best_key = i64::MIN;
            let mut cells = Vec::new();
            for st in 1..NUM_AI_STRATS {
                let n = mfs_n[m][f][st].max(1);
                let wr = ((mfs_w[m][f][st] * 100) + (mfs_d[m][f][st] * 50)) / n;
                let avg_vp = mfs_vp[m][f][st] / n as i64;
                let key = (wr as i64) * 10_000 + avg_vp;
                if key > best_key {
                    best_key = key;
                    best_s = st;
                }
                cells.push(format!("{:>3}%({:>+5})", wr, avg_vp));
            }
            println!(
                "    {:<9}  {:<13}  {:<13}  {:<13}  {:<13}  {:<13}  -> {}",
                FACTION_META[f].code,
                cells[0], cells[1], cells[2], cells[3], cells[4],
                AI_STRAT_NAMES[best_s]
            );
        }
    }

    // -------------------------------------------------------------------------
    // D3: 180-Match Side-Swapped 6x6 OFFENSIVE vs DEFENSIVE MANEUVER AXIS TOURNAMENT!
    //     Pairs ALL 6 Operational Maneuver/Defense Plans (`CENTER`, `LEFT-FLANK`, `RIGHT-FLANK`,
    //     `PINCER`, `DEF-DEPTH`, `FLANK-DENY`) against EVERY OTHER PLAN across all 3 Maps &
    //     from BOTH Blue (West) and Red (East) sides!
    //     Answers directly:
    //       1) Does Center Drive, Left Flank, Right Flank, or Pincer win best on each Map & Side?
    //       2) Which Defensive Counter (`DEF-DEPTH` / `FLANK-DENY`) beats which Offensive Maneuver?
    // -------------------------------------------------------------------------
    let mut d3_specs: Vec<MatchSpec> = Vec::with_capacity(180);
    for a1 in 1..NUM_AI_AXES as u8 {
        for a2 in 1..NUM_AI_AXES as u8 {
            if a1 == a2 { continue; }
            for map_id in 0..NUM_MAPS {
                // Rotate factions symmetrically across pairs; mirrored starter regiments isolate pure maneuver!
                let fac = ((a1 as usize + a2 as usize + map_id) % 3) as u8;
                let seed = 0xD300_0000u32 + (a1 as u32) * 1000 + (a2 as u32) * 100 + (map_id as u32);
                d3_specs.push(MatchSpec {
                    seed,
                    map_id,
                    b_fac: fac,
                    r_fac: fac,
                    b_reg: 0,
                    r_reg: 0,
                    b_strat: AI_STRAT_BALANCED,
                    r_strat: AI_STRAT_BALANCED,
                    b_axis: a1,
                    r_axis: a2,
                    b_deploy: AI_DEPLOY_AUTO,
                    r_deploy: AI_DEPLOY_AUTO,
                    b_deck: regs[fac as usize][0].clone(),
                    r_deck: regs[fac as usize][0].clone(),
                });
            }
        }
    }

    let t2 = Instant::now();
    let d3_res = run_parallel_matches(&d3_specs);
    let el3 = t2.elapsed().as_secs_f64();

    let mut ax_w = [0i32; NUM_AI_AXES];
    let mut ax_l = [0i32; NUM_AI_AXES];
    let mut ax_d = [0i32; NUM_AI_AXES];
    let mut ax_vp = [0i64; NUM_AI_AXES];
    let mut ax_mat_w = [[0i32; NUM_AI_AXES]; NUM_AI_AXES];
    let mut ax_mat_n = [[0i32; NUM_AI_AXES]; NUM_AI_AXES];
    // Per-Map x Per-Side (0=Blue/West, 1=Red/East) x Per-Axis wins/games/VP!
    let mut ms_ax_w = [[[0i32; NUM_AI_AXES]; 2]; NUM_MAPS];
    let mut ms_ax_d = [[[0i32; NUM_AI_AXES]; 2]; NUM_MAPS];
    let mut ms_ax_n = [[[0i32; NUM_AI_AXES]; 2]; NUM_MAPS];
    let mut ms_ax_vp = [[[0i64; NUM_AI_AXES]; 2]; NUM_MAPS];
    // Per-Map x Per-Faction x Per-Axis wins/games/VP!
    let mut mf_ax_w = [[[0i32; NUM_AI_AXES]; 3]; NUM_MAPS];
    let mut mf_ax_d = [[[0i32; NUM_AI_AXES]; 3]; NUM_MAPS];
    let mut mf_ax_n = [[[0i32; NUM_AI_AXES]; 3]; NUM_MAPS];
    let mut mf_ax_vp = [[[0i64; NUM_AI_AXES]; 3]; NUM_MAPS];
    let mut d3_side_w = [0i32; 2];

    for r in &d3_res {
        let ba = r.b_axis_eff as usize;
        let ra = r.r_axis_eff as usize;
        let m = r.map_id;
        let f = r.b_fac as usize;
        let diff = (r.b_vp - r.r_vp) as i64;
        ax_vp[ba] += diff;
        ax_vp[ra] -= diff;
        ax_mat_n[ba][ra] += 1;
        ax_mat_n[ra][ba] += 1;
        ms_ax_n[m][0][ba] += 1;
        ms_ax_n[m][1][ra] += 1;
        ms_ax_vp[m][0][ba] += diff;
        ms_ax_vp[m][1][ra] -= diff;
        mf_ax_n[m][f][ba] += 1;
        mf_ax_n[m][f][ra] += 1;
        mf_ax_vp[m][f][ba] += diff;
        mf_ax_vp[m][f][ra] -= diff;

        match r.winner_team {
            0 => {
                d3_side_w[0] += 1;
                ax_w[ba] += 1; ax_l[ra] += 1;
                ax_mat_w[ba][ra] += 1;
                ms_ax_w[m][0][ba] += 1;
                mf_ax_w[m][f][ba] += 1;
            }
            1 => {
                d3_side_w[1] += 1;
                ax_w[ra] += 1; ax_l[ba] += 1;
                ax_mat_w[ra][ba] += 1;
                ms_ax_w[m][1][ra] += 1;
                mf_ax_w[m][f][ra] += 1;
            }
            _ => {
                ax_d[ba] += 1; ax_d[ra] += 1;
                ms_ax_d[m][0][ba] += 1;
                ms_ax_d[m][1][ra] += 1;
                mf_ax_d[m][f][ba] += 1;
                mf_ax_d[m][f][ra] += 1;
            }
        }
    }

    println!("\n[D3] 90-MATCH SIDE-SWAPPED 6x6 OFFENSIVE vs DEFENSIVE MANEUVER MATRIX ({el3:.1}s, Blue {}W vs Red {}W):", d3_side_w[0], d3_side_w[1]);
    println!("  DOCTRINE       TYPE         W - L - D    WR    AVG-VP");
    for a in 1..NUM_AI_AXES {
        let tot = (ax_w[a] + ax_l[a] + ax_d[a]).max(1);
        let wr = ((ax_w[a] * 100) + (ax_d[a] * 50)) / tot;
        let kind = if a <= 4 { "OFFENSIVE" } else { "DEFENSIVE" };
        println!(
            "  {:<13}  {:<10}  {:>2} - {:>2} - {:>2}  {:>3}%  {:>+6}",
            AI_AXIS_NAMES[a], kind, ax_w[a], ax_l[a], ax_d[a], wr, ax_vp[a] / tot as i64
        );
    }

    println!("\n  6x6 COUNTER-MATRIX (Row Win% vs Col across 6 side-swapped matches per pair):");
    println!("                 CTR   L-FLK R-FLK PNCR  DEF-D FLK-D");
    for a in 1..NUM_AI_AXES {
        print!("    {:<12}", AI_AXIS_NAMES[a]);
        for b in 1..NUM_AI_AXES {
            if a == b {
                print!("  --- ");
            } else {
                let pct = (ax_mat_w[a][b] * 100) / ax_mat_n[a][b].max(1);
                print!(" {:>3}% ", pct);
            }
        }
        println!();
    }

    println!("\n  MAP x SIDE (BLUE/WEST vs RED/EAST) OPTIMAL MANEUVER PLAN (Score% / AvgVP):");
    for m in 0..NUM_MAPS {
        println!("\n  --- {} ---", map_labels[m]);
        println!("    SIDE        CENTER        LEFT-FLANK    RIGHT-FLANK   PINCER        DEF-DEPTH     FLANK-DENY    -> BEST");
        for side in 0..2usize {
            let slbl = if side == 0 { "BLUE (WEST)" } else { "RED  (EAST)" };
            let mut best_a = 1usize;
            let mut best_k = i64::MIN;
            let mut cells = Vec::new();
            for a in 1..NUM_AI_AXES {
                let n = ms_ax_n[m][side][a].max(1);
                let wr = ((ms_ax_w[m][side][a] * 100) + (ms_ax_d[m][side][a] * 50)) / n;
                let vp = ms_ax_vp[m][side][a] / n as i64;
                let key = (wr as i64) * 10_000 + vp;
                if key > best_k { best_k = key; best_a = a; }
                cells.push(format!("{:>3}%({:>+4})", wr, vp));
            }
            println!(
                "    {:<11} {:<13} {:<13} {:<13} {:<13} {:<13} {:<13} -> {}",
                slbl, cells[0], cells[1], cells[2], cells[3], cells[4], cells[5], AI_AXIS_NAMES[best_a]
            );
        }
        println!("    FACTION     CENTER        LEFT-FLANK    RIGHT-FLANK   PINCER        DEF-DEPTH     FLANK-DENY    -> BEST");
        for f in 0..3usize {
            let mut best_a = 1usize;
            let mut best_k = i64::MIN;
            let mut cells = Vec::new();
            for a in 1..NUM_AI_AXES {
                let n = mf_ax_n[m][f][a].max(1);
                let wr = ((mf_ax_w[m][f][a] * 100) + (mf_ax_d[m][f][a] * 50)) / n;
                let vp = mf_ax_vp[m][f][a] / n as i64;
                let key = (wr as i64) * 10_000 + vp;
                if key > best_k { best_k = key; best_a = a; }
                cells.push(format!("{:>3}%({:>+4})", wr, vp));
            }
            println!(
                "    {:<11} {:<13} {:<13} {:<13} {:<13} {:<13} {:<13} -> {}",
                FACTION_META[f].code, cells[0], cells[1], cells[2], cells[3], cells[4], cells[5], AI_AXIS_NAMES[best_a]
            );
        }
    }
}

fn run_diag_side() {
    let regs = ArmyDeck::faction_regiments(FACTION_AEGIS);
    // 1. Test 100% SYMMETRICAL FLAT BLANK ARENA (eliminates map geometry completely!)
    let mut flat_bw = 0; let mut flat_rw = 0; let mut flat_d = 0;
    let mut flat_bk = 0; let mut flat_rk = 0;
    for seed_i in 0..12u32 {
        let mut sess = GameSession::new_on_map(0x7700 + seed_i, 1, 0);
        sess.init_custom_match_with_diff(0x7700 + seed_i, 1, 0, regs[0].clone(), regs[0].clone(), AI_DIFF_HARD);
        sess.sim.emit_visual_events = false;
        // Flatten terrain to 100% symmetric open meadow, remove buildings, equalize home/entry positions!
        sess.state.tile_type.fill(TERRAIN_OPEN);
        sess.state.tile_elev.fill(1);
        sess.state.tile_bldg.fill(BLDG_NONE);
        sess.state.b_active.fill(0);
        sess.state.bldg_count = 0;
        sess.state.terrain_ver += 1;
        sess.state.blue_ai = 1;
        sess.state.ai_strategy = [AI_STRAT_BALANCED, AI_STRAT_BALANCED];
        sess.state.ai_axis = [AI_AXIS_CENTER, AI_AXIS_CENTER];
        sess.enqueue_command(Command::launch_battle());
        sess.step_live();
        for _ in 0..2200 {
            if sess.state.winner != -1 { break; }
            sess.step_live();
        }
        flat_bk += sess.state.kills[0];
        flat_rk += sess.state.kills[1];
        if sess.state.score[0] > sess.state.score[1] + 60 { flat_bw += 1; }
        else if sess.state.score[1] > sess.state.score[0] + 60 { flat_rw += 1; }
        else { flat_d += 1; }
    }
    println!("=== 12 FLAT-OPEN MAP-0 SECTOR MIRRORS: Blue {}W - Red {}W - {}D | Total Kills B:{} vs R:{} ===",
        flat_bw, flat_rw, flat_d, flat_bk, flat_rk);

    // 2. Test 12 mirrors per Map across all 3 Factions (36 matches) printing exact Blue vs Red W/L + Kills!
    for map_id in 0..NUM_MAPS {
        let mut bw = 0; let mut rw = 0; let mut dr = 0;
        let mut bk = 0; let mut rk = 0;
        let mut bvp = 0i64; let mut rvp = 0i64;
        for fac in 0..3u8 {
            let fregs = ArmyDeck::faction_regiments(fac);
            for k in 0..4u32 {
                let mut sess = GameSession::new_on_map(0x8800 + (map_id as u32)*100 + (fac as u32)*10 + k, 1, map_id as i32);
                sess.init_custom_match_with_diff(0x8800 + (map_id as u32)*100 + (fac as u32)*10 + k, 1, map_id as i32, fregs[0].clone(), fregs[0].clone(), AI_DIFF_HARD);
                sess.sim.emit_visual_events = false;
                sess.state.blue_ai = 1;
                sess.state.ai_strategy = [AI_STRAT_BALANCED, AI_STRAT_BALANCED];
                sess.state.ai_axis = [AI_AXIS_CENTER, AI_AXIS_CENTER];
                sess.enqueue_command(Command::launch_battle());
                sess.step_live();
                for _ in 0..2200 {
                    if sess.state.winner != -1 { break; }
                    sess.step_live();
                }
                bk += sess.state.kills[0];
                rk += sess.state.kills[1];
                bvp += sess.state.score[0] as i64;
                rvp += sess.state.score[1] as i64;
                if sess.state.score[0] > sess.state.score[1] + 60 { bw += 1; }
                else if sess.state.score[1] > sess.state.score[0] + 60 { rw += 1; }
                else { dr += 1; }
            }
        }
        println!("=== MAP {map_id} 12 MIRRORS (ALL 3 FAC): Blue {}W - Red {}W - {}D | AvgVP B:{} vs R:{} | Kills B:{} vs R:{} ===",
            bw, rw, dr, bvp / 12, rvp / 12, bk, rk);
    }
}

/// 2,034-Match Multi-Tournament Round-Robin Grand League:
///   T1: 1,296-Match Double Round-Robin (All 18 Regiments x Both Sides x All 3 Maps x 2 Leagues)
///   T2:   360-Match Full 5x5 Strategy Round-Robin (All 3 Factions x All 3 Maps x Both Sides)
///   T3:   270-Match Full 6x6 Offensive-vs-Defensive Maneuver Round-Robin (All 3 Factions x All 3 Maps)
///   T4:   108-Match Pure Mirror Side-Fairness League (All 18 Regiments x All 3 Maps x 2 Seeds)
fn run_grand_league() {
    const N_REGS: usize = OFFICIAL_REGIMENTS_PER_FACTION;
    let t_start = Instant::now();
    let map_labels = [
        "MAP 0: FULDA SPRAWL (Urban+Fields)",
        "MAP 1: BLACK FOREST (Dense Woods)",
        "MAP 2: BLACKOUT AIRFIELD (Open/Air)",
    ];
    let map_short = ["Fulda", "Forest", "Airfld"];

    let regs: [Vec<ArmyDeck>; 3] = [
        ArmyDeck::faction_regiments(FACTION_AEGIS),
        ArmyDeck::faction_regiments(FACTION_FERRUM),
        ArmyDeck::faction_regiments(FACTION_CHIMERA),
    ];
    for (f, fac_regs) in regs.iter().enumerate() {
        assert_eq!(fac_regs.len(), N_REGS);
        for (ri, d) in fac_regs.iter().enumerate() {
            if let Err(e) = d.validate() {
                panic!("Regiment [F{f} R{ri}] {} invalid: {e}", d.name);
            }
        }
    }

    println!("=============================================================================");
    println!(" NEON ORDER — {}-REGIMENT MULTI-TOURNAMENT ROUND-ROBIN GRAND LEAGUE", N_REGS * 3);
    println!("=============================================================================");

    // =========================================================================
    // TOURNAMENT 1: Full Cross-Faction Round-Robin (All 30 Regiments x 2 Sides x 3 Maps)
    // =========================================================================
    let mut t1_specs: Vec<MatchSpec> = Vec::with_capacity(3 * N_REGS * N_REGS * NUM_MAPS * 2);
    let fac_pairs = [(0usize, 1usize), (1, 2), (2, 0)];
    for league in 0..1u32 {
        for (pidx, &(fa, fb)) in fac_pairs.iter().enumerate() {
            for ra in 0..N_REGS {
                for rb in 0..N_REGS {
                    for map_id in 0..NUM_MAPS {
                        for side in 0..2usize {
                            let (b_fac, b_reg, r_fac, r_reg) = if side == 0 {
                                (fa as u8, ra, fb as u8, rb)
                            } else {
                                (fb as u8, rb, fa as u8, ra)
                            };
                            let seed = 0x1000_0000u32
                                + league * 0x0100_0000
                                + (pidx as u32) * 50_000
                                + (ra as u32) * 1000
                                + (rb as u32) * 100
                                + (map_id as u32) * 10
                                + (side as u32);
                            t1_specs.push(MatchSpec {
                                seed,
                                map_id,
                                b_fac,
                                r_fac,
                                b_reg,
                                r_reg,
                                b_strat: AI_STRAT_AUTO,
                                r_strat: AI_STRAT_AUTO,
                                b_axis: AI_AXIS_AUTO,
                                r_axis: AI_AXIS_AUTO,
                                b_deploy: AI_DEPLOY_AUTO,
                                r_deploy: AI_DEPLOY_AUTO,
                                b_deck: regs[b_fac as usize][b_reg].clone(),
                                r_deck: regs[r_fac as usize][r_reg].clone(),
                            });
                        }
                    }
                }
            }
        }
    }
    eprintln!("[T1] Running {} Cross-Faction Regiment matches...", t1_specs.len());
    let t1_t0 = Instant::now();
    let t1_res = run_parallel_matches(&t1_specs);
    let t1_el = t1_t0.elapsed().as_secs_f64();
    eprintln!("[T1] Done in {:.1}s!", t1_el);

    let mut fw = [0i32; 3];
    let mut fl = [0i32; 3];
    let mut fd = [0i32; 3];
    let mut fvp = [0i64; 3];
    let mut h2h_w = [[0i32; 3]; 3];
    let mut h2h_d = [[0i32; 3]; 3];
    let mut h2h_n = [[0i32; 3]; 3];
    let mut h2h_map_w = [[[0i32; 3]; 3]; NUM_MAPS];
    let mut h2h_map_n = [[[0i32; 3]; 3]; NUM_MAPS];
    // Faction x Map x Side
    let mut fms_w = [[[0i32; 2]; NUM_MAPS]; 3];
    let mut fms_d = [[[0i32; 2]; NUM_MAPS]; 3];
    let mut fms_n = [[[0i32; 2]; NUM_MAPS]; 3];
    let mut fms_vp = [[[0i64; 2]; NUM_MAPS]; 3];
    let mut t1_side_w = [0i32; 2];
    let mut t1_side_d = 0i32;

    // 30-Regiment detailed breakdown
    let mut rw = [[0i32; N_REGS]; 3];
    let mut rl = [[0i32; N_REGS]; 3];
    let mut rd = [[0i32; N_REGS]; 3];
    let mut rvp = [[0i64; N_REGS]; 3];
    let mut r_side_w = [[[0i32; 2]; N_REGS]; 3];
    let mut r_side_d = [[[0i32; 2]; N_REGS]; 3];
    let mut r_side_n = [[[0i32; 2]; N_REGS]; 3];
    let mut r_map_w = [[[0i32; NUM_MAPS]; N_REGS]; 3];
    let mut r_map_d = [[[0i32; NUM_MAPS]; N_REGS]; 3];
    let mut r_map_n = [[[0i32; NUM_MAPS]; N_REGS]; 3];
    let mut r_vs_w = [[[0i32; 3]; N_REGS]; 3];
    let mut r_vs_d = [[[0i32; 3]; N_REGS]; 3];
    let mut r_vs_n = [[[0i32; 3]; N_REGS]; 3];
    let mut r_dep = [[0i64; N_REGS]; 3];
    let mut r_res = [[0i64; N_REGS]; 3];
    let mut r_req = [[0i64; N_REGS]; 3];
    let mut r_reinf = [[0i64; N_REGS]; 3];
    let mut r_alive = [[0i64; N_REGS]; 3];
    let mut r_cvl = [[0i64; N_REGS]; 3];
    let mut r_strat_last = [[0u8; N_REGS]; 3];
    let mut ut_tot = [UnitTelemetry::default(); NUM_UNIT_TYPES];

    for r in &t1_res {
        let bf = r.b_fac as usize;
        let rf = r.r_fac as usize;
        let m = r.map_id;
        let diff = (r.b_vp - r.r_vp) as i64;
        r_strat_last[bf][r.b_reg] = r.b_strat_eff;
        r_strat_last[rf][r.r_reg] = r.r_strat_eff;

        fvp[bf] += diff;
        fvp[rf] -= diff;
        rvp[bf][r.b_reg] += diff;
        rvp[rf][r.r_reg] -= diff;
        h2h_n[bf][rf] += 1;
        h2h_n[rf][bf] += 1;
        h2h_map_n[m][bf][rf] += 1;
        h2h_map_n[m][rf][bf] += 1;
        fms_n[bf][m][0] += 1;
        fms_n[rf][m][1] += 1;
        fms_vp[bf][m][0] += diff;
        fms_vp[rf][m][1] -= diff;

        r_side_n[bf][r.b_reg][0] += 1;
        r_side_n[rf][r.r_reg][1] += 1;
        r_map_n[bf][r.b_reg][m] += 1;
        r_map_n[rf][r.r_reg][m] += 1;
        r_vs_n[bf][r.b_reg][rf] += 1;
        r_vs_n[rf][r.r_reg][bf] += 1;

        r_dep[bf][r.b_reg] += r.deploy_spend_pct[0] as i64;
        r_dep[rf][r.r_reg] += r.deploy_spend_pct[1] as i64;
        r_res[bf][r.b_reg] += r.deploy_reserve[0] as i64;
        r_res[rf][r.r_reg] += r.deploy_reserve[1] as i64;
        r_req[bf][r.b_reg] += r.avg_unspent_req[0] as i64;
        r_req[rf][r.r_reg] += r.avg_unspent_req[1] as i64;
        r_reinf[bf][r.b_reg] += r.reinf_units[0] as i64;
        r_reinf[rf][r.r_reg] += r.reinf_units[1] as i64;
        r_alive[bf][r.b_reg] += r.end_alive[0] as i64;
        r_alive[rf][r.r_reg] += r.end_alive[1] as i64;
        r_cvl[bf][r.b_reg] += r.cvs_lost[0] as i64;
        r_cvl[rf][r.r_reg] += r.cvs_lost[1] as i64;

        match r.winner_team {
            0 => {
                t1_side_w[0] += 1;
                fw[bf] += 1; fl[rf] += 1;
                h2h_w[bf][rf] += 1;
                h2h_map_w[m][bf][rf] += 1;
                fms_w[bf][m][0] += 1;
                rw[bf][r.b_reg] += 1; rl[rf][r.r_reg] += 1;
                r_side_w[bf][r.b_reg][0] += 1;
                r_map_w[bf][r.b_reg][m] += 1;
                r_vs_w[bf][r.b_reg][rf] += 1;
            }
            1 => {
                t1_side_w[1] += 1;
                fw[rf] += 1; fl[bf] += 1;
                h2h_w[rf][bf] += 1;
                h2h_map_w[m][rf][bf] += 1;
                fms_w[rf][m][1] += 1;
                rw[rf][r.r_reg] += 1; rl[bf][r.b_reg] += 1;
                r_side_w[rf][r.r_reg][1] += 1;
                r_map_w[rf][r.r_reg][m] += 1;
                r_vs_w[rf][r.r_reg][bf] += 1;
            }
            _ => {
                t1_side_d += 1;
                fd[bf] += 1; fd[rf] += 1;
                h2h_d[bf][rf] += 1; h2h_d[rf][bf] += 1;
                fms_d[bf][m][0] += 1; fms_d[rf][m][1] += 1;
                rd[bf][r.b_reg] += 1; rd[rf][r.r_reg] += 1;
                r_side_d[bf][r.b_reg][0] += 1; r_side_d[rf][r.r_reg][1] += 1;
                r_map_d[bf][r.b_reg][m] += 1; r_map_d[rf][r.r_reg][m] += 1;
                r_vs_d[bf][r.b_reg][rf] += 1; r_vs_d[rf][r.r_reg][bf] += 1;
            }
        }
        for u in 0..NUM_UNIT_TYPES {
            ut_tot[u].spawned += r.ut_stats[u].spawned;
            ut_tot[u].lost += r.ut_stats[u].lost;
            ut_tot[u].kills_est += r.ut_stats[u].kills_est;
            ut_tot[u].req_lost += r.ut_stats[u].req_lost;
            ut_tot[u].req_dealt_val += r.ut_stats[u].req_dealt_val;
        }
    }

    println!(
        "\n[T1] 1,296-MATCH DOUBLE ROUND-ROBIN (18 REGIMENTS x 2 SIDES x 3 MAPS x 2 LEAGUES | {:.1}s)",
        t1_el
    );
    println!(
        "  SIDE SPLIT: Blue (West) {}W vs Red (East) {}W vs {}D (Blue Score: {}%)",
        t1_side_w[0], t1_side_w[1], t1_side_d,
        ((t1_side_w[0] * 100) + (t1_side_d * 50)) / (t1_res.len() as i32).max(1)
    );
    println!("\n  OVERALL FACTION STANDINGS (864 side-swapped matches each: 432 Blue + 432 Red):");
    for f in 0..3usize {
        let tot = (fw[f] + fl[f] + fd[f]).max(1);
        let sc = ((fw[f] * 100) + (fd[f] * 50)) / tot;
        let bw = (0..NUM_MAPS).map(|m| fms_w[f][m][0]).sum::<i32>();
        let bd = (0..NUM_MAPS).map(|m| fms_d[f][m][0]).sum::<i32>();
        let bn = (0..NUM_MAPS).map(|m| fms_n[f][m][0]).sum::<i32>().max(1);
        let r_w = (0..NUM_MAPS).map(|m| fms_w[f][m][1]).sum::<i32>();
        let r_d = (0..NUM_MAPS).map(|m| fms_d[f][m][1]).sum::<i32>();
        let r_n = (0..NUM_MAPS).map(|m| fms_n[f][m][1]).sum::<i32>().max(1);
        let b_sc = ((bw * 100) + (bd * 50)) / bn;
        let r_sc = ((r_w * 100) + (r_d * 50)) / r_n;
        let m_sc: [i32; 3] = std::array::from_fn(|m| {
            let n = (fms_n[f][m][0] + fms_n[f][m][1]).max(1);
            (((fms_w[f][m][0] + fms_w[f][m][1]) * 100) + ((fms_d[f][m][0] + fms_d[f][m][1]) * 50)) / n
        });
        println!(
            "    {:<9}: {:>3}W - {:>3}L - {:>3}D ({:>2}% Score | VP {:>+4}) | Blue:{:>2}% Red:{:>2}% | Maps [Fulda:{:>2}%, Forest:{:>2}%, Airfld:{:>2}%]",
            FACTION_META[f].code, fw[f], fl[f], fd[f], sc, fvp[f] / tot as i64,
            b_sc, r_sc, m_sc[0], m_sc[1], m_sc[2]
        );
    }

    println!("\n  FACTION HEAD-TO-HEAD MATRIX (Row Score% & W-L-D across 432 matches/pair):");
    println!("               AEGIS             FERRUM-9          CHIMERA");
    for a in 0..3usize {
        print!("    {:<9}", FACTION_META[a].code);
        for b in 0..3usize {
            if a == b {
                print!("  ---             ");
            } else {
                let n = h2h_n[a][b].max(1);
                let w = h2h_w[a][b];
                let d = h2h_d[a][b];
                let l = n - w - d;
                let sc = ((w * 100) + (d * 50)) / n;
                print!("  {:>2}%({:>3}-{:>3}-{:>3}) ", sc, w, l, d);
            }
        }
        println!();
    }

    println!("\n  FACTION x MAP x SIDE SCORE% (AvgVP) — 144 matches per cell:");
    for m in 0..NUM_MAPS {
        println!("    --- {} ---", map_labels[m]);
        for f in 0..3usize {
            let bn = fms_n[f][m][0].max(1);
            let rn = fms_n[f][m][1].max(1);
            let bsc = ((fms_w[f][m][0] * 100) + (fms_d[f][m][0] * 50)) / bn;
            let rsc = ((fms_w[f][m][1] * 100) + (fms_d[f][m][1] * 50)) / rn;
            let bvp = fms_vp[f][m][0] / bn as i64;
            let rvp_m = fms_vp[f][m][1] / rn as i64;
            println!(
                "      {:<9} | BLUE(W): {:>2}%({:>+4} VP) | RED(E): {:>2}%({:>+4} VP) | H2H Wins vs [A:{:>2}, F:{:>2}, C:{:>2}]",
                FACTION_META[f].code, bsc, bvp, rsc, rvp_m,
                h2h_map_w[m][f][0], h2h_map_w[m][f][1], h2h_map_w[m][f][2]
            );
        }
    }

    println!("\n  ALL {} REGIMENTS FULL ROUND-ROBIN LEADERBOARD ({} matches each):", N_REGS * 3, N_REGS * 12);
    println!("  FAC      REGIMENT               STRAT       W-L-D     WR   VP  B/R%     M0/M1/M2%    vsA/F/C%     REQ RNF END CVL BEST-MAP");
    for f in 0..3usize {
        for ri in 0..N_REGS {
            let n = (rw[f][ri] + rl[f][ri] + rd[f][ri]).max(1);
            let wr = ((rw[f][ri] * 100) + (rd[f][ri] * 50)) / n;
            let b_wr = ((r_side_w[f][ri][0] * 100) + (r_side_d[f][ri][0] * 50)) / r_side_n[f][ri][0].max(1);
            let r_wr = ((r_side_w[f][ri][1] * 100) + (r_side_d[f][ri][1] * 50)) / r_side_n[f][ri][1].max(1);
            let m_wr: [i32; 3] = std::array::from_fn(|m| {
                ((r_map_w[f][ri][m] * 100) + (r_map_d[f][ri][m] * 50)) / r_map_n[f][ri][m].max(1)
            });
            let mut best_m = 0usize;
            for m in 1..NUM_MAPS {
                if m_wr[m] > m_wr[best_m] { best_m = m; }
            }
            let vs_s: [String; 3] = std::array::from_fn(|ef| {
                if ef == f {
                    "--".to_string()
                } else {
                    let v = ((r_vs_w[f][ri][ef] * 100) + (r_vs_d[f][ri][ef] * 50)) / r_vs_n[f][ri][ef].max(1);
                    format!("{:>2}", v)
                }
            });
            println!(
                "  {:<8} {:<22} {:<11} {:>2}-{:>2}-{:>2}  {:>2}% {:>+4}  {:>2}/{:>2}  {:>2}/{:>2}/{:>2}  {}/{}/{}   {:>3} {:>3} {:>3} {:>3.1} {}",
                FACTION_META[f].code,
                regs[f][ri].name,
                AI_STRAT_NAMES[(r_strat_last[f][ri] as usize).min(NUM_AI_STRATS - 1)],
                rw[f][ri], rl[f][ri], rd[f][ri],
                wr, rvp[f][ri] / n as i64,
                b_wr, r_wr,
                m_wr[0], m_wr[1], m_wr[2],
                vs_s[0], vs_s[1], vs_s[2],
                r_req[f][ri] / n as i64,
                r_reinf[f][ri] / n as i64,
                r_alive[f][ri] / n as i64,
                (r_cvl[f][ri] as f64) / (n as f64),
                map_short[best_m],
            );
        }
    }

    println!("\n  COMBAT UNIT EFFICIENCY AUDIT ACROSS 1,296 MATCHES (Utility Exempt):");
    let mut urows: Vec<(usize, f64, UnitTelemetry)> = Vec::new();
    for (ut, st) in ut_tot.iter().enumerate() {
        let def = &UNIT_DEFS[ut];
        let is_util = def.is_supply || def.is_command || def.tab == TAB_REC || def.is_jammer
            || (def.traits & TRAIT_SMOKE_ARTY) != 0 || (def.traits & TRAIT_OVERSEER) != 0
            || def.transport_cap >= 2;
        if is_util || st.spawned < 20 { continue; }
        let eff = (st.req_dealt_val as f64) / (st.req_lost.max(def.cost as i64) as f64);
        urows.push((ut, eff, *st));
    }
    urows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    println!("    TOP 10 PERFORMERS:");
    for &(ut, eff, st) in urows.iter().take(10) {
        let d = &UNIT_DEFS[ut];
        println!(
            "      [TOP {:>5.2}x] [{:>2}] {:<8} {:<5} {:<20} | Cost:{:>3} | Spw:{:>4} Lost:{:>4} Kill:{:>4}",
            eff, ut, FACTION_META[d.faction as usize].code, d.code, d.name, d.cost, st.spawned, st.lost, st.kills_est
        );
    }
    println!("    BOTTOM 10 PERFORMERS:");
    for &(ut, eff, st) in urows.iter().rev().take(10) {
        let d = &UNIT_DEFS[ut];
        println!(
            "      [LOW {:>5.2}x] [{:>2}] {:<8} {:<5} {:<20} | Cost:{:>3} | Spw:{:>4} Lost:{:>4} Kill:{:>4}",
            eff, ut, FACTION_META[d.faction as usize].code, d.code, d.name, d.cost, st.spawned, st.lost, st.kills_est
        );
    }

    // =========================================================================
    // TOURNAMENT 2: 360-Match Full 5x5 Strategy Round-Robin (3 Factions x 3 Maps x Both Sides)
    // =========================================================================
    let mut t2_specs: Vec<MatchSpec> = Vec::with_capacity(360);
    for (pidx, &(fa, fb)) in fac_pairs.iter().enumerate() {
        for s1 in 1..NUM_AI_STRATS as u8 {
            for s2 in 1..NUM_AI_STRATS as u8 {
                if s1 == s2 { continue; }
                for map_id in 0..NUM_MAPS {
                    // Side-swapped across pairs: (fa, s1) as Blue vs (fb, s2) as Red AND (fb, s1) vs (fa, s2)
                    for side in 0..2usize {
                        let (bf, rf) = if side == 0 { (fa as u8, fb as u8) } else { (fb as u8, fa as u8) };
                        let seed = 0x2000_0000u32
                            + (pidx as u32) * 10_000
                            + (s1 as u32) * 1000
                            + (s2 as u32) * 100
                            + (map_id as u32) * 10
                            + (side as u32);
                        t2_specs.push(MatchSpec {
                            seed,
                            map_id,
                            b_fac: bf,
                            r_fac: rf,
                            b_reg: 0,
                            r_reg: 0,
                            b_strat: s1,
                            r_strat: s2,
                            b_axis: AI_AXIS_AUTO,
                            r_axis: AI_AXIS_AUTO,
                            b_deploy: AI_DEPLOY_AUTO,
                            r_deploy: AI_DEPLOY_AUTO,
                            b_deck: regs[bf as usize][0].clone(),
                            r_deck: regs[rf as usize][0].clone(),
                        });
                    }
                }
            }
        }
    }
    eprintln!("[T2] Running {} 5x5 Strategy Round-Robin matches...", t2_specs.len());
    let t2_t0 = Instant::now();
    let t2_res = run_parallel_matches(&t2_specs);
    let t2_el = t2_t0.elapsed().as_secs_f64();
    eprintln!("[T2] Done in {:.1}s!", t2_el);

    let mut sw = [0i32; NUM_AI_STRATS];
    let mut sl = [0i32; NUM_AI_STRATS];
    let mut sd = [0i32; NUM_AI_STRATS];
    let mut svp = [0i64; NUM_AI_STRATS];
    let mut smat_w = [[0i32; NUM_AI_STRATS]; NUM_AI_STRATS];
    let mut smat_d = [[0i32; NUM_AI_STRATS]; NUM_AI_STRATS];
    let mut smat_n = [[0i32; NUM_AI_STRATS]; NUM_AI_STRATS];
    let mut mfss_w = [[[[0i32; NUM_AI_STRATS]; 2]; 3]; NUM_MAPS];
    let mut mfss_d = [[[[0i32; NUM_AI_STRATS]; 2]; 3]; NUM_MAPS];
    let mut mfss_n = [[[[0i32; NUM_AI_STRATS]; 2]; 3]; NUM_MAPS];
    let mut mfss_vp = [[[[0i64; NUM_AI_STRATS]; 2]; 3]; NUM_MAPS];
    let mut t2_side_w = [0i32; 2];

    for r in &t2_res {
        let bs = r.b_strat_eff as usize;
        let rs = r.r_strat_eff as usize;
        let bf = r.b_fac as usize;
        let rf = r.r_fac as usize;
        let m = r.map_id;
        let diff = (r.b_vp - r.r_vp) as i64;
        svp[bs] += diff; svp[rs] -= diff;
        smat_n[bs][rs] += 1; smat_n[rs][bs] += 1;
        mfss_n[m][bf][0][bs] += 1; mfss_n[m][rf][1][rs] += 1;
        mfss_vp[m][bf][0][bs] += diff; mfss_vp[m][rf][1][rs] -= diff;
        match r.winner_team {
            0 => {
                t2_side_w[0] += 1;
                sw[bs] += 1; sl[rs] += 1;
                smat_w[bs][rs] += 1;
                mfss_w[m][bf][0][bs] += 1;
            }
            1 => {
                t2_side_w[1] += 1;
                sw[rs] += 1; sl[bs] += 1;
                smat_w[rs][bs] += 1;
                mfss_w[m][rf][1][rs] += 1;
            }
            _ => {
                sd[bs] += 1; sd[rs] += 1;
                smat_d[bs][rs] += 1; smat_d[rs][bs] += 1;
                mfss_d[m][bf][0][bs] += 1; mfss_d[m][rf][1][rs] += 1;
            }
        }
    }

    println!("\n[T2] 360-MATCH 5x5 STRATEGY ROUND-ROBIN ({:.1}s | Blue {}W vs Red {}W):", t2_el, t2_side_w[0], t2_side_w[1]);
    println!("  STRATEGY      W  -  L  -  D    WR   AVG-VP");
    for s in 1..NUM_AI_STRATS {
        let n = (sw[s] + sl[s] + sd[s]).max(1);
        let wr = ((sw[s] * 100) + (sd[s] * 50)) / n;
        println!("  {:<12} {:>3} - {:>3} - {:>3}   {:>2}%   {:>+5}", AI_STRAT_NAMES[s], sw[s], sl[s], sd[s], wr, svp[s] / n as i64);
    }
    println!("\n  5x5 STRATEGY COUNTER-MATRIX (Row Score% vs Col across 36 matches/pair):");
    println!("                 BAL   BLTZ  ATTR  FLNK  CNTR");
    for a in 1..NUM_AI_STRATS {
        print!("    {:<12}", AI_STRAT_NAMES[a]);
        for b in 1..NUM_AI_STRATS {
            if a == b { print!("  --- "); } else {
                let sc = ((smat_w[a][b] * 100) + (smat_d[a][b] * 50)) / smat_n[a][b].max(1);
                print!(" {:>3}% ", sc);
            }
        }
        println!();
    }
    println!("\n  MAP x FACTION x SIDE OPTIMAL STRATEGY (Score% / AvgVP across 12 matches/cell):");
    for m in 0..NUM_MAPS {
        println!("    --- {} ---", map_labels[m]);
        println!("      FAC   SIDE     BALANCED      BLITZ         ATTRITION     FLANK-RAID    COUNTER-TECH  -> BEST");
        for f in 0..3usize {
            for side in 0..2usize {
                let slbl = if side == 0 { "BLUE(W)" } else { "RED (E)" };
                let mut best_s = 1usize;
                let mut best_k = i64::MIN;
                let mut cells = Vec::new();
                for s in 1..NUM_AI_STRATS {
                    let n = mfss_n[m][f][side][s].max(1);
                    let sc = ((mfss_w[m][f][side][s] * 100) + (mfss_d[m][f][side][s] * 50)) / n;
                    let vp = mfss_vp[m][f][side][s] / n as i64;
                    let k = (sc as i64) * 10_000 + vp;
                    if k > best_k { best_k = k; best_s = s; }
                    cells.push(format!("{:>3}%({:>+4})", sc, vp));
                }
                println!(
                    "      {:<5} {:<7}  {:<12}  {:<12}  {:<12}  {:<12}  {:<12}  -> {}",
                    FACTION_META[f].code, slbl, cells[0], cells[1], cells[2], cells[3], cells[4], AI_STRAT_NAMES[best_s]
                );
            }
        }
    }

    // =========================================================================
    // TOURNAMENT 3: 270-Match Full 6x6 Offensive vs Defensive Maneuver Axis Round-Robin
    // =========================================================================
    let mut t3_specs: Vec<MatchSpec> = Vec::with_capacity(270);
    for a1 in 1..NUM_AI_AXES as u8 {
        for a2 in 1..NUM_AI_AXES as u8 {
            if a1 == a2 { continue; }
            for fac in 0..3u8 {
                for map_id in 0..NUM_MAPS {
                    let seed = 0x3000_0000u32
                        + (a1 as u32) * 10_000
                        + (a2 as u32) * 1000
                        + (fac as u32) * 100
                        + (map_id as u32);
                    t3_specs.push(MatchSpec {
                        seed,
                        map_id,
                        b_fac: fac,
                        r_fac: fac,
                        b_reg: 0,
                        r_reg: 0,
                        b_strat: AI_STRAT_BALANCED,
                        r_strat: AI_STRAT_BALANCED,
                        b_axis: a1,
                        r_axis: a2,
                        b_deploy: AI_DEPLOY_AUTO,
                        r_deploy: AI_DEPLOY_AUTO,
                        b_deck: regs[fac as usize][0].clone(),
                        r_deck: regs[fac as usize][0].clone(),
                    });
                }
            }
        }
    }
    eprintln!("[T3] Running {} 6x6 Maneuver Axis Round-Robin matches...", t3_specs.len());
    let t3_t0 = Instant::now();
    let t3_res = run_parallel_matches(&t3_specs);
    let t3_el = t3_t0.elapsed().as_secs_f64();
    eprintln!("[T3] Done in {:.1}s!", t3_el);

    let mut aw = [0i32; NUM_AI_AXES];
    let mut al = [0i32; NUM_AI_AXES];
    let mut ad = [0i32; NUM_AI_AXES];
    let mut avp = [0i64; NUM_AI_AXES];
    let mut amat_w = [[0i32; NUM_AI_AXES]; NUM_AI_AXES];
    let mut amat_d = [[0i32; NUM_AI_AXES]; NUM_AI_AXES];
    let mut amat_n = [[0i32; NUM_AI_AXES]; NUM_AI_AXES];
    let mut ms_ax_w = [[[0i32; NUM_AI_AXES]; 2]; NUM_MAPS];
    let mut ms_ax_d = [[[0i32; NUM_AI_AXES]; 2]; NUM_MAPS];
    let mut ms_ax_n = [[[0i32; NUM_AI_AXES]; 2]; NUM_MAPS];
    let mut ms_ax_vp = [[[0i64; NUM_AI_AXES]; 2]; NUM_MAPS];
    let mut mf_ax_w = [[[0i32; NUM_AI_AXES]; 3]; NUM_MAPS];
    let mut mf_ax_d = [[[0i32; NUM_AI_AXES]; 3]; NUM_MAPS];
    let mut mf_ax_n = [[[0i32; NUM_AI_AXES]; 3]; NUM_MAPS];
    let mut mf_ax_vp = [[[0i64; NUM_AI_AXES]; 3]; NUM_MAPS];
    let mut t3_side_w = [0i32; 2];

    for r in &t3_res {
        let ba = r.b_axis_eff as usize;
        let ra = r.r_axis_eff as usize;
        let m = r.map_id;
        let f = r.b_fac as usize;
        let diff = (r.b_vp - r.r_vp) as i64;
        avp[ba] += diff; avp[ra] -= diff;
        amat_n[ba][ra] += 1; amat_n[ra][ba] += 1;
        ms_ax_n[m][0][ba] += 1; ms_ax_n[m][1][ra] += 1;
        ms_ax_vp[m][0][ba] += diff; ms_ax_vp[m][1][ra] -= diff;
        mf_ax_n[m][f][ba] += 1; mf_ax_n[m][f][ra] += 1;
        mf_ax_vp[m][f][ba] += diff; mf_ax_vp[m][f][ra] -= diff;
        match r.winner_team {
            0 => {
                t3_side_w[0] += 1;
                aw[ba] += 1; al[ra] += 1;
                amat_w[ba][ra] += 1;
                ms_ax_w[m][0][ba] += 1;
                mf_ax_w[m][f][ba] += 1;
            }
            1 => {
                t3_side_w[1] += 1;
                aw[ra] += 1; al[ba] += 1;
                amat_w[ra][ba] += 1;
                ms_ax_w[m][1][ra] += 1;
                mf_ax_w[m][f][ra] += 1;
            }
            _ => {
                ad[ba] += 1; ad[ra] += 1;
                amat_d[ba][ra] += 1; amat_d[ra][ba] += 1;
                ms_ax_d[m][0][ba] += 1; ms_ax_d[m][1][ra] += 1;
                mf_ax_d[m][f][ba] += 1; mf_ax_d[m][f][ra] += 1;
            }
        }
    }

    println!("\n[T3] 270-MATCH 6x6 OFFENSIVE vs DEFENSIVE MANEUVER ROUND-ROBIN ({:.1}s | Blue {}W vs Red {}W):", t3_el, t3_side_w[0], t3_side_w[1]);
    println!("  DOCTRINE       TYPE         W  -  L  -  D    WR   AVG-VP");
    for a in 1..NUM_AI_AXES {
        let n = (aw[a] + al[a] + ad[a]).max(1);
        let wr = ((aw[a] * 100) + (ad[a] * 50)) / n;
        let kind = if a <= 4 { "OFFENSIVE" } else { "DEFENSIVE" };
        println!("  {:<13}  {:<10}  {:>3} - {:>3} - {:>3}   {:>2}%   {:>+5}", AI_AXIS_NAMES[a], kind, aw[a], al[a], ad[a], wr, avp[a] / n as i64);
    }
    println!("\n  6x6 MANEUVER COUNTER-MATRIX (Row Score% vs Col across 18 matches/pair):");
    println!("                 CTR   L-FLK R-FLK PNCR  DEF-D FLK-D");
    for a in 1..NUM_AI_AXES {
        print!("    {:<12}", AI_AXIS_NAMES[a]);
        for b in 1..NUM_AI_AXES {
            if a == b { print!("  --- "); } else {
                let sc = ((amat_w[a][b] * 100) + (amat_d[a][b] * 50)) / amat_n[a][b].max(1);
                print!(" {:>3}% ", sc);
            }
        }
        println!();
    }
    println!("\n  MAP x SIDE & MAP x FACTION OPTIMAL MANEUVER PLAN:");
    for m in 0..NUM_MAPS {
        println!("    --- {} ---", map_labels[m]);
        println!("      KEY         CENTER       LEFT-FLANK   RIGHT-FLANK  PINCER       DEF-DEPTH    FLANK-DENY   -> BEST");
        for side in 0..2usize {
            let lbl = if side == 0 { "BLUE (WEST)" } else { "RED  (EAST)" };
            let mut best_a = 1usize; let mut best_k = i64::MIN;
            let mut cells = Vec::new();
            for a in 1..NUM_AI_AXES {
                let n = ms_ax_n[m][side][a].max(1);
                let sc = ((ms_ax_w[m][side][a] * 100) + (ms_ax_d[m][side][a] * 50)) / n;
                let vp = ms_ax_vp[m][side][a] / n as i64;
                let k = (sc as i64) * 10_000 + vp;
                if k > best_k { best_k = k; best_a = a; }
                cells.push(format!("{:>3}%({:>+4})", sc, vp));
            }
            println!("      {:<11} {:<12} {:<12} {:<12} {:<12} {:<12} {:<12} -> {}", lbl, cells[0], cells[1], cells[2], cells[3], cells[4], cells[5], AI_AXIS_NAMES[best_a]);
        }
        for f in 0..3usize {
            let mut best_a = 1usize; let mut best_k = i64::MIN;
            let mut cells = Vec::new();
            for a in 1..NUM_AI_AXES {
                let n = mf_ax_n[m][f][a].max(1);
                let sc = ((mf_ax_w[m][f][a] * 100) + (mf_ax_d[m][f][a] * 50)) / n;
                let vp = mf_ax_vp[m][f][a] / n as i64;
                let k = (sc as i64) * 10_000 + vp;
                if k > best_k { best_k = k; best_a = a; }
                cells.push(format!("{:>3}%({:>+4})", sc, vp));
            }
            println!("      {:<11} {:<12} {:<12} {:<12} {:<12} {:<12} {:<12} -> {}", FACTION_META[f].code, cells[0], cells[1], cells[2], cells[3], cells[4], cells[5], AI_AXIS_NAMES[best_a]);
        }
    }

    // =========================================================================
    // TOURNAMENT 4: Pure Mirror Side-Fairness League (All 30 Regiments x 3 Maps x 2 Seeds)
    // =========================================================================
    let mut t4_specs: Vec<MatchSpec> = Vec::with_capacity(3 * N_REGS * NUM_MAPS * 2);
    for fac in 0..3u8 {
        for reg in 0..N_REGS {
            for map_id in 0..NUM_MAPS {
                for rep in 0..2u32 {
                    let seed = 0x4000_0000u32 + (fac as u32) * 1000 + (reg as u32) * 100 + (map_id as u32) * 10 + rep;
                    t4_specs.push(MatchSpec {
                        seed,
                        map_id,
                        b_fac: fac,
                        r_fac: fac,
                        b_reg: reg,
                        r_reg: reg,
                        b_strat: AI_STRAT_BALANCED,
                        r_strat: AI_STRAT_BALANCED,
                        b_axis: AI_AXIS_CENTER,
                        r_axis: AI_AXIS_CENTER,
                        b_deploy: AI_DEPLOY_AUTO,
                        r_deploy: AI_DEPLOY_AUTO,
                        b_deck: regs[fac as usize][reg].clone(),
                        r_deck: regs[fac as usize][reg].clone(),
                    });
                }
            }
        }
    }
    eprintln!("[T4] Running {} Pure Mirror Side-Fairness matches...", t4_specs.len());
    let t4_t0 = Instant::now();
    let t4_res = run_parallel_matches(&t4_specs);
    let t4_el = t4_t0.elapsed().as_secs_f64();
    eprintln!("[T4] Done in {:.1}s!", t4_el);

    let mut mm_bw = [0i32; NUM_MAPS];
    let mut mm_rw = [0i32; NUM_MAPS];
    let mut mm_d = [0i32; NUM_MAPS];
    let mut mm_bvp = [0i64; NUM_MAPS];
    let mut mm_rvp = [0i64; NUM_MAPS];
    for r in &t4_res {
        let m = r.map_id;
        mm_bvp[m] += r.b_vp as i64;
        mm_rvp[m] += r.r_vp as i64;
        match r.winner_team {
            0 => mm_bw[m] += 1,
            1 => mm_rw[m] += 1,
            _ => mm_d[m] += 1,
        }
    }
    let tot_bw: i32 = mm_bw.iter().sum();
    let tot_rw: i32 = mm_rw.iter().sum();
    let tot_d: i32 = mm_d.iter().sum();
    println!("\n[T4] {}-MATCH PURE MIRROR SIDE-FAIRNESS LEAGUE (ALL {} REGIMENTS x 3 MAPS x 2 SEEDS | {:.1}s):", t4_res.len(), N_REGS * 3, t4_el);
    for m in 0..NUM_MAPS {
        let n = (mm_bw[m] + mm_rw[m] + mm_d[m]).max(1);
        let bsc = ((mm_bw[m] * 100) + (mm_d[m] * 50)) / n;
        println!(
            "  {:<36} | Blue {:>2}W - Red {:>2}W - {:>2}D (Blue Score {:>2}%) | AvgVP B:{:>3} vs R:{:>3}",
            map_labels[m], mm_bw[m], mm_rw[m], mm_d[m], bsc, mm_bvp[m] / n as i64, mm_rvp[m] / n as i64
        );
    }
    println!(
        "  COMBINED 108 MIRRORS                 | Blue {:>2}W - Red {:>2}W - {:>2}D (Blue Score {:>2}%)",
        tot_bw, tot_rw, tot_d,
        ((tot_bw * 100) + (tot_d * 50)) / (t4_res.len() as i32).max(1)
    );
    println!(
        "\n=== GRAND LEAGUE COMPLETE: {} TOTAL MATCHES IN {:.1}s ===",
        t1_res.len() + t2_res.len() + t3_res.len() + t4_res.len(),
        t_start.elapsed().as_secs_f64()
    );
}

/// Counter-Meta Boss Showdown + Full 30-Regiment Championship (`--counter-meta`)!
///   CM1: 162-Match Targeted Anti-Meta Boss Gauntlet (Every Counter-Meta Regiment vs the Top Meta Bosses
///        & Dominant Strategies, side-swapped across all 3 maps, alongside Starter Baseline Controls!)
///   CM2: 600-Match Full 30-Regiment Cross-Faction Side-Swapped Championship (All 300 pairs x 2 sides!)
fn run_counter_meta_showdown() {
    const N_REGS: usize = OFFICIAL_REGIMENTS_PER_FACTION;
    let t_start = Instant::now();
    let regs: [Vec<ArmyDeck>; 3] = [
        ArmyDeck::faction_regiments(FACTION_AEGIS),
        ArmyDeck::faction_regiments(FACTION_FERRUM),
        ArmyDeck::faction_regiments(FACTION_CHIMERA),
    ];
    for (f, fac_regs) in regs.iter().enumerate() {
        assert_eq!(fac_regs.len(), N_REGS, "Faction {f} must have {N_REGS} Regiments!");
        for (ri, d) in fac_regs.iter().enumerate() {
            if let Err(e) = d.validate() {
                panic!("Regiment [F{f} R{ri}] {} invalid: {e}", d.name);
            }
        }
    }

    println!("=============================================================================");
    println!(" NEON ORDER — ANTI-META BOSS SHOWDOWN & 30-REGIMENT CHAMPIONSHIP");
    println!("=============================================================================");

    // (boss_label, boss_fac, boss_reg, boss_strat, boss_axis, counter_fac, counter_reg, is_control)
    let gauntlet: &[(&str, u8, usize, u8, u8, u8, usize, bool)] = &[
        // Boss 1: 3RD MOLOCH TANKS (BLITZ, 77% Wave 2 Leader)
        ("3RD MOLOCH (BLITZ)", FACTION_FERRUM, 1, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_AEGIS,   0, true),
        ("3RD MOLOCH (BLITZ)", FACTION_FERRUM, 1, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_AEGIS,   6, false), // IRON-BREAKER AT
        ("3RD MOLOCH (BLITZ)", FACTION_FERRUM, 1, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_CHIMERA, 0, true),
        ("3RD MOLOCH (BLITZ)", FACTION_FERRUM, 1, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_CHIMERA, 6, false), // KRAKEN TANK-KILLERS
        ("3RD MOLOCH (BLITZ)", FACTION_FERRUM, 1, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_CHIMERA, 7, false), // GORGON IRON-VANGUARD
        // Boss 2: 7TH KESTREL AIR (77% Wave 2 Co-Leader)
        ("7TH KESTREL AIR",    FACTION_AEGIS,  3, AI_STRAT_AUTO,  AI_AXIS_AUTO, FACTION_FERRUM,  0, true),
        ("7TH KESTREL AIR",    FACTION_AEGIS,  3, AI_STRAT_AUTO,  AI_AXIS_AUTO, FACTION_FERRUM,  8, false), // SKY-IRON FLAK WALL
        ("7TH KESTREL AIR",    FACTION_AEGIS,  3, AI_STRAT_AUTO,  AI_AXIS_AUTO, FACTION_CHIMERA, 0, true),
        ("7TH KESTREL AIR",    FACTION_AEGIS,  3, AI_STRAT_AUTO,  AI_AXIS_AUTO, FACTION_CHIMERA, 9, false), // RAVEN SKY-HUNTERS
        ("7TH KESTREL AIR",    FACTION_AEGIS,  3, AI_STRAT_AUTO,  AI_AXIS_AUTO, FACTION_AEGIS,   9, false), // SKY-SHIELD DENIAL (Mirror Air Counter!)
        // Boss 3: 1ST PALADIN ARMOR (BLITZ, 70% Wave 2)
        ("1ST PALADIN (BLITZ)", FACTION_AEGIS, 1, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_FERRUM,  0, true),
        ("1ST PALADIN (BLITZ)", FACTION_AEGIS, 1, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_FERRUM,  6, false), // IRON-SPEAR ANTI-ARMOR
        ("1ST PALADIN (BLITZ)", FACTION_AEGIS, 1, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_FERRUM,  9, false), // VDV STORM SPEARHEAD
        ("1ST PALADIN (BLITZ)", FACTION_AEGIS, 1, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_CHIMERA, 6, false), // KRAKEN TANK-KILLERS
        ("1ST PALADIN (BLITZ)", FACTION_AEGIS, 1, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_CHIMERA, 7, false), // GORGON IRON-VANGUARD
        // Boss 4: 11TH HUSK HORDE (Swarm Blitz, 58-69%)
        ("11TH HUSK HORDE",    FACTION_FERRUM, 2, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_AEGIS,   0, true),
        ("11TH HUSK HORDE",    FACTION_FERRUM, 2, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_AEGIS,   8, false), // SYLVAN REAPER COY
        ("11TH HUSK HORDE",    FACTION_FERRUM, 2, AI_STRAT_BLITZ, AI_AXIS_AUTO, FACTION_CHIMERA, 8, false), // VIPER SIEGE-BREAKER
        // Boss 5: DEF-DEPTH Fortress Doctrine (55-63%)
        ("DEF-DEPTH (MOLOCH)", FACTION_FERRUM, 1, AI_STRAT_AUTO, AI_AXIS_DEF_DEPTH, FACTION_AEGIS,   7, false), // SIEGE-CRACKER TF
        ("DEF-DEPTH (PALADIN)",FACTION_AEGIS,  1, AI_STRAT_AUTO, AI_AXIS_DEF_DEPTH, FACTION_FERRUM,  7, false), // FORGE-BREAKER SIEGE
        ("DEF-DEPTH (MOLOCH)", FACTION_FERRUM, 1, AI_STRAT_AUTO, AI_AXIS_DEF_DEPTH, FACTION_CHIMERA, 8, false), // VIPER SIEGE-BREAKER
        // Boss 6: FLANK-DENY Doctrine (63%) + VELVET NULL
        ("FLANK-DENY (VELVET)",FACTION_CHIMERA,0, AI_STRAT_AUTO, AI_AXIS_FLANK_DENY, FACTION_FERRUM, 0, true),
        ("FLANK-DENY (VELVET)",FACTION_CHIMERA,0, AI_STRAT_AUTO, AI_AXIS_FLANK_DENY, FACTION_FERRUM, 9, false), // VDV STORM SPEARHEAD
        ("FLANK-DENY (VELVET)",FACTION_CHIMERA,0, AI_STRAT_AUTO, AI_AXIS_FLANK_DENY, FACTION_AEGIS,  7, false), // SIEGE-CRACKER TF
        ("FLANK-DENY (VELVET)",FACTION_CHIMERA,0, AI_STRAT_AUTO, AI_AXIS_FLANK_DENY, FACTION_AEGIS,  8, false), // SYLVAN REAPER COY
        ("FLANK-DENY (KESTRL)",FACTION_AEGIS,  3, AI_STRAT_AUTO, AI_AXIS_FLANK_DENY, FACTION_CHIMERA,7, false), // GORGON IRON-VANGUARD
        ("FLANK-DENY (KESTRL)",FACTION_AEGIS,  3, AI_STRAT_AUTO, AI_AXIS_FLANK_DENY, FACTION_FERRUM, 8, false), // SKY-IRON FLAK WALL
    ];

    let mut cm1_specs: Vec<MatchSpec> = Vec::with_capacity(gauntlet.len() * NUM_MAPS * 2);
    for (gi, &(_, bfac, breg, bstrat, baxis, cfac, creg, _)) in gauntlet.iter().enumerate() {
        for map_id in 0..NUM_MAPS {
            for side in 0..2usize {
                let (bf, br, bs, ba, rf, rr, rs, ra) = if side == 0 {
                    (cfac, creg, AI_STRAT_AUTO, AI_AXIS_AUTO, bfac, breg, bstrat, baxis)
                } else {
                    (bfac, breg, bstrat, baxis, cfac, creg, AI_STRAT_AUTO, AI_AXIS_AUTO)
                };
                cm1_specs.push(MatchSpec {
                    seed: 0xC100_0000u32 + (gi as u32) * 100 + (map_id as u32) * 10 + (side as u32),
                    map_id,
                    b_fac: bf,
                    r_fac: rf,
                    b_reg: br,
                    r_reg: rr,
                    b_strat: bs,
                    r_strat: rs,
                    b_axis: ba,
                    r_axis: ra,
                    b_deploy: AI_DEPLOY_AUTO,
                    r_deploy: AI_DEPLOY_AUTO,
                    b_deck: regs[bf as usize][br.min(N_REGS - 1)].clone(),
                    r_deck: regs[rf as usize][rr.min(N_REGS - 1)].clone(),
                });
            }
        }
    }
    eprintln!("[CM1] Running {} Counter-Meta Boss Showdown matches...", cm1_specs.len());
    let t1 = Instant::now();
    let cm1_res = run_parallel_matches(&cm1_specs);
    let el1 = t1.elapsed().as_secs_f64();
    eprintln!("[CM1] Done in {:.1}s!", el1);

    println!("\n[CM1] {}-MATCH COUNTER-META BOSS GAUNTLET (Side-Swapped x All 3 Maps = 6 Matches/Row | {:.1}s):", cm1_res.len(), el1);
    println!("  META BOSS            CHALLENGER REGIMENT    TAG     STRAT        W-L-D   WR%  AVG-VP  M0/M1/M2");
    for (gi, &(boss_lbl, _, _, _, _, cfac, creg, is_ctrl)) in gauntlet.iter().enumerate() {
        let base = gi * 6;
        let mut w = 0i32; let mut l = 0i32; let mut d = 0i32;
        let mut vp_sum = 0i64;
        let mut m_sc = [0i32; NUM_MAPS];
        let mut c_strat = 0u8;
        for off in 0..6usize {
            let r = &cm1_res[base + off];
            let counter_is_blue = (off % 2) == 0;
            let map_id = off / 2;
            c_strat = if counter_is_blue { r.b_strat_eff } else { r.r_strat_eff };
            let diff = if counter_is_blue { r.b_vp - r.r_vp } else { r.r_vp - r.b_vp } as i64;
            vp_sum += diff;
            let won = (counter_is_blue && r.winner_team == 0) || (!counter_is_blue && r.winner_team == 1);
            let lost = (counter_is_blue && r.winner_team == 1) || (!counter_is_blue && r.winner_team == 0);
            if won { w += 1; m_sc[map_id] += 50; }
            else if lost { l += 1; }
            else { d += 1; m_sc[map_id] += 25; }
        }
        let wr = ((w * 100) + (d * 50)) / 6;
        let tag = if is_ctrl { "[BASE]" } else { "[ANTI]" };
        println!(
            "  {:<20} {:<22} {:<7} {:<11} {:>2}-{:>2}-{:>1}  {:>3}%  {:>+5}   {:>2}/{:>2}/{:>2}%",
            boss_lbl,
            regs[cfac as usize][creg].name,
            tag,
            AI_STRAT_NAMES[(c_strat as usize).min(NUM_AI_STRATS - 1)],
            w, l, d, wr, vp_sum / 6,
            m_sc[0].min(99), m_sc[1].min(99), m_sc[2].min(99),
        );
    }

    // =========================================================================
    // CM2: 600-Match Full 30-Regiment Cross-Faction Side-Swapped Championship!
    // =========================================================================
    let mut cm2_specs: Vec<MatchSpec> = Vec::with_capacity(3 * N_REGS * N_REGS * 2);
    let fac_pairs = [(0usize, 1usize), (1, 2), (2, 0)];
    for (pidx, &(fa, fb)) in fac_pairs.iter().enumerate() {
        for ra in 0..N_REGS {
            for rb in 0..N_REGS {
                for side in 0..2usize {
                    let map_id = (ra + rb + pidx + side) % NUM_MAPS;
                    let (bf, br, rf, rr) = if side == 0 {
                        (fa as u8, ra, fb as u8, rb)
                    } else {
                        (fb as u8, rb, fa as u8, ra)
                    };
                    cm2_specs.push(MatchSpec {
                        seed: 0xC200_0000u32 + (pidx as u32) * 10_000 + (ra as u32) * 100 + (rb as u32) * 4 + (side as u32),
                        map_id,
                        b_fac: bf,
                        r_fac: rf,
                        b_reg: br,
                        r_reg: rr,
                        b_strat: AI_STRAT_AUTO,
                        r_strat: AI_STRAT_AUTO,
                        b_axis: AI_AXIS_AUTO,
                        r_axis: AI_AXIS_AUTO,
                        b_deploy: AI_DEPLOY_AUTO,
                        r_deploy: AI_DEPLOY_AUTO,
                        b_deck: regs[bf as usize][br].clone(),
                        r_deck: regs[rf as usize][rr].clone(),
                    });
                }
            }
        }
    }
    eprintln!("[CM2] Running {} 30-Regiment Championship matches...", cm2_specs.len());
    let t2 = Instant::now();
    let cm2_res = run_parallel_matches(&cm2_specs);
    let el2 = t2.elapsed().as_secs_f64();
    eprintln!("[CM2] Done in {:.1}s!", el2);

    let mut fw = [0i32; 3]; let mut fl = [0i32; 3]; let mut fd = [0i32; 3]; let mut fvp = [0i64; 3];
    let mut h2h_w = [[0i32; 3]; 3]; let mut h2h_d = [[0i32; 3]; 3]; let mut h2h_n = [[0i32; 3]; 3];
    let mut map_fw = [[0i32; 3]; NUM_MAPS];
    let mut side_w = [0i32; 2]; let mut side_d = 0i32;
    let mut rw = [[0i32; N_REGS]; 3]; let mut rl = [[0i32; N_REGS]; 3]; let mut rd = [[0i32; N_REGS]; 3];
    let mut rvp = [[0i64; N_REGS]; 3];
    let mut r_bw = [[0i32; N_REGS]; 3]; let mut r_rw = [[0i32; N_REGS]; 3];
    let mut r_map_w = [[[0i32; NUM_MAPS]; N_REGS]; 3];
    let mut r_map_d = [[[0i32; NUM_MAPS]; N_REGS]; 3];
    let mut r_map_n = [[[0i32; NUM_MAPS]; N_REGS]; 3];
    let mut r_strat = [[0u8; N_REGS]; 3];
    let mut r_dep = [[0i64; N_REGS]; 3];
    let mut r_cvl = [[0i64; N_REGS]; 3];
    let mut strat_w = [0i32; NUM_AI_STRATS];
    let mut strat_d = [0i32; NUM_AI_STRATS];
    let mut strat_n = [0i32; NUM_AI_STRATS];
    let mut strat_vp = [0i64; NUM_AI_STRATS];
    let mut ut_all = [UnitTelemetry::default(); NUM_UNIT_TYPES];

    for r in &cm2_res {
        let bf = r.b_fac as usize; let rf = r.r_fac as usize;
        let diff = (r.b_vp - r.r_vp) as i64;
        fvp[bf] += diff; fvp[rf] -= diff;
        rvp[bf][r.b_reg] += diff; rvp[rf][r.r_reg] -= diff;
        r_strat[bf][r.b_reg] = r.b_strat_eff; r_strat[rf][r.r_reg] = r.r_strat_eff;
        r_dep[bf][r.b_reg] += r.deploy_spend_pct[0] as i64;
        r_dep[rf][r.r_reg] += r.deploy_spend_pct[1] as i64;
        r_cvl[bf][r.b_reg] += r.cvs_lost[0] as i64;
        r_cvl[rf][r.r_reg] += r.cvs_lost[1] as i64;
        h2h_n[bf][rf] += 1; h2h_n[rf][bf] += 1;
        r_map_n[bf][r.b_reg][r.map_id] += 1; r_map_n[rf][r.r_reg][r.map_id] += 1;
        let bs = (r.b_strat_eff as usize).min(NUM_AI_STRATS - 1);
        let rs = (r.r_strat_eff as usize).min(NUM_AI_STRATS - 1);
        strat_n[bs] += 1; strat_n[rs] += 1;
        strat_vp[bs] += diff; strat_vp[rs] -= diff;
        match r.winner_team {
            0 => {
                side_w[0] += 1;
                fw[bf] += 1; fl[rf] += 1;
                h2h_w[bf][rf] += 1; map_fw[r.map_id][bf] += 1;
                rw[bf][r.b_reg] += 1; r_bw[bf][r.b_reg] += 1; r_map_w[bf][r.b_reg][r.map_id] += 1;
                rl[rf][r.r_reg] += 1;
                strat_w[bs] += 1;
            }
            1 => {
                side_w[1] += 1;
                fw[rf] += 1; fl[bf] += 1;
                h2h_w[rf][bf] += 1; map_fw[r.map_id][rf] += 1;
                rw[rf][r.r_reg] += 1; r_rw[rf][r.r_reg] += 1; r_map_w[rf][r.r_reg][r.map_id] += 1;
                rl[bf][r.b_reg] += 1;
                strat_w[rs] += 1;
            }
            _ => {
                side_d += 1;
                fd[bf] += 1; fd[rf] += 1;
                h2h_d[bf][rf] += 1; h2h_d[rf][bf] += 1;
                rd[bf][r.b_reg] += 1; rd[rf][r.r_reg] += 1;
                r_map_d[bf][r.b_reg][r.map_id] += 1; r_map_d[rf][r.r_reg][r.map_id] += 1;
                strat_d[bs] += 1; strat_d[rs] += 1;
            }
        }
        for u in 0..NUM_UNIT_TYPES {
            ut_all[u].spawned += r.ut_stats[u].spawned;
            ut_all[u].lost += r.ut_stats[u].lost;
            ut_all[u].kills_est += r.ut_stats[u].kills_est;
            ut_all[u].req_lost += r.ut_stats[u].req_lost;
            ut_all[u].req_dealt_val += r.ut_stats[u].req_dealt_val;
        }
    }

    println!("\n[CM2] {}-MATCH 30-REGIMENT CROSS-FACTION CHAMPIONSHIP ({:.1}s | Blue {}W vs Red {}W vs {}D):", cm2_res.len(), el2, side_w[0], side_w[1], side_d);
    for f in 0..3usize {
        let tot = (fw[f] + fl[f] + fd[f]).max(1);
        let sc = ((fw[f] * 100) + (fd[f] * 50)) / tot;
        println!(
            "  {:<9}: {:>3}W - {:>3}L - {:>3}D ({:>2}% Score) | Avg VP: {:>+4} | Map Wins [Fulda:{:>3}, Forest:{:>3}, Airfld:{:>3}]",
            FACTION_META[f].code, fw[f], fl[f], fd[f], sc, fvp[f] / tot as i64,
            map_fw[0][f], map_fw[1][f], map_fw[2][f]
        );
    }
    println!("\n  FACTION HEAD-TO-HEAD (200 side-swapped matches/pair):");
    for a in 0..3usize {
        print!("    {:<9}", FACTION_META[a].code);
        for b in 0..3usize {
            if a == b { print!("  ---            "); } else {
                let n = h2h_n[a][b].max(1);
                let sc = ((h2h_w[a][b] * 100) + (h2h_d[a][b] * 50)) / n;
                print!("  {:>2}%({:>2}W-{:>2}D)    ", sc, h2h_w[a][b], h2h_d[a][b]);
            }
        }
        println!();
    }

    println!("\n  STRATEGY STANDINGS ACROSS 30 REGIMENTS:");
    for s in 1..NUM_AI_STRATS {
        if strat_n[s] == 0 { continue; }
        let sc = ((strat_w[s] * 100) + (strat_d[s] * 50)) / strat_n[s];
        println!("    {:<12}: {:>3} matches | Score {:>2}% | Avg VP {:>+4}", AI_STRAT_NAMES[s], strat_n[s], sc, strat_vp[s] / strat_n[s] as i64);
    }

    // Sort all 30 Regiments by (WR, AvgVP) descending!
    let mut ranked: Vec<(usize, usize, i32, i64)> = Vec::with_capacity(3 * N_REGS);
    for f in 0..3usize {
        for ri in 0..N_REGS {
            let n = (rw[f][ri] + rl[f][ri] + rd[f][ri]).max(1);
            let wr = ((rw[f][ri] * 100) + (rd[f][ri] * 50)) / n;
            ranked.push((f, ri, wr, rvp[f][ri] / n as i64));
        }
    }
    ranked.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.3.cmp(&a.3)));

    println!("\n  ALL 30 REGIMENTS CHAMPIONSHIP LEADERBOARD (40 matches each: 20 Blue + 20 Red):");
    println!("  RK  FAC      REGIMENT               TIER    STRAT        W-L-D   B/R-W  WR%   VP  M0/M1/M2%  DEP% CVL");
    for (rank, &(f, ri, wr, vp)) in ranked.iter().enumerate() {
        let n = (rw[f][ri] + rl[f][ri] + rd[f][ri]).max(1);
        let tier = if ri >= 6 { "[ANTI]" } else { "[CORE]" };
        let m_sc: [i32; 3] = std::array::from_fn(|m| {
            ((r_map_w[f][ri][m] * 100) + (r_map_d[f][ri][m] * 50)) / r_map_n[f][ri][m].max(1)
        });
        println!(
            "  {:>2}. {:<8} {:<22} {:<7} {:<11} {:>2}-{:>2}-{:>2} {:>2}/{:>2}  {:>3}% {:>+4}  {:>2}/{:>2}/{:>2}%  {:>3}% {:>3.1}",
            rank + 1,
            FACTION_META[f].code,
            regs[f][ri].name,
            tier,
            AI_STRAT_NAMES[(r_strat[f][ri] as usize).min(NUM_AI_STRATS - 1)],
            rw[f][ri], rl[f][ri], rd[f][ri],
            r_bw[f][ri], r_rw[f][ri],
            wr, vp,
            m_sc[0].min(99), m_sc[1].min(99), m_sc[2].min(99),
            r_dep[f][ri] / n as i64,
            (r_cvl[f][ri] as f64) / (n as f64),
        );
    }

    // Check ATGM/MANPADS/Ambush Telemetry after Stealth-Hold-Fire Fix!
    println!("\n  AMBUSH & WAVE-2 COUNTER SPECIALIST TELEMETRY ACROSS 600 MATCHES:");
    for &ut in &[14usize, 70, 96, 111, 127, 126, 125, 115, 22, 53, 79, 106, 135, 104, 118, 134, 131, 132, 116, 102] {
        let st = ut_all[ut];
        let d = &UNIT_DEFS[ut];
        let eff = if st.req_lost > 0 { st.req_dealt_val as f64 / st.req_lost as f64 } else { st.req_dealt_val as f64 / d.cost.max(1) as f64 };
        println!(
            "    [{:>3}] {:<8} {:<5} {:<22} | Spw:{:>4} Lost:{:>3} Kill:{:>4} | Eff:{:>5.2}x",
            ut, FACTION_META[d.faction as usize].code, d.code, d.name, st.spawned, st.lost, st.kills_est, eff
        );
    }
    println!("\n=== COUNTER-META SHOWDOWN COMPLETE: {} MATCHES IN {:.1}s ===", cm1_res.len() + cm2_res.len(), t_start.elapsed().as_secs_f64());
}

/// Fast Pre-Flight Smoke Test (`--deploy-smoke`):
///   1. Validates ALL 10 Terrain/Platoon Deployment Doctrines x 3 Maps x Both Sides (60 deploy geometry checks):
///      legal deploy belts, Home HQ CV lock, forward recon/infil, loaded transports + queued UNLOAD_AT,
///      Platoon Cohesion (avg intra-platoon lateral spread), Platoon Tactical Reserves (0..=2/plt), and cover/stealth!
///   2. Runs a fast 30-match short round-robin across all 10 doctrines, 3 maps, 3 factions & both sides!
fn run_deploy_smoke_test() {
    let t0 = Instant::now();
    println!("=============================================================================");
    println!(" DEPLOYMENT SMOKE TEST: 10 TERRAIN/PLATOON DOCTRINES + 30-MATCH MINI-ROBIN");
    println!("=============================================================================");

    let starters = [
        ArmyDeck::starter_deck(FACTION_AEGIS),
        ArmyDeck::starter_deck(FACTION_FERRUM),
        ArmyDeck::starter_deck(FACTION_CHIMERA),
    ];

    println!("\n[S1] 60-CASE DEPLOYMENT GEOMETRY & PLATOON COHESION AUDIT (10 Doctrines x 3 Maps x 2 Sides):");
    println!("  DOCTRINE      SPEND%  FWD  TRN  COV%  STL  RES-U  PLT-Y-SPREAD  BELT-ERR  HQ-OK");
    let mut total_belt_err = 0usize;
    let mut total_hq_fail = 0usize;
    for plan in 1..NUM_AI_DEPLOYS as u8 {
        let mut spend_sum = 0i64;
        let mut fwd_sum = 0i64;
        let mut trn_sum = 0i64;
        let mut cov_pct_sum = 0i64;
        let mut stl_sum = 0i64;
        let mut res_sum = 0i64;
        let mut spread_sum = 0i64;
        let mut spread_cnt = 0i64;
        let mut belt_err = 0usize;
        let mut hq_ok = 0usize;

        for map_id in 0..NUM_MAPS {
            let b_fac = (map_id % 3) as u8;
            let r_fac = ((map_id + 1) % 3) as u8;
            let mut sess = GameSession::new_on_map(0x5000 + (plan as u32) * 32 + map_id as u32, 1, map_id as i32);
            sess.init_custom_match_with_diff(
                0x5000 + (plan as u32) * 32 + map_id as u32,
                1,
                map_id as i32,
                starters[b_fac as usize].clone(),
                starters[r_fac as usize].clone(),
                AI_DIFF_HARD,
            );
            sess.sim.emit_visual_events = false;
            sess.state.blue_ai = 1;
            sess.state.ai_deploy_plan = [plan, plan];
            let req0 = sess.state.req;
            // Run deploy flush via CMD_LAUNCH_BATTLE on tick 0
            sess.enqueue_command(Command::launch_battle());
            sess.step_live();

            let s = &sess.state;
            for team in 0..2u8 {
                let ti = team as usize;
                let spend = ((req0[ti] - s.req[ti]).max(0) * 100) / req0[ti].max(1);
                spend_sum += spend as i64;
                let (m_lo, m_hi) = deploy_max_x(team, DEPLOY_MAIN);
                let home_sec: i8 = if team == 0 { 0 } else { 4 };
                let mut fwd = 0i32;
                let mut trn = 0i32;
                let mut cov = 0i32;
                let mut tot_g = 0i32;
                let mut stl = 0i32;
                let mut idle_res = 0i32;
                let mut has_hq = false;
                let mut plt_ys: [Vec<i32>; MAX_PLATOONS] = std::array::from_fn(|_| Vec::new());

                for u in 0..MAX_UNITS {
                    if s.u_active[u] == 0 || s.u_team[u] != team || s.u_state[u] == STATE_EMBARKED {
                        continue;
                    }
                    let d = &UNIT_DEFS[s.u_type[u] as usize];
                    let ux = s.u_x[u] >> FP_SHIFT;
                    let uy = s.u_y[u] >> FP_SHIFT;
                    let utx = ux / TILE_PX;
                    let uty = uy / TILE_PX;
                    let (u_lo, u_hi) = deploy_max_x(team, d.deploy_tier);
                    // Allow +/- 4 tiles of Tick-1 movement after CMD_LAUNCH_BATTLE executed!
                    if utx < u_lo - 6 || utx > u_hi + 6 || uty < 1 || uty >= MAP_H as i32 - 1 {
                        belt_err += 1;
                    }
                    if d.is_command && s.zone_at_world(ux, uy) == home_sec {
                        has_hq = true;
                    }
                    if d.deploy_tier != DEPLOY_MAIN && ((team == 0 && utx > m_hi) || (team == 1 && utx < m_lo)) {
                        fwd += 1;
                    }
                    if d.transport_cap > 0 && s.u_passenger_cnt[u] > 0 && (s.u_order_flags[u] & FLAG_UNLOAD_AT_DEST) != 0 {
                        trn += 1;
                    }
                    if !d.is_air {
                        tot_g += 1;
                        let tt = s.tile_type[(uty.clamp(0, MAP_H as i32 - 1) as usize) * MAP_W + (utx.clamp(0, MAP_W as i32 - 1) as usize)];
                        if s.u_state[u] == STATE_GARRISONED
                            || matches!(tt, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER | TERRAIN_RUIN)
                        {
                            cov += 1;
                        }
                        if s.u_stealth_mode[u] != 0 {
                            stl += 1;
                        }
                        // Unordered non-garrisoned combat units in main belt count as Platoon Tactical Reserve!
                        if !d.is_command && !d.is_supply && !is_indirect_arty_def(d) && d.tab != TAB_REC
                            && s.u_state[u] == STATE_IDLE && (s.u_order_flags[u] & FLAG_UNLOAD_AT_DEST) == 0
                        {
                            idle_res += 1;
                        }
                        let p = s.u_platoon[u] as usize;
                        if p < 5 && !d.is_command && !d.is_supply && !is_indirect_arty_def(d) {
                            plt_ys[p].push(uty);
                        }
                    }
                }
                if has_hq { hq_ok += 1; } else { total_hq_fail += 1; }
                fwd_sum += fwd as i64;
                trn_sum += trn as i64;
                cov_pct_sum += ((cov * 100) / tot_g.max(1)) as i64;
                stl_sum += stl as i64;
                res_sum += idle_res as i64;
                for ys in &plt_ys {
                    if ys.len() >= 2 {
                        let lo = *ys.iter().min().unwrap();
                        let hi = *ys.iter().max().unwrap();
                        spread_sum += (hi - lo) as i64;
                        spread_cnt += 1;
                    }
                }
            }
        }
        total_belt_err += belt_err;
        println!(
            "  {:<12}  {:>4}%   {:>3.1}  {:>3.1}  {:>3}%  {:>3.1}   {:>4.1}      {:>4.1}t       {:>3}     {}/6",
            AI_DEPLOY_NAMES[plan as usize],
            spend_sum / 6,
            (fwd_sum as f64) / 6.0,
            (trn_sum as f64) / 6.0,
            cov_pct_sum / 6,
            (stl_sum as f64) / 6.0,
            (res_sum as f64) / 6.0,
            if spread_cnt > 0 { (spread_sum as f64) / (spread_cnt as f64) } else { 0.0 },
            belt_err,
            hq_ok,
        );
    }
    assert_eq!(total_belt_err, 0, "Deploy smoke test detected illegal deploy belt/OOB units!");
    assert_eq!(total_hq_fail, 0, "Deploy smoke test detected missing Home HQ CV lock!");

    // [S2] Short 30-Match Side-Swapped Mini Round-Robin across all 10 Doctrines!
    let mut specs: Vec<MatchSpec> = Vec::with_capacity(30);
    for idx in 0..15usize {
        let d1 = ((idx % 10) + 1) as u8;
        let d2 = (((idx + 3 + (idx / 5)) % 10) + 1) as u8;
        let d2 = if d2 == d1 { ((d1 % 10) + 1) as u8 } else { d2 };
        let map_id = idx % NUM_MAPS;
        let fa = (idx % 3) as u8;
        let fb = ((idx + 1) % 3) as u8;
        for side in 0..2usize {
            let (bf, bd, rf, rd) = if side == 0 { (fa, d1, fb, d2) } else { (fb, d2, fa, d1) };
            specs.push(MatchSpec {
                seed: 0x5200_0000u32 + (idx as u32) * 16 + (side as u32),
                map_id,
                b_fac: bf,
                r_fac: rf,
                b_reg: 0,
                r_reg: 0,
                b_strat: AI_STRAT_AUTO,
                r_strat: AI_STRAT_AUTO,
                b_axis: AI_AXIS_AUTO,
                r_axis: AI_AXIS_AUTO,
                b_deploy: bd,
                r_deploy: rd,
                b_deck: starters[bf as usize].clone(),
                r_deck: starters[rf as usize].clone(),
            });
        }
    }
    let t1 = Instant::now();
    let res = run_parallel_matches(&specs);
    let el = t1.elapsed().as_secs_f64();

    let mut bw = 0i32; let mut rw = 0i32; let mut dr = 0i32;
    let mut dw = [0i32; NUM_AI_DEPLOYS];
    let mut dl = [0i32; NUM_AI_DEPLOYS];
    let mut dd = [0i32; NUM_AI_DEPLOYS];
    let mut dn = [0i32; NUM_AI_DEPLOYS];
    let mut dvp = [0i64; NUM_AI_DEPLOYS];
    let mut dvp600 = [0i64; NUM_AI_DEPLOYS];
    let mut dreinf = [0i64; NUM_AI_DEPLOYS];
    let mut dcvl = [0i64; NUM_AI_DEPLOYS];
    for r in &res {
        let bd = r.b_deploy_eff as usize;
        let rd = r.r_deploy_eff as usize;
        let diff = (r.b_vp - r.r_vp) as i64;
        let diff6 = (r.early_vp_600[0] - r.early_vp_600[1]) as i64;
        dn[bd] += 1; dn[rd] += 1;
        dvp[bd] += diff; dvp[rd] -= diff;
        dvp600[bd] += diff6; dvp600[rd] -= diff6;
        dreinf[bd] += r.reinf_units[0] as i64; dreinf[rd] += r.reinf_units[1] as i64;
        dcvl[bd] += r.cvs_lost[0] as i64; dcvl[rd] += r.cvs_lost[1] as i64;
        match r.winner_team {
            0 => { bw += 1; dw[bd] += 1; dl[rd] += 1; }
            1 => { rw += 1; dw[rd] += 1; dl[bd] += 1; }
            _ => { dr += 1; dd[bd] += 1; dd[rd] += 1; }
        }
    }
    println!("\n[S2] 30-MATCH MINI ROUND-ROBIN SMOKE ({el:.1}s | Blue {bw}W - Red {rw}W - {dr}D):");
    println!("  DOCTRINE      N   W-L-D   WR%  VP@600  FINAL-VP  REINF  CVL");
    for d in 1..NUM_AI_DEPLOYS {
        let n = dn[d].max(1);
        let wr = ((dw[d] * 100) + (dd[d] * 50)) / n;
        println!(
            "  {:<12} {:>2}  {:>2}-{:>2}-{:>1}  {:>3}%   {:>+5}    {:>+6}   {:>4.1}  {:>3.1}",
            AI_DEPLOY_NAMES[d], dn[d], dw[d], dl[d], dd[d], wr,
            dvp600[d] / n as i64, dvp[d] / n as i64,
            dreinf[d] as f64 / n as f64, dcvl[d] as f64 / n as f64,
        );
    }
    println!("\n=== SMOKE TEST PASSED CLEANLY IN {:.1}s ===", t0.elapsed().as_secs_f64());
}

#[inline]
fn is_indirect_arty_def(d: &UnitDef) -> bool {
    (d.traits & TRAIT_INDIRECT_ARTY) != 0
}

/// Evolutionary Meta-Building Generation Tournament (`--gen <1|2|3|4>`):
/// Evaluates all currently active Official Regiments (`N_REGS` per faction = 3, 6, 9, or 12) in a
/// balanced cross-faction side-swapped round-robin across all 3 maps + a 10-Doctrine deployment probe,
/// printing exact Meta Kings, counter vulnerabilities, and dominant units to guide the next batch of 3 armies!
fn run_evolution_gen(gen_num: usize) {
    let t_start = Instant::now();
    let regs: [Vec<ArmyDeck>; 3] = [
        ArmyDeck::faction_regiments(FACTION_AEGIS),
        ArmyDeck::faction_regiments(FACTION_FERRUM),
        ArmyDeck::faction_regiments(FACTION_CHIMERA),
    ];
    let n_regs = regs[0].len();
    for (f, fac_regs) in regs.iter().enumerate() {
        assert_eq!(fac_regs.len(), n_regs, "All 3 factions must have equal regiment counts!");
        for (ri, d) in fac_regs.iter().enumerate() {
            if let Err(e) = d.validate() {
                panic!("Gen {gen_num} Regiment [F{f} R{ri}] {} invalid: {e}", d.name);
            }
            let ap = d.used_ap();
            assert!((47..=50).contains(&ap), "Regiment {} AP={ap} out of 47..=50!", d.name);
        }
    }

    println!("=============================================================================");
    println!(" EVOLUTIONARY META TOURNAMENT — GENERATION {gen_num} ({n_regs} ARMIES/FACTION = {} TOTAL)", n_regs * 3);
    println!("=============================================================================");

    // [G1] Cross-Faction Side-Swapped Regiment Round-Robin across all 3 maps!
    // If n_regs <= 3 (27 pairs), play ALL 3 maps x 2 sides = 162 matches!
    // If n_regs == 6 (108 pairs), play 2 rotating maps x 2 sides = 432 matches (or 1 map x 2 sides = 216)!
    // If n_regs >= 9, play 1 rotating map x 2 sides (486 for Gen 3, 864 for Gen 4)!
    let map_reps = if n_regs <= 3 { NUM_MAPS } else if n_regs <= 6 { 2 } else { 1 };
    let mut g1_specs: Vec<MatchSpec> = Vec::with_capacity(3 * n_regs * n_regs * map_reps * 2);
    let fac_pairs = [(0usize, 1usize), (1, 2), (2, 0)];
    for (pidx, &(fa, fb)) in fac_pairs.iter().enumerate() {
        for ra in 0..n_regs {
            for rb in 0..n_regs {
                for mr in 0..map_reps {
                    let map_id = if map_reps == NUM_MAPS { mr } else { (ra + rb + pidx + mr) % NUM_MAPS };
                    for side in 0..2usize {
                        let (bf, br, rf, rr) = if side == 0 {
                            (fa as u8, ra, fb as u8, rb)
                        } else {
                            (fb as u8, rb, fa as u8, ra)
                        };
                        g1_specs.push(MatchSpec {
                            seed: 0xE000_0000u32
                                + (gen_num as u32) * 1_000_000
                                + (pidx as u32) * 50_000
                                + (ra as u32) * 500
                                + (rb as u32) * 20
                                + (mr as u32) * 4
                                + (side as u32),
                            map_id,
                            b_fac: bf,
                            r_fac: rf,
                            b_reg: br,
                            r_reg: rr,
                            b_strat: AI_STRAT_AUTO,
                            r_strat: AI_STRAT_AUTO,
                            b_axis: AI_AXIS_AUTO,
                            r_axis: AI_AXIS_AUTO,
                            b_deploy: AI_DEPLOY_AUTO,
                            r_deploy: AI_DEPLOY_AUTO,
                            b_deck: regs[bf as usize][br].clone(),
                            r_deck: regs[rf as usize][rr].clone(),
                        });
                    }
                }
            }
        }
    }
    eprintln!("[GEN {gen_num} / G1] Running {} Regiment Round-Robin matches...", g1_specs.len());
    let t1 = Instant::now();
    let g1_res = run_parallel_matches(&g1_specs);
    let el1 = t1.elapsed().as_secs_f64();
    eprintln!("[GEN {gen_num} / G1] Done in {:.1}s!", el1);

    let mut fw = [0i32; 3]; let mut fl = [0i32; 3]; let mut fd = [0i32; 3]; let mut fvp = [0i64; 3];
    let mut h2h_w = [[0i32; 3]; 3]; let mut h2h_d = [[0i32; 3]; 3]; let mut h2h_n = [[0i32; 3]; 3];
    let mut side_w = [0i32; 2]; let mut side_d = 0i32;
    let mut rw = vec![vec![0i32; n_regs]; 3];
    let mut rl = vec![vec![0i32; n_regs]; 3];
    let mut rd = vec![vec![0i32; n_regs]; 3];
    let mut r_bw = vec![vec![0i32; n_regs]; 3];
    let mut r_rw = vec![vec![0i32; n_regs]; 3];
    let mut rvp = vec![vec![0i64; n_regs]; 3];
    let mut rvp6 = vec![vec![0i64; n_regs]; 3];
    let mut r_map_w = vec![vec![[0i32; NUM_MAPS]; n_regs]; 3];
    let mut r_map_d = vec![vec![[0i32; NUM_MAPS]; n_regs]; 3];
    let mut r_map_n = vec![vec![[0i32; NUM_MAPS]; n_regs]; 3];
    let mut r_dep_id = vec![vec![0u8; n_regs]; 3];
    let mut r_str_id = vec![vec![0u8; n_regs]; 3];
    let mut r_dep_pct = vec![vec![0i64; n_regs]; 3];
    let mut r_cvl = vec![vec![0i64; n_regs]; 3];
    let mut dep_w = [0i32; NUM_AI_DEPLOYS];
    let mut dep_d = [0i32; NUM_AI_DEPLOYS];
    let mut dep_n = [0i32; NUM_AI_DEPLOYS];
    let mut dep_vp = [0i64; NUM_AI_DEPLOYS];
    let mut ut_all = [UnitTelemetry::default(); NUM_UNIT_TYPES];

    for r in &g1_res {
        let bf = r.b_fac as usize; let rf = r.r_fac as usize;
        let diff = (r.b_vp - r.r_vp) as i64;
        let diff6 = (r.early_vp_600[0] - r.early_vp_600[1]) as i64;
        fvp[bf] += diff; fvp[rf] -= diff;
        rvp[bf][r.b_reg] += diff; rvp[rf][r.r_reg] -= diff;
        rvp6[bf][r.b_reg] += diff6; rvp6[rf][r.r_reg] -= diff6;
        r_dep_id[bf][r.b_reg] = r.b_deploy_eff; r_dep_id[rf][r.r_reg] = r.r_deploy_eff;
        r_str_id[bf][r.b_reg] = r.b_strat_eff; r_str_id[rf][r.r_reg] = r.r_strat_eff;
        r_dep_pct[bf][r.b_reg] += r.deploy_spend_pct[0] as i64;
        r_dep_pct[rf][r.r_reg] += r.deploy_spend_pct[1] as i64;
        r_cvl[bf][r.b_reg] += r.cvs_lost[0] as i64;
        r_cvl[rf][r.r_reg] += r.cvs_lost[1] as i64;
        h2h_n[bf][rf] += 1; h2h_n[rf][bf] += 1;
        r_map_n[bf][r.b_reg][r.map_id] += 1; r_map_n[rf][r.r_reg][r.map_id] += 1;
        let bd = (r.b_deploy_eff as usize).min(NUM_AI_DEPLOYS - 1);
        let rd_i = (r.r_deploy_eff as usize).min(NUM_AI_DEPLOYS - 1);
        dep_n[bd] += 1; dep_n[rd_i] += 1;
        dep_vp[bd] += diff; dep_vp[rd_i] -= diff;
        match r.winner_team {
            0 => {
                side_w[0] += 1;
                fw[bf] += 1; fl[rf] += 1; h2h_w[bf][rf] += 1;
                rw[bf][r.b_reg] += 1; r_bw[bf][r.b_reg] += 1; r_map_w[bf][r.b_reg][r.map_id] += 1;
                rl[rf][r.r_reg] += 1;
                dep_w[bd] += 1;
            }
            1 => {
                side_w[1] += 1;
                fw[rf] += 1; fl[bf] += 1; h2h_w[rf][bf] += 1;
                rw[rf][r.r_reg] += 1; r_rw[rf][r.r_reg] += 1; r_map_w[rf][r.r_reg][r.map_id] += 1;
                rl[bf][r.b_reg] += 1;
                dep_w[rd_i] += 1;
            }
            _ => {
                side_d += 1;
                fd[bf] += 1; fd[rf] += 1; h2h_d[bf][rf] += 1; h2h_d[rf][bf] += 1;
                rd[bf][r.b_reg] += 1; rd[rf][r.r_reg] += 1;
                r_map_d[bf][r.b_reg][r.map_id] += 1; r_map_d[rf][r.r_reg][r.map_id] += 1;
                dep_d[bd] += 1; dep_d[rd_i] += 1;
            }
        }
        for u in 0..NUM_UNIT_TYPES {
            ut_all[u].spawned += r.ut_stats[u].spawned;
            ut_all[u].lost += r.ut_stats[u].lost;
            ut_all[u].kills_est += r.ut_stats[u].kills_est;
            ut_all[u].req_lost += r.ut_stats[u].req_lost;
            ut_all[u].req_dealt_val += r.ut_stats[u].req_dealt_val;
        }
    }

    println!("\n[G1] {}-MATCH REGIMENT ROUND-ROBIN ({el1:.1}s | Blue {}W vs Red {}W vs {}D):", g1_res.len(), side_w[0], side_w[1], side_d);
    for f in 0..3usize {
        let tot = (fw[f] + fl[f] + fd[f]).max(1);
        let sc = ((fw[f] * 100) + (fd[f] * 50)) / tot;
        println!(
            "  {:<9}: {:>3}W - {:>3}L - {:>3}D ({:>2}% Score) | Avg VP: {:>+4}",
            FACTION_META[f].code, fw[f], fl[f], fd[f], sc, fvp[f] / tot as i64
        );
    }
    println!("  FACTION H2H:");
    for a in 0..3usize {
        print!("    {:<9}", FACTION_META[a].code);
        for b in 0..3usize {
            if a == b { print!("  ---            "); } else {
                let n = h2h_n[a][b].max(1);
                let sc = ((h2h_w[a][b] * 100) + (h2h_d[a][b] * 50)) / n;
                print!("  {:>2}%({:>2}W-{:>2}D)    ", sc, h2h_w[a][b], h2h_d[a][b]);
            }
        }
        println!();
    }

    // Rank all Regiments descending
    let mut ranked: Vec<(usize, usize, i32, i64)> = Vec::with_capacity(3 * n_regs);
    for f in 0..3usize {
        for ri in 0..n_regs {
            let n = (rw[f][ri] + rl[f][ri] + rd[f][ri]).max(1);
            let wr = ((rw[f][ri] * 100) + (rd[f][ri] * 50)) / n;
            ranked.push((f, ri, wr, rvp[f][ri] / n as i64));
        }
    }
    ranked.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.3.cmp(&a.3)));

    println!("\n  GEN {gen_num} REGIMENT LEADERBOARD ({} Total Regiments):", 3 * n_regs);
    println!("  RK  FAC      REGIMENT               GEN   DEPLOY       STRAT        W-L-D   B/R   WR%  VP600  VP   M0/M1/M2%  DEP% CVL");
    for (rank, &(f, ri, wr, vp)) in ranked.iter().enumerate() {
        let n = (rw[f][ri] + rl[f][ri] + rd[f][ri]).max(1);
        let g_tag = format!("G{}", (ri / 3) + 1);
        let m_sc: [i32; 3] = std::array::from_fn(|m| {
            ((r_map_w[f][ri][m] * 100) + (r_map_d[f][ri][m] * 50)) / r_map_n[f][ri][m].max(1)
        });
        println!(
            "  {:>2}. {:<8} {:<22} {:<4} {:<12} {:<11} {:>2}-{:>2}-{:>2} {:>2}/{:>2}  {:>3}% {:>+5} {:>+4}  {:>2}/{:>2}/{:>2}%  {:>3}% {:>3.1}",
            rank + 1,
            FACTION_META[f].code,
            regs[f][ri].name,
            g_tag,
            AI_DEPLOY_NAMES[(r_dep_id[f][ri] as usize).min(NUM_AI_DEPLOYS - 1)],
            AI_STRAT_NAMES[(r_str_id[f][ri] as usize).min(NUM_AI_STRATS - 1)],
            rw[f][ri], rl[f][ri], rd[f][ri],
            r_bw[f][ri], r_rw[f][ri],
            wr,
            rvp6[f][ri] / n as i64,
            vp,
            m_sc[0].min(99), m_sc[1].min(99), m_sc[2].min(99),
            r_dep_pct[f][ri] / n as i64,
            (r_cvl[f][ri] as f64) / (n as f64),
        );
    }

    println!("\n  AUTO-DEPLOY DOCTRINE STANDINGS IN GEN {gen_num}:");
    for d in 1..NUM_AI_DEPLOYS {
        if dep_n[d] == 0 { continue; }
        let sc = ((dep_w[d] * 100) + (dep_d[d] * 50)) / dep_n[d];
        println!("    {:<12}: {:>3} games | Score {:>2}% | Avg VP {:>+4}", AI_DEPLOY_NAMES[d], dep_n[d], sc, dep_vp[d] / dep_n[d] as i64);
    }

    // Print Top 12 highest-impact unit types (min 12 spawns) driving Gen N meta!
    let mut unit_effs: Vec<(usize, f64, u32, u32)> = Vec::new();
    for u in 0..NUM_UNIT_TYPES {
        let st = ut_all[u];
        if st.spawned >= 12 && !UNIT_DEFS[u].is_supply {
            let eff = if st.req_lost > 0 {
                st.req_dealt_val as f64 / st.req_lost as f64
            } else {
                st.req_dealt_val as f64 / (UNIT_DEFS[u].cost.max(1) as f64)
            };
            unit_effs.push((u, eff, st.spawned, st.kills_est));
        }
    }
    unit_effs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    println!("\n  TOP 12 META-DRIVING UNITS (REQ Efficiency, min 12 spawns):");
    for &(u, eff, spw, kls) in unit_effs.iter().take(12) {
        let d = &UNIT_DEFS[u];
        println!(
            "    [{:>3}] {:<8} {:<5} {:<22} | Spw:{:>4} Kill:{:>4} | Eff:{:>5.2}x",
            u, FACTION_META[d.faction as usize].code, d.code, d.name, spw, kls, eff
        );
    }
    println!("\n=== GEN {gen_num} TOURNAMENT COMPLETE IN {:.1}s ===", t_start.elapsed().as_secs_f64());
}

/// Full Deployment Strategy Round-Robin Suite & 36-Regiment Championship (`--deploy-league`):
///   DS1 (540 matches): Full 10x10 Deployment Strategy Round-Robin (all 45 distinct pairs x 3 maps x 2 sides x 2 fac rotations = 108 matches/doctrine!)
///                      Produces Global Standings, 10x10 Counter-Matrix, Map x Side optimal deploy, Faction & Matchup optimal deploy!
///   DS2 (864 matches): Full 36-Regiment (12/Faction across Gen 1-4) Cross-Faction Side-Swapped Championship!
fn run_deploy_league() {
    let t_start = Instant::now();
    let regs: [Vec<ArmyDeck>; 3] = [
        ArmyDeck::faction_regiments(FACTION_AEGIS),
        ArmyDeck::faction_regiments(FACTION_FERRUM),
        ArmyDeck::faction_regiments(FACTION_CHIMERA),
    ];
    let n_regs = regs[0].len();
    for (f, fac_regs) in regs.iter().enumerate() {
        for (ri, d) in fac_regs.iter().enumerate() {
            if let Err(e) = d.validate() {
                panic!("Regiment [F{f} R{ri}] {} invalid: {e}", d.name);
            }
        }
    }

    println!("=============================================================================");
    println!(" NEON ORDER — FULL 10x10 DEPLOYMENT STRATEGY LEAGUE & {}-REGIMENT CHAMPIONSHIP", n_regs * 3);
    println!("=============================================================================");

    // =========================================================================
    // DS1: 540-Match Full 10x10 Deployment Strategy Round-Robin!
    //      45 distinct unordered pairs x 3 maps x 2 sides x 2 faction pairings = 540 matches (108/doctrine!)
    // =========================================================================
    let mut ds1_specs: Vec<MatchSpec> = Vec::with_capacity(540);
    let mut pair_idx = 0usize;
    let fac_pairs = [(0usize, 1usize), (1, 2), (2, 0)];
    for d1 in 1..NUM_AI_DEPLOYS as u8 {
        for d2 in (d1 + 1)..NUM_AI_DEPLOYS as u8 {
            for map_id in 0..NUM_MAPS {
                for frot in 0..2usize {
                    let (fa, fb) = fac_pairs[(pair_idx + map_id + frot) % 3];
                    for side in 0..2usize {
                        let (bf, bd, rf, rd) = if side == 0 {
                            (fa as u8, d1, fb as u8, d2)
                        } else {
                            (fb as u8, d2, fa as u8, d1)
                        };
                        ds1_specs.push(MatchSpec {
                            seed: 0xD510_0000u32
                                + (pair_idx as u32) * 100
                                + (map_id as u32) * 10
                                + (frot as u32) * 2
                                + (side as u32),
                            map_id,
                            b_fac: bf,
                            r_fac: rf,
                            b_reg: 0,
                            r_reg: 0,
                            b_strat: AI_STRAT_AUTO,
                            r_strat: AI_STRAT_AUTO,
                            b_axis: AI_AXIS_AUTO,
                            r_axis: AI_AXIS_AUTO,
                            b_deploy: bd,
                            r_deploy: rd,
                            b_deck: regs[bf as usize][0].clone(),
                            r_deck: regs[rf as usize][0].clone(),
                        });
                    }
                }
            }
            pair_idx += 1;
        }
    }
    eprintln!("[DS1] Running {} Full 10x10 Deployment Strategy Round-Robin matches...", ds1_specs.len());
    let t1 = Instant::now();
    let ds1_res = run_parallel_matches(&ds1_specs);
    let el1 = t1.elapsed().as_secs_f64();
    eprintln!("[DS1] Done in {:.1}s!", el1);

    let mut dw = [0i32; NUM_AI_DEPLOYS];
    let mut dl = [0i32; NUM_AI_DEPLOYS];
    let mut dd = [0i32; NUM_AI_DEPLOYS];
    let mut dvp = [0i64; NUM_AI_DEPLOYS];
    let mut dvp6 = [0i64; NUM_AI_DEPLOYS];
    let mut ddep = [0i64; NUM_AI_DEPLOYS];
    let mut dreinf = [0i64; NUM_AI_DEPLOYS];
    let mut dcvl = [0i64; NUM_AI_DEPLOYS];
    let mut mat_w = [[0i32; NUM_AI_DEPLOYS]; NUM_AI_DEPLOYS];
    let mut mat_d = [[0i32; NUM_AI_DEPLOYS]; NUM_AI_DEPLOYS];
    let mut mat_n = [[0i32; NUM_AI_DEPLOYS]; NUM_AI_DEPLOYS];
    let mut ms_w = [[[0i32; NUM_AI_DEPLOYS]; 2]; NUM_MAPS];
    let mut ms_d = [[[0i32; NUM_AI_DEPLOYS]; 2]; NUM_MAPS];
    let mut ms_n = [[[0i32; NUM_AI_DEPLOYS]; 2]; NUM_MAPS];
    let mut mf_w = [[[0i32; NUM_AI_DEPLOYS]; 3]; NUM_MAPS];
    let mut mf_d = [[[0i32; NUM_AI_DEPLOYS]; 3]; NUM_MAPS];
    let mut mf_n = [[[0i32; NUM_AI_DEPLOYS]; 3]; NUM_MAPS];
    let mut fmu_w = [[[0i32; NUM_AI_DEPLOYS]; 3]; 3]; // [my_fac][enemy_fac][deploy]
    let mut fmu_d = [[[0i32; NUM_AI_DEPLOYS]; 3]; 3];
    let mut fmu_n = [[[0i32; NUM_AI_DEPLOYS]; 3]; 3];
    let mut side_w = [0i32; 2];

    for r in &ds1_res {
        let bd = r.b_deploy_eff as usize;
        let rd = r.r_deploy_eff as usize;
        let bf = r.b_fac as usize;
        let rf = r.r_fac as usize;
        let m = r.map_id;
        let diff = (r.b_vp - r.r_vp) as i64;
        let diff6 = (r.early_vp_600[0] - r.early_vp_600[1]) as i64;
        dvp[bd] += diff; dvp[rd] -= diff;
        dvp6[bd] += diff6; dvp6[rd] -= diff6;
        ddep[bd] += r.deploy_spend_pct[0] as i64; ddep[rd] += r.deploy_spend_pct[1] as i64;
        dreinf[bd] += r.reinf_units[0] as i64; dreinf[rd] += r.reinf_units[1] as i64;
        dcvl[bd] += r.cvs_lost[0] as i64; dcvl[rd] += r.cvs_lost[1] as i64;
        mat_n[bd][rd] += 1; mat_n[rd][bd] += 1;
        ms_n[m][0][bd] += 1; ms_n[m][1][rd] += 1;
        mf_n[m][bf][bd] += 1; mf_n[m][rf][rd] += 1;
        fmu_n[bf][rf][bd] += 1; fmu_n[rf][bf][rd] += 1;
        match r.winner_team {
            0 => {
                side_w[0] += 1;
                dw[bd] += 1; dl[rd] += 1;
                mat_w[bd][rd] += 1;
                ms_w[m][0][bd] += 1;
                mf_w[m][bf][bd] += 1;
                fmu_w[bf][rf][bd] += 1;
            }
            1 => {
                side_w[1] += 1;
                dw[rd] += 1; dl[bd] += 1;
                mat_w[rd][bd] += 1;
                ms_w[m][1][rd] += 1;
                mf_w[m][rf][rd] += 1;
                fmu_w[rf][bf][rd] += 1;
            }
            _ => {
                dd[bd] += 1; dd[rd] += 1;
                mat_d[bd][rd] += 1; mat_d[rd][bd] += 1;
                ms_d[m][0][bd] += 1; ms_d[m][1][rd] += 1;
                mf_d[m][bf][bd] += 1; mf_d[m][rf][rd] += 1;
                fmu_d[bf][rf][bd] += 1; fmu_d[rf][bf][rd] += 1;
            }
        }
    }

    println!("\n[DS1] {}-MATCH 10x10 DEPLOYMENT STRATEGY ROUND-ROBIN ({el1:.1}s | Blue {}W vs Red {}W):", ds1_res.len(), side_w[0], side_w[1]);
    println!("  RK  DOCTRINE       W  -  L  -  D   WR%  VP@600  AVG-VP  DEP%  REINF  CVL");
    let mut d_rank: Vec<(usize, i32, i64)> = (1..NUM_AI_DEPLOYS).map(|d| {
        let n = (dw[d] + dl[d] + dd[d]).max(1);
        let wr = ((dw[d] * 100) + (dd[d] * 50)) / n;
        (d, wr, dvp[d] / n as i64)
    }).collect();
    d_rank.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
    for (rk, &(d, wr, vp)) in d_rank.iter().enumerate() {
        let n = (dw[d] + dl[d] + dd[d]).max(1);
        println!(
            "  {:>2}. {:<12} {:>3} - {:>3} - {:>3}  {:>3}%  {:>+5}   {:>+5}   {:>3}%   {:>4.1}  {:>3.1}",
            rk + 1, AI_DEPLOY_NAMES[d], dw[d], dl[d], dd[d], wr,
            dvp6[d] / n as i64, vp,
            ddep[d] / n as i64, dreinf[d] as f64 / n as f64, dcvl[d] as f64 / n as f64,
        );
    }

    println!("\n  10x10 DEPLOYMENT COUNTER-MATRIX (Row Score% vs Col across 12 matches/pair):");
    let short_hdr = ["SPEAR", "BROAD", "WOODS", "URBAN", "RIDGE", "RIVER", "FWDBL", "AIRCV", "SIEGE", "RESEL"];
    print!("                ");
    for h in &short_hdr { print!(" {:>5}", h); }
    println!();
    for a in 1..NUM_AI_DEPLOYS {
        print!("    {:<12}", AI_DEPLOY_NAMES[a]);
        for b in 1..NUM_AI_DEPLOYS {
            if a == b { print!("   ---"); } else {
                let sc = ((mat_w[a][b] * 100) + (mat_d[a][b] * 50)) / mat_n[a][b].max(1);
                print!("  {:>3}%", sc);
            }
        }
        println!();
    }

    let map_labels = ["MAP 0: FULDA SPRAWL", "MAP 1: BLACK FOREST", "MAP 2: BLACKOUT AIRFIELD"];
    println!("\n  MAP x SIDE & MAP x FACTION OPTIMAL DEPLOYMENT DOCTRINE:");
    for m in 0..NUM_MAPS {
        println!("    --- {} ---", map_labels[m]);
        for side in 0..2usize {
            let lbl = if side == 0 { "BLUE(W)" } else { "RED (E)" };
            let mut best = (1usize, -1i32);
            let mut runner = (1usize, -1i32);
            for d in 1..NUM_AI_DEPLOYS {
                let sc = ((ms_w[m][side][d] * 100) + (ms_d[m][side][d] * 50)) / ms_n[m][side][d].max(1);
                if sc > best.1 { runner = best; best = (d, sc); } else if sc > runner.1 { runner = (d, sc); }
            }
            println!("      {:<9} -> #1 {:<12} ({:>2}%) | #2 {:<12} ({:>2}%)", lbl, AI_DEPLOY_NAMES[best.0], best.1, AI_DEPLOY_NAMES[runner.0], runner.1);
        }
        for f in 0..3usize {
            let mut best = (1usize, -1i32);
            let mut runner = (1usize, -1i32);
            for d in 1..NUM_AI_DEPLOYS {
                let sc = ((mf_w[m][f][d] * 100) + (mf_d[m][f][d] * 50)) / mf_n[m][f][d].max(1);
                if sc > best.1 { runner = best; best = (d, sc); } else if sc > runner.1 { runner = (d, sc); }
            }
            println!("      {:<9} -> #1 {:<12} ({:>2}%) | #2 {:<12} ({:>2}%)", FACTION_META[f].code, AI_DEPLOY_NAMES[best.0], best.1, AI_DEPLOY_NAMES[runner.0], runner.1);
        }
    }

    println!("\n  FACTION-MATCHUP OPTIMAL DEPLOYMENT DOCTRINE (Honest Lobby Intel):");
    for mf in 0..3usize {
        for ef in 0..3usize {
            if mf == ef { continue; }
            let mut best = (1usize, -1i32);
            let mut runner = (1usize, -1i32);
            for d in 1..NUM_AI_DEPLOYS {
                let sc = ((fmu_w[mf][ef][d] * 100) + (fmu_d[mf][ef][d] * 50)) / fmu_n[mf][ef][d].max(1);
                if sc > best.1 { runner = best; best = (d, sc); } else if sc > runner.1 { runner = (d, sc); }
            }
            println!(
                "    {:<8} vs {:<8} -> #1 {:<12} ({:>2}%) | #2 {:<12} ({:>2}%)",
                FACTION_META[mf].code, FACTION_META[ef].code,
                AI_DEPLOY_NAMES[best.0], best.1, AI_DEPLOY_NAMES[runner.0], runner.1
            );
        }
    }

    // =========================================================================
    // DS2: Full Cross-Faction Side-Swapped Championship over ALL Regiments!
    // =========================================================================
    println!();
    run_evolution_gen((n_regs / 3).max(1));
    println!("\n=== DEPLOYMENT STRATEGY LEAGUE COMPLETE IN {:.1}s ===", t_start.elapsed().as_secs_f64());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--deploy-smoke") {
        run_deploy_smoke_test();
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--gen") {
        let gen_num = args.get(pos + 1).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1);
        run_evolution_gen(gen_num);
        return;
    }
    if args.iter().any(|a| a == "--deploy-league") {
        run_deploy_league();
        return;
    }
    if args.iter().any(|a| a == "--diag-side") {
        run_diag_side();
        return;
    }
    if args.iter().any(|a| a == "--grand-league") {
        run_grand_league();
        return;
    }
    if args.iter().any(|a| a == "--counter-meta") {
        run_counter_meta_showdown();
        return;
    }
    let has_c = args.iter().any(|a| a == "--stage-c");
    let has_a = args.iter().any(|a| a == "--stage-a");
    let has_e = args.iter().any(|a| a == "--stage-e");
    let has_d = args.iter().any(|a| a == "--stage-d");
    if has_c || has_a || has_e || has_d {
        if has_a { run_role_fitness_suite(); }
        if has_c { run_economy_ap_avail_audit(); }
        if has_e { run_tactical_proof_suite(); }
        if has_d { run_grand_regiment_and_strategy_tournament(); }
        return;
    }
    run_role_fitness_suite();
    run_economy_ap_avail_audit();
    run_tactical_proof_suite();
    run_tournament();
}
