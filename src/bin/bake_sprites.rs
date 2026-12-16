// ============================================================================
// NEON ORDER (Rust) — Standalone Isometric Sprite Sheet & Showcase Exporter
// Usage:
//   cargo run --release --bin bake_sprites -- [output_dir]
//   cargo run --release --bin bake_sprites -- --showcase <path/to/silhouette_showcase.png>
//   cargo run --release --bin bake_sprites -- --bespoke-showcase <path/to/bespoke_variants_showcase.png>
// Bakes/loads all 92 bespoke per-unit 3D-to-pixel isometric sprite sheets (ZERO reuse!)
// using the parallel NOA9_PAR disk cache, audits scale / edge-touch / silhouette separation,
// and exports PNGs.
// ============================================================================

use std::time::Instant;
use neon_order::engine::types::{NUM_UNIT_TYPES, UNIT_DEFS};
use neon_order::render::iso_baker::OPAQUE_FLAG;
use neon_order::render::sprites::SpriteAtlas;

fn verify_all_137_units(atlas: &SpriteAtlas) {
    // 1. Strict 1:1 137-unique-sheet contract (11 core + 126 extra = 137, zero shared sheets!)
    assert_eq!(atlas.units.len(), 11, "Core Aegis units must stay exact len=11!");
    assert_eq!(atlas.extra_sheets.len(), NUM_UNIT_TYPES - 11, "Expected {} bespoke extra sheets!", NUM_UNIT_TYPES - 11);
    assert_eq!(atlas.total_unit_sheets(), NUM_UNIT_TYPES, "Expected {} unique unit sheets total!", NUM_UNIT_TYPES);
    for ut in 0..NUM_UNIT_TYPES {
        assert_eq!(
            atlas.unit_sheet_map[ut], ut as u16,
            "Unit #{ut} ({}) must map 1:1 to its own bespoke sheet (got {})!",
            UNIT_DEFS[ut].code, atlas.unit_sheet_map[ut]
        );
    }

    // 2. Verify scale ratios & opaque pixel density across all 92 units
    let mut clipped_sheets = 0usize;
    for (ut, def) in UNIT_DEFS.iter().enumerate() {
        let sheet = atlas.unit_sheet(ut as u8);
        let eff_h = (sheet.frame_h as f32) * sheet.render_scale;
        if def.squad_size > 1 {
            assert!(
                sheet.frame_w >= 46 && sheet.frame_h >= 46 && (14.0..=28.0).contains(&eff_h),
                "Infantry {} ({}) scale out of bounds: {}x{} eff_h={:.1}",
                def.code, def.name, sheet.frame_w, sheet.frame_h, eff_h
            );
        } else if def.is_air {
            assert!(sheet.frame_w >= 64, "Air unit {} too small: {}", def.code, sheet.frame_w);
        } else if matches!(def.chassis_kind, 20..=22) {
            assert!(sheet.frame_w >= 112 && eff_h >= 46.0 && sheet.turret.is_some(), "Mech {} invalid spec: {}x{} eff_h={:.1}", def.code, sheet.frame_w, sheet.frame_h, eff_h);
        } else {
            assert!(sheet.frame_w >= 90 && eff_h >= 34.0, "Vehicle {} invalid spec: {}x{} eff_h={:.1}", def.code, sheet.frame_w, sheet.frame_h, eff_h);
        }
        let sp = atlas.get_body(0, ut as u8, 32, 0);
        let solid = sp.pixels.iter().filter(|&&p| (p & OPAQUE_FLAG) == OPAQUE_FLAG).count();
        assert!(solid > 40, "Unit {} ({}) has too few solid pixels ({})", def.code, def.name, solid);
    }

    // 3. Audit EVERY unique sheet (all facings of both body & turret) for border-pixel clipping!
    for (idx, sheet) in atlas.units.iter().chain(atlas.extra_sheets.iter()).enumerate() {
        let mut touches_edge = false;
        let check_sprite = |sp: &neon_order::render::sprites::Sprite| -> bool {
            for x in 0..sp.w {
                if (sp.pixels[x] & OPAQUE_FLAG) == OPAQUE_FLAG
                    || (sp.pixels[(sp.h - 1) * sp.w + x] & OPAQUE_FLAG) == OPAQUE_FLAG
                {
                    return true;
                }
            }
            for y in 0..sp.h {
                if (sp.pixels[y * sp.w] & OPAQUE_FLAG) == OPAQUE_FLAG
                    || (sp.pixels[y * sp.w + (sp.w - 1)] & OPAQUE_FLAG) == OPAQUE_FLAG
                {
                    return true;
                }
            }
            false
        };
        if sheet.body[0].iter().take(sheet.facings).any(check_sprite) {
            touches_edge = true;
        }
        if !touches_edge
            && let Some(tur) = &sheet.turret
            && tur[0].iter().take(sheet.facings).any(check_sprite)
        {
            touches_edge = true;
        }
        if touches_edge {
            eprintln!("  [WARN] Sheet #{idx:02} ({} / {}) touches sprite canvas border!", sheet.code, sheet.name);
            clipped_sheets += 1;
        }
    }
    assert_eq!(clipped_sheets, 0, "Zero sprite sheets may touch canvas border (got {clipped_sheets})!");

    // 4. Verify genuine pixel silhouette separation across EVERY same-faction pair sharing a chassis_kind (ALL 137 units!)
    let mut total_pairs = 0usize;
    let mut min_inf_xor = usize::MAX;
    let mut min_heavy_xor = usize::MAX;
    for ua in 0..NUM_UNIT_TYPES {
        for ub in (ua + 1)..NUM_UNIT_TYPES {
            let da = &UNIT_DEFS[ua];
            let db = &UNIT_DEFS[ub];
            if da.faction != db.faction || da.chassis_kind != db.chassis_kind {
                continue;
            }
            let is_inf = da.squad_size > 1 && db.squad_size > 1;
            let min_req = if is_inf { 35usize } else { 85usize };
            let xor0 = atlas.composite_silhouette_xor(ua as u8, ub as u8, 0);
            let xor32 = atlas.composite_silhouette_xor(ua as u8, ub as u8, 32);
            let xd = xor0.max(xor32);
            assert!(
                xd >= min_req,
                "Same-faction chassis pair [{}] {} vs [{}] {} silhouette too similar (xor0={}, xor32={}, need >= {})!",
                ua, da.code, ub, db.code, xor0, xor32, min_req
            );
            if is_inf {
                min_inf_xor = min_inf_xor.min(xd);
            } else {
                min_heavy_xor = min_heavy_xor.min(xd);
            }
            total_pairs += 1;
        }
    }

    println!(
        " 137-Unit Audit          : PASS (core={}, extra={}, total={} sheets, edge-touch={})",
        atlas.units.len(),
        atlas.extra_sheets.len(),
        atlas.total_unit_sheets(),
        clipped_sheets
    );
    println!(
        " All-Chassis Distinctness: PASS ({} same-faction pairs checked | min inf XOR={} >= 35, min heavy XOR={} >= 85)",
        total_pairs, min_inf_xor, min_heavy_xor
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let t0 = Instant::now();
    let atlas = SpriteAtlas::new();
    let bake_ms = t0.elapsed().as_secs_f64() * 1000.0;

    println!("==========================================================================");
    println!(" NEON ORDER // 137 Bespoke Per-Unit 3D-to-Pixel Isometric Sprite Baker");
    println!("==========================================================================");
    println!(
        " Atlas Load / Bake Time  : {:.1} ms ({} units -> {} unique sheets, NOA10PAR)",
        bake_ms,
        NUM_UNIT_TYPES,
        atlas.total_unit_sheets()
    );
    verify_all_137_units(&atlas);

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

    if args.len() >= 3 && args[1] == "--wave2-showcase" {
        let out_path = &args[2];
        if let Some(parent) = std::path::Path::new(out_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let t1 = Instant::now();
        atlas.write_wave2_showcase(out_path).expect("write wave2 showcase");
        let ms = t1.elapsed().as_secs_f64() * 1000.0;
        println!(" Wave 2 (+45 Units) PNG  : {} ({:.1} ms)", out_path, ms);
        return;
    }

    if args.len() >= 3 && args[1] == "--bespoke-showcase" {
        let out_path = &args[2];
        if let Some(parent) = std::path::Path::new(out_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let t1 = Instant::now();
        atlas.write_bespoke_variants_showcase(out_path).expect("write bespoke variants showcase");
        let ms = t1.elapsed().as_secs_f64() * 1000.0;
        println!(" Bespoke Variants PNG    : {} ({:.1} ms)", out_path, ms);
        return;
    }

    if args.len() >= 3 && args[1] == "--web-icons" {
        let out_dir = &args[2];
        let t1 = Instant::now();
        let n = atlas.export_web_icons(out_dir).expect("export web icons");
        let ms = t1.elapsed().as_secs_f64() * 1000.0;
        println!(" Exported Web Unit Icons : {} transparent 128x128 PNGs -> {} ({:.1} ms)", n, out_dir, ms);
        return;
    }

    let out_dir = args.get(1).cloned().unwrap_or_else(|| "assets/sprites".to_string());
    let t1 = Instant::now();
    let count = atlas.export_all_sheets(&out_dir).expect("export sprite sheets");
    atlas.write_bespoke_variants_showcase(&format!("{out_dir}/bespoke_variants_showcase.png")).expect("write bespoke variants showcase");
    let export_ms = t1.elapsed().as_secs_f64() * 1000.0;

    println!(" Exported PNG Sheets     : {} files + manifest.json in {:.1} ms", count + 1, export_ms);
    println!(" Output Directory        : {}", out_dir);
    println!(" Master Rotation Sheet   : {}/master_rotation_showcase.png", out_dir);
    println!(" 3-Faction Silhouette PNG: {}/silhouette_showcase.png", out_dir);
    println!(" 15-Group Bespoke PNG    : {}/bespoke_variants_showcase.png", out_dir);
}
