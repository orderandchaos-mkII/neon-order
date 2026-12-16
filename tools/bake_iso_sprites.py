#!/usr/bin/env python3
"""
NEON ORDER — Blender 5.3 Headless Modular 2:1 Isometric Studio Baker

Renders modular 3D .glb kits (tank hulls + swappable turrets, walker legs +
torsos + weapon pods, infantry bodies + swappable weapons) into high-res
anti-aliased 2:1 isometric sprite sheets matching `src/render/iso_baker.rs`.

Usage:
  # Self-test Blender 5.3 Cycles camera, shadow catcher, and sheet packer:
  blender --background --python tools/bake_iso_sprites.py -- --selftest

  # Inspect raw .glb orientation (renders 0/90/180/270 deg strip in ~3s):
  blender --background --python tools/bake_iso_sprites.py -- \
      --inspect assets/models_3d/vehicles/ferrum_hull_heavy.glb \
      --out /tmp/inspect_hull.png

  # Bake a modular unit recipe from a JSON kit definition:
  blender --background --python tools/bake_iso_sprites.py -- \
      --recipe tools/kit_recipes.json --unit ferrum_mbt
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import math
import os
import subprocess
import sys
import time
from pathlib import Path

import bpy
from mathutils import Euler, Matrix, Vector

# ---------------------------------------------------------------------------
# Exact NEON ORDER 2:1 Dimetric Camera & Sun Vectors (src/render/iso_baker.rs)
# ---------------------------------------------------------------------------
INV_SQRT2 = 1.0 / math.sqrt(2.0)
RIGHT_W = Vector((INV_SQRT2, -INV_SQRT2, 0.0))
UP_W    = Vector((-0.5 * INV_SQRT2, -0.5 * INV_SQRT2, 0.8660254))
FWD_W   = Vector((-0.8660254 * INV_SQRT2, -0.8660254 * INV_SQRT2, -0.5))

LIGHT_W = (RIGHT_W * -0.58 + UP_W * 0.62 - FWD_W * 0.52).normalized()
RIM_W   = (RIGHT_W * 0.65 + UP_W * 0.25 + FWD_W * 0.65).normalized()


def parse_blender_args():
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1:]
    else:
        argv = []
    ap = argparse.ArgumentParser(description="NEON ORDER Blender 5.3 Modular Iso Baker")
    ap.add_argument("--selftest", action="store_true", help="Run synthetic tank hull+turret bake test")
    ap.add_argument("--inspect", type=str, default="", help="Render 4-angle orientation check for a .glb")
    ap.add_argument("--recipe", type=str, default="", help="Path to modular kit recipes JSON")
    ap.add_argument("--unit", type=str, default="", help="Unit ID from recipe JSON (or 'all')")
    ap.add_argument("--out", type=str, default="", help="Output path override")
    ap.add_argument("--samples", type=int, default=24, help="Cycles samples per frame (24-32 with OIDN is crisp)")
    ap.add_argument("--supersample", type=int, default=2, help="Render supersample factor (2 = 2x Lanczos downscale)")
    ap.add_argument("--preview-pose", action="store_true", help="Fast 4-angle assembled pose QA render (~10s)")
    ap.add_argument("--preview-walk", action="store_true", help="Fast 2-angle looping walk-cycle GIF + strip QA (~15s)")
    ap.add_argument("--style", choices=["neon", "raw", "synth_noir", "crisp_ink"], default="synth_noir",
                    help="Shader/lighting preset: synth_noir (moody rim + hot neon bloom, default), crisp_ink, neon, raw")
    ap.add_argument("--body-only", action="store_true", help="Re-bake body/legs sheet only, keeping existing turret.png/webp")
    return ap.parse_args(argv)


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def matrix_from_basis(right: Vector, up: Vector, back: Vector) -> Matrix:
    """Build a 4x4 rotation matrix whose local X=right, Y=up, Z=back."""
    m = Matrix((
        (right.x, up.x, back.x, 0.0),
        (right.y, up.y, back.y, 0.0),
        (right.z, up.z, back.z, 0.0),
        (0.0,     0.0,  0.0,    1.0),
    ))
    return m


def align_directional_light(light_obj, from_dir: Vector):
    """Orient a SUN lamp so light shines FROM `from_dir` TOWARD origin (local -Z = -from_dir)."""
    back = from_dir.normalized()
    ref_up = Vector((0.0, 0.0, 1.0))
    if abs(back.dot(ref_up)) > 0.98:
        ref_up = Vector((1.0, 0.0, 0.0))
    right = ref_up.cross(back).normalized()
    up = back.cross(right).normalized()
    light_obj.matrix_world = matrix_from_basis(right, up, back)


def setup_studio(res_w: int, res_h: int, world_span: float, anchor_y_frac: float, samples: int = 24, style: str = "neon"):
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.render.use_persistent_data = True
    scene.cycles.samples = samples
    scene.cycles.use_adaptive_sampling = True
    scene.cycles.adaptive_threshold = 0.020
    scene.cycles.use_denoising = True
    try:
        scene.cycles.denoiser = "OPENIMAGEDENOISE"
    except Exception:
        pass
    scene.cycles.max_bounces = 4
    scene.cycles.diffuse_bounces = 2
    scene.cycles.glossy_bounces = 2
    scene.cycles.transmission_bounces = 2
    scene.cycles.transparent_max_bounces = 4

    scene.render.resolution_x = res_w
    scene.render.resolution_y = res_h
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.image_settings.color_depth = "8"

    # Tone mapping
    try:
        scene.view_settings.view_transform = "AgX"
        try:
            scene.view_settings.look = "AgX - Punchy" if style != "raw" else "AgX - Medium High Contrast"
        except Exception:
            scene.view_settings.look = "AgX - Medium High Contrast"
    except Exception:
        scene.view_settings.view_transform = "Standard"
    scene.view_settings.exposure = {
        "raw": -0.15,
        "neon": 0.14,
        "synth_noir": -0.18,
        "crisp_ink": 0.22,
    }.get(style, 0.12)

    # Industrial overcast dual-hemisphere world (cool slate sky top + warm Fulda-ash dirt bounce bottom!)
    world = bpy.data.worlds.new("IsoStudioWorld")
    scene.world = world
    nt = world.node_tree
    nt.nodes.clear()
    bg = nt.nodes.new("ShaderNodeBackground")
    out = nt.nodes.new("ShaderNodeOutputWorld")
    if style != "raw":
        tc = nt.nodes.new("ShaderNodeTexCoord")
        sep = nt.nodes.new("ShaderNodeSeparateXYZ")
        ramp = nt.nodes.new("ShaderNodeMapRange")
        ramp.inputs["From Min"].default_value = -0.25
        ramp.inputs["From Max"].default_value = 0.35
        mix_sky = nt.nodes.new("ShaderNodeMix")
        mix_sky.data_type = "RGBA"
        if style == "synth_noir":
            mix_sky.inputs["A"].default_value = (0.16, 0.12, 0.14, 1.0)
            mix_sky.inputs["B"].default_value = (0.18, 0.28, 0.44, 1.0)
            bg.inputs["Strength"].default_value = 0.34
        else:
            mix_sky.inputs["A"].default_value = (0.32, 0.24, 0.19, 1.0)  # Warm Fulda sepia-ash ground bounce
            mix_sky.inputs["B"].default_value = (0.38, 0.46, 0.58, 1.0)  # Cool overcast slate-blue sky dome
            bg.inputs["Strength"].default_value = 0.56 if style == "crisp_ink" else 0.50
        nt.links.new(tc.outputs["Generated"], sep.inputs["Vector"])
        nt.links.new(sep.outputs["Z"], ramp.inputs["Value"])
        nt.links.new(ramp.outputs["Result"], mix_sky.inputs["Factor"])
        nt.links.new(mix_sky.outputs["Result"], bg.inputs["Color"])
    else:
        bg.inputs["Color"].default_value = (0.24, 0.28, 0.36, 1.0)
        bg.inputs["Strength"].default_value = 0.38
    nt.links.new(bg.outputs["Background"], out.inputs["Surface"])

    # Exact NEON ORDER 2:1 Orthographic Camera
    cam_data = bpy.data.cameras.new("IsoCam")
    cam_data.type = "ORTHO"
    cam_data.ortho_scale = world_span
    cam_data.sensor_fit = "HORIZONTAL"
    cam_data.clip_start = 0.1
    cam_data.clip_end = 100.0
    cam_obj = bpy.data.objects.new("IsoCam", cam_data)
    scene.collection.objects.link(cam_obj)
    scene.camera = cam_obj

    # Position camera so world (0, 0, 0) projects cleanly onto pixel (w/2, h * anchor_y_frac)
    v_shift = (anchor_y_frac - 0.5) * (res_h / float(res_w)) * world_span
    cam_pos = UP_W * v_shift - FWD_W * 16.0
    cam_rot = matrix_from_basis(RIGHT_W, UP_W, -FWD_W)
    cam_obj.matrix_world = Matrix.Translation(cam_pos) @ cam_rot

    # Primary Sun Key Light (casts E-NE shadows matching buildings & props in NEON ORDER)
    sun_data = bpy.data.lights.new("SunKey", type="SUN")
    sun_data.energy = {"raw": 3.85, "neon": 4.15, "synth_noir": 3.55, "crisp_ink": 4.45}.get(style, 4.1)
    sun_data.color = (0.94, 0.96, 1.0) if style == "synth_noir" else (1.0, 0.95, 0.87)
    sun_data.angle = math.radians(4.2 if style != "raw" else 3.2)
    sun_obj = bpy.data.objects.new("SunKey", sun_data)
    scene.collection.objects.link(sun_obj)
    align_directional_light(sun_obj, LIGHT_W)

    # Cool Rim Light (crisp metallic back-edge separation on dark maps)
    rim_data = bpy.data.lights.new("RimLight", type="SUN")
    rim_data.energy = {"raw": 1.45, "neon": 1.85, "synth_noir": 2.90, "crisp_ink": 2.10}.get(style, 1.8)
    rim_data.color = (0.45, 0.82, 1.0) if style == "synth_noir" else (0.68, 0.86, 1.0)
    rim_data.angle = math.radians(12.0)
    rim_data.use_shadow = False
    rim_obj = bpy.data.objects.new("RimLight", rim_data)
    scene.collection.objects.link(rim_obj)
    align_directional_light(rim_obj, RIM_W)

    # Warm Fulda-ash Ground Bounce Fill from below-front
    fill_data = bpy.data.lights.new("FillBounce", type="SUN")
    fill_data.energy = {"raw": 0.32, "neon": 0.50, "synth_noir": 0.25, "crisp_ink": 0.55}.get(style, 0.48)
    fill_data.color = (0.92, 0.78, 0.66) if style != "raw" else (0.95, 0.88, 0.80)
    fill_data.use_shadow = False
    fill_obj = bpy.data.objects.new("FillBounce", fill_data)
    scene.collection.objects.link(fill_obj)
    align_directional_light(fill_obj, (RIGHT_W * 0.4 - UP_W * 0.2 - FWD_W * 0.8).normalized())

    # Ground Shadow Catcher plane at Z = 0
    bpy.ops.mesh.primitive_plane_add(size=24.0, location=(0.0, 0.0, 0.0))
    shadow_plane = bpy.context.active_object
    shadow_plane.name = "ShadowCatcher"
    shadow_plane.is_shadow_catcher = True

    return scene, cam_obj, shadow_plane


def world_bbox(objs):
    min_v = Vector((1e9, 1e9, 1e9))
    max_v = Vector((-1e9, -1e9, -1e9))
    found = False
    depsgraph = bpy.context.evaluated_depsgraph_get()
    for obj in objs:
        if obj.type != "MESH":
            continue
        eval_obj = obj.evaluated_get(depsgraph)
        for corner in eval_obj.bound_box:
            wc = eval_obj.matrix_world @ Vector(corner)
            min_v.x = min(min_v.x, wc.x)
            min_v.y = min(min_v.y, wc.y)
            min_v.z = min(min_v.z, wc.z)
            max_v.x = max(max_v.x, wc.x)
            max_v.y = max(max_v.y, wc.y)
            max_v.z = max(max_v.z, wc.z)
            found = True
    if not found:
        return Vector((0, 0, 0)), Vector((0, 0, 0))
    return min_v, max_v


def import_part_glb(
    glb_path: str,
    name: str,
    target_size: float = 2.0,
    size_axis: str = "max_xy",
    yaw_offset_deg: float = 0.0,
    pitch_offset_deg: float = 0.0,
    roll_offset_deg: float = 0.0,
    ground_z: float | None = 0.0,
    offset_xyz=(0.0, 0.0, 0.0),
    pivot_xy=(0.0, 0.0),
    mirror_y: bool = False,
    auto_ring_pivot: str = "",
    style: str = "neon",
    dust_grounding: bool = True,
):
    """Import a .glb part, normalize scale/orientation/grounding under a clean parent Empty."""
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(glb_path))
    imported = [o for o in bpy.data.objects if o not in before]

    root = bpy.data.objects.new(name, None)
    bpy.context.scene.collection.objects.link(root)

    # Parent top-level imported objects to root
    imp_set = set(imported)
    for o in imported:
        if o.parent is None or o.parent not in imp_set:
            o.parent = root

    # Orient so front points strictly along +X
    root.rotation_euler = Euler((
        math.radians(roll_offset_deg),
        math.radians(pitch_offset_deg),
        math.radians(yaw_offset_deg),
    ), "XYZ")
    bpy.context.view_layer.update()

    min_v, max_v = world_bbox(imported)
    dims = max_v - min_v
    if size_axis == "x":
        ref = max(dims.x, 1e-4)
    elif size_axis == "y":
        ref = max(dims.y, 1e-4)
    elif size_axis == "z":
        ref = max(dims.z, 1e-4)
    elif size_axis == "max":
        ref = max(dims.x, dims.y, dims.z, 1e-4)
    else:
        ref = max(dims.x, dims.y, 1e-4)

    s = target_size / ref
    sy = -s if mirror_y else s
    root.scale = (s, sy, s)
    bpy.context.view_layer.update()

    # Recompute bbox after scale & center cleanly (with optional bottom/top circular ring auto-pivot!)
    min_v, max_v = world_bbox(imported)
    cx = 0.5 * (min_v.x + max_v.x)
    cy = 0.5 * (min_v.y + max_v.y)
    if auto_ring_pivot in ("bottom", "top"):
        dz = max(max_v.z - min_v.z, 1e-4)
        z_thresh = (min_v.z + dz * 0.14) if auto_ring_pivot == "bottom" else (max_v.z - dz * 0.14)
        rmin_x, rmax_x = 1e9, -1e9
        rmin_y, rmax_y = 1e9, -1e9
        cnt = 0
        deps = bpy.context.evaluated_depsgraph_get()
        for obj in imported:
            if obj.type != "MESH":
                continue
            eo = obj.evaluated_get(deps)
            mw = eo.matrix_world
            for v in eo.data.vertices:
                wp = mw @ v.co
                cond = (wp.z <= z_thresh) if auto_ring_pivot == "bottom" else (wp.z >= z_thresh)
                if cond:
                    if wp.x < rmin_x: rmin_x = wp.x
                    if wp.x > rmax_x: rmax_x = wp.x
                    if wp.y < rmin_y: rmin_y = wp.y
                    if wp.y > rmax_y: rmax_y = wp.y
                    cnt += 1
        if cnt >= 16:
            cx = 0.5 * (rmin_x + rmax_x)
            cy = 0.5 * (rmin_y + rmax_y)
            print(f"  [AUTO-PIVOT {auto_ring_pivot}] {name}: ring center=({cx:.3f}, {cy:.3f}), ring diam=({rmax_x-rmin_x:.3f}, {rmax_y-rmin_y:.3f})")
    cx += pivot_xy[0]
    cy += pivot_xy[1]
    cz = min_v.z if ground_z is not None else 0.5 * (min_v.z + max_v.z)

    target_z = ground_z if ground_z is not None else 0.0
    root.location = (
        root.location.x - cx + offset_xyz[0],
        root.location.y - cy + offset_xyz[1],
        root.location.z - cz + target_z + offset_xyz[2],
    )
    bpy.context.view_layer.update()

    # Auto-decimate ultra-dense 300k-tri AI GLBs down to ~32k tris (100% UV-preserving,
    # visually lossless at 96-176px sprite resolution, and 6-10x faster skinning + Cycles BVH!)
    MAX_PART_POLYS = 32000
    for o in imported:
        if o.type != "MESH" or not o.data or len(o.data.polygons) <= MAX_PART_POLYS:
            continue
        orig_n = len(o.data.polygons)
        ratio = MAX_PART_POLYS / float(orig_n)
        bpy.context.view_layer.objects.active = o
        mod = o.modifiers.new("BakeDecimate", "DECIMATE")
        mod.decimate_type = "COLLAPSE"
        mod.ratio = ratio
        mod.use_collapse_triangulate = True
        try:
            bpy.ops.object.modifier_apply(modifier=mod.name)
            print(f"  [DECIMATE] {name}/{o.name}: {orig_n} -> {len(o.data.polygons)} tris")
        except Exception as e:
            o.modifiers.remove(mod)
            print(f"  [DECIMATE SKIP] {name}/{o.name}: {e}")

    # Apply NEON ORDER Shader Stack (Crevice Ink AO + Edge-Wear Highlight + Z-Dust Grounding + Military Satin Roughness + Neon Emissive!)
    for o in imported:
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
                rough_in = node.inputs.get("Roughness")
                emit_c = node.inputs.get("Emission Color")
                emit_s = node.inputs.get("Emission Strength")
                if not (base_in and base_in.is_linked):
                    continue
                src_sock = base_in.links[0].from_socket

                if style != "raw":
                    # 1) Vivid faction paint saturation + slight contrast lift
                    hsv = nt.nodes.new("ShaderNodeHueSaturation")
                    hsv.inputs["Saturation"].default_value = 1.24 if style == "crisp_ink" else 1.18
                    hsv.inputs["Value"].default_value = 1.05 if style != "synth_noir" else 0.94
                    nt.links.new(src_sock, hsv.inputs["Color"])
                    cur_col = hsv.outputs["Color"]

                    # 2) Crevice Ink Ambient Occlusion (carves crisp Brigador / D.O.R.F. panel lines & rivets!)
                    ao = nt.nodes.new("ShaderNodeAmbientOcclusion")
                    ao.samples = 4
                    ao.inputs["Distance"].default_value = 0.26
                    ao_pow = nt.nodes.new("ShaderNodeMath")
                    ao_pow.operation = "POWER"
                    ao_pow.inputs[1].default_value = 1.55
                    nt.links.new(ao.outputs["AO"], ao_pow.inputs[0])
                    ao_remap = nt.nodes.new("ShaderNodeMapRange")
                    ao_remap.inputs["To Min"].default_value = 0.42
                    ao_remap.inputs["To Max"].default_value = 1.0
                    nt.links.new(ao_pow.outputs["Value"], ao_remap.inputs["Value"])
                    mul_ao = nt.nodes.new("ShaderNodeMix")
                    mul_ao.data_type = "RGBA"
                    mul_ao.blend_type = "MULTIPLY"
                    mul_ao.inputs["Factor"].default_value = 0.85
                    nt.links.new(cur_col, mul_ao.inputs["A"])
                    nt.links.new(ao_remap.outputs["Result"], mul_ao.inputs["B"])
                    cur_col = mul_ao.outputs["Result"]

                    # 3) Raised Edge-Wear Chipped Steel Highlight (Geometry -> Pointiness)
                    geom = nt.nodes.new("ShaderNodeNewGeometry")
                    pt_map = nt.nodes.new("ShaderNodeMapRange")
                    pt_map.inputs["From Min"].default_value = 0.515
                    pt_map.inputs["From Max"].default_value = 0.585
                    pt_map.inputs["To Min"].default_value = 0.0
                    pt_map.inputs["To Max"].default_value = 0.34
                    pt_map.clamp = True
                    nt.links.new(geom.outputs["Pointiness"], pt_map.inputs["Value"])
                    edge_mix = nt.nodes.new("ShaderNodeMix")
                    edge_mix.data_type = "RGBA"
                    edge_mix.blend_type = "SCREEN"
                    nt.links.new(pt_map.outputs["Result"], edge_mix.inputs["Factor"])
                    nt.links.new(cur_col, edge_mix.inputs["A"])
                    edge_mix.inputs["B"].default_value = (0.76, 0.78, 0.82, 1.0)
                    cur_col = edge_mix.outputs["Result"]

                    # 4) Dota 2 / Factorio Top-Down Readability Gradient + Fulda-Ash Dust Grounding near Z = 0
                    sep_pos = nt.nodes.new("ShaderNodeSeparateXYZ")
                    nt.links.new(geom.outputs["Position"], sep_pos.inputs["Vector"])
                    # Top-down brightness ramp: 0.82 near ground -> 1.08 on upper armor/turret
                    z_lum = nt.nodes.new("ShaderNodeMapRange")
                    z_lum.inputs["From Min"].default_value = 0.0
                    z_lum.inputs["From Max"].default_value = 1.15
                    z_lum.inputs["To Min"].default_value = 0.82
                    z_lum.inputs["To Max"].default_value = 1.08
                    z_lum.clamp = True
                    nt.links.new(sep_pos.outputs["Z"], z_lum.inputs["Value"])
                    mul_z = nt.nodes.new("ShaderNodeMix")
                    mul_z.data_type = "RGBA"
                    mul_z.blend_type = "MULTIPLY"
                    mul_z.inputs["Factor"].default_value = 1.0
                    nt.links.new(cur_col, mul_z.inputs["A"])
                    nt.links.new(z_lum.outputs["Result"], mul_z.inputs["B"])
                    cur_col = mul_z.outputs["Result"]

                    if dust_grounding:
                        # Warm Fulda sepia-ash grime on boots, treads & lower shins (Z = 0..0.34)
                        dust_z = nt.nodes.new("ShaderNodeMapRange")
                        dust_z.inputs["From Min"].default_value = 0.0
                        dust_z.inputs["From Max"].default_value = 0.34
                        dust_z.inputs["To Min"].default_value = 0.30
                        dust_z.inputs["To Max"].default_value = 0.0
                        dust_z.clamp = True
                        nt.links.new(sep_pos.outputs["Z"], dust_z.inputs["Value"])
                        dust_mix = nt.nodes.new("ShaderNodeMix")
                        dust_mix.data_type = "RGBA"
                        dust_mix.blend_type = "MIX"
                        nt.links.new(dust_z.outputs["Result"], dust_mix.inputs["Factor"])
                        nt.links.new(cur_col, dust_mix.inputs["A"])
                        dust_mix.inputs["B"].default_value = (0.20, 0.16, 0.13, 1.0)
                        cur_col = dust_mix.outputs["Result"]

                    nt.links.new(cur_col, base_in)

                    # 5) Military Satin Roughness Clamp (0.44..0.84) — kills toy plastic specular!
                    if rough_in:
                        if rough_in.is_linked:
                            r_src = rough_in.links[0].from_socket
                            r_map = nt.nodes.new("ShaderNodeMapRange")
                            r_map.inputs["From Min"].default_value = 0.0
                            r_map.inputs["From Max"].default_value = 1.0
                            r_map.inputs["To Min"].default_value = 0.44
                            r_map.inputs["To Max"].default_value = 0.84
                            r_map.clamp = True
                            nt.links.new(r_src, r_map.inputs["Value"])
                            nt.links.new(r_map.outputs["Result"], rough_in)
                        else:
                            rough_in.default_value = max(0.46, min(0.82, rough_in.default_value))
                else:
                    hsv = nt.nodes.new("ShaderNodeHueSaturation")
                    hsv.inputs["Saturation"].default_value = 1.12
                    hsv.inputs["Value"].default_value = 0.96
                    nt.links.new(src_sock, hsv.inputs["Color"])
                    nt.links.new(hsv.outputs["Color"], base_in)

                # 6) Aggressive HDR Auto-Emissive Diode/Visor/Coil/Headlight Detector!
                # Catches BOTH bright saturated neon (cyan visors, magenta coils, amber optics) AND
                # bright warm headlights/lens cores -> physically lights adjacent armor in Cycles GI!
                if emit_c and emit_s and not emit_c.is_linked:
                    sep = nt.nodes.new("ShaderNodeSeparateColor")
                    sep.mode = "HSV"
                    nt.links.new(src_sock, sep.inputs["Color"])
                    # Neon trigger: medium-high saturation + bright value (catches cyan, magenta, orange optics)
                    sat_ramp = nt.nodes.new("ShaderNodeMapRange")
                    sat_ramp.inputs["From Min"].default_value = 0.48
                    sat_ramp.inputs["From Max"].default_value = 0.78
                    sat_ramp.clamp = True
                    nt.links.new(sep.outputs["Green"], sat_ramp.inputs["Value"])
                    val_ramp = nt.nodes.new("ShaderNodeMapRange")
                    val_ramp.inputs["From Min"].default_value = 0.56
                    val_ramp.inputs["From Max"].default_value = 0.86
                    val_ramp.clamp = True
                    nt.links.new(sep.outputs["Blue"], val_ramp.inputs["Value"])
                    mul_neon = nt.nodes.new("ShaderNodeMath")
                    mul_neon.operation = "MULTIPLY"
                    nt.links.new(sat_ramp.outputs["Result"], mul_neon.inputs[0])
                    nt.links.new(val_ramp.outputs["Result"], mul_neon.inputs[1])

                    # Boost neon color saturation so emitted light is electric-pure!
                    emit_hsv = nt.nodes.new("ShaderNodeHueSaturation")
                    emit_hsv.inputs["Saturation"].default_value = 1.35
                    emit_hsv.inputs["Value"].default_value = 1.25
                    nt.links.new(src_sock, emit_hsv.inputs["Color"])

                    # Avoid making terracotta/orange tank paint glow (only glow if Value > 0.72 OR Hue is cyan/magenta/blue-white!)
                    # Use high-pass Hue mask: Hue outside burnt-red/brown [0.02..0.11] OR very bright (>0.78 for amber optics/headlights)!
                    h_low = nt.nodes.new("ShaderNodeMapRange")
                    h_low.inputs["From Min"].default_value = 0.01
                    h_low.inputs["From Max"].default_value = 0.04
                    h_low.inputs["To Min"].default_value = 1.0
                    h_low.inputs["To Max"].default_value = 0.0
                    h_low.clamp = True
                    nt.links.new(sep.outputs["Red"], h_low.inputs["Value"])

                    h_high = nt.nodes.new("ShaderNodeMapRange")
                    h_high.inputs["From Min"].default_value = 0.14
                    h_high.inputs["From Max"].default_value = 0.22
                    h_high.inputs["To Min"].default_value = 0.0
                    h_high.inputs["To Max"].default_value = 1.0
                    h_high.clamp = True
                    nt.links.new(sep.outputs["Red"], h_high.inputs["Value"])

                    # Hot-core override for bright orange/amber optics & headlights (Value > 0.74)
                    hot_v = nt.nodes.new("ShaderNodeMapRange")
                    hot_v.inputs["From Min"].default_value = 0.72
                    hot_v.inputs["From Max"].default_value = 0.88
                    hot_v.clamp = True
                    nt.links.new(sep.outputs["Blue"], hot_v.inputs["Value"])

                    m_hue = nt.nodes.new("ShaderNodeMath")
                    m_hue.operation = "MAXIMUM"
                    nt.links.new(h_low.outputs["Result"], m_hue.inputs[0])
                    nt.links.new(h_high.outputs["Result"], m_hue.inputs[1])

                    m_allow = nt.nodes.new("ShaderNodeMath")
                    m_allow.operation = "MAXIMUM"
                    nt.links.new(m_hue.outputs["Value"], m_allow.inputs[0])
                    nt.links.new(hot_v.outputs["Result"], m_allow.inputs[1])

                    final_mask = nt.nodes.new("ShaderNodeMath")
                    final_mask.operation = "MULTIPLY"
                    nt.links.new(mul_neon.outputs["Value"], final_mask.inputs[0])
                    nt.links.new(m_allow.outputs["Value"], final_mask.inputs[1])

                    scale_e = nt.nodes.new("ShaderNodeMath")
                    scale_e.operation = "MULTIPLY"
                    scale_e.inputs[1].default_value = {
                        "raw": 2.0,
                        "neon": 8.5,
                        "synth_noir": 12.5,
                        "crisp_ink": 9.5,
                    }.get(style, 8.5)
                    nt.links.new(final_mask.outputs["Value"], scale_e.inputs[0])
                    nt.links.new(emit_hsv.outputs["Color"], emit_c)
                    nt.links.new(scale_e.outputs["Value"], emit_s)

    final_min, final_max = world_bbox(imported)
    return root, imported, (final_min, final_max)


def set_hierarchy_visibility(root, visible: bool):
    root.hide_render = not visible
    root.hide_viewport = not visible
    for child in root.children_recursive:
        child.hide_render = not visible
        child.hide_viewport = not visible


def build_humanoid_armature(body_root, meshes, height: float):
    """
    Create a real 13-bone Blender Armature for an A-pose humanoid (front=+X, left=+Y, up=+Z)
    with deterministic smooth Dual-Quaternion vertex weights (zero Bone Heat failures on dense AI GLBs!).
    Returns (rig_obj, pose_bones_dict, rest_info).
    """
    min_v, max_v = world_bbox(meshes)
    z0 = min_v.z
    H = max(max_v.z - min_v.z, 1e-4)
    half_y = max(abs(min_v.y), abs(max_v.y), H * 0.25)

    # Create Armature data & object in world space aligned to body_root
    arm_data = bpy.data.armatures.new("TrooperArmature")
    rig_obj = bpy.data.objects.new("TrooperRig", arm_data)
    bpy.context.scene.collection.objects.link(rig_obj)
    rig_obj.parent = body_root

    bpy.context.view_layer.objects.active = rig_obj
    bpy.ops.object.mode_set(mode="EDIT")
    eb = arm_data.edit_bones

    def add_bone(name, head, tail, parent_name=None):
        b = eb.new(name)
        b.head = Vector(head)
        b.tail = Vector(tail)
        if parent_name:
            b.parent = eb[parent_name]
        return b

    pelvis_z   = z0 + 0.48 * H
    spine_z    = z0 + 0.56 * H
    chest_z    = z0 + 0.78 * H
    head_z     = z0 + 0.85 * H
    sh_y       = min(0.155 * H, half_y * 0.46)
    sh_z       = z0 + 0.76 * H
    elb_y      = min(0.245 * H, half_y * 0.72)
    elb_z      = z0 + 0.63 * H
    hand_y     = min(0.335 * H, half_y * 0.96)
    hand_z     = z0 + 0.50 * H
    hip_y      = min(0.085 * H, half_y * 0.26)
    knee_z     = z0 + 0.27 * H
    ankle_z    = z0 + 0.08 * H

    add_bone("Pelvis",      (0.0, 0.0, pelvis_z),  (0.0, 0.0, spine_z))
    add_bone("Spine",       (0.0, 0.0, spine_z),   (0.0, 0.0, chest_z), "Pelvis")
    add_bone("Head",        (0.0, 0.0, head_z),    (0.0, 0.0, z0 + 0.99 * H), "Spine")

    # Left (+Y) and Right (-Y) Arms
    add_bone("UpperArm_L",  (0.0, +sh_y, sh_z),    (0.0, +elb_y, elb_z), "Spine")
    add_bone("Forearm_L",   (0.0, +elb_y, elb_z),  (0.0, +hand_y, hand_z), "UpperArm_L")
    add_bone("UpperArm_R",  (0.0, -sh_y, sh_z),    (0.0, -elb_y, elb_z), "Spine")
    add_bone("Forearm_R",   (0.0, -elb_y, elb_z),  (0.0, -hand_y, hand_z), "UpperArm_R")

    # Left (+Y) and Right (-Y) Legs + Boots
    add_bone("Thigh_L",     (0.0, +hip_y, pelvis_z), (0.0, +hip_y, knee_z), "Pelvis")
    add_bone("Shin_L",      (0.0, +hip_y, knee_z),   (0.0, +hip_y, ankle_z), "Thigh_L")
    add_bone("Foot_L",      (0.0, +hip_y, ankle_z),  (0.12 * H, +hip_y, z0 + 0.03 * H), "Shin_L")
    add_bone("Thigh_R",     (0.0, -hip_y, pelvis_z), (0.0, -hip_y, knee_z), "Pelvis")
    add_bone("Shin_R",      (0.0, -hip_y, knee_z),   (0.0, -hip_y, ankle_z), "Thigh_R")
    add_bone("Foot_R",      (0.0, -hip_y, ankle_z),  (0.12 * H, -hip_y, z0 + 0.03 * H), "Shin_R")

    bpy.ops.object.mode_set(mode="OBJECT")

    bone_names = [
        "Pelvis", "Spine", "Head",
        "UpperArm_L", "Forearm_L", "UpperArm_R", "Forearm_R",
        "Thigh_L", "Shin_L", "Foot_L", "Thigh_R", "Shin_R", "Foot_R",
    ]

    def smoothstep(edge0, edge1, x):
        if edge0 > edge1:
            return 1.0 - smoothstep(edge1, edge0, x)
        t = max(0.0, min(1.0, (x - edge0) / max(edge1 - edge0, 1e-5)))
        return t * t * (3.0 - 2.0 * t)

    # Assign crisp anatomical vertex weights to each mesh & attach Dual-Quaternion Armature modifier
    deps = bpy.context.evaluated_depsgraph_get()
    for obj in meshes:
        if obj.type != "MESH":
            continue
        mesh = obj.data
        vgroups = {bn: obj.vertex_groups.new(name=bn) for bn in bone_names}
        mw = obj.matrix_world
        for v in mesh.vertices:
            pw = mw @ v.co
            z = pw.z
            y = pw.y
            ay = abs(y)
            side = "L" if y >= 0.0 else "R"

            # Determine limb region cleanly:
            # 1) Arms: outside shoulder torso wall (ay > sh_y * 0.85) AND down to fingertips (z > z0 + 0.34 * H)
            arm_cut_y = sh_y * 0.85 + max(0.0, (sh_z - z) * 0.12)
            w_arm = smoothstep(arm_cut_y - 0.03 * H, arm_cut_y + 0.03 * H, ay) * smoothstep(z0 + 0.32 * H, z0 + 0.38 * H, z)

            weights = {}
            if w_arm > 0.01:
                # Project along A-pose arm axis from shoulder to wrist
                arm_t = (ay - sh_y) / max(hand_y - sh_y, 1e-4)
                w_fore = smoothstep(0.42, 0.58, arm_t)
                weights[f"UpperArm_{side}"] = w_arm * (1.0 - w_fore)
                weights[f"Forearm_{side}"] = w_arm * w_fore

            w_core = 1.0 - w_arm
            if w_core > 0.01:
                if z >= pelvis_z:
                    # Pelvis -> Spine -> Head
                    w_head = smoothstep(head_z - 0.025 * H, head_z + 0.025 * H, z)
                    w_spine = smoothstep(pelvis_z - 0.02 * H, spine_z + 0.04 * H, z) * (1.0 - w_head)
                    w_pelv = max(0.0, 1.0 - w_head - w_spine)
                    if w_pelv > 0.005: weights["Pelvis"] = weights.get("Pelvis", 0.0) + w_core * w_pelv
                    if w_spine > 0.005: weights["Spine"] = weights.get("Spine", 0.0) + w_core * w_spine
                    if w_head > 0.005: weights["Head"] = weights.get("Head", 0.0) + w_core * w_head
                else:
                    # Pelvis blend at groin -> Thigh -> Shin -> Foot
                    w_leg = smoothstep(pelvis_z + 0.02 * H, pelvis_z - 0.055 * H, z) * smoothstep(0.005 * H, 0.035 * H, ay)
                    w_shin_all = smoothstep(knee_z + 0.032 * H, knee_z - 0.032 * H, z)
                    w_foot = smoothstep(ankle_z + 0.024 * H, ankle_z - 0.020 * H, z)
                    w_pelv = 1.0 - w_leg
                    if w_pelv > 0.005: weights["Pelvis"] = weights.get("Pelvis", 0.0) + w_core * w_pelv
                    if w_leg * (1.0 - w_shin_all) > 0.005:
                        weights[f"Thigh_{side}"] = w_core * w_leg * (1.0 - w_shin_all)
                    if w_leg * w_shin_all * (1.0 - w_foot) > 0.005:
                        weights[f"Shin_{side}"] = w_core * w_leg * w_shin_all * (1.0 - w_foot)
                    if w_leg * w_shin_all * w_foot > 0.005:
                        weights[f"Foot_{side}"] = w_core * w_leg * w_shin_all * w_foot

            tot = sum(weights.values())
            if tot > 1e-5:
                for bn, w in weights.items():
                    if w > 0.002:
                        vgroups[bn].add([v.index], w / tot, "REPLACE")
            else:
                vgroups["Spine"].add([v.index], 1.0, "REPLACE")

        mod = obj.modifiers.new("RigDeform", "ARMATURE")
        mod.object = rig_obj
        mod.use_deform_preserve_volume = True

    # Log non-zero vertex counts per bone group so we NEVER silently zero-weight a limb!
    for obj in meshes:
        if obj.type == "MESH":
            counts = {bn: 0 for bn in bone_names}
            for v in obj.data.vertices:
                for g in v.groups:
                    if g.weight > 0.15:
                        counts[obj.vertex_groups[g.group].name] += 1
            print(f"  [TROOPER-RIG] vweights({obj.name}): " + ", ".join(f"{k}={v}" for k, v in counts.items() if v > 0))
            break

    return rig_obj, {"H": H, "z0": z0, "sh_y": sh_y, "sh_z": sh_z, "hip_y": hip_y, "ankle_z": ankle_z}


def solve_two_bone_ik(shoulder: Vector, target: Vector, l1: float, l2: float, pole: Vector) -> Vector:
    """Analytical 2-bone IK returning exact world-space elbow position."""
    to_t = target - shoulder
    dist = to_t.length
    max_d = max(l1 + l2 - 1e-4, 1e-4)
    min_d = abs(l1 - l2) + 1e-4
    d = max(min_d, min(max_d, dist))
    fwd = to_t.normalized() if dist > 1e-5 else Vector((1.0, 0.0, 0.0))
    # Pole vector orthogonalized to shoulder->target axis
    pole_dir = (pole - shoulder)
    pole_perp = pole_dir - fwd * pole_dir.dot(fwd)
    if pole_perp.length < 1e-5:
        pole_perp = Vector((0.0, 0.0, -1.0))
    else:
        pole_perp.normalize()
    cos_a = max(-1.0, min(1.0, (l1 * l1 + d * d - l2 * l2) / max(2.0 * l1 * d, 1e-5)))
    sin_a = math.sqrt(max(0.0, 1.0 - cos_a * cos_a))
    return shoulder + fwd * (l1 * cos_a) + pole_perp * (l1 * sin_a)


def set_bone_armature_xform(rig_obj, bone_name: str, loc_armature=(0.0, 0.0, 0.0), rot_deg_armature=(0.0, 0.0, 0.0)):
    """Set PoseBone translation & XYZ rotation strictly in ARMATURE axes (+X=fwd, +Y=left, +Z=up)!"""
    pb = rig_obj.pose.bones[bone_name]
    rest_rot = pb.bone.matrix_local.to_3x3()
    rest_rot_inv = rest_rot.inverted()
    # Bone-local translation corresponding to desired armature-space translation
    pb.location = rest_rot_inv @ Vector(loc_armature)
    # Bone-local rotation corresponding to desired armature-space XYZ Euler rotation
    rx, ry, rz = (math.radians(a) for a in rot_deg_armature)
    R_arm = Euler((rx, ry, rz), "XYZ").to_matrix()
    R_local = rest_rot_inv @ R_arm @ rest_rot
    pb.rotation_mode = "QUATERNION"
    pb.rotation_quaternion = R_local.to_quaternion()


def aim_pose_bone_world(rig_obj, bone_name: str, target_dir_armature: Vector):
    """Rotate a pose bone cleanly so its local +Y (tail axis) points along `target_dir_armature` in armature space!"""
    pb = rig_obj.pose.bones[bone_name]
    bpy.context.view_layer.update()
    # Current bone +Y axis in armature space
    cur_dir = (pb.matrix.to_3x3() @ Vector((0.0, 1.0, 0.0))).normalized()
    tgt = target_dir_armature.normalized()
    q_delta = cur_dir.rotation_difference(tgt)
    # Apply delta in armature space via parent transform
    parent_rot = pb.parent.matrix.to_3x3() if pb.parent else Matrix.Identity(3)
    rest_rot = pb.bone.matrix_local.to_3x3()
    rest_parent_rot = pb.parent.bone.matrix_local.to_3x3() if pb.parent else Matrix.Identity(3)
    desired_world_rot = q_delta.to_matrix() @ pb.matrix.to_3x3()
    # pb.matrix = parent_matrix @ rest_local_delta @ basis_rot  -> solve basis_rot cleanly!
    rest_rel = rest_parent_rot.inverted() @ rest_rot
    basis_rot = (parent_rot @ rest_rel).inverted() @ desired_world_rot
    pb.rotation_mode = "QUATERNION"
    pb.rotation_quaternion = basis_rot.to_quaternion()
    bpy.context.view_layer.update()


def pose_trooper_frame(rig_obj, pose_style: str, anim_idx: int, anim_frames: int, rig_info: dict | None = None):
    """
    Pose the rigged AEGIS trooper using exact analytical 2-bone IK for BOTH arms AND legs!
    Supports dynamic N-frame NEON ORDER infantry state machine (default 10 frames):
      anim 0               = tactical ready idle (planted combat stance)
      anim 1..(N-2)        = 8-frame athletic tactical sprint (grounded 2-bone leg IK + boot roll!)
      anim N-1             = braced firing / recoil stance
    """
    pb = rig_obj.pose.bones
    for b in pb:
        b.rotation_mode = "XYZ"
        b.rotation_euler = (0.0, 0.0, 0.0)
        b.location = (0.0, 0.0, 0.0)

    def set_rot(name, rx_deg, ry_deg, rz_deg):
        if name in pb:
            set_bone_armature_xform(rig_obj, name, (0.0, 0.0, 0.0), (rx_deg, ry_deg, rz_deg))

    info = rig_info or {}
    H = info.get("H", 1.25)
    z0 = info.get("z0", 0.0)
    hip_y = info.get("hip_y", 0.085 * H)
    ankle_z = info.get("ankle_z", z0 + 0.08 * H)

    spine_yaw = -16.0 if pose_style in ("rifle", "shoulder") else -12.0
    spine_pitch = 6.0 if pose_style != "shoulder" else -4.0

    def solve_human_leg_ik(side: str, foot_x: float, foot_z_lift: float, foot_pitch_deg: float):
        sign_y = +1.0 if side == "L" else -1.0
        th = pb[f"Thigh_{side}"]
        sh = pb[f"Shin_{side}"]
        hip_pos = th.head.copy()
        l1 = th.bone.length
        l2 = sh.bone.length
        tgt = Vector((foot_x, sign_y * hip_y, ankle_z + foot_z_lift))
        # Clamp within comfortable human reach so knee always keeps slight athletic bend!
        to_t = tgt - hip_pos
        max_reach = (l1 + l2) * 0.985
        if to_t.length > max_reach:
            tgt = hip_pos + to_t.normalized() * max_reach
        # Forward knee pole (+X) so human knees bend forward cleanly!
        pole = hip_pos + Vector((+0.9 * H, sign_y * 0.04 * H, -0.25 * H))
        knee_pos = solve_two_bone_ik(hip_pos, tgt, l1, l2, pole)
        aim_pose_bone_world(rig_obj, f"Thigh_{side}", knee_pos - hip_pos)
        sh_head = pb[f"Shin_{side}"].head.copy()
        aim_pose_bone_world(rig_obj, f"Shin_{side}", tgt - sh_head)
        if f"Foot_{side}" in pb:
            pr = math.radians(foot_pitch_deg)
            aim_pose_bone_world(rig_obj, f"Foot_{side}", Vector((math.cos(pr), 0.0, -math.sin(pr))))

    # 1. Pelvis, Spine, Head & Grounded 2-Bone Leg IK (all in exact ARMATURE world axes!)
    pelv_shift = Vector((0.0, 0.0, 0.0))
    if anim_idx == 0:
        # Tactical planted ready stance
        pelv_shift = Vector((0.0, 0.0, -0.025 * H))
        set_bone_armature_xform(rig_obj, "Pelvis", pelv_shift, (0.0, 0.0, 0.0))
        set_rot("Spine", 0.0, spine_pitch, spine_yaw)
        set_rot("Head",  0.0, -spine_pitch * 0.6, -spine_yaw)
        bpy.context.view_layer.update()
        solve_human_leg_ik("L", +0.10 * H, 0.0, 0.0)
        solve_human_leg_ik("R", -0.10 * H, 0.0, 0.0)
    elif anim_idx == anim_frames - 1 and anim_frames >= 6:
        # Braced firing / recoil kickback stance!
        pelv_shift = Vector((-0.02 * H, 0.0, -0.055 * H))
        set_bone_armature_xform(rig_obj, "Pelvis", pelv_shift, (0.0, 0.0, 0.0))
        set_rot("Spine", 0.0, spine_pitch - 7.0, spine_yaw - 4.0)
        set_rot("Head",  0.0, -(spine_pitch - 7.0) * 0.5, -(spine_yaw - 4.0))
        bpy.context.view_layer.update()
        solve_human_leg_ik("L", +0.16 * H, 0.0, 0.0)
        solve_human_leg_ik("R", -0.17 * H, 0.0, 6.0)
    else:
        run_steps = max(anim_frames - 2, 1) if anim_frames >= 6 else max(anim_frames - 1, 1)
        u = ((anim_idx - 1) / float(run_steps)) % 1.0  # u=0: L foot strike, u=0.5: R foot strike
        step_u = (u * 2.0) % 1.0
        # Crisp athletic sprint pelvis bounce (compresses slightly on foot strike, springs up in flight!)
        pelv_dz = (-0.042 * math.cos(2.0 * math.pi * step_u - 0.5) - 0.015) * H
        pelv_dy = 0.022 * H * math.sin(2.0 * math.pi * u)
        pelv_shift = Vector((0.0, pelv_dy, pelv_dz))
        set_bone_armature_xform(
            rig_obj, "Pelvis", pelv_shift,
            (-4.0 * math.sin(2.0 * math.pi * u), 5.0, 10.0 * math.cos(2.0 * math.pi * u)),
        )
        # Athletic forward tactical sprint lean + counter-shoulder rotation
        run_yaw = spine_yaw - 12.0 * math.cos(2.0 * math.pi * u)
        run_pitch = spine_pitch + 12.0 + 3.0 * math.sin(2.0 * math.pi * step_u)
        set_rot("Spine", 0.0, run_pitch, run_yaw)
        set_rot("Head",  0.0, -run_pitch * 0.65, -run_yaw * 0.85)
        bpy.context.view_layer.update()

        stride_x = 0.30 * H
        lift_z = 0.20 * H
        duty = 0.44  # Athletic sprint: brisk ground contact + high back-kick recovery!
        for side, u_off in (("L", 0.0), ("R", 0.5)):
            ul = (u + u_off) % 1.0
            if ul < duty:
                s = ul / duty
                fx = stride_x * (1.0 - 2.0 * s)
                fz = 0.0
                fpitch = 0.0 if s < 0.72 else 22.0 * ((s - 0.72) / 0.28)
            else:
                s = (ul - duty) / (1.0 - duty)
                ss = s * s * (3.0 - 2.0 * s)
                fx = stride_x * (-1.0 + 2.0 * ss)
                # High rear heel-kick peaking early-mid recovery (readable scissor legs!)
                fz = lift_z * (math.sin(math.pi * s) ** 0.85) * (1.15 - 0.30 * s)
                fpitch = 28.0 * (1.0 - s) - 10.0 * s
            solve_human_leg_ik(side, fx, fz, fpitch)

    bpy.context.view_layer.update()

    # 2. Analytical 2-Bone Arm IK locking BOTH hands cleanly onto weapon pistol-grip & foregrip!
    if pose_style == "rifle":
        base_r = Vector((0.20 * H, -0.09 * H, 0.61 * H))
        base_l = Vector((0.35 * H,  0.02 * H, 0.63 * H))
        pole_r = Vector((0.02 * H, -0.45 * H, 0.42 * H))
        pole_l = Vector((0.08 * H,  0.45 * H, 0.44 * H))
    elif pose_style == "sniper":
        base_r = Vector((0.18 * H, -0.10 * H, 0.63 * H))
        base_l = Vector((0.38 * H,  0.00 * H, 0.64 * H))
        pole_r = Vector((0.00 * H, -0.46 * H, 0.44 * H))
        pole_l = Vector((0.10 * H,  0.42 * H, 0.44 * H))
    elif pose_style in ("heavy", "flamer"):
        base_r = Vector((0.18 * H, -0.10 * H, 0.56 * H))
        base_l = Vector((0.36 * H,  0.00 * H, 0.54 * H))
        pole_r = Vector((0.00 * H, -0.46 * H, 0.40 * H))
        pole_l = Vector((0.05 * H,  0.46 * H, 0.42 * H))
    elif pose_style == "shield":
        # Left arm braces tower/slag shield out front (+Y/+X); right hand fires breaching shotgun/carbine around edge!
        base_r = Vector((0.24 * H, -0.16 * H, 0.61 * H))
        base_l = Vector((0.28 * H,  0.18 * H, 0.59 * H))
        pole_r = Vector((0.02 * H, -0.46 * H, 0.44 * H))
        pole_l = Vector((0.04 * H,  0.48 * H, 0.44 * H))
    elif pose_style == "staff":
        # Right hand grips psy-lance upright/angled forward; left hand braced forward-low!
        base_r = Vector((0.24 * H, -0.14 * H, 0.66 * H))
        base_l = Vector((0.22 * H,  0.10 * H, 0.56 * H))
        pole_r = Vector((0.02 * H, -0.46 * H, 0.46 * H))
        pole_l = Vector((0.04 * H,  0.44 * H, 0.42 * H))
    else:  # "shoulder" (guided missile launcher!)
        base_r = Vector((0.20 * H, -0.16 * H, 0.72 * H))
        base_l = Vector((0.32 * H, -0.10 * H, 0.74 * H))
        pole_r = Vector((0.04 * H, -0.48 * H, 0.52 * H))
        pole_l = Vector((0.14 * H,  0.38 * H, 0.52 * H))

    # Shift grip targets smoothly with Pelvis height/sway so arms stay locked onto weapon during sprint bob!
    tgt_r = base_r + pelv_shift
    tgt_l = base_l + pelv_shift
    pole_r = pole_r + pelv_shift
    pole_l = pole_l + pelv_shift

    for side, tgt, pole in (("R", tgt_r, pole_r), ("L", tgt_l, pole_l)):
        ua = pb[f"UpperArm_{side}"]
        fa = pb[f"Forearm_{side}"]
        sh_pos = ua.head.copy()
        l1 = ua.bone.length
        l2 = fa.bone.length
        elb_pos = solve_two_bone_ik(sh_pos, tgt, l1, l2, pole)
        aim_pose_bone_world(rig_obj, f"UpperArm_{side}", elb_pos - sh_pos)
        fa_head = pb[f"Forearm_{side}"].head.copy()
        aim_pose_bone_world(rig_obj, f"Forearm_{side}", tgt - fa_head)

    bpy.context.view_layer.update()
    return pelv_shift


def _dist_point_seg(p: Vector, a: Vector, b: Vector) -> float:
    ab = b - a
    ab_len2 = ab.length_squared
    if ab_len2 < 1e-8:
        return (p - a).length
    t = max(0.0, min(1.0, (p - a).dot(ab) / ab_len2))
    return (p - (a + ab * t)).length


def mech_pelvis_motion(u: float, H: float):
    """
    Exact heavy 60-ton mech pelvis kinematics at walk cycle phase u in [0, 1):
      u = 0.0 -> Left claw foot stomp contact
      u = 0.5 -> Right claw foot stomp contact
    Returns (pelvis_dy, pelvis_dz, roll_deg, yaw_deg).
    NOTE: Keep in sync with `mech_stomp_bob` in src/render/framebuffer.rs so the
    independently rotating upper torso stays 100% bolted to the moving waist bearing!
    """
    step_u = (u * 2.0) % 1.0
    # Asymmetric heavy hydraulic shock compression right after each foot impact + mid-stance heave!
    pelvis_dz = (-0.048 * math.cos(2.0 * math.pi * step_u - 0.65) - 0.018 * math.sin(4.0 * math.pi * step_u)) * H
    # Lateral weight transfer over the planted supporting leg!
    pelvis_dy = 0.042 * H * math.sin(2.0 * math.pi * u)
    # Subtle chassis roll down toward swinging leg + leading hip yaw twist
    roll_deg = -5.0 * math.sin(2.0 * math.pi * u)
    yaw_deg = 7.0 * math.cos(2.0 * math.pi * u)
    return pelvis_dy, pelvis_dz, roll_deg, yaw_deg


def build_walker_leg_armature(legs_root, meshes):
    """
    Auto-profile a bipedal mech legs .glb and build an EXACT mechanical Armature matching its
    true physical joints:
      - Reverse-joint digitigrade (e.g. Gorgon, Strider): Pelvis + Thigh -> MidLeg -> Shin -> Foot (9 bones)
      - Forward-knee humanoid/dreadnought: Pelvis + Thigh -> Shin -> Foot (7 bones)
    Assigns tight mechanical joint weights (100% rigid waist ring & claw feet!) so steel pistons
    hinge cleanly with zero rubbery shearing.
    """
    min_v, max_v = world_bbox(meshes)
    z0 = min_v.z
    H = max(max_v.z - min_v.z, 1e-4)
    half_y = max(abs(min_v.y), abs(max_v.y), H * 0.35)

    # Sample Left-leg vertices across 10 vertical slices to locate the EXACT physical knee/hock/ankle!
    deps = bpy.context.evaluated_depsgraph_get()
    l_pts = []
    for obj in meshes:
        if obj.type != "MESH":
            continue
        eo = obj.evaluated_get(deps)
        mw = eo.matrix_world
        for v in eo.data.vertices:
            wp = mw @ v.co
            if wp.y > half_y * 0.12:
                l_pts.append(wp)

    def slice_mean(f0, f1, fallback_x, fallback_y, fallback_z):
        za, zb = z0 + f0 * H, z0 + f1 * H
        sl = [p for p in l_pts if za <= p.z < zb and p.y > half_y * 0.25]
        if len(sl) < 12:
            return Vector((fallback_x, fallback_y, z0 + fallback_z * H))
        return Vector((
            sum(p.x for p in sl) / len(sl),
            sum(p.y for p in sl) / len(sl),
            sum(p.z for p in sl) / len(sl),
        ))

    p_hip   = slice_mean(0.70, 0.82, 0.00, half_y * 0.54, 0.76)
    p_hip.x = 0.0  # Hip axle sits cleanly along central transverse shaft
    p_hip.y = max(p_hip.y, half_y * 0.52)
    p_knee  = slice_mean(0.50, 0.64, +0.12 * H, half_y * 0.58, 0.57)
    p_hock  = slice_mean(0.28, 0.44, -0.14 * H, half_y * 0.58, 0.36)
    p_ankle = slice_mean(0.08, 0.18, +0.01 * H, half_y * 0.64, 0.13)

    is_digitigrade = (p_knee.x - p_hock.x) > 0.08 * H
    print(f"  [WALKER-RIG] digitigrade={is_digitigrade} H={H:.3f} hip={tuple(round(v,3) for v in p_hip)} "
          f"knee={tuple(round(v,3) for v in p_knee)} hock={tuple(round(v,3) for v in p_hock)} ankle={tuple(round(v,3) for v in p_ankle)}")

    arm_data = bpy.data.armatures.new("WalkerLegArmature")
    rig_obj = bpy.data.objects.new("WalkerLegRig", arm_data)
    bpy.context.scene.collection.objects.link(rig_obj)
    rig_obj.parent = legs_root

    bpy.context.view_layer.objects.active = rig_obj
    bpy.ops.object.mode_set(mode="EDIT")
    eb = arm_data.edit_bones

    def add_bone(name, head, tail, parent_name=None):
        b = eb.new(name)
        b.head = Vector(head)
        b.tail = Vector(tail)
        if parent_name:
            b.parent = eb[parent_name]
        return b

    add_bone("Pelvis", (0.0, 0.0, p_hip.z), (0.0, 0.0, max_v.z))
    leg_chains = {}
    for side, sy in (("L", +1.0), ("R", -1.0)):
        hp = Vector((p_hip.x,   sy * p_hip.y,   p_hip.z))
        kn = Vector((p_knee.x,  sy * p_knee.y,  p_knee.z))
        hk = Vector((p_hock.x,  sy * p_hock.y,  p_hock.z))
        ak = Vector((p_ankle.x, sy * p_ankle.y, p_ankle.z))
        ft = Vector((p_ankle.x + 0.24 * H, sy * p_ankle.y, z0 + 0.04 * H))
        if is_digitigrade:
            add_bone(f"Thigh_{side}",  hp, kn, "Pelvis")
            add_bone(f"MidLeg_{side}", kn, hk, f"Thigh_{side}")
            add_bone(f"Shin_{side}",   hk, ak, f"MidLeg_{side}")
            add_bone(f"Foot_{side}",   ak, ft, f"Shin_{side}")
            leg_chains[side] = [
                (f"Thigh_{side}",  hp, kn),
                (f"MidLeg_{side}", kn, hk),
                (f"Shin_{side}",   hk, ak),
                (f"Foot_{side}",   ak, ft),
            ]
        else:
            add_bone(f"Thigh_{side}", hp, kn, "Pelvis")
            add_bone(f"Shin_{side}",  kn, ak, f"Thigh_{side}")
            add_bone(f"Foot_{side}",  ak, ft, f"Shin_{side}")
            leg_chains[side] = [
                (f"Thigh_{side}", hp, kn),
                (f"Shin_{side}",  kn, ak),
                (f"Foot_{side}",  ak, ft),
            ]
    bpy.ops.object.mode_set(mode="OBJECT")

    bone_names = ["Pelvis"] + [bn for ch in leg_chains.values() for bn, _, _ in ch]

    def smoothstep(e0, e1, x):
        if e0 > e1:
            return 1.0 - smoothstep(e1, e0, x)
        t = max(0.0, min(1.0, (x - e0) / max(e1 - e0, 1e-5)))
        return t * t * (3.0 - 2.0 * t)

    hip_inner_y = p_hip.y * 0.62
    sigma = 0.048 * H  # Tight mechanical hinge falloff so steel armor plates stay rigid!
    for obj in meshes:
        if obj.type != "MESH":
            continue
        vgroups = {bn: obj.vertex_groups.new(name=bn) for bn in bone_names}
        mw = obj.matrix_world
        for v in obj.data.vertices:
            pw = mw @ v.co
            z, y = pw.z, pw.y
            ay = abs(y)
            side = "L" if y >= 0.0 else "R"

            # Central pelvis block + circular waist bearing ring stay 100% rigid on Pelvis!
            w_leg = smoothstep(hip_inner_y - 0.03 * H, hip_inner_y + 0.045 * H, ay) * smoothstep(p_hip.z + 0.07 * H, p_hip.z - 0.03 * H, z)
            w_pelv = 1.0 - w_leg

            weights = {}
            if w_pelv > 0.005:
                weights["Pelvis"] = w_pelv

            if w_leg > 0.005:
                # Below ankle stays 100% rigid on Foot so heavy claw pads never bend!
                w_foot_hard = smoothstep(p_ankle.z + 0.025 * H, p_ankle.z - 0.025 * H, z)
                if w_foot_hard > 0.99:
                    weights[f"Foot_{side}"] = w_leg
                else:
                    # Softmin distance weighting to the actual physical bone segments of this leg!
                    chain = leg_chains[side]
                    dists = [(bn, _dist_point_seg(pw, a, b)) for bn, a, b in chain]
                    d_min = min(d for _, d in dists)
                    raw = [(bn, math.exp(-((d - d_min) / sigma) ** 2)) for bn, d in dists]
                    # Blend hard foot lock cleanly near ankle
                    rs = sum(w for _, w in raw)
                    for bn, w in raw:
                        ww = (w / max(rs, 1e-6)) * (1.0 - w_foot_hard)
                        if bn == f"Foot_{side}":
                            ww += w_foot_hard
                        if w_leg * ww > 0.004:
                            weights[bn] = weights.get(bn, 0.0) + w_leg * ww

            tot = sum(weights.values())
            if tot > 1e-5:
                for bn, w in weights.items():
                    if w > 0.002:
                        vgroups[bn].add([v.index], w / tot, "REPLACE")
            else:
                vgroups["Pelvis"].add([v.index], 1.0, "REPLACE")

        mod = obj.modifiers.new("WalkerRigDeform", "ARMATURE")
        mod.object = rig_obj
        mod.use_deform_preserve_volume = True

    # Log vertex weights per bone so we confirm every mechanical segment is cleanly rigged!
    for obj in meshes:
        if obj.type == "MESH":
            counts = {bn: 0 for bn in bone_names}
            for v in obj.data.vertices:
                for g in v.groups:
                    if g.weight > 0.15:
                        counts[obj.vertex_groups[g.group].name] += 1
            print(f"  [WALKER-RIG] vweights({obj.name}): " + ", ".join(f"{k}={v}" for k, v in counts.items() if v > 0))
            break

    rig_info = {
        "H": H,
        "z0": z0,
        "is_digitigrade": is_digitigrade,
        "p_hip": p_hip,
        "p_knee": p_knee,
        "p_hock": p_hock,
        "p_ankle": p_ankle,
    }
    return rig_obj, rig_info


def pose_walker_frame(rig_obj, anim_idx: int, anim_frames: int, rig_info: dict):
    """
    True 60-ton heavy mechanical walk cycle with exact analytical IK & grounded flat claw feet!
      anim 0          = planted heavy combat idle
      anim 1..(N-1)   = continuous heavy stomp cycle (56% double-support stance + 44% high hydraulic lift!)
    Returns (pelvis_dy, pelvis_dz) in world units so upper torso stays 100% bolted to the waist ring!
    """
    pb = rig_obj.pose.bones
    for b in pb:
        b.rotation_mode = "XYZ"
        b.rotation_euler = (0.0, 0.0, 0.0)
        b.location = (0.0, 0.0, 0.0)

    H = rig_info["H"]
    is_digi = rig_info["is_digitigrade"]
    p_ankle = rig_info["p_ankle"]
    if anim_idx == 0 or anim_frames <= 1:
        bpy.context.view_layer.update()
        return 0.0, 0.0

    walk_n = max(anim_frames - 1, 1)
    u = ((anim_idx - 1) / float(walk_n)) % 1.0  # 0.0 = L stomp contact, 0.5 = R stomp contact

    # 1. Heavy hydraulic Pelvis weight-shift, shock-absorber drop, roll & hip twist (in exact ARMATURE axes!)
    pelv_dy, pelv_dz, roll_deg, yaw_deg = mech_pelvis_motion(u, H)
    set_bone_armature_xform(rig_obj, "Pelvis", (0.0, pelv_dy, pelv_dz), (roll_deg, 0.0, yaw_deg))
    bpy.context.view_layer.update()

    # 2. Grounded Foot-Target IK for both heavy legs!
    stride_x = 0.36 * H   # Bold, unmistakable forward/back mech stride!
    lift_z   = 0.25 * H   # High hydraulic foot clearance off the mud!
    duty     = 0.56       # >50% stance duty cycle = true heavy double-support overlap!

    for side, sy, u_off in (("L", +1.0, 0.0), ("R", -1.0, 0.5)):
        ul = (u + u_off) % 1.0
        if ul < duty:
            # STANCE PHASE: heavy claw locked flat at Z=0 sliding steadily backward (+stride -> -stride)
            s = ul / duty
            fx = p_ankle.x + stride_x * (1.0 - 2.0 * s)
            fz = 0.0
            foot_pitch = 0.0 if s < 0.86 else 10.0 * ((s - 0.86) / 0.14)
        else:
            # SWING PHASE: sharp hydraulic lift, forward drive, then heavy stomp drop!
            s = (ul - duty) / (1.0 - duty)
            ss = s * s * (3.0 - 2.0 * s)
            fx = p_ankle.x + stride_x * (-1.0 + 2.0 * ss)
            # Peaks early-mid swing and drops with weight on the final 20% stomp!
            fz = lift_z * (math.sin(math.pi * s) ** 0.80)
            # Heavy toe droop during lift, leveling just before stomp impact
            foot_pitch = 18.0 * math.sin(math.pi * s) * (1.0 - 0.75 * s) - 6.0 * max(0.0, s - 0.72) / 0.28

        # Slight outward clearance during swing so heavy armor plates never clip each other
        fy = sy * (p_ankle.y + (0.025 * H if fz > 0.01 else 0.0))
        ankle_tgt = Vector((fx, fy, p_ankle.z + fz))

        if is_digi:
            # Step A: Aim upper Thigh forward/up during stride lift, back during push-off!
            stride_norm = (fx - p_ankle.x) / max(stride_x, 1e-4)  # -1..+1
            lift_norm = fz / max(lift_z, 1e-4)                    # 0..1
            th_b = pb[f"Thigh_{side}"]
            rest_dir = (th_b.bone.tail_local - th_b.bone.head_local).normalized()
            thigh_pitch_rad = math.radians(-22.0 * stride_norm - 24.0 * lift_norm)
            desired_th_dir = Euler((0.0, thigh_pitch_rad, 0.0), "XYZ").to_matrix() @ rest_dir
            aim_pose_bone_world(rig_obj, f"Thigh_{side}", desired_th_dir)

            # Step B: Exact 2-Bone Analytical IK from Front Knee -> Rear Reverse-Joint Hock -> Ankle Target!
            mid_b = pb[f"MidLeg_{side}"]
            shn_b = pb[f"Shin_{side}"]
            knee_pos = mid_b.head.copy()
            l1 = mid_b.bone.length
            l2 = shn_b.bone.length
            to_t = ankle_tgt - knee_pos
            max_r = (l1 + l2) * 0.975
            if to_t.length > max_r:
                ankle_tgt = knee_pos + to_t.normalized() * max_r
            # Rearward pole (-X) preserves the signature reverse-joint chicken-walker hock bend!
            rear_pole = knee_pos + Vector((-1.0 * H, sy * 0.03 * H, -0.15 * H))
            hock_pos = solve_two_bone_ik(knee_pos, ankle_tgt, l1, l2, rear_pole)
            aim_pose_bone_world(rig_obj, f"MidLeg_{side}", hock_pos - knee_pos)
            shn_head = pb[f"Shin_{side}"].head.copy()
            aim_pose_bone_world(rig_obj, f"Shin_{side}", ankle_tgt - shn_head)
        else:
            # Standard forward-knee heavy mech (2-bone IK from Hip -> Forward Knee -> Ankle!)
            th_b = pb[f"Thigh_{side}"]
            shn_b = pb[f"Shin_{side}"]
            hip_pos = th_b.head.copy()
            l1 = th_b.bone.length
            l2 = shn_b.bone.length
            to_t = ankle_tgt - hip_pos
            max_r = (l1 + l2) * 0.975
            if to_t.length > max_r:
                ankle_tgt = hip_pos + to_t.normalized() * max_r
            fwd_pole = hip_pos + Vector((+1.0 * H, sy * 0.03 * H, -0.15 * H))
            knee_pos = solve_two_bone_ik(hip_pos, ankle_tgt, l1, l2, fwd_pole)
            aim_pose_bone_world(rig_obj, f"Thigh_{side}", knee_pos - hip_pos)
            shn_head = pb[f"Shin_{side}"].head.copy()
            aim_pose_bone_world(rig_obj, f"Shin_{side}", ankle_tgt - shn_head)

        # Step C: Level/tilt heavy claw foot parallel to ground on stance!
        pr = math.radians(foot_pitch)
        aim_pose_bone_world(rig_obj, f"Foot_{side}", Vector((math.cos(pr), 0.0, -math.sin(pr))))

    bpy.context.view_layer.update()
    return pelv_dy, pelv_dz


def build_quad_walker_armature(legs_root, meshes):
    """
    Auto-profile a 4-legged quad/spider mech lower chassis (.glb) and build a 13-bone mechanical
    Quad Armature (Pelvis + Upper/Lower/Foot for FL, FR, RL, RR) preserving the circular waist ring!
    """
    min_v, max_v = world_bbox(meshes)
    z0 = min_v.z
    H = max(max_v.z - min_v.z, 1e-4)
    rad_xy = max(abs(min_v.x), abs(max_v.x), abs(min_v.y), abs(max_v.y), H * 0.5)

    deps = bpy.context.evaluated_depsgraph_get()
    q_pts = {"FL": [], "FR": [], "RL": [], "RR": []}
    for obj in meshes:
        if obj.type != "MESH":
            continue
        eo = obj.evaluated_get(deps)
        mw = eo.matrix_world
        for v in eo.data.vertices:
            wp = mw @ v.co
            if math.hypot(wp.x, wp.y) > rad_xy * 0.30 and wp.z < z0 + 0.80 * H:
                key = ("F" if wp.x >= 0.0 else "R") + ("L" if wp.y >= 0.0 else "R")
                q_pts[key].append(wp)

    arm_data = bpy.data.armatures.new("QuadWalkerArmature")
    rig_obj = bpy.data.objects.new("QuadWalkerRig", arm_data)
    bpy.context.scene.collection.objects.link(rig_obj)
    rig_obj.parent = legs_root

    bpy.context.view_layer.objects.active = rig_obj
    bpy.ops.object.mode_set(mode="EDIT")
    eb = arm_data.edit_bones

    def add_bone(name, head, tail, parent_name=None):
        b = eb.new(name)
        b.head = Vector(head)
        b.tail = Vector(tail)
        if parent_name:
            b.parent = eb[parent_name]
        return b

    hip_z = z0 + 0.68 * H
    add_bone("Pelvis", (0.0, 0.0, hip_z), (0.0, 0.0, max_v.z))
    leg_chains = {}
    leg_info = {}
    for qk, (sx, sy) in (("FL", (+1, +1)), ("FR", (+1, -1)), ("RL", (-1, +1)), ("RR", (-1, -1))):
        pts = q_pts[qk]
        if len(pts) >= 20:
            foot_pts = [p for p in pts if p.z < z0 + 0.18 * H] or pts
            knee_pts = [p for p in pts if z0 + 0.45 * H <= p.z <= z0 + 0.82 * H] or pts
            p_foot = Vector((sum(p.x for p in foot_pts)/len(foot_pts), sum(p.y for p in foot_pts)/len(foot_pts), z0 + 0.12 * H))
            p_knee = Vector((sum(p.x for p in knee_pts)/len(knee_pts), sum(p.y for p in knee_pts)/len(knee_pts), z0 + 0.64 * H))
            p_hip  = Vector((p_knee.x * 0.45, p_knee.y * 0.45, hip_z))
        else:
            p_hip  = Vector((sx * rad_xy * 0.30, sy * rad_xy * 0.30, hip_z))
            p_knee = Vector((sx * rad_xy * 0.68, sy * rad_xy * 0.68, z0 + 0.62 * H))
            p_foot = Vector((sx * rad_xy * 0.85, sy * rad_xy * 0.85, z0 + 0.12 * H))
        out_dir = Vector((p_foot.x, p_foot.y, 0.0)).normalized()
        p_toe = p_foot + out_dir * (0.16 * H) - Vector((0.0, 0.0, 0.07 * H))
        add_bone(f"Upper_{qk}", p_hip, p_knee, "Pelvis")
        add_bone(f"Lower_{qk}", p_knee, p_foot, f"Upper_{qk}")
        add_bone(f"Foot_{qk}",  p_foot, p_toe, f"Lower_{qk}")
        leg_chains[qk] = [
            (f"Upper_{qk}", p_hip, p_knee),
            (f"Lower_{qk}", p_knee, p_foot),
            (f"Foot_{qk}",  p_foot, p_toe),
        ]
        leg_info[qk] = {"hip": p_hip, "knee": p_knee, "foot": p_foot, "out_dir": out_dir}
    bpy.ops.object.mode_set(mode="OBJECT")

    bone_names = ["Pelvis"] + [bn for ch in leg_chains.values() for bn, _, _ in ch]

    def smoothstep(e0, e1, x):
        if e0 > e1:
            return 1.0 - smoothstep(e1, e0, x)
        t = max(0.0, min(1.0, (x - e0) / max(e1 - e0, 1e-5)))
        return t * t * (3.0 - 2.0 * t)

    hub_r = rad_xy * 0.36
    sigma = 0.055 * H
    for obj in meshes:
        if obj.type != "MESH":
            continue
        vgroups = {bn: obj.vertex_groups.new(name=bn) for bn in bone_names}
        mw = obj.matrix_world
        for v in obj.data.vertices:
            pw = mw @ v.co
            r_xy = math.hypot(pw.x, pw.y)
            w_leg = smoothstep(hub_r - 0.05 * H, hub_r + 0.08 * H, r_xy) * smoothstep(z0 + 0.84 * H, z0 + 0.72 * H, pw.z)
            w_pelv = 1.0 - w_leg
            weights = {}
            if w_pelv > 0.005:
                weights["Pelvis"] = w_pelv
            if w_leg > 0.005:
                qk = ("F" if pw.x >= 0.0 else "R") + ("L" if pw.y >= 0.0 else "R")
                chain = leg_chains[qk]
                w_foot_hard = smoothstep(z0 + 0.15 * H, z0 + 0.10 * H, pw.z)
                dists = [(bn, _dist_point_seg(pw, a, b)) for bn, a, b in chain]
                d_min = min(d for _, d in dists)
                raw = [(bn, math.exp(-((d - d_min) / sigma) ** 2)) for bn, d in dists]
                rs = sum(w for _, w in raw)
                for bn, w in raw:
                    ww = (w / max(rs, 1e-6)) * (1.0 - w_foot_hard)
                    if bn == f"Foot_{qk}":
                        ww += w_foot_hard
                    if w_leg * ww > 0.004:
                        weights[bn] = weights.get(bn, 0.0) + w_leg * ww
            tot = sum(weights.values())
            if tot > 1e-5:
                for bn, w in weights.items():
                    if w > 0.002:
                        vgroups[bn].add([v.index], w / tot, "REPLACE")
            else:
                vgroups["Pelvis"].add([v.index], 1.0, "REPLACE")
        mod = obj.modifiers.new("QuadRigDeform", "ARMATURE")
        mod.object = rig_obj
        mod.use_deform_preserve_volume = True

    print(f"  [QUAD-RIG] H={H:.3f} rad_xy={rad_xy:.3f} 4-leg arachnid/crawler armature ready")
    return rig_obj, {"H": H, "z0": z0, "legs": leg_info}


def pose_quad_walker_frame(rig_obj, anim_idx: int, anim_frames: int, rig_info: dict):
    """Alternating diagonal 4-leg trot/spider-crawl cycle (FL+RR vs FR+RL) with grounded feet & subtle heave!"""
    pb = rig_obj.pose.bones
    for b in pb:
        b.rotation_mode = "XYZ"
        b.rotation_euler = (0.0, 0.0, 0.0)
        b.location = (0.0, 0.0, 0.0)

    H = rig_info["H"]
    if anim_idx == 0 or anim_frames <= 1:
        bpy.context.view_layer.update()
        return 0.0, 0.0

    walk_n = max(anim_frames - 1, 1)
    u = ((anim_idx - 1) / float(walk_n)) % 1.0
    step_u = (u * 2.0) % 1.0
    pelv_dz = (-0.028 * math.cos(2.0 * math.pi * step_u - 0.5) - 0.008 * math.sin(4.0 * math.pi * step_u)) * H
    pelv_dy = 0.020 * H * math.sin(2.0 * math.pi * u)
    set_bone_armature_xform(rig_obj, "Pelvis", (0.0, pelv_dy, pelv_dz), (-2.5 * math.sin(2.0 * math.pi * u), 0.0, 0.0))
    bpy.context.view_layer.update()

    stride_x = 0.24 * H
    lift_z = 0.22 * H
    duty = 0.56
    # Diagonal gait: FL & RR step together (u_off=0.0), FR & RL step together (u_off=0.5)!
    for qk, u_off in (("FL", 0.0), ("RR", 0.0), ("FR", 0.5), ("RL", 0.5)):
        li = rig_info["legs"][qk]
        ul = (u + u_off) % 1.0
        if ul < duty:
            s = ul / duty
            dx = stride_x * (1.0 - 2.0 * s)
            fz = 0.0
        else:
            s = (ul - duty) / (1.0 - duty)
            ss = s * s * (3.0 - 2.0 * s)
            dx = stride_x * (-1.0 + 2.0 * ss)
            fz = lift_z * (math.sin(math.pi * s) ** 0.82)
        tgt = Vector((li["foot"].x + dx, li["foot"].y, li["foot"].z + fz))
        up_b = pb[f"Upper_{qk}"]
        lo_b = pb[f"Lower_{qk}"]
        hip_pos = up_b.head.copy()
        l1, l2 = up_b.bone.length, lo_b.bone.length
        to_t = tgt - hip_pos
        max_r = (l1 + l2) * 0.975
        if to_t.length > max_r:
            tgt = hip_pos + to_t.normalized() * max_r
        # High outward spider-knee pole keeps arachnid knees arched upward!
        pole = hip_pos + li["out_dir"] * (0.65 * H) + Vector((0.0, 0.0, +0.95 * H))
        knee_pos = solve_two_bone_ik(hip_pos, tgt, l1, l2, pole)
        aim_pose_bone_world(rig_obj, f"Upper_{qk}", knee_pos - hip_pos)
        lo_head = pb[f"Lower_{qk}"].head.copy()
        aim_pose_bone_world(rig_obj, f"Lower_{qk}", tgt - lo_head)
        aim_pose_bone_world(rig_obj, f"Foot_{qk}", li["out_dir"])

    bpy.context.view_layer.update()
    return pelv_dy, pelv_dz


def build_procedural_biped_walk_state(meshes):
    """Capture rest vertex coordinates for procedural stride deformation on unrigged biped/walker GLBs."""
    state = []
    min_v, max_v = world_bbox(meshes)
    z0, z1 = min_v.z, max_v.z
    height = max(z1 - z0, 1e-4)
    cy = 0.5 * (min_v.y + max_v.y)
    for obj in meshes:
        if obj.type != "MESH":
            continue
        mesh = obj.data
        mw = obj.matrix_world.copy()
        mwi = mw.inverted()
        rest_local = [v.co.copy() for v in mesh.vertices]
        rest_world = [mw @ v.co for v in mesh.vertices]
        state.append((obj, mesh, mw, mwi, rest_local, rest_world, z0, height, cy))
    return state


def apply_procedural_biped_pose(walk_state, phase: float, stride_rad: float = 0.34, lift: float = 0.08, bob: float = 0.05, hip_frac: float = 0.65):
    """
    Smoothly animate left (+Y) and right (-Y) legs in opposite sinusoidal phase around the hip Z height.
    Works cleanly on any raw AI-generated walker-legs or infantry .glb mesh without requiring external Mixamo rigging!
    """
    s_l = math.sin(phase)
    s_r = math.sin(phase + math.pi)
    lift_l = max(0.0, math.cos(phase)) * lift
    lift_r = max(0.0, math.cos(phase + math.pi)) * lift
    bob_z = abs(math.sin(phase)) * bob

    for obj, mesh, mw, mwi, rest_local, rest_world, z0, height, cy in walk_state:
        hip_z = z0 + height * hip_frac
        verts = mesh.vertices
        for i, pw in enumerate(rest_world):
            # Weight 0 above hip, smoothly ramps to 1 toward feet
            t_leg = max(0.0, min(1.0, (hip_z - pw.z) / max(hip_z - z0, 1e-4)))
            # Smooth lateral separation between left (+Y) and right (-Y) leg
            dy = pw.y - cy
            side_w = max(-1.0, min(1.0, dy / max(height * 0.08, 1e-4)))
            if t_leg > 0.001 and abs(side_w) > 0.05:
                ang = (s_l if side_w > 0 else s_r) * stride_rad * t_leg * abs(side_w)
                foot_lift = (lift_l if side_w > 0 else lift_r) * (t_leg ** 1.3) * abs(side_w)
                dz = pw.z - hip_z
                dx = pw.x
                ca, sa = math.cos(ang), math.sin(ang)
                nx = dx * ca - dz * sa
                nz = hip_z + dx * sa + dz * ca + foot_lift + bob_z
                npw = Vector((nx, pw.y, max(z0, nz)))
                verts[i].co = mwi @ npw
            else:
                npw = Vector((pw.x, pw.y, pw.z + bob_z))
                verts[i].co = mwi @ npw
        mesh.update()


def restore_procedural_biped_pose(walk_state):
    for obj, mesh, mw, mwi, rest_local, rest_world, z0, height, cy in walk_state:
        for i, co in enumerate(rest_local):
            mesh.vertices[i].co = co
        mesh.update()


def postprocess_frame(src_png: Path, dst_png: Path, fw: int, fh: int, style: str = "neon"):
    """
    Downscale 2x supersampled Cycles frame with Lanczos + NEON ORDER finish:
      - Calibrate Cycles shadow-catcher opacity (~52% matching NEON ORDER buildings instead of heavy 85% black!)
      - Extract bright glowing diodes/visors/coils and add a REAL radiant neon bloom halo (RGB + soft halo alpha!)
      - Optional subtle 1px dark silhouette ink contour ('crisp_ink') + crisp Lanczos unsharp bite!
    """
    if style == "raw":
        subprocess.run(
            ["magick", str(src_png), "-filter", "Lanczos", "-resize", f"{fw}x{fh}!", f"PNG32:{dst_png}"],
            check=True,
        )
        return

    tmp_base = dst_png.with_suffix(".base.png")
    tmp_glow = dst_png.with_suffix(".glow.png")
    # Step 1: Soften cast shadow pixels to match NEON ORDER buildings (~54%) + crisp 2x Lanczos downscale + unsharp
    sh_mul = "0.62" if style == "synth_noir" else "0.54"
    subprocess.run([
        "magick", str(src_png),
        "-channel", "A", "-fx", f"(r+g+b)<0.03 ? a*{sh_mul} : a", "+channel",
        "-filter", "Lanczos", "-resize", f"{fw}x{fh}!",
        "-unsharp", "0x0.65+0.60+0.02",
        f"PNG32:{tmp_base}",
    ], check=True)

    # Step 2: Optional subtle 1px dark charcoal silhouette rim for 'crisp_ink' style
    if style == "crisp_ink":
        tmp_ink = dst_png.with_suffix(".ink.png")
        subprocess.run([
            "magick",
            "(", str(tmp_base), "-alpha", "extract", "-threshold", "70%",
                 "-morphology", "Dilate", "Diamond:1",
                 "-background", "#0B0E14", "-alpha", "shape",
                 "-channel", "A", "-evaluate", "multiply", "0.52", "+channel", ")",
            str(tmp_base), "-compose", "Over", "-composite",
            f"PNG32:{tmp_ink}",
        ], check=True)
        tmp_ink.replace(tmp_base)

    # Step 3: Surgically extract glowing diodes/visors/coils/optics/headlights (NEVER plain white ceramic armor!)
    glow_gain = {"neon": "1.65", "synth_noir": "2.35", "crisp_ink": "1.95"}.get(style, "1.65")
    glow_sigma = "3.2" if style != "synth_noir" else "4.4"
    subprocess.run([
        "magick", str(tmp_base),
        "-fx",
        "(((b>0.50 && g>0.48 && (b-r)>0.14) || "
        "(r>0.45 && b>0.42 && ((r+b)*0.5-g)>0.10) || "
        "(r>0.74 && g>0.42 && (r-b)>0.28) || "
        "(max(r,max(g,b))>0.95 && (max(r,max(g,b))-min(r,min(g,b)))>0.08)) && a>0.5) ? u : 0",
        "-alpha", "off",
        "-blur", f"0x{glow_sigma}",
        "-evaluate", "multiply", glow_gain,
        "(", "+clone", "-colorspace", "Gray", "-evaluate", "multiply", "1.65", ")",
        "-alpha", "off", "-compose", "CopyOpacity", "-composite",
        f"PNG32:{tmp_glow}",
    ], check=True)

    # Composite radiant neon glow OVER base sprite using Screen-like additive blend without crushing alpha!
    subprocess.run([
        "magick", str(tmp_base), str(tmp_glow), "-compose", "Plus", "-composite",
        f"PNG32:{dst_png}",
    ], check=True)

    tmp_base.unlink(missing_ok=True)
    tmp_glow.unlink(missing_ok=True)


def pack_sheet_and_gif(frame_paths, out_sheet: Path, cols: int, rows: int, fw: int, fh: int, out_gif: Path | None = None, style: str = "neon"):
    """Downscale 2x supersampled frames with Lanczos and pack into a crisp RGBA PNG/WebP sheet (and optional preview GIF)."""
    out_sheet.parent.mkdir(parents=True, exist_ok=True)
    tmp_dir = out_sheet.parent / f"_ds_{out_sheet.stem}"
    tmp_dir.mkdir(parents=True, exist_ok=True)
    ds_paths = [tmp_dir / f"f_{idx:04d}.png" for idx in range(len(frame_paths))]
    workers = max(1, min(os.cpu_count() or 4, 8))
    with ThreadPoolExecutor(max_workers=workers) as ex:
        futs = [
            ex.submit(postprocess_frame, fp, dp, fw, fh, style)
            for fp, dp in zip(frame_paths, ds_paths)
        ]
        for fut in futs:
            fut.result()

    # Assemble grid rows x cols cleanly
    row_imgs = []
    for r in range(rows):
        rp = tmp_dir / f"row_{r:02d}.png"
        slice_p = [str(p) for p in ds_paths[r * cols:(r + 1) * cols]]
        subprocess.run(["magick", *slice_p, "+append", f"PNG32:{rp}"], check=True)
        row_imgs.append(str(rp))
    subprocess.run(["magick", *row_imgs, "-append", f"PNG32:{out_sheet}"], check=True)
    webp_out = out_sheet.with_suffix(".webp")
    subprocess.run(
        ["magick", str(out_sheet), "-quality", "92", "-define", "webp:alpha-quality=96", str(webp_out)],
        check=True,
    )

    if out_gif is not None and ds_paths:
        # Build dark-slate background preview GIF so shadows & glowing cyan/magenta edges inspect clearly
        gif_frames = []
        for idx, dp in enumerate(ds_paths):
            gp = tmp_dir / f"g_{idx:04d}.png"
            subprocess.run(
                ["magick", "-size", f"{fw}x{fh}", "xc:#2D2926", str(dp), "-composite", str(gp)],
                check=True,
            )
            gif_frames.append(str(gp))
        subprocess.run(
            ["magick", "-delay", "10", "-loop", "0", *gif_frames, str(out_gif)],
            check=True,
        )

    # Cleanup temp downscale files
    for p in tmp_dir.iterdir():
        p.unlink()
    tmp_dir.rmdir()


def render_turntable_frames(
    root_obj,
    shadow_plane,
    cast_shadow: bool,
    facings: int,
    anim_frames: int,
    out_dir: Path,
    prefix: str,
    walk_state=None,
    walk_params=None,
    pose_fn=None,
):
    out_dir.mkdir(parents=True, exist_ok=True)
    shadow_plane.hide_render = not cast_shadow
    paths = []
    scene = bpy.context.scene
    for anim in range(anim_frames):
        if pose_fn is not None:
            pose_fn(anim, anim_frames)
        elif walk_state is not None and anim_frames > 1:
            phase = (anim / float(anim_frames)) * 2.0 * math.pi
            wp = walk_params or {}
            apply_procedural_biped_pose(
                walk_state,
                phase,
                stride_rad=wp.get("stride_rad", 0.34),
                lift=wp.get("lift", 0.08),
                bob=wp.get("bob", 0.04),
                hip_frac=wp.get("hip_frac", 0.65),
            )
        for f in range(facings):
            yaw = (f / float(facings)) * 2.0 * math.pi
            root_obj.rotation_euler = Euler((0.0, 0.0, yaw), "XYZ")
            bpy.context.view_layer.update()
            fp = out_dir / f"{prefix}_a{anim:02d}_f{f:02d}.png"
            scene.render.filepath = str(fp)
            bpy.ops.render.render(write_still=True)
            paths.append(fp)
    if walk_state is not None:
        restore_procedural_biped_pose(walk_state)
    root_obj.rotation_euler = Euler((0.0, 0.0, 0.0), "XYZ")
    return paths


def run_inspect_glb(glb_path: str, out_path: str, samples: int):
    clear_scene()
    setup_studio(256, 256, world_span=2.8, anchor_y_frac=0.68, samples=samples)
    pivot = bpy.data.objects.new("InspectPivot", None)
    bpy.context.scene.collection.objects.link(pivot)
    part, _, (bmin, bmax) = import_part_glb(glb_path, "InspectedPart", target_size=1.8, size_axis="max_xy", ground_z=0.0)
    part.parent = pivot
    print(f"[INSPECT] {glb_path} normalized bbox min={tuple(round(v,3) for v in bmin)} max={tuple(round(v,3) for v in bmax)}")

    tmp_dir = Path("/tmp/neon_inspect")
    tmp_dir.mkdir(parents=True, exist_ok=True)
    imgs = []
    for deg in (0, 90, 180, 270):
        pivot.rotation_euler = Euler((0.0, 0.0, math.radians(deg)), "XYZ")
        bpy.context.view_layer.update()
        fp = tmp_dir / f"ang_{deg:03d}.png"
        bpy.context.scene.render.filepath = str(fp)
        bpy.ops.render.render(write_still=True)
        # Composite onto mid-dark floor with label
        lp = tmp_dir / f"lbl_{deg:03d}.png"
        subprocess.run([
            "magick", "-size", "256x256", "xc:#30343C", str(fp), "-composite",
            "-gravity", "south", "-fill", "#FFFFFF", "-undercolor", "#000000AA",
            "-pointsize", "16", "-annotate", "+0+6", f"yaw_offset={deg} deg (+X right-down)",
            str(lp),
        ], check=True)
        imgs.append(str(lp))
    out_p = Path(out_path or "/tmp/inspect_glb.png")
    out_p.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["magick", *imgs, "+append", str(out_p)], check=True)
    print(f"[INSPECT] Saved 4-angle orientation sheet: {out_p}")


def build_synthetic_selftest_tank():
    """Create a procedural modular orange/crimson hull + separate turret to smoke-test Blender 5.3 Cycles baking."""
    def make_mat(name, rgba, metallic=0.35, roughness=0.45, emit_rgba=None, emit_str=0.0):
        m = bpy.data.materials.new(name)
        m.use_nodes = True
        bsdf = m.node_tree.nodes.get("Principled BSDF")
        bsdf.inputs["Base Color"].default_value = rgba
        bsdf.inputs["Metallic"].default_value = metallic
        bsdf.inputs["Roughness"].default_value = roughness
        if emit_rgba and emit_str > 0:
            bsdf.inputs["Emission Color"].default_value = emit_rgba
            bsdf.inputs["Emission Strength"].default_value = emit_str
        return m

    m_orange = make_mat("FerrumOrange", (0.76, 0.24, 0.08, 1.0), metallic=0.25, roughness=0.48)
    m_dark   = make_mat("TrackSteel",   (0.12, 0.12, 0.13, 1.0), metallic=0.75, roughness=0.52)
    m_amber  = make_mat("AmberOptic",   (1.0,  0.55, 0.08, 1.0), emit_rgba=(1.0, 0.55, 0.08, 1.0), emit_str=4.5)

    # Hull parent
    hull_root = bpy.data.objects.new("HullRoot", None)
    bpy.context.scene.collection.objects.link(hull_root)
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.0, 0.0, 0.30))
    body = bpy.context.active_object
    body.scale = (1.65, 1.05, 0.34)
    body.data.materials.append(m_orange)
    body.parent = hull_root

    for sy in (-0.54, 0.54):
        bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.0, sy, 0.18))
        tr = bpy.context.active_object
        tr.scale = (1.76, 0.24, 0.34)
        tr.data.materials.append(m_dark)
        tr.parent = hull_root

    # Turret ring collar
    bpy.ops.mesh.primitive_cylinder_add(radius=0.38, depth=0.08, location=(0.05, 0.0, 0.49))
    ring = bpy.context.active_object
    ring.data.materials.append(m_dark)
    ring.parent = hull_root

    # Turret parent (separate!)
    turret_root = bpy.data.objects.new("TurretRoot", None)
    bpy.context.scene.collection.objects.link(turret_root)
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.05, 0.0, 0.66))
    tbox = bpy.context.active_object
    tbox.scale = (0.84, 0.72, 0.28)
    tbox.data.materials.append(m_orange)
    tbox.parent = turret_root

    # 125mm barrel along +X
    bpy.ops.mesh.primitive_cylinder_add(radius=0.065, depth=1.25, location=(0.95, 0.0, 0.67), rotation=(0.0, math.radians(90.0), 0.0))
    bar = bpy.context.active_object
    bar.data.materials.append(m_dark)
    bar.parent = turret_root

    # Glowing optic cupola
    bpy.ops.mesh.primitive_cube_add(size=0.14, location=(0.18, 0.16, 0.84))
    opt = bpy.context.active_object
    opt.data.materials.append(m_amber)
    opt.parent = turret_root

    return hull_root, turret_root


def run_selftest(samples: int, supersample: int):
    t0 = time.time()
    out_dir = Path("/tmp/neon_blender_selftest")
    out_dir.mkdir(parents=True, exist_ok=True)

    fw, fh = 128, 128
    clear_scene()
    _, _, shadow_plane = setup_studio(fw * supersample, fh * supersample, world_span=2.85, anchor_y_frac=0.68, samples=samples)
    hull_root, turret_root = build_synthetic_selftest_tank()

    # 1. Bake 8-dir Hull ONLY (with shadow catcher)
    set_hierarchy_visibility(hull_root, True)
    set_hierarchy_visibility(turret_root, False)
    hull_frames = render_turntable_frames(hull_root, shadow_plane, True, facings=8, anim_frames=1, out_dir=out_dir / "raw", prefix="hull")

    # 2. Bake 8-dir Turret ONLY (no shadow catcher)
    set_hierarchy_visibility(hull_root, False)
    set_hierarchy_visibility(turret_root, True)
    turret_frames = render_turntable_frames(turret_root, shadow_plane, False, facings=8, anim_frames=1, out_dir=out_dir / "raw", prefix="turret")

    # 3. Pack sheets + composite check
    pack_sheet_and_gif(hull_frames, out_dir / "selftest_hull_sheet.png", cols=8, rows=1, fw=fw, fh=fh)
    pack_sheet_and_gif(turret_frames, out_dir / "selftest_turret_sheet.png", cols=8, rows=1, fw=fw, fh=fh)

    # Composite turret rotated +2 facings over hull to prove clean modular overlay!
    subprocess.run([
        "magick", "-size", f"{fw*8}x{fh}", "xc:#2D2926",
        str(out_dir / "selftest_hull_sheet.png"), "-composite",
        str(out_dir / "selftest_turret_sheet.png"), "-composite",
        str(out_dir / "selftest_combined_preview.png"),
    ], check=True)

    print(f"[SELFTEST OK] Baked 8-dir modular hull + turret in {time.time()-t0:.2f}s -> {out_dir / 'selftest_combined_preview.png'}")


def bake_recipe_unit(uid: str, cfg: dict, base_dir: Path, samples: int, supersample: int, preview_pose: bool = False, preview_walk: bool = False, style: str = "neon", body_only: bool = False):
    t0 = time.time()
    out_dir = base_dir / cfg.get("out_dir", f"assets/baked_3d/{uid}")
    out_dir.mkdir(parents=True, exist_ok=True)
    raw_dir = out_dir / "_raw"

    fw = int(cfg.get("frame_w", 128))
    fh = int(cfg.get("frame_h", 128))
    world_span = float(cfg.get("world_span", 2.8))
    anchor_y_frac = float(cfg.get("anchor_y_frac", 0.68))
    facings = int(cfg.get("facings", 16))
    anim_frames = int(cfg.get("anim_frames", 1))
    mode = cfg["mode"]  # "tank", "walker", or "infantry"

    clear_scene()
    _, _, shadow_plane = setup_studio(fw * supersample, fh * supersample, world_span, anchor_y_frac, samples=samples, style=style)

    body_pivot = bpy.data.objects.new("BodyPivot", None)
    bpy.context.scene.collection.objects.link(body_pivot)
    turret_pivot = None

    walk_state = None
    walk_params = cfg.get("walk_params", {})
    pose_fn = None

    def load_into(part_cfg, parent_pivot, name, dust_grounding=True):
        glb = base_dir / part_cfg["glb"]
        if not glb.exists():
            raise FileNotFoundError(f"Missing GLB for {uid}/{name}: {glb}")
        root, meshes, bbox = import_part_glb(
            str(glb),
            name=name,
            target_size=float(part_cfg.get("size", 2.0)),
            size_axis=part_cfg.get("size_axis", "max_xy"),
            yaw_offset_deg=float(part_cfg.get("yaw_offset_deg", 0.0)),
            pitch_offset_deg=float(part_cfg.get("pitch_offset_deg", 0.0)),
            roll_offset_deg=float(part_cfg.get("roll_offset_deg", 0.0)),
            ground_z=part_cfg.get("ground_z", 0.0),
            offset_xyz=tuple(part_cfg.get("offset_xyz", [0.0, 0.0, 0.0])),
            pivot_xy=tuple(part_cfg.get("pivot_xy", [0.0, 0.0])),
            mirror_y=bool(part_cfg.get("mirror_y", False)),
            auto_ring_pivot=str(part_cfg.get("auto_ring_pivot", "")),
            style=style,
            dust_grounding=dust_grounding,
        )
        root.parent = parent_pivot
        return root, meshes, bbox

    walker_legs_h = 0.0
    if mode == "tank":
        _, _, (hull_min, hull_max) = load_into(cfg["hull"], body_pivot, "TankHull", dust_grounding=True)
        if "deck" in cfg and cfg["deck"]:
            dcfg = dict(cfg["deck"])
            if dcfg.get("ground_z") is None:
                dcfg["ground_z"] = hull_max.z - float(dcfg.get("sink_z", 0.04))
            load_into(dcfg, body_pivot, "TankDeck", dust_grounding=False)
        if "turret" in cfg and cfg["turret"]:
            turret_pivot = bpy.data.objects.new("TurretPivot", None)
            bpy.context.scene.collection.objects.link(turret_pivot)
            tcfg = dict(cfg["turret"])
            if tcfg.get("ground_z") is None:
                tcfg["ground_z"] = hull_max.z - float(tcfg.get("sink_z", 0.04))
            _, _, (_, t_max) = load_into(tcfg, turret_pivot, "TankTurret", dust_grounding=False)
            if "dorsal" in cfg and cfg["dorsal"]:
                dcfg = dict(cfg["dorsal"])
                if dcfg.get("ground_z") is None:
                    dcfg["ground_z"] = t_max.z - float(dcfg.get("sink_z", 0.04))
                load_into(dcfg, turret_pivot, "TankDorsal", dust_grounding=False)

    elif mode == "walker":
        _, leg_meshes, (legs_min, legs_max) = load_into(cfg["legs"], body_pivot, "WalkerLegs", dust_grounding=True)
        walker_legs_h = float(legs_max.z - legs_min.z)
        legs_kind = cfg.get("legs_kind", "biped")
        if anim_frames > 1:
            if legs_kind == "quad":
                walker_rig, walker_rig_info = build_quad_walker_armature(body_pivot, leg_meshes)
                pose_fn = lambda a, n: pose_quad_walker_frame(walker_rig, a, n, walker_rig_info)
            else:
                walker_rig, walker_rig_info = build_walker_leg_armature(body_pivot, leg_meshes)
                pose_fn = lambda a, n: pose_walker_frame(walker_rig, a, n, walker_rig_info)
        turret_pivot = bpy.data.objects.new("WalkerUpperPivot", None)
        bpy.context.scene.collection.objects.link(turret_pivot)
        torso_cfg = dict(cfg["torso"])
        if torso_cfg.get("ground_z") is None:
            torso_cfg["ground_z"] = legs_max.z - float(torso_cfg.get("sink_z", 0.06))
        _, _, (t_min, t_max) = load_into(torso_cfg, turret_pivot, "WalkerTorso", dust_grounding=False)
        t_mid_z = 0.5 * (t_min.z + t_max.z)
        t_half_y = 0.5 * (t_max.y - t_min.y)
        for side_key, sign_y in (("pod_l", +1.0), ("pod_r", -1.0)):
            if side_key in cfg and cfg[side_key]:
                pcfg = dict(cfg[side_key])
                ox, oy, oz = pcfg.get("offset_xyz", [0.0, 0.0, 0.0])
                pcfg["ground_z"] = None
                pcfg["offset_xyz"] = [ox, sign_y * (t_half_y + oy), t_mid_z + oz]
                load_into(pcfg, turret_pivot, f"Walker_{side_key}", dust_grounding=False)
        if "dorsal" in cfg and cfg["dorsal"]:
            dcfg = dict(cfg["dorsal"])
            if dcfg.get("ground_z") is None:
                dcfg["ground_z"] = t_max.z - float(dcfg.get("sink_z", 0.05))
            load_into(dcfg, turret_pivot, "WalkerDorsal", dust_grounding=False)

    elif mode == "aircraft":
        # Airborne VTOL / Jet / UAV: floats cleanly with subtle hover bob & offset ground shadow!
        air_hover_z = float(cfg.get("hover_z", 0.35))
        acfg = dict(cfg["airframe"])
        acfg["ground_z"] = air_hover_z
        _, _, (a_min, a_max) = load_into(acfg, body_pivot, "Airframe", dust_grounding=False)
        if "dorsal" in cfg and cfg["dorsal"]:
            dcfg = dict(cfg["dorsal"])
            if dcfg.get("ground_z") is None:
                dcfg["ground_z"] = a_max.z - float(dcfg.get("sink_z", 0.04))
            load_into(dcfg, body_pivot, "AirDorsal", dust_grounding=False)
        for side_key, sign_y in (("pod_l", +1.0), ("pod_r", -1.0)):
            if side_key in cfg and cfg[side_key]:
                pcfg = dict(cfg[side_key])
                ox, oy, oz = pcfg.get("offset_xyz", [0.0, 0.0, 0.0])
                pcfg["ground_z"] = None
                pcfg["offset_xyz"] = [ox, sign_y * (0.5 * (a_max.y - a_min.y) + oy), 0.5 * (a_min.z + a_max.z) + oz]
                load_into(pcfg, body_pivot, f"Air_{side_key}", dust_grounding=False)
        if anim_frames > 1:
            def pose_air(a, n):
                ph = (a / float(max(n, 1))) * 2.0 * math.pi
                body_pivot.location = (0.0, 0.0, math.sin(ph) * 0.05)
                bpy.context.view_layer.update()
            pose_fn = pose_air

    elif mode == "infantry":
        _, body_meshes, (b_min, b_max) = load_into(cfg["body"], body_pivot, "InfantryBody", dust_grounding=True)
        h = b_max.z - b_min.z
        pose_style = cfg.get("pose_style", "rifle")
        trooper_rig, rig_info = build_humanoid_armature(body_pivot, body_meshes, h)
        w_root, w_base_local = None, None
        if "weapon" in cfg and cfg["weapon"]:
            wcfg = dict(cfg["weapon"])
            ox, oy, oz = wcfg.get("offset_xyz", [0.22, -0.14, h * 0.58])
            wcfg["ground_z"] = None
            wcfg["offset_xyz"] = [ox, oy, oz]
            w_root, _, _ = load_into(wcfg, body_pivot, "InfantryWeapon", dust_grounding=False)
            w_base_local = w_root.matrix_local.copy()
        oh_root, oh_base_local = None, None
        if "offhand" in cfg and cfg["offhand"]:
            ocfg = dict(cfg["offhand"])
            ox, oy, oz = ocfg.get("offset_xyz", [0.28, +0.20, h * 0.56])
            ocfg["ground_z"] = None
            ocfg["offset_xyz"] = [ox, oy, oz]
            oh_root, _, _ = load_into(ocfg, body_pivot, "InfantryOffhand", dust_grounding=False)
            oh_base_local = oh_root.matrix_local.copy()
        bp_root, bp_base_local = None, None
        if "backpack" in cfg and cfg["backpack"]:
            bcfg = dict(cfg["backpack"])
            ox, oy, oz = bcfg.get("offset_xyz", [-0.22, 0.0, h * 0.66])
            bcfg["ground_z"] = None
            bcfg["offset_xyz"] = [ox, oy, oz]
            bp_root, _, _ = load_into(bcfg, body_pivot, "InfantryBackpack", dust_grounding=False)
            bp_base_local = bp_root.matrix_local.copy()

        # Apply base idle pose to capture Pelvis & Spine transforms for weapon/shield/backpack sync
        pelv_idle = pose_trooper_frame(trooper_rig, pose_style, 0, anim_frames, rig_info)
        spine_idle_inv = trooper_rig.pose.bones["Spine"].matrix.inverted()

        def pose_inf(a, n):
            p_shift = pose_trooper_frame(trooper_rig, pose_style, a, n, rig_info)
            delta = p_shift - pelv_idle
            if w_root is not None and w_base_local is not None:
                w_root.matrix_local = Matrix.Translation((delta.x, delta.y * 0.7, delta.z)) @ w_base_local
            if oh_root is not None and oh_base_local is not None:
                oh_root.matrix_local = Matrix.Translation((delta.x, delta.y * 0.7, delta.z)) @ oh_base_local
            if bp_root is not None and bp_base_local is not None:
                sp_delta = trooper_rig.pose.bones["Spine"].matrix @ spine_idle_inv
                bp_root.matrix_local = sp_delta @ bp_base_local
            bpy.context.view_layer.update()

        pose_fn = pose_inf
        pose_fn(0, anim_frames)
    else:
        raise ValueError(f"Unsupported recipe mode: {mode}")

    if preview_walk:
        # Fast 2-angle looping walk-cycle QA GIF + contact sheet (~15s!)
        # Left panel: Side-profile SE march (yaw=0 deg); Right panel: Front-quarter S-SW march (yaw=67.5 deg)
        set_hierarchy_visibility(body_pivot, True)
        if turret_pivot is not None:
            set_hierarchy_visibility(turret_pivot, True)
        shadow_plane.hide_render = False
        scene = bpy.context.scene
        qa_dir = out_dir / "_qa_walk"
        qa_dir.mkdir(parents=True, exist_ok=True)
        if mode == "infantry" and anim_frames >= 6:
            walk_indices = list(range(1, anim_frames - 1))
        else:
            walk_indices = list(range(1, max(anim_frames, 2)))
        gif_frames = []
        strip_frames = []
        panel_sz = 256
        for step_k, ai in enumerate(walk_indices):
            p_res = pose_fn(ai, anim_frames) if pose_fn is not None else None
            p_dy, p_dz = p_res if isinstance(p_res, tuple) else (0.0, 0.0)
            panels = []
            for p_idx, deg in enumerate((0.0, 67.5)):
                rad = math.radians(deg)
                body_pivot.rotation_euler = Euler((0.0, 0.0, rad), "XYZ")
                if turret_pivot is not None:
                    # Sync upper torso with exact rotated Pelvis stomp bob + lateral sway!
                    wx = -math.sin(rad) * p_dy
                    wy =  math.cos(rad) * p_dy
                    turret_pivot.location = (wx, wy, p_dz)
                    turret_pivot.rotation_euler = Euler((0.0, 0.0, rad), "XYZ")
                bpy.context.view_layer.update()
                fp = qa_dir / f"w_{step_k:02d}_{p_idx}.png"
                scene.render.filepath = str(fp)
                bpy.ops.render.render(write_still=True)
                pp = qa_dir / f"wp_{step_k:02d}_{p_idx}.png"
                postprocess_frame(fp, pp, panel_sz, panel_sz, style=style)
                cp = qa_dir / f"wc_{step_k:02d}_{p_idx}.png"
                subprocess.run([
                    "magick", "-size", f"{panel_sz}x{panel_sz}", "xc:#2D2926", str(pp), "-composite",
                    "-gravity", "northwest", "-fill", "#A8E6FF", "-pointsize", "14",
                    "-annotate", "+8+6", f"a={ai:02d} yaw={deg:.0f}",
                    str(cp),
                ], check=True)
                panels.append(str(cp))
            comb = qa_dir / f"pair_{step_k:02d}.png"
            subprocess.run(["magick", *panels, "+append", str(comb)], check=True)
            gif_frames.append(str(comb))
            strip_frames.append(panels[0])
        out_gif = out_dir / f"qa_walk_{uid}.gif"
        out_strip = out_dir / f"qa_walk_strip_{uid}.png"
        subprocess.run(["magick", "-delay", "9", "-loop", "0", *gif_frames, str(out_gif)], check=True)
        subprocess.run(["magick", *strip_frames, "+append", str(out_strip)], check=True)
        print(f"[QA-WALK] {uid} ({len(walk_indices)} walk frames) -> {out_gif} & {out_strip} ({time.time()-t0:.1f}s)")
        return

    if preview_pose:
        # Fast 4-panel assembled visual QA strip: (Idle SE, Idle SW, Run/Step SE, Firing/Side)
        set_hierarchy_visibility(body_pivot, True)
        if turret_pivot is not None:
            set_hierarchy_visibility(turret_pivot, True)
        shadow_plane.hide_render = False
        scene = bpy.context.scene
        qa_dir = out_dir / "_qa"
        qa_dir.mkdir(parents=True, exist_ok=True)
        qa_specs = [
            (0,   0.0,  "idle_SE"),
            (0,  90.0,  "idle_SW"),
            (min(1, anim_frames - 1), 0.0, "step1_SE"),
            (min(anim_frames - 1, 5), 45.0, "end_S"),
        ]
        qa_imgs = []
        for idx, (ai, deg, tag) in enumerate(qa_specs):
            if pose_fn is not None:
                pose_fn(ai, anim_frames)
            body_pivot.rotation_euler = Euler((0.0, 0.0, math.radians(deg)), "XYZ")
            if turret_pivot is not None:
                turret_pivot.rotation_euler = Euler((0.0, 0.0, math.radians(deg)), "XYZ")
            bpy.context.view_layer.update()
            fp = qa_dir / f"qa_{idx}_{tag}_{style}.png"
            scene.render.filepath = str(fp)
            bpy.ops.render.render(write_still=True)
            pp = qa_dir / f"qap_{idx}_{style}.png"
            postprocess_frame(fp, pp, 256, 256, style=style)
            cp = qa_dir / f"qac_{idx}_{style}.png"
            subprocess.run([
                "magick", "-size", "256x256", "xc:#2D2926", str(pp), "-composite", str(cp),
            ], check=True)
            qa_imgs.append(str(cp))
        out_qa = out_dir / f"qa_pose_strip_{style}.png"
        subprocess.run(["magick", *qa_imgs, "+append", str(out_qa)], check=True)
        print(f"[QA-POSE {style}] {uid} -> {out_qa} ({time.time()-t0:.1f}s)")
        return

    # Bake Body / Legs / Infantry sheet (with ground shadow) — or reuse an already-baked modular hull!
    body_sheet = out_dir / "body.png"
    shared_from = cfg.get("reuse_body_from")
    body_frames = None
    if shared_from and (base_dir / shared_from / "body.webp").exists():
        import shutil
        src_dir = base_dir / shared_from
        shutil.copy2(src_dir / "body.webp", out_dir / "body.webp")
        if (src_dir / "body.png").exists():
            shutil.copy2(src_dir / "body.png", body_sheet)
        print(f"  [REUSE-HULL] {uid} reusing baked body from {shared_from}")
    else:
        set_hierarchy_visibility(body_pivot, True)
        if turret_pivot:
            set_hierarchy_visibility(turret_pivot, False)
        body_frames = render_turntable_frames(
            body_pivot, shadow_plane, cast_shadow=(mode != "aircraft"),
            facings=facings, anim_frames=anim_frames,
            out_dir=raw_dir, prefix="body",
            walk_state=walk_state, walk_params=walk_params,
            pose_fn=pose_fn,
        )
        pack_sheet_and_gif(body_frames, body_sheet, cols=facings, rows=anim_frames, fw=fw, fh=fh,
                           out_gif=out_dir / "preview_body.gif" if turret_pivot is None else None, style=style)

    has_turret = False
    if turret_pivot is not None:
        has_turret = True
        turret_sheet = out_dir / "turret.png"
        if body_only and turret_sheet.exists() and turret_sheet.with_suffix(".webp").exists():
            print(f"  [KEEP-TURRET] {uid} keeping existing turret sheet (--body-only)")
        else:
            set_hierarchy_visibility(body_pivot, False)
            set_hierarchy_visibility(turret_pivot, True)
            turret_frames = render_turntable_frames(
                turret_pivot, shadow_plane, cast_shadow=False,
                facings=facings, anim_frames=1,
                out_dir=raw_dir, prefix="turret",
            )
            pack_sheet_and_gif(turret_frames, turret_sheet, cols=facings, rows=1, fw=fw, fh=fh, style=style)

        # Build an assembled animated turnaround preview GIF (hull + turret) for visual QA!
        comb_frames = []
        comb_dir = raw_dir / "_comb"
        comb_dir.mkdir(parents=True, exist_ok=True)
        for f in range(facings):
            cf = comb_dir / f"c_{f:02d}.png"
            subprocess.run([
                "magick", "-size", f"{fw}x{fh}", "xc:#262320",
                "(", str(body_sheet), "-crop", f"{fw}x{fh}+{f*fw}+0", "+repage", ")", "-composite",
                "(", str(turret_sheet), "-crop", f"{fw}x{fh}+{f*fw}+0", "+repage", ")", "-composite",
                str(cf),
            ], check=True)
            comb_frames.append(str(cf))
        subprocess.run(["magick", "-delay", "10", "-loop", "0", *comb_frames, str(out_dir / "preview_assembled.gif")], check=True)

    meta = {
        "unit_key": uid,
        "unit_id": cfg.get("unit_id"),
        "mode": mode,
        "frame_w": fw,
        "frame_h": fh,
        "facings": facings,
        "anim_frames": anim_frames,
        "anchor_x": fw // 2,
        "anchor_y": int(round(fh * anchor_y_frac)),
        "render_scale": float(cfg.get("render_scale", 0.5)),
        "world_span": world_span,
        "legs_h": round(walker_legs_h, 4),
        "has_turret": has_turret,
    }
    (out_dir / "meta.json").write_text(json.dumps(meta, indent=2) + "\n")
    print(f"[BAKED] {uid} ({facings} dirs x {anim_frames} anim, turret={has_turret}) in {time.time()-t0:.1f}s -> {out_dir}")


def main():
    args = parse_blender_args()
    if args.selftest:
        run_selftest(samples=args.samples, supersample=args.supersample)
        return
    if args.inspect:
        run_inspect_glb(args.inspect, args.out, samples=max(12, args.samples // 2))
        return
    if args.recipe:
        rpath = Path(args.recipe).resolve()
        recipes = json.loads(rpath.read_text())
        base_dir = Path(__file__).resolve().parent.parent
        targets = list(recipes.keys()) if (not args.unit or args.unit == "all") else [args.unit]
        for uid in targets:
            bake_recipe_unit(uid, recipes[uid], base_dir, samples=args.samples, supersample=args.supersample, preview_pose=args.preview_pose, preview_walk=args.preview_walk, style=args.style, body_only=args.body_only)
        return
    print("Specify --selftest, --inspect <file.glb>, or --recipe <recipes.json> --unit <id>")


if __name__ == "__main__":
    main()
