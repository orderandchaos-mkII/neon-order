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

const W: usize = 1920;
const H: usize = 1080;
const FPS: usize = 60;
const SR: u32 = 48_000;
const SAMPLES_PER_FRAME: usize = (SR as usize) / FPS; // exact 800 stereo frames per 60 FPS video frame!

// 120.000 BPM exact bar grid at 60 FPS: 1 bar = 2.000s = EXACT 120 frames
const BAR_FRAMES: usize = 120;

// Unified tactical zoom across ALL gameplay shots:
//   0.64 = 16/25 <= 0.72 -> uses 4x box-filtered 1x mipmap (zero grain/shimmer)
//   step_fp = 65536 / 0.64 = 102400 (EXACT integer!)
//   1.0 / 0.64 = 1.5625 = 25/16 (EXACT binary float!)
// Advancing cam_x by +-1.5625 iso px/frame moves every ground texel, building,
// and unit by EXACTLY +-1.0000 screen pixel per 60 FPS frame -> 100% butter smooth!
const UNIFIED_ZOOM: f32 = 0.64;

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
            if px > 700 && px < WORLD_W_PX as i64 - 700 && py > 450 && py < WORLD_H_PX as i64 - 450 {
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
            if ux > 700 && ux < WORLD_W_PX as i64 - 700 && uy > 450 && uy < WORLD_H_PX as i64 - 450 {
                cx_sum += ux;
                cy_sum += uy;
                w_sum += 1;
            }
        }
    }
    if w_sum >= 8 {
        (
            (
                ((cx_sum / w_sum) as i32).clamp(64 * TILE_PX, (MAP_W as i32 - 64) * TILE_PX),
                ((cy_sum / w_sum) as i32).clamp(56 * TILE_PX, (MAP_H as i32 - 56) * TILE_PX),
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
    focus: (i32, i32),
    total_frames: usize,
    screen_vx_px_per_frame: f32,
) {
    let step_iso = screen_vx_px_per_frame / UNIFIED_ZOOM;
    renderer.set_zoom_instant(UNIFIED_ZOOM);
    renderer.center_camera_on_world(focus.0, focus.1);
    let half_span = step_iso * ((total_frames.saturating_sub(1)) as f32) * 0.5;
    renderer.cam_x -= half_span;
    // Snap initial cam_x / cam_y onto exact pixel grid at UNIFIED_ZOOM so DDA phase stays locked!
    renderer.cam_x = (renderer.cam_x * UNIFIED_ZOOM).round() / UNIFIED_ZOOM;
    renderer.cam_y = (renderer.cam_y * UNIFIED_ZOOM).round() / UNIFIED_ZOOM;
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
    screen_vx_px_per_frame: f32,
    fallback_tile: (i32, i32),
    fog_on: bool,
) {
    println!("==> Rendering smooth battle clip {mp4_path} ({total_frames} frames @ 1080p60, locked z={UNIFIED_ZOOM:.2})...");
    renderer.clear_cosmetics();
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.show_video_menu = false;
    renderer.show_keys_overlay = false;
    renderer.show_objectives = false;
    renderer.fog_of_war = fog_on;
    renderer.rain_fx = true;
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
    for t in 1..=warmup_max_tick {
        sess.step_live();
        renderer.ingest_events(&sess.sim, &sess.state);
        renderer.step_fx();
        if t >= warmup_min_tick && t % 10 == 0 {
            let (cand, w_sum) = find_combat_centroid(&sess, fallback);
            if w_sum >= 18 {
                focus = cand;
                if t >= warmup_min_tick + 50 {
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

    setup_phase_locked_pan(renderer, focus, total_frames, screen_vx_px_per_frame);
    let step_iso = screen_vx_px_per_frame / UNIFIED_ZOOM;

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
    println!("==> Rendering seamless Deploy-to-Live clip {mp4_path} ({total_frames} frames @ 1080p60, locked z={UNIFIED_ZOOM:.2})...");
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
    for _ in 0..16 {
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

    // Single unbroken shot at unified 0.64x zoom: ZERO camera jump & ZERO zoom jump on launch!
    setup_phase_locked_pan(renderer, (1520, 1940), total_frames, 1.0);
    let step_iso = 1.0 / UNIFIED_ZOOM;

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

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/tmp/neon_order_trailer".to_string());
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
    let pick_reg = |regs: &[ArmyDeck], name: &str| -> ArmyDeck {
        regs.iter()
            .find(|d| d.name == name)
            .cloned()
            .unwrap_or_else(|| regs[0].clone())
    };

    // 1. Act 2 (8..16s): Fulda Sprawl continuous tactical glide (locked 0.64x, exact 1 px/frame)
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_fulda.mp4"),
        &format!("{out_dir}/clip_fulda.wav"),
        0,
        0xD0C5_0011,
        pick_reg(&aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        540,
        1300,
        BAR_FRAMES * 4,
        1.0,
        (119, 122),
        false,
    );

    // 2. Act 4 (24..30s): Seamless Deploy Belts -> Live Combat w/ Shadowcast FoW & Action Bar (locked 0.64x)
    record_deploy_to_live_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_deploy.mp4"),
        &format!("{out_dir}/clip_deploy.wav"),
        pick_reg(&aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        BAR_FRAMES * 3,
    );

    // 3. Act 5 (30..36s): Black Forest CHIMERA vs AEGIS Stealth & CQB Clash (locked 0.64x)
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_forest.mp4"),
        &format!("{out_dir}/clip_forest.wav"),
        1,
        0xD0C5_0022,
        pick_reg(&chm_regs, "GORGON REAPER-FIST"),
        pick_reg(&aeg_regs, "VANGUARD IRON-KESTREL"),
        560,
        1350,
        BAR_FRAMES * 3,
        1.0,
        (120, 120),
        false,
    );

    // 4. Act 6A (36..41s): Blackout Airfield FERRUM-9 vs CHIMERA Runway/VTOL/MLRS Assault (locked 0.64x)
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_airfield.mp4"),
        &format!("{out_dir}/clip_airfield.wav"),
        2,
        0xD0C5_0033,
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        pick_reg(&chm_regs, "GORGON REAPER-FIST"),
        560,
        1350,
        300,
        1.0,
        (120, 120),
        false,
    );

    // 5. Act 6B (41..44s): 50-AP Battlegroup Armory Showcase (1.5 bars = 180 frames = 3.00s)
    record_armory_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_armory.mp4"),
        &format!("{out_dir}/clip_armory.wav"),
        180,
    );

    // 6. Act 7A (44..48s): Rapid Climax Cuts (4 x 1.00s at the EXACT SAME unified 0.64x scale!)
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_climax1.mp4"),
        &format!("{out_dir}/clip_climax1.wav"),
        0,
        0xBEEF_7701,
        pick_reg(&aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
        pick_reg(&chm_regs, "GORGON REAPER-FIST"),
        720,
        1500,
        60,
        1.0,
        (120, 120),
        false,
    );
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_climax2.mp4"),
        &format!("{out_dir}/clip_climax2.wav"),
        1,
        0xBEEF_7702,
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        pick_reg(&aeg_regs, "JUSTICAR PHANTOM-SLAYER"),
        720,
        1500,
        60,
        -1.0,
        (120, 120),
        false,
    );
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_climax3.mp4"),
        &format!("{out_dir}/clip_climax3.wav"),
        2,
        0xBEEF_7703,
        pick_reg(&chm_regs, "GORGON REAPER-FIST"),
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        720,
        1500,
        60,
        1.0,
        (120, 120),
        false,
    );
    record_battle_clip(
        &mut renderer,
        &disp,
        &format!("{out_dir}/clip_climax4.mp4"),
        &format!("{out_dir}/clip_climax4.wav"),
        0,
        0xBEEF_7704,
        pick_reg(&fer_regs, "CAIMAN SKY-IRON PURGE"),
        pick_reg(&chm_regs, "GORGON REAPER-FIST"),
        760,
        1500,
        60,
        -1.0,
        (120, 120),
        false,
    );

    println!("==> All smooth, zoom-unified trailer source clips & audio rendered cleanly to {out_dir}!");
}
