#!/usr/bin/env python3
"""
NEON ORDER — Lore-Backed Rogue Corporate-AI Tactical Voice Pack Generator
Uses ElevenLabs TTS (cached raw audio so DSP tweaks cost zero API chars) +
bespoke non-radio cyberpunk AI DSP (bit-crush, sample-rate reduction, keyed
digital static, micro-comb metallic coldness, and encrypted telemetry chirps)
and packs all 63 mono 22.05 kHz Ogg Vorbis clips into `assets/voice_pack.novx`.

Lore Premise:
  "The corporations collapsed. Their armies still have orders."
  All three armies are 100% autonomous corporate defense networks whose
  legacy human-audit voice telemetry buses never shut down. You are patched
  into their command telemetry channel issuing overrides.
"""

import concurrent.futures
import json
import os
import struct
import subprocess
import sys
import tempfile
import urllib.request
from pathlib import Path

import numpy as np
from scipy.io import wavfile
from scipy.signal import butter, lfilter, sosfilt

sys.path.insert(0, str(Path(__file__).resolve().parent))
from voice_synth import apply_synth_engine

REPO = Path("/home/orderandchaos/Work/neon-order-rs")
ENV_PATH = REPO / ".env"
RAW_CACHE = Path("/home/orderandchaos/.gemini/antigravity-cli/brain/eaa3afdd-1e1f-430f-b273-d4646bdc5723/scratch/voices_raw")
PROC_DIR = Path("/home/orderandchaos/.gemini/antigravity-cli/brain/eaa3afdd-1e1f-430f-b273-d4646bdc5723/scratch/voices_proc")
QA_DIR = Path("/home/orderandchaos/.gemini/antigravity-cli/brain/eaa3afdd-1e1f-430f-b273-d4646bdc5723/scratch/voices_qa")
OUT_PACK = REPO / "assets/voice_pack.novx"

RAW_CACHE.mkdir(parents=True, exist_ok=True)
PROC_DIR.mkdir(parents=True, exist_ok=True)
QA_DIR.mkdir(parents=True, exist_ok=True)

# 11 Tactical Voice Callout Categories (indices MUST match Rust `VoiceCue` enum 0..10!)
CATEGORIES = [
    "select",          # 0: Unit selected
    "move",            # 1: Move / Attack-move / Formation order
    "attack",          # 2: Attack target / building / ability
    "spawn",           # 3: Unit called in / deployed
    "battle_start",    # 4: Match battle launch
    "sector_captured", # 5: Friendly team secures a sector
    "sector_lost",     # 6: Enemy captures / breaches a sector
    "cv_alert",        # 7: Command Unit taking damage / critical
    "unit_lost",       # 8: Friendly unit destroyed (strict 10s cooldown!)
    "victory",         # 9: Match won
    "defeat",          # 10: Match lost
]

FACTION_CFG = [
    {
        "id": 0,
        "slug": "aegis",
        "cache_prefix": "v5_synth",
        "voice_id": "IbiqUQtieFCC5zMcPeck",  # NEON_ORDER_AEGIS_V5 (NEBULA #2)
        "stability": 0.62,
        "similarity_boost": 0.85,
        "style": 0.12,
        "synth": "neural_ssb",
        "fx": {"drive": 2.6, "crush": 40.0, "metal": 34.0, "static": 24.0},
        "lines": {
            "select": [
                "Node online.",
                "Directive active.",
                "Telemetry locked.",
            ],
            "move": [
                "Enforcing vector.",
                "Compliance path set.",
                "Advancing cordon.",
            ],
            "attack": [
                "Pacifying variance.",
                "Lethal clearance confirmed.",
                "Suppressing non-compliance.",
            ],
            "spawn": [
                "Asset cleared for deployment.",
                "Reinforcement entering corridor.",
            ],
            "battle_start": [
                "Cordon live. Execute standing orders.",
                "Audit active. Hold the corridor.",
            ],
            "sector_captured": [
                "Sector pacified. Quietude restored.",
                "Grid secured. Compliance nominal.",
            ],
            "sector_lost": [
                "Warning. Cordon breach detected.",
                "Alert. Sector compliance lost.",
            ],
            "cv_alert": [
                "Critical. Command relay under fire.",
                "Alert. Command node integrity failing.",
            ],
            "unit_lost": [
                "Asset offline. Logging variance.",
                "Unit terminated. Updating ledger.",
            ],
            "victory": [
                "Directive complete. Corridor silent.",
            ],
            "defeat": [
                "Command net offline. Terminating audit.",
            ],
        },
    },
    {
        "id": 1,
        "slug": "ferrum",
        "cache_prefix": "v5_synth",
        "voice_id": "ueXWYwTUNX5HaPgF7cCf",  # NEON_ORDER_FERRUM9_V5 (NEBULA #2)
        "stability": 0.62,
        "similarity_boost": 0.85,
        "style": 0.12,
        "synth": "cabal",
        "fx": {"drive": 2.6, "crush": 28.0, "metal": 24.0, "static": 14.0},
        "lines": {
            "select": [
                "Chassis synced.",
                "Quota pending.",
                "Foundry unit online.",
            ],
            "move": [
                "Rolling to grid.",
                "Clearing obstruction.",
                "Moving to extraction.",
            ],
            "attack": [
                "Marked for salvage.",
                "Reducing to feedstock.",
                "Demolition cycle active.",
            ],
            "spawn": [
                "Batch complete. Rolling out.",
                "Heavy tonnage dispatched.",
            ],
            "battle_start": [
                "Line active. Harvest everything.",
                "Foundry push live. Break the block.",
            ],
            "sector_captured": [
                "Depot claimed. Quota raised.",
                "Sector harvested. Yield online.",
            ],
            "sector_lost": [
                "Alert. Extraction site lost.",
                "Warning. Sector yield zero.",
            ],
            "cv_alert": [
                "Warning. Command chassis taking hits.",
                "Critical. Command core damaged.",
            ],
            "unit_lost": [
                "Hull lost. Flagged for reclaim.",
                "Chassis down. Salvage queued.",
            ],
            "victory": [
                "Sector cleared. Salvage cranes inbound.",
            ],
            "defeat": [
                "Quota failed. Production halted.",
            ],
        },
    },
    {
        "id": 2,
        "slug": "chimera",
        "cache_prefix": "v5_synth",
        "voice_id": "04qJGR6pzFTP4XocwtOb",  # NEON_ORDER_CHIMERA_V5 (DARK #2)
        "stability": 0.60,
        "similarity_boost": 0.85,
        "style": 0.10,
        "synth": "codec_ghost",
        "fx": {"drive": 2.1, "crush": 26.0, "metal": 22.0, "static": 12.0},
        "lines": {
            "select": [
                "Signal dark.",
                "Null node listening.",
                "Ghost channel open.",
            ],
            "move": [
                "Slipping perimeter.",
                "Vector off-grid.",
                "Crossing unobserved.",
            ],
            "attack": [
                "Initiating live trial.",
                "Target isolated. Severing.",
                "Spiking neural stress.",
            ],
            "spawn": [
                "Prototype uncloaked.",
                "Asset inserted behind line.",
            ],
            "battle_start": [
                "Going dark. Begin the trial.",
                "Radio silence lifted. Hunt.",
            ],
            "sector_captured": [
                "Crossroads dark. We own the net.",
                "Node hijacked. Grid ours.",
            ],
            "sector_lost": [
                "Warning. Signal compromised.",
                "Node exposed. Sector dropped.",
            ],
            "cv_alert": [
                "Critical. Command signature exposed.",
                "Alert. Command node compromised.",
            ],
            "unit_lost": [
                "Node severed. Erasing trace.",
                "Asset dark. Scrubbing telemetry.",
            ],
            "victory": [
                "Trial concluded. No witnesses.",
            ],
            "defeat": [
                "Black-box wiped. Going dark.",
            ],
        },
    },
]


def load_api_key() -> str:
    with open(ENV_PATH) as f:
        for line in f:
            s = line.strip()
            if s.startswith("ELEVENLABS_API_KEY="):
                return s.split("=", 1)[1].strip().strip('"').strip("'")
    raise RuntimeError("ELEVENLABS_API_KEY not found in .env")


def fetch_tts_clip(api_key: str, voice_id: str, text: str, stability: float, sim: float, style: float, out_mp3: Path):
    if out_mp3.exists() and out_mp3.stat().st_size > 1000:
        return "cached"
    url = f"https://api.elevenlabs.io/v1/text-to-speech/{voice_id}?output_format=mp3_44100_128"
    payload = json.dumps({
        "text": text,
        "model_id": "eleven_multilingual_v2",
        "voice_settings": {
            "stability": stability,
            "similarity_boost": sim,
            "style": style,
            "use_speaker_boost": True,
        },
    }).encode("utf-8")
    req = urllib.request.Request(
        url,
        data=payload,
        headers={
            "xi-api-key": api_key,
            "Content-Type": "application/json",
            "Accept": "audio/mpeg",
        },
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=30) as resp:
        data = resp.read()
    assert len(data) > 1000, f"Empty TTS response for {out_mp3.name}"
    out_mp3.write_bytes(data)
    return "fetched"


def decode_mp3_to_float44k(mp3_path: Path, pitch_cents: int = 0) -> np.ndarray:
    with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as tf:
        tmp_wav = Path(tf.name)
    try:
        if pitch_cents != 0:
            # Decode -> sox formant-friendly pitch drop for FERRUM-9 mainframe weight
            tmp_raw = Path(str(tmp_wav) + ".raw.wav")
            subprocess.run(
                ["ffmpeg", "-y", "-loglevel", "error", "-i", str(mp3_path), "-ac", "1", "-ar", "44100", "-c:a", "pcm_s16le", str(tmp_raw)],
                check=True,
            )
            subprocess.run(
                ["sox", str(tmp_raw), str(tmp_wav), "pitch", str(pitch_cents)],
                check=True,
            )
            tmp_raw.unlink(missing_ok=True)
        else:
            subprocess.run(
                ["ffmpeg", "-y", "-loglevel", "error", "-i", str(mp3_path), "-ac", "1", "-ar", "44100", "-c:a", "pcm_s16le", str(tmp_wav)],
                check=True,
            )
        sr, pcm = wavfile.read(str(tmp_wav))
        assert sr == 44100
        return pcm.astype(np.float64) / 32768.0
    finally:
        tmp_wav.unlink(missing_ok=True)


def trim_silence(x: np.ndarray, sr: int = 44100, thresh_db: float = -42.0) -> np.ndarray:
    th = 10.0 ** (thresh_db / 20.0)
    win = int(0.012 * sr)
    env = np.sqrt(np.convolve(x * x, np.ones(win) / win, mode="same") + 1e-12)
    idx = np.where(env > th)[0]
    if len(idx) == 0:
        return x
    pad_l = int(0.018 * sr)
    pad_r = int(0.055 * sr)
    i0 = max(0, int(idx[0]) - pad_l)
    i1 = min(len(x), int(idx[-1]) + pad_r)
    y = x[i0:i1].copy()
    # Gentle 6ms edge fades
    fn = min(int(0.006 * sr), len(y) // 4)
    if fn > 1:
        y[:fn] *= np.linspace(0.0, 1.0, fn)
        y[-fn:] *= np.linspace(1.0, 0.0, fn)
    return y


def bitcrush_and_sr_reduce(x: np.ndarray, bits: float, hold_step: int) -> np.ndarray:
    """Crisp digital quantization + zero-order sample-hold reduction."""
    n = len(x)
    if hold_step > 1:
        idx = (np.arange(n) // hold_step) * hold_step
        y = x[idx]
    else:
        y = x.copy()
    levels = 2.0 ** bits
    y = np.round(y * levels) / levels
    return y


def micro_comb(x: np.ndarray, delay_ms: float, wet: float, fb: float = 0.25, sr: int = 44100) -> np.ndarray:
    """Short cold metallic/synthetic delay line giving subtle non-human AI resonance."""
    d = max(1, int(round(delay_ms * 0.001 * sr)))
    buf = np.zeros(len(x), dtype=np.float64)
    for i in range(len(x)):
        prev = buf[i - d] if i >= d else 0.0
        buf[i] = x[i] + prev * fb
    return x * (1.0 - wet) + buf * wet


def envelope_follower(x: np.ndarray, sr: int = 44100, ms: float = 18.0) -> np.ndarray:
    win = max(1, int(ms * 0.001 * sr))
    return np.sqrt(np.convolve(x * x, np.ones(win) / win, mode="same") + 1e-12)


def make_preamble(slug: str, sr: int = 44100, rng: np.random.Generator = None) -> np.ndarray:
    """Short futuristic synthetic telemetry handshake (NOT a walkie-talkie beep!)."""
    if slug == "aegis":
        # Sleek 28ms twin-harmonic crystalline neural-link chirp + 14ms breath
        n1 = int(0.013 * sr)
        n2 = int(0.015 * sr)
        gap = int(0.014 * sr)
        t1 = np.arange(n1) / sr
        t2 = np.arange(n2) / sr
        e1 = np.sin(np.pi * np.arange(n1) / n1)
        e2 = np.sin(np.pi * np.arange(n2) / n2)
        c1 = (np.sin(2 * np.pi * 2150 * t1) + 0.35 * np.sin(2 * np.pi * 4300 * t1)) * e1 * 0.13
        c2 = (np.sin(2 * np.pi * 2880 * t2) + 0.30 * np.sin(2 * np.pi * 5760 * t2)) * e2 * 0.15
        return np.concatenate([c1, c2, np.zeros(gap)])
    elif slug == "ferrum":
        # Heavy 34ms mainframe relay thump + brief bit-crushed static snap
        n = int(0.034 * sr)
        gap = int(0.016 * sr)
        t = np.arange(n) / sr
        thump = np.sin(2 * np.pi * (155.0 * np.exp(-t * 28.0) + 68.0) * t) * np.exp(-t * 75.0) * 0.24
        click = bitcrush_and_sr_reduce(rng.standard_normal(n), 5.0, 5) * np.exp(-t * 110.0) * 0.16
        return np.concatenate([thump + click, np.zeros(gap)])
    else:
        # CHIMERA: 26ms dark encrypted FSK micro-chirp + crisp static flick
        n = int(0.026 * sr)
        gap = int(0.014 * sr)
        t = np.arange(n) / sr
        f = np.where(t < 0.008, 1680.0, np.where(t < 0.017, 2380.0, 1290.0))
        ph = 2 * np.pi * np.cumsum(f) / sr
        env = np.sin(np.pi * np.arange(n) / n)
        chirp = np.sin(ph) * env * 0.12
        flick = bitcrush_and_sr_reduce(rng.standard_normal(n), 4.5, 4) * np.exp(-t * 95.0) * 0.13
        return np.concatenate([chirp + flick, np.zeros(gap)])


def make_tail_click(slug: str, sr: int = 44100, rng: np.random.Generator = None) -> np.ndarray:
    """Clean short synthetic channel-close static tick."""
    n = int(0.024 * sr)
    t = np.arange(n) / sr
    if slug == "aegis":
        sig = np.sin(2 * np.pi * 1720 * t) * np.exp(-t * 140.0) * 0.09
    elif slug == "ferrum":
        sig = (bitcrush_and_sr_reduce(rng.standard_normal(n), 5.0, 6) * 0.11 + np.sin(2 * np.pi * 110 * t) * 0.14) * np.exp(-t * 110.0)
    else:
        sig = bitcrush_and_sr_reduce(rng.standard_normal(n), 4.5, 5) * np.exp(-t * 85.0) * 0.12
    return sig


def metallic_comb_stack(x: np.ndarray, delays_ms, fb: float, sr: int = 44100) -> np.ndarray:
    """Fast C-accelerated parallel tight metallic comb resonator (cold hollow machine housing!)."""
    acc = np.zeros_like(x)
    for dms in delays_ms:
        d = max(1, int(round(dms * 0.001 * sr)))
        a = np.zeros(d + 1, dtype=np.float64)
        a[0] = 1.0
        a[d] = -fb
        acc += lfilter([1.0], a, x)
    return acc / max(1, len(delays_ms))


def channel_vocode_robot(x: np.ndarray, carrier_freqs, noise_mix: float = 0.24, sr: int = 44100) -> np.ndarray:
    """
    12-band synthetic saw/pulse robotic vocoder: strips ALL human pitch warmth and
    resynthesizes every syllable onto a cold, rigid, multi-oscillator machine carrier
    while keeping consonants razor-sharp and intelligible!
    """
    n = len(x)
    t = np.arange(n, dtype=np.float64) / sr
    car = np.zeros(n, dtype=np.float64)
    for idx_f, f0 in enumerate(carrier_freqs):
        ph = (t * f0) % 1.0
        saw = 2.0 * ph - 1.0
        # Narrow harmonic pulse on every other oscillator for razor synthetic bite
        wave = saw if (idx_f % 2 == 0) else np.where(ph < 0.28, 1.0, -0.45)
        car += wave / len(carrier_freqs)
    rng_c = np.random.default_rng(0x5A17)
    car = car * (1.0 - noise_mix) + rng_c.standard_normal(n) * noise_mix

    # 12 logarithmically spaced speech formant bands (140 Hz .. 8800 Hz)
    edges = [140, 230, 360, 540, 800, 1180, 1700, 2400, 3400, 4700, 6500, 8800]
    win = max(1, int(0.006 * sr))
    kernel = np.ones(win) / win
    out = np.zeros(n, dtype=np.float64)
    for lo, hi in zip(edges[:-1], edges[1:]):
        sos = butter(2, [lo, hi], btype="bandpass", fs=sr, output="sos")
        mod_band = sosfilt(sos, x)
        env = np.sqrt(np.convolve(mod_band * mod_band, kernel, mode="same") + 1e-12)
        car_band = sosfilt(sos, car)
        out += car_band * env * 3.2
    return out


def asymmetric_grit_distort(x: np.ndarray, drive: float, bias: float) -> np.ndarray:
    """Asymmetric diode/tube cybernetic overdrive — rich dark even+odd harmonic grit without cheesy robot buzz."""
    y = np.tanh(x * drive + bias) - np.tanh(bias)
    return y / max(1.0, drive * 0.55)


def make_crackle_dust(n: int, gate: np.ndarray, rng: np.random.Generator, density: float, sr: int = 44100) -> np.ndarray:
    """Organic speech-keyed micro-static & digital crackle dust (rides on consonants/growls, silent in pauses)."""
    raw = rng.standard_normal(n)
    # Sparse sharp micro-pops + fine digital sand
    spikes = (rng.random(n) < density).astype(np.float64) * rng.standard_normal(n) * 3.8
    dust = bitcrush_and_sr_reduce(raw * 0.45 + spikes * 0.55, bits=4.2, hold_step=4)
    bp = butter(2, [1200, 8800], btype="bandpass", fs=sr, output="sos")
    return sosfilt(bp, dust) * gate


def biquad_bandpass_webaudio(x: np.ndarray, fc: float, q: float, sr: int = 44100) -> np.ndarray:
    """Exact RBJ / W3C Web Audio BiquadFilterNode(type='bandpass') match."""
    w0 = 2.0 * np.pi * fc / sr
    alpha = np.sin(w0) / (2.0 * q)
    cos_w0 = np.cos(w0)
    b = np.array([alpha, 0.0, -alpha], dtype=np.float64)
    a = np.array([1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha], dtype=np.float64)
    return lfilter(b / a[0], a / a[0], x)


def feedback_delay_webaudio(x: np.ndarray, delay_s: float, fb: float, sr: int = 44100) -> np.ndarray:
    """Exact Web Audio DelayNode feedback comb: y[n] = x[n - d] + fb * y[n - d]."""
    d = max(1, int(round(delay_s * sr)))
    b = np.zeros(d + 1, dtype=np.float64)
    b[d] = 1.0
    a = np.zeros(d + 1, dtype=np.float64)
    a[0] = 1.0
    a[d] = -fb
    return lfilter(b, a, x)


def process_ai_voice(dry: np.ndarray, slug: str, synth_mode: str, fx: dict, seed: int) -> np.ndarray:
    """
    1-to-1 Python replica of the Cyborg Voice Swiper v3 pipeline:
      0. AAA Voice Synth Engine (`neural_ssb`, `cabal`, `codec_ghost`, etc.) via `voice_synth.py`
      1. Asymmetric diode grit waveshaper (drive, bias) -> 0.65 mix
      2. Selective upper-mid digital bit-crush (RBJ bandpass + bit quantizer) -> (crush/100)*0.75 mix
      3. Tight metallic micro-comb throat delay (2.2 / 3.4 / 2.9 ms, fb=0.38) -> (metal/100)*0.62 mix
      4. Filtered digital static grain bed (impulse-spiked noise -> 3800Hz BP Q=0.9) -> (static/100)*0.055 mix
    """
    sr = 44100
    rng = np.random.default_rng(seed)

    x = trim_silence(dry, sr)
    # Stage 0: Apply faction AAA Voice Synth Engine BEFORE live texture FX (exact Swiper v3 order!)
    x = apply_synth_engine(x, mode=synth_mode, faction=slug, sr=sr)
    # Match natural ElevenLabs preview RMS (~0.19) so waveshaper drive & bit-crush thresholds match Swiper 1:1
    rms0 = np.sqrt(np.mean(x * x) + 1e-12)
    x = x * (0.19 / rms0)
    n = len(x)
    env = envelope_follower(x, sr, 15.0)
    gate = np.clip((env - 0.008) / 0.032, 0.0, 1.0)

    drive = float(fx["drive"])
    crush = float(fx["crush"])
    metal = float(fx["metal"])
    static_amt = float(fx["static"])

    # 1. Asymmetric diode grit (exact makeDriveCurve match)
    bias = -0.10 if slug == "chimera" else 0.12
    tb = np.tanh(bias)
    y_drive = (np.tanh(np.clip(x, -1.0, 1.0) * drive + bias) - tb) / max(1.0, drive * 0.52)
    y = y_drive * 0.65

    # 2. Selective upper-mid digital bit-crush grain (exact makeBitcrushCurve + RBJ BP match)
    if crush > 0.0:
        bp_fc = 2200.0 if slug == "ferrum" else 3200.0
        u = biquad_bandpass_webaudio(x, bp_fc, 0.7, sr)
        bits = max(3.2, 7.2 - (crush / 100.0) * 3.2)
        lv = 2.0 ** bits
        u_crush = np.round(np.clip(u, -1.0, 1.0) * lv) / lv
        y = y + u_crush * ((crush / 100.0) * 0.75)

    # 3. Tight metallic micro-comb throat edge (exact DelayNode 2.2 / 3.4 / 2.9 ms, fb=0.38)
    if metal > 0.0:
        dly_s = 0.0022 if slug == "aegis" else (0.0034 if slug == "ferrum" else 0.0029)
        y_metal = feedback_delay_webaudio(x, dly_s, 0.38, sr)
        y = y + y_metal * ((metal / 100.0) * 0.62)

    # 4. Filtered digital static grain bed (exact impulse noise + 3800Hz Q=0.9 BP, smooth edge-gated)
    if static_amt > 0.0:
        raw_n = np.where(
            rng.random(n) < 0.015,
            (rng.random(n) * 2.0 - 1.0) * 2.4,
            (rng.random(n) * 2.0 - 1.0) * 0.45,
        )
        n_bp = biquad_bandpass_webaudio(raw_n, 3800.0, 0.9, sr)
        # Keep continuous grit bed across speech while fading cleanly at clip edges
        bed_env = 0.30 + 0.70 * gate
        fn = min(int(0.012 * sr), n // 4)
        if fn > 1:
            bed_env[:fn] *= np.linspace(0.0, 1.0, fn)
            bed_env[-fn:] *= np.linspace(1.0, 0.0, fn)
        y = y + n_bp * bed_env * ((static_amt / 100.0) * 0.055)

    # Gentle sub-80Hz rumble cleanup + subtle 2.8kHz speech-intelligibility boost (cuts through gunfire!)
    hp_sos = butter(2, 80.0, btype="highpass", fs=sr, output="sos")
    y = sosfilt(hp_sos, y)
    clarity_sos = butter(2, [1700.0, 5400.0], btype="bandpass", fs=sr, output="sos")
    clarity_amt = 0.20 if slug == "aegis" else (0.42 if slug == "ferrum" else 0.46)
    y = y + sosfilt(clarity_sos, y) * clarity_amt

    pre = make_preamble(slug, sr, rng)
    tail = make_tail_click(slug, sr, rng)
    full = np.concatenate([pre, y, tail])

    active = full[np.abs(full) > 0.015]
    rms = np.sqrt(np.mean(active * active) + 1e-12) if len(active) > 100 else np.sqrt(np.mean(full * full) + 1e-12)
    # Match perceived speech loudness cleanly across all 3 factions (-13.6 dBFS active RMS)
    target_db = -13.8 if slug == "aegis" else -13.2
    target_rms = 10.0 ** (target_db / 20.0)
    full = full * (target_rms / rms)
    full = 0.88 * np.tanh(full / 0.88)
    return full.astype(np.float32)


def encode_22k_ogg(pcm44: np.ndarray, out_ogg: Path):
    with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as tf:
        tmp_wav = Path(tf.name)
    try:
        wavfile.write(str(tmp_wav), 44100, np.clip(pcm44 * 32767.0, -32767, 32767).astype(np.int16))
        # High-precision resample 44.1k -> 22.05k mono + crisp Ogg Vorbis (-q 3.5 ~ 42 kbps!)
        subprocess.run(
            [
                "ffmpeg", "-y", "-loglevel", "error",
                "-i", str(tmp_wav),
                "-af", "aresample=22050:resampler=soxr:precision=28",
                "-ac", "1",
                "-c:a", "libvorbis", "-q:a", "3.5",
                str(out_ogg),
            ],
            check=True,
        )
    finally:
        tmp_wav.unlink(missing_ok=True)


def main():
    api_key = load_api_key()

    # 1. Fetch all 63 raw ElevenLabs lines (parallel 4 workers, cached on disk!)
    jobs = []
    for fac in FACTION_CFG:
        for cat_idx, cat in enumerate(CATEGORIES):
            for vi, text in enumerate(fac["lines"][cat]):
                stem = f"{fac['cache_prefix']}_{fac['slug']}_{cat}_v{vi}"
                raw_mp3 = RAW_CACHE / f"{stem}.mp3"
                jobs.append((fac, cat_idx, cat, vi, text, stem, raw_mp3))

    total_chars = sum(len(j[4]) for j in jobs)
    print(f"=== Fetching/Caching {len(jobs)} ElevenLabs AI Voice Lines ({total_chars} total chars) ===")

    def do_fetch(job):
        fac, cat_idx, cat, vi, text, stem, raw_mp3 = job
        status = fetch_tts_clip(api_key, fac["voice_id"], text, fac["stability"], fac["similarity_boost"], fac["style"], raw_mp3)
        return stem, status

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as ex:
        futs = [ex.submit(do_fetch, j) for j in jobs]
        fetched = cached = 0
        for f in concurrent.futures.as_completed(futs):
            stem, st = f.result()
            if st == "fetched":
                fetched += 1
            else:
                cached += 1
    print(f"  TTS ready: {fetched} newly fetched, {cached} from cache.")

    # 2. Apply faction-specific cyberpunk AI DSP (bit-crush + keyed static + synthetic telemetry) & encode Ogg Vorbis
    print("=== Applying Cyberpunk AI DSP & Encoding 22.05 kHz Mono Ogg Vorbis ===")
    # Table: slots[faction_id][cat_idx] = list of ogg bytes
    slots = [[[] for _ in range(len(CATEGORIES))] for _ in range(len(FACTION_CFG))]
    audition_segs = []
    sr = 44100

    for j_idx, (fac, cat_idx, cat, vi, text, stem, raw_mp3) in enumerate(jobs):
        # Exact Swiper v3 chain: raw ElevenLabs voice -> AAA Synth Engine -> Live Texture FX!
        dry = decode_mp3_to_float44k(raw_mp3, pitch_cents=0)
        proc = process_ai_voice(dry, fac["slug"], fac["synth"], fac["fx"], seed=0x9001 + j_idx * 97)

        out_ogg = PROC_DIR / f"{stem}.ogg"
        encode_22k_ogg(proc, out_ogg)
        ogg_bytes = out_ogg.read_bytes()
        slots[fac["id"]][cat_idx].append(ogg_bytes)

        # Include key showcase clips in audition reel (v0 of select/move/attack/sector_captured/cv_alert/victory)
        if vi == 0 and cat in ("select", "move", "attack", "sector_captured", "cv_alert", "victory"):
            audition_segs.append(proc)
            audition_segs.append(np.zeros(int(0.45 * sr), dtype=np.float32))

    # 3. Pack binary `assets/voice_pack.novx`:
    #    Header:
    #      magic[4] = b"NOVX"
    #      version: u16 = 1
    #      sample_rate: u32 = 22050
    #      num_factions: u16 = 3
    #      num_categories: u16 = 10
    #      total_clips: u16 = 63
    #    Slot Directory (num_factions * num_categories entries):
    #      first_clip_idx: u16, variant_count: u16
    #    Clip Table (total_clips entries):
    #      offset: u32 (relative to start of data blob), length: u32
    #    Data Blob: concatenated raw Ogg Vorbis streams
    num_facs = len(FACTION_CFG)
    num_cats = len(CATEGORIES)
    slot_entries = []
    clip_blobs = []
    for f_id in range(num_facs):
        for c_id in range(num_cats):
            first = len(clip_blobs)
            vars_list = slots[f_id][c_id]
            slot_entries.append((first, len(vars_list)))
            clip_blobs.extend(vars_list)

    header = struct.pack("<4sHIHHH", b"NOVX", 1, 22050, num_facs, num_cats, len(clip_blobs))
    slot_dir = b"".join(struct.pack("<HH", first, cnt) for first, cnt in slot_entries)
    offsets = []
    cur = 0
    for blob in clip_blobs:
        offsets.append((cur, len(blob)))
        cur += len(blob)
    clip_table = b"".join(struct.pack("<II", off, ln) for off, ln in offsets)
    data_blob = b"".join(clip_blobs)

    OUT_PACK.write_bytes(header + slot_dir + clip_table + data_blob)
    kb = OUT_PACK.stat().st_size / 1024.0
    print(f"=== Packed {len(clip_blobs)} AI Voice Clips -> {OUT_PACK} ({kb:.1f} KB) ===")

    # 4. Write audition WAV + spectrogram PNG for QA!
    aud_wav = QA_DIR / "audition_ai_voices.wav"
    aud_spec = QA_DIR / "audition_ai_voices_spec.png"
    aud_pcm = np.concatenate(audition_segs)
    wavfile.write(str(aud_wav), sr, np.clip(aud_pcm * 32767.0, -32767, 32767).astype(np.int16))
    subprocess.run(
        ["sox", str(aud_wav), "-n", "spectrogram", "-x", "1400", "-y", "380", "-z", "85",
         "-t", "NEON ORDER AI Voice Telemetry — AEGIS | FERRUM-9 | CHIMERA", "-o", str(aud_spec)],
        check=True,
    )
    print(f"=== QA Audition Reel: {aud_wav} ({len(aud_pcm)/sr:.1f}s) | Spec: {aud_spec} ===")
    print("AI_VOICE_PACK_READY")


if __name__ == "__main__":
    main()
