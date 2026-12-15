// ============================================================================
// NEON ORDER (Rust) — Seamless Eurorack Omarchy Soundtrack & Crossfade Engine
//
// Features:
//   - 4 bespoke seamless modular compositions produced in Eurorack Omarchy
//     (Core + Orchestra plugins), sample-exact Ogg Vorbis loops decoded once
//     via pure-Rust `lewton` (zero C deps, identical on Native + WASM!).
//   - Lock-free, zero-allocation real-time playback inside the cpal / WebAudio
//     callback with wrap-safe linear resampling across arbitrary output rates.
//   - Cinematic 3-stage scene transitions: smooth 1.65 s perceptual fade-out
//     with subtle distance low-pass veil -> 0.35 s atmospheric breath so keys
//     and tempos never clash -> 1.45 s S-curve bloom into the incoming theater,
//     plus glitch-free mid-transition reversals and 320 ms clickless mute ramps.
//   - Preserves `IndustrialMusic` procedural synth as a zero-failure fallback
//     when running headless tests without decoded music buffers.
// ============================================================================

use std::f32::consts::TAU;
use std::io::Cursor;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use lewton::inside_ogg::OggStreamReader;

pub const MUSIC_TRACK_COUNT: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum MusicTrack {
    Menu = 0,
    FuldaSprawl = 1,
    BlackForest = 2,
    BlackoutAirfield = 3,
}

impl MusicTrack {
    #[inline]
    pub fn for_map(map_id: i32) -> Self {
        match map_id.rem_euclid(3) {
            0 => Self::FuldaSprawl,
            1 => Self::BlackForest,
            _ => Self::BlackoutAirfield,
        }
    }

    #[inline]
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Menu,
            1 => Self::FuldaSprawl,
            2 => Self::BlackForest,
            _ => Self::BlackoutAirfield,
        }
    }

    pub const fn file_stem(self) -> &'static str {
        match self {
            Self::Menu => "menu_command_grid",
            Self::FuldaSprawl => "map0_fulda_sprawl",
            Self::BlackForest => "map1_black_forest",
            Self::BlackoutAirfield => "map2_blackout_airfield",
        }
    }

    pub const fn display_title(self) -> &'static str {
        match self {
            Self::Menu => "QUIETUS // WIND OVER ASH",
            Self::FuldaSprawl => "ASHES OF SECTOR 07",
            Self::BlackForest => "HOLLOW TIMBER",
            Self::BlackoutAirfield => "RUST & JET WASH",
        }
    }

    pub const fn embedded_ogg(self) -> &'static [u8] {
        match self {
            Self::Menu => include_bytes!("../../assets/music/menu_command_grid.ogg"),
            Self::FuldaSprawl => include_bytes!("../../assets/music/map0_fulda_sprawl.ogg"),
            Self::BlackForest => include_bytes!("../../assets/music/map1_black_forest.ogg"),
            Self::BlackoutAirfield => include_bytes!("../../assets/music/map2_blackout_airfield.ogg"),
        }
    }
}

/// Decoded stereo interleaved 16-bit PCM seamless loop buffer (zero runtime allocations).
pub struct MusicTrackBuffer {
    pub samples: Vec<i16>, // interleaved [L0, R0, L1, R1, ...]
    pub sample_rate: u32,
    pub frames: usize,
}

impl MusicTrackBuffer {
    /// Wrap-safe linear stereo interpolation across arbitrary playback rates (44.1 / 48 / 96 kHz).
    #[inline]
    pub fn sample_stereo_linear(&self, pos_frames: f64) -> (f32, f32) {
        if self.frames == 0 {
            return (0.0, 0.0);
        }
        let len_f = self.frames as f64;
        let wrapped = pos_frames.rem_euclid(len_f);
        let i0 = (wrapped as usize).min(self.frames - 1);
        let i1 = if i0 + 1 < self.frames { i0 + 1 } else { 0 };
        let frac = (wrapped - (i0 as f64)) as f32;
        let inv = 1.0 - frac;

        const SCALE: f32 = 1.0 / 32768.0;
        let b0 = i0 * 2;
        let b1 = i1 * 2;
        let l = (self.samples[b0] as f32 * inv + self.samples[b1] as f32 * frac) * SCALE;
        let r = (self.samples[b0 + 1] as f32 * inv + self.samples[b1 + 1] as f32 * frac) * SCALE;
        (l, r)
    }
}

/// Decode an in-memory Ogg Vorbis stream into an interleaved stereo `MusicTrackBuffer`.
pub fn decode_ogg_vorbis_stereo(bytes: &[u8]) -> Option<MusicTrackBuffer> {
    let mut reader = OggStreamReader::new(Cursor::new(bytes)).ok()?;
    let sr = reader.ident_hdr.audio_sample_rate.max(8_000);
    let ch = reader.ident_hdr.audio_channels as usize;
    if ch == 0 {
        return None;
    }

    let mut stereo = Vec::<i16>::with_capacity((sr as usize) * 64 * 2);
    while let Some(pkt) = reader.read_dec_packet_itl().ok()? {
        if ch == 2 {
            stereo.extend_from_slice(&pkt);
        } else if ch == 1 {
            for &s in &pkt {
                stereo.push(s);
                stereo.push(s);
            }
        } else {
            let frames = pkt.len() / ch;
            for f in 0..frames {
                let base = f * ch;
                stereo.push(pkt[base]);
                stereo.push(pkt[base + 1]);
            }
        }
    }

    let frames = stereo.len() / 2;
    if frames == 0 {
        return None;
    }
    stereo.shrink_to_fit();
    Some(MusicTrackBuffer {
        samples: stereo,
        sample_rate: sr,
        frames,
    })
}

/// Immutable decoded soundtrack bank shared atomically with the real-time audio callback.
pub struct MusicBank {
    pub tracks: [Option<MusicTrackBuffer>; MUSIC_TRACK_COUNT],
}

impl MusicBank {
    pub fn empty() -> Self {
        Self {
            tracks: [None, None, None, None],
        }
    }

    /// Decode all 4 Eurorack seamless tracks (checking optional `assets/music/<stem>.ogg` overrides on native first).
    pub fn load(override_dir: Option<&str>) -> Self {
        const ALL: [MusicTrack; MUSIC_TRACK_COUNT] = [
            MusicTrack::Menu,
            MusicTrack::FuldaSprawl,
            MusicTrack::BlackForest,
            MusicTrack::BlackoutAirfield,
        ];

        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut decoded: [Option<MusicTrackBuffer>; MUSIC_TRACK_COUNT] = [None, None, None, None];
            std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(MUSIC_TRACK_COUNT);
                for track in ALL {
                    handles.push(scope.spawn(move || {
                        let disk_bytes = override_dir.and_then(|dir| {
                            let p = Path::new(dir).join(format!("{}.ogg", track.file_stem()));
                            std::fs::read(p).ok()
                        });
                        if let Some(buf) = disk_bytes {
                            if let Some(tb) = decode_ogg_vorbis_stereo(&buf) {
                                return Some(tb);
                            }
                        }
                        decode_ogg_vorbis_stereo(track.embedded_ogg())
                    }));
                }
                for (slot, h) in decoded.iter_mut().zip(handles) {
                    *slot = h.join().ok().flatten();
                }
            });
            Self { tracks: decoded }
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = override_dir;
            let tracks = std::array::from_fn(|i| decode_ogg_vorbis_stereo(ALL[i].embedded_ogg()));
            Self { tracks }
        }
    }

    #[inline]
    pub fn get(&self, track: MusicTrack) -> Option<&MusicTrackBuffer> {
        self.tracks[track as usize].as_ref()
    }

    pub fn loaded_count(&self) -> usize {
        self.tracks.iter().filter(|t| t.is_some()).count()
    }
}

/// Perceptual C1 S-curve gain (`smoothstep(u)^1.5`): zero slope at both ends and
/// natural logarithmic-feeling decay/bloom with zero transcendental cost in callback.
#[inline]
fn smooth_perceptual(u: f32) -> f32 {
    let x = u.clamp(0.0, 1.0);
    let s = x * x * (3.0 - 2.0 * x);
    s * s.sqrt()
}

/// Real-time zero-allocation seamless soundtrack player with cinematic dip + distance-curtain transitions.
pub struct SoundtrackPlayer {
    out_rate: f64,
    active_track: MusicTrack,
    active_pos: f64,
    fade_gain: f32,
    fade_out_step: f32,
    fade_in_step: f32,
    breath_rem_frames: u32,
    breath_frames: u32,
    in_breath: bool,
    lp_min_alpha: f32,
    lp_l: f32,
    lp_r: f32,
    music_env: f32,
    env_step: f32,
    heat_smooth: f32,
    fallback: IndustrialMusic,
}

impl SoundtrackPlayer {
    pub fn new(out_sample_rate: u32) -> Self {
        let sr = out_sample_rate.max(8_000) as f64;
        // Subtle distance curtain low-pass floor (~1.35 kHz at fade bottom, transparent at 1.0)
        let lp_min_alpha = (1.0 - (-std::f64::consts::TAU * 1350.0 / sr).exp()) as f32;
        Self {
            out_rate: sr,
            active_track: MusicTrack::Menu,
            active_pos: 0.0,
            fade_gain: 0.0, // gentle cinematic bloom on initial game boot
            fade_out_step: (1.0 / (1.65 * sr)) as f32,
            fade_in_step: (1.0 / (1.45 * sr)) as f32,
            breath_rem_frames: 0,
            breath_frames: (0.35 * sr).round() as u32,
            in_breath: false,
            lp_min_alpha: lp_min_alpha.clamp(0.05, 0.95),
            lp_l: 0.0,
            lp_r: 0.0,
            music_env: 1.0,
            env_step: (1.0 / (0.32 * sr)) as f32, // 320 ms clickless mute/unmute S-curve
            heat_smooth: 0.25,
            fallback: IndustrialMusic::new(out_sample_rate),
        }
    }

    #[inline]
    fn sample_and_advance(
        bank: &MusicBank,
        track: MusicTrack,
        pos: &mut f64,
        out_rate: f64,
        fallback: &mut IndustrialMusic,
        heat: f32,
    ) -> (f32, f32) {
        if let Some(buf) = bank.get(track) {
            let sample = buf.sample_stereo_linear(*pos);
            let step = (buf.sample_rate as f64) / out_rate;
            let len_f = buf.frames as f64;
            let mut next = *pos + step;
            if next >= len_f {
                next -= len_f;
            }
            *pos = next;
            sample
        } else {
            fallback.next_frame(heat)
        }
    }

    /// Render one stereo `(L, R)` frame cleanly inside the audio callback (zero locks / zero allocs).
    #[inline]
    pub fn next_frame(
        &mut self,
        bank: &MusicBank,
        target_track: MusicTrack,
        music_enabled: bool,
        target_heat: f32,
    ) -> (f32, f32) {
        // Clickless enable/disable envelope
        let env_target = if music_enabled { 1.0f32 } else { 0.0f32 };
        if self.music_env < env_target {
            self.music_env = (self.music_env + self.env_step).min(1.0);
        } else if self.music_env > env_target {
            self.music_env = (self.music_env - self.env_step).max(0.0);
        }
        if self.music_env <= 1e-5 {
            if target_track != self.active_track {
                self.active_track = target_track;
                self.active_pos = 0.0;
            }
            self.fade_gain = 1.0;
            self.in_breath = false;
            self.breath_rem_frames = 0;
            self.lp_l = 0.0;
            self.lp_r = 0.0;
            return (0.0, 0.0);
        }

        // Smooth combat heat contour (subtle dynamic lift in heavy battle; constant clean gain on Menu)
        self.heat_smooth += (target_heat.clamp(0.0, 1.0) - self.heat_smooth) * (0.5 / self.out_rate as f32);

        // 3-stage glitch-proof scene transition:
        //   1) If target != active: glide fade_gain smoothly down to 0.0 (reversing cleanly if user returns!)
        //   2) At 0.0: hold a brief 350 ms atmospheric breath so keys & tempos never clash
        //   3) Switch active_track = target (pos = 0.0) and bloom smoothly back up to 1.0
        if self.in_breath {
            if self.breath_rem_frames > 0 {
                self.breath_rem_frames -= 1;
                return (0.0, 0.0);
            }
            self.in_breath = false;
            self.active_track = target_track;
            self.active_pos = 0.0;
            self.fade_gain = 0.0;
            self.lp_l = 0.0;
            self.lp_r = 0.0;
        } else if target_track != self.active_track {
            self.fade_gain = (self.fade_gain - self.fade_out_step).max(0.0);
            if self.fade_gain <= 0.0 {
                self.in_breath = true;
                self.breath_rem_frames = self.breath_frames;
                self.lp_l = 0.0;
                self.lp_r = 0.0;
                return (0.0, 0.0);
            }
        } else if self.fade_gain < 1.0 {
            self.fade_gain = (self.fade_gain + self.fade_in_step).min(1.0);
        }

        let (raw_l, raw_r) = Self::sample_and_advance(
            bank,
            self.active_track,
            &mut self.active_pos,
            self.out_rate,
            &mut self.fallback,
            self.heat_smooth,
        );

        let fade_amp = smooth_perceptual(self.fade_gain);
        let env_amp = smooth_perceptual(self.music_env);

        // Track 1-pole distance curtain continuously so starting a fade NEVER produces a step click
        let alpha = if self.fade_gain >= 0.9995 {
            1.0
        } else {
            let s = self.fade_gain * self.fade_gain;
            self.lp_min_alpha + (1.0 - self.lp_min_alpha) * s
        };
        self.lp_l += alpha * (raw_l - self.lp_l);
        self.lp_r += alpha * (raw_r - self.lp_r);

        let presence = if self.active_track == MusicTrack::Menu {
            1.0
        } else {
            0.90 + self.heat_smooth * 0.12
        };

        let g = env_amp * fade_amp * presence;
        (self.lp_l * g, self.lp_r * g)
    }
}

// ============================================================================
// Procedural Fallback Synth (`IndustrialMusic`) — used only when MusicBank is empty
// ============================================================================

const D2: f32 = 73.42;
const F2: f32 = 87.31;
const G2: f32 = 98.00;
const A2: f32 = 110.00;
const BB2: f32 = 116.54;
const C3: f32 = 130.81;
const D3: f32 = 146.83;

const D4: f32 = 293.66;
const F4: f32 = 349.23;
const G4: f32 = 392.00;
const A4: f32 = 440.00;
const C5: f32 = 523.25;

const BASS_SEQ: [f32; 32] = [
    D2, D2, D3, D2, D2, D2, F2, D2,  D2, D2, G2, D2, F2, D2, C3, A2,
    D2, D2, D3, D2, D2, D2, G2, F2,  BB2, BB2, A2, A2, G2, F2, C3, A2,
];

const LEAD_SEQ: [f32; 32] = [
    D4, 0.0, 0.0, F4, 0.0, 0.0, G4, 0.0,  A4, 0.0, G4, F4, 0.0, 0.0, D4, 0.0,
    D4, 0.0, F4, 0.0, G4, 0.0, A4, 0.0,   C5, 0.0, A4, 0.0, G4, F4, D4, 0.0,
];

const KICK_PAT:  [u8; 16] = [1, 0, 0, 0,  0, 0, 1, 0,  1, 0, 0, 0,  0, 1, 0, 0];
const SNARE_PAT: [u8; 16] = [0, 0, 0, 0,  1, 0, 0, 0,  0, 0, 0, 0,  1, 0, 0, 1];
const HAT_PAT:   [u8; 16] = [1, 1, 1, 1,  1, 1, 1, 1,  1, 1, 1, 1,  1, 1, 1, 1];

pub struct IndustrialMusic {
    sr: f32,
    step_samples: f32,
    step_pos: f32,
    step_idx: usize,
    intensity: f32,
    drone_ph1: f32,
    drone_ph2: f32,
    bass_ph: f32,
    bass_lp: f32,
    lead_ph: f32,
    lead_lp: f32,
    kick_t: f32,
    kick_ph: f32,
    snare_t: f32,
    hat_t: f32,
    rng: u32,
}

impl IndustrialMusic {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8000) as f32;
        let bpm = 118.0f32;
        let step_samples = sr * 60.0 / (bpm * 4.0);
        Self {
            sr,
            step_samples,
            step_pos: 0.0,
            step_idx: 0,
            intensity: 0.25,
            drone_ph1: 0.0,
            drone_ph2: 0.0,
            bass_ph: 0.0,
            bass_lp: 0.0,
            lead_ph: 0.0,
            lead_lp: 0.0,
            kick_t: 1.0,
            kick_ph: 0.0,
            snare_t: 1.0,
            hat_t: 1.0,
            rng: 0x1337_beef,
        }
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        ((x as i32) as f32) * (1.0 / 2_147_483_648.0)
    }

    #[inline]
    pub fn next_frame(&mut self, target_intensity: f32) -> (f32, f32) {
        self.intensity += (target_intensity.clamp(0.0, 1.0) - self.intensity) * (0.5 / self.sr);

        let inv_sr = 1.0 / self.sr;
        self.step_pos += 1.0;
        if self.step_pos >= self.step_samples {
            self.step_pos -= self.step_samples;
            self.step_idx = (self.step_idx + 1) & 31;
            let bar_step = self.step_idx & 15;
            if KICK_PAT[bar_step] != 0 {
                self.kick_t = 0.0;
                self.kick_ph = 0.0;
            }
            if SNARE_PAT[bar_step] != 0 {
                self.snare_t = 0.0;
            }
            if HAT_PAT[bar_step] != 0 {
                self.hat_t = 0.0;
            }
        }

        let step_frac = self.step_pos / self.step_samples;
        let inten = self.intensity;

        self.drone_ph1 = (self.drone_ph1 + D2 * inv_sr).fract();
        self.drone_ph2 = (self.drone_ph2 + (D2 * 1.503) * inv_sr).fract();
        let pad_l = (TAU * self.drone_ph1).sin() * 0.14 + (TAU * self.drone_ph2).sin() * 0.07;
        let pad_r = (TAU * (self.drone_ph1 + 0.18)).sin() * 0.14 + (TAU * (self.drone_ph2 + 0.31)).sin() * 0.07;

        let bass_gain = ((inten - 0.10) * 1.6).clamp(0.0, 1.0);
        let bass_freq = BASS_SEQ[self.step_idx];
        self.bass_ph = (self.bass_ph + bass_freq * inv_sr).fract();
        let saw = self.bass_ph * 2.0 - 1.0;
        let bass_env = (-step_frac * 4.5).exp();
        let bass_cut = (0.05 + 0.22 * bass_env * (0.5 + inten * 0.5)).min(0.45);
        self.bass_lp += bass_cut * (saw - self.bass_lp);
        let bass = (self.bass_lp * 2.1).tanh() * bass_env * 0.24 * bass_gain;

        let kick = if self.kick_t < 0.18 {
            let kt = self.kick_t;
            self.kick_t += inv_sr;
            let kf = 42.0 + 135.0 * (-kt * 38.0).exp();
            self.kick_ph += TAU * kf * inv_sr;
            self.kick_ph.sin() * (-kt * 16.0).exp() * 0.34 * bass_gain
        } else {
            0.0
        };

        let nz = self.noise();
        let hat = if self.hat_t < 0.045 {
            let ht = self.hat_t;
            self.hat_t += inv_sr;
            let accent = if (self.step_idx & 3) == 2 { 1.0 } else { 0.45 };
            nz * (-ht * 95.0).exp() * 0.09 * accent * bass_gain
        } else {
            0.0
        };

        let war_gain = ((inten - 0.45) * 2.2).clamp(0.0, 1.0);
        let snare = if self.snare_t < 0.14 && war_gain > 0.001 {
            let st = self.snare_t;
            self.snare_t += inv_sr;
            let tone = (TAU * 190.0 * st).sin() * (-st * 30.0).exp();
            ((nz * 0.8 + tone * 0.7) * 1.6).tanh() * (-st * 19.0).exp() * 0.22 * war_gain
        } else {
            0.0
        };

        let lead_freq = LEAD_SEQ[self.step_idx];
        let lead = if lead_freq > 1.0 && war_gain > 0.001 {
            self.lead_ph = (self.lead_ph + lead_freq * inv_sr).fract();
            let sq = if self.lead_ph < 0.38 { 1.0 } else { -1.0 };
            self.lead_lp += 0.18 * (sq - self.lead_lp);
            self.lead_lp * (-step_frac * 3.0).exp() * 0.11 * war_gain
        } else {
            self.lead_lp *= 0.995;
            0.0
        };

        let center = bass + kick + snare;
        let out_l = pad_l + center + hat * 0.75 + lead * 1.15;
        let out_r = pad_r + center + hat * 1.15 + lead * 0.80;
        (out_l, out_r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_all_four_seamless_eurorack_tracks() {
        let bank = MusicBank::load(Some("assets/music"));
        assert_eq!(bank.loaded_count(), MUSIC_TRACK_COUNT);
        let expected = [
            (MusicTrack::Menu, 3_456_000usize),
            (MusicTrack::FuldaSprawl, 2_764_800usize),
            (MusicTrack::BlackForest, 2_880_000usize),
            (MusicTrack::BlackoutAirfield, 3_072_000usize),
        ];
        for (track, exp_frames) in expected {
            let buf = bank.get(track).expect("track decoded");
            assert_eq!(buf.sample_rate, 48_000, "{track:?} sample rate");
            assert_eq!(buf.frames, exp_frames, "{track:?} exact seamless loop frame count");
            let (end_l, end_r) = buf.sample_stereo_linear((buf.frames - 1) as f64);
            let (start_l, start_r) = buf.sample_stereo_linear(0.0);
            assert!(
                (end_l - start_l).abs() < 0.05 && (end_r - start_r).abs() < 0.05,
                "{track:?} seam jump too large: L={} R={}",
                (end_l - start_l).abs(),
                (end_r - start_r).abs()
            );
        }

        // Verify cinematic dip-and-bloom transitions across Menu -> Fulda -> BlackForest -> Airfield
        // including zero click discontinuities at every state edge and glitch-free mid-fade reversal!
        let mut player = SoundtrackPlayer::new(48_000);
        let mut prev_l = 0.0f32;
        let mut prev_r = 0.0f32;
        let mut max_edge_jump = 0.0f32;

        for track in [
            MusicTrack::Menu,
            MusicTrack::FuldaSprawl,
            MusicTrack::BlackForest,
            MusicTrack::BlackoutAirfield,
        ] {
            let mut saw_breath_silence = track == MusicTrack::Menu;
            let mut prev_in_breath = player.in_breath;
            let mut tail_rms = 0.0f64;
            let total = 48_000 * 4; // 4.0 s covers full 1.65s fade-out + 0.35s breath + 1.45s fade-in + settle
            let settle_start = total - 24_000;
            for i in 0..total {
                let is_switch_edge = i == 0;
                let (l, r) = player.next_frame(&bank, track, true, 0.65);
                assert!(l.is_finite() && r.is_finite());
                assert!(l.abs() <= 1.5 && r.abs() <= 1.5);
                let breath_edge = player.in_breath != prev_in_breath;
                prev_in_breath = player.in_breath;
                if is_switch_edge || breath_edge {
                    max_edge_jump = max_edge_jump.max((l - prev_l).abs()).max((r - prev_r).abs());
                }
                prev_l = l;
                prev_r = r;
                if l == 0.0 && r == 0.0 && i > 48_000 {
                    saw_breath_silence = true;
                }
                if i >= settle_start {
                    tail_rms += (l as f64) * (l as f64) + (r as f64) * (r as f64);
                }
            }
            assert_eq!(player.active_track, track, "failed to reach target {track:?}");
            assert!(saw_breath_silence, "{track:?} transition did not pass through clean breath silence");
            tail_rms = (tail_rms / (24_000.0 * 2.0)).sqrt();
            assert!(tail_rms > 0.015, "{track:?} unexpectedly quiet after fade-in: rms={tail_rms}");
        }

        // Rapid mid-fade reversal test: start fading Airfield -> Menu for 0.6s, then reverse back to Airfield
        for i in 0..28_800 {
            let (l, r) = player.next_frame(&bank, MusicTrack::Menu, true, 0.5);
            if i == 0 {
                max_edge_jump = max_edge_jump.max((l - prev_l).abs()).max((r - prev_r).abs());
            }
            prev_l = l;
            prev_r = r;
        }
        assert_eq!(player.active_track, MusicTrack::BlackoutAirfield);
        for i in 0..48_000 {
            let (l, r) = player.next_frame(&bank, MusicTrack::BlackoutAirfield, true, 0.5);
            if i == 0 {
                max_edge_jump = max_edge_jump.max((l - prev_l).abs()).max((r - prev_r).abs());
            }
            prev_l = l;
            prev_r = r;
        }
        assert!(
            max_edge_jump < 0.05,
            "transition state-edge click detected: max_edge_jump = {max_edge_jump}"
        );
    }
}
