// ============================================================================
// NEON ORDER (Rust) — Zero-Bloat Compressed RGBA PNG Exporter
// Writes standard PNG sprite sheets, turnarounds & visual QA captures using
// flate2 zlib compression (RGBA8, exact pixel-art fidelity).
// ============================================================================

#[cfg(not(target_arch = "wasm32"))]
use std::fs::File;
#[cfg(not(target_arch = "wasm32"))]
use std::io::{self, BufWriter, Write};
#[cfg(target_arch = "wasm32")]
use std::io;
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
use flate2::write::ZlibEncoder;
#[cfg(not(target_arch = "wasm32"))]
use flate2::Compression;

#[cfg(not(target_arch = "wasm32"))]
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xedb8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

#[cfg(not(target_arch = "wasm32"))]
fn write_chunk<W: Write>(w: &mut W, chunk_type: &[u8; 4], payload: &[u8]) -> io::Result<()> {
    w.write_all(&(payload.len() as u32).to_be_bytes())?;
    w.write_all(chunk_type)?;
    w.write_all(payload)?;
    let mut crc_buf = Vec::with_capacity(4 + payload.len());
    crc_buf.extend_from_slice(chunk_type);
    crc_buf.extend_from_slice(payload);
    w.write_all(&crc32(&crc_buf).to_be_bytes())?;
    Ok(())
}

/// Write an RGBA8 (`[r, g, b, a]` packed as `0xAARRGGBB` per pixel) buffer to a PNG file.
#[cfg(target_arch = "wasm32")]
pub fn write_argb_png<P: AsRef<Path>>(_path: P, _w: usize, _h: usize, _argb: &[u32]) -> io::Result<()> {
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn write_argb_png<P: AsRef<Path>>(path: P, w: usize, h: usize, argb: &[u32]) -> io::Result<()> {
    if let Some(parent) = path.as_ref().parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let file = File::create(path)?;
    let mut out = BufWriter::new(file);

    // PNG signature
    out.write_all(&[137, 80, 78, 71, 13, 10, 26, 10])?;

    // IHDR: width, height, bit_depth=8, color_type=6 (RGBA), comp=0, filter=0, interlace=0
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.push(8);
    ihdr.push(6);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
    write_chunk(&mut out, b"IHDR", &ihdr)?;

    // Scanlines with filter byte 0 (None)
    let mut raw = Vec::with_capacity(h * (1 + w * 4));
    for y in 0..h {
        raw.push(0);
        let row = &argb[y * w..(y + 1) * w];
        for &px in row {
            let a = ((px >> 24) & 0xff) as u8;
            let r = ((px >> 16) & 0xff) as u8;
            let g = ((px >> 8) & 0xff) as u8;
            let b = (px & 0xff) as u8;
            raw.push(r);
            raw.push(g);
            raw.push(b);
            raw.push(a);
        }
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&raw)?;
    let idat = encoder.finish()?;
    write_chunk(&mut out, b"IDAT", &idat)?;
    write_chunk(&mut out, b"IEND", &[])?;
    out.flush()?;
    Ok(())
}

/// Write an opaque `0x00RRGGBB` framebuffer directly to a compressed PNG file.
pub fn write_rgb_png<P: AsRef<Path>>(path: P, w: usize, h: usize, rgb: &[u32]) -> io::Result<()> {
    let argb: Vec<u32> = rgb.iter().map(|&c| 0xff00_0000 | (c & 0x00ff_ffff)).collect();
    write_argb_png(path, w, h, &argb)
}
