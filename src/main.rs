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
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

use neon_order::audio::synth::SfxId;
use neon_order::audio::SoundEngine;
use neon_order::engine::actions::{action_def, unit_supports_action, ActionId};
use neon_order::engine::deck::ArmyDeck;
use neon_order::engine::factions::{
    faction_transports, FACTION_AEGIS, FACTION_FERRUM, NUM_UNIT_TYPES,
};
use neon_order::engine::maps::MAPS;
use neon_order::engine::math::{atan2_256, FP_SHIFT};
use neon_order::engine::replay::{GameSession, SessionMode};
use neon_order::engine::sim::Simulation;
use neon_order::engine::state::{SimState, STATE_BYTE_SIZE};
use neon_order::engine::types::*;
use neon_order::render::framebuffer::*;
use neon_order::render::smoke_fx::ActiveExplosion;

const REPLAY_PATH: &str = "neon_order_replay.nor";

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
        kind: VEV_EXPLOSION, team: 0, x0: (117 * TILE_PX) as i16, y0: (118 * TILE_PX) as i16, x1: 28, y1: UTYPE_WALKER as i16, val: 0, text: "",
    };
    fx_s.sim.events[1] = neon_order::engine::types::VisualEvent {
        kind: VEV_BUILDING_COLLAPSE, team: 0, x0: (111 * TILE_PX) as i16, y0: (117 * TILE_PX) as i16, x1: 36, y1: 0, val: 0, text: "",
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

struct App {
    window: Option<Rc<Window>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    surf_w: u32,
    surf_h: u32,
    session: GameSession,
    renderer: PixelRenderer,
    display: DisplaySettings,
    audio: SoundEngine,
    selected: BTreeSet<usize>,
    control_groups: [Vec<usize>; 10],
    last_group_key: Option<(usize, Instant)>,
    active_formation: u8,
    keys: BTreeSet<KeyCode>,
    paused: bool,
    speed: f32,
    drag_start_fb: Option<(i32, i32)>,
    rmb_drag: Option<RmbFormationPreview>,
    mid_drag_last: Option<(i32, i32)>,
    scrub_dragging: bool,
    mini_dragging: bool,
    shift_down: bool,
    ctrl_down: bool,
    alt_down: bool,
    z_used_while_held: bool,
    last_frame: Instant,
    accum_sec: f64,
    last_click_time: Instant,
    last_click_unit: i32,
    known_blue_units: [bool; MAX_UNITS],
    ai_deploy_auto_launch_ticks: i32,
    last_ai_vs_ai: bool,
}

impl App {
    fn new() -> Self {
        let audio = SoundEngine::new(true);
        println!("NEON ORDER Audio Engine: {}", audio.backend_label);
        let renderer = PixelRenderer::new();
        let mut session = GameSession::new_on_map(0x51a7_c0de, 1, 0);
        session.init_custom_match_with_diff(
            0x51a7_c0de,
            1,
            0,
            renderer.armory.launch_deck_for(0),
            renderer.armory.launch_deck_for(1),
            renderer.selected_ai_diff,
        );
        Self {
            window: None,
            surface: None,
            surf_w: 0,
            surf_h: 0,
            session,
            renderer,
            display: DisplaySettings::default(),
            audio,
            selected: BTreeSet::new(),
            control_groups: std::array::from_fn(|_| Vec::new()),
            last_group_key: None,
            active_formation: FORM_PRESERVE,
            keys: BTreeSet::new(),
            paused: true,
            speed: 1.0,
            drag_start_fb: None,
            rmb_drag: None,
            mid_drag_last: None,
            scrub_dragging: false,
            mini_dragging: false,
            shift_down: false,
            ctrl_down: false,
            alt_down: false,
            z_used_while_held: false,
            last_frame: Instant::now(),
            accum_sec: 0.0,
            last_click_time: Instant::now(),
            last_click_unit: -1,
            known_blue_units: [false; MAX_UNITS],
            ai_deploy_auto_launch_ticks: 0,
            last_ai_vs_ai: false,
        }
    }

    #[inline]
    fn is_shift_held(&self) -> bool {
        self.shift_down || self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight)
    }

    #[inline]
    fn is_ctrl_held(&self) -> bool {
        self.ctrl_down || self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight)
    }

    #[inline]
    fn is_alt_held(&self) -> bool {
        self.alt_down || self.keys.contains(&KeyCode::AltLeft) || self.keys.contains(&KeyCode::AltRight)
    }

    #[inline]
    fn is_endgame_overlay_open(&self) -> bool {
        self.session.state.winner != -1
            && self.session.mode == SessionMode::Live
            && !self.renderer.show_launch_menu
    }

    fn start_watch_replay(&mut self) {
        self.session.mode = SessionMode::Replay;
        self.session.seek_to_tick(0);
        self.renderer.clear_cosmetics();
        self.renderer.ability_mode = AbilityMode::None;
        self.rmb_drag = None;
        self.drag_start_fb = None;
        self.renderer.drag_box_fb = None;
        self.paused = false;
        self.audio.play_ui(SfxId::UiAlert);
        self.renderer.toast(format!("WATCHING BATTLE REPLAY (0..{}T)", self.session.max_recorded_tick), 160);
    }

    fn rematch_current(&mut self) {
        self.renderer.selected_map_id = self.session.state.map_id;
        self.renderer.launch_ai_vs_ai = self.last_ai_vs_ai;
        self.start_skirmish(self.last_ai_vs_ai);
    }

    fn sync_renderer_groups(&mut self) {
        let s = &*self.session.state;
        for slot in 0..10 {
            self.control_groups[slot].retain(|&u| u < MAX_UNITS && s.u_active[u] != 0 && s.u_team[u] == 0);
            self.renderer.control_groups[slot].clear();
            self.renderer.control_groups[slot].extend_from_slice(&self.control_groups[slot]);
        }
        self.renderer.active_formation = self.active_formation;
        self.renderer.rmb_drag_preview = self.rmb_drag;
    }

    fn assign_control_group(&mut self, slot: usize, additive: bool) {
        let s = &*self.session.state;
        let sel_units: Vec<usize> = self.selected.iter()
            .copied()
            .filter(|&u| u < MAX_UNITS && s.u_active[u] != 0 && s.u_team[u] == 0 && s.u_state[u] != STATE_EMBARKED)
            .collect();
        let key_num = if slot == 9 { 0 } else { slot + 1 };
        if additive {
            for u in sel_units {
                if !self.control_groups[slot].contains(&u) {
                    self.control_groups[slot].push(u);
                }
            }
            self.sync_renderer_groups();
            self.audio.play_ui(SfxId::UiSelect);
            self.renderer.toast(format!("SQUAD GROUP {} UPDATED ({} UNITS)", key_num, self.control_groups[slot].len()), 100);
        } else {
            self.control_groups[slot] = sel_units;
            self.sync_renderer_groups();
            self.audio.play_ui(SfxId::UiSelect);
            let cnt = self.control_groups[slot].len();
            if cnt == 0 {
                self.renderer.toast(format!("SQUAD GROUP {} CLEARED", key_num), 90);
            } else {
                self.renderer.toast(format!("SQUAD GROUP {} ASSIGNED ({} UNITS)", key_num, cnt), 110);
            }
        }
    }

    fn sync_platoon_control_groups(&mut self, initial_reset: bool) {
        let s = &*self.session.state;
        if initial_reset {
            self.known_blue_units.fill(false);
            for g in &mut self.control_groups {
                g.clear();
            }
        }
        for i in 0..MAX_UNITS {
            let active_blue = s.u_active[i] != 0 && s.u_team[i] == 0;
            if !active_blue {
                self.known_blue_units[i] = false;
                continue;
            }
            if !self.known_blue_units[i] {
                self.known_blue_units[i] = true;
                let plt = s.u_platoon[i];
                if (plt as usize) < MAX_PLATOONS {
                    let g = &mut self.control_groups[plt as usize];
                    if !g.contains(&i) {
                        g.push(i);
                    }
                }
            }
        }
        self.sync_renderer_groups();
    }

    fn select_control_group(&mut self, slot: usize) {
        self.sync_renderer_groups();
        let s = &*self.session.state;
        self.renderer.active_wave_platoon = (slot as u8).min((MAX_PLATOONS - 1) as u8);
        let plt_form = s.platoon_form[0][slot.min(MAX_PLATOONS - 1)];
        let living: Vec<usize> = self.control_groups[slot].iter()
            .copied()
            .filter(|&u| u < MAX_UNITS && s.u_active[u] != 0 && s.u_team[u] == 0 && s.u_state[u] != STATE_EMBARKED)
            .collect();
        let key_num = if slot == 9 { 0 } else { slot + 1 };
        if living.is_empty() {
            let has_cards = (0..(s.deck_card_cnt[0].max(0) as usize).min(MAX_DECK_CARDS))
                .any(|c| s.deck_platoon[0][c] == slot as u8 && s.deck_rem[0][c] > 0);
            if has_cards {
                self.renderer.toast(format!("PLATOON [{}] READY IN RESERVE - CLICK +WAVE[{}] TO DEPLOY!", key_num, key_num), 110);
            } else {
                self.renderer.toast(format!("GROUP {} EMPTY - SELECT UNITS & PRESS CTRL+{}", key_num, key_num), 90);
            }
            return;
        }
        self.selected.clear();
        for &u in &living {
            self.selected.insert(u);
        }
        self.active_formation = plt_form;
        self.renderer.active_formation = plt_form;
        self.audio.play_ui(SfxId::UiSelect);

        let now = Instant::now();
        if matches!(self.last_group_key, Some((prev_slot, t)) if prev_slot == slot && now.duration_since(t) < Duration::from_millis(350)) {
            let mut sx = 0i64;
            let mut sy = 0i64;
            for &u in &living {
                sx += (s.u_x[u] >> FP_SHIFT) as i64;
                sy += (s.u_y[u] >> FP_SHIFT) as i64;
            }
            let n = living.len() as i64;
            self.renderer.glide_camera_to_world((sx / n) as i32, (sy / n) as i32);
            self.last_group_key = None;
            self.renderer.toast(format!("CENTERED PLATOON [{}] ({} UNITS | {})", key_num, living.len(), formation_label(plt_form)), 70);
        } else {
            self.last_group_key = Some((slot, now));
            self.renderer.toast(format!("PLATOON [{}] SELECTED ({} UNITS | {})", key_num, living.len(), formation_label(plt_form)), 65);
        }
    }

    fn prime_spawn_unit(&mut self, ut: u8) {
        if self.session.mode != SessionMode::Live || self.session.state.winner != -1 || (ut as usize) >= UNIT_DEFS.len() {
            return;
        }
        let def = &UNIT_DEFS[ut as usize];
        self.audio.play_ui(SfxId::UiSelect);
        self.renderer.ability_mode = AbilityMode::Spawn(ut);
        let tier_txt = match def.deploy_tier {
            DEPLOY_RECON => " [RECON FWD]",
            DEPLOY_INFILTRATE => " [INFILTRATOR]",
            _ => "",
        };
        self.renderer.toast(format!("DEPLOY {} ({} REQ){} - CLICK MAP", def.name, def.cost, tier_txt), 140);
    }

    fn prime_spawn_card(&mut self, card_slot: u8) {
        if self.session.mode != SessionMode::Live || self.session.state.winner != -1 {
            return;
        }
        let s = &*self.session.state;
        let si = card_slot as usize;
        if si >= (s.deck_card_cnt[0].max(0) as usize).min(MAX_DECK_CARDS) {
            return;
        }
        let ut = s.deck_unit[0][si];
        if (ut as usize) >= NUM_UNIT_TYPES {
            return;
        }
        let trn = s.deck_trn[0][si];
        let rem = s.deck_rem[0][si];
        let def = &UNIT_DEFS[ut as usize];
        let mut total_cost = def.cost;
        if trn != NO_TRANSPORT && (trn as usize) < NUM_UNIT_TYPES {
            total_cost += UNIT_DEFS[trn as usize].cost;
        }
        if rem == 0 {
            self.audio.play_ui(SfxId::UiAlert);
            self.renderer.toast(format!("{} CARD DEPLETED (0 LEFT)", def.name), 100);
            return;
        }
        if s.req[0] < total_cost {
            self.audio.play_ui(SfxId::UiAlert);
            self.renderer.toast(format!("NEED {} REQ FOR {} (HAVE {})", total_cost, def.name, s.req[0]), 110);
            return;
        }
        self.audio.play_ui(SfxId::UiSelect);
        self.renderer.ability_mode = AbilityMode::SpawnCard(card_slot);
        let tier_txt = match def.deploy_tier {
            DEPLOY_RECON => " [RECON FWD]",
            DEPLOY_INFILTRATE => " [INFILTRATOR]",
            _ => "",
        };
        self.renderer.toast(
            format!("CALL-IN {} ({} REQ, {} LEFT){} - CLICK MAP", def.name, total_cost, rem, tier_txt),
            140,
        );
    }

    /// Unified First-Class Action Trigger (handles both hotkey presses and HUD Action Pill clicks!).
    fn trigger_action(&mut self, id: ActionId) -> bool {
        if id == ActionId::ReverseToggle {
            self.renderer.reverse_move_mode = !self.renderer.reverse_move_mode;
            self.audio.play_ui(SfxId::UiSelect);
            self.renderer.toast(
                if self.renderer.reverse_move_mode { "REVERSE MOVE: ON (RMB TO REVERSE)" } else { "REVERSE MOVE: OFF" },
                90,
            );
            return true;
        }
        if self.session.mode != SessionMode::Live || self.session.state.winner != -1 {
            return false;
        }
        let s = &*self.session.state;
        match id {
            ActionId::StealthToggle => {
                let ids: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if ids.is_empty() { return false; }
                let any_off = ids.iter().any(|&uid| s.u_stealth_mode[uid as usize] == 0);
                let n = ids.len();
                self.session.enqueue_command(Command::action(0, id, ids, 0, 0, -1, 0));
                self.audio.play_ui(SfxId::UiSelect);
                self.renderer.toast(
                    if any_off {
                        format!("STEALTH MODE ON ({} SQUAD(S)): HOLD FIRE & 0 INFLUENCE [H]", n)
                    } else {
                        format!("STEALTH MODE OFF ({} SQUAD(S)): WEAPONS FREE [H]", n)
                    },
                    115,
                );
                true
            }
            ActionId::RadarToggle => {
                let ids: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if ids.is_empty() { return false; }
                let n = ids.len();
                self.session.enqueue_command(Command::action(0, id, ids, 0, 0, -1, 0));
                self.audio.play_ui(SfxId::UiSelect);
                self.renderer.toast(format!("RADAR EMISSIONS TOGGLED ON {} AA UNIT(S) [R]", n), 110);
                true
            }
            ActionId::UnloadNow => {
                let mut cs: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if cs.is_empty() {
                    for i in 0..MAX_UNITS {
                        if s.u_active[i] != 0 && s.u_team[i] == 0 && unit_supports_action(s, i, id) {
                            cs.push(i as u16);
                            break;
                        }
                    }
                }
                if !cs.is_empty() {
                    let n = cs.len();
                    self.session.enqueue_command(Command::action(0, id, cs, 0, 0, -1, 0));
                    self.audio.play_ui(SfxId::UiOrder);
                    self.renderer.toast(format!("UNLOADING {} TRANSPORT(S)!", n), 90);
                    true
                } else {
                    self.renderer.toast("NO LOADED TRANSPORTS TO UNLOAD", 80);
                    false
                }
            }
            ActionId::Evacuate => {
                let garr: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if garr.is_empty() { return false; }
                self.session.enqueue_command(Command::action(0, id, garr, 0, 0, -1, 0));
                self.audio.play_ui(SfxId::UiOrder);
                true
            }
            ActionId::Stop => {
                if self.selected.is_empty() { return false; }
                let ids: Vec<u16> = self.selected.iter().map(|&u| u as u16).collect();
                self.session.enqueue_command(Command::action(0, id, ids, 0, 0, -1, 0));
                self.renderer.ability_mode = AbilityMode::None;
                self.audio.play_ui(SfxId::UiOrder);
                true
            }
            ActionId::Burrow => {
                // If any selected Mole Drill-APC is already underground, surface it immediately!
                let burrowed: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id) && s.u_sub_depth[u] > 0)
                    .map(|u| u as u16)
                    .collect();
                if !burrowed.is_empty() {
                    let x_fp = s.u_x[burrowed[0] as usize];
                    let y_fp = s.u_y[burrowed[0] as usize];
                    self.session.enqueue_command(Command::action(0, id, burrowed, x_fp, y_fp, -1, 0));
                    self.renderer.ability_mode = AbilityMode::None;
                    self.audio.play_ui(SfxId::UiOrder);
                    self.renderer.toast("MOLE DRILL-APC SURFACING!", 100);
                    return true;
                }
                self.arm_targeted_action(id)
            }
            ActionId::Smoke if self.is_shift_held() => {
                let smokers: Vec<(u16, i32, i32)> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| (u as u16, s.u_x[u], s.u_y[u]))
                    .collect();
                if !smokers.is_empty() {
                    for &(uid, x_fp, y_fp) in &smokers {
                        self.session.enqueue_command(Command::action(0, id, vec![uid], x_fp, y_fp, -1, 0));
                    }
                    self.renderer.ability_mode = AbilityMode::None;
                    self.audio.play_ui(SfxId::UiOrder);
                    self.renderer.toast(format!("DEPLOYING SELF-SMOKE ({} UNIT(S))!", smokers.len()), 95);
                    return true;
                }
                self.arm_targeted_action(id)
            }
            _ => self.arm_targeted_action(id),
        }
    }

    fn arm_targeted_action(&mut self, id: ActionId) -> bool {
        let ad = action_def(id);
        let require_capable = matches!(
            id,
            ActionId::Jetpack
                | ActionId::Phase
                | ActionId::Burrow
                | ActionId::Smoke
                | ActionId::FirePosHe
                | ActionId::FirePosSmoke
        );
        if require_capable || id == ActionId::UnloadAt {
            let s = &*self.session.state;
            let has_sel = self.selected.iter().any(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id));
            if !has_sel {
                let found = if id == ActionId::UnloadAt {
                    (0..MAX_UNITS).find(|&i| s.u_active[i] != 0 && s.u_team[i] == 0 && s.u_passenger_cnt[i] > 0)
                } else {
                    (0..MAX_UNITS).find(|&i| {
                        s.u_active[i] != 0
                            && s.u_team[i] == 0
                            && s.u_state[i] != STATE_EMBARKED
                            && unit_supports_action(s, i, id)
                    })
                };
                if let Some(u) = found {
                    self.selected.clear();
                    self.selected.insert(u);
                } else if require_capable {
                    self.audio.play_ui(SfxId::UiAlert);
                    self.renderer.toast(format!("NO {} UNIT AVAILABLE", ad.label), 95);
                    return false;
                }
            }
        }
        self.audio.play_ui(SfxId::UiSelect);
        self.renderer.ability_mode = AbilityMode::Action(id);
        self.renderer.toast(format!("{} - {}", ad.label, ad.cursor_label), 120);
        true
    }

    /// Unified LMB target execution for any armed `AbilityMode::Action(id)`!
    fn execute_targeted_action(&mut self, id: ActionId, fx: i32, fy: i32, wx: i32, wy: i32) {
        let x_fp = wx << FP_SHIFT;
        let y_fp = wy << FP_SHIFT;
        match id {
            ActionId::Jetpack | ActionId::Phase | ActionId::Burrow | ActionId::Smoke => {
                let s = &*self.session.state;
                let matching: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if !matching.is_empty() {
                    self.session.enqueue_command(Command::action(0, id, matching, x_fp, y_fp, -1, 0));
                    self.audio.play_ui(SfxId::UiOrder);
                }
            }
            ActionId::FirePosHe | ActionId::FirePosSmoke => {
                let s = &*self.session.state;
                let arty_ids: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if !arty_ids.is_empty() {
                    self.session.enqueue_command(Command::action(0, id, arty_ids, x_fp, y_fp, -1, 0));
                    self.audio.play_ui(SfxId::UiOrder);
                    self.renderer.toast(
                        if id == ActionId::FirePosSmoke { "ARTY SMOKE BARRAGE FIRED!" } else { "ARTY FIRE POSITION ORDERED!" },
                        100,
                    );
                }
            }
            ActionId::AttackMove => {
                let ids: Vec<u16> = self.selected.iter().map(|&u| u as u16).collect();
                if !ids.is_empty() {
                    let flags = 1 | ((self.active_formation & 7) << 2);
                    self.session.enqueue_command(Command::move_formation(0, ids, x_fp, y_fp, -1, flags));
                    self.audio.play_ui(SfxId::UiOrder);
                }
            }
            ActionId::Board => {
                let c = self.pick_unit_at_fb(fx, fy, Some(0));
                if c >= 0 {
                    let ci = c as usize;
                    let td = &UNIT_DEFS[self.session.state.u_type[ci] as usize];
                    if td.transport_cap > 0 {
                        if self.session.state.u_passenger_cnt[ci] >= td.transport_cap {
                            self.renderer.toast(format!("{} IS FULL ({}/{})", td.code, td.transport_cap, td.transport_cap), 90);
                        } else {
                            let inf: Vec<u16> = self.selected.iter()
                                .copied()
                                .filter(|&u| u != ci && self.session.state.u_active[u] != 0 && UNIT_DEFS[self.session.state.u_type[u] as usize].move_class == MOVE_INFANTRY)
                                .map(|u| u as u16)
                                .collect();
                            if !inf.is_empty() {
                                self.session.enqueue_command(Command::action(0, id, inf, 0, 0, c as i16, 0));
                                self.audio.play_ui(SfxId::UiOrder);
                                self.renderer.toast(format!("BOARDING {} ({}/{})", td.code, self.session.state.u_passenger_cnt[ci], td.transport_cap), 90);
                            } else {
                                self.renderer.toast("SELECT INFANTRY FIRST TO BOARD TRANSPORT!", 90);
                            }
                        }
                    }
                }
            }
            ActionId::UnloadAt => {
                let s = &*self.session.state;
                let mut transports: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, ActionId::UnloadNow))
                    .map(|u| u as u16)
                    .collect();
                if transports.is_empty() {
                    transports = self.selected.iter()
                        .copied()
                        .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, ActionId::UnloadAt))
                        .map(|u| u as u16)
                        .collect();
                }
                if transports.is_empty() {
                    for i in 0..MAX_UNITS {
                        if s.u_active[i] != 0 && s.u_team[i] == 0 && s.u_passenger_cnt[i] > 0 {
                            transports.push(i as u16);
                            break;
                        }
                    }
                }
                if !transports.is_empty() {
                    let bldg = s.building_at_world(wx, wy);
                    let target_bldg = if bldg >= 0 && s.b_team[bldg as usize] != 1 { bldg } else { -1 };
                    let is_dep = s.phase == PHASE_DEPLOY;
                    self.session.enqueue_command(Command::action(0, id, transports, x_fp, y_fp, target_bldg, 0));
                    self.audio.play_ui(SfxId::UiOrder);
                    if is_dep {
                        self.renderer.toast(if target_bldg >= 0 { "QUEUED OPENING DROP -> GARRISON!" } else { "QUEUED OPENING UNLOAD AT POSITION!" }, 110);
                    } else {
                        self.renderer.toast(if target_bldg >= 0 { "TRANSPORT: DRIVE & GARRISON BUILDING!" } else { "TRANSPORT: DRIVE & UNLOAD AT POSITION!" }, 110);
                    }
                } else {
                    self.renderer.toast("NO TRANSPORT SELECTED FOR UNLOAD-AT!", 90);
                }
            }
            _ => {}
        }
    }

    fn dispatch_armory_action(&mut self, action: ArmoryAction) {
        if action == ArmoryAction::None {
            return;
        }
        let msg = self.renderer.apply_armory_action(action);
        match action {
            ArmoryAction::PickerAddCard | ArmoryAction::LaunchWithDeck | ArmoryAction::LaunchWithRedDeck => {
                self.audio.play_ui(SfxId::UiSpawn);
            }
            ArmoryAction::DeleteArmy | ArmoryAction::RemoveDeckCard(_) => self.audio.play_ui(SfxId::UiAlert),
            _ => self.audio.play_ui(SfxId::UiSelect),
        }
        if matches!(action, ArmoryAction::LaunchWithDeck | ArmoryAction::LaunchWithRedDeck | ArmoryAction::BackToMenu) {
            self.sync_launch_preview(false);
        }
        if !self.renderer.show_armory
            && let Some(m) = msg
        {
            self.renderer.toast(m, 140);
        }
    }

    fn cycle_formation(&mut self) {
        self.active_formation = next_formation(self.active_formation);
        self.renderer.active_formation = self.active_formation;
        self.audio.play_ui(SfxId::UiSelect);
        self.renderer.toast(format!("FORMATION: {} [T: KEEP/LINE/WEDGE/COL/SPREAD]", formation_label(self.active_formation)), 110);
    }

    fn execute_rmb_release(&mut self, prev: RmbFormationPreview, rel_fx: i32, rel_fy: i32) {
        if self.session.mode != SessionMode::Live || self.selected.is_empty() {
            return;
        }
        let ids: Vec<u16> = self.selected.iter()
            .copied()
            .filter(|&u| u < MAX_UNITS && self.session.state.u_active[u] != 0 && self.session.state.u_team[u] == 0 && self.session.state.u_state[u] != STATE_EMBARKED)
            .map(|u| u as u16)
            .collect();
        if ids.is_empty() {
            return;
        }

        let z_held = self.keys.contains(&KeyCode::KeyZ);
        if z_held {
            self.z_used_while_held = true;
        }
        let reverse = z_held || self.renderer.reverse_move_mode;
        let is_deploy = self.session.state.phase == PHASE_DEPLOY;
        let form_bits = (self.active_formation & 7) << 2;

        // 1. RMB Drag (>= 14 px): Explicit Oriented Formation Place (Deploy) or Formation Move (Battle / Shift-Queue)!
        if prev.dragged {
            let ax_fp = prev.anchor_wx << FP_SHIFT;
            let ay_fp = prev.anchor_wy << FP_SHIFT;
            if is_deploy && !prev.queue_order {
                let n = ids.len();
                self.session.enqueue_command(Command::deploy_place(0, ids, ax_fp, ay_fp, prev.facing256, self.active_formation));
                self.renderer.toast(format!("DEPLOYED {} FORMATION ({} UNITS)", formation_label(self.active_formation), n), 85);
            } else {
                let mut flags = form_bits;
                if !is_deploy && self.is_shift_held() { flags |= 1; }
                if reverse { flags |= 2; }
                self.session.enqueue_command(Command::move_formation(0, ids, ax_fp, ay_fp, prev.facing256, flags));
                if is_deploy {
                    self.renderer.toast(format!("QUEUED OPENING {} ORDER!", formation_label(self.active_formation)), 85);
                }
            }
            self.audio.play_ui(SfxId::UiOrder);
            return;
        }

        // 2. Plain RMB Click (< 14 px): Context-smart Boarding / Attack / Garrison / Formation Move or Deploy Place!
        let (wx, wy) = (prev.anchor_wx, prev.anchor_wy);
        let friendly = self.pick_unit_at_fb(rel_fx, rel_fy, Some(0));
        if friendly >= 0 {
            let fi = friendly as usize;
            let td = &UNIT_DEFS[self.session.state.u_type[fi] as usize];
            if td.transport_cap > 0 && self.session.state.u_passenger_cnt[fi] < td.transport_cap {
                let inf: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| u != fi && self.session.state.u_active[u] != 0 && UNIT_DEFS[self.session.state.u_type[u] as usize].move_class == MOVE_INFANTRY)
                    .map(|u| u as u16)
                    .collect();
                if !inf.is_empty() {
                    self.session.enqueue_command(Command::load(0, inf, friendly as i16));
                    self.audio.play_ui(SfxId::UiOrder);
                    self.renderer.toast(format!("BOARDING {} ({}/{})", td.code, self.session.state.u_passenger_cnt[fi], td.transport_cap), 90);
                    return;
                }
            }
        }

        let enemy = self.pick_unit_at_fb(rel_fx, rel_fy, Some(1));
        let bldg = self.session.state.building_at_world(wx, wy);
        if enemy >= 0 && self.session.state.u_garrison_bldg[enemy as usize] < 0 {
            self.session.enqueue_command(Command::attack_unit(0, ids, enemy as i16));
        } else if bldg >= 0 {
            let hb = bldg as usize;
            let has_inf = self.selected.iter().any(|&u| UNIT_DEFS[self.session.state.u_type[u] as usize].can_garrison);
            let force_demolish = self.is_alt_held();
            if self.session.state.b_team[hb] == 1 || force_demolish || !has_inf {
                self.session.enqueue_command(Command::attack_building(0, ids, bldg));
            } else {
                self.session.enqueue_command(Command::garrison(0, ids, bldg));
            }
        } else if enemy >= 0 {
            self.session.enqueue_command(Command::attack_unit(0, ids, enemy as i16));
        } else if self.is_alt_held() && !is_deploy {
            let arty_ids: Vec<u16> = ids.iter()
                .copied()
                .filter(|&u| (UNIT_DEFS[self.session.state.u_type[u as usize] as usize].traits & TRAIT_INDIRECT_ARTY) != 0)
                .collect();
            if !arty_ids.is_empty() {
                let smoke = self.is_shift_held();
                self.session.enqueue_command(Command::fire_pos(0, arty_ids, wx << FP_SHIFT, wy << FP_SHIFT, smoke));
                self.renderer.toast(if smoke { "ARTY SMOKE BARRAGE ORDERED!" } else { "ARTY FIRE POSITION ORDERED!" }, 100);
            } else {
                let mut flags = form_bits;
                if self.is_shift_held() { flags |= 1; }
                if reverse { flags |= 2; }
                self.session.enqueue_command(Command::move_formation(0, ids, wx << FP_SHIFT, wy << FP_SHIFT, -1, flags));
            }
        } else if is_deploy {
            if self.is_shift_held() || prev.queue_order {
                let mut flags = form_bits;
                if reverse { flags |= 2; }
                self.session.enqueue_command(Command::move_formation(0, ids, wx << FP_SHIFT, wy << FP_SHIFT, -1, flags));
                self.renderer.toast("QUEUED OPENING MOVE ORDER!", 80);
            } else {
                self.session.enqueue_command(Command::deploy_place(0, ids, wx << FP_SHIFT, wy << FP_SHIFT, -1, self.active_formation));
            }
        } else {
            let mut flags = form_bits;
            if self.is_shift_held() { flags |= 1; }
            if reverse { flags |= 2; }
            self.session.enqueue_command(Command::move_formation(0, ids, wx << FP_SHIFT, wy << FP_SHIFT, -1, flags));
        }
        self.audio.play_ui(SfxId::UiOrder);
    }

    fn apply_display_settings(&mut self) {
        let (fw, fh) = self.display.target_fb_size();
        self.renderer.resize_fb(fw, fh);
        if let Some(win) = &self.window {
            let fs = if self.display.fullscreen {
                Some(Fullscreen::Borderless(None))
            } else {
                None
            };
            win.set_fullscreen(fs);
        }
    }

    fn sync_launch_preview(&mut self, reset_cam: bool) {
        let map_id = self.renderer.selected_map_id;
        let ai_diff = self.renderer.selected_ai_diff;
        let blue_deck = self.renderer.armory.launch_deck_for(0);
        let red_deck = self.renderer.armory.launch_deck_for(1);
        self.session.init_custom_match_with_diff(0x51a7_c0de, 1, map_id, blue_deck, red_deck, ai_diff);
        self.renderer.clear_cosmetics();
        self.renderer.fog_of_war = false; // Show full map cleanly in launch menu preview
        if reset_cam {
            let fit = self.renderer.fit_overview_zoom();
            self.renderer.set_zoom_instant(fit);
            self.renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
        }
    }

    fn select_preview_map(&mut self, map_id: i32) {
        self.renderer.selected_map_id = map_id.rem_euclid(NUM_MAPS as i32);
        self.sync_launch_preview(true);
        self.audio.play_ui(SfxId::UiSelect);
    }

    fn start_skirmish(&mut self, ai_vs_ai: bool) {
        self.selected.clear();
        for g in &mut self.control_groups { g.clear(); }
        self.last_group_key = None;
        self.rmb_drag = None;
        self.active_formation = FORM_PRESERVE;
        self.ai_deploy_auto_launch_ticks = 0;
        self.last_ai_vs_ai = ai_vs_ai;
        self.renderer.launch_ai_vs_ai = ai_vs_ai;
        self.renderer.clear_cosmetics();
        self.renderer.ability_mode = AbilityMode::None;
        self.renderer.show_keys_overlay = false;
        self.renderer.reverse_move_mode = false;
        self.renderer.active_formation = FORM_PRESERVE;
        let map_id = self.renderer.selected_map_id;
        let ai_diff = self.renderer.selected_ai_diff;
        let seed = (self.last_frame.elapsed().subsec_nanos() ^ 0x51a7_c0de) | 1;
        let blue_deck = self.renderer.armory.launch_deck_for(0);
        let red_deck = self.renderer.armory.launch_deck_for(1);
        let b_name = blue_deck.name.clone();
        let r_name = red_deck.name.clone();

        // Single Unified Game Mode: WARNO Conquest Skirmish (Pre-Battle Paced Deploy -> Live Conquest to 2,000 VP!)
        self.session.init_custom_match_with_diff(seed, 1, map_id, blue_deck, red_deck, ai_diff);
        // Paced AI deployment: 5 ticks (0.25s) per placement beat (~4.5s total, Blue & Red staggered by 0.125s!)
        self.session.enqueue_command(Command::set_deploy_pace(5));
        if ai_vs_ai {
            self.session.enqueue_command(Command::set_blue_ai(true));
        }

        self.renderer.show_armory = false;
        self.renderer.active_deck_tab = TAB_INF;
        self.speed = 1.0;

        if ai_vs_ai {
            let fit = self.renderer.fit_overview_zoom();
            self.renderer.set_zoom_instant((fit * 1.10).clamp(0.42, 0.62));
            self.renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
            self.renderer.fog_of_war = false; // Spectator vision so both AIs' paced deployments are clearly visible!
        } else {
            self.renderer.set_zoom_instant(0.56);
            self.renderer.center_camera_on_world(68 * TILE_PX, 118 * TILE_PX);
            self.renderer.fog_of_war = true;
        }

        self.paused = false;
        self.renderer.show_launch_menu = false;
        self.renderer.show_video_menu = false;
        self.renderer.show_objectives = false;
        self.audio.play_ui(SfxId::UiSpawn);

        let mname = MAPS[(map_id as usize) % NUM_MAPS].code;
        let dname = AI_DIFF_NAMES[(ai_diff as usize) % NUM_AI_DIFFS];
        if ai_vs_ai {
            self.renderer.toast(format!("{mname} // AI VS AI DEPLOY: {b_name} VS {r_name} [{dname} AI]"), 240);
        } else {
            // Auto-populate Regiment Control Groups 1..9, 0 directly from Army Platoon assignments!
            self.sync_platoon_control_groups(true);
            let first_plt = (0..MAX_PLATOONS)
                .find(|&p| self.control_groups[p].iter().any(|&u| {
                    let st = &self.session.state;
                    st.u_active[u] != 0 && st.u_state[u] != STATE_EMBARKED
                }))
                .unwrap_or(0);
            for &u in &self.control_groups[first_plt] {
                if self.session.state.u_active[u] != 0 && self.session.state.u_state[u] != STATE_EMBARKED {
                    self.selected.insert(u);
                }
            }
            self.renderer.active_wave_platoon = first_plt as u8;
            self.active_formation = self.session.state.platoon_form[0][first_plt];
            self.renderer.active_formation = self.active_formation;
            self.renderer.toast(format!("{mname} // DEPLOY PHASE [{dname} AI]: PLATOONS 1-0 BOUND, SPACE:LAUNCH!"), 260);
        }
        self.sync_renderer_groups();
    }

    fn pick_unit_at_fb(&self, fx: i32, fy: i32, team_filter: Option<u8>) -> i32 {
        let s = &*self.session.state;
        let mut best = -1i32;
        let mut best_d = ((22.0 * self.renderer.zoom).max(15.0) as i32).pow(2);
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_state[i] == STATE_EMBARKED { continue; }
            if let Some(tf) = team_filter
                && s.u_team[i] != tf
            {
                continue;
            }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let wx = s.u_x[i] >> FP_SHIFT;
            let wy = s.u_y[i] >> FP_SHIFT;
            let ez = world_elev_z(s, wx, wy);
            let g_st = Simulation::unit_garrison_stories(s, i);
            let wz = ez + if def.is_air { 32 } else if g_st > 0 { BLDG_ROOF_Z_PX[g_st] } else if def.id == UTYPE_WALKER { 18 } else { 8 };
            let (ux, uy) = self.renderer.world3_to_fb(wx, wy, wz);
            let dx = ux - fx;
            let dy = uy - fy;
            let d = dx * dx + dy * dy;
            if d < best_d {
                best_d = d;
                best = i as i32;
            }
        }
        best
    }

    fn scrub_to_mouse(&mut self, fx: i32) {
        let sr = self.renderer.layout.scrub_rect;
        let ratio = ((fx - sr.x) as f32 / sr.w.max(1) as f32).clamp(0.0, 1.0);
        let target = (ratio * self.session.max_recorded_tick as f32) as i32;
        self.session.mode = SessionMode::Replay;
        self.paused = true;
        let res = self.session.seek_to_tick(target);
        self.renderer.toast(format!("SEEK T={} (MEMENTO + {}T IN {:.0}US)", res.tick, res.steps_resimulated, res.micros), 90);
    }

    fn pan_minimap(&mut self, fx: i32, fy: i32, smooth: bool) {
        let mr = self.renderer.layout.minimap_rect;
        let nx = ((fx - mr.x) as f32 / mr.w.max(1) as f32).clamp(0.0, 1.0);
        let ny = ((fy - mr.y) as f32 / mr.h.max(1) as f32).clamp(0.0, 1.0);
        let wx = (nx * WORLD_W_PX as f32) as i32;
        let wy = (ny * WORLD_H_PX as f32) as i32;
        if smooth {
            self.renderer.glide_camera_to_world(wx, wy);
        } else {
            self.renderer.center_camera_on_world(wx, wy);
        }
    }

    fn handle_left_click_ui(&mut self, fx: i32, fy: i32) -> bool {
        let lay = self.renderer.layout;

        // 1. [VIDEO] Display & Resolution Modal (highest z-priority!)
        if self.renderer.show_video_menu {
            for (i, r) in lay.video_res_btns.iter().enumerate() {
                if r.contains(fx, fy) {
                    self.display.preset = ALL_RES_PRESETS[i];
                    self.apply_display_settings();
                    self.audio.play_ui(SfxId::UiSelect);
                    self.renderer.toast(format!("RESOLUTION: {} ({}X{})", self.display.preset.label(), self.renderer.fb_w, self.renderer.fb_h), 120);
                    return true;
                }
            }
            for (i, r) in lay.video_scale_btns.iter().enumerate() {
                if r.contains(fx, fy) {
                    self.display.pixel_scale = ALL_PIXEL_SCALES[i];
                    self.display.preset = ResolutionPreset::AutoWindow;
                    self.apply_display_settings();
                    self.audio.play_ui(SfxId::UiSelect);
                    self.renderer.toast(format!("PIXEL SCALE: {} ({}X{})", self.display.pixel_scale.label(), self.renderer.fb_w, self.renderer.fb_h), 120);
                    return true;
                }
            }
            if lay.video_fit_btns[0].contains(fx, fy) {
                self.display.fit_mode = FitMode::AspectFit;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.video_fit_btns[1].contains(fx, fy) {
                self.display.fit_mode = FitMode::Integer;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.video_fullscreen_btn.contains(fx, fy) {
                self.display.fullscreen = !self.display.fullscreen;
                self.apply_display_settings();
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.video_edgepan_btn.contains(fx, fy) {
                self.display.edge_pan = !self.display.edge_pan;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.video_close_btn.contains(fx, fy) || !lay.video_card.contains(fx, fy) {
                self.renderer.show_video_menu = false;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            return true;
        }

        // 1b. [KEYS] Keyboard & Mouse Reference Overlay
        if self.renderer.show_keys_overlay {
            if lay.keys_close_btn.contains(fx, fy) || !lay.keys_card.contains(fx, fy) {
                self.renderer.show_keys_overlay = false;
                self.audio.play_ui(SfxId::UiSelect);
            }
            return true;
        }

        // 1c. Full-Screen 50-AP Battlegroup Armory
        if self.renderer.show_armory {
            let act = self.renderer.armory_hit_test(fx, fy, false);
            self.dispatch_armory_action(act);
            return true;
        }

        // 2. Launch Overlay
        if self.renderer.show_launch_menu {
            if lay.launch_btn_armory.contains(fx, fy) {
                self.renderer.armory.open_for_launch_team(0);
                self.renderer.show_armory = true;
                self.renderer.show_launch_menu = false;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.launch_btn_keys.contains(fx, fy) {
                self.renderer.show_keys_overlay = true;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.launch_btn_video.contains(fx, fy) {
                self.renderer.show_video_menu = true;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            for (idx, r) in lay.launch_map_tabs.iter().enumerate() {
                if r.contains(fx, fy) {
                    self.select_preview_map(idx as i32);
                    return true;
                }
            }
            // Blue & Red Faction + Saved Army Selectors (sync preview immediately!)
            for (fi, r) in lay.launch_blue_fac_btns.iter().enumerate() {
                if r.contains(fx, fy) {
                    self.renderer.armory.set_launch_faction(0, fi as u8);
                    self.sync_launch_preview(false);
                    self.audio.play_ui(SfxId::UiSelect);
                    return true;
                }
            }
            if lay.launch_blue_army_prev.contains(fx, fy) {
                self.renderer.armory.cycle_launch_army(0, -1);
                self.sync_launch_preview(false);
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.launch_blue_army_next.contains(fx, fy) {
                self.renderer.armory.cycle_launch_army(0, 1);
                self.sync_launch_preview(false);
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.launch_blue_army_box.contains(fx, fy) {
                self.renderer.armory.open_for_launch_team(0);
                self.renderer.show_armory = true;
                self.renderer.show_launch_menu = false;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            for (fi, r) in lay.launch_red_fac_btns.iter().enumerate() {
                if r.contains(fx, fy) {
                    self.renderer.armory.set_launch_faction(1, fi as u8);
                    self.sync_launch_preview(false);
                    self.audio.play_ui(SfxId::UiSelect);
                    return true;
                }
            }
            if lay.launch_red_army_prev.contains(fx, fy) {
                self.renderer.armory.cycle_launch_army(1, -1);
                self.sync_launch_preview(false);
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.launch_red_army_next.contains(fx, fy) {
                self.renderer.armory.cycle_launch_army(1, 1);
                self.sync_launch_preview(false);
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.launch_red_army_box.contains(fx, fy) {
                self.renderer.armory.open_for_launch_team(1);
                self.renderer.show_armory = true;
                self.renderer.show_launch_menu = false;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            for (di, r) in lay.launch_diff_btns.iter().enumerate() {
                if r.contains(fx, fy) {
                    self.renderer.selected_ai_diff = di as u8;
                    self.audio.play_ui(SfxId::UiSelect);
                    self.renderer.toast(
                        format!("AI DIFFICULTY: {} ({}) — ZERO MAPHACK", AI_DIFF_NAMES[di], AI_DIFF_SUBS[di]),
                        130,
                    );
                    return true;
                }
            }
            if lay.launch_match_type_btns[0].contains(fx, fy) {
                self.renderer.launch_ai_vs_ai = false;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.launch_match_type_btns[1].contains(fx, fy) {
                self.renderer.launch_ai_vs_ai = true;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if lay.launch_start_btn.contains(fx, fy) {
                let ai_vs_ai = self.renderer.launch_ai_vs_ai;
                self.start_skirmish(ai_vs_ai);
                return true;
            }
            return true;
        }

        // 2b. Victory / Defeat End-Game Overlay (absorbs all map clicks while letting Replay/Dock bar work!)
        if self.is_endgame_overlay_open() {
            if lay.btn_end_replay.contains(fx, fy) {
                self.start_watch_replay();
                return true;
            }
            if lay.btn_end_rematch.contains(fx, fy) {
                self.rematch_current();
                return true;
            }
            if lay.btn_end_menu.contains(fx, fy) {
                self.renderer.show_launch_menu = true;
                self.paused = true;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
            if fy >= lay.map_y0 && fy < lay.map_y1 {
                return true;
            }
        }

        // 3. Pre-Game Deploy Launch Banner
        if self.session.state.phase == PHASE_DEPLOY && lay.btn_launch_battle.contains(fx, fy) {
            self.session.enqueue_command(Command::launch_battle());
            self.audio.play_ui(SfxId::UiSpawn);
            self.renderer.toast("BATTLE LAUNCHED! CAPTURE SECTORS W/ COMMAND CVS!", 160);
            return true;
        }

        // 4. Replay & Utility Bar Buttons
        if lay.btn_pause.contains(fx, fy) {
            self.paused = !self.paused;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.btn_replay.contains(fx, fy) {
            self.audio.play_ui(SfxId::UiAlert);
            if self.session.mode == SessionMode::Live {
                self.session.mode = SessionMode::Replay;
                self.paused = true;
                self.renderer.toast(format!("REPLAY THEATER ({} MEMENTO KEYFRAMES)", self.session.keyframes.len()), 140);
            } else {
                self.session.seek_to_tick(self.session.max_recorded_tick);
                self.session.mode = SessionMode::Live;
                self.paused = false;
                self.renderer.toast("RESUMED LIVE MATCH", 100);
            }
            return true;
        }
        if lay.btn_speed.contains(fx, fy) {
            self.speed = if self.speed < 0.9 { 1.0 } else if self.speed < 1.5 { 2.0 } else if self.speed < 3.0 { 4.0 } else { 0.5 };
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.scrub_rect.contains(fx, fy) {
            self.scrub_dragging = true;
            self.scrub_to_mouse(fx);
            return true;
        }
        if lay.btn_ai.contains(fx, fy) && self.session.mode == SessionMode::Live {
            let next = self.session.state.blue_ai == 0;
            self.session.enqueue_command(Command::set_blue_ai(next));
            self.audio.play_ui(SfxId::UiSelect);
            self.renderer.toast(if next { "BLUE AUTO-AI ENABLED" } else { "MANUAL COMMAND ACTIVE" }, 120);
            return true;
        }
        if lay.btn_rollback.contains(fx, fy) {
            let cur = self.session.state.tick;
            if cur >= 25 {
                let rb_ut = if self.session.state.deck_card_cnt[0] > 0 {
                    self.session.state.deck_unit[0][0]
                } else {
                    UTYPE_JETPACK
                };
                let rb = self.session.inject_late_command_and_rollback(cur - 20, Command::spawn(0, rb_ut, (WORLD_W_PX / 2) << FP_SHIFT, (WORLD_H_PX / 2) << FP_SHIFT));
                self.audio.play_ui(SfxId::UiAlert);
                self.renderer.toast(format!("GGPO ROLLBACK {}T IN {:.0}US!", rb.rolled_back, rb.micros), 180);
            }
            return true;
        }
        if lay.btn_verify.contains(fx, fy) {
            let v = self.session.verify_determinism();
            self.audio.play_ui(SfxId::UiAlert);
            self.renderer.toast(format!("HASH {:08X} VERIFY:{} ({:.0}US)", v.actual_hash, if v.ok { "BIT-EXACT!" } else { "DESYNC!" }, v.micros), 200);
            return true;
        }
        if lay.btn_stress.contains(fx, fy) && self.session.mode == SessionMode::Live {
            self.session.enqueue_command(Command::stress_test(0, 145));
            self.audio.play_ui(SfxId::UiSpawn);
            self.renderer.toast("SPAWNING ~300 UNITS ACROSS ALL 3 LANES!", 160);
            return true;
        }
        if lay.btn_los.contains(fx, fy) {
            self.renderer.show_los_tool = !self.renderer.show_los_tool;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.btn_fog.contains(fx, fy) {
            self.renderer.fog_of_war = !self.renderer.fog_of_war;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.btn_music.contains(fx, fy) {
            let on = self.audio.toggle_music();
            self.renderer.toast(if on { "INDUSTRIAL SYNTHWAVE MUSIC: ON" } else { "MUSIC: OFF" }, 100);
            return true;
        }
        if lay.btn_mute.contains(fx, fy) {
            let muted = self.audio.toggle_mute();
            self.renderer.toast(if muted { "AUDIO MUTED" } else { "AUDIO ACTIVE" }, 100);
            return true;
        }
        if lay.btn_keys.contains(fx, fy) {
            self.renderer.show_keys_overlay = !self.renderer.show_keys_overlay;
            self.renderer.show_video_menu = false;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.btn_video.contains(fx, fy) {
            self.renderer.show_video_menu = !self.renderer.show_video_menu;
            self.renderer.show_keys_overlay = false;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.btn_save.contains(fx, fy) {
            let bin = self.session.export_binary_replay();
            self.audio.play_ui(SfxId::UiAlert);
            match std::fs::write(REPLAY_PATH, &bin) {
                Ok(_) => self.renderer.toast(format!("SAVED {} ({} BYTES!)", REPLAY_PATH, bin.len()), 180),
                Err(e) => self.renderer.toast(format!("SAVE ERR: {e}"), 180),
            }
            return true;
        }
        if lay.btn_load.contains(fx, fy) {
            match std::fs::read(REPLAY_PATH) {
                Ok(data) => match self.session.load_binary_replay(&data) {
                    Ok((et, kfs, hash, us)) => {
                        self.renderer.clear_cosmetics();
                        self.paused = false;
                        self.audio.play_ui(SfxId::UiAlert);
                        self.renderer.toast(format!("LOADED {}T ({} KFS, {:08X}) IN {:.0}US", et, kfs, hash, us), 200);
                    }
                    Err(e) => self.renderer.toast(format!("DECODE ERR: {e}"), 180),
                },
                Err(_) => self.renderer.toast("SAVE A .NOR REPLAY FIRST!", 140),
            }
            return true;
        }
        if lay.btn_menu.contains(fx, fy) {
            self.renderer.show_launch_menu = true;
            self.paused = true;
            return true;
        }
        if lay.minimap_rect.contains(fx, fy) {
            self.mini_dragging = true;
            self.pan_minimap(fx, fy, true);
            return true;
        }
        if lay.btn_formation.contains(fx, fy) {
            self.cycle_formation();
            return true;
        }
        // WARNO 7-Tab Call-In Category Tabs & Active Deck Unit Cards
        for (t, tab_btn) in lay.tab_btns.iter().enumerate() {
            if tab_btn.contains(fx, fy) {
                self.renderer.active_deck_tab = t as u8;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
        }
        for &(r, slot) in lay.callin_card_rects.iter().take(lay.callin_card_cnt.min(8)) {
            if r.contains(fx, fy) {
                self.prime_spawn_card(slot);
                return true;
            }
        }
        if lay.deck_rect.contains(fx, fy) {
            return true;
        }
        if lay.controls_rect.contains(fx, fy) {
            self.renderer.show_keys_overlay = !self.renderer.show_keys_overlay;
            self.renderer.show_video_menu = false;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        // First-Class Data-Driven Action Pill Bar clicks!
        for &(r, act_id) in &lay.action_pills[..lay.action_pill_cnt] {
            if r.contains(fx, fy) {
                self.trigger_action(act_id);
                return true;
            }
        }
        // 1-Click Regiment Platoon Wave Call-In Pill (`[+WAVE GRP X]`)
        if lay.btn_platoon_wave.w > 0 && lay.btn_platoon_wave.contains(fx, fy) {
            let plt = self.renderer.active_wave_platoon;
            self.renderer.ability_mode = AbilityMode::SpawnPlatoon(plt);
            self.audio.play_ui(SfxId::UiSelect);
            self.renderer.toast(
                format!(
                    "PLATOON [{}] WAVE ARMED - LEFT-CLICK RALLY POINT TO DEPLOY!",
                    platoon_key_label(plt)
                ),
                130,
            );
            return true;
        }
        // Clickable Squad Control Group Pills along bottom-left of viewport!
        for (slot, pill) in lay.group_pills.iter().enumerate() {
            if pill.contains(fx, fy) {
                if self.is_ctrl_held() {
                    self.assign_control_group(slot, false);
                } else if self.is_shift_held() {
                    self.assign_control_group(slot, true);
                } else {
                    self.select_control_group(slot);
                }
                return true;
            }
        }
        fy < lay.map_y0 || fy >= lay.map_y1
    }

    fn step_and_present(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f64().min(0.05);
        self.last_frame = now;

        // Smooth inertial keyboard + optional screen-edge camera pan & continuous cursor zoom!
        let mut pan_x = 0.0f32;
        let mut pan_y = 0.0f32;
        if !self.renderer.show_launch_menu
            && !self.renderer.show_armory
            && !self.renderer.show_video_menu
            && !self.renderer.show_keys_overlay
            && !self.is_endgame_overlay_open()
        {
            if self.keys.contains(&KeyCode::KeyW) || self.keys.contains(&KeyCode::ArrowUp) { pan_y -= 1.0; }
            if self.keys.contains(&KeyCode::KeyS) || self.keys.contains(&KeyCode::ArrowDown) { pan_y += 1.0; }
            if self.keys.contains(&KeyCode::KeyA) || self.keys.contains(&KeyCode::ArrowLeft) { pan_x -= 1.0; }
            if self.keys.contains(&KeyCode::KeyD) || self.keys.contains(&KeyCode::ArrowRight) { pan_x += 1.0; }

            if self.display.edge_pan && self.drag_start_fb.is_none() && self.mid_drag_last.is_none() {
                let m = 16;
                let mx = self.renderer.mouse_fb_x;
                let my = self.renderer.mouse_fb_y;
                if my >= self.renderer.layout.map_y0 && my < self.renderer.layout.map_y1 {
                    if mx <= m { pan_x -= 1.0; }
                    else if mx >= self.renderer.fb_w as i32 - m { pan_x += 1.0; }
                    if my <= self.renderer.layout.map_y0 + m { pan_y -= 1.0; }
                    else if my >= self.renderer.layout.map_y1 - m { pan_y += 1.0; }
                }
            }
            if !self.is_alt_held() && (self.keys.contains(&KeyCode::Equal) || self.keys.contains(&KeyCode::NumpadAdd)) {
                self.renderer.apply_scroll_zoom(dt as f32 * 5.0, self.renderer.mouse_fb_x, self.renderer.mouse_fb_y);
            }
            if !self.is_alt_held() && (self.keys.contains(&KeyCode::Minus) || self.keys.contains(&KeyCode::NumpadSubtract)) {
                self.renderer.apply_scroll_zoom(-(dt as f32) * 5.0, self.renderer.mouse_fb_x, self.renderer.mouse_fb_y);
            }
        }
        self.renderer.update_camera(dt as f32, pan_x, pan_y);

        // Keep mouse world position fresh while panning/zooming smoothly!
        let (mwx, mwy) = self.renderer.fb_to_world(self.renderer.mouse_fb_x, self.renderer.mouse_fb_y);
        self.renderer.mouse_world_x = mwx;
        self.renderer.mouse_world_y = mwy;

        if !self.paused {
            let tick_dt = 1.0 / (TICK_RATE as f64);
            self.accum_sec += dt * (self.speed as f64);
            let mut steps = 0;
            let max_steps = if self.speed > 1.5 { 8 } else { 4 };
            let fast_fwd = self.speed > 2.5;
            while self.accum_sec >= tick_dt && steps < max_steps {
                let stepped = if self.session.mode == SessionMode::Live {
                    self.session.step_live();
                    true
                } else {
                    self.session.step_replay()
                };
                    if stepped {
                        // In AI VS AI spectator mode, automatically launch battle 1.4s (28 ticks) after BOTH AIs finish paced deployment!
                        if self.session.mode == SessionMode::Live
                            && self.session.state.phase == PHASE_DEPLOY
                            && self.session.state.blue_ai == 1
                            && self.session.sim.enable_red_ai
                            && (self.session.state.deploy_ai_done & 3) == 3
                        {
                            self.ai_deploy_auto_launch_ticks += 1;
                            if self.ai_deploy_auto_launch_ticks >= 28 {
                                self.ai_deploy_auto_launch_ticks = 0;
                                self.session.enqueue_command(Command::launch_battle());
                                self.audio.play_ui(SfxId::UiSpawn);
                                self.renderer.toast("BOTH ARMIES DEPLOYED — BATTLE LAUNCHED!", 160);
                            }
                        } else {
                            self.ai_deploy_auto_launch_ticks = 0;
                        }
                        self.sync_platoon_control_groups(false);
                    self.renderer.ingest_events(&self.session.sim, &self.session.state);
                    let r_ref = &self.renderer;
                    let vw = r_ref.layout.view_w;
                    let vh = r_ref.layout.view_h;
                    let z = r_ref.zoom;
                    self.audio.ingest_sim_events(
                        &self.session.sim,
                        |wx, wy| r_ref.world_to_fb(wx, wy),
                        vw,
                        vh,
                        z,
                        fast_fwd,
                    );
                } else {
                    self.paused = true;
                    break;
                }
                self.accum_sec -= tick_dt;
                steps += 1;
            }
        } else {
            self.audio.decay_music_idle();
        }

        if self.is_endgame_overlay_open() {
            self.drag_start_fb = None;
            self.rmb_drag = None;
            self.renderer.drag_box_fb = None;
            self.renderer.rmb_drag_preview = None;
            self.renderer.ability_mode = AbilityMode::None;
        }
        self.selected.retain(|&id| self.session.state.u_active[id] != 0 && self.session.state.u_state[id] != STATE_EMBARKED);
        self.sync_renderer_groups();
        self.renderer.step_fx();
        let tick_dt = 1.0 / (TICK_RATE as f64);
        self.renderer.render_alpha = if self.paused || self.session.state.phase == PHASE_DEPLOY {
            1.0
        } else {
            (self.accum_sec / tick_dt).clamp(0.0, 1.0) as f32
        };
        let hud = AudioHudState {
            muted: self.audio.is_muted(),
            music_on: self.audio.is_music_on(),
            active_voices: self.audio.active_voices(),
        };
        self.renderer.render(&self.session, &self.selected, self.paused, self.speed, hud, &self.display);

        // Present with EXACT square-pixel aspect preservation (ZERO stretching!)
        if let (Some(win), Some(surf)) = (&self.window, &mut self.surface) {
            let size = win.inner_size();
            let ww = size.width as usize;
            let wh = size.height as usize;
            if ww > 0 && wh > 0 {
                if ww != self.display.win_w || wh != self.display.win_h {
                    self.display.win_w = ww;
                    self.display.win_h = wh;
                    let (fw, fh) = self.display.target_fb_size();
                    self.renderer.resize_fb(fw, fh);
                }
                if size.width != self.surf_w || size.height != self.surf_h {
                    let _ = surf.resize(
                        NonZeroU32::new(size.width).unwrap(),
                        NonZeroU32::new(size.height).unwrap(),
                    );
                    self.surf_w = size.width;
                    self.surf_h = size.height;
                }
                if let Ok(mut buf) = surf.buffer_mut() {
                    let fw = self.renderer.fb_w;
                    let fh = self.renderer.fb_h;
                    let (dx, dy, dw, dh) = self.display.present_rect(fw, fh);

                    if dx == 0 && dy == 0 && dw == ww && dh == wh && fw == ww && fh == wh {
                        // 1:1 native direct memcpy (zero scaling overhead!)
                        buf.copy_from_slice(&self.renderer.fb);
                    } else {
                        // Clear pillarbox/letterbox margins only if present
                        if dx > 0 || dy > 0 || dw < ww || dh < wh {
                            buf.fill(0x04060a);
                        }
                        // Fast 16.16 fixed-point DDA aspect-locked blit!
                        let sx_step = (((fw as u64) << 16) / (dw.max(1) as u64)) as u32;
                        let sy_step = (((fh as u64) << 16) / (dh.max(1) as u64)) as u32;
                        let mut sy_fp = 0u32;
                        for y in 0..dh {
                            let sy = ((sy_fp >> 16) as usize).min(fh - 1);
                            sy_fp = sy_fp.wrapping_add(sy_step);
                            let srow = sy * fw;
                            let drow = (dy + y) * ww + dx;
                            let mut sx_fp = 0u32;
                            for x in 0..dw {
                                let sx = ((sx_fp >> 16) as usize).min(fw - 1);
                                sx_fp = sx_fp.wrapping_add(sx_step);
                                buf[drow + x] = self.renderer.fb[srow + sx];
                            }
                        }
                    }
                    let _ = buf.present();
                }
            }
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() { return; }
        let attrs = Window::default_attributes()
            .with_title("NEON ORDER // Strategic Isometric Battlefields (WARNO x D.O.R.F.)")
            .with_inner_size(LogicalSize::new(DEFAULT_FB_W as f64, DEFAULT_FB_H as f64));
        let win = Rc::new(event_loop.create_window(attrs).expect("create window"));
        let sz = win.inner_size();
        if sz.width > 0 && sz.height > 0 {
            self.display.win_w = sz.width as usize;
            self.display.win_h = sz.height as usize;
            let (fw, fh) = self.display.target_fb_size();
            self.renderer.resize_fb(fw, fh);
        }
        let ctx = Context::new(win.clone()).expect("softbuffer context");
        let surf = Surface::new(&ctx, win.clone()).expect("softbuffer surface");
        self.window = Some(win);
        self.surface = Some(surf);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(sz) => {
                if sz.width > 0 && sz.height > 0 {
                    self.display.win_w = sz.width as usize;
                    self.display.win_h = sz.height as usize;
                    let (fw, fh) = self.display.target_fb_size();
                    self.renderer.resize_fb(fw, fh);
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.shift_down = m.state().shift_key();
                self.ctrl_down = m.state().control_key();
                self.alt_down = m.state().alt_key();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (fx, fy) = self.display.window_to_fb(position.x, position.y, self.renderer.fb_w, self.renderer.fb_h);
                if let Some((lx, ly)) = self.mid_drag_last {
                    self.renderer.drag_camera_pixels((fx - lx) as f32, (fy - ly) as f32);
                    self.mid_drag_last = Some((fx, fy));
                }
                self.renderer.mouse_fb_x = fx;
                self.renderer.mouse_fb_y = fy;
                let (wx, wy) = self.renderer.fb_to_world(fx, fy);
                self.renderer.mouse_world_x = wx;
                self.renderer.mouse_world_y = wy;
                if self.scrub_dragging { self.scrub_to_mouse(fx); }
                if self.mini_dragging { self.pan_minimap(fx, fy, false); }
                if let Some((sx, sy)) = self.drag_start_fb {
                    self.renderer.drag_box_fb = Some((sx, sy, fx, fy));
                }
                let queue_ord = self.session.state.phase == PHASE_DEPLOY && self.is_shift_held();
                if let Some(prev) = &mut self.rmb_drag {
                    let dx = fx - prev.start_fb_x;
                    let dy = fy - prev.start_fb_y;
                    prev.cur_wx = wx;
                    prev.cur_wy = wy;
                    prev.queue_order = queue_ord;
                    if dx * dx + dy * dy >= 14 * 14 {
                        prev.dragged = true;
                        prev.facing256 = atan2_256(wy - prev.anchor_wy, wx - prev.anchor_wx);
                    } else {
                        prev.dragged = false;
                        prev.facing256 = -1;
                    }
                    self.renderer.rmb_drag_preview = Some(*prev);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.renderer.show_launch_menu
                    || self.renderer.show_armory
                    || self.renderer.show_video_menu
                    || self.renderer.show_keys_overlay
                    || self.is_endgame_overlay_open()
                {
                    return;
                }
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y as f32) / 48.0,
                };
                self.renderer.apply_scroll_zoom(steps, self.renderer.mouse_fb_x, self.renderer.mouse_fb_y);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let fx = self.renderer.mouse_fb_x;
                let fy = self.renderer.mouse_fb_y;
                let wx = self.renderer.mouse_world_x;
                let wy = self.renderer.mouse_world_y;

                if button == MouseButton::Middle {
                    self.mid_drag_last = if state == ElementState::Pressed { Some((fx, fy)) } else { None };
                    return;
                }

                if button == MouseButton::Left {
                    if state == ElementState::Pressed {
                        if self.handle_left_click_ui(fx, fy) { return; }
                        if self.renderer.ability_mode != AbilityMode::None && self.session.mode == SessionMode::Live {
                            let x_fp = wx << FP_SHIFT;
                            let y_fp = wy << FP_SHIFT;
                            match self.renderer.ability_mode {
                                AbilityMode::Spawn(ut) => {
                                    self.session.enqueue_command(Command::spawn(0, ut, x_fp, y_fp));
                                    self.audio.play_ui(SfxId::UiSpawn);
                                }
                                AbilityMode::SpawnCard(card_slot) => {
                                    self.session.enqueue_command(Command::spawn_card(0, card_slot, x_fp, y_fp));
                                    self.audio.play_ui(SfxId::UiSpawn);
                                }
                                AbilityMode::SpawnPlatoon(plt) => {
                                    self.session.enqueue_command(Command::spawn_platoon(0, plt, x_fp, y_fp));
                                    self.audio.play_ui(SfxId::UiSpawn);
                                    self.renderer.toast(
                                        format!("PLATOON [{}] REINFORCEMENT WAVE INBOUND!", platoon_key_label(plt)),
                                        120,
                                    );
                                }
                                AbilityMode::Action(act_id) => {
                                    self.execute_targeted_action(act_id, fx, fy, wx, wy);
                                }
                                AbilityMode::None => {}
                            }
                            self.renderer.ability_mode = AbilityMode::None;
                            return;
                        }
                        self.drag_start_fb = Some((fx, fy));
                        self.renderer.drag_box_fb = Some((fx, fy, fx, fy));
                    } else {
                        self.scrub_dragging = false;
                        self.mini_dragging = false;
                        if let Some((sx, sy)) = self.drag_start_fb.take() {
                            self.renderer.drag_box_fb = None;
                            let dx = (fx - sx).abs();
                            let dy = (fy - sy).abs();
                            if !self.is_shift_held() { self.selected.clear(); }
                            if dx < 6 && dy < 6 {
                                let hit = self.pick_unit_at_fb(fx, fy, Some(0));
                                if hit >= 0 {
                                    self.audio.play_ui(SfxId::UiSelect);
                                    let now = Instant::now();
                                    if hit == self.last_click_unit && now.duration_since(self.last_click_time) < Duration::from_millis(350) {
                                        let ut = self.session.state.u_type[hit as usize];
                                        for i in 0..MAX_UNITS {
                                            if self.session.state.u_active[i] != 0 && self.session.state.u_team[i] == 0 && self.session.state.u_type[i] == ut && self.session.state.u_state[i] != STATE_EMBARKED {
                                                self.selected.insert(i);
                                            }
                                        }
                                    } else {
                                        self.selected.insert(hit as usize);
                                    }
                                    self.last_click_unit = hit;
                                    self.last_click_time = now;
                                } else {
                                    // Clicking a friendly garrisoned building selects all friendly squads inside it!
                                    let b = self.session.state.building_at_world(wx, wy);
                                    if b >= 0 && self.session.state.b_team[b as usize] == 0 {
                                        let mut found = 0;
                                        for i in 0..MAX_UNITS {
                                            if self.session.state.u_active[i] != 0
                                                && self.session.state.u_team[i] == 0
                                                && self.session.state.u_garrison_bldg[i] == b
                                            {
                                                self.selected.insert(i);
                                                found += 1;
                                            }
                                        }
                                        if found > 0 {
                                            self.audio.play_ui(SfxId::UiSelect);
                                        }
                                    }
                                }
                            } else {
                                let (x0, x1) = (sx.min(fx), sx.max(fx));
                                let (y0, y1) = (sy.min(fy), sy.max(fy));
                                let s = &*self.session.state;
                                let mut picked = 0;
                                for i in 0..MAX_UNITS {
                                    if s.u_active[i] == 0 || s.u_team[i] != 0 || s.u_state[i] == STATE_EMBARKED { continue; }
                                    let def = &UNIT_DEFS[s.u_type[i] as usize];
                                    let uwx = s.u_x[i] >> FP_SHIFT;
                                    let uwy = s.u_y[i] >> FP_SHIFT;
                                    let g_st = Simulation::unit_garrison_stories(s, i);
                                    let wz = world_elev_z(s, uwx, uwy) + if def.is_air { 32 } else if g_st > 0 { BLDG_ROOF_Z_PX[g_st] } else { 8 };
                                    let (ux, uy) = self.renderer.world3_to_fb(uwx, uwy, wz);
                                    if ux >= x0 && ux <= x1 && uy >= y0 && uy <= y1 {
                                        self.selected.insert(i);
                                        picked += 1;
                                    }
                                }
                                if picked > 0 { self.audio.play_ui(SfxId::UiSelect); }
                            }
                        }
                    }
                } else if button == MouseButton::Right {
                    if state == ElementState::Pressed {
                        if self.renderer.show_armory {
                            let act = self.renderer.armory_hit_test(fx, fy, true);
                            self.dispatch_armory_action(act);
                            return;
                        }
                        if self.renderer.ability_mode != AbilityMode::None {
                            self.renderer.ability_mode = AbilityMode::None;
                            return;
                        }
                        if self.renderer.show_launch_menu
                            || self.renderer.show_video_menu
                            || self.renderer.show_keys_overlay
                            || self.is_endgame_overlay_open()
                        {
                            return;
                        }
                        let lay = self.renderer.layout;
                        if self.session.mode != SessionMode::Live || self.selected.is_empty() || fy < lay.map_y0 || fy >= lay.map_y1 {
                            return;
                        }
                        let prev = RmbFormationPreview {
                            anchor_wx: wx,
                            anchor_wy: wy,
                            cur_wx: wx,
                            cur_wy: wy,
                            start_fb_x: fx,
                            start_fb_y: fy,
                            facing256: -1,
                            dragged: false,
                            queue_order: self.session.state.phase == PHASE_DEPLOY && self.is_shift_held(),
                        };
                        self.rmb_drag = Some(prev);
                        self.renderer.rmb_drag_preview = Some(prev);
                    } else if let Some(prev) = self.rmb_drag.take() {
                        self.renderer.rmb_drag_preview = None;
                        self.execute_rmb_release(prev, fx, fy);
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if event.state == ElementState::Pressed {
                        self.keys.insert(code);
                        if code == KeyCode::F11 {
                            self.display.fullscreen = !self.display.fullscreen;
                            self.apply_display_settings();
                            return;
                        }
                        if code == KeyCode::KeyK {
                            self.renderer.show_keys_overlay = !self.renderer.show_keys_overlay;
                            if self.renderer.show_keys_overlay {
                                self.renderer.show_video_menu = false;
                            }
                            self.audio.play_ui(SfxId::UiSelect);
                            return;
                        }
                        if code == KeyCode::KeyV {
                            self.renderer.show_video_menu = !self.renderer.show_video_menu;
                            if self.renderer.show_video_menu {
                                self.renderer.show_keys_overlay = false;
                            }
                            self.audio.play_ui(SfxId::UiSelect);
                            return;
                        }
                        if self.renderer.show_keys_overlay {
                            if code == KeyCode::Escape {
                                self.renderer.show_keys_overlay = false;
                                self.audio.play_ui(SfxId::UiSelect);
                            }
                            return;
                        }
                        if self.renderer.show_video_menu {
                            if code == KeyCode::Escape { self.renderer.show_video_menu = false; }
                            return;
                        }
                        if self.renderer.show_armory {
                            match code {
                                KeyCode::Escape => {
                                    if self.renderer.armory.picker_tab.is_some() {
                                        self.dispatch_armory_action(ArmoryAction::ClosePicker);
                                    } else {
                                        self.dispatch_armory_action(ArmoryAction::BackToMenu);
                                    }
                                }
                                KeyCode::KeyA => {
                                    self.dispatch_armory_action(ArmoryAction::BackToMenu);
                                }
                                _ => {}
                            }
                            return;
                        }
                        if self.renderer.show_launch_menu {
                            match code {
                                KeyCode::KeyA => {
                                    self.renderer.armory.open_for_launch_team(0);
                                    self.renderer.show_armory = true;
                                    self.renderer.show_launch_menu = false;
                                    self.audio.play_ui(SfxId::UiSelect);
                                }
                                KeyCode::Digit1 => {
                                    self.renderer.launch_ai_vs_ai = false;
                                    self.audio.play_ui(SfxId::UiSelect);
                                }
                                KeyCode::Digit2 => {
                                    self.renderer.launch_ai_vs_ai = true;
                                    self.audio.play_ui(SfxId::UiSelect);
                                }
                                KeyCode::Tab => {
                                    self.renderer.launch_ai_vs_ai = !self.renderer.launch_ai_vs_ai;
                                    self.audio.play_ui(SfxId::UiSelect);
                                }
                                KeyCode::Space | KeyCode::Enter | KeyCode::NumpadEnter => {
                                    let ai_vs_ai = self.renderer.launch_ai_vs_ai;
                                    self.start_skirmish(ai_vs_ai);
                                }
                                KeyCode::Escape => event_loop.exit(),
                                _ => {}
                            }
                            return;
                        }
                        if self.is_endgame_overlay_open() {
                            match code {
                                KeyCode::Enter | KeyCode::NumpadEnter => self.rematch_current(),
                                KeyCode::KeyR => self.start_watch_replay(),
                                KeyCode::Escape => {
                                    self.renderer.show_launch_menu = true;
                                    self.paused = true;
                                    self.audio.play_ui(SfxId::UiSelect);
                                }
                                _ => {}
                            }
                            return;
                        }
                        let digit_slot = match code {
                            KeyCode::Digit1 => Some(0usize),
                            KeyCode::Digit2 => Some(1),
                            KeyCode::Digit3 => Some(2),
                            KeyCode::Digit4 => Some(3),
                            KeyCode::Digit5 => Some(4),
                            KeyCode::Digit6 => Some(5),
                            KeyCode::Digit7 => Some(6),
                            KeyCode::Digit8 => Some(7),
                            KeyCode::Digit9 => Some(8),
                            KeyCode::Digit0 => Some(9),
                            _ => None,
                        };
                        if let Some(slot) = digit_slot {
                            if self.is_alt_held() {
                                let lay = self.renderer.layout;
                                if slot < lay.callin_card_cnt {
                                    self.prime_spawn_card(lay.callin_card_rects[slot].1);
                                } else if self.session.state.deck_card_cnt[0] == 0 {
                                    self.prime_spawn_unit(slot as u8);
                                }
                            } else if self.is_ctrl_held() {
                                self.assign_control_group(slot, false);
                            } else if self.is_shift_held() {
                                self.assign_control_group(slot, true);
                            } else {
                                self.select_control_group(slot);
                            }
                            return;
                        }
                        if code == KeyCode::Minus && self.is_alt_held() {
                            self.prime_spawn_unit(UTYPE_APC);
                            return;
                        }
                        let fn_tab = match code {
                            KeyCode::F1 => Some(TAB_LOG),
                            KeyCode::F2 => Some(TAB_INF),
                            KeyCode::F3 => Some(TAB_REC),
                            KeyCode::F4 => Some(TAB_ARM),
                            KeyCode::F5 => Some(TAB_ART),
                            KeyCode::F6 => Some(TAB_AA),
                            KeyCode::F7 => Some(TAB_VTL),
                            _ => None,
                        };
                        if let Some(tab) = fn_tab {
                            self.renderer.active_deck_tab = tab;
                            self.audio.play_ui(SfxId::UiSelect);
                            return;
                        }
                        match code {
                            KeyCode::Space => {
                                if self.session.state.phase == PHASE_DEPLOY {
                                    self.session.enqueue_command(Command::launch_battle());
                                    self.audio.play_ui(SfxId::UiSpawn);
                                    self.renderer.toast("BATTLE LAUNCHED! CAPTURE SECTORS W/ COMMAND CVS!", 160);
                                } else {
                                    self.paused = !self.paused;
                                }
                            }
                            KeyCode::Home => self.renderer.glide_camera_to_world(WORLD_W_PX / 2, WORLD_H_PX / 2),
                            KeyCode::KeyC => self.renderer.show_los_tool = true,
                            KeyCode::KeyF => self.renderer.fog_of_war = !self.renderer.fog_of_war,
                            KeyCode::KeyH if !event.repeat => {
                                self.trigger_action(ActionId::StealthToggle);
                            }
                            KeyCode::KeyR => {
                                if !self.is_shift_held() && self.trigger_action(ActionId::RadarToggle) {
                                    // Handled: toggled selected Radar AA units!
                                } else {
                                    self.renderer.rain_fx = !self.renderer.rain_fx;
                                    self.renderer.toast(if self.renderer.rain_fx { "ACID RAIN: ON" } else { "ACID RAIN: OFF" }, 90);
                                }
                            }
                            KeyCode::KeyB => {
                                self.trigger_action(if self.is_shift_held() { ActionId::FirePosSmoke } else { ActionId::FirePosHe });
                            }
                            KeyCode::KeyM => {
                                if self.is_shift_held() {
                                    let muted = self.audio.toggle_mute();
                                    self.renderer.toast(if muted { "AUDIO MUTED" } else { "AUDIO ACTIVE" }, 100);
                                } else {
                                    let on = self.audio.toggle_music();
                                    self.renderer.toast(if on { "INDUSTRIAL SYNTHWAVE MUSIC: ON" } else { "MUSIC: OFF" }, 100);
                                }
                            }
                            KeyCode::KeyT => self.cycle_formation(),
                            KeyCode::KeyZ if !event.repeat => {
                                self.z_used_while_held = false;
                                self.trigger_action(ActionId::ReverseToggle);
                            }
                            KeyCode::KeyQ => { self.trigger_action(ActionId::AttackMove); }
                            KeyCode::KeyJ => { self.trigger_action(ActionId::Jetpack); }
                            KeyCode::KeyP => {
                                let s = &*self.session.state;
                                let act = if self.selected.iter().any(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, ActionId::Burrow)) {
                                    ActionId::Burrow
                                } else if (0..MAX_UNITS).any(|i| {
                                    s.u_active[i] != 0
                                        && s.u_team[i] == 0
                                        && s.u_state[i] != STATE_EMBARKED
                                        && unit_supports_action(s, i, ActionId::Phase)
                                }) {
                                    ActionId::Phase
                                } else {
                                    ActionId::Burrow
                                };
                                self.trigger_action(act);
                            }
                            KeyCode::KeyN => { self.trigger_action(ActionId::Burrow); }
                            KeyCode::KeyG => { self.trigger_action(ActionId::Smoke); }
                            KeyCode::KeyL => { self.trigger_action(ActionId::Board); }
                            KeyCode::KeyY => { self.trigger_action(ActionId::UnloadAt); }
                            KeyCode::KeyE => { self.trigger_action(ActionId::Evacuate); }
                            KeyCode::KeyU => { self.trigger_action(ActionId::UnloadNow); }
                            KeyCode::KeyX => { self.trigger_action(ActionId::Stop); }
                            KeyCode::Escape => {
                                if self.rmb_drag.is_some() {
                                    self.rmb_drag = None;
                                    self.renderer.rmb_drag_preview = None;
                                } else if self.renderer.ability_mode != AbilityMode::None {
                                    self.renderer.ability_mode = AbilityMode::None;
                                } else if self.renderer.reverse_move_mode {
                                    self.renderer.reverse_move_mode = false;
                                } else {
                                    self.renderer.show_launch_menu = true;
                                    self.paused = true;
                                }
                            }
                            _ => {}
                        }
                    } else {
                        self.keys.remove(&code);
                        if code == KeyCode::KeyC { self.renderer.show_los_tool = false; }
                        if code == KeyCode::KeyZ && self.z_used_while_held {
                            self.renderer.reverse_move_mode = false;
                            self.z_used_while_held = false;
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => self.step_and_present(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        // Adaptive frame-budget pacing: crisp 60 FPS during active play, calm 30 FPS while paused/menus open!
        // Eliminates 100-125 FPS unbounded software blitting CPU burn (~50%+ CPU savings on laptops/desktops!).
        let modal_idle = self.paused
            || self.renderer.show_launch_menu
            || self.renderer.show_armory
            || self.renderer.show_video_menu
            || self.renderer.show_keys_overlay
            || self.is_endgame_overlay_open();
        let target_frame = if modal_idle {
            Duration::from_micros(33_333) // 30 FPS idle
        } else {
            Duration::from_micros(16_667) // 60 FPS live
        };
        let elapsed = self.last_frame.elapsed();
        if let Some(rem) = target_frame.checked_sub(elapsed) {
            std::thread::sleep(rem);
        }
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }
}
