#!/usr/bin/env python3
"""
NEON ORDER — Complete 137-Unit Modular Recipe Generator

Maps all 137 units (AEGIS 46, FERRUM-9 46, CHIMERA 45) onto the 84-part
modular 3D .glb socket library, automatically wiring `reuse_body_from` across
shared hulls & walker legs so Blender only bakes each base chassis once!

Outputs `tools/kit_recipes.json` (verified: all 137 unit IDs 0..136 covered,
every referenced .glb tracked).
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def part(glb, size, size_axis="max_xy", yaw=90.0, pitch=0.0, roll=0.0,
         ground_z=0.0, offset=None, sink_z=None, auto_ring="", mirror_y=False):
    d = {
        "glb": f"assets/models_3d/{glb}",
        "size": size,
        "size_axis": size_axis,
        "yaw_offset_deg": yaw,
    }
    if pitch != 0.0:
        d["pitch_offset_deg"] = pitch
    if roll != 0.0:
        d["roll_offset_deg"] = roll
    if ground_z is not None:
        d["ground_z"] = ground_z
    if offset is not None:
        d["offset_xyz"] = list(offset)
    if sink_z is not None:
        d["sink_z"] = sink_z
    if auto_ring:
        d["auto_ring_pivot"] = auto_ring
    if mirror_y:
        d["mirror_y"] = True
    return d


def make_inf(uid, key, body_glb, wep_glb, pose_style="rifle",
             body_size=1.25, wep_size=0.88, wep_yaw=-8.0, wep_pitch=0.0, wep_off=(0.30, -0.05, 0.78),
             offhand=None, backpack=None, world_span=2.15, anchor_y=0.78, scale=0.220):
    r = {
        "unit_id": uid,
        "mode": "infantry",
        "pose_style": pose_style,
        "frame_w": 96,
        "frame_h": 96,
        "facings": 8,
        "anim_frames": 10,
        "world_span": world_span,
        "anchor_y_frac": anchor_y,
        "render_scale": scale,
        "body": part(body_glb, body_size, "z", yaw=90.0, ground_z=0.0),
    }
    if wep_glb:
        r["weapon"] = part(wep_glb, wep_size, "max_xy", yaw=wep_yaw, pitch=wep_pitch, ground_z=None, offset=wep_off)
    if offhand:
        r["offhand"] = offhand
    if backpack:
        r["backpack"] = backpack
    return key, r


def make_tank(uid, key, hull_cfg, turret_cfg=None, deck_cfg=None, dorsal_cfg=None,
              reuse_body=None, world_span=3.40, anchor_y=0.66, scale=0.285, fw=160):
    r = {
        "unit_id": uid,
        "mode": "tank",
        "frame_w": fw,
        "frame_h": fw,
        "facings": 16,
        "anim_frames": 1,
        "world_span": world_span,
        "anchor_y_frac": anchor_y,
        "render_scale": scale,
        "hull": hull_cfg,
    }
    if reuse_body:
        r["reuse_body_from"] = f"assets/baked_3d/{reuse_body}"
    if deck_cfg:
        r["deck"] = deck_cfg
    if turret_cfg:
        r["turret"] = turret_cfg
    if dorsal_cfg:
        r["dorsal"] = dorsal_cfg
    return key, r


def make_walker(uid, key, legs_cfg, torso_cfg, pod_l=None, pod_r=None, dorsal_cfg=None,
                legs_kind="biped", reuse_body=None, anim_frames=13,
                world_span=3.60, anchor_y=0.76, scale=0.325, fw=176):
    r = {
        "unit_id": uid,
        "mode": "walker",
        "legs_kind": legs_kind,
        "frame_w": fw,
        "frame_h": fw,
        "facings": 16,
        "anim_frames": anim_frames,
        "world_span": world_span,
        "anchor_y_frac": anchor_y,
        "render_scale": scale,
        "legs": legs_cfg,
        "torso": torso_cfg,
    }
    if reuse_body:
        r["reuse_body_from"] = f"assets/baked_3d/{reuse_body}"
    if pod_l:
        r["pod_l"] = pod_l
    if pod_r:
        r["pod_r"] = pod_r
    if dorsal_cfg:
        r["dorsal"] = dorsal_cfg
    return key, r


def make_air(uid, key, air_glb, size=2.35, yaw=90.0, dorsal_cfg=None,
             world_span=3.60, anchor_y=0.58, scale=0.330, hover_z=0.35, fw=160):
    r = {
        "unit_id": uid,
        "mode": "aircraft",
        "frame_w": fw,
        "frame_h": fw,
        "facings": 16,
        "anim_frames": 2,
        "world_span": world_span,
        "anchor_y_frac": anchor_y,
        "render_scale": scale,
        "hover_z": hover_z,
        "airframe": part(air_glb, size, "max_xy", yaw=yaw, ground_z=hover_z),
    }
    if dorsal_cfg:
        r["dorsal"] = dorsal_cfg
    return key, r


def build_all():
    recipes = {}

    def add(pair):
        k, v = pair
        assert k not in recipes, f"Duplicate key {k}"
        recipes[k] = v

    # =========================================================================
    # SHARED MODULAR PARTS — AEGIS // PAX-0
    # =========================================================================
    AEG_HULL_HVY = part("vehicles/aegis_hull_heavy_tracked.glb", 2.10, "max_xy", yaw=90.0, ground_z=0.0)
    AEG_HULL_6X6 = part("vehicles/aegis_hull_6x6_wheeled.glb",   2.00, "max_xy", yaw=90.0, ground_z=0.0)
    AEG_HULL_HOV = part("vehicles/aegis_hull_hover_skiff.glb",   2.15, "max_xy", yaw=90.0, ground_z=0.14)

    AEG_TUR_RAIL = part("vehicles/aegis_turret_rail_mbt.glb",    2.25, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.08, auto_ring="bottom")
    AEG_TUR_WEDG = part("vehicles/aegis_turret_wedge_mbt.glb",   2.15, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.08, auto_ring="bottom")
    AEG_TUR_IFV  = part("vehicles/aegis_turret_ifv_twin40.glb",  1.62, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.10, auto_ring="bottom")
    AEG_TUR_SPH  = part("vehicles/aegis_turret_sph155.glb",      2.35, "max_xy", yaw=90.0, ground_z=None, offset=(-0.06, 0, 0), sink_z=0.08, auto_ring="bottom")
    AEG_TUR_SAM  = part("vehicles/aegis_turret_gmlrs_sam.glb",   1.70, "max_xy", yaw=90.0, ground_z=None, offset=(-0.06, 0, 0), sink_z=0.08, auto_ring="bottom")
    AEG_DECK_RAD = part("vehicles/aegis_deck_radar_mast.glb",    1.30, "max_xy", yaw=90.0, ground_z=None, offset=(-0.02, 0, 0), sink_z=0.06, auto_ring="bottom")
    AEG_DECK_SUP = part("vehicles/aegis_deck_supply_crane.glb",  1.75, "max_xy", yaw=90.0, ground_z=None, offset=(-0.10, 0, 0), sink_z=0.06, auto_ring="bottom")

    AEG_LEGS_STR = part("walkers/aegis_legs_strider.glb",        1.18, "z",      yaw=90.0, ground_z=0.0, auto_ring="top")
    AEG_LEGS_QUD = part("walkers/aegis_legs_quad_crawler.glb",   1.05, "z",      yaw=90.0, ground_z=0.0, auto_ring="top")
    AEG_TOR_STR  = part("walkers/aegis_torso_strider.glb",       1.16, "max_xy", yaw=90.0, ground_z=None, sink_z=0.08, auto_ring="bottom")
    AEG_POD_AC   = part("walkers/aegis_pod_autocannon.glb",      1.15, "max_xy", yaw=90.0, ground_z=None, offset=(0.16, -0.04, -0.02))
    AEG_POD_ACL  = part("walkers/aegis_pod_autocannon.glb",      1.15, "max_xy", yaw=90.0, ground_z=None, offset=(0.16, -0.04, -0.02), mirror_y=True)
    AEG_SHD_OFF  = part("infantry/aegis_offhand_shield.glb",     0.86, "z",      yaw=90.0, ground_z=None, offset=(0.30, 0.22, 0.58))
    AEG_PK_JET   = part("infantry/aegis_pack_jetpack.glb",       0.68, "z",      yaw=270.0,ground_z=None, offset=(-0.22, 0.0, 0.80))
    AEG_PK_EW    = part("infantry/aegis_pack_ew_comm.glb",       0.78, "z",      yaw=270.0,ground_z=None, offset=(-0.22, 0.0, 0.82))
    AEG_PK_PLS   = part("infantry/aegis_pack_plasma_tank.glb",   0.64, "z",      yaw=270.0,ground_z=None, offset=(-0.22, 0.0, 0.78))

    # --- AEGIS Infantry (15 units) ---
    # Wave 0 exact calibrated heroes (IDs 13, 95, 96):
    add(make_inf(13, "aegis_line",      "infantry/aegis_body_trooper.glb",   "infantry/aegis_wep_pulse_rifle.glb",  "rifle",    wep_size=0.88, wep_yaw=-8.0, wep_off=(0.30, -0.05, 0.78), world_span=2.10, anchor_y=0.78, scale=0.215))
    add(make_inf(95, "aegis_grenadier", "infantry/aegis_body_trooper.glb",   "infantry/aegis_wep_rotary_agl.glb",   "heavy",    wep_size=0.90, wep_yaw=-8.0, wep_off=(0.30, -0.06, 0.70), world_span=2.25, anchor_y=0.78, scale=0.230))
    add(make_inf(96, "aegis_atgm",      "infantry/aegis_body_trooper.glb",   "infantry/aegis_wep_missile_tube.glb", "shoulder", wep_size=1.08, wep_yaw=0.0,  wep_pitch=-12.0, wep_off=(0.14, -0.18, 0.95), world_span=2.45, anchor_y=0.80, scale=0.250))

    add(make_inf(0,  "aegis_breacher",  "infantry/aegis_body_trooper.glb",   "infantry/aegis_wep_shotgun.glb",      "shield",   wep_size=0.84, wep_yaw=-4.0, wep_off=(0.32, -0.16, 0.76), offhand=AEG_SHD_OFF, world_span=2.25, scale=0.230))
    add(make_inf(1,  "aegis_jumper",    "infantry/aegis_body_recon_exo.glb", "infantry/aegis_wep_pulse_rifle.glb",  "rifle",    wep_size=0.86, wep_yaw=-8.0, wep_off=(0.30, -0.05, 0.78), backpack=AEG_PK_JET, world_span=2.25, scale=0.230))
    add(make_inf(2,  "aegis_phase",     "infantry/aegis_body_recon_exo.glb", "infantry/aegis_wep_plasma_lance.glb", "rifle",    wep_size=0.92, wep_yaw=-8.0, wep_off=(0.30, -0.05, 0.76), world_span=2.20, scale=0.225))
    add(make_inf(3,  "aegis_sniper",    "infantry/aegis_body_recon_exo.glb", "infantry/aegis_wep_rail_sniper.glb",  "sniper",   wep_size=1.18, wep_yaw=-6.0, wep_off=(0.36, -0.05, 0.79), world_span=2.45, scale=0.250))
    add(make_inf(5,  "aegis_ew_team",   "infantry/aegis_body_recon_exo.glb", "infantry/aegis_wep_pulse_rifle.glb",  "rifle",    wep_size=0.84, wep_yaw=-8.0, wep_off=(0.28, -0.05, 0.78), backpack=AEG_PK_EW, world_span=2.30, scale=0.235))
    add(make_inf(8,  "aegis_cmd_inf",   "infantry/aegis_body_trooper.glb",   "infantry/aegis_wep_pulse_rifle.glb",  "rifle",    wep_size=0.88, wep_yaw=-8.0, wep_off=(0.30, -0.05, 0.78), backpack=AEG_PK_EW, world_span=2.30, scale=0.235))
    add(make_inf(14, "aegis_sentinel",  "infantry/aegis_body_trooper.glb",   "infantry/aegis_wep_missile_tube.glb", "shoulder", wep_size=1.12, wep_yaw=0.0,  wep_pitch=-10.0, wep_off=(0.14, -0.18, 0.94), backpack=AEG_PK_EW, world_span=2.45, scale=0.250))
    add(make_inf(15, "aegis_hmg",       "infantry/aegis_body_trooper.glb",   "infantry/aegis_wep_rotary_agl.glb",   "heavy",    wep_size=0.96, wep_yaw=-6.0, wep_off=(0.32, -0.06, 0.68), backpack=AEG_PK_PLS, world_span=2.30, scale=0.235))
    add(make_inf(16, "aegis_pacifier",  "infantry/aegis_body_trooper.glb",   "infantry/aegis_wep_plasma_lance.glb", "shield",   wep_size=0.90, wep_yaw=-4.0, wep_off=(0.32, -0.16, 0.74), offhand=AEG_SHD_OFF, world_span=2.25, scale=0.230))
    add(make_inf(18, "aegis_specter",   "infantry/aegis_body_recon_exo.glb", "infantry/aegis_wep_shotgun.glb",      "rifle",    wep_size=0.88, wep_yaw=-8.0, wep_off=(0.30, -0.05, 0.78), world_span=2.15, scale=0.220))
    add(make_inf(94, "aegis_jaeger",    "infantry/aegis_body_recon_exo.glb", "infantry/aegis_wep_pulse_rifle.glb",  "rifle",    wep_size=0.90, wep_yaw=-8.0, wep_off=(0.30, -0.05, 0.78), world_span=2.15, scale=0.220))
    add(make_inf(97, "aegis_solaris",   "infantry/aegis_body_trooper.glb",   "infantry/aegis_wep_plasma_lance.glb", "flamer",   wep_size=0.98, wep_yaw=-6.0, wep_off=(0.32, -0.06, 0.70), backpack=AEG_PK_PLS, world_span=2.30, scale=0.235))

    # --- AEGIS Ground Vehicles (21 units: 3 shared hulls!) ---
    # Heavy Tracked Hull family (anchor: aegis_paladin_mbt)
    add(make_tank(19, "aegis_paladin_mbt",   AEG_HULL_HVY, AEG_TUR_RAIL))
    add(make_tank(101,"aegis_centurion_mbt", AEG_HULL_HVY, AEG_TUR_WEDG, reuse_body="aegis_paladin_mbt"))
    add(make_tank(22, "aegis_javelin_td",    AEG_HULL_HVY, part("vehicles/aegis_turret_rail_mbt.glb", 2.42, "max_xy", yaw=90.0, ground_z=None, offset=(0.08, 0, 0), sink_z=0.12, auto_ring="bottom"), reuse_body="aegis_paladin_mbt"))
    add(make_tank(6,  "aegis_razorback_ifv", AEG_HULL_HVY, AEG_TUR_IFV,  reuse_body="aegis_paladin_mbt", scale=0.270))
    add(make_tank(98, "aegis_striker_ifv",   AEG_HULL_HVY, AEG_TUR_IFV,  dorsal_cfg=part("vehicles/aegis_turret_gmlrs_sam.glb", 0.72, "max_xy", yaw=90.0, ground_z=None, offset=(-0.20, 0, 0), sink_z=0.22), reuse_body="aegis_paladin_mbt", scale=0.275))
    add(make_tank(24, "aegis_verdict_sph",   AEG_HULL_HVY, AEG_TUR_SPH,  reuse_body="aegis_paladin_mbt", world_span=3.65, scale=0.305))
    add(make_tank(26, "aegis_lance_cbr",     AEG_HULL_HVY, AEG_TUR_SPH,  dorsal_cfg=part("vehicles/aegis_deck_radar_mast.glb", 0.68, "max_xy", yaw=90.0, ground_z=None, offset=(-0.22, 0, 0), sink_z=0.24), reuse_body="aegis_paladin_mbt", world_span=3.65, scale=0.305))
    add(make_tank(103,"aegis_arrowhead_mlrs",AEG_HULL_HVY, AEG_TUR_SAM,  reuse_body="aegis_paladin_mbt", scale=0.290))
    add(make_tank(27, "aegis_halcyon_flak",  AEG_HULL_HVY, AEG_TUR_IFV,  dorsal_cfg=part("vehicles/aegis_deck_radar_mast.glb", 0.70, "max_xy", yaw=90.0, ground_z=None, offset=(-0.22, 0, 0), sink_z=0.24), reuse_body="aegis_paladin_mbt", scale=0.285))

    # 6x6 Wheeled Hull family (anchor: aegis_bulwark_apc)
    add(make_tank(10, "aegis_bulwark_apc",   AEG_HULL_6X6, part("vehicles/aegis_turret_ifv_twin40.glb", 1.15, "max_xy", yaw=90.0, ground_z=None, offset=(0.06, 0, 0), sink_z=0.10, auto_ring="bottom"), scale=0.265))
    add(make_tank(9,  "aegis_mule_supply",   AEG_HULL_6X6, None,         deck_cfg=AEG_DECK_SUP, scale=0.275))
    add(make_tank(12, "aegis_fob_hauler",    AEG_HULL_6X6, None,         deck_cfg=part("vehicles/aegis_deck_supply_crane.glb", 1.98, "max_xy", yaw=90.0, ground_z=None, offset=(-0.08, 0, 0), sink_z=0.05, auto_ring="bottom"), scale=0.295))
    add(make_tank(17, "aegis_argus_gsr",     AEG_HULL_6X6, AEG_DECK_RAD, reuse_body="aegis_bulwark_apc", scale=0.265))
    add(make_tank(92, "aegis_justicar_cmd",  AEG_HULL_6X6, AEG_TUR_IFV,  dorsal_cfg=part("vehicles/aegis_deck_radar_mast.glb", 0.68, "max_xy", yaw=90.0, ground_z=None, offset=(-0.18, 0, 0), sink_z=0.24), reuse_body="aegis_bulwark_apc", scale=0.270))
    add(make_tank(99, "aegis_dragoon_rec",   AEG_HULL_6X6, part("vehicles/aegis_turret_wedge_mbt.glb", 1.75, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.10, auto_ring="bottom"), reuse_body="aegis_bulwark_apc", scale=0.270))
    add(make_tank(23, "aegis_whisper_mrt",   AEG_HULL_6X6, part("vehicles/aegis_turret_sph155.glb", 1.48, "max_xy", yaw=90.0, ground_z=None, offset=(-0.08, 0, 0), sink_z=0.12, auto_ring="bottom"), reuse_body="aegis_bulwark_apc", scale=0.270))
    add(make_tank(25, "aegis_shroud_smk",    AEG_HULL_6X6, part("vehicles/aegis_turret_gmlrs_sam.glb", 1.38, "max_xy", yaw=90.0, ground_z=None, offset=(-0.06, 0, 0), sink_z=0.10, auto_ring="bottom"), reuse_body="aegis_bulwark_apc", scale=0.270))
    add(make_tank(28, "aegis_osam",          AEG_HULL_6X6, AEG_TUR_SAM,  reuse_body="aegis_bulwark_apc", scale=0.275))
    add(make_tank(104,"aegis_patriot_sam",   AEG_HULL_6X6, part("vehicles/aegis_turret_gmlrs_sam.glb", 1.54, "max_xy", yaw=90.0, ground_z=None, offset=(-0.06, 0, 0), sink_z=0.12, auto_ring="bottom"), dorsal_cfg=part("vehicles/aegis_deck_radar_mast.glb", 0.66, "max_xy", yaw=90.0, ground_z=None, offset=(-0.24, 0, 0), sink_z=0.28), reuse_body="aegis_bulwark_apc", world_span=3.65, anchor_y=0.72, scale=0.305))

    # Hover Skiff Hull (CAV Lancer)
    add(make_tank(20, "aegis_lancer_hover",  AEG_HULL_HOV, AEG_TUR_RAIL, scale=0.285))

    # --- AEGIS Walkers (4 units: 2 shared leg chassis!) ---
    add(make_walker(7,  "aegis_vanguard_mech", AEG_LEGS_STR, AEG_TOR_STR, pod_l=AEG_POD_ACL, pod_r=AEG_POD_AC))
    add(make_walker(11, "aegis_warden_cmd",    AEG_LEGS_STR, AEG_TOR_STR, pod_l=AEG_POD_ACL, pod_r=AEG_POD_AC, dorsal_cfg=part("vehicles/aegis_deck_radar_mast.glb", 0.68, "max_xy", yaw=90.0, ground_z=None, sink_z=0.20), reuse_body="aegis_vanguard_mech"))
    add(make_walker(21, "aegis_bastion_siege", AEG_LEGS_STR, AEG_TOR_STR, pod_l=part("walkers/aegis_pod_autocannon.glb", 1.30, "max_xy", yaw=90.0, ground_z=None, offset=(0.18, -0.02, -0.02), mirror_y=True), pod_r=part("walkers/aegis_pod_autocannon.glb", 1.30, "max_xy", yaw=90.0, ground_z=None, offset=(0.18, -0.02, -0.02)), reuse_body="aegis_vanguard_mech", scale=0.340))
    add(make_walker(102,"aegis_thor_quad",     AEG_LEGS_QUD, AEG_TUR_RAIL, dorsal_cfg=part("vehicles/aegis_turret_gmlrs_sam.glb", 0.72, "max_xy", yaw=90.0, ground_z=None, offset=(-0.22, 0, 0), sink_z=0.14), legs_kind="quad", anim_frames=9, scale=0.345))

    # --- AEGIS Aircraft (6 units: 4 airframes!) ---
    add(make_air(4,  "aegis_kestrel_uav",    "aircraft/aegis_air_kestrel_uav.glb",   size=1.85, scale=0.250))
    add(make_air(100,"aegis_oracle_awacs",   "aircraft/aegis_air_kestrel_uav.glb",   size=2.05, dorsal_cfg=part("vehicles/aegis_deck_radar_mast.glb", 0.65, "max_xy", yaw=90.0, ground_z=None, sink_z=0.20), scale=0.270))
    add(make_air(29, "aegis_valkyrie_gun",   "aircraft/aegis_air_valkyrie_vtol.glb", size=2.40, scale=0.330))
    add(make_air(105,"aegis_seraphim_cas",   "aircraft/aegis_air_valkyrie_vtol.glb", size=2.55, scale=0.345))
    add(make_air(93, "aegis_pelican_supply", "aircraft/aegis_air_pelican_cargo.glb", size=2.55, scale=0.340))
    add(make_air(30, "aegis_peregrine_sead", "aircraft/aegis_air_falcon_jet.glb",    size=2.55, scale=0.340))
    add(make_air(106,"aegis_falcon_intc",    "aircraft/aegis_air_falcon_jet.glb",    size=2.45, scale=0.335))

    # =========================================================================
    # SHARED MODULAR PARTS — FERRUM-9 // FOUNDRY (46 units)
    # =========================================================================
    FER_HULL_HVY = part("vehicles/ferrum_hull_heavy.glb",        2.10, "max_xy", yaw=90.0, ground_z=0.0)
    FER_HULL_APC = part("vehicles/ferrum_hull_apc_tracked.glb",  2.00, "max_xy", yaw=90.0, ground_z=0.0)
    FER_HULL_8X8 = part("vehicles/ferrum_hull_8x8_truck.glb",    2.25, "max_xy", yaw=90.0, ground_z=0.0)

    FER_TUR_M80  = part("vehicles/ferrum_turret_mbt125.glb",     2.25, "max_xy", yaw=90.0, ground_z=None, offset=(0.06, 0, 0), sink_z=0.08, auto_ring="bottom")
    FER_TUR_BMPT = part("vehicles/ferrum_turret_bmpt.glb",       1.68, "max_xy", yaw=90.0, ground_z=None, offset=(0.06, 0, 0), sink_z=0.14, auto_ring="bottom")
    FER_TUR_T72  = part("vehicles/ferrum_turret_t72_dome.glb",   2.18, "max_xy", yaw=90.0, ground_z=None, offset=(0.06, 0, 0), sink_z=0.08, auto_ring="bottom")
    FER_TUR_KILN = part("vehicles/ferrum_turret_kiln_flame.glb", 1.72, "max_xy", yaw=90.0, ground_z=None, offset=(0.06, 0, 0), sink_z=0.10, auto_ring="bottom")
    FER_TUR_SPH  = part("vehicles/ferrum_turret_203_sph.glb",    2.40, "max_xy", yaw=90.0, ground_z=None, offset=(-0.06, 0, 0), sink_z=0.08, auto_ring="bottom")
    FER_TUR_MLRS = part("vehicles/ferrum_turret_mlrs_tos.glb",   1.78, "max_xy", yaw=90.0, ground_z=None, offset=(-0.06, 0, 0), sink_z=0.08, auto_ring="bottom")
    FER_TUR_AA   = part("vehicles/ferrum_turret_shredder_sam.glb",1.75,"max_xy", yaw=90.0, ground_z=None, offset=(0.02, 0, 0), sink_z=0.08, auto_ring="bottom")
    FER_DECK_CRN = part("vehicles/ferrum_deck_crane_silo.glb",   1.48, "max_xy", yaw=90.0, ground_z=None, offset=(-0.34, 0, 0), sink_z=0.40, auto_ring="bottom")
    FER_DECK_EW  = part("vehicles/ferrum_deck_drill_jammer.glb", 1.45, "max_xy", yaw=90.0, ground_z=None, offset=(-0.04, 0, 0), sink_z=0.08, auto_ring="bottom")

    FER_SHD_OFF  = part("infantry/ferrum_offhand_slag_shield.glb",0.88,"z",      yaw=90.0, ground_z=None, offset=(0.30, 0.22, 0.58))
    FER_PK_BAN   = part("infantry/ferrum_pack_banner_spire.glb", 0.92, "z",      yaw=270.0,ground_z=None, offset=(-0.22, 0.0, 0.88))
    FER_PK_FUEL  = part("infantry/ferrum_pack_fuel_tanks.glb",   0.70, "z",      yaw=270.0,ground_z=None, offset=(-0.22, 0.0, 0.78))
    FER_PK_DROP  = part("infantry/ferrum_pack_droppack.glb",     0.72, "z",      yaw=270.0,ground_z=None, offset=(-0.22, 0.0, 0.80))

    # --- FERRUM-9 Infantry (14 units) ---
    add(make_inf(35, "ferrum_husk",       "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_autorifle.glb",      "rifle",    wep_size=0.88, wep_yaw=-8.0, wep_off=(0.30, -0.05, 0.78), world_span=2.10, scale=0.215))
    add(make_inf(112,"ferrum_ironguard",  "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_autorifle.glb",      "rifle",    wep_size=0.92, wep_yaw=-8.0, wep_off=(0.30, -0.05, 0.78), backpack=FER_PK_FUEL, world_span=2.18, scale=0.222))
    add(make_inf(36, "ferrum_overseer",   "infantry/ferrum_body_exosuit.glb", "infantry/ferrum_wep_autorifle.glb",      "rifle",    body_size=1.34, wep_size=0.92, wep_yaw=-8.0, wep_off=(0.32, -0.05, 0.82), backpack=FER_PK_BAN, world_span=2.45, scale=0.250))
    add(make_inf(108,"ferrum_commissar",  "infantry/ferrum_body_exosuit.glb", "infantry/ferrum_wep_rotary_hmg.glb",     "heavy",    body_size=1.36, wep_size=0.95, wep_yaw=-8.0, wep_off=(0.32, -0.06, 0.72), backpack=FER_PK_BAN, world_span=2.50, scale=0.255))
    add(make_inf(37, "ferrum_slagcutter", "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_autorifle.glb",      "shield",   wep_size=0.84, wep_yaw=-4.0, wep_off=(0.32, -0.16, 0.76), offhand=FER_SHD_OFF, world_span=2.25, scale=0.230))
    add(make_inf(38, "ferrum_furnace",    "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_thermo_flamer.glb",  "flamer",   wep_size=0.98, wep_yaw=-6.0, wep_off=(0.32, -0.06, 0.72), backpack=FER_PK_FUEL, world_span=2.30, scale=0.235))
    add(make_inf(39, "ferrum_hammer_at",  "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_rpg_manpads.glb",    "shoulder", wep_size=1.10, wep_yaw=0.0,  wep_pitch=-10.0, wep_off=(0.14, -0.18, 0.95), world_span=2.45, anchor_y=0.80, scale=0.250))
    add(make_inf(111,"ferrum_igla_aa",    "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_rpg_manpads.glb",    "shoulder", wep_size=1.12, wep_yaw=0.0,  wep_pitch=-16.0, wep_off=(0.14, -0.18, 0.96), backpack=FER_PK_DROP, world_span=2.45, anchor_y=0.80, scale=0.250))
    add(make_inf(40, "ferrum_exosuit",    "infantry/ferrum_body_exosuit.glb", "infantry/ferrum_wep_rotary_hmg.glb",     "heavy",    body_size=1.38, wep_size=1.02, wep_yaw=-6.0, wep_off=(0.34, -0.06, 0.72), world_span=2.40, scale=0.245))
    add(make_inf(110,"ferrum_kiln_ags",   "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_rotary_hmg.glb",     "heavy",    wep_size=0.94, wep_yaw=-6.0, wep_off=(0.32, -0.06, 0.70), world_span=2.25, scale=0.230))
    add(make_inf(41, "ferrum_sapper",     "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_thermo_flamer.glb",  "flamer",   wep_size=0.92, wep_yaw=-6.0, wep_off=(0.30, -0.06, 0.72), world_span=2.20, scale=0.225))
    add(make_inf(46, "ferrum_spotter",    "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_thermal_sniper.glb", "sniper",   wep_size=1.16, wep_yaw=-6.0, wep_off=(0.36, -0.05, 0.78), world_span=2.45, scale=0.250))
    add(make_inf(113,"ferrum_spetsnaz",   "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_thermal_sniper.glb", "sniper",   wep_size=1.12, wep_yaw=-6.0, wep_off=(0.34, -0.05, 0.78), backpack=FER_PK_DROP, world_span=2.45, scale=0.250))
    add(make_inf(109,"ferrum_vdv",        "infantry/ferrum_body_trooper.glb", "infantry/ferrum_wep_autorifle.glb",      "rifle",    wep_size=0.90, wep_yaw=-8.0, wep_off=(0.30, -0.05, 0.78), backpack=FER_PK_DROP, world_span=2.25, scale=0.230))

    # --- FERRUM-9 Ground Vehicles (26 units: 3 shared hulls!) ---
    # Heavy MBT Hull family (Wave 0 exact heroes IDs 50 & 116 already baked!)
    add(make_tank(50, "ferrum_mbt",         FER_HULL_HVY, FER_TUR_M80))
    add(make_tank(116,"ferrum_bmpt",        FER_HULL_HVY, FER_TUR_BMPT, reuse_body="ferrum_mbt"))
    add(make_tank(49, "ferrum_t72_mbt",     FER_HULL_HVY, FER_TUR_T72,  reuse_body="ferrum_mbt"))
    add(make_tank(32, "ferrum_tcmd_mbt",    FER_HULL_HVY, FER_TUR_M80,  dorsal_cfg=part("vehicles/ferrum_deck_drill_jammer.glb", 0.68, "max_xy", yaw=90.0, ground_z=None, offset=(-0.22, 0, 0), sink_z=0.22), reuse_body="ferrum_mbt"))
    add(make_tank(52, "ferrum_kiln_flame",  FER_HULL_HVY, FER_TUR_KILN, reuse_body="ferrum_mbt"))
    add(make_tank(53, "ferrum_anvil_td",    FER_HULL_HVY, part("vehicles/ferrum_turret_203_sph.glb", 2.28, "max_xy", yaw=90.0, pitch=12.0, ground_z=None, offset=(0.06, 0, 0), sink_z=0.14, auto_ring="bottom"), reuse_body="ferrum_mbt"))
    add(make_tank(55, "ferrum_vulcan_sph",  FER_HULL_HVY, FER_TUR_SPH,  reuse_body="ferrum_mbt", world_span=3.65, scale=0.305))
    add(make_tank(117,"ferrum_pion_203",    FER_HULL_HVY, part("vehicles/ferrum_turret_203_sph.glb", 2.58, "max_xy", yaw=90.0, ground_z=None, offset=(-0.08, 0, 0), sink_z=0.06, auto_ring="bottom"), reuse_body="ferrum_mbt", world_span=3.75, scale=0.315))
    add(make_tank(57, "ferrum_smelter_tos", FER_HULL_HVY, FER_TUR_MLRS, reuse_body="ferrum_mbt", scale=0.295))
    add(make_tank(58, "ferrum_shredder_aa", FER_HULL_HVY, FER_TUR_AA,   reuse_body="ferrum_mbt", scale=0.290))

    # Tracked APC Hull family (anchor: ferrum_bxa_apc)
    add(make_tank(42, "ferrum_bxa_apc",     FER_HULL_APC, part("vehicles/ferrum_turret_bmpt.glb", 1.15, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.12, auto_ring="bottom"), scale=0.265))
    add(make_tank(43, "ferrum_boar_ifv",    FER_HULL_APC, FER_TUR_BMPT, reuse_body="ferrum_bxa_apc", scale=0.275))
    add(make_tank(44, "ferrum_mole_drill",  FER_HULL_APC, FER_TUR_KILN, reuse_body="ferrum_bxa_apc", scale=0.275))
    add(make_tank(31, "ferrum_foreman_cmd", FER_HULL_APC, FER_DECK_EW,  reuse_body="ferrum_bxa_apc", scale=0.270))
    add(make_tank(48, "ferrum_hound_gsr",   FER_HULL_APC, part("vehicles/ferrum_deck_drill_jammer.glb", 1.32, "max_xy", yaw=90.0, ground_z=None, offset=(0.0, 0, 0), sink_z=0.10, auto_ring="bottom"), reuse_body="ferrum_bxa_apc", scale=0.265))
    add(make_tank(60, "ferrum_jammer_ew",   FER_HULL_APC, part("vehicles/ferrum_deck_drill_jammer.glb", 1.62, "max_xy", yaw=90.0, ground_z=None, offset=(-0.04, 0, 0), sink_z=0.08, auto_ring="bottom"), reuse_body="ferrum_bxa_apc", scale=0.275))
    add(make_tank(54, "ferrum_sledge_mrt",  FER_HULL_APC, part("vehicles/ferrum_turret_203_sph.glb", 1.52, "max_xy", yaw=90.0, ground_z=None, offset=(-0.06, 0, 0), sink_z=0.12, auto_ring="bottom"), reuse_body="ferrum_bxa_apc", scale=0.270))
    add(make_tank(59, "ferrum_pike_sam",    FER_HULL_APC, FER_TUR_AA,   reuse_body="ferrum_bxa_apc", scale=0.280))
    add(make_tank(118,"ferrum_arrow_sam",   FER_HULL_APC, part("vehicles/ferrum_turret_mlrs_tos.glb", 1.48, "max_xy", yaw=90.0, ground_z=None, offset=(-0.04, 0, 0), sink_z=0.10, auto_ring="bottom"), reuse_body="ferrum_bxa_apc", scale=0.275))
    add(make_tank(115,"ferrum_viper_atgm",  FER_HULL_APC, part("vehicles/ferrum_turret_bmpt.glb", 1.52, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.12, auto_ring="bottom"), reuse_body="ferrum_bxa_apc", scale=0.270))
    add(make_tank(114,"ferrum_caiman_pt76", FER_HULL_APC, part("vehicles/ferrum_turret_t72_dome.glb", 1.78, "max_xy", yaw=90.0, ground_z=None, offset=(0.06, 0, 0), sink_z=0.10, auto_ring="bottom"), reuse_body="ferrum_bxa_apc", scale=0.270))

    # 8x8 Armored Truck family (anchor: ferrum_hopper_sup — flatbed sits ~0.40 below front cab roof!)
    add(make_tank(33, "ferrum_hopper_sup",  FER_HULL_8X8, None,         deck_cfg=FER_DECK_CRN, scale=0.285))
    add(make_tank(34, "ferrum_salvage_slv", FER_HULL_8X8, None,         deck_cfg=part("vehicles/ferrum_deck_crane_silo.glb", 1.56, "max_xy", yaw=90.0, ground_z=None, offset=(-0.34, 0, 0), sink_z=0.40, auto_ring="bottom"), scale=0.295))
    add(make_tank(107,"ferrum_fob_depot",   FER_HULL_8X8, None,         deck_cfg=part("vehicles/ferrum_deck_crane_silo.glb", 1.66, "max_xy", yaw=90.0, ground_z=None, offset=(-0.32, 0, 0), sink_z=0.38, auto_ring="bottom"), scale=0.305))
    add(make_tank(56, "ferrum_brimstone_mlrs",FER_HULL_8X8, part("vehicles/ferrum_turret_mlrs_tos.glb", 1.48, "max_xy", yaw=90.0, ground_z=None, offset=(-0.34, 0, 0), sink_z=0.40, auto_ring="bottom"), scale=0.295))
    add(make_tank(47, "ferrum_jackal_rec",  FER_HULL_8X8, part("vehicles/ferrum_turret_bmpt.glb", 1.24, "max_xy", yaw=90.0, ground_z=None, offset=(-0.30, 0, 0), sink_z=0.40, auto_ring="bottom"), scale=0.265))

    # --- FERRUM-9 Walker (1 unit: Goliath Quad-Mech) ---
    add(make_walker(
        51, "ferrum_goliath_quad",
        part("walkers/ferrum_legs_goliath_quad.glb", 1.12, "z", yaw=45.0, ground_z=0.0, auto_ring="top"),
        part("walkers/ferrum_torso_goliath.glb",     1.22, "max_xy", yaw=90.0, ground_z=None, sink_z=0.10, auto_ring="bottom"),
        pod_l=part("vehicles/ferrum_turret_mlrs_tos.glb", 0.78, "max_xy", yaw=90.0, ground_z=None, offset=(0.06, -0.02, 0.06)),
        pod_r=part("vehicles/ferrum_turret_bmpt.glb",     0.92, "max_xy", yaw=90.0, ground_z=None, offset=(0.14, -0.04, 0.00)),
        legs_kind="quad", anim_frames=9, scale=0.350,
    ))

    # --- FERRUM-9 Aircraft (5 units: 3 airframes!) ---
    add(make_air(45, "ferrum_moth_uav",    "aircraft/ferrum_air_moth_drone.glb", size=1.85, scale=0.255))
    add(make_air(61, "ferrum_wasp_hind",   "aircraft/ferrum_air_hind_vtol.glb",  size=2.45, scale=0.335))
    add(make_air(119,"ferrum_ka50_shark",  "aircraft/ferrum_air_hind_vtol.glb",  size=2.35, scale=0.325))
    add(make_air(121,"ferrum_hornet_rkt",  "aircraft/ferrum_air_hind_vtol.glb",  size=2.25, scale=0.315))
    add(make_air(120,"ferrum_frog_sead",   "aircraft/ferrum_air_frog_sead.glb",  size=2.55, scale=0.340))

    # =========================================================================
    # SHARED MODULAR PARTS — CHIMERA // VELVET NULL (45 units)
    # =========================================================================
    CHI_HULL_HOV = part("vehicles/chimera_hull_hover_heavy.glb", 2.15, "max_xy", yaw=90.0, ground_z=0.14)
    CHI_HULL_6X6 = part("vehicles/chimera_hull_stealth_6x6.glb", 1.98, "max_xy", yaw=90.0, ground_z=0.0)

    CHI_TUR_RAIL = part("vehicles/chimera_turret_twin_rail.glb", 2.25, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.08, auto_ring="bottom")
    CHI_TUR_IFV  = part("vehicles/chimera_turret_ifv_light.glb", 1.65, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.08, auto_ring="bottom")
    CHI_TUR_MLRS = part("vehicles/chimera_turret_bio_mlrs.glb",  1.46, "max_xy", yaw=90.0, ground_z=None, offset=(-0.04, 0, 0), sink_z=0.16, auto_ring="bottom")
    CHI_TUR_AA   = part("vehicles/chimera_turret_laser_sam.glb", 1.72, "max_xy", yaw=90.0, ground_z=None, offset=(0.02, 0, 0), sink_z=0.08, auto_ring="bottom")
    CHI_DECK_EW  = part("vehicles/chimera_deck_cyber_ew.glb",    1.45, "max_xy", yaw=90.0, ground_z=None, offset=(0.0, 0, 0), sink_z=0.08, auto_ring="bottom")
    CHI_DECK_SUP = part("vehicles/chimera_deck_cocoon_supply.glb",1.75,"max_xy", yaw=90.0, ground_z=None, offset=(-0.08, 0, 0), sink_z=0.08, auto_ring="bottom")

    CHI_LEGS_HVY = part("walkers/chimera_legs_heavy.glb",        1.18, "z",      yaw=90.0, ground_z=0.0, auto_ring="top")
    CHI_LEGS_SPD = part("walkers/chimera_legs_spider4.glb",      1.06, "z",      yaw=90.0, ground_z=0.0, auto_ring="top")
    CHI_TOR_HVY  = part("walkers/chimera_torso_heavy.glb",       1.18, "max_xy", yaw=90.0, ground_z=None, sink_z=0.10, auto_ring="bottom")
    CHI_POD_RAIL = part("walkers/chimera_pod_railgun.glb",       1.24, "max_xy", yaw=90.0, ground_z=None, offset=(0.20, -0.04, -0.02))
    CHI_POD_MIS  = part("walkers/chimera_pod_missile6.glb",      0.84, "max_xy", yaw=90.0, ground_z=None, offset=(0.02, -0.04, 0.02))
    CHI_POD_SON  = part("walkers/chimera_pod_sonic_needle.glb",  1.05, "max_xy", yaw=90.0, ground_z=None, offset=(0.12, -0.04, 0.00))

    CHI_PK_WING  = part("infantry/chimera_pack_wing_thrusters.glb",0.86,"z",     yaw=270.0,ground_z=None, offset=(-0.22, 0.0, 0.80))
    CHI_PK_HALO  = part("infantry/chimera_pack_holo_halo.glb",   0.88, "z",      yaw=270.0,ground_z=None, offset=(-0.22, 0.0, 0.84))

    # --- CHIMERA Infantry (14 units) ---
    # Note: twin_rail_at & needle_sniper pointed left in concept art -> yaw=180.0 (will be double-checked by orientation probe!)
    add(make_inf(66, "chimera_replicant",  "infantry/chimera_body_stalker.glb",    "infantry/chimera_wep_flechette.glb",     "rifle",    wep_size=0.88, wep_yaw=-8.0,  wep_off=(0.30, -0.05, 0.78), world_span=2.10, scale=0.215))
    add(make_inf(124,"chimera_chitin_inf", "infantry/chimera_body_chitin_exo.glb", "infantry/chimera_wep_flechette.glb",     "rifle",    body_size=1.34, wep_size=0.92, wep_yaw=-8.0, wep_off=(0.32, -0.05, 0.80), world_span=2.25, scale=0.230))
    add(make_inf(125,"chimera_scalpel_mg", "infantry/chimera_body_stalker.glb",    "infantry/chimera_wep_flechette.glb",     "heavy",    wep_size=0.98, wep_yaw=-6.0,  wep_off=(0.32, -0.06, 0.70), world_span=2.25, scale=0.230))
    add(make_inf(67, "chimera_banshee",    "infantry/chimera_body_chitin_exo.glb", "infantry/chimera_wep_psy_staff.glb",     "staff",    body_size=1.32, wep_size=1.18, wep_yaw=0.0, wep_pitch=-58.0, wep_off=(0.24, -0.14, 0.78), backpack=CHI_PK_HALO, world_span=2.50, scale=0.255))
    add(make_inf(122,"chimera_veil_cmd",   "infantry/chimera_body_stalker.glb",    "infantry/chimera_wep_psy_staff.glb",     "staff",    wep_size=1.15, wep_yaw=0.0,   wep_pitch=-58.0, wep_off=(0.24, -0.14, 0.76), backpack=CHI_PK_HALO, world_span=2.45, scale=0.250))
    add(make_inf(68, "chimera_mantis",     "infantry/chimera_body_stalker.glb",    "infantry/chimera_wep_flechette.glb",     "rifle",    wep_size=0.86, wep_yaw=-8.0,  wep_off=(0.30, -0.05, 0.78), backpack=CHI_PK_WING, world_span=2.25, scale=0.230))
    add(make_inf(69, "chimera_viper_tox",  "infantry/chimera_body_chitin_exo.glb", "infantry/chimera_wep_toxin_proj.glb",    "flamer",   body_size=1.30, wep_size=0.96, wep_yaw=-6.0, wep_off=(0.32, -0.06, 0.72), world_span=2.30, scale=0.235))
    add(make_inf(70, "chimera_razor_atgm", "infantry/chimera_body_stalker.glb",    "infantry/chimera_wep_twin_rail_at.glb",  "shoulder", wep_size=1.08, wep_yaw=180.0, wep_pitch=-10.0, wep_off=(0.18, -0.16, 0.92), world_span=2.45, anchor_y=0.80, scale=0.250))
    add(make_inf(126,"chimera_kraken_at",  "infantry/chimera_body_chitin_exo.glb", "infantry/chimera_wep_twin_rail_at.glb",  "heavy",    body_size=1.34, wep_size=1.06, wep_yaw=180.0, wep_off=(0.32, -0.06, 0.72), world_span=2.40, scale=0.245))
    add(make_inf(127,"chimera_vespa_aa",   "infantry/chimera_body_stalker.glb",    "infantry/chimera_wep_twin_rail_at.glb",  "shoulder", wep_size=1.08, wep_yaw=180.0, wep_pitch=-16.0, wep_off=(0.16, -0.16, 0.94), backpack=CHI_PK_WING, world_span=2.45, anchor_y=0.80, scale=0.250))
    add(make_inf(71, "chimera_harpy_jmp",  "infantry/chimera_body_stalker.glb",    "infantry/chimera_wep_flechette.glb",     "rifle",    wep_size=0.86, wep_yaw=-8.0,  wep_off=(0.30, -0.05, 0.78), backpack=CHI_PK_WING, world_span=2.30, scale=0.235))
    add(make_inf(72, "chimera_mirage_ew",  "infantry/chimera_body_stalker.glb",    "infantry/chimera_wep_flechette.glb",     "rifle",    wep_size=0.84, wep_yaw=-8.0,  wep_off=(0.28, -0.05, 0.78), backpack=CHI_PK_HALO, world_span=2.35, scale=0.240))
    add(make_inf(76, "chimera_widow_snp",  "infantry/chimera_body_stalker.glb",    "infantry/chimera_wep_needle_sniper.glb", "sniper",   wep_size=1.20, wep_yaw=180.0, wep_off=(0.36, -0.05, 0.78), world_span=2.45, scale=0.250))
    add(make_inf(78, "chimera_phantom",    "infantry/chimera_body_stalker.glb",    "infantry/chimera_wep_toxin_proj.glb",    "rifle",    wep_size=0.88, wep_yaw=-8.0,  wep_off=(0.30, -0.05, 0.76), world_span=2.15, scale=0.220))

    # --- CHIMERA Ground Vehicles (18 units: 2 shared hulls!) ---
    # Heavy Hover Hull family (anchor: chimera_hydra_mbt)
    add(make_tank(132,"chimera_hydra_mbt",     CHI_HULL_HOV, CHI_TUR_RAIL, scale=0.295))
    add(make_tank(81, "chimera_scorpion_mbt",  CHI_HULL_HOV, part("vehicles/chimera_turret_twin_rail.glb", 2.05, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.10, auto_ring="bottom"), reuse_body="chimera_hydra_mbt", scale=0.285))
    add(make_tank(74, "chimera_shade_ifv",     CHI_HULL_HOV, CHI_TUR_IFV,  reuse_body="chimera_hydra_mbt", scale=0.275))
    add(make_tank(128,"chimera_carapace_apc",  CHI_HULL_HOV, part("vehicles/chimera_turret_ifv_light.glb", 1.28, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.10, auto_ring="bottom"), reuse_body="chimera_hydra_mbt", scale=0.270))
    add(make_tank(129,"chimera_lynx_cav",      CHI_HULL_HOV, part("vehicles/chimera_turret_ifv_light.glb", 1.52, "max_xy", yaw=90.0, ground_z=None, offset=(0.06, 0, 0), sink_z=0.10, auto_ring="bottom"), reuse_body="chimera_hydra_mbt", scale=0.265))
    add(make_tank(88, "chimera_nightmare_ew",  CHI_HULL_HOV, CHI_DECK_EW,  reuse_body="chimera_hydra_mbt", scale=0.280))
    add(make_tank(64, "chimera_siphon_sup",    CHI_HULL_HOV, None,         deck_cfg=CHI_DECK_SUP, scale=0.280))
    add(make_tank(123,"chimera_cocoon_fob",    CHI_HULL_HOV, None,         deck_cfg=part("vehicles/chimera_deck_cocoon_supply.glb", 1.84, "max_xy", yaw=90.0, ground_z=None, offset=(-0.06, 0, 0), sink_z=0.14, auto_ring="bottom"), world_span=3.60, scale=0.300))

    # Stealth 6x6 Hull family (anchor: chimera_fang_rec)
    add(make_tank(73, "chimera_fang_rec",      CHI_HULL_6X6, part("vehicles/chimera_turret_ifv_light.glb", 1.38, "max_xy", yaw=90.0, ground_z=None, offset=(0.04, 0, 0), sink_z=0.10, auto_ring="bottom"), scale=0.255))
    add(make_tank(62, "chimera_wraith_cmd",    CHI_HULL_6X6, CHI_DECK_EW,  reuse_body="chimera_fang_rec", scale=0.260))
    add(make_tank(83, "chimera_stinger_mrt",   CHI_HULL_6X6, part("vehicles/chimera_turret_bio_mlrs.glb", 1.45, "max_xy", yaw=90.0, ground_z=None, offset=(-0.04, 0, 0), sink_z=0.10, auto_ring="bottom"), reuse_body="chimera_fang_rec", scale=0.265))
    add(make_tank(84, "chimera_venom_arty",    CHI_HULL_6X6, CHI_TUR_MLRS, reuse_body="chimera_fang_rec", scale=0.280))
    add(make_tank(85, "chimera_shriek_mlrs",   CHI_HULL_6X6, part("vehicles/chimera_turret_bio_mlrs.glb", 1.54, "max_xy", yaw=90.0, ground_z=None, offset=(-0.04, 0, 0), sink_z=0.16, auto_ring="bottom"), reuse_body="chimera_fang_rec", world_span=3.55, scale=0.285))
    add(make_tank(133,"chimera_reaper_sph",    CHI_HULL_6X6, part("vehicles/chimera_turret_twin_rail.glb", 2.38, "max_xy", yaw=90.0, pitch=-16.0, ground_z=None, offset=(-0.04, 0, 0), sink_z=0.08, auto_ring="bottom"), reuse_body="chimera_fang_rec", world_span=3.60, scale=0.300))
    add(make_tank(86, "chimera_needle_sam",    CHI_HULL_6X6, part("vehicles/chimera_turret_laser_sam.glb", 1.58, "max_xy", yaw=90.0, ground_z=None, offset=(0.0, 0, 0), sink_z=0.10, auto_ring="bottom"), reuse_body="chimera_fang_rec", scale=0.270))
    add(make_tank(87, "chimera_basilisk_aa",   CHI_HULL_6X6, CHI_TUR_AA,   reuse_body="chimera_fang_rec", scale=0.280))
    add(make_tank(134,"chimera_medusa_sam",    CHI_HULL_6X6, part("vehicles/chimera_turret_laser_sam.glb", 1.44, "max_xy", yaw=90.0, ground_z=None, offset=(0.02, 0, 0), sink_z=0.16, auto_ring="bottom"), dorsal_cfg=part("vehicles/chimera_deck_cyber_ew.glb", 0.50, "max_xy", yaw=90.0, ground_z=None, offset=(-0.16, 0, 0), sink_z=0.28), reuse_body="chimera_fang_rec", scale=0.285))

    # --- CHIMERA Walkers (6 units: 2 shared leg chassis — Gorgon Wave 0 already baked!) ---
    add(make_walker(131,"chimera_gorgon",       CHI_LEGS_HVY, CHI_TOR_HVY, pod_l=CHI_POD_MIS, pod_r=CHI_POD_RAIL))
    add(make_walker(80, "chimera_mantis_prime", CHI_LEGS_HVY, CHI_TOR_HVY, pod_l=CHI_POD_SON, pod_r=CHI_POD_RAIL, reuse_body="chimera_gorgon", scale=0.335))

    add(make_walker(63, "chimera_sovereign_cv", CHI_LEGS_SPD, CHI_DECK_EW, dorsal_cfg=part("walkers/chimera_pod_sonic_needle.glb", 0.54, "max_xy", yaw=90.0, ground_z=None, offset=(0.14, 0, 0), sink_z=0.26), legs_kind="quad", anim_frames=9, scale=0.310))
    add(make_walker(77, "chimera_tachikoma_gsr",CHI_LEGS_SPD, CHI_TUR_IFV, legs_kind="quad", anim_frames=9, reuse_body="chimera_sovereign_cv", scale=0.295))
    add(make_walker(79, "chimera_stalker_td",   CHI_LEGS_SPD, CHI_TUR_RAIL,legs_kind="quad", anim_frames=9, reuse_body="chimera_sovereign_cv", scale=0.315))
    add(make_walker(82, "chimera_flayer_sonic", CHI_LEGS_SPD, CHI_TOR_HVY, pod_l=CHI_POD_SON, pod_r=part("walkers/chimera_pod_sonic_needle.glb", 1.05, "max_xy", yaw=90.0, ground_z=None, offset=(0.12, -0.04, 0.00), mirror_y=True), legs_kind="quad", anim_frames=9, reuse_body="chimera_sovereign_cv", scale=0.320))

    # --- CHIMERA Aircraft (8 units: 3 airframes!) ---
    add(make_air(75, "chimera_owl_uav",        "aircraft/chimera_air_stealth_drone.glb", size=1.85, scale=0.250))
    add(make_air(130,"chimera_echo_sonar",     "aircraft/chimera_air_stealth_drone.glb", size=2.00, dorsal_cfg=part("vehicles/chimera_deck_cyber_ew.glb", 0.65, "max_xy", yaw=90.0, ground_z=None, sink_z=0.20), scale=0.265))
    add(make_air(65, "chimera_parasite_drop",  "aircraft/chimera_air_stealth_drone.glb", size=2.25, dorsal_cfg=part("vehicles/chimera_deck_cocoon_supply.glb", 0.82, "max_xy", yaw=90.0, ground_z=None, sink_z=0.22), scale=0.295))
    add(make_air(90, "chimera_locust_swarm",   "aircraft/chimera_air_stealth_drone.glb", size=1.65, scale=0.235))
    add(make_air(89, "chimera_nightjar_vtol",  "aircraft/chimera_air_nightjar_vtol.glb", size=2.45, scale=0.335))
    add(make_air(136,"chimera_serpent_vtol",   "aircraft/chimera_air_nightjar_vtol.glb", size=2.55, scale=0.345))
    add(make_air(91, "chimera_harbinger_sead", "aircraft/chimera_air_raven_jet.glb",     size=2.55, scale=0.340))
    add(make_air(135,"chimera_raven_intc",     "aircraft/chimera_air_raven_jet.glb",     size=2.45, scale=0.335))

    return recipes


def main():
    recipes = build_all()
    uids = sorted(r["unit_id"] for r in recipes.values())
    missing = sorted(set(range(137)) - set(uids))
    dups = [u for u in uids if uids.count(u) > 1]
    print(f"Total recipes: {len(recipes)} | Unique unit_ids: {len(set(uids))}")
    if missing:
        print(f"MISSING unit_ids: {missing}")
    if dups:
        print(f"DUPLICATE unit_ids: {sorted(set(dups))}")
    assert len(recipes) == 137 and not missing and not dups, "Recipe roster mismatch!"

    # Count unique GLBs referenced & reuse savings
    glbs = set()
    reused = 0
    for r in recipes.values():
        if "reuse_body_from" in r:
            reused += 1
        for k in ("body", "weapon", "offhand", "backpack", "hull", "turret", "deck", "dorsal", "legs", "torso", "pod_l", "pod_r", "airframe"):
            if k in r and isinstance(r[k], dict) and "glb" in r[k]:
                glbs.add(r[k]["glb"])
    print(f"Unique modular .glb parts referenced: {len(glbs)} | Shared chassis reuses: {reused} units")

    out_path = ROOT / "tools" / "kit_recipes.json"
    out_path.write_text(json.dumps(recipes, indent=2) + "\n")
    print(f"Wrote complete 137-unit modular recipe file -> {out_path}")


if __name__ == "__main__":
    main()
