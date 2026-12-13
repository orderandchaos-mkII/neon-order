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

use neon_order::engine::deck::ArmyDeck;
use neon_order::engine::factions::*;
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

fn main() {
    if std::env::args().any(|a| a == "--stage-c") {
        run_economy_ap_avail_audit();
        return;
    }
    run_role_fitness_suite();
    run_economy_ap_avail_audit();
    if std::env::args().any(|a| a == "--stage-a") {
        return;
    }
    run_tournament();
}
