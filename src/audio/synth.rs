// ============================================================================
// NEON ORDER (Rust) — Procedural D.O.R.F. / C&C Cyberpunk DSP Soundbank
// + Minimal PCM WAV Loader (16-bit PCM mono/stereo override from assets/sfx/)
// ============================================================================

use std::f32::consts::TAU;
use std::path::Path;

pub const SYNTH_RATE: u32 = 44_100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum SfxId {
    SmallArms = 0,
    Autocannon = 1,
    RailCannon = 2,
    HeatRocket = 3,
    EmpPhase = 4,
    FlakAA = 5,
    HitImpact = 6,
    ArmorBounce = 7,
    EraBlock = 8,
    ExplosionSmall = 9,
    ExplosionHeavy = 10,
    BuildingCollapse = 11,
    JetpackTakeoff = 12,
    JetpackLand = 13,
    PhaseBlink = 14,
    SmokePop = 15,
    UnloadDrop = 16,
    UiSelect = 17,
    UiOrder = 18,
    UiSpawn = 19,
    UiAlert = 20,
}

pub const SFX_COUNT: usize = 21;

#[derive(Clone, Copy)]
pub struct SfxPolicy {
    pub priority: u8,       // higher wins voice stealing (0..10)
    pub max_polyphony: u8,  // concurrent voices per class (anti-clipping for 300+ units!)
    pub min_cooldown_ms: u32,
    pub base_gain: f32,
    pub pitch_jitter: f32,  // +/- pitch variation
    pub file_stem: &'static str,
}

pub const SFX_POLICIES: [SfxPolicy; SFX_COUNT] = [
    SfxPolicy { priority: 2, max_polyphony: 6, min_cooldown_ms: 32, base_gain: 0.28, pitch_jitter: 0.08, file_stem: "small_arms" },
    SfxPolicy { priority: 4, max_polyphony: 5, min_cooldown_ms: 48, base_gain: 0.36, pitch_jitter: 0.06, file_stem: "autocannon" },
    SfxPolicy { priority: 6, max_polyphony: 4, min_cooldown_ms: 65, base_gain: 0.56, pitch_jitter: 0.05, file_stem: "rail_cannon" },
    SfxPolicy { priority: 5, max_polyphony: 4, min_cooldown_ms: 55, base_gain: 0.42, pitch_jitter: 0.06, file_stem: "heat_rocket" },
    SfxPolicy { priority: 5, max_polyphony: 4, min_cooldown_ms: 50, base_gain: 0.40, pitch_jitter: 0.07, file_stem: "emp_phase" },
    SfxPolicy { priority: 4, max_polyphony: 4, min_cooldown_ms: 45, base_gain: 0.34, pitch_jitter: 0.08, file_stem: "flak_aa" },
    SfxPolicy { priority: 1, max_polyphony: 5, min_cooldown_ms: 35, base_gain: 0.22, pitch_jitter: 0.12, file_stem: "hit_impact" },
    SfxPolicy { priority: 5, max_polyphony: 4, min_cooldown_ms: 60, base_gain: 0.44, pitch_jitter: 0.10, file_stem: "armor_bounce" },
    SfxPolicy { priority: 6, max_polyphony: 3, min_cooldown_ms: 70, base_gain: 0.50, pitch_jitter: 0.06, file_stem: "era_block" },
    SfxPolicy { priority: 7, max_polyphony: 5, min_cooldown_ms: 55, base_gain: 0.52, pitch_jitter: 0.09, file_stem: "explosion_small" },
    SfxPolicy { priority: 8, max_polyphony: 4, min_cooldown_ms: 85, base_gain: 0.72, pitch_jitter: 0.07, file_stem: "explosion_heavy" },
    SfxPolicy { priority: 9, max_polyphony: 2, min_cooldown_ms: 140, base_gain: 0.76, pitch_jitter: 0.05, file_stem: "building_collapse" },
    SfxPolicy { priority: 6, max_polyphony: 3, min_cooldown_ms: 80, base_gain: 0.45, pitch_jitter: 0.06, file_stem: "jetpack_takeoff" },
    SfxPolicy { priority: 7, max_polyphony: 3, min_cooldown_ms: 80, base_gain: 0.54, pitch_jitter: 0.06, file_stem: "jetpack_land" },
    SfxPolicy { priority: 7, max_polyphony: 3, min_cooldown_ms: 80, base_gain: 0.52, pitch_jitter: 0.06, file_stem: "phase_blink" },
    SfxPolicy { priority: 5, max_polyphony: 3, min_cooldown_ms: 90, base_gain: 0.44, pitch_jitter: 0.06, file_stem: "smoke_pop" },
    SfxPolicy { priority: 5, max_polyphony: 3, min_cooldown_ms: 90, base_gain: 0.42, pitch_jitter: 0.05, file_stem: "unload_drop" },
    SfxPolicy { priority: 10, max_polyphony: 2, min_cooldown_ms: 30, base_gain: 0.34, pitch_jitter: 0.02, file_stem: "ui_select" },
    SfxPolicy { priority: 10, max_polyphony: 2, min_cooldown_ms: 35, base_gain: 0.38, pitch_jitter: 0.02, file_stem: "ui_order" },
    SfxPolicy { priority: 10, max_polyphony: 2, min_cooldown_ms: 40, base_gain: 0.44, pitch_jitter: 0.01, file_stem: "ui_spawn" },
    SfxPolicy { priority: 10, max_polyphony: 2, min_cooldown_ms: 50, base_gain: 0.46, pitch_jitter: 0.00, file_stem: "ui_alert" },
];

pub struct SoundBank {
    pub buffers: Vec<Vec<f32>>,
    pub sample_rate: u32,
}

struct Rng(u32);
impl Rng {
    #[inline]
    fn next_f32(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        ((x as i32) as f32) * (1.0 / 2_147_483_648.0)
    }
}

impl SoundBank {
    /// Build complete pre-baked DSP soundbank (checking `assets/sfx/<name>.wav` overrides first).
    pub fn build(override_dir: Option<&str>) -> Self {
        let mut buffers = Vec::with_capacity(SFX_COUNT);
        for id in 0..SFX_COUNT {
            let loaded = override_dir.and_then(|dir| {
                let p = Path::new(dir).join(format!("{}.wav", SFX_POLICIES[id].file_stem));
                load_wav_mono(&p)
            });
            let buf = loaded.unwrap_or_else(|| synth_sfx(id));
            buffers.push(buf);
        }
        Self { buffers, sample_rate: SYNTH_RATE }
    }
}

/// Minimal standard 16-bit PCM WAV file loader (downmixes stereo -> mono, resamples if needed).
#[cfg(target_arch = "wasm32")]
pub fn load_wav_mono(_path: &Path) -> Option<Vec<f32>> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_wav_mono(path: &Path) -> Option<Vec<f32>> {
    let data = std::fs::read(path).ok()?;
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut channels = 1u16;
    let mut sample_rate = SYNTH_RATE;
    let mut bits_per_sample = 16u16;
    let mut pcm_bytes: Option<&[u8]> = None;

    while pos + 8 <= data.len() {
        let cid = &data[pos..pos + 4];
        let clen = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]) as usize;
        let body_start = pos + 8;
        let body_end = (body_start + clen).min(data.len());
        if cid == b"fmt " && clen >= 16 {
            let fmt = u16::from_le_bytes([data[body_start], data[body_start + 1]]);
            if fmt != 1 { return None; } // PCM only
            channels = u16::from_le_bytes([data[body_start + 2], data[body_start + 3]]);
            sample_rate = u32::from_le_bytes([data[body_start + 4], data[body_start + 5], data[body_start + 6], data[body_start + 7]]);
            bits_per_sample = u16::from_le_bytes([data[body_start + 14], data[body_start + 15]]);
        } else if cid == b"data" {
            pcm_bytes = Some(&data[body_start..body_end]);
            break;
        }
        pos = body_end + (clen & 1);
    }

    let raw = pcm_bytes?;
    if bits_per_sample != 16 || channels == 0 { return None; }
    let stride = (channels as usize) * 2;
    let frames = raw.len() / stride;
    let mut mono = Vec::with_capacity(frames);
    for f in 0..frames {
        let mut acc = 0.0f32;
        for c in 0..(channels as usize) {
            let o = f * stride + c * 2;
            let s = i16::from_le_bytes([raw[o], raw[o + 1]]) as f32 / 32768.0;
            acc += s;
        }
        mono.push(acc / (channels as f32));
    }
    if sample_rate == SYNTH_RATE || mono.is_empty() {
        return Some(mono);
    }
    // Linear resample to SYNTH_RATE
    let ratio = sample_rate as f64 / SYNTH_RATE as f64;
    let out_len = ((mono.len() as f64) / ratio).max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = (i as f64) * ratio;
        let i0 = (src as usize).min(mono.len() - 1);
        let i1 = (i0 + 1).min(mono.len() - 1);
        let frac = (src - (i0 as f64)) as f32;
        out.push(mono[i0] * (1.0 - frac) + mono[i1] * frac);
    }
    Some(out)
}

fn normalize_and_fade(buf: &mut [f32], peak_target: f32) {
    let mut peak = 0.001f32;
    for &s in buf.iter() { peak = peak.max(s.abs()); }
    let gain = peak_target / peak;
    for s in buf.iter_mut() { *s = (*s * gain).tanh(); }
    let fade = 64.min(buf.len());
    let n = buf.len();
    for i in 0..fade {
        let t = (i as f32) / (fade as f32);
        buf[n - 1 - i] *= t;
    }
}

fn synth_sfx(id: usize) -> Vec<f32> {
    let sr = SYNTH_RATE as f32;
    let mut rng = Rng(0x9e37_79b9u32.wrapping_mul((id as u32) + 17));

    let mut out = match id {
        // 0: SmallArms — crisp 3-shot cyberpunk bullpup burst
        0 => {
            let n = (0.20 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut lp = 0.0f32;
            for shot in 0..3 {
                let start = ((shot as f32) * 0.052 * sr) as usize;
                let len = (0.048 * sr) as usize;
                for k in 0..len {
                    if start + k >= n { break; }
                    let t = (k as f32) / sr;
                    let env = (-t * 78.0).exp();
                    let body = (TAU * (240.0 * (-t * 25.0).exp() + 90.0) * t).sin() * (-t * 90.0).exp();
                    let noise = rng.next_f32();
                    lp += 0.35 * (noise - lp);
                    let hp = noise - lp;
                    b[start + k] += (body * 0.65 + hp * 0.75) * env;
                }
            }
            b
        }
        // 1: Autocannon — chunky 30mm metallic THUNK-THUNK burst
        1 => {
            let n = (0.26 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut lp = 0.0f32;
            for shot in 0..2 {
                let start = ((shot as f32) * 0.095 * sr) as usize;
                let len = (0.14 * sr) as usize;
                let mut ph = 0.0f32;
                for k in 0..len {
                    if start + k >= n { break; }
                    let t = (k as f32) / sr;
                    let f = 58.0 + 185.0 * (-t * 36.0).exp();
                    ph += TAU * f / sr;
                    let punch = ph.sin() * (-t * 24.0).exp();
                    let clank = (TAU * 920.0 * t).sin() * (-t * 85.0).exp() * 0.35;
                    let nz = rng.next_f32();
                    lp += 0.22 * (nz - lp);
                    b[start + k] += (punch * 0.95 + lp * 0.70 * (-t * 32.0).exp() + clank).tanh();
                }
            }
            b
        }
        // 2: RailCannon — massive Vanguard Strider electromagnetic CRACK + sub-bass boom!
        2 => {
            let n = (0.48 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut ph = 0.0f32;
            let mut ph2 = 0.0f32;
            let mut lp = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                let f_sub = 36.0 + 170.0 * (-t * 22.0).exp();
                ph += TAU * f_sub / sr;
                let f_rail = 320.0 + 2600.0 * (-t * 48.0).exp();
                ph2 += TAU * f_rail / sr;
                let sub = ph.sin() * (-t * 7.5).exp();
                let rail = (ph2.sin() + (ph2 * 2.0).sin() * 0.4) * (-t * 26.0).exp();
                let nz = rng.next_f32();
                lp += 0.14 * (nz - lp);
                let blast = lp * (-t * 10.0).exp() * 0.9 + (nz - lp) * (-t * 55.0).exp() * 0.6;
                b[i] = (sub * 1.15 + rail * 0.55 + blast) * 0.9;
            }
            b
        }
        // 3: HeatRocket — tube launch thump + sizzling rocket thrust
        3 => {
            let n = (0.36 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut lp = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                let thump = (TAU * (120.0 * (-t * 18.0).exp() + 55.0) * t).sin() * (-t * 28.0).exp();
                let nz = rng.next_f32();
                lp += 0.18 * (nz - lp);
                let whoosh = (nz - lp * 0.5) * (t * 22.0).min(1.0) * (-t * 7.5).exp();
                b[i] = thump * 0.8 + whoosh * 0.65;
            }
            b
        }
        // 4: EmpPhase — sci-fi frequency-modulated plasma zap!
        4 => {
            let n = (0.24 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut ph = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                let freq = 140.0 + 1850.0 * (-t * 26.0).exp();
                ph += TAU * freq / sr;
                let fm = (ph + 2.2 * (TAU * 185.0 * t).sin() * (-t * 14.0).exp()).sin();
                let sub = (TAU * 95.0 * t).sin() * (-t * 16.0).exp();
                b[i] = (fm * 0.72 + sub * 0.45) * (-t * 13.0).exp();
            }
            b
        }
        // 5: FlakAA — snappy double anti-air metallic burst
        5 => {
            let n = (0.18 * sr) as usize;
            let mut b = vec![0.0f32; n];
            for k in 0..2 {
                let st = ((k as f32) * 0.068 * sr) as usize;
                let len = (0.075 * sr) as usize;
                for j in 0..len {
                    if st + j >= n { break; }
                    let t = (j as f32) / sr;
                    let pop = (TAU * (460.0 * (-t * 42.0).exp() + 140.0) * t).sin() * (-t * 48.0).exp();
                    let nz = rng.next_f32() * (-t * 55.0).exp();
                    b[st + j] += pop * 0.65 + nz * 0.55;
                }
            }
            b
        }
        // 6: HitImpact — crisp spark/armor thud
        6 => {
            let n = (0.08 * sr) as usize;
            let mut b = vec![0.0f32; n];
            for i in 0..n {
                let t = (i as f32) / sr;
                b[i] = (rng.next_f32() * 0.6 + (TAU * 280.0 * t).sin() * 0.5) * (-t * 68.0).exp();
            }
            b
        }
        // 7: ArmorBounce — iconic metallic FM ricochet PING!
        7 => {
            let n = (0.30 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut ph = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                let f = 1350.0 + 1700.0 * (-t * 14.0).exp() + 340.0 * (TAU * 28.0 * t).sin() * (-t * 10.0).exp();
                ph += TAU * f / sr;
                let clang = (TAU * 2480.0 * t).sin() * (-t * 42.0).exp();
                b[i] = (ph.sin() * 0.72 + clang * 0.45) * (-t * 11.5).exp();
            }
            b
        }
        // 8: EraBlock — reactive explosive brick snap
        8 => {
            let n = (0.22 * sr) as usize;
            let mut b = vec![0.0f32; n];
            for i in 0..n {
                let t = (i as f32) / sr;
                let snap = rng.next_f32() * (-t * 62.0).exp();
                let ring = (TAU * 760.0 * t).sin() * (-t * 28.0).exp();
                let thud = (TAU * 110.0 * t).sin() * (-t * 24.0).exp();
                b[i] = snap * 0.9 + ring * 0.45 + thud * 0.7;
            }
            b
        }
        // 9: ExplosionSmall — tight sharp CQB explosion
        9 => {
            let n = (0.45 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut lp = 0.0f32;
            let mut ph = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                ph += TAU * (44.0 + 135.0 * (-t * 20.0).exp()) / sr;
                let nz = rng.next_f32();
                lp += (0.04 + 0.25 * (-t * 9.0).exp()) * (nz - lp);
                b[i] = ph.sin() * (-t * 8.0).exp() * 0.85 + lp * (-t * 6.5).exp() * 1.1;
            }
            b
        }
        // 10: ExplosionHeavy — massive C&C vehicle/mech detonation + debris roll!
        10 => {
            let n = (0.95 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut lp1 = 0.0f32;
            let mut lp2 = 0.0f32;
            let mut ph = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                ph += TAU * (28.0 + 125.0 * (-t * 14.0).exp()) / sr;
                let nz = rng.next_f32();
                let cutoff = 0.025 + 0.22 * (-t * 5.0).exp();
                lp1 += cutoff * (nz - lp1);
                lp2 += cutoff * (lp1 - lp2);
                let crackle = if t > 0.06 && rng.next_f32().abs() > 0.985 { rng.next_f32() * 0.65 } else { 0.0 };
                b[i] = (ph.sin() * (-t * 4.5).exp() * 1.1 + lp2 * (-t * 3.1).exp() * 2.2 + crackle * (-t * 3.0).exp()).tanh();
            }
            b
        }
        // 11: BuildingCollapse — heavy seismic rubble collapse!
        11 => {
            let n = (1.15 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut lp = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                let rumble = (TAU * (34.0 + 14.0 * (TAU * 4.5 * t).sin()) * t).sin() * (-t * 2.4).exp();
                let nz = rng.next_f32();
                lp += 0.06 * (nz - lp);
                let cascade = (0.55 + 0.45 * (TAU * 9.0 * t).sin()) * lp * (-t * 2.1).exp();
                let glass = if t < 0.45 { (nz - lp) * (TAU * 3400.0 * t).sin() * (-t * 7.0).exp() * 0.3 } else { 0.0 };
                b[i] = (rumble * 0.9 + cascade * 1.8 + glass).tanh();
            }
            b
        }
        // 12: JetpackTakeoff — afterburner ignition roar
        12 => {
            let n = (0.34 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut lp = 0.0f32;
            let mut ph = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                ph += TAU * (180.0 + 460.0 * (t / 0.34)) / sr;
                let nz = rng.next_f32();
                lp += 0.16 * (nz - lp);
                let env = (t * 28.0).min(1.0) * (-t * 6.0).exp();
                b[i] = (lp * 1.3 + ph.sin() * 0.35) * env;
            }
            b
        }
        // 13: JetpackLand — hydraulic armored stomp + shockwave
        13 => {
            let n = (0.30 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut ph = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                ph += TAU * (42.0 + 160.0 * (-t * 32.0).exp()) / sr;
                let clang = (TAU * 620.0 * t).sin() * (-t * 36.0).exp() * 0.4;
                b[i] = ph.sin() * (-t * 11.0).exp() * 1.0 + clang + rng.next_f32() * (-t * 45.0).exp() * 0.5;
            }
            b
        }
        // 14: PhaseBlink — quantum warp tear + cyan shimmer
        14 => {
            let n = (0.32 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut ph = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                let f = 220.0 + 1400.0 * (1.0 - (-t * 12.0).exp()) * (-t * 6.0).exp();
                ph += TAU * f / sr;
                let chime = (TAU * 1320.0 * t).sin() * (TAU * 1980.0 * t).cos() * (-t * 11.0).exp();
                let env = (t * 35.0).min(1.0) * (-t * 8.5).exp();
                b[i] = (ph.sin() * 0.65 + chime * 0.55) * env;
            }
            b
        }
        // 15: SmokePop — pneumatic FOOMP + aerosol hiss
        15 => {
            let n = (0.48 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut lp = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                let foomp = (TAU * (145.0 * (-t * 25.0).exp() + 65.0) * t).sin() * (-t * 26.0).exp();
                let nz = rng.next_f32();
                lp += 0.25 * (nz - lp);
                let hiss = (nz - lp * 0.65) * ((t - 0.03).max(0.0) * 18.0).min(1.0) * (-t * 4.5).exp();
                b[i] = foomp * 0.9 + hiss * 0.55;
            }
            b
        }
        // 16: UnloadDrop — armored hydraulic ramp hiss + mechanical latch
        16 => {
            let n = (0.28 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut lp = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                let nz = rng.next_f32();
                lp += 0.30 * (nz - lp);
                let hiss = (nz - lp) * (-t * 14.0).exp() * 0.6;
                let clunk = if t > 0.08 {
                    let tc = t - 0.08;
                    (TAU * 180.0 * tc).sin() * (-tc * 34.0).exp() * 0.75
                } else { 0.0 };
                b[i] = hiss + clunk;
            }
            b
        }
        // 17: UiSelect — crisp C&C tactical selection blip
        17 => {
            let n = (0.055 * sr) as usize;
            let mut b = vec![0.0f32; n];
            for i in 0..n {
                let t = (i as f32) / sr;
                let f = if t < 0.022 { 880.0 } else { 1175.0 };
                b[i] = (TAU * f * t).sin() * (-t * 48.0).exp() * 0.7;
            }
            b
        }
        // 18: UiOrder — clean tactical double-tone confirmation
        18 => {
            let n = (0.095 * sr) as usize;
            let mut b = vec![0.0f32; n];
            for i in 0..n {
                let t = (i as f32) / sr;
                let f = if t < 0.042 { 660.0 } else { 990.0 };
                let env = if t < 0.042 { (-t * 50.0).exp() } else { (-(t - 0.042) * 44.0).exp() };
                b[i] = ((TAU * f * t).sin() + (TAU * f * 2.0 * t).sin() * 0.25) * env * 0.65;
            }
            b
        }
        // 19: UiSpawn — industrial deployment chime
        19 => {
            let n = (0.16 * sr) as usize;
            let mut b = vec![0.0f32; n];
            for i in 0..n {
                let t = (i as f32) / sr;
                let f = if t < 0.06 { 440.0 } else if t < 0.11 { 587.3 } else { 880.0 };
                b[i] = ((TAU * f * t).sin() * 0.7 + (TAU * f * 1.5 * t).sin() * 0.25) * (-t * 14.0).exp();
            }
            b
        }
        // 20: UiAlert — crisp EVA notification ping
        _ => {
            let n = (0.18 * sr) as usize;
            let mut b = vec![0.0f32; n];
            for i in 0..n {
                let t = (i as f32) / sr;
                b[i] = ((TAU * 1046.5 * t).sin() * 0.65 + (TAU * 1568.0 * t).sin() * 0.35) * (-t * 16.0).exp();
            }
            b
        }
    };

    normalize_and_fade(&mut out, 0.92);
    out
}
