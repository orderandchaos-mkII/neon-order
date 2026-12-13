// ============================================================================
// NEON ORDER (Rust) — Real-Time Reactive Industrial Synthwave Music Engine
// Inspired by Frank Klepacki (C&C Red Alert / Tiberian Sun) & D.O.R.F.
// Runs 100% allocation-free on the real-time cpal audio callback thread with
// 3 smoothly crossfading battlefield intensity layers (Recon -> Skirmish -> War).
// ============================================================================

use std::f32::consts::TAU;

// D-minor industrial bass & lead pitch frequencies (Hz)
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

// 32-step (2-bar @ 16th note, 118 BPM) driving industrial C&C bass riff
const BASS_SEQ: [f32; 32] = [
    D2, D2, D3, D2, D2, D2, F2, D2,  D2, D2, G2, D2, F2, D2, C3, A2,
    D2, D2, D3, D2, D2, D2, G2, F2,  BB2, BB2, A2, A2, G2, F2, C3, A2,
];

// Heavy combat synth lead riff (0.0 = rest)
const LEAD_SEQ: [f32; 32] = [
    D4, 0.0, 0.0, F4, 0.0, 0.0, G4, 0.0,  A4, 0.0, G4, F4, 0.0, 0.0, D4, 0.0,
    D4, 0.0, F4, 0.0, G4, 0.0, A4, 0.0,   C5, 0.0, A4, 0.0, G4, F4, D4, 0.0,
];

// Industrial breakbeat patterns (16 steps/bar)
const KICK_PAT:  [u8; 16] = [1, 0, 0, 0,  0, 0, 1, 0,  1, 0, 0, 0,  0, 1, 0, 0];
const SNARE_PAT: [u8; 16] = [0, 0, 0, 0,  1, 0, 0, 0,  0, 0, 0, 0,  1, 0, 0, 1];
const HAT_PAT:   [u8; 16] = [1, 1, 1, 1,  1, 1, 1, 1,  1, 1, 1, 1,  1, 1, 1, 1];

pub struct IndustrialMusic {
    sr: f32,
    step_samples: f32,
    step_pos: f32,
    step_idx: usize,
    intensity: f32, // smoothed 0.0..1.0

    // Oscillators & filters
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
        let step_samples = sr * 60.0 / (bpm * 4.0); // 16th note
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

    /// Generate one stereo `(left, right)` sample frame cleanly inside the audio callback.
    #[inline]
    pub fn next_frame(&mut self, target_intensity: f32) -> (f32, f32) {
        // Smooth intensity transitions over ~2 seconds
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

        // Layer 0 (Always on): Dark detuned cyberpunk industrial drone pad (stereo spread!)
        self.drone_ph1 = (self.drone_ph1 + D2 * inv_sr).fract();
        self.drone_ph2 = (self.drone_ph2 + (D2 * 1.503) * inv_sr).fract(); // detuned 5th
        let pad_l = (TAU * self.drone_ph1).sin() * 0.14 + (TAU * self.drone_ph2).sin() * 0.07;
        let pad_r = (TAU * (self.drone_ph1 + 0.18)).sin() * 0.14 + (TAU * (self.drone_ph2 + 0.31)).sin() * 0.07;

        // Layer 1 (Skirmish >= 0.15): Rolling 16th-note sawtooth industrial bassline
        let bass_gain = ((inten - 0.10) * 1.6).clamp(0.0, 1.0);
        let bass_freq = BASS_SEQ[self.step_idx];
        self.bass_ph = (self.bass_ph + bass_freq * inv_sr).fract();
        let saw = self.bass_ph * 2.0 - 1.0;
        let bass_env = (-step_frac * 4.5).exp();
        let bass_cut = (0.05 + 0.22 * bass_env * (0.5 + inten * 0.5)).min(0.45);
        self.bass_lp += bass_cut * (saw - self.bass_lp);
        let bass = (self.bass_lp * 2.1).tanh() * bass_env * 0.24 * bass_gain;

        // Kick drum (Layer 1+)
        let kick = if self.kick_t < 0.18 {
            let kt = self.kick_t;
            self.kick_t += inv_sr;
            let kf = 42.0 + 135.0 * (-kt * 38.0).exp();
            self.kick_ph += TAU * kf * inv_sr;
            self.kick_ph.sin() * (-kt * 16.0).exp() * 0.34 * bass_gain
        } else {
            0.0
        };

        // Metallic industrial hi-hat (Layer 1+)
        let nz = self.noise();
        let hat = if self.hat_t < 0.045 {
            let ht = self.hat_t;
            self.hat_t += inv_sr;
            let accent = if (self.step_idx & 3) == 2 { 1.0 } else { 0.45 };
            nz * (-ht * 95.0).exp() * 0.09 * accent * bass_gain
        } else {
            0.0
        };

        // Layer 2 (Full Combat >= 0.48): Distorted industrial snare + driving cyber-lead!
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
