// ============================================================================
// NEON ORDER (Rust) — Hardware-Threaded Web Audio API Backend (WASM ONLY)
//
// Replaces the deprecated main-thread `ScriptProcessorNode` (which suffered
// buffer underruns whenever single-threaded WASM canvas frames or map bakes
// exceeded ~42 ms) with a 100% native Web Audio node graph executing on the
// browser's dedicated C++ AudioRenderThread:
//
//   - Music: 4 pre-decoded seamless stereo `AudioBuffer` loops routed through
//     per-track `BiquadFilterNode` (distance veil) + `GainNode` with smooth
//     hardware-scheduled fade-out -> 0.30s breath -> S-curve bloom transitions.
//   - Rain: Seamless 10 s pre-baked stereo `RainAmbience` loop with hardware
//     `setTargetAtTime` volume smoothing.
//   - SFX: Pre-uploaded mono `AudioBuffer`s spawned as one-shot hardware
//     `AudioBufferSourceNode` -> optional `BiquadFilterNode` -> `StereoPannerNode`
//     -> `GainNode` with identical cooldown & polyphony caps to native `cpal`.
//   - Master Bus: `master_gain` -> `DynamicsCompressorNode` (soft limiter) ->
//     `ctx.destination()`.
//
// Native desktop builds (`#[cfg(not(target_arch = "wasm32"))]`) NEVER compile
// or execute this file — native `cpal` audio remains 100% untouched!
// ============================================================================

#![cfg(target_arch = "wasm32")]

use std::sync::atomic::Ordering;
use std::sync::Arc;

use web_sys::{
    AudioBuffer, AudioBufferSourceNode, AudioContext, AudioContextState, AudioScheduledSourceNode,
    BiquadFilterNode, BiquadFilterType, DynamicsCompressorNode, GainNode,
};

use crate::audio::mixer::{AudioShared, PlayCmd};
use crate::audio::music::{MusicTrack, MUSIC_TRACK_COUNT};
use crate::audio::rain::RainAmbience;
use crate::audio::synth::{SFX_COUNT, SFX_POLICIES};

const MAX_WEB_SFX_VOICES: usize = 48;

struct ActiveMusicTrack {
    track: MusicTrack,
    source: AudioBufferSourceNode,
    filter: BiquadFilterNode,
    gain: GainNode,
    start_at: f64,
    stop_at: Option<f64>,
}

pub(crate) struct WebAudioEngine {
    ctx: AudioContext,
    master_gain: GainNode,
    music_bus_gain: GainNode,
    music_enable_gain: GainNode,
    sfx_bus_gain: GainNode,
    rain_bus_gain: GainNode,
    _compressor: DynamicsCompressorNode,

    music_buffers: [Option<AudioBuffer>; MUSIC_TRACK_COUNT],
    sfx_buffers: Vec<Option<AudioBuffer>>,
    _rain_source: Option<AudioBufferSourceNode>,

    current_music: Option<ActiveMusicTrack>,
    fading_music: Vec<ActiveMusicTrack>,
    desired_track: MusicTrack,

    last_trigger_time: [f64; SFX_COUNT],
    active_sfx_ends: Vec<(usize, f64)>,
    last_master_g: f32,
    last_music_en_g: f32,
    last_music_bus_g: f32,
    last_sfx_bus_g: f32,
    last_rain_bus_g: f32,
}

impl WebAudioEngine {
    pub(crate) fn new(shared: &Arc<AudioShared>) -> Result<Self, String> {
        let ctx = AudioContext::new().map_err(|e| format!("AudioContext::new: {e:?}"))?;
        let sr = ctx.sample_rate().max(22050.0);

        // Master soft-limiting dynamics compressor -> destination
        let compressor = ctx
            .create_dynamics_compressor()
            .map_err(|e| format!("create_dynamics_compressor: {e:?}"))?;
        let _ = compressor.threshold().set_value(-6.0);
        let _ = compressor.knee().set_value(12.0);
        let _ = compressor.ratio().set_value(4.0);
        let _ = compressor.attack().set_value(0.005);
        let _ = compressor.release().set_value(0.08);
        compressor
            .connect_with_audio_node(&ctx.destination())
            .map_err(|e| format!("connect comp->dest: {e:?}"))?;

        let master_gain = ctx.create_gain().map_err(|e| format!("master_gain: {e:?}"))?;
        let music_bus_gain = ctx.create_gain().map_err(|e| format!("music_bus_gain: {e:?}"))?;
        let music_enable_gain = ctx.create_gain().map_err(|e| format!("music_enable_gain: {e:?}"))?;
        let sfx_bus_gain = ctx.create_gain().map_err(|e| format!("sfx_bus_gain: {e:?}"))?;
        let rain_bus_gain = ctx.create_gain().map_err(|e| format!("rain_bus_gain: {e:?}"))?;

        master_gain
            .connect_with_audio_node(&compressor)
            .map_err(|e| format!("master->comp: {e:?}"))?;
        music_enable_gain
            .connect_with_audio_node(&music_bus_gain)
            .map_err(|e| format!("music_en->bus: {e:?}"))?;
        music_bus_gain
            .connect_with_audio_node(&master_gain)
            .map_err(|e| format!("music->master: {e:?}"))?;
        sfx_bus_gain
            .connect_with_audio_node(&master_gain)
            .map_err(|e| format!("sfx->master: {e:?}"))?;
        rain_bus_gain
            .connect_with_audio_node(&master_gain)
            .map_err(|e| format!("rain->master: {e:?}"))?;

        // Initialize bus levels from shared atomics
        let muted = shared.master_muted.load(Ordering::Relaxed);
        let master_vol = f32::from_bits(shared.master_vol_bits.load(Ordering::Relaxed));
        let music_on = shared.music_enabled.load(Ordering::Relaxed);
        let music_vol = f32::from_bits(shared.music_vol_bits.load(Ordering::Relaxed));
        let sfx_vol = f32::from_bits(shared.sfx_vol_bits.load(Ordering::Relaxed));
        let rain_vol = f32::from_bits(shared.rain_vol_bits.load(Ordering::Relaxed));
        let rain_lvl = f32::from_bits(shared.rain_level_bits.load(Ordering::Relaxed));
        let target_track = MusicTrack::from_u8(shared.target_track.load(Ordering::Relaxed));

        let init_master = if muted { 0.0 } else { master_vol };
        let init_music_en = if music_on { 1.0 } else { 0.0 };
        let init_rain = rain_vol * rain_lvl;
        master_gain.gain().set_value(init_master);
        music_bus_gain.gain().set_value(music_vol);
        music_enable_gain.gain().set_value(init_music_en);
        sfx_bus_gain.gain().set_value(sfx_vol);
        rain_bus_gain.gain().set_value(init_rain);

        // 1. Upload pre-decoded seamless stereo music loops into hardware AudioBuffers
        let mut music_buffers: [Option<AudioBuffer>; MUSIC_TRACK_COUNT] = [None, None, None, None];
        for i in 0..MUSIC_TRACK_COUNT {
            if let Some(tb) = &shared.music_bank.tracks[i] {
                if tb.frames > 0 {
                    if let Ok(ab) = ctx.create_buffer(2, tb.frames as u32, tb.sample_rate as f32) {
                        const SCALE: f32 = 1.0 / 32768.0;
                        let mut left = Vec::with_capacity(tb.frames);
                        let mut right = Vec::with_capacity(tb.frames);
                        for f in 0..tb.frames {
                            let b = f * 2;
                            left.push(tb.samples[b] as f32 * SCALE);
                            right.push(tb.samples[b + 1] as f32 * SCALE);
                        }
                        let _ = ab.copy_to_channel(&left, 0);
                        let _ = ab.copy_to_channel(&right, 1);
                        music_buffers[i] = Some(ab);
                    }
                }
            }
        }

        // 2. Upload pre-baked mono SFX buffers into hardware AudioBuffers
        let sfx_sr = shared.bank.sample_rate.max(8000) as f32;
        let mut sfx_buffers = Vec::with_capacity(SFX_COUNT);
        for i in 0..SFX_COUNT {
            let pcm = &shared.bank.buffers[i];
            if pcm.is_empty() {
                sfx_buffers.push(None);
            } else if let Ok(ab) = ctx.create_buffer(1, pcm.len() as u32, sfx_sr) {
                let _ = ab.copy_to_channel(pcm, 0);
                sfx_buffers.push(Some(ab));
            } else {
                sfx_buffers.push(None);
            }
        }

        // 3. Pre-bake a seamless 10-second stereo RainAmbience hardware loop (0% main-thread CPU!)
        let rain_source = Self::start_rain_loop(&ctx, sr as u32, &rain_bus_gain);

        let _ = ctx.resume();

        let mut engine = Self {
            ctx,
            master_gain,
            music_bus_gain,
            music_enable_gain,
            sfx_bus_gain,
            rain_bus_gain,
            _compressor: compressor,
            music_buffers,
            sfx_buffers,
            _rain_source: rain_source,
            current_music: None,
            fading_music: Vec::new(),
            desired_track: target_track,
            last_trigger_time: [-10.0; SFX_COUNT],
            active_sfx_ends: Vec::with_capacity(MAX_WEB_SFX_VOICES),
            last_master_g: init_master,
            last_music_en_g: init_music_en,
            last_music_bus_g: music_vol,
            last_sfx_bus_g: sfx_vol,
            last_rain_bus_g: init_rain,
        };

        // Start initial soundtrack with a gentle 1.0 s bloom
        engine.start_track(target_track, 0.0, 1.05);
        Ok(engine)
    }

    fn start_rain_loop(ctx: &AudioContext, sr: u32, dest: &GainNode) -> Option<AudioBufferSourceNode> {
        let rate = sr.clamp(22050, 48000);
        let loop_frames = (rate as usize) * 10;
        let xfade_frames = ((rate as f32) * 1.5) as usize;
        let warmup_frames = (rate as usize) * 2;

        let mut rain = RainAmbience::new(rate);
        for _ in 0..warmup_frames {
            let _ = rain.next_frame(1.0);
        }

        let mut left = vec![0.0f32; loop_frames];
        let mut right = vec![0.0f32; loop_frames];
        for i in 0..loop_frames {
            let (l, r) = rain.next_frame(1.0);
            left[i] = l;
            right[i] = r;
        }
        // Equal-power cosine crossfade tail -> head so the 10s loop seam is 100% inaudible
        for i in 0..xfade_frames {
            let (tl, tr) = rain.next_frame(1.0);
            let t = (i as f32) / (xfade_frames as f32);
            let ang = t * std::f32::consts::FRAC_PI_2;
            let g_in = ang.sin();
            let g_out = ang.cos();
            left[i] = left[i] * g_in + tl * g_out;
            right[i] = right[i] * g_in + tr * g_out;
        }

        let ab = ctx.create_buffer(2, loop_frames as u32, rate as f32).ok()?;
        ab.copy_to_channel(&left, 0).ok()?;
        ab.copy_to_channel(&right, 1).ok()?;

        let src = ctx.create_buffer_source().ok()?;
        src.set_buffer(Some(&ab));
        src.set_loop(true);
        src.connect_with_audio_node(dest).ok()?;
        src.start().ok()?;
        Some(src)
    }

    #[inline]
    pub(crate) fn sample_rate(&self) -> u32 {
        self.ctx.sample_rate().max(22050.0) as u32
    }

    #[inline]
    pub(crate) fn is_running(&self) -> bool {
        self.ctx.state() == AudioContextState::Running
    }

    pub(crate) fn resume_if_suspended(&self) {
        if self.ctx.state() == AudioContextState::Suspended {
            let _ = self.ctx.resume();
        }
    }

    fn prune_finished_music(&mut self, now: f64) {
        self.fading_music.retain(|m| {
            if let Some(stop_t) = m.stop_at {
                if now >= stop_t + 0.1 {
                    let _ = m.source.disconnect();
                    let _ = m.filter.disconnect();
                    let _ = m.gain.disconnect();
                    return false;
                }
            }
            true
        });
    }

    fn start_track(&mut self, track: MusicTrack, delay_s: f64, fade_in_s: f64) {
        let Some(ab) = self.music_buffers[track as usize].as_ref() else {
            return;
        };
        let Ok(src) = self.ctx.create_buffer_source() else { return };
        let Ok(filter) = self.ctx.create_biquad_filter() else { return };
        let Ok(gain) = self.ctx.create_gain() else { return };

        src.set_buffer(Some(ab));
        src.set_loop(true);

        filter.set_type(BiquadFilterType::Lowpass);
        filter.q().set_value(0.707);

        let now = self.ctx.current_time();
        let t_start = now + delay_s.max(0.0);
        let t_end = t_start + fade_in_s.max(0.05);

        // Gentle distance-curtain bloom: filter opens 1.4 kHz -> 20 kHz as gain rises 0 -> 1
        let _ = filter.frequency().set_value_at_time(1400.0, t_start);
        let _ = filter.frequency().exponential_ramp_to_value_at_time(20000.0, t_end);
        let _ = gain.gain().set_value_at_time(0.0001, t_start);
        let _ = gain.gain().linear_ramp_to_value_at_time(1.0, t_end);

        if src.connect_with_audio_node(&filter).is_err() { return; }
        if filter.connect_with_audio_node(&gain).is_err() { return; }
        if gain.connect_with_audio_node(&self.music_enable_gain).is_err() { return; }

        if src.start_with_when(t_start).is_err() {
            return;
        }

        self.current_music = Some(ActiveMusicTrack {
            track,
            source: src,
            filter,
            gain,
            start_at: t_start,
            stop_at: None,
        });
    }

    pub(crate) fn set_music_track(&mut self, track: MusicTrack) {
        if self.desired_track == track && self.current_music.as_ref().is_some_and(|m| m.track == track) {
            return;
        }
        self.desired_track = track;
        let now = self.ctx.current_time();
        self.prune_finished_music(now);

        let mut had_audible = false;
        if let Some(mut old) = self.current_music.take() {
            if now < old.start_at {
                // Superseded before it even started playing — stop immediately!
                let sched: &AudioScheduledSourceNode = old.source.as_ref();
                let _ = sched.stop();
                let _ = old.source.disconnect();
                let _ = old.filter.disconnect();
                let _ = old.gain.disconnect();
            } else {
                had_audible = true;
                let fade_out_s = 1.45;
                let t_stop = now + fade_out_s + 0.08;
                let cur_g = old.gain.gain().value().max(0.0001);
                let cur_f = old.filter.frequency().value().clamp(1350.0, 20000.0);
                let _ = old.gain.gain().cancel_scheduled_values(now);
                let _ = old.gain.gain().set_value_at_time(cur_g, now);
                let _ = old.gain.gain().linear_ramp_to_value_at_time(0.0001, now + fade_out_s);
                let _ = old.filter.frequency().cancel_scheduled_values(now);
                let _ = old.filter.frequency().set_value_at_time(cur_f, now);
                let _ = old.filter.frequency().exponential_ramp_to_value_at_time(1350.0, now + fade_out_s);
                let sched: &AudioScheduledSourceNode = old.source.as_ref();
                let _ = sched.stop_with_when(t_stop);
                old.stop_at = Some(t_stop);
                self.fading_music.push(old);
            }
        }

        // Smooth 3-stage cinematic transition: 1.45s fade-out -> 0.25s breath -> 1.35s bloom
        let delay = if had_audible { 1.70 } else { 0.05 };
        self.start_track(track, delay, 1.35);
    }

    pub(crate) fn sync_gains(&mut self, shared: &Arc<AudioShared>) {
        let now = self.ctx.current_time();
        let muted = shared.master_muted.load(Ordering::Relaxed);
        let master_vol = f32::from_bits(shared.master_vol_bits.load(Ordering::Relaxed));
        let music_on = shared.music_enabled.load(Ordering::Relaxed);
        let music_vol = f32::from_bits(shared.music_vol_bits.load(Ordering::Relaxed));
        let sfx_vol = f32::from_bits(shared.sfx_vol_bits.load(Ordering::Relaxed));
        let rain_vol = f32::from_bits(shared.rain_vol_bits.load(Ordering::Relaxed));
        let rain_lvl = f32::from_bits(shared.rain_level_bits.load(Ordering::Relaxed));

        let tgt_master = if muted { 0.0 } else { master_vol };
        let tgt_music_en = if music_on { 1.0 } else { 0.0 };
        let tgt_rain = rain_vol * rain_lvl;

        if (tgt_master - self.last_master_g).abs() > 1e-4 {
            let _ = self.master_gain.gain().set_target_at_time(tgt_master, now, 0.035);
            self.last_master_g = tgt_master;
        }
        if (tgt_music_en - self.last_music_en_g).abs() > 1e-4 {
            let _ = self.music_enable_gain.gain().set_target_at_time(tgt_music_en, now, 0.08);
            self.last_music_en_g = tgt_music_en;
        }
        if (music_vol - self.last_music_bus_g).abs() > 1e-4 {
            let _ = self.music_bus_gain.gain().set_target_at_time(music_vol, now, 0.04);
            self.last_music_bus_g = music_vol;
        }
        if (sfx_vol - self.last_sfx_bus_g).abs() > 1e-4 {
            let _ = self.sfx_bus_gain.gain().set_target_at_time(sfx_vol, now, 0.03);
            self.last_sfx_bus_g = sfx_vol;
        }
        if (tgt_rain - self.last_rain_bus_g).abs() > 1e-4 {
            let _ = self.rain_bus_gain.gain().set_target_at_time(tgt_rain, now, 0.14);
            self.last_rain_bus_g = tgt_rain;
        }
    }

    pub(crate) fn play_sfx(&mut self, shared: &Arc<AudioShared>, cmd: PlayCmd) {
        if shared.master_muted.load(Ordering::Relaxed) || !self.is_running() {
            return;
        }
        let idx = cmd.sfx as usize;
        if idx >= SFX_COUNT {
            return;
        }
        let Some(ab) = self.sfx_buffers[idx].as_ref() else {
            return;
        };
        let pol = &SFX_POLICIES[idx];
        let now = self.ctx.current_time();

        // 1. Per-class cooldown throttle (matches native RealtimeMixer)
        let min_gap = (pol.min_cooldown_ms as f64) * 0.001;
        if now - self.last_trigger_time[idx] < min_gap {
            return;
        }

        // 2. Prune completed voices and enforce per-class & global polyphony caps
        self.active_sfx_ends.retain(|&(_, end_t)| end_t > now);
        if self.active_sfx_ends.len() >= MAX_WEB_SFX_VOICES {
            return;
        }
        let class_count = self.active_sfx_ends.iter().filter(|&&(c, _)| c == idx).count();
        if class_count >= pol.max_polyphony as usize {
            return;
        }

        let Ok(src) = self.ctx.create_buffer_source() else { return };
        let Ok(gain) = self.ctx.create_gain() else { return };
        let Ok(panner) = self.ctx.create_stereo_panner() else { return };

        let pitch = cmd.pitch.clamp(0.5, 2.0);
        let g = (cmd.gain * pol.base_gain).clamp(0.0, 1.5);
        src.set_buffer(Some(ab));
        src.playback_rate().set_value(pitch);
        gain.gain().set_value(g);
        panner.pan().set_value(cmd.pan.clamp(-0.92, 0.92));

        let lp = cmd.lowpass.clamp(0.08, 1.0);
        if lp < 0.94 {
            if let Ok(flt) = self.ctx.create_biquad_filter() {
                flt.set_type(BiquadFilterType::Lowpass);
                flt.frequency().set_value(600.0 + lp * lp * 9400.0);
                flt.q().set_value(0.65);
                if src.connect_with_audio_node(&flt).is_err() { return; }
                if flt.connect_with_audio_node(&panner).is_err() { return; }
            } else if src.connect_with_audio_node(&panner).is_err() {
                return;
            }
        } else if src.connect_with_audio_node(&panner).is_err() {
            return;
        }

        if panner.connect_with_audio_node(&gain).is_err() { return; }
        if gain.connect_with_audio_node(&self.sfx_bus_gain).is_err() { return; }

        if src.start().is_ok() {
            self.last_trigger_time[idx] = now;
            let dur = ab.duration() / (pitch as f64);
            self.active_sfx_ends.push((idx, now + dur));
            shared.active_voices.store(self.active_sfx_ends.len() as u32, Ordering::Relaxed);
        }
    }
}
