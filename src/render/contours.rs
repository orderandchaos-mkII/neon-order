// ============================================================================
// NEON ORDER — High-Fidelity Smooth Vector Contour Extraction
//
// Converts coarse grid fields (`tile_zone` 240x240 and `aoc_val` 60x60) into
// watertight, terrain-draped smooth continuous vector contours with ZERO
// tile-grid stair-stepping:
//   1. Separable Gaussian-binomial field smoothing (erases staircase ripple
//      while preserving exact polygon boundaries and 2-tile river bridges)
//   2. Exact directed Marching Squares (INSIDE strictly on the RIGHT of every
//      segment -> orientation preserved through isometric projection!)
//   3. Linear O(E) integer edge-key stitching (watertight closed loops +
//      clean open map-edge polylines, zero floating-point seam gaps)
//   4. Volume-preserving Taubin smoothing + Chaikin corner-cutting +
//      Ramer-Douglas-Peucker collinear simplification + smooth elevation drape
// ============================================================================

use crate::engine::state::SimState;
use crate::engine::types::{AOC_H, AOC_TILE_SHIFT, AOC_W, MAP_H, MAP_W, NUM_SECTORS, TILE_PX};
use crate::render::sprites::elev_z_px;

#[derive(Clone, Debug)]
pub struct CachedContour {
    pub tag: u8,
    pub closed: bool,
    pub min_wx: f32,
    pub max_wx: f32,
    pub min_wy: f32,
    pub max_wy: f32,
    /// Continuous `(wx, wy, smooth_ez)` world-space vertices.
    /// Winding guarantee: INSIDE (`field >= iso`) is strictly to the RIGHT of `pts[i] -> pts[i+1]`.
    pub pts: Vec<(f32, f32, f32)>,
}

/// Bilinearly interpolated terrain elevation in screen-z pixels so zone & frontline
/// ribbons glide smoothly over hills, ridges, and drainage ditches with zero stair pops.
#[inline]
pub fn world_elev_z_smooth(s: &SimState, wx: f32, wy: f32) -> f32 {
    let fx = (wx / (TILE_PX as f32) - 0.5).clamp(0.0, (MAP_W - 1) as f32);
    let fy = (wy / (TILE_PX as f32) - 0.5).clamp(0.0, (MAP_H - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(MAP_W - 1);
    let y1 = (y0 + 1).min(MAP_H - 1);
    let tx = fx - (x0 as f32);
    let ty = fy - (y0 as f32);
    let z00 = elev_z_px(s.tile_elev[y0 * MAP_W + x0]) as f32;
    let z10 = elev_z_px(s.tile_elev[y0 * MAP_W + x1]) as f32;
    let z01 = elev_z_px(s.tile_elev[y1 * MAP_W + x0]) as f32;
    let z11 = elev_z_px(s.tile_elev[y1 * MAP_W + x1]) as f32;
    let top = z00 + (z10 - z00) * tx;
    let bot = z01 + (z11 - z01) * tx;
    top + (bot - top) * ty
}

/// Separable 3-tap `[w_side, 1 - 2*w_side, w_side]` blur on a `gw x gh` scalar grid.
fn blur_field_separable(
    field: &mut [f32],
    scratch: &mut [f32],
    gw: usize,
    gh: usize,
    w_side: f32,
    passes: usize,
    clamp_outer_neg: bool,
) {
    if gw < 2 || gh < 2 {
        return;
    }
    let w_mid = 1.0 - 2.0 * w_side;
    for _ in 0..passes {
        // Horizontal pass: field -> scratch (branchless inner loop auto-vectorizes!)
        for y in 0..gh {
            let row = y * gw;
            let src = &field[row..(row + gw)];
            let dst = &mut scratch[row..(row + gw)];
            let l0 = if clamp_outer_neg { -1.0 } else { src[0] };
            dst[0] = l0 * w_side + src[0] * w_mid + src[1] * w_side;
            for x in 1..(gw - 1) {
                dst[x] = (src[x - 1] + src[x + 1]) * w_side + src[x] * w_mid;
            }
            let r_last = if clamp_outer_neg { -1.0 } else { src[gw - 1] };
            dst[gw - 1] = src[gw - 2] * w_side + src[gw - 1] * w_mid + r_last * w_side;
        }
        // Vertical pass: scratch -> field (branchless inner loop auto-vectorizes!)
        {
            let c0 = &scratch[0..gw];
            let d0 = &scratch[gw..(2 * gw)];
            let dst0 = &mut field[0..gw];
            if clamp_outer_neg {
                dst0.fill(-1.0);
            } else {
                for x in 0..gw {
                    dst0[x] = (c0[x] + d0[x]) * w_side + c0[x] * w_mid;
                }
            }
        }
        for y in 1..(gh - 1) {
            let u_row = &scratch[((y - 1) * gw)..(y * gw)];
            let c_row = &scratch[(y * gw)..((y + 1) * gw)];
            let d_row = &scratch[((y + 1) * gw)..((y + 2) * gw)];
            let dst = &mut field[(y * gw)..((y + 1) * gw)];
            for x in 0..gw {
                dst[x] = (u_row[x] + d_row[x]) * w_side + c_row[x] * w_mid;
            }
        }
        {
            let last = (gh - 1) * gw;
            let u_last = &scratch[(last - gw)..last];
            let c_last = &scratch[last..(last + gw)];
            let dst_last = &mut field[last..(last + gw)];
            if clamp_outer_neg {
                dst_last.fill(-1.0);
            } else {
                for x in 0..gw {
                    dst_last[x] = (u_last[x] + c_last[x]) * w_side + c_last[x] * w_mid;
                }
            }
        }
        if clamp_outer_neg {
            for y in 1..(gh - 1) {
                let row = y * gw;
                field[row] = -1.0;
                field[row + gw - 1] = -1.0;
            }
        }
    }
}

#[inline(always)]
fn interp_t(va: f32, vb: f32, iso: f32) -> f32 {
    let d = vb - va;
    if d.abs() < 1e-6 {
        0.5
    } else {
        ((iso - va) / d).clamp(0.02, 0.98)
    }
}

/// Extract directed Marching Squares isocontours (`field == iso`) and stitch them
/// in O(E) into ordered closed loops and open boundary polylines using flat O(1) edge tables
/// (zero SipHash overhead!).
/// Orientation guarantee: `field >= iso` (INSIDE) is strictly on the RIGHT of `a -> b`.
fn extract_contours_from_field(
    field: &[f32],
    gw: usize,
    gh: usize,
    origin_x: f32,
    origin_y: f32,
    step_px: f32,
    iso: f32,
    cell_filter: Option<&dyn Fn(f32, f32, f32, f32) -> bool>,
) -> Vec<(Vec<(f32, f32)>, bool)> {
    const NONE_EDGE: u32 = u32::MAX;
    const F_HAS_POS: u8 = 1;
    const F_HAS_IN: u8 = 2;
    const F_VISITED: u8 = 4;

    let n_edges = gw * gh * 2;
    let mut next_edge: Vec<u32> = vec![NONE_EDGE; n_edges];
    let mut edge_pos: Vec<(f32, f32)> = vec![(0.0, 0.0); n_edges];
    let mut flags: Vec<u8> = vec![0u8; n_edges];
    let mut start_keys: Vec<u32> = Vec::with_capacity(512);

    let edge_info = |e: u8, gx: usize, gy: usize, v0: f32, v1: f32, v2: f32, v3: f32| -> (u32, (f32, f32)) {
        match e {
            // 0: Top horizontal edge between c0(gx,gy) and c1(gx+1,gy)
            0 => {
                let key = ((gy * gw + gx) as u32) * 2;
                let t = interp_t(v0, v1, iso);
                (key, (origin_x + (gx as f32 + t) * step_px, origin_y + (gy as f32) * step_px))
            }
            // 1: Right vertical edge between c1(gx+1,gy) and c2(gx+1,gy+1)
            1 => {
                let key = ((gy * gw + gx + 1) as u32) * 2 + 1;
                let t = interp_t(v1, v2, iso);
                (key, (origin_x + ((gx + 1) as f32) * step_px, origin_y + (gy as f32 + t) * step_px))
            }
            // 2: Bottom horizontal edge between c3(gx,gy+1) and c2(gx+1,gy+1)
            2 => {
                let key = (((gy + 1) * gw + gx) as u32) * 2;
                let t = interp_t(v3, v2, iso);
                (key, (origin_x + (gx as f32 + t) * step_px, origin_y + ((gy + 1) as f32) * step_px))
            }
            // 3: Left vertical edge between c0(gx,gy) and c3(gx,gy+1)
            _ => {
                let key = ((gy * gw + gx) as u32) * 2 + 1;
                let t = interp_t(v0, v3, iso);
                (key, (origin_x + (gx as f32) * step_px, origin_y + (gy as f32 + t) * step_px))
            }
        }
    };

    for gy in 0..(gh - 1) {
        let r0 = gy * gw;
        let r1 = (gy + 1) * gw;
        for gx in 0..(gw - 1) {
            let v0 = field[r0 + gx];
            let v1 = field[r0 + gx + 1];
            let v2 = field[r1 + gx + 1];
            let v3 = field[r1 + gx];

            let mask = (if v0 >= iso { 1 } else { 0 })
                | (if v1 >= iso { 2 } else { 0 })
                | (if v2 >= iso { 4 } else { 0 })
                | (if v3 >= iso { 8 } else { 0 });
            if mask == 0 || mask == 15 {
                continue;
            }
            if let Some(filt) = cell_filter {
                if !filt(v0, v1, v2, v3) {
                    continue;
                }
            }

            let mut segs: [(u8, u8); 2] = [(0, 0); 2];
            let n_segs = match mask {
                1 => { segs[0] = (0, 3); 1 }
                2 => { segs[0] = (1, 0); 1 }
                3 => { segs[0] = (1, 3); 1 }
                4 => { segs[0] = (2, 1); 1 }
                5 => {
                    let vc = 0.25 * (v0 + v1 + v2 + v3);
                    if vc >= iso {
                        segs[0] = (2, 3);
                        segs[1] = (0, 1);
                    } else {
                        segs[0] = (0, 3);
                        segs[1] = (2, 1);
                    }
                    2
                }
                6 => { segs[0] = (2, 0); 1 }
                7 => { segs[0] = (2, 3); 1 }
                8 => { segs[0] = (3, 2); 1 }
                9 => { segs[0] = (0, 2); 1 }
                10 => {
                    let vc = 0.25 * (v0 + v1 + v2 + v3);
                    if vc >= iso {
                        segs[0] = (1, 2);
                        segs[1] = (3, 0);
                    } else {
                        segs[0] = (1, 0);
                        segs[1] = (3, 2);
                    }
                    2
                }
                11 => { segs[0] = (1, 2); 1 }
                12 => { segs[0] = (3, 1); 1 }
                13 => { segs[0] = (0, 1); 1 }
                14 => { segs[0] = (3, 0); 1 }
                _ => 0,
            };

            for si in 0..n_segs {
                let (ea, eb) = segs[si];
                let (ka, pa) = edge_info(ea, gx, gy, v0, v1, v2, v3);
                let (kb, pb) = edge_info(eb, gx, gy, v0, v1, v2, v3);
                if ka == kb {
                    continue;
                }
                let kai = ka as usize;
                let kbi = kb as usize;
                if (flags[kai] & F_HAS_POS) == 0 {
                    flags[kai] |= F_HAS_POS;
                    edge_pos[kai] = pa;
                }
                if (flags[kbi] & F_HAS_POS) == 0 {
                    flags[kbi] |= F_HAS_POS;
                    edge_pos[kbi] = pb;
                }
                if next_edge[kai] == NONE_EDGE {
                    next_edge[kai] = kb;
                    flags[kbi] |= F_HAS_IN;
                    start_keys.push(ka);
                }
            }
        }
    }

    let mut out: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();

    // Pass 1: Trace open polylines (starting at map-edge or filter-cut endpoints with in-degree 0)
    for &sk in &start_keys {
        let ski = sk as usize;
        if (flags[ski] & (F_HAS_IN | F_VISITED)) != 0 {
            continue;
        }
        let mut pts = Vec::new();
        let mut cur = sk;
        loop {
            let ci = cur as usize;
            if (flags[ci] & F_VISITED) != 0 {
                break;
            }
            flags[ci] |= F_VISITED;
            if (flags[ci] & F_HAS_POS) != 0 {
                pts.push(edge_pos[ci]);
            }
            let nxt = next_edge[ci];
            if nxt != NONE_EDGE {
                cur = nxt;
            } else {
                break;
            }
        }
        let ci = cur as usize;
        if (flags[ci] & F_HAS_POS) != 0 {
            let p = edge_pos[ci];
            if pts.last().copied() != Some(p) {
                pts.push(p);
            }
        }
        if pts.len() >= 2 {
            out.push((pts, false));
        }
    }

    // Pass 2: Trace all closed watertight contour loops
    for &sk in &start_keys {
        let ski = sk as usize;
        if (flags[ski] & F_VISITED) != 0 {
            continue;
        }
        let mut pts = Vec::new();
        let mut cur = sk;
        let mut closed = false;
        loop {
            let ci = cur as usize;
            if (flags[ci] & F_VISITED) != 0 {
                break;
            }
            flags[ci] |= F_VISITED;
            if (flags[ci] & F_HAS_POS) != 0 {
                pts.push(edge_pos[ci]);
            }
            let nxt = next_edge[ci];
            if nxt != NONE_EDGE {
                if nxt == sk {
                    closed = true;
                    break;
                }
                cur = nxt;
            } else {
                break;
            }
        }
        if closed && pts.len() >= 3 {
            out.push((pts, true));
        } else if !closed && pts.len() >= 2 {
            out.push((pts, false));
        }
    }

    out
}

/// Volume-preserving Taubin fairing (`lambda > 0`, `mu < -lambda`):
/// eliminates all residual staircase micro-ripple without shrinking zones off riverbanks.
fn taubin_smooth(pts: &mut Vec<(f32, f32)>, closed: bool, iters: usize, lambda: f32, mu: f32) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let mut tmp = vec![(0.0f32, 0.0f32); n];
    for _ in 0..iters {
        for &w in &[lambda, mu] {
            for i in 0..n {
                if !closed && (i == 0 || i + 1 == n) {
                    tmp[i] = pts[i];
                    continue;
                }
                let prev = pts[(i + n - 1) % n];
                let curr = pts[i];
                let next = pts[(i + 1) % n];
                let avg_x = 0.5 * (prev.0 + next.0);
                let avg_y = 0.5 * (prev.1 + next.1);
                tmp[i] = (curr.0 + w * (avg_x - curr.0), curr.1 + w * (avg_y - curr.1));
            }
            pts.copy_from_slice(&tmp);
        }
    }
}

/// Chaikin quadratic B-spline corner-cutting pass.
fn chaikin_pass(pts: &[(f32, f32)], closed: bool) -> Vec<(f32, f32)> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(n * 2);
    if closed {
        for i in 0..n {
            let p0 = pts[i];
            let p1 = pts[(i + 1) % n];
            out.push((0.75 * p0.0 + 0.25 * p1.0, 0.75 * p0.1 + 0.25 * p1.1));
            out.push((0.25 * p0.0 + 0.75 * p1.0, 0.25 * p0.1 + 0.75 * p1.1));
        }
    } else {
        out.push(pts[0]);
        for i in 0..(n - 1) {
            let p0 = pts[i];
            let p1 = pts[i + 1];
            out.push((0.75 * p0.0 + 0.25 * p1.0, 0.75 * p0.1 + 0.25 * p1.1));
            out.push((0.25 * p0.0 + 0.75 * p1.0, 0.25 * p0.1 + 0.75 * p1.1));
        }
        out.push(pts[n - 1]);
    }
    out
}

#[inline]
fn point_seg_dist_sq(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-6 {
        let ex = p.0 - a.0;
        let ey = p.1 - a.1;
        return ex * ex + ey * ey;
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    let cx = a.0 + dx * t;
    let cy = a.1 + dy * t;
    let ex = p.0 - cx;
    let ey = p.1 - cy;
    ex * ex + ey * ey
}

fn rdp_open(pts: &[(f32, f32)], eps_sq: f32) -> Vec<(f32, f32)> {
    let n = pts.len();
    if n <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0usize, n - 1)];
    while let Some((i0, i1)) = stack.pop() {
        if i1 <= i0 + 1 {
            continue;
        }
        let a = pts[i0];
        let b = pts[i1];
        let mut best_d2 = -1.0f32;
        let mut best_idx = i0;
        for i in (i0 + 1)..i1 {
            let d2 = point_seg_dist_sq(pts[i], a, b);
            if d2 > best_d2 {
                best_d2 = d2;
                best_idx = i;
            }
        }
        if best_d2 > eps_sq {
            keep[best_idx] = true;
            stack.push((i0, best_idx));
            stack.push((best_idx, i1));
        }
    }
    pts.iter()
        .enumerate()
        .filter_map(|(i, &p)| if keep[i] { Some(p) } else { None })
        .collect()
}

/// Ramer-Douglas-Peucker simplification supporting both open polylines and closed loops.
/// Collapses collinear straight/diagonal edges into crisp long segments while preserving curved arcs.
fn rdp_simplify(pts: &[(f32, f32)], closed: bool, eps: f32) -> Vec<(f32, f32)> {
    let n = pts.len();
    if n < 4 {
        return pts.to_vec();
    }
    let eps_sq = eps * eps;
    if !closed {
        return rdp_open(pts, eps_sq);
    }
    // Split closed loop at the vertex farthest from pts[0] for seam-free simplification
    let p0 = pts[0];
    let mut far_idx = n / 2;
    let mut far_d2 = -1.0f32;
    for i in 1..n {
        let dx = pts[i].0 - p0.0;
        let dy = pts[i].1 - p0.1;
        let d2 = dx * dx + dy * dy;
        if d2 > far_d2 {
            far_d2 = d2;
            far_idx = i;
        }
    }
    let mut h1 = Vec::with_capacity(far_idx + 1);
    h1.extend_from_slice(&pts[0..=far_idx]);
    let mut h2 = Vec::with_capacity(n - far_idx + 1);
    h2.extend_from_slice(&pts[far_idx..n]);
    h2.push(pts[0]);

    let s1 = rdp_open(&h1, eps_sq);
    let s2 = rdp_open(&h2, eps_sq);
    let mut out = Vec::with_capacity(s1.len() + s2.len());
    out.extend_from_slice(&s1);
    if s2.len() > 2 {
        out.extend_from_slice(&s2[1..(s2.len() - 1)]);
    }
    if out.len() < 3 {
        pts.to_vec()
    } else {
        out
    }
}

/// Subdivide segments longer than `max_seg_px` so long straight borders smoothly follow 3D elevation hills.
fn finalize_contour(s: &SimState, tag: u8, pts: &[(f32, f32)], closed: bool, max_seg_px: f32) -> Option<CachedContour> {
    let n = pts.len();
    if (closed && n < 3) || (!closed && n < 2) {
        return None;
    }
    let seg_count = if closed { n } else { n - 1 };
    let mut out: Vec<(f32, f32, f32)> = Vec::with_capacity(n + 16);
    let mut min_wx = f32::MAX;
    let mut max_wx = f32::MIN;
    let mut min_wy = f32::MAX;
    let mut max_wy = f32::MIN;

    let mut push_pt = |wx: f32, wy: f32| {
        let ez = world_elev_z_smooth(s, wx, wy);
        min_wx = min_wx.min(wx);
        max_wx = max_wx.max(wx);
        min_wy = min_wy.min(wy);
        max_wy = max_wy.max(wy);
        out.push((wx, wy, ez));
    };

    for i in 0..seg_count {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let len = (dx * dx + dy * dy).sqrt();
        let steps = ((len / max_seg_px).ceil() as usize).max(1);
        for k in 0..steps {
            let t = (k as f32) / (steps as f32);
            push_pt(a.0 + dx * t, a.1 + dy * t);
        }
    }
    if !closed {
        let last = pts[n - 1];
        push_pt(last.0, last.1);
    }
    if (closed && out.len() < 3) || (!closed && out.len() < 2) {
        return None;
    }
    Some(CachedContour {
        tag,
        closed,
        min_wx,
        max_wx,
        min_wy,
        max_wy,
        pts: out,
    })
}

/// Build razor-sharp, flat-edged 4–5 sided WARNO Command Zone polygons directly from `sec.poly`.
/// ZERO grid blur, ZERO Taubin wobble, ZERO river cutouts — pure straight geometric borders!
/// Winding guarantee: INSIDE is strictly on the RIGHT of `pts[i] -> pts[i+1]`.
pub fn build_zone_contours(s: &SimState) -> Vec<CachedContour> {
    let spec = s.map_spec();
    let mut result = Vec::with_capacity(NUM_SECTORS);

    for (k, sec) in spec.sectors.iter().enumerate() {
        let poly = sec.poly;
        if poly.len() < 3 {
            continue;
        }
        let mut pts: Vec<(f32, f32, f32)> = Vec::with_capacity(poly.len());
        let mut min_wx = f32::MAX;
        let mut max_wx = f32::MIN;
        let mut min_wy = f32::MAX;
        let mut max_wy = f32::MIN;
        for &(vx, vy) in poly {
            let wx = (vx as f32) * (TILE_PX as f32) + 8.0;
            let wy = (vy as f32) * (TILE_PX as f32) + 8.0;
            min_wx = min_wx.min(wx);
            max_wx = max_wx.max(wx);
            min_wy = min_wy.min(wy);
            max_wy = max_wy.max(wy);
            pts.push((wx, wy, 0.0));
        }

        // Enforce clockwise winding in (+x right, +y down) world coords so INSIDE is strictly on the RIGHT!
        let mut area2 = 0.0f32;
        let n = pts.len();
        for i in 0..n {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            area2 += a.0 * b.1 - b.0 * a.1;
        }
        if area2 < 0.0 {
            pts.reverse();
        }

        result.push(CachedContour {
            tag: k as u8,
            closed: true,
            min_wx,
            max_wx,
            min_wy,
            max_wy,
            pts,
        });
    }
    result
}

/// Build smooth organic contested-zone frontline clash seams (`field == 0` strictly where
/// Blue >= +16 clashes against Red <= -16; Blue on RIGHT, Red on LEFT!) from the 60x60 `aoc_val` field.
pub fn build_contested_seam_contours(s: &SimState) -> Vec<CachedContour> {
    let n = AOC_W * AOC_H;
    let mut field = vec![0.0f32; n];
    let mut scratch = vec![0.0f32; n];
    let mut max_pos = 0i16;
    let mut min_neg = 0i16;
    for i in 0..n {
        let v = s.aoc_val[i];
        max_pos = max_pos.max(v);
        min_neg = min_neg.min(v);
        field[i] = v as f32;
    }
    if max_pos < 16 || min_neg > -16 {
        return Vec::new();
    }

    // Gentle 2-pass blur turns 64px unit influence blobs into sweeping organic frontline curves!
    blur_field_separable(&mut field, &mut scratch, AOC_W, AOC_H, 0.22, 2, false);

    let cell_px = (TILE_PX << AOC_TILE_SHIFT) as f32;
    let half_px = cell_px * 0.5;

    let hot_filter = |v0: f32, v1: f32, v2: f32, v3: f32| -> bool {
        let hi = v0.max(v1).max(v2).max(v3);
        let lo = v0.min(v1).min(v2).min(v3);
        hi >= 16.0 && lo <= -16.0
    };
    let hot_raw = extract_contours_from_field(&field, AOC_W, AOC_H, half_px, half_px, cell_px, 0.0, Some(&hot_filter));
    let mut out = Vec::with_capacity(hot_raw.len());
    for (pts, closed) in hot_raw {
        if (closed && pts.len() < 4) || (!closed && pts.len() < 2) {
            continue;
        }
        let c1 = chaikin_pass(&pts, closed);
        let mut c2 = chaikin_pass(&c1, closed);
        taubin_smooth(&mut c2, closed, 2, 0.42, -0.44);
        let simp = rdp_simplify(&c2, closed, 0.75);
        if let Some(contour) = finalize_contour(s, 2, &simp, closed, 44.0) {
            out.push(contour);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marching_squares_diagonal_smoothness_and_winding() {
        // Create a tilted half-plane diamond inside a 64x64 grid
        let w = 64usize;
        let h = 64usize;
        let mut field = vec![-1.0f32; w * h];
        let mut scratch = vec![-1.0f32; w * h];
        for y in 8..56 {
            for x in 8..56 {
                let dx = (x as f32) - 32.0;
                let dy = (y as f32) - 32.0;
                if dx.abs() * 0.7 + dy.abs() * 1.1 <= 18.0 {
                    field[y * w + x] = 1.0;
                }
            }
        }
        blur_field_separable(&mut field, &mut scratch, w, h, 0.25, 3, true);
        let loops = extract_contours_from_field(&field, w, h, 8.0, 8.0, 16.0, 0.0, None);
        assert_eq!(loops.len(), 1, "Should produce exactly 1 watertight closed loop");
        assert!(loops[0].1, "Loop must be closed");
        // Verify positive signed shoelace area (CLOCKWISE in y-down world coords = INSIDE on RIGHT!)
        let pts = &loops[0].0;
        let mut area2 = 0.0f32;
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            area2 += a.0 * b.1 - b.0 * a.1;
        }
        assert!(area2 > 1000.0, "INSIDE must be on RIGHT (positive y-down shoelace area), got {}", area2);
    }
}
