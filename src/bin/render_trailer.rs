// ============================================================================
// NEON ORDER — Deterministic 1080p60 Showcase Trailer Footage & Audio Renderer
//
// Captures frame-exact 1920x1080 @ 60 FPS gameplay clips directly from the
// engine at a unified, phase-locked 0.64x tactical zoom (exact integer 16.16
// ground DDA step = 102400, exact binary float pan step = 1.5625 iso px/frame
// = 1.0000 screen px/frame -> zero shimmer, zero jitter, cohesive scale!).
//
// Usage:
//   cargo run --release --bin render_trailer -- <output_dir>
// ============================================================================

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::process::{Command as ProcCommand, Stdio};

use neon_order::audio::synth::SfxId;
use neon_order::audio::SoundEngine;
use neon_order::engine::deck::ArmyDeck;
use neon_order::engine::math::FP_SHIFT;
use neon_order::engine::replay::GameSession;
use neon_order::engine::types::*;
use neon_order::render::framebuffer::*;
use neon_order::render::menu_ui::{MenuScreen, SkirmishStep};
use neon_order::render::png_io::write_rgb_png;

const W: usize = 1920;
const H: usize = 1080;
const FPS: usize = 60;
const SR: u32 = 48_000;
const SAMPLES_PER_FRAME: usize = (SR as usize) / FPS; // exact 800 stereo frames per 60 FPS video frame!

// Phase-locked tactical zooms (ALL exact 16.16 DDA integers + exact binary float pan steps):
//   - TACTICAL_ZOOM = 0.80 = 4/5 <= 1.05 -> 4x box-filtered 1x mipmap (zero grain/shimmer),
//     step_fp = 65536 / 0.80 = 81920 (EXACT integer!), 1.0 / 0.80 = 1.25 (EXACT binary float!).
//     56% more pixel detail per building, shadow, wreck & droid corpse than old 0.64x!
//   - CLIMAX_ZOOM   = 1.00 -> EXACT 1:1 native pixel blit (`exact_1to1 == true`!),
//     step_fp = 65536, 1.0 iso px/frame = 1.0000 screen px/frame -> razor-sharp climax showcase!
const TACTICAL_ZOOM: f32 = 0.80;
const CLIMAX_ZOOM: f32 = 1.00;

fn write_wav_stereo_16(path: &str, samples_f32: &[f32], sample_rate: u32) {
    let mut f = BufWriter::new(File::create(path).expect("create wav"));
    let data_bytes = (samples_f32.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let byte_rate = sample_rate * 4;
    f.write_all(b"RIFF").unwrap();
    f.write_all(&riff_size.to_le_bytes()).unwrap();
    f.write_all(b"WAVE").unwrap();
    f.write_all(b"fmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap(); // PCM
    f.write_all(&2u16.to_le_bytes()).unwrap(); // Stereo
    f.write_all(&sample_rate.to_le_bytes()).unwrap();
    f.write_all(&byte_rate.to_le_bytes()).unwrap();
    f.write_all(&4u16.to_le_bytes()).unwrap(); // Block align
    f.write_all(&16u16.to_le_bytes()).unwrap(); // 16-bit
    f.write_all(b"data").unwrap();
    f.write_all(&data_bytes.to_le_bytes()).unwrap();
    for &s in samples_f32 {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        f.write_all(&v.to_le_bytes()).unwrap();
    }
    f.flush().unwrap();
}

struct VideoPipe {
    child: std::process::Child,
    stdin: BufWriter<std::process::ChildStdin>,
    rgb: Vec<u8>,
}

impl VideoPipe {
    fn open(path: &str) -> Self {
        let mut child = ProcCommand::new("ffmpeg")
            .args([
                "-y",
                "-loglevel", "error",
                "-f", "rawvideo",
                "-pix_fmt", "rgb24",
                "-s", &format!("{W}x{H}"),
                "-r", &format!("{FPS}"),
                "-i", "-",
                "-c:v", "libx264",
                "-preset", "fast",
                "-crf", "14",
                "-pix_fmt", "yuv420p",
                path,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn ffmpeg video pipe");
        let stdin = BufWriter::with_capacity(W * H * 3, child.stdin.take().unwrap());
        Self {
            child,
            stdin,
            rgb: vec![0u8; W * H * 3],
        }
    }

    fn push_fb(&mut self, fb: &[u32]) {
        let mut o = 0usize;
        for &px in fb {
            self.rgb[o] = ((px >> 16) & 0xff) as u8;
            self.rgb[o + 1] = ((px >> 8) & 0xff) as u8;
            self.rgb[o + 2] = (px & 0xff) as u8;
            o += 3;
        }
        self.stdin.write_all(&self.rgb).expect("write rgb frame");
    }

    fn finish(mut self) {
        self.stdin.flush().unwrap();
        drop(self.stdin);
        let st = self.child.wait().expect("wait ffmpeg");
        assert!(st.success(), "ffmpeg pipe failed: {st}");
    }
}

fn find_combat_centroid(sess: &GameSession, fallback: (i32, i32)) -> ((i32, i32), i64) {
    let mut cx_sum = 0i64;
    let mut cy_sum = 0i64;
    let mut w_sum = 0i64;
    for p in 0..sess.state.p_active.len() {
        if sess.state.p_active[p] != 0 {
            let px = (sess.state.p_x[p] >> FP_SHIFT) as i64;
            let py = (sess.state.p_y[p] >> FP_SHIFT) as i64;
            if px > 540 && px < WORLD_W_PX as i64 - 540 && py > 420 && py < WORLD_H_PX as i64 - 420 {
                cx_sum += px * 4;
                cy_sum += py * 4;
                w_sum += 4;
            }
        }
    }
    for u in 0..MAX_UNITS {
        if sess.state.u_active[u] != 0 && sess.state.u_noise_timer[u] > 8 {
            let ux = (sess.state.u_x[u] >> FP_SHIFT) as i64;
            let uy = (sess.state.u_y[u] >> FP_SHIFT) as i64;
            if ux > 540 && ux < WORLD_W_PX as i64 - 540 && uy > 420 && uy < WORLD_H_PX as i64 - 420 {
                cx_sum += ux * 2;
                cy_sum += uy * 2;
                w_sum += 2;
            }
        }
    }
    for w in 0..MAX_WRECKS {
        if sess.state.w_active[w] != 0 && sess.state.w_burn_ttl[w] > 0 {
            let wx = (sess.state.w_x[w] >> FP_SHIFT) as i64;
            let wy = (sess.state.w_y[w] >> FP_SHIFT) as i64;
            if wx > 540 && wx < WORLD_W_PX as i64 - 540 && wy > 420 && wy < WORLD_H_PX as i64 - 420 {
                cx_sum += wx * 2;
                cy_sum += wy * 2;
                w_sum += 2;
            }
        }
    }
    if w_sum >= 8 {
        (
            (
                ((cx_sum / w_sum) as i32).clamp(48 * TILE_PX, (MAP_W as i32 - 48) * TILE_PX),
                ((cy_sum / w_sum) as i32).clamp(44 * TILE_PX, (MAP_H as i32 - 44) * TILE_PX),
            ),
            w_sum,
        )
    } else {
        (fallback, w_sum)
    }
}

/// Check whether tile `(tx, ty)` is cleanly passable ground for spawning combat units.
fn is_open_battle_tile(sess: &GameSession, tx: i32, ty: i32) -> bool {
    if tx < 18 || ty < 18 || tx >= MAP_W as i32 - 18 || ty >= MAP_H as i32 - 18 {
        return false;
    }
    let idx = (ty as usize) * MAP_W + (tx as usize);
    if sess.state.tile_bldg[idx] != u16::MAX {
        return false;
    }
    matches!(
        sess.state.tile_type[idx],
        TERRAIN_ROAD | TERRAIN_OPEN | TERRAIN_TARMAC | TERRAIN_INDUSTRIAL | TERRAIN_RUIN
    )
}

/// Find a wide, scenic open battle pocket bordered by signature map landmarks
/// (Fulda ruined avenues, Black Forest pine clearings, Blackout Airfield tarmac & hangars).
fn find_scenic_battle_arena(
    sess: &GameSession,
    prefer_road: bool,
    prefer_tarmac: bool,
    prefer_forest: bool,
    avoid_centers: &[(i32, i32)],
) -> (i32, i32) {
    let mut best_score = i32::MIN;
    let mut best_tile = (MAP_W as i32 / 2, MAP_H as i32 / 2);

    for ty in (28..(MAP_H as i32 - 28)).step_by(4) {
        for tx in (28..(MAP_W as i32 - 28)).step_by(4) {
            if avoid_centers
                .iter()
                .any(|&(ax, ay)| (tx - ax).abs() + (ty - ay).abs() < 34)
            {
                continue;
            }
            // Inner clash zone along screen-horizontal axis (dx = s + l, dy = -s + l) must be open
            let mut open_inner = 0i32;
            let mut total_inner = 0i32;
            let mut lane_bonus = 0i32;
            for s in -8i32..=8 {
                for l in -5i32..=5 {
                    let cx = tx + s + l;
                    let cy = ty - s + l;
                    total_inner += 1;
                    if is_open_battle_tile(sess, cx, cy) {
                        open_inner += 1;
                        let tt = sess.state.tile_type[(cy as usize) * MAP_W + (cx as usize)];
                        if prefer_road && tt == TERRAIN_ROAD { lane_bonus += 5; }
                        if prefer_tarmac && tt == TERRAIN_TARMAC { lane_bonus += 6; }
                        if prefer_road && tt == TERRAIN_INDUSTRIAL { lane_bonus += 2; }
                    }
                }
            }
            // Require >= 92% open core arena so armies advance cleanly with clear LOS!
            if open_inner * 100 < total_inner * 92 {
                continue;
            }
            // Score iconic scenery framing the top/sides of the isometric view (avoid foreground trees blocking center!)
            let mut scenery = 0i32;
            for s in -13i32..=13 {
                for l in -10i32..=10 {
                    if s.abs() <= 7 && l.abs() <= 4 {
                        continue;
                    }
                    let cx = tx + s + l;
                    let cy = ty - s + l;
                    if cx < 6 || cy < 6 || cx >= MAP_W as i32 - 6 || cy >= MAP_H as i32 - 6 {
                        continue;
                    }
                    let idx = (cy as usize) * MAP_W + (cx as usize);
                    let tt = sess.state.tile_type[idx];
                    if sess.state.tile_bldg[idx] != u16::MAX || tt == TERRAIN_BUILDING {
                        scenery += if prefer_forest { 4 } else { 14 };
                    } else if tt == TERRAIN_DENSE_COVER {
                        if prefer_forest {
                            // Prefer trees framing the background (l < 0) & flanks, lightly penalize foreground occlusion
                            scenery += if l < -2 { 16 } else if l <= 3 { 8 } else { -4 };
                        } else {
                            scenery += 2;
                        }
                    }
                }
            }
            let total = lane_bonus + scenery;
            if total > best_score {
                best_score = total;
                best_tile = (tx, ty);
            }
        }
    }

    (best_tile.0 * TILE_PX + TILE_PX / 2, best_tile.1 * TILE_PX + TILE_PX / 2)
}

fn snap_to_open_world_pos(sess: &GameSession, wx: i32, wy: i32, is_air: bool) -> (i32, i32) {
    if is_air {
        return (
            wx.clamp(20 * TILE_PX, (MAP_W as i32 - 20) * TILE_PX),
            wy.clamp(20 * TILE_PX, (MAP_H as i32 - 20) * TILE_PX),
        );
    }
    let btx = (wx / TILE_PX).clamp(18, MAP_W as i32 - 19);
    let bty = (wy / TILE_PX).clamp(18, MAP_H as i32 - 19);
    if is_open_battle_tile(sess, btx, bty) {
        return (wx, wy);
    }
    for r in 1..=8i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let tx = btx + dx;
                let ty = bty + dy;
                if is_open_battle_tile(sess, tx, ty) {
                    return (tx * TILE_PX + TILE_PX / 2, ty * TILE_PX + TILE_PX / 2);
                }
            }
        }
    }
    (wx, wy)
}

/// Record a staged, 100%-live-sim clean-viewport 1080p60 battle skirmish clip that
/// smoothly zooms IN (`z_start -> z_end`, up to 2.45x!) directly into a dense
/// combined-arms firefight arranged horizontally across the 16:9 widescreen frame.
#[allow(clippy::too_many_arguments)]
fn record_staged_zoom_skirmish(
    renderer: &mut PixelRenderer,
    disp: &DisplaySettings,
    mp4_path: &str,
    wav_path: &str,
    map_id: i32,
    seed: u32,
    arena_world: (i32, i32),
    blue_wave1: &[(u8, i32, i32)], // (unit_type, horiz_iso_offset, vert_iso_offset)
    red_wave1: &[(u8, i32, i32)],
    blue_wave2: &[(u8, i32, i32)],
    red_wave2: &[(u8, i32, i32)],
    warmup_ticks: i32,
    total_frames: usize,
    z_start: f32,
    z_end: f32,
    rain_on: bool,
) {
    println!(
        "==> Rendering close-up zoomed skirmish {mp4_path} ({total_frames}f @ 1080p60, z={z_start:.2}x->{z_end:.2}x, arena=({},{}))...",
        arena_world.0, arena_world.1
    );
    renderer.clear_cosmetics();
    renderer.set_clean_viewport(true);
    renderer.zone_fill_on = false;
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.show_video_menu = false;
    renderer.show_keys_overlay = false;
    renderer.show_objectives = false;
    renderer.fog_of_war = false;
    renderer.rain_fx = rain_on;
    renderer.active_deck_tab = TAB_INF;

    let mut sess = GameSession::new_on_map(seed, 0, map_id);
    sess.state.blue_ai = 0;
    sess.sim.enable_red_ai = false;
    sess.enqueue_command(Command::launch_battle());
    sess.step_live();
    for i in 0..MAX_UNITS {
        sess.state.u_active[i] = 0;
    }

    // Convert screen-aligned (horiz_s, vert_l) world offsets:
    //   wx = arena_x + horiz_s + vert_l
    //   wy = arena_y - horiz_s + vert_l
    // -> iso_dx = 2 * horiz_s (pure left/right across 16:9 frame!), iso_dy = vert_l (pure up/down!)
    let spawn_group = |sess: &mut GameSession,
                       team: u8,
                       specs: &[(u8, i32, i32)],
                       base_heading: i16,
                       dest_horiz: i32| {
        let mut ids: Vec<u16> = Vec::new();
        for (idx, &(ut, hs, vl)) in specs.iter().enumerate() {
            let def = &UNIT_DEFS[ut as usize];
            let is_air = def.is_air;
            let raw_wx = arena_world.0 + hs + vl;
            let raw_wy = arena_world.1 - hs + vl;
            let (wx, wy) = snap_to_open_world_pos(sess, raw_wx, raw_wy, is_air);
            let uid = sess.state.spawn_unit(team, ut, wx << FP_SHIFT, wy << FP_SHIFT, 2);
            if uid >= 0 {
                let ui = uid as usize;
                // Natural angular variation (±18 deg) so hulls & turrets visibly turn to engage!
                let jitter: i16 = ((idx as i16 * 13) % 25) - 12;
                let h = (base_heading + jitter).rem_euclid(256);
                sess.state.u_heading[ui] = h;
                sess.state.u_turret_heading[ui] = (h + (jitter / 2)).rem_euclid(256);
                sess.state.u_spotted[ui] = 3;
                // Slight cinematic HP cushion (+35%) so armored duels rage through the whole zoom-in!
                sess.state.u_hp[ui] = (sess.state.u_hp[ui] * 135) / 100;
                sess.state.u_max_hp[ui] = (sess.state.u_max_hp[ui] * 135) / 100;
                ids.push(uid as u16);
                // Attack-move each unit cleanly toward its opposing lane
                let dst_wx = arena_world.0 + dest_horiz + (vl * 3) / 4;
                let dst_wy = arena_world.1 - dest_horiz + (vl * 3) / 4;
                let (dwx, dwy) = snap_to_open_world_pos(sess, dst_wx, dst_wy, is_air);
                sess.enqueue_command(Command::move_units(
                    team,
                    vec![uid as u16],
                    dwx << FP_SHIFT,
                    dwy << FP_SHIFT,
                    1, // STATE_ATTACK_MOVE
                ));
            }
        }
        ids
    };

    // Blue enters screen-left (facing NE = heading 224), Red enters screen-right (facing SW = heading 96)
    let _ = spawn_group(&mut sess, 0, blue_wave1, 224, 55);
    let _ = spawn_group(&mut sess, 1, red_wave1, 96, -55);

    // Short warmup so units are already turning turrets, stepping forward & exchanging opening salvos on frame 0!
    for _ in 0..warmup_ticks {
        for i in 0..MAX_UNITS {
            if sess.state.u_active[i] != 0 {
                sess.state.u_spotted[i] = 3;
            }
        }
        sess.step_live();
        renderer.ingest_events(&sess.sim, &sess.state);
        renderer.step_fx();
    }

    let mut audio = SoundEngine::new(false);
    audio.set_music_enabled(false);
    let mut mixer = audio.create_offline_mixer(SR);
    let mut audio_out = Vec::with_capacity(total_frames * SAMPLES_PER_FRAME * 2);
    let mut frame_audio = vec![0.0f32; SAMPLES_PER_FRAME * 2];

    let mut pipe = VideoPipe::open(mp4_path);
    let empty_sel = BTreeSet::new();

    let (init_ix, init_iy) = world_to_iso(arena_world.0, arena_world.1);
    let mut cur_ix = init_ix as f32;
    let mut cur_iy = init_iy as f32;
    let mut tgt_ix = cur_ix;
    let mut tgt_iy = cur_iy;
    let wave2_frame = (total_frames * 36) / 100;
    let mut wave2_spawned = false;

    for f in 0..total_frames {
        let sub = f % 3;
        if sub == 0 {
            if !wave2_spawned && f >= wave2_frame {
                wave2_spawned = true;
                let _ = spawn_group(&mut sess, 0, blue_wave2, 224, 35);
                let _ = spawn_group(&mut sess, 1, red_wave2, 96, -35);
            }
            for i in 0..MAX_UNITS {
                if sess.state.u_active[i] != 0 {
                    sess.state.u_spotted[i] = 3;
                }
            }
            sess.step_live();
            renderer.ingest_events(&sess.sim, &sess.state);

            // Track weighted center of active firing units & projectiles inside the arena!
            if f % 9 == 0 {
                let mut sx = 0i64;
                let mut sy = 0i64;
                let mut sw = 0i64;
                for u in 0..MAX_UNITS {
                    if sess.state.u_active[u] != 0 && sess.state.u_state[u] != STATE_EMBARKED {
                        let ux = sess.state.u_x[u] >> FP_SHIFT;
                        let uy = sess.state.u_y[u] >> FP_SHIFT;
                        let dx = (ux - arena_world.0) as i64;
                        let dy = (uy - arena_world.1) as i64;
                        if dx * dx + dy * dy <= 320 * 320 {
                            let w = if sess.state.u_noise_timer[u] > 0 { 5 } else { 2 };
                            sx += (ux as i64) * w;
                            sy += (uy as i64) * w;
                            sw += w;
                        }
                    }
                }
                for p in 0..sess.state.p_active.len() {
                    if sess.state.p_active[p] != 0 {
                        let px = sess.state.p_x[p] >> FP_SHIFT;
                        let py = sess.state.p_y[p] >> FP_SHIFT;
                        let dx = (px - arena_world.0) as i64;
                        let dy = (py - arena_world.1) as i64;
                        if dx * dx + dy * dy <= 280 * 280 {
                            sx += (px as i64) * 3;
                            sy += (py as i64) * 3;
                            sw += 3;
                        }
                    }
                }
                if sw >= 8 {
                    let (nx, ny) = world_to_iso((sx / sw) as i32, (sy / sw) as i32);
                    // Anchor target smoothly near arena center so the zoom-in stays rock-steady!
                    tgt_ix = (init_ix as f32) * 0.35 + (nx as f32) * 0.65;
                    tgt_iy = (init_iy as f32) * 0.35 + (ny as f32) * 0.65;
                }
            }

            let r_ref = &*renderer;
            let vw = r_ref.layout.view_w;
            let vh = r_ref.layout.view_h;
            let z = r_ref.zoom;
            audio.ingest_sim_events(
                &sess.sim,
                &sess.state,
                |wx, wy| r_ref.world_to_fb(wx, wy),
                vw,
                vh,
                z,
                false,
            );
        }
        renderer.step_fx();
        renderer.render_alpha = (sub as f32) / 3.0;

        // Silky C2 smootherstep perceptual exponential zoom-IN + gentle float centroid tracking
        let u = (f as f32) / ((total_frames.saturating_sub(1).max(1)) as f32);
        let smooth_u = u * u * u * (u * (u * 6.0 - 15.0) + 10.0);
        let z = (z_start * (z_end / z_start).powf(smooth_u)).clamp(MIN_ZOOM, MAX_ZOOM);

        cur_ix += ((tgt_ix - cur_ix) * 0.020).clamp(-1.0, 1.0);
        cur_iy += ((tgt_iy - cur_iy) * 0.020).clamp(-0.7, 0.7);

        renderer.set_zoom_instant(z);
        renderer.cam_x = cur_ix - (renderer.layout.view_w as f32) * 0.5 / z;
        renderer.cam_y = cur_iy - (renderer.layout.view_h as f32) * 0.5 / z;
        renderer.clamp_camera();

        let hud = AudioHudState {
            muted: false,
            music_on: true,
            active_voices: audio.active_voices(),
        };
        renderer.render(&sess, &empty_sel, false, 1.0, hud, disp);
        pipe.push_fb(&renderer.fb);

        mixer.render_interleaved(&mut frame_audio, 2);
        audio_out.extend_from_slice(&frame_audio);
    }

    pipe.finish();
    write_wav_stereo_16(wav_path, &audio_out, SR);
    renderer.zone_fill_on = true;
    renderer.set_clean_viewport(false);
}

/// Center camera at `focus` and offset cleanly so a constant exact-pixel glide of
/// `screen_vx_px_per_frame` sweeps smoothly across `focus` without ever touching map clamp limits.
fn setup_phase_locked_pan(
    renderer: &mut PixelRenderer,
    zoom: f32,
    focus: (i32, i32),
    total_frames: usize,
    screen_vx_px_per_frame: f32,
) {
    let step_iso = screen_vx_px_per_frame / zoom;
    renderer.set_zoom_instant(zoom);
    renderer.center_camera_on_world(focus.0, focus.1);
    let half_span = step_iso * ((total_frames.saturating_sub(1)) as f32) * 0.5;
    renderer.cam_x -= half_span;
    // Snap initial cam_x / cam_y onto exact pixel grid at `zoom` so DDA phase stays locked!
    renderer.cam_x = (renderer.cam_x * zoom).round() / zoom;
    renderer.cam_y = (renderer.cam_y * zoom).round() / zoom;
    renderer.clamp_camera();
}

#[allow(clippy::too_many_arguments)]
fn record_battle_clip(
    renderer: &mut PixelRenderer,
    disp: &DisplaySettings,
    mp4_path: &str,
    wav_path: &str,
    map_id: i32,
    seed: u32,
    b_deck: ArmyDeck,
    r_deck: ArmyDeck,
    warmup_min_tick: i32,
    warmup_max_tick: i32,
    total_frames: usize,
    zoom: f32,
    screen_vx_px_per_frame: f32,
    fallback_tile: (i32, i32),
    fog_on: bool,
    rain_on: bool,
) {
    println!("==> Rendering smooth battle clip {mp4_path} ({total_frames} frames @ 1080p60, locked z={zoom:.2})...");
    renderer.clear_cosmetics();
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.show_video_menu = false;
    renderer.show_keys_overlay = false;
    renderer.show_objectives = false;
    renderer.fog_of_war = fog_on;
    renderer.rain_fx = rain_on;
    renderer.active_deck_tab = TAB_INF;

    let mut sess = GameSession::new_on_map(seed, 1, map_id);
    sess.init_custom_match_with_diff(seed, 1, map_id, b_deck, r_deck, AI_DIFF_BRUTAL);
    sess.state.blue_ai = 1;
    sess.state.ai_strategy = [AI_STRAT_AUTO, AI_STRAT_AUTO];
    sess.state.ai_axis = [AI_AXIS_AUTO, AI_AXIS_AUTO];
    sess.state.ai_deploy_plan = [AI_DEPLOY_AUTO, AI_DEPLOY_AUTO];
    sess.enqueue_command(Command::launch_battle());
    sess.step_live();

    let fallback = (fallback_tile.0 * TILE_PX, fallback_tile.1 * TILE_PX);
    let mut focus = fallback;
    let mut best_w = 0i64;
    for t in 1..=warmup_max_tick {
        sess.step_live();
        renderer.ingest_events(&sess.sim, &sess.state);
        renderer.step_fx();
        if t >= warmup_min_tick && t % 10 == 0 {
            let (cand, w_sum) = find_combat_centroid(&sess, fallback);
            if w_sum > best_w {
                best_w = w_sum;
                focus = cand;
            }
            if w_sum >= 24 && (sess.state.wreck_alive >= 1 || t >= warmup_min_tick + 160) {
                focus = cand;
                if t >= warmup_min_tick + 60 {
                    break;
                }
            }
        }
    }

    let mut audio = SoundEngine::new(false);
    audio.set_music_enabled(false);
    let mut mixer = audio.create_offline_mixer(SR);
    let mut audio_out = Vec::with_capacity(total_frames * SAMPLES_PER_FRAME * 2);
    let mut frame_audio = vec![0.0f32; SAMPLES_PER_FRAME * 2];

    let mut pipe = VideoPipe::open(mp4_path);
    let empty_sel = BTreeSet::new();

    setup_phase_locked_pan(renderer, zoom, focus, total_frames, screen_vx_px_per_frame);
    let step_iso = screen_vx_px_per_frame / zoom;

    // 3 video frames per 20 Hz sim tick = exact 60 FPS!
    for f in 0..total_frames {
        let sub = f % 3;
        if sub == 0 {
            sess.step_live();
            renderer.ingest_events(&sess.sim, &sess.state);
            let r_ref = &*renderer;
            let vw = r_ref.layout.view_w;
            let vh = r_ref.layout.view_h;
            let z = r_ref.zoom;
            audio.ingest_sim_events(
                &sess.sim,
                &sess.state,
                |wx, wy| r_ref.world_to_fb(wx, wy),
                vw,
                vh,
                z,
                false,
            );
        }
        renderer.step_fx();
        renderer.render_alpha = (sub as f32) / 3.0;

        if f > 0 {
            renderer.cam_x += step_iso;
        }

        let hud = AudioHudState {
            muted: false,
            music_on: true,
            active_voices: audio.active_voices(),
        };
        renderer.render(&sess, &empty_sel, false, 1.0, hud, disp);
        pipe.push_fb(&renderer.fb);

        mixer.render_interleaved(&mut frame_audio, 2);
        audio_out.extend_from_slice(&frame_audio);
    }

    pipe.finish();
    write_wav_stereo_16(wav_path, &audio_out, SR);
}

fn record_deploy_to_live_clip(
    renderer: &mut PixelRenderer,
    disp: &DisplaySettings,
    mp4_path: &str,
    wav_path: &str,
    b_deck: ArmyDeck,
    r_deck: ArmyDeck,
    total_frames: usize,
) {
    println!("==> Rendering seamless Deploy-to-Live clip {mp4_path} ({total_frames} frames @ 1080p60, locked z={TACTICAL_ZOOM:.2})...");
    renderer.clear_cosmetics();
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.show_video_menu = false;
    renderer.show_keys_overlay = false;
    renderer.show_objectives = false;
    renderer.fog_of_war = false;
    renderer.rain_fx = true;
    renderer.active_deck_tab = TAB_INF;

    let mut sess = GameSession::new_on_map(0x51a7_de99, 1, 0);
    sess.init_custom_match_with_diff(0x51a7_de99, 1, 0, b_deck, r_deck, AI_DIFF_BRUTAL);
    sess.enqueue_command(Command::set_deploy_pace(3));
    sess.enqueue_command(Command::set_blue_ai(true));
    for _ in 0..24 {
        sess.step_live();
        renderer.ingest_events(&sess.sim, &sess.state);
        renderer.step_fx();
    }

    let mut audio = SoundEngine::new(false);
    audio.set_music_enabled(false);
    let mut mixer = audio.create_offline_mixer(SR);
    let mut audio_out = Vec::with_capacity(total_frames * SAMPLES_PER_FRAME * 2);
    let mut frame_audio = vec![0.0f32; SAMPLES_PER_FRAME * 2];

    let mut pipe = VideoPipe::open(mp4_path);
    let mut selected = BTreeSet::new();
    let launch_frame = total_frames / 2;

    // Frame the live staged Blue platoons on the redesigned Fulda Sprawl deployment belt!
    let mut sx = 0i64;
    let mut sy = 0i64;
    let mut sc = 0i64;
    for i in 0..MAX_UNITS {
        if sess.state.u_active[i] != 0 && sess.state.u_team[i] == 0 && sess.state.u_state[i] != STATE_EMBARKED {
            sx += (sess.state.u_x[i] >> FP_SHIFT) as i64;
            sy += (sess.state.u_y[i] >> FP_SHIFT) as i64;
            sc += 1;
        }
    }
    let deploy_focus = if sc > 0 {
        (
            (((sx / sc) as i32) + 300).clamp(84 * TILE_PX, (MAP_W as i32 - 64) * TILE_PX),
            (((sy / sc) as i32) + 140).clamp(78 * TILE_PX, (MAP_H as i32 - 56) * TILE_PX),
        )
    } else {
        (1680, 1980)
    };

    // Single unbroken shot at unified 0.80x zoom: ZERO camera jump & ZERO zoom jump on launch!
    setup_phase_locked_pan(renderer, TACTICAL_ZOOM, deploy_focus, total_frames, 1.0);
    let step_iso = 1.0 / TACTICAL_ZOOM;

    for f in 0..total_frames {
        if f == launch_frame {
            sess.enqueue_command(Command::launch_battle());
            audio.play_ui(SfxId::UiSpawn);
            renderer.fog_of_war = true;
            renderer.toast("BATTLE LAUNCHED! CAPTURE SECTORS W/ COMMAND CVS!", 150);
            selected.clear();
            for i in 0..MAX_UNITS {
                if sess.state.u_active[i] != 0
                    && sess.state.u_team[i] == 0
                    && sess.state.u_state[i] != STATE_EMBARKED
                    && selected.len() < 7
                {
                    selected.insert(i);
                }
            }
        }

        let sub = f % 3;
        if sub == 0 {
            sess.step_live();
            renderer.ingest_events(&sess.sim, &sess.state);
            let r_ref = &*renderer;
            let vw = r_ref.layout.view_w;
            let vh = r_ref.layout.view_h;
            let z = r_ref.zoom;
            audio.ingest_sim_events(
                &sess.sim,
                &sess.state,
                |wx, wy| r_ref.world_to_fb(wx, wy),
                vw,
                vh,
                z,
                false,
            );
            if f < launch_frame && (f % 18 == 0) {
                audio.play_ui(SfxId::UiSelect);
            }
        }
        renderer.step_fx();
        renderer.render_alpha = if f < launch_frame { 1.0 } else { (sub as f32) / 3.0 };

        if f > 0 {
            renderer.cam_x += step_iso;
        }

        let hud = AudioHudState {
            muted: false,
            music_on: true,
            active_voices: audio.active_voices(),
        };
        renderer.render(&sess, &selected, false, 1.0, hud, disp);
        pipe.push_fb(&renderer.fb);

        mixer.render_interleaved(&mut frame_audio, 2);
        audio_out.extend_from_slice(&frame_audio);
    }

    pipe.finish();
    write_wav_stereo_16(wav_path, &audio_out, SR);
}

fn record_armory_clip(
    renderer: &mut PixelRenderer,
    disp: &DisplaySettings,
    mp4_path: &str,
    wav_path: &str,
    total_frames: usize,
) {
    println!("==> Rendering 50-AP Armory clip {mp4_path} ({total_frames} frames @ 1080p60)...");
    let sess = GameSession::new_on_map(0x51a7_c0de, 1, 0);
    renderer.clear_cosmetics();
    renderer.show_launch_menu = false;
    renderer.show_armory = true;
    renderer.show_video_menu = false;
    renderer.show_keys_overlay = false;

    let mut audio = SoundEngine::new(false);
    audio.set_music_enabled(false);
    let mut mixer = audio.create_offline_mixer(SR);
    let mut audio_out = Vec::with_capacity(total_frames * SAMPLES_PER_FRAME * 2);
    let mut frame_audio = vec![0.0f32; SAMPLES_PER_FRAME * 2];

    let mut pipe = VideoPipe::open(mp4_path);
    let empty_sel = BTreeSet::new();
    let step = (total_frames / 3).max(1);

    for f in 0..total_frames {
        if f == 0 {
            renderer.armory.set_launch_faction(0, FACTION_AEGIS);
            renderer.armory.open_for_launch_team(0);
            audio.play_ui(SfxId::UiSelect);
        } else if f == step {
            renderer.armory.set_launch_faction(0, FACTION_FERRUM);
            renderer.armory.open_for_launch_team(0);
            audio.play_ui(SfxId::UiSelect);
        } else if f == step * 2 {
            renderer.armory.set_launch_faction(0, FACTION_CHIMERA);
            renderer.armory.open_for_launch_team(0);
            audio.play_ui(SfxId::UiSelect);
        }
        let hud = AudioHudState {
            muted: false,
            music_on: true,
            active_voices: audio.active_voices(),
        };
        renderer.render(&sess, &empty_sel, true, 1.0, hud, disp);
        pipe.push_fb(&renderer.fb);

        mixer.render_interleaved(&mut frame_audio, 2);
        audio_out.extend_from_slice(&frame_audio);
    }

    renderer.show_armory = false;
    pipe.finish();
    write_wav_stereo_16(wav_path, &audio_out, SR);
}

fn capture_battle_candidates(
    renderer: &mut PixelRenderer,
    disp: &DisplaySettings,
    out_dir: &str,
    prefix: &str,
    map_id: i32,
    seed: u32,
    b_deck: ArmyDeck,
    r_deck: ArmyDeck,
    sample_ticks: &[i32],
    zoom: f32,
    fallback_tile: (i32, i32),
    rain_on: bool,
) {
    renderer.clear_cosmetics();
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.show_video_menu = false;
    renderer.show_keys_overlay = false;
    renderer.show_objectives = false;
    renderer.show_los_tool = false;
    renderer.ability_mode = AbilityMode::None;
    renderer.fog_of_war = false;
    renderer.rain_fx = rain_on;
    renderer.active_deck_tab = TAB_INF;

    let mut sess = GameSession::new_on_map(seed, 1, map_id);
    sess.init_custom_match_with_diff(seed, 1, map_id, b_deck, r_deck, AI_DIFF_BRUTAL);
    sess.state.blue_ai = 1;
    sess.state.ai_strategy = [AI_STRAT_AUTO, AI_STRAT_AUTO];
    sess.state.ai_axis = [AI_AXIS_AUTO, AI_AXIS_AUTO];
    sess.state.ai_deploy_plan = [AI_DEPLOY_AUTO, AI_DEPLOY_AUTO];
    sess.enqueue_command(Command::launch_battle());
    sess.step_live();

    let fallback = (fallback_tile.0 * TILE_PX, fallback_tile.1 * TILE_PX);
    let max_t = *sample_ticks.iter().max().unwrap_or(&900);
    let empty_sel = BTreeSet::new();
    let make_hud = || AudioHudState {
        muted: false,
        music_on: true,
        active_voices: 22,
    };

    let mut best_focus = fallback;
    let mut best_w = 0i64;
    for t in 1..=max_t {
        sess.step_live();
        renderer.ingest_events(&sess.sim, &sess.state);
        renderer.step_fx();
        if t % 5 == 0 {
            let (cand, w_sum) = find_combat_centroid(&sess, fallback);
            if w_sum >= best_w.saturating_sub(4) && w_sum >= 12 {
                best_w = w_sum;
                best_focus = cand;
            }
        }
        if sample_ticks.contains(&t) {
            let (cur, w_cur) = find_combat_centroid(&sess, best_focus);
            let focus = if w_cur >= 10 { cur } else { best_focus };
            renderer.set_zoom_instant(zoom);
            renderer.center_camera_on_world(focus.0, focus.1);
            renderer.cam_x = (renderer.cam_x * zoom).round() / zoom;
            renderer.cam_y = (renderer.cam_y * zoom).round() / zoom;
            renderer.clamp_camera();
            renderer.render_alpha = 1.0;
            // Warm up smooth building cutaway & rain clock by rendering 2 frames cleanly
            renderer.render(&sess, &empty_sel, false, 1.0, make_hud(), disp);
            let path = format!("{out_dir}/{prefix}_t{t}.png");
            write_rgb_png(&path, W, H, &renderer.fb).expect("write battle png");
            println!("  -> {path} (w_cur={w_cur}, wrecks={})", sess.state.wreck_alive);
        }
    }
}

fn capture_site_screenshots(
    renderer: &mut PixelRenderer,
    disp: &DisplaySettings,
    out_dir: &str,
    aeg_regs: &[ArmyDeck],
    fer_regs: &[ArmyDeck],
    chm_regs: &[ArmyDeck],
) {
    let pick_reg = |regs: &[ArmyDeck], name: &str| -> ArmyDeck {
        regs.iter()
            .find(|d| d.name == name)
            .cloned()
            .unwrap_or_else(|| regs[0].clone())
    };
    let make_hud = || AudioHudState {
        muted: false,
        music_on: true,
        active_voices: 22,
    };

    println!("==> [1/7] Capturing Fulda Sprawl battle candidates...");
    capture_battle_candidates(
        renderer,
        disp,
        out_dir,
        "fulda",
        0,
        0xD0C5_0011,
        pick_reg(aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
        pick_reg(fer_regs, "CAIMAN SKY-IRON PURGE"),
        &[640, 760, 880, 1020],
        TACTICAL_ZOOM,
        (119, 122),
        true,
    );

    println!("==> [2/7] Capturing Black Forest battle candidates...");
    capture_battle_candidates(
        renderer,
        disp,
        out_dir,
        "forest",
        1,
        0xD0C5_0022,
        pick_reg(chm_regs, "GORGON REAPER-FIST"),
        pick_reg(aeg_regs, "VANGUARD IRON-KESTREL"),
        &[640, 760, 880, 1020],
        TACTICAL_ZOOM,
        (120, 120),
        true,
    );

    println!("==> [3/7] Capturing Blackout Airfield battle candidates...");
    capture_battle_candidates(
        renderer,
        disp,
        out_dir,
        "airfield",
        2,
        0xD0C5_0033,
        pick_reg(fer_regs, "CAIMAN SKY-IRON PURGE"),
        pick_reg(chm_regs, "GORGON REAPER-FIST"),
        &[640, 760, 880, 1020],
        TACTICAL_ZOOM,
        (120, 120),
        false,
    );

    println!("==> [4/7] Capturing Paced Pre-Battle Deploy Phase (Fulda Sprawl)...");
    {
        renderer.clear_cosmetics();
        renderer.show_launch_menu = false;
        renderer.show_armory = false;
        renderer.show_video_menu = false;
        renderer.show_keys_overlay = false;
        renderer.show_objectives = false;
        renderer.show_los_tool = false;
        renderer.ability_mode = AbilityMode::None;
        renderer.fog_of_war = false;
        renderer.rain_fx = true;
        renderer.active_deck_tab = TAB_INF;

        let mut sess = GameSession::new_on_map(0x51a7_de99, 1, 0);
        sess.init_custom_match_with_diff(
            0x51a7_de99,
            1,
            0,
            pick_reg(aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
            pick_reg(fer_regs, "CAIMAN SKY-IRON PURGE"),
            AI_DIFF_BRUTAL,
        );
        sess.enqueue_command(Command::set_deploy_pace(3));
        sess.enqueue_command(Command::set_blue_ai(true));
        for _ in 0..46 {
            sess.step_live();
            renderer.ingest_events(&sess.sim, &sess.state);
            renderer.step_fx();
        }
        let empty_sel = BTreeSet::new();
        for &(tag, z, tx, ty) in &[("z050", 0.50f32, 118, 122), ("z064", 0.64f32, 104, 118)] {
            renderer.set_zoom_instant(z);
            renderer.center_camera_on_world(tx * TILE_PX, ty * TILE_PX);
            renderer.cam_x = (renderer.cam_x * z).round() / z;
            renderer.cam_y = (renderer.cam_y * z).round() / z;
            renderer.clamp_camera();
            renderer.render_alpha = 1.0;
            renderer.render(&sess, &empty_sel, false, 1.0, make_hud(), disp);
            let path = format!("{out_dir}/deploy_{tag}.png");
            write_rgb_png(&path, W, H, &renderer.fb).expect("write deploy png");
            println!("  -> {path}");
        }
    }

    println!("==> [5/7] Capturing Tactical HUD + Fog of War + Action Bar + LOS...");
    {
        renderer.clear_cosmetics();
        renderer.show_launch_menu = false;
        renderer.show_armory = false;
        renderer.show_video_menu = false;
        renderer.show_keys_overlay = false;
        renderer.show_objectives = false;
        renderer.fog_of_war = true;
        renderer.show_los_tool = true;
        renderer.rain_fx = true;
        renderer.active_deck_tab = TAB_INF;

        let mut sess = GameSession::new_on_map(0xD0C5_0011, 1, 0);
        sess.init_custom_match_with_diff(
            0xD0C5_0011,
            1,
            0,
            pick_reg(aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
            pick_reg(fer_regs, "CAIMAN SKY-IRON PURGE"),
            AI_DIFF_HARD,
        );
        sess.state.blue_ai = 1;
        sess.state.ai_strategy = [AI_STRAT_AUTO, AI_STRAT_AUTO];
        sess.state.ai_axis = [AI_AXIS_AUTO, AI_AXIS_AUTO];
        sess.state.ai_deploy_plan = [AI_DEPLOY_AUTO, AI_DEPLOY_AUTO];
        sess.enqueue_command(Command::launch_battle());
        for _ in 0..420 {
            sess.step_live();
            renderer.ingest_events(&sess.sim, &sess.state);
            renderer.step_fx();
        }
        // Pick up to 6 diverse forward Blue units near the center front!
        let mut cands: Vec<(i64, usize, i32, i32)> = Vec::new();
        let ref_x = 119 * TILE_PX;
        let ref_y = 122 * TILE_PX;
        for i in 0..MAX_UNITS {
            if sess.state.u_active[i] != 0
                && sess.state.u_team[i] == 0
                && sess.state.u_state[i] != STATE_EMBARKED
            {
                let ux = sess.state.u_x[i] >> FP_SHIFT;
                let uy = sess.state.u_y[i] >> FP_SHIFT;
                let dx = (ux - ref_x) as i64;
                let dy = (uy - ref_y) as i64;
                cands.push((dx * dx + dy * dy, i, ux, uy));
            }
        }
        cands.sort_by_key(|c| c.0);
        let mut sel = BTreeSet::new();
        let mut sx = 0i64;
        let mut sy = 0i64;
        for &(_, id, ux, uy) in cands.iter().take(6) {
            sel.insert(id);
            sx += ux as i64;
            sy += uy as i64;
        }
        let fx = if !sel.is_empty() { (sx / sel.len() as i64) as i32 + 120 } else { ref_x };
        let fy = if !sel.is_empty() { (sy / sel.len() as i64) as i32 + 40 } else { ref_y };
        sess.state.blue_ai = 0; // Player Command mode so Call-In Tray & bottom-right Orders Matrix both render!
        renderer.set_zoom_instant(TACTICAL_ZOOM);
        renderer.center_camera_on_world(fx, fy);
        renderer.cam_x = (renderer.cam_x * TACTICAL_ZOOM).round() / TACTICAL_ZOOM;
        renderer.cam_y = (renderer.cam_y * TACTICAL_ZOOM).round() / TACTICAL_ZOOM;
        renderer.clamp_camera();
        renderer.mouse_world_x = fx + 220;
        renderer.mouse_world_y = fy - 110;
        let (mfx, mfy) = renderer.world_to_fb(renderer.mouse_world_x, renderer.mouse_world_y);
        renderer.mouse_fb_x = mfx;
        renderer.mouse_fb_y = mfy;
        renderer.ability_mode = AbilityMode::None;
        renderer.render_alpha = 1.0;
        renderer.render(&sess, &sel, false, 1.0, make_hud(), disp);
        let path = format!("{out_dir}/tactical_hud.png");
        write_rgb_png(&path, W, H, &renderer.fb).expect("write tactical png");
        println!("  -> {path} (selected={})", sel.len());
    }

    println!("==> [6/7] Capturing 50-AP Regiment & Platoon Armory...");
    {
        let sess = GameSession::new_on_map(0x51a7_c0de, 1, 0);
        renderer.clear_cosmetics();
        renderer.show_launch_menu = false;
        renderer.show_armory = true;
        renderer.show_video_menu = false;
        renderer.show_keys_overlay = false;
        renderer.armory.set_launch_faction(0, FACTION_FERRUM);
        renderer.armory.open_for_launch_team(0);
        let empty_sel = BTreeSet::new();
        renderer.render(&sess, &empty_sel, true, 1.0, make_hud(), disp);
        let path = format!("{out_dir}/armory_platoons.png");
        write_rgb_png(&path, W, H, &renderer.fb).expect("write armory png");
        println!("  -> {path}");
        renderer.show_armory = false;
    }

    println!("==> [7/7] Capturing Studio Skirmish Command Menu...");
    {
        let sess = GameSession::new_on_map(0x51a7_c0de, 1, 0);
        renderer.clear_cosmetics();
        renderer.show_armory = false;
        renderer.show_launch_menu = true;
        renderer.armory.set_launch_faction(0, FACTION_AEGIS);
        renderer.armory.set_launch_faction(1, FACTION_FERRUM);
        renderer.selected_map_id = 0;
        renderer.selected_ai_diff = AI_DIFF_MEDIUM;
        renderer.launch_ai_vs_ai = false;
        let empty_sel = BTreeSet::new();
        for &(tag, scr, step) in &[
            ("skirmish_theater", MenuScreen::SkirmishSetup, SkirmishStep::Theater),
            ("skirmish_battlegroups", MenuScreen::SkirmishSetup, SkirmishStep::Battlegroups),
            ("title", MenuScreen::Title, SkirmishStep::Theater),
        ] {
            renderer.menu.screen = scr;
            renderer.menu.skirmish_step = step;
            renderer.menu.anim_time = 2.4;
            renderer.render(&sess, &empty_sel, true, 1.0, make_hud(), disp);
            let path = format!("{out_dir}/menu_{tag}.png");
            write_rgb_png(&path, W, H, &renderer.fb).expect("write menu png");
            println!("  -> {path}");
        }
    }
}

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/tmp/neon_order_trailer".to_string());
    let only_clip = std::env::args().nth(2);
    let want = |name: &str| only_clip.as_deref().map_or(true, |f| f == name);
    std::fs::create_dir_all(&out_dir).expect("create out_dir");

    let mut renderer = PixelRenderer::with_size(W, H);
    let disp = DisplaySettings {
        win_w: W,
        win_h: H,
        ..DisplaySettings::default()
    };

    let aeg_regs = ArmyDeck::faction_regiments(FACTION_AEGIS);
    let fer_regs = ArmyDeck::faction_regiments(FACTION_FERRUM);
    let chm_regs = ArmyDeck::faction_regiments(FACTION_CHIMERA);
    if only_clip.as_deref() == Some("screenshots") {
        capture_site_screenshots(&mut renderer, &disp, &out_dir, &aeg_regs, &fer_regs, &chm_regs);
        return;
    }
    let pick_reg = |regs: &[ArmyDeck], name: &str| -> ArmyDeck {
        regs.iter()
            .find(|d| d.name == name)
            .cloned()
            .unwrap_or_else(|| regs[0].clone())
    };
    if only_clip.as_deref().map_or(false, |s| s == "battle45" || s.starts_with("b45_")) {
        let want45 = |name: &str| only_clip.as_deref() == Some("battle45") || only_clip.as_deref() == Some(name);
        // Locate 6 distinct scenic battle arenas (3 Fulda, 2 Black Forest, 1 Airfield)
        let (fulda_a, fulda_b, fulda_c) = {
            let s = GameSession::new_on_map(0xB450_0001, 0, 0);
            let a = find_scenic_battle_arena(&s, true, false, false, &[]);
            let b = find_scenic_battle_arena(&s, true, false, false, &[(a.0 / TILE_PX, a.1 / TILE_PX)]);
            let c = find_scenic_battle_arena(&s, true, false, false, &[(a.0 / TILE_PX, a.1 / TILE_PX), (b.0 / TILE_PX, b.1 / TILE_PX)]);
            (a, b, c)
        };
        let (forest_a, forest_b) = {
            let s = GameSession::new_on_map(0xB450_0002, 0, 1);
            let a = find_scenic_battle_arena(&s, false, false, true, &[]);
            let b = find_scenic_battle_arena(&s, false, false, true, &[(a.0 / TILE_PX, a.1 / TILE_PX)]);
            (a, b)
        };
        let airfield_a = {
            let s = GameSession::new_on_map(0xB450_0003, 0, 2);
            find_scenic_battle_arena(&s, false, true, false, &[])
        };

        // Cut 1 (9.00s): Fulda Urban Armor & Mech Breach — AEGIS vs FERRUM-9 (zoom 1.15x -> 2.30x!)
        if want45("b45_cut1") {
            record_staged_zoom_skirmish(
                &mut renderer, &disp,
                &format!("{out_dir}/b45_cut1.mp4"), &format!("{out_dir}/b45_cut1.wav"),
                0, 0xB450_1001, fulda_a,
                // Blue AEGIS: Paladin Rail-Tanks, Bastion Mech, Vanguard Strider, Razorback IFV, Plasma/Peacekeepers + Valkyrie VTOL
                &[(19, -110, -45), (19, -118, 42), (21, -88, 0), (7, -92, -88), (6, -96, 85), (97, -74, -28), (13, -76, 36), (29, -155, -70)],
                // Red FERRUM-9: Goliath Quad-Mechs, Moloch ERA, Kiln Flame-Tank, Shredder Flak, Piston Exosuits & Thermobaric
                &[(51, 108, -40), (51, 114, 44), (50, 92, 2), (52, 84, -82), (58, 122, 82), (40, 74, -22), (38, 76, 34), (49, 134, -12)],
                // Wave 2 reinforcements entering mid-zoom
                &[(101, -135, -18), (102, -132, 48), (15, -110, 14)],
                &[(52, 132, 26), (116, 136, -34), (112, 112, -4)],
                14, 540, 1.15, 2.30, true,
            );
        }
        // Cut 2 (5.75s): Black Forest Mech & Rail-Hover Ambush — CHIMERA vs AEGIS (zoom 1.22x -> 2.38x!)
        if want45("b45_cut2") {
            record_staged_zoom_skirmish(
                &mut renderer, &disp,
                &format!("{out_dir}/b45_cut2.mp4"), &format!("{out_dir}/b45_cut2.wav"),
                1, 0xB450_1002, forest_a,
                // Blue CHIMERA: Gorgon Heavy-Mechs, Mantis-Prime, Hydra Rail-Hovers, Banshee Psy & Flechette-MG
                &[(131, -102, -38), (131, -108, 40), (80, -86, 4), (132, -118, -76), (132, -114, 78), (67, -72, -22), (125, -74, 30)],
                // Red AEGIS: Centurion-II MBTs, Aegis Crawler-Mech, Lancer Hover, Arbiter MG, Pacifier Arc, Valkyr Grenadiers
                &[(101, 104, -36), (101, 110, 38), (102, 88, 2), (20, 116, -78), (15, 74, -24), (16, 74, 28), (95, 92, 70)],
                &[(82, -128, 10), (74, -126, -42)],
                &[(19, 128, -14), (98, 126, 46)],
                14, 345, 1.22, 2.38, true,
            );
        }
        // Cut 3 (5.85s): Blackout Airfield VTOL Strike & Laser-AA Gauntlet — FERRUM-9 vs CHIMERA (zoom 1.15x -> 2.30x!)
        if want45("b45_cut3") {
            record_staged_zoom_skirmish(
                &mut renderer, &disp,
                &format!("{out_dir}/b45_cut3.mp4"), &format!("{out_dir}/b45_cut3.wav"),
                2, 0xB450_1003, airfield_a,
                // Blue FERRUM-9: Shark/Wasp/Hornet Gunships streaking over tarmac + Terminator BMPTs, Moloch ERA, Shock-VDV
                &[(119, -155, -55), (61, -162, 12), (121, -150, 68), (116, -98, -36), (116, -102, 38), (50, -86, 2), (109, -76, -16)],
                // Red CHIMERA: Basilisk Laser-AA (violet beams!), Scorpion Hovers, Stalker Tri-Leg TD, Nightjar Stealth VTOL, Chitin-Guard
                &[(87, 106, -54), (87, 108, 56), (81, 92, -18), (81, 96, 28), (79, 118, 4), (89, 152, -32), (124, 76, 10)],
                &[(51, -132, -8), (58, -128, 54)],
                &[(131, 132, 12), (135, 165, 38)],
                14, 351, 1.15, 2.30, false,
            );
        }
        // Cut 4 (6.80s): Fulda Close-Quarters Street Firefight — CHIMERA vs AEGIS (zoom 1.38x -> 2.48x!)
        if want45("b45_cut4") {
            record_staged_zoom_skirmish(
                &mut renderer, &disp,
                &format!("{out_dir}/b45_cut4.mp4"), &format!("{out_dir}/b45_cut4.wav"),
                0, 0xB450_1004, fulda_b,
                // Blue CHIMERA CQB: Banshees, Mantis Stalkers, Kraken AT, Shade Hover-IFVs, Flayer Sonic Walker
                &[(67, -78, -36), (67, -80, 32), (68, -66, -4), (126, -88, 62), (74, -104, -52), (74, -102, 48), (82, -96, 4)],
                // Red AEGIS CQB: Enforcer Breachers, Solaris Plasma, Arbiter Rotary MG, Striker Assault-IFVs, Vanguard Strider
                &[(0, 76, -34), (0, 80, 30), (97, 68, -2), (15, 84, 60), (98, 104, -48), (98, 102, 46), (7, 94, 4)],
                &[(125, -118, -18), (80, -120, 26)],
                &[(95, 116, -20), (21, 122, 24)],
                12, 408, 1.38, 2.48, true,
            );
        }
        // Cut 5A (5.75s): Black Forest Heavy Mech & Flame-Tank Climax — FERRUM-9 vs AEGIS (zoom 1.24x -> 2.42x!)
        if want45("b45_cut5a") {
            record_staged_zoom_skirmish(
                &mut renderer, &disp,
                &format!("{out_dir}/b45_cut5a.mp4"), &format!("{out_dir}/b45_cut5a.wav"),
                1, 0xB450_1005, forest_b,
                // Blue FERRUM-9 Heavy: Goliath Quad-Mechs, Kiln Flame-Tanks, Terminator BMPT, Piston Exosuits, Hornet VTOL
                &[(51, -104, -40), (51, -108, 42), (52, -82, -16), (52, -84, 24), (116, -98, -74), (40, -76, 56), (121, -155, -28)],
                // Red AEGIS Heavy: Paladin Rail-Tanks, Bastion Siege-Mechs, Aegis Crawler-Mech, Seraphim CAS-VTOL, Solaris Plasma
                &[(19, 106, -38), (19, 110, 40), (21, 88, -14), (21, 90, 28), (102, 102, 70), (105, 152, -24), (97, 74, 4)],
                &[(50, -130, 6), (57, -150, -48)],
                &[(101, 128, -4), (27, 130, 52)],
                14, 345, 1.24, 2.42, true,
            );
        }
        // Cut 5B (5.65s): Fulda Grand Heavy Armor Finale — FERRUM-9 vs CHIMERA (zoom 1.22x -> 2.42x!)
        if want45("b45_cut5b") {
            record_staged_zoom_skirmish(
                &mut renderer, &disp,
                &format!("{out_dir}/b45_cut5b.mp4"), &format!("{out_dir}/b45_cut5b.wav"),
                0, 0xB450_1006, fulda_c,
                // Blue FERRUM-9 Finale: Goliath Quad-Mechs, Moloch ERA, Kiln Flame-Tank, Scorpion-50 Shark, Iron-Guard
                &[(51, -104, -36), (51, -108, 40), (50, -90, 4), (52, -80, -64), (50, -114, 72), (119, -156, -24), (112, -74, 24)],
                // Red CHIMERA Finale: Gorgon Heavy-Mechs, Hydra Rail-Hovers, Mantis-Prime, Nightjar Stealth VTOL, Scalpel MG
                &[(131, 104, -36), (131, 108, 40), (132, 92, 2), (80, 86, -64), (132, 112, 72), (89, 154, -20), (125, 74, 24)],
                &[(116, -128, -12), (52, -122, 34)],
                &[(82, 126, -10), (131, 130, 32)],
                14, 339, 1.22, 2.42, true,
            );
        }
        println!("==> All 6 up-close zoomed battle skirmish clips & 27-class SFX rendered to {out_dir}!");
        return;
    }

    // 1. Act 2 (10.20s = 612f): Fulda Sprawl continuous tactical glide (locked 0.80x, exact 1 px/frame)
    if want("fulda") {
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_fulda.mp4"),
        &format!("{out_dir}/clip_fulda.wav"),
        0,
        0xD0C5_0011,
        pick_reg(&aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        580,
        1350,
        612,
        TACTICAL_ZOOM,
        1.0,
        (119, 122),
        false,
        true,
    );
    }

    // 2. Act 4 (10.00s = 600f): Seamless Deploy Belts (5s) -> Live Combat w/ FoW & Action Bar (5s) (locked 0.80x)
    if want("deploy") {
    record_deploy_to_live_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_deploy.mp4"),
        &format!("{out_dir}/clip_deploy.wav"),
        pick_reg(&aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        600,
    );
    }

    // 3. Act 5 (8.50s = 510f): Black Forest CHIMERA vs AEGIS Stealth & CQB Clash (locked 0.80x, rain ripples!)
    if want("forest") {
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_forest.mp4"),
        &format!("{out_dir}/clip_forest.wav"),
        1,
        0xD0C5_0022,
        pick_reg(&chm_regs, "GORGON REAPER-FIST"),
        pick_reg(&aeg_regs, "VANGUARD IRON-KESTREL"),
        600,
        1400,
        510,
        TACTICAL_ZOOM,
        1.0,
        (120, 120),
        false,
        true,
    );
    }

    // 4. Act 6A (8.50s = 510f): Blackout Airfield FERRUM-9 vs CHIMERA Runway/VTOL/MLRS Assault (locked 0.80x, clear sky)
    if want("airfield") {
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_airfield.mp4"),
        &format!("{out_dir}/clip_airfield.wav"),
        2,
        0xD0C5_0033,
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        pick_reg(&chm_regs, "GORGON REAPER-FIST"),
        600,
        1400,
        510,
        TACTICAL_ZOOM,
        1.0,
        (120, 120),
        false,
        false,
    );
    }

    // 5. Act 6B (7.20s = 432f): 50-AP Battlegroup Armory Showcase (2.40s per faction!)
    if want("armory") {
    record_armory_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_armory.mp4"),
        &format!("{out_dir}/clip_armory.wav"),
        432,
    );
    }

    // 6. Act 7A (2 x 3.20s = 192f each): Deliberate 1:1 Native Climax Showcase Cuts (locked 1.00x!)
    if want("climax") {
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_climax1.mp4"),
        &format!("{out_dir}/clip_climax1.wav"),
        1,
        0xBEEF_7702,
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        pick_reg(&aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
        760,
        1550,
        192,
        CLIMAX_ZOOM,
        1.0,
        (120, 120),
        false,
        true,
    );
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_climax2.mp4"),
        &format!("{out_dir}/clip_climax2.wav"),
        0,
        0xBEEF_7704,
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        pick_reg(&chm_regs, "GORGON REAPER-FIST"),
        780,
        1550,
        192,
        CLIMAX_ZOOM,
        -1.0,
        (120, 120),
        false,
        true,
    );
    }

    println!("==> All smooth, zoom-unified trailer source clips & audio rendered cleanly to {out_dir}!");
}
