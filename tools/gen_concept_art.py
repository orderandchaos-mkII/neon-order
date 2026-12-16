#!/usr/bin/env python3
"""
NEON ORDER — Modular 3D-Ready Studio Concept Art Generator (via fal.ai Imagen 4 / Flux Pro)

Generates clean, shadowless, flat-#D8D8D8 studio-grey PBR reference JPGs for every
modular part (unarmed A-pose bodies, standalone weapons/packs, turretless hulls w/
sealed circular bearing rings, standalone turrets/decks w/ bottom mounting collars,
waist-down mech legs, upper torsos, and standalone airframes).

Usage:
  python3 tools/gen_concept_art.py --only wave2_ferrum     # finish remaining 2 FERRUM aircraft
  python3 tools/gen_concept_art.py --only wave3_chimera    # generate all 22 CHIMERA parts
  python3 tools/gen_concept_art.py --all                   # generate any missing parts
"""

import argparse
import concurrent.futures
import json
import os
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
KIT_DIR = Path(
    "/home/orderandchaos/.gemini/antigravity-cli/brain/"
    "eaa3afdd-1e1f-430f-b273-d4646bdc5723/scratch/unit_kits"
)

STUDIO_RULES = (
    "Ultra-crisp hard-surface PBR 3D game asset studio product render on a SOLID FLAT UNIFORM "
    "NEUTRAL LIGHT GREY BACKGROUND (#D8D8D8). STRICTLY ZERO ground shadow, ZERO floor plane, "
    "ZERO terrain, ZERO stand, ZERO text, ZERO watermark, ZERO motion blur, ZERO fire or smoke. "
    "Even soft 360-degree studio turntable lighting, centered cleanly with generous margin."
)

FERRUM_STYLE = (
    "FERRUM-9 FOUNDRY Soviet-dieselpunk heavy industrial military palette: riveted weathered burnt "
    "safety-orange (#D9531E) and dark crimson-oxide steel armor plates, dark gunmetal steel "
    "hydraulics, bold yellow-and-black industrial hazard chevrons, and bright glowing furnace-amber "
    "optics, visors, and beacons."
)

CHIMERA_STYLE = (
    "CHIMERA VELVET NULL stealth cyber-biomechanical military palette: faceted matte royal "
    "amethyst-violet (#5B3A8A) and sleek obsidian-charcoal lacquer stealth armor, weathered "
    "bone-white sculpted brow and knee accent plates, dark gunmetal/teal trim, and intense glowing "
    "electric hot-magenta (#FF2ED1) optical visors, coil rails, and sensor slits."
)

PROMPTS = [
    # =========================================================================
    # WAVE 2 FERRUM-9 — Final 2 Aircraft Parts (24 & 25 of 25)
    # =========================================================================
    (
        "wave2_ferrum/24_air_hind_vtol.jpg",
        "1:1",
        f"Standalone HEAVY ARMORED ASSAULT GUNSHIP VTOL (Mi-24 Hind / Ka-50 inspired sci-fi heavy "
        f"gunship) floating cleanly in elevated front three-quarter studio view (armored tandem "
        f"cockpit nose pointing bottom-right). Use chunky twin armored ducted tilt-turbine lift "
        f"shrouds mounted on the upper flanks (NO flimsy thin spinning helicopter blades, NO landing "
        f"gear touching ground). Stepped armored bubble cockpit glowing furnace-amber inside, chin "
        f"twin autocannon turret, wide downward-angled stub wings carrying twin 12-tube rocket pods "
        f"and ATGM racks, heavy tail boom with stabilizer fins. {FERRUM_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave2_ferrum/25_air_frog_sead.jpg",
        "1:1",
        f"Standalone HEAVY ARMORED CLOSE-AIR-SUPPORT / SEAD ATTACK JET (Su-25 Frogfoot / A-10 "
        f"inspired brutalist industrial strike jet) floating cleanly in elevated front three-quarter "
        f"studio view (armored titanium nose pointing bottom-right, NO landing gear, NO exhaust flames). "
        f"Thick straight heavily-armored wings loaded with anti-radiation SEAD missiles and iron bomb "
        f"racks, twin bulky armored jet nacelles hugging the rear fuselage, twin canted tail fins, "
        f"armored glass canopy glowing furnace-amber with nose laser-designator optic pod. "
        f"{FERRUM_STYLE} {STUDIO_RULES}",
    ),

    # =========================================================================
    # WAVE 3 CHIMERA // VELVET NULL — All 22 Modular Parts (45 Units Total)
    # =========================================================================
    # --- Infantry Bodies (2) ---
    (
        "wave3_chimera/01_body_stalker.jpg",
        "3:4",
        f"Full-body standalone UNARMED sci-fi stealth recon shock-trooper body standing upright in "
        f"strict symmetrical A-POSE (arms angled 35 degrees outward from torso, empty open armored "
        f"hands, legs slightly apart, full armored boots visible). STRICTLY NO WEAPON, NO BACKPACK, "
        f"NO SHIELD. Front three-quarter studio view. Sleek faceted carapace stealth bodysuit with "
        f"sculpted obsidian undersuit, amethyst-violet layered ceramic chest and thigh plates, "
        f"bone-white shoulder ridge & shin guards, predatory angular stealth helmet with V-shaped "
        f"glowing hot-magenta optical visor slit and chest sensor node. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/02_body_chitin_exo.jpg",
        "1:1",
        f"Full-body standalone UNARMED heavy cyber-carapace EXOSUIT / GUARDIAN armor standing upright "
        f"in strict symmetrical A-POSE (heavy armored arms angled 35 degrees outward, empty mechanical "
        f"hands, wide armored greaves apart, full boots visible). STRICTLY NO WEAPON, NO BACKPACK, "
        f"NO SHIELD. Front three-quarter studio view. Broad-shouldered faceted mantis/chitin-plated "
        f"heavy assault power-armor with layered amethyst-violet and obsidian-black segmented carapace "
        f"pauldrons, bone-white horned helmet crest and chest chevron plates, and intense glowing "
        f"hot-magenta triple optical visor eyes and forearm energy vents. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    # --- Infantry Weapons & Packs (7) ---
    (
        "wave3_chimera/03_wep_flechette_carbine.jpg",
        "16:9",
        f"Standalone modular sci-fi stealth FLECHETTE ASSAULT CARBINE weapon prop floating cleanly "
        f"in horizontal slightly angled three-quarter side profile pointing strictly RIGHT (+X). "
        f"STRICTLY NO HANDS, NO SOLDIER. Sleek angular bullpup magnetic-accelerator carbine with "
        f"split twin-rail muzzle shroud, curved translucent magazine, faceted amethyst-violet and "
        f"obsidian stealth casing with bone-white top cheek piece, and bright glowing hot-magenta "
        f"accelerator coil strips and holographic target sight. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/04_wep_twin_rail_at.jpg",
        "16:9",
        f"Standalone modular heavy sci-fi TWIN-RAIL ANTI-TANK RAILGUN LAUNCHER weapon prop floating "
        f"cleanly in horizontal slightly angled three-quarter side profile pointing strictly RIGHT (+X). "
        f"STRICTLY NO HANDS, NO SOLDIER. Chunky shoulder-fired electromagnetic anti-armor rail cannon "
        f"with wide parallel twin magnetic accelerator rails, rear power capacitor block, dual "
        f"underslung pistol grips, faceted amethyst-violet and bone-white cowling, and fiercely "
        f"glowing hot-magenta plasma rail cores and side targeting optic. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/05_wep_needle_sniper.jpg",
        "16:9",
        f"Standalone modular sci-fi LONG-BARREL ELECTROMAGNETIC NEEDLE SNIPER RIFLE prop floating "
        f"cleanly in horizontal slightly angled three-quarter side profile pointing strictly RIGHT (+X). "
        f"STRICTLY NO HANDS, NO SOLDIER. Sleek elongated stealth precision rail-sniper with long "
        f"tapered split magnetic needle barrel, compact folded bipod stub, faceted obsidian and "
        f"amethyst-violet body with bone-white trim, and oversized angular stealth optic scope glowing "
        f"hot-magenta along the lens and magnetic rail channels. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/06_wep_toxin_projector.jpg",
        "16:9",
        f"Standalone modular sci-fi BIO-NEUROTOXIN CHEMICAL PROJECTOR heavy weapon prop floating "
        f"cleanly in horizontal slightly angled three-quarter side profile pointing strictly RIGHT (+X). "
        f"STRICTLY NO HANDS, NO SOLDIER, NO SPRAY/GAS. Chunky industrial-alien aerosol cannon with "
        f"twin glowing hot-magenta pressurized glass bio-vial cylinders locked under the barrel, "
        f"faceted obsidian & amethyst-violet armored shroud, bone-white nozzle cowling, and wide "
        f"tri-vented dispersal muzzle glowing magenta inside. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/07_wep_psy_staff.jpg",
        "16:9",
        f"Standalone modular sci-fi CYBER-PSYONIC RESONATOR STAFF / COMMAND LANCE prop floating "
        f"cleanly in horizontal slightly angled three-quarter profile pointing RIGHT (+X). STRICTLY "
        f"NO HANDS, NO SOLDIER. Sleek tactical high-tech electronic-warfare command lance with dark "
        f"obsidian shaft, faceted amethyst-violet grip housing, bone-white tuning-fork emitter prongs "
        f"at the tip cradling a bright glowing hot-magenta crystalline resonance emitter core and "
        f"teal capacitor rings. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/08_pack_wing_thrusters.jpg",
        "1:1",
        f"Standalone modular sci-fi STEALTH JUMP-WING THRUSTER BACKPACK (Harpy Jump-Raider winged "
        f"jetpack) floating cleanly in rear three-quarter studio view. STRICTLY NO SOLDIER, NO EXHAUST "
        f"FLAMES. Sleek swept-back folded angular carbon-amethyst stealth glider wing-fins mounted on "
        f"a compact armored jump-turbine spine pack with bone-white leading edges, twin vectoring "
        f"nozzles underneath, and intensely glowing hot-magenta turbine slits and wingtip nav nodes. "
        f"{CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/09_pack_holo_halo.jpg",
        "1:1",
        f"Standalone modular sci-fi HOLOGRAPHIC STEALTH-CLOAK & COMMAND HALO BACKPACK (Mirage / Veil "
        f"command ECM pack) floating cleanly in rear three-quarter studio view. STRICTLY NO SOLDIER. "
        f"Sleek faceted amethyst-violet and obsidian cyber-backpack topped with a rigid arched "
        f"half-ring projector halo / geometric radar crest clad in bone-white fins and lined with "
        f"bright glowing hot-magenta holographic projector emitter nodes and teal heatsink ribs. "
        f"{CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    # --- Ground Vehicle Hulls (2) ---
    (
        "wave3_chimera/10_hull_hover_heavy.jpg",
        "1:1",
        f"Standalone TURRETLESS HEAVY STEALTH HOVER-TANK HULL CHASSIS (Hydra / Scorpion hover hull "
        f"ONLY) in elevated front three-quarter isometric studio view (pointed twin-prong stealth bow "
        f"pointing bottom-right). STRICTLY ZERO TURRET, ZERO CANNON ON TOP! The sleek flat armored "
        f"top deck MUST feature a clean, flat, sealed circular dark-gunmetal turret bearing ring "
        f"centered on top so modular turrets snap onto it cleanly in Blender. Faceted stealth-boat "
        f"hover-tank hull with armored grav-thruster side skirts glowing hot-magenta along the lower "
        f"hover vents, sculpted amethyst-violet & obsidian hull plates, bone-white forward bow blades, "
        f"and bright hot-magenta forward sensor headlights. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/11_hull_stealth_6x6.jpg",
        "1:1",
        f"Standalone TURRETLESS STEALTH 6x6 WHEELED RECON / ASSAULT ARMORED CAR HULL CHASSIS ONLY "
        f"in elevated front three-quarter isometric studio view (faceted wedge nose pointing "
        f"bottom-right). STRICTLY ZERO TURRET, ZERO GUN, ZERO RADAR MAST ON TOP! The flat faceted "
        f"roof deck MUST have a clean, flat, sealed circular dark-gunmetal turret bearing ring "
        f"centered on top so modular turrets snap onto it cleanly in Blender. Low-slung angular "
        f"cyber-stealth 6x6 armored scout chassis with 6 rugged armored shroud-covered wheels, matte "
        f"amethyst-violet and obsidian faceted hull armor, bone-white front brow and wheel fenders, "
        f"and intense glowing hot-magenta slit headlights and wheel-hub trim diodes. "
        f"{CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    # --- Ground Vehicle Turrets & Decks (6) ---
    (
        "wave3_chimera/12_turret_twin_rail.jpg",
        "1:1",
        f"Standalone MODULAR HEAVY TWIN-BARREL RAILGUN TANK TURRET ONLY (Hydra Hover-MBT / Scorpion "
        f"turret) in elevated front three-quarter studio angle (long parallel electromagnetic railgun "
        f"barrels pointing bottom-right). STRICTLY ZERO TANK HULL, ZERO WHEELS BELOW IT! Show a clean "
        f"flat circular dark-gunmetal turret mounting collar underneath the base so it snaps cleanly "
        f"onto modular hulls in Blender. Sleek angular stealth-faceted wedge turret in matte royal "
        f"amethyst-violet & obsidian lacquer with bone-white armored brow plates, side capacitor "
        f"cheeks, and intensely glowing hot-magenta twin magnetic rail cores & optical targeting pod. "
        f"{CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/13_turret_ifv_light.jpg",
        "1:1",
        f"Standalone MODULAR COMPACT STEALTH IFV AUTOCANNON & ATGM TURRET ONLY (Shade / Lynx / Fang "
        f"recon turret) in elevated front three-quarter studio angle (sleek rotary/coil autocannon "
        f"barrel pointing bottom-right). STRICTLY ZERO VEHICLE HULL, ZERO WHEELS BELOW IT! Show a "
        f"clean flat circular dark-gunmetal turret mounting collar underneath the base. Low-profile "
        f"angular unmanned remote stealth turret with single long high-velocity coilgun barrel, "
        f"compact side-mounted twin stealth missile box, amethyst-violet & obsidian armor with "
        f"bone-white top carapace, and glowing hot-magenta panoramic electro-optical sensor turret. "
        f"{CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/14_turret_bio_mlrs.jpg",
        "1:1",
        f"Standalone MODULAR STEALTH BIO-ROCKET / SONIC-MLRS ARTILLERY LAUNCHER TURRET ONLY (Venom / "
        f"Shriek MLRS turret) in elevated front three-quarter studio angle (angled stealth missile pod "
        f"tilted ~22 degrees upward pointing bottom-right). STRICTLY ZERO VEHICLE HULL, ZERO WHEELS, "
        f"ZERO SMOKE! Show a clean flat circular dark-gunmetal turntable mounting collar underneath. "
        f"Angular faceted hexagonal stealth rocket-artillery pod housing 12 recessed dark launch "
        f"cells with glowing hot-magenta warhead tips, flanked by twin cylindrical pressurized "
        f"magenta bio-toxin ampoules, amethyst-violet & bone-white carapace armor. "
        f"{CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/15_turret_laser_sam.jpg",
        "1:1",
        f"Standalone MODULAR HIGH-ENERGY LASER & STEALTH SAM ANTI-AIR TURRET ONLY (Basilisk Laser AA / "
        f"Medusa SAM turret) in elevated front three-quarter studio angle (elevated twin focusing "
        f"laser emitters angled ~22 degrees upward pointing bottom-right). STRICTLY ZERO VEHICLE HULL, "
        f"ZERO WHEELS, ZERO LASER BEAMS! Show a clean flat circular dark-gunmetal turret mounting "
        f"collar underneath. Sleek angular faceted AA turret with twin heavy crystalline optical laser "
        f"barrels in center, angled 4-tube stealth SAM pods on the flanks, compact faceted diamond "
        f"tracking radar dish on rear, amethyst-violet & bone-white armor, glowing hot-magenta focus "
        f"lenses and capacitor coils. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/16_deck_cyber_ew.jpg",
        "1:1",
        f"Standalone MODULAR CYBER-WARFARE / STEALTH COMMAND SENSOR PYRAMID TURRET MODULE ONLY "
        f"(Nightmare Cyber-EW / Wraith Command deck) in elevated front three-quarter studio angle. "
        f"STRICTLY ZERO VEHICLE HULL, ZERO WHEELS BELOW IT! Show a clean flat circular dark-gunmetal "
        f"mounting collar underneath. Faceted obsidian and amethyst-violet triangular stealth EW "
        f"cupola crowned with three chunky angled bone-white phased-array emitter blades surrounding "
        f"a central glowing hot-magenta holographic prism core and teal heatsink vanes. "
        f"{CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/17_deck_cocoon_supply.jpg",
        "1:1",
        f"Standalone MODULAR STEALTH BIO-ENERGY SUPPLY & DRONE-COCOON CARGO DECK MODULE ONLY (Siphon "
        f"Supply Skiff / Cocoon Stealth-FOB deck) in elevated front three-quarter studio angle. "
        f"STRICTLY ZERO VEHICLE HULL, ZERO WHEELS BELOW IT! Mounted on a sleek flat faceted armored "
        f"baseplate with a circular dark-gunmetal mounting collar underneath. Carries three ribbed "
        f"amethyst-violet and bone-white armored hexagonal energy-cell pods, compact folded robotic "
        f"transfer arm, and intensely glowing hot-magenta power conduits and containment window slits. "
        f"{CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    # --- Walkers (2 new; heavy legs/torso/railgun/missile6 already DONE in Wave 0!) ---
    (
        "wave3_chimera/18_legs_spider4.jpg",
        "1:1",
        f"Standalone WAIST-DOWN FOUR-LEGGED ARACHNID STEALTH SPIDER-MECH LEGS CHASSIS ONLY (Tachikoma / "
        f"Cyber-Arachnid lower 4-leg walker base) in elevated front three-quarter studio angle showing "
        f"all 4 articulated angular insectoid-mechanical spider legs splayed evenly. STRICTLY ZERO UPPER "
        f"TORSO, ZERO COCKPIT, ZERO WEAPONS ON TOP! The top of the central faceted pelvis hub MUST end "
        f"in a clean, flat, sealed circular dark-gunmetal waist turntable bearing ring so modular mech "
        f"torsos or stealth turrets snap onto it cleanly in Blender. Sleek segmented amethyst-violet & "
        f"obsidian arachnid armor legs with bone-white knee carapace shields, sharp armored tripod claw "
        f"feet, and glowing hot-magenta hydraulic tendon slits. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/19_pod_sonic_needle.jpg",
        "1:1",
        f"Standalone MODULAR MECH SHOULDER SONIC-RESONATOR & NEEDLE-CANNON WEAPON POD ONLY in elevated "
        f"front three-quarter studio angle (emitter dish and needle barrel pointing bottom-right). "
        f"STRICTLY ZERO MECH TORSO, ZERO LEGS! Show a clean flat circular dark-gunmetal side mounting "
        f"collar on the inner flank so it bolts cleanly onto mech shoulder sockets in Blender. Faceted "
        f"amethyst-violet & bone-white armored pod housing a recessed parabolic acoustic sonic-wave "
        f"dish with glowing hot-magenta central crystal emitter, paired with an underslung slender "
        f"electromagnetic needle barrel. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    # --- Aircraft Airframes (3) ---
    (
        "wave3_chimera/20_air_stealth_drone.jpg",
        "1:1",
        f"Standalone STEALTH FLYING-WING RECON / SWARM UAV DRONE (Owl Whisper / Echo Sonar stealth "
        f"drone) floating cleanly in elevated front three-quarter studio angle (sharp arrowhead nose "
        f"pointing bottom-right). STRICTLY NO STAND, NO LANDING GEAR, NO EXHAUST SMOKE. Razor-sharp "
        f"faceted bat-wing / diamond stealth flying-wing UAV in matte obsidian-charcoal and royal "
        f"amethyst-violet stealth panels with bone-white wing leading edges, compact dorsal sensor "
        f"hump, and glowing hot-magenta forward electro-optical eye slit & trailing-edge thruster strip. "
        f"{CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/21_air_nightjar_vtol.jpg",
        "1:1",
        f"Standalone STEALTH ASSAULT VTOL GUNSHIP (Nightjar Stealth VTL / Serpent Toxin-VTL) floating "
        f"cleanly in elevated front three-quarter studio angle (sleek predatory stealth nose pointing "
        f"bottom-right). STRICTLY NO STAND, NO LANDING GEAR, NO THIN ROTOR BLADES, NO EXHAUST FLAMES! "
        f"Use sleek faceted armored ducted tilt-thruster pods on the swept forward-canted stealth wings, "
        f"armored faceted canopy glowing intense hot-magenta, underslung twin rail-chin turret and "
        f"conformal stealth missile bays, split V-tail fins, matte amethyst-violet & obsidian lacquer "
        f"with bone-white spine carapace. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
    (
        "wave3_chimera/22_air_raven_jet.jpg",
        "1:1",
        f"Standalone FORWARD-SWEPT STEALTH INTERCEPTOR / SEAD-EW FIGHTER JET (Raven Interceptor / "
        f"Harbinger SEAD jet) floating cleanly in elevated front three-quarter studio angle (razor-sharp "
        f"nose pointing bottom-right). STRICTLY NO STAND, NO LANDING GEAR, NO EXHAUST FLAMES! "
        f"Predatory futuristic Su-47 / YF-23 inspired forward-swept stealth fighter with faceted matte "
        f"amethyst-violet and obsidian stealth hull, bone-white wing root strakes and canards, twin "
        f"canted stealth V-tails, glowing hot-magenta faceted cockpit canopy, wingtip EW jammer pods, "
        f"and magenta intake/thruster accent slits. {CHIMERA_STYLE} {STUDIO_RULES}",
    ),
]


def load_dotenv(path: Path):
    if not path.exists():
        return
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        k, v = k.strip(), v.strip().strip('"').strip("'")
        if k and v and k not in os.environ:
            os.environ[k] = v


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


def generate_one(rel_path: str, aspect: str, prompt: str, endpoint: str, api_key: str, force: bool):
    dst = KIT_DIR / rel_path
    dst.parent.mkdir(parents=True, exist_ok=True)
    if dst.exists() and not force:
        print(f"  [SKIP] {rel_path} already exists")
        return dst
    headers = {"Authorization": f"Key {api_key}"}
    t0 = time.time()
    if "nano-banana" in endpoint or "imagen4" in endpoint:
        payload = {
            "prompt": prompt,
            "aspect_ratio": aspect,
            "num_images": 1,
            "output_format": "jpeg",
        }
    else:
        size_map = {
            "1:1": "square_hd",
            "16:9": "landscape_16_9",
            "3:4": "portrait_4_3",
        }
        payload = {
            "prompt": prompt,
            "image_size": size_map.get(aspect, "square_hd"),
            "output_format": "jpeg",
            "safety_tolerance": "5",
        }
    submit_url = f"https://queue.fal.run/{endpoint}"
    queued = http_json(submit_url, method="POST", headers=headers, body=payload, timeout=120)
    status_url = queued.get("status_url")
    response_url = queued.get("response_url")
    if not status_url or not response_url:
        result = queued
    else:
        while True:
            st = http_json(status_url, headers=headers, timeout=60)
            state = st.get("status")
            if state == "COMPLETED":
                result = http_json(response_url, headers=headers, timeout=120)
                break
            if state in ("FAILED", "CANCELLED"):
                raise RuntimeError(f"fal.ai image gen failed for {rel_path}: {st}")
            time.sleep(1.5)
    images = result.get("images") or []
    if not images:
        raise RuntimeError(f"No images returned for {rel_path}: {result}")
    img_url = images[0]["url"]
    req = urllib.request.Request(img_url, headers={"User-Agent": "neon-order-art/1.0"})
    tmp = dst.with_suffix(".jpg.part")
    with urllib.request.urlopen(req, timeout=120) as resp, open(tmp, "wb") as f:
        f.write(resp.read())
    tmp.replace(dst)
    kb = dst.stat().st_size / 1024
    print(f"  [OK] {rel_path} ({kb:.0f} KB in {time.time()-t0:.1f}s)")
    return dst


def main():
    load_dotenv(ROOT / ".env")
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default="", help="Filter by substring (e.g. wave2_ferrum, wave3_chimera)")
    ap.add_argument("--endpoint", default="fal-ai/nano-banana-2", help="fal.ai T2I endpoint")
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--force", action="store_true")
    args = ap.parse_args()

    api_key = os.environ.get("FAL_KEY", "").strip()
    if not api_key:
        print("ERROR: FAL_KEY not set in .env or environment", file=sys.stderr)
        sys.exit(2)

    jobs = [p for p in PROMPTS if not args.only or args.only.lower() in p[0].lower()]
    print(f"Generating {len(jobs)} modular concept image(s) via {args.endpoint} (workers={args.workers})...")
    errs = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as ex:
        futs = {ex.submit(generate_one, r, a, pr, args.endpoint, api_key, args.force): r for r, a, pr in jobs}
        for fut in concurrent.futures.as_completed(futs):
            r = futs[fut]
            try:
                fut.result()
            except Exception as e:
                print(f"  [FAIL] {r}: {e}", file=sys.stderr)
                errs.append((r, str(e)))
    if errs:
        sys.exit(1)
    print("All requested modular concept art generated cleanly!")


if __name__ == "__main__":
    main()
