// ============================================================================
// NEON ORDER (Rust) — Hardware-Threaded Web Audio API Backend (WASM ONLY)
//
// Executes 100% on the browser's dedicated C++ AudioRenderThread:
//   - Music: 4 pre-decoded seamless stereo `AudioBuffer` loops routed through
//     per-track `BiquadFilterNode` -> `GainNode` -> `music_enable_gain` ->
//     `music_duck_gain` (hardware HDR auto-duck) -> `music_bus_gain`.
//   - Rain: Seamless 10 s pre-baked stereo `RainAmbience` hardware loop.
//   - SFX: All 27 studio weapon/combat classes x 3 round-robin `AudioBuffer`
//     variants + 4 UI cues spawned as one-shot `AudioBufferSourceNode` ->
//     optional `BiquadFilterNode` -> `StereoPannerNode` -> `GainNode`, routed
//     into either high-priority `sfx_bus_gain` (`priority >= 6`) or hardware
//     HDR-ducked `low_prio_sfx_gain` (`priority < 6`) so heavy cannons,
//     railguns, and explosions cut cleanly through 300-unit clashes!
//   - Master Bus: `master_gain` -> `DynamicsCompressorNode` -> `destination`.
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

use crate::audio::mixer::{AudioShared, PlayCmd, VoiceCmd, HDR_HIGH_PRIORITY};
use crate::audio::music::{MusicTrack, MUSIC_TRACK_COUNT};
use crate::audio::rain::RainAmbience;
use crate::audio::synth::{SFX_COUNT, SFX_POLICIES};
use crate::audio::voice::VOICE_SLOTS;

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
    music_duck_gain: GainNode,
    music_enable_gain: GainNode,
    sfx_bus_gain: GainNode,
    low_prio_sfx_gain: GainNode,
    voice_bus_gain: GainNode,
    rain_bus_gain: GainNode,
    _compressor: DynamicsCompressorNode,

    music_buffers: [Option<AudioBuffer>; MUSIC_TRACK_COUNT],
    /// `[sfx_id][variant_idx]` — 3 pre-uploaded mono studio AudioBuffers per combat SFX!
    sfx_buffers: Vec<Vec<Option<AudioBuffer>>>,
    /// `[slot][variant_idx]` — 69 pre-uploaded mono AI voice telemetry AudioBuffers!
    voice_buffers: Vec<Vec<Option<AudioBuffer>>>,
    active_voice: Option<(AudioBufferSourceNode, GainNode, u8, f64)>,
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
    last_voice_bus_g: f32,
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
        let _ = compressor.attack().set_value(0.004);
        let _ = compressor.release().set_value(0.08);
        compressor
            .connect_with_audio_node(&ctx.destination())
            .map_err(|e| format!("connect comp->dest: {e:?}"))?;

        let master_gain = ctx.create_gain().map_err(|e| format!("master_gain: {e:?}"))?;
        let music_bus_gain = ctx.create_gain().map_err(|e| format!("music_bus_gain: {e:?}"))?;
        let music_duck_gain = ctx.create_gain().map_err(|e| format!("music_duck_gain: {e:?}"))?;
        let music_enable_gain = ctx.create_gain().map_err(|e| format!("music_enable_gain: {e:?}"))?;
        let sfx_bus_gain = ctx.create_gain().map_err(|e| format!("sfx_bus_gain: {e:?}"))?;
        let low_prio_sfx_gain = ctx.create_gain().map_err(|e| format!("low_prio_sfx_gain: {e:?}"))?;
        let voice_bus_gain = ctx.create_gain().map_err(|e| format!("voice_bus_gain: {e:?}"))?;
        let rain_bus_gain = ctx.create_gain().map_err(|e| format!("rain_bus_gain: {e:?}"))?;

        master_gain
            .connect_with_audio_node(&compressor)
            .map_err(|e| format!("master->comp: {e:?}"))?;
        music_enable_gain
            .connect_with_audio_node(&music_duck_gain)
            .map_err(|e| format!("music_en->duck: {e:?}"))?;
        music_duck_gain
            .connect_with_audio_node(&music_bus_gain)
            .map_err(|e| format!("music_duck->bus: {e:?}"))?;
        music_bus_gain
            .connect_with_audio_node(&master_gain)
            .map_err(|e| format!("music->master: {e:?}"))?;
        low_prio_sfx_gain
            .connect_with_audio_node(&sfx_bus_gain)
            .map_err(|e| format!("low_prio->sfx: {e:?}"))?;
        sfx_bus_gain
            .connect_with_audio_node(&master_gain)
            .map_err(|e| format!("sfx->master: {e:?}"))?;
        voice_bus_gain
            .connect_with_audio_node(&master_gain)
            .map_err(|e| format!("voice->master: {e:?}"))?;
        rain_bus_gain
            .connect_with_audio_node(&master_gain)
            .map_err(|e| format!("rain->master: {e:?}"))?;

        // Initialize bus levels from shared atomics
        let muted = shared.master_muted.load(Ordering::Relaxed);
        let master_vol = f32::from_bits(shared.master_vol_bits.load(Ordering::Relaxed));
        let music_on = shared.music_enabled.load(Ordering::Relaxed);
        let music_vol = f32::from_bits(shared.music_vol_bits.load(Ordering::Relaxed));
        let sfx_vol = f32::from_bits(shared.sfx_vol_bits.load(Ordering::Relaxed));
        let voice_vol = f32::from_bits(shared.voice_vol_bits.load(Ordering::Relaxed));
        let rain_vol = f32::from_bits(shared.rain_vol_bits.load(Ordering::Relaxed));
        let rain_lvl = f32::from_bits(shared.rain_level_bits.load(Ordering::Relaxed));
        let target_track = MusicTrack::from_u8(shared.target_track.load(Ordering::Relaxed));

        let init_master = if muted { 0.0 } else { master_vol };
        let init_music_en = if music_on { 1.0 } else { 0.0 };
        let init_rain = rain_vol * rain_lvl;
        master_gain.gain().set_value(init_master);
        music_bus_gain.gain().set_value(music_vol);
        music_duck_gain.gain().set_value(1.0);
        music_enable_gain.gain().set_value(init_music_en);
        sfx_bus_gain.gain().set_value(sfx_vol);
        low_prio_sfx_gain.gain().set_value(1.0);
        voice_bus_gain.gain().set_value(voice_vol);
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

        // 2. Upload all pre-decoded studio mono round-robin SFX variants into hardware AudioBuffers
        let sfx_sr = shared.bank.sample_rate.max(8000) as f32;
        let mut sfx_buffers = Vec::with_capacity(SFX_COUNT);
        for i in 0..SFX_COUNT {
            let mut vars = Vec::new();
            for pcm in &shared.bank.buffers[i] {
                if pcm.is_empty() {
                    vars.push(None);
                } else if let Ok(ab) = ctx.create_buffer(1, pcm.len() as u32, sfx_sr) {
                    let _ = ab.copy_to_channel(pcm, 0);
                    vars.push(Some(ab));
                } else {
                    vars.push(None);
                }
            }
            sfx_buffers.push(vars);
        }

        // 2b. Upload all 69 pre-decoded mono AI voice telemetry AudioBuffers
        let voice_sr = shared.voice_bank.sample_rate.max(8000) as f32;
        let mut voice_buffers = Vec::with_capacity(VOICE_SLOTS);
        for s in 0..VOICE_SLOTS {
            let mut vars = Vec::new();
            if let Some(slot_vars) = shared.voice_bank.slots.get(s) {
                for pcm in slot_vars {
                    if pcm.is_empty() {
                        vars.push(None);
                    } else if let Ok(ab) = ctx.create_buffer(1, pcm.len() as u32, voice_sr) {
                        let _ = ab.copy_to_channel(pcm, 0);
                        vars.push(Some(ab));
                    } else {
                        vars.push(None);
                    }
                }
            }
            voice_buffers.push(vars);
        }

        // 3. Pre-bake a seamless 10-second stereo RainAmbience hardware loop (0% main-thread CPU!)
        let rain_source = Self::start_rain_loop(&ctx, sr as u32, &rain_bus_gain);

        let _ = ctx.resume();

        let mut engine = Self {
            ctx,
            master_gain,
            music_bus_gain,
            music_duck_gain,
            music_enable_gain,
            sfx_bus_gain,
            low_prio_sfx_gain,
            voice_bus_gain,
            rain_bus_gain,
            _compressor: compressor,
            music_buffers,
            sfx_buffers,
            voice_buffers,
            active_voice: None,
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
            last_voice_bus_g: voice_vol,
            last_rain_bus_g: init_rain,
        };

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
        let voice_vol = f32::from_bits(shared.voice_vol_bits.load(Ordering::Relaxed));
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
        if (voice_vol - self.last_voice_bus_g).abs() > 1e-4 {
            let _ = self.voice_bus_gain.gain().set_target_at_time(voice_vol, now, 0.03);
            self.last_voice_bus_g = voice_vol;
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
        let vars = &self.sfx_buffers[idx];
        if vars.is_empty() {
            return;
        }
        let v_slot = (cmd.variant as usize) % vars.len();
        let Some(ab) = vars[v_slot].as_ref() else {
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

        // Route into HDR high-priority vs duckable low-priority SFX bus!
        let dest_bus = if pol.priority >= HDR_HIGH_PRIORITY {
            &self.sfx_bus_gain
        } else {
            &self.low_prio_sfx_gain
        };
        if gain.connect_with_audio_node(dest_bus).is_err() { return; }

        if src.start().is_ok() {
            // Hardware-scheduled HDR ducking when heavy weapons/explosions fire!
            if pol.priority >= HDR_HIGH_PRIORITY && pol.priority < 10 && g > 0.25 {
                let duck_low = (1.0 - (g * 0.42).min(0.48)).clamp(0.50, 0.85);
                let p_low = self.low_prio_sfx_gain.gain();
                let _ = p_low.cancel_scheduled_values(now);
                let _ = p_low.set_target_at_time(duck_low, now, 0.012);
                let _ = p_low.set_target_at_time(1.0, now + 0.08, 0.14);

                let duck_mus = (1.0 - (g * 0.28).min(0.32)).clamp(0.65, 0.90);
                let p_mus = self.music_duck_gain.gain();
                let _ = p_mus.cancel_scheduled_values(now);
                let _ = p_mus.set_target_at_time(duck_mus, now, 0.020);
                let _ = p_mus.set_target_at_time(1.0, now + 0.12, 0.22);
            }

            self.last_trigger_time[idx] = now;
            let dur = ab.duration() / (pitch as f64);
            self.active_sfx_ends.push((idx, now + dur));
            shared.active_voices.store(self.active_sfx_ends.len() as u32, Ordering::Relaxed);
        }
    }

    /// Single-channel hardware-threaded AI voice bus with priority preemption & music/chatter ducking.
    pub(crate) fn play_voice(&mut self, shared: &Arc<AudioShared>, cmd: VoiceCmd) {
        if shared.master_muted.load(Ordering::Relaxed) || !self.is_running() {
            return;
        }
        let slot = cmd.slot as usize;
        let Some(vars) = self.voice_buffers.get(slot) else { return; };
        if vars.is_empty() {
            return;
        }
        let Some(ab) = vars[(cmd.variant as usize) % vars.len()].as_ref() else { return; };

        let now = self.ctx.current_time();
        if let Some((old_src, old_gain, old_prio, old_end)) = self.active_voice.take() {
            if now < old_end {
                if cmd.priority <= old_prio {
                    self.active_voice = Some((old_src, old_gain, old_prio, old_end));
                    return;
                }
                let _ = old_gain.gain().cancel_scheduled_values(now);
                let _ = old_gain.gain().set_value_at_time(old_gain.gain().value().max(0.001), now);
                let _ = old_gain.gain().linear_ramp_to_value_at_time(0.0001, now + 0.018);
                let sched: &AudioScheduledSourceNode = old_src.as_ref();
                let _ = sched.stop_with_when(now + 0.022);
            } else {
                let _ = old_src.disconnect();
                let _ = old_gain.disconnect();
            }
        }

        let Ok(src) = self.ctx.create_buffer_source() else { return; };
        let Ok(gain) = self.ctx.create_gain() else { return; };
        src.set_buffer(Some(ab));
        gain.gain().set_value(cmd.gain.clamp(0.0, 1.3));
        if src.connect_with_audio_node(&gain).is_err() { return; }
        if gain.connect_with_audio_node(&self.voice_bus_gain).is_err() { return; }

        if src.start().is_ok() {
            let dur = ab.duration();
            // Smoothly dip music & low-priority chatter during AI speech so every word stays crisp!
            let p_mus = self.music_duck_gain.gain();
            let _ = p_mus.cancel_scheduled_values(now);
            let _ = p_mus.set_target_at_time(0.74, now, 0.035);
            let _ = p_mus.set_target_at_time(1.0, now + dur, 0.18);

            let p_low = self.low_prio_sfx_gain.gain();
            let _ = p_low.cancel_scheduled_values(now);
            let _ = p_low.set_target_at_time(0.76, now, 0.025);
            let _ = p_low.set_target_at_time(1.0, now + dur, 0.14);

            self.active_voice = Some((src, gain, cmd.priority, now + dur));
        }
    }
}
