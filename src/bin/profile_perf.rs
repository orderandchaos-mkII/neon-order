// ============================================================================
// NEON ORDER — Comprehensive Performance Profiler (BEFORE / AFTER Benchmark)
// Run: cargo run --release --bin profile_perf
// ============================================================================

use std::collections::BTreeSet;
use std::hint::black_box;
use std::time::Instant;

use neon_order::engine::maps::map_road_splines;
use neon_order::engine::math::FP_SHIFT;
use neon_order::engine::replay::GameSession;
use neon_order::engine::state::{SimState, STATE_BYTE_SIZE};
use neon_order::engine::types::*;
use neon_order::render::framebuffer::{
    AudioHudState, DisplaySettings, PixelRenderer, ISO_H, ISO_H_HI, ISO_ORIGIN_X, ISO_ORIGIN_Y,
    ISO_W, ISO_W_HI,
};
use neon_order::render::landscape::{patch_rubble_tile_2x, render_continuous_iso_terrain};
use neon_order::render::sprites::SpriteAtlas;
use neon_order::render::textures::GroundTextureBank;

struct Stats {
    mean: f64,
    p50: f64,
    p95: f64,
    max: f64,
}

fn summarize(samples: &[f64]) -> Stats {
    let mut v = samples.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    let mean = v.iter().sum::<f64>() / (n.max(1) as f64);
    let p50 = v[n / 2];
    let p95 = v[((n * 95) / 100).min(n.saturating_sub(1))];
    let max = *v.last().unwrap_or(&0.0);
    Stats { mean, p50, p95, max }
}

fn setup_combat_scene() -> (GameSession, BTreeSet<usize>) {
    let mut sess = GameSession::new_on_map(0x9999_0001, 3, 0);
    sess.sim.emit_visual_events = true;
    sess.enqueue_command(Command::stress_test(0, 165));
    sess.step_live();
    for _ in 0..45 {
        sess.step_live();
    }

    // Add 6 active volumetric smoke clouds near the central frontline (center of Map 0 ~ 120,120)
    let smoke_coords = [
        (114, 116, 62i16),
        (118, 120, 68),
        (123, 118, 60),
        (127, 122, 66),
        (116, 125, 58),
        (122, 113, 64),
    ];
    let mut s_cnt = 0i32;
    for (i, &(tx, ty, rad)) in smoke_coords.iter().enumerate() {
        sess.state.s_active[i] = 1;
        sess.state.s_x[i] = (tx * TILE_PX) << FP_SHIFT;
        sess.state.s_y[i] = (ty * TILE_PX) << FP_SHIFT;
        sess.state.s_radius[i] = rad;
        sess.state.s_ttl[i] = 300;
        s_cnt += 1;
    }
    sess.state.smoke_alive = s_cnt;

    // Add 6 active ground fires near combat zone
    for i in 0..6usize {
        sess.state.f_active[i] = 1;
        sess.state.f_x[i] = ((112 + (i as i32) * 3) * TILE_PX) << FP_SHIFT;
        sess.state.f_y[i] = ((115 + ((i as i32 & 1) * 7)) * TILE_PX) << FP_SHIFT;
        sess.state.f_radius[i] = 28;
        sess.state.f_ttl[i] = 240;
    }
    sess.state.fire_alive = 6;

    // Select 12 active Blue units (exercises selected-unit FOV overlay + HUD roster)
    let mut selected = BTreeSet::new();
    for i in 0..MAX_UNITS {
        if sess.state.u_active[i] != 0 && sess.state.u_team[i] == 0 {
            selected.insert(i);
            if selected.len() >= 12 {
                break;
            }
        }
    }

    (sess, selected)
}

fn inject_explosions(sess: &mut GameSession, renderer: &mut PixelRenderer) {
    let cx = 120 * TILE_PX;
    let cy = 119 * TILE_PX;
    sess.sim.ev_count = 8;
    for k in 0..8usize {
        let ox = ((k as i32 % 4) - 2) * 42;
        let oy = ((k as i32 / 4) * 2 - 1) * 34;
        sess.sim.events[k] = VisualEvent {
            kind: VEV_EXPLOSION,
            team: (k & 1) as u8,
            x0: (cx + ox) as i16,
            y0: (cy + oy) as i16,
            x1: 28,
            y1: UTYPE_WALKER as i16,
            val: 0,
            src_unit: -1,
            text: "",
        };
    }
    renderer.ingest_events(&sess.sim, &sess.state);
}

fn main() {
    println!("========================================================================");
    println!("  NEON ORDER — PERFORMANCE PROFILE BENCHMARK");
    println!("========================================================================");

    // ------------------------------------------------------------------------
    // 1. STARTUP & MAP-LOAD BAKING
    // ------------------------------------------------------------------------
    println!("\n[1] STARTUP & MAP-LOAD BAKING");

    let t0 = Instant::now();
    let atlas = SpriteAtlas::new();
    let atlas_ms = t0.elapsed().as_secs_f64() * 1000.0;
    black_box(atlas.units.len());
    println!("  SpriteAtlas::new()             : {:8.2} ms", atlas_ms);

    let t0 = Instant::now();
    let tex = GroundTextureBank::build();
    let tex_ms = t0.elapsed().as_secs_f64() * 1000.0;
    black_box(tex.sample(0, 17, 29));
    println!("  GroundTextureBank::build()     : {:8.2} ms", tex_ms);

    let mut buf_hi = vec![0x080c13u32; ISO_W_HI * ISO_H_HI];
    let mut buf_lo = vec![0x080c13u32; ISO_W * ISO_H];
    let mut zmask = vec![-1i8; (ISO_W / 2) * (ISO_H / 2)];
    for map_id in 0..NUM_MAPS as i32 {
        let sess_m = GameSession::new_on_map(0x4242_0001 + map_id as u32, 0, map_id);
        let splines = map_road_splines(map_id);
        let t0 = Instant::now();
        render_continuous_iso_terrain(
            &mut buf_hi,
            &mut buf_lo,
            &mut zmask,
            ISO_W,
            ISO_H,
            ISO_ORIGIN_X,
            ISO_ORIGIN_Y,
            map_id,
            &sess_m.state.tile_type,
            &sess_m.state.tile_elev,
            &sess_m.state.tile_zone,
            &splines,
            &tex,
        );
        let bake_ms = t0.elapsed().as_secs_f64() * 1000.0;
        black_box(buf_hi[ISO_W_HI * 500 + 500]);
        println!(
            "  render_continuous_iso_terrain (Map {map_id}) : {:8.2} ms",
            bake_ms
        );
    }

    // Dirty rubble patch (16 tiles = 4x4 building collapse)
    let t0 = Instant::now();
    for dy in 0..4 {
        for dx in 0..4 {
            patch_rubble_tile_2x(
                &mut buf_hi,
                &mut buf_lo,
                ISO_W,
                ISO_H,
                ISO_ORIGIN_X,
                ISO_ORIGIN_Y,
                120 + dx,
                118 + dy,
                1,
                &tex,
            );
        }
    }
    let patch16_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
    println!("  patch_rubble_tile_2x (16 tiles): {:8.1} µs", patch16_us);
    drop(buf_hi);
    drop(buf_lo);
    drop(zmask);
    drop(tex);
    drop(atlas);

    // ------------------------------------------------------------------------
    // 2. SIMULATION (320-unit Map 0 live battle, 200 ticks)
    // ------------------------------------------------------------------------
    println!("\n[2] SIMULATION (320-unit Map 0 Live Battle, 200 ticks)");

    let mut bench = GameSession::new(0x9999_0001, 3);
    bench.sim.emit_visual_events = false;
    bench.enqueue_command(Command::stress_test(0, 165));
    bench.step_live();
    let alive_start = bench.state.unit_alive;
    for _ in 0..20 {
        bench.step_live();
    }

    let ff_builds_before = bench.sim.flow_cache.builds;
    let ff_hits_before = bench.sim.flow_cache.hits;

    let mut all_ticks = Vec::with_capacity(200);
    let mut ai_ticks = Vec::new();
    let mut non_ai_ticks = Vec::new();
    let mut aoc_ticks = Vec::new();

    for _ in 0..200 {
        let next_tick = bench.state.tick + 1;
        let t0 = Instant::now();
        bench.step_live();
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        all_ticks.push(us);
        if next_tick % 30 == 0 || next_tick % 30 == 15 {
            ai_ticks.push(us);
        } else {
            non_ai_ticks.push(us);
        }
        if next_tick % 20 == 0 {
            aoc_ticks.push(us);
        }
    }

    let st_all = summarize(&all_ticks);
    let st_ai = summarize(&ai_ticks);
    let st_non_ai = summarize(&non_ai_ticks);
    let st_aoc = summarize(&aoc_ticks);
    let ff_builds = bench.sim.flow_cache.builds - ff_builds_before;
    let ff_hits = bench.sim.flow_cache.hits - ff_hits_before;
    let ff_tot = ff_builds + ff_hits;
    let ff_hit_pct = if ff_tot > 0 {
        (ff_hits as f64 / ff_tot as f64) * 100.0
    } else {
        0.0
    };

    println!(
        "  Units: {} -> {} alive | SimState size: {:.2} KB",
        alive_start,
        bench.state.unit_alive,
        STATE_BYTE_SIZE as f64 / 1024.0
    );
    println!(
        "  step_tick ALL    (n={:3}): mean={:7.1} µs | p50={:7.1} µs | p95={:7.1} µs | max={:7.1} µs",
        all_ticks.len(),
        st_all.mean,
        st_all.p50,
        st_all.p95,
        st_all.max
    );
    println!(
        "  step_tick AI     (n={:3}): mean={:7.1} µs | p50={:7.1} µs | p95={:7.1} µs | max={:7.1} µs",
        ai_ticks.len(),
        st_ai.mean,
        st_ai.p50,
        st_ai.p95,
        st_ai.max
    );
    println!(
        "  step_tick non-AI (n={:3}): mean={:7.1} µs | p50={:7.1} µs | p95={:7.1} µs | max={:7.1} µs",
        non_ai_ticks.len(),
        st_non_ai.mean,
        st_non_ai.p50,
        st_non_ai.p95,
        st_non_ai.max
    );
    println!(
        "  step_tick AoC%20 (n={:3}): mean={:7.1} µs | p50={:7.1} µs | p95={:7.1} µs | max={:7.1} µs",
        aoc_ticks.len(),
        st_aoc.mean,
        st_aoc.p50,
        st_aoc.p95,
        st_aoc.max
    );
    println!(
        "  FlowFieldCache (200 ticks): builds={}, hits={} ({:.2}% hit rate)",
        ff_builds, ff_hits, ff_hit_pct
    );

    // SimState::checksum()
    let iters_hash = 1000;
    let mut h_acc = 0u32;
    let t0 = Instant::now();
    for _ in 0..iters_hash {
        h_acc ^= black_box(bench.state.checksum());
    }
    let hash_us = (t0.elapsed().as_secs_f64() * 1_000_000.0) / (iters_hash as f64);
    let hash_gbs = (STATE_BYTE_SIZE as f64) / (hash_us * 1_000.0);
    println!(
        "  SimState::checksum()      : {:7.2} µs ({:.2} GB/s, acc=0x{:08x})",
        hash_us, hash_gbs, h_acc
    );

    // SimState::copy_into()
    let mut dst = SimState::new_boxed();
    let iters_cp = 1000;
    let t0 = Instant::now();
    for _ in 0..iters_cp {
        bench.state.copy_into(black_box(&mut dst));
        black_box(dst.tick);
    }
    let copy_us = (t0.elapsed().as_secs_f64() * 1_000_000.0) / (iters_cp as f64);
    println!("  SimState::copy_into()     : {:7.2} µs", copy_us);

    // SimState::clone() (heap Box<SimState> clone)
    let iters_cl = 500;
    let t0 = Instant::now();
    for _ in 0..iters_cl {
        let c = black_box(bench.state.clone());
        black_box(c.tick);
    }
    let clone_us = (t0.elapsed().as_secs_f64() * 1_000_000.0) / (iters_cl as f64);
    println!("  Box<SimState>::clone()    : {:7.2} µs", clone_us);

    // Human-vs-AI skirmish (Map 0, blue_ai == 0) baseline
    let mut skirm = GameSession::new_on_map(0x4242_0001, 1, 0);
    skirm.sim.emit_visual_events = false;
    skirm.enqueue_command(Command::launch_battle());
    for _ in 0..20 {
        skirm.step_live();
    }
    let mut sk_ticks = Vec::with_capacity(200);
    for _ in 0..200 {
        let t0 = Instant::now();
        skirm.step_live();
        sk_ticks.push(t0.elapsed().as_secs_f64() * 1_000_000.0);
    }
    let st_sk = summarize(&sk_ticks);
    println!(
        "  Skirmish Human-vs-AI (n=200, {} alive): mean={:6.1} µs | p95={:6.1} µs | max={:6.1} µs",
        skirm.state.unit_alive, st_sk.mean, st_sk.p95, st_sk.max
    );

    // ------------------------------------------------------------------------
    // 3. RENDERING @ 1280x720 AND 1920x1080 (Zoom 1.0, 0.55, 1.50)
    // ------------------------------------------------------------------------
    println!("\n[3] RENDERING (320-unit Map 0 Battle + FOW + 6 Smokes + 8 Explosions + 12 Selected)");

    let (mut sess, selected) = setup_combat_scene();
    let empty_sel: BTreeSet<usize> = BTreeSet::new();
    let mut renderer = PixelRenderer::with_size(1280, 720);
    renderer.show_launch_menu = false;
    renderer.fog_of_war = true;
    renderer.zone_fill_on = true;
    renderer.rain_fx = true;
    renderer.center_camera_on_world(120 * TILE_PX, 119 * TILE_PX);

    // Warm map load (builds terrain cache + building caches once)
    let disp720 = DisplaySettings {
        win_w: 1280,
        win_h: 720,
        ..DisplaySettings::default()
    };
    renderer.render(&sess, &selected, false, 1.0, AudioHudState::default(), &disp720);

    // Standalone update_fog_of_war benchmark (30 fresh ticks)
    let mut fow_samples = Vec::with_capacity(30);
    for _ in 0..30 {
        sess.state.tick += 1;
        let t0 = Instant::now();
        renderer.update_fog_of_war(&sess.state, false);
        fow_samples.push(t0.elapsed().as_secs_f64() * 1_000_000.0);
    }
    let st_fow = summarize(&fow_samples);
    println!(
        "  update_fog_of_war (320u, n=30): mean={:7.1} µs ({:.2} ms) | p50={:7.1} µs | p95={:7.1} µs | max={:7.1} µs",
        st_fow.mean,
        st_fow.mean / 1000.0,
        st_fow.p50,
        st_fow.p95,
        st_fow.max
    );

    for &(rw, rh) in &[(1280usize, 720usize), (1920usize, 1080usize)] {
        renderer.resize_fb(rw, rh);
        let disp = DisplaySettings {
            win_w: rw,
            win_h: rh,
            ..DisplaySettings::default()
        };
        println!("\n  --- Resolution {}x{} ---", rw, rh);

        for &zoom in &[1.0f32, 0.55f32, 1.50f32] {
            renderer.set_zoom_instant(zoom);
            renderer.center_camera_on_world(120 * TILE_PX, 119 * TILE_PX);
            renderer.explosions.clear();
            inject_explosions(&mut sess, &mut renderer);

            // Warmup 3 frames
            for _ in 0..3 {
                renderer.render(&sess, &selected, false, 1.0, AudioHudState::default(), &disp);
            }

            // A) Steady interpolated frames (same tick, cached FOW, active smoke/explosions/rain/selected)
            let mut steady_ms = Vec::with_capacity(24);
            for _ in 0..24 {
                renderer.step_fx();
                if renderer.explosions.is_empty() {
                    inject_explosions(&mut sess, &mut renderer);
                }
                let t0 = Instant::now();
                renderer.render(&sess, &selected, false, 1.0, AudioHudState::default(), &disp);
                steady_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                black_box(renderer.fb[rw * (rh / 2) + rw / 2]);
            }
            let st_steady = summarize(&steady_ms);

            // B) Sim-tick frames (every frame advances tick -> forces FOW shadowcast + blur + animation)
            let mut tick_ms = Vec::with_capacity(18);
            for _ in 0..18 {
                sess.state.tick += 1;
                renderer.step_fx();
                if renderer.explosions.is_empty() {
                    inject_explosions(&mut sess, &mut renderer);
                }
                let t0 = Instant::now();
                renderer.render(&sess, &selected, false, 1.0, AudioHudState::default(), &disp);
                tick_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                black_box(renderer.fb[rw * (rh / 2) + rw / 2]);
            }
            let st_tick = summarize(&tick_ms);

            // Realistic 60Hz render / 20Hz sim blended frame time: (2 * steady + 1 * tick) / 3
            let eff_ms = (2.0 * st_steady.mean + st_tick.mean) / 3.0;
            println!(
                "  zoom={:4.2} | steady: mean={:6.2}ms p95={:6.2}ms max={:6.2}ms ({:5.1} FPS) | tick-frame: mean={:6.2}ms max={:6.2}ms | 20/60 eff={:6.2}ms ({:5.1} FPS)",
                zoom,
                st_steady.mean,
                st_steady.p95,
                st_steady.max,
                1000.0 / st_steady.mean,
                st_tick.mean,
                st_tick.max,
                eff_ms,
                1000.0 / eff_ms
            );
        }
    }

    // ------------------------------------------------------------------------
    // 4. RENDER FEATURE ABLATION @ 1920x1080 zoom=1.0 (Black-Box Subsystem Cost)
    // ------------------------------------------------------------------------
    println!("\n[4] RENDER FEATURE ABLATION @ 1920x1080 zoom=1.0 (15 frames each)");
    renderer.resize_fb(1920, 1080);
    renderer.set_zoom_instant(1.0);
    renderer.center_camera_on_world(120 * TILE_PX, 119 * TILE_PX);
    let disp1080 = DisplaySettings {
        win_w: 1920,
        win_h: 1080,
        ..DisplaySettings::default()
    };

    let measure_cfg = |r: &mut PixelRenderer,
                       s: &mut GameSession,
                       sel: &BTreeSet<usize>,
                       advance_tick: bool,
                       n: usize|
     -> f64 {
        // 2 warmup frames
        for _ in 0..2 {
            if advance_tick {
                s.state.tick += 1;
            }
            r.render(s, sel, false, 1.0, AudioHudState::default(), &disp1080);
        }
        let mut samples = Vec::with_capacity(n);
        for _ in 0..n {
            if advance_tick {
                s.state.tick += 1;
            }
            let t0 = Instant::now();
            r.render(s, sel, false, 1.0, AudioHudState::default(), &disp1080);
            samples.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        summarize(&samples).p50
    };

    // Save smokes/fires to toggle cleanly
    let saved_s_active = sess.state.s_active;
    let saved_s_alive = sess.state.smoke_alive;
    let saved_f_active = sess.state.f_active;
    let saved_f_alive = sess.state.fire_alive;

    sess.state.s_active = [0; MAX_SMOKES];
    sess.state.smoke_alive = 0;
    sess.state.f_active = [0; MAX_FIRES];
    sess.state.fire_alive = 0;
    renderer.explosions.clear();
    renderer.fog_of_war = false;
    renderer.zone_fill_on = false;
    renderer.rain_fx = false;
    let t_base = measure_cfg(&mut renderer, &mut sess, &empty_sel, false, 15);

    renderer.zone_fill_on = true;
    let t_zfill = measure_cfg(&mut renderer, &mut sess, &empty_sel, false, 15);

    renderer.rain_fx = true;
    let t_rain = measure_cfg(&mut renderer, &mut sess, &empty_sel, false, 15);

    let t_sel = measure_cfg(&mut renderer, &mut sess, &selected, false, 15);

    sess.state.s_active = saved_s_active;
    sess.state.smoke_alive = saved_s_alive;
    sess.state.f_active = saved_f_active;
    sess.state.fire_alive = saved_f_alive;
    inject_explosions(&mut sess, &mut renderer);
    let t_smoke = measure_cfg(&mut renderer, &mut sess, &selected, false, 15);

    renderer.fog_of_war = true;
    let t_fow_steady = measure_cfg(&mut renderer, &mut sess, &selected, false, 15);

    let t_fow_tick = measure_cfg(&mut renderer, &mut sess, &selected, true, 15);

    println!("  Base (ground+sprites+HUD, no zfill/rain/sel/smoke/FOW) : {:6.2} ms", t_base);
    println!("  + zone_fill_on (WARNO tinted zones + diag stripes)     : {:6.2} ms  (delta {:+.2} ms)", t_zfill, t_zfill - t_base);
    println!("  + rain_fx (cyberpunk acid rain streaks)                : {:6.2} ms  (delta {:+.2} ms)", t_rain, t_rain - t_zfill);
    println!("  + 12 selected units (selected FOV + UI roster)         : {:6.2} ms  (delta {:+.2} ms)", t_sel, t_sel - t_rain);
    println!("  + 6 smokes + 6 fires + 8 explosions                    : {:6.2} ms  (delta {:+.2} ms)", t_smoke, t_smoke - t_sel);
    println!("  + FOW ON steady (apply_fog_overlay only)               : {:6.2} ms  (delta {:+.2} ms)", t_fow_steady, t_fow_steady - t_smoke);
    println!("  + FOW ON tick-frame (update_fog_of_war + overlay)      : {:6.2} ms  (delta {:+.2} ms)", t_fow_tick, t_fow_tick - t_fow_steady);

    println!("\n========================================================================");
}
