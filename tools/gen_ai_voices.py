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
import tempfile
import urllib.request
from pathlib import Path

import numpy as np
from scipy.io import wavfile
from scipy.signal import butter, sosfilt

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
        "voice_id": "Xb7hH8MSUJpSbSDYk0k2",  # Alice — crisp clinical British female
        "stability": 0.78,
        "similarity_boost": 0.86,
        "style": 0.08,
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
        "voice_id": "nPczCjzI2devNBz1zQrb",  # Brian — deep resonant industrial mainframe baritone
        "stability": 0.80,
        "similarity_boost": 0.84,
        "style": 0.12,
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
        "voice_id": "SAz9YHcvj6GT2YYXdXww",  # River — cool detached neutral black-ops telemetry
        "stability": 0.72,
        "similarity_boost": 0.82,
        "style": 0.06,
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


def process_ai_voice(dry: np.ndarray, slug: str, seed: int) -> np.ndarray:
    """
    Full-bodied, futuristic cyberpunk AI voice DSP — NOT thin walkie-talkie radio!
    Combines crisp speech clarity with subtle digital bit-crushing, sample-rate
    shimmer, keyed static texture, and cold metallic neural-bus doubling.
    """
    sr = 44100
    rng = np.random.default_rng(seed)

    x = trim_silence(dry, sr)
    # Normalize dry input RMS to -16 dBFS so every clip hits the DSP identically
    rms0 = np.sqrt(np.mean(x * x) + 1e-12)
    x = x * (0.16 / rms0)
    env = envelope_follower(x, sr, 20.0)
    gate = np.clip((env - 0.012) / 0.045, 0.0, 1.0)

    if slug == "aegis":
        # Clean wide bandwidth (120 Hz .. 9.6 kHz) — icy, surgical, synthetic clarity
        bp = butter(2, [120, 9600], btype="bandpass", fs=sr, output="sos")
        core = sosfilt(bp, x)
        # Subtle crystalline bit-crush & 14.7 kHz sample-hold on upper mids/highs
        hi_hp = butter(2, 1150, btype="highpass", fs=sr, output="sos")
        crushed_hi = bitcrush_and_sr_reduce(sosfilt(hi_hp, core), bits=7.2, hold_step=3)
        # Cold 11.2ms metallic synthetic comb resonance (Overwatch/neural-bus sheen)
        cold = micro_comb(core, delay_ms=11.2, wet=0.14, fb=0.22, sr=sr)
        # Whisper-quiet gated digital telemetry static bed (-34 dB under voice)
        st_hp = butter(2, [1800, 8800], btype="bandpass", fs=sr, output="sos")
        static = sosfilt(st_hp, bitcrush_and_sr_reduce(rng.standard_normal(len(x)), 5.5, 3)) * gate * 0.018
        y = cold * 0.88 + crushed_hi * 0.24 + static
        # Crisp articulation presence
        y = np.tanh(y * 1.25) / 1.18

    elif slug == "ferrum":
        # Massive heavy mainframe core (85 Hz .. 7.8 kHz) — deep resonant chest + gritty digital crunch
        bp = butter(2, [85, 7800], btype="bandpass", fs=sr, output="sos")
        core = sosfilt(bp, x)
        # Gritty 6.5-bit digital crush + 11.0 kHz sample-hold blended cleanly over voice
        mid_bp = butter(2, [480, 7200], btype="bandpass", fs=sr, output="sos")
        crushed = bitcrush_and_sr_reduce(sosfilt(mid_bp, core), bits=6.4, hold_step=4)
        # Heavy metallic mainframe chassis resonance (7.6ms comb)
        chassis = micro_comb(core, delay_ms=7.6, wet=0.18, fb=0.28, sr=sr)
        # Gated analog-digital static grit & subtle 50Hz power-bus hum keyed to speech
        t = np.arange(len(x)) / sr
        hum = (0.6 * np.sin(2 * np.pi * 50.0 * t) + 0.4 * np.sin(2 * np.pi * 100.0 * t)) * gate * 0.018
        st_bp = butter(2, [900, 6800], btype="bandpass", fs=sr, output="sos")
        static = sosfilt(st_bp, bitcrush_and_sr_reduce(rng.standard_normal(len(x)), 5.0, 4)) * gate * 0.030
        y = chassis * 0.84 + crushed * 0.28 + static + hum
        y = np.tanh(y * 1.55) / 1.32

    else:
        # CHIMERA: Dark stealth neural-net — ghostly bit-crushed shimmer + subtle packet static glitches
        bp = butter(2, [145, 8900], btype="bandpass", fs=sr, output="sos")
        core = sosfilt(bp, x)
        # Haunted bit-crushed + 11 kHz sample-hold + subtle 31 Hz ring-mod shimmer on upper band (>1.3 kHz)
        t = np.arange(len(x)) / sr
        hi_hp = butter(2, 1300, btype="highpass", fs=sr, output="sos")
        hi = sosfilt(hi_hp, core)
        crushed = bitcrush_and_sr_reduce(hi, bits=6.6, hold_step=4)
        shimmer = hi * (0.65 + 0.35 * np.sin(2 * np.pi * 31.0 * t))
        ghost = micro_comb(core, delay_ms=14.8, wet=0.15, fb=0.24, sr=sr)
        # Gated static mist + 2 subtle 16ms digital packet micro-crackles
        st_bp = butter(2, [1400, 8400], btype="bandpass", fs=sr, output="sos")
        static = sosfilt(st_bp, bitcrush_and_sr_reduce(rng.standard_normal(len(x)), 4.8, 4)) * gate * 0.026
        y = ghost * 0.82 + crushed * 0.24 + shimmer * 0.14 + static
        # Inject 2 crisp micro-glitch packet ticks on active speech without obscuring words
        active_idx = np.where(gate > 0.45)[0]
        if len(active_idx) > int(0.35 * sr):
            for frac in (0.30, 0.72):
                p = int(active_idx[int(frac * (len(active_idx) - 1))])
                glen = int(0.016 * sr)
                if p + glen < len(y):
                    # Brief sample-hold freeze/stutter burst + quiet static tick
                    y[p:p + glen] = bitcrush_and_sr_reduce(y[p:p + glen], 4.5, 9) * 0.85
        y = np.tanh(y * 1.32) / 1.22

    # Assemble [preamble] + [processed AI voice] + [short tail click]
    pre = make_preamble(slug, sr, rng)
    tail = make_tail_click(slug, sr, rng)
    full = np.concatenate([pre, y, tail])

    # Gentle speech-bus dynamic leveling + true-peak cap (-14.8 dBFS active RMS, peak <= 0.84)
    active = full[np.abs(full) > 0.015]
    rms = np.sqrt(np.mean(active * active) + 1e-12) if len(active) > 100 else np.sqrt(np.mean(full * full) + 1e-12)
    target_rms = 10.0 ** (-14.8 / 20.0)
    full = full * (target_rms / rms)
    # Soft peak safety ceiling at 0.84 (-1.5 dBFS)
    full = 0.84 * np.tanh(full / 0.84)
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
                stem = f"{fac['slug']}_{cat}_v{vi}"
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
        pitch_cents = -140 if fac["slug"] == "ferrum" else 0
        dry = decode_mp3_to_float44k(raw_mp3, pitch_cents=pitch_cents)
        proc = process_ai_voice(dry, fac["slug"], seed=0x9001 + j_idx * 97)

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
