// ============================================================================
// NEON ORDER (Rust) — 2x HI-RES Environmental Street Clutter & Nature Doodads
//
// Stamps 1,000+ crisp ink-outlined, 3D-shaded isometric micro-props directly
// into the 2x hi-res ground cache (`iso_ground_hi`) before 1x mipmapping:
//   - Warm Sodium-Amber Streetlamps + luminous golden light pools along curved
//     urban highways & bridge approaches (ZERO per-frame FPS overhead!)
//   - Concrete Jersey Barriers & Sandbag Barricades at urban chokepoints
//   - Parked Cyberpunk Sedans & Industrial Cargo Vans tucked along curbs/yards
//   - Corrugated Steel Shipping Containers & Supply Crates in foundry yards
//   - Mossy Fractured Boulders flanking hills, riverbanks & rocky River Fords
//   - Feathery Riverbank Reed & Cattail Clumps along natural country rivers
// ============================================================================

#![allow(dead_code)]

use crate::engine::maps::{map_district_theme, DistrictTheme, FeatureKind, RoadSpline, UrbanFeature};
use crate::engine::types::*;

#[inline(always)]
fn hash2u(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}

#[inline(always)]
fn put_hi(buf: &mut [u32], w: usize, h: usize, x: i32, y: i32, col: u32) {
    if x >= 0 && x < w as i32 && y >= 0 && y < h as i32 {
        buf[(y as usize) * w + (x as usize)] = col;
    }
}

#[inline(always)]
fn add_light_pixel(dst: u32, r_add: u32, g_add: u32, b_add: u32) -> u32 {
    let sum_rb = (dst & 0x00FF_00FF) + ((r_add << 16) | b_add);
    let ov_rb = sum_rb & 0x0100_0100;
    let sat_rb = (sum_rb | (ov_rb - (ov_rb >> 8))) & 0x00FF_00FF;
    let sum_g = (dst & 0x0000_FF00) + (g_add << 8);
    let ov_g = sum_g & 0x0001_0000;
    let sat_g = (sum_g | (ov_g - (ov_g >> 8))) & 0x0000_FF00;
    sat_rb | sat_g
}

#[inline(always)]
fn add_light_hi(buf: &mut [u32], w: usize, h: usize, x: i32, y: i32, r_add: u32, g_add: u32, b_add: u32) {
    if x < 0 || x >= w as i32 || y < 0 || y >= h as i32 { return; }
    let idx = (y as usize) * w + (x as usize);
    buf[idx] = add_light_pixel(buf[idx], r_add, g_add, b_add);
}

#[inline(always)]
fn sample_elev(grid: &[f32], wx: f32, wy: f32) -> f32 {
    let gx = (wx * (1.0 / 16.0) - 0.5).clamp(0.0, (MAP_W - 1) as f32 - 0.001);
    let gy = (wy * (1.0 / 16.0) - 0.5).clamp(0.0, (MAP_H - 1) as f32 - 0.001);
    let x0 = gx as usize;
    let y0 = gy as usize;
    let x1 = (x0 + 1).min(MAP_W - 1);
    let y1 = (y0 + 1).min(MAP_H - 1);
    let fx = gx - (x0 as f32);
    let fy = gy - (y0 as f32);
    let r0 = y0 * MAP_W;
    let r1 = y1 * MAP_W;
    let top = grid[r0 + x0] + (grid[r0 + x1] - grid[r0 + x0]) * fx;
    let bot = grid[r1 + x0] + (grid[r1 + x1] - grid[r1 + x0]) * fx;
    top + (bot - top) * fy
}

#[inline(always)]
fn world_to_hi(wx: f32, wy: f32, ez: f32, iso_ox: i32, iso_oy: i32) -> (i32, i32) {
    let ix = (wx - wy) + (iso_ox as f32);
    let iy = (wx + wy) * 0.5 + (iso_oy as f32) - ez;
    ((ix * 2.0).round() as i32, (iy * 2.0).round() as i32)
}

/// Soft isometric ground shadow ellipse in 2x hi-res space
fn draw_shadow_ell(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32, rx: i32, ry: i32, alpha: u32) {
    if rx <= 0 || ry <= 0 || alpha == 0 { return; }
    let y0 = (cy - ry).max(0);
    let y1 = (cy + ry).min(h as i32 - 1);
    if y0 > y1 { return; }
    let inv = 255 - alpha;
    let col_rb_a = (0x05070c & 0x00FF_00FF) * alpha;
    let col_g_a = (0x05070c & 0x0000_FF00) * alpha;
    let rx_f = rx as f32;
    let inv_ry2 = 1.0f32 / ((ry * ry) as f32);
    let w_i = w as i32;
    for py in y0..=y1 {
        let dy = (py - cy) as f32;
        let rem = 1.0 - dy * dy * inv_ry2;
        if rem < 0.0 { continue; }
        let dx_max = (rem.sqrt() * rx_f) as i32;
        let x0 = (cx - dx_max).max(0) as usize;
        let x1 = (cx + dx_max + 1).min(w_i).max(0) as usize;
        if x0 >= x1 { continue; }
        let row = &mut buf[((py as usize) * w + x0)..((py as usize) * w + x1)];
        for dst in row {
            let d = *dst;
            let rb = (((d & 0x00FF_00FF) * inv + col_rb_a) >> 8) & 0x00FF_00FF;
            let g = (((d & 0x0000_FF00) * inv + col_g_a) >> 8) & 0x0000_FF00;
            *dst = rb | g;
        }
    }
}

/// Draw a crisp 2x HI-RES extruded isometric box (containers, crates, jersey barriers, vehicles!)
#[allow(clippy::too_many_arguments)]
fn draw_iso_box_hi(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: i32,
    cy: i32,
    hu: i32,
    hv: i32,
    bh: i32,
    top_c: u32,
    left_c: u32,
    right_c: u32,
    edge_c: u32,
    ribbed: bool,
) {
    // Soft cast SE ground shadow
    draw_shadow_ell(buf, w, h, cx + 4, cy + 3, hu + hv + 2, (hu + hv) / 2 + 1, 105);

    // SW Front-Left face (`v = +hv`, `u` in `-hu..=hu`)
    for u in -hu..=hu {
        let sx = cx + (u - hv);
        let sy0 = cy + ((u + hv) >> 1);
        let on_e = u == -hu || u == hu;
        let rib = ribbed && ((u + hu) % 3 == 0);
        for z in 0..=bh {
            let c = if on_e || z == 0 || z == bh {
                edge_c
            } else if rib {
                ((left_c >> 1) & 0x7f7f7f) + ((left_c >> 2) & 0x3f3f3f)
            } else {
                left_c
            };
            put_hi(buf, w, h, sx, sy0 - z, c);
        }
    }
    // SE Front-Right face (`u = +hu`, `v` in `-hv..=hv`)
    for v in -hv..=hv {
        let sx = cx + (hu - v);
        let sy0 = cy + ((hu + v) >> 1);
        let on_e = v == -hv || v == hv;
        let rib = ribbed && ((v + hv) % 3 == 0);
        for z in 0..=bh {
            let c = if on_e || z == 0 || z == bh {
                edge_c
            } else if rib {
                (right_c >> 1) & 0x7f7f7f
            } else {
                right_c
            };
            put_hi(buf, w, h, sx, sy0 - z, c);
        }
    }
    // Roof top diamond
    let top_cy = cy - bh;
    let span_x = hu + hv + 1;
    let span_y = (hu + hv) / 2 + 1;
    for sy in (top_cy - span_y)..=(top_cy + span_y) {
        let dv = (sy - top_cy) * 2;
        for sx in (cx - span_x)..=(cx + span_x) {
            let du = sx - cx;
            let u = (dv + du) / 2;
            let v = (dv - du) / 2;
            if u.abs() <= hu && v.abs() <= hv {
                let on_e = u.abs() == hu || v.abs() == hv;
                let hi = !on_e && (u == -hu + 1 || v == -hv + 1);
                let rib = ribbed && !on_e && ((u + hu) % 3 == 0);
                let c = if on_e {
                    edge_c
                } else if hi {
                    let r = (((top_c >> 16) & 0xff) + 34).min(255);
                    let g = (((top_c >> 8) & 0xff) + 34).min(255);
                    let b = ((top_c & 0xff) + 38).min(255);
                    (r << 16) | (g << 8) | b
                } else if rib {
                    ((top_c >> 1) & 0x7f7f7f) + ((top_c >> 2) & 0x3f3f3f)
                } else {
                    top_c
                };
                put_hi(buf, w, h, sx, sy, c);
            }
        }
    }
}

/// Stamp ANY studio pre-rendered 3D `IsoProp` (`OPAQUE_FLAG` + soft `SHADOW_FLAG`)
/// directly onto the 2x hi-res ground cache (`buf_hi`) at scale `scale` (1.0 = native 2x)!
fn stamp_iso_prop_hi(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    prop: &crate::render::sprites::IsoProp,
    cx: i32,
    cy: i32,
    scale: f32,
) {
    let dw = ((prop.w as f32) * scale).round().max(1.0) as i32;
    let dh = ((prop.h as f32) * scale).round().max(1.0) as i32;
    let x0 = cx - ((prop.anchor_x as f32) * scale).round() as i32;
    let y0 = cy - ((prop.anchor_y as f32) * scale).round() as i32;
    let inv = 1.0 / scale.max(0.05);
    let y_start = y0.max(0);
    let y_end = (y0 + dh).min(bh as i32);
    let x_start = x0.max(0);
    let x_end = (x0 + dw).min(bw as i32);
    if y_start >= y_end || x_start >= x_end {
        return;
    }
    let sh_inv = 255u32 - 110u32;
    for py in y_start..y_end {
        let sy = ((((py - y0) as f32) + 0.5) * inv) as usize;
        if sy >= prop.h { continue; }
        let srow = sy * prop.w;
        let drow = (py as usize) * bw;
        for px in x_start..x_end {
            let sx = ((((px - x0) as f32) + 0.5) * inv) as usize;
            if sx >= prop.w { continue; }
            let p = prop.pixels[srow + sx];
            if p == 0 { continue; }
            let di = drow + (px as usize);
            if p >= crate::render::iso_baker::OPAQUE_FLAG {
                buf[di] = p & 0x00FF_FFFF;
            } else if p == crate::render::iso_baker::SHADOW_FLAG {
                let d = buf[di];
                let rb = (((d & 0x00FF_00FF) * sh_inv) >> 8) & 0x00FF_00FF;
                let g = (((d & 0x0000_FF00) * sh_inv) >> 8) & 0x0000_FF00;
                buf[di] = rb | g;
            }
        }
    }
}

/// 1. Warm Sodium-Amber Cyberpunk Streetlamp + Luminous Wet-Asphalt Light Pool!
fn draw_streetlamp_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32, arm_dx: i32, cyan_tint: bool) {
    // Soft luminous elliptical pool projected onto the wet street/sidewalk below the luminaire!
    let lcx = cx + arm_dx * 2;
    let lcy = cy + 2;
    let ry = 17i32;
    let (lr, lg, lb) = if cyan_tint { (24.0f32, 72.0f32, 86.0f32) } else { (84.0f32, 52.0f32, 16.0f32) };
    let y0 = (lcy - ry).max(0);
    let y1 = (lcy + ry).min(h as i32 - 1);
    let w_i = w as i32;
    const INV_RX2: f32 = 1.0 / (34.0 * 34.0);
    const INV_RY2: f32 = 1.0 / (17.0 * 17.0);
    for py in y0..=y1 {
        let dy = (py - lcy) as f32;
        let ny2 = dy * dy * INV_RY2;
        if ny2 >= 1.0 { continue; }
        let dx_max = ((1.0 - ny2).sqrt() * 34.0) as i32;
        let x0 = (lcx - dx_max).max(0);
        let x1 = (lcx + dx_max).min(w_i - 1);
        if x0 > x1 { continue; }
        let base = (py as usize) * w;
        let row = &mut buf[(base + x0 as usize)..=(base + x1 as usize)];
        let mut dx = (x0 - lcx) as f32;
        for dst in row {
            let rem = (1.0 - ny2) - dx * dx * INV_RX2;
            dx += 1.0;
            if rem > 0.0 {
                let fall = rem * rem;
                *dst = add_light_pixel(*dst, (lr * fall) as u32, (lg * fall) as u32, (lb * fall) as u32);
            }
        }
    }
    // Crisp dark iron pole + cast base shadow
    draw_shadow_ell(buf, w, h, cx + 3, cy + 1, 5, 2, 110);
    for z in 0..22 {
        put_hi(buf, w, h, cx, cy - z, if z < 4 { 0x334155 } else { 0x1e293b });
        put_hi(buf, w, h, cx + 1, cy - z, 0x090d14);
    }
    // Overhanging lamp arm + fixture hood
    let dir = if arm_dx >= 0 { 1 } else { -1 };
    for k in 0..=6 {
        put_hi(buf, w, h, cx + dir * k, cy - 22 - (k / 3), 0x475569);
        put_hi(buf, w, h, cx + dir * k, cy - 21 - (k / 3), 0x0b0f17);
    }
    // Glowing sodium-amber or electric-cyan luminaire bulb + soft halo!
    let bx = cx + dir * 6;
    let by = cy - 22;
    let bulb = if cyan_tint { 0x7df9ff } else { 0xffe49e };
    let halo = if cyan_tint { (22u32, 82u32, 95u32) } else { (95u32, 58u32, 16u32) };
    for dy in -4..=4i32 {
        for dx in -4..=4i32 {
            let d2 = dx * dx + dy * dy;
            if d2 <= 16 {
                let f = 17 - d2 as u32;
                add_light_hi(buf, w, h, bx + dx, by + dy, (halo.0 * f) / 17, (halo.1 * f) / 17, (halo.2 * f) / 17);
            }
        }
    }
    put_hi(buf, w, h, bx, by, bulb);
    put_hi(buf, w, h, bx + dir, by, bulb);
    put_hi(buf, w, h, bx, by + 1, if cyan_tint { 0x22d3ee } else { 0xf59e0b });
}

/// 2. Concrete Jersey Barrier (weathered gray bevel + hazard chevron stripe!)
fn draw_jersey_barrier_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32, along_u: bool) {
    let (hu, hv) = if along_u { (7, 2) } else { (2, 7) };
    draw_iso_box_hi(buf, w, h, cx, cy, hu, hv, 5, 0x64748b, 0x475569, 0x283242, 0x080b12, false);
    // Crisp amber hazard paint band along top corner
    put_hi(buf, w, h, cx - 2, cy - 4, 0xd97706);
    put_hi(buf, w, h, cx + 1, cy - 3, 0xeab308);
}

/// 3. Parked Boxy Blade Runner Cyber-Car / Delivery Truck (tucked neatly along curbs & loading aprons!)
fn draw_parked_car_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32, along_u: bool, variant: u32) {
    let is_truck = (variant % 3) == 0;
    let (top, left, right) = match variant % 5 {
        0 => (0x4e5c6b, 0x394552, 0x222a33), // weathered steel grey cargo truck
        1 => (0x5c3638, 0x452629, 0x291619), // muted rust-maroon cyberpunk sedan
        2 => (0x385057, 0x283b42, 0x182429), // dark oxidized teal police/spinner sedan
        3 => (0x5c5138, 0x453c28, 0x292418), // dusty desert-ochre utility van
        _ => (0x3d4354, 0x2c3140, 0x1b1e29), // midnight slate coupe
    };
    let (hu, hv) = if along_u { (9, 4) } else { (4, 9) };
    let body_h = if is_truck { 7 } else { 5 };
    draw_iso_box_hi(buf, w, h, cx, cy, hu, hv, body_h, top, left, right, 0x070a10, is_truck);
    // Upper cabin roof + dark reflective windshield glass
    if !is_truck {
        let (chu, chv) = if along_u { (5, 3) } else { (3, 5) };
        draw_iso_box_hi(buf, w, h, cx, cy - body_h + 1, chu, chv, 3, top, 0x162436, 0x0d1522, 0x070a10, false);
    } else {
        // Cab front section + amber hazard marker
        let (dx, dy) = if along_u { (5, 2) } else { (-5, 2) };
        draw_iso_box_hi(buf, w, h, cx + dx, cy + dy - 1, 3, 3, 6, 0x64748b, 0x1b2b3d, 0x111a26, 0x070a10, false);
    }
    // Faint glowing red taillights & warm headlights!
    let (tx, ty) = if along_u { (-hu + 2, -2) } else { (hv - 2, -2) };
    put_hi(buf, w, h, cx + tx, cy + ty, 0xef4444);
    put_hi(buf, w, h, cx - tx, cy - ty, 0xfcd34d);
}

/// 4. Corrugated Steel Shipping Container (industrial yards & dock aprons!)
fn draw_container_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32, along_u: bool, variant: u32) {
    let (top, left, right) = match variant % 4 {
        0 => (0x6e3a2c, 0x542a20, 0x331813), // oxidized shipping rust-red
        1 => (0x2e575e, 0x204147, 0x13272b), // maritime weathered teal
        2 => (0x6e5930, 0x544322, 0x332814), // faded industrial ochre
        _ => (0x455263, 0x333d4b, 0x1e252e), // gunmetal cargo slate
    };
    let (hu, hv) = if along_u { (14, 5) } else { (5, 14) };
    draw_iso_box_hi(buf, w, h, cx, cy, hu, hv, 10, top, left, right, 0x070a10, true);
}

/// 5. Stacked Sandbag Emplacement (curved tactical barricade!)
fn draw_sandbags_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32, along_u: bool) {
    draw_shadow_ell(buf, w, h, cx + 2, cy + 2, 10, 5, 95);
    for k in -2..=2i32 {
        let ox = if along_u { k * 4 } else { -k * 4 };
        let oy = k * 2;
        for row in 0..2i32 {
            let bx = cx + ox + (row * 2 - 1);
            let by = cy + oy - row * 3;
            for dy in -1..=1i32 {
                for dx in -2..=2i32 {
                    let c = if dx.abs() == 2 && dy.abs() == 1 { continue; }
                        else if dy == -1 { 0x85785e }
                        else if dy == 0 { 0x635945 }
                        else { 0x3b3428 };
                    put_hi(buf, w, h, bx + dx, by + dy, c);
                }
            }
        }
    }
}

/// 6. Fractured Mossy Granite Boulder / Rock Outcrop (hills, riverbanks & River Fords!)
fn draw_boulder_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32, rad: i32, seed: u32, wet: bool) {
    draw_shadow_ell(buf, w, h, cx + 3, cy + 2, rad + 2, (rad / 2).max(2) + 1, 105);
    for dy in -rad..=(rad / 2 + 1) {
        for dx in -rad..=rad {
            let fx = (dx as f32) / (rad.max(1) as f32);
            let fy = (dy as f32) / ((rad as f32) * 0.72);
            let jag = ((hash2u(dx + cx, dy + cy, seed) & 255) as f32) * (1.0 / 255.0);
            let d = fx * fx + fy * fy + (jag - 0.5) * 0.42;
            if d > 0.88 { continue; }
            let lit = 0.56 - fx * 0.48 - fy * 0.45 + (jag - 0.5) * 0.25;
            let rim = d > 0.72;
            let rust_patina = !wet && fy < -0.25 && jag > 0.56;
            let c = if rim && lit < 0.55 {
                0x090b0f
            } else if rust_patina {
                if lit > 0.65 { 0x624b3c } else { 0x3b2c23 }
            } else if wet {
                if lit > 0.74 { 0x56595b } else if lit > 0.46 { 0x34383b } else { 0x1b1e21 }
            } else {
                if lit > 0.74 { 0x626569 } else if lit > 0.46 { 0x3e4146 } else { 0x22252a }
            };
            put_hi(buf, w, h, cx + dx, cy + dy - (rad / 3), c);
        }
    }
}

/// 7. Twisted Rusted Rebar & Ruined Industrial Bank Debris (ZERO green reeds!)
fn draw_reeds_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32, seed: u32) {
    draw_shadow_ell(buf, w, h, cx + 2, cy + 1, 7, 3, 82);
    for b in 0..7i32 {
        let hval = hash2u(cx + b, cy, seed);
        let ox = ((hval & 15) as i32) - 7;
        let oy = (((hval >> 4) & 7) as i32) - 3;
        let rod_h = 6 + ((hval >> 8) % 8) as i32;
        let lean = (((hval >> 12) % 3) as i32) - 1;
        for z in 0..rod_h {
            let bx = cx + ox + (lean * z) / 4;
            let by = cy + oy - z;
            let c = if z > rod_h - 3 { 0x6e4732 } else if z > 2 { 0x453229 } else { 0x241d1a };
            put_hi(buf, w, h, bx, by, c);
        }
    }
}

/// Stamp a top-down 128x128 RGBA Nano Banana ground decal projected flat onto the 2:1
/// isometric ground plane (`half_h = half_w / 2`), with optional 90-deg rotation/mirroring!
#[allow(clippy::too_many_arguments)]
fn stamp_decal_iso_hi(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    decal: &crate::render::art_pack::DecalRgba,
    cx: i32,
    cy: i32,
    half_w: i32,
    alpha_mul: u32, // 0..256
    rot_bits: u32,
) {
    let half_h = (half_w / 2).max(4);
    let y0 = (cy - half_h).max(0);
    let y1 = (cy + half_h).min(bh as i32 - 1);
    let x0 = (cx - half_w).max(0);
    let x1 = (cx + half_w).min(bw as i32 - 1);
    if y0 > y1 || x0 > x1 {
        return;
    }
    let inv_w = (decal.w as f32) / ((half_w * 2).max(1) as f32);
    let inv_h = (decal.h as f32) / ((half_h * 2).max(1) as f32);
    let max_u = (decal.w - 1) as i32;
    let max_v = (decal.h - 1) as i32;
    let rot = rot_bits & 3;
    let flip = (rot_bits & 4) != 0;

    for py in y0..=y1 {
        let v_raw = (((py - (cy - half_h)) as f32) * inv_h) as i32;
        let row = (py as usize) * bw;
        for px in x0..=x1 {
            let u_raw = (((px - (cx - half_w)) as f32) * inv_w) as i32;
            let (mut su, sv) = match rot {
                0 => (u_raw, v_raw),
                1 => (max_u - v_raw, u_raw),
                2 => (max_u - u_raw, max_v - v_raw),
                _ => (v_raw, max_v - u_raw),
            };
            if flip {
                su = max_u - su;
            }
            let si = ((sv.clamp(0, max_v) as usize) * decal.w + (su.clamp(0, max_u) as usize)) * 4;
            let sa = ((decal.rgba[si + 3] as u32) * alpha_mul) >> 8;
            if sa < 6 {
                continue;
            }
            let di = row + (px as usize);
            let dst = buf[di];
            let dr = (dst >> 16) & 0xFF;
            let dg = (dst >> 8) & 0xFF;
            let db = dst & 0xFF;
            let sr = decal.rgba[si] as u32;
            let sg = decal.rgba[si + 1] as u32;
            let sb = decal.rgba[si + 2] as u32;
            let inv = 255 - sa;
            let rr = (dr * inv + sr * sa) >> 8;
            let gg = (dg * inv + sg * sa) >> 8;
            let bb = (db * inv + sb * sa) >> 8;
            buf[di] = (rr << 16) | (gg << 8) | bb;
        }
    }
}

/// 8. Shattered Brutalist Main-Square Memorial Obelisk / Dry Fountain Plinth!
fn draw_monument_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32) {
    // Broad stepped octagonal concrete plinth + subtle cyan/amber uplight ring
    draw_shadow_ell(buf, w, h, cx + 6, cy + 5, 28, 14, 125);
    draw_iso_box_hi(buf, w, h, cx, cy, 18, 18, 5, 0x526072, 0x3b4757, 0x222b38, 0x070a10, false);
    draw_iso_box_hi(buf, w, h, cx, cy - 5, 13, 13, 4, 0x334155, 0x263142, 0x18202c, 0x070a10, false);
    // Dry cracked fountain basin dark interior
    draw_iso_box_hi(buf, w, h, cx, cy - 8, 9, 9, 1, 0x16202e, 0x101824, 0x0b1018, 0x070a10, false);
    // Central weathered monolith / broken obelisk column
    draw_iso_box_hi(buf, w, h, cx, cy - 9, 5, 5, 22, 0x64748b, 0x475569, 0x293445, 0x070a10, true);
    // Cracked top bevel & faint amber beacon glint
    put_hi(buf, w, h, cx - 1, cy - 32, 0x94a3b8);
    put_hi(buf, w, h, cx, cy - 31, 0x38bdf8);
    // Subtle plaza uplight halos at plinth corners
    for (ox, oy) in [(-14, 0), (14, 0), (0, -7), (0, 7)] {
        for dy in -5..=5i32 {
            for dx in -5..=5i32 {
                let d2 = dx * dx + dy * dy;
                if d2 <= 25 {
                    let f = 26 - d2 as u32;
                    add_light_hi(buf, w, h, cx + ox + dx, cy + oy + dy, (16 * f) / 26, (44 * f) / 26, (58 * f) / 26);
                }
            }
        }
    }
}

/// 9. Industrial Scrap-Metal & Crushed-Car Heap (Junk Yards & Mech Breaker Lots!)
fn draw_scrap_pile_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32, seed: u32) {
    draw_shadow_ell(buf, w, h, cx + 4, cy + 3, 15, 8, 120);
    // Layered irregular rusted metal chunks, crushed vehicle hull & jagged steel beams
    let c1 = match seed % 3 {
        0 => (0x6e3a28, 0x4f271a, 0x2e150e), // oxidized rust iron
        1 => (0x4d545e, 0x363c45, 0x1f242b), // shredded gunmetal hull
        _ => (0x5c4c2e, 0x42361f, 0x261f11), // weathered ochre machinery
    };
    draw_iso_box_hi(buf, w, h, cx - 3, cy + 1, 7, 5, 6, c1.0, c1.1, c1.2, 0x070a10, true);
    draw_iso_box_hi(buf, w, h, cx + 4, cy - 1, 6, 5, 5, 0x454f5c, 0x303842, 0x1b2029, 0x070a10, false);
    draw_iso_box_hi(buf, w, h, cx, cy - 5, 5, 4, 4, 0x7a422b, 0x542c1c, 0x33190f, 0x070a10, true);
    // Protruding rebar / girder spikes
    for k in 0..7i32 {
        put_hi(buf, w, h, cx - 6 + k, cy - 7 - (k / 2), if k & 1 == 0 { 0x94a3b8 } else { 0x7c3e24 });
        put_hi(buf, w, h, cx + 5 + (k / 2), cy - 5 - k, 0x64748b);
    }
}

/// 10. Double-Stacked Corrugated Shipping Containers (iconic Junk Yard / Dockyard skyline!)
fn draw_stacked_container_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32, along_u: bool, variant: u32) {
    draw_container_hi(buf, w, h, cx, cy, along_u, variant);
    draw_container_hi(buf, w, h, cx, cy - 10, along_u, variant.wrapping_add(1));
}

/// 11. Parking Lot Ticket Booth / Security Gate Kiosk!
fn draw_kiosk_hi(buf: &mut [u32], w: usize, h: usize, cx: i32, cy: i32) {
    draw_iso_box_hi(buf, w, h, cx, cy, 6, 5, 11, 0x64748b, 0x334155, 0x1e293b, 0x070a10, false);
    // Glowing cyan security window slit
    for dx in -3..=2 {
        put_hi(buf, w, h, cx + dx, cy - 7, 0x38bdf8);
        put_hi(buf, w, h, cx + dx, cy - 6, 0x0e7490);
    }
    // Red/white striped gate arm extending outward
    for k in 1..=12i32 {
        let c = if (k / 2) & 1 == 0 { 0xef4444 } else { 0xe2e8f0 };
        put_hi(buf, w, h, cx + 5 + k, cy - 4 + (k / 2), c);
    }
}

/// Deterministically populate the entire 2x HI-RES ground cache (`buf_hi`) with 1,200+
/// lived-in streetlamps, jersey barriers, parked car-park rows, desolate square monuments,
/// stacked scrapyard containers, scrap heaps, boulders & reeds!
#[allow(clippy::too_many_arguments)]
pub fn stamp_world_doodads(
    buf_hi: &mut [u32],
    hi_w: usize,
    hi_h: usize,
    iso_ox: i32,
    iso_oy: i32,
    map_id: i32,
    tiles: &[u8; MAP_TILES],
    _elevs: &[u8; MAP_TILES],
    elev_smooth: &[f32],
    urban_smooth: &[f32],
    road_splines: &[RoadSpline],
    urban_features: &[UrbanFeature],
) {
    let mut items: Vec<(i32, Doodad)> = Vec::with_capacity(1800);

    // ---- -1. Stamp Flat 2:1 Isometric Studio Battlefield Ground Decals FIRST (underneath vertical props!) ----
    // Decals: 0=crater, 1=oil_slick, 2=rubble_patch, 3=scrap_plates, 4=blast_scorch, 5=storm_grate
    let decals = &crate::render::art_pack::art_pack().decals;
    if decals.len() >= 6 {
        for ty in 2..(MAP_H - 2) {
            let row = ty * MAP_W;
            for tx in 2..(MAP_W - 2) {
                let idx = row + tx;
                let tt = tiles[idx];
                if matches!(tt, TERRAIN_WATER | TERRAIN_FORD | TERRAIN_BUILDING | TERRAIN_WALL) {
                    continue;
                }
                let h = hash2u(tx as i32, ty as i32, 31337);
                let wx = (tx as f32) * 16.0 + 3.0 + ((h & 7) as f32) * 1.4;
                let wy = (ty as f32) * 16.0 + 3.0 + (((h >> 3) & 7) as f32) * 1.4;

                // 1. Building wall-base rubble/grate skirts (breaks crisp ground-to-wall contact seams!)
                let adj_bldg = tiles[idx - 1] == TERRAIN_BUILDING
                    || tiles[idx + 1] == TERRAIN_BUILDING
                    || tiles[idx - MAP_W] == TERRAIN_BUILDING
                    || tiles[idx + MAP_W] == TERRAIN_BUILDING;
                if adj_bldg && tt != TERRAIN_ROAD && (h % 5) == 0 {
                    let ez = sample_elev(elev_smooth, wx, wy);
                    let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                    let (did, hw, am) = match (h >> 6) % 3 {
                        0 => (2usize, 26 + ((h >> 9) % 10) as i32, 200u32), // rubble skirt
                        1 => (1usize, 24 + ((h >> 9) % 10) as i32, 185u32), // dark oil stain
                        _ => (5usize, 18 + ((h >> 9) % 6) as i32, 215u32),  // storm drain grate
                    };
                    stamp_decal_iso_hi(buf_hi, hi_w, hi_h, &decals[did], hx, hy, hw, am, h >> 12);
                    continue;
                }

                // 1b. Rocky Crags scree & broken-stone rubble skirt connecting tight 2–5 rock outcrops!
                if matches!(tt, TERRAIN_OPEN | TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER)
                    && map_district_theme(map_id, tx, ty) == DistrictTheme::RockyCrags
                {
                    let mut near_rock = tt == TERRAIN_DENSE_COVER;
                    if !near_rock {
                        'rk: for dy in -2isize..=2 {
                            let nr = ((ty as isize + dy) as usize) * MAP_W;
                            for dx in -2isize..=2 {
                                if tiles[nr + ((tx as isize + dx) as usize)] == TERRAIN_DENSE_COVER {
                                    near_rock = true;
                                    break 'rk;
                                }
                            }
                        }
                    }
                    if near_rock && (h % 3) != 0 {
                        let ez = sample_elev(elev_smooth, wx, wy);
                        let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                        let hw = 30 + ((h >> 8) % 16) as i32;
                        let am = 175 + ((h >> 12) % 45) as u32;
                        stamp_decal_iso_hi(buf_hi, hi_w, hi_h, &decals[2], hx, hy, hw, am, h >> 15);
                    }
                }

                // 2. Open wasteland storytelling decals (sparse craters/scorches on plowed fields, full scrap decals on raw wasteland!)
                if tt == TERRAIN_HYDRO_FARM && (h % 97) == 0 {
                    let ez = sample_elev(elev_smooth, wx, wy);
                    let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                    let (did, hw, am) = if ((h >> 6) & 1) == 0 {
                        (0usize, 26 + ((h >> 9) % 12) as i32, 185u32) // artillery shell crater in field
                    } else {
                        (4usize, 26 + ((h >> 9) % 10) as i32, 165u32) // blast scorch mark in field
                    };
                    stamp_decal_iso_hi(buf_hi, hi_w, hi_h, &decals[did], hx, hy, hw, am, h >> 12);
                } else if tt == TERRAIN_OPEN && (h % 53) == 0 {
                    let ez = sample_elev(elev_smooth, wx, wy);
                    let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                    let (did, hw, am) = match (h >> 6) % 5 {
                        0 => (0usize, 32 + ((h >> 9) % 16) as i32, 210u32), // artillery crater
                        1 => (4usize, 30 + ((h >> 9) % 14) as i32, 195u32), // blast scorch mark
                        2 => (2usize, 28 + ((h >> 9) % 12) as i32, 205u32), // masonry rubble patch
                        3 => (3usize, 26 + ((h >> 9) % 12) as i32, 200u32), // scattered rusted scrap plates
                        _ => (1usize, 28 + ((h >> 9) % 14) as i32, 175u32), // dark chemical oil slick
                    };
                    stamp_decal_iso_hi(buf_hi, hi_w, hi_h, &decals[did], hx, hy, hw, am, h >> 12);
                } else if matches!(tt, TERRAIN_INDUSTRIAL | TERRAIN_TARMAC | TERRAIN_PLAZA) && (h % 41) == 0 {
                    let ez = sample_elev(elev_smooth, wx, wy);
                    let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                    let (did, hw, am) = match (h >> 6) % 3 {
                        0 => (1usize, 26 + ((h >> 9) % 14) as i32, 195u32), // industrial oil slick
                        1 => (5usize, 18 + ((h >> 9) % 6) as i32, 210u32),  // recessed storm grate
                        _ => (3usize, 24 + ((h >> 9) % 10) as i32, 190u32), // scrap metal sheets
                    };
                    stamp_decal_iso_hi(buf_hi, hi_w, hi_h, &decals[did], hx, hy, hw, am, h >> 12);
                } else if matches!(tt, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER) && (h % 19) == 0 {
                    // Oil stains, rusted plates & rubble pads grounding scrapyard & light-cover clusters!
                    let ez = sample_elev(elev_smooth, wx, wy);
                    let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                    let (did, hw, am) = match (h >> 6) % 3 {
                        0 => (3usize, 28 + ((h >> 9) % 12) as i32, 200u32),
                        1 => (1usize, 26 + ((h >> 9) % 12) as i32, 185u32),
                        _ => (2usize, 26 + ((h >> 9) % 10) as i32, 195u32),
                    };
                    stamp_decal_iso_hi(buf_hi, hi_w, hi_h, &decals[did], hx, hy, hw, am, h >> 12);
                }
            }
        }
    }

    // ---- 0. Handcrafted Urban Fighting Area Micro-Props (Car Parks, Main Squares, Junk Yards, Pocket Parks!) ----
    for (fi, feat) in urban_features.iter().enumerate() {
        let fx0 = (feat.x0 * TILE_PX) as f32;
        let fy0 = (feat.y0 * TILE_PX) as f32;
        let fw_px = (feat.w * TILE_PX) as f32;
        let fh_px = (feat.h * TILE_PX) as f32;
        let fcx = fx0 + fw_px * 0.5;
        let fcy = fy0 + fh_px * 0.5;
        let ez_c = sample_elev(elev_smooth, fcx, fcy);

        match feat.kind {
            FeatureKind::MainSquare => {
                // Central Brutalist Monument / Dry Fountain Plinth
                let (mhx, mhy) = world_to_hi(fcx, fcy, ez_c, iso_ox, iso_oy);
                items.push((mhy, Doodad::Monument { cx: mhx, cy: mhy }));
                // 4 Corner Plaza Lamps + Sandbag / Barrier Checkpoints framing the square
                for (ci, (ox, oy)) in [
                    (14.0, 14.0), (fw_px - 14.0, 14.0),
                    (14.0, fh_px - 14.0), (fw_px - 14.0, fh_px - 14.0),
                ].iter().enumerate() {
                    let wx = fx0 + ox;
                    let wy = fy0 + oy;
                    let ez = sample_elev(elev_smooth, wx, wy);
                    let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                    items.push((hy, Doodad::Lamp { cx: hx, cy: hy, arm_dx: if ci & 1 == 0 { 1 } else { -1 }, cyan: (ci & 1) == 1 }));
                }
                for (ox, oy, au) in [
                    (22.0, fh_px * 0.5, false),
                    (fw_px - 22.0, fh_px * 0.5, false),
                    (fw_px * 0.5, 20.0, true),
                    (fw_px * 0.5, fh_px - 20.0, true),
                ] {
                    let wx = fx0 + ox;
                    let wy = fy0 + oy;
                    let ez = sample_elev(elev_smooth, wx, wy);
                    let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                    let h = hash2u(wx as i32, wy as i32, 401 + fi as u32);
                    if (h & 1) == 0 {
                        items.push((hy, Doodad::Sandbags { cx: hx, cy: hy, along_u: au }));
                    } else {
                        items.push((hy, Doodad::Barrier { cx: hx, cy: hy, along_u: au }));
                    }
                }
            }
            FeatureKind::CarPark => {
                // Organized Multi-Row Parked Cyberpunk Sedans & Vans aligned squarely inside the painted bays!
                let (u_len, v_len) = if feat.along_x { (fw_px, fh_px) } else { (fh_px, fw_px) };
                let mid_v = v_len * 0.5;
                let row_vs = [15.0, mid_v - 27.0, mid_v + 27.0, v_len - 15.0];
                for (ri, &rv) in row_vs.iter().enumerate() {
                    if rv < 10.0 || rv > v_len - 10.0 || (rv - mid_v).abs() < 18.0 { continue; }
                    let mut u = 17.0f32;
                    let mut bay = 0u32;
                    while u < u_len - 18.0 {
                        let h = hash2u((fi * 31 + ri * 7) as i32, bay as i32, 607);
                        // Sparser abandoned wrecks (24%) so painted lots stay uncluttered with crisp 3D burned sedans!
                        if (h % 100) < 24 {
                            let (wx, wy) = if feat.along_x { (fx0 + u, fy0 + rv) } else { (fx0 + rv, fy0 + u) };
                            let tx = ((wx / 16.0) as i32).clamp(1, MAP_W as i32 - 2) as usize;
                            let ty = ((wy / 16.0) as i32).clamp(1, MAP_H as i32 - 2) as usize;
                            if !matches!(tiles[ty * MAP_W + tx], TERRAIN_BUILDING | TERRAIN_ROAD | TERRAIN_WATER | TERRAIN_WALL) {
                                let ez = sample_elev(elev_smooth, wx, wy);
                                let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                                items.push((hy, Doodad::Car { cx: hx, cy: hy, along_u: !feat.along_x, var: h >> 3 }));
                            }
                        }
                        u += 32.0;
                        bay += 1;
                    }
                }
                // Corner Floodlights only (ZERO fake military pillbox kiosk inside painted parking lanes!)
                for (ox, oy) in [(10.0, 10.0), (fw_px - 10.0, fh_px - 10.0)] {
                    let wx = fx0 + ox;
                    let wy = fy0 + oy;
                    let (hx, hy) = world_to_hi(wx, wy, sample_elev(elev_smooth, wx, wy), iso_ox, iso_oy);
                    items.push((hy, Doodad::Lamp { cx: hx, cy: hy, arm_dx: 1, cyan: false }));
                }
            }
            FeatureKind::JunkYard => {
                // Real gameplay-colliding containers, gantry cranes & barrels are placed by `planned_container_depot`!
                // Do NOT bake uncollidable ghost containers over the depot floor.
            }
            FeatureKind::PocketPark => {
                // Mossy boulders & subtle corner park lamps along the memorial walkway
                for (ox, oy) in [(12.0, 12.0), (fw_px - 12.0, fh_px - 12.0)] {
                    let wx = fx0 + ox;
                    let wy = fy0 + oy;
                    let (hx, hy) = world_to_hi(wx, wy, sample_elev(elev_smooth, wx, wy), iso_ox, iso_oy);
                    items.push((hy, Doodad::Lamp { cx: hx, cy: hy, arm_dx: 1, cyan: true }));
                }
            }
        }
    }

    // ---- A. Roadside Streetlamps, Jersey Barriers & Parked Cyber-Cars along curved highways! ----
    for (sp_i, sp) in road_splines.iter().enumerate() {
        if sp.is_dirt || sp.pts.len() < 3 { continue; }
        let mut s_acc = 0.0f32;
        let mut next_lamp = 32.0f32;
        let mut side_flip = (sp_i & 1) == 0;

        for win in sp.pts.windows(2) {
            let (x0, y0) = win[0];
            let (x1, y1) = win[1];
            let dx = x1 - x0;
            let dy = y1 - y0;
            let len = dx.hypot(dy);
            if len < 0.5 { continue; }
            let nx = -dy / len;
            let ny = dx / len;

            // 1. Sodium-Amber Streetlamps on alternating curbs in urban/plaza/bridge zones!
            while s_acc + len >= next_lamp {
                let frac = ((next_lamp - s_acc) / len).clamp(0.0, 1.0);
                let mx = x0 + dx * frac;
                let my = y0 + dy * frac;
                let sgn = if side_flip { 1.0 } else { -1.0 };
                let off = sp.half_w_px + 3.8;
                let wx = mx + nx * sgn * off;
                let wy = my + ny * sgn * off;
                let tx = ((wx / 16.0) as i32).clamp(1, MAP_W as i32 - 2) as usize;
                let ty = ((wy / 16.0) as i32).clamp(1, MAP_H as i32 - 2) as usize;
                let tt = tiles[ty * MAP_W + tx];
                let urb = urban_smooth[ty * MAP_W + tx];
                if urb > 0.20 && !matches!(tt, TERRAIN_BUILDING | TERRAIN_WALL | TERRAIN_WATER | TERRAIN_FORD | TERRAIN_DENSE_COVER) {
                    let ez = sample_elev(elev_smooth, wx, wy);
                    let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                    let arm_dx = if (nx * sgn - ny * sgn) > 0.0 { -1 } else { 1 };
                    let cyan = (hash2u(tx as i32, ty as i32, 701) % 7) == 0;
                    items.push((hy, Doodad::Lamp { cx: hx, cy: hy, arm_dx, cyan }));
                }
                side_flip = !side_flip;
                next_lamp += 64.0;
            }
            s_acc += len;
        }
    }

    // ---- B. Subtle Organic Ford Stones & Very Sparse Varied Shoreline Boulders (ZERO repetitive bank dashes!) ----
    for ty in 2..(MAP_H - 2) {
        for tx in 2..(MAP_W - 2) {
            let idx = ty * MAP_W + tx;
            let tt = tiles[idx];
            let h = hash2u(tx as i32, ty as i32, 919);
            let wx = (tx as f32) * 16.0 + 4.0 + ((h & 7) as f32);
            let wy = (ty as f32) * 16.0 + 4.0 + (((h >> 3) & 7) as f32);

            if matches!(tt, TERRAIN_OPEN | TERRAIN_HYDRO_FARM) {
                let mut near_water = false;
                let mut near_ford = false;
                for (ox, oy) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                    let nt = tiles[((ty as isize + oy) as usize) * MAP_W + ((tx as isize + ox) as usize)];
                    if nt == TERRAIN_WATER { near_water = true; }
                    if nt == TERRAIN_FORD { near_ford = true; }
                }
                if near_ford && (h % 5) == 0 {
                    let ez = sample_elev(elev_smooth, wx, wy);
                    let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                    items.push((hy, Doodad::Boulder { cx: hx, cy: hy, rad: 3 + (h % 3) as i32, seed: h, wet: true }));
                } else if near_water && (h % 19) == 0 && urban_smooth[idx] < 0.20 {
                    // Sparse, varied natural shoreline stones (ZERO mechanical repeating curb dashes!)
                    let ez = sample_elev(elev_smooth, wx, wy);
                    let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                    items.push((hy, Doodad::Boulder { cx: hx, cy: hy, rad: 2 + (h % 3) as i32, seed: h, wet: true }));
                } else if map_district_theme(map_id, tx, ty) == DistrictTheme::RockyCrags && (h % 4) == 0 {
                    // Scattered small angular scree stones & loose rubble between 2–5 clustered rocks!
                    let mut near_rock = false;
                    'rk2: for dy in -2isize..=2 {
                        let nr = ((ty as isize + dy) as usize) * MAP_W;
                        for dx in -2isize..=2 {
                            if tiles[nr + ((tx as isize + dx) as usize)] == TERRAIN_DENSE_COVER {
                                near_rock = true;
                                break 'rk2;
                            }
                        }
                    }
                    if near_rock {
                        let ez = sample_elev(elev_smooth, wx, wy);
                        let (hx, hy) = world_to_hi(wx, wy, ez, iso_ox, iso_oy);
                        items.push((hy, Doodad::Boulder { cx: hx, cy: hy, rad: 2 + ((h >> 6) % 3) as i32, seed: h, wet: false }));
                    }
                }
            }
        }
    }

    // Isometric painter's sort back-to-front by screen Y (with deterministic X tie-breaker!) before stamping!
    // 100% unified studio pre-rendered 3D ArtPack props (ZERO legacy pixel-art boxes!)
    let pack = crate::render::art_pack::art_pack();
    items.sort_by_key(|it| (it.0, it.1.sort_x()));
    for (_, d) in items {
        match d {
            Doodad::Lamp { cx, cy, arm_dx, cyan } => draw_streetlamp_hi(buf_hi, hi_w, hi_h, cx, cy, arm_dx, cyan),
            Doodad::Barrier { cx, cy, along_u } => {
                let p = if along_u { &pack.light_covers[7] } else { &pack.light_covers[9] };
                stamp_iso_prop_hi(buf_hi, hi_w, hi_h, p, cx, cy, 0.72);
            }
            Doodad::Car { cx, cy, .. } => {
                stamp_iso_prop_hi(buf_hi, hi_w, hi_h, &pack.light_covers[10], cx, cy, 0.72);
            }
            Doodad::Container { cx, cy, var, .. } => {
                let p = if (var & 1) == 0 { &pack.covers[8] } else { &pack.covers[7] };
                stamp_iso_prop_hi(buf_hi, hi_w, hi_h, p, cx, cy, 0.80);
            }
            Doodad::StackedContainer { cx, cy, var, .. } => {
                let p = if (var & 1) == 0 { &pack.covers[6] } else { &pack.covers[7] };
                stamp_iso_prop_hi(buf_hi, hi_w, hi_h, p, cx, cy, 0.84);
            }
            Doodad::Sandbags { cx, cy, .. } => {
                stamp_iso_prop_hi(buf_hi, hi_w, hi_h, &pack.light_covers[4], cx, cy, 0.74);
            }
            Doodad::Boulder { cx, cy, rad, seed, wet } => {
                let sc = if wet { 0.26 + ((seed % 5) as f32) * 0.03 } else { 0.42 + (rad as f32) * 0.04 };
                let pool = [5usize, 83, 85, 92];
                let slot = pool[(seed as usize) % pool.len()].min(pack.covers.len().saturating_sub(1));
                stamp_iso_prop_hi(buf_hi, hi_w, hi_h, &pack.covers[slot], cx, cy, sc);
            }
            Doodad::Reeds { cx, cy, .. } => {
                stamp_iso_prop_hi(buf_hi, hi_w, hi_h, &pack.light_covers[1], cx, cy, 0.56);
            }
            Doodad::Monument { cx, cy } => {
                stamp_iso_prop_hi(buf_hi, hi_w, hi_h, &pack.covers[17], cx, cy, 0.96);
            }
            Doodad::ScrapPile { cx, cy, seed } => {
                let p = if (seed & 1) == 0 { &pack.light_covers[8] } else { &pack.light_covers[1] };
                stamp_iso_prop_hi(buf_hi, hi_w, hi_h, p, cx, cy, 0.74);
            }
            Doodad::Kiosk { cx, cy } => {
                stamp_iso_prop_hi(buf_hi, hi_w, hi_h, &pack.light_covers[5], cx, cy, 0.74);
            }
        }
    }
}

#[allow(dead_code)]
enum Doodad {
    Lamp { cx: i32, cy: i32, arm_dx: i32, cyan: bool },
    Barrier { cx: i32, cy: i32, along_u: bool },
    Car { cx: i32, cy: i32, along_u: bool, var: u32 },
    Container { cx: i32, cy: i32, along_u: bool, var: u32 },
    StackedContainer { cx: i32, cy: i32, along_u: bool, var: u32 },
    Sandbags { cx: i32, cy: i32, along_u: bool },
    Boulder { cx: i32, cy: i32, rad: i32, seed: u32, wet: bool },
    Reeds { cx: i32, cy: i32, seed: u32 },
    Monument { cx: i32, cy: i32 },
    ScrapPile { cx: i32, cy: i32, seed: u32 },
    Kiosk { cx: i32, cy: i32 },
}

impl Doodad {
    #[inline(always)]
    fn sort_x(&self) -> i32 {
        match *self {
            Self::Lamp { cx, .. }
            | Self::Barrier { cx, .. }
            | Self::Car { cx, .. }
            | Self::Container { cx, .. }
            | Self::StackedContainer { cx, .. }
            | Self::Sandbags { cx, .. }
            | Self::Boulder { cx, .. }
            | Self::Reeds { cx, .. }
            | Self::Monument { cx, .. }
            | Self::ScrapPile { cx, .. }
            | Self::Kiosk { cx, .. } => cx,
        }
    }
}
