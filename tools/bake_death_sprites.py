#!/usr/bin/env python3
"""
NEON ORDER — True 3D Blender Cycles Death / Wreck / Corpse Sprite Baker ($0 Extra API Cost!)

Reuses our modular 3D .glb library to bake:
  1. 6 Faction-Matched Fallen 3D Infantry Corpses (3 grounded ragdoll death poses x 8 facings)
  2. 5 Faction-Chassis True 3D Toppled / Collapsed / Blown-Apart Mech Wrecks (3 poses x 8 facings)

Charred & powered-down shader: darkens armor with scorched soot + rust weathering,
kills bright active visors/optics down to faint dying sparks, and grounds every
fallen body/mech flush onto Z = 0 with realistic cast ground shadows.

Usage:
  blender --background --python tools/bake_death_sprites.py -- --all
  blender --background --python tools/bake_death_sprites.py -- --only mech_chimera_gorgon
"""

import argparse
import json
import math
import sys
import time
from pathlib import Path

import bpy
from mathutils import Euler, Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bake_iso_sprites as B

ROOT = Path(__file__).resolve().parent.parent
OUT_BASE = ROOT / "assets" / "baked_3d" / "deaths"

CORPSE_SPECS = [
    ("corpse_aegis_trooper",   "assets/models_3d/infantry/aegis_body_trooper.glb",   1.25),
    ("corpse_aegis_recon",     "assets/models_3d/infantry/aegis_body_recon_exo.glb", 1.25),
    ("corpse_ferrum_trooper",  "assets/models_3d/infantry/ferrum_body_trooper.glb",  1.25),
    ("corpse_ferrum_exo",      "assets/models_3d/infantry/ferrum_body_exosuit.glb",  1.36),
    ("corpse_chimera_stalker", "assets/models_3d/infantry/chimera_body_stalker.glb", 1.25),
    ("corpse_chimera_chitin",  "assets/models_3d/infantry/chimera_body_chitin_exo.glb", 1.34),
]

MECH_WRECK_SPECS = [
    ("mech_aegis_strider",  "aegis_vanguard_mech"),
    ("mech_aegis_quad",     "aegis_thor_quad"),
    ("mech_ferrum_goliath", "ferrum_goliath_quad"),
    ("mech_chimera_gorgon", "chimera_gorgon"),
    ("mech_chimera_spider", "chimera_sovereign_cv"),
]


def apply_charred_wreck_material(objs, is_corpse: bool = False):
    """Darken & scorch imported PBR meshes + kill bright neon lights into dead/charred battle wrecks."""
    for o in objs:
        if o.type != "MESH" or not o.data.materials:
            continue
        for mat in o.data.materials:
            if not mat or not mat.node_tree:
                continue
            nt = mat.node_tree
            for node in list(nt.nodes):
                if node.type != "BSDF_PRINCIPLED":
                    continue
                base_in = node.inputs.get("Base Color")
                emit_s = node.inputs.get("Emission Strength")
                rough_in = node.inputs.get("Roughness")
                # Dim/kill emissive visor & coil glow so dead units never read as active!
                if emit_s:
                    for lk in list(emit_s.links):
                        nt.links.remove(lk)
                    emit_s.default_value = 0.08 if is_corpse else 0.15
                if rough_in:
                    for lk in list(rough_in.links):
                        nt.links.remove(lk)
                    rough_in.default_value = 0.82 if is_corpse else 0.88
                if base_in and base_in.is_linked:
                    src = base_in.links[0].from_socket
                    hsv = nt.nodes.new("ShaderNodeHueSaturation")
                    hsv.inputs["Saturation"].default_value = 0.42 if is_corpse else 0.28
                    hsv.inputs["Value"].default_value = 0.48 if is_corpse else 0.30
                    nt.links.new(src, hsv.inputs["Color"])
                    # Procedural 3D blast soot blotches via Noise texture
                    noise = nt.nodes.new("ShaderNodeTexNoise")
                    noise.inputs["Scale"].default_value = 5.5 if is_corpse else 3.8
                    noise.inputs["Detail"].default_value = 4.0
                    ramp = nt.nodes.new("ShaderNodeMapRange")
                    ramp.inputs["From Min"].default_value = 0.38
                    ramp.inputs["From Max"].default_value = 0.68
                    ramp.inputs["To Min"].default_value = 0.0
                    ramp.inputs["To Max"].default_value = 0.55 if is_corpse else 0.72
                    ramp.clamp = True
                    nt.links.new(noise.outputs["Fac"], ramp.inputs["Value"])
                    soot = nt.nodes.new("ShaderNodeMix")
                    soot.data_type = "RGBA"
                    soot.blend_type = "MIX"
                    nt.links.new(ramp.outputs["Result"], soot.inputs["Factor"])
                    nt.links.new(hsv.outputs["Color"], soot.inputs["A"])
                    soot.inputs["B"].default_value = (0.04, 0.035, 0.035, 1.0)
                    nt.links.new(soot.outputs["Result"], base_in)


def ground_and_center(root_obj, meshes, sink=0.02, center_xy=True):
    bpy.context.view_layer.update()
    bmin, bmax = B.world_bbox(meshes)
    if center_xy:
        root_obj.location.x -= 0.5 * (bmin.x + bmax.x)
        root_obj.location.y -= 0.5 * (bmin.y + bmax.y)
    root_obj.location.z -= (bmin.z + sink)
    bpy.context.view_layer.update()


def pose_ragdoll_corpse(rig_obj, body_root, meshes, pose_idx: int):
    """Pose rigged 3D trooper into 3 grounded ragdoll death poses flat on Z = 0."""
    pb = rig_obj.pose.bones
    for b in pb:
        b.rotation_mode = "XYZ"
        b.rotation_euler = (0.0, 0.0, 0.0)
        b.location = (0.0, 0.0, 0.0)
    body_root.location = (0.0, 0.0, 0.0)
    body_root.rotation_euler = Euler((0.0, 0.0, 0.0), "XYZ")

    def rot(name, rx, ry, rz):
        if name in pb:
            B.set_bone_armature_xform(rig_obj, name, (0.0, 0.0, 0.0), (rx, ry, rz))

    if pose_idx == 0:
        # Pose 0: Face-down sprawl (thrown forward, arms & legs splayed flat)
        rot("Spine",      0.0,   8.0,  10.0)
        rot("Head",       0.0,  16.0, -28.0)
        rot("UpperArm_L", 22.0, -55.0,  48.0)
        rot("Forearm_L",  0.0,  -35.0,  22.0)
        rot("UpperArm_R",-18.0, -35.0, -32.0)
        rot("Forearm_R",  0.0,  -45.0, -20.0)
        rot("Thigh_L",   14.0,  -12.0,  12.0)
        rot("Shin_L",     0.0,   18.0,   0.0)
        rot("Thigh_R",  -16.0,   14.0, -10.0)
        rot("Shin_R",     0.0,   28.0,   0.0)
        body_root.rotation_euler = Euler((math.radians(6.0), math.radians(87.0), 0.0), "XYZ")
    elif pose_idx == 1:
        # Pose 1: Flat on back collapse (arms splayed wide, one knee buckled up)
        rot("Spine",      0.0,  -6.0,  -8.0)
        rot("Head",       0.0, -14.0,  32.0)
        rot("UpperArm_L",-24.0,  18.0,  44.0)
        rot("Forearm_L",  0.0,   24.0,  18.0)
        rot("UpperArm_R", 26.0,  22.0, -48.0)
        rot("Forearm_R",  0.0,   28.0, -24.0)
        rot("Thigh_L",   16.0,  -36.0,  10.0)
        rot("Shin_L",     0.0,   52.0,   0.0)
        rot("Thigh_R",  -14.0,   -8.0,  -8.0)
        rot("Shin_R",     0.0,   14.0,   0.0)
        body_root.rotation_euler = Euler((math.radians(-5.0), math.radians(-86.0), 0.0), "XYZ")
    else:
        # Pose 2: Side crumple (curled heavily onto side, top arm slumped flat onto dirt!)
        rot("Spine",     12.0,  18.0,  12.0)
        rot("Head",      15.0,  22.0,  14.0)
        rot("UpperArm_L", 45.0, -25.0,  18.0)
        rot("Forearm_L",   0.0, -45.0,   0.0)
        rot("UpperArm_R",-32.0, -28.0, -24.0)
        rot("Forearm_R",   0.0, -40.0,   0.0)
        rot("Thigh_L",   10.0, -48.0,   8.0)
        rot("Shin_L",     0.0,  64.0,   0.0)
        rot("Thigh_R",   -8.0, -28.0,  -6.0)
        rot("Shin_R",     0.0,  42.0,   0.0)
        body_root.rotation_euler = Euler((math.radians(82.0), math.radians(14.0), 0.0), "XYZ")

    ground_and_center(body_root, meshes, sink=0.025, center_xy=True)


def bake_corpse(name: str, glb_rel: str, size: float, samples: int, supersample: int):
    glb = ROOT / glb_rel
    if not glb.exists() or glb.read_bytes()[:4] != b"glTF":
        print(f"  [SKIP CORPSE] Missing valid GLB: {glb_rel}")
        return
    t0 = time.time()
    out_dir = OUT_BASE / name
    out_dir.mkdir(parents=True, exist_ok=True)
    raw_dir = out_dir / "_raw"
    raw_dir.mkdir(parents=True, exist_ok=True)

    fw, fh, facings = 96, 96, 8
    B.clear_scene()
    scene, _, shadow_plane = B.setup_studio(fw * supersample, fh * supersample, world_span=2.25, anchor_y_frac=0.62, samples=samples, style="synth_noir")
    yaw_pivot = bpy.data.objects.new("CorpseYawPivot", None)
    bpy.context.scene.collection.objects.link(yaw_pivot)
    body_root = bpy.data.objects.new("CorpseBodyRoot", None)
    bpy.context.scene.collection.objects.link(body_root)
    body_root.parent = yaw_pivot

    part_root, meshes, (bmin, bmax) = B.import_part_glb(str(glb), name, target_size=size, size_axis="z", yaw_offset_deg=90.0, ground_z=0.0, style="synth_noir", dust_grounding=True)
    part_root.parent = body_root
    rig_obj, _ = B.build_humanoid_armature(body_root, meshes, bmax.z - bmin.z)
    apply_charred_wreck_material(meshes, is_corpse=True)

    paths = []
    shadow_plane.hide_render = False
    for pose_idx in range(3):
        pose_ragdoll_corpse(rig_obj, body_root, meshes, pose_idx)
        for f in range(facings):
            yaw = (f / float(facings)) * 2.0 * math.pi
            yaw_pivot.rotation_euler = Euler((0.0, 0.0, yaw), "XYZ")
            bpy.context.view_layer.update()
            fp = raw_dir / f"c_p{pose_idx}_f{f:02d}.png"
            scene.render.filepath = str(fp)
            bpy.ops.render.render(write_still=True)
            paths.append(fp)

    B.pack_sheet_and_gif(paths, out_dir / "sheet.png", cols=facings, rows=3, fw=fw, fh=fh, style="synth_noir")
    meta = {
        "name": name, "frame_w": fw, "frame_h": fh, "facings": facings,
        "poses": 3, "anchor_x": fw // 2, "anchor_y": int(round(fh * 0.62)),
    }
    (out_dir / "meta.json").write_text(json.dumps(meta, indent=2) + "\n")
    print(f"[BAKED CORPSE] {name} (8 dirs x 3 ragdoll poses) in {time.time()-t0:.1f}s -> {out_dir}")


def bake_mech_wreck(name: str, recipe_key: str, recipes: dict, samples: int, supersample: int):
    cfg = recipes[recipe_key]
    for pk in ("legs", "torso", "pod_l", "pod_r", "dorsal"):
        v = cfg.get(pk)
        if isinstance(v, dict) and "glb" in v:
            p = ROOT / v["glb"]
            if not p.exists() or p.read_bytes()[:4] != b"glTF":
                print(f"  [SKIP MECH WRECK] {name} missing GLB {v['glb']}")
                return

    t0 = time.time()
    out_dir = OUT_BASE / name
    out_dir.mkdir(parents=True, exist_ok=True)
    raw_dir = out_dir / "_raw"
    raw_dir.mkdir(parents=True, exist_ok=True)

    fw, fh, facings = 176, 176, 8
    B.clear_scene()
    scene, _, shadow_plane = B.setup_studio(fw * supersample, fh * supersample, world_span=3.95, anchor_y_frac=0.66, samples=samples, style="synth_noir")
    yaw_pivot = bpy.data.objects.new("WreckYawPivot", None)
    bpy.context.scene.collection.objects.link(yaw_pivot)
    mech_root = bpy.data.objects.new("MechRoot", None)
    bpy.context.scene.collection.objects.link(mech_root)
    mech_root.parent = yaw_pivot
    legs_pivot = bpy.data.objects.new("LegsSub", None)
    bpy.context.scene.collection.objects.link(legs_pivot)
    legs_pivot.parent = mech_root
    upper_pivot = bpy.data.objects.new("UpperSub", None)
    bpy.context.scene.collection.objects.link(upper_pivot)
    upper_pivot.parent = mech_root

    all_meshes = []
    def load_sub(part_cfg, parent, pname):
        r, ms, bb = B.import_part_glb(
            str(ROOT / part_cfg["glb"]), name=pname,
            target_size=float(part_cfg.get("size", 1.2)),
            size_axis=part_cfg.get("size_axis", "max_xy"),
            yaw_offset_deg=float(part_cfg.get("yaw_offset_deg", 90.0)),
            pitch_offset_deg=float(part_cfg.get("pitch_offset_deg", 0.0)),
            roll_offset_deg=float(part_cfg.get("roll_offset_deg", 0.0)),
            ground_z=part_cfg.get("ground_z", 0.0),
            offset_xyz=tuple(part_cfg.get("offset_xyz", [0.0, 0.0, 0.0])),
            mirror_y=bool(part_cfg.get("mirror_y", False)),
            auto_ring_pivot=str(part_cfg.get("auto_ring_pivot", "")),
            style="synth_noir", dust_grounding=False,
        )
        r.parent = parent
        all_meshes.extend(ms)
        return r, ms, bb

    upper_meshes = []
    _, leg_meshes, (legs_min, legs_max) = load_sub(cfg["legs"], legs_pivot, "WreckLegs")
    tcfg = dict(cfg["torso"])
    if tcfg.get("ground_z") is None:
        tcfg["ground_z"] = legs_max.z - float(tcfg.get("sink_z", 0.06))
    _, torso_meshes, (t_min, t_max) = load_sub(tcfg, upper_pivot, "WreckTorso")
    upper_meshes.extend(torso_meshes)
    t_mid_z = 0.5 * (t_min.z + t_max.z)
    t_half_y = 0.5 * (t_max.y - t_min.y)
    pod_r_root = None
    pod_r_base_loc = None
    for side_key, sign_y in (("pod_l", +1.0), ("pod_r", -1.0)):
        if side_key in cfg and cfg[side_key]:
            pcfg = dict(cfg[side_key])
            ox, oy, oz = pcfg.get("offset_xyz", [0.0, 0.0, 0.0])
            pcfg["ground_z"] = None
            pcfg["offset_xyz"] = [ox, sign_y * (t_half_y + oy), t_mid_z + oz]
            pr, pms, _ = load_sub(pcfg, upper_pivot, f"Wreck_{side_key}")
            upper_meshes.extend(pms)
            if side_key == "pod_r":
                pod_r_root = pr
                pod_r_base_loc = pr.location.copy()
    if "dorsal" in cfg and cfg["dorsal"]:
        dcfg = dict(cfg["dorsal"])
        if dcfg.get("ground_z") is None:
            dcfg["ground_z"] = t_max.z - float(dcfg.get("sink_z", 0.06))
        _, dms, _ = load_sub(dcfg, upper_pivot, "WreckDorsal")
        upper_meshes.extend(dms)

    apply_charred_wreck_material(all_meshes, is_corpse=False)

    paths = []
    shadow_plane.hide_render = False
    for pose_idx in range(3):
        # Reset transforms cleanly
        mech_root.location = (0.0, 0.0, 0.0)
        mech_root.rotation_euler = Euler((0.0, 0.0, 0.0), "XYZ")
        legs_pivot.location = (0.0, 0.0, 0.0)
        legs_pivot.rotation_euler = Euler((0.0, 0.0, 0.0), "XYZ")
        upper_pivot.location = (0.0, 0.0, 0.0)
        upper_pivot.rotation_euler = Euler((0.0, 0.0, 0.0), "XYZ")
        if pod_r_root is not None:
            pod_r_root.location = pod_r_base_loc.copy()
            pod_r_root.rotation_euler = Euler((0.0, 0.0, 0.0), "XYZ")

        if pose_idx == 0:
            # Pose 0: Catastrophic Side-Topple (whole mech crashed flat on its right side, fully grounded!)
            mech_root.rotation_euler = Euler((math.radians(78.0), math.radians(10.0), math.radians(12.0)), "XYZ")
            upper_pivot.rotation_euler = Euler((math.radians(12.0), math.radians(-8.0), math.radians(24.0)), "XYZ")
            ground_and_center(mech_root, all_meshes, sink=0.05, center_xy=True)
        elif pose_idx == 1:
            # Pose 1: Faceplant Nose-Dive Collapse (legs buckled flat back, upper chassis slammed into dirt!)
            legs_pivot.rotation_euler = Euler((math.radians(-16.0), math.radians(-58.0), math.radians(-8.0)), "XYZ")
            ground_and_center(legs_pivot, leg_meshes, sink=0.04, center_xy=False)
            upper_pivot.location = (0.36, 0.04, 0.0)
            upper_pivot.rotation_euler = Euler((math.radians(16.0), math.radians(52.0), math.radians(-18.0)), "XYZ")
            ground_and_center(upper_pivot, upper_meshes, sink=0.05, center_xy=False)
            ground_and_center(mech_root, all_meshes, sink=0.02, center_xy=True)
        else:
            # Pose 2: Blown-Torso Separation (legs sprawled flat, torso blown aside & resting flat on earth!)
            legs_pivot.location = (-0.42, -0.18, 0.0)
            legs_pivot.rotation_euler = Euler((math.radians(-68.0), math.radians(18.0), math.radians(25.0)), "XYZ")
            ground_and_center(legs_pivot, leg_meshes, sink=0.04, center_xy=False)
            upper_pivot.location = (0.52, 0.34, 0.0)
            upper_pivot.rotation_euler = Euler((math.radians(42.0), math.radians(-28.0), math.radians(58.0)), "XYZ")
            ground_and_center(upper_pivot, upper_meshes, sink=0.05, center_xy=False)
            ground_and_center(mech_root, all_meshes, sink=0.02, center_xy=True)

        for f in range(facings):
            yaw = (f / float(facings)) * 2.0 * math.pi
            yaw_pivot.rotation_euler = Euler((0.0, 0.0, yaw), "XYZ")
            bpy.context.view_layer.update()
            fp = raw_dir / f"m_p{pose_idx}_f{f:02d}.png"
            scene.render.filepath = str(fp)
            bpy.ops.render.render(write_still=True)
            paths.append(fp)

    B.pack_sheet_and_gif(paths, out_dir / "sheet.png", cols=facings, rows=3, fw=fw, fh=fh, style="synth_noir")
    meta = {
        "name": name, "frame_w": fw, "frame_h": fh, "facings": facings,
        "poses": 3, "anchor_x": fw // 2, "anchor_y": int(round(fh * 0.66)),
    }
    (out_dir / "meta.json").write_text(json.dumps(meta, indent=2) + "\n")
    print(f"[BAKED MECH WRECK] {name} (8 dirs x 3 toppled poses) in {time.time()-t0:.1f}s -> {out_dir}")


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--only", default="")
    ap.add_argument("--samples", type=int, default=14)
    ap.add_argument("--supersample", type=int, default=2)
    args = ap.parse_args(argv)

    recipes = json.loads((ROOT / "tools" / "kit_recipes.json").read_text())
    for name, glb_rel, sz in CORPSE_SPECS:
        if args.only and args.only.lower() not in name.lower():
            continue
        bake_corpse(name, glb_rel, sz, args.samples, args.supersample)
    for name, rkey in MECH_WRECK_SPECS:
        if args.only and args.only.lower() not in name.lower():
            continue
        bake_mech_wreck(name, rkey, recipes, args.samples, args.supersample)


if __name__ == "__main__":
    main()
