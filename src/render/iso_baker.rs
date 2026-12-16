// ============================================================================
// NEON ORDER (Rust) — Dota 2 Silhouette 3D-to-Pixel Isometric Unit Sprite Baker
// (Brigador x Akio/Metal Slug x Syd Mead Blade Runner x Dota 2 Readability)
//
// Sculpted heroic-proportion 3D SDF models covering ALL 33 CHASSIS_* archetypes
// across 3 Launch Factions (AEGIS // PAX-0, FERRUM-9 // FOUNDRY, CHIMERA // VELVET NULL):
//   - Unmistakable pure-black macro-silhouettes at 0.65x..1.25x gameplay zoom
//   - Strict 70/20/10 Dota 2 Color/Value Hierarchy + Bottom-to-Top Luminance Gradient:
//       * AEGIS (0):   Ceramic Gunmetal Slate (#2A3342) + Matte Titanium + Electric Cyan (#00E5FF)
//       * FERRUM (1):  Heavy Riveted Cast-Iron (#302B28) + Ochre Hazard + Furnace Orange (#FF6B1A)
//       * CHIMERA (2): Obsidian Lacquer Chitin (#1B1624) + Chrome Bone Ribs + Toxic Magenta (#E619D1)
//   - Crisp Team 0 (Cool Blue) vs Team 1 (Crimson) IFF markings (100% mirror-match readable!)
//   - 2x-Faster Dual-Team Raymarch Engine (`bake_iso_frame_pair`):
//       Raymarches geometry, normals, shadows, AO & weathering ONCE per pose,
//       shading Team 0 & Team 1 simultaneously with zero visual loss!
// ============================================================================

use std::cell::RefCell;
use std::f32::consts::PI;

pub const SHADOW_FLAG: u32 = 0x8000_0000;
pub const OPAQUE_FLAG: u32 = 0xff00_0000;

const FAC_AEGIS: u8 = 0;
const FAC_FERRUM: u8 = 1;
const FAC_CHIMERA: u8 = 2;

// Bespoke per-unit IDs for all 15 previously-shared (faction, chassis_kind) groups
// so every single one of the 92 units (`0..92`) renders its own unmistakable silhouette!
#[allow(dead_code)] const UID_AEG_BRC: u8  = 0;   // Enforcer Breachers (INF_SHIELD)
#[allow(dead_code)] const UID_AEG_MCH: u8  = 7;   // Vanguard Strider (MECH_STRIDER)
const UID_AEG_CMDH: u8 = 11;  // Warden CMD Mech (MECH_STRIDER)
#[allow(dead_code)] const UID_AEG_PKP: u8  = 13;  // Peacekeeper Line (INF_LINE)
const UID_AEG_PAC: u8  = 16;  // Pacifier Arc-Eng (INF_SHIELD)
const UID_AEG_REC: u8  = 18;  // Specter Commandos (INF_LINE)
const UID_AEG_SGM: u8  = 21;  // Bastion Siege-Mech (MECH_STRIDER)
const UID_AEG_MRT: u8  = 23;  // Whisper 81mm Mortar (ART_MORTAR)
#[allow(dead_code)] const UID_AEG_SPH: u8  = 24;  // Verdict 155mm SPH (ART_SPH)
const UID_AEG_SMK: u8  = 25;  // Shroud Smoke-Rig (ART_MORTAR)
const UID_AEG_CBR: u8  = 26;  // Lance Counter-Batt (ART_SPH)

const UID_FER_TCMD: u8 = 32;  // Foundry CMD Tank (VEH_MBT)
const UID_FER_HSK: u8  = 35;  // Rivet-Husk Swarm (INF_LINE)
const UID_FER_FRN: u8  = 38;  // Furnace Thermobaric (INF_ATGM)
const UID_FER_HMR: u8  = 39;  // Hammer AT-Crew (INF_ATGM)
const UID_FER_SAP: u8  = 41;  // Gantry Sappers (INF_LINE)
const UID_FER_HND: u8  = 48;  // Hound Seismic GSR (VEH_EW)
const UID_FER_T72: u8  = 49;  // Crusher-72 MBT (VEH_MBT)
const UID_FER_T80: u8  = 50;  // Moloch-80U ERA (VEH_MBT)
const UID_FER_MLRS: u8 = 56;  // Brimstone 220 MLRS (ART_MLRS)
const UID_FER_TOS: u8  = 57;  // Smelter TOS-Rocket (ART_MLRS)
const UID_FER_JAM: u8  = 60;  // Static-Mill Jammer (VEH_EW)

const UID_CHM_SCMD: u8 = 63;  // Sovereign Spider CV (MECH_SPIDER)
const UID_CHM_PDR: u8  = 65;  // Parasite Drop-Drone (AIR_RECON)
#[allow(dead_code)] const UID_CHM_MNT: u8  = 68;  // Mantis Stalkers (INF_PHASE)
const UID_CHM_MRG: u8  = 72;  // Mirage Holo-EW (INF_PHASE)
const UID_CHM_SHD: u8  = 74;  // Shade Hover-IFV (VEH_HOVER)
const UID_CHM_OWL: u8  = 75;  // Owl Whisper-Drone (AIR_RECON)
const UID_CHM_TACH: u8 = 77;  // Spider-Eye GSR (MECH_SPIDER)
const UID_CHM_PHT: u8  = 78;  // Phantom Saboteurs (INF_PHASE)
const UID_CHM_STK: u8  = 79;  // Stalker Tri-Leg TD (MECH_SPIDER)
const UID_CHM_SCR: u8  = 81;  // Scorpion Hover-Tank (VEH_HOVER)
const UID_CHM_FLY: u8  = 82;  // Flayer Sonic Walker (MECH_SPIDER)
const UID_CHM_VNM: u8  = 84;  // Venom Toxin Arty (ART_MLRS)
const UID_CHM_SHK: u8  = 85;  // Shriek Panic-MLRS (ART_MLRS)

// Wave 2 (+45 Gap-Filler & Flexibility Units: IDs 92..137) — 100% Bespoke 3D SDF Silhouettes!
const UID_AEG_CMDL: u8 = 92;  // Justicar Recon CV (CMD_MAST 6x6)
const UID_AEG_LSUP: u8 = 93;  // Pelican Air-Supply (AIR_RECON tandem cargo)
const UID_AEG_JGR: u8  = 94;  // Sylvan Jaegers (INF_LINE camo cloak + LAW)
const UID_AEG_GRN: u8  = 95;  // Valkyr Grenadiers (INF_MG handheld rotary AGL)
const UID_AEG_LAT: u8  = 96;  // Lance MANPADS (INF_ATGM skyward Stinger + IFF)
const UID_AEG_FLM: u8  = 97;  // Solaris Plasma-Eng (INF_EXOSUIT cyan plasma)
const UID_AEG_STRK: u8 = 98;  // Striker Assault-IFV (VEH_IFV tracked ERA twin-40mm)
const UID_AEG_DRGN: u8 = 99;  // Dragoon Recon-Tank (VEH_SCOUT 90mm turret)
const UID_AEG_SNRL: u8 = 100; // Oracle Radar-UAV (AIR_RECON AWACS rotodome)
const UID_AEG_TKN: u8  = 101; // Centurion-II MBT (VEH_MBT arrowhead wedge)
const UID_AEG_THOR: u8 = 102; // Aegis Crawler-Mech (MECH_QUAD twin flak)
const UID_AEG_GMLR: u8 = 103; // Arrowhead GMLRS (ART_MLRS tracked NATO M270)
const UID_AEG_PTR: u8  = 104; // Patriot-L Radar SAM (AA_SAM 8x8 + phased radar)
const UID_AEG_CSPV: u8 = 105; // Seraphim CAS-VTOL (AIR_GUNSHIP twin-boom rockets)
const UID_AEG_INTC: u8 = 106; // Falcon Interceptor (AIR_SEAD twin-tail AAM)

const UID_FER_FFOB: u8 = 107; // Smelter Bulk-Depot (LOG_CRANE armored silos)
const UID_FER_OCMD: u8 = 108; // Commissar Inf-CV (INF_OVERSEER banner spire)
const UID_FER_VDV: u8  = 109; // Desant Shock-VDV (INF_JETPACK drop-pack + RPG)
const UID_FER_AGS: u8  = 110; // Kiln-AGS Grenadiers (INF_MG low drum AGL)
const UID_FER_IGLA: u8 = 111; // Sting MANPADS (INF_ATGM skyward Igla)
const UID_FER_STRM: u8 = 112; // Iron-Guard Rifles (INF_LINE armored pauldrons)
const UID_FER_SPZ: u8  = 113; // Spetsnaz Razvedka (INF_SNIPER crouched thermal)
const UID_FER_PT76: u8 = 114; // Caiman Amphib Rec (VEH_HOVER boat-bow tank)
const UID_FER_ATGMV: u8 = 115;// Viper-AT Shturm (VEH_TD pop-up ATGM rack)
const UID_FER_BMPT: u8 = 116; // Terminator BMPT (VEH_FLAME twin 30mm + 4x ATGM)
const UID_FER_PION: u8 = 117; // Colossus 203mm SPH (ART_SPH open-mount giant gun)
const UID_FER_STR: u8  = 118; // Arrow-10 Opt-SAM (AA_SAM compact IR pods)
const UID_FER_KA50: u8 = 119; // Scorpion-50 Shark (AIR_GUNSHIP coaxial twin rotor)
const UID_FER_FROG: u8 = 120; // Ironclad SEAD-Rook (AIR_SEAD armored straight-wing)
const UID_FER_HORN: u8 = 121; // Hornet Rocket-VTL (AIR_SWARM twin light helis)

const UID_CHM_VCMD: u8 = 122; // Veil Garrison-CV (INF_COMMAND horned stealth)
const UID_CHM_HIVE: u8 = 123; // Cocoon Stealth-FOB (LOG_CRANE bio-pod)
const UID_CHM_CHTN: u8 = 124; // Chitin-Guard Inf (INF_EXOSUIT spiked carapace)
const UID_CHM_FLSH: u8 = 125; // Scalpel Flechette-MG (INF_MG needle-gun)
const UID_CHM_KRT: u8  = 126; // Kraken Close-AT (INF_ATGM twin rail-bazooka)
const UID_CHM_WSP: u8  = 127; // Vespa MANPADS (INF_LINE skyward split-rail AA)
const UID_CHM_CARP: u8 = 128; // Carapace Heavy-APC (VEH_APC faceted obsidian)
const UID_CHM_LYNX: u8 = 129; // Lynx Stealth-Cav (VEH_SCOUT stealth hover-tank)
const UID_CHM_ECHO: u8 = 130; // Echo Sonar-Drone (AIR_RECON circular saucer)
const UID_CHM_GORG: u8 = 131; // Gorgon Heavy-Mech (MECH_QUAD obsidian rail-juggernaut)
const UID_CHM_CHMR: u8 = 132; // Hydra Rail-Hover (VEH_MBT twin-rail hover-MBT)
const UID_CHM_RPR: u8  = 133; // Reaper 155mm SPH (ART_SPH split-rail 6x6 SPH)
const UID_CHM_GZE: u8  = 134; // Medusa Radar-SAM (AA_SAM 6-tube halo + radar eye)
const UID_CHM_RVEN: u8 = 135; // Raven Interceptor (AIR_SEAD double-needle stealth)
const UID_CHM_SRPN: u8 = 136; // Serpent Toxin-VTL (AIR_GUNSHIP triple bio-tanks)

#[inline(always)]
fn fast_floor(x: f32) -> i32 {
    let i = x as i32;
    i - ((x < i as f32) as i32)
}

#[derive(Clone, Copy)]
struct V3(f32, f32, f32);

impl V3 {
    #[inline(always)] fn add(self, o: V3) -> V3 { V3(self.0 + o.0, self.1 + o.1, self.2 + o.2) }
    #[inline(always)] fn sub(self, o: V3) -> V3 { V3(self.0 - o.0, self.1 - o.1, self.2 - o.2) }
    #[inline(always)] fn mul(self, s: f32) -> V3 { V3(self.0 * s, self.1 * s, self.2 * s) }
    #[inline(always)] fn dot(self, o: V3) -> f32 { self.0 * o.0 + self.1 * o.1 + self.2 * o.2 }
    #[inline(always)] fn len(self) -> f32 { self.dot(self).sqrt() }
    #[inline(always)] fn norm(self) -> V3 {
        let l = self.len();
        if l > 1e-6 { self.mul(1.0 / l) } else { V3(0.0, 0.0, 1.0) }
    }
    #[inline(always)] fn rot_z(self, c: f32, s: f32) -> V3 {
        V3(self.0 * c - self.1 * s, self.0 * s + self.1 * c, self.2)
    }
    #[inline(always)] fn rot_y(self, c: f32, s: f32) -> V3 {
        V3(self.0 * c + self.2 * s, self.1, -self.0 * s + self.2 * c)
    }
    #[inline(always)] fn rot_x(self, c: f32, s: f32) -> V3 {
        V3(self.0, self.1 * c - self.2 * s, self.1 * s + self.2 * c)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Mat {
    HullDark = 0,
    HullMid = 1,
    HullLight = 2,
    TitaniumBright = 3,
    TeamMain = 4,
    TeamBright = 5,
    WeaponMetal = 6,
    HazardYellow = 7,
    CamoOlive = 8,
    RubberDark = 9,
    ArmorTrim = 10,
    ChromePiston = 11,
    ClothDark = 12,
    TrenchCloth = 13,
    RustOxide = 14,
    CopperMuzzle = 15,
    FactionTrim = 16,
    // Emissive Materials (id >= 20)
    TeamGlow = 20,
    FactionGlow = 21,
    GlowHeadlight = 22,
    GlowOrange = 24,
    GlowCyan = 25,
    GlowGold = 26,
    GlowMagenta = 27,
    GlowBioGreen = 28,
}

impl Mat {
    #[inline(always)]
    fn is_team_dependent(self) -> bool {
        matches!(self, Mat::TeamMain | Mat::TeamBright | Mat::TeamGlow)
    }

    #[inline(always)]
    fn is_emissive(self) -> bool {
        (self as u8) >= 20
    }
}

#[derive(Clone, Copy)]
struct Hit {
    d: f32,
    m: Mat,
}

impl Hit {
    #[inline(always)]
    fn far() -> Self { Self { d: 1e6, m: Mat::HullDark } }

    #[inline(always)]
    fn u(self, d: f32, m: Mat) -> Self {
        if d < self.d { Self { d, m } } else { self }
    }

    #[inline(always)]
    fn sub_d(self, cut_d: f32) -> Self {
        Self { d: self.d.max(-cut_d), m: self.m }
    }
}

/// Exact Chebyshev lower bound on distance to axis-aligned box `(c, b)`:
/// Always `<=` exact Euclidean SDF to any primitive enclosed in `[c - b, c + b]`,
/// costing zero `sqrt`s and zero multiplies!
#[inline(always)]
fn box_bound(p: V3, c: V3, b: V3) -> f32 {
    let dx = (p.0 - c.0).abs() - b.0;
    let dy = (p.1 - c.1).abs() - b.1;
    let dz = (p.2 - c.2).abs() - b.2;
    dx.max(dy).max(dz)
}

// ---- Exact Analytical 3D SDF Primitives ----
#[inline(always)]
fn sd_box(p: V3, c: V3, b: V3, r: f32) -> f32 {
    let qx = (p.0 - c.0).abs() - b.0;
    let qy = (p.1 - c.1).abs() - b.1;
    let qz = (p.2 - c.2).abs() - b.2;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    let oz = qz.max(0.0);
    (ox * ox + oy * oy + oz * oz).sqrt() + qx.max(qy.max(qz)).min(0.0) - r
}

#[inline(always)]
fn sd_sphere(p: V3, c: V3, r: f32) -> f32 {
    p.sub(c).len() - r
}

#[inline(always)]
fn sd_capsule(p: V3, a: V3, b: V3, r: f32) -> f32 {
    let pa = p.sub(a);
    let ba = b.sub(a);
    let h = (pa.dot(ba) / ba.dot(ba).max(1e-6)).clamp(0.0, 1.0);
    pa.sub(ba.mul(h)).len() - r
}

#[inline(always)]
fn sd_taper_cap(p: V3, a: V3, b: V3, r1: f32, r2: f32) -> f32 {
    let pa = p.sub(a);
    let ba = b.sub(a);
    let h = (pa.dot(ba) / ba.dot(ba).max(1e-6)).clamp(0.0, 1.0);
    let r = r1 + (r2 - r1) * h;
    (pa.sub(ba.mul(h)).len() - r) * 0.84
}

#[inline(always)]
fn sd_cyl_z(p: V3, c: V3, r: f32, hh: f32) -> f32 {
    let px = p.0 - c.0;
    let py = p.1 - c.1;
    let dx = (px * px + py * py).sqrt() - r;
    let dz = (p.2 - c.2).abs() - hh;
    let ox = dx.max(0.0);
    let oz = dz.max(0.0);
    dx.max(dz).min(0.0) + (ox * ox + oz * oz).sqrt()
}

#[inline(always)]
fn sd_cyl_x(p: V3, c: V3, r: f32, hl: f32) -> f32 {
    let py = p.1 - c.1;
    let pz = p.2 - c.2;
    let dyz = (py * py + pz * pz).sqrt() - r;
    let dx = (p.0 - c.0).abs() - hl;
    let o1 = dyz.max(0.0);
    let o2 = dx.max(0.0);
    dyz.max(dx).min(0.0) + (o1 * o1 + o2 * o2).sqrt()
}

#[inline(always)]
fn sd_cyl_y(p: V3, c: V3, r: f32, hl: f32) -> f32 {
    let px = p.0 - c.0;
    let pz = p.2 - c.2;
    let dxz = (px * px + pz * pz).sqrt() - r;
    let dy = (p.1 - c.1).abs() - hl;
    let o1 = dxz.max(0.0);
    let o2 = dy.max(0.0);
    dxz.max(dy).min(0.0) + (o1 * o1 + o2 * o2).sqrt()
}

#[inline(always)]
fn sd_torus_z(p: V3, c: V3, r_major: f32, r_minor: f32) -> f32 {
    let dx = p.0 - c.0;
    let dy = p.1 - c.1;
    let dz = p.2 - c.2;
    let qx = (dx * dx + dy * dy).sqrt() - r_major;
    (qx * qx + dz * dz).sqrt() - r_minor
}

#[inline(always)]
fn sd_wedge(p: V3, c: V3, b: V3, front_slope: f32, rear_slope: f32, side_taper: f32, r: f32) -> f32 {
    let lp = p.sub(c);
    let t = ((lp.2 + b.2) / (2.0 * b.2).max(1e-4)).clamp(0.0, 1.0);
    let x_max = (b.0 - front_slope * t).max(0.02);
    let x_min = (-b.0 + rear_slope * t).min(-0.02);
    let xc = 0.5 * (x_max + x_min);
    let bx = 0.5 * (x_max - x_min);
    let by = (b.1 - side_taper * t).max(0.02);
    let qx = (lp.0 - xc).abs() - bx;
    let qy = lp.1.abs() - by;
    let qz = lp.2.abs() - b.2;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    let oz = qz.max(0.0);
    (ox * ox + oy * oy + oz * oz).sqrt() + qx.max(qy.max(qz)).min(0.0) - r
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    // Infantry (CHASSIS 0..=8 + AEGIS infantry CMD & EW)
    InfLine,
    InfShield,
    InfAtgm,
    InfMg,
    InfJetpack,
    InfPhase,
    InfSniper,
    InfExosuit,
    InfOverseer,
    InfCommand,
    InfJammer,
    // Command & Logistics Vehicles (CHASSIS 9..=11)
    CmdMastVeh,
    LogTruck,
    LogCrane,
    // Combat Vehicles (CHASSIS 12..=19)
    VehApc,
    VehIfvHull,
    VehIfvTurret,
    VehScout,
    VehHoverHull,
    VehHoverTurret,
    VehMbtHull,
    VehMbtTurret,
    VehTd,
    VehFlameHull,
    VehFlameTurret,
    VehDrill,
    // Mechs / Walkers (CHASSIS 20..=22)
    MechStriderLegs,
    MechStriderTorso,
    MechQuadLegs,
    MechQuadTorso,
    MechSpiderLegs,
    MechSpiderTorso,
    // Artillery & AA/EW (CHASSIS 23..=28)
    ArtMortar,
    ArtSphHull,
    ArtSphTurret,
    ArtMlrs,
    AaRadarHull,
    AaRadarTurret,
    AaSamHull,
    AaSamTurret,
    VehEw,
    // Airborne VTOLs / Drones (CHASSIS 29..=32)
    AirRecon,
    AirGunship,
    AirSead,
    AirSwarm,
    // Toppled / Crashed 3D Walker Wrecks (`anim` 0..=2 => 3 distinct collapse poses, NEVER standing upright!)
    WreckMechStrider,
    WreckMechQuad,
    WreckMechSpider,
    // Fallen 3D Infantry Combat Droid Corpses (6 unit-role archetypes x 3 ground poses via `anim` 0..=2!)
    CorpseDroid,
    CorpseDroidShield,
    CorpseDroidHeavyWpn,
    CorpseDroidJetpack,
    CorpseDroidStealth,
    CorpseDroidExo,
}

/// Precomputed per-frame pose constants (hoisted out of the 1M-iteration SDF loop!).
#[derive(Clone, Copy)]
struct FramePose {
    bob: f32,
    r_swing: f32,
    l_swing: f32,
    r_lift: f32,
    l_lift: f32,
    drone_c: f32,
    drone_s: f32,
}

impl FramePose {
    fn new(anim: u8) -> Self {
        let phase = (anim as f32) * (PI * 0.5);
        let l_swing = phase.sin() * 0.25;
        let r_swing = -l_swing;
        let cp = phase.cos();
        let l_lift = cp.max(0.0) * 0.08;
        let r_lift = (-cp).max(0.0) * 0.08;
        let bob = (phase * 2.0).cos().abs() * 0.03;
        let ang: f32 = if anim.is_multiple_of(2) { 0.4 } else { 1.97 };
        Self { bob, r_swing, l_swing, r_lift, l_lift, drone_c: ang.cos(), drone_s: ang.sin() }
    }
}

#[inline(always)]
fn eval_model(p: V3, kind: ModelKind, faction: u8, unit_id: u8, anim: u8, pose: &FramePose) -> Hit {
    match kind {
        ModelKind::InfLine          => sdf_infantry(p, 0, faction, unit_id, anim),
        ModelKind::InfShield        => sdf_infantry(p, 1, faction, unit_id, anim),
        ModelKind::InfAtgm          => sdf_infantry(p, 2, faction, unit_id, anim),
        ModelKind::InfMg            => sdf_infantry(p, 3, faction, unit_id, anim),
        ModelKind::InfJetpack       => sdf_infantry(p, 4, faction, unit_id, anim),
        ModelKind::InfPhase         => sdf_infantry(p, 5, faction, unit_id, anim),
        ModelKind::InfSniper        => sdf_infantry(p, 6, faction, unit_id, anim),
        ModelKind::InfExosuit       => sdf_infantry(p, 7, faction, unit_id, anim),
        ModelKind::InfOverseer      => sdf_infantry(p, 8, faction, unit_id, anim),
        ModelKind::InfCommand       => sdf_infantry(p, 9, faction, unit_id, anim),
        ModelKind::InfJammer        => sdf_infantry(p, 10, faction, unit_id, anim),
        ModelKind::CmdMastVeh       => sdf_cmd_mast_veh(p, faction, unit_id, anim),
        ModelKind::LogTruck         => sdf_log_truck(p, faction, anim),
        ModelKind::LogCrane         => sdf_log_crane(p, faction, unit_id, anim),
        ModelKind::VehApc           => sdf_veh_apc(p, faction, unit_id, anim),
        ModelKind::VehIfvHull       => sdf_ifv_hull(p, faction, unit_id, anim),
        ModelKind::VehIfvTurret     => sdf_ifv_turret(p, faction, unit_id),
        ModelKind::VehScout         => sdf_veh_scout(p, faction, unit_id),
        ModelKind::VehHoverHull     => sdf_veh_hover_hull(p, faction, unit_id, anim),
        ModelKind::VehHoverTurret   => sdf_veh_hover_turret(p, faction, unit_id),
        ModelKind::VehMbtHull       => sdf_veh_mbt_hull(p, faction, unit_id),
        ModelKind::VehMbtTurret     => sdf_veh_mbt_turret(p, faction, unit_id),
        ModelKind::VehTd            => sdf_veh_td(p, faction, unit_id),
        ModelKind::VehFlameHull     => sdf_veh_flame_hull(p, faction, unit_id),
        ModelKind::VehFlameTurret   => sdf_veh_flame_turret(p, unit_id, anim),
        ModelKind::VehDrill         => sdf_veh_drill(p, anim),
        ModelKind::MechStriderLegs  => sdf_walker_legs(p, faction, unit_id, pose),
        ModelKind::MechStriderTorso => sdf_walker_torso(p, faction, unit_id),
        ModelKind::MechQuadLegs     => sdf_mech_quad_legs(p, unit_id, pose),
        ModelKind::MechQuadTorso    => sdf_mech_quad_torso(p, unit_id),
        ModelKind::MechSpiderLegs   => sdf_mech_spider_legs(p, unit_id, pose),
        ModelKind::MechSpiderTorso  => sdf_mech_spider_torso(p, unit_id),
        ModelKind::ArtMortar        => sdf_art_mortar(p, faction, unit_id),
        ModelKind::ArtSphHull       => sdf_art_sph_hull(p, faction, unit_id),
        ModelKind::ArtSphTurret     => sdf_art_sph_turret(p, faction, unit_id),
        ModelKind::ArtMlrs          => sdf_art_mlrs(p, faction, unit_id),
        ModelKind::AaRadarHull      => sdf_aa_radar_hull(p, faction),
        ModelKind::AaRadarTurret    => sdf_aa_radar_turret(p, faction, anim),
        ModelKind::AaSamHull        => sdf_aa_sam_hull(p, faction, unit_id),
        ModelKind::AaSamTurret      => sdf_aa_sam_turret(p, faction, unit_id),
        ModelKind::VehEw            => sdf_veh_ew(p, faction, unit_id, anim),
        ModelKind::AirRecon         => sdf_air_recon(p, faction, unit_id, anim, pose),
        ModelKind::AirGunship       => sdf_air_gunship(p, faction, unit_id, anim, pose),
        ModelKind::AirSead          => sdf_air_sead(p, faction, unit_id, anim),
        ModelKind::AirSwarm         => sdf_air_swarm(p, unit_id, anim),
        ModelKind::WreckMechStrider    => sdf_wreck_mech_strider(p, anim),
        ModelKind::WreckMechQuad       => sdf_wreck_mech_quad(p, anim),
        ModelKind::WreckMechSpider     => sdf_wreck_mech_spider(p, anim),
        ModelKind::CorpseDroid         => sdf_corpse_droid(p, 0, anim),
        ModelKind::CorpseDroidShield   => sdf_corpse_droid(p, 1, anim),
        ModelKind::CorpseDroidHeavyWpn => sdf_corpse_droid(p, 2, anim),
        ModelKind::CorpseDroidJetpack  => sdf_corpse_droid(p, 3, anim),
        ModelKind::CorpseDroidStealth  => sdf_corpse_droid(p, 4, anim),
        ModelKind::CorpseDroidExo      => sdf_corpse_droid(p, 5, anim),
    }
}

// ============================================================================
// SHARED RUNNING-GEAR HELPERS (Tracked Hulls, 6x6 / 8x8 Wheels, Faction Trim)
// ============================================================================

/// Heavy armored caterpillar track sponsons (used by MBTs, SPH, Flame, Drill, Ferrum IFV/APC).
fn add_tracks(mut h: Hit, p: V3, half_len: f32, track_y: f32, track_h: f32, faction: u8) -> Hit {
    let skirt_mat = if faction == FAC_FERRUM { Mat::ArmorTrim } else { Mat::HullDark };
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(0.0, s * track_y, track_h), V3(half_len + 0.14, 0.22, track_h + 0.12)) >= h.d {
            continue;
        }
        // Main caterpillar track belt (chamfered front/rear rollers)
        h = h.u(sd_wedge(p, V3(0.0, s * track_y, track_h * 0.86), V3(half_len, 0.135, track_h * 0.82), 0.14, 0.14, 0.01, 0.025), Mat::RubberDark);
        // Sprocket & idler wheels + road wheels recessed cleanly
        let n_wheels = 4;
        for wi in 0..n_wheels {
            let frac = (wi as f32) / ((n_wheels - 1) as f32) * 2.0 - 1.0;
            let wx = frac * (half_len - 0.22);
            h = h.u(sd_cyl_y(p, V3(wx, s * (track_y + 0.045), track_h * 0.72), track_h * 0.56, 0.085), Mat::HullLight);
            h = h.u(sd_cyl_y(p, V3(wx, s * (track_y + 0.075), track_h * 0.72), track_h * 0.26, 0.065), Mat::ArmorTrim);
        }
        // Upper armored mudguard skirt
        h = h.u(sd_box(p, V3(0.0, s * (track_y + 0.03), track_h * 1.48), V3(half_len + 0.02, 0.155, 0.045), 0.010), skirt_mat);
        if faction == FAC_FERRUM {
            // Bolted slag-plate mudguard ribs
            for rx in [-0.52f32, -0.18, 0.18, 0.52] {
                h = h.u(sd_box(p, V3(rx, s * (track_y + 0.165), track_h * 1.28), V3(0.11, 0.028, 0.09), 0.006), Mat::HullMid);
            }
        }
    }
    h
}

/// Faction-specific rear/flank silhouette trim so every shared vehicle chassis reads as its faction!
fn add_faction_vehicle_trim(mut h: Hit, p: V3, rear_x: f32, flank_y: f32, roof_z: f32, faction: u8) -> Hit {
    match faction {
        FAC_AEGIS => {
            // Clean angular NATO stealth chamfer fins + rear cyan vent strip
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_wedge(p, V3(rear_x + 0.14, s * (flank_y - 0.04), roof_z + 0.07), V3(0.18, 0.035, 0.075), 0.08, 0.02, 0.01, 0.006), Mat::FactionTrim);
            }
            h = h.u(sd_box(p, V3(rear_x - 0.02, 0.0, roof_z - 0.06), V3(0.030, flank_y * 0.58, 0.034), 0.005), Mat::FactionGlow);
        }
        FAC_FERRUM => {
            // Heavy vertical foundry exhaust stacks + ochre hazard rear bumper + glowing furnace vent
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_cyl_z(p, V3(rear_x + 0.06, s * (flank_y - 0.06), roof_z + 0.18), 0.044, 0.22), Mat::RustOxide);
                h = h.u(sd_cyl_z(p, V3(rear_x + 0.06, s * (flank_y - 0.06), roof_z + 0.39), 0.056, 0.024), Mat::CopperMuzzle);
            }
            let haz = if (fast_floor(p.1 * 14.0) & 1) == 0 { Mat::HazardYellow } else { Mat::ArmorTrim };
            h = h.u(sd_box(p, V3(rear_x - 0.03, 0.0, roof_z - 0.16), V3(0.040, flank_y * 0.82, 0.055), 0.007), haz);
            h = h.u(sd_box(p, V3(rear_x - 0.02, 0.0, roof_z - 0.04), V3(0.032, flank_y * 0.44, 0.042), 0.005), Mat::FactionGlow);
        }
        _ => {
            // Chimera organic swept dorsal needle fins + chrome bone ribs + toxic magenta rear glow
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_taper_cap(p, V3(rear_x + 0.24, s * (flank_y - 0.06), roof_z + 0.02), V3(rear_x - 0.16, s * (flank_y + 0.08), roof_z + 0.22), 0.046, 0.012), Mat::FactionTrim);
            }
            h = h.u(sd_box(p, V3(rear_x - 0.02, 0.0, roof_z - 0.05), V3(0.034, flank_y * 0.52, 0.034), 0.006), Mat::FactionGlow);
        }
    }
    h
}

// ============================================================================
// 1. MECHS / WALKERS: STRIDER (20), GOLIATH QUAD (21), CHIMERA SPIDER (22)
// ============================================================================

fn sdf_walker_legs(p: V3, faction: u8, unit_id: u8, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let bob = pose.bob;
    let is_chim = faction == FAC_CHIMERA;
    let is_cmdh = unit_id == UID_AEG_CMDH;
    let is_sgm  = unit_id == UID_AEG_SGM;

    let hip_z = if is_cmdh { 0.88 } else if is_sgm { 0.74 } else { 0.78 };
    let stance_y = if is_sgm { 0.50 } else if is_cmdh { 0.39 } else { 0.41 };

    // Armored pelvic gimbal + waist ring gear
    h = h.u(sd_wedge(p, V3(0.0, 0.0, hip_z + 0.02 + bob), V3(if is_sgm { 0.34 } else { 0.28 }, if is_chim { 0.21 } else if is_sgm { 0.32 } else { 0.24 }, 0.12), 0.08, 0.06, 0.03, 0.02), Mat::ArmorTrim);
    h = h.u(sd_cyl_y(p, V3(0.0, 0.0, hip_z + bob), if is_sgm { 0.125 } else { 0.100 }, stance_y + 0.02), Mat::HullDark);
    h = h.u(sd_cyl_y(p, V3(0.0, 0.0, hip_z + bob), 0.058, stance_y + 0.08), Mat::ChromePiston);
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, hip_z + 0.16 + bob), if is_sgm { 0.25 } else { 0.20 }, if is_cmdh { 0.10 } else { 0.065 }), Mat::WeaponMetal);
    h = h.u(sd_wedge(p, V3(0.24, 0.0, hip_z - 0.04 + bob), V3(if is_sgm { 0.15 } else { 0.11 }, if is_sgm { 0.20 } else { 0.15 }, 0.13), 0.05, 0.02, 0.04, 0.014), Mat::HullLight);
    h = h.u(sd_box(p, V3(if is_sgm { 0.34 } else { 0.29 }, 0.0, hip_z - 0.02 + bob), V3(0.024, 0.10, 0.045), 0.006), if is_chim { Mat::FactionGlow } else if is_cmdh { Mat::GlowGold } else { Mat::HazardYellow });

    if is_cmdh {
        // WARDEN CMDH: Ceremonial armored hip command tassets + trailing gold-tipped data vanes!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_wedge(p, V3(-0.04, s * 0.32, hip_z - 0.14 + bob), V3(0.20, 0.06, 0.24), 0.04, 0.06, 0.02, 0.012), Mat::TitaniumBright);
            h = h.u(sd_box(p, V3(-0.04, s * 0.36, hip_z - 0.14 + bob), V3(0.14, 0.022, 0.16), 0.005), Mat::GlowGold);
        }
    } else if is_sgm {
        // BASTION SGM: Heavy protruding lower siege glacis apron + thick flank recoil dampers!
        h = h.u(sd_wedge(p, V3(0.32, 0.0, hip_z - 0.16 + bob), V3(0.14, 0.24, 0.16), 0.06, 0.02, 0.04, 0.016), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(0.41, 0.0, hip_z - 0.18 + bob), V3(0.032, 0.19, 0.075), 0.006), Mat::HazardYellow);
    }

    // Wide-stanced crouched reverse-jointed chicken-walker legs
    for (side, swing, lift) in [(-1.0f32, pose.r_swing, pose.r_lift), (1.0f32, pose.l_swing, pose.l_lift)] {
        if (p.1 - side * (stance_y + 0.05)).abs() - 0.34 >= h.d {
            continue;
        }
        let sw_k = if is_sgm { 0.72 } else { 1.0 };
        let hip   = V3(0.00, side * stance_y, hip_z + bob);
        let knee  = V3(0.26 + swing * 0.65 * sw_k, side * (stance_y + 0.06), (if is_cmdh { 0.54 } else { 0.48 }) + lift * 0.5);
        let ankle = V3(-0.14 + swing * sw_k, side * (stance_y + 0.05), 0.18 + lift);
        let foot  = V3(0.04 + swing * sw_k, side * (stance_y + 0.05), 0.065 + lift);

        h = h.u(sd_wedge(p, hip.add(V3(0.02, side * 0.03, 0.02)), V3(if is_sgm { 0.22 } else { 0.17 }, if is_sgm { 0.12 } else { 0.09 }, 0.14), 0.04, 0.04, 0.01, 0.015), Mat::HullLight);
        h = h.u(sd_cyl_y(p, hip.add(V3(0.0, side * 0.11, 0.0)), 0.065, 0.025), Mat::ArmorTrim);

        h = h.u(sd_capsule(p, hip, knee, if is_chim { 0.078 } else if is_sgm { 0.118 } else { 0.092 }), Mat::ArmorTrim);
        let thigh_mid = hip.add(knee).mul(0.5).add(V3(0.06, side * 0.035, 0.03));
        h = h.u(sd_wedge(p, thigh_mid, V3(if is_sgm { 0.19 } else { 0.15 }, if is_chim { 0.08 } else if is_sgm { 0.135 } else { 0.095 }, 0.15), 0.06, 0.04, 0.02, 0.016), Mat::HullMid);
        h = h.u(sd_box(p, thigh_mid.add(V3(0.10, side * 0.02, 0.02)), V3(0.048, if is_sgm { 0.09 } else { 0.065 }, 0.095), 0.008), Mat::TeamMain);
        h = h.u(sd_capsule(p, hip.add(V3(-0.10, 0.0, -0.05)), knee.add(V3(-0.10, 0.0, 0.04)), 0.030), Mat::ChromePiston);

        h = h.u(sd_cyl_y(p, knee, if is_sgm { 0.125 } else { 0.100 }, if is_sgm { 0.13 } else { 0.100 }), Mat::ArmorTrim);
        h = h.u(sd_cyl_y(p, knee, 0.052, if is_sgm { 0.15 } else { 0.120 }), Mat::ChromePiston);
        if is_sgm {
            // Massive vertical boxy siege knee ram-shield!
            h = h.u(sd_wedge(p, knee.add(V3(0.14, side * 0.02, 0.04)), V3(0.095, 0.145, 0.15), 0.04, 0.02, 0.02, 0.014), Mat::TitaniumBright);
            h = h.u(sd_box(p, knee.add(V3(0.20, side * 0.02, 0.04)), V3(0.026, 0.11, 0.085), 0.005), Mat::HazardYellow);
        } else {
            h = h.u(sd_wedge(p, knee.add(V3(0.10, 0.0, 0.03)), V3(0.065, 0.09, 0.095), 0.03, 0.01, 0.02, 0.012), Mat::TitaniumBright);
            if is_chim {
                h = h.u(sd_taper_cap(p, knee.add(V3(0.08, side * 0.04, 0.06)), knee.add(V3(0.24, side * 0.06, 0.18)), 0.038, 0.008), Mat::FactionTrim);
            } else {
                h = h.u(sd_box(p, knee.add(V3(0.14, 0.0, 0.02)), V3(0.020, 0.065, 0.04), 0.005), if is_cmdh { Mat::GlowGold } else { Mat::HazardYellow });
            }
        }

        h = h.u(sd_capsule(p, knee, ankle, if is_sgm { 0.092 } else { 0.068 }), Mat::HullMid);
        let shin_mid = knee.add(ankle).mul(0.5);
        h = h.u(sd_wedge(p, shin_mid.add(V3(0.065, side * 0.025, 0.0)), V3(if is_sgm { 0.135 } else { 0.085 }, if is_sgm { 0.125 } else { 0.082 }, 0.15), 0.03, 0.02, 0.015, 0.012), Mat::HullLight);
        h = h.u(sd_capsule(p, knee.add(V3(-0.085, side * 0.032, -0.03)), ankle.add(V3(-0.075, side * 0.032, 0.05)), 0.024), Mat::ChromePiston);

        h = h.u(sd_cyl_y(p, ankle, if is_sgm { 0.100 } else { 0.078 }, if is_sgm { 0.115 } else { 0.090 }), Mat::ArmorTrim);
        h = h.u(sd_box(p, foot, V3(if is_sgm { 0.27 } else { 0.22 }, if is_sgm { 0.19 } else { 0.145 }, 0.060), 0.015), Mat::HullDark);
        for toe_s in [-1.0f32, 1.0] {
            let toe_p = foot.add(V3(if is_sgm { 0.24 } else { 0.19 }, toe_s * (if is_sgm { 0.135 } else { 0.105 }), -0.008));
            h = h.u(sd_wedge(p, toe_p, V3(if is_sgm { 0.16 } else { 0.13 }, 0.066, 0.056), 0.06, 0.01, 0.015, 0.008), Mat::HullMid);
            h = h.u(sd_box(p, toe_p.add(V3(0.09, 0.0, -0.022)), V3(0.048, 0.052, 0.024), 0.005), if is_chim { Mat::FactionTrim } else { Mat::RustOxide });
        }
        h = h.u(sd_wedge(p, foot.add(V3(-0.22, 0.0, -0.008)), V3(0.13, 0.085, 0.052), 0.01, 0.05, 0.02, 0.008), Mat::HullMid);
    }
    h
}

fn sdf_walker_torso(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let is_chim = faction == FAC_CHIMERA;

    // ---- BESPOKE [11] CMDH (WARDEN CMD MECH): Towering Command Walker w/ Twin Whip-Antennas + Golden Crown Halo! ----
    if unit_id == UID_AEG_CMDH {
        let tz = 1.32;
        // Sleeker, taller stately armored command citadel torso
        h = h.u(sd_wedge(p, V3(0.06, 0.0, tz), V3(0.48, 0.34, 0.29), 0.18, 0.10, 0.08, 0.026), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.10, 0.0, tz + 0.22), V3(0.36, 0.26, 0.12), 0.14, 0.06, 0.06, 0.018), Mat::TitaniumBright);
        // Golden command visor + chest aquila crest
        h = h.u(sd_box(p, V3(0.44, 0.0, tz + 0.08), V3(0.050, 0.22, 0.048), 0.006), Mat::GlowGold);
        h = h.u(sd_box(p, V3(0.45, 0.0, tz - 0.08), V3(0.045, 0.16, 0.055), 0.006), Mat::TeamBright);

        // Tall angular regal golden-trimmed shoulder pauldrons
        for s in [-1.0f32, 1.0] {
            let sh_c = V3(-0.02, s * 0.44, tz + 0.18);
            h = h.u(sd_wedge(p, sh_c, V3(0.30, 0.18, 0.24), 0.08, 0.08, 0.06, 0.020), Mat::HullLight);
            h = h.u(sd_box(p, sh_c.add(V3(0.0, s * 0.16, 0.04)), V3(0.22, 0.036, 0.13), 0.008), Mat::TeamMain);
            h = h.u(sd_box(p, sh_c.add(V3(0.0, 0.0, 0.23)), V3(0.24, 0.14, 0.034), 0.006), Mat::GlowGold);
        }

        // ICONIC TOWERING DORSAL COMMAND SPIRE + GLOWING GOLDEN HOLOGRAPHIC CROWN HALO + TWIN TALL WHIP-ANTENNAS!
        if box_bound(p, V3(-0.14, 0.0, tz + 0.68), V3(0.52, 0.56, 0.60)) < h.d {
            // Central command pylon mast
            h = h.u(sd_cyl_z(p, V3(-0.08, 0.0, tz + 0.50), 0.068, 0.24), Mat::TitaniumBright);
            // Large glowing golden holographic crown / beacon halo floating above torso!
            let halo_c = V3(-0.06, 0.0, tz + 0.78);
            h = h.u(sd_torus_z(p, halo_c, 0.34, 0.048), Mat::GlowGold);
            h = h.u(sd_torus_z(p, halo_c.add(V3(0.0, 0.0, 0.14)), 0.20, 0.032), Mat::FactionGlow);
            h = h.u(sd_sphere(p, halo_c.add(V3(0.0, 0.0, 0.05)), 0.105), Mat::GlowGold);
            // Crossed holographic crown bars
            h = h.u(sd_box(p, halo_c, V3(0.32, 0.024, 0.024), 0.004), Mat::TitaniumBright);
            h = h.u(sd_box(p, halo_c, V3(0.024, 0.32, 0.024), 0.004), Mat::TitaniumBright);
            // Twin towering dorsal whip-antennas splaying outward & far upward!
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_capsule(p, V3(-0.32, s * 0.28, tz + 0.26), V3(-0.46, s * 0.44, tz + 1.12), 0.020), Mat::ChromePiston);
                h = h.u(sd_sphere(p, V3(-0.46, s * 0.44, tz + 1.15), 0.046), Mat::GlowGold);
            }
        }

        // Rear fusion pack
        h = h.u(sd_wedge(p, V3(-0.42, 0.0, tz + 0.04), V3(0.18, 0.30, 0.24), 0.02, 0.06, 0.04, 0.018), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(-0.58, 0.0, tz + 0.02), V3(0.030, 0.18, 0.10), 0.006), Mat::GlowGold);

        // Compact sleek twin arm command rail-carbines (tucked closer so crown & whips dominate silhouette!)
        for s in [-1.0f32, 1.0] {
            let elbow = V3(-0.02, s * 0.58, tz - 0.16);
            let gun_c = V3(0.24, s * 0.58, tz - 0.18);
            h = h.u(sd_capsule(p, V3(-0.02, s * 0.56, tz + 0.02), elbow, 0.064), Mat::ArmorTrim);
            h = h.u(sd_wedge(p, gun_c, V3(0.26, 0.10, 0.10), 0.04, 0.04, 0.02, 0.014), Mat::HullMid);
            h = h.u(sd_cyl_x(p, gun_c.add(V3(0.42, 0.0, 0.0)), 0.040, 0.30), Mat::WeaponMetal);
            h = h.u(sd_box(p, gun_c.add(V3(0.42, s * 0.032, 0.03)), V3(0.22, 0.022, 0.022), 0.004), Mat::FactionGlow);
        }
        return h;
    }

    // ---- BESPOKE [21] SGM (BASTION SIEGE-MECH): Wider Hunchbacked Juggernaut + Massive Left Tower Shield + Right Heavy Rotary Cannon + Shoulder Mortar Pods! ----
    if unit_id == UID_AEG_SGM {
        let tz = 1.16;
        // Wide, heavy, hunchbacked armored juggernaut fortress hull
        h = h.u(sd_wedge(p, V3(0.02, 0.0, tz), V3(0.58, 0.50, 0.30), 0.16, 0.12, 0.08, 0.030), Mat::HullMid);
        // Massive armored hunchback cowl arching over the cockpit!
        h = h.u(sd_wedge(p, V3(-0.08, 0.0, tz + 0.28), V3(0.50, 0.44, 0.18), 0.18, 0.10, 0.08, 0.024), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.06, 0.0, tz + 0.43), V3(0.32, 0.32, 0.045), 0.010), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.00, 0.0, tz + 0.47), V3(0.20, 0.22, 0.022), 0.006), Mat::TeamBright);
        // Deep recessed glowing siege visor slit
        h = h.u(sd_box(p, V3(0.52, 0.0, tz + 0.06), V3(0.048, 0.26, 0.044), 0.006), Mat::FactionGlow);
        let haz_b = if (fast_floor(p.1 * 16.0) & 1) == 0 { Mat::HazardYellow } else { Mat::ArmorTrim };
        h = h.u(sd_box(p, V3(0.54, 0.0, tz - 0.10), V3(0.045, 0.32, 0.055), 0.006), haz_b);

        // TWIN BLOCKY SHOULDER MORTAR / BREACH PODS towering symmetrically on hunchback flanks!
        for s in [-1.0f32, 1.0] {
            let pod_c = V3(-0.10, s * 0.48, tz + 0.44);
            h = h.u(sd_wedge(p, pod_c, V3(0.28, 0.20, 0.20), 0.06, 0.06, 0.03, 0.018), Mat::HullLight);
            h = h.u(sd_box(p, pod_c.add(V3(0.0, s * 0.19, 0.0)), V3(0.20, 0.032, 0.12), 0.006), Mat::TeamMain);
            // 4 glowing orange siege mortar launch tubes per shoulder!
            h = h.u(sd_box(p, pod_c.add(V3(0.25, 0.0, 0.0)), V3(0.038, 0.17, 0.16), 0.006), Mat::ArmorTrim);
            for my in [-0.075f32, 0.075] {
                for mz in [-0.065f32, 0.065] {
                    h = h.u(sd_cyl_x(p, pod_c.add(V3(0.28, my, mz)), 0.042, 0.055), Mat::GlowOrange);
                }
            }
        }

        // MASSIVE LEFT-ARM (y = -0.82) TOWER SIEGE SHIELD (huge armored riot-bunker slab!)
        if box_bound(p, V3(0.42, -0.84, tz - 0.02), V3(0.50, 0.36, 0.72)) < h.d {
            // Heavy armored left shoulder boom holding the tower shield forward
            h = h.u(sd_capsule(p, V3(0.02, -0.52, tz - 0.04), V3(0.36, -0.80, tz - 0.06), 0.115), Mat::ArmorTrim);
            let sh_c = V3(0.50, -0.84, tz - 0.02);
            // Huge thick angular vertical tower shield slab!
            h = h.u(sd_wedge(p, sh_c, V3(0.16, 0.30, 0.64), 0.04, 0.04, 0.06, 0.022), Mat::TitaniumBright);
            // Forward heavy beveled ram-plate + bold Team IFF emblem + glowing cyan shield slit!
            h = h.u(sd_box(p, sh_c.add(V3(0.13, 0.0, -0.14)), V3(0.060, 0.24, 0.26), 0.010), Mat::TeamBright);
            h = h.u(sd_box(p, sh_c.add(V3(0.15, 0.0, 0.24)), V3(0.045, 0.22, 0.075), 0.008), Mat::FactionGlow);
            let sh_haz = if (fast_floor((p.1 + p.2) * 14.0) & 1) == 0 { Mat::HazardYellow } else { Mat::ArmorTrim };
            h = h.u(sd_box(p, sh_c.add(V3(0.14, 0.0, -0.50)), V3(0.055, 0.26, 0.095), 0.008), sh_haz);
        }

        // MASSIVE RIGHT-ARM (y = +0.76) OVERSIZED HEAVY MULTI-BARREL ROTARY SIEGE CANNON!
        if box_bound(p, V3(0.68, 0.76, tz - 0.14), V3(0.92, 0.34, 0.34)) < h.d {
            let elbow = V3(-0.04, 0.74, tz - 0.14);
            let gun_c = V3(0.32, 0.76, tz - 0.16);
            h = h.u(sd_capsule(p, V3(0.0, 0.56, tz - 0.02), elbow, 0.105), Mat::ArmorTrim);
            h = h.u(sd_wedge(p, gun_c, V3(0.38, 0.20, 0.20), 0.06, 0.06, 0.03, 0.020), Mat::HullMid);
            // Underslung chunky drum ammo magazine
            h = h.u(sd_cyl_x(p, gun_c.add(V3(0.04, 0.0, -0.22)), 0.145, 0.18), Mat::HazardYellow);
            // Thick rotary 4-barrel gatling cluster jutting far forward!
            for &(dy, dz) in &[(0.065f32, 0.065f32), (-0.065, 0.065), (0.065, -0.065), (-0.065, -0.065)] {
                h = h.u(sd_cyl_x(p, gun_c.add(V3(0.68, dy, dz)), 0.036, 0.44), Mat::WeaponMetal);
            }
            // Heavy barrel clamp rings & glowing heated copper rotary muzzle collar!
            for rx in [0.54f32, 0.82] {
                h = h.u(sd_cyl_x(p, gun_c.add(V3(rx, 0.0, 0.0)), 0.125, 0.040), Mat::TitaniumBright);
            }
            h = h.u(sd_cyl_x(p, gun_c.add(V3(1.10, 0.0, 0.0)), 0.120, 0.055), Mat::CopperMuzzle);
            h = h.u(sd_box(p, gun_c.add(V3(0.60, 0.0, 0.125)), V3(0.32, 0.028, 0.024), 0.004), Mat::GlowOrange);
        }

        // Heavy rear armored bunker reactor block
        h = h.u(sd_wedge(p, V3(-0.56, 0.0, tz + 0.06), V3(0.24, 0.42, 0.28), 0.04, 0.08, 0.05, 0.020), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(-0.78, 0.0, tz + 0.02), V3(0.035, 0.26, 0.14), 0.006), Mat::FactionGlow);
        return h;
    }

    // ---- CLASSIC [7] MCH (VANGUARD STRIDER) & [80] CHIMERA MANTIS-PRIME ----
    let tz = 1.22;

    // 1. Hunched, aggressively sloped hexagonal forward-canted armored nose cockpit
    h = h.u(sd_wedge(p, V3(0.08, 0.0, tz), V3(0.56, if is_chim { 0.30 } else { 0.34 }, 0.25), 0.24, 0.12, 0.10, 0.026), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(0.16, 0.0, tz + 0.15), V3(0.38, 0.25, 0.12), 0.18, 0.06, 0.08, 0.018), Mat::TitaniumBright);
    h = h.sub_d(sd_box(p, V3(0.49, 0.0, tz + 0.04), V3(0.08, 0.20, 0.055), 0.008));
    h = h.u(sd_box(p, V3(0.47, 0.0, tz + 0.04), V3(0.042, 0.19, 0.036), 0.006), Mat::FactionGlow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.53, s * 0.13, tz - 0.11), V3(0.038, 0.046, 0.036), 0.006), if is_chim { Mat::FactionGlow } else { Mat::GlowHeadlight });
    }
    h = h.u(sd_wedge(p, V3(0.28, 0.0, tz - 0.17), V3(0.24, 0.22, 0.07), 0.08, 0.04, 0.04, 0.01), Mat::ArmorTrim);

    // 2. Massive raised angled shoulder pauldrons
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(-0.04, s * 0.48, tz + 0.12), V3(0.46, 0.32, 0.38)) >= h.d {
            continue;
        }
        let sh_c = V3(-0.04, s * 0.45, tz + 0.14);
        h = h.u(sd_wedge(p, sh_c, V3(0.36, 0.22, 0.22), 0.10, 0.10, 0.07, 0.022), Mat::HullLight);
        h = h.u(sd_wedge(p, sh_c.add(V3(0.0, 0.0, 0.16)), V3(0.24, 0.15, 0.06), 0.06, 0.06, 0.04, 0.01), Mat::TitaniumBright);
        h = h.u(sd_box(p, sh_c.add(V3(0.02, s * 0.19, -0.01)), V3(0.24, 0.035, 0.10), 0.008), Mat::TeamMain);
        if is_chim {
            // Dramatic swept Mantis predator shoulder blades!
            h = h.u(sd_taper_cap(p, sh_c.add(V3(-0.06, s * 0.08, 0.18)), sh_c.add(V3(-0.34, s * 0.22, 0.52)), 0.075, 0.014), Mat::FactionTrim);
        } else {
            let haz_stripe = if (fast_floor(p.1 * 18.0 + p.2 * 18.0) & 1) == 0 {
                Mat::HazardYellow
            } else {
                Mat::ArmorTrim
            };
            h = h.u(sd_box(p, sh_c.add(V3(0.23, s * 0.05, 0.04)), V3(0.075, 0.12, 0.065), 0.008), haz_stripe);
        }
        h = h.u(sd_cyl_y(p, V3(-0.04, s * 0.62, tz - 0.06), 0.135, 0.095), Mat::ArmorTrim);
    }

    // 3. Asymmetric Dorsal Gear
    if box_bound(p, V3(-0.12, -0.05, tz + 0.48), V3(0.36, 0.58, 0.34)) < h.d {
        if is_chim {
            // Swept spine crest + terror resonator spines
            for kx in 0..3 {
                let fx = 0.06 - (kx as f32) * 0.18;
                h = h.u(sd_taper_cap(p, V3(fx, 0.0, tz + 0.24), V3(fx - 0.18, 0.0, tz + 0.58 - (kx as f32) * 0.06), 0.048, 0.010), Mat::FactionTrim);
            }
        } else {
            let mp = V3(-0.10, -0.44, tz + 0.44);
            h = h.u(sd_wedge(p, mp, V3(0.21, 0.17, 0.13), 0.04, 0.04, 0.02, 0.014), Mat::HullMid);
            h = h.u(sd_box(p, mp.add(V3(0.18, 0.0, 0.0)), V3(0.030, 0.15, 0.105), 0.006), Mat::ArmorTrim);
            for my in [-0.085f32, 0.0, 0.085] {
                for mz in [-0.042f32, 0.042] {
                    h = h.u(sd_sphere(p, mp.add(V3(0.205, my, mz)), 0.026), Mat::GlowOrange);
                }
            }
            h = h.u(sd_cyl_z(p, V3(-0.28, 0.34, tz + 0.42), 0.052, 0.19), Mat::RustOxide);
            h = h.u(sd_cyl_z(p, V3(-0.28, 0.34, tz + 0.59), 0.064, 0.025), Mat::CopperMuzzle);
            h = h.u(sd_capsule(p, V3(-0.26, -0.18, tz + 0.28), V3(-0.34, -0.22, tz + 0.72), 0.014), Mat::ChromePiston);
        }
    }

    // 4. Rear Fusion Reactor Engine Block
    if box_bound(p, V3(-0.48, 0.0, tz + 0.04), V3(0.24, 0.40, 0.28)) < h.d {
        h = h.u(sd_wedge(p, V3(-0.46, 0.0, tz + 0.04), V3(0.20, 0.34, 0.23), 0.02, 0.08, 0.04, 0.018), Mat::ArmorTrim);
        for gz in [-0.08f32, 0.0, 0.08, 0.16] {
            h = h.u(sd_box(p, V3(-0.62, 0.0, tz + gz), V3(0.032, 0.24, 0.024), 0.005), Mat::HullLight);
        }
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.63, s * 0.14, tz - 0.06), V3(0.026, 0.065, 0.085), 0.006), Mat::FactionGlow);
            h = h.u(sd_capsule(p, V3(-0.46, s * 0.32, tz - 0.12), V3(-0.46, s * 0.32, tz + 0.16), 0.030), Mat::RustOxide);
        }
    }

    // 5. Wide Low-Slung Twin Railgun Forearm Pods
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(0.56, s * 0.67, tz - 0.18), V3(0.80, 0.24, 0.28)) >= h.d {
            continue;
        }
        let elbow = V3(-0.04, s * 0.67, tz - 0.22);
        let gun_c = V3(0.26, s * 0.68, tz - 0.24);
        h = h.u(sd_capsule(p, V3(-0.04, s * 0.65, tz - 0.04), elbow, 0.072), Mat::ArmorTrim);
        h = h.u(sd_cyl_y(p, elbow, 0.095, 0.085), Mat::HullMid);
        h = h.u(sd_wedge(p, gun_c, V3(0.32, 0.125, 0.13), 0.04, 0.04, 0.02, 0.016), Mat::HullMid);
        h = h.u(sd_box(p, gun_c.add(V3(-0.02, s * 0.105, 0.02)), V3(0.22, 0.032, 0.075), 0.008), Mat::TeamMain);
        let b_len = if s > 0.0 { 0.44 } else { 0.40 };
        h = h.u(sd_cyl_x(p, gun_c.add(V3(0.52, 0.0, 0.048)), 0.038, b_len), Mat::WeaponMetal);
        h = h.u(sd_cyl_x(p, gun_c.add(V3(0.52, 0.0, -0.048)), 0.038, b_len), Mat::WeaponMetal);
        h = h.u(sd_box(p, gun_c.add(V3(0.54, s * 0.028, 0.0)), V3(0.32, 0.032, 0.026), 0.005), Mat::FactionGlow);
        if is_chim {
            // Under-slung mantis plasma scythe fin!
            h = h.u(sd_taper_cap(p, gun_c.add(V3(0.28, 0.0, -0.10)), gun_c.add(V3(0.92, 0.0, -0.22)), 0.044, 0.010), Mat::FactionTrim);
        } else {
            for rx in [0.34f32, 0.54, 0.74] {
                h = h.u(sd_box(p, gun_c.add(V3(rx, 0.0, 0.0)), V3(0.032, 0.056, 0.098), 0.008), Mat::TitaniumBright);
            }
            h = h.u(sd_box(p, gun_c.add(V3(0.52 + b_len, 0.0, 0.048)), V3(0.075, 0.052, 0.044), 0.008), Mat::CopperMuzzle);
            h = h.u(sd_box(p, gun_c.add(V3(0.52 + b_len, 0.0, -0.048)), V3(0.075, 0.052, 0.044), 0.008), Mat::CopperMuzzle);
        }
    }

    h
}

/// CHASSIS_MECH_QUAD (21): 3 Bespoke Quad-Walker Legs!
///   - [51]  GOL  (FERRUM Goliath): Heavy industrial siege crab legs w/ ochre hazard knee guards!
///   - [102] THOR (AEGIS Crawler-Mech): Sleek angular NATO titanium 4-leg flak walker!
///   - [131] GORG (CHIMERA Gorgon): Predatory arched obsidian-chitin 4-leg juggernaut!
fn sdf_mech_quad_legs(p: V3, unit_id: u8, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let bob = pose.bob * 0.8;
    let is_thor = unit_id == UID_AEG_THOR;
    let is_gorg = unit_id == UID_CHM_GORG;

    if is_gorg {
        // Sleek heavy obsidian carapace hip chassis + glowing magenta core!
        h = h.u(sd_wedge(p, V3(0.0, 0.0, 0.78 + bob), V3(0.56, 0.48, 0.14), 0.18, 0.14, 0.12, 0.024), Mat::HullDark);
        h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.94 + bob), 0.34, 0.075), Mat::FactionTrim);
        h = h.u(sd_sphere(p, V3(0.0, 0.0, 0.62 + bob), 0.22), Mat::FactionGlow);
        let legs: [(f32, f32, f32, f32); 4] = [
            ( 1.0,  1.0, pose.l_swing * 0.8, pose.l_lift),
            ( 1.0, -1.0, pose.r_swing * 0.8, pose.r_lift),
            (-1.0,  1.0, pose.r_swing * 0.8, pose.r_lift),
            (-1.0, -1.0, pose.l_swing * 0.8, pose.l_lift),
        ];
        for (sx, sy, sw, lift) in legs {
            let hip   = V3(sx * 0.40, sy * 0.40, 0.78 + bob);
            let knee  = V3(sx * 0.84 + sw * 0.4, sy * 0.88, 1.06 + lift * 0.4);
            let ankle = V3(sx * 1.10 + sw * 0.65, sy * 1.12, 0.34 + lift);
            let foot  = V3(sx * 1.06 + sw * 0.70, sy * 1.08, 0.05 + lift);
            h = h.u(sd_taper_cap(p, hip, knee, 0.11, 0.085), Mat::HullMid);
            h = h.u(sd_taper_cap(p, knee, knee.add(V3(sx * 0.14, sy * 0.14, 0.24)), 0.075, 0.016), Mat::FactionTrim);
            h = h.u(sd_taper_cap(p, knee, ankle, 0.095, 0.068), Mat::HullLight);
            h = h.u(sd_taper_cap(p, ankle, foot, 0.075, 0.036), Mat::ArmorTrim);
            h = h.u(sd_box(p, knee.add(V3(sx * 0.06, sy * 0.06, -0.02)), V3(0.05, 0.05, 0.08), 0.008), Mat::TeamMain);
        }
        return h;
    }

    // Massive broad heavy industrial octagonal/square hip chassis platform (Goliath / Aegis Crawler)
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.72 + bob), if is_thor { 0.48 } else { 0.54 }, 0.14), Mat::HullDark);
    h = h.u(sd_wedge(p, V3(0.0, 0.0, 0.76 + bob), V3(if is_thor { 0.52 } else { 0.58 }, if is_thor { 0.48 } else { 0.56 }, 0.14), 0.12, 0.10, 0.10, 0.026), Mat::HullMid);
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.92 + bob), 0.38, 0.075), Mat::ArmorTrim);
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.57 + bob), 0.22, 0.045), Mat::FactionGlow);

    let legs: [(f32, f32, f32, f32); 4] = [
        ( 1.0,  1.0, pose.l_swing * 0.7, pose.l_lift),
        ( 1.0, -1.0, pose.r_swing * 0.7, pose.r_lift),
        (-1.0,  1.0, pose.r_swing * 0.7, pose.r_lift),
        (-1.0, -1.0, pose.l_swing * 0.7, pose.l_lift),
    ];
    for (sx, sy, sw, lift) in legs {
        if box_bound(p, V3(sx * 0.74, sy * 0.74, 0.50), V3(0.56, 0.56, 0.56)) >= h.d {
            continue;
        }
        let hip   = V3(sx * 0.42, sy * 0.42, 0.74 + bob);
        let knee  = V3(sx * 0.84 + sw * 0.4, sy * 0.84, 0.86 + lift * 0.4);
        let ankle = V3(sx * 1.02 + sw * 0.65, sy * 1.02, 0.24 + lift);
        let foot  = V3(sx * 1.06 + sw * 0.72, sy * 1.06, 0.07 + lift);

        h = h.u(sd_capsule(p, hip, knee, if is_thor { 0.095 } else { 0.115 }), Mat::ArmorTrim);
        let up_mid = hip.add(knee).mul(0.5).add(V3(0.0, 0.0, 0.07));
        h = h.u(sd_box(p, up_mid, V3(0.16, 0.14, 0.09), 0.020), Mat::HullLight);
        h = h.u(sd_capsule(p, hip.add(V3(0.0, 0.0, -0.10)), knee.add(V3(0.0, 0.0, -0.09)), 0.034), Mat::ChromePiston);

        h = h.u(sd_sphere(p, knee, if is_thor { 0.125 } else { 0.145 }), Mat::ArmorTrim);
        h = h.u(sd_box(p, knee.add(V3(sx * 0.10, sy * 0.10, 0.04)), V3(0.085, 0.085, 0.105), 0.014), if is_thor { Mat::TitaniumBright } else { Mat::HazardYellow });

        h = h.u(sd_capsule(p, knee, ankle, if is_thor { 0.085 } else { 0.098 }), Mat::HullMid);
        let shin_mid = knee.add(ankle).mul(0.5);
        h = h.u(sd_box(p, shin_mid.add(V3(sx * 0.05, sy * 0.05, 0.04)), V3(0.11, 0.11, 0.17), 0.016), Mat::HullLight);
        h = h.u(sd_box(p, shin_mid.add(V3(sx * 0.11, sy * 0.11, 0.05)), V3(0.052, 0.052, 0.095), 0.008), Mat::TeamMain);
        h = h.u(sd_capsule(p, knee.add(V3(-sx * 0.08, -sy * 0.08, -0.04)), ankle.add(V3(-sx * 0.06, -sy * 0.06, 0.06)), 0.030), Mat::ChromePiston);

        h = h.u(sd_cyl_z(p, foot, if is_thor { 0.18 } else { 0.21 }, 0.062), Mat::HullDark);
        h = h.u(sd_cyl_z(p, foot.add(V3(0.0, 0.0, 0.05)), 0.14, 0.040), if is_thor { Mat::ArmorTrim } else { Mat::RustOxide });
    }
    h
}

/// CHASSIS_MECH_QUAD (21): 3 Bespoke Heavy Quad-Walker Turrets!
fn sdf_mech_quad_torso(p: V3, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 1.24;

    if unit_id == UID_AEG_THOR {
        // ---- [102] THOR (AEGIS CRAWLER-MECH): Angular NATO flak quad-turret w/ QUAD ROTARY AUTOCANNONS & DORSAL OPTIC POD! ----
        h = h.u(sd_wedge(p, V3(-0.02, 0.0, tz), V3(0.58, 0.48, 0.24), 0.22, 0.12, 0.10, 0.024), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(-0.04, 0.0, tz + 0.20), V3(0.38, 0.34, 0.08), 0.12, 0.08, 0.06, 0.014), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(-0.04, 0.0, tz + 0.28), V3(0.24, 0.20, 0.024), 0.006), Mat::TeamBright);
        h = h.u(sd_box(p, V3(0.52, 0.0, tz + 0.04), V3(0.045, 0.30, 0.055), 0.006), Mat::GlowCyan);
        // Dorsal elevated sky-tracking grenade/sensor turret pod!
        h = h.u(sd_cyl_z(p, V3(-0.20, 0.0, tz + 0.36), 0.16, 0.10), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(-0.20, 0.0, tz + 0.50), V3(0.18, 0.28, 0.11), 0.014), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.01, 0.0, tz + 0.50), V3(0.032, 0.22, 0.068), 0.005), Mat::GlowCyan);
        // Twin OVER/UNDER DUAL AUTOCANNON ARMS (4 crisp rotary barrels total!)
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.08, s * 0.54, tz + 0.02), V3(0.34, 0.14, 0.16), 0.016), Mat::HullLight);
            h = h.u(sd_box(p, V3(0.04, s * 0.68, tz + 0.04), V3(0.24, 0.036, 0.088), 0.006), Mat::TeamMain);
            for dz in [-0.055f32, 0.055] {
                h = h.u(sd_cyl_x(p, V3(0.76, s * 0.54, tz + dz), 0.036, 0.44), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(p, V3(1.20, s * 0.54, tz + dz), 0.048, 0.042), Mat::ChromePiston);
            }
            h = h.u(sd_box(p, V3(0.64, s * 0.54, tz + 0.10), V3(0.22, 0.040, 0.024), 0.004), Mat::GlowCyan);
        }
        return h;
    }

    if unit_id == UID_CHM_GORG {
        // ---- [131] GORG (CHIMERA GORGON HEAVY-MECH): Heavy Obsidian Terror Juggernaut + Swept Bone Crown + Twin Long Rail-Lances! ----
        h = h.u(sd_wedge(p, V3(0.0, 0.0, tz + 0.04), V3(0.64, 0.48, 0.24), 0.26, 0.16, 0.12, 0.026), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.04, 0.0, tz + 0.22), V3(0.42, 0.32, 0.10), 0.16, 0.10, 0.08, 0.016), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.0, 0.0, tz + 0.31), V3(0.26, 0.18, 0.026), 0.006), Mat::TeamBright);
        // Predatory glowing triple-eye terror visor prow!
        h = h.u(sd_sphere(p, V3(0.58, 0.0, tz + 0.04), 0.082), Mat::FactionGlow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_sphere(p, V3(0.52, s * 0.16, tz + 0.08), 0.048), Mat::FactionGlow);
            // Swept bone-chrome dorsal terror shoulder blades!
            h = h.u(sd_taper_cap(p, V3(-0.14, s * 0.34, tz + 0.20), V3(-0.76, s * 0.56, tz + 0.66), 0.095, 0.018), Mat::FactionTrim);
            h = h.u(sd_box(p, V3(-0.08, s * 0.48, tz + 0.04), V3(0.36, 0.052, 0.10), 0.008), Mat::TeamMain);
            // Twin extra-long electromagnetic rail-lance arms!
            h = h.u(sd_box(p, V3(0.34, s * 0.46, tz - 0.02), V3(0.26, 0.11, 0.12), 0.014), Mat::HullLight);
            h = h.u(sd_cyl_x(p, V3(0.92, s * 0.46, tz - 0.02), 0.052, 0.52), Mat::WeaponMetal);
            h = h.u(sd_box(p, V3(0.98, s * 0.46, tz + 0.04), V3(0.44, 0.026, 0.022), 0.004), Mat::FactionGlow);
            h = h.u(sd_taper_cap(p, V3(1.22, s * 0.46, tz - 0.02), V3(1.54, s * 0.46, tz - 0.02), 0.054, 0.018), Mat::FactionTrim);
        }
        return h;
    }

    // Enormous broad riveted fortress-foundry turret hull
    h = h.u(sd_wedge(p, V3(-0.04, 0.0, tz), V3(0.68, 0.58, 0.28), 0.18, 0.12, 0.12, 0.028), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(-0.06, 0.0, tz + 0.22), V3(0.48, 0.44, 0.11), 0.10, 0.08, 0.08, 0.018), Mat::TitaniumBright);
    // Bold Team IFF roof identification stripe + flank slabs
    h = h.u(sd_box(p, V3(-0.06, 0.0, tz + 0.31), V3(0.30, 0.24, 0.026), 0.008), Mat::TeamBright);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(-0.02, s * 0.56, tz + 0.02), V3(0.44, 0.055, 0.14), 0.010), Mat::TeamMain);
        // Heavy ERA bricks along turret cheeks
        for kx in 0..3 {
            let ex = 0.12 + (kx as f32) * 0.18;
            h = h.u(sd_box(p, V3(ex, s * 0.49, tz + 0.04), V3(0.072, 0.055, 0.095), 0.008), Mat::ArmorTrim);
        }
    }
    // Glowing molten furnace visor slit + hazard brow
    let haz = if (fast_floor(p.1 * 16.0) & 1) == 0 { Mat::HazardYellow } else { Mat::ArmorTrim };
    h = h.u(sd_box(p, V3(0.58, 0.0, tz + 0.12), V3(0.055, 0.36, 0.055), 0.008), haz);
    h = h.u(sd_box(p, V3(0.60, 0.0, tz + 0.01), V3(0.045, 0.32, 0.048), 0.006), Mat::FactionGlow);

    // Twin GIGANTIC heavy siege cannons mounted wide on turret flanks!
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(0.74, s * 0.44, tz - 0.02), V3(0.84, 0.18, 0.18)) < h.d {
            h = h.u(sd_box(p, V3(0.46, s * 0.44, tz - 0.02), V3(0.24, 0.12, 0.12), 0.014), Mat::ArmorTrim);
            h = h.u(sd_cyl_x(p, V3(0.86, s * 0.44, tz - 0.02), 0.072, 0.44), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(p, V3(1.16, s * 0.44, tz - 0.02), 0.052, 0.28), Mat::WeaponMetal);
            h = h.u(sd_box(p, V3(1.42, s * 0.44, tz - 0.02), V3(0.095, 0.088, 0.082), 0.010), Mat::CopperMuzzle);
            h = h.u(sd_box(p, V3(0.88, s * 0.49, tz - 0.02), V3(0.24, 0.026, 0.032), 0.004), Mat::FactionGlow);
        }
    }

    // Twin towering industrial foundry smokestacks + furnace grates on rear!
    if box_bound(p, V3(-0.62, 0.0, tz + 0.34), V3(0.28, 0.50, 0.50)) < h.d {
        h = h.u(sd_box(p, V3(-0.66, 0.0, tz + 0.02), V3(0.16, 0.40, 0.20), 0.018), Mat::ArmorTrim);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_cyl_z(p, V3(-0.56, s * 0.32, tz + 0.44), 0.078, 0.30), Mat::RustOxide);
            h = h.u(sd_cyl_z(p, V3(-0.56, s * 0.32, tz + 0.72), 0.096, 0.035), Mat::CopperMuzzle);
            h = h.u(sd_box(p, V3(-0.79, s * 0.18, tz + 0.02), V3(0.035, 0.11, 0.13), 0.006), Mat::FactionGlow);
        }
    }
    h
}

/// CHASSIS_MECH_SPIDER (22): 4 Bespoke Chimera Spider-Walker Archetypes!
///   - [63] SCMD: Tall imperial command spider (elevated high-arched regal legs!)
///   - [77] TACH: Agile 4-legged Tachikoma recon spider w/ bulbous rear pod!
///   - [79] STK : Low, predatory crouched tri-leg tank-destroyer!
///   - [82] FLY : Heavy armored shock-braced terror walker legs!
fn sdf_mech_spider_legs(p: V3, unit_id: u8, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let bob = pose.bob * 0.7;

    if unit_id == UID_CHM_TACH {
        // [77] TACH (SPIDER-EYE GSR): Agile compact 4-legged Tachikoma recon spider w/ wheeled footpads!
        let pz = 0.62 + bob;
        h = h.u(sd_cyl_z(p, V3(0.0, 0.0, pz), 0.28, 0.095), Mat::ArmorTrim);
        h = h.u(sd_sphere(p, V3(-0.34, 0.0, pz + 0.04), 0.22), Mat::HullMid); // Bulbous Tachikoma rear abdomen pod!
        h = h.u(sd_cyl_z(p, V3(0.0, 0.0, pz + 0.11), 0.18, 0.050), Mat::WeaponMetal);

        let quad_legs: [(f32, f32, f32, f32); 4] = [
            ( 0.72,  0.70, pose.l_swing * 0.75, pose.l_lift),
            ( 0.72, -0.70, pose.r_swing * 0.75, pose.r_lift),
            (-0.72,  0.70, pose.r_swing * 0.75, pose.r_lift),
            (-0.72, -0.70, pose.l_swing * 0.75, pose.l_lift),
        ];
        for (dx, dy, sw, lift) in quad_legs {
            let hip  = V3(dx * 0.28, dy * 0.28, pz);
            let knee = V3(dx * 0.72 + sw * 0.25, dy * 0.72, pz + 0.24 + lift * 0.4);
            let foot = V3(dx * 0.96 + sw * 0.55, dy * 0.96, 0.09 + lift);
            if box_bound(p, knee.add(foot).mul(0.5), V3(0.50, 0.50, 0.54)) >= h.d {
                continue;
            }
            h = h.u(sd_capsule(p, hip, knee, 0.062), Mat::HullLight);
            h = h.u(sd_sphere(p, knee, 0.088), Mat::FactionTrim);
            h = h.u(sd_capsule(p, knee, foot, 0.056), Mat::HullMid);
            h = h.u(sd_capsule(p, knee.add(foot).mul(0.5), foot.add(V3(0.0, 0.0, 0.08)), 0.062), Mat::TeamMain);
            // Iconic rounded Tachikoma wheeled recon foot-rollers!
            h = h.u(sd_sphere(p, foot, 0.095), Mat::RubberDark);
            h = h.u(sd_sphere(p, foot.add(V3(dx * 0.05, dy * 0.05, 0.0)), 0.045), Mat::FactionGlow);
        }
        return h;
    }

    if unit_id == UID_CHM_FLY {
        // [82] FLY (FLAYER SONIC WALKER): Heavy muscular braced terror-walker legs w/ ventral acoustic diffusers!
        let pz = 0.74 + bob;
        h = h.u(sd_cyl_z(p, V3(0.0, 0.0, pz), 0.40, 0.14), Mat::HullDark);
        h = h.u(sd_wedge(p, V3(0.04, 0.0, pz + 0.06), V3(0.46, 0.38, 0.12), 0.14, 0.10, 0.08, 0.024), Mat::ArmorTrim);
        h = h.u(sd_cyl_z(p, V3(0.0, 0.0, pz - 0.14), 0.24, 0.055), Mat::FactionGlow);

        let heavy_legs: [(f32, f32, f32, f32); 3] = [
            ( 0.62,  0.80, pose.l_swing * 0.65, pose.l_lift),
            ( 0.62, -0.80, pose.r_swing * 0.65, pose.r_lift),
            (-0.98,  0.00, -pose.l_swing * 0.50, pose.r_lift * 0.7),
        ];
        for (dx, dy, sw, lift) in heavy_legs {
            let hip  = V3(dx * 0.34, dy * 0.34, pz);
            let knee = V3(dx * 0.84 + sw * 0.20, dy * 0.84, 0.96 + lift * 0.4);
            let mid  = V3(dx * 1.06 + sw * 0.35, dy * 1.06, 0.44 + lift * 0.5);
            let claw = V3(dx * 1.00 + sw * 0.50, dy * 1.00, 0.07 + lift);
            if box_bound(p, knee.add(claw).mul(0.5), V3(0.64, 0.64, 0.68)) >= h.d {
                continue;
            }
            h = h.u(sd_capsule(p, hip, knee, 0.108), Mat::HullDark);
            h = h.u(sd_capsule(p, hip.add(V3(0.0, 0.0, 0.08)), knee.add(V3(0.0, 0.0, 0.09)), 0.056), Mat::FactionTrim);
            h = h.u(sd_sphere(p, knee, 0.135), Mat::ArmorTrim);
            h = h.u(sd_taper_cap(p, knee, knee.add(V3(dx * 0.24, dy * 0.24, 0.26)), 0.068, 0.014), Mat::FactionTrim);
            h = h.u(sd_capsule(p, knee, mid, 0.100), Mat::HullMid);
            h = h.u(sd_capsule(p, mid, claw, 0.082), Mat::ArmorTrim);
            h = h.u(sd_capsule(p, knee.add(mid).mul(0.5), mid, 0.106), Mat::TeamMain);
            h = h.u(sd_cyl_z(p, claw, 0.165, 0.062), Mat::HullDark);
        }
        return h;
    }

    // [63] SCMD (tall stately imperial legs) vs [79] STK (low wide crouched ambush TD legs)
    let is_scmd = unit_id == UID_CHM_SCMD;
    let pz = if is_scmd { 0.88 + bob } else { 0.62 + bob };
    let knee_z = if is_scmd { 1.24 } else { 0.90 };
    let reach = if is_scmd { 0.90 } else { 1.12 };

    // Sleek organic triangular insectoid pelvis hub
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, pz), 0.32, 0.11), Mat::ArmorTrim);
    h = h.u(sd_wedge(p, V3(0.06, 0.0, pz + 0.04), V3(0.36, 0.28, 0.09), 0.16, 0.08, 0.10, 0.020), Mat::HullMid);
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, pz + 0.13), 0.20, 0.055), Mat::WeaponMetal);
    if is_scmd {
        // Golden imperial pelvic halo ring!
        h = h.u(sd_torus_z(p, V3(0.0, 0.0, pz - 0.06), 0.34, 0.032), Mat::GlowGold);
    }

    // 3 dramatic razor-angled spider legs in 120-degree predatory Y-stance
    let tri_legs: [(f32, f32, f32, f32); 3] = [
        ( 0.56,  0.83, pose.l_swing * 0.85, pose.l_lift * 1.2),  // Front-Left
        ( 0.56, -0.83, pose.r_swing * 0.85, pose.r_lift * 1.2),  // Front-Right
        (-1.00,  0.00, -pose.l_swing * 0.65, pose.r_lift * 0.8), // Rear Stabilizer
    ];
    for (dx, dy, sw, lift) in tri_legs {
        let hip   = V3(dx * 0.26, dy * 0.26, pz + 0.02);
        let knee  = V3(dx * (0.72 * reach) + sw * 0.25, dy * (0.72 * reach), knee_z + lift * 0.5);
        let mid_l = V3(dx * (1.00 * reach) + sw * 0.45, dy * (1.00 * reach), 0.50 + lift * 0.6);
        let claw  = V3(dx * (0.96 * reach) + sw * 0.65, dy * (0.96 * reach), 0.05 + lift);

        if box_bound(p, knee.add(claw).mul(0.5), V3(0.68, 0.68, 0.74)) >= h.d {
            continue;
        }
        h = h.u(sd_taper_cap(p, hip, knee, 0.072, 0.055), Mat::HullDark);
        h = h.u(sd_taper_cap(p, hip.add(V3(0.0, 0.0, 0.05)), knee.add(V3(0.0, 0.0, 0.06)), 0.036, 0.020), Mat::FactionTrim);
        h = h.u(sd_sphere(p, knee, 0.088), Mat::ArmorTrim);
        let spur_h = if is_scmd { 0.34 } else { 0.18 };
        h = h.u(sd_taper_cap(p, knee, knee.add(V3(dx * 0.16, dy * 0.16, spur_h)), 0.044, 0.008), if is_scmd { Mat::GlowGold } else { Mat::FactionTrim });
        h = h.u(sd_sphere(p, knee.add(V3(dx * 0.07, dy * 0.07, 0.02)), 0.034), Mat::FactionGlow);
        h = h.u(sd_taper_cap(p, knee, mid_l, 0.068, 0.050), Mat::HullMid);
        h = h.u(sd_taper_cap(p, mid_l, claw, 0.052, 0.022), Mat::HullDark);
        h = h.u(sd_taper_cap(p, knee.add(mid_l).mul(0.5), mid_l, 0.058, 0.046), Mat::TeamMain);
        h = h.u(sd_cyl_z(p, claw, if is_scmd { 0.095 } else { 0.125 }, 0.038), Mat::ArmorTrim);
    }
    h
}

/// CHASSIS_MECH_SPIDER (22): 4 Bespoke Chimera Spider-Walker Torsos!
fn sdf_mech_spider_torso(p: V3, unit_id: u8) -> Hit {
    let mut h = Hit::far();

    match unit_id {
        // ---- [63] SCMD (SOVEREIGN SPIDER CV): Elevated Dorsal Spire-Crown + Orbiting Magenta Command Halo! ----
        UID_CHM_SCMD => {
            let tz = 1.18;
            // Tall imperial throne carapace
            h = h.u(sd_wedge(p, V3(0.0, 0.0, tz), V3(0.50, 0.38, 0.22), 0.18, 0.16, 0.10, 0.028), Mat::HullMid);
            h = h.u(sd_wedge(p, V3(0.0, 0.0, tz + 0.16), V3(0.36, 0.26, 0.09), 0.12, 0.10, 0.08, 0.018), Mat::TitaniumBright);
            h = h.u(sd_box(p, V3(0.0, 0.0, tz + 0.24), V3(0.22, 0.18, 0.024), 0.008), Mat::TeamBright);
            // Twin flank autocannon mandibles (compact so imperial crown dominates!)
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_box(p, V3(0.04, s * 0.40, tz + 0.02), V3(0.32, 0.075, 0.095), 0.012), Mat::TeamMain);
                h = h.u(sd_cyl_x(p, V3(0.50, s * 0.40, tz + 0.02), 0.034, 0.28), Mat::WeaponMetal);
                h = h.u(sd_taper_cap(p, V3(-0.14, s * 0.32, tz + 0.14), V3(-0.44, s * 0.46, tz + 0.48), 0.056, 0.012), Mat::FactionTrim);
            }
            // Triple imperial gold-magenta eyes
            h = h.u(sd_sphere(p, V3(0.46, 0.0, tz + 0.02), 0.062), Mat::GlowGold);
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_sphere(p, V3(0.38, s * 0.14, tz + 0.00), 0.042), Mat::FactionGlow);
            }
            // ICONIC ELEVATED DORSAL IMPERIAL SPIRE-CROWN + ORBITING MAGENTA COMMAND HALO!
            if box_bound(p, V3(-0.06, 0.0, tz + 0.62), V3(0.54, 0.54, 0.56)) < h.d {
                // Towering obsidian spire obelisk rising straight up!
                h = h.u(sd_taper_cap(p, V3(-0.06, 0.0, tz + 0.24), V3(-0.06, 0.0, tz + 1.06), 0.14, 0.024), Mat::HullDark);
                // Crowned with glowing imperial beacon gem
                h = h.u(sd_sphere(p, V3(-0.06, 0.0, tz + 1.08), 0.072), Mat::GlowGold);
                // Wide glowing orbiting magenta command halo ring around the spire!
                let halo_p = p.sub(V3(-0.06, 0.0, tz + 0.68)).rot_y(0.96, -0.28);
                h = h.u(sd_torus_z(halo_p, V3(0.0, 0.0, 0.0), 0.42, 0.048), Mat::FactionGlow);
                h = h.u(sd_torus_z(p, V3(-0.06, 0.0, tz + 0.84), 0.24, 0.032), Mat::GlowGold);
                // 4 radial bone crown prongs framing the spire
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_taper_cap(p, V3(-0.06, s * 0.16, tz + 0.28), V3(-0.06, s * 0.34, tz + 0.62), 0.042, 0.010), Mat::FactionTrim);
                    h = h.u(sd_taper_cap(p, V3(-0.06 + s * 0.16, 0.0, tz + 0.28), V3(-0.06 + s * 0.34, 0.0, tz + 0.62), 0.042, 0.010), Mat::FactionTrim);
                }
            }
        }

        // ---- [77] TACH (SPIDER-EYE GSR): Huge Glowing Spherical Omnidirectional Optical Eye-Dome + Tall Sensor Whip! ----
        UID_CHM_TACH => {
            let tz = 0.88;
            // Compact rounded agile recon chassis cradle
            h = h.u(sd_cyl_z(p, V3(0.0, 0.0, tz), 0.42, 0.12), Mat::HullMid);
            h = h.u(sd_box(p, V3(0.0, 0.0, tz + 0.04), V3(0.32, 0.44, 0.09), 0.018), Mat::TeamMain);
            // Compact twin forward chin autocannons (short, non-dominant!)
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_cyl_x(p, V3(0.50, s * 0.26, tz - 0.04), 0.032, 0.22), Mat::WeaponMetal);
                h = h.u(sd_box(p, V3(0.18, s * 0.38, tz + 0.06), V3(0.18, 0.06, 0.07), 0.010), Mat::TeamBright);
            }
            // ICONIC HUGE GLOWING SPHERICAL OMNIDIRECTIONAL OPTICAL EYE-DOME!
            let eye_c = V3(0.04, 0.0, tz + 0.36);
            h = h.u(sd_sphere(p, eye_c, 0.34), Mat::FactionGlow);
            // Obsidian armored orbital shutter ribs & brow cradling the giant glowing eye!
            let shell_o = sd_sphere(p, eye_c, 0.38);
            let shell_i = sd_sphere(p, eye_c.add(V3(0.14, 0.0, 0.04)), 0.34);
            h = h.u(shell_o.max(-shell_i), Mat::HullDark);
            h = h.u(sd_torus_z(p, eye_c.add(V3(0.0, 0.0, -0.10)), 0.36, 0.042), Mat::FactionTrim);
            // Bright central glowing pupil lens on front of the dome!
            h = h.u(sd_sphere(p, eye_c.add(V3(0.30, 0.0, 0.02)), 0.135), Mat::GlowHeadlight);
            h = h.u(sd_torus_z(p, eye_c.add(V3(0.0, 0.0, 0.26)), 0.22, 0.030), Mat::TitaniumBright);
            // Tall whipping rear GSR sensor antenna mast!
            h = h.u(sd_capsule(p, V3(-0.34, 0.0, tz + 0.16), V3(-0.56, 0.0, tz + 1.18), 0.024), Mat::ChromePiston);
            h = h.u(sd_sphere(p, V3(-0.56, 0.0, tz + 1.20), 0.068), Mat::FactionGlow);
            h = h.u(sd_torus_z(p, V3(-0.48, 0.0, tz + 0.88), 0.16, 0.024), Mat::FactionTrim);
        }

        // ---- [82] FLY (FLAYER SONIC WALKER): Massive Forward-Facing Glowing Parabolic Sonic-Scream Dish + Ribbed Acoustic Fins! ----
        UID_CHM_FLY => {
            let tz = 1.06;
            // Heavy armored terror torso block behind the sonic dish
            h = h.u(sd_wedge(p, V3(-0.24, 0.0, tz), V3(0.50, 0.48, 0.26), 0.12, 0.18, 0.10, 0.028), Mat::HullMid);
            h = h.u(sd_box(p, V3(-0.26, 0.0, tz + 0.24), V3(0.30, 0.32, 0.045), 0.010), Mat::TeamBright);
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_box(p, V3(-0.22, s * 0.48, tz + 0.04), V3(0.34, 0.065, 0.13), 0.010), Mat::TeamMain);
            }
            // ICONIC MASSIVE FORWARD-FACING GLOWING PARABOLIC SONIC-SCREAM DISH!
            let dish_c = V3(0.40, 0.0, tz + 0.20);
            if box_bound(p, dish_c, V3(0.54, 0.68, 0.68)) < h.d {
                // Thick outer flared parabolic horn casing
                let outer_d = sd_cyl_x(p, dish_c, 0.50, 0.14);
                // Carve deep concave glowing acoustic bowl in front!
                let bowl_cut = sd_sphere(p, dish_c.add(V3(0.38, 0.0, 0.0)), 0.50);
                h = h.u(outer_d.max(-bowl_cut), Mat::HullDark);
                // Glowing magenta resonant parabolic dish interior!
                let glow_d = sd_cyl_x(p, dish_c.add(V3(0.04, 0.0, 0.0)), 0.43, 0.09);
                h = h.u(glow_d.max(-bowl_cut), Mat::FactionGlow);
                // Bright pulsing central acoustic emitter needle + concentric wave ring!
                h = h.u(sd_taper_cap(p, dish_c.add(V3(-0.04, 0.0, 0.0)), dish_c.add(V3(0.46, 0.0, 0.0)), 0.10, 0.036), Mat::GlowGold);
                h = h.u(sd_sphere(p, dish_c.add(V3(0.48, 0.0, 0.0)), 0.075), Mat::GlowHeadlight);
                // Flared RIBBED ACOUSTIC CHROME-BONE FINS radiating dramatically around the dish!
                for &(dy, dz) in &[
                    ( 0.54f32,  0.26f32), (-0.54,  0.26),
                    ( 0.54,    -0.26),    (-0.54, -0.26),
                    ( 0.00,     0.58),    ( 0.00, -0.44),
                ] {
                    h = h.u(
                        sd_taper_cap(
                            p,
                            dish_c.add(V3(-0.20, dy * 0.58, dz * 0.58)),
                            dish_c.add(V3(0.26, dy * 1.12, dz * 1.12)),
                            0.068,
                            0.016,
                        ),
                        Mat::FactionTrim,
                    );
                }
            }
            // Rear heavy acoustic capacitor tanks
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_cyl_x(p, V3(-0.62, s * 0.24, tz + 0.12), 0.135, 0.24), Mat::ArmorTrim);
                h = h.u(sd_sphere(p, V3(-0.84, s * 0.24, tz + 0.12), 0.105), Mat::FactionGlow);
            }
        }

        // ---- [79] STK (STALKER TRI-LEG TD): Low Predatory Wedge + EXTRA-LONG Oversized Dorsal Needle Railgun! ----
        _ => {
            let tz = 0.88;
            // Ultra-low sleek predatory wedge carapace
            h = h.u(sd_wedge(p, V3(0.02, 0.0, tz), V3(0.66, 0.40, 0.16), 0.30, 0.24, 0.16, 0.028), Mat::HullMid);
            h = h.u(sd_wedge(p, V3(0.00, 0.0, tz + 0.11), V3(0.44, 0.26, 0.07), 0.18, 0.14, 0.10, 0.018), Mat::TitaniumBright);
            h = h.u(sd_box(p, V3(-0.06, 0.0, tz + 0.16), V3(0.24, 0.15, 0.020), 0.006), Mat::TeamBright);

            for s in [-1.0f32, 1.0] {
                h = h.u(sd_taper_cap(p, V3(-0.20, s * 0.32, tz + 0.02), V3(0.58, s * 0.24, tz - 0.04), 0.070, 0.016), Mat::HullLight);
                h = h.u(sd_taper_cap(p, V3(-0.24, s * 0.28, tz + 0.10), V3(-0.66, s * 0.44, tz + 0.26), 0.048, 0.010), Mat::FactionTrim);
                h = h.u(sd_box(p, V3(-0.04, s * 0.35, tz + 0.04), V3(0.36, 0.050, 0.068), 0.008), Mat::TeamBright);
            }
            // Triple glowing magenta predator eyes
            h = h.u(sd_sphere(p, V3(0.62, 0.0, tz + 0.00), 0.052), Mat::FactionGlow);
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_sphere(p, V3(0.54, s * 0.12, tz - 0.01), 0.036), Mat::FactionGlow);
            }

            // ICONIC EXTRA-LONG OVERSIZED DORSAL NEEDLE RAILGUN BARREL!
            if box_bound(p, V3(0.80, 0.0, tz + 0.18), V3(1.04, 0.22, 0.22)) < h.d {
                // Heavy armored dorsal breech housing
                h = h.u(sd_box(p, V3(0.06, 0.0, tz + 0.23), V3(0.44, 0.125, 0.105), 0.014), Mat::ArmorTrim);
                // Massive extra-long double-rail needle accelerator jutting far past front!
                h = h.u(sd_cyl_x(p, V3(0.98, 0.0, tz + 0.24), 0.044, 0.72), Mat::WeaponMetal);
                h = h.u(sd_box(p, V3(1.02, 0.0, tz + 0.300), V3(0.64, 0.026, 0.024), 0.004), Mat::FactionGlow);
                h = h.u(sd_box(p, V3(1.02, 0.0, tz + 0.180), V3(0.62, 0.026, 0.024), 0.004), Mat::FactionTrim);
                // Magnetic accelerator fin rings along the needle barrel!
                for rx in [0.72f32, 1.04, 1.38] {
                    h = h.u(sd_box(p, V3(rx, 0.0, tz + 0.24), V3(0.046, 0.105, 0.105), 0.008), Mat::TitaniumBright);
                }
                h = h.u(sd_taper_cap(p, V3(1.64, 0.0, tz + 0.24), V3(1.80, 0.0, tz + 0.24), 0.050, 0.016), Mat::FactionGlow);
            }

            // Rear recoil counterweight tail
            h = h.u(sd_wedge(p, V3(-0.56, 0.0, tz + 0.06), V3(0.28, 0.22, 0.14), 0.04, 0.18, 0.10, 0.020), Mat::HullDark);
            h = h.u(sd_box(p, V3(-0.76, 0.0, tz + 0.06), V3(0.036, 0.12, 0.055), 0.006), Mat::FactionGlow);
        }
    }
    h
}

// ============================================================================
// 2. COMMAND & LOGISTICS VEHICLES: CMD_MAST (9), LOG_TRUCK (10), LOG_CRANE (11)
// ============================================================================

/// CHASSIS_CMD_MAST (9, Vehicle): Ferrum Foreman Command Track / Chimera Wraith Stealth Command Bike!
/// Unmistakable tall twin whip-antennas + elevated glowing command halo/dish mast!
fn sdf_cmd_mast_veh(p: V3, faction: u8, unit_id: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let is_chim = faction == FAC_CHIMERA;
    let is_aeg_cmdl = unit_id == UID_AEG_CMDL;

    if is_aeg_cmdl {
        // [92] CMDL (JUSTICAR RECON CV): Fast sleek 6x6 wheeled NATO armored command scout w/ compact RWS autocannon!
        let hz = 0.20;
        for s in [-1.0f32, 1.0] {
            for ax in [-0.56f32, 0.0, 0.56] {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.18, 0.082), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.45, 0.18), 0.090, 0.058), Mat::HullLight);
            }
            h = h.u(sd_box(p, V3(0.0, s * 0.40, hz + 0.30), V3(0.62, 0.038, 0.044), 0.006), Mat::TeamMain);
            h = h.u(sd_box(p, V3(0.86, s * 0.28, hz + 0.15), V3(0.04, 0.06, 0.036), 0.006), Mat::GlowHeadlight);
        }
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.19), V3(0.90, 0.40, 0.18), 0.32, 0.10, 0.08, 0.022), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(-0.08, 0.0, hz + 0.37), V3(0.54, 0.30, 0.05), 0.12, 0.06, 0.05, 0.012), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.66, 0.0, hz + 0.24), V3(0.06, 0.24, 0.048), 0.006), Mat::GlowCyan);
        // Forward compact recon autocannon turret!
        h = h.u(sd_box(p, V3(0.24, 0.0, hz + 0.46), V3(0.16, 0.14, 0.08), 0.012), Mat::HullLight);
        h = h.u(sd_cyl_x(p, V3(0.62, 0.0, hz + 0.47), 0.028, 0.32), Mat::WeaponMetal);
    } else if is_chim {
        // WRAITH STEALTH COMMAND BIKE: Sleek ultra-low cyberpunk recon trike with twin forward outrigger forks!
        let hz = 0.20;
        // Sleek swept bike body + glowing visor fairing
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.16), V3(0.76, 0.24, 0.16), 0.30, 0.22, 0.08, 0.024), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.14, 0.0, hz + 0.28), V3(0.32, 0.16, 0.065), 0.14, 0.08, 0.05, 0.012), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.46, 0.0, hz + 0.22), V3(0.08, 0.14, 0.036), 0.008), Mat::FactionGlow);
        // Wide outrigger front dual wheels + chunky rear drive wheel
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(0.12, s * 0.16, hz + 0.08), V3(0.56, s * 0.42, hz + 0.02), 0.055, 0.038), Mat::FactionTrim);
            h = h.u(sd_cyl_y(p, V3(0.56, s * 0.44, 0.18), 0.18, 0.072), Mat::RubberDark);
            h = h.u(sd_cyl_y(p, V3(0.56, s * 0.46, 0.18), 0.092, 0.058), Mat::HullLight);
            h = h.u(sd_box(p, V3(0.06, s * 0.24, hz + 0.20), V3(0.32, 0.035, 0.055), 0.006), Mat::TeamMain);
        }
        h = h.u(sd_cyl_y(p, V3(-0.56, 0.0, 0.20), 0.20, 0.125), Mat::RubberDark);
        h = h.u(sd_cyl_y(p, V3(-0.56, 0.0, 0.20), 0.105, 0.135), Mat::ArmorTrim);
    } else {
        // FOREMAN COMMAND TRACK (Ferrum): Heavy armored tracked command carrier!
        let hz = 0.22;
        h = add_tracks(h, p, 0.88, 0.45, 0.20, faction);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.22), V3(0.90, 0.42, 0.22), 0.26, 0.08, 0.08, 0.024), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(-0.08, 0.0, hz + 0.43), V3(0.58, 0.34, 0.05), 0.08, 0.04, 0.04, 0.012), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.62, 0.0, hz + 0.28), V3(0.07, 0.24, 0.048), 0.008), Mat::FactionGlow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.04, s * 0.40, hz + 0.34), V3(0.62, 0.042, 0.048), 0.008), Mat::TeamMain);
            h = h.u(sd_box(p, V3(0.86, s * 0.28, hz + 0.16), V3(0.04, 0.06, 0.038), 0.006), Mat::GlowHeadlight);
        }
        h = add_faction_vehicle_trim(h, p, -0.88, 0.40, hz + 0.38, faction);
    }

    // MANDATORY CV SILHOUETTE: Tall twin whip antennas + elevated pulsing GOLDEN command star/halo mast!
    let mz = if is_chim { 0.46 } else { 0.66 };
    if box_bound(p, V3(-0.22, 0.0, mz + 0.44), V3(0.38, 0.44, 0.56)) < h.d {
        let beacon_mat = if anim.is_multiple_of(2) { Mat::GlowGold } else { Mat::TeamGlow };
        // Central elevated command mast + glowing command ring-halo + core star orb
        h = h.u(sd_cyl_z(p, V3(-0.18, 0.0, mz + 0.30), 0.044, 0.32), Mat::ChromePiston);
        h = h.u(sd_torus_z(p, V3(-0.18, 0.0, mz + 0.62), 0.22, 0.036), Mat::GlowGold);
        h = h.u(sd_sphere(p, V3(-0.18, 0.0, mz + 0.62), 0.085), beacon_mat);
        // Crossed command star bars inside the halo
        h = h.u(sd_box(p, V3(-0.18, 0.0, mz + 0.62), V3(0.22, 0.022, 0.022), 0.004), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(-0.18, 0.0, mz + 0.62), V3(0.022, 0.22, 0.022), 0.004), Mat::TitaniumBright);
        // Twin tall splayed whip-antennas flanking the rear!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_capsule(p, V3(-0.42, s * 0.24, mz), V3(-0.54, s * 0.32, mz + 0.82), 0.016), Mat::ChromePiston);
            h = h.u(sd_sphere(p, V3(-0.54, s * 0.32, mz + 0.84), 0.036), Mat::GlowGold);
        }
    }
    h
}

/// CHASSIS_LOG_TRUCK (10): Flatbed cargo crates & bulbous fuel drums, ZERO gun barrel!
fn sdf_log_truck(p: V3, faction: u8, anim: u8) -> Hit {
    let mut h = Hit::far();

    if faction == FAC_CHIMERA {
        // SIPHON STEALTH SUPPLY SKIFF: Low sleek amphibious hover-flatbed w/ glowing violet cargo pods!
        let hz = 0.16;
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.06), V3(0.92, 0.48, 0.10), 0.18, 0.14, 0.08, 0.030), Mat::RubberDark);
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.18), V3(0.84, 0.40, 0.10), 0.22, 0.12, 0.08, 0.020), Mat::HullMid);
        // Forward low cab dome
        h = h.u(sd_wedge(p, V3(0.50, 0.0, hz + 0.34), V3(0.28, 0.26, 0.14), 0.14, 0.06, 0.06, 0.018), Mat::HullLight);
        h = h.u(sd_box(p, V3(0.68, 0.0, hz + 0.35), V3(0.055, 0.20, 0.048), 0.008), Mat::FactionGlow);
        // Twin glowing hover-cargo canisters + stacked stealth crates on open rear deck!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_cyl_x(p, V3(-0.18, s * 0.18, hz + 0.36), 0.125, 0.34), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::FactionTrim });
            for bx in [-0.36f32, -0.18, 0.00] {
                h = h.u(sd_cyl_x(p, V3(bx, s * 0.18, hz + 0.36), 0.140, 0.022), Mat::ArmorTrim);
            }
            h = h.u(sd_box(p, V3(-0.08, s * 0.40, hz + 0.20), V3(0.56, 0.032, 0.042), 0.006), Mat::TeamMain);
            // Hover rear thruster glow
            h = h.u(sd_box(p, V3(-0.84, s * 0.24, hz + 0.16), V3(0.045, 0.11, 0.065), 0.008), Mat::FactionGlow);
        }
        h = h.u(sd_box(p, V3(-0.62, 0.0, hz + 0.38), V3(0.16, 0.26, 0.14), 0.012), Mat::TeamBright);
        return h;
    }

    // AEGIS Mule-6 (6x6) & FERRUM Hopper Bulk Crawler (Tracked heavy cargo carrier!)
    h = h.u(sd_box(p, V3(0.0, 0.0, 0.25), V3(0.84, 0.34, 0.08), 0.018), Mat::ArmorTrim);
    if faction == FAC_FERRUM {
        h = add_tracks(h, p, 0.86, 0.42, 0.18, faction);
    } else {
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_cyl_x(p, V3(0.16, s * 0.34, 0.22), 0.078, 0.15), Mat::RustOxide);
            if box_bound(p, V3(-0.02, s * 0.40, 0.20), V3(0.74, 0.16, 0.23)) < h.d {
                for ax in [-0.54f32, -0.10, 0.50] {
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.385, 0.18), 0.18, 0.084), Mat::RubberDark);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.415, 0.18), 0.095, 0.064), Mat::HullLight);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.440, 0.18), 0.042, 0.045), Mat::ArmorTrim);
                    h = h.u(sd_box(p, V3(ax, s * 0.40, 0.38), V3(0.17, 0.065, 0.024), 0.008), Mat::HullDark);
                }
            }
        }
    }

    // Forward armored cab + roof beacon
    if box_bound(p, V3(0.52, 0.0, 0.54), V3(0.42, 0.44, 0.42)) < h.d {
        h = h.u(sd_wedge(p, V3(0.50, 0.0, 0.54), V3(0.32, 0.37, 0.24), 0.12, 0.04, 0.05, 0.022), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.73, 0.0, 0.57), V3(0.048, 0.29, 0.09), 0.008), Mat::FactionGlow);
        h = h.u(sd_box(p, V3(0.77, 0.0, 0.57), V3(0.020, 0.024, 0.10), 0.004), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(0.48, 0.0, 0.77), V3(0.20, 0.28, 0.032), 0.008), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.52, 0.0, 0.82), V3(0.05, 0.18, 0.036), 0.008), if anim.is_multiple_of(2) { Mat::GlowHeadlight } else { Mat::HazardYellow });
        h = h.u(sd_box(p, V3(0.84, 0.0, 0.26), V3(0.065, 0.40, 0.078), 0.01), Mat::HazardYellow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.82, s * 0.30, 0.40), V3(0.036, 0.060, 0.044), 0.006), Mat::GlowHeadlight);
            h = h.u(sd_cyl_z(p, V3(0.18, s * 0.35, 0.68), 0.034, 0.25), if faction == FAC_FERRUM { Mat::RustOxide } else { Mat::ChromePiston });
        }
    }

    // Flatbed deck loaded with twin pressurized glowing cylinders + military supply crates!
    if box_bound(p, V3(-0.32, 0.0, 0.54), V3(0.58, 0.45, 0.28)) < h.d {
        h = h.u(sd_box(p, V3(-0.30, 0.0, 0.36), V3(0.54, 0.38, 0.05), 0.012), Mat::HullLight);
        let stripe = if (fast_floor((p.0 + p.2 * 0.8) * 14.0) & 1) == 0 { Mat::HazardYellow } else { Mat::RubberDark };
        let tank_mat = if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::TeamBright };
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.30, s * 0.39, 0.38), V3(0.52, 0.024, 0.056), 0.006), stripe);
            h = h.u(sd_cyl_x(p, V3(-0.08, s * 0.175, 0.56), 0.122, 0.22), tank_mat);
            h = h.u(sd_sphere(p, V3(0.14, s * 0.175, 0.56), 0.110), Mat::TitaniumBright);
            h = h.u(sd_sphere(p, V3(-0.30, s * 0.175, 0.56), 0.110), Mat::TitaniumBright);
            for bx in [-0.22f32, -0.08, 0.06] {
                h = h.u(sd_cyl_x(p, V3(bx, s * 0.175, 0.56), 0.138, 0.024), Mat::ArmorTrim);
            }
        }
        h = h.u(sd_box(p, V3(-0.56, 0.14, 0.51), V3(0.16, 0.15, 0.13), 0.012), Mat::CamoOlive);
        h = h.u(sd_box(p, V3(-0.56, -0.14, 0.51), V3(0.16, 0.15, 0.13), 0.012), Mat::CamoOlive);
        h = h.u(sd_box(p, V3(-0.56, 0.0, 0.67), V3(0.12, 0.17, 0.065), 0.01), Mat::TeamMain);
        h = h.u(sd_capsule(p, V3(-0.78, -0.24, 0.38), V3(-0.78, -0.24, 0.72), 0.040), Mat::HazardYellow);
        h = h.u(sd_capsule(p, V3(-0.78, -0.24, 0.72), V3(-0.78, 0.24, 0.68), 0.032), Mat::HazardYellow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.84, s * 0.28, 0.34), V3(0.028, 0.058, 0.036), 0.005), Mat::GlowOrange);
        }
    }
    h
}

/// CHASSIS_LOG_CRANE (11):
///   - [12]/[34]: Heavy Depot Hauler / Reclaimer Salvage Crane Boom
///   - [107] FFOB (FERRUM Smelter Bulk-Depot): Massive twin armored tracked munition bunker silos!
///   - [123] HIVE (CHIMERA Cocoon Stealth-FOB): Ribbed obsidian amphibious bio-supply chrysalis!
fn sdf_log_crane(p: V3, faction: u8, unit_id: u8, anim: u8) -> Hit {
    let mut h = Hit::far();

    if unit_id == UID_FER_FFOB {
        // ---- [107] FFOB: Massive Tracked Twin-Silo Armored Foundry Munition Bunker! ----
        h = add_tracks(h, p, 1.04, 0.52, 0.22, faction);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, 0.34), V3(1.04, 0.48, 0.16), 0.20, 0.08, 0.06, 0.022), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.76, 0.0, 0.56), V3(0.26, 0.42, 0.18), 0.12, 0.04, 0.04, 0.016), Mat::HullLight);
        h = h.u(sd_box(p, V3(0.96, 0.0, 0.58), V3(0.045, 0.28, 0.065), 0.006), Mat::FactionGlow);
        h = h.u(sd_box(p, V3(1.06, 0.0, 0.24), V3(0.075, 0.52, 0.095), 0.010), Mat::HazardYellow);
        // Massive twin ribbed armored vertical/horizontal ammo bunker silos!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_cyl_x(p, V3(-0.28, s * 0.28, 0.72), 0.25, 0.62), Mat::RustOxide);
            h = h.u(sd_sphere(p, V3(0.34, s * 0.28, 0.72), 0.24), Mat::HazardYellow);
            h = h.u(sd_sphere(p, V3(-0.90, s * 0.28, 0.72), 0.24), Mat::ArmorTrim);
            for bx in [-0.66f32, -0.28, 0.10] {
                h = h.u(sd_cyl_x(p, V3(bx, s * 0.28, 0.72), 0.272, 0.036), Mat::ArmorTrim);
            }
            h = h.u(sd_box(p, V3(-0.28, s * 0.50, 0.48), V3(0.56, 0.042, 0.078), 0.008), Mat::TeamMain);
        }
        // Overhead armored depot transfer gantry arch + pulsing beacon!
        h = h.u(sd_box(p, V3(-0.28, 0.0, 1.02), V3(0.44, 0.48, 0.065), 0.012), Mat::TitaniumBright);
        h = h.u(sd_sphere(p, V3(-0.28, 0.0, 1.14), 0.078), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::GlowGold });
        return h;
    }

    if unit_id == UID_CHM_HIVE {
        // ---- [123] HIVE: Sleek Ribbed Obsidian Amphibious Bio-Supply Cocoon Carrier! ----
        let hz = 0.20;
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.04), V3(1.06, 0.58, 0.11), 0.24, 0.16, 0.10, 0.032), Mat::RubberDark);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz - 0.02), V3(0.94, 0.48, 0.030), 0.14, 0.10, 0.08, 0.010), Mat::FactionGlow);
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.22), V3(0.96, 0.48, 0.16), 0.28, 0.14, 0.10, 0.026), Mat::HullMid);
        // Giant central translucent-glowing obsidian ribbed supply chrysalis pod!
        h = h.u(sd_cyl_x(p, V3(-0.10, 0.0, hz + 0.56), 0.34, 0.62), Mat::HullDark);
        h = h.u(sd_sphere(p, V3(0.52, 0.0, hz + 0.56), 0.32), Mat::FactionGlow);
        h = h.u(sd_sphere(p, V3(-0.72, 0.0, hz + 0.56), 0.32), Mat::HullMid);
        for rx in [-0.52f32, -0.22, 0.08, 0.38] {
            h = h.u(sd_cyl_x(p, V3(rx, 0.0, hz + 0.56), 0.365, 0.038), Mat::FactionTrim);
        }
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.10, s * 0.34, hz + 0.56), V3(0.52, 0.042, 0.10), 0.008), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::GlowBioGreen });
            h = h.u(sd_box(p, V3(0.0, s * 0.49, hz + 0.24), V3(0.60, 0.042, 0.046), 0.006), Mat::TeamMain);
        }
        return h;
    }

    // Heavy extended industrial chassis (8x8 wheels for Aegis, wide heavy tracks for Ferrum!)
    h = h.u(sd_box(p, V3(0.0, 0.0, 0.26), V3(0.98, 0.38, 0.09), 0.018), Mat::ArmorTrim);
    if faction == FAC_FERRUM {
        h = add_tracks(h, p, 0.98, 0.47, 0.20, faction);
    } else {
        for s in [-1.0f32, 1.0] {
            if box_bound(p, V3(0.0, s * 0.44, 0.20), V3(0.92, 0.16, 0.22)) < h.d {
                for ax in [-0.70f32, -0.24, 0.22, 0.68] {
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.175, 0.085), Mat::RubberDark);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.45, 0.18), 0.092, 0.064), Mat::HullLight);
                }
            }
        }
    }

    // Low offset armored cab forward + bulky depot cargo block mid-ship
    h = h.u(sd_wedge(p, V3(0.68, 0.0, 0.50), V3(0.28, 0.38, 0.20), 0.10, 0.04, 0.04, 0.020), Mat::HullMid);
    h = h.u(sd_box(p, V3(0.89, 0.0, 0.54), V3(0.045, 0.28, 0.075), 0.006), Mat::FactionGlow);
    h = h.u(sd_box(p, V3(0.66, 0.0, 0.72), V3(0.16, 0.24, 0.036), 0.008), if anim.is_multiple_of(2) { Mat::GlowHeadlight } else { Mat::HazardYellow });
    h = h.u(sd_box(p, V3(0.98, 0.0, 0.24), V3(0.065, 0.44, 0.085), 0.010), Mat::HazardYellow);

    // Mid-hull armored cargo bay + Team IFF side panels
    h = h.u(sd_box(p, V3(-0.08, 0.0, 0.48), V3(0.46, 0.40, 0.18), 0.016), Mat::HullLight);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(-0.08, s * 0.41, 0.50), V3(0.38, 0.035, 0.085), 0.008), Mat::TeamMain);
    }

    // Rear crane turntable pedestal + counterweight + UNMISTAKABLE TALL ARTICULATED CRANE BOOM!
    let base = V3(-0.62, 0.0, 0.56);
    let elbow = V3(-0.14, 0.0, 1.48);
    let tip = V3(0.68, 0.0, 1.24);
    if box_bound(p, V3(0.0, 0.0, 0.98), V3(1.02, 0.46, 0.68)) < h.d {
        h = h.u(sd_cyl_z(p, V3(-0.64, 0.0, 0.46), 0.28, 0.14), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(-0.84, 0.0, 0.58), V3(0.18, 0.30, 0.14), 0.016), Mat::HullDark);
        let boom_mat = if faction == FAC_FERRUM { Mat::HazardYellow } else { Mat::TitaniumBright };
        // Heavy twin-girder primary boom rising steeply upward!
        h = h.u(sd_capsule(p, base, elbow, 0.105), boom_mat);
        h = h.u(sd_capsule(p, V3(-0.34, 0.0, 0.48), V3(-0.24, 0.0, 1.12), 0.052), Mat::ChromePiston);
        // Articulated knuckle joint + long angled forward jib arm!
        h = h.u(sd_sphere(p, elbow, 0.125), Mat::ArmorTrim);
        h = h.u(sd_capsule(p, elbow, tip, 0.082), boom_mat);
        h = h.u(sd_box(p, elbow.add(V3(0.0, 0.0, 0.12)), V3(0.062, 0.062, 0.048), 0.008), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::GlowGold });
        // Dangling cable + heavy industrial salvage claw/hook!
        let hook_c = V3(0.68, 0.0, 0.88);
        h = h.u(sd_capsule(p, tip, hook_c, 0.026), Mat::ChromePiston);
        h = h.u(sd_box(p, hook_c, V3(0.085, 0.095, 0.085), 0.014), Mat::ArmorTrim);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, hook_c.add(V3(0.0, s * 0.07, -0.04)), hook_c.add(V3(0.0, s * 0.14, -0.20)), 0.036, 0.014), Mat::FactionGlow);
        }
    }
    h = add_faction_vehicle_trim(h, p, -0.94, 0.40, 0.50, faction);
    h
}

// ============================================================================
// 3. COMBAT VEHICLES: APC (12), IFV (13), SCOUT (14), HOVER (15),
//    MBT (16), TD (17), FLAME (18), DRILL (19)
// ============================================================================

/// CHASSIS_VEH_APC (12): Boxy high-roof troop carrier wedge (8x8 Aegis / Tracked Ferrum / Faceted Obsidian Chimera Carapace!)
fn sdf_veh_apc(p: V3, faction: u8, unit_id: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20 + if anim % 2 == 1 { 0.008 } else { 0.0 };

    if unit_id == UID_CHM_CARP {
        // ---- [128] CARP (CARAPACE HEAVY-APC): Faceted Obsidian Stealth-Chitin 6x6 Armored Troop Carrier! ----
        for s in [-1.0f32, 1.0] {
            for ax in [-0.58f32, -0.02, 0.54] {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.44, 0.18), 0.185, 0.086), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.47, 0.18), 0.095, 0.062), Mat::HullLight);
            }
            // Angled overlapping chitin side armor plates + Team IFF stripe!
            h = h.u(sd_wedge(p, V3(-0.04, s * 0.46, hz + 0.28), V3(0.76, 0.08, 0.16), 0.18, 0.10, 0.04, 0.014), Mat::HullLight);
            h = h.u(sd_box(p, V3(-0.06, s * 0.50, hz + 0.34), V3(0.58, 0.032, 0.044), 0.006), Mat::TeamMain);
            h = h.u(sd_taper_cap(p, V3(-0.48, s * 0.34, hz + 0.48), V3(-0.96, s * 0.44, hz + 0.66), 0.048, 0.012), Mat::FactionTrim);
        }
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.22), V3(1.02, 0.44, 0.24), 0.40, 0.16, 0.12, 0.024), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(-0.10, 0.0, hz + 0.44), V3(0.64, 0.30, 0.06), 0.16, 0.08, 0.06, 0.012), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.74, 0.0, hz + 0.24), V3(0.06, 0.26, 0.045), 0.006), Mat::FactionGlow);
        // Low stealth twin-barrel roof autocannon pod!
        h = h.u(sd_wedge(p, V3(0.20, 0.0, hz + 0.54), V3(0.20, 0.14, 0.08), 0.06, 0.04, 0.04, 0.012), Mat::HullLight);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_cyl_x(p, V3(0.56, s * 0.055, hz + 0.55), 0.022, 0.26), Mat::WeaponMetal);
        }
        return h;
    }

    let mut hull = Hit::far();
    hull = hull.u(
        sd_wedge(p, V3(-0.02, 0.0, hz + 0.21), V3(1.02, 0.46, 0.23), 0.34, 0.05, 0.09, 0.024),
        Mat::HullMid,
    );
    if faction != FAC_FERRUM && p.2 < 0.40 && p.1.abs() > 0.24 {
        for ax in [-0.70f32, -0.24, 0.22, 0.68] {
            for s in [-1.0f32, 1.0] {
                hull = hull.sub_d(sd_cyl_y(p, V3(ax, s * 0.425, 0.165), 0.192, 0.145));
            }
        }
    }
    h = h.u(hull.d, hull.m);

    h = h.u(sd_box(p, V3(0.0, 0.0, hz + 0.02), V3(0.84, 0.30, 0.06), 0.015), Mat::ArmorTrim);
    h = h.u(sd_wedge(p, V3(0.95, 0.0, hz + 0.07), V3(0.11, 0.40, 0.065), 0.05, 0.02, 0.04, 0.010), Mat::ArmorTrim);

    if faction == FAC_FERRUM {
        h = add_tracks(h, p, 0.94, 0.45, 0.18, faction);
    } else {
        let hub_mat = if anim.is_multiple_of(2) { Mat::ArmorTrim } else { Mat::ChromePiston };
        for s in [-1.0f32, 1.0] {
            if box_bound(p, V3(-0.01, s * 0.42, 0.19), V3(0.88, 0.15, 0.21)) < h.d {
                for ax in [-0.70f32, -0.24, 0.22, 0.68] {
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.410, 0.165), 0.165, 0.082), Mat::RubberDark);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.440, 0.165), 0.088, 0.060), Mat::HullLight);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.466, 0.165), 0.042, 0.042), hub_mat);
                    h = h.u(sd_box(p, V3(ax, s * 0.458, 0.355), V3(0.155, 0.044, 0.020), 0.007), Mat::ArmorTrim);
                }
            }
        }
    }

    if box_bound(p, V3(0.76, 0.0, hz + 0.26), V3(0.28, 0.42, 0.18)) < h.d {
        h = h.u(sd_wedge(p, V3(0.67, 0.16, hz + 0.35), V3(0.14, 0.13, 0.065), 0.06, 0.02, 0.02, 0.010), Mat::HullLight);
        h = h.u(sd_box(p, V3(0.75, 0.16, hz + 0.35), V3(0.045, 0.095, 0.028), 0.005), Mat::FactionGlow);
        h = h.u(sd_wedge(p, V3(0.66, -0.15, hz + 0.32), V3(0.17, 0.13, 0.032), 0.05, 0.02, 0.01, 0.006), Mat::ArmorTrim);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.95, s * 0.31, hz + 0.145), V3(0.046, 0.068, 0.038), 0.007), Mat::GlowHeadlight);
        }
    }

    h = h.u(sd_wedge(p, V3(-0.18, 0.0, hz + 0.445), V3(0.74, 0.34, 0.036), 0.08, 0.03, 0.03, 0.010), Mat::TitaniumBright);
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(-0.18, s * 0.42, hz + 0.36), V3(0.78, 0.14, 0.16)) < h.d {
            h = h.u(sd_box(p, V3(-0.14, s * 0.382, hz + 0.39), V3(0.72, 0.038, 0.036), 0.006), Mat::TeamMain);
            h = h.u(sd_box(p, V3(-0.18, s * 0.352, hz + 0.468), V3(0.62, 0.022, 0.016), 0.004), Mat::TeamBright);
            h = h.u(sd_box(p, V3(-0.20, s * 0.442, hz + 0.295), V3(0.62, 0.034, 0.068), 0.009), Mat::HullLight);
            for vx in [-0.56f32, -0.22, 0.12] {
                h = h.u(sd_box(p, V3(vx, s * 0.468, hz + 0.305), V3(0.082, 0.020, 0.034), 0.005), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(vx, s * 0.482, hz + 0.305), V3(0.056, 0.010, 0.014), 0.003), Mat::FactionGlow);
            }
            h = h.u(sd_box(p, V3(-0.78, s * 0.425, hz + 0.33), V3(0.11, 0.042, 0.052), 0.008), Mat::CamoOlive);
        }
    }

    if box_bound(p, V3(-0.48, 0.0, hz + 0.50), V3(0.32, 0.28, 0.06)) < h.d {
        for hx in [-0.64f32, -0.32] {
            h = h.u(sd_box(p, V3(hx, 0.0, hz + 0.485), V3(0.135, 0.24, 0.024), 0.008), Mat::ArmorTrim);
            h = h.u(sd_box(p, V3(hx, 0.0, hz + 0.502), V3(0.112, 0.21, 0.016), 0.006), Mat::HullLight);
        }
        h = h.u(sd_box(p, V3(-0.48, 0.0, hz + 0.488), V3(0.024, 0.22, 0.016), 0.004), Mat::TeamBright);
    }

    if box_bound(p, V3(-1.00, 0.0, hz + 0.24), V3(0.12, 0.46, 0.26)) < h.d {
        h = h.u(sd_box(p, V3(-1.00, 0.0, hz + 0.20), V3(0.056, 0.34, 0.195), 0.010), Mat::HullDark);
        let chev_mat = if (fast_floor(p.1.abs() * 14.0 + p.2 * 12.0) & 1) == 0 {
            Mat::HazardYellow
        } else {
            Mat::ArmorTrim
        };
        h = h.u(sd_box(p, V3(-1.058, 0.0, hz + 0.080), V3(0.024, 0.31, 0.048), 0.005), chev_mat);
        h = h.u(sd_box(p, V3(-1.055, 0.0, hz + 0.362), V3(0.024, 0.31, 0.038), 0.005), chev_mat);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_capsule(p, V3(-1.045, s * 0.355, hz + 0.05), V3(-1.045, s * 0.355, hz + 0.37), 0.025), Mat::ChromePiston);
            h = h.u(sd_box(p, V3(-1.050, s * 0.382, hz + 0.24), V3(0.032, 0.048, 0.054), 0.006), Mat::GlowOrange);
        }
    }

    // Compact low-profile rooftop RWS MG cupola (clearly NOT an IFV cannon turret!)
    let rws_x = 0.24f32;
    let rws_y = -0.02f32;
    let rws_z = hz + 0.50;
    if box_bound(p, V3(rws_x + 0.22, rws_y, rws_z + 0.08), V3(0.40, 0.22, 0.14)) < h.d {
        h = h.u(sd_cyl_z(p, V3(rws_x, rws_y, rws_z), 0.135, 0.046), Mat::ArmorTrim);
        h = h.u(sd_wedge(p, V3(rws_x - 0.01, rws_y, rws_z + 0.09), V3(0.145, 0.105, 0.066), 0.04, 0.03, 0.02, 0.012), Mat::HullLight);
        h = h.u(sd_box(p, V3(rws_x + 0.115, rws_y + 0.115, rws_z + 0.095), V3(0.020, 0.030, 0.028), 0.004), Mat::FactionGlow);
        h = h.u(sd_cyl_x(p, V3(rws_x + 0.34, rws_y, rws_z + 0.095), 0.021, 0.22), Mat::WeaponMetal);
    }

    if box_bound(p, V3(-0.82, 0.0, hz + 0.68), V3(0.12, 0.38, 0.28)) < h.d {
        h = h.u(sd_capsule(p, V3(-0.80, 0.28, hz + 0.45), V3(-0.84, 0.30, hz + 0.88), 0.015), Mat::ChromePiston);
        h = h.u(sd_box(p, V3(-0.84, 0.30, hz + 0.90), V3(0.036, 0.036, 0.040), 0.006), Mat::TeamGlow);
    }
    h = add_faction_vehicle_trim(h, p, -0.96, 0.42, hz + 0.44, faction);
    h
}

/// CHASSIS_VEH_IFV (13): Hull (6x6 Razorback [6], Tracked ERA Striker [98] for AEGIS, Tracked Boar-2 [43] for FERRUM!)
fn sdf_ifv_hull(p: V3, faction: u8, unit_id: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.22 + if anim % 2 == 1 { 0.008 } else { 0.0 };
    let is_strk = unit_id == UID_AEG_STRK;

    if is_strk {
        // ---- [98] STRK (STRIKER ASSAULT-IFV): Heavy Tracked Urban ERA Assault IFV w/ Dozer Bumper & Thick Side ERA Blocks! ----
        h = add_tracks(h, p, 0.96, 0.50, 0.20, faction);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.18), V3(0.98, 0.48, 0.22), 0.28, 0.08, 0.06, 0.024), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.98, 0.0, hz + 0.06), V3(0.085, 0.52, 0.10), 0.012), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.74, 0.0, hz + 0.28), V3(0.06, 0.30, 0.052), 0.006), Mat::GlowCyan);
        for s in [-1.0f32, 1.0] {
            for k in 0..5 {
                let sx = -0.58 + (k as f32) * 0.28;
                h = h.u(sd_box(p, V3(sx, s * 0.60, hz + 0.16), V3(0.115, 0.062, 0.115), 0.010), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(sx, s * 0.638, hz + 0.16), V3(0.088, 0.024, 0.078), 0.006), Mat::TitaniumBright);
            }
            h = h.u(sd_box(p, V3(-0.04, s * 0.48, hz + 0.36), V3(0.66, 0.046, 0.044), 0.006), Mat::TeamMain);
        }
        return h;
    }

    let mut hull = Hit::far();
    hull = hull.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.17), V3(0.94, 0.45, 0.21), 0.30, 0.10, 0.10, 0.026), Mat::HullMid);
    if faction != FAC_FERRUM && p.2 < 0.44 && p.1.abs() > 0.22 {
        for ax in [-0.54f32, -0.02, 0.50] {
            for s in [-1.0f32, 1.0] {
                hull = hull.sub_d(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.215, 0.15));
            }
        }
    }
    h = h.u(hull.d, hull.m);
    h = h.u(sd_box(p, V3(0.0, 0.0, hz + 0.02), V3(0.78, 0.30, 0.06), 0.016), Mat::ArmorTrim);
    h = h.u(sd_wedge(p, V3(0.86, 0.0, hz + 0.08), V3(0.12, 0.38, 0.07), 0.06, 0.02, 0.04, 0.012), Mat::ArmorTrim);

    if faction == FAC_FERRUM {
        h = add_tracks(h, p, 0.88, 0.44, 0.18, faction);
    } else {
        for s in [-1.0f32, 1.0] {
            if box_bound(p, V3(-0.02, s * 0.42, 0.20), V3(0.74, 0.16, 0.23)) < h.d {
                for ax in [-0.54f32, -0.02, 0.50] {
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.405, 0.18), 0.185, 0.088), Mat::RubberDark);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.438, 0.18), 0.102, 0.066), Mat::HullLight);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.464, 0.18), 0.048, 0.048), Mat::ArmorTrim);
                    h = h.u(sd_box(p, V3(ax, s * 0.455, 0.385), V3(0.175, 0.048, 0.022), 0.008), Mat::ArmorTrim);
                }
            }
        }
    }

    h = h.u(sd_wedge(p, V3(-0.08, 0.0, hz + 0.37), V3(0.56, 0.34, 0.035), 0.08, 0.04, 0.04, 0.01), Mat::TitaniumBright);
    if box_bound(p, V3(0.74, 0.0, hz + 0.22), V3(0.24, 0.42, 0.16)) < h.d {
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.60, s * 0.15, hz + 0.29), V3(0.095, 0.105, 0.042), 0.008), Mat::ArmorTrim);
            h = h.u(sd_box(p, V3(0.64, s * 0.15, hz + 0.29), V3(0.055, 0.082, 0.024), 0.005), Mat::FactionGlow);
            h = h.u(sd_box(p, V3(0.89, s * 0.31, hz + 0.14), V3(0.048, 0.072, 0.042), 0.008), Mat::GlowHeadlight);
        }
    }

    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(-0.06, s * 0.42, hz + 0.29), V3(0.66, 0.12, 0.14)) < h.d {
            for k in 0..5 {
                let sx = -0.52 + (k as f32) * 0.23;
                h = h.u(sd_box(p, V3(sx, s * 0.445, hz + 0.245), V3(0.092, 0.044, 0.076), 0.009), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(sx, s * 0.464, hz + 0.245), V3(0.072, 0.020, 0.052), 0.005), Mat::HullLight);
            }
            h = h.u(sd_box(p, V3(-0.04, s * 0.365, hz + 0.35), V3(0.60, 0.042, 0.032), 0.006), Mat::TeamMain);
        }
    }

    if box_bound(p, V3(-0.80, 0.0, hz + 0.44), V3(0.18, 0.42, 0.46)) < h.d {
        h = h.u(sd_box(p, V3(-0.88, 0.0, hz + 0.17), V3(0.055, 0.32, 0.155), 0.012), Mat::HullDark);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.90, s * 0.33, hz + 0.19), V3(0.032, 0.058, 0.056), 0.006), Mat::GlowOrange);
        }
        h = h.u(sd_capsule(p, V3(-0.68, 0.26, hz + 0.36), V3(-0.68, 0.26, hz + 0.78), 0.018), Mat::ChromePiston);
        h = h.u(sd_box(p, V3(-0.68, 0.26, hz + 0.82), V3(0.045, 0.045, 0.052), 0.008), Mat::TeamGlow);
    }
    h = add_faction_vehicle_trim(h, p, -0.88, 0.40, hz + 0.38, faction);
    h
}

/// CHASSIS_VEH_IFV (13): Turret
///   - [6]/[43]: Offset autocannon + side ATGM box
///   - [98] STRK: Wide armored twin-40mm CTA turret + roof thermal commander sight (ZERO side ATGM pod!)
fn sdf_ifv_turret(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.67;

    if unit_id == UID_AEG_STRK {
        h = h.u(sd_wedge(p, V3(-0.06, 0.0, tz + 0.02), V3(0.48, 0.38, 0.16), 0.16, 0.10, 0.08, 0.022), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.08, 0.0, tz + 0.18), V3(0.28, 0.26, 0.032), 0.008), Mat::TeamBright);
        // Elevated cyan CITV panoramic sight mast!
        h = h.u(sd_cyl_z(p, V3(-0.22, -0.16, tz + 0.28), 0.095, 0.12), Mat::TitaniumBright);
        h = h.u(sd_sphere(p, V3(-0.16, -0.16, tz + 0.38), 0.068), Mat::GlowCyan);
        // Twin parallel heavy 40mm CTA autocannons centered!
        h = h.u(sd_box(p, V3(0.34, 0.0, tz + 0.02), V3(0.16, 0.18, 0.11), 0.014), Mat::ArmorTrim);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_cyl_x(p, V3(0.76, s * 0.075, tz + 0.02), 0.036, 0.42), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(p, V3(1.18, s * 0.075, tz + 0.02), 0.050, 0.048), Mat::ChromePiston);
            h = h.u(sd_box(p, V3(-0.12, s * 0.38, tz + 0.04), V3(0.30, 0.046, 0.080), 0.008), Mat::TeamMain);
        }
        return h;
    }

    h = h.u(sd_wedge(p, V3(-0.08, 0.0, tz), V3(0.42, 0.30, 0.145), 0.14, 0.10, 0.09, 0.020), Mat::HullLight);
    h = h.u(sd_wedge(p, V3(-0.10, 0.0, tz + 0.12), V3(0.26, 0.20, 0.045), 0.06, 0.06, 0.04, 0.010), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.16), V3(0.18, 0.16, 0.018), 0.006), Mat::TeamBright);

    h = h.u(sd_cyl_z(p, V3(-0.18, -0.09, tz + 0.18), 0.092, 0.032), Mat::ArmorTrim);
    h = h.u(sd_capsule(p, V3(-0.36, -0.18, tz + 0.14), V3(-0.40, -0.20, tz + 0.56), 0.012), Mat::ChromePiston);

    // Offset autocannon (slightly right of center for unmistakable asymmetric IFV silhouette!)
    let gy = 0.06f32;
    h = h.u(sd_wedge(p, V3(0.28, gy, tz + 0.01), V3(0.13, 0.095, 0.088), 0.04, 0.02, 0.02, 0.014), Mat::ArmorTrim);
    h = h.u(sd_cyl_x(p, V3(0.48, gy, tz + 0.01), 0.046, 0.16), Mat::HullMid);
    h = h.u(sd_cyl_x(p, V3(0.76, gy, tz + 0.01), 0.030, 0.38), Mat::WeaponMetal);
    h = h.u(sd_cyl_x(p, V3(1.13, gy, tz + 0.01), 0.044, 0.046), Mat::CopperMuzzle);

    // Prominent side-mounted twin ATGM missile launcher pod!
    h = h.u(sd_box(p, V3(0.04, -0.36, tz + 0.05), V3(0.24, 0.090, 0.105), 0.012), if faction == FAC_FERRUM { Mat::FactionTrim } else { Mat::HullMid });
    h = h.u(sd_cyl_x(p, V3(0.27, -0.36, tz + 0.090), 0.036, 0.035), Mat::GlowOrange);
    h = h.u(sd_cyl_x(p, V3(0.27, -0.36, tz + 0.010), 0.036, 0.035), Mat::GlowOrange);
    h = h.u(sd_box(p, V3(0.08, 0.21, tz + 0.16), V3(0.08, 0.07, 0.075), 0.01), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(0.155, 0.21, tz + 0.16), V3(0.022, 0.045, 0.042), 0.004), Mat::FactionGlow);
    h
}

/// CHASSIS_VEH_SCOUT (14):
///   - [17]/[47]/[73]: Compact scout buggy + tall recon GSR mast
///   - [99]  DRGN (AEGIS Dragoon Recon-Tank): Low 6x6 wheeled cavalry tank w/ central 90mm turret (NO tall mast!)
///   - [129] LYNX (CHIMERA Lynx Stealth-Cav): Sleek low obsidian stealth-wedge recon tank w/ long central 90mm needle!
fn sdf_veh_scout(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.18;

    if unit_id == UID_AEG_DRGN {
        // ---- [99] DRGN: 6x6 Armored Wheeled Recon-Tank w/ Sleek Sloped 90mm Cannon Turret! ----
        for s in [-1.0f32, 1.0] {
            for ax in [-0.56f32, 0.0, 0.56] {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.185, 0.086), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.45, 0.18), 0.095, 0.062), Mat::HullLight);
            }
            h = h.u(sd_box(p, V3(0.0, s * 0.40, hz + 0.24), V3(0.64, 0.040, 0.042), 0.006), Mat::TeamMain);
        }
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.16), V3(0.92, 0.40, 0.16), 0.34, 0.12, 0.08, 0.022), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.84, 0.0, hz + 0.18), V3(0.045, 0.24, 0.040), 0.006), Mat::GlowCyan);
        // Low angular recon-tank turret + long 90mm cannon!
        let tz = hz + 0.42;
        h = h.u(sd_wedge(p, V3(-0.08, 0.0, tz), V3(0.42, 0.32, 0.13), 0.18, 0.08, 0.08, 0.018), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.13), V3(0.24, 0.18, 0.024), 0.006), Mat::TeamBright);
        h = h.u(sd_cyl_x(p, V3(0.76, 0.0, tz + 0.01), 0.036, 0.52), Mat::WeaponMetal);
        h = h.u(sd_cyl_x(p, V3(1.26, 0.0, tz + 0.01), 0.052, 0.055), Mat::CopperMuzzle);
        return h;
    }

    if unit_id == UID_CHM_LYNX {
        // ---- [129] LYNX: Sleek Stealth-Wedge Hover Recon-Tank w/ Needle Strakes & Long 90mm Rail-Needle! ----
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.04), V3(0.94, 0.52, 0.09), 0.28, 0.16, 0.10, 0.028), Mat::RubberDark);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz - 0.02), V3(0.82, 0.42, 0.028), 0.16, 0.10, 0.08, 0.010), Mat::FactionGlow);
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.18), V3(0.88, 0.42, 0.14), 0.36, 0.16, 0.10, 0.022), Mat::HullMid);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(-0.36, s * 0.40, hz + 0.18), V3(0.92, s * 0.26, hz + 0.14), 0.075, 0.018), Mat::FactionTrim);
            h = h.u(sd_box(p, V3(-0.08, s * 0.42, hz + 0.22), V3(0.46, 0.038, 0.038), 0.006), Mat::TeamMain);
        }
        let tz = hz + 0.38;
        h = h.u(sd_wedge(p, V3(-0.10, 0.0, tz), V3(0.42, 0.28, 0.11), 0.22, 0.10, 0.08, 0.016), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.14, 0.0, tz + 0.11), V3(0.22, 0.16, 0.022), 0.006), Mat::TeamBright);
        h = h.u(sd_cyl_x(p, V3(0.74, 0.0, tz + 0.01), 0.032, 0.54), Mat::WeaponMetal);
        h = h.u(sd_box(p, V3(0.80, 0.0, tz + 0.045), V3(0.40, 0.020, 0.018), 0.004), Mat::FactionGlow);
        return h;
    }

    let is_chim = faction == FAC_CHIMERA;

    // Sleek narrow nimble fast-recon body (distinctly shorter/leaner than APC/IFV!)
    h = h.u(sd_wedge(p, V3(0.04, 0.0, hz + 0.14), V3(0.76, if is_chim { 0.32 } else { 0.36 }, 0.15), 0.26, 0.14, 0.09, 0.022), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(-0.04, 0.0, hz + 0.27), V3(0.42, 0.26, 0.08), 0.14, 0.08, 0.06, 0.014), Mat::TitaniumBright);
    // Wraparound armored recon cockpit canopy visor
    h = h.u(sd_box(p, V3(0.36, 0.0, hz + 0.25), V3(0.065, 0.23, 0.050), 0.008), Mat::FactionGlow);

    // Wide protruding off-road armored buggy wheels (4x4 wide stance for Aegis/Chimera, 6x6 for Ferrum!)
    let axles: &[f32] = if faction == FAC_FERRUM { &[-0.50, 0.0, 0.50] } else { &[-0.48, 0.48] };
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(0.0, s * 0.42, 0.20), V3(0.74, 0.18, 0.22)) < h.d {
            for &ax in axles {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.40, 0.18), 0.185, 0.086), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.44, 0.18), 0.096, 0.062), Mat::HullLight);
                h = h.u(sd_box(p, V3(ax, s * 0.42, 0.37), V3(0.16, 0.055, 0.022), 0.008), Mat::ArmorTrim);
            }
            h = h.u(sd_box(p, V3(0.0, s * 0.34, hz + 0.22), V3(0.46, 0.036, 0.042), 0.006), Mat::TeamMain);
        }
    }

    // Front bullbar bumper + bright headlights
    h = h.u(sd_box(p, V3(0.76, 0.0, hz + 0.08), V3(0.055, 0.32, 0.065), 0.010), if faction == FAC_FERRUM { Mat::HazardYellow } else { Mat::ArmorTrim });
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.74, s * 0.22, hz + 0.16), V3(0.036, 0.058, 0.036), 0.006), Mat::GlowHeadlight);
    }

    // Light roof scout gun
    h = h.u(sd_box(p, V3(0.12, 0.10, hz + 0.38), V3(0.14, 0.08, 0.055), 0.010), Mat::ArmorTrim);
    h = h.u(sd_cyl_x(p, V3(0.44, 0.10, hz + 0.39), 0.024, 0.28), Mat::WeaponMetal);

    // ICONIC TALL OFFSET TELESCOPING RECON / GSR SENSOR MAST!
    if box_bound(p, V3(-0.32, -0.14, hz + 0.62), V3(0.28, 0.28, 0.42)) < h.d {
        h = h.u(sd_cyl_z(p, V3(-0.34, -0.14, hz + 0.56), 0.038, 0.28), Mat::ChromePiston);
        // Elevated rectangular GSR phased-array radar / optic sensor head!
        h = h.u(sd_box(p, V3(-0.30, -0.14, hz + 0.86), V3(0.085, 0.19, 0.10), 0.014), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(-0.22, -0.14, hz + 0.86), V3(0.028, 0.15, 0.065), 0.005), Mat::FactionGlow);
        h = h.u(sd_capsule(p, V3(-0.46, 0.22, hz + 0.32), V3(-0.52, 0.26, hz + 0.78), 0.014), Mat::ChromePiston);
    }
    h = add_faction_vehicle_trim(h, p, -0.74, 0.34, hz + 0.30, faction);
    h
}

/// CHASSIS_VEH_HOVER (15): Wide low skirted amphibious hover-tank / hover-skiff hull (ZERO wheels/tracks!)
///   - [74] SHD (Shade Hover-IFV): Longer troop-bay hover-skiff w/ high rear compartment & disembark hatch!
///   - [81] SCR (Scorpion Hover-Tank): Wide aggressive battle hover-tank w/ dramatic swept pincer front hull mandibles!
fn sdf_veh_hover_hull(p: V3, faction: u8, unit_id: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let is_chim = faction == FAC_CHIMERA;
    let hz = 0.14 + if anim % 2 == 1 { 0.018 } else { 0.0 };

    if unit_id == UID_CHM_SHD {
        // ---- [74] SHD (SHADE HOVER-IFV): Longer narrow troop-bay hover-skiff w/ rear disembark hatch! ----
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.05), V3(1.12, 0.48, 0.10), 0.18, 0.10, 0.08, 0.032), Mat::RubberDark);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz - 0.02), V3(1.00, 0.40, 0.030), 0.12, 0.08, 0.06, 0.010), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::TeamGlow });
        // Sleek tapered bow + raised boxy armored rear infantry troop cabin!
        h = h.u(sd_wedge(p, V3(0.16, 0.0, hz + 0.19), V3(0.94, 0.42, 0.13), 0.34, 0.06, 0.08, 0.022), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(-0.34, 0.0, hz + 0.34), V3(0.62, 0.39, 0.18), 0.12, 0.06, 0.06, 0.022), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.36, 0.0, hz + 0.51), V3(0.46, 0.28, 0.032), 0.008), Mat::TitaniumBright);
        // Forward recessed pilot cockpit slit
        h = h.u(sd_box(p, V3(0.76, 0.0, hz + 0.24), V3(0.065, 0.22, 0.038), 0.006), Mat::FactionGlow);
        // Rear disembark ramp hatch w/ glowing cyan/magenta drop chevrons + side troop viewports!
        h = h.u(sd_box(p, V3(-0.96, 0.0, hz + 0.30), V3(0.055, 0.30, 0.18), 0.010), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(-1.01, 0.0, hz + 0.24), V3(0.025, 0.22, 0.045), 0.005), Mat::FactionGlow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.28, s * 0.40, hz + 0.34), V3(0.50, 0.036, 0.050), 0.006), Mat::TeamMain);
            for vx in [-0.64f32, -0.34, -0.04] {
                h = h.u(sd_box(p, V3(vx, s * 0.42, hz + 0.42), V3(0.075, 0.020, 0.026), 0.004), Mat::FactionGlow);
            }
            // Compact low rear jet duct pods flanking the disembark hatch
            h = h.u(sd_cyl_x(p, V3(-0.90, s * 0.36, hz + 0.18), 0.105, 0.14), Mat::HullDark);
            h = h.u(sd_cyl_x(p, V3(-1.02, s * 0.36, hz + 0.18), 0.075, 0.045), Mat::FactionGlow);
        }
        return h;
    }

    if unit_id == UID_CHM_SCR {
        // ---- [81] SCR (SCORPION HOVER-TANK): Wide Aggressive Battle Hover-Tank w/ Swept Pincer Front Mandibles! ----
        h = h.u(sd_wedge(p, V3(-0.04, 0.0, hz + 0.05), V3(0.98, 0.72, 0.10), 0.18, 0.14, 0.10, 0.036), Mat::RubberDark);
        h = h.u(sd_wedge(p, V3(-0.04, 0.0, hz - 0.02), V3(0.88, 0.62, 0.032), 0.12, 0.10, 0.08, 0.012), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::TeamGlow });
        // Wide low angular battle-tank hover body (recessed center bow between mandibles!)
        h = h.u(sd_wedge(p, V3(-0.08, 0.0, hz + 0.19), V3(0.76, 0.62, 0.14), 0.20, 0.12, 0.10, 0.024), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(-0.10, 0.0, hz + 0.31), V3(0.52, 0.46, 0.045), 0.10, 0.06, 0.06, 0.012), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.56, 0.0, hz + 0.21), V3(0.055, 0.22, 0.042), 0.006), Mat::FactionGlow);

        // ICONIC DRAMATIC SWEPT SCORPION PINCER FRONT HULL MANDIBLES curving outward then inward at the tips!
        for s in [-1.0f32, 1.0] {
            let root = V3(0.32, s * 0.46, hz + 0.16);
            let elbow = V3(0.88, s * 0.56, hz + 0.15);
            let tip = V3(1.26, s * 0.28, hz + 0.12);
            h = h.u(sd_taper_cap(p, root, elbow, 0.145, 0.115), Mat::HullLight);
            h = h.u(sd_taper_cap(p, elbow, tip, 0.112, 0.032), Mat::HullLight);
            // Razor chrome-bone upper pincer ridge + glowing magenta inner claw edge!
            h = h.u(sd_taper_cap(p, root.add(V3(0.04, 0.0, 0.09)), tip.add(V3(-0.04, 0.0, 0.05)), 0.048, 0.012), Mat::FactionTrim);
            h = h.u(sd_taper_cap(p, elbow.add(V3(0.0, -s * 0.07, 0.0)), tip.add(V3(-0.04, -s * 0.03, 0.0)), 0.034, 0.012), Mat::FactionGlow);
            // Wide flank Team IFF wing strip
            h = h.u(sd_box(p, V3(-0.06, s * 0.58, hz + 0.22), V3(0.54, 0.046, 0.044), 0.008), Mat::TeamMain);
            // Twin huge flared rear ducted turbine nacelles!
            let fan_c = V3(-0.78, s * 0.44, hz + 0.30);
            let d_out = sd_cyl_x(p, fan_c, 0.22, 0.16);
            let d_in = sd_cyl_x(p, fan_c, 0.145, 0.20);
            h = h.u(d_out.max(-d_in), Mat::HullLight);
            h = h.u(sd_cyl_x(p, fan_c.add(V3(-0.05, 0.0, 0.0)), 0.13, 0.07), Mat::FactionGlow);
        }
        return h;
    }

    if unit_id == UID_FER_PT76 {
        // ---- [114] PT76 (CAIMAN AMPHIB REC): Long boat-bow Soviet amphibious tracked recon tank w/ rear hydro-jets! ----
        h = add_tracks(h, p, 0.96, 0.46, 0.16, faction);
        h = h.u(sd_wedge(p, V3(0.06, 0.0, hz + 0.12), V3(1.06, 0.44, 0.15), 0.48, 0.14, 0.08, 0.020), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.92, 0.0, hz + 0.18), V3(0.04, 0.36, 0.06), 0.006), Mat::HazardYellow); // Wave trim vane!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.04, s * 0.44, hz + 0.22), V3(0.64, 0.036, 0.036), 0.006), Mat::TeamMain);
            h = h.u(sd_cyl_x(p, V3(-0.96, s * 0.24, hz + 0.10), 0.10, 0.14), Mat::ArmorTrim); // Rear twin hydro-jets!
        }
        return h;
    }

    // Standard AEGIS Lancer Hover-Tank hull
    h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.05), V3(1.04, 0.62, 0.10), 0.18, 0.14, 0.10, 0.035), Mat::RubberDark);
    h = h.u(sd_wedge(p, V3(0.0, 0.0, hz - 0.02), V3(0.92, 0.52, 0.032), 0.12, 0.10, 0.08, 0.012), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::TeamGlow });
    h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.20), V3(0.94, 0.52, 0.14), 0.28, 0.12, 0.12, 0.024), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(-0.04, 0.0, hz + 0.32), V3(0.60, 0.38, 0.045), 0.12, 0.06, 0.06, 0.012), Mat::TitaniumBright);

    if is_chim {
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(0.32, s * 0.36, hz + 0.18), V3(1.12, s * 0.24, hz + 0.14), 0.11, 0.028), Mat::HullLight);
            h = h.u(sd_taper_cap(p, V3(0.36, s * 0.38, hz + 0.25), V3(1.02, s * 0.26, hz + 0.20), 0.042, 0.010), Mat::FactionTrim);
        }
    } else {
        h = h.u(sd_wedge(p, V3(0.84, 0.0, hz + 0.16), V3(0.24, 0.44, 0.10), 0.16, 0.04, 0.08, 0.016), Mat::HullLight);
    }

    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.04, s * 0.47, hz + 0.24), V3(0.56, 0.042, 0.038), 0.008), Mat::TeamMain);
        if box_bound(p, V3(-0.78, s * 0.36, hz + 0.30), V3(0.28, 0.22, 0.24)) < h.d {
            let fan_c = V3(-0.78, s * 0.34, hz + 0.30);
            let d_out = sd_cyl_x(p, fan_c, 0.19, 0.14);
            let d_in = sd_cyl_x(p, fan_c, 0.125, 0.18);
            h = h.u(d_out.max(-d_in), Mat::HullLight);
            h = h.u(sd_cyl_x(p, fan_c.add(V3(-0.04, 0.0, 0.0)), 0.11, 0.06), Mat::FactionGlow);
        }
    }
    h
}

/// CHASSIS_VEH_HOVER (15): Turret
///   - [74] SHD: Compact forward-offset autocannon + side toxin canister pod!
///   - [81] SCR: Wide heavy central battle-tank turret + extra-long central rail-cannon + scorpion tail crest!
fn sdf_veh_hover_turret(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let is_chim = faction == FAC_CHIMERA;

    if unit_id == UID_CHM_SHD {
        // [74] SHD: Compact forward-mounted offset IFV autocannon cupola + neuro-toxin pod!
        let tz = 0.72;
        h = h.u(sd_wedge(p, V3(0.26, 0.0, tz), V3(0.26, 0.22, 0.10), 0.10, 0.06, 0.06, 0.016), Mat::HullLight);
        h = h.u(sd_box(p, V3(0.24, 0.0, tz + 0.10), V3(0.14, 0.14, 0.020), 0.005), Mat::TeamBright);
        // Offset rapid autocannon on right
        h = h.u(sd_cyl_x(p, V3(0.68, 0.08, tz + 0.01), 0.028, 0.30), Mat::WeaponMetal);
        h = h.u(sd_cyl_x(p, V3(0.98, 0.08, tz + 0.01), 0.040, 0.040), Mat::FactionTrim);
        // Side bio-toxin grenade launcher canister on left
        h = h.u(sd_cyl_x(p, V3(0.26, -0.26, tz + 0.04), 0.068, 0.16), Mat::GlowBioGreen);
        h = h.u(sd_box(p, V3(0.26, -0.26, tz + 0.04), V3(0.06, 0.078, 0.078), 0.006), Mat::ArmorTrim);
        return h;
    }

    if unit_id == UID_CHM_SCR {
        // [81] SCR: Heavy wide angular central battle-tank turret + EXTRA-LONG heavy central rail-cannon!
        if unit_id == UID_FER_PT76 {
        // ---- [114] PT76 (CAIMAN AMPHIB REC): Low conical cast-steel amphibious recon turret + slender 76mm gun! ----
        let tz = 0.56;
        let dom = sd_sphere(p, V3(0.04, 0.0, tz - 0.06), 0.42);
        let cbot = sd_box(p, V3(0.04, 0.0, tz - 0.34), V3(0.55, 0.55, 0.22), 0.01);
        let ctop = sd_box(p, V3(0.04, 0.0, tz + 0.32), V3(0.55, 0.55, 0.18), 0.01);
        h = h.u(dom.max(-cbot).max(-ctop), Mat::HullLight);
        h = h.u(sd_cyl_z(p, V3(0.02, 0.0, tz + 0.14), 0.20, 0.032), Mat::TeamBright);
        h = h.u(sd_cyl_x(p, V3(0.76, 0.0, tz + 0.01), 0.034, 0.52), Mat::WeaponMetal);
        h = h.u(sd_cyl_x(p, V3(1.26, 0.0, tz + 0.01), 0.052, 0.052), Mat::CopperMuzzle);
        return h;
    }

    let tz = 0.56;
        h = h.u(sd_wedge(p, V3(-0.08, 0.0, tz), V3(0.56, 0.42, 0.15), 0.24, 0.14, 0.12, 0.022), Mat::HullLight);
        h = h.u(sd_wedge(p, V3(-0.10, 0.0, tz + 0.12), V3(0.36, 0.28, 0.05), 0.10, 0.08, 0.06, 0.012), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(-0.12, 0.0, tz + 0.17), V3(0.24, 0.18, 0.022), 0.006), Mat::TeamBright);
        // Swept scorpion dorsal tail-crest blades!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(-0.22, s * 0.30, tz + 0.08), V3(-0.72, s * 0.44, tz + 0.34), 0.054, 0.012), Mat::FactionTrim);
            h = h.u(sd_box(p, V3(-0.10, s * 0.39, tz + 0.02), V3(0.28, 0.042, 0.062), 0.006), Mat::TeamMain);
        }
        // Heavy central extra-long rail-cannon barrel with side accelerator cheeks!
        h = h.u(sd_box(p, V3(0.46, 0.0, tz + 0.02), V3(0.18, 0.14, 0.10), 0.014), Mat::ArmorTrim);
        h = h.u(sd_cyl_x(p, V3(0.96, 0.0, tz + 0.02), 0.050, 0.62), Mat::WeaponMetal);
        h = h.u(sd_box(p, V3(1.06, 0.0, tz + 0.068), V3(0.46, 0.024, 0.020), 0.004), Mat::FactionGlow);
        h = h.u(sd_box(p, V3(1.06, 0.0, tz - 0.028), V3(0.44, 0.024, 0.020), 0.004), Mat::FactionTrim);
        h = h.u(sd_box(p, V3(1.54, 0.0, tz + 0.02), V3(0.085, 0.075, 0.068), 0.008), Mat::FactionGlow);
        return h;
    }

    if unit_id == UID_FER_PT76 {
        // ---- [114] PT76 (CAIMAN AMPHIB REC): Low conical cast-steel amphibious recon turret + slender 76mm gun! ----
        let tz = 0.56;
        let dom = sd_sphere(p, V3(0.04, 0.0, tz - 0.06), 0.42);
        let cbot = sd_box(p, V3(0.04, 0.0, tz - 0.34), V3(0.55, 0.55, 0.22), 0.01);
        let ctop = sd_box(p, V3(0.04, 0.0, tz + 0.32), V3(0.55, 0.55, 0.18), 0.01);
        h = h.u(dom.max(-cbot).max(-ctop), Mat::HullLight);
        h = h.u(sd_cyl_z(p, V3(0.02, 0.0, tz + 0.14), 0.20, 0.032), Mat::TeamBright);
        h = h.u(sd_cyl_x(p, V3(0.76, 0.0, tz + 0.01), 0.034, 0.52), Mat::WeaponMetal);
        h = h.u(sd_cyl_x(p, V3(1.26, 0.0, tz + 0.01), 0.052, 0.052), Mat::CopperMuzzle);
        return h;
    }

    let tz = 0.56;
    h = h.u(sd_wedge(p, V3(-0.06, 0.0, tz), V3(0.46, 0.32, 0.12), 0.20, 0.12, 0.10, 0.020), Mat::HullLight);
    h = h.u(sd_wedge(p, V3(-0.08, 0.0, tz + 0.10), V3(0.28, 0.20, 0.04), 0.08, 0.06, 0.05, 0.010), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.135), V3(0.18, 0.14, 0.018), 0.006), Mat::TeamBright);

    // Long sleek cavalry flanker gun barrel
    h = h.u(sd_cyl_x(p, V3(0.76, 0.0, tz + 0.01), 0.038, 0.50), Mat::WeaponMetal);
    h = h.u(sd_cyl_x(p, V3(0.58, 0.0, tz + 0.01), 0.056, 0.11), Mat::HullMid);
    h = h.u(sd_box(p, V3(0.84, 0.0, tz + 0.048), V3(0.32, 0.018, 0.016), 0.004), Mat::FactionGlow);
    if is_chim {
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(-0.18, s * 0.24, tz + 0.06), V3(-0.56, s * 0.34, tz + 0.22), 0.040, 0.010), Mat::FactionTrim);
        }
    } else {
        h = h.u(sd_box(p, V3(0.12, 0.20, tz + 0.12), V3(0.08, 0.06, 0.06), 0.008), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(0.19, 0.20, tz + 0.12), V3(0.022, 0.04, 0.036), 0.004), Mat::FactionGlow);
    }
    h
}

/// CHASSIS_VEH_MBT (16): Broad Heavy Main Battle Tank Hull
///   - [32] TCMD (Foundry CMD Tank): Command MBT hull w/ rear APU comms block, hazard command nose & hull mast!
///   - [49] T72 (Crusher-72 MBT): Classic low-slung cast-iron hull + smooth clean skirts + iconic rear fuel drums!
///   - [50] T80 (Moloch-80U ERA): Massive super-heavy brawling hull plastered w/ chunky angled glacis ERA bricks + dual furnace exhaust stacks + heavy front ram-plow!
fn sdf_veh_mbt_hull(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    if unit_id == UID_FER_T72 {
        // ---- [49] T72 (CRUSHER-72 MBT): Classic compact low-slung T-72 hull + clean fenders + twin big rear fuel drums! ----
        h = add_tracks(h, p, 0.96, 0.49, 0.18, faction);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.14), V3(0.98, 0.44, 0.16), 0.32, 0.08, 0.06, 0.022), Mat::HullMid);
        // Classic clean V-shaped splash guard on smooth front glacis (NO bulky ERA bricks!)
        h = h.u(sd_box(p, V3(0.76, 0.0, hz + 0.20), V3(0.04, 0.34, 0.045), 0.006), Mat::ArmorTrim);
        // Rear engine grate + twin LARGE iconic cylindrical external fuel drums spanning the rear!
        h = h.u(sd_box(p, V3(-0.54, 0.0, hz + 0.30), V3(0.32, 0.32, 0.028), 0.006), Mat::ArmorTrim);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.02, s * 0.45, hz + 0.27), V3(0.68, 0.036, 0.036), 0.006), Mat::TeamMain);
            h = h.u(sd_box(p, V3(0.90, s * 0.32, hz + 0.14), V3(0.038, 0.056, 0.034), 0.006), Mat::GlowHeadlight);
            // Oversized iconic twin external rear fuel drums!
            h = h.u(sd_cyl_y(p, V3(-1.02, s * 0.22, hz + 0.26), 0.135, 0.20), Mat::RustOxide);
            h = h.u(sd_cyl_y(p, V3(-1.02, s * 0.22, hz + 0.26), 0.146, 0.030), Mat::ArmorTrim);
        }
        return h;
    }

    if unit_id == UID_FER_T80 {
        // ---- [50] T80 (MOLOCH-80U ERA): Massive super-heavy brawling hull w/ chunky angled glacis ERA bricks + dual furnace exhaust stacks + front ram-plow! ----
        h = add_tracks(h, p, 1.12, 0.57, 0.22, faction);
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.18), V3(1.12, 0.54, 0.20), 0.32, 0.10, 0.06, 0.026), Mat::HullMid);
        // Heavy jagged front assault ram-plow / mine-teeth bumper!
        let haz_p = if (fast_floor(p.1 * 14.0) & 1) == 0 { Mat::HazardYellow } else { Mat::ArmorTrim };
        h = h.u(sd_wedge(p, V3(1.18, 0.0, 0.16), V3(0.14, 0.62, 0.14), 0.08, 0.04, 0.04, 0.012), haz_p);
        // CHUNKY ANGLED REACTIVE ERA ARMOR BRICKS plastered across entire frontal glacis!
        for iy in 0..4 {
            let ey = -0.34 + (iy as f32) * 0.226;
            for ix in 0..2 {
                let ex = 0.64 + (ix as f32) * 0.22;
                let ez = hz + 0.34 - (ix as f32) * 0.06;
                h = h.u(sd_box(p, V3(ex, ey, ez), V3(0.088, 0.095, 0.056), 0.008), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(ex + 0.02, ey, ez + 0.048), V3(0.068, 0.075, 0.018), 0.004), Mat::HazardYellow);
            }
        }
        // Oversized thick heavy side ERA skirt armor blocks!
        for s in [-1.0f32, 1.0] {
            for k in 0..6 {
                let sx = -0.74 + (k as f32) * 0.30;
                h = h.u(sd_box(p, V3(sx, s * 0.68, hz + 0.16), V3(0.125, 0.065, 0.125), 0.010), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(sx, s * 0.72, hz + 0.16), V3(0.095, 0.026, 0.085), 0.006), Mat::HullLight);
            }
            h = h.u(sd_box(p, V3(0.02, s * 0.54, hz + 0.34), V3(0.78, 0.048, 0.042), 0.006), Mat::TeamMain);
            // DUAL TOWERING REAR FURNACE EXHAUST STACKS w/ glowing orange slag vents!
            h = h.u(sd_cyl_z(p, V3(-1.00, s * 0.38, hz + 0.56), 0.082, 0.36), Mat::RustOxide);
            h = h.u(sd_cyl_z(p, V3(-1.00, s * 0.38, hz + 0.90), 0.102, 0.036), Mat::CopperMuzzle);
            h = h.u(sd_sphere(p, V3(-1.00, s * 0.38, hz + 0.94), 0.062), Mat::FactionGlow);
        }
        // Rear glowing furnace radiator grate
        h = h.u(sd_box(p, V3(-1.08, 0.0, hz + 0.24), V3(0.050, 0.30, 0.14), 0.008), Mat::FactionGlow);
        return h;
    }

    if unit_id == UID_FER_TCMD {
        // ---- [32] TCMD (FOUNDRY CMD TANK): Command MBT hull w/ rear armored comms APU deck & hazard command prow! ----
        h = add_tracks(h, p, 1.04, 0.52, 0.20, faction);
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.17), V3(1.04, 0.48, 0.19), 0.30, 0.08, 0.06, 0.024), Mat::HullMid);
        // Raised armored rear command comms APU generator deck + golden command bars
        h = h.u(sd_box(p, V3(-0.74, 0.0, hz + 0.40), V3(0.30, 0.42, 0.14), 0.014), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.98, 0.0, hz + 0.40), V3(0.045, 0.32, 0.09), 0.006), Mat::GlowGold);
        h = h.u(sd_box(p, V3(0.96, 0.0, hz + 0.14), V3(0.08, 0.44, 0.065), 0.010), Mat::HazardYellow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.04, s * 0.50, hz + 0.31), V3(0.76, 0.048, 0.048), 0.008), Mat::TeamMain);
            h = h.u(sd_box(p, V3(0.04, s * 0.54, hz + 0.22), V3(0.58, 0.032, 0.040), 0.006), Mat::GlowGold);
            h = h.u(sd_box(p, V3(0.96, s * 0.34, hz + 0.18), V3(0.042, 0.065, 0.038), 0.006), Mat::GlowHeadlight);
        }
        return h;
    }

    if unit_id == UID_CHM_CHMR {
        // ---- [132] CHMR (HYDRA RAIL-HOVER): Wide Armored Amphibious Obsidian Hover-MBT w/ Flared Side ERA Wings! ----
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.04), V3(1.08, 0.66, 0.11), 0.24, 0.16, 0.10, 0.034), Mat::RubberDark);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz - 0.02), V3(0.94, 0.54, 0.032), 0.14, 0.10, 0.08, 0.012), Mat::FactionGlow);
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.20), V3(1.02, 0.54, 0.17), 0.32, 0.14, 0.10, 0.026), Mat::HullMid);
        for s in [-1.0f32, 1.0] {
            for k in 0..4 {
                let sx = -0.46 + (k as f32) * 0.32;
                h = h.u(sd_box(p, V3(sx, s * 0.60, hz + 0.20), V3(0.13, 0.06, 0.095), 0.010), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(sx, s * 0.64, hz + 0.20), V3(0.095, 0.022, 0.062), 0.005), Mat::FactionTrim);
            }
            h = h.u(sd_box(p, V3(0.0, s * 0.52, hz + 0.32), V3(0.68, 0.046, 0.040), 0.006), Mat::TeamMain);
            h = h.u(sd_cyl_x(p, V3(-0.88, s * 0.36, hz + 0.28), 0.18, 0.15), Mat::HullLight);
            h = h.u(sd_cyl_x(p, V3(-0.96, s * 0.36, hz + 0.28), 0.11, 0.06), Mat::FactionGlow);
        }
        return h;
    }

    if unit_id == UID_AEG_TKN {
        // ---- [101] TKN (CENTURION-II MBT): Sleek Compact Leopard-2A4 Workhorse Hull w/ High-Sloped Glacis & Twin Rear Exhaust Louvers! ----
        h = add_tracks(h, p, 0.96, 0.49, 0.19, faction);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.15), V3(0.98, 0.45, 0.17), 0.36, 0.08, 0.06, 0.022), Mat::HullMid);
        h = h.u(sd_box(p, V3(-0.56, 0.0, hz + 0.33), V3(0.30, 0.34, 0.04), 0.008), Mat::TitaniumBright);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.04, s * 0.47, hz + 0.29), V3(0.66, 0.042, 0.038), 0.006), Mat::TeamMain);
            h = h.u(sd_box(p, V3(0.88, s * 0.31, hz + 0.15), V3(0.040, 0.062, 0.036), 0.006), Mat::GlowHeadlight);
        }
        return h;
    }

    // Standard AEGIS Paladin MBT Hull
    h = add_tracks(h, p, 1.04, 0.52, 0.20, faction);
    h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.16), V3(1.06, 0.48, 0.18), 0.34, 0.10, 0.06, 0.024), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(0.78, 0.0, hz + 0.18), V3(0.28, 0.44, 0.12), 0.20, 0.04, 0.04, 0.014), Mat::HullLight);
    h = h.u(sd_box(p, V3(-0.58, 0.0, hz + 0.34), V3(0.36, 0.34, 0.032), 0.008), Mat::ArmorTrim);
    for gx in [-0.78f32, -0.64, -0.50, -0.36] {
        h = h.u(sd_box(p, V3(gx, 0.0, hz + 0.368), V3(0.032, 0.28, 0.016), 0.004), Mat::HullDark);
    }
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(0.0, s * 0.58, hz + 0.14), V3(0.96, 0.14, 0.16)) < h.d {
            for k in 0..6 {
                let sx = -0.68 + (k as f32) * 0.27;
                h = h.u(sd_box(p, V3(sx, s * 0.62, hz + 0.13), V3(0.108, 0.048, 0.095), 0.009), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(sx, s * 0.648, hz + 0.13), V3(0.084, 0.022, 0.068), 0.005), Mat::HullLight);
            }
            h = h.u(sd_box(p, V3(0.04, s * 0.48, hz + 0.31), V3(0.72, 0.042, 0.036), 0.006), Mat::TeamMain);
        }
        h = h.u(sd_box(p, V3(0.96, s * 0.34, hz + 0.16), V3(0.042, 0.065, 0.038), 0.006), Mat::GlowHeadlight);
    }
    h = add_faction_vehicle_trim(h, p, -1.00, 0.48, hz + 0.34, faction);
    h
}

/// CHASSIS_VEH_MBT (16): Turret
///   - [32] TCMD: Twin tall dorsal command radio masts + elevated armored cupola & glowing orange/gold command beacon!
///   - [49] T72 : Classic low-slung smooth rounded cast-iron frying-pan dome turret + clean 125mm gun!
///   - [50] T80 : Massive wider turret covered in chunky angled chevron ERA bricks + heavier twin-flanged main gun!
fn sdf_veh_mbt_turret(p: V3, _faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.62;

    if unit_id == UID_FER_T72 {
        // ---- [49] T72 (CRUSHER-72 MBT): Classic low-slung smooth rounded cast-iron dome turret! ----
        let t_dom = sd_sphere(p, V3(-0.04, 0.0, tz - 0.08), 0.50);
        let t_cut_bot = sd_box(p, V3(-0.04, 0.0, tz - 0.42), V3(0.60, 0.60, 0.24), 0.01);
        let t_cut_top = sd_box(p, V3(-0.04, 0.0, tz + 0.36), V3(0.60, 0.60, 0.20), 0.01);
        h = h.u(t_dom.max(-t_cut_bot).max(-t_cut_top), Mat::HullMid);
        h = h.u(sd_cyl_z(p, V3(-0.06, 0.0, tz + 0.14), 0.26, 0.036), Mat::TeamBright);
        // Classic IR spotlight beside mantlet + commander hatch
        h = h.u(sd_cyl_x(p, V3(0.40, 0.22, tz + 0.06), 0.068, 0.055), Mat::ArmorTrim);
        h = h.u(sd_sphere(p, V3(0.45, 0.22, tz + 0.06), 0.045), Mat::GlowHeadlight);
        h = h.u(sd_cyl_z(p, V3(-0.14, -0.18, tz + 0.18), 0.095, 0.038), Mat::HullLight);
        // Classic slender smooth 125mm barrel w/ bore evacuator
        h = h.u(sd_box(p, V3(0.44, 0.0, tz + 0.01), V3(0.14, 0.12, 0.09), 0.012), Mat::ArmorTrim);
        h = h.u(sd_cyl_x(p, V3(0.92, 0.0, tz + 0.01), 0.042, 0.54), Mat::WeaponMetal);
        h = h.u(sd_cyl_x(p, V3(0.84, 0.0, tz + 0.01), 0.064, 0.12), Mat::HullMid);
        return h;
    }

    if unit_id == UID_FER_TCMD {
        // ---- [32] TCMD (FOUNDRY CMD TANK): Elevated Armored Command Cupola + Glowing Orange Command Beacon + Twin Tall Radio Masts! ----
        h = h.u(sd_wedge(p, V3(-0.04, 0.0, tz + 0.02), V3(0.54, 0.44, 0.17), 0.18, 0.10, 0.08, 0.022), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.08, 0.0, tz + 0.19), V3(0.32, 0.28, 0.028), 0.008), Mat::TeamBright);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.10, s * 0.44, tz + 0.04), V3(0.32, 0.046, 0.082), 0.008), Mat::TeamMain);
        }
        // ICONIC ELEVATED ARMORED COMMANDER CUPOLA + GLOWING ORANGE/GOLD COMMAND BEACON DOME!
        h = h.u(sd_cyl_z(p, V3(-0.14, 0.0, tz + 0.30), 0.22, 0.13), Mat::TitaniumBright);
        h = h.u(sd_torus_z(p, V3(-0.14, 0.0, tz + 0.42), 0.24, 0.036), Mat::GlowGold);
        h = h.u(sd_sphere(p, V3(-0.14, 0.0, tz + 0.46), 0.125), Mat::FactionGlow);
        // ICONIC TWIN TALL DORSAL COMMAND RADIO WHIP-MASTS w/ glowing beacons!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_capsule(p, V3(-0.48, s * 0.28, tz + 0.16), V3(-0.62, s * 0.40, tz + 1.08), 0.022), Mat::ChromePiston);
            h = h.u(sd_sphere(p, V3(-0.62, s * 0.40, tz + 1.10), 0.052), Mat::GlowGold);
            h = h.u(sd_box(p, V3(-0.55, s * 0.34, tz + 0.68), V3(0.036, 0.095, 0.036), 0.006), Mat::FactionGlow);
        }
        // Main cannon
        h = h.u(sd_box(p, V3(0.46, 0.0, tz + 0.02), V3(0.16, 0.14, 0.10), 0.014), Mat::ArmorTrim);
        h = h.u(sd_cyl_x(p, V3(0.92, 0.0, tz + 0.02), 0.046, 0.50), Mat::WeaponMetal);
        h = h.u(sd_cyl_x(p, V3(1.42, 0.0, tz + 0.02), 0.058, 0.052), Mat::CopperMuzzle);
        return h;
    }

    if unit_id == UID_FER_T80 {
        // ---- [50] T80 (MOLOCH-80U ERA): Massive Wide Turret Plastered w/ Chunky Angled Cheek ERA Bricks + Heavier Twin-Flanged Main Gun! ----
        h = h.u(sd_wedge(p, V3(-0.08, 0.0, tz + 0.02), V3(0.62, 0.52, 0.18), 0.18, 0.10, 0.08, 0.026), Mat::HullMid);
        // Heavy armored turret bustle box at rear
        h = h.u(sd_box(p, V3(-0.68, 0.0, tz + 0.08), V3(0.20, 0.42, 0.15), 0.016), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.21), V3(0.36, 0.32, 0.032), 0.008), Mat::TeamBright);
        // CHUNKY ANGLED CHEVRON REACTIVE ERA ARMOR BRICKS wrapping cheeks & turret flanks!
        for s in [-1.0f32, 1.0] {
            for k in 0..3 {
                let fx = 0.48 - (k as f32) * 0.18;
                let fy = s * (0.28 + (k as f32) * 0.14);
                h = h.u(sd_box(p, V3(fx, fy, tz + 0.04), V3(0.115, 0.095, 0.135), 0.012), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(fx + 0.05, fy + s * 0.04, tz + 0.05), V3(0.068, 0.058, 0.095), 0.008), if k == 0 { Mat::HazardYellow } else { Mat::HullLight });
            }
            h = h.u(sd_box(p, V3(-0.24, s * 0.54, tz + 0.06), V3(0.34, 0.052, 0.090), 0.008), Mat::TeamMain);
        }
        // HEAVIER TWIN-FLANGED SHROUDED MAIN CANNON w/ MASSIVE MUZZLE BRAKE!
        if box_bound(p, V3(1.02, 0.0, tz + 0.02), V3(0.86, 0.22, 0.22)) < h.d {
            h = h.u(sd_box(p, V3(0.50, 0.0, tz + 0.02), V3(0.20, 0.18, 0.13), 0.016), Mat::ArmorTrim);
            h = h.u(sd_cyl_x(p, V3(1.06, 0.0, tz + 0.02), 0.068, 0.62), Mat::WeaponMetal);
            // Twin heavy armored vertical/side barrel heat-shroud flanges!
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_box(p, V3(0.98, s * 0.088, tz + 0.02), V3(0.46, 0.032, 0.075), 0.008), Mat::HullLight);
            }
            h = h.u(sd_box(p, V3(1.08, 0.0, tz + 0.085), V3(0.42, 0.032, 0.026), 0.004), Mat::FactionGlow);
            // Huge oversized boxy furnace-heated double-baffle muzzle brake!
            h = h.u(sd_box(p, V3(1.68, 0.0, tz + 0.02), V3(0.13, 0.115, 0.105), 0.012), Mat::CopperMuzzle);
        }
        return h;
    }

    if unit_id == UID_AEG_TKN {
        // ---- [101] TKN (CENTURION-II MBT): Compact Sharp Arrowhead Wedge NATO Turret + Twin Side Smoke-Discharger Clusters! ----
        h = h.u(sd_wedge(p, V3(-0.04, 0.0, tz), V3(0.56, 0.40, 0.15), 0.34, 0.08, 0.08, 0.020), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.16), V3(0.26, 0.24, 0.028), 0.006), Mat::TeamBright);
        for s in [-1.0f32, 1.0] {
            // Iconic angled 4-tube NATO smoke discharger clusters on turret flanks!
            h = h.u(sd_box(p, V3(-0.18, s * 0.44, tz + 0.08), V3(0.14, 0.075, 0.085), 0.010), Mat::ArmorTrim);
            h = h.u(sd_cyl_x(p, V3(-0.06, s * 0.46, tz + 0.12), 0.030, 0.065), Mat::ChromePiston);
            h = h.u(sd_box(p, V3(-0.10, s * 0.39, tz + 0.02), V3(0.24, 0.038, 0.062), 0.006), Mat::TeamMain);
        }
        // Punchy compact 120mm gun (shorter & thicker bore evacuator than Paladin's rail-lance!)
        h = h.u(sd_box(p, V3(0.42, 0.0, tz + 0.01), V3(0.14, 0.12, 0.09), 0.012), Mat::ArmorTrim);
        h = h.u(sd_cyl_x(p, V3(0.84, 0.0, tz + 0.01), 0.046, 0.44), Mat::WeaponMetal);
        h = h.u(sd_cyl_x(p, V3(0.76, 0.0, tz + 0.01), 0.078, 0.14), Mat::TitaniumBright);
        return h;
    }

    if unit_id == UID_CHM_CHMR {
        // ---- [132] CHMR (HYDRA RAIL-HOVER): Wide Stealth Angular Turret + ICONIC TWIN PARALLEL SIDE-BY-SIDE RAIL BARRELS! ----
        h = h.u(sd_wedge(p, V3(-0.06, 0.0, tz + 0.02), V3(0.56, 0.46, 0.16), 0.26, 0.14, 0.10, 0.022), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.18), V3(0.28, 0.26, 0.028), 0.006), Mat::TeamBright);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.12, s * 0.45, tz + 0.04), V3(0.28, 0.046, 0.074), 0.008), Mat::TeamMain);
            // Twin side-by-side parallel obsidian rail-cannon barrels!
            h = h.u(sd_cyl_x(p, V3(0.88, s * 0.135, tz + 0.02), 0.042, 0.56), Mat::WeaponMetal);
            h = h.u(sd_box(p, V3(0.94, s * 0.135, tz + 0.062), V3(0.42, 0.022, 0.018), 0.004), Mat::FactionGlow);
            h = h.u(sd_taper_cap(p, V3(-0.34, s * 0.34, tz + 0.10), V3(-0.78, s * 0.48, tz + 0.34), 0.048, 0.012), Mat::FactionTrim);
        }
        return h;
    }

    // Standard AEGIS Paladin NATO Abrams/Leopard 2A7 Turret
    h = h.u(sd_wedge(p, V3(-0.06, 0.0, tz), V3(0.62, 0.44, 0.16), 0.26, 0.10, 0.10, 0.022), Mat::HullLight);
    h = h.u(sd_box(p, V3(-0.62, 0.0, tz + 0.04), V3(0.14, 0.36, 0.11), 0.014), Mat::ArmorTrim);
    h = h.u(sd_wedge(p, V3(-0.08, 0.0, tz + 0.14), V3(0.38, 0.30, 0.045), 0.10, 0.06, 0.06, 0.010), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.185), V3(0.28, 0.25, 0.026), 0.006), Mat::TeamBright);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(-0.14, s * 0.43, tz + 0.05), V3(0.28, 0.045, 0.072), 0.008), Mat::TeamMain);
    }
    h = h.u(sd_cyl_z(p, V3(-0.14, -0.18, tz + 0.20), 0.10, 0.042), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(0.24, 0.20, tz + 0.16), V3(0.09, 0.075, 0.068), 0.010), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(0.32, 0.20, tz + 0.16), V3(0.024, 0.050, 0.040), 0.004), Mat::FactionGlow);
    h = h.u(sd_capsule(p, V3(-0.56, -0.26, tz + 0.12), V3(-0.64, -0.30, tz + 0.56), 0.012), Mat::ChromePiston);

    if box_bound(p, V3(0.92, 0.0, tz + 0.02), V3(0.76, 0.14, 0.14)) < h.d {
        h = h.u(sd_box(p, V3(0.46, 0.0, tz + 0.02), V3(0.16, 0.13, 0.10), 0.014), Mat::ArmorTrim);
        h = h.u(sd_cyl_x(p, V3(0.98, 0.0, tz + 0.02), 0.048, 0.58), Mat::WeaponMetal);
        h = h.u(sd_cyl_x(p, V3(0.86, 0.0, tz + 0.02), 0.074, 0.14), Mat::HullMid);
        h = h.u(sd_box(p, V3(1.12, 0.0, tz + 0.056), V3(0.36, 0.022, 0.018), 0.004), Mat::FactionGlow);
        h = h.u(sd_cyl_x(p, V3(1.54, 0.0, tz + 0.02), 0.062, 0.055), Mat::CopperMuzzle);
    }
    h
}

/// CHASSIS_VEH_TD (17):
///   - [22]/[53]: Low TURRETLESS casemate wedge + extra-long barrel
///   - [115] ATGMV (FERRUM Viper-AT Shturm): Low tracked MT-LB hull + POP-UP ARMORED TWIN ATGM LAUNCH MAST (zero gun barrel!)
fn sdf_veh_td(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    if unit_id == UID_FER_ATGMV {
        // ---- [115] ATGMV (VIPER-AT SHTURM): Low Flat Tracked Amphibious MT-LB + Elevated Pop-Up Twin ATGM Missile Arm! ----
        h = add_tracks(h, p, 0.94, 0.46, 0.17, faction);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.14), V3(0.96, 0.44, 0.15), 0.26, 0.08, 0.06, 0.020), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.76, 0.0, hz + 0.20), V3(0.05, 0.28, 0.048), 0.006), Mat::FactionGlow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.0, s * 0.44, hz + 0.24), V3(0.64, 0.038, 0.038), 0.006), Mat::TeamMain);
            h = h.u(sd_box(p, V3(0.88, s * 0.30, hz + 0.14), V3(0.040, 0.060, 0.034), 0.006), Mat::GlowHeadlight);
        }
        // ICONIC TALL POP-UP RETRACTABLE ARMORED TWIN ATGM LAUNCHER ARM ON REAR DECK!
        h = h.u(sd_cyl_z(p, V3(-0.34, 0.0, hz + 0.38), 0.18, 0.12), Mat::ArmorTrim);
        h = h.u(sd_capsule(p, V3(-0.34, 0.0, hz + 0.44), V3(-0.18, 0.0, hz + 0.86), 0.072), Mat::ChromePiston);
        h = h.u(sd_box(p, V3(-0.14, 0.0, hz + 0.92), V3(0.18, 0.38, 0.10), 0.014), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(-0.14, 0.0, hz + 1.02), V3(0.14, 0.16, 0.024), 0.006), Mat::TeamBright);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_cyl_x(p, V3(0.04, s * 0.34, hz + 0.92), 0.092, 0.48), Mat::CamoOlive);
            h = h.u(sd_sphere(p, V3(0.54, s * 0.34, hz + 0.92), 0.088), Mat::GlowOrange);
            h = h.u(sd_cyl_x(p, V3(-0.42, s * 0.34, hz + 0.92), 0.098, 0.040), Mat::HazardYellow);
        }
        return h;
    }

    if faction == FAC_FERRUM {
        // ANVIL CASEMATE TD: Heavy brutalist tracked ISU-152 / Jagdpanther wedge!
        h = add_tracks(h, p, 1.00, 0.50, 0.20, faction);
    } else {
        // JAVELIN WHEELED RAIL-TD: Sleek low fast 8x8 highway tank-hunter!
        for s in [-1.0f32, 1.0] {
            if box_bound(p, V3(0.0, s * 0.44, 0.19), V3(0.94, 0.16, 0.21)) < h.d {
                for ax in [-0.70f32, -0.24, 0.22, 0.68] {
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.43, 0.17), 0.17, 0.082), Mat::RubberDark);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.46, 0.17), 0.088, 0.060), Mat::HullLight);
                }
            }
        }
    }

    // Low broad hull + fixed steeply-sloped TURRETLESS casemate superstructure!
    h = h.u(sd_wedge(p, V3(-0.04, 0.0, hz + 0.16), V3(0.98, 0.46, 0.16), 0.30, 0.08, 0.06, 0.022), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(-0.08, 0.0, hz + 0.36), V3(0.68, 0.40, 0.17), 0.34, 0.10, 0.12, 0.022), Mat::HullLight);
    h = h.u(sd_wedge(p, V3(-0.18, 0.0, hz + 0.51), V3(0.42, 0.28, 0.04), 0.08, 0.04, 0.04, 0.010), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.20, 0.0, hz + 0.55), V3(0.24, 0.20, 0.022), 0.006), Mat::TeamBright);

    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(-0.14, s * 0.40, hz + 0.34), V3(0.56, 0.042, 0.046), 0.006), Mat::TeamMain);
        h = h.u(sd_box(p, V3(0.86, s * 0.30, hz + 0.14), V3(0.042, 0.062, 0.036), 0.006), Mat::GlowHeadlight);
    }

    // MASSIVE fixed frontal gun mantlet + OVERSIZED EXTRA-LONG barrel jutting far forward!
    if box_bound(p, V3(0.96, 0.0, hz + 0.36), V3(0.94, 0.20, 0.20)) < h.d {
        h = h.u(sd_wedge(p, V3(0.46, 0.0, hz + 0.36), V3(0.18, 0.18, 0.13), 0.06, 0.02, 0.03, 0.016), Mat::ArmorTrim);
        h = h.u(sd_cyl_x(p, V3(1.12, 0.0, hz + 0.36), 0.056, 0.72), Mat::WeaponMetal);
        // Twin glowing accelerator rails along the huge barrel
        h = h.u(sd_box(p, V3(1.18, 0.0, hz + 0.425), V3(0.56, 0.024, 0.020), 0.004), Mat::FactionGlow);
        h = h.u(sd_box(p, V3(1.18, 0.0, hz + 0.295), V3(0.56, 0.024, 0.020), 0.004), Mat::TitaniumBright);
        // Huge double-baffle tank-destroyer muzzle brake!
        h = h.u(sd_box(p, V3(1.80, 0.0, hz + 0.36), V3(0.11, 0.092, 0.082), 0.010), Mat::CopperMuzzle);
    }
    h = add_faction_vehicle_trim(h, p, -0.98, 0.44, hz + 0.34, faction);
    h
}

/// CHASSIS_VEH_FLAME (18):
///   - [52]  KLN  (Kiln Flame-Tank): Heavy front DOZER BLADE + twin huge rear napalm fuel cylinders!
///   - [116] BMPT (Terminator BMPT): Armored ERA tank hull w/ twin side-by-side 30mm cannons + 4x wide Ataka ATGM pods!
fn sdf_veh_flame_hull(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    if unit_id == UID_FER_BMPT {
        // ---- [116] BMPT (TERMINATOR): Low Wide Heavy ERA Tank Hull (NO dozer blade / NO rear fuel tanks!) ----
        h = add_tracks(h, p, 1.02, 0.53, 0.20, faction);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.17), V3(1.02, 0.50, 0.18), 0.30, 0.08, 0.06, 0.024), Mat::HullMid);
        for s in [-1.0f32, 1.0] {
            for k in 0..5 {
                let sx = -0.58 + (k as f32) * 0.29;
                h = h.u(sd_box(p, V3(sx, s * 0.62, hz + 0.15), V3(0.118, 0.056, 0.110), 0.009), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(sx, s * 0.655, hz + 0.15), V3(0.088, 0.022, 0.075), 0.005), Mat::HazardYellow);
            }
            h = h.u(sd_box(p, V3(0.04, s * 0.50, hz + 0.32), V3(0.70, 0.044, 0.040), 0.006), Mat::TeamMain);
            // Front sponson hull AGL grenade blisters!
            h = h.u(sd_box(p, V3(0.84, s * 0.34, hz + 0.22), V3(0.12, 0.085, 0.075), 0.010), Mat::HullLight);
        }
        return h;
    }

    h = add_tracks(h, p, 0.94, 0.50, 0.20, faction);
    h = h.u(sd_wedge(p, V3(-0.02, 0.0, hz + 0.17), V3(0.94, 0.46, 0.18), 0.24, 0.08, 0.06, 0.024), Mat::HullMid);

    // ICONIC MASSIVE CURVED FRONT DOZER BLADE WITH HAZARD CHEVRONS!
    if box_bound(p, V3(1.16, 0.0, 0.24), V3(0.32, 0.72, 0.28)) < h.d {
        let doz_haz = if (fast_floor((p.1 + p.2 * 0.7) * 14.0) & 1) == 0 { Mat::HazardYellow } else { Mat::ArmorTrim };
        h = h.u(sd_wedge(p, V3(1.22, 0.0, 0.26), V3(0.14, 0.68, 0.23), 0.06, 0.04, 0.04, 0.016), doz_haz);
        h = h.u(sd_box(p, V3(1.32, 0.0, 0.07), V3(0.075, 0.69, 0.048), 0.008), Mat::ChromePiston);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_capsule(p, V3(0.84, s * 0.36, 0.22), V3(1.18, s * 0.46, 0.18), 0.048), Mat::ArmorTrim);
            h = h.u(sd_capsule(p, V3(0.84, s * 0.36, 0.34), V3(1.18, s * 0.46, 0.36), 0.032), Mat::ChromePiston);
        }
    }

    // ICONIC TWIN HUGE EXTERNAL PRESSURIZED NAPALM FUEL CYLINDERS ON REAR DECK!
    if box_bound(p, V3(-0.62, 0.0, hz + 0.46), V3(0.50, 0.54, 0.28)) < h.d {
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_cyl_x(p, V3(-0.64, s * 0.26, hz + 0.48), 0.185, 0.34), Mat::RustOxide);
            h = h.u(sd_sphere(p, V3(-0.30, s * 0.26, hz + 0.48), 0.175), Mat::HazardYellow);
            h = h.u(sd_sphere(p, V3(-0.98, s * 0.26, hz + 0.48), 0.175), Mat::HazardYellow);
            for bx in [-0.80f32, -0.64, -0.48] {
                h = h.u(sd_cyl_x(p, V3(bx, s * 0.26, hz + 0.48), 0.202, 0.028), Mat::ArmorTrim);
            }
            h = h.u(sd_box(p, V3(-0.64, s * 0.43, hz + 0.48), V3(0.26, 0.028, 0.048), 0.005), Mat::FactionGlow);
        }
    }

    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.10, s * 0.46, hz + 0.30), V3(0.56, 0.042, 0.042), 0.006), Mat::TeamMain);
    }
    h
}

/// CHASSIS_VEH_FLAME (18): Turret ([52] Flamethrower vs [116] BMPT Unmanned Twin-30mm + Quad Ataka ATGM Wing Pods!)
fn sdf_veh_flame_turret(p: V3, unit_id: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.62;

    if unit_id == UID_FER_BMPT {
        // ---- [116] BMPT (TERMINATOR): Low Wide Unmanned Overhead Turret + Twin 30mm Barrels + 4x Wide Ataka ATGM Pods! ----
        h = h.u(sd_wedge(p, V3(-0.04, 0.0, tz + 0.02), V3(0.38, 0.34, 0.13), 0.12, 0.08, 0.06, 0.018), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.06, 0.0, tz + 0.16), V3(0.22, 0.20, 0.028), 0.006), Mat::TeamBright);
        // Twin long side-by-side 30mm Shipunov autocannons!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_cyl_x(p, V3(0.68, s * 0.085, tz + 0.04), 0.032, 0.50), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(p, V3(1.16, s * 0.085, tz + 0.04), 0.044, 0.042), Mat::CopperMuzzle);
            // ICONIC WIDE SIDE-MOUNTED DUAL ATAKA ATGM MISSILE PODS ON BOTH FLANKS!
            h = h.u(sd_box(p, V3(-0.02, s * 0.54, tz + 0.08), V3(0.28, 0.12, 0.14), 0.014), Mat::ArmorTrim);
            for dz in [-0.055f32, 0.055] {
                h = h.u(sd_cyl_x(p, V3(0.28, s * 0.54, tz + 0.08 + dz), 0.046, 0.050), Mat::GlowOrange);
            }
            h = h.u(sd_box(p, V3(-0.02, s * 0.66, tz + 0.08), V3(0.22, 0.024, 0.10), 0.005), Mat::HazardYellow);
        }
        // Central panoramic thermal sight block!
        h = h.u(sd_box(p, V3(0.08, 0.0, tz + 0.26), V3(0.10, 0.12, 0.095), 0.012), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.18, 0.0, tz + 0.26), V3(0.024, 0.085, 0.052), 0.004), Mat::FactionGlow);
        return h;
    }

    h = h.u(sd_wedge(p, V3(0.10, 0.0, tz), V3(0.36, 0.34, 0.16), 0.12, 0.08, 0.08, 0.022), Mat::HullLight);
    h = h.u(sd_box(p, V3(0.08, 0.0, tz + 0.16), V3(0.22, 0.22, 0.028), 0.008), Mat::TeamBright);
    // Thick stubby heat-shrouded twin-pipe flamethrower projector!
    h = h.u(sd_cyl_x(p, V3(0.62, 0.0, tz + 0.01), 0.085, 0.26), Mat::ArmorTrim);
    h = h.u(sd_cyl_x(p, V3(0.86, 0.0, tz + 0.01), 0.068, 0.14), Mat::CopperMuzzle);
    h = h.u(sd_cyl_x(p, V3(0.66, 0.0, tz - 0.08), 0.040, 0.24), Mat::RustOxide);
    // Flickering furnace-orange pilot igniter flame at nozzle tip!
    let fl_r = if anim.is_multiple_of(2) { 0.092 } else { 0.068 };
    h = h.u(sd_sphere(p, V3(1.04, 0.0, tz + 0.02), fl_r), Mat::FactionGlow);
    h = h.u(sd_sphere(p, V3(1.10, 0.0, tz + 0.04), fl_r * 0.62), Mat::GlowHeadlight);
    h
}

/// CHASSIS_VEH_DRILL (19): ICONIC CONICAL ROTATING MINING-DRILL NOSE APC (Mole Subterranean)!
fn sdf_veh_drill(p: V3, anim: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    h = add_tracks(h, p, 0.90, 0.48, 0.19, FAC_FERRUM);
    // Heavy riveted cylindrical-bevel burrowing hull
    h = h.u(sd_wedge(p, V3(-0.18, 0.0, hz + 0.22), V3(0.84, 0.45, 0.22), 0.16, 0.08, 0.10, 0.028), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(-0.24, 0.0, hz + 0.42), V3(0.58, 0.34, 0.055), 0.08, 0.04, 0.06, 0.012), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.26, 0.0, hz + 0.47), V3(0.32, 0.22, 0.024), 0.008), Mat::TeamBright);

    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(-0.22, s * 0.44, hz + 0.28), V3(0.58, 0.042, 0.055), 0.008), Mat::TeamMain);
        // Heavy upright rear exhaust stacks
        h = h.u(sd_cyl_z(p, V3(-0.88, s * 0.34, hz + 0.44), 0.052, 0.24), Mat::RustOxide);
        h = h.u(sd_cyl_z(p, V3(-0.88, s * 0.34, hz + 0.66), 0.064, 0.026), Mat::CopperMuzzle);
    }

    // Thick hazard-striped armored drill collar ring!
    let col_haz = if (fast_floor((p.1 + p.2) * 14.0) & 1) == 0 { Mat::HazardYellow } else { Mat::ArmorTrim };
    h = h.u(sd_cyl_x(p, V3(0.58, 0.0, hz + 0.22), 0.38, 0.10), col_haz);

    // ICONIC GIANT CONICAL SPIRAL-FLUTED ROTATING MINING DRILL NOSE!
    if box_bound(p, V3(1.16, 0.0, hz + 0.22), V3(0.64, 0.44, 0.44)) < h.d {
        let base_p = V3(0.66, 0.0, hz + 0.22);
        let tip_p = V3(1.66, 0.0, hz + 0.22);
        // Solid heavy tapering metal auger cone
        let cone_d = sd_taper_cap(p, base_p, tip_p, 0.34, 0.032);
        // Spiral auger ridges wrapping around the cone (rotating between anim 0 & 1!)
        let dx = (p.0 - base_p.0).clamp(0.0, 1.0);
        let dy = p.1;
        let dz = p.2 - base_p.2;
        let ang = dz.atan2(dy) + dx * 10.5 + if anim % 2 == 1 { PI * 0.5 } else { 0.0 };
        let ridge = (ang * 2.0).sin() * 0.036 * (1.0 - dx * 0.65);
        let drill_mat = if (ang * 2.0).sin() > 0.35 {
            Mat::ChromePiston
        } else if dx > 0.72 {
            Mat::FactionGlow // Red-hot friction-heated drill tip!
        } else {
            Mat::WeaponMetal
        };
        h = h.u(cone_d - ridge, drill_mat);
    }
    h
}

// ============================================================================
// 4. ARTILLERY & AA/EW: MORTAR (23), SPH (24), MLRS (25),
//    AA_RADAR (26), AA_SAM (27), VEH_EW (28)
// ============================================================================

/// CHASSIS_ART_MORTAR (23):
///   - [23] MRT (Whisper 81mm Mortar): Open-top armored mortar bay w/ angled central silver mortar tube!
///   - [25] SMK (Shroud Smoke-Rig): Bank of 6 angled dual-row smoke-canister launcher tubes + rear cyan aerosol tank drums!
fn sdf_art_mortar(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    if unit_id == UID_AEG_SMK {
        // ---- [25] SMK (SHROUD SMOKE-RIG): Bank of 6 angled dual-row smoke launcher tubes + rear cyan aerosol tank drums! ----
        for s in [-1.0f32, 1.0] {
            if box_bound(p, V3(0.0, s * 0.44, 0.19), V3(0.86, 0.16, 0.22)) < h.d {
                for ax in [-0.62f32, -0.04, 0.56] {
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.42, 0.17), 0.175, 0.084), Mat::RubberDark);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.45, 0.17), 0.092, 0.060), Mat::HullLight);
                }
            }
        }
        // Closed armored chemical flatbed carrier + forward cab
        h = h.u(sd_wedge(p, V3(0.04, 0.0, hz + 0.14), V3(0.94, 0.45, 0.14), 0.24, 0.06, 0.06, 0.022), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.64, 0.0, hz + 0.30), V3(0.28, 0.36, 0.14), 0.14, 0.04, 0.04, 0.018), Mat::HullLight);
        h = h.u(sd_box(p, V3(0.84, 0.0, hz + 0.32), V3(0.048, 0.24, 0.048), 0.006), Mat::GlowCyan);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.06, s * 0.43, hz + 0.22), V3(0.66, 0.038, 0.040), 0.006), Mat::TeamMain);
        }

        // ICONIC TWIN LARGE PRESSURIZED CYAN AEROSOL TANK DRUMS mounted prominently on rear deck!
        if box_bound(p, V3(-0.56, 0.0, hz + 0.50), V3(0.46, 0.54, 0.30)) < h.d {
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_cyl_x(p, V3(-0.56, s * 0.24, hz + 0.50), 0.175, 0.30), Mat::GlowCyan);
                h = h.u(sd_sphere(p, V3(-0.26, s * 0.24, hz + 0.50), 0.165), Mat::TitaniumBright);
                h = h.u(sd_sphere(p, V3(-0.86, s * 0.24, hz + 0.50), 0.165), Mat::TitaniumBright);
                for bx in [-0.70f32, -0.56, -0.42] {
                    h = h.u(sd_cyl_x(p, V3(bx, s * 0.24, hz + 0.50), 0.192, 0.026), Mat::ArmorTrim);
                }
            }
        }

        // ICONIC BANK OF 6 ANGLED DUAL-ROW SMOKE-CANISTER LAUNCHER TUBES rising mid-deck!
        if box_bound(p, V3(0.14, 0.0, hz + 0.68), V3(0.64, 0.54, 0.52)) < h.d {
            h = h.u(sd_box(p, V3(0.06, 0.0, hz + 0.36), V3(0.24, 0.38, 0.10), 0.014), Mat::ArmorTrim);
            // Tilted 38 deg upward dual-row x 3-wide rack of 6 thick flared smoke-canister launcher tubes!
            let sp = p.sub(V3(0.12, 0.0, hz + 0.62)).rot_y(0.788, -0.616);
            h = h.u(sd_box(sp, V3(-0.08, 0.0, 0.0), V3(0.16, 0.42, 0.18), 0.012), Mat::HullLight);
            for iy in [-0.28f32, 0.0, 0.28] {
                for iz in [-0.11f32, 0.11] {
                    h = h.u(sd_cyl_x(sp, V3(0.16, iy, iz), 0.078, 0.34), Mat::TitaniumBright);
                    h = h.u(sd_cyl_x(sp, V3(0.50, iy, iz), 0.092, 0.036), Mat::ArmorTrim);
                    h = h.u(sd_sphere(sp, V3(0.54, iy, iz), 0.062), Mat::GlowCyan);
                }
            }
        }
        return h;
    }

    // Standard [23] MRT (Whisper 81mm Mortar), [54] Sledge, [83] Stinger: Open-top rear mortar bay + angled silver mortar tube!
    if faction == FAC_FERRUM {
        h = add_tracks(h, p, 0.86, 0.45, 0.18, faction);
    } else {
        for s in [-1.0f32, 1.0] {
            if box_bound(p, V3(0.0, s * 0.42, 0.19), V3(0.76, 0.15, 0.21)) < h.d {
                for ax in [-0.54f32, 0.0, 0.54] {
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.40, 0.17), 0.17, 0.082), Mat::RubberDark);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.43, 0.17), 0.088, 0.058), Mat::HullLight);
                }
            }
        }
    }

    let mut hull = Hit::far();
    hull = hull.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.19), V3(0.88, 0.44, 0.20), 0.28, 0.06, 0.08, 0.022), Mat::HullMid);
    hull = hull.sub_d(sd_box(p, V3(-0.32, 0.0, hz + 0.34), V3(0.36, 0.27, 0.16), 0.012));
    h = h.u(hull.d, hull.m);

    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(-0.32, s * 0.37, hz + 0.46), V3(0.36, 0.036, 0.095), 0.008), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.06, s * 0.41, hz + 0.28), V3(0.56, 0.040, 0.042), 0.006), Mat::TeamMain);
    }
    h = h.u(sd_box(p, V3(0.62, 0.0, hz + 0.28), V3(0.06, 0.24, 0.044), 0.008), Mat::FactionGlow);

    // Angled central silver/steel mortar tube rising steeply out of open bay!
    if box_bound(p, V3(-0.18, 0.0, hz + 0.62), V3(0.50, 0.26, 0.54)) < h.d {
        let base_m = V3(-0.46, 0.0, hz + 0.24);
        let tip_m = V3(0.06, 0.0, hz + 1.06);
        h = h.u(sd_cyl_z(p, base_m, 0.18, 0.060), Mat::ArmorTrim);
        h = h.u(sd_capsule(p, base_m, tip_m, 0.088), if unit_id == UID_AEG_MRT { Mat::ChromePiston } else { Mat::WeaponMetal });
        h = h.u(sd_capsule(p, base_m.add(V3(0.14, 0.0, 0.08)), tip_m.add(V3(-0.10, 0.0, -0.22)), 0.032), Mat::ArmorTrim);
        h = h.u(sd_sphere(p, tip_m, 0.105), Mat::CopperMuzzle);
    }
    h = add_faction_vehicle_trim(h, p, -0.86, 0.40, hz + 0.36, faction);
    h
}

/// CHASSIS_ART_SPH (24):
///   - [24] SPH (Verdict 155mm SPH): Heavy tracked howitzer hull w/ rear recoil spades!
///   - [26] CBR (Lance Counter-Batt): Sleeker wheeled 8x8 shoot-and-scoot chassis w/ deployed side stabilizer outriggers & forward radar electronics pod!
fn sdf_art_sph_hull(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    if unit_id == UID_AEG_CBR {
        // ---- [26] CBR (LANCE COUNTER-BATT): High-mobility 8x8 wheeled hull w/ wide deployed stabilizer outrigger jacks! ----
        for s in [-1.0f32, 1.0] {
            if box_bound(p, V3(0.0, s * 0.46, 0.19), V3(0.96, 0.16, 0.22)) < h.d {
                for ax in [-0.74f32, -0.24, 0.26, 0.76] {
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.44, 0.18), 0.18, 0.084), Mat::RubberDark);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.47, 0.18), 0.092, 0.062), Mat::HullLight);
                }
            }
            // Wide deployed rear-flank hydraulic stabilizer outrigger legs!
            h = h.u(sd_capsule(p, V3(-0.56, s * 0.40, hz + 0.16), V3(-0.62, s * 0.80, 0.08), 0.056), Mat::ChromePiston);
            h = h.u(sd_box(p, V3(-0.62, s * 0.82, 0.06), V3(0.14, 0.12, 0.055), 0.010), Mat::HazardYellow);
            h = h.u(sd_box(p, V3(0.08, s * 0.44, hz + 0.28), V3(0.76, 0.038, 0.042), 0.006), Mat::TeamMain);
        }
        // Sleeker armored cab forward + radar signal-processing blister on bow
        h = h.u(sd_wedge(p, V3(0.04, 0.0, hz + 0.16), V3(1.02, 0.42, 0.16), 0.30, 0.06, 0.06, 0.022), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.68, 0.0, hz + 0.34), V3(0.30, 0.36, 0.14), 0.14, 0.04, 0.05, 0.018), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.92, 0.0, hz + 0.34), V3(0.055, 0.26, 0.052), 0.006), Mat::FactionGlow);
        return h;
    }

    if unit_id == UID_FER_PION {
        // ---- [117] PION (COLOSSUS 203MM SPH): Massive Long Tracked 2S7 Pion Hull w/ GIANT REAR HYDRAULIC RECOIL DOZER SPADE! ----
        h = add_tracks(h, p, 1.12, 0.52, 0.20, faction);
        h = h.u(sd_wedge(p, V3(0.12, 0.0, hz + 0.16), V3(1.06, 0.46, 0.17), 0.24, 0.06, 0.06, 0.022), Mat::HullMid);
        // Tall armored forward crew cabin at bow!
        h = h.u(sd_wedge(p, V3(0.76, 0.0, hz + 0.42), V3(0.32, 0.42, 0.18), 0.12, 0.04, 0.04, 0.018), Mat::HullLight);
        h = h.u(sd_box(p, V3(1.04, 0.0, hz + 0.44), V3(0.045, 0.30, 0.062), 0.006), Mat::FactionGlow);
        // HUGE REAR ANCHOR RECOIL SPADE dug into earth behind tracks!
        let haz_sp = if (fast_floor(p.1 * 14.0) & 1) == 0 { Mat::HazardYellow } else { Mat::ArmorTrim };
        h = h.u(sd_wedge(p, V3(-1.20, 0.0, 0.22), V3(0.16, 0.60, 0.22), 0.06, 0.06, 0.04, 0.014), haz_sp);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.08, s * 0.48, hz + 0.30), V3(0.76, 0.042, 0.042), 0.006), Mat::TeamMain);
        }
        return h;
    }

    if unit_id == UID_CHM_RPR {
        // ---- [133] RPR (REAPER 155MM SPH): Sleek 6x6 Obsidian Stealth Artillery Carrier w/ Stabilizer Claws! ----
        for s in [-1.0f32, 1.0] {
            for ax in [-0.60f32, 0.0, 0.60] {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.44, 0.18), 0.18, 0.084), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.47, 0.18), 0.094, 0.062), Mat::HullLight);
            }
            h = h.u(sd_taper_cap(p, V3(-0.68, s * 0.40, hz + 0.12), V3(-0.92, s * 0.72, 0.05), 0.055, 0.022), Mat::FactionTrim);
            h = h.u(sd_box(p, V3(0.04, s * 0.44, hz + 0.28), V3(0.72, 0.040, 0.040), 0.006), Mat::TeamMain);
        }
        h = h.u(sd_wedge(p, V3(0.04, 0.0, hz + 0.17), V3(1.02, 0.42, 0.16), 0.36, 0.12, 0.08, 0.022), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.84, 0.0, hz + 0.24), V3(0.05, 0.26, 0.048), 0.006), Mat::FactionGlow);
        return h;
    }

    // Standard [24] SPH & [55] Vulcan tracked SPH hull
    h = add_tracks(h, p, 1.06, 0.50, 0.20, faction);
    h = h.u(sd_wedge(p, V3(0.04, 0.0, hz + 0.16), V3(1.06, 0.46, 0.17), 0.28, 0.06, 0.06, 0.022), Mat::HullMid);
    h = h.u(sd_box(p, V3(0.56, 0.0, hz + 0.32), V3(0.32, 0.38, 0.04), 0.010), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(0.84, 0.18, hz + 0.24), V3(0.055, 0.14, 0.044), 0.006), Mat::FactionGlow);
    h = h.u(sd_capsule(p, V3(0.92, -0.12, hz + 0.32), V3(0.92, 0.12, hz + 0.32), 0.028), Mat::HazardYellow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.06, s * 0.46, hz + 0.28), V3(0.76, 0.040, 0.038), 0.006), Mat::TeamMain);
        h = h.u(sd_wedge(p, V3(-1.08, s * 0.28, 0.16), V3(0.10, 0.15, 0.14), 0.04, 0.04, 0.02, 0.012), Mat::ArmorTrim);
    }
    h
}

/// CHASSIS_ART_SPH (24): Turret
///   - [24] SPH (Verdict 155mm SPH): Heavy rear box turret + single extra-long steeply elevated 155mm howitzer barrel!
///   - [26] CBR (Lance Counter-Batt): Sleeker automated turret + TALL DEPLOYED RECTANGULAR FIRE-FINDER RADAR ARRAY on turret rear + TWIN RAPID PRECISION TUBES!
fn sdf_art_sph_turret(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();

    if unit_id == UID_AEG_CBR {
        // ---- [26] CBR (LANCE COUNTER-BATT): Sleeker automated turret + tall rectangular fire-finder radar array + twin rapid precision tubes! ----
        let tz = 0.66;
        // Sleeker low-profile unmanned automated turret housing
        h = h.u(sd_wedge(p, V3(-0.24, 0.0, tz), V3(0.46, 0.36, 0.18), 0.16, 0.08, 0.08, 0.020), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.24, 0.0, tz + 0.17), V3(0.28, 0.26, 0.030), 0.008), Mat::TeamBright);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.24, s * 0.36, tz + 0.02), V3(0.32, 0.038, 0.075), 0.006), Mat::TeamMain);
        }

        // ICONIC TALL DEPLOYED RECTANGULAR FIRE-FINDER COUNTER-BATTERY PHASED-ARRAY RADAR ON TURRET REAR!
        if box_bound(p, V3(-0.60, 0.0, tz + 0.68), V3(0.46, 0.56, 0.64)) < h.d {
            // Hydraulic mast struts hoisting the giant rectangular fire-finder radar slab!
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_capsule(p, V3(-0.54, s * 0.22, tz + 0.12), V3(-0.62, s * 0.24, tz + 0.68), 0.036), Mat::ChromePiston);
            }
            // Angled (~18 deg) tall wide rectangular phased-array fire-finder radar panel!
            let rp = p.sub(V3(-0.62, 0.0, tz + 0.78)).rot_y(0.95, -0.31);
            h = h.u(sd_box(rp, V3(-0.04, 0.0, 0.0), V3(0.065, 0.44, 0.32), 0.016), Mat::TitaniumBright);
            // Glowing cyan active phased-array radar grid face!
            h = h.u(sd_box(rp, V3(0.035, 0.0, 0.0), V3(0.024, 0.36, 0.24), 0.006), Mat::FactionGlow);
            // Horizontal & vertical dark phased-array emitter ribs across the glowing face
            for gy in [-0.22f32, 0.0, 0.22] {
                h = h.u(sd_box(rp, V3(0.056, gy, 0.0), V3(0.014, 0.018, 0.24), 0.003), Mat::ArmorTrim);
            }
            h = h.u(sd_box(rp, V3(0.056, 0.0, 0.0), V3(0.014, 0.36, 0.020), 0.003), Mat::ArmorTrim);
        }

        // ICONIC TWIN RAPID PRECISION COUNTER-BATTERY ARTILLERY TUBES (side-by-side elevated barrels!)
        if box_bound(p, V3(0.76, 0.0, tz + 0.34), V3(0.84, 0.34, 0.48)) < h.d {
            h = h.u(sd_box(p, V3(0.18, 0.0, tz + 0.04), V3(0.18, 0.24, 0.10), 0.012), Mat::ArmorTrim);
            for s in [-1.0f32, 1.0] {
                let bs = V3(0.20, s * 0.135, tz + 0.06);
                let be = V3(1.42, s * 0.135, tz + 0.66);
                h = h.u(sd_capsule(p, bs, be, 0.040), Mat::WeaponMetal);
                h = h.u(sd_capsule(p, bs.add(V3(0.32, 0.0, 0.16)), be.sub(V3(0.24, 0.0, 0.12)), 0.026), Mat::FactionGlow);
                h = h.u(sd_sphere(p, be, 0.058), Mat::CopperMuzzle);
            }
        }
        return h;
    }

    if unit_id == UID_FER_PION {
        // ---- [117] PION (COLOSSUS 203MM SPH): OPEN-MOUNT SUPER-HEAVY 203MM SIEGE CANNON (NO enclosed box turret!) ----
        let tz = 0.66;
        // Open rear hydraulic gun cradle & breech mechanism!
        h = h.u(sd_cyl_z(p, V3(-0.46, 0.0, tz - 0.04), 0.34, 0.14), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(-0.46, 0.0, tz + 0.12), V3(0.28, 0.32, 0.14), 0.016), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.46, 0.0, tz + 0.26), V3(0.18, 0.22, 0.026), 0.006), Mat::TeamBright);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_capsule(p, V3(-0.46, s * 0.24, tz + 0.04), V3(-0.08, s * 0.24, tz + 0.42), 0.068), Mat::ChromePiston);
        }
        // GARGANTUAN THICK 203MM SUPER-HEAVY SIEGE BARREL stretching across the whole chassis!
        let bs = V3(-0.44, 0.0, tz + 0.16);
        let be = V3(1.48, 0.0, tz + 0.96);
        h = h.u(sd_capsule(p, bs, bs.add(V3(0.62, 0.0, 0.26)), 0.145), Mat::ArmorTrim);
        h = h.u(sd_capsule(p, bs, be, 0.082), Mat::WeaponMetal);
        h = h.u(sd_capsule(p, be.sub(V3(0.10, 0.0, 0.04)), be.add(V3(0.14, 0.0, 0.06)), 0.125), Mat::CopperMuzzle);
        return h;
    }

    if unit_id == UID_CHM_RPR {
        // ---- [133] RPR (REAPER 155MM SPH): Sleek Angular Obsidian Turret + SPLIT TWIN-RAIL ELECTROMAGNETIC HOWITZER! ----
        let tz = 0.68;
        h = h.u(sd_wedge(p, V3(-0.28, 0.0, tz), V3(0.50, 0.38, 0.20), 0.22, 0.12, 0.10, 0.020), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.30, 0.0, tz + 0.20), V3(0.28, 0.22, 0.026), 0.006), Mat::TeamBright);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(-0.48, s * 0.28, tz + 0.12), V3(-0.88, s * 0.44, tz + 0.44), 0.056, 0.012), Mat::FactionTrim);
            // Split parallel electromagnetic accelerator rail beams flanking glowing plasma channel!
            let rs = V3(0.14, s * 0.095, tz + 0.06);
            let re = V3(1.50, s * 0.095, tz + 0.72);
            h = h.u(sd_capsule(p, rs, re, 0.040), Mat::WeaponMetal);
            h = h.u(sd_capsule(p, rs.add(V3(0.24, 0.0, 0.12)), re.sub(V3(0.16, 0.0, 0.08)), 0.024), Mat::FactionGlow);
        }
        return h;
    }

    // Standard [24] SPH (Verdict 155mm SPH) & [55] Vulcan: Massive rear box turret + single extra-long 155mm howitzer barrel!
    let tz = 0.72;
    h = h.u(sd_wedge(p, V3(-0.34, 0.0, tz), V3(0.54, 0.44, 0.28), 0.12, 0.06, 0.06, 0.024), Mat::HullLight);
    h = h.u(sd_box(p, V3(-0.36, 0.0, tz + 0.26), V3(0.42, 0.34, 0.045), 0.012), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.38, 0.0, tz + 0.305), V3(0.28, 0.24, 0.022), 0.006), Mat::TeamBright);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(-0.34, s * 0.43, tz + 0.04), V3(0.38, 0.040, 0.095), 0.008), Mat::TeamMain);
    }
    if faction == FAC_AEGIS {
        h = h.u(sd_cyl_z(p, V3(-0.56, 0.18, tz + 0.36), 0.10, 0.08), Mat::ArmorTrim);
        h = h.u(sd_sphere(p, V3(-0.56, 0.18, tz + 0.45), 0.075), Mat::FactionGlow);
    } else {
        h = h.u(sd_box(p, V3(-0.88, 0.0, tz + 0.06), V3(0.10, 0.32, 0.18), 0.012), Mat::RustOxide);
    }

    let b_start = V3(0.14, 0.0, tz + 0.02);
    let b_end   = V3(1.56, 0.0, tz + 0.70);
    if box_bound(p, V3(0.84, 0.0, tz + 0.36), V3(0.88, 0.20, 0.48)) < h.d {
        h = h.u(sd_capsule(p, V3(0.06, 0.0, tz - 0.02), V3(0.46, 0.0, tz + 0.16), 0.115), Mat::ArmorTrim);
        h = h.u(sd_capsule(p, b_start, b_end, 0.052), Mat::WeaponMetal);
        let mid_b = b_start.add(b_end).mul(0.5);
        h = h.u(sd_capsule(p, mid_b.sub(V3(0.12, 0.0, 0.06)), mid_b.add(V3(0.12, 0.0, 0.06)), 0.078), Mat::HullMid);
        h = h.u(sd_capsule(p, b_end.sub(V3(0.04, 0.0, 0.02)), b_end.add(V3(0.12, 0.0, 0.06)), 0.092), Mat::CopperMuzzle);
        h = h.u(sd_sphere(p, b_start.add(V3(0.32, 0.0, 0.22)), 0.032), Mat::FactionGlow);
    }
    h
}

/// CHASSIS_ART_MLRS (25): 4 Distinct MLRS / Siege-Rocket Archetypes!
///   - [56] MLRS (Brimstone 220 MLRS): 8x8 wheeled armored truck chassis w/ high tilted rectangular 12-tube rocket rack!
///   - [57] TOS  (Smelter TOS-Rocket): Heavy tracked MBT chassis w/ front dozer blade + armored boxy furnace-orange thermobaric rocket block!
///   - [84] VNM  (Venom Toxin Arty):   Armored hover/tracked chemical launcher w/ 3 glowing bio-green/toxic-magenta chemical reagent cylinders + hooded dispersal mortar!
///   - [85] SHK  (Shriek Panic-MLRS):  Agile 6x6 chassis w/ high-angled splayed double-wing acoustic/rocket pods & horned siren baffles!
fn sdf_art_mlrs(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    // ---- [103] GMLR (ARROWHEAD GMLRS): Tracked NATO M270 Armored Carrier + Wide Twin-6 Rectangular Guided Rocket Pod! ----
    if unit_id == UID_AEG_GMLR {
        h = add_tracks(h, p, 1.02, 0.50, 0.20, faction);
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.16), V3(1.02, 0.46, 0.16), 0.22, 0.08, 0.06, 0.022), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.72, 0.0, hz + 0.36), V3(0.30, 0.42, 0.16), 0.10, 0.04, 0.04, 0.016), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.98, 0.0, hz + 0.38), V3(0.045, 0.32, 0.056), 0.006), Mat::GlowCyan);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.0, s * 0.47, hz + 0.26), V3(0.72, 0.040, 0.040), 0.006), Mat::TeamMain);
        }
        // Iconic wide boxy NATO M270 armored twin-6-pack GMLRS launcher cage tilted 35 deg upward!
        let lp = p.sub(V3(-0.24, 0.0, hz + 0.68)).rot_y(0.819, -0.574);
        h = h.u(sd_box(lp, V3(0.0, 0.0, 0.0), V3(0.56, 0.48, 0.24), 0.020), Mat::HullLight);
        h = h.u(sd_box(lp, V3(0.0, 0.0, 0.24), V3(0.38, 0.34, 0.032), 0.008), Mat::TeamBright);
        for iy in [-0.30f32, -0.10, 0.10, 0.30] {
            for iz in [-0.10f32, 0.10] {
                h = h.u(sd_box(lp, V3(0.57, iy, iz), V3(0.035, 0.070, 0.070), 0.006), Mat::GlowCyan);
            }
        }
        return h;
    }

    // ---- [56] MLRS (BRIMSTONE 220 MLRS): 8x8 Wheeled Armored Truck Chassis + High Tilted 12-Tube Rocket Rack! ----
    if unit_id == UID_FER_MLRS {
        // Heavy 8x8 armored military missile truck (4 huge pairs of wheels, distinct tall forward truck cab!)
        h = h.u(sd_box(p, V3(0.0, 0.0, hz + 0.06), V3(1.06, 0.36, 0.08), 0.016), Mat::ArmorTrim);
        for s in [-1.0f32, 1.0] {
            if box_bound(p, V3(0.0, s * 0.44, 0.20), V3(0.98, 0.16, 0.22)) < h.d {
                for ax in [-0.74f32, -0.26, 0.24, 0.74] {
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.43, 0.19), 0.19, 0.086), Mat::RubberDark);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.46, 0.19), 0.098, 0.062), Mat::HullLight);
                }
            }
            h = h.u(sd_box(p, V3(-0.18, s * 0.42, hz + 0.22), V3(0.76, 0.036, 0.044), 0.006), Mat::TeamMain);
        }
        // Tall blocky forward Ural/MAZ armored missile truck cab clearly separated from rear rack!
        h = h.u(sd_wedge(p, V3(0.76, 0.0, hz + 0.36), V3(0.32, 0.40, 0.24), 0.08, 0.04, 0.04, 0.020), Mat::HullMid);
        h = h.u(sd_box(p, V3(1.02, 0.0, hz + 0.40), V3(0.048, 0.32, 0.085), 0.008), Mat::FactionGlow);
        h = h.u(sd_box(p, V3(1.06, 0.0, hz + 0.14), V3(0.065, 0.42, 0.075), 0.008), Mat::HazardYellow);

        // High steeply tilted (~40 deg) long rectangular 12-tube rocket launcher rack!
        if box_bound(p, V3(-0.34, 0.0, hz + 0.78), V3(0.84, 0.50, 0.60)) < h.d {
            h = h.u(sd_cyl_z(p, V3(-0.46, 0.0, hz + 0.32), 0.24, 0.14), Mat::ArmorTrim);
            h = h.u(sd_capsule(p, V3(-0.14, 0.0, hz + 0.28), V3(0.04, 0.0, hz + 0.74), 0.045), Mat::ChromePiston);
            let rp = p.sub(V3(-0.32, 0.0, hz + 0.76)).rot_y(0.766, -0.643);
            h = h.u(sd_box(rp, V3(0.0, 0.0, 0.0), V3(0.64, 0.36, 0.22), 0.020), Mat::HullLight);
            h = h.u(sd_box(rp, V3(0.0, 0.0, 0.23), V3(0.50, 0.28, 0.026), 0.008), Mat::TitaniumBright);
            h = h.u(sd_box(rp, V3(-0.04, 0.0, 0.26), V3(0.32, 0.20, 0.018), 0.005), Mat::TeamBright);
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_box(rp, V3(0.22, s * 0.37, 0.0), V3(0.14, 0.024, 0.20), 0.006), Mat::HazardYellow);
            }
            // 4x3 grid of 12 glowing rocket warheads!
            h = h.u(sd_box(rp, V3(0.62, 0.0, 0.0), V3(0.036, 0.34, 0.20), 0.008), Mat::ArmorTrim);
            for iy in 0..4 {
                let ry = -0.225 + (iy as f32) * 0.15;
                for iz in 0..3 {
                    let rz = -0.11 + (iz as f32) * 0.11;
                    h = h.u(sd_cyl_x(rp, V3(0.66, ry, rz), 0.044, 0.055), Mat::FactionGlow);
                }
            }
        }
        return h;
    }

    // ---- [57] TOS (SMELTER TOS-ROCKET): Heavy Tracked MBT Chassis + Front Dozer Blade + Armored Boxy Furnace-Orange Thermobaric Block! ----
    if unit_id == UID_FER_TOS {
        // Heavy broad tracked MBT chassis (ZERO tall truck cab!)
        h = add_tracks(h, p, 1.02, 0.54, 0.21, FAC_FERRUM);
        h = h.u(sd_wedge(p, V3(-0.02, 0.0, hz + 0.17), V3(1.02, 0.50, 0.18), 0.28, 0.08, 0.06, 0.024), Mat::HullMid);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.02, s * 0.50, hz + 0.30), V3(0.70, 0.046, 0.042), 0.006), Mat::TeamMain);
            // Twin rear furnace exhaust stacks
            h = h.u(sd_cyl_z(p, V3(-0.92, s * 0.36, hz + 0.44), 0.062, 0.24), Mat::RustOxide);
            h = h.u(sd_cyl_z(p, V3(-0.92, s * 0.36, hz + 0.67), 0.076, 0.028), Mat::CopperMuzzle);
        }
        // ICONIC MASSIVE CURVED FRONT DOZER BLADE WITH HAZARD STRIPES!
        let doz_haz = if (fast_floor((p.1 + p.2 * 0.8) * 14.0) & 1) == 0 { Mat::HazardYellow } else { Mat::ArmorTrim };
        h = h.u(sd_wedge(p, V3(1.24, 0.0, 0.26), V3(0.14, 0.68, 0.24), 0.06, 0.04, 0.04, 0.016), doz_haz);
        h = h.u(sd_box(p, V3(1.34, 0.0, 0.07), V3(0.072, 0.70, 0.048), 0.008), Mat::ChromePiston);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_capsule(p, V3(0.88, s * 0.38, 0.24), V3(1.20, s * 0.46, 0.20), 0.048), Mat::ArmorTrim);
        }
        // ICONIC CENTRAL SQUAT HEAVY-ARMORED BOXY FURNACE-ORANGE THERMOBARIC ROCKET BLOCK (TOS-1 BURATINO)!
        if box_bound(p, V3(0.02, 0.0, hz + 0.66), V3(0.68, 0.60, 0.48)) < h.d {
            h = h.u(sd_cyl_z(p, V3(-0.04, 0.0, hz + 0.36), 0.36, 0.10), Mat::ArmorTrim);
            // Low-angle (~20 deg) squat massive armored thermobaric turret block centered on MBT hull!
            let tp = p.sub(V3(0.0, 0.0, hz + 0.64)).rot_y(0.940, -0.342);
            h = h.u(sd_box(tp, V3(0.0, 0.0, 0.0), V3(0.48, 0.48, 0.28), 0.026), Mat::ArmorTrim);
            h = h.u(sd_box(tp, V3(0.0, 0.0, 0.26), V3(0.40, 0.40, 0.042), 0.010), Mat::HullLight);
            h = h.u(sd_box(tp, V3(-0.04, 0.0, 0.30), V3(0.26, 0.28, 0.022), 0.006), Mat::TeamBright);
            // Thick armored cheek ERA plates + furnace-orange glowing side vents!
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_box(tp, V3(0.04, s * 0.50, 0.0), V3(0.36, 0.050, 0.22), 0.010), Mat::RustOxide);
                h = h.u(sd_box(tp, V3(0.04, s * 0.54, 0.0), V3(0.24, 0.024, 0.12), 0.005), Mat::FactionGlow);
            }
            // Intense furnace-orange glowing front thermobaric rocket face (4x3 oversized glowing chambers!)
            h = h.u(sd_box(tp, V3(0.48, 0.0, 0.0), V3(0.040, 0.44, 0.24), 0.008), Mat::GlowOrange);
            for iy in 0..4 {
                let ry = -0.30 + (iy as f32) * 0.20;
                for iz in 0..3 {
                    let rz = -0.14 + (iz as f32) * 0.14;
                    h = h.u(sd_cyl_x(tp, V3(0.52, ry, rz), 0.056, 0.050), Mat::GlowHeadlight);
                }
            }
        }
        return h;
    }

    // ---- [84] VNM (VENOM TOXIN ARTY): Armored Hover/Tracked Chemical Launcher w/ 3 Glowing Bio-Green/Magenta Cylinders + Hooded Dispersal Mortar! ----
    if unit_id == UID_CHM_VNM {
        // Low armored flared Chimera hover-tracked chemical siege chassis
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz - 0.02), V3(1.02, 0.56, 0.12), 0.18, 0.14, 0.08, 0.032), Mat::RubberDark);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.14), V3(0.96, 0.48, 0.14), 0.24, 0.10, 0.08, 0.024), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.72, 0.0, hz + 0.26), V3(0.26, 0.34, 0.12), 0.14, 0.04, 0.06, 0.016), Mat::HullLight);
        h = h.u(sd_box(p, V3(0.92, 0.0, hz + 0.26), V3(0.048, 0.22, 0.046), 0.006), Mat::GlowBioGreen);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.02, s * 0.49, hz + 0.20), V3(0.68, 0.040, 0.040), 0.006), Mat::TeamMain);
            h = h.u(sd_taper_cap(p, V3(0.46, s * 0.36, hz + 0.14), V3(1.06, s * 0.24, hz + 0.12), 0.08, 0.022), Mat::FactionTrim);
        }

        // ICONIC 3 HUGE PRESSURIZED GLOWING BIO-GREEN & TOXIC-MAGENTA CHEMICAL REAGENT CYLINDERS!
        if box_bound(p, V3(-0.34, 0.0, hz + 0.50), V3(0.62, 0.58, 0.34)) < h.d {
            let tank_specs: [(f32, f32, Mat); 3] = [
                (-0.36, -0.30, Mat::GlowBioGreen),
                (-0.36,  0.30, Mat::GlowBioGreen),
                (-0.42,  0.00, Mat::FactionGlow), // Center elevated magenta reagent cylinder!
            ];
            for (i, &(tx, ty, mat)) in tank_specs.iter().enumerate() {
                let tz_c = hz + if i == 2 { 0.64 } else { 0.46 };
                h = h.u(sd_cyl_x(p, V3(tx, ty, tz_c), 0.155, 0.36), mat);
                h = h.u(sd_sphere(p, V3(tx + 0.36, ty, tz_c), 0.145), Mat::TitaniumBright);
                h = h.u(sd_sphere(p, V3(tx - 0.36, ty, tz_c), 0.145), Mat::TitaniumBright);
                for bx in [tx - 0.18, tx, tx + 0.18] {
                    h = h.u(sd_cyl_x(p, V3(bx, ty, tz_c), 0.172, 0.024), Mat::ArmorTrim);
                }
            }
        }

        // HOODED FORWARD-CANTED CHEMICAL DISPERSAL MORTAR CANNON rising above front-mid deck!
        if box_bound(p, V3(0.38, 0.0, hz + 0.72), V3(0.60, 0.32, 0.48)) < h.d {
            let base_v = V3(0.04, 0.0, hz + 0.56);
            let tip_v  = V3(0.72, 0.0, hz + 1.04);
            // Swept obsidian organic cowling hood over the dispersal cannon!
            h = h.u(sd_wedge(p, V3(0.18, 0.0, hz + 0.76), V3(0.30, 0.24, 0.18), 0.10, 0.08, 0.06, 0.018), Mat::HullDark);
            h = h.u(sd_box(p, V3(0.16, 0.0, hz + 0.94), V3(0.18, 0.16, 0.024), 0.006), Mat::TeamBright);
            h = h.u(sd_capsule(p, base_v, tip_v, 0.105), Mat::WeaponMetal);
            // Flared dripping bio-green chemical dispersion nozzle!
            h = h.u(sd_sphere(p, tip_v, 0.135), Mat::GlowBioGreen);
            h = h.u(sd_taper_cap(p, V3(0.06, 0.0, hz + 0.88), V3(-0.34, 0.0, hz + 1.12), 0.048, 0.012), Mat::FactionTrim);
        }
        return h;
    }

    // ---- [85] SHK (SHRIEK PANIC-MLRS): Agile 6x6 Carrier w/ SPLAYED DOUBLE-WING ACOUSTIC/ROCKET PODS + HORNED SIREN BAFFLES! ----
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(0.0, s * 0.44, 0.19), V3(0.84, 0.16, 0.22)) < h.d {
            for ax in [-0.58f32, -0.04, 0.52] {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.18, 0.086), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.45, 0.18), 0.094, 0.060), Mat::HullLight);
            }
        }
    }
    h = h.u(sd_wedge(p, V3(0.04, 0.0, hz + 0.16), V3(0.94, 0.42, 0.16), 0.28, 0.10, 0.08, 0.022), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(0.68, 0.0, hz + 0.30), V3(0.24, 0.32, 0.12), 0.14, 0.04, 0.06, 0.016), Mat::HullLight);
    h = h.u(sd_box(p, V3(0.86, 0.0, hz + 0.30), V3(0.045, 0.24, 0.046), 0.006), Mat::FactionGlow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.04, s * 0.42, hz + 0.24), V3(0.64, 0.036, 0.038), 0.006), Mat::TeamMain);
    }

    // ICONIC HIGH-ANGLED SPLAYED DOUBLE-WING ACOUSTIC/ROCKET LAUNCHER PODS + HORNED SIREN BAFFLES!
    if box_bound(p, V3(-0.22, 0.0, hz + 0.78), V3(0.78, 0.86, 0.64)) < h.d {
        // Central elevated hydraulic pedestal + central screaming horned acoustic siren baffle!
        h = h.u(sd_cyl_z(p, V3(-0.28, 0.0, hz + 0.42), 0.20, 0.16), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(-0.26, 0.0, hz + 0.62), V3(0.22, 0.20, 0.18), 0.016), Mat::HullDark);
        // Central forward-angled parabolic siren horn baffle!
        let hp = p.sub(V3(-0.10, 0.0, hz + 0.72)).rot_y(0.88, -0.47);
        let horn_o = sd_taper_cap(hp, V3(-0.14, 0.0, 0.0), V3(0.32, 0.0, 0.0), 0.08, 0.22);
        let horn_i = sd_sphere(hp, V3(0.42, 0.0, 0.0), 0.22);
        h = h.u(horn_o.max(-horn_i), Mat::FactionTrim);
        h = h.u(sd_sphere(hp, V3(0.24, 0.0, 0.0), 0.115), Mat::FactionGlow);
        // Twin dramatic wide SPLAYED WING ROCKET PODS canted outward in a predatory V-wing!
        for s in [-1.0f32, 1.0] {
            // Swept support arm reaching wide outward & upward!
            h = h.u(sd_capsule(p, V3(-0.28, s * 0.14, hz + 0.56), V3(-0.24, s * 0.56, hz + 0.74), 0.068), Mat::FactionTrim);
            // Tilted rocket pod wing rotated 38 deg upward & splayed wide on Y!
            let wp = p.sub(V3(-0.20, s * 0.58, hz + 0.82)).rot_y(0.788, -0.616);
            h = h.u(sd_box(wp, V3(0.0, 0.0, 0.0), V3(0.48, 0.18, 0.20), 0.018), Mat::HullLight);
            h = h.u(sd_box(wp, V3(0.0, s * 0.19, 0.0), V3(0.38, 0.028, 0.16), 0.006), Mat::TeamBright);
            // Horned siren spike fin crowning the outer wingtip!
            h = h.u(sd_taper_cap(wp, V3(-0.14, s * 0.16, 0.18), V3(-0.46, s * 0.34, 0.44), 0.056, 0.012), Mat::FactionTrim);
            // 2x3 glowing magenta shriek-rocket warhead noses per wing pod!
            for iy in [-0.08f32, 0.08] {
                for iz in [-0.10f32, 0.0, 0.10] {
                    h = h.u(sd_cyl_x(wp, V3(0.50, iy, iz), 0.044, 0.055), Mat::FactionGlow);
                }
            }
        }
    }
    let _ = faction;
    h
}

/// CHASSIS_AA_RADAR (26): Armored SPAAG Hull (Gepard / Shilka / Basilisk!)
fn sdf_aa_radar_hull(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;
    if faction == FAC_CHIMERA {
        for s in [-1.0f32, 1.0] {
            for ax in [-0.56f32, 0.0, 0.56] {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.18, 0.084), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.45, 0.18), 0.092, 0.060), Mat::HullLight);
            }
        }
    } else {
        h = add_tracks(h, p, 0.94, 0.48, 0.19, faction);
    }
    h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.17), V3(0.94, 0.45, 0.18), 0.28, 0.10, 0.08, 0.022), Mat::HullMid);
    h = h.u(sd_box(p, V3(0.76, 0.0, hz + 0.22), V3(0.055, 0.26, 0.044), 0.006), Mat::FactionGlow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.0, s * 0.45, hz + 0.28), V3(0.68, 0.040, 0.038), 0.006), Mat::TeamMain);
        h = h.u(sd_box(p, V3(0.88, s * 0.30, hz + 0.14), V3(0.040, 0.062, 0.036), 0.006), Mat::GlowHeadlight);
    }
    h = add_faction_vehicle_trim(h, p, -0.92, 0.44, hz + 0.34, faction);
    h
}

/// CHASSIS_AA_RADAR (26): TALL SPINNING CURVED RADAR DISH + TWIN/QUAD UPTURNED AA FLAK BARRELS!
fn sdf_aa_radar_turret(p: V3, faction: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.60;

    // Wide boxy SPAAG turret
    h = h.u(sd_wedge(p, V3(-0.04, 0.0, tz), V3(0.46, 0.38, 0.18), 0.12, 0.08, 0.06, 0.020), Mat::HullLight);
    h = h.u(sd_box(p, V3(-0.04, 0.0, tz + 0.17), V3(0.30, 0.26, 0.032), 0.008), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(0.04, 0.0, tz + 0.20), V3(0.16, 0.18, 0.018), 0.005), Mat::TeamBright);

    // ICONIC STEEPLY UPTURNED (~36 deg!) TWIN / QUAD AA FLAK BARRELS!
    if box_bound(p, V3(0.56, 0.0, tz + 0.30), V3(0.70, 0.56, 0.46)) < h.d {
        if faction == FAC_FERRUM {
            // SHREDDER QUAD-23MM (Shilka-style tight quad upturned barrels!)
            for gy in [-0.18f32, -0.06, 0.06, 0.18] {
                let a = V3(0.28, gy, tz + 0.04);
                let b = V3(1.12, gy, tz + 0.60);
                h = h.u(sd_capsule(p, a, b, 0.028), Mat::WeaponMetal);
                h = h.u(sd_sphere(p, b, 0.036), Mat::CopperMuzzle);
            }
            h = h.u(sd_box(p, V3(0.36, 0.0, tz + 0.06), V3(0.14, 0.26, 0.11), 0.012), Mat::ArmorTrim);
        } else {
            // AEGIS Halcyon Gepard twin flank 35mm pods OR Chimera Basilisk twin laser prisms!
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_box(p, V3(0.14, s * 0.44, tz + 0.04), V3(0.20, 0.11, 0.13), 0.014), Mat::ArmorTrim);
                let a = V3(0.24, s * 0.44, tz + 0.06);
                let b = V3(1.14, s * 0.44, tz + 0.66);
                h = h.u(sd_capsule(p, a, b, 0.038), Mat::WeaponMetal);
                h = h.u(sd_capsule(p, a.add(V3(0.18, 0.0, 0.12)), b.sub(V3(0.10, 0.0, 0.06)), 0.022), if faction == FAC_CHIMERA { Mat::FactionGlow } else { Mat::TitaniumBright });
                h = h.u(sd_sphere(p, b, 0.050), if faction == FAC_CHIMERA { Mat::FactionGlow } else { Mat::CopperMuzzle });
            }
        }
    }

    // ICONIC TALL ELEVATED CURVED SEARCH RADAR DISH TOWERING ON TURRET REAR!
    if box_bound(p, V3(-0.32, 0.0, tz + 0.56), V3(0.42, 0.48, 0.44)) < h.d {
        let mast_c = V3(-0.34, 0.0, tz + 0.36);
        h = h.u(sd_cyl_z(p, mast_c, 0.056, 0.22), Mat::ChromePiston);
        // Spin radar dish 45 deg between anim 0 & 1 so radar actively sweeps in battle!
        let (rc, rs) = if anim.is_multiple_of(2) { (0.94, 0.34) } else { (0.94, -0.34) };
        let dp = p.sub(V3(-0.34, 0.0, tz + 0.66)).rot_z(rc, rs);
        // Wide curved parabolic radar dish bar + central glowing feed horn!
        let dish_d = sd_box(dp, V3(-0.04, 0.0, 0.0), V3(0.055, 0.38, 0.15), 0.026);
        let dish_curve = sd_cyl_z(dp, V3(0.32, 0.0, 0.0), 0.34, 0.18);
        h = h.u(dish_d.max(-dish_curve), Mat::TitaniumBright);
        h = h.u(sd_box(dp, V3(0.01, 0.0, 0.0), V3(0.024, 0.30, 0.065), 0.008), Mat::FactionGlow);
        h = h.u(sd_capsule(dp, V3(-0.02, 0.0, 0.0), V3(0.18, 0.0, 0.02), 0.024), Mat::ArmorTrim);
        h = h.u(sd_sphere(dp, V3(0.20, 0.0, 0.02), 0.042), Mat::GlowOrange);
    }
    h
}

/// CHASSIS_AA_SAM (27): Armored SAM Missile Carrier Hull!
fn sdf_aa_sam_hull(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;
    if unit_id == UID_AEG_PTR {
        // ---- [104] PTR (PATRIOT-L): Heavy Extended 8x8 Strategic SAM Launcher Hull + Front Phased Radar Deck! ----
        for s in [-1.0f32, 1.0] {
            for ax in [-0.74f32, -0.24, 0.26, 0.76] {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.44, 0.18), 0.18, 0.084), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.47, 0.18), 0.094, 0.062), Mat::HullLight);
            }
            h = h.u(sd_box(p, V3(0.0, s * 0.46, hz + 0.28), V3(0.76, 0.042, 0.042), 0.006), Mat::TeamMain);
        }
        h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.17), V3(1.04, 0.44, 0.17), 0.24, 0.08, 0.06, 0.022), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.76, 0.0, hz + 0.36), V3(0.28, 0.38, 0.16), 0.10, 0.04, 0.04, 0.016), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.98, 0.0, hz + 0.36), V3(0.045, 0.28, 0.056), 0.006), Mat::GlowCyan);
        return h;
    }
    if unit_id == UID_FER_STR {
        // ---- [118] STR (ARROW-10 OPT-SAM): Compact Low Amphibious MT-LB Tracked Hull! ----
        h = add_tracks(h, p, 0.90, 0.45, 0.17, faction);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.14), V3(0.90, 0.42, 0.15), 0.24, 0.08, 0.06, 0.020), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.72, 0.0, hz + 0.20), V3(0.05, 0.26, 0.044), 0.006), Mat::FactionGlow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.0, s * 0.42, hz + 0.24), V3(0.62, 0.036, 0.036), 0.006), Mat::TeamMain);
        }
        return h;
    }
    if faction == FAC_FERRUM {
        h = add_tracks(h, p, 0.96, 0.50, 0.20, faction);
    } else {
        for s in [-1.0f32, 1.0] {
            for ax in [-0.58f32, -0.02, 0.54] {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.18, 0.084), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.45, 0.18), 0.092, 0.060), Mat::HullLight);
            }
        }
    }
    h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.16), V3(0.96, 0.46, 0.17), 0.30, 0.10, 0.08, 0.022), Mat::HullMid);
    h = h.u(sd_box(p, V3(0.76, 0.0, hz + 0.22), V3(0.055, 0.26, 0.044), 0.006), Mat::FactionGlow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.0, s * 0.46, hz + 0.26), V3(0.70, 0.040, 0.038), 0.006), Mat::TeamMain);
        h = h.u(sd_box(p, V3(0.90, s * 0.30, hz + 0.14), V3(0.040, 0.062, 0.036), 0.006), Mat::GlowHeadlight);
    }
    h = add_faction_vehicle_trim(h, p, -0.94, 0.44, hz + 0.32, faction);
    h
}

/// CHASSIS_AA_SAM (27): Turret (Distinct Optical SAM vs Strategic Radar SAMs!)
fn sdf_aa_sam_turret(p: V3, faction: u8, unit_id: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.58;

    if unit_id == UID_AEG_PTR {
        // ---- [104] PTR (PATRIOT-L RADAR SAM): Towering 4-Cell Rectangular Patriot Canister Pack + Canted Phased-Array Radar Slab! ----
        let mp = p.sub(V3(-0.26, 0.0, tz + 0.48)).rot_y(0.74, -0.67);
        for s in [-1.0f32, 1.0] {
            for dz in [-0.11f32, 0.11] {
                h = h.u(sd_box(mp, V3(0.04, s * 0.28, dz), V3(0.60, 0.11, 0.095), 0.012), Mat::TitaniumBright);
                h = h.u(sd_box(mp, V3(0.65, s * 0.28, dz), V3(0.035, 0.085, 0.075), 0.006), Mat::GlowCyan);
            }
        }
        // Tall octagonal canted Patriot engagement radar dish forward of canisters!
        let rp = p.sub(V3(0.32, 0.0, tz + 0.54)).rot_y(0.92, -0.39);
        h = h.u(sd_box(rp, V3(0.0, 0.0, 0.0), V3(0.06, 0.32, 0.26), 0.014), Mat::HullLight);
        h = h.u(sd_box(rp, V3(0.06, 0.0, 0.0), V3(0.024, 0.24, 0.19), 0.005), Mat::GlowCyan);
        return h;
    }

    if unit_id == UID_FER_STR {
        // ---- [118] STR (ARROW-10 OPT-SAM): Compact Boxy Strela-10 Turret w/ 4 Stubby Boxed IR Pods + Central Optical Dome! ----
        h = h.u(sd_box(p, V3(-0.12, 0.0, tz + 0.10), V3(0.24, 0.22, 0.14), 0.016), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.12, 0.0, tz + 0.25), V3(0.16, 0.16, 0.024), 0.006), Mat::TeamBright);
        h = h.u(sd_sphere(p, V3(0.06, 0.0, tz + 0.16), 0.105), Mat::GlowOrange);
        let mp = p.sub(V3(-0.12, 0.0, tz + 0.28)).rot_y(0.84, -0.54);
        for s in [-1.0f32, 1.0] {
            for dz in [-0.075f32, 0.075] {
                h = h.u(sd_box(mp, V3(0.04, s * 0.34, dz), V3(0.34, 0.075, 0.065), 0.010), Mat::CamoOlive);
                h = h.u(sd_box(mp, V3(0.39, s * 0.34, dz), V3(0.028, 0.055, 0.048), 0.005), Mat::HazardYellow);
            }
        }
        return h;
    }

    if unit_id == UID_CHM_GZE {
        // ---- [134] GZE (MEDUSA RADAR-SAM): Wide 6-Tube Fanned Crescent SAM Halo + Towering Glowing Magenta Radar-Eye Spire! ----
        h = h.u(sd_cyl_z(p, V3(-0.10, 0.0, tz + 0.10), 0.30, 0.14), Mat::HullDark);
        h = h.u(sd_cyl_z(p, V3(-0.10, 0.0, tz + 0.44), 0.075, 0.34), Mat::FactionTrim);
        h = h.u(sd_torus_z(p, V3(-0.10, 0.0, tz + 0.78), 0.24, 0.042), Mat::FactionGlow);
        h = h.u(sd_sphere(p, V3(-0.10, 0.0, tz + 0.78), 0.12), Mat::GlowMagenta);
        // Wide splayed 6-tube crescent obsidian SAM wings!
        let mp = p.sub(V3(-0.06, 0.0, tz + 0.34)).rot_y(0.76, -0.65);
        for my in [-0.48f32, -0.32, -0.18, 0.18, 0.32, 0.48] {
            let dz = (0.48 - my.abs()) * 0.35;
            h = h.u(sd_cyl_x(mp, V3(0.06, my, dz), 0.058, 0.48), Mat::HullMid);
            h = h.u(sd_sphere(mp, V3(0.55, my, dz), 0.056), Mat::FactionGlow);
        }
        return h;
    }

    // Compact low rotating launcher pedestal + central optical/IR tracking ball (ZERO tall radar dish!)
    h = h.u(sd_cyl_z(p, V3(-0.06, 0.0, tz), 0.30, 0.11), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(0.0, 0.0, tz + 0.14), V3(0.22, 0.18, 0.095), 0.014), Mat::HullLight);
    h = h.u(sd_box(p, V3(0.0, 0.0, tz + 0.24), V3(0.14, 0.14, 0.022), 0.005), Mat::TeamBright);
    h = h.u(sd_sphere(p, V3(0.20, 0.0, tz + 0.18), 0.088), Mat::ArmorTrim);
    h = h.u(sd_sphere(p, V3(0.27, 0.0, tz + 0.18), 0.044), Mat::FactionGlow);

    // ICONIC QUAD STEEPLY ANGLED (~40 deg upward!) LONG SAM MISSILE CANISTERS / MISSILES!
    if box_bound(p, V3(0.06, 0.0, tz + 0.44), V3(0.74, 0.62, 0.56)) < h.d {
        let mp = p.sub(V3(-0.04, 0.0, tz + 0.34)).rot_y(0.766, -0.643);
        // Crossbar arm holding the quad missile pods wide!
        h = h.u(sd_box(mp, V3(-0.04, 0.0, -0.02), V3(0.14, 0.48, 0.08), 0.012), Mat::ArmorTrim);
        if faction == FAC_FERRUM {
            // FERRUM PIKE (Buk/Kub): 4 HUGE exposed long conical SAM missiles on open rails!
            for my in [-0.36f32, -0.14, 0.14, 0.36] {
                h = h.u(sd_cyl_x(mp, V3(0.02, my, 0.06), 0.068, 0.48), Mat::TitaniumBright);
                h = h.u(sd_taper_cap(mp, V3(0.50, my, 0.06), V3(0.74, my, 0.06), 0.066, 0.014), Mat::FactionGlow);
                h = h.u(sd_box(mp, V3(-0.34, my, 0.06), V3(0.10, 0.12, 0.12), 0.006), Mat::HazardYellow);
            }
        } else {
            // AEGIS Optical SAM & CHIMERA Needle: Quad angled armored cylindrical/box canister tubes!
            for s in [-1.0f32, 1.0] {
                for &dz in &[-0.085f32, 0.105f32] {
                    let cy = s * 0.34;
                    h = h.u(sd_cyl_x(mp, V3(0.06, cy, dz), 0.082, 0.50), Mat::HullMid);
                    h = h.u(sd_cyl_x(mp, V3(0.58, cy, dz), 0.068, 0.045), Mat::FactionGlow);
                    h = h.u(sd_cyl_x(mp, V3(-0.44, cy, dz), 0.088, 0.035), Mat::ArmorTrim);
                }
                h = h.u(sd_box(mp, V3(0.06, s * 0.44, 0.01), V3(0.32, 0.022, 0.12), 0.005), Mat::TeamMain);
            }
        }
    }
    h
}

/// CHASSIS_VEH_EW (28, Vehicle):
///   - [48] HND (Hound Seismic GSR): Rugged tracked survey vehicle w/ REAR HYDRAULIC GROUND-THUMPER SEISMIC PILE + TALL RADAR MAST!
///   - [60] JAM (Static-Mill Jammer): Heavy armored vehicle topped by GIANT SPINNING INDUSTRIAL FARADAY CAGE / GLOWING ORANGE TESLA JAMMER SPIRE!
///   - [88] NTM (Chimera Nightmare): 6x6 Cyber-EW van w/ glowing magenta spiral jammer spire!
fn sdf_veh_ew(p: V3, faction: u8, unit_id: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    if unit_id == UID_FER_HND {
        // ---- [48] HND (HOUND SEISMIC GSR): Rugged tracked survey crawler w/ rear hydraulic ground-thumper seismic pile + tall radar mast! ----
        h = add_tracks(h, p, 0.86, 0.46, 0.19, FAC_FERRUM);
        // Forward-biased compact survey cab hull (leaving huge open rear bay for seismic pile-driver!)
        h = h.u(sd_wedge(p, V3(0.24, 0.0, hz + 0.20), V3(0.68, 0.43, 0.20), 0.24, 0.06, 0.06, 0.022), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.32, 0.0, hz + 0.40), V3(0.36, 0.32, 0.036), 0.008), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.84, 0.0, hz + 0.26), V3(0.055, 0.26, 0.052), 0.006), Mat::FactionGlow);
        h = h.u(sd_box(p, V3(0.92, 0.0, hz + 0.10), V3(0.060, 0.44, 0.065), 0.008), Mat::HazardYellow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.24, s * 0.43, hz + 0.28), V3(0.52, 0.042, 0.048), 0.008), Mat::TeamMain);
        }

        // ICONIC REAR HYDRAULIC GROUND-THUMPER SEISMIC PILE-DRIVER RIG!
        if box_bound(p, V3(-0.88, 0.0, 0.56), V3(0.46, 0.46, 0.58)) < h.d {
            let thump_z = if anim.is_multiple_of(2) { 0.0 } else { 0.16 };
            // Heavy rear A-frame gantry tower
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_capsule(p, V3(-0.46, s * 0.34, hz + 0.30), V3(-0.88, s * 0.22, hz + 0.96), 0.052), Mat::HazardYellow);
                h = h.u(sd_capsule(p, V3(-0.62, s * 0.38, hz + 0.10), V3(-0.88, s * 0.26, hz + 0.46), 0.044), Mat::ArmorTrim);
            }
            h = h.u(sd_box(p, V3(-0.88, 0.0, hz + 0.96), V3(0.14, 0.28, 0.085), 0.012), Mat::ArmorTrim);
            // Massive vertical hydraulic pile-driver thumper piston pounding the earth!
            h = h.u(sd_cyl_z(p, V3(-0.88, 0.0, 0.52 + thump_z * 0.5), 0.115, 0.42), Mat::ChromePiston);
            h = h.u(sd_cyl_z(p, V3(-0.88, 0.0, 0.12 + thump_z), 0.26, 0.095), Mat::HazardYellow);
            h = h.u(sd_cyl_z(p, V3(-0.88, 0.0, 0.04 + thump_z * 0.5), 0.32, 0.036), Mat::FactionGlow);
        }

        // ICONIC TALL OFFSET FOLDABLE GSR RADAR MAST rising cleanly over front-right cab!
        if box_bound(p, V3(0.24, 0.16, hz + 0.92), V3(0.38, 0.42, 0.58)) < h.d {
            h = h.u(sd_cyl_z(p, V3(0.24, 0.16, hz + 0.72), 0.042, 0.36), Mat::ChromePiston);
            let dp = p.sub(V3(0.26, 0.16, hz + 1.12)).rot_z(0.94, if anim.is_multiple_of(2) { 0.34 } else { -0.34 });
            h = h.u(sd_box(dp, V3(-0.04, 0.0, 0.0), V3(0.055, 0.34, 0.14), 0.014), Mat::TitaniumBright);
            h = h.u(sd_box(dp, V3(0.02, 0.0, 0.0), V3(0.024, 0.26, 0.08), 0.005), Mat::FactionGlow);
            h = h.u(sd_sphere(p, V3(0.24, 0.16, hz + 1.32), 0.048), Mat::GlowGold);
        }
        return h;
    }

    if unit_id == UID_FER_JAM {
        // ---- [60] JAM (STATIC-MILL JAMMER): Heavy Armored Van Topped by GIANT SPINNING INDUSTRIAL FARADAY CAGE / TESLA JAMMER SPIRE! ----
        h = add_tracks(h, p, 0.94, 0.50, 0.20, FAC_FERRUM);
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.20), V3(0.94, 0.46, 0.20), 0.24, 0.08, 0.08, 0.024), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.76, 0.0, hz + 0.26), V3(0.055, 0.28, 0.048), 0.008), Mat::FactionGlow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.0, s * 0.46, hz + 0.28), V3(0.68, 0.046, 0.052), 0.008), Mat::TeamMain);
            h = h.u(sd_box(p, V3(-0.32, s * 0.50, hz + 0.20), V3(0.32, 0.060, 0.105), 0.008), Mat::RustOxide);
        }

        // ICONIC GIANT SPINNING INDUSTRIAL FARADAY CAGE + GLOWING FURNACE-ORANGE TESLA JAMMER SPIRE!
        if box_bound(p, V3(-0.08, 0.0, hz + 0.88), V3(0.62, 0.62, 0.64)) < h.d {
            let mx = -0.08f32;
            h = h.u(sd_cyl_z(p, V3(mx, 0.0, hz + 0.42), 0.34, 0.10), Mat::ArmorTrim);
            // Rotating Faraday cage frame (rotates 45 deg between anim 0 & 1!)
            let (fc, fs) = if anim.is_multiple_of(2) { (1.0f32, 0.0f32) } else { (0.707, 0.707) };
            let fp = p.sub(V3(mx, 0.0, hz + 0.86)).rot_z(fc, fs);
            // Wide horizontal Faraday rings (bottom, mid, top) creating unmistakable cage silhouette!
            h = h.u(sd_torus_z(fp, V3(0.0, 0.0, -0.28), 0.46, 0.044), Mat::CopperMuzzle);
            h = h.u(sd_torus_z(fp, V3(0.0, 0.0,  0.00), 0.52, 0.046), Mat::HazardYellow);
            h = h.u(sd_torus_z(fp, V3(0.0, 0.0,  0.28), 0.40, 0.042), Mat::CopperMuzzle);
            // 4 bowed industrial Faraday cage rib struts wrapping outside the glowing core!
            for &(ax, ay) in &[(0.48f32, 0.0f32), (-0.48, 0.0), (0.0, 0.48), (0.0, -0.48)] {
                h = h.u(sd_capsule(fp, V3(ax * 0.88, ay * 0.88, -0.34), V3(ax, ay, 0.0), 0.036), Mat::TitaniumBright);
                h = h.u(sd_capsule(fp, V3(ax, ay, 0.0), V3(ax * 0.76, ay * 0.76, 0.34), 0.036), Mat::TitaniumBright);
            }
            // Central glowing orange high-voltage Tesla jammer spire + huge top plasma sphere!
            h = h.u(sd_cyl_z(fp, V3(0.0, 0.0, 0.04), 0.125, 0.44), Mat::FactionGlow);
            h = h.u(sd_torus_z(fp, V3(0.0, 0.0, 0.48), 0.24, 0.042), Mat::GlowOrange);
            h = h.u(sd_sphere(fp, V3(0.0, 0.0, 0.56), 0.145), if anim.is_multiple_of(2) { Mat::GlowHeadlight } else { Mat::FactionGlow });
        }
        return h;
    }

    // Standard Chimera [88] Nightmare Cyber-EW 6x6 van
    for s in [-1.0f32, 1.0] {
        for ax in [-0.56f32, 0.0, 0.56] {
            h = h.u(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.18, 0.082), Mat::RubberDark);
            h = h.u(sd_cyl_y(p, V3(ax, s * 0.45, 0.18), 0.092, 0.058), Mat::HullLight);
        }
    }
    h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.19), V3(0.90, 0.44, 0.19), 0.26, 0.08, 0.08, 0.022), Mat::HullMid);
    h = h.u(sd_box(p, V3(0.70, 0.0, hz + 0.26), V3(0.055, 0.26, 0.048), 0.008), Mat::FactionGlow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.0, s * 0.44, hz + 0.28), V3(0.62, 0.042, 0.048), 0.008), Mat::TeamMain);
        h = h.u(sd_box(p, V3(-0.34, s * 0.47, hz + 0.20), V3(0.28, 0.055, 0.095), 0.008), Mat::ArmorTrim);
    }
    if box_bound(p, V3(-0.14, 0.0, hz + 0.84), V3(0.42, 0.42, 0.58)) < h.d {
        let mx = -0.14f32;
        h = h.u(sd_cyl_z(p, V3(mx, 0.0, hz + 0.44), 0.24, 0.10), Mat::ArmorTrim);
        h = h.u(sd_cyl_z(p, V3(mx, 0.0, hz + 0.88), 0.078, 0.44), Mat::TitaniumBright);
        for k in 0..3 {
            let rz = hz + 0.62 + (k as f32) * 0.24;
            let rad = 0.28 - (k as f32) * 0.055;
            let active = ((k + anim as usize) & 1) == 0;
            h = h.u(sd_torus_z(p, V3(mx, 0.0, rz), rad, 0.036), if active { Mat::FactionGlow } else { Mat::FactionTrim });
        }
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(mx, s * 0.18, hz + 0.86), V3(0.032, 0.045, 0.34), 0.006), Mat::ArmorTrim);
            h = h.u(sd_box(p, V3(mx + s * 0.18, 0.0, hz + 0.86), V3(0.045, 0.032, 0.34), 0.006), Mat::ArmorTrim);
        }
        h = h.u(sd_sphere(p, V3(mx, 0.0, hz + 1.36), 0.095), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::TeamGlow });
    }
    h = add_faction_vehicle_trim(h, p, -0.88, 0.42, hz + 0.36, faction);
    h
}

// ============================================================================
// 5. AIRBORNE VTOLS & DRONES: AIR_RECON (29), AIR_GUNSHIP (30),
//    AIR_SEAD (31), AIR_SWARM (32)
// ============================================================================

/// CHASSIS_AIR_RECON (29):
///   - [4]  UAV (Aegis Kestrel): Twin-duct VTOL recon spinner
///   - [45] MOTH (Ferrum Moth):  Industrial survey VTOL duct spinner
///   - [65] PDR (Chimera Parasite Drop-Drone): Bulbous heavy supply/drop VTOL w/ underslung glowing magenta-veined cargo pod + 4 quad-duct lifting rotors!
///   - [75] OWL (Chimera Owl Whisper-Drone):   Ultra-sleek razor-thin nocturnal forward-swept stealth wing glider drone!
fn sdf_air_recon(p: V3, faction: u8, unit_id: u8, anim: u8, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let z = 0.58;

    if unit_id == UID_AEG_LSUP {
        // ---- [93] LSUP (PELICAN AIR-SUPPLY): Heavy Tandem Twin-Rotor NATO Cargo VTOL + Underslung Titanium Supply Box! ----
        let hz = 0.72;
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz), V3(0.84, 0.28, 0.18), 0.22, 0.16, 0.08, 0.026), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.0, 0.0, hz + 0.18), V3(0.46, 0.18, 0.030), 0.008), Mat::TeamBright);
        h = h.u(sd_box(p, V3(0.76, 0.0, hz - 0.02), V3(0.08, 0.20, 0.068), 0.008), Mat::GlowCyan);
        // Underslung bulky NATO supply container with teal logistics bands!
        h = h.u(sd_box(p, V3(0.0, 0.0, hz - 0.34), V3(0.50, 0.26, 0.18), 0.018), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.0, 0.0, hz - 0.34), V3(0.14, 0.28, 0.14), 0.006), Mat::GlowCyan);
        // Iconic Chinook-style FORE + AFT tandem spinning twin rotors!
        let r_mat = if anim.is_multiple_of(2) { Mat::TitaniumBright } else { Mat::ChromePiston };
        for rx in [-0.62f32, 0.56] {
            h = h.u(sd_cyl_z(p, V3(rx, 0.0, hz + 0.24), 0.12, 0.12), Mat::ArmorTrim);
            let rp = p.sub(V3(rx, 0.0, hz + 0.34)).rot_z(pose.drone_c, pose.drone_s);
            h = h.u(sd_box(rp, V3(0.0, 0.0, 0.0), V3(0.56, 0.042, 0.016), 0.005), r_mat);
            h = h.u(sd_box(rp, V3(0.0, 0.0, 0.0), V3(0.042, 0.56, 0.016), 0.005), r_mat);
        }
        return h;
    }

    if unit_id == UID_AEG_SNRL {
        // ---- [100] SNRL (ORACLE RADAR-UAV): Swept-Wing High-Altitude AWACS Drone w/ GIANT CIRCULAR GLOWING RADAR ROTODOME! ----
        let oz = 0.60;
        h = h.u(sd_taper_cap(p, V3(-0.62, 0.0, oz), V3(0.76, 0.0, oz - 0.02), 0.15, 0.036), Mat::HullMid);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(0.14, s * 0.14, oz), V3(-0.34, s * 1.00, oz + 0.04), 0.14, 0.032), Mat::TitaniumBright);
            h = h.u(sd_box(p, V3(-0.10, s * 0.54, oz + 0.04), V3(0.12, 0.18, 0.018), 0.004), Mat::TeamMain);
            h = h.u(sd_taper_cap(p, V3(-0.48, s * 0.12, oz + 0.04), V3(-0.74, s * 0.34, oz + 0.26), 0.065, 0.016), Mat::HullLight);
        }
        // ICONIC HUGE ELEVATED CIRCULAR AWACS RADAR ROTODOME DISC!
        h = h.u(sd_cyl_z(p, V3(-0.08, 0.0, oz + 0.18), 0.065, 0.14), Mat::ArmorTrim);
        h = h.u(sd_cyl_z(p, V3(-0.08, 0.0, oz + 0.32), 0.44, 0.058), Mat::TitaniumBright);
        h = h.u(sd_torus_z(p, V3(-0.08, 0.0, oz + 0.32), 0.45, 0.028), Mat::GlowCyan);
        h = h.u(sd_box(p.sub(V3(-0.08, 0.0, oz + 0.38)).rot_z(pose.drone_c, pose.drone_s), V3(0.0, 0.0, 0.0), V3(0.40, 0.055, 0.020), 0.004), Mat::TeamBright);
        return h;
    }

    if unit_id == UID_CHM_ECHO {
        // ---- [130] ECHO (ECHO SONAR-DRONE): Unmistakable Obsidian Circular Ring-Wing Sonar Saucer + Magenta EW Prism! ----
        let ez = 0.62;
        let ring_o = sd_cyl_z(p, V3(0.0, 0.0, ez), 0.78, 0.075);
        let ring_i = sd_cyl_z(p, V3(0.0, 0.0, ez), 0.46, 0.12);
        h = h.u(ring_o.max(-ring_i), Mat::HullMid);
        h = h.u(sd_torus_z(p, V3(0.0, 0.0, ez + 0.04), 0.78, 0.036), Mat::FactionTrim);
        h = h.u(sd_torus_z(p, V3(0.0, 0.0, ez - 0.04), 0.48, 0.028), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::GlowCyan });
        // Crossed bone struts holding suspended central sonar/EW prism!
        h = h.u(sd_box(p, V3(0.0, 0.0, ez), V3(0.70, 0.055, 0.038), 0.006), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(0.0, 0.0, ez), V3(0.055, 0.70, 0.038), 0.006), Mat::ArmorTrim);
        h = h.u(sd_sphere(p, V3(0.0, 0.0, ez), 0.24), Mat::HullLight);
        h = h.u(sd_sphere(p, V3(0.0, 0.0, ez + 0.12), 0.13), Mat::TeamBright);
        h = h.u(sd_sphere(p, V3(0.0, 0.0, ez - 0.18), 0.16), Mat::FactionGlow);
        return h;
    }

    if unit_id == UID_CHM_PDR {
        // ---- [65] PDR (PARASITE DROP-DRONE): Bulbous heavy supply/drop VTOL w/ underslung magenta-veined cargo pod + 4 quad-duct rotors! ----
        let hz = 0.72;
        // Bulbous organic armored carrier spine carapace
        h = h.u(sd_wedge(p, V3(0.0, 0.0, hz), V3(0.56, 0.36, 0.18), 0.16, 0.16, 0.08, 0.032), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.0, 0.0, hz + 0.16), V3(0.32, 0.20, 0.036), 0.010), Mat::TeamBright);
        h = h.u(sd_sphere(p, V3(0.50, 0.0, hz + 0.02), 0.095), Mat::FactionGlow);

        // ICONIC BULBOUS UNDERSLUNG GLOWING MAGENTA-VEINED CARGO / RESUPPLY POD!
        let pod_c = V3(0.0, 0.0, hz - 0.36);
        h = h.u(sd_cyl_x(p, pod_c, 0.26, 0.30), Mat::HullDark);
        h = h.u(sd_sphere(p, pod_c.add(V3(0.30, 0.0, 0.0)), 0.24), Mat::FactionGlow);
        h = h.u(sd_sphere(p, pod_c.add(V3(-0.30, 0.0, 0.0)), 0.24), Mat::FactionGlow);
        // Glowing magenta supply veins + bone-chrome cargo claw ribs wrapping the pod!
        for bx in [-0.22f32, 0.0, 0.22] {
            h = h.u(sd_cyl_x(p, pod_c.add(V3(bx, 0.0, 0.0)), 0.278, 0.032), Mat::FactionTrim);
        }
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, pod_c.add(V3(0.0, s * 0.25, 0.0)), V3(0.32, 0.036, 0.075), 0.008), Mat::FactionGlow);
            // Organic grapple struts holding the underslung pod
            h = h.u(sd_capsule(p, V3(0.18, s * 0.26, hz - 0.08), V3(0.18, s * 0.26, hz - 0.34), 0.044), Mat::ArmorTrim);
            h = h.u(sd_capsule(p, V3(-0.18, s * 0.26, hz - 0.08), V3(-0.18, s * 0.26, hz - 0.34), 0.044), Mat::ArmorTrim);
        }

        // ICONIC 4 SPLAYED QUAD-DUCT LIFTING ROTORS (FL, FR, RL, RR)!
        let r_mat = if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::ChromePiston };
        let pl_h = if anim.is_multiple_of(2) { 0.22 } else { 0.14 };
        for sx in [-1.0f32, 1.0] {
            for sy in [-1.0f32, 1.0] {
                let duct = V3(sx * 0.56, sy * 0.64, hz + 0.08);
                h = h.u(sd_capsule(p, V3(sx * 0.28, sy * 0.24, hz + 0.04), duct, 0.056), Mat::FactionTrim);
                let d_out = sd_cyl_z(p, duct, 0.25, 0.095);
                let d_in = sd_cyl_z(p, duct, 0.175, 0.13);
                h = h.u(d_out.max(-d_in), Mat::HullLight);
                h = h.u(sd_cyl_z(p, duct, 0.055, 0.085), Mat::ArmorTrim);
                let lp = p.sub(duct).rot_z(pose.drone_c, pose.drone_s);
                h = h.u(sd_box(lp, V3(0.0, 0.0, 0.0), V3(0.18, 0.026, 0.014), 0.004), r_mat);
                h = h.u(sd_box(lp, V3(0.0, 0.0, 0.0), V3(0.026, 0.18, 0.014), 0.004), r_mat);
                h = h.u(sd_capsule(p, duct.add(V3(0.0, 0.0, -0.08)), duct.add(V3(0.0, 0.0, -0.08 - pl_h)), 0.082), Mat::FactionGlow);
            }
        }
        return h;
    }

    if unit_id == UID_CHM_OWL || faction == FAC_CHIMERA {
        // ---- [75] OWL (OWL WHISPER-DRONE): Ultra-sleek razor-thin nocturnal FORWARD-SWEPT stealth wing glider drone! ----
        let oz = 0.62;
        // Razor-thin needle stealth center fuselage
        h = h.u(sd_taper_cap(p, V3(-0.62, 0.0, oz), V3(0.70, 0.0, oz - 0.02), 0.135, 0.028), Mat::HullMid);
        h = h.u(sd_box(p, V3(-0.08, 0.0, oz + 0.085), V3(0.28, 0.12, 0.022), 0.006), Mat::TeamBright);
        // Ultra-wide razor-thin nocturnal FORWARD-SWEPT stealth wings (dramatic crescent-bat wingspan!)
        for s in [-1.0f32, 1.0] {
            // Swept forward-curving inner & outer razor wings!
            h = h.u(sd_taper_cap(p, V3(-0.34, s * 0.12, oz), V3(0.18, s * 0.68, oz + 0.02), 0.175, 0.070), Mat::HullDark);
            h = h.u(sd_taper_cap(p, V3(0.18, s * 0.68, oz + 0.02), V3(0.58, s * 1.02, oz + 0.06), 0.072, 0.022), Mat::HullLight);
            // Crisp razor chrome-bone forward leading edge!
            h = h.u(sd_taper_cap(p, V3(-0.16, s * 0.18, oz + 0.035), V3(0.54, s * 1.00, oz + 0.075), 0.040, 0.012), Mat::FactionTrim);
            // Compact glowing stealth ion slit aft
            let pl_h = if anim.is_multiple_of(2) { 0.26 } else { 0.16 };
            h = h.u(sd_capsule(p, V3(-0.42, s * 0.18, oz - 0.02), V3(-0.42 - pl_h, s * 0.20, oz - 0.05), 0.042), Mat::FactionGlow);
        }
        // Compact nocturnal owl chin optic lens
        h = h.u(sd_sphere(p, V3(0.26, 0.0, oz - 0.10), 0.098), Mat::ArmorTrim);
        h = h.u(sd_sphere(p, V3(0.36, 0.0, oz - 0.10), 0.056), Mat::FactionGlow);
        return h;
    }

    // AEGIS Kestrel Twin-Duct Spinner & FERRUM Moth Industrial Survey Quad-Duct!
    h = h.u(sd_wedge(p, V3(0.06, 0.0, z), V3(0.56, 0.24, 0.15), 0.22, 0.14, 0.08, 0.020), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(-0.02, 0.0, z + 0.12), V3(0.32, 0.16, 0.06), 0.10, 0.08, 0.05, 0.010), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.06, 0.0, z + 0.17), V3(0.20, 0.10, 0.024), 0.006), Mat::TeamBright);
    h = h.u(sd_box(p, V3(0.51, 0.0, z - 0.01), V3(0.028, 0.095, 0.028), 0.005), Mat::FactionGlow);
    h = h.u(sd_sphere(p, V3(0.24, 0.0, z - 0.16), 0.125), Mat::ArmorTrim);
    h = h.u(sd_sphere(p, V3(0.33, 0.035, z - 0.16), 0.052), Mat::FactionGlow);
    h = h.u(sd_sphere(p, V3(0.33, -0.045, z - 0.16), 0.036), Mat::GlowHeadlight);

    let jlen = if anim.is_multiple_of(2) { 0.24 } else { 0.18 };
    for s in [-1.0f32, 1.0] {
        let tail = V3(-0.48, s * 0.24, z + 0.10);
        h = h.u(sd_wedge(p, tail, V3(0.18, 0.12, 0.12), 0.08, 0.06, 0.08, 0.008), Mat::HullLight);
        h = h.u(sd_box(p, tail.add(V3(0.0, s * 0.04, 0.09)), V3(0.11, 0.03, 0.03), 0.005), Mat::TeamBright);
        h = h.u(sd_capsule(p, V3(-0.46, s * 0.16, z - 0.04), V3(-0.46 - jlen, s * 0.20, z - 0.16), 0.055), Mat::FactionGlow);
    }

    let r_mat = if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::ChromePiston };
    let pl_h = if anim.is_multiple_of(2) { 0.24 } else { 0.17 };
    let duct_mat = if faction == FAC_FERRUM { Mat::HazardYellow } else { Mat::TitaniumBright };
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(0.08, s * 0.44, z - 0.08), V3(0.32, 0.34, 0.36)) >= h.d {
            continue;
        }
        let pod = V3(0.08, s * 0.50, z + 0.02);
        h = h.u(sd_box(p, V3(0.08, s * 0.28, z + 0.02), V3(0.14, 0.16, 0.055), 0.012), Mat::ArmorTrim);
        let d_out = sd_cyl_z(p, pod, 0.24, 0.095);
        let d_in = sd_cyl_z(p, pod, 0.165, 0.13);
        h = h.u(d_out.max(-d_in), duct_mat);
        h = h.u(sd_cyl_z(p, pod.add(V3(0.0, 0.0, 0.02)), 0.052, 0.085), Mat::ArmorTrim);
        let lp = p.sub(pod).rot_z(pose.drone_c, pose.drone_s);
        h = h.u(sd_box(lp, V3(0.0, 0.0, 0.0), V3(0.17, 0.026, 0.015), 0.004), r_mat);
        h = h.u(sd_box(lp, V3(0.0, 0.0, 0.0), V3(0.026, 0.17, 0.015), 0.004), r_mat);
        h = h.u(sd_capsule(p, pod.add(V3(0.0, 0.0, -0.07)), pod.add(V3(-0.04, 0.0, -0.07 - pl_h)), 0.095), Mat::FactionGlow);
    }
    h
}

/// CHASSIS_AIR_GUNSHIP (30): Bespoke Attack Gunships!
///   - [29]  GUN  (Valkyrie): Sleek Apache VTOL w/ twin fans & ATGM tips
///   - [61]  HIND (Wasp): Armored single-rotor Hind rocket gunship
///   - [89]  NJR  (Nightjar): Stealth angular obsidian ATGM VTOL
///   - [105] CSPV (Seraphim CAS-VTOL): Broad TWIN-BOOM armored CAS gunship w/ 4 huge underwing rocket pods!
///   - [119] KA50 (Scorpion-50 Shark): Iconic COAXIAL STACKED TWIN ROTORS + sharp angular Black Shark nose!
///   - [136] SRPN (Serpent Toxin-VTL): Curved obsidian fuselage w/ 3 HUGE GLOWING BIO-GREEN/MAGENTA CHEMICAL SPRAY TANKS!
fn sdf_air_gunship(p: V3, faction: u8, unit_id: u8, anim: u8, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let z = 0.64;

    if unit_id == UID_AEG_CSPV {
        // ---- [105] CSPV (SERAPHIM CAS-VTOL): Broad Twin-Boom Armored CAS Gunship w/ 4 Huge Rocket Pods + Heavy Chin Gatling! ----
        h = h.u(sd_wedge(p, V3(0.24, 0.0, z), V3(0.72, 0.34, 0.20), 0.26, 0.16, 0.08, 0.024), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.56, 0.0, z + 0.10), V3(0.24, 0.20, 0.075), 0.12, 0.04, 0.04, 0.012), Mat::GlowCyan);
        h = h.u(sd_cyl_x(p, V3(1.06, 0.0, z - 0.12), 0.056, 0.34), Mat::WeaponMetal);
        // Twin parallel heavy tail booms bridged by high horizontal stabilizer!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_capsule(p, V3(-0.22, s * 0.44, z + 0.04), V3(-1.14, s * 0.44, z + 0.18), 0.095), Mat::HullLight);
            h = h.u(sd_box(p, V3(-1.10, s * 0.44, z + 0.26), V3(0.18, 0.045, 0.18), 0.008), Mat::TeamBright);
            // Wide straight armored CAS wings holding TWO massive rocket pods per wing (4 pods total!)
            h = h.u(sd_box(p, V3(0.06, s * 0.64, z + 0.02), V3(0.26, 0.48, 0.055), 0.012), Mat::TitaniumBright);
            h = h.u(sd_box(p, V3(0.06, s * 0.72, z + 0.08), V3(0.18, 0.24, 0.020), 0.005), Mat::TeamMain);
            for wy in [0.54f32, 0.86] {
                h = h.u(sd_cyl_x(p, V3(0.16, s * wy, z - 0.14), 0.105, 0.26), Mat::ArmorTrim);
                h = h.u(sd_cyl_x(p, V3(0.42, s * wy, z - 0.14), 0.090, 0.036), Mat::GlowOrange);
            }
        }
        h = h.u(sd_box(p, V3(-1.10, 0.0, z + 0.36), V3(0.16, 0.48, 0.036), 0.008), Mat::TitaniumBright);
        return h;
    }

    if unit_id == UID_FER_KA50 {
        // ---- [119] KA50 (SCORPION-50 SHARK): Sharp Sleek Angular Black Shark + ICONIC STACKED COAXIAL TWIN ROTORS! ----
        h = h.u(sd_wedge(p, V3(0.24, 0.0, z - 0.02), V3(0.86, 0.22, 0.17), 0.44, 0.20, 0.08, 0.022), Mat::HullDark);
        h = h.u(sd_wedge(p, V3(0.46, 0.0, z + 0.12), V3(0.26, 0.15, 0.075), 0.14, 0.06, 0.04, 0.012), Mat::FactionGlow);
        h = h.u(sd_taper_cap(p, V3(-0.40, 0.0, z + 0.02), V3(-1.22, 0.0, z + 0.12), 0.13, 0.052), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(-1.16, 0.0, z + 0.26), V3(0.18, 0.052, 0.24), 0.08, 0.06, 0.02, 0.008), Mat::HazardYellow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(0.14, s * 0.20, z), V3(-0.02, s * 0.88, z - 0.06), 0.12, 0.055), Mat::HullLight);
            h = h.u(sd_box(p, V3(0.06, s * 0.54, z + 0.04), V3(0.14, 0.24, 0.024), 0.005), Mat::TeamMain);
            // Long 6-tube Vikhr ATGM racks under each wingtip!
            h = h.u(sd_cyl_x(p, V3(0.10, s * 0.78, z - 0.14), 0.075, 0.40), Mat::TitaniumBright);
            h = h.u(sd_sphere(p, V3(0.50, s * 0.78, z - 0.14), 0.072), Mat::GlowOrange);
        }
        // ICONIC TALL STACKED COAXIAL DOUBLE ROTORS (lower + upper counter-rotating discs)!
        h = h.u(sd_cyl_z(p, V3(0.08, 0.0, z + 0.40), 0.065, 0.28), Mat::ArmorTrim);
        let r_mat = if anim.is_multiple_of(2) { Mat::TitaniumBright } else { Mat::ChromePiston };
        let rp1 = p.sub(V3(0.08, 0.0, z + 0.40)).rot_z(pose.drone_c, pose.drone_s);
        let rp2 = p.sub(V3(0.08, 0.0, z + 0.64)).rot_z(pose.drone_s, -pose.drone_c);
        h = h.u(sd_box(rp1, V3(0.0, 0.0, 0.0), V3(0.92, 0.044, 0.018), 0.005), r_mat);
        h = h.u(sd_box(rp1, V3(0.0, 0.0, 0.0), V3(0.044, 0.92, 0.018), 0.005), r_mat);
        h = h.u(sd_box(rp2, V3(0.0, 0.0, 0.0), V3(0.86, 0.044, 0.018), 0.005), Mat::HazardYellow);
        h = h.u(sd_box(rp2, V3(0.0, 0.0, 0.0), V3(0.044, 0.86, 0.018), 0.005), Mat::HazardYellow);
        return h;
    }

    if unit_id == UID_CHM_SRPN {
        // ---- [136] SRPN (SERPENT TOXIN-VTL): Curved Obsidian Crescent Hull + 3 HUGE GLOWING BIO-TOXIN SPRAY TANKS! ----
        h = h.u(sd_taper_cap(p, V3(-0.96, 0.0, z + 0.10), V3(0.92, 0.0, z - 0.02), 0.24, 0.075), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.0, 0.0, z + 0.20), V3(0.36, 0.18, 0.032), 0.008), Mat::TeamBright);
        h = h.u(sd_sphere(p, V3(0.82, 0.0, z + 0.04), 0.115), Mat::FactionGlow);
        // 3 HUGE GLOWING BIO-GREEN UNDERSLUNG & WING-MOUNTED TOXIN DISPERSION TANKS!
        h = h.u(sd_cyl_x(p, V3(0.08, 0.0, z - 0.24), 0.16, 0.44), Mat::GlowBioGreen);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(0.10, s * 0.22, z + 0.04), V3(0.32, s * 0.94, z - 0.02), 0.14, 0.036), Mat::HullLight);
            h = h.u(sd_cyl_x(p, V3(0.12, s * 0.62, z - 0.16), 0.14, 0.36), Mat::GlowBioGreen);
            h = h.u(sd_cyl_x(p, V3(0.48, s * 0.62, z - 0.16), 0.10, 0.055), Mat::FactionTrim);
            h = h.u(sd_box(p, V3(0.12, s * 0.62, z + 0.08), V3(0.20, 0.24, 0.024), 0.005), Mat::TeamMain);
        }
        return h;
    }

    // Long aggressive armored gunship fuselage + stepped tandem canopy!
    h = h.u(sd_wedge(p, V3(0.16, 0.0, z), V3(0.84, 0.28, 0.19), 0.36, 0.24, 0.09, 0.026), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(0.28, 0.0, z + 0.14), V3(0.42, 0.19, 0.095), 0.20, 0.12, 0.06, 0.018), Mat::HullLight);
    // Glowing armored cockpit canopy glass
    h = h.u(sd_wedge(p, V3(0.56, 0.0, z + 0.10), V3(0.22, 0.16, 0.068), 0.12, 0.04, 0.04, 0.012), Mat::FactionGlow);
    // Underslung nose chin-cannon turret!
    h = h.u(sd_sphere(p, V3(0.80, 0.0, z - 0.14), 0.095), Mat::ArmorTrim);
    h = h.u(sd_cyl_x(p, V3(1.06, 0.0, z - 0.16), 0.028, 0.22), Mat::WeaponMetal);

    // Long sleek tail boom + angled twin tail fins
    h = h.u(sd_taper_cap(p, V3(-0.44, 0.0, z + 0.04), V3(-1.18, 0.0, z + 0.14), 0.15, 0.062), Mat::HullMid);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_wedge(p, V3(-1.08, s * 0.22, z + 0.24), V3(0.18, 0.14, 0.14), 0.08, 0.06, 0.06, 0.010), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(-1.08, s * 0.26, z + 0.26), V3(0.10, 0.03, 0.06), 0.005), Mat::TeamBright);
    }

    // ICONIC WIDE WEAPONS STUB-WINGS + HANGING ROCKET PODS + TWIN ENGINE NACELLES!
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(0.06, s * 0.62, z - 0.04), V3(0.46, 0.52, 0.34)) >= h.d {
            continue;
        }
        // Wide stub-wing spar
        let w_tip_x = if faction == FAC_CHIMERA { 0.24 } else { -0.04 };
        h = h.u(sd_taper_cap(p, V3(0.12, s * 0.24, z + 0.02), V3(w_tip_x, s * 0.96, z - 0.06), 0.14, 0.065), Mat::HullLight);
        h = h.u(sd_box(p, V3(0.06, s * 0.62, z + 0.05), V3(0.16, 0.24, 0.026), 0.006), Mat::TeamMain);
        // Hanging heavy multi-tube rocket pods under the wings!
        h = h.u(sd_cyl_x(p, V3(0.14, s * 0.56, z - 0.16), 0.092, 0.24), Mat::ArmorTrim);
        h = h.u(sd_cyl_x(p, V3(0.39, s * 0.56, z - 0.16), 0.078, 0.032), Mat::GlowOrange);
        // Wingtip twin ATGM rail rack!
        h = h.u(sd_cyl_x(p, V3(w_tip_x + 0.10, s * 0.90, z - 0.12), 0.044, 0.28), Mat::TitaniumBright);
        h = h.u(sd_sphere(p, V3(w_tip_x + 0.38, s * 0.90, z - 0.12), 0.046), Mat::FactionGlow);
        // Side vectored engine nacelles + glowing exhaust plumes!
        h = h.u(sd_cyl_x(p, V3(-0.08, s * 0.34, z + 0.14), 0.105, 0.26), Mat::ArmorTrim);
        let j_len = if anim.is_multiple_of(2) { 0.26 } else { 0.18 };
        h = h.u(sd_capsule(p, V3(-0.34, s * 0.34, z + 0.12), V3(-0.34 - j_len, s * 0.36, z + 0.04), 0.058), Mat::FactionGlow);
    }

    // Overhead spinning rotor / twin tilt-rotor blades (iconic Hind / Apache crown!)
    if faction == FAC_FERRUM {
        let mast = V3(0.08, 0.0, z + 0.34);
        h = h.u(sd_cyl_z(p, mast, 0.068, 0.12), Mat::ArmorTrim);
        let rp = p.sub(V3(0.08, 0.0, z + 0.44)).rot_z(pose.drone_c, pose.drone_s);
        let r_mat = if anim.is_multiple_of(2) { Mat::TitaniumBright } else { Mat::ChromePiston };
        h = h.u(sd_box(rp, V3(0.0, 0.0, 0.0), V3(0.96, 0.046, 0.018), 0.005), r_mat);
        h = h.u(sd_box(rp, V3(0.0, 0.0, 0.0), V3(0.046, 0.96, 0.018), 0.005), r_mat);
    } else {
        // Twin wing-mounted VTOL fan shrouds for Aegis Valkyrie / Chimera Nightjar
        for s in [-1.0f32, 1.0] {
            let pod = V3(-0.08, s * 0.72, z + 0.14);
            let d_out = sd_cyl_z(p, pod, 0.21, 0.075);
            let d_in = sd_cyl_z(p, pod, 0.145, 0.11);
            h = h.u(d_out.max(-d_in), Mat::TitaniumBright);
            h = h.u(sd_cyl_z(p, pod, 0.12, 0.025), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::ChromePiston });
        }
    }
    h
}

/// CHASSIS_AIR_SEAD (31): Bespoke Fast Delta / Forward-Swept SEAD & Air-Superiority Interceptors!
fn sdf_air_sead(p: V3, faction: u8, unit_id: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let z = 0.62;

    if unit_id == UID_AEG_INTC {
        // ---- [106] INTC (FALCON INTERCEPTOR): Sleek Twin-Tail Forward-Canard Air-Superiority Fighter + Wingtip AAM Rails! ----
        h = h.u(sd_taper_cap(p, V3(-0.78, 0.0, z), V3(1.18, 0.0, z - 0.02), 0.16, 0.026), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(0.44, 0.0, z + 0.09), V3(0.32, 0.12, 0.072), 0.18, 0.12, 0.04, 0.012), Mat::GlowCyan);
        h = h.u(sd_box(p, V3(-0.08, 0.0, z + 0.14), V3(0.30, 0.12, 0.022), 0.005), Mat::TeamBright);
        for s in [-1.0f32, 1.0] {
            // Iconic forward canard winglets + swept clipped diamond main wings + twin tall vertical tails!
            h = h.u(sd_taper_cap(p, V3(0.64, s * 0.12, z), V3(0.40, s * 0.44, z + 0.02), 0.08, 0.020), Mat::TitaniumBright);
            h = h.u(sd_taper_cap(p, V3(0.16, s * 0.16, z), V3(-0.36, s * 0.96, z), 0.22, 0.040), Mat::HullLight);
            h = h.u(sd_box(p, V3(-0.14, s * 0.56, z + 0.04), V3(0.18, 0.20, 0.020), 0.005), Mat::TeamMain);
            // Wingtip air-to-air missiles!
            h = h.u(sd_cyl_x(p, V3(-0.20, s * 0.98, z), 0.036, 0.36), Mat::TitaniumBright);
            h = h.u(sd_sphere(p, V3(0.16, s * 0.98, z), 0.040), Mat::GlowCyan);
            // Twin canted vertical fighter tail fins + twin exhaust nozzles!
            h = h.u(sd_wedge(p, V3(-0.68, s * 0.24, z + 0.20), V3(0.22, 0.042, 0.22), 0.10, 0.06, 0.02, 0.008), Mat::TitaniumBright);
            let jl = if anim.is_multiple_of(2) { 0.38 } else { 0.24 };
            h = h.u(sd_capsule(p, V3(-0.76, s * 0.12, z), V3(-0.76 - jl, s * 0.12, z), 0.060), Mat::GlowCyan);
        }
        return h;
    }

    if unit_id == UID_FER_FROG {
        // ---- [120] FROG (IRONCLAD SEAD-ROOK): Heavy Straight-Wing Armored Su-25 Frogfoot + Twin Side Turbojets & Oversized ARMs! ----
        h = h.u(sd_wedge(p, V3(0.06, 0.0, z), V3(0.92, 0.22, 0.15), 0.38, 0.24, 0.08, 0.022), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.46, 0.0, z + 0.11), V3(0.24, 0.12, 0.065), 0.010), Mat::FactionGlow);
        h = h.u(sd_box(p, V3(-0.10, 0.0, z + 0.15), V3(0.26, 0.14, 0.022), 0.005), Mat::TeamBright);
        // Single tall armored tail fin!
        h = h.u(sd_wedge(p, V3(-0.78, 0.0, z + 0.24), V3(0.22, 0.048, 0.26), 0.10, 0.06, 0.02, 0.008), Mat::HazardYellow);
        for s in [-1.0f32, 1.0] {
            // Thick armored straight Su-25 wings + twin side engine nacelles + huge orange anti-rad missiles!
            h = h.u(sd_box(p, V3(-0.04, s * 0.62, z + 0.02), V3(0.24, 0.50, 0.048), 0.012), Mat::HullLight);
            h = h.u(sd_box(p, V3(-0.04, s * 0.62, z + 0.07), V3(0.16, 0.22, 0.018), 0.005), Mat::TeamMain);
            h = h.u(sd_cyl_x(p, V3(-0.28, s * 0.28, z + 0.02), 0.105, 0.38), Mat::ArmorTrim);
            let jl = if anim.is_multiple_of(2) { 0.34 } else { 0.22 };
            h = h.u(sd_capsule(p, V3(-0.68, s * 0.28, z + 0.02), V3(-0.68 - jl, s * 0.28, z + 0.02), 0.068), Mat::GlowOrange);
            h = h.u(sd_cyl_x(p, V3(0.06, s * 0.68, z - 0.12), 0.056, 0.38), Mat::TitaniumBright);
            h = h.u(sd_sphere(p, V3(0.46, s * 0.68, z - 0.12), 0.058), Mat::GlowOrange);
        }
        return h;
    }

    if unit_id == UID_CHM_RVEN {
        // ---- [135] RVEN (RAVEN INTERCEPTOR): Razor-Thin Crescent Double-Needle Stealth Interceptor + Dorsal Fin! ----
        h = h.u(sd_taper_cap(p, V3(-0.82, 0.0, z), V3(1.20, 0.0, z), 0.13, 0.022), Mat::HullDark);
        h = h.u(sd_box(p, V3(0.06, 0.0, z + 0.12), V3(0.28, 0.10, 0.022), 0.005), Mat::TeamBright);
        h = h.u(sd_taper_cap(p, V3(-0.22, 0.0, z + 0.10), V3(-0.84, 0.0, z + 0.36), 0.075, 0.014), Mat::FactionTrim);
        for s in [-1.0f32, 1.0] {
            // Swept-back crescent razor wings + secondary forward needle mandibles!
            h = h.u(sd_taper_cap(p, V3(0.44, s * 0.10, z), V3(-0.74, s * 0.98, z + 0.04), 0.16, 0.024), Mat::HullMid);
            h = h.u(sd_taper_cap(p, V3(0.46, s * 0.12, z + 0.03), V3(0.92, s * 0.42, z), 0.055, 0.012), Mat::FactionTrim);
            h = h.u(sd_box(p, V3(-0.22, s * 0.56, z + 0.05), V3(0.18, 0.22, 0.018), 0.005), Mat::TeamMain);
            h = h.u(sd_cyl_x(p, V3(-0.46, s * 0.96, z + 0.02), 0.036, 0.34), Mat::FactionGlow);
        }
        let jl = if anim.is_multiple_of(2) { 0.44 } else { 0.28 };
        h = h.u(sd_capsule(p, V3(-0.80, 0.0, z), V3(-0.80 - jl, 0.0, z), 0.068), Mat::FactionGlow);
        return h;
    }

    let is_chim = faction == FAC_CHIMERA;

    // Razor-thin diamond stealth fuselage tapering to needle nose!
    h = h.u(sd_taper_cap(p, V3(-0.68, 0.0, z), V3(1.16, 0.0, z - 0.02), 0.16, 0.028), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(0.06, 0.0, z + 0.06), V3(0.58, 0.22, 0.09), 0.30, 0.24, 0.10, 0.016), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(0.04, 0.0, z + 0.14), V3(0.28, 0.10, 0.020), 0.005), Mat::TeamBright);
    // Glowing ventral anti-radiation seeker nose!
    h = h.u(sd_taper_cap(p, V3(0.68, 0.0, z - 0.03), V3(1.12, 0.0, z - 0.03), 0.062, 0.018), Mat::FactionGlow);

    // ICONIC DRAMATIC WIDE SWEPT STEALTH DELTA / FORWARD-SWEPT WINGS + TWIN ARMs!
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(-0.08, s * 0.56, z), V3(0.76, 0.58, 0.26)) >= h.d {
            continue;
        }
        if is_chim {
            // Harbinger predatory FORWARD-SWEPT stealth needle wings!
            h = h.u(sd_taper_cap(p, V3(-0.34, s * 0.18, z), V3(0.46, s * 1.04, z + 0.04), 0.18, 0.032), Mat::HullLight);
            h = h.u(sd_taper_cap(p, V3(-0.42, s * 0.22, z + 0.04), V3(0.36, s * 1.06, z + 0.08), 0.055, 0.012), Mat::FactionTrim);
        } else {
            // Peregrine sharp swept delta stealth UCAV wings!
            h = h.u(sd_taper_cap(p, V3(0.36, s * 0.16, z), V3(-0.46, s * 1.06, z), 0.19, 0.038), Mat::HullLight);
            h = h.u(sd_taper_cap(p, V3(-0.04, s * 0.18, z), V3(-0.56, s * 0.94, z), 0.16, 0.032), Mat::HullMid);
        }
        // Bold Team IFF wing chevron stripe
        h = h.u(sd_box(p, V3(-0.14, s * 0.58, z + 0.045), V3(0.18, 0.20, 0.020), 0.005), Mat::TeamMain);
        // Canted stealth V-tail fins!
        h = h.u(sd_taper_cap(p, V3(-0.52, s * 0.14, z + 0.04), V3(-0.84, s * 0.36, z + 0.28), 0.075, 0.016), Mat::ArmorTrim);
        // Underslung bright oversized Anti-Radiation Missiles (HARM/ALARM)!
        h = h.u(sd_cyl_x(p, V3(0.08, s * 0.42, z - 0.14), 0.044, 0.34), Mat::TitaniumBright);
        h = h.u(sd_sphere(p, V3(0.43, s * 0.42, z - 0.14), 0.046), Mat::GlowOrange);
    }

    // Twin hot afterburner jet plumes at tail!
    let j_len = if anim.is_multiple_of(2) { 0.42 } else { 0.28 };
    h = h.u(sd_capsule(p, V3(-0.68, 0.0, z), V3(-0.68 - j_len, 0.0, z - 0.02), 0.082), Mat::FactionGlow);
    h = h.u(sd_capsule(p, V3(-0.70, 0.0, z), V3(-0.70 - j_len * 0.65, 0.0, z - 0.02), 0.045), Mat::GlowHeadlight);
    h
}

/// CHASSIS_AIR_SWARM (32):
///   - [90]  LCS  (Chimera Locust): Tight V-formation trio of 3 screaming micro killer-drones!
///   - [121] HORN (Ferrum Hornet): Echelon pair of rugged industrial light rocket-helicopters w/ overhead rotors!
fn sdf_air_swarm(p: V3, unit_id: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let bob = if anim.is_multiple_of(2) { 0.05 } else { -0.05 };
    let pl = if anim.is_multiple_of(2) { 0.28 } else { 0.19 };

    if unit_id == UID_FER_HORN {
        // ---- [121] HORN (HORNET ROCKET-VTL): Rugged Industrial Echelon Pair of Light Rocket Helicopters! ----
        let pairs: [(V3, f32); 2] = [
            (V3( 0.26,  0.34, 0.66 + bob), 0.92),
            (V3(-0.32, -0.38, 0.58 - bob), 0.88),
        ];
        for (c, sc) in pairs {
            let lp = p.sub(c).mul(1.0 / sc);
            let mut d = Hit::far();
            d = d.u(sd_wedge(lp, V3(0.08, 0.0, 0.0), V3(0.36, 0.16, 0.14), 0.14, 0.10, 0.06, 0.020), Mat::HullMid);
            d = d.u(sd_box(lp, V3(0.32, 0.0, 0.04), V3(0.09, 0.12, 0.065), 0.008), Mat::FactionGlow);
            d = d.u(sd_taper_cap(lp, V3(-0.24, 0.0, 0.02), V3(-0.68, 0.0, 0.08), 0.075, 0.032), Mat::HullLight);
            d = d.u(sd_box(lp, V3(-0.64, 0.0, 0.16), V3(0.08, 0.03, 0.12), 0.005), Mat::HazardYellow);
            d = d.u(sd_box(lp, V3(0.02, 0.0, 0.14), V3(0.16, 0.10, 0.022), 0.005), Mat::TeamBright);
            for s in [-1.0f32, 1.0] {
                d = d.u(sd_cyl_x(lp, V3(0.10, s * 0.24, -0.06), 0.068, 0.16), Mat::ArmorTrim);
                d = d.u(sd_cyl_x(lp, V3(0.26, s * 0.24, -0.06), 0.056, 0.026), Mat::GlowOrange);
            }
            // Spinning top rotor cross!
            let r_ang = if anim.is_multiple_of(2) { (0.92f32, 0.39f32) } else { (-0.39f32, 0.92f32) };
            let rp = lp.sub(V3(0.04, 0.0, 0.24)).rot_z(r_ang.0, r_ang.1);
            d = d.u(sd_box(rp, V3(0.0, 0.0, 0.0), V3(0.52, 0.032, 0.014), 0.004), Mat::TitaniumBright);
            d = d.u(sd_box(rp, V3(0.0, 0.0, 0.0), V3(0.032, 0.52, 0.014), 0.004), Mat::TitaniumBright);
            h = h.u(d.d * sc, d.m);
        }
        return h;
    }

    // 3 distinct micro-drones flying in razor-crisp V-formation!
    let drones: [(V3, f32); 3] = [
        (V3( 0.46,  0.00, 0.68 + bob), 1.00), // Lead Apex Killer-Drone
        (V3(-0.34,  0.56, 0.60 - bob), 0.88), // Left Wingman
        (V3(-0.34, -0.56, 0.60 - bob), 0.88), // Right Wingman
    ];
    for (c, sc) in drones {
        if box_bound(p, c, V3(0.56 * sc, 0.48 * sc, 0.24 * sc)) >= h.d {
            continue;
        }
        let lp = p.sub(c).mul(1.0 / sc);
        // Sleek crescent micro-drone body + swept killer blades!
        let mut d = Hit::far();
        d = d.u(sd_taper_cap(lp, V3(-0.28, 0.0, 0.0), V3(0.42, 0.0, 0.0), 0.11, 0.024), Mat::HullMid);
        d = d.u(sd_box(lp, V3(0.0, 0.0, 0.08), V3(0.14, 0.08, 0.024), 0.006), Mat::TeamBright);
        for s in [-1.0f32, 1.0] {
            d = d.u(sd_taper_cap(lp, V3(0.16, s * 0.08, 0.0), V3(-0.24, s * 0.44, 0.04), 0.085, 0.020), Mat::HullLight);
            d = d.u(sd_taper_cap(lp, V3(0.18, s * 0.10, 0.03), V3(0.42, s * 0.22, 0.0), 0.032, 0.010), Mat::FactionTrim);
        }
        // Bright toxic-magenta optic nose + streaming plasma contrail!
        d = d.u(sd_sphere(lp, V3(0.38, 0.0, 0.0), 0.056), Mat::FactionGlow);
        d = d.u(sd_capsule(lp, V3(-0.26, 0.0, 0.0), V3(-0.26 - pl, 0.0, -0.02), 0.050), Mat::FactionGlow);
        h = h.u(d.d * sc, d.m);
    }
    h
}

// ============================================================================
// 6. HEROIC ATHLETIC CYBER-OPS INFANTRY (ALL 11 INFANTRY SILHOUETTES!)
//    0=INF_LINE, 1=INF_SHIELD, 2=INF_ATGM, 3=INF_MG, 4=INF_JETPACK,
//    5=INF_PHASE, 6=INF_SNIPER, 7=INF_EXOSUIT, 8=INF_OVERSEER,
//    9=INF_COMMAND, 10=INF_JAMMER
// ============================================================================

fn sdf_infantry(p: V3, kind_idx: u8, faction: u8, unit_id: u8, anim: u8) -> Hit {
    let mut h = Hit::far();

    let (stride, bob, fire_kick, jet_boost) = match anim {
        0 => (0.06f32, 0.0f32, 0.0f32, false),
        1 => (0.19, 0.03, 0.0, false),
        2 => (0.02, 0.0, 0.0, false),
        3 => (-0.17, 0.03, 0.0, false),
        4 => (-0.02, -0.02, 0.0, false),
        _ => (0.08, if kind_idx == 4 { 0.16 } else { 0.0 }, 0.06, kind_idx == 4),
    };

    let is_exo = kind_idx == 7;
    let is_frn = unit_id == UID_FER_FRN;
    let is_sap = unit_id == UID_FER_SAP;
    let is_rec = unit_id == UID_AEG_REC;
    let is_pac = unit_id == UID_AEG_PAC;
    let is_mrg = unit_id == UID_CHM_MRG;
    let is_pht = unit_id == UID_CHM_PHT;
    let is_hsk = unit_id == UID_FER_HSK;
    let is_jgr = unit_id == UID_AEG_JGR;
    let is_grn = unit_id == UID_AEG_GRN;
    let is_lat = unit_id == UID_AEG_LAT;
    let is_flm = unit_id == UID_AEG_FLM;
    let is_ocmd = unit_id == UID_FER_OCMD;
    let is_vdv = unit_id == UID_FER_VDV;
    let is_ags = unit_id == UID_FER_AGS;
    let is_igla = unit_id == UID_FER_IGLA;
    let is_strm = unit_id == UID_FER_STRM;
    let is_spz = unit_id == UID_FER_SPZ;
    let is_vcmd = unit_id == UID_CHM_VCMD;
    let is_chtn = unit_id == UID_CHM_CHTN;
    let is_flsh = unit_id == UID_CHM_FLSH;
    let is_krt = unit_id == UID_CHM_KRT;
    let is_wsp = unit_id == UID_CHM_WSP;

    let is_crouch = (kind_idx == 5 && !is_mrg) || (kind_idx == 3 && !is_grn) || is_rec || is_pht || is_spz || is_krt;
    let crouch_dz = if is_rec || is_pht || is_spz { -0.14 } else if is_crouch { -0.10 } else { 0.0 };
    let hover_dz = if is_mrg { 0.12 + if anim % 2 == 1 { 0.04 } else { 0.0 } } else { 0.0 };

    let (armor_mat, visor_mat, has_coat) = match kind_idx {
        0 => if is_rec {
            (Mat::TrenchCloth, Mat::GlowCyan, true)
        } else if is_jgr {
            (Mat::CamoOlive, Mat::GlowCyan, true)
        } else if is_sap {
            (Mat::HazardYellow, Mat::FactionGlow, false)
        } else if is_strm {
            (Mat::HullLight, Mat::FactionGlow, false)
        } else if is_wsp {
            (Mat::HullDark, Mat::FactionGlow, false)
        } else {
            (Mat::HullMid, Mat::FactionGlow, false)
        },
        1 => if is_pac {
            (Mat::HullLight, Mat::GlowCyan, false)
        } else {
            (Mat::HullMid, Mat::FactionGlow, false)
        },
        2 => if is_frn {
            (Mat::HazardYellow, Mat::GlowOrange, false)
        } else if is_lat || is_igla {
            (Mat::CamoOlive, Mat::FactionGlow, false)
        } else if is_krt {
            (Mat::HullDark, Mat::FactionGlow, false)
        } else {
            (Mat::HullMid, Mat::FactionGlow, false)
        },
        3 => if is_grn {
            (Mat::HullLight, Mat::GlowCyan, false)
        } else {
            (Mat::HullMid, Mat::FactionGlow, false)
        },
        4 => if is_vdv {
            (Mat::CamoOlive, Mat::FactionGlow, false)
        } else {
            (Mat::HullMid, Mat::FactionGlow, true)
        },
        5 => if is_mrg {
            (Mat::HullLight, Mat::FactionGlow, false)
        } else {
            (Mat::TrenchCloth, Mat::FactionGlow, true)
        },
        6 => if is_spz {
            (Mat::TrenchCloth, Mat::GlowOrange, true)
        } else {
            (Mat::CamoOlive, Mat::FactionGlow, false)
        },
        7 => if is_flm {
            (Mat::TitaniumBright, Mat::GlowCyan, false)
        } else if is_chtn {
            (Mat::HullDark, Mat::FactionGlow, false)
        } else {
            (Mat::HullLight, Mat::FactionGlow, false)
        },
        8 => if is_ocmd {
            (Mat::HullMid, Mat::GlowGold, true)
        } else {
            (Mat::HullDark, Mat::FactionGlow, true)
        },
        9 => (Mat::TrenchCloth, if is_vcmd { Mat::FactionGlow } else { Mat::GlowGold }, true),
        _ => (Mat::HullDark, Mat::FactionGlow, false),
    };

    let w_mul = if is_exo && !is_chtn && !is_flm {
        1.48
    } else if is_flm || is_chtn || is_frn {
        1.24
    } else if is_sap || is_pac || is_strm || is_ocmd {
        1.16
    } else if is_hsk {
        0.90
    } else {
        1.0
    };
    let lift_z = (if jet_boost { 0.12 } else { 0.0 }) + hover_dz;
    let l_foot = V3(stride, 0.105 * w_mul, 0.055 + lift_z);
    let r_foot = V3(-stride * 0.85, -0.105 * w_mul, 0.055 + lift_z * 0.8);
    let l_knee = V3(stride * 0.55 + 0.05, 0.11 * w_mul, 0.34 + bob * 0.5 + lift_z * 0.7 + crouch_dz * 0.4);
    let r_knee = V3(-stride * 0.45 + 0.04, -0.11 * w_mul, 0.34 + bob * 0.5 + lift_z * 0.6 + crouch_dz * 0.4);
    let l_hip  = V3(0.0, 0.095 * w_mul, 0.60 + bob + crouch_dz + hover_dz);
    let r_hip  = V3(0.0, -0.095 * w_mul, 0.60 + bob + crouch_dz + hover_dz);

    let leg_r = if is_exo { 0.098 } else if is_frn { 0.082 } else if is_hsk { 0.058 } else { 0.068 };
    h = h.u(sd_capsule(p, l_hip, l_knee, leg_r), Mat::ClothDark);
    h = h.u(sd_capsule(p, r_hip, r_knee, leg_r), Mat::ClothDark);
    h = h.u(sd_capsule(p, l_knee, l_foot, leg_r * 0.86), Mat::HullDark);
    h = h.u(sd_capsule(p, r_knee, r_foot, leg_r * 0.86), Mat::HullDark);
    h = h.u(sd_box(p, l_knee.add(V3(0.046, 0.0, 0.01)), V3(0.032 * w_mul, 0.044 * w_mul, 0.052), 0.01), Mat::HullLight);
    h = h.u(sd_box(p, r_knee.add(V3(0.046, 0.0, 0.01)), V3(0.032 * w_mul, 0.044 * w_mul, 0.052), 0.01), Mat::HullLight);
    h = h.u(sd_box(p, l_foot.add(V3(0.045, 0.0, -0.012)), V3(0.092 * w_mul, 0.052 * w_mul, 0.044), 0.012), if is_mrg { Mat::FactionGlow } else { Mat::RubberDark });
    h = h.u(sd_box(p, r_foot.add(V3(0.045, 0.0, -0.012)), V3(0.092 * w_mul, 0.052 * w_mul, 0.044), 0.012), if is_mrg { Mat::FactionGlow } else { Mat::RubberDark });

    let tz = 0.85 + bob + crouch_dz + hover_dz;
    h = h.u(sd_box(p, V3(0.0, 0.0, tz - 0.21), V3(0.115 * w_mul, 0.145 * w_mul, 0.046), 0.012), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(0.115 * w_mul, 0.0, tz - 0.21), V3(0.022, 0.048, 0.032), 0.005), Mat::ChromePiston);

    if has_coat {
        let coat_z = tz - 0.36;
        let coat_outer = sd_wedge(p, V3(-0.07, 0.0, coat_z), V3(0.19, 0.24, 0.29), -0.04, -0.10, -0.06, 0.018);
        let front_cut = sd_box(p, V3(0.14, 0.0, coat_z - 0.02), V3(0.16, 0.105, 0.34), 0.01);
        h = h.u(coat_outer.max(-front_cut), Mat::TrenchCloth);
    }

    // Torso chest armor + bright top highlight
    h = h.u(sd_wedge(p, V3(0.0, 0.0, tz), V3(0.135 * w_mul, 0.185 * w_mul, 0.21), -0.03, -0.02, -0.04, 0.028), armor_mat);
    h = h.u(sd_wedge(p, V3(0.095 * w_mul, 0.0, tz + 0.05), V3(0.068 * w_mul, 0.15 * w_mul, 0.13), 0.02, 0.01, 0.02, 0.016), if kind_idx == 6 { Mat::CamoOlive } else if is_sap || is_frn { Mat::HazardYellow } else { Mat::TitaniumBright });
    h = h.u(sd_box(p, V3(0.148 * w_mul, 0.0, tz + 0.06), V3(0.016, 0.058, 0.032), 0.004), Mat::TeamGlow);
    h = h.u(sd_cyl_z(p, V3(0.01, 0.0, tz + 0.22), 0.095 * (if is_exo { 1.2 } else { 1.0 }), 0.032), Mat::ArmorTrim);

    // Pauldrons (bold Team IFF shoulder markings!)
    let pauldron_mat = match kind_idx {
        9 => Mat::GlowGold,
        6 => Mat::CamoOlive,
        _ => Mat::TeamMain,
    };
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_wedge(p, V3(0.0, s * 0.225 * w_mul, tz + 0.145), V3(0.105 * w_mul, 0.082 * w_mul, 0.092 * (if is_exo || is_frn { 1.30 } else { 1.0 })), 0.02, 0.02, 0.02, 0.026), pauldron_mat);
        h = h.u(sd_box(p, V3(0.0, s * 0.262 * w_mul, tz + 0.165), V3(0.072 * w_mul, 0.024, 0.038), 0.008), Mat::TeamBright);
    }

    // Head + Faction Helmet Grammar
    let head = V3(if is_exo || is_frn { 0.09 } else { 0.03 }, 0.0, tz + if is_exo { 0.29 } else { 0.34 });
    if is_hsk {
        // [35] HSK (RIVET-HUSK SWARM): Narrow cylindrical industrial automaton bucket-head w/ single glowing cyclops eye!
        h = h.u(sd_cyl_z(p, head, 0.095, 0.115), Mat::HullDark);
        h = h.u(sd_cyl_z(p, head.add(V3(0.0, 0.0, 0.10)), 0.105, 0.024), Mat::RustOxide);
        h = h.u(sd_sphere(p, head.add(V3(0.095, 0.0, 0.01)), 0.044), Mat::FactionGlow);
    } else {
        h = h.u(sd_sphere(p, head, if is_exo || is_frn { 0.135 } else { 0.118 }), if kind_idx == 5 || kind_idx == 6 || is_rec { armor_mat } else { Mat::HullLight });
        h = h.u(sd_wedge(p, head.add(V3(0.01, 0.0, 0.065)), V3(0.125, 0.105, 0.048), 0.03, 0.02, 0.02, 0.018), if kind_idx == 6 { Mat::CamoOlive } else if is_sap || is_frn { Mat::HazardYellow } else { Mat::TitaniumBright });
        h = h.u(sd_box(p, head.add(V3(0.07, 0.0, -0.058)), V3(0.060, 0.078, 0.038), 0.010), Mat::ArmorTrim);
        h = h.u(sd_box(p, head.add(V3(0.102, 0.0, 0.012)), V3(0.038, 0.095, 0.038), 0.008), visor_mat);
    }
    if faction == FAC_CHIMERA && kind_idx != 6 {
        h = h.u(sd_taper_cap(p, head.add(V3(-0.02, 0.0, 0.08)), head.add(V3(-0.16, 0.0, 0.20)), 0.036, 0.010), Mat::FactionTrim);
    }

    match kind_idx {
        // 0: CHASSIS_INF_LINE
        //    - [13] PKP (AEGIS Peacekeeper Line): Crisp upright security rifle trooper
        //    - [18] REC (AEGIS Specter Commandos): Crouched spec-ops stalker w/ wide optic NVG headset, stealth hooded cape & suppressed long carbine!
        //    - [35] HSK (FERRUM Rivet-Husk Swarm): Lean mass-produced industrial automaton rifleman
        //    - [41] SAP (FERRUM Gantry Sappers): Heavy industrial breacher w/ yellow hazard exo-apron + bulky demolition satchel & heavy plasma cutter lance!
        0 => {
            if is_rec {
                // ---- [18] REC (SPECTER COMMANDOS): Wide NVG optic headset + dramatic swept stealth hooded cape + extra-long suppressed carbine! ----
                // Stealth angular hood + dramatic billowing tactical spec-ops cape flaring backward!
                h = h.u(sd_wedge(p, head.add(V3(-0.05, 0.0, 0.04)), V3(0.165, 0.165, 0.15), 0.04, 0.04, 0.04, 0.022), Mat::TrenchCloth);
                h = h.u(sd_wedge(p, V3(-0.28, 0.0, tz - 0.12), V3(0.24, 0.30, 0.42), 0.10, 0.24, 0.06, 0.024), Mat::TrenchCloth);
                // ICONIC WIDE QUAD-LENS GLOWING CYAN NVG OPTIC HEADSET protruding prominently across brow!
                h = h.u(sd_box(p, head.add(V3(0.11, 0.0, 0.035)), V3(0.055, 0.175, 0.052), 0.010), Mat::ArmorTrim);
                for ny in [-0.12f32, -0.04, 0.04, 0.12] {
                    h = h.u(sd_cyl_x(p, head.add(V3(0.17, ny, 0.035)), 0.030, 0.035), Mat::GlowCyan);
                }
                // Extra-long suppressed spec-ops carbine held forward low in crouched stalker stance!
                h = h.u(sd_capsule(p, V3(0.02,  0.21, tz + 0.04), V3(0.26 - fire_kick, 0.10, tz - 0.02), 0.042), Mat::TrenchCloth);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), V3(0.42 - fire_kick, 0.02, tz - 0.01), 0.040), Mat::TrenchCloth);
                h = h.u(sd_box(p, V3(0.36 - fire_kick, 0.04, tz + 0.00), V3(0.34, 0.036, 0.052), 0.007), Mat::WeaponMetal);
                // Oversized thick cylindrical tactical suppressor + laser optic box!
                h = h.u(sd_cyl_x(p, V3(0.84 - fire_kick, 0.04, tz + 0.01), 0.038, 0.22), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(0.34 - fire_kick, 0.04, tz + 0.072), V3(0.10, 0.030, 0.032), 0.005), Mat::GlowCyan);
            } else if is_sap {
                // ---- [41] SAP (GANTRY SAPPERS): Yellow/ochre hazard exo-apron + bulky demolition satchel + heavy plasma cutter lance! ----
                // Iconic thick yellow/ochre industrial blast exo-apron draping over front chest & thighs!
                h = h.u(sd_wedge(p, V3(0.15, 0.0, tz - 0.14), V3(0.085, 0.23, 0.34), 0.03, 0.02, 0.03, 0.014), Mat::HazardYellow);
                h = h.u(sd_box(p, V3(0.22, 0.0, tz - 0.06), V3(0.026, 0.19, 0.075), 0.005), Mat::ArmorTrim);
                // Heavy welding blast-visor faceplate
                h = h.u(sd_box(p, head.add(V3(0.11, 0.0, -0.01)), V3(0.055, 0.135, 0.095), 0.012), Mat::HazardYellow);
                h = h.u(sd_box(p, head.add(V3(0.165, 0.0, 0.01)), V3(0.018, 0.105, 0.032), 0.004), Mat::GlowOrange);
                // BULKY REAR DEMOLITION SATCHEL PACK + twin glowing orange detonator charge cylinders!
                h = h.u(sd_box(p, V3(-0.24, 0.0, tz + 0.02), V3(0.14, 0.22, 0.24), 0.018), Mat::ArmorTrim);
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_cyl_z(p, V3(-0.28, s * 0.14, tz + 0.24), 0.068, 0.14), Mat::RustOxide);
                    h = h.u(sd_sphere(p, V3(-0.28, s * 0.14, tz + 0.39), 0.052), Mat::GlowOrange);
                }
                // HEAVY TWO-HANDED GLOWING PLASMA-CUTTER DEMOLITION LANCE jutting far forward!
                h = h.u(sd_capsule(p, V3(0.02,  0.24, tz + 0.04), V3(0.28 - fire_kick, 0.14, tz - 0.04), 0.052), Mat::HullMid);
                h = h.u(sd_capsule(p, V3(0.02, -0.24, tz + 0.04), V3(0.36 - fire_kick, -0.02, tz - 0.04), 0.050), Mat::HullMid);
                h = h.u(sd_box(p, V3(0.38 - fire_kick, 0.06, tz - 0.02), V3(0.26, 0.075, 0.088), 0.012), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(p, V3(0.74 - fire_kick, 0.06, tz - 0.02), 0.044, 0.22), Mat::CopperMuzzle);
                // Twin glowing furnace-orange plasma cutter arc prongs at tip!
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_taper_cap(p, V3(0.88 - fire_kick, 0.06 + s * 0.05, tz - 0.02), V3(1.10 - fire_kick, 0.06 + s * 0.08, tz - 0.02), 0.032, 0.012), Mat::GlowOrange);
                }
                h = h.u(sd_sphere(p, V3(0.98 - fire_kick, 0.06, tz - 0.02), 0.068), Mat::GlowHeadlight);
            } else if is_jgr {
                // ---- [94] JGR (SYLVAN JAEGERS): Woodland Camo Cloak + Boonie Brim + Slung Diagonal AT-4 LAW Tube! ----
                h = h.u(sd_cyl_z(p, head.add(V3(0.0, 0.0, 0.06)), 0.19, 0.026), Mat::CamoOlive); // Wide boonie brim!
                h = h.u(sd_box(p, V3(-0.18, 0.0, tz + 0.02), V3(0.09, 0.14, 0.18), 0.016), Mat::CamoOlive);
                // Slung olive AT-4 LAW anti-tank tube diagonally across back!
                h = h.u(sd_capsule(p, V3(-0.24, -0.20, tz - 0.16), V3(-0.22, 0.24, tz + 0.44), 0.068), Mat::CamoOlive);
                h = h.u(sd_sphere(p, V3(-0.22, 0.24, tz + 0.44), 0.075), Mat::HazardYellow);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.24 - fire_kick, 0.10, tz + 0.01), 0.042), Mat::CamoOlive);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), V3(0.36 - fire_kick, 0.00, tz + 0.01), 0.040), Mat::CamoOlive);
                h = h.u(sd_box(p, V3(0.38 - fire_kick, 0.04, tz + 0.02), V3(0.34, 0.032, 0.048), 0.006), Mat::WeaponMetal);
                h = h.u(sd_box(p, V3(0.36 - fire_kick, 0.04, tz + 0.075), V3(0.09, 0.022, 0.024), 0.004), Mat::GlowCyan);
            } else if is_strm {
                // ---- [112] STRM (IRON-GUARD RIFLES): Broad Cast-Iron Armored Shoulder Plates + Heavy Steel Helmet + Back RPG! ----
                h = h.u(sd_sphere(p, head.add(V3(0.0, 0.0, 0.05)), 0.16), Mat::HullLight);
                h = h.u(sd_box(p, V3(-0.18, 0.0, tz + 0.04), V3(0.11, 0.17, 0.20), 0.016), Mat::ArmorTrim);
                h = h.u(sd_capsule(p, V3(-0.26, -0.18, tz - 0.14), V3(-0.24, 0.22, tz + 0.48), 0.056), Mat::WeaponMetal);
                h = h.u(sd_taper_cap(p, V3(-0.24, 0.22, tz + 0.48), V3(-0.23, 0.30, tz + 0.62), 0.076, 0.022), Mat::CamoOlive);
                h = h.u(sd_capsule(p, V3(0.02, 0.24, tz + 0.05), V3(0.24 - fire_kick, 0.12, tz + 0.00), 0.048), Mat::HullLight);
                h = h.u(sd_capsule(p, V3(0.02, -0.24, tz + 0.04), V3(0.36 - fire_kick, -0.02, tz + 0.00), 0.046), Mat::HullLight);
                h = h.u(sd_box(p, V3(0.40 - fire_kick, 0.04, tz + 0.02), V3(0.34, 0.036, 0.052), 0.007), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(p, V3(0.76 - fire_kick, 0.04, tz + 0.025), 0.022, 0.10), Mat::CopperMuzzle);
            } else if is_wsp {
                // ---- [127] WSP (VESPA MANPADS): Steeply Upturned 45-Deg Skyward Obsidian Split-Rail AA Launcher! ----
                h = h.u(sd_box(p, V3(-0.18, -0.06, tz + 0.04), V3(0.10, 0.14, 0.20), 0.016), Mat::HullDark);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.06), V3(0.20, 0.18, tz + 0.24), 0.042), Mat::HullDark);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.06), V3(0.32, 0.14, tz + 0.30), 0.040), Mat::HullDark);
                let lb = V3(-0.22, 0.18, tz + 0.02);
                let lt = V3(0.62, 0.18, tz + 0.78);
                h = h.u(sd_capsule(p, lb, lt, 0.075), Mat::HullMid);
                h = h.u(sd_capsule(p, lb.add(V3(0.14, 0.06, 0.14)), lt.add(V3(0.08, 0.06, 0.08)), 0.028), Mat::FactionTrim);
                h = h.u(sd_sphere(p, lt.add(V3(0.04, 0.0, 0.04)), 0.088), Mat::FactionGlow);
            } else {
                h = h.u(sd_box(p, V3(-0.14, 0.0, tz + 0.04), V3(0.065, 0.115, 0.14), 0.014), Mat::ArmorTrim);
                if faction == FAC_FERRUM {
                    h = h.u(sd_box(p, V3(0.14, 0.0, tz - 0.06), V3(0.026, 0.14, 0.040), 0.005), Mat::RustOxide);
                }
                let rp = p.sub(V3(0.28 - fire_kick, 0.04, tz + 0.01)).rot_z(0.96, 0.26);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.22 - fire_kick, 0.12, tz - 0.01), 0.042), armor_mat);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), V3(0.32 - fire_kick, -0.02, tz + 0.00), 0.040), armor_mat);
                h = h.u(sd_box(rp, V3(0.08, 0.0, 0.0), V3(0.30, 0.030, 0.046), 0.007), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(rp, V3(0.42, 0.0, 0.01), 0.018, 0.12), Mat::ChromePiston);
                h = h.u(sd_box(rp, V3(0.14, 0.0, 0.048), V3(0.06, 0.020, 0.022), 0.004), Mat::FactionGlow);
            }
        }
        // 1: CHASSIS_INF_SHIELD
        //    - [0]  BRC (AEGIS Enforcer Breachers): Classic broad rectangular riot shield + breach shotgun!
        //    - [16] PAC (AEGIS Pacifier Arc-Eng):   Heavy dorsal Tesla arc-capacitor backpack w/ TWIN GLOWING ELECTRIC-CYAN PRONGS + long arc-lance projector!
        1 => {
            if is_pac {
                // ---- [16] PAC (PACIFIER ARC-ENG): Heavy Dorsal Tesla Capacitor Pack + Twin Tall Cyan Prongs + Arc-Lance (NO flat riot shield!) ----
                // Heavy armored dorsal Tesla capacitor generator pack!
                h = h.u(sd_box(p, V3(-0.22, 0.0, tz + 0.06), V3(0.14, 0.22, 0.26), 0.020), Mat::TitaniumBright);
                h = h.u(sd_box(p, V3(-0.34, 0.0, tz + 0.06), V3(0.035, 0.16, 0.18), 0.006), Mat::GlowCyan);
                // ICONIC TWIN TALL SPLAYED GLOWING ELECTRIC-CYAN TESLA COIL PRONGS towering behind shoulders!
                for s in [-1.0f32, 1.0] {
                    let base_p = V3(-0.22, s * 0.16, tz + 0.26);
                    let tip_p  = V3(-0.28, s * 0.36, tz + 0.78);
                    h = h.u(sd_capsule(p, base_p, tip_p, 0.042), Mat::ChromePiston);
                    // Stacked glowing electric-cyan Tesla coil insulator rings along each prong!
                    for k in 0..3 {
                        let f = 0.28 + (k as f32) * 0.26;
                        let rc = base_p.add(tip_p.sub(base_p).mul(f));
                        h = h.u(sd_torus_z(p, rc, 0.072, 0.022), Mat::GlowCyan);
                    }
                    // Blazing cyan Tesla discharge sphere at each prong tip!
                    h = h.u(sd_sphere(p, tip_p, 0.068), Mat::GlowCyan);
                }
                // Horizontal crackling cyan electric arc bridging the twin prong tips!
                h = h.u(sd_capsule(p, V3(-0.28, -0.32, tz + 0.78), V3(-0.28, 0.32, tz + 0.78), 0.022), Mat::GlowCyan);

                // Heavy two-handed ARC-LANCE PROJECTOR extending far forward with twin glowing cyan emitter tines!
                h = h.u(sd_capsule(p, V3(0.02,  0.24, tz + 0.04), V3(0.28 - fire_kick, 0.10, tz + 0.00), 0.048), Mat::HullLight);
                h = h.u(sd_capsule(p, V3(0.02, -0.24, tz + 0.04), V3(0.40 - fire_kick, 0.00, tz + 0.00), 0.046), Mat::HullLight);
                h = h.u(sd_cyl_x(p, V3(0.46 - fire_kick, 0.04, tz + 0.01), 0.056, 0.34), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(p, V3(0.48 - fire_kick, 0.04, tz + 0.01), 0.072, 0.065), Mat::GlowCyan);
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_taper_cap(p, V3(0.76 - fire_kick, 0.04 + s * 0.05, tz + 0.01), V3(1.06 - fire_kick, 0.04 + s * 0.11, tz + 0.03), 0.034, 0.014), Mat::GlowCyan);
                }
                h = h.u(sd_sphere(p, V3(0.94 - fire_kick, 0.04, tz + 0.02), 0.064), Mat::GlowHeadlight);
            } else {
                // Classic [0] BRC (Enforcer Breachers), [37] Slag-Cutters, [69] Viper: Broad vertical riot shield + shotgun!
                h = h.u(sd_box(p, V3(-0.15, 0.0, tz + 0.03), V3(0.075, 0.125, 0.15), 0.016), Mat::ArmorTrim);
                h = h.u(sd_capsule(p, V3(-0.19, -0.14, tz - 0.16), V3(-0.19, 0.18, tz + 0.36), 0.052), if faction == FAC_CHIMERA { Mat::FactionGlow } else { Mat::CamoOlive });
                h = h.u(sd_sphere(p, V3(-0.19, 0.18, tz + 0.36), 0.064), if faction == FAC_FERRUM { Mat::HazardYellow } else { Mat::FactionTrim });
                let sh = V3(0.24, -0.24, tz - 0.02);
                h = h.u(sd_wedge(p, sh, V3(0.055, 0.175, 0.34), 0.015, 0.015, 0.035, 0.014), Mat::TitaniumBright);
                h = h.u(sd_box(p, sh.add(V3(0.048, 0.0, 0.11)), V3(0.022, 0.12, 0.046), 0.005), Mat::FactionGlow);
                h = h.u(sd_box(p, sh.add(V3(0.046, 0.0, -0.08)), V3(0.020, 0.13, 0.065), 0.005), if faction == FAC_FERRUM { Mat::HazardYellow } else { Mat::TeamMain });
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.06), V3(0.25 - fire_kick, 0.12, tz + 0.00), 0.045), armor_mat);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.05), V3(0.19, -0.22, tz - 0.01), 0.044), armor_mat);
                h = h.u(sd_box(p, V3(0.35 - fire_kick, 0.11, tz + 0.025), V3(0.25, 0.038, 0.054), 0.008), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(p, V3(0.58 - fire_kick, 0.11, tz + 0.035), 0.024, 0.08), Mat::CopperMuzzle);
                h = h.u(sd_box(p, V3(0.42 - fire_kick, 0.11, tz + 0.042), V3(0.07, 0.016, 0.016), 0.004), Mat::FactionGlow);
            }
        }
        // 2: CHASSIS_INF_ATGM
        //    - [38] FRN (FERRUM Furnace Thermobaric): Heavy bulky hazard-suit trooper w/ DUAL GLOWING ORANGE FUEL TANKS ON BACK + THICK STUBBY FLAMETHROWER TUBE!
        //    - [39] HMR (FERRUM Hammer AT-Crew) & [14]/[70]: Long-tube shoulder/tripod ATGM missile launcher w/ optical sight!
        2 => {
            if is_frn {
                // ---- [38] FRN (FURNACE THERMOBARIC): Bulky Hazard Suit + Dual Huge Glowing Orange Back Fuel Tanks + Thick Stubby Flamethrower! ----
                // Huge bulky dual vertical glowing orange pressurized fuel cylinders strapped to back!
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_cyl_z(p, V3(-0.28, s * 0.15, tz + 0.06), 0.118, 0.26), Mat::RustOxide);
                    h = h.u(sd_sphere(p, V3(-0.28, s * 0.15, tz + 0.32), 0.112), Mat::GlowOrange);
                    h = h.u(sd_sphere(p, V3(-0.28, s * 0.15, tz - 0.20), 0.110), Mat::ArmorTrim);
                    // Glowing furnace pressure strip down each tank!
                    h = h.u(sd_box(p, V3(-0.39, s * 0.15, tz + 0.06), V3(0.026, 0.052, 0.18), 0.006), Mat::GlowOrange);
                }
                // Thick bulky hazard armored hood/collar around helmet
                h = h.u(sd_cyl_z(p, V3(0.02, 0.0, tz + 0.28), 0.19, 0.085), Mat::HazardYellow);
                // Thick two-handed low-slung STUBBY FLAMETHROWER / THERMOBARIC PROJECTOR TUBE (NO high shoulder ATGM tube!)
                h = h.u(sd_capsule(p, V3(0.02,  0.27, tz + 0.02), V3(0.30 - fire_kick, 0.16, tz - 0.12), 0.056), Mat::HazardYellow);
                h = h.u(sd_capsule(p, V3(0.02, -0.27, tz + 0.02), V3(0.42 - fire_kick, 0.02, tz - 0.12), 0.054), Mat::HazardYellow);
                h = h.u(sd_cyl_x(p, V3(0.44 - fire_kick, 0.08, tz - 0.11), 0.092, 0.26), Mat::ArmorTrim);
                h = h.u(sd_cyl_x(p, V3(0.68 - fire_kick, 0.08, tz - 0.11), 0.075, 0.10), Mat::CopperMuzzle);
                // Bright roaring furnace-orange igniter flame at stubby nozzle tip!
                h = h.u(sd_sphere(p, V3(0.84 - fire_kick, 0.08, tz - 0.10), 0.105), Mat::GlowOrange);
                h = h.u(sd_sphere(p, V3(0.90 - fire_kick, 0.08, tz - 0.08), 0.065), Mat::GlowHeadlight);
            } else if is_lat || is_igla {
                // ---- [96] LAT (LANCE MANPADS) & [111] IGLA (STING MANPADS): Steeply Upturned 42-Deg Skyward AA Launcher! ----
                h = h.u(sd_box(p, V3(-0.18, -0.06, tz + 0.02), V3(0.09, 0.14, 0.20), 0.016), Mat::ArmorTrim);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.06), V3(0.20, 0.18, tz + 0.22), 0.044), armor_mat);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.06), V3(0.34, 0.14, tz + 0.28), 0.042), armor_mat);
                let lb = V3(-0.24, 0.19, tz + 0.04);
                let lt = V3(0.64, 0.19, tz + 0.78);
                h = h.u(sd_capsule(p, lb, lt, 0.082), Mat::CamoOlive);
                if is_lat {
                    // Iconic rectangular NATO Stinger front IFF antenna box!
                    h = h.u(sd_box(p, V3(0.42, 0.32, tz + 0.62), V3(0.14, 0.036, 0.14), 0.008), Mat::TitaniumBright);
                    h = h.u(sd_sphere(p, lt.add(V3(0.05, 0.0, 0.04)), 0.086), Mat::GlowCyan);
                } else {
                    // Iconic Soviet Igla bulbous front IR seeker dome + flare canister!
                    h = h.u(sd_sphere(p, lt.add(V3(0.06, 0.0, 0.06)), 0.105), Mat::HazardYellow);
                    h = h.u(sd_sphere(p, lt.add(V3(0.11, 0.0, 0.10)), 0.062), Mat::GlowOrange);
                }
            } else if is_krt {
                // ---- [126] KRT (KRAKEN CLOSE-AT): Crouched Twin-Barrel Horizontal Kinetic Rail-Bazooka! ----
                h = h.u(sd_box(p, V3(-0.20, 0.0, tz + 0.04), V3(0.12, 0.18, 0.20), 0.016), Mat::HullDark);
                h = h.u(sd_capsule(p, V3(0.02, 0.22, tz + 0.04), V3(0.28 - fire_kick, 0.14, tz + 0.02), 0.044), Mat::HullDark);
                h = h.u(sd_capsule(p, V3(0.02, -0.22, tz + 0.04), V3(0.36 - fire_kick, -0.04, tz + 0.02), 0.042), Mat::HullDark);
                h = h.u(sd_box(p, V3(0.26 - fire_kick, 0.06, tz + 0.04), V3(0.26, 0.12, 0.11), 0.014), Mat::HullLight);
                // Twin parallel glowing magenta kinetic rail-bazooka barrels!
                for dz in [-0.048f32, 0.048] {
                    h = h.u(sd_cyl_x(p, V3(0.62 - fire_kick, 0.06, tz + 0.04 + dz), 0.040, 0.34), Mat::WeaponMetal);
                    h = h.u(sd_sphere(p, V3(0.96 - fire_kick, 0.06, tz + 0.04 + dz), 0.048), Mat::FactionGlow);
                }
            } else {
                h = h.u(sd_box(p, V3(-0.18, -0.06, tz + 0.02), V3(0.09, 0.13, 0.20), 0.016), Mat::ArmorTrim);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.06), V3(0.22, 0.20, tz + 0.18), 0.044), armor_mat);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.06), V3(0.34, 0.14, tz + 0.17), 0.042), armor_mat);
                let tube_y = 0.20f32;
                let tube_z = tz + 0.24;
                if unit_id == UID_FER_HMR {
                    // Forward folding tripod leg bracing Hammer AT launcher!
                    h = h.u(sd_capsule(p, V3(0.48, tube_y, tube_z - 0.06), V3(0.66, tube_y + 0.18, 0.05), 0.026), Mat::ChromePiston);
                    h = h.u(sd_capsule(p, V3(0.48, tube_y, tube_z - 0.06), V3(0.66, tube_y - 0.22, 0.05), 0.026), Mat::ChromePiston);
                }
                h = h.u(sd_cyl_x(p, V3(0.20 - fire_kick * 0.5, tube_y, tube_z), 0.088, 0.56), if faction == FAC_FERRUM { Mat::CamoOlive } else { Mat::WeaponMetal });
                h = h.u(sd_cyl_x(p, V3(0.76 - fire_kick * 0.5, tube_y, tube_z), 0.106, 0.055), Mat::HazardYellow);
                h = h.u(sd_sphere(p, V3(0.83 - fire_kick * 0.5, tube_y, tube_z), 0.072), Mat::GlowOrange);
                h = h.u(sd_cyl_x(p, V3(-0.38 - fire_kick * 0.5, tube_y, tube_z), 0.108, 0.055), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(0.32, tube_y - 0.11, tube_z + 0.04), V3(0.11, 0.055, 0.065), 0.008), Mat::TitaniumBright);
                h = h.u(sd_sphere(p, V3(0.43, tube_y - 0.11, tube_z + 0.04), 0.036), Mat::FactionGlow);
            }
        }
        // 3: CHASSIS_INF_MG
        //    - [15]  HMG  (AEGIS Arbiter): Heavy tripod rotary MG
        //    - [95]  GRN  (AEGIS Valkyr Grenadiers): Standing handheld drum-fed 40mm rotary grenade launcher (NO tripod!)
        //    - [110] AGS  (FERRUM Kiln-AGS): Squat chunky tripod 30mm AGL w/ giant round orange ammo drum!
        //    - [125] FLSH (CHIMERA Scalpel): Sleek needle-nosed tripod flechette rail-gun w/ tall dorsal optic fin!
        3 => {
            if is_grn {
                // ---- [95] GRN (VALKYR GRENADIERS): Standing Handheld 6-Shot Drum Rotary Grenade Launcher + Bandolier Pack! ----
                h = h.u(sd_box(p, V3(-0.18, 0.0, tz + 0.06), V3(0.11, 0.18, 0.22), 0.016), Mat::TitaniumBright);
                h = h.u(sd_capsule(p, V3(0.02,  0.22, tz + 0.06), V3(0.26 - fire_kick, 0.12, tz + 0.00), 0.046), armor_mat);
                h = h.u(sd_capsule(p, V3(0.02, -0.22, tz + 0.06), V3(0.38 - fire_kick, -0.02, tz + 0.00), 0.044), armor_mat);
                // Iconic oversized cylindrical rotary 40mm grenade drum!
                h = h.u(sd_cyl_x(p, V3(0.42 - fire_kick, 0.06, tz + 0.00), 0.118, 0.11), Mat::HazardYellow);
                h = h.u(sd_cyl_x(p, V3(0.66 - fire_kick, 0.06, tz + 0.02), 0.046, 0.22), Mat::WeaponMetal);
                h = h.u(sd_box(p, V3(0.42 - fire_kick, 0.06, tz + 0.13), V3(0.10, 0.042, 0.036), 0.005), Mat::GlowCyan);
            } else {
                h = h.u(sd_box(p, V3(-0.18, 0.0, tz + 0.03), V3(0.095, 0.15, 0.19), 0.016), Mat::ArmorTrim);
                let gun_c = V3(0.42 - fire_kick, 0.0, tz - 0.06);
                h = h.u(sd_capsule(p, gun_c.add(V3(0.06, 0.0, -0.06)), V3(0.76,  0.00, 0.04), 0.030), Mat::ChromePiston);
                h = h.u(sd_capsule(p, gun_c.add(V3(0.06, 0.0, -0.06)), V3(0.32,  0.34, 0.04), 0.030), Mat::ChromePiston);
                h = h.u(sd_capsule(p, gun_c.add(V3(0.06, 0.0, -0.06)), V3(0.32, -0.34, 0.04), 0.030), Mat::ChromePiston);
                h = h.u(sd_capsule(p, V3(0.02,  0.21, tz + 0.04), gun_c.add(V3(-0.18,  0.10, 0.02)), 0.042), armor_mat);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), gun_c.add(V3(-0.18, -0.10, 0.02)), 0.042), armor_mat);
                if is_ags {
                    // Squat chunky AGS-17 30mm grenade receiver + huge round drum mag!
                    h = h.u(sd_box(p, gun_c, V3(0.22, 0.12, 0.12), 0.014), Mat::CamoOlive);
                    h = h.u(sd_cyl_y(p, gun_c.add(V3(0.04, -0.18, -0.02)), 0.135, 0.075), Mat::HazardYellow);
                    h = h.u(sd_cyl_x(p, gun_c.add(V3(0.32, 0.0, 0.0)), 0.058, 0.18), Mat::WeaponMetal);
                } else if is_flsh {
                    // Sleek long needle-nosed Chimera flechette gun + tall magenta optic crest!
                    h = h.u(sd_box(p, gun_c, V3(0.28, 0.075, 0.088), 0.012), Mat::HullDark);
                    h = h.u(sd_taper_cap(p, gun_c.add(V3(0.22, 0.0, 0.0)), gun_c.add(V3(0.76, 0.0, 0.0)), 0.046, 0.016), Mat::FactionTrim);
                    h = h.u(sd_taper_cap(p, gun_c.add(V3(-0.04, 0.0, 0.09)), gun_c.add(V3(-0.18, 0.0, 0.34)), 0.052, 0.014), Mat::FactionGlow);
                } else {
                    h = h.u(sd_box(p, gun_c, V3(0.24, 0.095, 0.105), 0.014), Mat::WeaponMetal);
                    h = h.u(sd_box(p, gun_c.add(V3(0.02, -0.16, -0.02)), V3(0.11, 0.085, 0.105), 0.012), Mat::HazardYellow);
                    h = h.u(sd_cyl_x(p, gun_c.add(V3(0.38, 0.0, 0.03)), 0.032, 0.24), Mat::WeaponMetal);
                    h = h.u(sd_cyl_x(p, gun_c.add(V3(0.38, 0.0, -0.03)), 0.032, 0.24), Mat::WeaponMetal);
                    h = h.u(sd_cyl_x(p, gun_c.add(V3(0.56, 0.0, 0.0)), 0.064, 0.035), Mat::CopperMuzzle);
                    h = h.u(sd_box(p, gun_c.add(V3(0.14, 0.0, 0.11)), V3(0.10, 0.045, 0.032), 0.005), Mat::FactionGlow);
                }
            }
        }
        // 4: CHASSIS_INF_JETPACK ([1] JMP, [71] HRP vs [109] VDV Paratroop Drop-Pack + Heavy RPG!)
        4 => {
            if is_vdv {
                // ---- [109] VDV (DESANT SHOCK-VDV): Bulky Rectangular Airborne Parachute Pack + Heavy Slung RPG-29! ----
                h = h.u(sd_box(p, V3(-0.22, 0.0, tz + 0.08), V3(0.13, 0.19, 0.24), 0.020), Mat::CamoOlive);
                h = h.u(sd_box(p, V3(-0.34, 0.0, tz + 0.14), V3(0.032, 0.14, 0.065), 0.005), Mat::HazardYellow);
                // Prominent shoulder-slung heavy RPG-29 rocket tube!
                h = h.u(sd_capsule(p, V3(-0.26, -0.18, tz - 0.12), V3(-0.22, 0.28, tz + 0.50), 0.072), Mat::WeaponMetal);
                h = h.u(sd_sphere(p, V3(-0.22, 0.28, tz + 0.50), 0.082), Mat::GlowOrange);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.24 - fire_kick, 0.11, tz + 0.00), 0.044), armor_mat);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), V3(0.36 - fire_kick, -0.02, tz + 0.00), 0.042), armor_mat);
                h = h.u(sd_box(p, V3(0.36 - fire_kick, 0.04, tz + 0.01), V3(0.32, 0.034, 0.050), 0.007), Mat::WeaponMetal);
            } else {
                h = h.u(sd_wedge(p, V3(-0.17, 0.0, tz + 0.06), V3(0.09, 0.15, 0.19), 0.02, 0.03, 0.02, 0.016), Mat::TitaniumBright);
                for s in [-1.0f32, 1.0] {
                    if faction == FAC_CHIMERA {
                        h = h.u(sd_taper_cap(p, V3(-0.18, s * 0.12, tz + 0.14), V3(-0.34, s * 0.62, tz + 0.50), 0.088, 0.018), Mat::HullLight);
                        h = h.u(sd_taper_cap(p, V3(-0.20, s * 0.16, tz + 0.22), V3(-0.38, s * 0.60, tz + 0.54), 0.034, 0.010), Mat::FactionTrim);
                    } else {
                        h = h.u(sd_taper_cap(p, V3(-0.18, s * 0.16, tz + 0.12), V3(-0.28, s * 0.58, tz + 0.44), 0.092, 0.036), Mat::HullLight);
                        h = h.u(sd_taper_cap(p, V3(-0.18, s * 0.22, tz + 0.22), V3(-0.26, s * 0.56, tz + 0.48), 0.045, 0.020), Mat::TeamBright);
                    }
                    h = h.u(sd_cyl_z(p, V3(-0.21, s * 0.25, tz - 0.03), 0.062, 0.055), Mat::ChromePiston);
                    let plume_h = if jet_boost { 0.34 } else { 0.22 };
                    let p_mat = if jet_boost { Mat::GlowOrange } else { Mat::FactionGlow };
                    h = h.u(sd_capsule(p, V3(-0.21, s * 0.25, tz - 0.06), V3(-0.28, s * 0.30, tz - 0.08 - plume_h), 0.054), p_mat);
                }
                let rp = p.sub(V3(0.30 - fire_kick, 0.02, tz + 0.01)).rot_z(0.95, 0.31);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.22 - fire_kick, 0.12, tz - 0.01), 0.044), armor_mat);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), V3(0.32 - fire_kick, -0.04, tz + 0.00), 0.042), armor_mat);
                h = h.u(sd_box(rp, V3(0.05, 0.0, 0.0), V3(0.28, 0.032, 0.048), 0.007), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(rp, V3(0.36, 0.0, 0.01), 0.018, 0.10), Mat::ChromePiston);
                h = h.u(sd_box(rp, V3(0.14, 0.0, 0.012), V3(0.08, 0.018, 0.014), 0.003), Mat::FactionGlow);
            }
        }
        // 5: CHASSIS_INF_PHASE
        //    - [68] MNT (Mantis Stalkers) & [2] PHS: Crouched dual-energy-blade mantis assassins!
        //    - [72] MRG (Mirage Holo-EW): Standing/floating cyber-specialist ringed by BRIGHT SUSPENDED HOLOGRAPHIC PROJECTION HALO + DORSAL ECM EMITTER SPINE!
        //    - [78] PHT (Phantom Saboteurs): Low-slung hooded stealth infiltrators w/ TWIN SHOULDER MICRO-MISSILE/DEMO PACKS + LONG SILENCED RAIL-CARBINE!
        5 => {
            if is_mrg {
                // ---- [72] MRG (MIRAGE HOLO-EW): Floating cyber-specialist ringed by bright suspended holo-halo + tall arched dorsal ECM emitter spine! ----
                // Tall dramatic arched dorsal ECM emitter spine crest curving high behind head!
                h = h.u(sd_taper_cap(p, V3(-0.18, 0.0, tz - 0.06), V3(-0.34, 0.0, tz + 0.72), 0.072, 0.024), Mat::FactionTrim);
                for k in 0..4 {
                    let sz = tz + 0.08 + (k as f32) * 0.18;
                    let sx = -0.22 - (k as f32) * 0.04;
                    h = h.u(sd_box(p, V3(sx, 0.0, sz), V3(0.068, 0.12 - (k as f32) * 0.015, 0.028), 0.005), Mat::FactionGlow);
                }
                h = h.u(sd_sphere(p, V3(-0.34, 0.0, tz + 0.76), 0.066), Mat::GlowCyan);
                // ICONIC BRIGHT SUSPENDED HOLOGRAPHIC PROJECTION HALO ORBITING AROUND TORSO / SHOULDERS!
                let hp = p.sub(V3(0.02, 0.0, tz + 0.14)).rot_y(0.95, 0.31);
                h = h.u(sd_torus_z(hp, V3(0.0, 0.0, 0.0), 0.44, 0.042), Mat::FactionGlow);
                let hp2 = p.sub(V3(0.02, 0.0, tz + 0.46)).rot_y(0.94, -0.34);
                h = h.u(sd_torus_z(hp2, V3(0.0, 0.0, 0.0), 0.30, 0.028), Mat::GlowCyan);
                // Raised holographic projector arms (NO dual mantis blades!)
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_capsule(p, V3(0.02, s * 0.22, tz + 0.08), V3(0.24, s * 0.28, tz + 0.18), 0.040), Mat::HullLight);
                    h = h.u(sd_sphere(p, V3(0.28, s * 0.30, tz + 0.20), 0.062), Mat::FactionGlow);
                }
            } else if is_pht {
                // ---- [78] PHT (PHANTOM SABOTEURS): Low-slung hooded stealth infiltrators w/ TWIN SHOULDER DEMO/MICRO-MISSILE PACKS + LONG SILENCED RAIL-CARBINE! ----
                h = h.u(sd_wedge(p, head.add(V3(-0.04, 0.0, 0.04)), V3(0.16, 0.16, 0.15), 0.04, 0.04, 0.04, 0.020), Mat::TrenchCloth);
                // ICONIC TWIN BULKY SHOULDER MICRO-MISSILE / DEMOLITION PACKS rising prominently above both shoulders!
                for s in [-1.0f32, 1.0] {
                    let pk = V3(-0.20, s * 0.30, tz + 0.38);
                    h = h.u(sd_box(p, pk, V3(0.155, 0.125, 0.22), 0.016), Mat::TitaniumBright);
                    h = h.u(sd_box(p, pk.add(V3(0.14, 0.0, 0.09)), V3(0.036, 0.090, 0.070), 0.005), Mat::GlowOrange);
                    h = h.u(sd_box(p, pk.add(V3(0.14, 0.0, -0.07)), V3(0.036, 0.090, 0.070), 0.005), Mat::FactionGlow);
                }
                // Extra-long silenced stealth rail-carbine held forward (completely distinct from Mantis twin blades!)
                h = h.u(sd_capsule(p, V3(0.02,  0.21, tz + 0.04), V3(0.26 - fire_kick, 0.10, tz - 0.02), 0.042), Mat::TrenchCloth);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), V3(0.42 - fire_kick, 0.01, tz - 0.01), 0.040), Mat::TrenchCloth);
                h = h.u(sd_box(p, V3(0.38 - fire_kick, 0.04, tz + 0.00), V3(0.36, 0.038, 0.056), 0.007), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(p, V3(0.90 - fire_kick, 0.04, tz + 0.01), 0.044, 0.26), Mat::TitaniumBright);
                h = h.u(sd_box(p, V3(0.56 - fire_kick, 0.04, tz + 0.052), V3(0.32, 0.022, 0.024), 0.004), Mat::FactionGlow);
            } else {
                // Classic [68] MNT (Mantis Stalkers) & [2] PHS: Crouched dual-energy-blade mantis assassins!
                h = h.u(sd_box(p, V3(-0.14, 0.0, tz + 0.04), V3(0.060, 0.105, 0.18), 0.014), Mat::ArmorTrim);
                for k in 0..4 {
                    let zp = tz - 0.09 + (k as f32) * 0.082;
                    h = h.u(sd_box(p, V3(-0.19, 0.0, zp), V3(0.046, 0.075, 0.024), 0.005), Mat::FactionGlow);
                }
                h = h.u(sd_wedge(p, head.add(V3(-0.04, 0.0, 0.02)), V3(0.145, 0.145, 0.135), 0.04, 0.04, 0.04, 0.018), Mat::TrenchCloth);
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_capsule(p, V3(0.03, s * 0.21, tz + 0.05), V3(0.26, s * 0.22, tz + 0.00), 0.042), Mat::TrenchCloth);
                    h = h.u(sd_box(p, V3(0.36, s * 0.22, tz + 0.010), V3(0.14, 0.030, 0.044), 0.006), Mat::WeaponMetal);
                    h = h.u(sd_taper_cap(p, V3(0.34, s * 0.23, tz + 0.02), V3(0.74, s * 0.26, tz - 0.04), 0.032, 0.008), Mat::FactionGlow);
                }
            }
        }
        // 6: CHASSIS_INF_SNIPER ([3]/[46]/[76] Long Sniper vs [113] SPZ Crouched Thermal Razvedka Commando!)
        6 => {
            if is_spz {
                // ---- [113] SPZ (SPETSNAZ RAZVEDKA): Crouched Hooded Commando + Compact Suppressed Rifle + Back Shmel Tube! ----
                h = h.u(sd_wedge(p, head.add(V3(-0.04, 0.0, 0.04)), V3(0.16, 0.16, 0.15), 0.04, 0.04, 0.04, 0.020), Mat::TrenchCloth);
                h = h.u(sd_capsule(p, V3(-0.24, -0.18, tz - 0.10), V3(-0.24, 0.22, tz + 0.44), 0.082), Mat::HazardYellow);
                h = h.u(sd_sphere(p, V3(-0.24, 0.22, tz + 0.46), 0.088), Mat::GlowOrange);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.04), V3(0.24 - fire_kick, 0.10, tz - 0.01), 0.042), Mat::TrenchCloth);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), V3(0.36 - fire_kick, 0.00, tz - 0.01), 0.040), Mat::TrenchCloth);
                h = h.u(sd_box(p, V3(0.34 - fire_kick, 0.04, tz + 0.00), V3(0.26, 0.038, 0.052), 0.007), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(p, V3(0.68 - fire_kick, 0.04, tz + 0.01), 0.036, 0.16), Mat::ArmorTrim);
            } else {
                h = h.u(sd_wedge(p, V3(-0.06, 0.0, tz - 0.16), V3(0.18, 0.23, 0.34), -0.02, -0.08, -0.05, 0.024), if faction == FAC_CHIMERA { Mat::TrenchCloth } else { Mat::CamoOlive });
                h = h.u(sd_wedge(p, head.add(V3(-0.03, 0.0, 0.02)), V3(0.145, 0.145, 0.13), 0.04, 0.04, 0.04, 0.02), if faction == FAC_CHIMERA { Mat::TrenchCloth } else { Mat::CamoOlive });
                h = h.u(sd_capsule(p, V3(0.02, 0.20, tz + 0.05), V3(0.23 - fire_kick, 0.10, tz + 0.01), 0.042), armor_mat);
                h = h.u(sd_capsule(p, V3(0.02, -0.20, tz + 0.04), V3(0.38 - fire_kick, 0.03, tz + 0.01), 0.040), armor_mat);
                h = h.u(sd_box(p, V3(0.46 - fire_kick, 0.05, tz + 0.02), V3(0.46, 0.034, 0.048), 0.007), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(p, V3(0.98 - fire_kick, 0.05, tz + 0.025), 0.022, 0.16), Mat::ChromePiston);
                h = h.u(sd_cyl_x(p, V3(0.34 - fire_kick, 0.05, tz + 0.095), 0.030, 0.12), Mat::ArmorTrim);
                h = h.u(sd_sphere(p, V3(0.47 - fire_kick, 0.05, tz + 0.095), 0.032), Mat::FactionGlow);
                h = h.u(sd_box(p, V3(0.56 - fire_kick, 0.05, tz + 0.03), V3(0.16, 0.016, 0.016), 0.003), Mat::FactionGlow);
            }
        }
        // 7: CHASSIS_INF_EXOSUIT ([40] Piston Exo, [97] Solaris Plasma-Eng, [124] Chitin-Guard Inf!)
        7 => {
            if is_flm {
                // ---- [97] FLM (SOLARIS PLASMA-ENG): Ceramic-White Exo + Glowing Cyan Dorsal Plasma Tank + Wide Plasma Thrower! ----
                h = h.u(sd_cyl_z(p, V3(-0.24, 0.0, tz + 0.10), 0.16, 0.28), Mat::TitaniumBright);
                h = h.u(sd_cyl_z(p, V3(-0.24, 0.0, tz + 0.10), 0.175, 0.12), Mat::GlowCyan);
                h = h.u(sd_sphere(p, V3(-0.24, 0.0, tz + 0.39), 0.14), Mat::GlowCyan);
                h = h.u(sd_capsule(p, V3(0.02, 0.28, tz + 0.04), V3(0.28 - fire_kick, 0.14, tz - 0.06), 0.060), Mat::TitaniumBright);
                h = h.u(sd_capsule(p, V3(0.02, -0.28, tz + 0.04), V3(0.40 - fire_kick, -0.02, tz - 0.06), 0.058), Mat::TitaniumBright);
                h = h.u(sd_cyl_x(p, V3(0.48 - fire_kick, 0.06, tz - 0.05), 0.088, 0.30), Mat::WeaponMetal);
                h = h.u(sd_sphere(p, V3(0.84 - fire_kick, 0.06, tz - 0.05), 0.115), Mat::GlowCyan);
            } else if is_chtn {
                // ---- [124] CHTN (CHITIN-GUARD INF): Spiked Obsidian Carapace + Twin Bone Shoulder Ridges + Long Rail-Rifle! ----
                h = h.u(sd_wedge(p, V3(-0.18, 0.0, tz + 0.12), V3(0.16, 0.24, 0.24), 0.06, 0.06, 0.06, 0.020), Mat::HullDark);
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_taper_cap(p, V3(-0.08, s * 0.26, tz + 0.20), V3(-0.34, s * 0.42, tz + 0.56), 0.072, 0.016), Mat::FactionTrim);
                }
                h = h.u(sd_capsule(p, V3(0.02, 0.28, tz + 0.04), V3(0.28 - fire_kick, 0.12, tz + 0.00), 0.058), Mat::HullMid);
                h = h.u(sd_capsule(p, V3(0.02, -0.28, tz + 0.04), V3(0.42 - fire_kick, 0.00, tz + 0.00), 0.056), Mat::HullMid);
                h = h.u(sd_box(p, V3(0.46 - fire_kick, 0.05, tz + 0.01), V3(0.38, 0.048, 0.064), 0.008), Mat::WeaponMetal);
                h = h.u(sd_box(p, V3(0.56 - fire_kick, 0.05, tz + 0.062), V3(0.28, 0.022, 0.022), 0.004), Mat::FactionGlow);
            } else {
                // Classic [40] Piston Exosuits: Huge hunched industrial roll-cage reactor + exhaust stacks!
                h = h.u(sd_wedge(p, V3(-0.14, 0.0, tz + 0.22), V3(0.22, 0.30, 0.24), 0.06, 0.06, 0.04, 0.026), Mat::HullMid);
                h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.44), V3(0.16, 0.24, 0.045), 0.010), Mat::HazardYellow);
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_cyl_z(p, V3(-0.24, s * 0.24, tz + 0.44), 0.048, 0.20), Mat::RustOxide);
                    h = h.u(sd_cyl_z(p, V3(-0.24, s * 0.24, tz + 0.62), 0.058, 0.025), Mat::CopperMuzzle);
                }
                h = h.u(sd_capsule(p, V3(0.02, 0.33, tz + 0.08), V3(0.32 - fire_kick, 0.28, tz - 0.04), 0.082), Mat::HullLight);
                h = h.u(sd_box(p, V3(0.46 - fire_kick, 0.28, tz - 0.04), V3(0.28, 0.075, 0.085), 0.012), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(p, V3(0.76 - fire_kick, 0.28, tz - 0.04), 0.036, 0.14), Mat::CopperMuzzle);
                h = h.u(sd_capsule(p, V3(0.02, -0.33, tz + 0.08), V3(0.28, -0.30, tz - 0.04), 0.082), Mat::HullLight);
                h = h.u(sd_box(p, V3(0.36, -0.32, tz - 0.04), V3(0.12, 0.11, 0.16), 0.016), Mat::HazardYellow);
                h = h.u(sd_box(p, V3(-0.34, 0.0, tz + 0.12), V3(0.036, 0.16, 0.12), 0.006), Mat::FactionGlow);
            }
        }
        // 8: CHASSIS_INF_OVERSEER ([36]/[67] Floating Halo vs [108] OCMD Commissar Banner Spire + Command Shield!)
        8 => {
            if is_ocmd {
                // ---- [108] OCMD (COMMISSAR INF-CV): Tall Furnace-Gold Banner Pole + Heavy Command Shield! ----
                h = h.u(sd_box(p, V3(-0.18, 0.0, tz + 0.05), V3(0.12, 0.16, 0.20), 0.016), Mat::ArmorTrim);
                // Tall towering command banner pole + waving rectangular furnace-gold standard!
                h = h.u(sd_capsule(p, V3(-0.20, 0.14, tz + 0.16), V3(-0.20, 0.14, tz + 0.84), 0.028), Mat::ChromePiston);
                h = h.u(sd_box(p, V3(-0.36, 0.14, tz + 0.68), V3(0.18, 0.032, 0.16), 0.006), Mat::GlowGold);
                h = h.u(sd_sphere(p, V3(-0.20, 0.14, tz + 0.88), 0.062), Mat::FactionGlow);
                // Front armored command buckler shield on left arm + heavy sidearm!
                h = h.u(sd_box(p, V3(0.24, -0.26, tz - 0.02), V3(0.055, 0.16, 0.28), 0.012), Mat::HazardYellow);
                h = h.u(sd_capsule(p, V3(0.02, 0.22, tz + 0.06), V3(0.28 - fire_kick, 0.12, tz + 0.02), 0.046), armor_mat);
                h = h.u(sd_box(p, V3(0.38 - fire_kick, 0.10, tz + 0.03), V3(0.20, 0.040, 0.056), 0.008), Mat::WeaponMetal);
            } else {
                h = h.u(sd_box(p, V3(-0.16, 0.0, tz + 0.05), V3(0.10, 0.15, 0.19), 0.016), Mat::ArmorTrim);
                let halo_c = V3(-0.04, 0.0, tz + 0.68);
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_capsule(p, V3(-0.16, s * 0.14, tz + 0.20), halo_c.add(V3(-0.08, s * 0.22, -0.02)), 0.022), Mat::ChromePiston);
                }
                let halo_mat = if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::GlowGold };
                h = h.u(sd_torus_z(p, halo_c, 0.28, 0.042), halo_mat);
                h = h.u(sd_sphere(p, halo_c, 0.082), Mat::FactionGlow);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.24 - fire_kick, 0.10, tz + 0.02), 0.044), armor_mat);
                h = h.u(sd_box(p, V3(0.36 - fire_kick, 0.08, tz + 0.02), V3(0.22, 0.048, 0.062), 0.008), Mat::WeaponMetal);
                h = h.u(sd_cyl_x(p, V3(0.56 - fire_kick, 0.08, tz + 0.02), 0.068, 0.055), Mat::FactionGlow);
            }
        }
        // 9: CHASSIS_CMD_MAST (Infantry CV: [8] AEGIS Praetor vs [122] CHIMERA Veil Garrison-CV!)
        9 => {
            if is_vcmd {
                // ---- [122] VCMD (VEIL GARRISON-CV): Hooded Obsidian Commander + Twin Curved Horns + Floating Magenta Diamond! ----
                h = h.u(sd_wedge(p, head.add(V3(-0.04, 0.0, 0.04)), V3(0.16, 0.16, 0.15), 0.04, 0.04, 0.04, 0.020), Mat::TrenchCloth);
                for s in [-1.0f32, 1.0] {
                    h = h.u(sd_taper_cap(p, head.add(V3(-0.04, s * 0.10, 0.10)), head.add(V3(-0.22, s * 0.30, 0.42)), 0.048, 0.012), Mat::FactionTrim);
                }
                // Floating glowing magenta octahedron/diamond command crystal hovering above hood!
                h = h.u(sd_sphere(p, V3(-0.04, 0.0, tz + 0.72), 0.115), Mat::FactionGlow);
                h = h.u(sd_torus_z(p, V3(-0.04, 0.0, tz + 0.72), 0.20, 0.028), Mat::GlowGold);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.24 - fire_kick, 0.10, tz + 0.02), 0.042), armor_mat);
                h = h.u(sd_box(p, V3(0.36 - fire_kick, 0.08, tz + 0.025), V3(0.24, 0.032, 0.046), 0.007), Mat::WeaponMetal);
            } else {
                h = h.u(sd_box(p, V3(-0.16, 0.0, tz + 0.05), V3(0.105, 0.155, 0.19), 0.016), Mat::HullMid);
                h = h.u(sd_box(p, V3(-0.26, 0.0, tz + 0.06), V3(0.024, 0.10, 0.08), 0.005), Mat::GlowGold);
                h = h.u(sd_capsule(p, V3(-0.18, 0.11, tz + 0.20), V3(-0.18, 0.11, tz + 0.68), 0.022), Mat::ChromePiston);
                h = h.u(sd_torus_z(p, V3(-0.18, 0.11, tz + 0.68), 0.115, 0.024), Mat::GlowGold);
                h = h.u(sd_sphere(p, V3(-0.18, 0.11, tz + 0.68), 0.048), Mat::GlowGold);
                h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.05), V3(0.22, -0.14, tz + 0.08), 0.042), armor_mat);
                h = h.u(sd_box(p, V3(0.26, -0.13, tz + 0.13), V3(0.045, 0.075, 0.052), 0.006), Mat::FactionGlow);
                h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.22 - fire_kick, 0.10, tz + 0.02), 0.042), armor_mat);
                h = h.u(sd_box(p, V3(0.32 - fire_kick, 0.08, tz + 0.025), V3(0.20, 0.034, 0.048), 0.007), Mat::WeaponMetal);
            }
        }
        // 10: CHASSIS_VEH_EW (AEGIS Infantry Jammer) — Backpack Angled Radar Dish + Tall EW Whip + Flak Tube!
        _ => {
            h = h.u(sd_box(p, V3(-0.18, 0.0, tz + 0.05), V3(0.115, 0.165, 0.21), 0.016), Mat::ArmorTrim);
            h = h.u(sd_box(p, V3(-0.285, 0.0, tz + 0.07), V3(0.024, 0.12, 0.045), 0.006), Mat::GlowMagenta);
            h = h.u(sd_capsule(p, V3(-0.20, -0.14, tz + 0.22), V3(-0.20, -0.14, tz + 0.72), 0.016), Mat::ChromePiston);
            h = h.u(sd_sphere(p, V3(-0.20, -0.14, tz + 0.73), 0.036), Mat::GlowMagenta);
            h = h.u(sd_capsule(p, V3(-0.18, 0.14, tz + 0.20), V3(-0.16, 0.19, tz + 0.37), 0.020), Mat::TitaniumBright);
            let dish_p = p.sub(V3(-0.15, 0.19, tz + 0.39)).rot_y(0.92, -0.39);
            h = h.u(sd_cyl_x(dish_p, V3(0.01, 0.0, 0.0), 0.135, 0.024), Mat::GlowMagenta);
            h = h.u(sd_cyl_x(dish_p, V3(-0.025, 0.0, 0.0), 0.142, 0.018), Mat::TitaniumBright);
            h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.24 - fire_kick, 0.10, tz + 0.02), 0.044), armor_mat);
            h = h.u(sd_cyl_x(p, V3(0.32 - fire_kick, 0.08, tz + 0.03), 0.068, 0.26), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(p, V3(0.57 - fire_kick, 0.08, tz + 0.03), 0.078, 0.032), Mat::HazardYellow);
        }
    }

    if anim == 5 && kind_idx != 4 {
        let fx = match kind_idx {
            6 => 1.08,
            2 => 0.88,
            3 => 1.00,
            7 => 0.86,
            _ => 0.65,
        };
        h = h.u(sd_sphere(p, V3(fx, 0.07, tz + 0.025), 0.072), Mat::GlowOrange);
    }

    h
}

// ============================================================================
// 70/20/10 Blade Runner Faction Material Palettes + Crisp Team 0/1 IFF
// ============================================================================

#[inline(always)]
fn material_rgb(m: Mat, faction: u8, team: u8) -> (f32, f32, f32, f32, bool) {
    let is_blue = team == 0;
    match m {
        // ---- 70% Studio-Calibrated Chassis Armor (Lifted +40% for crisp RTS readability over dark ash!) ----
        Mat::HullDark => match faction {
            FAC_FERRUM  => (0.24, 0.21, 0.19, 0.44, false), // Cast-Iron Shadow
            FAC_CHIMERA => (0.19, 0.16, 0.27, 0.74, false), // Deep Obsidian Shadow
            _           => (0.23, 0.27, 0.34, 0.54, false), // Gunmetal Slate Shadow
        },
        Mat::HullMid => match faction {
            FAC_FERRUM  => (0.44, 0.39, 0.34, 0.56, false), // Weathered Riveted Cast-Steel
            FAC_CHIMERA => (0.34, 0.29, 0.46, 0.84, false), // Satin Obsidian-Violet Carapace
            _           => (0.40, 0.46, 0.55, 0.68, false), // Matte Ceramic Gunmetal Slate
        },
        Mat::HullLight => match faction {
            FAC_FERRUM  => (0.61, 0.54, 0.47, 0.68, false), // Brushed Foundry Upper Plate
            FAC_CHIMERA => (0.50, 0.44, 0.64, 0.90, false), // Lit Obsidian-Silver Carapace
            _           => (0.59, 0.66, 0.76, 0.80, false), // Matte Titanium-Slate Upper Plate
        },
        Mat::TitaniumBright => match faction {
            FAC_FERRUM  => (0.76, 0.70, 0.61, 0.82, false), // Brushed Industrial Steel Roof
            FAC_CHIMERA => (0.82, 0.80, 0.88, 0.94, false), // Pearlescent Bone-White Crest
            _           => (0.78, 0.84, 0.92, 0.88, false), // Matte Titanium Bright Roof
        },

        // ---- 20% Secondary Structural Trim & Mechanical Detail ----
        Mat::FactionTrim => match faction {
            FAC_FERRUM  => (0.90, 0.60, 0.16, 0.48, false), // Industrial Ochre Hazard Trim
            FAC_CHIMERA => (0.84, 0.80, 0.88, 0.96, false), // Chrome Bone Ribs & Needle Fins
            _           => (0.68, 0.75, 0.84, 0.84, false), // Matte Titanium Stealth Chamfers
        },
        Mat::ArmorTrim => match faction {
            FAC_FERRUM  => (0.28, 0.25, 0.23, 0.68, false),
            FAC_CHIMERA => (0.22, 0.19, 0.31, 0.88, false),
            _           => (0.26, 0.31, 0.38, 0.78, false),
        },
        Mat::WeaponMetal => match faction {
            FAC_FERRUM  => (0.34, 0.31, 0.29, 0.86, false),
            FAC_CHIMERA => (0.29, 0.26, 0.38, 0.94, false),
            _           => (0.34, 0.39, 0.46, 0.90, false),
        },
        Mat::HazardYellow => match faction {
            FAC_FERRUM  => (0.94, 0.64, 0.14, 0.44, false), // Bold Industrial Ochre Hazard Stripes
            FAC_CHIMERA => (0.80, 0.75, 0.84, 0.86, false), // Chrome Bone Striping
            _           => (0.90, 0.70, 0.22, 0.44, false),
        },
        Mat::CamoOlive => match faction {
            FAC_FERRUM  => (0.46, 0.41, 0.33, 0.28, false),
            FAC_CHIMERA => (0.40, 0.34, 0.52, 0.48, false),
            _           => (0.44, 0.48, 0.46, 0.26, false),
        },
        Mat::RubberDark     => (0.17, 0.18, 0.20, 0.18, false),
        Mat::ChromePiston   => (0.86, 0.90, 0.96, 0.98, false),
        Mat::ClothDark => match faction {
            FAC_FERRUM  => (0.28, 0.25, 0.22, 0.18, false),
            FAC_CHIMERA => (0.28, 0.24, 0.38, 0.34, false),
            _           => (0.27, 0.31, 0.38, 0.18, false),
        },
        Mat::TrenchCloth => match faction {
            FAC_FERRUM  => (0.34, 0.29, 0.25, 0.22, false),
            FAC_CHIMERA => (0.38, 0.32, 0.50, 0.46, false),
            _           => (0.26, 0.30, 0.38, 0.24, false),
        },
        Mat::RustOxide => match faction {
            FAC_FERRUM  => (0.66, 0.34, 0.18, 0.40, false),
            FAC_CHIMERA => (0.36, 0.28, 0.46, 0.64, false),
            _           => (0.54, 0.40, 0.32, 0.38, false),
        },
        Mat::CopperMuzzle   => (0.76, 0.48, 0.26, 0.84, false),

        // ---- Crisp Team 0 (Tactical Steel-Blue) vs Team 1 (Crimson) IFF Markings! ----
        Mat::TeamMain   => if is_blue { (0.20, 0.64, 0.90, 0.72, false) } else { (0.86, 0.22, 0.28, 0.72, false) },
        Mat::TeamBright => if is_blue { (0.40, 0.86, 1.00, 0.80, false) } else { (1.00, 0.40, 0.34, 0.80, false) },

        // ---- 10% High-Saturation Emissive Focal Accents ----
        Mat::FactionGlow => match faction {
            FAC_FERRUM  => (1.00, 0.42, 0.10, 0.0, true), // Furnace Orange (#FF6B1A)
            FAC_CHIMERA => (0.90, 0.10, 0.82, 0.0, true), // Toxic Magenta/Violet (#E619D1)
            _           => (0.00, 0.90, 1.00, 0.0, true), // Electric Cyan (#00E5FF)
        },
        Mat::TeamGlow       => if is_blue { (0.14, 0.88, 1.00, 0.0, true) } else { (1.00, 0.22, 0.28, 0.0, true) },
        Mat::GlowHeadlight  => (1.00, 0.82, 0.42, 0.0, true),
        Mat::GlowOrange     => (1.00, 0.45, 0.12, 0.0, true),
        Mat::GlowCyan       => (0.04, 0.92, 1.00, 0.0, true),
        Mat::GlowGold       => (1.00, 0.78, 0.22, 0.0, true),
        Mat::GlowMagenta    => (0.92, 0.14, 0.82, 0.0, true),
        Mat::GlowBioGreen   => (0.24, 0.96, 0.34, 0.0, true),
    }
}

#[inline(always)]
fn surf_hash3(ix: i32, iy: i32, iz: i32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(374_761_393)
        .wrapping_add((iy as u32).wrapping_mul(668_265_263))
        .wrapping_add((iz as u32).wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 * (1.0 / 65535.0)
}

#[inline(always)]
fn surf_noise3(p: V3) -> f32 {
    let ix = fast_floor(p.0);
    let iy = fast_floor(p.1);
    let iz = fast_floor(p.2);
    let fx = p.0 - ix as f32;
    let fy = p.1 - iy as f32;
    let fz = p.2 - iz as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let uz = fz * fz * (3.0 - 2.0 * fz);
    let c000 = surf_hash3(ix, iy, iz);
    let c100 = surf_hash3(ix + 1, iy, iz);
    let c010 = surf_hash3(ix, iy + 1, iz);
    let c110 = surf_hash3(ix + 1, iy + 1, iz);
    let c001 = surf_hash3(ix, iy, iz + 1);
    let c101 = surf_hash3(ix + 1, iy, iz + 1);
    let c011 = surf_hash3(ix, iy + 1, iz + 1);
    let c111 = surf_hash3(ix + 1, iy + 1, iz + 1);
    let x00 = c000 + (c100 - c000) * ux;
    let x10 = c010 + (c110 - c010) * ux;
    let x01 = c001 + (c101 - c001) * ux;
    let x11 = c011 + (c111 - c011) * ux;
    let y0 = x00 + (x10 - x00) * uy;
    let y1 = x01 + (x11 - x01) * uy;
    y0 + (y1 - y0) * uz
}

const BAYER4_OFF: [f32; 16] = [
    (0.0 / 16.0 - 0.5) * 0.036,  0.0,                         (2.0 / 16.0 - 0.5) * 0.036,  (10.0 / 16.0 - 0.5) * 0.036,
    (12.0 / 16.0 - 0.5) * 0.036, (4.0 / 16.0 - 0.5) * 0.036,  (14.0 / 16.0 - 0.5) * 0.036, (6.0 / 16.0 - 0.5) * 0.036,
    (3.0 / 16.0 - 0.5) * 0.036,  (11.0 / 16.0 - 0.5) * 0.036, (1.0 / 16.0 - 0.5) * 0.036,  (9.0 / 16.0 - 0.5) * 0.036,
    (15.0 / 16.0 - 0.5) * 0.036, (7.0 / 16.0 - 0.5) * 0.036,  (13.0 / 16.0 - 0.5) * 0.036, (5.0 / 16.0 - 0.5) * 0.036,
];

/// Inigo Quilez 4-tap tetrahedron gradient (33% fewer SDF evaluations than 6-tap central diff, O(e^2) accuracy!).
#[inline(always)]
fn calc_normal(p: V3, kind: ModelKind, faction: u8, unit_id: u8, anim: u8, pose: &FramePose) -> V3 {
    let e = 0.0032;
    let d0 = eval_model(V3(p.0 + e, p.1 - e, p.2 - e), kind, faction, unit_id, anim, pose).d;
    let d1 = eval_model(V3(p.0 - e, p.1 - e, p.2 + e), kind, faction, unit_id, anim, pose).d;
    let d2 = eval_model(V3(p.0 - e, p.1 + e, p.2 - e), kind, faction, unit_id, anim, pose).d;
    let d3 = eval_model(V3(p.0 + e, p.1 + e, p.2 + e), kind, faction, unit_id, anim, pose).d;
    V3(d0 - d1 - d2 + d3, -d0 - d1 + d2 + d3, -d0 + d1 - d2 + d3).norm()
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn march_shadow(ro: V3, rd: V3, kind: ModelKind, faction: u8, unit_id: u8, anim: u8, pose: &FramePose, t_max: f32) -> f32 {
    let mut t = 0.025;
    let mut res = 1.0f32;
    #[cfg(target_arch = "wasm32")]
    let (steps, min_step, max_step) = (8usize, 0.040f32, 0.26f32);
    #[cfg(not(target_arch = "wasm32"))]
    let (steps, min_step, max_step) = (22usize, 0.018f32, 0.16f32);
    for _ in 0..steps {
        let d = eval_model(ro.add(rd.mul(t)), kind, faction, unit_id, anim, pose).d;
        if d < 0.004 { return 0.0; }
        res = res.min(7.5 * d / t);
        t += d.clamp(min_step, max_step);
        if t > t_max { break; }
    }
    res.clamp(0.0, 1.0)
}

#[inline(always)]
fn calc_ao(p: V3, n: V3, kind: ModelKind, faction: u8, unit_id: u8, anim: u8, pose: &FramePose) -> f32 {
    let mut occ = 0.0f32;
    #[cfg(target_arch = "wasm32")]
    {
        let d1 = eval_model(p.add(n.mul(0.055)), kind, faction, unit_id, anim, pose).d;
        occ += (0.055 - d1).max(0.0) * 0.72;
        let d2 = eval_model(p.add(n.mul(0.130)), kind, faction, unit_id, anim, pose).d;
        occ += (0.130 - d2).max(0.0) * 0.45;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut w = 0.55f32;
        for i in 1..=4 {
            let h = 0.042 * (i as f32);
            let d = eval_model(p.add(n.mul(h)), kind, faction, unit_id, anim, pose).d;
            occ += (h - d).max(0.0) * w;
            w *= 0.65;
        }
    }
    (1.0 - occ * 2.3).clamp(0.32, 1.0)
}

pub struct BakedFrame {
    pub w: usize,
    pub h: usize,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub pixels: Vec<u32>,
}

/// Generous enclosing bounding sphere `(center_z, radius)` per `(ModelKind, unit_id)` so ZERO barrels,
/// masts, crane booms, quad-legs, shields, Faraday cages, halos, or wingtips are ever clipped!
#[inline(always)]
fn model_bounds(kind: ModelKind, unit_id: u8) -> (f32, f32) {
    match kind {
        ModelKind::MechStriderLegs  => match unit_id {
            UID_AEG_SGM  => (0.54, 1.48),
            UID_AEG_CMDH => (0.58, 1.38),
            _ => (0.52, 1.30),
        },
        ModelKind::MechStriderTorso => match unit_id {
            UID_AEG_CMDH => (1.58, 1.92),
            UID_AEG_SGM  => (1.32, 1.98),
            _ => (1.34, 1.72),
        },
        ModelKind::MechQuadLegs     => (0.58, 1.88),
        ModelKind::MechQuadTorso    => (1.36, 1.84),
        ModelKind::MechSpiderLegs   => match unit_id {
            UID_CHM_SCMD => (0.70, 1.72),
            UID_CHM_FLY  => (0.62, 1.78),
            _ => (0.56, 1.74),
        },
        ModelKind::MechSpiderTorso  => match unit_id {
            UID_CHM_SCMD => (1.44, 1.82),
            UID_CHM_TACH => (1.24, 1.82),
            UID_CHM_STK  => (1.04, 2.08),
            UID_CHM_FLY  => (1.20, 1.84),
            _ => (1.12, 1.76),
        },
        ModelKind::VehIfvHull | ModelKind::LogTruck | ModelKind::ArtMortar => (0.56, 1.62),
        ModelKind::VehIfvTurret | ModelKind::VehFlameTurret => (0.76, 1.46),
        ModelKind::VehHoverHull => match unit_id {
            UID_CHM_SCR => (0.48, 1.84),
            _ => (0.52, 1.68),
        },
        ModelKind::VehHoverTurret => match unit_id {
            UID_CHM_SCR => (0.72, 1.78),
            _ => (0.76, 1.48),
        },
        ModelKind::VehApc | ModelKind::AaRadarHull | ModelKind::AaSamHull => (0.52, 1.60),
        ModelKind::VehScout => (0.56, 1.48),
        ModelKind::VehMbtHull => match unit_id {
            UID_FER_T80 => (0.58, 1.94),
            _ => (0.52, 1.76),
        },
        ModelKind::VehMbtTurret => match unit_id {
            UID_FER_TCMD => (0.94, 1.86),
            UID_FER_T80  => (0.72, 1.94),
            _ => (0.72, 1.74),
        },
        ModelKind::VehFlameHull => (0.52, 1.76),
        ModelKind::ArtSphHull => match unit_id {
            UID_AEG_CBR => (0.54, 1.84),
            _ => (0.52, 1.76),
        },
        ModelKind::VehTd => (0.56, 2.02),
        ModelKind::VehDrill => (0.48, 1.88),
        ModelKind::LogCrane => (0.82, 2.02),
        ModelKind::CmdMastVeh => (0.72, 1.72),
        ModelKind::VehEw => (0.82, 1.92),
        ModelKind::ArtSphTurret => match unit_id {
            UID_AEG_CBR => (1.04, 2.04),
            _ => (0.96, 1.94),
        },
        ModelKind::ArtMlrs => match unit_id {
            UID_FER_TOS | UID_CHM_SHK | UID_CHM_VNM => (0.72, 1.94),
            _ => (0.72, 1.84),
        },
        ModelKind::AaRadarTurret | ModelKind::AaSamTurret => (0.86, 1.66),
        ModelKind::AirRecon => match unit_id {
            UID_CHM_PDR | UID_CHM_OWL => (0.56, 1.64),
            _ => (0.56, 1.32),
        },
        ModelKind::AirGunship | ModelKind::AirSead => (0.64, 1.72),
        ModelKind::AirSwarm => (0.64, 1.52),
        ModelKind::WreckMechStrider => (0.36, 1.84),
        ModelKind::WreckMechQuad    => (0.38, 1.98),
        ModelKind::WreckMechSpider  => (0.38, 1.86),
        ModelKind::CorpseDroid
        | ModelKind::CorpseDroidShield
        | ModelKind::CorpseDroidHeavyWpn
        | ModelKind::CorpseDroidJetpack
        | ModelKind::CorpseDroidStealth => (0.18, 1.12),
        ModelKind::CorpseDroidExo   => (0.22, 1.22),
        ModelKind::InfOverseer => (0.82, 1.54),
        ModelKind::InfShield if unit_id == UID_AEG_PAC => (0.88, 1.62),
        ModelKind::InfPhase if unit_id == UID_CHM_MRG || unit_id == UID_CHM_PHT => (0.86, 1.60),
        ModelKind::InfLine if unit_id == UID_AEG_REC || unit_id == UID_FER_SAP => (0.76, 1.56),
        _ => (0.68, 1.46),
    }
}

#[inline(always)]
fn model_inv_max_z(kind: ModelKind) -> f32 {
    1.0 / match kind {
        ModelKind::MechStriderLegs | ModelKind::MechStriderTorso
        | ModelKind::MechQuadLegs | ModelKind::MechQuadTorso
        | ModelKind::MechSpiderLegs | ModelKind::MechSpiderTorso => 1.72,
        ModelKind::LogCrane | ModelKind::CmdMastVeh | ModelKind::VehEw
        | ModelKind::ArtSphTurret | ModelKind::ArtMlrs
        | ModelKind::AaRadarTurret | ModelKind::AaSamTurret => 1.35,
        ModelKind::VehIfvHull | ModelKind::VehIfvTurret | ModelKind::LogTruck
        | ModelKind::VehApc | ModelKind::VehScout | ModelKind::VehHoverHull
        | ModelKind::VehHoverTurret | ModelKind::VehMbtHull | ModelKind::VehMbtTurret
        | ModelKind::VehTd | ModelKind::VehFlameHull | ModelKind::VehFlameTurret
        | ModelKind::VehDrill | ModelKind::ArtMortar | ModelKind::ArtSphHull
        | ModelKind::AaRadarHull | ModelKind::AaSamHull => 1.00,
        ModelKind::AirRecon | ModelKind::AirGunship | ModelKind::AirSead | ModelKind::AirSwarm => 0.96,
        ModelKind::WreckMechStrider | ModelKind::WreckMechQuad | ModelKind::WreckMechSpider => 0.82,
        ModelKind::CorpseDroid
        | ModelKind::CorpseDroidShield
        | ModelKind::CorpseDroidHeavyWpn
        | ModelKind::CorpseDroidJetpack
        | ModelKind::CorpseDroidStealth
        | ModelKind::CorpseDroidExo => 0.48,
        _ => 1.38,
    }
}

#[inline(always)]
fn scale_rgb(px: u32, mul_256: u32) -> u32 {
    let r = ((((px >> 16) & 0xff) * mul_256) >> 8).min(255);
    let g = ((((px >> 8) & 0xff) * mul_256) >> 8).min(255);
    let b = (((px & 0xff) * mul_256) >> 8).min(255);
    OPAQUE_FLAG | (r << 16) | (g << 8) | b
}

#[inline(always)]
fn add_bevel_hi(px: u32, boost: u32) -> u32 {
    let r = (((px >> 16) & 0xff) + boost).min(255);
    let g = (((px >> 8) & 0xff) + boost + 3).min(255);
    let b = ((px & 0xff) + boost + 8).min(255);
    OPAQUE_FLAG | (r << 16) | (g << 8) | b
}

struct BakeScratch {
    emissive0: Vec<u32>,
    emissive1: Vec<u32>,
    depth_buf: Vec<f32>,
    norm_buf: Vec<V3>,
    mat_buf: Vec<u8>,
    snap: Vec<u32>,
}

impl BakeScratch {
    fn new() -> Self {
        Self {
            emissive0: Vec::new(),
            emissive1: Vec::new(),
            depth_buf: Vec::new(),
            norm_buf: Vec::new(),
            mat_buf: Vec::new(),
            snap: Vec::new(),
        }
    }

    fn prepare(&mut self, n: usize) {
        self.emissive0.clear();
        self.emissive0.resize(n, 0);
        self.emissive1.clear();
        self.emissive1.resize(n, 0);
        self.depth_buf.clear();
        self.depth_buf.resize(n, 1e6);
        self.norm_buf.clear();
        self.norm_buf.resize(n, V3(0.0, 0.0, 1.0));
        self.mat_buf.clear();
        self.mat_buf.resize(n, 255);
        self.snap.resize(n, 0);
    }
}

thread_local! {
    static BAKE_SCRATCH: RefCell<BakeScratch> = RefCell::new(BakeScratch::new());
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn shade_pixel(
    mat: Mat,
    faction: u8,
    team: u8,
    p20: f32,
    p46: f32,
    sh: f32,
    ao: f32,
    seam: f32,
    dota_z_grad: f32,
    sky: f32,
    diff: f32,
    sodium_rim: f32,
    sky_rim: f32,
    edge_boost: f32,
    streak: f32,
    z_norm: f32,
    bayer: f32,
) -> (u32, u32) {
    let (mr, mg, mb, spec_k, is_emit) = material_rgb(mat, faction, team);
    if is_emit {
        let ri = (mr * 255.0 + 0.5) as u32;
        let gi = (mg * 255.0 + 0.5) as u32;
        let bi = (mb * 255.0 + 0.5) as u32;
        let rgb = (ri << 16) | (gi << 8) | bi;
        return (OPAQUE_FLAG | rgb, rgb);
    }

    let spec = (p20 * 0.65 + p46 * 0.90) * spec_k * (0.35 + 0.65 * sh);
    let is_armor = matches!(
        mat,
        Mat::HullMid | Mat::HullLight | Mat::TitaniumBright | Mat::TeamMain | Mat::TeamBright | Mat::RustOxide | Mat::FactionTrim
    );

    let mut ar = mr;
    let mut ag = mg;
    let mut ab = mb;
    // Faction-calibrated weathering: Ferrum gets warm foundry rust, Aegis stays clean, Chimera glossy obsidian!
    let rust_cut = match faction {
        FAC_FERRUM => 0.34,
        FAC_CHIMERA => 0.0,
        _ => 0.18,
    };
    if is_armor && rust_cut > 0.0 && streak < rust_cut && ao < 0.86 {
        let w_rust = ((rust_cut - streak) * 1.45).min(0.52);
        ar = ar * (1.0 - w_rust) + 0.46 * w_rust;
        ag = ag * (1.0 - w_rust) + 0.23 * w_rust;
        ab = ab * (1.0 - w_rust) + 0.11 * w_rust;
    }
    if z_norm < 0.20 && !matches!(mat, Mat::ChromePiston) {
        let mud = (1.0 - z_norm * 5.0) * 0.36;
        ar = ar * (1.0 - mud) + 0.12 * mud;
        ag = ag * (1.0 - mud) + 0.11 * mud;
        ab = ab * (1.0 - mud) + 0.13 * mud;
    }

    // Subtle faction-tuned rim tint (Chimera gets cool-violet chitinous sheen!)
    let (rim_r, rim_g, rim_b) = if faction == FAC_CHIMERA {
        (0.55, 0.36, 1.05)
    } else if faction == FAC_FERRUM {
        (1.32, 0.72, 0.26)
    } else {
        (1.18, 0.66, 0.30)
    };

    let base_l = ao * seam * dota_z_grad;
    let lr = (0.18 + sky * 0.72 + diff * 1.12) * base_l + spec * 0.92 + sodium_rim * rim_r + sky_rim * 0.38 + edge_boost;
    let lg = (0.20 + sky * 0.84 + diff * 1.14) * base_l + spec * 0.96 + sodium_rim * rim_g + sky_rim * 0.82 + edge_boost * 1.04;
    let lb = (0.24 + sky * 1.02 + diff * 1.18) * base_l + spec * 1.04 + sodium_rim * rim_b + sky_rim * 1.04 + edge_boost * 1.10;

    // Smooth continuous 8-bit pre-rendered 3D shading (eliminates harsh 20-step banding & grit static!)
    let cr = (ar * lr + bayer * 0.32).clamp(0.0, 1.0);
    let cg = (ag * lg + bayer * 0.32).clamp(0.0, 1.0);
    let cb = (ab * lb + bayer * 0.32).clamp(0.0, 1.0);
    let ri = (cr * 255.0 + 0.5) as u32;
    let gi = (cg * 255.0 + 0.5) as u32;
    let bi = (cb * 255.0 + 0.5) as u32;
    (OPAQUE_FLAG | (ri << 16) | (gi << 8) | bi, 0)
}

#[allow(clippy::too_many_arguments)]
fn run_ink_and_halo_passes(
    pixels: &mut [u32],
    emissive_mask: &[u32],
    depth_buf: &[f32],
    norm_buf: &[V3],
    mat_buf: &[u8],
    snap: &mut [u32],
    w: usize,
    h: usize,
    min_x: usize,
    max_x: usize,
    min_y: usize,
    max_y: usize,
    px_step: f32,
) {
    // ---- PASS A: Illustrated Pixel-Art Interior Ink Crease Lines + Convex Steel Bevel Catchlights! ----
    let py0 = min_y.max(1);
    let py1 = max_y.min(h - 2);
    let px0 = min_x.max(1);
    let px1 = max_x.min(w - 2);

    snap.copy_from_slice(pixels);
    let depth_thresh = (px_step * 4.5).max(0.11);
    for py in py0..=py1 {
        let row = py * w;
        for px in px0..=px1 {
            let idx = row + px;
            if (snap[idx] & OPAQUE_FLAG) != OPAQUE_FLAG { continue; }
            if emissive_mask[idx] != 0 { continue; }

            let d_c = depth_buf[idx];
            let n_c = norm_buf[idx];
            let m_c = mat_buf[idx];

            let mut max_depth_step = 0.0f32;
            let mut min_ndot = 1.0f32;
            let mut mat_edge = false;
            let mut convex_top_bevel = false;

            for &(ni, is_dr) in &[(idx - 1, false), (idx - w, false), (idx + 1, true), (idx + w, true)] {
                if (snap[ni] & OPAQUE_FLAG) != OPAQUE_FLAG { continue; }
                let d_n = depth_buf[ni];
                let dd = d_c - d_n;
                if dd > max_depth_step { max_depth_step = dd; }
                let nd = n_c.dot(norm_buf[ni]);
                if nd < min_ndot { min_ndot = nd; }
                if m_c != mat_buf[ni] && mat_buf[ni] < 20 {
                    mat_edge = true;
                }
                if is_dr && nd < 0.56 && n_c.2 > 0.35 && norm_buf[ni].2 < n_c.2 - 0.25 && (d_n - d_c).abs() < depth_thresh {
                    convex_top_bevel = true;
                }
            }

            if max_depth_step > depth_thresh {
                pixels[idx] = scale_rgb(snap[idx], 92);
            } else if convex_top_bevel && m_c <= 6 {
                pixels[idx] = add_bevel_hi(snap[idx], 46);
            } else if min_ndot < 0.30 {
                pixels[idx] = scale_rgb(snap[idx], 144);
            } else if mat_edge {
                pixels[idx] = scale_rgb(snap[idx], 182);
            }
        }
    }

    // ---- PASS B: Selective Tech-Noir Outer Silhouette Ink + Radiant Emissive Neon Halo ----
    let by0 = min_y.saturating_sub(1).max(1);
    let by1 = (max_y + 1).min(h - 2);
    let bx0 = min_x.saturating_sub(1).max(1);
    let bx1 = (max_x + 1).min(w - 2);

    snap.copy_from_slice(pixels);
    for py in by0..=by1 {
        let row = py * w;
        for px in bx0..=bx1 {
            let idx = row + px;
            if (snap[idx] & OPAQUE_FLAG) == OPAQUE_FLAG { continue; }
            let adj_solid = (snap[idx - 1] & OPAQUE_FLAG) == OPAQUE_FLAG
                || (snap[idx + 1] & OPAQUE_FLAG) == OPAQUE_FLAG
                || (snap[idx - w] & OPAQUE_FLAG) == OPAQUE_FLAG
                || (snap[idx + w] & OPAQUE_FLAG) == OPAQUE_FLAG;
            if adj_solid {
                let glow = emissive_mask[idx - 1]
                    | emissive_mask[idx + 1]
                    | emissive_mask[idx - w]
                    | emissive_mask[idx + w];
                if glow != 0 {
                    let r = (((glow >> 16) & 0xff) * 172) >> 8;
                    let g = (((glow >> 8) & 0xff) * 172) >> 8;
                    let b = ((glow & 0xff) * 172) >> 8;
                    pixels[idx] = OPAQUE_FLAG | (r << 16) | (g << 8) | b;
                } else {
                    let nbr = if (snap[idx - 1] & OPAQUE_FLAG) == OPAQUE_FLAG { snap[idx - 1] }
                        else if (snap[idx + 1] & OPAQUE_FLAG) == OPAQUE_FLAG { snap[idx + 1] }
                        else if (snap[idx - w] & OPAQUE_FLAG) == OPAQUE_FLAG { snap[idx - w] }
                        else { snap[idx + w] };
                    let nr = ((((nbr >> 16) & 0xff) * 38) >> 8).max(6);
                    let ng = ((((nbr >> 8) & 0xff) * 42) >> 8).max(9);
                    let nb = (((nbr & 0xff) * 52) >> 8).max(14);
                    pixels[idx] = OPAQUE_FLAG | (nr << 16) | (ng << 8) | nb;
                }
            }
        }
    }
}

/// Dual-team raymarcher: renders BOTH Team 0 (Blue) & Team 1 (Red) frames of `(kind, faction, unit_id)`
/// from a SINGLE 3D raymarch/normal/shadow/AO pass — 2x faster cold baking with zero quality loss!
#[allow(clippy::too_many_arguments)]
pub fn bake_iso_frame_pair(
    kind: ModelKind,
    faction: u8,
    unit_id: u8,
    yaw_rad: f32,
    anim: u8,
    w: usize,
    h: usize,
    world_span: f32,
    anchor_y_frac: f32,
    cast_ground_shadow: bool,
) -> (BakedFrame, BakedFrame) {
    let n_px = w * h;
    let mut pixels0 = vec![0u32; n_px];
    let mut pixels1 = vec![0u32; n_px];

    let c_yaw = yaw_rad.cos();
    let s_yaw = yaw_rad.sin();
    let pose = FramePose::new(anim);

    // Orthonormal 2:1 isometric basis (pitch = 30 deg), pre-rotated into model-local space ONCE!
    let inv_s2 = std::f32::consts::FRAC_1_SQRT_2;
    let right_w = V3(inv_s2, -inv_s2, 0.0);
    let up_w    = V3(-0.5 * inv_s2, -0.5 * inv_s2, 0.866_025_4);
    let fwd_w   = V3(-0.866_025_4 * inv_s2, -0.866_025_4 * inv_s2, -0.5);

    let light_w = right_w.mul(-0.58).add(up_w.mul(0.62)).sub(fwd_w.mul(0.52)).norm();
    let rim_w   = right_w.mul(0.65).add(up_w.mul(0.25)).add(fwd_w.mul(0.65)).norm();
    let half_w  = light_w.sub(fwd_w).norm();

    let right     = right_w.rot_z(c_yaw, -s_yaw);
    let up        = up_w.rot_z(c_yaw, -s_yaw);
    let fwd       = fwd_w.rot_z(c_yaw, -s_yaw);
    let light_dir = light_w.rot_z(c_yaw, -s_yaw);
    let rim_dir   = rim_w.rot_z(c_yaw, -s_yaw);
    let half_vec  = half_w.rot_z(c_yaw, -s_yaw);
    let view_dir  = fwd.mul(-1.0);

    let anchor_x = (w as i32) / 2;
    let anchor_y = ((h as f32) * anchor_y_frac + 0.5) as i32;
    let px_step = world_span / (w as f32);

    let cam_dist = 4.6f32;
    let (bz, br) = model_bounds(kind, unit_id);
    let b_center = V3(0.0, 0.0, bz);
    let br_sq = br * br;
    let inv_max_z = model_inv_max_z(kind);
    let inv_fwd_z = if fwd.2.abs() > 1e-5 { -1.0 / fwd.2 } else { 0.0 };

    BAKE_SCRATCH.with(|cell| {
        let mut sc = cell.borrow_mut();
        sc.prepare(n_px);
        let BakeScratch {
            emissive0,
            emissive1,
            depth_buf,
            norm_buf,
            mat_buf,
            snap,
        } = &mut *sc;

        let mut min_x = w;
        let mut max_x = 0usize;
        let mut min_y = h;
        let mut max_y = 0usize;

        let base_ro = fwd.mul(-cam_dist);
        for py in 0..h {
            let v_c = ((anchor_y as f32) - ((py as f32) + 0.5)) * px_step;
            let row_ro = base_ro.add(up.mul(v_c));
            let row_off = py * w;
            let bayer_row = (py & 3) * 4;

            for px in 0..w {
                let u_c = ((px as f32) + 0.5 - (anchor_x as f32)) * px_step;
                let ro = row_ro.add(right.mul(u_c));
                let oc = ro.sub(b_center);
                let b_dot = oc.dot(fwd);
                let c_val = oc.dot(oc) - br_sq;
                let disc = b_dot * b_dot - c_val;

                let mut hit_mat: Option<(V3, Mat, f32)> = None;
                if disc >= 0.0 {
                    let s_disc = disc.sqrt();
                    let mut t = (-b_dot - s_disc).max(0.0);
                    let t_max = (-b_dot + s_disc).min(9.0);
                    #[cfg(target_arch = "wasm32")]
                    let (max_steps, hit_eps, min_step) = (28usize, 0.0045f32, 0.0150f32);
                    #[cfg(not(target_arch = "wasm32"))]
                    let (max_steps, hit_eps, min_step) = (56usize, 0.0020f32, 0.0080f32);
                    for _ in 0..max_steps {
                        if t > t_max { break; }
                        let pos = ro.add(fwd.mul(t));
                        let res = eval_model(pos, kind, faction, unit_id, anim, &pose);
                        if res.d < hit_eps {
                            hit_mat = Some((pos, res.m, t));
                            break;
                        }
                        t += res.d.max(min_step);
                    }
                }

                let idx = row_off + px;
                if let Some((pos, mat, t_hit)) = hit_mat {
                    if px < min_x { min_x = px; }
                    if px > max_x { max_x = px; }
                    if py < min_y { min_y = py; }
                    if py > max_y { max_y = py; }

                    let n = calc_normal(pos, kind, faction, unit_id, anim, &pose);
                    depth_buf[idx] = t_hit;
                    norm_buf[idx] = n;
                    mat_buf[idx] = mat as u8;

                    if mat.is_emissive() {
                        let (p0, e0) = shade_pixel(mat, faction, 0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
                        pixels0[idx] = p0;
                        emissive0[idx] = e0;
                        if mat.is_team_dependent() {
                            let (p1, e1) = shade_pixel(mat, faction, 1, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
                            pixels1[idx] = p1;
                            emissive1[idx] = e1;
                        } else {
                            pixels1[idx] = p0;
                            emissive1[idx] = e0;
                        }
                    } else {
                        let ndl = n.dot(light_dir).max(0.0);
                        let sh = if ndl > 0.04 {
                            march_shadow(pos.add(n.mul(0.014)), light_dir, kind, faction, unit_id, anim, &pose, 2.2)
                        } else {
                            0.0
                        };
                        let ao = calc_ao(pos, n, kind, faction, unit_id, anim, &pose);
                        let ndh = n.dot(half_vec).max(0.0);
                        let x2 = ndh * ndh;
                        let x4 = x2 * x2;
                        let x8 = x4 * x4;
                        let x16 = x8 * x8;
                        let p20 = x16 * x4;
                        let p46 = x16 * x16 * x8 * x4 * x2;

                        let f = (1.0 - n.dot(view_dir).max(0.0)).max(0.0);
                        let fresnel = f * f * f.sqrt().sqrt();
                        let sodium_rim = fresnel * n.dot(rim_dir).max(0.0) * 0.46;
                        let sky_rim = fresnel * n.2.max(0.0) * 0.36;
                        let sky = (0.5 + 0.5 * n.2) * 0.36;
                        let diff = ndl * (0.26 + 0.74 * sh) * 1.05;

                        // Dota 2 Bottom-to-Top Luminance Gradient (lifted lower range so tracks/boots never crush to black!)
                        let z_norm = (pos.2 * inv_max_z).clamp(0.0, 1.0);
                        let dota_z_grad = 0.78 + 0.42 * z_norm;

                        let grit = surf_noise3(V3(pos.0 * 15.0, pos.1 * 15.0, pos.2 * 15.0));
                        let streak = surf_noise3(V3(pos.0 * 12.0, pos.1 * 12.0, pos.2 * 3.0));
                        let chip_n = surf_noise3(V3(pos.0 * 24.0 + 4.1, pos.1 * 24.0 - 2.3, pos.2 * 24.0));

                        let fx = pos.0 * 6.5 - fast_floor(pos.0 * 6.5) as f32;
                        let fy = pos.1 * 6.5 - fast_floor(pos.1 * 6.5) as f32;
                        let fz = pos.2 * 6.5 - fast_floor(pos.2 * 6.5) as f32;
                        let gx = (fx - 0.5).abs();
                        let gy = (fy - 0.5).abs();
                        let gz = (fz - 0.5).abs();
                        let is_armor = matches!(
                            mat,
                            Mat::HullMid | Mat::HullLight | Mat::TitaniumBright | Mat::TeamMain | Mat::TeamBright | Mat::RustOxide | Mat::FactionTrim
                        );
                        let on_panel = gx > 0.458 || gy > 0.458 || (n.2.abs() < 0.58 && gz > 0.468);
                        let on_rivet = gx > 0.34 && gx < 0.40 && gy > 0.34 && gy < 0.40;
                        let seam = if is_armor && on_panel && faction != FAC_CHIMERA {
                            if faction == FAC_FERRUM { 0.60 } else { 0.70 }
                        } else if is_armor && on_rivet && faction == FAC_FERRUM {
                            1.26
                        } else if is_armor && on_rivet && faction == FAC_AEGIS {
                            1.14
                        } else {
                            0.91 + grit * 0.18
                        };

                        let edge_boost = if is_armor && ao > 0.82 && n.2 > 0.22 && (gx > 0.39 || gy > 0.39) && chip_n > 0.54 {
                            0.20
                        } else {
                            0.0
                        };

                        let bayer = BAYER4_OFF[bayer_row + (px & 3)];
                        let (p0, _) = shade_pixel(
                            mat, faction, 0, p20, p46, sh, ao, seam, dota_z_grad,
                            sky, diff, sodium_rim, sky_rim, edge_boost, streak, z_norm, bayer,
                        );
                        pixels0[idx] = p0;
                        if mat.is_team_dependent() {
                            let (p1, _) = shade_pixel(
                                mat, faction, 1, p20, p46, sh, ao, seam, dota_z_grad,
                                sky, diff, sodium_rim, sky_rim, edge_boost, streak, z_norm, bayer,
                            );
                            pixels1[idx] = p1;
                        } else {
                            pixels1[idx] = p0;
                        }
                    }
                } else if cast_ground_shadow && inv_fwd_z != 0.0 {
                    let tz = ro.2 * inv_fwd_z;
                    if tz > 0.0 {
                        let gp = ro.add(fwd.mul(tz));
                        if gp.0 * gp.0 + gp.1 * gp.1 < 4.4 {
                            let sro = V3(gp.0, gp.1, gp.2 + 0.02);
                            let soc = sro.sub(b_center);
                            let sb = soc.dot(light_dir);
                            let sc_v = soc.dot(soc) - br_sq;
                            let sdisc = sb * sb - sc_v;
                            if sdisc >= 0.0 && (-sb + sdisc.sqrt()) > 0.025 {
                                let s = march_shadow(sro, light_dir, kind, faction, unit_id, anim, &pose, 3.0);
                                if s < 0.45 {
                                    pixels0[idx] = SHADOW_FLAG;
                                    pixels1[idx] = SHADOW_FLAG;
                                }
                            }
                        }
                    }
                }
            }
        }

        if min_x <= max_x && min_y <= max_y {
            run_ink_and_halo_passes(
                &mut pixels0, emissive0, depth_buf, norm_buf, mat_buf, snap,
                w, h, min_x, max_x, min_y, max_y, px_step,
            );
            run_ink_and_halo_passes(
                &mut pixels1, emissive1, depth_buf, norm_buf, mat_buf, snap,
                w, h, min_x, max_x, min_y, max_y, px_step,
            );
        }
    });

    (
        BakedFrame { w, h, anchor_x, anchor_y, pixels: pixels0 },
        BakedFrame { w, h, anchor_x, anchor_y, pixels: pixels1 },
    )
}

pub fn frame_to_argb(px: u32) -> u32 {
    if (px & OPAQUE_FLAG) == OPAQUE_FLAG {
        0xff00_0000 | (px & 0x00ff_ffff)
    } else if px == SHADOW_FLAG {
        0x7800_0000
    } else {
        0x0000_0000
    }
}

// ============================================================================
// TOPPLED / CRASHED 3D MECH WRECKS (3 Collapse Poses Each — NEVER UPRIGHT!)
// ============================================================================

/// Crashed Bipedal Strider Mech across 3 distinct ground collapse poses (`pose 0..=2`):
///   0 = Side-toppled on flank w/ buckled splayed chicken legs & severed cannon
///   1 = Face-planted flat onto chest/visor w/ folded rear legs & torn dorsal reactor
///   2 = Blown-in-half: upper torso blasted off waist ring ahead of collapsed legs!
fn sdf_wreck_mech_strider(p: V3, pose: u8) -> Hit {
    let mut h = Hit::far();
    let mode = pose % 3;

    // 1. Fallen upper torso citadel (never vertical!)
    let tp = match mode {
        1 => {
            // Face-planted flat forward onto chest/visor (`x ~ +0.46, z ~ 0.27`, pitched ~82 deg!)
            p.sub(V3(0.46, 0.02, 0.27)).rot_y(0.14, 0.99).rot_z(0.99, 0.14)
        }
        2 => {
            // Blown completely off waist ring and skidded sideways ahead (`x ~ +0.72, y ~ +0.26, z ~ 0.28`)
            p.sub(V3(0.72, 0.26, 0.28)).rot_z(0.71, -0.71).rot_x(0.34, -0.94)
        }
        _ => {
            // Side-toppled onto starboard flank (`x ~ +0.42, z ~ 0.31`)
            p.sub(V3(0.42, -0.05, 0.31)).rot_x(0.588, -0.809).rot_y(0.951, 0.309)
        }
    };
    if box_bound(tp, V3(0.0, 0.0, 0.0), V3(0.90, 0.82, 0.68)) < h.d {
        let mut torso = Hit::far();
        torso = torso.u(sd_wedge(tp, V3(0.04, 0.0, 0.0), V3(0.46, 0.34, 0.25), 0.16, 0.10, 0.08, 0.024), Mat::HullMid);
        torso = torso.u(sd_wedge(tp, V3(0.08, 0.0, 0.19), V3(0.34, 0.25, 0.09), 0.12, 0.06, 0.06, 0.016), Mat::HullLight);
        torso = torso.u(sd_box(tp, V3(0.42, 0.0, 0.06), V3(0.045, 0.21, 0.055), 0.006), Mat::HullDark);
        for s in [-1.0f32, 1.0] {
            let sh_c = V3(-0.04, s * 0.42, 0.12);
            torso = torso.u(sd_wedge(tp, sh_c, V3(0.28, 0.16, 0.20), 0.08, 0.06, 0.05, 0.018), Mat::HullLight);
            torso = torso.u(sd_box(tp, sh_c.add(V3(0.0, s * 0.15, 0.02)), V3(0.20, 0.036, 0.11), 0.006), Mat::TeamMain);
            torso = torso.u(sd_box(tp, sh_c.add(V3(0.14, s * 0.04, 0.16)), V3(0.08, 0.11, 0.04), 0.006), Mat::HazardYellow);
        }
        torso = torso.u(sd_wedge(tp, V3(-0.38, 0.0, 0.02), V3(0.18, 0.28, 0.20), 0.02, 0.06, 0.04, 0.016), Mat::ArmorTrim);
        let breach_c = if mode == 1 { V3(-0.32, 0.04, 0.16) } else { V3(0.05, 0.24, 0.16) };
        torso = torso.sub_d(sd_sphere(tp, breach_c, 0.22));
        torso = torso.u(sd_cyl_x(tp, breach_c.sub(V3(0.02, 0.06, 0.05)), 0.055, 0.18), Mat::RustOxide);
        torso = torso.u(sd_capsule(tp, breach_c.sub(V3(0.10, 0.08, 0.06)), breach_c.add(V3(0.12, 0.08, 0.08)), 0.026), Mat::ChromePiston);
        // Attached arm weapon bent into dirt
        torso = torso.u(sd_capsule(tp, V3(0.02, -0.50, -0.02), V3(0.32, -0.58, -0.18), 0.072), Mat::ArmorTrim);
        torso = torso.u(sd_box(tp, V3(0.46, -0.56, -0.20), V3(0.24, 0.11, 0.10), 0.014), Mat::HullDark);
        torso = torso.u(sd_cyl_x(tp, V3(0.76, -0.56, -0.20), 0.038, 0.24), Mat::WeaponMetal);
        h = h.u(torso.d, torso.m);
    }

    // 2. Collapsed waist gimbal & crushed pelvis lying flat on the dirt
    let pel_x = if mode == 2 { -0.44 } else { -0.22 };
    let pel = V3(pel_x, if mode == 2 { -0.16 } else { 0.04 }, 0.20);
    h = h.u(sd_cyl_x(p, pel.add(V3(0.18, 0.0, 0.03)), 0.15, 0.14), Mat::WeaponMetal);
    h = h.u(sd_box(p, pel, V3(0.24, 0.28, 0.13), 0.022), Mat::ArmorTrim);
    h = h.u(sd_cyl_y(p, pel.add(V3(-0.04, 0.0, 0.02)), 0.085, 0.34), Mat::HullDark);
    h = h.u(sd_cyl_y(p, pel.add(V3(-0.04, 0.0, 0.02)), 0.048, 0.42), Mat::ChromePiston);

    // 3. Buckled, splayed reverse-joint chicken-walker legs collapsed flat (`z <= 0.40`, ZERO upright stance!)
    let leg_cfg: [(V3, V3, V3, V3, bool); 2] = match mode {
        1 => [
            // Face-plant: both knees splayed wide & folded backward in the mud
            (V3(-0.24, -0.34, 0.18), V3(-0.54, -0.62, 0.28), V3(-0.94, -0.46, 0.14), V3(-1.16, -0.54, 0.09), false),
            (V3(-0.24,  0.34, 0.18), V3(-0.56,  0.60, 0.26), V3(-0.96,  0.48, 0.14), V3(-1.18,  0.56, 0.09), true),
        ],
        2 => [
            // Blown-in-half: lower legs crumpled sharply sideways behind the blast gap
            (V3(-0.46, -0.46, 0.18), V3(-0.84, -0.66, 0.24), V3(-1.16, -0.34, 0.12), V3(-1.30, -0.44, 0.09), false),
            (V3(-0.44,  0.14, 0.22), V3(-0.74,  0.52, 0.34), V3(-1.12,  0.54, 0.15), V3(-1.26,  0.34, 0.09), true),
        ],
        _ => [
            (V3(-0.26, -0.32, 0.17), V3(-0.62, -0.56, 0.20), V3(-0.98, -0.36, 0.13), V3(-1.16, -0.44, 0.09), false),
            (V3(-0.24,  0.34, 0.23), V3(-0.52,  0.56, 0.36), V3(-0.92,  0.66, 0.15), V3(-1.10,  0.48, 0.09), true),
        ],
    };
    for (hip, knee, ankle, foot, has_snapped_rod) in leg_cfg {
        h = h.u(sd_capsule(p, hip, knee, 0.090), Mat::ArmorTrim);
        h = h.u(sd_box(p, hip.add(knee).mul(0.5), V3(0.16, 0.11, 0.11), 0.016), if has_snapped_rod { Mat::TeamMain } else { Mat::HullMid });
        h = h.u(sd_sphere(p, knee, 0.105), Mat::HullLight);
        h = h.u(sd_capsule(p, knee, ankle, 0.070), Mat::HullMid);
        if has_snapped_rod {
            h = h.u(sd_capsule(p, knee, knee.add(V3(0.16, 0.10, 0.14)), 0.028), Mat::ChromePiston);
        } else {
            h = h.u(sd_capsule(p, hip.add(V3(0.0, -0.06, 0.06)), knee.add(V3(0.0, -0.06, 0.05)), 0.026), Mat::ChromePiston);
        }
        h = h.u(sd_box(p, foot, V3(0.17, 0.22, 0.075), 0.014), Mat::HullDark);
        h = h.u(sd_box(p, foot.add(V3(-0.12, 0.0, 0.0)), V3(0.10, 0.07, 0.055), 0.008), Mat::RustOxide);
    }

    // 4. Severed heavy cannon arm & armor shrapnel lying flat on the dirt!
    let gp = match mode {
        1 => p.sub(V3(0.76, -0.62, 0.10)).rot_z(0.80, -0.60),
        2 => p.sub(V3(0.08, -0.70, 0.10)).rot_z(0.50, 0.866),
        _ => p.sub(V3(0.56,  0.66, 0.11)).rot_z(0.866, 0.500),
    };
    h = h.u(sd_box(gp, V3(0.0, 0.0, 0.0), V3(0.24, 0.10, 0.09), 0.014), Mat::HullMid);
    h = h.u(sd_cyl_x(gp, V3(0.38, 0.0, 0.0), 0.036, 0.28), Mat::WeaponMetal);
    h = h.u(sd_box(p, V3(0.92, 0.22, 0.05), V3(0.16, 0.12, 0.032), 0.008), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(-0.62, -0.02, 0.05), V3(0.14, 0.11, 0.032), 0.008), Mat::RustOxide);

    h.d = h.d.max(-p.2);
    h
}

/// Crashed 4-Leg Heavy Quad-Walker across 3 collapse poses (`pose 0..=2`):
///   0 = Belly-slammed splayed w/ crooked turret & snapped front leg
///   1 = Rolled sideways w/ entire heavy siege turret blown completely off onto the ground!
///   2 = Nose-crashed deep into crater w/ drooping barrels & rear legs kicked up/splayed!
fn sdf_wreck_mech_quad(p: V3, pose: u8) -> Hit {
    let mut h = Hit::far();
    let mode = pose % 3;

    // 1. Crushed heavy octagonal belly chassis slammed onto the dirt
    let hp = match mode {
        1 => p.sub(V3(-0.22, -0.10, 0.24)).rot_x(0.848, 0.530).rot_y(0.985, 0.174),
        2 => p.sub(V3(0.06, 0.0, 0.22)).rot_y(0.848, 0.530),
        _ => p.sub(V3(0.0, 0.0, 0.21)).rot_y(0.970, 0.242).rot_x(0.985, 0.174),
    };
    h = h.u(sd_cyl_z(hp, V3(0.0, 0.0, 0.0), 0.54, 0.13), Mat::HullDark);
    h = h.u(sd_wedge(hp, V3(0.0, 0.0, 0.06), V3(0.56, 0.52, 0.13), 0.12, 0.10, 0.10, 0.024), Mat::HullMid);
    h = h.u(sd_cyl_z(hp, V3(0.0, 0.0, 0.20), 0.36, 0.065), Mat::ArmorTrim);
    if mode == 1 {
        // Exposed dark scorched turret ring interior where the turret blew off!
        h = h.u(sd_cyl_z(hp, V3(0.0, 0.0, 0.22), 0.26, 0.055), Mat::RustOxide);
    }

    // 2. Heavy siege turret: crooked on ring (0), blown clean off into dirt (1), or nose-buried (2)
    let tp = match mode {
        1 => p.sub(V3(0.68, 0.52, 0.24)).rot_z(0.50, -0.866).rot_x(0.766, 0.643),
        2 => p.sub(V3(0.24, 0.04, 0.38)).rot_y(0.766, 0.643).rot_z(0.96, 0.28),
        _ => p.sub(V3(0.14, -0.10, 0.44)).rot_z(0.82, 0.57).rot_y(0.92, 0.39).rot_x(0.94, -0.34),
    };
    if box_bound(tp, V3(0.15, 0.0, 0.0), V3(1.15, 0.85, 0.55)) < h.d {
        let mut tur = Hit::far();
        tur = tur.u(sd_wedge(tp, V3(-0.02, 0.0, 0.0), V3(0.54, 0.44, 0.21), 0.20, 0.12, 0.10, 0.022), Mat::HullMid);
        tur = tur.u(sd_wedge(tp, V3(-0.04, 0.0, 0.17), V3(0.36, 0.30, 0.08), 0.12, 0.08, 0.06, 0.014), Mat::HullLight);
        tur = tur.u(sd_box(tp, V3(-0.04, 0.0, 0.24), V3(0.22, 0.18, 0.024), 0.006), Mat::TeamMain);
        tur = tur.sub_d(sd_sphere(tp, V3(0.04, 0.06, 0.22), 0.19));
        for s in [-1.0f32, 1.0] {
            tur = tur.u(sd_box(tp, V3(0.08, s * 0.50, 0.0), V3(0.30, 0.13, 0.14), 0.014), Mat::HullLight);
            tur = tur.u(sd_box(tp, V3(0.04, s * 0.63, 0.02), V3(0.22, 0.032, 0.08), 0.006), Mat::TeamMain);
            tur = tur.u(sd_cyl_x(tp, V3(0.68, s * 0.50, -0.02), 0.042, 0.40), Mat::WeaponMetal);
            tur = tur.u(sd_cyl_x(tp, V3(1.06, s * 0.50, -0.02), 0.056, 0.045), Mat::RustOxide);
        }
        h = h.u(tur.d, tur.m);
    }

    // 3. Four splayed/crumpled heavy hydraulic legs
    let intact_legs: [(f32, f32, f32); 3] = match mode {
        1 => [(1.0, -1.0, 0.24), (-1.0, -1.0, 0.26), (-1.0, 1.0, 0.40)],
        2 => [(1.0, 1.0, 0.20), (1.0, -1.0, 0.20), (-1.0, 1.0, 0.44)],
        _ => [(1.0, 1.0, 0.30), (-1.0, 1.0, 0.34), (-1.0, -1.0, 0.26)],
    };
    let cx = if mode == 1 { -0.22 } else { 0.0 };
    for (sx, sy, kz) in intact_legs {
        let hip   = V3(cx + sx * 0.42, sy * 0.42, 0.20);
        let knee  = V3(cx + sx * 0.88, sy * 0.88, kz);
        let foot  = V3(cx + sx * 1.24, sy * 1.20, 0.07);
        h = h.u(sd_capsule(p, hip, knee, 0.105), Mat::ArmorTrim);
        h = h.u(sd_sphere(p, knee, 0.130), Mat::HullLight);
        h = h.u(sd_box(p, knee.add(V3(sx * 0.08, sy * 0.08, 0.04)), V3(0.08, 0.08, 0.09), 0.012), Mat::HazardYellow);
        h = h.u(sd_capsule(p, knee, foot, 0.088), Mat::HullMid);
        h = h.u(sd_cyl_z(p, foot, 0.19, 0.062), Mat::HullDark);
        h = h.u(sd_cyl_z(p, foot.add(V3(0.0, 0.0, 0.045)), 0.13, 0.036), Mat::RustOxide);
    }
    // Snapped detached leg lying askew
    let (bsx, bsy) = match mode {
        1 => (1.0f32, 1.0f32),
        2 => (-1.0, -1.0),
        _ => (1.0, -1.0),
    };
    h = h.u(sd_capsule(p, V3(cx + bsx * 0.40, bsy * 0.40, 0.18), V3(cx + bsx * 0.72, bsy * 0.66, 0.24), 0.095), Mat::ArmorTrim);
    h = h.u(sd_capsule(p, V3(cx + bsx * 0.68, bsy * 0.64, 0.24), V3(cx + bsx * 0.86, bsy * 0.76, 0.30), 0.032), Mat::ChromePiston);
    h = h.u(sd_capsule(p, V3(cx + bsx * 0.92, bsy * 0.84, 0.11), V3(cx + bsx * 1.26, bsy * 0.64, 0.08), 0.082), Mat::HullMid);
    h = h.u(sd_cyl_z(p, V3(cx + bsx * 1.28, bsy * 0.62, 0.07), 0.18, 0.060), Mat::HullDark);

    h.d = h.d.max(-p.2);
    h
}

/// Crashed 3-Leg Chimera Spider-Walker across 3 collapse poses (`pose 0..=2`):
///   0 = Crashed & curled flat on the dirt
///   1 = Flipped upside-down onto its dorsal carapace w/ 3 dead arachnid legs curled skyward!
///   2 = Cleaved/split carapace w/ blown detached leg & snapped spire!
fn sdf_wreck_mech_spider(p: V3, pose: u8) -> Hit {
    let mut h = Hit::far();
    let mode = pose % 3;

    let cp = match mode {
        1 => p.sub(V3(0.0, 0.0, 0.22)).rot_x(-0.966, 0.259).rot_y(0.985, 0.174), // flipped upside down!
        2 => p.sub(V3(-0.14, 0.08, 0.24)).rot_y(0.94, 0.34).rot_x(0.92, 0.39),
        _ => p.sub(V3(0.08, -0.04, 0.26)).rot_y(0.866, 0.500).rot_x(0.899, -0.438),
    };
    if box_bound(cp, V3(0.0, 0.0, 0.0), V3(0.84, 0.74, 0.52)) < h.d {
        let mut body = Hit::far();
        body = body.u(sd_wedge(cp, V3(0.0, 0.0, 0.0), V3(0.52, 0.40, 0.20), 0.20, 0.16, 0.10, 0.026), Mat::HullMid);
        body = body.u(sd_wedge(cp, V3(0.02, 0.0, 0.15), V3(0.36, 0.26, 0.08), 0.12, 0.10, 0.08, 0.016), Mat::HullLight);
        body = body.u(sd_box(cp, V3(0.0, 0.0, 0.22), V3(0.22, 0.16, 0.024), 0.008), Mat::TeamMain);
        body = body.u(sd_sphere(cp, V3(0.46, 0.0, 0.02), 0.065), Mat::HullDark);
        let br = if mode == 2 { V3(0.10, -0.06, 0.12) } else { V3(-0.18, 0.14, 0.16) };
        body = body.sub_d(sd_sphere(cp, br, if mode == 2 { 0.28 } else { 0.20 }));
        body = body.u(sd_cyl_x(cp, br.sub(V3(0.0, 0.04, 0.04)), 0.055, 0.16), Mat::RustOxide);
        body = body.u(sd_box(cp, V3(0.08, -0.40, 0.0), V3(0.30, 0.075, 0.085), 0.012), Mat::TeamMain);
        body = body.u(sd_cyl_x(cp, V3(0.52, -0.40, 0.0), 0.032, 0.26), Mat::WeaponMetal);
        h = h.u(body.d, body.m);
    }

    let legs: [(V3, V3, V3); 3] = match mode {
        1 => [
            // Dead upside-down spider: legs curled awkwardly inward & up (`z ~ 0.42..0.52`)!
            (V3(0.24,  0.26, 0.24), V3(0.76,  0.74, 0.50), V3(0.54,  0.46, 0.34)),
            (V3(0.24, -0.26, 0.24), V3(0.82, -0.68, 0.46), V3(0.62, -0.42, 0.28)),
            (V3(-0.26, 0.00, 0.24), V3(-0.88, 0.14, 0.44), V3(-0.62, 0.04, 0.26)),
        ],
        2 => [
            (V3(0.10,  0.30, 0.22), V3(0.56,  0.88, 0.32), V3(1.06,  0.96, 0.07)),
            (V3(0.46, -0.52, 0.11), V3(0.96, -0.78, 0.16), V3(1.18, -0.44, 0.07)), // detached leg!
            (V3(-0.36, 0.04, 0.18), V3(-0.92, -0.18, 0.24), V3(-1.26, 0.12, 0.07)),
        ],
        _ => [
            (V3(0.22,  0.26, 0.24), V3(0.68,  0.82, 0.36), V3(1.12,  0.96, 0.07)),
            (V3(0.22, -0.26, 0.16), V3(0.76, -0.78, 0.22), V3(0.58, -1.16, 0.06)),
            (V3(-0.26, 0.02, 0.20), V3(-0.84, 0.16, 0.28), V3(-1.24, -0.08, 0.07)),
        ],
    };
    for (hip, knee, claw) in legs {
        h = h.u(sd_taper_cap(p, hip, knee, 0.075, 0.058), Mat::HullDark);
        h = h.u(sd_sphere(p, knee, 0.092), Mat::ArmorTrim);
        h = h.u(sd_taper_cap(p, knee, knee.add(V3(0.0, 0.0, 0.14)), 0.042, 0.010), Mat::FactionTrim);
        h = h.u(sd_taper_cap(p, knee, claw, 0.068, 0.026), Mat::HullMid);
        h = h.u(sd_cyl_z(p, claw, 0.105, 0.040), Mat::ArmorTrim);
    }

    h = h.u(sd_taper_cap(p, V3(-0.34, -0.62, 0.09), V3(-0.96, -0.74, 0.06), 0.11, 0.024), Mat::HullDark);
    h = h.u(sd_cyl_x(p, V3(0.46, 0.56, 0.07), 0.032, 0.28), Mat::WeaponMetal);

    h.d = h.d.max(-p.2);
    h
}

// ============================================================================
// FALLEN 3D INFANTRY COMBAT DROID CORPSES (6 Unit Roles x 3 Ground Poses!)
//   variant 0: Rifle / Command droid (dropped rifle)
//   variant 1: Shield Breacher droid (battered ballistic riot shield)
//   variant 2: ATGM / MG Heavy-Weapon droid (dropped launcher tube / rotary MG)
//   variant 3: Jetpack Jump-Trooper droid (crumpled twin V-wing thruster pack)
//   variant 4: Phase / Sniper / Recon Stealth droid (fanned dark trench-cloak + long rail barrel)
//   variant 5: Heavy Exosuit / Overseer droid (bulky toppled exo-frame + power-pack / snapped halo)
//   pose 0: Supine sprawled | pose 1: Face-down curled | pose 2: Blast-torn / split waist!
// ============================================================================

fn sdf_corpse_droid(p: V3, variant: u8, pose: u8) -> Hit {
    let mut h = Hit::far();
    let sc = if variant == 5 { 1.24f32 } else if matches!(variant, 1 | 2) { 1.08f32 } else { 1.0f32 };
    let q = p.mul(1.0 / sc);
    let mode = pose % 3;

    let cw = if variant == 5 { 0.24 } else if matches!(variant, 1 | 2) { 0.20 } else { 0.175 };
    let ch = if variant == 5 { 0.14 } else { 0.105 };
    let body_mat = if variant == 4 { Mat::TrenchCloth } else { Mat::HullMid };

    if mode == 0 {
        // ---- POSE 0: Supine sprawled fallen combat droid lying flat on its back ----
        let head = V3(0.47, 0.05, 0.14);
        h = h.u(sd_sphere(q, head, 0.135), if variant == 4 { Mat::HullDark } else { Mat::HullLight });
        h = h.u(sd_box(q, head.add(V3(0.03, 0.04, 0.085)), V3(0.085, 0.095, 0.036), 0.008), Mat::HullDark);
        h = h.u(sd_capsule(q, V3(0.32, 0.02, 0.12), head, 0.056), Mat::ChromePiston);

        let chest = V3(0.16, 0.0, 0.14);
        h = h.u(sd_box(q, chest, V3(0.20, cw, ch), 0.028), body_mat);
        h = h.u(sd_box(q, chest.add(V3(0.04, 0.0, ch * 0.72)), V3(0.13, cw * 0.76, 0.032), 0.010), Mat::TeamMain);
        h = h.u(sd_sphere(q, chest.add(V3(-0.02, 0.04, ch * 0.85)), 0.068), Mat::RustOxide);
        h = h.u(sd_capsule(q, chest.add(V3(-0.08, -0.02, ch * 0.90)), chest.add(V3(0.05, 0.07, ch * 0.95)), 0.018), Mat::ChromePiston);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_sphere(q, V3(0.24, s * (cw + 0.05), 0.14), if variant == 5 { 0.12 } else { 0.090 }), Mat::TeamMain);
        }

        h = h.u(sd_capsule(q, V3(0.02, 0.0, 0.11), V3(-0.12, -0.02, 0.11), 0.070), Mat::ArmorTrim);
        h = h.u(sd_box(q, V3(-0.14, -0.02, 0.11), V3(0.10, 0.15, 0.08), 0.020), Mat::HullDark);

        // Splayed robotic legs (left straight, right bent at knee)
        let l_hip = V3(-0.18, 0.10, 0.11);
        let l_knee = V3(-0.42, 0.19, 0.13);
        let l_foot = V3(-0.68, 0.22, 0.09);
        h = h.u(sd_capsule(q, l_hip, l_knee, 0.066), body_mat);
        h = h.u(sd_sphere(q, l_knee, 0.064), Mat::ChromePiston);
        h = h.u(sd_capsule(q, l_knee, l_foot, 0.058), Mat::ArmorTrim);
        h = h.u(sd_box(q, l_foot.add(V3(-0.05, 0.02, 0.02)), V3(0.08, 0.055, 0.065), 0.012), Mat::HullDark);

        let r_hip = V3(-0.18, -0.11, 0.11);
        let r_knee = V3(-0.36, -0.30, 0.16);
        let r_foot = V3(-0.56, -0.17, 0.08);
        h = h.u(sd_capsule(q, r_hip, r_knee, 0.066), body_mat);
        h = h.u(sd_sphere(q, r_knee, 0.064), Mat::ChromePiston);
        h = h.u(sd_capsule(q, r_knee, r_foot, 0.058), Mat::ArmorTrim);
        h = h.u(sd_box(q, r_foot.add(V3(-0.04, -0.03, 0.01)), V3(0.08, 0.055, 0.060), 0.012), Mat::HullDark);

        // Sprawled arms
        h = h.u(sd_capsule(q, V3(0.24, cw + 0.04, 0.13), V3(0.18, cw + 0.25, 0.10), 0.050), body_mat);
        h = h.u(sd_capsule(q, V3(0.18, cw + 0.25, 0.10), V3(0.34, cw + 0.36, 0.07), 0.044), Mat::ChromePiston);
        h = h.u(sd_capsule(q, V3(0.22, -(cw + 0.04), 0.13), V3(0.06, -(cw + 0.22), 0.09), 0.050), body_mat);
        h = h.u(sd_capsule(q, V3(0.06, -(cw + 0.22), 0.09), V3(0.16, -(cw + 0.34), 0.07), 0.044), Mat::ArmorTrim);
    } else if mode == 1 {
        // ---- POSE 1: Face-down / curled sideways fallen droid ----
        let head = V3(0.42, -0.10, 0.12);
        h = h.u(sd_sphere(q, head, 0.130), Mat::HullDark);
        h = h.u(sd_box(q, head.add(V3(-0.02, -0.02, 0.08)), V3(0.075, 0.085, 0.040), 0.010), body_mat);

        let chest = V3(0.14, -0.02, 0.14);
        h = h.u(sd_box(q, chest, V3(0.20, cw, ch), 0.028), body_mat);
        h = h.u(sd_box(q, chest.add(V3(0.0, 0.0, ch + 0.03)), V3(0.14, 0.12, 0.065), 0.016), Mat::ArmorTrim);
        h = h.u(sd_box(q, chest.add(V3(-0.04, 0.0, ch + 0.08)), V3(0.08, 0.09, 0.022), 0.006), Mat::RustOxide);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_sphere(q, V3(0.22, s * (cw + 0.04), 0.14), if variant == 5 { 0.115 } else { 0.088 }), Mat::TeamMain);
        }

        h = h.u(sd_box(q, V3(-0.15, 0.02, 0.11), V3(0.11, 0.15, 0.08), 0.020), Mat::HullDark);
        h = h.u(sd_capsule(q, V3(-0.18, 0.11, 0.11), V3(-0.34, 0.30, 0.14), 0.064), body_mat);
        h = h.u(sd_capsule(q, V3(-0.34, 0.30, 0.14), V3(-0.60, 0.24, 0.08), 0.056), Mat::ArmorTrim);
        h = h.u(sd_box(q, V3(-0.60, 0.24, 0.08), V3(0.08, 0.055, 0.055), 0.012), Mat::HullDark);

        h = h.u(sd_capsule(q, V3(-0.18, -0.10, 0.11), V3(-0.44, -0.16, 0.12), 0.064), body_mat);
        h = h.u(sd_capsule(q, V3(-0.44, -0.16, 0.12), V3(-0.68, -0.26, 0.08), 0.056), Mat::ArmorTrim);
        h = h.u(sd_box(q, V3(-0.68, -0.26, 0.08), V3(0.08, 0.055, 0.055), 0.012), Mat::HullDark);

        h = h.u(sd_capsule(q, V3(0.22, cw + 0.03, 0.12), V3(0.42, cw + 0.16, 0.08), 0.046), Mat::ChromePiston);
        h = h.u(sd_capsule(q, V3(0.20, -(cw + 0.03), 0.12), V3(0.02, -(cw + 0.26), 0.08), 0.046), body_mat);
    } else {
        // ---- POSE 2: Blast-torn / split-waist metallic droid wreck (upper chassis separated from legs!) ----
        let head = V3(0.56, 0.14, 0.13);
        h = h.u(sd_sphere(q, head, 0.130), Mat::HullLight);
        h = h.u(sd_box(q, head.add(V3(0.02, 0.03, 0.08)), V3(0.08, 0.09, 0.032), 0.008), Mat::HullDark);
        // Upper torso skewed forward-left with jagged severed waist wires
        let ut = q.sub(V3(0.26, 0.10, 0.14)).rot_z(0.92, 0.39);
        h = h.u(sd_box(ut, V3(0.0, 0.0, 0.0), V3(0.19, cw, ch), 0.026), body_mat);
        h = h.u(sd_box(ut, V3(0.03, 0.0, ch * 0.72), V3(0.12, cw * 0.74, 0.030), 0.008), Mat::TeamMain);
        h = h.u(sd_capsule(ut, V3(-0.18, -0.05, 0.0), V3(-0.34, -0.10, 0.02), 0.022), Mat::ChromePiston);
        h = h.u(sd_capsule(ut, V3(-0.18,  0.06, 0.0), V3(-0.32,  0.14, 0.03), 0.020), Mat::RustOxide);
        h = h.u(sd_capsule(ut, V3(0.06, cw + 0.04, 0.0), V3(0.26, cw + 0.22, -0.04), 0.048), Mat::ArmorTrim);
        h = h.u(sd_capsule(ut, V3(0.04, -(cw + 0.04), 0.0), V3(-0.08, -(cw + 0.24), -0.04), 0.048), body_mat);

        // Severed pelvis + splayed lower legs lying slightly offset behind
        let lp = V3(-0.28, -0.14, 0.11);
        h = h.u(sd_box(q, lp, V3(0.10, 0.15, 0.08), 0.020), Mat::HullDark);
        h = h.u(sd_sphere(q, lp.add(V3(0.10, 0.0, 0.02)), 0.055), Mat::RustOxide);
        h = h.u(sd_capsule(q, lp.add(V3(-0.04, 0.10, 0.0)), V3(-0.68, 0.12, 0.09), 0.060), body_mat);
        h = h.u(sd_capsule(q, lp.add(V3(-0.04, -0.10, 0.0)), V3(-0.52, -0.44, 0.10), 0.060), Mat::ArmorTrim);
        h = h.u(sd_box(q, V3(-0.70, 0.12, 0.08), V3(0.08, 0.055, 0.055), 0.012), Mat::HullDark);
        h = h.u(sd_box(q, V3(-0.54, -0.46, 0.08), V3(0.08, 0.055, 0.055), 0.012), Mat::HullDark);
    }

    // ---- Role-specific signature fallen gear (unmistakable per infantry class!) ----
    match variant {
        1 => {
            // Shield Breacher: battered ballistic riot shield dropped flat beside/near torso
            let sp = if mode == 1 {
                q.sub(V3(0.18, 0.42, 0.06)).rot_z(0.86, 0.51)
            } else {
                q.sub(V3(0.28, -0.44, 0.06)).rot_z(0.92, -0.39)
            };
            h = h.u(sd_box(sp, V3(0.0, 0.0, 0.0), V3(0.25, 0.17, 0.032), 0.010), Mat::ArmorTrim);
            h = h.u(sd_box(sp, V3(0.04, 0.0, 0.028), V3(0.17, 0.065, 0.014), 0.004), Mat::TeamMain);
        }
        2 => {
            // ATGM / Heavy MG: long dropped launcher tube / rotary barrel + dark ammo drum
            let wp = q.sub(V3(0.24, -0.42, 0.08)).rot_z(0.88, 0.47);
            h = h.u(sd_cyl_x(wp, V3(0.0, 0.0, 0.0), 0.058, 0.34), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(wp, V3(0.32, 0.0, 0.0), 0.072, 0.045), Mat::RustOxide);
            h = h.u(sd_cyl_z(q, V3(-0.08, 0.38, 0.07), 0.085, 0.065), Mat::HazardYellow);
        }
        3 => {
            // Jetpack Jump-Trooper: crumpled twin V-wing thruster pack (one wing sheared in pose 2!)
            let w1 = q.sub(V3(0.04, 0.34, 0.12)).rot_z(0.82, 0.57);
            let w2 = q.sub(V3(0.06, -0.36, 0.10)).rot_z(0.80, -0.60);
            h = h.u(sd_box(w1, V3(0.0, 0.0, 0.0), V3(0.24, 0.095, 0.032), 0.008), Mat::HullLight);
            h = h.u(sd_box(w1, V3(-0.04, 0.0, 0.028), V3(0.14, 0.042, 0.012), 0.004), Mat::TeamMain);
            h = h.u(sd_box(w2, V3(if mode == 2 { 0.18 } else { 0.0 }, 0.0, 0.0), V3(0.22, 0.090, 0.030), 0.008), Mat::ArmorTrim);
        }
        4 => {
            // Stealth / Phase / Sniper: fanned dark trench-cloak skirt + extra-long thin rail barrel!
            h = h.u(sd_box(q, V3(-0.14, 0.04, 0.045), V3(0.34, 0.24, 0.025), 0.014), Mat::TrenchCloth);
            let rp = q.sub(V3(0.26, -0.36, 0.06)).rot_z(0.95, 0.31);
            h = h.u(sd_box(rp, V3(-0.06, 0.0, 0.0), V3(0.18, 0.036, 0.032), 0.006), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(rp, V3(0.32, 0.0, 0.0), 0.018, 0.26), Mat::ChromePiston);
        }
        5 => {
            // Heavy Exosuit / Overseer: ruptured dorsal power-pack cylinder + snapped command halo / heavy cannon
            h = h.u(sd_cyl_x(q, V3(0.24, -0.36, 0.10), 0.095, 0.16), Mat::RustOxide);
            h = h.u(sd_cyl_x(q, V3(0.42, -0.36, 0.10), 0.038, 0.18), Mat::WeaponMetal);
            if mode == 2 {
                h = h.u(sd_torus_z(q, V3(0.42, 0.32, 0.05), 0.13, 0.022), Mat::ArmorTrim);
            }
        }
        _ => {
            // Standard Rifle Droid: dropped dark metallic assault carbine beside the fallen arm
            let rp = q.sub(V3(0.32, -0.38, 0.06)).rot_z(0.94, 0.34);
            h = h.u(sd_box(rp, V3(0.0, 0.0, 0.0), V3(0.25, 0.040, 0.034), 0.006), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(rp, V3(0.28, 0.0, 0.0), 0.020, 0.14), Mat::ChromePiston);
        }
    }

    h.d = (h.d * sc).max(-p.2);
    h
}
