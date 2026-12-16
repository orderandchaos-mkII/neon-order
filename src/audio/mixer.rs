// ============================================================================
// NEON ORDER (Rust) — Zero-Lock Real-Time 64-Voice Spatial HDR Audio Mixer
//
// Architecture:
//   - Fixed-capacity Lock-Free SPSC RingBuffer (AtomicUsize Acquire/Release)
//   - ZERO heap allocations & ZERO mutexes inside the cpal audio callback!
//   - 64 priority-stealing voices with 3-variant round-robin playback, linear
//     interpolation, equal-power stereo panning, per-voice distance/zoom
//     lowpass filtering, Battlefield HDR priority ducking (high-priority heavy
//     cannons/explosions duck background small-arms chatter 4-7 dB!), automatic
//     music/rain ducking, and warm analog tanh soft-clipping master bus.
// ============================================================================

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;

use crate::audio::music::{MusicBank, MusicTrack, SoundtrackPlayer};
use crate::audio::rain::RainAmbience;
use crate::audio::synth::{SfxId, SoundBank, SFX_COUNT, SFX_POLICIES};

pub const MAX_VOICES: usize = 64;
const CMD_QUEUE_CAP: usize = 256; // power of 2!
/// Priority threshold for HDR foreground authority (Heavy Railguns, 125mm MBT,
/// 203mm Howitzers, Flamers, Bio-Sonic, Explosions, Building Collapse, UI).
pub const HDR_HIGH_PRIORITY: u8 = 6;

#[derive(Clone, Copy)]
pub struct PlayCmd {
    pub sfx: SfxId,
    pub variant: u8,   // round-robin variant index (0..2)
    pub pan: f32,      // -1.0 (left) .. +1.0 (right)
    pub gain: f32,     // 0.0 .. 1.5
    pub pitch: f32,    // 0.7 .. 1.4
    pub lowpass: f32,  // 0.08 (distant muffled) .. 1.0 (crisp close-up)
}

impl Default for PlayCmd {
    fn default() -> Self {
        Self { sfx: SfxId::UiSelect, variant: 0, pan: 0.0, gain: 0.0, pitch: 1.0, lowpass: 1.0 }
    }
}

/// Lock-free Single-Producer Single-Consumer ring buffer (main thread -> audio callback).
pub struct SpscQueue {
    buf: [UnsafeCell<PlayCmd>; CMD_QUEUE_CAP],
    head: AtomicUsize, // written by consumer (audio thread)
    tail: AtomicUsize, // written by producer (main thread)
}

unsafe impl Sync for SpscQueue {}
unsafe impl Send for SpscQueue {}

impl SpscQueue {
    pub fn new() -> Self {
        Self {
            buf: std::array::from_fn(|_| UnsafeCell::new(PlayCmd::default())),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    #[inline]
    pub fn push(&self, cmd: PlayCmd) -> bool {
        let tail = self.tail.load(Ordering::Relaxed);
        let next = (tail + 1) & (CMD_QUEUE_CAP - 1);
        if next == self.head.load(Ordering::Acquire) {
            return false; // full — drop safely without blocking!
        }
        unsafe { *self.buf[tail].get() = cmd; }
        self.tail.store(next, Ordering::Release);
        true
    }

    #[inline]
    pub fn pop(&self) -> Option<PlayCmd> {
        let head = self.head.load(Ordering::Relaxed);
        if head == self.tail.load(Ordering::Acquire) {
            return None;
        }
        let cmd = unsafe { *self.buf[head].get() };
        self.head.store((head + 1) & (CMD_QUEUE_CAP - 1), Ordering::Release);
        Some(cmd)
    }
}

/// Shared lock-free control state between main thread & real-time audio callback.
pub struct AudioShared {
    pub queue: SpscQueue,
    pub bank: SoundBank,
    pub music_bank: MusicBank,
    pub master_muted: AtomicBool,
    pub music_enabled: AtomicBool,
    pub target_track: AtomicU8,     // MusicTrack discriminant (0..4)
    pub master_vol_bits: AtomicU32, // f32 bits
    pub music_vol_bits: AtomicU32,  // f32 bits
    pub sfx_vol_bits: AtomicU32,    // f32 bits
    pub rain_vol_bits: AtomicU32,   // f32 bits (user volume multiplier)
    pub combat_heat_bits: AtomicU32,// f32 bits (0.0..1.0)
    pub rain_level_bits: AtomicU32, // f32 bits (0.0..1.0)
    pub active_voices: AtomicU32,   // telemetry back to HUD!
}

impl AudioShared {
    pub fn new(bank: SoundBank) -> Arc<Self> {
        Self::with_music(bank, MusicBank::empty())
    }

    pub fn with_music(bank: SoundBank, music_bank: MusicBank) -> Arc<Self> {
        let default_music_vol = if music_bank.loaded_count() > 0 { 0.56f32 } else { 0.32f32 };
        Arc::new(Self {
            queue: SpscQueue::new(),
            bank,
            music_bank,
            master_muted: AtomicBool::new(false),
            music_enabled: AtomicBool::new(true),
            target_track: AtomicU8::new(MusicTrack::Menu as u8),
            master_vol_bits: AtomicU32::new(0.82f32.to_bits()),
            music_vol_bits: AtomicU32::new(default_music_vol.to_bits()),
            sfx_vol_bits: AtomicU32::new(1.0f32.to_bits()),
            rain_vol_bits: AtomicU32::new(0.85f32.to_bits()),
            combat_heat_bits: AtomicU32::new(0.20f32.to_bits()),
            rain_level_bits: AtomicU32::new(0.0f32.to_bits()),
            active_voices: AtomicU32::new(0),
        })
    }
}

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    sfx_idx: usize,
    variant: u8,
    priority: u8,
    pos: f32,
    step: f32,
    gain_l: f32,
    gain_r: f32,
    lp_alpha: f32,
    lp_state: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            sfx_idx: 0,
            variant: 0,
            priority: 0,
            pos: 0.0,
            step: 1.0,
            gain_l: 0.0,
            gain_r: 0.0,
            lp_alpha: 1.0,
            lp_state: 0.0,
        }
    }
}

/// Real-time audio thread mixer state (owned exclusively by the cpal callback!).
pub struct RealtimeMixer {
    shared: Arc<AudioShared>,
    voices: [Voice; MAX_VOICES],
    music: SoundtrackPlayer,
    rain: RainAmbience,
    out_rate: f32,
    hdr_env: f32,
    duck_env: f32,
    sample_clock: u64,
    last_trigger_sample: [u64; SFX_COUNT],
}

impl RealtimeMixer {
    pub fn new(shared: Arc<AudioShared>, out_sample_rate: u32) -> Self {
        Self {
            shared,
            voices: [Voice::default(); MAX_VOICES],
            music: SoundtrackPlayer::new(out_sample_rate),
            rain: RainAmbience::new(out_sample_rate),
            out_rate: out_sample_rate.max(8000) as f32,
            hdr_env: 0.0,
            duck_env: 0.0,
            sample_clock: 1_000_000,
            last_trigger_sample: [0; SFX_COUNT],
        }
    }

    fn spawn_voice(&mut self, cmd: PlayCmd) {
        let idx = cmd.sfx as usize;
        if idx >= SFX_COUNT || self.shared.bank.variant_pcm(idx, cmd.variant).is_empty() {
            return;
        }
        let pol = &SFX_POLICIES[idx];

        // 1. Per-class cooldown throttle (eliminates machine-gun phase cancellation!)
        let min_gap = ((pol.min_cooldown_ms as f32) * 0.001 * self.out_rate) as u64;
        if self.sample_clock.saturating_sub(self.last_trigger_sample[idx]) < min_gap {
            return;
        }

        // 2. Per-class polyphony cap (keeps 300-unit mega-battles crisp & readable!)
        let mut class_count = 0u8;
        let mut free_slot: Option<usize> = None;
        let mut steal_slot: Option<usize> = None;
        let mut steal_score = f32::MAX;

        for i in 0..MAX_VOICES {
            let v = &self.voices[i];
            if !v.active {
                if free_slot.is_none() { free_slot = Some(i); }
            } else {
                if v.sfx_idx == idx { class_count += 1; }
                let score = (v.priority as f32) * 10.0 + (v.gain_l + v.gain_r);
                if v.priority <= pol.priority && score < steal_score {
                    steal_score = score;
                    steal_slot = Some(i);
                }
            }
        }
        if class_count >= pol.max_polyphony {
            return;
        }
        let slot = match free_slot.or(steal_slot) {
            Some(s) => s,
            None => return,
        };

        // Equal-power stereo pan law
        let p = (cmd.pan.clamp(-0.92, 0.92) + 1.0) * 0.5;
        let ang = p * std::f32::consts::FRAC_PI_2;
        let g = (cmd.gain * pol.base_gain).clamp(0.0, 1.5);
        let rate_ratio = (self.shared.bank.sample_rate as f32) / self.out_rate;

        self.voices[slot] = Voice {
            active: true,
            sfx_idx: idx,
            variant: cmd.variant,
            priority: pol.priority,
            pos: 0.0,
            step: (cmd.pitch.clamp(0.5, 2.0) * rate_ratio).max(0.1),
            gain_l: g * ang.cos(),
            gain_r: g * ang.sin(),
            lp_alpha: cmd.lowpass.clamp(0.08, 1.0),
            lp_state: 0.0,
        };
        self.last_trigger_sample[idx] = self.sample_clock;
    }

    /// Fill an interleaved audio buffer (`channels >= 1`) with zero allocations & zero locks.
    pub fn render_interleaved(&mut self, output: &mut [f32], channels: usize) {
        // Drain lock-free command ring buffer
        while let Some(cmd) = self.shared.queue.pop() {
            self.spawn_voice(cmd);
        }

        let muted = self.shared.master_muted.load(Ordering::Relaxed);
        if muted {
            output.fill(0.0);
            self.shared.active_voices.store(0, Ordering::Relaxed);
            return;
        }

        let master_vol = f32::from_bits(self.shared.master_vol_bits.load(Ordering::Relaxed));
        let music_on = self.shared.music_enabled.load(Ordering::Relaxed);
        let music_vol = f32::from_bits(self.shared.music_vol_bits.load(Ordering::Relaxed));
        let sfx_vol = f32::from_bits(self.shared.sfx_vol_bits.load(Ordering::Relaxed));
        let rain_vol = f32::from_bits(self.shared.rain_vol_bits.load(Ordering::Relaxed));
        let target_heat = f32::from_bits(self.shared.combat_heat_bits.load(Ordering::Relaxed));
        let target_rain = f32::from_bits(self.shared.rain_level_bits.load(Ordering::Relaxed));
        let target_track = MusicTrack::from_u8(self.shared.target_track.load(Ordering::Relaxed));

        let ch = channels.max(1);
        let frames = output.len() / ch;
        let bank = &self.shared.bank;

        for f in 0..frames {
            let mut high_l = 0.0f32;
            let mut high_r = 0.0f32;
            let mut low_l = 0.0f32;
            let mut low_r = 0.0f32;

            for v in &mut self.voices {
                if !v.active { continue; }
                let data = bank.variant_pcm(v.sfx_idx, v.variant);
                let i0 = v.pos as usize;
                if i0 >= data.len() {
                    v.active = false;
                    continue;
                }
                let i1 = (i0 + 1).min(data.len() - 1);
                let frac = v.pos - (i0 as f32);
                let raw = data[i0] * (1.0 - frac) + data[i1] * frac;
                v.lp_state += v.lp_alpha * (raw - v.lp_state);
                let sl = v.lp_state * v.gain_l;
                let sr = v.lp_state * v.gain_r;
                if v.priority >= HDR_HIGH_PRIORITY {
                    high_l += sl;
                    high_r += sr;
                } else {
                    low_l += sl;
                    low_r += sr;
                }
                v.pos += v.step;
            }

            // Battlefield HDR priority bus: heavy cannons, railguns, howitzers & explosions
            // smoothly duck background small-arms & impact chatter 4..7 dB for crystal punch!
            let high_energy = (high_l.abs() + high_r.abs()).min(1.6);
            let hdr_coeff = if high_energy > self.hdr_env { 0.012 } else { 0.00028 };
            self.hdr_env += (high_energy - self.hdr_env) * hdr_coeff;
            let low_duck = (1.0 - self.hdr_env * 0.44).clamp(0.45, 1.0);

            let sfx_l = high_l + low_l * low_duck;
            let sfx_r = high_r + low_r * low_duck;

            // Smooth auto-ducking of music bed during heavy artillery/explosions
            let sfx_energy = (sfx_l.abs() + sfx_r.abs()).min(1.5);
            let duck_coeff = if sfx_energy > self.duck_env { 0.004 } else { 0.00018 };
            self.duck_env += (sfx_energy - self.duck_env) * duck_coeff;
            let music_duck = (1.0 - self.duck_env * 0.30).clamp(0.52, 1.0);

            let (ml, mr) = self.music.next_frame(
                &self.shared.music_bank,
                target_track,
                music_on,
                target_heat,
            );
            let (mus_l, mus_r) = (ml * music_vol * music_duck, mr * music_vol * music_duck);

            let (rl, rr) = self.rain.next_frame(target_rain);
            let rain_duck = (0.76 + 0.24 * music_duck).clamp(0.76, 1.0);
            let (rain_l, rain_r) = (rl * rain_duck * rain_vol, rr * rain_duck * rain_vol);

            // Warm analog tanh soft-clipping master bus limiter (NEVER digitally clips!)
            let out_l = ((sfx_l * sfx_vol + mus_l + rain_l) * master_vol).tanh();
            let out_r = ((sfx_r * sfx_vol + mus_r + rain_r) * master_vol).tanh();

            let base = f * ch;
            if ch == 1 {
                output[base] = (out_l + out_r) * 0.5;
            } else {
                output[base] = out_l;
                output[base + 1] = out_r;
                for extra in 2..ch {
                    output[base + extra] = 0.0;
                }
            }
            self.sample_clock += 1;
        }

        let alive = self.voices.iter().filter(|v| v.active).count() as u32;
        self.shared.active_voices.store(alive, Ordering::Relaxed);
    }
}
