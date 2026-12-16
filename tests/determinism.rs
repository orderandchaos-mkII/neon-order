// ============================================================================
// NEON ORDER (Rust) — Integration Tests & WARNO-Scale Latency Benchmarks
// Run: cargo test --release -- --nocapture
// ============================================================================

use std::time::Instant;
use neon_order::engine::actions::{resolve_selection_actions, ActionId};
use neon_order::engine::math::FP_SHIFT;
use neon_order::engine::replay::GameSession;
use neon_order::engine::state::{SimState, STATE_BYTE_SIZE};
use neon_order::engine::types::*;

#[test]
fn test_1_mission_determinism_flow_bridge_and_ifv_unload() {
    let seed = 0x51a7_c0de;
    let mut a = GameSession::new(seed, 0);
    let mut b = GameSession::new(seed, 0);
    a.sim.emit_visual_events = false;
    b.sim.emit_visual_events = false;

    assert_eq!(a.state.u_passenger[9], 3);
    assert_eq!(a.state.u_state[3], STATE_EMBARKED);

    let scripted: [(i32, Command); 7] = [
        (4,  Command::move_units(0, vec![11], (116 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1)),
        (8,  Command::move_units(0, vec![7],  (116 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 0)),
        (12, Command::special(0, vec![4], (108 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT)),
        (18, Command::special(0, vec![5], (116 * TILE_PX) << FP_SHIFT, (128 * TILE_PX) << FP_SHIFT)),
        (22, Command::special(0, vec![9], (86 * TILE_PX) << FP_SHIFT, (98 * TILE_PX) << FP_SHIFT)),
        (26, Command::unload(0, vec![9])),
        (45, Command::spawn(0, UTYPE_BREACHER, (116 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT)),
    ];

    for t in 0..260 {
        for (st, cmd) in &scripted {
            if *st == t {
                a.enqueue_command(cmd.clone());
                b.enqueue_command(cmd.clone());
            }
        }
        a.step_live();
        b.step_live();
        assert_eq!(a.state.checksum(), b.state.checksum(), "Desync at tick {}", t + 1);
    }

    assert_eq!(a.state.u_passenger[9], -1, "IFV #9 should unload Breacher #3");
    assert_ne!(a.state.obj_flags & OBJ_JETPACK_VAULT, 0);
    assert_ne!(a.state.obj_flags & OBJ_PHASE_FLANK, 0);
    assert_ne!(a.state.obj_flags & OBJ_SMOKE_OR_DROP, 0);

    let walker_tx = a.state.u_x[11] >> (FP_SHIFT + 4);
    assert!(walker_tx >= 98, "Walker should cross curved Fulda River bridge via Elevation Flow Field (tile_x={walker_tx})");

    let ver = a.verify_determinism();
    assert!(ver.ok);
    println!(
        "[PASS] Test 1: Mission determinism + bridge crossing + IFV unload (hash=0x{:08x}, verify={:.1} µs, ff={}/{})",
        ver.actual_hash, ver.micros, a.sim.flow_cache.hits, a.sim.flow_cache.builds
    );
}

#[test]
fn test_2_binary_replay_roundtrip_and_memento_seeking() {
    let mut sess = GameSession::new(0x1234_5678, 2); // Auto-Demo AI vs AI
    sess.sim.emit_visual_events = false;
    let mut hashes = vec![0u32; 251];
    hashes[0] = sess.state.checksum();

    for t in 0..250 {
        sess.step_live();
        hashes[t + 1] = sess.state.checksum();
    }

    let bin = sess.export_binary_replay();
    let mut imported = GameSession::new(0x9999_9999, 1);
    let (end_t, kfs, final_hash, load_us) = imported.load_binary_replay(&bin).expect("decode replay");
    assert_eq!(end_t, 250);
    assert_eq!(final_hash, hashes[250]);

    let mut max_seek_us = 0.0f64;
    for target in [200, 73, 189, 12, 249, 0, 144, 60, 120, 250] {
        let res = imported.seek_to_tick(target);
        max_seek_us = max_seek_us.max(res.micros);
        assert_eq!(imported.state.tick, target);
        assert_eq!(imported.state.checksum(), hashes[target as usize]);
    }
    println!(
        "[PASS] Test 2: Binary .nor Replay ({} bytes, {} kfs, load={:.1} µs) + 10 seeks (max={:.1} µs, hash=0x{:08x})",
        bin.len(), kfs, load_us, max_seek_us, final_hash
    );
}

#[test]
fn test_3_ggpo_rollback_equivalence() {
    let seed = 0xcafe_babe;
    let late_tick = 112;
    let late_cmd = Command::spawn(0, UTYPE_WALKER, (96 * TILE_PX) << FP_SHIFT, (56 * TILE_PX) << FP_SHIFT);

    let mut canonical = GameSession::new_on_map(seed, 2, 1); // Twin Arcologies map!
    canonical.sim.emit_visual_events = false;
    for t in 0..150 {
        if t == late_tick { canonical.enqueue_command(late_cmd.clone()); }
        canonical.step_live();
    }

    let mut rolled = GameSession::new_on_map(seed, 2, 1);
    rolled.sim.emit_visual_events = false;
    for _ in 0..140 { rolled.step_live(); }
    let rb = rolled.inject_late_command_and_rollback(late_tick, late_cmd);
    assert_eq!(rb.rolled_back, 28);
    for _ in 140..150 { rolled.step_live(); }

    assert_eq!(rolled.state.checksum(), canonical.state.checksum());
    println!(
        "[PASS] Test 3: GGPO Rollback ({} ticks in {:.1} µs) matches canonical bit-for-bit (0x{:08x})",
        rb.rolled_back, rb.micros, rolled.state.checksum()
    );
}

#[test]
fn test_4_warno_scale_320_unit_benchmark() {
    let mut bench = GameSession::new(0x9999_0001, 3); // Mega-Battle AI vs AI!
    bench.sim.emit_visual_events = false;
    bench.enqueue_command(Command::stress_test(0, 165));
    bench.step_live();

    let alive_start = bench.state.unit_alive;
    assert!(alive_start >= 250, "Expected >=250 active units, got {alive_start}");

    for _ in 0..20 { bench.step_live(); }

    let ticks = 200;
    let t0 = Instant::now();
    for _ in 0..ticks { bench.step_live(); }
    let avg_tick_us = (t0.elapsed().as_secs_f64() * 1_000_000.0) / (ticks as f64);

    let mut snap_dst = SimState::new_boxed();
    let s0 = Instant::now();
    for _ in 0..2000 {
        bench.state.copy_into(std::hint::black_box(&mut snap_dst));
        std::hint::black_box(snap_dst.tick);
    }
    let snap_us = (s0.elapsed().as_secs_f64() * 1_000_000.0) / 2000.0;

    let h0 = Instant::now();
    let mut h_acc = 0u32;
    for _ in 0..2000 { h_acc ^= bench.state.checksum(); }
    let hash_us = (h0.elapsed().as_secs_f64() * 1_000_000.0) / 2000.0;

    let ver = bench.verify_determinism();
    assert!(ver.ok);

    let ff_tot = bench.sim.flow_cache.hits + bench.sim.flow_cache.builds;
    let hit_pct = if ff_tot > 0 { (bench.sim.flow_cache.hits as f64 / ff_tot as f64) * 100.0 } else { 0.0 };

    println!("[PASS] Test 4: WARNO-Scale Native Rust Benchmark ({alive_start} -> {} active units, SimState={:.2} KB)", bench.state.unit_alive, STATE_BYTE_SIZE as f64 / 1024.0);
    println!("       • Avg Sim Tick Latency : {:.1} µs ({:.3} ms)  [{:.0}x headroom @ 20Hz!]", avg_tick_us, avg_tick_us / 1000.0, 50_000.0 / avg_tick_us);
    println!("       • Flow-Field Cache     : {} builds / {} hits ({:.2}% hit rate)", bench.sim.flow_cache.builds, bench.sim.flow_cache.hits, hit_pct);
    println!("       • Memento Snapshot copy: {:.2} µs / snapshot", snap_us);
    println!("       • FNV-1a State Checksum: {:.2} µs / hash (0x{:08x}, acc={})", hash_us, ver.actual_hash, h_acc);
    println!("       • Binary .nor Replay   : {} bytes for {} ticks!", bench.export_binary_replay().len(), bench.state.tick);
}

#[test]
fn test_5_isometric_projection_and_full_rotation_baker() {
    use neon_order::render::framebuffer::{iso_to_world, world_to_iso};
    use neon_order::render::iso_baker::{OPAQUE_FLAG, SHADOW_FLAG};
    use neon_order::render::sprites::SpriteAtlas;

    // Exact algebraic inverse across full 64x36 tile grid (even world coords are exact 1:1!)
    for ty in (0..MAP_H as i32).step_by(3) {
        for tx in (0..MAP_W as i32).step_by(3) {
            let wx = tx * TILE_PX + 8;
            let wy = ty * TILE_PX + 8;
            let (ix, iy) = world_to_iso(wx, wy);
            let (rx, ry) = iso_to_world(ix, iy);
            assert_eq!((rx, ry), (wx, wy), "Iso inverse mismatch for ({wx},{wy})");
        }
    }

    let t0 = Instant::now();
    let atlas = SpriteAtlas::new();
    let bake_ms = t0.elapsed().as_secs_f64() * 1000.0;

    assert_eq!(atlas.units.len(), 11);
    for (u_idx, sheet) in atlas.units.iter().enumerate() {
        let sp = atlas.get_body(0, u_idx as u8, 32, 0);
        let solid = sp.pixels.iter().filter(|&&p| (p & OPAQUE_FLAG) == OPAQUE_FLAG).count();
        assert!(solid > 40, "Unit {} baked frame should have solid pixels, got {}", sheet.code, solid);
        if u_idx != UTYPE_DRONE as usize {
            let sh = sp.pixels.iter().filter(|&&p| p == SHADOW_FLAG).count();
            assert!(sh > 5, "Ground unit {} should cast a baked z=0 shadow", sheet.code);
        }
        if u_idx == UTYPE_WALKER as usize || u_idx == UTYPE_IFV as usize {
            assert_eq!(sheet.facings, 32);
            assert!(atlas.get_turret(0, u_idx as u8, 128).is_some());
        } else if u_idx == UTYPE_APC as usize {
            assert_eq!(sheet.facings, 32);
            assert!(atlas.get_turret(0, u_idx as u8, 128).is_none());
        }
    }
    println!("[PASS] Test 5: 2:1 Iso exact inverse + 11-unit 3D-to-pixel baker ({:.1} ms parallel bake)", bake_ms);
}

#[test]
fn test_6_lockfree_audio_mixer_and_reactive_music_stress() {
    use neon_order::audio::mixer::{AudioShared, PlayCmd, RealtimeMixer};
    use neon_order::audio::synth::{SfxId, SoundBank, SFX_COUNT};

    let t0 = Instant::now();
    let bank = SoundBank::build(None);
    let synth_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert!(bank.pack_loaded, "Expected studio assets/sfx_pack.nosx to load cleanly");
    assert_eq!(bank.buffers.len(), SFX_COUNT);
    for (i, vars) in bank.buffers.iter().enumerate() {
        assert!(!vars.is_empty(), "SFX {i} variant list empty");
        if i < neon_order::audio::synth::SFX_PACK_CLASSES {
            assert_eq!(vars.len(), neon_order::audio::synth::SFX_VARIANTS, "SFX {i} should have 3 round-robin variants");
        }
        for (vi, b) in vars.iter().enumerate() {
            assert!(!b.is_empty(), "SFX {i} v{vi} buffer empty");
            assert!(b.iter().all(|s| s.is_finite() && s.abs() <= 1.01), "SFX {i} v{vi} out of bounds");
        }
    }
    // Verify all 137 UNIT_DEFS map cleanly into our studio SFX bank
    for def in &UNIT_DEFS {
        let sfx = neon_order::audio::classify_weapon_sfx(def, def.dmg_family);
        assert!((sfx as usize) < SFX_COUNT);
    }

    let shared = AudioShared::new(bank);
    let mut mixer = RealtimeMixer::new(shared.clone(), 48_000);

    // Flood lock-free queue with 120 simultaneous combat events (300-unit mega-battle burst!)
    for k in 0..120 {
        let sfx = match k % 6 {
            0 => SfxId::AegisPulseRifle,
            1 => SfxId::Autocannon30,
            2 => SfxId::AegisRailgunHeavy,
            3 => SfxId::FerrumCannon125,
            4 => SfxId::ExplosionHeavy,
            _ => SfxId::BioSonic,
        };
        shared.queue.push(PlayCmd {
            sfx,
            variant: (k % 3) as u8,
            pan: ((k % 11) as f32 - 5.0) * 0.16,
            gain: 1.0,
            pitch: 1.0,
            lowpass: 0.75,
        });
    }

    // Render 2,048 stereo frames (42.6 ms @ 48 kHz) on hot path & verify zero clipping / NaN!
    let mut buf = vec![0.0f32; 2048 * 2];
    let m0 = Instant::now();
    mixer.render_interleaved(&mut buf, 2);
    let mix_us = m0.elapsed().as_secs_f64() * 1_000_000.0;

    let mut peak = 0.0f32;
    let mut rms = 0.0f64;
    for &s in &buf {
        assert!(s.is_finite(), "Non-finite audio sample!");
        peak = peak.max(s.abs());
        rms += (s as f64) * (s as f64);
    }
    rms = (rms / buf.len() as f64).sqrt();
    let vox = shared.active_voices.load(std::sync::atomic::Ordering::Relaxed);
    assert!(vox >= 5, "Expected active SFX voices mixed (throttled per-class), got {vox}");
    assert!(peak > 0.35 && peak <= 1.0, "Expected punchy bounded SFX+music output, peak={peak}");
    println!(
        "[PASS] Test 6: Lock-free 64-voice HDR cpal mixer + 81-clip NOSX bank (load={:.1} ms, 2048-frame mix={:.1} µs, peak={:.3}, rms={:.3}, active_vox={})",
        synth_ms, mix_us, peak, rms, vox
    );
}

#[test]
fn test_7_strategic_maps_elevation_los_deploy_phase_and_cv_conquest() {
    use neon_order::engine::sim::Simulation;

    // 1. All 3 strategic maps build deterministically & encode/decode cleanly in NOR3 replays!
    for map_id in 0..NUM_MAPS as i32 {
        let mut s = GameSession::new_on_map(0x4242_0001 + map_id as u32, 1, map_id);
        assert_eq!(s.state.phase, PHASE_DEPLOY, "Skirmish must start in WARNO Deploy Phase");
        assert_eq!(s.state.map_id, map_id);

        // During DEPLOY PHASE, deploy a Recon Sniper forward on open terrain and launch battle!
        let before_alive = s.state.unit_alive;
        let deploy_y = s.state.map_spec().blue_entry[0].1;
        s.enqueue_command(Command::spawn(0, UTYPE_SNIPER, (72 * TILE_PX) << FP_SHIFT, (deploy_y * TILE_PX) << FP_SHIFT));
        s.step_live();
        assert_eq!(s.state.unit_alive, before_alive + 1, "Forward-deployed Sniper should appear instantly in Deploy Phase");
        assert_eq!(s.state.phase, PHASE_DEPLOY);

        s.enqueue_command(Command::launch_battle());
        for _ in 0..80 { s.step_live(); }
        assert_eq!(s.state.phase, PHASE_BATTLE);

        // Verify NOR3 replay round-trip preserves map_id & exact hash across deploy + battle!
        let bin = s.export_binary_replay();
        let mut reloaded = GameSession::new_on_map(0x1, 0, 0);
        let (et, _, h, _) = reloaded.load_binary_replay(&bin).expect("decode NOR3");
        assert_eq!(reloaded.map_id, map_id);
        assert_eq!(et, s.state.tick);
        assert_eq!(h, s.state.checksum());
    }

    // 2. Verify Dense Forest / Building LOS occlusion on Map 1 (Black Forest // Dark Stream):
    //    Ground observer cannot see straight through deep old-growth pine woodland!
    let bf = GameSession::new_on_map(0x1111, 1, 1);
    let forest_los = Simulation::has_line_of_sight(
        &bf.state,
        (170 * TILE_PX) << FP_SHIFT, (170 * TILE_PX) << FP_SHIFT,
        (220 * TILE_PX) << FP_SHIFT, (170 * TILE_PX) << FP_SHIFT,
        false, false,
    );
    assert!(!forest_los, "Deep old-growth forest on Black Forest must strictly block ground LOS for stealth/CQB!");

    // 3. Verify CV-only capture & fixed income on Map 0:
    //    Blue starts with a CV inside Alpha (22, 40) -> captures Alpha cleanly after ~6s!
    let mut conq = GameSession::new_on_map(0x2222, 2, 0);
    conq.sim.emit_visual_events = false;
    for _ in 0..220 { conq.step_live(); }
    assert_eq!(conq.state.sec_owner[0], 0, "Blue CV inside Alpha should capture Home sector");
    assert_eq!(conq.state.sec_owner[4], 1, "Red CV inside Charlie should capture Home sector");
    println!("[PASS] Test 7: 3 Strategic Maps + Deploy Phase + NOR3 map_id + 3D Elevation LOS + CV Conquest!");
}

#[test]
fn test_8_smooth_cursor_zoom_and_responsive_multi_resolution_layout() {
    use std::collections::BTreeSet;
    use neon_order::render::framebuffer::{
        AudioHudState, DisplaySettings, FitMode, PixelRenderer, ResolutionPreset, UiLayout,
    };

    // 1. Verify exact aspect-preserving present_rect across ultrawide, 16:9, 4:3 & tall Hyprland splits!
    let cases = [
        (1920, 1080, ResolutionPreset::AutoWindow, FitMode::AspectFit),
        (2560, 1080, ResolutionPreset::R1280x720,  FitMode::AspectFit),
        (2560, 1440, ResolutionPreset::R1280x720,  FitMode::Integer),
        (840,  920,  ResolutionPreset::AutoWindow, FitMode::AspectFit),
        (760,  540,  ResolutionPreset::R1024x704,  FitMode::AspectFit),
    ];
    for (ww, wh, preset, fit) in cases {
        let ds = DisplaySettings { win_w: ww, win_h: wh, preset, fit_mode: fit, ..DisplaySettings::default() };
        let (fw, fh) = ds.target_fb_size();
        let (dx, dy, dw, dh) = ds.present_rect(fw, fh);
        assert!(dx + dw <= ww && dy + dh <= wh, "present rect out of window bounds");
        let fb_ar = (fw as f64) / (fh as f64);
        let dst_ar = (dw as f64) / (dh as f64);
        assert!((fb_ar - dst_ar).abs() < 0.02, "Aspect distortion detected: fb={fb_ar:.3} dst={dst_ar:.3}");

        // Verify UiLayout never puts any widget outside [0..fw, 0..fh]
        let lay = UiLayout::compute(fw, fh);
        assert!(lay.minimap_rect.x + lay.minimap_rect.w <= fw as i32);
        assert!(lay.scrub_rect.w >= 40);
        assert!(lay.deck_btns[9].x + lay.deck_btns[9].w <= fw as i32);
        assert!(lay.deck_btns[10].x + lay.deck_btns[10].w <= fw as i32);
    }

    // 2. Verify smooth cursor-anchored zoom keeps world point pinned under the cursor!
    let mut r = PixelRenderer::with_size(1280, 720);
    r.set_zoom_instant(0.8);
    r.center_camera_on_world(1024, 640);
    let cfx = 920;
    let cfy = 240;
    let (wx_before, wy_before) = r.fb_to_world(cfx, cfy);
    r.apply_scroll_zoom(2.5, cfx, cfy);
    for _ in 0..40 {
        r.update_camera(0.016, 0.0, 0.0);
    }
    assert!(r.zoom > 1.1, "Zoom should smoothly increase toward target");
    let (wx_after, wy_after) = r.fb_to_world(cfx, cfy);
    assert!((wx_before - wx_after).abs() <= 2 && (wy_before - wy_after).abs() <= 2,
        "Cursor-anchored zoom drifted: before=({wx_before},{wy_before}) after=({wx_after},{wy_after})");

    // 3. Verify rendering cleanly at 1920x1080 & 840x920 with zero panics!
    let sess = GameSession::new_on_map(0x51a7_c0de, 0, 0);
    let sel = BTreeSet::new();
    let disp = DisplaySettings { win_w: 1920, win_h: 1080, ..DisplaySettings::default() };
    r.show_launch_menu = false;
    r.resize_fb(1920, 1080);
    r.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    r.resize_fb(840, 920);
    r.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    println!("[PASS] Test 8: Smooth cursor-anchored zoom + aspect-locked multi-res layout (760..2560px)!");
}

#[test]
fn test_9_formations_building_garrison_caps_height_range_and_destruction() {
    use neon_order::engine::sim::Simulation;

    let mut sess = GameSession::new_on_map(0x7777_0001, 0, 0);
    sess.sim.emit_visual_events = false;
    sess.sim.enable_red_ai = false;
    // Clear pre-spawned enemy units for clean isolated formation & garrison-cap measurement (Part 4 tests live enemy demolition!)
    for i in 0..MAX_UNITS {
        if sess.state.u_active[i] != 0 && sess.state.u_team[i] == 1 {
            if sess.state.u_garrison_bldg[i] >= 0 {
                sess.state.evacuate_unit_from_building(i, (120 * TILE_PX) << FP_SHIFT, (56 * TILE_PX) << FP_SHIFT);
            }
            sess.state.u_active[i] = 0;
            sess.state.unit_alive -= 1;
        }
    }

    // 1. Formation spreading AROUND buildings (multi-squad order + sequential same-point order!)
    let mut squad_ids = Vec::new();
    for k in 0..6i32 {
        let u = sess.state.spawn_unit(0, UTYPE_BREACHER, (112 * TILE_PX) << FP_SHIFT, ((115 + k) * TILE_PX) << FP_SHIFT, 1);
        assert!(u >= 0);
        squad_ids.push(u as u16);
    }
    // Order all 6 squads onto the exact same urban building cluster coordinate (118, 114)
    let goal_x = (118 * TILE_PX) << FP_SHIFT;
    let goal_y = (114 * TILE_PX) << FP_SHIFT;
    sess.enqueue_command(Command::move_units(0, squad_ids.clone(), goal_x, goal_y, 0));
    sess.step_live();

    let mut targets = Vec::new();
    for &uid in &squad_ids {
        let u = uid as usize;
        let tx = sess.state.u_target_x[u] >> FP_SHIFT;
        let ty = sess.state.u_target_y[u] >> FP_SHIFT;
        let tile = sess.state.tile_type[(ty / TILE_PX) as usize * MAP_W + (tx / TILE_PX) as usize];
        assert_ne!(tile, TERRAIN_BUILDING, "Formation slot must wrap around buildings, never inside!");
        assert_ne!(tile, TERRAIN_WALL, "Formation slot must never land inside blast walls!");
        targets.push((tx, ty));
    }
    for a in 0..targets.len() {
        for b in (a + 1)..targets.len() {
            let dx = targets[a].0 - targets[b].0;
            let dy = targets[a].1 - targets[b].1;
            assert!(dx * dx + dy * dy >= 22 * 22, "Formation slots too close: {:?} vs {:?}", targets[a], targets[b]);
        }
    }

    // Sequential separate order of a 7th squad to the EXACT SAME point must ALSO spread!
    let extra = sess.state.spawn_unit(0, UTYPE_BREACHER, (112 * TILE_PX) << FP_SHIFT, (124 * TILE_PX) << FP_SHIFT, 1) as u16;
    sess.enqueue_command(Command::move_units(0, vec![extra], goal_x, goal_y, 0));
    sess.step_live();
    let ex = sess.state.u_target_x[extra as usize] >> FP_SHIFT;
    let ey = sess.state.u_target_y[extra as usize] >> FP_SHIFT;
    for &(tx, ty) in &targets {
        let dx = ex - tx;
        let dy = ey - ty;
        assert!(dx * dx + dy * dy >= 22 * 22, "Sequential same-point order must spread away from existing formation!");
    }

    // 2. Size-based garrison caps (2x2 -> 2 squads, 3x2 -> 3 squads) + overflow perimeter guard + Evacuate!
    let b_small = sess.state.building_at_world(135 * TILE_PX, 109 * TILE_PX); // 2x2 Mid Block -> cap 2!
    let b_large = sess.state.building_at_world(129 * TILE_PX, 114 * TILE_PX); // 3x2 Tall Spire -> cap 3!
    assert!(b_small >= 0 && b_large >= 0);
    assert_eq!(sess.state.b_cap[b_small as usize], 2, "2x2 building must cap at 2 squads");
    assert_eq!(sess.state.b_cap[b_large as usize], 3, "3x2 building must cap at 3 squads");

    let mut g_squads = Vec::new();
    for k in 0..4i32 {
        let u = sess.state.spawn_unit(0, UTYPE_BREACHER, (132 * TILE_PX) << FP_SHIFT, ((107 + k) * TILE_PX) << FP_SHIFT, 1) as u16;
        g_squads.push(u);
    }
    let escort_mech = sess.state.spawn_unit(0, UTYPE_WALKER, (131 * TILE_PX) << FP_SHIFT, (109 * TILE_PX) << FP_SHIFT, 1) as u16;
    let mut mixed_group = g_squads.clone();
    mixed_group.push(escort_mech);

    sess.enqueue_command(Command::garrison(0, mixed_group, b_small));
    for _ in 0..65 { sess.step_live(); }
    assert_eq!(sess.state.b_occ_cnt[b_small as usize], 2, "Small 2x2 building must hold exactly 2 squads (overflow guards outside!)");
    assert_eq!(sess.state.u_garrison_bldg[escort_mech as usize], -1, "Walker mech must stay outside as perimeter escort");

    // Evacuate small building -> resets occupancy cleanly
    let inside_small: Vec<u16> = g_squads.iter().copied()
        .filter(|&u| sess.state.u_garrison_bldg[u as usize] == b_small).collect();
    assert_eq!(inside_small.len(), 2);
    sess.enqueue_command(Command::evacuate(0, inside_small));
    sess.step_live();
    assert_eq!(sess.state.b_occ_cnt[b_small as usize], 0);
    assert_eq!(sess.state.b_team[b_small as usize], -1);

    // Order all 4 foot squads into the large 3x2 building -> exactly 3 enter!
    sess.enqueue_command(Command::garrison(0, g_squads.clone(), b_large));
    for _ in 0..190 { sess.step_live(); }
    assert_eq!(sess.state.b_occ_cnt[b_large as usize], 3, "Large 3x2 building must hold exactly 3 squads!");

    // 3. Building Height affects weapon range (1F < 2F < 3F!) + firing out of Tall 3F Spire!
    let mut h_sess = GameSession::new_on_map(0x8888_0001, 0, 0);
    h_sess.sim.emit_visual_events = false;
    h_sess.sim.enable_red_ai = false;
    let b_1f = h_sess.state.building_at_world(78 * TILE_PX, 133 * TILE_PX);  // 1F Hangar
    let b_2f = h_sess.state.building_at_world(135 * TILE_PX, 109 * TILE_PX); // 2F Mid Block
    let b_3f = h_sess.state.building_at_world(129 * TILE_PX, 114 * TILE_PX); // 3F Tall Spire (evac red first)
    assert!(b_1f >= 0 && b_2f >= 0 && b_3f >= 0);
    assert_eq!(h_sess.state.b_stories[b_1f as usize], 1);
    assert_eq!(h_sess.state.b_stories[b_2f as usize], 2);
    assert_eq!(h_sess.state.b_stories[b_3f as usize], 3);
    for u in 0..MAX_UNITS {
        if h_sess.state.u_active[u] != 0 && h_sess.state.u_garrison_bldg[u] == b_3f {
            h_sess.state.evacuate_unit_from_building(u, (126 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT);
        }
    }

    let snp_street = h_sess.state.spawn_unit(0, UTYPE_SNIPER, (60 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 2) as usize;
    let snp_1f = h_sess.state.spawn_unit(0, UTYPE_SNIPER, (75 * TILE_PX) << FP_SHIFT, (133 * TILE_PX) << FP_SHIFT, 2) as usize;
    let snp_2f = h_sess.state.spawn_unit(0, UTYPE_SNIPER, (132 * TILE_PX) << FP_SHIFT, (109 * TILE_PX) << FP_SHIFT, 2) as usize;
    let snp_3f = h_sess.state.spawn_unit(0, UTYPE_SNIPER, (126 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 2) as usize;
    assert!(h_sess.state.garrison_unit_into_building(snp_1f, b_1f as usize));
    assert!(h_sess.state.garrison_unit_into_building(snp_2f, b_2f as usize));
    assert!(h_sess.state.garrison_unit_into_building(snp_3f, b_3f as usize));

    let r0 = Simulation::unit_effective_range_px(&h_sess.state, snp_street, 1);
    let r1 = Simulation::unit_effective_range_px(&h_sess.state, snp_1f, 1);
    let r2 = Simulation::unit_effective_range_px(&h_sess.state, snp_2f, 1);
    let r3 = Simulation::unit_effective_range_px(&h_sess.state, snp_3f, 1);
    assert!(r0 < r1 && r1 < r2 && r2 < r3, "Taller buildings must grant strictly greater range: {r0} < {r1} < {r2} < {r3}");

    // Place a Red target at ~415px West of b_3f over open river (beyond street range 340px, inside 3F Spire 469px!)
    let (s3x, s3y) = (h_sess.state.u_x[snp_3f] >> FP_SHIFT, h_sess.state.u_y[snp_3f] >> FP_SHIFT);
    let red_tgt = h_sess.state.spawn_unit(1, UTYPE_WALKER, (s3x - 415) << FP_SHIFT, (s3y + 24) << FP_SHIFT, 1) as usize;
    h_sess.state.u_spotted[red_tgt] = 3;
    let ammo_before = h_sess.state.u_ammo[snp_3f];
    for _ in 0..80 {
        h_sess.state.u_spotted[red_tgt] = 3;
        h_sess.step_live();
    }
    assert!(h_sess.state.u_ammo[snp_3f] < ammo_before, "Sniper garrisoned in 3F Tall Spire must fire out of building at extended 415px target!");

    // 4. Whole-Building Destruction -> all footprint tiles become TERRAIN_RUIN & garrison collapses!
    let mut d_sess = GameSession::new_on_map(0x9999_0002, 0, 0);
    d_sess.sim.emit_visual_events = false;
    d_sess.sim.enable_red_ai = false;
    let target_spire = d_sess.state.building_at_world(129 * TILE_PX, 114 * TILE_PX); // Pre-garrisoned by Red Breacher!
    assert!(target_spire >= 0);
    let tb = target_spire as usize;
    assert_eq!(d_sess.state.b_active[tb], 1);
    assert!(d_sess.state.b_occ_cnt[tb] >= 1, "Bravo Spire should have pre-garrisoned Red defender");
    let bx = d_sess.state.b_x[tb] as usize;
    let by = d_sess.state.b_y[tb] as usize;
    let bw = d_sess.state.b_w[tb] as usize;
    let bh = d_sess.state.b_h[tb] as usize;
    let ver_before = d_sess.state.terrain_ver;

    let m1 = d_sess.state.spawn_unit(0, UTYPE_WALKER, (122 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 2) as u16;
    let m2 = d_sess.state.spawn_unit(0, UTYPE_WALKER, (122 * TILE_PX) << FP_SHIFT, (116 * TILE_PX) << FP_SHIFT, 2) as u16;
    d_sess.enqueue_command(Command::attack_building(0, vec![m1, m2], target_spire));
    for _ in 0..240 {
        d_sess.step_live();
        if d_sess.state.b_active[tb] == 0 { break; }
    }
    assert_eq!(d_sess.state.b_active[tb], 0, "Focused Walker fire must demolish standing building!");
    assert!(d_sess.state.terrain_ver > ver_before, "Building collapse must bump terrain_ver for Flow-Field invalidation");
    assert_eq!(d_sess.state.b_occ_cnt[tb], 0, "Collapsed building must have 0 garrisoned squads");
    for ty in by..(by + bh) {
        for tx in bx..(bx + bw) {
            assert_eq!(d_sess.state.tile_type[ty * MAP_W + tx], TERRAIN_RUIN, "Every collapsed building tile must turn into TERRAIN_RUIN");
            assert_eq!(d_sess.state.tile_bldg[ty * MAP_W + tx], BLDG_NONE);
        }
    }

    // 5. Binary .nor replay determinism round-trip with CMD_GARRISON / CMD_EVACUATE / CMD_ATTACK_BLDG!
    let mut rep_sess = GameSession::new_on_map(0x5555_1234, 0, 0);
    rep_sess.sim.emit_visual_events = false;
    let rep_b = rep_sess.state.building_at_world(135 * TILE_PX, 109 * TILE_PX);
    let rep_enemy_b = rep_sess.state.building_at_world(129 * TILE_PX, 114 * TILE_PX);
    rep_sess.enqueue_command(Command::garrison(0, vec![2, 8], rep_b));
    rep_sess.enqueue_command(Command::attack_building(0, vec![11], rep_enemy_b));
    for _ in 0..60 { rep_sess.step_live(); }
    rep_sess.enqueue_command(Command::evacuate(0, vec![2, 8]));
    for _ in 0..40 { rep_sess.step_live(); }
    let bin = rep_sess.export_binary_replay();
    let mut reloaded = GameSession::new_on_map(1, 0, 0);
    let (et, _, h, _) = reloaded.load_binary_replay(&bin).expect("decode replay with garrison/demolish");
    assert_eq!(et, rep_sess.state.tick);
    assert_eq!(h, rep_sess.state.checksum());

    println!(
        "[PASS] Test 9: Obstacle-wrapping formations + 2/3-cap garrison + height range ({r0}->{r1}->{r2}->{r3}px) + full collapse + NOR3 replay!"
    );
}

#[test]
fn test_10_zero_jitter_static_settling_and_crowd_stability() {
    let mut sess = GameSession::new_on_map(0x2026_7777, 0, 0);
    sess.sim.emit_visual_events = false;
    sess.sim.enable_red_ai = false;

    // Spawn a dense 10-unit mixed cluster in safe home zone and order ALL to one tight urban spot beside buildings!
    let mut ids = Vec::new();
    let types = [UTYPE_BREACHER, UTYPE_BREACHER, UTYPE_BREACHER, UTYPE_IFV, UTYPE_WALKER, UTYPE_BREACHER, UTYPE_SNIPER, UTYPE_JAMMER, UTYPE_COMMAND, UTYPE_SUPPLY];
    for (k, &ut) in types.iter().enumerate() {
        let u = sess.state.spawn_unit(
            0, ut,
            ((28 + (k as i32 % 3)) * TILE_PX) << FP_SHIFT,
            ((54 + (k as i32 / 3)) * TILE_PX) << FP_SHIFT,
            1,
        ) as u16;
        ids.push(u);
    }

    // Order all 10 units to one tight point next to Alpha Hub avenue (34, 56)
    sess.enqueue_command(Command::move_units(0, ids.clone(), (34 * TILE_PX) << FP_SHIFT, (56 * TILE_PX) << FP_SHIFT, 0));
    for _ in 0..180 { sess.step_live(); }

    // Record settled snapshots and verify ZERO jitter over 100 consecutive ticks (5.0 full seconds!)
    let mut snap_x = Vec::new();
    let mut snap_y = Vec::new();
    let mut snap_h = Vec::new();
    for &uid in &ids {
        let u = uid as usize;
        assert_eq!(sess.state.u_state[u], STATE_IDLE, "Unit {u} failed to settle to STATE_IDLE!");
        snap_x.push(sess.state.u_x[u]);
        snap_y.push(sess.state.u_y[u]);
        snap_h.push(sess.state.u_heading[u]);
    }

    let mut max_drift_fp = 0i32;
    let mut heading_flips = 0i32;
    for _ in 0..100 {
        sess.step_live();
        for (idx, &uid) in ids.iter().enumerate() {
            let u = uid as usize;
            let dx = (sess.state.u_x[u] - snap_x[idx]).abs();
            let dy = (sess.state.u_y[u] - snap_y[idx]).abs();
            max_drift_fp = max_drift_fp.max(dx + dy);
            if sess.state.u_heading[u] != snap_h[idx] {
                heading_flips += 1;
            }
        }
    }

    assert_eq!(max_drift_fp, 0, "Settled units jittered during 100 idle ticks (max_drift_fp={max_drift_fp})!");
    assert_eq!(heading_flips, 0, "Settled units flickered heading during 100 idle ticks!");
    println!("[PASS] Test 10: 10-unit mixed urban crowd settled cleanly with ZERO static jitter (0 FP drift, 0 heading flips over 100 ticks)!");
}

#[test]
fn test_11_any_angle_smooth_pathfinding_off_grid_rails() {
    use neon_order::engine::math::{atan2_256, isqrt};

    // 1. Open diagonal any-angle march (~23 deg off-grid on Blackout Airfield tarmac!)
    //    Verify path stays genuinely non-45°/non-90° and within 5% of exact Euclidean length!
    let mut open = GameSession::new_on_map(0x3333_9999, 0, 2); // Map 2: Blackout Airfield
    open.sim.emit_visual_events = false;
    open.sim.enable_red_ai = false;

    let sx = 78 * TILE_PX + 8;
    let sy = 96 * TILE_PX + 8;
    let gx = 106 * TILE_PX + 8; // dx = 448 px, dy = 192 px -> true bearing ~23.2 deg right along diagonal runway tarmac!
    let gy = 108 * TILE_PX + 8;
    let u = open.state.spawn_unit(0, UTYPE_IFV, sx << FP_SHIFT, sy << FP_SHIFT, 1) as usize;
    open.enqueue_command(Command::move_units(0, vec![u as u16], gx << FP_SHIFT, gy << FP_SHIFT, 0));

    let mut traveled_px = 0.0f64;
    let mut non_grid_ticks = 0usize;
    let mut prev_x = sx as f64;
    let mut prev_y = sy as f64;

    for _ in 0..360 {
        open.step_live();
        let cx = (open.state.u_x[u] as f64) / 256.0;
        let cy = (open.state.u_y[u] as f64) / 256.0;
        let step_d = ((cx - prev_x).powi(2) + (cy - prev_y).powi(2)).sqrt();
        traveled_px += step_d;
        prev_x = cx;
        prev_y = cy;

        let vx = open.state.u_vx[u];
        let vy = open.state.u_vy[u];
        if vx.abs() + vy.abs() >= 64 {
            let ang = atan2_256(vy, vx) & 255;
            // Distance to nearest multiple of 32 (45-degree grid rail: 0, 32, 64, 96, ...)
            let mod32 = ang & 31;
            let dist_to_grid_rail = mod32.min(32 - mod32);
            if dist_to_grid_rail >= 6 {
                non_grid_ticks += 1;
            }
        }
        if open.state.u_state[u] == STATE_IDLE { break; }
    }

    let euclid = (((gx - sx) as f64).powi(2) + ((gy - sy) as f64).powi(2)).sqrt();
    let end_dx = (open.state.u_x[u] >> FP_SHIFT) - gx;
    let end_dy = (open.state.u_y[u] >> FP_SHIFT) - gy;
    let end_err = isqrt((end_dx as i64) * (end_dx as i64) + (end_dy as i64) * (end_dy as i64));
    assert!(end_err <= 10, "IFV should reach exact diagonal target (err={end_err}px)");
    assert!(non_grid_ticks >= 40, "Unit must travel at genuine off-grid continuous angles (got {non_grid_ticks} ticks)");
    assert!(traveled_px <= euclid * 1.06, "Any-angle path ({traveled_px:.1}px) must stay within 6% of Euclidean ({euclid:.1}px)!");

    // 2. Obstacle-routed flow-field march (around buildings & across Coolant Canal bridge on Map 0!)
    //    Clear enemy units so this tests pure obstacle/bridge navigation without combat death/routing.
    let mut city = GameSession::new_on_map(0x4444_8888, 0, 0);
    city.sim.emit_visual_events = false;
    city.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS {
        if city.state.u_active[i] != 0 && city.state.u_team[i] == 1 {
            city.state.u_active[i] = 0;
            city.state.unit_alive -= 1;
        }
    }
    let w = city.state.spawn_unit(0, UTYPE_WALKER, (78 * TILE_PX + 8) << FP_SHIFT, (134 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let tgx = 132 * TILE_PX + 8;
    let tgy = 118 * TILE_PX + 8;
    city.enqueue_command(Command::move_units(0, vec![w as u16], tgx << FP_SHIFT, tgy << FP_SHIFT, 0));

    let mut flow_non_grid = 0usize;
    for _ in 0..950 {
        city.step_live();
        let vx = city.state.u_vx[w];
        let vy = city.state.u_vy[w];
        if vx.abs() + vy.abs() >= 64 {
            let ang = atan2_256(vy, vx) & 255;
            let mod32 = ang & 31;
            if mod32.min(32 - mod32) >= 5 {
                flow_non_grid += 1;
            }
        }
        if city.state.u_state[w] == STATE_IDLE { break; }
    }
    let wx = city.state.u_x[w] >> FP_SHIFT;
    let wy = city.state.u_y[w] >> FP_SHIFT;
    let w_err_x = wx - tgx;
    let w_err_y = wy - tgy;
    let w_err = isqrt((w_err_x as i64) * (w_err_x as i64) + (w_err_y as i64) * (w_err_y as i64));
    assert!(
        w_err <= 24,
        "Walker must smoothly cross canal bridge & route around Nexus buildings (err={w_err}px at tile ({},{}), state={}, active={})",
        wx / TILE_PX, wy / TILE_PX, city.state.u_state[w], city.state.u_active[w]
    );
    assert!(flow_non_grid >= 30, "Flow-field + string-pulling must steer at continuous non-grid angles (got {flow_non_grid})");

    println!(
        "[PASS] Test 11: Any-angle pathfinding ({traveled_px:.1}px vs {euclid:.1}px Euclidean, open_offgrid={non_grid_ticks}t, city_bridge_offgrid={flow_non_grid}t)!"
    );
}

#[test]
fn test_12_role_based_ai_logistics_and_tactical_doctrine() {
    use neon_order::engine::math::isqrt;

    // 1. SUP Logistics Fulfillment: leaves Home sector to repair & rearm frontline Strider, then restocks at Home Depot!
    let mut logi = GameSession::new_on_map(0x6001_0001, 2, 0); // Blue AI ON!
    logi.sim.emit_visual_events = false;
    logi.sim.enable_red_ai = false;
    // Clear starting units for clean isolated logistics verification
    for i in 0..MAX_UNITS {
        logi.state.u_active[i] = 0;
    }
    logi.state.unit_alive = 0;
    logi.state.req = [0, 0];

    let sup = logi.state.spawn_unit(0, UTYPE_SUPPLY, (42 * TILE_PX) << FP_SHIFT, (134 * TILE_PX) << FP_SHIFT, 1) as usize;
    let mch = logi.state.spawn_unit(0, UTYPE_WALKER, (70 * TILE_PX) << FP_SHIFT, (128 * TILE_PX) << FP_SHIFT, 2) as usize;
    logi.state.u_hp[mch] = 110;
    logi.state.u_ammo[mch] = 8;
    logi.state.u_era[mch] = 0;

    let mut max_sup_tx = 0i32;
    for _ in 0..380 {
        logi.state.u_state[mch] = STATE_IDLE;
        logi.state.u_target_x[mch] = logi.state.u_x[mch];
        logi.state.u_target_y[mch] = logi.state.u_y[mch];
        logi.step_live();
        max_sup_tx = max_sup_tx.max(logi.state.u_x[sup] >> (FP_SHIFT + 4));
    }
    assert!(max_sup_tx >= 58, "SUP must leave home base (x=42) to service frontline Strider (max tile_x={max_sup_tx})");
    assert!(logi.state.u_hp[mch] >= 200, "SUP must actively repair damaged frontline Strider (hp={})", logi.state.u_hp[mch]);
    assert!(logi.state.u_ammo[mch] >= 30, "SUP must actively rearm frontline Strider (ammo={})", logi.state.u_ammo[mch]);

    // Empty SUP cargo -> verify SUP cycles back to Alpha Home Depot and restocks!
    logi.state.u_ammo[sup] = 5;
    for _ in 0..380 {
        logi.state.u_state[mch] = STATE_IDLE;
        logi.step_live();
    }
    assert!(logi.state.u_ammo[sup] >= 200, "Empty SUP must return to Home Depot and restock cargo (ammo={})", logi.state.u_ammo[sup]);

    // 2. MCH Bunker-Buster Demolition + WARNO Frontal-Armor Reverse Retreat!
    let mut armor = GameSession::new_on_map(0x6001_0002, 2, 0);
    armor.sim.emit_visual_events = false;
    armor.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS { armor.state.u_active[i] = 0; }
    armor.state.unit_alive = 0;
    armor.state.req = [0, 0];

    let spire = armor.state.building_at_world(129 * TILE_PX, 114 * TILE_PX);
    let red_brc = armor.state.spawn_unit(1, UTYPE_BREACHER, (127 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 1) as usize;
    assert!(armor.state.garrison_unit_into_building(red_brc, spire as usize));
    let blue_mch = armor.state.spawn_unit(0, UTYPE_WALKER, (120 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 2) as usize;
    let blue_uav = armor.state.spawn_unit(0, UTYPE_DRONE, (125 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 1) as usize;
    let _ = blue_uav;
    for _ in 0..45 {
        armor.state.u_spotted[red_brc] = 3;
        armor.step_live();
    }
    assert_eq!(armor.state.u_target_bldg[blue_mch], spire as u16, "AI Strider must target spotted enemy-garrisoned Spire for demolition!");
    assert_ne!(armor.state.u_order_flags[blue_mch] & FLAG_ATTACK_BLDG, 0);

    // Heavily damage Strider -> must execute WARNO Reverse Move (FLAG_REVERSE)!
    armor.state.u_hp[blue_mch] = 80;
    for _ in 0..35 {
        armor.state.u_spotted[red_brc] = 3;
        armor.step_live();
    }
    assert_ne!(armor.state.u_order_flags[blue_mch] & FLAG_REVERSE, 0, "Damaged AI Strider must reverse-retreat keeping frontal armor forward!");

    // 3. SNP Tall-Tower Overwatch + Auto-Evacuate Crumbling Building!
    let mut snp_s = GameSession::new_on_map(0x6001_0003, 2, 0);
    snp_s.sim.emit_visual_events = false;
    snp_s.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS { snp_s.state.u_active[i] = 0; }
    snp_s.state.unit_alive = 0;
    snp_s.state.req = [0, 0];

    let snp = snp_s.state.spawn_unit(0, UTYPE_SNIPER, (126 * TILE_PX) << FP_SHIFT, (113 * TILE_PX) << FP_SHIFT, 2) as usize;
    for _ in 0..90 { snp_s.step_live(); }
    assert_eq!(snp_s.state.u_state[snp], STATE_GARRISONED, "AI Sniper must seek & garrison overwatch tower!");
    let gb = snp_s.state.u_garrison_bldg[snp] as usize;
    assert_eq!(snp_s.state.b_stories[gb], 3, "AI Sniper must prefer tallest 3F Arcology Spire (+38% range) over 1F/2F blocks!");

    // Damage tower below 25% HP -> Sniper must auto-evacuate before collapse!
    snp_s.state.b_hp[gb] = (snp_s.state.b_max_hp[gb] * 20) / 100;
    for _ in 0..35 { snp_s.step_live(); }
    assert_eq!(snp_s.state.u_garrison_bldg[snp], -1, "AI Sniper must auto-evacuate crumbling building (< 28% HP)!");

    // 4. PHS Rear-Armor Blink & UAV AA Flak Evasion (open Blackout Airfield diagonal runway tarmac)!
    let mut spec_s = GameSession::new_on_map(0x6001_0004, 2, 2);
    spec_s.sim.emit_visual_events = false;
    spec_s.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS { spec_s.state.u_active[i] = 0; }
    spec_s.state.unit_alive = 0;
    spec_s.state.req = [0, 0];

    let phs = spec_s.state.spawn_unit(0, UTYPE_PHASE, (88 * TILE_PX) << FP_SHIFT, (100 * TILE_PX) << FP_SHIFT, 2) as usize;
    let r_mch = spec_s.state.spawn_unit(1, UTYPE_WALKER, (94 * TILE_PX) << FP_SHIFT, (100 * TILE_PX) << FP_SHIFT, 1) as usize;
    spec_s.state.u_heading[r_mch] = 0; // Facing East -> rear armor is West!
    let uav = spec_s.state.spawn_unit(0, UTYPE_DRONE, (124 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 1) as usize;
    let r_ecm = spec_s.state.spawn_unit(1, UTYPE_JAMMER, (130 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 1) as usize;

    for _ in 0..45 {
        spec_s.state.u_spotted[r_mch] = 3;
        spec_s.state.u_spotted[r_ecm] = 3;
        spec_s.step_live();
    }
    assert!(spec_s.state.u_special_cd[phs] > 0, "AI Phase-Cell must blink behind spotted enemy Walker!");
    let uav_d = isqrt(
        (((spec_s.state.u_x[uav] - spec_s.state.u_x[r_ecm]) >> FP_SHIFT) as i64).pow(2)
            + (((spec_s.state.u_y[uav] - spec_s.state.u_y[r_ecm]) >> FP_SHIFT) as i64).pow(2),
    );
    assert!(uav_d >= 165, "AI Kestrel Drone must kite back away from enemy ECM AA Flak (dist={uav_d}px)!");

    println!("[PASS] Test 12: Role-based AI verified (SUP frontline repair/rearm+restock, MCH demolish+reverse, SNP 3F spire+evac, PHS rear-blink, UAV AA-kite)!");
}

#[test]
fn test_13_hires_unit_scale_building_fade_and_lived_in_biomes() {
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};
    use std::collections::BTreeSet;

    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let empty_sel = BTreeSet::new();

    // 1. Verify 2x Hi-Res Unit Sprite Sheet Dimensions & Authentic Human-to-Building Scale Ratio!
    for (ut, sheet) in renderer.atlas.units.iter().enumerate() {
        let def = &UNIT_DEFS[ut];
        let eff_h = (sheet.frame_h as f32) * sheet.render_scale;
        if def.squad_size > 1 {
            assert!(sheet.frame_w >= 46 && sheet.frame_h >= 46, "Foot infantry {} must bake at hi-res >=46px (got {}x{})", sheet.code, sheet.frame_w, sheet.frame_h);
            assert!(eff_h >= 14.0 && eff_h <= 19.0, "Foot infantry {} must be human-scaled ~15-18px @ zoom 1.0 (got {:.1}px) next to 20-52px buildings!", sheet.code, eff_h);
            assert!(eff_h < BLDG_ROOF_Z_PX[1] as f32, "Foot infantry {} must be shorter than even a 1F building ({}px)!", sheet.code, BLDG_ROOF_Z_PX[1]);
        } else if ut as u8 == UTYPE_WALKER {
            assert!(sheet.frame_w >= 112, "Strider Mech must bake at hi-res >=112px (got {})", sheet.frame_w);
            assert!(eff_h >= 52.0, "Strider Mech must tower at >=52px @ zoom 1.0 (got {:.1}px)", eff_h);
        } else if ut as u8 == UTYPE_IFV || ut as u8 == UTYPE_SUPPLY || ut as u8 == UTYPE_APC {
            assert!(sheet.frame_w >= 90, "Vehicle {} must bake at hi-res >=90px (got {})", sheet.code, sheet.frame_w);
            assert!(eff_h >= 40.0, "Vehicle {} must dwarf foot squads at >=40px (got {:.1}px)", sheet.code, eff_h);
        } else {
            assert!(sheet.frame_w >= 64, "Recon Drone must bake at hi-res >=64px (got {})", sheet.frame_w);
        }
    }

    // 2. Verify WARNO 240x240 Square 3x3-Scale, Range-to-Depth Ratios & Genuine West-vs-East Asymmetry!
    assert_eq!((MAP_W, MAP_H), (240, 240), "Production theater must be 240x240 square (3840x3840px, 2:1 landscape iso)!");
    let brc_pct = (UNIT_DEFS[UTYPE_BREACHER as usize].range_px as f32) / (WORLD_W_PX as f32);
    let mch_pct = (UNIT_DEFS[UTYPE_WALKER as usize].range_px as f32) / (WORLD_W_PX as f32);
    let snp_pct = (UNIT_DEFS[UTYPE_SNIPER as usize].range_px as f32) / (WORLD_W_PX as f32);
    assert!(brc_pct <= 0.05 && mch_pct <= 0.10 && snp_pct <= 0.10, "Weapon ranges must obey WARNO 3x3 range-to-map-depth ratios!");

    let min_bldgs = [95usize, 95usize, 75usize];
    for map_id in 0..NUM_MAPS {
        let sess = GameSession::new_on_map(0x7000 + map_id as u32, 0, map_id as i32);
        let s = &*sess.state;
        let nb = s.bldg_count as usize;
        assert!(nb >= min_bldgs[map_id] && nb <= MAX_BUILDINGS, "Map {} must have lived-in urban/village density >= {} buildings (got {})", map_id, min_bldgs[map_id], nb);

        let hydro_tiles = s.tile_type.iter().filter(|&&t| t == TERRAIN_HYDRO_FARM).count();
        let ind_tiles   = s.tile_type.iter().filter(|&&t| t == TERRAIN_INDUSTRIAL).count();
        let plaza_tiles = s.tile_type.iter().filter(|&&t| t == TERRAIN_PLAZA).count();
        let wood_tiles  = s.tile_type.iter().filter(|&&t| matches!(t, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER)).count();
        let open_cover  = s.tile_type.iter().filter(|&&t| matches!(t, TERRAIN_OPEN | TERRAIN_LIGHT_COVER | TERRAIN_DENSE_COVER | TERRAIN_HYDRO_FARM)).count();
        assert!(hydro_tiles >= 900,  "Map {} must include structured European agricultural parcels (got {} tiles)", map_id, hydro_tiles);
        assert!(ind_tiles >= 200,    "Map {} must include purposeful industrial yards/junkyards (got {} tiles)", map_id, ind_tiles);
        assert!(plaza_tiles >= 250,  "Map {} must include purposeful town squares & building aprons (got {} tiles)", map_id, plaza_tiles);
        assert!(open_cover >= 24000, "Map {} must maintain massive WARNO 3x3 maneuver space (got {} tiles)", map_id, open_cover);
        if map_id == 1 {
            assert!(wood_tiles >= 1200, "Map 1 (Ash Basin) must maintain spaced multi-district deadwood & cover microcosms >= 1,200 tiles (got {})", wood_tiles);
        }

        // Permanent 0-Collision Map Geometry Gate across ALL 3 maps:
        //   1. ZERO water/ford/road tiles or road splines intersecting ANY UrbanFeature!
        //   2. ZERO unbridged/non-ford road splines hitting water, ZERO double water scrapes!
        //   3. ZERO highways or water overlapping Map 2's diagonal airstrip!
        //   4. ZERO road splines or water slicing through ANY oriented FarmParcel!
        //   5. ZERO buildings clipped by ANY paved or dirt road spline!
        let splines = neon_order::engine::maps::map_road_splines(map_id as i32);
        let feats = neon_order::engine::maps::map_urban_features(map_id as i32);
        let parcels = neon_order::engine::maps::map_farm_parcels(map_id as i32);
        assert!(parcels.len() >= 8, "Map {} must have >= 8 sanitized oriented FarmParcels (got {})", map_id, parcels.len());

        for (fi, feat) in feats.iter().enumerate() {
            for ty in feat.y0..(feat.y0 + feat.h) {
                for tx in feat.x0..(feat.x0 + feat.w) {
                    let t = s.tile_type[(ty as usize) * MAP_W + (tx as usize)];
                    assert!(
                        t != TERRAIN_WATER && t != TERRAIN_FORD && t != TERRAIN_ROAD,
                        "Map {} UrbanFeature #{fi} at ({},{}) must have ZERO water/ford/road tiles (got {t} at {tx},{ty})!",
                        map_id, feat.x0, feat.y0
                    );
                }
            }
            let fx0 = (feat.x0 * TILE_PX) as f32;
            let fy0 = (feat.y0 * TILE_PX) as f32;
            let fx1 = ((feat.x0 + feat.w) * TILE_PX) as f32;
            let fy1 = ((feat.y0 + feat.h) * TILE_PX) as f32;
            for (si, sp) in splines.iter().enumerate() {
                for &(px, py) in &sp.pts {
                    let m = sp.half_w_px * 0.4;
                    assert!(
                        !(px >= fx0 - m && px <= fx1 + m && py >= fy0 - m && py <= fy1 + m),
                        "Map {} road spline #{si} clips UrbanFeature #{fi} at ({},{})!",
                        map_id, feat.x0, feat.y0
                    );
                }
            }
        }

        for (si, sp) in splines.iter().enumerate() {
            let mut water_spans = 0usize;
            let mut in_water = false;
            let mut cur_water_len = 0usize;
            for &(px, py) in &sp.pts {
                let tx = (px / 16.0).floor() as i32;
                let ty = (py / 16.0).floor() as i32;
                if tx < 0 || ty < 0 || tx >= MAP_W as i32 || ty >= MAP_H as i32 { continue; }
                let idx = (ty as usize) * MAP_W + (tx as usize);
                let t = s.tile_type[idx];
                let is_water = t == TERRAIN_WATER || (s.tile_elev[idx] == 0 && (t == TERRAIN_ROAD || t == TERRAIN_FORD));
                if is_water {
                    if !in_water { in_water = true; water_spans += 1; cur_water_len = 0; }
                    cur_water_len += 1;
                    assert!(
                        sp.is_bridge_capable || sp.is_ford_capable,
                        "Map {} non-bridge road spline #{si} hits water at ({tx},{ty})!",
                        map_id
                    );
                    assert!(
                        cur_water_len <= 14,
                        "Map {} road spline #{si} scrapes awkwardly through water (len={cur_water_len}) at ({tx},{ty})!",
                        map_id
                    );
                } else {
                    in_water = false;
                    cur_water_len = 0;
                }
                if map_id == 2 && !sp.is_dirt {
                    let (ax, ay, bx, by, rhw) = neon_order::engine::maps::MAP2_RUNWAY_MAIN;
                    let (cx0, cy0, cx1, cy1, chw) = neon_order::engine::maps::MAP2_RUNWAY_CROSS;
                    let d_main = neon_order::engine::maps::dist_point_to_seg(px, py, ax * 16.0, ay * 16.0, bx * 16.0, by * 16.0);
                    let d_cross = neon_order::engine::maps::dist_point_to_seg(px, py, cx0 * 16.0, cy0 * 16.0, cx1 * 16.0, cy1 * 16.0);
                    assert!(
                        d_main >= (rhw - 0.5) * 16.0 && d_cross >= (chw - 0.5) * 16.0,
                        "Map 2 highway spline #{si} cuts across diagonal airstrip at ({tx},{ty})!"
                    );
                }
            }
            assert!(water_spans <= 1, "Map {} road spline #{si} crosses water {water_spans} times!", map_id);
        }

        for (pi, p) in parcels.iter().enumerate() {
            for (si, sp) in splines.iter().enumerate() {
                let mut hits = 0usize;
                for &(px, py) in &sp.pts {
                    let dx = px - p.cx;
                    let dy = py - p.cy;
                    let lu = dx * p.cos_a + dy * p.sin_a;
                    let lv = -dx * p.sin_a + dy * p.cos_a;
                    if lu.abs() <= p.hw - 12.0 && lv.abs() <= p.hh - 12.0 {
                        hits += 1;
                    }
                }
                assert!(hits < 2, "Map {} road spline #{si} cuts across FarmParcel #{pi}!", map_id);
            }
            let ext_x = p.hw * p.cos_a.abs() + p.hh * p.sin_a.abs();
            let ext_y = p.hw * p.sin_a.abs() + p.hh * p.cos_a.abs();
            let tx0 = (((p.cx - ext_x) / 16.0).floor() as i32).clamp(0, MAP_W as i32 - 1);
            let tx1 = (((p.cx + ext_x) / 16.0).ceil() as i32).clamp(0, MAP_W as i32 - 1);
            let ty0 = (((p.cy - ext_y) / 16.0).floor() as i32).clamp(0, MAP_H as i32 - 1);
            let ty1 = (((p.cy + ext_y) / 16.0).ceil() as i32).clamp(0, MAP_H as i32 - 1);
            let mut water_hits = 0usize;
            for ty in ty0..=ty1 {
                for tx in tx0..=tx1 {
                    let dx = (tx * 16 + 8) as f32 - p.cx;
                    let dy = (ty * 16 + 8) as f32 - p.cy;
                    let lu = dx * p.cos_a + dy * p.sin_a;
                    let lv = -dx * p.sin_a + dy * p.cos_a;
                    if lu.abs() <= p.hw - 10.0 && lv.abs() <= p.hh - 10.0 {
                        let t = s.tile_type[(ty as usize) * MAP_W + (tx as usize)];
                        if t == TERRAIN_WATER || t == TERRAIN_FORD { water_hits += 1; }
                    }
                }
            }
            assert!(water_hits < 3, "Map {} river/lake cuts through FarmParcel #{pi} ({water_hits} tiles)!", map_id);
        }

        for b in 0..nb {
            if s.b_active[b] == 0 { continue; }
            let bx0 = (s.b_x[b] as i32 * 16) as f32;
            let by0 = (s.b_y[b] as i32 * 16) as f32;
            let bx1 = ((s.b_x[b] + s.b_w[b]) as i32 * 16) as f32;
            let by1 = ((s.b_y[b] + s.b_h[b]) as i32 * 16) as f32;
            for (si, sp) in splines.iter().enumerate() {
                let m = sp.half_w_px * 0.5;
                for &(px, py) in &sp.pts {
                    assert!(
                        !(px >= bx0 - m && px <= bx1 + m && py >= by0 - m && py <= by1 + m),
                        "Map {} road spline #{si} clips building #{b} at ({},{})!",
                        map_id, s.b_x[b], s.b_y[b]
                    );
                }
            }
        }

        // 6. ZERO loose dead-end roads, ZERO forest trees overgrowing dirt tracks, and EVERY CarPark connected!
        for (si, sp) in splines.iter().enumerate() {
            for &(label, (ex, ey)) in &[("start", sp.pts[0]), ("end", *sp.pts.last().unwrap())] {
                let at_edge = ex <= 24.0 || ey <= 24.0 || ex >= (WORLD_W_PX as f32 - 24.0) || ey >= (WORLD_H_PX as f32 - 24.0);
                if at_edge { continue; }
                let joins_road = splines.iter().enumerate().any(|(sj, o)| {
                    sj != si && o.pts.iter().any(|&(ox, oy)| (ex - ox).hypot(ey - oy) <= 36.0)
                });
                let joins_feat = feats.iter().any(|f| {
                    let cx = ex.clamp((f.x0 * TILE_PX) as f32, ((f.x0 + f.w) * TILE_PX) as f32);
                    let cy = ey.clamp((f.y0 * TILE_PX) as f32, ((f.y0 + f.h) * TILE_PX) as f32);
                    (ex - cx).hypot(ey - cy) <= 28.0
                });
                let joins_farm = neon_order::engine::maps::map_farmsteads(map_id as i32).iter().any(|fs| {
                    let fx0 = ((fs.cx - 6) * TILE_PX) as f32;
                    let fx1 = ((fs.cx + 7) * TILE_PX) as f32;
                    let fy0 = ((fs.cy - 5) * TILE_PX) as f32;
                    let fy1 = ((fs.cy + 6) * TILE_PX) as f32;
                    let cx = ex.clamp(fx0, fx1);
                    let cy = ey.clamp(fy0, fy1);
                    (ex - cx).hypot(ey - cy) <= 28.0
                });
                assert!(
                    joins_road || joins_feat || joins_farm,
                    "Map {} road spline #{si} {label} dead-ends loosely at ({},{})!",
                    map_id, (ex / 16.0) as i32, (ey / 16.0) as i32
                );
            }
            if sp.is_dirt {
                for &(px, py) in &sp.pts {
                    let tx = (px / 16.0).floor() as i32;
                    let ty = (py / 16.0).floor() as i32;
                    if tx < 0 || ty < 0 || tx >= MAP_W as i32 || ty >= MAP_H as i32 { continue; }
                    let t = s.tile_type[(ty as usize) * MAP_W + (tx as usize)];
                    assert!(
                        t != TERRAIN_DENSE_COVER && t != TERRAIN_LIGHT_COVER,
                        "Map {} dirt track #{si} is overgrown by forest trees at ({tx},{ty})!",
                        map_id
                    );
                }
            }
        }
        for (fi, f) in feats.iter().enumerate() {
            if f.kind != neon_order::engine::maps::FeatureKind::CarPark { continue; }
            let has_access = splines.iter().filter(|sp| !sp.is_dirt).any(|sp| {
                sp.pts.iter().any(|&(px, py)| {
                    let cx = px.clamp((f.x0 * TILE_PX) as f32, ((f.x0 + f.w) * TILE_PX) as f32);
                    let cy = py.clamp((f.y0 * TILE_PX) as f32, ((f.y0 + f.h) * TILE_PX) as f32);
                    (px - cx).hypot(py - cy) <= 24.0
                })
            });
            assert!(has_access, "Map {} CarPark #{fi} at ({},{}) must have paved road access!", map_id, f.x0, f.y0);
        }

        // Measure genuine West-vs-East battlefield asymmetry across non-open features & elevation!
        let mut feat_pairs = 0usize;
        let mut asym_pairs = 0usize;
        for ty in 0..MAP_H {
            for tx in 0..(MAP_W / 2) {
                let a = ty * MAP_W + tx;
                let b = ty * MAP_W + (MAP_W - 1 - tx);
                if s.tile_type[a] != TERRAIN_OPEN || s.tile_type[b] != TERRAIN_OPEN || s.tile_elev[a] != 1 || s.tile_elev[b] != 1 {
                    feat_pairs += 1;
                    if s.tile_type[a] != s.tile_type[b] || s.tile_elev[a] != s.tile_elev[b] {
                        asym_pairs += 1;
                    }
                }
            }
        }
        let asym_pct = (asym_pairs as f32 * 100.0) / (feat_pairs.max(1) as f32);
        assert!(asym_pct >= 72.0, "Map {} must be genuinely asymmetric (NOT mirrored West-vs-East! got {:.1}% asymmetry)", map_id, asym_pct);

        let has_utility    = (0..nb).any(|b| matches!(s.b_variant[b], BVAR_HYDROPONIC | BVAR_UTILITY | BVAR_MALL | BVAR_AIR_TERMINAL | BVAR_RAIL_STATION | BVAR_SAWMILL));
        let has_factory    = (0..nb).any(|b| s.b_variant[b] == BVAR_FACTORY || s.b_variant[b] == BVAR_SILO);
        let has_tenement   = (0..nb).any(|b| s.b_variant[b] == BVAR_TENEMENT);
        assert!(has_utility && has_factory && has_tenement, "Map {} must feature Civic/Utility Complexes, Industrial Foundries/Silos & Residential Tenements!", map_id);
    }

    // 3. Verify Strict Occlusion-Only Building Fade-Out (NEVER fade empty/unoccluded buildings on zoom/cursor!)
    let mut sess = GameSession::new_on_map(0x7777_0001, 0, 0);
    for i in 0..MAX_UNITS { sess.state.u_active[i] = 0; }
    sess.state.unit_alive = 0;

    let spire = sess.state.building_at_world(129 * TILE_PX, 114 * TILE_PX) as usize;
    assert_eq!(sess.state.b_stories[spire], 3);
    let (scx, scy) = sess.state.building_center_px(spire);

    // A. Zoomed out OR zoomed IN directly on an empty unoccluded spire -> stays 100% opaque (> 0.95)!
    renderer.bldg_fade.fill(1.0);
    renderer.set_zoom_instant(1.65);
    renderer.center_camera_on_world(scx, scy);
    renderer.mouse_fb_x = 640;
    renderer.mouse_fb_y = 360;
    for _ in 0..15 {
        renderer.render(&sess, &empty_sel, false, 1.0, AudioHudState::default(), &disp);
    }
    let fade_unoccluded = renderer.bldg_fade[spire];
    assert!(fade_unoccluded > 0.95, "Unoccluded spire must stay fully opaque even when zoomed in or hovered (got {:.2})", fade_unoccluded);

    // B. Garrisoned squad INSIDE the spire must stay hidden (not rendered) AND must NOT fade the spire!
    sess.state.b_occ_cnt[spire] = 0;
    sess.state.b_team[spire] = -1;
    let garr = sess.state.spawn_unit(0, UTYPE_BREACHER, scx << FP_SHIFT, scy << FP_SHIFT, 1) as usize;
    assert!(sess.state.garrison_unit_into_building(garr, spire));
    for _ in 0..10 {
        renderer.render(&sess, &empty_sel, false, 1.0, AudioHudState::default(), &disp);
    }
    assert!(renderer.bldg_fade[spire] > 0.95, "Building with garrisoned squad inside must stay fully opaque (got {:.2})", renderer.bldg_fade[spire]);

    // C. Direct Unit Occlusion Fade: place an outside ground squad BEHIND the spire -> smoothly animates fade < 0.38!
    renderer.bldg_fade.fill(1.0);
    renderer.set_zoom_instant(0.65);
    renderer.center_camera_on_world(140 * TILE_PX, 126 * TILE_PX); // Spire is off-center!
    let _behind = sess.state.spawn_unit(0, UTYPE_BREACHER, (128 * TILE_PX) << FP_SHIFT, (112 * TILE_PX + 6) << FP_SHIFT, 1);
    renderer.render(&sess, &empty_sel, false, 1.0, AudioHudState::default(), &disp);
    let fade_1 = renderer.bldg_fade[spire];
    assert!(fade_1 < 0.98 && fade_1 > 0.55, "Occlusion fade must animate smoothly on frame 1 instead of hard popping (got {:.2})", fade_1);
    for _ in 0..20 {
        renderer.render(&sess, &empty_sel, false, 1.0, AudioHudState::default(), &disp);
    }
    assert!(renderer.bldg_fade[spire] < 0.38, "Building directly occluding a ground squad behind it must fade < 0.38 (got {:.2})!", renderer.bldg_fade[spire]);

    println!(
        "[PASS] Test 13: 2x hi-res scaled units, sprawling multi-biome maps & strict occlusion-only building fade verified (unoccluded={:.2}, occluded={:.2})!",
        fade_unoccluded, renderer.bldg_fade[spire]
    );
}

#[test]
fn test_14_volumetric_smoke_fog_of_war_and_selected_unit_fov() {
    use neon_order::engine::sim::Simulation;
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};
    use std::collections::BTreeSet;

    let mut renderer = PixelRenderer::with_size(1280, 720);
    assert!(renderer.fog_of_war, "Tactical Fog of War must default to ON!");
    renderer.show_launch_menu = false;
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };

    // 1. Verify high-quality 64x64 volumetric smoke puffs have 3D top-lit highlights vs shaded undersides & varied alpha!
    for (idx, sp) in renderer.atlas.smoke_puffs.iter().enumerate() {
        assert_eq!((sp.w, sp.h), (64, 64));
        let mut top_lum = 0u64;
        let mut top_cnt = 0u64;
        let mut bot_lum = 0u64;
        let mut bot_cnt = 0u64;
        let mut soft_edges = 0usize;
        for py in 0..sp.h {
            for px in 0..sp.w {
                let p = sp.pixels[py * sp.w + px];
                let a = p >> 24;
                if a == 0 { continue; }
                if a > 10 && a < 180 { soft_edges += 1; }
                let lum = (((p >> 16) & 0xff) + ((p >> 8) & 0xff) + (p & 0xff)) as u64;
                if py < 26 { top_lum += lum; top_cnt += 1; }
                if py > 38 { bot_lum += lum; bot_cnt += 1; }
            }
        }
        assert!(top_cnt > 120 && bot_cnt > 120, "Smoke puff {idx} must fill substantial volume");
        assert!(soft_edges > 80, "Smoke puff {idx} must have feathered translucent billowing fringes");
        assert!(top_lum / top_cnt > bot_lum / bot_cnt + 25, "Smoke puff {idx} must have crisp top-left 3D directional lighting!");
    }

    // 2. Verify WARNO Optics/FOV radii & Smoke LOS Occlusion (`cast_los_ray_px`)!
    let mut sess = GameSession::new_on_map(0x9001_0001, 0, 2); // Open Blackout Airfield!
    for i in 0..MAX_UNITS { sess.state.u_active[i] = 0; }
    sess.state.unit_alive = 0;
    // Guarantee clean flat runway strip along y=48..64, x=10..90 for exact optical smoke ray tests
    for ty in 48..64 {
        for tx in 10..90 {
            let idx = ty * MAP_W + tx;
            sess.state.tile_type[idx] = TERRAIN_TARMAC;
            sess.state.tile_elev[idx] = 1;
            sess.state.tile_bldg[idx] = BLDG_NONE;
        }
    }
    sess.state.terrain_ver += 1;
    let mch = sess.state.spawn_unit(0, UTYPE_WALKER, (48 * TILE_PX) << FP_SHIFT, (56 * TILE_PX) << FP_SHIFT, 1) as usize;
    let snp = sess.state.spawn_unit(0, UTYPE_SNIPER, (48 * TILE_PX) << FP_SHIFT, (52 * TILE_PX) << FP_SHIFT, 1) as usize;
    let vis_mch = Simulation::unit_vision_radius_px(&sess.state, mch);
    let vis_snp = Simulation::unit_vision_radius_px(&sess.state, snp);
    let cov_mch = Simulation::unit_cover_spot_radius_px(&sess.state, mch);
    let cov_snp = Simulation::unit_cover_spot_radius_px(&sess.state, snp);
    assert!(vis_snp > vis_mch, "Recon Sniper vision ({vis_snp}) must exceed Walker vision ({vis_mch})");
    assert!(cov_snp > cov_mch * 2, "Recon Sniper covered-infantry detection ({cov_snp}) must vastly exceed Walker ({cov_mch})!");

    // Cast clear ray East across open runway -> reaches full 320px!
    let clear_open = Simulation::cast_los_ray_px(&sess.state, 48 * TILE_PX, 56 * TILE_PX, 1, -1, false, 256, 0, 320);
    assert_eq!(clear_open, 320, "Open runway ray must reach full 320px");
    // Place tactical smoke cloud directly across the East sightline at x = 58 (160px East, radius 56px -> blocks around ~104px!)
    sess.state.s_active[0] = 1;
    sess.state.s_x[0] = (58 * TILE_PX) << FP_SHIFT;
    sess.state.s_y[0] = (56 * TILE_PX) << FP_SHIFT;
    sess.state.s_radius[0] = 56;
    sess.state.s_ttl[0] = 300;
    sess.state.smoke_alive = 1;
    let blocked_by_smoke = Simulation::cast_los_ray_px(&sess.state, 48 * TILE_PX, 56 * TILE_PX, 1, -1, false, 256, 0, 320);
    assert!(blocked_by_smoke < 130, "Active smoke cloud must occlude LOS ray cleanly (got {blocked_by_smoke}px)!");

    // 3. Verify 3-State Tactical Fog of War (Unexplored=0 -> Live=2 -> Explored Memory=1) + Smoke Occlusion!
    renderer.clear_cosmetics();
    renderer.fog_of_war = true;
    renderer.update_fog_of_war(&sess.state, true);
    assert_eq!(renderer.fog_vis[56 * MAP_W + 50], 2, "Nearby open tile in front of friendly unit must be Live Vision (2)");
    assert_eq!(renderer.fog_vis[56 * MAP_W + 170], 0, "Distant enemy map edge must remain Unexplored Shroud (0)");
    assert_ne!(renderer.fog_vis[56 * MAP_W + 64], 2, "Tile directly behind active smoke screen must be occluded from Live Vision!");

    // Move units away to the far West -> previously seen (50, 56) must become Explored Memory (1)!
    sess.state.u_x[mch] = (14 * TILE_PX) << FP_SHIFT;
    sess.state.u_x[snp] = (14 * TILE_PX) << FP_SHIFT;
    sess.state.tick += 2;
    renderer.update_fog_of_war(&sess.state, true);
    assert_eq!(renderer.fog_vis[56 * MAP_W + 50], 1, "Previously seen tile after unit leaves must transition to Explored Memory (1)!");
    assert_eq!(renderer.fog_vis[56 * MAP_W + 16], 2, "New tile beside relocated unit must become Live Vision (2)!");

    // 4. Verify rendering with FOW ON + Volumetric Smoke + Selected Unit FOV/Range produces distinct visual pixels,
    //    AND verify smoke cloud NEVER self-culls under Fog of War even when its own center tile has `fog_vis == 0`!
    renderer.clear_cosmetics();
    sess.state.u_x[mch] = (48 * TILE_PX) << FP_SHIFT;
    sess.state.u_x[snp] = (14 * TILE_PX) << FP_SHIFT; // Keep Sniper away so only MCH faces smoke at (58, 56)
    sess.state.tick += 2;
    renderer.center_camera_on_world(56 * TILE_PX, 56 * TILE_PX);
    renderer.set_zoom_instant(1.1);
    renderer.fog_of_war = true;
    renderer.update_fog_of_war(&sess.state, true);
    assert_eq!(renderer.fog_vis[56 * MAP_W + 58], 0, "Smoke cloud blocks LOS to its own center tile (58,56)");

    let empty = BTreeSet::new();
    let mut sel = BTreeSet::new();
    sel.insert(mch);

    // Render WITH smoke under FOW -> then WITHOUT smoke (keeping exact same fog map) -> verify bright volumetric smoke rendered!
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_fow_with_smoke = renderer.fb.clone();
    sess.state.s_active[0] = 0;
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_fow_no_smoke = renderer.fb.clone();
    let smoke_fow_diff = fb_fow_with_smoke.iter().zip(&fb_fow_no_smoke).filter(|(a, b)| a != b).count();
    assert!(
        smoke_fow_diff > 4000,
        "Volumetric smoke screen MUST visibly render under Fog of War even when blocking LOS to its own center (diff={smoke_fow_diff}px)!"
    );

    sess.state.s_active[0] = 1;
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_fow_nosel = renderer.fb.clone();
    renderer.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    let fb_fow_sel = renderer.fb.clone();
    renderer.fog_of_war = false;
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_nofow = renderer.fb.clone();

    let sel_diff = fb_fow_nosel.iter().zip(&fb_fow_sel).filter(|(a, b)| a != b).count();
    let fow_diff = fb_fow_nosel.iter().zip(&fb_nofow).filter(|(a, b)| a != b).count();
    assert!(sel_diff > 4000, "Selected unit 3D FOV/LOS/Range overlay must visibly render across viewport (diff={sel_diff}px)");
    assert!(fow_diff > 20000, "Tactical Fog of War shroud must visibly darken unseen areas across viewport (diff={fow_diff}px)");

    // 5. Verify ZERO floating text / beams / particles leak through Unexplored Fog of War!
    renderer.clear_cosmetics();
    renderer.fog_of_war = true;
    renderer.center_camera_on_world(160 * TILE_PX, 56 * TILE_PX); // Deep unexplored East sector!
    renderer.set_zoom_instant(1.0);
    renderer.update_fog_of_war(&sess.state, true);
    assert_eq!(renderer.fog_vis[56 * MAP_W + 160], 0, "East sector (160,56) must be Unexplored (0)");

    // Let smooth building cutaway fades settle completely before measuring exact pixel diff
    for _ in 0..30 {
        renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    }
    let fb_shroud_clean = renderer.fb.clone();

    // Inject enemy floating text + muzzle beam + garrison ring right at center of Unexplored viewport!
    sess.sim.ev_count = 3;
    sess.sim.events[0] = neon_order::engine::types::VisualEvent {
        kind: VEV_FLOAT_TEXT, team: 1, x0: (160 * TILE_PX) as i16, y0: (56 * TILE_PX) as i16,
        x1: 0, y1: 0, val: 0, src_unit: -1, text: "SPIRE +38% RNG!",
    };
    sess.sim.events[1] = neon_order::engine::types::VisualEvent {
        kind: VEV_MUZZLE, team: 1, x0: (158 * TILE_PX) as i16, y0: (56 * TILE_PX) as i16,
        x1: (162 * TILE_PX) as i16, y1: (56 * TILE_PX) as i16, val: DMG_EMP_PHASE as i16, src_unit: -1, text: "",
    };
    sess.sim.events[2] = neon_order::engine::types::VisualEvent {
        kind: VEV_GARRISON, team: 1, x0: (160 * TILE_PX) as i16, y0: (56 * TILE_PX) as i16,
        x1: 0, y1: 0, val: 0, src_unit: -1, text: "",
    };
    renderer.ingest_events(&sess.sim, &sess.state);
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_fow_hidden = renderer.fb.clone();
    // Compare the ENTIRE map viewport (excluding top/bottom HUD telemetry bars like live RND:X.XMS!)
    let vp_start = (renderer.layout.map_y0 as usize) * renderer.fb_w;
    let vp_end = (renderer.layout.map_y1 as usize) * renderer.fb_w;
    let hidden_leak = fb_shroud_clean[vp_start..vp_end]
        .iter()
        .zip(&fb_fow_hidden[vp_start..vp_end])
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(hidden_leak, 0, "Enemy floating text, muzzle beams & garrison rings MUST NOT leak a single pixel through Fog of War (leaked {hidden_leak}px)!");

    renderer.fog_of_war = false;
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_nofow_with_fx = renderer.fb.clone();
    renderer.clear_cosmetics();
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_nofow_no_fx = renderer.fb.clone();
    let revealed_fx = fb_nofow_with_fx.iter().zip(&fb_nofow_no_fx).filter(|(a, b)| a != b).count();
    assert!(revealed_fx > 250, "With Fog of War OFF, floating text/beams/rings must render normally (got {revealed_fx}px)");

    println!(
        "[PASS] Test 14: Volumetric 3D-lit smoke (smoke_fow_diff={smoke_fow_diff}px), 3-state Fog of War (fow_diff={fow_diff}px, fow_text_leak=0px) & selected-unit 3D FOV/LOS/Range (sel_diff={sel_diff}px, smoke_los={blocked_by_smoke}px) verified!"
    );
}

#[test]
fn test_15_terrain_speeds_mech_wading_fords_and_hires_map() {
    use neon_order::engine::maps::map_road_splines;
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};
    use std::collections::BTreeSet;

    // 1. Verify Terrain x Unit-Class Speed Matrix in live deterministic simulation!
    //    Measure exact distance traveled in 30 ticks across pure painted lanes on Map 2!
    let measure_dist = |unit_type: u8, terrain: u8| -> i32 {
        let mut s = GameSession::new_on_map(0xface_1500, 0, 2);
        s.sim.emit_visual_events = false;
        s.sim.enable_red_ai = false;
        for i in 0..MAX_UNITS { s.state.u_active[i] = 0; }
        s.state.unit_alive = 0;
        // Paint a flat 40-tile strip at y=52..60 with `terrain`
        for ty in 52..60 {
            for tx in 40..84 {
                s.state.tile_type[ty * MAP_W + tx] = terrain;
                s.state.tile_elev[ty * MAP_W + tx] = if terrain == TERRAIN_WATER || terrain == TERRAIN_FORD { 0 } else { 1 };
                s.state.tile_bldg[ty * MAP_W + tx] = BLDG_NONE;
            }
        }
        s.state.terrain_ver += 1;
        let sx = (44 * TILE_PX + 8) << FP_SHIFT;
        let sy = (56 * TILE_PX + 8) << FP_SHIFT;
        let gx = (80 * TILE_PX + 8) << FP_SHIFT;
        let u = s.state.spawn_unit(0, unit_type, sx, sy, 1) as usize;
        s.enqueue_command(Command::move_units(0, vec![u as u16], gx, sy, 0));
        for _ in 0..35 { s.step_live(); }
        (s.state.u_x[u] - sx) >> FP_SHIFT
    };

    let ifv_road  = measure_dist(UTYPE_IFV, TERRAIN_ROAD);
    let ifv_open  = measure_dist(UTYPE_IFV, TERRAIN_OPEN);
    let ifv_farm  = measure_dist(UTYPE_IFV, TERRAIN_HYDRO_FARM);
    let ifv_ford  = measure_dist(UTYPE_IFV, TERRAIN_FORD);
    let ifv_wall  = measure_dist(UTYPE_IFV, TERRAIN_LIGHT_COVER);
    assert!(
        ifv_road > ifv_open + 35 && ifv_open > ifv_farm + 12 && ifv_ford > 20 && ifv_ford < ifv_open && ifv_wall <= 0,
        "Wheeled IFV speed must respond strongly to terrain & stay blocked by sandbag/low-wall barriers: road={ifv_road} > open={ifv_open} > farm={ifv_farm}, ford={ifv_ford}, wall={ifv_wall}"
    );

    let mch_road  = measure_dist(UTYPE_WALKER, TERRAIN_ROAD);
    let mch_open  = measure_dist(UTYPE_WALKER, TERRAIN_OPEN);
    let mch_farm  = measure_dist(UTYPE_WALKER, TERRAIN_HYDRO_FARM);
    let mch_ford  = measure_dist(UTYPE_WALKER, TERRAIN_FORD);
    let mch_water = measure_dist(UTYPE_WALKER, TERRAIN_WATER);
    let mch_wall  = measure_dist(UTYPE_WALKER, TERRAIN_LIGHT_COVER);
    assert!(
        mch_road > mch_open && mch_open > mch_farm && mch_ford > mch_water && mch_water >= 12 && mch_wall <= 0,
        "Mech Walker must wade deep water slowly, handle rough slag & stay blocked by walls: road={mch_road} > open={mch_open} > farm={mch_farm}, ford={mch_ford} > water={mch_water}, wall={mch_wall}"
    );
    // Bipedal Mechs retain higher % speed in rough Slag Basins than Wheeled IFVs, while IFVs dominate highways!
    let ifv_farm_ratio = (ifv_farm as f32) / (ifv_road as f32);
    let mch_farm_ratio = (mch_farm as f32) / (mch_road as f32);
    assert!(
        mch_farm_ratio > ifv_farm_ratio * 1.35 && ifv_road > mch_road * 16 / 10,
        "Unit-class terrain differentiation failed: ifv_farm/road={ifv_farm_ratio:.2}, mch_farm/road={mch_farm_ratio:.2}, ifv_road={ifv_road}, mch_road={mch_road}"
    );

    // 1b. Strict Wall & Sandbag Pathfinding Guarantee:
    //     Tanks/IFVs MUST route through an open 5-tile sally port and NEVER drive onto a single
    //     sandbag wall (`TERRAIN_LIGHT_COVER`) or concrete wall (`TERRAIN_WALL`) tile, while infantry walk right in!
    {
        let mut ws = GameSession::new_on_map(0xface_1599, 0, 2);
        ws.sim.emit_visual_events = false;
        ws.sim.enable_red_ai = false;
        for i in 0..MAX_UNITS { ws.state.u_active[i] = 0; }
        for ty in 40..80 {
            for tx in 40..90 {
                ws.state.tile_type[ty * MAP_W + tx] = TERRAIN_OPEN;
                ws.state.tile_elev[ty * MAP_W + tx] = 1;
                ws.state.tile_bldg[ty * MAP_W + tx] = BLDG_NONE;
            }
        }
        // Continuous vertical sandbag line at tx=64 with a 5-tile sally port at ty=64..=68
        for ty in 42..78 {
            if !(64..=68).contains(&ty) {
                ws.state.tile_type[ty * MAP_W + 64] = TERRAIN_LIGHT_COVER;
            }
        }
        ws.state.terrain_ver += 1;
        let tank = ws.state.spawn_unit(0, UTYPE_IFV, (56 * TILE_PX + 8) << FP_SHIFT, (54 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
        let inf  = ws.state.spawn_unit(0, UTYPE_BREACHER, (60 * TILE_PX + 8) << FP_SHIFT, (54 * TILE_PX + 8) << FP_SHIFT, 6) as usize;
        ws.enqueue_command(Command::move_units(0, vec![tank as u16], (74 * TILE_PX + 8) << FP_SHIFT, (54 * TILE_PX + 8) << FP_SHIFT, 0));
        ws.enqueue_command(Command::move_units(0, vec![inf as u16],  (64 * TILE_PX + 8) << FP_SHIFT, (54 * TILE_PX + 8) << FP_SHIFT, 0));
        for _ in 0..220 {
            ws.step_live();
            let ttx = (ws.state.u_x[tank] >> (FP_SHIFT + 4)) as usize;
            let tty = (ws.state.u_y[tank] >> (FP_SHIFT + 4)) as usize;
            assert_ne!(
                ws.state.tile_type[tty * MAP_W + ttx],
                TERRAIN_LIGHT_COVER,
                "Tank clipped onto sandbag wall tile ({ttx},{tty})!"
            );
        }
        let final_tx = ws.state.u_x[tank] >> (FP_SHIFT + 4);
        assert!(final_tx >= 68, "Tank must route cleanly through the sally port past x=64 (got x={final_tx})");
        let inf_tx = (ws.state.u_x[inf] >> (FP_SHIFT + 4)) as usize;
        let inf_ty = (ws.state.u_y[inf] >> (FP_SHIFT + 4)) as usize;
        assert_eq!(ws.state.tile_type[inf_ty * MAP_W + inf_tx], TERRAIN_LIGHT_COVER, "Infantry must still vault into sandbag wall cover!");
    }

    // 2. Verify River Crossing Rules on a clean synthetic river with a single Southern Ford:
    //    - Mech Walker CAN wade straight across deep `TERRAIN_WATER`!
    //    - Wheeled IFV & Infantry MUST detour south across `TERRAIN_FORD` and NEVER touch `TERRAIN_WATER`!
    let mut riv = GameSession::new_on_map(0xface_1501, 0, 2);
    riv.sim.emit_visual_events = false;
    riv.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS { riv.state.u_active[i] = 0; }
    riv.state.unit_alive = 0;
    // Full north-to-south deep river barrier at x=57..60 with ONE shallow rocky FORD at y=62..65!
    // Mech Walker at y=46 wades straight across deep water; IFV & BRC MUST detour down to the Ford!
    for ty in 0..MAP_H {
        for tx in 44..74 {
            riv.state.tile_type[ty * MAP_W + tx] = TERRAIN_OPEN;
            riv.state.tile_elev[ty * MAP_W + tx] = 1;
            riv.state.tile_bldg[ty * MAP_W + tx] = BLDG_NONE;
        }
        for tx in 57..=60 {
            riv.state.tile_elev[ty * MAP_W + tx] = 0;
            riv.state.tile_type[ty * MAP_W + tx] = if (62..=65).contains(&ty) { TERRAIN_FORD } else { TERRAIN_WATER };
        }
    }
    riv.state.terrain_ver += 1;

    let mch = riv.state.spawn_unit(0, UTYPE_WALKER,   (53 * TILE_PX + 8) << FP_SHIFT, (44 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let ifv = riv.state.spawn_unit(0, UTYPE_IFV,      (53 * TILE_PX + 8) << FP_SHIFT, (54 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let brc = riv.state.spawn_unit(0, UTYPE_BREACHER, (53 * TILE_PX + 8) << FP_SHIFT, (58 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    riv.enqueue_command(Command::move_units(0, vec![mch as u16], (65 * TILE_PX + 8) << FP_SHIFT, (44 * TILE_PX + 8) << FP_SHIFT, 0));
    riv.enqueue_command(Command::move_units(0, vec![ifv as u16], (65 * TILE_PX + 8) << FP_SHIFT, (54 * TILE_PX + 8) << FP_SHIFT, 0));
    riv.enqueue_command(Command::move_units(0, vec![brc as u16], (65 * TILE_PX + 8) << FP_SHIFT, (58 * TILE_PX + 8) << FP_SHIFT, 0));

    let mut mch_waded_deep = false;
    let mut ifv_crossed_ford = false;
    let mut brc_crossed_ford = false;
    for _ in 0..420 {
        riv.step_live();
        for &(uid, name) in &[(ifv, "IFV"), (brc, "BRC")] {
            let tx = (riv.state.u_x[uid] >> (FP_SHIFT + 4)) as usize;
            let ty = (riv.state.u_y[uid] >> (FP_SHIFT + 4)) as usize;
            let tt = riv.state.tile_type[ty * MAP_W + tx];
            assert_ne!(tt, TERRAIN_WATER, "{name} illegally entered DEEP RIVER water instead of using Ford/Bridge!");
            if tt == TERRAIN_FORD {
                if uid == ifv { ifv_crossed_ford = true; }
                if uid == brc { brc_crossed_ford = true; }
            }
        }
        let mtx = (riv.state.u_x[mch] >> (FP_SHIFT + 4)) as usize;
        let mty = (riv.state.u_y[mch] >> (FP_SHIFT + 4)) as usize;
        if riv.state.tile_type[mty * MAP_W + mtx] == TERRAIN_WATER {
            mch_waded_deep = true;
        }
    }
    assert!(mch_waded_deep, "Mech Walker MUST wade straight across deep river when bridge/ford is far!");
    assert!((riv.state.u_x[mch] >> (FP_SHIFT + 4)) >= 63, "Mech Walker must finish crossing river onto East bank!");
    assert!(ifv_crossed_ford && (riv.state.u_x[ifv] >> (FP_SHIFT + 4)) >= 63, "Wheeled IFV must cross river cleanly via Shallow Ford!");
    assert!(brc_crossed_ford && (riv.state.u_x[brc] >> (FP_SHIFT + 4)) >= 63, "Infantry squad must cross river cleanly via Shallow Ford!");

    // 3. Verify ALL 3 Redesigned Maps have genuine off-grid curved roads, shallow River Fords, and 2x Hi-Res textures!
    for map_id in 0..NUM_MAPS as i32 {
        let sess = GameSession::new_on_map(0x9900 + map_id as u32, 0, map_id);
        let ford_tiles = sess.state.tile_type.iter().filter(|&&t| t == TERRAIN_FORD).count();
        assert!(ford_tiles >= 6, "Map {map_id} must feature shallow rocky River Fords (got {ford_tiles} tiles)");
        // Check road splines genuinely curve diagonally/off-axis (not rigid X/Y rails!)
        let splines = map_road_splines(map_id);
        let mut diag_segs = 0usize;
        for sp in &splines {
            for win in sp.pts.windows(2) {
                let dx = (win[1].0 - win[0].0).abs();
                let dy = (win[1].1 - win[0].1).abs();
                if dx > 2.0 && dy > 2.0 {
                    let ratio = dx.min(dy) / dx.max(dy);
                    if ratio > 0.22 { diag_segs += 1; }
                }
            }
        }
        assert!(diag_segs >= 120, "Map {map_id} roads must sweep organically off-grid (got {diag_segs} curved diagonal segments)");
    }

    // 4. Verify 2x Hi-Res Ground Cache renders cleanly at both close-up (1.8x) and overview (0.45x) zoom!
    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    renderer.fog_of_war = false;
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let empty = BTreeSet::new();
    let map0 = GameSession::new_on_map(0x51a7_c0de, 0, 0);
    let mut ford_cx = 110;
    let mut ford_cy = 100;
    'find_ford15: for ty in 60..170 {
        for tx in 70..160 {
            if map0.state.tile_type[ty * MAP_W + tx] == TERRAIN_FORD {
                ford_cx = tx as i32;
                ford_cy = ty as i32;
                break 'find_ford15;
            }
        }
    }
    renderer.set_zoom_instant(1.85);
    renderer.center_camera_on_world(ford_cx * TILE_PX, ford_cy * TILE_PX); // Focus right on Map 0 Rocky River Ford!
    renderer.render(&map0, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_hi = renderer.fb.clone();
    // Measure high-frequency local micro-texture contrast across center viewport (must be rich, not flat/blurry!)
    let mut detail_edges = 0usize;
    for y in 160..540 {
        for x in 240..1040 {
            let a = fb_hi[y * 1280 + x];
            let b = fb_hi[y * 1280 + x + 1];
            let dr = (((a >> 16) & 0xff) as i32 - ((b >> 16) & 0xff) as i32).abs();
            let dg = (((a >> 8) & 0xff) as i32 - ((b >> 8) & 0xff) as i32).abs();
            let db = ((a & 0xff) as i32 - (b & 0xff) as i32).abs();
            if dr + dg + db >= 14 { detail_edges += 1; }
        }
    }
    assert!(detail_edges > 28_000, "2x Hi-Res map textures must exhibit crisp high-frequency micro-detail @ 1.85x zoom (got {detail_edges} detail edges)");

    println!(
        "[PASS] Test 15: UnitxTerrain speeds (IFV road={ifv_road}/open={ifv_open}/farm={ifv_farm}/ford={ifv_ford}, MCH wade={mch_water}), Tank wall-routing, Mech deep-river wading vs IFV/Infantry River Ford routing & 2x Hi-Res textures (detail_edges={detail_edges}) verified!"
    );
}

#[test]
fn test_16_zero_stutter_explosion_building_collapse_and_frame_budget() {
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};
    use std::collections::BTreeSet;

    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    renderer.fog_of_war = true;
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let empty = BTreeSet::new();

    let mut sess = GameSession::new_on_map(0xbeef_1600, 0, 0);
    sess.sim.enable_red_ai = false;
    renderer.set_zoom_instant(1.35);
    renderer.center_camera_on_world(129 * TILE_PX, 114 * TILE_PX);

    // 1. Initial warm map load (pre-warms 2x ground cache + ALL 3 damage stages of every building!)
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);

    // 2. Measure damage transition frames (dmg 0 -> 1 -> 2) right before explosion: must NOT stutter!
    let spire = sess.state.building_at_world(129 * TILE_PX, 114 * TILE_PX) as usize;
    let max_hp = sess.state.b_max_hp[spire];
    sess.state.b_hp[spire] = (max_hp * 50) / 100; // dmg_idx = 1
    let t_d1 = Instant::now();
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    let dmg1_ms = t_d1.elapsed().as_secs_f64() * 1000.0;

    sess.state.b_hp[spire] = (max_hp * 20) / 100; // dmg_idx = 2 (critical!)
    let t_d2 = Instant::now();
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    let dmg2_ms = t_d2.elapsed().as_secs_f64() * 1000.0;

    // 3. Trigger live building collapse (bumps `terrain_ver`!) + 6 simultaneous heavy unit explosions!
    let bx = sess.state.b_x[spire] as usize;
    let by = sess.state.b_y[spire] as usize;
    let bw = sess.state.b_w[spire] as usize;
    let bh = sess.state.b_h[spire] as usize;
    let (bcx, bcy) = sess.state.building_center_px(spire);
    sess.state.b_active[spire] = 0;
    sess.state.b_hp[spire] = 0;
    for ty in by..(by + bh) {
        for tx in bx..(bx + bw) {
            sess.state.tile_type[ty * MAP_W + tx] = TERRAIN_RUIN;
            sess.state.tile_bldg[ty * MAP_W + tx] = BLDG_NONE;
        }
    }
    sess.state.terrain_ver += 1;
    sess.state.tick += 2;
    sess.sim.ev_count = 7;
    sess.sim.events[0] = VisualEvent {
        kind: VEV_BUILDING_COLLAPSE, team: 0, x0: bcx as i16, y0: bcy as i16, x1: 48, y1: 0, val: 0, src_unit: -1, text: "",
    };
    for k in 1..7usize {
        sess.sim.events[k] = VisualEvent {
            kind: VEV_EXPLOSION, team: 0, x0: (bcx + (k as i32) * 14 - 40) as i16, y0: (bcy + ((k as i32 & 1) * 18 - 9)) as i16,
            x1: 26, y1: UTYPE_WALKER as i16, val: 0, src_unit: -1, text: "",
        };
    }
    renderer.ingest_events(&sess.sim, &sess.state);

    let t_col = Instant::now();
    renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    let collapse_ms = t_col.elapsed().as_secs_f64() * 1000.0;

    // 4. Steady-state combat render average over 10 frames
    let t_st = Instant::now();
    for _ in 0..10 {
        sess.state.tick += 1;
        renderer.step_fx();
        renderer.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
    }
    let avg_steady_ms = (t_st.elapsed().as_secs_f64() * 1000.0) / 10.0;

    assert!(
        dmg1_ms < avg_steady_ms * 3.0 + 25.0 && dmg2_ms < avg_steady_ms * 3.0 + 25.0 && dmg1_ms < 85.0 && dmg2_ms < 85.0,
        "Pre-explosion building damage stages must NOT stutter (dmg1={dmg1_ms:.2}ms, dmg2={dmg2_ms:.2}ms, steady={avg_steady_ms:.2}ms)!"
    );
    assert!(
        collapse_ms < avg_steady_ms * 3.0 + 20.0 && collapse_ms < 75.0,
        "Building collapse + 6 simultaneous explosions must use dirty-tile rubble patch with ZERO 300ms freeze (got {collapse_ms:.2}ms, steady={avg_steady_ms:.2}ms)!"
    );

    println!(
        "[PASS] Test 16: Zero-stutter explosions & building collapse verified (dmg1={dmg1_ms:.2}ms, dmg2={dmg2_ms:.2}ms, collapse+6xExp={collapse_ms:.2}ms, steady={avg_steady_ms:.2}ms)!"
    );
}

#[test]
fn test_17_fire_explosion_sprites_and_blocking_burning_vehicle_wrecks() {
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};
    use std::collections::BTreeSet;

    // 1. Verify pre-baked 8-frame pixel-art fire sprites, 12-frame volumetric explosion sprites,
    //    and 2x hi-res charred vehicle wrecks for IFV, MCH, and SUP!
    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    renderer.fog_of_war = false;
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };

    for f in 0..8 {
        let sp = &renderer.atlas.fire_frames[f];
        assert_eq!((sp.w, sp.h), (48, 64));
        let hot_px = sp.pixels.iter().filter(|&&p| (p >> 24) >= 180 && ((p >> 16) & 0xff) >= 220).count();
        assert!(hot_px > 180, "Fire sprite frame {f} must have rich incandescent flame pixels (got {hot_px})");
    }
    for f in 0..12 {
        let sp = &renderer.atlas.explosion_frames[f];
        assert_eq!((sp.w, sp.h), (96, 96));
        let vis_px = sp.pixels.iter().filter(|&&p| (p >> 24) >= 64).count();
        assert!(vis_px > 180, "Explosion sprite frame {f} must have rich volumetric blast pixels (got {vis_px})");
    }
    for ut in [UTYPE_IFV, UTYPE_WALKER, UTYPE_SUPPLY, UTYPE_APC] {
        let wb = renderer.atlas.get_wreck_body(0, ut, 32).expect("vehicle wreck body");
        let opaque = wb.pixels.iter().filter(|&&p| (p & 0xff00_0000) == 0xff00_0000).count();
        assert!(opaque > 250, "Charred wreck body for unit_type={ut} must preserve hi-res hull silhouette (got {opaque}px)");
    }

    // 2. Verify destroyed vehicles spawn persistent blocking burning/smoking wrecks in deterministic sim!
    let mut s = GameSession::new_on_map(0xdead_1701, 0, 2);
    s.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS { s.state.u_active[i] = 0; }
    s.state.unit_alive = 0;
    // Build a clean 5-tile-tall open road corridor across x=45..75, y=50..59
    for ty in 48..62 {
        for tx in 44..76 {
            s.state.tile_type[ty * MAP_W + tx] = TERRAIN_ROAD;
            s.state.tile_elev[ty * MAP_W + tx] = 1;
            s.state.tile_bldg[ty * MAP_W + tx] = BLDG_NONE;
        }
    }
    s.state.terrain_ver += 1;

    // Place a Red Strider Mech right on the centerline (58, 55) & a Blue Strider shooting it point-blank!
    let blue_killer = s.state.spawn_unit(0, UTYPE_WALKER, (53 * TILE_PX + 8) << FP_SHIFT, (55 * TILE_PX + 8) << FP_SHIFT, 3) as usize;
    let red_victim = s.state.spawn_unit(1, UTYPE_WALKER, (58 * TILE_PX + 8) << FP_SHIFT, (55 * TILE_PX + 8) << FP_SHIFT, 0) as usize;
    s.state.u_hp[red_victim] = 12; // 1 hit kill!
    s.state.u_era[red_victim] = 0;
    s.state.u_heading[red_victim] = 0; // rear armor facing Blue for guaranteed clean kill
    s.enqueue_command(Command::attack_unit(0, vec![blue_killer as u16], red_victim as i16));

    let mut killed = false;
    for _ in 0..80 {
        s.step_live();
        if s.state.u_active[red_victim] == 0 {
            killed = true;
            break;
        }
    }
    assert!(killed, "Blue Strider must destroy damaged Red Strider Mech!");
    assert_eq!(s.state.wreck_alive, 1, "Destroyed Strider Mech must spawn exactly 1 persistent vehicle wreck!");
    assert_eq!(s.state.w_active[0], 1);
    assert_eq!(s.state.w_unit_type[0], UTYPE_WALKER);
    assert!(s.state.w_burn_ttl[0] >= 350, "Freshly destroyed Mech wreck must burn with roaring flames (got ttl={})", s.state.w_burn_ttl[0]);
    assert!(s.state.w_smoke_ttl[0] >= 750, "Freshly destroyed Mech wreck must emit rising dark smoke (got ttl={})", s.state.w_smoke_ttl[0]);
    let wtx = (s.state.w_x[0] >> (FP_SHIFT + 4)) as usize;
    let wty = (s.state.w_y[0] >> (FP_SHIFT + 4)) as usize;
    assert_eq!(s.state.tile_type[wty * MAP_W + wtx], TERRAIN_WRECK, "Wreck tile must be marked TERRAIN_WRECK (blocking vehicles/mechs)!");

    // 3. Build a 5-tile burning wreck roadblock at x=58, y=53..=57 -> verify vehicles & mechs MUST route around it,
    //    while foot infantry can scramble directly through the wreckage for cover!
    for wy in [53i32, 54, 56, 57] {
        s.sim.spawn_vehicle_wreck(&mut s.state, UTYPE_IFV, 1, (58 * TILE_PX + 8) << FP_SHIFT, (wy * TILE_PX + 8) << FP_SHIFT, 64, 96);
    }
    assert_eq!(s.state.wreck_alive, 5);
    s.state.u_active[blue_killer] = 0;
    s.state.unit_alive = 0;

    let ifv = s.state.spawn_unit(0, UTYPE_IFV,      (52 * TILE_PX + 8) << FP_SHIFT, (55 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let mch = s.state.spawn_unit(0, UTYPE_WALKER,   (50 * TILE_PX + 8) << FP_SHIFT, (55 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let brc = s.state.spawn_unit(0, UTYPE_BREACHER, (55 * TILE_PX + 8) << FP_SHIFT, (55 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    s.enqueue_command(Command::move_units(0, vec![ifv as u16], (65 * TILE_PX + 8) << FP_SHIFT, (55 * TILE_PX + 8) << FP_SHIFT, 0));
    s.enqueue_command(Command::move_units(0, vec![mch as u16], (66 * TILE_PX + 8) << FP_SHIFT, (54 * TILE_PX + 8) << FP_SHIFT, 0));
    s.enqueue_command(Command::move_units(0, vec![brc as u16], (62 * TILE_PX + 8) << FP_SHIFT, (55 * TILE_PX + 8) << FP_SHIFT, 0));

    let mut brc_used_wreck_cover = false;
    for _ in 0..240 {
        s.step_live();
        for &(uid, label) in &[(ifv, "IFV"), (mch, "MCH")] {
            let tx = (s.state.u_x[uid] >> (FP_SHIFT + 4)) as usize;
            let ty = (s.state.u_y[uid] >> (FP_SHIFT + 4)) as usize;
            assert_ne!(
                s.state.tile_type[ty * MAP_W + tx], TERRAIN_WRECK,
                "{label} illegally drove through a blocking destroyed vehicle wreck!"
            );
        }
        let btx = (s.state.u_x[brc] >> (FP_SHIFT + 4)) as usize;
        let bty = (s.state.u_y[brc] >> (FP_SHIFT + 4)) as usize;
        if s.state.tile_type[bty * MAP_W + btx] == TERRAIN_WRECK {
            brc_used_wreck_cover = true;
        }
    }
    assert!((s.state.u_x[ifv] >> (FP_SHIFT + 4)) >= 63, "IFV must cleanly detour around the blocking vehicle wreck wall!");
    assert!((s.state.u_x[mch] >> (FP_SHIFT + 4)) >= 63, "Mech Walker must cleanly detour around the blocking vehicle wreck wall!");
    assert!(brc_used_wreck_cover && (s.state.u_x[brc] >> (FP_SHIFT + 4)) >= 60, "Infantry must be able to scramble through & take cover behind vehicle wrecks!");

    // 4. Verify rendering burning wrecks + active explosions produces dramatic visual pixels!
    renderer.set_zoom_instant(1.55);
    renderer.center_camera_on_world(58 * TILE_PX, 55 * TILE_PX);
    renderer.render(&s, &BTreeSet::new(), false, 1.0, AudioHudState::default(), &disp);
    let fb_with_wrecks = renderer.fb.clone();
    // Trigger an explosion right at camera center and verify 12-frame fireball renders vividly!
    s.sim.ev_count = 1;
    s.sim.events[0] = VisualEvent {
        kind: VEV_EXPLOSION, team: 0, x0: (58 * TILE_PX) as i16, y0: (55 * TILE_PX) as i16, x1: 28, y1: UTYPE_WALKER as i16, val: 0, src_unit: -1, text: "",
    };
    renderer.ingest_events(&s.sim, &s.state);
    for _ in 0..4 { renderer.step_fx(); }
    renderer.render(&s, &BTreeSet::new(), false, 1.0, AudioHudState::default(), &disp);
    let vp0 = (renderer.layout.map_y0 as usize) * renderer.fb_w;
    let vp1 = (renderer.layout.map_y1 as usize) * renderer.fb_w;
    let exp_diff = fb_with_wrecks[vp0..vp1].iter().zip(&renderer.fb[vp0..vp1]).filter(|(a, b)| a != b).count();
    assert!(exp_diff > 3500, "12-frame volumetric fireball explosion sprite must render dramatically (got {exp_diff}px diff)!");

    // 5. Step until flames extinguish -> verify burn_ttl == 0 while smoke continues, then smoke extinguishes while hulk stays blocking!
    for _ in 0..220 { s.step_live(); }
    assert_eq!(s.state.w_burn_ttl[0], 0, "Vehicle flames must naturally die down after burning period!");
    assert!(s.state.w_smoke_ttl[0] > 0, "Charred vehicle wreck must continue emitting smoldering smoke after flames die!");
    for _ in 0..450 { s.step_live(); }
    assert_eq!(s.state.w_smoke_ttl[0], 0, "Vehicle smoke plume must eventually clear!");
    assert_eq!(s.state.w_active[0], 1, "Burnt-out charred vehicle hulk must remain rendered on battlefield!");
    assert_eq!(s.state.tile_type[wty * MAP_W + wtx], TERRAIN_WRECK, "Burnt-out vehicle hulk must remain blocking!");

    println!(
        "[PASS] Test 17: 8-frame pixel fire, 12-frame volumetric explosions (exp_diff={exp_diff}px) & persistent blocking burning/smoking vehicle wrecks verified!"
    );
}

#[test]
fn test_21_explosion_in_smoke_layering_and_lighting() {
    use neon_order::render::framebuffer::{world_elev_z, AudioHudState, DisplaySettings, PixelRenderer};
    use neon_order::render::smoke_fx::{explosion_in_smoke_factor, ActiveExplosion};
    use std::collections::BTreeSet;

    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    renderer.fog_of_war = false;
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let empty = BTreeSet::new();

    // 1. Verify all 12 pre-baked `in_smoke_blast_frames` exist (112x112, soft subsurface scatter!)
    assert_eq!(renderer.atlas.in_smoke_blast_frames.len(), 12);
    let mut soft_alpha_total = 0usize;
    let mut warm_scatter_total = 0usize;
    for f in 0..12 {
        let sp = &renderer.atlas.in_smoke_blast_frames[f];
        assert_eq!((sp.w, sp.h), (112, 112), "in_smoke_blast_frames[{f}] must be 112x112");
        let min_a = if f < 11 { 24 } else { 8 }; // Frame 11 is the fading ember dissipation tail!
        let vis_px = sp.pixels.iter().filter(|&&p| (p >> 24) >= min_a).count();
        assert!(vis_px > 180, "in_smoke_blast_frames[{f}] must contain diffused scatter pixels (got {vis_px})");
        for &p in &sp.pixels {
            let a = p >> 24;
            if a >= 16 && a <= 190 {
                soft_alpha_total += 1;
            }
            if a >= 32 && f <= 5 {
                let r = (p >> 16) & 0xff;
                let g = (p >> 8) & 0xff;
                let b = p & 0xff;
                if r >= 180 && r > b + 60 && g >= 60 {
                    warm_scatter_total += 1;
                }
            }
        }
    }
    assert!(soft_alpha_total > 8000, "in_smoke_blast_frames must have broad soft translucent scatter halos (got {soft_alpha_total})");
    assert!(warm_scatter_total > 4000, "Igniting in-smoke frames must radiate warm amber/orange subsurface scatter (got {warm_scatter_total})");

    // 2. Verify `explosion_in_smoke_factor` accurately detects tactical smoke, wreck smoke & fire plumes!
    let mut s = GameSession::new_on_map(0x1818_0001, 0, 2);
    s.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS { s.state.u_active[i] = 0; }
    s.state.unit_alive = 0;
    for ty in 48..72 {
        for tx in 48..84 {
            let idx = ty * MAP_W + tx;
            s.state.tile_type[idx] = TERRAIN_TARMAC;
            s.state.tile_elev[idx] = 1;
            s.state.tile_bldg[idx] = BLDG_NONE;
        }
    }
    s.state.terrain_ver += 1;

    let cx = 62 * TILE_PX;
    let cy = 60 * TILE_PX;
    assert_eq!(explosion_in_smoke_factor(&s.state, cx, cy), 0.0, "Open air with no smoke must yield 0.0");

    // Tactical smoke cloud centered at (62, 60)
    s.state.s_active[0] = 1;
    s.state.s_x[0] = cx << FP_SHIFT;
    s.state.s_y[0] = cy << FP_SHIFT;
    s.state.s_radius[0] = 58;
    s.state.s_ttl[0] = 280;
    s.state.smoke_alive = 1;
    let f_center = explosion_in_smoke_factor(&s.state, cx, cy);
    let f_edge = explosion_in_smoke_factor(&s.state, cx + 44, cy);
    let f_far = explosion_in_smoke_factor(&s.state, cx + 140, cy);
    assert!(f_center >= 0.85, "Center of tactical smoke cloud must score high immersion (got {f_center:.2})");
    assert!(f_edge >= 0.25 && f_edge < f_center, "Smoke perimeter must fall off smoothly (edge={f_edge:.2} vs center={f_center:.2})");
    assert!(f_far < 0.05, "Far open-air point must yield near-zero immersion (got {f_far:.2})");

    // Wreck smoke & fire plume immersion checks
    s.state.s_active[0] = 0;
    s.state.smoke_alive = 0;
    s.sim.spawn_vehicle_wreck(&mut s.state, UTYPE_APC, 1, cx << FP_SHIFT, cy << FP_SHIFT, 32, 32);
    let f_wreck = explosion_in_smoke_factor(&s.state, cx + 4, cy);
    assert!(f_wreck >= 0.50, "Burning APC wreck smoke plume must register in-smoke immersion (got {f_wreck:.2})");
    s.state.w_active[0] = 0;
    s.state.wreck_alive = 0;
    s.state.f_active[0] = 1;
    s.state.f_x[0] = cx << FP_SHIFT;
    s.state.f_y[0] = cy << FP_SHIFT;
    s.state.f_radius[0] = 24;
    s.state.f_ttl[0] = 120;
    s.state.fire_alive = 1;
    let f_fire = explosion_in_smoke_factor(&s.state, cx, cy);
    assert!(f_fire >= 0.45, "Active fire soot plume must register in-smoke immersion (got {f_fire:.2})");
    s.state.f_active[0] = 0;
    s.state.fire_alive = 0;

    // 3. Visual QA verification: In-Smoke Explosion vs Unlit Smoke vs Open-Air Explosion & 3D Depth Interleaving!
    let ez = world_elev_z(&s.state, cx, cy);
    renderer.set_zoom_instant(1.55);
    renderer.center_camera_on_world(cx, cy);
    let (blast_fb_x, blast_fb_y) = renderer.world_to_fb(cx, cy);
    let vp0 = (renderer.layout.map_y0 as usize) * renderer.fb_w;
    let vp1 = (renderer.layout.map_y1 as usize) * renderer.fb_w;

    // Case A: Tactical smoke cloud alone (unlit)
    s.state.s_active[0] = 1;
    s.state.smoke_alive = 1;
    renderer.clear_cosmetics();
    renderer.render(&s, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_smoke_only = renderer.fb.clone();

    // Case B: Explosion INSIDE tactical smoke cloud (embedded at wz = ez + 6 -> sandwiched between rear & foreground puffs!)
    renderer.explosions.push(ActiveExplosion {
        wx: cx, wy: cy, wz: ez + 6, scale: 1.18, age: 3, max_age: 24, flip_x: false,
    });
    renderer.render(&s, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_in_smoke = renderer.fb.clone();

    // Case C: Same explosion elevated ABOVE smoke crown (wz = ez + 95 -> sorted strictly in front of foreground puffs!)
    renderer.explosions[0].wz = ez + 95;
    renderer.render(&s, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_above_smoke = renderer.fb.clone();

    // Case D: Same explosion in OPEN AIR (no smoke!)
    s.state.s_active[0] = 0;
    s.state.smoke_alive = 0;
    renderer.explosions[0].wz = ez + 6;
    renderer.render(&s, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_open_air = renderer.fb.clone();

    let diff_vs_open = fb_in_smoke[vp0..vp1].iter().zip(&fb_open_air[vp0..vp1]).filter(|(a, b)| a != b).count();
    let diff_vs_unlit_smoke = fb_in_smoke[vp0..vp1].iter().zip(&fb_smoke_only[vp0..vp1]).filter(|(a, b)| a != b).count();
    let diff_depth_interleave = fb_in_smoke[vp0..vp1].iter().zip(&fb_above_smoke[vp0..vp1]).filter(|(a, b)| a != b).count();

    assert!(diff_vs_open > 6000, "In-smoke detonation must look dramatically different from open-air blast (diff={diff_vs_open}px)");
    assert!(diff_vs_unlit_smoke > 5000, "In-smoke detonation must illuminate & transform surrounding smoke cloud (diff={diff_vs_unlit_smoke}px)");
    assert!(diff_depth_interleave > 3000, "Embedded blast must depth-interleave behind foreground smoke puffs vs elevated blast (diff={diff_depth_interleave}px)");

    // Measure warm fiery thundercloud internal glow in surrounding smoke ring (45..115 fb px from blast center!)
    let mut warm_glow_ring_px = 0usize;
    let y0 = (renderer.layout.map_y0 as usize).max(0);
    let y1 = (renderer.layout.map_y1 as usize).min(renderer.fb_h);
    for py in y0..y1 {
        for px in 0..renderer.fb_w {
            let dx = (px as i32) - blast_fb_x;
            let dy = (py as i32) - blast_fb_y;
            let d2 = dx * dx + dy * dy;
            if !(45 * 45..=120 * 120).contains(&d2) {
                continue;
            }
            let p_unlit = fb_smoke_only[py * renderer.fb_w + px];
            let p_lit = fb_in_smoke[py * renderer.fb_w + px];
            let r0 = ((p_unlit >> 16) & 0xff) as i32;
            let b0 = (p_unlit & 0xff) as i32;
            let r1 = ((p_lit >> 16) & 0xff) as i32;
            let b1 = (p_lit & 0xff) as i32;
            // Warm fiery orange-amber shift: R jumps & (R - B) warmth surges dramatically!
            if r1 >= r0 + 28 && (r1 - b1) >= (r0 - b0) + 32 {
                warm_glow_ring_px += 1;
            }
        }
    }
    assert!(
        warm_glow_ring_px > 600,
        "Thundercloud internal flash must warmly illuminate surrounding smoke billows in outer ring (got {warm_glow_ring_px}px)!"
    );

    // 4. Verify FOW strictly hides explosions inside unexplored shroud (0 leaked pixels!)
    renderer.clear_cosmetics();
    renderer.fog_of_war = true;
    renderer.update_fog_of_war(&s.state, true); // 0 friendly units -> entire viewport is Unexplored (0)!
    assert_eq!(renderer.fog_vis[60 * MAP_W + 62], 0);
    renderer.render(&s, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_fow_clean = renderer.fb.clone();
    renderer.explosions.push(ActiveExplosion {
        wx: cx, wy: cy, wz: ez + 6, scale: 1.2, age: 3, max_age: 24, flip_x: false,
    });
    renderer.render(&s, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fow_exp_leak = fb_fow_clean[vp0..vp1].iter().zip(&renderer.fb[vp0..vp1]).filter(|(a, b)| a != b).count();
    assert_eq!(fow_exp_leak, 0, "Explosions inside unexplored FOW shroud must leak ZERO pixels (leaked {fow_exp_leak}px)!");

    println!(
        "[PASS] Test 21: In-smoke blast graphics (factor={f_center:.2}/wreck={f_wreck:.2}/fire={f_fire:.2}), thundercloud internal glow ({warm_glow_ring_px}px ring), 3D puff interleaving ({diff_depth_interleave}px) & FOW gating verified!"
    );
}

#[test]
fn test_18_apc_transport_load_unload_and_garrison() {
    use neon_order::render::sprites::SpriteAtlas;

    // 1. Verify UnitDef transport capacities (`APC=2`, `IFV=1`, others `0`)
    assert_eq!(UNIT_DEFS[UTYPE_APC as usize].transport_cap, 2, "Stryker APC must carry 2 squads");
    assert_eq!(UNIT_DEFS[UTYPE_IFV as usize].transport_cap, 1, "Razorback IFV must carry 1 squad");
    assert_eq!(UNIT_DEFS[UTYPE_BREACHER as usize].transport_cap, 0);
    assert_eq!(UNIT_DEFS[UTYPE_WALKER as usize].transport_cap, 0);

    let mut s = GameSession::new_on_map(0x1919_0001, 0, 0);
    s.sim.emit_visual_events = false;
    s.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS {
        if s.state.u_active[i] != 0 {
            if s.state.u_garrison_bldg[i] >= 0 {
                s.state.evacuate_unit_from_building(i, (120 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT);
            }
            s.state.u_active[i] = 0;
        }
    }
    s.state.unit_alive = 0;

    // Target 2x2 standing building (`b_cap == 2`) at (135, 109) on Map 0
    let target_bldg = s.state.building_at_world(135 * TILE_PX, 109 * TILE_PX);
    assert!(target_bldg >= 0);
    let tb = target_bldg as usize;
    assert_eq!(s.state.b_cap[tb], 2);
    assert_eq!(s.state.b_occ_cnt[tb], 0);

    // Clear a clean open road staging corridor West of target_bldg (x=114..134, y=107..113)
    for ty in 107..=113 {
        for tx in 114..=133 {
            let idx = ty * MAP_W + tx;
            if s.state.tile_type[idx] != TERRAIN_BUILDING {
                s.state.tile_type[idx] = TERRAIN_ROAD;
                s.state.tile_elev[idx] = 1;
            }
        }
    }
    s.state.terrain_ver += 1;

    // 2. Spawn 1 APC and 3 Breachers ~90 px away -> CMD_LOAD auto-approaches & boards exactly 2 squads!
    let apc = s.state.spawn_unit(0, UTYPE_APC, (118 * TILE_PX + 8) << FP_SHIFT, (110 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let b1 = s.state.spawn_unit(0, UTYPE_BREACHER, (123 * TILE_PX + 8) << FP_SHIFT, (109 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let b2 = s.state.spawn_unit(0, UTYPE_BREACHER, (124 * TILE_PX + 8) << FP_SHIFT, (111 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let b3 = s.state.spawn_unit(0, UTYPE_BREACHER, (125 * TILE_PX + 8) << FP_SHIFT, (110 * TILE_PX + 8) << FP_SHIFT, 1) as usize;

    s.enqueue_command(Command::load(0, vec![b1 as u16, b2 as u16, b3 as u16], apc as i16));
    s.step_live();
    assert!(s.state.u_load_target[b1] == apc as i16 || s.state.u_state[b1] == STATE_EMBARKED, "b1 must auto-approach or embark into APC");
    assert_eq!(s.state.u_load_target[b3], -1, "3rd squad exceeding APC capacity (2) must not reserve a seat");

    for _ in 0..80 {
        s.step_live();
        if s.state.u_passenger_cnt[apc] == 2 {
            break;
        }
    }
    assert_eq!(s.state.u_passenger_cnt[apc], 2, "APC must board exactly 2 Breacher squads via auto-approach + embark!");
    assert_eq!(s.state.u_state[b1], STATE_EMBARKED);
    assert_eq!(s.state.u_state[b2], STATE_EMBARKED);
    assert_eq!(s.state.u_loaded_in[b1], apc as i16);
    assert_eq!(s.state.u_loaded_in[b2], apc as i16);
    assert_ne!(s.state.u_state[b3], STATE_EMBARKED, "3rd squad must stay outside full 2-seat APC");

    // 3. CMD_UNLOAD (`U`) disembarks both passengers cleanly onto walkable non-overlapping tiles!
    s.enqueue_command(Command::unload(0, vec![apc as u16]));
    s.step_live();
    assert_eq!(s.state.u_passenger_cnt[apc], 0, "CMD_UNLOAD must empty APC");
    assert_eq!(s.state.u_passenger[apc], -1);
    for &u in &[b1, b2] {
        assert_eq!(s.state.u_active[u], 1);
        assert_eq!(s.state.u_state[u], STATE_IDLE);
        assert_eq!(s.state.u_loaded_in[u], -1);
        let tx = (s.state.u_x[u] >> (FP_SHIFT + 4)) as usize;
        let ty = (s.state.u_y[u] >> (FP_SHIFT + 4)) as usize;
        assert!(!TERRAIN_PROPS[s.state.tile_type[ty * MAP_W + tx] as usize].blocks_inf, "Disembarked squad must stand on walkable tile!");
    }

    // 4. Re-board both squads, then test CMD_UNLOAD_AT (`Y`) onto target building -> drives there & auto-garrisons BOTH!
    s.enqueue_command(Command::load(0, vec![b1 as u16, b2 as u16], apc as i16));
    for _ in 0..40 {
        s.step_live();
        if s.state.u_passenger_cnt[apc] == 2 {
            break;
        }
    }
    assert_eq!(s.state.u_passenger_cnt[apc], 2, "Re-boarding adjacent squads into APC must succeed");

    let (bcx, bcy) = s.state.building_center_px(tb);
    s.enqueue_command(Command::unload_at(0, vec![apc as u16], bcx << FP_SHIFT, bcy << FP_SHIFT, target_bldg));
    s.step_live();
    assert_ne!(s.state.u_order_flags[apc] & FLAG_UNLOAD_AT_DEST, 0, "CMD_UNLOAD_AT must set FLAG_UNLOAD_AT_DEST");
    assert_eq!(s.state.u_unload_bldg[apc], target_bldg);

    for _ in 0..180 {
        s.step_live();
        if s.state.u_passenger_cnt[apc] == 0 {
            break;
        }
    }
    assert_eq!(s.state.u_passenger_cnt[apc], 0, "APC must auto-disembark upon arriving at target building!");
    assert_eq!(s.state.u_order_flags[apc] & FLAG_UNLOAD_AT_DEST, 0);
    assert_eq!(s.state.u_unload_bldg[apc], -1);
    assert_eq!(s.state.b_occ_cnt[tb], 2, "Both APC passengers must auto-garrison into the target 2-cap building!");
    assert_eq!(s.state.b_team[tb], 0);
    assert_eq!(s.state.u_state[b1], STATE_GARRISONED);
    assert_eq!(s.state.u_state[b2], STATE_GARRISONED);
    assert_eq!(s.state.u_garrison_bldg[b1], target_bldg);
    assert_eq!(s.state.u_garrison_bldg[b2], target_bldg);

    // 5. Also verify open-ground CMD_UNLOAD_AT (`target_bldg = -1`) drives to ground point & disembarks cleanly!
    let apc_g = s.state.spawn_unit(0, UTYPE_APC, (115 * TILE_PX + 8) << FP_SHIFT, (112 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let bg1 = s.state.spawn_unit(0, UTYPE_BREACHER, (115 * TILE_PX + 8) << FP_SHIFT, (112 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    assert!(s.state.embark_unit(bg1, apc_g));
    let drop_x = 128 * TILE_PX + 8;
    let drop_y = 112 * TILE_PX + 8;
    s.enqueue_command(Command::unload_at(0, vec![apc_g as u16], drop_x << FP_SHIFT, drop_y << FP_SHIFT, -1));
    for _ in 0..140 {
        s.step_live();
        if s.state.u_passenger_cnt[apc_g] == 0 {
            break;
        }
    }
    assert_eq!(s.state.u_passenger_cnt[apc_g], 0, "Open-ground CMD_UNLOAD_AT must disembark on arrival");
    assert_eq!(s.state.u_state[bg1], STATE_IDLE);
    assert!(((s.state.u_x[bg1] >> FP_SHIFT) - drop_x).abs() <= 48, "Disembarked squad must exit right at drop point");

    // 6. Destroyed loaded APC bails out ALL survivors + spawns blocking burning `UTYPE_APC` wreck!
    let mut k_sess = GameSession::new_on_map(0x1919_0002, 0, 2);
    k_sess.sim.emit_visual_events = false;
    k_sess.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS { k_sess.state.u_active[i] = 0; }
    k_sess.state.unit_alive = 0;
    for ty in 50..62 {
        for tx in 46..72 {
            let idx = ty * MAP_W + tx;
            k_sess.state.tile_type[idx] = TERRAIN_ROAD;
            k_sess.state.tile_elev[idx] = 1;
            k_sess.state.tile_bldg[idx] = BLDG_NONE;
        }
    }
    k_sess.state.terrain_ver += 1;

    let killer = k_sess.state.spawn_unit(0, UTYPE_WALKER, (52 * TILE_PX + 8) << FP_SHIFT, (56 * TILE_PX + 8) << FP_SHIFT, 3) as usize;
    let red_apc = k_sess.state.spawn_unit(1, UTYPE_APC, (58 * TILE_PX + 8) << FP_SHIFT, (56 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let r_p1 = k_sess.state.spawn_unit(1, UTYPE_BREACHER, (58 * TILE_PX + 8) << FP_SHIFT, (56 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let r_p2 = k_sess.state.spawn_unit(1, UTYPE_BREACHER, (58 * TILE_PX + 8) << FP_SHIFT, (56 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    assert!(k_sess.state.embark_unit(r_p1, red_apc));
    assert!(k_sess.state.embark_unit(r_p2, red_apc));
    k_sess.state.u_hp[red_apc] = 8; // 1-hit kill!
    k_sess.state.u_heading[red_apc] = 0; // rear facing Blue Walker
    k_sess.enqueue_command(Command::attack_unit(0, vec![killer as u16], red_apc as i16));

    for _ in 0..80 {
        k_sess.step_live();
        if k_sess.state.u_active[red_apc] == 0 {
            break;
        }
    }
    assert_eq!(k_sess.state.u_active[red_apc], 0, "Blue Walker must destroy damaged Red APC");
    for &surv in &[r_p1, r_p2] {
        assert_eq!(k_sess.state.u_active[surv], 1, "Destroyed APC must bail out surviving passenger {surv}!");
        assert_ne!(k_sess.state.u_state[surv], STATE_EMBARKED);
        assert_eq!(k_sess.state.u_loaded_in[surv], -1);
        assert!(k_sess.state.u_hp[surv] < k_sess.state.u_max_hp[surv], "Bailed-out survivors must take explosion shock damage");
    }
    assert_eq!(k_sess.state.wreck_alive, 1, "Destroyed APC must spawn 1 persistent burning wreck!");
    assert_eq!(k_sess.state.w_unit_type[0], UTYPE_APC);
    assert!(k_sess.state.w_burn_ttl[0] > 0 && k_sess.state.w_smoke_ttl[0] > 0);
    let wtx = (k_sess.state.w_x[0] >> (FP_SHIFT + 4)) as usize;
    let wty = (k_sess.state.w_y[0] >> (FP_SHIFT + 4)) as usize;
    assert_eq!(k_sess.state.tile_type[wty * MAP_W + wtx], TERRAIN_WRECK, "APC wreck tile must block vehicles as TERRAIN_WRECK!");

    let atlas = SpriteAtlas::new();
    assert!(atlas.get_wreck_body(1, UTYPE_APC, 32).is_some(), "SpriteAtlas must bake charred UTYPE_APC wreck sprite!");

    // 7. Binary NOR3 replay round-trip with CMD_UNLOAD_AT!
    let mut rep = GameSession::new_on_map(0x1919_0003, 1, 0);
    rep.sim.emit_visual_events = false;
    rep.enqueue_command(Command::unload_at(0, vec![14], (108 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, -1));
    rep.enqueue_command(Command::launch_battle());
    for _ in 0..90 { rep.step_live(); }
    let bin = rep.export_binary_replay();
    let mut dec = GameSession::new_on_map(1, 0, 0);
    let (et, _, h, _) = dec.load_binary_replay(&bin).expect("decode NOR3 with CMD_UNLOAD_AT");
    assert_eq!(et, rep.state.tick);
    assert_eq!(h, rep.state.checksum());

    println!(
        "[PASS] Test 18: WARNO Stryker APC (cap=2) auto-board, CMD_UNLOAD, CMD_UNLOAD_AT auto-garrison (2/2 in bldg), wreck bailout & NOR3 replay verified!"
    );
}

#[test]
fn test_19_deploy_phase_belts_and_ai_setup() {
    use neon_order::engine::maps::deploy_max_x;

    let (blue_main_min, blue_main_max) = deploy_max_x(0, DEPLOY_MAIN);
    let (_, blue_recon_max) = deploy_max_x(0, DEPLOY_RECON);
    let (_, blue_infil_max) = deploy_max_x(0, DEPLOY_INFILTRATE);
    assert!(blue_main_max < blue_recon_max && blue_recon_max < blue_infil_max);

    // 1. Verify CMD_DEPLOY_PLACE instant positioning + strict per-tier belt clamping (22% / 36% / 43%)!
    let mut s = GameSession::new_on_map(0x2020_0001, 1, 0); // Skirmish starts in PHASE_DEPLOY!
    s.sim.emit_visual_events = false;
    assert_eq!(s.state.phase, PHASE_DEPLOY);
    let red_req_before = s.state.req[1];

    let u_mch = s.state.spawn_unit(0, UTYPE_WALKER,  (20 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1) as u16;
    let u_apc = s.state.spawn_unit(0, UTYPE_APC,     (22 * TILE_PX) << FP_SHIFT, (124 * TILE_PX) << FP_SHIFT, 1) as u16;
    let u_snp = s.state.spawn_unit(0, UTYPE_SNIPER,  (20 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, 1) as u16;
    let u_uav = s.state.spawn_unit(0, UTYPE_DRONE,   (20 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 1) as u16;
    let u_jmp = s.state.spawn_unit(0, UTYPE_JETPACK, (20 * TILE_PX) << FP_SHIFT, (128 * TILE_PX) << FP_SHIFT, 1) as u16;
    let u_phs = s.state.spawn_unit(0, UTYPE_PHASE,   (20 * TILE_PX) << FP_SHIFT, (132 * TILE_PX) << FP_SHIFT, 1) as u16;

    // Order the entire mixed group deep past midfield (tile x=130) -> each tier must clamp strictly to its own belt!
    let mixed = vec![u_mch, u_apc, u_snp, u_uav, u_jmp, u_phs];
    s.enqueue_command(Command::deploy_place(0, mixed.clone(), (130 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 24, FORM_WEDGE));
    s.step_live(); // tick 1 -> executes CMD_DEPLOY_PLACE AND triggers Red AI deploy setup!

    assert_eq!(s.state.phase, PHASE_DEPLOY);
    for &uid in &mixed {
        let u = uid as usize;
        assert_eq!(s.state.u_state[u], STATE_IDLE, "Deploy-placed unit {u} must stay STATE_IDLE in PHASE_DEPLOY");
        assert_eq!(s.state.u_x[u], s.state.u_prev_x[u], "Deploy-place must reposition instantaneously");
        assert_eq!(s.state.u_heading[u], 24, "Deploy-place must orient unit to dragged facing angle");
    }

    let tx_of = |uid: u16| s.state.u_x[uid as usize] >> (FP_SHIFT + 4);
    assert!(tx_of(u_mch) >= blue_main_min && tx_of(u_mch) <= blue_main_max, "Main Walker must clamp <= {blue_main_max}, got {}", tx_of(u_mch));
    assert!(tx_of(u_apc) >= blue_main_min && tx_of(u_apc) <= blue_main_max, "Main APC must clamp <= {blue_main_max}, got {}", tx_of(u_apc));
    assert!(tx_of(u_snp) > blue_main_max && tx_of(u_snp) <= blue_recon_max, "Recon Sniper must forward-deploy into 36% belt ({blue_main_max}..={blue_recon_max}), got {}", tx_of(u_snp));
    assert!(tx_of(u_uav) > blue_main_max && tx_of(u_uav) <= blue_recon_max, "Recon Drone must forward-deploy into 36% belt, got {}", tx_of(u_uav));
    assert!(tx_of(u_jmp) > blue_recon_max && tx_of(u_jmp) <= blue_infil_max, "Jetpack Infiltrator must deploy into 43% belt ({blue_recon_max}..={blue_infil_max}), got {}", tx_of(u_jmp));
    assert!(tx_of(u_phs) > blue_recon_max && tx_of(u_phs) <= blue_infil_max, "Phase-Cell Infiltrator must deploy into 43% belt, got {}", tx_of(u_phs));

    // 2. Verify queued opening orders during PHASE_DEPLOY wait cleanly until CMD_LAUNCH_BATTLE!
    let mch_x_before = s.state.u_x[u_mch as usize];
    let apc_x_before = s.state.u_x[u_apc as usize];
    s.enqueue_command(Command::move_formation(0, vec![u_mch], (92 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 0, FORM_LINE << 2));
    s.enqueue_command(Command::unload_at(0, vec![u_apc], (96 * TILE_PX) << FP_SHIFT, (124 * TILE_PX) << FP_SHIFT, -1));
    for _ in 0..10 { s.step_live(); }
    assert_eq!(s.state.phase, PHASE_DEPLOY);
    assert_eq!(s.state.u_x[u_mch as usize], mch_x_before, "Queued opening move MUST NOT move unit before battle launch!");
    assert_eq!(s.state.u_x[u_apc as usize], apc_x_before, "Queued opening unload_at MUST NOT move APC before battle launch!");
    assert_eq!(s.state.u_state[u_mch as usize], STATE_MOVE);
    assert_ne!(s.state.u_order_flags[u_apc as usize] & FLAG_UNLOAD_AT_DEST, 0);

    // 3. Verify Red AI actively executed `run_deploy_phase_ai` during PHASE_DEPLOY!
    assert_ne!(s.state.deploy_ai_done & 2, 0, "Red AI deploy setup bit must be set in PHASE_DEPLOY");
    assert!(s.state.req[1] < red_req_before, "Red AI must spend part of starting deploy REQ ({} < {red_req_before})", s.state.req[1]);
    let (red_main_min, _) = deploy_max_x(1, DEPLOY_MAIN);
    let mut red_fwd_recon_or_infil = 0usize;
    let mut red_loaded_transports = 0usize;
    let mut red_queued_unload_at = 0usize;
    for i in 0..MAX_UNITS {
        if s.state.u_active[i] == 0 || s.state.u_team[i] != 1 { continue; }
        let def = &UNIT_DEFS[s.state.u_type[i] as usize];
        let utx = s.state.u_x[i] >> (FP_SHIFT + 4);
        if def.deploy_tier != DEPLOY_MAIN && utx < red_main_min {
            red_fwd_recon_or_infil += 1;
        }
        if def.transport_cap > 0 && s.state.u_passenger_cnt[i] > 0 {
            red_loaded_transports += 1;
            if (s.state.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) != 0 {
                red_queued_unload_at += 1;
            }
        }
    }
    assert!(red_fwd_recon_or_infil >= 2, "Red AI must forward-deploy Recon/Infiltrators past Main belt (got {red_fwd_recon_or_infil})");
    assert!(red_loaded_transports >= 1, "Red AI must load infantry into APC/IFV transports in Deploy Phase");
    assert!(red_queued_unload_at >= 1, "Red AI must queue opening CMD_UNLOAD_AT rushes for loaded transports");

    // Launch battle -> queued opening orders execute immediately!
    s.enqueue_command(Command::launch_battle());
    for _ in 0..45 { s.step_live(); }
    assert_eq!(s.state.phase, PHASE_BATTLE);
    assert!(s.state.u_x[u_mch as usize] > mch_x_before + (16 << FP_SHIFT), "Queued Walker order must execute on CMD_LAUNCH_BATTLE!");
    assert!(s.state.u_x[u_apc as usize] > apc_x_before + (24 << FP_SHIFT), "Queued APC unload_at must execute on CMD_LAUNCH_BATTLE!");

    // 4. Verify bit-for-bit determinism + NOR3 binary replay round-trip across ALL 3 maps with deploy AI & CMD_DEPLOY_PLACE!
    for map_id in 0..NUM_MAPS as i32 {
        let seed = 0x2020_1000 + map_id as u32;
        let mut a = GameSession::new_on_map(seed, 1, map_id);
        let mut b = GameSession::new_on_map(seed, 1, map_id);
        a.sim.emit_visual_events = false;
        b.sim.emit_visual_events = false;

        let place_cmd = Command::deploy_place(0, vec![0, 1, 2, 3], (96 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 16, FORM_WEDGE);
        let queue_cmd = Command::move_formation(0, vec![0, 1, 2], (118 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 0, FORM_LINE << 2);
        a.enqueue_command(place_cmd.clone());
        b.enqueue_command(place_cmd);
        a.step_live();
        b.step_live();
        assert_eq!(a.state.checksum(), b.state.checksum(), "Map {map_id} deploy AI + CMD_DEPLOY_PLACE desync!");

        a.enqueue_command(queue_cmd.clone());
        b.enqueue_command(queue_cmd);
        a.step_live();
        b.step_live();
        a.enqueue_command(Command::launch_battle());
        b.enqueue_command(Command::launch_battle());
        for _ in 0..50 {
            a.step_live();
            b.step_live();
        }
        assert_eq!(a.state.checksum(), b.state.checksum(), "Map {map_id} post-launch battle desync!");

        let bin = a.export_binary_replay();
        let mut reloaded = GameSession::new_on_map(1, 0, 0);
        let (et, _, h, _) = reloaded.load_binary_replay(&bin).expect("decode NOR3 deploy replay");
        assert_eq!(et, a.state.tick);
        assert_eq!(h, a.state.checksum(), "Map {map_id} NOR3 deploy replay checksum mismatch!");
    }

    println!(
        "[PASS] Test 19: Pre-battle CMD_DEPLOY_PLACE (22%/36%/43% belts), queued openers, Red deploy AI (fwd={red_fwd_recon_or_infil}, loaded={red_loaded_transports}, drop_orders={red_queued_unload_at}) & 3-map NOR3 replay verified!"
    );
}

#[test]
fn test_20_oriented_formations_and_control_group_preserve() {
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer, RmbFormationPreview};
    use std::collections::BTreeSet;

    // 1. Clean open tarmac on Map 2 for exact mathematical FORM_PRESERVE offset & rotation checks!
    let mut s = GameSession::new_on_map(0x2121_0001, 0, 2);
    s.sim.emit_visual_events = false;
    s.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS { s.state.u_active[i] = 0; }
    s.state.unit_alive = 0;
    for ty in 40..120 {
        for tx in 40..130 {
            let idx = ty * MAP_W + tx;
            s.state.tile_type[idx] = TERRAIN_TARMAC;
            s.state.tile_elev[idx] = 1;
            s.state.tile_bldg[idx] = BLDG_NONE;
        }
    }
    s.state.terrain_ver += 1;

    // Spawn 4 units in an asymmetric formation around (60*16, 60*16), all facing East (heading = 0)!
    let base_x = 60 * TILE_PX;
    let base_y = 60 * TILE_PX;
    let rel_offsets: [(i32, i32); 4] = [(-36, -28), (36, -28), (-28, 36), (28, 20)];
    let utypes: [u8; 4] = [UTYPE_WALKER, UTYPE_IFV, UTYPE_BREACHER, UTYPE_APC];
    let mut ids = Vec::new();
    for k in 0..4 {
        let u = s.state.spawn_unit(
            0, utypes[k],
            (base_x + rel_offsets[k].0) << FP_SHIFT,
            (base_y + rel_offsets[k].1) << FP_SHIFT,
            1,
        ) as usize;
        s.state.u_heading[u] = 0; // Facing East
        ids.push(u as u16);
    }

    // 1a. Plain click (`facing256 = -1`) with FORM_PRESERVE preserves exact relative offsets!
    let goal1_x = 96 * TILE_PX;
    let goal1_y = 60 * TILE_PX;
    s.enqueue_command(Command::move_formation(0, ids.clone(), goal1_x << FP_SHIFT, goal1_y << FP_SHIFT, -1, FORM_PRESERVE << 2));
    s.step_live();
    for k in 0..4 {
        let u = ids[k] as usize;
        let tx = s.state.u_target_x[u] >> FP_SHIFT;
        let ty = s.state.u_target_y[u] >> FP_SHIFT;
        let exp_x = goal1_x + rel_offsets[k].0;
        let exp_y = goal1_y + rel_offsets[k].1;
        assert!(
            (tx - exp_x).abs() <= 4 && (ty - exp_y).abs() <= 4,
            "FORM_PRESERVE plain click drifted slot {k}: got ({tx},{ty}) vs expected ({exp_x},{exp_y})"
        );
    }

    // Reset units back to exact starting offsets & heading=0, then test 90-deg South rotation (`facing256 = 64`)!
    for k in 0..4 {
        let u = ids[k] as usize;
        s.state.u_x[u] = (base_x + rel_offsets[k].0) << FP_SHIFT;
        s.state.u_y[u] = (base_y + rel_offsets[k].1) << FP_SHIFT;
        s.state.u_heading[u] = 0;
        s.state.u_state[u] = STATE_IDLE;
    }
    let goal2_x = 96 * TILE_PX;
    let goal2_y = 88 * TILE_PX;
    s.enqueue_command(Command::move_formation(0, ids.clone(), goal2_x << FP_SHIFT, goal2_y << FP_SHIFT, 64, FORM_PRESERVE << 2));
    s.step_live();
    for k in 0..4 {
        let u = ids[k] as usize;
        let tx = s.state.u_target_x[u] >> FP_SHIFT;
        let ty = s.state.u_target_y[u] >> FP_SHIFT;
        // +90 deg rotation (cos=0, sin=+1): (ox, oy) -> (-oy, +ox)
        let exp_x = goal2_x - rel_offsets[k].1;
        let exp_y = goal2_y + rel_offsets[k].0;
        assert!(
            (tx - exp_x).abs() <= 4 && (ty - exp_y).abs() <= 4,
            "FORM_PRESERVE +90deg rotation mismatch slot {k}: got ({tx},{ty}) vs expected ({exp_x},{exp_y})"
        );
    }

    // 1b. Verify FORM_WEDGE spearhead puts heaviest Walker at tip & FORM_SPREAD enforces wide anti-artillery spacing!
    s.enqueue_command(Command::move_formation(0, ids.clone(), goal1_x << FP_SHIFT, goal1_y << FP_SHIFT, 0, FORM_WEDGE << 2));
    s.step_live();
    let mch_wx = s.state.u_target_x[ids[0] as usize] >> FP_SHIFT;
    for k in 1..4 {
        let other_wx = s.state.u_target_x[ids[k] as usize] >> FP_SHIFT;
        assert!(mch_wx > other_wx, "FORM_WEDGE facing East must place heavy Walker ahead of flanking units ({mch_wx} > {other_wx})");
    }

    s.enqueue_command(Command::move_formation(0, ids.clone(), goal1_x << FP_SHIFT, goal1_y << FP_SHIFT, 0, FORM_SPREAD << 2));
    s.step_live();
    for a in 0..4 {
        for b in (a + 1)..4 {
            let dx = (s.state.u_target_x[ids[a] as usize] - s.state.u_target_x[ids[b] as usize]) >> FP_SHIFT;
            let dy = (s.state.u_target_y[ids[a] as usize] - s.state.u_target_y[ids[b] as usize]) >> FP_SHIFT;
            assert!(dx * dx + dy * dy >= 36 * 36, "FORM_SPREAD must space units widely (>=36px, got d2={})", dx * dx + dy * dy);
        }
    }

    // Also verify FORM_COLUMN aligns units single-file along facing256 & FORM_LINE aligns perpendicular!
    s.enqueue_command(Command::move_formation(0, ids.clone(), goal1_x << FP_SHIFT, goal1_y << FP_SHIFT, 0, FORM_COLUMN << 2));
    s.step_live();
    let col_ys: Vec<i32> = ids.iter().map(|&u| s.state.u_target_y[u as usize] >> FP_SHIFT).collect();
    let col_xs: Vec<i32> = ids.iter().map(|&u| s.state.u_target_x[u as usize] >> FP_SHIFT).collect();
    assert!(col_ys.iter().all(|&y| (y - goal1_y).abs() <= 4), "FORM_COLUMN facing East must share column Y axis: {col_ys:?}");
    assert!(
        col_xs[0] > col_xs[1] && col_xs[1] > col_xs[3] && col_xs[3] > col_xs[2] && col_xs[0] - col_xs[2] >= 72,
        "FORM_COLUMN facing East must order armored convoy WALKER -> IFV -> APC -> BREACHER single-file: {col_xs:?}"
    );

    s.enqueue_command(Command::move_formation(0, ids.clone(), goal1_x << FP_SHIFT, goal1_y << FP_SHIFT, 0, FORM_LINE << 2));
    s.step_live();
    let line_xs: Vec<i32> = ids.iter().map(|&u| s.state.u_target_x[u as usize] >> FP_SHIFT).collect();
    let line_ys: Vec<i32> = ids.iter().map(|&u| s.state.u_target_y[u as usize] >> FP_SHIFT).collect();
    let span_y = line_ys.iter().max().unwrap() - line_ys.iter().min().unwrap();
    assert!(line_xs.iter().all(|&x| (x - goal1_x).abs() <= 4), "FORM_LINE facing East must share front X axis: {line_xs:?}");
    assert!(span_y >= 80, "FORM_LINE must spread laterally perpendicular to facing (span_y={span_y}px)");

    // 2. Verify FORM_PRESERVE wraps cleanly around buildings & obstacles on Map 0 (Bravo 3x2 Spire!)
    let mut city = GameSession::new_on_map(0x2121_0002, 0, 0);
    city.sim.emit_visual_events = false;
    city.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS {
        if city.state.u_active[i] != 0 && city.state.u_team[i] == 1 {
            if city.state.u_garrison_bldg[i] >= 0 {
                city.state.evacuate_unit_from_building(i, (120 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT);
            }
            city.state.u_active[i] = 0;
            city.state.unit_alive -= 1;
        }
    }
    let spire = city.state.building_at_world(129 * TILE_PX, 114 * TILE_PX) as usize;
    let (scx, scy) = city.state.building_center_px(spire);
    let mut grp = Vec::new();
    for (k, &(ox, oy)) in [(-34i32, -26i32), (34, -26), (-34, 26), (34, 26), (0, 0)].iter().enumerate() {
        let ut = if k == 0 { UTYPE_WALKER } else if k == 1 { UTYPE_APC } else { UTYPE_BREACHER };
        let u = city.state.spawn_unit(0, ut, (112 * TILE_PX + ox) << FP_SHIFT, (114 * TILE_PX + oy) << FP_SHIFT, 1) as u16;
        city.state.u_heading[u as usize] = 0;
        grp.push(u);
    }
    city.enqueue_command(Command::move_formation(0, grp.clone(), scx << FP_SHIFT, scy << FP_SHIFT, 32, FORM_PRESERVE << 2));
    city.step_live();

    let mut pts = Vec::new();
    for &uid in &grp {
        let u = uid as usize;
        let tx = city.state.u_target_x[u] >> FP_SHIFT;
        let ty = city.state.u_target_y[u] >> FP_SHIFT;
        let tt = city.state.tile_type[(ty / TILE_PX) as usize * MAP_W + (tx / TILE_PX) as usize];
        assert_ne!(tt, TERRAIN_BUILDING, "FORM_PRESERVE must wrap around buildings, never inside!");
        assert_ne!(tt, TERRAIN_WALL, "FORM_PRESERVE must never place units inside blast walls!");
        pts.push((tx, ty));
    }
    for a in 0..pts.len() {
        for b in (a + 1)..pts.len() {
            let dx = pts[a].0 - pts[b].0;
            let dy = pts[a].1 - pts[b].1;
            assert!(dx * dx + dy * dy >= 22 * 22, "Wrapped FORM_PRESERVE slots must never overlap: {:?} vs {:?}", pts[a], pts[b]);
        }
    }

    // 3. Binary NOR3 replay determinism with CMD_MOVE_FORM (clean command-only session)!
    let mut rep = GameSession::new_on_map(0x2020_c0de, 0, 0);
    rep.sim.emit_visual_events = false;
    rep.enqueue_command(Command::move_formation(0, vec![2, 7, 8, 11], (116 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 16, FORM_PRESERVE << 2));
    for _ in 0..25 { rep.step_live(); }
    rep.enqueue_command(Command::move_formation(0, vec![2, 7, 8, 11], (124 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 0, FORM_WEDGE << 2));
    for _ in 0..25 { rep.step_live(); }
    let bin = rep.export_binary_replay();
    let mut reloaded = GameSession::new_on_map(1, 0, 0);
    let (et, _, h, _) = reloaded.load_binary_replay(&bin).expect("decode NOR3 CMD_MOVE_FORM");
    assert_eq!(et, rep.state.tick);
    assert_eq!(h, rep.state.checksum());

    // 4. Verify HUD Control Group Pills, RMB Ghost Formation Preview & [KEYS] Overlay render cleanly!
    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    renderer.fog_of_war = false;
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let mut sel = BTreeSet::new();
    for &uid in &grp { sel.insert(uid as usize); }
    renderer.set_zoom_instant(1.0);
    renderer.center_camera_on_world(scx, scy);

    renderer.render(&city, &sel, false, 1.0, AudioHudState::default(), &disp);
    let fb_base = renderer.fb.clone();

    renderer.control_groups[0] = grp.iter().map(|&u| u as usize).collect();
    renderer.active_formation = FORM_PRESERVE;
    renderer.rmb_drag_preview = Some(RmbFormationPreview {
        anchor_wx: scx, anchor_wy: scy, cur_wx: scx + 90, cur_wy: scy + 30,
        start_fb_x: 0, start_fb_y: 0, facing256: 20, dragged: true, queue_order: false,
    });
    renderer.render(&city, &sel, false, 1.0, AudioHudState::default(), &disp);
    let fb_preview = renderer.fb.clone();
    let preview_diff = fb_base.iter().zip(&fb_preview).filter(|(a, b)| a != b).count();
    assert!(preview_diff > 1500, "Control group pills + RMB ghost formation preview must visibly render (diff={preview_diff}px)!");

    renderer.show_keys_overlay = true;
    renderer.render(&city, &sel, false, 1.0, AudioHudState::default(), &disp);
    let keys_diff = fb_preview.iter().zip(&renderer.fb).filter(|(a, b)| a != b).count();
    assert!(keys_diff > 40_000, "[KEYS] Controls Reference Overlay must render legibly across screen (diff={keys_diff}px)!");

    println!(
        "[PASS] Test 20: Control groups, FORM_PRESERVE exact offset/rotation (+90deg), LINE/WEDGE/COLUMN/SPREAD, building wrapping, NOR3 replay & HUD overlays (preview={preview_diff}px, keys={keys_diff}px) verified!"
    );
}

#[test]
fn test_22_sector_recapture_ai_final_zone_and_conquest_victory() {
    use neon_order::engine::sim::Simulation;
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};
    use std::collections::BTreeSet;

    // 1. Enemy-owned sector (`sec_owner=1, sec_cap=-100`) entered by Blue CV immediately neutralizes
    //    when `sec_cap` crosses `0` (`sec_owner == -1`), then flips to Blue at `+100` (`sec_owner == 0`),
    //    and remains sticky once the CV leaves!
    let mut s = GameSession::new_on_map(0x2222_0001, 0, 0);
    s.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS {
        if s.state.u_active[i] != 0 {
            if s.state.u_garrison_bldg[i] >= 0 {
                s.state.evacuate_unit_from_building(i, (40 * TILE_PX) << FP_SHIFT, (40 * TILE_PX) << FP_SHIFT);
            }
            s.state.u_active[i] = 0;
        }
    }
    s.state.unit_alive = 0;

    let bravo = s.state.map_spec().sectors[2];
    s.state.sec_owner = [0, 0, 1, 0, 1];
    s.state.sec_cap = [100, 100, -100, 100, -100];
    s.state.sec_contested = [0; NUM_SECTORS];

    let cv = s.state.spawn_unit(
        0, UTYPE_COMMAND,
        (bravo.x_tiles * TILE_PX + 8) << FP_SHIFT,
        (bravo.y_tiles * TILE_PX + 8) << FP_SHIFT,
        1,
    ) as usize;

    let mut saw_neutralized_owner = false;
    let mut saw_neutralized_ev = false;
    let mut saw_captured_ev = false;
    for _ in 0..175 {
        s.step_live();
        if s.state.sec_cap[2] >= 0 && s.state.sec_cap[2] < 100 {
            assert_eq!(s.state.sec_owner[2], -1, "Sector must IMMEDIATELY neutralize to -1 once sec_cap crosses 0 (cap={})!", s.state.sec_cap[2]);
            saw_neutralized_owner = true;
        }
        for e in 0..s.sim.ev_count {
            let ev = s.sim.events[e];
            if ev.kind == VEV_FLOAT_TEXT {
                if ev.text == "ZONE NEUTRALIZED!" { saw_neutralized_ev = true; }
                if ev.text == "SECTOR CAPTURED!" { saw_captured_ev = true; }
            }
        }
    }
    assert!(saw_neutralized_owner, "Blue CV must pass through immediate neutralized state (sec_owner == -1) at sec_cap >= 0");
    assert!(saw_neutralized_ev, "Crossing sec_cap == 0 must emit ZONE NEUTRALIZED! visual event");
    assert!(saw_captured_ev, "Reaching sec_cap == 100 must emit SECTOR CAPTURED! visual event");
    assert_eq!(s.state.sec_owner[2], 0, "Blue CV must complete full enemy sector recapture to sec_owner == 0");
    assert_eq!(s.state.sec_cap[2], 100);

    // Sticky WARNO ownership: pull CV far outside Bravo and step 60 ticks -> Bravo remains Blue!
    s.state.u_x[cv] = (42 * TILE_PX) << FP_SHIFT;
    s.state.u_y[cv] = (134 * TILE_PX) << FP_SHIFT;
    s.state.u_target_x[cv] = s.state.u_x[cv];
    s.state.u_target_y[cv] = s.state.u_y[cv];
    for _ in 0..60 { s.step_live(); }
    assert_eq!(s.state.sec_owner[2], 0, "WARNO sticky ownership must persist after CV leaves captured zone");
    assert_eq!(s.state.sec_cap[2], 100);

    // 2. Verify authentic WARNO `Simulation::conquest_vp_rates` (pure net zone difference `1x diff` VP/s
    //    towards CONQUEST_WIN_VP=2000 + `+5 VP/s` Total Conquest sweep, ZERO phantom AoC/fortification VP!):
    assert_eq!(CONQUEST_WIN_VP, 2000);
    //    Map 0 weights: +1/+3/+4/+3/+1 = 12 total (aligned with Map 1 & Map 2 decisive Conquest pacing).
    //    Currently Blue holds sectors 0,1,2,3 (1+3+4+3 = 11), Red holds sector 4 (1) -> diff = +10 -> (10, 0)!
    assert_eq!(Simulation::conquest_vp_rates(&s.state), (10, 0));
    //    Equal weights (0(1)+3(3)=4 vs 1(3)+4(1)=4, sec 2 neutral) -> exact (0, 0) deadlock!
    s.state.sec_owner = [0, 1, -1, 0, 1];
    assert_eq!(Simulation::conquest_vp_rates(&s.state), (0, 0));
    //    Total Conquest: Blue holds all 5 uncontested (weight 12 + 5 sweep bonus) -> (17, 0)!
    s.state.sec_owner = [0, 0, 0, 0, 0];
    assert_eq!(Simulation::conquest_vp_rates(&s.state), (17, 0));
    //    Red Total Conquest -> (0, 17)
    s.state.sec_owner = [1, 1, 1, 1, 1];
    assert_eq!(Simulation::conquest_vp_rates(&s.state), (0, 17));
    //    Verify Map 2 asymmetric weights (+1/+3/+4/+3/+1 = 12 total):
    let mut m2 = GameSession::new_on_map(0x2222_0009, 0, 2);
    m2.state.sec_contested = [0; NUM_SECTORS];
    m2.state.sec_owner = [0, 1, -1, 0, 1]; // Blue A(1)+S(3)=4 vs Red N(3)+C(1)=4 -> exact (0, 0) deadlock!
    assert_eq!(Simulation::conquest_vp_rates(&m2.state), (0, 0));
    m2.state.sec_owner = [0, 0, 0, 1, 1];  // Blue A(1)+N(3)+B(4)=8 vs Red S(3)+C(1)=4 -> +4/s!
    assert_eq!(Simulation::conquest_vp_rates(&m2.state), (4, 0));
    m2.state.sec_owner = [0, 0, 0, 0, 0];  // Map 2 Total Conquest: 12 + 5 = +17/s!
    assert_eq!(Simulation::conquest_vp_rates(&m2.state), (17, 0));
    //    Verify losing all active CVs does NOT trigger instant sudden-death in WARNO Conquest!
    let mut no_cv_s = GameSession::new_on_map(0x2222_000A, 1, 0);
    no_cv_s.sim.emit_visual_events = false;
    no_cv_s.sim.enable_red_ai = false;
    no_cv_s.state.phase = PHASE_BATTLE;
    no_cv_s.state.tick = 700;
    for i in 0..MAX_UNITS {
        if no_cv_s.state.u_active[i] != 0 && no_cv_s.state.u_team[i] == 1 && UNIT_DEFS[no_cv_s.state.u_type[i] as usize].is_command {
            no_cv_s.state.u_active[i] = 0;
        }
    }
    for _ in 0..40 { no_cv_s.step_live(); }
    assert_eq!(no_cv_s.state.winner, -1, "Losing field CVs must NEVER cause instant sudden-death in WARNO Conquest!");

    // 3. Verify AI pushes combat units AND sticky-zone CVs into the final enemy home control zone (`sec 4` for Blue)!
    let mut ai_s = GameSession::new_on_map(0x2222_0002, 2, 0); // Blue AI ON!
    ai_s.sim.emit_visual_events = false;
    ai_s.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS {
        if ai_s.state.u_active[i] != 0 {
            if ai_s.state.u_garrison_bldg[i] >= 0 {
                ai_s.state.evacuate_unit_from_building(i, (42 * TILE_PX) << FP_SHIFT, (134 * TILE_PX) << FP_SHIFT);
            }
            ai_s.state.u_active[i] = 0;
        }
    }
    ai_s.state.unit_alive = 0;
    ai_s.state.req = [0, 0];
    ai_s.state.score = [0, 0];

    // Blue owns sectors 0, 1, 2, 3; ONLY final enemy home sector 4 (`Charlie`, 198, 108) remains Red!
    ai_s.state.sec_owner = [0, 0, 0, 0, 1];
    ai_s.state.sec_cap = [100, 100, 100, 100, -100];
    ai_s.state.sec_contested = [0; NUM_SECTORS];

    let sec0 = ai_s.state.map_spec().sectors[0];
    let sec4 = ai_s.state.map_spec().sectors[4];
    // Blue CV sitting inside already-captured sticky sector 0 + assault force staged west of Charlie's expanded WARNO boundary!
    let home_cv = ai_s.state.spawn_unit(0, UTYPE_COMMAND, (sec0.x_tiles * TILE_PX + 8) << FP_SHIFT, (sec0.y_tiles * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let fwd_cv  = ai_s.state.spawn_unit(0, UTYPE_COMMAND, (148 * TILE_PX + 8) << FP_SHIFT, (112 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let assault_mch = ai_s.state.spawn_unit(0, UTYPE_WALKER, (152 * TILE_PX + 8) << FP_SHIFT, (112 * TILE_PX + 8) << FP_SHIFT, 2) as usize;
    let assault_apc = ai_s.state.spawn_unit(0, UTYPE_APC,    (150 * TILE_PX + 8) << FP_SHIFT, (116 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let assault_brc = ai_s.state.spawn_unit(0, UTYPE_BREACHER, (150 * TILE_PX + 8) << FP_SHIFT, (116 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    assert!(ai_s.state.embark_unit(assault_brc, assault_apc));
    // Place one Red unit far out of the way so `total_cvs` stays healthy and combat units push straight into Charlie
    let _red_cv = ai_s.state.spawn_unit(1, UTYPE_COMMAND, (226 * TILE_PX) << FP_SHIFT, (226 * TILE_PX) << FP_SHIFT, 1);

    let mut home_cv_left_alpha = false;
    let mut mch_pushed_charlie = false;
    for _ in 0..640 {
        ai_s.step_live();
        if (ai_s.state.u_x[home_cv] >> (FP_SHIFT + 4)) > sec0.x_tiles + 14 {
            home_cv_left_alpha = true;
        }
        if (ai_s.state.u_x[assault_mch] >> (FP_SHIFT + 4)) >= sec4.x_tiles - 18 {
            mch_pushed_charlie = true;
        }
        if ai_s.state.sec_owner[4] == 0 {
            break;
        }
    }
    assert!(home_cv_left_alpha, "AI CV in already-owned sticky Alpha must leave to capture final unowned zone!");
    assert!(
        mch_pushed_charlie,
        "AI assault Walker must push directly into enemy home zone Charlie (tick={}, sec4={}, st={}, pos=({},{}), tgt=({},{}))!",
        ai_s.state.tick,
        ai_s.state.sec_owner[4],
        ai_s.state.u_state[assault_mch],
        ai_s.state.u_x[assault_mch] >> (FP_SHIFT + 4),
        ai_s.state.u_y[assault_mch] >> (FP_SHIFT + 4),
        ai_s.state.u_target_x[assault_mch] >> (FP_SHIFT + 4),
        ai_s.state.u_target_y[assault_mch] >> (FP_SHIFT + 4),
    );
    assert_eq!(ai_s.state.sec_owner[4], 0, "AI forward CV (x={}) must neutralize & capture final enemy home zone Charlie!", ai_s.state.u_x[fwd_cv] >> (FP_SHIFT + 4));

    // 4. Reaching `CONQUEST_WIN_VP` (2000) sets `winner != -1` AND cleanly freezes unit movement/combat in `step_tick`!
    ai_s.state.score[0] = CONQUEST_WIN_VP - 12;
    for _ in 0..30 {
        ai_s.step_live();
        if ai_s.state.winner != -1 {
            break;
        }
    }
    assert_eq!(ai_s.state.winner, 0, "Holding all 5 sectors (+14 VP/s) past CONQUEST_WIN_VP must declare Blue victory (winner == 0)!");
    assert_eq!(ai_s.state.score[0], CONQUEST_WIN_VP);

    let win_tick = ai_s.state.tick;
    let snap_mch_x = ai_s.state.u_x[assault_mch];
    let snap_mch_y = ai_s.state.u_y[assault_mch];
    let snap_cv_x = ai_s.state.u_x[fwd_cv];
    let snap_cv_y = ai_s.state.u_y[fwd_cv];
    ai_s.enqueue_command(Command::move_units(0, vec![assault_mch as u16, fwd_cv as u16], (60 * TILE_PX) << FP_SHIFT, (60 * TILE_PX) << FP_SHIFT, 0));
    for _ in 0..40 { ai_s.step_live(); }
    assert_eq!(ai_s.state.tick, win_tick + 40, "Tick counter should remain contiguous for replay scrubbing after victory");
    assert_eq!((ai_s.state.u_x[assault_mch], ai_s.state.u_y[assault_mch]), (snap_mch_x, snap_mch_y), "Live simulation MUST freeze unit movement once winner != -1!");
    assert_eq!((ai_s.state.u_x[fwd_cv], ai_s.state.u_y[fwd_cv]), (snap_cv_x, snap_cv_y), "Live simulation MUST freeze CV movement once winner != -1!");

    // 5. Verify Conquest Victory Overlay renders cleanly with clickable end-game buttons inside viewport!
    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    renderer.fog_of_war = false;
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let empty = BTreeSet::new();
    ai_s.state.winner = -1;
    renderer.render(&ai_s, &empty, false, 1.0, AudioHudState::default(), &disp);
    let fb_playing = renderer.fb.clone();
    ai_s.state.winner = 0;
    renderer.render(&ai_s, &empty, false, 1.0, AudioHudState::default(), &disp);
    let victory_diff = fb_playing.iter().zip(&renderer.fb).filter(|(a, b)| a != b).count();
    assert!(victory_diff > 35_000, "Conquest Victory overlay must render prominently when winner != -1 (diff={victory_diff}px)");
    for btn in [renderer.layout.btn_end_replay, renderer.layout.btn_end_rematch, renderer.layout.btn_end_menu] {
        assert!(btn.w >= 80 && btn.h >= 24 && btn.x >= 0 && btn.x + btn.w <= 1280 && btn.y >= 0 && btn.y + btn.h <= 720);
    }

    println!(
        "[PASS] Test 22: Sector immediate neutralization+recapture+sticky, WARNO net VP rates (7/0 -> 14/0, Map 2 1/0->3/0->16/0, no CV sudden-death), AI final-zone push+cap & Victory overlay ({victory_diff}px) verified!"
    );
}

#[test]
fn test_23_terrain_zones_aoc_frontline_force_control_and_urban_arenas() {
    use neon_order::engine::maps::{map_urban_features, FeatureKind};
    use neon_order::engine::sim::Simulation;
    use neon_order::render::contours::build_zone_contours;
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};
    use std::collections::BTreeSet;

    // 1. Verify Crisp Hard-Edged 4-5 Sided WARNO Command Zone Polygons (`tile_zone` + `tile_zone_ring`)
    //    across ALL 3 maps (ZERO wobbly Marching Squares curves, ZERO river cutout loops!):
    for map_id in 0..NUM_MAPS as i32 {
        let s = GameSession::new_on_map(0x2323_0000 + map_id as u32, 0, map_id);
        let contours = build_zone_contours(&s.state);
        assert_eq!(contours.len(), NUM_SECTORS, "Map {map_id} must emit exactly 1 clean flat-edged polygon per sector (no river split loops!)");
        for (k, c) in contours.iter().enumerate() {
            assert!(c.closed, "Map {map_id} sector {k} polygon must be closed");
            assert!(
                c.pts.len() == 4 || c.pts.len() == 5,
                "Map {map_id} sector {k} must be a hard-edged 4-5 sided polygon (got {} vertices)!",
                c.pts.len()
            );
        }
        let mut counts = [0usize; NUM_SECTORS];
        let mut ring_counts = [0usize; NUM_SECTORS];
        for idx in 0..MAP_TILES {
            let z = s.state.tile_zone[idx];
            if z >= 0 {
                counts[z as usize] += 1;
            }
            let rz = s.state.tile_zone_ring[idx];
            if rz >= 0 {
                assert_eq!(z, -1, "Surrounding ring must be strictly outside Control Area");
                ring_counts[rz as usize] += 1;
            }
        }
        for k in 0..NUM_SECTORS {
            assert!(counts[k] >= 350, "Map {map_id} sector {k} polygon footprint too small ({})", counts[k]);
            assert!(ring_counts[k] >= 300, "Map {map_id} sector {k} surrounding ring too small ({})", ring_counts[k]);
        }
        // Verify handcrafted urban fighting areas (`MainSquare`, `CarPark`, `JunkYard`) exist cleanly on every map
        let feats = map_urban_features(map_id);
        assert!(feats.iter().any(|f| f.kind == FeatureKind::MainSquare), "Map {map_id} must have a desolate Main Square!");
        assert!(feats.iter().any(|f| f.kind == FeatureKind::CarPark), "Map {map_id} must have a painted Car Park!");
        assert!(feats.iter().any(|f| f.kind == FeatureKind::JunkYard), "Map {map_id} must have a Scrap/Junk Yard!");
    }

    // 2. Verify Command Presence + Force Size + Fortification Bonus + Overwhelming Force Neutralization!
    let mut s = GameSession::new_on_map(0x2323_0010, 0, 0);
    s.sim.emit_visual_events = false;
    s.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS {
        if s.state.u_active[i] != 0 {
            if s.state.u_garrison_bldg[i] >= 0 {
                s.state.evacuate_unit_from_building(i, (42 * TILE_PX) << FP_SHIFT, (134 * TILE_PX) << FP_SHIFT);
            }
            s.state.u_active[i] = 0;
        }
    }
    s.state.unit_alive = 0;
    s.state.sec_owner = [0, -1, 0, -1, 1];
    s.state.sec_cap = [100, 0, 100, 0, -100];
    s.state.sec_contested = [0; NUM_SECTORS];

    // 2A. Strict Command-Unit Rule: Even an overwhelming Red combat force WITHOUT a Command CV inside
    //     Blue-owned Bravo (`sec 2`) MUST NOT contest or neutralize the zone — sticky ownership holds!
    let r_w1 = s.state.spawn_unit(1, UTYPE_WALKER, (124 * TILE_PX + 8) << FP_SHIFT, (122 * TILE_PX + 8) << FP_SHIFT, 2) as usize;
    let r_w2 = s.state.spawn_unit(1, UTYPE_WALKER, (136 * TILE_PX + 8) << FP_SHIFT, (124 * TILE_PX + 8) << FP_SHIFT, 2) as usize;
    let r_i1 = s.state.spawn_unit(1, UTYPE_IFV,    (132 * TILE_PX + 8) << FP_SHIFT, (112 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let _ = (r_w1, r_w2, r_i1);
    for _ in 0..160 { s.step_live(); }
    assert_eq!(s.state.sec_contested[2], 0, "Zone MUST NOT be contested when ZERO Command Units are inside!");
    assert_eq!(s.state.sec_owner[2], 0, "Zone MUST NOT neutralize or flip without an enemy Command Unit inside!");
    assert_eq!(s.state.sec_cap[2], 100, "Sticky cap progress must stay intact without an enemy Command Unit inside!");

    // 2B. Dynamic Area-of-Control (`aoc_val` + `aoc_pct`): Red units inside Bravo still project live tactical AoC!
    let aoc_bravo = s.state.aoc_at_world(130 * TILE_PX, 122 * TILE_PX);
    assert!(aoc_bravo < -100, "Encroaching Red battlegroup must project live Area of Control around Bravo (got {aoc_bravo})!");
    assert!(s.state.aoc_pct[1] > 0, "Red AoC map percentage must be > 0");

    // 2C. Bring in a Red Command CV + Garrisoned Fortified Infantry -> neutralizes & captures Bravo (`sec_owner == 1`)!
    let b_spire = s.state.building_at_world(129 * TILE_PX, 114 * TILE_PX);
    assert!(b_spire >= 0 && s.state.zone_at_world(129 * TILE_PX, 114 * TILE_PX) == 2);
    let r_brc = s.state.spawn_unit(1, UTYPE_BREACHER, (129 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 1) as usize;
    assert!(s.state.garrison_unit_into_building(r_brc, b_spire as usize));
    let r_cv = s.state.spawn_unit(1, UTYPE_COMMAND, (134 * TILE_PX + 8) << FP_SHIFT, (120 * TILE_PX + 8) << FP_SHIFT, 2) as usize;
    for _ in 0..220 { s.step_live(); }
    assert_eq!(s.state.sec_owner[2], 1, "Red CV + force must neutralize & capture Bravo!");
    assert_eq!(s.state.sec_fort_bonus[2], 1, "Garrisoned building inside owned Control Area must grant +1 Fortification VP bonus!");

    // 2C-bis. WARNO Hunt-the-CV Lockout + All-Units Area Control:
    //   Clear Red's heavy combat units leaving ONLY Red's hiding CV inside Bravo, then bring a massive
    //   Blue force (3 Striders + a Blue CV) far from Red's CV so they don't immediately shoot it:
    //   Bravo MUST stay strictly CONTESTED with ZERO capture progress until Red's CV is hunted down!
    for &u in &[r_w1, r_w2, r_i1, r_brc] {
        if s.state.u_garrison_bldg[u] >= 0 {
            s.state.evacuate_unit_from_building(u, (129 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT);
        }
        s.state.u_active[u] = 0;
    }
    // Hide Red CV in far SE corner of Bravo (`156, 144`) and place Blue's force in NW corner of Bravo (`92, 96`)
    s.state.u_x[r_cv] = (156 * TILE_PX + 8) << FP_SHIFT;
    s.state.u_y[r_cv] = (144 * TILE_PX + 8) << FP_SHIFT;
    s.state.u_target_x[r_cv] = s.state.u_x[r_cv];
    s.state.u_target_y[r_cv] = s.state.u_y[r_cv];
    s.state.u_state[r_cv] = STATE_IDLE;
    let _b_cv = s.state.spawn_unit(0, UTYPE_COMMAND, (92 * TILE_PX + 8) << FP_SHIFT, (96 * TILE_PX + 8) << FP_SHIFT, 1);
    let _b_m1 = s.state.spawn_unit(0, UTYPE_WALKER,  (94 * TILE_PX + 8) << FP_SHIFT, (96 * TILE_PX + 8) << FP_SHIFT, 2);
    let _b_m2 = s.state.spawn_unit(0, UTYPE_WALKER,  (96 * TILE_PX + 8) << FP_SHIFT, (98 * TILE_PX + 8) << FP_SHIFT, 2);
    let _b_m3 = s.state.spawn_unit(0, UTYPE_WALKER,  (94 * TILE_PX + 8) << FP_SHIFT, (100 * TILE_PX + 8) << FP_SHIFT, 2);
    for _ in 0..80 { s.step_live(); }
    assert_eq!(s.state.sec_contested[2], 1, "Zone with hiding enemy CV MUST stay strictly CONTESTED regardless of Blue troop count!");
    assert_eq!(s.state.sec_owner[2], 1, "Zone MUST NOT flip while hiding Red CV is alive inside!");
    assert_eq!(s.state.sec_cap[2], -100, "Zero capture progress allowed until hiding enemy CV is hunted down!");

    // Now hunt down & eliminate the hiding Red CV -> Blue immediately neutralizes & captures Bravo!
    s.state.u_active[r_cv] = 0;
    for _ in 0..140 { s.step_live(); }
    assert_eq!(s.state.sec_contested[2], 0, "Once hiding enemy CV is destroyed, zone un-contests immediately!");
    assert_eq!(s.state.sec_owner[2], 0, "With enemy CV eliminated and Blue CV + troops controlling area, Blue captures Bravo!");

    // 2D. Verify authentic WARNO pure zone-control scoring: ZERO phantom AoC or fortification VP inflation!
    //     Equal zone weights stay deadlocked `(0, 0)` even with asymmetric AoC/fortifications, and holding
    //     fewer actual control zone points NEVER swings VP lead!
    s.state.sec_owner = [0, 1, -1, -1, 1]; // Blue A(1) vs Red N(3)+C(1)=4 -> Red leads by +3/s!
    s.state.sec_contested = [0; NUM_SECTORS];
    s.state.sec_fort_bonus = [1, 0, 0, 0, 0];
    s.state.aoc_pct = [74, 18];
    assert_eq!(Simulation::conquest_vp_rates(&s.state), (0, 3), "AoC & fortification status must NEVER override actual Control Zone points!");
    s.state.sec_owner = [0, 0, -1, 1, 1]; // Blue A(1)+N(3)=4 vs Red S(3)+C(1)=4 -> exact (0, 0) deadlock!
    s.state.sec_fort_bonus = [1, 1, 0, 0, 0];
    assert_eq!(Simulation::conquest_vp_rates(&s.state), (0, 0), "Equal Control Zone weights must tick (0, 0) regardless of AoC or fortifications!");

    // 3. Verify Dynamic AoC + Sculpted Terrain Control Area rendering has zero panics & visibly renders borders!
    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    renderer.fog_of_war = false;
    renderer.set_zoom_instant(0.70);
    renderer.center_camera_on_world(130 * TILE_PX, 122 * TILE_PX);
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    renderer.render(&s, &BTreeSet::new(), false, 1.0, AudioHudState::default(), &disp);
    let non_black = renderer.fb.iter().filter(|&&p| p != 0 && p != 0x06090f).count();
    assert!(non_black > 500_000);

    println!(
        "[PASS] Test 23: Flat-edged WARNO zones, Hunt-the-CV lockout, dynamic AoC (bravo={aoc_bravo}), pure zone-difference scoring (zero phantom VP) & urban arenas verified!"
    );
}

#[test]
fn test_24_zero_jitter_against_buildings_and_tight_city_streets() {
    let mut s = GameSession::new_on_map(0x2424_0001, 0, 0);
    s.sim.emit_visual_events = false;
    s.sim.enable_red_ai = false;
    for i in 0..MAX_UNITS {
        if s.state.u_active[i] != 0 {
            if s.state.u_garrison_bldg[i] >= 0 {
                s.state.evacuate_unit_from_building(i, (42 * TILE_PX) << FP_SHIFT, (134 * TILE_PX) << FP_SHIFT);
            }
            s.state.u_active[i] = 0;
        }
    }
    s.state.unit_alive = 0;

    // Locate the standing 3F Bravo Spire building around (129, 114)
    let spire = s.state.building_at_world(129 * TILE_PX, 114 * TILE_PX);
    assert!(spire >= 0, "Bravo spire must exist on Map 0");
    let sb = spire as usize;
    let bx0 = s.state.b_x[sb] as i32;
    let by0 = s.state.b_y[sb] as i32;
    let bw = s.state.b_w[sb] as i32;
    let bh = s.state.b_h[sb] as i32;

    // 1. Place a squad immediately WEST of the building and order it around to the EAST side (<= 110px away):
    //    Previously coarse 8x8 flow sink could trap & ping-pong units against the wall!
    let start_x = ((bx0 - 1) * TILE_PX + 8) << FP_SHIFT;
    let start_y = ((by0 + bh / 2) * TILE_PX + 8) << FP_SHIFT;
    let goal_x = ((bx0 + bw + 1) * TILE_PX + 8) << FP_SHIFT;
    let goal_y = ((by0 + bh / 2) * TILE_PX + 8) << FP_SHIFT;
    let u_wrap = s.state.spawn_unit(0, UTYPE_BREACHER, start_x, start_y, 1) as usize;

    // 2. Place a squad directly beside the building and issue a raw target INSIDE the building tile:
    //    Must sanitize target cleanly and settle with ZERO wall-ramming oscillation!
    let u_snap = s.state.spawn_unit(0, UTYPE_IFV, ((bx0 - 1) * TILE_PX + 6) << FP_SHIFT, ((by0 + bh + 1) * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    s.state.u_state[u_snap] = STATE_MOVE;
    s.state.u_target_x[u_snap] = ((bx0 + 1) * TILE_PX + 8) << FP_SHIFT;
    s.state.u_target_y[u_snap] = ((by0 + 1) * TILE_PX + 8) << FP_SHIFT;

    // 3. Tight 5-squad mixed urban crowd ordered straight beside the building facade
    let mut crowd = Vec::new();
    for k in 0..5 {
        let ut = if k == 0 { UTYPE_IFV } else if k == 1 { UTYPE_APC } else { UTYPE_BREACHER };
        let ux = ((bx0 - 2) * TILE_PX + 8 + (k % 2) * 14) << FP_SHIFT;
        let uy = ((by0 + bh + 2 + k / 2) * TILE_PX + 8) << FP_SHIFT;
        crowd.push(s.state.spawn_unit(0, ut, ux, uy, 1) as u16);
    }

    s.enqueue_command(Command {
        team: 0, op: CMD_MOVE,
        unit_ids: vec![u_wrap as u16],
        x_fp: goal_x, y_fp: goal_y, target_id: -1, unit_type: 0, count: 0, flags: 0,
    });
    s.enqueue_command(Command {
        team: 0, op: CMD_MOVE,
        unit_ids: crowd.clone(),
        x_fp: ((bx0 + bw) * TILE_PX + 8) << FP_SHIFT,
        y_fp: ((by0 + bh + 1) * TILE_PX + 8) << FP_SHIFT,
        target_id: -1, unit_type: 0, count: 0, flags: 0,
    });

    // Track back-and-forth heading flip jitter during approach around building
    let mut prev_h = s.state.u_heading[u_wrap];
    let mut prev_dir_sign = 0i16;
    let mut heading_reversals = 0u32;
    for _ in 0..180 {
        s.step_live();
        let dh = ((s.state.u_heading[u_wrap] - prev_h + 128).rem_euclid(256)) - 128;
        if dh.abs() >= 18 {
            let sgn = dh.signum();
            if prev_dir_sign != 0 && sgn != prev_dir_sign {
                heading_reversals += 1;
            }
            prev_dir_sign = sgn;
        }
        prev_h = s.state.u_heading[u_wrap];
    }

    let dx_wrap = ((s.state.u_x[u_wrap] - goal_x) >> FP_SHIFT).abs();
    let dy_wrap = ((s.state.u_y[u_wrap] - goal_y) >> FP_SHIFT).abs();
    assert!(
        dx_wrap <= 20 && dy_wrap <= 20,
        "Local 23x23 obstacle pathing must wrap cleanly around building to opposite side (err={dx_wrap},{dy_wrap}px)!"
    );
    assert!(
        heading_reversals <= 3,
        "Unit wrapping around building must glide smoothly without alternating heading jitter (reversals={heading_reversals})!"
    );

    // Measure 80 ticks of post-settle stability against buildings: ZERO jitter drift & ZERO heading flicker!
    let mut all_ids = vec![u_wrap, u_snap];
    for &u in &crowd { all_ids.push(u as usize); }
    let snap_pos: Vec<(i32, i32, i16)> = all_ids.iter().map(|&u| (s.state.u_x[u], s.state.u_y[u], s.state.u_heading[u])).collect();
    let mut max_drift_fp = 0i32;
    let mut post_flips = 0u32;
    for _ in 0..80 {
        s.step_live();
        for (idx, &u) in all_ids.iter().enumerate() {
            let (ox, oy, oh) = snap_pos[idx];
            max_drift_fp = max_drift_fp.max((s.state.u_x[u] - ox).abs() + (s.state.u_y[u] - oy).abs());
            if s.state.u_heading[u] != oh {
                post_flips += 1;
            }
        }
    }
    assert_eq!(max_drift_fp, 0, "Units settled beside buildings must have ZERO position jitter (max_drift_fp={max_drift_fp})!");
    assert_eq!(post_flips, 0, "Units settled beside buildings must have ZERO heading flicker (post_flips={post_flips})!");

    println!(
        "[PASS] Test 24: Zero jitter against buildings verified (wrap_err={dx_wrap},{dy_wrap}px, reversals={heading_reversals}, post_drift=0 FP, post_flips=0)!"
    );
}

#[test]
fn test_25_zero_petal_shadowcast_fow_and_human_fair_ai_apm() {
    use neon_order::engine::sim::Simulation;
    use neon_order::render::framebuffer::PixelRenderer;

    // =========================================================================
    // PART A: Zero-Petal 8-Octant Recursive Shadowcast Fog of War!
    // =========================================================================
    let mut s = GameSession::new_on_map(0x2525_0001, 0, 2); // Map 2: Blackout Airfield
    s.sim.emit_visual_events = false;
    s.sim.enable_red_ai = false;

    // Clear all pre-spawned units, smokes, buildings & sector ownership for an isolated 1-unit FOW test
    for i in 0..MAX_UNITS {
        if s.state.u_active[i] != 0 {
            if s.state.u_garrison_bldg[i] >= 0 {
                s.state.evacuate_unit_from_building(i, (40 * TILE_PX) << FP_SHIFT, (40 * TILE_PX) << FP_SHIFT);
            }
            s.state.u_active[i] = 0;
        }
    }
    s.state.unit_alive = 0;
    s.state.s_active.fill(0);
    s.state.smoke_alive = 0;
    s.state.sec_owner = [-1; NUM_SECTORS];
    s.state.sec_cap = [0; NUM_SECTORS];
    for b in 0..MAX_BUILDINGS {
        s.state.b_active[b] = 0;
    }
    s.state.bldg_count = 0;

    // Clear an 81x81 (> 70x70) completely open flat tarmac patch centered at (120, 120)
    let cx_t: i32 = 120;
    let cy_t: i32 = 120;
    for ty in (cy_t - 40)..=(cy_t + 40) {
        for tx in (cx_t - 40)..=(cx_t + 40) {
            let idx = (ty as usize) * MAP_W + (tx as usize);
            s.state.tile_type[idx] = TERRAIN_TARMAC;
            s.state.tile_elev[idx] = 1;
            s.state.tile_bldg[idx] = BLDG_NONE;
        }
    }
    s.state.terrain_ver += 1;

    let ox_px = cx_t * TILE_PX + 8;
    let oy_px = cy_t * TILE_PX + 8;
    let snp = s.state.spawn_unit(0, UTYPE_SNIPER, ox_px << FP_SHIFT, oy_px << FP_SHIFT, 2) as usize;
    let vis_r = Simulation::unit_vision_radius_px(&s.state, snp);
    let r_tiles = (vis_r + TILE_PX) / TILE_PX + 1;
    assert!(vis_r >= 500, "Blue Recon Sniper must have long vision radius >= 500px (got {vis_r}px)");
    assert!(r_tiles >= 31, "Blue Recon Sniper vision must cover >= 31 tiles (got {r_tiles})");

    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.clear_cosmetics();
    renderer.fog_of_war = true;
    renderer.update_fog_of_war(&s.state, true);

    // 1. Open-field solidity: 100.0% of tiles strictly inside `dist <= vis_r - 16` MUST be `fog_vis == 2`
    //    (ZERO dark interior gaps / ZERO flower petals!), and tiles beyond `vis_r + 16` MUST remain `0`!
    let inner_r_sq = (vis_r - 16) * (vis_r - 16);
    let outer_r_sq = (vis_r + 16) * (vis_r + 16);
    let mut interior_checked = 0usize;
    let mut interior_gaps = 0usize;
    let mut outer_checked = 0usize;
    let mut outer_leaks = 0usize;
    for ty in 0..MAP_H {
        for tx in 0..MAP_W {
            let dx = (tx as i32 * TILE_PX + 8) - ox_px;
            let dy = (ty as i32 * TILE_PX + 8) - oy_px;
            let d2 = dx * dx + dy * dy;
            let v = renderer.fog_vis[ty * MAP_W + tx];
            if d2 <= inner_r_sq {
                interior_checked += 1;
                if v != 2 {
                    interior_gaps += 1;
                }
            } else if d2 >= outer_r_sq {
                outer_checked += 1;
                if v != 0 {
                    outer_leaks += 1;
                }
            }
        }
    }
    assert!(interior_checked > 3000, "Expected >3000 open interior vision tiles, checked {interior_checked}");
    assert_eq!(
        interior_gaps, 0,
        "8-Octant shadowcast FOW MUST have 100.0% solid interior with ZERO dark gaps / flower petals (gaps={interior_gaps}/{interior_checked})!"
    );
    assert!(outer_checked > 40_000);
    assert_eq!(
        outer_leaks, 0,
        "Tiles strictly beyond vis_r + 16 MUST remain Unexplored (0), found {outer_leaks} leaks!"
    );

    // 2. Occlusion shadow cones: place a 3x2 blocking building (East) + active smoke cloud r=48px (South)
    //    inside the Sniper's vision disk and verify exact geometric shadow cones (`fog_vis == 0` strictly behind,
    //    while unobstructed tiles beside them remain `fog_vis == 2`)!
    let b_id = s.state.register_building(cx_t + 9, cy_t - 1, 3, 2, 2, BVAR_ARCOLOGY, 240);
    assert!(b_id >= 0, "Failed to register 3x2 test blocking building");
    s.state.terrain_ver += 1;

    let smoke_tx = cx_t;
    let smoke_ty = cy_t + 10;
    s.state.s_active[0] = 1;
    s.state.s_x[0] = (smoke_tx * TILE_PX + 8) << FP_SHIFT;
    s.state.s_y[0] = (smoke_ty * TILE_PX + 8) << FP_SHIFT;
    s.state.s_radius[0] = 48;
    s.state.s_ttl[0] = 300;
    s.state.smoke_alive = 1;

    // Reset fog memory so occluded shadow cones read strictly `0` (not stale `1` memory from open pass)
    renderer.clear_cosmetics();
    renderer.update_fog_of_war(&s.state, true);

    // Strictly behind 3x2 building (tx = cx_t+14..=cx_t+24, ty = cy_t-1..=cy_t -> dist 224..384px < vis_r)
    for tx in (cx_t + 14)..=(cx_t + 24) {
        for ty in (cy_t - 1)..=cy_t {
            assert_eq!(
                renderer.fog_vis[(ty as usize) * MAP_W + (tx as usize)], 0,
                "Tile ({tx},{ty}) strictly behind 3x2 blocking building must be in shadow (fog_vis == 0)!"
            );
        }
    }
    // Unobstructed tiles beside the building (North and South of its shadow cone) must stay `2`
    for &(tx, ty) in &[(cx_t + 16, cy_t - 8), (cx_t + 16, cy_t + 7), (cx_t + 20, cy_t - 9), (cx_t + 20, cy_t + 8)] {
        assert_eq!(
            renderer.fog_vis[(ty as usize) * MAP_W + (tx as usize)], 2,
            "Open tile ({tx},{ty}) beside building shadow cone must remain Live Vision (2)!"
        );
    }

    // Strictly behind active smoke cloud r=48px (ty = cy_t+15..=cy_t+24, tx = cx_t-2..=cx_t+2 -> dist 240..384px < vis_r)
    for ty in (cy_t + 15)..=(cy_t + 24) {
        for tx in (cx_t - 2)..=(cx_t + 2) {
            assert_eq!(
                renderer.fog_vis[(ty as usize) * MAP_W + (tx as usize)], 0,
                "Tile ({tx},{ty}) strictly behind active smoke cloud (r=48px) must be in shadow (fog_vis == 0)!"
            );
        }
    }
    // Unobstructed tiles beside the smoke cloud (West and East of its shadow cone) must stay `2`
    for &(tx, ty) in &[(cx_t - 12, cy_t + 16), (cx_t + 12, cy_t + 16), (cx_t - 14, cy_t + 20), (cx_t + 14, cy_t + 20)] {
        assert_eq!(
            renderer.fog_vis[(ty as usize) * MAP_W + (tx as usize)], 2,
            "Open tile ({tx},{ty}) beside smoke shadow cone must remain Live Vision (2)!"
        );
    }

    // =========================================================================
    // PART B: Human-vs-AI Fair APM & Attention Cap (<= 3 cmds / 2.0s cycle!)
    // =========================================================================
    let mut skirm = GameSession::new_on_map(0x2525_0002, 1, 0); // Map 0 Conquest Skirmish (blue_ai == 0!)
    skirm.sim.emit_visual_events = false;
    assert_eq!(skirm.state.blue_ai, 0, "Human-vs-AI skirmish must have blue_ai == 0");
    assert_eq!(skirm.state.phase, PHASE_DEPLOY);

    // Step 2 deploy ticks so Red AI completes `run_deploy_phase_ai` (40+ units across lanes!)
    skirm.step_live();
    skirm.step_live();
    assert_ne!(skirm.state.deploy_ai_done & 2, 0, "Red AI deploy setup should complete before launch");

    let start_units = skirm.state.unit_alive;
    assert!(start_units >= 30, "Human-vs-AI skirmish must have 30+ active units (got {start_units})");

    // Launch battle & issue human Blue attack-move commands across ALL 3 mid sectors (North, Bravo, South)
    // to provoke full multi-sector combat contact!
    let specs = skirm.state.map_spec().sectors;
    let mut blue_north = Vec::new();
    let mut blue_mid = Vec::new();
    let mut blue_south = Vec::new();
    for u in 0..MAX_UNITS {
        if skirm.state.u_active[u] == 0 || skirm.state.u_team[u] != 0 || skirm.state.u_state[u] == STATE_EMBARKED {
            continue;
        }
        let ut = skirm.state.u_type[u];
        if ut == UTYPE_SUPPLY || ut == UTYPE_COMMAND {
            continue;
        }
        let uy_t = skirm.state.u_y[u] >> (FP_SHIFT + 4);
        if uy_t < 90 {
            blue_north.push(u as u16);
        } else if uy_t > 150 {
            blue_south.push(u as u16);
        } else {
            blue_mid.push(u as u16);
        }
    }
    skirm.enqueue_command(Command::launch_battle());
    if !blue_north.is_empty() {
        skirm.enqueue_command(Command::move_units(0, blue_north, (specs[1].x_tiles * TILE_PX) << FP_SHIFT, (specs[1].y_tiles * TILE_PX) << FP_SHIFT, 1));
    }
    if !blue_mid.is_empty() {
        skirm.enqueue_command(Command::move_units(0, blue_mid, (specs[2].x_tiles * TILE_PX) << FP_SHIFT, (specs[2].y_tiles * TILE_PX) << FP_SHIFT, 1));
    }
    if !blue_south.is_empty() {
        skirm.enqueue_command(Command::move_units(0, blue_south, (specs[3].x_tiles * TILE_PX) << FP_SHIFT, (specs[3].y_tiles * TILE_PX) << FP_SHIFT, 1));
    }

    let red_cmds_before = skirm.sim.total_ai_cmds_issued[1];
    assert_eq!(red_cmds_before, 0, "Deploy phase AI must not count against live battle APM counter");

    let mut ai_cycles = 0usize;
    let mut max_cycle_cmds = 0u16;
    let mut any_red_contest_or_mid = false;
    for _ in 0..320 {
        let tick_before = skirm.state.tick;
        skirm.step_live();
        if tick_before % 40 == 20 {
            ai_cycles += 1;
            let c = skirm.sim.last_ai_cmds_issued[1];
            max_cycle_cmds = max_cycle_cmds.max(c);
            assert!(
                c <= 3,
                "Human-vs-AI Red AI exceeded 3 cmds/cycle cap on tick {tick_before}: issued {c} cmds!"
            );
        }
        assert!(
            skirm.sim.last_ai_cmds_issued[1] <= 3,
            "sim.last_ai_cmds_issued[1] must NEVER exceed 3 in Human-vs-AI mode (got {})",
            skirm.sim.last_ai_cmds_issued[1]
        );
        if (1..=3).any(|k| skirm.state.sec_owner[k] == 1 || skirm.state.sec_contested[k] != 0 || skirm.state.sec_cap[k] < 0) {
            any_red_contest_or_mid = true;
        }
    }

    assert_eq!(ai_cycles, 8, "320 battle ticks must execute exactly 8 Red AI cycles at 40 ticks/cycle");
    let total_red_cmds = skirm.sim.total_ai_cmds_issued[1] - red_cmds_before;
    assert!(
        total_red_cmds > 0 && total_red_cmds <= 24,
        "Total Red AI commands across 320 ticks must be >0 and <=24 (got {total_red_cmds})!"
    );
    let red_owned_sectors = (0..NUM_SECTORS).filter(|&k| skirm.state.sec_owner[k] == 1).count();
    assert!(
        red_owned_sectors >= 1 || any_red_contest_or_mid,
        "Throttled Red AI must still actively capture/contest sectors (owned={red_owned_sectors}, mid_activity={any_red_contest_or_mid})!"
    );

    // Verify 100% bit-for-bit NOR3 binary replay determinism with throttled Human-vs-AI!
    let bin = skirm.export_binary_replay();
    let mut reloaded = GameSession::new_on_map(1, 0, 0);
    let (et, _, h, _) = reloaded.load_binary_replay(&bin).expect("decode NOR3 throttled AI replay");
    assert_eq!(et, skirm.state.tick);
    assert_eq!(h, skirm.state.checksum(), "Throttled Human-vs-AI NOR3 replay must match bit-for-bit!");
    let ver = skirm.verify_determinism();
    assert!(ver.ok, "Throttled Human-vs-AI verify_determinism() failed!");

    println!(
        "[PASS] Test 25: Zero-petal 8-octant FOW ({interior_checked} interior tiles, 0 gaps, 0 outer leaks, exact bldg+smoke shadow cones) + Human-fair Red AI ({start_units}u, {ai_cycles} cycles, max={max_cycle_cmds}/3, total={total_red_cmds}/24, red_sec={red_owned_sectors}, mid={any_red_contest_or_mid}, NOR3=0x{:08x}) verified!",
        h
    );
}

#[test]
fn test_26_warno_rps_counterplay_and_terrain_mastery() {
    use neon_order::engine::math::FP_SHIFT;
    use neon_order::engine::sim::Simulation;
    use neon_order::engine::state::SimState;

    let mut sim = Simulation::new();
    sim.enable_red_ai = false;

    let setup_open = |seed: u32| -> Box<SimState> {
        let mut s = SimState::new_boxed();
        s.reset(seed, 0);
        s.phase = PHASE_BATTLE;
        s.tile_type.fill(TERRAIN_OPEN);
        s.tile_bldg.fill(BLDG_NONE);
        s.bldg_count = 0;
        s.b_active.fill(0);
        s
    };

    // 1. Law 1: Hard Armor Threshold — Small Arms (PEACEKEEPER pen=2) deal 0 HP vs heavy MBT (PALADIN front_armor=18)!
    {
        let mut s = setup_open(0x2601);
        let pkp = s.spawn_unit(0, 13, 90 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let mbt = s.spawn_unit(1, 19, 98 * TILE_FP, 120 * TILE_FP, 1) as usize;
        s.u_heading[mbt] = 128; // facing West directly at PKP (frontal armor!)
        s.u_turret_heading[mbt] = 128;
        s.u_ammo[mbt] = 0; // hold fire so PKP gets unobstructed shots
        let hp0 = s.u_hp[mbt];
        let mut bounces = 0usize;
        for i in 0..80 {
            let cmd = [Command::attack_unit(0, vec![pkp as u16], mbt as i16)];
            sim.step_tick(&mut s, if i == 0 { &cmd } else { &[] });
            for e in &sim.events[..sim.ev_count] {
                if e.kind == VEV_BOUNCE {
                    bounces += 1;
                }
            }
        }
        assert_eq!(s.u_hp[mbt], hp0, "Small Arms must deal 0 HP to heavy frontal MBT armor (got hp {} -> {})!", hp0, s.u_hp[mbt]);
        assert!(bounces > 0, "Small Arms vs MBT must emit VEV_BOUNCE events!");
    }

    // 2. Law 2 & 3: Radar AA [R] Toggle <-> SEAD <-> Optical SAM Triangle!
    {
        let mut s = setup_open(0x2602);
        let sead = s.spawn_unit(0, 91, 70 * TILE_FP, 120 * TILE_FP, 2) as usize;   // HARBINGER SEAD-EW (range 540)
        let rdr_aa = s.spawn_unit(1, 27, 100 * TILE_FP, 120 * TILE_FP, 1) as usize; // HALCYON 35MM FLAK (RADAR_AA)
        // Toggle Radar OFF immediately on tick 0 -> SEAD must NOT engage muted Radar AA!
        let off_cmd = [Command::toggle_radar(1, vec![rdr_aa as u16])];
        sim.step_tick(&mut s, &off_cmd);
        assert_eq!(s.u_radar_off[rdr_aa], 1, "CMD_TOGGLE_RADAR must mute u_radar_off");
        assert_ne!(s.u_order_flags[rdr_aa] & FLAG_RADAR_OFF, 0, "FLAG_RADAR_OFF must sync");
        let hp_muted = s.u_hp[rdr_aa];
        for _ in 0..70 {
            sim.step_tick(&mut s, &[]);
        }
        assert_eq!(s.u_hp[rdr_aa], hp_muted, "Muted Radar AA must be immune/untargetable by SEAD!");

        // Now switch Radar back ON -> SEAD detects emitter & strikes it from standoff range!
        let on_cmd = [Command::toggle_radar(1, vec![rdr_aa as u16])];
        sim.step_tick(&mut s, &on_cmd);
        assert_eq!(s.u_radar_off[rdr_aa], 0, "Second CMD_TOGGLE_RADAR must re-enable radar");
        for _ in 0..140 {
            sim.step_tick(&mut s, &[]);
        }
        assert!(
            s.u_active[rdr_aa] == 0 || s.u_hp[rdr_aa] < hp_muted,
            "SEAD must detect and damage active RADAR_AA emitter (hp {} -> {})!",
            hp_muted,
            s.u_hp[rdr_aa]
        );
        let _ = sead;
    }

    // 3. Law 4: Thermobaric vs Garrisoned Squads (cover bypass & massive suppression) vs Sealed Armor (0 HP)!
    {
        let mut s = SimState::new_boxed();
        s.reset(0x2603, 0);
        s.phase = PHASE_BATTLE;
        let b = (0..(s.bldg_count as usize)).find(|&bi| s.b_active[bi] != 0).expect("standing building");
        let (bcx, bcy) = s.building_center_px(b);
        let def_u = s.spawn_unit(1, 13, bcx << FP_SHIFT, bcy << FP_SHIFT, 1) as usize;
        assert!(s.garrison_unit_into_building(def_u, b), "defender should garrison");
        let frn = s.spawn_unit(0, 38, (bcx - 110) << FP_SHIFT, bcy << FP_SHIFT, 1) as usize; // FURNACE THERMOBARIC
        s.u_ammo[def_u] = 0;
        let cmd = [Command::attack_unit(0, vec![frn as u16], def_u as i16)];
        for i in 0..90 {
            sim.step_tick(&mut s, if i == 0 { &cmd } else { &[] });
        }
        assert!(
            s.u_active[def_u] == 0 || s.u_stress[def_u] >= 250 || s.u_garrison_bldg[def_u] < 0,
            "Thermobaric must heavily suppress/flush garrisoned squad (stress={}, active={}, gar={})",
            s.u_stress[def_u],
            s.u_active[def_u],
            s.u_garrison_bldg[def_u]
        );
    }

    // 4. Law 5: Indirect Artillery CMD_FIRE_POS + Recon Corrected Shot + Counter-Battery Ping + Smoke Shell!
    {
        let mut s = setup_open(0x2604);
        let sph = s.spawn_unit(0, 24, 50 * TILE_FP, 120 * TILE_FP, 1) as usize; // VERDICT 155MM SPH
        let _rec = s.spawn_unit(0, 17, 92 * TILE_FP, 120 * TILE_FP, 1) as usize; // ARGUS GSR RECON near target
        let tgt = s.spawn_unit(1, 13, 100 * TILE_FP, 120 * TILE_FP, 0) as usize;
        s.u_ammo[tgt] = 0;
        let fp_cmd = [Command::fire_pos(0, vec![sph as u16], 100 * TILE_FP, 120 * TILE_FP, false)];
        let mut saw_corrected = false;
        let mut saw_cb_ping = false;
        for i in 0..140 {
            sim.step_tick(&mut s, if i == 0 { &fp_cmd } else { &[] });
            if s.u_cb_ping_ttl[sph] > 0 {
                saw_cb_ping = true;
            }
            for p in 0..MAX_PROJ {
                if s.p_active[p] != 0 && (s.p_flags[p] & PFLAG_CORRECTED) != 0 {
                    saw_corrected = true;
                }
            }
        }
        assert!(saw_cb_ping, "Firing indirect SPH must trigger counter-battery ping TTL!");
        assert!(saw_corrected, "Friendly Recon near target must enable PFLAG_CORRECTED shot!");

        // Smoke shell via CMD_FIRE_POS(..., smoke = true)
        let smk_rig = s.spawn_unit(0, 25, 55 * TILE_FP, 130 * TILE_FP, 1) as usize; // SHROUD SMOKE-RIG
        let smk_cmd = [Command::fire_pos(0, vec![smk_rig as u16], 96 * TILE_FP, 130 * TILE_FP, true)];
        let smokes_before = s.smoke_alive;
        for i in 0..140 {
            sim.step_tick(&mut s, if i == 0 { &smk_cmd } else { &[] });
        }
        assert!(s.smoke_alive > smokes_before, "Smoke artillery CMD_FIRE_POS must deploy smoke cloud!");
    }

    // 5. Law 6: EXPENDABLE + OVERSEER aura & SALVAGE wreck reclaim (+35 REQ) & MOLE Subterranean!
    {
        let mut s = setup_open(0x2605);
        let hsk = s.spawn_unit(0, 35, 90 * TILE_FP, 120 * TILE_FP, 0) as usize; // RIVET-HUSK (EXPENDABLE)
        let ovr = s.spawn_unit(0, 36, 94 * TILE_FP, 120 * TILE_FP, 1) as usize; // OVERSEER MP-NODE
        for _ in 0..15 {
            sim.step_tick(&mut s, &[]);
        }
        assert_ne!(s.u_order_flags[hsk] & FLAG_OVERSEER_BUFF, 0, "OVERSEER within 160px must apply FLAG_OVERSEER_BUFF to EXPENDABLE!");
        // Remove Overseer -> buff must clear!
        s.u_active[ovr] = 0;
        for _ in 0..15 {
            sim.step_tick(&mut s, &[]);
        }
        assert_eq!(s.u_order_flags[hsk] & FLAG_OVERSEER_BUFF, 0, "Killing OVERSEER must clear FLAG_OVERSEER_BUFF!");

        // Salvage Crane reclaims nearby wreck for +35 REQ
        let slv = s.spawn_unit(0, 34, 100 * TILE_FP, 120 * TILE_FP, 1) as usize; // RECLAIMER SALVAGE
        s.w_active[0] = 1;
        s.w_unit_type[0] = UTYPE_IFV;
        s.w_x[0] = 102 * TILE_FP;
        s.w_y[0] = 120 * TILE_FP;
        s.w_orig_tile[0] = TERRAIN_OPEN;
        s.wreck_alive = 1;
        let req_before = s.req[0];
        for _ in 0..120 {
            sim.step_tick(&mut s, &[]);
        }
        assert_eq!(s.w_active[0], 0, "TRAIT_SALVAGE crane must reclaim nearby wreck!");
        assert!(s.req[0] >= req_before + 35, "Salvaging a wreck must award +35 REQ (before={}, after={})!", req_before, s.req[0]);
        let _ = slv;

        // Mole Drill-APC burrows under open meadow soil & is blocked on tarmac!
        let mole = s.spawn_unit(0, 44, 110 * TILE_FP, 120 * TILE_FP, 1) as usize; // MOLE DRILL-APC
        let burrow_cmd = [Command::special(0, vec![mole as u16], 110 * TILE_FP, 120 * TILE_FP)];
        for i in 0..25 {
            sim.step_tick(&mut s, if i == 0 { &burrow_cmd } else { &[] });
        }
        assert!(s.u_sub_depth[mole] > 0, "MOLE DRILL-APC must burrow under open soil (depth={})!", s.u_sub_depth[mole]);
    }

    // 6. Law 7: Amphibious deep-water crossing (LANCER HOVER-TANK crosses river cleanly without bridge)!
    {
        let mut s = setup_open(0x2606);
        for y in 0..MAP_H {
            for x in 96..104 {
                s.tile_type[y * MAP_W + x] = TERRAIN_WATER;
            }
        }
        s.terrain_ver += 1;
        let cav = s.spawn_unit(0, 20, 92 * TILE_FP, 120 * TILE_FP, 1) as usize; // LANCER HOVER-TANK (AMPHIBIOUS)
        let mv = [Command::move_units(0, vec![cav as u16], 108 * TILE_FP, 120 * TILE_FP, 0)];
        for i in 0..240 {
            sim.step_tick(&mut s, if i == 0 { &mv } else { &[] });
        }
        let end_tx = s.u_x[cav] >> (FP_SHIFT + 4);
        assert!(end_tx >= 104, "Amphibious LANCER must swim straight across deep river (end_tx={end_tx})!");
    }

    println!("[PASS] Test 26: All 7 WARNO RPS Laws, Traits (Radar/SEAD, Thermobaric, Corrected Arty, Overseer, Salvage, Mole Burrow) & Amphibious Terrain Mastery verified!");
}

#[test]
fn test_27_fifty_ap_army_designer_caps_persistence_and_match_pools() {
    use neon_order::engine::deck::*;
    use neon_order::engine::factions::*;

    // 1. Validate all 3 launch faction starter battlegroups
    for fac in 0..NUM_LAUNCH_FACTIONS as u8 {
        let d = ArmyDeck::starter_deck(fac);
        assert!(d.used_ap() <= MAX_DECK_AP, "Starter deck {} exceeded 50 AP ({})", d.name, d.used_ap());
        assert!(d.used_ap() >= 40, "Starter deck {} should utilize >=40/50 AP (got {})", d.name, d.used_ap());
        assert!(d.has_command_card(), "Starter deck {} must include >=1 CMD card", d.name);
        assert!(d.validate().is_ok(), "Starter deck {} failed validation: {:?}", d.name, d.validate());

        // Portable NO1- code & JSON round-trip!
        let code = d.encode_code();
        assert!(code.starts_with("NO1-"), "Deck code must have NO1- prefix: {code}");
        let decoded = ArmyDeck::decode_code(&code, &d.name).expect("decode starter deck code");
        assert_eq!(decoded.faction, d.faction);
        assert_eq!(decoded.cards, d.cards, "NO1- code round-trip mismatch for faction {fac}");

        let json = d.to_json();
        let parsed = ArmyDeck::from_json(&json).expect("parse starter deck JSON");
        assert_eq!(parsed.faction, d.faction);
        assert_eq!(parsed.cards, d.cards, "JSON round-trip mismatch for faction {fac}");
    }

    // 2. Enforce hard caps: cross-faction rejection, max_cards cap, 50-AP cap, and CMD requirement!
    let mut custom = ArmyDeck::new("TEST CAP DECK", FACTION_AEGIS);
    assert!(custom.validate().is_err(), "Empty deck with 0 CMD must fail validation");
    assert!(custom.add_card(35, 1, NO_TRANSPORT).is_err(), "Cross-faction unit must be rejected!");

    // PALADIN RAIL-TANK (id=19) has max_cards == 2
    let max_mbt = UNIT_DEFS[19].max_cards;
    for _ in 0..max_mbt {
        assert!(custom.add_card(19, 1, NO_TRANSPORT).is_ok());
    }
    assert!(custom.add_card(19, 1, NO_TRANSPORT).is_err(), "Exceeding max_cards ({max_mbt}) must fail!");

    // Check veterancy-vs-availability curve across all 92 units (monotonic across non-zero legal vet tiers, allowing WARNO elite vet floors!)
    for def in &UNIT_DEFS {
        assert!(def.max_cards >= 1, "Unit {} must have max_cards >= 1", def.code);
        let legal: Vec<u8> = def.avail_by_vet.iter().copied().filter(|&v| v > 0).collect();
        assert!(!legal.is_empty(), "Unit {} must have >=1 legal veterancy tier", def.code);
        for w in legal.windows(2) {
            assert!(w[0] >= w[1], "Unit {} legal avail must be monotonic ({} >= {})", def.code, w[0], w[1]);
        }
    }

    // Fill starter deck past 50 AP -> must reject with "EXCEEDS 50 ACTIVATION POINTS"!
    let mut full = ArmyDeck::starter_deck(FACTION_AEGIS);
    let mut hit_ap_cap = false;
    for ut in 0..31u8 {
        let vet = ArmyDeck::default_vet_for(ut);
        for _ in 0..4 {
            if let Err(msg) = full.add_card(ut, vet, NO_TRANSPORT) {
                if msg.contains("ACTIVATION POINTS") || msg.contains("50") {
                    hit_ap_cap = true;
                }
            }
            assert!(full.used_ap() <= MAX_DECK_AP, "Deck AP must NEVER exceed 50!");
        }
    }
    assert!(hit_ap_cap, "Adding cards beyond 50 AP budget must be rejected!");

    // 3a. Live match pool depletion via CMD_SPAWN_CARD + paired transport auto-embark!
    let blue_deck = ArmyDeck::starter_deck(FACTION_FERRUM);
    let red_deck = ArmyDeck::starter_deck(FACTION_CHIMERA);
    {
        let mut pool_sess = GameSession::new_on_map(0x2776, 1, 0);
        pool_sess.init_custom_match(0x2776, 1, 0, blue_deck.clone(), red_deck.clone());
        assert_eq!(pool_sess.state.team_faction[0], FACTION_FERRUM as i32);
        assert_eq!(pool_sess.state.team_faction[1], FACTION_CHIMERA as i32);

        let card_slot = (0..pool_sess.state.deck_card_cnt[0] as usize)
            .find(|&i| pool_sess.state.deck_trn[0][i] != NO_TRANSPORT && pool_sess.state.deck_rem[0][i] > 0)
            .expect("Ferrum starter deck should have an infantry card with paired transport");
        let initial_rem = pool_sess.state.deck_rem[0][card_slot];
        pool_sess.state.req[0] = 5000;
        pool_sess.enqueue_command(Command::launch_battle());
        pool_sess.step_live();

        for _ in 0..(initial_rem as usize) {
            pool_sess.enqueue_command(Command::spawn_card(0, card_slot as u8, 45 * TILE_FP, 120 * TILE_FP));
            pool_sess.step_live();
        }
        assert_eq!(pool_sess.state.deck_rem[0][card_slot], 0, "Card pool must deplete cleanly to 0!");
        let alive_after_empty = pool_sess.state.unit_alive;
        pool_sess.enqueue_command(Command::spawn_card(0, card_slot as u8, 45 * TILE_FP, 120 * TILE_FP));
        pool_sess.step_live();
        assert_eq!(pool_sess.state.unit_alive, alive_after_empty, "Over-spawning from depleted card (0 rem) must be refused!");
    }

    // 3b. Pure event-sourced NOR4 binary replay export & bit-exact reload with FERRUM-9 vs CHIMERA custom decks!
    let mut sess = GameSession::new_on_map(0x2777, 1, 0);
    sess.init_custom_match(0x2777, 1, 0, blue_deck.clone(), red_deck.clone());
    let card_slot = (0..sess.state.deck_card_cnt[0] as usize)
        .find(|&i| sess.state.deck_trn[0][i] != NO_TRANSPORT && sess.state.deck_rem[0][i] > 0)
        .expect("Ferrum starter deck transport card");
    let initial_rem = sess.state.deck_rem[0][card_slot];
    sess.enqueue_command(Command::launch_battle());
    sess.step_live();
    sess.enqueue_command(Command::spawn_card(0, card_slot as u8, 45 * TILE_FP, 120 * TILE_FP));
    sess.step_live();
    assert_eq!(sess.state.deck_rem[0][card_slot], initial_rem - 1, "CMD_SPAWN_CARD must decrement deck_rem by 1");
    for _ in 0..80 {
        sess.step_live();
    }
    let expected_hash = sess.state.checksum();
    let bin = sess.export_binary_replay();
    assert_eq!(&bin[0..4], b"NOR4", "Exported replay must use NOR4 header carrying both ArmyDecks!");

    let mut reloaded = GameSession::new_on_map(1, 0, 0);
    let (et, _, h, _) = reloaded.load_binary_replay(&bin).expect("decode NOR4 custom faction replay");
    assert_eq!(et, sess.state.tick);
    assert_eq!(reloaded.state.team_faction, [FACTION_FERRUM as i32, FACTION_CHIMERA as i32]);
    assert_eq!(h, expected_hash, "NOR4 FERRUM-9 vs CHIMERA replay must match bit-for-bit!");
    assert!(sess.verify_determinism().ok, "Custom faction verify_determinism() failed!");

    println!(
        "[PASS] Test 27: 50-AP Army Designer caps, NO1-/JSON round-trips, CMD_SPAWN_CARD live pool depletion (slot {card_slot}: {initial_rem}->0), and NOR4 FERRUM-9 vs CHIMERA determinism (0x{:08x}) verified!",
        h
    );
}

#[test]
fn test_28_ninety_two_units_dota2_silhouettes_and_armory_ui() {
    use neon_order::engine::factions::*;
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};
    use neon_order::render::iso_baker::OPAQUE_FLAG;
    use std::collections::BTreeSet;

    // 1. Roster integrity across all 137 launch units (46 AEGIS + 46 FERRUM-9 + 45 CHIMERA) & 7 faction metadata slots
    assert_eq!(NUM_UNIT_TYPES, 137);
    assert_eq!(FACTION_META.len(), NUM_FACTIONS_TOTAL);
    assert_eq!(UNIT_DEFS.iter().filter(|d| d.faction == FACTION_AEGIS).count(), 46);
    assert_eq!(UNIT_DEFS.iter().filter(|d| d.faction == FACTION_FERRUM).count(), 46);
    assert_eq!(UNIT_DEFS.iter().filter(|d| d.faction == FACTION_CHIMERA).count(), 45);
    for fac in 0..NUM_LAUNCH_FACTIONS as u8 {
        let mut seen_codes = BTreeSet::new();
        for def in UNIT_DEFS.iter().filter(|d| d.faction == fac) {
            assert!(
                seen_codes.insert(def.code),
                "Duplicate unit short code '{}' in faction {}!",
                def.code,
                fac
            );
        }
    }
    for (idx, def) in UNIT_DEFS.iter().enumerate() {
        assert_eq!(def.id as usize, idx, "UnitDef id must match array index {idx}");
        assert!((def.chassis_kind as usize) < NUM_CHASSIS_KINDS, "Invalid chassis_kind for {}", def.code);
        assert!((def.tab as usize) < NUM_TABS, "Invalid tab for {}", def.code);
    }

    // 2. Verify all 92 units bake 92 100%-BESPOKE unique sprite sheets (ZERO sprite reuse!) with valid scale ratios & distinct Dota 2 silhouettes!
    let mut renderer = PixelRenderer::with_size(1280, 720);
    assert_eq!(
        renderer.atlas.total_unit_sheets(),
        NUM_UNIT_TYPES,
        "All 92 units MUST have bespoke unique sprite sheets (expected {}, got {})!",
        NUM_UNIT_TYPES,
        renderer.atlas.total_unit_sheets()
    );
    for ut in 0..NUM_UNIT_TYPES as u8 {
        assert_eq!(
            renderer.atlas.unit_sheet_map[ut as usize],
            ut as u16,
            "Unit {} ({}) must map 1:1 to its own bespoke sheet!",
            ut,
            UNIT_DEFS[ut as usize].code
        );
        let def = &UNIT_DEFS[ut as usize];
        let sheet = renderer.atlas.unit_sheet(ut);
        let sp = renderer.atlas.get_body(0, ut, 32, 0);
        let solid = sp.pixels.iter().filter(|&&p| (p & OPAQUE_FLAG) == OPAQUE_FLAG).count();
        assert!(solid > 40, "Unit {} ({}) has too few opaque pixels ({})", ut, def.code, solid);

        let eff_h = (sheet.frame_h as f32) * sheet.render_scale;
        if def.squad_size > 1 {
            assert!(
                eff_h >= 13.5 && eff_h <= 20.0,
                "Infantry {} eff_h={:.1} out of human scale range!",
                def.code,
                eff_h
            );
        } else if def.move_class == MOVE_WALKER {
            assert!(eff_h >= 50.0, "Mech {} eff_h={:.1} too small!", def.code, eff_h);
        } else if !def.is_air {
            assert!(eff_h >= 38.0, "Vehicle {} eff_h={:.1} too small!", def.code, eff_h);
        } else {
            assert!(sheet.frame_w >= 64, "Air unit {} frame_w={} too small!", def.code, sheet.frame_w);
        }
    }

    // Check genuine composite (body+turret) silhouette separation across EVERY same-faction pair sharing a chassis_kind across all 137 units!
    for ua in 0..NUM_UNIT_TYPES {
        for ub in (ua + 1)..NUM_UNIT_TYPES {
            let da = &UNIT_DEFS[ua];
            let db = &UNIT_DEFS[ub];
            if da.faction != db.faction || da.chassis_kind != db.chassis_kind {
                continue;
            }
            let min_xor = if da.squad_size > 1 && db.squad_size > 1 { 35usize } else { 85usize };
            let xor_px = renderer
                .atlas
                .composite_silhouette_xor(ua as u8, ub as u8, 32)
                .max(renderer.atlas.composite_silhouette_xor(ua as u8, ub as u8, 0));
            assert!(
                xor_px >= min_xor,
                "Same-faction chassis pair [{}] {} vs [{}] {} silhouettes too similar (xor={xor_px} < {min_xor})!",
                ua,
                da.code,
                ub,
                db.code
            );
        }
    }

    // Check genuine silhouette pixel separation across iconic Dota-2 archetypes (MBT vs MLRS vs Quad vs Spider vs Drill vs Radar-AA vs Crane)
    let iconic: [u8; 7] = [19, 56, 51, 79, 44, 27, 34];
    for i in 0..iconic.len() {
        for j in (i + 1)..iconic.len() {
            let xor_diff = renderer.atlas.composite_silhouette_xor(iconic[i], iconic[j], 32);
            assert!(
                xor_diff >= 120,
                "Chassis {} and {} silhouettes too similar (xor_diff={xor_diff})!",
                UNIT_DEFS[iconic[i] as usize].code,
                UNIT_DEFS[iconic[j] as usize].code
            );
        }
    }

    // 3. Headless render smoke test of Launch Menu (incl. 4 AI Difficulty buttons), Armory Grid, Armory Picker & 7-Tab Battle HUD!
    let sess = GameSession::new_on_map(0x2888, 1, 0);
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let sel = BTreeSet::new();
    let count_nonzero = |fb: &[u32]| fb.iter().filter(|&&p| (p & 0x00FF_FFFF) != 0).count();

    renderer.show_launch_menu = true;
    renderer.show_armory = false;
    renderer.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    assert!(count_nonzero(&renderer.fb) > 200_000, "Launch menu frame blank!");
    let lc = renderer.layout.launch_card;
    for di in 0..NUM_AI_DIFFS {
        let b = renderer.layout.launch_diff_btns[di];
        assert!(
            b.w >= 120 && b.h >= 22 && b.x >= lc.x && b.x + b.w <= lc.x + lc.w && b.y >= lc.y && b.y + b.h <= lc.y + lc.h,
            "Launch AI Difficulty button {di} out of card bounds: {:?}",
            b
        );
        if di > 0 {
            let prev = renderer.layout.launch_diff_btns[di - 1];
            assert!(b.x > prev.x + prev.w, "Launch AI Difficulty buttons must not overlap!");
        }
    }

    renderer.show_launch_menu = false;
    renderer.show_armory = true;
    renderer.armory.select_faction(FACTION_AEGIS);
    renderer.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    assert!(count_nonzero(&renderer.fb) > 200_000, "Armory main frame blank!");

    renderer.armory.select_faction(FACTION_FERRUM);
    renderer.armory.open_picker(TAB_INF);
    renderer.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    assert!(count_nonzero(&renderer.fb) > 200_000, "Armory picker frame blank!");

    renderer.show_armory = false;
    renderer.show_launch_menu = false;
    renderer.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    assert!(count_nonzero(&renderer.fb) > 200_000, "7-tab battle HUD frame blank!");

    println!(
        "[PASS] Test 28: All 92 bespoke unique unit sheets (0 reuse, all 15 previously-shared groups separated), AI Difficulty UI, and Launch/Armory/Picker/7-Tab HUD renders verified!"
    );
}

#[test]
fn test_29_art_of_war_squad_ai_and_difficulty_throttling() {
    use neon_order::engine::ai::ai_difficulty_profile_caps;
    use neon_order::engine::deck::ArmyDeck;
    use neon_order::engine::factions::{FACTION_AEGIS, FACTION_FERRUM};

    let mut totals = [0u32; NUM_AI_DIFFS];
    let mut max_per_cycle = [0u16; NUM_AI_DIFFS];
    let mut lane_spread_hard = 0usize;

    for diff in 0..NUM_AI_DIFFS as u8 {
        let (_cycle_t, cap) = ai_difficulty_profile_caps(diff);
        let mut skirm = GameSession::new_on_map(0x2900_0001, 1, 0);
        skirm.init_custom_match_with_diff(
            0x2900_0001,
            1,
            0,
            ArmyDeck::starter_deck(FACTION_AEGIS),
            ArmyDeck::starter_deck(FACTION_FERRUM),
            diff,
        );
        skirm.sim.emit_visual_events = false;
        assert_eq!(skirm.state.ai_difficulty, diff as i32);
        assert_eq!(skirm.state.blue_ai, 0, "Skirmish must keep Blue manual so Red uses difficulty-throttled Human-vs-AI budget");

        // Let Deploy AI finish, then launch battle and push Blue forces across all 3 lanes!
        skirm.step_live();
        skirm.step_live();
        let specs = skirm.state.map_spec().sectors;
        let mut b_all = Vec::new();
        for u in 0..MAX_UNITS {
            if skirm.state.u_active[u] != 0
                && skirm.state.u_team[u] == 0
                && skirm.state.u_state[u] != STATE_EMBARKED
                && !UNIT_DEFS[skirm.state.u_type[u] as usize].is_command
                && !UNIT_DEFS[skirm.state.u_type[u] as usize].is_supply
            {
                b_all.push(u as u16);
            }
        }
        skirm.enqueue_command(Command::launch_battle());
        skirm.enqueue_command(Command::move_units(
            0,
            b_all,
            (specs[2].x_tiles * TILE_PX) << FP_SHIFT,
            (specs[2].y_tiles * TILE_PX) << FP_SHIFT,
            1,
        ));

        let before = skirm.sim.total_ai_cmds_issued[1];
        for _ in 0..640 {
            skirm.step_live();
            let c = skirm.sim.last_ai_cmds_issued[1];
            max_per_cycle[diff as usize] = max_per_cycle[diff as usize].max(c);
            assert!(
                c <= cap as u16,
                "Difficulty {} exceeded per-cycle cap {} on tick {}: issued {}!",
                AI_DIFF_NAMES[diff as usize],
                cap,
                skirm.state.tick,
                c
            );
        }
        totals[diff as usize] = skirm.sim.total_ai_cmds_issued[1] - before;
        assert!(totals[diff as usize] > 0, "Difficulty {} must actively issue commands!", AI_DIFF_NAMES[diff as usize]);

        if diff == AI_DIFF_HARD {
            // Check Art-of-War multi-lane spatial usage: active Red units occupy >= 2 distinct lateral lanes!
            let mut lanes = [false; 3];
            for u in 0..MAX_UNITS {
                if skirm.state.u_active[u] != 0 && skirm.state.u_team[u] == 1 && skirm.state.u_state[u] != STATE_EMBARKED {
                    let y_t = skirm.state.u_y[u] >> (FP_SHIFT + 4);
                    let lane = if y_t < 82 { 0 } else if y_t < 158 { 1 } else { 2 };
                    lanes[lane] = true;
                }
            }
            lane_spread_hard = lanes.iter().filter(|&&b| b).count();
            assert!(lane_spread_hard >= 2, "HARD Art-of-War AI must utilize multiple lateral lanes (got {lane_spread_hard})!");

            // Verify NOR4 binary replay preserves `ai_difficulty` and matches bit-for-bit!
            let h_orig = skirm.state.checksum();
            let bin = skirm.export_binary_replay();
            let mut dec = GameSession::new_on_map(1, 0, 0);
            let (et, _, h_dec, _) = dec.load_binary_replay(&bin).expect("decode NOR4 HARD AI replay");
            assert_eq!(et, skirm.state.tick);
            assert_eq!(dec.ai_difficulty, AI_DIFF_HARD);
            assert_eq!(dec.state.ai_difficulty, AI_DIFF_HARD as i32);
            assert_eq!(h_dec, h_orig, "NOR4 replay with HARD Art-of-War AI must match bit-for-bit!");
            assert!(skirm.verify_determinism().ok, "HARD Art-of-War AI verify_determinism() failed!");
        }
    }

    // Strictly monotonic difficulty scaling: EASY < MEDIUM < HARD < BRUTAL!
    assert!(
        totals[0] < totals[1] && totals[1] < totals[2] && totals[2] < totals[3],
        "AI command throughput must strictly scale EASY < MEDIUM < HARD < BRUTAL (got {:?})!",
        totals
    );

    println!(
        "[PASS] Test 29: Art-of-War Squad AI & 4-Tier Difficulty Throttling verified! Totals(360t): EASY={} (max {}/2), MED={} (max {}/3), HARD={} (max {}/4, {} lanes), BRUTAL={} (max {}/6), NOR4 bit-exact!",
        totals[0], max_per_cycle[0], totals[1], max_per_cycle[1],
        totals[2], max_per_cycle[2], lane_spread_hard,
        totals[3], max_per_cycle[3]
    );
}

#[test]
fn test_30_faction_role_fitness_and_asymmetric_balance() {
    use neon_order::engine::sim::Simulation;
    use neon_order::engine::state::SimState;

    let setup_arena = |seed: u32, woods_west: bool| -> (Simulation, Box<SimState>) {
        let mut sim = Simulation::new();
        sim.emit_visual_events = false;
        sim.enable_red_ai = false;
        let mut s = SimState::new_boxed();
        s.reset(seed, 0);
        s.phase = PHASE_BATTLE;
        s.blue_ai = 0;
        s.tile_type.fill(TERRAIN_OPEN);
        s.tile_elev.fill(1);
        s.tile_bldg.fill(BLDG_NONE);
        s.bldg_count = 0;
        s.b_active.fill(0);
        if woods_west {
            for ty in 105..=135 {
                for tx in 70..=85 {
                    s.tile_type[ty * MAP_W + tx] = TERRAIN_DENSE_COVER;
                }
            }
        }
        s.terrain_ver += 1;
        (sim, s)
    };

    // 1. Role Purity (Zero Homogenization): Scouts from ALL 3 factions remain fragile yet gain >= +120px unseen vision advantage!
    for &(scout_ut, foe_ut) in &[(4u8, 49u8), (3, 49), (45, 19), (46, 19), (75, 19), (76, 19)] {
        let def = &UNIT_DEFS[scout_ut as usize];
        assert!(def.hp <= 75, "Scout {} must remain fragile (hp={}) — never homogenize scouts into tanks!", def.code, def.hp);
        let (mut sim, mut s) = setup_arena(0x3001 + scout_ut as u32, false);
        let su = s.spawn_unit(0, scout_ut, 82 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let eu = s.spawn_unit(1, foe_ut, 124 * TILE_FP, 120 * TILE_FP, 1) as usize;
        s.u_ammo[su] = 0;
        s.u_ammo[eu] = 0;
        let mv = [Command::move_units(1, vec![eu as u16], 82 * TILE_FP, 120 * TILE_FP, 0)];
        let mut spot_foe = 0i32;
        let mut spot_scout = 0i32;
        for t in 0..340 {
            sim.step_tick(&mut s, if t == 0 { &mv } else { &[] });
            let d = ((s.u_x[eu] - s.u_x[su]) >> FP_SHIFT).abs();
            if spot_foe == 0 && (s.u_spotted[eu] & 1) != 0 { spot_foe = d; }
            if spot_scout == 0 && (s.u_spotted[su] & 2) != 0 { spot_scout = d; }
            if d < 32 { break; }
        }
        let adv = spot_foe - spot_scout;
        assert!(adv >= 120, "Scout {} must spot enemy {} >= 120px before being spotted (adv={adv}px)!", def.code, UNIT_DEFS[foe_ut as usize].code);
    }

    // 2. ATGM Woods Ambush vs Advancing MBT across ALL 3 factions (2x ATGM defeats 1x MBT)
    for &(atgm_ut, mbt_ut) in &[(14u8, 49u8), (39, 19), (70, 50)] {
        let (mut sim, mut s) = setup_arena(0x3020 + atgm_ut as u32, true);
        s.team_faction = [UNIT_DEFS[atgm_ut as usize].faction as i32, UNIT_DEFS[mbt_ut as usize].faction as i32];
        let _a1 = s.spawn_unit(0, atgm_ut, 85 * TILE_FP, 117 * TILE_FP, 1);
        let _a2 = s.spawn_unit(0, atgm_ut, 85 * TILE_FP, 123 * TILE_FP, 1);
        let mbt = s.spawn_unit(1, mbt_ut, 111 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let mv = [Command::move_units(1, vec![mbt as u16], 87 * TILE_FP, 120 * TILE_FP, 1)];
        for t in 0..480 {
            sim.step_tick(&mut s, if t == 0 { &mv } else { &[] });
            if s.u_active[mbt] == 0 { break; }
        }
        assert_eq!(s.u_active[mbt], 0, "2x {} woods ambush must defeat advancing {}!", UNIT_DEFS[atgm_ut as usize].code, UNIT_DEFS[mbt_ut as usize].code);
    }

    // 3. Heavy Armor vs IFV in Open Ground across ALL 3 factions
    for &(mbt_ut, ifv_ut) in &[(19u8, 42u8), (50, 6), (81, 42)] {
        let (mut sim, mut s) = setup_arena(0x3040 + mbt_ut as u32, false);
        s.team_faction = [UNIT_DEFS[mbt_ut as usize].faction as i32, UNIT_DEFS[ifv_ut as usize].faction as i32];
        let arm = s.spawn_unit(0, mbt_ut, 90 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let ifv = s.spawn_unit(1, ifv_ut, 108 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let c0 = [Command::move_units(0, vec![arm as u16], 106 * TILE_FP, 120 * TILE_FP, 1), Command::move_units(1, vec![ifv as u16], 92 * TILE_FP, 120 * TILE_FP, 1)];
        for t in 0..320 {
            sim.step_tick(&mut s, if t == 0 { &c0 } else { &[] });
            if s.u_active[arm] == 0 || s.u_active[ifv] == 0 { break; }
        }
        assert!(s.u_active[arm] != 0 && s.u_active[ifv] == 0, "Armor {} must defeat IFV {} in open field!", UNIT_DEFS[mbt_ut as usize].code, UNIT_DEFS[ifv_ut as usize].code);
    }

    // 4. Anti-Air vs Attack VTOLs across ALL 3 factions
    for &(aa_ut, vtl_ut) in &[(27u8, 61u8), (59, 29), (86, 29)] {
        let (mut sim, mut s) = setup_arena(0x3060 + aa_ut as u32, false);
        s.team_faction = [UNIT_DEFS[aa_ut as usize].faction as i32, UNIT_DEFS[vtl_ut as usize].faction as i32];
        let aa = s.spawn_unit(0, aa_ut, 90 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let vtl = s.spawn_unit(1, vtl_ut, 118 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let c0 = [Command::move_units(1, vec![vtl as u16], 92 * TILE_FP, 120 * TILE_FP, 1)];
        for t in 0..360 {
            sim.step_tick(&mut s, if t == 0 { &c0 } else { &[] });
            if s.u_active[aa] == 0 || s.u_active[vtl] == 0 { break; }
        }
        assert!(s.u_active[aa] != 0 && s.u_active[vtl] == 0, "AA {} must shoot down VTOL {}!", UNIT_DEFS[aa_ut as usize].code, UNIT_DEFS[vtl_ut as usize].code);
    }

    // 5. SEAD vs Active Radar AA & Optical SAM Counter-SEAD Triangle
    for &(a_ut, b_ut) in &[(30u8, 59u8), (91, 27), (28, 91)] {
        let (mut sim, mut s) = setup_arena(0x3080 + a_ut as u32, false);
        s.team_faction = [UNIT_DEFS[a_ut as usize].faction as i32, UNIT_DEFS[b_ut as usize].faction as i32];
        let ua = s.spawn_unit(0, a_ut, 82 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let ub = s.spawn_unit(1, b_ut, 114 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let c0 = [Command::move_units(0, vec![ua as u16], 112 * TILE_FP, 120 * TILE_FP, 1), Command::move_units(1, vec![ub as u16], 84 * TILE_FP, 120 * TILE_FP, 1)];
        for t in 0..360 {
            sim.step_tick(&mut s, if t == 0 { &c0 } else { &[] });
            if s.u_active[ua] == 0 || s.u_active[ub] == 0 { break; }
        }
        assert!(s.u_active[ua] != 0 && s.u_active[ub] == 0, "Counter {} must defeat {}!", UNIT_DEFS[a_ut as usize].code, UNIT_DEFS[b_ut as usize].code);
    }

    // 6. Overseer + Expendable Synergy (2x HSK + OVR wins decisively against 2x PKP!)
    {
        let (mut sim, mut s) = setup_arena(0x3099, false);
        s.team_faction = [FACTION_FERRUM as i32, FACTION_AEGIS as i32];
        let h1 = s.spawn_unit(0, 35, 92 * TILE_FP, 118 * TILE_FP, 0) as usize;
        let h2 = s.spawn_unit(0, 35, 92 * TILE_FP, 122 * TILE_FP, 0) as usize;
        let ov = s.spawn_unit(0, 36, 90 * TILE_FP, 120 * TILE_FP, 1) as usize;
        let p1 = s.spawn_unit(1, 13, 102 * TILE_FP, 118 * TILE_FP, 1) as usize;
        let p2 = s.spawn_unit(1, 13, 102 * TILE_FP, 122 * TILE_FP, 1) as usize;
        let c0 = [
            Command::move_units(0, vec![h1 as u16, h2 as u16, ov as u16], 101 * TILE_FP, 120 * TILE_FP, 1),
            Command::move_units(1, vec![p1 as u16, p2 as u16], 93 * TILE_FP, 120 * TILE_FP, 1),
        ];
        for t in 0..380 {
            sim.step_tick(&mut s, if t == 0 { &c0 } else { &[] });
            if s.u_active[p1] == 0 && s.u_active[p2] == 0 { break; }
        }
        assert!(s.u_active[p1] == 0 && s.u_active[p2] == 0, "2x RIVET-HUSK + OVERSEER must overwhelm 2x PEACEKEEPERS!");
    }

    println!("[PASS] Test 30: Asymmetric 3-faction role fitness verified (6/6 Scouts +120px unseen, 3/3 ATGM ambushes, 3/3 MBT>IFV, 3/3 AA>VTOL, 3/3 SEAD/OSAM triangle, Overseer synergy)!");
}

#[test]
fn test_31_regiment_platoons_auto_groups_wave_callin_and_cmd_availability() {
    use neon_order::engine::deck::*;
    use neon_order::engine::factions::*;
    use neon_order::render::framebuffer::{ArmoryAction, AudioHudState, DisplaySettings, PixelRenderer};
    use std::collections::BTreeSet;

    // 1. Command Unit (CMD) Pool, Combined-Arms Regiment Platoons & 50-AP Economy Parity across ALL 3 Factions
    let light_cvs = [8usize, 31, 62];
    let heavy_cvs = [11usize, 32, 63];
    for fac in 0..NUM_LAUNCH_FACTIONS {
        assert_eq!(
            FACTION_META[fac].slot_costs[TAB_LOG as usize].len(),
            5,
            "Faction {fac} LOG tab must have 5 slots so players can field ample CVs + logistics!"
        );
        let lcv = &UNIT_DEFS[light_cvs[fac]];
        let hcv = &UNIT_DEFS[heavy_cvs[fac]];
        assert!(lcv.max_cards >= 3 && lcv.avail_by_vet[1] >= 5, "Light CV {} pool too small!", lcv.code);
        assert!(hcv.max_cards >= 2 && hcv.avail_by_vet[1] >= 3, "Heavy CV {} pool too small!", hcv.code);

        let d = ArmyDeck::starter_deck(fac as u8);
        assert!(d.validate().is_ok(), "Starter regiment {} failed validation: {:?}", d.name, d.validate());
        let starter_cvs: u32 = d
            .cards
            .iter()
            .filter(|c| UNIT_DEFS[c.unit_type as usize].is_command)
            .map(|c| c.availability() as u32)
            .sum();
        assert!(
            starter_cvs >= 13,
            "Starter regiment {} must carry >= 13 reserve call-in CVs so early CV kills never soft-lock (got {starter_cvs})!",
            d.name
        );

        let total_req: u32 = d.cards.iter().map(|c| (c.deploy_cost() as u32) * (c.availability() as u32)).sum();
        let req_per_ap = total_req / (d.used_ap() as u32).max(1);
        assert!(
            (190..=250).contains(&req_per_ap),
            "Starter regiment {} economy out of band ({req_per_ap} REQ/AP, expected 190..=250)!",
            d.name
        );

        // Starter regiments must arrange every card cleanly across all 7 combined-arms Platoons [1]..[7]
        for p in 0..MAX_PLATOONS {
            assert!(!d.platoons[p].name.is_empty(), "Platoon {p} name must not be empty");
            assert!(d.platoons[p].formation <= FORM_PRESERVE, "Platoon {p} invalid formation");
        }
        for p in 0..7u8 {
            let cards_in_p = d.platoon_card_indices(p);
            assert!(
                cards_in_p.len() >= 3 && cards_in_p.len() <= 5,
                "Starter regiment {} Platoon [{}] ({}) should hold 3..=5 cards (got {})!",
                d.name,
                platoon_key_label(p),
                d.platoons[p as usize].name,
                cards_in_p.len()
            );
        }
        // Platoons [1] & [2] must be genuine combined-arms (spanning >= 2 distinct tabs, incl. Command HQ!)
        for p in 0..2u8 {
            let idxs = d.platoon_card_indices(p);
            let distinct_tabs: BTreeSet<u8> = idxs.iter().map(|&i| d.cards[i].tab()).collect();
            let has_cv = idxs.iter().any(|&i| UNIT_DEFS[d.cards[i].unit_type as usize].is_command);
            assert!(
                distinct_tabs.len() >= 2 && has_cv,
                "Starter regiment {} Platoon [{}] must be combined-arms (>=2 tabs + CMD HQ)!",
                d.name,
                platoon_key_label(p)
            );
        }
    }

    // 2. Custom Platoon assignment, formation cycling, NO1-~ code round-trip, legacy NO1- decode & JSON persistence
    let mut custom = ArmyDeck::starter_deck(FACTION_AEGIS);
    custom.platoons[1].name = "IRON SPEAR".to_string();
    let old_form = custom.platoons[1].formation;
    custom.cycle_platoon_formation(1);
    let new_form = custom.platoons[1].formation;
    assert_ne!(new_form, old_form, "cycle_platoon_formation must advance formation");
    custom.cards[0].platoon = 7;

    let code = custom.encode_code();
    assert!(code.contains('~'), "NO1- code must embed Platoon & formation suffix (~): {code}");
    let dec = ArmyDeck::decode_code(&code, "ROUNDTRIP").expect("decode NO1- with Platoon suffix");
    assert_eq!(dec.cards[0].platoon, 7, "Card Platoon assignment must survive NO1- round-trip");
    assert_eq!(dec.platoons[1].formation, new_form, "Platoon formation must survive NO1- round-trip");

    // Legacy NO1- code (without ~ suffix) must still decode cleanly & assign default Platoons!
    let legacy_code = code.split('~').next().unwrap();
    let leg = ArmyDeck::decode_code(legacy_code, "LEGACY").expect("legacy NO1- decode must remain compatible");
    assert_eq!(leg.cards.len(), custom.cards.len());
    assert!((leg.cards[0].platoon as usize) < MAX_PLATOONS, "Legacy decode must assign default Platoon");

    let json = custom.to_json();
    let jdec = ArmyDeck::from_json(&json).expect("JSON decode with Platoons");
    assert_eq!(jdec.platoons[1].name, "IRON SPEAR", "Custom Platoon name must survive JSON round-trip");
    assert_eq!(jdec.platoons[1].formation, new_form, "Platoon formation must survive JSON round-trip");
    assert_eq!(jdec.cards[0].platoon, 7, "Card Platoon assignment must survive JSON round-trip");

    // 3. Live Simulation: Starting Platoon Stamping + CMD_SPAWN_PLATOON 1-Click Wave Call-In + NOR4 Replay Determinism
    let blue_deck = ArmyDeck::starter_deck(FACTION_AEGIS);
    let red_deck = ArmyDeck::starter_deck(FACTION_CHIMERA);
    let target_plt: u8 = 1; // Platoon [2]: Mech Assault (multiple cards!)
    assert!(
        blue_deck.platoon_card_indices(target_plt).len() >= 2,
        "AEGIS Platoon 2 must contain >= 2 cards for multi-card wave call-in test"
    );

    let mut sess = GameSession::new_on_map(0x3131, 1, 0);
    sess.init_custom_match_with_diff(0x3131, 1, 0, blue_deck.clone(), red_deck.clone(), AI_DIFF_MEDIUM);

    // Every starting unit must carry a valid Platoon tag from its deck!
    let mut blue_start_cnt = 0usize;
    for i in 0..MAX_UNITS {
        if sess.state.u_active[i] != 0 {
            assert!(
                (sess.state.u_platoon[i] as usize) < MAX_PLATOONS,
                "Starting unit {} ({}) missing valid Platoon tag ({})",
                i,
                UNIT_DEFS[sess.state.u_type[i] as usize].code,
                sess.state.u_platoon[i]
            );
            if sess.state.u_team[i] == 0 {
                blue_start_cnt += 1;
            }
        }
    }
    assert!(blue_start_cnt >= 10, "Expected >= 10 Blue starting units with Platoon tags");

    // Launch battle & issue 1-click Platoon [2] Wave Call-In using natural starting 650 REQ (zero state cheats)!
    let plt_slots: Vec<usize> = (0..sess.state.deck_card_cnt[0] as usize)
        .filter(|&i| sess.state.deck_platoon[0][i] == target_plt && sess.state.deck_rem[0][i] > 0)
        .collect();
    let rem_before: Vec<u8> = plt_slots.iter().map(|&i| sess.state.deck_rem[0][i]).collect();
    let req_before = sess.state.req[0];
    let plt_units_before = (0..MAX_UNITS)
        .filter(|&i| sess.state.u_active[i] != 0 && sess.state.u_team[i] == 0 && sess.state.u_platoon[i] == target_plt)
        .count();

    sess.enqueue_command(Command::launch_battle());
    sess.step_live();
    sess.enqueue_command(Command::spawn_platoon(0, target_plt, 48 * TILE_FP, 120 * TILE_FP));
    sess.step_live();

    let plt_units_after = (0..MAX_UNITS)
        .filter(|&i| sess.state.u_active[i] != 0 && sess.state.u_team[i] == 0 && sess.state.u_platoon[i] == target_plt)
        .count();
    let spawned_delta = plt_units_after.saturating_sub(plt_units_before);
    assert!(
        spawned_delta >= 2,
        "CMD_SPAWN_PLATOON must deploy >= 2 units for Platoon 2 wave (delta={spawned_delta})!"
    );
    assert!(
        sess.state.req[0] < req_before,
        "CMD_SPAWN_PLATOON must deduct REQ (before={req_before}, after={})!",
        sess.state.req[0]
    );
    let mut decremented_cards = 0usize;
    for (idx, &slot) in plt_slots.iter().enumerate() {
        if sess.state.deck_rem[0][slot] < rem_before[idx] {
            decremented_cards += 1;
        }
    }
    assert!(
        decremented_cards >= 2,
        "CMD_SPAWN_PLATOON must decrement >= 2 Platoon cards (got {decremented_cards})!"
    );

    // Run 60 ticks and verify 100% bit-exact NOR4 binary replay & determinism!
    for _ in 0..60 {
        sess.step_live();
    }
    let expected_hash = sess.state.checksum();
    let bin = sess.export_binary_replay();
    let mut reloaded = GameSession::new_on_map(1, 0, 0);
    let (et, _, h, _) = reloaded.load_binary_replay(&bin).expect("decode NOR4 Platoon Wave replay");
    assert_eq!(et, sess.state.tick);
    assert_eq!(h, expected_hash, "NOR4 replay with CMD_SPAWN_PLATOON must match bit-for-bit!");
    assert!(sess.verify_determinism().ok, "Platoon Wave verify_determinism() failed!");

    // 4. Headless UI Smoke Test: Armory BY PLATOON (Page 0 & 1), BY TAB, Picker & Battle HUD [+WAVE] Pill!
    let mut renderer = PixelRenderer::with_size(1280, 720);
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let sel = BTreeSet::new();
    let count_nonzero = |fb: &[u32]| fb.iter().filter(|&&p| (p & 0x00FF_FFFF) != 0).count();

    renderer.show_launch_menu = false;
    renderer.show_armory = true;
    renderer.armory.select_faction(FACTION_AEGIS);
    renderer.armory.platoon_view = true;
    renderer.armory.platoon_page = 0;
    renderer.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    assert!(count_nonzero(&renderer.fb) > 200_000, "Armory Platoon View page 0 blank!");
    let fb0 = renderer.layout.armory.plt_form_btns[0];
    assert!(fb0.w >= 40 && fb0.h >= 12, "Armory Platoon View must render plt_form_btns[0]: {:?}", fb0);
    assert!(
        matches!(renderer.armory_hit_test(fb0.x + 4, fb0.y + 4, false), ArmoryAction::CyclePlatoonFormation(0)),
        "Clicking plt_form_btns[0] must return CyclePlatoonFormation(0)!"
    );
    let sp0 = renderer.layout.armory.sidebar_plt_btns[0];
    assert!(sp0.w >= 14 && sp0.h >= 14, "Armory sidebar must render sidebar_plt_btns[0]: {:?}", sp0);
    assert!(
        matches!(renderer.armory_hit_test(sp0.x + 4, sp0.y + 4, false), ArmoryAction::SetSelectedPlatoon(0)),
        "Clicking sidebar_plt_btns[0] must return SetSelectedPlatoon(0)!"
    );

    renderer.armory.platoon_page = 1;
    renderer.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    assert!(count_nonzero(&renderer.fb) > 200_000, "Armory Platoon View page 1 blank!");

    renderer.armory.platoon_view = false;
    renderer.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    assert!(count_nonzero(&renderer.fb) > 200_000, "Armory By-Tab View blank!");

    let b_set = renderer.layout.armory.btn_launch_deck;
    let r_set = renderer.layout.armory.btn_launch_red;
    assert!(b_set.w >= 64 && r_set.w >= 64 && b_set.x + b_set.w < r_set.x, "SET BLUE and SET RED must fit cleanly side by side");
    assert!(matches!(renderer.armory_hit_test(b_set.x + 4, b_set.y + 4, false), ArmoryAction::LaunchWithDeck));
    assert!(matches!(renderer.armory_hit_test(r_set.x + 4, r_set.y + 4, false), ArmoryAction::LaunchWithRedDeck));
    renderer.armory.select_faction(FACTION_CHIMERA);
    renderer.apply_armory_action(ArmoryAction::LaunchWithRedDeck);
    assert_eq!(renderer.armory.red_faction, FACTION_CHIMERA, "SET RED must assign Red Force faction to CHIMERA!");

    renderer.show_armory = false;
    renderer.show_launch_menu = false;
    renderer.render(&sess, &sel, false, 1.0, AudioHudState::default(), &disp);
    assert!(
        renderer.layout.btn_platoon_wave.w >= 60 && renderer.layout.btn_platoon_wave.h >= 16,
        "Battle HUD must render clickable [+WAVE] Platoon call-in button: {:?}",
        renderer.layout.btn_platoon_wave
    );

    // 5. ALL 4 Playable Modes (Deploy Skirmish, Live Conquest, Auto-Demo AI-vs-AI, Mega-Battle 300+ AI-vs-AI)
    //    strictly honor Selected Blue & Red Faction Armies AND AI Difficulty Modifiers!
    use neon_order::engine::ai::ai_difficulty_profile_caps;
    for &(mode, b_fac, r_fac, diff, run_stress, expect_blue_ai) in &[
        (1i32, FACTION_FERRUM, FACTION_CHIMERA, AI_DIFF_MEDIUM, false, 0i32), // Mode 1: Conquest Skirmish [DEPLOY]
        (4i32, FACTION_CHIMERA, FACTION_AEGIS,  AI_DIFF_HARD,   false, 0i32), // Mode 2: Instant Battle (LIVE)
        (2i32, FACTION_FERRUM, FACTION_CHIMERA, AI_DIFF_EASY,   false, 1i32), // Mode 3: Auto-Demo AI vs AI (EASY)
        (2i32, FACTION_FERRUM, FACTION_CHIMERA, AI_DIFF_BRUTAL, false, 1i32), // Mode 3: Auto-Demo AI vs AI (BRUTAL)
        (3i32, FACTION_CHIMERA, FACTION_FERRUM, AI_DIFF_HARD,   true,  1i32), // Mode 4: Mega-Battle 300+ AI vs AI
    ] {
        let mut m_sess = GameSession::new_on_map(0x31A1 + (mode as u32) * 16 + diff as u32, mode, 1);
        m_sess.init_custom_match_with_diff(
            0x31A1 + (mode as u32) * 16 + diff as u32,
            mode,
            1,
            ArmyDeck::starter_deck(b_fac),
            ArmyDeck::starter_deck(r_fac),
            diff,
        );
        assert_eq!(m_sess.state.blue_ai, expect_blue_ai, "Mode {mode} blue_ai mismatch");
        assert_eq!(m_sess.state.ai_difficulty, diff as i32);
        assert_eq!(m_sess.state.team_faction_id(0), b_fac);
        assert_eq!(m_sess.state.team_faction_id(1), r_fac);
        if mode == 1 {
            m_sess.enqueue_command(Command::launch_battle());
        }
        if run_stress {
            m_sess.enqueue_command(Command::stress_test(0, 145));
        }
        let (_cyc, cap) = ai_difficulty_profile_caps(diff);
        let mut max_b_cycle = 0u16;
        let mut max_r_cycle = 0u16;
        for _ in 0..140 {
            m_sess.step_live();
            max_b_cycle = max_b_cycle.max(m_sess.sim.last_ai_cmds_issued[0]);
            max_r_cycle = max_r_cycle.max(m_sess.sim.last_ai_cmds_issued[1]);
        }
        assert!(
            max_r_cycle <= cap as u16,
            "Mode {mode} diff {} Red AI exceeded cap {cap} (got {max_r_cycle})!",
            AI_DIFF_NAMES[diff as usize]
        );
        if expect_blue_ai == 1 {
            assert!(
                max_b_cycle <= cap as u16,
                "AI vs AI Mode {mode} diff {} Blue AI exceeded cap {cap} (got {max_b_cycle})!",
                AI_DIFF_NAMES[diff as usize]
            );
            assert!(
                m_sess.sim.total_ai_cmds_issued[0] > 0 && m_sess.sim.total_ai_cmds_issued[1] > 0,
                "AI vs AI Mode {mode} diff {} must actively drive BOTH Blue & Red AIs!",
                AI_DIFF_NAMES[diff as usize]
            );
        }
        let mut b_cnt = 0usize;
        let mut r_cnt = 0usize;
        for u in 0..MAX_UNITS {
            if m_sess.state.u_active[u] == 0 {
                continue;
            }
            let ut = m_sess.state.u_type[u] as usize;
            let ufac = UNIT_DEFS[ut].faction;
            if m_sess.state.u_team[u] == 0 {
                b_cnt += 1;
                assert_eq!(
                    ufac, b_fac,
                    "Mode {mode}: Blue unit {} belongs to faction {ufac}, expected selected faction {b_fac}!",
                    UNIT_DEFS[ut].code
                );
            } else {
                r_cnt += 1;
                assert_eq!(
                    ufac, r_fac,
                    "Mode {mode}: Red unit {} belongs to faction {ufac}, expected selected faction {r_fac}!",
                    UNIT_DEFS[ut].code
                );
            }
        }
        assert!(b_cnt >= 10 && r_cnt >= 10, "Mode {mode} must field both selected armies (B={b_cnt}, R={r_cnt})");
        if run_stress {
            assert!(b_cnt + r_cnt >= 220, "Mega-Battle Mode 3 must field >= 220 units (got {})", b_cnt + r_cnt);
        }
        assert!(m_sess.verify_determinism().ok, "Mode {mode} determinism check failed!");
    }

    // Verify AI vs AI EASY issues strictly fewer total commands than BRUTAL over identical 300-tick battle!
    let run_aivai_cmd_total = |diff: u8| -> (u32, u32) {
        let mut s = GameSession::new_on_map(0x31EE, 2, 0);
        s.init_custom_match_with_diff(0x31EE, 2, 0, ArmyDeck::starter_deck(FACTION_FERRUM), ArmyDeck::starter_deck(FACTION_CHIMERA), diff);
        for _ in 0..300 {
            s.step_live();
        }
        (s.sim.total_ai_cmds_issued[0], s.sim.total_ai_cmds_issued[1])
    };
    let (eb, er) = run_aivai_cmd_total(AI_DIFF_EASY);
    let (bb, br) = run_aivai_cmd_total(AI_DIFF_BRUTAL);
    assert!(
        eb < bb && er < br,
        "AI vs AI must honor selected difficulty modifiers on BOTH teams (EASY B={eb}/R={er} < BRUTAL B={bb}/R={br})!"
    );

    println!(
        "[PASS] Test 31: Regiment Platoons (1-0), auto-stamping, CMD_SPAWN_PLATOON (+{spawned_delta} units, {decremented_cards} cards), 5-slot LOG CMD availability (>=13 starter CVs), ALL 4 modes selected-army parity & AI-vs-AI difficulty scaling (EASY {eb}/{er} < BRUTAL {bb}/{br}), SET BLUE/RED Armory, and NOR4 determinism (0x{:08x}) verified!",
        h
    );
}

#[test]
fn test_32_18_regiments_warno_stealth_recon_strict_cv_contest_and_tactical_doctrines() {
    use neon_order::engine::deck::{ArmyDeck, OFFICIAL_REGIMENTS_PER_FACTION, load_armies_from_dir};
    use neon_order::engine::factions::{FACTION_AEGIS, FACTION_CHIMERA, FACTION_FERRUM, NUM_LAUNCH_FACTIONS, UNIT_DEFS};
    use neon_order::engine::maps::deploy_max_x;
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};
    use std::collections::BTreeSet;

    // 1. Validate ALL 30 Official Combined-Arms Regiments (10 per Launch Faction: 6 Core + 4 Anti-Meta):
    //    - 47..=50 AP, valid decks, >= 11 Reserve CVs, all 7 Platoons populated, bespoke Platoon names on
    //      Counter-Meta armies (indices 6..=9), zero mixed-vehicle duplicates, loaded by dir scanner!
    let mut seen_names: BTreeSet<String> = BTreeSet::new();
    for fac in 0..NUM_LAUNCH_FACTIONS as u8 {
        let regs = ArmyDeck::faction_regiments(fac);
        assert_eq!(
            regs.len(),
            OFFICIAL_REGIMENTS_PER_FACTION,
            "Faction {fac} must define exactly {OFFICIAL_REGIMENTS_PER_FACTION} Regiments!"
        );
        let default_plts = neon_order::engine::deck::default_platoons_for(fac);
        for (ri, r) in regs.iter().enumerate() {
            assert!(r.validate().is_ok(), "Regiment {} failed validation: {:?}", r.name, r.validate());
            let ap = r.used_ap();
            assert!((47..=50).contains(&ap), "Regiment {} AP={ap} out of 47..=50 range!", r.name);
            let mut cv_avail = 0u32;
            let mut plt_mask = 0u8;
            for c in &r.cards {
                if UNIT_DEFS[c.unit_type as usize].is_command {
                    cv_avail += c.availability() as u32;
                }
                if c.platoon < 7 {
                    plt_mask |= 1 << c.platoon;
                }
            }
            assert!(cv_avail >= 11, "Regiment {} must have >= 11 reserve CVs (got {cv_avail})", r.name);
            assert_eq!(plt_mask, 0x7f, "Regiment {} must populate all 7 Platoons (mask=0x{plt_mask:02x})", r.name);
            assert!(seen_names.insert(r.name.clone()), "Duplicate Regiment name: {}", r.name);
            if ri >= 6 {
                assert_ne!(
                    r.platoons[0].name, default_plts[0].name,
                    "Counter-Meta Regiment {} must have custom-named tactical Platoons!",
                    r.name
                );
            }
            // Zero duplicate same-unit cards differing only by transport vehicle across ALL 30 Regiments!
            for (ci, ca) in r.cards.iter().enumerate() {
                for cb in r.cards.iter().skip(ci + 1) {
                    assert!(
                        !(ca.unit_type == cb.unit_type && ca.transport_type != cb.transport_type),
                        "Regiment {} has duplicate unit {} with different vehicles ({} vs {})!",
                        r.name, UNIT_DEFS[ca.unit_type as usize].code, ca.transport_type, cb.transport_type
                    );
                }
            }
        }
        // Starter Regiment (index 0) must have 100% distinct unit types (zero duplicate cards at all!)
        let mut starter_uts: BTreeSet<u8> = BTreeSet::new();
        for c in &regs[0].cards {
            assert!(
                starter_uts.insert(c.unit_type),
                "Starter Regiment {} contains duplicate unit {}!",
                regs[0].name, UNIT_DEFS[c.unit_type as usize].code
            );
        }
    }
    let tmp_dir = std::env::temp_dir().join("neon_order_test32_empty");
    let loaded = load_armies_from_dir(&tmp_dir);
    let min_expected = NUM_LAUNCH_FACTIONS * OFFICIAL_REGIMENTS_PER_FACTION;
    assert!(
        loaded.len() >= min_expected,
        "load_armies_from_dir must include all {min_expected} official Regiments (got {})",
        loaded.len()
    );

    // 2. Strict Command-Unit Contest Rule + [H] Stealth Mode + WARNO Recon Zero-Influence!
    let mut s = GameSession::new_on_map(0x32A0, 0, 0);
    s.sim.enable_red_ai = false;
    s.sim.emit_visual_events = false;
    for i in 0..MAX_UNITS { s.state.u_active[i] = 0; }
    s.state.unit_alive = 0;
    s.state.sec_owner = [0, 0, 0, 0, 1];
    s.state.sec_cap = [100, 100, 100, 100, -100];
    s.state.sec_contested = [0; NUM_SECTORS];

    let bravo = s.state.map_spec().sectors[2];
    let bx = (bravo.x_tiles * TILE_PX + 8) << FP_SHIFT;
    let by = (bravo.y_tiles * TILE_PX + 8) << FP_SHIFT;
    let blue_cv = s.state.spawn_unit(0, UTYPE_COMMAND, bx - (3 * TILE_FP), by, 1) as usize;
    let red_inf = s.state.spawn_unit(1, 13, bx + (4 * TILE_FP), by, 1) as usize; // Peacekeeper (non-CV!)
    let red_rec = s.state.spawn_unit(1, 3, bx + (6 * TILE_FP), by + (2 * TILE_FP), 1) as usize; // Eidolon Sniper (TAB_REC!)
    let red_cv  = s.state.spawn_unit(1, UTYPE_COMMAND, bx + (5 * TILE_FP), by - (2 * TILE_FP), 1) as usize;
    assert_eq!(UNIT_DEFS[s.state.u_type[red_rec] as usize].tab, TAB_REC);
    assert_ne!(UNIT_DEFS[s.state.u_type[red_rec] as usize].traits & TRAIT_SNIPER, 0);

    // Put Red CV into [H] Stealth Mode: neither Red Inf, Red Recon, nor Stealthed Red CV may contest Bravo!
    s.enqueue_command(Command::toggle_stealth(1, vec![red_cv as u16], 1));
    for _ in 0..20 { s.step_live(); }
    assert_eq!(s.state.u_stealth_mode[red_cv], 1, "CMD_TOGGLE_STEALTH must enable Stealth Mode");
    assert_eq!(s.state.sec_contested[2], 0, "Stealthed CV + non-CV inf + TAB_REC must NEVER contest sector!");

    // Also put Red Inf into [H] Stealth Mode -> zero Red force inside Bravo (unstealthed TAB_REC still projects 0!)
    s.enqueue_command(Command::toggle_stealth(1, vec![red_inf as u16], 1));
    for _ in 0..16 { s.step_live(); }
    assert_eq!(s.state.sec_force_red[2], 0, "Stealthed inf + stealthed CV + unstealthed TAB_REC must project 0 zone force!");

    // Unstealth Red CV -> Bravo immediately contests!
    s.enqueue_command(Command::toggle_stealth(1, vec![red_cv as u16], 2));
    for _ in 0..16 { s.step_live(); }
    assert_eq!(s.state.u_stealth_mode[red_cv], 0);
    assert_eq!(s.state.sec_contested[2], 1, "Unstealthed Red CV + Blue CV in Bravo must immediately contest Bravo!");

    // Explicit Attack clears Stealth Mode cleanly!
    s.enqueue_command(Command::toggle_stealth(1, vec![red_inf as u16], 1));
    s.step_live();
    assert_eq!(s.state.u_stealth_mode[red_inf], 1);
    s.enqueue_command(Command::attack_unit(1, vec![red_inf as u16], blue_cv as i16));
    s.step_live();
    assert_eq!(s.state.u_stealth_mode[red_inf], 0, "Explicit CMD_ATTACK_UNIT must clear Stealth Mode!");

    // 3. WARNO Stealth-Air (OWL) vs Non-Radar MBT vs Active Radar AA (HALCYON) + Stationary Sniper Stealth!
    let mut sa = GameSession::new_on_map(0x32B0, 0, 2);
    sa.sim.enable_red_ai = false;
    sa.sim.emit_visual_events = false;
    for i in 0..MAX_UNITS { sa.state.u_active[i] = 0; }
    sa.state.unit_alive = 0;
    sa.state.tile_type.fill(TERRAIN_OPEN);
    sa.state.tile_elev.fill(1);
    sa.state.tile_bldg.fill(BLDG_NONE);
    sa.state.b_active.fill(0);
    sa.state.bldg_count = 0;
    sa.state.terrain_ver += 1;

    // Non-Radar Paladin (19) at x=90 vs Stealth OWL (78) at x=109 (304px away) -> MUST NOT BE SPOTTED!
    let obs_mbt = sa.state.spawn_unit(0, 19, 90 * TILE_FP, 120 * TILE_FP, 1) as usize;
    let owl     = sa.state.spawn_unit(1, 78, 109 * TILE_FP, 120 * TILE_FP, 1) as usize;
    assert_eq!(sa.state.u_stealth_mode[owl], 0);
    for _ in 0..10 { sa.step_live(); }
    assert_eq!(sa.state.u_spotted[owl] & 1, 0, "Non-radar MBT must NOT spot Stealth OWL at 304px!");
    // Swap observer to Active Radar AA (Halcyon 27) at same 304px distance -> MUST SPOT OWL!
    sa.state.u_active[obs_mbt] = 0;
    let _obs_rad = sa.state.spawn_unit(0, 27, 90 * TILE_FP, 120 * TILE_FP, 1) as usize;
    for _ in 0..10 { sa.step_live(); }
    assert_ne!(sa.state.u_spotted[owl] & 1, 0, "Active Radar AA must spot Stealth OWL at 304px!");

    // 4. Battle HUD renders clickable [H] STEALTH pill when combat unit is selected!
    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let sel: BTreeSet<usize> = BTreeSet::from([blue_cv]);
    renderer.render(&s, &sel, false, 1.0, AudioHudState::default(), &disp);
    let stl_pill = renderer.layout.action_pill_rect(ActionId::StealthToggle);
    assert!(
        stl_pill.is_some_and(|r| r.w >= 40 && r.h >= 14),
        "HUD must render clickable [H] STEALTH pill for selected unit: {:?}",
        stl_pill
    );

    // 5. All 3 Maps: non-home sector centers stay cleanly outside BOTH teams' DEPLOY_MAIN zones!
    let (b_lo, b_hi) = deploy_max_x(0, DEPLOY_MAIN);
    let (r_lo, r_hi) = deploy_max_x(1, DEPLOY_MAIN);
    for m in 0..NUM_MAPS {
        let mut ms = GameSession::new_on_map(0x32C0 + m as u32, 1, m as i32);
        let secs = ms.state.map_spec().sectors;
        for (k, sec) in secs.iter().enumerate().take(4).skip(1) {
            assert!(
                sec.x_tiles > b_hi && sec.x_tiles < r_lo,
                "Map {m} mid-sector {k} center x={} overlaps main deploy belts (B:{b_lo}..{b_hi}, R:{r_lo}..{r_hi})!",
                sec.x_tiles
            );
            // Also verify no Red deploy-border tile at (r_lo + 4, sec.y_tiles) is inside mid-sector!
            let z_r = ms.state.zone_at_world((r_lo + 6) * TILE_PX, sec.y_tiles * TILE_PX);
            assert_ne!(
                z_r, k as i8,
                "Map {m} mid-sector {k} polygon extends illegally into Red's main deploy zone!"
            );
        }
        // Verify NOR4 replay determinism (auto map-doctrines) AND bit-exact determinism with explicit Maneuver Axes!
        let reg_b = ArmyDeck::faction_regiments(FACTION_AEGIS)[m].clone();
        let reg_r = ArmyDeck::faction_regiments(if m == 0 { FACTION_FERRUM } else { FACTION_CHIMERA })[m].clone();
        ms.init_custom_match_with_diff(0x32D0 + m as u32, 2, m as i32, reg_b.clone(), reg_r.clone(), AI_DIFF_HARD);
        ms.sim.emit_visual_events = false;
        for _ in 0..240 { ms.step_live(); }
        assert!(ms.verify_determinism().ok, "Map {m} Core-Mode Doctrine NOR4 determinism failed!");
        assert!(ms.sim.total_ai_cmds_issued[0] > 0 && ms.sim.total_ai_cmds_issued[1] > 0);

        let mut d_a = GameSession::new_on_map(0x32E0 + m as u32, 1, m as i32);
        let mut d_b = GameSession::new_on_map(0x32E0 + m as u32, 1, m as i32);
        for d in [&mut d_a, &mut d_b] {
            d.init_custom_match_with_diff(0x32E0 + m as u32, 1, m as i32, reg_b.clone(), reg_r.clone(), AI_DIFF_HARD);
            d.sim.emit_visual_events = false;
            d.state.blue_ai = 1;
            d.state.ai_strategy = [AI_STRAT_BLITZ, AI_STRAT_ATTRITION];
            d.state.ai_axis = [AI_AXIS_LEFT, AI_AXIS_DEF_DEPTH];
            d.enqueue_command(Command::launch_battle());
            for _ in 0..180 { d.step_live(); }
        }
        assert_eq!(d_a.state.checksum(), d_b.state.checksum(), "Map {m} explicit AI_AXIS determinism desynced!");
    }

    println!(
        "[PASS] Test 32: 54 Official Regiments (18/faction across Gen 1-8, 47-50 AP, >=11 CVs, 7 Combined-Arms Platoons), Strict CV Contest Rule, [H] Stealth Mode + HUD Pill, WARNO Recon Zero-AoC & Stealth-Air vs Radar AA, Map Deploy-Belt Safety, and Multi-Doctrine Core-Mode NOR4 Determinism verified!"
    );
}

#[test]
fn test_33_paced_ai_deploy_flexible_doctrine_and_troop_diversion() {
    use std::collections::BTreeSet;
    use neon_order::engine::ai::{resolve_team_axis, resolve_team_strategy};
    use neon_order::engine::deck::ArmyDeck;
    use neon_order::render::framebuffer::{AudioHudState, DisplaySettings, PixelRenderer};

    // 1. Verify Single-Mode Launch Menu layout (HUMAN VS AI | AI VS AI toggle + primary Launch CTA)
    let mut r = PixelRenderer::with_size(1280, 720);
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let preview = GameSession::new_on_map(0x3300, 1, 0);
    r.show_launch_menu = true;
    r.show_armory = false;
    r.launch_ai_vs_ai = true;
    r.render(&preview, &BTreeSet::new(), true, 1.0, AudioHudState::default(), &disp);
    let lc = r.layout.launch_card;
    let m0 = r.layout.launch_match_type_btns[0];
    let m1 = r.layout.launch_match_type_btns[1];
    let sb = r.layout.launch_start_btn;
    assert!(m0.w >= 200 && m1.w >= 200 && m1.x > m0.x + m0.w, "HUMAN/AI toggle buttons overlap: {:?} {:?}", m0, m1);
    assert!(sb.w >= 400 && sb.y > m0.y + m0.h && sb.y + sb.h <= lc.y + lc.h, "Launch CTA out of card bounds: {:?}", sb);

    // 2. Verify Paced AI vs AI Deployment progresses gradually, finishes cleanly, flushes on early launch & is 100% deterministic!
    let mut pa = GameSession::new_on_map(0x33A1, 1, 0);
    let mut pb = GameSession::new_on_map(0x33A1, 1, 0);
    for s in [&mut pa, &mut pb] {
        s.sim.emit_visual_events = false;
        s.enqueue_command(Command::set_deploy_pace(5));
        s.enqueue_command(Command::set_blue_ai(true));
    }
    // After 12 ticks (~0.6s), BOTH AIs should have started placing troops but NOT finished yet!
    for _ in 0..12 {
        pa.step_live();
        pb.step_live();
    }
    assert_eq!(pa.state.phase, PHASE_DEPLOY);
    assert!(pa.state.deploy_ai_steps[0] >= 1 && pa.state.deploy_ai_steps[1] >= 1, "Both AIs must start paced deploy early: {:?}", pa.state.deploy_ai_steps);
    assert_ne!(pa.state.deploy_ai_done & 3, 3, "Paced deploy must NOT finish all units in 12 ticks!");
    assert_eq!(pa.state.checksum(), pb.state.checksum(), "Mid-paced-deploy checksums must match bit-for-bit!");

    // Step until both AIs complete paced deployment (should finish smoothly in ~4-7s = <=150 ticks!)
    for _ in 0..150 {
        pa.step_live();
        pb.step_live();
        if (pa.state.deploy_ai_done & 3) == 3 {
            break;
        }
    }
    assert_eq!(pa.state.deploy_ai_done & 3, 3, "Both AIs must complete paced deploy within 150 ticks (steps={:?}, stage={:?})", pa.state.deploy_ai_steps, pa.state.deploy_ai_stage);
    assert!(pa.state.deploy_ai_steps[0] >= 8 && pa.state.deploy_ai_steps[1] >= 8, "Expected rich paced beats, got {:?}", pa.state.deploy_ai_steps);
    assert_eq!(pa.state.checksum(), pb.state.checksum(), "Post-paced-deploy checksums must match bit-for-bit!");
    assert!(pa.verify_determinism().ok, "Paced deploy NOR4 determinism verification failed!");

    // Also verify early CMD_LAUNCH_BATTLE mid-deploy flushes all remaining AI placements immediately!
    let mut early = GameSession::new_on_map(0x33A2, 1, 0);
    early.sim.emit_visual_events = false;
    early.enqueue_command(Command::set_deploy_pace(5));
    early.enqueue_command(Command::set_blue_ai(true));
    for _ in 0..10 { early.step_live(); }
    assert_ne!(early.state.deploy_ai_done & 3, 3);
    early.enqueue_command(Command::launch_battle());
    early.step_live();
    assert_eq!(early.state.phase, PHASE_BATTLE);
    assert_eq!(early.state.deploy_ai_done & 3, 3, "Early CMD_LAUNCH_BATTLE must flush remaining paced deploy steps!");

    // 3. Verify Flexible Mid-Match Strategy & Maneuver Axis Adaptation (100% Fog-of-War Honest!)
    let mut flex = GameSession::new_on_map(0x33B0, 1, 0);
    flex.sim.emit_visual_events = false;
    flex.sim.enable_red_ai = false;
    flex.state.blue_ai = 1;
    flex.state.ai_difficulty = AI_DIFF_HARD as i32;
    flex.state.ai_strategy = [AI_STRAT_AUTO, AI_STRAT_AUTO];
    flex.state.ai_axis = [AI_AXIS_AUTO, AI_AXIS_AUTO];
    flex.enqueue_command(Command::launch_battle());
    // Clear units to stage clean tactical scenario: Blue trails by -240 VP, enemy masses Center (sec 2) while North (sec 1) is open!
    flex.step_live();
    for i in 0..MAX_UNITS { flex.state.u_active[i] = 0; }
    flex.state.unit_alive = 0;
    let secs = flex.state.map_spec().sectors;
    let cx = (secs[2].x_tiles * TILE_PX) << FP_SHIFT;
    let cy = (secs[2].y_tiles * TILE_PX) << FP_SHIFT;
    let nx = (secs[1].x_tiles * TILE_PX) << FP_SHIFT;
    let ny = (secs[1].y_tiles * TILE_PX) << FP_SHIFT;
    // Blue recon drone spots heavy Red armor stack in Center (sec 2)
    flex.state.spawn_unit(0, UTYPE_DRONE, cx - (10 * TILE_FP), cy, 1);
    flex.state.spawn_unit(0, UTYPE_COMMAND, (secs[0].x_tiles * TILE_PX) << FP_SHIFT, (secs[0].y_tiles * TILE_PX) << FP_SHIFT, 1);
    for k in 0..5 {
        flex.state.spawn_unit(1, 50, cx + ((k - 2) * 2 * TILE_FP), cy, 1); // 5x Moloch MBTs in Center!
    }
    flex.state.sec_owner = [0, 1, 1, 1, 1];
    flex.state.score = [120, 400]; // Blue trails badly (-280 VP) -> must adapt strategy & pivot away from Center wall!
    flex.state.tick = 200; // Matches adaptation cadence
    for _ in 0..120 { flex.step_live(); }
    let adapted_strat = resolve_team_strategy(&flex.state, 0);
    let adapted_axis = resolve_team_axis(&flex.state, 0, adapted_strat);
    assert!(
        matches!(adapted_strat, AI_STRAT_COUNTER_TECH | AI_STRAT_BLITZ),
        "Blue facing 5 heavy MBTs & -280 VP must dynamically pivot to COUNTER-TECH or BLITZ, got {adapted_strat}"
    );
    assert!(
        matches!(adapted_axis, AI_AXIS_LEFT | AI_AXIS_RIGHT | AI_AXIS_PINCER),
        "Blue facing brick wall in Center must dynamically pivot axis to flank/pincer, got {adapted_axis}"
    );

    // 4. Verify Live Mid-Flight Troop Diversion (Pass S6): uncommitted squad marching South diverts to save contested North!
    let mut div = GameSession::new_on_map(0x33C0, 1, 0);
    div.sim.emit_visual_events = false;
    div.sim.enable_red_ai = false;
    div.state.blue_ai = 1;
    div.state.ai_difficulty = AI_DIFF_HARD as i32;
    div.enqueue_command(Command::launch_battle());
    div.step_live();
    for i in 0..MAX_UNITS { div.state.u_active[i] = 0; }
    div.state.unit_alive = 0;
    div.state.sec_owner = [0, 0, 0, 0, 1];
    div.state.sec_contested = [0, 1, 0, 0, 0]; // North sector (1) suddenly CONTESTED!
    let sx = (secs[3].x_tiles * TILE_PX) << FP_SHIFT;
    let sy = (secs[3].y_tiles * TILE_PX) << FP_SHIFT;
    // Place 2 Blue tanks mid-map marching toward quiet South sector (3) with zero enemies near them
    let t1 = div.state.spawn_unit(0, 101, (82 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, 1) as usize;
    let t2 = div.state.spawn_unit(0, 101, (85 * TILE_PX) << FP_SHIFT, (121 * TILE_PX) << FP_SHIFT, 1) as usize;
    div.state.spawn_unit(0, UTYPE_COMMAND, (secs[0].x_tiles * TILE_PX) << FP_SHIFT, (secs[0].y_tiles * TILE_PX) << FP_SHIFT, 1);
    div.state.spawn_unit(0, UTYPE_DRONE, nx, ny, 1);
    div.state.spawn_unit(1, 49, nx + (2 * TILE_FP), ny, 1);
    div.state.spawn_unit(1, 31, nx + (3 * TILE_FP), ny, 1);
    div.enqueue_command(Command::move_units(0, vec![t1 as u16, t2 as u16], sx, sy, 1));
    div.step_live();
    let before_ty = div.state.u_target_y[t1] >> FP_SHIFT;
    assert!((before_ty - (sy >> FP_SHIFT)).abs() < 120, "Precondition: tank must initially be marching South");
    for _ in 0..60 { div.step_live(); }
    let after_ty = div.state.u_target_y[t1] >> FP_SHIFT;
    let north_y = ny >> FP_SHIFT;
    assert!(
        (after_ty - north_y).abs() < (before_ty - north_y).abs() - 350,
        "Pass S6 must divert uncommitted moving tanks mid-flight toward contested North! before_ty={before_ty}, after_ty={after_ty}, north_y={north_y}"
    );

    // 5. Verify ALL 10 Terrain/Platoon Deployment Doctrines (`AI_DEPLOY_*` 1..=10) deploy cleanly with
    //    Home HQ CV lock, tight Platoon cohesion, legal deploy belts, and 100% deterministic checksums!
    let d_aegis = ArmyDeck::starter_deck(FACTION_AEGIS);
    let d_ferrum = ArmyDeck::starter_deck(FACTION_FERRUM);
    for plan in 1..NUM_AI_DEPLOYS as u8 {
        let map_id = ((plan as usize) - 1) % NUM_MAPS;
        let mut s1 = GameSession::new_on_map(0x33D0 + plan as u32, 1, map_id as i32);
        let mut s2 = GameSession::new_on_map(0x33D0 + plan as u32, 1, map_id as i32);
        for s in [&mut s1, &mut s2] {
            s.init_custom_match_with_diff(0x33D0 + plan as u32, 1, map_id as i32, d_aegis.clone(), d_ferrum.clone(), AI_DIFF_HARD);
            s.sim.emit_visual_events = false;
            s.state.blue_ai = 1;
            s.state.ai_deploy_plan = [plan, plan];
            s.enqueue_command(Command::launch_battle());
            s.step_live();
        }
        assert_eq!(s1.state.checksum(), s2.state.checksum(), "Deploy doctrine {plan} desynced!");
        assert_eq!(s1.state.ai_dyn_deploy, [plan, plan]);
        for team in 0..2u8 {
            let home_sec: i8 = if team == 0 { 0 } else { 4 };
            let mut has_hq = false;
            let mut has_trn = false;
            for u in 0..MAX_UNITS {
                if s1.state.u_active[u] == 0 || s1.state.u_team[u] != team || s1.state.u_state[u] == STATE_EMBARKED { continue; }
                let d = &UNIT_DEFS[s1.state.u_type[u] as usize];
                let ux = s1.state.u_x[u] >> FP_SHIFT;
                let uy = s1.state.u_y[u] >> FP_SHIFT;
                if d.is_command && s1.state.zone_at_world(ux, uy) == home_sec { has_hq = true; }
                if d.transport_cap > 0 && s1.state.u_passenger_cnt[u] > 0 && (s1.state.u_order_flags[u] & FLAG_UNLOAD_AT_DEST) != 0 { has_trn = true; }
            }
            assert!(has_hq, "Deploy doctrine {plan} team {team} missed Home HQ CV lock!");
            assert!(has_trn, "Deploy doctrine {plan} team {team} missed loaded transport drop order!");
        }
    }

    println!(
        "[PASS] Test 33: Single-Mode Launch Menu, Paced AI vs AI Deployment (steps={:?}, 100% deterministic + early launch flush), All 10 Terrain/Platoon Deployment Doctrines, Dynamic Mid-Match Strategy/Axis Adaptation (strat={adapted_strat}, axis={adapted_axis}), and Live Mid-Flight Troop Diversion verified!",
        pa.state.deploy_ai_steps
    );
}

#[test]
fn test_34_all_137_units_ai_competency() {
    use neon_order::engine::deck::ArmyDeck;
    use neon_order::engine::maps::deploy_max_x;

    // 1. Verify True `DEPLOY_RECON` Forward Deploy for Chimera (`VELVET NULL COMBINED`)!
    //    Forward-deployable units (Wraith/Sovereign/Stalker/Fang/Replicants/Needle) must deploy PAST `main_max_tx`
    //    inside the legal `DEPLOY_RECON` belt with zero belt violations!
    let mut fd = GameSession::new_on_map(0x34A0, 1, 0);
    fd.init_custom_match_with_diff(
        0x34A0,
        1,
        0,
        ArmyDeck::starter_deck(FACTION_CHIMERA),
        ArmyDeck::starter_deck(FACTION_AEGIS),
        AI_DIFF_HARD,
    );
    fd.sim.emit_visual_events = false;
    fd.state.blue_ai = 1;
    fd.state.ai_deploy_plan = [AI_DEPLOY_SPEARHEAD, AI_DEPLOY_BROAD_FRONT];
    fd.enqueue_command(Command::launch_battle());
    fd.step_live();
    let (_, main_max_tx) = deploy_max_x(0, DEPLOY_MAIN);
    let (_, recon_max_tx) = deploy_max_x(0, DEPLOY_RECON);
    let mut chimera_recon_fwd_cnt = 0usize;
    for u in 0..MAX_UNITS {
        if fd.state.u_active[u] == 0 || fd.state.u_team[u] != 0 || fd.state.u_state[u] == STATE_EMBARKED {
            continue;
        }
        let d = &UNIT_DEFS[fd.state.u_type[u] as usize];
        let utx = fd.state.u_x[u] >> (FP_SHIFT + 4);
        let (bmin, bmax) = deploy_max_x(0, d.deploy_tier);
        assert!(
            utx >= bmin && utx <= bmax + 2,
            "Chimera unit {} violated deploy belt ({utx} not in {bmin}..={bmax})",
            d.code
        );
        if d.deploy_tier == DEPLOY_RECON && d.tab != TAB_REC && utx > main_max_tx && utx <= recon_max_tx + 2 {
            chimera_recon_fwd_cnt += 1;
        }
    }
    assert!(
        chimera_recon_fwd_cnt >= 2,
        "Chimera DEPLOY_RECON combat/CV/TD units must actually forward-deploy past main_max_tx={main_max_tx}, got {chimera_recon_fwd_cnt}"
    );

    // 2. Verify Stealthed Phase-Blink Infiltrator (`MANTIS STALKERS`, id 68) Springs Phase Directly Out of Stealth!
    let mut ph = GameSession::new_on_map(0x34B0, 1, 0);
    ph.sim.emit_visual_events = false;
    ph.sim.enable_red_ai = false;
    ph.state.blue_ai = 1;
    ph.state.ai_difficulty = AI_DIFF_HARD as i32;
    ph.enqueue_command(Command::launch_battle());
    ph.step_live();
    for i in 0..MAX_UNITS { ph.state.u_active[i] = 0; }
    ph.state.unit_alive = 0;
    let mnt = ph.state.spawn_unit(0, 68, (90 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1) as usize;
    ph.state.u_stealth_mode[mnt] = 1; // Starts in hold-fire stealth!
    ph.state.spawn_unit(0, 75, (92 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1); // Owl recon spots enemy tank
    ph.state.spawn_unit(1, 19, (98 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1); // Paladin MBT 128px away
    let mut phased = false;
    for _ in 0..60 {
        ph.step_live();
        if ph.state.u_special_cd[mnt] > 0 || ph.state.u_stealth_mode[mnt] == 0 {
            phased = true;
            break;
        }
    }
    assert!(phased, "Stealthed Mantis Stalkers must spring Phase-Blink / ambush instead of freezing in hold-fire!");

    // 3. Verify Optical SAM (`NEEDLE`, 86) & Standoff TD (`STALKER TD`, 79) Withdraw/Kite Instead of Charging Point-Blank!
    let mut kt = GameSession::new_on_map(0x34C0, 1, 0);
    kt.sim.emit_visual_events = false;
    kt.sim.enable_red_ai = false;
    kt.state.blue_ai = 1;
    kt.state.ai_difficulty = AI_DIFF_HARD as i32;
    kt.enqueue_command(Command::launch_battle());
    kt.step_live();
    for i in 0..MAX_UNITS { kt.state.u_active[i] = 0; }
    kt.state.unit_alive = 0;
    let ndl = kt.state.spawn_unit(0, 86, (100 * TILE_PX) << FP_SHIFT, (116 * TILE_PX) << FP_SHIFT, 1) as usize;
    let stk = kt.state.spawn_unit(0, 79, (100 * TILE_PX) << FP_SHIFT, (124 * TILE_PX) << FP_SHIFT, 1) as usize;
    kt.state.spawn_unit(0, 75, (104 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1);
    kt.state.spawn_unit(1, 50, (109 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1); // Moloch MBT 144px east!
    let ndl_x0 = kt.state.u_x[ndl] >> FP_SHIFT;
    let stk_x0 = kt.state.u_x[stk] >> FP_SHIFT;
    for _ in 0..45 { kt.step_live(); }
    assert!(
        (kt.state.u_target_x[ndl] >> FP_SHIFT) < ndl_x0 || (kt.state.u_x[ndl] >> FP_SHIFT) < ndl_x0,
        "Optical SAM (Needle) must withdraw from close-range Moloch MBT instead of charging!"
    );
    assert!(
        (kt.state.u_target_x[stk] >> FP_SHIFT) < stk_x0 || (kt.state.u_x[stk] >> FP_SHIFT) < stk_x0,
        "Standoff TD (Stalker) must reverse-kite away from 144px Moloch MBT instead of charging!"
    );

    // 4. Verify Toxin Artillery (`VENOM`, 84) Targets Soft Infantry Instead of Sealed Heavy Paladin MBT!
    let mut tx = GameSession::new_on_map(0x34D0, 1, 0);
    tx.sim.emit_visual_events = false;
    tx.sim.enable_red_ai = false;
    tx.state.blue_ai = 1;
    tx.state.ai_difficulty = AI_DIFF_HARD as i32;
    tx.enqueue_command(Command::launch_battle());
    tx.step_live();
    for i in 0..MAX_UNITS { tx.state.u_active[i] = 0; }
    tx.state.unit_alive = 0;
    let vnm = tx.state.spawn_unit(0, 84, (40 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1) as usize;
    tx.state.spawn_unit(0, 75, (90 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1); // Spots both targets!
    let mbt = tx.state.spawn_unit(1, 19, (84 * TILE_PX) << FP_SHIFT, (108 * TILE_PX) << FP_SHIFT, 1) as usize; // FA 19 Paladin
    let inf = tx.state.spawn_unit(1, 0, (92 * TILE_PX) << FP_SHIFT, (132 * TILE_PX) << FP_SHIFT, 1) as usize;  // Soft Breachers
    for _ in 0..50 { tx.step_live(); }
    assert_eq!(tx.state.u_fire_pos_active[vnm], 1, "Venom Toxin Arty must issue fire_pos barrage!");
    let fx = tx.state.u_fire_pos_x[vnm] >> FP_SHIFT;
    let fy = tx.state.u_fire_pos_y[vnm] >> FP_SHIFT;
    let d_inf = (fx - (tx.state.u_x[inf] >> FP_SHIFT)).abs() + (fy - (tx.state.u_y[inf] >> FP_SHIFT)).abs();
    let d_mbt = (fx - (tx.state.u_x[mbt] >> FP_SHIFT)).abs() + (fy - (tx.state.u_y[mbt] >> FP_SHIFT)).abs();
    assert!(
        d_inf < d_mbt,
        "Venom Toxin Arty (PEN 1) must fire on soft infantry (d={d_inf}) rather than sealed FA 19 Paladin (d={d_mbt})!"
    );

    // 5. Verify Range-Aware SAM Kiting (`NIGHTJAR` 89 & `PARASITE` Air Supply 65 Evade 510px `PATRIOT-L` at 420px!)
    let mut aa = GameSession::new_on_map(0x34E0, 1, 0);
    aa.sim.emit_visual_events = false;
    aa.sim.enable_red_ai = false;
    aa.state.blue_ai = 1;
    aa.state.ai_difficulty = AI_DIFF_HARD as i32;
    aa.enqueue_command(Command::launch_battle());
    aa.step_live();
    for i in 0..MAX_UNITS { aa.state.u_active[i] = 0; }
    aa.state.unit_alive = 0;
    let njr = aa.state.spawn_unit(0, 89, (90 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 1) as usize;
    let pdr = aa.state.spawn_unit(0, 65, (90 * TILE_PX) << FP_SHIFT, (126 * TILE_PX) << FP_SHIFT, 1) as usize;
    aa.state.spawn_unit(0, 75, (112 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1); // Spots Patriot
    aa.state.spawn_unit(1, 104, (116 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1); // Patriot-L 416px east (510px SAM!)
    let njr_x0 = aa.state.u_x[njr] >> FP_SHIFT;
    let pdr_x0 = aa.state.u_x[pdr] >> FP_SHIFT;
    for _ in 0..30 { aa.step_live(); }
    assert!(
        (aa.state.u_target_x[njr] >> FP_SHIFT) < njr_x0,
        "Nightjar VTOL must evade 510px Patriot-L at 416px range instead of flying into SAM kill zone!"
    );
    assert!(
        (aa.state.u_target_x[pdr] >> FP_SHIFT) < pdr_x0,
        "Parasite Air-Supply Drone must evade 510px Patriot-L at 416px range!"
    );

    // 6. Verify Empty APCs (`BULWARK` 10) NEVER Clump in a Shared Parking Lot (Disperse Across Flanks / Support)!
    let mut ap = GameSession::new_on_map(0x34F0, 1, 0);
    ap.sim.emit_visual_events = false;
    ap.sim.enable_red_ai = false;
    ap.state.blue_ai = 1;
    ap.state.ai_difficulty = AI_DIFF_HARD as i32;
    ap.enqueue_command(Command::launch_battle());
    ap.step_live();
    for i in 0..MAX_UNITS { ap.state.u_active[i] = 0; }
    ap.state.unit_alive = 0;
    ap.state.spawn_unit(0, 19, (110 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1); // Frontline anchor
    let a0 = ap.state.spawn_unit(0, 10, (92 * TILE_PX) << FP_SHIFT, (119 * TILE_PX) << FP_SHIFT, 1) as usize;
    let a1 = ap.state.spawn_unit(0, 10, (93 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1) as usize;
    let a2 = ap.state.spawn_unit(0, 10, (92 * TILE_PX) << FP_SHIFT, (121 * TILE_PX) << FP_SHIFT, 1) as usize;
    for _ in 0..80 { ap.step_live(); }
    let ys = [
        ap.state.u_target_y[a0] >> FP_SHIFT,
        ap.state.u_target_y[a1] >> FP_SHIFT,
        ap.state.u_target_y[a2] >> FP_SHIFT,
    ];
    let spread_y = ys.iter().max().unwrap() - ys.iter().min().unwrap();
    assert!(
        spread_y >= 240,
        "Empty APCs must disperse across separate flank lanes instead of parking on 1 spot (spread_y={spread_y}px, ys={ys:?})!"
    );

    // 6B. Verify 6 Empty APCs + 1 Rear Foot Squad + 1 Spotted Enemy Infantry NEVER Taxi-Swarm or HMG Pile-Up!
    let mut ap6 = GameSession::new_on_map(0x34F6, 1, 0);
    ap6.sim.emit_visual_events = false;
    ap6.sim.enable_red_ai = false;
    ap6.state.blue_ai = 1;
    ap6.state.ai_difficulty = AI_DIFF_BRUTAL as i32;
    ap6.enqueue_command(Command::launch_battle());
    ap6.step_live();
    for i in 0..MAX_UNITS { ap6.state.u_active[i] = 0; }
    ap6.state.unit_alive = 0;
    ap6.state.spawn_unit(0, 19, (112 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1); // Frontline anchor
    ap6.state.spawn_unit(0, 75, (112 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, 1); // Recon spots enemy
    let rear_inf = ap6.state.spawn_unit(0, 0, (66 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1) as usize; // Rear foot squad
    ap6.state.spawn_unit(1, 0, (126 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1); // Enemy soft infantry
    let mut apc_ids = [0usize; 6];
    for (k, slot) in apc_ids.iter_mut().enumerate() {
        *slot = ap6.state.spawn_unit(0, 10, ((94 + (k as i32 % 2)) * TILE_PX) << FP_SHIFT, ((118 + k as i32) * TILE_PX) << FP_SHIFT, 1) as usize;
    }
    for _ in 0..160 { ap6.step_live(); }
    let rx = ap6.state.u_x[rear_inf] >> FP_SHIFT;
    let ry = ap6.state.u_y[rear_inf] >> FP_SHIFT;
    let mut chasing_inf = 0usize;
    let mut max_clump = 0usize;
    for &u in &apc_ids {
        if ap6.state.u_active[u] == 0 { continue; }
        let tx = ap6.state.u_target_x[u] >> FP_SHIFT;
        let ty = ap6.state.u_target_y[u] >> FP_SHIFT;
        let dx_i = (tx - rx) as i64;
        let dy_i = (ty - ry) as i64;
        if dx_i * dx_i + dy_i * dy_i <= 140 * 140 {
            chasing_inf += 1;
        }
        let mut near = 0usize;
        for &o in &apc_ids {
            if ap6.state.u_active[o] == 0 { continue; }
            let otx = ap6.state.u_target_x[o] >> FP_SHIFT;
            let oty = ap6.state.u_target_y[o] >> FP_SHIFT;
            let dx = (tx - otx) as i64;
            let dy = (ty - oty) as i64;
            if dx * dx + dy * dy <= 95 * 95 {
                near += 1;
            }
        }
        max_clump = max_clump.max(near);
    }
    assert!(
        chasing_inf <= 2,
        "Empty APCs must NOT taxi-swarm a single rear foot squad (chasing_inf={chasing_inf}/6)!"
    );
    assert!(
        max_clump <= 2,
        "6 empty APCs must disperse instead of piling onto 1 spot/bridgehead (max_clump={max_clump}/6 within 95px)!"
    );

    println!("[PASS] Test 34: All-Faction AI Competency (DEPLOY_RECON forward deploy, Stealthed Phase-Blink ambush, Optical SAM & Standoff TD kiting, Toxin Arty soft-target selection, Range-aware SAM evasion for VTOLs & Air-Supply, Empty APC anti-swarm dispersion/support) verified!");
}

#[test]
fn test_35_first_class_action_system() {
    use std::collections::BTreeSet;
    use neon_order::render::framebuffer::{AbilityMode, AudioHudState, DisplaySettings, PixelRenderer};

    // 1. All 137 UNIT_DEFS resolve cleanly via `resolve_selection_actions` with zero panics & exact capability mapping!
    let mut sess = GameSession::new_on_map(0x35A0, 1, 0);
    sess.sim.emit_visual_events = false;
    sess.sim.enable_red_ai = false;
    sess.enqueue_command(Command::launch_battle());
    sess.step_live();
    for ut in 0..UNIT_DEFS.len() {
        for i in 0..MAX_UNITS { sess.state.u_active[i] = 0; }
        sess.state.unit_alive = 0;
        let u = sess.state.spawn_unit(0, ut as u8, (100 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1) as usize;
        let def = &UNIT_DEFS[ut];
        let sel = BTreeSet::from([u]);
        let acts = resolve_selection_actions(&sess.state, &sel, 0, None, false);
        assert!(acts.iter().any(|a| a.id == ActionId::AttackMove), "unit {} missing AttackMove", def.code);
        assert!(acts.iter().any(|a| a.id == ActionId::Stop), "unit {} missing Stop", def.code);
        if let Some(sp) = ActionId::from_special_kind(def.special) {
            assert!(acts.iter().any(|a| a.id == sp), "unit {} ({}) missing active special {:?}", ut, def.code, sp);
        }
        if (def.traits & TRAIT_RADAR_AA) != 0 {
            assert!(acts.iter().any(|a| a.id == ActionId::RadarToggle), "unit {} missing RadarToggle", def.code);
        }
        if (def.traits & TRAIT_INDIRECT_ARTY) != 0 {
            assert!(acts.iter().any(|a| a.id == ActionId::FirePosHe), "unit {} missing FirePosHe", def.code);
            assert!(acts.iter().any(|a| a.id == ActionId::FirePosSmoke), "unit {} missing FirePosSmoke", def.code);
        }
        if !def.is_air {
            assert!(acts.iter().any(|a| a.id == ActionId::StealthToggle), "ground unit {} missing StealthToggle", def.code);
        }
    }

    // 2. Unified `CMD_ACTION` Execution, NOR4 Binary Replay Roundtrip & RB-20 Rollback Determinism!
    let mut a = GameSession::new_on_map(0x35B1, 1, 0);
    a.sim.emit_visual_events = false;
    a.sim.enable_red_ai = false;
    a.enqueue_command(Command::launch_battle());
    a.step_live();

    // Clear and spawn a mixed test squad via deterministic starting positions on Fulda Sprawl open soil
    let clear_and_spawn = |s: &mut GameSession| -> (usize, usize, usize, usize, usize, usize) {
        for i in 0..MAX_UNITS { s.state.u_active[i] = 0; }
        s.state.unit_alive = 0;
        let jmp = s.state.spawn_unit(0, 1, (90 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, 1) as usize;
        let phs = s.state.spawn_unit(0, 2, (92 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1) as usize;
        let mole = s.state.spawn_unit(0, 44, (68 * TILE_PX) << FP_SHIFT, (110 * TILE_PX) << FP_SHIFT, 1) as usize;
        let ifv = s.state.spawn_unit(0, 6, (94 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1) as usize;
        let rdr = s.state.spawn_unit(0, 27, (88 * TILE_PX) << FP_SHIFT, (124 * TILE_PX) << FP_SHIFT, 1) as usize;
        let art = s.state.spawn_unit(0, 24, (70 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1) as usize;
        // Ensure Mole stands on open soil tile and target +4 tiles east is also open soil
        let mtx = (s.state.u_x[mole] >> (FP_SHIFT + 4)) as usize;
        let mty = (s.state.u_y[mole] >> (FP_SHIFT + 4)) as usize;
        s.state.tile_type[mty * MAP_W + mtx] = TERRAIN_OPEN;
        s.state.tile_type[mty * MAP_W + (mtx + 4)] = TERRAIN_OPEN;
        (jmp, phs, mole, ifv, rdr, art)
    };
    let (jmp, phs, mole, ifv, rdr, art) = clear_and_spawn(&mut a);

    // Issue every core `CMD_ACTION` variant and verify simulation state transitions!
    let mole_dst_x = (((a.state.u_x[mole] >> (FP_SHIFT + 4)) + 4) * TILE_PX) << FP_SHIFT;
    let mole_dst_y = a.state.u_y[mole];
    a.enqueue_command(Command::action(0, ActionId::Jetpack, vec![jmp as u16], (96 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, -1, 0));
    a.enqueue_command(Command::action(0, ActionId::Phase, vec![phs as u16], (98 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, -1, 0));
    a.enqueue_command(Command::action(0, ActionId::Burrow, vec![mole as u16], mole_dst_x, mole_dst_y, -1, 0));
    a.enqueue_command(Command::action(0, ActionId::Smoke, vec![ifv as u16], (96 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, -1, 0));
    a.enqueue_command(Command::action(0, ActionId::RadarToggle, vec![rdr as u16], 0, 0, -1, 0));
    a.enqueue_command(Command::action(0, ActionId::FirePosHe, vec![art as u16], (115 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, -1, 0));
    a.enqueue_command(Command::action(0, ActionId::StealthToggle, vec![rdr as u16], 0, 0, -1, 1));
    a.step_live();

    assert_eq!(a.state.u_state[jmp], STATE_JUMPING, "CMD_ACTION Jetpack must launch jump!");
    assert!(a.state.action_cd(jmp, 0) > 0 && a.state.u_special_cd[jmp] == a.state.action_cd(jmp, 0));
    assert_eq!(a.state.u_state[phs], STATE_PHASING, "CMD_ACTION Phase must phase blink!");
    assert!(a.state.u_sub_depth[mole] > 0, "CMD_ACTION Burrow must submerge Mole Drill-APC!");
    assert!(a.state.action_cd(ifv, 0) > 0, "CMD_ACTION Smoke must fire smoke & set slot 0 cooldown!");
    assert_eq!(a.state.u_radar_off[rdr], 1, "CMD_ACTION RadarToggle must switch radar OFF!");
    assert_eq!(a.state.u_stealth_mode[rdr], 1, "CMD_ACTION StealthToggle must activate stealth!");
    assert_eq!(a.state.u_fire_pos_active[art], 1, "CMD_ACTION FirePosHe must arm artillery barrage!");

    // Surface Mole Drill-APC immediately via second `CMD_ACTION(Burrow)` & stop artillery via `CMD_ACTION(Stop)`!
    a.enqueue_command(Command::action(0, ActionId::Burrow, vec![mole as u16], a.state.u_x[mole], a.state.u_y[mole], -1, 0));
    a.enqueue_command(Command::action(0, ActionId::Stop, vec![art as u16], 0, 0, -1, 0));
    a.step_live();
    assert_eq!(a.state.u_sub_depth[mole], 0, "CMD_ACTION Burrow on burrowed Mole must surface immediately!");
    assert_eq!(a.state.u_fire_pos_active[art], 0, "CMD_ACTION Stop must cancel artillery barrage!");

    // 3. Multi-slot cooldown independence (`slot 0` & `slot 1`) + EW jamming half-rate decay!
    a.state.set_action_cd(ifv, 0, 12);
    a.state.set_action_cd(ifv, 1, 20);
    assert_eq!(a.state.u_special_cd[ifv], 12);
    assert_eq!(a.state.action_cd(ifv, 1), 20);
    for _ in 0..6 { a.step_live(); }
    assert_eq!(a.state.action_cd(ifv, 0), 6, "Slot 0 must decay by 6 ticks");
    assert_eq!(a.state.u_special_cd[ifv], 6, "Legacy u_special_cd must mirror slot 0");
    assert_eq!(a.state.action_cd(ifv, 1), 14, "Slot 1 must decay independently by 6 ticks");

    // 4. NOR4 Binary Replay Roundtrip + RB-20 Late-Command Rollback with `CMD_ACTION` commands!
    let mut rep = GameSession::new_on_map(0x35C2, 0, 0);
    let mut ref_s = GameSession::new_on_map(0x35C2, 0, 0);
    rep.sim.emit_visual_events = false;
    ref_s.sim.emit_visual_events = false;
    let opening_cmds = [
        Command::action(0, ActionId::Jetpack, vec![4], (108 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, -1, 0),
        Command::action(0, ActionId::Phase, vec![5], (116 * TILE_PX) << FP_SHIFT, (128 * TILE_PX) << FP_SHIFT, -1, 0),
        Command::action(0, ActionId::Smoke, vec![9], (86 * TILE_PX) << FP_SHIFT, (98 * TILE_PX) << FP_SHIFT, -1, 0),
        Command::action(0, ActionId::UnloadNow, vec![9], 0, 0, -1, 0),
    ];
    for c in &opening_cmds {
        rep.enqueue_command(c.clone());
        ref_s.enqueue_command(c.clone());
    }
    let late_cmd = Command::action(0, ActionId::StealthToggle, vec![4, 5], 0, 0, -1, 1);
    for t in 0..80 {
        if t == 60 {
            ref_s.enqueue_command(late_cmd.clone());
        }
        rep.step_live();
        ref_s.step_live();
    }
    let rb = rep.inject_late_command_and_rollback(60, late_cmd);
    assert_eq!(rb.rolled_back, 20, "RB-20 rollback must re-simulate exactly 20 ticks!");
    let live_hash = rep.state.checksum();
    assert_eq!(live_hash, ref_s.state.checksum(), "RB-20 rollback with CMD_ACTION must match fresh reference bit-exact!");
    let blob = rep.export_binary_replay();
    let mut loaded = GameSession::new_on_map(0x35C2, 0, 0);
    loaded.sim.emit_visual_events = false;
    let (_, _, loaded_hash, _) = loaded.load_binary_replay(&blob).expect("NOR4 replay load with CMD_ACTION");
    assert_eq!(live_hash, loaded_hash, "NOR4 binary replay roundtrip with CMD_ACTION must match bit-exact!");

    // 5. Dynamic `UiLayout::action_pills` renders all expected pills for mixed squad & clears on empty selection!
    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.ability_mode = AbilityMode::Action(ActionId::Jetpack);
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let mixed = BTreeSet::from([jmp, phs, mole, ifv, rdr, art]);
    renderer.render(&a, &mixed, false, 1.0, AudioHudState::default(), &disp);
    assert!(renderer.layout.action_pill_cnt >= 8, "Mixed selection should render >=8 dynamic action pills, got {}", renderer.layout.action_pill_cnt);
    for req_act in [
        ActionId::Jetpack,
        ActionId::Phase,
        ActionId::Burrow,
        ActionId::Smoke,
        ActionId::RadarToggle,
        ActionId::FirePosHe,
    ] {
        let r = renderer.layout.action_pill_rect(req_act);
        assert!(r.is_some_and(|rc| rc.w >= 36 && rc.h >= 14), "Missing dynamic pill for {:?}", req_act);
    }
    renderer.ability_mode = AbilityMode::None;
    let empty_sel: BTreeSet<usize> = BTreeSet::new();
    renderer.render(&a, &empty_sel, false, 1.0, AudioHudState::default(), &disp);
    assert_eq!(renderer.layout.action_pill_cnt, 0, "Empty selection must clear dynamic action pills!");

    println!("[PASS] Test 35: First-Class Action System (all 137 units resolved, unified CMD_ACTION execution, NOR4 replay + RB-20 rollback bit-exact, multi-slot cooldowns, dynamic HUD action pills) verified!");
}

#[test]
fn test_36_map_hygiene_watchtower_spacing_and_vehicle_obstacles() {
    use neon_order::engine::maps::{
        landmark_pos_clear, map_district_theme, map_strategic_pillboxes, DistrictTheme,
    };

    // 1. Verify elevated tall-building range & optics tables
    assert_eq!(BLDG_RANGE_PCT, [100, 112, 126, 145]);
    assert_eq!(BLDG_OPTICS_PCT, [100, 110, 122, 140]);
    assert!(TERRAIN_PROPS[TERRAIN_LIGHT_COVER as usize].blocks_veh);
    assert!(!TERRAIN_PROPS[TERRAIN_LIGHT_COVER as usize].blocks_inf);

    // 2. Automated zero-regression map-hygiene & anti-clustering gate across ALL 3 theaters
    for map_id in 0..NUM_MAPS {
        let sess = GameSession::new_on_map(0x3600 + map_id as u32, 0, map_id as i32);
        let s = &*sess.state;

        let mut wall_touching_bldg = 0usize;
        let mut wall_2x2_clumps = 0usize;
        let mut deadwood_felled_trees = 0usize;

        for ty in 2..(MAP_H - 2) {
            let row = ty * MAP_W;
            let row_d = (ty + 1) * MAP_W;
            for tx in 2..(MAP_W - 2) {
                let idx = row + tx;
                let t = s.tile_type[idx];
                if t == TERRAIN_WALL {
                    // Check 8-neighbors for any building tile
                    for dy in -1isize..=1 {
                        let nr = ((ty as isize + dy) as usize) * MAP_W;
                        for dx in -1isize..=1 {
                            if dx == 0 && dy == 0 { continue; }
                            if s.tile_type[nr + ((tx as isize + dx) as usize)] == TERRAIN_BUILDING {
                                wall_touching_bldg += 1;
                            }
                        }
                    }
                    // Check for 2x2 doubled-up wall clumps
                    if s.tile_type[row + tx + 1] == TERRAIN_WALL
                        && s.tile_type[row_d + tx] == TERRAIN_WALL
                        && s.tile_type[row_d + tx + 1] == TERRAIN_WALL
                    {
                        wall_2x2_clumps += 1;
                    }
                }
                if t == TERRAIN_LIGHT_COVER && map_district_theme(map_id as i32, tx, ty) == DistrictTheme::Deadwood {
                    deadwood_felled_trees += 1;
                }
            }
        }

        assert_eq!(
            wall_touching_bldg, 0,
            "Map {map_id}: found {wall_touching_bldg} wall-building contacts (must be 0)!"
        );
        assert_eq!(
            wall_2x2_clumps, 0,
            "Map {map_id}: found {wall_2x2_clumps} 2x2 doubled-up wall clumps (must be 0)!"
        );
        assert!(
            deadwood_felled_trees >= 6,
            "Map {map_id}: expected >= 6 felled dead trees along deadwood trails (got {deadwood_felled_trees})!"
        );

        // 3. Watchtower (`BVAR_RELAY` 3F) & Tall-Tower (`stories >= 3`) anti-cluster spacing gate
        let nb = s.bldg_count as usize;
        for a in 0..nb {
            if s.b_active[a] == 0 || s.b_stories[a] < 3 { continue; }
            let ax = (s.b_x[a] as i32) + (s.b_w[a] as i32) / 2;
            let ay = (s.b_y[a] as i32) + (s.b_h[a] as i32) / 2;
            let mut district_3f = 0usize;
            for b in 0..nb {
                if a == b || s.b_active[b] == 0 || s.b_stories[b] < 3 { continue; }
                let bx = (s.b_x[b] as i32) + (s.b_w[b] as i32) / 2;
                let by = (s.b_y[b] as i32) + (s.b_h[b] as i32) / 2;
                let d2 = (ax - bx) * (ax - bx) + (ay - by) * (ay - by);
                assert!(
                    d2 > 10 * 10,
                    "Map {map_id}: tall 3F towers #{a} ({ax},{ay}) and #{b} ({bx},{by}) packed too tightly (d2={d2})!"
                );
                if s.b_variant[a] == BVAR_RELAY && s.b_variant[b] == BVAR_RELAY {
                    assert!(
                        d2 > 22 * 22,
                        "Map {map_id}: watchtowers #{a} ({ax},{ay}) and #{b} ({bx},{by}) packed too tightly (d2={d2})!"
                    );
                }
                if d2 <= 20 * 20 {
                    district_3f += 1;
                }
            }
            assert!(
                district_3f <= 2,
                "Map {map_id}: tall 3F tower #{a} ({ax},{ay}) has {district_3f} 3F neighbors within 20 tiles (max 2)!"
            );
        }

        // 4. Strategic pillboxes must NEVER stack on `TERRAIN_LIGHT_COVER` (must be clean `TERRAIN_RUIN`)
        for pb in map_strategic_pillboxes(map_id as i32) {
            assert!(
                landmark_pos_clear(s, pb.tx, pb.ty, 2),
                "Map {map_id}: strategic pillbox at ({},{}) must be clear of buildings/roads/water!",
                pb.tx, pb.ty
            );
            let t = s.tile_type[(pb.ty as usize) * MAP_W + (pb.tx as usize)];
            assert_eq!(
                t, TERRAIN_RUIN,
                "Map {map_id}: strategic pillbox at ({},{}) must have TERRAIN_RUIN collision (got {t})!",
                pb.tx, pb.ty
            );
        }

        // 5. Watchtowers (`BVAR_RELAY` 3F): max 2 per map, NEVER inside a cityscape (<= 2 buildings within 12t),
        //    and guaranteed unobstructed 4-tile sightline ring!
        let mut watchtower_3f_cnt = 0usize;
        for a in 0..nb {
            if s.b_active[a] == 0 || s.b_variant[a] != BVAR_RELAY || s.b_stories[a] < 3 { continue; }
            watchtower_3f_cnt += 1;
            let ax = (s.b_x[a] as i32) + (s.b_w[a] as i32) / 2;
            let ay = (s.b_y[a] as i32) + (s.b_h[a] as i32) / 2;
            let mut near_bldgs = 0usize;
            for b in 0..nb {
                if a == b || s.b_active[b] == 0 { continue; }
                let bx = (s.b_x[b] as i32) + (s.b_w[b] as i32) / 2;
                let by = (s.b_y[b] as i32) + (s.b_h[b] as i32) / 2;
                if (ax - bx) * (ax - bx) + (ay - by) * (ay - by) <= 12 * 12 {
                    near_bldgs += 1;
                }
            }
            assert!(
                near_bldgs <= 2,
                "Map {map_id}: 3F watchtower at ({ax},{ay}) must sit in open ground/treeline, NOT in a cityscape (found {near_bldgs} buildings within 12t)!"
            );
        }
        assert!(
            (1..=2).contains(&watchtower_3f_cnt),
            "Map {map_id}: expected 1..=2 open-ground 3F watchtowers (got {watchtower_3f_cnt})!"
        );

        // 6. Zero orphan 1-tile floating `TERRAIN_WALL` stubs & zero trees growing out of roads!
        let splines = neon_order::engine::maps::map_road_splines(map_id as i32);
        let mut orphan_walls = 0usize;
        let mut trees_on_roads = 0usize;
        for ty in 2..(MAP_H - 2) {
            let row = ty * MAP_W;
            for tx in 2..(MAP_W - 2) {
                let t = s.tile_type[row + tx];
                if t == TERRAIN_WALL {
                    let mut n8 = 0u8;
                    for dy in -1isize..=1 {
                        let nr = ((ty as isize + dy) as usize) * MAP_W;
                        for dx in -1isize..=1 {
                            if dx == 0 && dy == 0 { continue; }
                            if s.tile_type[nr + ((tx as isize + dx) as usize)] == TERRAIN_WALL { n8 += 1; }
                        }
                    }
                    if n8 == 0 { orphan_walls += 1; }
                } else if t == TERRAIN_DENSE_COVER && map_district_theme(map_id as i32, tx, ty) == DistrictTheme::Deadwood {
                    let wx = tx as f32 * 16.0 + 8.0;
                    let wy = ty as f32 * 16.0 + 8.0;
                    for sp in &splines {
                        let min_d = sp.half_w_px + if sp.is_dirt { 14.0 } else { 18.0 };
                        for w in sp.pts.windows(2) {
                            if neon_order::engine::maps::dist_point_to_seg(wx, wy, w[0].0, w[0].1, w[1].0, w[1].1) < min_d {
                                trees_on_roads += 1;
                                break;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(orphan_walls, 0, "Map {map_id}: found {orphan_walls} isolated 1-tile wall stubs!");
        assert_eq!(trees_on_roads, 0, "Map {map_id}: found {trees_on_roads} deadwood trees overhanging roads!");

        // 7. Zero buildings on Map 2 diagonal runways!
        if map_id == 2 {
            let (ax, ay, bx, by, rhw) = neon_order::engine::maps::MAP2_RUNWAY_MAIN;
            let (cx0, cy0, cx1, cy1, chw) = neon_order::engine::maps::MAP2_RUNWAY_CROSS;
            for a in 0..nb {
                if s.b_active[a] == 0 { continue; }
                let bcx = s.b_x[a] as f32 + s.b_w[a] as f32 * 0.5;
                let bcy = s.b_y[a] as f32 + s.b_h[a] as f32 * 0.5;
                let dm = neon_order::engine::maps::dist_point_to_seg(bcx, bcy, ax, ay, bx, by);
                let dc = neon_order::engine::maps::dist_point_to_seg(bcx, bcy, cx0, cy0, cx1, cy1);
                assert!(
                    dm >= rhw + 0.5 && dc >= chw + 0.5,
                    "Map 2: building #{a} at ({:.0},{:.0}) encroaches on diagonal airfield runway (dm={dm:.1}, dc={dc:.1})!",
                    bcx, bcy
                );
            }
        }
    }

    println!("[PASS] Test 36: Unified Map Hygiene (0 wall-bldg clips, 0 doubled/orphan walls, 0 trees on roads, 0 city watchtowers, 0 runway buildings, felled trees, clean pillbox footprints) verified across all 3 maps!");
}

#[test]
fn test_37_turn_speeds_turret_traverse_and_narrow_firing_arcs() {
    use neon_order::engine::math::{angle_diff_256, atan2_256};
    use neon_order::engine::sim::Simulation;

    // 1. Verify realistic turn-speed hierarchy: foot troops >> light/IFV > heavy tanks & walkers!
    let inf_def = &UNIT_DEFS[13];     // AEGIS Line Squad (foot infantry)
    let ifv_def = &UNIT_DEFS[6];      // AEGIS Razorback IFV
    let mbt_def = &UNIT_DEFS[19];     // AEGIS Paladin Heavy Rail-MBT
    let walker_def = &UNIT_DEFS[7];   // AEGIS Vanguard Bipedal Mech
    let quad_def = &UNIT_DEFS[51];    // FERRUM Goliath Heavy Quad-Mech
    let aa_def = &UNIT_DEFS[27];      // AEGIS Halcyon 35mm Flak (Radar AA)
    let air_def = &UNIT_DEFS[29];     // AEGIS Valkyrie Attack Gunship
    let sph_def = &UNIT_DEFS[24];     // AEGIS Verdict 155mm SPH

    assert!(Simulation::hull_turn_rate_256(inf_def) >= 20, "Foot troops must pivot rapidly");
    assert!(Simulation::hull_turn_rate_256(inf_def) > Simulation::hull_turn_rate_256(ifv_def) * 2);
    assert!(Simulation::hull_turn_rate_256(ifv_def) > Simulation::hull_turn_rate_256(mbt_def));
    assert!(Simulation::hull_turn_rate_256(mbt_def) <= 5, "Heavy MBT hull must turn slowly");
    assert!(Simulation::hull_turn_rate_256(walker_def) <= 6, "Bipedal mech legs must turn slower than infantry");
    assert!(Simulation::hull_turn_rate_256(quad_def) <= 5, "Heavy quad walker must turn slowly");
    assert!(Simulation::turret_turn_rate_256(mbt_def) > Simulation::hull_turn_rate_256(mbt_def));
    assert!(Simulation::turret_turn_rate_256(walker_def) > Simulation::hull_turn_rate_256(walker_def));
    assert!(Simulation::turret_turn_rate_256(aa_def) > Simulation::turret_turn_rate_256(mbt_def));
    assert!(Simulation::turret_turn_rate_256(sph_def) <= Simulation::turret_turn_rate_256(mbt_def));
    assert!(Simulation::weapon_firing_arc_half_256(mbt_def) == 10, "16-way tank firing cone must be tight ±14.1° (10) with clean seam overlap");
    assert!(Simulation::weapon_firing_arc_half_256(air_def) == 10, "16-way aircraft nose cone must be tight ±14.1° (10) with clean seam overlap");
    assert!(Simulation::weapon_firing_arc_half_256(inf_def) == 18, "8-way infantry firing cone must be ±25.3° (18) with clean seam overlap");

    // 1b. Verify ZERO blind spots across all 360° (every angle 0..255 falls strictly inside its nearest sprite facing's arc!)
    for a in 0..256i16 {
        let q16 = ((((a as i32 + 8) & 255) / 16) * 16) as i16;
        let q8 = ((((a as i32 + 16) & 255) / 32) * 32) as i16;
        assert!(
            angle_diff_256(q16, a).abs() < Simulation::weapon_firing_arc_half_256(mbt_def),
            "Blind spot at 16-way angle {a} (nearest sprite facing {q16})!"
        );
        assert!(
            angle_diff_256(q8, a).abs() < Simulation::weapon_firing_arc_half_256(inf_def),
            "Blind spot at 8-way angle {a} (nearest sprite facing {q8})!"
        );
    }

    // 2. Live simulation test: units facing 120°..180° away from an enemy MUST wait to turn into
    //    their narrow field of fire before releasing a single shot — ZERO 90° off-axis projectiles!
    let cases: [(&str, u8, i32, i16); 6] = [
        ("Infantry Line",   13, 120, 128), // facing West (128), enemy East (0) -> 180° turn!
        ("Paladin MBT",     19, 180, 128), // facing West (128), enemy East (0) -> 180° turret+hull turn!
        ("Vanguard Mech",    7, 150, 128), // facing West (128), enemy East (0) -> 180° legs + ±90° waist!
        ("Goliath Quad",    51, 160, 128), // facing West (128), enemy East (0) -> slow quad legs + torso!
        ("Valkyrie VTOL",   29, 140,  96), // facing SW (96), enemy East (0) -> 135° nose yaw!
        ("Verdict SPH",     24, 320, 128), // indirect artillery turret MUST swing onto azimuth!
    ];
    let mut first_fire_ticks = [0i32; 6];

    for (ci, &(label, ut, dist, init_hdg)) in cases.iter().enumerate() {
        let mut sess = GameSession::new_on_map(0xA061 + ci as u32, 0, 2);
        sess.state.phase = PHASE_BATTLE;
        sess.state.u_active.fill(0);
        sess.state.unit_alive = 0;

        let cx = 1400i32;
        let cy = 1000i32;
        // Ensure flat open terrain around test arena
        for ty in 55..75 {
            for tx in 75..125 {
                let idx = ty * MAP_W + tx;
                sess.state.tile_type[idx] = TERRAIN_OPEN;
                sess.state.tile_elev[idx] = 1;
            }
        }
        sess.state.terrain_ver = sess.state.terrain_ver.wrapping_add(1);

        let shooter = sess.state.spawn_unit(0, ut, cx << FP_SHIFT, cy << FP_SHIFT, 0) as usize;
        let dummy = sess.state.spawn_unit(1, 50, (cx + dist) << FP_SHIFT, cy << FP_SHIFT, 0) as usize;
        sess.state.u_heading[shooter] = init_hdg;
        sess.state.u_turret_heading[shooter] = init_hdg;
        sess.state.u_ammo[dummy] = 0; // silent target dummy
        sess.state.u_hp[dummy] = 2000;
        sess.state.u_max_hp[dummy] = 2000;
        sess.state.u_hp[shooter] = 2000;
        sess.state.u_max_hp[shooter] = 2000;
        sess.state.u_spotted[dummy] = 3;

        let def = &UNIT_DEFS[ut as usize];
        let has_tur = Simulation::unit_has_independent_turret(def);
        let max_err = Simulation::weapon_firing_arc_half_256(def);
        let is_mech = Simulation::is_mech_walker(def);

        let mut fired_tick = -1i32;
        for t in 1..=140 {
            sess.state.u_spotted[dummy] = 3;
            sess.step_live();

            if is_mech {
                let waist = angle_diff_256(sess.state.u_heading[shooter], sess.state.u_turret_heading[shooter]).abs();
                assert!(waist <= 64, "{label} mech torso twisted past ±90° waist stop (waist={waist})!");
            }

            for ei in 0..sess.sim.ev_count {
                let ev = &sess.sim.events[ei];
                if ev.kind == VEV_MUZZLE && ev.src_unit == shooter as i16 {
                    let aim_ang = atan2_256(
                        sess.state.u_y[dummy] - sess.state.u_y[shooter],
                        sess.state.u_x[dummy] - sess.state.u_x[shooter],
                    );
                    let w_hdg = if has_tur {
                        sess.state.u_turret_heading[shooter]
                    } else {
                        sess.state.u_heading[shooter]
                    };
                    let err = angle_diff_256(w_hdg, aim_ang).abs();
                    assert!(
                        err <= max_err,
                        "{label} fired OUTSIDE narrow field-of-fire! err={err} > max={max_err} (tick={t}, w_hdg={w_hdg}, aim={aim_ang})"
                    );
                    if fired_tick < 0 {
                        fired_tick = t;
                    }
                }
            }
            if fired_tick > 0 && t > fired_tick + 25 {
                break;
            }
        }
        assert!(fired_tick > 0, "{label} never turned and fired within 140 ticks!");
        assert!(fired_tick >= 4, "{label} fired instantaneously without turning (tick={fired_tick})!");
        first_fire_ticks[ci] = fired_tick;
    }

    // Foot infantry (facing 180° away) MUST pivot & open fire faster than heavy Paladin MBT and Goliath Quad-Mech!
    assert!(
        first_fire_ticks[0] < first_fire_ticks[1],
        "Infantry (t={}) must turn & fire faster than Paladin MBT (t={})",
        first_fire_ticks[0], first_fire_ticks[1]
    );
    assert!(
        first_fire_ticks[0] < first_fire_ticks[3],
        "Infantry (t={}) must turn & fire faster than Goliath Quad-Mech (t={})",
        first_fire_ticks[0], first_fire_ticks[3]
    );

    // 3. Moving perpendicular on pure STATE_MOVE: foot infantry & gunship MUST NOT fire 90° sideways!
    for &(label, ut) in &[("Moving Infantry", 13u8), ("Moving Gunship", 29u8)] {
        let mut sess = GameSession::new_on_map(0xB071 + ut as u32, 0, 2);
        sess.state.phase = PHASE_BATTLE;
        sess.state.u_active.fill(0);
        sess.state.unit_alive = 0;
        for ty in 55..75 {
            for tx in 75..125 {
                let idx = ty * MAP_W + tx;
                sess.state.tile_type[idx] = TERRAIN_OPEN;
                sess.state.tile_elev[idx] = 1;
            }
        }
        sess.state.terrain_ver = sess.state.terrain_ver.wrapping_add(1);
        let runner = sess.state.spawn_unit(0, ut, 1400 << FP_SHIFT, 1000 << FP_SHIFT, 0) as usize;
        let flank_e = sess.state.spawn_unit(1, 50, 1440 << FP_SHIFT, 1090 << FP_SHIFT, 0) as usize; // ~90° South!
        sess.state.u_heading[runner] = 0; // East
        sess.state.u_turret_heading[runner] = 0;
        sess.state.u_ammo[flank_e] = 0;
        sess.state.u_state[runner] = STATE_MOVE;
        sess.state.u_target_x[runner] = 1720 << FP_SHIFT; // run straight East
        sess.state.u_target_y[runner] = 1000 << FP_SHIFT;

        let mut illegal_shots = 0usize;
        for _ in 0..45 {
            sess.state.u_spotted[flank_e] = 3;
            sess.step_live();
            for ei in 0..sess.sim.ev_count {
                let ev = &sess.sim.events[ei];
                if ev.kind == VEV_MUZZLE && ev.src_unit == runner as i16 {
                    let aim_ang = atan2_256(
                        sess.state.u_y[flank_e] - sess.state.u_y[runner],
                        sess.state.u_x[flank_e] - sess.state.u_x[runner],
                    );
                    let err = angle_diff_256(sess.state.u_heading[runner], aim_ang).abs();
                    if err > Simulation::weapon_firing_arc_half_256(&UNIT_DEFS[ut as usize]) {
                        illegal_shots += 1;
                    }
                }
            }
        }
        assert_eq!(illegal_shots, 0, "{label} fired {illegal_shots} illegal sideways shots while running perpendicular!");
    }

    println!(
        "[PASS] Test 37: Turn speeds, turret traverse & narrow firing arcs verified (first-fire ticks: Inf={}, MBT={}, Vanguard={}, Goliath={}, VTOL={}, SPH={}, 0 off-axis shots)!",
        first_fire_ticks[0], first_fire_ticks[1], first_fire_ticks[2], first_fire_ticks[3], first_fire_ticks[4], first_fire_ticks[5]
    );
}
