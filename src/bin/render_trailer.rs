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
