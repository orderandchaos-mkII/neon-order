// ============================================================================
// NEON ORDER (Rust) — Standalone Isometric Sprite Sheet Exporter Binary
// Usage: cargo run --release --bin bake_sprites -- [output_dir]
// Exports all 10 unit full-rotation PNG sprite sheets (AEGIS + IRON),
// separate 32-way turret sheets, manifest.json & master_rotation_showcase.png.
// ============================================================================

use std::time::Instant;
use neon_order::render::sprites::SpriteAtlas;

fn main() {
    let out_dir = std::env::args().nth(1).unwrap_or_else(|| "assets/sprites".to_string());
    let t0 = Instant::now();
    let atlas = SpriteAtlas::new();
    let bake_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let t1 = Instant::now();
    let count = atlas.export_all_sheets(&out_dir).expect("export sprite sheets");
    let export_ms = t1.elapsed().as_secs_f64() * 1000.0;

    println!("===================================================================");
    println!(" NEON ORDER // 3D-to-Pixel Isometric Sprite Baker (D.O.R.F. x C&C)");
    println!("===================================================================");
    println!(" Multi-threaded SDF Bake : {:.1} ms (all 10 units x 2 factions)", bake_ms);
    println!(" Exported PNG Sheets     : {} files + manifest.json in {:.1} ms", count, export_ms);
    println!(" Output Directory        : {}", out_dir);
    println!(" Showcase Contact Sheet  : {}/master_rotation_showcase.png", out_dir);
}
