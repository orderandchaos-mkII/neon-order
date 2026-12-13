// ============================================================================
// NEON ORDER (Rust) — Crisp 5x7 Pixel Bitmap Font (Zero External Font Files)
// ============================================================================

const fn raw_glyph_5x7(ch: u8) -> [u8; 7] {
    let up = if ch >= b'a' && ch <= b'z' { ch - 32 } else { ch };
    match up {
        b'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        b'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        b'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        b'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        b'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        b'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        b'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111],
        b'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        b'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        b'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        b'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        b'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        b'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        b'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        b'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        b'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        b'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        b'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        b'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        b'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        b'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        b'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        b'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        b'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        b'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        b'0' => [0b01110, 0b10011, 0b10101, 0b10101, 0b11001, 0b10001, 0b01110],
        b'1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        b'3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        b'4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        b'5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        b'6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        b'7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        b'8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        b'9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        b':' => [0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000],
        b'.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100],
        b',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b01000],
        b'-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        b'+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        b'/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        b'!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        b'[' => [0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110],
        b']' => [0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110],
        b'(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        b')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        b'%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        b'&' => [0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101],
        b'=' => [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
        b'#' => [0b01010, 0b11111, 0b01010, 0b01010, 0b11111, 0b01010, 0b00000],
        b'*' => [0b00000, 0b10101, 0b01110, 0b11111, 0b01110, 0b10101, 0b00000],
        b'|' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        b'<' => [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010],
        b'>' => [0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000],
        b'?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0b00000, 0b00100],
        _ => [0, 0, 0, 0, 0, 0, 0],
    }
}

const fn build_glyph_lut() -> [[u8; 7]; 128] {
    let mut lut = [[0u8; 7]; 128];
    let mut i = 0usize;
    while i < 128 {
        lut[i] = raw_glyph_5x7(i as u8);
        i += 1;
    }
    lut
}

static GLYPH_LUT: [[u8; 7]; 128] = build_glyph_lut();

/// Returns 7 rows of 5-bit glyph bitmaps (MSB = left pixel, bit 4..0) in O(1) L1 LUT load.
#[inline(always)]
fn glyph_5x7(ch: u8) -> [u8; 7] {
    if ch < 128 {
        GLYPH_LUT[ch as usize]
    } else {
        [0; 7]
    }
}

pub fn draw_text(buf: &mut [u32], bw: usize, bh: usize, x: i32, y: i32, text: &str, color: u32, scale: i32) {
    if scale <= 0 || bw == 0 || bh == 0 || text.is_empty() {
        return;
    }
    let bw_i = bw as i32;
    let bh_i = bh as i32;
    let total_h = 7 * scale;
    if y + total_h <= 0 || y >= bh_i {
        return;
    }
    let step = 6 * scale;
    let bytes = text.as_bytes();
    if x >= bw_i || x + (bytes.len() as i32) * step <= 0 {
        return;
    }

    if scale == 1 && y >= 0 && y + 7 <= bh_i {
        let mut cx = x;
        for &b in bytes {
            if cx >= bw_i {
                break;
            }
            if cx + 5 > 0 {
                let g = glyph_5x7(b);
                if cx >= 0 && cx + 5 <= bw_i {
                    let c_u = cx as usize;
                    for ry in 0..7usize {
                        let row = g[ry];
                        if row == 0 {
                            continue;
                        }
                        let off = ((y as usize) + ry) * bw + c_u;
                        let dst = &mut buf[off..(off + 5)];
                        if (row & 0b10000) != 0 { dst[0] = color; }
                        if (row & 0b01000) != 0 { dst[1] = color; }
                        if (row & 0b00100) != 0 { dst[2] = color; }
                        if (row & 0b00010) != 0 { dst[3] = color; }
                        if (row & 0b00001) != 0 { dst[4] = color; }
                    }
                } else {
                    for ry in 0..7usize {
                        let row = g[ry];
                        if row == 0 {
                            continue;
                        }
                        let off = ((y as usize) + ry) * bw;
                        for rx in 0..5i32 {
                            if (row & (1 << (4 - rx))) != 0 {
                                let px = cx + rx;
                                if px >= 0 && px < bw_i {
                                    buf[off + (px as usize)] = color;
                                }
                            }
                        }
                    }
                }
            }
            cx += 6;
        }
        return;
    }

    let mut cx = x;
    for &b in bytes {
        if cx >= bw_i {
            break;
        }
        if cx + 5 * scale > 0 {
            let g = glyph_5x7(b);
            for (ry, &row) in g.iter().enumerate() {
                if row == 0 {
                    continue;
                }
                let py0 = y + (ry as i32) * scale;
                for rx in 0..5i32 {
                    if (row & (1 << (4 - rx))) != 0 {
                        let px0 = cx + rx * scale;
                        let x0 = px0.max(0) as usize;
                        let x1 = (px0 + scale).min(bw_i).max(0) as usize;
                        if x0 >= x1 {
                            continue;
                        }
                        let y0 = py0.max(0) as usize;
                        let y1 = (py0 + scale).min(bh_i).max(0) as usize;
                        for py in y0..y1 {
                            let off = py * bw;
                            buf[(off + x0)..(off + x1)].fill(color);
                        }
                    }
                }
            }
        }
        cx += step;
    }
}

pub fn draw_text_shadow(buf: &mut [u32], bw: usize, bh: usize, x: i32, y: i32, text: &str, color: u32, scale: i32) {
    draw_text(buf, bw, bh, x + 1, y + 1, text, 0x05080d, scale);
    draw_text(buf, bw, bh, x, y, text, color, scale);
}

pub fn draw_text_centered(buf: &mut [u32], bw: usize, bh: usize, cx: i32, y: i32, text: &str, color: u32, scale: i32) {
    let w = (text.len() as i32) * 6 * scale - scale;
    draw_text_shadow(buf, bw, bh, cx - (w >> 1), y, text, color, scale);
}
