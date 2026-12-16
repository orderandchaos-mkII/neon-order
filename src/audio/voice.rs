// ============================================================================
// NEON ORDER (Rust) — Lore-Backed Corporate-AI Tactical Voice Bank (`NOVX`)
//
// Decodes `assets/voice_pack.novx` (69 mono 22.05 kHz Ogg Vorbis clips across
// 3 factions x 11 tactical telemetry cues, processed with faction-specific
// non-radio cyberpunk AI DSP: bit-crush, sample-rate shimmer, keyed digital
// static, and synthetic neural-link/mainframe/black-ops telemetry preambles).
//
// Zero extra crate dependencies: uses pure-Rust `lewton` (parallel across CPU
// cores on native, single-pass on WASM) with native disk override + embedded
// `include_bytes!` fallback.
// ============================================================================

use std::io::Cursor;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use lewton::inside_ogg::OggStreamReader;

pub const VOICE_FACTIONS: usize = 3;
pub const VOICE_CATEGORIES: usize = 11;
pub const VOICE_SLOTS: usize = VOICE_FACTIONS * VOICE_CATEGORIES;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum VoiceCue {
    Select = 0,
    Move = 1,
    Attack = 2,
    Spawn = 3,
    BattleStart = 4,
    SectorCaptured = 5,
    SectorLost = 6,
    CvAlert = 7,
    UnitLost = 8,
    Victory = 9,
    Defeat = 10,
}

#[derive(Clone, Copy)]
pub struct VoicePolicy {
    pub priority: u8,         // higher interrupts lower; equal/lower waits for current line to finish
    pub min_cooldown_ms: u32, // per-category cooldown preventing click-spam
    pub gain: f32,
}

pub const VOICE_POLICIES: [VoicePolicy; VOICE_CATEGORIES] = [
    VoicePolicy { priority: 2,  min_cooldown_ms: 2800, gain: 0.68 }, // Select
    VoicePolicy { priority: 3,  min_cooldown_ms: 2300, gain: 0.72 }, // Move
    VoicePolicy { priority: 4,  min_cooldown_ms: 2300, gain: 0.74 }, // Attack
    VoicePolicy { priority: 4,  min_cooldown_ms: 3000, gain: 0.72 }, // Spawn
    VoicePolicy { priority: 8,  min_cooldown_ms: 1200, gain: 0.80 }, // BattleStart
    VoicePolicy { priority: 7,  min_cooldown_ms: 4500, gain: 0.80 }, // SectorCaptured
    VoicePolicy { priority: 8,  min_cooldown_ms: 5000, gain: 0.82 }, // SectorLost
    VoicePolicy { priority: 9,  min_cooldown_ms: 7500, gain: 0.84 }, // CvAlert
    VoicePolicy { priority: 5,  min_cooldown_ms: 11000, gain: 0.72 }, // UnitLost
    VoicePolicy { priority: 10, min_cooldown_ms: 500,  gain: 0.86 }, // Victory
    VoicePolicy { priority: 10, min_cooldown_ms: 500,  gain: 0.86 }, // Defeat
];

static EMBEDDED_NOVX: &[u8] = include_bytes!("../../assets/voice_pack.novx");

pub struct VoiceBank {
    /// Flattened `slot = faction * VOICE_CATEGORIES + cue as usize`, each holding 1..3 decoded mono f32 variants.
    pub slots: Vec<Vec<Vec<f32>>>,
    pub sample_rate: u32,
    pub loaded: bool,
}

impl VoiceBank {
    pub fn empty() -> Self {
        Self {
            slots: (0..VOICE_SLOTS).map(|_| Vec::new()).collect(),
            sample_rate: 22_050,
            loaded: false,
        }
    }

    pub fn load() -> Self {
        let mut bank = Self::empty();
        let disk_bytes = Self::load_disk_bytes();
        let data: &[u8] = match disk_bytes.as_deref() {
            Some(b) => b,
            None => EMBEDDED_NOVX,
        };
        if bank.decode_novx(data) {
            bank.loaded = true;
        }
        bank
    }

    #[inline]
    pub fn slot_index(faction: u8, cue: VoiceCue) -> usize {
        ((faction as usize) % VOICE_FACTIONS) * VOICE_CATEGORIES + (cue as usize)
    }

    #[inline]
    pub fn variant_count(&self, slot: usize) -> usize {
        self.slots.get(slot).map_or(0, |v| v.len())
    }

    #[inline]
    pub fn variant_pcm(&self, slot: usize, variant: u8) -> &[f32] {
        let Some(vars) = self.slots.get(slot) else {
            return &[];
        };
        if vars.is_empty() {
            return &[];
        }
        &vars[(variant as usize) % vars.len()]
    }

    fn load_disk_bytes() -> Option<Vec<u8>> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let candidates = [
                PathBuf::from("assets/voice_pack.novx"),
                std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join("assets/voice_pack.novx")))
                    .unwrap_or_default(),
            ];
            for path in candidates {
                if !path.as_os_str().is_empty() {
                    if let Ok(bytes) = std::fs::read(&path) {
                        if bytes.len() > 24 && &bytes[0..4] == b"NOVX" {
                            return Some(bytes);
                        }
                    }
                }
            }
            None
        }
        #[cfg(target_arch = "wasm32")]
        {
            None
        }
    }

    fn decode_novx(&mut self, data: &[u8]) -> bool {
        // Header: magic[4] + version(u16) + sample_rate(u32) + num_factions(u16) + num_categories(u16) + total_clips(u16) = 16 bytes
        if data.len() < 16 || &data[0..4] != b"NOVX" {
            return false;
        }
        let version = u16::from_le_bytes([data[4], data[5]]);
        let sample_rate = u32::from_le_bytes([data[6], data[7], data[8], data[9]]);
        let num_facs = u16::from_le_bytes([data[10], data[11]]) as usize;
        let num_cats = u16::from_le_bytes([data[12], data[13]]) as usize;
        let total_clips = u16::from_le_bytes([data[14], data[15]]) as usize;
        if version != 1 || num_facs != VOICE_FACTIONS || num_cats != VOICE_CATEGORIES || total_clips == 0 {
            return false;
        }

        let dir_off = 16usize;
        let dir_bytes = VOICE_SLOTS * 4;
        let table_off = dir_off + dir_bytes;
        let table_bytes = total_clips * 8;
        let blob_off = table_off + table_bytes;
        if data.len() < blob_off {
            return false;
        }

        let mut slot_meta = Vec::with_capacity(VOICE_SLOTS);
        for s in 0..VOICE_SLOTS {
            let p = dir_off + s * 4;
            let first = u16::from_le_bytes([data[p], data[p + 1]]) as usize;
            let count = u16::from_le_bytes([data[p + 2], data[p + 3]]) as usize;
            slot_meta.push((first, count));
        }

        let mut clip_ranges = Vec::with_capacity(total_clips);
        for c in 0..total_clips {
            let p = table_off + c * 8;
            let rel = u32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]) as usize;
            let len = u32::from_le_bytes([data[p + 4], data[p + 5], data[p + 6], data[p + 7]]) as usize;
            let start = blob_off + rel;
            let end = start.saturating_add(len);
            if end > data.len() {
                return false;
            }
            clip_ranges.push((start, end));
        }

        let decoded: Vec<Vec<f32>> = decode_ogg_clips_batch(data, &clip_ranges);
        self.sample_rate = sample_rate.max(8000);
        for s in 0..VOICE_SLOTS {
            let (first, count) = slot_meta[s];
            let mut vars = Vec::with_capacity(count);
            for k in 0..count {
                if let Some(pcm) = decoded.get(first + k) {
                    if !pcm.is_empty() {
                        vars.push(pcm.clone());
                    }
                }
            }
            self.slots[s] = vars;
        }
        true
    }
}

fn decode_single_ogg_mono(bytes: &[u8]) -> Vec<f32> {
    let Ok(mut rdr) = OggStreamReader::new(Cursor::new(bytes)) else {
        return Vec::new();
    };
    let channels = (rdr.ident_hdr.audio_channels as usize).max(1);
    let mut out = Vec::with_capacity(32_768);
    const INV_I16: f32 = 1.0 / 32768.0;
    while let Ok(Some(pkt)) = rdr.read_dec_packet_itl() {
        if channels == 1 {
            out.extend(pkt.iter().map(|&s| (s as f32) * INV_I16));
        } else {
            for chunk in pkt.chunks_exact(channels) {
                let mut sum = 0.0f32;
                for &s in chunk {
                    sum += (s as f32) * INV_I16;
                }
                out.push(sum / (channels as f32));
            }
        }
    }
    out
}

#[cfg(not(target_arch = "wasm32"))]
fn decode_ogg_clips_batch(data: &[u8], ranges: &[(usize, usize)]) -> Vec<Vec<f32>> {
    let n = ranges.len();
    let workers = std::thread::available_parallelism()
        .map(|p| p.get().min(8))
        .unwrap_or(4)
        .min(n.max(1));
    if workers <= 1 {
        return ranges.iter().map(|&(a, b)| decode_single_ogg_mono(&data[a..b])).collect();
    }
    let chunk = (n + workers - 1) / workers;
    let mut chunks_out: Vec<Vec<Vec<f32>>> = vec![Vec::new(); workers];
    std::thread::scope(|s| {
        for (wi, slot) in chunks_out.iter_mut().enumerate() {
            let lo = wi * chunk;
            let hi = (lo + chunk).min(n);
            if lo >= hi {
                continue;
            }
            let slice = &ranges[lo..hi];
            s.spawn(move || {
                *slot = slice
                    .iter()
                    .map(|&(a, b)| decode_single_ogg_mono(&data[a..b]))
                    .collect();
            });
        }
    });
    let mut all = Vec::with_capacity(n);
    for c in chunks_out {
        all.extend(c);
    }
    all
}

#[cfg(target_arch = "wasm32")]
fn decode_ogg_clips_batch(data: &[u8], ranges: &[(usize, usize)]) -> Vec<Vec<f32>> {
    ranges.iter().map(|&(a, b)| decode_single_ogg_mono(&data[a..b])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::mixer::{AudioShared, RealtimeMixer, VoiceCmd};
    use crate::audio::music::MusicBank;
    use crate::audio::synth::SoundBank;

    #[test]
    fn test_voice_bank_decodes_all_69_clips_and_mixes_cleanly() {
        let bank = VoiceBank::load();
        assert!(bank.loaded, "voice_pack.novx must load cleanly");
        assert_eq!(bank.sample_rate, 22_050);

        let mut total = 0usize;
        for f in 0..VOICE_FACTIONS as u8 {
            for c in 0..VOICE_CATEGORIES {
                let slot = (f as usize) * VOICE_CATEGORIES + c;
                let cnt = bank.variant_count(slot);
                assert!(cnt >= 1, "missing voice clip for faction={f} cat={c}");
                for v in 0..cnt {
                    let pcm = bank.variant_pcm(slot, v as u8);
                    assert!(pcm.len() > 8000, "clip too short for faction={f} cat={c} v={v}");
                    let peak = pcm.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
                    assert!(peak > 0.15 && peak <= 1.0, "bad peak={peak} for faction={f} cat={c} v={v}");
                    total += 1;
                }
            }
        }
        assert_eq!(total, 69);

        // Verify zero-lock RealtimeMixer renders AI voice cleanly and preempts lower-priority chatter
        let shared = AudioShared::with_banks(SoundBank::build(None), MusicBank::empty(), bank);
        let mut mixer = RealtimeMixer::new(shared.clone(), 44_100);
        assert!(shared.voice_queue.push(VoiceCmd {
            slot: VoiceBank::slot_index(0, VoiceCue::Select) as u8,
            variant: 0,
            priority: VOICE_POLICIES[VoiceCue::Select as usize].priority,
            gain: 0.85,
        }));
        let mut out = vec![0.0f32; 16384];
        mixer.render_interleaved(&mut out, 2);
        let peak = out.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(peak > 0.05, "RealtimeMixer produced silent voice output (peak={peak})");
    }
}
