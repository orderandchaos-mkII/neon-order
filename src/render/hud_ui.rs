// ============================================================================
// NEON ORDER — Unified Floating Tactical HUD (WARNO x Obsidian Glass)
//
// Marries the Live In-Game HUD directly to the Studio Menu Design System:
//   - Smoked obsidian glass (`COL_GLASS`) + 1px steel wireframes + active
//     faction chromatic edge + Space Grotesk / IBM Plex Mono TrueType text
//   - WARNO floating edge modules (reclaiming full map breathing room!):
//       F1a: Floating Top-Center Conquest, Sector Control, REQ & Clock Pill
//       F1b: Floating Top-Left 7-Tab Call-In Strip + Collapsible Card Tray
//       F2 : Floating Top-Right Time/Speed/Menu Strip + Minimap + Utility Toggles
//       F3 : Floating Bottom-Left Platoon Groups (`1-0`), `+WAVE` & Terrain Chip
//       F4a: Floating Bottom-Center Selected Unit Dossier (HP/Cohesion/Armor/Ammo)
//       F4b: Floating Bottom-Right Grouped Orders Matrix (MOVEMENT/COMBAT/SPECIAL)
//       F4c: Collapsible Replay Scrubber Bar (ONLY shown in Replay mode!)
// ============================================================================

use std::collections::BTreeSet;

use crate::engine::actions::{resolve_selection_actions, ActionCategory, ActionId};
use crate::engine::factions::{FACTION_META, NUM_LAUNCH_FACTIONS, UNIT_DEFS};
use crate::engine::math::FP_SHIFT;
use crate::engine::replay::{GameSession, SessionMode};
use crate::engine::sim::Simulation;
use crate::engine::types::*;
use crate::render::framebuffer::{
    AbilityMode, AudioHudState, PixelRenderer, Rect, MAX_HUD_ACTION_PILLS,
};
use crate::render::menu_art::{blit_emblem, menu_art};
use crate::render::ttf_font::{
    draw_ttf, draw_ttf_centered, draw_ttf_clipped, draw_ttf_rect_centered, draw_ttf_right,
    vcenter_y, FontFace,
};
use crate::render::ui_kit::*;

fn tab_label(t: usize) -> &'static str {
    match t {
        0 => "F1 LOG",
        1 => "F2 INF",
        2 => "F3 REC",
        3 => "F4 ARM",
        4 => "F5 ART",
        5 => "F6 AA",
        _ => "F7 VTL",
    }
}

fn tab_short_label(t: usize) -> &'static str {
    match t {
        0 => "LOG",
        1 => "INF",
        2 => "REC",
        3 => "ARM",
        4 => "ART",
        5 => "AA",
        _ => "VTL",
    }
}

fn form_name(f: u8) -> &'static str {
    match f {
        FORM_LINE => "LINE",
        FORM_WEDGE => "WEDGE",
        FORM_COLUMN => "COL",
        FORM_SPREAD => "SPREAD",
        _ => "KEEP",
    }
}

fn vet_str(v: u8) -> &'static str {
    match v {
        1 => "*",
        2 => "**",
        3 => "***",
        _ => "",
    }
}

/// Draw the complete Unified Floating WARNO x Obsidian Glass In-Game HUD and synchronize
/// interactive hit rects (`layout.tab_btns`, `callin_card_rects`, `minimap_rect`, `btn_*`,
/// `group_pills`, `btn_platoon_wave`, `action_pills`, `btn_formation`, `btn_launch_battle`).
pub fn draw_unified_hud(
    r: &mut PixelRenderer,
    session: &GameSession,
    selected: &BTreeSet<usize>,
    paused: bool,
    speed: f32,
    audio: &AudioHudState,
    compact_hud: bool,
) {
    let fw = r.fb_w;
    let fh = r.fb_h;
    let w = fw as i32;
    let h = fh as i32;
    let s = &*session.state;
    let mx = r.mouse_fb_x;
    let my = r.mouse_fb_y;

    let blue_fac = s.team_faction_id(0);
    let red_fac = s.team_faction_id(1);
    let (fac_col, fac_hi, fac_wash) = faction_palette(blue_fac);
    let (red_col, _, _) = faction_palette(red_fac);

    // Zero out dynamic action/callin/group rects before filling for this frame
    r.layout.callin_card_cnt = 0;
    r.layout.action_pill_cnt = 0;
    r.layout.hud_block_cnt = 0;
    r.layout.group_pills = [Rect::new(0, 0, 0, 0); 10];
    r.layout.btn_platoon_wave = Rect::new(0, 0, 0, 0);
    r.layout.btn_fog = Rect::new(0, 0, 0, 0);
    r.layout.btn_save = Rect::new(0, 0, 0, 0);
    r.layout.btn_load = Rect::new(0, 0, 0, 0);
    r.layout.btn_video = Rect::new(0, 0, 0, 0);
    r.layout.scrub_rect = Rect::new(0, 0, 0, 0);

    let push_block = |lay: &mut crate::render::framebuffer::UiLayout, rect: Rect| {
        if lay.hud_block_cnt < lay.hud_block_rects.len() {
            lay.hud_block_rects[lay.hud_block_cnt] = rect;
            lay.hud_block_cnt += 1;
        }
    };

    // =========================================================================
    // F1a — FLOATING TOP-CENTER CONQUEST, SECTORS, REQ & MATCH CLOCK PILL
    // =========================================================================
    let top_w = (w - 420).clamp(520, 588).min(w - 16);
    let top_x = (w - top_w) / 2;
    let top_r = Rect::new(top_x, 8, top_w, 46);
    push_block(&mut r.layout, top_r);
    draw_glass_panel(&mut r.fb, fw, fh, top_r, 224, Some(fac_col));

    // Blue Faction Emblem + VP Score (Left of top pill)
    let (b_rate, r_rate) = Simulation::conquest_vp_rates(s);
    blit_emblem(&mut r.fb, fw, fh, Rect::new(top_r.x + 8, top_r.y + 9, 22, 22), menu_art().emblem(blue_fac), fac_hi, 240);
    let b_score_s = if b_rate > 0 { format!("{} (+{})", s.score[0], b_rate) } else { format!("{}", s.score[0]) };
    draw_ttf(&mut r.fb, fw, fh, top_r.x + 36, top_r.y + 7, &b_score_s, FontFace::MonoBold, 12.5, COL_SEM_ALLY, 0.2);
    // Blue VP micro progress bar
    let vp_bw = 74;
    fill_rect_a(&mut r.fb, fw, fh, top_r.x + 36, top_r.y + 27, vp_bw, 4, COL_RECESS, 240);
    let bf = (((s.score[0].max(0) as i64) * (vp_bw as i64)) / (CONQUEST_WIN_VP as i64)).clamp(0, vp_bw as i64) as i32;
    fill_rect_a(&mut r.fb, fw, fh, top_r.x + 36, top_r.y + 27, bf, 4, COL_SEM_ALLY, 250);

    // Center: 5 Sector Control Pills + Requisition Counter
    let sectors = s.map_spec().sectors;
    let sec_pill_w = 28;
    let sec_gap = 4;
    let secs_total_w = (NUM_SECTORS as i32) * sec_pill_w + ((NUM_SECTORS as i32 - 1) * sec_gap);
    let secs_x0 = top_r.x + (top_r.w - secs_total_w) / 2 - 48;
    for k in 0..NUM_SECTORS {
        let sx = secs_x0 + (k as i32) * (sec_pill_w + sec_gap);
        let sy = top_r.y + 11;
        let col = if s.sec_contested[k] != 0 {
            COL_INK_PRIMARY
        } else {
            match s.sec_owner[k] {
                0 => COL_SEM_ALLY,
                1 => COL_SEM_HOSTILE,
                _ => COL_INK_MUTED,
            }
        };
        fill_rect_a(&mut r.fb, fw, fh, sx, sy, sec_pill_w, 24, COL_RECESS, 235);
        if s.sec_contested[k] != 0 {
            let fb_p = s.sec_force_blue[k].max(0);
            let fr_p = s.sec_force_red[k].max(0);
            let tot = (fb_p + fr_p).max(1);
            let b_split = ((fb_p * (sec_pill_w - 2)) / tot).clamp(2, sec_pill_w - 4);
            fill_rect_a(&mut r.fb, fw, fh, sx + 1, sy + 1, b_split, 22, COL_SEM_ALLY, 90);
            fill_rect_a(&mut r.fb, fw, fh, sx + 1 + b_split, sy + 1, sec_pill_w - 2 - b_split, 22, COL_SEM_HOSTILE, 90);
        } else if s.sec_owner[k] == 0 {
            fill_rect_a(&mut r.fb, fw, fh, sx + 1, sy + 1, sec_pill_w - 2, 22, COL_AEGIS_WASH, 180);
        } else if s.sec_owner[k] == 1 {
            fill_rect_a(&mut r.fb, fw, fh, sx + 1, sy + 1, sec_pill_w - 2, 22, COL_SIGNAL_WASH, 180);
        }
        stroke_rect_a(&mut r.fb, fw, fh, sx, sy, sec_pill_w, 24, col, 230);
        let lbl = format!("{}{}", sectors[k].code, sectors[k].vp_weight);
        draw_ttf_rect_centered(&mut r.fb, fw, fh, Rect::new(sx, sy, sec_pill_w, 24), &lbl, FontFace::MonoBold, 12.0, col, 0.0);
    }

    // Requisition pill right beside sectors
    let req_x = secs_x0 + secs_total_w + 10;
    let next_inc_s = ((INCOME_PULSE_TICKS - (s.tick % INCOME_PULSE_TICKS)) + 19) / 20;
    let req_r = Rect::new(req_x, top_r.y + 7, 108, 32);
    fill_rect_a(&mut r.fb, fw, fh, req_r.x, req_r.y, req_r.w, req_r.h, COL_RECESS, 235);
    stroke_rect_a(&mut r.fb, fw, fh, req_r.x, req_r.y, req_r.w, req_r.h, COL_SEM_REQ, 200);
    draw_ttf(&mut r.fb, fw, fh, req_r.x + 7, req_r.y + 3, &format!("REQ {}", s.req[0]), FontFace::MonoBold, 12.5, COL_SEM_REQ, 0.2);
    draw_ttf(&mut r.fb, fw, fh, req_r.x + 7, req_r.y + 18, &format!("+{}/{}s", INCOME_PULSE_REQ, next_inc_s), FontFace::MonoReg, 11.0, COL_INK_MUTED, 0.0);

    // Red Score + Red Emblem + Match Clock (Right of top pill)
    blit_emblem(&mut r.fb, fw, fh, Rect::new(top_r.x + top_r.w - 30, top_r.y + 9, 22, 22), menu_art().emblem(red_fac), red_col, 240);
    let r_score_s = if r_rate > 0 { format!("(+{}) {}", r_rate, s.score[1]) } else { format!("{}", s.score[1]) };
    draw_ttf_right(&mut r.fb, fw, fh, top_r.x + top_r.w - 36, top_r.y + 7, &r_score_s, FontFace::MonoBold, 12.5, COL_SEM_HOSTILE, 0.2);
    fill_rect_a(&mut r.fb, fw, fh, top_r.x + top_r.w - 36 - vp_bw, top_r.y + 27, vp_bw, 4, COL_RECESS, 240);
    let rf = (((s.score[1].max(0) as i64) * (vp_bw as i64)) / (CONQUEST_WIN_VP as i64)).clamp(0, vp_bw as i64) as i32;
    fill_rect_a(&mut r.fb, fw, fh, top_r.x + top_r.w - 36 - rf, top_r.y + 27, rf, 4, COL_SEM_HOSTILE, 250);

    // Subtle Match Clock / Phase / ETA chip docked directly below top-center pill!
    let secs = (s.tick / (TICK_RATE as i32)).max(0);
    let eta_part = if s.phase == PHASE_DEPLOY {
        "PRE-BATTLE DEPLOYMENT".to_string()
    } else if session.mode == SessionMode::Replay {
        format!("REPLAY  {:02}:{:02}", secs / 60, secs % 60)
    } else if b_rate > 0 {
        let rem = ((CONQUEST_WIN_VP - s.score[0]).max(0) + b_rate - 1) / b_rate;
        format!("{:02}:{:02}  //  WIN ETA {:02}:{:02}", secs / 60, secs % 60, rem / 60, rem % 60)
    } else if r_rate > 0 {
        let rem = ((CONQUEST_WIN_VP - s.score[1]).max(0) + r_rate - 1) / r_rate;
        format!("{:02}:{:02}  //  LOSS ETA {:02}:{:02}", secs / 60, secs % 60, rem / 60, rem % 60)
    } else {
        format!("{:02}:{:02}  //  CONTESTED", secs / 60, secs % 60)
    };
    let chip_w = (eta_part.len() as i32 * 8 + 26).clamp(150, 300);
    let chip_r = Rect::new((w - chip_w) / 2, top_r.y + top_r.h + 4, chip_w, 24);
    push_block(&mut r.layout, chip_r);
    fill_rect_a(&mut r.fb, fw, fh, chip_r.x, chip_r.y, chip_r.w, chip_r.h, COL_GLASS, 210);
    stroke_rect_a(&mut r.fb, fw, fh, chip_r.x, chip_r.y, chip_r.w, chip_r.h, COL_LINE_HAIR, 200);
    draw_ttf_rect_centered(&mut r.fb, fw, fh, chip_r, &eta_part, FontFace::MonoBold, 12.0, COL_INK_BODY, 0.3);

    // Pre-Battle Launch Banner cleanly centered below clock chip!
    if s.phase == PHASE_DEPLOY {
        let bw_l = 352.min(w - 24);
        let br = Rect::new((w - bw_l) / 2, chip_r.y + chip_r.h + 8, bw_l, 36);
        r.layout.btn_launch_battle = br;
        let lbl = if s.blue_ai == 1 {
            "AI DEPLOYING  //  START NOW [SPACE]"
        } else {
            "LAUNCH BATTLE  [SPACE]"
        };
        draw_ui_btn(&mut r.fb, fw, fh, br, lbl, BtnStyle::SolidAccent(COL_SEM_READY), br.contains(mx, my), false, 13.5);
    } else {
        r.layout.btn_launch_battle = Rect::new(0, 0, 0, 0);
    }

    // Toast Notification Banner cleanly below clock / deploy bar
    if r.toast_timer > 0 && !r.toast_text.is_empty() {
        let ty = if s.phase == PHASE_DEPLOY { chip_r.y + chip_r.h + 52 } else { chip_r.y + chip_r.h + 10 };
        let tw = (r.toast_text.len() as i32 * 7 + 28).clamp(160, w - 40);
        let tr = Rect::new((w - tw) / 2, ty, tw, 26);
        fill_rect_a(&mut r.fb, fw, fh, tr.x, tr.y, tr.w, tr.h, COL_GLASS, 232);
        fill_rect_a(&mut r.fb, fw, fh, tr.x, tr.y, 3, tr.h, COL_FOCUS_CORE, 255);
        stroke_rect_a(&mut r.fb, fw, fh, tr.x, tr.y, tr.w, tr.h, COL_FOCUS_CORE, 200);
        draw_ttf_centered(&mut r.fb, fw, fh, tr.x + tr.w / 2, tr.y + 6, &r.toast_text, FontFace::MonoBold, 11.5, COL_INK_PRIMARY, 0.4);
    }

    // =========================================================================
    // F1b — FLOATING TOP-LEFT WARNO 7-TAB CALL-IN STRIP & UNIT CARDS
    // =========================================================================
    let narrow_top = w < 1320;
    let tab_y = if narrow_top { 58 } else { 8 };
    let tab_w = if compact_hud || narrow_top { 48 } else { 62 };
    let tab_h = 26;
    let tab_gap = 2;
    let mut tx = 10;
    for t in 0..NUM_TABS {
        let tr = Rect::new(tx, tab_y, tab_w, tab_h);
        r.layout.tab_btns[t] = tr;
        let active = r.active_deck_tab == t as u8;
        let hov = tr.contains(mx, my);
        let mut rem_units = 0i32;
        for slot in 0..(s.deck_card_cnt[0] as usize).min(MAX_DECK_CARDS) {
            let ut = s.deck_unit[0][slot] as usize;
            if ut < UNIT_DEFS.len() && UNIT_DEFS[ut].tab == t as u8 {
                rem_units += s.deck_rem[0][slot] as i32;
            }
        }
        fill_rect_a(&mut r.fb, fw, fh, tr.x, tr.y, tr.w, tr.h, if active { fac_wash } else if hov { COL_ELEV } else { COL_GLASS }, 228);
        if active {
            fill_rect_a(&mut r.fb, fw, fh, tr.x, tr.y, tr.w, 2, fac_col, 255);
            stroke_rect_a(&mut r.fb, fw, fh, tr.x, tr.y, tr.w, tr.h, fac_col, 230);
        } else {
            stroke_rect_a(&mut r.fb, fw, fh, tr.x, tr.y, tr.w, tr.h, COL_LINE_FRAME, 190);
        }
        let lbl = if compact_hud || narrow_top { tab_short_label(t) } else { tab_label(t) };
        let fg = if rem_units == 0 { COL_INK_DIM } else if active { COL_INK_PRIMARY } else { COL_INK_BODY };
        draw_ttf_rect_centered(&mut r.fb, fw, fh, tr, lbl, FontFace::MonoBold, 11.0, fg, 0.1);
        tx += tab_w + tab_gap;
    }

    // Active Tab Call-In Unit Cards Tray directly beneath tabs (WARNO top-left drop tray!)
    let mut tab_slots: Vec<u8> = Vec::new();
    for slot in 0..(s.deck_card_cnt[0] as usize).min(MAX_DECK_CARDS) {
        let ut = s.deck_unit[0][slot] as usize;
        if ut < UNIT_DEFS.len() && UNIT_DEFS[ut].tab == r.active_deck_tab {
            tab_slots.push(slot as u8);
        }
    }
    if !tab_slots.is_empty() && s.blue_ai == 0 {
        let card_w = if compact_hud { 82 } else { 88 };
        let card_h = if compact_hud { 64 } else { 70 };
        let card_y = tab_y + tab_h + 4;
        let max_cards = tab_slots.len().min(8);
        for (i, &slot) in tab_slots.iter().take(max_cards).enumerate() {
            let cx = 10 + (i as i32) * (card_w + 4);
            if cx + card_w > top_r.x - 8 && !narrow_top && card_y < top_r.y + top_r.h {
                break;
            }
            let cr = Rect::new(cx, card_y, card_w, card_h);
            r.layout.callin_card_rects[r.layout.callin_card_cnt] = (cr, slot);
            r.layout.callin_card_cnt += 1;

            let ut = s.deck_unit[0][slot as usize] as usize;
            let def = &UNIT_DEFS[ut];
            let avail = s.deck_rem[0][slot as usize];
            let vet = s.deck_vet[0][slot as usize];
            let trn = s.deck_trn[0][slot as usize];
            let trn_c = if trn != NO_TRANSPORT && (trn as usize) < UNIT_DEFS.len() { UNIT_DEFS[trn as usize].cost } else { 0 };
            let total_c = def.cost + trn_c;
            let armed = matches!(r.ability_mode, AbilityMode::SpawnCard(sc) if sc == slot);
            let afford = avail > 0 && s.req[0] >= total_c;
            let hov = cr.contains(mx, my);

            fill_rect_a(&mut r.fb, fw, fh, cr.x, cr.y, cr.w, cr.h, if armed { fac_wash } else if hov { COL_ELEV } else { COL_GLASS }, 230);
            if armed {
                draw_glow_rect(&mut r.fb, fw, fh, cr, fac_col, fac_col);
            } else {
                stroke_rect_a(&mut r.fb, fw, fh, cr.x, cr.y, cr.w, cr.h, if hov && afford { COL_FOCUS_CORE } else if avail == 0 { COL_LINE_HAIR } else { COL_LINE_FRAME }, 210);
            }
            draw_ttf(&mut r.fb, fw, fh, cr.x + 5, cr.y + 3, &format!("{}{}", def.code, vet_str(vet)), FontFace::MonoBold, 11.0, if afford { COL_INK_PRIMARY } else { COL_INK_DIM }, 0.0);
            draw_ttf_right(&mut r.fb, fw, fh, cr.x + cr.w - 5, cr.y + 3, &format!("{total_c}"), FontFace::MonoBold, 11.0, if afford { COL_SEM_REQ } else { COL_SIGNAL }, 0.0);
            blit_unit_in_box(&mut r.fb, fw, fh, &r.atlas, 0, ut as u8, 40, 0, Rect::new(cr.x + 4, cr.y + 17, cr.w - 8, cr.h - 32), 1.25);
            draw_ttf(&mut r.fb, fw, fh, cr.x + 5, cr.y + cr.h - 15, &format!("A{}", i + 1), FontFace::MonoReg, 11.0, COL_INK_MUTED, 0.0);
            draw_ttf_right(&mut r.fb, fw, fh, cr.x + cr.w - 5, cr.y + cr.h - 15, &format!("x{avail}"), FontFace::MonoBold, 11.0, if avail > 0 { COL_SEM_READY } else { COL_SIGNAL }, 0.0);
        }
    }

    // =========================================================================
    // F2 — FLOATING TOP-RIGHT TIME/SPEED/MENU + MINIMAP + UTILITY TOGGLES
    // =========================================================================
    let mini_w = if w >= 1280 { 208 } else { 164 };
    let mini_h = if w >= 1280 { 126 } else { 100 };
    let right_x = w - mini_w - 10;

    // Top-right crisp control strip (PAUSE | SPEED | REPLAY | GUIDE | MENU)
    let bar_r = Rect::new(right_x, 8, mini_w, 26);
    push_block(&mut r.layout, bar_r);
    fill_rect_a(&mut r.fb, fw, fh, bar_r.x, bar_r.y, bar_r.w, bar_r.h, COL_GLASS, 228);
    stroke_rect_a(&mut r.fb, fw, fh, bar_r.x, bar_r.y, bar_r.w, bar_r.h, COL_LINE_FRAME, 200);
    let bw_p = mini_w / 5;
    let b_pause = Rect::new(bar_r.x, bar_r.y, bw_p, 26);
    let b_spd = Rect::new(bar_r.x + bw_p, bar_r.y, bw_p, 26);
    let b_rep = Rect::new(bar_r.x + bw_p * 2, bar_r.y, bw_p, 26);
    let b_keys = Rect::new(bar_r.x + bw_p * 3, bar_r.y, bw_p, 26);
    let b_menu = Rect::new(bar_r.x + bw_p * 4, bar_r.y, mini_w - bw_p * 4, 26);
    r.layout.btn_pause = b_pause;
    r.layout.btn_speed = b_spd;
    r.layout.btn_replay = b_rep;
    r.layout.btn_keys = b_keys;
    r.layout.btn_menu = b_menu;

    let spd_lbl = if speed < 0.9 { ".5X" } else { match speed as i32 { 2 => "2X", 4 => "4X", _ => "1X" } };
    for (br, lbl, active, ac) in [
        (b_pause, if paused { "PLAY" } else { "||" }, paused, COL_SIGNAL),
        (b_spd, spd_lbl, speed != 1.0, COL_FOCUS_CORE),
        (b_rep, if session.mode == SessionMode::Replay { "LIVE" } else { "REP" }, session.mode == SessionMode::Replay, COL_SEM_REQ),
        (b_keys, "?", false, COL_FOCUS_CORE),
        (b_menu, "ESC", false, COL_PAPER_INVERT),
    ] {
        let hov = br.contains(mx, my);
        if active || hov {
            fill_rect_a(&mut r.fb, fw, fh, br.x + 1, br.y + 1, br.w - 2, br.h - 2, if active { COL_ELEV } else { COL_RECESS }, 240);
            stroke_rect_a(&mut r.fb, fw, fh, br.x, br.y, br.w, br.h, ac, 230);
        }
        draw_ttf_rect_centered(&mut r.fb, fw, fh, br, lbl, FontFace::MonoBold, 11.0, if active || hov { ac } else { COL_INK_BODY }, 0.1);
    }

    // Minimap Frame & live render (uses `PixelRenderer::draw_minimap_into`)
    let mr = Rect::new(right_x, 38, mini_w, mini_h);
    r.layout.minimap_rect = mr;
    fill_rect_a(&mut r.fb, fw, fh, mr.x - 1, mr.y - 1, mr.w + 2, mr.h + 2, COL_RECESS, 240);
    r.draw_minimap_into(s, mr);
    stroke_rect_a(&mut r.fb, fw, fh, mr.x - 1, mr.y - 1, mr.w + 2, mr.h + 2, COL_LINE_FRAME, 225);

    // Compact Tactical Utility Row directly below Minimap (`LOS` | `MUS` | `SFX` | optional `FOG` in Replay/Spectator)
    let util_y = mr.y + mr.h + 4;
    let show_fog_btn = session.mode == SessionMode::Replay || s.blue_ai == 1;
    let u_cnt = if show_fog_btn { 4 } else { 3 };
    let u_gap = 3;
    let u_w = (mini_w - u_gap * (u_cnt - 1)) / u_cnt;
    let b_los = Rect::new(right_x, util_y, u_w, 22);
    let b_mus = Rect::new(right_x + (u_w + u_gap), util_y, u_w, 22);
    let b_sfx = Rect::new(right_x + (u_w + u_gap) * 2, util_y, u_w, 22);
    r.layout.btn_los = b_los;
    r.layout.btn_music = b_mus;
    r.layout.btn_mute = b_sfx;
    for (br, lbl, active, ac) in [
        (b_los, "LOS", r.show_los_tool, COL_SEM_READY),
        (b_mus, if audio.music_on { "MUS" } else { "M--" }, audio.music_on && !audio.muted, COL_SEM_STEALTH),
        (b_sfx, if audio.muted { "MUTE" } else { "SFX" }, !audio.muted, COL_SEM_READY),
    ] {
        let hov = br.contains(mx, my);
        fill_rect_a(&mut r.fb, fw, fh, br.x, br.y, br.w, br.h, if active { COL_ELEV } else { COL_GLASS }, 224);
        stroke_rect_a(&mut r.fb, fw, fh, br.x, br.y, br.w, br.h, if active || hov { ac } else { COL_LINE_FRAME }, 210);
        draw_ttf_rect_centered(&mut r.fb, fw, fh, br, lbl, FontFace::MonoBold, 11.0, if active { ac } else { COL_INK_MUTED }, 0.1);
    }
    if show_fog_btn {
        let b_fog = Rect::new(right_x + (u_w + u_gap) * 3, util_y, mini_w - (u_w + u_gap) * 3, 22);
        r.layout.btn_fog = b_fog;
        let hov = b_fog.contains(mx, my);
        fill_rect_a(&mut r.fb, fw, fh, b_fog.x, b_fog.y, b_fog.w, b_fog.h, if r.fog_of_war { COL_ELEV } else { COL_GLASS }, 224);
        stroke_rect_a(&mut r.fb, fw, fh, b_fog.x, b_fog.y, b_fog.w, b_fog.h, if r.fog_of_war || hov { COL_FOCUS_CORE } else { COL_LINE_FRAME }, 210);
        draw_ttf_rect_centered(&mut r.fb, fw, fh, b_fog, "FOG", FontFace::MonoBold, 11.0, if r.fog_of_war { COL_FOCUS_CORE } else { COL_INK_MUTED }, 0.1);
    }

    // =========================================================================
    // F4c — COLLAPSIBLE REPLAY TIMELINE BAR (ONLY IN REPLAY MODE!)
    // =========================================================================
    let replay_open = session.mode == SessionMode::Replay;
    let bot_margin = if replay_open { 42 } else { 10 };
    if replay_open {
        let rbar = Rect::new(10, h - 34, w - 20, 26);
        push_block(&mut r.layout, rbar);
        draw_glass_panel(&mut r.fb, fw, fh, rbar, 236, Some(COL_SEM_REQ));
        let cur_s = (s.tick / (TICK_RATE as i32)).max(0);
        let max_s = (session.max_recorded_tick / (TICK_RATE as i32)).max(0);
        draw_ttf(&mut r.fb, fw, fh, rbar.x + 10, rbar.y + 6, &format!("REPLAY  {:02}:{:02} / {:02}:{:02}", cur_s / 60, cur_s % 60, max_s / 60, max_s % 60), FontFace::MonoBold, 11.0, COL_SEM_REQ, 0.3);

        let b_load = Rect::new(rbar.x + rbar.w - 64, rbar.y + 3, 56, 20);
        let b_save = Rect::new(b_load.x - 62, rbar.y + 3, 56, 20);
        r.layout.btn_save = b_save;
        r.layout.btn_load = b_load;
        draw_ui_btn(&mut r.fb, fw, fh, b_save, "SAVE", BtnStyle::DarkPlate, b_save.contains(mx, my), false, 9.5);
        draw_ui_btn(&mut r.fb, fw, fh, b_load, "LOAD", BtnStyle::DarkPlate, b_load.contains(mx, my), false, 9.5);

        let sr = Rect::new(rbar.x + 178, rbar.y + 4, (b_save.x - (rbar.x + 188)).max(60), 18);
        r.layout.scrub_rect = sr;
        fill_rect_a(&mut r.fb, fw, fh, sr.x, sr.y + 7, sr.w, 4, COL_LINE_FRAME, 220);
        let max_t = session.max_recorded_tick.max(1);
        let fill_w = ((s.tick as i64 * sr.w as i64) / max_t as i64).clamp(0, sr.w as i64) as i32;
        fill_rect_a(&mut r.fb, fw, fh, sr.x, sr.y + 7, fill_w, 4, COL_FOCUS_CORE, 255);
        fill_rect_a(&mut r.fb, fw, fh, sr.x + fill_w - 2, sr.y + 3, 5, 12, COL_PAPER_INVERT, 255);
        for m in &session.markers {
            let px = sr.x + (((m.tick as i64) * (sr.w as i64)) / (max_t as i64)).clamp(0, sr.w as i64) as i32;
            fill_rect_a(&mut r.fb, fw, fh, px, sr.y + 1, 2, 5, m.color, 230);
        }
    }

    // =========================================================================
    // F3 — FLOATING BOTTOM-LEFT CONTROL GROUPS (`1-0`), `+WAVE` & TERRAIN CHIP
    // =========================================================================
    let mut gx = 10;
    let terrain_h = 26;
    let terrain_y = h - bot_margin - terrain_h;
    let grp_y = terrain_y - 28;

    // Control Group / Platoon Pills
    for slot in 0..10usize {
        let cnt = r.control_groups[slot]
            .iter()
            .filter(|&&u| u < MAX_UNITS && s.u_active[u] != 0 && s.u_state[u] != STATE_EMBARKED)
            .count();
        if cnt == 0 {
            continue;
        }
        let key_n = if slot == 9 { 0 } else { slot + 1 };
        let lbl = format!("[{key_n}]x{cnt}");
        let pw = (lbl.len() as i32) * 8 + 14;
        let pr = Rect::new(gx, grp_y, pw, 24);
        r.layout.group_pills[slot] = pr;
        let any_sel = r.control_groups[slot].iter().any(|u| selected.contains(u));
        let hov = pr.contains(mx, my);
        fill_rect_a(&mut r.fb, fw, fh, pr.x, pr.y, pr.w, pr.h, if any_sel { fac_wash } else { COL_GLASS }, 230);
        if any_sel {
            draw_glow_rect(&mut r.fb, fw, fh, pr, fac_col, fac_col);
        } else {
            stroke_rect_a(&mut r.fb, fw, fh, pr.x, pr.y, pr.w, pr.h, if hov { COL_FOCUS_CORE } else { COL_LINE_FRAME }, 210);
        }
        draw_ttf_rect_centered(&mut r.fb, fw, fh, pr, &lbl, FontFace::MonoBold, 11.0, if any_sel { COL_INK_PRIMARY } else { COL_INK_BODY }, 0.1);
        gx += pw + 4;
    }

    // `+WAVE` Platoon Call-In Pill
    let wp = (r.active_wave_platoon as usize).min(MAX_PLATOONS - 1);
    let mut wave_cost = 0i32;
    let mut wave_cnt = 0usize;
    for slot in 0..(s.deck_card_cnt[0] as usize).min(MAX_DECK_CARDS) {
        if s.deck_platoon[0][slot] as usize == wp && s.deck_rem[0][slot] > 0 {
            let ut = s.deck_unit[0][slot] as usize;
            let trn = s.deck_trn[0][slot] as usize;
            wave_cost += UNIT_DEFS[ut].cost + if trn < UNIT_DEFS.len() { UNIT_DEFS[trn].cost } else { 0 };
            wave_cnt += 1;
        }
    }
    if wave_cnt > 0 && s.blue_ai == 0 {
        let wkey = if wp == 9 { 0 } else { wp + 1 };
        let wlbl = format!("+WAVE[{wkey}] {wave_cost}R");
        let ww = (wlbl.len() as i32) * 8 + 18;
        let wr = Rect::new(gx, grp_y, ww, 24);
        r.layout.btn_platoon_wave = wr;
        let afford = s.req[0] >= wave_cost;
        let hov = wr.contains(mx, my);
        fill_rect_a(&mut r.fb, fw, fh, wr.x, wr.y, wr.w, wr.h, if afford { COL_ELEV } else { COL_GLASS }, 232);
        stroke_rect_a(&mut r.fb, fw, fh, wr.x, wr.y, wr.w, wr.h, if hov || afford { COL_SEM_REQ } else { COL_LINE_FRAME }, 220);
        draw_ttf_rect_centered(&mut r.fb, fw, fh, wr, &wlbl, FontFace::MonoBold, 11.0, if afford { COL_SEM_REQ } else { COL_INK_MUTED }, 0.1);
    }

    // Sleek Hovered Terrain / Building Inspector Chip bottom-left
    let mtx = (r.mouse_world_x / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
    let mty = (r.mouse_world_y / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
    let mtp = &TERRAIN_PROPS[s.tile_type[mty * MAP_W + mtx] as usize];
    let mel = match s.tile_elev[mty * MAP_W + mtx] { 2 => "HI", 0 => "LO", _ => "LV1" };
    let b_hov = s.building_at_world(r.mouse_world_x, r.mouse_world_y);
    let (terr_txt, terr_col) = if b_hov >= 0 {
        let hb = b_hov as usize;
        let st = s.b_stories[hb].min(3) as usize;
        (format!("BLDG {}F (+{}% RNG)  |  HP {}  CAP {}/{}", st, BLDG_RANGE_PCT[st] - 100, s.b_hp[hb], s.b_occ_cnt[hb], s.b_cap[hb]), COL_SEM_REQ)
    } else {
        (format!("{} [{}]  |  COVER {}%  |  INF {}%  VEH {}%", mtp.name, mel, (100 - mtp.inf_dmg_pct).max(0), mtp.speed_inf_pct, mtp.speed_whl_pct), COL_INK_BODY)
    };
    let tc_w = (terr_txt.len() as i32 * 7 + 24).clamp(240, 390);
    let terr_r = Rect::new(10, terrain_y, tc_w, terrain_h);
    push_block(&mut r.layout, terr_r);
    fill_rect_a(&mut r.fb, fw, fh, terr_r.x, terr_r.y, terr_r.w, terr_r.h, COL_GLASS, 218);
    fill_rect_a(&mut r.fb, fw, fh, terr_r.x, terr_r.y, 2, terr_r.h, fac_col, 235);
    stroke_rect_a(&mut r.fb, fw, fh, terr_r.x, terr_r.y, terr_r.w, terr_r.h, COL_LINE_FRAME, 195);
    let ty_terr = vcenter_y(terr_r, FontFace::MonoReg, 11.5);
    draw_ttf_clipped(&mut r.fb, fw, fh, terr_r.x + 10, ty_terr, &terr_txt, FontFace::MonoReg, 11.5, terr_col, 255, 0.1, Some(Rect::new(terr_r.x + 8, terr_r.y, terr_r.w - 14, terr_r.h)));

    // =========================================================================
    // F4a — FLOATING BOTTOM-CENTER SELECTED UNIT DOSSIER (WARNO Style!)
    // =========================================================================
    let resolved_actions = resolve_selection_actions(
        s,
        selected,
        0,
        r.ability_mode.armed_action(),
        r.reverse_move_mode,
    );

    if !selected.is_empty() {
        let card_w = 376.min(w - 20);
        let card_h = 88;
        let card_x = ((w - card_w) / 2).max(terr_r.x + terr_r.w + 10).min(w - card_w - 360);
        let card_x = if card_x < 10 { (w - card_w) / 2 } else { card_x };
        let card_r = Rect::new(card_x, h - bot_margin - card_h, card_w, card_h);
        push_block(&mut r.layout, card_r);
        draw_glass_panel(&mut r.fb, fw, fh, card_r, 232, Some(fac_col));

        if selected.len() == 1 {
            let id = *selected.iter().next().unwrap();
            if s.u_active[id] != 0 {
                let def = &UNIT_DEFS[s.u_type[id] as usize];
                let st = s.u_stress[id];
                let (coh_lbl, coh_col) = if st < 250 {
                    ("HIGH", COL_SEM_READY)
                } else if st < 500 {
                    ("STEADY", COL_FOCUS_CORE)
                } else if st < 750 {
                    ("SHAKEN", COL_SEM_REQ)
                } else {
                    ("PANIC", COL_SIGNAL)
                };

                // Unit sprite thumbnail on left of dossier!
                let thumb = Rect::new(card_r.x + 8, card_r.y + 10, 64, 64);
                fill_rect_a(&mut r.fb, fw, fh, thumb.x, thumb.y, thumb.w, thumb.h, COL_RECESS, 240);
                stroke_rect_a(&mut r.fb, fw, fh, thumb.x, thumb.y, thumb.w, thumb.h, COL_LINE_HAIR, 200);
                blit_unit_in_box(&mut r.fb, fw, fh, &r.atlas, 0, def.id, 40, 0, thumb, 1.45);

                let ix = thumb.x + thumb.w + 10;
                let iw = card_r.x + card_r.w - ix - 10;
                draw_ttf_clipped(
                    &mut r.fb,
                    fw,
                    fh,
                    ix,
                    card_r.y + 8,
                    &format!("{} {}", def.name, vet_str(s.u_vet[id])),
                    FontFace::GroteskBold,
                    14.0,
                    COL_INK_PRIMARY,
                    255,
                    0.4,
                    Some(Rect::new(ix, card_r.y + 6, iw - 56, 20)),
                );
                draw_ttf_right(&mut r.fb, fw, fh, card_r.x + card_r.w - 10, card_r.y + 10, coh_lbl, FontFace::MonoBold, 10.0, coh_col, 0.4);

                // HP & Cohesion bars side-by-side
                let bar_y = card_r.y + 28;
                let half_b = (iw - 8) / 2;
                let hp_f = (s.u_hp[id].max(0) as f32 / s.u_max_hp[id].max(1) as f32).clamp(0.0, 1.0);
                fill_rect_a(&mut r.fb, fw, fh, ix, bar_y, half_b, 5, COL_RECESS, 240);
                fill_rect_a(&mut r.fb, fw, fh, ix, bar_y, ((half_b as f32) * hp_f).round() as i32, 5, COL_SEM_READY, 255);
                let coh_f = (1.0 - (st as f32 / 1000.0)).clamp(0.0, 1.0);
                fill_rect_a(&mut r.fb, fw, fh, ix + half_b + 8, bar_y, half_b, 5, COL_RECESS, 240);
                fill_rect_a(&mut r.fb, fw, fh, ix + half_b + 8, bar_y, ((half_b as f32) * coh_f).round() as i32, 5, coh_col, 255);

                // Telemetry Line 1: HP / Armor / Cargo / Garrison
                let g_st = Simulation::unit_garrison_stories(s, id);
                let l1 = if g_st > 0 {
                    format!("HP {}/{}  |  GARRISON {}F (+{}% RNG)", s.u_hp[id], s.u_max_hp[id], g_st, BLDG_RANGE_PCT[g_st] - 100)
                } else if def.transport_cap > 0 {
                    format!("HP {}/{}  |  CARGO {}/{}  |  F{}/S{}", s.u_hp[id], s.u_max_hp[id], s.u_passenger_cnt[id], def.transport_cap, def.front_armor, def.side_armor)
                } else if def.front_armor > 0 {
                    format!("HP {}/{}  |  F{}/S{}/R{}  ERA:{}", s.u_hp[id], s.u_max_hp[id], def.front_armor, def.side_armor, def.rear_armor, s.u_era[id])
                } else {
                    format!("HP {}/{}  |  {}  ({}M)", s.u_hp[id], s.u_max_hp[id], def.role, def.squad_size)
                };
                draw_ttf_clipped(&mut r.fb, fw, fh, ix, card_r.y + 40, &l1, FontFace::MonoReg, 10.5, COL_INK_BODY, 255, 0.1, Some(Rect::new(ix, card_r.y + 38, iw, 16)));

                // Telemetry Line 2: Weapon / Range / Pen / Ammo / Stealth
                let l2 = if s.u_stealth_mode[id] != 0 {
                    "STEALTH ACTIVE [H] — HOLD FIRE / 0 AOC".to_string()
                } else {
                    format!("RNG {}PX  |  AP {}  DMG {}  |  AMMO {}", def.range_px, def.pen, def.damage, s.u_ammo[id])
                };
                draw_ttf_clipped(&mut r.fb, fw, fh, ix, card_r.y + 59, &l2, FontFace::MonoBold, 10.5, if s.u_stealth_mode[id] != 0 { COL_SEM_STEALTH } else { COL_FOCUS_CORE }, 255, 0.2, Some(Rect::new(ix, card_r.y + 56, iw, 18)));
            }
        } else {
            // Multi-squad tactical summary + Formation toggle pill!
            draw_ttf(&mut r.fb, fw, fh, card_r.x + 14, card_r.y + 12, &format!("{} SQUADS SELECTED", selected.len()), FontFace::GroteskBold, 16.0, COL_INK_PRIMARY, 0.6);
            let form_r = Rect::new(card_r.x + card_r.w - 114, card_r.y + 10, 102, 24);
            r.layout.btn_formation = form_r;
            draw_ui_btn(&mut r.fb, fw, fh, form_r, &format!("[T] {}", form_name(r.active_formation)), BtnStyle::DarkPlate, form_r.contains(mx, my), false, 10.0);
            draw_ttf(&mut r.fb, fw, fh, card_r.x + 14, card_r.y + 40, "RMB-DRAG: ORIENTED FORMATION  |  CTRL+1-0: GROUP", FontFace::MonoReg, 10.5, COL_INK_BODY, 0.1);
            draw_ttf(&mut r.fb, fw, fh, card_r.x + 14, card_r.y + 59, "USE ORDERS MATRIX ON RIGHT OR HOTKEYS Q/Z/X/H/R/B/G", FontFace::MonoReg, 10.0, COL_INK_MUTED, 0.1);
        }
    }

    // =========================================================================
    // F4b — FLOATING BOTTOM-RIGHT GROUPED WARNO ORDERS MATRIX (MOVEMENT/COMBAT/SPECIAL)
    // =========================================================================
    if !resolved_actions.is_empty() && s.blue_ai == 0 {
        let mut mv = Vec::new();
        let mut cb = Vec::new();
        let mut sp = Vec::new();
        for a in &resolved_actions {
            match a.id {
                ActionId::AttackMove | ActionId::ReverseToggle | ActionId::Stop => mv.push(a),
                ActionId::Smoke | ActionId::Jetpack | ActionId::Phase | ActionId::Burrow => sp.push(a),
                _ => cb.push(a),
            }
        }
        let col_cnt = (if mv.is_empty() { 0 } else { 1 }) + (if cb.is_empty() { 0 } else { 1 }) + (if sp.is_empty() { 0 } else { 1 });
        let max_rows = mv.len().max(cb.len()).max(sp.len()).clamp(1, 5);
        let col_w = if compact_hud { 96 } else { 110 };
        let col_gap = 6;
        let pad = 8;
        let btn_h = 24;
        let btn_gap = 4;
        let box_w = col_cnt * col_w + (col_cnt - 1).max(0) * col_gap + pad * 2;
        let box_h = 26 + (max_rows as i32) * (btn_h + btn_gap) + pad;
        let box_r = Rect::new(w - box_w - 10, h - bot_margin - box_h, box_w, box_h);
        push_block(&mut r.layout, box_r);
        draw_glass_panel(&mut r.fb, fw, fh, box_r, 232, Some(COL_FOCUS_CORE));

        let mut col_x = box_r.x + pad;
        for (hdr, list) in [("MOVEMENT", mv), ("COMBAT", cb), ("SPECIAL", sp)] {
            if list.is_empty() {
                continue;
            }
            draw_ttf_rect_centered(&mut r.fb, fw, fh, Rect::new(col_x, box_r.y + 3, col_w, 18), hdr, FontFace::MonoBold, 11.0, COL_INK_MUTED, 0.5);
            fill_rect_a(&mut r.fb, fw, fh, col_x, box_r.y + 22, col_w, 1, COL_LINE_HAIR, 210);
            for (ri, act) in list.iter().take(5).enumerate() {
                let br = Rect::new(col_x, box_r.y + 26 + (ri as i32) * (btn_h + btn_gap), col_w, btn_h);
                if r.layout.action_pill_cnt < MAX_HUD_ACTION_PILLS {
                    r.layout.action_pills[r.layout.action_pill_cnt] = (br, act.id);
                    r.layout.action_pill_cnt += 1;
                }
                let hov = br.contains(mx, my);
                let active = act.active_or_armed;
                let ready = act.ready;
                let accent = match act.category {
                    ActionCategory::ActiveSpecial => COL_SIGNAL,
                    ActionCategory::IndirectFire => COL_FERRUM,
                    ActionCategory::CombatToggle => COL_FOCUS_CORE,
                    ActionCategory::TransportBldg => COL_SEM_READY,
                    ActionCategory::BaseOrder => COL_AEGIS,
                };
                fill_rect_a(&mut r.fb, fw, fh, br.x, br.y, br.w, br.h, if active { COL_ELEV } else if hov { COL_GLASS } else { COL_RECESS }, 238);
                if active {
                    draw_glow_rect(&mut r.fb, fw, fh, br, accent, accent);
                } else {
                    stroke_rect_a(&mut r.fb, fw, fh, br.x, br.y, br.w, br.h, if hov && ready { COL_FOCUS_CORE } else if ready { COL_LINE_FRAME } else { COL_LINE_HAIR }, 215);
                }
                let fg = if !ready && !active { COL_INK_DIM } else if active { COL_INK_PRIMARY } else { COL_INK_BODY };
                let by_txt = vcenter_y(br, FontFace::MonoBold, 11.0);
                draw_ttf_clipped(&mut r.fb, fw, fh, br.x + 6, by_txt, &act.pill_label, FontFace::MonoBold, 11.0, fg, 255, 0.0, Some(Rect::new(br.x + 4, br.y, br.w - 8, br.h)));
            }
            col_x += col_w + col_gap;
        }
    }

    // Keep unused helper reference silence-free when inspecting faction meta
    let _ = FACTION_META[(blue_fac as usize) % NUM_LAUNCH_FACTIONS].code;
    let _ = FP_SHIFT;
}
