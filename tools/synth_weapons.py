#!/usr/bin/env python3
"""
NEON ORDER — Studio-Grade 27-Class (81-Variant) Weapon & Battlefield SFX Pipeline
=================================================================================
Produces AAA RTS weapon & combat SFX (Company of Heroes / WARNO / StarCraft II /
Brigador craft) and packs them into `assets/sfx_pack.nosx` (compact mono Ogg Vorbis):
  1. Layer 1 — Physical / Mechanical Attack Transients (supersonic cracks, Csound
     modal steel breeches/rails/ricochets, pressurized launch tubes, igniters)
  2. Layer 2 — Calibrated Sub-Bass & Asymmetrically Saturated Midrange Body
  3. Layer 3 — Real FFT-Convolved Outdoor Battlefield Tails (Fulda Urban Canyon
     concrete slapback + Black Forest damp timberline decay)
  4. Horizontal Variation — 3 genuinely distinct round-robin variants per class
  5. Automated Acoustic QA — Peak dBFS, RMS, Crest Factor, Spectral Centroid,
     low/mid/2.5-5.5k energy balance, and SoX spectrogram contact sheets.

Usage:
  python3 tools/synth_weapons.py --audition /path/to/out_dir
  python3 tools/synth_weapons.py --pack-nosx assets/sfx_pack.nosx --qa-dir /path/to/qa
"""

from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
import math
import struct
import subprocess
import tempfile
import warnings
from pathlib import Path

import numpy as np
from scipy.io import wavfile
from scipy.io.wavfile import WavFileWarning
from scipy.signal import butter, fftconvolve, sosfilt

warnings.filterwarnings("ignore", category=WavFileWarning)

SR = 44_100
VARIANTS = 3


# =============================================================================
# Core DSP Building Blocks (Zero-aliasing, DC-clean, zero-click studio headroom)
# =============================================================================

def db(v_db: float) -> float:
    return 10.0 ** (v_db / 20.0)


def dc_block(x: np.ndarray, hz: float = 28.0) -> np.ndarray:
    sos = butter(2, hz / (SR * 0.5), btype="highpass", output="sos")
    return sosfilt(sos, x)


def lp(x: np.ndarray, hz: float, order: int = 2) -> np.ndarray:
    nyq = SR * 0.5
    c = float(np.clip(hz / nyq, 1e-4, 0.995))
    sos = butter(order, c, btype="lowpass", output="sos")
    return sosfilt(sos, x)


def hp(x: np.ndarray, hz: float, order: int = 2) -> np.ndarray:
    nyq = SR * 0.5
    c = float(np.clip(hz / nyq, 1e-4, 0.995))
    sos = butter(order, c, btype="highpass", output="sos")
    return sosfilt(sos, x)


def bp(x: np.ndarray, lo_hz: float, hi_hz: float, order: int = 2) -> np.ndarray:
    nyq = SR * 0.5
    lo = float(np.clip(lo_hz / nyq, 1e-4, 0.98))
    hi = float(np.clip(hi_hz / nyq, lo + 1e-3, 0.995))
    sos = butter(order, [lo, hi], btype="bandpass", output="sos")
    return sosfilt(sos, x)


def biquad_peak(x: np.ndarray, f0: float, q: float, gain_db: float) -> np.ndarray:
    a = 10.0 ** (gain_db / 40.0)
    w0 = 2.0 * math.pi * float(np.clip(f0, 20.0, SR * 0.46)) / SR
    cw = math.cos(w0)
    sw = math.sin(w0)
    alpha = sw / (2.0 * max(q, 0.1))
    b0 = 1.0 + alpha * a
    b1 = -2.0 * cw
    b2 = 1.0 - alpha * a
    a0 = 1.0 + alpha / a
    a1 = -2.0 * cw
    a2 = 1.0 - alpha / a
    sos = np.array([[b0 / a0, b1 / a0, b2 / a0, 1.0, a1 / a0, a2 / a0]], dtype=np.float64)
    return sosfilt(sos, x)


def biquad_band(x: np.ndarray, f0: float, q: float) -> np.ndarray:
    w0 = 2.0 * math.pi * float(np.clip(f0, 20.0, SR * 0.46)) / SR
    cw = math.cos(w0)
    sw = math.sin(w0)
    alpha = sw / (2.0 * max(q, 0.25))
    b0 = alpha
    b1 = 0.0
    b2 = -alpha
    a0 = 1.0 + alpha
    a1 = -2.0 * cw
    a2 = 1.0 - alpha
    sos = np.array([[b0 / a0, b1 / a0, b2 / a0, 1.0, a1 / a0, a2 / a0]], dtype=np.float64)
    return sosfilt(sos, x)


def asym_sat(x: np.ndarray, drive: float = 2.2, bias: float = 0.12) -> np.ndarray:
    y = np.tanh(x * drive + bias) - math.tanh(bias)
    return y / max(math.tanh(drive), 0.1)


def exp_env(n: int, attack_ms: float, decay_ms: float, curve: float = 1.0) -> np.ndarray:
    t = np.arange(n, dtype=np.float64) / SR
    atk = max(attack_ms * 1e-3, 1.0 / SR)
    dec = max(decay_ms * 1e-3, 1e-4)
    a = np.clip(t / atk, 0.0, 1.0)
    d = np.exp(-((np.maximum(t - atk, 0.0) / dec) ** curve))
    env = a * d
    # Guarantee zero-step tail taper (eliminates ALL sub-buffer endpoint clicks!)
    tail_n = min(max(int(n * 0.14), 16), n // 2)
    if tail_n > 1:
        w = 0.5 * (1.0 + np.cos(np.linspace(0.0, math.pi, tail_n)))
        env[-tail_n:] *= w
    return env


def pink_noise(rng: np.random.Generator, n: int) -> np.ndarray:
    w = rng.standard_normal(n)
    spec = np.fft.rfft(w)
    freqs = np.fft.rfftfreq(n, 1.0 / SR)
    scale = 1.0 / np.sqrt(np.maximum(freqs, 25.0))
    scale[0] = 0.0
    out = np.fft.irfft(spec * scale, n=n)
    return out / (np.std(out) + 1e-9)


def time_varying_lp(x: np.ndarray, f_start: float, f_end: float, tau_ms: float) -> np.ndarray:
    n = len(x)
    t = np.arange(n, dtype=np.float64) / SR
    fc = f_end + (f_start - f_end) * np.exp(-t / max(tau_ms * 1e-3, 1e-4))
    alphas = np.clip(1.0 - np.exp(-2.0 * math.pi * fc / SR), 1e-4, 0.99)
    y = np.empty(n, dtype=np.float64)
    st = 0.0
    for i in range(n):
        st += alphas[i] * (x[i] - st)
        y[i] = st
    return y


def pitch_sweep_sine(n: int, f_start: float, f_end: float, tau_ms: float, phase0: float = 0.0) -> np.ndarray:
    t = np.arange(n, dtype=np.float64) / SR
    f = f_end + (f_start - f_end) * np.exp(-t / max(tau_ms * 1e-3, 1e-4))
    ph = phase0 + 2.0 * math.pi * np.cumsum(f) / SR
    return np.sin(ph)


def place_add(dst: np.ndarray, src: np.ndarray, offset_ms: float, gain: float = 1.0) -> None:
    i0 = int(round(offset_ms * 1e-3 * SR))
    if i0 >= len(dst) or i0 + len(src) <= 0:
        return
    s_buf = src
    if len(src) > 32 and abs(float(src[-1])) > 1e-4:
        s_buf = src.copy()
        t_n = min(int(SR * 0.012), len(s_buf) // 3)
        s_buf[-t_n:] *= 0.5 * (1.0 + np.cos(np.linspace(0.0, math.pi, t_n)))
    s0 = max(0, -i0)
    d0 = max(0, i0)
    cnt = min(len(dst) - d0, len(s_buf) - s0)
    if cnt > 0:
        dst[d0:d0 + cnt] += s_buf[s0:s0 + cnt] * gain


def normalize_peak(x: np.ndarray, target_dbfs: float = -1.2) -> np.ndarray:
    pk = float(np.max(np.abs(x))) + 1e-9
    return x * (db(target_dbfs) / pk)


def fade_edges(x: np.ndarray, fade_in_ms: float = 0.4, fade_out_ms: float = 22.0) -> np.ndarray:
    y = x.copy()
    fi = min(int(round(fade_in_ms * 1e-3 * SR)), len(y) // 4)
    fo = min(int(round(fade_out_ms * 1e-3 * SR)), len(y) // 2)
    if fi > 1:
        y[:fi] *= np.linspace(0.0, 1.0, fi)
    if fo > 1:
        y[-fo:] *= 0.5 * (1.0 + np.cos(np.linspace(0.0, math.pi, fo)))
    return y


def write_wav_mono16(path: Path, x: np.ndarray) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    y = np.clip(x, -1.0, 1.0)
    wavfile.write(str(path), SR, np.round(y * 32767.0).astype(np.int16))


def write_wav_stereo16(path: Path, l: np.ndarray, r: np.ndarray) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    st = np.stack([np.clip(l, -1.0, 1.0), np.clip(r, -1.0, 1.0)], axis=1)
    wavfile.write(str(path), SR, np.round(st * 32767.0).astype(np.int16))


# =============================================================================
# Csound 6.18 Physical Modeling Bridge (Modal Steel, Ricochets & Bio Formants)
# =============================================================================

def render_csound_mono(csd_text: str) -> np.ndarray:
    with tempfile.TemporaryDirectory(prefix="neon_cs_") as td:
        csd_p = Path(td) / "patch.csd"
        wav_p = Path(td) / "out.wav"
        csd_p.write_text(csd_text)
        res = subprocess.run(
            ["csound", "-W", "-K", "-d", "-m0", "-o", str(wav_p), str(csd_p)],
            capture_output=True,
            text=True,
        )
        if res.returncode != 0:
            raise RuntimeError(f"Csound failed (rc={res.returncode}):\n{res.stderr}\n{res.stdout}")
        sr, data = wavfile.read(str(wav_p))
        assert sr == SR, f"Expected {SR}Hz from Csound, got {sr}"
        if data.ndim > 1:
            data = data[:, 0]
        if data.dtype == np.int16:
            return data.astype(np.float64) / 32768.0
        if data.dtype == np.int32:
            return data.astype(np.float64) / 2147483648.0
        return data.astype(np.float64)


def csound_rail_ring(base_hz: float, dur_s: float, seed: int) -> np.ndarray:
    csd = f"""<CsoundSynthesizer>
<CsOptions>
-W -f
</CsOptions>
<CsInstruments>
sr = {SR}
ksmps = 32
nchnls = 1
0dbfs = 1.0
seed {seed}

instr 1
  p3 = {dur_s:.3f}
  aexc = noise(1.0, 0.25) * expseg(1.0, 0.004, 0.18, 0.025, 0.0001)
  aexc = aexc + mpulse(0.9, 10)
  kgliss expseg 1.04, 0.08, 1.0, p3-0.08, 0.965
  am1 mode aexc, {base_hz*1.00:.1f}*kgliss, 65
  am2 mode aexc, {base_hz*2.31:.1f}*kgliss, 95
  am3 mode aexc, {base_hz*3.87:.1f}*kgliss, 120
  am4 mode aexc, {base_hz*5.64:.1f}*kgliss, 140
  am5 mode aexc, {base_hz*8.12:.1f}*kgliss, 110
  am6 mode aexc, {base_hz*0.52:.1f}*kgliss, 42
  amix = (am6*0.45 + am1*0.65 + am2*0.48 + am3*0.32 + am4*0.20 + am5*0.12)
  amix = tanh(amix * 2.2) * expseg(1.0, 0.03, 0.55, p3-0.03, 0.001)
  out amix * 0.45
endin
</CsInstruments>
<CsScore>
i 1 0 {dur_s:.3f}
</CsScore>
</CsoundSynthesizer>
"""
    return render_csound_mono(csd)


def csound_breech_clank(base_hz: float, dur_s: float, seed: int) -> np.ndarray:
    csd = f"""<CsoundSynthesizer>
<CsOptions>
-W -f
</CsOptions>
<CsInstruments>
sr = {SR}
ksmps = 32
nchnls = 1
0dbfs = 1.0
seed {seed}

instr 1
  p3 = {dur_s:.3f}
  aexc = noise(1.0, -0.3) * expseg(1.0, 0.006, 0.25, 0.02, 0.0001) + mpulse(1.0, 10)
  am1 mode aexc, {base_hz*1.00:.1f}, 24
  am2 mode aexc, {base_hz*1.63:.1f}, 36
  am3 mode aexc, {base_hz*2.78:.1f}, 55
  am4 mode aexc, {base_hz*4.41:.1f}, 70
  am5 mode aexc, {base_hz*6.95:.1f}, 85
  asig = (am1*0.75 + am2*0.58 + am3*0.42 + am4*0.25 + am5*0.14)
  asig = tanh(asig * 2.6) * expseg(1.0, 0.015, 0.45, p3-0.015, 0.001)
  out asig * 0.55
endin
</CsInstruments>
<CsScore>
i 1 0 {dur_s:.3f}
</CsScore>
</CsoundSynthesizer>
"""
    return render_csound_mono(csd)


def csound_ricochet(base_hz: float, dur_s: float, seed: int, bend: float = 1.0) -> np.ndarray:
    """Physical-modeled armor plate clang + spinning supersonic shell ricochet whistle."""
    csd = f"""<CsoundSynthesizer>
<CsOptions>
-W -f
</CsOptions>
<CsInstruments>
sr = {SR}
ksmps = 16
nchnls = 1
0dbfs = 1.0
seed {seed}

instr 1
  p3 = {dur_s:.3f}
  ; Armor plate impact clang
  aexc = noise(1.0, 0.1) * expseg(1.0, 0.003, 0.12, 0.015, 0.0001) + mpulse(1.0, 10)
  am1 mode aexc, {base_hz*0.72:.1f}, 45
  am2 mode aexc, {base_hz*1.41:.1f}, 68
  am3 mode aexc, {base_hz*2.37:.1f}, 85
  aclang = tanh((am1*0.75 + am2*0.6 + am3*0.4) * 2.5) * expseg(1.0, 0.04, 0.35, p3-0.04, 0.001)

  ; Spinning tumbling sabot/shell Doppler whine (glides smoothly without harsh static beep!)
  kwob oscili 95.0, 34.0
  kf expseg {base_hz*2.45*bend:.1f}, 0.05, {base_hz*1.75*bend:.1f}, 0.14, {base_hz*0.92*bend:.1f}, p3-0.19, {base_hz*0.58*bend:.1f}
  azing foscili 0.42, kf + kwob, 1.0, 1.5, expseg(1.8, 0.08, 0.5, p3-0.08, 0.1)
  azenv expseg 0.001, 0.008, 1.0, 0.10, 0.52, p3-0.108, 0.001
  out (aclang * 0.58 + azing * azenv * 0.48)
endin
</CsInstruments>
<CsScore>
i 1 0 {dur_s:.3f}
</CsScore>
</CsoundSynthesizer>
"""
    return render_csound_mono(csd)


def csound_bio_sonic(f_base: float, dur_s: float, seed: int, var_shift: float = 1.0) -> np.ndarray:
    csd = f"""<CsoundSynthesizer>
<CsOptions>
-W -f
</CsOptions>
<CsInstruments>
sr = {SR}
ksmps = 16
nchnls = 1
0dbfs = 1.0
seed {seed}

instr 1
  p3 = {dur_s:.3f}
  kpitch expseg {f_base*1.58*var_shift:.1f}, 0.035, {f_base*1.05*var_shift:.1f}, 0.14, {f_base*0.74*var_shift:.1f}, p3-0.175, {f_base*0.44*var_shift:.1f}
  kvib   oscili 18.0, 29.0
  kfm    expseg 4.8, 0.06, 2.2, p3-0.06, 0.45

  afm  foscili 0.65, kpitch + kvib, 1.0, 1.414, kfm
  asaw vco2 0.45, (kpitch + kvib) * 0.5, 0
  anois = noise(0.35, 0.4) * expseg(1.0, 0.04, 0.45, p3-0.04, 0.01)
  asrc = afm + asaw + anois

  kf1 expseg {460.0*var_shift:.1f}, 0.05, {1280.0*var_shift:.1f}, 0.22, {520.0*var_shift:.1f}, p3-0.27, {290.0*var_shift:.1f}
  kf2 expseg {1650.0*var_shift:.1f}, 0.05, {2450.0*var_shift:.1f}, 0.24, {1050.0*var_shift:.1f}, p3-0.29, {640.0*var_shift:.1f}
  af1 reson asrc, kf1, kf1*0.18, 2
  af2 reson asrc, kf2, kf2*0.22, 2
  aring oscili 1.0, {68.0*var_shift:.1f}
  abio = (af1*0.58 + af2*0.36 + (af1*aring)*0.32)
  abio = tanh(abio * 2.4)

  ksub expseg {105.0*var_shift:.1f}, 0.18, {40.0*var_shift:.1f}, p3-0.18, 30.0
  asub oscili 0.55, ksub

  aenv expseg 0.001, 0.006, 1.0, 0.09, 0.72, p3-0.096, 0.001
  out (abio*0.65 + asub*0.45) * aenv
endin
</CsInstruments>
<CsScore>
i 1 0 {dur_s:.3f}
</CsScore>
</CsoundSynthesizer>
"""
    return render_csound_mono(csd)


# =============================================================================
# Outdoor Battlefield Impulse Responses (Fulda Urban Canyon + Black Forest)
# =============================================================================

def build_battlefield_irs() -> tuple[np.ndarray, np.ndarray]:
    rng = np.random.default_rng(0xF01D_A001)
    n_u = int(SR * 2.0)
    ir_u = np.zeros(n_u, dtype=np.float64)
    slaps = [
        (13.0, 0.44, 5200.0),
        (27.0, 0.36, 4100.0),
        (46.0, 0.30, 3200.0),
        (73.0, 0.24, 2400.0),
        (112.0, 0.19, 1750.0),
        (164.0, 0.14, 1250.0),
        (235.0, 0.10, 880.0),
    ]
    for ms, g, fc in slaps:
        burst = rng.standard_normal(int(SR * 0.018)) * exp_env(int(SR * 0.018), 0.5, 4.5)
        burst = lp(burst, fc, 2)
        place_add(ir_u, burst, ms, g)

    tail_raw = pink_noise(rng, n_u) * exp_env(n_u, 22.0, 520.0, curve=0.92)
    tail_filt = time_varying_lp(tail_raw, 1700.0, 190.0, 380.0)
    ir_u += tail_filt * 0.24
    ir_u = hp(ir_u, 45.0, 2)
    ir_u /= (float(np.max(np.abs(np.fft.rfft(ir_u)))) + 1e-9)

    n_f = int(SR * 1.45)
    ir_f = np.zeros(n_u, dtype=np.float64)
    for k in range(18):
        ms = 11.0 + k * 9.5 + rng.uniform(-2.5, 2.5)
        g = 0.22 * math.exp(-k * 0.14)
        burst = rng.standard_normal(int(SR * 0.012)) * exp_env(int(SR * 0.012), 0.4, 3.5)
        burst = lp(burst, max(650.0, 3800.0 * math.exp(-k * 0.12)), 2)
        place_add(ir_f, burst, ms, g)
    tail_f = pink_noise(rng, n_f) * exp_env(n_f, 18.0, 340.0, curve=0.95)
    tail_f = time_varying_lp(tail_f, 1200.0, 160.0, 260.0)
    ir_f[:n_f] += tail_f * 0.22
    ir_f = hp(ir_f, 48.0, 2)
    ir_f /= (float(np.max(np.abs(np.fft.rfft(ir_f)))) + 1e-9)

    return ir_u, ir_f


def apply_outdoor_tail(dry: np.ndarray, ir: np.ndarray, wet_gain: float, predelay_ms: float = 8.0,
                       tail_lp_hz: float = 3400.0, tail_hp_hz: float = 55.0, max_dur_s: float = 2.2) -> np.ndarray:
    wet = fftconvolve(dry, ir, mode="full")
    wet = lp(hp(wet, tail_hp_hz, 2), tail_lp_hz, 2)
    wet = biquad_peak(wet, 3200.0, 1.4, -3.0)
    dry_pk = float(np.max(np.abs(dry))) + 1e-9
    wet_pk = float(np.max(np.abs(wet))) + 1e-9
    wet = wet * (dry_pk / wet_pk) * wet_gain
    n_out = min(len(wet) + int(SR * predelay_ms * 1e-3), int(SR * max_dur_s))
    out = np.zeros(n_out, dtype=np.float64)
    place_add(out, dry, 0.0, 1.0)
    place_add(out, wet, predelay_ms, 1.0)
    return out


# =============================================================================
# ALL 27 Studio Weapon & Combat SFX Synthesizers (IDs 0..26, 3 RR Variants Each)
# =============================================================================

# --- 0: AEGIS Pulse Rifle (Auditioned & Approved!) ---
def synth_aegis_pulse_rifle(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(1001 + var * 137)
    pitch_v = [1.0, 1.045, 0.962][var % 3]
    n_dry = int(SR * 0.24)
    dry = np.zeros(n_dry, dtype=np.float64)

    crack_n = int(SR * 0.032)
    crack = rng.standard_normal(crack_n) * exp_env(crack_n, 0.12, 6.2, curve=0.88)
    crack = bp(crack, 950.0 * pitch_v, 6800.0 * pitch_v, 2)
    crack += pitch_sweep_sine(crack_n, 4200.0 * pitch_v, 780.0 * pitch_v, 4.2) * exp_env(crack_n, 0.12, 6.5) * 0.45
    place_add(dry, asym_sat(crack, 2.6, 0.12), 0.0, 1.15)

    bolt_n = int(SR * 0.026)
    bolt = biquad_band(rng.standard_normal(bolt_n), 2450.0 * pitch_v, 6.0) * exp_env(bolt_n, 0.18, 6.0)
    bolt += biquad_band(rng.standard_normal(bolt_n), 4600.0 * pitch_v, 8.0) * exp_env(bolt_n, 0.18, 4.5) * 0.60
    place_add(dry, bolt, 29.0 + var * 3.0, 0.34)

    body_n = int(SR * 0.095)
    thump = pitch_sweep_sine(body_n, 225.0 * pitch_v, 86.0 * pitch_v, 11.0) * exp_env(body_n, 0.25, 19.0)
    mid_blast = time_varying_lp(rng.standard_normal(body_n), 3600.0 * pitch_v, 520.0, 18.0) * exp_env(body_n, 0.3, 24.0)
    mid_blast = bp(mid_blast, 320.0, 2600.0, 2)
    body = asym_sat(thump * 0.55 + mid_blast * 0.95, 2.2, 0.10)
    place_add(dry, body, 0.6, 0.85)

    ir_mix = ir_u if var != 1 else (0.7 * ir_u + 0.3 * ir_f)
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.22, predelay_ms=7.0, tail_lp_hz=3600.0, tail_hp_hz=110.0, max_dur_s=0.45)
    out = dc_block(out, 75.0)
    out = biquad_peak(out, 3600.0, 1.6, -2.0)
    return fade_edges(normalize_peak(out, -1.5), 0.2, 28.0)


# --- 1: FERRUM-9 Heavy 7.62mm Autorifle (dirty ballistic punch + gas-piston clack) ---
def synth_ferrum_autorifle(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(1101 + var * 149)
    pitch_v = [1.0, 0.955, 1.042][var % 3]
    n_dry = int(SR * 0.28)
    dry = np.zeros(n_dry, dtype=np.float64)

    # 2-shot tight rhythmic assault burst (distinct darker grit vs AEGIS pulse!)
    offsets = [0.0, 74.0 + var * 5.0]
    for si, off in enumerate(offsets):
        g = 1.0 if si == 0 else 0.86
        pv = pitch_v * (1.0 if si == 0 else 0.97)
        cr_n = int(SR * 0.036)
        crack = time_varying_lp(rng.standard_normal(cr_n), 6400.0 * pv, 750.0, 8.5) * exp_env(cr_n, 0.15, 9.0)
        crack = hp(crack, 420.0, 2)
        place_add(dry, asym_sat(crack, 3.0, 0.22), off, 1.05 * g)

        bd_n = int(SR * 0.090)
        thump = pitch_sweep_sine(bd_n, 205.0 * pv, 74.0 * pv, 13.0) * exp_env(bd_n, 0.25, 22.0)
        bark = bp(pink_noise(rng, bd_n), 210.0, 1950.0, 2) * exp_env(bd_n, 0.3, 24.0)
        body = time_varying_lp(asym_sat(thump * 0.72 + bark * 0.95, 2.7, 0.18), 4400.0, 520.0, 22.0)
        place_add(dry, body, off + 0.5, 0.95 * g)

        # Heavy stamped-steel AK gas-piston carrier clack
        cl_n = int(SR * 0.022)
        clack = biquad_band(rng.standard_normal(cl_n), 1850.0 * pv, 5.5) * exp_env(cl_n, 0.15, 5.5)
        place_add(dry, clack, off + 24.0, 0.28 * g)

    ir_mix = 0.6 * ir_u + 0.4 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.25, predelay_ms=7.0, tail_lp_hz=3000.0, tail_hp_hz=90.0, max_dur_s=0.52)
    out = dc_block(out, 65.0)
    out = biquad_peak(out, 3200.0, 1.5, -2.5)
    return fade_edges(normalize_peak(out, -1.5), 0.2, 32.0)


# --- 2: CHIMERA Flechette Needle Burst (razor hyper-velocity whip-snap + crystalline dart hiss) ---
def synth_chimera_flechette(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(1201 + var * 157)
    pitch_v = [1.0, 1.055, 0.948][var % 3]
    n_dry = int(SR * 0.24)
    dry = np.zeros(n_dry, dtype=np.float64)

    for si, off in enumerate([0.0, 42.0 + var * 3.0, 88.0 + var * 4.0]):
        g = [1.0, 0.84, 0.74][si]
        pv = pitch_v * [1.0, 1.04, 0.96][si]
        dn = int(SR * 0.030)
        whip = pitch_sweep_sine(dn, 5400.0 * pv, 920.0 * pv, 3.8) * exp_env(dn, 0.10, 5.8)
        dart = bp(rng.standard_normal(dn), 1400.0, 6200.0, 2) * exp_env(dn, 0.12, 6.2)
        ping = biquad_band(rng.standard_normal(dn), 2150.0 * pv, 9.0) * exp_env(dn, 0.15, 8.5)
        shot = asym_sat(whip * 0.56 + dart * 0.68 + ping * 0.44, 2.0, 0.08)
        shot = lp(shot, 6800.0, 2)
        place_add(dry, shot, off, 0.95 * g)

        # Tight pneumatic mag-accelerator pulse
        pn = int(SR * 0.052)
        pop = pitch_sweep_sine(pn, 310.0 * pv, 115.0 * pv, 8.0) * exp_env(pn, 0.2, 13.0)
        place_add(dry, pop, off + 0.4, 0.48 * g)

    ir_mix = 0.4 * ir_u + 0.6 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.22, predelay_ms=6.0, tail_lp_hz=3600.0, tail_hp_hz=120.0, max_dur_s=0.44)
    out = dc_block(out, 90.0)
    out = biquad_peak(out, 3600.0, 1.5, -3.5)
    return fade_edges(normalize_peak(out, -1.6), 0.2, 28.0)


# --- 3: Sniper Rail / Heavy Anti-Materiel DMR (surgical Mach-5 crack + tight rail ping + canyon echo) ---
def synth_sniper_rail(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(1301 + var * 163)
    pitch_v = [1.0, 1.035, 0.968][var % 3]
    n_dry = int(SR * 0.48)
    dry = np.zeros(n_dry, dtype=np.float64)

    cr_n = int(SR * 0.065)
    crack = time_varying_lp(rng.standard_normal(cr_n), 11500.0, 1200.0, 10.0) * exp_env(cr_n, 0.08, 12.0, 0.85)
    whip = pitch_sweep_sine(cr_n, 6800.0 * pitch_v, 540.0 * pitch_v, 6.5) * exp_env(cr_n, 0.08, 15.0)
    place_add(dry, time_varying_lp(asym_sat(hp(crack, 550.0, 2) * 1.05 + whip * 0.62, 2.9, 0.15), 11000.0, 1800.0, 16.0), 0.0, 1.10)

    bd_n = int(SR * 0.22)
    sub = pitch_sweep_sine(bd_n, 240.0 * pitch_v, 62.0 * pitch_v, 22.0) * exp_env(bd_n, 0.3, 55.0)
    mid = bp(pink_noise(rng, bd_n), 280.0, 2400.0, 2) * exp_env(bd_n, 0.3, 42.0)
    place_add(dry, time_varying_lp(asym_sat(sub * 0.82 + mid * 0.85, 2.4, 0.12), 5200.0, 600.0, 32.0), 0.5, 0.90)

    ring = csound_rail_ring(640.0 * pitch_v, 0.38, seed=1311 + var * 19)
    ring = normalize_peak(bp(ring, 420.0, 4200.0, 2), -3.0) * exp_env(len(ring), 1.0, 130.0)
    place_add(dry, ring, 2.0, 0.46)

    out = apply_outdoor_tail(dry, ir_u, wet_gain=0.34, predelay_ms=9.0, tail_lp_hz=3400.0, tail_hp_hz=70.0, max_dur_s=0.98)
    out = dc_block(out, 52.0)
    out = biquad_peak(out, 3400.0, 1.6, -2.5)
    return fade_edges(normalize_peak(out, -1.2), 0.2, 40.0)


# --- 4: Heavy Machine Gun / Rotary Cannon (rapid heavy .50cal / 14.5mm chug THAK-THAK) ---
def synth_heavy_mg(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(1401 + var * 179)
    pitch_v = [1.0, 0.96, 1.045][var % 3]
    n_dry = int(SR * 0.34)
    dry = np.zeros(n_dry, dtype=np.float64)

    for si, off in enumerate([0.0, 82.0 + var * 4.0, 166.0 + var * 6.0]):
        g = [1.0, 0.90, 0.84][si]
        pv = pitch_v * [1.0, 0.98, 1.02][si]
        sn = int(SR * 0.055)
        snap = time_varying_lp(rng.standard_normal(sn), 7600.0, 720.0, 11.0) * exp_env(sn, 0.15, 13.0)
        place_add(dry, asym_sat(hp(snap, 320.0, 2), 2.8, 0.18), off, 0.95 * g)

        bn = int(SR * 0.11)
        th = pitch_sweep_sine(bn, 195.0 * pv, 58.0 * pv, 18.0) * exp_env(bn, 0.3, 30.0)
        bk = bp(pink_noise(rng, bn), 160.0, 1900.0, 2) * exp_env(bn, 0.3, 32.0)
        body = time_varying_lp(asym_sat(th * 0.85 + bk * 0.92, 2.7, 0.18), 4600.0, 480.0, 26.0)
        place_add(dry, body, off + 0.5, 0.96 * g)

        cl = csound_breech_clank(460.0 * pv, 0.08, seed=1411 + var * 23 + si * 7)
        cl = normalize_peak(bp(cl, 360.0, 3400.0, 2), -4.0) * exp_env(len(cl), 0.2, 24.0)
        place_add(dry, cl, off + 16.0, 0.32 * g)

    ir_mix = 0.65 * ir_u + 0.35 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.28, predelay_ms=8.0, tail_lp_hz=3100.0, tail_hp_hz=65.0, max_dur_s=0.62)
    out = dc_block(out, 48.0)
    out = biquad_peak(out, 3200.0, 1.5, -2.5)
    return fade_edges(normalize_peak(out, -1.3), 0.2, 35.0)


# --- 5: Autocannon 30-40mm (IFV / BMPT / Strider heavy THUNK-THUNK mechanical cannon) ---
def synth_autocannon_30(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(1501 + var * 181)
    pitch_v = [1.0, 0.962, 1.038][var % 3]
    n_dry = int(SR * 0.42)
    dry = np.zeros(n_dry, dtype=np.float64)

    for si, off in enumerate([0.0, 118.0 + var * 6.0]):
        g = 1.0 if si == 0 else 0.92
        pv = pitch_v * (1.0 if si == 0 else 0.975)
        br = csound_breech_clank(315.0 * pv, 0.14, seed=1511 + var * 29 + si * 11)
        br = normalize_peak(bp(br, 240.0, 3800.0, 2), -3.0) * exp_env(len(br), 0.2, 46.0)
        place_add(dry, br, off, 0.50 * g)

        sn = int(SR * 0.068)
        crack = time_varying_lp(rng.standard_normal(sn), 8200.0, 680.0, 14.0) * exp_env(sn, 0.18, 17.0)
        place_add(dry, time_varying_lp(asym_sat(hp(crack, 280.0, 2), 2.9, 0.20), 8600.0, 950.0, 20.0), off + 0.4, 0.98 * g)

        bn = int(SR * 0.22)
        sub = pitch_sweep_sine(bn, 172.0 * pv, 48.0 * pv, 26.0) * exp_env(bn, 0.4, 62.0)
        bark = bp(pink_noise(rng, bn), 140.0, 1950.0, 2) * exp_env(bn, 0.4, 54.0)
        bark = biquad_peak(bark, 260.0 * pv, 1.1, 4.0)
        body = time_varying_lp(asym_sat(sub * 0.96 + bark * 0.98, 2.7, 0.18), 5400.0, 440.0, 36.0)
        place_add(dry, body, off + 0.8, 1.02 * g)

    ir_mix = 0.72 * ir_u + 0.28 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.32, predelay_ms=9.0, tail_lp_hz=2800.0, tail_hp_hz=52.0, max_dur_s=0.82)
    out = dc_block(out, 38.0)
    out = biquad_peak(out, 3000.0, 1.4, -2.5)
    return fade_edges(normalize_peak(out, -1.2), 0.2, 40.0)


# --- 6: Flak AA (Shilka / Gepard / Sentinel rapid twin anti-air bark + crisp airburst pop) ---
def synth_flak_aa(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(1601 + var * 193)
    pitch_v = [1.0, 1.04, 0.96][var % 3]
    n_dry = int(SR * 0.34)
    dry = np.zeros(n_dry, dtype=np.float64)

    for si, off in enumerate([0.0, 62.0 + var * 3.0, 128.0 + var * 5.0]):
        g = [1.0, 0.92, 0.86][si]
        pv = pitch_v * [1.0, 1.03, 0.97][si]
        pn = int(SR * 0.085)
        pop = pitch_sweep_sine(pn, 380.0 * pv, 118.0 * pv, 12.0) * exp_env(pn, 0.15, 22.0)
        snap = bp(rng.standard_normal(pn), 620.0, 5200.0, 2) * exp_env(pn, 0.15, 16.0)
        br = biquad_band(rng.standard_normal(pn), 1480.0 * pv, 5.5) * exp_env(pn, 0.2, 24.0)
        shot = time_varying_lp(asym_sat(pop * 0.82 + snap * 0.88 + br * 0.52, 2.5, 0.14), 6800.0, 880.0, 20.0)
        place_add(dry, shot, off, 0.95 * g)

    out = apply_outdoor_tail(dry, ir_u, wet_gain=0.28, predelay_ms=9.0, tail_lp_hz=3200.0, tail_hp_hz=85.0, max_dur_s=0.68)
    out = dc_block(out, 68.0)
    out = biquad_peak(out, 3300.0, 1.5, -2.5)
    return fade_edges(normalize_peak(out, -1.3), 0.2, 35.0)


# --- 7: AEGIS Heavy Railgun (Auditioned & Approved!) ---
def synth_aegis_railgun_heavy(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(2002 + var * 173)
    pitch_v = [1.0, 1.032, 0.972][var % 3]
    n_dry = int(SR * 0.75)
    dry = np.zeros(n_dry, dtype=np.float64)

    chg_n = int(SR * 0.024)
    t_c = np.arange(chg_n) / SR
    f_c = 480.0 * pitch_v * (4.6 ** (t_c / 0.024))
    chg = np.sin(2.0 * math.pi * np.cumsum(f_c) / SR) * (t_c / 0.024) ** 2.0
    chg = fade_edges(bp(chg, 400.0, 3200.0, 2), 1.5, 2.5)
    place_add(dry, chg, 0.0, 0.30)

    fire_ms = 22.0
    cr_n = int(SR * 0.11)
    cr_noise = time_varying_lp(rng.standard_normal(cr_n), 10500.0, 1100.0, 16.0) * exp_env(cr_n, 0.12, 20.0, 0.85)
    cr_whip = pitch_sweep_sine(cr_n, 5800.0 * pitch_v, 360.0 * pitch_v, 11.0) * exp_env(cr_n, 0.12, 26.0)
    crack = asym_sat(hp(cr_noise, 580.0, 2) * 0.95 + cr_whip * 0.65, 2.8, 0.15)
    crack = time_varying_lp(crack, 11500.0, 1800.0, 22.0)
    place_add(dry, crack, fire_ms, 1.05)

    sub_n = int(SR * 0.52)
    sub = pitch_sweep_sine(sub_n, 165.0 * pitch_v, 36.0 * pitch_v, 52.0) * exp_env(sub_n, 0.5, 145.0, 1.05)
    punch = time_varying_lp(pink_noise(rng, sub_n), 2100.0, 220.0, 42.0) * exp_env(sub_n, 0.4, 88.0)
    body = asym_sat(sub * 0.92 + bp(punch, 90.0, 1800.0, 2) * 0.82, 2.3, 0.12)
    body = time_varying_lp(body, 5400.0, 420.0, 48.0)
    place_add(dry, body, fire_ms + 0.5, 0.88)

    ring = csound_rail_ring(410.0 * pitch_v, 0.58, seed=401 + var * 19)
    ring = bp(ring, 260.0, 4800.0, 2)
    ring = biquad_peak(ring, 1150.0 * pitch_v, 1.4, 4.5)
    ring = biquad_peak(ring, 3400.0, 1.6, -2.5)
    ring = normalize_peak(ring, -2.0) * exp_env(len(ring), 2.0, 230.0, 0.95)
    flux_n = int(SR * 0.34)
    flux = pitch_sweep_sine(flux_n, 980.0 * pitch_v, 195.0 * pitch_v, 55.0) * exp_env(flux_n, 1.5, 115.0)
    flux = asym_sat(flux, 1.8, 0.08) * 0.34
    place_add(dry, ring, fire_ms + 2.5, 0.68)
    place_add(dry, flux, fire_ms + 4.0, 0.72)

    out = apply_outdoor_tail(dry, ir_u, wet_gain=0.34, predelay_ms=10.0, tail_lp_hz=3200.0, tail_hp_hz=45.0, max_dur_s=1.45)
    out = dc_block(out, 32.0)
    out = biquad_peak(out, 3300.0, 1.5, -2.2)
    return fade_edges(normalize_peak(out, -1.0), 0.3, 45.0)


# --- 8: FERRUM-9 125mm MBT Cannon (Auditioned & Approved!) ---
def synth_ferrum_cannon_125(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(3003 + var * 191)
    pitch_v = [1.0, 0.965, 1.038][var % 3]
    n_dry = int(SR * 0.65)
    dry = np.zeros(n_dry, dtype=np.float64)

    breech = csound_breech_clank(235.0 * pitch_v, 0.24, seed=501 + var * 23)
    breech = normalize_peak(bp(breech, 180.0, 4600.0, 2), -2.5) * exp_env(len(breech), 0.3, 75.0)
    place_add(dry, breech, 0.0, 0.55)

    snap_n = int(SR * 0.095)
    snap = time_varying_lp(rng.standard_normal(snap_n), 8200.0, 620.0, 18.0) * exp_env(snap_n, 0.2, 24.0, 0.9)
    snap = time_varying_lp(asym_sat(hp(snap, 260.0, 2), 2.8, 0.18), 9600.0, 900.0, 24.0)
    place_add(dry, snap, 0.5, 0.98)

    boom_n = int(SR * 0.62)
    sub = pitch_sweep_sine(boom_n, 154.0 * pitch_v, 40.0 * pitch_v, 52.0) * exp_env(boom_n, 0.6, 165.0, 1.0)
    bark = time_varying_lp(pink_noise(rng, boom_n), 2400.0 * pitch_v, 165.0, 62.0) * exp_env(boom_n, 0.5, 130.0, 0.92)
    bark = biquad_peak(bark, 240.0 * pitch_v, 1.0, 4.5)
    body = asym_sat(sub * 0.95 + bark * 1.05, 2.6, 0.20)
    body = time_varying_lp(body, 6200.0, 380.0, 58.0)
    place_add(dry, body, 1.0, 1.02)

    clatter = csound_breech_clank(640.0 * pitch_v, 0.22, seed=611 + var * 31)
    clatter = normalize_peak(bp(clatter, 480.0, 4200.0, 2), -3.0) * exp_env(len(clatter), 0.4, 85.0)
    place_add(dry, clatter, 158.0 + var * 14.0, 0.24)

    ir_mix = 0.75 * ir_u + 0.25 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.38, predelay_ms=11.0, tail_lp_hz=2600.0, tail_hp_hz=40.0, max_dur_s=1.55)
    out = dc_block(out, 30.0)
    out = biquad_peak(out, 2900.0, 1.4, -2.0)
    return fade_edges(normalize_peak(out, -0.9), 0.3, 55.0)


# --- 9: EMP / Phase Energy Lance (high-voltage arc crack + warm resonant phase collapse) ---
def synth_emp_phase(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(2101 + var * 197)
    pitch_v = [1.0, 1.05, 0.955][var % 3]
    n_dry = int(SR * 0.56)
    dry = np.zeros(n_dry, dtype=np.float64)

    # Layer 1: Electric arc spark crackle (0..45 ms)
    arc_n = int(SR * 0.065)
    t_a = np.arange(arc_n) / SR
    arc_mod = 0.55 + 0.45 * np.sin(2.0 * math.pi * 120.0 * pitch_v * t_a)
    arc = bp(rng.standard_normal(arc_n), 900.0, 6500.0, 2) * arc_mod * exp_env(arc_n, 0.15, 16.0)
    place_add(dry, asym_sat(arc, 2.4, 0.10), 0.0, 0.95)

    # Layer 2: Deep magnetic phase-drop + warm FM harmonic pulse (carved at 3.4k so zero whine!)
    ph_n = int(SR * 0.48)
    t = np.arange(ph_n) / SR
    f_car = 110.0 * pitch_v + 1280.0 * pitch_v * np.exp(-t / 0.055)
    mod = 2.4 * np.exp(-t / 0.085) * np.sin(2.0 * math.pi * (145.0 * pitch_v) * t)
    fm = np.sin(2.0 * math.pi * np.cumsum(f_car) / SR + mod) * exp_env(ph_n, 0.8, 165.0)
    sub = pitch_sweep_sine(ph_n, 145.0 * pitch_v, 38.0 * pitch_v, 75.0) * exp_env(ph_n, 0.8, 195.0)
    body = time_varying_lp(asym_sat(fm * 0.72 + sub * 0.95, 2.1, 0.08), 4600.0, 480.0, 80.0)
    body = biquad_peak(body, 3400.0, 1.3, -4.5)
    place_add(dry, body, 1.0, 0.95)

    out = apply_outdoor_tail(dry, ir_u, wet_gain=0.30, predelay_ms=9.0, tail_lp_hz=2800.0, tail_hp_hz=42.0, max_dur_s=0.98)
    out = dc_block(out, 32.0)
    return fade_edges(normalize_peak(out, -1.2), 0.3, 45.0)


# --- 10: ATGM / SAM / SEAD Missile Launch (hollow tube THOOMP + pressurized rocket motor whoosh!) ---
def synth_atgm_launch(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(2201 + var * 211)
    pitch_v = [1.0, 1.045, 0.958][var % 3]
    n_dry = int(SR * 0.78)
    dry = np.zeros(n_dry, dtype=np.float64)

    # Layer 1: Hollow ejection-charge tube THOOMP (0..95 ms)
    tb_n = int(SR * 0.14)
    thoomp = pitch_sweep_sine(tb_n, 178.0 * pitch_v, 64.0 * pitch_v, 22.0) * exp_env(tb_n, 1.2, 46.0)
    pipe = biquad_band(pink_noise(rng, tb_n), 420.0 * pitch_v, 4.5) * exp_env(tb_n, 1.0, 38.0) * 0.72
    pop = bp(rng.standard_normal(tb_n), 850.0, 3600.0, 2) * exp_env(tb_n, 0.3, 14.0) * 0.65
    place_add(dry, asym_sat(thoomp * 0.95 + pipe + pop, 2.4, 0.15), 0.0, 1.00)

    # Layer 2: Solid-fuel sustainer motor ignition tear-whoosh (28..720 ms, Doppler receding!)
    rk_n = int(SR * 0.72)
    t = np.arange(rk_n) / SR
    turb = lp(rng.standard_normal(rk_n), 28.0, 2)
    turb = 0.78 + 0.34 * (turb / (np.max(np.abs(turb)) + 1e-9))
    env_rk = np.clip(t / 0.042, 0.0, 1.0) * np.exp(-((np.maximum(t - 0.10, 0.0) / 0.24) ** 1.35))
    ft_n = int(SR * 0.14)
    env_rk[-ft_n:] *= 0.5 * (1.0 + np.cos(np.linspace(0.0, math.pi, ft_n)))
    whoosh_lo = bp(pink_noise(rng, rk_n), 110.0, 620.0, 2) * turb * 0.95
    whoosh_hi = time_varying_lp(hp(rng.standard_normal(rk_n), 650.0, 2), 5400.0, 950.0, 220.0) * turb * 0.78
    rocket = asym_sat((whoosh_lo + whoosh_hi) * env_rk, 1.8, 0.08)
    rocket = time_varying_lp(rocket, 6200.0, 950.0, 240.0)
    rocket = biquad_peak(rocket, 3300.0, 1.2, -3.8)
    place_add(dry, rocket, 24.0 + var * 5.0, 0.88)

    ir_mix = 0.55 * ir_u + 0.45 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.30, predelay_ms=10.0, tail_lp_hz=2600.0, tail_hp_hz=48.0, max_dur_s=1.08)
    out = dc_block(out, 38.0)
    return fade_edges(normalize_peak(out, -1.2), 0.4, 52.0)


# --- 11: MLRS Salvo (TOS-1 Smelter / Grad / Brimstone screaming rocket rack roar!) ---
def synth_mlrs_salvo(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(2301 + var * 223)
    pitch_v = [1.0, 0.96, 1.045][var % 3]
    n_dry = int(SR * 0.96)
    dry = np.zeros(n_dry, dtype=np.float64)

    # Massive rail ignition boom + screaming rocket exhaust roar
    ig_n = int(SR * 0.22)
    ig_sub = pitch_sweep_sine(ig_n, 145.0 * pitch_v, 42.0 * pitch_v, 38.0) * exp_env(ig_n, 1.0, 75.0)
    ig_cr = time_varying_lp(rng.standard_normal(ig_n), 7800.0, 520.0, 28.0) * exp_env(ig_n, 0.3, 35.0)
    place_add(dry, time_varying_lp(asym_sat(ig_sub * 1.0 + ig_cr * 0.88, 2.8, 0.20), 6800.0, 620.0, 42.0), 0.0, 1.02)

    # Screaming Katyusha/Grad exhaust tear (two overlapping staggered thrust plumes)
    for si, off in enumerate([16.0, 135.0 + var * 12.0]):
        g = 1.0 if si == 0 else 0.72
        rn = int(SR * 0.76)
        t = np.arange(rn) / SR
        turb = lp(rng.standard_normal(rn), 36.0, 2)
        turb = 0.75 + 0.38 * (turb / (np.max(np.abs(turb)) + 1e-9))
        env = np.clip(t / 0.035, 0.0, 1.0) * np.exp(-((np.maximum(t - 0.14, 0.0) / 0.28) ** 1.45))
        ft_n = int(SR * 0.14)
        env[-ft_n:] *= 0.5 * (1.0 + np.cos(np.linspace(0.0, math.pi, ft_n)))
        roar = bp(pink_noise(rng, rn), 85.0, 950.0, 2) * turb * 1.05
        scream = biquad_band(pink_noise(rng, rn), (840.0 + si * 110.0) * pitch_v, 3.2) * turb * 0.75
        hiss = time_varying_lp(hp(rng.standard_normal(rn), 900.0, 2), 4800.0, 750.0, 260.0) * 0.65
        plume = asym_sat((roar + scream + hiss) * env, 2.1, 0.14)
        plume = time_varying_lp(plume, 5800.0, 820.0, 260.0)
        plume = biquad_peak(plume, 3300.0, 1.2, -4.0)
        place_add(dry, plume, off, 0.88 * g)

    ir_mix = 0.65 * ir_u + 0.35 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.38, predelay_ms=11.0, tail_lp_hz=2300.0, tail_hp_hz=38.0, max_dur_s=1.35)
    out = dc_block(out, 32.0)
    return fade_edges(normalize_peak(out, -1.0), 0.4, 65.0)


# --- 12: Mortar Pop (unmistakable 120mm steel mortar tube THOOMP + hollow ring!) ---
def synth_mortar_pop(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(2401 + var * 227)
    pitch_v = [1.0, 0.96, 1.045][var % 3]
    n_dry = int(SR * 0.48)
    dry = np.zeros(n_dry, dtype=np.float64)

    # Hollow steel barrel resonance (classic iconic mortar THOOMP-PING!)
    mn = int(SR * 0.32)
    thoomp = pitch_sweep_sine(mn, 168.0 * pitch_v, 58.0 * pitch_v, 36.0) * exp_env(mn, 1.2, 92.0)
    tube = pitch_sweep_sine(mn, 340.0 * pitch_v, 275.0 * pitch_v, 48.0) * exp_env(mn, 1.0, 82.0) * 0.48
    puff = time_varying_lp(pink_noise(rng, mn), 2400.0, 220.0, 38.0) * exp_env(mn, 0.8, 68.0)
    body = time_varying_lp(asym_sat(thoomp * 1.05 + tube + puff * 0.78, 2.3, 0.14), 4800.0, 420.0, 48.0)
    place_add(dry, body, 0.0, 1.00)

    ring = csound_breech_clank(345.0 * pitch_v, 0.24, seed=2411 + var * 17)
    ring = normalize_peak(bp(ring, 260.0, 2800.0, 2), -3.5) * exp_env(len(ring), 0.5, 85.0)
    place_add(dry, ring, 1.5, 0.44)

    ir_mix = 0.5 * ir_u + 0.5 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.34, predelay_ms=10.0, tail_lp_hz=2400.0, tail_hp_hz=45.0, max_dur_s=0.92)
    out = dc_block(out, 36.0)
    return fade_edges(normalize_peak(out, -1.2), 0.3, 45.0)


# --- 13: FERRUM-9 203mm Howitzer (Auditioned & Approved!) ---
def synth_ferrum_howitzer_203(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(5005 + var * 239)
    pitch_v = [1.0, 0.96, 1.035][var % 3]
    n_dry = int(SR * 1.15)
    dry = np.zeros(n_dry, dtype=np.float64)

    breech = csound_breech_clank(162.0 * pitch_v, 0.34, seed=701 + var * 29)
    breech = normalize_peak(bp(breech, 140.0, 3800.0, 2), -2.5) * exp_env(len(breech), 0.3, 110.0)
    place_add(dry, breech, 0.0, 0.58)

    sh_n = int(SR * 0.16)
    shock = time_varying_lp(rng.standard_normal(sh_n), 7200.0, 380.0, 26.0) * exp_env(sh_n, 0.25, 34.0, 0.88)
    shock = time_varying_lp(asym_sat(hp(shock, 160.0, 2), 3.0, 0.22), 8800.0, 680.0, 30.0)
    place_add(dry, shock, 0.5, 1.05)

    boom_n = int(SR * 1.08)
    sub1 = pitch_sweep_sine(boom_n, 126.0 * pitch_v, 29.0 * pitch_v, 95.0) * exp_env(boom_n, 0.8, 310.0, 1.0)
    sub2 = pitch_sweep_sine(boom_n, 82.0 * pitch_v, 24.0 * pitch_v, 140.0) * exp_env(boom_n, 2.0, 380.0, 1.0) * 0.62
    roar = time_varying_lp(pink_noise(rng, boom_n), 1750.0, 105.0, 115.0) * exp_env(boom_n, 0.8, 270.0, 0.92)
    roar = biquad_peak(roar, 125.0 * pitch_v, 0.9, 5.0)
    body = asym_sat(sub1 * 1.08 + sub2 * 0.65 + roar * 1.08, 2.7, 0.20)
    body = time_varying_lp(body, 5200.0, 290.0, 85.0)
    place_add(dry, body, 1.5, 1.12)

    ir_mix = 0.65 * ir_u + 0.35 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.46, predelay_ms=14.0, tail_lp_hz=2000.0, tail_hp_hz=32.0, max_dur_s=2.25)
    out = dc_block(out, 26.0)
    out = biquad_peak(out, 2800.0, 1.3, -2.5)
    return fade_edges(normalize_peak(out, -0.7), 0.4, 95.0)


# --- 14: FERRUM Thermobaric Flamethrower (Auditioned & Approved!) ---
def synth_ferrum_flamethrower(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(4004 + var * 211)
    pitch_v = [1.0, 1.05, 0.95][var % 3]
    n_dry = int(SR * 0.92)
    dry = np.zeros(n_dry, dtype=np.float64)

    ig_n = int(SR * 0.095)
    spark = bp(rng.standard_normal(ig_n), 2200.0, 6200.0, 2) * exp_env(ig_n, 0.3, 9.0)
    fwoomp = pitch_sweep_sine(ig_n, 138.0 * pitch_v, 52.0 * pitch_v, 36.0) * exp_env(ig_n, 4.0, 52.0)
    fwoomp_air = bp(pink_noise(rng, ig_n), 110.0, 950.0, 2) * exp_env(ig_n, 5.0, 58.0)
    place_add(dry, asym_sat(spark * 0.55 + fwoomp * 0.95 + fwoomp_air * 0.85, 2.3, 0.16), 0.0, 0.95)

    jet_n = int(SR * 0.84)
    t = np.arange(jet_n, dtype=np.float64) / SR
    turb1 = lp(rng.standard_normal(jet_n), 19.0, 2)
    turb1 = 0.72 + 0.42 * (turb1 / (np.max(np.abs(turb1)) + 1e-9))
    turb2 = lp(rng.standard_normal(jet_n), 34.0, 2)
    turb2 = 0.68 + 0.48 * (turb2 / (np.max(np.abs(turb2)) + 1e-9))

    env_jet = np.clip(t / 0.048, 0.0, 1.0) * np.exp(-((np.maximum(t - 0.16, 0.0) / 0.28) ** 1.6))
    ft_n = int(SR * 0.18)
    env_jet[-ft_n:] *= 0.5 * (1.0 + np.cos(np.linspace(0.0, math.pi, ft_n)))
    lo_roar = bp(pink_noise(rng, jet_n), 68.0 * pitch_v, 320.0 * pitch_v, 2) * turb1 * 1.12
    mid_fire = bp(pink_noise(rng, jet_n), 280.0 * pitch_v, 1450.0 * pitch_v, 2) * turb2 * 0.98
    hi_lick = bp(rng.standard_normal(jet_n), 1300.0, 3400.0, 2) * (turb2 ** 2.0) * 0.36

    crackle = np.zeros(jet_n, dtype=np.float64)
    for _ in range(28):
        pos = rng.uniform(0.03, 0.58)
        cl = int(SR * 0.008)
        pop = bp(rng.standard_normal(cl), rng.uniform(900.0, 2600.0), 4000.0, 2) * exp_env(cl, 0.15, 2.2)
        place_add(crackle, pop, pos * 1000.0, rng.uniform(0.18, 0.48))

    jet = asym_sat((lo_roar + mid_fire + hi_lick + crackle * 0.55) * env_jet, 1.9, 0.12)
    jet = lp(jet, 5200.0, 2)
    jet = biquad_peak(jet, 3200.0, 1.1, -4.0)
    jet = biquad_peak(jet, 150.0, 0.9, 3.0)
    place_add(dry, jet, 14.0, 0.95)

    out = apply_outdoor_tail(dry, ir_f, wet_gain=0.32, predelay_ms=12.0, tail_lp_hz=1800.0, tail_hp_hz=45.0, max_dur_s=1.18)
    out = dc_block(out, 36.0)
    return fade_edges(normalize_peak(out, -1.8), 1.5, 65.0)


# --- 15: CHIMERA Bio-Sonic Shriek (Auditioned & Approved!) ---
def synth_chimera_bio_sonic(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(6006 + var * 257)
    var_shift = [1.0, 1.07, 0.935][var % 3]
    n_dry = int(SR * 0.68)
    dry = np.zeros(n_dry, dtype=np.float64)

    sn_n = int(SR * 0.055)
    snap = pitch_sweep_sine(sn_n, 2900.0 * var_shift, 340.0 * var_shift, 8.5) * exp_env(sn_n, 0.3, 16.0)
    hiss = bp(rng.standard_normal(sn_n), 1800.0, 5600.0, 2) * exp_env(sn_n, 0.3, 14.0)
    place_add(dry, asym_sat(snap * 0.75 + hiss * 0.55, 2.4, 0.10), 0.0, 0.78)

    cs = csound_bio_sonic(310.0, 0.62, seed=801 + var * 37, var_shift=var_shift)
    cs = biquad_peak(cs, 3400.0, 1.3, -4.5)
    cs = biquad_peak(cs, 620.0 * var_shift, 1.2, 3.0)
    place_add(dry, cs, 2.0, 1.05)

    bub_n = int(SR * 0.42)
    lfo = lp(rng.standard_normal(bub_n), 42.0, 2)
    lfo = np.clip(0.5 + 1.4 * lfo / (np.max(np.abs(lfo)) + 1e-9), 0.0, 1.5)
    bub = bp(pink_noise(rng, bub_n), 750.0, 2600.0, 2) * lfo * exp_env(bub_n, 8.0, 175.0)
    place_add(dry, bub, 12.0, 0.32)

    ir_mix = 0.45 * ir_u + 0.55 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.32, predelay_ms=10.0, tail_lp_hz=2600.0, tail_hp_hz=45.0, max_dur_s=1.25)
    out = dc_block(out, 34.0)
    return fade_edges(normalize_peak(out, -1.2), 0.5, 55.0)


# --- 16: Hit Impact (crisp ballistic armor thud + concrete spall chip) ---
def synth_hit_impact(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(7001 + var * 109)
    pitch_v = [1.0, 1.08, 0.92][var % 3]
    n_dry = int(SR * 0.14)
    dry = np.zeros(n_dry, dtype=np.float64)

    th = pitch_sweep_sine(n_dry, 260.0 * pitch_v, 78.0 * pitch_v, 10.0) * exp_env(n_dry, 0.2, 22.0)
    spall = bp(rng.standard_normal(n_dry), 850.0, 4600.0, 2) * exp_env(n_dry, 0.12, 14.0)
    metal = biquad_band(rng.standard_normal(n_dry), 1650.0 * pitch_v, 6.0) * exp_env(n_dry, 0.15, 18.0) * 0.52
    dry = time_varying_lp(asym_sat(th * 0.85 + spall * 0.82 + metal, 2.2, 0.12), 5400.0, 750.0, 22.0)

    out = apply_outdoor_tail(dry, ir_f, wet_gain=0.18, predelay_ms=5.0, tail_lp_hz=2400.0, tail_hp_hz=90.0, max_dur_s=0.26)
    out = dc_block(out, 65.0)
    return fade_edges(normalize_peak(out, -2.0), 0.2, 22.0)


# --- 17: Armor Bounce (Csound physical-modeled steel plate clang + shell ricochet ZING!) ---
def synth_armor_bounce(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(7101 + var * 127)
    pitch_v = [1.0, 1.12, 0.89][var % 3]
    ric = csound_ricochet(820.0 * pitch_v, 0.44, seed=7111 + var * 31, bend=[1.0, 1.14, 0.88][var % 3])
    ric = bp(ric, 240.0, 5200.0, 2)
    ric = biquad_peak(ric, 3400.0, 1.3, -3.5)

    n_dry = int(SR * 0.48)
    dry = np.zeros(n_dry, dtype=np.float64)
    # Initial kinetic hull slap
    sl_n = int(SR * 0.045)
    slap = pitch_sweep_sine(sl_n, 290.0 * pitch_v, 88.0, 9.0) * exp_env(sl_n, 0.15, 16.0)
    spark = bp(rng.standard_normal(sl_n), 1400.0, 5600.0, 2) * exp_env(sl_n, 0.12, 10.0)
    place_add(dry, asym_sat(slap * 0.85 + spark * 0.65, 2.4, 0.10), 0.0, 0.82)
    place_add(dry, normalize_peak(ric, -1.5), 1.0, 1.00)

    out = apply_outdoor_tail(dry, ir_u, wet_gain=0.28, predelay_ms=8.0, tail_lp_hz=3200.0, tail_hp_hz=110.0, max_dur_s=0.72)
    out = dc_block(out, 85.0)
    return fade_edges(normalize_peak(out, -1.5), 0.2, 35.0)


# --- 18: ERA Block (Explosive Reactive Armor brick violent counter-blast + steel plate clap!) ---
def synth_era_block(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(7201 + var * 139)
    pitch_v = [1.0, 1.05, 0.94][var % 3]
    n_dry = int(SR * 0.36)
    dry = np.zeros(n_dry, dtype=np.float64)

    clank = csound_breech_clank(480.0 * pitch_v, 0.22, seed=7211 + var * 23)
    clank = normalize_peak(bp(clank, 320.0, 4400.0, 2), -2.0) * exp_env(len(clank), 0.2, 65.0)
    place_add(dry, clank, 0.0, 0.72)

    sn = int(SR * 0.11)
    blast = time_varying_lp(rng.standard_normal(sn), 9600.0, 580.0, 16.0) * exp_env(sn, 0.12, 24.0)
    thud = pitch_sweep_sine(sn, 210.0 * pitch_v, 54.0 * pitch_v, 18.0) * exp_env(sn, 0.25, 38.0)
    place_add(dry, time_varying_lp(asym_sat(blast * 0.98 + thud * 0.92, 3.0, 0.20), 8600.0, 820.0, 28.0), 0.4, 1.05)

    out = apply_outdoor_tail(dry, ir_u, wet_gain=0.30, predelay_ms=8.0, tail_lp_hz=2800.0, tail_hp_hz=55.0, max_dur_s=0.68)
    out = dc_block(out, 45.0)
    out = biquad_peak(out, 3200.0, 1.5, -2.5)
    return fade_edges(normalize_peak(out, -1.2), 0.2, 35.0)


# --- 19: Explosion Small (tight mortar / ATGM / IFV HE shrapnel detonation!) ---
def synth_explosion_small(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(7301 + var * 149)
    pitch_v = [1.0, 0.94, 1.06][var % 3]
    n_dry = int(SR * 0.62)
    dry = np.zeros(n_dry, dtype=np.float64)

    cr_n = int(SR * 0.11)
    cr = time_varying_lp(rng.standard_normal(cr_n), 8800.0, 520.0, 19.0) * exp_env(cr_n, 0.18, 25.0)
    place_add(dry, time_varying_lp(asym_sat(hp(cr, 200.0, 2), 3.0, 0.20), 8400.0, 760.0, 26.0), 0.0, 1.02)

    bn = int(SR * 0.56)
    sub = pitch_sweep_sine(bn, 148.0 * pitch_v, 38.0 * pitch_v, 52.0) * exp_env(bn, 0.5, 165.0)
    roar = time_varying_lp(pink_noise(rng, bn), 2100.0, 140.0, 68.0) * exp_env(bn, 0.6, 155.0)
    roar = biquad_peak(roar, 175.0 * pitch_v, 1.0, 4.0)
    body = time_varying_lp(asym_sat(sub * 1.02 + roar * 1.05, 2.7, 0.20), 5400.0, 340.0, 62.0)
    place_add(dry, body, 1.0, 1.05)

    # Sparse crisp shrapnel / gravel scatter
    for _ in range(10):
        pos = rng.uniform(55.0, 340.0)
        cl = int(SR * 0.016)
        chip = bp(rng.standard_normal(cl), rng.uniform(900.0, 2400.0), 4200.0, 2) * exp_env(cl, 0.2, 4.5)
        place_add(dry, chip, pos, rng.uniform(0.10, 0.24))

    ir_mix = 0.65 * ir_u + 0.35 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.40, predelay_ms=11.0, tail_lp_hz=2300.0, tail_hp_hz=36.0, max_dur_s=1.35)
    out = dc_block(out, 28.0)
    out = biquad_peak(out, 3000.0, 1.4, -2.5)
    return fade_edges(normalize_peak(out, -0.9), 0.3, 55.0)


# --- 20: Explosion Heavy (catastrophic MBT / mech ammo-rack detonation + falling steel debris!) ---
def synth_explosion_heavy(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(7401 + var * 163)
    pitch_v = [1.0, 0.94, 1.05][var % 3]
    n_dry = int(SR * 1.25)
    dry = np.zeros(n_dry, dtype=np.float64)

    # Primary hull rupture + ammo-rack secondary fireball (+48 ms)
    sh_n = int(SR * 0.18)
    shock = time_varying_lp(rng.standard_normal(sh_n), 8200.0, 360.0, 28.0) * exp_env(sh_n, 0.2, 36.0)
    place_add(dry, time_varying_lp(asym_sat(hp(shock, 150.0, 2), 3.1, 0.22), 8600.0, 620.0, 32.0), 0.0, 1.08)

    bn = int(SR * 1.12)
    sub1 = pitch_sweep_sine(bn, 118.0 * pitch_v, 27.0 * pitch_v, 105.0) * exp_env(bn, 0.8, 340.0)
    sub2 = pitch_sweep_sine(bn, 76.0 * pitch_v, 23.0 * pitch_v, 155.0) * exp_env(bn, 4.0, 410.0) * 0.65
    fire = time_varying_lp(pink_noise(rng, bn), 1850.0, 105.0, 130.0) * exp_env(bn, 1.2, 310.0)
    fire = biquad_peak(fire, 115.0 * pitch_v, 0.9, 5.2)
    body = time_varying_lp(asym_sat(sub1 * 1.10 + sub2 + fire * 1.10, 2.8, 0.22), 4800.0, 260.0, 95.0)
    place_add(dry, body, 1.5, 1.12)

    # Heavy secondary cookoff whoomp at +75ms
    ck_n = int(SR * 0.52)
    ck = time_varying_lp(pink_noise(rng, ck_n), 1250.0, 135.0, 95.0) * exp_env(ck_n, 16.0, 185.0)
    place_add(dry, asym_sat(ck, 2.2, 0.14), 72.0 + var * 14.0, 0.55)

    # Tearing steel hull & falling metal debris pings (Csound!)
    deb = csound_breech_clank(295.0 * pitch_v, 0.36, seed=7411 + var * 31)
    deb = normalize_peak(bp(deb, 220.0, 3600.0, 2), -3.0) * exp_env(len(deb), 1.0, 135.0)
    place_add(dry, deb, 22.0, 0.42)
    deb2 = csound_breech_clank(540.0 * pitch_v, 0.28, seed=7451 + var * 37)
    deb2 = normalize_peak(bp(deb2, 380.0, 3800.0, 2), -4.0) * exp_env(len(deb2), 2.0, 105.0)
    place_add(dry, deb2, 240.0 + var * 28.0, 0.24)

    ir_mix = 0.68 * ir_u + 0.32 * ir_f
    out = apply_outdoor_tail(dry, ir_mix, wet_gain=0.46, predelay_ms=14.0, tail_lp_hz=1950.0, tail_hp_hz=30.0, max_dur_s=2.20)
    out = dc_block(out, 25.0)
    out = biquad_peak(out, 2800.0, 1.3, -2.8)
    return fade_edges(normalize_peak(out, -0.7), 0.4, 95.0)


# --- 21: Building Collapse (seismic concrete pancake + cascading rubble & steel groan) ---
def synth_building_collapse(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(7501 + var * 173)
    pitch_v = [1.0, 0.94, 1.05][var % 3]
    n_dry = int(SR * 1.55)
    dry = np.zeros(n_dry, dtype=np.float64)

    # Deep structural sub-collapse rumble with organic low-frequency slab impacts
    t = np.arange(n_dry) / SR
    env = np.clip(t / 0.04, 0.0, 1.0) * np.exp(-((np.maximum(t - 0.22, 0.0) / 0.62) ** 1.35))
    ft = int(SR * 0.22)
    env[-ft:] *= 0.5 * (1.0 + np.cos(np.linspace(0.0, math.pi, ft)))

    rumble = bp(pink_noise(rng, n_dry), 32.0, 210.0, 2) * env * 1.25
    sub = pitch_sweep_sine(n_dry, 78.0 * pitch_v, 26.0 * pitch_v, 380.0) * env * 0.72
    place_add(dry, time_varying_lp(asym_sat(rumble + sub, 2.3, 0.16), 2400.0, 240.0, 260.0), 0.0, 1.00)

    # Cascading concrete floor slams + rubble avalanche
    for k in range(7):
        pos = 18.0 + k * (145.0 + rng.uniform(-25.0, 35.0))
        g = 0.85 * math.exp(-k * 0.18)
        sn = int(SR * 0.24)
        slab = time_varying_lp(pink_noise(rng, sn), 1600.0, 180.0, 58.0) * exp_env(sn, 2.0, 75.0)
        th = pitch_sweep_sine(sn, 115.0 * pitch_v, 34.0, 42.0) * exp_env(sn, 1.5, 85.0)
        place_add(dry, lp(asym_sat(slab * 0.95 + th * 0.75, 2.2, 0.14), 2600.0, 2), pos, g)

    # Concrete / rebar debris crackles & glass cascade
    for _ in range(36):
        pos = rng.uniform(25.0, 1050.0)
        cl = int(SR * 0.020)
        deb = bp(rng.standard_normal(cl), rng.uniform(600.0, 2200.0), 4200.0, 2) * exp_env(cl, 0.3, 6.0)
        place_add(dry, deb, pos, rng.uniform(0.08, 0.28) * math.exp(-pos / 750.0))

    out = apply_outdoor_tail(dry, ir_u, wet_gain=0.40, predelay_ms=14.0, tail_lp_hz=1850.0, tail_hp_hz=28.0, max_dur_s=2.15)
    out = dc_block(out, 24.0)
    out = biquad_peak(out, 3100.0, 1.3, -3.0)
    return fade_edges(normalize_peak(out, -0.8), 1.0, 95.0)


# --- 22: Jetpack Takeoff (armored turbine afterburner ignition WHOOSH!) ---
def synth_jetpack_takeoff(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(7601 + var * 181)
    pitch_v = [1.0, 1.06, 0.95][var % 3]
    n_dry = int(SR * 0.56)
    dry = np.zeros(n_dry, dtype=np.float64)
    t = np.arange(n_dry) / SR

    # Ignition pop
    ig_n = int(SR * 0.075)
    ig = pitch_sweep_sine(ig_n, 165.0 * pitch_v, 58.0, 24.0) * exp_env(ig_n, 1.5, 34.0)
    place_add(dry, asym_sat(ig, 2.2, 0.12), 0.0, 0.80)

    # Rising jet turbine whine + turbulent exhaust thrust
    turb = lp(rng.standard_normal(n_dry), 26.0, 2)
    turb = 0.78 + 0.32 * (turb / (np.max(np.abs(turb)) + 1e-9))
    env = np.clip(t / 0.045, 0.0, 1.0) * np.exp(-((np.maximum(t - 0.14, 0.0) / 0.20) ** 1.5))
    ft = int(SR * 0.11)
    env[-ft:] *= 0.5 * (1.0 + np.cos(np.linspace(0.0, math.pi, ft)))

    f_jet = 220.0 * pitch_v + 480.0 * pitch_v * (t / 0.56)
    whine = np.sin(2.0 * math.pi * np.cumsum(f_jet) / SR) * 0.28
    roar = bp(pink_noise(rng, n_dry), 110.0, 1850.0, 2) * turb * 1.05
    jet = asym_sat((roar + whine) * env, 1.9, 0.10)
    jet = biquad_peak(jet, 3200.0, 1.3, -3.5)
    place_add(dry, jet, 8.0, 0.96)

    out = apply_outdoor_tail(dry, ir_f, wet_gain=0.26, predelay_ms=10.0, tail_lp_hz=2200.0, tail_hp_hz=48.0, max_dur_s=0.82)
    out = dc_block(out, 40.0)
    return fade_edges(normalize_peak(out, -1.4), 0.6, 45.0)


# --- 23: Jetpack Land (heavy armored mech / jumper hydraulic ground stomp + steel servo clank!) ---
def synth_jetpack_land(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(7701 + var * 191)
    pitch_v = [1.0, 0.95, 1.05][var % 3]
    n_dry = int(SR * 0.44)
    dry = np.zeros(n_dry, dtype=np.float64)

    st_n = int(SR * 0.34)
    sub = pitch_sweep_sine(st_n, 142.0 * pitch_v, 36.0 * pitch_v, 38.0) * exp_env(st_n, 0.4, 115.0)
    thud = time_varying_lp(pink_noise(rng, st_n), 1850.0, 140.0, 34.0) * exp_env(st_n, 0.3, 85.0)
    place_add(dry, time_varying_lp(asym_sat(sub * 1.08 + thud * 0.88, 2.5, 0.18), 4200.0, 320.0, 44.0), 0.0, 1.05)

    servo = csound_breech_clank(340.0 * pitch_v, 0.20, seed=7711 + var * 19)
    servo = normalize_peak(bp(servo, 240.0, 3400.0, 2), -3.0) * exp_env(len(servo), 0.4, 65.0)
    place_add(dry, servo, 4.0, 0.52)

    out = apply_outdoor_tail(dry, ir_u, wet_gain=0.28, predelay_ms=9.0, tail_lp_hz=2200.0, tail_hp_hz=38.0, max_dur_s=0.72)
    out = dc_block(out, 30.0)
    return fade_edges(normalize_peak(out, -1.2), 0.3, 40.0)


# --- 24: Phase Blink (Velvet Null quantum space-fold vacuum implosion + glassy shimmer!) ---
def synth_phase_blink(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(7801 + var * 199)
    pitch_v = [1.0, 1.06, 0.94][var % 3]
    n_dry = int(SR * 0.50)
    dry = np.zeros(n_dry, dtype=np.float64)
    t = np.arange(n_dry) / SR

    # Reverse-suction whoosh into quantum snap at +70ms
    su_n = int(SR * 0.085)
    t_s = np.arange(su_n) / SR
    suck = bp(pink_noise(rng, su_n), 280.0, 2400.0, 2) * ((t_s / 0.085) ** 2.4)
    place_add(dry, fade_edges(suck, 4.0, 4.0), 0.0, 0.62)

    # Space-fold sub implosion + warm crystalline chord shimmer (never shrill!)
    im_n = int(SR * 0.38)
    t_i = np.arange(im_n) / SR
    sub = pitch_sweep_sine(im_n, 185.0 * pitch_v, 36.0 * pitch_v, 55.0) * exp_env(im_n, 0.6, 135.0)
    f_w = 520.0 * pitch_v + 1150.0 * pitch_v * np.exp(-t_i / 0.065)
    warp = np.sin(2.0 * math.pi * np.cumsum(f_w) / SR) * 0.45
    shimmer = (np.sin(2.0 * math.pi * 660.0 * pitch_v * t_i) * 0.35 +
               np.sin(2.0 * math.pi * 990.0 * pitch_v * t_i) * 0.28 +
               np.sin(2.0 * math.pi * 1320.0 * pitch_v * t_i) * 0.18) * exp_env(im_n, 2.0, 165.0)
    body = asym_sat(sub * 0.98 + (warp + shimmer) * exp_env(im_n, 1.0, 150.0), 1.8, 0.06)
    body = biquad_peak(body, 3200.0, 1.3, -3.5)
    place_add(dry, body, 68.0, 0.96)

    out = apply_outdoor_tail(dry, ir_f, wet_gain=0.30, predelay_ms=9.0, tail_lp_hz=2800.0, tail_hp_hz=38.0, max_dur_s=0.82)
    out = dc_block(out, 30.0)
    return fade_edges(normalize_peak(out, -1.3), 0.4, 45.0)


# --- 25: Smoke Pop (81mm pneumatic smoke discharger FOOMP + canister pop & aerosol hiss!) ---
def synth_smoke_pop(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(7901 + var * 211)
    pitch_v = [1.0, 1.05, 0.95][var % 3]
    n_dry = int(SR * 0.62)
    dry = np.zeros(n_dry, dtype=np.float64)

    fm_n = int(SR * 0.13)
    foomp = pitch_sweep_sine(fm_n, 185.0 * pitch_v, 68.0 * pitch_v, 22.0) * exp_env(fm_n, 0.8, 38.0)
    pop = bp(rng.standard_normal(fm_n), 420.0, 2600.0, 2) * exp_env(fm_n, 0.4, 18.0) * 0.65
    place_add(dry, asym_sat(foomp * 0.98 + pop, 2.2, 0.12), 0.0, 0.96)

    hs_n = int(SR * 0.54)
    t = np.arange(hs_n) / SR
    env = np.clip(t / 0.045, 0.0, 1.0) * np.exp(-((np.maximum(t - 0.09, 0.0) / 0.22) ** 1.35))
    ft = int(SR * 0.12)
    env[-ft:] *= 0.5 * (1.0 + np.cos(np.linspace(0.0, math.pi, ft)))
    hiss = bp(pink_noise(rng, hs_n), 480.0, 3400.0, 2) * env * 0.72
    hiss = biquad_peak(hiss, 3200.0, 1.2, -3.5)
    place_add(dry, hiss, 26.0, 0.85)

    out = apply_outdoor_tail(dry, ir_f, wet_gain=0.22, predelay_ms=8.0, tail_lp_hz=2600.0, tail_hp_hz=55.0, max_dur_s=0.86)
    out = dc_block(out, 42.0)
    return fade_edges(normalize_peak(out, -1.6), 0.4, 48.0)


# --- 26: Unload Drop (armored IFV/VTOL hydraulic ramp hiss + heavy steel deck slam!) ---
def synth_unload_drop(var: int, ir_u: np.ndarray, ir_f: np.ndarray) -> np.ndarray:
    rng = np.random.default_rng(8001 + var * 223)
    pitch_v = [1.0, 1.04, 0.96][var % 3]
    n_dry = int(SR * 0.40)
    dry = np.zeros(n_dry, dtype=np.float64)

    # Hydraulic actuator hiss (0..95 ms)
    hy_n = int(SR * 0.14)
    hiss = bp(pink_noise(rng, hy_n), 620.0, 3200.0, 2) * exp_env(hy_n, 4.0, 48.0) * 0.62
    place_add(dry, hiss, 0.0, 0.80)

    # Heavy armored ramp steel clunk at +82 ms
    cl = csound_breech_clank(260.0 * pitch_v, 0.22, seed=8011 + var * 29)
    cl = normalize_peak(bp(cl, 180.0, 3200.0, 2), -2.5) * exp_env(len(cl), 0.3, 68.0)
    th_n = int(SR * 0.18)
    th = pitch_sweep_sine(th_n, 155.0 * pitch_v, 48.0 * pitch_v, 24.0) * exp_env(th_n, 0.4, 58.0)
    place_add(dry, asym_sat(th * 0.95, 2.2, 0.14), 78.0 + var * 6.0, 0.92)
    place_add(dry, cl, 80.0 + var * 6.0, 0.68)

    out = apply_outdoor_tail(dry, ir_u, wet_gain=0.22, predelay_ms=8.0, tail_lp_hz=2400.0, tail_hp_hz=45.0, max_dur_s=0.62)
    out = dc_block(out, 38.0)
    return fade_edges(normalize_peak(out, -1.5), 0.3, 35.0)


# Exact 1-to-1 registry matching `SfxId` discriminants 0..26 in `src/audio/synth.rs`!
SFX_REGISTRY = [
    (0,  "aegis_pulse_rifle",   "00 AEGIS Pulse Rifle",      synth_aegis_pulse_rifle),
    (1,  "ferrum_autorifle",    "01 FERRUM 7.62 Autorifle",  synth_ferrum_autorifle),
    (2,  "chimera_flechette",   "02 CHIMERA Flechette",      synth_chimera_flechette),
    (3,  "sniper_rail",         "03 Sniper Rail DMR",        synth_sniper_rail),
    (4,  "heavy_mg",            "04 Heavy MG .50cal",        synth_heavy_mg),
    (5,  "autocannon_30",       "05 Autocannon 30mm",        synth_autocannon_30),
    (6,  "flak_aa",             "06 Flak AA Quad",           synth_flak_aa),
    (7,  "aegis_railgun_heavy", "07 AEGIS Heavy Railgun",    synth_aegis_railgun_heavy),
    (8,  "ferrum_cannon_125",   "08 FERRUM 125mm Cannon",    synth_ferrum_cannon_125),
    (9,  "emp_phase",           "09 EMP Phase Lance",        synth_emp_phase),
    (10, "atgm_launch",         "10 ATGM / SAM Launch",      synth_atgm_launch),
    (11, "mlrs_salvo",          "11 MLRS Rocket Salvo",      synth_mlrs_salvo),
    (12, "mortar_pop",          "12 120mm Mortar Pop",       synth_mortar_pop),
    (13, "ferrum_howitzer_203", "13 203mm Howitzer",         synth_ferrum_howitzer_203),
    (14, "ferrum_flamethrower", "14 Thermobaric Flamer",     synth_ferrum_flamethrower),
    (15, "chimera_bio_sonic",   "15 CHIMERA Bio-Sonic",      synth_chimera_bio_sonic),
    (16, "hit_impact",          "16 Hit Impact",             synth_hit_impact),
    (17, "armor_bounce",        "17 Armor Ricochet",         synth_armor_bounce),
    (18, "era_block",           "18 ERA Counter-Blast",      synth_era_block),
    (19, "explosion_small",     "19 Explosion Small",        synth_explosion_small),
    (20, "explosion_heavy",     "20 Explosion Heavy",        synth_explosion_heavy),
    (21, "building_collapse",   "21 Building Collapse",      synth_building_collapse),
    (22, "jetpack_takeoff",     "22 Jetpack Takeoff",        synth_jetpack_takeoff),
    (23, "jetpack_land",        "23 Jetpack Land",           synth_jetpack_land),
    (24, "phase_blink",         "24 Phase Blink",            synth_phase_blink),
    (25, "smoke_pop",           "25 Smoke Pop",              synth_smoke_pop),
    (26, "unload_drop",         "26 Unload Ramp Drop",       synth_unload_drop),
]


# =============================================================================
# Acoustic QA Metrics + SoX Spectrogram Sheets + NOSX Pack Builder
# =============================================================================

def measure_metrics(x: np.ndarray) -> dict:
    pk = float(np.max(np.abs(x))) + 1e-9
    rms = float(np.sqrt(np.mean(x * x))) + 1e-9
    pk_db = 20.0 * math.log10(pk)
    rms_db = 20.0 * math.log10(rms)
    crest = pk_db - rms_db
    spec = np.abs(np.fft.rfft(x)) + 1e-12
    pwr = spec ** 2
    freqs = np.fft.rfftfreq(len(x), 1.0 / SR)
    centroid = float(np.sum(freqs * pwr) / np.sum(pwr))
    e_lo = float(np.sum(pwr[(freqs >= 30) & (freqs <= 250)]))
    e_mid = float(np.sum(pwr[(freqs > 250) & (freqs < 2500)]))
    e_harsh = float(np.sum(pwr[(freqs >= 2500) & (freqs <= 5500)]))
    e_tot = float(np.sum(pwr)) + 1e-12
    return {
        "dur_s": len(x) / SR,
        "peak_dbfs": pk_db,
        "rms_dbfs": rms_db,
        "crest_db": crest,
        "centroid_hz": centroid,
        "low_pct": 100.0 * e_lo / e_tot,
        "mid_pct": 100.0 * e_mid / e_tot,
        "harsh_pct": 100.0 * e_harsh / e_tot,
    }


def make_spectrogram(wav_path: Path, png_path: Path, title: str) -> None:
    subprocess.run(
        ["sox", str(wav_path), "-n", "spectrogram", "-x", "480", "-y", "190", "-z", "85", "-t", title, "-o", str(png_path)],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def encode_ogg_mono(wav_path: Path, ogg_path: Path, q: float = 5.0) -> bytes:
    subprocess.run(
        [
            "ffmpeg", "-y", "-loglevel", "error",
            "-i", str(wav_path),
            "-ac", "1", "-ar", str(SR),
            "-c:a", "libvorbis", "-q:a", f"{q:.1f}",
            str(ogg_path),
        ],
        check=True,
    )
    return ogg_path.read_bytes()


def stitch_grid(pngs: list[Path], cols: int, rows: int, out_png: Path) -> None:
    tw, th = 560, 230
    parts = []
    for i in range(len(pngs)):
        parts.append(
            f"[{i}:v]scale={tw}:{th}:force_original_aspect_ratio=decrease,"
            f"pad={tw}:{th}:(ow-iw)/2:(oh-ih)/2:black[v{i}]"
        )
    row_labels = []
    for r in range(rows):
        inps = "".join(f"[v{r*cols + c}]" for c in range(cols))
        parts.append(f"{inps}hstack=inputs={cols}[r{r}]")
        row_labels.append(f"[r{r}]")
    parts.append(f"{''.join(row_labels)}vstack=inputs={rows}[out]")
    fc = ";".join(parts)
    subprocess.run(
        [
            "ffmpeg", "-y", "-loglevel", "error",
            *[a for p in pngs for a in ("-i", str(p))],
            "-filter_complex", fc,
            "-map", "[out]", str(out_png),
        ],
        check=True,
    )


def build_pack_nosx(out_nosx: Path, qa_dir: Path | None) -> None:
    ir_u, ir_f = build_battlefield_irs()
    class_count = len(SFX_REGISTRY)
    print(f"=== SYNTHESIZING FULL {class_count}-CLASS x {VARIANTS}-RR STUDIO SFX BANK ({class_count*VARIANTS} CLIPS) ===")

    with tempfile.TemporaryDirectory(prefix="neon_sfx_pack_") as td:
        work = Path(td) if qa_dir is None else qa_dir
        work.mkdir(parents=True, exist_ok=True)

        # Render all 81 clips + encode mono Ogg Vorbis in parallel across CPU cores!
        def render_one(task: tuple[int, str, str, object, int]):
            sfx_id, slug, label, fn, v = task
            buf = fn(v, ir_u, ir_f)
            assert np.all(np.isfinite(buf)), f"NaN/Inf in {slug} v{v+1}"
            m = measure_metrics(buf)
            wp = work / f"{sfx_id:02d}_{slug}_v{v+1}.wav"
            op = work / f"{sfx_id:02d}_{slug}_v{v+1}.ogg"
            write_wav_mono16(wp, buf)
            ogg_bytes = encode_ogg_mono(wp, op, q=5.0)
            spec_p = None
            if v == 0 and qa_dir is not None:
                spec_p = work / f"spec_{sfx_id:02d}_{slug}.png"
                make_spectrogram(wp, spec_p, f"{label} (v1)")
            return (sfx_id, v, slug, m, ogg_bytes, spec_p)

        tasks = [
            (sfx_id, slug, label, fn, v)
            for sfx_id, slug, label, fn in SFX_REGISTRY
            for v in range(VARIANTS)
        ]

        with ThreadPoolExecutor(max_workers=8) as ex:
            results = list(ex.map(render_one, tasks))

        results.sort(key=lambda r: (r[0], r[1]))

        total_dur = 0.0
        total_ogg = 0
        spec_pngs: list[Path] = []
        for sfx_id, v, slug, m, ogg_bytes, spec_p in results:
            total_dur += m["dur_s"]
            total_ogg += len(ogg_bytes)
            if spec_p is not None:
                spec_pngs.append(spec_p)
            if v == 0:
                print(
                    f"  [{sfx_id:02d}] {slug:20s} | dur={m['dur_s']:.2f}s | pk={m['peak_dbfs']:+.1f}dB | "
                    f"crest={m['crest_db']:4.1f}dB | cent={m['centroid_hz']:5.0f}Hz | "
                    f"lo={m['low_pct']:4.1f}% mid={m['mid_pct']:4.1f}% 2.5-5.5k={m['harsh_pct']:4.1f}% | "
                    f"ogg={len(ogg_bytes)/1024:.1f}KB"
                )

        # Write binary NOSX v1 container!
        out_nosx.parent.mkdir(parents=True, exist_ok=True)
        with out_nosx.open("wb") as f:
            f.write(struct.pack("<4sHHHHI", b"NOSX", 1, class_count, VARIANTS, 0, SR))
            for sfx_id, v, _slug, _m, ogg_bytes, _sp in results:
                f.write(struct.pack("<BBHI", sfx_id, v, 0, len(ogg_bytes)))
                f.write(ogg_bytes)

        pack_kb = out_nosx.stat().st_size / 1024.0
        print(f"\n[NOSX PACK READY] {out_nosx} -> {pack_kb:.1f} KB ({pack_kb/1024.0:.2f} MB) | "
              f"{len(results)} clips | {total_dur:.1f}s audio | avg {total_ogg/len(results)/1024.0:.1f} KB/clip")

        if qa_dir is not None and len(spec_pngs) == 27:
            # Split into two crisp readable 3x5 / 3x4 spectrogram QA contact sheets!
            s1 = qa_dir / "qa_spectrograms_weapons_00_14.png"
            s2 = qa_dir / "qa_spectrograms_combat_15_26.png"
            stitch_grid(spec_pngs[0:15], 3, 5, s1)
            stitch_grid(spec_pngs[15:27], 3, 4, s2)
            print(f"Saved QA spectrogram sheets:\n  {s1}\n  {s2}")


def build_audition(out_dir: Path) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    ir_u, ir_f = build_battlefield_irs()
    weapons = [
        ("aegis_pulse_rifle",   "AEGIS Pulse Rifle",         synth_aegis_pulse_rifle,   0.38, 0.72),
        ("aegis_railgun_heavy", "AEGIS Heavy Railgun",       synth_aegis_railgun_heavy, 1.35, 1.00),
        ("ferrum_cannon_125",   "FERRUM 125mm MBT Cannon",   synth_ferrum_cannon_125,   1.40, 1.00),
        ("ferrum_flamethrower", "FERRUM Thermobaric Flamer", synth_ferrum_flamethrower, 1.15, 0.88),
        ("ferrum_howitzer_203", "FERRUM 203mm Howitzer",     synth_ferrum_howitzer_203, 2.05, 1.08),
        ("chimera_bio_sonic",   "CHIMERA Bio-Sonic Shriek",  synth_chimera_bio_sonic,   1.20, 0.92),
    ]
    bank: dict[str, list[np.ndarray]] = {}
    spec_pngs: list[Path] = []
    for slug, label, fn, gap_s, rel_gain in weapons:
        vars_buf = []
        for v in range(3):
            buf = fn(v, ir_u, ir_f)
            vars_buf.append(buf)
            wp = out_dir / f"{slug}_v{v+1}.wav"
            write_wav_mono16(wp, buf)
            if v == 0:
                sp_png = out_dir / f"spec_{slug}.png"
                make_spectrogram(wp, sp_png, f"{label} (v1)")
                spec_pngs.append(sp_png)
        bank[slug] = vars_buf

    stitch_grid(spec_pngs, 3, 2, out_dir / "weapon_audition_spectrograms.png")
    cursor_ms = 350.0
    events: list[tuple[float, str, int, float, float]] = []
    for slug, _label, _fn, gap_s, rel_gain in weapons:
        for v in range(3):
            events.append((cursor_ms, slug, v, 0.0, rel_gain))
            cursor_ms += (gap_s * 1000.0) if v < 2 else (gap_s * 1000.0 + 480.0)
    total_ms = cursor_ms + 800.0
    n_tot = int(SR * total_ms * 1e-3)
    mix_l = np.zeros(n_tot, dtype=np.float64)
    mix_r = np.zeros(n_tot, dtype=np.float64)
    for ms, slug, v, pan, g in events:
        buf = bank[slug][v]
        ang = ((pan + 1.0) * 0.5) * (math.pi * 0.5)
        place_add(mix_l, buf, ms, g * math.cos(ang))
        place_add(mix_r, buf, ms, g * math.sin(ang))
    mix_l = np.tanh(mix_l * 1.18) * 0.92
    mix_r = np.tanh(mix_r * 1.18) * 0.92
    write_wav_stereo16(out_dir / "weapon_audition_v1.wav", mix_l, mix_r)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--audition", type=str, help="Output directory for 6-weapon audition pass")
    ap.add_argument("--pack-nosx", type=str, help="Synthesize all 27 classes x 3 RR and pack binary NOSX file")
    ap.add_argument("--qa-dir", type=str, default=None, help="Optional directory to save WAVs + QA spectrograms")
    args = ap.parse_args()
    if args.pack_nosx:
        build_pack_nosx(Path(args.pack_nosx), Path(args.qa_dir) if args.qa_dir else None)
    elif args.audition:
        build_audition(Path(args.audition))
    else:
        ap.error("Specify --pack-nosx or --audition")


if __name__ == "__main__":
    main()
