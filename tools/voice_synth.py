#!/usr/bin/env python3
"""
NEON ORDER — Shared AAA Sci-Fi / Cyborg Voice Synthesis Engines
Used by BOTH the Voice Swiper audition server AND `tools/gen_ai_voices.py`
so every synth mode sounds 100% identical in the Swiper and in-game!

Engines:
  - raw         : Pass-through clean ElevenLabs voice
  - neural_ssb  : Nebula / Ultron / Cyberpunk — Hilbert SSB harmonic shear + micro-detuned synthetic double
  - cabal       : C&C CABAL / Crysis Nanosuit — rubberband formant-locked -12st sub-throat + ±0.42st cold unison
  - hybrid_voc  : Modern Silicon Vocoder — 20-band formant envelope driving dark cyberpunk saw+sub carrier under crisp consonants
  - phase_lock  : Cold Phase-Locked AI — STFT phase-locked synthetic cadence + subtle formant shift
  - codec_ghost : Neural Codec Ghost — FFT spectral bin quantization + subtle SSB shear + stealth sub-whisper
"""
import subprocess
import tempfile
from pathlib import Path

import numpy as np
from scipy.io import wavfile
from scipy.signal import butter, hilbert, istft, lfilter, sosfilt, stft

SYNTH_MODES = [
    ("raw",         "RAW VOICE",    "Clean ElevenLabs voice (+ live FX sliders below)"),
    ("neural_ssb",  "NEURAL SSB",   "Nebula / Ultron — Hilbert harmonic shear + synthetic micro-double"),
    ("cabal",       "CABAL / NANO", "C&C CABAL / Crysis Nanosuit — sub-octave throat + cold metallic unison"),
    ("hybrid_voc",  "SILICON VOC",  "Modern hybrid vocoder — dark cyberpunk synth vowels + razor consonants"),
    ("phase_lock",  "PHASE-LOCK",   "Rigid STFT phase-locked synthetic AI cadence"),
    ("codec_ghost", "CODEC GHOST",  "Intercepted neural-net FFT bin crush + eerie harmonic shear"),
]


def _rubberband_shift(x: np.ndarray, sr: int, semitones: float, formant: bool = True) -> np.ndarray:
    """High-precision pitch shift via rubberband CLI (preserves exact length!)."""
    with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as f_in, \
         tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as f_out:
        p_in, p_out = Path(f_in.name), Path(f_out.name)
    try:
        wavfile.write(str(p_in), sr, np.clip(x * 32767.0, -32767, 32767).astype(np.int16))
        cmd = ["rubberband", "-q", "-3", "-p", f"{semitones:.3f}"]
        if formant:
            cmd.append("--formant")
        cmd.extend([str(p_in), str(p_out)])
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        _, pcm = wavfile.read(str(p_out))
        y = pcm.astype(np.float64) / 32768.0
        if len(y) > len(x):
            y = y[:len(x)]
        elif len(y) < len(x):
            y = np.pad(y, (0, len(x) - len(y)))
        return y
    finally:
        p_in.unlink(missing_ok=True)
        p_out.unlink(missing_ok=True)


def _ssb_shift(x: np.ndarray, shift_hz: float, sr: int) -> np.ndarray:
    """Single-sideband Hilbert frequency shift — breaks biological harmonic ratios cleanly!"""
    analytic = hilbert(x)
    t = np.arange(len(x), dtype=np.float64) / sr
    return np.real(analytic * np.exp(2j * np.pi * shift_hz * t))


def _comb(x: np.ndarray, delay_ms: float, fb: float, sr: int) -> np.ndarray:
    d = max(1, int(round(delay_ms * 0.001 * sr)))
    b = np.zeros(d + 1, dtype=np.float64)
    b[d] = 1.0
    a = np.zeros(d + 1, dtype=np.float64)
    a[0] = 1.0
    a[d] = -fb
    return lfilter(b, a, x)


def apply_synth_engine(x_in: np.ndarray, mode: str, faction: str = "aegis", sr: int = 44100) -> np.ndarray:
    """Apply one of the 6 synth engines to mono float64 audio at 44.1 kHz, preserving RMS."""
    x = np.asarray(x_in, dtype=np.float64)
    if mode == "raw" or len(x) < 256:
        return x.copy()

    rms_in = np.sqrt(np.mean(x * x) + 1e-12)
    n = len(x)
    t = np.arange(n, dtype=np.float64) / sr

    if mode == "neural_ssb":
        # Nebula / Ultron / Cyberpunk 2077 neural vocal implant:
        #   - Subtle SSB frequency shear makes vocal cords sound physically non-human
        #   - Tight formant-locked detuned double (-0.32 st) + metallic throat slap
        shift_hz = -22.0 if faction == "aegis" else (-28.0 if faction == "ferrum" else 24.0)
        ssb = _ssb_shift(x, shift_hz, sr)
        dbl = _rubberband_shift(x, sr, -0.35 if faction != "chimera" else 0.30, formant=True)
        hi_sos = butter(2, 2400.0, btype="highpass", fs=sr, output="sos")
        cons = sosfilt(hi_sos, x)
        ring_slap = _comb(ssb, 2.7 if faction == "aegis" else 3.5, 0.34, sr)
        y = x * 0.36 + ssb * 0.42 + dbl * 0.28 + ring_slap * 0.22 + cons * 0.25

    elif mode == "cabal":
        # C&C Tiberian Sun CABAL / Crysis Nanosuit / Combine Overwatch:
        #   - High-intelligibility core + restrained -12st sub-octave throat + cold metallic twin + crisp presence!
        sub_st = -12.0 if faction == "ferrum" else (-7.0 if faction == "aegis" else -12.0)
        sub = _rubberband_shift(x, sr, sub_st, formant=False)
        lp_sub = butter(2, 520.0, btype="lowpass", fs=sr, output="sos")
        sub = sosfilt(lp_sub, sub)
        dn = _rubberband_shift(x, sr, -0.36, formant=True)
        up = _rubberband_shift(x, sr, +0.34, formant=True)
        # Tight mechanical throat comb (restrained so words stay razor-clear!)
        mech = _comb(x, 3.6 if faction == "ferrum" else 2.6, 0.34, sr)
        # Speech articulation clarity layer (1.5–5.5 kHz consonants & vowels cut clean through combat!)
        pres_sos = butter(2, [1500.0, 5600.0], btype="bandpass", fs=sr, output="sos")
        presence = sosfilt(pres_sos, x)
        y = x * 0.62 + sub * (0.24 if faction == "ferrum" else 0.18) + dn * 0.20 + up * 0.16 + mech * 0.14 + presence * 0.48

    elif mode == "hybrid_voc":
        # Modern Cyberpunk Hybrid Vocoder (NOT 80s cheesy robot):
        #   - 18-band logarithmic formant envelope follower driving a dark detuned synth chord + sub-pulse
        #   - Blended cleanly under razor-sharp dry high consonants (>2.6 kHz) + 28% dry body for total clarity!
        if faction == "aegis":
            freqs = [110.0, 164.81, 220.0, 221.3, 329.63]  # Cold A-minor dark steel fifths
        elif faction == "ferrum":
            freqs = [65.41, 98.0, 130.81, 131.6, 196.0]    # Heavy C-minor industrial iron drone
        else:
            freqs = [92.50, 138.59, 185.0, 186.4, 277.18]  # Dark F#-minor stealth chord
        car = np.zeros(n, dtype=np.float64)
        for i_f, f0 in enumerate(freqs):
            ph = (t * f0) % 1.0
            saw = 2.0 * ph - 1.0
            pls = np.where(ph < 0.24, 1.0, -0.45)
            car += (saw if i_f % 2 == 0 else pls) / len(freqs)
        rng = np.random.default_rng(0xC7B0)
        car = car * 0.80 + rng.standard_normal(n) * 0.20

        edges = [120, 185, 275, 400, 560, 780, 1080, 1480, 2000, 2700, 3600, 4800, 6400, 8600]
        win = max(1, int(0.0055 * sr))
        kern = np.ones(win) / win
        voc = np.zeros(n, dtype=np.float64)
        for lo, hi in zip(edges[:-1], edges[1:]):
            sos = butter(2, [lo, hi], btype="bandpass", fs=sr, output="sos")
            mb = sosfilt(sos, x)
            env = np.sqrt(np.convolve(mb * mb, kern, mode="same") + 1e-12)
            cb = sosfilt(sos, car)
            voc += cb * env * 3.8

        hi_sos = butter(2, 2600.0, btype="highpass", fs=sr, output="sos")
        cons = sosfilt(hi_sos, x)
        # Normalize vocoder level to input before blending
        voc *= rms_in / (np.sqrt(np.mean(voc * voc) + 1e-12))
        y = voc * 0.62 + x * 0.26 + cons * 0.36

    elif mode == "phase_lock":
        # Rigid STFT Phase-Locked Synthetic AI (dark GLaDOS / cold synthetic speech engine):
        #   - Zeroes/locks FFT bin phases to deterministic synthetic carrier grid -> strips human micro-jitter
        #   - Combines with slight robotic formant warp for unmistakable machine speech!
        nperseg = 512
        noverlap = 384
        _, _, Z = stft(x, fs=sr, nperseg=nperseg, noverlap=noverlap)
        mag = np.abs(Z)
        # Lock phase strictly to synthetic quantized harmonic frame advance (pure metallic flatness!)
        k_bins, n_frames = Z.shape
        hop = nperseg - noverlap
        base_f = 138.0 if faction == "aegis" else (96.0 if faction == "ferrum" else 162.0)
        # Snap bin phases to a rigid harmonic comb phase progression
        bin_idx = np.arange(k_bins)[:, None]
        frame_idx = np.arange(n_frames)[None, :]
        synth_phase = (2.0 * np.pi * base_f * hop / sr) * frame_idx * np.round(bin_idx / max(1.0, base_f * nperseg / sr))
        # Keep 22% original phase above 3 kHz so consonants stay crisp!
        orig_ph = np.angle(Z)
        hi_mask = (bin_idx * (sr / nperseg)) > 3000.0
        Z_syn = mag * np.exp(1j * np.where(hi_mask, orig_ph, synth_phase))
        _, y_syn = istft(Z_syn, fs=sr, nperseg=nperseg, noverlap=noverlap)
        y_syn = y_syn[:n] if len(y_syn) >= n else np.pad(y_syn, (0, n - len(y_syn)))
        y_syn *= rms_in / (np.sqrt(np.mean(y_syn * y_syn) + 1e-12))
        hi_sos = butter(2, 2800.0, btype="highpass", fs=sr, output="sos")
        y = y_syn * 0.72 + x * 0.22 + sosfilt(hi_sos, x) * 0.28

    elif mode == "codec_ghost":
        # Neural Codec Ghost (CHIMERA / intercepted black-ops AI telemetry):
        #   - Sparse neural-codec bin shimmer ONLY in body (<3.2 kHz) so whisper consonants stay 100% intelligible!
        #   - Subtle SSB harmonic shear (+17 Hz) + crisp upper-mid whisper presence boost!
        nperseg = 512
        noverlap = 384
        freqs_stft, _, Z = stft(x, fs=sr, nperseg=nperseg, noverlap=noverlap)
        mag = np.abs(Z)
        thresh = np.percentile(mag, 60, axis=0, keepdims=True)
        mag_q = np.where(mag >= thresh, mag, mag * 0.32)
        mx = np.max(mag_q) + 1e-12
        mag_q = np.round((mag_q / mx) * 24.0) / 24.0 * mx
        # Keep uncrushed high-frequency consonants (>2.8 kHz) so every whispered word reads clearly!
        hi_mask = (freqs_stft >= 2800.0)[:, None]
        mag_blend = np.where(hi_mask, mag, mag_q)
        Z_q = mag_blend * np.exp(1j * np.angle(Z))
        _, y_q = istft(Z_q, fs=sr, nperseg=nperseg, noverlap=noverlap)
        y_q = y_q[:n] if len(y_q) >= n else np.pad(y_q, (0, n - len(y_q)))
        ssb = _ssb_shift(y_q, 17.0 if faction != "ferrum" else -20.0, sr)
        pres_sos = butter(2, [1800.0, 6200.0], btype="bandpass", fs=sr, output="sos")
        presence = sosfilt(pres_sos, x)
        sub = _rubberband_shift(x, sr, -12.0, formant=True) * 0.11
        y = y_q * 0.44 + ssb * 0.24 + x * 0.42 + presence * 0.52 + sub

    else:
        y = x.copy()

    # Preserve exact input RMS so live FX sliders behave identically across all synth engines!
    rms_out = np.sqrt(np.mean(y * y) + 1e-12)
    y = y * (rms_in / rms_out)
    # Gentle safety limiter against peaks
    return 0.94 * np.tanh(y / 0.94)
