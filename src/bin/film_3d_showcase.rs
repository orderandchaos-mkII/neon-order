// ============================================================================
// NEON ORDER — Live 1080p60 3D-Baked Modular Unit Showcase Filmmaker
//
// Films all 6 Wave-0 Blender Cycles (`synth_noir`) 3D-baked units live inside
// the real NEON ORDER engine on Fulda Sprawl:
//   - Close-up convoy march (turret rotation, hydraulic walker stride, rigged IK squads)
//   - Live combined-arms skirmish (tracers, cannon blasts, rotary AGLs, explosions)
//   - Smooth pull-out to true gameplay zoom (0.85x) for real scale verification
//
// Usage:
//   cargo run --release --bin film_3d_showcase -- <output_mp4>
// ============================================================================

use std::collections::BTreeSet;
use std::io::{BufWriter, Write};
use std::process::{Command as ProcCommand, Stdio};

use neon_order::audio::SoundEngine;
use neon_order::engine::math::FP_SHIFT;
use neon_order::engine::replay::GameSession;
use neon_order::engine::types::*;
use neon_order::render::framebuffer::*;
use neon_order::render::png_io::write_rgb_png;

const W: usize = 1920;
const H: usize = 1080;
const FPS: usize = 60;
const SR: u32 = 48_000;
const SAMPLES_PER_FRAME: usize = (SR as usize) / FPS;

struct VideoPipe {
    child: std::process::Child,
    stdin: BufWriter<std::process::ChildStdin>,
    rgb: Vec<u8>,
}

impl VideoPipe {
    fn open(path: &str) -> Self {
        let mut child = ProcCommand::new("ffmpeg")
            .args([
                "-y", "-loglevel", "error",
                "-f", "rawvideo", "-pix_fmt", "rgb24",
                "-s", &format!("{W}x{H}"),
                "-r", &format!("{FPS}"),
                "-i", "-",
                "-c:v", "libx264", "-preset", "fast", "-crf", "15",
                "-pix_fmt", "yuv420p",
                path,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn ffmpeg");
        let stdin = BufWriter::with_capacity(W * H * 3, child.stdin.take().unwrap());
        Self { child, stdin, rgb: vec![0u8; W * H * 3] }
    }

    fn push_fb(&mut self, fb: &[u32]) {
        let mut o = 0usize;
        for &px in fb {
            self.rgb[o] = ((px >> 16) & 0xff) as u8;
            self.rgb[o + 1] = ((px >> 8) & 0xff) as u8;
            self.rgb[o + 2] = (px & 0xff) as u8;
            o += 3;
        }
        self.stdin.write_all(&self.rgb).expect("write rgb");
    }

    fn finish(mut self) {
        self.stdin.flush().unwrap();
        drop(self.stdin);
        let st = self.child.wait().expect("wait ffmpeg");
        assert!(st.success(), "ffmpeg failed: {st}");
    }
}

fn find_open_tile(sess: &GameSession, target_tx: i32, target_ty: i32) -> (i32, i32) {
    let mut best = (target_tx, target_ty);
    let mut best_d = i32::MAX;
    for r in 0..=14 {
        for dy in -r..=r {
            for dx in -r..=r {
                let tx = (target_tx + dx).clamp(8, MAP_W as i32 - 8);
                let ty = (target_ty + dy).clamp(8, MAP_H as i32 - 8);
                let idx = (ty as usize) * MAP_W + (tx as usize);
                let tt = sess.state.tile_type[idx];
                if (tt == TERRAIN_ROAD || tt == TERRAIN_OPEN) && sess.state.tile_bldg[idx] == u16::MAX {
                    let bonus = if tt == TERRAIN_ROAD { 0 } else { 4 };
                    let d = dx * dx + dy * dy + bonus;
                    if d < best_d {
                        best_d = d;
                        best = (tx, ty);
                    }
                }
            }
        }
        if best_d < i32::MAX { break; }
    }
    (best.0 * TILE_PX + TILE_PX / 2, best.1 * TILE_PX + TILE_PX / 2)
}

fn main() {
    let out_mp4 = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/tmp/wave0_3d_showcase.mp4".to_string());
    let out_wav = format!("{out_mp4}.wav");
    let out_raw = format!("{out_mp4}.raw.mp4");
    let out_still1 = format!("{out_mp4}.closeup.png");
    let out_still2 = format!("{out_mp4}.combat.png");

    let mut renderer = PixelRenderer::with_size(W, H);
    let disp = DisplaySettings {
        win_w: W,
        win_h: H,
        ..DisplaySettings::default()
    };
    renderer.clear_cosmetics();
    renderer.show_launch_menu = false;
    renderer.show_armory = false;
    renderer.show_video_menu = false;
    renderer.show_keys_overlay = false;
    renderer.show_objectives = false;
    renderer.fog_of_war = false;
    renderer.rain_fx = false;

    let mut sess = GameSession::new_on_map(0x3D00_CAFE, 0, 0);
    // Disable AI so our choreographed 6-unit showcase stays center-stage!
    sess.state.blue_ai = 0;
    sess.enqueue_command(Command::launch_battle());
    sess.step_live();

    // Clear default starter units so ONLY our 6 new 3D-baked units star in this showcase!
    for i in 0..MAX_UNITS {
        sess.state.u_active[i] = 0;
    }

    // Center stage: Fulda Sprawl urban-edge highway near Bravo/Charlie
    let (cx, cy) = find_open_tile(&sess, 92, 86);
    println!("Showcase center world px = ({cx}, {cy}) [tile {}, {}]", cx / TILE_PX, cy / TILE_PX);

    // Spawn Team 0 (Blue) in a tight hero showcase formation marching SE along the road!
    let mut blue_ids: Vec<u16> = Vec::new();
    let blue_specs: &[(u8, i32, i32)] = &[
        (50,  -46, -24),  // T80 Moloch-80U ERA MBT
        (116, -38,   8),  // BMPT Terminator (shared hull + twin-30mm turret)
        (131, -14, -22),  // GORG Chimera Gorgon Heavy-Mech (center-stage hero!)
        (13,    4,  -8),  // PKP Peacekeeper Line (5x Pulse Rifle)
        (95,    6,  14),  // GRN Valkyr Grenadiers (4x 40mm Rotary AGL)
        (96,  -16,  18),  // LAT Lance MANPADS (2x Shoulder Missile Tube)
    ];
    for &(ut, dx, dy) in blue_specs {
        let (sx, sy) = find_open_tile(&sess, (cx + dx) / TILE_PX, (cy + dy) / TILE_PX);
        let id = sess.state.spawn_unit(0, ut, sx << FP_SHIFT, sy << FP_SHIFT, 1);
        if id >= 0 {
            let ui = id as usize;
            sess.state.u_heading[ui] = 0; // Facing SE
            sess.state.u_turret_heading[ui] = 24;
            blue_ids.push(id as u16);
        }
    }

    // Spawn Team 1 (Red) further SE so we get 6.5 full seconds of clean macro close-up marching first!
    let mut red_ids: Vec<u16> = Vec::new();
    let red_specs: &[(u8, i32, i32)] = &[
        (50,  360, 180),  // Enemy Moloch-80U MBT
        (116, 380, 140),  // Enemy Terminator BMPT
        (131, 340, 220),  // Enemy Gorgon Heavy-Mech
        (13,  320, 160),  // Enemy Rifle Squad
        (95,  335, 195),  // Enemy Grenadier Squad
    ];
    for &(ut, dx, dy) in red_specs {
        let (sx, sy) = find_open_tile(&sess, (cx + dx) / TILE_PX, (cy + dy) / TILE_PX);
        let id = sess.state.spawn_unit(1, ut, sx << FP_SHIFT, sy << FP_SHIFT, 1);
        if id >= 0 {
            let ui = id as usize;
            sess.state.u_heading[ui] = 128; // Facing NW
            sess.state.u_turret_heading[ui] = 128;
            red_ids.push(id as u16);
        }
    }

    // Order Blue convoy to march steadily SE along the road, and Red force to advance NW!
    sess.enqueue_command(Command::move_units(0, blue_ids.clone(), (cx + 210) << FP_SHIFT, (cy + 100) << FP_SHIFT, 0));
    sess.enqueue_command(Command::move_units(1, red_ids.clone(), (cx + 120) << FP_SHIFT, (cy + 55) << FP_SHIFT, 0));

    let mut audio = SoundEngine::new(false);
    audio.set_music_enabled(false);
    let mut mixer = audio.create_offline_mixer(SR);

    let mut pipe = VideoPipe::open(&out_raw);
    let mut audio_out: Vec<f32> = Vec::new();
    let mut frame_audio = vec![0.0f32; SAMPLES_PER_FRAME * 2];
    let empty_sel = BTreeSet::new();

    // 15 seconds @ 60 FPS = 900 frames!
    //   0..360   (0-6.0s): ULTRA-MACRO HERO CLOSE-UP @ zoom = 4.60x locked tight on Gorgon Mech + AEGIS squads!
    //   360..700 (6.0-11.7s): Tight close-up live combat clash @ zoom = 2.80x!
    //   700..900 (11.7-15.0s): Pull out smoothly to 1.50x to confirm exact tactical scale on Fulda Sprawl!
    let total_frames = 900usize;
    let mut focus_x = (cx - 12) as f32;
    let mut focus_y = (cy - 10) as f32;

    for f in 0..total_frames {
        let sub = f % 3;
        if sub == 0 {
            sess.step_live();
            // Gently sweep turrets during the opening parade while keeping Gorgon readable
            if f < 300 {
                for (k, &id) in blue_ids.iter().enumerate() {
                    let ui = id as usize;
                    if sess.state.u_active[ui] != 0 && k < 3 {
                        let rate = if k == 2 { 2 } else { 4 };
                        sess.state.u_turret_heading[ui] = ((sess.state.u_turret_heading[ui] as i32 + rate) & 255) as i16;
                    }
                }
            }
            renderer.ingest_events(&sess.sim, &sess.state);
            let r_ref = &renderer;
            audio.ingest_sim_events(
                &sess.sim,
                &sess.state,
                |wx, wy| r_ref.world_to_fb(wx, wy),
                r_ref.layout.view_w,
                r_ref.layout.view_h,
                r_ref.zoom,
                false,
            );
        }
        renderer.step_fx();
        renderer.render_alpha = (sub as f32) / 3.0;

        // Track Gorgon + Infantry tightly during ultra-macro shot, then widen for the clash!
        let mut sx_sum = 0.0f32;
        let mut sy_sum = 0.0f32;
        let mut cnt = 0.0f32;
        for (k, &id) in blue_ids.iter().enumerate() {
            let ui = id as usize;
            if sess.state.u_active[ui] != 0 {
                let w = if f < 340 && k == 2 { 3.5 } else if f < 340 && k >= 3 { 1.4 } else { 1.0 };
                sx_sum += ((sess.state.u_x[ui] >> FP_SHIFT) as f32) * w;
                sy_sum += ((sess.state.u_y[ui] >> FP_SHIFT) as f32) * w;
                cnt += w;
            }
        }
        if f >= 420 {
            for &id in &red_ids {
                let ui = id as usize;
                if sess.state.u_active[ui] != 0 {
                    sx_sum += ((sess.state.u_x[ui] >> FP_SHIFT) as f32) * 0.45;
                    sy_sum += ((sess.state.u_y[ui] >> FP_SHIFT) as f32) * 0.45;
                    cnt += 0.45;
                }
            }
        }
        if cnt > 0.1 {
            let tx = sx_sum / cnt;
            let ty = sy_sum / cnt;
            focus_x += (tx - focus_x) * 0.10;
            focus_y += (ty - focus_y) * 0.10;
        }

        let zoom = if f < 330 {
            4.60
        } else if f < 450 {
            let t = (f - 330) as f32 / 120.0;
            4.60 + (2.80 - 4.60) * (t * t * (3.0 - 2.0 * t))
        } else if f < 700 {
            2.80
        } else {
            let t = (f - 700) as f32 / 200.0;
            2.80 + (1.50 - 2.80) * (t * t * (3.0 - 2.0 * t))
        };

        // Bypass MAX_ZOOM clamp cleanly for macro close-up inspection!
        renderer.zoom = zoom;
        renderer.target_zoom = zoom;
        renderer.center_camera_on_world(focus_x.round() as i32, focus_y.round() as i32);
        renderer.clamp_camera();

        let hud = AudioHudState {
            muted: false,
            music_on: false,
            active_voices: audio.active_voices(),
        };
        renderer.render(&sess, &empty_sel, false, 1.0, hud, &disp);
        pipe.push_fb(&renderer.fb);

        if f == 135 {
            let _ = write_rgb_png(&out_still1, W, H, &renderer.fb);
        }
        if f == 520 {
            let _ = write_rgb_png(&out_still2, W, H, &renderer.fb);
        }

        mixer.render_interleaved(&mut frame_audio, 2);
        audio_out.extend_from_slice(&frame_audio);
    }

    pipe.finish();

    // Write WAV & mux cleanly with ffmpeg
    {
        let mut wf = BufWriter::new(std::fs::File::create(&out_wav).expect("create wav"));
        let data_bytes = (audio_out.len() * 2) as u32;
        wf.write_all(b"RIFF").unwrap();
        wf.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
        wf.write_all(b"WAVEfmt ").unwrap();
        wf.write_all(&16u32.to_le_bytes()).unwrap();
        wf.write_all(&1u16.to_le_bytes()).unwrap();
        wf.write_all(&2u16.to_le_bytes()).unwrap();
        wf.write_all(&SR.to_le_bytes()).unwrap();
        wf.write_all(&(SR * 4).to_le_bytes()).unwrap();
        wf.write_all(&4u16.to_le_bytes()).unwrap();
        wf.write_all(&16u16.to_le_bytes()).unwrap();
        wf.write_all(b"data").unwrap();
        wf.write_all(&data_bytes.to_le_bytes()).unwrap();
        for &s in &audio_out {
            let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            wf.write_all(&v.to_le_bytes()).unwrap();
        }
        wf.flush().unwrap();
    }

    let st = ProcCommand::new("ffmpeg")
        .args([
            "-y", "-loglevel", "error",
            "-i", &out_raw, "-i", &out_wav,
            "-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-shortest",
            &out_mp4,
        ])
        .status()
        .expect("mux showcase mp4");
    assert!(st.success(), "ffmpeg mux failed");
    let _ = std::fs::remove_file(&out_raw);
    let _ = std::fs::remove_file(&out_wav);
    println!("==> Saved live 3D showcase film: {out_mp4}");
}
