#!/usr/bin/env python3
"""
NEON ORDER — Modular Concept-to-3D (.glb) Batch Converter

Converts the modular 2D concept JPGs (tank hulls/turrets, walker legs/torsos/pods,
infantry body/weapons) into textured PBR .glb 3D models ready for Blender 5.3
2:1 isometric sprite baking.

Supported providers (auto-detected from environment variables):
  1. FAL_KEY        — fal.ai Hunyuan3D v3.1 Pro (default), v3.1 Rapid, or Tripo v2.5
  2. TRIPO_API_KEY  — Direct Tripo3D v2 API
  3. MESHY_API_KEY  — Direct Meshy v2 Image-to-3D API

Usage:
  export FAL_KEY="..."
  python3 tools/img_to_glb.py                       # convert all 11 starter modular parts
  python3 tools/img_to_glb.py --model rapid         # faster/cheaper Hunyuan3D v3.1 Rapid
  python3 tools/img_to_glb.py --model tripo         # Tripo3D via fal.ai
  python3 tools/img_to_glb.py --only ferrum         # filter by substring
  python3 tools/img_to_glb.py --dry-run             # show planned jobs & exit
"""

import argparse
import base64
import concurrent.futures
import json
import os
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_KIT_DIR = Path(
    "/home/orderandchaos/.gemini/antigravity-cli/brain/"
    "eaa3afdd-1e1f-430f-b273-d4646bdc5723/scratch/unit_kits"
)
OUT_BASE = ROOT / "assets" / "models_3d"

MANIFEST_WAVE0 = [
    # FERRUM-9 Modular Tank Kit
    ("ferrum_tank/01_hull_ferrum_heavy.jpg",       "vehicles/ferrum_hull_heavy.glb",       200000, "pro"),
    ("ferrum_tank/02_turret_mbt125.jpg",           "vehicles/ferrum_turret_mbt125.glb",    150000, "pro"),
    ("ferrum_tank/03_turret_bmpt_twin30.jpg",      "vehicles/ferrum_turret_bmpt.glb",      150000, "pro"),
    # CHIMERA Modular Walker Kit
    ("chimera_walker/01_legs_chimera_heavy.jpg",   "walkers/chimera_legs_heavy.glb",       180000, "pro"),
    ("chimera_walker/02_torso_chimera_heavy.jpg",  "walkers/chimera_torso_heavy.glb",      150000, "pro"),
    ("chimera_walker/03_pod_twin_railgun.jpg",     "walkers/chimera_pod_railgun.glb",      100000, "pro"),
    ("chimera_walker/04_pod_missile_6tube.jpg",    "walkers/chimera_pod_missile6.glb",     100000, "pro"),
    # AEGIS Modular Infantry Kit
    ("aegis_infantry/01_body_aegis_trooper.jpg",   "infantry/aegis_body_trooper.glb",      150000, "pro"),
    ("aegis_infantry/02_wep_pulse_rifle.jpg",      "infantry/aegis_wep_pulse_rifle.glb",    80000, "pro"),
    ("aegis_infantry/03_wep_rotary_agl.jpg",       "infantry/aegis_wep_rotary_agl.glb",     80000, "pro"),
    ("aegis_infantry/04_wep_missile_launcher.jpg", "infantry/aegis_wep_missile_tube.glb",   80000, "pro"),
]

MANIFEST_WAVE1_AEGIS = [
    # AEGIS Infantry Expansion (8 parts)
    ("wave1_aegis/01_body_recon_exo.jpg",          "infantry/aegis_body_recon_exo.glb",    150000, "pro"),
    ("wave1_aegis/02_wep_breach_shotgun.jpg",      "infantry/aegis_wep_shotgun.glb",        80000, "rapid"),
    ("wave1_aegis/03_offhand_riot_shield.jpg",     "infantry/aegis_offhand_shield.glb",     80000, "rapid"),
    ("wave1_aegis/04_wep_rail_sniper.jpg",         "infantry/aegis_wep_rail_sniper.glb",    80000, "rapid"),
    ("wave1_aegis/05_wep_plasma_lance.jpg",        "infantry/aegis_wep_plasma_lance.glb",   80000, "rapid"),
    ("wave1_aegis/06_pack_jetpack.jpg",            "infantry/aegis_pack_jetpack.glb",       80000, "rapid"),
    ("wave1_aegis/07_pack_ew_comm.jpg",            "infantry/aegis_pack_ew_comm.glb",       80000, "rapid"),
    ("wave1_aegis/08_pack_plasma_tank.jpg",        "infantry/aegis_pack_plasma_tank.glb",   80000, "rapid"),
    # AEGIS Ground Vehicles (10 parts: 3 hulls + 5 turrets + 2 deck modules)
    ("wave1_aegis/09_hull_heavy_tracked.jpg",      "vehicles/aegis_hull_heavy_tracked.glb", 200000, "pro"),
    ("wave1_aegis/10_hull_6x6_wheeled.jpg",        "vehicles/aegis_hull_6x6_wheeled.glb",   200000, "pro"),
    ("wave1_aegis/11_hull_hover_skiff.jpg",        "vehicles/aegis_hull_hover_skiff.glb",   200000, "pro"),
    ("wave1_aegis/12_turret_rail_mbt.jpg",         "vehicles/aegis_turret_rail_mbt.glb",    150000, "pro"),
    ("wave1_aegis/13_turret_wedge_mbt.jpg",        "vehicles/aegis_turret_wedge_mbt.glb",   150000, "pro"),
    ("wave1_aegis/14_turret_ifv_twin40.jpg",       "vehicles/aegis_turret_ifv_twin40.glb",  150000, "pro"),
    ("wave1_aegis/15_turret_sph155.jpg",           "vehicles/aegis_turret_sph155.glb",      150000, "pro"),
    ("wave1_aegis/16_turret_gmlrs_sam.jpg",        "vehicles/aegis_turret_gmlrs_sam.glb",   150000, "pro"),
    ("wave1_aegis/17_deck_radar_mast.jpg",         "vehicles/aegis_deck_radar_mast.glb",    120000, "rapid"),
    ("wave1_aegis/18_deck_supply_crane.jpg",       "vehicles/aegis_deck_supply_crane.glb",  140000, "pro"),
    # AEGIS Walkers (4 parts)
    ("wave1_aegis/19_legs_strider.jpg",            "walkers/aegis_legs_strider.glb",        180000, "pro"),
    ("wave1_aegis/20_legs_quad_crawler.jpg",       "walkers/aegis_legs_quad_crawler.glb",   180000, "pro"),
    ("wave1_aegis/21_torso_strider.jpg",           "walkers/aegis_torso_strider.glb",       150000, "pro"),
    ("wave1_aegis/22_pod_twin_autocannon.jpg",     "walkers/aegis_pod_autocannon.glb",      100000, "rapid"),
    # AEGIS Aircraft (4 parts)
    ("wave1_aegis/23_air_kestrel_uav.jpg",         "aircraft/aegis_air_kestrel_uav.glb",    160000, "pro"),
    ("wave1_aegis/24_air_valkyrie_vtol.jpg",       "aircraft/aegis_air_valkyrie_vtol.glb",  180000, "pro"),
    ("wave1_aegis/25_air_pelican_cargo.jpg",       "aircraft/aegis_air_pelican_cargo.glb",  180000, "pro"),
    ("wave1_aegis/26_air_falcon_jet.jpg",          "aircraft/aegis_air_falcon_jet.glb",     180000, "pro"),
]

MANIFEST_WAVE2_FERRUM = [
    # FERRUM-9 Infantry (11 parts: 2 bodies + 6 weapons/shield + 3 packs)
    ("wave2_ferrum/01_body_ferrum_trooper.jpg",      "infantry/ferrum_body_trooper.glb",      150000, "pro"),
    ("wave2_ferrum/02_body_ferrum_exosuit.jpg",      "infantry/ferrum_body_exosuit.glb",      150000, "pro"),
    ("wave2_ferrum/03_wep_ferrum_autorifle.jpg",     "infantry/ferrum_wep_autorifle.glb",      80000, "rapid"),
    ("wave2_ferrum/04_wep_ferrum_rpg_manpads.jpg",   "infantry/ferrum_wep_rpg_manpads.glb",    80000, "rapid"),
    ("wave2_ferrum/05_wep_ferrum_thermo_flamer.jpg", "infantry/ferrum_wep_thermo_flamer.glb",  80000, "rapid"),
    ("wave2_ferrum/06_wep_ferrum_rotary_hmg.jpg",    "infantry/ferrum_wep_rotary_hmg.glb",     80000, "rapid"),
    ("wave2_ferrum/07_wep_ferrum_thermal_sniper.jpg","infantry/ferrum_wep_thermal_sniper.glb", 80000, "rapid"),
    ("wave2_ferrum/08_offhand_slag_shield.jpg",      "infantry/ferrum_offhand_slag_shield.glb",80000, "rapid"),
    ("wave2_ferrum/09_pack_banner_spire.jpg",        "infantry/ferrum_pack_banner_spire.glb",  80000, "rapid"),
    ("wave2_ferrum/10_pack_fuel_tanks.jpg",          "infantry/ferrum_pack_fuel_tanks.glb",    80000, "rapid"),
    ("wave2_ferrum/11_pack_droppack.jpg",            "infantry/ferrum_pack_droppack.glb",      80000, "rapid"),
    # FERRUM-9 Ground Vehicles (9 new parts; hull_heavy, turret_mbt125, turret_bmpt already in Wave 0!)
    ("wave2_ferrum/12_hull_apc_tracked.jpg",         "vehicles/ferrum_hull_apc_tracked.glb",  200000, "pro"),
    ("wave2_ferrum/13_hull_8x8_truck.jpg",           "vehicles/ferrum_hull_8x8_truck.glb",    200000, "pro"),
    ("wave2_ferrum/14_turret_t72_dome.jpg",          "vehicles/ferrum_turret_t72_dome.glb",   150000, "pro"),
    ("wave2_ferrum/15_turret_kiln_flame.jpg",        "vehicles/ferrum_turret_kiln_flame.glb", 150000, "pro"),
    ("wave2_ferrum/16_turret_203_sph.jpg",           "vehicles/ferrum_turret_203_sph.glb",    150000, "pro"),
    ("wave2_ferrum/17_turret_mlrs_tos.jpg",          "vehicles/ferrum_turret_mlrs_tos.glb",   150000, "pro"),
    ("wave2_ferrum/18_turret_shredder_sam.jpg",      "vehicles/ferrum_turret_shredder_sam.glb",150000,"pro"),
    ("wave2_ferrum/19_deck_crane_silo.jpg",          "vehicles/ferrum_deck_crane_silo.glb",   140000, "pro"),
    ("wave2_ferrum/20_deck_drill_jammer.jpg",        "vehicles/ferrum_deck_drill_jammer.glb", 120000, "rapid"),
    # FERRUM-9 Walkers (2 parts)
    ("wave2_ferrum/21_legs_goliath_quad.jpg",        "walkers/ferrum_legs_goliath_quad.glb",  180000, "pro"),
    ("wave2_ferrum/22_torso_goliath.jpg",            "walkers/ferrum_torso_goliath.glb",      150000, "pro"),
    # FERRUM-9 Aircraft (3 parts)
    ("wave2_ferrum/23_air_moth_drone.jpg",           "aircraft/ferrum_air_moth_drone.glb",    160000, "pro"),
    ("wave2_ferrum/24_air_hind_vtol.jpg",            "aircraft/ferrum_air_hind_vtol.glb",     180000, "pro"),
    ("wave2_ferrum/25_air_frog_sead.jpg",            "aircraft/ferrum_air_frog_sead.glb",     180000, "pro"),
]

MANIFEST_WAVE3_CHIMERA = [
    # CHIMERA Infantry (9 parts: 2 bodies + 5 weapons + 2 packs)
    ("wave3_chimera/01_body_stalker.jpg",            "infantry/chimera_body_stalker.glb",     150000, "pro"),
    ("wave3_chimera/02_body_chitin_exo.jpg",         "infantry/chimera_body_chitin_exo.glb",  150000, "pro"),
    ("wave3_chimera/03_wep_flechette_carbine.jpg",   "infantry/chimera_wep_flechette.glb",     80000, "rapid"),
    ("wave3_chimera/04_wep_twin_rail_at.jpg",        "infantry/chimera_wep_twin_rail_at.glb",  80000, "rapid"),
    ("wave3_chimera/05_wep_needle_sniper.jpg",       "infantry/chimera_wep_needle_sniper.glb", 80000, "rapid"),
    ("wave3_chimera/06_wep_toxin_projector.jpg",     "infantry/chimera_wep_toxin_proj.glb",    80000, "rapid"),
    ("wave3_chimera/07_wep_psy_staff.jpg",           "infantry/chimera_wep_psy_staff.glb",     80000, "rapid"),
    ("wave3_chimera/08_pack_wing_thrusters.jpg",     "infantry/chimera_pack_wing_thrusters.glb",80000,"rapid"),
    ("wave3_chimera/09_pack_holo_halo.jpg",          "infantry/chimera_pack_holo_halo.glb",    80000, "rapid"),
    # CHIMERA Ground Vehicles (8 parts: 2 hulls + 4 turrets + 2 deck modules)
    ("wave3_chimera/10_hull_hover_heavy.jpg",        "vehicles/chimera_hull_hover_heavy.glb", 200000, "pro"),
    ("wave3_chimera/11_hull_stealth_6x6.jpg",        "vehicles/chimera_hull_stealth_6x6.glb", 200000, "pro"),
    ("wave3_chimera/12_turret_twin_rail.jpg",        "vehicles/chimera_turret_twin_rail.glb", 150000, "pro"),
    ("wave3_chimera/13_turret_ifv_light.jpg",        "vehicles/chimera_turret_ifv_light.glb", 150000, "pro"),
    ("wave3_chimera/14_turret_bio_mlrs.jpg",         "vehicles/chimera_turret_bio_mlrs.glb",  150000, "pro"),
    ("wave3_chimera/15_turret_laser_sam.jpg",        "vehicles/chimera_turret_laser_sam.glb", 150000, "pro"),
    ("wave3_chimera/16_deck_cyber_ew.jpg",           "vehicles/chimera_deck_cyber_ew.glb",    120000, "rapid"),
    ("wave3_chimera/17_deck_cocoon_supply.jpg",      "vehicles/chimera_deck_cocoon_supply.glb",140000,"pro"),
    # CHIMERA Walkers (2 new parts; heavy legs, torso, railgun & missile6 already in Wave 0!)
    ("wave3_chimera/18_legs_spider4.jpg",            "walkers/chimera_legs_spider4.glb",      180000, "pro"),
    ("wave3_chimera/19_pod_sonic_needle.jpg",        "walkers/chimera_pod_sonic_needle.glb",  100000, "rapid"),
    # CHIMERA Aircraft (3 parts)
    ("wave3_chimera/20_air_stealth_drone.jpg",       "aircraft/chimera_air_stealth_drone.glb",160000, "pro"),
    ("wave3_chimera/21_air_nightjar_vtol.jpg",       "aircraft/chimera_air_nightjar_vtol.glb",180000, "pro"),
    ("wave3_chimera/22_air_raven_jet.jpg",           "aircraft/chimera_air_raven_jet.glb",    180000, "pro"),
]

WAVES = {
    "wave0": MANIFEST_WAVE0,
    "wave1_aegis": MANIFEST_WAVE1_AEGIS,
    "wave2_ferrum": MANIFEST_WAVE2_FERRUM,
    "wave3_chimera": MANIFEST_WAVE3_CHIMERA,
    "all": MANIFEST_WAVE0 + MANIFEST_WAVE1_AEGIS + MANIFEST_WAVE2_FERRUM + MANIFEST_WAVE3_CHIMERA,
}


def to_data_uri(path: Path) -> str:
    ext = path.suffix.lower().lstrip(".")
    mime = "image/jpeg" if ext in ("jpg", "jpeg") else f"image/{ext}"
    b64 = base64.b64encode(path.read_bytes()).decode("ascii")
    return f"data:{mime};base64,{b64}"


def http_json(url: str, method: str = "GET", headers: dict | None = None, body: dict | None = None, timeout: int = 120):
    data = json.dumps(body).encode("utf-8") if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        detail = e.read().decode("utf-8", errors="replace")
        raise RuntimeError(f"HTTP {e.code} on {url}: {detail}") from e


def download_file(url: str, dst: Path):
    dst.parent.mkdir(parents=True, exist_ok=True)
    tmp = dst.with_suffix(dst.suffix + ".part")
    req = urllib.request.Request(url, headers={"User-Agent": "neon-order-3d-pipeline/1.0"})
    with urllib.request.urlopen(req, timeout=300) as resp, open(tmp, "wb") as f:
        while True:
            chunk = resp.read(1024 * 256)
            if not chunk:
                break
            f.write(chunk)
    tmp.replace(dst)


def extract_glb_url(payload: dict) -> str:
    # Handle Hunyuan3D v3.1, Hunyuan3D v2, and Tripo3D fal.ai output schemas
    candidates = [
        payload.get("model_glb", {}).get("url") if isinstance(payload.get("model_glb"), dict) else None,
        payload.get("model_mesh", {}).get("url") if isinstance(payload.get("model_mesh"), dict) else None,
        payload.get("pbr_model", {}).get("url") if isinstance(payload.get("pbr_model"), dict) else None,
        (payload.get("model_urls") or {}).get("glb", {}).get("url") if isinstance((payload.get("model_urls") or {}).get("glb"), dict) else None,
        (payload.get("model_urls") or {}).get("glb") if isinstance((payload.get("model_urls") or {}).get("glb"), str) else None,
        (payload.get("model_urls") or {}).get("pbr_model", {}).get("url") if isinstance((payload.get("model_urls") or {}).get("pbr_model"), dict) else None,
    ]
    for c in candidates:
        if c:
            return c
    raise RuntimeError(f"Could not find GLB url in response keys={list(payload.keys())}: {json.dumps(payload)[:600]}")


def pack_obj_and_tex_to_glb(obj_path: Path, tex_path: Path, out_glb: Path):
    """Convert fal.ai Hunyuan3D Rapid (.obj + texture.png) into a clean self-contained binary PBR .glb via Blender."""
    import subprocess
    code = (
        "import bpy, sys\n"
        "obj_p, tex_p, out_p = sys.argv[-3], sys.argv[-2], sys.argv[-1]\n"
        "bpy.ops.wm.read_factory_settings(use_empty=True)\n"
        "bpy.ops.wm.obj_import(filepath=obj_p)\n"
        "img = bpy.data.images.load(tex_p)\n"
        "img.pack()\n"
        "mat = bpy.data.materials.new('RapidPBR')\n"
        "mat.use_nodes = True\n"
        "nt = mat.node_tree\n"
        "bsdf = nt.nodes.get('Principled BSDF')\n"
        "tex_node = nt.nodes.new('ShaderNodeTexImage')\n"
        "tex_node.image = img\n"
        "nt.links.new(tex_node.outputs['Color'], bsdf.inputs['Base Color'])\n"
        "bsdf.inputs['Roughness'].default_value = 0.58\n"
        "bsdf.inputs['Metallic'].default_value = 0.25\n"
        "for o in bpy.data.objects:\n"
        "    if o.type == 'MESH':\n"
        "        o.data.materials.clear()\n"
        "        o.data.materials.append(mat)\n"
        "bpy.ops.export_scene.gltf(filepath=out_p, export_format='GLB', export_image_format='AUTO')\n"
    )
    subprocess.run(["blender", "--background", "--python-expr", code, "--", str(obj_path), str(tex_path), str(out_glb)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def convert_via_fal(src: Path, dst: Path, face_count: int, model_mode: str, api_key: str):
    data_uri = to_data_uri(src)
    if model_mode == "pro":
        endpoint = "fal-ai/hunyuan-3d/v3.1/pro/image-to-3d"
        payload = {
            "input_image_url": data_uri,
            "enable_pbr": True,
            "face_count": face_count,
        }
    elif model_mode == "rapid":
        endpoint = "fal-ai/hunyuan-3d/v3.1/rapid/image-to-3d"
        payload = {
            "input_image_url": data_uri,
            "enable_pbr": True,
        }
    elif model_mode == "v2":
        endpoint = "fal-ai/hunyuan3d/v2"
        payload = {
            "input_image_url": data_uri,
            "textured_mesh": True,
        }
    elif model_mode == "tripo":
        endpoint = "tripo3d/tripo/v2.5/image-to-3d"
        payload = {
            "image_url": data_uri,
            "texture": "HD",
            "pbr": True,
        }
    else:
        raise ValueError(f"Unknown --model {model_mode}")

    headers = {"Authorization": f"Key {api_key}"}
    submit_url = f"https://queue.fal.run/{endpoint}"
    t0 = time.time()
    queued = http_json(submit_url, method="POST", headers=headers, body=payload, timeout=180)
    status_url = queued.get("status_url")
    response_url = queued.get("response_url")
    if not status_url or not response_url:
        # Synchronous response fallback
        result = queued
    else:
        while True:
            st = http_json(status_url, headers=headers, timeout=60)
            state = st.get("status")
            if state == "COMPLETED":
                result = http_json(response_url, headers=headers, timeout=120)
                break
            if state in ("FAILED", "CANCELLED"):
                raise RuntimeError(f"fal.ai job failed for {src.name}: {st}")
            time.sleep(3.0)

    glb_url = extract_glb_url(result)
    mg = result.get("model_glb") if isinstance(result.get("model_glb"), dict) else {}
    tex_url = (result.get("texture") or {}).get("url") if isinstance(result.get("texture"), dict) else None
    is_obj = (mg.get("content_type") == "model/obj") or glb_url.lower().endswith(".obj")
    if is_obj and tex_url:
        tmp_obj = dst.with_suffix(".tmp.obj")
        tmp_tex = dst.with_suffix(".tmp.png")
        download_file(glb_url, tmp_obj)
        download_file(tex_url, tmp_tex)
        pack_obj_and_tex_to_glb(tmp_obj, tmp_tex, dst)
        tmp_obj.unlink(missing_ok=True)
        tmp_tex.unlink(missing_ok=True)
    else:
        download_file(glb_url, dst)
    mb = dst.stat().st_size / (1024 * 1024)
    print(f"  [OK] {dst.relative_to(ROOT)} ({mb:.2f} MB in {time.time() - t0:.1f}s)")


def convert_via_meshy(src: Path, dst: Path, api_key: str):
    headers = {"Authorization": f"Bearer {api_key}"}
    t0 = time.time()
    created = http_json(
        "https://api.meshy.ai/openapi/v1/image-to-3d",
        method="POST",
        headers=headers,
        body={
            "image_url": to_data_uri(src),
            "enable_pbr": True,
            "should_remesh": True,
            "should_texture": True,
        },
        timeout=120,
    )
    task_id = created["result"]
    while True:
        st = http_json(f"https://api.meshy.ai/openapi/v1/image-to-3d/{task_id}", headers=headers, timeout=60)
        status = st.get("status")
        if status == "SUCCEEDED":
            glb_url = st["model_urls"]["glb"]
            download_file(glb_url, dst)
            mb = dst.stat().st_size / (1024 * 1024)
            print(f"  [OK] {dst.relative_to(ROOT)} ({mb:.2f} MB in {time.time() - t0:.1f}s)")
            return
        if status in ("FAILED", "CANCELED"):
            raise RuntimeError(f"Meshy job failed for {src.name}: {st}")
        time.sleep(4.0)


def convert_via_tripo_direct(src: Path, dst: Path, api_key: str):
    headers = {"Authorization": f"Bearer {api_key}"}
    t0 = time.time()
    # Upload image via multipart/form-data
    boundary = "----NeonOrderBoundary7MA4YWxkTrZu0gW"
    img_bytes = src.read_bytes()
    body = (
        f"--{boundary}\r\n"
        f'Content-Disposition: form-data; name="file"; filename="{src.name}"\r\n'
        f"Content-Type: image/jpeg\r\n\r\n"
    ).encode("utf-8") + img_bytes + f"\r\n--{boundary}--\r\n".encode("utf-8")
    req = urllib.request.Request(
        "https://api.tripo3d.ai/v2/openapi/upload",
        data=body,
        method="POST",
        headers={
            "Authorization": f"Bearer {api_key}",
            "Content-Type": f"multipart/form-data; boundary={boundary}",
        },
    )
    with urllib.request.urlopen(req, timeout=120) as resp:
        up = json.loads(resp.read().decode("utf-8"))
    image_token = up["data"]["image_token"]

    task_resp = http_json(
        "https://api.tripo3d.ai/v2/openapi/task",
        method="POST",
        headers=headers,
        body={
            "type": "image_to_model",
            "model_version": "v2.5-20250123",
            "file": {"type": "jpg", "file_token": image_token},
            "pbr": True,
            "texture": True,
        },
    )
    task_id = task_resp["data"]["task_id"]
    while True:
        st = http_json(f"https://api.tripo3d.ai/v2/openapi/task/{task_id}", headers=headers)
        data = st.get("data", {})
        status = data.get("status")
        if status == "success":
            out = data.get("output", {})
            glb_url = out.get("pbr_model") or out.get("model")
            download_file(glb_url, dst)
            mb = dst.stat().st_size / (1024 * 1024)
            print(f"  [OK] {dst.relative_to(ROOT)} ({mb:.2f} MB in {time.time() - t0:.1f}s)")
            return
        if status in ("failed", "cancelled", "unknown"):
            raise RuntimeError(f"Tripo job failed for {src.name}: {data}")
        time.sleep(3.5)


def load_dotenv(path: Path):
    if not path.exists():
        return
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        k = k.strip()
        v = v.strip().strip('"').strip("'")
        if k and v and k not in os.environ:
            os.environ[k] = v


def main():
    load_dotenv(ROOT / ".env")
    ap = argparse.ArgumentParser(description="Batch convert modular concept JPGs to PBR .glb models")
    ap.add_argument("--kit-dir", type=Path, default=DEFAULT_KIT_DIR)
    ap.add_argument("--wave", choices=list(WAVES.keys()), default="wave0",
                    help="Modular asset wave to convert (wave0, wave1_aegis, all)")
    ap.add_argument("--model", choices=["mixed", "pro", "rapid", "v2", "tripo"], default="mixed",
                    help="fal.ai tier: mixed (Pro hulls/bodies/air + Rapid small weapons/packs), pro, rapid, v2, tripo")
    ap.add_argument("--only", default="", help="Only process entries matching substring")
    ap.add_argument("--force", action="store_true", help="Overwrite existing .glb files")
    ap.add_argument("--workers", type=int, default=5, help="Parallel API requests")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    fal_key = os.environ.get("FAL_KEY", "").strip()
    tripo_key = os.environ.get("TRIPO_API_KEY", "").strip()
    meshy_key = os.environ.get("MESHY_API_KEY", "").strip()

    provider = "fal" if fal_key else ("tripo" if tripo_key else ("meshy" if meshy_key else None))

    jobs = []
    for src_rel, dst_rel, faces, default_tier in WAVES[args.wave]:
        if args.only and args.only.lower() not in (src_rel + dst_rel).lower():
            continue
        src = args.kit_dir / src_rel
        dst = OUT_BASE / dst_rel
        if not src.exists():
            print(f"[WARN] Missing source image: {src}", file=sys.stderr)
            continue
        if dst.exists() and not args.force:
            print(f"  [SKIP] {dst.relative_to(ROOT)} already exists")
            continue
        tier = default_tier if args.model == "mixed" else args.model
        jobs.append((src, dst, faces, tier))

    print(f"Provider: {provider or 'NONE'} | Wave: {args.wave} | Jobs queued: {len(jobs)} | Mode: {args.model}")
    if args.dry_run:
        est = sum(0.375 if t == "pro" else 0.225 for _, _, _, t in jobs)
        for src, dst, faces, tier in jobs:
            print(f"  [{tier:5s}] {src.name:34s} -> {dst.relative_to(ROOT)} (faces={faces})")
        print(f"Estimated fal.ai cost: ~${est:.2f}")
        return

    if not provider:
        print(
            "\nERROR: No 3D API key found in environment.\n"
            "Set one of:\n"
            "  export FAL_KEY='...'        # Recommended: fal.ai Hunyuan3D v3.1 Pro (~$0.37/part) or --model rapid (~$0.22/part)\n"
            "  export TRIPO_API_KEY='...'  # Direct Tripo3D v2.5 API\n"
            "  export MESHY_API_KEY='...'  # Direct Meshy Image-to-3D API\n",
            file=sys.stderr,
        )
        sys.exit(2)

    if not jobs:
        print("Nothing to convert — all target .glb files already exist.")
        return

    def run_one(job):
        src, dst, faces, tier = job
        print(f"  [START {tier}] {src.name} -> {dst.relative_to(ROOT)}")
        if provider == "fal":
            convert_via_fal(src, dst, faces, tier, fal_key)
        elif provider == "tripo":
            convert_via_tripo_direct(src, dst, tripo_key)
        else:
            convert_via_meshy(src, dst, meshy_key)

    errors = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as ex:
        futs = {ex.submit(run_one, j): j for j in jobs}
        for fut in concurrent.futures.as_completed(futs):
            try:
                fut.result()
            except Exception as e:
                j = futs[fut]
                print(f"  [FAIL] {j[0].name}: {e}", file=sys.stderr)
                errors.append((j[0].name, str(e)))

    if errors:
        print(f"\nCompleted with {len(errors)} error(s).", file=sys.stderr)
        sys.exit(1)
    print("\nAll modular .glb models downloaded cleanly!")


if __name__ == "__main__":
    main()
