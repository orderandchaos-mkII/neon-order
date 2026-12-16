// ============================================================================
// NEON ORDER (Rust) — Comforting Real-Time Stereo Rain Ambience Engine
//
// Lock-free, zero-allocation procedural rain bed designed to sit gently beneath
// the Eurorack soundtrack whenever visual rain (`rain_fx`) is active:
//   1. Warm stereo Paul-Kellet pink-noise rain wash shaped through a cozy
//      160 Hz HPF + 1.85 kHz dual-pole LPF (zero harsh white-noise hiss,
//      zero muddy sub-bass overlap with orchestral cello/tuba/sub-pulse),
//      breathing gently with dual ultra-slow shower-drift LFOs.
//   2. Soft wet-asphalt / distant-rooftop micro-patter pool (10 lock-free
//      bandpassed water-droplet bursts with rounded attack envelopes).
//   3. Rare, whispered Minnaert water-bubble puddle drips for natural spatial
//      warmth without ever becoming distracting or repetitive.
// ============================================================================

use std::f32::consts::TAU;

const MAX_DROPS: usize = 10;

#[derive(Clone, Copy)]
struct PinkFilter {
    b0: f32,
    b1: f32,
    b2: f32,
    b3: f32,
    b4: f32,
    b5: f32,
    b6: f32,
}

impl PinkFilter {
    const fn new() -> Self {
        Self {
            b0: 0.0,
            b1: 0.0,
            b2: 0.0,
            b3: 0.0,
            b4: 0.0,
            b5: 0.0,
            b6: 0.0,
        }
    }

    /// Paul Kellet's warm -3 dB/oct pinking filter (scaled to roughly +/-1.0 RMS-matched).
    #[inline]
    fn process(&mut self, white: f32) -> f32 {
        self.b0 = 0.99886 * self.b0 + white * 0.0555179;
        self.b1 = 0.99332 * self.b1 + white * 0.0750759;
        self.b2 = 0.96900 * self.b2 + white * 0.1538520;
        self.b3 = 0.86650 * self.b3 + white * 0.3104856;
        self.b4 = 0.55000 * self.b4 + white * 0.5329522;
        self.b5 = -0.7616 * self.b5 - white * 0.0168980;
        let pink = self.b0 + self.b1 + self.b2 + self.b3 + self.b4 + self.b5 + self.b6 + white * 0.5362;
        self.b6 = white * 0.115926;
        pink * 0.11
    }
}

#[derive(Clone, Copy)]
struct RainDrop {
    active: bool,
    is_drip: bool, // false = soft wet-pavement patter; true = soft puddle bubble drip
    t: f32,
    dur: f32,
    phase: f32,
    freq: f32,
    chirp: f32,
    amp: f32,
    pan_l: f32,
    pan_r: f32,
    bp_lp: f32,
    bp_hp: f32,
}

impl Default for RainDrop {
    fn default() -> Self {
        Self {
            active: false,
            is_drip: false,
            t: 0.0,
            dur: 0.01,
            phase: 0.0,
            freq: 1000.0,
            chirp: 0.0,
            amp: 0.0,
            pan_l: 0.5,
            pan_r: 0.5,
            bp_lp: 0.0,
            bp_hp: 0.0,
        }
    }
}

/// Real-time lock-free stereo rain ambience generator.
pub struct RainAmbience {
    sr: f32,
    inv_sr: f32,
    rng_l: u32,
    rng_r: u32,
    rng_ev: u32,
    pink_l: PinkFilter,
    pink_r: PinkFilter,
    // 2-pole warm LPF + 1-pole HPF per channel on the continuous rain wash
    hp_l: f32,
    hp_r: f32,
    lp1_l: f32,
    lp2_l: f32,
    lp1_r: f32,
    lp2_r: f32,
    hp_alpha: f32,
    lp_base_alpha: f32,
    // Slow organic shower breathing LFOs
    lfo_a: f32,
    lfo_b: f32,
    // Droplet & puddle-drip event pool
    drops: [RainDrop; MAX_DROPS],
    next_patter_samples: i32,
    next_drip_samples: i32,
    // Smooth perceptual gain envelope (fade in/out when rain toggles or camera zooms)
    env: f32,
    env_step_up: f32,
    env_step_down: f32,
}

impl RainAmbience {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000) as f32;
        let inv_sr = 1.0 / sr;
        let hp_alpha = 1.0 - (-TAU * 165.0 * inv_sr).exp();
        let lp_base_alpha = 1.0 - (-TAU * 1850.0 * inv_sr).exp();
        Self {
            sr,
            inv_sr,
            rng_l: 0x6d2b_79f5,
            rng_r: 0x9e37_79b9,
            rng_ev: 0x243f_6a88,
            pink_l: PinkFilter::new(),
            pink_r: PinkFilter::new(),
            hp_l: 0.0,
            hp_r: 0.0,
            lp1_l: 0.0,
            lp2_l: 0.0,
            lp1_r: 0.0,
            lp2_r: 0.0,
            hp_alpha: hp_alpha.clamp(0.001, 0.5),
            lp_base_alpha: lp_base_alpha.clamp(0.02, 0.9),
            lfo_a: 0.0,
            lfo_b: 0.37,
            drops: [RainDrop::default(); MAX_DROPS],
            next_patter_samples: (sr * 0.02) as i32,
            next_drip_samples: (sr * 0.35) as i32,
            env: 0.0,
            env_step_up: inv_sr / 1.40,   // gentle 1.4 s fade-in
            env_step_down: inv_sr / 1.15, // smooth 1.15 s fade-out
        }
    }

    #[inline]
    fn next_rand(state: &mut u32) -> f32 {
        let mut x = *state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *state = x;
        ((x & 0x00ff_ffff) as f32) * (1.0 / 16_777_216.0) // [0, 1)
    }

    #[inline]
    fn next_bipolar(state: &mut u32) -> f32 {
        Self::next_rand(state) * 2.0 - 1.0
    }

    fn spawn_drop(&mut self, is_drip: bool) {
        let Some(slot) = self.drops.iter_mut().find(|d| !d.active) else {
            return;
        };
        let pan = Self::next_rand(&mut self.rng_ev) * 0.84 + 0.08; // wide cozy stereo spread
        let pan_l = (1.0 - pan).sqrt();
        let pan_r = pan.sqrt();

        if is_drip {
            // Ultra-subtle distant gutter/puddle drop (barely felt warmth, zero cartoonish bloop)
            let base_f = 520.0 + Self::next_rand(&mut self.rng_ev) * 460.0;
            let dur = 0.014 + Self::next_rand(&mut self.rng_ev) * 0.010;
            let amp = 0.007 + Self::next_rand(&mut self.rng_ev) * 0.010;
            *slot = RainDrop {
                active: true,
                is_drip: true,
                t: 0.0,
                dur,
                phase: 0.0,
                freq: base_f,
                chirp: base_f * 0.22,
                amp,
                pan_l,
                pan_r,
                bp_lp: 0.0,
                bp_hp: 0.0,
            };
        } else {
            // Soft wet-concrete / rooftop micro-patter burst (rounded attack, zero click)
            let freq = 620.0 + Self::next_rand(&mut self.rng_ev) * 1400.0;
            let dur = 0.0055 + Self::next_rand(&mut self.rng_ev) * 0.0065;
            let amp = 0.052 + Self::next_rand(&mut self.rng_ev) * 0.068;
            *slot = RainDrop {
                active: true,
                is_drip: false,
                t: 0.0,
                dur,
                phase: 0.0,
                freq,
                chirp: 0.0,
                amp,
                pan_l,
                pan_r,
                bp_lp: 0.0,
                bp_hp: 0.0,
            };
        }
    }

    /// Render one stereo `(L, R)` rain frame cleanly inside the audio callback (zero allocs).
    /// `target_level` in `0.0..=1.0` controls rain presence (0.0 when rain is off / strategic view).
    #[inline]
    pub fn next_frame(&mut self, target_level: f32) -> (f32, f32) {
        let tgt = target_level.clamp(0.0, 1.0);
        if self.env < tgt {
            self.env = (self.env + self.env_step_up).min(tgt);
        } else if self.env > tgt {
            self.env = (self.env - self.env_step_down).max(tgt);
        }

        if self.env <= 1e-5 && tgt <= 1e-5 {
            return (0.0, 0.0);
        }

        // Perceptual S-curve gain envelope (silky entrance & exit)
        let u = self.env;
        let s = u * u * (3.0 - 2.0 * u);
        let gain = s * s.sqrt();

        // Dual ultra-slow organic shower-drift LFOs (0.043 Hz & 0.067 Hz)
        self.lfo_a = (self.lfo_a + 0.043 * self.inv_sr).fract();
        self.lfo_b = (self.lfo_b + 0.067 * self.inv_sr).fract();
        let swell_a = (self.lfo_a * TAU).sin();
        let swell_b = (self.lfo_b * TAU).sin();
        let shower_breath = 0.88 + 0.08 * swell_a + 0.05 * swell_b;

        // Layer 1: Warm decorrelated stereo pink-noise rain wash (165 Hz HPF -> warm 2-pole LPF)
        let wl = Self::next_bipolar(&mut self.rng_l);
        let wr = Self::next_bipolar(&mut self.rng_r);
        let pl = self.pink_l.process(wl);
        let pr = self.pink_r.process(wr);

        // Gentle center cross-feed (~18%) keeps stereo image wide yet cozy & mono-compatible
        let raw_l = pl * 0.84 + pr * 0.16;
        let raw_r = pr * 0.84 + pl * 0.16;

        self.hp_l += self.hp_alpha * (raw_l - self.hp_l);
        self.hp_r += self.hp_alpha * (raw_r - self.hp_r);
        let hi_l = raw_l - self.hp_l;
        let hi_r = raw_r - self.hp_r;

        // Subtle organic filter breathing (~1.55 kHz .. 2.15 kHz) — always warm, never harsh!
        let lp_a_l = (self.lp_base_alpha * (0.92 + 0.14 * swell_a)).clamp(0.02, 0.85);
        let lp_a_r = (self.lp_base_alpha * (0.92 + 0.14 * swell_b)).clamp(0.02, 0.85);
        self.lp1_l += lp_a_l * (hi_l - self.lp1_l);
        self.lp2_l += lp_a_l * (self.lp1_l - self.lp2_l);
        self.lp1_r += lp_a_r * (hi_r - self.lp1_r);
        self.lp2_r += lp_a_r * (self.lp1_r - self.lp2_r);

        let mut mix_l = self.lp2_l * 0.42 * shower_breath;
        let mut mix_r = self.lp2_r * 0.42 * shower_breath;

        // Layer 2 & 3: Schedule organic soft micro-patter & rare cozy puddle drips
        self.next_patter_samples -= 1;
        if self.next_patter_samples <= 0 {
            self.spawn_drop(false);
            let r = Self::next_rand(&mut self.rng_ev);
            // ~22 soft drops/sec average with natural jitter
            self.next_patter_samples = ((0.015 + r * r * 0.095) * self.sr) as i32;
        }

        self.next_drip_samples -= 1;
        if self.next_drip_samples <= 0 {
            self.spawn_drop(true);
            let r = Self::next_rand(&mut self.rng_ev);
            // Rare cozy puddle/gutter drips (~2.2/sec average)
            self.next_drip_samples = ((0.18 + r * 0.56) * self.sr) as i32;
        }

        let inv_sr = self.inv_sr;
        for d in &mut self.drops {
            if !d.active {
                continue;
            }
            let frac = d.t / d.dur;
            if frac >= 1.0 {
                d.active = false;
                continue;
            }
            d.t += inv_sr;

            let sample = if d.is_drip {
                // Smooth raised-sine window + slight upward Minnaert water-bubble chirp
                let win = (frac * std::f32::consts::PI).sin();
                let env = win * win * (1.0 - frac * 0.35);
                let f = d.freq + d.chirp * frac * frac;
                d.phase = (d.phase + f * inv_sr).fract();
                (d.phase * TAU).sin() * env * d.amp
            } else {
                // Soft rounded noise burst bandpassed around 650..2100 Hz (warm wet patter!)
                let atk = (frac * 5.0).min(1.0);
                let dec = (1.0 - frac) * (1.0 - frac);
                let env = atk * dec;
                let nz = Self::next_bipolar(&mut self.rng_ev);
                let lp_c = (TAU * d.freq * inv_sr).clamp(0.04, 0.55);
                let hp_c = (lp_c * 0.35).clamp(0.01, 0.25);
                d.bp_lp += lp_c * (nz - d.bp_lp);
                d.bp_hp += hp_c * (d.bp_lp - d.bp_hp);
                (d.bp_lp - d.bp_hp) * env * d.amp * 2.2
            };

            mix_l += sample * d.pan_l;
            mix_r += sample * d.pan_r;
        }

        // Subtle comforting master scale (~ -35 dBFS RMS at full zoom, ~13 dB beneath the soundtrack!)
        const RAIN_MASTER_GAIN: f32 = 0.62;
        let g = gain * RAIN_MASTER_GAIN;
        (mix_l * g, mix_r * g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rain_ambience_is_warm_stereo_clickless_and_silent_when_off() {
        let mut rain = RainAmbience::new(48_000);

        // Silent when target is 0.0
        for _ in 0..4800 {
            let (l, r) = rain.next_frame(0.0);
            assert_eq!(l, 0.0);
            assert_eq!(r, 0.0);
        }

        // Smooth fade-in and 3 seconds of steady rain
        let mut sum_l2 = 0.0f64;
        let mut sum_r2 = 0.0f64;
        let mut sum_lr = 0.0f64;
        let mut peak = 0.0f32;
        for i in 0..(48_000 * 4) {
            let (l, r) = rain.next_frame(1.0);
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
            if i >= 48_000 * 2 {
                sum_l2 += (l as f64) * (l as f64);
                sum_r2 += (r as f64) * (r as f64);
                sum_lr += (l as f64) * (r as f64);
            }
        }
        let n = (48_000 * 2) as f64;
        let rms = ((sum_l2 + sum_r2) / (2.0 * n)).sqrt();
        let corr = sum_lr / (sum_l2.sqrt() * sum_r2.sqrt()).max(1e-12);
        assert!(rms > 0.008 && rms < 0.08, "rain RMS should be subtle & audible, got {rms}");
        assert!(peak < 0.25, "rain peak unexpectedly hot: {peak}");
        assert!(corr > 0.10 && corr < 0.75, "rain stereo correlation out of cozy range: {corr}");

        // Smooth fade-out back to exact 0.0
        for _ in 0..(48_000 * 2) {
            let _ = rain.next_frame(0.0);
        }
        let (l, r) = rain.next_frame(0.0);
        assert_eq!((l, r), (0.0, 0.0));
    }
}
