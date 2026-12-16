// ============================================================================
// NEON ORDER (Rust) — Unified 3D Depth-Layered Volumetric Smoke & Explosions
//
// Features:
//   - Single unified isometric depth-sorted pass interleaving:
//       * Tactical smoke screen puffs (18 layered 3D billows per cloud)
//       * Active fire rising soot plumes (5 billows per fire)
//       * Burning vehicle wreck oily smoke columns (4..6 billows per wreck)
//       * Active explosions (strictly FOW-gated vis >= 2)
//   - Dynamic Internal Smoke-Cloud Illumination ("Thundercloud Flash"):
//     Igniting explosions (frames 0..=6) within 115 px illuminate surrounding
//     smoke puffs' shadow troughs & backlit rims with fiery orange-amber
//     subsurface scatter!
//   - Distinct In-Smoke Explosion Graphics (`in_smoke_blast_frames`):
//     Detonations embedded in smoke (`in_smoke_factor >= 0.25`) switch from
//     crisp open-air fireballs to wide, softly diffused subsurface-scattering
//     blasts with swirling dark soot pressure-rings & piercing escaping sparks,
//     sandwiched naturally between rear and foreground smoke billows!
//   - Optimized with SWAR blending, per-row `Sprite.row_bounds` clipping,
//     division-free X-LUT lit puff shading, analytic-span ground flash pools,
//     and persistent work-stealing horizontal-strip parallelism!
// ============================================================================

use crate::engine::math::FP_SHIFT;
use crate::engine::state::SimState;
use crate::engine::types::*;
use crate::render::framebuffer::{
    blend_alpha, blend_alpha_prescaled, parallel_strips, world_elev_z, world_to_iso, PixelRenderer,
};
use crate::render::sprites::{Sprite, SpriteAtlas};

#[derive(Clone, Copy, Debug)]
pub struct ActiveExplosion {
    pub wx: i32,
    pub wy: i32,
    pub wz: i32,
    pub scale: f32,
    pub age: i32, // negative = brief staggered delay for secondary blasts!
    pub max_age: i32,
    pub flip_x: bool,
}

#[inline(always)]
fn world3_to_fb(
    wx: i32,
    wy: i32,
    wz: i32,
    cam_x: f32,
    cam_y: f32,
    zoom: f32,
    map_y0: i32,
) -> (i32, i32) {
    let (ix, iy) = world_to_iso(wx, wy);
    let sx = (((ix as f32) - cam_x) * zoom).round() as i32;
    let sy = map_y0 + ((((iy - wz) as f32) - cam_y) * zoom).round() as i32;
    (sx, sy)
}

#[inline(always)]
fn world_fog_vis(wx: i32, wy: i32, fog_of_war: bool, fog_vis: &[u8]) -> u8 {
    if !fog_of_war || fog_vis.len() < MAP_TILES {
        return 2;
    }
    let tx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
    let ty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
    fog_vis[ty * MAP_W + tx]
}

/// Probe center + 8 perimeter points at `r + 16 px` so tactical smoke screens never self-cull under FOW!
fn smoke_fog_tier(wx: i32, wy: i32, r: i32, fog_of_war: bool, fog_vis: &[u8]) -> u8 {
    if !fog_of_war || fog_vis.len() < MAP_TILES {
        return 2;
    }
    let mut best = 0u8;
    let probe_r = r + 16;
    let diag = (probe_r * 707) / 1000;
    let probes = [
        (0, 0),
        (probe_r, 0),
        (-probe_r, 0),
        (0, probe_r),
        (0, -probe_r),
        (diag, diag),
        (-diag, diag),
        (diag, -diag),
        (-diag, -diag),
    ];
    for &(ox, oy) in &probes {
        let ptx = ((wx + ox) / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
        let pty = ((wy + oy) / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
        let v = fog_vis[pty * MAP_W + ptx];
        if v > best {
            best = v;
        }
        if best == 2 {
            break;
        }
    }
    best
}

/// Measure how deeply world position `(wx, wy)` is embedded inside active tactical smoke clouds
/// (`s_active`), burning wreck smoke columns (`w_active && w_smoke_ttl > 0`), or fire smoke plumes
/// (`f_active`). Returns a smooth optical immersion factor in `0.0..=1.0`.
pub fn explosion_in_smoke_factor(s: &SimState, wx: i32, wy: i32) -> f32 {
    let mut density = 0.0f32;

    // 1. Tactical smoke screens & collapse dust clouds
    if s.smoke_alive > 0 {
        for k in 0..MAX_SMOKES {
            if s.s_active[k] == 0 {
                continue;
            }
            let ttl = s.s_ttl[k] as i32;
            if ttl <= 0 {
                continue;
            }
            let sx = s.s_x[k] >> FP_SHIFT;
            let sy = s.s_y[k] >> FP_SHIFT;
            let r = (s.s_radius[k] as i32).max(20);
            let is_collapse_soot = r <= 44;
            let max_ttl = if is_collapse_soot { 110 } else { 320 };
            let age = (max_ttl - ttl).max(0);
            let grow = if age < 14 {
                0.42 + (age as f32) * (0.58 / 14.0)
            } else {
                1.0
            };
            let eff_r = (r as f32) * grow * 1.16;
            let dx = (wx - sx) as f32;
            let dy = (wy - sy) as f32;
            let d2 = dx * dx + dy * dy;
            if d2 < eff_r * eff_r {
                let fade_out = if ttl < 55 {
                    ((ttl as f32) * (1.0 / 55.0)).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let d = d2.sqrt();
                let c = ((1.0 - (d / eff_r).powf(1.35)) * fade_out * 1.30).clamp(0.0, 1.0);
                density = 1.0 - (1.0 - density) * (1.0 - c);
                if density >= 0.995 {
                    return 1.0;
                }
            }
        }
    }

    // 2. Burning vehicle wreck oily smoke columns
    for k in 0..MAX_WRECKS {
        if s.w_active[k] == 0 || s.w_smoke_ttl[k] <= 0 {
            continue;
        }
        let sx = s.w_x[k] >> FP_SHIFT;
        let sy = s.w_y[k] >> FP_SHIFT;
        let w_def = &UNIT_DEFS[(s.w_unit_type[k] as usize).min(NUM_UNIT_TYPES - 1)];
        let is_big = w_def.move_class == MOVE_WALKER || w_def.is_supply;
        let eff_r = if is_big { 44.0f32 } else { 36.0f32 };
        let dx0 = (wx - sx) as f32;
        let dy0 = (wy - sy) as f32;
        let dx1 = (wx - (sx + 10)) as f32;
        let dy1 = (wy - (sy - 5)) as f32;
        let d2 = (dx0 * dx0 + dy0 * dy0).min(dx1 * dx1 + dy1 * dy1);
        if d2 < eff_r * eff_r {
            let fade = ((s.w_smoke_ttl[k] as f32) * (1.0 / 140.0)).clamp(0.0, 1.0);
            let d = d2.sqrt();
            let c = ((1.0 - d / eff_r) * fade * 0.90).clamp(0.0, 0.85);
            density = 1.0 - (1.0 - density) * (1.0 - c);
            if density >= 0.995 {
                return 1.0;
            }
        }
    }

    // 3. Active fire soot plumes
    for k in 0..MAX_FIRES {
        if s.f_active[k] == 0 {
            continue;
        }
        let sx = s.f_x[k] >> FP_SHIFT;
        let sy = s.f_y[k] >> FP_SHIFT;
        let eff_r = ((s.f_radius[k] as f32).max(18.0)) * 1.35;
        let dx = (wx - sx) as f32;
        let dy = (wy - sy) as f32;
        let d2 = dx * dx + dy * dy;
        if d2 < eff_r * eff_r {
            let fade = ((s.f_ttl[k] as f32) * (1.0 / 36.0)).clamp(0.25, 1.0);
            let d = d2.sqrt();
            let c = ((1.0 - d / eff_r) * fade * 0.80).clamp(0.0, 0.78);
            density = 1.0 - (1.0 - density) * (1.0 - c);
            if density >= 0.995 {
                return 1.0;
            }
        }
    }

    density.clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
struct BlastLight {
    wx: i32,
    wy: i32,
    wz: i32,
    sx: f32,
    sy: f32,
    inv_radius: f32,
    radius_sq: f32,
    power: f32,
}

#[derive(Clone, Copy)]
enum VolItem {
    SmokePuff {
        sx: i32,
        sy: i32,
        scale: f32,
        variant: u8,
        alpha: u16,
        dark_soot: bool,
        lit_amt: f32,
        light_dir_x: f32,
        light_dir_y: f32,
    },
    Explosion {
        wx: i32,
        wy: i32,
        wz: i32,
        sx: i32,
        sy: i32,
        scale: f32,
        frame_idx: u8,
        flip_x: bool,
        in_smoke: f32,
    },
}

#[derive(Clone, Copy)]
struct DepthVolItem {
    depth: i32,
    y_min: i16,
    y_max: i16,
    item: VolItem,
}

#[inline]
fn eval_puff_lighting(
    pwx: i32,
    pwy: i32,
    pz: i32,
    puff_sx: i32,
    puff_sy: i32,
    lights: &[BlastLight],
) -> (f32, f32, f32) {
    if lights.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mut lit_acc = 0.0f32;
    let mut dir_x_acc = 0.0f32;
    let mut dir_y_acc = 0.0f32;
    let psx_f = puff_sx as f32;
    let psy_f = puff_sy as f32;
    for l in lights {
        let dx = (pwx - l.wx) as f32;
        let dy = (pwy - l.wy) as f32;
        let dz = ((pz - l.wz) as f32) * 0.65;
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 < l.radius_sq {
            let d = d2.sqrt();
            let atten = (1.0 - d * l.inv_radius).powf(1.30);
            let contrib = (atten * l.power).clamp(0.0, 1.0);
            let sdx = l.sx - psx_f;
            let sdy = l.sy - psy_f;
            let slen2 = sdx * sdx + sdy * sdy;
            if slen2 > 1.0 {
                let inv_slen = 1.0 / slen2.sqrt();
                dir_x_acc += sdx * inv_slen * contrib;
                dir_y_acc += sdy * inv_slen * contrib;
            }
            lit_acc = 1.0 - (1.0 - lit_acc) * (1.0 - contrib);
        }
    }
    if lit_acc <= 0.01 {
        return (0.0, 0.0, 0.0);
    }
    let dlen2 = dir_x_acc * dir_x_acc + dir_y_acc * dir_y_acc;
    if dlen2 > 1e-8 {
        let inv_dlen = 1.0 / dlen2.sqrt();
        (lit_acc.clamp(0.0, 1.0), dir_x_acc * inv_dlen, dir_y_acc * inv_dlen)
    } else {
        (lit_acc.clamp(0.0, 1.0), 0.0, 0.0)
    }
}

/// Blit a volumetric smoke puff illuminated from within by nearby igniting explosions!
/// Uses precomputed X-LUTs (ZERO per-pixel integer division!), `sp.row_bounds` span skipping,
/// SWAR alpha blending, and strip-offset support for multi-core parallel strips!
#[allow(clippy::too_many_arguments)]
fn blit_alpha_sprite_lit_strip(
    fb: &mut [u32],
    fb_w: usize,
    y_off: i32,
    clip_y0: i32,
    clip_y1: i32,
    sp: &Sprite,
    dst_ax: i32,
    dst_ay: i32,
    scale: f32,
    global_alpha: u32,
    dark_soot: bool,
    lit_amt: f32,
    light_dir_x: f32,
    light_dir_y: f32,
) {
    let lit_i = (lit_amt.clamp(0.0, 1.0) * 256.0).round() as i32;
    if lit_i <= 2 {
        PixelRenderer::blit_alpha_sprite_ex_strip(
            fb, fb_w, y_off, clip_y0, clip_y1, sp, dst_ax, dst_ay, scale, global_alpha, false,
        );
        return;
    }
    if global_alpha < 4 || scale <= 0.05 || fb_w == 0 || sp.w == 0 || sp.h == 0 {
        return;
    }
    let dw = ((sp.w as f32) * scale).round() as i32;
    let dh = ((sp.h as f32) * scale).round() as i32;
    if dw <= 0 || dh <= 0 {
        return;
    }
    let x0 = dst_ax - ((sp.anchor_x as f32) * scale).round() as i32;
    let y0 = dst_ay - ((sp.anchor_y as f32) * scale).round() as i32;

    let py_start = y0.max(clip_y0);
    let py_end = (y0 + dh).min(clip_y1);
    let px_start = x0.max(0);
    let px_end = (x0 + dw).min(fb_w as i32);
    if py_start >= py_end || px_start >= px_end {
        return;
    }

    let step_fp = (65536.0 / scale).round().max(1.0) as i32;
    let max_sy = (sp.h - 1) as i32;
    let half_w = ((sp.w as i32) / 2).max(1);
    let half_h = ((sp.h as i32) / 2).max(1);
    let dir_xi = (light_dir_x * 128.0).round() as i32;
    let dir_yi = (light_dir_y * 128.0).round() as i32;
    let mix_scale = if dark_soot { 228u32 } else { 242u32 };
    let lift_scale = if dark_soot { 42u32 } else { 58u32 };
    let has_bounds = sp.row_bounds.len() == sp.h;

    // Precompute per-source-column `u_dot[sx]` & `u2[sx]` ONCE (eliminates per-pixel idiv + 2 imuls!)
    let mut u_dot_lut = [0i32; 128];
    let mut u2_lut = [0i32; 128];
    let lut_w = sp.w.min(128);
    if half_w == 32 {
        for sx in 0..lut_w {
            let u_i = ((sx as i32) - 32) << 3;
            u_dot_lut[sx] = u_i * dir_xi;
            u2_lut[sx] = u_i * u_i;
        }
    } else {
        for sx in 0..lut_w {
            let u_i = (((sx as i32) - half_w) * 256) / half_w;
            u_dot_lut[sx] = u_i * dir_xi;
            u2_lut[sx] = u_i * u_i;
        }
    }
    let use_lut = sp.w <= 128;

    let mut sy_fp = (py_start - y0) * step_fp;
    let step_u = step_fp as u32;
    let max_sx_u = sp.w - 1;

    // Quake trick: when upscaling (`scale >= 0.85`) 64x64 puffs, cache the shaded texels of each
    // unique source row `sy` in a 256-byte L1 stack array! Eliminates 2x-5x redundant per-pixel
    // lighting math across repeated source columns & repeated scanlines (100% bit-exact!).
    if scale >= 0.85 && sp.w <= 64 {
        let mut lit_row = [0u32; 64];
        let mut prev_sy = usize::MAX;

        for py in py_start..py_end {
            let sy = ((sy_fp >> 16).min(max_sy)) as usize;
            sy_fp += step_fp;
            let (bx0_u, bx1_u, rx0, rx1) = if has_bounds {
                let (bx0, bx1) = sp.row_bounds[sy];
                if bx0 >= bx1 {
                    continue;
                }
                let a = (x0 + ((bx0 as f32) * scale).floor() as i32 - 1).max(px_start);
                let b = (x0 + ((bx1 as f32) * scale).ceil() as i32 + 1).min(px_end);
                if a >= b {
                    continue;
                }
                (bx0 as usize, bx1 as usize, a, b)
            } else {
                (0usize, sp.w, px_start, px_end)
            };

            if sy != prev_sy {
                prev_sy = sy;
                let srow = &sp.pixels[(sy * sp.w)..((sy + 1) * sp.w)];
                let v_i = if half_h == 32 {
                    ((sy as i32) - 32) << 3
                } else {
                    (((sy as i32) - half_h) * 256) / half_h
                };
                let v_dot = v_i * dir_yi;
                let v2 = v_i * v_i;
                let s_lo = ((((rx0 - x0) * step_fp) >> 16) as usize).min(max_sx_u);
                let s_hi = ((((rx1 - 1 - x0) * step_fp) >> 16) as usize).min(max_sx_u) + 1;
                let fill_lo = s_lo.max(bx0_u).min(s_hi);
                let fill_hi = s_hi.min(bx1_u).max(fill_lo);
                if s_lo < fill_lo {
                    lit_row[s_lo..fill_lo].fill(0);
                }
                if fill_hi < s_hi {
                    lit_row[fill_hi..s_hi].fill(0);
                }
                for sx in fill_lo..fill_hi {
                    let p = srow[sx];
                    let sa = p >> 24;
                    if sa < 6 {
                        lit_row[sx] = 0;
                        continue;
                    }
                    let eff_a = (sa * global_alpha) >> 8;
                    if eff_a < 4 {
                        lit_row[sx] = 0;
                        continue;
                    }
                    let sr = (p >> 16) & 0xff;
                    let sg = (p >> 8) & 0xff;
                    let sb = p & 0xff;
                    let luma = (sr * 77 + sg * 150 + sb * 29) >> 8;
                    let dot_i = ((u_dot_lut[sx] + v_dot) >> 8).clamp(-128, 128);
                    let r2_i = ((u2_lut[sx] + v2) >> 10).min(128) as u32;
                    let facing = (212 + ((dot_i * 88) >> 7)).clamp(124, 300);
                    let k = (((lit_i * facing) >> 8).clamp(0, 256)) as u32;
                    let rim = (255u32.saturating_sub(sa) + r2_i).min(255);
                    let hi = ((luma * 188 + rim * 96) >> 8).min(255);
                    let glow_g = (102 + ((hi * 116) >> 8)).min(230);
                    let glow_b = (22 + ((hi * 118) >> 8)).min(150);
                    let w = (k * mix_scale) >> 8;
                    let inv_w = 256 - w;
                    let boost = (k * lift_scale) >> 8;
                    let nr = (((sr * inv_w + 255 * w) >> 8) + boost).min(255);
                    let ng = (((sg * inv_w + glow_g * w) >> 8) + ((boost * 165) >> 8)).min(255);
                    let nb = (((sb * inv_w + glow_b * w) >> 8) + ((boost * 68) >> 8)).min(255);
                    lit_row[sx] = (eff_a.min(255) << 24) | (nr << 16) | (ng << 8) | nb;
                }
            }

            let drow = ((py - y_off) as usize) * fb_w;
            let dst_slice = &mut fb[(drow + rx0 as usize)..(drow + rx1 as usize)];
            let mut sx_fp = ((rx0 - x0) * step_fp) as u32;
            for dst in dst_slice {
                let sx = ((sx_fp >> 16) as usize).min(max_sx_u);
                sx_fp += step_u;
                let lp = lit_row[sx];
                if lp != 0 {
                    *dst = blend_alpha(*dst, lp & 0x00ff_ffff, lp >> 24);
                }
            }
        }
        return;
    }

    for py in py_start..py_end {
        let sy = ((sy_fp >> 16).min(max_sy)) as usize;
        sy_fp += step_fp;
        let (rx0, rx1) = if has_bounds {
            let (bx0, bx1) = sp.row_bounds[sy];
            if bx0 >= bx1 {
                continue;
            }
            let a = (x0 + ((bx0 as f32) * scale).floor() as i32 - 1).max(px_start);
            let b = (x0 + ((bx1 as f32) * scale).ceil() as i32 + 1).min(px_end);
            if a >= b {
                continue;
            }
            (a, b)
        } else {
            (px_start, px_end)
        };

        let srow = &sp.pixels[(sy * sp.w)..((sy + 1) * sp.w)];
        let drow = ((py - y_off) as usize) * fb_w;
        let dst_slice = &mut fb[(drow + rx0 as usize)..(drow + rx1 as usize)];
        let v_i = if half_h == 32 {
            ((sy as i32) - 32) << 3
        } else {
            (((sy as i32) - half_h) * 256) / half_h
        };
        let v_dot = v_i * dir_yi;
        let v2 = v_i * v_i;
        let mut sx_fp = ((rx0 - x0) * step_fp) as u32;

        for dst in dst_slice {
            let sx = ((sx_fp >> 16) as usize).min(max_sx_u);
            sx_fp += step_u;
            let p = srow[sx];
            let sa = p >> 24;
            if sa < 6 {
                continue;
            }
            let eff_a = (sa * global_alpha) >> 8;
            if eff_a < 4 {
                continue;
            }

            let sr = (p >> 16) & 0xff;
            let sg = (p >> 8) & 0xff;
            let sb = p & 0xff;
            let luma = (sr * 77 + sg * 150 + sb * 29) >> 8;

            let (u_dot, u2) = if use_lut {
                (u_dot_lut[sx], u2_lut[sx])
            } else {
                let u_i = (((sx as i32) - half_w) * 256) / half_w;
                (u_i * dir_xi, u_i * u_i)
            };
            let dot_i = ((u_dot + v_dot) >> 8).clamp(-128, 128);
            let r2_i = ((u2 + v2) >> 10).min(128) as u32;
            let facing = (212 + ((dot_i * 88) >> 7)).clamp(124, 300);
            let k = (((lit_i * facing) >> 8).clamp(0, 256)) as u32;

            let rim = (255u32.saturating_sub(sa) + r2_i).min(255);
            let hi = ((luma * 188 + rim * 96) >> 8).min(255);
            let glow_g = (102 + ((hi * 116) >> 8)).min(230);
            let glow_b = (22 + ((hi * 118) >> 8)).min(150);

            let w = (k * mix_scale) >> 8;
            let inv_w = 256 - w;
            let boost = (k * lift_scale) >> 8;

            let nr = (((sr * inv_w + 255 * w) >> 8) + boost).min(255);
            let ng = (((sg * inv_w + glow_g * w) >> 8) + ((boost * 165) >> 8)).min(255);
            let nb = (((sb * inv_w + glow_b * w) >> 8) + ((boost * 68) >> 8)).min(255);
            let lit_rgb = (nr << 16) | (ng << 8) | nb;

            *dst = blend_alpha(*dst, lit_rgb, eff_a.min(255));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rect_alpha_strip(
    fb: &mut [u32],
    fb_w: usize,
    y_off: i32,
    clip_y0: i32,
    clip_y1: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    col: u32,
    alpha: u32,
) {
    if alpha < 3 || w <= 0 || h <= 0 || fb_w == 0 {
        return;
    }
    let x0 = x.max(0) as usize;
    let x1 = (x + w).min(fb_w as i32).max(0) as usize;
    let y0 = y.max(clip_y0);
    let y1 = (y + h).min(clip_y1);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let inv = 256 - alpha;
    let src_rb_a = (col & 0x00FF_00FF) * alpha;
    let src_g_a = (col & 0x0000_FF00) * alpha;
    for py in y0..y1 {
        let off = ((py - y_off) as usize) * fb_w;
        for dst in &mut fb[(off + x0)..(off + x1)] {
            *dst = blend_alpha_prescaled(*dst, inv, src_rb_a, src_g_a);
        }
    }
}

/// Render ALL volumetric smoke screens, fire soot plumes, burning vehicle wreck smoke columns,
/// and active HE explosions in ONE unified 3D isometric depth-sorted pass with dynamic internal
/// thundercloud illumination and dedicated diffused in-smoke blast rendering!
#[allow(clippy::too_many_arguments)]
pub fn render_volumetric_smoke_and_explosions(
    fb: &mut [u32],
    fb_w: usize,
    map_y0: i32,
    map_y1: i32,
    cam_x: f32,
    cam_y: f32,
    zoom: f32,
    s: &SimState,
    tick: i32,
    atlas: &SpriteAtlas,
    explosions: &[ActiveExplosion],
    fog_of_war: bool,
    fog_vis: &[u8],
) {
    if fb_w == 0 || map_y1 <= map_y0 {
        return;
    }
    let fb_h = (fb.len() / fb_w) as i32;
    let y_min_vp = map_y0.max(0);
    let y_max_vp = map_y1.min(fb_h);
    if y_min_vp >= y_max_vp {
        return;
    }
    let fw_i = fb_w as i32;
    let t_sec = (tick as f32) * 0.05;

    let mut items: Vec<DepthVolItem> = Vec::with_capacity(160);
    let mut blast_lights: Vec<BlastLight> = Vec::with_capacity(explosions.len().min(32));
    let mut grenade_flashes: Vec<(i32, i32, i32, u32, bool)> = Vec::new();

    // ------------------------------------------------------------------------
    // 1. Collect Active Explosions (strictly FOW-gated vis >= 2) & Build Internal Blast Lights!
    // ------------------------------------------------------------------------
    const FLASH_CURVE: [f32; 7] = [1.00, 0.94, 0.82, 0.66, 0.48, 0.30, 0.16];
    for ex in explosions {
        if ex.age < 0 || ex.age >= ex.max_age {
            continue;
        }
        if fog_of_war && world_fog_vis(ex.wx, ex.wy, fog_of_war, fog_vis) < 2 {
            continue;
        }
        let frac = (ex.age as f32) / (ex.max_age.max(1) as f32);
        let frame_idx = ((frac.powf(0.68) * 12.0).floor() as usize).min(11);
        let (sx, sy) = world3_to_fb(ex.wx, ex.wy, ex.wz, cam_x, cam_y, zoom, map_y0);
        let in_smoke = explosion_in_smoke_factor(s, ex.wx, ex.wy);

        if frame_idx <= 6 {
            let base_pow = FLASH_CURVE[frame_idx];
            let scatter_boost = 0.88 + in_smoke * 0.32;
            let power = (base_pow * scatter_boost * (0.82 + 0.22 * ex.scale.clamp(0.5, 1.5))).clamp(0.0, 1.0);
            let radius = (115.0 * (0.86 + 0.18 * ex.scale.clamp(0.5, 1.5))).max(115.0);
            blast_lights.push(BlastLight {
                wx: ex.wx,
                wy: ex.wy,
                wz: ex.wz + 14,
                sx: sx as f32,
                sy: sy as f32,
                inv_radius: 1.0 / radius,
                radius_sq: radius * radius,
                power,
            });
        }

        let ex_scale = zoom * ex.scale;
        let cull = (78.0 * ex_scale).max(48.0) as i32;
        if sx < -cull || sx > fw_i + cull || sy < y_min_vp - cull || sy > y_max_vp + cull {
            continue;
        }

        let ez = world_elev_z(s, ex.wx, ex.wy);
        let depth = ex.wx + ex.wy + (ex.wz - ez) / 2;

        // Exact conservative vertical screen bounds for horizontal-strip culling
        let (iy0, iy1) = if in_smoke >= 0.25 {
            let smk_sp = &atlas.in_smoke_blast_frames[frame_idx];
            let smk_scale = ex_scale * (1.04 + in_smoke * 0.16);
            let sy0 = sy - ((smk_sp.anchor_y as f32) * smk_scale).round() as i32;
            let sy1 = sy0 + ((smk_sp.h as f32) * smk_scale).round() as i32;
            let flash_ry = ((66.0 * ex.scale) * 0.72 * zoom).ceil() as i32 + (3.0 * zoom).ceil() as i32;
            (sy0.min(sy - flash_ry) - 4, sy1.max(sy + flash_ry) + 4)
        } else {
            let sp = &atlas.explosion_frames[frame_idx];
            let sy0 = sy - ((sp.anchor_y as f32) * ex_scale).round() as i32;
            let sy1 = sy0 + ((sp.h as f32) * ex_scale).round() as i32;
            let flash_ry = ((48.0 * ex.scale) * 0.72 * zoom).ceil() as i32 + (3.0 * zoom).ceil() as i32;
            (sy0.min(sy - flash_ry) - 4, sy1.max(sy + flash_ry) + 4)
        };

        items.push(DepthVolItem {
            depth,
            y_min: iy0.clamp(-32000, 32000) as i16,
            y_max: iy1.clamp(-32000, 32000) as i16,
            item: VolItem::Explosion {
                wx: ex.wx,
                wy: ex.wy,
                wz: ex.wz,
                sx,
                sy,
                scale: ex.scale,
                frame_idx: frame_idx as u8,
                flip_x: ex.flip_x,
                in_smoke,
            },
        });
    }

    // ------------------------------------------------------------------------
    // 2. Collect 18 Layered 3D Billows per Active Tactical Smoke Screen / Collapse Plume
    // ------------------------------------------------------------------------
    if s.smoke_alive > 0 {
        for k in 0..MAX_SMOKES {
            if s.s_active[k] == 0 {
                continue;
            }
            let ttl = s.s_ttl[k] as i32;
            if ttl <= 0 {
                continue;
            }
            let wx = s.s_x[k] >> FP_SHIFT;
            let wy = s.s_y[k] >> FP_SHIFT;
            let r = (s.s_radius[k] as i32).max(20);
            let ez = world_elev_z(s, wx, wy);
            let (csx, csy) = world3_to_fb(wx, wy, ez, cam_x, cam_y, zoom, map_y0);
            let cull = ((r as f32) * 2.2 * zoom) as i32 + 48;
            if csx < -cull || csx > fw_i + cull || csy < y_min_vp - cull || csy > y_max_vp + cull {
                continue;
            }
            let fog_tier = smoke_fog_tier(wx, wy, r, fog_of_war, fog_vis);
            if fog_tier == 0 {
                continue;
            }
            let is_collapse_soot = r <= 44;
            let max_ttl = if is_collapse_soot { 110 } else { 320 };
            let age = (max_ttl - ttl).max(0);

            let grow = if age < 14 {
                0.42 + (age as f32) * (0.58 / 14.0)
            } else {
                1.0
            };
            let fade_out = if ttl < 55 {
                ((ttl as f32) * (1.0 / 55.0)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let fog_mul = if fog_tier == 1 { 0.56f32 } else { 1.0f32 };
            let master_a = (fade_out * fog_mul * if is_collapse_soot { 242.0 } else { 255.0 }).round() as u32;
            if master_a < 8 {
                continue;
            }

            let wind_x = (t_sec * 1.4 + (k as f32) * 0.7).sin() * 4.5;
            let wind_y = (t_sec * 1.1 + (k as f32) * 1.3).cos() * 3.0;
            let base_scale = zoom * grow * ((r as f32) * (1.0 / 54.0));

            for p in 0..18usize {
                let tier = if p < 8 { 0 } else if p < 14 { 1 } else { 2 };
                let base_ang = (p as f32) * 2.399_963 + (k as f32) * 1.17;
                let swirl = base_ang
                    + t_sec * (0.16 + (tier as f32) * 0.07) * if (p & 1) == 0 { 1.0 } else { -1.0 };
                let rad_frac = match tier {
                    0 => 0.62 + (((p * 17 + k * 7) % 10) as f32) * 0.026,
                    1 => 0.34 + (((p * 13 + k * 5) % 10) as f32) * 0.024,
                    _ => 0.14 + (((p * 11 + k * 3) % 10) as f32) * 0.018,
                };
                let pr = (r as f32) * grow * rad_frac;
                let (sw_sin, sw_cos) = swirl.sin_cos();
                let wind_mul = tier as f32 + 0.4;
                let pwx = wx + (sw_cos * pr + wind_x * wind_mul).round() as i32;
                let pwy = wy + (sw_sin * pr + wind_y * wind_mul).round() as i32;
                let bob = ((t_sec * 1.6 + (p as f32) * 0.9).sin() * 3.2).round() as i32;
                let pz = ez
                    + match tier {
                        0 => 7 + bob / 2,
                        1 => 19 + bob,
                        _ => 33 + bob + (age.min(24) / 4),
                    };
                let puff_scale = base_scale
                    * match tier {
                        0 => 1.04 + ((p & 1) as f32) * 0.16,
                        1 => 1.18 + ((p & 1) as f32) * 0.18,
                        _ => 1.02 + ((p & 1) as f32) * 0.20,
                    };
                let (psx, psy) = world3_to_fb(pwx, pwy, pz, cam_x, cam_y, zoom, map_y0);
                let variant = (p + k * 3) % 6;
                let sp = if is_collapse_soot {
                    &atlas.dark_smoke_puffs[variant % 4]
                } else {
                    &atlas.smoke_puffs[variant]
                };
                let dw = ((sp.w as f32) * puff_scale).round() as i32;
                let dh = ((sp.h as f32) * puff_scale).round() as i32;
                let x0 = psx - ((sp.anchor_x as f32) * puff_scale).round() as i32;
                let y0 = psy - ((sp.anchor_y as f32) * puff_scale).round() as i32;
                if x0 + dw <= 0 || x0 >= fw_i || y0 + dh <= y_min_vp || y0 >= y_max_vp {
                    continue;
                }
                let puff_a = match tier {
                    0 => (master_a * 232) >> 8,
                    1 => master_a,
                    _ => (master_a * 244) >> 8,
                };
                let (lit_amt, light_dir_x, light_dir_y) =
                    eval_puff_lighting(pwx, pwy, pz, psx, psy, &blast_lights);
                let depth = pwx + pwy + (pz - ez) / 2;
                items.push(DepthVolItem {
                    depth,
                    y_min: (y0 - 2).clamp(-32000, 32000) as i16,
                    y_max: (y0 + dh + 2).clamp(-32000, 32000) as i16,
                    item: VolItem::SmokePuff {
                        sx: psx,
                        sy: psy,
                        scale: puff_scale,
                        variant: variant as u8,
                        alpha: puff_a as u16,
                        dark_soot: is_collapse_soot,
                        lit_amt,
                        light_dir_x,
                        light_dir_y,
                    },
                });
            }

            if age < 10 {
                let flash_a = ((10 - age) as u32) * 20;
                grenade_flashes.push((wx, wy, ez + 10, flash_a, is_collapse_soot));
            }
        }
    }

    // ------------------------------------------------------------------------
    // 3. Collect 5 Rising Volumetric Dark-Soot Billows per Active Fire
    // ------------------------------------------------------------------------
    let fire_cull = (96.0 * zoom) as i32 + 48;
    for k in 0..MAX_FIRES {
        if s.f_active[k] == 0 {
            continue;
        }
        let wx = s.f_x[k] >> FP_SHIFT;
        let wy = s.f_y[k] >> FP_SHIFT;
        let ez = world_elev_z(s, wx, wy);
        let (fsx, fsy) = world3_to_fb(wx, wy, ez + 26, cam_x, cam_y, zoom, map_y0);
        if fsx < -fire_cull || fsx > fw_i + fire_cull || fsy < y_min_vp - fire_cull || fsy > y_max_vp + fire_cull {
            continue;
        }
        let mut fog_tier = 2u8;
        if fog_of_war && fog_vis.len() >= MAP_TILES {
            let tx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1);
            let ty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1);
            let mut best = 0u8;
            for (ox, oy) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
                let nx = (tx + ox).clamp(0, MAP_W as i32 - 1) as usize;
                let ny = (ty + oy).clamp(0, MAP_H as i32 - 1) as usize;
                let v = fog_vis[ny * MAP_W + nx];
                if v > best {
                    best = v;
                }
                if best == 2 {
                    break;
                }
            }
            if best == 0 {
                continue;
            }
            fog_tier = best;
        }
        let fog_mul = if fog_tier == 1 { 0.55f32 } else { 1.0f32 };
        let is_small_flare = s.f_radius[k] <= 16;
        let n_puffs: usize = if is_small_flare { 2 } else { 5 };
        // Rising soot plume grows upward over ~45 sim ticks instead of popping 50px high on ignition tick 0!
        let max_phase = if s.f_age[k] == 0 && s.f_ttl[k] <= 120 {
            1.0f32
        } else {
            ((s.f_age[k] as f32) / 45.0).clamp(0.0, 1.0)
        };
        let ttl_mul = ((s.f_ttl[k] as f32) / 28.0).clamp(0.25, 1.0);
        for p in 0..n_puffs {
            let phase = ((tick as usize + k * 11 + p * 12) % 60) as f32 * (1.0 / 60.0);
            if phase > max_phase {
                continue;
            }
            let height_scale = if is_small_flare { 22.0 } else { 48.0 };
            let drift_x = (phase * 18.0 + (phase * std::f32::consts::TAU + p as f32).sin() * 3.0) as i32;
            let drift_y = (-phase * 10.0) as i32;
            let pwx = wx + drift_x;
            let pwy = wy + drift_y;
            let pz = ez + 10 + (phase * height_scale) as i32;
            let sc = zoom * (if is_small_flare { 0.28 + phase * 0.34 } else { 0.42 + phase * 0.58 });
            let a = ((1.0 - phase * 0.85) * (if is_small_flare { 135.0 } else { 220.0 }) * fog_mul * ttl_mul).round() as u32;
            if a < 8 {
                continue;
            }
            let (psx, psy) = world3_to_fb(pwx, pwy, pz, cam_x, cam_y, zoom, map_y0);
            let variant = (k + p) % 4;
            let sp = &atlas.dark_smoke_puffs[variant];
            let dw = ((sp.w as f32) * sc).round() as i32;
            let dh = ((sp.h as f32) * sc).round() as i32;
            let x0 = psx - ((sp.anchor_x as f32) * sc).round() as i32;
            let y0 = psy - ((sp.anchor_y as f32) * sc).round() as i32;
            if x0 + dw <= 0 || x0 >= fw_i || y0 + dh <= y_min_vp || y0 >= y_max_vp {
                continue;
            }
            let (lit_amt, light_dir_x, light_dir_y) =
                eval_puff_lighting(pwx, pwy, pz, psx, psy, &blast_lights);
            let depth = pwx + pwy + (pz - ez) / 2;
            items.push(DepthVolItem {
                depth,
                y_min: (y0 - 2).clamp(-32000, 32000) as i16,
                y_max: (y0 + dh + 2).clamp(-32000, 32000) as i16,
                item: VolItem::SmokePuff {
                    sx: psx,
                    sy: psy,
                    scale: sc,
                    variant: variant as u8,
                    alpha: a as u16,
                    dark_soot: true,
                    lit_amt,
                    light_dir_x,
                    light_dir_y,
                },
            });
        }
    }

    // ------------------------------------------------------------------------
    // 4. Collect 4..6 Towering Oily Dark-Smoke Plumes Rising from Burning Wrecks
    // ------------------------------------------------------------------------
    let wreck_cull = (110.0 * zoom) as i32 + 48;
    for k in 0..MAX_WRECKS {
        if s.w_active[k] == 0 || s.w_smoke_ttl[k] <= 0 {
            continue;
        }
        let wx = s.w_x[k] >> FP_SHIFT;
        let wy = s.w_y[k] >> FP_SHIFT;
        let ez = world_elev_z(s, wx, wy);
        let (csx, csy) = world3_to_fb(wx, wy, ez + 28, cam_x, cam_y, zoom, map_y0);
        if csx < -wreck_cull || csx > fw_i + wreck_cull || csy < y_min_vp - wreck_cull || csy > y_max_vp + wreck_cull {
            continue;
        }
        let fog_tier = world_fog_vis(wx, wy, fog_of_war, fog_vis);
        if fog_tier == 0 {
            continue;
        }

        let smoke_ttl = s.w_smoke_ttl[k] as f32;
        let fade = (smoke_ttl * (1.0 / 140.0)).clamp(0.0, 1.0);
        let fog_mul = if fog_tier == 1 { 0.52f32 } else { 1.0f32 };
        let w_def = &UNIT_DEFS[(s.w_unit_type[k] as usize).min(NUM_UNIT_TYPES - 1)];
        let is_walker = w_def.move_class == MOVE_WALKER;
        let is_big = is_walker || w_def.is_supply;
        let still_burning = s.w_burn_ttl[k] > 0;
        let n_puffs = if still_burning { 6usize } else { 4usize };
        let base_z = if is_walker { 7 } else { 9 };
        let alpha_base = fade * fog_mul * if still_burning { 238.0 } else { 175.0 };

        for p in 0..n_puffs {
            let phase = ((tick as usize + k * 13 + p * (72 / n_puffs)) % 72) as f32 * (1.0 / 72.0);
            let drift_x = (phase * 26.0 + (phase * std::f32::consts::TAU + (k + p) as f32).sin() * 4.2) as i32;
            let drift_y = (-phase * 14.0 + (phase * 4.5 + p as f32).cos() * 2.5) as i32;
            let pwx = wx + drift_x;
            let pwy = wy + drift_y;
            let pz = ez + base_z + (phase * if is_big { 68.0 } else { 54.0 }) as i32;
            let sc = zoom
                * (if is_big { 0.44 } else { 0.36 }
                    + phase * if is_big { 0.72 } else { 0.56 });
            let a = ((1.0 - phase * 0.84) * alpha_base).round() as u32;
            if a < 10 {
                continue;
            }
            let (psx, psy) = world3_to_fb(pwx, pwy, pz, cam_x, cam_y, zoom, map_y0);
            let variant = (k + p) % 4;
            let sp = &atlas.dark_smoke_puffs[variant];
            let dw = ((sp.w as f32) * sc).round() as i32;
            let dh = ((sp.h as f32) * sc).round() as i32;
            let x0 = psx - ((sp.anchor_x as f32) * sc).round() as i32;
            let y0 = psy - ((sp.anchor_y as f32) * sc).round() as i32;
            if x0 + dw <= 0 || x0 >= fw_i || y0 + dh <= y_min_vp || y0 >= y_max_vp {
                continue;
            }
            let (lit_amt, light_dir_x, light_dir_y) =
                eval_puff_lighting(pwx, pwy, pz, psx, psy, &blast_lights);
            let depth = pwx + pwy + (pz - ez) / 2;
            items.push(DepthVolItem {
                depth,
                y_min: (y0 - 2).clamp(-32000, 32000) as i16,
                y_max: (y0 + dh + 2).clamp(-32000, 32000) as i16,
                item: VolItem::SmokePuff {
                    sx: psx,
                    sy: psy,
                    scale: sc,
                    variant: variant as u8,
                    alpha: a as u16,
                    dark_soot: true,
                    lit_amt,
                    light_dir_x,
                    light_dir_y,
                },
            });
        }
    }

    if items.is_empty() && grenade_flashes.is_empty() {
        return;
    }

    // ------------------------------------------------------------------------
    // 5. True Unified Back-to-Front Isometric 3D Depth Sort & Parallel Strip Render Pass!
    // ------------------------------------------------------------------------
    items.sort_unstable_by_key(|it| it.depth);

    let view_rows = (y_max_vp - y_min_vp) as usize;
    let n_strips = if items.len() >= 6 && fb_w * view_rows >= 200_000 { 16 } else { 1 };
    let items_ref = &items;
    let flashes_ref = &grenade_flashes;

    parallel_strips(fb, fb_w, y_min_vp as usize, y_max_vp as usize, n_strips, |strip, sy0, sy1| {
        let y_off = sy0 as i32;
        let clip_y0 = sy0 as i32;
        let clip_y1 = sy1 as i32;

        for entry in items_ref {
            if (entry.y_max as i32) < clip_y0 || (entry.y_min as i32) >= clip_y1 {
                continue;
            }
            match entry.item {
                VolItem::SmokePuff {
                    sx,
                    sy,
                    scale,
                    variant,
                    alpha,
                    dark_soot,
                    lit_amt,
                    light_dir_x,
                    light_dir_y,
                } => {
                    let v = variant as usize;
                    let sp = if dark_soot {
                        &atlas.dark_smoke_puffs[v % 4]
                    } else {
                        &atlas.smoke_puffs[v % 6]
                    };
                    if lit_amt > 0.01 {
                        blit_alpha_sprite_lit_strip(
                            strip,
                            fb_w,
                            y_off,
                            clip_y0,
                            clip_y1,
                            sp,
                            sx,
                            sy,
                            scale,
                            alpha as u32,
                            dark_soot,
                            lit_amt,
                            light_dir_x,
                            light_dir_y,
                        );
                    } else {
                        PixelRenderer::blit_alpha_sprite_ex_strip(
                            strip,
                            fb_w,
                            y_off,
                            clip_y0,
                            clip_y1,
                            sp,
                            sx,
                            sy,
                            scale,
                            alpha as u32,
                            false,
                        );
                    }
                }
                VolItem::Explosion {
                    wx,
                    wy,
                    wz,
                    sx,
                    sy,
                    scale,
                    frame_idx,
                    flip_x,
                    in_smoke,
                } => {
                    let fidx = frame_idx as usize;
                    let ex_scale = zoom * scale;
                    if in_smoke >= 0.25 {
                        if fidx <= 4 {
                            let damp = 1.0 - in_smoke * 0.48;
                            let flash_a = (((5 - fidx) as f32) * 18.0 * damp).round() as u32;
                            let flash_r = ((32.0 + (fidx as f32) * 8.0) * scale) as i32;
                            let f_col = if fidx <= 1 { 0xf59e4b } else { 0xb83816 };
                            PixelRenderer::draw_iso_world_circle_add_strip(
                                strip, fb_w, y_off, clip_y0, clip_y1, map_y0, cam_x, cam_y, zoom,
                                wx, wy, wz - 2, flash_r, f_col, flash_a,
                            );
                        }
                        if fidx <= 8 {
                            let core_a = (((1.0 - in_smoke * 0.72) * 150.0).round() as u32).clamp(28, 124);
                            let core_scale = ex_scale * (0.72 - in_smoke * 0.16);
                            let core_sp = &atlas.explosion_frames[fidx];
                            PixelRenderer::blit_alpha_sprite_ex_strip(
                                strip, fb_w, y_off, clip_y0, clip_y1,
                                core_sp, sx, sy, core_scale, core_a, flip_x,
                            );
                        }
                        let smk_sp = &atlas.in_smoke_blast_frames[fidx];
                        let smk_scale = ex_scale * (1.04 + in_smoke * 0.16);
                        let smk_a = ((0.76 + in_smoke * 0.24) * 255.0).round().clamp(160.0, 255.0) as u32;
                        PixelRenderer::blit_alpha_sprite_ex_strip(
                            strip, fb_w, y_off, clip_y0, clip_y1,
                            smk_sp, sx, sy, smk_scale, smk_a, flip_x,
                        );
                    } else {
                        if fidx <= 3 {
                            let flash_a = ((4 - fidx) as u32) * 24;
                            let flash_r = ((26.0 + (fidx as f32) * 7.0) * scale) as i32;
                            let f_col = if fidx == 0 { 0xf5d6ae } else { 0xc95a1e };
                            PixelRenderer::draw_iso_world_circle_add_strip(
                                strip, fb_w, y_off, clip_y0, clip_y1, map_y0, cam_x, cam_y, zoom,
                                wx, wy, wz - 2, flash_r, f_col, flash_a,
                            );
                        }
                        let sp = &atlas.explosion_frames[fidx];
                        PixelRenderer::blit_alpha_sprite_ex_strip(
                            strip, fb_w, y_off, clip_y0, clip_y1,
                            sp, sx, sy, ex_scale, 255, flip_x,
                        );
                    }
                }
            }
        }

        // 6. Warm Initial Smoke-Grenade Pop Flashes (ticks 0..9)
        for &(wx, wy, pz, flash_a, is_collapse_soot) in flashes_ref {
            let (cx, cy) = world3_to_fb(wx, wy, pz, cam_x, cam_y, zoom, map_y0);
            let fr = ((16.0 * zoom) as i32).max(4);
            let col = if is_collapse_soot { 0xf97316 } else { 0xfef9c3 };
            fill_rect_alpha_strip(
                strip, fb_w, y_off, clip_y0, clip_y1,
                cx - fr / 2, cy - fr / 2, fr, fr, col, flash_a,
            );
        }
    });
}
