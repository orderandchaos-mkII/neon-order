#!/usr/bin/env python3
"""
NEON ORDER — Deduplicated Binary 3D Unit & Death Packager (`assets/unit_pack_3d.no3d`)

Packs all baked `assets/baked_3d/*/body.webp`, `turret.webp`, and
`assets/baked_3d/deaths/*/sheet.webp` into a single SHA-256 deduplicated `NO3D` v1
binary pack readable on BOTH Native Desktop and Browser WASM!

All shared vehicle hulls & walker leg sheets (53+ reused chassis) are stored ONCE
in the WebP blob table, keeping the full 137-unit + 11-death-set HD roster compact!

Usage:
  python3 tools/pack_unit_atlas.py
"""

import hashlib
import json
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BAKED_DIR = ROOT / "assets" / "baked_3d"
DEATHS_DIR = BAKED_DIR / "deaths"
OUT_PACK = ROOT / "assets" / "unit_pack_3d.no3d"

CORPSE_SLOTS = [
    ("corpse_aegis_trooper",   0),
    ("corpse_aegis_recon",     1),
    ("corpse_ferrum_trooper",  2),
    ("corpse_ferrum_exo",      3),
    ("corpse_chimera_stalker", 4),
    ("corpse_chimera_chitin",  5),
]

MECH_WRECK_SLOTS = [
    ("mech_aegis_strider",  0),
    ("mech_aegis_quad",     1),
    ("mech_ferrum_goliath", 4),
    ("mech_chimera_gorgon", 6),
    ("mech_chimera_gorgon", 7),
    ("mech_chimera_spider", 8),
]


def main():
    blobs: list[bytes] = []
    blob_by_sha: dict[str, int] = {}
    raw_bytes_total = 0

    def add_blob(path: Path) -> int:
        nonlocal raw_bytes_total
        data = path.read_bytes()
        raw_bytes_total += len(data)
        h = hashlib.sha256(data).hexdigest()
        if h in blob_by_sha:
            return blob_by_sha[h]
        idx = len(blobs)
        blobs.append(data)
        blob_by_sha[h] = idx
        return idx

    units = []
    if BAKED_DIR.is_dir():
        for d in sorted(BAKED_DIR.iterdir()):
            if not d.is_dir() or d.name == "deaths":
                continue
            mp = d / "meta.json"
            bp = d / "body.webp"
            if not mp.exists() or not bp.exists():
                continue
            m = json.loads(mp.read_text())
            uid = m.get("unit_id")
            if uid is None:
                continue
            fw = int(m["frame_w"])
            fh = int(m["frame_h"])
            facings = int(m["facings"])
            anims = int(m["anim_frames"])
            ax = int(m["anchor_x"])
            ay = int(m["anchor_y"])
            rscale = float(m["render_scale"])
            wspan = float(m.get("world_span", 0.0))
            legs_h = float(m.get("legs_h", 0.0))
            pelvis_scale = (fh / wspan) * legs_h if (wspan > 0.01 and legs_h > 0.01) else 0.0
            body_blob = add_blob(bp)
            tp = d / "turret.webp"
            tur_blob = add_blob(tp) if (m.get("has_turret") and tp.exists()) else 0xFFFFFFFF
            units.append((int(uid), fw, fh, facings, anims, ax, ay, rscale, pelvis_scale, body_blob, tur_blob))

    units.sort(key=lambda x: x[0])

    corpses = []
    for name, slot in CORPSE_SLOTS:
        d = DEATHS_DIR / name
        mp, sp = d / "meta.json", d / "sheet.webp"
        if mp.exists() and sp.exists():
            m = json.loads(mp.read_text())
            corpses.append((slot, int(m["frame_w"]), int(m["frame_h"]), int(m["facings"]),
                            int(m["anchor_x"]), int(m["anchor_y"]), add_blob(sp)))

    mech_wrecks = []
    for name, slot in MECH_WRECK_SLOTS:
        d = DEATHS_DIR / name
        mp, sp = d / "meta.json", d / "sheet.webp"
        if mp.exists() and sp.exists():
            m = json.loads(mp.read_text())
            mech_wrecks.append((slot, int(m["frame_w"]), int(m["frame_h"]), int(m["facings"]),
                                int(m["anchor_x"]), int(m["anchor_y"]), add_blob(sp)))

    buf = bytearray()
    buf += b"NO3D"
    buf += struct.pack("<IIIII", 1, len(blobs), len(units), len(corpses), len(mech_wrecks))
    for b in blobs:
        buf += struct.pack("<I", len(b))
        buf += b
    for u in units:
        buf += struct.pack("<HHHHHhhffII", *u)
    for c in corpses:
        buf += struct.pack("<HHHHhhI", *c)
    for mw in mech_wrecks:
        buf += struct.pack("<HHHHhhI", *mw)

    OUT_PACK.write_bytes(buf)
    dedup_mb = len(buf) / (1024 * 1024)
    raw_mb = raw_bytes_total / (1024 * 1024)
    print(f"[NO3D PACK] {OUT_PACK}: {len(units)} units, {len(corpses)} corpses, {len(mech_wrecks)} mech wrecks | "
          f"{len(blobs)} unique WebP blobs | {dedup_mb:.2f} MB (saved {raw_mb - dedup_mb:.2f} MB via hull/leg dedup!)")


if __name__ == "__main__":
    main()
