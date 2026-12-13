// ============================================================================
// NEON ORDER (Rust) — Standalone Isometric Sprite Sheet & Showcase Exporter
// Usage:
//   cargo run --release --bin bake_sprites -- [output_dir]
//   cargo run --release --bin bake_sprites -- --showcase <path/to/silhouette_showcase.png>
// Bakes/loads all 33 Dota-2 SDF chassis x 3 launch factions (92 units, 72 unique
// deduplicated sheets) using the parallel NOA8_PAR disk cache and exports PNGs.
// ============================================================================

use std::time::Instant;
use neon_order::engine::types::{BLDG_ROOF_Z_PX, NUM_UNIT_TYPES, UNIT_DEFS};
use neon_order::render::iso_baker::OPAQUE_FLAG;
use neon_order::render::sprites::SpriteAtlas;

fn verify_all_92_units(atlas: &SpriteAtlas) {
    let mut clipped_sheets = 0usize;
    for (ut, def) in UNIT_DEFS.iter().enumerate() {
        let sheet = atlas.unit_sheet(ut as u8);
        let eff_h = (sheet.frame_h as f32) * sheet.render_scale;
        if def.squad_size > 1 {
            assert!(
                sheet.frame_w >= 46 && sheet.frame_h >= 46 && (14.0..=19.0).contains(&eff_h) && eff_h < BLDG_ROOF_Z_PX[1] as f32,
                "Infantry {} ({}) scale out of bounds: {}x{} eff_h={:.1}",
                def.code, def.name, sheet.frame_w, sheet.frame_h, eff_h
            );
        } else if def.is_air {
            assert!(sheet.frame_w >= 64, "Air unit {} too small: {}", def.code, sheet.frame_w);
        } else if matches!(def.chassis_kind, 20..=22) {
            assert!(sheet.frame_w >= 112 && eff_h >= 52.0 && sheet.turret.is_some(), "Mech {} invalid spec", def.code);
        } else {
            assert!(sheet.frame_w >= 90 && eff_h >= 40.0, "Vehicle {} invalid spec: {}x{} eff_h={:.1}", def.code, sheet.frame_w, sheet.frame_h, eff_h);
        }
        let sp = atlas.get_body(0, ut as u8, 32, 0);
        let solid = sp.pixels.iter().filter(|&&p| (p & OPAQUE_FLAG) == OPAQUE_FLAG).count();
        assert!(solid > 40, "Unit {} ({}) has too few solid pixels ({})", def.code, def.name, solid);
    }

    // Audit every unique sheet at key angles for border-pixel clipping
    for (idx, sheet) in atlas.units.iter().chain(atlas.extra_sheets.iter()).enumerate() {
        let mut touches_edge = false;
        for f in (0..sheet.facings).step_by((sheet.facings / 8).max(1)) {
            let sp = &sheet.body[0][f];
            for x in 0..sp.w {
                if (sp.pixels[x] & OPAQUE_FLAG) == OPAQUE_FLAG
                    || (sp.pixels[(sp.h - 1) * sp.w + x] & OPAQUE_FLAG) == OPAQUE_FLAG
                {
                    touches_edge = true;
                }
            }
            for y in 0..sp.h {
                if (sp.pixels[y * sp.w] & OPAQUE_FLAG) == OPAQUE_FLAG
                    || (sp.pixels[y * sp.w + (sp.w - 1)] & OPAQUE_FLAG) == OPAQUE_FLAG
                {
                    touches_edge = true;
                }
            }
        }
        if touches_edge {
            eprintln!("  [WARN] Sheet #{idx:02} ({} / {}) touches sprite canvas border!", sheet.code, sheet.name);
            clipped_sheets += 1;
        }
    }
    println!(
        " 92-Unit Audit           : PASS (core={}, extra={}, total={} sheets, edge-touch={})",
        atlas.units.len(),
        atlas.extra_sheets.len(),
        atlas.total_unit_sheets(),
        clipped_sheets
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let t0 = Instant::now();
    let atlas = SpriteAtlas::new();
    let bake_ms = t0.elapsed().as_secs_f64() * 1000.0;

    println!("==========================================================================");
    println!(" NEON ORDER // Dota 2 Silhouette 33-Chassis x 3-Faction Sprite Baker");
    println!("==========================================================================");
    println!(
        " Atlas Load / Bake Time  : {:.1} ms ({} units -> {} unique sheets, NOA8_PAR)",
        bake_ms,
        NUM_UNIT_TYPES,
        atlas.total_unit_sheets()
    );
    verify_all_92_units(&atlas);

    if args.len() >= 3 && args[1] == "--showcase" {
        let out_path = &args[2];
        if let Some(parent) = std::path::Path::new(out_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let t1 = Instant::now();
        atlas.write_silhouette_showcase(out_path).expect("write silhouette showcase");
        let ms = t1.elapsed().as_secs_f64() * 1000.0;
        println!(" Silhouette Showcase PNG : {} ({:.1} ms)", out_path, ms);
        return;
    }

    let out_dir = args.get(1).cloned().unwrap_or_else(|| "assets/sprites".to_string());
    let t1 = Instant::now();
    let count = atlas.export_all_sheets(&out_dir).expect("export sprite sheets");
    let export_ms = t1.elapsed().as_secs_f64() * 1000.0;

    println!(" Exported PNG Sheets     : {} files + manifest.json in {:.1} ms", count, export_ms);
    println!(" Output Directory        : {}", out_dir);
    println!(" Master Rotation Sheet   : {}/master_rotation_showcase.png", out_dir);
    println!(" 3-Faction Silhouette PNG: {}/silhouette_showcase.png", out_dir);
}
