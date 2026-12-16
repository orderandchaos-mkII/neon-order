#!/usr/bin/env python3
"""
NEON ORDER — Smart Dependency-Ordered Modular Batch Baker

Reads `tools/kit_recipes.json` (137 units), orders base-chassis anchors BEFORE
`reuse_body_from` variants, checks that every referenced .glb is a complete
binary glTF file (`glTF` magic header), skips already-baked units (unless
`--force`), and bakes all ready units cleanly in `synth_noir`!

Usage:
  python3 tools/bake_ready_units.py                 # bake all ready unbaked units
  python3 tools/bake_ready_units.py --dry-run       # report ready/baked/missing counts
  python3 tools/bake_ready_units.py --only aegis    # filter by key substring
"""

import argparse
import json
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RECIPES_PATH = ROOT / "tools" / "kit_recipes.json"
PART_KEYS = ("body", "weapon", "offhand", "backpack", "hull", "turret", "deck", "dorsal", "legs", "torso", "pod_l", "pod_r", "airframe")


def is_valid_glb(p: Path) -> bool:
    if not p.exists() or p.stat().st_size < 4096:
        return False
    try:
        return p.read_bytes()[:4] == b"glTF"
    except OSError:
        return False


def unit_glbs(cfg: dict) -> list[Path]:
    out = []
    for k in PART_KEYS:
        v = cfg.get(k)
        if isinstance(v, dict) and "glb" in v:
            out.append(ROOT / v["glb"])
    return out


def is_already_baked(uid: str, cfg: dict) -> bool:
    out_dir = ROOT / cfg.get("out_dir", f"assets/baked_3d/{uid}")
    if not (out_dir / "body.webp").exists() or not (out_dir / "meta.json").exists():
        return False
    needs_turret = cfg["mode"] == "walker" or (cfg["mode"] == "tank" and bool(cfg.get("turret")))
    if needs_turret and not (out_dir / "turret.webp").exists():
        return False
    return True


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default="", help="Substring filter on unit key")
    ap.add_argument("--samples", type=int, default=14)
    ap.add_argument("--supersample", type=int, default=2)
    ap.add_argument("--style", default="synth_noir")
    ap.add_argument("--force", action="store_true")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    recipes = json.loads(RECIPES_PATH.read_text())

    # Sort base-chassis anchors (no reuse_body_from) FIRST, then vehicles/air (fast 1-frame) before animated infantry/walkers!
    def sort_key(item):
        k, cfg = item
        is_reuse = 1 if cfg.get("reuse_body_from") else 0
        mode_ord = {"tank": 0, "aircraft": 1, "infantry": 2, "walker": 3}.get(cfg["mode"], 4)
        return (is_reuse, mode_ord, cfg["unit_id"])

    ordered = sorted(recipes.items(), key=sort_key)

    baked, ready, waiting = [], [], []
    for uid, cfg in ordered:
        if args.only and args.only.lower() not in uid.lower():
            continue
        if is_already_baked(uid, cfg) and not args.force:
            baked.append(uid)
            continue
        missing = [p.name for p in unit_glbs(cfg) if not is_valid_glb(p)]
        if missing:
            waiting.append((uid, missing))
            continue
        ready.append((uid, cfg))

    print(f"[BATCH-BAKER] Already baked: {len(baked)} | Ready to bake now: {len(ready)} | Waiting on GLBs: {len(waiting)}")
    if args.dry_run:
        for uid, cfg in ready:
            ru = f" (reuse {Path(cfg['reuse_body_from']).name})" if cfg.get("reuse_body_from") else ""
            print(f"  [READY] {cfg['unit_id']:3d} {uid:24s} mode={cfg['mode']:8s}{ru}")
        return

    t_all = time.time()
    done = 0
    for idx, (uid, cfg) in enumerate(ready, 1):
        # Verify reuse parent was baked first
        rf = cfg.get("reuse_body_from")
        if rf and not (ROOT / rf / "body.webp").exists():
            print(f"  [SKIP] {uid} waiting for base chassis {rf}")
            continue
        print(f"\n[{idx}/{len(ready)}] === Baking {uid} (id={cfg['unit_id']}, mode={cfg['mode']}) ===", flush=True)
        t0 = time.time()
        cmd = [
            "blender", "--background", "--python", str(ROOT / "tools" / "bake_iso_sprites.py"), "--",
            "--recipe", str(RECIPES_PATH), "--unit", uid,
            "--samples", str(args.samples), "--supersample", str(args.supersample), "--style", args.style,
        ]
        res = subprocess.run(cmd, capture_output=True, text=True)
        for line in (res.stdout + "\n" + res.stderr).splitlines():
            if any(tok in line for tok in ("[BAKED]", "[REUSE-HULL]", "[QUAD-RIG]", "[WALKER-RIG]", "[AUTO-PIVOT", "Traceback", "Error:")):
                print(" ", line, flush=True)
        if res.returncode != 0:
            print(f"  [FAIL] {uid} exited with code {res.returncode}", file=sys.stderr, flush=True)
            continue
        done += 1
        print(f"  [DONE {done}/{len(ready)}] {uid} in {time.time()-t0:.1f}s (total elapsed {(time.time()-t_all)/60:.1f}m)", flush=True)

    print(f"\n[BATCH-BAKER COMPLETE] Baked {done}/{len(ready)} units in {(time.time()-t_all)/60:.1f}m!")


if __name__ == "__main__":
    main()
