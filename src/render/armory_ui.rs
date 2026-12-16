// ============================================================================
// NEON ORDER — Unified Studio Armory, Army Creation & Platoon OOB Renderer
//
// Marries the Armory straight into our Obsidian Glass x Space Grotesk x
// IBM Plex Mono x WARNO design language:
//   - Faction chromatic top header + emblems + inline Army Rename + Deck Codes
//   - Direct button to WARNO 3-Column Regiment Browser (54 Official + Custom)
//   - C3: 7-Tab 50-AP Deck Matrix with sleek dark-glass unit cards & AP meter
//   - C4: Unit Browser with live Trait Filter Chips (CMD/ERA/SHK/GSR/SNP/FWD/...)
//   - C5: Platoon Order of Battle (10 Platoons) with inline Platoon Renaming,
//         Formation doctrines, and Combined-Arms readiness pills (CV / REC / AA)
//   - Right WARNO Spec Dossier: 32-dir turntable, 4-side Armor bars (F/S/R/ERA),
//     structured Weapon/Ballistics telemetry, Counterplay & Card Editor!
// ============================================================================

use crate::engine::deck::{save_army, ArmyDeck};
use crate::engine::factions::{
    faction_transports, faction_units_in_tab, FACTION_META, NUM_LAUNCH_FACTIONS, UNIT_DEFS,
};
use crate::engine::types::*;
use crate::render::framebuffer::{ArmoryLayout, ArmoryUiState, Rect};
use crate::render::menu_art::{blit_emblem, blit_plate_cover, menu_art, PlateId};
use crate::render::sprites::SpriteAtlas;
use crate::render::ttf_font::{
    draw_ttf, draw_ttf_centered, draw_ttf_clipped, draw_ttf_right, draw_ttf_wrapped, FontFace,
};
use crate::render::ui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArmoryExtraAction {
    None,
    OpenRegimentBrowser,
    StartRenameArmy,
    StartRenamePlatoon(usize),
    ToggleCodeModal,
    ImportDeckCode,
    SetTraitFilter(u8),
}

pub const TRAIT_FILTERS: [(&str, u32); 10] = [
    ("ALL", 0),
    ("CMD", 1),
    ("ERA", 2),
    ("SHK", TRAIT_SHOCK),
    ("RSL", TRAIT_RESOLUTE),
    ("GSR", TRAIT_GSR),
    ("SNP", TRAIT_SNIPER),
    ("FWD", 3),
    ("AMP", TRAIT_AMPHIBIOUS),
    ("THM", 4),
];

pub fn unit_matches_trait_filter(unit_id: u8, filter_idx: u8) -> bool {
    if filter_idx == 0 || (unit_id as usize) >= UNIT_DEFS.len() {
        return true;
    }
    let d = &UNIT_DEFS[unit_id as usize];
    match filter_idx {
        1 => d.is_command,
        2 => d.era > 0,
        3 => (d.traits & TRAIT_SHOCK) != 0,
        4 => (d.traits & TRAIT_RESOLUTE) != 0,
        5 => (d.traits & TRAIT_GSR) != 0,
        6 => (d.traits & TRAIT_SNIPER) != 0,
        7 => d.deploy_tier >= DEPLOY_RECON,
        8 => (d.traits & TRAIT_AMPHIBIOUS) != 0,
        9 => matches!(d.dmg_family, DMG_THERMOBARIC | DMG_NEURO_TOXIN),
        _ => true,
    }
}

pub fn filtered_picker_units(faction: u8, tab: u8, filter_idx: u8) -> Vec<u8> {
    faction_units_in_tab(faction, tab)
        .into_iter()
        .filter(|&u| unit_matches_trait_filter(u, filter_idx))
        .collect()
}

fn formation_short(f: u8) -> &'static str {
    match f {
        FORM_LINE => "LINE",
        FORM_WEDGE => "WEDGE",
        FORM_COLUMN => "COLUMN",
        FORM_SPREAD => "SPREAD",
        _ => "KEEP",
    }
}

fn vet_stars_str(vet: u8) -> &'static str {
    match vet {
        1 => "*",
        2 => "**",
        3 => "***",
        _ => "",
    }
}

fn tab_short(t: usize) -> &'static str {
    match t {
        0 => "LOG",
        1 => "INF",
        2 => "REC",
        3 => "ARM",
        4 => "ART",
        5 => "AA/EW",
        _ => "VTL",
    }
}

/// Studio-grade Armory renderer using `ArmoryLayout` + extra interactive hit targets!
#[allow(clippy::too_many_arguments)]
pub fn draw_studio_armory(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    lay: &ArmoryLayout,
    armory: &mut ArmoryUiState,
    atlas: &SpriteAtlas,
    mouse_x: i32,
    mouse_y: i32,
) {
    let w = bw as i32;
    let h = bh as i32;
    armory.extra_hits.clear();

    let fac_id = armory.active_deck.faction;
    let (fac_col, fac_hi, fac_wash) = faction_palette(fac_id);
    let meta = &FACTION_META[(fac_id as usize) % NUM_LAUNCH_FACTIONS];

    // 1. Subtle darkened faction artwork backdrop behind the whole Armory!
    blit_plate_cover(buf, bw, bh, Rect::new(0, 0, w, h), menu_art().plate(PlateId::Faction(fac_id)), 0.35, 0.22, 0.4);
    fill_rect_a(buf, bw, bh, 0, 0, w, h, COL_VOID, 210);

    // 2. Top Studio Header Bar (Obsidian Glass + 2px Faction Chromatic Edge)
    let hdr = lay.header_rect;
    fill_rect_a(buf, bw, bh, hdr.x, hdr.y, hdr.w, hdr.h, COL_GLASS, 242);
    fill_rect_a(buf, bw, bh, hdr.x, hdr.y, hdr.w, 2, fac_col, 255);
    fill_rect_a(buf, bw, bh, hdr.x, hdr.y + hdr.h - 1, hdr.w, 1, COL_LINE_FRAME, 220);

    // Back button
    draw_ui_btn(buf, bw, bh, lay.btn_back, "< BACK", BtnStyle::DarkPlate, lay.btn_back.contains(mouse_x, mouse_y), false, 11.5);

    // 3 Faction tabs with tinted faction accents
    for fi in 0..NUM_LAUNCH_FACTIONS {
        let r = lay.fac_tabs[fi];
        let (fc, _, _) = faction_palette(fi as u8);
        let sel = fac_id == fi as u8 && armory.preview_expansion.is_none();
        let hov = r.contains(mouse_x, mouse_y);
        if sel {
            fill_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, fc, 255);
            draw_ttf_centered(buf, bw, bh, r.x + r.w / 2, r.y + 5, FACTION_META[fi].code, FontFace::GroteskBold, 12.0, COL_INK_INVERT, 0.8);
        } else {
            fill_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, COL_RECESS, if hov { 230 } else { 195 });
            stroke_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, if hov { fc } else { COL_LINE_FRAME }, 210);
            draw_ttf_centered(buf, bw, bh, r.x + r.w / 2, r.y + 5, FACTION_META[fi].code, FontFace::GroteskMed, 12.0, if hov { COL_INK_PRIMARY } else { COL_INK_MUTED }, 0.8);
        }
    }

    // Extra Studio buttons inside the gap between Factions & Army Name box: [54 REGIMENTS] + [CODE]
    if lay.exp_tabs[0].w > 0 {
        let reg_r = Rect::new(lay.exp_tabs[0].x, lay.exp_tabs[0].y, lay.exp_tabs[0].w * 2 + 3, lay.exp_tabs[0].h);
        let code_r = Rect::new(reg_r.x + reg_r.w + 6, reg_r.y, lay.exp_tabs[0].w + 18, reg_r.h);
        draw_ui_btn(buf, bw, bh, reg_r, "REGIMENTS", BtnStyle::DarkPlate, reg_r.contains(mouse_x, mouse_y), false, 11.0);
        draw_ui_btn(buf, bw, bh, code_r, "DECK CODE", BtnStyle::DarkPlate, code_r.contains(mouse_x, mouse_y), armory.show_code_modal, 11.0);
        armory.extra_hits.push((reg_r, ArmoryExtraAction::OpenRegimentBrowser));
        armory.extra_hits.push((code_r, ArmoryExtraAction::ToggleCodeModal));
    }

    // Saved Army Controls (< [ARMY NAME - click to rename!] > NEW SAVE CLONE DEL)
    draw_ui_btn(buf, bw, bh, lay.btn_army_prev, "<", BtnStyle::DarkPlate, lay.btn_army_prev.contains(mouse_x, mouse_y), false, 12.0);
    draw_ui_btn(buf, bw, bh, lay.btn_army_next, ">", BtnStyle::DarkPlate, lay.btn_army_next.contains(mouse_x, mouse_y), false, 12.0);
    let nb = lay.army_name_box;
    let nb_hov = nb.contains(mouse_x, mouse_y);
    fill_rect_a(buf, bw, bh, nb.x, nb.y, nb.w, nb.h, COL_RECESS, 245);
    if armory.editing_army_name {
        draw_glow_rect(buf, bw, bh, nb, COL_FOCUS_CORE, COL_FOCUS_GLOW);
    } else {
        stroke_rect_a(buf, bw, bh, nb.x, nb.y, nb.w, nb.h, if nb_hov { fac_col } else { COL_LINE_FRAME }, 220);
    }
    let name_disp = if armory.editing_army_name {
        format!("{}_", armory.active_deck.name)
    } else {
        armory.active_deck.name.clone()
    };
    draw_ttf_clipped(
        buf,
        bw,
        bh,
        nb.x + 8,
        nb.y + 5,
        &name_disp,
        FontFace::GroteskBold,
        12.5,
        if armory.editing_army_name { COL_FOCUS_CORE } else { COL_INK_PRIMARY },
        255,
        0.5,
        Some(Rect::new(nb.x + 4, nb.y, nb.w - 8, nb.h)),
    );
    armory.extra_hits.push((nb, ArmoryExtraAction::StartRenameArmy));

    draw_ui_btn(buf, bw, bh, lay.btn_new, "NEW", BtnStyle::DarkPlate, lay.btn_new.contains(mouse_x, mouse_y), false, 11.0);
    draw_ui_btn(buf, bw, bh, lay.btn_save, "SAVE", BtnStyle::DarkPlate, lay.btn_save.contains(mouse_x, mouse_y), false, 11.0);
    draw_ui_btn(buf, bw, bh, lay.btn_clone, "CLONE", BtnStyle::DarkPlate, lay.btn_clone.contains(mouse_x, mouse_y), false, 11.0);
    draw_ui_btn(buf, bw, bh, lay.btn_del, "DEL", BtnStyle::DarkPlate, lay.btn_del.contains(mouse_x, mouse_y), false, 11.0);

    // Row 2 of Header: Faction Emblem + Motto + AP Bar + View Toggle + Validation + SET BLUE / SET RED
    blit_emblem(buf, bw, bh, Rect::new(10, 36, 28, 28), menu_art().emblem(fac_id), fac_hi, 240);
    draw_ttf(buf, bw, bh, 44, 38, meta.name, FontFace::GroteskBold, 13.0, fac_col, 0.8);
    draw_ttf(buf, bw, bh, 44, 53, meta.motto, FontFace::MonoReg, 10.0, COL_INK_MUTED, 0.5);

    // AP Progress Bar
    let ap_used = armory.active_deck.used_ap();
    let ap_r = lay.ap_bar_rect;
    fill_rect_a(buf, bw, bh, ap_r.x, ap_r.y + 3, ap_r.w, 10, COL_RECESS, 240);
    stroke_rect_a(buf, bw, bh, ap_r.x, ap_r.y + 3, ap_r.w, 10, COL_LINE_FRAME, 210);
    let fill_w = (((ap_used.min(MAX_DECK_AP) as i32) * (ap_r.w - 2)) / (MAX_DECK_AP as i32)).max(0);
    let ap_col = if ap_used > MAX_DECK_AP { COL_SIGNAL } else { fac_col };
    fill_rect_a(buf, bw, bh, ap_r.x + 1, ap_r.y + 4, fill_w, 8, ap_col, 255);
    let ap_txt = format!("AP:{}/{}  {}C  {}U", ap_used, MAX_DECK_AP, armory.active_deck.cards.len(), armory.active_deck.total_units());
    draw_ttf(buf, bw, bh, ap_r.x + ap_r.w + 8, ap_r.y + 1, &ap_txt, FontFace::MonoBold, 11.0, COL_INK_PRIMARY, 0.3);

    // View toggles [BY TAB] [PLATOONS]
    draw_ui_btn(buf, bw, bh, lay.btn_view_tabs, "BY TAB", BtnStyle::DarkPlate, lay.btn_view_tabs.contains(mouse_x, mouse_y), !armory.platoon_view, 11.0);
    draw_ui_btn(buf, bw, bh, lay.btn_view_platoons, "PLATOONS", BtnStyle::DarkPlate, lay.btn_view_platoons.contains(mouse_x, mouse_y), armory.platoon_view, 11.0);

    // Validation badge
    let vr = lay.valid_badge_rect;
    let valid_ok = armory.active_deck.validate().is_ok();
    fill_rect_a(buf, bw, bh, vr.x, vr.y, vr.w, vr.h, if valid_ok { 0x0B2B22 } else { COL_SIGNAL_WASH }, 235);
    stroke_rect_a(buf, bw, bh, vr.x, vr.y, vr.w, vr.h, if valid_ok { COL_SEM_READY } else { COL_SIGNAL }, 230);
    draw_ttf_centered(
        buf,
        bw,
        bh,
        vr.x + vr.w / 2,
        vr.y + 5,
        if valid_ok { "BATTLE READY" } else { "NEEDS CMD CV" },
        FontFace::MonoBold,
        10.5,
        if valid_ok { COL_SEM_READY } else { COL_SIGNAL },
        0.5,
    );

    // SET BLUE / SET RED buttons
    draw_ui_btn(buf, bw, bh, lay.btn_launch_deck, "SET BLUE", BtnStyle::SolidAccent(COL_SEM_ALLY), lay.btn_launch_deck.contains(mouse_x, mouse_y), false, 11.0);
    draw_ui_btn(buf, bw, bh, lay.btn_launch_red, "SET RED", BtnStyle::SolidAccent(COL_SIGNAL), lay.btn_launch_red.contains(mouse_x, mouse_y), false, 11.0);

    // 3. LEFT MATRIX AREA (BY TAB or PLATOONS OOB)
    draw_glass_panel(buf, bw, bh, lay.matrix_rect, 224, None);
    let mut hovered_unit: Option<u8> = None;

    if armory.platoon_view {
        draw_platoon_oob_view(buf, bw, bh, lay, armory, atlas, mouse_x, mouse_y, fac_col, fac_wash, &mut hovered_unit);
    } else {
        draw_tab_matrix_view(buf, bw, bh, lay, armory, atlas, mouse_x, mouse_y, fac_col, fac_wash, &mut hovered_unit);
    }

    // 4. UNIT BROWSER / PICKER MODAL (if open over Matrix)
    if let Some(ptab) = armory.picker_tab {
        draw_studio_unit_picker(buf, bw, bh, lay, armory, atlas, ptab, mouse_x, mouse_y, fac_col, &mut hovered_unit);
    }

    // 5. DECK CODE IMPORT/EXPORT MODAL (if open)
    if armory.show_code_modal {
        draw_deck_code_modal(buf, bw, bh, lay.matrix_rect, armory, mouse_x, mouse_y, fac_col);
    }

    // 6. RIGHT WARNO SPEC DOSSIER SIDEBAR
    let inspect_u = hovered_unit
        .or_else(|| armory.selected_card_idx.and_then(|i| armory.active_deck.cards.get(i).map(|c| c.unit_type)))
        .unwrap_or(armory.inspected_unit);
    draw_warno_dossier_sidebar(buf, bw, bh, lay, armory, atlas, inspect_u, mouse_x, mouse_y, fac_col, fac_hi);
}

fn draw_armory_card_slot(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    r: Rect,
    card_idx: usize,
    deck: &ArmyDeck,
    atlas: &SpriteAtlas,
    selected: bool,
    hovered: bool,
    fac_col: u32,
    fac_wash: u32,
) {
    let card = deck.cards[card_idx];
    let ut = card.unit_type as usize;
    if ut >= UNIT_DEFS.len() {
        return;
    }
    let def = &UNIT_DEFS[ut];
    let bg = if selected { fac_wash } else if hovered { COL_ELEV } else { COL_RECESS };
    fill_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, bg, 238);
    if selected {
        draw_glow_rect(buf, bw, bh, r, fac_col, fac_col);
    } else {
        stroke_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, if hovered { COL_LINE_HOVER } else { COL_LINE_FRAME }, 200);
    }

    // Top row: Unit Code + Vet Stars left, REQ Cost right
    let hdr = format!("{}{}", def.code, vet_stars_str(card.vet));
    draw_ttf(buf, bw, bh, r.x + 5, r.y + 3, &hdr, FontFace::MonoBold, 10.5, if selected { COL_INK_PRIMARY } else { COL_SEM_REQ }, 0.2);
    let trn_cost = if card.transport_type != NO_TRANSPORT && (card.transport_type as usize) < UNIT_DEFS.len() {
        UNIT_DEFS[card.transport_type as usize].cost
    } else {
        0
    };
    draw_ttf_right(buf, bw, bh, r.x + r.w - 5, r.y + 3, &format!("{}", def.cost + trn_cost), FontFace::MonoBold, 10.5, COL_INK_PRIMARY, 0.0);

    // Unit Name (if card wide enough)
    if r.h >= 62 {
        draw_ttf_clipped(
            buf,
            bw,
            bh,
            r.x + 5,
            r.y + 15,
            def.name,
            FontFace::GroteskMed,
            10.5,
            COL_INK_BODY,
            255,
            0.0,
            Some(Rect::new(r.x + 4, r.y + 14, r.w - 8, 14)),
        );
    }

    // Baked Isometric Unit Sprite centered (hull + turret!)
    let sp_top = if r.h >= 62 { r.y + 28 } else { r.y + 16 };
    let sp_h = (r.y + r.h - 18 - sp_top).max(16);
    blit_unit_in_box(buf, bw, bh, atlas, 0, ut as u8, 40, 0, Rect::new(r.x + 4, sp_top, r.w - 8, sp_h), 1.35);

    // Bottom badges: Platoon `[1]` left, CMD/TRN + Availability `x4` right
    let plt_key = if card.platoon == 9 { 0 } else { card.platoon + 1 };
    let pb = Rect::new(r.x + 4, r.y + r.h - 16, 18, 13);
    fill_rect_a(buf, bw, bh, pb.x, pb.y, pb.w, pb.h, COL_GLASS, 240);
    stroke_rect_a(buf, bw, bh, pb.x, pb.y, pb.w, pb.h, fac_col, 200);
    draw_ttf_centered(buf, bw, bh, pb.x + 9, pb.y, &format!("{plt_key}"), FontFace::MonoBold, 9.5, fac_col, 0.0);

    if def.is_command {
        draw_ttf(buf, bw, bh, r.x + 25, r.y + r.h - 15, "CMD", FontFace::MonoBold, 9.5, COL_SEM_REQ, 0.2);
    } else if card.transport_type != NO_TRANSPORT && (card.transport_type as usize) < UNIT_DEFS.len() {
        draw_ttf(buf, bw, bh, r.x + 25, r.y + r.h - 15, &format!("+{}", UNIT_DEFS[card.transport_type as usize].code), FontFace::MonoReg, 9.5, COL_FOCUS_CORE, 0.0);
    }
    let avail = def.avail_by_vet[(card.vet as usize).min(3)];
    draw_ttf_right(buf, bw, bh, r.x + r.w - 5, r.y + r.h - 15, &format!("x{avail}"), FontFace::MonoBold, 10.0, COL_SEM_READY, 0.0);
}

#[allow(clippy::too_many_arguments)]
fn draw_tab_matrix_view(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    lay: &ArmoryLayout,
    armory: &ArmoryUiState,
    atlas: &SpriteAtlas,
    mouse_x: i32,
    mouse_y: i32,
    fac_col: u32,
    fac_wash: u32,
    hovered_unit: &mut Option<u8>,
) {
    let meta = &FACTION_META[(armory.active_deck.faction as usize) % NUM_LAUNCH_FACTIONS];
    for t in 0..NUM_TABS {
        let hr = lay.tab_hdr_rects[t];
        let tab_cards: Vec<usize> = armory
            .active_deck
            .cards
            .iter()
            .enumerate()
            .filter(|(_, c)| (c.unit_type as usize) < UNIT_DEFS.len() && UNIT_DEFS[c.unit_type as usize].tab == t as u8)
            .map(|(i, _)| i)
            .collect();
        let max_slots = meta.slot_costs[t].len();

        fill_rect_a(buf, bw, bh, hr.x, hr.y, hr.w, hr.h, COL_RECESS, 235);
        fill_rect_a(buf, bw, bh, hr.x, hr.y, 2, hr.h, fac_col, 220);
        stroke_rect_a(buf, bw, bh, hr.x, hr.y, hr.w, hr.h, COL_LINE_HAIR, 200);
        draw_ttf_centered(buf, bw, bh, hr.x + hr.w / 2, hr.y + hr.h / 2 - 14, tab_short(t), FontFace::GroteskBold, 12.5, COL_INK_PRIMARY, 0.6);
        draw_ttf_centered(buf, bw, bh, hr.x + hr.w / 2, hr.y + hr.h / 2 + 2, &format!("{}/{}", tab_cards.len(), max_slots), FontFace::MonoReg, 10.5, COL_INK_MUTED, 0.2);

        for s_idx in 0..8usize {
            let sr = lay.slot_rects[t][s_idx];
            if s_idx >= max_slots {
                fill_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, COL_VOID, 130);
                stroke_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, COL_LINE_HAIR, 95);
                continue;
            }
            let hov = sr.contains(mouse_x, mouse_y);
            if let Some(&card_idx) = tab_cards.get(s_idx) {
                let sel = armory.selected_card_idx == Some(card_idx);
                draw_armory_card_slot(buf, bw, bh, sr, card_idx, &armory.active_deck, atlas, sel, hov, fac_col, fac_wash);
                if hov {
                    *hovered_unit = Some(armory.active_deck.cards[card_idx].unit_type);
                }
            } else {
                let slot_cost = meta.slot_costs[t][s_idx];
                fill_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, if hov { COL_ELEV } else { COL_RECESS }, if hov { 220 } else { 155 });
                stroke_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, if hov { fac_col } else { COL_LINE_HAIR }, 180);
                draw_ttf_centered(buf, bw, bh, sr.x + sr.w / 2, sr.y + sr.h / 2 - 11, "+", FontFace::GroteskBold, 15.0, if hov { fac_col } else { COL_INK_DIM }, 0.0);
                draw_ttf_centered(buf, bw, bh, sr.x + sr.w / 2, sr.y + sr.h / 2 + 5, &format!("{slot_cost} AP"), FontFace::MonoReg, 10.0, COL_INK_MUTED, 0.2);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_platoon_oob_view(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    lay: &ArmoryLayout,
    armory: &mut ArmoryUiState,
    atlas: &SpriteAtlas,
    mouse_x: i32,
    mouse_y: i32,
    fac_col: u32,
    fac_wash: u32,
    hovered_unit: &mut Option<u8>,
) {
    let meta = &FACTION_META[(armory.active_deck.faction as usize) % NUM_LAUNCH_FACTIONS];
    // Top Quick-Add 7-tab bar + Page Toggle (PLT 1-7 / PLT 8-0)
    draw_ttf(buf, bw, bh, lay.matrix_rect.x + 8, lay.plt_add_tab_btns[0].y + 4, "+ ADD:", FontFace::MonoBold, 10.5, fac_col, 0.8);
    for t in 0..NUM_TABS {
        let br = lay.plt_add_tab_btns[t];
        let cnt = armory.active_deck.cards.iter().filter(|c| UNIT_DEFS[c.unit_type as usize].tab == t as u8).count();
        let max_s = meta.slot_costs[t].len();
        let lbl = if cnt < max_s {
            format!("{} {}/{}", tab_short(t), cnt, max_s)
        } else {
            format!("{} FULL", tab_short(t))
        };
        draw_ui_btn(buf, bw, bh, br, &lbl, BtnStyle::DarkPlate, br.contains(mouse_x, mouse_y), false, 10.0);
    }
    let pg_lbl = if armory.platoon_page == 0 { "PLT 1-7 >" } else { "< PLT 8-0" };
    draw_ui_btn(buf, bw, bh, lay.btn_plt_page, pg_lbl, BtnStyle::DarkPlate, lay.btn_plt_page.contains(mouse_x, mouse_y), armory.platoon_page != 0, 10.5);

    let start_p = if armory.platoon_page == 0 { 0usize } else { 7usize };
    let end_p = if armory.platoon_page == 0 { 7usize } else { MAX_PLATOONS };

    for row in 0..7usize {
        let p = start_p + row;
        if p >= end_p {
            continue;
        }
        let hr = lay.plt_hdr_rects[row];
        let fr = lay.plt_form_btns[row];
        let plt_cards: Vec<usize> = armory
            .active_deck
            .cards
            .iter()
            .enumerate()
            .filter(|(_, c)| c.platoon as usize == p)
            .map(|(i, _)| i)
            .collect();

        // Combined-arms readiness telemetry for this platoon!
        let mut req_sum = 0i32;
        let mut units_sum = 0i32;
        let mut has_cv = false;
        let mut has_rec = false;
        let mut has_aa = false;
        for &ci in &plt_cards {
            let c = armory.active_deck.cards[ci];
            let d = &UNIT_DEFS[c.unit_type as usize];
            let trn_c = if c.transport_type != NO_TRANSPORT && (c.transport_type as usize) < UNIT_DEFS.len() { UNIT_DEFS[c.transport_type as usize].cost } else { 0 };
            req_sum += d.cost + trn_c;
            units_sum += d.avail_by_vet[(c.vet as usize).min(3)] as i32;
            if d.is_command { has_cv = true; }
            if d.tab == TAB_REC { has_rec = true; }
            if d.tab == TAB_AA || d.target_domain == TARGET_AIR || d.target_domain == TARGET_BOTH { has_aa = true; }
        }

        let renaming = armory.editing_platoon == Some(p);
        fill_rect_a(buf, bw, bh, hr.x, hr.y, hr.w, hr.h, COL_RECESS, 235);
        fill_rect_a(buf, bw, bh, hr.x, hr.y, 3, hr.h, if plt_cards.is_empty() { COL_LINE_FRAME } else { fac_col }, 255);
        if renaming {
            draw_glow_rect(buf, bw, bh, hr, COL_FOCUS_CORE, COL_FOCUS_GLOW);
        } else {
            stroke_rect_a(buf, bw, bh, hr.x, hr.y, hr.w, hr.h, COL_LINE_HAIR, 200);
        }

        let p_key = if p == 9 { 0 } else { p + 1 };
        let pname = if renaming {
            format!("[{p_key}] {}_", armory.active_deck.platoons[p].name)
        } else {
            format!("[{p_key}] {}", armory.active_deck.platoons[p].name)
        };
        let name_r = Rect::new(hr.x + 6, hr.y + 4, hr.w - 10, 18);
        draw_ttf_clipped(buf, bw, bh, name_r.x, name_r.y, &pname, FontFace::GroteskBold, 11.5, if renaming { COL_FOCUS_CORE } else { COL_INK_PRIMARY }, 255, 0.2, Some(name_r));
        armory.extra_hits.push((name_r, ArmoryExtraAction::StartRenamePlatoon(p)));

        // Stats + Combined-Arms Readiness Badges (CV / REC / AA)
        let stat_s = format!("{}C  {}U  {}R", plt_cards.len(), units_sum, req_sum);
        draw_ttf(buf, bw, bh, hr.x + 8, hr.y + 23, &stat_s, FontFace::MonoReg, 9.5, COL_INK_MUTED, 0.1);
        if hr.h >= 64 {
            let mut bx = hr.x + 8;
            let by = hr.y + 37;
            for (ok, lbl, col) in [(has_cv, "CV", COL_SEM_REQ), (has_rec, "REC", COL_SEM_READY), (has_aa, "AA", COL_FOCUS_CORE)] {
                let bw_p = 26;
                fill_rect_a(buf, bw, bh, bx, by, bw_p, 13, if ok { COL_ELEV } else { COL_VOID }, 220);
                stroke_rect_a(buf, bw, bh, bx, by, bw_p, 13, if ok { col } else { COL_LINE_HAIR }, 190);
                draw_ttf_centered(buf, bw, bh, bx + bw_p / 2, by + 1, lbl, FontFace::MonoBold, 8.5, if ok { col } else { COL_INK_DIM }, 0.0);
                bx += bw_p + 4;
            }
        }

        // Formation selector pill at bottom of platoon header
        let flbl = format!("FORM: {}", formation_short(armory.active_deck.platoons[p].formation));
        draw_ui_btn(buf, bw, bh, fr, &flbl, BtnStyle::DarkPlate, fr.contains(mouse_x, mouse_y), false, 9.5);

        // 7 Card Slots per Platoon row
        for c_col in 0..7usize {
            let sr = lay.plt_card_rects[row][c_col];
            let hov = sr.contains(mouse_x, mouse_y);
            if let Some(&card_idx) = plt_cards.get(c_col) {
                let sel = armory.selected_card_idx == Some(card_idx);
                draw_armory_card_slot(buf, bw, bh, sr, card_idx, &armory.active_deck, atlas, sel, hov, fac_col, fac_wash);
                if hov {
                    *hovered_unit = Some(armory.active_deck.cards[card_idx].unit_type);
                }
            } else {
                fill_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, COL_VOID, 110);
                stroke_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, COL_LINE_HAIR, 110);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_studio_unit_picker(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    lay: &ArmoryLayout,
    armory: &mut ArmoryUiState,
    atlas: &SpriteAtlas,
    ptab: u8,
    mouse_x: i32,
    mouse_y: i32,
    fac_col: u32,
    hovered_unit: &mut Option<u8>,
) {
    let pr = lay.picker_rect;
    draw_glass_panel(buf, bw, bh, pr, 248, Some(fac_col));

    let units = filtered_picker_units(armory.active_deck.faction, ptab, armory.picker_trait_filter);
    let pages = (units.len() + 11) / 12;
    if armory.picker_page >= pages.max(1) {
        armory.picker_page = 0;
    }

    draw_ttf(
        buf,
        bw,
        bh,
        pr.x + 12,
        pr.y + 10,
        &format!("ADD {} UNIT  ({} MATCHING)", tab_short(ptab as usize), units.len()),
        FontFace::GroteskBold,
        15.0,
        COL_INK_PRIMARY,
        0.8,
    );
    draw_ui_btn(buf, bw, bh, lay.picker_prev_btn, "< PREV", BtnStyle::DarkPlate, lay.picker_prev_btn.contains(mouse_x, mouse_y), false, 10.5);
    draw_ui_btn(buf, bw, bh, lay.picker_next_btn, "NEXT >", BtnStyle::DarkPlate, lay.picker_next_btn.contains(mouse_x, mouse_y), false, 10.5);
    draw_ui_btn(buf, bw, bh, lay.picker_close_btn, "CLOSE [ESC]", BtnStyle::DarkPlate, lay.picker_close_btn.contains(mouse_x, mouse_y), false, 10.5);

    // WARNO Armory Revamp Trait Filter Strip right inside picker header!
    let chip_x0 = pr.x + 250;
    let chip_max_x = lay.picker_prev_btn.x - 10;
    let mut cx = chip_x0;
    for (fi, &(lbl, _)) in TRAIT_FILTERS.iter().enumerate() {
        let cw = (lbl.len() as i32) * 7 + 12;
        if cx + cw > chip_max_x {
            break;
        }
        let cr = Rect::new(cx, pr.y + 9, cw, 20);
        let active = armory.picker_trait_filter == fi as u8;
        let hov = cr.contains(mouse_x, mouse_y);
        fill_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, if active { fac_col } else if hov { COL_ELEV } else { COL_RECESS }, 235);
        stroke_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, if active { fac_col } else { COL_LINE_FRAME }, 200);
        draw_ttf_centered(buf, bw, bh, cr.x + cr.w / 2, cr.y + 3, lbl, FontFace::MonoBold, 9.5, if active { COL_INK_INVERT } else { COL_INK_BODY }, 0.2);
        armory.extra_hits.push((cr, ArmoryExtraAction::SetTraitFilter(fi as u8)));
        cx += cw + 4;
    }

    // 4x3 Unit Picker Grid
    let start = armory.picker_page * 12;
    for slot in 0..12usize {
        let cr = lay.picker_card_rects[slot];
        let Some(&ut) = units.get(start + slot) else {
            fill_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, COL_VOID, 100);
            continue;
        };
        let d = &UNIT_DEFS[ut as usize];
        let sel = armory.picker_unit == ut;
        let hov = cr.contains(mouse_x, mouse_y);
        if hov {
            *hovered_unit = Some(ut);
        }
        fill_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, if sel { COL_ELEV } else if hov { COL_GLASS } else { COL_RECESS }, 240);
        if sel {
            draw_glow_rect(buf, bw, bh, cr, fac_col, fac_col);
        } else {
            stroke_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, if hov { COL_LINE_HOVER } else { COL_LINE_FRAME }, 200);
        }
        draw_ttf(buf, bw, bh, cr.x + 8, cr.y + 6, d.code, FontFace::MonoBold, 11.0, fac_col, 0.3);
        draw_ttf_right(buf, bw, bh, cr.x + cr.w - 8, cr.y + 6, &format!("{} REQ", d.cost), FontFace::MonoBold, 10.5, COL_SEM_REQ, 0.2);
        draw_ttf_clipped(buf, bw, bh, cr.x + 8, cr.y + 20, d.name, FontFace::GroteskBold, 11.5, COL_INK_PRIMARY, 255, 0.2, Some(Rect::new(cr.x + 6, cr.y + 18, cr.w - 12, 16)));
        blit_unit_in_box(buf, bw, bh, atlas, 0, ut, 40, 0, Rect::new(cr.x + 6, cr.y + 36, cr.w - 12, (cr.h - 56).max(20)), 1.45);
        draw_ttf(buf, bw, bh, cr.x + 8, cr.y + cr.h - 17, d.role, FontFace::MonoReg, 9.5, COL_INK_MUTED, 0.1);
    }

    // Footer: Veterancy / Transport / Target Platoon / ADD CARD CTA
    let fy0 = lay.picker_vet_btns[0].y - 12;
    fill_rect_a(buf, bw, bh, pr.x + 10, fy0, pr.w - 20, 1, COL_LINE_FRAME, 210);
    draw_ttf(buf, bw, bh, pr.x + 12, lay.picker_vet_btns[0].y + 5, "VETERANCY", FontFace::MonoReg, 10.5, COL_INK_MUTED, 0.8);
    draw_ttf(buf, bw, bh, pr.x + 12, lay.picker_trn_btns[0].y + 5, "TRANSPORT", FontFace::MonoReg, 10.5, COL_INK_MUTED, 0.8);
    draw_ttf(buf, bw, bh, pr.x + 12, lay.picker_plt_btns[0].y + 4, "PLATOON", FontFace::MonoReg, 10.5, COL_INK_MUTED, 0.8);

    let pu = armory.picker_unit as usize;
    let pd = UNIT_DEFS.get(pu).unwrap_or(&UNIT_DEFS[0]);
    for v in 0..4usize {
        let avail = pd.avail_by_vet[v];
        let lbl = if avail > 0 { format!("V{v} (x{avail})") } else { format!("V{v} --") };
        draw_ui_btn(buf, bw, bh, lay.picker_vet_btns[v], &lbl, BtnStyle::DarkPlate, lay.picker_vet_btns[v].contains(mouse_x, mouse_y), armory.picker_vet == v as u8, 11.0);
    }

    let trns = faction_transports(armory.active_deck.faction);
    for k in 0..4usize {
        let tid_opt = trns.get(k).copied();
        let lbl = match tid_opt {
            Some(NO_TRANSPORT) => "ON FOOT".to_string(),
            Some(tid) if (tid as usize) < UNIT_DEFS.len() => {
                format!("+{} ({}R)", UNIT_DEFS[tid as usize].code, UNIT_DEFS[tid as usize].cost)
            }
            _ => "--".to_string(),
        };
        let active = tid_opt == Some(armory.picker_transport);
        draw_ui_btn(buf, bw, bh, lay.picker_trn_btns[k], &lbl, BtnStyle::DarkPlate, lay.picker_trn_btns[k].contains(mouse_x, mouse_y), active, 10.5);
    }

    for p in 0..11usize {
        let lbl = match p {
            0..=8 => format!("{}", p + 1),
            9 => "0".to_string(),
            _ => "-".to_string(),
        };
        let active = if p < 10 { armory.picker_platoon == p as u8 } else { false };
        draw_ui_btn(buf, bw, bh, lay.picker_plt_btns[p], &lbl, BtnStyle::DarkPlate, lay.picker_plt_btns[p].contains(mouse_x, mouse_y), active, 10.5);
    }

    draw_ui_btn(buf, bw, bh, lay.picker_add_btn, "+ ADD CARD TO DECK", BtnStyle::SolidAccent(COL_SEM_READY), lay.picker_add_btn.contains(mouse_x, mouse_y), false, 13.0);
}

/// Deck Code (`NO1-...`) Export & Paste/Type Import Modal
fn draw_deck_code_modal(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    area: Rect,
    armory: &mut ArmoryUiState,
    mouse_x: i32,
    mouse_y: i32,
    fac_col: u32,
) {
    let mw = 540.min(area.w - 32);
    let mh = 240;
    let mr = Rect::new(area.x + (area.w - mw) / 2, area.y + (area.h - mh) / 2, mw, mh);
    fill_rect_a(buf, bw, bh, area.x, area.y, area.w, area.h, COL_VOID, 170);
    draw_glass_panel(buf, bw, bh, mr, 248, Some(fac_col));
    draw_glow_rect(buf, bw, bh, mr, fac_col, fac_col);

    draw_ttf(buf, bw, bh, mr.x + 20, mr.y + 16, "SHAREABLE BATTLEGROUP CODE (NO1)", FontFace::GroteskBold, 16.0, COL_INK_PRIMARY, 0.8);
    let exp_code = armory.active_deck.encode_code();
    draw_ttf(buf, bw, bh, mr.x + 20, mr.y + 46, "EXPORT CURRENT DECK CODE:", FontFace::MonoReg, 10.5, COL_INK_MUTED, 0.8);
    let exp_r = Rect::new(mr.x + 20, mr.y + 64, mr.w - 40, 32);
    fill_rect_a(buf, bw, bh, exp_r.x, exp_r.y, exp_r.w, exp_r.h, COL_RECESS, 245);
    stroke_rect_a(buf, bw, bh, exp_r.x, exp_r.y, exp_r.w, exp_r.h, COL_LINE_FRAME, 210);
    draw_ttf_clipped(buf, bw, bh, exp_r.x + 8, exp_r.y + 9, &exp_code, FontFace::MonoBold, 11.0, fac_col, 255, 0.0, Some(Rect::new(exp_r.x + 4, exp_r.y, exp_r.w - 8, exp_r.h)));

    draw_ttf(buf, bw, bh, mr.x + 20, mr.y + 110, "IMPORT CODE (TYPE OR PASTE NO1-... THEN CLICK IMPORT):", FontFace::MonoReg, 10.5, COL_INK_MUTED, 0.8);
    let imp_r = Rect::new(mr.x + 20, mr.y + 128, mr.w - 40, 34);
    fill_rect_a(buf, bw, bh, imp_r.x, imp_r.y, imp_r.w, imp_r.h, COL_RECESS, 245);
    draw_glow_rect(buf, bw, bh, imp_r, COL_FOCUS_CORE, COL_FOCUS_GLOW);
    let inp_s = format!("{}_", armory.code_input_buf);
    draw_ttf_clipped(buf, bw, bh, imp_r.x + 8, imp_r.y + 9, &inp_s, FontFace::MonoBold, 11.5, COL_INK_PRIMARY, 255, 0.0, Some(Rect::new(imp_r.x + 4, imp_r.y, imp_r.w - 8, imp_r.h)));

    let b_imp = Rect::new(mr.x + mr.w - 176, mr.y + mr.h - 48, 156, 34);
    let b_cls = Rect::new(mr.x + 20, mr.y + mr.h - 48, 120, 34);
    draw_ui_btn(buf, bw, bh, b_cls, "CLOSE [ESC]", BtnStyle::DarkPlate, b_cls.contains(mouse_x, mouse_y), false, 11.5);
    draw_ui_btn(buf, bw, bh, b_imp, "IMPORT DECK", BtnStyle::SolidAccent(COL_SEM_READY), b_imp.contains(mouse_x, mouse_y), false, 12.0);
    armory.extra_hits.push((b_cls, ArmoryExtraAction::ToggleCodeModal));
    armory.extra_hits.push((b_imp, ArmoryExtraAction::ImportDeckCode));
}

/// WARNO-Style Right Spec Dossier Sidebar (32-Dir Turntable + 4-Side Armor Strip + Weapon Card + Card Editor!)
#[allow(clippy::too_many_arguments)]
fn draw_warno_dossier_sidebar(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    lay: &ArmoryLayout,
    armory: &ArmoryUiState,
    atlas: &SpriteAtlas,
    unit_id: u8,
    mouse_x: i32,
    mouse_y: i32,
    fac_col: u32,
    _fac_hi: u32,
) {
    let sr = lay.sidebar_rect;
    draw_glass_panel(buf, bw, bh, sr, 236, Some(fac_col));

    let def = &UNIT_DEFS[(unit_id as usize).min(UNIT_DEFS.len() - 1)];

    // 1. 32-Direction Rotating Isometric Turntable Bay
    let tt = lay.turntable_rect;
    fill_rect_a(buf, bw, bh, tt.x, tt.y, tt.w, tt.h, COL_RECESS, 245);
    stroke_rect_a(buf, bw, bh, tt.x, tt.y, tt.w, tt.h, COL_LINE_FRAME, 210);
    let dir_idx = ((armory.turntable_frame / 4) as usize) % 32;
    let heading = ((dir_idx * 8) & 255) as i16;
    blit_unit_in_box(buf, bw, bh, atlas, 0, def.id, heading, 0, Rect::new(tt.x + 8, tt.y + 16, tt.w - 16, tt.h - 32), 2.1);
    draw_ttf(buf, bw, bh, tt.x + 8, tt.y + 5, def.code, FontFace::MonoBold, 10.5, fac_col, 0.5);
    draw_ttf_right(buf, bw, bh, tt.x + tt.w - 8, tt.y + 5, &format!("{} REQ", def.cost), FontFace::MonoBold, 11.0, COL_SEM_REQ, 0.3);
    draw_ttf(buf, bw, bh, tt.x + 8, tt.y + tt.h - 15, &format!("32-DIR // {:03} DEG", (dir_idx * 360) / 32), FontFace::MonoReg, 9.5, COL_INK_MUTED, 0.3);
    draw_ttf_right(buf, bw, bh, tt.x + tt.w - 8, tt.y + tt.h - 15, tab_short(def.tab as usize), FontFace::MonoBold, 9.5, fac_col, 0.3);

    // 2. Unit Title & Role
    let sx = sr.x + 12;
    let sw = sr.w - 24;
    let mut y = tt.y + tt.h + 10;
    draw_ttf_clipped(buf, bw, bh, sx, y, def.name, FontFace::GroteskBold, 16.0, COL_INK_PRIMARY, 255, 0.4, Some(Rect::new(sx, y, sw, 22)));
    y += 20;
    draw_ttf_clipped(buf, bw, bh, sx, y, def.role, FontFace::MonoReg, 10.5, COL_INK_MUTED, 255, 0.2, Some(Rect::new(sx, y, sw, 16)));
    y += 18;

    // 3. WARNO 4-Side Armor Strip (`FRONT / SIDE / REAR / ERA`, matching warno_deck_rework_0.png!)
    let arm_w = (sw - 9) / 4;
    let arm_vals = [
        ("FRONT", def.front_armor as i32, 22, COL_FOCUS_CORE),
        ("SIDE", def.side_armor as i32, 16, COL_AEGIS),
        ("REAR", def.rear_armor as i32, 10, COL_FERRUM),
        ("ERA", def.era as i32, 4, COL_SEM_READY),
    ];
    for (i, &(lbl, val, max_v, col)) in arm_vals.iter().enumerate() {
        let ar = Rect::new(sx + (i as i32) * (arm_w + 3), y, arm_w, 34);
        fill_rect_a(buf, bw, bh, ar.x, ar.y, ar.w, ar.h, COL_RECESS, 235);
        stroke_rect_a(buf, bw, bh, ar.x, ar.y, ar.w, ar.h, COL_LINE_HAIR, 200);
        draw_ttf(buf, bw, bh, ar.x + 5, ar.y + 4, lbl, FontFace::MonoReg, 11.0, COL_INK_MUTED, 0.0);
        draw_ttf_right(buf, bw, bh, ar.x + ar.w - 5, ar.y + 3, &format!("{val}"), FontFace::MonoBold, 12.0, if val > 0 { col } else { COL_INK_DIM }, 0.0);
        let bw_bar = ((val.min(max_v) * (ar.w - 10)) / max_v.max(1)).max(0);
        fill_rect_a(buf, bw, bh, ar.x + 5, ar.y + ar.h - 7, ar.w - 10, 3, COL_LINE_HAIR, 180);
        if bw_bar > 0 {
            fill_rect_a(buf, bw, bh, ar.x + 5, ar.y + ar.h - 7, bw_bar, 3, col, 245);
        }
    }
    y += 42;

    // 4. Structured Combat & Mobility Telemetry Bars (crisp 12px MonoBold data!)
    let rows = [
        ("HEALTH", format!("{} HP", def.hp), (def.hp as f32 / 360.0).min(1.0), COL_SEM_READY),
        ("PEN / DMG", format!("AP {}  DMG {}", def.pen, def.damage), (def.pen as f32 / 24.0).min(1.0), COL_SIGNAL),
        ("RANGE / ACC", format!("{}PX  {}%", def.range_px, def.base_acc), (def.range_px as f32 / 520.0).min(1.0), COL_FOCUS_CORE),
        ("OPTICS / STL", format!("OPT {}  STL {:.1}", def.optics, (def.stealth10 as f32) * 0.1), (def.optics as f32 / 9000.0).min(1.0), COL_SEM_STEALTH),
        ("MOBILITY", format!("SPD {}  AMMO {}", def.speed_fp / 12, def.ammo), (def.speed_fp as f32 / 600.0).min(1.0), COL_SEM_REQ),
    ];
    for (lbl, val, frac, col) in rows {
        if y + 24 > lay.sidebar_vet_btns[0].y - 42 {
            break;
        }
        draw_ttf(buf, bw, bh, sx, y, lbl, FontFace::MonoReg, 11.5, COL_INK_MUTED, 0.2);
        draw_ttf_right(buf, bw, bh, sx + sw, y, &val, FontFace::MonoBold, 12.0, COL_INK_PRIMARY, 0.1);
        let by = y + 16;
        fill_rect_a(buf, bw, bh, sx, by, sw, 3, COL_LINE_HAIR, 190);
        fill_rect_a(buf, bw, bh, sx, by, ((sw as f32) * frac).round() as i32, 3, col, 240);
        y += 26;
    }

    // Active Unit Traits & Special Capabilities Chips
    let ed_hdr_y = lay.sidebar_vet_btns[0].y - 18;
    let mut badges: Vec<(&str, u32)> = Vec::new();
    if def.is_command { badges.push(("COMMAND", COL_SEM_REQ)); }
    if def.era > 0 { badges.push(("ERA", COL_SEM_READY)); }
    if (def.traits & TRAIT_SHOCK) != 0 { badges.push(("SHOCK", COL_SIGNAL)); }
    if (def.traits & TRAIT_RESOLUTE) != 0 { badges.push(("RESOLUTE", COL_FOCUS_CORE)); }
    if (def.traits & TRAIT_GSR) != 0 { badges.push(("GSR RADAR", COL_SEM_READY)); }
    if (def.traits & TRAIT_SNIPER) != 0 { badges.push(("SNIPER", COL_SEM_STEALTH)); }
    if (def.traits & TRAIT_AMPHIBIOUS) != 0 { badges.push(("AMPHIB", COL_AEGIS)); }
    if def.deploy_tier >= DEPLOY_RECON { badges.push(("FWD DEPLOY", COL_SEM_READY)); }
    if def.dmg_family == DMG_THERMOBARIC { badges.push(("THERMOBARIC", COL_FERRUM)); }
    if def.dmg_family == DMG_NEURO_TOXIN { badges.push(("NEURO-TOXIN", COL_CHIMERA)); }
    if def.dmg_family == DMG_SEAD_ARM { badges.push(("SEAD", COL_SIGNAL)); }
    if def.is_air { badges.push(("AIRBORNE", COL_FOCUS_CORE)); }
    if !badges.is_empty() && y + 32 < ed_hdr_y - 48 {
        y += 4;
        let mut bx_t = sx;
        for (lbl, col) in badges.iter().take(6) {
            let bw_t = (lbl.len() as i32) * 7 + 14;
            if bx_t + bw_t > sx + sw {
                bx_t = sx;
                y += 24;
                if y + 24 >= ed_hdr_y - 48 {
                    break;
                }
            }
            let br = Rect::new(bx_t, y, bw_t, 20);
            fill_rect_a(buf, bw, bh, br.x, br.y, br.w, br.h, COL_RECESS, 230);
            stroke_rect_a(buf, bw, bh, br.x, br.y, br.w, br.h, *col, 210);
            draw_ttf_centered(buf, bw, bh, br.x + br.w / 2, br.y + 3, lbl, FontFace::MonoBold, 11.0, *col, 0.1);
            bx_t += bw_t + 5;
        }
        y += 26;
    }

    // Counterplay box (if vertical space permits)
    if y + 38 < ed_hdr_y {
        let cp = Rect::new(sx, y + 4, sw, (ed_hdr_y - y - 10).min(56));
        fill_rect_a(buf, bw, bh, cp.x, cp.y, cp.w, cp.h, COL_RECESS, 225);
        fill_rect_a(buf, bw, bh, cp.x, cp.y, 2, cp.h, COL_SEM_REQ, 240);
        draw_ttf_wrapped(buf, bw, bh, cp.x + 8, cp.y + 7, cp.w - 14, 17, def.counterplay, FontFace::MonoReg, 11.5, COL_INK_BODY, 3);
    }

    // 5. Card Editor Section (Vet / Platoon 1-0 / Transport / Remove / Clone)
    fill_rect_a(buf, bw, bh, sx, ed_hdr_y - 4, sw, 1, COL_LINE_FRAME, 210);
    let sel_card = armory.selected_card_idx.and_then(|i| armory.active_deck.cards.get(i).copied());
    draw_ttf(buf, bw, bh, sx, ed_hdr_y + 1, "CARD VETERANCY", FontFace::MonoReg, 9.5, COL_INK_MUTED, 0.8);
    for v in 0..4usize {
        let avail = def.avail_by_vet[v];
        let lbl = if avail > 0 { format!("V{v} x{avail}") } else { format!("V{v} --") };
        let active = sel_card.map(|c| c.vet == v as u8).unwrap_or(false);
        draw_ui_btn(buf, bw, bh, lay.sidebar_vet_btns[v], &lbl, BtnStyle::DarkPlate, lay.sidebar_vet_btns[v].contains(mouse_x, mouse_y), active, 10.0);
    }

    draw_ttf(buf, bw, bh, sx, lay.sidebar_plt_btns[0].y - 13, "ASSIGN PLATOON (HOTKEYS 1-0)", FontFace::MonoReg, 9.5, fac_col, 0.6);
    for p in 0..11usize {
        let lbl = match p {
            0..=8 => format!("{}", p + 1),
            9 => "0".to_string(),
            _ => "-".to_string(),
        };
        let active = sel_card.map(|c| p < 10 && c.platoon == p as u8).unwrap_or(false);
        draw_ui_btn(buf, bw, bh, lay.sidebar_plt_btns[p], &lbl, BtnStyle::DarkPlate, lay.sidebar_plt_btns[p].contains(mouse_x, mouse_y), active, 10.0);
    }

    draw_ttf(buf, bw, bh, sx, lay.sidebar_trn_btns[0].y - 13, "ORGANIC TRANSPORT", FontFace::MonoReg, 9.5, COL_INK_MUTED, 0.6);
    let trns = faction_transports(armory.active_deck.faction);
    for k in 0..4usize {
        let needs_trn = def.move_class == MOVE_INFANTRY && def.transport_cap == 0 && !def.is_air;
        let tid_opt = trns.get(k).copied();
        let lbl = if !needs_trn {
            if k == 0 { "ORGANIC".to_string() } else { "--".to_string() }
        } else {
            match tid_opt {
                Some(NO_TRANSPORT) => "ON FOOT".to_string(),
                Some(tid) if (tid as usize) < UNIT_DEFS.len() => format!("+{}", UNIT_DEFS[tid as usize].code),
                _ => "--".to_string(),
            }
        };
        let active = sel_card.map(|c| tid_opt == Some(c.transport_type)).unwrap_or(false);
        draw_ui_btn(buf, bw, bh, lay.sidebar_trn_btns[k], &lbl, BtnStyle::DarkPlate, lay.sidebar_trn_btns[k].contains(mouse_x, mouse_y), active, 10.0);
    }

    draw_ui_btn(buf, bw, bh, lay.btn_remove_card, "REMOVE CARD", BtnStyle::DarkPlate, lay.btn_remove_card.contains(mouse_x, mouse_y), false, 10.5);
    draw_ui_btn(buf, bw, bh, lay.btn_dup_card, "CLONE CARD", BtnStyle::DarkPlate, lay.btn_dup_card.contains(mouse_x, mouse_y), false, 10.5);
}

/// Apply extra Studio Armory interactions (inline rename, deck code import, trait filter).
pub fn apply_armory_extra_action(armory: &mut ArmoryUiState, act: ArmoryExtraAction) -> Option<String> {
    match act {
        ArmoryExtraAction::None => None,
        ArmoryExtraAction::OpenRegimentBrowser => None, // handled in App
        ArmoryExtraAction::StartRenameArmy => {
            armory.editing_army_name = !armory.editing_army_name;
            armory.editing_platoon = None;
            armory.show_code_modal = false;
            Some(if armory.editing_army_name {
                "TYPE NEW BATTLEGROUP NAME & PRESS ENTER".to_string()
            } else {
                let _ = save_army(&armory.active_deck);
                armory.refresh_from_disk();
                "BATTLEGROUP RENAMED & SAVED".to_string()
            })
        }
        ArmoryExtraAction::StartRenamePlatoon(p) => {
            if armory.editing_platoon == Some(p) {
                armory.editing_platoon = None;
                let _ = save_army(&armory.active_deck);
                Some("PLATOON NAME SAVED".to_string())
            } else {
                armory.editing_platoon = Some(p);
                armory.editing_army_name = false;
                armory.show_code_modal = false;
                Some(format!("TYPE NAME FOR PLATOON [{}] & PRESS ENTER", if p == 9 { 0 } else { p + 1 }))
            }
        }
        ArmoryExtraAction::ToggleCodeModal => {
            armory.show_code_modal = !armory.show_code_modal;
            armory.editing_army_name = false;
            armory.editing_platoon = None;
            None
        }
        ArmoryExtraAction::ImportDeckCode => {
            let trimmed = armory.code_input_buf.trim();
            match ArmyDeck::decode_code(trimmed, "IMPORTED REGIMENT") {
                Ok(deck) => {
                    armory.active_deck = deck;
                    armory.selected_card_idx = if armory.active_deck.cards.is_empty() { None } else { Some(0) };
                    armory.show_code_modal = false;
                    armory.code_input_buf.clear();
                    let _ = save_army(&armory.active_deck);
                    armory.refresh_from_disk();
                    Some("BATTLEGROUP IMPORTED FROM DECK CODE!".to_string())
                }
                Err(e) => Some(format!("INVALID DECK CODE: {e}")),
            }
        }
        ArmoryExtraAction::SetTraitFilter(f) => {
            armory.picker_trait_filter = f;
            armory.picker_page = 0;
            None
        }
    }
}
