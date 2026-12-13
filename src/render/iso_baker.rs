// ============================================================================
// NEON ORDER (Rust) — Illustrated 3D-to-Pixel Isometric Unit Sprite Baker
// (Brigador x Akio/Metal Slug x Syd Mead Blade Runner x Dota 2 Readability)
//
// Sculpted heroic-proportion 3D SDF models with:
//   - Aggressive non-boxy silhouettes matching our Tech-Noir concept sheet
//   - Illustrated Pixel-Art Post-Processing (interior ink creases, bevels,
//     brushed steel grit, rust streaks, Dota-2 value gradient & neon bloom)
//   - High-speed baking engine (ZERO visual loss):
//     * Local-space camera/light basis (eliminates per-step `rot_z`!)
//     * Precomputed per-frame animation pose & capsule vectors
//     * Exact Chebyshev bounding-volume pruning (`d_bound < h.d`)
//     * 4-tap Inigo Quilez tetrahedron normals (33% fewer SDF evals)
//     * Ray-vs-bounding-sphere early-out on ground shadow rays
//     * Thread-local scratch buffer reuse + active-bbox post-process passes
//     * Zero per-pixel `powf` / `floorf` / `roundf` libm calls!
// ============================================================================

use std::cell::RefCell;
use std::f32::consts::PI;

pub const SHADOW_FLAG: u32 = 0x8000_0000;
pub const OPAQUE_FLAG: u32 = 0xff00_0000;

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
    // Emissive Materials (id >= 16)
    TeamGlow = 16,
    GlowHeadlight = 17,
    GlowCyan = 18,
    GlowOrange = 19,
    GlowPurple = 20,
    GlowGold = 22,
    GlowMagenta = 23,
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

#[derive(Clone, Copy)]
pub enum ModelKind {
    WalkerLegs,
    WalkerTorso,
    IfvHull,
    IfvTurret,
    SupplyRig,
    Apc,
    ReconDrone,
    InfBreacher,
    InfJetpack,
    InfPhase,
    InfSniper,
    InfJammer,
    InfCommand,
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
        let ang: f32 = if anim % 2 == 0 { 0.4 } else { 1.97 };
        Self { bob, r_swing, l_swing, r_lift, l_lift, drone_c: ang.cos(), drone_s: ang.sin() }
    }
}

#[inline(always)]
fn eval_model(p: V3, kind: ModelKind, anim_frame: u8, pose: &FramePose) -> Hit {
    match kind {
        ModelKind::WalkerLegs => sdf_walker_legs(p, pose),
        ModelKind::WalkerTorso => sdf_walker_torso(p),
        ModelKind::IfvHull => sdf_ifv_hull(p, anim_frame),
        ModelKind::IfvTurret => sdf_ifv_turret(p),
        ModelKind::SupplyRig => sdf_supply_rig(p, anim_frame),
        ModelKind::Apc => sdf_apc(p, anim_frame),
        ModelKind::ReconDrone => sdf_recon_drone(p, anim_frame, pose),
        ModelKind::InfBreacher => sdf_infantry(p, 0, anim_frame),
        ModelKind::InfJetpack => sdf_infantry(p, 1, anim_frame),
        ModelKind::InfPhase => sdf_infantry(p, 2, anim_frame),
        ModelKind::InfSniper => sdf_infantry(p, 3, anim_frame),
        ModelKind::InfJammer => sdf_infantry(p, 4, anim_frame),
        ModelKind::InfCommand => sdf_infantry(p, 5, anim_frame),
    }
}

// ============================================================================
// 1. VANGUARD STRIDER HEAVY MECH WALKER
// ============================================================================

fn sdf_walker_legs(p: V3, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let bob = pose.bob;

    // Armored pelvic gimbal + heavy angled front groin plate + waist ring gear
    h = h.u(sd_wedge(p, V3(0.0, 0.0, 0.80 + bob), V3(0.28, 0.24, 0.12), 0.07, 0.06, 0.03, 0.02), Mat::ArmorTrim);
    h = h.u(sd_cyl_y(p, V3(0.0, 0.0, 0.78 + bob), 0.105, 0.44), Mat::HullDark);
    h = h.u(sd_cyl_y(p, V3(0.0, 0.0, 0.78 + bob), 0.060, 0.50), Mat::ChromePiston);
    h = h.u(sd_cyl_z(p, V3(0.0, 0.0, 0.94 + bob), 0.20, 0.065), Mat::WeaponMetal);
    h = h.u(sd_wedge(p, V3(0.22, 0.0, 0.74 + bob), V3(0.11, 0.15, 0.12), 0.05, 0.02, 0.04, 0.014), Mat::HullLight);
    h = h.u(sd_box(p, V3(0.29, 0.0, 0.76 + bob), V3(0.022, 0.08, 0.04), 0.006), Mat::HazardYellow);

    // Wide-stanced crouched reverse-jointed chicken-walker legs (exact bounding-box pruned!)
    for (side, swing, lift) in [(-1.0f32, pose.r_swing, pose.r_lift), (1.0f32, pose.l_swing, pose.l_lift)] {
        if (p.1 - side * 0.45).abs() - 0.25 >= h.d {
            continue;
        }
        let hip   = V3(0.00, side * 0.41, 0.78 + bob);
        let knee  = V3(0.26 + swing * 0.65, side * 0.47, 0.48 + lift * 0.5);
        let ankle = V3(-0.14 + swing, side * 0.46, 0.18 + lift);
        let foot  = V3(0.04 + swing, side * 0.46, 0.065 + lift);

        h = h.u(sd_wedge(p, hip.add(V3(0.02, side * 0.03, 0.02)), V3(0.17, 0.09, 0.13), 0.04, 0.04, 0.01, 0.015), Mat::HullLight);
        h = h.u(sd_cyl_y(p, hip.add(V3(0.0, side * 0.11, 0.0)), 0.065, 0.025), Mat::ArmorTrim);

        h = h.u(sd_capsule(p, hip, knee, 0.092), Mat::ArmorTrim);
        let thigh_mid = hip.add(knee).mul(0.5).add(V3(0.06, side * 0.035, 0.03));
        h = h.u(sd_wedge(p, thigh_mid, V3(0.15, 0.095, 0.14), 0.05, 0.04, 0.02, 0.016), Mat::HullMid);
        h = h.u(sd_box(p, thigh_mid.add(V3(0.09, side * 0.02, 0.02)), V3(0.045, 0.065, 0.09), 0.008), Mat::TeamMain);
        h = h.u(sd_capsule(p, hip.add(V3(-0.10, 0.0, -0.05)), knee.add(V3(-0.10, 0.0, 0.04)), 0.032), Mat::ChromePiston);

        h = h.u(sd_cyl_y(p, knee, 0.105, 0.105), Mat::ArmorTrim);
        h = h.u(sd_cyl_y(p, knee, 0.055, 0.125), Mat::ChromePiston);
        h = h.u(sd_wedge(p, knee.add(V3(0.10, 0.0, 0.03)), V3(0.065, 0.09, 0.095), 0.03, 0.01, 0.02, 0.012), Mat::TitaniumBright);
        h = h.u(sd_box(p, knee.add(V3(0.14, 0.0, 0.02)), V3(0.020, 0.065, 0.04), 0.005), Mat::HazardYellow);

        h = h.u(sd_capsule(p, knee, ankle, 0.072), Mat::HullMid);
        let shin_mid = knee.add(ankle).mul(0.5);
        h = h.u(sd_wedge(p, shin_mid.add(V3(0.055, side * 0.025, 0.0)), V3(0.085, 0.085, 0.13), 0.03, 0.02, 0.015, 0.012), Mat::HullLight);
        h = h.u(sd_capsule(p, knee.add(V3(-0.085, side * 0.032, -0.03)), ankle.add(V3(-0.075, side * 0.032, 0.05)), 0.025), Mat::ChromePiston);
        h = h.u(sd_capsule(p, knee.add(V3(-0.085, -side * 0.032, -0.03)), ankle.add(V3(-0.075, -side * 0.032, 0.05)), 0.025), Mat::ChromePiston);

        h = h.u(sd_cyl_y(p, ankle, 0.080, 0.095), Mat::ArmorTrim);
        h = h.u(sd_box(p, foot, V3(0.22, 0.145, 0.055), 0.015), Mat::HullDark);
        for toe_s in [-1.0f32, 1.0] {
            let toe_p = foot.add(V3(0.19, toe_s * 0.105, -0.008));
            h = h.u(sd_wedge(p, toe_p, V3(0.13, 0.058, 0.052), 0.06, 0.01, 0.015, 0.008), Mat::HullMid);
            h = h.u(sd_box(p, toe_p.add(V3(0.08, 0.0, -0.022)), V3(0.045, 0.050, 0.022), 0.005), Mat::RustOxide);
        }
        h = h.u(sd_wedge(p, foot.add(V3(-0.20, 0.0, -0.008)), V3(0.12, 0.075, 0.048), 0.01, 0.05, 0.02, 0.008), Mat::HullMid);
    }
    h
}

fn sdf_walker_torso(p: V3) -> Hit {
    let mut h = Hit::far();
    let tz = 1.22;

    // 1. Hunched, aggressively sloped hexagonal forward-canted armored nose cockpit
    h = h.u(sd_wedge(p, V3(0.08, 0.0, tz), V3(0.56, 0.34, 0.25), 0.22, 0.12, 0.10, 0.026), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(0.16, 0.0, tz + 0.15), V3(0.38, 0.27, 0.12), 0.18, 0.06, 0.08, 0.018), Mat::TitaniumBright);
    h = h.sub_d(sd_box(p, V3(0.49, 0.0, tz + 0.04), V3(0.08, 0.20, 0.055), 0.008));
    h = h.u(sd_box(p, V3(0.47, 0.0, tz + 0.04), V3(0.042, 0.19, 0.036), 0.006), Mat::TeamGlow);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_box(p, V3(0.53, s * 0.13, tz - 0.11), V3(0.038, 0.046, 0.036), 0.006), Mat::GlowHeadlight);
    }
    h = h.u(sd_wedge(p, V3(0.28, 0.0, tz - 0.17), V3(0.24, 0.22, 0.07), 0.08, 0.04, 0.04, 0.01), Mat::ArmorTrim);

    // 2. Massive raised angled shoulder pauldrons
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(-0.04, s * 0.48, tz + 0.10), V3(0.42, 0.28, 0.34)) >= h.d {
            continue;
        }
        let sh_c = V3(-0.04, s * 0.45, tz + 0.14);
        h = h.u(sd_wedge(p, sh_c, V3(0.36, 0.22, 0.22), 0.10, 0.10, 0.07, 0.022), Mat::HullLight);
        h = h.u(sd_wedge(p, sh_c.add(V3(0.0, 0.0, 0.16)), V3(0.24, 0.15, 0.06), 0.06, 0.06, 0.04, 0.01), Mat::TitaniumBright);
        h = h.u(sd_box(p, sh_c.add(V3(0.02, s * 0.19, -0.01)), V3(0.24, 0.035, 0.10), 0.008), Mat::TeamMain);
        let haz_stripe = if (fast_floor(p.1 * 18.0 + p.2 * 18.0) & 1) == 0 {
            Mat::HazardYellow
        } else {
            Mat::ArmorTrim
        };
        h = h.u(sd_box(p, sh_c.add(V3(0.23, s * 0.05, 0.04)), V3(0.075, 0.12, 0.065), 0.008), haz_stripe);
        h = h.u(sd_cyl_y(p, V3(-0.04, s * 0.62, tz - 0.06), 0.135, 0.095), Mat::ArmorTrim);
    }

    // 3. Asymmetric Dorsal Gear: Tilted 6-Cell Missile Pod + Exhaust Stack + Antenna
    if box_bound(p, V3(-0.12, -0.10, tz + 0.48), V3(0.32, 0.56, 0.32)) < h.d {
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

    // 4. Rear Fusion Reactor Engine Block
    if box_bound(p, V3(-0.48, 0.0, tz + 0.04), V3(0.24, 0.40, 0.28)) < h.d {
        h = h.u(sd_wedge(p, V3(-0.46, 0.0, tz + 0.04), V3(0.20, 0.34, 0.23), 0.02, 0.08, 0.04, 0.018), Mat::ArmorTrim);
        for gz in [-0.08f32, 0.0, 0.08, 0.16] {
            h = h.u(sd_box(p, V3(-0.62, 0.0, tz + gz), V3(0.032, 0.24, 0.024), 0.005), Mat::HullLight);
        }
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.63, s * 0.14, tz - 0.06), V3(0.026, 0.065, 0.085), 0.006), Mat::GlowOrange);
            h = h.u(sd_capsule(p, V3(-0.46, s * 0.32, tz - 0.12), V3(-0.46, s * 0.32, tz + 0.16), 0.030), Mat::RustOxide);
        }
    }

    // 5. Wide Low-Slung Twin Railgun Forearm Pods
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(0.56, s * 0.67, tz - 0.18), V3(0.76, 0.22, 0.26)) >= h.d {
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
        h = h.u(sd_box(p, gun_c.add(V3(0.54, s * 0.028, 0.0)), V3(0.32, 0.032, 0.026), 0.005), Mat::TeamGlow);
        for rx in [0.34f32, 0.54, 0.74] {
            h = h.u(sd_box(p, gun_c.add(V3(rx, 0.0, 0.0)), V3(0.032, 0.056, 0.098), 0.008), Mat::TitaniumBright);
        }
        h = h.u(sd_box(p, gun_c.add(V3(0.52 + b_len, 0.0, 0.048)), V3(0.075, 0.052, 0.044), 0.008), Mat::CopperMuzzle);
        h = h.u(sd_box(p, gun_c.add(V3(0.52 + b_len, 0.0, -0.048)), V3(0.075, 0.052, 0.044), 0.008), Mat::CopperMuzzle);
    }

    h
}

// ============================================================================
// 2. RAZORBACK 6x6 CYBER-IFV
// ============================================================================

fn sdf_ifv_hull(p: V3, anim: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.22 + if anim % 2 == 1 { 0.008 } else { 0.0 };

    let mut hull = Hit::far();
    hull = hull.u(sd_wedge(p, V3(0.02, 0.0, hz + 0.17), V3(0.94, 0.45, 0.21), 0.30, 0.10, 0.10, 0.026), Mat::HullMid);
    if p.2 < 0.44 && p.1.abs() > 0.22 {
        for ax in [-0.54f32, -0.02, 0.50] {
            for s in [-1.0f32, 1.0] {
                hull = hull.sub_d(sd_cyl_y(p, V3(ax, s * 0.42, 0.18), 0.215, 0.15));
            }
        }
    }
    h = h.u(hull.d, hull.m);

    h = h.u(sd_box(p, V3(0.0, 0.0, hz + 0.02), V3(0.78, 0.30, 0.06), 0.016), Mat::ArmorTrim);
    h = h.u(sd_wedge(p, V3(0.86, 0.0, hz + 0.08), V3(0.12, 0.38, 0.07), 0.06, 0.02, 0.04, 0.012), Mat::ArmorTrim);

    // 2. 6 Large Chunky Armored 6x6 Tires (per-side exact AABB pruned!)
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

    // 3. Roof deck + windshields + headlights
    h = h.u(sd_wedge(p, V3(-0.08, 0.0, hz + 0.37), V3(0.56, 0.34, 0.035), 0.08, 0.04, 0.04, 0.01), Mat::TitaniumBright);
    if box_bound(p, V3(0.74, 0.0, hz + 0.22), V3(0.24, 0.42, 0.16)) < h.d {
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.60, s * 0.15, hz + 0.29), V3(0.095, 0.105, 0.042), 0.008), Mat::ArmorTrim);
            h = h.u(sd_box(p, V3(0.64, s * 0.15, hz + 0.29), V3(0.055, 0.082, 0.024), 0.005), Mat::TeamGlow);
            h = h.u(sd_box(p, V3(0.89, s * 0.31, hz + 0.14), V3(0.048, 0.072, 0.042), 0.008), Mat::GlowHeadlight);
        }
    }

    // 4. 5 Sculpted Reactive ERA Side Armor Bricks + Bold Upper Faction Flank Stripe!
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

    // 5. Rear Doors + Taillights + Beacon Mast
    if box_bound(p, V3(-0.80, 0.0, hz + 0.44), V3(0.18, 0.42, 0.46)) < h.d {
        h = h.u(sd_box(p, V3(-0.88, 0.0, hz + 0.17), V3(0.055, 0.32, 0.155), 0.012), Mat::HullDark);
        h = h.u(sd_box(p, V3(-0.915, 0.0, hz + 0.17), V3(0.022, 0.018, 0.14), 0.004), Mat::ArmorTrim);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.90, s * 0.33, hz + 0.19), V3(0.032, 0.058, 0.056), 0.006), Mat::GlowOrange);
            h = h.u(sd_capsule(p, V3(-0.86, s * 0.26, hz + 0.06), V3(-0.86, s * 0.26, hz + 0.27), 0.018), Mat::ChromePiston);
        }
        h = h.u(sd_capsule(p, V3(-0.68, 0.26, hz + 0.36), V3(-0.68, 0.26, hz + 0.78), 0.018), Mat::ChromePiston);
        h = h.u(sd_box(p, V3(-0.68, 0.26, hz + 0.82), V3(0.045, 0.045, 0.052), 0.008), Mat::TeamGlow);
    }

    h
}

fn sdf_ifv_turret(p: V3) -> Hit {
    let mut h = Hit::far();
    let tz = 0.67;

    h = h.u(sd_wedge(p, V3(-0.08, 0.0, tz), V3(0.42, 0.30, 0.145), 0.14, 0.10, 0.09, 0.020), Mat::HullLight);
    h = h.u(sd_wedge(p, V3(-0.10, 0.0, tz + 0.12), V3(0.26, 0.20, 0.045), 0.06, 0.06, 0.04, 0.010), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.10, 0.0, tz + 0.16), V3(0.18, 0.16, 0.018), 0.006), Mat::TeamBright);

    h = h.u(sd_cyl_z(p, V3(-0.18, -0.09, tz + 0.18), 0.092, 0.032), Mat::ArmorTrim);
    h = h.u(sd_capsule(p, V3(-0.36, -0.18, tz + 0.14), V3(-0.40, -0.20, tz + 0.56), 0.012), Mat::ChromePiston);

    h = h.u(sd_wedge(p, V3(0.28, 0.0, tz + 0.01), V3(0.13, 0.095, 0.088), 0.04, 0.02, 0.02, 0.014), Mat::ArmorTrim);
    h = h.u(sd_cyl_x(p, V3(0.48, 0.0, tz + 0.01), 0.046, 0.16), Mat::HullMid);
    h = h.u(sd_cyl_x(p, V3(0.76, 0.0, tz + 0.01), 0.030, 0.38), Mat::WeaponMetal);
    h = h.u(sd_cyl_x(p, V3(1.13, 0.0, tz + 0.01), 0.044, 0.046), Mat::CopperMuzzle);

    h = h.u(sd_box(p, V3(0.04, -0.35, tz + 0.04), V3(0.22, 0.082, 0.095), 0.012), Mat::HullMid);
    h = h.u(sd_cyl_x(p, V3(0.25, -0.35, tz + 0.075), 0.032, 0.03), Mat::GlowOrange);
    h = h.u(sd_cyl_x(p, V3(0.25, -0.35, tz + 0.005), 0.032, 0.03), Mat::GlowOrange);
    h = h.u(sd_box(p, V3(0.08, 0.19, tz + 0.16), V3(0.08, 0.07, 0.075), 0.01), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(0.155, 0.19, tz + 0.16), V3(0.022, 0.045, 0.042), 0.004), Mat::TeamGlow);

    h
}

// ============================================================================
// 3. MULE 6x6 ARMORED SUPPLY RIG
// ============================================================================

fn sdf_supply_rig(p: V3, anim: u8) -> Hit {
    let mut h = Hit::far();

    h = h.u(sd_box(p, V3(0.0, 0.0, 0.25), V3(0.84, 0.34, 0.08), 0.018), Mat::ArmorTrim);
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_cyl_x(p, V3(0.16, s * 0.34, 0.22), 0.078, 0.15), Mat::RustOxide);
    }

    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(-0.02, s * 0.40, 0.20), V3(0.74, 0.16, 0.23)) < h.d {
            for ax in [-0.54f32, -0.10, 0.50] {
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.385, 0.18), 0.18, 0.084), Mat::RubberDark);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.415, 0.18), 0.095, 0.064), Mat::HullLight);
                h = h.u(sd_cyl_y(p, V3(ax, s * 0.440, 0.18), 0.042, 0.045), Mat::ArmorTrim);
                h = h.u(sd_box(p, V3(ax, s * 0.40, 0.38), V3(0.17, 0.065, 0.024), 0.008), Mat::HullDark);
            }
        }
    }

    if box_bound(p, V3(0.52, 0.0, 0.54), V3(0.42, 0.44, 0.42)) < h.d {
        h = h.u(sd_wedge(p, V3(0.50, 0.0, 0.54), V3(0.32, 0.37, 0.24), 0.12, 0.04, 0.05, 0.022), Mat::HullMid);
        h = h.u(sd_box(p, V3(0.73, 0.0, 0.57), V3(0.048, 0.29, 0.09), 0.008), Mat::TeamGlow);
        h = h.u(sd_box(p, V3(0.77, 0.0, 0.57), V3(0.020, 0.024, 0.10), 0.004), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(0.48, 0.0, 0.77), V3(0.20, 0.28, 0.032), 0.008), Mat::TitaniumBright);
        h = h.u(sd_box(p, V3(0.52, 0.0, 0.82), V3(0.05, 0.18, 0.036), 0.008), if anim % 2 == 0 { Mat::GlowHeadlight } else { Mat::HazardYellow });
        h = h.u(sd_box(p, V3(0.84, 0.0, 0.26), V3(0.065, 0.40, 0.078), 0.01), Mat::HazardYellow);
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(0.82, s * 0.30, 0.40), V3(0.036, 0.060, 0.044), 0.006), Mat::GlowHeadlight);
            h = h.u(sd_cyl_z(p, V3(0.18, s * 0.35, 0.68), 0.034, 0.25), Mat::ChromePiston);
        }
    }

    if box_bound(p, V3(-0.32, 0.0, 0.54), V3(0.58, 0.45, 0.26)) < h.d {
        h = h.u(sd_box(p, V3(-0.30, 0.0, 0.36), V3(0.54, 0.38, 0.05), 0.012), Mat::HullLight);
        let stripe = if (fast_floor((p.0 + p.2 * 0.8) * 14.0) & 1) == 0 { Mat::HazardYellow } else { Mat::RubberDark };
        for s in [-1.0f32, 1.0] {
            h = h.u(sd_box(p, V3(-0.30, s * 0.39, 0.38), V3(0.52, 0.024, 0.056), 0.006), stripe);
            h = h.u(sd_cyl_x(p, V3(-0.08, s * 0.175, 0.56), 0.122, 0.22), if anim % 2 == 0 { Mat::GlowCyan } else { Mat::TeamBright });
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

// ============================================================================
// 3b. STRYKER 8x8 ARMORED PERSONNEL CARRIER
// ============================================================================

fn sdf_apc(p: V3, anim: u8) -> Hit {
    let mut h = Hit::far();
    let hz = 0.20 + if anim % 2 == 1 { 0.008 } else { 0.0 };

    let mut hull = Hit::far();
    hull = hull.u(
        sd_wedge(p, V3(-0.02, 0.0, hz + 0.21), V3(1.02, 0.46, 0.23), 0.34, 0.05, 0.09, 0.024),
        Mat::HullMid,
    );
    if p.2 < 0.40 && p.1.abs() > 0.24 {
        for ax in [-0.70f32, -0.24, 0.22, 0.68] {
            for s in [-1.0f32, 1.0] {
                hull = hull.sub_d(sd_cyl_y(p, V3(ax, s * 0.425, 0.165), 0.192, 0.145));
            }
        }
    }
    h = h.u(hull.d, hull.m);

    h = h.u(sd_box(p, V3(0.0, 0.0, hz + 0.02), V3(0.84, 0.30, 0.06), 0.015), Mat::ArmorTrim);
    h = h.u(sd_wedge(p, V3(0.95, 0.0, hz + 0.07), V3(0.11, 0.40, 0.065), 0.05, 0.02, 0.04, 0.010), Mat::ArmorTrim);

    let hub_mat = if anim % 2 == 0 { Mat::ArmorTrim } else { Mat::ChromePiston };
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

    if box_bound(p, V3(0.76, 0.0, hz + 0.26), V3(0.28, 0.42, 0.18)) < h.d {
        h = h.u(sd_wedge(p, V3(0.67, 0.16, hz + 0.35), V3(0.14, 0.13, 0.065), 0.06, 0.02, 0.02, 0.010), Mat::HullLight);
        h = h.u(sd_box(p, V3(0.75, 0.16, hz + 0.35), V3(0.045, 0.095, 0.028), 0.005), Mat::TeamGlow);
        h = h.u(sd_wedge(p, V3(0.66, -0.15, hz + 0.32), V3(0.17, 0.13, 0.032), 0.05, 0.02, 0.01, 0.006), Mat::ArmorTrim);
        for gx in [0.56f32, 0.63, 0.70, 0.77] {
            h = h.u(sd_box(p, V3(gx, -0.15, hz + 0.34 - (gx - 0.56) * 0.25), V3(0.018, 0.11, 0.018), 0.003), Mat::HullDark);
        }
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
                h = h.u(sd_box(p, V3(vx, s * 0.482, hz + 0.305), V3(0.056, 0.010, 0.014), 0.003), Mat::TeamGlow);
            }
            h = h.u(sd_box(p, V3(-0.78, s * 0.425, hz + 0.33), V3(0.11, 0.042, 0.052), 0.008), Mat::CamoOlive);
        }
    }
    h = h.u(sd_cyl_x(p, V3(0.32, -0.455, hz + 0.31), 0.034, 0.18), Mat::RustOxide);

    if box_bound(p, V3(-0.48, 0.0, hz + 0.50), V3(0.32, 0.28, 0.06)) < h.d {
        for hx in [-0.64f32, -0.32] {
            h = h.u(sd_box(p, V3(hx, 0.0, hz + 0.485), V3(0.135, 0.24, 0.024), 0.008), Mat::ArmorTrim);
            h = h.u(sd_box(p, V3(hx, 0.0, hz + 0.502), V3(0.112, 0.21, 0.016), 0.006), Mat::HullLight);
            h = h.u(sd_box(p, V3(hx + 0.06, 0.0, hz + 0.518), V3(0.018, 0.11, 0.012), 0.003), Mat::ChromePiston);
        }
        h = h.u(sd_box(p, V3(-0.48, 0.0, hz + 0.488), V3(0.024, 0.22, 0.016), 0.004), Mat::TeamBright);
    }

    if box_bound(p, V3(-1.00, 0.0, hz + 0.24), V3(0.12, 0.46, 0.26)) < h.d {
        h = h.u(sd_box(p, V3(-1.00, 0.0, hz + 0.20), V3(0.056, 0.34, 0.195), 0.010), Mat::HullDark);
        h = h.u(sd_box(p, V3(-1.036, 0.0, hz + 0.215), V3(0.026, 0.26, 0.105), 0.007), Mat::HullMid);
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
        h = h.u(sd_box(p, V3(-0.98, 0.0, hz + 0.445), V3(0.040, 0.12, 0.030), 0.005), Mat::GlowHeadlight);
    }

    let rws_x = 0.24f32;
    let rws_y = -0.02f32;
    let rws_z = hz + 0.50;
    if box_bound(p, V3(rws_x + 0.24, rws_y, rws_z + 0.08), V3(0.42, 0.22, 0.14)) < h.d {
        h = h.u(sd_cyl_z(p, V3(rws_x, rws_y, rws_z), 0.135, 0.046), Mat::ArmorTrim);
        h = h.u(sd_wedge(p, V3(rws_x - 0.01, rws_y, rws_z + 0.09), V3(0.145, 0.105, 0.066), 0.04, 0.03, 0.02, 0.012), Mat::HullLight);
        h = h.u(sd_box(p, V3(rws_x - 0.02, rws_y - 0.135, rws_z + 0.088), V3(0.082, 0.050, 0.054), 0.008), Mat::CamoOlive);
        h = h.u(sd_box(p, V3(rws_x + 0.05, rws_y + 0.115, rws_z + 0.095), V3(0.068, 0.045, 0.052), 0.008), Mat::ArmorTrim);
        h = h.u(sd_box(p, V3(rws_x + 0.115, rws_y + 0.115, rws_z + 0.095), V3(0.020, 0.030, 0.028), 0.004), Mat::TeamGlow);
        h = h.u(sd_cyl_x(p, V3(rws_x + 0.19, rws_y, rws_z + 0.095), 0.034, 0.095), Mat::HullMid);
        h = h.u(sd_cyl_x(p, V3(rws_x + 0.36, rws_y, rws_z + 0.095), 0.021, 0.22), Mat::WeaponMetal);
        h = h.u(sd_cyl_x(p, V3(rws_x + 0.58, rws_y, rws_z + 0.095), 0.030, 0.032), Mat::CopperMuzzle);
    }

    if box_bound(p, V3(-0.82, 0.0, hz + 0.68), V3(0.10, 0.38, 0.28)) < h.d {
        h = h.u(sd_capsule(p, V3(-0.80, 0.28, hz + 0.45), V3(-0.84, 0.30, hz + 0.88), 0.015), Mat::ChromePiston);
        h = h.u(sd_box(p, V3(-0.84, 0.30, hz + 0.90), V3(0.036, 0.036, 0.040), 0.006), Mat::TeamGlow);
        h = h.u(sd_capsule(p, V3(-0.80, -0.28, hz + 0.45), V3(-0.84, -0.30, hz + 0.82), 0.013), Mat::ChromePiston);
    }

    h
}

// ============================================================================
// 4. KESTREL VTOL SPINNER RECON DRONE
// ============================================================================

fn sdf_recon_drone(p: V3, anim: u8, pose: &FramePose) -> Hit {
    let mut h = Hit::far();
    let z = 0.58;

    h = h.u(sd_wedge(p, V3(0.06, 0.0, z), V3(0.56, 0.24, 0.15), 0.22, 0.14, 0.08, 0.020), Mat::HullMid);
    h = h.u(sd_wedge(p, V3(-0.02, 0.0, z + 0.12), V3(0.32, 0.16, 0.06), 0.10, 0.08, 0.05, 0.010), Mat::TitaniumBright);
    h = h.u(sd_box(p, V3(-0.06, 0.0, z + 0.17), V3(0.20, 0.10, 0.024), 0.006), Mat::TeamBright);
    h = h.u(sd_box(p, V3(0.46, 0.0, z - 0.01), V3(0.06, 0.12, 0.045), 0.008), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(0.51, 0.0, z - 0.01), V3(0.026, 0.095, 0.026), 0.005), Mat::TeamGlow);
    h = h.u(sd_sphere(p, V3(0.24, 0.0, z - 0.16), 0.125), Mat::ArmorTrim);
    h = h.u(sd_sphere(p, V3(0.33, 0.035, z - 0.16), 0.052), Mat::TeamGlow);
    h = h.u(sd_sphere(p, V3(0.33, -0.045, z - 0.16), 0.036), Mat::GlowHeadlight);

    let jlen = if anim % 2 == 0 { 0.24 } else { 0.18 };
    for s in [-1.0f32, 1.0] {
        let tail = V3(-0.48, s * 0.24, z + 0.10);
        h = h.u(sd_wedge(p, tail, V3(0.18, 0.12, 0.12), 0.08, 0.06, 0.08, 0.008), Mat::HullLight);
        h = h.u(sd_box(p, tail.add(V3(0.0, s * 0.04, 0.09)), V3(0.11, 0.03, 0.03), 0.005), Mat::TeamBright);
        h = h.u(sd_capsule(p, V3(-0.46, s * 0.16, z - 0.04), V3(-0.46 - jlen, s * 0.20, z - 0.16), 0.055), Mat::TeamGlow);
    }

    let r_mat = if anim % 2 == 0 { Mat::TeamGlow } else { Mat::ChromePiston };
    let pl_h = if anim % 2 == 0 { 0.24 } else { 0.17 };
    for s in [-1.0f32, 1.0] {
        if box_bound(p, V3(0.08, s * 0.44, z - 0.08), V3(0.32, 0.34, 0.36)) >= h.d {
            continue;
        }
        let pod = V3(0.08, s * 0.50, z + 0.02);
        h = h.u(sd_box(p, V3(0.08, s * 0.28, z + 0.02), V3(0.14, 0.16, 0.055), 0.012), Mat::ArmorTrim);
        let d_out = sd_cyl_z(p, pod, 0.24, 0.095);
        let d_in = sd_cyl_z(p, pod, 0.165, 0.13);
        h = h.u(d_out.max(-d_in), Mat::TitaniumBright);
        h = h.u(sd_cyl_z(p, pod.add(V3(0.0, 0.0, 0.02)), 0.052, 0.085), Mat::ArmorTrim);
        let lp = p.sub(pod).rot_z(pose.drone_c, pose.drone_s);
        h = h.u(sd_box(lp, V3(0.0, 0.0, 0.0), V3(0.17, 0.026, 0.015), 0.004), r_mat);
        h = h.u(sd_box(lp, V3(0.0, 0.0, 0.0), V3(0.026, 0.17, 0.015), 0.004), r_mat);
        h = h.u(sd_capsule(p, pod.add(V3(0.0, 0.0, -0.07)), pod.add(V3(-0.04, 0.0, -0.07 - pl_h)), 0.095), Mat::TeamGlow);
    }
    h
}

// ============================================================================
// 5. HEROIC ATHLETIC CYBER-OPS INFANTRY
// ============================================================================

fn sdf_infantry(p: V3, kind_idx: u8, anim: u8) -> Hit {
    let mut h = Hit::far();

    let (stride, bob, fire_kick, jet_boost) = match anim {
        0 => (0.06f32, 0.0f32, 0.0f32, false),
        1 => (0.19, 0.03, 0.0, false),
        2 => (0.02, 0.0, 0.0, false),
        3 => (-0.17, 0.03, 0.0, false),
        4 => (-0.02, -0.02, 0.0, false),
        _ => (0.08, if kind_idx == 1 { 0.16 } else { 0.0 }, 0.06, kind_idx == 1),
    };

    let (armor_mat, visor_mat, has_coat) = match kind_idx {
        0 => (Mat::HullMid, Mat::TeamGlow, false),
        1 => (Mat::HullMid, Mat::TeamGlow, true),
        2 => (Mat::TrenchCloth, Mat::TeamGlow, true),
        3 => (Mat::CamoOlive, Mat::GlowMagenta, false),
        4 => (Mat::HullDark, Mat::GlowMagenta, false),
        _ => (Mat::TrenchCloth, Mat::GlowGold, true),
    };

    let lift_z = if jet_boost { 0.12 } else { 0.0 };
    let l_foot = V3(stride, 0.105, 0.055 + lift_z);
    let r_foot = V3(-stride * 0.85, -0.105, 0.055 + lift_z * 0.8);
    let l_knee = V3(stride * 0.55 + 0.05, 0.11, 0.34 + bob * 0.5 + lift_z * 0.5);
    let r_knee = V3(-stride * 0.45 + 0.04, -0.11, 0.34 + bob * 0.5 + lift_z * 0.4);
    let l_hip  = V3(0.0, 0.095, 0.60 + bob);
    let r_hip  = V3(0.0, -0.095, 0.60 + bob);

    h = h.u(sd_capsule(p, l_hip, l_knee, 0.068), Mat::ClothDark);
    h = h.u(sd_capsule(p, r_hip, r_knee, 0.068), Mat::ClothDark);
    h = h.u(sd_capsule(p, l_knee, l_foot, 0.058), Mat::HullDark);
    h = h.u(sd_capsule(p, r_knee, r_foot, 0.058), Mat::HullDark);
    h = h.u(sd_box(p, l_knee.add(V3(0.046, 0.0, 0.01)), V3(0.030, 0.042, 0.048), 0.01), Mat::HullLight);
    h = h.u(sd_box(p, r_knee.add(V3(0.046, 0.0, 0.01)), V3(0.030, 0.042, 0.048), 0.01), Mat::HullLight);
    h = h.u(sd_box(p, l_foot.add(V3(0.045, 0.0, -0.012)), V3(0.088, 0.050, 0.042), 0.012), Mat::RubberDark);
    h = h.u(sd_box(p, r_foot.add(V3(0.045, 0.0, -0.012)), V3(0.088, 0.050, 0.042), 0.012), Mat::RubberDark);

    let tz = 0.85 + bob;
    h = h.u(sd_box(p, V3(0.0, 0.0, tz - 0.21), V3(0.115, 0.145, 0.042), 0.012), Mat::ArmorTrim);
    h = h.u(sd_box(p, V3(0.115, 0.0, tz - 0.21), V3(0.022, 0.048, 0.032), 0.005), Mat::ChromePiston);

    if has_coat {
        let coat_z = tz - 0.36;
        let coat_outer = sd_wedge(p, V3(-0.07, 0.0, coat_z), V3(0.19, 0.24, 0.29), -0.04, -0.10, -0.06, 0.018);
        let front_cut = sd_box(p, V3(0.14, 0.0, coat_z - 0.02), V3(0.16, 0.105, 0.34), 0.01);
        h = h.u(coat_outer.max(-front_cut), Mat::TrenchCloth);
    }

    h = h.u(sd_wedge(p, V3(0.0, 0.0, tz), V3(0.135, 0.185, 0.21), -0.03, -0.02, -0.04, 0.028), armor_mat);
    h = h.u(sd_wedge(p, V3(0.095, 0.0, tz + 0.05), V3(0.065, 0.15, 0.13), 0.02, 0.01, 0.02, 0.016), if kind_idx == 3 { Mat::CamoOlive } else { Mat::TitaniumBright });
    if matches!(kind_idx, 0 | 1 | 2) {
        h = h.u(sd_box(p, V3(0.148, 0.0, tz + 0.06), V3(0.016, 0.058, 0.032), 0.004), Mat::TeamGlow);
    }
    h = h.u(sd_cyl_z(p, V3(0.01, 0.0, tz + 0.22), 0.095, 0.032), Mat::ArmorTrim);

    let pauldron_mat = match kind_idx {
        5 => Mat::GlowGold,
        3 => Mat::CamoOlive,
        _ => Mat::TeamMain,
    };
    for s in [-1.0f32, 1.0] {
        h = h.u(sd_wedge(p, V3(0.0, s * 0.225, tz + 0.145), V3(0.105, 0.080, 0.088), 0.02, 0.02, 0.02, 0.026), pauldron_mat);
        h = h.u(sd_box(p, V3(0.0, s * 0.260, tz + 0.165), V3(0.072, 0.024, 0.038), 0.008), Mat::TeamBright);
    }

    let head = V3(0.03, 0.0, tz + 0.34);
    h = h.u(sd_sphere(p, head, 0.118), if kind_idx == 2 || kind_idx == 3 { armor_mat } else { Mat::HullLight });
    h = h.u(sd_wedge(p, head.add(V3(0.01, 0.0, 0.065)), V3(0.125, 0.105, 0.048), 0.03, 0.02, 0.02, 0.018), if kind_idx == 3 { Mat::CamoOlive } else { Mat::TitaniumBright });
    h = h.u(sd_box(p, head.add(V3(0.07, 0.0, -0.058)), V3(0.060, 0.078, 0.038), 0.010), Mat::ArmorTrim);
    h = h.u(sd_box(p, head.add(V3(0.102, 0.0, 0.012)), V3(0.038, 0.095, 0.038), 0.008), visor_mat);

    match kind_idx {
        0 => {
            h = h.u(sd_box(p, V3(-0.15, 0.0, tz + 0.03), V3(0.075, 0.125, 0.15), 0.016), Mat::ArmorTrim);
            h = h.u(sd_capsule(p, V3(-0.19, -0.14, tz - 0.16), V3(-0.19, 0.18, tz + 0.36), 0.052), Mat::CamoOlive);
            h = h.u(sd_sphere(p, V3(-0.19, 0.18, tz + 0.36), 0.064), Mat::HazardYellow);
            let sh = V3(0.24, -0.24, tz - 0.02);
            h = h.u(sd_wedge(p, sh, V3(0.055, 0.175, 0.34), 0.015, 0.015, 0.035, 0.014), Mat::TitaniumBright);
            h = h.u(sd_box(p, sh.add(V3(0.048, 0.0, 0.11)), V3(0.022, 0.12, 0.046), 0.005), Mat::TeamGlow);
            h = h.u(sd_box(p, sh.add(V3(0.046, 0.0, -0.08)), V3(0.020, 0.13, 0.065), 0.005), Mat::TeamMain);
            h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.06), V3(0.25 - fire_kick, 0.12, tz + 0.00), 0.045), armor_mat);
            h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.05), V3(0.19, -0.22, tz - 0.01), 0.044), armor_mat);
            h = h.u(sd_box(p, V3(0.35 - fire_kick, 0.11, tz + 0.025), V3(0.25, 0.038, 0.054), 0.008), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(p, V3(0.58 - fire_kick, 0.11, tz + 0.035), 0.024, 0.08), Mat::CopperMuzzle);
            h = h.u(sd_box(p, V3(0.42 - fire_kick, 0.11, tz + 0.042), V3(0.07, 0.016, 0.016), 0.004), Mat::TeamGlow);
        }
        1 => {
            h = h.u(sd_wedge(p, V3(-0.17, 0.0, tz + 0.06), V3(0.09, 0.15, 0.19), 0.02, 0.03, 0.02, 0.016), Mat::TitaniumBright);
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_wedge(p, V3(-0.21, s * 0.26, tz + 0.12), V3(0.09, 0.15, 0.12), 0.03, 0.03, 0.04, 0.014), Mat::HullLight);
                h = h.u(sd_box(p, V3(-0.21, s * 0.30, tz + 0.22), V3(0.08, 0.13, 0.026), 0.006), Mat::TeamBright);
                h = h.u(sd_cyl_z(p, V3(-0.21, s * 0.23, tz - 0.03), 0.058, 0.055), Mat::ChromePiston);
                let plume_h = if jet_boost { 0.34 } else { 0.20 };
                let p_mat = if jet_boost { Mat::GlowOrange } else { Mat::TeamGlow };
                h = h.u(sd_capsule(p, V3(-0.21, s * 0.23, tz - 0.06), V3(-0.28, s * 0.27, tz - 0.08 - plume_h), 0.052), p_mat);
            }
            let rp = p.sub(V3(0.30 - fire_kick, 0.02, tz + 0.01)).rot_z(0.95, 0.31);
            h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.22 - fire_kick, 0.12, tz - 0.01), 0.044), armor_mat);
            h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.04), V3(0.32 - fire_kick, -0.04, tz + 0.00), 0.042), armor_mat);
            h = h.u(sd_box(rp, V3(0.05, 0.0, 0.0), V3(0.28, 0.032, 0.048), 0.007), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(rp, V3(0.36, 0.0, 0.01), 0.018, 0.10), Mat::ChromePiston);
            h = h.u(sd_box(rp, V3(0.08, 0.0, 0.058), V3(0.07, 0.022, 0.022), 0.004), Mat::ArmorTrim);
            h = h.u(sd_box(rp, V3(0.14, 0.0, 0.012), V3(0.08, 0.018, 0.014), 0.003), Mat::TeamGlow);
        }
        2 => {
            h = h.u(sd_box(p, V3(-0.14, 0.0, tz + 0.04), V3(0.060, 0.105, 0.18), 0.014), Mat::ArmorTrim);
            for k in 0..4 {
                let zp = tz - 0.09 + (k as f32) * 0.082;
                h = h.u(sd_box(p, V3(-0.185, 0.0, zp), V3(0.042, 0.075, 0.022), 0.005), Mat::TeamGlow);
            }
            h = h.u(sd_wedge(p, head.add(V3(-0.04, 0.0, 0.02)), V3(0.145, 0.145, 0.135), 0.04, 0.04, 0.04, 0.018), Mat::TrenchCloth);
            for s in [-1.0f32, 1.0] {
                h = h.u(sd_capsule(p, V3(0.03, s * 0.21, tz + 0.05), V3(0.24, s * 0.20, tz + 0.01), 0.042), Mat::TrenchCloth);
                h = h.u(sd_box(p, V3(0.36, s * 0.20, tz + 0.015), V3(0.165, 0.030, 0.044), 0.006), Mat::WeaponMetal);
                h = h.u(sd_box(p, V3(0.42, s * 0.20, tz + 0.035), V3(0.095, 0.018, 0.016), 0.004), Mat::TeamGlow);
            }
        }
        3 => {
            h = h.u(sd_wedge(p, V3(-0.06, 0.0, tz - 0.16), V3(0.18, 0.23, 0.34), -0.02, -0.08, -0.05, 0.024), Mat::CamoOlive);
            h = h.u(sd_wedge(p, head.add(V3(-0.03, 0.0, 0.02)), V3(0.145, 0.145, 0.13), 0.04, 0.04, 0.04, 0.02), Mat::CamoOlive);
            h = h.u(sd_capsule(p, V3(0.02, 0.20, tz + 0.05), V3(0.23 - fire_kick, 0.10, tz + 0.01), 0.042), Mat::CamoOlive);
            h = h.u(sd_capsule(p, V3(0.02, -0.20, tz + 0.04), V3(0.38 - fire_kick, 0.03, tz + 0.01), 0.040), Mat::CamoOlive);
            h = h.u(sd_box(p, V3(0.46 - fire_kick, 0.05, tz + 0.02), V3(0.46, 0.034, 0.048), 0.007), Mat::WeaponMetal);
            h = h.u(sd_cyl_x(p, V3(0.96 - fire_kick, 0.05, tz + 0.025), 0.022, 0.14), Mat::ChromePiston);
            h = h.u(sd_cyl_x(p, V3(0.34 - fire_kick, 0.05, tz + 0.095), 0.030, 0.12), Mat::ArmorTrim);
            h = h.u(sd_sphere(p, V3(0.47 - fire_kick, 0.05, tz + 0.095), 0.030), Mat::GlowMagenta);
            h = h.u(sd_box(p, V3(0.54 - fire_kick, 0.05, tz + 0.03), V3(0.14, 0.014, 0.014), 0.003), Mat::GlowPurple);
        }
        4 => {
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
        _ => {
            h = h.u(sd_box(p, V3(-0.16, 0.0, tz + 0.05), V3(0.105, 0.155, 0.19), 0.016), Mat::HullMid);
            h = h.u(sd_box(p, V3(-0.26, 0.0, tz + 0.06), V3(0.024, 0.10, 0.08), 0.005), Mat::GlowGold);
            h = h.u(sd_capsule(p, V3(-0.18, 0.11, tz + 0.20), V3(-0.18, 0.11, tz + 0.68), 0.022), Mat::ChromePiston);
            let ro = sd_cyl_z(p, V3(-0.18, 0.11, tz + 0.68), 0.115, 0.020);
            let ri = sd_cyl_z(p, V3(-0.18, 0.11, tz + 0.68), 0.074, 0.042);
            h = h.u(ro.max(-ri), Mat::GlowGold);
            h = h.u(sd_sphere(p, V3(-0.18, 0.11, tz + 0.68), 0.046), Mat::GlowGold);
            h = h.u(sd_capsule(p, V3(0.02, -0.21, tz + 0.05), V3(0.22, -0.14, tz + 0.08), 0.042), armor_mat);
            h = h.u(sd_box(p, V3(0.26, -0.13, tz + 0.13), V3(0.045, 0.075, 0.052), 0.006), Mat::TeamGlow);
            h = h.u(sd_capsule(p, V3(0.02, 0.21, tz + 0.05), V3(0.22 - fire_kick, 0.10, tz + 0.02), 0.042), armor_mat);
            h = h.u(sd_box(p, V3(0.32 - fire_kick, 0.08, tz + 0.025), V3(0.20, 0.034, 0.048), 0.007), Mat::WeaponMetal);
        }
    }

    if anim == 5 && kind_idx != 1 {
        let fx = if kind_idx == 3 { 1.08 } else { 0.65 };
        h = h.u(sd_sphere(p, V3(fx, 0.07, tz + 0.025), 0.072), Mat::GlowOrange);
    }

    h
}

// ============================================================================
// Material System, Raymarching & Illustrated Pixel-Art Ink/Bevel Post-Process
// ============================================================================

#[inline(always)]
fn material_rgb(m: Mat, team: u8) -> (f32, f32, f32, f32, bool) {
    let is_blue = team == 0;
    match m {
        Mat::HullDark       => (0.17, 0.21, 0.27, 0.48, false),
        Mat::HullMid        => (0.34, 0.41, 0.49, 0.64, false),
        Mat::HullLight      => (0.52, 0.60, 0.70, 0.78, false),
        Mat::TitaniumBright => (0.67, 0.76, 0.85, 0.90, false),
        Mat::TeamMain       => if is_blue { (0.14, 0.60, 0.74, 0.68, false) } else { (0.76, 0.18, 0.38, 0.68, false) },
        Mat::TeamBright     => if is_blue { (0.30, 0.92, 0.96, 0.76, false) } else { (0.98, 0.34, 0.60, 0.76, false) },
        Mat::WeaponMetal    => (0.20, 0.24, 0.30, 0.92, false),
        Mat::HazardYellow   => (0.95, 0.70, 0.18, 0.42, false),
        Mat::CamoOlive      => (0.35, 0.45, 0.31, 0.22, false),
        Mat::RubberDark     => (0.11, 0.13, 0.16, 0.16, false),
        Mat::ArmorTrim      => (0.13, 0.16, 0.22, 0.80, false),
        Mat::ChromePiston   => (0.80, 0.88, 0.96, 0.98, false),
        Mat::ClothDark      => (0.14, 0.17, 0.23, 0.14, false),
        Mat::TrenchCloth    => (0.12, 0.15, 0.21, 0.20, false),
        Mat::RustOxide      => (0.56, 0.30, 0.17, 0.36, false),
        Mat::CopperMuzzle   => (0.68, 0.40, 0.22, 0.82, false),
        Mat::TeamGlow       => if is_blue { (0.14, 0.97, 0.99, 0.0, true) } else { (1.00, 0.22, 0.58, 0.0, true) },
        Mat::GlowHeadlight  => (1.00, 0.80, 0.38, 0.0, true),
        Mat::GlowCyan       => (0.16, 0.95, 0.98, 0.0, true),
        Mat::GlowOrange     => (0.99, 0.52, 0.14, 0.0, true),
        Mat::GlowPurple     => (0.78, 0.36, 1.00, 0.0, true),
        Mat::GlowGold       => (1.00, 0.78, 0.24, 0.0, true),
        Mat::GlowMagenta    => (0.99, 0.26, 0.66, 0.0, true),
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
fn calc_normal(p: V3, kind: ModelKind, anim: u8, pose: &FramePose) -> V3 {
    let e = 0.0032;
    let d0 = eval_model(V3(p.0 + e, p.1 - e, p.2 - e), kind, anim, pose).d;
    let d1 = eval_model(V3(p.0 - e, p.1 - e, p.2 + e), kind, anim, pose).d;
    let d2 = eval_model(V3(p.0 - e, p.1 + e, p.2 - e), kind, anim, pose).d;
    let d3 = eval_model(V3(p.0 + e, p.1 + e, p.2 + e), kind, anim, pose).d;
    V3(d0 - d1 - d2 + d3, -d0 - d1 + d2 + d3, -d0 + d1 - d2 + d3).norm()
}

#[inline(always)]
fn march_shadow(ro: V3, rd: V3, kind: ModelKind, anim: u8, pose: &FramePose, t_max: f32) -> f32 {
    let mut t = 0.025;
    let mut res = 1.0f32;
    for _ in 0..22 {
        let d = eval_model(ro.add(rd.mul(t)), kind, anim, pose).d;
        if d < 0.004 { return 0.0; }
        res = res.min(7.5 * d / t);
        t += d.clamp(0.018, 0.16);
        if t > t_max { break; }
    }
    res.clamp(0.0, 1.0)
}

#[inline(always)]
fn calc_ao(p: V3, n: V3, kind: ModelKind, anim: u8, pose: &FramePose) -> f32 {
    let mut occ = 0.0f32;
    let mut w = 0.55f32;
    for i in 1..=4 {
        let h = 0.042 * (i as f32);
        let d = eval_model(p.add(n.mul(h)), kind, anim, pose).d;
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

#[inline(always)]
fn model_bounds(kind: ModelKind) -> (f32, f32) {
    match kind {
        ModelKind::WalkerLegs => (0.52, 1.26),
        ModelKind::WalkerTorso => (1.35, 1.62),
        ModelKind::IfvHull | ModelKind::SupplyRig => (0.45, 1.48),
        ModelKind::IfvTurret => (0.82, 1.32),
        ModelKind::Apc => (0.45, 1.54),
        ModelKind::ReconDrone => (0.50, 1.20),
        _ => (0.68, 1.32),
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
    emissive_mask: Vec<u32>,
    depth_buf: Vec<f32>,
    norm_buf: Vec<V3>,
    mat_buf: Vec<u8>,
    snap: Vec<u32>,
}

impl BakeScratch {
    fn new() -> Self {
        Self {
            emissive_mask: Vec::new(),
            depth_buf: Vec::new(),
            norm_buf: Vec::new(),
            mat_buf: Vec::new(),
            snap: Vec::new(),
        }
    }

    fn prepare(&mut self, n: usize) {
        self.emissive_mask.clear();
        self.emissive_mask.resize(n, 0);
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

/// Render ONE crisp 2:1 isometric illustrated pixel-art sprite frame of a 3D unit at `yaw_rad`
/// with 3D Depth/Normal Interior Ink Crease Lines + Chipped-Steel Convex Edge Catchlights!
pub fn bake_iso_frame(
    kind: ModelKind,
    team: u8,
    yaw_rad: f32,
    anim: u8,
    w: usize,
    h: usize,
    world_span: f32,
    anchor_y_frac: f32,
    cast_ground_shadow: bool,
) -> BakedFrame {
    let n_px = w * h;
    let mut pixels = vec![0u32; n_px];

    let c_yaw = yaw_rad.cos();
    let s_yaw = yaw_rad.sin();
    let pose = FramePose::new(anim);

    // Orthonormal 2:1 isometric basis (pitch = 30 deg), pre-rotated into model-local space ONCE!
    // Eliminates `rot_z` from ALL raymarch, normal, shadow & AO evaluations!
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

    let cam_dist = 4.4f32;
    let (bz, br) = model_bounds(kind);
    let b_center = V3(0.0, 0.0, bz);
    let br_sq = br * br;
    let inv_max_z = 1.0 / match kind {
        ModelKind::WalkerLegs | ModelKind::WalkerTorso => 1.70,
        ModelKind::IfvHull | ModelKind::IfvTurret | ModelKind::SupplyRig | ModelKind::Apc => 0.95,
        ModelKind::ReconDrone => 0.85,
        _ => 1.32,
    };
    let inv_fwd_z = if fwd.2.abs() > 1e-5 { -1.0 / fwd.2 } else { 0.0 };

    BAKE_SCRATCH.with(|cell| {
        let mut sc = cell.borrow_mut();
        sc.prepare(n_px);
        let BakeScratch {
            emissive_mask,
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
                    let t_max = (-b_dot + s_disc).min(8.5);
                    for _ in 0..56 {
                        if t > t_max { break; }
                        let pos = ro.add(fwd.mul(t));
                        let res = eval_model(pos, kind, anim, &pose);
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

                    let n = calc_normal(pos, kind, anim, &pose);
                    depth_buf[idx] = t_hit;
                    norm_buf[idx] = n;
                    mat_buf[idx] = mat as u8;

                    let (mr, mg, mb, spec_k, is_emit) = material_rgb(mat, team);
                    let (r, g, b) = if is_emit {
                        emissive_mask[idx] = ((mr * 255.0) as u32) << 16
                            | ((mg * 255.0) as u32) << 8
                            | ((mb * 255.0) as u32);
                        (mr, mg, mb)
                    } else {
                        let ndl = n.dot(light_dir).max(0.0);
                        let sh = if ndl > 0.04 {
                            march_shadow(pos.add(n.mul(0.014)), light_dir, kind, anim, &pose, 2.2)
                        } else {
                            0.0
                        };
                        let ao = calc_ao(pos, n, kind, anim, &pose);
                        let ndh = n.dot(half_vec).max(0.0);
                        // Exact integer exponentiation chains for `ndh^20` and `ndh^46` (ZERO `powf` calls!)
                        let x2 = ndh * ndh;
                        let x4 = x2 * x2;
                        let x8 = x4 * x4;
                        let x16 = x8 * x8;
                        let p20 = x16 * x4;
                        let p46 = x16 * x16 * x8 * x4 * x2;
                        let spec = (p20 * 0.65 + p46 * 0.90) * spec_k * (0.35 + 0.65 * sh);

                        // Fast `f^2.25` (virtually identical to `f^2.2`, ZERO `powf` calls!)
                        let f = (1.0 - n.dot(view_dir).max(0.0)).max(0.0);
                        let fresnel = f * f * f.sqrt().sqrt();
                        let sodium_rim = fresnel * n.dot(rim_dir).max(0.0) * 0.46;
                        let sky_rim = fresnel * n.2.max(0.0) * 0.36;
                        let sky = (0.5 + 0.5 * n.2) * 0.36;
                        let diff = ndl * (0.26 + 0.74 * sh) * 1.05;

                        let lp = pos; // already in local space!
                        let z_norm = (lp.2 * inv_max_z).clamp(0.0, 1.0);
                        let dota_z_grad = 0.68 + 0.48 * z_norm;

                        let grit = surf_noise3(V3(lp.0 * 15.0, lp.1 * 15.0, lp.2 * 15.0));
                        let streak = surf_noise3(V3(lp.0 * 12.0, lp.1 * 12.0, lp.2 * 3.0));
                        let chip_n = surf_noise3(V3(lp.0 * 24.0 + 4.1, lp.1 * 24.0 - 2.3, lp.2 * 24.0));

                        let fx = lp.0 * 6.5 - fast_floor(lp.0 * 6.5) as f32;
                        let fy = lp.1 * 6.5 - fast_floor(lp.1 * 6.5) as f32;
                        let fz = lp.2 * 6.5 - fast_floor(lp.2 * 6.5) as f32;
                        let gx = (fx - 0.5).abs();
                        let gy = (fy - 0.5).abs();
                        let gz = (fz - 0.5).abs();
                        let is_armor = matches!(
                            mat,
                            Mat::HullMid | Mat::HullLight | Mat::TitaniumBright | Mat::TeamMain | Mat::TeamBright | Mat::RustOxide
                        );
                        let on_panel = gx > 0.458 || gy > 0.458 || (n.2.abs() < 0.58 && gz > 0.468);
                        let on_rivet = gx > 0.34 && gx < 0.40 && gy > 0.34 && gy < 0.40;
                        let seam = if is_armor && on_panel {
                            0.68
                        } else if is_armor && on_rivet {
                            1.20
                        } else {
                            0.90 + grit * 0.20
                        };

                        let edge_boost = if is_armor && ao > 0.82 && n.2 > 0.22 && (gx > 0.39 || gy > 0.39) && chip_n > 0.54 {
                            0.20
                        } else {
                            0.0
                        };

                        let mut ar = mr;
                        let mut ag = mg;
                        let mut ab = mb;
                        if is_armor && streak < 0.28 && ao < 0.86 {
                            let w_rust = (0.28 - streak) * 1.55;
                            ar = ar * (1.0 - w_rust) + 0.48 * w_rust;
                            ag = ag * (1.0 - w_rust) + 0.24 * w_rust;
                            ab = ab * (1.0 - w_rust) + 0.12 * w_rust;
                        }
                        if z_norm < 0.20 && !matches!(mat, Mat::ChromePiston) {
                            let mud = (1.0 - z_norm * 5.0) * 0.35;
                            ar = ar * (1.0 - mud) + 0.13 * mud;
                            ag = ag * (1.0 - mud) + 0.12 * mud;
                            ab = ab * (1.0 - mud) + 0.13 * mud;
                        }

                        let base_l = ao * seam * dota_z_grad;
                        let lr = (0.09 + sky * 0.62 + diff * 0.96) * base_l + spec * 0.95 + sodium_rim * 1.25 + sky_rim * 0.36 + edge_boost;
                        let lg = (0.12 + sky * 0.80 + diff * 1.01) * base_l + spec * 1.00 + sodium_rim * 0.64 + sky_rim * 0.90 + edge_boost * 1.05;
                        let lb = (0.20 + sky * 1.08 + diff * 1.12) * base_l + spec * 1.12 + sodium_rim * 0.24 + sky_rim * 1.18 + edge_boost * 1.15;

                        let bayer = BAYER4_OFF[bayer_row + (px & 3)];
                        let cr = (((ar * lr).clamp(0.0, 1.0) + bayer).clamp(0.0, 1.0) * 20.0 + 0.5) as i32 as f32 * 0.05;
                        let cg = (((ag * lg).clamp(0.0, 1.0) + bayer).clamp(0.0, 1.0) * 20.0 + 0.5) as i32 as f32 * 0.05;
                        let cb = (((ab * lb).clamp(0.0, 1.0) + bayer).clamp(0.0, 1.0) * 20.0 + 0.5) as i32 as f32 * 0.05;
                        (cr.clamp(0.0, 1.0), cg.clamp(0.0, 1.0), cb.clamp(0.0, 1.0))
                    };

                    let ri = (r * 255.0 + 0.5) as u32;
                    let gi = (g * 255.0 + 0.5) as u32;
                    let bi = (b * 255.0 + 0.5) as u32;
                    pixels[idx] = OPAQUE_FLAG | (ri << 16) | (gi << 8) | bi;
                } else if cast_ground_shadow && inv_fwd_z != 0.0 {
                    let tz = ro.2 * inv_fwd_z;
                    if tz > 0.0 {
                        let gp = ro.add(fwd.mul(tz));
                        if gp.0 * gp.0 + gp.1 * gp.1 < 3.2 {
                            // Ray-vs-bounding-sphere early-out before 22-step shadow march!
                            let sro = V3(gp.0, gp.1, gp.2 + 0.02);
                            let soc = sro.sub(b_center);
                            let sb = soc.dot(light_dir);
                            let sc_v = soc.dot(soc) - br_sq;
                            let sdisc = sb * sb - sc_v;
                            if sdisc >= 0.0 && (-sb + sdisc.sqrt()) > 0.025 {
                                let s = march_shadow(sro, light_dir, kind, anim, &pose, 2.8);
                                if s < 0.45 {
                                    pixels[idx] = SHADOW_FLAG;
                                }
                            }
                        }
                    }
                }
            }
        }

        if min_x > max_x || min_y > max_y {
            return;
        }

        // ---- PASS A: Illustrated Pixel-Art Interior Ink Crease Lines + Convex Steel Bevel Catchlights! ----
        let py0 = min_y.max(1);
        let py1 = max_y.min(h - 2);
        let px0 = min_x.max(1);
        let px1 = max_x.min(w - 2);

        snap.copy_from_slice(&pixels);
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
                    if m_c != mat_buf[ni] && mat_buf[ni] < 16 {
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

        snap.copy_from_slice(&pixels);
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
    });

    BakedFrame { w, h, anchor_x, anchor_y, pixels }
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
