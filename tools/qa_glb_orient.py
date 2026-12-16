#!/usr/bin/env python3
"""
NEON ORDER — Rapid 3D GLB Orientation QA Sheet Generator

Renders every untested modular `.glb` at its exact configured `yaw_offset_deg`
from `tools/kit_recipes.json` on a dark floor with a bright RED `+X (SE FORWARD)`
direction arrow, then stitches a labeled contact sheet via ImageMagick `montage`.

Usage:
  blender --background --python tools/qa_glb_orient.py -- --out /path/to/qa.jpg
"""

import argparse
import json
import math
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import bpy
from mathutils import Euler, Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bake_iso_sprites as B

ROOT = Path(__file__).resolve().parent.parent


def add_forward_arrow():
    """Place a bright glowing RED floor arrow along +X (SE forward) so orientation errors pop instantly."""
    mat = bpy.data.materials.new("ForwardArrowRed")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    em = nt.nodes.new("ShaderNodeEmission")
    em.inputs["Color"].default_value = (1.0, 0.12, 0.08, 1.0)
    em.inputs["Strength"].default_value = 4.0
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    nt.links.new(em.outputs["Emission"], out.inputs["Surface"])

    # Shaft along +X from x=-0.85 to x=+0.85 on Z=0.015
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.0, 0.0, 0.015))
    shaft = bpy.context.active_object
    shaft.name = "QA_ArrowShaft"
    shaft.scale = (1.65, 0.07, 0.02)
    shaft.data.materials.append(mat)

    # Arrowhead cone pointing strictly +X at x=+0.95
    bpy.ops.mesh.primitive_cone_add(vertices=4, radius1=0.22, depth=0.38, location=(0.98, 0.0, 0.02))
    head = bpy.context.active_object
    head.name = "QA_ArrowHead"
    head.rotation_euler = Euler((0.0, math.radians(90.0), 0.0), "XYZ")
    head.scale = (1.0, 1.0, 1.0)
    head.data.materials.append(mat)
    return [shaft, head]


def main():
    argv = sys.argv
    argv = argv[argv.index("--") + 1:] if "--" in argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--samples", type=int, default=6)
    ap.add_argument("--size", type=int, default=168)
    ap.add_argument("--include-baked", action="store_true")
    args = ap.parse_args(argv)

    recipes = json.loads((ROOT / "tools" / "kit_recipes.json").read_text())
    baked_dirs = {
        p.name for p in (ROOT / "assets" / "baked_3d").iterdir()
        if p.is_dir() and (p / "body.webp").exists()
    }

    seen_baked = set()
    all_glbs = {}
    for k, r in recipes.items():
        for pk in ("body", "weapon", "offhand", "backpack", "hull", "turret",
                   "deck", "dorsal", "legs", "torso", "pod_l", "pod_r", "airframe"):
            v = r.get(pk)
            if isinstance(v, dict) and "glb" in v:
                g = v["glb"]
                if g not in all_glbs:
                    all_glbs[g] = (pk, float(v.get("yaw_offset_deg", 90.0)), v.get("size_axis", "max_xy"))
                if k in baked_dirs:
                    seen_baked.add(g)

    targets = sorted(all_glbs.keys() if args.include_baked else (set(all_glbs) - seen_baked))
    print(f"[QA-ORIENT] Rendering {len(targets)} GLB orientation probes -> {args.out}")
    if not targets:
        return

    B.clear_scene()
    scene, _, shadow_plane = B.setup_studio(
        args.size, args.size, world_span=2.85, anchor_y_frac=0.60,
        samples=args.samples, style="synth_noir",
    )
    scene.cycles.use_denoising = False
    scene.render.film_transparent = False
    world = scene.world
    if world and world.use_nodes:
        bg = next((n for n in world.node_tree.nodes if n.type == "BACKGROUND"), None)
        if bg:
            bg.inputs["Color"].default_value = (0.045, 0.055, 0.07, 1.0)
            bg.inputs["Strength"].default_value = 1.0
    shadow_plane.hide_render = True
    add_forward_arrow()

    t0 = time.time()
    with tempfile.TemporaryDirectory() as td:
        td = Path(td)
        montage_args = []
        for idx, glb_rel in enumerate(targets):
            pk, yaw, ax = all_glbs[glb_rel]
            glb_path = ROOT / glb_rel
            stem = glb_path.stem
            root_obj, meshes, _ = B.import_part_glb(
                str(glb_path),
                name=f"Probe_{idx}",
                target_size=1.55 if pk != "body" else 1.45,
                size_axis=ax if pk in ("body", "offhand", "backpack", "legs") else "max_xy",
                yaw_offset_deg=yaw,
                ground_z=0.05,
                style="synth_noir",
                dust_grounding=False,
            )
            bpy.context.view_layer.update()
            fp = td / f"{idx:03d}_{stem}.png"
            scene.render.filepath = str(fp)
            bpy.ops.render.render(write_still=True)

            # Remove imported probe objects cleanly
            for o in list(meshes) + [root_obj]:
                bpy.data.objects.remove(o, do_unlink=True)
            for m in list(bpy.data.meshes):
                if m.users == 0:
                    bpy.data.meshes.remove(m)
            for im in list(bpy.data.images):
                if im.users == 0:
                    bpy.data.images.remove(im)

            lbl = f"{stem}\n[{pk} yaw={yaw:g}]"
            montage_args.extend(["-label", lbl, str(fp)])
            if (idx + 1) % 8 == 0 or (idx + 1) == len(targets):
                print(f"  [{idx+1}/{len(targets)}] {stem} ({time.time()-t0:.1f}s)")

        out_path = Path(args.out)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            ["montage", *montage_args, "-tile", "6x", "-geometry", f"{args.size}x{args.size}+4+4",
             "-background", "#12151A", "-fill", "#E6F4FF", "-pointsize", "10", "-quality", "92", str(out_path)],
            check=True,
        )
    print(f"[QA-ORIENT] Complete in {time.time()-t0:.1f}s -> {args.out}")


if __name__ == "__main__":
    main()
