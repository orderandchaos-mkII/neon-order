// ============================================================================
// NEON ORDER (Rust) — Native Wayland/X11 Entrypoint (winit + softbuffer + cpal)
//
// Features:
//   - Dynamic native resolution (AUTO matches any tiled/ultrawide window 1:1
//     with ZERO stretching) + explicit Resolution/Pixel-Scale/Fit/Fullscreen UI
//   - Smooth continuous cursor-anchored zoom (0.28x..2.5x) & inertial panning
//   - Modes:
//       cargo run --release                        -> Interactive Native Window
//       cargo run --release -- --bench             -> 337-Unit Benchmark
//       cargo run --release -- --screenshot <dir>  -> Multi-Resolution QA PNGs
// ============================================================================

use std::collections::BTreeSet;
use std::time::Instant;

use winit::event_loop::{ControlFlow, EventLoop};

use neon_order::app::App;
use neon_order::engine::actions::ActionId;
use neon_order::engine::deck::ArmyDeck;
use neon_order::engine::factions::faction_transports;
use neon_order::engine::math::FP_SHIFT;
use neon_order::engine::replay::GameSession;
use neon_order::engine::state::{SimState, STATE_BYTE_SIZE};
use neon_order::engine::types::*;
use neon_order::render::framebuffer::*;
use neon_order::render::smoke_fx::ActiveExplosion;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--bench") {
        run_cli_benchmark();
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--screenshot") {
        let dir = args.get(pos + 1).map(|s| s.as_str()).unwrap_or(".");
        run_headless_screenshots(dir);
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--dump-ui-shots") {
        let dir = args.get(pos + 1).map(|s| s.as_str()).unwrap_or(".");
        run_dump_ui_shots(dir);
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--dump-docs-shots") {
        let dir = args.get(pos + 1).map(|s| s.as_str()).unwrap_or("docs/screenshots");
        run_dump_docs_shots(dir);
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--dump-menu-shots") {
        let dir = args.get(pos + 1).map(|s| s.as_str()).unwrap_or("target/menu_shots");
        run_dump_menu_shots(dir);
        return;
    }

    let event_loop = EventLoop::new().expect("create event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new();
    event_loop.run_app(&mut app).expect("run app");
}

fn run_cli_benchmark() {
    println!("===================================================================");
    println!(" NEON ORDER (Native Rust) — 192x112 WARNO-Scale Strategic Benchmark");
    println!(" #[repr(C)] Flat SoA SimState: {:.2} KB ({} bytes)", STATE_BYTE_SIZE as f64 / 1024.0, STATE_BYTE_SIZE);
    println!("===================================================================");

    let mut bench = GameSession::new_on_map(0x9999_0001, 3, 0);
    bench.sim.emit_visual_events = false;
    bench.enqueue_command(Command::stress_test(0, 165));
    bench.step_live();
    let start_units = bench.state.unit_alive;
    for _ in 0..20 { bench.step_live(); }

    let ticks = 500;
    let t0 = Instant::now();
    for _ in 0..ticks { bench.step_live(); }
    let avg_tick_us = (t0.elapsed().as_secs_f64() * 1_000_000.0) / (ticks as f64);

    let mut snap = SimState::new_boxed();
    let s0 = Instant::now();
    for _ in 0..5000 {
        bench.state.copy_into(std::hint::black_box(&mut snap));
        std::hint::black_box(snap.tick);
    }
    let snap_us = (s0.elapsed().as_secs_f64() * 1_000_000.0) / 5000.0;

    let h0 = Instant::now();
    let mut acc = 0u32;
    for _ in 0..5000 { acc ^= bench.state.checksum(); }
    let hash_us = (h0.elapsed().as_secs_f64() * 1_000_000.0) / 5000.0;

    let ver = bench.verify_determinism();
    let rb = bench.inject_late_command_and_rollback(bench.state.tick - 20, Command::spawn(0, UTYPE_JETPACK, (WORLD_W_PX / 2) << FP_SHIFT, (WORLD_H_PX / 2) << FP_SHIFT));
    let bin = bench.export_binary_replay();

    println!("Active Units (AI vs AI): {} start -> {} alive after {} ticks", start_units, bench.state.unit_alive, bench.state.tick);
    println!("Avg Sim Tick Latency   : {:.1} µs ({:.3} ms)  [{:.0}x headroom @ 20Hz]", avg_tick_us, avg_tick_us / 1000.0, 50_000.0 / avg_tick_us);
    println!("Memento Snapshot memcpy: {:.2} µs ({:.2} KB POD copy)", snap_us, STATE_BYTE_SIZE as f64 / 1024.0);
    println!("FNV-1a State Checksum  : {:.2} µs (0x{:08x}, verify={}, acc={})", hash_us, ver.actual_hash, ver.ok, acc);
    println!("GGPO Rollback (20T)    : {:.1} µs ({:.2} ms)", rb.micros, rb.micros / 1000.0);
    println!("Flow-Field Cache       : {} builds / {} hits", bench.sim.flow_cache.builds, bench.sim.flow_cache.hits);
    println!("Binary .nor Replay Size: {} bytes for {} ticks", bin.len(), bench.state.tick);
}

fn run_headless_screenshots(dir: &str) {
    let mut renderer = PixelRenderer::with_size(1920, 1080);
    let mut session = GameSession::new_on_map(0x51a7_c0de, 0, 0);
    let mut sel = BTreeSet::new();
    let mut disp = DisplaySettings { win_w: 1920, win_h: 1080, ..DisplaySettings::default() };

    session.enqueue_command(Command::move_units(0, vec![7], (116 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 0));
    session.enqueue_command(Command::move_units(0, vec![11], (114 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1));
    session.enqueue_command(Command::special(0, vec![4], (108 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT));
    session.enqueue_command(Command::special(0, vec![5], (116 * TILE_PX) << FP_SHIFT, (128 * TILE_PX) << FP_SHIFT));
    session.enqueue_command(Command::special(0, vec![9], (86 * TILE_PX) << FP_SHIFT, (98 * TILE_PX) << FP_SHIFT));
    session.enqueue_command(Command::unload(0, vec![9]));
    for _ in 0..85 {
        session.step_live();
        renderer.ingest_events(&session.sim, &session.state);
        renderer.step_fx();
    }
    sel.insert(11);

    // 1. Native 1920x1080 Tactical Battlefield Capture (Riverbend Bridgehead + East-Bank Bravo Metropolis!)
    renderer.show_launch_menu = false;
    renderer.show_objectives = true;
    renderer.set_zoom_instant(0.80);
    renderer.center_camera_on_world(112 * TILE_PX, 122 * TILE_PX);
    for _ in 0..8 {
        renderer.render(&session, &sel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 18 }, &disp);
    }
    renderer.write_png(&format!("{dir}/res_1920x1080_fullhd.png")).expect("write 1080p");

    // 2. 1280x720 Widescreen w/ [VIDEO] Resolution & Display Controls Open
    disp.win_w = 1280;
    disp.win_h = 720;
    renderer.resize_fb(1280, 720);
    renderer.show_objectives = false;
    renderer.show_video_menu = true;
    renderer.set_zoom_instant(0.42);
    renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
    renderer.render(&session, &sel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 18 }, &disp);
    renderer.write_png(&format!("{dir}/res_1280x720_video_menu.png")).expect("write 720p video");

    // 3. Narrow Tall Hyprland Tiled Pane (840x920 — verifies ZERO stretch & responsive layout!)
    disp.win_w = 840;
    disp.win_h = 920;
    renderer.show_video_menu = false;
    renderer.resize_fb(840, 920);
    renderer.set_zoom_instant(1.15);
    renderer.center_camera_on_world(116 * TILE_PX, 122 * TILE_PX);
    renderer.render(&session, &sel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 18 }, &disp);
    renderer.write_png(&format!("{dir}/res_840x920_tiled_split.png")).expect("write tiled");

    // 4. Urban Warfare QA Capture (1280x720):
    let mut urban = GameSession::new_on_map(0x51a7_cafe, 0, 0);
    urban.sim.enable_red_ai = false;
    let s1 = urban.state.spawn_unit(0, UTYPE_BREACHER, (112 * TILE_PX) << FP_SHIFT, (104 * TILE_PX) << FP_SHIFT, 2) as u16;
    let s2 = urban.state.spawn_unit(0, UTYPE_SNIPER,   (112 * TILE_PX) << FP_SHIFT, (107 * TILE_PX) << FP_SHIFT, 2) as u16;
    let s3 = urban.state.spawn_unit(0, UTYPE_BREACHER, (106 * TILE_PX) << FP_SHIFT, (128 * TILE_PX) << FP_SHIFT, 1) as u16;
    let s4 = urban.state.spawn_unit(0, UTYPE_BREACHER, (106 * TILE_PX) << FP_SHIFT, (130 * TILE_PX) << FP_SHIFT, 1) as u16;
    let s5 = urban.state.spawn_unit(0, UTYPE_IFV,      (104 * TILE_PX) << FP_SHIFT, (124 * TILE_PX) << FP_SHIFT, 1) as u16;
    let s6 = urban.state.spawn_unit(0, UTYPE_WALKER,   (108 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, 2) as u16;

    let b_west_mid = urban.state.building_at_world(125 * TILE_PX, 103 * TILE_PX);
    let b_enemy_spire = urban.state.building_at_world(118 * TILE_PX, 114 * TILE_PX);
    let b_enemy_sw = urban.state.building_at_world(120 * TILE_PX, 129 * TILE_PX);
    if b_west_mid >= 0 {
        urban.enqueue_command(Command::garrison(0, vec![s1, s2], b_west_mid));
    }
    if b_enemy_spire >= 0 {
        urban.enqueue_command(Command::attack_building(0, vec![s6, 11], b_enemy_spire));
    }
    urban.enqueue_command(Command::move_units(0, vec![2, s3, s4, s5, 8], (115 * TILE_PX) << FP_SHIFT, (129 * TILE_PX) << FP_SHIFT, 0));
    renderer.clear_cosmetics();
    for _ in 0..95 {
        urban.step_live();
        renderer.ingest_events(&urban.sim, &urban.state);
        renderer.step_fx();
    }
    urban.enqueue_command(Command::move_units(0, vec![2, s3, s4, s5, 8], (116 * TILE_PX) << FP_SHIFT, (129 * TILE_PX) << FP_SHIFT, 0));
    urban.step_live();
    renderer.ingest_events(&urban.sim, &urban.state);

    let mut usel = BTreeSet::new();
    for &id in &[2usize, s3 as usize, s4 as usize, s5 as usize, 8usize] { usel.insert(id); }
    disp.win_w = 1280;
    disp.win_h = 720;
    renderer.resize_fb(1280, 720);
    renderer.show_objectives = false;
    renderer.set_zoom_instant(1.18);
    renderer.center_camera_on_world(118 * TILE_PX, 122 * TILE_PX);
    if b_enemy_sw >= 0 {
        let (hx, hy) = urban.state.building_center_px(b_enemy_sw as usize);
        renderer.mouse_world_x = hx;
        renderer.mouse_world_y = hy;
        let (mfx, mfy) = renderer.world_to_fb(hx, hy);
        renderer.mouse_fb_x = mfx;
        renderer.mouse_fb_y = mfy;
    }
    for _ in 0..8 {
        renderer.render(&urban, &usel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 14 }, &disp);
    }
    renderer.write_png(&format!("{dir}/urban_garrison_formation_qa.png")).expect("write urban qa");

    // 5. Hi-Res Detailed Units, Human-to-Building Scale & Smooth Cutaway Fade Close-Up (1280x720 @ 1.85x!)
    let mut showcase = GameSession::new_on_map(0x51a7_f00d, 0, 0);
    showcase.sim.enable_red_ai = false;
    showcase.state.u_active.fill(0);
    showcase.state.unit_alive = 0;
    let u_mch = showcase.state.spawn_unit(0, UTYPE_WALKER,   (122 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 2) as usize;
    let u_ifv = showcase.state.spawn_unit(0, UTYPE_IFV,      (124 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, 1) as usize;
    let u_apc = showcase.state.spawn_unit(0, UTYPE_APC,      (125 * TILE_PX) << FP_SHIFT, (116 * TILE_PX) << FP_SHIFT, 1) as usize;
    let u_sup = showcase.state.spawn_unit(0, UTYPE_SUPPLY,   (126 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1) as usize;
    let u_brc = showcase.state.spawn_unit(0, UTYPE_BREACHER, (121 * TILE_PX + 6) << FP_SHIFT, (118 * TILE_PX + 4) << FP_SHIFT, 2) as usize;
    let u_jmp = showcase.state.spawn_unit(0, UTYPE_JETPACK,  (123 * TILE_PX) << FP_SHIFT, (123 * TILE_PX) << FP_SHIFT, 2) as usize;
    let u_phs = showcase.state.spawn_unit(0, UTYPE_PHASE,    (125 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 2) as usize;
    let u_cmd = showcase.state.spawn_unit(0, UTYPE_COMMAND,  (124 * TILE_PX) << FP_SHIFT, (124 * TILE_PX) << FP_SHIFT, 2) as usize;
    let u_uav = showcase.state.spawn_unit(0, UTYPE_DRONE,    (122 * TILE_PX) << FP_SHIFT, (116 * TILE_PX) << FP_SHIFT, 1) as usize;
    let _u_occ1 = showcase.state.spawn_unit(0, UTYPE_BREACHER, (117 * TILE_PX) << FP_SHIFT, (112 * TILE_PX + 6) << FP_SHIFT, 2) as usize;
    let _u_occ2 = showcase.state.spawn_unit(1, UTYPE_WALKER,   (127 * TILE_PX) << FP_SHIFT, (119 * TILE_PX) << FP_SHIFT, 1) as usize;
    showcase.state.u_heading[u_mch] = 28;
    showcase.state.u_turret_heading[u_mch] = 10;
    showcase.state.u_heading[u_ifv] = 48;
    showcase.state.u_turret_heading[u_ifv] = 16;
    showcase.state.u_heading[u_apc] = 40;
    showcase.state.u_heading[u_sup] = 160;
    showcase.state.u_heading[u_brc] = 32;
    showcase.state.u_heading[u_jmp] = 0;
    showcase.state.u_heading[u_phs] = 224;
    showcase.state.u_heading[u_cmd] = 64;
    showcase.state.u_heading[u_uav] = 40;
    for i in 0..MAX_UNITS { if showcase.state.u_active[i] != 0 { showcase.state.u_spotted[i] = 3; } }

    let mut ssel = BTreeSet::new();
    ssel.insert(u_brc);
    ssel.insert(u_mch);
    disp.win_w = 1280;
    disp.win_h = 720;
    renderer.resize_fb(1280, 720);
    renderer.clear_cosmetics();
    renderer.show_objectives = false;
    renderer.set_zoom_instant(1.85);
    renderer.center_camera_on_world(121 * TILE_PX, 118 * TILE_PX);
    for _ in 0..18 {
        renderer.render(&showcase, &ssel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 8 }, &disp);
    }
    renderer.write_png(&format!("{dir}/hires_closeup_fade_qa.png")).expect("write hires closeup");

    // 6. Full-Theater 240x240 Square WARNO Operational Overview (1920x1080 fit_overview_zoom -> full 2:1 landscape diamond!)
    disp.win_w = 1920;
    disp.win_h = 1080;
    renderer.resize_fb(1920, 1080);
    renderer.fog_of_war = false;
    renderer.bldg_fade.fill(1.0);
    let fit_z = renderer.fit_overview_zoom();
    renderer.set_zoom_instant(fit_z);
    renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
    for _ in 0..4 {
        renderer.render(&session, &sel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 18 }, &disp);
    }
    renderer.write_png(&format!("{dir}/sprawling_world_biomes_qa.png")).expect("write warno theater overview");

    // 7. Mid-Zoom South Hydroponic Valley, Hedgerows & Foundry Port Showcase (1920x1080 @ 0.85x!)
    renderer.set_zoom_instant(0.85);
    renderer.center_camera_on_world(112 * TILE_PX, 192 * TILE_PX);
    for _ in 0..6 {
        renderer.render(&session, &sel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 18 }, &disp);
    }
    renderer.write_png(&format!("{dir}/warno_hydro_foundry_qa.png")).expect("write hydro foundry qa");

    // 8. Map 1 (Twin Arcologies // Two Lakes) & Map 2 (Blackout Airfield // Canyon) Full 240x240 Asymmetric Overviews!
    let twin = GameSession::new_on_map(0x51a7_1111, 2, 1);
    let empty_sel = BTreeSet::new();
    renderer.fog_of_war = false;
    renderer.bldg_fade.fill(1.0);
    renderer.set_zoom_instant(fit_z);
    renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
    renderer.render(&twin, &empty_sel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 12 }, &disp);
    renderer.write_png(&format!("{dir}/warno_twin_arcologies_qa.png")).expect("write twin arcologies");

    let airfield = GameSession::new_on_map(0x51a7_2222, 2, 2);
    renderer.bldg_fade.fill(1.0);
    renderer.set_zoom_instant(fit_z);
    renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
    renderer.render(&airfield, &empty_sel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 12 }, &disp);
    renderer.write_png(&format!("{dir}/warno_blackout_airfield_qa.png")).expect("write blackout airfield");

    // 9. Tactical Fog of War + Volumetric Billowing Smoke + Selected-Unit 3D LOS / Range / FOV QA (1920x1080 @ 1.02x!)
    let mut fow_sess = GameSession::new_on_map(0x51a7_c0de, 0, 0);
    fow_sess.sim.enable_red_ai = false;
    fow_sess.enqueue_command(Command::move_units(0, vec![11], (98 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 0));
    fow_sess.enqueue_command(Command::move_units(0, vec![7], (112 * TILE_PX) << FP_SHIFT, (114 * TILE_PX) << FP_SHIFT, 0));
    renderer.clear_cosmetics();
    renderer.fog_of_war = true;
    for _ in 0..55 {
        fow_sess.step_live();
        renderer.ingest_events(&fow_sess.sim, &fow_sess.state);
        renderer.step_fx();
    }
    fow_sess.state.s_active[0] = 1;
    fow_sess.state.s_x[0] = (106 * TILE_PX) << FP_SHIFT;
    fow_sess.state.s_y[0] = (121 * TILE_PX) << FP_SHIFT;
    fow_sess.state.s_radius[0] = 56;
    fow_sess.state.s_ttl[0] = 285;
    fow_sess.state.s_active[1] = 1;
    fow_sess.state.s_x[1] = (102 * TILE_PX) << FP_SHIFT;
    fow_sess.state.s_y[1] = (128 * TILE_PX) << FP_SHIFT;
    fow_sess.state.s_radius[1] = 42;
    fow_sess.state.s_ttl[1] = 90;
    fow_sess.state.smoke_alive = 2;
    fow_sess.state.f_active[0] = 1;
    fow_sess.state.f_x[0] = (101 * TILE_PX) << FP_SHIFT;
    fow_sess.state.f_y[0] = (117 * TILE_PX) << FP_SHIFT;
    fow_sess.state.f_radius[0] = 22;
    fow_sess.state.f_ttl[0] = 150;
    fow_sess.state.fire_alive = 1;

    let mut fsel = BTreeSet::new();
    fsel.insert(11);
    disp.win_w = 1920;
    disp.win_h = 1080;
    renderer.resize_fb(1920, 1080);
    renderer.show_objectives = false;
    renderer.set_zoom_instant(1.02);
    renderer.center_camera_on_world(106 * TILE_PX, 122 * TILE_PX);
    renderer.update_fog_of_war(&fow_sess.state, true);
    for _ in 0..8 {
        renderer.render(&fow_sess, &fsel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 16 }, &disp);
    }
    renderer.write_png(&format!("{dir}/fow_smoke_fov_qa.png")).expect("write fow smoke fov qa");

    // 10. Close-Up Volumetric Smoke Billows + Burning Plume + Smoke-Occluded Strider FOV (1280x720 @ 1.55x!)
    disp.win_w = 1280;
    disp.win_h = 720;
    renderer.resize_fb(1280, 720);
    renderer.set_zoom_instant(1.55);
    renderer.center_camera_on_world(104 * TILE_PX, 122 * TILE_PX);
    for _ in 0..10 {
        renderer.render(&fow_sess, &fsel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 16 }, &disp);
    }
    renderer.write_png(&format!("{dir}/smoke_closeup_qa.png")).expect("write smoke closeup qa");

    // 11. Close-Up 2x Hi-Res Map Textures + Mech Deep-River Wading + Rocky River Ford Showcase (1920x1080 @ 1.65x!)
    let mut wade_s = GameSession::new_on_map(0x51a7_f00d, 0, 0);
    wade_s.sim.enable_red_ai = false;
    wade_s.state.u_active.fill(0);
    wade_s.state.unit_alive = 0;
    let mut ford_pt = (110, 100);
    'find_ford: for ty in 60..170 {
        for tx in 70..160 {
            if wade_s.state.tile_type[ty * MAP_W + tx] == TERRAIN_FORD {
                ford_pt = (tx as i32, ty as i32);
                break 'find_ford;
            }
        }
    }
    let mut water_pt = (ford_pt.0, ford_pt.1 + 5);
    'find_water: for ty in (ford_pt.1 + 3)..(ford_pt.1 + 10) {
        for tx in (ford_pt.0 - 6)..(ford_pt.0 + 6) {
            if wade_s.state.tile_type[(ty as usize) * MAP_W + (tx as usize)] == TERRAIN_WATER {
                water_pt = (tx, ty);
                break 'find_water;
            }
        }
    }
    let wmch = wade_s.state.spawn_unit(0, UTYPE_WALKER, (water_pt.0 * TILE_PX + 8) << FP_SHIFT, (water_pt.1 * TILE_PX + 8) << FP_SHIFT, 2) as usize;
    let wifv = wade_s.state.spawn_unit(0, UTYPE_IFV,    (ford_pt.0 * TILE_PX + 8) << FP_SHIFT, (ford_pt.1 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let wbrc = wade_s.state.spawn_unit(0, UTYPE_BREACHER, ((ford_pt.0 - 2) * TILE_PX + 8) << FP_SHIFT, (ford_pt.1 * TILE_PX + 8) << FP_SHIFT, 2) as usize;
    wade_s.state.u_heading[wmch] = 16;
    wade_s.state.u_vx[wmch] = 90;
    wade_s.state.u_heading[wifv] = 12;
    wade_s.state.u_vx[wifv] = 90;
    wade_s.state.u_heading[wbrc] = 12;
    let mut wsel = BTreeSet::new();
    wsel.insert(wmch);
    disp.win_w = 1920;
    disp.win_h = 1080;
    renderer.resize_fb(1920, 1080);
    renderer.clear_cosmetics();
    renderer.fog_of_war = false;
    renderer.show_objectives = false;
    renderer.set_zoom_instant(1.65);
    renderer.center_camera_on_world(ford_pt.0 * TILE_PX, (ford_pt.1 + 3) * TILE_PX);
    renderer.mouse_world_x = ford_pt.0 * TILE_PX + 8;
    renderer.mouse_world_y = ford_pt.1 * TILE_PX + 8;
    for _ in 0..8 {
        renderer.render(&wade_s, &wsel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 12 }, &disp);
    }
    renderer.write_png(&format!("{dir}/river_ford_mech_wade_qa.png")).expect("write river ford mech wade qa");

    // 12. Full Hi-Res 2x Unit Turnaround Showcase Sheet (All 10 Units x 8 Facings + Iron!)
    renderer.atlas.write_master_showcase(&format!("{dir}/master_hires_units_qa.png")).expect("write unit showcase");

    // 13. Close-Up Burning & Blocking Vehicle Wrecks + 12-Frame Volumetric Explosions + Pixel-Art Fire Sprites QA!
    let mut fx_s = GameSession::new_on_map(0xbeef_1700, 0, 0);
    fx_s.sim.enable_red_ai = false;
    fx_s.state.u_active.fill(0);
    fx_s.state.unit_alive = 0;
    // Clear flat highway plaza around (108..126, 114..130) so wrecks, fires, explosions & live routing units shine clearly!
    for ty in 114..130 {
        for tx in 108..126 {
            let idx = ty * MAP_W + tx;
            if fx_s.state.tile_type[idx] != TERRAIN_BUILDING {
                fx_s.state.tile_type[idx] = if (120..=123).contains(&ty) { TERRAIN_ROAD } else { TERRAIN_PLAZA };
                fx_s.state.tile_elev[idx] = 1;
            }
        }
    }
    fx_s.state.terrain_ver += 1;
    // Spawn 3 freshly destroyed burning vehicle wrecks blocking the avenue + 1 older smoldering cold wreck!
    fx_s.sim.spawn_vehicle_wreck(&mut fx_s.state, UTYPE_WALKER, 1, (114 * TILE_PX + 8) << FP_SHIFT, (121 * TILE_PX + 8) << FP_SHIFT, 140, 128);
    fx_s.sim.spawn_vehicle_wreck(&mut fx_s.state, UTYPE_IFV,    0, (118 * TILE_PX + 8) << FP_SHIFT, (122 * TILE_PX + 8) << FP_SHIFT, 24, 16);
    fx_s.sim.spawn_vehicle_wreck(&mut fx_s.state, UTYPE_SUPPLY, 1, (112 * TILE_PX + 8) << FP_SHIFT, (124 * TILE_PX + 8) << FP_SHIFT, 96, 96);
    fx_s.sim.spawn_vehicle_wreck(&mut fx_s.state, UTYPE_IFV,    1, (120 * TILE_PX + 8) << FP_SHIFT, (119 * TILE_PX + 8) << FP_SHIFT, 200, 190);
    fx_s.state.w_burn_ttl[3] = 0; // 4th wreck already burned out -> shows cold charred carcass + light smoldering smoke!
    fx_s.state.w_smoke_ttl[3] = 120;
    // Add an open street blaze (multi-tongue fire sprite cluster)
    fx_s.state.f_active[0] = 1;
    fx_s.state.f_x[0] = (116 * TILE_PX + 8) << FP_SHIFT;
    fx_s.state.f_y[0] = (125 * TILE_PX + 8) << FP_SHIFT;
    fx_s.state.f_radius[0] = 26;
    fx_s.state.f_ttl[0] = 160;
    fx_s.state.fire_alive = 1;
    // Live friendly Mech, IFV & Breachers maneuvering around the burning blocking wrecks!
    let lmch = fx_s.state.spawn_unit(0, UTYPE_WALKER,   (110 * TILE_PX + 8) << FP_SHIFT, (120 * TILE_PX + 8) << FP_SHIFT, 2) as usize;
    let lifv = fx_s.state.spawn_unit(0, UTYPE_IFV,      (122 * TILE_PX + 8) << FP_SHIFT, (123 * TILE_PX + 8) << FP_SHIFT, 1) as usize;
    let lbrc = fx_s.state.spawn_unit(0, UTYPE_BREACHER, (116 * TILE_PX + 8) << FP_SHIFT, (119 * TILE_PX + 8) << FP_SHIFT, 2) as usize;
    fx_s.state.u_heading[lmch] = 16;
    fx_s.state.u_heading[lifv] = 120;
    fx_s.state.u_heading[lbrc] = 32;

    disp.win_w = 1920;
    disp.win_h = 1080;
    renderer.resize_fb(1920, 1080);
    renderer.clear_cosmetics();
    renderer.fog_of_war = false;
    renderer.show_objectives = false;
    renderer.set_zoom_instant(1.65);
    renderer.center_camera_on_world(116 * TILE_PX, 122 * TILE_PX);
    renderer.mouse_world_x = 114 * TILE_PX + 8;
    renderer.mouse_world_y = 121 * TILE_PX + 8;
    // Render 1 base frame so terrain cache is warm, then inject staggered live explosions at peak frames (frame 2 & 5)!
    renderer.render(&fx_s, &BTreeSet::new(), false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 20 }, &disp);
    fx_s.sim.ev_count = 2;
    fx_s.sim.events[0] = neon_order::engine::types::VisualEvent {
        kind: VEV_EXPLOSION, team: 0, x0: (117 * TILE_PX) as i16, y0: (118 * TILE_PX) as i16, x1: 28, y1: UTYPE_WALKER as i16, val: 0, src_unit: -1, text: "",
    };
    fx_s.sim.events[1] = neon_order::engine::types::VisualEvent {
        kind: VEV_BUILDING_COLLAPSE, team: 0, x0: (111 * TILE_PX) as i16, y0: (117 * TILE_PX) as i16, x1: 36, y1: 0, val: 0, src_unit: -1, text: "",
    };
    renderer.ingest_events(&fx_s.sim, &fx_s.state);
    for _ in 0..7 {
        fx_s.state.tick += 1;
        renderer.step_fx();
    }
    for _ in 0..3 {
        renderer.render(&fx_s, &BTreeSet::new(), false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 20 }, &disp);
    }
    renderer.write_png(&format!("{dir}/wreck_fire_explosion_qa.png")).expect("write wreck fire explosion qa");
    renderer.atlas.write_fx_contact_sheet(&format!("{dir}/fx_contact_sheet_qa.png")).expect("write fx contact sheet");

    // 14. Explosion-Inside-Smoke vs Open-Air Detonation Close-Up QA (1280x720 @ 1.55x!)
    disp.win_w = 1280;
    disp.win_h = 720;
    renderer.resize_fb(1280, 720);
    renderer.clear_cosmetics();
    renderer.fog_of_war = false;
    renderer.show_objectives = false;
    let mut smk_s = GameSession::new_on_map(0xbeef_1800, 0, 0);
    smk_s.sim.enable_red_ai = false;
    smk_s.state.u_active.fill(0);
    smk_s.state.unit_alive = 0;
    let qa_apc = smk_s.state.spawn_unit(0, UTYPE_APC, (114 * TILE_PX) << FP_SHIFT, (124 * TILE_PX) << FP_SHIFT, 1) as usize;
    let qa_p1 = smk_s.state.spawn_unit(0, UTYPE_BREACHER, (114 * TILE_PX) << FP_SHIFT, (124 * TILE_PX) << FP_SHIFT, 1) as usize;
    let qa_p2 = smk_s.state.spawn_unit(0, UTYPE_BREACHER, (114 * TILE_PX) << FP_SHIFT, (124 * TILE_PX) << FP_SHIFT, 1) as usize;
    smk_s.state.embark_unit(qa_p1, qa_apc);
    smk_s.state.embark_unit(qa_p2, qa_apc);
    smk_s.state.s_active[0] = 1;
    smk_s.state.s_x[0] = (113 * TILE_PX) << FP_SHIFT;
    smk_s.state.s_y[0] = (120 * TILE_PX) << FP_SHIFT;
    smk_s.state.s_radius[0] = 58;
    smk_s.state.s_ttl[0] = 280;
    smk_s.state.smoke_alive = 1;
    let ez_in = world_elev_z(&smk_s.state, 113 * TILE_PX, 120 * TILE_PX);
    let ez_out = world_elev_z(&smk_s.state, 121 * TILE_PX, 121 * TILE_PX);
    renderer.explosions.push(ActiveExplosion { wx: 113 * TILE_PX, wy: 120 * TILE_PX, wz: ez_in + 6, scale: 1.15, age: 4, max_age: 24, flip_x: false });
    renderer.explosions.push(ActiveExplosion { wx: 121 * TILE_PX, wy: 121 * TILE_PX, wz: ez_out + 4, scale: 1.15, age: 4, max_age: 24, flip_x: true });
    renderer.set_zoom_instant(1.55);
    renderer.center_camera_on_world(117 * TILE_PX, 121 * TILE_PX);
    let mut smk_sel = BTreeSet::new();
    smk_sel.insert(qa_apc);
    renderer.render(&smk_s, &smk_sel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 16 }, &disp);
    renderer.write_png(&format!("{dir}/explosion_in_smoke_qa.png")).expect("write explosion in smoke qa");

    // 15. Pre-Battle Deploy Phase Belts, Ghost Formation Drag Preview, Control Group Pills & [KEYS] Overlay QA!
    disp.win_w = 1920;
    disp.win_h = 1080;
    renderer.resize_fb(1920, 1080);
    renderer.clear_cosmetics();
    renderer.fog_of_war = true;
    renderer.show_objectives = false;
    let mut dep_s = GameSession::new_on_map(0x51a7_de01, 1, 0);
    dep_s.step_live(); // Triggers Red deploy-phase AI!
    let mut dsel = BTreeSet::new();
    let mut g1 = Vec::new();
    let mut g2 = Vec::new();
    for i in 0..MAX_UNITS {
        if dep_s.state.u_active[i] != 0 && dep_s.state.u_team[i] == 0 && dep_s.state.u_state[i] != STATE_EMBARKED {
            let tier = UNIT_DEFS[dep_s.state.u_type[i] as usize].deploy_tier;
            if tier == DEPLOY_MAIN && g1.len() < 5 {
                g1.push(i);
                dsel.insert(i);
            } else if tier != DEPLOY_MAIN {
                g2.push(i);
            }
        }
    }
    renderer.control_groups = std::array::from_fn(|_| Vec::new());
    renderer.control_groups[0] = g1;
    renderer.control_groups[1] = g2;
    renderer.active_formation = FORM_WEDGE;
    // Queue an opening CMD_UNLOAD_AT order on Blue's loaded APC (index 14) so opening arrow renders clearly!
    if dep_s.state.u_active[14] != 0 && dep_s.state.u_type[14] == UTYPE_APC {
        dep_s.enqueue_command(Command::unload_at(0, vec![14], (98 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, -1));
        dep_s.step_live();
    }
    renderer.rmb_drag_preview = Some(RmbFormationPreview {
        anchor_wx: 48 * TILE_PX,
        anchor_wy: 120 * TILE_PX,
        cur_wx: 58 * TILE_PX,
        cur_wy: 118 * TILE_PX,
        start_fb_x: 0,
        start_fb_y: 0,
        facing256: 0,
        dragged: true,
        queue_order: false,
    });
    renderer.set_zoom_instant(0.58);
    renderer.center_camera_on_world(70 * TILE_PX, 120 * TILE_PX);
    renderer.update_fog_of_war(&dep_s.state, true);
    renderer.render(&dep_s, &dsel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 10 }, &disp);
    renderer.write_png(&format!("{dir}/deploy_phase_formation_qa.png")).expect("write deploy phase qa");

    renderer.rmb_drag_preview = None;
    renderer.show_keys_overlay = true;
    renderer.render(&dep_s, &dsel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 10 }, &disp);
    renderer.write_png(&format!("{dir}/keys_overlay_qa.png")).expect("write keys overlay qa");
    renderer.show_keys_overlay = false;

    // 16. Conquest Victory Overlay + Top-Bar Live VP Bleed + Sector Capture/Neutralize Feedback QA!
    disp.win_w = 1280;
    disp.win_h = 720;
    renderer.resize_fb(1280, 720);
    let mut vic_s = GameSession::new_on_map(0x51a7_c0de, 0, 0);
    vic_s.state.score = [1200, 412];
    vic_s.state.kills = [14, 5];
    vic_s.state.tick = 3240; // 02:42
    vic_s.state.sec_owner = [0, 0, 0, 0, 0];
    vic_s.state.sec_cap = [100, 100, 100, 100, 100];
    vic_s.state.sec_contested = [0, 0, 0, 0, 0];
    vic_s.state.winner = 0;
    renderer.fog_of_war = false;
    renderer.set_zoom_instant(0.55);
    renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
    renderer.render(&vic_s, &BTreeSet::new(), false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 8 }, &disp);
    renderer.write_png(&format!("{dir}/conquest_victory_qa.png")).expect("write conquest victory qa");

    // 17. Zoomed-In Handcrafted Urban Fighting Areas QA (Main Square Monument, Car Park Rows, Planned Courtyard Blocks & Overwatch Spires!)
    disp.win_w = 1920;
    disp.win_h = 1080;
    renderer.resize_fb(1920, 1080);
    let mut urb_s = GameSession::new_on_map(0x0b0b_1234, 0, 0);
    for _ in 0..80 { urb_s.step_live(); }
    renderer.clear_cosmetics();
    renderer.fog_of_war = false;
    renderer.set_zoom_instant(1.15);
    renderer.center_camera_on_world(129 * TILE_PX, 123 * TILE_PX); // Centers Bravo Main Square, Riverbend Car Park & Bridgehead Overwatch!
    renderer.render(&urb_s, &BTreeSet::new(), false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 14 }, &disp);
    renderer.write_png(&format!("{dir}/urban_fighting_areas_qa.png")).expect("write urban fighting areas qa");

    // 18. Grand-Scale Dynamic AoC Shifting Frontline + Sculpted Terrain Control Areas + Frontline Spread QA!
    let mut aoc_s = GameSession::new_on_map(0x0a0c_2026, 2, 0);
    for _ in 0..340 { aoc_s.step_live(); }
    renderer.clear_cosmetics();
    renderer.fog_of_war = false;
    renderer.set_zoom_instant(0.60);
    renderer.center_camera_on_world(122 * TILE_PX, 124 * TILE_PX);
    renderer.render(&aoc_s, &BTreeSet::new(), false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 18 }, &disp);
    renderer.write_png(&format!("{dir}/aoc_frontline_zones_qa.png")).expect("write aoc frontline zones qa");

    // 19. West-Bank Breaker Junk Yard + Roadside Ditch/Thicket Approach QA!
    renderer.set_zoom_instant(1.25);
    renderer.center_camera_on_world(70 * TILE_PX, 118 * TILE_PX);
    renderer.render(&urb_s, &BTreeSet::new(), false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 12 }, &disp);
    renderer.write_png(&format!("{dir}/junkyard_approach_qa.png")).expect("write junkyard approach qa");

    println!("Wrote 22 QA PNGs (urban fighting areas, junkyard, dynamic AoC frontline & terrain zones, conquest victory, in-smoke explosions, deploy belts, keys overlay, maps & unit showcase) to {dir}");
}

fn run_dump_ui_shots(dir: &str) {
    let _ = std::fs::create_dir_all(dir);
    let mut renderer = PixelRenderer::with_size(1280, 720);
    let disp = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    let audio_hud = || AudioHudState { muted: false, music_on: true, active_voices: 14 };
    let empty_sel = BTreeSet::new();

    // 1. launch_menu.png — Launch Menu with Blue/Red Faction & Army Selectors + Armory CTA
    let mut menu_s = GameSession::new_on_map(0x51a7_c0de, 1, 0);
    renderer.show_launch_menu = true;
    renderer.show_armory = false;
    renderer.fog_of_war = false;
    renderer.armory.set_launch_faction(0, FACTION_AEGIS);
    renderer.armory.set_launch_faction(1, FACTION_FERRUM);
    let fit_z = renderer.fit_overview_zoom();
    renderer.set_zoom_instant(fit_z);
    renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
    renderer.mouse_fb_x = 0;
    renderer.mouse_fb_y = 0;
    renderer.render(&menu_s, &empty_sel, true, 1.0, audio_hud(), &disp);
    renderer.write_png(&format!("{dir}/launch_menu.png")).expect("write launch_menu.png");

    // 1b. ai_vs_ai_deploy.png — Live Mid-Deployment AI vs AI Spectator Frame (Paced Placements + Dashed Arrows!)
    let mut dep_ai = GameSession::new_on_map(0x51a7_de99, 1, 0);
    dep_ai.enqueue_command(Command::set_deploy_pace(5));
    dep_ai.enqueue_command(Command::set_blue_ai(true));
    for _ in 0..48 {
        dep_ai.step_live();
        renderer.ingest_events(&dep_ai.sim, &dep_ai.state);
        renderer.step_fx();
    }
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.fog_of_war = false;
    renderer.set_zoom_instant((fit_z * 1.10).clamp(0.42, 0.62));
    renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
    renderer.render(&dep_ai, &empty_sel, false, 1.0, audio_hud(), &disp);
    renderer.write_png(&format!("{dir}/ai_vs_ai_deploy.png")).expect("write ai_vs_ai_deploy.png");
    renderer.clear_cosmetics();

    // 2a. armory_platoons.png — Regiment / Named Platoon View (Pre-Assigned Groups 1-7 + Formations!)
    renderer.show_launch_menu = false;
    renderer.show_armory = true;
    renderer.armory.select_faction(FACTION_AEGIS);
    renderer.armory.picker_tab = None;
    renderer.armory.preview_expansion = None;
    renderer.armory.platoon_view = true;
    renderer.armory.platoon_page = 0;
    // Select an iconic infantry card paired with a transport so Vet + Platoon + Transport editor & turntable shine!
    if let Some(idx) = renderer.armory.active_deck.cards.iter().position(|c| {
        let d = &UNIT_DEFS[(c.unit_type as usize).min(NUM_UNIT_TYPES - 1)];
        d.can_garrison && c.transport_type != NO_TRANSPORT
    }) {
        renderer.armory.selected_card_idx = Some(idx);
        renderer.armory.inspected_unit = renderer.armory.active_deck.cards[idx].unit_type;
    }
    renderer.armory.turntable_frame = 18;
    renderer.mouse_fb_x = 0;
    renderer.mouse_fb_y = 0;
    renderer.render(&menu_s, &empty_sel, true, 1.0, audio_hud(), &disp);
    renderer.write_png(&format!("{dir}/armory_platoons.png")).expect("write armory_platoons.png");

    // 2a-bis. armory_counter_meta.png — Bespoke Anti-Meta Counter-Army (CHIMERA GORGON IRON-VANGUARD w/ 7 Custom Platoons!)
    renderer.armory.select_faction(FACTION_CHIMERA);
    if let Some(cm_idx) = renderer.armory.saved_armies.iter().position(|d| d.name == "GORGON IRON-VANGUARD") {
        renderer.armory.active_army_idx = cm_idx;
        renderer.armory.active_deck = renderer.armory.saved_armies[cm_idx].clone();
    }
    if let Some(g_idx) = renderer.armory.active_deck.cards.iter().position(|c| c.unit_type == 131) {
        renderer.armory.selected_card_idx = Some(g_idx);
        renderer.armory.inspected_unit = 131;
    }
    renderer.armory.platoon_view = true;
    renderer.armory.platoon_page = 0;
    renderer.armory.turntable_frame = 20;
    renderer.render(&menu_s, &empty_sel, true, 1.0, audio_hud(), &disp);
    renderer.write_png(&format!("{dir}/armory_counter_meta.png")).expect("write armory_counter_meta.png");
    renderer.armory.select_faction(FACTION_AEGIS);

    // 2b. armory_main.png — Classic 7-Tab 50-AP Matrix (with [1]..[7] Platoon Badges on Cards!)
    renderer.armory.platoon_view = false;
    renderer.render(&menu_s, &empty_sel, true, 1.0, audio_hud(), &disp);
    renderer.write_png(&format!("{dir}/armory_main.png")).expect("write armory_main.png");
    renderer.armory.platoon_view = true;

    // 3. armory_picker.png — Armory Unit Picker Modal (Ferrum-9 INF w/ Vet & APC/IFV/Sub-Drill Transport Selectors!)
    renderer.armory.select_faction(FACTION_FERRUM);
    renderer.armory.open_picker(TAB_INF);
    let f_trans = faction_transports(FACTION_FERRUM);
    // Select Mole Subterranean Drill APC (index 3) so all 4 transport options & combined cost shine!
    if let Some(&t_drill) = f_trans.get(3).or_else(|| f_trans.get(1)) {
        renderer.armory.picker_transport = t_drill;
    }
    renderer.armory.turntable_frame = 22;
    renderer.mouse_fb_x = 0;
    renderer.mouse_fb_y = 0;
    renderer.render(&menu_s, &empty_sel, true, 1.0, audio_hud(), &disp);
    renderer.write_png(&format!("{dir}/armory_picker.png")).expect("write armory_picker.png");

    // 4. battle_hud_7tab.png — Live Battle with 7-Tab Call-In Bar, Radar AA & Artillery Controls
    renderer.show_armory = false;
    renderer.show_launch_menu = false;
    renderer.clear_cosmetics();
    renderer.fog_of_war = true;
    let blue_deck = ArmyDeck::starter_deck(FACTION_AEGIS);
    let red_deck = ArmyDeck::starter_deck(FACTION_FERRUM);
    menu_s.init_custom_match_with_diff(0x51a7_c0de, 2, 0, blue_deck, red_deck, AI_DIFF_HARD);
    for _ in 0..85 {
        menu_s.step_live();
        renderer.ingest_events(&menu_s.sim, &menu_s.state);
        renderer.step_fx();
    }
    // Spawn a friendly AEGIS Radar AA (id 27) & Indirect SPH (id 24) near bridgehead to verify RDR badge & pills!
    let aa_id = menu_s.state.spawn_unit(0, 27, (108 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1) as usize;
    let sph_id = menu_s.state.spawn_unit(0, 24, (103 * TILE_PX) << FP_SHIFT, (126 * TILE_PX) << FP_SHIFT, 1) as usize;
    menu_s.state.u_heading[aa_id] = 24;
    menu_s.state.u_heading[sph_id] = 16;
    menu_s.state.req[0] = 260;

    // Set realistic partial & depleted call-in availability in TAB_INF so live rem/max states show clearly
    let cnt = (menu_s.state.deck_card_cnt[0].max(0) as usize).min(MAX_DECK_CARDS);
    let mut inf_seen = 0usize;
    for slot in 0..cnt {
        let ut = menu_s.state.deck_unit[0][slot] as usize;
        if ut < NUM_UNIT_TYPES && UNIT_DEFS[ut].tab == TAB_INF {
            if inf_seen == 1 && menu_s.state.deck_rem[0][slot] > 2 {
                menu_s.state.deck_rem[0][slot] = menu_s.state.deck_rem[0][slot].saturating_sub(2);
            } else if inf_seen == 4 {
                menu_s.state.deck_rem[0][slot] = 0;
            }
            inf_seen += 1;
        }
    }

    let mut bsel = BTreeSet::new();
    bsel.insert(aa_id);
    bsel.insert(sph_id);
    renderer.control_groups = std::array::from_fn(|_| Vec::new());
    renderer.control_groups[0] = vec![aa_id, sph_id];
    renderer.active_deck_tab = TAB_INF;
    renderer.show_objectives = false;
    renderer.set_zoom_instant(0.82);
    renderer.center_camera_on_world(110 * TILE_PX, 122 * TILE_PX);
    renderer.update_fog_of_war(&menu_s.state, true);
    for _ in 0..6 {
        renderer.render(&menu_s, &bsel, false, 1.0, audio_hud(), &disp);
    }
    renderer.write_png(&format!("{dir}/battle_hud_7tab.png")).expect("write battle_hud_7tab.png");

    // 5. unit_special_controls.png — Selected Units with Active Specials (Jetpack/Phase/Mole Burrow/Smoke + Live Keybind HUD!)
    let jmp_id = menu_s.state.spawn_unit(0, 1, (104 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, 1) as usize;
    let phs_id = menu_s.state.spawn_unit(0, 2, (106 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1) as usize;
    let mole_id = menu_s.state.spawn_unit(0, 44, (108 * TILE_PX) << FP_SHIFT, (116 * TILE_PX) << FP_SHIFT, 1) as usize;
    let ifv_id = menu_s.state.spawn_unit(0, 6, (102 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1) as usize;
    let mut sp_sel = BTreeSet::new();
    sp_sel.insert(mole_id);
    sp_sel.insert(jmp_id);
    sp_sel.insert(phs_id);
    sp_sel.insert(ifv_id);
    renderer.ability_mode = AbilityMode::Action(ActionId::Jetpack);
    renderer.mouse_world_x = 114 * TILE_PX;
    renderer.mouse_world_y = 116 * TILE_PX;
    renderer.render(&menu_s, &sp_sel, false, 1.0, audio_hud(), &disp);
    renderer.write_png(&format!("{dir}/unit_special_controls.png")).expect("write unit_special_controls.png");
    renderer.ability_mode = AbilityMode::None;

    println!("Wrote 8 UI QA PNGs (launch_menu, ai_vs_ai_deploy, armory_platoons, armory_counter_meta, armory_main, armory_picker, battle_hud_7tab, unit_special_controls) to {dir}");
}

/// Export 7 Full-HD (`1920x1080`) documentation screenshots for `README.md` & `docs/GAME_GUIDE.md`.
fn run_dump_docs_shots(dir: &str) {
    let _ = std::fs::create_dir_all(dir);
    let mut renderer = PixelRenderer::with_size(1920, 1080);
    let disp = DisplaySettings { win_w: 1920, win_h: 1080, ..DisplaySettings::default() };
    let audio_hud = || AudioHudState { muted: false, music_on: true, active_voices: 22 };
    let empty_sel = BTreeSet::new();
    let aeg_regs = ArmyDeck::faction_regiments(FACTION_AEGIS);
    let fer_regs = ArmyDeck::faction_regiments(FACTION_FERRUM);
    let chm_regs = ArmyDeck::faction_regiments(FACTION_CHIMERA);
    let pick_reg = |regs: &[ArmyDeck], name: &str| -> ArmyDeck {
        regs.iter().find(|d| d.name == name).cloned().unwrap_or_else(|| regs[0].clone())
    };

    // Helper: run an authentic AI-vs-AI match on `map_id` and capture peak mid-battle combat at 1920x1080!
    let capture_live_battle = |renderer: &mut PixelRenderer,
                               path: &str,
                               map_id: i32,
                               seed: u32,
                               b_deck: ArmyDeck,
                               r_deck: ArmyDeck,
                               min_tick: i32,
                               max_tick: i32,
                               zoom: f32,
                               fallback_tile: (i32, i32)| {
        renderer.clear_cosmetics();
        renderer.show_launch_menu = false;
        renderer.show_armory = false;
        renderer.show_objectives = false;
        renderer.fog_of_war = false;
        renderer.active_deck_tab = TAB_INF;
        let mut sess = GameSession::new_on_map(seed, 1, map_id);
        sess.init_custom_match_with_diff(seed, 1, map_id, b_deck, r_deck, AI_DIFF_BRUTAL);
        sess.state.blue_ai = 1;
        sess.state.ai_strategy = [AI_STRAT_AUTO, AI_STRAT_AUTO];
        sess.state.ai_axis = [AI_AXIS_AUTO, AI_AXIS_AUTO];
        sess.state.ai_deploy_plan = [AI_DEPLOY_AUTO, AI_DEPLOY_AUTO];
        sess.enqueue_command(Command::launch_battle());
        sess.step_live();

        let mut best_focus = (fallback_tile.0 * TILE_PX, fallback_tile.1 * TILE_PX);
        for t in 1..=max_tick {
            sess.step_live();
            renderer.ingest_events(&sess.sim, &sess.state);
            renderer.step_fx();
            if t >= min_tick && t % 12 == 0 {
                // Find the fiercest active fire/projectile/contact zone near center of map!
                let mut cx_sum = 0i64;
                let mut cy_sum = 0i64;
                let mut w_sum = 0i64;
                for p in 0..sess.state.p_active.len() {
                    if sess.state.p_active[p] != 0 {
                        let px = (sess.state.p_x[p] >> FP_SHIFT) as i64;
                        let py = (sess.state.p_y[p] >> FP_SHIFT) as i64;
                        if px > 900 && px < WORLD_W_PX as i64 - 900 && py > 500 && py < WORLD_H_PX as i64 - 500 {
                            cx_sum += px * 3;
                            cy_sum += py * 3;
                            w_sum += 3;
                        }
                    }
                }
                for u in 0..MAX_UNITS {
                    if sess.state.u_active[u] != 0 && sess.state.u_noise_timer[u] > 10 {
                        let ux = (sess.state.u_x[u] >> FP_SHIFT) as i64;
                        let uy = (sess.state.u_y[u] >> FP_SHIFT) as i64;
                        if ux > 900 && ux < WORLD_W_PX as i64 - 900 && uy > 500 && uy < WORLD_H_PX as i64 - 500 {
                            cx_sum += ux;
                            cy_sum += uy;
                            w_sum += 1;
                        }
                    }
                }
                if w_sum >= 14 {
                    best_focus = (
                        ((cx_sum / w_sum) as i32).clamp(64 * TILE_PX, (MAP_W as i32 - 64) * TILE_PX),
                        ((cy_sum / w_sum) as i32).clamp(52 * TILE_PX, (MAP_H as i32 - 52) * TILE_PX),
                    );
                    if t >= min_tick + 60 {
                        break;
                    }
                }
            }
        }
        renderer.set_zoom_instant(zoom);
        renderer.center_camera_on_world(best_focus.0, best_focus.1);
        for _ in 0..4 {
            renderer.render(&sess, &empty_sel, false, 1.0, audio_hud(), &disp);
        }
        renderer.write_png(path).expect("write battle doc png");
    };

    // 1. Hero Action Shot — Fulda Sprawl (#1 AEGIS JUSTICAR PHANTOM-SLAYER vs #3 FERRUM-9 CAIMAN SKY-IRON PURGE)
    capture_live_battle(
        &mut renderer,
        &format!("{dir}/battle_fulda_sprawl.png"),
        0,
        0xD0C5_0011,
        pick_reg(&aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        520,
        1500,
        0.74,
        (119, 122),
    );

    // 2. Black Forest — Dense Timber Stealth & CQB (#4 CHIMERA GORGON REAPER-FIST vs #5 AEGIS VANGUARD IRON-KESTREL)
    capture_live_battle(
        &mut renderer,
        &format!("{dir}/battle_black_forest.png"),
        1,
        0xD0C5_0022,
        pick_reg(&chm_regs, "GORGON REAPER-FIST"),
        pick_reg(&aeg_regs, "VANGUARD IRON-KESTREL"),
        540,
        1500,
        0.74,
        (120, 120),
    );

    // 3. Blackout Airfield — Runway, Canyon Bridges & Air-Cav (#3 FERRUM-9 CAIMAN SKY-IRON PURGE vs #4 CHIMERA GORGON REAPER-FIST)
    capture_live_battle(
        &mut renderer,
        &format!("{dir}/battle_blackout_airfield.png"),
        2,
        0xD0C5_0033,
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        pick_reg(&chm_regs, "GORGON REAPER-FIST"),
        540,
        1500,
        0.70,
        (120, 120),
    );

    // 4. Launch Menu (1920x1080) — Unified Lobby w/ 3 Factions, 54 Regiments, 3 Maps, Difficulty & AI-vs-AI Toggle
    let mut menu_s = GameSession::new_on_map(0x51a7_c0de, 1, 0);
    renderer.clear_cosmetics();
    renderer.show_launch_menu = true;
    renderer.show_armory = false;
    renderer.fog_of_war = false;
    renderer.armory.set_launch_faction(0, FACTION_AEGIS);
    renderer.armory.set_launch_faction(1, FACTION_FERRUM);
    let fit_z = renderer.fit_overview_zoom();
    renderer.set_zoom_instant(fit_z);
    renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
    renderer.mouse_fb_x = 0;
    renderer.mouse_fb_y = 0;
    renderer.render(&menu_s, &empty_sel, true, 1.0, audio_hud(), &disp);
    renderer.write_png(&format!("{dir}/launch_menu.png")).expect("write launch_menu.png");

    // 5. Paced Pre-Battle Deployment Phase (1920x1080) — Staged Platoons, WARNO Deploy Belts & Opening Maneuver Arrows
    let mut dep_ai = GameSession::new_on_map(0x51a7_de99, 1, 0);
    dep_ai.init_custom_match_with_diff(
        0x51a7_de99,
        1,
        0,
        pick_reg(&aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        AI_DIFF_BRUTAL,
    );
    dep_ai.enqueue_command(Command::set_deploy_pace(4));
    dep_ai.enqueue_command(Command::set_blue_ai(true));
    for _ in 0..56 {
        dep_ai.step_live();
        renderer.ingest_events(&dep_ai.sim, &dep_ai.state);
        renderer.step_fx();
    }
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.fog_of_war = false;
    renderer.set_zoom_instant((fit_z * 1.08).clamp(0.42, 0.56));
    renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
    renderer.render(&dep_ai, &empty_sel, false, 1.0, audio_hud(), &disp);
    renderer.write_png(&format!("{dir}/ai_deploy_phase.png")).expect("write ai_deploy_phase.png");
    renderer.clear_cosmetics();

    // 6. 50-AP Regiment & Named Platoon Armory (1920x1080) — FERRUM-9 CAIMAN SKY-IRON PURGE w/ 3D Turntable Dossier
    renderer.show_launch_menu = false;
    renderer.show_armory = true;
    renderer.armory.select_faction(FACTION_FERRUM);
    if let Some(idx) = renderer.armory.saved_armies.iter().position(|d| d.name == "CAIMAN SKY-IRON PURGE") {
        renderer.armory.active_army_idx = idx;
        renderer.armory.active_deck = renderer.armory.saved_armies[idx].clone();
    }
    renderer.armory.picker_tab = None;
    renderer.armory.preview_expansion = None;
    renderer.armory.platoon_view = true;
    renderer.armory.platoon_page = 0;
    if let Some(cidx) = renderer.armory.active_deck.cards.iter().position(|c| c.unit_type == 116) {
        renderer.armory.selected_card_idx = Some(cidx);
        renderer.armory.inspected_unit = 116;
    }
    renderer.armory.turntable_frame = 18;
    renderer.mouse_fb_x = 0;
    renderer.mouse_fb_y = 0;
    renderer.render(&menu_s, &empty_sel, true, 1.0, audio_hud(), &disp);
    renderer.write_png(&format!("{dir}/armory_platoons.png")).expect("write armory_platoons.png");

    // 7. Human-Player Tactical Controls, Shadowcast FOW & First-Class Action Pills HUD (1920x1080)
    renderer.show_armory = false;
    renderer.show_launch_menu = false;
    renderer.clear_cosmetics();
    renderer.fog_of_war = true;
    menu_s.init_custom_match_with_diff(
        0x51a7_c0de,
        2,
        0,
        ArmyDeck::starter_deck(FACTION_AEGIS),
        ArmyDeck::starter_deck(FACTION_FERRUM),
        AI_DIFF_HARD,
    );
    for _ in 0..95 {
        menu_s.step_live();
        renderer.ingest_events(&menu_s.sim, &menu_s.state);
        renderer.step_fx();
    }
    let aa_id = menu_s.state.spawn_unit(0, 27, (108 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1) as usize;
    let sph_id = menu_s.state.spawn_unit(0, 24, (102 * TILE_PX) << FP_SHIFT, (126 * TILE_PX) << FP_SHIFT, 1) as usize;
    let jmp_id = menu_s.state.spawn_unit(0, 1, (105 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, 1) as usize;
    let phs_id = menu_s.state.spawn_unit(0, 2, (107 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1) as usize;
    let ifv_id = menu_s.state.spawn_unit(0, 6, (103 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1) as usize;
    menu_s.state.req[0] = 310;
    let mut sp_sel = BTreeSet::new();
    for u in [aa_id, sph_id, jmp_id, phs_id, ifv_id] {
        sp_sel.insert(u);
    }
    renderer.control_groups = std::array::from_fn(|_| Vec::new());
    renderer.control_groups[0] = vec![aa_id, sph_id, jmp_id, phs_id, ifv_id];
    renderer.active_deck_tab = TAB_INF;
    renderer.show_objectives = false;
    renderer.ability_mode = AbilityMode::Action(ActionId::Jetpack);
    renderer.mouse_world_x = 114 * TILE_PX;
    renderer.mouse_world_y = 116 * TILE_PX;
    renderer.set_zoom_instant(0.88);
    renderer.center_camera_on_world(110 * TILE_PX, 122 * TILE_PX);
    renderer.update_fog_of_war(&menu_s.state, true);
    for _ in 0..6 {
        renderer.render(&menu_s, &sp_sel, false, 1.0, audio_hud(), &disp);
    }
    renderer.write_png(&format!("{dir}/tactical_controls_hud.png")).expect("write tactical_controls_hud.png");
    renderer.ability_mode = AbilityMode::None;

    println!("Wrote 7 Full-HD (1920x1080) documentation screenshots to {dir}");
}

fn run_dump_menu_shots(dir: &str) {
    use neon_order::render::menu_ui::{MenuScreen, OptionsTab, SkirmishStep};

    let _ = std::fs::create_dir_all(dir);
    let mut renderer = PixelRenderer::with_size(1920, 1080);
    let disp = DisplaySettings { win_w: 1920, win_h: 1080, ..DisplaySettings::default() };
    let empty_sel = BTreeSet::new();

    let mut sess = GameSession::new_on_map(0x51a7_c0de, 2, 0);
    sess.init_custom_match_with_diff(
        0x51a7_c0de,
        2,
        0,
        ArmyDeck::starter_deck(FACTION_AEGIS),
        ArmyDeck::starter_deck(FACTION_FERRUM),
        AI_DIFF_HARD,
    );
    // Advance live battle slightly so pause/HUD/epilogue have active units & battlefield behind them
    for _ in 0..95 {
        sess.step_live();
        renderer.ingest_events(&sess.sim, &sess.state);
        renderer.step_fx();
    }
    let aa_id = sess.state.spawn_unit(0, 27, (108 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1) as usize;
    let sph_id = sess.state.spawn_unit(0, 24, (102 * TILE_PX) << FP_SHIFT, (126 * TILE_PX) << FP_SHIFT, 1) as usize;
    let jmp_id = sess.state.spawn_unit(0, 1, (105 * TILE_PX) << FP_SHIFT, (118 * TILE_PX) << FP_SHIFT, 1) as usize;
    let phs_id = sess.state.spawn_unit(0, 2, (107 * TILE_PX) << FP_SHIFT, (120 * TILE_PX) << FP_SHIFT, 1) as usize;
    let ifv_id = sess.state.spawn_unit(0, 6, (103 * TILE_PX) << FP_SHIFT, (122 * TILE_PX) << FP_SHIFT, 1) as usize;
    sess.state.req[0] = 345;
    let mut sp_sel = BTreeSet::new();
    for u in [aa_id, sph_id, jmp_id, phs_id, ifv_id] {
        sp_sel.insert(u);
    }
    renderer.control_groups = std::array::from_fn(|_| Vec::new());
    renderer.control_groups[0] = vec![aa_id, sph_id, jmp_id, phs_id, ifv_id];
    renderer.control_groups[1] = vec![jmp_id, phs_id];
    renderer.control_groups[2] = vec![sph_id, ifv_id];
    renderer.set_zoom_instant(0.84);
    renderer.center_camera_on_world(108 * TILE_PX, 122 * TILE_PX);
    renderer.mouse_fb_x = 0;
    renderer.mouse_fb_y = 0;

    let snap = |r: &mut PixelRenderer, s: &GameSession, sel: &BTreeSet<usize>, paused: bool, name: &str| {
        r.render(s, sel, paused, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 16 }, &disp);
        r.write_png(&format!("{dir}/{name}")).expect("write menu shot png");
    };

    // 01: Title Screen
    renderer.show_armory = false;
    renderer.show_launch_menu = true;
    renderer.menu.screen = MenuScreen::Title;
    renderer.menu.title_focus = 0;
    snap(&mut renderer, &sess, &empty_sel, true, "01_title.png");

    // 02: Skirmish Setup — Theater
    renderer.menu.screen = MenuScreen::SkirmishSetup;
    renderer.menu.skirmish_step = SkirmishStep::Theater;
    snap(&mut renderer, &sess, &empty_sel, true, "02_skirmish_theater.png");

    // 03: Skirmish Setup — Battlegroups
    renderer.menu.skirmish_step = SkirmishStep::Battlegroups;
    snap(&mut renderer, &sess, &empty_sel, true, "03_skirmish_battlegroups.png");

    // 04: Skirmish Setup — AI Commander
    renderer.menu.skirmish_step = SkirmishStep::CommandAi;
    snap(&mut renderer, &sess, &empty_sel, true, "04_skirmish_ai.png");

    // 05: WARNO 3-Column Regiment Picker
    renderer.menu.screen = MenuScreen::RegimentPicker;
    renderer.menu.reg_team = 0;
    renderer.menu.reg_filter_faction = -1;
    renderer.menu.reg_selected_fac = FACTION_AEGIS;
    renderer.menu.reg_selected_idx = 1;
    snap(&mut renderer, &sess, &empty_sel, true, "05_regiment_picker.png");

    // 06: Options — Display
    renderer.menu.screen = MenuScreen::Options;
    renderer.menu.options_tab = OptionsTab::Display;
    snap(&mut renderer, &sess, &empty_sel, true, "06_options_display.png");

    // 07: Options — Audio
    renderer.menu.options_tab = OptionsTab::Audio;
    snap(&mut renderer, &sess, &empty_sel, true, "07_options_audio.png");

    // 08: Options — Controls
    renderer.menu.options_tab = OptionsTab::Controls;
    snap(&mut renderer, &sess, &empty_sel, true, "08_options_controls.png");

    // 09: Field Manual — Combat Doctrine
    renderer.menu.screen = MenuScreen::FieldManual;
    renderer.menu.guide_chapter = 0;
    snap(&mut renderer, &sess, &empty_sel, true, "09_field_manual.png");

    // 10: Replay Archive
    renderer.menu.screen = MenuScreen::Replays;
    snap(&mut renderer, &sess, &empty_sel, true, "10_replay_archive.png");

    // 11: Studio Armory — Platoon OOB + 4-Side Armor Dossier
    renderer.show_launch_menu = false;
    renderer.show_armory = true;
    renderer.menu.screen = MenuScreen::InGame;
    renderer.armory.select_faction(FACTION_FERRUM);
    if let Some(idx) = renderer.armory.saved_armies.iter().position(|d| d.name == "CAIMAN SKY-IRON PURGE") {
        renderer.armory.active_army_idx = idx;
        renderer.armory.active_deck = renderer.armory.saved_armies[idx].clone();
    }
    renderer.armory.picker_tab = None;
    renderer.armory.platoon_view = true;
    if let Some(cidx) = renderer.armory.active_deck.cards.iter().position(|c| c.unit_type == 116) {
        renderer.armory.selected_card_idx = Some(cidx);
        renderer.armory.inspected_unit = 116;
    }
    renderer.armory.turntable_frame = 18;
    snap(&mut renderer, &sess, &empty_sel, true, "11_armory_platoons.png");

    // 12: Studio Armory — Unit Picker w/ Trait Filter Chips
    renderer.armory.platoon_view = false;
    renderer.armory.picker_tab = Some(TAB_ARM);
    renderer.armory.picker_trait_filter = 0;
    snap(&mut renderer, &sess, &empty_sel, true, "12_armory_picker.png");

    // 13a: Unified Floating In-Game Tactical HUD (Human Player — Call-In Cards, +WAVE & Orders Matrix!)
    sess.state.blue_ai = 0;
    renderer.show_armory = false;
    renderer.show_launch_menu = false;
    renderer.menu.screen = MenuScreen::InGame;
    renderer.fog_of_war = true;
    renderer.active_deck_tab = TAB_INF;
    renderer.update_fog_of_war(&sess.state, true);
    snap(&mut renderer, &sess, &sp_sel, false, "13_unified_hud.png");

    // 13b: Single Selected Unit Dossier + Full Orders Matrix
    let mut one_sel = BTreeSet::new();
    one_sel.insert(ifv_id);
    snap(&mut renderer, &sess, &one_sel, false, "13b_unified_hud_single.png");

    // 14: Citizen Sleeper Frosted Blur Pause Overlay (over live battle!)
    renderer.menu.screen = MenuScreen::Paused;
    snap(&mut renderer, &sess, &sp_sel, true, "14_pause_frosted.png");

    // 15: Wasteland Atmospheric Victory Epilogue
    sess.state.winner = 0;
    sess.state.score[0] = 2000;
    sess.state.score[1] = 1140;
    sess.state.kills[0] = 42;
    sess.state.kills[1] = 19;
    renderer.menu.screen = MenuScreen::EndGame;
    snap(&mut renderer, &sess, &empty_sel, true, "15_victory_epilogue.png");

    // 16: 1280x720 Compact Responsiveness Check (HUD)
    sess.state.winner = -1;
    renderer.resize_fb(1280, 720);
    renderer.menu.screen = MenuScreen::InGame;
    let disp720 = DisplaySettings { win_w: 1280, win_h: 720, ..DisplaySettings::default() };
    renderer.render(&sess, &one_sel, false, 1.0, AudioHudState { muted: false, music_on: true, active_voices: 16 }, &disp720);
    renderer.write_png(&format!("{dir}/16_hud_720p.png")).expect("write 720p hud png");

    println!("Wrote 17 menu & HUD QA screenshots (1080p + 720p) to {dir}");
}

