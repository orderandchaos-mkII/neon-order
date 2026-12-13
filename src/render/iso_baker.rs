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
    GlowGold = 26,
    GlowMagenta = 27,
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
fn eval_model(p: V3, kind: ModelKind, faction: u8, anim: u8, pose: &FramePose) -> Hit {
    match kind {
        ModelKind::InfLine          => sdf_infantry(p, 0, faction, anim),
        ModelKind::InfShield        => sdf_infantry(p, 1, faction, anim),
        ModelKind::InfAtgm          => sdf_infantry(p, 2, faction, anim),
        ModelKind::InfMg            => sdf_infantry(p, 3, faction, anim),
        ModelKind::InfJetpack       => sdf_infantry(p, 4, faction, anim),
        ModelKind::InfPhase         => sdf_infantry(p, 5, faction, anim),
        ModelKind::InfSniper        => sdf_infantry(p, 6, faction, anim),
        ModelKind::InfExosuit       => sdf_infantry(p, 7, faction, anim),
        ModelKind::InfOverseer      => sdf_infantry(p, 8, faction, anim),
        ModelKind::InfCommand       => sdf_infantry(p, 9, faction, anim),
        ModelKind::InfJammer        => sdf_infantry(p, 10, faction, anim),
        ModelKind::CmdMastVeh       => sdf_cmd_mast_veh(p, faction, anim),
        ModelKind::LogTruck         => sdf_log_truck(p, faction, anim),
        ModelKind::LogCrane         => sdf_log_crane(p, faction, anim),
        ModelKind::VehApc           => sdf_veh_apc(p, faction, anim),
        ModelKind::VehIfvHull       => sdf_ifv_hull(p, faction, anim),
        ModelKind::VehIfvTurret     => sdf_ifv_turret(p, faction),
        ModelKind::VehScout         => sdf_veh_scout(p, faction),
        ModelKind::VehHoverHull     => sdf_veh_hover_hull(p, faction, anim),
        ModelKind::VehHoverTurret   => sdf_veh_hover_turret(p, faction),
        ModelKind::VehMbtHull       => sdf_veh_mbt_hull(p, faction),
        ModelKind::VehMbtTurret     => sdf_veh_mbt_turret(p, faction),
        ModelKind::VehTd            => sdf_veh_td(p, faction),
        ModelKind::VehFlameHull     => sdf_veh_flame_hull(p, faction),
        ModelKind::VehFlameTurret   => sdf_veh_flame_turret(p, anim),
        ModelKind::VehDrill         => sdf_veh_drill(p, anim),
        ModelKind::MechStriderLegs  => sdf_walker_legs(p, faction, pose),
        ModelKind::MechStriderTorso => sdf_walker_torso(p, faction),
        ModelKind::MechQuadLegs     => sdf_mech_quad_legs(p, pose),
        ModelKind::MechQuadTorso    => sdf_mech_quad_torso(p),
        ModelKind::MechSpiderLegs   => sdf_mech_spider_legs(p, pose),
        ModelKind::MechSpiderTorso  => sdf_mech_spider_torso(p),
        ModelKind::ArtMortar        => sdf_art_mortar(p, faction),
        ModelKind::ArtSphHull       => sdf_art_sph_hull(p, faction),
        ModelKind::ArtSphTurret     => sdf_art_sph_turret(p, faction),
        ModelKind::ArtMlrs          => sdf_art_mlrs(p, faction),
        ModelKind::AaRadarHull      => sdf_aa_radar_hull(p, faction),
        ModelKind::AaRadarTurret    => sdf_aa_radar_turret(p, faction, anim),
        ModelKind::AaSamHull        => sdf_aa_sam_hull(p, faction),
        ModelKind::AaSamTurret      => sdf_aa_sam_turret(p, faction),
        ModelKind::VehEw            => sdf_veh_ew(p, faction, anim),
        ModelKind::AirRecon         => sdf_air_recon(p, faction, anim, pose),
        ModelKind::AirGunship       => sdf_air_gunship(p, faction, anim, pose),
        ModelKind::AirSead          => sdf_air_sead(p, faction, anim),
        ModelKind::AirSwarm         => sdf_air_swarm(p, anim),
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

fn sdf_walker_legs(p: V3, faction: u8, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let bob = pose.bob;
    let is_chim = faction == FAC_CHIMERA;

    // Armored pelvic gimbal + waist ring gear
    h = h.u(sd_wedge(p, V3(0.0, 0.0, 0.80 + bob), V3(0.28, if is_chim { 0.21 } else { 0.24 }, 0.12), 0.08, 0.06, 0.03, 0.02), Mat::ArmorTrim);
    h = h.u(sd_cyl_y(p, V3(0.0, 0.0, 0.78 + bob), 0.100, 0.43), Mat::HullDark);
    h = h.u(sd_cyl_y(p, V3(0.0, 0.0, 0.78 + bob), 0.058, 0.49), Mat::ChromePiston);
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.94 + bob), 0.20, 0.065), Mat::WeaponMetal);
    h = h.u(sd_wedge(p, V3(0.22, 0.0, 0.74 + bob), V3(0.11, 0.15, 0.12), 0.05, 0.02, 0.04, 0.014), Mat::HullLight);
    h = h.u(sd_box(p, V3(0.29, 0.0, 0.76 + bob), V3(0.022, 0.08, 0.04), 0.006), if is_chim { Mat::FactionGlow } else { Mat::HazardYellow });

    // Wide-stanced crouched reverse-jointed chicken-walker legs
    for (side, swing, lift) in [(-1.0f32, pose.r_swing, pose.r_lift), (1.0f32, pose.l_swing, pose.l_lift)] {
        if (p.1 - side * 0.45).abs() - 0.27 >= h.d {
            continue;
        }
        let hip   = V3(0.00, side * 0.41, 0.78 + bob);
        let knee  = V3(0.26 + swing * 0.65, side * 0.47, 0.48 + lift * 0.5);
        let ankle = V3(-0.14 + swing, side * 0.46, 0.18 + lift);
        let foot  = V3(0.04 + swing, side * 0.46, 0.065 + lift);

        h = h.u(sd_wedge(p, hip.add(V3(0.02, side * 0.03, 0.02)), V3(0.17, 0.09, 0.13), 0.04, 0.04, 0.01, 0.015), Mat::HullLight);
        h = h.u(sd_cyl_y(p, hip.add(V3(0.0, side * 0.11, 0.0)), 0.065, 0.025), Mat::ArmorTrim);

        h = h.u(sd_capsule(p, hip, knee, if is_chim { 0.078 } else { 0.092 }), Mat::ArmorTrim);
        let thigh_mid = hip.add(knee).mul(0.5).add(V3(0.06, side * 0.035, 0.03));
        h = h.u(sd_wedge(p, thigh_mid, V3(0.15, if is_chim { 0.08 } else { 0.095 }, 0.14), 0.06, 0.04, 0.02, 0.016), Mat::HullMid);
        h = h.u(sd_box(p, thigh_mid.add(V3(0.09, side * 0.02, 0.02)), V3(0.045, 0.065, 0.09), 0.008), Mat::TeamMain);
        h = h.u(sd_capsule(p, hip.add(V3(-0.10, 0.0, -0.05)), knee.add(V3(-0.10, 0.0, 0.04)), 0.030), Mat::ChromePiston);

        h = h.u(sd_cyl_y(p, knee, 0.100, 0.100), Mat::ArmorTrim);
        h = h.u(sd_cyl_y(p, knee, 0.052, 0.120), Mat::ChromePiston);
        h = h.u(sd_wedge(p, knee.add(V3(0.10, 0.0, 0.03)), V3(0.065, 0.09, 0.095), 0.03, 0.01, 0.02, 0.012), Mat::TitaniumBright);
        if is_chim {
            // Swept predator knee spur
            h = h.u(sd_taper_cap(p, knee.add(V3(0.08, side * 0.04, 0.06)), knee.add(V3(0.24, side * 0.06, 0.18)), 0.038, 0.008), Mat::FactionTrim);
        } else {
            h = h.u(sd_box(p, knee.add(V3(0.14, 0.0, 0.02)), V3(0.020, 0.065, 0.04), 0.005), Mat::HazardYellow);
        }

        h = h.u(sd_capsule(p, knee, ankle, 0.068), Mat::HullMid);
        let shin_mid = knee.add(ankle).mul(0.5);
        h = h.u(sd_wedge(p, shin_mid.add(V3(0.055, side * 0.025, 0.0)), V3(0.085, 0.082, 0.13), 0.03, 0.02, 0.015, 0.012), Mat::HullLight);
        h = h.u(sd_capsule(p, knee.add(V3(-0.085, side * 0.032, -0.03)), ankle.add(V3(-0.075, side * 0.032, 0.05)), 0.024), Mat::ChromePiston);

        h = h.u(sd_cyl_y(p, ankle, 0.078, 0.090), Mat::ArmorTrim);
        h = h.u(sd_box(p, foot, V3(0.22, 0.145, 0.055), 0.015), Mat::HullDark);
        for toe_s in [-1.0f32, 1.0] {
            let toe_p = foot.add(V3(0.19, toe_s * 0.105, -0.008));
            h = h.u(sd_wedge(p, toe_p, V3(0.13, 0.058, 0.052), 0.06, 0.01, 0.015, 0.008), Mat::HullMid);
            h = h.u(sd_box(p, toe_p.add(V3(0.08, 0.0, -0.022)), V3(0.045, 0.050, 0.022), 0.005), if is_chim { Mat::FactionTrim } else { Mat::RustOxide });
        }
        h = h.u(sd_wedge(p, foot.add(V3(-0.20, 0.0, -0.008)), V3(0.12, 0.075, 0.048), 0.01, 0.05, 0.02, 0.008), Mat::HullMid);
    }
    h
}

fn sdf_walker_torso(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 1.22;
    let is_chim = faction == FAC_CHIMERA;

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

/// CHASSIS_MECH_QUAD (21): Massive broad 4-legged Ferrum Foundry Goliath Siege Quad-Walker Legs!
fn sdf_mech_quad_legs(p: V3, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let bob = pose.bob * 0.8;

    // Massive broad heavy industrial octagonal/square hip chassis platform
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.72 + bob), 0.54, 0.14), Mat::HullDark);
    h = h.u(sd_wedge(p, V3(0.0, 0.0, 0.76 + bob), V3(0.58, 0.56, 0.14), 0.10, 0.10, 0.10, 0.028), Mat::HullMid);
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.92 + bob), 0.40, 0.075), Mat::ArmorTrim);
    // Glowing under-chassis foundry reactor core
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.57 + bob), 0.24, 0.045), Mat::FactionGlow);

    // 4 massive splayed diagonal siege crab legs (FL, FR, RL, RR) in alternating stride!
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
        let hip   = V3(sx * 0.44, sy * 0.44, 0.74 + bob);
        let knee  = V3(sx * 0.86 + sw * 0.4, sy * 0.86, 0.84 + lift * 0.4);
        let ankle = V3(sx * 1.06 + sw * 0.65, sy * 1.06, 0.24 + lift);
        let foot  = V3(sx * 1.10 + sw * 0.72, sy * 1.10, 0.07 + lift);

        // Heavy upper boom + hydraulic piston
        h = h.u(sd_capsule(p, hip, knee, 0.115), Mat::ArmorTrim);
        let up_mid = hip.add(knee).mul(0.5).add(V3(0.0, 0.0, 0.07));
        h = h.u(sd_box(p, up_mid, V3(0.18, 0.16, 0.10), 0.022), Mat::HullLight);
        h = h.u(sd_capsule(p, hip.add(V3(0.0, 0.0, -0.10)), knee.add(V3(0.0, 0.0, -0.09)), 0.036), Mat::ChromePiston);

        // Massive knee joint with ochre hazard armor shield!
        h = h.u(sd_sphere(p, knee, 0.145), Mat::ArmorTrim);
        h = h.u(sd_box(p, knee.add(V3(sx * 0.10, sy * 0.10, 0.04)), V3(0.09, 0.09, 0.11), 0.016), Mat::HazardYellow);

        // Thick heavy armored lower leg + piston
        h = h.u(sd_capsule(p, knee, ankle, 0.098), Mat::HullMid);
        let shin_mid = knee.add(ankle).mul(0.5);
        h = h.u(sd_box(p, shin_mid.add(V3(sx * 0.05, sy * 0.05, 0.04)), V3(0.12, 0.12, 0.18), 0.018), Mat::HullLight);
        h = h.u(sd_box(p, shin_mid.add(V3(sx * 0.11, sy * 0.11, 0.05)), V3(0.055, 0.055, 0.10), 0.008), Mat::TeamMain);
        h = h.u(sd_capsule(p, knee.add(V3(-sx * 0.08, -sy * 0.08, -0.04)), ankle.add(V3(-sx * 0.06, -sy * 0.06, 0.06)), 0.032), Mat::ChromePiston);

        // Broad brutal hydraulic stomp pad foot
        h = h.u(sd_cyl_z(p, foot, 0.21, 0.065), Mat::HullDark);
        h = h.u(sd_cyl_z(p, foot.add(V3(0.0, 0.0, 0.05)), 0.15, 0.042), Mat::RustOxide);
    }
    h
}

/// CHASSIS_MECH_QUAD (21): Towering Goliath Heavy Foundry Siege Bunkered Turret!
fn sdf_mech_quad_torso(p: V3) -> Hit {
    let mut h = Hit::far();
    let tz = 1.24;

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

/// CHASSIS_MECH_SPIDER (22): Agile Chimera Tri-Leg Insectoid Stealth Hunter-Walker Legs!
fn sdf_mech_spider_legs(p: V3, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let bob = pose.bob * 0.7;

    // Sleek organic triangular insectoid pelvis hub
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.74 + bob), 0.32, 0.11), Mat::ArmorTrim);
    h = h.u(sd_wedge(p, V3(0.06, 0.0, 0.78 + bob), V3(0.36, 0.28, 0.09), 0.16, 0.08, 0.10, 0.020), Mat::HullMid);
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.87 + bob), 0.20, 0.055), Mat::WeaponMetal);

    // 3 dramatic razor-angled spider legs in 120-degree predatory Y-stance (2 wide front + 1 long rear tail-leg!)
    let tri_legs: [(f32, f32, f32, f32); 3] = [
        ( 0.56,  0.83, pose.l_swing * 0.85, pose.l_lift * 1.2),  // Front-Left
        ( 0.56, -0.83, pose.r_swing * 0.85, pose.r_lift * 1.2),  // Front-Right
        (-1.00,  0.00, -pose.l_swing * 0.65, pose.r_lift * 0.8), // Rear Stabilizer
    ];
    for (dx, dy, sw, lift) in tri_legs {
        let hip   = V3(dx * 0.26, dy * 0.26, 0.76 + bob);
        let knee  = V3(dx * 0.74 + sw * 0.25, dy * 0.74, 1.06 + lift * 0.5); // High insectoid arch!
        let mid_l = V3(dx * 1.02 + sw * 0.45, dy * 1.02, 0.54 + lift * 0.6);
        let claw  = V3(dx * 0.96 + sw * 0.65, dy * 0.96, 0.05 + lift);

        if box_bound(p, knee.add(claw).mul(0.5), V3(0.60, 0.60, 0.65)) >= h.d {
            continue;
        }
        // High-arched insectoid femur + bone rib fin
        h = h.u(sd_taper_cap(p, hip, knee, 0.072, 0.055), Mat::HullDark);
        h = h.u(sd_taper_cap(p, hip.add(V3(0.0, 0.0, 0.05)), knee.add(V3(0.0, 0.0, 0.06)), 0.036, 0.020), Mat::FactionTrim);
        // Spiked predator knee joint
        h = h.u(sd_sphere(p, knee, 0.088), Mat::ArmorTrim);
        h = h.u(sd_taper_cap(p, knee, knee.add(V3(dx * 0.16, dy * 0.16, 0.22)), 0.042, 0.008), Mat::FactionTrim);
        h = h.u(sd_sphere(p, knee.add(V3(dx * 0.07, dy * 0.07, 0.02)), 0.032), Mat::FactionGlow);
        // Long sleek tapering razor-tibia needle leg down to ground!
        h = h.u(sd_taper_cap(p, knee, mid_l, 0.068, 0.050), Mat::HullMid);
        h = h.u(sd_taper_cap(p, mid_l, claw, 0.052, 0.022), Mat::HullDark);
        // Team IFF armor cuff on upper tibia
        h = h.u(sd_taper_cap(p, knee.add(mid_l).mul(0.5), mid_l, 0.058, 0.046), Mat::TeamMain);
        // Split claw toe anchor
        h = h.u(sd_cyl_z(p, claw, 0.095, 0.038), Mat::ArmorTrim);
    }
    h
}

/// CHASSIS_MECH_SPIDER (22): Sleek Chimera Stealth Crescent Carapace + Long Rail-Lance!
fn sdf_mech_spider_torso(p: V3) -> Hit {
    let mut h = Hit::far();
    let tz = 1.04;

    // Sleek organic forward-swept obsidian chitin carapace (low, menacing arachnid profile!)
    h = h.u(sd_wedge(p, V3(0.04, 0.0, tz), V3(0.62, 0.42, 0.19), 0.28, 0.22, 0.16, 0.030), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(0.02, 0.0, tz + 0.13), V3(0.42, 0.28, 0.08), 0.18, 0.14, 0.10, 0.020), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.04, 0.0, tz + 0.19), V3(0.22, 0.14, 0.022), 0.008), Mat::TeamBright);

    // Swept chrome-bone flank mandibles + bold Team IFF shoulder wing stripes!
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_taper_cap(p, V3(-0.18, s * 0.34, tz + 0.04), V3(0.58, s * 0.26, tz - 0.04), 0.075, 0.018), Mat::HullLight);
        h = h.u(sd_taper_cap(p, V3(-0.22, s * 0.30, tz + 0.12), V3(-0.62, s * 0.46, tz + 0.34), 0.052, 0.010), Mat::FactionTrim);
        h = h.u(sd_box(p, V3(-0.02, s * 0.37, tz + 0.05), V3(0.34, 0.055, 0.078), 0.010), Mat::TeamBright);
    }
    h = h.u(sd_box(p, V3(-0.06, 0.0, tz + 0.21), V3(0.26, 0.18, 0.024), 0.008), Mat::TeamGlow);

    // Iconic TRIPLE glowing toxic-magenta spider eye cluster!
    h = h.u(sd_sphere(p, V3(0.58, 0.0, tz + 0.02), 0.056), Mat::FactionGlow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_sphere(p, V3(0.50, s * 0.13, tz + 0.00), 0.040), Mat::FactionGlow);
    }

    // Extra-long slender forward-raked Chimera stealth rail-lance barrel!
    if box_bound(p, V3(0.86, 0.0, tz + 0.10), V3(0.76, 0.16, 0.16)) < h.d {
        h = h.u(sd_box(p, V3(0.32, 0.0, tz + 0.14), V3(0.22, 0.08, 0.068), 0.012), Mat::ArmorTrim);
        h = h.u(sd_cyl_x(p, V3(0.88, 0.0, tz + 0.14), 0.032, 0.56), Mat::WeaponMetal);
        h = h.u(sd_box(p, V3(0.92, 0.0, tz + 0.175), V3(0.46, 0.018, 0.016), 0.004), Mat::FactionGlow);
        h = h.u(sd_box(p, V3(0.92, 0.0, tz + 0.105), V3(0.44, 0.018, 0.016), 0.004), Mat::FactionTrim);
    }

    // Rear curved abdomen sensor tail + dorsal spine ribs
    h = h.u(sd_wedge(p, V3(-0.46, 0.0, tz + 0.04), V3(0.24, 0.24, 0.14), 0.04, 0.16, 0.10, 0.022), Mat::HullDark);
    h = h.u(sd_box(p, V3(-0.62, 0.0, tz + 0.04), V3(0.035, 0.12, 0.055), 0.006), Mat::FactionGlow);
    h
}

// ============================================================================
// 2. COMMAND & LOGISTICS VEHICLES: CMD_MAST (9), LOG_TRUCK (10), LOG_CRANE (11)
// ============================================================================

/// CHASSIS_CMD_MAST (9, Vehicle): Ferrum Foreman Command Track / Chimera Wraith Stealth Command Bike!
/// Unmistakable tall twin whip-antennas + elevated glowing command halo/dish mast!
fn sdf_cmd_mast_veh(p: V3, faction: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let is_chim = faction == FAC_CHIMERA;

    if is_chim {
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

/// CHASSIS_LOG_CRANE (11): Heavy Depot Hauler / Reclaimer Salvage Rig with HUGE angled articulated crane boom!
fn sdf_log_crane(p: V3, faction: u8, anim: u8) -> Hit {
    let mut h = Hit::far();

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

/// CHASSIS_VEH_APC (12): Boxy high-roof troop carrier wedge (8x8 Aegis / Tracked Ferrum Box-Hauler!)
fn sdf_veh_apc(p: V3, faction: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20 + if anim % 2 == 1 { 0.008 } else { 0.0 };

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

/// CHASSIS_VEH_IFV (13): Hull (6x6 Razorback for AEGIS, Tracked Boar-2 BMP for FERRUM!)
fn sdf_ifv_hull(p: V3, faction: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.22 + if anim % 2 == 1 { 0.008 } else { 0.0 };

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

/// CHASSIS_VEH_IFV (13): Turret (Offset autocannon + prominent side-mounted twin ATGM pod!)
fn sdf_ifv_turret(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.67;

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

/// CHASSIS_VEH_SCOUT (14): Compact sleek low 4x4/6x6 armored scout buggy + tall recon GSR mast!
fn sdf_veh_scout(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.18;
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
fn sdf_veh_hover_hull(p: V3, faction: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let is_chim = faction == FAC_CHIMERA;
    let hz = 0.14 + if anim % 2 == 1 { 0.018 } else { 0.0 };

    // Wide flared dark rubber hovercraft plenum cushion skirt + underglow hover ring!
    h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.05), V3(1.04, 0.62, 0.10), 0.18, 0.14, 0.10, 0.035), Mat::RubberDark);
    h = h.u(sd_wedge(p, V3(0.0, 0.0, hz - 0.02), V3(0.92, 0.52, 0.032), 0.12, 0.10, 0.08, 0.012), if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::TeamGlow });

    // Wide sleek low-profile hover deck superstructure
    h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.20), V3(0.94, 0.52, 0.14), 0.28, 0.12, 0.12, 0.024), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(-0.04, 0.0, hz + 0.32), V3(0.60, 0.38, 0.045), 0.12, 0.06, 0.06, 0.012), Mat::TitaniumBright);

    if is_chim {
        // Split forward-raked Chimera predatory crescent prows!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(0.32, s * 0.36, hz + 0.18), V3(1.12, s * 0.24, hz + 0.14), 0.11, 0.028), Mat::HullLight);
            h = h.u(sd_taper_cap(p, V3(0.36, s * 0.38, hz + 0.25), V3(1.02, s * 0.26, hz + 0.20), 0.042, 0.010), Mat::FactionTrim);
        }
    } else {
        // AEGIS Lancer wide angular chamfered bow + headlights
        h = h.u(sd_wedge(p, V3(0.84, 0.0, hz + 0.16), V3(0.24, 0.44, 0.10), 0.16, 0.04, 0.08, 0.016), Mat::HullLight);
    }

    for s in [-1.0f32, 1.0] {
        // Bold wide flank Team IFF trim strip
        h = h.u(sd_box(p, V3(0.04, s * 0.47, hz + 0.24), V3(0.56, 0.042, 0.038), 0.008), Mat::TeamMain);
        // Twin iconic rear ducted hover-propulsion fan nacelles!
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

/// CHASSIS_VEH_HOVER (15): Sleek low-profile cavalry rail-turret!
fn sdf_veh_hover_turret(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.56;
    let is_chim = faction == FAC_CHIMERA;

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

/// CHASSIS_VEH_MBT (16): Broad Heavy Main Battle Tank Hull (wide tracks + side ERA bricks + engine deck!)
fn sdf_veh_mbt_hull(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    // Massive wide heavy MBT caterpillar tracks
    h = add_tracks(h, p, 1.04, 0.52, 0.20, faction);

    // Low broad armored glacis hull + prominent angled frontal armor beak
    h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.16), V3(1.06, 0.48, 0.18), 0.34, 0.10, 0.06, 0.024), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(0.78, 0.0, hz + 0.18), V3(0.28, 0.44, 0.12), 0.20, 0.04, 0.04, 0.014), Mat::HullLight);
    // Flat armored rear engine louvers
    h = h.u(sd_box(p, V3(-0.58, 0.0, hz + 0.34), V3(0.36, 0.34, 0.032), 0.008), Mat::ArmorTrim);
    for gx in [-0.78f32, -0.64, -0.50, -0.36] {
        h = h.u(sd_box(p, V3(gx, 0.0, hz + 0.368), V3(0.032, 0.28, 0.016), 0.004), Mat::HullDark);
    }

    // Prominent side ERA reactive armor brick skirts + bold Team IFF stripe!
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

    if faction == FAC_FERRUM {
        // Iconic PACT T-72/T-80 twin rear external fuel drums!
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_cyl_y(p, V3(-1.02, s * 0.22, hz + 0.24), 0.105, 0.18), Mat::RustOxide);
        }
    }
    h = add_faction_vehicle_trim(h, p, -1.00, 0.48, hz + 0.34, faction);
    h
}

/// CHASSIS_VEH_MBT (16): Wide low slab/wedge battle turret + EXTRA-LONG heavy central cannon/railgun!
fn sdf_veh_mbt_turret(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.62;

    if faction == FAC_FERRUM {
        // FERRUM T-80U / Moloch heavy cast-iron sloped turret + angled chevron ERA cheek bricks!
        h = h.u(sd_cyl_z(p, V3(-0.04, 0.0, tz), 0.46, 0.16), Mat::HullMid);
        h = h.u(sd_wedge(p, V3(-0.06, 0.0, tz + 0.04), V3(0.52, 0.44, 0.14), 0.16, 0.12, 0.10, 0.024), Mat::HullLight);
        for s in [-1.0f32, 1.0] {
            // Thick bolted cheek ERA wedges
            h = h.u(sd_box(p, V3(0.32, s * 0.28, tz + 0.02), V3(0.14, 0.12, 0.11), 0.014), Mat::ArmorTrim);
            h = h.u(sd_box(p, V3(0.38, s * 0.30, tz + 0.02), V3(0.07, 0.08, 0.08), 0.008), Mat::HazardYellow);
        }
    } else {
        // AEGIS Paladin NATO Abrams/Leopard 2A7 long angular composite wedge turret + bustle rack!
        h = h.u(sd_wedge(p, V3(-0.06, 0.0, tz), V3(0.62, 0.44, 0.16), 0.26, 0.10, 0.10, 0.022), Mat::HullLight);
        h = h.u(sd_box(p, V3(-0.62, 0.0, tz + 0.04), V3(0.14, 0.36, 0.11), 0.014), Mat::ArmorTrim);
    }

    // Bright top turret roof + crisp Team IFF panel + flank IFF chevrons!
    h = h.u(sd_wedge(p, V3(-0.08, 0.0, tz + 0.14), V3(0.38, 0.30, 0.045), 0.10, 0.06, 0.06, 0.010), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.185), V3(0.28, 0.25, 0.026), 0.006), Mat::TeamBright);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(-0.14, s * 0.43, tz + 0.05), V3(0.28, 0.045, 0.072), 0.008), Mat::TeamMain);
    }
    // Commander cupola + glowing optic sight
    h = h.u(sd_cyl_z(p, V3(-0.14, -0.18, tz + 0.20), 0.10, 0.042), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(0.24, 0.20, tz + 0.16), V3(0.09, 0.075, 0.068), 0.010), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(0.32, 0.20, tz + 0.16), V3(0.024, 0.050, 0.040), 0.004), Mat::FactionGlow);
    // Rear radio antenna
    h = h.u(sd_capsule(p, V3(-0.56, -0.26, tz + 0.12), V3(-0.64, -0.30, tz + 0.56), 0.012), Mat::ChromePiston);

    // ICONIC EXTRA-LONG HEAVY CENTRAL TANK RAIL/CANNON BARREL!
    if box_bound(p, V3(0.92, 0.0, tz + 0.02), V3(0.76, 0.14, 0.14)) < h.d {
        h = h.u(sd_box(p, V3(0.46, 0.0, tz + 0.02), V3(0.16, 0.13, 0.10), 0.014), Mat::ArmorTrim);
        h = h.u(sd_cyl_x(p, V3(0.98, 0.0, tz + 0.02), 0.048, 0.58), Mat::WeaponMetal);
        // Bore evacuator / rail accelerator collar!
        h = h.u(sd_cyl_x(p, V3(0.86, 0.0, tz + 0.02), 0.074, 0.14), Mat::HullMid);
        h = h.u(sd_box(p, V3(1.12, 0.0, tz + 0.056), V3(0.36, 0.022, 0.018), 0.004), Mat::FactionGlow);
        h = h.u(sd_cyl_x(p, V3(1.54, 0.0, tz + 0.02), 0.062, 0.055), Mat::CopperMuzzle);
    }
    h
}

/// CHASSIS_VEH_TD (17): Low TURRETLESS casemate wedge + OVERSIZED EXTRA-LONG rail/152mm barrel!
fn sdf_veh_td(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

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

/// CHASSIS_VEH_FLAME (18): Heavy front DOZER BLADE + twin huge pressurized rear napalm fuel cylinders!
fn sdf_veh_flame_hull(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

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

/// CHASSIS_VEH_FLAME (18): Compact squat armored flamethrower turret w/ thick shrouded nozzle & glowing pilot flame!
fn sdf_veh_flame_turret(p: V3, anim: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.62;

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

/// CHASSIS_ART_MORTAR (23): Compact armored carrier with OPEN-TOP REAR MORTAR BAY & steeply elevated tube!
fn sdf_art_mortar(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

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

    // Hull with carved recessed OPEN-TOP rear firing pit!
    let mut hull = Hit::far();
    hull = hull.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.19), V3(0.88, 0.44, 0.20), 0.28, 0.06, 0.08, 0.022), Mat::HullMid);
    // Carve open mortar bay out of the rear roof!
    hull = hull.sub_d(sd_box(p, V3(-0.32, 0.0, hz + 0.34), V3(0.36, 0.27, 0.16), 0.012));
    h = h.u(hull.d, hull.m);

    // Folded open side bay doors flanking the mortar pit!
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(-0.32, s * 0.37, hz + 0.46), V3(0.36, 0.036, 0.095), 0.008), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.06, s * 0.41, hz + 0.28), V3(0.56, 0.040, 0.042), 0.006), Mat::TeamMain);
    }
    // Forward driver cab viewport
    h = h.u(sd_box(p, V3(0.62, 0.0, hz + 0.28), V3(0.06, 0.24, 0.044), 0.008), Mat::FactionGlow);

    // ICONIC STEEPLY ELEVATED (~58 deg!) SHORT THICK MORTAR TUBE RISING OUT OF OPEN BAY!
    if box_bound(p, V3(-0.18, 0.0, hz + 0.62), V3(0.50, 0.26, 0.54)) < h.d {
        let base_m = V3(-0.46, 0.0, hz + 0.24);
        let tip_m = V3(0.06, 0.0, hz + 1.06);
        h = h.u(sd_cyl_z(p, base_m, 0.18, 0.060), Mat::ArmorTrim);
        h = h.u(sd_capsule(p, base_m, tip_m, 0.088), Mat::WeaponMetal);
        h = h.u(sd_capsule(p, base_m.add(V3(0.14, 0.0, 0.08)), tip_m.add(V3(-0.10, 0.0, -0.22)), 0.032), Mat::ChromePiston);
        h = h.u(sd_sphere(p, tip_m, 0.105), Mat::CopperMuzzle);
    }
    h = add_faction_vehicle_trim(h, p, -0.86, 0.40, hz + 0.36, faction);
    h
}

/// CHASSIS_ART_SPH (24): Long Heavy Self-Propelled Howitzer Hull w/ rear recoil spades!
fn sdf_art_sph_hull(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    h = add_tracks(h, p, 1.06, 0.50, 0.20, faction);
    // Low forward engine deck + driver cab (turret sits far back!)
    h = h.u(sd_wedge(p, V3(0.04, 0.0, hz + 0.16), V3(1.06, 0.46, 0.17), 0.28, 0.06, 0.06, 0.022), Mat::HullMid);
    h = h.u(sd_box(p, V3(0.56, 0.0, hz + 0.32), V3(0.32, 0.38, 0.04), 0.010), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(0.84, 0.18, hz + 0.24), V3(0.055, 0.14, 0.044), 0.006), Mat::FactionGlow);
    // Travel lock clamp strut at bow
    h = h.u(sd_capsule(p, V3(0.92, -0.12, hz + 0.32), V3(0.92, 0.12, hz + 0.32), 0.028), Mat::HazardYellow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.06, s * 0.46, hz + 0.28), V3(0.76, 0.040, 0.038), 0.006), Mat::TeamMain);
        // Heavy rear hydraulic recoil earth-spades!
        h = h.u(sd_wedge(p, V3(-1.08, s * 0.28, 0.16), V3(0.10, 0.15, 0.14), 0.04, 0.04, 0.02, 0.012), Mat::ArmorTrim);
    }
    h
}

/// CHASSIS_ART_SPH (24): MASSIVE tall rear box turret + SUPER-LONG steeply elevated howitzer barrel!
fn sdf_art_sph_turret(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.72;

    // Massive tall boxy rear-biased SPH turret (M109 Paladin / 2S3 Akatsiya iconic block!)
    h = h.u(sd_wedge(p, V3(-0.34, 0.0, tz), V3(0.54, 0.44, 0.28), 0.12, 0.06, 0.06, 0.024), Mat::HullLight);
    h = h.u(sd_box(p, V3(-0.36, 0.0, tz + 0.26), V3(0.42, 0.34, 0.045), 0.012), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.38, 0.0, tz + 0.305), V3(0.28, 0.24, 0.022), 0.006), Mat::TeamBright);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(-0.34, s * 0.43, tz + 0.04), V3(0.38, 0.040, 0.095), 0.008), Mat::TeamMain);
    }
    if faction == FAC_AEGIS {
        // Counter-battery laser/GSR dome on turret top
        h = h.u(sd_cyl_z(p, V3(-0.56, 0.18, tz + 0.36), 0.10, 0.08), Mat::ArmorTrim);
        h = h.u(sd_sphere(p, V3(-0.56, 0.18, tz + 0.45), 0.075), Mat::FactionGlow);
    } else {
        // Ferrum riveted ammo bustle & orange furnace vent
        h = h.u(sd_box(p, V3(-0.88, 0.0, tz + 0.06), V3(0.10, 0.32, 0.18), 0.012), Mat::RustOxide);
    }

    // ICONIC SUPER-LONG STEEPLY ELEVATED (~26 deg upward!) 155MM HOWITZER BARREL!
    let b_start = V3(0.14, 0.0, tz + 0.02);
    let b_end   = V3(1.56, 0.0, tz + 0.70);
    if box_bound(p, V3(0.84, 0.0, tz + 0.36), V3(0.88, 0.20, 0.48)) < h.d {
        // Heavy armored gun cradle & recoil recuperator cylinders
        h = h.u(sd_capsule(p, V3(0.06, 0.0, tz - 0.02), V3(0.46, 0.0, tz + 0.16), 0.115), Mat::ArmorTrim);
        // Main super-long elevated cannon tube
        h = h.u(sd_capsule(p, b_start, b_end, 0.052), Mat::WeaponMetal);
        // Fume extractor bulge mid-barrel
        let mid_b = b_start.add(b_end).mul(0.5);
        h = h.u(sd_capsule(p, mid_b.sub(V3(0.12, 0.0, 0.06)), mid_b.add(V3(0.12, 0.0, 0.06)), 0.078), Mat::HullMid);
        // Oversized double-baffle artillery muzzle brake!
        h = h.u(sd_capsule(p, b_end.sub(V3(0.04, 0.0, 0.02)), b_end.add(V3(0.12, 0.0, 0.06)), 0.092), Mat::CopperMuzzle);
        h = h.u(sd_sphere(p, b_start.add(V3(0.32, 0.0, 0.22)), 0.032), Mat::FactionGlow);
    }
    h
}

/// CHASSIS_ART_MLRS (25): UNMISTAKABLE TILTED (~36 deg!) MULTI-TUBE ROCKET LAUNCHER RACK!
fn sdf_art_mlrs(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;
    let is_chim = faction == FAC_CHIMERA;

    // Armored carrier hull (heavy tracked TOS/Uragan for Ferrum, sleek 6x6 launcher for Chimera!)
    if is_chim {
        for s in [-1.0f32, 1.0] {
            if box_bound(p, V3(0.0, s * 0.44, 0.19), V3(0.84, 0.16, 0.22)) < h.d {
                for ax in [-0.58f32, -0.04, 0.52] {
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.18, 0.086), Mat::RubberDark);
                    h = h.u(sd_cyl_y(p, V3(ax, s * 0.45, 0.18), 0.094, 0.060), Mat::HullLight);
                }
            }
        }
    } else {
        h = add_tracks(h, p, 0.98, 0.50, 0.20, faction);
    }

    h = h.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.16), V3(0.98, 0.46, 0.17), 0.26, 0.08, 0.06, 0.022), Mat::HullMid);
    // Low forward armored crew cab clearly separated in front of rocket pod
    h = h.u(sd_wedge(p, V3(0.68, 0.0, hz + 0.34), V3(0.28, 0.38, 0.14), 0.12, 0.04, 0.05, 0.018), Mat::HullLight);
    h = h.u(sd_box(p, V3(0.88, 0.0, hz + 0.36), V3(0.048, 0.28, 0.055), 0.006), Mat::FactionGlow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.04, s * 0.46, hz + 0.26), V3(0.72, 0.040, 0.040), 0.006), Mat::TeamMain);
    }

    // ICONIC MASSIVE TILTED (~36 deg upward!) MULTI-TUBE ROCKET POD BOX!
    if box_bound(p, V3(-0.24, 0.0, hz + 0.70), V3(0.78, 0.50, 0.56)) < h.d {
        // Elevated hydraulic lift cradle under the rocket rack
        h = h.u(sd_cyl_z(p, V3(-0.36, 0.0, hz + 0.38), 0.26, 0.10), Mat::ArmorTrim);
        h = h.u(sd_capsule(p, V3(-0.10, 0.0, hz + 0.34), V3(0.06, 0.0, hz + 0.72), 0.042), Mat::ChromePiston);

        // Rotate local coordinates by +36 deg pitch around Y!
        let rp = p.sub(V3(-0.26, 0.0, hz + 0.74)).rot_y(0.809, -0.588);
        // Huge heavy multi-tube armored rocket box!
        h = h.u(sd_box(rp, V3(0.0, 0.0, 0.0), V3(0.56, 0.38, 0.24), 0.022), Mat::HullLight);
        h = h.u(sd_box(rp, V3(0.0, 0.0, 0.24), V3(0.46, 0.30, 0.028), 0.008), Mat::TitaniumBright);
        h = h.u(sd_box(rp, V3(-0.02, 0.0, 0.27), V3(0.28, 0.20, 0.018), 0.005), Mat::TeamBright);
        // Side hazard/faction stripe bands on the rocket box
        let pod_band = if is_chim { Mat::FactionTrim } else { Mat::HazardYellow };
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(rp, V3(0.18, s * 0.39, 0.0), V3(0.14, 0.024, 0.22), 0.006), pod_band);
        }
        // Iconic 4x3 grid of rocket warhead noses gleaming on the front launcher face!
        h = h.u(sd_box(rp, V3(0.54, 0.0, 0.0), V3(0.036, 0.35, 0.21), 0.008), Mat::ArmorTrim);
        for iy in 0..4 {
            let ry = -0.24 + (iy as f32) * 0.16;
            for iz in 0..3 {
                let rz = -0.12 + (iz as f32) * 0.12;
                h = h.u(sd_cyl_x(rp, V3(0.58, ry, rz), 0.048, 0.055), Mat::FactionGlow);
            }
        }
    }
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
fn sdf_aa_sam_hull(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;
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

/// CHASSIS_AA_SAM (27): QUAD ANGLED SAM MISSILE CANISTERS / EXPOSED RAIL MISSILES — ZERO RADAR DISH!
fn sdf_aa_sam_turret(p: V3, faction: u8) -> Hit {
    let mut h = Hit::far();
    let tz = 0.58;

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

/// CHASSIS_VEH_EW (28, Vehicle): FERRUM Static-Mill / Hound GSR & CHIMERA Nightmare Cyber-EW!
/// UNMISTAKABLE TALL VERTICAL GLOWING SPIRAL / OCTAGONAL EW JAMMER MAST!
fn sdf_veh_ew(p: V3, faction: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20;

    if faction == FAC_FERRUM {
        h = add_tracks(h, p, 0.90, 0.46, 0.19, faction);
    } else {
        for s in [-1.0f32, 1.0] {
            for ax in [-0.56f32, 0.0, 0.56] {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.18, 0.082), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.45, 0.18), 0.092, 0.058), Mat::HullLight);
            }
        }
    }

    // Compact armored EW electronics van hull (ZERO gun barrel!)
    h = h.u(sd_wedge(p, V3(0.0, 0.0, hz + 0.19), V3(0.90, 0.44, 0.19), 0.26, 0.08, 0.08, 0.022), Mat::HullMid);
    h = h.u(sd_box(p, V3(0.70, 0.0, hz + 0.26), V3(0.055, 0.26, 0.048), 0.008), Mat::FactionGlow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.0, s * 0.44, hz + 0.28), V3(0.62, 0.042, 0.048), 0.008), Mat::TeamMain);
        // Side radiator cooling fins
        h = h.u(sd_box(p, V3(-0.34, s * 0.47, hz + 0.20), V3(0.28, 0.055, 0.095), 0.008), Mat::ArmorTrim);
    }

    // ICONIC TALL VERTICAL GLOWING SPIRAL / OCTAGONAL EW JAMMER TOWER!
    if box_bound(p, V3(-0.14, 0.0, hz + 0.84), V3(0.42, 0.42, 0.58)) < h.d {
        let mx = -0.14f32;
        h = h.u(sd_cyl_z(p, V3(mx, 0.0, hz + 0.44), 0.24, 0.10), Mat::ArmorTrim);
        // Central vertical jammer spire column
        h = h.u(sd_cyl_z(p, V3(mx, 0.0, hz + 0.88), 0.078, 0.44), Mat::TitaniumBright);
        // 3 stacked glowing pulsing electromagnetic jammer rings (alternating phase!)
        for k in 0..3 {
            let rz = hz + 0.62 + (k as f32) * 0.24;
            let rad = 0.28 - (k as f32) * 0.055;
            let active = ((k + anim as usize) & 1) == 0;
            h = h.u(sd_torus_z(p, V3(mx, 0.0, rz), rad, 0.036), if active { Mat::FactionGlow } else { Mat::FactionTrim });
        }
        // Vertical dipole fins around spire + glowing top emitter orb!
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

/// CHASSIS_AIR_RECON (29): Compact twin-duct VTOL scout spinner (AEGIS Kestrel / FERRUM Moth / CHIMERA Owl)
fn sdf_air_recon(p: V3, faction: u8, anim: u8, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let z = 0.58;

    if faction == FAC_CHIMERA {
        // OWL WHISPER-DRONE: Ultra-sleek curved crescent stealth flying-wing recon drone!
        h = h.u(sd_wedge(p, V3(0.04, 0.0, z), V3(0.46, 0.34, 0.11), 0.24, 0.14, 0.14, 0.022), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.0, 0.0, z + 0.10), V3(0.22, 0.14, 0.022), 0.006), Mat::TeamBright);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_taper_cap(p, V3(0.18, s * 0.18, z), V3(-0.34, s * 0.72, z + 0.06), 0.12, 0.030), Mat::HullLight);
            h = h.u(sd_taper_cap(p, V3(-0.18, s * 0.52, z + 0.04), V3(-0.50, s * 0.68, z + 0.14), 0.045, 0.012), Mat::FactionTrim);
            let pl_h = if anim.is_multiple_of(2) { 0.22 } else { 0.14 };
            h = h.u(sd_capsule(p, V3(-0.28, s * 0.20, z - 0.04), V3(-0.28 - pl_h, s * 0.22, z - 0.12), 0.048), Mat::FactionGlow);
        }
        h = h.u(sd_sphere(p, V3(0.26, 0.0, z - 0.12), 0.115), Mat::ArmorTrim);
        h = h.u(sd_sphere(p, V3(0.35, 0.0, z - 0.12), 0.056), Mat::FactionGlow);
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

/// CHASSIS_AIR_GUNSHIP (30): WIDE STUB-WING ROCKET-POD ATTACK GUNSHIP VTOL (Apache / Mi-24 Hind / Nightjar)!
fn sdf_air_gunship(p: V3, faction: u8, anim: u8, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let z = 0.64;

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

/// CHASSIS_AIR_SEAD (31): Sleek forward-swept / cranked DELTA-WING anti-radiation hunter UCAV!
fn sdf_air_sead(p: V3, faction: u8, anim: u8) -> Hit {
    let mut h = Hit::far();
    let z = 0.62;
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

/// CHASSIS_AIR_SWARM (32): TIGHT V-FORMATION TRIO OF 3 SCREAMING MICRO KILLER-DRONES!
fn sdf_air_swarm(p: V3, anim: u8) -> Hit {
    let mut h = Hit::far();
    let bob = if anim.is_multiple_of(2) { 0.05 } else { -0.05 };
    let pl = if anim.is_multiple_of(2) { 0.28 } else { 0.19 };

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

fn sdf_infantry(p: V3, kind_idx: u8, faction: u8, anim: u8) -> Hit {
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
    let is_crouch = kind_idx == 5 || kind_idx == 3;
    let crouch_dz = if is_crouch { -0.10 } else { 0.0 };

    let (armor_mat, visor_mat, has_coat) = match kind_idx {
        0 => (Mat::HullMid, Mat::FactionGlow, false),           // INF_LINE
        1 => (Mat::HullMid, Mat::FactionGlow, false),           // INF_SHIELD
        2 => (Mat::HullMid, Mat::FactionGlow, false),           // INF_ATGM
        3 => (Mat::HullMid, Mat::FactionGlow, false),           // INF_MG
        4 => (Mat::HullMid, Mat::FactionGlow, true),            // INF_JETPACK
        5 => (Mat::TrenchCloth, Mat::FactionGlow, true),        // INF_PHASE
        6 => (Mat::CamoOlive, Mat::FactionGlow, false),         // INF_SNIPER
        7 => (Mat::HullLight, Mat::FactionGlow, false),         // INF_EXOSUIT
        8 => (Mat::HullDark, Mat::FactionGlow, true),           // INF_OVERSEER
        9 => (Mat::TrenchCloth, Mat::GlowGold, true),           // INF_COMMAND
        _ => (Mat::HullDark, Mat::FactionGlow, false),          // INF_JAMMER
    };

    let w_mul = if is_exo { 1.48 } else { 1.0 };
    let lift_z = if jet_boost { 0.12 } else { 0.0 };
    let l_foot = V3(stride, 0.105 * w_mul, 0.055 + lift_z);
    let r_foot = V3(-stride * 0.85, -0.105 * w_mul, 0.055 + lift_z * 0.8);
    let l_knee = V3(stride * 0.55 + 0.05, 0.11 * w_mul, 0.34 + bob * 0.5 + lift_z * 0.5 + crouch_dz * 0.4);
    let r_knee = V3(-stride * 0.45 + 0.04, -0.11 * w_mul, 0.34 + bob * 0.5 + lift_z * 0.4 + crouch_dz * 0.4);
    let l_hip  = V3(0.0, 0.095 * w_mul, 0.60 + bob + crouch_dz);
    let r_hip  = V3(0.0, -0.095 * w_mul, 0.60 + bob + crouch_dz);

    let leg_r = if is_exo { 0.098 } else { 0.068 };
    h = h.u(sd_capsule(p, l_hip, l_knee, leg_r), Mat::ClothDark);
    h = h.u(sd_capsule(p, r_hip, r_knee, leg_r), Mat::ClothDark);
    h = h.u(sd_capsule(p, l_knee, l_foot, leg_r * 0.86), Mat::HullDark);
    h = h.u(sd_capsule(p, r_knee, r_foot, leg_r * 0.86), Mat::HullDark);
    h = h.u(sd_box(p, l_knee.add(V3(0.046, 0.0, 0.01)), V3(0.032 * w_mul, 0.044 * w_mul, 0.052), 0.01), Mat::HullLight);
    h = h.u(sd_box(p, r_knee.add(V3(0.046, 0.0, 0.01)), V3(0.032 * w_mul, 0.044 * w_mul, 0.052), 0.01), Mat::HullLight);
    h = h.u(sd_box(p, l_foot.add(V3(0.045, 0.0, -0.012)), V3(0.092 * w_mul, 0.052 * w_mul, 0.044), 0.012), Mat::RubberDark);
    h = h.u(sd_box(p, r_foot.add(V3(0.045, 0.0, -0.012)), V3(0.092 * w_mul, 0.052 * w_mul, 0.044), 0.012), Mat::RubberDark);

    let tz = 0.85 + bob + crouch_dz;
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
    h = h.u(sd_wedge(p, V3(0.095 * w_mul, 0.0, tz + 0.05), V3(0.068 * w_mul, 0.15 * w_mul, 0.13), 0.02, 0.01, 0.02, 0.016), if kind_idx == 6 { Mat::CamoOlive } else { Mat::TitaniumBright });
    h = h.u(sd_box(p, V3(0.148 * w_mul, 0.0, tz + 0.06), V3(0.016, 0.058, 0.032), 0.004), Mat::TeamGlow);
    h = h.u(sd_cyl_z(p, V3(0.01, 0.0, tz + 0.22), 0.095 * (if is_exo { 1.2 } else { 1.0 }), 0.032), Mat::ArmorTrim);

    // Pauldrons (bold Team IFF shoulder markings!)
    let pauldron_mat = match kind_idx {
        9 => Mat::GlowGold,
        6 => Mat::CamoOlive,
        _ => Mat::TeamMain,
    };
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_wedge(p, V3(0.0, s * 0.225 * w_mul, tz + 0.145), V3(0.105 * w_mul, 0.082 * w_mul, 0.092 * (if is_exo { 1.35 } else { 1.0 })), 0.02, 0.02, 0.02, 0.026), pauldron_mat);
        h = h.u(sd_box(p, V3(0.0, s * 0.262 * w_mul, tz + 0.165), V3(0.072 * w_mul, 0.024, 0.038), 0.008), Mat::TeamBright);
    }

    // Head + Faction Helmet Grammar
    let head = V3(if is_exo { 0.09 } else { 0.03 }, 0.0, tz + if is_exo { 0.29 } else { 0.34 });
    h = h.u(sd_sphere(p, head, if is_exo { 0.135 } else { 0.118 }), if kind_idx == 5 || kind_idx == 6 { armor_mat } else { Mat::HullLight });
    h = h.u(sd_wedge(p, head.add(V3(0.01, 0.0, 0.065)), V3(0.125, 0.105, 0.048), 0.03, 0.02, 0.02, 0.018), if kind_idx == 6 { Mat::CamoOlive } else { Mat::TitaniumBright });
    h = h.u(sd_box(p, head.add(V3(0.07, 0.0, -0.058)), V3(0.060, 0.078, 0.038), 0.010), Mat::ArmorTrim);
    h = h.u(sd_box(p, head.add(V3(0.102, 0.0, 0.012)), V3(0.038, 0.095, 0.038), 0.008), visor_mat);
    if faction == FAC_CHIMERA && kind_idx != 6 {
        // Chimera narrow predator crown spine
        h = h.u(sd_taper_cap(p, head.add(V3(-0.02, 0.0, 0.08)), head.add(V3(-0.16, 0.0, 0.20)), 0.036, 0.010), Mat::FactionTrim);
    }

    match kind_idx {
        // 0: CHASSIS_INF_LINE — Slender agile rifle trooper w/ crisp long assault rifle!
        0 => {
            h = h.u(sd_box(p, V3(-0.14, 0.0, tz + 0.04), V3(0.065, 0.115, 0.14), 0.014), Mat::ArmorTrim);
            if faction == FAC_FERRUM {
                h = h.u(sd_box(p, V3(0.14, 0.0, tz - 0.06), V3(0.026, 0.14, 0.040), 0.005), Mat::HazardYellow);
            }
            let rp = p.sub(V3(0.28 - fire_kick, 0.04, tz + 0.01)).rot_z(0.96, 0.26);
            h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.22 - fire_kick, 0.12, tz - 0.01), 0.042), armor_mat);
            h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), V3(0.32 - fire_kick, -0.02, tz + 0.00), 0.040), armor_mat);
            h = h.u(sd_box(rp, V3(0.08, 0.0, 0.0), V3(0.30, 0.030, 0.046), 0.007), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(rp, V3(0.42, 0.0, 0.01), 0.018, 0.12), Mat::ChromePiston);
            h = h.u(sd_box(rp, V3(0.14, 0.0, 0.048), V3(0.06, 0.020, 0.022), 0.004), Mat::FactionGlow);
        }
        // 1: CHASSIS_INF_SHIELD — Broad vertical riot shield + heavy shotgun/slag-cutter!
        1 => {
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
        // 2: CHASSIS_INF_ATGM — ICONIC OVERSIZED SHOULDER-MOUNTED ATGM MISSILE LAUNCHER TUBE!
        2 => {
            // Spare missile pack on back
            h = h.u(sd_box(p, V3(-0.18, -0.06, tz + 0.02), V3(0.09, 0.13, 0.20), 0.016), Mat::ArmorTrim);
            // Bracing arms gripping the huge shoulder tube
            h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.06), V3(0.22, 0.20, tz + 0.18), 0.044), armor_mat);
            h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.06), V3(0.34, 0.14, tz + 0.17), 0.042), armor_mat);
            // HUGE prominent ATGM tube extending far forward AND behind the shoulder!
            let tube_y = 0.20f32;
            let tube_z = tz + 0.24;
            h = h.u(sd_cyl_x(p, V3(0.20 - fire_kick * 0.5, tube_y, tube_z), 0.088, 0.56), if faction == FAC_FERRUM { Mat::CamoOlive } else { Mat::WeaponMetal });
            // Flared front launch shroud + glowing warhead seeker tip!
            h = h.u(sd_cyl_x(p, V3(0.76 - fire_kick * 0.5, tube_y, tube_z), 0.106, 0.055), Mat::HazardYellow);
            h = h.u(sd_sphere(p, V3(0.83 - fire_kick * 0.5, tube_y, tube_z), 0.072), Mat::GlowOrange);
            // Flared rear backblast exhaust bell!
            h = h.u(sd_cyl_x(p, V3(-0.38 - fire_kick * 0.5, tube_y, tube_z), 0.108, 0.055), Mat::ArmorTrim);
            // Side optical targeting sight unit
            h = h.u(sd_box(p, V3(0.32, tube_y - 0.11, tube_z + 0.04), V3(0.11, 0.055, 0.065), 0.008), Mat::TitaniumBright);
            h = h.u(sd_sphere(p, V3(0.43, tube_y - 0.11, tube_z + 0.04), 0.036), Mat::FactionGlow);
        }
        // 3: CHASSIS_INF_MG — HEAVY TRIPOD-MOUNTED ROTARY MG NEST!
        3 => {
            // Bulky ammo feeder backpack
            h = h.u(sd_box(p, V3(-0.18, 0.0, tz + 0.03), V3(0.095, 0.15, 0.19), 0.016), Mat::ArmorTrim);
            let gun_c = V3(0.42 - fire_kick, 0.0, tz - 0.06);
            // Wide grounded heavy tripod legs standing prominently in front!
            h = h.u(sd_capsule(p, gun_c.add(V3(0.06, 0.0, -0.06)), V3(0.76,  0.00, 0.04), 0.030), Mat::ChromePiston);
            h = h.u(sd_capsule(p, gun_c.add(V3(0.06, 0.0, -0.06)), V3(0.32,  0.34, 0.04), 0.030), Mat::ChromePiston);
            h = h.u(sd_capsule(p, gun_c.add(V3(0.06, 0.0, -0.06)), V3(0.32, -0.34, 0.04), 0.030), Mat::ChromePiston);
            // Gunner arms holding rear spade grips
            h = h.u(sd_capsule(p, V3(0.02,  0.21, tz + 0.04), gun_c.add(V3(-0.18,  0.10, 0.02)), 0.042), armor_mat);
            h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), gun_c.add(V3(-0.18, -0.10, 0.02)), 0.042), armor_mat);
            // Bulky rotary MG receiver + wide side ammo drum + multi-barrel cluster!
            h = h.u(sd_box(p, gun_c, V3(0.24, 0.095, 0.105), 0.014), Mat::WeaponMetal);
            h = h.u(sd_box(p, gun_c.add(V3(0.02, -0.16, -0.02)), V3(0.11, 0.085, 0.105), 0.012), Mat::HazardYellow);
            h = h.u(sd_cyl_x(p, gun_c.add(V3(0.38, 0.0, 0.03)), 0.032, 0.24), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(p, gun_c.add(V3(0.38, 0.0, -0.03)), 0.032, 0.24), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(p, gun_c.add(V3(0.56, 0.0, 0.0)), 0.064, 0.035), Mat::CopperMuzzle);
            h = h.u(sd_box(p, gun_c.add(V3(0.14, 0.0, 0.11)), V3(0.10, 0.045, 0.032), 0.005), Mat::FactionGlow);
        }
        // 4: CHASSIS_INF_JETPACK — TWIN ANGLED V-WING DORSAL THRUSTER PACKS!
        4 => {
            h = h.u(sd_wedge(p, V3(-0.17, 0.0, tz + 0.06), V3(0.09, 0.15, 0.19), 0.02, 0.03, 0.02, 0.016), Mat::TitaniumBright);
            for s in [-1.0f32, 1.0] {
                if faction == FAC_CHIMERA {
                    // Swept Harpy razor-blade jet wings!
                    h = h.u(sd_taper_cap(p, V3(-0.18, s * 0.12, tz + 0.14), V3(-0.34, s * 0.62, tz + 0.50), 0.088, 0.018), Mat::HullLight);
                    h = h.u(sd_taper_cap(p, V3(-0.20, s * 0.16, tz + 0.22), V3(-0.38, s * 0.60, tz + 0.54), 0.034, 0.010), Mat::FactionTrim);
                } else {
                    // Dramatic flared NATO V-wing dorsal aero-thrusters unmistakable from ALL angles!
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
        // 5: CHASSIS_INF_PHASE — CROUCHED PHASE-BLADE STALKER + GLOWING DORSAL SPINE + TWIN ENERGY BLADES!
        5 => {
            h = h.u(sd_box(p, V3(-0.14, 0.0, tz + 0.04), V3(0.060, 0.105, 0.18), 0.014), Mat::ArmorTrim);
            for k in 0..4 {
                let zp = tz - 0.09 + (k as f32) * 0.082;
                h = h.u(sd_box(p, V3(-0.19, 0.0, zp), V3(0.046, 0.075, 0.024), 0.005), Mat::FactionGlow);
            }
            h = h.u(sd_wedge(p, head.add(V3(-0.04, 0.0, 0.02)), V3(0.145, 0.145, 0.135), 0.04, 0.04, 0.04, 0.018), Mat::TrenchCloth);
            // Swept twin forearm phase-blades jutting cleanly forward!
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_capsule(p, V3(0.03, s * 0.21, tz + 0.05), V3(0.26, s * 0.22, tz + 0.00), 0.042), Mat::TrenchCloth);
                h = h.u(sd_box(p, V3(0.36, s * 0.22, tz + 0.010), V3(0.14, 0.030, 0.044), 0.006), Mat::WeaponMetal);
                h = h.u(sd_taper_cap(p, V3(0.34, s * 0.23, tz + 0.02), V3(0.74, s * 0.26, tz - 0.04), 0.032, 0.008), Mat::FactionGlow);
            }
        }
        // 6: CHASSIS_INF_SNIPER — GHILLIE CLOAK + EXTRA-LONG THIN RAIL-SNIPER BARREL!
        6 => {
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
        // 7: CHASSIS_INF_EXOSUIT — MASSIVE BROAD HUNCHED HEAVY MINING-EXOSUIT!
        7 => {
            // Huge hunched armored roll-cage reactor hunchback towering above helmet!
            h = h.u(sd_wedge(p, V3(-0.14, 0.0, tz + 0.22), V3(0.22, 0.30, 0.24), 0.06, 0.06, 0.04, 0.026), Mat::HullMid);
            h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.44), V3(0.16, 0.24, 0.045), 0.010), Mat::HazardYellow);
            // Twin dorsal industrial exhaust stacks!
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_cyl_z(p, V3(-0.24, s * 0.24, tz + 0.44), 0.048, 0.20), Mat::RustOxide);
                h = h.u(sd_cyl_z(p, V3(-0.24, s * 0.24, tz + 0.62), 0.058, 0.025), Mat::CopperMuzzle);
            }
            // Heavy pneumatic forearm autocannon (right) + industrial hydraulic smash-claw/buckler (left)
            h = h.u(sd_capsule(p, V3(0.02, 0.33, tz + 0.08), V3(0.32 - fire_kick, 0.28, tz - 0.04), 0.082), Mat::HullLight);
            h = h.u(sd_box(p, V3(0.46 - fire_kick, 0.28, tz - 0.04), V3(0.28, 0.075, 0.085), 0.012), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(p, V3(0.76 - fire_kick, 0.28, tz - 0.04), 0.036, 0.14), Mat::CopperMuzzle);
            h = h.u(sd_capsule(p, V3(0.02, -0.33, tz + 0.08), V3(0.28, -0.30, tz - 0.04), 0.082), Mat::HullLight);
            h = h.u(sd_box(p, V3(0.36, -0.32, tz - 0.04), V3(0.12, 0.11, 0.16), 0.016), Mat::HazardYellow);
            h = h.u(sd_box(p, V3(-0.34, 0.0, tz + 0.12), V3(0.036, 0.16, 0.12), 0.006), Mat::FactionGlow);
        }
        // 8: CHASSIS_INF_OVERSEER — ICONIC ELEVATED GLOWING SONIC / COMMAND RING-HALO ABOVE SQUAD!
        8 => {
            h = h.u(sd_box(p, V3(-0.16, 0.0, tz + 0.05), V3(0.10, 0.15, 0.19), 0.016), Mat::ArmorTrim);
            // Twin dorsal projector pylons supporting a HUGE glowing floating ring-halo high above head!
            let halo_c = V3(-0.04, 0.0, tz + 0.68);
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_capsule(p, V3(-0.16, s * 0.14, tz + 0.20), halo_c.add(V3(-0.08, s * 0.22, -0.02)), 0.022), Mat::ChromePiston);
            }
            let halo_mat = if anim.is_multiple_of(2) { Mat::FactionGlow } else { Mat::GlowGold };
            h = h.u(sd_torus_z(p, halo_c, 0.28, 0.042), halo_mat);
            h = h.u(sd_sphere(p, halo_c, 0.082), Mat::FactionGlow);
            // Chest sonic/discipline projector emitter + weapon
            h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.24 - fire_kick, 0.10, tz + 0.02), 0.044), armor_mat);
            h = h.u(sd_box(p, V3(0.36 - fire_kick, 0.08, tz + 0.02), V3(0.22, 0.048, 0.062), 0.008), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(p, V3(0.56 - fire_kick, 0.08, tz + 0.02), 0.068, 0.055), Mat::FactionGlow);
        }
        // 9: CHASSIS_CMD_MAST (AEGIS Infantry CV) — Tall Command Staff + Glowing Golden Star Halo!
        9 => {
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
        // ---- 70% Dark Neutral Chassis Armor (Faction-Calibrated!) ----
        Mat::HullDark => match faction {
            FAC_FERRUM  => (0.14, 0.12, 0.11, 0.40, false), // Deep Cast-Iron Soot
            FAC_CHIMERA => (0.09, 0.07, 0.14, 0.72, false), // Deep Void Obsidian Lacquer
            _           => (0.13, 0.16, 0.22, 0.50, false), // Ceramic Gunmetal Slate shadow
        },
        Mat::HullMid => match faction {
            FAC_FERRUM  => (0.28, 0.24, 0.21, 0.52, false), // Heavy Riveted Cast-Iron (#302B28)
            FAC_CHIMERA => (0.19, 0.15, 0.28, 0.84, false), // Obsidian Lacquer Chitin (#1B1624 lifted for iso clarity!)
            _           => (0.25, 0.31, 0.40, 0.66, false), // Ceramic Gunmetal Slate (#2A3342)
        },
        Mat::HullLight => match faction {
            FAC_FERRUM  => (0.43, 0.38, 0.33, 0.64, false), // Weathered Foundry Plate
            FAC_CHIMERA => (0.33, 0.27, 0.44, 0.90, false), // Polished Obsidian Upper Carapace
            _           => (0.43, 0.50, 0.60, 0.78, false), // Matte Titanium-Slate Upper Plate
        },
        Mat::TitaniumBright => match faction {
            FAC_FERRUM  => (0.58, 0.52, 0.45, 0.78, false), // Brushed Industrial Steel Roof
            FAC_CHIMERA => (0.68, 0.65, 0.74, 0.94, false), // Chrome Bone-White Top Crest
            _           => (0.65, 0.73, 0.83, 0.88, false), // Matte Titanium Bright Roof
        },

        // ---- 20% Secondary Structural Trim & Mechanical Detail ----
        Mat::FactionTrim => match faction {
            FAC_FERRUM  => (0.86, 0.56, 0.12, 0.46, false), // Industrial Ochre Hazard Trim
            FAC_CHIMERA => (0.76, 0.72, 0.80, 0.96, false), // Chrome Bone Ribs & Needle Fins
            _           => (0.56, 0.64, 0.74, 0.84, false), // Matte Titanium Stealth Chamfers
        },
        Mat::ArmorTrim => match faction {
            FAC_FERRUM  => (0.15, 0.13, 0.12, 0.66, false),
            FAC_CHIMERA => (0.11, 0.09, 0.17, 0.88, false),
            _           => (0.14, 0.18, 0.24, 0.78, false),
        },
        Mat::WeaponMetal => match faction {
            FAC_FERRUM  => (0.20, 0.18, 0.17, 0.84, false),
            FAC_CHIMERA => (0.16, 0.13, 0.23, 0.94, false),
            _           => (0.19, 0.23, 0.29, 0.90, false),
        },
        Mat::HazardYellow => match faction {
            FAC_FERRUM  => (0.94, 0.62, 0.10, 0.42, false), // Bold Industrial Ochre Hazard Stripes
            FAC_CHIMERA => (0.74, 0.68, 0.78, 0.86, false), // Chrome Bone Striping
            _           => (0.88, 0.68, 0.18, 0.44, false),
        },
        Mat::CamoOlive => match faction {
            FAC_FERRUM  => (0.34, 0.31, 0.24, 0.26, false),
            FAC_CHIMERA => (0.28, 0.22, 0.38, 0.48, false),
            _           => (0.32, 0.42, 0.32, 0.22, false),
        },
        Mat::RubberDark     => (0.10, 0.12, 0.15, 0.16, false),
        Mat::ChromePiston   => (0.80, 0.86, 0.94, 0.98, false),
        Mat::ClothDark => match faction {
            FAC_FERRUM  => (0.15, 0.13, 0.12, 0.16, false),
            FAC_CHIMERA => (0.16, 0.13, 0.25, 0.34, false),
            _           => (0.14, 0.17, 0.23, 0.16, false),
        },
        Mat::TrenchCloth => match faction {
            FAC_FERRUM  => (0.18, 0.15, 0.13, 0.20, false),
            FAC_CHIMERA => (0.24, 0.19, 0.36, 0.46, false),
            _           => (0.12, 0.15, 0.22, 0.22, false),
        },
        Mat::RustOxide => match faction {
            FAC_FERRUM  => (0.58, 0.27, 0.13, 0.38, false),
            FAC_CHIMERA => (0.24, 0.18, 0.32, 0.64, false),
            _           => (0.42, 0.30, 0.24, 0.36, false),
        },
        Mat::CopperMuzzle   => (0.68, 0.40, 0.22, 0.82, false),

        // ---- Crisp Team 0 (Cool Blue) vs Team 1 (Crimson) IFF Markings! ----
        Mat::TeamMain   => if is_blue { (0.12, 0.56, 0.84, 0.70, false) } else { (0.80, 0.16, 0.24, 0.70, false) },
        Mat::TeamBright => if is_blue { (0.30, 0.84, 0.98, 0.78, false) } else { (0.98, 0.34, 0.28, 0.78, false) },

        // ---- 10% High-Saturation Emissive Focal Accents ----
        Mat::FactionGlow => match faction {
            FAC_FERRUM  => (1.00, 0.42, 0.10, 0.0, true), // Furnace Orange (#FF6B1A)
            FAC_CHIMERA => (0.90, 0.10, 0.82, 0.0, true), // Toxic Magenta/Violet (#E619D1)
            _           => (0.00, 0.90, 1.00, 0.0, true), // Electric Cyan (#00E5FF)
        },
        Mat::TeamGlow       => if is_blue { (0.14, 0.88, 1.00, 0.0, true) } else { (1.00, 0.22, 0.28, 0.0, true) },
        Mat::GlowHeadlight  => (1.00, 0.82, 0.42, 0.0, true),
        Mat::GlowOrange     => (1.00, 0.45, 0.12, 0.0, true),
        Mat::GlowGold       => (1.00, 0.78, 0.22, 0.0, true),
        Mat::GlowMagenta    => (0.92, 0.14, 0.82, 0.0, true),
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
fn calc_normal(p: V3, kind: ModelKind, faction: u8, anim: u8, pose: &FramePose) -> V3 {
    let e = 0.0032;
    let d0 = eval_model(V3(p.0 + e, p.1 - e, p.2 - e), kind, faction, anim, pose).d;
    let d1 = eval_model(V3(p.0 - e, p.1 - e, p.2 + e), kind, faction, anim, pose).d;
    let d2 = eval_model(V3(p.0 - e, p.1 + e, p.2 - e), kind, faction, anim, pose).d;
    let d3 = eval_model(V3(p.0 + e, p.1 + e, p.2 + e), kind, faction, anim, pose).d;
    V3(d0 - d1 - d2 + d3, -d0 - d1 + d2 + d3, -d0 + d1 - d2 + d3).norm()
}

#[inline(always)]
fn march_shadow(ro: V3, rd: V3, kind: ModelKind, faction: u8, anim: u8, pose: &FramePose, t_max: f32) -> f32 {
    let mut t = 0.025;
    let mut res = 1.0f32;
    for _ in 0..22 {
        let d = eval_model(ro.add(rd.mul(t)), kind, faction, anim, pose).d;
        if d < 0.004 { return 0.0; }
        res = res.min(7.5 * d / t);
        t += d.clamp(0.018, 0.16);
        if t > t_max { break; }
    }
    res.clamp(0.0, 1.0)
}

#[inline(always)]
fn calc_ao(p: V3, n: V3, kind: ModelKind, faction: u8, anim: u8, pose: &FramePose) -> f32 {
    let mut occ = 0.0f32;
    let mut w = 0.55f32;
    for i in 1..=4 {
        let h = 0.042 * (i as f32);
        let d = eval_model(p.add(n.mul(h)), kind, faction, anim, pose).d;
        occ += (h - d).max(0.0) * w;
        w *= 0.65;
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

/// Generous enclosing bounding sphere `(center_z, radius)` per ModelKind so ZERO barrels,
/// masts, crane booms, quad-legs, or wingtips are ever clipped!
#[inline(always)]
fn model_bounds(kind: ModelKind) -> (f32, f32) {
    match kind {
        ModelKind::MechStriderLegs  => (0.52, 1.30),
        ModelKind::MechStriderTorso => (1.34, 1.72),
        ModelKind::MechQuadLegs     => (0.58, 1.88),
        ModelKind::MechQuadTorso    => (1.36, 1.84),
        ModelKind::MechSpiderLegs   => (0.56, 1.66),
        ModelKind::MechSpiderTorso  => (1.12, 1.76),
        ModelKind::VehIfvHull | ModelKind::LogTruck | ModelKind::ArtMortar => (0.52, 1.56),
        ModelKind::VehIfvTurret | ModelKind::VehHoverTurret | ModelKind::VehFlameTurret => (0.76, 1.46),
        ModelKind::VehApc | ModelKind::VehHoverHull | ModelKind::AaRadarHull | ModelKind::AaSamHull => (0.52, 1.60),
        ModelKind::VehScout => (0.56, 1.48),
        ModelKind::VehMbtHull | ModelKind::VehFlameHull | ModelKind::ArtSphHull => (0.52, 1.76),
        ModelKind::VehMbtTurret => (0.72, 1.74),
        ModelKind::VehTd => (0.56, 2.02),
        ModelKind::VehDrill => (0.48, 1.88),
        ModelKind::LogCrane => (0.82, 2.02),
        ModelKind::CmdMastVeh => (0.72, 1.72),
        ModelKind::VehEw => (0.82, 1.80),
        ModelKind::ArtSphTurret => (0.96, 1.94),
        ModelKind::ArtMlrs => (0.72, 1.74),
        ModelKind::AaRadarTurret | ModelKind::AaSamTurret => (0.86, 1.66),
        ModelKind::AirRecon => (0.56, 1.32),
        ModelKind::AirGunship | ModelKind::AirSead => (0.64, 1.72),
        ModelKind::AirSwarm => (0.64, 1.52),
        ModelKind::InfOverseer => (0.82, 1.54),
        _ => (0.68, 1.42),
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
    let lr = (0.10 + sky * 0.64 + diff * 0.98) * base_l + spec * 0.96 + sodium_rim * rim_r + sky_rim * 0.36 + edge_boost;
    let lg = (0.12 + sky * 0.80 + diff * 1.02) * base_l + spec * 1.00 + sodium_rim * rim_g + sky_rim * 0.88 + edge_boost * 1.04;
    let lb = (0.20 + sky * 1.06 + diff * 1.12) * base_l + spec * 1.12 + sodium_rim * rim_b + sky_rim * 1.16 + edge_boost * 1.14;

    let cr = (((ar * lr).clamp(0.0, 1.0) + bayer).clamp(0.0, 1.0) * 20.0 + 0.5) as i32 as f32 * 0.05;
    let cg = (((ag * lg).clamp(0.0, 1.0) + bayer).clamp(0.0, 1.0) * 20.0 + 0.5) as i32 as f32 * 0.05;
    let cb = (((ab * lb).clamp(0.0, 1.0) + bayer).clamp(0.0, 1.0) * 20.0 + 0.5) as i32 as f32 * 0.05;
    let ri = (cr.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let gi = (cg.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let bi = (cb.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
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
                pixels[idx] = scale_rgb(snap[idx], 76);
            } else if convex_top_bevel && m_c <= 6 {
                pixels[idx] = add_bevel_hi(snap[idx], 38);
            } else if min_ndot < 0.30 {
                pixels[idx] = scale_rgb(snap[idx], 132);
            } else if mat_edge {
                pixels[idx] = scale_rgb(snap[idx], 172);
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

/// Dual-team raymarcher: renders BOTH Team 0 (Blue) & Team 1 (Red) frames of `(kind, faction)`
/// from a SINGLE 3D raymarch/normal/shadow/AO pass — 2x faster cold baking with zero quality loss!
#[allow(clippy::too_many_arguments)]
pub fn bake_iso_frame_pair(
    kind: ModelKind,
    faction: u8,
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
    let (bz, br) = model_bounds(kind);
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
                    for _ in 0..56 {
                        if t > t_max { break; }
                        let pos = ro.add(fwd.mul(t));
                        let res = eval_model(pos, kind, faction, anim, &pose);
                        if res.d < 0.0020 {
                            hit_mat = Some((pos, res.m, t));
                            break;
                        }
                        t += res.d.max(0.0080);
                    }
                }

                let idx = row_off + px;
                if let Some((pos, mat, t_hit)) = hit_mat {
                    if px < min_x { min_x = px; }
                    if px > max_x { max_x = px; }
                    if py < min_y { min_y = py; }
                    if py > max_y { max_y = py; }

                    let n = calc_normal(pos, kind, faction, anim, &pose);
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
                            march_shadow(pos.add(n.mul(0.014)), light_dir, kind, faction, anim, &pose, 2.2)
                        } else {
                            0.0
                        };
                        let ao = calc_ao(pos, n, kind, faction, anim, &pose);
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

                        // Dota 2 Bottom-to-Top Luminance Gradient (boots/tracks dark -> roof/turret bright!)
                        let z_norm = (pos.2 * inv_max_z).clamp(0.0, 1.0);
                        let dota_z_grad = 0.64 + 0.54 * z_norm;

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
                                let s = march_shadow(sro, light_dir, kind, faction, anim, &pose, 3.0);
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
