// ============================================================================
// NEON ORDER — Procedural Directional Muzzle Flash Sprite Bank & Weapon VFX
//
// Pre-bakes 7 distinct multi-frame, multi-variant directional muzzle flash
// sprite families (oriented along +X with origin at barrel tip `(anchor_x, cy)`)
// + fast rotated additive/alpha blitting & archetype-accurate animated
// projectiles (tracers, autocannon slugs, railgun Mach-ring lances, smoking
// missiles, parabolic artillery shells, rolling flamers, bio-sonic orbs!).
//
// 100% deterministic pure Rust — full Native Desktop & Browser WASM parity!
// ============================================================================

use std::sync::OnceLock;

use crate::engine::types::*;

/// Weapon visual archetype driving both muzzle flash sprite family & projectile look.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum WeaponVfxKind {
    BallisticSmall = 0,   // Rifles, shotguns, autorifles, flechette (compact crisp star + tongue)
    Autocannon = 1,       // IFV twin-40, BMPT twin-30, rotary HMG, AA flak (muzzle-brake side vents!)
    HeavyCannon = 2,      // 125mm MBT, 155/203mm SPH, conventional TD (massive shock blast + cordite smoke)
    RailgunPlasma = 3,    // Railguns, rail-snipers, plasma lances, EMP (Mach shock-rings + neon arc!)
    RocketBackblast = 4,  // ATGMs, MANPADS, SAMs, MLRS, TOS-1, pod missiles (ignition flare + rear backblast!)
    Flamer = 5,           // Flamethrowers, Kiln flame tanks, Solaris plasma-eng (rolling flame jet!)
    BioSonic = 6,         // Chimera neuro-toxin, psy-staff, sonic pods (pulsing caustic/sonic ripples!)
}

/// Active directional muzzle flash animated right on a weapon barrel tip!
#[derive(Clone, Copy)]
pub struct ActiveMuzzleFlash {
    pub wx: f32,
    pub wy: f32,
    pub wz: f32,
    /// Unit world direction vector `(dx, dy)` along the barrel!
    pub dir_x: f32,
    pub dir_y: f32,
    pub kind: WeaponVfxKind,
    /// Primary tint (`0x00RRGGBB`) matched to weapon family & faction!
    pub tint_rgb: u32,
    /// Visual scale multiplier matched to gun caliber (`0.55` rifle .. `2.1` 203mm SPH!)
    pub scale: f32,
    pub variant: u8,
    pub age: i32,
    pub max_age: i32,
}

/// Active visual-only fast-flying weapon bolt (used for staggered individual rifle tracers,
/// rolling flamer gouts, and railgun afterimage lances!).
#[derive(Clone, Copy)]
pub struct VisualShot {
    pub x0: f32,
    pub y0: f32,
    pub z0: f32,
    pub x1: f32,
    pub y1: f32,
    pub z1: f32,
    pub kind: WeaponVfxKind,
    pub core_rgb: u32,
    pub glow_rgb: u32,
    pub caliber: f32, // 0.6 = rifle, 1.0 = AC, 1.6 = heavy rail/tank
    pub age: i32,
    pub max_age: i32,
}

/// Pre-baked directional flash frame (`+X` points downrange; barrel tip sits at `(anchor_x, h/2)`).
/// Each pixel stores `(r, g, b, alpha, additive_weight)`:
///   - `additive_weight == 255`: pure luminous fire/plasma (additive glow!)
///   - `additive_weight == 0`:   opaque-ish dark cordite smoke (alpha-blended!)
pub struct FlashSprite {
    pub w: usize,
    pub h: usize,
    pub anchor_x: f32,
    pub anchor_y: f32,
    /// Packed `0xAARRGGBB` premultiplied-ready glow/color pixels
    pub pixels: Vec<u32>,
    /// Per-pixel `0..=255` additive-vs-smoke blend factor (`255` = pure glow, `0` = smoke)
    pub add_mask: Vec<u8>,
}

pub struct MuzzleFlashBank {
    /// `[kind 0..7][variant 0..3][frame 0..4]`
    pub flashes: [[[FlashSprite; 4]; 3]; 7],
}

static FLASH_BANK: OnceLock<MuzzleFlashBank> = OnceLock::new();

pub fn flash_bank() -> &'static MuzzleFlashBank {
    FLASH_BANK.get_or_init(MuzzleFlashBank::build)
}

#[inline]
fn hash2(x: f32, y: f32, seed: u32) -> f32 {
    let xi = (x * 17.3).floor() as i32;
    let yi = (y * 17.3).floor() as i32;
    let mut h = (xi.wrapping_mul(374_761_393) ^ yi.wrapping_mul(668_265_263) ^ (seed as i32).wrapping_mul(214_748_364)) as u32;
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 * (1.0 / 65535.0)
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let u = fx * fx * (3.0 - 2.0 * fx);
    let v = fy * fy * (3.0 - 2.0 * fy);
    let a = hash2(x0, y0, seed);
    let b = hash2(x0 + 1.0, y0, seed);
    let c = hash2(x0, y0 + 1.0, seed);
    let d = hash2(x0 + 1.0, y0 + 1.0, seed);
    (a + (b - a) * u) + ((c + (d - c) * u) - (a + (b - a) * u)) * v
}

fn fbm(x: f32, y: f32, seed: u32) -> f32 {
    value_noise(x, y, seed) * 0.62 + value_noise(x * 2.13 + 7.1, y * 2.13 - 3.4, seed ^ 0x9e37) * 0.38
}

#[inline]
fn pack_rgba(r: f32, g: f32, b: f32, a: f32) -> u32 {
    let ri = (r.clamp(0.0, 255.0)) as u32;
    let gi = (g.clamp(0.0, 255.0)) as u32;
    let bi = (b.clamp(0.0, 255.0)) as u32;
    let ai = (a.clamp(0.0, 255.0)) as u32;
    (ai << 24) | (ri << 16) | (gi << 8) | bi
}

fn bake_flash_sprite(kind: WeaponVfxKind, variant: usize, frame: usize) -> FlashSprite {
    // Generous hi-res 48x36 directional canvas; anchor_x sits near left-center so
    // forward blast stretches down +X and rocket backblast can stretch behind -X!
    let w: usize = 52;
    let h: usize = 36;
    let anchor_x: f32 = if kind == WeaponVfxKind::RocketBackblast { 24.0 } else { 14.0 };
    let anchor_y: f32 = (h as f32) * 0.5;
    let seed = ((kind as u32) * 977) ^ ((variant as u32) * 313) ^ ((frame as u32) * 71) ^ 0x51a7;

    let mut pixels = vec![0u32; w * h];
    let mut add_mask = vec![255u8; w * h];

    let v_ang = ((variant as f32) - 1.0) * 0.16;
    let v_len = 0.90 + (variant as f32) * 0.11;

    for py in 0..h {
        let dy = (py as f32 + 0.5) - anchor_y;
        for px in 0..w {
            let dx = (px as f32 + 0.5) - anchor_x;
            let idx = py * w + px;

            let n = fbm(dx * 0.24 + (frame as f32) * 0.8, dy * 0.24 - (variant as f32) * 1.7, seed);
            let r = dx.hypot(dy);
            let ang = dy.atan2(dx) + v_ang;

            // Default output: (intensity 0..1 white-hot core, tinted glow 0..1, smoke 0..1)
            let (mut core, mut glow, mut smoke) = (0.0f32, 0.0f32, 0.0f32);

            match kind {
                WeaponVfxKind::BallisticSmall => {
                    // Crisp star-burst + forward needle flame tongue; frame 2-3 fades to tiny barrel wisp!
                    match frame {
                        0 => {
                            // Forward sharp flame tongue (+X)
                            let tx = (dx - 1.0) / (15.5 * v_len);
                            let ty = dy / (4.2 * (1.0 - (tx * 0.65).clamp(0.0, 0.72)));
                            let tongue = if dx >= -1.5 { (1.0 - (tx * tx + ty * ty).sqrt()).max(0.0) } else { 0.0 };
                            // 4-point crisp asymmetric star petals near barrel lip
                            let petals = (ang * 3.0 + n * 1.2).cos().abs().powf(2.2);
                            let star = ((1.0 - r / (7.5 + petals * 5.0)).max(0.0)).powf(1.3);
                            let comb = (tongue * 1.15).max(star * 0.92) * (0.76 + n * 0.44);
                            core = ((comb - 0.50) * 2.4).clamp(0.0, 1.0);
                            glow = (comb * 1.35).clamp(0.0, 1.0);
                        }
                        1 => {
                            let tx = (dx - 2.5) / (12.0 * v_len);
                            let ty = dy / 3.4;
                            let tongue = if dx >= 0.0 { (1.0 - (tx * tx + ty * ty).sqrt()).max(0.0) } else { 0.0 };
                            let core_p = (1.0 - r / 5.2).max(0.0);
                            let comb = (tongue * 0.85).max(core_p * 0.75) * (0.7 + n * 0.5);
                            core = ((comb - 0.60) * 2.2).clamp(0.0, 1.0);
                            glow = (comb * 1.05).clamp(0.0, 1.0);
                            smoke = ((1.0 - ((dx - 4.0) / 9.0).hypot(dy / 4.5)).max(0.0) * n * 0.42).clamp(0.0, 0.45);
                        }
                        2 => {
                            let sx = (dx - 6.5) / 10.5;
                            let sy = dy / 5.2;
                            smoke = ((1.0 - sx.hypot(sy)).max(0.0) * (0.55 + n * 0.6) * 0.55).clamp(0.0, 0.55);
                            glow = ((1.0 - r / 4.0).max(0.0) * 0.35).clamp(0.0, 0.35);
                        }
                        _ => {
                            let sx = (dx - 9.0) / 11.5;
                            let sy = dy / 6.5;
                            smoke = ((1.0 - sx.hypot(sy)).max(0.0) * n * 0.35).clamp(0.0, 0.35);
                        }
                    }
                }

                WeaponVfxKind::Autocannon => {
                    // Punchy main flame jet + iconic crisp twin perpendicular MUZZLE-BRAKE SIDE VENTS!
                    match frame {
                        0 => {
                            let tx = (dx - 2.0) / (23.0 * v_len);
                            let ty = dy / (5.6 * (1.0 - (tx * 0.52).clamp(0.0, 0.65)));
                            let jet = if dx >= -2.0 { (1.0 - (tx * tx + ty * ty).sqrt()).max(0.0) } else { 0.0 };
                            // Twin side muzzle-brake vents sweeping sharply at +/- 82 deg!
                            let vx = (dx + dy.abs() * 0.24 - 1.5) / 3.2;
                            let vy = dy.abs() / (14.5 * v_len);
                            let vents = if dy.abs() > 1.0 { (1.0 - (vx * vx + vy * vy).sqrt()).max(0.0) } else { 0.0 };
                            let hub = (1.0 - r / 7.2).max(0.0);
                            let comb = (jet * 1.10).max(vents * 1.04).max(hub) * (0.80 + n * 0.38);
                            core = ((comb - 0.42) * 2.5).clamp(0.0, 1.0);
                            glow = (comb * 1.50).clamp(0.0, 1.0);
                        }
                        1 => {
                            let tx = (dx - 4.5) / (19.5 * v_len);
                            let ty = dy / 6.2;
                            let jet = if dx >= -1.0 { (1.0 - (tx * tx + ty * ty).sqrt()).max(0.0) } else { 0.0 };
                            let vx = (dx + dy.abs() * 0.28 - 1.0) / 4.0;
                            let vy = dy.abs() / 15.0;
                            let vents = (1.0 - (vx * vx + vy * vy).sqrt()).max(0.0) * 0.78;
                            let comb = jet.max(vents) * (0.70 + n * 0.50);
                            core = ((comb - 0.54) * 2.1).clamp(0.0, 1.0);
                            glow = (comb * 1.20).clamp(0.0, 1.0);
                            smoke = ((1.0 - ((dx - 5.5) / 14.5).hypot(dy / 9.0)).max(0.0) * (0.45 + n * 0.55) * 0.58).clamp(0.0, 0.62);
                        }
                        2 => {
                            let sx = (dx - 8.0) / 15.5;
                            let sy = dy / 9.8;
                            smoke = ((1.0 - sx.hypot(sy)).max(0.0) * (0.55 + n * 0.65) * 0.72).clamp(0.0, 0.75);
                            glow = ((1.0 - ((dx - 4.0) / 8.5).hypot(dy / 4.5)).max(0.0) * n * 0.55).clamp(0.0, 0.55);
                        }
                        _ => {
                            let sx = (dx - 11.0) / 17.0;
                            let sy = dy / 11.0;
                            smoke = ((1.0 - sx.hypot(sy)).max(0.0) * (0.4 + n * 0.6) * 0.48).clamp(0.0, 0.50);
                        }
                    }
                }

                WeaponVfxKind::HeavyCannon => {
                    // Massive tank/artillery concussion blast: jagged shock-petals + wide brake wings + heavy cordite smoke!
                    match frame {
                        0 => {
                            let tx = (dx - 3.5) / (30.0 * v_len);
                            let ty = dy / (10.5 * (1.0 - (tx * 0.46).clamp(0.0, 0.60)));
                            let cone = if dx >= -3.0 { (1.0 - (tx * tx + ty * ty).sqrt()).max(0.0) } else { 0.0 };
                            let vx = (dx + dy.abs() * 0.30 - 1.5) / 5.2;
                            let vy = dy.abs() / (16.5 * v_len);
                            let wings = (1.0 - (vx * vx + vy * vy).sqrt()).max(0.0);
                            let petals = (ang * 5.0 + n * 2.2).cos().abs().powf(2.0);
                            let star = (1.0 - r / (10.5 + petals * 6.5)).max(0.0);
                            let comb = (cone * 1.15).max(wings * 1.02).max(star * 1.05) * (0.80 + n * 0.38);
                            core = ((comb - 0.36) * 2.5).clamp(0.0, 1.0);
                            glow = (comb * 1.55).clamp(0.0, 1.0);
                        }
                        1 => {
                            let tx = (dx - 6.5) / (27.5 * v_len);
                            let ty = dy / 11.8;
                            let plume = if dx >= -2.5 { (1.0 - (tx * tx + ty * ty).sqrt()).max(0.0) } else { 0.0 };
                            let vx = (dx + dy.abs() * 0.32 - 1.0) / 6.2;
                            let vy = dy.abs() / 17.0;
                            let wings = (1.0 - (vx * vx + vy * vy).sqrt()).max(0.0) * 0.85;
                            let comb = plume.max(wings) * (0.72 + n * 0.50);
                            core = ((comb - 0.50) * 2.1).clamp(0.0, 1.0);
                            glow = (comb * 1.28).clamp(0.0, 1.0);
                            smoke = ((1.0 - ((dx - 6.5) / 21.0).hypot(dy / 14.0)).max(0.0) * (0.50 + n * 0.65) * 0.78).clamp(0.0, 0.82);
                        }
                        2 => {
                            let sx = (dx - 10.0) / 22.0;
                            let sy = dy / 14.5;
                            let s_base = (1.0 - sx.hypot(sy)).max(0.0) * (0.60 + n * 0.65);
                            smoke = (s_base * 0.92).clamp(0.0, 0.92);
                            glow = ((1.0 - ((dx - 6.0) / 13.0).hypot(dy / 7.5)).max(0.0) * n * 0.65).clamp(0.0, 0.65);
                        }
                        _ => {
                            let sx = (dx - 14.0) / 24.0;
                            let sy = dy / 16.0;
                            smoke = ((1.0 - sx.hypot(sy)).max(0.0) * (0.50 + n * 0.65) * 0.68).clamp(0.0, 0.68);
                        }
                    }
                }

                WeaponVfxKind::RailgunPlasma => {
                    // Sci-Fi electromagnetic rail/plasma discharge: intense electric core + double Mach shock rings + plasma lance!
                    let ring_r = 5.2 + (frame as f32) * 3.8;
                    let ring_x = 3.5 + (frame as f32) * 4.4;
                    let rd = (((dx - ring_x) * 2.3).hypot(dy) - ring_r).abs();
                    let ring = (1.0 - rd / 2.6).max(0.0) * (1.10 - (frame as f32) * 0.18);
                    let ring2 = if frame <= 2 {
                        let rd2 = (((dx - (ring_x + 7.5)) * 2.5).hypot(dy) - (ring_r * 0.72)).abs();
                        (1.0 - rd2 / 2.2).max(0.0) * (0.95 - (frame as f32) * 0.22)
                    } else {
                        0.0
                    };
                    let lance = if dx >= -1.5 && frame <= 2 {
                        let lx = (dx / (34.0 * v_len)).clamp(0.0, 1.0);
                        let ly = (dy.abs() / (3.4 * (1.0 - lx * 0.58))).clamp(0.0, 1.0);
                        (1.0 - ly) * (1.0 - lx * 0.62) * match frame { 0 => 1.25, 1 => 0.80, _ => 0.38 }
                    } else {
                        0.0
                    };
                    let arc = if frame <= 1 {
                        let spokes = (ang * 6.0 + n * 3.5).sin().abs().powf(3.2);
                        (1.0 - r / (11.0 + spokes * 8.5)).max(0.0) * if frame == 0 { 1.05 } else { 0.58 }
                    } else {
                        0.0
                    };
                    let comb = lance.max(ring * 1.18).max(ring2 * 0.96).max(arc);
                    core = ((comb - 0.40) * 2.5).clamp(0.0, 1.0);
                    glow = (comb * 1.50).clamp(0.0, 1.0);
                }

                WeaponVfxKind::RocketBackblast => {
                    // Forward rocket ignition tongue (+X) + BIG smoky fiery REAR BACKBLAST (-X)!
                    match frame {
                        0 | 1 => {
                            let f_mul = if frame == 0 { 1.0 } else { 0.75 };
                            // Forward ignition cone
                            let fx = (dx - 1.0) / 16.0;
                            let fy = dy / 5.5;
                            let fwd = if dx >= -1.0 { (1.0 - fx.hypot(fy)).max(0.0) * f_mul } else { 0.0 };
                            // Wide billowing rear backblast cone stretching behind -X!
                            let bx = (-dx - 2.0) / (21.0 * v_len);
                            let by = dy / (4.5 + (-dx).max(0.0) * 0.48);
                            let back = if dx <= 1.0 { (1.0 - (bx * bx + by * by).sqrt()).max(0.0) * (0.72 + n * 0.48) } else { 0.0 };
                            let comb = fwd.max(back * 0.95);
                            core = ((comb - 0.48) * 2.2).clamp(0.0, 1.0);
                            glow = (comb * 1.25).clamp(0.0, 1.0);
                            smoke = (back * (0.45 + (frame as f32) * 0.35)).clamp(0.0, 0.78);
                        }
                        2 => {
                            let bx = (-dx - 4.0) / 22.0;
                            let by = dy / (6.0 + (-dx).max(0.0) * 0.52);
                            let back = if dx <= 3.0 { (1.0 - bx.hypot(by)).max(0.0) * (0.55 + n * 0.65) } else { 0.0 };
                            smoke = (back * 0.80).clamp(0.0, 0.80);
                            glow = (back * 0.48).clamp(0.0, 0.48);
                        }
                        _ => {
                            let bx = (-dx - 6.0) / 23.0;
                            let by = dy / (7.5 + (-dx).max(0.0) * 0.55);
                            let back = if dx <= 4.0 { (1.0 - bx.hypot(by)).max(0.0) * n } else { 0.0 };
                            smoke = (back * 0.52).clamp(0.0, 0.52);
                        }
                    }
                }

                WeaponVfxKind::Flamer => {
                    // Roaring multi-tongue rolling flame torrent billowing forward down +X!
                    let reach = (16.0 + (frame as f32) * 5.2) * v_len;
                    let fade = 1.0 - (frame as f32) * 0.17;
                    let spread = 3.2 + dx.max(0.0) * 0.34;
                    let flame = if dx >= -1.0 && dx <= reach + 4.0 {
                        let tx = (dx / reach).clamp(0.0, 1.2);
                        let ty = dy.abs() / spread;
                        let wave = (dx * 0.35 - (frame as f32) * 1.8 + n * 4.5).sin() * 0.18;
                        let body = (1.0 - (ty + wave).max(0.0)).max(0.0) * (1.0 - (tx - 0.15).max(0.0) * 0.85).max(0.0);
                        body * (0.65 + n * 0.55) * fade
                    } else {
                        0.0
                    };
                    core = ((flame - 0.48) * 2.2 * (1.0 - (dx / reach).clamp(0.0, 1.0) * 0.55)).clamp(0.0, 1.0);
                    glow = (flame * 1.35).clamp(0.0, 1.0);
                    if frame >= 2 && dx > reach * 0.45 {
                        smoke = (flame * 0.55).clamp(0.0, 0.55);
                    }
                }

                WeaponVfxKind::BioSonic => {
                    // Expanding concentric sonic/caustic crescents pulsing forward along +X!
                    let prog = (frame as f32) * 0.28;
                    let arc_r1 = 5.5 + prog * 18.0;
                    let arc_r2 = 2.0 + prog * 12.0;
                    let in_cone = dx >= -1.5 && ang.abs() < 0.95;
                    let d1 = (r - arc_r1).abs();
                    let d2 = (r - arc_r2).abs();
                    let w1 = if in_cone { (1.0 - d1 / 2.6).max(0.0) * (1.0 - prog * 0.65) } else { 0.0 };
                    let w2 = if in_cone { (1.0 - d2 / 2.2).max(0.0) * (0.9 - prog * 0.55) } else { 0.0 };
                    let mist = if in_cone { (1.0 - r / (15.0 + prog * 14.0)).max(0.0) * n * 0.55 } else { 0.0 };
                    let comb = w1.max(w2 * 0.85).max(mist);
                    core = ((comb - 0.52) * 2.2).clamp(0.0, 1.0);
                    glow = (comb * 1.30).clamp(0.0, 1.0);
                }
            }

            // Encode neutral tintable flash intensity:
            //   - Smoke pixels: dark warm soot with `add_mask = 0`
            //   - Luminous pixels: R = core (white-hot), G = glow (tinted), B = outer ember, `add_mask = 255`
            if glow > 0.04 {
                // Store `(core, glow, 0)` packed so blitter tints seamlessly to ANY faction/weapon color!
                let cr = (core * 255.0).clamp(0.0, 255.0);
                let cg = (glow * 255.0).clamp(0.0, 255.0);
                let ca = (glow.max(core) * 255.0).clamp(0.0, 255.0);
                pixels[idx] = pack_rgba(cr, cg, 0.0, ca);
                add_mask[idx] = 255;
            } else if smoke > 0.05 {
                let l = 48.0 + n * 44.0;
                pixels[idx] = pack_rgba(l, l * 0.97, l * 0.94, smoke * 210.0);
                add_mask[idx] = 0;
            }
        }
    }

    FlashSprite { w, h, anchor_x, anchor_y, pixels, add_mask }
}

impl MuzzleFlashBank {
    fn build() -> Self {
        let kinds = [
            WeaponVfxKind::BallisticSmall,
            WeaponVfxKind::Autocannon,
            WeaponVfxKind::HeavyCannon,
            WeaponVfxKind::RailgunPlasma,
            WeaponVfxKind::RocketBackblast,
            WeaponVfxKind::Flamer,
            WeaponVfxKind::BioSonic,
        ];
        let flashes = std::array::from_fn(|ki| {
            let k = kinds[ki];
            std::array::from_fn(|vi| std::array::from_fn(|fi| bake_flash_sprite(k, vi, fi)))
        });
        Self { flashes }
    }
}

/// Classify any NEON ORDER unit + damage family into its exact visual muzzle & projectile style,
/// weapon-appropriate scale, and faction-accurate glow palette `(kind, scale, core_rgb, glow_rgb)`!
pub fn classify_weapon_vfx(def: &UnitDef, fam: u8, is_indirect: bool) -> (WeaponVfxKind, f32, u32, u32) {
    let fac = def.faction;
    let is_inf = def.squad_size > 1;
    let is_mech = matches!(
        def.chassis_kind,
        CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER
    );

    // 1. Bio-toxin / Neuro-toxin / Sonic / Psy-Staff
    if fam == DMG_NEURO_TOXIN || matches!(def.id, 67 | 82 | 122) {
        let sc = if is_inf { 0.85 } else if is_mech { 1.35 } else { 1.25 };
        return (WeaponVfxKind::BioSonic, sc, 0xf5d0fe, 0xc026d3);
    }

    // 2. Flamethrowers & Thermobaric rockets
    if fam == DMG_THERMOBARIC {
        if def.range_px <= 145 || matches!(def.chassis_kind, CHASSIS_VEH_FLAME) || matches!(def.id, 38 | 41 | 52 | 97) {
            let sc = if is_inf { 0.95 } else { 1.45 };
            if fac == FACTION_AEGIS {
                return (WeaponVfxKind::Flamer, sc, 0xe0f2fe, 0x38bdf8); // Solaris blue-white plasma torrent!
            }
            return (WeaponVfxKind::Flamer, sc, 0xfef08a, 0xf97316); // Ferrum roaring amber-red fire!
        }
        // Long-range thermobaric rockets (TOS-1 Smelter, Brimstone MLRS)
        return (WeaponVfxKind::RocketBackblast, 1.55, 0xfef08a, 0xea580c);
    }

    // 3. EMP / Phase / Energy lances
    if fam == DMG_EMP_PHASE {
        let sc = if is_inf { 0.90 } else if is_mech { 1.55 } else { 1.35 };
        let glow = if fac == FACTION_CHIMERA { 0xd946ef } else { 0x22d3ee };
        return (WeaponVfxKind::RailgunPlasma, sc, 0xffffff, glow);
    }

    // 4. Missiles / ATGMs / SAMs / SEAD / MLRS
    if fam == DMG_SEAD_ARM
        || fam == DMG_HEAT_AT
        || matches!(def.chassis_kind, CHASSIS_ART_MLRS | CHASSIS_AA_SAM | CHASSIS_INF_ATGM)
    {
        let sc = if is_inf { 0.88 } else if is_mech { 1.30 } else { 1.40 };
        let glow = match fac {
            FACTION_CHIMERA => 0xe879f9,
            FACTION_AEGIS => 0xfb923c,
            _ => 0xf97316,
        };
        return (WeaponVfxKind::RocketBackblast, sc, 0xfffbeb, glow);
    }

    // 5. Indirect Artillery / 155mm-203mm SPH / Mortars / Heavy HE
    if is_indirect || matches!(def.chassis_kind, CHASSIS_ART_SPH | CHASSIS_ART_MORTAR) {
        let sc = if matches!(def.id, 117 | 55) {
            2.05 // Colossal 203mm Pion / Vulcan!
        } else if matches!(def.chassis_kind, CHASSIS_ART_SPH) {
            1.75
        } else {
            1.25 // Mortar
        };
        if fac == FACTION_CHIMERA && matches!(def.id, 133) {
            return (WeaponVfxKind::RailgunPlasma, 1.85, 0xfdf4ff, 0xd946ef); // Reaper Rail-SPH!
        }
        return (WeaponVfxKind::HeavyCannon, sc, 0xfffbeb, 0xf59e0b);
    }

    // 6. Heavy Kinetic AP — Sci-Fi Railguns (AEGIS / CHIMERA / Snipers) vs Heavy Tank Cannons (FERRUM)
    if fam == DMG_KINETIC_AP {
        if matches!(def.chassis_kind, CHASSIS_INF_SNIPER) {
            let glow = match fac {
                FACTION_AEGIS => 0x38bdf8,
                FACTION_CHIMERA => 0xe879f9,
                _ => 0xfbbf24,
            };
            return (WeaponVfxKind::RailgunPlasma, 0.88, 0xffffff, glow);
        }
        // AEGIS & CHIMERA rail-MBTs / rail-mechs use neon electromagnetic rail discharges!
        if fac == FACTION_AEGIS || fac == FACTION_CHIMERA {
            let sc = if is_mech { 1.65 } else if matches!(def.chassis_kind, CHASSIS_VEH_MBT | CHASSIS_VEH_TD | CHASSIS_VEH_HOVER) { 1.60 } else { 1.25 };
            let glow = if fac == FACTION_CHIMERA { 0xe879f9 } else { 0x38bdf8 };
            return (WeaponVfxKind::RailgunPlasma, sc, 0xffffff, glow);
        }
        // FERRUM-9 heavy 125mm/152mm industrial APFSDS tank cannons!
        let sc = if is_mech { 1.65 } else { 1.70 };
        return (WeaponVfxKind::HeavyCannon, sc, 0xfffbeb, 0xf59e0b);
    }

    // 7. Autocannons & AA Flak (IFVs, BMPT, Striders, Rotary HMGs)
    if fam == DMG_AUTOCANNON || fam == DMG_AA_FLAK || matches!(def.chassis_kind, CHASSIS_INF_MG | CHASSIS_VEH_IFV | CHASSIS_AA_RADAR) {
        let sc = if is_inf { 0.82 } else if is_mech { 1.25 } else { 1.15 };
        let glow = if fam == DMG_AA_FLAK {
            0xf472b6
        } else if fac == FACTION_CHIMERA {
            0xd946ef
        } else if fac == FACTION_AEGIS {
            0x38bdf8
        } else {
            0xfb923c
        };
        return (WeaponVfxKind::Autocannon, sc, 0xfffbeb, glow);
    }

    // 8. Heavy HE Blast: Main-gun HE on MBTs / TDs / Hover-Tanks / Heavy Mechs fires from the
    //    PRIMARY CANNON / RAILGUN (not an autocannon!), while infantry Grenadiers lob grenades!
    if fam == DMG_HE_BLAST {
        let is_heavy_gun = matches!(
            def.chassis_kind,
            CHASSIS_VEH_MBT | CHASSIS_VEH_TD | CHASSIS_VEH_HOVER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER
        );
        if is_heavy_gun {
            if def.dmg_family == DMG_KINETIC_AP && (fac == FACTION_AEGIS || fac == FACTION_CHIMERA) {
                let sc = if is_mech { 1.65 } else { 1.60 };
                let glow = if fac == FACTION_CHIMERA { 0xe879f9 } else { 0x38bdf8 };
                return (WeaponVfxKind::RailgunPlasma, sc, 0xffffff, glow);
            }
            let sc = if is_mech { 1.65 } else { 1.72 };
            return (WeaponVfxKind::HeavyCannon, sc, 0xfffbeb, 0xf59e0b);
        }
        let sc = if is_inf { 0.85 } else { 1.30 };
        return (WeaponVfxKind::Autocannon, sc, 0xfffbeb, 0xf97316);
    }

    // 9. Small Arms (Infantry rifles, shotguns, pulse rifles, flechettes, exosuit rifles)
    let sc = if matches!(def.chassis_kind, CHASSIS_INF_EXOSUIT | CHASSIS_INF_OVERSEER) {
        0.78
    } else {
        0.64
    };
    let glow = match fac {
        FACTION_AEGIS => 0x38bdf8,   // Pulse rifle crisp cyan-white flash!
        FACTION_CHIMERA => 0xe879f9, // Flechette neon violet-pink flash!
        _ => 0xfbbf24,               // Ferrum autorifle hot brass-amber flash!
    };
    (WeaponVfxKind::BallisticSmall, sc, 0xfffef0, glow)
}

/// Fast rotated additive/alpha blitter for directional muzzle flash sprites!
/// Rotates `sp` so its local `+X` axis points strictly along screen vector `(sdx, sdy)`!
#[allow(clippy::too_many_arguments)]
pub fn blit_directional_flash(
    fb: &mut [u32],
    fw: usize,
    fh: usize,
    clip_y0: i32,
    clip_y1: i32,
    sp: &FlashSprite,
    sx: f32,
    sy: f32,
    sdx: f32,
    sdy: f32,
    scale: f32,
    tint_rgb: u32,
    alpha_mul: f32,
) {
    if scale <= 0.05 || alpha_mul <= 0.02 {
        return;
    }
    let len = sdx.hypot(sdy);
    let (cos_a, sin_a) = if len > 1e-4 { (sdx / len, sdy / len) } else { (1.0, 0.0) };
    let inv_s = 1.0 / scale;

    // Conservative screen-space bounding box of rotated sprite around `(sx, sy)`
    let rad_x = (sp.w as f32).max(sp.h as f32) * scale;
    let x0 = (sx - rad_x).floor().max(0.0) as i32;
    let x1 = (sx + rad_x).ceil().min(fw as f32) as i32;
    let y0 = (sy - rad_x).floor().max(clip_y0 as f32) as i32;
    let y1 = (sy + rad_x).ceil().min(clip_y1.min(fh as i32) as f32) as i32;
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let tr = ((tint_rgb >> 16) & 0xff) as f32;
    let tg = ((tint_rgb >> 8) & 0xff) as f32;
    let tb = (tint_rgb & 0xff) as f32;
    let sw = sp.w as i32;
    let sh = sp.h as i32;
    let ax = sp.anchor_x;
    let ay = sp.anchor_y;

    for py in y0..y1 {
        let dy = (py as f32 + 0.5) - sy;
        let row = (py as usize) * fw;
        for px in x0..x1 {
            let dx = (px as f32 + 0.5) - sx;
            // Inverse rotate screen offset back into sprite local frame (+X = downrange)!
            let lx = (dx * cos_a + dy * sin_a) * inv_s + ax;
            let ly = (-dx * sin_a + dy * cos_a) * inv_s + ay;
            let sxi = lx.floor() as i32;
            let syi = ly.floor() as i32;
            if sxi < 0 || sxi >= sw || syi < 0 || syi >= sh {
                continue;
            }
            let si = (syi as usize) * sp.w + (sxi as usize);
            let p = sp.pixels[si];
            let sa = (p >> 24) & 0xff;
            if sa < 6 {
                continue;
            }
            let dst = fb[row + (px as usize)];
            let dr = ((dst >> 16) & 0xff) as u32;
            let dg = ((dst >> 8) & 0xff) as u32;
            let db = (dst & 0xff) as u32;

            if sp.add_mask[si] > 128 {
                // Luminous additive muzzle flash: white-hot core + vibrant weapon-tinted flame!
                let core = (((p >> 16) & 0xff) as f32) * (1.0 / 255.0);
                let glow = (((p >> 8) & 0xff) as f32) * (1.0 / 255.0) * alpha_mul;
                let sr = ((tr * glow + 255.0 * core * alpha_mul) as u32).min(255);
                let sg = ((tg * glow + 255.0 * core * alpha_mul) as u32).min(255);
                let sb = ((tb * glow + 255.0 * core * alpha_mul) as u32).min(255);
                let rr = (dr + sr).min(255);
                let rg = (dg + sg).min(255);
                let rb = (db + sb).min(255);
                fb[row + (px as usize)] = (rr << 16) | (rg << 8) | rb;
            } else {
                // Alpha-blended dark cordite / backblast smoke puff!
                let a = ((sa as f32) * alpha_mul).clamp(0.0, 255.0) as u32;
                let inv = 255 - a;
                let sr = (p >> 16) & 0xff;
                let sg = (p >> 8) & 0xff;
                let sb = p & 0xff;
                let rr = (dr * inv + sr * a) >> 8;
                let rg = (dg * inv + sg * a) >> 8;
                let rb = (db * inv + sb * a) >> 8;
                fb[row + (px as usize)] = (rr << 16) | (rg << 8) | rb;
            }
        }
    }
}

/// Draw a thick, smooth anti-aliased tapered glowing capsule / tracer bolt with bright core + neon halo!
#[allow(clippy::too_many_arguments)]
pub fn draw_tapered_bolt(
    fb: &mut [u32],
    fw: usize,
    fh: usize,
    clip_y0: i32,
    clip_y1: i32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    head_r: f32,
    core_rgb: u32,
    glow_rgb: u32,
    alpha_mul: f32,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len2 = dx * dx + dy * dy;
    if len2 < 0.25 || alpha_mul <= 0.02 {
        return;
    }
    let glow_r = (head_r * 2.25).max(1.8);
    let pad = glow_r.ceil() as i32 + 1;
    let bx0 = (x0.min(x1).floor() as i32 - pad).max(0);
    let bx1 = (x0.max(x1).ceil() as i32 + pad).min(fw as i32);
    let by0 = (y0.min(y1).floor() as i32 - pad).max(clip_y0);
    let by1 = (y0.max(y1).ceil() as i32 + pad).min(clip_y1.min(fh as i32));
    if bx0 >= bx1 || by0 >= by1 {
        return;
    }

    let cr = ((core_rgb >> 16) & 0xff) as f32;
    let cg = ((core_rgb >> 8) & 0xff) as f32;
    let cb = (core_rgb & 0xff) as f32;
    let gr = ((glow_rgb >> 16) & 0xff) as f32;
    let gg = ((glow_rgb >> 8) & 0xff) as f32;
    let gb = (glow_rgb & 0xff) as f32;
    let inv_len2 = 1.0 / len2;

    for py in by0..by1 {
        let pyf = py as f32 + 0.5;
        let row = (py as usize) * fw;
        for px in bx0..bx1 {
            let pxf = px as f32 + 0.5;
            // t = 0 at tail (x0, y0), t = 1 at blazing nose tip (x1, y1)!
            let t = (((pxf - x0) * dx + (pyf - y0) * dy) * inv_len2).clamp(0.0, 1.0);
            let cx = x0 + dx * t;
            let cy = y0 + dy * t;
            let dist = (pxf - cx).hypot(pyf - cy);
            // Taper smoothly from slender tail -> full-width blazing nose!
            let taper = 0.28 + 0.72 * t;
            let r_core = (head_r * taper).max(0.55);
            let r_glow = (glow_r * taper).max(1.2);
            if dist >= r_glow {
                continue;
            }
            let tail_fade = (0.18 + 0.82 * t) * alpha_mul;
            let g_int = ((1.0 - dist / r_glow).powf(1.55)) * tail_fade;
            let c_int = if dist < r_core { (1.0 - dist / r_core) * (0.45 + 0.55 * t) * alpha_mul } else { 0.0 };

            let dst = fb[row + (px as usize)];
            let dr = ((dst >> 16) & 0xff) as u32;
            let dg = ((dst >> 8) & 0xff) as u32;
            let db = (dst & 0xff) as u32;
            let rr = (dr + (gr * g_int + cr * c_int) as u32).min(255);
            let rg = (dg + (gg * g_int + cg * c_int) as u32).min(255);
            let rb = (db + (gb * g_int + cb * c_int) as u32).min(255);
            fb[row + (px as usize)] = (rr << 16) | (rg << 8) | rb;
        }
    }
}

/// Draw a glowing soft radial energy/flame/plasma orb (with optional dark outline for physical shells/rockets).
#[allow(clippy::too_many_arguments)]
pub fn draw_glow_orb(
    fb: &mut [u32],
    fw: usize,
    fh: usize,
    clip_y0: i32,
    clip_y1: i32,
    cx: f32,
    cy: f32,
    radius: f32,
    core_rgb: u32,
    glow_rgb: u32,
    alpha_mul: f32,
) {
    if radius <= 0.4 || alpha_mul <= 0.02 {
        return;
    }
    let pad = radius.ceil() as i32 + 1;
    let x0 = (cx.floor() as i32 - pad).max(0);
    let x1 = (cx.ceil() as i32 + pad).min(fw as i32);
    let y0 = (cy.floor() as i32 - pad).max(clip_y0);
    let y1 = (cy.ceil() as i32 + pad).min(clip_y1.min(fh as i32));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let cr = ((core_rgb >> 16) & 0xff) as f32;
    let cg = ((core_rgb >> 8) & 0xff) as f32;
    let cb = (core_rgb & 0xff) as f32;
    let gr = ((glow_rgb >> 16) & 0xff) as f32;
    let gg = ((glow_rgb >> 8) & 0xff) as f32;
    let gb = (glow_rgb & 0xff) as f32;

    for py in y0..y1 {
        let dy = (py as f32 + 0.5) - cy;
        let row = (py as usize) * fw;
        for px in x0..x1 {
            let dx = (px as f32 + 0.5) - cx;
            let d = dx.hypot(dy);
            if d >= radius {
                continue;
            }
            let u = 1.0 - d / radius;
            let g_int = u.powf(1.6) * alpha_mul;
            let c_int = ((u - 0.48) * 2.0).clamp(0.0, 1.0) * alpha_mul;
            let dst = fb[row + (px as usize)];
            let dr = ((dst >> 16) & 0xff) as u32;
            let dg = ((dst >> 8) & 0xff) as u32;
            let db = (dst & 0xff) as u32;
            let rr = (dr + (gr * g_int + cr * c_int) as u32).min(255);
            let rg = (dg + (gg * g_int + cg * c_int) as u32).min(255);
            let rb = (db + (gb * g_int + cb * c_int) as u32).min(255);
            fb[row + (px as usize)] = (rr << 16) | (rg << 8) | rb;
        }
    }
}

/// Draw an oriented Mach shock-ring ellipse perpendicular to a railgun beam!
#[allow(clippy::too_many_arguments)]
pub fn draw_mach_ring(
    fb: &mut [u32],
    fw: usize,
    fh: usize,
    clip_y0: i32,
    clip_y1: i32,
    cx: f32,
    cy: f32,
    dir_x: f32,
    dir_y: f32,
    radius: f32,
    rgb: u32,
    alpha_mul: f32,
) {
    if radius < 1.2 || alpha_mul <= 0.04 {
        return;
    }
    let len = dir_x.hypot(dir_y);
    let (ux, uy) = if len > 1e-4 { (dir_x / len, dir_y / len) } else { (1.0, 0.0) };
    let pad = radius.ceil() as i32 + 2;
    let x0 = (cx.floor() as i32 - pad).max(0);
    let x1 = (cx.ceil() as i32 + pad).min(fw as i32);
    let y0 = (cy.floor() as i32 - pad).max(clip_y0);
    let y1 = (cy.ceil() as i32 + pad).min(clip_y1.min(fh as i32));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let sr = ((rgb >> 16) & 0xff) as f32;
    let sg = ((rgb >> 8) & 0xff) as f32;
    let sb = (rgb & 0xff) as f32;

    for py in y0..y1 {
        let dy = (py as f32 + 0.5) - cy;
        let row = (py as usize) * fw;
        for px in x0..x1 {
            let dx = (px as f32 + 0.5) - cx;
            let along = dx * ux + dy * uy;
            let perp = -dx * uy + dy * ux;
            // Crisp double-layer Mach shock-ring ellipse perpendicular to beam axis (white-hot ridge + neon halo!)
            let ed = (along * 2.5).hypot(perp);
            let dist = (ed - radius).abs();
            if dist >= 2.4 {
                continue;
            }
            let halo = (1.0 - dist / 2.4).powf(1.2) * alpha_mul;
            let core = (1.0 - dist / 1.05).max(0.0) * alpha_mul * 0.72;
            let dst = fb[row + (px as usize)];
            let dr = ((dst >> 16) & 0xff) as u32;
            let dg = ((dst >> 8) & 0xff) as u32;
            let db = (dst & 0xff) as u32;
            let rr = (dr + (sr * halo + 255.0 * core) as u32).min(255);
            let rg = (dg + (sg * halo + 255.0 * core) as u32).min(255);
            let rb = (db + (sb * halo + 255.0 * core) as u32).min(255);
            fb[row + (px as usize)] = (rr << 16) | (rg << 8) | rb;
        }
    }
}

/// Draw an alpha-blended soft smoke puff (for rocket exhaust trails & artillery shell wake).
#[allow(clippy::too_many_arguments)]
pub fn draw_smoke_orb(
    fb: &mut [u32],
    fw: usize,
    fh: usize,
    clip_y0: i32,
    clip_y1: i32,
    cx: f32,
    cy: f32,
    radius: f32,
    smoke_rgb: u32,
    alpha_mul: f32,
) {
    if radius <= 0.45 || alpha_mul <= 0.02 {
        return;
    }
    let pad = radius.ceil() as i32 + 1;
    let x0 = (cx.floor() as i32 - pad).max(0);
    let x1 = (cx.ceil() as i32 + pad).min(fw as i32);
    let y0 = (cy.floor() as i32 - pad).max(clip_y0);
    let y1 = (cy.ceil() as i32 + pad).min(clip_y1.min(fh as i32));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let sr = ((smoke_rgb >> 16) & 0xff) as u32;
    let sg = ((smoke_rgb >> 8) & 0xff) as u32;
    let sb = (smoke_rgb & 0xff) as u32;
    let max_a = (alpha_mul * 235.0).clamp(0.0, 235.0);

    for py in y0..y1 {
        let dy = (py as f32 + 0.5) - cy;
        let row = (py as usize) * fw;
        for px in x0..x1 {
            let dx = (px as f32 + 0.5) - cx;
            let d = dx.hypot(dy);
            if d >= radius {
                continue;
            }
            let u = 1.0 - d / radius;
            let a = (u * u * max_a) as u32;
            if a < 4 {
                continue;
            }
            let inv = 255 - a;
            let dst = fb[row + (px as usize)];
            let dr = (dst >> 16) & 0xff;
            let dg = (dst >> 8) & 0xff;
            let db = dst & 0xff;
            let rr = (dr * inv + sr * a) >> 8;
            let rg = (dg * inv + sg * a) >> 8;
            let rb = (db * inv + sb * a) >> 8;
            fb[row + (px as usize)] = (rr << 16) | (rg << 8) | rb;
        }
    }
}

/// Draw a solid physical dark-metallic rocket / artillery shell body with bright warhead nose highlight!
#[allow(clippy::too_many_arguments)]
pub fn draw_shell_body(
    fb: &mut [u32],
    fw: usize,
    fh: usize,
    clip_y0: i32,
    clip_y1: i32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    body_rgb: u32,
    nose_rgb: u32,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len2 = dx * dx + dy * dy;
    if len2 < 0.25 || radius <= 0.35 {
        return;
    }
    let pad = radius.ceil() as i32 + 1;
    let bx0 = (x0.min(x1).floor() as i32 - pad).max(0);
    let bx1 = (x0.max(x1).ceil() as i32 + pad).min(fw as i32);
    let by0 = (y0.min(y1).floor() as i32 - pad).max(clip_y0);
    let by1 = (y0.max(y1).ceil() as i32 + pad).min(clip_y1.min(fh as i32));
    if bx0 >= bx1 || by0 >= by1 {
        return;
    }
    let inv_len2 = 1.0 / len2;
    let br = ((body_rgb >> 16) & 0xff) as f32;
    let bg = ((body_rgb >> 8) & 0xff) as f32;
    let bb = (body_rgb & 0xff) as f32;
    let nr = ((nose_rgb >> 16) & 0xff) as f32;
    let ng = ((nose_rgb >> 8) & 0xff) as f32;
    let nb = (nose_rgb & 0xff) as f32;

    for py in by0..by1 {
        let pyf = py as f32 + 0.5;
        let row = (py as usize) * fw;
        for px in bx0..bx1 {
            let pxf = px as f32 + 0.5;
            let t = (((pxf - x0) * dx + (pyf - y0) * dy) * inv_len2).clamp(0.0, 1.0);
            let cx = x0 + dx * t;
            let cy = y0 + dy * t;
            let dist = (pxf - cx).hypot(pyf - cy);
            // Slight aerodynamic point at nose (`t > 0.78`)
            let r_here = if t > 0.78 { radius * (1.0 - (t - 0.78) * 2.2).max(0.32) } else { radius };
            if dist >= r_here + 0.65 {
                continue;
            }
            let cov = ((r_here + 0.65 - dist) / 1.1).clamp(0.0, 1.0);
            let a = (cov * 245.0) as u32;
            let inv = 255 - a;
            let nose_w = ((t - 0.62) * 2.6).clamp(0.0, 1.0);
            let sr = (br + (nr - br) * nose_w) as u32;
            let sg = (bg + (ng - bg) * nose_w) as u32;
            let sb = (bb + (nb - bb) * nose_w) as u32;
            let dst = fb[row + (px as usize)];
            let dr = (dst >> 16) & 0xff;
            let dg = (dst >> 8) & 0xff;
            let db = dst & 0xff;
            let rr = (dr * inv + sr * a) >> 8;
            let rg = (dg * inv + sg * a) >> 8;
            let rb = (db * inv + sb * a) >> 8;
            fb[row + (px as usize)] = (rr << 16) | (rg << 8) | rb;
        }
    }
}

// ============================================================================
// 3-PART MODULAR REPEATING ANIMATED BEAM / STREAM SPRITE SYSTEM
//   [Start Muzzle Cap] + [Seamlessly Tiling Periodic Mid Strip] + [Target Impact Cap]
//
// Zero stretching at ANY range (40px..500px+): mid tile wraps mod 32px with
// mathematically periodic waveforms/noise and scrolls smoothly from gun -> target!
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum BeamStyle {
    Railgun = 0,  // White-hot rail core + double-helix arcs + periodic Mach shock-rings + armor impact splash!
    Flamer = 1,   // Pressurized nozzle cone + roaring periodic flame/plasma ribbon + engulfing target fireball!
    BioSonic = 2, // Resonant emitter flare + marching sonic shock crescents + shattering psychic impact!
}

pub struct BeamSpriteSet {
    /// Start muzzle cap (`32x40`, origin at `anchor_x = 10`, seam at `x = 32` => `u = +22`)
    pub start: [FlashSprite; 4],
    /// Seamlessly repeating animated middle tile (`32x40`, strictly periodic `x mod 32`)
    pub mid: [FlashSprite; 4],
    /// Target impact cap (`40x40`, seam at `x = 0`, impact center at `anchor_x = 24` => `u_len`)
    pub end: [FlashSprite; 4],
}

pub struct BeamSpriteBank {
    pub sets: [BeamSpriteSet; 3],
}

static BEAM_BANK: OnceLock<BeamSpriteBank> = OnceLock::new();

pub fn beam_bank() -> &'static BeamSpriteBank {
    BEAM_BANK.get_or_init(BeamSpriteBank::build)
}

#[inline]
fn periodic_fbm(phase: f32, y: f32, seed: u32) -> f32 {
    // Circle-mapped 2D noise on `(cos(phase), sin(phase))` -> 100% seamless periodicity mod 2*PI!
    let cx = phase.cos() * 1.45 + 3.7;
    let cy = phase.sin() * 1.45 + y * 0.22;
    fbm(cx, cy, seed)
}

fn encode_fx_pixel(core: f32, glow: f32, smoke: f32, n: f32) -> (u32, u8) {
    if glow > 0.04 || core > 0.04 {
        let cr = (core * 255.0).clamp(0.0, 255.0);
        let cg = (glow * 255.0).clamp(0.0, 255.0);
        let ca = (glow.max(core) * 255.0).clamp(0.0, 255.0);
        (pack_rgba(cr, cg, 0.0, ca), 255)
    } else if smoke > 0.05 {
        let l = 42.0 + n * 38.0;
        (pack_rgba(l, l * 0.96, l * 0.94, smoke * 215.0), 0)
    } else {
        (0, 255)
    }
}

/// Evaluate the seamless periodic middle strip intensity `(core, glow, smoke, noise)` at periodic `x` (`0..32`) and `dy`.
#[inline]
fn eval_beam_mid(style: BeamStyle, x: f32, dy: f32, frame: usize) -> (f32, f32, f32, f32) {
    let f = frame as f32;
    let phase = x * (std::f32::consts::TAU / 32.0);
    let seed = ((style as u32) * 1301) ^ ((frame as u32) * 97) ^ 0x7c3b;
    let n = periodic_fbm(phase, dy, seed);

    match style {
        BeamStyle::Railgun => {
            let decay = 1.0 - f * 0.19;
            let core_w = (2.3 - f * 0.35).max(0.85);
            let glow_w = (6.8 - f * 0.95).max(3.2);
            // Continuous incandescent rail core + outer ionized plasma sheath
            let c_beam = (1.0 - dy.abs() / core_w).max(0.0) * decay;
            let g_beam = (1.0 - dy.abs() / glow_w).max(0.0).powf(1.35) * (0.95 + 0.15 * (phase * 2.0).sin()) * decay;

            // Double-helix electric arc filaments wrapping seamlessly around the rail beam!
            let y1 = (phase + f * 1.15).sin() * (3.6 + f * 1.3);
            let y2 = (phase - f * 1.35 + 2.5).sin() * (3.2 + f * 1.1);
            let arc1 = (1.0 - (dy - y1).abs() / 1.55).max(0.0) * (0.90 - f * 0.14);
            let arc2 = (1.0 - (dy - y2).abs() / 1.35).max(0.0) * (0.72 - f * 0.14);

            // Periodic Mach shock-ring disc every 32px (centered cleanly at x = 16 -> zero edge clip!)
            let ring_r = 6.2 + f * 2.6;
            let rd = (((x - 16.0) * 2.5).hypot(dy) - ring_r).abs();
            let ring = (1.0 - rd / 2.2).max(0.0) * (1.02 - f * 0.18);

            let core = c_beam.max(arc1 * 0.72).max(ring * 0.62).clamp(0.0, 1.0);
            let glow = (g_beam * 1.25).max(arc1 * 1.15).max(arc2 * 0.95).max(ring * 1.25).clamp(0.0, 1.0);
            (core, glow, 0.0, n)
        }

        BeamStyle::Flamer => {
            let decay = 1.0 - f * 0.12;
            // Rolling organic sinusoidal flame wave (strictly periodic mod 32px!)
            let wave_y = (phase + f * 0.9).sin() * 2.1 + (phase * 2.0 - f * 1.3).sin() * 1.0;
            let y_off = (dy - wave_y).abs();
            let width = 6.8 + n * 4.6 + (phase * 2.0).cos() * 1.2;
            let body = (1.0 - y_off / width).max(0.0) * (0.74 + n * 0.44) * decay;
            let core = ((body - 0.44) * 2.3).clamp(0.0, 1.0);
            let glow = (body * 1.38).clamp(0.0, 1.0);
            // Dark billowing thermal soot along the outer turbulent skirt of the flame ribbon!
            let smoke_band = (1.0 - (y_off - width * 0.78).abs() / 4.2).max(0.0);
            let smoke = if glow < 0.18 { (smoke_band * (0.45 + n * 0.55) * 0.58 * decay).clamp(0.0, 0.62) } else { 0.0 };
            (core, glow, smoke, n)
        }

        BeamStyle::BioSonic => {
            let decay = 1.0 - f * 0.15;
            // Two forward-curved sonic shockwave crescents per 32px periodic tile (at x=8 and x=24)!
            let mut crest = 0.0f32;
            for cx in [8.0f32, 24.0f32] {
                let dx_c = x - cx;
                // Parabolic forward-bowed crescent `x = cx - dy^2 * 0.055`!
                let bow = dx_c + (dy * dy) * 0.055;
                let w_env = (1.0 - dy.abs() / (9.5 + f * 1.8)).max(0.0);
                let c_hit = (1.0 - bow.abs() / 2.2).max(0.0) * w_env;
                crest = crest.max(c_hit);
            }
            // Twin intertwined caustic energy filaments
            let y1 = (phase * 2.0 + f * 1.2).sin() * 3.2;
            let y2 = (phase * 2.0 - f * 1.2 + 3.14).sin() * 3.2;
            let fil = (1.0 - (dy - y1).abs() / 1.7).max(1.0 - (dy - y2).abs() / 1.7).max(0.0) * 0.72;
            let mist = (1.0 - dy.abs() / 8.5).max(0.0) * n * 0.45;
            let comb = (crest * 1.15).max(fil).max(mist) * decay;
            let core = ((comb - 0.50) * 2.2).clamp(0.0, 1.0);
            let glow = (comb * 1.32).clamp(0.0, 1.0);
            (core, glow, 0.0, n)
        }
    }
}

fn bake_beam_start(style: BeamStyle, frame: usize) -> FlashSprite {
    let w: usize = 32;
    let h: usize = 40;
    let anchor_x: f32 = 10.0;
    let anchor_y: f32 = 20.0;
    let f = frame as f32;
    let seed = ((style as u32) * 2111) ^ ((frame as u32) * 113) ^ 0x3a91;
    let mut pixels = vec![0u32; w * h];
    let mut add_mask = vec![255u8; w * h];

    for py in 0..h {
        let dy = (py as f32 + 0.5) - anchor_y;
        for px in 0..w {
            let x = px as f32 + 0.5;
            let dx = x - anchor_x;
            let r = dx.hypot(dy);
            let ang = dy.atan2(dx);
            let n = fbm(dx * 0.25 + f * 0.9, dy * 0.25, seed);
            let idx = py * w + px;

            // Smooth blend `t_mid` from 0 at muzzle -> 1 at right seam (`x = 24..32`)!
            let t_mid = ((x - 16.0) / 14.0).clamp(0.0, 1.0);
            let (mc, mg, ms, _) = eval_beam_mid(style, (x - anchor_x).rem_euclid(32.0), dy, frame);

            let (mut core, mut glow, mut smoke) = match style {
                BeamStyle::Railgun => {
                    let decay = 1.0 - f * 0.20;
                    // Intense accelerator muzzle starburst + radial electric spokes + tight inner collar
                    let spokes = (ang * 6.0 + n * 2.4).cos().abs().powf(3.0);
                    let burst = (1.0 - r / (10.5 + spokes * 6.5 - f * 1.4)).max(0.0) * decay;
                    let collar_r = 5.5 + f * 2.4;
                    let collar_d = (((dx - (3.5 + f * 1.5)) * 2.4).hypot(dy) - collar_r).abs();
                    let collar = (1.0 - collar_d / 2.2).max(0.0) * decay;
                    let lead = if dx >= 0.0 { (1.0 - dy.abs() / (3.8 - f * 0.5).max(1.2)).max(0.0) * decay } else { 0.0 };
                    let comb = (burst * 1.25).max(collar * 1.15).max(lead);
                    (((comb - 0.36) * 2.5).clamp(0.0, 1.0), (comb * 1.45).clamp(0.0, 1.0), 0.0)
                }
                BeamStyle::Flamer => {
                    let decay = 1.0 - f * 0.12;
                    // Tight pressurized flame nozzle cone fanning smoothly into full stream width!
                    let cone_w = (2.2 + dx.max(0.0) * 0.34).min(9.5);
                    let jet = if dx >= -1.5 {
                        (1.0 - dy.abs() / cone_w).max(0.0) * (0.78 + n * 0.42) * decay
                    } else {
                        0.0
                    };
                    let tip_glow = (1.0 - r / 5.5).max(0.0) * decay;
                    let comb = jet.max(tip_glow);
                    (((comb - 0.40) * 2.4).clamp(0.0, 1.0), (comb * 1.42).clamp(0.0, 1.0), 0.0)
                }
                BeamStyle::BioSonic => {
                    let decay = 1.0 - f * 0.16;
                    let hub = (1.0 - r / (8.5 - f * 0.8)).max(0.0) * decay;
                    let arc_r = 5.0 + f * 2.2;
                    let arc_hit = if dx >= -2.0 && ang.abs() < 1.15 {
                        (1.0 - (r - arc_r).abs() / 2.2).max(0.0) * decay
                    } else {
                        0.0
                    };
                    let comb = hub.max(arc_hit * 1.15);
                    (((comb - 0.44) * 2.3).clamp(0.0, 1.0), (comb * 1.38).clamp(0.0, 1.0), 0.0)
                }
            };

            // Seamlessly transition into `eval_beam_mid` at the right edge (`x = 24..32`)!
            core = core * (1.0 - t_mid) + core.max(mc) * t_mid;
            glow = glow * (1.0 - t_mid) + glow.max(mg) * t_mid;
            smoke = smoke * (1.0 - t_mid) + ms * t_mid;

            let (p, m) = encode_fx_pixel(core, glow, smoke, n);
            pixels[idx] = p;
            add_mask[idx] = m;
        }
    }

    FlashSprite { w, h, anchor_x, anchor_y, pixels, add_mask }
}

fn bake_beam_mid(style: BeamStyle, frame: usize) -> FlashSprite {
    let w: usize = 32;
    let h: usize = 40;
    let anchor_y: f32 = 20.0;
    let mut pixels = vec![0u32; w * h];
    let mut add_mask = vec![255u8; w * h];

    for py in 0..h {
        let dy = (py as f32 + 0.5) - anchor_y;
        for px in 0..w {
            let x = px as f32 + 0.5;
            let (core, glow, smoke, n) = eval_beam_mid(style, x, dy, frame);
            let idx = py * w + px;
            let (p, m) = encode_fx_pixel(core, glow, smoke, n);
            pixels[idx] = p;
            add_mask[idx] = m;
        }
    }

    FlashSprite { w, h, anchor_x: 0.0, anchor_y, pixels, add_mask }
}

fn bake_beam_end(style: BeamStyle, frame: usize) -> FlashSprite {
    // Target Impact Graphic: left edge `x = 0..14` receives the beam cleanly; target hit sits at `anchor_x = 24`!
    let w: usize = 40;
    let h: usize = 40;
    let anchor_x: f32 = 24.0;
    let anchor_y: f32 = 20.0;
    let f = frame as f32;
    let seed = ((style as u32) * 3571) ^ ((frame as u32) * 149) ^ 0x91e5;
    let mut pixels = vec![0u32; w * h];
    let mut add_mask = vec![255u8; w * h];

    for py in 0..h {
        let dy = (py as f32 + 0.5) - anchor_y;
        for px in 0..w {
            let x = px as f32 + 0.5;
            let dx = x - anchor_x;
            let r = dx.hypot(dy);
            let ang = dy.atan2(dx);
            let n = fbm(dx * 0.24 - f * 0.7, dy * 0.24 + f * 0.4, seed);
            let idx = py * w + px;

            // Incoming beam bridge from left edge `x = 0` straight to impact point `dx = 0`!
            let in_beam_w = if dx <= 0.0 { 1.0 } else { (1.0 - dx / 4.0).max(0.0) };
            let (mc, mg, ms, _) = eval_beam_mid(style, x.rem_euclid(32.0), dy, frame);

            let (imp_core, imp_glow, imp_smoke) = match style {
                BeamStyle::Railgun => {
                    let decay = 1.0 - f * 0.17;
                    // Blinding armor-piercing starburst + backward-deflected hot spall spray + expanding impact ring!
                    let rays = (ang * 8.0 + n * 2.0).cos().abs().powf(3.2);
                    let star = (1.0 - r / (11.5 + rays * 7.0 - f * 0.8)).max(0.0) * decay;
                    // Deflected molten spall cone splashing backward off target surface (`dx < 0`, wide V!)
                    let spall_ang = (dy.abs().atan2((-dx).max(0.1)) - 0.85).abs();
                    let spall = if dx <= 2.0 {
                        (1.0 - spall_ang / 0.55).max(0.0) * (1.0 - r / (17.0 + f * 1.5)).max(0.0) * (0.6 + n * 0.6) * decay
                    } else {
                        0.0
                    };
                    // Expanding molten shockwave ring right around the hit point!
                    let ring_r = 6.5 + f * 3.4;
                    let ring = (1.0 - (r - ring_r).abs() / 2.2).max(0.0) * (1.0 - f * 0.18);
                    let comb = (star * 1.30).max(spall * 1.15).max(ring * 1.15);
                    (((comb - 0.36) * 2.5).clamp(0.0, 1.0), (comb * 1.48).clamp(0.0, 1.0), 0.0)
                }

                BeamStyle::Flamer => {
                    let decay = 1.0 - f * 0.12;
                    // Engulfing fireball / plasma splash blooming over target + swirling dark soot halo!
                    let fire_r = 10.5 + f * 2.0 + n * 4.5;
                    let blob = (1.0 - r / fire_r).max(0.0) * (0.72 + n * 0.48) * decay;
                    let core = ((blob - 0.44) * 2.3).clamp(0.0, 1.0);
                    let glow = (blob * 1.42).clamp(0.0, 1.0);
                    let smoke_r = 14.5 + f * 1.8;
                    let smoke = if glow < 0.22 {
                        ((1.0 - r / smoke_r).max(0.0) * (0.50 + n * 0.65) * 0.72 * decay).clamp(0.0, 0.78)
                    } else {
                        0.0
                    };
                    (core, glow, smoke)
                }

                BeamStyle::BioSonic => {
                    let decay = 1.0 - f * 0.15;
                    // Shattering double concentric violet psychic shockwave halo + caustic burst!
                    let r1 = 6.0 + f * 3.5;
                    let r2 = 3.0 + f * 2.2;
                    let ring1 = (1.0 - (r - r1).abs() / 2.4).max(0.0) * decay;
                    let ring2 = (1.0 - (r - r2).abs() / 2.0).max(0.0) * decay * 0.9;
                    let splash = (1.0 - r / (11.0 + n * 4.5)).max(0.0) * n * 0.85 * decay;
                    let comb = (ring1 * 1.25).max(ring2 * 1.05).max(splash);
                    (((comb - 0.44) * 2.3).clamp(0.0, 1.0), (comb * 1.40).clamp(0.0, 1.0), 0.0)
                }
            };

            let core = imp_core.max(mc * in_beam_w);
            let glow = imp_glow.max(mg * in_beam_w);
            let smoke = imp_smoke.max(ms * in_beam_w);
            let (p, m) = encode_fx_pixel(core, glow, smoke, n);
            pixels[idx] = p;
            add_mask[idx] = m;
        }
    }

    FlashSprite { w, h, anchor_x, anchor_y, pixels, add_mask }
}

impl BeamSpriteBank {
    fn build() -> Self {
        let styles = [BeamStyle::Railgun, BeamStyle::Flamer, BeamStyle::BioSonic];
        let sets = std::array::from_fn(|si| {
            let st = styles[si];
            BeamSpriteSet {
                start: std::array::from_fn(|fi| bake_beam_start(st, fi)),
                mid: std::array::from_fn(|fi| bake_beam_mid(st, fi)),
                end: std::array::from_fn(|fi| bake_beam_end(st, fi)),
            }
        });
        Self { sets }
    }
}

/// Unified single-pass zero-seam 3-part modular animated beam renderer!
/// Draws `[Start Cap]` at `(sx0, sy0)`, tiles `[Periodic Mid]` as many times as needed with
/// smooth scrolling `scroll_px`, and stamps `[End Impact Cap]` right on `(sx1, sy1)`!
#[allow(clippy::too_many_arguments)]
pub fn blit_segmented_beam(
    fb: &mut [u32],
    fw: usize,
    fh: usize,
    clip_y0: i32,
    clip_y1: i32,
    style: BeamStyle,
    sx0: f32,
    sy0: f32,
    sx1: f32,
    sy1: f32,
    scale: f32,
    frame: usize,
    scroll_px: f32,
    tint_rgb: u32,
    alpha_mul: f32,
    draw_end_impact: bool,
) {
    if scale <= 0.05 || alpha_mul <= 0.02 {
        return;
    }
    let sdx = sx1 - sx0;
    let sdy = sy1 - sy0;
    let beam_len = sdx.hypot(sdy);
    if beam_len < 2.0 {
        return;
    }
    let ux = sdx / beam_len;
    let uy = sdy / beam_len;
    let inv_s = 1.0 / scale;
    let u_len = beam_len * inv_s;

    let set = &beam_bank().sets[style as usize];
    let fi = frame.min(3);
    let sp_start = &set.start[fi];
    let sp_mid = &set.mid[fi];
    let sp_end = &set.end[fi];

    let half_h = 20.0 * scale;
    let pad_end = 18.0 * scale;
    let pad = half_h.max(pad_end).ceil() as i32 + 2;
    let bx0 = (sx0.min(sx1).floor() as i32 - pad).max(0);
    let bx1 = (sx0.max(sx1).ceil() as i32 + pad).min(fw as i32);
    let by0 = (sy0.min(sy1).floor() as i32 - pad).max(clip_y0);
    let by1 = (sy0.max(sy1).ceil() as i32 + pad).min(clip_y1.min(fh as i32));
    if bx0 >= bx1 || by0 >= by1 {
        return;
    }

    let tr = ((tint_rgb >> 16) & 0xff) as f32;
    let tg = ((tint_rgb >> 8) & 0xff) as f32;
    let tb = (tint_rgb & 0xff) as f32;

    // Exact non-overlapping section split in sprite-local `u` coordinates:
    //   - Start cap owns `u in [-10 .. start_split]`
    //   - Mid periodic tile owns `u in [start_split .. end_split]` (tiles cleanly mod 32!)
    //   - End impact cap owns `u in [end_split .. u_len + 16]`
    let start_split = 20.0f32.min(u_len * 0.48);
    let end_split = if draw_end_impact {
        (u_len - 22.0).max(start_split)
    } else {
        u_len + 2.0
    };
    let u_max = if draw_end_impact { u_len + 16.0 } else { u_len + 2.0 };

    for py in by0..by1 {
        let pyf = py as f32 + 0.5;
        let row = (py as usize) * fw;
        for px in bx0..bx1 {
            let pxf = px as f32 + 0.5;
            let rx = pxf - sx0;
            let ry = pyf - sy0;
            let perp = -rx * uy + ry * ux;
            if perp.abs() >= half_h {
                continue;
            }
            let along = rx * ux + ry * uy;
            let u = along * inv_s;
            if u < -10.0 || u > u_max {
                continue;
            }

            let ly = perp * inv_s + 20.0;
            let syi = ly.floor() as i32;
            if syi < 0 || syi >= 40 {
                continue;
            }

            let (sp, sxi) = if u < start_split {
                let lx = u + sp_start.anchor_x;
                let xi = lx.floor() as i32;
                if xi < 0 || xi >= sp_start.w as i32 {
                    continue;
                }
                (sp_start, xi as usize)
            } else if u < end_split {
                let lx = (u - scroll_px).rem_euclid(32.0);
                let xi = (lx.floor() as usize).min(31);
                (sp_mid, xi)
            } else {
                let lx = (u - u_len) + sp_end.anchor_x;
                let xi = lx.floor() as i32;
                if xi < 0 || xi >= sp_end.w as i32 {
                    continue;
                }
                (sp_end, xi as usize)
            };

            let si = (syi as usize) * sp.w + sxi;
            let p = sp.pixels[si];
            let sa = (p >> 24) & 0xff;
            if sa < 6 {
                continue;
            }

            let dst = fb[row + (px as usize)];
            let dr = ((dst >> 16) & 0xff) as u32;
            let dg = ((dst >> 8) & 0xff) as u32;
            let db = (dst & 0xff) as u32;

            if sp.add_mask[si] > 128 {
                let core = (((p >> 16) & 0xff) as f32) * (1.0 / 255.0);
                let glow = (((p >> 8) & 0xff) as f32) * (1.0 / 255.0) * alpha_mul;
                let sr = ((tr * glow + 255.0 * core * alpha_mul) as u32).min(255);
                let sg = ((tg * glow + 255.0 * core * alpha_mul) as u32).min(255);
                let sb = ((tb * glow + 255.0 * core * alpha_mul) as u32).min(255);
                let rr = (dr + sr).min(255);
                let rg = (dg + sg).min(255);
                let rb = (db + sb).min(255);
                fb[row + (px as usize)] = (rr << 16) | (rg << 8) | rb;
            } else {
                let a = ((sa as f32) * alpha_mul).clamp(0.0, 255.0) as u32;
                let inv = 255 - a;
                let sr = (p >> 16) & 0xff;
                let sg = (p >> 8) & 0xff;
                let sb = p & 0xff;
                let rr = (dr * inv + sr * a) >> 8;
                let rg = (dg * inv + sg * a) >> 8;
                let rb = (db * inv + sb * a) >> 8;
                fb[row + (px as usize)] = (rr << 16) | (rg << 8) | rb;
            }
        }
    }
}
