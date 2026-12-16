// ============================================================================
// NEON ORDER — Complete Studio Menu Suite (Wasteland 3 x Citizen Sleeper x WARNO)
//
// Full-screen views rendered in our unified Obsidian Glass + TrueType UI Kit:
//   - A1: Title Screen (Wasteland 3 hero backdrop, left slash nav, rain, ticks)
//   - B1-B3: Skirmish Setup / Operation Briefing (Theater strips, Faction ribbon
//            & Battlegroups, 4 vertical AI Commander difficulty strips)
//   - C2: WARNO 3-Column Regiment / Division Selector (54 Official + Custom,
//         live Signature Unit isometric sprite previews & Platoon OOB summary)
//   - A2: Citizen Sleeper Frosted Blurred Pause Overlay (`ESC`)
//   - A3: Wasteland 3 Full-Bleed Victory / Defeat Epilogue
//   - D1-D4: Wasteland 3 Two-Column Options Suite (Display/Audio/Gameplay/Controls)
//   - E1: 7-Chapter Interactive Field Manual / Codex (Citizen Sleeper 3-col cards)
//   - E2: Deterministic `.nor` Replay Archive Browser
// ============================================================================

use crate::engine::deck::OFFICIAL_REGIMENTS_PER_FACTION;
use crate::engine::factions::{
    FACTION_META, NUM_LAUNCH_FACTIONS, UNIT_DEFS,
};
use crate::engine::maps::MAPS;
use crate::engine::settings::{ReplayEntry, UserSettings};
use crate::engine::state::SimState;
use crate::engine::types::*;
use crate::render::framebuffer::{
    ArmoryUiState, DisplaySettings, FitMode, PixelScale, Rect, ResolutionPreset,
};
use crate::render::menu_art::{blit_emblem, blit_plate_cover, menu_art, PlateId};
use crate::render::sprites::SpriteAtlas;
use crate::render::ttf_font::{
    draw_ttf, draw_ttf_centered, draw_ttf_clipped, draw_ttf_right, draw_ttf_shadow,
    draw_ttf_wrapped, measure_ttf, FontFace,
};
use crate::render::ui_kit::*;

// ============================================================================
// Screen State Machine & Hit Actions
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuScreen {
    Title,
    SkirmishSetup,
    RegimentPicker,
    Options,
    FieldManual,
    Replays,
    Paused,
    EndGame,
    InGame,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SkirmishStep {
    Theater = 0,
    Battlegroups = 1,
    CommandAi = 2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OptionsTab {
    Display = 0,
    Audio = 1,
    Gameplay = 2,
    Controls = 3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SliderKind {
    MasterVol,
    MusicVol,
    SfxVol,
    RainVol,
    CamPanSpeed,
    ZoomSpeed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuAction {
    None,
    GoScreen(MenuScreen),
    GoBack,
    OpenSkirmish(bool), // true = AI vs AI Spectator
    OpenArmory(u8),     // team 0 or 1
    OpenRegimentPicker(u8),
    QuitApp,
    // Skirmish Setup
    SetSkirmishStep(SkirmishStep),
    SelectTheater(i32),
    SetTeamFaction(u8, u8),
    CycleTeamArmy(u8, i32),
    SetAiDiff(u8),
    SetMatchAiVsAi(bool),
    LaunchSkirmish,
    // Regiment Picker (C2)
    RegFilterFaction(i8), // -1 = all, 0..2 = faction
    RegFilterSource(u8),  // 0 = all, 1 = official, 2 = custom
    RegSelectEntry(u8, usize), // (faction_id, army_idx_in_faction)
    RegScroll(i32),
    RegConfirm,
    RegEditInArmory,
    RegNewCustom,
    // Pause / InGame
    ResumeGame,
    RestartMatch,
    SaveReplay,
    QuitToTitle,
    // EndGame
    WatchReplay,
    Rematch,
    // Options (D1-D4)
    SetOptionsTab(OptionsTab),
    CycleResPreset,
    CyclePixelScale,
    CycleFitMode,
    ToggleFullscreen,
    ToggleRainFx,
    ToggleZoneFill,
    ToggleMusic,
    ToggleMute,
    ToggleEdgePan,
    ToggleCompactHud,
    ToggleDeployGuides,
    DragSlider(SliderKind, Rect),
    RestoreDefaults,
    // Field Manual (E1)
    SetGuideChapter(usize),
    // Replays (E2)
    SelectReplayIdx(usize),
    PlaySelectedReplay,
    RefreshReplays,
}

#[derive(Clone, Debug)]
pub struct MenuUiState {
    pub screen: MenuScreen,
    pub return_screen: MenuScreen,
    pub skirmish_step: SkirmishStep,
    pub options_tab: OptionsTab,
    pub guide_chapter: usize,
    pub title_focus: usize,
    pub anim_time: f32,

    // C2 Regiment Picker state
    pub reg_team: u8,
    pub reg_filter_faction: i8, // -1 = all, 0..2 = specific faction
    pub reg_filter_source: u8,  // 0 = all, 1 = official, 2 = custom
    pub reg_selected_fac: u8,
    pub reg_selected_idx: usize,
    pub reg_scroll: usize,

    // E2 Replay Archive state
    pub replays: Vec<ReplayEntry>,
    pub selected_replay: usize,

    // Active drag slider (Options)
    pub active_slider: Option<(SliderKind, Rect)>,

    // Pixel-exact hit targets populated on every render pass
    pub hits: Vec<(Rect, MenuAction)>,
}

impl Default for MenuUiState {
    fn default() -> Self {
        Self {
            screen: MenuScreen::Title,
            return_screen: MenuScreen::Title,
            skirmish_step: SkirmishStep::Theater,
            options_tab: OptionsTab::Display,
            guide_chapter: 0,
            title_focus: 0,
            anim_time: 0.0,
            reg_team: 0,
            reg_filter_faction: -1,
            reg_filter_source: 0,
            reg_selected_fac: 0,
            reg_selected_idx: 0,
            reg_scroll: 0,
            replays: Vec::new(),
            selected_replay: 0,
            active_slider: None,
            hits: Vec::with_capacity(64),
        }
    }
}

impl MenuUiState {
    pub fn hit_test(&self, x: i32, y: i32) -> MenuAction {
        for &(r, act) in self.hits.iter().rev() {
            if r.contains(x, y) {
                return act;
            }
        }
        MenuAction::None
    }

    pub fn push_hit(&mut self, r: Rect, act: MenuAction) {
        self.hits.push((r, act));
    }

    pub fn open_screen(&mut self, target: MenuScreen) {
        if self.screen != target {
            if !matches!(target, MenuScreen::Title | MenuScreen::InGame) {
                self.return_screen = self.screen;
            }
            self.screen = target;
            self.active_slider = None;
        }
    }

    pub fn open_regiment_picker(&mut self, team: u8, current_fac: u8, current_idx: usize) {
        self.return_screen = self.screen;
        self.screen = MenuScreen::RegimentPicker;
        self.reg_team = team;
        self.reg_filter_faction = -1;
        self.reg_filter_source = 0;
        self.reg_selected_fac = current_fac;
        self.reg_selected_idx = current_idx;
        self.reg_scroll = 0;
    }

    pub fn is_full_menu(&self) -> bool {
        matches!(
            self.screen,
            MenuScreen::Title
                | MenuScreen::SkirmishSetup
                | MenuScreen::RegimentPicker
                | MenuScreen::Options
                | MenuScreen::FieldManual
                | MenuScreen::Replays
                | MenuScreen::EndGame
        )
    }
}

// ============================================================================
// Shared Render Context passed into menu drawers
// ============================================================================

pub struct MenuRenderCtx<'a> {
    pub mouse_x: i32,
    pub mouse_y: i32,
    pub selected_map_id: i32,
    pub selected_ai_diff: u8,
    pub launch_ai_vs_ai: bool,
    pub armory: &'a ArmoryUiState,
    pub atlas: &'a SpriteAtlas,
    pub display: &'a DisplaySettings,
    pub settings: &'a UserSettings,
    pub sim: &'a SimState,
}

// ============================================================================
// Top-Level Dispatcher
// ============================================================================

pub fn draw_active_menu(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    menu.hits.clear();
    match menu.screen {
        MenuScreen::Title => draw_title_screen(buf, bw, bh, menu, ctx),
        MenuScreen::SkirmishSetup => draw_skirmish_setup(buf, bw, bh, menu, ctx),
        MenuScreen::RegimentPicker => draw_regiment_picker(buf, bw, bh, menu, ctx),
        MenuScreen::Options => draw_options_screen(buf, bw, bh, menu, ctx),
        MenuScreen::FieldManual => draw_field_manual_screen(buf, bw, bh, menu, ctx),
        MenuScreen::Replays => draw_replays_screen(buf, bw, bh, menu, ctx),
        MenuScreen::Paused => draw_pause_screen(buf, bw, bh, menu, ctx),
        MenuScreen::EndGame => draw_endgame_screen(buf, bw, bh, menu, ctx),
        MenuScreen::InGame => {}
    }
}

// ============================================================================
// Helper: Atmospheric Backdrop + Header Chrome
// ============================================================================

fn draw_studio_backdrop(buf: &mut [u32], bw: usize, bh: usize, plate: PlateId, veil_alpha: u32, time_s: f32, rain: bool) {
    let full = Rect::new(0, 0, bw as i32, bh as i32);
    let art = menu_art().plate(plate);
    blit_plate_cover(buf, bw, bh, full, art, 0.55, 0.48, 0.5);
    fill_rect_a(buf, bw, bh, 0, 0, bw as i32, bh as i32, COL_VOID, veil_alpha);
    // Subtle cold teal atmospheric glow near center-top (Wasteland 3 Options/Difficulty mood!)
    fill_vgrad_alpha(buf, bw, bh, 0, 0, bw as i32, (bh as i32) / 2, 0x0B1E2E, 60, 0);
    if rain {
        draw_menu_rain(buf, bw, bh, time_s, 36);
    }
    draw_corner_ticks(buf, bw, bh, 14, 9, COL_INK_MUTED, 190);
}

// ============================================================================
// A1 — TITLE SCREEN (Wasteland 3 Hero Composition x Citizen Sleeper Precision)
// ============================================================================

fn draw_title_screen(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    let w = bw as i32;
    let h = bh as i32;
    let full = Rect::new(0, 0, w, h);

    // 1. Full-bleed rain-soaked mech hero art (mech sits on right 60%, dark ruins on left 40%!)
    let hero = menu_art().plate(PlateId::TitleHero);
    blit_plate_cover(buf, bw, bh, full, hero, 1.0, 0.96, 0.45);

    // 2. Left-third directional vignette + bottom fade for effortless typography contrast
    fill_hgrad_alpha(buf, bw, bh, 0, 0, (w as f32 * 0.56) as i32, h, COL_VOID, 232, 0);
    fill_vgrad_alpha(buf, bw, bh, 0, (h as f32 * 0.72) as i32, w, h - (h as f32 * 0.72) as i32, COL_VOID, 0, 210);
    fill_vgrad_alpha(buf, bw, bh, 0, 0, w, 96, COL_VOID, 130, 0);

    // 3. Subtle animated rain + Citizen Sleeper 4 corner registration triangles
    if ctx.settings.rain_fx {
        draw_menu_rain(buf, bw, bh, menu.anim_time, 65);
    }
    draw_corner_ticks(buf, bw, bh, 16, 10, COL_INK_BODY, 175);

    // 4. Top-Right Active Command Badge (Wasteland 3 profile badge style — click to open Armory!)
    let blue_fac = ctx.armory.blue_faction;
    let blue_deck = ctx.armory.launch_deck_for(0);
    let (fac_col, _, _) = faction_palette(blue_fac);
    let badge_w = 270.min(w / 3);
    let badge_r = Rect::new(w - badge_w - 36, 30, badge_w, 54);
    let badge_hov = badge_r.contains(ctx.mouse_x, ctx.mouse_y);
    fill_rect_a(buf, bw, bh, badge_r.x, badge_r.y, badge_r.w, badge_r.h, COL_GLASS, if badge_hov { 235 } else { 195 });
    stroke_rect_a(buf, bw, bh, badge_r.x, badge_r.y, badge_r.w, badge_r.h, if badge_hov { fac_col } else { COL_LINE_FRAME }, 220);
    fill_rect_a(buf, bw, bh, badge_r.x, badge_r.y, 3, badge_r.h, fac_col, 255);
    let emb_r = Rect::new(badge_r.x + badge_r.w - 46, badge_r.y + 7, 40, 40);
    fill_rect_a(buf, bw, bh, emb_r.x, emb_r.y, emb_r.w, emb_r.h, COL_RECESS, 220);
    blit_emblem(buf, bw, bh, Rect::new(emb_r.x + 4, emb_r.y + 4, 32, 32), menu_art().emblem(blue_fac), fac_col, 240);
    draw_ttf(buf, bw, bh, badge_r.x + 14, badge_r.y + 10, "ACTIVE BATTLEGROUP", FontFace::MonoReg, 10.5, COL_INK_MUTED, 1.0);
    let deck_clip = if blue_deck.name.len() > 22 { &blue_deck.name[..22] } else { &blue_deck.name };
    draw_ttf(buf, bw, bh, badge_r.x + 14, badge_r.y + 26, deck_clip, FontFace::GroteskBold, 14.0, COL_INK_PRIMARY, 0.5);
    menu.push_hit(badge_r, MenuAction::OpenArmory(0));

    // 5. Left-Third Title Wordmark + Borderless Vertical Navigation Stack
    let compact = h < 660;
    let nav_x = ((w as f32) * 0.068).round().clamp(32.0, 128.0) as i32;
    let title_sz = if w >= 1500 { 64.0 } else if w >= 1100 { 52.0 } else { 40.0 };
    let title_y = if compact { (h as f32 * 0.24) as i32 } else { (h as f32 * 0.34) as i32 };

    draw_ttf(
        buf,
        bw,
        bh,
        nav_x + 2,
        title_y - 22,
        "SECTOR 07 // STRATEGIC COMMAND",
        FontFace::MonoReg,
        if compact { 11.0 } else { 12.0 },
        COL_INK_MUTED,
        2.4,
    );
    draw_ttf_shadow(buf, bw, bh, nav_x, title_y, "NEON ORDER", FontFace::GroteskBold, title_sz, COL_INK_PRIMARY, 2.0);
    // Razor-sharp crimson signal rule below wordmark (Citizen Sleeper accent punch!)
    let rule_y = title_y + (title_sz as i32) + 8;
    fill_rect_a(buf, bw, bh, nav_x + 2, rule_y, 64, 3, COL_SIGNAL, 255);
    fill_rect_a(buf, bw, bh, nav_x + 72, rule_y + 1, 140, 1, COL_LINE_FRAME, 190);

    #[cfg(not(target_arch = "wasm32"))]
    let items: &[(&str, MenuAction)] = &[
        ("SKIRMISH", MenuAction::OpenSkirmish(false)),
        ("ARMORY & BATTLEGROUPS", MenuAction::OpenArmory(0)),
        ("LIVE SPECTATOR", MenuAction::OpenSkirmish(true)),
        ("REPLAY ARCHIVE", MenuAction::GoScreen(MenuScreen::Replays)),
        ("FIELD MANUAL", MenuAction::GoScreen(MenuScreen::FieldManual)),
        ("OPTIONS", MenuAction::GoScreen(MenuScreen::Options)),
        ("EXIT TO DESKTOP", MenuAction::QuitApp),
    ];
    #[cfg(target_arch = "wasm32")]
    let items: &[(&str, MenuAction)] = &[
        ("SKIRMISH", MenuAction::OpenSkirmish(false)),
        ("ARMORY & BATTLEGROUPS", MenuAction::OpenArmory(0)),
        ("LIVE SPECTATOR", MenuAction::OpenSkirmish(true)),
        ("REPLAY ARCHIVE", MenuAction::GoScreen(MenuScreen::Replays)),
        ("FIELD MANUAL", MenuAction::GoScreen(MenuScreen::FieldManual)),
        ("OPTIONS", MenuAction::GoScreen(MenuScreen::Options)),
    ];

    let nav_y0 = rule_y + if compact { 20 } else { 32 };
    let row_h = if compact { 32 } else { 40 };
    let row_gap = if compact { 4 } else { 6 };
    let bar_w = if w >= 1400 { 330 } else { 280 };
    let nav_px = if compact { 16.0 } else { 19.0 };

    // Hover updates visual focus smoothly
    for (idx, &(_, _)) in items.iter().enumerate() {
        let ry = nav_y0 + (idx as i32) * (row_h + row_gap);
        let r = Rect::new(nav_x - 8, ry, bar_w, row_h);
        if r.contains(ctx.mouse_x, ctx.mouse_y) {
            menu.title_focus = idx;
        }
    }
    if menu.title_focus >= items.len() {
        menu.title_focus = 0;
    }

    for (idx, &(label, action)) in items.iter().enumerate() {
        let ry = nav_y0 + (idx as i32) * (row_h + row_gap);
        let r = Rect::new(nav_x - 8, ry, bar_w, row_h);
        let focused = menu.title_focus == idx;

        if focused {
            // Wasteland 3 crisp chalk slash bar with crimson accent edge!
            draw_slash_bar(buf, bw, bh, r, COL_PAPER_INVERT);
            fill_rect_a(buf, bw, bh, r.x, r.y, 4, r.h, COL_SIGNAL, 255);
            let (_, th) = measure_ttf(label, FontFace::GroteskBold, nav_px, 1.4);
            draw_ttf(buf, bw, bh, r.x + 16, r.y + (r.h - th) / 2 - 1, label, FontFace::GroteskBold, nav_px, COL_INK_INVERT, 1.4);
        } else {
            let (_, th) = measure_ttf(label, FontFace::GroteskMed, nav_px, 1.2);
            draw_ttf_shadow(buf, bw, bh, r.x + 12, r.y + (r.h - th) / 2 - 1, label, FontFace::GroteskMed, nav_px, COL_INK_BODY, 1.2);
        }
        menu.push_hit(r, action);
    }

    // 6. Bottom-Right Minimalist Version Stamp (Wasteland 3 style)
    let ver = "v0.1.0 // NEON ORDER";
    let (vw, _) = measure_ttf(ver, FontFace::MonoReg, 11.5, 0.8);
    let vr = Rect::new(w - vw - 52, h - 46, vw + 20, 24);
    fill_rect_a(buf, bw, bh, vr.x, vr.y, vr.w, vr.h, COL_GLASS, 210);
    stroke_rect_a(buf, bw, bh, vr.x, vr.y, vr.w, vr.h, COL_LINE_FRAME, 180);
    draw_ttf_centered(buf, bw, bh, vr.x + vr.w / 2, vr.y + 5, ver, FontFace::MonoReg, 11.5, COL_INK_MUTED, 0.8);
}

// ============================================================================
// B1-B3 — SKIRMISH SETUP / OPERATION BRIEFING (3-Step Full-Screen Flow)
// ============================================================================

fn draw_skirmish_setup(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    let w = bw as i32;
    let h = bh as i32;
    draw_studio_backdrop(buf, bw, bh, PlateId::BackdropLore, 208, menu.anim_time, ctx.settings.rain_fx);

    let pad_x = ((w as f32) * 0.045).round().clamp(24.0, 84.0) as i32;
    let hdr_h = 74;
    let foot_h = 72;

    // Top Header Bar
    fill_rect_a(buf, bw, bh, 0, 0, w, hdr_h, COL_GLASS, 225);
    fill_rect_a(buf, bw, bh, 0, hdr_h - 1, w, 1, COL_LINE_HAIR, 255);

    let mode_kicker = if ctx.launch_ai_vs_ai {
        "CONQUEST SKIRMISH // LIVE SPECTATOR (AI VS AI)"
    } else {
        "CONQUEST SKIRMISH // 2,000 VP COMMAND OPERATION"
    };
    draw_ttf(buf, bw, bh, pad_x, 12, mode_kicker, FontFace::MonoReg, 11.0, COL_FOCUS_CORE, 1.4);
    draw_ttf(buf, bw, bh, pad_x, 28, "OPERATION BRIEFING", FontFace::GroteskBold, 28.0, COL_INK_PRIMARY, 1.4);

    // Top-right Back button
    let back_r = Rect::new(w - pad_x - 108, 20, 108, 34);
    let back_hov = back_r.contains(ctx.mouse_x, ctx.mouse_y);
    draw_ui_btn(buf, bw, bh, back_r, "BACK", BtnStyle::DarkPlate, back_hov, false, 13.0);
    menu.push_hit(back_r, MenuAction::GoScreen(MenuScreen::Title));

    // 3 Numbered Step Tabs in Header Center-Right (Citizen Sleeper circular badges!)
    let steps = [
        (SkirmishStep::Theater, "1", "THEATER"),
        (SkirmishStep::Battlegroups, "2", "BATTLEGROUPS"),
        (SkirmishStep::CommandAi, "3", "COMMAND AI"),
    ];
    let step_w = if w >= 1200 { 166 } else { 132 };
    let step_gap = 12;
    let total_steps_w = step_w * 3 + step_gap * 2;
    let steps_x0 = ((back_r.x - total_steps_w - 28).max(pad_x + 310)).min(w - pad_x - 120 - total_steps_w);
    for (i, &(st, num, lbl)) in steps.iter().enumerate() {
        let sr = Rect::new(steps_x0 + (i as i32) * (step_w + step_gap), 18, step_w, 38);
        let active = menu.skirmish_step == st;
        let hov = sr.contains(ctx.mouse_x, ctx.mouse_y);
        if active || hov {
            fill_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, COL_ELEV, if active { 230 } else { 165 });
        }
        if active {
            fill_rect_a(buf, bw, bh, sr.x, sr.y + sr.h - 2, sr.w, 2, COL_FOCUS_CORE, 255);
        } else {
            stroke_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, COL_LINE_HAIR, 180);
        }
        draw_numbered_circle(
            buf,
            bw,
            bh,
            sr.x + 20,
            sr.y + sr.h / 2,
            11,
            num,
            if active { COL_PAPER_INVERT } else { COL_LINE_FRAME },
            if active { COL_INK_INVERT } else { COL_INK_BODY },
        );
        draw_ttf(
            buf,
            bw,
            bh,
            sr.x + 38,
            sr.y + 11,
            lbl,
            FontFace::GroteskBold,
            if w >= 1200 { 13.5 } else { 12.0 },
            if active { COL_INK_PRIMARY } else { COL_INK_MUTED },
            1.0,
        );
        menu.push_hit(sr, MenuAction::SetSkirmishStep(st));
    }

    // Content Stage Rect
    let stage = Rect::new(pad_x, hdr_h + 22, w - pad_x * 2, h - hdr_h - foot_h - 44);
    match menu.skirmish_step {
        SkirmishStep::Theater => draw_skirmish_theater_step(buf, bw, bh, stage, menu, ctx),
        SkirmishStep::Battlegroups => draw_skirmish_battlegroups_step(buf, bw, bh, stage, menu, ctx),
        SkirmishStep::CommandAi => draw_skirmish_ai_step(buf, bw, bh, stage, menu, ctx),
    }

    // Persistent Bottom Launch Bar
    let fy = h - foot_h;
    fill_rect_a(buf, bw, bh, 0, fy, w, foot_h, COL_GLASS, 240);
    fill_rect_a(buf, bw, bh, 0, fy, w, 1, COL_LINE_FRAME, 220);

    let m = &MAPS[(ctx.selected_map_id as usize) % NUM_MAPS];
    let b_deck = ctx.armory.launch_deck_for(0);
    let r_deck = ctx.armory.launch_deck_for(1);
    let d_name = AI_DIFF_NAMES[(ctx.selected_ai_diff as usize) % NUM_AI_DIFFS];
    let mode_lbl = if ctx.launch_ai_vs_ai { "AI VS AI" } else { "HUMAN VS AI" };

    draw_ttf(buf, bw, bh, pad_x, fy + 14, "OPERATION SUMMARY", FontFace::MonoReg, 10.5, COL_INK_MUTED, 1.2);
    let sum = format!(
        "{}  //  {} VS {}  //  {} AI  //  {}",
        m.code,
        clip_name(&b_deck.name, 18),
        clip_name(&r_deck.name, 18),
        d_name,
        mode_lbl
    );
    draw_ttf_clipped(
        buf,
        bw,
        bh,
        pad_x,
        fy + 32,
        &sum,
        FontFace::MonoBold,
        13.0,
        COL_INK_PRIMARY,
        255,
        0.3,
        Some(Rect::new(pad_x, fy + 26, (w - pad_x * 2 - 470).max(160), 28)),
    );

    // Bottom-right CTAs: [ARMORY] [NEXT STEP] [LAUNCH OPERATION]
    let launch_w = 236;
    let launch_r = Rect::new(w - pad_x - launch_w, fy + 16, launch_w, 40);
    let launch_hov = launch_r.contains(ctx.mouse_x, ctx.mouse_y);
    draw_ui_btn(buf, bw, bh, launch_r, "LAUNCH OPERATION", BtnStyle::SolidAccent(COL_SIGNAL), launch_hov, false, 15.0);
    menu.push_hit(launch_r, MenuAction::LaunchSkirmish);

    let next_step = match menu.skirmish_step {
        SkirmishStep::Theater => Some((SkirmishStep::Battlegroups, "NEXT: BATTLEGROUPS >")),
        SkirmishStep::Battlegroups => Some((SkirmishStep::CommandAi, "NEXT: COMMAND AI >")),
        SkirmishStep::CommandAi => None,
    };
    let mut rx = launch_r.x - 12;
    if let Some((ns, nlbl)) = next_step {
        let nw = 188;
        let nr = Rect::new(rx - nw, fy + 16, nw, 40);
        let nhov = nr.contains(ctx.mouse_x, ctx.mouse_y);
        draw_ui_btn(buf, bw, bh, nr, nlbl, BtnStyle::SolidLight, nhov, false, 12.5);
        menu.push_hit(nr, MenuAction::SetSkirmishStep(ns));
        rx = nr.x - 12;
    }

    let arm_w = 132;
    let arm_r = Rect::new(rx - arm_w, fy + 16, arm_w, 40);
    let arm_hov = arm_r.contains(ctx.mouse_x, ctx.mouse_y);
    draw_ui_btn(buf, bw, bh, arm_r, "ARMORY [A]", BtnStyle::DarkPlate, arm_hov, false, 13.0);
    menu.push_hit(arm_r, MenuAction::OpenArmory(0));
}

fn draw_skirmish_theater_step(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    stage: Rect,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    // Wasteland 3 composition: Left 60% = 3 tall vertical monochrome-to-color art strips, Right 38% = Tactical Dossier
    let gap = 16;
    let dossier_w = ((stage.w as f32) * 0.37).round().clamp(300.0, 500.0) as i32;
    let cards_area_w = stage.w - dossier_w - 24;
    let card_w = (cards_area_w - gap * 2) / 3;
    let card_h = stage.h.min(620);
    let card_y = stage.y + (stage.h - card_h) / 2;

    let theater_tags = [
        ("SECTOR 07", "3-LANE COMBINED ARMS", "12 VP MAX"),
        ("DARK STREAM", "URBAN RIVER & WOODS", "12 VP MAX"),
        ("MESA CANYON", "RUNWAY ARMOR & AIR", "12 VP MAX"),
    ];

    for idx in 0..NUM_MAPS {
        let active = ctx.selected_map_id == idx as i32;
        let base_r = Rect::new(stage.x + (idx as i32) * (card_w + gap), card_y, card_w, card_h);
        let hov = base_r.contains(ctx.mouse_x, ctx.mouse_y);
        let r = if active {
            Rect::new(base_r.x - 2, base_r.y - 6, base_r.w + 4, base_r.h + 12)
        } else {
            base_r
        };

        let plate = menu_art().plate(PlateId::Theater(idx));
        let sat = if active { 1.0 } else if hov { 0.45 } else { 0.06 };
        let bri = if active { 1.0 } else if hov { 0.72 } else { 0.48 };
        blit_plate_cover(buf, bw, bh, r, plate, sat, bri, 0.42);

        // Clean dark readability scrim at bottom & top of strip
        fill_vgrad_alpha(buf, bw, bh, r.x, r.y + r.h - 150, r.w, 150, COL_VOID, 0, 235);
        fill_vgrad_alpha(buf, bw, bh, r.x, r.y, r.w, 56, COL_VOID, 175, 0);

        if active {
            draw_glow_rect(buf, bw, bh, r, COL_FOCUS_CORE, COL_FOCUS_GLOW);
        } else {
            stroke_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, if hov { COL_LINE_HOVER } else { COL_LINE_FRAME }, 220);
        }

        let (kicker, sub, vp_tag) = theater_tags[idx];
        draw_ttf(buf, bw, bh, r.x + 14, r.y + 12, kicker, FontFace::MonoBold, 11.0, if active { COL_FOCUS_CORE } else { COL_INK_MUTED }, 1.2);
        draw_ttf_right(buf, bw, bh, r.x + r.w - 14, r.y + 12, vp_tag, FontFace::MonoReg, 10.5, COL_INK_MUTED, 0.6);

        draw_ttf_shadow(buf, bw, bh, r.x + 14, r.y + r.h - 68, MAPS[idx].code, FontFace::GroteskBold, 22.0, if active { COL_INK_PRIMARY } else { COL_INK_BODY }, 1.0);
        draw_ttf(buf, bw, bh, r.x + 14, r.y + r.h - 36, sub, FontFace::MonoReg, 11.5, if active { COL_FOCUS_CORE } else { COL_INK_MUTED }, 0.6);

        if active {
            fill_rect_a(buf, bw, bh, r.x + 14, r.y + r.h - 14, 48, 3, COL_FOCUS_CORE, 255);
        }

        menu.push_hit(r, MenuAction::SelectTheater(idx as i32));
    }

    // Right-Side Tactical Dossier Panel
    let dr = Rect::new(stage.x + stage.w - dossier_w, card_y, dossier_w, card_h);
    draw_glass_panel(buf, bw, bh, dr, 232, Some(COL_FOCUS_CORE));

    let mid = (ctx.selected_map_id as usize) % NUM_MAPS;
    let m = &MAPS[mid];
    let dx = dr.x + 24;
    let dw = dr.w - 48;

    draw_ttf(buf, bw, bh, dx, dr.y + 20, "THEATER DOSSIER", FontFace::MonoReg, 11.0, COL_FOCUS_CORE, 1.8);
    draw_ttf(buf, bw, bh, dx, dr.y + 38, m.code, FontFace::GroteskBold, 28.0, COL_INK_PRIMARY, 1.0);
    fill_rect_a(buf, bw, bh, dx, dr.y + 76, dw, 1, COL_LINE_FRAME, 220);

    // Schematic Sector Topology Map drawn cleanly in vector style!
    let map_box_h = ((dr.h as f32) * 0.34).round().clamp(140.0, 210.0) as i32;
    let map_box = Rect::new(dx, dr.y + 92, dw, map_box_h);
    fill_rect_a(buf, bw, bh, map_box.x, map_box.y, map_box.w, map_box.h, COL_RECESS, 245);
    stroke_rect_a(buf, bw, bh, map_box.x, map_box.y, map_box.w, map_box.h, COL_LINE_FRAME, 200);
    // Subtle tactical grid
    for g in 1..6 {
        let gx = map_box.x + (map_box.w * g) / 6;
        fill_rect_a(buf, bw, bh, gx, map_box.y + 1, 1, map_box.h - 2, COL_LINE_HAIR, 120);
    }
    for g in 1..4 {
        let gy = map_box.y + (map_box.h * g) / 4;
        fill_rect_a(buf, bw, bh, map_box.x + 1, gy, map_box.w - 2, 1, COL_LINE_HAIR, 120);
    }
    // Blue & Red deployment edge bands
    let belt_w = (map_box.w * 22) / 100;
    fill_rect_a(buf, bw, bh, map_box.x + 1, map_box.y + 1, belt_w, map_box.h - 2, COL_AEGIS, 26);
    fill_rect_a(buf, bw, bh, map_box.x + belt_w, map_box.y + 1, 1, map_box.h - 2, COL_AEGIS, 150);
    fill_rect_a(buf, bw, bh, map_box.x + map_box.w - belt_w - 1, map_box.y + 1, belt_w, map_box.h - 2, COL_SIGNAL, 26);
    fill_rect_a(buf, bw, bh, map_box.x + map_box.w - belt_w - 1, map_box.y + 1, 1, map_box.h - 2, COL_SIGNAL, 150);

    // Draw all 5 Conquest sectors in their real map coordinates!
    for sec in &m.sectors {
        let sx = map_box.x + ((sec.x_tiles * map_box.w) / (MAP_W as i32)).clamp(20, map_box.w - 20);
        let sy = map_box.y + ((sec.y_tiles * map_box.h) / (MAP_H as i32)).clamp(18, map_box.h - 18);
        let col = if sec.vp_weight >= 4 {
            COL_SIGNAL
        } else if sec.vp_weight >= 3 {
            COL_FOCUS_CORE
        } else {
            COL_INK_MUTED
        };
        let pill = Rect::new(sx - 20, sy - 11, 40, 22);
        fill_rect_a(buf, bw, bh, pill.x, pill.y, pill.w, pill.h, COL_GLASS, 235);
        stroke_rect_a(buf, bw, bh, pill.x, pill.y, pill.w, pill.h, col, 235);
        let lbl = format!("{}+{}", sec.code, sec.vp_weight);
        draw_ttf_centered(buf, bw, bh, sx, sy - 7, &lbl, FontFace::MonoBold, 11.5, col, 0.3);
    }
    draw_ttf(buf, bw, bh, map_box.x + 8, map_box.y + map_box.h - 16, "BLUE DEPLOY", FontFace::MonoReg, 9.5, COL_AEGIS, 0.6);
    draw_ttf_right(buf, bw, bh, map_box.x + map_box.w - 8, map_box.y + map_box.h - 16, "RED DEPLOY", FontFace::MonoReg, 9.5, COL_SIGNAL, 0.6);

    // Body copy + Wasteland-style `>` bulleted tactical intel
    let desc = match mid {
        0 => "High-tempo three-lane operational corridor anchored by the fortified Riverbend Citadel. Armored breakthroughs race across the central highway while infantry contest multi-story urban blocks.",
        1 => "Dense woodland ambush theater bisected by a swollen dark river. High-stealth recon, forest infantry, and optical SAM screens punish unsupported armor columns.",
        _ => "Elevated concrete airbase perched over sheer basalt canyons. Wide sightlines reward long-range KE tank destroyers, radar IADS umbrellas, and deep air-cav flank strikes.",
    };
    let mut y = draw_ttf_wrapped(buf, bw, bh, dx, map_box.y + map_box.h + 18, dw, 19, desc, FontFace::MonoReg, 12.5, COL_INK_BODY, 5);
    y += 12;

    let bullets: [(&str, u32); 3] = match mid {
        0 => [
            ("Riverbend Citadel (+4 VP) dominates center scoring", COL_FOCUS_CORE),
            ("Multi-story blocks grant up to +38% range & optics", COL_INK_BODY),
            ("Balanced lanes for armor, urban infantry & artillery", COL_SEM_READY),
        ],
        1 => [
            ("Heavy treeline concealment (up to 2.4x stealth)", COL_SEM_READY),
            ("Bridge & ford chokepoints reward artillery smoke", COL_FOCUS_CORE),
            ("Bring Recon GSR & thermobaric flushers for woods", COL_SEM_REQ),
        ],
        _ => [
            ("Long runway firing lanes favor high-KE armor & TDs", COL_FOCUS_CORE),
            ("High-ground mesas amplify radar AA & SEAD duels", COL_SIGNAL),
            ("Fast hover & air-cav flanks bypass central killzone", COL_SEM_REQ),
        ],
    };
    for &(txt, col) in &bullets {
        if y + 20 > dr.y + dr.h - 12 {
            break;
        }
        draw_ttf(buf, bw, bh, dx, y, ">", FontFace::MonoBold, 12.5, COL_FOCUS_CORE, 0.0);
        y = draw_ttf_wrapped(buf, bw, bh, dx + 16, y, dw - 16, 18, txt, FontFace::MonoReg, 12.0, col, 2) + 4;
    }
}

fn draw_skirmish_battlegroups_step(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    stage: Rect,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    let blue_fac = ctx.armory.blue_faction;
    let (ribbon_col, _, _) = faction_palette(blue_fac);

    // Citizen Sleeper Full-Width Chromatic Ribbon across top of stage!
    let rib_h = 44;
    let rib_y = stage.y + 2;
    fill_rect_a(buf, bw, bh, 0, rib_y, bw as i32, rib_h, ribbon_col, 240);
    draw_ttf(
        buf,
        bw,
        bh,
        stage.x,
        rib_y + 9,
        "BATTLEGROUP DEPLOYMENT  //  SELECT FORCES",
        FontFace::GroteskBold,
        20.0,
        COL_INK_INVERT,
        1.6,
    );

    // Match Mode toggle inside right end of chromatic ribbon
    let mode_w = 276;
    let m0 = Rect::new(stage.x + stage.w - mode_w, rib_y + 7, 134, 30);
    let m1 = Rect::new(m0.x + 140, rib_y + 7, 136, 30);
    for (r, is_ai, lbl) in [(m0, false, "HUMAN VS AI"), (m1, true, "AI VS AI")] {
        let active = ctx.launch_ai_vs_ai == is_ai;
        fill_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, if active { COL_INK_INVERT } else { COL_GLASS }, if active { 255 } else { 150 });
        draw_ttf_centered(
            buf,
            bw,
            bh,
            r.x + r.w / 2,
            r.y + 7,
            lbl,
            FontFace::GroteskBold,
            12.0,
            if active { COL_INK_PRIMARY } else { COL_INK_INVERT },
            0.8,
        );
        menu.push_hit(r, MenuAction::SetMatchAiVsAi(is_ai));
    }

    // Two Large Side-by-Side Faction & Battlegroup Dossier Cards
    let cards_y = rib_y + rib_h + 20;
    let cards_h = (stage.y + stage.h - cards_y).max(260);
    let gap = 24;
    let card_w = (stage.w - gap) / 2;

    let blue_deck = ctx.armory.launch_deck_for(0);
    let red_deck = ctx.armory.launch_deck_for(1);
    let sides = [
        (
            0u8,
            if ctx.launch_ai_vs_ai { "BLUE FORCE // AI COMMANDER 1" } else { "BLUE FORCE // PLAYER COMMAND" },
            COL_SEM_ALLY,
            ctx.armory.blue_faction,
            &blue_deck,
            Rect::new(stage.x, cards_y, card_w, cards_h),
        ),
        (
            1u8,
            if ctx.launch_ai_vs_ai { "RED FORCE // AI COMMANDER 2" } else { "RED FORCE // HOSTILE OPFOR" },
            COL_SEM_HOSTILE,
            ctx.armory.red_faction,
            &red_deck,
            Rect::new(stage.x + card_w + gap, cards_y, card_w, cards_h),
        ),
    ];

    for (team, team_lbl, team_col, fac_id, deck, cr) in sides {
        let meta = &FACTION_META[(fac_id as usize) % NUM_LAUNCH_FACTIONS];
        let (fac_col, fac_hi, _) = faction_palette(fac_id);

        draw_glass_panel(buf, bw, bh, cr, 232, Some(fac_col));

        // Top 42% = Painted Faction Keyart Plate with crisp bottom scrim + Emblem
        let art_h = ((cr.h as f32) * 0.42).round().clamp(115.0, 235.0) as i32;
        let art_r = Rect::new(cr.x + 1, cr.y + 3, cr.w - 2, art_h);
        blit_plate_cover(buf, bw, bh, art_r, menu_art().plate(PlateId::Faction(fac_id)), 1.0, 0.92, 0.35);
        fill_vgrad_alpha(buf, bw, bh, art_r.x, art_r.y, art_r.w, 48, COL_VOID, 200, 0);
        fill_vgrad_alpha(buf, bw, bh, art_r.x, art_r.y + art_r.h - 90, art_r.w, 90, COL_GLASS, 0, 250);

        // Team tag top-left + Faction Emblem top-right
        draw_ttf(buf, bw, bh, cr.x + 18, cr.y + 14, team_lbl, FontFace::MonoBold, 11.5, team_col, 1.2);
        let emb_box = Rect::new(cr.x + cr.w - 66, cr.y + 12, 52, 52);
        fill_rect_a(buf, bw, bh, emb_box.x, emb_box.y, emb_box.w, emb_box.h, COL_VOID, 185);
        stroke_rect_a(buf, bw, bh, emb_box.x, emb_box.y, emb_box.w, emb_box.h, fac_col, 210);
        blit_emblem(buf, bw, bh, Rect::new(emb_box.x + 6, emb_box.y + 6, 40, 40), menu_art().emblem(fac_id), fac_hi, 245);

        // 3 Faction Switcher Tabs anchored cleanly across bottom of art plate
        let fbtn_gap = 8;
        let fbtn_w = (cr.w - 36 - fbtn_gap * 2) / 3;
        let fbtn_y = art_r.y + art_r.h - 36;
        for fi in 0..NUM_LAUNCH_FACTIONS {
            let fm = &FACTION_META[fi];
            let (fc, _, _) = faction_palette(fi as u8);
            let fr = Rect::new(cr.x + 18 + (fi as i32) * (fbtn_w + fbtn_gap), fbtn_y, fbtn_w, 30);
            let sel = fac_id == fi as u8;
            let hov = fr.contains(ctx.mouse_x, ctx.mouse_y);
            if sel {
                fill_rect_a(buf, bw, bh, fr.x, fr.y, fr.w, fr.h, fc, 255);
                draw_ttf_centered(buf, bw, bh, fr.x + fr.w / 2, fr.y + 7, fm.code, FontFace::GroteskBold, 13.0, COL_INK_INVERT, 1.0);
            } else {
                fill_rect_a(buf, bw, bh, fr.x, fr.y, fr.w, fr.h, COL_VOID, if hov { 230 } else { 195 });
                stroke_rect_a(buf, bw, bh, fr.x, fr.y, fr.w, fr.h, if hov { fc } else { COL_LINE_FRAME }, 220);
                draw_ttf_centered(buf, bw, bh, fr.x + fr.w / 2, fr.y + 7, fm.code, FontFace::GroteskMed, 13.0, if hov { COL_INK_PRIMARY } else { COL_INK_BODY }, 1.0);
            }
            menu.push_hit(fr, MenuAction::SetTeamFaction(team, fi as u8));
        }

        // Body Section below art plate
        let bx = cr.x + 18;
        let bw_in = cr.w - 36;
        let mut by = art_r.y + art_r.h + 14;

        draw_ttf(buf, bw, bh, bx, by, meta.name, FontFace::GroteskBold, 20.0, COL_INK_PRIMARY, 0.8);
        draw_ttf_right(buf, bw, bh, bx + bw_in, by + 5, meta.motto, FontFace::MonoReg, 11.0, fac_col, 0.6);
        by += 26;
        draw_ttf_clipped(buf, bw, bh, bx, by, meta.doctrine, FontFace::MonoReg, 11.5, COL_INK_MUTED, 255, 0.2, Some(Rect::new(bx, by, bw_in, 18)));
        by += 24;

        // Active Battlegroup / Regiment Selector Strip (`<` [DECK NAME] `>`)
        let nav_w = 34;
        let prev_r = Rect::new(bx, by, nav_w, 36);
        let next_r = Rect::new(bx + bw_in - nav_w, by, nav_w, 36);
        let name_r = Rect::new(prev_r.x + nav_w + 6, by, (next_r.x - (prev_r.x + nav_w + 12)).max(80), 36);
        draw_ui_btn(buf, bw, bh, prev_r, "<", BtnStyle::DarkPlate, prev_r.contains(ctx.mouse_x, ctx.mouse_y), false, 15.0);
        draw_ui_btn(buf, bw, bh, next_r, ">", BtnStyle::DarkPlate, next_r.contains(ctx.mouse_x, ctx.mouse_y), false, 15.0);
        fill_rect_a(buf, bw, bh, name_r.x, name_r.y, name_r.w, name_r.h, COL_RECESS, 240);
        stroke_rect_a(buf, bw, bh, name_r.x, name_r.y, name_r.w, name_r.h, fac_col, 220);
        draw_ttf_centered(buf, bw, bh, name_r.x + name_r.w / 2, name_r.y + 9, clip_name(&deck.name, 28), FontFace::GroteskBold, 15.0, COL_INK_PRIMARY, 0.8);
        menu.push_hit(prev_r, MenuAction::CycleTeamArmy(team, -1));
        menu.push_hit(next_r, MenuAction::CycleTeamArmy(team, 1));
        menu.push_hit(name_r, MenuAction::OpenRegimentPicker(team));
        by += 48;

        // Citizen Sleeper Boxed Stat Badges (AP / CARDS / UNITS / VALID)
        let mut sx = bx;
        let ap_s = format!("{}/{}", deck.used_ap(), MAX_DECK_AP);
        let valid = deck.validate().is_ok();
        sx = draw_stat_badge(buf, bw, bh, sx, by, "AP", &ap_s, if valid { fac_col } else { COL_SIGNAL }, false) + 8;
        sx = draw_stat_badge(buf, bw, bh, sx, by, "CARDS", &format!("{}", deck.cards.len()), COL_LINE_HOVER, false) + 8;
        sx = draw_stat_badge(buf, bw, bh, sx, by, "UNITS", &format!("{}", deck.total_units()), COL_LINE_HOVER, false) + 8;
        if sx + 96 <= bx + bw_in {
            draw_stat_badge(
                buf,
                bw,
                bh,
                sx,
                by,
                "",
                if valid { "READY" } else { "NO CMD" },
                if valid { COL_SEM_READY } else { COL_SIGNAL },
                true,
            );
        }
        by += 36;

        // WARNO Signature Units & Platoon Breakdown filling the card body cleanly
        let btn_y = cr.y + cr.h - 48;
        let avail_h = btn_y - by - 14;
        if avail_h >= 120 {
            fill_rect_a(buf, bw, bh, bx, by, bw_in, 1, COL_LINE_HAIR, 210);
            by += 12;

            // Left half: 3 Live Baked Isometric Signature Units | Right half: Platoon Order of Battle
            let left_w = ((bw_in as f32) * 0.52).round() as i32;
            let right_x = bx + left_w + 18;
            let right_w = bx + bw_in - right_x;

            draw_ttf(buf, bw, bh, bx, by, "SIGNATURE UNITS", FontFace::MonoBold, 11.0, fac_col, 1.0);
            draw_ttf(buf, bw, bh, right_x, by, "PLATOON ORDER OF BATTLE", FontFace::MonoBold, 11.0, COL_INK_MUTED, 1.0);
            by += 20;

            let mut sigs: Vec<(u8, i32)> = Vec::new();
            for c in &deck.cards {
                let ut = c.unit_type;
                if (ut as usize) < UNIT_DEFS.len() && !sigs.iter().any(|&(u, _)| u == ut) {
                    sigs.push((ut, UNIT_DEFS[ut as usize].cost));
                }
            }
            sigs.sort_by(|a, b| b.1.cmp(&a.1));

            let sg_gap = 8;
            let sg_w = (left_w - sg_gap * 2) / 3;
            let sg_h = (avail_h - 36).clamp(88, 128);
            for (si, &(ut, cost)) in sigs.iter().take(3).enumerate() {
                let sr = Rect::new(bx + (si as i32) * (sg_w + sg_gap), by, sg_w, sg_h);
                fill_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, COL_RECESS, 238);
                stroke_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, COL_LINE_FRAME, 200);
                blit_unit_in_box(
                    buf,
                    bw,
                    bh,
                    ctx.atlas,
                    team,
                    ut,
                    40,
                    0,
                    Rect::new(sr.x + 4, sr.y + 18, sr.w - 8, sr.h - 38),
                    1.55,
                );
                draw_ttf_right(buf, bw, bh, sr.x + sr.w - 6, sr.y + 5, &format!("{cost}"), FontFace::MonoBold, 11.0, COL_SEM_REQ, 0.0);
                draw_ttf_centered(buf, bw, bh, sr.x + sr.w / 2, sr.y + sr.h - 18, UNIT_DEFS[ut as usize].code, FontFace::MonoBold, 11.5, COL_INK_PRIMARY, 0.2);
            }

            let mut py = by;
            for p in 0..MAX_PLATOONS {
                if py + 20 > btn_y - 12 {
                    break;
                }
                let cnt = deck.cards.iter().filter(|c| c.platoon as usize == p).count();
                if cnt == 0 {
                    continue;
                }
                let key = if p == 9 { 0 } else { p + 1 };
                let pname = clip_name(&deck.platoons[p].name, 19);
                draw_ttf(buf, bw, bh, right_x, py, &format!("[{key}] {pname}"), FontFace::MonoReg, 11.5, COL_INK_BODY, 0.1);
                draw_ttf_right(buf, bw, bh, right_x + right_w, py, &format!("{cnt}C"), FontFace::MonoBold, 11.5, fac_col, 0.2);
                py += 20;
            }
        }

        // Bottom Card Actions: [BROWSE 54 REGIMENTS]  [EDIT IN ARMORY]
        let half_w = (bw_in - 10) / 2;
        let br_r = Rect::new(bx, btn_y, half_w, 34);
        let ed_r = Rect::new(bx + half_w + 10, btn_y, bw_in - half_w - 10, 34);
        draw_ui_btn(buf, bw, bh, br_r, "BROWSE REGIMENTS", BtnStyle::DarkPlate, br_r.contains(ctx.mouse_x, ctx.mouse_y), false, 12.5);
        draw_ui_btn(buf, bw, bh, ed_r, "EDIT IN ARMORY", BtnStyle::DarkPlate, ed_r.contains(ctx.mouse_x, ctx.mouse_y), false, 12.5);
        menu.push_hit(br_r, MenuAction::OpenRegimentPicker(team));
        menu.push_hit(ed_r, MenuAction::OpenArmory(team));
    }
}

fn draw_skirmish_ai_step(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    stage: Rect,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    // Exact Wasteland 3 Select Difficulty composition:
    // Left 62% = 4 tall vertical AI Commander portraits (monochrome -> full color + tier glow!)
    // Right 36% = Tactical Dossier + `>` modifier callouts
    let dossier_w = ((stage.w as f32) * 0.36).round().clamp(300.0, 480.0) as i32;
    let cards_area_w = stage.w - dossier_w - 24;
    let gap = 12;
    let card_w = (cards_area_w - gap * 3) / 4;
    let card_h = stage.h.min(620);
    let card_y = stage.y + (stage.h - card_h) / 2;

    let tier_meta: [(&str, &str, u32, &str, [&str; 4]); 4] = [
        (
            "AUXILIARY NODE",
            "2 CMD / 3.0S",
            COL_SEM_READY,
            "Methodical linear frontline commander built for learning Neon Order's 7 combat laws, deployment belts, and combined-arms counters without relentless micro pressure.",
            [
                "Honest Fog of War — zero maphack",
                "Zero requisition or income cheats",
                "Steady frontline pressure, minimal flanking",
                "Ideal for testing custom 50-AP battlegroups",
            ],
        ),
        (
            "TACTICAL DISPATCHER",
            "3 CMD / 2.0S",
            COL_AEGIS,
            "Balanced combined-arms adversary deploying coordinated infantry, recon, and armor platoons with active flank probes and responsive zone reinforcement.",
            [
                "Honest Fog of War — zero maphack",
                "Zero requisition or income cheats",
                "Coordinated squad thrusts & sector contests",
                "Active recon screening & APC troop shuttles",
            ],
        ),
        (
            "WARGAME STRATEGIST",
            "4 CMD / 1.4S",
            COL_FERRUM,
            "Aggressive operational commander leveraging smoke screens, SEAD radar suppression, indirect counter-battery, and mid-match doctrine pivots.",
            [
                "Honest Fog of War — zero maphack",
                "Tactical smoke pushes & artillery barrages",
                "Active SEAD/Radar duels & deep flank raids",
                "Adapts mid-battle to your unit composition",
            ],
        ),
        (
            "APEX SOVEREIGN",
            "6 CMD / 1.0S",
            COL_SIGNAL,
            "Unforgiving rogue strategic intelligence executing full Art-of-War terrain doctrines, multi-axis breakthroughs, stealth ambushes, and ruthless CV hunting.",
            [
                "Honest Fog of War — zero maphack",
                "Full 10-doctrine terrain-aware deployment",
                "Relentless combined-arms micro & dispersion",
                "Ruthlessly hunts exposed Command Vehicles",
            ],
        ),
    ];

    for di in 0..NUM_AI_DIFFS {
        let active = ctx.selected_ai_diff == di as u8;
        let base_r = Rect::new(stage.x + (di as i32) * (card_w + gap), card_y, card_w, card_h);
        let hov = base_r.contains(ctx.mouse_x, ctx.mouse_y);
        let r = if active {
            Rect::new(base_r.x - 2, base_r.y - 6, base_r.w + 4, base_r.h + 12)
        } else {
            base_r
        };

        let (_, _, tier_col, _, _) = tier_meta[di];
        let sat = if active { 1.0 } else if hov { 0.45 } else { 0.05 };
        let bri = if active { 1.0 } else if hov { 0.72 } else { 0.46 };
        blit_plate_cover(buf, bw, bh, r, menu_art().plate(PlateId::Diff(di)), sat, bri, 0.22);

        fill_vgrad_alpha(buf, bw, bh, r.x, r.y + r.h - 120, r.w, 120, COL_VOID, 0, 238);
        if active {
            draw_glow_rect(buf, bw, bh, r, tier_col, tier_col);
        } else {
            stroke_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, if hov { COL_LINE_HOVER } else { COL_LINE_FRAME }, 215);
        }

        draw_ttf_shadow(
            buf,
            bw,
            bh,
            r.x + 12,
            r.y + r.h - 54,
            AI_DIFF_NAMES[di],
            FontFace::GroteskBold,
            20.0,
            if active { COL_INK_PRIMARY } else { COL_INK_BODY },
            1.2,
        );
        draw_ttf(
            buf,
            bw,
            bh,
            r.x + 12,
            r.y + r.h - 26,
            tier_meta[di].1,
            FontFace::MonoReg,
            10.5,
            if active { tier_col } else { COL_INK_MUTED },
            0.6,
        );
        menu.push_hit(r, MenuAction::SetAiDiff(di as u8));
    }

    // Right-Side Difficulty Dossier
    let sel = (ctx.selected_ai_diff as usize) % NUM_AI_DIFFS;
    let (codename, apm, tier_col, desc, bullets) = tier_meta[sel];
    let dr = Rect::new(stage.x + stage.w - dossier_w, card_y, dossier_w, card_h);
    draw_glass_panel(buf, bw, bh, dr, 234, Some(tier_col));

    let dx = dr.x + 26;
    let dw = dr.w - 52;
    draw_ttf(buf, bw, bh, dx, dr.y + 22, codename, FontFace::MonoBold, 11.5, tier_col, 1.8);
    draw_ttf(buf, bw, bh, dx, dr.y + 42, AI_DIFF_NAMES[sel], FontFace::GroteskBold, 32.0, COL_INK_PRIMARY, 1.2);
    draw_stat_badge(buf, bw, bh, dx + dw - 118, dr.y + 48, "", apm, tier_col, false);
    fill_rect_a(buf, bw, bh, dx, dr.y + 88, dw, 1, COL_LINE_FRAME, 220);

    let mut y = draw_ttf_wrapped(buf, bw, bh, dx, dr.y + 106, dw, 20, desc, FontFace::MonoReg, 13.0, COL_INK_BODY, 6);
    y += 18;
    for b in &bullets {
        draw_ttf(buf, bw, bh, dx, y, ">", FontFace::MonoBold, 13.0, tier_col, 0.0);
        y = draw_ttf_wrapped(buf, bw, bh, dx + 18, y, dw - 18, 19, b, FontFace::MonoReg, 12.5, COL_INK_PRIMARY, 2) + 8;
    }

    // Match Mode selector box at bottom of dossier
    let my = dr.y + dr.h - 92;
    fill_rect_a(buf, bw, bh, dx, my - 14, dw, 1, COL_LINE_HAIR, 220);
    draw_ttf(buf, bw, bh, dx, my - 4, "COMMAND MODE", FontFace::MonoReg, 10.5, COL_INK_MUTED, 1.2);
    let mw = (dw - 10) / 2;
    let b_hum = Rect::new(dx, my + 16, mw, 36);
    let b_ai = Rect::new(dx + mw + 10, my + 16, dw - mw - 10, 36);
    draw_ui_btn(buf, bw, bh, b_hum, "HUMAN VS AI", BtnStyle::DarkPlate, b_hum.contains(ctx.mouse_x, ctx.mouse_y), !ctx.launch_ai_vs_ai, 12.5);
    draw_ui_btn(buf, bw, bh, b_ai, "AI VS AI", BtnStyle::DarkPlate, b_ai.contains(ctx.mouse_x, ctx.mouse_y), ctx.launch_ai_vs_ai, 12.5);
    menu.push_hit(b_hum, MenuAction::SetMatchAiVsAi(false));
    menu.push_hit(b_ai, MenuAction::SetMatchAiVsAi(true));
}

// ============================================================================
// C2 — WARNO 3-COLUMN REGIMENT / DIVISION SELECTOR (54 Official + Custom!)
// ============================================================================

fn collect_filtered_regiments(menu: &MenuUiState, armory: &ArmoryUiState) -> Vec<(u8, usize, bool)> {
    let mut list = Vec::new();
    for fi in 0..NUM_LAUNCH_FACTIONS {
        if menu.reg_filter_faction >= 0 && menu.reg_filter_faction as usize != fi {
            continue;
        }
        let fac_list = armory.armies_for_faction(fi as u8);
        for (rel_idx, _global_idx) in fac_list.iter().enumerate() {
            let is_official = rel_idx < OFFICIAL_REGIMENTS_PER_FACTION;
            if menu.reg_filter_source == 1 && !is_official {
                continue;
            }
            if menu.reg_filter_source == 2 && is_official {
                continue;
            }
            list.push((fi as u8, rel_idx, is_official));
        }
    }
    list
}

fn draw_regiment_picker(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    let w = bw as i32;
    let h = bh as i32;
    draw_studio_backdrop(buf, bw, bh, PlateId::BackdropLore, 224, menu.anim_time, false);

    let pad_x = ((w as f32) * 0.035).round().clamp(18.0, 64.0) as i32;
    let hdr_h = 66;
    let foot_h = 66;

    // Header
    fill_rect_a(buf, bw, bh, 0, 0, w, hdr_h, COL_GLASS, 236);
    fill_rect_a(buf, bw, bh, 0, hdr_h - 1, w, 1, COL_LINE_FRAME, 200);
    let side_lbl = if menu.reg_team == 0 { "ASSIGN BLUE FORCE REGIMENT" } else { "ASSIGN RED FORCE REGIMENT" };
    draw_ttf(buf, bw, bh, pad_x, 10, side_lbl, FontFace::MonoBold, 11.0, if menu.reg_team == 0 { COL_SEM_ALLY } else { COL_SEM_HOSTILE }, 1.6);
    draw_ttf(buf, bw, bh, pad_x, 26, "SELECT BATTLEGROUP", FontFace::GroteskBold, 26.0, COL_INK_PRIMARY, 1.2);

    let filtered = collect_filtered_regiments(menu, ctx.armory);
    // Ensure selected item exists in filtered list if non-empty
    if !filtered.is_empty() && !filtered.iter().any(|&(f, i, _)| f == menu.reg_selected_fac && i == menu.reg_selected_idx) {
        menu.reg_selected_fac = filtered[0].0;
        menu.reg_selected_idx = filtered[0].1;
    }

    let body_y = hdr_h + 16;
    let body_h = h - hdr_h - foot_h - 32;
    let left_w = if w >= 1200 { 220 } else { 176 };
    let right_w = ((w as f32) * 0.34).round().clamp(300.0, 440.0) as i32;
    let mid_x = pad_x + left_w + 14;
    let mid_w = (w - pad_x * 2 - left_w - right_w - 28).max(260);

    // 1. LEFT COLUMN — FILTERS (WARNO Division Terminal style)
    let left_r = Rect::new(pad_x, body_y, left_w, body_h);
    draw_glass_panel(buf, bw, bh, left_r, 225, None);
    let mut ly = left_r.y + 16;
    draw_ttf(buf, bw, bh, left_r.x + 14, ly, "FILTERS", FontFace::GroteskBold, 15.0, COL_INK_PRIMARY, 1.4);
    ly += 28;
    fill_rect_a(buf, bw, bh, left_r.x + 14, ly, left_w - 28, 1, COL_LINE_HAIR, 220);
    ly += 14;
    draw_ttf(buf, bw, bh, left_r.x + 14, ly, "FACTION", FontFace::MonoReg, 10.5, COL_INK_MUTED, 1.2);
    ly += 20;

    let fac_filters = [
        (-1i8, "ALL FACTIONS", COL_FOCUS_CORE),
        (0, "AEGIS // PAX-0", COL_AEGIS),
        (1, "FERRUM-9", COL_FERRUM),
        (2, "CHIMERA", COL_CHIMERA),
    ];
    for &(fid, lbl, col) in &fac_filters {
        let fr = Rect::new(left_r.x + 12, ly, left_w - 24, 30);
        let active = menu.reg_filter_faction == fid;
        let hov = fr.contains(ctx.mouse_x, ctx.mouse_y);
        fill_rect_a(buf, bw, bh, fr.x, fr.y, fr.w, fr.h, if active { COL_ELEV } else { COL_RECESS }, if active || hov { 235 } else { 185 });
        if active {
            fill_rect_a(buf, bw, bh, fr.x, fr.y, 3, fr.h, col, 255);
            stroke_rect_a(buf, bw, bh, fr.x, fr.y, fr.w, fr.h, col, 220);
        } else {
            stroke_rect_a(buf, bw, bh, fr.x, fr.y, fr.w, fr.h, COL_LINE_HAIR, 180);
        }
        draw_ttf(buf, bw, bh, fr.x + 10, fr.y + 8, lbl, FontFace::MonoBold, 11.5, if active { COL_INK_PRIMARY } else { COL_INK_BODY }, 0.4);
        menu.push_hit(fr, MenuAction::RegFilterFaction(fid));
        ly += 36;
    }

    ly += 10;
    draw_ttf(buf, bw, bh, left_r.x + 14, ly, "SOURCE", FontFace::MonoReg, 10.5, COL_INK_MUTED, 1.2);
    ly += 20;
    for (src_id, lbl) in [(0u8, "ALL BATTLEGROUPS"), (1, "OFFICIAL (54)"), (2, "CUSTOM SAVES")] {
        let sr = Rect::new(left_r.x + 12, ly, left_w - 24, 28);
        let active = menu.reg_filter_source == src_id;
        let hov = sr.contains(ctx.mouse_x, ctx.mouse_y);
        fill_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, if active { COL_ELEV } else { COL_RECESS }, if active || hov { 235 } else { 185 });
        stroke_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, if active { COL_FOCUS_CORE } else { COL_LINE_HAIR }, 200);
        draw_ttf(buf, bw, bh, sr.x + 10, sr.y + 7, lbl, FontFace::MonoReg, 11.0, if active { COL_INK_PRIMARY } else { COL_INK_MUTED }, 0.5);
        menu.push_hit(sr, MenuAction::RegFilterSource(src_id));
        ly += 34;
    }

    // Create New Custom Army button at bottom of Filters
    let new_r = Rect::new(left_r.x + 12, left_r.y + left_r.h - 46, left_w - 24, 34);
    draw_ui_btn(buf, bw, bh, new_r, "+ NEW ARMY", BtnStyle::DarkPlate, new_r.contains(ctx.mouse_x, ctx.mouse_y), false, 12.0);
    menu.push_hit(new_r, MenuAction::RegNewCustom);

    // 2. CENTER COLUMN — SCROLLABLE REGIMENT LIST
    let mid_r = Rect::new(mid_x, body_y, mid_w, body_h);
    draw_glass_panel(buf, bw, bh, mid_r, 225, None);

    let tbl_hdr_h = 30;
    fill_rect_a(buf, bw, bh, mid_r.x + 1, mid_r.y + 1, mid_r.w - 2, tbl_hdr_h, COL_RECESS, 240);
    draw_ttf(buf, bw, bh, mid_r.x + 48, mid_r.y + 9, "REGIMENT / BATTLEGROUP", FontFace::MonoReg, 10.5, COL_INK_MUTED, 1.0);
    draw_ttf_right(buf, bw, bh, mid_r.x + mid_r.w - 92, mid_r.y + 9, "AP", FontFace::MonoReg, 10.5, COL_INK_MUTED, 0.8);
    draw_ttf_right(buf, bw, bh, mid_r.x + mid_r.w - 18, mid_r.y + 9, "UNITS", FontFace::MonoReg, 10.5, COL_INK_MUTED, 0.8);

    let row_h = 36;
    let row_gap = 3;
    let vis_rows = ((mid_r.h - tbl_hdr_h - 12) / (row_h + row_gap)).max(1) as usize;
    let max_scroll = filtered.len().saturating_sub(vis_rows);
    if menu.reg_scroll > max_scroll {
        menu.reg_scroll = max_scroll;
    }

    for slot in 0..vis_rows {
        let idx_in_f = menu.reg_scroll + slot;
        if idx_in_f >= filtered.len() {
            break;
        }
        let (fid, aidx, is_off) = filtered[idx_in_f];
        let fac_globals = ctx.armory.armies_for_faction(fid);
        let Some(&gidx) = fac_globals.get(aidx) else { continue };
        let deck = &ctx.armory.saved_armies[gidx];
        let (fc, _, fwash) = faction_palette(fid);
        let sel = menu.reg_selected_fac == fid && menu.reg_selected_idx == aidx;
        let rr = Rect::new(mid_r.x + 8, mid_r.y + tbl_hdr_h + 6 + (slot as i32) * (row_h + row_gap), mid_r.w - 22, row_h);
        let hov = rr.contains(ctx.mouse_x, ctx.mouse_y);

        let bg = if sel { fwash } else if hov { COL_ELEV } else if slot % 2 == 0 { COL_GLASS } else { COL_RECESS };
        fill_rect_a(buf, bw, bh, rr.x, rr.y, rr.w, rr.h, bg, 235);
        fill_rect_a(buf, bw, bh, rr.x, rr.y, 3, rr.h, fc, if sel { 255 } else { 145 });
        if sel {
            draw_glow_rect(buf, bw, bh, rr, fc, fc);
        } else {
            stroke_rect_a(buf, bw, bh, rr.x, rr.y, rr.w, rr.h, COL_LINE_HAIR, 170);
        }

        blit_emblem(buf, bw, bh, Rect::new(rr.x + 10, rr.y + 6, 24, 24), menu_art().emblem(fid), fc, 235);
        let max_ch = ((rr.w - 175) / 8).max(16) as usize;
        draw_ttf(buf, bw, bh, rr.x + 42, rr.y + 10, clip_name(&deck.name, max_ch), FontFace::GroteskBold, 14.0, if sel { COL_INK_PRIMARY } else { COL_INK_BODY }, 0.5);
        if !is_off {
            draw_ttf_right(buf, bw, bh, rr.x + rr.w - 122, rr.y + 12, "CUSTOM", FontFace::MonoBold, 10.0, COL_SEM_REQ, 0.8);
        }
        draw_ttf_right(buf, bw, bh, rr.x + rr.w - 74, rr.y + 11, &format!("{}/50", deck.used_ap()), FontFace::MonoBold, 11.5, if sel { COL_INK_PRIMARY } else { COL_INK_MUTED }, 0.3);
        draw_ttf_right(buf, bw, bh, rr.x + rr.w - 12, rr.y + 11, &format!("{}U", deck.total_units()), FontFace::MonoReg, 11.5, COL_INK_MUTED, 0.3);

        menu.push_hit(rr, MenuAction::RegSelectEntry(fid, aidx));
    }

    // Scroll indicator bar on right edge of list
    if filtered.len() > vis_rows {
        let sb_x = mid_r.x + mid_r.w - 8;
        let sb_y = mid_r.y + tbl_hdr_h + 6;
        let sb_h = mid_r.h - tbl_hdr_h - 14;
        fill_rect_a(buf, bw, bh, sb_x, sb_y, 4, sb_h, COL_LINE_HAIR, 200);
        let th_h = ((sb_h * vis_rows as i32) / filtered.len() as i32).max(24);
        let th_y = sb_y + ((sb_h - th_h) * menu.reg_scroll as i32) / max_scroll.max(1) as i32;
        fill_rect_a(buf, bw, bh, sb_x, th_y, 4, th_h, COL_FOCUS_CORE, 240);
    }

    // 3. RIGHT COLUMN — REGIMENT DOSSIER + 3 LIVE SIGNATURE UNITS (WARNO style!)
    let right_r = Rect::new(mid_r.x + mid_r.w + 14, body_y, right_w, body_h);
    let sel_fac = (menu.reg_selected_fac as usize) % NUM_LAUNCH_FACTIONS;
    let sel_globals = ctx.armory.armies_for_faction(sel_fac as u8);
    let sel_deck_opt = sel_globals
        .get(menu.reg_selected_idx)
        .and_then(|&gi| ctx.armory.saved_armies.get(gi));
    let (fac_col, fac_hi, _) = faction_palette(sel_fac as u8);
    draw_glass_panel(buf, bw, bh, right_r, 232, Some(fac_col));

    if let Some(deck) = sel_deck_opt {
        let meta = &FACTION_META[sel_fac];
        let rx = right_r.x + 20;
        let rw = right_r.w - 40;
        let mut ry = right_r.y + 18;

        // Emblem + Regiment Name
        blit_emblem(buf, bw, bh, Rect::new(rx, ry, 44, 44), menu_art().emblem(sel_fac as u8), fac_hi, 245);
        draw_ttf(buf, bw, bh, rx + 56, ry + 2, meta.name, FontFace::MonoBold, 11.0, fac_col, 1.0);
        draw_ttf_clipped(buf, bw, bh, rx + 56, ry + 18, &deck.name, FontFace::GroteskBold, 18.0, COL_INK_PRIMARY, 255, 0.5, Some(Rect::new(rx + 56, ry + 14, rw - 56, 28)));
        ry += 56;
        fill_rect_a(buf, bw, bh, rx, ry, rw, 1, COL_LINE_FRAME, 200);
        ry += 12;

        // Gameplay summary
        draw_ttf(buf, bw, bh, rx, ry, "DOCTRINE", FontFace::MonoReg, 10.5, COL_INK_MUTED, 1.4);
        ry += 16;
        ry = draw_ttf_wrapped(buf, bw, bh, rx, ry, rw, 17, meta.doctrine, FontFace::MonoReg, 12.0, COL_INK_BODY, 3) + 12;

        // 3 SIGNATURE UNITS (pick top 3 most expensive unique units in this deck!)
        draw_ttf(buf, bw, bh, rx, ry, "SIGNATURE UNITS", FontFace::MonoReg, 10.5, fac_col, 1.4);
        ry += 18;
        let mut sig_units: Vec<(u8, i32)> = Vec::new();
        for c in &deck.cards {
            let ut = c.unit_type;
            if (ut as usize) < UNIT_DEFS.len() && !sig_units.iter().any(|&(u, _)| u == ut) {
                sig_units.push((ut, UNIT_DEFS[ut as usize].cost));
            }
        }
        sig_units.sort_by(|a, b| b.1.cmp(&a.1));

        let sig_gap = 8;
        let sig_w = (rw - sig_gap * 2) / 3;
        let sig_h = 92;
        for (si, &(ut, cost)) in sig_units.iter().take(3).enumerate() {
            let sr = Rect::new(rx + (si as i32) * (sig_w + sig_gap), ry, sig_w, sig_h);
            fill_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, COL_RECESS, 240);
            stroke_rect_a(buf, bw, bh, sr.x, sr.y, sr.w, sr.h, COL_LINE_FRAME, 210);
            blit_unit_in_box(buf, bw, bh, ctx.atlas, menu.reg_team, ut, 40, 0, Rect::new(sr.x + 2, sr.y + 14, sr.w - 4, sr.h - 34), 1.55);
            draw_ttf_right(buf, bw, bh, sr.x + sr.w - 5, sr.y + 4, &format!("{cost}"), FontFace::MonoBold, 10.0, COL_SEM_REQ, 0.0);
            let ucode = UNIT_DEFS[ut as usize].code;
            draw_ttf_centered(buf, bw, bh, sr.x + sr.w / 2, sr.y + sr.h - 17, ucode, FontFace::MonoBold, 10.5, COL_INK_PRIMARY, 0.3);
        }
        ry += sig_h + 16;

        // Compact Platoon Order of Battle summary
        draw_ttf(buf, bw, bh, rx, ry, "PLATOON ORDER OF BATTLE", FontFace::MonoReg, 10.5, COL_INK_MUTED, 1.4);
        ry += 18;
        for p in 0..7usize {
            if ry + 18 > right_r.y + right_r.h - 16 {
                break;
            }
            let c_cnt = deck.cards.iter().filter(|c| c.platoon as usize == p).count();
            if c_cnt == 0 {
                continue;
            }
            let pname = clip_name(&deck.platoons[p].name, 20);
            draw_ttf(buf, bw, bh, rx, ry, &format!("[{}] {}", p + 1, pname), FontFace::MonoReg, 11.5, COL_INK_BODY, 0.2);
            draw_ttf_right(buf, bw, bh, rx + rw, ry, &format!("{c_cnt} CARDS"), FontFace::MonoBold, 11.0, fac_col, 0.3);
            ry += 19;
        }
    }

    // Bottom Action Bar
    let fy = h - foot_h;
    fill_rect_a(buf, bw, bh, 0, fy, w, foot_h, COL_GLASS, 240);
    fill_rect_a(buf, bw, bh, 0, fy, w, 1, COL_LINE_FRAME, 220);

    let sel_r = Rect::new(w - pad_x - 210, fy + 14, 210, 38);
    let edit_r = Rect::new(sel_r.x - 180, fy + 14, 168, 38);
    let back_r = Rect::new(pad_x, fy + 14, 128, 38);
    draw_ui_btn(buf, bw, bh, back_r, "BACK [ESC]", BtnStyle::DarkPlate, back_r.contains(ctx.mouse_x, ctx.mouse_y), false, 13.0);
    draw_ui_btn(buf, bw, bh, edit_r, "EDIT IN ARMORY", BtnStyle::DarkPlate, edit_r.contains(ctx.mouse_x, ctx.mouse_y), false, 13.0);
    draw_ui_btn(buf, bw, bh, sel_r, "SELECT REGIMENT", BtnStyle::SolidAccent(fac_col), sel_r.contains(ctx.mouse_x, ctx.mouse_y), false, 14.0);
    menu.push_hit(back_r, MenuAction::GoBack);
    menu.push_hit(edit_r, MenuAction::RegEditInArmory);
    menu.push_hit(sel_r, MenuAction::RegConfirm);
}

// ============================================================================
// A2 — CITIZEN SLEEPER FROSTED BLURRED PAUSE OVERLAY (`ESC`)
// ============================================================================

fn draw_pause_screen(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    let w = bw as i32;
    let h = bh as i32;

    // 1. Real 2-pass separable frosted blur over the live battlefield frame!
    blur_framebuffer_frosted(buf, bw, bh, 172);
    // 2. Citizen Sleeper 4 corner registration triangles
    draw_corner_ticks(buf, bw, bh, 16, 10, COL_INK_BODY, 185);

    // 3. Centered minimal vertical stack
    let btn_w = 276;
    let btn_h = 42;
    let gap = 10;
    let btns: [(&str, BtnStyle, MenuAction); 6] = [
        ("RESUME", BtnStyle::SolidAccent(COL_SIGNAL), MenuAction::ResumeGame),
        ("OPTIONS", BtnStyle::SolidLight, MenuAction::GoScreen(MenuScreen::Options)),
        ("FIELD MANUAL", BtnStyle::SolidLight, MenuAction::GoScreen(MenuScreen::FieldManual)),
        ("SAVE REPLAY", BtnStyle::SolidLight, MenuAction::SaveReplay),
        ("RESTART MATCH", BtnStyle::DarkPlate, MenuAction::RestartMatch),
        ("QUIT TO MENU", BtnStyle::DarkPlate, MenuAction::QuitToTitle),
    ];
    let stack_h = (btns.len() as i32) * btn_h + ((btns.len() - 1) as i32) * gap;
    let y0 = (h - stack_h) / 2 + 8;
    let x0 = (w - btn_w) / 2;

    // Wide-tracked crimson PAUSED header (exact Citizen Sleeper signature!)
    draw_ttf_centered(buf, bw, bh, w / 2, y0 - 44, "PAUSED", FontFace::GroteskBold, 18.0, COL_SIGNAL, 5.0);

    for (i, &(label, style, action)) in btns.iter().enumerate() {
        let r = Rect::new(x0, y0 + (i as i32) * (btn_h + gap), btn_w, btn_h);
        let hov = r.contains(ctx.mouse_x, ctx.mouse_y);
        draw_ui_btn(buf, bw, bh, r, label, style, hov, false, 15.0);
        menu.push_hit(r, action);
    }

    let match_s = (ctx.sim.tick / (TICK_RATE as i32)).max(0);
    let mcode = MAPS[(ctx.sim.map_id as usize) % NUM_MAPS].code;
    let footer = format!("{}  //  {:02}:{:02}  //  PRESS ESC TO RESUME", mcode, match_s / 60, match_s % 60);
    draw_ttf_centered(buf, bw, bh, w / 2, y0 + stack_h + 26, &footer, FontFace::MonoReg, 11.5, COL_SIGNAL, 1.4);
}

// ============================================================================
// A3 — WASTELAND 3 FULL-BLEED VICTORY / DEFEAT EPILOGUE
// ============================================================================

fn draw_endgame_screen(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    let w = bw as i32;
    let h = bh as i32;
    let s = ctx.sim;
    let blue_won = s.winner == 0;
    let win_idx = if blue_won { 0usize } else { 1usize };
    let win_fac_id = s.team_faction_id(win_idx as u8);
    let win_meta = &FACTION_META[(win_fac_id as usize) % NUM_LAUNCH_FACTIONS];
    let accent = if blue_won { faction_palette(win_fac_id).0 } else { COL_SIGNAL };

    // 1. Full-bleed atmospheric epilogue art (`end_victory` or `end_defeat`)
    let plate = menu_art().plate(if blue_won { PlateId::EndVictory } else { PlateId::EndDefeat });
    blit_plate_cover(buf, bw, bh, Rect::new(0, 0, w, h), plate, 1.0, 0.90, 0.50);

    // Top-left dark atmospheric readability scrim + bottom vignette
    fill_hgrad_alpha(buf, bw, bh, 0, 0, (w as f32 * 0.62) as i32, h, COL_VOID, 232, 0);
    fill_vgrad_alpha(buf, bw, bh, 0, (h as f32 * 0.68) as i32, w, h - (h as f32 * 0.68) as i32, COL_VOID, 0, 225);
    if ctx.settings.rain_fx {
        draw_menu_rain(buf, bw, bh, menu.anim_time, 55);
    }
    draw_corner_ticks(buf, bw, bh, 16, 10, COL_INK_MUTED, 180);

    // 2. Upper-left Wasteland 3 epilogue narrative block
    let pad_x = ((w as f32) * 0.065).round().clamp(32.0, 110.0) as i32;
    let pad_y = ((h as f32) * 0.085).round().clamp(28.0, 86.0) as i32;
    let col_w = ((w as f32) * 0.44).round().clamp(360.0, 560.0) as i32;

    let title = if blue_won { "VICTORY" } else { "DEFEAT" };
    draw_ttf_shadow(buf, bw, bh, pad_x, pad_y, title, FontFace::GroteskBold, 58.0, if blue_won { COL_INK_PRIMARY } else { COL_SIGNAL }, 2.4);
    fill_rect_a(buf, bw, bh, pad_x + 2, pad_y + 68, 72, 3, accent, 255);

    let reason = if s.score[win_idx] >= CONQUEST_WIN_VP {
        format!("{} // CONQUEST SCORE LIMIT REACHED", win_meta.name)
    } else {
        format!("{} // ALL HOSTILE COMMAND UNITS ELIMINATED", win_meta.name)
    };
    draw_ttf(buf, bw, bh, pad_x, pad_y + 82, &reason, FontFace::MonoBold, 12.0, accent, 1.0);

    let epilogue = if blue_won {
        "Sector relays locked under friendly command. Hostile autonomous battlegroups have broken across the corridor — the grid falls silent under your mandate."
    } else {
        "Command links severed across the theater. Remaining squads are cut off in the rain as opposing rogue-AI divisions sweep uncontested through the sprawl."
    };
    let mut y = draw_ttf_wrapped(buf, bw, bh, pad_x, pad_y + 112, col_w, 22, epilogue, FontFace::MonoReg, 13.5, COL_INK_BODY, 5);
    y += 22;

    // Conquest Score Bar + Clean 3-Metric Stat Strip
    let card = Rect::new(pad_x, y, col_w, 136);
    draw_glass_panel(buf, bw, bh, card, 215, Some(accent));
    let bx = card.x + 18;
    let bw_in = card.w - 36;
    draw_ttf(buf, bw, bh, bx, card.y + 14, &format!("BLUE  {} / {}", s.score[0], CONQUEST_WIN_VP), FontFace::MonoBold, 12.0, COL_SEM_ALLY, 0.5);
    draw_ttf_right(buf, bw, bh, bx + bw_in, card.y + 14, &format!("RED  {} / {}", s.score[1], CONQUEST_WIN_VP), FontFace::MonoBold, 12.0, COL_SEM_HOSTILE, 0.5);

    let bar_y = card.y + 34;
    let half = (bw_in - 12) / 2;
    fill_rect_a(buf, bw, bh, bx, bar_y, half, 8, COL_RECESS, 255);
    let bf = (((s.score[0].max(0) as i64) * (half as i64)) / (CONQUEST_WIN_VP as i64)).clamp(0, half as i64) as i32;
    fill_rect_a(buf, bw, bh, bx, bar_y, bf, 8, COL_SEM_ALLY, 255);

    let rx = bx + half + 12;
    fill_rect_a(buf, bw, bh, rx, bar_y, half, 8, COL_RECESS, 255);
    let rf = (((s.score[1].max(0) as i64) * (half as i64)) / (CONQUEST_WIN_VP as i64)).clamp(0, half as i64) as i32;
    fill_rect_a(buf, bw, bh, rx + half - rf, bar_y, rf, 8, COL_SEM_HOSTILE, 255);

    let b_secs = s.sec_owner.iter().filter(|&&o| o == 0).count();
    let r_secs = s.sec_owner.iter().filter(|&&o| o == 1).count();
    let tot_s = (s.tick / (TICK_RATE as i32)).max(0);
    let stats = [
        ("SECTORS HELD", format!("{b_secs}  /  {r_secs}"), COL_FOCUS_CORE),
        ("UNITS DESTROYED", format!("{}  /  {}", s.kills[0], s.kills[1]), COL_SEM_REQ),
        ("DURATION", format!("{:02}:{:02}", tot_s / 60, tot_s % 60), COL_SEM_READY),
    ];
    let sw = bw_in / 3;
    for (i, (lbl, val, col)) in stats.iter().enumerate() {
        let cx = bx + (i as i32) * sw + sw / 2;
        if i > 0 {
            fill_rect_a(buf, bw, bh, bx + (i as i32) * sw, card.y + 62, 1, 56, COL_LINE_HAIR, 220);
        }
        draw_ttf_centered(buf, bw, bh, cx, card.y + 66, lbl, FontFace::MonoReg, 10.5, COL_INK_MUTED, 0.8);
        draw_ttf_centered(buf, bw, bh, cx, card.y + 88, val, FontFace::GroteskBold, 20.0, *col, 0.6);
    }

    // 3. Bottom-Right Wasteland 3 Action Plates
    let btn_w = 182;
    let btn_h = 44;
    let gap = 14;
    let by = h - 78;
    let b_menu = Rect::new(w - pad_x - btn_w, by, btn_w, btn_h);
    let b_rematch = Rect::new(b_menu.x - gap - btn_w, by, btn_w, btn_h);
    let b_replay = Rect::new(b_rematch.x - gap - btn_w, by, btn_w, btn_h);

    draw_ui_btn(buf, bw, bh, b_replay, "WATCH REPLAY", BtnStyle::DarkPlate, b_replay.contains(ctx.mouse_x, ctx.mouse_y), false, 13.5);
    draw_ui_btn(buf, bw, bh, b_rematch, "REMATCH", BtnStyle::SolidAccent(accent), b_rematch.contains(ctx.mouse_x, ctx.mouse_y), false, 14.0);
    draw_ui_btn(buf, bw, bh, b_menu, "MAIN MENU", BtnStyle::DarkPlate, b_menu.contains(ctx.mouse_x, ctx.mouse_y), true, 13.5);

    menu.push_hit(b_replay, MenuAction::WatchReplay);
    menu.push_hit(b_rematch, MenuAction::Rematch);
    menu.push_hit(b_menu, MenuAction::QuitToTitle);
}

// ============================================================================
// D1-D4 — WASTELAND 3 UNIFIED TWO-COLUMN OPTIONS SUITE
// ============================================================================

fn draw_options_screen(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    let w = bw as i32;
    let h = bh as i32;
    if menu.return_screen == MenuScreen::Paused || menu.return_screen == MenuScreen::InGame {
        blur_framebuffer_frosted(buf, bw, bh, 198);
        draw_corner_ticks(buf, bw, bh, 14, 9, COL_INK_MUTED, 190);
    } else {
        draw_studio_backdrop(buf, bw, bh, PlateId::BackdropLore, 218, menu.anim_time, false);
    }

    let pad_x = ((w as f32) * 0.055).round().clamp(28.0, 96.0) as i32;
    let pad_y = 44;

    draw_ttf(buf, bw, bh, pad_x, pad_y, "OPTIONS", FontFace::GroteskBold, 34.0, COL_INK_PRIMARY, 1.6);

    // Left Category Column (Wasteland 3 solid chalk active slash bar!)
    let left_w = if w >= 1100 { 220 } else { 172 };
    let nav_y0 = pad_y + 62;
    let tabs = [
        (OptionsTab::Display, "DISPLAY"),
        (OptionsTab::Audio, "AUDIO"),
        (OptionsTab::Gameplay, "GAMEPLAY"),
        (OptionsTab::Controls, "CONTROLS"),
    ];
    for (i, &(tab, lbl)) in tabs.iter().enumerate() {
        let tr = Rect::new(pad_x - 6, nav_y0 + (i as i32) * 44, left_w, 36);
        let active = menu.options_tab == tab;
        let hov = tr.contains(ctx.mouse_x, ctx.mouse_y);
        if active {
            draw_slash_bar(buf, bw, bh, tr, COL_PAPER_INVERT);
            fill_rect_a(buf, bw, bh, tr.x, tr.y, 4, tr.h, COL_FOCUS_CORE, 255);
            draw_ttf(buf, bw, bh, tr.x + 14, tr.y + 8, lbl, FontFace::GroteskBold, 17.0, COL_INK_INVERT, 1.2);
        } else {
            draw_ttf(buf, bw, bh, tr.x + 12, tr.y + 8, lbl, FontFace::GroteskMed, 17.0, if hov { COL_INK_PRIMARY } else { COL_INK_MUTED }, 1.2);
        }
        menu.push_hit(tr, MenuAction::SetOptionsTab(tab));
    }

    // Right Settings Table Area
    let rx = pad_x + left_w + 36;
    let rw = (w - rx - pad_x).max(340);
    let mut ry = nav_y0;

    let draw_opt_row = |buf: &mut [u32], menu: &mut MenuUiState, y: i32, label: &str, value: &str, act: MenuAction| {
        let r = Rect::new(rx, y, rw, 40);
        let hov = r.contains(ctx.mouse_x, ctx.mouse_y);
        fill_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, if hov { COL_ELEV } else { COL_GLASS }, 225);
        if hov {
            draw_glow_rect(buf, bw, bh, r, COL_FOCUS_CORE, COL_FOCUS_GLOW);
        } else {
            fill_rect_a(buf, bw, bh, r.x, r.y + r.h - 1, r.w, 1, COL_LINE_HAIR, 200);
        }
        draw_ttf(buf, bw, bh, r.x + 16, r.y + 12, label, FontFace::MonoReg, 13.0, if hov { COL_INK_PRIMARY } else { COL_INK_BODY }, 0.6);
        let val_w = 230.min(r.w / 2);
        let vr = Rect::new(r.x + r.w - val_w - 10, r.y + 6, val_w, r.h - 12);
        fill_rect_a(buf, bw, bh, vr.x, vr.y, vr.w, vr.h, COL_RECESS, 210);
        stroke_rect_a(buf, bw, bh, vr.x, vr.y, vr.w, vr.h, if hov { COL_FOCUS_CORE } else { COL_LINE_HAIR }, 180);
        draw_ttf_centered(buf, bw, bh, vr.x + vr.w / 2, vr.y + 6, value, FontFace::MonoBold, 12.5, if hov { COL_FOCUS_CORE } else { COL_INK_PRIMARY }, 0.6);
        menu.push_hit(r, act);
    };

    let draw_slider_row = |buf: &mut [u32], menu: &mut MenuUiState, y: i32, label: &str, val_norm: f32, val_txt: &str, kind: SliderKind| {
        let r = Rect::new(rx, y, rw, 44);
        let hov = r.contains(ctx.mouse_x, ctx.mouse_y) || matches!(menu.active_slider, Some((k, _)) if k == kind);
        fill_rect_a(buf, bw, bh, r.x, r.y, r.w, r.h, if hov { COL_ELEV } else { COL_GLASS }, 225);
        if hov {
            draw_glow_rect(buf, bw, bh, r, COL_FOCUS_CORE, COL_FOCUS_GLOW);
        } else {
            fill_rect_a(buf, bw, bh, r.x, r.y + r.h - 1, r.w, 1, COL_LINE_HAIR, 200);
        }
        draw_ttf(buf, bw, bh, r.x + 16, r.y + 14, label, FontFace::MonoReg, 13.0, if hov { COL_INK_PRIMARY } else { COL_INK_BODY }, 0.6);
        let sl_w = 210.min(r.w / 3);
        let sr = Rect::new(r.x + r.w - sl_w - 78, r.y + 12, sl_w, 20);
        draw_slider(buf, bw, bh, sr, val_norm, COL_FOCUS_CORE, hov);
        draw_ttf_right(buf, bw, bh, r.x + r.w - 16, r.y + 14, val_txt, FontFace::MonoBold, 12.5, COL_INK_PRIMARY, 0.4);
        menu.push_hit(r, MenuAction::DragSlider(kind, sr));
    };

    match menu.options_tab {
        OptionsTab::Display => {
            draw_ttf(buf, bw, bh, rx, ry, "VIDEO & RENDER", FontFace::MonoBold, 11.5, COL_FOCUS_CORE, 1.6);
            ry += 24;
            let res_lbl = match ctx.display.preset {
                ResolutionPreset::AutoWindow => format!("AUTO ({} X {})", bw, bh),
                p => p.label().to_string(),
            };
            draw_opt_row(buf, menu, ry, "RESOLUTION PRESET", &res_lbl, MenuAction::CycleResPreset);
            ry += 46;
            let ps_lbl = match ctx.display.pixel_scale {
                PixelScale::Full => "1.0X NATIVE SHARP",
                PixelScale::Medium => "0.75X LARGE UI",
                PixelScale::Retro => "0.5X RETRO 2X",
            };
            draw_opt_row(buf, menu, ry, "PIXEL / UI SCALE", ps_lbl, MenuAction::CyclePixelScale);
            ry += 46;
            let fit_lbl = match ctx.display.fit_mode {
                FitMode::AspectFit => "ASPECT-LOCK",
                FitMode::Integer => "INTEGER PIXELS",
            };
            draw_opt_row(buf, menu, ry, "SCALING FIT MODE", fit_lbl, MenuAction::CycleFitMode);
            ry += 46;
            draw_opt_row(buf, menu, ry, "FULLSCREEN WINDOW [F11]", if ctx.display.fullscreen { "ON" } else { "OFF" }, MenuAction::ToggleFullscreen);
            ry += 60;

            draw_ttf(buf, bw, bh, rx, ry, "ATMOSPHERE & OVERLAYS", FontFace::MonoBold, 11.5, COL_FOCUS_CORE, 1.6);
            ry += 24;
            draw_opt_row(buf, menu, ry, "ACID RAIN WEATHER FX", if ctx.settings.rain_fx { "ON" } else { "OFF" }, MenuAction::ToggleRainFx);
            ry += 46;
            draw_opt_row(buf, menu, ry, "COMMAND ZONE COLOR TINT", if ctx.settings.zone_fill { "ON" } else { "OFF" }, MenuAction::ToggleZoneFill);
        }
        OptionsTab::Audio => {
            draw_ttf(buf, bw, bh, rx, ry, "AUDIO MIXER", FontFace::MonoBold, 11.5, COL_FOCUS_CORE, 1.6);
            ry += 24;
            draw_opt_row(buf, menu, ry, "MASTER AUDIO", if ctx.settings.master_muted { "MUTED" } else { "ACTIVE" }, MenuAction::ToggleMute);
            ry += 46;
            draw_opt_row(buf, menu, ry, "EURORACK SOUNDTRACK [M]", if ctx.settings.music_enabled { "ON" } else { "OFF" }, MenuAction::ToggleMusic);
            ry += 54;

            draw_ttf(buf, bw, bh, rx, ry, "CHANNEL VOLUMES", FontFace::MonoBold, 11.5, COL_FOCUS_CORE, 1.6);
            ry += 24;
            draw_slider_row(buf, menu, ry, "MASTER VOLUME", ctx.settings.master_vol, &format!("{}%", (ctx.settings.master_vol * 100.0).round() as i32), SliderKind::MasterVol);
            ry += 50;
            draw_slider_row(buf, menu, ry, "MUSIC VOLUME", ctx.settings.music_vol, &format!("{}%", (ctx.settings.music_vol * 100.0).round() as i32), SliderKind::MusicVol);
            ry += 50;
            draw_slider_row(buf, menu, ry, "COMBAT SFX VOLUME", ctx.settings.sfx_vol, &format!("{}%", (ctx.settings.sfx_vol * 100.0).round() as i32), SliderKind::SfxVol);
            ry += 50;
            draw_slider_row(buf, menu, ry, "RAIN AMBIENCE VOLUME", ctx.settings.rain_vol, &format!("{}%", (ctx.settings.rain_vol * 100.0).round() as i32), SliderKind::RainVol);
        }
        OptionsTab::Gameplay => {
            draw_ttf(buf, bw, bh, rx, ry, "CAMERA & NAVIGATION", FontFace::MonoBold, 11.5, COL_FOCUS_CORE, 1.6);
            ry += 24;
            draw_opt_row(buf, menu, ry, "SCREEN-EDGE CAMERA PAN", if ctx.settings.edge_pan { "ON" } else { "OFF" }, MenuAction::ToggleEdgePan);
            ry += 46;
            let pan_norm = ((ctx.settings.cam_pan_speed - 0.5) / 1.5).clamp(0.0, 1.0);
            draw_slider_row(buf, menu, ry, "CAMERA PAN SPEED", pan_norm, &format!("{:.1}X", ctx.settings.cam_pan_speed), SliderKind::CamPanSpeed);
            ry += 50;
            let zoom_norm = ((ctx.settings.zoom_speed - 0.5) / 1.5).clamp(0.0, 1.0);
            draw_slider_row(buf, menu, ry, "SCROLL ZOOM SENSITIVITY", zoom_norm, &format!("{:.1}X", ctx.settings.zoom_speed), SliderKind::ZoomSpeed);
            ry += 58;

            draw_ttf(buf, bw, bh, rx, ry, "TACTICAL INTERFACE", FontFace::MonoBold, 11.5, COL_FOCUS_CORE, 1.6);
            ry += 24;
            draw_opt_row(buf, menu, ry, "COMPACT TACTICAL HUD", if ctx.settings.compact_hud { "ON" } else { "OFF" }, MenuAction::ToggleCompactHud);
            ry += 46;
            draw_opt_row(buf, menu, ry, "SHOW DEPLOYMENT BELT GUIDES", if ctx.settings.show_deploy_guides { "ON" } else { "OFF" }, MenuAction::ToggleDeployGuides);
        }
        OptionsTab::Controls => {
            draw_controls_ledger(buf, bw, bh, Rect::new(rx, ry, rw, h - ry - 92));
        }
    }

    // Bottom Anchored Buttons (Wasteland 3: RESTORE DEFAULTS left, SAVE AND CLOSE right)
    let by = h - 72;
    let def_r = Rect::new(pad_x, by, 196, 40);
    let close_r = Rect::new(w - pad_x - 208, by, 208, 40);
    draw_ui_btn(buf, bw, bh, def_r, "RESTORE DEFAULTS", BtnStyle::DarkPlate, def_r.contains(ctx.mouse_x, ctx.mouse_y), false, 12.5);
    draw_ui_btn(buf, bw, bh, close_r, "SAVE AND CLOSE", BtnStyle::DarkPlate, close_r.contains(ctx.mouse_x, ctx.mouse_y), true, 13.5);
    menu.push_hit(def_r, MenuAction::RestoreDefaults);
    menu.push_hit(close_r, MenuAction::GoBack);
}

fn draw_controls_ledger(buf: &mut [u32], bw: usize, bh: usize, area: Rect) {
    let half = (area.w - 24) / 2;
    let groups_l: [(&str, u32, &[(&str, &str)]); 2] = [
        (
            "SELECTION & CONTROL GROUPS",
            COL_FOCUS_CORE,
            &[
                ("LMB / DRAG", "Select unit / box (2x = same type)"),
                ("1 - 9, 0", "Select platoon group (2x = center)"),
                ("CTRL + 1-0", "Assign selection to control group"),
                ("SHIFT + 1-0", "Add selection into control group"),
            ],
        ),
        (
            "MOVEMENT & FORMATIONS",
            COL_SEM_READY,
            &[
                ("RMB / DRAG", "Move / drag oriented formation line"),
                ("T", "Cycle formation (Keep/Line/Wedge/Col)"),
                ("Q / Z / X", "Attack-Move / Reverse / Halt"),
                ("SPACE", "Launch Battle (Deploy) / Pause"),
                ("WASD / WHEEL", "Pan camera / cursor-anchored zoom"),
            ],
        ),
    ];
    let groups_r: [(&str, u32, &[(&str, &str)]); 2] = [
        (
            "TRANSPORTS & GARRISONS",
            COL_SEM_REQ,
            &[
                ("U / Y", "Unload Now / Unload-at-Point or Bldg"),
                ("L / E", "Board Transport / Evacuate Building"),
                ("ALT + RMB", "Force-fire / demolish building"),
            ],
        ),
        (
            "REINFORCEMENTS & TACTICAL ACTIONS",
            COL_SIGNAL,
            &[
                ("F1 - F7", "Switch 7-tab reinforcement deck"),
                ("ALT + 1-8", "Call in unit card from active tab"),
                ("H / R", "Stealth Mode / Toggle Radar AA"),
                ("B / SH+B", "Indirect Artillery HE / Smoke barrage"),
                ("G / SH+G", "Pop Smoke [LMB] / Instant Self-Smoke"),
                ("J / P / N", "Jetpack Leap / Phase Blink / Mole Burrow"),
                ("C / ESC", "Hold 3D LOS Tool / Pause Menu"),
            ],
        ),
    ];

    for (col_i, groups) in [groups_l.as_slice(), groups_r.as_slice()].iter().enumerate() {
        let cx = area.x + (col_i as i32) * (half + 24);
        let mut cy = area.y;
        for &(hdr, col, rows) in *groups {
            draw_ttf(buf, bw, bh, cx, cy, hdr, FontFace::MonoBold, 11.5, col, 1.4);
            cy += 22;
            for &(key, desc) in rows {
                if cy + 28 > area.y + area.h {
                    break;
                }
                let rr = Rect::new(cx, cy, half, 28);
                fill_rect_a(buf, bw, bh, rr.x, rr.y, rr.w, rr.h, COL_GLASS, 210);
                fill_rect_a(buf, bw, bh, rr.x, rr.y + rr.h - 1, rr.w, 1, COL_LINE_HAIR, 180);
                draw_keycap(buf, bw, bh, rr.x + 6, rr.y + 4, key, col);
                draw_ttf_clipped(
                    buf,
                    bw,
                    bh,
                    rr.x + 112,
                    rr.y + 7,
                    desc,
                    FontFace::MonoReg,
                    11.5,
                    COL_INK_BODY,
                    255,
                    0.0,
                    Some(Rect::new(rr.x + 110, rr.y, half - 116, rr.h)),
                );
                cy += 31;
            }
            cy += 14;
        }
    }
}

// ============================================================================
// E1 — INTERACTIVE 7-CHAPTER FIELD MANUAL (Wasteland Archive x Citizen Sleeper)
// ============================================================================

const GUIDE_CHAPTERS: [&str; 7] = [
    "01 // QUICK START & FLOW",
    "02 // CONQUEST & HUNT-THE-CV",
    "03 // 7 WARNO COMBAT LAWS",
    "04 // RECON, STEALTH & URBAN",
    "05 // 15 FIRST-CLASS ACTIONS",
    "06 // ROGUE-AI FACTIONS",
    "07 // THEATERS OF WAR",
];

fn draw_field_manual_screen(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    let w = bw as i32;
    let h = bh as i32;
    if menu.return_screen == MenuScreen::Paused || menu.return_screen == MenuScreen::InGame {
        blur_framebuffer_frosted(buf, bw, bh, 204);
        draw_corner_ticks(buf, bw, bh, 14, 9, COL_INK_MUTED, 190);
    } else {
        draw_studio_backdrop(buf, bw, bh, PlateId::BackdropLore, 224, menu.anim_time, false);
    }

    let pad_x = ((w as f32) * 0.045).round().clamp(24.0, 84.0) as i32;
    let pad_y = 38;

    draw_ttf(buf, bw, bh, pad_x, pad_y - 12, "COMMANDER'S CODEX // FIELD MANUAL", FontFace::MonoReg, 11.0, COL_SIGNAL, 1.8);
    draw_ttf(buf, bw, bh, pad_x, pad_y + 4, "FIELD MANUAL", FontFace::GroteskBold, 32.0, COL_INK_PRIMARY, 1.4);

    let left_w = if w >= 1200 { 276 } else { 224 };
    let body_y = pad_y + 58;
    let body_h = h - body_y - 80;

    // Left Archive Chapter Index (Wasteland 3 Archive style)
    let left_r = Rect::new(pad_x, body_y, left_w, body_h);
    draw_glass_panel(buf, bw, bh, left_r, 222, None);
    for (ci, &title) in GUIDE_CHAPTERS.iter().enumerate() {
        let cr = Rect::new(left_r.x + 10, left_r.y + 12 + (ci as i32) * 44, left_w - 20, 38);
        let active = menu.guide_chapter == ci;
        let hov = cr.contains(ctx.mouse_x, ctx.mouse_y);
        fill_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, if active { COL_ELEV } else if hov { COL_GLASS } else { COL_RECESS }, 230);
        if active {
            draw_glow_rect(buf, bw, bh, cr, COL_FOCUS_CORE, COL_FOCUS_GLOW);
        } else {
            stroke_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, COL_LINE_HAIR, 180);
        }
        draw_ttf_clipped(
            buf,
            bw,
            bh,
            cr.x + 12,
            cr.y + 12,
            title,
            if active { FontFace::MonoBold } else { FontFace::MonoReg },
            11.5,
            if active { COL_INK_PRIMARY } else { COL_INK_BODY },
            255,
            0.4,
            Some(Rect::new(cr.x + 8, cr.y, cr.w - 16, cr.h)),
        );
        menu.push_hit(cr, MenuAction::SetGuideChapter(ci));
    }

    // Right Citizen Sleeper 3-Column / Structured Briefing Panel
    let stage = Rect::new(left_r.x + left_w + 20, body_y, w - pad_x - (left_r.x + left_w + 20), body_h);
    draw_glass_panel(buf, bw, bh, stage, 226, Some(COL_SIGNAL));
    let ch = menu.guide_chapter % GUIDE_CHAPTERS.len();
    let sx = stage.x + 28;
    let sw = stage.w - 56;
    draw_ttf(buf, bw, bh, sx, stage.y + 20, GUIDE_CHAPTERS[ch], FontFace::GroteskBold, 22.0, COL_INK_PRIMARY, 1.0);
    fill_rect_a(buf, bw, bh, sx, stage.y + 52, sw, 1, COL_LINE_FRAME, 210);

    let content = Rect::new(sx, stage.y + 68, sw, stage.h - 86);
    match ch {
        0 => draw_guide_3col(
            buf,
            bw,
            bh,
            content,
            [
                ("1", "CONFIGURE SKIRMISH", "Pick your Theater, Blue & Red 50-AP Regiments, and AI Commander tier. Toggle Human vs AI or Live AI vs AI Spectator, or forge custom platoons in the Armory."),
                ("2", "DEPLOY PHASE BELTS", "Place initial squads inside legal belts before battle starts: Main Belt (22% Cyan), Forward Recon (36% Green for Snipers & UAVs), and Infiltrators (43% Orange for Jetpacks & Phase units)."),
                ("3", "CONQUEST TO 2,000 VP", "Press SPACE to launch. Drive unstealthed Command Vehicles (CVs) into Control Sectors to score VP. Requisition pulses every 4 seconds to call in fresh platoons via F1-F7."),
            ],
            Some((
                "DEPLOYMENT BELTS & OPENING TEMPO SCHEMATIC",
                [
                    ("MAIN DEPLOY BELT (0% - 22%)", "Line infantry, MBTs, heavy artillery, SAMs & logistics trucks deploy here before launch.", COL_AEGIS),
                    ("FORWARD RECON BELT (22% - 36%)", "Scouts, snipers, GSR radar vehicles & UAVs seize sightlines and hill ridges early.", COL_SEM_READY),
                    ("INFILTRATION BELT (36% - 43%)", "Jetpack shock squads, Phase-Blink ambushers & Mole drills contest center citadels on tick 1.", COL_FERRUM),
                ],
            )),
        ),
        1 => draw_guide_3col(
            buf,
            bw,
            bh,
            content,
            [
                ("1", "STRICT CV SECTOR CONTROL", "Sectors NEVER capture or contest without an active, unstealthed Command Unit inside the zone. Losing your last CV triggers instant defeat — guard your CVs and hunt enemy CVs."),
                ("2", "SCORING & NET INCOME", "Hold more VP weight across the 5 sectors than the enemy to tick steadily toward 2,000 VP. If a sector holds both Blue and Red CVs, it becomes CONTESTED and awards zero VP."),
                ("3", "LOGISTICS & SUPPLY", "Units expend finite ammunition and ERA blocks during combat. Keep Supply Trucks, Depots, or Air Supply Drones near the frontline to rearm artillery, SAMs, and MBTs."),
            ],
            Some((
                "CONQUEST SECTOR WEIGHTS & VICTORY CONDITIONS",
                [
                    ("HOME ANCHORS (ALPHA +1 / CHARLIE +1)", "Protect your rear spawn anchor CV at all costs; flank raids collapse opponent income.", COL_AEGIS),
                    ("FLANK SECTORS (NORTH +3 / SOUTH +3)", "Wooded ridges and foundry lanes reward amphibious recon, APC shuttles & combined-arms thrusts.", COL_SEM_REQ),
                    ("CENTRAL CITADEL (BRAVO +4 VP)", "Dominates conquest score ticks. Capture with urban shock infantry + smoke screens + CVs.", COL_SIGNAL),
                ],
            )),
        ),
        2 => draw_guide_laws(buf, bw, bh, content),
        3 => draw_guide_3col(
            buf,
            bw,
            bh,
            content,
            [
                ("1", "OPTICS VS STEALTH", "Every unit computes true 3D shadowcast Line of Sight. Hold [C] to preview exact sightlines blocked by ridges, smoke clouds, dense forests, and tall buildings. Recon units double detection reach."),
                ("2", "STEALTH MODE [H]", "Press [H] on ground units to toggle Stealth Mode: units hold fire silently, drop Area-of-Control influence to zero, creep at 72% speed, and gain up to 2.4x concealment in woods and ruins."),
                ("3", "MULTI-STORY GARRISONS", "Right-click any building with infantry (or [Y] Unload-At with an APC) to garrison. Higher floors grant massive bonuses: 1F +12%, 2F +24%, 3F +38% weapon range and optics!"),
            ],
            Some((
                "TERRAIN COVER, ELEVATION & GARRISON MODIFIERS",
                [
                    ("FORESTS & RUINS (48% - 52% DMG)", "Blocks vehicle transit while tripling infantry concealment (3.2x). Bring GSR recon or thermobarics.", COL_SEM_READY),
                    ("HAB-BLOCKS (1F / 2F / 3F STORIES)", "Up to 60% damage reduction and +38% sight/weapon range from 3F spires — flush with Toxin/Flame or demo.", COL_FOCUS_CORE),
                    ("VOLUMETRIC SMOKE SCREENS [G / SH+B]", "Severs optical & laser LOS instantaneously to advance tanks past ATGM killzones or rescue pinned CVs.", COL_CHIMERA),
                ],
            )),
        ),
        4 => draw_controls_ledger(buf, bw, bh, content),
        5 => draw_guide_factions(buf, bw, bh, content),
        _ => draw_guide_theaters(buf, bw, bh, content),
    }

    // Bottom-right CLOSE CTA (Citizen Sleeper solid signal button!)
    let close_r = Rect::new(w - pad_x - 168, h - 64, 168, 40);
    draw_ui_btn(buf, bw, bh, close_r, "CLOSE [ESC]", BtnStyle::SolidAccent(COL_SIGNAL), close_r.contains(ctx.mouse_x, ctx.mouse_y), false, 14.0);
    menu.push_hit(close_r, MenuAction::GoBack);
}

/// Citizen Sleeper 3-column numbered editorial briefing layout (`uploaded_media_9.jpg`) + tactical callout strip.
fn draw_guide_3col(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    area: Rect,
    cols: [(&str, &str, &str); 3],
    callout: Option<(&str, [(&str, &str, u32); 3])>,
) {
    let gap = 28;
    let cw = (area.w - gap * 2) / 3;
    let mut max_end_y = area.y + 180;
    for (i, &(num, title, body)) in cols.iter().enumerate() {
        let cx = area.x + (i as i32) * (cw + gap);
        draw_numbered_circle(buf, bw, bh, cx + 15, area.y + 16, 15, num, COL_PAPER_INVERT, COL_INK_INVERT);
        draw_ttf_clipped(buf, bw, bh, cx + 40, area.y + 8, title, FontFace::GroteskBold, 16.0, COL_SIGNAL, 255, 0.8, Some(Rect::new(cx + 38, area.y, cw - 38, 30)));
        fill_rect_a(buf, bw, bh, cx, area.y + 42, cw, 1, COL_LINE_HAIR, 210);
        let ey = draw_ttf_wrapped(buf, bw, bh, cx, area.y + 58, cw, 22, body, FontFace::MonoReg, 13.5, COL_INK_BODY, 14);
        if ey > max_end_y {
            max_end_y = ey;
        }
    }

    if let Some((hdr, rows)) = callout {
        let sy = (max_end_y + 34).min(area.y + area.h - 240);
        if sy + 180 <= area.y + area.h {
            fill_rect_a(buf, bw, bh, area.x, sy, area.w, 1, COL_LINE_FRAME, 200);
            draw_ttf(buf, bw, bh, area.x, sy + 14, hdr, FontFace::MonoBold, 11.5, COL_FOCUS_CORE, 1.4);
            let mut ry = sy + 40;
            let rh = ((area.y + area.h - ry - 16) / 3).clamp(52, 74);
            for (title, desc, col) in rows {
                let rr = Rect::new(area.x, ry, area.w, rh - 10);
                fill_rect_a(buf, bw, bh, rr.x, rr.y, rr.w, rr.h, COL_RECESS, 220);
                fill_rect_a(buf, bw, bh, rr.x, rr.y, 3, rr.h, col, 255);
                stroke_rect_a(buf, bw, bh, rr.x, rr.y, rr.w, rr.h, COL_LINE_HAIR, 190);
                draw_ttf(buf, bw, bh, rr.x + 16, rr.y + 10, title, FontFace::GroteskBold, 14.0, col, 0.6);
                draw_ttf_wrapped(buf, bw, bh, rr.x + 16, rr.y + 30, rr.w - 32, 18, desc, FontFace::MonoReg, 12.5, COL_INK_BODY, 2);
                ry += rh;
            }
        }
    }
}

fn draw_guide_laws(buf: &mut [u32], bw: usize, bh: usize, area: Rect) {
    let laws: [(&str, &str, u32); 7] = [
        ("1. SMALL ARMS BOUNCE", "Rifles & HMGs (PEN <= 3) deal 0 HP vs heavy armor. Bring KE cannons, ATGMs, or flank side/rear armor.", COL_FOCUS_CORE),
        ("2. KE SCALING VS HEAT / ERA", "Kinetic (KE) gains +1 AP per 45px closer and ignores ERA. HEAT/ATGMs stay constant but are halved by ERA.", COL_SEM_REQ),
        ("3. RADAR AA <-> SEAD <-> OPTICAL", "Toggle [R] Radar AA off when enemy SEAD jets hunt emissions! Optical SAMs stay 100% SEAD-immune.", COL_SIGNAL),
        ("4. THERMOBARIC & NEURO-TOXIN", "Bypasses building & forest cover completely to flush garrisons, but deals 0 HP to sealed MBTs.", COL_FERRUM),
        ("5. INDIRECT ARTY & CORRECTED SHOT", "Use [B] HE or [Shift+B] Smoke. Friendly Recon spotting the target tightens scatter by -45%!", COL_SEM_READY),
        ("6. COHESION & SUPPRESSION", "Sustained fire degrades morale (HIGH -> SHAKEN -> PANIC -> ROUTED), slashing accuracy and reload speed.", COL_CHIMERA),
        ("7. TERRAIN AFFINITY BADGES", "Match units to their badge: [WDS] Woods, [URB] Urban, [OPN] Open plains, [AMP] Amphibious river crossings.", COL_AEGIS),
    ];
    let row_h = ((area.h - 12) / 7).clamp(44, 64);
    for (i, &(hdr, desc, col)) in laws.iter().enumerate() {
        let ry = area.y + (i as i32) * row_h;
        fill_rect_a(buf, bw, bh, area.x, ry, area.w, row_h - 6, COL_RECESS, 215);
        fill_rect_a(buf, bw, bh, area.x, ry, 3, row_h - 6, col, 255);
        draw_ttf(buf, bw, bh, area.x + 14, ry + 6, hdr, FontFace::GroteskBold, 13.5, col, 0.8);
        draw_ttf_wrapped(buf, bw, bh, area.x + 14, ry + 24, area.w - 24, 16, desc, FontFace::MonoReg, 11.5, COL_INK_BODY, 2);
    }
}

fn draw_guide_factions(buf: &mut [u32], bw: usize, bh: usize, area: Rect) {
    let gap = 18;
    let cw = (area.w - gap * 2) / 3;
    let summaries = [
        "NATO precision combined-arms. Excels in stabilized optics (+8%), reactive ERA armor, forward-deploy Justicar CVs, KE-22 Javelin TDs, and Patriot-L IADS.",
        "PACT mechanized mass (108% hull HP). Crushes frontlines with Moloch-80U MBTs, Terminator BMPTs, Mole subterranean drills, TOS thermobarics, and 203mm Colossus artillery.",
        "High-tempo stealth & terror warfare. Strikes from shadow with Gorgon terror walkers, Hydra rail-hovers, Mantis Phase-Blink ambushers, neuro-toxin, and Nightjar VTOLs.",
    ];
    for fi in 0..NUM_LAUNCH_FACTIONS {
        let meta = &FACTION_META[fi];
        let (fc, fhi, _) = faction_palette(fi as u8);
        let cr = Rect::new(area.x + (fi as i32) * (cw + gap), area.y, cw, area.h);
        fill_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, COL_RECESS, 225);
        stroke_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, fc, 190);
        let ah = (cr.h * 38) / 100;
        blit_plate_cover(buf, bw, bh, Rect::new(cr.x + 1, cr.y + 1, cr.w - 2, ah), menu_art().plate(PlateId::Faction(fi as u8)), 1.0, 0.9, 0.35);
        blit_emblem(buf, bw, bh, Rect::new(cr.x + 10, cr.y + 10, 36, 36), menu_art().emblem(fi as u8), fhi, 240);
        draw_ttf(buf, bw, bh, cr.x + 14, cr.y + ah + 12, meta.name, FontFace::GroteskBold, 16.0, fc, 0.6);
        draw_ttf(buf, bw, bh, cr.x + 14, cr.y + ah + 34, meta.motto, FontFace::MonoBold, 11.0, COL_INK_MUTED, 0.6);
        draw_ttf_wrapped(buf, bw, bh, cr.x + 14, cr.y + ah + 56, cr.w - 28, 19, summaries[fi], FontFace::MonoReg, 12.0, COL_INK_BODY, 10);
    }
}

fn draw_guide_theaters(buf: &mut [u32], bw: usize, bh: usize, area: Rect) {
    let gap = 18;
    let cw = (area.w - gap * 2) / 3;
    let notes = [
        "5 Sectors: Alpha +1, North Kestrel +3, Bravo Riverbend +4, South Blackwood +3, Charlie +1. Control the central bridgehead & urban towers while screening highway flanks.",
        "5 Sectors: West +1, North Woods +3, Center Bridge +4, South Stream +3, East +1. Dense conifer canopy makes recon GSR and infantry ambush tactics mandatory.",
        "5 Sectors across high-altitude runway & canyon mesas. Long sightlines favor heavy armor, optical/radar AA umbrellas, and rapid VTOL flanks.",
    ];
    for i in 0..NUM_MAPS {
        let cr = Rect::new(area.x + (i as i32) * (cw + gap), area.y, cw, area.h);
        fill_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, COL_RECESS, 225);
        stroke_rect_a(buf, bw, bh, cr.x, cr.y, cr.w, cr.h, COL_LINE_FRAME, 210);
        let ah = (cr.h * 45) / 100;
        blit_plate_cover(buf, bw, bh, Rect::new(cr.x + 1, cr.y + 1, cr.w - 2, ah), menu_art().plate(PlateId::Theater(i)), 1.0, 0.92, 0.4);
        draw_ttf(buf, bw, bh, cr.x + 14, cr.y + ah + 12, MAPS[i].code, FontFace::GroteskBold, 18.0, COL_FOCUS_CORE, 0.8);
        draw_ttf_wrapped(buf, bw, bh, cr.x + 14, cr.y + ah + 42, cr.w - 28, 19, notes[i], FontFace::MonoReg, 12.0, COL_INK_BODY, 10);
    }
}

// ============================================================================
// E2 — DETERMINISTIC `.NOR` REPLAY ARCHIVE BROWSER
// ============================================================================

fn draw_replays_screen(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    menu: &mut MenuUiState,
    ctx: &MenuRenderCtx<'_>,
) {
    let w = bw as i32;
    let h = bh as i32;
    draw_studio_backdrop(buf, bw, bh, PlateId::BackdropLore, 222, menu.anim_time, false);

    let pad_x = ((w as f32) * 0.055).round().clamp(28.0, 96.0) as i32;
    let pad_y = 42;
    draw_ttf(buf, bw, bh, pad_x, pad_y - 12, "DETERMINISTIC THEATER RECORDINGS", FontFace::MonoReg, 11.0, COL_FOCUS_CORE, 1.6);
    draw_ttf(buf, bw, bh, pad_x, pad_y + 4, "REPLAY ARCHIVE", FontFace::GroteskBold, 32.0, COL_INK_PRIMARY, 1.4);

    let body_y = pad_y + 62;
    let body_h = h - body_y - 84;
    let list_w = ((w - pad_x * 2) as f32 * 0.58) as i32;
    let list_r = Rect::new(pad_x, body_y, list_w, body_h);
    let dos_r = Rect::new(list_r.x + list_w + 20, body_y, w - pad_x - (list_r.x + list_w + 20), body_h);

    draw_glass_panel(buf, bw, bh, list_r, 225, None);
    draw_glass_panel(buf, bw, bh, dos_r, 228, Some(COL_FOCUS_CORE));

    if menu.replays.is_empty() {
        draw_ttf_centered(buf, bw, bh, list_r.x + list_r.w / 2, list_r.y + list_r.h / 2 - 22, "NO SAVED REPLAYS FOUND", FontFace::GroteskBold, 18.0, COL_INK_MUTED, 1.0);
        draw_ttf_centered(buf, bw, bh, list_r.x + list_r.w / 2, list_r.y + list_r.h / 2 + 8, "Save any skirmish via PAUSE -> SAVE REPLAY to archive it here.", FontFace::MonoReg, 12.5, COL_INK_DIM, 0.2);

        // Structured Deterministic Replay Dossier even when archive is empty
        let dx = dos_r.x + 24;
        let dw = dos_r.w - 48;
        let mut dy = dos_r.y + 24;
        draw_ttf(buf, bw, bh, dx, dy, "TELEMETRY // NOR4 FORMAT", FontFace::MonoBold, 11.5, COL_FOCUS_CORE, 1.4);
        dy += 22;
        draw_ttf(buf, bw, bh, dx, dy, "DETERMINISTIC REPLAYS", FontFace::GroteskBold, 22.0, COL_INK_PRIMARY, 0.8);
        dy += 34;
        fill_rect_a(buf, bw, bh, dx, dy, dw, 1, COL_LINE_FRAME, 200);
        dy += 18;
        dy = draw_ttf_wrapped(
            buf,
            bw,
            bh,
            dx,
            dy,
            dw,
            21,
            "Every NEON ORDER battle runs on a fixed-point deterministic engine. Saved .nor files record exact command streams and replay bit-for-bit across native desktop and browser builds.",
            FontFace::MonoReg,
            12.5,
            COL_INK_BODY,
            6,
        ) + 20;
        for (hdr, txt, col) in [
            ("SCRUB ANY TIMESTAMP", "Jump freely forwards or backwards along the battle timeline with live event markers.", COL_FOCUS_CORE),
            ("SPECTATOR FOG TOGGLE [F]", "Reveal both Blue & Red command deployments, stealth infiltrators, and AI maneuvers.", COL_SEM_READY),
            ("STORAGE LOCATION", "Replays save automatically to ~/.config/neon-order/replays/ as compact .nor files.", COL_SEM_REQ),
        ] {
            if dy + 60 > dos_r.y + dos_r.h - 20 {
                break;
            }
            fill_rect_a(buf, bw, bh, dx, dy, dw, 54, COL_RECESS, 225);
            fill_rect_a(buf, bw, bh, dx, dy, 3, 54, col, 255);
            draw_ttf(buf, bw, bh, dx + 14, dy + 8, hdr, FontFace::GroteskBold, 13.0, col, 0.5);
            draw_ttf_wrapped(buf, bw, bh, dx + 14, dy + 26, dw - 24, 15, txt, FontFace::MonoReg, 11.5, COL_INK_MUTED, 2);
            dy += 66;
        }
    } else {
        if menu.selected_replay >= menu.replays.len() {
            menu.selected_replay = 0;
        }
        let row_h = 46;
        let max_vis = ((list_r.h - 24) / (row_h + 6)).max(1) as usize;
        let count = menu.replays.len().min(max_vis);
        for i in 0..count {
            let rr = Rect::new(list_r.x + 12, list_r.y + 12 + (i as i32) * (row_h + 6), list_r.w - 24, row_h);
            let sel = menu.selected_replay == i;
            let hov = rr.contains(ctx.mouse_x, ctx.mouse_y);
            fill_rect_a(buf, bw, bh, rr.x, rr.y, rr.w, rr.h, if sel { COL_ELEV } else { COL_RECESS }, if sel || hov { 238 } else { 205 });
            if sel {
                draw_glow_rect(buf, bw, bh, rr, COL_FOCUS_CORE, COL_FOCUS_GLOW);
            } else {
                stroke_rect_a(buf, bw, bh, rr.x, rr.y, rr.w, rr.h, COL_LINE_HAIR, 180);
            }
            let (mcode, secs, title) = {
                let rep = &menu.replays[i];
                (
                    MAPS[(rep.map_id as usize) % NUM_MAPS].code,
                    (rep.end_tick / (TICK_RATE as i32)).max(0),
                    rep.title.clone(),
                )
            };
            draw_ttf(buf, bw, bh, rr.x + 14, rr.y + 8, clip_name(&title, 28), FontFace::GroteskBold, 14.5, COL_INK_PRIMARY, 0.6);
            draw_ttf(buf, bw, bh, rr.x + 14, rr.y + 26, mcode, FontFace::MonoReg, 11.0, COL_FOCUS_CORE, 0.6);
            draw_ttf_right(buf, bw, bh, rr.x + rr.w - 14, rr.y + 16, &format!("{:02}:{:02}", secs / 60, secs % 60), FontFace::MonoBold, 13.0, COL_INK_BODY, 0.4);
            menu.push_hit(rr, MenuAction::SelectReplayIdx(i));
        }

        // Right Dossier for selected replay
        let rep = &menu.replays[menu.selected_replay];
        let mid = (rep.map_id as usize) % NUM_MAPS;
        let ah = (dos_r.h * 42) / 100;
        blit_plate_cover(buf, bw, bh, Rect::new(dos_r.x + 1, dos_r.y + 3, dos_r.w - 2, ah), menu_art().plate(PlateId::Theater(mid)), 1.0, 0.90, 0.4);
        fill_vgrad_alpha(buf, bw, bh, dos_r.x + 1, dos_r.y + ah - 60, dos_r.w - 2, 60, COL_GLASS, 0, 250);

        let dx = dos_r.x + 22;
        let mut dy = dos_r.y + ah + 14;
        draw_ttf(buf, bw, bh, dx, dy, MAPS[mid].code, FontFace::GroteskBold, 22.0, COL_INK_PRIMARY, 0.8);
        dy += 30;
        let bf = FACTION_META[(rep.blue_faction as usize) % NUM_LAUNCH_FACTIONS].code;
        let rf = FACTION_META[(rep.red_faction as usize) % NUM_LAUNCH_FACTIONS].code;
        let diff = AI_DIFF_NAMES[(rep.ai_difficulty as usize) % NUM_AI_DIFFS];
        let secs = (rep.end_tick / (TICK_RATE as i32)).max(0);
        draw_ttf(buf, bw, bh, dx, dy, &format!("{bf}  VS  {rf}   //   {diff} AI"), FontFace::MonoBold, 12.5, COL_FOCUS_CORE, 0.5);
        dy += 24;
        draw_ttf(buf, bw, bh, dx, dy, &format!("DURATION: {:02}:{:02}", secs / 60, secs % 60), FontFace::MonoReg, 12.0, COL_INK_BODY, 0.4);

        let play_r = Rect::new(dx, dos_r.y + dos_r.h - 56, dos_r.w - 44, 40);
        draw_ui_btn(buf, bw, bh, play_r, "WATCH REPLAY", BtnStyle::SolidAccent(COL_SIGNAL), play_r.contains(ctx.mouse_x, ctx.mouse_y), false, 14.5);
        menu.push_hit(play_r, MenuAction::PlaySelectedReplay);
    }

    let by = h - 68;
    let ref_r = Rect::new(pad_x, by, 144, 38);
    let back_r = Rect::new(w - pad_x - 148, by, 148, 38);
    draw_ui_btn(buf, bw, bh, ref_r, "REFRESH", BtnStyle::DarkPlate, ref_r.contains(ctx.mouse_x, ctx.mouse_y), false, 12.5);
    draw_ui_btn(buf, bw, bh, back_r, "BACK [ESC]", BtnStyle::DarkPlate, back_r.contains(ctx.mouse_x, ctx.mouse_y), false, 13.0);
    menu.push_hit(ref_r, MenuAction::RefreshReplays);
    menu.push_hit(back_r, MenuAction::GoBack);
}

#[inline]
fn clip_name(s: &str, max_chars: usize) -> &str {
    if s.len() <= max_chars {
        s
    } else {
        let mut end = max_chars;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        &s[..end]
    }
}
