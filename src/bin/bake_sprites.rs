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
use neon_order::engine::types::{BLDG_ROOF_Z_PX, NUM_UNIT_TYPES, UNIT_DEFS};
use neon_order::render::iso_baker::OPAQUE_FLAG;
use neon_order::render::sprites::SpriteAtlas;

/// All 15 previously-shared `(faction, chassis_kind)` groups (35 units total)
/// that must each exhibit unmistakable bespoke pixel silhouettes!
const FIFTEEN_BESPOKE_GROUPS: [(&str, bool, &[u8]); 15] = [
    ("AEGIS ART_MORTAR",     false, &[23, 25]),
    ("AEGIS ART_SPH",        false, &[24, 26]),
    ("AEGIS INF_LINE",       true,  &[13, 18]),
    ("AEGIS INF_SHIELD",     true,  &[0, 16]),
    ("AEGIS MECH_STRIDER",   false, &[7, 11, 21]),
    ("CHIMERA AIR_RECON",    false, &[65, 75]),
    ("CHIMERA ART_MLRS",     false, &[84, 85]),
    ("CHIMERA INF_PHASE",    true,  &[68, 72, 78]),
    ("CHIMERA MECH_SPIDER",  false, &[63, 77, 79, 82]),
    ("CHIMERA VEH_HOVER",    false, &[74, 81]),
    ("FERRUM ART_MLRS",      false, &[56, 57]),
    ("FERRUM INF_ATGM",      true,  &[38, 39]),
    ("FERRUM INF_LINE",      true,  &[35, 41]),
    ("FERRUM VEH_EW",        false, &[48, 60]),
    ("FERRUM VEH_MBT",       false, &[32, 49, 50]),
];

fn verify_all_92_units(atlas: &SpriteAtlas) {
    // 1. Strict 1:1 92-unique-sheet contract (11 core + 81 extra = 92, zero shared sheets!)
    assert_eq!(atlas.units.len(), 11, "Core Aegis units must stay exact len=11!");
    assert_eq!(atlas.extra_sheets.len(), 81, "Expected 81 bespoke extra sheets (11 + 81 = 92)!");
    assert_eq!(atlas.total_unit_sheets(), NUM_UNIT_TYPES, "Expected 92 unique unit sheets total!");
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

    // 4. Verify genuine pixel silhouette separation across ALL pairs inside all 15 previously-shared groups!
    let mut total_pairs = 0usize;
    let mut min_inf_xor = usize::MAX;
    let mut min_heavy_xor = usize::MAX;
    for &(grp_name, is_inf, members) in &FIFTEEN_BESPOKE_GROUPS {
        let min_req = if is_inf { 45usize } else { 100usize };
        let mut grp_min = usize::MAX;
        for i in 0..members.len() {
            for j in (i + 1)..members.len() {
                let ua = members[i];
                let ub = members[j];
                let xor0 = atlas.composite_silhouette_xor(ua, ub, 0);
                let xor32 = atlas.composite_silhouette_xor(ua, ub, 32);
                let xd = xor0.min(xor32);
                assert!(
                    xd >= min_req,
                    "Group {} pair [{}] {} vs [{}] {} silhouette too similar (xor0={}, xor32={}, need >= {})!",
                    grp_name, ua, UNIT_DEFS[ua as usize].code, ub, UNIT_DEFS[ub as usize].code, xor0, xor32, min_req
                );
                grp_min = grp_min.min(xd);
                if is_inf {
                    min_inf_xor = min_inf_xor.min(xd);
                } else {
                    min_heavy_xor = min_heavy_xor.min(xd);
                }
                total_pairs += 1;
            }
        }
        println!("   [OK] {:20} ({} units) -> min pairwise XOR = {:4} px (req >= {})", grp_name, members.len(), grp_min, min_req);
    }

    println!(
        " 92-Unit Audit           : PASS (core={}, extra={}, total={} sheets, edge-touch={})",
        atlas.units.len(),
        atlas.extra_sheets.len(),
        atlas.total_unit_sheets(),
        clipped_sheets
    );
    println!(
        " 15-Group Distinctness   : PASS ({} pairs checked | min inf XOR={} >= 45, min heavy XOR={} >= 100)",
        total_pairs, min_inf_xor, min_heavy_xor
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let t0 = Instant::now();
    let atlas = SpriteAtlas::new();
    let bake_ms = t0.elapsed().as_secs_f64() * 1000.0;

    println!("==========================================================================");
    println!(" NEON ORDER // 92 Bespoke Per-Unit 3D-to-Pixel Isometric Sprite Baker");
    println!("==========================================================================");
    println!(
        " Atlas Load / Bake Time  : {:.1} ms ({} units -> {} unique sheets, NOA9_PAR)",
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
