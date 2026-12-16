// ============================================================================
// NEON ORDER (Rust) — Low-Latency Native cpal Sound Engine Facade
//
// Features:
//   - Automatic ALSA / PipeWire output initialization via cpal (with zero-panic
//     silent fallback in headless CLI benchmarks / tests).
//   - 100% GGPO Rollback & Replay Safe: audio ONLY fires from live/playback
//     VisualEvents, never during rollback re-simulation!
//   - Spatial 2D panning & WARNO-style zoom-dependent lowpass attenuation.
// ============================================================================

pub mod mixer;
pub mod music;
pub mod rain;
pub mod synth;
#[cfg(target_arch = "wasm32")]
mod web_audio;

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
#[cfg(not(target_arch = "wasm32"))]
use cpal::{SampleFormat, Stream, StreamConfig};

use crate::audio::mixer::{AudioShared, PlayCmd, RealtimeMixer};
use crate::audio::music::{MusicBank, MusicTrack};
use crate::audio::synth::{SfxId, SoundBank, SFX_POLICIES};
#[cfg(target_arch = "wasm32")]
use crate::audio::web_audio::WebAudioEngine;
use crate::engine::sim::Simulation;
use crate::engine::types::*;

pub struct SoundEngine {
    shared: Arc<AudioShared>,
    #[cfg(not(target_arch = "wasm32"))]
    _stream: Option<Stream>,
    #[cfg(target_arch = "wasm32")]
    web_audio: RefCell<Option<WebAudioEngine>>,
    #[cfg(target_arch = "wasm32")]
    enable_hardware: bool,
    pub backend_label: String,
    rng: u32,
    combat_heat: f32,
}

impl SoundEngine {
    /// Initialize real-time audio stream (native PipeWire/ALSA via cpal, or Web Audio API on wasm32).
    pub fn new(enable_hardware: bool) -> Self {
        let bank = SoundBank::build(Some("assets/sfx"));
        let music_bank = if enable_hardware {
            MusicBank::load(Some("assets/music"))
        } else {
            MusicBank::empty()
        };
        let shared = AudioShared::with_music(bank, music_bank);

        #[cfg(not(target_arch = "wasm32"))]
        let (stream, label) = if enable_hardware {
            match Self::open_cpal_stream(shared.clone()) {
                Ok((st, desc)) => (Some(st), desc),
                Err(err) => (None, format!("SILENT ({err})")),
            }
        } else {
            (None, "HEADLESS".to_string())
        };

        #[cfg(target_arch = "wasm32")]
        let label = if enable_hardware {
            "WEBAUDIO (CLICK TO UNLOCK)".to_string()
        } else {
            "HEADLESS".to_string()
        };

        Self {
            shared,
            #[cfg(not(target_arch = "wasm32"))]
            _stream: stream,
            #[cfg(target_arch = "wasm32")]
            web_audio: RefCell::new(None),
            #[cfg(target_arch = "wasm32")]
            enable_hardware,
            backend_label: label,
            rng: 0x51a7_c0de,
            combat_heat: 0.18,
        }
    }

    /// On browsers, Web Audio API requires a user gesture before audio starts playing.
    /// Call on any pointer/key event to initialize & resume the hardware-threaded Web Audio graph.
    pub fn unlock_web_audio(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            if !self.enable_hardware {
                return;
            }
            {
                let slot = self.web_audio.borrow();
                if let Some(engine) = slot.as_ref() {
                    engine.resume_if_suspended();
                    return;
                }
            }
            if let Ok(engine) = WebAudioEngine::new(&self.shared) {
                self.backend_label = format!("WEBAUDIO {}HZ 2CH (HW)", engine.sample_rate());
                *self.web_audio.borrow_mut() = Some(engine);
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_cpal_stream(shared: Arc<AudioShared>) -> Result<(Stream, String), String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "no default audio device".to_string())?;
        let dev_name = device.name().unwrap_or_else(|_| "AudioOut".to_string());
        let supported = device
            .default_output_config()
            .map_err(|e| format!("config err: {e}"))?;
        let sr = supported.sample_rate().0;
        let ch = supported.channels() as usize;
        let fmt = supported.sample_format();
        let config: StreamConfig = supported.into();

        let err_fn = |err| {
            let _ = err; // non-fatal real-time stream warning
        };

        let mut mixer = RealtimeMixer::new(shared, sr);
        let stream = match fmt {
            SampleFormat::F32 => device.build_output_stream(
                &config,
                move |data: &mut [f32], _| mixer.render_interleaved(data, ch),
                err_fn,
                None,
            ),
            SampleFormat::I16 => {
                let mut scratch = Vec::<f32>::new();
                device.build_output_stream(
                    &config,
                    move |data: &mut [i16], _| {
                        if scratch.len() != data.len() { scratch.resize(data.len(), 0.0); }
                        mixer.render_interleaved(&mut scratch, ch);
                        for (dst, &src) in data.iter_mut().zip(scratch.iter()) {
                            *dst = (src.clamp(-1.0, 1.0) * 32767.0) as i16;
                        }
                    },
                    err_fn,
                    None,
                )
            }
            SampleFormat::U16 => {
                let mut scratch = Vec::<f32>::new();
                device.build_output_stream(
                    &config,
                    move |data: &mut [u16], _| {
                        if scratch.len() != data.len() { scratch.resize(data.len(), 0.0); }
                        mixer.render_interleaved(&mut scratch, ch);
                        for (dst, &src) in data.iter_mut().zip(scratch.iter()) {
                            *dst = ((src.clamp(-1.0, 1.0) * 0.5 + 0.5) * 65535.0) as u16;
                        }
                    },
                    err_fn,
                    None,
                )
            }
            other => return Err(format!("unsupported format {other:?}")),
        }
        .map_err(|e| format!("stream build: {e}"))?;

        stream.play().map_err(|e| format!("stream play: {e}"))?;
        Ok((stream, format!("{} {}HZ {}CH", dev_name.chars().take(12).collect::<String>(), sr, ch)))
    }

    #[inline]
    pub fn is_web_audio_unlocked(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            self.web_audio.borrow().as_ref().is_some_and(|e| e.is_running())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            true
        }
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    fn sync_web_gains(&self) {
        if let Some(engine) = self.web_audio.borrow_mut().as_mut() {
            engine.sync_gains(&self.shared);
        }
    }

    #[inline]
    fn jitter_pitch(&mut self, sfx: SfxId) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        let r = (((x & 0xffff) as f32) / 32768.0) - 1.0; // -1..+1
        1.0 + r * SFX_POLICIES[sfx as usize].pitch_jitter
    }

    pub fn play_ui(&mut self, sfx: SfxId) {
        let pitch = self.jitter_pitch(sfx);
        let cmd = PlayCmd { sfx, pan: 0.0, gain: 1.0, pitch, lowpass: 1.0 };
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(engine) = self.web_audio.borrow_mut().as_mut() {
                engine.play_sfx(&self.shared, cmd);
                return;
            }
        }
        self.shared.queue.push(cmd);
    }

    /// Spatial 2D playback given projected screen `(sx, sy)` relative to viewport `(vw, vh)` and zoom.
    pub fn play_spatial(&mut self, sfx: SfxId, screen_x: i32, screen_y: i32, view_w: i32, view_h: i32, zoom_factor: f32) {
        let cx = view_w as f32 * 0.5;
        let cy = view_h as f32 * 0.5;
        let dx = ((screen_x as f32) - cx) / cx.max(1.0);
        let dy = ((screen_y as f32) - cy) / cy.max(1.0);
        let dist = (dx * dx + dy * dy).sqrt();
        if dist > 2.3 { return; } // far off-screen — cull silently!

        let pan = (dx * 0.85).clamp(-0.9, 0.9);
        let dist_att = (1.0 / (1.0 + dist * dist * 0.55)).clamp(0.12, 1.0);
        // WARNO-style zoom acoustics: zoomed-in = crisp & loud, zoomed-out = softer & subtly filtered
        let zoom_gain = (0.72 + zoom_factor * 0.28).clamp(0.65, 1.15);
        let lowpass = (1.0 - dist * 0.32 - (1.0 - zoom_factor.min(1.0)) * 0.35).clamp(0.22, 1.0);
        let pitch = self.jitter_pitch(sfx);

        let cmd = PlayCmd {
            sfx,
            pan,
            gain: dist_att * zoom_gain,
            pitch,
            lowpass,
        };
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(engine) = self.web_audio.borrow_mut().as_mut() {
                engine.play_sfx(&self.shared, cmd);
                return;
            }
        }
        self.shared.queue.push(cmd);
    }

    /// Ingest simulation presentation events (NEVER called during GGPO rollback!).
    pub fn ingest_sim_events<F>(&mut self, sim: &Simulation, mut world_to_screen: F, view_w: i32, view_h: i32, zoom_factor: f32, fast_forward: bool)
    where
        F: FnMut(i32, i32) -> (i32, i32),
    {
        if fast_forward { return; }
        let mut heat_bump = 0.0f32;
        for i in 0..sim.ev_count {
            let ev = &sim.events[i];
            let (sx, sy) = world_to_screen(ev.x0 as i32, ev.y0 as i32);
            let sfx = match ev.kind {
                VEV_MUZZLE => {
                    heat_bump += 0.015;
                    match ev.val as u8 {
                        DMG_KINETIC_AP => SfxId::RailCannon,
                        DMG_AUTOCANNON => SfxId::Autocannon,
                        DMG_HEAT_AT | DMG_HE_BLAST => SfxId::HeatRocket,
                        DMG_EMP_PHASE => SfxId::EmpPhase,
                        DMG_AA_FLAK => SfxId::FlakAA,
                        _ => SfxId::SmallArms,
                    }
                }
                VEV_HIT | VEV_BLDG_HIT => SfxId::HitImpact,
                VEV_BOUNCE => { heat_bump += 0.02; SfxId::ArmorBounce }
                VEV_EXPLOSION => {
                    heat_bump += if ev.x1 > 16 { 0.14 } else { 0.06 };
                    if ev.x1 > 16 { SfxId::ExplosionHeavy } else { SfxId::ExplosionSmall }
                }
                VEV_BUILDING_COLLAPSE => { heat_bump += 0.22; SfxId::BuildingCollapse }
                VEV_JUMP_TAKEOFF => { heat_bump += 0.04; SfxId::JetpackTakeoff }
                VEV_JUMP_LAND => { heat_bump += 0.05; SfxId::JetpackLand }
                VEV_PHASE_BLINK => { heat_bump += 0.05; SfxId::PhaseBlink }
                VEV_SMOKE_POP => SfxId::SmokePop,
                VEV_UNLOAD | VEV_GARRISON => SfxId::UnloadDrop,
                VEV_FLOAT_TEXT if ev.text == "ERA BLOCK!" => SfxId::EraBlock,
                _ => continue,
            };
            self.play_spatial(sfx, sx, sy, view_w, view_h, zoom_factor);
        }

        // Update reactive music combat intensity (rises fast on heavy clashes, decays gracefully)
        self.combat_heat = ((self.combat_heat * 0.965) + heat_bump).clamp(0.16, 1.0);
        self.shared.combat_heat_bits.store(self.combat_heat.to_bits(), Ordering::Relaxed);
    }

    pub fn decay_music_idle(&mut self) {
        self.combat_heat = (self.combat_heat * 0.992).max(0.14);
        self.shared.combat_heat_bits.store(self.combat_heat.to_bits(), Ordering::Relaxed);
    }

    pub fn toggle_music(&self) -> bool {
        let next = !self.shared.music_enabled.load(Ordering::Relaxed);
        self.shared.music_enabled.store(next, Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        self.sync_web_gains();
        next
    }

    pub fn set_music_enabled(&self, enabled: bool) {
        self.shared.music_enabled.store(enabled, Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        self.sync_web_gains();
    }

    pub fn set_music_track(&self, track: MusicTrack) {
        self.shared.target_track.store(track as u8, Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        if let Some(engine) = self.web_audio.borrow_mut().as_mut() {
            engine.set_music_track(track);
        }
    }

    pub fn active_music_track(&self) -> MusicTrack {
        MusicTrack::from_u8(self.shared.target_track.load(Ordering::Relaxed))
    }

    pub fn loaded_music_tracks(&self) -> usize {
        self.shared.music_bank.loaded_count()
    }

    pub fn set_master_volume(&self, vol: f32) {
        self.shared.master_vol_bits.store(vol.clamp(0.0, 1.2).to_bits(), Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        self.sync_web_gains();
    }

    pub fn master_volume(&self) -> f32 {
        f32::from_bits(self.shared.master_vol_bits.load(Ordering::Relaxed))
    }

    pub fn set_music_volume(&self, vol: f32) {
        self.shared.music_vol_bits.store(vol.clamp(0.0, 1.2).to_bits(), Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        self.sync_web_gains();
    }

    pub fn music_volume(&self) -> f32 {
        f32::from_bits(self.shared.music_vol_bits.load(Ordering::Relaxed))
    }

    pub fn set_sfx_volume(&self, vol: f32) {
        self.shared.sfx_vol_bits.store(vol.clamp(0.0, 1.2).to_bits(), Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        self.sync_web_gains();
    }

    pub fn sfx_volume(&self) -> f32 {
        f32::from_bits(self.shared.sfx_vol_bits.load(Ordering::Relaxed))
    }

    pub fn set_rain_volume(&self, vol: f32) {
        self.shared.rain_vol_bits.store(vol.clamp(0.0, 1.2).to_bits(), Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        self.sync_web_gains();
    }

    pub fn rain_volume(&self) -> f32 {
        f32::from_bits(self.shared.rain_vol_bits.load(Ordering::Relaxed))
    }

    pub fn set_muted(&self, muted: bool) {
        self.shared.master_muted.store(muted, Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        self.sync_web_gains();
    }

    pub fn set_combat_heat(&mut self, heat: f32) {
        self.combat_heat = heat.clamp(0.0, 1.0);
        self.shared.combat_heat_bits.store(self.combat_heat.to_bits(), Ordering::Relaxed);
    }

    pub fn set_rain_level(&self, level: f32) {
        self.shared.rain_level_bits.store(level.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        self.sync_web_gains();
    }

    /// Create a deterministic offline stereo mixer sharing this SoundEngine's SFX queue & music state.
    pub fn create_offline_mixer(&self, sample_rate: u32) -> RealtimeMixer {
        RealtimeMixer::new(self.shared.clone(), sample_rate)
    }

    pub fn toggle_mute(&self) -> bool {
        let next = !self.shared.master_muted.load(Ordering::Relaxed);
        self.shared.master_muted.store(next, Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        self.sync_web_gains();
        next
    }

    pub fn is_muted(&self) -> bool { self.shared.master_muted.load(Ordering::Relaxed) }
    pub fn is_music_on(&self) -> bool { self.shared.music_enabled.load(Ordering::Relaxed) }
    pub fn active_voices(&self) -> u32 { self.shared.active_voices.load(Ordering::Relaxed) }
    pub fn combat_heat(&self) -> f32 { self.combat_heat }
}
