// ============================================================================
// NEON ORDER (Rust) — Studio 27-Class (81-Variant) NOSX Ogg Vorbis Soundbank
// + Crisp Procedural UI Cues & Zero-Failure Fallback
//
// Features:
//   - Embedded + disk-override `assets/sfx_pack.nosx` binary Ogg Vorbis pack
//     (27 weapon & battlefield combat classes x 3 genuine round-robin variants
//      = 81 mono 44.1 kHz studio clips produced with Csound 6.18 physical
//      modeling + Fulda Urban / Black Forest FFT convolution IRs).
//   - Decoded once via pure-Rust `lewton` (parallel across CPU cores on native,
//     single-pass zero-dependency on WASM!).
//   - 4 razor-sharp procedural tactical UI cues (Select / Order / Spawn / Alert).
// ============================================================================

use std::f32::consts::TAU;
use std::io::Cursor;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use lewton::inside_ogg::OggStreamReader;

pub const SYNTH_RATE: u32 = 44_100;
pub const SFX_PACK_CLASSES: usize = 27;
pub const SFX_VARIANTS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum SfxId {
    // Infantry & Light Weapons
    AegisPulseRifle = 0,
    FerrumAutorifle = 1,
    ChimeraFlechette = 2,
    SniperRail = 3,
    HeavyMg = 4,

    // Autocannons & Anti-Air
    Autocannon30 = 5,
    FlakAA = 6,

    // Heavy Direct-Fire Armor & Energy
    AegisRailgunHeavy = 7,
    FerrumCannon125 = 8,
    EmpPhase = 9,

    // Missiles, Artillery, Fire & Bio-Sonic
    AtgmLaunch = 10,
    MlrsSalvo = 11,
    MortarPop = 12,
    Howitzer203 = 13,
    Flamethrower = 14,
    BioSonic = 15,

    // Impacts, Armor, Explosions & Abilities
    HitImpact = 16,
    ArmorBounce = 17,
    EraBlock = 18,
    ExplosionSmall = 19,
    ExplosionHeavy = 20,
    BuildingCollapse = 21,
    JetpackTakeoff = 22,
    JetpackLand = 23,
    PhaseBlink = 24,
    SmokePop = 25,
    UnloadDrop = 26,

    // Tactical HUD / UI Cues
    UiSelect = 27,
    UiOrder = 28,
    UiSpawn = 29,
    UiAlert = 30,
}

pub const SFX_COUNT: usize = 31;

#[derive(Clone, Copy)]
pub struct SfxPolicy {
    pub priority: u8,       // higher wins voice stealing; >= 6 triggers HDR ducking over low-prio chatter!
    pub max_polyphony: u8,  // concurrent voices per class (keeps 300-unit clashes crisp & clear!)
    pub min_cooldown_ms: u32,
    pub base_gain: f32,
    pub pitch_jitter: f32,  // subtle micro-pitch variation stacked on top of true 3x round-robin!
    pub file_stem: &'static str,
}

pub const SFX_POLICIES: [SfxPolicy; SFX_COUNT] = [
    // 0..4: Infantry & Light
    SfxPolicy { priority: 2,  max_polyphony: 6, min_cooldown_ms: 34, base_gain: 0.34, pitch_jitter: 0.04, file_stem: "aegis_pulse_rifle" },
    SfxPolicy { priority: 2,  max_polyphony: 6, min_cooldown_ms: 38, base_gain: 0.35, pitch_jitter: 0.04, file_stem: "ferrum_autorifle" },
    SfxPolicy { priority: 2,  max_polyphony: 6, min_cooldown_ms: 36, base_gain: 0.33, pitch_jitter: 0.04, file_stem: "chimera_flechette" },
    SfxPolicy { priority: 6,  max_polyphony: 3, min_cooldown_ms: 70, base_gain: 0.56, pitch_jitter: 0.03, file_stem: "sniper_rail" },
    SfxPolicy { priority: 4,  max_polyphony: 5, min_cooldown_ms: 48, base_gain: 0.40, pitch_jitter: 0.04, file_stem: "heavy_mg" },
    // 5..6: Autocannons & AA
    SfxPolicy { priority: 4,  max_polyphony: 5, min_cooldown_ms: 52, base_gain: 0.46, pitch_jitter: 0.04, file_stem: "autocannon_30" },
    SfxPolicy { priority: 4,  max_polyphony: 4, min_cooldown_ms: 48, base_gain: 0.40, pitch_jitter: 0.05, file_stem: "flak_aa" },
    // 7..9: Heavy Armor & Energy
    SfxPolicy { priority: 7,  max_polyphony: 4, min_cooldown_ms: 68, base_gain: 0.72, pitch_jitter: 0.03, file_stem: "aegis_railgun_heavy" },
    SfxPolicy { priority: 7,  max_polyphony: 4, min_cooldown_ms: 72, base_gain: 0.74, pitch_jitter: 0.03, file_stem: "ferrum_cannon_125" },
    SfxPolicy { priority: 5,  max_polyphony: 4, min_cooldown_ms: 58, base_gain: 0.50, pitch_jitter: 0.04, file_stem: "emp_phase" },
    // 10..15: Missiles, Artillery, Fire & Bio-Sonic
    SfxPolicy { priority: 5,  max_polyphony: 4, min_cooldown_ms: 62, base_gain: 0.54, pitch_jitter: 0.04, file_stem: "atgm_launch" },
    SfxPolicy { priority: 6,  max_polyphony: 4, min_cooldown_ms: 65, base_gain: 0.62, pitch_jitter: 0.04, file_stem: "mlrs_salvo" },
    SfxPolicy { priority: 5,  max_polyphony: 4, min_cooldown_ms: 65, base_gain: 0.54, pitch_jitter: 0.04, file_stem: "mortar_pop" },
    SfxPolicy { priority: 9,  max_polyphony: 3, min_cooldown_ms: 95, base_gain: 0.86, pitch_jitter: 0.03, file_stem: "ferrum_howitzer_203" },
    SfxPolicy { priority: 6,  max_polyphony: 4, min_cooldown_ms: 85, base_gain: 0.58, pitch_jitter: 0.04, file_stem: "ferrum_flamethrower" },
    SfxPolicy { priority: 6,  max_polyphony: 4, min_cooldown_ms: 75, base_gain: 0.58, pitch_jitter: 0.04, file_stem: "chimera_bio_sonic" },
    // 16..26: Impacts, Armor, Explosions & Abilities
    SfxPolicy { priority: 1,  max_polyphony: 5, min_cooldown_ms: 36, base_gain: 0.28, pitch_jitter: 0.06, file_stem: "hit_impact" },
    SfxPolicy { priority: 5,  max_polyphony: 4, min_cooldown_ms: 65, base_gain: 0.52, pitch_jitter: 0.05, file_stem: "armor_bounce" },
    SfxPolicy { priority: 6,  max_polyphony: 3, min_cooldown_ms: 72, base_gain: 0.58, pitch_jitter: 0.04, file_stem: "era_block" },
    SfxPolicy { priority: 7,  max_polyphony: 5, min_cooldown_ms: 58, base_gain: 0.64, pitch_jitter: 0.05, file_stem: "explosion_small" },
    SfxPolicy { priority: 8,  max_polyphony: 4, min_cooldown_ms: 88, base_gain: 0.84, pitch_jitter: 0.04, file_stem: "explosion_heavy" },
    SfxPolicy { priority: 9,  max_polyphony: 2, min_cooldown_ms: 140, base_gain: 0.86, pitch_jitter: 0.03, file_stem: "building_collapse" },
    SfxPolicy { priority: 6,  max_polyphony: 3, min_cooldown_ms: 85, base_gain: 0.52, pitch_jitter: 0.04, file_stem: "jetpack_takeoff" },
    SfxPolicy { priority: 7,  max_polyphony: 3, min_cooldown_ms: 85, base_gain: 0.60, pitch_jitter: 0.04, file_stem: "jetpack_land" },
    SfxPolicy { priority: 7,  max_polyphony: 3, min_cooldown_ms: 85, base_gain: 0.58, pitch_jitter: 0.04, file_stem: "phase_blink" },
    SfxPolicy { priority: 5,  max_polyphony: 3, min_cooldown_ms: 90, base_gain: 0.48, pitch_jitter: 0.04, file_stem: "smoke_pop" },
    SfxPolicy { priority: 5,  max_polyphony: 3, min_cooldown_ms: 90, base_gain: 0.46, pitch_jitter: 0.04, file_stem: "unload_drop" },
    // 27..30: Tactical UI Cues
    SfxPolicy { priority: 10, max_polyphony: 2, min_cooldown_ms: 30, base_gain: 0.34, pitch_jitter: 0.02, file_stem: "ui_select" },
    SfxPolicy { priority: 10, max_polyphony: 2, min_cooldown_ms: 35, base_gain: 0.38, pitch_jitter: 0.02, file_stem: "ui_order" },
    SfxPolicy { priority: 10, max_polyphony: 2, min_cooldown_ms: 40, base_gain: 0.44, pitch_jitter: 0.01, file_stem: "ui_spawn" },
    SfxPolicy { priority: 10, max_polyphony: 2, min_cooldown_ms: 50, base_gain: 0.46, pitch_jitter: 0.00, file_stem: "ui_alert" },
];

static EMBEDDED_NOSX: &[u8] = include_bytes!("../../assets/sfx_pack.nosx");

pub struct SoundBank {
    /// `[sfx_id][variant_idx]` — 3 studio variants for combat SFX (0..26), 1 crisp procedural clip for UI (27..30).
    pub buffers: Vec<Vec<Vec<f32>>>,
    pub sample_rate: u32,
    pub pack_loaded: bool,
}

impl SoundBank {
    /// Build complete soundbank: decodes studio `assets/sfx_pack.nosx` (disk override on native -> embedded fallback)
    /// and generates crisp procedural tactical UI cues.
    pub fn build(_override_dir: Option<&str>) -> Self {
        let mut buffers: Vec<Vec<Vec<f32>>> = (0..SFX_COUNT).map(|_| Vec::new()).collect();

        let pack_loaded = Self::decode_nosx_into(&mut buffers);

        // Ensure every single slot (including UI cues 27..30 and any fallback) has valid non-empty PCM!
        for id in 0..SFX_COUNT {
            if buffers[id].is_empty() || buffers[id].iter().all(|b| b.is_empty()) {
                buffers[id] = vec![synth_fallback_sfx(id)];
            } else {
                buffers[id].retain(|b| !b.is_empty());
                if buffers[id].is_empty() {
                    buffers[id].push(synth_fallback_sfx(id));
                }
            }
        }

        Self {
            buffers,
            sample_rate: SYNTH_RATE,
            pack_loaded,
        }
    }

    #[inline]
    pub fn variant_count(&self, sfx_idx: usize) -> usize {
        self.buffers.get(sfx_idx).map_or(0, |v| v.len())
    }

    #[inline]
    pub fn variant_pcm(&self, sfx_idx: usize, variant: u8) -> &[f32] {
        let Some(vars) = self.buffers.get(sfx_idx) else {
            return &[];
        };
        if vars.is_empty() {
            return &[];
        }
        &vars[(variant as usize) % vars.len()]
    }

    fn load_nosx_bytes() -> Option<Vec<u8>> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let candidates = [
                PathBuf::from("assets/sfx_pack.nosx"),
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/sfx_pack.nosx"),
            ];
            for p in &candidates {
                if let Ok(bytes) = std::fs::read(p) {
                    if bytes.len() >= 16 && &bytes[0..4] == b"NOSX" {
                        return Some(bytes);
                    }
                }
            }
        }
        None
    }

    fn decode_nosx_into(buffers: &mut [Vec<Vec<f32>>]) -> bool {
        let owned = Self::load_nosx_bytes();
        let data: &[u8] = owned.as_deref().unwrap_or(EMBEDDED_NOSX);
        if data.len() < 16 || &data[0..4] != b"NOSX" {
            return false;
        }
        let version = u16::from_le_bytes([data[4], data[5]]);
        let class_count = u16::from_le_bytes([data[6], data[7]]) as usize;
        let variants_per_class = u16::from_le_bytes([data[8], data[9]]) as usize;
        if version != 1 || class_count == 0 || variants_per_class == 0 {
            return false;
        }

        // Parse entry directory first so we can decode payloads in parallel on native!
        let mut entries: Vec<(usize, usize, &[u8])> = Vec::with_capacity(class_count * variants_per_class);
        let mut pos = 16usize;
        while pos + 8 <= data.len() {
            let sfx_id = data[pos] as usize;
            let var_idx = data[pos + 1] as usize;
            let ogg_len = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]) as usize;
            pos += 8;
            if pos + ogg_len > data.len() {
                break;
            }
            if sfx_id < SFX_COUNT && var_idx < SFX_VARIANTS {
                entries.push((sfx_id, var_idx, &data[pos..pos + ogg_len]));
            }
            pos += ogg_len;
        }

        if entries.is_empty() {
            return false;
        }

        for id in 0..class_count.min(SFX_COUNT) {
            buffers[id] = vec![Vec::new(); variants_per_class.min(SFX_VARIANTS)];
        }

        #[cfg(not(target_arch = "wasm32"))]
        let decoded: Vec<(usize, usize, Option<Vec<f32>>)> = {
            let threads = std::thread::available_parallelism()
                .map(|n| n.get().min(8))
                .unwrap_or(4);
            let chunk_sz = (entries.len() + threads - 1) / threads.max(1);
            let mut out = Vec::with_capacity(entries.len());
            std::thread::scope(|scope| {
                let mut handles = Vec::new();
                for chunk in entries.chunks(chunk_sz.max(1)) {
                    handles.push(scope.spawn(move || {
                        let mut local = Vec::with_capacity(chunk.len());
                        for &(id, var, payload) in chunk {
                            local.push((id, var, decode_ogg_vorbis_mono(payload)));
                        }
                        local
                    }));
                }
                for h in handles {
                    if let Ok(part) = h.join() {
                        out.extend(part);
                    }
                }
            });
            out
        };

        #[cfg(target_arch = "wasm32")]
        let decoded: Vec<(usize, usize, Option<Vec<f32>>)> = entries
            .into_iter()
            .map(|(id, var, payload)| (id, var, decode_ogg_vorbis_mono(payload)))
            .collect();

        let mut ok_count = 0usize;
        for (id, var, pcm_opt) in decoded {
            if let Some(pcm) = pcm_opt {
                if !pcm.is_empty() && id < buffers.len() && var < buffers[id].len() {
                    buffers[id][var] = pcm;
                    ok_count += 1;
                }
            }
        }
        ok_count >= class_count
    }
}

/// Pure-Rust Ogg Vorbis mono float32 decoder (`lewton` — identical on Native + WASM!).
pub fn decode_ogg_vorbis_mono(bytes: &[u8]) -> Option<Vec<f32>> {
    let mut reader = OggStreamReader::new(Cursor::new(bytes)).ok()?;
    let sr = reader.ident_hdr.audio_sample_rate.max(8_000);
    let ch = reader.ident_hdr.audio_channels as usize;
    if ch == 0 {
        return None;
    }

    const SCALE: f32 = 1.0 / 32768.0;
    let mut mono = Vec::<f32>::with_capacity((sr as usize) * 2);
    while let Some(pkt) = reader.read_dec_packet_itl().ok()? {
        if ch == 1 {
            for &s in &pkt {
                mono.push((s as f32) * SCALE);
            }
        } else {
            let frames = pkt.len() / ch;
            let inv_ch = 1.0 / (ch as f32);
            for f in 0..frames {
                let mut acc = 0.0f32;
                let base = f * ch;
                for c in 0..ch {
                    acc += (pkt[base + c] as f32) * SCALE;
                }
                mono.push(acc * inv_ch);
            }
        }
    }
    if mono.is_empty() {
        return None;
    }
    if sr == SYNTH_RATE {
        mono.shrink_to_fit();
        return Some(mono);
    }
    // Linear resample to SYNTH_RATE if an override pack ever used a different rate
    let ratio = (sr as f64) / (SYNTH_RATE as f64);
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

// =============================================================================
// Crisp Tactical UI Cues + Compact Emergency Fallback Synth
// =============================================================================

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

fn normalize_and_fade(buf: &mut [f32], peak_target: f32) {
    let mut peak = 0.001f32;
    for &s in buf.iter() {
        peak = peak.max(s.abs());
    }
    let gain = peak_target / peak;
    for s in buf.iter_mut() {
        *s = (*s * gain).tanh();
    }
    let fade = 64.min(buf.len());
    let n = buf.len();
    for i in 0..fade {
        let t = (i as f32) / (fade as f32);
        buf[n - 1 - i] *= t;
    }
}

fn synth_fallback_sfx(id: usize) -> Vec<f32> {
    let sr = SYNTH_RATE as f32;
    let mut rng = Rng(0x9e37_79b9u32.wrapping_mul((id as u32) + 17));

    let mut out = match id {
        // 27: UiSelect — crisp C&C tactical selection blip
        27 => {
            let n = (0.055 * sr) as usize;
            let mut b = vec![0.0f32; n];
            for i in 0..n {
                let t = (i as f32) / sr;
                let f = if t < 0.022 { 880.0 } else { 1175.0 };
                b[i] = (TAU * f * t).sin() * (-t * 48.0).exp() * 0.7;
            }
            b
        }
        // 28: UiOrder — clean tactical double-tone confirmation
        28 => {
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
        // 29: UiSpawn — industrial deployment chime
        29 => {
            let n = (0.16 * sr) as usize;
            let mut b = vec![0.0f32; n];
            for i in 0..n {
                let t = (i as f32) / sr;
                let f = if t < 0.06 { 440.0 } else if t < 0.11 { 587.3 } else { 880.0 };
                b[i] = ((TAU * f * t).sin() * 0.7 + (TAU * f * 1.5 * t).sin() * 0.25) * (-t * 14.0).exp();
            }
            b
        }
        // 30: UiAlert — crisp EVA notification ping
        30 => {
            let n = (0.18 * sr) as usize;
            let mut b = vec![0.0f32; n];
            for i in 0..n {
                let t = (i as f32) / sr;
                b[i] = ((TAU * 1046.5 * t).sin() * 0.65 + (TAU * 1568.0 * t).sin() * 0.35) * (-t * 16.0).exp();
            }
            b
        }
        // Emergency fallback for any combat class if pack were ever unavailable
        _ => {
            let n = (0.22 * sr) as usize;
            let mut b = vec![0.0f32; n];
            let mut lp = 0.0f32;
            for i in 0..n {
                let t = (i as f32) / sr;
                let nz = rng.next_f32();
                lp += 0.20 * (nz - lp);
                let th = (TAU * (150.0 * (-t * 18.0).exp() + 55.0) * t).sin() * (-t * 16.0).exp();
                b[i] = (th * 0.8 + lp * (-t * 14.0).exp() * 0.7).tanh();
            }
            b
        }
    };

    normalize_and_fade(&mut out, 0.90);
    out
}
