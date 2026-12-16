// ============================================================================
// NEON ORDER (Rust) — Dynamic-Resolution Smooth-Zoom 2:1 Isometric Renderer
//
// Features:
//   - Arbitrary dynamic render resolution (AUTO matches window aspect 1:1 with
//     ZERO stretching, or explicit presets 1024x704 .. 2560x1440 + pixel scale)
//   - Responsive UiLayout::compute(fb_w, fb_h) supporting narrow tiled panes
//     through 1080p/1440p/ultrawide without widget overlap or distortion
//   - Continuous smooth cursor-anchored floating-point zoom (0.28x .. 2.50x)
//     & inertial frame-rate-independent WASD/Arrow/Edge/MMB camera panning
//   - 16.16 fixed-point DDA terrain & sprite blitters (zero per-pixel division,
//     60+ FPS even at native 1920x1080!)
//   - Built-in [VIDEO] (V) Resolution, Pixel Scale, Aspect Fit & Fullscreen UI
// ============================================================================

use std::cell::UnsafeCell;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use crate::engine::actions::{
    action_def, resolve_selection_actions, unit_action_spec, ActionCategory, ActionId, TargetMode,
};
use crate::engine::deck::{default_platoon_for_unit, delete_army, load_all_armies, save_army, ArmyDeck};
use crate::engine::factions::{faction_transports, faction_units_in_tab};
use crate::engine::formation::{plan_deploy_formation, plan_oriented_formation};
use crate::engine::maps::{deploy_max_x, map_road_splines, MAPS};
use crate::engine::math::{cos_256, sin_256, FP_SHIFT};
use crate::engine::replay::{GameSession, SessionMode};
use crate::engine::settings::UserSettings;
use crate::engine::sim::Simulation;
use crate::engine::state::SimState;
use crate::engine::types::*;
use crate::render::armory_ui::{draw_studio_armory, filtered_picker_units, ArmoryExtraAction};
use crate::render::contours::{build_contested_seam_contours, build_zone_contours, world_elev_z_smooth, CachedContour};
use crate::render::weapon_fx::{self, ActiveMuzzleFlash, VisualShot, WeaponVfxKind};
use crate::render::font::{draw_text, draw_text_centered, draw_text_shadow};
use crate::render::hud_ui::draw_unified_hud;
use crate::render::iso_baker::{OPAQUE_FLAG, SHADOW_FLAG};
use crate::render::landscape::{patch_rubble_tile_2x, render_continuous_iso_terrain};
use crate::render::menu_ui::{draw_active_menu, MenuRenderCtx, MenuScreen, MenuUiState};
use crate::render::png_io::write_rgb_png;
use crate::render::smoke_fx::{self, ActiveExplosion};
use crate::render::sprites::{elev_z_px, tile_hash, Sprite, SpriteAtlas};
use crate::render::textures::GroundTextureBank;

pub const DEFAULT_FB_W: usize = 1280;
pub const DEFAULT_FB_H: usize = 720;
pub const MIN_FB_W: usize = 760;
pub const MIN_FB_H: usize = 520;
pub const MAX_FB_W: usize = 2560;
pub const MAX_FB_H: usize = 1440;

pub const TOP_H: i32 = 28;
pub const REPLAY_H: i32 = 28;
pub const DOCK_H: i32 = 96;

// 2:1 Isometric Canvas Constants for 240x240 Square WARNO Battlefield (3840x3840 world px -> true 2:1 landscape diamond!)
pub const ISO_ORIGIN_X: i32 = WORLD_H_PX; // 3840
pub const ISO_ORIGIN_Y: i32 = 72;
pub const ISO_W: usize = (WORLD_W_PX + WORLD_H_PX) as usize; // 7680
pub const ISO_H: usize = ((WORLD_W_PX + WORLD_H_PX) / 2 + 128) as usize; // 3968
pub const ISO_W_HI: usize = ISO_W * 2; // 15360 (2x Hi-Res Supersampled Ground!)
pub const ISO_H_HI: usize = ISO_H * 2; // 7936

pub const MIN_ZOOM: f32 = 0.14;
pub const MAX_ZOOM: f32 = 2.50;

#[inline(always)]
pub fn world_to_iso(wx: i32, wy: i32) -> (i32, i32) {
    ((wx - wy) + ISO_ORIGIN_X, ((wx + wy) >> 1) + ISO_ORIGIN_Y)
}

#[inline(always)]
pub fn iso_to_world(ix: i32, iy: i32) -> (i32, i32) {
    let dx = ix - ISO_ORIGIN_X;
    let dy = iy - ISO_ORIGIN_Y;
    let wx = ((dy << 1) + dx) >> 1;
    let wy = ((dy << 1) - dx) >> 1;
    (wx, wy)
}

#[inline(always)]
pub fn world_elev_z(s: &SimState, wx: i32, wy: i32) -> i32 {
    let tx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
    let ty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
    elev_z_px(s.tile_elev[ty * MAP_W + tx])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self { Self { x, y, w, h } }
    #[inline]
    pub fn contains(&self, px: i32, py: i32) -> bool {
        self.w > 0 && self.h > 0 && px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

// ============================================================================
// Resolution, Aspect-Ratio & Display Settings
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResolutionPreset {
    AutoWindow,
    R1024x704,
    R1280x720,
    R1600x900,
    R1920x1080,
}

pub const ALL_RES_PRESETS: [ResolutionPreset; 5] = [
    ResolutionPreset::AutoWindow,
    ResolutionPreset::R1024x704,
    ResolutionPreset::R1280x720,
    ResolutionPreset::R1600x900,
    ResolutionPreset::R1920x1080,
];

impl ResolutionPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::AutoWindow => "AUTO (NATIVE)",
            Self::R1024x704  => "1024 X 704",
            Self::R1280x720  => "1280 X 720",
            Self::R1600x900  => "1600 X 900",
            Self::R1920x1080 => "1920 X 1080",
        }
    }
    pub fn fixed_size(self) -> Option<(usize, usize)> {
        match self {
            Self::AutoWindow => None,
            Self::R1024x704  => Some((1024, 704)),
            Self::R1280x720  => Some((1280, 720)),
            Self::R1600x900  => Some((1600, 900)),
            Self::R1920x1080 => Some((1920, 1080)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FitMode {
    AspectFit, // Exact square pixels (letterbox/pillarbox if aspect differs — NEVER stretches!)
    Integer,   // Crisp integer multiple (1x, 2x, 3x) centered inside window!
}

impl FitMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::AspectFit => "ASPECT-LOCK",
            Self::Integer   => "INTEGER PX",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PixelScale {
    Full,   // 1.0x native pixel sharpness
    Medium, // 0.75x crisp upscaled pixels (larger UI on 1440p/4K!)
    Retro,  // 0.5x chunky 2x retro D.O.R.F. pixels (2x larger UI on 4K!)
}

pub const ALL_PIXEL_SCALES: [PixelScale; 3] = [PixelScale::Full, PixelScale::Medium, PixelScale::Retro];

impl PixelScale {
    pub fn label(self) -> &'static str {
        match self {
            Self::Full   => "1.0X SHARP",
            Self::Medium => "0.75X BIG UI",
            Self::Retro  => "0.5X RETRO 2X",
        }
    }
    pub fn factor(self) -> f32 {
        match self {
            Self::Full   => 1.0,
            Self::Medium => 0.75,
            Self::Retro  => 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DisplaySettings {
    pub preset: ResolutionPreset,
    pub fit_mode: FitMode,
    pub pixel_scale: PixelScale,
    pub fullscreen: bool,
    pub edge_pan: bool,
    pub win_w: usize,
    pub win_h: usize,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            preset: ResolutionPreset::AutoWindow,
            fit_mode: FitMode::AspectFit,
            pixel_scale: PixelScale::Full,
            fullscreen: false,
            edge_pan: false,
            win_w: DEFAULT_FB_W,
            win_h: DEFAULT_FB_H,
        }
    }
}

impl DisplaySettings {
    /// Compute the exact internal render buffer size `(fb_w, fb_h)` for the current window & preset.
    pub fn target_fb_size(&self) -> (usize, usize) {
        if let Some((fw, fh)) = self.preset.fixed_size() {
            return (fw, fh);
        }
        let s = self.pixel_scale.factor();
        let w = ((self.win_w as f32) * s).round() as usize;
        let h = ((self.win_h as f32) * s).round() as usize;
        // At 1.0x Full scale, preserve exact odd/even window pixels for 1:1 razor-sharp bitmap text!
        if self.pixel_scale == PixelScale::Full {
            return (w.clamp(MIN_FB_W, MAX_FB_W), h.clamp(MIN_FB_H, MAX_FB_H));
        }
        // Clamp safely while preserving window aspect ratio when above MIN_FB_W/H!
        let mut rw = w.clamp(MIN_FB_W, MAX_FB_W);
        let mut rh = h.clamp(MIN_FB_H, MAX_FB_H);
        // Keep even dimensions for crisp 2x retro alignment
        rw &= !1;
        rh &= !1;
        (rw.max(MIN_FB_W), rh.max(MIN_FB_H))
    }

    /// Compute exact aspect-preserving presentation rect `(dst_x, dst_y, dst_w, dst_h)` inside window.
    /// Guarantees ZERO non-uniform stretching at ANY window aspect ratio!
    pub fn present_rect(&self, fb_w: usize, fb_h: usize) -> (usize, usize, usize, usize) {
        let ww = self.win_w.max(1);
        let wh = self.win_h.max(1);
        let fw = fb_w.max(1);
        let fh = fb_h.max(1);

        if ww == fw && wh == fh {
            return (0, 0, ww, wh);
        }

        match self.fit_mode {
            FitMode::Integer => {
                let k = (ww / fw).min(wh / fh);
                if k >= 1 {
                    let dw = fw * k;
                    let dh = fh * k;
                    return ((ww - dw) / 2, (wh - dh) / 2, dw, dh);
                }
                // Window smaller than internal fb -> fall back to exact aspect-lock shrink!
                Self::aspect_fit(ww, wh, fw, fh)
            }
            FitMode::AspectFit => Self::aspect_fit(ww, wh, fw, fh),
        }
    }

    fn aspect_fit(ww: usize, wh: usize, fw: usize, fh: usize) -> (usize, usize, usize, usize) {
        let sx = (ww as f64) / (fw as f64);
        let sy = (wh as f64) / (fh as f64);
        let scale = sx.min(sy);
        let dw = (((fw as f64) * scale).round() as usize).clamp(1, ww);
        let dh = (((fh as f64) * scale).round() as usize).clamp(1, wh);
        ((ww - dw) / 2, (wh - dh) / 2, dw, dh)
    }

    /// Convert raw physical window pixel `(wx, wy)` to exact framebuffer `(fx, fy)` using `present_rect`.
    pub fn window_to_fb(&self, wx: f64, wy: f64, fb_w: usize, fb_h: usize) -> (i32, i32) {
        let (dx, dy, dw, dh) = self.present_rect(fb_w, fb_h);
        let rx = ((wx - dx as f64) / (dw.max(1) as f64)).clamp(0.0, 0.9999);
        let ry = ((wy - dy as f64) / (dh.max(1) as f64)).clamp(0.0, 0.9999);
        ((rx * fb_w as f64) as i32, (ry * fb_h as f64) as i32)
    }
}

// ============================================================================
// Dynamic Responsive UI Layout (adapts cleanly from 760px to 2560px!)
// ============================================================================

pub const MAX_HUD_ACTION_PILLS: usize = 14;

#[derive(Clone, Copy)]
pub struct UiLayout {
    pub fb_w: i32,
    pub fb_h: i32,
    pub map_y0: i32,
    pub map_y1: i32,
    pub view_w: i32,
    pub view_h: i32,
    pub replay_y0: i32,
    pub replay_y1: i32,
    pub dock_y0: i32,

    // Replay / Utility bar buttons
    pub btn_pause: Rect,
    pub btn_replay: Rect,
    pub btn_speed: Rect,
    pub tick_text_x: i32,
    pub scrub_rect: Rect,
    pub btn_los: Rect,
    pub btn_fog: Rect,
    pub btn_music: Rect,
    pub btn_mute: Rect,
    pub btn_keys: Rect,
    pub btn_video: Rect,
    pub btn_save: Rect,
    pub btn_load: Rect,
    pub btn_menu: Rect,

    // Bottom Dock boxes
    pub inspector_rect: Rect,
    pub deck_rect: Rect,
    pub deck_btns: [Rect; 11],
    pub tab_btns: [Rect; NUM_TABS],
    pub callin_card_rects: [(Rect, u8); 8],
    pub callin_card_cnt: usize,
    pub btn_formation: Rect,
    pub controls_rect: Rect, // w == 0 if narrow tiled pane (< 1080px)
    pub minimap_rect: Rect,

    // Live Squad Control Group pills & dynamic First-Class Action pills along bottom-left of viewport
    pub group_pills: [Rect; 10],
    pub btn_platoon_wave: Rect,
    pub action_pills: [(Rect, ActionId); MAX_HUD_ACTION_PILLS],
    pub action_pill_cnt: usize,
    /// Floating HUD panel rects that absorb clicks so clicks on HUD glass don't drag-box the map!
    pub hud_block_rects: [Rect; 8],
    pub hud_block_cnt: usize,

    // Dynamic centered overlays
    pub btn_launch_battle: Rect,
    pub launch_card: Rect,
    pub launch_map_tabs: [Rect; 3],
    pub launch_match_type_btns: [Rect; 2], // [0] = HUMAN VS AI, [1] = AI VS AI SPECTATOR
    pub launch_start_btn: Rect,            // Primary single-mode CTA: LAUNCH CONQUEST SKIRMISH
    pub launch_btn_armory: Rect,
    pub launch_btn_video: Rect,
    pub launch_btn_keys: Rect,
    pub launch_blue_panel: Rect,
    pub launch_red_panel: Rect,
    pub launch_blue_fac_btns: [Rect; 3],
    pub launch_red_fac_btns: [Rect; 3],
    pub launch_blue_army_prev: Rect,
    pub launch_blue_army_next: Rect,
    pub launch_blue_army_box: Rect,
    pub launch_red_army_prev: Rect,
    pub launch_red_army_next: Rect,
    pub launch_red_army_box: Rect,
    pub launch_diff_btns: [Rect; NUM_AI_DIFFS],

    // Full-Screen WARNO 50-AP Armory Designer Layout
    pub armory: ArmoryLayout,

    // [VIDEO] Settings modal rects
    pub video_card: Rect,
    pub video_res_btns: [Rect; 5],
    pub video_scale_btns: [Rect; 3],
    pub video_fit_btns: [Rect; 2],
    pub video_fullscreen_btn: Rect,
    pub video_edgepan_btn: Rect,
    pub video_close_btn: Rect,

    // [KEYS] Keyboard & Mouse Controls Reference overlay
    pub keys_card: Rect,
    pub keys_close_btn: Rect,

    // Victory / Defeat End-Game Overlay
    pub end_card: Rect,
    pub btn_end_replay: Rect,
    pub btn_end_rematch: Rect,
    pub btn_end_menu: Rect,
}

#[derive(Clone, Copy)]
pub struct ArmoryLayout {
    pub header_rect: Rect,
    pub btn_back: Rect,
    pub fac_tabs: [Rect; NUM_LAUNCH_FACTIONS],
    pub exp_tabs: [Rect; 4],
    pub btn_army_prev: Rect,
    pub army_name_box: Rect,
    pub btn_army_next: Rect,
    pub btn_new: Rect,
    pub btn_save: Rect,
    pub btn_clone: Rect,
    pub btn_del: Rect,
    pub ap_bar_rect: Rect,
    pub btn_view_tabs: Rect,
    pub btn_view_platoons: Rect,
    pub valid_badge_rect: Rect,
    pub btn_launch_deck: Rect,
    pub btn_launch_red: Rect,

    pub matrix_rect: Rect,
    pub tab_hdr_rects: [Rect; NUM_TABS],
    pub slot_rects: [[Rect; 8]; NUM_TABS],

    // Regiment / Platoon View rects (top 7-tab +ADD strip + 7 Platoon rows + page toggle!)
    pub plt_add_tab_btns: [Rect; NUM_TABS],
    pub btn_plt_page: Rect,
    pub plt_hdr_rects: [Rect; 7],
    pub plt_form_btns: [Rect; 7],
    pub plt_card_rects: [[Rect; 7]; 7],

    pub sidebar_rect: Rect,
    pub turntable_rect: Rect,
    pub sidebar_vet_btns: [Rect; 4],
    pub sidebar_plt_btns: [Rect; 11],
    pub sidebar_trn_btns: [Rect; 4],
    pub btn_remove_card: Rect,
    pub btn_dup_card: Rect,

    pub picker_rect: Rect,
    pub picker_close_btn: Rect,
    pub picker_prev_btn: Rect,
    pub picker_next_btn: Rect,
    pub picker_card_rects: [Rect; 12],
    pub picker_vet_btns: [Rect; 4],
    pub picker_trn_btns: [Rect; 4],
    pub picker_plt_btns: [Rect; 11],
    pub picker_add_btn: Rect,
}

impl ArmoryLayout {
    pub fn compute(w: i32, h: i32) -> Self {
        let header_h = 70;
        let header_rect = Rect::new(0, 0, w, header_h);
        let compact = w < 1100;
        let btn_back = Rect::new(8, 6, if compact { 72 } else { 94 }, 24);

        let fac_x0 = btn_back.x + btn_back.w + 6;
        let fac_w = if compact { 68 } else { 94 };
        let fac_gap = if compact { 3 } else { 4 };
        let mut fac_tabs = [Rect::new(0, 0, 0, 0); NUM_LAUNCH_FACTIONS];
        for (i, tab) in fac_tabs.iter_mut().enumerate() {
            *tab = Rect::new(fac_x0 + (i as i32) * (fac_w + fac_gap), 6, fac_w, 24);
        }

        let exp_x0 = fac_tabs[NUM_LAUNCH_FACTIONS - 1].x + fac_w + 8;
        let exp_w = if w >= 1220 { 68 } else if w >= 1060 { 52 } else { 0 };
        let mut exp_tabs = [Rect::new(0, 0, 0, 0); 4];
        if exp_w > 0 {
            for (i, tab) in exp_tabs.iter_mut().enumerate() {
                *tab = Rect::new(exp_x0 + (i as i32) * (exp_w + 3), 6, exp_w, 24);
            }
        }

        // Right-aligned Saved Army controls
        let mut rx = w - 8;
        let mut rbtn = |bw: i32| -> Rect {
            rx -= bw;
            let r = Rect::new(rx, 6, bw, 24);
            rx -= 4;
            r
        };
        let btn_del = rbtn(if compact { 34 } else { 40 });
        let btn_clone = rbtn(if compact { 42 } else { 48 });
        let btn_save = rbtn(if compact { 38 } else { 44 });
        let btn_new = rbtn(if compact { 34 } else { 40 });
        let btn_army_next = rbtn(22);
        drop(rbtn);
        let rx_after_next = rx;

        let left_used = if exp_w > 0 {
            exp_tabs[3].x + exp_tabs[3].w + 10
        } else {
            fac_tabs[NUM_LAUNCH_FACTIONS - 1].x + fac_w + 10
        };
        let army_box_w = (rx_after_next - 26 - left_used).clamp(112, 262);
        let army_name_box = Rect::new(rx_after_next - army_box_w, 6, army_box_w, 24);
        let btn_army_prev = Rect::new(army_name_box.x - 4 - 22, 6, 22, 24);

        // Row 2: AP progress bar, [BY TAB | PLATOONS] toggle & validation + [SET BLUE | SET RED]
        let btn_launch_deck = Rect::new(w - 156, 38, 72, 24);
        let btn_launch_red = Rect::new(w - 80, 38, 72, 24);
        let valid_badge_rect = Rect::new(btn_launch_deck.x - 126, 38, 120, 24);
        let btn_view_platoons = Rect::new(valid_badge_rect.x - 84, 38, 78, 24);
        let btn_view_tabs = Rect::new(btn_view_platoons.x - 66, 38, 62, 24);
        let ap_bar_x = if w >= 1160 { 470 } else { 300 };
        let ap_bar_w = (btn_view_tabs.x - ap_bar_x - 160).clamp(72, 188);
        let ap_bar_rect = Rect::new(ap_bar_x, 39, ap_bar_w, 14);

        // Main body split: Matrix (Left/Center) + Tactical Dossier Sidebar (Right)
        let body_y = header_h + 4;
        let body_h = (h - body_y - 6).max(360);
        let sidebar_w = if w >= 1200 { 340 } else if w >= 960 { 286 } else { 244 };
        let sidebar_rect = Rect::new(w - sidebar_w - 8, body_y, sidebar_w, body_h);
        let matrix_rect = Rect::new(8, body_y, (sidebar_rect.x - 14).max(400), body_h);

        let row_gap = 3;
        let row_h = ((matrix_rect.h - 6 - 6 * row_gap) / (NUM_TABS as i32)).max(46);
        let hdr_w = if matrix_rect.w >= 760 { 62 } else { 48 };
        let slots_x0 = matrix_rect.x + hdr_w + 8;
        let slots_avail_w = (matrix_rect.w - hdr_w - 12).max(240);
        let slot_gap = if slots_avail_w >= 680 { 4 } else { 2 };
        let slot_w = ((slots_avail_w - 7 * slot_gap) / 8).max(36);
        let slot_h = (row_h - 6).max(40);

        let mut tab_hdr_rects = [Rect::new(0, 0, 0, 0); NUM_TABS];
        let mut slot_rects = [[Rect::new(0, 0, 0, 0); 8]; NUM_TABS];
        for t in 0..NUM_TABS {
            let ry = matrix_rect.y + 3 + (t as i32) * (row_h + row_gap);
            tab_hdr_rects[t] = Rect::new(matrix_rect.x + 4, ry + 3, hdr_w, slot_h);
            for (s_idx, srect) in slot_rects[t].iter_mut().enumerate() {
                *srect = Rect::new(
                    slots_x0 + (s_idx as i32) * (slot_w + slot_gap),
                    ry + 3,
                    slot_w,
                    slot_h,
                );
            }
        }

        // Regiment / Platoon View Layout inside matrix_rect:
        // Top 26px quick-add 7-tab bar + page toggle, then 7 crisp Named Platoon rows!
        let p_bar_y = matrix_rect.y + 4;
        let p_bar_h = 22;
        let page_w = 104;
        let btn_plt_page = Rect::new(matrix_rect.x + matrix_rect.w - page_w - 4, p_bar_y, page_w, p_bar_h);
        let add_avail_w = (btn_plt_page.x - (matrix_rect.x + 84) - 6).max(200);
        let add_gap = 3;
        let add_bw = ((add_avail_w - 6 * add_gap) / (NUM_TABS as i32)).max(36);
        let mut plt_add_tab_btns = [Rect::new(0, 0, 0, 0); NUM_TABS];
        for (t, btn) in plt_add_tab_btns.iter_mut().enumerate() {
            *btn = Rect::new(matrix_rect.x + 84 + (t as i32) * (add_bw + add_gap), p_bar_y, add_bw, p_bar_h);
        }
        let p_rows_y0 = p_bar_y + p_bar_h + 4;
        let p_rows_h = (matrix_rect.y + matrix_rect.h - p_rows_y0 - 4).max(320);
        let p_row_gap = 3;
        let p_row_h = ((p_rows_h - 6 * p_row_gap) / 7).max(44);
        let p_hdr_w = if matrix_rect.w >= 780 { 150 } else { 116 };
        let p_cards_x0 = matrix_rect.x + p_hdr_w + 8;
        let p_cards_avail = (matrix_rect.w - p_hdr_w - 12).max(220);
        let p_cgap = if p_cards_avail >= 600 { 4 } else { 2 };
        let p_cw = ((p_cards_avail - 6 * p_cgap) / 7).max(36);
        let p_ch = (p_row_h - 4).max(40);
        let mut plt_hdr_rects = [Rect::new(0, 0, 0, 0); 7];
        let mut plt_form_btns = [Rect::new(0, 0, 0, 0); 7];
        let mut plt_card_rects = [[Rect::new(0, 0, 0, 0); 7]; 7];
        for r in 0..7 {
            let ry = p_rows_y0 + (r as i32) * (p_row_h + p_row_gap);
            let hr = Rect::new(matrix_rect.x + 4, ry + 2, p_hdr_w, p_ch);
            plt_hdr_rects[r] = hr;
            plt_form_btns[r] = Rect::new(hr.x + 6, hr.y + hr.h - 20, hr.w - 12, 16);
            for c in 0..7 {
                plt_card_rects[r][c] = Rect::new(p_cards_x0 + (c as i32) * (p_cw + p_cgap), ry + 2, p_cw, p_ch);
            }
        }

        // Right Sidebar internals (Vet + Platoon 1..0 assignment + Transport + Actions!)
        let sx = sidebar_rect.x;
        let sy = sidebar_rect.y;
        let sw = sidebar_rect.w;
        let sh = sidebar_rect.h;
        let tt_h = if sh >= 600 { 120 } else { 98 };
        let turntable_rect = Rect::new(sx + 8, sy + 8, sw - 16, tt_h);

        let ed_y = (sy + sh - 208).max(sy + tt_h + 236);
        let vbw = (sw - 16 - 12) / 4;
        let mut sidebar_vet_btns = [Rect::new(0, 0, 0, 0); 4];
        for (v, btn) in sidebar_vet_btns.iter_mut().enumerate() {
            *btn = Rect::new(sx + 8 + (v as i32) * (vbw + 4), ed_y + 15, vbw, 22);
        }
        let pb_gap = 2;
        let pbw = ((sw - 16 - 10 * pb_gap) / 11).max(16);
        let mut sidebar_plt_btns = [Rect::new(0, 0, 0, 0); 11];
        for (p, btn) in sidebar_plt_btns.iter_mut().enumerate() {
            *btn = Rect::new(sx + 8 + (p as i32) * (pbw + pb_gap), ed_y + 52, pbw, 20);
        }
        let tbw = (sw - 16 - 4) / 2;
        let mut sidebar_trn_btns = [Rect::new(0, 0, 0, 0); 4];
        for (k, btn) in sidebar_trn_btns.iter_mut().enumerate() {
            let col = (k % 2) as i32;
            let row = (k / 2) as i32;
            *btn = Rect::new(sx + 8 + col * (tbw + 4), ed_y + 88 + row * 25, tbw, 22);
        }
        let act_w = (sw - 16 - 6) / 2;
        let act_y = sy + sh - 32;
        let btn_remove_card = Rect::new(sx + 8, act_y, act_w, 24);
        let btn_dup_card = Rect::new(sx + 8 + act_w + 6, act_y, act_w, 24);

        // Unit Picker Modal (overlays Matrix while keeping Right Tactical Dossier live!)
        let picker_rect = Rect::new(matrix_rect.x + 6, matrix_rect.y + 4, matrix_rect.w - 12, matrix_rect.h - 8);
        let px = picker_rect.x;
        let py = picker_rect.y;
        let pw = picker_rect.w;
        let ph = picker_rect.h;
        let picker_close_btn = Rect::new(px + pw - 98, py + 8, 88, 22);
        let picker_next_btn = Rect::new(px + pw - 154, py + 8, 50, 22);
        let picker_prev_btn = Rect::new(px + pw - 244, py + 8, 50, 22);

        let footer_h = 166;
        let grid_y0 = py + 38;
        let grid_h = (ph - 38 - footer_h - 6).max(185);
        let pgap = 6;
        let pcw = (pw - 20 - 3 * pgap) / 4;
        let pch = (grid_h - 2 * pgap) / 3;
        let mut picker_card_rects = [Rect::new(0, 0, 0, 0); 12];
        for (i, cr) in picker_card_rects.iter_mut().enumerate() {
            let col = (i % 4) as i32;
            let row = (i / 4) as i32;
            *cr = Rect::new(px + 10 + col * (pcw + pgap), grid_y0 + row * (pch + pgap), pcw, pch);
        }

        let fy0 = py + ph - footer_h;
        let pvbw = (pw - 112 - 18) / 4;
        let mut picker_vet_btns = [Rect::new(0, 0, 0, 0); 4];
        for (v, btn) in picker_vet_btns.iter_mut().enumerate() {
            *btn = Rect::new(px + 96 + (v as i32) * (pvbw + 6), fy0 + 8, pvbw, 24);
        }
        let mut picker_trn_btns = [Rect::new(0, 0, 0, 0); 4];
        for (k, btn) in picker_trn_btns.iter_mut().enumerate() {
            *btn = Rect::new(px + 96 + (k as i32) * (pvbw + 6), fy0 + 38, pvbw, 24);
        }
        let pp_gap = 4;
        let ppbw = ((pw - 112 - 10 * pp_gap) / 11).max(24);
        let mut picker_plt_btns = [Rect::new(0, 0, 0, 0); 11];
        for (p, btn) in picker_plt_btns.iter_mut().enumerate() {
            *btn = Rect::new(px + 96 + (p as i32) * (ppbw + pp_gap), fy0 + 68, ppbw, 22);
        }
        let add_w = 228.min(pw / 3);
        let picker_add_btn = Rect::new(px + pw - add_w - 12, fy0 + 102, add_w, 38);

        Self {
            header_rect, btn_back, fac_tabs, exp_tabs,
            btn_army_prev, army_name_box, btn_army_next, btn_new, btn_save, btn_clone, btn_del,
            ap_bar_rect, btn_view_tabs, btn_view_platoons, valid_badge_rect, btn_launch_deck, btn_launch_red,
            matrix_rect, tab_hdr_rects, slot_rects,
            plt_add_tab_btns, btn_plt_page, plt_hdr_rects, plt_form_btns, plt_card_rects,
            sidebar_rect, turntable_rect, sidebar_vet_btns, sidebar_plt_btns, sidebar_trn_btns, btn_remove_card, btn_dup_card,
            picker_rect, picker_close_btn, picker_prev_btn, picker_next_btn, picker_card_rects, picker_vet_btns, picker_trn_btns, picker_plt_btns, picker_add_btn,
        }
    }
}

impl UiLayout {
    pub fn compute(fb_w: usize, fb_h: usize) -> Self {
        let w = fb_w as i32;
        let h = fb_h as i32;
        let dock_y0 = h - DOCK_H;
        let replay_y1 = dock_y0;
        let replay_y0 = replay_y1 - REPLAY_H;
        // Full-bleed live tactical viewport! Floating WARNO glass HUD modules overlay the edges.
        let map_y0 = 0;
        let map_y1 = h;
        let view_w = w;
        let view_h = h.max(120);

        // Replay bar: Left fixed controls, Right fixed controls, Flexible scrubber in between!
        let by = replay_y0 + 4;
        let btn_pause  = Rect::new(6, by, 48, 20);
        let btn_replay = Rect::new(58, by, 48, 20);
        let btn_speed  = Rect::new(110, by, 26, 20);
        let tick_text_x = 140;

        // Pack right-side utility buttons cleanly right-to-left (compact mode below 960px!)
        let compact = w < 960;
        let btn_gap = if compact { 2 } else { 3 };
        let mut rx = w - 6;
        let mut rbtn = |bw: i32| -> Rect {
            rx -= bw;
            let r = Rect::new(rx, by, bw, 20);
            rx -= btn_gap;
            r
        };
        let btn_menu     = rbtn(if compact { 32 } else { 38 });
        let btn_video    = rbtn(if compact { 32 } else { 40 });
        let btn_keys     = rbtn(if compact { 34 } else { 38 });
        let btn_load     = rbtn(if compact { 32 } else { 36 });
        let btn_save     = rbtn(if compact { 32 } else { 36 });
        let btn_mute     = rbtn(if compact { 30 } else { 34 });
        let btn_music    = rbtn(if compact { 30 } else { 38 });
        let btn_los      = rbtn(if compact { 28 } else { 34 });
        let btn_fog      = rbtn(if compact { 28 } else { 34 });

        let scrub_x = 212;
        let scrub_w = (rx - scrub_x - 4).max(40);
        let scrub_rect = Rect::new(scrub_x, by, scrub_w, 20);

        // Bottom Dock responsive 4-box layout (96px tall -> WARNO 7-Tab Unit Card Call-In Bar!)
        let dy = dock_y0 + 3;
        let dh = DOCK_H - 6;
        let mini_w = if w >= 860 { 132 } else { 116 };
        let minimap_rect = Rect::new(w - mini_w - 6, dy, mini_w, dh);

        let show_ctrl = w >= 1080;
        let ctrl_w = if show_ctrl { 152.min((w - 920).max(132)) } else { 0 };
        let controls_rect = if show_ctrl {
            Rect::new(minimap_rect.x - ctrl_w - 4, dy, ctrl_w, dh)
        } else {
            Rect::new(0, 0, 0, 0)
        };

        let right_edge = if show_ctrl { controls_rect.x - 4 } else { minimap_rect.x - 4 };
        let insp_w = if w >= 1160 { 224 } else if w >= 920 { 196 } else { 172 };
        let inspector_rect = Rect::new(6, dy, insp_w, dh);

        let deck_x = inspector_rect.x + inspector_rect.w + 4;
        let deck_w = (right_edge - deck_x).max(360);
        let deck_rect = Rect::new(deck_x, dy, deck_w, dh);

        // WARNO 7-Tab Bar across top of deck_rect + clickable [T] Formation selector on right!
        let form_w = if deck_w >= 620 { 92 } else if deck_w >= 500 { 74 } else { 58 };
        let tab_gap = if deck_w >= 580 { 3 } else { 2 };
        let tabs_avail = (deck_w - 8 - form_w - 4).max(200);
        let tab_w = (tabs_avail - 6 * tab_gap) / (NUM_TABS as i32);
        let mut tab_btns = [Rect::new(0, 0, 0, 0); NUM_TABS];
        for (t, tb) in tab_btns.iter_mut().enumerate() {
            *tb = Rect::new(deck_x + 4 + (t as i32) * (tab_w + tab_gap), dy + 2, tab_w, 18);
        }
        let btn_formation = Rect::new(deck_x + deck_w - form_w - 4, dy + 2, form_w, 18);

        // Legacy 11-slot compatibility rects kept cleanly inside deck_rect (tests/determinism.rs test_8!)
        let lcard_gap = 3;
        let lcard_w = ((deck_w - 8 - lcard_gap * 5) / 6).clamp(48, 114);
        let mut deck_btns = [Rect::new(0, 0, 0, 0); 11];
        for (i, db) in deck_btns.iter_mut().enumerate() {
            let col = (i % 6) as i32;
            let row = (i / 6) as i32;
            *db = Rect::new(deck_x + 4 + col * (lcard_w + lcard_gap), dy + 22 + row * 32, lcard_w, 30);
        }
        let callin_card_rects = [(Rect::new(0, 0, 0, 0), 0u8); 8];
        let callin_card_cnt = 0;

        let group_pills = [Rect::new(0, 0, 0, 0); 10];
        let btn_platoon_wave = Rect::new(0, 0, 0, 0);
        let action_pills = [(Rect::new(0, 0, 0, 0), ActionId::Stop); MAX_HUD_ACTION_PILLS];
        let action_pill_cnt = 0;

        // Pre-game Deploy Launch button centered top of viewport
        let btn_launch_battle = Rect::new((w - 376).max(16) / 2, map_y0 + 10, 376.min(w - 16), 28);

        // Launch Overlay centered dynamically inside viewport (with Faction/Army Selectors + AI Difficulty + Armory CTA!)
        let lcw = 816.min(w - 24);
        let lch = 532.min(view_h - 10);
        let lcx = (w - lcw) / 2;
        let lcy = map_y0 + (view_h - lch) / 2;
        let launch_card = Rect::new(lcx, lcy, lcw, lch);

        let l_compact = lch < 490;
        let launch_btn_video  = Rect::new(lcx + lcw - 88, lcy + 12, 74, 22);
        let launch_btn_keys   = Rect::new(launch_btn_video.x - 74, lcy + 12, 68, 22);
        let launch_btn_armory = Rect::new(launch_btn_keys.x - 134, lcy + 12, 128, 22);

        let map_y = if l_compact { lcy + 44 } else { lcy + 62 };
        let map_h = if l_compact { 26 } else { 32 };
        let map_tab_w = (lcw - 48) / 3;
        let launch_map_tabs = [
            Rect::new(lcx + 16, map_y, map_tab_w, map_h),
            Rect::new(lcx + 24 + map_tab_w, map_y, map_tab_w, map_h),
            Rect::new(lcx + 32 + map_tab_w * 2, map_y, map_tab_w, map_h),
        ];

        // Side-by-side Blue Force & Red Force Faction + Saved Army panels
        let fac_y = if l_compact { map_y + map_h + 6 } else { map_y + map_h + 18 };
        let fac_h = if l_compact { 84 } else { 112 };
        let panel_w = (lcw - 44) / 2;
        let launch_blue_panel = Rect::new(lcx + 16, fac_y, panel_w, fac_h);
        let launch_red_panel  = Rect::new(lcx + 28 + panel_w, fac_y, panel_w, fac_h);

        let make_fac_controls = |p: Rect| -> ([Rect; 3], Rect, Rect, Rect) {
            let fy = if l_compact { p.y + 16 } else { p.y + 20 };
            let fh = if l_compact { 18 } else { 22 };
            let bw = (p.w - 16 - 8) / 3;
            let fbtns = [
                Rect::new(p.x + 8, fy, bw, fh),
                Rect::new(p.x + 12 + bw, fy, bw, fh),
                Rect::new(p.x + 16 + bw * 2, fy, bw, fh),
            ];
            let ay = fy + fh + 4;
            let ah = if l_compact { 20 } else { 22 };
            let prev = Rect::new(p.x + 8, ay, 22, ah);
            let next = Rect::new(p.x + p.w - 30, ay, 22, ah);
            let abox = Rect::new(prev.x + prev.w + 4, ay, (next.x - (prev.x + prev.w + 8)).max(40), ah);
            (fbtns, prev, next, abox)
        };
        let (launch_blue_fac_btns, launch_blue_army_prev, launch_blue_army_next, launch_blue_army_box) =
            make_fac_controls(launch_blue_panel);
        let (launch_red_fac_btns, launch_red_army_prev, launch_red_army_next, launch_red_army_box) =
            make_fac_controls(launch_red_panel);

        // AI Commander Difficulty Selector Strip (4 tiers: EASY | MEDIUM | HARD | BRUTAL)
        let diff_y = if l_compact { fac_y + fac_h + 6 } else { fac_y + fac_h + 16 };
        let diff_h = if l_compact { 22 } else { 30 };
        let diff_gap = 6;
        let diff_w = (lcw - 32 - diff_gap * 3) / 4;
        let launch_diff_btns = [
            Rect::new(lcx + 16, diff_y, diff_w, diff_h),
            Rect::new(lcx + 16 + (diff_w + diff_gap), diff_y, diff_w, diff_h),
            Rect::new(lcx + 16 + (diff_w + diff_gap) * 2, diff_y, diff_w, diff_h),
            Rect::new(lcx + 16 + (diff_w + diff_gap) * 3, diff_y, lcx + lcw - 16 - (lcx + 16 + (diff_w + diff_gap) * 3), diff_h),
        ];

        let mode_y0 = if l_compact { diff_y + diff_h + 6 } else { diff_y + diff_h + 16 };
        let mode_gap = if l_compact { 6 } else { 10 };
        let footer_reserve = if l_compact { 26 } else { 42 };
        let avail_h = (lcy + lch - footer_reserve - mode_y0).max(94);
        let toggle_h = ((avail_h - mode_gap) * 56 / 100).clamp(48, 76);
        let start_h = (avail_h - toggle_h - mode_gap).clamp(38, 60);
        let mw = panel_w;
        let launch_match_type_btns = [
            Rect::new(lcx + 16, mode_y0, mw, toggle_h),
            Rect::new(lcx + 28 + mw, mode_y0, mw, toggle_h),
        ];
        let launch_start_btn = Rect::new(lcx + 16, mode_y0 + toggle_h + mode_gap, lcw - 32, start_h);

        let armory = ArmoryLayout::compute(w, h);

        // [VIDEO] Display & Resolution Modal centered cleanly!
        let vcw = 540.min(w - 24);
        let vch = 296.min(view_h - 16);
        let vcx = (w - vcw) / 2;
        let vcy = map_y0 + (view_h - vch) / 2;
        let video_card = Rect::new(vcx, vcy, vcw, vch);

        let rbw = (vcw - 48 - 16) / 5;
        let mut video_res_btns = [Rect::new(0, 0, 0, 0); 5];
        for (i, btn) in video_res_btns.iter_mut().enumerate() {
            *btn = Rect::new(vcx + 20 + (i as i32) * (rbw + 5), vcy + 78, rbw, 26);
        }
        let sbw = (vcw - 48 - 10) / 3;
        let mut video_scale_btns = [Rect::new(0, 0, 0, 0); 3];
        for (i, btn) in video_scale_btns.iter_mut().enumerate() {
            *btn = Rect::new(vcx + 20 + (i as i32) * (sbw + 5), vcy + 132, sbw, 26);
        }
        let fbw = (vcw - 48 - 15) / 4;
        let video_fit_btns = [
            Rect::new(vcx + 20, vcy + 186, fbw, 26),
            Rect::new(vcx + 25 + fbw, vcy + 186, fbw, 26),
        ];
        let video_fullscreen_btn = Rect::new(vcx + 30 + fbw * 2, vcy + 186, fbw, 26);
        let video_edgepan_btn    = Rect::new(vcx + 35 + fbw * 3, vcy + 186, fbw, 26);
        let video_close_btn      = Rect::new(vcx + (vcw - 140) / 2, vcy + vch - 38, 140, 26);

        // [KEYS] Keyboard & Mouse Reference Overlay centered cleanly!
        let kcw = 684.min(w - 24);
        let kch = 358.min(view_h - 16);
        let kcx = (w - kcw) / 2;
        let kcy = map_y0 + (view_h - kch) / 2;
        let keys_card = Rect::new(kcx, kcy, kcw, kch);
        let keys_close_btn = Rect::new(kcx + (kcw - 156) / 2, kcy + kch - 34, 156, 24);

        // Victory / Defeat End-Game Card centered cleanly!
        let ecw = 508.min(w - 24);
        let ech = 264.min(view_h - 16);
        let ecx = (w - ecw) / 2;
        let ecy = map_y0 + (view_h - ech) / 2;
        let end_card = Rect::new(ecx, ecy, ecw, ech);
        let ebw = (ecw - 48 - 16) / 3;
        let btn_end_replay  = Rect::new(ecx + 24, ecy + ech - 38, ebw, 26);
        let btn_end_rematch = Rect::new(ecx + 32 + ebw, ecy + ech - 38, ebw, 26);
        let btn_end_menu    = Rect::new(ecx + 40 + ebw * 2, ecy + ech - 38, ebw, 26);

        Self {
            fb_w: w, fb_h: h, map_y0, map_y1, view_w, view_h, replay_y0, replay_y1, dock_y0,
            btn_pause, btn_replay, btn_speed, tick_text_x, scrub_rect,
            btn_los, btn_fog,
            btn_music, btn_mute, btn_keys, btn_video, btn_save, btn_load, btn_menu,
            inspector_rect, deck_rect, deck_btns, tab_btns, callin_card_rects, callin_card_cnt,
            btn_formation, controls_rect, minimap_rect,
            group_pills, btn_platoon_wave, action_pills, action_pill_cnt,
            hud_block_rects: [Rect::new(0, 0, 0, 0); 8],
            hud_block_cnt: 0,
            btn_launch_battle, launch_card, launch_map_tabs, launch_match_type_btns, launch_start_btn,
            launch_btn_armory, launch_btn_video, launch_btn_keys,
            launch_blue_panel, launch_red_panel,
            launch_blue_fac_btns, launch_red_fac_btns,
            launch_blue_army_prev, launch_blue_army_next, launch_blue_army_box,
            launch_red_army_prev, launch_red_army_next, launch_red_army_box,
            launch_diff_btns,
            armory,
            video_card, video_res_btns, video_scale_btns, video_fit_btns,
            video_fullscreen_btn, video_edgepan_btn, video_close_btn,
            keys_card, keys_close_btn,
            end_card, btn_end_replay, btn_end_rematch, btn_end_menu,
        }
    }

    #[inline]
    pub fn action_pill_rect(&self, id: ActionId) -> Option<Rect> {
        for &(r, aid) in &self.action_pills[..self.action_pill_cnt] {
            if aid == id {
                return Some(r);
            }
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AbilityMode {
    None,
    Action(ActionId),
    Spawn(u8),
    SpawnCard(u8),
    SpawnPlatoon(u8),
}

impl AbilityMode {
    #[inline]
    pub fn armed_action(self) -> Option<ActionId> {
        match self {
            Self::Action(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmoryAction {
    None,
    BackToMenu,
    SelectFaction(u8),
    PrevArmy,
    NextArmy,
    NewArmy,
    SaveArmy,
    CloneArmy,
    DeleteArmy,
    SelectDeckCard(usize),
    RemoveDeckCard(usize),
    DuplicateSelectedCard,
    SetSelectedVet(u8),
    SetSelectedTransport(u8),
    OpenPicker(u8),
    ClosePicker,
    PickerPageStep(i8),
    PickerSelectUnit(u8),
    PickerSetVet(u8),
    PickerSetTransport(u8),
    PickerSetPlatoon(u8),
    PickerAddCard,
    SetViewPlatoon(bool),
    TogglePlatoonPage,
    CyclePlatoonFormation(u8),
    SetSelectedPlatoon(u8),
    LaunchWithDeck,
    LaunchWithRedDeck,
}

#[derive(Clone, Debug)]
pub struct ArmoryUiState {
    pub saved_armies: Vec<ArmyDeck>,
    pub active_deck: ArmyDeck,
    pub active_army_idx: usize,
    pub preview_expansion: Option<u8>,
    pub selected_card_idx: Option<usize>,
    pub inspected_unit: u8,
    pub picker_tab: Option<u8>,
    pub picker_page: usize,
    pub picker_unit: u8,
    pub picker_vet: u8,
    pub picker_transport: u8,
    pub picker_platoon: u8,
    pub platoon_view: bool,
    pub platoon_page: u8,
    pub turntable_frame: u32,
    pub status_msg: String,
    pub status_col: u32,
    // Launch menu selected Blue & Red factions and saved army indices (within that faction's armies!)
    pub blue_faction: u8,
    pub blue_army_idx: usize,
    pub red_faction: u8,
    pub red_army_idx: usize,
    // Studio Armory additions: Trait Filter, Inline Army/Platoon Renaming, NO1 Deck Code Modal!
    pub picker_trait_filter: u8,
    pub editing_army_name: bool,
    pub editing_platoon: Option<usize>,
    pub show_code_modal: bool,
    pub code_input_buf: String,
    pub extra_hits: Vec<(Rect, ArmoryExtraAction)>,
}

impl Default for ArmoryUiState {
    fn default() -> Self {
        Self::new()
    }
}

impl ArmoryUiState {
    pub fn new() -> Self {
        let saved_armies = load_all_armies();
        let active_idx = saved_armies
            .iter()
            .position(|d| d.faction == FACTION_AEGIS)
            .unwrap_or(0);
        let active_deck = saved_armies
            .get(active_idx)
            .cloned()
            .unwrap_or_else(|| ArmyDeck::starter_deck(FACTION_AEGIS));
        let inspected_unit = active_deck
            .cards
            .first()
            .map(|c| c.unit_type)
            .unwrap_or(UTYPE_WALKER);
        let selected_card_idx = if active_deck.cards.is_empty() { None } else { Some(0) };
        Self {
            saved_armies,
            active_deck,
            active_army_idx: active_idx,
            preview_expansion: None,
            selected_card_idx,
            inspected_unit,
            picker_tab: None,
            picker_page: 0,
            picker_unit: 0,
            picker_vet: 1,
            picker_transport: NO_TRANSPORT,
            picker_platoon: 0,
            platoon_view: true,
            platoon_page: 0,
            turntable_frame: 24,
            status_msg: String::new(),
            status_col: 0x4ade80,
            blue_faction: FACTION_AEGIS,
            blue_army_idx: 0,
            red_faction: FACTION_FERRUM,
            red_army_idx: 0,
            picker_trait_filter: 0,
            editing_army_name: false,
            editing_platoon: None,
            show_code_modal: false,
            code_input_buf: String::new(),
            extra_hits: Vec::with_capacity(32),
        }
    }

    pub fn hit_extra(&self, fx: i32, fy: i32) -> ArmoryExtraAction {
        for &(r, act) in self.extra_hits.iter().rev() {
            if r.contains(fx, fy) {
                return act;
            }
        }
        ArmoryExtraAction::None
    }

    pub fn refresh_from_disk(&mut self) {
        let cur_name = self.active_deck.name.clone();
        let cur_fac = self.active_deck.faction;
        self.saved_armies = load_all_armies();
        if let Some(idx) = self.saved_armies.iter().position(|d| d.name == cur_name && d.faction == cur_fac) {
            self.active_army_idx = idx;
        }
        self.clamp_launch_indices();
    }

    pub fn armies_for_faction(&self, faction: u8) -> Vec<usize> {
        self.saved_armies
            .iter()
            .enumerate()
            .filter(|(_, d)| d.faction == faction)
            .map(|(i, _)| i)
            .collect()
    }

    pub fn clamp_launch_indices(&mut self) {
        let bc = self.armies_for_faction(self.blue_faction).len().max(1);
        self.blue_army_idx %= bc;
        let rc = self.armies_for_faction(self.red_faction).len().max(1);
        self.red_army_idx %= rc;
    }

    pub fn launch_deck_for(&self, team: u8) -> ArmyDeck {
        let (fac, rel_idx) = if team == 0 {
            (self.blue_faction, self.blue_army_idx)
        } else {
            (self.red_faction, self.red_army_idx)
        };
        let list = self.armies_for_faction(fac);
        if let Some(&global_idx) = list.get(rel_idx % list.len().max(1))
            && let Some(d) = self.saved_armies.get(global_idx)
        {
            return d.clone();
        }
        ArmyDeck::starter_deck(fac)
    }

    pub fn set_launch_faction(&mut self, team: u8, fac: u8) {
        let f = fac.min((NUM_LAUNCH_FACTIONS - 1) as u8);
        if team == 0 {
            self.blue_faction = f;
            self.blue_army_idx = 0;
        } else {
            self.red_faction = f;
            self.red_army_idx = 0;
        }
        self.clamp_launch_indices();
    }

    pub fn cycle_launch_army(&mut self, team: u8, delta: isize) {
        let fac = if team == 0 { self.blue_faction } else { self.red_faction };
        let cnt = self.armies_for_faction(fac).len().max(1) as isize;
        if team == 0 {
            self.blue_army_idx = ((self.blue_army_idx as isize + delta).rem_euclid(cnt)) as usize;
        } else {
            self.red_army_idx = ((self.red_army_idx as isize + delta).rem_euclid(cnt)) as usize;
        }
    }

    pub fn open_for_launch_team(&mut self, team: u8) {
        self.preview_expansion = None;
        self.picker_tab = None;
        let (fac, rel_idx) = if team == 0 {
            (self.blue_faction, self.blue_army_idx)
        } else {
            (self.red_faction, self.red_army_idx)
        };
        let list = self.armies_for_faction(fac);
        if let Some(&global_idx) = list.get(rel_idx % list.len().max(1))
            && let Some(d) = self.saved_armies.get(global_idx)
        {
            self.active_army_idx = global_idx;
            self.active_deck = d.clone();
            self.selected_card_idx = if self.active_deck.cards.is_empty() { None } else { Some(0) };
            self.inspected_unit = self.active_deck.cards.first().map(|c| c.unit_type).unwrap_or(UTYPE_WALKER);
            return;
        }
        self.select_faction(fac);
    }

    pub fn select_faction(&mut self, fac: u8) {
        if (fac as usize) >= NUM_LAUNCH_FACTIONS {
            self.preview_expansion = Some(fac.min((NUM_FACTIONS_TOTAL - 1) as u8));
            self.picker_tab = None;
            return;
        }
        self.preview_expansion = None;
        self.picker_tab = None;
        let list = self.armies_for_faction(fac);
        if let Some(&idx) = list.first() {
            self.active_army_idx = idx;
            self.active_deck = self.saved_armies[idx].clone();
        } else {
            self.active_deck = ArmyDeck::starter_deck(fac);
        }
        self.selected_card_idx = if self.active_deck.cards.is_empty() { None } else { Some(0) };
        self.inspected_unit = self.active_deck.cards.first().map(|c| c.unit_type).unwrap_or_else(|| {
            faction_units_in_tab(fac, TAB_LOG).first().copied().unwrap_or(0)
        });
        self.status_msg.clear();
    }

    pub fn open_picker(&mut self, tab: u8) {
        let t = tab % (NUM_TABS as u8);
        self.preview_expansion = None;
        self.picker_tab = Some(t);
        let units = faction_units_in_tab(self.active_deck.faction, t);
        let (pick_idx, pick) = units
            .iter()
            .copied()
            .enumerate()
            .find(|&(_, ut)| self.active_deck.unit_card_count(ut) < UNIT_DEFS[ut as usize].max_cards)
            .or_else(|| units.first().copied().map(|u| (0, u)))
            .unwrap_or((0, 0));
        self.picker_page = pick_idx / 12;
        self.select_picker_unit(pick);
    }

    pub fn select_picker_unit(&mut self, ut: u8) {
        let uid = (ut as usize).min(NUM_UNIT_TYPES - 1) as u8;
        self.picker_unit = uid;
        self.inspected_unit = uid;
        self.picker_vet = ArmyDeck::default_vet_for(uid);
        self.picker_transport = NO_TRANSPORT;
        self.picker_platoon = default_platoon_for_unit(uid);
    }

    pub fn sync_active_back_to_list(&mut self) {
        if self.active_army_idx < self.saved_armies.len()
            && self.saved_armies[self.active_army_idx].faction == self.active_deck.faction
        {
            self.saved_armies[self.active_army_idx] = self.active_deck.clone();
        }
    }
}

#[derive(Clone, Copy)]
pub struct UnitCardVisual {
    pub unit_type: u8,
    pub vet: u8,
    pub transport_type: u8,
    pub avail_rem: u8,
    pub avail_max: u8,
    pub show_ratio: bool,
    pub deploy_cost: i32,
    pub selected: bool,
    pub hovered: bool,
    pub disabled: bool,
    pub compact: bool,
    pub badge_right: Option<(u8, u8)>,
    pub platoon_badge: Option<u8>,
    pub hotkey_idx: Option<u8>,
    pub team: u8,
}

#[inline]
pub fn affinity_badge(aff: u8) -> (&'static str, u32, u32) {
    match aff {
        AFFINITY_WOODS => ("WDS", 0x4ade80, 0x0b2919),
        AFFINITY_URBAN => ("URB", 0xf59e0b, 0x2b1d08),
        AFFINITY_OPEN  => ("OPN", 0x38bdf8, 0x0b2236),
        AFFINITY_AMP   => ("AMP", 0x2dd4bf, 0x0a2926),
        _              => ("ALL", 0x94a3b8, 0x161f2e),
    }
}

pub fn affinity_explanation(aff: u8) -> &'static str {
    match aff {
        AFFINITY_WOODS => "WOODS: +25% SPD, +35% STEALTH, +20% ACC IN TREES",
        AFFINITY_URBAN => "URBAN: +25% CQB DMG & +30% SUPP IN TOWNS/BLDGS",
        AFFINITY_OPEN  => "OPEN: +15% STAND-OFF RNG/ACC | WEAK IN WOODS",
        AFFINITY_AMP   => "AMPHIB: CROSSES DEEP RIVERS & FORDS DIRECTLY",
        _              => "ALL-TERRAIN: BALANCED ACROSS BIOMES & ROADS",
    }
}

pub fn domain_badge(domain: u8) -> (&'static str, u32) {
    match domain {
        TARGET_AIR  => ("AIR",  0x38bdf8),
        TARGET_BOTH => ("BOTH", 0x4ade80),
        TARGET_SEAD => ("SEAD", 0xf43f5e),
        _           => ("GND",  0x94a3b8),
    }
}

pub fn dmg_family_label(fam: u8) -> &'static str {
    match fam {
        DMG_SMALL_ARMS  => "SMALL ARMS",
        DMG_AUTOCANNON  => "AUTOCANNON",
        DMG_KINETIC_AP  => "KINETIC AP",
        DMG_HEAT_AT     => "HEAT / ATGM",
        DMG_HE_BLAST    => "HE BLAST",
        DMG_EMP_PHASE   => "EMP / PHASE",
        DMG_AA_FLAK     => "AA FLAK",
        DMG_THERMOBARIC => "THERMOBARIC",
        DMG_NEURO_TOXIN => "NEURO-TOXIN",
        DMG_SEAD_ARM    => "SEAD ARM",
        _               => "ORDNANCE",
    }
}

pub fn collect_trait_chips(traits: u32) -> ([(&'static str, u32); 6], usize) {
    const TABLE: [(u32, &str, u32); 23] = [
        (TRAIT_SEAD,           "SEAD", 0xf43f5e),
        (TRAIT_RADAR_AA,       "RDR",  0x38bdf8),
        (TRAIT_SUBTERRANEAN,   "SUB",  0xfb923c),
        (TRAIT_INDIRECT_ARTY,  "IND",  0xfacc15),
        (TRAIT_SMOKE_ARTY,     "SMK",  0xcbd5e1),
        (TRAIT_ERA,            "ERA",  0xfacc15),
        (TRAIT_THERMOBARIC,    "THM",  0xf97316),
        (TRAIT_NEURO_TOXIN,    "TOX",  0xa855f7),
        (TRAIT_TERROR_AURA,    "TRR",  0xe879f9),
        (TRAIT_OVERSEER,       "OVS",  0xfbbf24),
        (TRAIT_EXPENDABLE,     "EXP",  0xf87171),
        (TRAIT_SALVAGE,        "SLV",  0x34d399),
        (TRAIT_GSR,            "GSR",  0x22d3ee),
        (TRAIT_EW_JAMMER,      "ECM",  0xf472b6),
        (TRAIT_SNIPER,         "SNP",  0xa78bfa),
        (TRAIT_SPECIAL_FORCES, "SF",   0x67e8f9),
        (TRAIT_FORWARD_DEPLOY, "FWD",  0x4ade80),
        (TRAIT_SHOCK,          "SHK",  0xfb923c),
        (TRAIT_STABILIZED,     "STB",  0x38bdf8),
        (TRAIT_RESOLUTE,       "RSL",  0x93c5fd),
        (TRAIT_SECURITY,       "SEC",  0x94a3b8),
        (TRAIT_AMPHIBIOUS,     "AMP",  0x2dd4bf),
        (TRAIT_AIRBORNE_VTL,   "VTL",  0x38bdf8),
    ];
    let mut out = [("", 0u32); 6];
    let mut n = 0usize;
    for &(bit, lbl, col) in &TABLE {
        if (traits & bit) != 0 && n < out.len() {
            out[n] = (lbl, col);
            n += 1;
        }
    }
    (out, n)
}

#[inline]
pub fn transport_micro_tag(trn_ut: u8) -> Option<(&'static str, u32)> {
    if trn_ut == NO_TRANSPORT || (trn_ut as usize) >= NUM_UNIT_TYPES {
        return None;
    }
    let def = &UNIT_DEFS[trn_ut as usize];
    let tag = match trn_ut {
        98  => ("+STRK", 0x38bdf8),
        128 => ("+CARP", 0xd946ef),
        _ => match def.chassis_kind {
            CHASSIS_VEH_DRILL => ("+DRL", 0xfb923c),
            CHASSIS_VEH_IFV   => ("+IFV", 0xfacc15),
            CHASSIS_VEH_SCOUT => ("+BGY", 0xe879f9),
            CHASSIS_VEH_HOVER => ("+HVR", 0xe879f9),
            _                 => ("+APC", 0x34d399),
        },
    };
    Some(tag)
}

#[inline]
pub fn vet_stars(vet: u8) -> &'static str {
    match vet {
        1 => "*",
        2 => "**",
        3.. => "***",
        _ => "",
    }
}

#[inline]
fn clip_str(s: &str, max_chars: usize) -> &str {
    if s.len() <= max_chars {
        s
    } else {
        &s[..max_chars]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RmbFormationPreview {
    pub anchor_wx: i32,
    pub anchor_wy: i32,
    pub cur_wx: i32,
    pub cur_wy: i32,
    pub start_fb_x: i32,
    pub start_fb_y: i32,
    pub facing256: i16,
    pub dragged: bool,
    pub queue_order: bool,
}

pub fn formation_label(shape: u8) -> &'static str {
    match shape {
        FORM_LINE => "LINE",
        FORM_WEDGE => "WEDGE",
        FORM_COLUMN => "COL",
        FORM_SPREAD => "SPREAD",
        FORM_PRESERVE => "KEEP",
        _ => "AUTO",
    }
}

pub fn next_formation(shape: u8) -> u8 {
    match shape {
        FORM_PRESERVE => FORM_LINE,
        FORM_LINE => FORM_WEDGE,
        FORM_WEDGE => FORM_COLUMN,
        FORM_COLUMN => FORM_SPREAD,
        _ => FORM_PRESERVE,
    }
}

struct Particle {
    wx: f32, wy: f32, wz: f32,
    vwx: f32, vwy: f32, vwz: f32,
    r: f32, col: u32, life: i32, max_life: i32, ring: bool,
}
struct Beam {
    wx0: i32, wy0: i32, wz0: i32,
    wx1: i32, wy1: i32, wz1: i32,
    col: u32, life: i32, max_life: i32,
}
struct FloatTxt {
    wx: i32, wy: i32, wz: f32, text: &'static str, col: u32, life: i32,
}

#[derive(Clone, Copy)]
struct RibbonStyle {
    core_r: f32,
    core_aa: f32,
    core_alpha: u32,
    outer_dark_r: f32,
    outer_dark_alpha: u32,
    inner_glow_w: f32,
    inner_glow_alpha: u32,
    outer_col_r: f32,
    outer_col: u32,
    outer_col_alpha: u32,
    inner_col_override: Option<u32>,
    dash_period: f32,
    dash_duty: f32,
}

#[derive(Clone, Copy)]
enum RenderKind {
    Prop { sx: f32, sy: f32, prop_idx: u8, alpha: u8 },
    Building { sx: f32, sy: f32, prop_slot: u16, alpha: u8 },
    Unit { idx: u16 },
    Soldier { unit_idx: u16, member: u8 },
    Wreck { idx: u16 },
    DroidCorpse { idx: u16 },
    AirWreck { idx: u16 },
    Fire { idx: u16 },
}

const MAX_DROID_CORPSES: usize = 320;
const MAX_CRASHED_AIR: usize = 64;

#[derive(Clone, Copy)]
struct DroidCorpse {
    wx: i32,
    wy: i32,
    heading: i16,
    unit_type: u8,
    team: u8,
    pose: u8,      // 0=supine, 1=face-down curled, 2=blast-torn split
    spark_ttl: u8, // brief short-circuit spark flicker on freshly downed droids
}

#[derive(Clone, Copy)]
struct CrashedAirWreck {
    wx: f32,
    wy: f32,
    vx: f32,
    vy: f32,
    heading: i16,
    unit_type: u8,
    team: u8,
    variant: u8,   // 0=nose-dived wing-snapped, 1=belly-crushed, 2=inverted
    fall_t: f32,   // 0.0 (airborne plunge) -> 1.0 (impacted & resting on ground)
    burn_ttl: i16, // brief crash fire/smoke duration after impact
    sunken: bool,
}

#[derive(Clone, Copy)]
struct SquadMember {
    wx: f32,
    wy: f32,
    vx: f32,
    vy: f32,
    /// Persistent world-space lane offset relative to squad centroid — NEVER rotated rigidly
    /// by `u_heading` so turning squads pivot & advance independently instead of orbiting in a circle!
    home_ox: f32,
    home_oy: f32,
    heading: i16,
    moving: bool,
    inited: bool,
    /// Cumulative world-px ground distance traveled -> 1:1 zero-slip distance-driven leg stride!
    walk_dist: f32,
    /// Per-soldier individual firing recoil timer (60 Hz FX frames; >0 shows recoil ONLY on this trooper!)
    fire_timer: u8,
}

impl Default for SquadMember {
    fn default() -> Self {
        Self {
            wx: 0.0, wy: 0.0, vx: 0.0, vy: 0.0,
            home_ox: 0.0, home_oy: 0.0,
            heading: 0, moving: false, inited: false,
            walk_dist: 0.0, fire_timer: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct PendingSoldierShot {
    unit_idx: usize,
    member_idx: usize,
    unit_type: u8,
    dmg_fam: u8,
    tx: i32,
    ty: i32,
    tz: i32,
    ez0: i32,
    delay_fx: i32,
    variant: u8,
}

#[derive(Clone, Copy)]
struct DepthItem {
    /// Exact drawn ground-plane isometric depth `wx + wy` (world px).
    depth: i32,
    /// Deterministic total tie-breaker: `((wx - wy) << 12) + (kind_rank << 8) + (sub_id & 0xFF)`.
    /// Guarantees ZERO unstable-sort z-order flipping on pan, zoom, or capture state changes!
    tie: i32,
    /// Exact 2D axis-aligned ground footprint `[x0, x1] x [y0, y1]` in world px for isometric
    /// topological resolution of rectangular buildings, 2-tile walls/sandbags/fences & railcars.
    x0: i16,
    y0: i16,
    x1: i16,
    y1: i16,
    y_min: i16,
    y_max: i16,
    kind: RenderKind,
}

#[inline(always)]
fn depth_tie_key(wx: i32, wy: i32, kind_rank: u8, sub_id: usize) -> i32 {
    ((wx - wy) << 12) + ((kind_rank as i32) << 8) + ((sub_id as i32) & 0xFF)
}

/// True iff non-overlapping 2D ground AABB `a` lies strictly behind `b` in 2:1 isometric `(+, +)` view.
#[inline(always)]
fn iso_strictly_behind(a: &DepthItem, b: &DepthItem) -> bool {
    let sep_x = a.x1 <= b.x0;
    let sep_y = a.y1 <= b.y0;
    let rev_x = b.x1 <= a.x0;
    let rev_y = b.y1 <= a.y0;
    (sep_x || sep_y) && !(rev_x || rev_y)
}

/// 100% deterministic isometric painter's sort:
///   1. Sorts by `(depth, tie)` — strictly total order so equal-depth props/trees/buildings NEVER flip.
///   2. Fast-checks non-square AABBs (rectangular buildings, 2-tile walls/sandbags/fences, railcars)
///      for strict isometric occlusions that disagree with center `wx + wy`; when any exist, runs a
///      cycle-safe priority-queue Kahn's topological sort using flat CSR storage (zero per-node allocs).
fn sort_depth_list(items: &mut Vec<DepthItem>) {
    items.sort_unstable_by_key(|d| (d.depth, d.tie));
    let n = items.len();
    if n < 2 {
        return;
    }

    const MAX_D_WIN: i32 = 72;
    let mut has_inversion = false;
    for i in 0..n {
        let a = &items[i];
        if (a.x1 - a.x0) == (a.y1 - a.y0) {
            continue;
        }
        let a_ix2 = (a.x0 as i32 + a.x1 as i32) - (a.y0 as i32 + a.y1 as i32);
        let mut j = i + 1;
        while j < n && items[j].depth - a.depth <= MAX_D_WIN {
            let b = &items[j];
            if a.y_min <= b.y_max && b.y_min <= a.y_max {
                let b_ix2 = (b.x0 as i32 + b.x1 as i32) - (b.y0 as i32 + b.y1 as i32);
                if (a_ix2 - b_ix2).abs() <= 480 && iso_strictly_behind(b, a) {
                    has_inversion = true;
                    break;
                }
            }
            j += 1;
        }
        if has_inversion {
            break;
        }
        let mut j = i;
        while j > 0 {
            j -= 1;
            let b = &items[j];
            if a.depth - b.depth > MAX_D_WIN {
                break;
            }
            if a.y_min <= b.y_max && b.y_min <= a.y_max {
                let b_ix2 = (b.x0 as i32 + b.x1 as i32) - (b.y0 as i32 + b.y1 as i32);
                if (a_ix2 - b_ix2).abs() <= 480 && iso_strictly_behind(a, b) {
                    has_inversion = true;
                    break;
                }
            }
        }
        if has_inversion {
            break;
        }
    }
    if !has_inversion {
        return;
    }

    // Flat linked-list adjacency (ZERO per-node heap allocations!)
    let mut indeg = vec![0u32; n];
    let mut head = vec![u32::MAX; n];
    let mut edge_to: Vec<u32> = Vec::with_capacity(n * 2);
    let mut edge_next: Vec<u32> = Vec::with_capacity(n * 2);

    for i in 0..n {
        let a = &items[i];
        let a_ix2 = (a.x0 as i32 + a.x1 as i32) - (a.y0 as i32 + a.y1 as i32);
        let mut j = i + 1;
        while j < n && items[j].depth - a.depth <= MAX_D_WIN {
            let b = &items[j];
            if a.y_min <= b.y_max && b.y_min <= a.y_max {
                let b_ix2 = (b.x0 as i32 + b.x1 as i32) - (b.y0 as i32 + b.y1 as i32);
                if (a_ix2 - b_ix2).abs() <= 480 {
                    if iso_strictly_behind(a, b) {
                        let e = edge_to.len() as u32;
                        edge_to.push(j as u32);
                        edge_next.push(head[i]);
                        head[i] = e;
                        indeg[j] += 1;
                    } else if iso_strictly_behind(b, a) {
                        let e = edge_to.len() as u32;
                        edge_to.push(i as u32);
                        edge_next.push(head[j]);
                        head[j] = e;
                        indeg[i] += 1;
                    }
                }
            }
            j += 1;
        }
    }

    let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<usize>> =
        std::collections::BinaryHeap::with_capacity(n);
    for (i, &deg) in indeg.iter().enumerate() {
        if deg == 0 {
            heap.push(std::cmp::Reverse(i));
        }
    }

    let mut out: Vec<DepthItem> = Vec::with_capacity(n);
    let mut emitted = vec![false; n];
    while let Some(std::cmp::Reverse(u)) = heap.pop() {
        emitted[u] = true;
        out.push(items[u]);
        let mut e = head[u];
        while e != u32::MAX {
            let v = edge_to[e as usize] as usize;
            indeg[v] -= 1;
            if indeg[v] == 0 {
                heap.push(std::cmp::Reverse(v));
            }
            e = edge_next[e as usize];
        }
    }
    if out.len() < n {
        for i in 0..n {
            if !emitted[i] {
                out.push(items[i]);
            }
        }
    }
    *items = out;
}

const FOV_RAYS: usize = 128;

#[derive(Clone, Copy)]
struct FovRayCache {
    unit_id: usize,
    map_id: i32,
    is_air: bool,
    ox: i32,
    oy: i32,
    base_ez: i32,
    obs_el: u8,
    obs_bldg: i16,
    max_r: i32,
    terrain_ver: i32,
    smoke_alive: i32,
    smoke_hash: u64,
    vis_r: i32,
    eff_rng: i32,
    cov_r: i32,
    facing_256: i32,
    origin_fb: (i32, i32),
    clear_d: [i32; FOV_RAYS],
    fov_pts: [(i32, i32); FOV_RAYS],
    rng_pts: [(i32, i32); FOV_RAYS],
    clr_rng_pts: [(i32, i32); FOV_RAYS],
    in_cone: [bool; FOV_RAYS],
}

#[derive(Clone, Copy)]
struct AlphaTri {
    p0: (i32, i32),
    p1: (i32, i32),
    p2: (i32, i32),
    col: u32,
    alpha: u32,
    y_min: i16,
    y_max: i16,
}

#[derive(Clone, Copy)]
struct PreparedRibbonStyle {
    core_r: f32,
    core_outer: f32,
    core_alpha_f: f32,
    inv_core_aa: f32,
    outer_dark_r: f32,
    outer_dark_alpha_f: f32,
    inv_dark_r: f32,
    inner_glow_w: f32,
    inner_glow_alpha_f: f32,
    inv_inner_w: f32,
    outer_col_r: f32,
    outer_col: u32,
    outer_col_alpha_f: f32,
    inv_outer_c: f32,
    pos_reach: f32,
    neg_reach: f32,
    pos_reach_sq: f32,
    neg_reach_sq: f32,
    max_reach: f32,
    use_dash: bool,
    dash_period: f32,
    inv_dash_period: f32,
    dash_on_len: f32,
}

impl PreparedRibbonStyle {
    fn from_style(s: RibbonStyle) -> Self {
        let core_outer = s.core_r + s.core_aa;
        let pos_reach = core_outer.max(s.inner_glow_w);
        let neg_reach = core_outer.max(s.outer_dark_r).max(s.outer_col_r);
        let max_reach = pos_reach.max(neg_reach);
        let use_dash = s.dash_period > 2.0;
        Self {
            core_r: s.core_r,
            core_outer,
            core_alpha_f: s.core_alpha as f32,
            inv_core_aa: if s.core_aa > 1e-4 { 1.0 / s.core_aa } else { 1.0 },
            outer_dark_r: s.outer_dark_r,
            outer_dark_alpha_f: s.outer_dark_alpha as f32,
            inv_dark_r: if s.outer_dark_r > 1e-4 { 1.0 / s.outer_dark_r } else { 0.0 },
            inner_glow_w: s.inner_glow_w,
            inner_glow_alpha_f: s.inner_glow_alpha as f32,
            inv_inner_w: if s.inner_glow_w > 1e-4 { 1.0 / s.inner_glow_w } else { 0.0 },
            outer_col_r: s.outer_col_r,
            outer_col: s.outer_col,
            outer_col_alpha_f: s.outer_col_alpha as f32,
            inv_outer_c: if s.outer_col_r > 1e-4 { 1.0 / s.outer_col_r } else { 0.0 },
            pos_reach,
            neg_reach,
            pos_reach_sq: pos_reach * pos_reach,
            neg_reach_sq: neg_reach * neg_reach,
            max_reach,
            use_dash,
            dash_period: s.dash_period,
            inv_dash_period: if use_dash { 1.0 / s.dash_period } else { 0.0 },
            dash_on_len: s.dash_period * s.dash_duty,
        }
    }
}

#[derive(Clone, Copy)]
struct PreparedRibbonSeg {
    x0: f32,
    y0: f32,
    dx: f32,
    dy: f32,
    len: f32,
    tx: f32,
    ty: f32,
    arc0: f32,
    m0x: f32,
    m0y: f32,
    m1x: f32,
    m1y: f32,
    has_prev: bool,
    has_next: bool,
    core_col: u32,
    inner_col: u32,
    style_idx: u8,
    y_min: i16,
    y_max: i16,
}

#[derive(Default)]
struct RibbonScratch {
    seg_dx: Vec<f32>,
    seg_dy: Vec<f32>,
    seg_len: Vec<f32>,
    seg_tx: Vec<f32>,
    seg_ty: Vec<f32>,
    seg_arc0: Vec<f32>,
    bisectors: Vec<(f32, f32)>,
    prepared: Vec<PreparedRibbonSeg>,
}

// ============================================================================
// Persistent Zero-Dependency Work-Stealing Worker Thread Pool
// Eliminates ~400us/frame OS pthread spawn/join overhead & balances dense
// combat strips dynamically across all CPU cores!
// ============================================================================

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct JobDesc {
    trampoline: fn(*const (), usize),
    data: *const (),
    n_jobs: usize,
}

struct PoolShared {
    job: UnsafeCell<JobDesc>,
    next_job: AtomicUsize,
    epoch: AtomicUsize,
    done_count: AtomicUsize,
    sleep_mtx: Mutex<usize>,
    wake_cv: Condvar,
    done_mtx: Mutex<()>,
    done_cv: Condvar,
}

// SAFETY: `job` is written exclusively under `RenderPool::dispatch_lock` while all workers
// are quiescent (`done_count == n_workers` from the previous epoch). Workers read `job`
// strictly after acquiring a new `epoch` and finish all reads before releasing `done_count`.
unsafe impl Sync for PoolShared {}
unsafe impl Send for PoolShared {}

struct RenderPool {
    n_workers: usize,
    dispatch_lock: Mutex<()>,
    shared: Arc<PoolShared>,
}

impl RenderPool {
    fn global() -> &'static Self {
        static POOL: OnceLock<RenderPool> = OnceLock::new();
        POOL.get_or_init(RenderPool::new)
    }

    fn new() -> Self {
        #[cfg(target_arch = "wasm32")]
        let n_workers = 0usize;
        #[cfg(not(target_arch = "wasm32"))]
        let n_workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 8)
            .saturating_sub(1);
        let shared = Arc::new(PoolShared {
            job: UnsafeCell::new(JobDesc {
                trampoline: |_, _| {},
                data: std::ptr::null(),
                n_jobs: 0,
            }),
            next_job: AtomicUsize::new(0),
            epoch: AtomicUsize::new(0),
            done_count: AtomicUsize::new(n_workers),
            sleep_mtx: Mutex::new(0),
            wake_cv: Condvar::new(),
            done_mtx: Mutex::new(()),
            done_cv: Condvar::new(),
        });

        #[cfg(not(target_arch = "wasm32"))]
        for wi in 0..n_workers {
            let sh = Arc::clone(&shared);
            let _ = std::thread::Builder::new()
                .name(format!("neon-rnd-{}", wi))
                .spawn(move || {
                    let mut my_epoch = 0usize;
                    loop {
                        // Brief hybrid spin for ultra-low inter-pass latency (~1-2us) during active frames,
                        // then park cleanly on Condvar (0% idle CPU between frames!).
                        let mut cur_ep = sh.epoch.load(Ordering::Acquire);
                        if cur_ep == my_epoch {
                            for _ in 0..250 {
                                std::hint::spin_loop();
                                cur_ep = sh.epoch.load(Ordering::Acquire);
                                if cur_ep != my_epoch {
                                    break;
                                }
                            }
                        }
                        if cur_ep == my_epoch {
                            let mut g = sh.sleep_mtx.lock().unwrap_or_else(|e| e.into_inner());
                            while *g == my_epoch {
                                g = sh.wake_cv.wait(g).unwrap_or_else(|e| e.into_inner());
                            }
                            cur_ep = sh.epoch.load(Ordering::Acquire);
                        }
                        my_epoch = cur_ep;

                        let (trampoline, data, n_jobs) = unsafe {
                            let j = &*sh.job.get();
                            (j.trampoline, j.data, j.n_jobs)
                        };
                        loop {
                            let idx = sh.next_job.fetch_add(1, Ordering::Relaxed);
                            if idx >= n_jobs {
                                break;
                            }
                            trampoline(data, idx);
                        }
                        let prev = sh.done_count.fetch_add(1, Ordering::AcqRel);
                        if prev + 1 == n_workers {
                            let _dg = sh.done_mtx.lock().unwrap_or_else(|e| e.into_inner());
                            sh.done_cv.notify_one();
                        }
                    }
                });
        }

        Self {
            n_workers,
            dispatch_lock: Mutex::new(()),
            shared,
        }
    }

    fn parallel_for<F>(&self, n_jobs: usize, f: F)
    where
        F: Fn(usize) + Sync,
    {
        if n_jobs <= 1 || self.n_workers == 0 {
            for i in 0..n_jobs {
                f(i);
            }
            return;
        }
        // If another thread (e.g., concurrent cargo test) currently holds the pool, execute inline!
        let Ok(_guard) = self.dispatch_lock.try_lock() else {
            for i in 0..n_jobs {
                f(i);
            }
            return;
        };

        fn call_fn<F: Fn(usize) + Sync>(ptr: *const (), idx: usize) {
            unsafe { (&*(ptr as *const F))(idx) }
        }

        let sh = &self.shared;
        unsafe {
            *sh.job.get() = JobDesc {
                trampoline: call_fn::<F>,
                data: (&f as *const F) as *const (),
                n_jobs,
            };
        }
        sh.next_job.store(0, Ordering::Relaxed);
        sh.done_count.store(0, Ordering::Relaxed);

        {
            let mut g = sh.sleep_mtx.lock().unwrap_or_else(|e| e.into_inner());
            let next_ep = g.wrapping_add(1);
            *g = next_ep;
            sh.epoch.store(next_ep, Ordering::Release);
            sh.wake_cv.notify_all();
        }

        // Main thread participates in dynamic work-stealing!
        loop {
            let idx = sh.next_job.fetch_add(1, Ordering::Relaxed);
            if idx >= n_jobs {
                break;
            }
            f(idx);
        }

        // Wait for all workers to finish before releasing stack borrow of `f`
        let nw = self.n_workers;
        for _ in 0..800 {
            if sh.done_count.load(Ordering::Acquire) == nw {
                return;
            }
            std::hint::spin_loop();
        }
        let mut dg = sh.done_mtx.lock().unwrap_or_else(|e| e.into_inner());
        while sh.done_count.load(Ordering::Acquire) < nw {
            dg = sh.done_cv.wait(dg).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Execute `f(strip_slice, strip_y0, strip_y1)` in parallel over disjoint horizontal framebuffer
/// strips using dynamic work-stealing across persistent worker threads.
/// `strip_slice` corresponds to rows `[strip_y0..strip_y1)` of `fb` (width `fb_w`).
pub(crate) fn parallel_strips<F>(
    fb: &mut [u32],
    fb_w: usize,
    y_start: usize,
    y_end: usize,
    n_strips: usize,
    f: F,
) where
    F: Fn(&mut [u32], usize, usize) + Sync,
{
    if fb_w == 0 || y_start >= y_end {
        return;
    }
    assert!(y_end * fb_w <= fb.len());
    let total_rows = y_end - y_start;
    let strips = n_strips.min(total_rows).max(1);
    if strips <= 1 {
        let slice = &mut fb[(y_start * fb_w)..(y_end * fb_w)];
        f(slice, y_start, y_end);
        return;
    }

    #[derive(Clone, Copy)]
    struct SendMutPtr(*mut u32);
    unsafe impl Send for SendMutPtr {}
    unsafe impl Sync for SendMutPtr {}
    impl SendMutPtr {
        #[inline(always)]
        fn ptr(self) -> *mut u32 { self.0 }
    }

    let base = SendMutPtr(fb.as_mut_ptr());
    RenderPool::global().parallel_for(strips, move |ci| {
        let sy0 = y_start + (ci * total_rows) / strips;
        let sy1 = y_start + ((ci + 1) * total_rows) / strips;
        if sy0 < sy1 {
            // SAFETY: Each `ci in 0..strips` is claimed by at most one thread via `next_job`,
            // partitioning `[y_start..y_end)` into strictly disjoint row slices inside `fb`.
            let slice = unsafe {
                std::slice::from_raw_parts_mut(base.ptr().add(sy0 * fb_w), (sy1 - sy0) * fb_w)
            };
            f(slice, sy0, sy1);
        }
    });
}

const SQUAD_OFFSETS: [&[(i32, i32)]; 5] = [
    &[(0, 0)],
    &[(-4, -3), (4, 3)],
    &[(0, -5), (-5, 4), (5, 4)],
    &[(-5, -4), (5, -4), (-5, 4), (5, 4)],
    &[(0, -6), (-6, -1), (6, -1), (-4, 5), (4, 5)],
];

/// SWAR Packed 2-Channel Alpha Blend (R+B simultaneously + G) — 100% bit-exact, 2x fewer multiplies!
#[inline(always)]
pub(crate) fn blend_alpha(dst: u32, src: u32, alpha: u32) -> u32 {
    let inv = 256 - alpha;
    let rb = (((dst & 0x00FF_00FF) * inv + (src & 0x00FF_00FF) * alpha) >> 8) & 0x00FF_00FF;
    let g = (((dst & 0x0000_FF00) * inv + (src & 0x0000_FF00) * alpha) >> 8) & 0x0000_FF00;
    rb | g
}

/// SWAR Pre-Scaled Constant-Color Alpha Blend (ONLY 2 multiplies per pixel — auto-vectorizes!)
#[inline(always)]
pub(crate) fn blend_alpha_prescaled(dst: u32, inv: u32, src_rb_a: u32, src_g_a: u32) -> u32 {
    let rb = (((dst & 0x00FF_00FF) * inv + src_rb_a) >> 8) & 0x00FF_00FF;
    let g = (((dst & 0x0000_FF00) * inv + src_g_a) >> 8) & 0x0000_FF00;
    rb | g
}

/// SWAR Packed Pure-Black Shadow Darkening (`src == 0`, `inv = 256 - alpha`) — 2 multiplies, 0 adds!
#[inline(always)]
fn blend_black(dst: u32, inv: u32) -> u32 {
    let rb = (((dst & 0x00FF_00FF) * inv) >> 8) & 0x00FF_00FF;
    let g = (((dst & 0x0000_FF00) * inv) >> 8) & 0x0000_FF00;
    rb | g
}

/// SWAR Branchless Saturating Additive Blend — 100% bit-exact, ZERO branches, ONLY 2 multiplies!
#[inline(always)]
pub(crate) fn blend_add(dst: u32, src: u32, alpha: u32) -> u32 {
    let add_rb = (((src & 0x00FF_00FF) * alpha) >> 8) & 0x00FF_00FF;
    let add_g = (((src & 0x0000_FF00) * alpha) >> 8) & 0x0000_FF00;
    let sum_rb = (dst & 0x00FF_00FF) + add_rb;
    let ov_rb = sum_rb & 0x0100_0100;
    let sat_rb = (sum_rb | (ov_rb - (ov_rb >> 8))) & 0x00FF_00FF;
    let sum_g = (dst & 0x0000_FF00) + add_g;
    let ov_g = sum_g & 0x0001_0000;
    let sat_g = (sum_g | (ov_g - (ov_g >> 8))) & 0x0000_FF00;
    sat_rb | sat_g
}

pub struct AudioHudState {
    pub muted: bool,
    pub music_on: bool,
    pub active_voices: u32,
}

impl Default for AudioHudState {
    fn default() -> Self {
        Self { muted: false, music_on: true, active_voices: 0 }
    }
}

pub struct PixelRenderer {
    pub fb_w: usize,
    pub fb_h: usize,
    pub fb: Vec<u32>,
    pub layout: UiLayout,

    iso_ground_hi: Vec<u32>,    // 2x Hi-Res (9728x5120) world-space textured ground (lazy-alloc!)
    iso_ground_cache: Vec<u32>, // 1x Anti-Aliased Box-Filtered Mipmap (4864x2560)
    iso_zone_mask: Vec<i8>,     // 1/2-iso exact 3D elevation-draped WARNO Command Zone mask!
    zone_mask_row_bounds: Vec<(u16, u16)>, // Per-row non-negative `(mx0, mx1)` span in `iso_zone_mask`!
    ground_tex: GroundTextureBank,
    mini_cache: Vec<u32>,
    cached_tile_type: Vec<u8>,  // Diffed on terrain_ver bumps for <0.05ms dirty rubble patching!
    cached_terrain_ver: i32,
    cached_map_id: i32,
    pub last_render_ms: f32,    // Smoothed frame render telemetry (ms)
    scorch_marks: Vec<(i32, i32, i32)>,
    pub atlas: SpriteAtlas,

    // Smooth continuous sub-pixel isometric camera & cursor-anchored zoom!
    pub cam_x: f32,
    pub cam_y: f32,
    pub cam_vx: f32,
    pub cam_vy: f32,
    pub zoom: f32,
    pub target_zoom: f32,
    pub render_alpha: f32, // sub-tick interpolation [0.0..=1.0] for silky 60-144 FPS motion!
    zoom_anchor_fb: Option<(f32, f32)>,
    zoom_anchor_iso: Option<(f32, f32)>,
    cam_glide_target: Option<(f32, f32)>,

    pub selected_map_id: i32,
    pub selected_ai_diff: u8,
    pub launch_ai_vs_ai: bool, // false = HUMAN VS AI, true = AI VS AI (both use unified Conquest Skirmish!)
    pub fog_of_war: bool,
    pub zone_fill_on: bool, // WARNO "Fill Command Zones with Colors" translucent tint + contested stripes!
    pub rain_fx: bool,
    rain_clock: f32, // Smooth 60 FPS animation clock for rain water ripples (freezes cleanly on pause!)
    pub show_los_tool: bool,
    pub show_launch_menu: bool,
    pub show_armory: bool,
    pub show_video_menu: bool,
    pub show_keys_overlay: bool,
    pub show_objectives: bool,
    pub clean_viewport_only: bool,
    pub menu: MenuUiState,
    pub user_settings: UserSettings,
    pub armory: ArmoryUiState,
    pub active_deck_tab: u8,
    pub active_formation: u8,
    pub active_wave_platoon: u8,
    pub reverse_move_mode: bool,
    pub control_groups: [Vec<usize>; 10],
    pub rmb_drag_preview: Option<RmbFormationPreview>,
    pub mouse_fb_x: i32,
    pub mouse_fb_y: i32,
    pub mouse_world_x: i32,
    pub mouse_world_y: i32,
    pub drag_box_fb: Option<(i32, i32, i32, i32)>,
    pub ability_mode: AbilityMode,
    pub toast_text: String,
    pub toast_timer: i32,
    /// Per-building smooth cutaway opacity [0.25..=1.0] (fades buildings occluding units or in direct camera focus!)
    pub bldg_fade: [f32; MAX_BUILDINGS],
    /// O(1) generation-stamped tree canopy cutaway mask so friendly units in dense woods stay 100% visible!
    tree_cutaway: Vec<u16>,
    tree_cutaway_gen: u16,
    /// Cached smooth high-fidelity Strategic Control Area contour loops (rebuilt ONCE per map load!)
    zone_border_loops: Vec<CachedContour>,
    zone_border_map_id: i32,
    /// Cached smooth Blue-vs-Red clash seam contours (clipped strictly inside contested Control Zones!)
    aoc_hot_loops: Vec<CachedContour>,
    aoc_cache_map: i32,
    aoc_cache_tick: i32,
    /// 3-state Fog of War tile grid: 0=Unexplored Shroud, 1=Explored Memory, 2=Active 3D LOS Vision!
    pub fog_vis: Vec<u8>,
    fog_smooth: Vec<u16>,
    fog_blur: Vec<u16>,
    fog_h_scratch: Vec<u16>,
    fog_occ_thresh: Vec<u8>,
    fog_occ_map: i32,
    fog_occ_ver: i32,
    fog_occ_bldg_cnt: i32,
    fog_dirty_x0: usize,
    fog_dirty_x1: usize,
    fog_dirty_y0: usize,
    fog_dirty_y1: usize,
    fog_smoke_gen_map: Vec<u16>,
    fog_smoke_gen: u16,
    fog_last_tick: i32,
    fog_last_map: i32,
    fog_last_ver: i32,

    fov_cache: [Option<FovRayCache>; 4],
    ribbon_scratch: RibbonScratch,
    frame_bldg_keys: Vec<(u8, u8, u8, u8, u8, u8)>,

    depth_list: Vec<DepthItem>,
    /// Independent per-soldier visual micro-steering (cohesive non-spreading squads & zero-slip walk!)
    squad_members: Vec<SquadMember>,
    squad_last_tick: i32,
    squad_shot_cursor: Vec<u8>,
    squad_last_shooter: Vec<u8>,
    pending_squad_shots: Vec<PendingSoldierShot>,
    /// Cumulative ground distance traveled per walker/unit for zero-slip stride sync!
    unit_walk_dist: Vec<f32>,
    unit_prev_vis_pos: Vec<(f32, f32, bool)>,
    unit_shot_seq: Vec<u32>,
    /// Per-unit casualty & death tracker for spawning exact-position infantry droid corpses & crashing drones!
    unit_prev_alive: Vec<u8>,
    unit_prev_meta: Vec<(u8, u8, i32, i32, i16)>, // (team, unit_type, wx, wy, heading)
    droid_corpses: Vec<DroidCorpse>,
    droid_corpse_cursor: usize,
    crashed_air: Vec<CrashedAirWreck>,
    crashed_air_cursor: usize,
    particles: Vec<Particle>,
    beams: Vec<Beam>,
    muzzle_flashes: Vec<ActiveMuzzleFlash>,
    visual_shots: Vec<VisualShot>,
    floats: Vec<FloatTxt>,
    pub explosions: Vec<ActiveExplosion>,
}

impl Default for PixelRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl PixelRenderer {
    pub fn new() -> Self {
        Self::with_size(DEFAULT_FB_W, DEFAULT_FB_H)
    }

    pub fn with_size(fb_w: usize, fb_h: usize) -> Self {
        let w = fb_w.clamp(MIN_FB_W, MAX_FB_W);
        let h = fb_h.clamp(MIN_FB_H, MAX_FB_H);
        let layout = UiLayout::compute(w, h);
        let mut r = Self {
            fb_w: w,
            fb_h: h,
            fb: vec![0x070a10; w * h],
            layout,
            iso_ground_hi: Vec::new(),
            iso_ground_cache: vec![0x080c13; ISO_W * ISO_H],
            iso_zone_mask: Vec::new(),
            zone_mask_row_bounds: Vec::new(),
            ground_tex: GroundTextureBank::build(),
            mini_cache: vec![0x141922; MAP_W * MAP_H],
            cached_tile_type: vec![0u8; MAP_TILES],
            cached_terrain_ver: -1,
            cached_map_id: -1,
            last_render_ms: 0.0,
            scorch_marks: Vec::with_capacity(240),
            atlas: SpriteAtlas::new(),
            cam_x: 0.0,
            cam_y: 0.0,
            cam_vx: 0.0,
            cam_vy: 0.0,
            zoom: 1.0,
            target_zoom: 1.0,
            render_alpha: 1.0,
            zoom_anchor_fb: None,
            zoom_anchor_iso: None,
            cam_glide_target: None,
            selected_map_id: 0,
            selected_ai_diff: AI_DIFF_MEDIUM,
            launch_ai_vs_ai: false,
            fog_of_war: true, // Authentic WARNO 3-state Fog of War ON by default (toggle w/ [F]!)
            zone_fill_on: true, // Authentic WARNO translucent Command Zone fill + diagonal contested stripes!
            rain_fx: true,    // Blade Runner diagonal acid-rain atmosphere pass
            rain_clock: 17.0,
            show_los_tool: false,
            show_launch_menu: true,
            show_armory: false,
            show_video_menu: false,
            show_keys_overlay: false,
            show_objectives: false,
            clean_viewport_only: false,
            menu: MenuUiState::default(),
            user_settings: UserSettings::load(),
            armory: ArmoryUiState::new(),
            active_deck_tab: TAB_INF,
            active_formation: FORM_PRESERVE,
            active_wave_platoon: 0,
            reverse_move_mode: false,
            control_groups: std::array::from_fn(|_| Vec::new()),
            rmb_drag_preview: None,
            mouse_fb_x: (w / 2) as i32,
            mouse_fb_y: (h / 2) as i32,
            mouse_world_x: WORLD_W_PX / 2,
            mouse_world_y: WORLD_H_PX / 2,
            drag_box_fb: None,
            ability_mode: AbilityMode::None,
            toast_text: String::new(),
            toast_timer: 0,
            bldg_fade: [1.0; MAX_BUILDINGS],
            tree_cutaway: vec![0u16; MAP_TILES],
            tree_cutaway_gen: 1,
            zone_border_loops: Vec::with_capacity(12),
            zone_border_map_id: -1,
            aoc_hot_loops: Vec::new(),
            aoc_cache_map: -1,
            aoc_cache_tick: -999,
            fog_vis: vec![0u8; MAP_TILES],
            fog_smooth: vec![64u16; MAP_TILES],
            fog_blur: vec![64u16; MAP_TILES],
            fog_h_scratch: vec![256u16; MAP_TILES],
            fog_occ_thresh: vec![0u8; MAP_TILES],
            fog_occ_map: -1,
            fog_occ_ver: -1,
            fog_occ_bldg_cnt: -1,
            fog_dirty_x0: MAP_W,
            fog_dirty_x1: 0,
            fog_dirty_y0: MAP_H,
            fog_dirty_y1: 0,
            fog_smoke_gen_map: vec![0u16; MAP_TILES],
            fog_smoke_gen: 1,
            fog_last_tick: -999,
            fog_last_map: -1,
            fog_last_ver: -1,
            fov_cache: [None; 4],
            ribbon_scratch: RibbonScratch::default(),
            frame_bldg_keys: Vec::with_capacity(256),
            depth_list: Vec::with_capacity(2048),
            squad_members: vec![SquadMember::default(); MAX_UNITS * 5],
            squad_last_tick: -1,
            squad_shot_cursor: vec![0u8; MAX_UNITS],
            squad_last_shooter: vec![0u8; MAX_UNITS],
            pending_squad_shots: Vec::with_capacity(64),
            unit_walk_dist: vec![0.0f32; MAX_UNITS],
            unit_prev_vis_pos: vec![(0.0, 0.0, false); MAX_UNITS],
            unit_shot_seq: vec![0u32; MAX_UNITS],
            unit_prev_alive: vec![0u8; MAX_UNITS],
            unit_prev_meta: vec![(0, 0, 0, 0, 0); MAX_UNITS],
            droid_corpses: Vec::with_capacity(MAX_DROID_CORPSES),
            droid_corpse_cursor: 0,
            crashed_air: Vec::with_capacity(MAX_CRASHED_AIR),
            crashed_air_cursor: 0,
            particles: Vec::with_capacity(420),
            beams: Vec::with_capacity(192),
            muzzle_flashes: Vec::with_capacity(128),
            visual_shots: Vec::with_capacity(160),
            floats: Vec::with_capacity(64),
            explosions: Vec::with_capacity(64),
        };
        r.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
        r
    }

    /// Resize render framebuffer dynamically while keeping the exact center & tactical FOV locked!
    pub fn resize_fb(&mut self, new_w: usize, new_h: usize) {
        let w = new_w.clamp(MIN_FB_W, MAX_FB_W);
        let h = new_h.clamp(MIN_FB_H, MAX_FB_H);
        if w == self.fb_w && h == self.fb_h {
            return;
        }
        let old_vw = self.layout.view_w.max(1) as f32;
        let old_vh = self.layout.view_h.max(1) as f32;
        // Preserve current viewport center in isometric coordinates across resizes!
        let center_ix = self.cam_x + old_vw * 0.5 / self.zoom;
        let center_iy = self.cam_y + old_vh * 0.5 / self.zoom;

        self.fb_w = w;
        self.fb_h = h;
        self.fb.resize(w * h, 0x070a10);
        self.layout = UiLayout::compute(w, h);

        if self.show_launch_menu {
            let fit = self.fit_overview_zoom();
            self.zoom = fit;
            self.target_zoom = fit;
            self.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
            return;
        }

        // Adapt camera zoom smoothly with viewport area so shrinking/growing the window
        // (or switching 1.0x / 0.75x / 0.5x pixel scale) preserves the same tactical FOV!
        let new_vw = self.layout.view_w.max(1) as f32;
        let new_vh = self.layout.view_h.max(1) as f32;
        let scale_ratio = ((new_vw * new_vh) / (old_vw * old_vh)).sqrt();
        self.zoom = (self.zoom * scale_ratio).clamp(MIN_ZOOM, MAX_ZOOM);
        self.target_zoom = (self.target_zoom * scale_ratio).clamp(MIN_ZOOM, MAX_ZOOM);

        self.cam_x = center_ix - new_vw * 0.5 / self.zoom;
        self.cam_y = center_iy - new_vh * 0.5 / self.zoom;
        self.zoom_anchor_fb = None;
        self.zoom_anchor_iso = None;
        self.clamp_camera();
    }

    pub fn toast(&mut self, msg: impl Into<String>, frames: i32) {
        self.toast_text = msg.into();
        self.toast_timer = frames;
    }

    pub fn set_clean_viewport(&mut self, enabled: bool) {
        self.clean_viewport_only = enabled;
        self.layout = UiLayout::compute(self.fb_w, self.fb_h);
        if enabled {
            self.layout.map_y0 = 0;
            self.layout.map_y1 = self.fb_h as i32;
            self.layout.view_w = self.fb_w as i32;
            self.layout.view_h = self.fb_h as i32;
        }
    }

    pub fn clear_cosmetics(&mut self) {
        self.particles.clear();
        self.beams.clear();
        self.muzzle_flashes.clear();
        self.visual_shots.clear();
        self.floats.clear();
        self.explosions.clear();
        self.scorch_marks.clear();
        self.rmb_drag_preview = None;
        self.bldg_fade.fill(1.0);
        for sm in &mut self.squad_members { *sm = SquadMember::default(); }
        self.squad_last_tick = -1;
        self.squad_shot_cursor.fill(0);
        self.squad_last_shooter.fill(0);
        self.pending_squad_shots.clear();
        self.unit_walk_dist.fill(0.0);
        self.unit_prev_vis_pos.fill((0.0, 0.0, false));
        self.unit_shot_seq.fill(0);
        self.unit_prev_alive.fill(0);
        self.droid_corpses.clear();
        self.droid_corpse_cursor = 0;
        self.crashed_air.clear();
        self.crashed_air_cursor = 0;
        self.fog_vis.fill(0);
        self.fog_smooth.fill(64);
        self.fog_blur.fill(64);
        self.fog_dirty_x0 = MAP_W;
        self.fog_dirty_x1 = 0;
        self.fog_dirty_y0 = MAP_H;
        self.fog_dirty_y1 = 0;
        self.fog_last_tick = -999;
        self.fog_last_map = -1;
        self.fog_occ_map = -1;
        self.fov_cache = [None; 4];
        self.aoc_cache_tick = -999;
        self.aoc_cache_map = -1;
        self.cached_terrain_ver = -1;
    }

    /// Compute the exact zoom level where the full 128x80 isometric diamond fits comfortably inside the viewport.
    pub fn fit_overview_zoom(&self) -> f32 {
        let zx = (self.layout.view_w as f32) / (ISO_W as f32 * 1.03);
        let zy = (self.layout.view_h as f32) / (ISO_H as f32 * 1.03);
        zx.min(zy).clamp(MIN_ZOOM, 1.0)
    }

    pub fn set_zoom_instant(&mut self, z: f32) {
        let clamped = z.clamp(MIN_ZOOM, MAX_ZOOM);
        let cx = self.cam_x + (self.layout.view_w as f32) * 0.5 / self.zoom;
        let cy = self.cam_y + (self.layout.view_h as f32) * 0.5 / self.zoom;
        self.zoom = clamped;
        self.target_zoom = clamped;
        self.zoom_anchor_fb = None;
        self.zoom_anchor_iso = None;
        self.cam_x = cx - (self.layout.view_w as f32) * 0.5 / self.zoom;
        self.cam_y = cy - (self.layout.view_h as f32) * 0.5 / self.zoom;
        self.clamp_camera();
    }

    /// Smooth continuous cursor-anchored scroll zoom (WARNO IRISZOOM feel!)
    pub fn apply_scroll_zoom(&mut self, scroll_steps: f32, cursor_fx: i32, cursor_fy: i32) {
        if scroll_steps.abs() < 1e-4 { return; }
        let fx = ((cursor_fx as f32) + 0.5).clamp(0.0, self.layout.view_w as f32);
        let fy = (((cursor_fy - self.layout.map_y0) as f32) + 0.5).clamp(0.0, self.layout.view_h as f32);

        // Anchor the exact isometric point currently under the cursor!
        let anchor_ix = self.cam_x + fx / self.zoom;
        let anchor_iy = self.cam_y + fy / self.zoom;
        self.zoom_anchor_fb = Some((fx, fy));
        self.zoom_anchor_iso = Some((anchor_ix, anchor_iy));
        self.cam_glide_target = None;

        let factor = 1.18f32.powf(scroll_steps.clamp(-3.0, 3.0));
        self.target_zoom = (self.target_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    }

    /// 1:1 sub-pixel middle-mouse drag panning with zero latency!
    pub fn drag_camera_pixels(&mut self, dfx: f32, dfy: f32) {
        self.cam_x -= dfx / self.zoom;
        self.cam_y -= dfy / self.zoom;
        self.cam_vx = 0.0;
        self.cam_vy = 0.0;
        self.zoom_anchor_fb = None;
        self.zoom_anchor_iso = None;
        self.cam_glide_target = None;
        self.clamp_camera();
    }

    pub fn center_camera_on_world(&mut self, wx: i32, wy: i32) {
        let (ix, iy) = world_to_iso(wx, wy);
        let vw = (self.layout.view_w as f32) / self.zoom;
        let vh = (self.layout.view_h as f32) / self.zoom;
        self.cam_x = (ix as f32) - vw * 0.5;
        self.cam_y = (iy as f32) - vh * 0.5;
        self.cam_vx = 0.0;
        self.cam_vy = 0.0;
        self.zoom_anchor_fb = None;
        self.zoom_anchor_iso = None;
        self.cam_glide_target = None;
        self.clamp_camera();
    }

    /// Smoothly glide camera center to a world position (used by minimap click & Home key!)
    pub fn glide_camera_to_world(&mut self, wx: i32, wy: i32) {
        let (ix, iy) = world_to_iso(wx, wy);
        self.cam_glide_target = Some((ix as f32, iy as f32));
        self.zoom_anchor_fb = None;
        self.zoom_anchor_iso = None;
    }

    /// Frame-rate-independent smooth camera physics (inertial pan + damped cursor-anchored zoom!)
    pub fn update_camera(&mut self, dt_sec: f32, pan_in_x: f32, pan_in_y: f32) {
        let dt = dt_sec.clamp(0.001, 0.05);

        // 1. Smooth exponential zoom damping pinned to cursor anchor!
        let dz = self.target_zoom - self.zoom;
        if dz.abs() > 0.0004 {
            let alpha = 1.0 - (-15.0 * dt).exp();
            let old_zoom = self.zoom;
            self.zoom = (self.zoom + dz * alpha).clamp(MIN_ZOOM, MAX_ZOOM);

            if let (Some((afx, afy)), Some((aix, aiy))) = (self.zoom_anchor_fb, self.zoom_anchor_iso) {
                self.cam_x = aix - afx / self.zoom;
                self.cam_y = aiy - afy / self.zoom;
            } else {
                let cx = self.cam_x + (self.layout.view_w as f32) * 0.5 / old_zoom;
                let cy = self.cam_y + (self.layout.view_h as f32) * 0.5 / old_zoom;
                self.cam_x = cx - (self.layout.view_w as f32) * 0.5 / self.zoom;
                self.cam_y = cy - (self.layout.view_h as f32) * 0.5 / self.zoom;
            }
        } else if dz != 0.0 {
            self.zoom = self.target_zoom;
            if let (Some((afx, afy)), Some((aix, aiy))) = (self.zoom_anchor_fb, self.zoom_anchor_iso) {
                self.cam_x = aix - afx / self.zoom;
                self.cam_y = aiy - afy / self.zoom;
            }
            self.zoom_anchor_fb = None;
            self.zoom_anchor_iso = None;
        }

        // 2. Smooth inertial keyboard / edge panning (constant screen-space feel across all zooms!)
        if pan_in_x.abs() > 0.01 || pan_in_y.abs() > 0.01 {
            self.cam_glide_target = None;
            self.zoom_anchor_fb = None;
            self.zoom_anchor_iso = None;
        }
        let max_speed_iso = 860.0 / self.zoom.max(0.28);
        let len = (pan_in_x * pan_in_x + pan_in_y * pan_in_y).sqrt();
        let (tx_v, ty_v) = if len > 0.01 {
            ((pan_in_x / len) * max_speed_iso, (pan_in_y / len) * max_speed_iso)
        } else {
            (0.0, 0.0)
        };
        let vel_alpha = 1.0 - (-16.0 * dt).exp();
        self.cam_vx += (tx_v - self.cam_vx) * vel_alpha;
        self.cam_vy += (ty_v - self.cam_vy) * vel_alpha;
        if self.cam_vx.abs() < 1.0 && tx_v == 0.0 { self.cam_vx = 0.0; }
        if self.cam_vy.abs() < 1.0 && ty_v == 0.0 { self.cam_vy = 0.0; }

        self.cam_x += self.cam_vx * dt;
        self.cam_y += self.cam_vy * dt;

        // 3. Smooth minimap / recenter glide
        if let Some((gx, gy)) = self.cam_glide_target {
            let want_x = gx - (self.layout.view_w as f32) * 0.5 / self.zoom;
            let want_y = gy - (self.layout.view_h as f32) * 0.5 / self.zoom;
            let g_alpha = 1.0 - (-14.0 * dt).exp();
            self.cam_x += (want_x - self.cam_x) * g_alpha;
            self.cam_y += (want_y - self.cam_y) * g_alpha;
            if (want_x - self.cam_x).abs() < 1.0 && (want_y - self.cam_y).abs() < 1.0 {
                self.cam_x = want_x;
                self.cam_y = want_y;
                self.cam_glide_target = None;
            }
        }

        self.clamp_camera();
    }

    pub fn clamp_camera(&mut self) {
        let vw = (self.layout.view_w as f32) / self.zoom;
        let vh = (self.layout.view_h as f32) / self.zoom;
        if vw >= ISO_W as f32 {
            self.cam_x = ((ISO_W as f32) - vw) * 0.5;
        } else {
            self.cam_x = self.cam_x.clamp(-90.0, (ISO_W as f32 - vw) + 90.0);
        }
        if vh >= ISO_H as f32 {
            self.cam_y = ((ISO_H as f32) - vh) * 0.5;
        } else {
            self.cam_y = self.cam_y.clamp(-70.0, (ISO_H as f32 - vh) + 70.0);
        }
    }

    #[inline(always)]
    pub fn iso_to_fb(&self, ix: i32, iy: i32) -> (i32, i32) {
        let sx = (((ix as f32) - self.cam_x) * self.zoom).floor() as i32;
        let sy = self.layout.map_y0 + ((((iy as f32) - self.cam_y) * self.zoom).floor() as i32);
        (sx, sy)
    }

    #[inline(always)]
    pub fn world_to_fb(&self, wx: i32, wy: i32) -> (i32, i32) {
        let (ix, iy) = world_to_iso(wx, wy);
        self.iso_to_fb(ix, iy)
    }

    #[inline(always)]
    pub fn world3_to_fb(&self, wx: i32, wy: i32, wz: i32) -> (i32, i32) {
        let (ix, iy) = world_to_iso(wx, wy);
        self.iso_to_fb(ix, iy - wz)
    }

    #[inline(always)]
    pub fn world3_to_fb_f32(&self, wx: f32, wy: f32, wz: f32) -> (i32, i32) {
        let ix = (wx - wy) + (ISO_ORIGIN_X as f32);
        let iy = (wx + wy) * 0.5 + (ISO_ORIGIN_Y as f32) - wz;
        let sx = ((ix - self.cam_x) * self.zoom).floor() as i32;
        let sy = self.layout.map_y0 + (((iy - self.cam_y) * self.zoom).floor() as i32);
        (sx, sy)
    }

    /// Exact sub-pixel floating-point isometric projection for razor-smooth AA vector ribbons!
    #[inline(always)]
    pub fn world3_to_fb_subpx(&self, wx: f32, wy: f32, wz: f32) -> (f32, f32) {
        let ix = (wx - wy) + (ISO_ORIGIN_X as f32);
        let iy = (wx + wy) * 0.5 + (ISO_ORIGIN_Y as f32) - wz;
        let sx = (ix - self.cam_x) * self.zoom;
        let sy = (self.layout.map_y0 as f32) + (iy - self.cam_y) * self.zoom;
        (sx, sy)
    }

    /// Sub-tick interpolated world position `(wx, wy)` in pixels (100% rock-solid when static!)
    #[inline(always)]
    fn unit_interp_world(&self, s: &SimState, i: usize) -> (f32, f32) {
        let cx = (s.u_x[i] as f32) * (1.0 / 256.0);
        let cy = (s.u_y[i] as f32) * (1.0 / 256.0);
        let px = (s.u_prev_x[i] as f32) * (1.0 / 256.0);
        let py = (s.u_prev_y[i] as f32) * (1.0 / 256.0);
        let dx = cx - px;
        let dy = cy - py;
        // Dead-zone sub-0.05px micro-deltas & skip huge teleports (Phase Blink / Evacuate)
        let d = dx.abs() + dy.abs();
        if d < 0.05 || d > 24.0 {
            (cx, cy)
        } else {
            let a = self.render_alpha.clamp(0.0, 1.0);
            (px + dx * a, py + dy * a)
        }
    }

    #[inline(always)]
    pub fn fb_to_world(&self, fx: i32, fy: i32) -> (i32, i32) {
        let ix = (self.cam_x + (fx as f32) / self.zoom).round() as i32;
        let iy = (self.cam_y + ((fy - self.layout.map_y0) as f32) / self.zoom).round() as i32;
        let (wx, wy) = iso_to_world(ix, iy);
        (wx.clamp(0, WORLD_W_PX - 1), wy.clamp(0, WORLD_H_PX - 1))
    }

    fn rebuild_terrain_cache(&mut self, s: &SimState) {
        // High-fidelity 2x HI-RES multi-threaded continuous landscape pass on native,
        // or lean 1x direct `iso_ground_cache` pass on wasm32 (saves ~200 MB RAM + 4x faster!).
        #[cfg(not(target_arch = "wasm32"))]
        if self.iso_ground_hi.len() != ISO_W_HI * ISO_H_HI {
            self.iso_ground_hi.resize(ISO_W_HI * ISO_H_HI, 0x080c13);
        }
        let mask_len = (ISO_W / 2) * (ISO_H / 2);
        if self.iso_zone_mask.len() != mask_len {
            self.iso_zone_mask.resize(mask_len, -1);
        }
        let splines = map_road_splines(s.map_id);
        render_continuous_iso_terrain(
            &mut self.iso_ground_hi,
            &mut self.iso_ground_cache,
            &mut self.iso_zone_mask,
            ISO_W,
            ISO_H,
            ISO_ORIGIN_X,
            ISO_ORIGIN_Y,
            s.map_id,
            &s.tile_type,
            &s.tile_elev,
            &s.tile_zone,
            &splines,
            &self.ground_tex,
        );

        for ty in 0..MAP_H {
            for tx in 0..MAP_W {
                let idx = ty * MAP_W + tx;
                let base_c = match s.tile_type[idx] {
                    TERRAIN_OPEN => match s.tile_elev[idx] { 0 => 0x16171a, 2 => 0x2f2d2b, 3 => 0x3c3834, _ => 0x222120 },
                    TERRAIN_TARMAC => 0x1e2126,
                    TERRAIN_RAMP => 0x4d4133,
                    TERRAIN_ROAD => 0x353b44,
                    TERRAIN_LIGHT_COVER => 0x3b332c,
                    TERRAIN_DENSE_COVER => 0x241d18,
                    TERRAIN_BUILDING => {
                        let bid = s.tile_bldg[idx];
                        if bid != BLDG_NONE && (bid as usize) < MAX_BUILDINGS {
                            match s.b_variant[bid as usize] {
                                BVAR_HYDROPONIC => 0x564e44,
                                BVAR_FARMHOUSE | BVAR_BARN | BVAR_SAWMILL => 0x735946,
                                BVAR_FACTORY | BVAR_SILO | BVAR_UTILITY | BVAR_TOWER_UTIL => 0x6b4e3c,
                                BVAR_TENEMENT => 0x6b5c4d,
                                BVAR_COMMERCIAL | BVAR_MALL | BVAR_AIR_TERMINAL | BVAR_RAIL_STATION => 0x59525e,
                                _ => 0x4e5560,
                            }
                        } else {
                            0x4e5560
                        }
                    }
                    TERRAIN_RUIN => 0x38302c,
                    TERRAIN_WRECK => 0x4a3326, // Charred blocking vehicle hulk marker on minimap
                    TERRAIN_WATER => match s.map_id {
                        1 => 0x264415, // Murky toxic green chemical ponds
                        2 => 0x4d1d14, // Iron-oxide red-rust runoff
                        _ => 0x3b2c1a, // Oily brown-amber industrial sludge
                    },
                    TERRAIN_FORD => 0x5c5346, // Flooded concrete/stone industrial causeway
                    TERRAIN_WALL => 0x7c6828,
                    TERRAIN_HYDRO_FARM => {
                        let parcel = ((tx / 9).wrapping_mul(3) ^ (ty / 7).wrapping_mul(5)) & 3;
                        match parcel {
                            0 => 0x2c2825,
                            1 => 0x362a23,
                            2 => 0x262424,
                            _ => 0x302b27,
                        }
                    }
                    TERRAIN_INDUSTRIAL => 0x292729,
                    TERRAIN_PLAZA => 0x2c3038,
                    _ => 0x181a1e,
                };
                // Directional NW slope hill-shading directly on minimap so 4-tier hills & valleys pop!
                let el_c = s.tile_elev[idx] as i32;
                let el_w = if tx > 0 { s.tile_elev[idx - 1] as i32 } else { el_c };
                let el_n = if ty > 0 { s.tile_elev[idx - MAP_W] as i32 } else { el_c };
                let slope_d = (el_c - el_w) + (el_c - el_n);
                let shade_256 = (256 + slope_d * 44 + (el_c - 1) * 18).clamp(165, 345) as u32;
                let mr = ((((base_c >> 16) & 0xff) * shade_256) >> 8).min(255);
                let mg = ((((base_c >> 8) & 0xff) * shade_256) >> 8).min(255);
                let mb = (((base_c & 0xff) * shade_256) >> 8).min(255);
                self.mini_cache[idx] = (mr << 16) | (mg << 8) | mb;
            }
        }

        let c0 = world_to_iso(0, 0);
        let c1 = world_to_iso(WORLD_W_PX, 0);
        let c2 = world_to_iso(WORLD_W_PX, WORLD_H_PX);
        let c3 = world_to_iso(0, WORLD_H_PX);
        Self::draw_iso_cache_line(&mut self.iso_ground_cache, ISO_W, ISO_H, c0, c1, 0x1e3a52);
        Self::draw_iso_cache_line(&mut self.iso_ground_cache, ISO_W, ISO_H, c1, c2, 0x1e3a52);
        Self::draw_iso_cache_line(&mut self.iso_ground_cache, ISO_W, ISO_H, c2, c3, 0x1e3a52);
        Self::draw_iso_cache_line(&mut self.iso_ground_cache, ISO_W, ISO_H, c3, c0, 0x1e3a52);
        if self.iso_ground_hi.len() == ISO_W_HI * ISO_H_HI {
            let h0 = (c0.0 * 2, c0.1 * 2);
            let h1 = (c1.0 * 2, c1.1 * 2);
            let h2 = (c2.0 * 2, c2.1 * 2);
            let h3 = (c3.0 * 2, c3.1 * 2);
            Self::draw_iso_cache_line(&mut self.iso_ground_hi, ISO_W_HI, ISO_H_HI, h0, h1, 0x1e3a52);
            Self::draw_iso_cache_line(&mut self.iso_ground_hi, ISO_W_HI, ISO_H_HI, h1, h2, 0x1e3a52);
            Self::draw_iso_cache_line(&mut self.iso_ground_hi, ISO_W_HI, ISO_H_HI, h2, h3, 0x1e3a52);
            Self::draw_iso_cache_line(&mut self.iso_ground_hi, ISO_W_HI, ISO_H_HI, h3, h0, 0x1e3a52);
        }

        for &(sx, sy, sr) in &self.scorch_marks {
            let (ix, iy) = world_to_iso(sx, sy);
            let ez = world_elev_z(s, sx, sy);
            Self::stamp_scorch_iso(&mut self.iso_ground_cache, ISO_W, ISO_H, ix, iy - ez, sr);
            if self.iso_ground_hi.len() == ISO_W_HI * ISO_H_HI {
                Self::stamp_scorch_iso(&mut self.iso_ground_hi, ISO_W_HI, ISO_H_HI, ix * 2, (iy - ez) * 2, sr * 2);
            }
        }
        self.atlas.prewarm_map_buildings(s);
        // Precompute per-row active `(mx0, mx1)` spans in `iso_zone_mask` so `blit_iso_ground`
        // skips zone-mask reads completely outside command zones!
        let mw = ISO_W / 2;
        let mh = ISO_H / 2;
        self.zone_mask_row_bounds.clear();
        self.zone_mask_row_bounds.resize(mh, (0, 0));
        if self.iso_zone_mask.len() == mw * mh {
            for my in 0..mh {
                let row = &self.iso_zone_mask[(my * mw)..((my + 1) * mw)];
                let mut x0 = 0usize;
                while x0 < mw && row[x0] < 0 {
                    x0 += 1;
                }
                if x0 < mw {
                    let mut x1 = mw;
                    while x1 > x0 && row[x1 - 1] < 0 {
                        x1 -= 1;
                    }
                    self.zone_mask_row_bounds[my] = (x0 as u16, x1 as u16);
                }
            }
        }
        self.cached_tile_type.copy_from_slice(&s.tile_type);
        self.cached_terrain_ver = s.terrain_ver;
        self.cached_map_id = s.map_id;
    }

    /// Ultra-fast (<0.05 ms!) localized dirty-tile terrain patch when a building collapses mid-battle!
    /// Avoids re-rendering the entire 50-million-pixel 2x ground cache -> ZERO explosion stutter!
    fn patch_changed_terrain_tiles(&mut self, s: &SimState) {
        #[cfg(not(target_arch = "wasm32"))]
        let need_rebuild = self.iso_ground_hi.len() != ISO_W_HI * ISO_H_HI;
        #[cfg(target_arch = "wasm32")]
        let need_rebuild = self.iso_ground_cache.len() != ISO_W * ISO_H;
        if need_rebuild {
            self.rebuild_terrain_cache(s);
            return;
        }
        let mut changed = 0usize;
        for idx in 0..MAP_TILES {
            let nt = s.tile_type[idx];
            if nt != self.cached_tile_type[idx] {
                changed += 1;
                if changed > 48 {
                    // Massive map-wide terrain mutation (e.g., synthetic test rewrite) -> do clean full rebuild
                    self.rebuild_terrain_cache(s);
                    return;
                }
            }
        }
        for idx in 0..MAP_TILES {
            let nt = s.tile_type[idx];
            if nt != self.cached_tile_type[idx] {
                self.cached_tile_type[idx] = nt;
                let tx = idx % MAP_W;
                let ty = idx / MAP_W;
                if nt == TERRAIN_RUIN {
                    patch_rubble_tile_2x(
                        &mut self.iso_ground_hi,
                        &mut self.iso_ground_cache,
                        ISO_W,
                        ISO_H,
                        ISO_ORIGIN_X,
                        ISO_ORIGIN_Y,
                        tx,
                        ty,
                        s.tile_elev[idx],
                        &self.ground_tex,
                    );
                    self.mini_cache[idx] = 0x38302c;
                } else if nt == TERRAIN_WRECK {
                    let wx = (tx as i32) * TILE_PX + 8;
                    let wy = (ty as i32) * TILE_PX + 8;
                    let (ix, iy) = world_to_iso(wx, wy);
                    let ez = elev_z_px(s.tile_elev[idx]);
                    Self::stamp_scorch_iso(&mut self.iso_ground_cache, ISO_W, ISO_H, ix, iy - ez, 11);
                    if self.iso_ground_hi.len() == ISO_W_HI * ISO_H_HI {
                        Self::stamp_scorch_iso(&mut self.iso_ground_hi, ISO_W_HI, ISO_H_HI, ix * 2, (iy - ez) * 2, 22);
                    }
                    self.mini_cache[idx] = 0x4a3326;
                } else {
                    self.mini_cache[idx] = match nt {
                        TERRAIN_ROAD => 0x384354,
                        TERRAIN_FORD => 0x2ca2b8,
                        TERRAIN_TARMAC => 0x232d3b,
                        TERRAIN_PLAZA => 0x242e3f,
                        TERRAIN_INDUSTRIAL => 0x292729,
                        _ => 0x141a24,
                    };
                }
            }
        }
        self.cached_terrain_ver = s.terrain_ver;
    }

    fn draw_iso_cache_line(buf: &mut [u32], bw: usize, bh: usize, p0: (i32, i32), p1: (i32, i32), col: u32) {
        let (mut x0, mut y0) = p0;
        let (x1, y1) = p1;
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        for _ in 0..10000 {
            if x0 >= 0 && x0 < bw as i32 && y0 >= 0 && y0 < bh as i32 {
                buf[(y0 as usize) * bw + (x0 as usize)] = col;
            }
            if x0 == x1 && y0 == y1 { break; }
            let e2 = err << 1;
            if e2 >= dy { err += dy; x0 += sx; }
            if e2 <= dx { err += dx; y0 += sy; }
        }
    }

    fn stamp_scorch_iso(buf: &mut [u32], bw: usize, bh: usize, ix: i32, iy: i32, r: i32) {
        let rx = (r * 14) / 10;
        let ry = (r * 7) / 10;
        if rx <= 0 || ry <= 0 { return; }
        for py in (iy - ry).max(0)..=(iy + ry).min(bh as i32 - 1) {
            let dy = py - iy;
            let off = (py as usize) * bw;
            for px in (ix - rx).max(0)..=(ix + rx).min(bw as i32 - 1) {
                let dx = px - ix;
                let norm = (dx * dx * 100) / (rx * rx) + (dy * dy * 100) / (ry * ry);
                if norm <= 100 {
                    let a = if norm <= 35 { 185 } else { 110 };
                    buf[off + (px as usize)] = blend_alpha(buf[off + (px as usize)], 0x0b0a09, a);
                }
            }
        }
    }

    pub fn ingest_events(&mut self, sim: &Simulation, s: &SimState) {
        for ev in sim.events.iter().take(sim.ev_count) {
            let (x0, y0, x1, y1) = (ev.x0 as i32, ev.y0 as i32, ev.x1 as i32, ev.y1 as i32);
            let ez0 = world_elev_z(s, x0, y0);
            let ez1 = world_elev_z(s, x1, y1);
            match ev.kind {
                VEV_MUZZLE => {
                    let fam = ev.val as u8;
                    let col = match fam {
                        DMG_EMP_PHASE => 0x22d3ee,
                        DMG_KINETIC_AP => 0xfde047,
                        DMG_HEAT_AT => 0xfb923c,
                        DMG_AA_FLAK => 0xf472b6,
                        _ => if ev.team == 0 { 0x7dd3fc } else { 0xfca5a5 },
                    };
                    let b1 = s.building_at_world(x1, y1);
                    let roof_add1 = if b1 >= 0 { BLDG_ROOF_Z_PX[s.b_stories[b1 as usize].min(3) as usize] / 2 } else { 8 };
                    let tz = ez1 + roof_add1;

                    let src_idx = if ev.src_unit >= 0 && (ev.src_unit as usize) < MAX_UNITS {
                        Some(ev.src_unit as usize)
                    } else {
                        None
                    };

                    // Multi-trooper infantry squads fire INDIVIDUALLY from each trooper's own weapon muzzle
                    // with staggered timing, directional muzzle flash sprites & individual recoil!
                    if let Some(u) = src_idx {
                        let ut = s.u_type[u];
                        let def = &UNIT_DEFS[ut as usize];
                        let garrisoned = s.u_state[u] == STATE_GARRISONED || s.u_garrison_bldg[u] >= 0;
                        if def.squad_size > 1 && !garrisoned && self.squad_members[u * 5].inited {
                            let sz = (def.squad_size as usize).min(5);
                            let max_hp = s.u_max_hp[u].max(1) as i32;
                            let alive_men = (((s.u_hp[u] as i32) * (sz as i32) + max_hp - 1) / max_hp).clamp(1, sz as i32) as usize;
                            let n_shoot = if matches!(def.chassis_kind, CHASSIS_INF_ATGM | CHASSIS_INF_SNIPER) {
                                alive_men.min(2)
                            } else {
                                alive_men.min(4)
                            };
                            let cur = self.squad_shot_cursor[u] as usize;
                            self.squad_last_shooter[u] = (cur % alive_men) as u8;
                            self.squad_shot_cursor[u] = ((cur + 1) % alive_men) as u8;
                            for k in 0..n_shoot {
                                let m = (cur + k * 2) % alive_men;
                                let shot = PendingSoldierShot {
                                    unit_idx: u,
                                    member_idx: m,
                                    unit_type: ut,
                                    dmg_fam: fam,
                                    tx: x1,
                                    ty: y1,
                                    tz,
                                    ez0,
                                    delay_fx: (k as i32) * 6,
                                    variant: ((cur + k + m) % 3) as u8,
                                };
                                if k == 0 {
                                    self.emit_individual_soldier_shot(shot);
                                } else {
                                    self.pending_squad_shots.push(shot);
                                }
                            }
                            continue;
                        }

                        // Vehicles, Mechs, Aircraft & single-man units: O(1) per-angle mapped muzzle offset!
                        let seq = self.unit_shot_seq[u];
                        self.unit_shot_seq[u] = seq.wrapping_add(1);
                        let (mx, my, mz) = self.atlas_muzzle_world(s, u, seq, fam);
                        let dx = (x1 as f32) - mx;
                        let dy = (y1 as f32) - my;
                        let dl = dx.hypot(dy).max(1.0);
                        let (dir_x, dir_y) = (dx / dl, dy / dl);

                        let is_ind = matches!(def.chassis_kind, CHASSIS_ART_SPH | CHASSIS_ART_MORTAR | CHASSIS_ART_MLRS);
                        let (vfx_kind, vfx_scale, core_rgb, glow_rgb) = weapon_fx::classify_weapon_vfx(def, fam, is_ind);
                        let flash_dur = match vfx_kind {
                            WeaponVfxKind::HeavyCannon | WeaponVfxKind::RocketBackblast | WeaponVfxKind::Flamer => 14,
                            WeaponVfxKind::RailgunPlasma | WeaponVfxKind::BioSonic => 12,
                            _ => 9,
                        };
                        self.muzzle_flashes.push(ActiveMuzzleFlash {
                            wx: mx,
                            wy: my,
                            wz: mz,
                            dir_x,
                            dir_y,
                            kind: vfx_kind,
                            tint_rgb: glow_rgb,
                            scale: vfx_scale,
                            variant: (seq % 3) as u8,
                            age: 0,
                            max_age: flash_dur,
                        });

                        // Railguns, Plasma, Bio-Sonic, and Flamers emit iconic directional shot VFX
                        // (ballistic/autocannon/tank/rocket projectiles fly via the upgraded Pass 9 renderer!)
                        match vfx_kind {
                            WeaponVfxKind::RailgunPlasma | WeaponVfxKind::BioSonic => {
                                self.visual_shots.push(VisualShot {
                                    x0: mx, y0: my, z0: mz,
                                    x1: x1 as f32, y1: y1 as f32, z1: tz as f32,
                                    kind: vfx_kind, core_rgb, glow_rgb,
                                    caliber: vfx_scale, age: 0, max_age: 13,
                                });
                            }
                            WeaponVfxKind::Flamer => {
                                self.visual_shots.push(VisualShot {
                                    x0: mx, y0: my, z0: mz,
                                    x1: x1 as f32, y1: y1 as f32, z1: tz as f32,
                                    kind: WeaponVfxKind::Flamer, core_rgb, glow_rgb,
                                    caliber: vfx_scale, age: 0, max_age: 14,
                                });
                            }
                            WeaponVfxKind::HeavyCannon | WeaponVfxKind::RocketBackblast => {
                                // Expanding gun-blast dust/ember spark ejected forward from muzzle
                                self.particles.push(Particle {
                                    wx: mx, wy: my, wz: mz,
                                    vwx: dir_x * 1.4, vwy: dir_y * 1.4, vwz: 0.45,
                                    r: 2.2 * vfx_scale.min(1.8), col: glow_rgb, life: 7, max_life: 7, ring: false,
                                });
                            }
                            _ => {}
                        }
                        continue;
                    }

                    let b0 = s.building_at_world(x0, y0);
                    let roof_add0 = if b0 >= 0 { BLDG_ROOF_Z_PX[s.b_stories[b0 as usize].min(3) as usize] } else { 10 };
                    self.beams.push(Beam { wx0: x0, wy0: y0, wz0: ez0 + roof_add0, wx1: x1, wy1: y1, wz1: tz, col, life: 4, max_life: 4 });
                    self.particles.push(Particle { wx: x0 as f32, wy: y0 as f32, wz: (ez0 + roof_add0) as f32, vwx: 0.0, vwy: 0.0, vwz: 0.4, r: 5.0, col, life: 4, max_life: 4, ring: false });
                }
                VEV_HIT => {
                    self.particles.push(Particle { wx: x0 as f32, wy: y0 as f32, wz: (ez0 + 8) as f32, vwx: 1.0, vwy: -0.6, vwz: 1.4, r: 2.5, col: 0xfbbf24, life: 8, max_life: 8, ring: false });
                    self.particles.push(Particle { wx: x0 as f32, wy: y0 as f32, wz: (ez0 + 8) as f32, vwx: -0.9, vwy: 0.8, vwz: 1.1, r: 2.5, col: 0xf97316, life: 8, max_life: 8, ring: false });
                }
                VEV_BLDG_HIT => {
                    for k in 0..4 {
                        let ang = (k as f32) * 1.57 + 0.4;
                        self.particles.push(Particle {
                            wx: x0 as f32, wy: y0 as f32, wz: (ez0 + 16) as f32,
                            vwx: ang.cos() * 1.3, vwy: ang.sin() * 1.3, vwz: 1.4 + (k as f32) * 0.25,
                            r: 2.6, col: if k % 2 == 0 { 0x94a3b8 } else { 0xfb923c },
                            life: 11, max_life: 11, ring: false,
                        });
                    }
                }
                VEV_GARRISON => {
                    let col = if ev.team == 0 { 0x22d3ee } else { 0xf87171 };
                    self.particles.push(Particle { wx: x0 as f32, wy: y0 as f32, wz: (ez0 + 6) as f32, vwx: 0.0, vwy: 0.0, vwz: 0.0, r: 24.0, col, life: 12, max_life: 12, ring: true });
                }
                VEV_RESUPPLY => {
                    self.beams.push(Beam { wx0: x0, wy0: y0, wz0: ez0 + 12, wx1: x1, wy1: y1, wz1: ez1 + 10, col: 0x2dd4bf, life: 7, max_life: 7 });
                    self.particles.push(Particle { wx: x1 as f32, wy: y1 as f32, wz: (ez1 + 12) as f32, vwx: 0.0, vwy: 0.0, vwz: 0.9, r: 2.5, col: 0x4ade80, life: 10, max_life: 10, ring: false });
                }
                VEV_EXPLOSION | VEV_BUILDING_COLLAPSE => {
                    let is_col = ev.kind == VEV_BUILDING_COLLAPSE;
                    let is_walker = !is_col && (ev.y1 as u8) == UTYPE_WALKER;
                    let is_veh = !is_col && matches!(ev.y1 as u8, UTYPE_WALKER | UTYPE_IFV | UTYPE_APC | UTYPE_SUPPLY);
                    let rad = if is_col { 38.0 } else { (ev.x1.max(14)) as f32 };
                    if self.scorch_marks.len() < 240 {
                        let sr = if is_col { 18 } else if is_walker { 13 } else if ev.x1 > 16 { 10 } else { 6 };
                        self.scorch_marks.push((x0, y0, sr));
                        let (ix, iy) = world_to_iso(x0, y0);
                        Self::stamp_scorch_iso(&mut self.iso_ground_cache, ISO_W, ISO_H, ix, iy - ez0, sr);
                        if self.iso_ground_hi.len() == ISO_W_HI * ISO_H_HI {
                            Self::stamp_scorch_iso(&mut self.iso_ground_hi, ISO_W_HI, ISO_H_HI, ix * 2, (iy - ez0) * 2, sr * 2);
                        }
                    }
                    // Gritty 12-frame WARNO / Brigador volumetric military HE detonation plumes!
                    let flip = ((x0 ^ y0) & 1) != 0;
                    if is_col {
                        self.explosions.push(ActiveExplosion { wx: x0, wy: y0, wz: ez0 + 4, scale: 1.24, age: 0, max_age: 26, flip_x: flip });
                        self.explosions.push(ActiveExplosion { wx: x0 - 13, wy: y0 + 7, wz: ez0 + 8, scale: 0.86, age: -3, max_age: 22, flip_x: !flip });
                        self.explosions.push(ActiveExplosion { wx: x0 + 12, wy: y0 - 8, wz: ez0 + 10, scale: 0.78, age: -6, max_age: 20, flip_x: flip });
                    } else if is_veh || ev.x1 >= 22 {
                        let sc = if is_walker { 1.04 } else { 0.86 };
                        self.explosions.push(ActiveExplosion { wx: x0, wy: y0, wz: ez0 + 2, scale: sc, age: 0, max_age: 22, flip_x: flip });
                        // Secondary ammo / reactor cookoff sub-detonation!
                        self.explosions.push(ActiveExplosion { wx: x0 + if flip { 6 } else { -6 }, wy: y0 - 4, wz: ez0 + 6, scale: sc * 0.62, age: -3, max_age: 18, flip_x: !flip });
                    } else {
                        self.explosions.push(ActiveExplosion { wx: x0, wy: y0, wz: ez0 + 2, scale: 0.52, age: 0, max_age: 15, flip_x: flip });
                    }
                    self.particles.push(Particle { wx: x0 as f32, wy: y0 as f32, wz: (ez0 + 3) as f32, vwx: 0.0, vwy: 0.0, vwz: 0.0, r: rad, col: if is_col { 0xcbd5e1 } else { 0xfb923c }, life: 14, max_life: 14, ring: true });
                    let cnt = if is_col { 14 } else if is_veh { 10 } else { 6 };
                    for k in 0..cnt {
                        let ang = (k as f32) * (std::f32::consts::TAU / cnt as f32);
                        let spd = if is_col { 1.5 + ((k % 4) as f32) * 0.7 } else { 1.2 + ((k % 3) as f32) * 0.65 };
                        self.particles.push(Particle {
                            wx: x0 as f32, wy: y0 as f32, wz: (ez0 + if is_col { 12 } else { 7 }) as f32,
                            vwx: ang.cos() * spd, vwy: ang.sin() * spd, vwz: 1.8 + (k % 3) as f32 * 0.7,
                            r: if k % 3 == 0 { 3.0 } else { 2.0 },
                            col: if is_col && k % 3 == 0 { 0x64748b } else if k % 2 == 0 { 0xfef08a } else { 0xf97316 },
                            life: if is_col { 18 } else { 14 }, max_life: if is_col { 18 } else { 14 }, ring: false,
                        });
                    }
                }
                VEV_PHASE_BLINK => {
                    self.beams.push(Beam { wx0: x0, wy0: y0, wz0: ez0 + 10, wx1: x1, wy1: y1, wz1: ez1 + 10, col: 0x22d3ee, life: 14, max_life: 14 });
                    self.particles.push(Particle { wx: x0 as f32, wy: y0 as f32, wz: (ez0 + 4) as f32, vwx: 0.0, vwy: 0.0, vwz: 0.0, r: 16.0, col: 0x22d3ee, life: 12, max_life: 12, ring: true });
                    self.particles.push(Particle { wx: x1 as f32, wy: y1 as f32, wz: (ez1 + 4) as f32, vwx: 0.0, vwy: 0.0, vwz: 0.0, r: 18.0, col: 0x67e8f9, life: 14, max_life: 14, ring: true });
                }
                VEV_JUMP_TAKEOFF | VEV_JUMP_LAND => {
                    let r = if ev.kind == VEV_JUMP_LAND { 28.0 } else { 14.0 };
                    self.particles.push(Particle { wx: x0 as f32, wy: y0 as f32, wz: (ez0 + 2) as f32, vwx: 0.0, vwy: 0.0, vwz: 0.0, r, col: 0xfb923c, life: 12, max_life: 12, ring: true });
                }
                VEV_FLOAT_TEXT => {
                    self.floats.push(FloatTxt { wx: x0, wy: y0, wz: (ez0 + 24) as f32, text: ev.text, col: if ev.team == 0 { 0x67e8f9 } else { 0xfca5a5 }, life: 36 });
                }
                _ => {}
            }
        }
        if self.particles.len() > 400 { self.particles.drain(0..(self.particles.len() - 400)); }
        if self.beams.len() > 160 { self.beams.drain(0..(self.beams.len() - 160)); }
        if self.floats.len() > 40 { self.floats.drain(0..(self.floats.len() - 40)); }
        if self.explosions.len() > 64 { self.explosions.drain(0..(self.explosions.len() - 64)); }
    }

    /// O(1) per-angle mapped 3D world muzzle coordinate for any unit (`assets/muzzle_offsets.json`
    /// pre-indexed by facing inside `UnitSheet::muzzle_offsets`).
    #[inline]
    fn atlas_muzzle_world(&self, s: &SimState, u: usize, seq: u32, fam: u8) -> (f32, f32, f32) {
        let wx = (s.u_x[u] as f32) * (1.0 / 256.0);
        let wy = (s.u_y[u] as f32) * (1.0 / 256.0);
        let ez = world_elev_z(s, wx.round() as i32, wy.round() as i32) as f32;
        let stories = Simulation::unit_garrison_stories(s, u);
        if stories > 0 {
            return (wx, wy, ez + (BLDG_ROOF_Z_PX[stories] as f32));
        }
        let ut = s.u_type[u];
        let def = &UNIT_DEFS[ut as usize];
        let sheet = self.atlas.unit_sheet(ut);
        let raw_hdg = if sheet.turret.is_some() { s.u_turret_heading[u] } else { s.u_heading[u] };
        let barrel_idx = if matches!(ut, 131 | 80) {
            if fam == DMG_KINETIC_AP { 0 } else { 1 }
        } else {
            (seq & 1) as usize
        };
        let (iso_dx, iso_dy) = self.atlas.muzzle_iso_offset(ut, raw_hdg, barrel_idx);
        let air_lift = if def.is_air { 32.0 } else { 0.0 };
        // Exact isometric identity: shifting `(wx, wy, wz)` by `(+iso_dx*0.5, -iso_dx*0.5, -iso_dy)`
        // projects strictly to `(unit_sx + iso_dx * zoom, unit_sy + iso_dy * zoom)` at EVERY zoom!
        (wx + iso_dx * 0.5, wy - iso_dx * 0.5, ez + air_lift - iso_dy)
    }

    /// Fire a weapon-accurate directional muzzle flash sprite + animated shot directly from one
    /// individual soldier's mapped per-angle weapon tip and trigger THAT soldier's recoil pose!
    fn emit_individual_soldier_shot(&mut self, shot: PendingSoldierShot) {
        let slot = shot.unit_idx * 5 + shot.member_idx;
        if slot >= self.squad_members.len() || !self.squad_members[slot].inited {
            return;
        }
        let def = &UNIT_DEFS[(shot.unit_type as usize).min(NUM_UNIT_TYPES - 1)];
        let sm = &mut self.squad_members[slot];
        let ang_rad = ((shot.ty as f32) - sm.wy).atan2((shot.tx as f32) - sm.wx);
        sm.heading = ((ang_rad * (256.0 / std::f32::consts::TAU)).round() as i32 & 255) as i16;
        sm.fire_timer = 10;
        let sm_wx = sm.wx;
        let sm_wy = sm.wy;
        let sm_hdg = sm.heading;

        // O(1) per-angle mapped firing offset straight from `UnitSheet::muzzle_offsets[dir]`!
        let (iso_dx, iso_dy) = self.atlas.muzzle_iso_offset(shot.unit_type, sm_hdg, 0);
        let mx = sm_wx + iso_dx * 0.5;
        let my = sm_wy - iso_dx * 0.5;
        let mz = (shot.ez0 as f32) - iso_dy;

        let (vfx_kind, vfx_scale, core_rgb, glow_rgb) = weapon_fx::classify_weapon_vfx(def, shot.dmg_fam, false);
        let dx = (shot.tx as f32) - mx;
        let dy = (shot.ty as f32) - my;
        let dl = dx.hypot(dy).max(1.0);
        let (dir_x, dir_y) = (dx / dl, dy / dl);

        let flash_dur = match vfx_kind {
            WeaponVfxKind::Flamer | WeaponVfxKind::RocketBackblast => 12,
            WeaponVfxKind::RailgunPlasma | WeaponVfxKind::BioSonic => 10,
            _ => 8,
        };
        self.muzzle_flashes.push(ActiveMuzzleFlash {
            wx: mx,
            wy: my,
            wz: mz,
            dir_x,
            dir_y,
            kind: vfx_kind,
            tint_rgb: glow_rgb,
            scale: vfx_scale,
            variant: shot.variant % 3,
            age: 0,
            max_age: flash_dur,
        });

        // Fast individual flying tracer / railgun beam / rolling flamer / sonic pulse from THIS trooper's barrel!
        // (Rockets & lobbed AGL grenades fly via the real arcing Pass 9 sim projectile.)
        if vfx_kind != WeaponVfxKind::RocketBackblast && shot.dmg_fam != DMG_HE_BLAST {
            let shot_dur = match vfx_kind {
                WeaponVfxKind::Flamer => 13,
                WeaponVfxKind::RailgunPlasma | WeaponVfxKind::BioSonic => 9,
                _ => ((dl / 22.0).round() as i32).clamp(6, 12),
            };
            self.visual_shots.push(VisualShot {
                x0: mx, y0: my, z0: mz,
                x1: shot.tx as f32, y1: shot.ty as f32, z1: shot.tz as f32,
                kind: vfx_kind, core_rgb, glow_rgb,
                caliber: vfx_scale, age: 0, max_age: shot_dur,
            });
        }
    }

    pub fn step_fx(&mut self) {
        self.armory.turntable_frame = self.armory.turntable_frame.wrapping_add(1);
        if self.toast_timer > 0 { self.toast_timer -= 1; }
        for sm in &mut self.squad_members {
            if sm.fire_timer > 0 {
                sm.fire_timer -= 1;
            }
        }
        if !self.pending_squad_shots.is_empty() {
            let mut ready = Vec::new();
            self.pending_squad_shots.retain_mut(|ps| {
                ps.delay_fx -= 1;
                if ps.delay_fx <= 0 {
                    ready.push(*ps);
                    false
                } else {
                    true
                }
            });
            for shot in ready {
                self.emit_individual_soldier_shot(shot);
            }
        }
        self.muzzle_flashes.retain_mut(|fl| { fl.age += 1; fl.age < fl.max_age });
        self.visual_shots.retain_mut(|vs| { vs.age += 1; vs.age < vs.max_age });
        if self.muzzle_flashes.len() > 140 { self.muzzle_flashes.drain(0..(self.muzzle_flashes.len() - 140)); }
        if self.visual_shots.len() > 180 { self.visual_shots.drain(0..(self.visual_shots.len() - 180)); }
        self.particles.retain_mut(|p| {
            p.wx += p.vwx; p.wy += p.vwy; p.wz += p.vwz;
            p.vwx *= 0.90; p.vwy *= 0.90; p.vwz -= 0.16;
            p.life -= 1;
            p.life > 0
        });
        self.beams.retain_mut(|b| { b.life -= 1; b.life > 0 });
        self.floats.retain_mut(|f| { f.wz += 0.65; f.life -= 1; f.life > 0 });
        self.explosions.retain_mut(|e| { e.age += 1; e.age < e.max_age });
        for c in &mut self.droid_corpses {
            if c.spark_ttl > 0 {
                c.spark_ttl -= 1;
            }
        }
        // Step plunging shot-down drones / VTOLs toward ground impact + post-crash scorch/fire decay!
        let mut crash_impacts: Vec<(i32, i32, bool)> = Vec::new();
        for cw in &mut self.crashed_air {
            if cw.fall_t < 1.0 {
                cw.fall_t = (cw.fall_t + 0.11).min(1.0);
                cw.wx = (cw.wx + cw.vx).clamp(16.0, (WORLD_W_PX - 16) as f32);
                cw.wy = (cw.wy + cw.vy).clamp(16.0, (WORLD_H_PX - 16) as f32);
                cw.heading = (cw.heading + if (cw.variant & 1) == 0 { 9 } else { -11 }) & 255;
                if cw.fall_t >= 1.0 {
                    crash_impacts.push((cw.wx.round() as i32, cw.wy.round() as i32, cw.sunken));
                }
            } else if cw.burn_ttl > 0 {
                cw.burn_ttl -= 1;
            }
        }
        for (ix_w, iy_w, sunken) in crash_impacts {
            if !sunken && self.scorch_marks.len() < 240 {
                let sr = 9i32;
                self.scorch_marks.push((ix_w, iy_w, sr));
                let (ix, iy) = world_to_iso(ix_w, iy_w);
                Self::stamp_scorch_iso(&mut self.iso_ground_cache, ISO_W, ISO_H, ix, iy, sr);
                if self.iso_ground_hi.len() == ISO_W_HI * ISO_H_HI {
                    Self::stamp_scorch_iso(&mut self.iso_ground_hi, ISO_W_HI, ISO_H_HI, ix * 2, iy * 2, sr * 2);
                }
            }
            for k in 0..6 {
                let ang = (k as f32) * (std::f32::consts::TAU / 6.0);
                self.particles.push(Particle {
                    wx: ix_w as f32, wy: iy_w as f32, wz: 4.0,
                    vwx: ang.cos() * 1.4, vwy: ang.sin() * 1.4, vwz: 1.6 + (k % 3) as f32 * 0.5,
                    r: 2.2, col: if sunken { 0x67e8f9 } else if (k & 1) == 0 { 0xfef08a } else { 0xf97316 },
                    life: 14, max_life: 14, ring: false,
                });
            }
        }
    }

    // ---- Dynamic-width low-level pixel primitives ----
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = (x + w).min(self.fb_w as i32).max(0) as usize;
        let y1 = (y + h).min(self.fb_h as i32).max(0) as usize;
        if x0 >= x1 || y0 >= y1 { return; }
        let fw = self.fb_w;
        for py in y0..y1 {
            let off = py * fw;
            self.fb[(off + x0)..(off + x1)].fill(col);
        }
    }

    fn fill_rect_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32, alpha: u32) {
        if alpha == 0 { return; }
        if alpha >= 255 {
            self.fill_rect(x, y, w, h, col);
            return;
        }
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = (x + w).min(self.fb_w as i32).max(0) as usize;
        let y1 = (y + h).min(self.fb_h as i32).max(0) as usize;
        if x0 >= x1 || y0 >= y1 { return; }
        let fw = self.fb_w;
        let inv = 256 - alpha;
        let src_rb_a = (col & 0x00FF_00FF) * alpha;
        let src_g_a = (col & 0x0000_FF00) * alpha;
        for py in y0..y1 {
            let off = py * fw;
            for dst in &mut self.fb[(off + x0)..(off + x1)] {
                *dst = blend_alpha_prescaled(*dst, inv, src_rb_a, src_g_a);
            }
        }
    }

    /// Ultra-fast clipped 2D screen-space SWAR alpha triangle rasterizer (strip-compatible!).
    #[allow(clippy::too_many_arguments)]
    fn fill_triangle_alpha_strip(
        fb: &mut [u32],
        fw: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        p0: (i32, i32),
        p1: (i32, i32),
        p2: (i32, i32),
        col: u32,
        alpha: u32,
    ) {
        if alpha == 0 || fw == 0 { return; }
        let mut pts = [p0, p1, p2];
        if pts[1].1 < pts[0].1 { pts.swap(0, 1); }
        if pts[2].1 < pts[1].1 { pts.swap(1, 2); }
        if pts[1].1 < pts[0].1 { pts.swap(0, 1); }
        let (ax, ay) = pts[0];
        let (bx, by) = pts[1];
        let (cx, cy) = pts[2];
        if cy == ay { return; }

        let fw_i = fw as i32;
        let y_start = ay.max(clip_y0);
        let y_end = cy.min(clip_y1 - 1);
        if y_start > y_end { return; }

        let inv = 256 - alpha;
        let src_rb_a = (col & 0x00FF_00FF) * alpha;
        let src_g_a = (col & 0x0000_FF00) * alpha;

        let inv_ac = (cx - ax) as f32 / (cy - ay).max(1) as f32;
        let dy_ab = by - ay;
        let dy_bc = cy - by;
        let inv_ab = if dy_ab > 0 { (bx - ax) as f32 / dy_ab as f32 } else { 0.0 };
        let inv_bc = if dy_bc > 0 { (cx - bx) as f32 / dy_bc as f32 } else { 0.0 };

        let ax_f = ax as f32;
        let bx_f = bx as f32;
        for y in y_start..=y_end {
            let x_long = (ax_f + inv_ac * (y - ay) as f32) as i32;
            let x_short = if y < by {
                if dy_ab > 0 { (ax_f + inv_ab * (y - ay) as f32) as i32 } else { bx }
            } else if dy_bc > 0 {
                (bx_f + inv_bc * (y - by) as f32) as i32
            } else {
                cx
            };
            let lx = x_long.min(x_short).max(0) as usize;
            let rx = x_long.max(x_short).min(fw_i - 1).max(0) as usize;
            if lx >= rx { continue; }
            let row = ((y - y_off) as usize) * fw;
            for dst in &mut fb[(row + lx)..(row + rx)] {
                *dst = blend_alpha_prescaled(*dst, inv, src_rb_a, src_g_a);
            }
        }
    }

    fn fill_triangle_alpha(&mut self, p0: (i32, i32), p1: (i32, i32), p2: (i32, i32), col: u32, alpha: u32) {
        Self::fill_triangle_alpha_strip(
            &mut self.fb, self.fb_w, 0, self.layout.map_y0, self.layout.map_y1,
            p0, p1, p2, col, alpha,
        );
    }

    /// Blit a pre-baked volumetric ARGB pixel-art sprite with optional horizontal mirror (`flip_x`),
    /// per-row non-transparent span clipping (`sp.row_bounds`), SWAR blending, and strip-offset support!
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blit_alpha_sprite_ex_strip(
        fb: &mut [u32],
        fb_w: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        sp: &Sprite,
        dst_ax: i32,
        dst_ay: i32,
        scale: f32,
        global_alpha: u32,
        flip_x: bool,
    ) {
        if global_alpha < 4 || scale <= 0.05 || fb_w == 0 || sp.w == 0 || sp.h == 0 { return; }
        let dw = ((sp.w as f32) * scale).round() as i32;
        let dh = ((sp.h as f32) * scale).round() as i32;
        if dw <= 0 || dh <= 0 { return; }
        let ax = if flip_x { (sp.w as i32) - 1 - sp.anchor_x } else { sp.anchor_x };
        let x0 = dst_ax - ((ax as f32) * scale).round() as i32;
        let y0 = dst_ay - ((sp.anchor_y as f32) * scale).round() as i32;

        let py_start = y0.max(clip_y0);
        let py_end = (y0 + dh).min(clip_y1);
        let px_start = x0.max(0);
        let px_end = (x0 + dw).min(fb_w as i32);
        if py_start >= py_end || px_start >= px_end { return; }

        let step_fp = (65536.0 / scale).round().max(1.0) as i32;
        let max_sx = (sp.w - 1) as i32;
        let max_sy = (sp.h - 1) as i32;
        let mut sy_fp = (py_start - y0) * step_fp;
        let has_bounds = sp.row_bounds.len() == sp.h;
        let full_alpha = global_alpha >= 255;

        if !flip_x {
            for py in py_start..py_end {
                let sy = ((sy_fp >> 16).min(max_sy)) as usize;
                sy_fp += step_fp;
                let (rx0, rx1) = if has_bounds {
                    let (bx0, bx1) = sp.row_bounds[sy];
                    if bx0 >= bx1 { continue; }
                    let a = (x0 + ((bx0 as f32) * scale).floor() as i32 - 1).max(px_start);
                    let b = (x0 + ((bx1 as f32) * scale).ceil() as i32 + 1).min(px_end);
                    if a >= b { continue; }
                    (a, b)
                } else {
                    (px_start, px_end)
                };
                let srow = &sp.pixels[(sy * sp.w)..((sy + 1) * sp.w)];
                let drow = ((py - y_off) as usize) * fb_w;
                let dst_slice = &mut fb[(drow + rx0 as usize)..(drow + rx1 as usize)];
                let mut sx_fp = (rx0 - x0) * step_fp;
                if full_alpha {
                    for dst in dst_slice {
                        let sx = ((sx_fp >> 16).min(max_sx)) as usize;
                        sx_fp += step_fp;
                        let p = srow[sx];
                        let sa = p >> 24;
                        if sa < 6 { continue; }
                        let rgb = p & 0x00ff_ffff;
                        if sa >= 254 {
                            *dst = rgb;
                        } else {
                            *dst = blend_alpha(*dst, rgb, sa);
                        }
                    }
                } else {
                    for dst in dst_slice {
                        let sx = ((sx_fp >> 16).min(max_sx)) as usize;
                        sx_fp += step_fp;
                        let p = srow[sx];
                        let sa = p >> 24;
                        if sa < 6 { continue; }
                        let eff_a = (sa * global_alpha) >> 8;
                        if eff_a < 4 { continue; }
                        *dst = blend_alpha(*dst, p & 0x00ff_ffff, eff_a.min(255));
                    }
                }
            }
        } else {
            let sp_w_i = sp.w as i32;
            for py in py_start..py_end {
                let sy = ((sy_fp >> 16).min(max_sy)) as usize;
                sy_fp += step_fp;
                let (rx0, rx1) = if has_bounds {
                    let (bx0, bx1) = sp.row_bounds[sy];
                    if bx0 >= bx1 { continue; }
                    let fbx0 = sp_w_i - bx1 as i32;
                    let fbx1 = sp_w_i - bx0 as i32;
                    let a = (x0 + ((fbx0 as f32) * scale).floor() as i32 - 1).max(px_start);
                    let b = (x0 + ((fbx1 as f32) * scale).ceil() as i32 + 1).min(px_end);
                    if a >= b { continue; }
                    (a, b)
                } else {
                    (px_start, px_end)
                };
                let srow = &sp.pixels[(sy * sp.w)..((sy + 1) * sp.w)];
                let drow = ((py - y_off) as usize) * fb_w;
                let dst_slice = &mut fb[(drow + rx0 as usize)..(drow + rx1 as usize)];
                let mut sx_fp = (rx0 - x0) * step_fp;
                if full_alpha {
                    for dst in dst_slice {
                        let raw_sx = (sx_fp >> 16).min(max_sx);
                        sx_fp += step_fp;
                        let sx = (max_sx - raw_sx) as usize;
                        let p = srow[sx];
                        let sa = p >> 24;
                        if sa < 6 { continue; }
                        let rgb = p & 0x00ff_ffff;
                        if sa >= 254 {
                            *dst = rgb;
                        } else {
                            *dst = blend_alpha(*dst, rgb, sa);
                        }
                    }
                } else {
                    for dst in dst_slice {
                        let raw_sx = (sx_fp >> 16).min(max_sx);
                        sx_fp += step_fp;
                        let sx = (max_sx - raw_sx) as usize;
                        let p = srow[sx];
                        let sa = p >> 24;
                        if sa < 6 { continue; }
                        let eff_a = (sa * global_alpha) >> 8;
                        if eff_a < 4 { continue; }
                        *dst = blend_alpha(*dst, p & 0x00ff_ffff, eff_a.min(255));
                    }
                }
            }
        }
    }

    fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        if w <= 0 || h <= 0 { return; }
        self.fill_rect(x, y, w, 1, col);
        self.fill_rect(x, y + h - 1, w, 1, col);
        self.fill_rect(x, y, 1, h, col);
        self.fill_rect(x + w - 1, y, 1, h, col);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_line_clipped(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, col: u32, alpha: u32, additive: bool) {
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let (mut x, mut y) = (x0, y0);
        let fw = self.fb_w;
        let fw_i = fw as i32;
        let my0 = self.layout.map_y0;
        let my1 = self.layout.map_y1;
        for _ in 0..3200 {
            if x >= 0 && x < fw_i && y >= my0 && y < my1 {
                let idx = (y as usize) * fw + (x as usize);
                self.fb[idx] = if additive { blend_add(self.fb[idx], col, alpha) }
                    else if alpha >= 255 { col }
                    else { blend_alpha(self.fb[idx], col, alpha) };
            }
            if x == x1 && y == y1 { break; }
            let e2 = err << 1;
            if e2 >= dy { err += dy; x += sx; }
            if e2 <= dx { err += dx; y += sy; }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_dashed_line_clipped(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, col: u32, alpha: u32, dash_len: i32) {
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let (mut x, mut y) = (x0, y0);
        let fw = self.fb_w;
        let fw_i = fw as i32;
        let my0 = self.layout.map_y0;
        let my1 = self.layout.map_y1;
        let dlen = dash_len.max(2);
        for step in 0..3200 {
            if ((step / dlen) & 1) == 0 && x >= 0 && x < fw_i && y >= my0 && y < my1 {
                let idx = (y as usize) * fw + (x as usize);
                self.fb[idx] = if alpha >= 255 { col } else { blend_alpha(self.fb[idx], col, alpha) };
            }
            if x == x1 && y == y1 { break; }
            let e2 = err << 1;
            if e2 >= dy { err += dy; x += sx; }
            if e2 <= dx { err += dx; y += sy; }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_arrow_clipped(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, col: u32, alpha: u32, dashed: bool) {
        if dashed {
            self.draw_dashed_line_clipped(x0, y0, x1, y1, col, alpha, 5);
        } else {
            self.draw_line_clipped(x0, y0, x1, y1, col, alpha, false);
        }
        let vx = (x1 - x0) as f32;
        let vy = (y1 - y0) as f32;
        let len = (vx * vx + vy * vy).sqrt();
        if len >= 10.0 {
            let ux = vx / len;
            let uy = vy / len;
            let head = 8.0f32;
            let wing = 4.5f32;
            let bx = (x1 as f32) - ux * head;
            let by = (y1 as f32) - uy * head;
            let lx = (bx - uy * wing).round() as i32;
            let ly = (by + ux * wing).round() as i32;
            let rx = (bx + uy * wing).round() as i32;
            let ry = (by - ux * wing).round() as i32;
            self.draw_line_clipped(x1, y1, lx, ly, col, alpha, false);
            self.draw_line_clipped(x1, y1, rx, ry, col, alpha, false);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_iso_world_circle_outline_strip(
        fb: &mut [u32],
        fb_w: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        map_y0: i32,
        cam_x: f32,
        cam_y: f32,
        zoom: f32,
        wx: i32,
        wy: i32,
        wz: i32,
        r_world: i32,
        col: u32,
        alpha: u32,
        dashed: bool,
    ) {
        if r_world <= 0 || alpha == 0 { return; }
        let steps = (r_world * 4).clamp(28, 160);
        let fw_i = fb_w as i32;
        let inv = 256 - alpha;
        let src_rb_a = (col & 0x00FF_00FF) * alpha;
        let src_g_a = (col & 0x0000_FF00) * alpha;
        let opaque = alpha >= 255;
        for k in 0..steps {
            if dashed && ((k / 3) & 1) == 1 { continue; }
            let a = ((k * 256) / steps) as i16;
            let pxw = wx + ((cos_256(a) as i32 * r_world) >> 8);
            let pyw = wy + ((sin_256(a) as i32 * r_world) >> 8);
            let (ix, iy) = world_to_iso(pxw, pyw);
            let px = (((ix as f32) - cam_x) * zoom).round() as i32;
            let py = map_y0 + ((((iy - wz) as f32) - cam_y) * zoom).round() as i32;
            if px >= 0 && px < fw_i && py >= clip_y0 && py < clip_y1 {
                let idx = ((py - y_off) as usize) * fb_w + (px as usize);
                fb[idx] = if opaque { col } else { blend_alpha_prescaled(fb[idx], inv, src_rb_a, src_g_a) };
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_iso_world_circle_outline(&mut self, wx: i32, wy: i32, wz: i32, r_world: i32, col: u32, alpha: u32, dashed: bool) {
        Self::draw_iso_world_circle_outline_strip(
            &mut self.fb, self.fb_w, 0, self.layout.map_y0, self.layout.map_y1,
            self.layout.map_y0, self.cam_x, self.cam_y, self.zoom,
            wx, wy, wz, r_world, col, alpha, dashed,
        );
    }

    /// Zero-div analytic-span additive radial light pool on the isometric ground plane (SWAR blend_add!).
    /// Used for Blade Runner sodium-vapor streetlamps, storefront neon reflections & combat flash pools!
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_iso_world_circle_add_strip(
        fb: &mut [u32],
        fb_w: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        map_y0: i32,
        cam_x: f32,
        cam_y: f32,
        zoom: f32,
        wx: i32,
        wy: i32,
        wz: i32,
        r_world: i32,
        col: u32,
        max_alpha: u32,
    ) {
        if max_alpha < 3 || r_world <= 0 || fb_w == 0 { return; }
        let (ix, iy) = world_to_iso(wx, wy);
        let cx = (((ix as f32) - cam_x) * zoom).round() as i32;
        let cy = map_y0 + ((((iy - wz) as f32) - cam_y) * zoom).round() as i32;
        let rx = ((r_world as f32) * 1.414 * zoom).round() as i32;
        let ry = ((r_world as f32) * 0.707 * zoom).round() as i32;
        if rx <= 1 || ry <= 1 { return; }
        let y0 = (cy - ry).max(clip_y0);
        let y1 = (cy + ry).min(clip_y1 - 1);
        if y0 > y1 { return; }
        let fw_i = fb_w as i32;
        let x_min = (cx - rx).max(0);
        let x_max = (cx + rx).min(fw_i - 1);
        if x_min > x_max { return; }

        let rx_f = rx as f32;
        let inv_rx2 = 1.0f32 / (rx_f * rx_f);
        let inv_ry2 = 1.0f32 / ((ry as f32) * (ry as f32));
        let max_a_f = max_alpha as f32;

        for py in y0..=y1 {
            let dy = (py - cy) as f32;
            let ny2 = dy * dy * inv_ry2;
            let rem_y = 1.0 - ny2;
            if rem_y <= 0.0 { continue; }
            let dx_max = (rem_y.sqrt() * rx_f) as i32;
            let sx0 = (cx - dx_max).max(x_min);
            let sx1 = (cx + dx_max).min(x_max);
            if sx0 > sx1 { continue; }
            let off = ((py - y_off) as usize) * fb_w;
            let row = &mut fb[(off + sx0 as usize)..=(off + sx1 as usize)];
            let mut dx = (sx0 - cx) as f32;
            for dst in row {
                let rem = rem_y - dx * dx * inv_rx2;
                dx += 1.0;
                if rem > 0.0 {
                    let a = (rem * rem * max_a_f) as u32;
                    if a >= 2 {
                        *dst = blend_add(*dst, col, a);
                    }
                }
            }
        }
    }

    fn draw_iso_world_circle_add(&mut self, wx: i32, wy: i32, wz: i32, r_world: i32, col: u32, max_alpha: u32) {
        Self::draw_iso_world_circle_add_strip(
            &mut self.fb, self.fb_w, 0, self.layout.map_y0, self.layout.map_y1,
            self.layout.map_y0, self.cam_x, self.cam_y, self.zoom,
            wx, wy, wz, r_world, col, max_alpha,
        );
    }

    /// Additive triangle rasterizer with smooth distance falloff from apex `p0` & subtle Bayer grain
    /// for Blade Runner / Brigador volumetric vehicle & mech sodium-amber headlight cones (zero idiv!).
    fn fill_triangle_add_beam(&mut self, p0: (i32, i32), p1: (i32, i32), p2: (i32, i32), col: u32, max_alpha: u32) {
        if max_alpha < 3 { return; }
        let mut pts = [p0, p1, p2];
        if pts[1].1 < pts[0].1 { pts.swap(0, 1); }
        if pts[2].1 < pts[1].1 { pts.swap(1, 2); }
        if pts[1].1 < pts[0].1 { pts.swap(0, 1); }
        let (ax, ay) = pts[0];
        let (bx, by) = pts[1];
        let (cx, cy) = pts[2];
        if cy == ay { return; }

        let my0 = self.layout.map_y0;
        let my1 = self.layout.map_y1;
        let fw_i = self.fb_w as i32;
        let fw = self.fb_w;
        let y_start = ay.max(my0);
        let y_end = cy.min(my1 - 1);
        if y_start > y_end { return; }

        let mid_x = (p1.0 + p2.0) / 2;
        let mid_y = (p1.1 + p2.1) / 2;
        let mdx = (mid_x - p0.0) as f32;
        let mdy = (mid_y - p0.1) as f32;
        let max_d2 = (mdx * mdx + mdy * mdy).max(64.0);
        let alpha_per_d2 = (max_alpha as f32) / max_d2;

        let inv_ac = (cx - ax) as f32 / (cy - ay).max(1) as f32;
        let dy_ab = by - ay;
        let dy_bc = cy - by;
        let inv_ab = if dy_ab > 0 { (bx - ax) as f32 / dy_ab as f32 } else { 0.0 };
        let inv_bc = if dy_bc > 0 { (cx - bx) as f32 / dy_bc as f32 } else { 0.0 };
        let ax_f = ax as f32;
        let bx_f = bx as f32;

        for y in y_start..=y_end {
            let x_long = (ax_f + inv_ac * (y - ay) as f32) as i32;
            let x_short = if y < by {
                if dy_ab > 0 { (ax_f + inv_ab * (y - ay) as f32) as i32 } else { bx }
            } else if dy_bc > 0 {
                (bx_f + inv_bc * (y - by) as f32) as i32
            } else {
                cx
            };
            let lx = x_long.min(x_short).max(0);
            let rx = x_long.max(x_short).min(fw_i - 1);
            if lx >= rx { continue; }
            let row = (y as usize) * fw;
            let dy0 = (y - p0.1) as f32;
            let rem_y = max_d2 - dy0 * dy0;
            if rem_y <= 0.0 { continue; }
            let y_par = (y & 1) as u32;
            let slice = &mut self.fb[(row + lx as usize)..(row + rx as usize)];
            let mut dx0 = (lx - p0.0) as f32;
            let mut x_par = (lx & 1) as u32;
            for dst in slice {
                let rem = rem_y - dx0 * dx0;
                dx0 += 1.0;
                let dither = (x_par ^ y_par) * 10;
                x_par ^= 1;
                if rem > 0.0 {
                    let a = ((rem * alpha_per_d2) as u32).saturating_sub(dither);
                    if a >= 3 {
                        *dst = blend_add(*dst, col, a);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_iso_world_circle_filled_strip(
        fb: &mut [u32],
        fb_w: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        map_y0: i32,
        cam_x: f32,
        cam_y: f32,
        zoom: f32,
        wx: i32,
        wy: i32,
        wz: i32,
        r_world: i32,
        col: u32,
        alpha: u32,
    ) {
        if alpha == 0 || r_world <= 0 || fb_w == 0 { return; }
        let (ix, iy) = world_to_iso(wx, wy);
        let cx = (((ix as f32) - cam_x) * zoom).round() as i32;
        let cy = map_y0 + ((((iy - wz) as f32) - cam_y) * zoom).round() as i32;
        let rx = ((r_world as f32) * 1.414 * zoom).round() as i32;
        let ry = ((r_world as f32) * 0.707 * zoom).round() as i32;
        if rx <= 0 || ry <= 0 { return; }
        let y0 = (cy - ry).max(clip_y0);
        let y1 = (cy + ry).min(clip_y1 - 1);
        if y0 > y1 { return; }
        let fw_i = fb_w as i32;
        let x_min = (cx - rx).max(0);
        let x_max = (cx + rx).min(fw_i - 1);
        if x_min > x_max { return; }

        let rx_f = rx as f32;
        let inv_ry2 = 1.0f32 / ((ry as f32) * (ry as f32));
        let inv = 256 - alpha;
        let src_rb_a = (col & 0x00FF_00FF) * alpha;
        let src_g_a = (col & 0x0000_FF00) * alpha;

        for py in y0..=y1 {
            let dy = (py - cy) as f32;
            let rem = 1.0 - dy * dy * inv_ry2;
            if rem < 0.0 { continue; }
            let dx_max = (rem.sqrt() * rx_f) as i32;
            let sx0 = (cx - dx_max).max(x_min);
            let sx1 = (cx + dx_max).min(x_max);
            if sx0 > sx1 { continue; }
            let off = ((py - y_off) as usize) * fb_w;
            for dst in &mut fb[(off + sx0 as usize)..=(off + sx1 as usize)] {
                *dst = blend_alpha_prescaled(*dst, inv, src_rb_a, src_g_a);
            }
        }
    }

    fn draw_iso_world_circle_filled(&mut self, wx: i32, wy: i32, wz: i32, r_world: i32, col: u32, alpha: u32) {
        Self::draw_iso_world_circle_filled_strip(
            &mut self.fb, self.fb_w, 0, self.layout.map_y0, self.layout.map_y1,
            self.layout.map_y0, self.cam_x, self.cam_y, self.zoom,
            wx, wy, wz, r_world, col, alpha,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_iso_world_arc(&mut self, wx: i32, wy: i32, wz: i32, r_world: i32, start256: i32, len256: i32, col: u32) {
        let fw = self.fb_w;
        let fw_i = fw as i32;
        let my0 = self.layout.map_y0;
        let my1 = self.layout.map_y1;
        for k in 0..=len256 {
            let a = ((start256 + k) & 255) as i16;
            let pxw = wx + ((cos_256(a) as i32 * r_world) >> 8);
            let pyw = wy + ((sin_256(a) as i32 * r_world) >> 8);
            let (px, py) = self.world3_to_fb(pxw, pyw, wz);
            if px >= 1 && px < fw_i - 1 && py > my0 && py < my1 - 1 {
                let idx = (py as usize) * fw + (px as usize);
                self.fb[idx] = col;
                self.fb[idx + 1] = col;
            }
        }
    }

    /// Ultra-fast 16.16 Fixed-Point DDA Sprite/Prop Blitter with:
    ///   - Per-row non-transparent `row_bounds` span skipping (skips empty sprite borders & corners!)
    ///   - SWAR 4-opaque fast-path (`(p0&p1&p2&p3) >= OPAQUE_FLAG`, zero divisions!)
    ///   - Exact branchless reciprocal division for `solid_cnt == 3` (`(x * 683) >> 11`, bit-exact 0..=765!)
    ///   - Strip-offset (`y_off`) support for zero-overhead parallel horizontal strip rendering!
    #[allow(clippy::too_many_arguments)]
    fn blit_anchored_strip(
        fb: &mut [u32],
        fb_w: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        pixels: &[u32],
        row_bounds: &[(u16, u16)],
        sw: usize,
        sh: usize,
        anchor_x: i32,
        anchor_y: i32,
        dst_ax: f32,
        dst_ay: f32,
        zoom: f32,
        ghost_alpha: u32,
    ) {
        if sw == 0 || sh == 0 || fb_w == 0 || zoom <= 1e-4 { return; }
        // Exact sub-pixel continuous anchor mapping: places texel center `(anchor_x + 0.5, anchor_y + 0.5)`
        // at exact continuous screen coordinate `(dst_ax, dst_ay)` matching the terrain pixel center
        // `(vx + 0.5) = (ix - cam_x) * zoom` with ZERO double-rounding and ZERO zoom-threshold shift!
        let x0_f = dst_ax - (anchor_x as f32 + 0.5) * zoom;
        let y0_f = dst_ay - (anchor_y as f32 + 0.5) * zoom;
        let x1_f = x0_f + (sw as f32) * zoom;
        let y1_f = y0_f + (sh as f32) * zoom;

        let py_start = (y0_f.floor() as i32).max(clip_y0);
        let py_end = (y1_f.ceil() as i32).min(clip_y1);
        let px_start = (x0_f.floor() as i32).max(0);
        let px_end = (x1_f.ceil() as i32).min(fb_w as i32);
        if py_start >= py_end || px_start >= px_end { return; }

        let inv_zoom = 1.0 / zoom;
        let step_fp = (65536.0 * inv_zoom).round().max(1.0) as i32;
        let max_sx = (sw - 1) as i32;
        let max_sy = (sh - 1) as i32;
        let mut sy_fp = (((py_start as f32 + 0.5 - y0_f) * inv_zoom) * 65536.0).round() as i32;
        let has_bounds = row_bounds.len() == sh;
        let full_opaque = ghost_alpha >= 255;

        if zoom < 0.72 && sw >= 32 && sh >= 32 {
            // Symmetric zero-bias 2x2 area-filtered downsample centered EXACTLY on `sy_fp / sx_fp`
            // (samples `[pos - 0.25*step, pos + 0.25*step]` -> ZERO shift when crossing zoom = 0.72!)
            let q_step = step_fp >> 2;
            let cov1_a = (155 * ghost_alpha) >> 8;
            let cov2_a = (225 * ghost_alpha) >> 8;
            let cov3_a = (255 * ghost_alpha) >> 8;
            let cov3_solid = cov3_a >= 250;

            for py in py_start..py_end {
                let sy0 = ((sy_fp - q_step) >> 16).clamp(0, max_sy) as usize;
                let sy1 = ((sy_fp + q_step) >> 16).clamp(0, max_sy) as usize;
                sy_fp += step_fp;

                let (rx0, rx1) = if has_bounds {
                    let (a0, a1) = row_bounds[sy0];
                    let (b0, b1) = row_bounds[sy1];
                    let (bx0, bx1) = if a0 >= a1 {
                        if b0 >= b1 { continue; }
                        (b0, b1)
                    } else if b0 >= b1 {
                        (a0, a1)
                    } else {
                        (a0.min(b0), a1.max(b1))
                    };
                    let ra = ((x0_f + (bx0 as f32) * zoom).floor() as i32 - 2).max(px_start);
                    let rb = ((x0_f + (bx1 as f32) * zoom).ceil() as i32 + 1).min(px_end);
                    if ra >= rb { continue; }
                    (ra, rb)
                } else {
                    (px_start, px_end)
                };

                let srow0 = &pixels[(sy0 * sw)..((sy0 + 1) * sw)];
                let srow1 = &pixels[(sy1 * sw)..((sy1 + 1) * sw)];
                let drow = ((py - y_off) as usize) * fb_w;
                let dst_slice = &mut fb[(drow + rx0 as usize)..(drow + rx1 as usize)];
                let mut sx_fp = (((rx0 as f32 + 0.5 - x0_f) * inv_zoom) * 65536.0).round() as i32;

                if cov3_solid {
                    for dst in dst_slice {
                        let sx0 = ((sx_fp - q_step) >> 16).clamp(0, max_sx) as usize;
                        let sx1 = ((sx_fp + q_step) >> 16).clamp(0, max_sx) as usize;
                        sx_fp += step_fp;

                        let p0 = srow0[sx0];
                        let p1 = srow0[sx1];
                        let p2 = srow1[sx0];
                        let p3 = srow1[sx1];
                        if (p0 | p1 | p2 | p3) == 0 {
                            continue;
                        }
                        if (p0 & p1 & p2 & p3) >= OPAQUE_FLAG {
                            let rb = (((p0 & 0x00FF_00FF) + (p1 & 0x00FF_00FF) + (p2 & 0x00FF_00FF) + (p3 & 0x00FF_00FF)) >> 2) & 0x00FF_00FF;
                            let g = (((p0 & 0x0000_FF00) + (p1 & 0x0000_FF00) + (p2 & 0x0000_FF00) + (p3 & 0x0000_FF00)) >> 2) & 0x0000_FF00;
                            *dst = rb | g;
                            continue;
                        }

                        let mut rb_sum = 0u32;
                        let mut g_sum = 0u32;
                        let mut solid_cnt = 0u32;
                        let mut sh_cnt = 0u32;
                        for p in [p0, p1, p2, p3] {
                            if p >= OPAQUE_FLAG {
                                rb_sum += p & 0x00FF_00FF;
                                g_sum += p & 0x0000_FF00;
                                solid_cnt += 1;
                            } else if p == SHADOW_FLAG {
                                sh_cnt += 1;
                            }
                        }

                        if solid_cnt > 0 {
                            match solid_cnt {
                                1 => *dst = blend_alpha(*dst, rb_sum | g_sum, cov1_a),
                                2 => {
                                    let rgb = ((rb_sum >> 1) & 0x00FF_00FF) | ((g_sum >> 1) & 0x0000_FF00);
                                    *dst = blend_alpha(*dst, rgb, cov2_a);
                                }
                                _ => {
                                    let r = ((rb_sum >> 16) * 683) >> 11;
                                    let g = ((g_sum >> 8) * 683) >> 11;
                                    let b = ((rb_sum & 0xFFFF) * 683) >> 11;
                                    *dst = (r << 16) | (g << 8) | b;
                                }
                            }
                        } else if sh_cnt > 0 {
                            let sh_a = match sh_cnt {
                                1 => 46,
                                2 => 86,
                                3 => 118,
                                _ => 142,
                            };
                            *dst = blend_black(*dst, sh_a);
                        }
                    }
                } else {
                    for dst in dst_slice {
                        let sx0 = ((sx_fp - q_step) >> 16).clamp(0, max_sx) as usize;
                        let sx1 = ((sx_fp + q_step) >> 16).clamp(0, max_sx) as usize;
                        sx_fp += step_fp;

                        let p0 = srow0[sx0];
                        let p1 = srow0[sx1];
                        let p2 = srow1[sx0];
                        let p3 = srow1[sx1];
                        if (p0 | p1 | p2 | p3) == 0 {
                            continue;
                        }
                        if (p0 & p1 & p2 & p3) >= OPAQUE_FLAG {
                            let rb = (((p0 & 0x00FF_00FF) + (p1 & 0x00FF_00FF) + (p2 & 0x00FF_00FF) + (p3 & 0x00FF_00FF)) >> 2) & 0x00FF_00FF;
                            let g = (((p0 & 0x0000_FF00) + (p1 & 0x0000_FF00) + (p2 & 0x0000_FF00) + (p3 & 0x0000_FF00)) >> 2) & 0x0000_FF00;
                            *dst = blend_alpha(*dst, rb | g, cov3_a);
                            continue;
                        }

                        let mut rb_sum = 0u32;
                        let mut g_sum = 0u32;
                        let mut solid_cnt = 0u32;
                        let mut sh_cnt = 0u32;
                        for p in [p0, p1, p2, p3] {
                            if p >= OPAQUE_FLAG {
                                rb_sum += p & 0x00FF_00FF;
                                g_sum += p & 0x0000_FF00;
                                solid_cnt += 1;
                            } else if p == SHADOW_FLAG {
                                sh_cnt += 1;
                            }
                        }

                        if solid_cnt > 0 {
                            let (rgb, eff_a) = match solid_cnt {
                                1 => (rb_sum | g_sum, cov1_a),
                                2 => (((rb_sum >> 1) & 0x00FF_00FF) | ((g_sum >> 1) & 0x0000_FF00), cov2_a),
                                _ => {
                                    let r = ((rb_sum >> 16) * 683) >> 11;
                                    let g = ((g_sum >> 8) * 683) >> 11;
                                    let b = ((rb_sum & 0xFFFF) * 683) >> 11;
                                    ((r << 16) | (g << 8) | b, cov3_a)
                                }
                            };
                            *dst = blend_alpha(*dst, rgb, eff_a);
                        } else if sh_cnt > 0 {
                            let sh_a = match sh_cnt {
                                1 => 46,
                                2 => 86,
                                3 => 118,
                                _ => 142,
                            };
                            *dst = blend_black(*dst, sh_a);
                        }
                    }
                }
            }
            return;
        }

        // 1x Crisp Nearest-Neighbor DDA Path (zoom >= 0.72), exact sub-pixel centroid aligned with 2x2 path!
        for py in py_start..py_end {
            let sy = (sy_fp >> 16).clamp(0, max_sy) as usize;
            sy_fp += step_fp;
            let (rx0, rx1) = if has_bounds {
                let (bx0, bx1) = row_bounds[sy];
                if bx0 >= bx1 { continue; }
                let ra = ((x0_f + (bx0 as f32) * zoom).floor() as i32 - 1).max(px_start);
                let rb = ((x0_f + (bx1 as f32) * zoom).ceil() as i32 + 1).min(px_end);
                if ra >= rb { continue; }
                (ra, rb)
            } else {
                (px_start, px_end)
            };
            let srow = &pixels[(sy * sw)..((sy + 1) * sw)];
            let drow = ((py - y_off) as usize) * fb_w;
            let dst_slice = &mut fb[(drow + rx0 as usize)..(drow + rx1 as usize)];
            let mut sx_fp = (((rx0 as f32 + 0.5 - x0_f) * inv_zoom) * 65536.0).round() as i32;

            if full_opaque {
                for dst in dst_slice {
                    let sx = (sx_fp >> 16).clamp(0, max_sx) as usize;
                    sx_fp += step_fp;
                    let p = srow[sx];
                    if p == 0 { continue; }
                    if p >= OPAQUE_FLAG {
                        *dst = p & 0x00ff_ffff;
                    } else if p == SHADOW_FLAG {
                        *dst = blend_black(*dst, 136); // 256 - 120 = 136
                    }
                }
            } else {
                for dst in dst_slice {
                    let sx = (sx_fp >> 16).clamp(0, max_sx) as usize;
                    sx_fp += step_fp;
                    let p = srow[sx];
                    if p == 0 { continue; }
                    if p == SHADOW_FLAG {
                        *dst = blend_black(*dst, 136);
                    } else {
                        *dst = blend_alpha(*dst, p & 0x00ff_ffff, ghost_alpha);
                    }
                }
            }
        }
    }

    /// Smooth 8-bit RGBA sub-pixel continuous-anchor blitter for high-res 3D-baked unit sprites
    /// (Cycles anti-aliased edges + smooth translucent raytraced ground shadows, with premultiplied
    /// 2x2 area-filtered downsampling when zoomed out so dark shadows never halo bright armor!).
    #[allow(clippy::too_many_arguments)]
    fn blit_anchored_rgba_strip(
        fb: &mut [u32],
        fb_w: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        pixels: &[u32],
        row_bounds: &[(u16, u16)],
        sw: usize,
        sh: usize,
        anchor_x: i32,
        anchor_y: i32,
        dst_ax: f32,
        dst_ay: f32,
        zoom: f32,
        ghost_alpha: u32,
    ) {
        if sw == 0 || sh == 0 || fb_w == 0 || zoom <= 1e-4 || ghost_alpha < 4 { return; }
        let x0_f = dst_ax - (anchor_x as f32 + 0.5) * zoom;
        let y0_f = dst_ay - (anchor_y as f32 + 0.5) * zoom;
        let x1_f = x0_f + (sw as f32) * zoom;
        let y1_f = y0_f + (sh as f32) * zoom;

        let py_start = (y0_f.floor() as i32).max(clip_y0);
        let py_end = (y1_f.ceil() as i32).min(clip_y1);
        let px_start = (x0_f.floor() as i32).max(0);
        let px_end = (x1_f.ceil() as i32).min(fb_w as i32);
        if py_start >= py_end || px_start >= px_end { return; }

        let inv_zoom = 1.0 / zoom;
        let step_fp = (65536.0 * inv_zoom).round().max(1.0) as i32;
        let max_sx = (sw - 1) as i32;
        let max_sy = (sh - 1) as i32;
        let mut sy_fp = (((py_start as f32 + 0.5 - y0_f) * inv_zoom) * 65536.0).round() as i32;
        let has_bounds = row_bounds.len() == sh;
        let full_opaque = ghost_alpha >= 255;

        if zoom < 0.72 && sw >= 32 && sh >= 32 {
            let q_step = step_fp >> 2;
            for py in py_start..py_end {
                let sy0 = ((sy_fp - q_step) >> 16).clamp(0, max_sy) as usize;
                let sy1 = ((sy_fp + q_step) >> 16).clamp(0, max_sy) as usize;
                sy_fp += step_fp;

                let (rx0, rx1) = if has_bounds {
                    let (a0, a1) = row_bounds[sy0];
                    let (b0, b1) = row_bounds[sy1];
                    let (bx0, bx1) = if a0 >= a1 {
                        if b0 >= b1 { continue; }
                        (b0, b1)
                    } else if b0 >= b1 {
                        (a0, a1)
                    } else {
                        (a0.min(b0), a1.max(b1))
                    };
                    let ra = ((x0_f + (bx0 as f32) * zoom).floor() as i32 - 2).max(px_start);
                    let rb = ((x0_f + (bx1 as f32) * zoom).ceil() as i32 + 1).min(px_end);
                    if ra >= rb { continue; }
                    (ra, rb)
                } else {
                    (px_start, px_end)
                };

                let srow0 = &pixels[(sy0 * sw)..((sy0 + 1) * sw)];
                let srow1 = &pixels[(sy1 * sw)..((sy1 + 1) * sw)];
                let drow = ((py - y_off) as usize) * fb_w;
                let dst_slice = &mut fb[(drow + rx0 as usize)..(drow + rx1 as usize)];
                let mut sx_fp = (((rx0 as f32 + 0.5 - x0_f) * inv_zoom) * 65536.0).round() as i32;

                for dst in dst_slice {
                    let sx0 = ((sx_fp - q_step) >> 16).clamp(0, max_sx) as usize;
                    let sx1 = ((sx_fp + q_step) >> 16).clamp(0, max_sx) as usize;
                    sx_fp += step_fp;

                    let p0 = srow0[sx0];
                    let p1 = srow0[sx1];
                    let p2 = srow1[sx0];
                    let p3 = srow1[sx1];
                    if (p0 | p1 | p2 | p3) == 0 {
                        continue;
                    }
                    if (p0 & p1 & p2 & p3) >= 0xfe00_0000 {
                        let rb = (((p0 & 0x00FF_00FF) + (p1 & 0x00FF_00FF) + (p2 & 0x00FF_00FF) + (p3 & 0x00FF_00FF)) >> 2) & 0x00FF_00FF;
                        let g = (((p0 & 0x0000_FF00) + (p1 & 0x0000_FF00) + (p2 & 0x0000_FF00) + (p3 & 0x0000_FF00)) >> 2) & 0x0000_FF00;
                        let rgb = rb | g;
                        if full_opaque {
                            *dst = rgb;
                        } else {
                            *dst = blend_alpha(*dst, rgb, ghost_alpha);
                        }
                        continue;
                    }

                    let mut a_sum = 0u32;
                    let mut r_sum = 0u32;
                    let mut g_sum = 0u32;
                    let mut b_sum = 0u32;
                    for p in [p0, p1, p2, p3] {
                        let a = p >> 24;
                        if a > 0 {
                            a_sum += a;
                            r_sum += ((p >> 16) & 0xff) * a;
                            g_sum += ((p >> 8) & 0xff) * a;
                            b_sum += (p & 0xff) * a;
                        }
                    }
                    if a_sum < 12 { continue; }
                    let avg_a = (a_sum + 2) >> 2;
                    let out_a = if full_opaque { avg_a } else { (avg_a * ghost_alpha) >> 8 };
                    if out_a < 4 { continue; }
                    let rgb = ((r_sum / a_sum) << 16) | ((g_sum / a_sum) << 8) | (b_sum / a_sum);
                    if out_a >= 254 {
                        *dst = rgb;
                    } else {
                        *dst = blend_alpha(*dst, rgb, out_a.min(255));
                    }
                }
            }
            return;
        }

        for py in py_start..py_end {
            let sy = (sy_fp >> 16).clamp(0, max_sy) as usize;
            sy_fp += step_fp;
            let (rx0, rx1) = if has_bounds {
                let (bx0, bx1) = row_bounds[sy];
                if bx0 >= bx1 { continue; }
                let ra = ((x0_f + (bx0 as f32) * zoom).floor() as i32 - 1).max(px_start);
                let rb = ((x0_f + (bx1 as f32) * zoom).ceil() as i32 + 1).min(px_end);
                if ra >= rb { continue; }
                (ra, rb)
            } else {
                (px_start, px_end)
            };
            let srow = &pixels[(sy * sw)..((sy + 1) * sw)];
            let drow = ((py - y_off) as usize) * fb_w;
            let dst_slice = &mut fb[(drow + rx0 as usize)..(drow + rx1 as usize)];
            let mut sx_fp = (((rx0 as f32 + 0.5 - x0_f) * inv_zoom) * 65536.0).round() as i32;

            if full_opaque {
                for dst in dst_slice {
                    let sx = (sx_fp >> 16).clamp(0, max_sx) as usize;
                    sx_fp += step_fp;
                    let p = srow[sx];
                    let sa = p >> 24;
                    if sa < 4 { continue; }
                    let rgb = p & 0x00ff_ffff;
                    if sa >= 254 {
                        *dst = rgb;
                    } else {
                        *dst = blend_alpha(*dst, rgb, sa);
                    }
                }
            } else {
                for dst in dst_slice {
                    let sx = (sx_fp >> 16).clamp(0, max_sx) as usize;
                    sx_fp += step_fp;
                    let p = srow[sx];
                    let sa = p >> 24;
                    if sa < 4 { continue; }
                    let eff_a = (sa * ghost_alpha) >> 8;
                    if eff_a < 4 { continue; }
                    *dst = blend_alpha(*dst, p & 0x00ff_ffff, eff_a.min(255));
                }
            }
        }
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn blit_unit_sprite_strip(
        fb: &mut [u32],
        fb_w: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        sp: &Sprite,
        dst_ax: f32,
        dst_ay: f32,
        zoom: f32,
        ghost_alpha: u32,
    ) {
        if sp.has_partial_alpha {
            Self::blit_anchored_rgba_strip(
                fb, fb_w, y_off, clip_y0, clip_y1,
                &sp.pixels, &sp.row_bounds, sp.w, sp.h, sp.anchor_x, sp.anchor_y,
                dst_ax, dst_ay, zoom, ghost_alpha,
            );
        } else {
            Self::blit_anchored_strip(
                fb, fb_w, y_off, clip_y0, clip_y1,
                &sp.pixels, &sp.row_bounds, sp.w, sp.h, sp.anchor_x, sp.anchor_y,
                dst_ax, dst_ay, zoom, ghost_alpha,
            );
        }
    }

    /// Compute smooth per-building cutaway opacities strictly when active outside ground troops
    /// are actually obscured behind a building's screen silhouette (ZERO unoccluded zoom/cursor fades!).
    pub fn update_building_fades(&mut self, s: &SimState, _hovered_bldg: i16, blend_rate: f32) {
        let nb = (s.bldg_count as usize).min(MAX_BUILDINGS);
        let lay = self.layout;
        let zoom = self.zoom;

        // Pre-collect visible active outside ground units (and spread infantry soldiers) for O(B + U) occlusion checks!
        // Garrisoned squads (`u_garrison_bldg >= 0`) are hidden inside buildings and NEVER trigger cutaway fades.
        let mut vis_units: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(128);
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0
                || s.u_state[i] == STATE_EMBARKED
                || s.u_state[i] == STATE_GARRISONED
                || s.u_garrison_bldg[i] >= 0
            {
                continue;
            }
            if self.fog_of_war && s.u_team[i] == 1 && (s.u_spotted[i] & 1) == 0 { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            if def.is_air || s.u_state[i] == STATE_JUMPING { continue; }
            let (wx_f, wy_f) = self.unit_interp_world(s, i);
            let wx = wx_f.round() as i32;
            let wy = wy_f.round() as i32;
            let ez = world_elev_z(s, wx, wy);
            let (ux, uy) = self.world3_to_fb(wx, wy, ez + 6);
            if ux >= -40 && ux <= self.fb_w as i32 + 40 && uy >= lay.map_y0 - 40 && uy <= lay.map_y1 + 40 {
                vis_units.push((ux, uy, wx, wy));
            }
            // Also check individual spread infantry soldiers so a trooper behind a building corner triggers fade!
            if def.squad_size > 1 {
                let sz = (def.squad_size as i32).min(5);
                let max_hp = s.u_max_hp[i].max(1) as i32;
                let alive_men = (((s.u_hp[i] as i32) * sz + max_hp - 1) / max_hp).clamp(1, sz) as usize;
                for m in 0..alive_men {
                    let sm = self.squad_members[i * 5 + m];
                    if sm.wx <= 1.0 && sm.wy <= 1.0 { continue; }
                    let mwx = sm.wx.round() as i32;
                    let mwy = sm.wy.round() as i32;
                    let mez = world_elev_z(s, mwx, mwy);
                    let (mux, muy) = self.world3_to_fb(mwx, mwy, mez + 6);
                    if mux >= -40 && mux <= self.fb_w as i32 + 40 && muy >= lay.map_y0 - 40 && muy <= lay.map_y1 + 40 {
                        vis_units.push((mux, muy, mwx, mwy));
                    }
                }
            }
        }

        let rate = blend_rate.clamp(0.05, 1.0);
        for b in 0..nb {
            if s.b_active[b] == 0 {
                self.bldg_fade[b] = 1.0;
                continue;
            }
            let bx0 = (s.b_x[b] as i32) * TILE_PX;
            let by0 = (s.b_y[b] as i32) * TILE_PX;
            let bx1 = bx0 + (s.b_w[b] as i32) * TILE_PX;
            let by1 = by0 + (s.b_h[b] as i32) * TILE_PX;
            let ez = elev_z_px(s.building_base_elev(b));
            let st_tier = s.b_stories[b].min(3) as usize;
            let roof_h = BLDG_ROOF_Z_PX[st_tier] + 10;

            let (sx_left, _) = self.world3_to_fb(bx0, by1, ez);
            let (sx_right, _) = self.world3_to_fb(bx1, by0, ez);
            let (_, sy_top) = self.world3_to_fb(bx0, by0, ez + roof_h);
            let (_, sy_bot) = self.world3_to_fb(bx1, by1, ez);
            let pad = (6.0 * zoom).round() as i32;
            let x_min = sx_left - pad;
            let x_max = sx_right + pad;
            let y_min = sy_top;
            let y_max = sy_bot;

            let mut target = 1.0f32;
            if x_max >= 0 && x_min <= self.fb_w as i32 && y_max >= lay.map_y0 && y_min <= lay.map_y1 {
                // Fade ONLY when an active outside ground unit is obscured behind this building!
                let front_depth = bx1 + by1 - 6;
                for &(ux, uy, uwx, uwy) in &vis_units {
                    if ux >= x_min && ux <= x_max && uy >= y_min && uy <= y_max
                        && (uwx + uwy) < front_depth
                        && uwx < bx1 + 6 && uwy < by1 + 6
                    {
                        target = 0.28;
                        break;
                    }
                }
            }

            let cur = self.bldg_fade[b];
            let next = cur + (target - cur) * rate;
            self.bldg_fade[b] = if (target - next).abs() < 0.008 { target } else { next };
        }
    }

    // ========================================================================
    // Master Frame Render (Dynamic Resolution + Continuous Smooth Zoom)
    // ========================================================================
    pub fn render(
        &mut self,
        session: &GameSession,
        selected: &BTreeSet<usize>,
        paused: bool,
        speed: f32,
        audio_hud: AudioHudState,
        display: &DisplaySettings,
    ) {
        let s = &*session.state;
        self.menu.anim_time = (self.menu.anim_time + 1.0 / 60.0) % 100_000.0;

        // 0a. Full-Screen Studio Armory (C1-C5)
        if self.show_armory {
            self.armory.turntable_frame = self.armory.turntable_frame.wrapping_add(1);
            draw_studio_armory(
                &mut self.fb,
                self.fb_w,
                self.fb_h,
                &self.layout.armory,
                &mut self.armory,
                &self.atlas,
                self.mouse_fb_x,
                self.mouse_fb_y,
            );
            return;
        }

        // 0b. Keep legacy `show_launch_menu` flag cleanly synchronized with `menu.screen` for tests!
        if !self.show_launch_menu && matches!(self.menu.screen, MenuScreen::Title | MenuScreen::SkirmishSetup) {
            self.menu.screen = MenuScreen::InGame;
        } else if self.show_launch_menu && self.menu.screen == MenuScreen::InGame {
            self.menu.screen = MenuScreen::Title;
        }
        if s.winner != -1 && session.mode == SessionMode::Live && self.menu.screen == MenuScreen::InGame {
            self.menu.screen = MenuScreen::EndGame;
        }

        // 0c. Full-Screen Atmospheric Menus (ZERO battlefield / in-game HUD bleed-through!)
        let from_game_overlay = matches!(self.menu.screen, MenuScreen::Options | MenuScreen::FieldManual)
            && matches!(self.menu.return_screen, MenuScreen::Paused | MenuScreen::InGame);
        if self.menu.is_full_menu() && !from_game_overlay {
            let ctx = MenuRenderCtx {
                mouse_x: self.mouse_fb_x,
                mouse_y: self.mouse_fb_y,
                selected_map_id: self.selected_map_id,
                selected_ai_diff: self.selected_ai_diff,
                launch_ai_vs_ai: self.launch_ai_vs_ai,
                armory: &self.armory,
                atlas: &self.atlas,
                display,
                settings: &self.user_settings,
                sim: s,
            };
            draw_active_menu(&mut self.fb, self.fb_w, self.fb_h, &mut self.menu, &ctx);
            return;
        }
        let did_full_rebuild = s.map_id != self.cached_map_id || self.cached_terrain_ver < 0 || s.terrain_ver < self.cached_terrain_ver;
        if did_full_rebuild {
            self.rebuild_terrain_cache(s);
            self.last_render_ms = 0.0;
        } else if s.terrain_ver != self.cached_terrain_ver {
            self.patch_changed_terrain_tiles(s);
        }
        let t_render_start = web_time::Instant::now();
        self.clamp_camera();

        let fw = self.fb_w;
        let fh = self.fb_h;
        let lay = self.layout;
        let zoom = self.zoom;

        // 1. Persistent-Pool Multi-Threaded 2-Level Mipmapped 16.16 DDA Isometric Ground Blit!
        //    - Close-up zoom (> 1.05x): blits 2x HI-RES ground (1:1 native detail @ 2x zoom, < 1.9 texels/px!)
        //    - Tactical & Strategic zoom (<= 1.05x): blits 4x box-filtered 1x mipmap (zero furrow/stripe crawl!)
        let use_hi = zoom > 1.05 && self.iso_ground_hi.len() == ISO_W_HI * ISO_H_HI;
        let (src_buf, src_w, src_h, gscale): (&[u32], usize, usize, f32) = if use_hi {
            (&self.iso_ground_hi, ISO_W_HI, ISO_H_HI, 2.0)
        } else {
            (&self.iso_ground_cache, ISO_W, ISO_H, 1.0)
        };
        let step_fp = ((65536.0 * gscale) / zoom).round().max(1.0) as i32;
        // Exact pixel-center + mipmap-centroid bias:
        //   - `buf_hi` pixel `k` sits at iso `k * 0.5` -> nearest sample is `floor(2*ix + 0.5)`
        //   - `buf_lo` pixel `k` averages `2*k` & `2*k+1` (iso `k + 0.25`) -> nearest is `floor(ix + 0.25)`
        // Eliminates the 0.5px terrain shift across `zoom = 0.72` AND snaps at `zoom = 1.0 / 2.0`!
        let sample_bias = if use_hi { 0.5f32 } else { 0.25f32 };
        let ix_start_fp = ((self.cam_x * gscale + 0.5 * gscale / zoom + sample_bias) * 65536.0).round() as i32;
        let iy_start_fp = ((self.cam_y * gscale + 0.5 * gscale / zoom + sample_bias) * 65536.0).round() as i32;
        let src_w_i = src_w as i32;
        let src_h_i = src_h as i32;
        let view_h = lay.view_h as usize;
        let map_y0 = lay.map_y0 as usize;
        let exact_1to1 = (zoom - gscale).abs() < 1e-4;
        let cx_1to1 = ix_start_fp >> 16;

        // Pre-clip valid horizontal span `[vx0..vx1]` ONCE per frame -> ZERO bounds checks inside inner pixel loop!
        let (vx0, vx1) = {
            let ix0 = ix_start_fp as i64;
            let st = step_fp as i64;
            let lim = (src_w_i as i64) << 16;
            let a = if ix0 < 0 { ((-ix0 + st - 1) / st).min(fw as i64) } else { 0 } as usize;
            let b = if ix0 >= lim {
                0
            } else {
                (((lim - 1 - ix0) / st) + 1).min(fw as i64).max(0) as usize
            };
            (a.min(b), b)
        };
        let ix_vx0_fp = (ix_start_fp as i64 + (vx0 as i64) * (step_fp as i64)) as i32;

        // Precompute SWAR pre-scaled Blue-vs-Red WARNO Command Zone interior fills!
        // Shows the live Blue-controlled portion (cyan-blue) vs Red-controlled portion (crimson-red)
        // directly inside each hard-edged 4-5 sided polygon (ZERO yellow/orange fills!).
        #[derive(Clone, Copy)]
        struct ZoneBlend {
            inv_a: u32,
            rb_a: u32,
            g_a: u32,
            has_tint: bool,
            show_split: bool,
        }
        const BLUE_COL: u32 = 0x22d3ee;
        const BLUE_A: u32 = 30;
        const BLUE_INV_A: u32 = 256 - BLUE_A;
        const BLUE_RB_A: u32 = (BLUE_COL & 0x00FF_00FF) * BLUE_A;
        const BLUE_G_A: u32 = (BLUE_COL & 0x0000_FF00) * BLUE_A;

        const RED_COL: u32 = 0xf87171;
        const RED_A: u32 = 30;
        const RED_INV_A: u32 = 256 - RED_A;
        const RED_RB_A: u32 = (RED_COL & 0x00FF_00FF) * RED_A;
        const RED_G_A: u32 = (RED_COL & 0x0000_FF00) * RED_A;

        let mask_w = ISO_W / 2;
        let mask_h = ISO_H / 2;
        let mask_shift: u32 = if use_hi { 2 } else { 1 };
        let use_zfill = self.zone_fill_on && self.iso_zone_mask.len() == mask_w * mask_h;
        let spec_z = s.map_spec();
        let mut zblends = [ZoneBlend {
            inv_a: 256, rb_a: 0, g_a: 0, has_tint: false, show_split: false,
        }; NUM_SECTORS];
        if use_zfill {
            for k in 0..NUM_SECTORS {
                let sec = &spec_z.sectors[k];
                let sx = sec.x_tiles * TILE_PX + 8;
                let sy = sec.y_tiles * TILE_PX + 8;
                let vis_ok = !self.fog_of_war || s.sec_owner[k] == 0 || self.world_fog_vis(sx, sy) > 0;
                // Only show Blue-vs-Red AoC split strictly inside CONTESTED Control Zones (requires a Command Unit in zone!).
                let show_split = vis_ok && s.sec_contested[k] != 0;
                let (tcol, ta) = if !vis_ok {
                    (0x64748b, 10u32)
                } else if show_split {
                    (0x94a3b8, 10u32)
                } else {
                    match s.sec_owner[k] {
                        0 => (BLUE_COL, 18u32),
                        1 => (RED_COL, 18u32),
                        _ => (0x94a3b8, 8u32),
                    }
                };
                zblends[k] = ZoneBlend {
                    inv_a: 256 - ta,
                    rb_a: (tcol & 0x00FF_00FF) * ta,
                    g_a: (tcol & 0x0000_FF00) * ta,
                    has_tint: ta > 0,
                    show_split,
                };
            }
        }
        let zmask_ref: &[i8] = &self.iso_zone_mask;
        let zmask_bounds: &[(u16, u16)] = &self.zone_mask_row_bounds;
        let has_zbounds = zmask_bounds.len() == mask_h;
        let aoc_ref: &[i16; AOC_CELLS] = &s.aoc_val;
        let fog_on_g = self.fog_of_war;
        let fog_vis_g: &[u8] = &self.fog_vis;
        let scale_to_1x: f32 = if use_hi { 0.5 } else { 1.0 };
        let d_ix_1x: f32 = ((step_fp as f32) * (1.0 / 65536.0)) * scale_to_1x;
        let d_aoc_fp: i32 = (d_ix_1x * 0.5 * (65536.0 / 64.0)).round() as i32;
        let ground_strips = if fw * view_h >= 250_000 { 16 } else { 1 };
        let copy_1to1_ok = !use_zfill && exact_1to1 && cx_1to1 >= 0 && (cx_1to1 as usize) + fw <= src_w;
        let step_u = step_fp as u32;
        let step_i64 = step_fp as i64;
        let base_ix_i64 = ix_vx0_fp as i64;

        parallel_strips(&mut self.fb, fw, map_y0, map_y0 + view_h, ground_strips, |strip, sy0, sy1| {
            let vy0 = sy0 - map_y0;
            let vy1 = sy1 - map_y0;
            let mut iy_fp = iy_start_fp + (vy0 as i32) * step_fp;

            if !use_zfill {
                for vy in vy0..vy1 {
                    let iy = iy_fp >> 16;
                    iy_fp += step_fp;
                    let drow = (vy - vy0) * fw;
                    let row = &mut strip[drow..(drow + fw)];
                    if iy < 0 || iy >= src_h_i {
                        row.fill(0x06090f);
                        continue;
                    }
                    let srow = (iy as usize) * src_w;
                    if copy_1to1_ok {
                        let c = cx_1to1 as usize;
                        row.copy_from_slice(&src_buf[(srow + c)..(srow + c + fw)]);
                        continue;
                    }
                    if vx0 > 0 { row[..vx0].fill(0x06090f); }
                    if vx1 < fw { row[vx1..].fill(0x06090f); }
                    if vx0 < vx1 {
                        let srow_slice = &src_buf[srow..(srow + src_w)];
                        let mut ix_fp = ix_vx0_fp as u32;
                        for dst in &mut row[vx0..vx1] {
                            let ix = (ix_fp >> 16) as usize;
                            ix_fp += step_u;
                            *dst = srow_slice[ix];
                        }
                    }
                }
            } else {
                for vy in vy0..vy1 {
                    let iy = iy_fp >> 16;
                    iy_fp += step_fp;
                    let drow = (vy - vy0) * fw;
                    let row = &mut strip[drow..(drow + fw)];
                    if iy < 0 || iy >= src_h_i {
                        row.fill(0x06090f);
                        continue;
                    }
                    if vx0 > 0 { row[..vx0].fill(0x06090f); }
                    if vx1 < fw { row[vx1..].fill(0x06090f); }
                    if vx0 < vx1 {
                        let srow = (iy as usize) * src_w;
                        let srow_slice = &src_buf[srow..(srow + src_w)];
                        let my = (iy as usize) >> mask_shift;
                        let (zv0, zv1) = if has_zbounds {
                            let (mbx0, mbx1) = zmask_bounds[my];
                            if mbx0 >= mbx1 {
                                (vx1, vx1)
                            } else {
                                let z_ix0_fp = (mbx0 as i64) << (mask_shift + 16);
                                let z_ix1_fp = (mbx1 as i64) << (mask_shift + 16);
                                let a = if z_ix0_fp <= base_ix_i64 {
                                    vx0
                                } else {
                                    (vx0 + ((z_ix0_fp - base_ix_i64) / step_i64) as usize).min(vx1)
                                };
                                let b = if z_ix1_fp <= base_ix_i64 {
                                    vx0
                                } else {
                                    (vx0 + ((z_ix1_fp - base_ix_i64 + step_i64 - 1) / step_i64) as usize + 1).min(vx1)
                                };
                                (a.min(b), b)
                            }
                        } else {
                            (vx0, vx1)
                        };

                        let mut ix_fp = ix_vx0_fp as u32;
                        // Left unzoned span: zero zmask reads!
                        if vx0 < zv0 {
                            for dst in &mut row[vx0..zv0] {
                                let ix = (ix_fp >> 16) as usize;
                                ix_fp += step_u;
                                *dst = srow_slice[ix];
                            }
                        }
                        // Active zone span: live Blue-controlled vs Red-controlled bilinear AoC area tint!
                        if zv0 < zv1 {
                            let mrow = my * mask_w;
                            let mrow_slice = &zmask_ref[mrow..(mrow + mask_w)];
                            let iy_1x = (iy as f32) * scale_to_1x;
                            let ix_1x_0 = ((ix_fp as f32) * (1.0 / 65536.0)) * scale_to_1x;
                            let dx0 = ix_1x_0 - (ISO_ORIGIN_X as f32);
                            let dy0 = iy_1x - (ISO_ORIGIN_Y as f32);
                            let wx0 = dy0 + dx0 * 0.5;
                            let wy0 = dy0 - dx0 * 0.5;
                            let mut au_fp = ((wx0 - 32.0) * (65536.0 / 64.0)).round() as i32;
                            let mut av_fp = ((wy0 - 32.0) * (65536.0 / 64.0)).round() as i32;
                            for dst in &mut row[zv0..zv1] {
                                let ix = (ix_fp >> 16) as usize;
                                ix_fp += step_u;
                                let mut p = srow_slice[ix];
                                let z = mrow_slice[ix >> mask_shift];
                                if z >= 0 {
                                    let zb = zblends[z as usize];
                                    if zb.show_split {
                                        let ax0 = (au_fp >> 16).clamp(0, AOC_W as i32 - 1) as usize;
                                        let ay0 = (av_fp >> 16).clamp(0, AOC_H as i32 - 1) as usize;
                                        let ax1 = (ax0 + 1).min(AOC_W - 1);
                                        let ay1 = (ay0 + 1).min(AOC_H - 1);
                                        let fx = (au_fp >> 12) & 15;
                                        let fy = (av_fp >> 12) & 15;
                                        let r0 = ay0 * AOC_W;
                                        let r1 = ay1 * AOC_W;
                                        let v00 = aoc_ref[r0 + ax0] as i32;
                                        let v10 = aoc_ref[r0 + ax1] as i32;
                                        let v01 = aoc_ref[r1 + ax0] as i32;
                                        let v11 = aoc_ref[r1 + ax1] as i32;
                                        let top = v00 + (((v10 - v00) * fx) >> 4);
                                        let bot = v01 + (((v11 - v01) * fx) >> 4);
                                        let aoc = top + (((bot - top) * fy) >> 4);

                                        if aoc > 10 {
                                            p = blend_alpha_prescaled(p, BLUE_INV_A, BLUE_RB_A, BLUE_G_A);
                                        } else if aoc < -10 {
                                            let red_vis = if fog_on_g {
                                                let ftx = ((au_fp + 32768) >> 14).clamp(0, MAP_W as i32 - 1) as usize;
                                                let fty = ((av_fp + 32768) >> 14).clamp(0, MAP_H as i32 - 1) as usize;
                                                fog_vis_g[fty * MAP_W + ftx] > 0
                                            } else {
                                                true
                                            };
                                            if red_vis {
                                                p = blend_alpha_prescaled(p, RED_INV_A, RED_RB_A, RED_G_A);
                                            } else if zb.has_tint {
                                                p = blend_alpha_prescaled(p, zb.inv_a, zb.rb_a, zb.g_a);
                                            }
                                        } else if zb.has_tint {
                                            p = blend_alpha_prescaled(p, zb.inv_a, zb.rb_a, zb.g_a);
                                        }
                                    } else if zb.has_tint {
                                        p = blend_alpha_prescaled(p, zb.inv_a, zb.rb_a, zb.g_a);
                                    }
                                }
                                *dst = p;
                                au_fp += d_aoc_fp;
                                av_fp -= d_aoc_fp;
                            }
                        }
                        // Right unzoned span: zero zmask reads!
                        if zv1 < vx1 {
                            for dst in &mut row[zv1..vx1] {
                                let ix = (ix_fp >> 16) as usize;
                                ix_fp += step_u;
                                *dst = srow_slice[ix];
                            }
                        }
                    }
                }
            }
        });

        // 2. WARNO Pre-Game Deployment Phase Translucent Belt Overlays (MAIN / RECON / INFILTRATOR)
        if s.phase == PHASE_DEPLOY {
            self.draw_deploy_zones(s);
        }

        // 3. Edge Reinforcement Highway Entry Arrows (hide enemy entry markers inside unexplored FOW!)
        let spec = s.map_spec();
        for &(ex, ey) in &spec.blue_entry {
            let (sx, sy) = self.world3_to_fb(ex * TILE_PX + 8, ey * TILE_PX + 8, world_elev_z(s, ex * TILE_PX, ey * TILE_PX));
            if sx >= 0 && sx < fw as i32 && sy >= lay.map_y0 + 8 && sy < lay.map_y1 - 8 {
                draw_text_centered(&mut self.fb, fw, fh, sx + 14, sy - 4, "REINF>>", 0x38bdf8, 1);
            }
        }
        for &(ex, ey) in &spec.red_entry {
            let wx = ex * TILE_PX + 8;
            let wy = ey * TILE_PX + 8;
            if self.fog_of_war && self.world_fog_vis(wx, wy) == 0 { continue; }
            let (sx, sy) = self.world3_to_fb(wx, wy, world_elev_z(s, ex * TILE_PX, ey * TILE_PX));
            if sx >= 0 && sx < fw as i32 && sy >= lay.map_y0 + 8 && sy < lay.map_y1 - 8 {
                draw_text_centered(&mut self.fb, fw, fh, sx - 14, sy - 4, "<<REINF", 0xf87171, 1);
            }
        }

        // 4. Update 3-State Tactical Fog of War Vision Grid FIRST (4 Hz smooth steady-state + instant on map/collapse!)
        if self.fog_of_war {
            let need_snap = self.fog_last_map != s.map_id || self.fog_last_tick < 0 || s.tick < self.fog_last_tick;
            if need_snap || (s.tick - self.fog_last_tick) >= 5 || s.terrain_ver != self.fog_last_ver {
                self.update_fog_of_war(s, need_snap);
            }
        }

        // 4b. Live 60 FPS Isometric Rain Water Ripples (strictly masked to open water interiors, beneath units/bridges/smoke!)
        if !paused {
            self.rain_clock = (self.rain_clock + 1.0) % 100_000.0;
        }
        if self.rain_fx && self.zoom >= 0.42 {
            self.draw_rain_water_ripples(s);
        }

        // 5. WARNO/SD2 Dynamic Area-of-Control Shifting Frontline + Terrain-Shaped Strategic Control Areas (ZERO circles!)
        self.draw_dynamic_aoc_and_control_areas(s);

        let endgame_open = s.winner != -1 && session.mode == SessionMode::Live && !self.show_launch_menu;
        let modal_open = self.show_launch_menu
            || self.show_video_menu
            || self.show_keys_overlay
            || endgame_open
            || self.menu.screen != MenuScreen::InGame;

        // 5b. Ground-Layer 3D Field of View (FOV) Carpet & Blocked-LOS Dead-Zone Wedges for Selected Units!
        if !selected.is_empty() && !modal_open {
            self.draw_selected_units_fov_layer(s, selected, true);
        }

        // 6. Ground-level Selection Rings, Formation Slots, Auras & Building Footprints
        let hovered_bldg = if !modal_open && self.mouse_fb_y >= lay.map_y0 && self.mouse_fb_y < lay.map_y1 {
            s.building_at_world(self.mouse_world_x, self.mouse_world_y)
        } else {
            -1
        };
        // Update smooth camera-focus & unit-occlusion building cutaway fades!
        self.update_building_fades(s, hovered_bldg, 0.24);
        let nb_fade = (s.bldg_count as usize).min(MAX_BUILDINGS);
        for b in 0..nb_fade {
            if s.b_active[b] != 0 && self.bldg_fade[b] < 0.94 && hovered_bldg != b as i16 {
                let fcol = if s.b_team[b] == 0 { 0x38bdf8 } else if s.b_team[b] == 1 { 0xf87171 } else { 0x64748b };
                let fa = ((1.0 - self.bldg_fade[b]) * 210.0).round().clamp(40.0, 175.0) as u32;
                self.draw_building_footprint(s, b, fcol, fa);
            }
        }
        if hovered_bldg >= 0 {
            let hb = hovered_bldg as usize;
            let (bcx, bcy) = s.building_center_px(hb);
            let enemy_known = s.b_team[hb] == 1 && (!self.fog_of_war || (0..MAX_UNITS).any(|u| s.u_active[u] != 0 && s.u_garrison_bldg[u] == hb as i16 && (s.u_spotted[u] & 1) != 0));
            if !self.fog_of_war || self.world_fog_vis(bcx, bcy) > 0 || s.b_team[hb] == 0 {
                let foot_col = if enemy_known {
                    0xf87171
                } else if s.b_team[hb] == 0 {
                    0x22d3ee
                } else {
                    0x4ade80
                };
                self.draw_building_footprint(s, hb, foot_col, 220);
            }
        }

        let strategic_pips = zoom < 0.45;
        let dense = s.unit_alive > 100 || strategic_pips;
        let tick = s.tick;
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_state[i] == STATE_EMBARKED { continue; }
            let team = s.u_team[i];
            if self.fog_of_war && team == 1 && (s.u_spotted[i] & 1) == 0 { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let (wx_f, wy_f) = self.unit_interp_world(s, i);
            let wx = wx_f.round() as i32;
            let wy = wy_f.round() as i32;
            let ez = world_elev_z(s, wx, wy);
            let is_sel = selected.contains(&i);

            if (is_sel || !dense) && (def.is_command || def.is_supply || def.is_jammer) {
                let ar = if def.is_jammer { 145 } else if def.is_command { 120 } else { 105 };
                let ac = if def.is_jammer { 0xf472b6 } else if def.is_command { 0xfacc15 } else { 0x2dd4bf };
                self.draw_iso_world_circle_outline(wx, wy, ez, ar, ac, 64, true);
            }
            let has_order = s.u_state[i] == STATE_MOVE
                || s.u_state[i] == STATE_ATTACK_MOVE
                || (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) != 0
                || s.u_target_bldg[i] != BLDG_NONE;
            let show_order = has_order && (is_sel || (s.phase == PHASE_DEPLOY && (team == 0 || !self.fog_of_war)));
            if show_order {
                let (ux, uy) = self.world3_to_fb(wx, wy, ez);
                let twx = s.u_target_x[i] >> FP_SHIFT;
                let twy = s.u_target_y[i] >> FP_SHIFT;
                let tez = world_elev_z(s, twx, twy);
                let (tx, ty) = self.world3_to_fb(twx, twy, tez);
                let is_unload_at = (s.u_order_flags[i] & FLAG_UNLOAD_AT_DEST) != 0;
                let lc = if is_unload_at {
                    0x34d399
                } else if (s.u_order_flags[i] & FLAG_ATTACK_BLDG) != 0 {
                    0xef4444
                } else if s.u_target_bldg[i] != BLDG_NONE {
                    0x4ade80
                } else if s.u_state[i] == STATE_ATTACK_MOVE {
                    0xfb923c
                } else if (s.u_order_flags[i] & FLAG_REVERSE) != 0 {
                    0xfacc15
                } else {
                    0x22d3ee
                };
                let line_a = if is_sel { 195 } else { 130 };
                let dashed = s.phase == PHASE_DEPLOY || is_unload_at;
                self.draw_arrow_clipped(ux, uy, tx, ty, lc, line_a, dashed);
                // Crisp formation slot marker at each squad's obstacle-wrapped destination!
                self.draw_iso_world_circle_outline(twx, twy, tez, if is_unload_at { 8 } else { 5 }, lc, if is_sel { 225 } else { 160 }, false);
                if is_unload_at {
                    let ub = s.u_unload_bldg[i];
                    if ub >= 0 && (ub as usize) < MAX_BUILDINGS {
                        self.draw_building_footprint(s, ub as usize, 0x34d399, 200);
                    }
                    if tx >= 16 && tx < fw as i32 - 16 && ty >= lay.map_y0 + 12 && ty < lay.map_y1 - 8 {
                        let dtag = if ub >= 0 { "DROP->BLDG" } else { "DROP" };
                        draw_text_centered(&mut self.fb, fw, fh, tx, ty - 12, dtag, 0x34d399, 1);
                    }
                }
            }
            if is_sel {
                if s.u_garrison_bldg[i] >= 0 {
                    let gb = s.u_garrison_bldg[i] as usize;
                    if gb < MAX_BUILDINGS && s.b_active[gb] != 0 {
                        self.draw_building_footprint(s, gb, 0x22d3ee, 240);
                    }
                } else {
                    let sel_r = if def.id == UTYPE_WALKER { 19 } else if def.front_armor > 0 { 15 } else { 9 };
                    self.draw_iso_world_circle_outline(wx, wy, ez, sel_r, 0x22d3ee, 240, false);
                }
                if selected.len() == 1 && def.front_armor > 0 {
                    let h = s.u_heading[i] as i32;
                    let ra = 26;
                    self.draw_iso_world_arc(wx, wy, ez, ra, h - 42, 84, 0x22d3ee);
                    self.draw_iso_world_arc(wx, wy, ez, ra, h + 44, 48, 0xfacc15);
                    self.draw_iso_world_arc(wx, wy, ez, ra, h - 92, 48, 0xfacc15);
                    self.draw_iso_world_arc(wx, wy, ez, ra, h + 94, 68, 0xef4444);
                }
            }
        }

        // 6b. Blade Runner Dynamic Street Neon Spill Pools + Volumetric Vehicle/Mech Sodium Headlights!
        self.draw_blade_runner_ground_lights(s);

        // 6c. Ground-Layer Volumetric Smoke Cast Shadows & Boundary Rings (strictly beneath buildings, units & ALL smoke layers!)
        self.draw_volumetric_smoke_shadows(s);

        // 6d. Ground-Layer Rendered Aircraft & Jumper Silhouette Shadows (strictly on the ground plane,
        //     beneath buildings, trees, walls & ground units — naturally clipped behind roofs & treelines!)
        self.draw_air_unit_shadows(s, tick);

        // 7. Depth-Sorted Painter's Pass (Viewport-Culled O(visible) 3D Landmarks + Ground Units + Fires)
        self.depth_list.clear();
        let cull_pad = (96.0 * zoom).max(76.0) as i32;
        // Fast O(visible) tile bounding box from unclamped isometric viewport corners (scales effortlessly to 192x112+!)
        let fb_to_world_raw = |fx: i32, fy: i32| -> (i32, i32) {
            let ix = (self.cam_x + (fx as f32) / zoom).round() as i32;
            let iy = (self.cam_y + ((fy - lay.map_y0) as f32) / zoom).round() as i32;
            iso_to_world(ix, iy)
        };
        let (c0x, c0y) = fb_to_world_raw(-cull_pad, lay.map_y0 - cull_pad);
        let (c1x, c1y) = fb_to_world_raw(fw as i32 + cull_pad, lay.map_y0 - cull_pad);
        let (c2x, c2y) = fb_to_world_raw(-cull_pad, lay.map_y1 + cull_pad + 96);
        let (c3x, c3y) = fb_to_world_raw(fw as i32 + cull_pad, lay.map_y1 + cull_pad + 96);
        let min_tx = ((c0x.min(c1x).min(c2x).min(c3x) / TILE_PX) - 4).clamp(0, MAP_W as i32 - 1) as usize;
        let max_tx = ((c0x.max(c1x).max(c2x).max(c3x) / TILE_PX) + 4).clamp(0, MAP_W as i32 - 1) as usize;
        let min_ty = ((c0y.min(c1y).min(c2y).min(c3y) / TILE_PX) - 4).clamp(0, MAP_H as i32 - 1) as usize;
        let max_ty = ((c0y.max(c1y).max(c2y).max(c3y) / TILE_PX) + 4).clamp(0, MAP_H as i32 - 1) as usize;
        // 7a0. Stamp O(1) Canopy Cutaway Halo ONLY where active outside ground troops are actually obscured!
        self.tree_cutaway_gen = self.tree_cutaway_gen.wrapping_add(1);
        if self.tree_cutaway_gen == 0 {
            self.tree_cutaway.fill(0);
            self.tree_cutaway_gen = 1;
        }
        let cut_gen = self.tree_cutaway_gen;
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0
                || s.u_state[i] == STATE_EMBARKED
                || s.u_state[i] == STATE_GARRISONED
                || s.u_garrison_bldg[i] >= 0
            {
                continue;
            }
            if self.fog_of_war && s.u_team[i] == 1 && (s.u_spotted[i] & 1) == 0 { continue; }
            if UNIT_DEFS[s.u_type[i] as usize].is_air { continue; }
            let utx = (s.u_x[i] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1);
            let uty = (s.u_y[i] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1);
            // Cut away canopies directly around & slightly SE (foreground in iso!) of obscured ground troops
            for dy in -1..=2i32 {
                let ny = uty + dy;
                if ny < 0 || ny >= MAP_H as i32 { continue; }
                let row = (ny as usize) * MAP_W;
                for dx in -1..=2i32 {
                    let nx = utx + dx;
                    if nx >= 0 && nx < MAP_W as i32 {
                        self.tree_cutaway[row + (nx as usize)] = cut_gen;
                    }
                }
            }
        }

        // 7a. Push Viewport-Visible Directional Walls, Cohesive District Cover Props & Waist-High Fortifications!
        //     `prop_idx` encoding:
        //       - `255`      => `atlas.prop_wall` (sturdy corner bastion pier)
        //       - `0..192`   => `atlas.prop_covers[prop_idx]` (Trees / Crags / Containers / Modular Walls / Landmarks / Pylons)
        //       - `192..224` => `atlas.prop_light_cover[prop_idx - 192]` (NW–SE `\` orientation)
        //       - `224..255` => `atlas.prop_light_cover_ne[prop_idx - 224]` (NE–SW `/` directional orientation!)
        use crate::engine::maps::{
            find_farm_divider_prop, is_in_farmstead, landmark_pos_clear,
            map_district_theme, map_pylon_corridors, map_ruin_landmarks, map_strategic_pillboxes,
            map_urban_features, resolve_pylon_tile, DistrictTheme, DividerKind, FeatureKind,
        };
        let urban_feats = map_urban_features(s.map_id);
        let feat_at = |tx_i: i32, ty_i: i32| -> Option<FeatureKind> {
            for f in urban_feats {
                if tx_i >= f.x0 && tx_i < f.x0 + f.w && ty_i >= f.y0 && ty_i < f.y0 + f.h {
                    return Some(f.kind);
                }
            }
            None
        };
        // Standing trees ONLY (COVER 19 fallen-tangle removed from standing woods so fallen logs NEVER spawn in trees!)
        const DEADWOOD_SNAGS: [u8; 7] = [0, 1, 2, 3, 18, 20, 21];
        // Rich grimdark Central European tree species (`COVER 119..142`: 8 species x 3 distinct variants = 24 sprites!):
        //   Norway Spruce: [119, 127, 128] | Scots Pine: [120, 129, 130] | Silver Birch: [121, 131, 132]
        //   Ancient Oak:   [122, 133, 134] | Shattered Conifer: [123, 135, 136] | Marsh Willow: [124, 137, 138]
        //   Lombardy Poplar: [125, 139, 140] | Conifer/Juniper Scrub: [126, 141, 142]
        const STAND_BLACK_SPRUCE: [u8; 12] = [119, 127, 128, 119, 127, 128, 120, 129, 130, 123, 135, 126];
        const STAND_MIXED_WOODS: [u8; 15]  = [121, 131, 132, 122, 133, 134, 119, 127, 128, 120, 129, 130, 124, 141, 142];
        const STAND_CHARRED_EDGE: [u8; 10] = [123, 135, 136, 120, 129, 0, 2, 20, 131, 134];
        const STAND_WATER_EDGE: [u8; 8]    = [124, 137, 138, 124, 137, 121, 131, 132];
        const STAND_URBAN_PARK: [u8; 12]   = [122, 133, 134, 121, 131, 132, 125, 139, 140, 124, 129, 18];
        const STAND_WINDBREAK: [u8; 9]     = [125, 139, 140, 125, 139, 121, 131, 122, 133];
        const UNDERSTORY_SCRUB: [u8; 3]    = [126, 141, 142];
        const FELLED_TREE_POOL: [u8; 4]    = [87, 88, 89, 90];
        const LCOV_BASE: u8 = 192;
        const LCOV_NE_BASE: u8 = 224;
        // Cohesive geological stone families (each tight 2-5 rock cluster shares ONE matching stone type!)
        const ROCK_FAM_GRANITE: [u8; 5] = [85, 36, 5, 83, 92]; // Map 0: weathered granite boulders & whalebacks
        const ROCK_FAM_SHALE: [u8; 5]   = [81, 82, 34, 91, 84]; // Map 1: stratified quarry shale & ledges
        const ROCK_FAM_BASALT: [u8; 5]  = [93, 86, 4, 83, 92]; // Map 2: volcanic rust-basalt & iron-slag crags
        const YARD_POOL: [u8; 3] = [6, 7, 8];
        const MILBASE_POOL: [u8; 2] = [9, 10];
        const URBAN_RUIN_POOL: [u8; 2] = [11, 12];
        const BATTLEFIELD_DENSE_POOL: [u8; 3] = [5, 11, 12];

        // Strictly cohesive zone low-cover pools (ZERO random scattergun pillboxes — pillboxes live ONLY in `map_strategic_pillboxes`!):
        const LCOV_MILBASE: [u8; 3] = [6, 0, 2];          // Isolated military cover: dragon's teeth, craters, foxholes (lines -> modular sandbags!)
        const LCOV_YARD: [u8; 3] = [3, 8, 7];             // Industrial pipes, oil barrels, jersey barriers
        const LCOV_URBAN: [u8; 3] = [9, 1, 10];           // Isolated urban cover: low wall stubs, rubble curbs, burnt sedans (lines -> modular low walls!)
        const LCOV_ROCKY: [u8; 1] = [1];                  // Natural low rock/rubble curbs only
        const LCOV_BATTLEFIELD: [u8; 3] = [6, 0, 2];      // Isolated battlefield cover: dragon's teeth, craters, foxholes (lines -> modular sandbags!)

        let prop_sc = zoom * 0.5;
        let n_cov_max = self.atlas.prop_covers.len().saturating_sub(1);
        let n_lcov_max = self.atlas.prop_light_cover.len().saturating_sub(1);
        let has_modular_walls = self.atlas.prop_covers.len() >= 45;
        let has_modular_low_walls = self.atlas.prop_covers.len() >= 53;
        let has_modular_sandbags = self.atlas.prop_covers.len() >= 61;
        let has_diag_walls = self.atlas.prop_covers.len() >= 81;
        let has_felled_trees = self.atlas.prop_covers.len() >= 91;
        let has_hedgerows = self.atlas.prop_covers.len() >= 102;
        let has_iron_fences = self.atlas.prop_covers.len() >= 109;
        let has_rich_trees = self.atlas.prop_covers.len() >= 143;
        for ty in min_ty..=max_ty {
            let row = ty * MAP_W;
            let row_u = ty.saturating_sub(1) * MAP_W;
            let row_d = (ty + 1).min(MAP_H - 1) * MAP_W;
            for tx in min_tx..=max_tx {
                let idx = row + tx;
                let tt = s.tile_type[idx];
                if matches!(tt, TERRAIN_WALL | TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER) {
                    let feat_kind = feat_at(tx as i32, ty as i32);
                    let theme = if feat_kind == Some(FeatureKind::PocketPark) {
                        DistrictTheme::Deadwood
                    } else {
                        map_district_theme(s.map_id, tx, ty)
                    };
                    let in_car_park = feat_kind == Some(FeatureKind::CarPark);
                    let in_farmstead = is_in_farmstead(s.map_id, tx as i32, ty as i32);
                    let farm_div = if theme == DistrictTheme::OldBattlefield
                        && feat_kind.is_none()
                        && !in_farmstead
                    {
                        find_farm_divider_prop(s.map_id, tx as i32, ty as i32)
                    } else {
                        None
                    };
                    let is_farm_windbreak = matches!(farm_div, Some((DividerKind::SparseTrees, _, _, _)));
                    let mut center_dx = 0i32;
                    let mut center_dy = 0i32;
                    let mut foot_rx: i16 = 7;
                    let mut foot_ry: i16 = 7;
                    // 8-way modular line classification (`0=none`, `1=x_run`, `2=y_run`, `3=corner`, `4=diag_h`, `5=diag_v`, `6=stub`)
                    let mut line_mode: u8 = 0;
                    let mut line_ox: i32 = 0;
                    let mut line_oy: i32 = 0;
                    let mut lc_w = false;
                    let mut lc_e = false;
                    let mut lc_n = false;
                    let mut lc_s = false;
                    if tt == TERRAIN_WALL && has_modular_walls {
                        let hw_w = tx > 0 && s.tile_type[row + tx - 1] == TERRAIN_WALL;
                        let hw_e = tx + 1 < MAP_W && s.tile_type[row + tx + 1] == TERRAIN_WALL;
                        let hw_n = ty > 0 && s.tile_type[row_u + tx] == TERRAIN_WALL;
                        let hw_s = ty + 1 < MAP_H && s.tile_type[row_d + tx] == TERRAIN_WALL;
                        let hw_ne = tx + 1 < MAP_W && ty > 0 && s.tile_type[row_u + tx + 1] == TERRAIN_WALL;
                        let hw_sw = tx > 0 && ty + 1 < MAP_H && s.tile_type[row_d + tx - 1] == TERRAIN_WALL;
                        let hw_nw = tx > 0 && ty > 0 && s.tile_type[row_u + tx - 1] == TERRAIN_WALL;
                        let hw_se = tx + 1 < MAP_W && ty + 1 < MAP_H && s.tile_type[row_d + tx + 1] == TERRAIN_WALL;
                        let along_x = hw_w || hw_e;
                        let along_y = hw_n || hw_s;
                        if along_x && along_y {
                            line_mode = 3; // Corner
                        } else if along_x {
                            // Zero-overhang midpoint-shift rule: 2-tile wall panel sits strictly inside `[tx, tx+1]` or `[tx-1, tx]`!
                            if hw_e && ((tx & 1) == 0 || !hw_w) {
                                line_mode = 1; line_ox = 8;
                            } else if !hw_e && hw_w && (tx & 1) == 0 {
                                line_mode = 1; line_ox = -8;
                            } else {
                                continue;
                            }
                        } else if along_y {
                            if hw_s && ((ty & 1) == 0 || !hw_n) {
                                line_mode = 2; line_oy = 8;
                            } else if !hw_s && hw_n && (ty & 1) == 0 {
                                line_mode = 2; line_oy = -8;
                            } else {
                                continue;
                            }
                        } else if has_diag_walls && (hw_ne || hw_sw) {
                            // Screen-horizontal `—` diagonal chain (`(+1,-1)` spans 64 hi-res px per 1 step!)
                            if hw_ne {
                                line_mode = 4; line_ox = 8; line_oy = -8;
                            } else {
                                continue; // Already covered flush by `sw` tile's panel!
                            }
                        } else if has_diag_walls && (hw_nw || hw_se) {
                            // Screen-vertical `|` diagonal chain (`(+2,+2)` spans 64 hi-res px!)
                            if hw_se && ((tx & 1) == 0 || !hw_nw) {
                                line_mode = 5; line_ox = 8; line_oy = 8;
                            } else if !hw_se && hw_nw && (tx & 1) == 0 {
                                line_mode = 5; line_ox = -8; line_oy = -8;
                            } else {
                                continue;
                            }
                        } else {
                            line_mode = 6; // Isolated 1-tile armored pier stub
                        }
                    } else if tt == TERRAIN_DENSE_COVER {
                        let left_d = tx > 0 && s.tile_type[row + tx - 1] == TERRAIN_DENSE_COVER;
                        let right_d = tx + 1 < MAP_W && s.tile_type[row + tx + 1] == TERRAIN_DENSE_COVER;
                        let up_d = ty > 0 && s.tile_type[row_u + tx] == TERRAIN_DENSE_COVER;
                        let down_d = ty + 1 < MAP_H && s.tile_type[row_d + tx] == TERRAIN_DENSE_COVER;
                        let is_anchor = !left_d && !up_d;
                        let keep = if is_farm_windbreak {
                            // Sparse countryside windbreak deadwood trees are already cleanly spaced along straight dividers!
                            true
                        } else {
                            match theme {
                                DistrictTheme::Deadwood => {
                                    // Breathable gnarled deadwood canopy (~18% lighter than v8 so squads & winding trails pop!)
                                    let is_interior = left_d && right_d && up_d && down_d;
                                    if is_interior {
                                        let on_cell = (tx & 1) == 0 && (ty & 1) == 0 && (tile_hash(tx, ty, 37) % 6) != 0;
                                        let infill = ((tx ^ ty) & 1) == 1 && (tile_hash(tx, ty, 31) % 6) == 0;
                                        on_cell || infill
                                    } else {
                                        (tile_hash(tx, ty, 33) % 5) < 2
                                    }
                                }
                                DistrictTheme::RockyCrags | DistrictTheme::ContainerYard | DistrictTheme::MilitaryBase => {
                                    // Strictly ONE crisp rock/container/bastion centered on each spaced 2x2 blocking outcrop!
                                    // Require full 4-neighbor interior (`right_d && down_d`) so 2x2 bays NEVER double-spawn a phantom second prop!
                                    let interior_big = left_d && right_d && up_d && down_d && (tx & 1) == 0 && (ty & 1) == 0;
                                    is_anchor || (interior_big && (tile_hash(tx, ty, 31) % 4) == 0)
                                }
                                _ => {
                                    let interior_big = left_d && right_d && up_d && down_d && (tx & 1) == 0 && (ty & 1) == 0;
                                    is_anchor || interior_big
                                }
                            }
                        };
                        if !keep {
                            continue;
                        }
                        if theme != DistrictTheme::Deadwood && !is_farm_windbreak {
                            if is_anchor && right_d { center_dx = 8; foot_rx = 14; }
                            if is_anchor && down_d { center_dy = 8; foot_ry = 14; }
                        }
                    } else if tt == TERRAIN_LIGHT_COVER {
                        // In Car Parks: ONLY burnt sedans / jersey barriers / oil barrels (ZERO foxholes or modular walls!)
                        // In Deadwood / PocketPark: ONLY natural felled dead trees (`COVER 87..90`), ZERO man-made fortifications!
                        // In Desolate Farmsteads: weathered rusted 5-bar iron farm gatepost (`COVER 108`)!
                        // On Farm Estate Dividers: continuous unbroken hedgerows / dry-stone banks + AT MOST ONE gatepost per entrance!
                        if in_car_park {
                            line_mode = 8;
                        } else if in_farmstead && has_iron_fences {
                            line_mode = 11;
                        } else if theme == DistrictTheme::Deadwood {
                            // STRICT OPEN-SPACE GUARD: Felled trees (`87..90`) ONLY belong in genuine open
                            // clearings / glades — NEVER in the middle of standing `TERRAIN_DENSE_COVER` trees!
                            let mut dense_nearby = false;
                            'chk_open: for ddy in -2i32..=2 {
                                let ny = (ty as i32 + ddy).clamp(0, MAP_H as i32 - 1) as usize;
                                let nrow = ny * MAP_W;
                                for ddx in -2i32..=2 {
                                    let nx = (tx as i32 + ddx).clamp(0, MAP_W as i32 - 1) as usize;
                                    if s.tile_type[nrow + nx] == TERRAIN_DENSE_COVER {
                                        dense_nearby = true;
                                        break 'chk_open;
                                    }
                                }
                            }
                            if !dense_nearby && has_felled_trees {
                                line_mode = 7; // Clean open-space felled dead trunk!
                            } else if has_rich_trees {
                                line_mode = 12; // Low dark conifer scrub understory along standing tree edges!
                            } else {
                                continue;
                            }
                        } else if let Some((dkind, tan_x, tan_y, is_gate_post)) = farm_div {
                            if !has_hedgerows || !matches!(dkind, DividerKind::Hedgerow | DividerKind::StoneBank) {
                                continue;
                            }
                            if is_gate_post && has_iron_fences {
                                // Strictly ONE rusted 5-bar tubular iron farm gatepost framing this divider's single entrance!
                                line_mode = 11;
                            } else {
                                // Continuous 2-tile-pitched unbroken hedgerow / dry-stone bank strictly along the divider!
                                // ZERO random stray bushes, ZERO detached 1-tile stubs, ZERO multi-gate spam!
                                let major_x = tan_x.abs() >= tan_y.abs();
                                let keep_seg = if major_x { (tx & 1) == 0 } else { (ty & 1) == 0 };
                                if !keep_seg {
                                    continue;
                                }
                                line_mode = 9;
                            }
                        } else {
                        let is_lc = |t: u8| matches!(t, TERRAIN_LIGHT_COVER | TERRAIN_WALL);
                        lc_w = tx > 0 && is_lc(s.tile_type[row + tx - 1]);
                        lc_e = tx + 1 < MAP_W && is_lc(s.tile_type[row + tx + 1]);
                        lc_n = ty > 0 && is_lc(s.tile_type[row_u + tx]);
                        lc_s = ty + 1 < MAP_H && is_lc(s.tile_type[row_d + tx]);
                        let lc_ne = tx + 1 < MAP_W && ty > 0 && is_lc(s.tile_type[row_u + tx + 1]);
                        let lc_sw = tx > 0 && ty + 1 < MAP_H && is_lc(s.tile_type[row_d + tx - 1]);
                        let lc_nw = tx > 0 && ty > 0 && is_lc(s.tile_type[row_u + tx - 1]);
                        let lc_se = tx + 1 < MAP_W && ty + 1 < MAP_H && is_lc(s.tile_type[row_d + tx + 1]);
                        let along_x = lc_w || lc_e;
                        let along_y = lc_n || lc_s;
                        let line_kit = (has_modular_sandbags && matches!(theme, DistrictTheme::MilitaryBase | DistrictTheme::OldBattlefield))
                            || (has_modular_low_walls && theme == DistrictTheme::UrbanRuins);
                        if line_kit && (along_x || along_y || (has_diag_walls && (lc_ne || lc_sw || lc_nw || lc_se))) {
                            // TRUE CONTINUOUS 8-WAY MODULAR SANDBAG & LOW-WALL LINES (ZERO overhang into sally ports!)
                            if along_x && along_y {
                                line_mode = 3;
                            } else if along_x {
                                if lc_e && ((tx & 1) == 0 || !lc_w) {
                                    line_mode = 1; line_ox = 8;
                                } else if !lc_e && lc_w && (tx & 1) == 0 {
                                    line_mode = 1; line_ox = -8;
                                } else {
                                    continue;
                                }
                            } else if along_y {
                                if lc_s && ((ty & 1) == 0 || !lc_n) {
                                    line_mode = 2; line_oy = 8;
                                } else if !lc_s && lc_n && (ty & 1) == 0 {
                                    line_mode = 2; line_oy = -8;
                                } else {
                                    continue;
                                }
                            } else if has_diag_walls && (lc_ne || lc_sw) {
                                if lc_ne {
                                    line_mode = 4; line_ox = 8; line_oy = -8;
                                } else {
                                    continue;
                                }
                            } else if has_diag_walls && (lc_nw || lc_se) {
                                if lc_se && ((tx & 1) == 0 || !lc_nw) {
                                    line_mode = 5; line_ox = 8; line_oy = 8;
                                } else if !lc_se && lc_nw && (tx & 1) == 0 {
                                    line_mode = 5; line_ox = -8; line_oy = -8;
                                } else {
                                    continue;
                                }
                            }
                        } else {
                            // Scattered isolated cover (pipes, barrels, jersey walls, craters, burnt cars, rubble curbs)
                            if (tile_hash(tx, ty, 47) % 100) >= 54 {
                                continue;
                            }
                            let left_lc = tx > 0 && s.tile_type[row + tx - 1] == TERRAIN_LIGHT_COVER
                                && (tile_hash(tx - 1, ty, 47) % 100) < 54;
                            let up_lc = ty > 0 && s.tile_type[row_u + tx] == TERRAIN_LIGHT_COVER
                                && (tile_hash(tx, ty - 1, 47) % 100) < 54;
                            if (left_lc || up_lc) && (tile_hash(tx, ty, 59) % 3) != 0 {
                                continue;
                            }
                            if tx > 0 && tx + 1 < MAP_W && ty > 0 && ty + 1 < MAP_H {
                                let near_block = matches!(s.tile_type[row + tx - 1], TERRAIN_ROAD | TERRAIN_BUILDING)
                                    || matches!(s.tile_type[row + tx + 1], TERRAIN_ROAD | TERRAIN_BUILDING)
                                    || matches!(s.tile_type[row_u + tx], TERRAIN_ROAD | TERRAIN_BUILDING)
                                    || matches!(s.tile_type[row_d + tx], TERRAIN_ROAD | TERRAIN_BUILDING);
                                if near_block && (tile_hash(tx, ty, 53) & 1) == 0 {
                                    continue;
                                }
                            }
                        }
                        }
                    }
                    let base_wx = (tx as i32) * TILE_PX + 8 + center_dx;
                    let base_wy = (ty as i32) * TILE_PX + 8 + center_dy;
                    let (wx, wy, prop_idx, tree_alpha) = if tt == TERRAIN_WALL {
                        // 8-Neighbor Directional Perimeter High-Wall / Rusted Corrugated Iron Fence Autotiler!
                        // Farmstead paddocks & scrapyard ContainerYards use weathered corrugated sheet-metal fences (`102..107`)!
                        let hw_w = tx > 0 && s.tile_type[row + tx - 1] == TERRAIN_WALL;
                        let hw_e = tx + 1 < MAP_W && s.tile_type[row + tx + 1] == TERRAIN_WALL;
                        let hw_n = ty > 0 && s.tile_type[row_u + tx] == TERRAIN_WALL;
                        let hw_s = ty + 1 < MAP_H && s.tile_type[row_d + tx] == TERRAIN_WALL;
                        let use_iron = has_iron_fences && (in_farmstead || theme == DistrictTheme::ContainerYard);
                        let broken = (tile_hash(tx, ty, 71) % 100) < if use_iron { 32 } else { 44 };
                        let (ox, oy, pidx): (i32, i32, u8) = if use_iron {
                            match line_mode {
                                3 => {
                                    if (hw_e && hw_s) || (hw_w && hw_n) { (0, 0, 102) } else { (0, 0, 103) }
                                }
                                1 => (line_ox, 0, if broken { 104 } else { 102 }), // NW–SE (`\`) corrugated iron
                                2 => (0, line_oy, if broken { 105 } else if (tile_hash(tx, ty, 61) & 1) == 0 { 103 } else { 107 }), // NE–SW (`/`)
                                4 => (line_ox, line_oy, 106), // Screen-horizontal (`—`) flat barbed-wire corrugated iron!
                                5 => (line_ox, line_oy, 103),
                                _ => (0, 0, 104),
                            }
                        } else if has_modular_walls {
                            match line_mode {
                                3 => {
                                    if hw_e && hw_s && !hw_w && !hw_n { (4, 4, 41) }       // North apex corner (∧)
                                    else if hw_w && hw_s && !hw_e && !hw_n { (-2, 2, 42) } // East corner (>)
                                    else if hw_w && hw_n && !hw_e && !hw_s { (-4, -4, 43) }// South front corner (∨)
                                    else if hw_e && hw_n && !hw_w && !hw_s { (2, -2, 44) } // West corner (<)
                                    else { (0, 0, 255) }
                                }
                                1 => (line_ox, 0, if broken { 39 } else { 37 }),           // NW–SE (`\`)
                                2 => (0, line_oy, if broken { 40 } else { 38 }),           // NE–SW (`/`)
                                4 => (line_ox, line_oy, if broken { 70 } else { 69 }),     // Screen-Horizontal (`—`)
                                5 => (line_ox, line_oy, if broken { 72 } else { 71 }),     // Screen-Vertical (`|`)
                                _ => (0, 0, 255),
                            }
                        } else if (hw_w || hw_e) && (hw_n || hw_s) {
                            (0, 0, 255u8)
                        } else if (hw_n || hw_s) && !(hw_w || hw_e) {
                            (0, 0, LCOV_NE_BASE + 9u8)
                        } else {
                            (0, 0, LCOV_BASE + 9u8)
                        };
                        (base_wx + ox, base_wy + oy, pidx, 255u8)
                    } else if tt == TERRAIN_LIGHT_COVER {
                        let run_y = (lc_n || lc_s) && !(lc_w || lc_e);
                        if line_mode == 11 {
                            // Weathered rusted 5-bar tubular iron farm gatepost (`COVER 108`) framing field & farmstead entrances!
                            (base_wx, base_wy, 108u8, 255u8)
                        } else if line_mode == 9 {
                            // Continuous boundary-to-boundary Hedgerow (`94/95/98/99/100`) or Dry-Stone Field Bank (`96/97`)
                            // strictly aligned to the divider's constant screen tangent (ZERO random scatter or material mixing!)
                            let (dkind, tan_x, tan_y, _) = farm_div.unwrap_or((DividerKind::Hedgerow, 1.0, 0.0, false));
                            let scr_tx = tan_x - tan_y;
                            let scr_ty = (tan_x + tan_y) * 0.5;
                            let ax = scr_tx.abs();
                            let ay = scr_ty.abs();
                            let use_stone = dkind == DividerKind::StoneBank;
                            let pidx: u8 = if ay > ax * 1.45 {
                                if use_stone { 96 } else { 100 }
                            } else if ax > ay * 3.10 {
                                if use_stone { 97 } else { 99 }
                            } else if (scr_tx * scr_ty) >= 0.0 {
                                if use_stone { 96 } else { 94 }
                            } else if use_stone {
                                97
                            } else if (tile_hash(tx, ty, 89) & 1) == 0 {
                                95
                            } else {
                                98
                            };
                            (base_wx, base_wy, pidx, 255u8)
                        } else if line_mode == 8 {
                            // CarPark bays ONLY: realistic abandoned sedans (`11`), cargo delivery vans (`12`) & burnt sedans (`10`)!
                            let has_parked_vehs = self.atlas.prop_light_cover.len() >= 13;
                            let h = tile_hash(tx, ty, 67) as usize;
                            let lslot: u8 = if has_parked_vehs {
                                match h % 5 {
                                    0 | 1 | 2 => 11, // Pair of weathered steel-blue & maroon sedans!
                                    3 => 12,         // Weathered utility cargo delivery van!
                                    _ => 10,         // Occasional burnt-out civilian wreck!
                                }
                            } else {
                                10
                            };
                            let swx = base_wx + ((tile_hash(tx, ty, 19) % 3) as i32) - 1;
                            let swy = base_wy + ((tile_hash(tx, ty, 37) % 3) as i32) - 1;
                            // Alternate subtle parking facing between NW-SE (`LCOV_BASE+`) & NE-SW (`LCOV_NE_BASE+`) for organic lot feel
                            let orient_base = if (h & 8) != 0 && lslot != 10 { LCOV_NE_BASE } else { LCOV_BASE };
                            (swx, swy, orient_base + lslot, 255u8)
                        } else if line_mode == 7 {
                            // Felled dead tree trunks & uprooted root-balls (`COVER 87..90`) strictly in OPEN clearings!
                            let swx = base_wx + ((tile_hash(tx, ty, 19) % 5) as i32) - 2;
                            let swy = base_wy + ((tile_hash(tx, ty, 37) % 5) as i32) - 2;
                            let fh = tile_hash(tx, ty, 83) as usize;
                            (swx, swy, FELLED_TREE_POOL[fh % FELLED_TREE_POOL.len()], 255u8)
                        } else if line_mode == 12 {
                            // Low dark juniper/conifer scrub understory (`COVER 126, 141, 142`) or stone curb beside standing trees
                            let swx = base_wx + ((tile_hash(tx, ty, 19) % 5) as i32) - 2;
                            let swy = base_wy + ((tile_hash(tx, ty, 37) % 5) as i32) - 2;
                            let uh = tile_hash(tx, ty, 71) as usize;
                            if (uh % 4) != 0 {
                                (swx, swy, UNDERSTORY_SCRUB[uh % UNDERSTORY_SCRUB.len()], 255u8)
                            } else {
                                (swx, swy, LCOV_BASE + LCOV_ROCKY[0], 255u8)
                            }
                        } else if line_mode > 0 {
                            // Continuous 8-way modular Sandbag Battlements (`53..60`, `77..80`) or Low Street Walls (`45..52`, `73..76`)!
                            let is_low_wall = theme == DistrictTheme::UrbanRuins;
                            let base_slot: u8 = if is_low_wall { 45 } else { 53 };
                            let diag_base: u8 = if is_low_wall { 73 } else { 77 };
                            let broken = (tile_hash(tx, ty, 73) % 100) < 42; // ~42% shell-breached / crumbled gaps!
                            let (ox, oy, pidx): (i32, i32, u8) = match line_mode {
                                3 => {
                                    if lc_e && lc_s && !lc_w && !lc_n { (4, 4, base_slot + 4) }
                                    else if lc_w && lc_s && !lc_e && !lc_n { (-2, 2, base_slot + 5) }
                                    else if lc_w && lc_n && !lc_e && !lc_s { (-4, -4, base_slot + 6) }
                                    else if lc_e && lc_n && !lc_w && !lc_s { (2, -2, base_slot + 7) }
                                    else if run_y { (0, 0, base_slot + 1) }
                                    else { (0, 0, base_slot) }
                                }
                                1 => (line_ox, 0, if broken { base_slot + 2 } else { base_slot }),
                                2 => (0, line_oy, if broken { base_slot + 3 } else { base_slot + 1 }),
                                4 => (line_ox, line_oy, if broken { diag_base + 1 } else { diag_base }),
                                5 => (line_ox, line_oy, if broken { diag_base + 3 } else { diag_base + 2 }),
                                _ => (0, 0, base_slot),
                            };
                            (base_wx + ox, base_wy + oy, pidx, 255u8)
                        } else {
                            let (jx, jy) = if theme == DistrictTheme::ContainerYard {
                                (((tile_hash(tx, ty, 19) % 3) as i32) - 1, ((tile_hash(tx, ty, 37) % 3) as i32) - 1)
                            } else {
                                (((tile_hash(tx, ty, 19) % 5) as i32) - 2, ((tile_hash(tx, ty, 37) % 5) as i32) - 2)
                            };
                            let swx = base_wx + jx;
                            let swy = base_wy + jy;
                            let lh = tile_hash(tx, ty, 11) as usize;
                            let pool: &[u8] = match theme {
                                DistrictTheme::MilitaryBase => &LCOV_MILBASE,
                                DistrictTheme::ContainerYard => &LCOV_YARD,
                                DistrictTheme::UrbanRuins => &LCOV_URBAN,
                                DistrictTheme::RockyCrags => &LCOV_ROCKY,
                                DistrictTheme::OldBattlefield => &LCOV_BATTLEFIELD,
                                DistrictTheme::Deadwood => &LCOV_ROCKY,
                            };
                            let lslot = pool[lh % pool.len()];
                            let pidx = if run_y && matches!(lslot, 3 | 7 | 9) {
                                // Align linear pipes, jersey walls & low street walls flush along NE–SW (`/`)!
                                LCOV_NE_BASE + lslot
                            } else {
                                LCOV_BASE + lslot
                            };
                            (swx, swy, pidx, 255u8)
                        }
                    } else {
                        let (jx, jy) = if matches!(theme, DistrictTheme::ContainerYard | DistrictTheme::MilitaryBase) {
                            (((tile_hash(tx, ty, 13) % 3) as i32) - 1, ((tile_hash(tx, ty, 29) % 3) as i32) - 1)
                        } else {
                            (((tile_hash(tx, ty, 13) % 7) as i32) - 3, ((tile_hash(tx, ty, 29) % 7) as i32) - 3)
                        };
                        let swx = base_wx + jx;
                        let swy = base_wy + jy;
                        let ch = tile_hash(tx, ty, 5) as usize;
                        let pidx = if is_farm_windbreak {
                            // Country estate windbreak tree line: tall columnar poplars, silver birches, ancient oaks!
                            if has_rich_trees {
                                STAND_WINDBREAK[ch % STAND_WINDBREAK.len()]
                            } else {
                                DEADWOOD_SNAGS[ch % DEADWOOD_SNAGS.len()]
                            }
                        } else if theme == DistrictTheme::RockyCrags {
                            // Cohesive geological stone family per map (each tight 2–5 rock outcrop matches in stone!)
                            let fam: &[u8] = match (s.map_id as usize) % NUM_MAPS {
                                0 => &ROCK_FAM_GRANITE,
                                1 => &ROCK_FAM_SHALE,
                                _ => &ROCK_FAM_BASALT,
                            };
                            fam[((tx * 3 + ty * 7) / 2) % fam.len()]
                        } else if theme == DistrictTheme::Deadwood && has_rich_trees {
                            // Natural regional woodland stands: conifers, silver birches, ancient oaks, weeping willows & battle-scarred snags!
                            let near_water = [
                                (tx.saturating_sub(4), ty),
                                ((tx + 4).min(MAP_W - 1), ty),
                                (tx, ty.saturating_sub(4)),
                                (tx, (ty + 4).min(MAP_H - 1)),
                            ]
                            .iter()
                            .any(|&(wx0, wy0)| matches!(s.tile_type[wy0 * MAP_W + wx0], TERRAIN_WATER | TERRAIN_FORD));
                            if feat_kind == Some(FeatureKind::PocketPark) {
                                STAND_URBAN_PARK[ch % STAND_URBAN_PARK.len()]
                            } else if near_water {
                                STAND_WATER_EDGE[ch % STAND_WATER_EDGE.len()]
                            } else {
                                // Smooth 5x5-tile species stands so spruce groves, birch pockets & oak clusters read organically!
                                let stand_id = tile_hash(tx / 5, ty / 5, 97 + (s.map_id as u32) * 13) % 10;
                                let pool: &[u8] = if s.map_id == 1 {
                                    // Black Forest: rich Schwarzwald spruce/pine dominance + birch/oak/willow pockets + occasional battle-scarred edge
                                    match stand_id {
                                        0..=3 => &STAND_BLACK_SPRUCE,
                                        4..=7 => &STAND_MIXED_WOODS,
                                        8 => &STAND_CHARRED_EDGE,
                                        _ => &DEADWOOD_SNAGS,
                                    }
                                } else {
                                    // Fulda Sprawl & Blackout Airfield: mixed European oaks, birches, poplars, pines & war-blasted deadwood
                                    match stand_id {
                                        0..=2 => &STAND_MIXED_WOODS,
                                        3..=4 => &STAND_BLACK_SPRUCE,
                                        5..=6 => &STAND_URBAN_PARK,
                                        7..=8 => &STAND_CHARRED_EDGE,
                                        _ => &DEADWOOD_SNAGS,
                                    }
                                };
                                pool[ch % pool.len()]
                            }
                        } else {
                            let pool: &[u8] = match theme {
                                DistrictTheme::Deadwood => &DEADWOOD_SNAGS,
                                DistrictTheme::RockyCrags => &ROCK_FAM_GRANITE,
                                DistrictTheme::ContainerYard => &YARD_POOL,
                                DistrictTheme::MilitaryBase => &MILBASE_POOL,
                                DistrictTheme::UrbanRuins => &URBAN_RUIN_POOL,
                                DistrictTheme::OldBattlefield => &BATTLEFIELD_DENSE_POOL,
                            };
                            pool[ch % pool.len()]
                        };
                        let ta = if self.tree_cutaway[idx] == cut_gen { 96u8 } else { 255u8 };
                        (swx, swy, pidx, ta)
                    };
                    let (sx_f, sy_f) = self.world3_to_fb_subpx(wx as f32, wy as f32, elev_z_px(s.tile_elev[idx]) as f32);
                    let sx = sx_f.floor() as i32;
                    let sy = sy_f.floor() as i32;
                    if sx >= -cull_pad && sx <= fw as i32 + cull_pad && sy >= lay.map_y0 - cull_pad && sy <= lay.map_y1 + cull_pad + 68 {
                        let pr = if prop_idx == 255 {
                            &self.atlas.prop_wall
                        } else if prop_idx >= LCOV_NE_BASE {
                            &self.atlas.prop_light_cover_ne[((prop_idx - LCOV_NE_BASE) as usize).min(n_lcov_max)]
                        } else if prop_idx >= LCOV_BASE {
                            &self.atlas.prop_light_cover[((prop_idx - LCOV_BASE) as usize).min(n_lcov_max)]
                        } else {
                            &self.atlas.prop_covers[(prop_idx as usize).min(n_cov_max)]
                        };
                        // Exact rectangular footprint for 2-tile straight walls, sandbags, fences & hedgerows!
                        if line_mode == 1 {
                            foot_rx = 15;
                            foot_ry = 5;
                        } else if line_mode == 2 {
                            foot_rx = 5;
                            foot_ry = 15;
                        } else if line_mode == 9 {
                            let (_, tan_x, tan_y, _) = farm_div.unwrap_or((DividerKind::Hedgerow, 1.0, 0.0, false));
                            if tan_x.abs() >= tan_y.abs() {
                                foot_rx = 14;
                                foot_ry = 5;
                            } else {
                                foot_rx = 5;
                                foot_ry = 14;
                            }
                        }
                        let y0 = (sy_f - (pr.anchor_y as f32 + 0.5) * prop_sc).floor() as i32 - 2;
                        let y1 = y0 + ((pr.h as f32) * prop_sc).ceil() as i32 + 4;
                        self.depth_list.push(DepthItem {
                            depth: wx + wy,
                            tie: depth_tie_key(wx, wy, 2, (prop_idx as usize) ^ (idx & 0xFF)),
                            x0: (wx - foot_rx as i32) as i16,
                            y0: (wy - foot_ry as i32) as i16,
                            x1: (wx + foot_rx as i32) as i16,
                            y1: (wy + foot_ry as i32) as i16,
                            y_min: y0.clamp(-32000, 32000) as i16,
                            y_max: y1.clamp(-32000, 32000) as i16,
                            kind: RenderKind::Prop {
                                sx: sx_f,
                                sy: sy_f,
                                prop_idx,
                                alpha: tree_alpha,
                            },
                        });
                    }
                }
            }
        }

        // 7a1a. Push Hand-Placed Strategic Choke-Point Concrete Pillboxes (`LCOVER 5`)!
        //       Guarded identically to `finalize_map_geometry` via `landmark_pos_clear`!
        let lm_pad = (180.0 * zoom).max(120.0) as i32;
        for (pbi, pb) in map_strategic_pillboxes(s.map_id).iter().enumerate() {
            if !landmark_pos_clear(s, pb.tx, pb.ty, 2) { continue; }
            let tidx = (pb.ty as usize) * MAP_W + (pb.tx as usize);
            let wx = pb.tx * TILE_PX + 8;
            let wy = pb.ty * TILE_PX + 8;
            let (sx_f, sy_f) = self.world3_to_fb_subpx(wx as f32, wy as f32, elev_z_px(s.tile_elev[tidx]) as f32);
            let sx = sx_f.floor() as i32;
            let sy = sy_f.floor() as i32;
            if sx >= -lm_pad && sx <= fw as i32 + lm_pad && sy >= lay.map_y0 - lm_pad && sy <= lay.map_y1 + lm_pad + 68 {
                let pr = &self.atlas.prop_light_cover[5usize.min(n_lcov_max)];
                let y0 = (sy_f - (pr.anchor_y as f32 + 0.5) * prop_sc).floor() as i32 - 2;
                let y1 = y0 + ((pr.h as f32) * prop_sc).ceil() as i32 + 4;
                self.depth_list.push(DepthItem {
                    depth: wx + wy,
                    tie: depth_tie_key(wx, wy, 2, 133 + pbi),
                    x0: (wx - 7) as i16,
                    y0: (wy - 7) as i16,
                    x1: (wx + 7) as i16,
                    y1: (wy + 7) as i16,
                    y_min: y0.clamp(-32000, 32000) as i16,
                    y_max: y1.clamp(-32000, 32000) as i16,
                    kind: RenderKind::Prop {
                        sx: sx_f,
                        sy: sy_f,
                        prop_idx: LCOV_BASE + 5u8,
                        alpha: 255,
                    },
                });
            }
        }

        // 7a1b. Push Iconic 3D Ruin Landmarks (Destroyed Factories, Fallen Skyscrapers, Collapsed Arches)
        //       and Continuous Power-Grid Pylon Corridors (Standing + Fallen Towers + Catenary Cables)!
        for (lmi, lm) in map_ruin_landmarks(s.map_id).iter().enumerate() {
            let big = matches!(lm.cover_idx, 13 | 14 | 22 | 23 | 24 | 25 | 26 | 27..=33);
            let pad = if big { 2 } else { 1 };
            if !landmark_pos_clear(s, lm.tx, lm.ty, pad) { continue; }
            let tidx = (lm.ty as usize) * MAP_W + (lm.tx as usize);
            let wx = lm.tx * TILE_PX + 8;
            let wy = lm.ty * TILE_PX + 8;
            let (sx_f, sy_f) = self.world3_to_fb_subpx(wx as f32, wy as f32, elev_z_px(s.tile_elev[tidx]) as f32);
            let sx = sx_f.floor() as i32;
            let sy = sy_f.floor() as i32;
            if sx >= -lm_pad && sx <= fw as i32 + lm_pad && sy >= lay.map_y0 - lm_pad && sy <= lay.map_y1 + lm_pad + 80 {
                let pr = &self.atlas.prop_covers[(lm.cover_idx as usize).min(n_cov_max)];
                let (lrx, lry) = if matches!(lm.cover_idx, 116 | 117) {
                    (26, 10) // Elongated NW–SE freight boxcar / flatcar
                } else if big || matches!(lm.cover_idx, 109..=115) {
                    (16, 16)
                } else {
                    (8, 8)
                };
                let y0 = (sy_f - (pr.anchor_y as f32 + 0.5) * prop_sc).floor() as i32 - 2;
                let y1 = y0 + ((pr.h as f32) * prop_sc).ceil() as i32 + 4;
                self.depth_list.push(DepthItem {
                    depth: wx + wy,
                    tie: depth_tie_key(wx, wy, 2, (lm.cover_idx as usize) ^ lmi),
                    x0: (wx - lrx) as i16,
                    y0: (wy - lry) as i16,
                    x1: (wx + lrx) as i16,
                    y1: (wy + lry) as i16,
                    y_min: y0.clamp(-32000, 32000) as i16,
                    y_max: y1.clamp(-32000, 32000) as i16,
                    kind: RenderKind::Prop {
                        sx: sx_f,
                        sy: sy_f,
                        prop_idx: lm.cover_idx,
                        alpha: 255,
                    },
                });
            }
        }

        // Resolve clean non-colliding tile for each pylon identically to `finalize_map_geometry` via `resolve_pylon_tile`!
        let mut pylon_cables: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(24);
        for (li, line) in map_pylon_corridors(s.map_id).iter().enumerate() {
            let mut prev_standing_fb: Option<(i32, i32)> = None;
            for (ni, node) in line.iter().enumerate() {
                let Some((ptx, pty)) = resolve_pylon_tile(s, node.tx, node.ty) else {
                    prev_standing_fb = None;
                    continue;
                };
                let tidx = (pty as usize) * MAP_W + (ptx as usize);
                let wx = ptx * TILE_PX + 8;
                let wy = pty * TILE_PX + 8;
                let (sx_f, sy_f) = self.world3_to_fb_subpx(wx as f32, wy as f32, elev_z_px(s.tile_elev[tidx]) as f32);
                let sx = sx_f.floor() as i32;
                let sy = sy_f.floor() as i32;
                let pidx: u8 = if node.fallen { 16 } else { 15 };
                if sx >= -lm_pad && sx <= fw as i32 + lm_pad && sy >= lay.map_y0 - lm_pad && sy <= lay.map_y1 + lm_pad + 80 {
                    let pr = &self.atlas.prop_covers[(pidx as usize).min(n_cov_max)];
                    let y0 = (sy_f - (pr.anchor_y as f32 + 0.5) * prop_sc).floor() as i32 - 2;
                    let y1 = y0 + ((pr.h as f32) * prop_sc).ceil() as i32 + 4;
                    self.depth_list.push(DepthItem {
                        depth: wx + wy,
                        tie: depth_tie_key(wx, wy, 2, (pidx as usize) ^ (li * 31 + ni)),
                        x0: (wx - 7) as i16,
                        y0: (wy - 7) as i16,
                        x1: (wx + 7) as i16,
                        y1: (wy + 7) as i16,
                        y_min: y0.clamp(-32000, 32000) as i16,
                        y_max: y1.clamp(-32000, 32000) as i16,
                        kind: RenderKind::Prop {
                            sx: sx_f,
                            sy: sy_f,
                            prop_idx: pidx,
                            alpha: 255,
                        },
                    });
                }
                if !node.fallen {
                    if let Some((psx, psy)) = prev_standing_fb {
                        let c_pad = lm_pad + 260;
                        let vis_any = (sx >= -c_pad && sx <= fw as i32 + c_pad && sy >= lay.map_y0 - c_pad && sy <= lay.map_y1 + c_pad)
                            || (psx >= -c_pad && psx <= fw as i32 + c_pad && psy >= lay.map_y0 - c_pad && psy <= lay.map_y1 + c_pad);
                        if vis_any {
                            pylon_cables.push((psx, psy, sx, sy));
                        }
                    }
                    prev_standing_fb = Some((sx, sy));
                } else {
                    // Fallen pylon breaks the high-voltage line cleanly!
                    prev_standing_fb = None;
                }
            }
        }
        // 7a2. Push ONE Unified Multi-Tile Architectural Building per Active Structure (zero HashMap lookup in strips!)
        self.frame_bldg_keys.clear();
        let b_pad = (150.0 * zoom).max(110.0) as i32;
        let nb_draw = (s.bldg_count as usize).min(MAX_BUILDINGS);
        for b in 0..nb_draw {
            if s.b_active[b] == 0 { continue; }
            let (bcx, bcy) = s.building_center_px(b);
            let el = s.building_base_elev(b);
            let (sx_f, sy_f) = self.world3_to_fb_subpx(bcx as f32, bcy as f32, elev_z_px(el) as f32);
            let sx = sx_f.floor() as i32;
            let sy = sy_f.floor() as i32;
            if sx >= -b_pad && sx <= fw as i32 + b_pad && sy >= lay.map_y0 - b_pad && sy <= lay.map_y1 + b_pad + 80 {
                let max_h = s.b_max_hp[b].max(1) as i32;
                let cur_h = s.b_hp[b].max(0) as i32;
                let dmg_idx: u8 = if cur_h * 100 > max_h * 60 { 0 } else if cur_h * 100 > max_h * 25 { 1 } else { 2 };
                let key = (
                    s.b_variant[b] % (BLDG_VARIANT_COUNT as u8),
                    s.b_stories[b].clamp(1, 3),
                    dmg_idx.min(2),
                    s.b_w[b].clamp(1, 5),
                    s.b_h[b].clamp(1, 5),
                    SpriteAtlas::bldg_style_seed(s.b_x[b], s.b_y[b]),
                );
                let pr = self.atlas.get_building_prop(key.0, key.1, key.2, key.3, key.4, key.5);
                let y0 = (sy_f - (pr.anchor_y as f32 + 0.5) * prop_sc).floor() as i32 - 2;
                let y1 = y0 + ((pr.h as f32) * prop_sc).ceil() as i32 + 4;
                let prop_alpha = (self.bldg_fade[b] * 255.0).round().clamp(58.0, 255.0) as u8;
                let prop_slot = self.frame_bldg_keys.len() as u16;
                self.frame_bldg_keys.push(key);
                let bx0 = (s.b_x[b] as i32) * TILE_PX;
                let by0 = (s.b_y[b] as i32) * TILE_PX;
                let bx1 = bx0 + (s.b_w[b] as i32) * TILE_PX;
                let by1 = by0 + (s.b_h[b] as i32) * TILE_PX;
                self.depth_list.push(DepthItem {
                    depth: bcx + bcy,
                    tie: depth_tie_key(bcx, bcy, 1, b),
                    x0: bx0 as i16,
                    y0: by0 as i16,
                    x1: bx1 as i16,
                    y1: by1 as i16,
                    y_min: y0.clamp(-32000, 32000) as i16,
                    y_max: y1.clamp(-32000, 32000) as i16,
                    kind: RenderKind::Building {
                        sx: sx_f,
                        sy: sy_f,
                        prop_slot,
                        alpha: prop_alpha,
                    },
                });
            }
        }
        // Update independent per-soldier micro-steering so infantry split & weave freely through scrapyard crevices!
        self.update_squad_members(s, tick);

        let unit_up = (84.0 * zoom).ceil() as i32 + 16;
        let unit_dn = (48.0 * zoom).ceil() as i32 + 16;
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0
                || s.u_state[i] == STATE_EMBARKED
                || s.u_state[i] == STATE_GARRISONED
                || s.u_garrison_bldg[i] >= 0
            {
                continue;
            }
            if self.fog_of_war && s.u_team[i] == 1 && (s.u_spotted[i] & 1) == 0 { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            if def.is_air || s.u_state[i] == STATE_JUMPING { continue; }
            let wx = s.u_x[i] >> FP_SHIFT;
            let wy = s.u_y[i] >> FP_SHIFT;
            if def.squad_size > 1 {
                // Individual per-soldier 3D depth sorting so each trooper weaves in front of & behind tall scrap!
                let sz = (def.squad_size as i32).min(5);
                let max_hp = s.u_max_hp[i].max(1) as i32;
                let alive_men = (((s.u_hp[i] as i32) * sz + max_hp - 1) / max_hp).clamp(1, sz) as usize;
                let s_up = (46.0 * zoom).ceil() as i32 + 12;
                let s_dn = (24.0 * zoom).ceil() as i32 + 12;
                for m in 0..alive_men {
                    let sm = self.squad_members[i * 5 + m];
                    let mwx = sm.wx.round() as i32;
                    let mwy = sm.wy.round() as i32;
                    let ez = world_elev_z(s, mwx, mwy);
                    let (sx, sy) = self.world3_to_fb(mwx, mwy, ez);
                    if sx >= -cull_pad && sx <= fw as i32 + cull_pad && sy >= lay.map_y0 - cull_pad && sy <= lay.map_y1 + cull_pad {
                        self.depth_list.push(DepthItem {
                            depth: mwx + mwy,
                            tie: depth_tie_key(mwx, mwy, 4, i * 5 + m),
                            x0: mwx as i16,
                            y0: mwy as i16,
                            x1: mwx as i16,
                            y1: mwy as i16,
                            y_min: (sy - s_up).clamp(-32000, 32000) as i16,
                            y_max: (sy + s_dn).clamp(-32000, 32000) as i16,
                            kind: RenderKind::Soldier { unit_idx: i as u16, member: m as u8 },
                        });
                    }
                }
                continue;
            }
            let z_off = world_elev_z(s, wx, wy);
            let (sx, sy) = self.world3_to_fb(wx, wy, z_off);
            if sx >= -cull_pad && sx <= fw as i32 + cull_pad && sy >= lay.map_y0 - cull_pad && sy <= lay.map_y1 + cull_pad {
                let depth = wx + wy;
                self.depth_list.push(DepthItem {
                    depth,
                    tie: depth_tie_key(wx, wy, 3, i),
                    x0: wx as i16,
                    y0: wy as i16,
                    x1: wx as i16,
                    y1: wy as i16,
                    y_min: (sy - unit_up).clamp(-32000, 32000) as i16,
                    y_max: (sy + unit_dn).clamp(-32000, 32000) as i16,
                    kind: RenderKind::Unit { idx: i as u16 },
                });
            }
        }
        let wreck_up = (78.0 * zoom).ceil() as i32 + 8;
        let wreck_dn = (38.0 * zoom).ceil() as i32 + 8;
        for k in 0..MAX_WRECKS {
            if s.w_active[k] == 0 { continue; }
            let wx = s.w_x[k] >> FP_SHIFT;
            let wy = s.w_y[k] >> FP_SHIFT;
            if self.fog_of_war && self.world_fog_vis(wx, wy) == 0 { continue; }
            let ez = world_elev_z(s, wx, wy);
            let (sx, sy) = self.world3_to_fb(wx, wy, ez);
            if sx >= -cull_pad && sx <= fw as i32 + cull_pad && sy >= lay.map_y0 - cull_pad && sy <= lay.map_y1 + cull_pad {
                // Pre-warm bespoke per-unit charred vehicle wreck before entering parallel strips!
                let w_var = ((k * 5 + (s.w_heading[k] as usize & 7)) % 3) as u8;
                self.atlas.ensure_vehicle_wreck(s.w_team[k], s.w_unit_type[k], s.w_heading[k], s.w_turret_heading[k], w_var);
                self.depth_list.push(DepthItem {
                    depth: wx + wy - 1,
                    tie: depth_tie_key(wx, wy, 0, k),
                    x0: wx as i16,
                    y0: wy as i16,
                    x1: wx as i16,
                    y1: wy as i16,
                    y_min: (sy - wreck_up).clamp(-32000, 32000) as i16,
                    y_max: (sy + wreck_dn).clamp(-32000, 32000) as i16,
                    kind: RenderKind::Wreck { idx: k as u16 },
                });
            }
        }
        // 7a2b. Push Persistent Fallen Infantry Droid Corpses (ground-hugging beneath live troops, occluded by walls/buildings!)
        let corpse_pad = (26.0 * zoom).ceil() as i32 + 8;
        for (ci, c) in self.droid_corpses.iter().enumerate() {
            if self.fog_of_war && self.world_fog_vis(c.wx, c.wy) == 0 { continue; }
            let ez = world_elev_z(s, c.wx, c.wy);
            let (sx, sy) = self.world3_to_fb(c.wx, c.wy, ez);
            if sx >= -cull_pad && sx <= fw as i32 + cull_pad && sy >= lay.map_y0 - cull_pad && sy <= lay.map_y1 + cull_pad {
                self.depth_list.push(DepthItem {
                    depth: c.wx + c.wy - 3,
                    tie: depth_tie_key(c.wx, c.wy, 0, 128 + (ci & 0x7F)),
                    x0: c.wx as i16,
                    y0: c.wy as i16,
                    x1: c.wx as i16,
                    y1: c.wy as i16,
                    y_min: (sy - corpse_pad).clamp(-32000, 32000) as i16,
                    y_max: (sy + corpse_pad).clamp(-32000, 32000) as i16,
                    kind: RenderKind::DroidCorpse { idx: ci as u16 },
                });
            }
        }
        // 7a2c. Push Shot-Down Crashing / Crashed Drone & VTOL Airframe Wrecks!
        let air_up = (74.0 * zoom).ceil() as i32 + 12;
        let air_dn = (36.0 * zoom).ceil() as i32 + 8;
        for ci in 0..self.crashed_air.len() {
            let cw = self.crashed_air[ci];
            let wx = cw.wx.round() as i32;
            let wy = cw.wy.round() as i32;
            if cw.sunken && cw.fall_t >= 1.0 { continue; }
            if self.fog_of_war && self.world_fog_vis(wx, wy) == 0 { continue; }
            let ez = world_elev_z(s, wx, wy);
            let air_z = if cw.fall_t < 1.0 { ((1.0 - cw.fall_t) * 34.0) as i32 } else { 0 };
            let (sx, sy) = self.world3_to_fb(wx, wy, ez + air_z);
            if sx >= -cull_pad && sx <= fw as i32 + cull_pad && sy >= lay.map_y0 - cull_pad && sy <= lay.map_y1 + cull_pad {
                self.atlas.ensure_air_wreck(cw.team, cw.unit_type, cw.heading, cw.variant);
                self.depth_list.push(DepthItem {
                    depth: wx + wy - 1 + if cw.fall_t < 1.0 { 16 } else { 0 },
                    tie: depth_tie_key(wx, wy, 0, 192 + (ci & 0x3F)),
                    x0: wx as i16,
                    y0: wy as i16,
                    x1: wx as i16,
                    y1: wy as i16,
                    y_min: (sy - air_up).clamp(-32000, 32000) as i16,
                    y_max: (sy + air_dn + (air_z as f32 * zoom) as i32).clamp(-32000, 32000) as i16,
                    kind: RenderKind::AirWreck { idx: ci as u16 },
                });
            }
        }
        for k in 0..MAX_FIRES {
            if s.f_active[k] == 0 { continue; }
            let wx = s.f_x[k] >> FP_SHIFT;
            let wy = s.f_y[k] >> FP_SHIFT;
            let ez = world_elev_z(s, wx, wy);
            let (sx, sy) = self.world3_to_fb(wx, wy, ez);
            if sx >= -cull_pad && sx <= fw as i32 + cull_pad && sy >= lay.map_y0 - cull_pad && sy <= lay.map_y1 + cull_pad {
                let fr = (s.f_radius[k] as i32).max(16);
                let ry_g = ((fr as f32) * 0.75 * zoom).ceil() as i32;
                let f_up = ry_g.max((72.0 * zoom).ceil() as i32) + 8;
                let f_dn = ry_g.max((24.0 * zoom).ceil() as i32) + 8;
                self.depth_list.push(DepthItem {
                    depth: wx + wy + 2,
                    tie: depth_tie_key(wx, wy, 5, k),
                    x0: wx as i16,
                    y0: wy as i16,
                    x1: wx as i16,
                    y1: wy as i16,
                    y_min: (sy - f_up).clamp(-32000, 32000) as i16,
                    y_max: (sy + f_dn).clamp(-32000, 32000) as i16,
                    kind: RenderKind::Fire { idx: k as u16 },
                });
            }
        }
        sort_depth_list(&mut self.depth_list);

        // Parallel Work-Stealing Horizontal-Strip Painter's Pass (100% bit-exact back-to-front order!)
        {
            let depth_items = &self.depth_list;
            let atlas = &self.atlas;
            let squad_members_ref = &self.squad_members;
            let unit_walk_dist_ref = &self.unit_walk_dist;
            let droid_corpses_ref = &self.droid_corpses;
            let crashed_air_ref = &self.crashed_air;
            let bldg_props: Vec<&crate::render::sprites::IsoProp> = self
                .frame_bldg_keys
                .iter()
                .map(|k| &atlas.prop_bldg_cache[k])
                .collect();
            let bldg_props_ref = &bldg_props;
            let fog_vis = &self.fog_vis;
            let fog_on = self.fog_of_war;
            let cam_x = self.cam_x;
            let cam_y = self.cam_y;
            let render_alpha = self.render_alpha;
            let map_y0_i = lay.map_y0;
            let depth_strips = if depth_items.len() >= 20 && fw * view_h >= 250_000 { 16 } else { 1 };

            parallel_strips(&mut self.fb, fw, map_y0, map_y0 + view_h, depth_strips, |strip, sy0, sy1| {
                let y_off = sy0 as i32;
                let clip_y0 = sy0 as i32;
                let clip_y1 = sy1 as i32;
                let w3_fb = |wx: i32, wy: i32, wz: i32| -> (i32, i32) {
                    let (ix, iy) = world_to_iso(wx, wy);
                    (
                        (((ix as f32) - cam_x) * zoom).floor() as i32,
                        map_y0_i + ((((iy - wz) as f32) - cam_y) * zoom).floor() as i32,
                    )
                };
                let w3_subpx = |wx: i32, wy: i32, wz: i32| -> (f32, f32) {
                    let (ix, iy) = world_to_iso(wx, wy);
                    (
                        ((ix as f32) - cam_x) * zoom,
                        (map_y0_i as f32) + (((iy - wz) as f32) - cam_y) * zoom,
                    )
                };
                let fog_at = |wx: i32, wy: i32| -> u8 {
                    if !fog_on { return 2; }
                    let tx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
                    let ty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
                    fog_vis[ty * MAP_W + tx]
                };

                for item in depth_items {
                    if (item.y_max as i32) < clip_y0 || (item.y_min as i32) >= clip_y1 {
                        continue;
                    }
                    match item.kind {
                        RenderKind::Prop { sx, sy, prop_idx, alpha } => {
                            let pr = if prop_idx == 255 {
                                &atlas.prop_wall
                            } else if prop_idx >= 224 {
                                &atlas.prop_light_cover_ne[((prop_idx - 224) as usize).min(atlas.prop_light_cover_ne.len().saturating_sub(1))]
                            } else if prop_idx >= 192 {
                                &atlas.prop_light_cover[((prop_idx - 192) as usize).min(atlas.prop_light_cover.len().saturating_sub(1))]
                            } else {
                                &atlas.prop_covers[(prop_idx as usize).min(atlas.prop_covers.len().saturating_sub(1))]
                            };
                            Self::blit_anchored_strip(
                                strip, fw, y_off, clip_y0, clip_y1,
                                &pr.pixels, &pr.row_bounds, pr.w, pr.h,
                                pr.anchor_x, pr.anchor_y, sx, sy, prop_sc, alpha as u32,
                            );
                        }
                        RenderKind::Building { sx, sy, prop_slot, alpha } => {
                            let pr = bldg_props_ref[prop_slot as usize];
                            Self::blit_anchored_strip(
                                strip, fw, y_off, clip_y0, clip_y1,
                                &pr.pixels, &pr.row_bounds, pr.w, pr.h,
                                pr.anchor_x, pr.anchor_y, sx, sy, prop_sc, alpha as u32,
                            );
                        }
                        RenderKind::Wreck { idx } => {
                            let idx = idx as usize;
                            let wx = s.w_x[idx] >> FP_SHIFT;
                            let wy = s.w_y[idx] >> FP_SHIFT;
                            let ez = world_elev_z(s, wx, wy);
                            let ut = s.w_unit_type[idx];
                            let team = s.w_team[idx];
                            let w_def = &UNIT_DEFS[(ut as usize).min(NUM_UNIT_TYPES - 1)];
                            let is_walker = w_def.move_class == MOVE_WALKER;
                            let is_supply = w_def.is_supply;
                            let w_var = ((idx * 5 + (s.w_heading[idx] as usize & 7)) % 3) as u8;
                            let u_zoom = zoom * atlas.unit_sheet(ut).render_scale;
                            let wtx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
                            let wty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
                            let sunken = s.tile_type[wty * MAP_W + wtx] == TERRAIN_WATER;
                            let (sx_f, sy_f) = w3_subpx(wx, wy, ez - if sunken { 5 } else { 0 });

                            let sh_r = if is_walker { 20 } else { 15 };
                            Self::draw_iso_world_circle_filled_strip(
                                strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                wx, wy, ez, sh_r, 0x060505, 130,
                            );
                            if sunken {
                                Self::draw_iso_world_circle_outline_strip(
                                    strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                    wx, wy, ez, 16, 0x38bdf8, 95, true,
                                );
                            }

                            if let Some(body) = atlas.get_unit_wreck_body(team, ut, s.w_heading[idx], w_var) {
                                Self::blit_unit_sprite_strip(
                                    strip, fw, y_off, clip_y0, clip_y1, body, sx_f, sy_f, u_zoom, 255,
                                );
                            }
                            if let Some(tur) = atlas.get_unit_wreck_turret(team, ut, s.w_turret_heading[idx], w_var) {
                                // Variant 0 (catastrophic cookoff): blown-off turret lies on the dirt beside the hull!
                                let (tx_f, ty_f) = if w_var == 0 && !sunken {
                                    let ang = ((idx as f32) * 2.13 + (s.w_heading[idx] as f32) * 0.04) % std::f32::consts::TAU;
                                    let ox = (ang.cos() * 11.5).round() as i32;
                                    let oy = (ang.sin() * 11.5).round() as i32;
                                    Self::draw_iso_world_circle_filled_strip(
                                        strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                        wx + ox, wy + oy, ez, 8, 0x060505, 115,
                                    );
                                    w3_subpx(wx + ox, wy + oy, ez - 3)
                                } else {
                                    (sx_f, sy_f)
                                };
                                Self::blit_unit_sprite_strip(
                                    strip, fw, y_off, clip_y0, clip_y1, tur, tx_f, ty_f, u_zoom, 255,
                                );
                            }

                            let burn_ttl = s.w_burn_ttl[idx];
                            let vis = fog_at(wx, wy);
                            if burn_ttl > 0 && vis >= 1 {
                                let burn_f = ((burn_ttl as f32) / 90.0).clamp(0.28, 1.0);
                                let fog_a = if vis == 1 { 0.55f32 } else { 1.0f32 };
                                let pulse = 0.86 + (((tick + (idx as i32) * 5) & 7) as f32) * 0.025;
                                let glow_r = if is_walker { 24 } else { 19 };
                                Self::draw_iso_world_circle_add_strip(
                                    strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                    wx, wy, ez + 2, glow_r, 0xf97316, (68.0 * burn_f * pulse * fog_a) as u32,
                                );
                                Self::draw_iso_world_circle_add_strip(
                                    strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                    wx, wy, ez + 3, glow_r / 2, 0xfacc15, (52.0 * burn_f * pulse * fog_a) as u32,
                                );

                                let base_f = ((tick / 2) as usize + idx * 3) & 7;
                                // Toppled walkers lie low on the dirt (`base_z = 5`) so flames rise directly out of the fallen hull!
                                let base_z = if is_walker { 5 } else if is_supply { 6 } else { 7 };
                                let main_sc = zoom * burn_f * if is_walker { 0.58 } else { 0.50 };
                                let side_sc = zoom * burn_f * if is_walker { 0.42 } else { 0.36 };
                                let alpha = (242.0 * fog_a * (0.65 + burn_f * 0.35)).round().min(255.0) as u32;

                                let (fx1, fy1) = w3_fb(wx - 4, wy + 2, ez + base_z - 2);
                                Self::blit_alpha_sprite_ex_strip(
                                    strip, fw, y_off, clip_y0, clip_y1,
                                    &atlas.fire_frames[(base_f + 3) & 7], fx1, fy1, side_sc, alpha, (idx & 1) == 0,
                                );
                                let (fx0, fy0) = w3_fb(wx + 2, wy - 1, ez + base_z);
                                Self::blit_alpha_sprite_ex_strip(
                                    strip, fw, y_off, clip_y0, clip_y1,
                                    &atlas.fire_frames[base_f], fx0, fy0, main_sc, alpha, (idx & 1) != 0,
                                );
                                if is_walker || is_supply {
                                    let (fx2, fy2) = w3_fb(wx + 5, wy + 3, ez + base_z - 3);
                                    Self::blit_alpha_sprite_ex_strip(
                                        strip, fw, y_off, clip_y0, clip_y1,
                                        &atlas.fire_frames[(base_f + 5) & 7], fx2, fy2, side_sc * 0.92, alpha, (idx & 1) == 0,
                                    );
                                }
                            }
                        }
                        RenderKind::DroidCorpse { idx } => {
                            let c = droid_corpses_ref[idx as usize];
                            let ez = world_elev_z(s, c.wx, c.wy);
                            let (sx_f, sy_f) = w3_subpx(c.wx, c.wy, ez);
                            let sh_r = if SpriteAtlas::droid_corpse_role(c.unit_type) == 5 { 8 } else { 6 };
                            Self::draw_iso_world_circle_filled_strip(
                                strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                c.wx, c.wy, ez, sh_r, 0x050506, 78,
                            );
                            let sp = atlas.get_droid_corpse(c.team, c.unit_type, c.heading, c.pose);
                            let c_zoom = zoom * atlas.droid_corpse_scale(c.unit_type);
                            Self::blit_unit_sprite_strip(
                                strip, fw, y_off, clip_y0, clip_y1, sp, sx_f, sy_f, c_zoom, 255,
                            );
                            if c.spark_ttl > 0 && ((tick + (idx as i32) * 3) & 3) == 0 {
                                let sc = if (idx & 1) == 0 { 0x38bdf8 } else { 0xfbbf24 };
                                Self::draw_iso_world_circle_add_strip(
                                    strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                    c.wx, c.wy, ez + 2, 4, sc, 130,
                                );
                            }
                        }
                        RenderKind::AirWreck { idx } => {
                            let cw = crashed_air_ref[idx as usize];
                            let wx = cw.wx.round() as i32;
                            let wy = cw.wy.round() as i32;
                            let ez = world_elev_z(s, wx, wy);
                            let air_z = if cw.fall_t < 1.0 { ((1.0 - cw.fall_t) * 34.0) as i32 } else { 0 };
                            let (sx_f, sy_f) = w3_subpx(wx, wy, ez + air_z);
                            let u_zoom = zoom * atlas.unit_sheet(cw.unit_type).render_scale;
                            let sh_a = if cw.fall_t < 1.0 { 70 } else { 118 };
                            Self::draw_iso_world_circle_filled_strip(
                                strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                wx, wy, ez, 13, 0x050506, sh_a,
                            );
                            if let Some(sp) = atlas.get_air_wreck(cw.team, cw.unit_type, cw.heading, cw.variant) {
                                Self::blit_unit_sprite_strip(
                                    strip, fw, y_off, clip_y0, clip_y1, sp, sx_f, sy_f, u_zoom, 255,
                                );
                            }
                            if cw.fall_t >= 1.0 && cw.burn_ttl > 0 {
                                let burn_f = ((cw.burn_ttl as f32) / 90.0).clamp(0.24, 1.0);
                                let base_f = ((tick / 2) as usize + (idx as usize) * 5) & 7;
                                let (fx, fy) = w3_fb(wx + 1, wy, ez + 4);
                                Self::draw_iso_world_circle_add_strip(
                                    strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                    wx, wy, ez + 2, 15, 0xf97316, (52.0 * burn_f) as u32,
                                );
                                Self::blit_alpha_sprite_ex_strip(
                                    strip, fw, y_off, clip_y0, clip_y1,
                                    &atlas.fire_frames[base_f], fx, fy, zoom * burn_f * 0.42, (220.0 * burn_f) as u32, (idx & 1) == 0,
                                );
                            }
                        }
                        RenderKind::Fire { idx } => {
                            let idx = idx as usize;
                            let wx = s.f_x[idx] >> FP_SHIFT;
                            let wy = s.f_y[idx] >> FP_SHIFT;
                            let mut fire_vis = 2u8;
                            if fog_on {
                                let tx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1);
                                let ty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1);
                                let mut best = 0u8;
                                for (ox, oy) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
                                    let nx = (tx + ox).clamp(0, MAP_W as i32 - 1) as usize;
                                    let ny = (ty + oy).clamp(0, MAP_H as i32 - 1) as usize;
                                    let v = fog_vis[ny * MAP_W + nx];
                                    if v > best { best = v; }
                                    if best == 2 { break; }
                                }
                                if best == 0 { continue; }
                                fire_vis = best;
                            }
                            let ez = world_elev_z(s, wx, wy);
                            let fr = (s.f_radius[idx] as i32).max(12);
                            let ttl_fade = ((s.f_ttl[idx] as f32) / 36.0).clamp(0.24, 1.0);
                            // Smooth organic ignition grow-in (`0 -> 18` ticks) so fires swell naturally instead of popping in at 100%!
                            let grow_in = if s.f_age[idx] == 0 && s.f_ttl[idx] <= 120 {
                                1.0f32 // Direct static test fixture
                            } else {
                                ((s.f_age[idx] as f32 + 2.0) / 18.0).clamp(0.22, 1.0)
                            };
                            let intensity = ttl_fade * grow_in;
                            let fog_mul = if fire_vis == 1 { 0.58f32 } else { 1.0f32 };
                            let pulse = 0.88 + (((tick + (idx as i32) * 3) & 7) as f32) * 0.022;

                            Self::draw_iso_world_circle_add_strip(
                                strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                wx, wy, ez, ((fr as f32) * (0.55 + 0.45 * grow_in)) as i32, 0xea580c, (72.0 * intensity * pulse * fog_mul) as u32,
                            );
                            Self::draw_iso_world_circle_add_strip(
                                strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                wx, wy, ez, ((fr as f32) * 0.48 * (0.55 + 0.45 * grow_in)) as i32, 0xfacc15, (58.0 * intensity * pulse * fog_mul) as u32,
                            );

                            let base_f = ((tick / 2) as usize + idx * 5) & 7;
                            let sc_base = zoom * ((fr as f32) / 26.0).clamp(0.45, 1.25) * (0.44 + intensity * 0.26);
                            let alpha = (238.0 * fog_mul * (0.45 + 0.55 * grow_in)).round() as u32;

                            let (fx_c, fy_c) = w3_fb(wx, wy, ez);
                            if fr > 16 && grow_in >= 0.48 {
                                let (fx_l, fy_l) = w3_fb(wx - 7, wy - 2, ez);
                                let (fx_r, fy_r) = w3_fb(wx + 7, wy + 2, ez);
                                let side_sc = sc_base * ((grow_in - 0.35) / 0.65).clamp(0.35, 1.0);
                                Self::blit_alpha_sprite_ex_strip(
                                    strip, fw, y_off, clip_y0, clip_y1,
                                    &atlas.fire_frames[(base_f + 2) & 7], fx_l, fy_l, side_sc * 0.76, alpha, true,
                                );
                                Self::blit_alpha_sprite_ex_strip(
                                    strip, fw, y_off, clip_y0, clip_y1,
                                    &atlas.fire_frames[(base_f + 5) & 7], fx_r, fy_r, side_sc * 0.72, alpha, false,
                                );
                            }
                            Self::blit_alpha_sprite_ex_strip(
                                strip, fw, y_off, clip_y0, clip_y1,
                                &atlas.fire_frames[base_f], fx_c, fy_c, sc_base, alpha, (idx & 1) != 0,
                            );
                        }
                        RenderKind::Unit { idx } => {
                            let idx = idx as usize;
                            let wx = s.u_x[idx] >> FP_SHIFT;
                            let wy = s.u_y[idx] >> FP_SHIFT;
                            let g_st = Simulation::unit_garrison_stories(s, idx);
                            let ez = world_elev_z(s, wx, wy) + if g_st > 0 { BLDG_ROOF_Z_PX[g_st] - 4 } else { 0 };
                            if s.u_team[idx] == 0 && g_st == 0 {
                                let utx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
                                let uty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
                                let utt = s.tile_type[uty * MAP_W + utx];
                                if utt == TERRAIN_DENSE_COVER || utt == TERRAIN_LIGHT_COVER {
                                    let r_w = if UNIT_DEFS[s.u_type[idx] as usize].squad_size > 1 { 12 } else { 15 };
                                    Self::draw_iso_world_circle_filled_strip(
                                        strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                        wx, wy, ez, r_w, 0x0ea5e9, 44,
                                    );
                                    Self::draw_iso_world_circle_outline_strip(
                                        strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                        wx, wy, ez, r_w, 0x67e8f9, 210, false,
                                    );
                                }
                            }
                            Self::draw_unit_iso_strip(
                                strip, fw, y_off, clip_y0, clip_y1, map_y0_i,
                                cam_x, cam_y, zoom, render_alpha, atlas, s, idx, tick, ez,
                                unit_walk_dist_ref[idx],
                            );
                        }
                        RenderKind::Soldier { unit_idx, member } => {
                            let idx = unit_idx as usize;
                            let m = member as usize;
                            let sm = squad_members_ref[idx * 5 + m];
                            let mwx = sm.wx.round() as i32;
                            let mwy = sm.wy.round() as i32;
                            let ez = world_elev_z(s, mwx, mwy);
                            if s.u_team[idx] == 0 {
                                let utx = (mwx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
                                let uty = (mwy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
                                let utt = s.tile_type[uty * MAP_W + utx];
                                if utt == TERRAIN_DENSE_COVER || utt == TERRAIN_LIGHT_COVER {
                                    Self::draw_iso_world_circle_outline_strip(
                                        strip, fw, y_off, clip_y0, clip_y1, map_y0_i, cam_x, cam_y, zoom,
                                        mwx, mwy, ez, 5, 0x67e8f9, 155, false,
                                    );
                                }
                            }
                            Self::draw_soldier_iso_strip(
                                strip, fw, y_off, clip_y0, clip_y1, map_y0_i,
                                cam_x, cam_y, zoom, render_alpha, atlas, s, idx, m, sm, tick, ez,
                            );
                        }
                    }
                }
            });
        }

        // 7a3. Sagging High-Voltage Catenary Power Cables linking consecutive standing pylons!
        if !pylon_cables.is_empty() && zoom >= 0.38 && self.atlas.prop_covers.len() > 15 {
            let pr_py = &self.atlas.prop_covers[15];
            let arm_up = (pr_py.anchor_y as f32) * 0.78 * prop_sc;
            let arm_dx = (pr_py.w as f32) * 0.21 * prop_sc;
            let cable_a: u32 = if zoom >= 0.70 { 150 } else { 112 };
            let glint_a: u32 = if zoom >= 0.70 { 46 } else { 28 };
            for &(x0, y0, x1, y1) in &pylon_cables {
                let span = ((x1 - x0) as f32).hypot((y1 - y0) as f32);
                let sag = (span * 0.088).clamp(4.0, 28.0 * zoom);
                for &side in &[-1.0f32, 1.0f32] {
                    let ax0 = x0 as f32 + side * arm_dx;
                    let ay0 = y0 as f32 - arm_up;
                    let ax1 = x1 as f32 + side * arm_dx;
                    let ay1 = y1 as f32 - arm_up;
                    const SEGS: usize = 8;
                    let mut px_prev = ax0.round() as i32;
                    let mut py_prev = ay0.round() as i32;
                    for k in 1..=SEGS {
                        let t = (k as f32) / (SEGS as f32);
                        let droop = 4.0 * t * (1.0 - t) * sag;
                        let nx = (ax0 + (ax1 - ax0) * t).round() as i32;
                        let ny = (ay0 + (ay1 - ay0) * t + droop).round() as i32;
                        self.draw_line_clipped(px_prev, py_prev - 1, nx, ny - 1, 0x8b95a5, glint_a, false);
                        self.draw_line_clipped(px_prev, py_prev, nx, ny, 0x101317, cable_a, false);
                        px_prev = nx;
                        py_prev = ny;
                    }
                }
            }
        }

        // 7b. Real-Time 3-State Tactical Fog of War Shroud Pass (smooth bilinear isometric shroud!)
        if self.fog_of_war {
            self.apply_fog_overlay();
        }

        // 7c. Unified 3D Depth-Layered Volumetric Smoke Clouds & In-Smoke / Open-Air Explosions!
        // Interleaves explosions INSIDE smoke clouds with subsurface thundercloud glow & foreground puffs!
        smoke_fx::render_volumetric_smoke_and_explosions(
            &mut self.fb,
            fw,
            lay.map_y0,
            lay.map_y1,
            self.cam_x,
            self.cam_y,
            zoom,
            s,
            tick,
            &self.atlas,
            &self.explosions,
            self.fog_of_war,
            &self.fog_vis,
        );

        // 7d. Crisp Above-Fog / Above-Smoke Selected-Unit LOS-Split Range Rings, FOV Perimeter, Cone & Readout!
        if !selected.is_empty() && !modal_open {
            self.draw_selected_units_fov_layer(s, selected, false);
        }

        // 7e. Interactive WARNO `[C]` Cursor 3D LOS & FOV Preview Raycaster
        if self.show_los_tool {
            self.draw_los_overlay(s, selected);
        }

        // 8. Air Layer Pass
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_state[i] == STATE_EMBARKED { continue; }
            if self.fog_of_war && s.u_team[i] == 1 && (s.u_spotted[i] & 1) == 0 { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let jumping = s.u_state[i] == STATE_JUMPING;
            if !def.is_air && !jumping { continue; }
            let (wx_f, wy_f) = self.unit_interp_world(s, i);
            let wx = wx_f.round() as i32;
            let wy = wy_f.round() as i32;
            let ez = world_elev_z(s, wx, wy);
            let lift = if jumping {
                let tot = s.u_action_total[i].max(1) as f32;
                let tn = 1.0 - (s.u_action_timer[i] as f32 / tot);
                ((tn * std::f32::consts::PI).sin() * 52.0) as i32
            } else {
                // Smooth symmetric hover wave (0,1,2,1) — eliminates sawtooth 3->0 snap!
                const HOVER_WAVE: [i32; 4] = [0, 1, 2, 1];
                32 + HOVER_WAVE[(((tick + (i as i32) * 3) >> 3) as usize) & 3]
            };
            // Ground silhouette shadow already cast in Pass 6d (strictly beneath buildings & trees!).
            self.draw_unit_iso(s, i, tick, ez + lift);
        }

        // 9. Active 3D Projectiles — Weapon-Archetype Accurate, Smooth 60Hz Sub-Tick Interpolated
        //    with True 3D Parabolic Ballistic Arcs (Artillery/Mortars/Missiles/AGL)!
        let z_bolt = zoom.powf(0.84).clamp(0.45, 3.6);
        let back_alpha = (1.0 - self.render_alpha).clamp(0.0, 1.0);
        for i in 0..MAX_PROJ {
            if s.p_active[i] == 0 { continue; }
            let sdef = &UNIT_DEFS[(s.p_source_type[i] as usize).min(NUM_UNIT_TYPES - 1)];
            let fam = s.p_dmg_family[i];
            let is_ind = (s.p_flags[i] & PFLAG_INDIRECT) != 0;
            let (vfx_kind, vfx_scale, core_rgb, glow_rgb) = weapon_fx::classify_weapon_vfx(sdef, fam, is_ind);

            let mut pwx_f = ((s.p_x[i] as f32) - (s.p_vx[i] as f32) * back_alpha) * (1.0 / 256.0);
            let mut pwy_f = ((s.p_y[i] as f32) - (s.p_vy[i] as f32) * back_alpha) * (1.0 / 256.0);
            let vx_w = (s.p_vx[i] as f32) * (1.0 / 256.0);
            let vy_w = (s.p_vy[i] as f32) * (1.0 / 256.0);
            let spd_w = vx_w.hypot(vy_w).max(0.5);
            let (dir_x, dir_y) = (vx_w / spd_w, vy_w / spd_w);

            let sx0_f = (s.p_start_x[i] as f32) * (1.0 / 256.0);
            let sy0_f = (s.p_start_y[i] as f32) * (1.0 / 256.0);
            let tx_f = (s.p_target_x[i] as f32) * (1.0 / 256.0);
            let ty_f = (s.p_target_y[i] as f32) * (1.0 / 256.0);
            let total_d = (tx_f - sx0_f).hypot(ty_f - sy0_f).max(1.0);
            let rem_d = (tx_f - pwx_f).hypot(ty_f - pwy_f);
            let u = (1.0 - rem_d / total_d).clamp(0.0, 1.0);

            // Align visual projectile origin smoothly with exact O(1) per-angle mapped barrel tip
            // (blending by `w = 1 - u` from exact barrel tip at launch -> exact sim impact at target!).
            let mut src_z = s.p_src_z[i] as f32;
            let su = s.p_source_unit[i];
            if su >= 0 && (su as usize) < MAX_UNITS {
                let ui = su as usize;
                if s.u_active[ui] != 0 && s.u_garrison_bldg[ui] < 0 {
                    if sdef.squad_size > 1 {
                        if !is_ind && vfx_kind != WeaponVfxKind::RocketBackblast && fam != DMG_HE_BLAST {
                            continue;
                        }
                        let shooter = (self.squad_last_shooter[ui] as usize).min(4);
                        let sm = self.squad_members[ui * 5 + shooter];
                        if sm.inited {
                            let (iso_dx, iso_dy) = self.atlas.muzzle_iso_offset(s.p_source_type[i], sm.heading, 0);
                            let ez_m = world_elev_z(s, sm.wx.round() as i32, sm.wy.round() as i32) as f32;
                            let mx = sm.wx + iso_dx * 0.5;
                            let my = sm.wy - iso_dx * 0.5;
                            src_z = ez_m - iso_dy;
                            let w = (1.0 - u).clamp(0.0, 1.0);
                            pwx_f += (mx - sx0_f) * w;
                            pwy_f += (my - sy0_f) * w;
                        }
                    } else {
                        let seq = self.unit_shot_seq[ui].wrapping_sub(1);
                        let (mx, my, mz) = self.atlas_muzzle_world(s, ui, seq, fam);
                        src_z = mz;
                        let w = (1.0 - u).clamp(0.0, 1.0);
                        pwx_f += (mx - sx0_f) * w;
                        pwy_f += (my - sy0_f) * w;
                    }
                }
            }

            let pwx_i = pwx_f.round() as i32;
            let pwy_i = pwy_f.round() as i32;
            if self.fog_of_war && self.world_fog_vis(pwx_i, pwy_i) < 2 {
                continue;
            }

            // Compute 3D elevation + realistic parabolic ballistic arc so artillery, mortars,
            // grenades, and lofted missiles visibly arc across the isometric sky!
            let dst_z = (world_elev_z(s, tx_f.round() as i32, ty_f.round() as i32) + 8) as f32;
            let peak_h = if is_ind {
                (total_d * 0.25).clamp(32.0, 82.0)
            } else if vfx_kind == WeaponVfxKind::RocketBackblast {
                (total_d * 0.075).clamp(7.0, 20.0)
            } else if fam == DMG_HE_BLAST {
                (total_d * 0.14).clamp(11.0, 28.0)
            } else {
                0.0
            };
            let arc_at = |t: f32| -> f32 {
                let tc = t.clamp(0.0, 1.0);
                src_z + (dst_z - src_z) * tc + 4.0 * tc * (1.0 - tc) * peak_h
            };

            let tail_world_len = match vfx_kind {
                WeaponVfxKind::HeavyCannon => if is_ind { 16.0 } else { 28.0 },
                WeaponVfxKind::RailgunPlasma => 32.0,
                WeaponVfxKind::RocketBackblast => 9.5,
                WeaponVfxKind::Autocannon => 21.0,
                WeaponVfxKind::Flamer => 14.0,
                WeaponVfxKind::BioSonic => 9.5,
                WeaponVfxKind::BallisticSmall => 13.0,
            };
            let tail_u = (u - tail_world_len / total_d).max(0.0);
            let twx_f = pwx_f - dir_x * tail_world_len.min(u * total_d);
            let twy_f = pwy_f - dir_y * tail_world_len.min(u * total_d);

            let ez_head = arc_at(u);
            let ez_tail = arc_at(tail_u);
            let (hx, hy) = self.world3_to_fb_subpx(pwx_f, pwy_f, ez_head);
            let (tx, ty) = self.world3_to_fb_subpx(twx_f, twy_f, ez_tail);

            match vfx_kind {
                WeaponVfxKind::RocketBackblast => {
                    // 1. Trailing billowing exhaust smoke puffs behind the rocket motor!
                    let puff_scale = (0.75 + vfx_scale * 0.35) * z_bolt;
                    for k in 1..=4 {
                        let d_back = (k as f32) * 5.2 + ((tick + i as i32 * 3) & 3) as f32 * 0.45;
                        let ku = (u - d_back / total_d).max(0.0);
                        if ku <= 0.005 { continue; }
                        let swx = pwx_f - dir_x * d_back;
                        let swy = pwy_f - dir_y * d_back;
                        let (sx, sy) = self.world3_to_fb_subpx(swx, swy, arc_at(ku));
                        let r_puff = (1.15 + (k as f32) * 0.55) * puff_scale;
                        let a_puff = (0.58 - (k as f32) * 0.11).max(0.10);
                        weapon_fx::draw_smoke_orb(
                            &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                            sx, sy, r_puff, 0xcbd5e1, a_puff,
                        );
                    }
                    // 2. Dark metallic missile body with bright warhead nose!
                    let body_r = (0.95 + vfx_scale * 0.32) * z_bolt;
                    weapon_fx::draw_shell_body(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        tx, ty, hx, hy, body_r, 0x334155, 0xf1f5f9,
                    );
                    // 3. Flickering white-hot / orange rocket thruster flare at tail nozzle!
                    let flicker = if ((tick + i as i32) & 1) == 0 { 1.12 } else { 0.88 };
                    weapon_fx::draw_glow_orb(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        tx, ty, (2.2 + vfx_scale * 0.65) * z_bolt * flicker,
                        core_rgb, glow_rgb, 0.96,
                    );
                }

                WeaponVfxKind::HeavyCannon => {
                    if is_ind {
                        // Parabolic arcing 155mm/203mm artillery / mortar shell: smoke trail + dark iron shell + glowing tracer base!
                        for k in 1..=3 {
                            let d_back = (k as f32) * 6.5;
                            let ku = (u - d_back / total_d).max(0.0);
                            if ku <= 0.01 { continue; }
                            let (sx, sy) = self.world3_to_fb_subpx(
                                pwx_f - dir_x * d_back,
                                pwy_f - dir_y * d_back,
                                arc_at(ku),
                            );
                            weapon_fx::draw_smoke_orb(
                                &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                                sx, sy, (1.1 + k as f32 * 0.45) * z_bolt, 0x94a3b8, 0.42 - k as f32 * 0.09,
                            );
                        }
                        weapon_fx::draw_tapered_bolt(
                            &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                            tx, ty, hx, hy, (1.35 + vfx_scale * 0.35) * z_bolt, core_rgb, glow_rgb, 0.96,
                        );
                        weapon_fx::draw_shell_body(
                            &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                            tx + (hx - tx) * 0.35, ty + (hy - ty) * 0.35, hx, hy,
                            (0.95 + vfx_scale * 0.22) * z_bolt, 0x475569, 0xfef08a,
                        );
                    } else {
                        // Direct-fire 125mm MBT APFSDS hypervelocity penetrator spearhead!
                        weapon_fx::draw_tapered_bolt(
                            &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                            tx, ty, hx, hy, (1.25 + vfx_scale * 0.38) * z_bolt, core_rgb, glow_rgb, 1.0,
                        );
                    }
                }

                WeaponVfxKind::RailgunPlasma => {
                    // Hypervelocity glowing railgun dart + traveling perpendicular Mach shock-ring!
                    weapon_fx::draw_tapered_bolt(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        tx, ty, hx, hy, (1.05 + vfx_scale * 0.35) * z_bolt, core_rgb, glow_rgb, 1.0,
                    );
                    let mx = tx + (hx - tx) * 0.55;
                    let my = ty + (hy - ty) * 0.55;
                    weapon_fx::draw_mach_ring(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        mx, my, hx - tx, hy - ty, (3.6 + vfx_scale * 1.4) * z_bolt, glow_rgb, 0.85,
                    );
                }

                WeaponVfxKind::Autocannon => {
                    if fam == DMG_HE_BLAST {
                        // Lobbed AGL grenade: visible dark-olive shell with glowing amber tracer tail!
                        weapon_fx::draw_tapered_bolt(
                            &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                            tx, ty, hx, hy, 1.05 * z_bolt, core_rgb, glow_rgb, 0.90,
                        );
                        weapon_fx::draw_shell_body(
                            &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                            tx + (hx - tx) * 0.50, ty + (hy - ty) * 0.50, hx, hy,
                            0.85 * z_bolt, 0x3f4f3f, 0xfde047,
                        );
                    } else {
                        // Punchy glowing autocannon / flak slug!
                        weapon_fx::draw_tapered_bolt(
                            &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                            tx, ty, hx, hy, (0.90 + vfx_scale * 0.32) * z_bolt, core_rgb, glow_rgb, 0.98,
                        );
                    }
                }

                WeaponVfxKind::Flamer => {
                    // Expanding billowing fire/plasma orbs!
                    for k in 0..3 {
                        let f = k as f32 * 0.45;
                        let ox = hx + (tx - hx) * f;
                        let oy = hy + (ty - hy) * f;
                        let r = (2.8 + f * 2.2) * vfx_scale * 0.65 * z_bolt;
                        weapon_fx::draw_glow_orb(
                            &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                            ox, oy, r, core_rgb, glow_rgb, 0.88 - f * 0.22,
                        );
                    }
                }

                WeaponVfxKind::BioSonic => {
                    // Glowing caustic/sonic orb + pulsing shockwave crescent!
                    weapon_fx::draw_glow_orb(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        hx, hy, (2.2 + vfx_scale * 0.85) * z_bolt, core_rgb, glow_rgb, 0.92,
                    );
                    weapon_fx::draw_mach_ring(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        hx, hy, hx - tx, hy - ty, (3.2 + vfx_scale * 1.6) * z_bolt, glow_rgb, 0.82,
                    );
                }

                WeaponVfxKind::BallisticSmall => {
                    // Crisp slender glowing tracer dart!
                    weapon_fx::draw_tapered_bolt(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        tx, ty, hx, hy, (0.58 + vfx_scale * 0.36) * z_bolt, core_rgb, glow_rgb, 0.94,
                    );
                }
            }
        }

        // 10. Weapon Visual Shots (Individual Trooper Tracers, Railgun Lances, Rolling Flamers, Bio-Sonic Waves),
        //     Directional Multi-Frame Muzzle Flash Sprites, Legacy Beams & 3D Particles!
        for vi in 0..self.visual_shots.len() {
            let vs = self.visual_shots[vi];
            if self.fog_of_war
                && self.world_fog_vis(vs.x0 as i32, vs.y0 as i32) < 2
                && self.world_fog_vis(vs.x1 as i32, vs.y1 as i32) < 2
            {
                continue;
            }
            let max_a = vs.max_age.max(1) as f32;
            let prog = ((vs.age as f32) + 0.65) / max_a;
            let fade = (1.0 - (vs.age as f32) / max_a).clamp(0.0, 1.0);
            let total_d = (vs.x1 - vs.x0).hypot(vs.y1 - vs.y0).max(1.0);

            match vs.kind {
                WeaponVfxKind::BallisticSmall | WeaponVfxKind::Autocannon => {
                    // Crisp, snappy, fast-flying tracer bolt zipping cleanly from weapon barrel -> target!
                    let t1 = prog.clamp(0.08, 1.0);
                    let bolt_px = if vs.kind == WeaponVfxKind::Autocannon { 28.0 } else { 19.0 };
                    let bolt_u = (bolt_px / total_d).clamp(0.10, 0.30);
                    let t0 = (t1 - bolt_u).max(0.0);
                    let p0x = vs.x0 + (vs.x1 - vs.x0) * t0;
                    let p0y = vs.y0 + (vs.y1 - vs.y0) * t0;
                    let p0z = vs.z0 + (vs.z1 - vs.z0) * t0;
                    let p1x = vs.x0 + (vs.x1 - vs.x0) * t1;
                    let p1y = vs.y0 + (vs.y1 - vs.y0) * t1;
                    let p1z = vs.z0 + (vs.z1 - vs.z0) * t1;
                    let (sx0, sy0) = self.world3_to_fb_subpx(p0x, p0y, p0z);
                    let (sx1, sy1) = self.world3_to_fb_subpx(p1x, p1y, p1z);
                    let hr = (0.50 + 0.42 * vs.caliber) * z_bolt;
                    weapon_fx::draw_tapered_bolt(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        sx0, sy0, sx1, sy1, hr, vs.core_rgb, vs.glow_rgb, (0.45 + 0.55 * fade).min(1.0),
                    );
                }

                WeaponVfxKind::RailgunPlasma => {
                    // 3-Part Modular Animated Beam: [Accelerator Start Cap] + [Periodic Mach-Ring & Helix Mid] + [Armor Impact Cap]!
                    let (sx0, sy0) = self.world3_to_fb_subpx(vs.x0, vs.y0, vs.z0);
                    let (sx1, sy1) = self.world3_to_fb_subpx(vs.x1, vs.y1, vs.z1);
                    let frame = (((vs.age * 4) / vs.max_age.max(1)).clamp(0, 3)) as usize;
                    let beam_scale = (0.36 + vs.caliber * 0.24) * zoom * 0.56;
                    let scroll_px = (vs.age as f32) * 4.2;
                    let alpha = if fade > 0.28 { 1.0 } else { (fade / 0.28).clamp(0.0, 1.0) };
                    weapon_fx::blit_segmented_beam(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        weapon_fx::BeamStyle::Railgun,
                        sx0, sy0, sx1, sy1, beam_scale, frame, scroll_px,
                        vs.glow_rgb, alpha, true,
                    );
                }

                WeaponVfxKind::Flamer => {
                    // 3-Part Modular Animated Flame/Plasma Stream: [Nozzle Cone] + [Scrolling Periodic Fire Ribbon] + [Engulfing Impact]!
                    let reach = (prog * 3.1).clamp(0.28, 1.0);
                    let tx = vs.x0 + (vs.x1 - vs.x0) * reach;
                    let ty = vs.y0 + (vs.y1 - vs.y0) * reach;
                    let tz = vs.z0 + (vs.z1 - vs.z0) * reach;
                    let (sx0, sy0) = self.world3_to_fb_subpx(vs.x0, vs.y0, vs.z0);
                    let (sx1, sy1) = self.world3_to_fb_subpx(tx, ty, tz);
                    let frame = (((vs.age * 4) / vs.max_age.max(1)).clamp(0, 3)) as usize;
                    let beam_scale = (0.42 + vs.caliber * 0.26) * zoom * 0.54;
                    let scroll_px = (vs.age as f32) * 6.2;
                    let alpha = if fade > 0.25 { 0.96 } else { (fade / 0.25).clamp(0.0, 1.0) * 0.96 };
                    weapon_fx::blit_segmented_beam(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        weapon_fx::BeamStyle::Flamer,
                        sx0, sy0, sx1, sy1, beam_scale, frame, scroll_px,
                        vs.glow_rgb, alpha, reach >= 0.90,
                    );
                }

                WeaponVfxKind::BioSonic => {
                    // 3-Part Modular Animated Bio-Sonic Wave: [Emitter Flare] + [Marching Sonic Crescents] + [Psychic Impact Halo]!
                    let reach = (prog * 2.6).clamp(0.32, 1.0);
                    let tx = vs.x0 + (vs.x1 - vs.x0) * reach;
                    let ty = vs.y0 + (vs.y1 - vs.y0) * reach;
                    let tz = vs.z0 + (vs.z1 - vs.z0) * reach;
                    let (sx0, sy0) = self.world3_to_fb_subpx(vs.x0, vs.y0, vs.z0);
                    let (sx1, sy1) = self.world3_to_fb_subpx(tx, ty, tz);
                    let frame = (((vs.age * 4) / vs.max_age.max(1)).clamp(0, 3)) as usize;
                    let beam_scale = (0.38 + vs.caliber * 0.25) * zoom * 0.54;
                    let scroll_px = (vs.age as f32) * 5.2;
                    let alpha = if fade > 0.25 { 0.98 } else { (fade / 0.25).clamp(0.0, 1.0) * 0.98 };
                    weapon_fx::blit_segmented_beam(
                        &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                        weapon_fx::BeamStyle::BioSonic,
                        sx0, sy0, sx1, sy1, beam_scale, frame, scroll_px,
                        vs.glow_rgb, alpha, reach >= 0.90,
                    );
                }

                _ => {}
            }
        }

        // Directional Pre-Baked Multi-Frame Muzzle Flash Sprites (rotated dead-along barrel aim!)
        let flash_bank = weapon_fx::flash_bank();
        for fi in 0..self.muzzle_flashes.len() {
            let fl = self.muzzle_flashes[fi];
            if self.fog_of_war && self.world_fog_vis(fl.wx as i32, fl.wy as i32) < 2 {
                continue;
            }
            let max_a = fl.max_age.max(1);
            let frame = (((fl.age * 4) / max_a).clamp(0, 3)) as usize;
            let frac = (fl.age as f32) / (max_a as f32);
            let alpha_mul = if frac < 0.72 { 1.0 } else { ((1.0 - frac) / 0.28).clamp(0.0, 1.0) };
            let (sx, sy) = self.world3_to_fb_subpx(fl.wx, fl.wy, fl.wz);
            let (sx2, sy2) = self.world3_to_fb_subpx(fl.wx + fl.dir_x * 16.0, fl.wy + fl.dir_y * 16.0, fl.wz);
            let sp = &flash_bank.flashes[fl.kind as usize][(fl.variant as usize) % 3][frame];
            let screen_scale = fl.scale * zoom * 0.46;
            // Subtle luminous ambient flash halo around the firing barrel on peak frames 0..1!
            if frame <= 1 {
                let halo_r = (6.5 + fl.scale * 7.5) * zoom * 0.46;
                let halo_a = if frame == 0 { 0.34 } else { 0.16 };
                weapon_fx::draw_glow_orb(
                    &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                    sx, sy, halo_r, 0xffffff, fl.tint_rgb, halo_a * alpha_mul,
                );
            }
            // Segmented beam archetypes (`RailgunPlasma`, `Flamer`, `BioSonic`) render their own
            // dedicated animated Start Cap seamlessly attached to the beam — avoid double-stacking!
            if !matches!(fl.kind, WeaponVfxKind::RailgunPlasma | WeaponVfxKind::Flamer | WeaponVfxKind::BioSonic) {
                weapon_fx::blit_directional_flash(
                    &mut self.fb, fw, fh, lay.map_y0, lay.map_y1,
                    sp, sx, sy, sx2 - sx, sy2 - sy, screen_scale, fl.tint_rgb, alpha_mul,
                );
            }
        }

        for bi in 0..self.beams.len() {
            let b = &self.beams[bi];
            if self.fog_of_war && self.world_fog_vis(b.wx0, b.wy0) < 2 && self.world_fog_vis(b.wx1, b.wy1) < 2 { continue; }
            let (x0, y0) = self.world3_to_fb(b.wx0, b.wy0, b.wz0);
            let (x1, y1) = self.world3_to_fb(b.wx1, b.wy1, b.wz1);
            let a = ((b.life as u32) * 240) / (b.max_life.max(1) as u32);
            self.draw_line_clipped(x0, y0, x1, y1, b.col, a, true);
        }
        for pi in 0..self.particles.len() {
            let p = &self.particles[pi];
            if self.fog_of_war && self.world_fog_vis(p.wx as i32, p.wy as i32) < 2 { continue; }
            let a = ((p.life as u32) * 225) / (p.max_life.max(1) as u32);
            if p.ring {
                let rr = (p.r * (1.25 - (p.life as f32 / p.max_life.max(1) as f32) * 0.85)) as i32;
                self.draw_iso_world_circle_outline(p.wx as i32, p.wy as i32, p.wz as i32, rr, p.col, a, false);
            } else {
                let (px, py) = self.world3_to_fb(p.wx as i32, p.wy as i32, p.wz as i32);
                let sz = ((p.r * zoom) as i32).max(2);
                self.fill_rect_alpha(px - sz / 2, py - sz / 2, sz, sz, p.col, a);
            }
        }

        // 11. Blade Runner Acid-Rain Atmospheric Streak Pass (crisp, fast, never obscures HUD/plates!)
        if self.rain_fx && !strategic_pips {
            self.draw_acid_rain_pass(tick);
        }

        if self.clean_viewport_only {
            self.last_render_ms = t_render_start.elapsed().as_secs_f32() * 1000.0;
            return;
        }

        // 12. Crisp Tactical Unit Plates (WARNO NATO pips when zoomed out < 0.45x!)
        // Pre-index lowest squad control group per friendly unit for tiny [1] nameplate badges!
        let mut unit_group_tag = [-1i8; MAX_UNITS];
        for (slot, grp) in self.control_groups.iter().enumerate() {
            for &u in grp {
                if u < MAX_UNITS && unit_group_tag[u] < 0 {
                    unit_group_tag[u] = slot as i8;
                }
            }
        }
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_state[i] == STATE_EMBARKED { continue; }
            let team = s.u_team[i];
            if self.fog_of_war && team == 1 && (s.u_spotted[i] & 1) == 0 { continue; }
            let is_sel = selected.contains(&i);
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let (wx_f, wy_f) = self.unit_interp_world(s, i);
            let wx = wx_f.round() as i32;
            let wy = wy_f.round() as i32;
            let ez = world_elev_z(s, wx, wy);

            if strategic_pips && !is_sel {
                let (ux, uy) = self.world3_to_fb_f32(wx_f, wy_f, (ez + 12) as f32);
                if ux >= 2 && ux < fw as i32 - 2 && uy >= lay.map_y0 + 2 && uy < lay.map_y1 - 2 {
                    let col = if def.is_command { 0xfacc15 } else if team == 0 { 0x38bdf8 } else { 0xf87171 };
                    let sz = if def.front_armor > 0 || def.is_command { 4 } else { 3 };
                    self.fill_rect(ux - sz / 2, uy - sz / 2, sz, sz, col);
                }
                continue;
            }

            let in_woods_friendly = team == 0 && s.u_state[i] != STATE_GARRISONED && {
                let utx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
                let uty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
                s.tile_type[uty * MAP_W + utx] == TERRAIN_DENSE_COVER
            };
            if dense && !is_sel && !in_woods_friendly && s.u_hp[i] == s.u_max_hp[i] && s.u_stress[i] <= 250 { continue; }
            let g_st = Simulation::unit_garrison_stories(s, i);
            let lift = if s.u_state[i] == STATE_JUMPING {
                let tot = s.u_action_total[i].max(1) as f32;
                let tn = 1.0 - (s.u_action_timer[i] as f32 / tot);
                ((tn * std::f32::consts::PI).sin() * 52.0) as i32
            } else if def.is_air {
                32
            } else if g_st > 0 {
                BLDG_ROOF_Z_PX[g_st] - 2
            } else {
                0
            };
            let head_h = if def.id == UTYPE_WALKER { 44 } else if def.front_armor > 0 { 26 } else { 14 };
            let (mut ux, mut uy) = self.world3_to_fb_f32(wx_f, wy_f, (ez + lift + head_h) as f32);
            // Fan garrisoned squad plates neatly side-by-side cleanly ABOVE the `[■■■ 3F+45%]` building badge!
            if g_st > 0 && s.u_garrison_bldg[i] >= 0 {
                let gb = s.u_garrison_bldg[i] as usize;
                let (bcx, bcy) = s.building_center_px(gb);
                let roof_z = elev_z_px(s.building_base_elev(gb)) + BLDG_ROOF_Z_PX[g_st.min(3)] + 10;
                let (bsx, bsy) = self.world3_to_fb(bcx, bcy, roof_z);
                let occ = (s.b_occ_cnt[gb] as i32).max(1);
                let slot = (s.u_garrison_slot[i] as i32).min(occ - 1);
                ux = bsx + (slot * 2 - (occ - 1)) * 18;
                uy = bsy - 19;
            }
            if ux < -24 || ux > fw as i32 + 24 || uy < lay.map_y0 + 8 || uy > lay.map_y1 - 4 { continue; }

            let bw = 20;
            let bx = ux - (bw >> 1);
            let by = uy;
            self.fill_rect(bx - 1, by - 1, bw + 2, 6, 0x070a0f);
            let hp_w = (((s.u_hp[i] as i32) * bw) / s.u_max_hp[i].max(1) as i32).clamp(1, bw);
            self.fill_rect(bx, by, hp_w, 2, if team == 0 { 0x38bdf8 } else { 0xf87171 });

            let st = s.u_stress[i] as i32;
            let st_col = if st < 250 { 0x22c55e } else if st < 500 { 0xeab308 } else if st < 750 { 0xf97316 } else { 0xef4444 };
            self.fill_rect(bx, by + 3, bw, 1, 0x1e293b);
            self.fill_rect(bx, by + 3, ((1000 - st) * bw) / 1000, 1, st_col);

            // Transport Passenger Pips ([■□] cyan squares for u_passenger_cnt / def.transport_cap) on IFV & APC!
            if def.transport_cap > 0 {
                let cap = def.transport_cap as i32;
                let cnt = s.u_passenger_cnt[i] as i32;
                let tot_w = cap * 6 - 1;
                let px0 = ux - tot_w / 2;
                let py = by + 6;
                self.fill_rect(px0 - 1, py - 1, tot_w + 2, 7, 0x070a0f);
                for p in 0..cap {
                    let px = px0 + p * 6;
                    if p < cnt {
                        self.fill_rect(px, py, 5, 5, 0x22d3ee);
                    } else {
                        self.stroke_rect(px, py, 5, 5, 0x475569);
                    }
                }
            }

            if !dense || is_sel {
                let col = if s.u_state[i] == STATE_ROUTED { 0xef4444 } else { def.accent_rgb };
                let tag = if s.u_state[i] == STATE_GARRISONED {
                    format!("[{}]", def.code)
                } else if (s.u_order_flags[i] & FLAG_HIGH_GROUND) != 0 {
                    format!("^{}", def.code)
                } else {
                    def.code.to_string()
                };
                draw_text_centered(&mut self.fb, fw, fh, ux, by - 9, &tag, col, 1);

                // Tiny crisp [1] Squad Control Group badge beside grouped friendly unit plates!
                if team == 0 && unit_group_tag[i] >= 0 {
                    let gslot = unit_group_tag[i];
                    let gdigit = if gslot == 9 { "0" } else { ["1", "2", "3", "4", "5", "6", "7", "8", "9"][gslot as usize] };
                    let gx = bx - 11;
                    let gy = by - 3;
                    self.fill_rect(gx, gy, 9, 9, 0x081322);
                    self.stroke_rect(gx, gy, 9, 9, if is_sel { 0xfacc15 } else { 0x22d3ee });
                    draw_text(&mut self.fb, fw, fh, gx + 2, gy + 1, gdigit, if is_sel { 0xfacc15 } else { 0x67e8f9 }, 1);
                }

                if (s.u_order_flags[i] & FLAG_LEADER_AURA) != 0 { self.fill_rect(bx + bw + 2, by, 2, 2, 0xfacc15); }
                if (s.u_order_flags[i] & FLAG_JAMMED) != 0 { self.fill_rect(bx - 4, by, 2, 2, 0xf472b6); }

                // Stealth Mode (`[H]`) overhead indicator on friendly units (hidden / hold-fire / 0 AoC!)
                if s.u_stealth_mode[i] != 0 && (team == 0 || is_sel) {
                    let slbl = "STL";
                    let sw = (slbl.len() as i32) * 6 + 4;
                    let sx_p = ux - sw / 2;
                    let sy_p = by - 20;
                    if sy_p >= lay.map_y0 + 2 {
                        self.fill_rect_alpha(sx_p, sy_p, sw, 9, 0x160d2e, 215);
                        self.stroke_rect(sx_p, sy_p, sw, 9, 0xa78bfa);
                        draw_text_centered(&mut self.fb, fw, fh, ux, sy_p + 1, slbl, 0xc4b5fd, 1);
                    }
                }

                // Radar AA active/muted overhead badge ([R] SEAD counterplay!)
                if (def.traits & TRAIT_RADAR_AA) != 0 && (team == 0 || is_sel) {
                    let rdr_off = s.u_radar_off[i] != 0 || (s.u_order_flags[i] & FLAG_RADAR_OFF) != 0;
                    let rlbl = if rdr_off { "RDR:OFF" } else { "RDR:ON" };
                    let rcol = if rdr_off { 0x94a3b8 } else { 0x22d3ee };
                    let rw = (rlbl.len() as i32) * 6 + 4;
                    let rx_p = ux - rw / 2;
                    let ry_p = by - 21;
                    if ry_p >= lay.map_y0 + 2 {
                        self.fill_rect_alpha(rx_p, ry_p, rw, 9, 0x070b12, 210);
                        self.stroke_rect(rx_p, ry_p, rw, 9, rcol);
                        draw_text_centered(&mut self.fb, fw, fh, ux, ry_p + 1, rlbl, rcol, 1);
                    }
                }
            }
        }

        // Pre-index spotted enemy garrisons & friendly sector presence in ONE single O(MAX_UNITS) pass
        // (eliminates O(N*M) nested 480x512 building and 5x512 sector loops every frame!)
        let mut bldg_enemy_spotted = [false; MAX_BUILDINGS];
        let mut sec_blue_cv = [false; NUM_SECTORS];
        let mut sec_blue_non_cv = [false; NUM_SECTORS];
        for u in 0..MAX_UNITS {
            if s.u_active[u] == 0 || s.u_state[u] == STATE_EMBARKED { continue; }
            if s.u_team[u] == 1 {
                let gb = s.u_garrison_bldg[u];
                if gb >= 0 && (gb as usize) < MAX_BUILDINGS && (s.u_spotted[u] & 1) != 0 {
                    bldg_enemy_spotted[gb as usize] = true;
                }
            } else if s.u_state[u] != STATE_ROUTED {
                let z = s.zone_at_world(s.u_x[u] >> FP_SHIFT, s.u_y[u] >> FP_SHIFT);
                if z >= 0 && (z as usize) < NUM_SECTORS {
                    if UNIT_DEFS[s.u_type[u] as usize].is_command {
                        sec_blue_cv[z as usize] = true;
                    } else {
                        sec_blue_non_cv[z as usize] = true;
                    }
                }
            }
        }

        // 12b. Building Garrison Capacity Pips, Height Range Bonus & Structural HP Badges
        if !strategic_pips {
            let nb = (s.bldg_count as usize).min(MAX_BUILDINGS);
            for b in 0..nb {
                if s.b_active[b] == 0 { continue; }
                let occ = s.b_occ_cnt[b];
                let damaged = s.b_hp[b] < s.b_max_hp[b];
                let is_hov = hovered_bldg == b as i16;
                if occ == 0 && !damaged && !is_hov { continue; }
                let (bcx, bcy) = s.building_center_px(b);
                let b_fog = self.world_fog_vis(bcx, bcy);
                // Hide enemy/neutral building badges completely inside Fog of War shroud/memory!
                if self.fog_of_war && s.b_team[b] != 0 && b_fog < 2 { continue; }
                let show_occ = if self.fog_of_war && s.b_team[b] == 1 {
                    bldg_enemy_spotted[b]
                } else {
                    true
                };
                if !show_occ && !damaged && !is_hov { continue; }
                let st_tier = s.b_stories[b].min(3) as usize;
                let roof_z = elev_z_px(s.building_base_elev(b)) + BLDG_ROOF_Z_PX[st_tier] + 10;
                let (sx, sy) = self.world3_to_fb(bcx, bcy, roof_z);
                if sx < -40 || sx > fw as i32 + 40 || sy < lay.map_y0 + 14 || sy > lay.map_y1 - 8 { continue; }

                let cap = s.b_cap[b] as i32;
                let occ_vis = if show_occ { occ as i32 } else { 0 };
                let pip_col = if s.b_team[b] == 0 { 0x22d3ee } else if s.b_team[b] == 1 { 0xf87171 } else { 0x94a3b8 };
                let rng_pct = BLDG_RANGE_PCT[st_tier] - 100;
                let tag = format!("{}F+{}%", st_tier, rng_pct);

                let pips_w = cap * 7 + 2;
                let tag_w = (tag.len() as i32) * 6 + 4;
                let box_w = (pips_w + tag_w + 6).max(46);
                let bx = sx - box_w / 2;
                let by = sy - 10;

                self.fill_rect_alpha(bx, by, box_w, 15, 0x070b12, 220);
                self.stroke_rect(bx, by, box_w, 15, if is_hov { 0xfacc15 } else if occ_vis > 0 { pip_col } else { 0x334155 });

                // Garrison slot pips (2 or 3 crisp squares!)
                for p in 0..cap {
                    let px = bx + 3 + p * 7;
                    let py = by + 3;
                    if p < occ_vis {
                        self.fill_rect(px, py, 5, 5, pip_col);
                    } else {
                        self.stroke_rect(px, py, 5, 5, 0x475569);
                    }
                }
                let tag_col = if st_tier >= 3 { 0xfacc15 } else if st_tier == 2 { 0x67e8f9 } else { 0x94a3b8 };
                draw_text(&mut self.fb, fw, fh, bx + pips_w + 4, by + 2, &tag, tag_col, 1);

                // Building Structural HP Bar along bottom edge of badge
                let bar_w = box_w - 4;
                let hp_w = (((s.b_hp[b].max(0) as i32) * bar_w) / s.b_max_hp[b].max(1) as i32).clamp(1, bar_w);
                let hp_col = if s.b_hp[b] * 100 > s.b_max_hp[b] * 60 { 0x4ade80 } else if s.b_hp[b] * 100 > s.b_max_hp[b] * 25 { 0xfacc15 } else { 0xef4444 };
                self.fill_rect(bx + 2, by + 11, bar_w, 2, 0x1e293b);
                self.fill_rect(bx + 2, by + 11, hp_w, 2, hp_col);
            }
        }

        // 13. Top-Layer Terrain-Shaped Strategic Control Area Nameplates & Floating Callouts (strictly FOW-gated!)
        for (k, sec) in spec.sectors.iter().enumerate() {
            let wx = sec.x_tiles * TILE_PX + 8;
            let wy = sec.y_tiles * TILE_PX + 8;
            let ez = world_elev_z(s, wx, wy);
            let sec_fog = self.world_fog_vis(wx, wy);
            let sec_live = !self.fog_of_war || s.sec_owner[k] == 0 || sec_fog >= 2;
            let contested = sec_live && s.sec_contested[k] != 0;
            let stroke = if self.fog_of_war && sec_fog == 0 && s.sec_owner[k] != 0 {
                0x475569 // Muted strategic map label in unexplored shroud (no enemy ownership leak!)
            } else if contested {
                0xe2e8f0
            } else {
                match s.sec_owner[k] {
                    0 => 0x22d3ee,
                    1 => 0xf87171,
                    _ => 0xcbd5e1,
                }
            };
            let (sx, sy) = self.world3_to_fb(wx, wy, ez);
            let lift_px = (((sec.radius_tiles as f32) * 0.48) * (TILE_PX as f32) * zoom).clamp(24.0, 120.0).round() as i32;
            let ly = sy - lift_px;
            if ly >= lay.map_y0 + 6 && ly < lay.map_y1 - 24 && sx >= -110 && sx <= fw as i32 + 110 {
                let lbl = if contested {
                    format!("{} +{} [CONTESTED!]", sec.name, sec.vp_weight)
                } else {
                    format!("{} +{}", sec.name, sec.vp_weight)
                };
                let pw = (lbl.len() as i32) * 6 + 10;
                let pill_a = if self.fog_of_war && sec_fog == 0 && s.sec_owner[k] != 0 { 110 } else { 205 };
                self.fill_rect_alpha(sx - pw / 2, ly - 2, pw, 11, 0x080c14, pill_a);
                draw_text_centered(&mut self.fb, fw, fh, sx, ly, &lbl, stroke, 1);

                // Compact terrain archetype tag below title when zoomed closely or uncontested
                let mut cur_y = ly + 10;
                if zoom >= 0.62 {
                    let t_lbl = if sec_live && s.sec_encircled[k] >= 0 {
                        format!("{} | ENCIRCLED!", sec.terrain_tag)
                    } else {
                        sec.terrain_tag.to_string()
                    };
                    let tcol = if sec_live && s.sec_encircled[k] >= 0 { 0xfacc15 } else { 0x94a3b8 };
                    let tw = (t_lbl.len() as i32) * 6 + 6;
                    self.fill_rect_alpha(sx - tw / 2, cur_y - 1, tw, 9, 0x070a10, 165);
                    draw_text_centered(&mut self.fb, fw, fh, sx, cur_y, &t_lbl, tcol, 1);
                    cur_y += 10;
                }

                let cap = s.sec_cap[k];
                let fb_pwr = s.sec_force_blue[k];
                let fr_pwr = s.sec_force_red[k];
                let show_bar = sec_live && (contested || (cap != 0 && cap.abs() < 100) || (fb_pwr > 0 && fr_pwr > 0));
                if show_bar {
                    let bar_w = 64;
                    let bx = sx - bar_w / 2;
                    let by = cur_y;
                    self.fill_rect(bx, by, bar_w, 5, 0x090d14);
                    self.stroke_rect(bx, by, bar_w, 5, if contested { 0xf97316 } else { 0x334155 });
                    if fb_pwr > 0 && fr_pwr > 0 {
                        // Force-size tug-of-war bar (Blue left vs Red right)!
                        let tot = (fb_pwr + fr_pwr).max(1);
                        let bw = ((fb_pwr * (bar_w - 2)) / tot).clamp(2, bar_w - 4);
                        self.fill_rect(bx + 1, by + 1, bw, 3, 0x22d3ee);
                        self.fill_rect(bx + 1 + bw, by + 1, (bar_w - 2 - bw).max(1), 3, 0xf87171);
                    } else if cap > 0 {
                        let fw_bar = ((cap * (bar_w - 2)) / 100).max(2);
                        self.fill_rect(bx + 1, by + 1, fw_bar, 3, 0x22d3ee);
                    } else if cap < 0 {
                        let fw_bar = (((-cap) * (bar_w - 2)) / 100).max(2);
                        self.fill_rect(bx + bar_w - 1 - fw_bar, by + 1, fw_bar, 3, 0xf87171);
                    }
                    cur_y += 7;
                }
                if sec_live {
                    let mut status_txt: Option<(String, u32)> = None;
                    if contested {
                        if sec_blue_cv[k] && fb_pwr >= fr_pwr {
                            status_txt = Some(("HUNT ENEMY CV!".to_string(), 0xf87171));
                        } else if fb_pwr > 0 || fr_pwr > 0 {
                            status_txt = Some((format!("B:{} VS R:{}", fb_pwr, fr_pwr), 0xe2e8f0));
                        } else {
                            status_txt = Some(("CONTESTED".to_string(), 0xe2e8f0));
                        }
                    } else if cap != 0 && cap.abs() < 100 {
                        if s.sec_owner[k] != -1 {
                            let ncol = if s.sec_owner[k] == 1 { 0x22d3ee } else { 0xf87171 };
                            status_txt = Some(("NEUTRALIZING".to_string(), ncol));
                        } else {
                            let ccol = if cap > 0 { 0x22d3ee } else { 0xf87171 };
                            status_txt = Some((format!("CAPTURING {}%", cap.abs()), ccol));
                        }
                    } else if s.sec_owner[k] != 0 && sec_blue_non_cv[k] && !sec_blue_cv[k] {
                        status_txt = Some(("NEED [CMD] CV".to_string(), 0x67e8f9));
                    }
                    if let Some((stxt, scol)) = status_txt
                        && cur_y < lay.map_y1 - 10
                    {
                        let spw = (stxt.len() as i32) * 6 + 8;
                        self.fill_rect_alpha(sx - spw / 2, cur_y - 1, spw, 10, 0x070a10, 215);
                        draw_text_centered(&mut self.fb, fw, fh, sx, cur_y, &stxt, scol, 1);
                    }
                }
            }
        }
        for fi in 0..self.floats.len() {
            let f = &self.floats[fi];
            // Never leak floating combat / garrison / evac text through Fog of War!
            if self.fog_of_war && self.world_fog_vis(f.wx, f.wy) < 2 { continue; }
            let (fx, fy) = self.world3_to_fb(f.wx, f.wy, f.wz as i32);
            if fy >= lay.map_y0 + 8 && fy < lay.map_y1 - 8 {
                draw_text_centered(&mut self.fb, fw, fh, fx, fy, f.text, f.col, 1);
            }
        }

        // 14. Interactive RMB-Drag Formation Preview, Targeting Reticle, Smart Hover Cues & Marquee Box
        if !modal_open {
            self.draw_rmb_formation_preview(s, selected);
        }
        if self.ability_mode != AbilityMode::None && !modal_open {
            // Draw live world-space special ability max-range rings around matching selected units!
            if let Some(act_id) = self.ability_mode.armed_action() {
                let ad = action_def(act_id);
                if ad.uses_special_range {
                    for &u in selected.iter().take(6) {
                        if u < MAX_UNITS && s.u_active[u] != 0 && s.u_team[u] == 0 {
                            let def = &UNIT_DEFS[s.u_type[u] as usize];
                            if let Some(spec) = unit_action_spec(def, act_id)
                                && spec.range_px > 0
                            {
                                let ux = s.u_x[u] >> FP_SHIFT;
                                let uy = s.u_y[u] >> FP_SHIFT;
                                let uz = world_elev_z(s, ux, uy);
                                self.draw_iso_world_circle_outline(ux, uy, uz, spec.range_px, ad.fg_rgb, 150, true);
                            }
                        }
                    }
                }
            }
            let ez = world_elev_z(s, self.mouse_world_x, self.mouse_world_y);
            let (col, lbl, r_w): (u32, String, i32) = match self.ability_mode {
                AbilityMode::Action(act_id) => {
                    let ad = action_def(act_id);
                    match ad.targeting {
                        TargetMode::SoilPoint { reticle_radius } => {
                            let tx = (self.mouse_world_x / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
                            let ty = (self.mouse_world_y / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
                            let tt = s.tile_type[ty * MAP_W + tx];
                            if matches!(tt, TERRAIN_OPEN | TERRAIN_LIGHT_COVER | TERRAIN_HYDRO_FARM) {
                                (ad.fg_rgb, ad.cursor_label.to_string(), reticle_radius)
                            } else {
                                (0xef4444, "BLOCKED BY PAVING / WATER".to_string(), reticle_radius)
                            }
                        }
                        TargetMode::BldgOrPoint { reticle_radius } => {
                            if hovered_bldg >= 0 && s.b_team[hovered_bldg as usize] != 1 {
                                self.draw_building_footprint(s, hovered_bldg as usize, 0x34d399, 245);
                                (0x4ade80, "UNLOAD -> GARRISON BLDG".to_string(), reticle_radius)
                            } else {
                                (ad.fg_rgb, ad.cursor_label.to_string(), reticle_radius)
                            }
                        }
                        TargetMode::GroundPoint { reticle_radius, .. }
                        | TargetMode::FriendlyTransport { reticle_radius } => {
                            (ad.fg_rgb, ad.cursor_label.to_string(), reticle_radius)
                        }
                        TargetMode::Instant | TargetMode::Toggle => {
                            (ad.fg_rgb, ad.cursor_label.to_string(), 14)
                        }
                    }
                }
                AbilityMode::Spawn(ut) => {
                    let def = &UNIT_DEFS[(ut as usize).min(NUM_UNIT_TYPES - 1)];
                    (0xfacc15, format!("DEPLOY {}", def.code), 16)
                }
                AbilityMode::SpawnCard(slot) => {
                    let si = (slot as usize).min(MAX_DECK_CARDS - 1);
                    let ut = s.deck_unit[0][si];
                    let trn = s.deck_trn[0][si];
                    let def = &UNIT_DEFS[(ut as usize).min(NUM_UNIT_TYPES - 1)];
                    let fac_col = FACTION_META[(def.faction as usize) % FACTION_META.len()].primary_rgb;
                    let lbl = if let Some((ttag, _)) = transport_micro_tag(trn) {
                        format!("DEPLOY {}{} ({})", def.code, ttag, s.deck_rem[0][si])
                    } else {
                        format!("DEPLOY {} ({})", def.code, s.deck_rem[0][si])
                    };
                    (fac_col, lbl, 18)
                }
                AbilityMode::SpawnPlatoon(plt) => {
                    let key = platoon_key_label(plt);
                    let f = formation_label(s.platoon_form[0][(plt as usize).min(MAX_PLATOONS - 1)]);
                    (0x4ade80, format!("DEPLOY PLATOON [{}] WAVE ({}) [LMB]", key, f), 42)
                }
                AbilityMode::None => (0xffffff, String::new(), 0),
            };
            self.draw_iso_world_circle_outline(self.mouse_world_x, self.mouse_world_y, ez, r_w, col, 235, false);
            let (mx, my) = self.world3_to_fb(self.mouse_world_x, self.mouse_world_y, ez);
            if my >= lay.map_y0 + 18 && my < lay.map_y1 - 6 {
                let pw = (lbl.len() as i32) * 6 + 10;
                self.fill_rect_alpha(mx - pw / 2, my - 21, pw, 12, 0x070a10, 220);
                self.stroke_rect(mx - pw / 2, my - 21, pw, 12, col);
                draw_text_centered(&mut self.fb, fw, fh, mx, my - 18, &lbl, col, 1);
            }
        } else if !selected.is_empty() && !modal_open && self.rmb_drag_preview.is_none() {
            // Smart hover cue for RMB-boarding friendly IFV/APC when infantry are selected!
            let has_inf_sel = selected.iter().any(|&u| s.u_active[u] != 0 && UNIT_DEFS[s.u_type[u] as usize].move_class == MOVE_INFANTRY);
            let mut showed_trans_cue = false;
            if has_inf_sel && self.mouse_fb_y >= lay.map_y0 && self.mouse_fb_y < lay.map_y1 {
                let mut best_t = -1i32;
                let mut best_d = ((24.0 * zoom).max(16.0) as i32).pow(2);
                for i in 0..MAX_UNITS {
                    if s.u_active[i] == 0 || s.u_team[i] != 0 || s.u_state[i] == STATE_EMBARKED { continue; }
                    let td = &UNIT_DEFS[s.u_type[i] as usize];
                    if td.transport_cap == 0 || s.u_passenger_cnt[i] >= td.transport_cap { continue; }
                    let uwx = s.u_x[i] >> FP_SHIFT;
                    let uwy = s.u_y[i] >> FP_SHIFT;
                    let (ux, uy) = self.world3_to_fb(uwx, uwy, world_elev_z(s, uwx, uwy) + 10);
                    let dx = ux - self.mouse_fb_x;
                    let dy = uy - self.mouse_fb_y;
                    let d = dx * dx + dy * dy;
                    if d < best_d {
                        best_d = d;
                        best_t = i as i32;
                    }
                }
                if best_t >= 0 {
                    let ti = best_t as usize;
                    let td = &UNIT_DEFS[s.u_type[ti] as usize];
                    let uwx = s.u_x[ti] >> FP_SHIFT;
                    let uwy = s.u_y[ti] >> FP_SHIFT;
                    let (mx, my) = self.world3_to_fb(uwx, uwy, world_elev_z(s, uwx, uwy) + 38);
                    let lbl = format!("RMB: BOARD {} ({}/{})", td.code, s.u_passenger_cnt[ti], td.transport_cap);
                    let pw = (lbl.len() as i32) * 6 + 10;
                    if my >= lay.map_y0 + 10 && my < lay.map_y1 - 8 {
                        self.fill_rect_alpha(mx - pw / 2, my - 3, pw, 12, 0x070a10, 225);
                        self.stroke_rect(mx - pw / 2, my - 3, pw, 12, 0x34d399);
                        draw_text_centered(&mut self.fb, fw, fh, mx, my, &lbl, 0x34d399, 1);
                        showed_trans_cue = true;
                    }
                }
            }
            if !showed_trans_cue && hovered_bldg >= 0 {
                let hb = hovered_bldg as usize;
                let (bcx, bcy) = s.building_center_px(hb);
                if !self.fog_of_war || self.world_fog_vis(bcx, bcy) > 0 || s.b_team[hb] == 0 {
                    let has_inf = selected.iter().any(|&u| s.u_active[u] != 0 && UNIT_DEFS[s.u_type[u] as usize].can_garrison);
                    let st_tier = s.b_stories[hb].min(3) as usize;
                    let rz = elev_z_px(s.building_base_elev(hb)) + BLDG_ROOF_Z_PX[st_tier] + 34;
                    let (mx, my) = self.world3_to_fb(bcx, bcy, rz);
                    let enemy_spotted = s.b_team[hb] == 1 && (!self.fog_of_war || (0..MAX_UNITS).any(|u| s.u_active[u] != 0 && s.u_garrison_bldg[u] == hb as i16 && (s.u_spotted[u] & 1) != 0));
                    let known_occ = if s.b_team[hb] == 0 || !self.fog_of_war || enemy_spotted { s.b_occ_cnt[hb] } else { 0 };
                    let (lbl, col) = if enemy_spotted || !has_inf {
                        if self.fog_of_war && self.world_fog_vis(bcx, bcy) < 2 && s.b_team[hb] != 0 {
                            ("RMB: TARGET STRUCTURE".to_string(), 0xf87171)
                        } else {
                            (format!("RMB: DEMOLISH [HP {}/{}]", s.b_hp[hb], s.b_max_hp[hb]), 0xf87171)
                        }
                    } else if known_occ >= s.b_cap[hb] {
                        (format!("FULL {}/{} -> RMB GUARD PERIM", known_occ, s.b_cap[hb]), 0xfacc15)
                    } else {
                        (format!("RMB: GARRISON {}/{} (+{}% RNG)", known_occ, s.b_cap[hb], BLDG_RANGE_PCT[st_tier] - 100), 0x4ade80)
                    };
                    let pw = (lbl.len() as i32) * 6 + 10;
                    if my >= lay.map_y0 + 10 && my < lay.map_y1 - 8 {
                        self.fill_rect_alpha(mx - pw / 2, my - 3, pw, 12, 0x070a10, 225);
                        self.stroke_rect(mx - pw / 2, my - 3, pw, 12, col);
                        draw_text_centered(&mut self.fb, fw, fh, mx, my, &lbl, col, 1);
                    }
                }
            } else if !showed_trans_cue && self.reverse_move_mode && self.mouse_fb_y >= lay.map_y0 + 18 && self.mouse_fb_y < lay.map_y1 - 8 {
                let lbl = "REVERSE MOVE [Z]";
                let pw = (lbl.len() as i32) * 6 + 10;
                let mx = self.mouse_fb_x;
                let my = self.mouse_fb_y - 16;
                self.fill_rect_alpha(mx - pw / 2, my - 2, pw, 12, 0x070a10, 220);
                self.stroke_rect(mx - pw / 2, my - 2, pw, 12, 0xfacc15);
                draw_text_centered(&mut self.fb, fw, fh, mx, my, lbl, 0xfacc15, 1);
            }
        }
        if let Some((x0, y0, x1, y1)) = self.drag_box_fb {
            let (ax, bx) = (x0.min(x1), x0.max(x1));
            let (ay, by) = (y0.min(y1).max(lay.map_y0), y0.max(y1).min(lay.map_y1));
            self.fill_rect_alpha(ax, ay, bx - ax, by - ay, 0x22d3ee, 38);
            self.stroke_rect(ax, ay, bx - ax, by - ay, 0x22d3ee);
        }

        // 15. Deploy Banner / Control Group Pills / Objectives / Toast
        if s.phase == PHASE_DEPLOY && !modal_open {
            let b = lay.btn_launch_battle;
            let hov = b.contains(self.mouse_fb_x, self.mouse_fb_y);
            let ai_vs_ai = s.blue_ai == 1;
            let blue_done = (s.deploy_ai_done & 1) != 0;
            let red_done = (s.deploy_ai_done & 2) != 0;
            let border_col = if ai_vs_ai && !(blue_done && red_done) { 0xfacc15 } else { 0x4ade80 };
            self.fill_rect_alpha(b.x, b.y, b.w, b.h, if hov { 0x103b2a } else { 0x091d17 }, 240);
            self.stroke_rect(b.x, b.y, b.w, b.h, border_col);
            let title = if ai_vs_ai {
                if blue_done && red_done {
                    "ARMIES DEPLOYED! // LAUNCHING BATTLE [SPACE: NOW]".to_string()
                } else {
                    let b_st = if blue_done { "RDY".to_string() } else { format!("{}P", s.deploy_ai_steps[0]) };
                    let r_st = if red_done { "RDY".to_string() } else { format!("{}P", s.deploy_ai_steps[1]) };
                    format!("AI DEPLOYING (B:{} | R:{}) // [START NOW (SPACE)]", b_st, r_st)
                }
            } else if s.deploy_pace_ticks > 0 && !red_done {
                format!("DEPLOY PHASE (OPFOR: {}P) // [LAUNCH (SPACE)]", s.deploy_ai_steps[1])
            } else {
                "DEPLOY PHASE (OPFOR READY) // [LAUNCH BATTLE (SPACE)]".to_string()
            };
            let max_bt = ((b.w - 14) / 6).max(20) as usize;
            draw_text_centered(&mut self.fb, fw, fh, b.x + b.w / 2, b.y + 5, clip_str(&title, max_bt), border_col, 1);
            let hint = if ai_vs_ai {
                "WATCHING BOTH AIs DEPLOY LIVE | AUTO-LAUNCH WHEN READY"
            } else if b.w >= 340 {
                "RMB-DRAG:PLACE FORM | SHIFT+RMB:QUEUE | Y:DROP-AT | K:KEYS"
            } else {
                "RMB-DRAG:FORM | SHIFT+RMB:QUEUE | SPACE:GO"
            };
            draw_text_centered(&mut self.fb, fw, fh, b.x + b.w / 2, b.y + 17, clip_str(hint, max_bt), 0xcbd5e1, 1);
        } else if self.toast_timer > 0 && !self.toast_text.is_empty() && !modal_open {
            let tw = (self.toast_text.len() as i32) * 6 + 20;
            let tx = (fw as i32 - tw) / 2;
            self.fill_rect_alpha(tx, lay.map_y0 + 8, tw, 20, 0x090d16, 235);
            self.stroke_rect(tx, lay.map_y0 + 8, tw, 20, 0x22d3ee);
            draw_text_centered(&mut self.fb, fw, fh, (fw / 2) as i32, lay.map_y0 + 14, &self.toast_text, 0x22d3ee, 1);
        }

        // Unified Floating WARNO x Obsidian Glass In-Game Tactical HUD!
        draw_unified_hud(self, session, selected, paused, speed, &audio_hud, self.user_settings.compact_hud);

        // In-Game Frosted Pause / Options / Field Manual / EndGame Overlays
        if self.menu.screen != MenuScreen::InGame {
            let ctx = MenuRenderCtx {
                mouse_x: self.mouse_fb_x,
                mouse_y: self.mouse_fb_y,
                selected_map_id: self.selected_map_id,
                selected_ai_diff: self.selected_ai_diff,
                launch_ai_vs_ai: self.launch_ai_vs_ai,
                armory: &self.armory,
                atlas: &self.atlas,
                display,
                settings: &self.user_settings,
                sim: s,
            };
            draw_active_menu(&mut self.fb, self.fb_w, self.fb_h, &mut self.menu, &ctx);
        }
        let elapsed_ms = (t_render_start.elapsed().as_secs_f64() * 1000.0) as f32;
        self.last_render_ms = if self.last_render_ms <= 0.01 {
            elapsed_ms
        } else {
            self.last_render_ms * 0.8 + elapsed_ms * 0.2
        };
    }

    /// Append visible bisector-clipped AA ribbon segments into `scratch.prepared` for
    /// blazing-fast row-major, zero-sqrt, multi-core parallel horizontal-strip rasterization!
    #[allow(clippy::too_many_arguments)]
    fn prepare_ribbon_segs(
        scratch: &mut RibbonScratch,
        pts: &[(f32, f32)],
        closed: bool,
        seg_colors: &[Option<u32>],
        st: &PreparedRibbonStyle,
        style_idx: u8,
        inner_override: Option<u32>,
        fw_i: i32,
        my0: i32,
        my1: i32,
    ) {
        let n = pts.len();
        let seg_count = if closed { n } else { n.saturating_sub(1) };
        if seg_count == 0 || seg_colors.len() < seg_count || st.max_reach <= 0.05 {
            return;
        }
        scratch.seg_dx.clear();
        scratch.seg_dy.clear();
        scratch.seg_len.clear();
        scratch.seg_tx.clear();
        scratch.seg_ty.clear();
        scratch.seg_arc0.clear();
        scratch.bisectors.clear();
        let mut acc_arc = 0.0f32;
        for i in 0..seg_count {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            let dx = b.0 - a.0;
            let dy = b.1 - a.1;
            let len = (dx * dx + dy * dy).sqrt();
            scratch.seg_dx.push(dx);
            scratch.seg_dy.push(dy);
            scratch.seg_len.push(len);
            if len > 1e-4 {
                let inv = 1.0 / len;
                scratch.seg_tx.push(dx * inv);
                scratch.seg_ty.push(dy * inv);
            } else {
                scratch.seg_tx.push(1.0);
                scratch.seg_ty.push(0.0);
            }
            scratch.seg_arc0.push(acc_arc);
            acc_arc += len;
        }

        for v in 0..n {
            let prev_seg = if v > 0 { Some(v - 1) } else if closed { Some(seg_count - 1) } else { None };
            let next_seg = if v < seg_count { Some(v) } else if closed { Some(0) } else { None };
            let (mx, my) = match (prev_seg, next_seg) {
                (Some(p), Some(nx)) => {
                    let sx = scratch.seg_tx[p] + scratch.seg_tx[nx];
                    let sy = scratch.seg_ty[p] + scratch.seg_ty[nx];
                    let sl = (sx * sx + sy * sy).sqrt();
                    if sl > 1e-3 {
                        (sx / sl, sy / sl)
                    } else {
                        (scratch.seg_tx[nx], scratch.seg_ty[nx])
                    }
                }
                (Some(p), None) => (scratch.seg_tx[p], scratch.seg_ty[p]),
                (None, Some(nx)) => (scratch.seg_tx[nx], scratch.seg_ty[nx]),
                (None, None) => (1.0, 0.0),
            };
            scratch.bisectors.push((mx, my));
        }

        let max_reach = st.max_reach;
        let fw_f = fw_i as f32;
        let my0_f = my0 as f32;
        let my1_f = my1 as f32;
        for i in 0..seg_count {
            let Some(core_col) = seg_colors[i] else { continue; };
            let len = scratch.seg_len[i];
            if len < 0.2 { continue; }
            let (x0, y0) = pts[i];
            let (x1, y1) = pts[(i + 1) % n];
            if x0.max(x1) + max_reach < 0.0
                || x0.min(x1) - max_reach >= fw_f
                || y0.max(y1) + max_reach < my0_f
                || y0.min(y1) - max_reach >= my1_f
            {
                continue;
            }
            let has_prev = if closed {
                seg_colors[(i + seg_count - 1) % seg_count].is_some()
            } else {
                i > 0 && seg_colors[i - 1].is_some()
            };
            let has_next = if closed {
                seg_colors[(i + 1) % seg_count].is_some()
            } else {
                i + 1 < seg_count && seg_colors[i + 1].is_some()
            };
            let (m0x, m0y) = scratch.bisectors[i];
            let (m1x, m1y) = scratch.bisectors[(i + 1) % n];
            let py0 = (y0.min(y1) - max_reach).floor().max(my0_f) as i32;
            let py1 = (y0.max(y1) + max_reach).ceil().min((my1 - 1) as f32) as i32;
            if py0 > py1 { continue; }
            scratch.prepared.push(PreparedRibbonSeg {
                x0,
                y0,
                dx: scratch.seg_dx[i],
                dy: scratch.seg_dy[i],
                len,
                tx: scratch.seg_tx[i],
                ty: scratch.seg_ty[i],
                arc0: scratch.seg_arc0[i],
                m0x,
                m0y,
                m1x,
                m1y,
                has_prev,
                has_next,
                core_col,
                inner_col: inner_override.unwrap_or(core_col),
                style_idx,
                y_min: py0.clamp(-32000, 32000) as i16,
                y_max: py1.clamp(-32000, 32000) as i16,
            });
        }
    }

    /// Ultra-fast Row-Major, Analytically-Clipped, Zero-Sqrt AA Ribbon Segment Rasterizer!
    /// - Contiguous row-major framebuffer access (zero 7.68KB column-stride cache misses!)
    /// - Analytic per-scanline half-plane clipping on perpendicular band & vertex bisectors
    /// - Incremental linear stepping (`sd += -ty`, `s_along += tx`, `b0 += m0x`, `b1 += m1x`)
    /// - ZERO `sqrt` on ~96% of interior segment pixels (`d = |sd|`)!
    #[inline]
    fn raster_ribbon_seg_strip(
        fb: &mut [u32],
        fw: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        seg: &PreparedRibbonSeg,
        st: &PreparedRibbonStyle,
    ) {
        #[inline(always)]
        fn clip_lin(rx_lo: &mut f32, rx_hi: &mut f32, a: f32, b: f32) -> bool {
            if a > 1e-6 {
                let bound = -b / a;
                if bound > *rx_lo { *rx_lo = bound; }
            } else if a < -1e-6 {
                let bound = -b / a;
                if bound < *rx_hi { *rx_hi = bound; }
            } else if b < -0.05 {
                return false;
            }
            *rx_lo <= *rx_hi
        }

        let py0 = (seg.y_min as i32).max(clip_y0);
        let py1 = (seg.y_max as i32).min(clip_y1 - 1);
        if py0 > py1 { return; }

        let fw_i = fw as i32;
        let base_rx_lo = seg.dx.min(0.0) - st.max_reach;
        let base_rx_hi = seg.dx.max(0.0) + st.max_reach;
        let d_sd = -seg.ty;
        let d_s = seg.tx;
        let d_b0 = seg.m0x;
        let d_b1 = seg.m1x;

        for py in py0..=py1 {
            let ry = (py as f32) + 0.5 - seg.y0;
            let mut rx_lo = base_rx_lo;
            let mut rx_hi = base_rx_hi;
            let tx_ry = seg.tx * ry;
            // Perpendicular band: `-neg_reach <= -ty*rx + tx*ry <= pos_reach`
            if !clip_lin(&mut rx_lo, &mut rx_hi, -seg.ty, tx_ry + st.neg_reach) { continue; }
            if !clip_lin(&mut rx_lo, &mut rx_hi, seg.ty, st.pos_reach - tx_ry) { continue; }
            if seg.has_prev && !clip_lin(&mut rx_lo, &mut rx_hi, seg.m0x, seg.m0y * ry) { continue; }
            if seg.has_next && !clip_lin(&mut rx_lo, &mut rx_hi, -seg.m1x, seg.m1x * seg.dx - seg.m1y * (ry - seg.dy)) { continue; }

            let px0 = ((rx_lo + seg.x0 - 0.5).floor() as i32 - 1).max(0);
            let px1 = ((rx_hi + seg.x0 - 0.5).ceil() as i32 + 1).min(fw_i - 1);
            if px0 > px1 { continue; }

            let rx0 = (px0 as f32) + 0.5 - seg.x0;
            let mut sd = rx0 * d_sd + tx_ry;
            let mut s_along = rx0 * d_s + ry * seg.ty;
            let mut b0 = rx0 * d_b0 + ry * seg.m0y;
            let mut b1 = (rx0 - seg.dx) * d_b1 + (ry - seg.dy) * seg.m1y;

            let drow = ((py - y_off) as usize) * fw;
            let row_slice = &mut fb[(drow + px0 as usize)..=(drow + px1 as usize)];

            for dst_px in row_slice {
                let cur_sd = sd;
                let cur_s = s_along;
                let cur_b0 = b0;
                let cur_b1 = b1;
                sd += d_sd;
                s_along += d_s;
                b0 += d_b0;
                b1 += d_b1;

                if seg.has_prev && cur_b0 < 0.0 { continue; }
                if seg.has_next && cur_b1 >= 0.0 { continue; }

                let is_inside = cur_sd >= 0.0;
                let (d, s_clamped) = if cur_s >= 0.0 && cur_s <= seg.len {
                    let d = cur_sd.abs();
                    let lim = if is_inside { st.pos_reach } else { st.neg_reach };
                    if d >= lim { continue; }
                    (d, cur_s)
                } else {
                    let over = if cur_s < 0.0 { cur_s } else { cur_s - seg.len };
                    let d2 = over * over + cur_sd * cur_sd;
                    let lim_sq = if is_inside { st.pos_reach_sq } else { st.neg_reach_sq };
                    if d2 >= lim_sq { continue; }
                    (d2.sqrt(), if cur_s < 0.0 { 0.0 } else { seg.len })
                };

                let dash_cov = if st.use_dash {
                    let s_pos = seg.arc0 + s_clamped;
                    let u = s_pos - (s_pos * st.inv_dash_period).floor() * st.dash_period;
                    if u < 1.5 {
                        (u * (1.0 / 1.5)).clamp(0.0, 1.0)
                    } else if u <= st.dash_on_len - 1.5 {
                        1.0
                    } else if u < st.dash_on_len {
                        ((st.dash_on_len - u) * (1.0 / 1.5)).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                } else {
                    1.0
                };

                let mut dst = *dst_px;

                if is_inside && st.inner_glow_w > 0.0 && d < st.inner_glow_w {
                    let f = 1.0 - d * st.inv_inner_w;
                    let glow_mul = if st.use_dash { 0.55 + 0.45 * dash_cov } else { 1.0 };
                    let a_in = (f * f * st.inner_glow_alpha_f * glow_mul) as u32;
                    if a_in >= 2 {
                        dst = blend_alpha(dst, seg.inner_col, a_in.min(255));
                    }
                } else if !is_inside {
                    if st.outer_col_r > 0.0 && d < st.outer_col_r {
                        let f = 1.0 - d * st.inv_outer_c;
                        let a_out = (f * f * st.outer_col_alpha_f) as u32;
                        if a_out >= 2 {
                            dst = blend_alpha(dst, st.outer_col, a_out.min(255));
                        }
                    } else if st.outer_dark_r > 0.0 && d < st.outer_dark_r {
                        let f = 1.0 - d * st.inv_dark_r;
                        let dark_mul = if st.use_dash { 0.25 + 0.75 * dash_cov } else { 1.0 };
                        let a_dk = (f * st.outer_dark_alpha_f * dark_mul) as u32;
                        if a_dk >= 2 {
                            dst = blend_alpha(dst, 0x04070d, a_dk.min(255));
                        }
                    }
                }

                if d < st.core_outer && dash_cov > 0.01 {
                    let cov = if d <= st.core_r {
                        1.0
                    } else {
                        (1.0 - (d - st.core_r) * st.inv_core_aa).clamp(0.0, 1.0)
                    } * dash_cov;
                    let a_core = (cov * st.core_alpha_f).round() as u32;
                    if a_core >= 2 {
                        dst = blend_alpha(dst, seg.core_col, a_core.min(255));
                    }
                }

                *dst_px = dst;
            }
        }
    }

    fn draw_aa_ribbon_polyline(
        &mut self,
        pts: &[(f32, f32)],
        closed: bool,
        seg_colors: &[Option<u32>],
        style: RibbonStyle,
    ) {
        let st = PreparedRibbonStyle::from_style(style);
        self.ribbon_scratch.prepared.clear();
        Self::prepare_ribbon_segs(
            &mut self.ribbon_scratch,
            pts,
            closed,
            seg_colors,
            &st,
            0,
            style.inner_col_override,
            self.fb_w as i32,
            self.layout.map_y0,
            self.layout.map_y1,
        );
        let segs = &self.ribbon_scratch.prepared;
        if segs.is_empty() { return; }
        let fw = self.fb_w;
        let my0 = self.layout.map_y0;
        let my1 = self.layout.map_y1;
        if segs.len() >= 24 && fw * ((my1 - my0).max(0) as usize) >= 250_000 {
            parallel_strips(&mut self.fb, fw, my0 as usize, my1 as usize, 16, |strip, sy0, sy1| {
                let y_off = sy0 as i32;
                let clip_y0 = sy0 as i32;
                let clip_y1 = sy1 as i32;
                for seg in segs {
                    if (seg.y_max as i32) < clip_y0 || (seg.y_min as i32) >= clip_y1 { continue; }
                    Self::raster_ribbon_seg_strip(strip, fw, y_off, clip_y0, clip_y1, seg, &st);
                }
            });
        } else {
            for seg in segs {
                Self::raster_ribbon_seg_strip(&mut self.fb, fw, 0, my0, my1, seg, &st);
            }
        }
    }

    /// Render BOTH:
    ///   1. WARNO/SD2 Dynamic Area-of-Control (AoC) Smooth Shifting Frontline Curves, AND
    ///   2. High-Fidelity Terrain-Hugging Sculpted Strategic Control Areas (ZERO grid stair-stepping,
    ///      ZERO circles, smooth Marching-Squares + Taubin/Chaikin + parallel row-major zero-sqrt AA ribbons!)
    fn draw_dynamic_aoc_and_control_areas(&mut self, s: &SimState) {
        let lay = self.layout;
        let fw = self.fb_w;
        let fw_i = fw as i32;
        let my0 = lay.map_y0;
        let my1 = lay.map_y1;
        let c0 = self.fb_to_world(0, my0);
        let c1 = self.fb_to_world(lay.view_w, my0);
        let c2 = self.fb_to_world(0, my1);
        let c3 = self.fb_to_world(lay.view_w, my1);
        let wx_min = c0.0.min(c1.0).min(c2.0).min(c3.0) as f32 - 48.0;
        let wx_max = c0.0.max(c1.0).max(c2.0).max(c3.0) as f32 + 48.0;
        let wy_min = c0.1.min(c1.1).min(c2.1).min(c3.1) as f32 - 48.0;
        let wy_max = c0.1.max(c1.1).max(c2.1).max(c3.1) as f32 + 48.0;

        // 1. Rebuild smooth Strategic Control Area contours ONCE per map load (0.00 ms steady-state!)
        if self.zone_border_map_id != s.map_id || self.zone_border_loops.is_empty() {
            self.zone_border_loops = build_zone_contours(s);
            self.zone_border_map_id = s.map_id;
        }

        // 2. Check which Control Zones are contested/split — ONLY show Blue-vs-Red battle seams
        //    strictly INSIDE contested/actively-fought Control Zones (ZERO stray lines outside zones!).
        let mut zone_is_split = [false; NUM_SECTORS];
        let mut any_split = false;
        for k in 0..NUM_SECTORS {
            let split = s.sec_contested[k] != 0;
            zone_is_split[k] = split;
            any_split |= split;
        }
        if any_split {
            let need_aoc_rebuild = self.aoc_cache_map != s.map_id
                || self.aoc_cache_tick < 0
                || s.tick < self.aoc_cache_tick
                || (s.tick / 20) != (self.aoc_cache_tick / 20);
            if need_aoc_rebuild {
                self.aoc_hot_loops = build_contested_seam_contours(s);
                self.aoc_cache_map = s.map_id;
                self.aoc_cache_tick = s.tick;
            }
        }

        let z_clamped = self.zoom.clamp(0.55, 1.35);
        let zone_style = RibbonStyle {
            core_r: 0.72 * z_clamped,
            core_aa: 1.0,
            core_alpha: 168,
            outer_dark_r: 1.8,
            outer_dark_alpha: 74,
            inner_glow_w: 5.0 * z_clamped,
            inner_glow_alpha: 38,
            outer_col_r: 0.0,
            outer_col: 0,
            outer_col_alpha: 0,
            inner_col_override: None,
            dash_period: 0.0,
            dash_duty: 1.0,
        };
        let hot_style = RibbonStyle {
            core_r: 0.90 * z_clamped,
            core_aa: 1.0,
            core_alpha: 235,
            outer_dark_r: 0.0,
            outer_dark_alpha: 0,
            inner_glow_w: 6.5 * z_clamped,
            inner_glow_alpha: 86,
            outer_col_r: 6.5 * z_clamped,
            outer_col: 0xf87171,
            outer_col_alpha: 86,
            inner_col_override: Some(0x22d3ee),
            dash_period: 0.0,
            dash_duty: 1.0,
        };
        let styles = [
            PreparedRibbonStyle::from_style(zone_style),
            PreparedRibbonStyle::from_style(hot_style),
        ];

        self.ribbon_scratch.prepared.clear();
        let mut screen_pts: Vec<(f32, f32)> = Vec::with_capacity(256);
        let mut seg_cols: Vec<Option<u32>> = Vec::with_capacity(256);

        // ---- LAYER B: Razor-Straight Hard-Edged 4-5 Sided Strategic Command Zones ----
        // Uncontested zones render cleanly in solid Blue, Red, or Neutral silver-slate;
        // contested/split zones color each straight edge Blue vs Red along the live area-control split!
        for ci in 0..self.zone_border_loops.len() {
            if self.zone_border_loops[ci].max_wx < wx_min
                || self.zone_border_loops[ci].min_wx > wx_max
                || self.zone_border_loops[ci].max_wy < wy_min
                || self.zone_border_loops[ci].min_wy > wy_max
            {
                continue;
            }
            let k = self.zone_border_loops[ci].tag as usize;
            if k >= NUM_SECTORS { continue; }
            let closed = self.zone_border_loops[ci].closed;
            let n = self.zone_border_loops[ci].pts.len();
            let seg_cnt = if closed { n } else { n.saturating_sub(1) };

            let base_stroke = if zone_is_split[k] {
                0xcbd5e1
            } else {
                match s.sec_owner[k] {
                    0 => if s.sec_fort_bonus[k] > 0 { 0x67e8f9 } else { 0x22d3ee },
                    1 => 0xf87171,
                    _ => 0x94a3b8,
                }
            };

            screen_pts.clear();
            seg_cols.clear();
            let check_fog = self.fog_of_war && s.sec_owner[k] != 0;
            if !zone_is_split[k] {
                // Fast clean 4-5 straight edges for uncontested zones!
                for j in 0..n {
                    let (wx, wy, ez) = self.zone_border_loops[ci].pts[j];
                    screen_pts.push(self.world3_to_fb_subpx(wx, wy, ez));
                }
                for j in 0..seg_cnt {
                    let (wx0, wy0, _) = self.zone_border_loops[ci].pts[j];
                    let (wx1, wy1, _) = self.zone_border_loops[ci].pts[(j + 1) % n];
                    let col = if check_fog {
                        let seen = self.world_fog_vis((wx0 + (wx1 - wx0) * 0.25) as i32, (wy0 + (wy1 - wy0) * 0.25) as i32) > 0
                            || self.world_fog_vis(((wx0 + wx1) * 0.5) as i32, ((wy0 + wy1) * 0.5) as i32) > 0
                            || self.world_fog_vis((wx0 + (wx1 - wx0) * 0.75) as i32, (wy0 + (wy1 - wy0) * 0.75) as i32) > 0;
                        if seen { base_stroke } else { 0x64748b }
                    } else {
                        base_stroke
                    };
                    seg_cols.push(Some(col));
                }
            } else {
                // Contested/split zone: collinearly tint Blue vs Red portions along the exact straight edges!
                for j in 0..seg_cnt {
                    let (wx0, wy0, ez0) = self.zone_border_loops[ci].pts[j];
                    let (wx1, wy1, ez1) = self.zone_border_loops[ci].pts[(j + 1) % n];
                    let len = (wx1 - wx0).hypot(wy1 - wy0);
                    let subs = ((len / 72.0).ceil() as usize).clamp(1, 16);
                    for st in 0..subs {
                        let t0 = (st as f32) / (subs as f32);
                        let t1 = ((st + 1) as f32) / (subs as f32);
                        let sx = wx0 + (wx1 - wx0) * t0;
                        let sy = wy0 + (wy1 - wy0) * t0;
                        let sz = ez0 + (ez1 - ez0) * t0;
                        screen_pts.push(self.world3_to_fb_subpx(sx, sy, sz));

                        let mx = (wx0 + (wx1 - wx0) * ((t0 + t1) * 0.5)) as i32;
                        let my = (wy0 + (wy1 - wy0) * ((t0 + t1) * 0.5)) as i32;
                        let aoc = s.aoc_at_world(mx, my);
                        let col = if aoc > 10 {
                            0x22d3ee
                        } else if aoc < -10 {
                            if !check_fog || self.world_fog_vis(mx, my) > 0 { 0xf87171 } else { 0x64748b }
                        } else if check_fog && self.world_fog_vis(mx, my) == 0 {
                            0x64748b
                        } else {
                            base_stroke
                        };
                        seg_cols.push(Some(col));
                    }
                }
                if !closed && n > 0 {
                    let (wx, wy, ez) = self.zone_border_loops[ci].pts[n - 1];
                    screen_pts.push(self.world3_to_fb_subpx(wx, wy, ez));
                }
            }
            Self::prepare_ribbon_segs(&mut self.ribbon_scratch, &screen_pts, closed, &seg_cols, &styles[0], 0, None, fw_i, my0, my1);
        }

        // ---- LAYER C: Blue | White | Red Dividing Seam STRICTLY INSIDE Contested Control Zones ----
        if any_split {
            for ci in 0..self.aoc_hot_loops.len() {
                if self.aoc_hot_loops[ci].max_wx < wx_min
                    || self.aoc_hot_loops[ci].min_wx > wx_max
                    || self.aoc_hot_loops[ci].max_wy < wy_min
                    || self.aoc_hot_loops[ci].min_wy > wy_max
                {
                    continue;
                }
                let closed = self.aoc_hot_loops[ci].closed;
                let n = self.aoc_hot_loops[ci].pts.len();
                let seg_cnt = if closed { n } else { n.saturating_sub(1) };
                screen_pts.clear();
                seg_cols.clear();
                let mut any_in_zone = false;
                for j in 0..n {
                    let (wx, wy, ez) = self.aoc_hot_loops[ci].pts[j];
                    screen_pts.push(self.world3_to_fb_subpx(wx, wy, ez));
                }
                for j in 0..seg_cnt {
                    let (wx0, wy0, _) = self.aoc_hot_loops[ci].pts[j];
                    let (wx1, wy1, _) = self.aoc_hot_loops[ci].pts[(j + 1) % n];
                    let mx = ((wx0 + wx1) * 0.5) as i32;
                    let my = ((wy0 + wy1) * 0.5) as i32;
                    let z = s.zone_at_world(mx, my);
                    let in_split = z >= 0 && (z as usize) < NUM_SECTORS && zone_is_split[z as usize];
                    if in_split && (!self.fog_of_war || self.world_fog_vis(mx, my) > 0) {
                        seg_cols.push(Some(0xe2e8f0));
                        any_in_zone = true;
                    } else {
                        seg_cols.push(None);
                    }
                }
                if any_in_zone {
                    Self::prepare_ribbon_segs(&mut self.ribbon_scratch, &screen_pts, closed, &seg_cols, &styles[1], 1, Some(0x22d3ee), fw_i, my0, my1);
                }
            }
        }

        // Rasterize ALL prepared ribbon segments in exact layer order across parallel horizontal strips!
        let segs = &self.ribbon_scratch.prepared;
        if segs.is_empty() { return; }
        let view_h = (my1 - my0).max(0) as usize;
        let n_strips = if segs.len() >= 20 && fw * view_h >= 250_000 { 16 } else { 1 };
        parallel_strips(&mut self.fb, fw, my0 as usize, my1 as usize, n_strips, |strip, sy0, sy1| {
            let y_off = sy0 as i32;
            let clip_y0 = sy0 as i32;
            let clip_y1 = sy1 as i32;
            for seg in segs {
                if (seg.y_max as i32) < clip_y0 || (seg.y_min as i32) >= clip_y1 { continue; }
                Self::raster_ribbon_seg_strip(strip, fw, y_off, clip_y0, clip_y1, seg, &styles[seg.style_idx as usize]);
            }
        });
    }

    /// Exact 2:1 isometric screen-space offset for a 3D-baked mech's independently rotating upper torso,
    /// matching `mech_pelvis_motion(u, H)` (biped, 12-frame) and `pose_quad_walker_frame` (quad/spider, 8-frame)
    /// in `tools/bake_iso_sprites.py` so the torso stays 100% bolted to the moving waist bearing ring!
    #[inline]
    fn mech_stomp_screen_offset(
        phase_u: f32,
        heading256: i16,
        facings: usize,
        pelvis_scale_px: f32,
        u_zoom: f32,
        is_quad_gait: bool,
    ) -> (f32, f32) {
        if pelvis_scale_px <= 0.01 || facings == 0 {
            return (0.0, 0.0);
        }
        let tau = std::f32::consts::TAU;
        let u = phase_u.rem_euclid(1.0);
        let step_u = (u * 2.0).rem_euclid(1.0);
        let (dy, dz) = if is_quad_gait {
            (
                0.020 * (tau * u).sin(),
                -0.028 * (tau * step_u - 0.50).cos() - 0.008 * (2.0 * tau * step_u).sin(),
            )
        } else {
            (
                0.028 * (tau * u).sin(),
                -0.048 * (tau * step_u - 0.65).cos() - 0.018 * (2.0 * tau * step_u).sin(),
            )
        };
        // Match exact quantized body facing angle baked in Blender!
        let step = (256 / facings).max(1);
        let dir = ((((heading256 as i32) + (step as i32 / 2)) & 255) as usize) / step;
        let yaw = ((dir % facings) as f32) * (tau / (facings as f32));
        let wx = -yaw.sin() * dy;
        let wy = yaw.cos() * dy;
        let inv_s2 = std::f32::consts::FRAC_1_SQRT_2;
        let proj_right = (wx - wy) * inv_s2;
        let proj_up = -(wx + wy) * 0.5 * inv_s2 + dz * 0.866_025_4;
        let s = pelvis_scale_px * u_zoom;
        (proj_right * s, -proj_up * s)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_unit_iso_strip(
        fb: &mut [u32],
        fw: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        map_y0: i32,
        cam_x: f32,
        cam_y: f32,
        zoom: f32,
        render_alpha: f32,
        atlas: &SpriteAtlas,
        s: &SimState,
        i: usize,
        tick: i32,
        z_total: i32,
        walk_dist: f32,
    ) {
        let team = s.u_team[i];
        let ut = s.u_type[i];
        let def = &UNIT_DEFS[ut as usize];
        let cx = (s.u_x[i] as f32) * (1.0 / 256.0);
        let cy = (s.u_y[i] as f32) * (1.0 / 256.0);
        let px = (s.u_prev_x[i] as f32) * (1.0 / 256.0);
        let py = (s.u_prev_y[i] as f32) * (1.0 / 256.0);
        let dx = cx - px;
        let dy = cy - py;
        let d = dx.abs() + dy.abs();
        let (wx_f, wy_f) = if d < 0.05 || d > 24.0 {
            (cx, cy)
        } else {
            let a = render_alpha.clamp(0.0, 1.0);
            (px + dx * a, py + dy * a)
        };
        let moving = (s.u_vx[i].abs() + s.u_vy[i].abs()) >= 48;
        let firing = s.u_noise_timer[i] > (def.noise_ticks - 8).max(1) || s.u_aim_timer[i] > 0;
        let ghost = if s.u_state[i] == STATE_PHASING {
            if (tick & 2) != 0 { 185 } else { 115 }
        } else if s.u_stealth_mode[i] != 0 {
            168
        } else {
            255
        };
        let u_zoom = zoom * atlas.unit_sheet(ut).render_scale;

        let cur_tx = ((wx_f as i32) / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
        let cur_ty = ((wy_f as i32) / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
        let cur_tt = s.tile_type[cur_ty * MAP_W + cur_tx];
        let in_water = !def.is_air && s.u_state[i] != STATE_JUMPING && s.u_state[i] != STATE_GARRISONED
            && (cur_tt == TERRAIN_WATER || cur_tt == TERRAIN_FORD);
        let deep_wade = in_water && cur_tt == TERRAIN_WATER;
        let wade_z = if deep_wade { (z_total as f32) - 4.0 } else if in_water { (z_total as f32) - 1.5 } else { z_total as f32 };

        let w3_subpx = |wx: f32, wy: f32, wz: f32| -> (f32, f32) {
            let ix = (wx - wy) + (ISO_ORIGIN_X as f32);
            let iy = (wx + wy) * 0.5 + (ISO_ORIGIN_Y as f32) - wz;
            (
                (ix - cam_x) * zoom,
                (map_y0 as f32) + (iy - cam_y) * zoom,
            )
        };

        if in_water {
            let phase = ((tick + (i as i32) * 5) % 18) as f32 / 18.0;
            let base_r = if ut == UTYPE_WALKER { 13.0 } else if def.squad_size == 1 { 10.0 } else { 7.0 };
            let r1 = (base_r * (0.65 + phase * 0.85)) as i32;
            let r2 = (base_r * (0.65 + ((phase + 0.5) % 1.0) * 0.85)) as i32;
            let a1 = ((1.0 - phase) * if moving { 165.0 } else { 95.0 }) as u32;
            let a2 = ((1.0 - ((phase + 0.5) % 1.0)) * if moving { 145.0 } else { 80.0 }) as u32;
            let (rip_c1, rip_c2) = match s.map_id {
                1 => (0x6e9e2e, 0xa8cf50), // Murky toxic green pond ripples
                2 => (0xa64526, 0xd47148), // Rusty red-oxide river ripples
                _ => (0x7c5a32, 0xb08a58), // Oily brown-amber sludge ripples
            };
            let wxi = wx_f.round() as i32;
            let wyi = wy_f.round() as i32;
            Self::draw_iso_world_circle_outline_strip(fb, fw, y_off, clip_y0, clip_y1, map_y0, cam_x, cam_y, zoom, wxi, wyi, z_total, r1, rip_c1, a1, false);
            Self::draw_iso_world_circle_outline_strip(fb, fw, y_off, clip_y0, clip_y1, map_y0, cam_x, cam_y, zoom, wxi, wyi, z_total, r2, rip_c2, a2, true);
        }

        if def.squad_size > 1 {
            let sz = def.squad_size as i32;
            let max_hp = s.u_max_hp[i].max(1) as i32;
            let alive_men = (((s.u_hp[i] as i32) * sz + max_hp - 1) / max_hp).clamp(1, sz) as usize;
            let offs = SQUAD_OFFSETS[(def.squad_size - 1) as usize];

            let mut order: [(i32, i32, usize); 5] = [(0, 0, 0); 5];
            for m in 0..alive_men { order[m] = (offs[m].0 + offs[m].1, offs[m].0 - offs[m].1, m); }
            order[..alive_men].sort_unstable_by_key(|k| (k.0, k.1, k.2));

            let sheet_anims = atlas.unit_sheet(ut).anim_frames.max(1);
            let inf_heavy = matches!(def.chassis_kind, CHASSIS_INF_EXOSUIT | CHASSIS_INF_OVERSEER | CHASSIS_INF_SHIELD);
            let inf_rate = ((def.speed_fp as f32) / 230.0).clamp(0.82, 1.32) * if inf_heavy { 0.46 } else { 0.52 };
            for &(_, _, m) in order.iter().take(alive_men) {
                let anim = if s.u_state[i] == STATE_JUMPING || firing {
                    sheet_anims - 1
                } else if moving {
                    if sheet_anims >= 8 {
                        let run_n = (sheet_anims - 2).max(1);
                        let t_anim = (tick as f32 + render_alpha) * inf_rate + (m as f32) * 1.9 + (i as f32) * 1.3;
                        1 + ((t_anim.floor() as usize) % run_n)
                    } else {
                        1 + ((((tick + (m as i32) * 3) >> 2) as usize) & 3)
                    }
                } else {
                    0
                };
                let (ux, uy) = w3_subpx(wx_f + offs[m].0 as f32, wy_f + offs[m].1 as f32, wade_z);
                let sp: &Sprite = atlas.get_body(team, ut, s.u_heading[i], anim);
                Self::blit_unit_sprite_strip(
                    fb, fw, y_off, clip_y0, clip_y1, sp, ux, uy, u_zoom, ghost,
                );
            }
        } else {
            let sheet = atlas.unit_sheet(ut);
            let sheet_anims = sheet.anim_frames.max(1);
            let is_mech = matches!(
                def.chassis_kind,
                CHASSIS_MECH_STRIDER | CHASSIS_MECH_QUAD | CHASSIS_MECH_SPIDER
            );
            let mut torso_bob = (0.0f32, 0.0f32);
            let anim = if is_mech {
                if moving {
                    if sheet_anims >= 5 {
                        // 3D-baked heavy mech: 0=idle, 1..(sheet_anims-1)=distance-driven ZERO-SLIP stride!
                        // Drive torso shock-bob continuously at full 60 FPS matching exact ground distance!
                        let walk_n = sheet_anims - 1;
                        let is_quad_gait = walk_n <= 8;
                        let cycle_px = if is_quad_gait {
                            if def.chassis_kind == CHASSIS_MECH_SPIDER { 17.5f32 } else { 20.0f32 }
                        } else {
                            27.0f32
                        };
                        let phase_u = (walk_dist / cycle_px).rem_euclid(1.0);
                        let step_idx = ((phase_u * (walk_n as f32)).floor() as usize) % walk_n;
                        torso_bob = Self::mech_stomp_screen_offset(
                            phase_u, s.u_heading[i], sheet.facings, sheet.mech_pelvis_scale, u_zoom, is_quad_gait,
                        );
                        1 + step_idx
                    } else {
                        (((tick + (i as i32)) >> 2) as usize) % sheet_anims
                    }
                } else {
                    0
                }
            } else if def.is_air {
                (((tick + (i as i32)) >> 1) as usize) % sheet_anims
            } else {
                match ut {
                    UTYPE_SUPPLY => if moving { (((tick + (i as i32)) >> 2) as usize) & 1 } else { 0 },
                    UTYPE_IFV | UTYPE_APC => if moving { (((tick + (i as i32)) >> 3) as usize) & 1 } else { 0 },
                    _ => (((tick + (i as i32)) >> 2) as usize) & 1,
                }
            };
            let (ux, uy) = w3_subpx(wx_f, wy_f, wade_z);
            let body = atlas.get_body(team, ut, s.u_heading[i], anim);
            Self::blit_unit_sprite_strip(
                fb, fw, y_off, clip_y0, clip_y1, body, ux, uy, u_zoom, ghost,
            );
            if let Some(tur) = atlas.get_turret(team, ut, s.u_turret_heading[i]) {
                Self::blit_unit_sprite_strip(
                    fb, fw, y_off, clip_y0, clip_y1, tur, ux + torso_bob.0, uy + torso_bob.1, u_zoom, ghost,
                );
            }
        }

        if in_water {
            let wxi = wx_f.round() as i32;
            let wyi = wy_f.round() as i32;
            let wash_r = if ut == UTYPE_WALKER { 11 } else if def.squad_size == 1 { 8 } else { 6 };
            let (wash_col, sp_col) = match s.map_id {
                1 => (if deep_wade { 0x162b0b } else { 0x2c4a16 }, 0x8db83e),
                2 => (if deep_wade { 0x36120a } else { 0x5c2416 }, 0xc2633e),
                _ => (if deep_wade { 0x291c0d } else { 0x453118 }, 0x9c7b4e),
            };
            let wash_a = if deep_wade { 145 } else { 90 };
            Self::draw_iso_world_circle_filled_strip(fb, fw, y_off, clip_y0, clip_y1, map_y0, cam_x, cam_y, zoom, wxi, wyi, z_total, wash_r, wash_col, wash_a);
            if moving {
                let sp_r = ((wash_r as f32) * 0.85) as i32;
                Self::draw_iso_world_circle_outline_strip(fb, fw, y_off, clip_y0, clip_y1, map_y0, cam_x, cam_y, zoom, wxi, wyi, z_total + 1, sp_r, sp_col, 155, true);
            }
        }
    }

    fn spawn_droid_corpse(&mut self, s: &SimState, wx: i32, wy: i32, heading: i16, unit_type: u8, team: u8, seed: usize) {
        let tx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
        let ty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
        if s.tile_type[ty * MAP_W + tx] == TERRAIN_WATER {
            return; // Droids downed in deep water sink out of sight cleanly
        }
        let pose = (seed % 3) as u8;
        let twist = (((seed.wrapping_mul(53) ^ (wx as usize)) & 63) as i16) - 32;
        let corpse = DroidCorpse {
            wx: wx.clamp(8, WORLD_W_PX - 8),
            wy: wy.clamp(8, WORLD_H_PX - 8),
            heading: (heading + twist) & 255,
            unit_type,
            team,
            pose,
            spark_ttl: 36,
        };
        if self.droid_corpses.len() < MAX_DROID_CORPSES {
            self.droid_corpses.push(corpse);
        } else {
            let slot = self.droid_corpse_cursor % MAX_DROID_CORPSES;
            self.droid_corpses[slot] = corpse;
            self.droid_corpse_cursor = self.droid_corpse_cursor.wrapping_add(1);
        }
        // Subtle electric short-circuit spark burst as the combat droid drops!
        let ez = world_elev_z(s, wx, wy) as f32;
        for k in 0..3 {
            let ang = ((seed + k * 7) as f32) * 2.1;
            self.particles.push(Particle {
                wx: wx as f32,
                wy: wy as f32,
                wz: ez + 4.0,
                vwx: ang.cos() * 0.85,
                vwy: ang.sin() * 0.85,
                vwz: 1.1 + (k as f32) * 0.35,
                r: 1.7,
                col: if (k & 1) == 0 { 0x38bdf8 } else { 0xfbbf24 },
                life: 10,
                max_life: 10,
                ring: false,
            });
        }
    }

    fn spawn_air_wreck(&mut self, s: &SimState, wx: i32, wy: i32, heading: i16, unit_type: u8, team: u8, seed: usize) {
        let h_rad = (heading as f32) * (std::f32::consts::TAU / 256.0);
        let vx = h_rad.cos() * 2.2;
        let vy = h_rad.sin() * 2.2;
        let land_wx = (wx as f32 + vx * 9.0).clamp(16.0, (WORLD_W_PX - 16) as f32) as i32;
        let land_wy = (wy as f32 + vy * 9.0).clamp(16.0, (WORLD_H_PX - 16) as f32) as i32;
        let tx = (land_wx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
        let ty = (land_wy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
        let sunken = s.tile_type[ty * MAP_W + tx] == TERRAIN_WATER;
        let wreck = CrashedAirWreck {
            wx: wx as f32,
            wy: wy as f32,
            vx,
            vy,
            heading,
            unit_type,
            team,
            variant: (seed % 3) as u8,
            fall_t: 0.0,
            burn_ttl: if sunken { 0 } else { 190 },
            sunken,
        };
        if self.crashed_air.len() < MAX_CRASHED_AIR {
            self.crashed_air.push(wreck);
        } else {
            let slot = self.crashed_air_cursor % MAX_CRASHED_AIR;
            self.crashed_air[slot] = wreck;
            self.crashed_air_cursor = self.crashed_air_cursor.wrapping_add(1);
        }
    }

    /// Independent per-soldier micro-steering & cover-crevice weaving (`Company of Heroes` style):
    /// Every individual trooper in an infantry squad steers around tall scrapyard monoliths, splits
    /// left/right through narrow shadowed alleys, hugs low foxholes/curbs when stationary, keeps
    /// personal separation, and faces their own movement path or perimeter security arc!
    /// Also tracks exact infantry casualties (dropping role-accurate droid corpses where each trooper fell!)
    /// and shot-down air units (spawning plunging, smoking crashed drone/VTOL wrecks!).
    fn update_squad_members(&mut self, s: &SimState, tick: i32) {
        let prev_tick = self.squad_last_tick;
        let tick_changed = tick != prev_tick;
        let jumped = prev_tick >= 0 && (tick < prev_tick || tick - prev_tick > 24);
        if jumped {
            self.unit_prev_alive.fill(0);
        }
        self.squad_last_tick = tick;
        let dt_step: f32 = if tick_changed { 0.42 } else { 0.16 };

        for i in 0..MAX_UNITS {
            let prev_alive = self.unit_prev_alive[i];
            let (p_team, p_ut, p_wx, p_wy, p_hdg) = self.unit_prev_meta[i];

            if s.u_active[i] == 0 {
                if !jumped && prev_alive > 0 {
                    let pdef = &UNIT_DEFS[(p_ut as usize).min(NUM_UNIT_TYPES - 1)];
                    if pdef.is_air {
                        self.spawn_air_wreck(s, p_wx, p_wy, p_hdg, p_ut, p_team, i * 13 + (tick as usize));
                    } else if pdef.move_class == MOVE_INFANTRY {
                        for m in 0..(prev_alive as usize).min(5) {
                            let sm = self.squad_members[i * 5 + m];
                            let (cwx, cwy, chdg) = if pdef.squad_size > 1 && sm.inited {
                                (sm.wx.round() as i32, sm.wy.round() as i32, sm.heading)
                            } else {
                                (p_wx, p_wy, p_hdg)
                            };
                            self.spawn_droid_corpse(s, cwx, cwy, chdg, p_ut, p_team, i * 11 + m * 7 + (tick as usize));
                        }
                    }
                }
                self.unit_prev_alive[i] = 0;
                self.unit_prev_vis_pos[i] = (0.0, 0.0, false);
                if self.squad_members[i * 5].inited {
                    for m in 0..5 { self.squad_members[i * 5 + m] = SquadMember::default(); }
                }
                continue;
            }

            let cur_ut = s.u_type[i];
            let cur_team = s.u_team[i];
            let cur_wx = s.u_x[i] >> FP_SHIFT;
            let cur_wy = s.u_y[i] >> FP_SHIFT;
            let cur_hdg = s.u_heading[i];
            let def = &UNIT_DEFS[cur_ut as usize];

            // Accumulate true ground distance traveled for zero-slip walker leg stride sync!
            {
                let cx_u = (s.u_x[i] as f32) * (1.0 / 256.0);
                let cy_u = (s.u_y[i] as f32) * (1.0 / 256.0);
                let px_u = (s.u_prev_x[i] as f32) * (1.0 / 256.0);
                let py_u = (s.u_prev_y[i] as f32) * (1.0 / 256.0);
                let (vx_u, vy_u) = if (cx_u - px_u).abs() + (cy_u - py_u).abs() > 24.0 {
                    (cx_u, cy_u)
                } else {
                    let a = self.render_alpha.clamp(0.0, 1.0);
                    (px_u + (cx_u - px_u) * a, py_u + (cy_u - py_u) * a)
                };
                let (ox_u, oy_u, valid) = self.unit_prev_vis_pos[i];
                if valid && !jumped {
                    let dd = (vx_u - ox_u).hypot(vy_u - oy_u);
                    if dd < 12.0 {
                        self.unit_walk_dist[i] += dd;
                    }
                }
                self.unit_prev_vis_pos[i] = (vx_u, vy_u, true);
            }

            // Handle instant same-tick slot reuse (old unit died, new unit spawned into slot `i`)
            if !jumped && prev_alive > 0 && (cur_team != p_team || cur_ut != p_ut) {
                let pdef = &UNIT_DEFS[(p_ut as usize).min(NUM_UNIT_TYPES - 1)];
                if pdef.is_air {
                    self.spawn_air_wreck(s, p_wx, p_wy, p_hdg, p_ut, p_team, i * 13 + (tick as usize));
                } else if pdef.move_class == MOVE_INFANTRY {
                    for m in 0..(prev_alive as usize).min(5) {
                        let sm = self.squad_members[i * 5 + m];
                        let (cwx, cwy, chdg) = if pdef.squad_size > 1 && sm.inited {
                            (sm.wx.round() as i32, sm.wy.round() as i32, sm.heading)
                        } else {
                            (p_wx, p_wy, p_hdg)
                        };
                        self.spawn_droid_corpse(s, cwx, cwy, chdg, p_ut, p_team, i * 11 + m * 7 + (tick as usize));
                    }
                }
                self.unit_prev_alive[i] = 0;
            }

            if def.is_air {
                self.unit_prev_alive[i] = 1;
                self.unit_prev_meta[i] = (cur_team, cur_ut, cur_wx, cur_wy, cur_hdg);
                continue;
            }

            if s.u_state[i] == STATE_EMBARKED || s.u_state[i] == STATE_GARRISONED || s.u_garrison_bldg[i] >= 0 || s.u_state[i] == STATE_JUMPING {
                self.unit_prev_alive[i] = 0;
                if s.u_state[i] == STATE_EMBARKED && self.squad_members[i * 5].inited {
                    for m in 0..5 { self.squad_members[i * 5 + m].inited = false; }
                }
                continue;
            }

            if def.move_class != MOVE_INFANTRY {
                self.unit_prev_alive[i] = 0;
                continue;
            }

            if def.squad_size <= 1 {
                self.unit_prev_alive[i] = 1;
                self.unit_prev_meta[i] = (cur_team, cur_ut, cur_wx, cur_wy, cur_hdg);
                continue;
            }

            let sz = (def.squad_size as usize).min(5);
            let max_hp = s.u_max_hp[i].max(1) as i32;
            let alive_men = (((s.u_hp[i] as i32) * (sz as i32) + max_hp - 1) / max_hp).clamp(1, sz as i32) as usize;

            // Drop exact-position droid corpses for every individual squad trooper who just fell!
            if !jumped && self.unit_prev_alive[i] as usize > alive_men {
                let old_alive = (self.unit_prev_alive[i] as usize).min(5);
                for m in alive_men..old_alive {
                    let sm = self.squad_members[i * 5 + m];
                    let (cwx, cwy, chdg) = if sm.inited {
                        (sm.wx.round() as i32, sm.wy.round() as i32, sm.heading)
                    } else {
                        (cur_wx, cur_wy, cur_hdg)
                    };
                    self.spawn_droid_corpse(s, cwx, cwy, chdg, cur_ut, cur_team, i * 17 + m * 11 + (tick as usize));
                }
            }
            self.unit_prev_alive[i] = alive_men as u8;
            self.unit_prev_meta[i] = (cur_team, cur_ut, cur_wx, cur_wy, cur_hdg);

            let cx = (s.u_x[i] as f32) * (1.0 / 256.0);
            let cy = (s.u_y[i] as f32) * (1.0 / 256.0);
            let px = (s.u_prev_x[i] as f32) * (1.0 / 256.0);
            let py = (s.u_prev_y[i] as f32) * (1.0 / 256.0);
            let ddx = cx - px;
            let ddy = cy - py;
            let (sx, sy) = if ddx.abs() + ddy.abs() < 0.05 || ddx.abs() + ddy.abs() > 24.0 {
                (cx, cy)
            } else {
                let a = self.render_alpha.clamp(0.0, 1.0);
                (px + ddx * a, py + ddy * a)
            };

            let squad_moving = (s.u_vx[i].abs() + s.u_vy[i].abs()) >= 36;
            let firing = s.u_noise_timer[i] > (def.noise_ticks - 10).max(1) || s.u_aim_timer[i] > 0;
            let h_rad = (s.u_heading[i] as f32) * (std::f32::consts::TAU / 256.0);
            let fwd_x = h_rad.cos();
            let fwd_y = h_rad.sin();
            let rgt_x = -fwd_y;
            let rgt_y = fwd_x;

            // Optional active target world coords so halted/firing soldiers aim cleanly down their sights!
            let aim_target_pt: Option<(f32, f32)> = if s.u_target_unit[i] >= 0 && (s.u_target_unit[i] as usize) < MAX_UNITS {
                let ti = s.u_target_unit[i] as usize;
                if s.u_active[ti] != 0 {
                    Some(((s.u_x[ti] as f32) * (1.0 / 256.0), (s.u_y[ti] as f32) * (1.0 / 256.0)))
                } else {
                    None
                }
            } else {
                None
            };

            // Check if this squad needs fresh initialization (first spawn / disembark / teleport / scrub)
            let base = i * 5;
            let need_init = !self.squad_members[base].inited
                || (self.squad_members[base].wx - sx).hypot(self.squad_members[base].wy - sy) > 40.0;

            let offs = SQUAD_OFFSETS[(def.squad_size as usize - 1).min(4)];
            let max_off = offs.len().saturating_sub(1);
            if need_init {
                for m in 0..5 {
                    let h = ((i as u32).wrapping_mul(37) ^ (m as u32).wrapping_mul(97)) & 255;
                    let jx = ((h & 15) as f32 - 7.5) * 0.22;
                    let jy = (((h >> 4) & 15) as f32 - 7.5) * 0.22;
                    let (ox_b, oy_b) = offs[m.min(max_off)];
                    let loc_f = ox_b as f32 * 1.05;
                    let loc_r = oy_b as f32 * 1.05;
                    // Anchor each soldier's personal world-space offset ONCE at spawn — never spin as a rigid carousel!
                    let hox = fwd_x * loc_f + rgt_x * loc_r + jx;
                    let hoy = fwd_y * loc_f + rgt_y * loc_r + jy;
                    self.squad_members[base + m] = SquadMember {
                        wx: sx + hox,
                        wy: sy + hoy,
                        vx: 0.0,
                        vy: 0.0,
                        home_ox: hox,
                        home_oy: hoy,
                        heading: s.u_heading[i],
                        moving: false,
                        inited: true,
                        walk_dist: ((m as f32) * 3.1 + (i as f32) * 1.7),
                        fire_timer: 0,
                    };
                }
            }

            // Independent per-trooper world-space movement (zero rigid circle/carousel rotation on turns!):
            // Each soldier translates along their own natural lane around `(sx, sy)`, pivots independently on the spot
            // when the squad changes direction, weaves cleanly around walls/buildings, and plants boots still when firing!
            let iters = if need_init { 4 } else { 1 };
            let step = if need_init { 0.50 } else { dt_step };
            let hold_ground = !squad_moving;

            for _ in 0..iters {
                for m in 0..alive_men {
                    let cur = self.squad_members[base + m];
                    let tx = sx + cur.home_ox;
                    let ty = sy + cur.home_oy;
                    let mut ax = if hold_ground {
                        // When halted or firing, HOLD CURRENT FOOTING (never spread or shuffle across the map!)
                        0.0f32
                    } else {
                        (tx - cur.wx) * 0.42
                    };
                    let mut ay = if hold_ground { 0.0f32 } else { (ty - cur.wy) * 0.42 };

                    // 1. Solid building / wall / water collision push only (never violently yank halted firing troops!)
                    let mtx = ((cur.wx as i32) / TILE_PX).clamp(1, MAP_W as i32 - 2);
                    let mty = ((cur.wy as i32) / TILE_PX).clamp(1, MAP_H as i32 - 2);
                    for oy in -1..=1i32 {
                        let ny = (mty + oy) as usize;
                        let nrow = ny * MAP_W;
                        for ox in -1..=1i32 {
                            let nx = (mtx + ox) as usize;
                            let ntt = s.tile_type[nrow + nx];
                            if matches!(ntt, TERRAIN_BUILDING | TERRAIN_WALL | TERRAIN_WATER) {
                                let px_o = (nx as f32) * 16.0 + 8.0;
                                let py_o = (ny as f32) * 16.0 + 8.0;
                                let dx = cur.wx - px_o;
                                let dy = cur.wy - py_o;
                                let d2 = dx * dx + dy * dy;
                                if d2 < 10.2 * 10.2 {
                                    let d = d2.sqrt().max(0.4);
                                    let push = (10.2 - d) * 0.72;
                                    ax += (dx / d) * push;
                                    ay += (dy / d) * push;
                                }
                            }
                        }
                    }

                    // 2. Tight personal separation ONLY if genuinely overlapping (< 5.6px when moving, < 4.8px halted)
                    let min_sep = if hold_ground { 4.8f32 } else { 5.6f32 };
                    for o in 0..alive_men {
                        if o == m { continue; }
                        let oth = self.squad_members[base + o];
                        let dx = cur.wx - oth.wx;
                        let dy = cur.wy - oth.wy;
                        let d2 = dx * dx + dy * dy;
                        if d2 < min_sep * min_sep {
                            let d = d2.sqrt().max(0.35);
                            let sep = (min_sep - d) * 0.38;
                            ax += (dx / d) * sep;
                            ay += (dy / d) * sep;
                        }
                    }

                    let damp = if hold_ground { 0.22f32 } else { 0.48f32 };
                    let mut nvx = cur.vx * damp + ax * step;
                    let mut nvy = cur.vy * damp + ay * step;
                    let spd = nvx.hypot(nvy);
                    let max_spd = if squad_moving { 3.6 } else { 1.4 };
                    if spd > max_spd {
                        let k = max_spd / spd;
                        nvx *= k;
                        nvy *= k;
                    }
                    // Hard deadzone brake when halted -> boots plant DEAD STILL with zero micro-drift!
                    if hold_ground && spd < 0.16 && ax.hypot(ay) < 0.22 {
                        nvx = 0.0;
                        nvy = 0.0;
                    }

                    let mut nwx = (cur.wx + nvx).clamp(8.0, (WORLD_W_PX - 8) as f32);
                    let mut nwy = (cur.wy + nvy).clamp(8.0, (WORLD_H_PX - 8) as f32);
                    // Tight cohesive leash around squad centroid
                    let ldx = nwx - sx;
                    let ldy = nwy - sy;
                    let ld = ldx.hypot(ldy);
                    let leash = 14.5f32;
                    if ld > leash {
                        let k = leash / ld;
                        nwx = sx + ldx * k;
                        nwy = sy + ldy * k;
                    }

                    // Gently adapt each soldier's personal world-space lane offset when weaving around cover/allies
                    // so they naturally hold their new flank instead of crossing back over teammates!
                    let (mut nhox, mut nhoy) = (cur.home_ox, cur.home_oy);
                    if !hold_ground {
                        let rel_x = (nwx - sx).clamp(-13.0, 13.0);
                        let rel_y = (nwy - sy).clamp(-13.0, 13.0);
                        nhox += (rel_x - nhox) * 0.06;
                        nhoy += (rel_y - nhoy) * 0.06;
                    }

                    let move_d = if need_init { 0.0 } else { (nwx - cur.wx).hypot(nwy - cur.wy) };
                    let nwalk = cur.walk_dist + move_d;
                    let own_moving = move_d > 0.06;

                    let desired_head = if let Some((atx, aty)) = aim_target_pt.filter(|_| firing || hold_ground) {
                        let ang = (aty - nwy).atan2(atx - nwx);
                        ((ang * (256.0 / std::f32::consts::TAU)).round() as i32 & 255) as i16
                    } else if own_moving && move_d > 0.20 {
                        let ang = (nwy - cur.wy).atan2(nwx - cur.wx);
                        ((ang * (256.0 / std::f32::consts::TAU)).round() as i32 & 255) as i16
                    } else {
                        s.u_heading[i]
                    };
                    let mut hdiff = desired_head - cur.heading;
                    if hdiff > 128 { hdiff -= 256; }
                    if hdiff < -128 { hdiff += 256; }
                    let nhead = if need_init {
                        desired_head
                    } else {
                        (cur.heading + (hdiff / 3).clamp(-16, 16)) & 255
                    };

                    self.squad_members[base + m] = SquadMember {
                        wx: nwx,
                        wy: nwy,
                        vx: nvx,
                        vy: nvy,
                        home_ox: nhox,
                        home_oy: nhoy,
                        heading: nhead,
                        moving: own_moving,
                        inited: true,
                        walk_dist: nwalk,
                        fire_timer: cur.fire_timer,
                    };
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_soldier_iso_strip(
        fb: &mut [u32],
        fw: usize,
        y_off: i32,
        clip_y0: i32,
        clip_y1: i32,
        map_y0: i32,
        cam_x: f32,
        cam_y: f32,
        zoom: f32,
        render_alpha: f32,
        atlas: &SpriteAtlas,
        s: &SimState,
        i: usize,
        m: usize,
        sm: SquadMember,
        tick: i32,
        z_total: i32,
    ) {
        let team = s.u_team[i];
        let ut = s.u_type[i];
        let def = &UNIT_DEFS[ut as usize];
        let firing = s.u_noise_timer[i] > (def.noise_ticks - 8).max(1) || s.u_aim_timer[i] > 0;
        let ghost = if s.u_state[i] == STATE_PHASING {
            if ((tick + m as i32) & 2) != 0 { 185 } else { 115 }
        } else if s.u_stealth_mode[i] != 0 {
            168
        } else {
            255
        };
        let u_zoom = zoom * atlas.unit_sheet(ut).render_scale;

        let cur_tx = ((sm.wx as i32) / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
        let cur_ty = ((sm.wy as i32) / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
        let cur_tt = s.tile_type[cur_ty * MAP_W + cur_tx];
        let in_water = cur_tt == TERRAIN_WATER || cur_tt == TERRAIN_FORD;
        let wade_z = if cur_tt == TERRAIN_WATER {
            (z_total as f32) - 3.0
        } else if in_water {
            (z_total as f32) - 1.2
        } else {
            z_total as f32
        };

        let ix = (sm.wx - sm.wy) + (ISO_ORIGIN_X as f32);
        let iy = (sm.wx + sm.wy) * 0.5 + (ISO_ORIGIN_Y as f32) - wade_z;
        let ux = (ix - cam_x) * zoom;
        let uy = (map_y0 as f32) + (iy - cam_y) * zoom;

        if in_water {
            let phase = ((tick + (i as i32) * 5 + (m as i32) * 4) % 18) as f32 / 18.0;
            let r1 = (5.0 * (0.65 + phase * 0.85)) as i32;
            let a1 = ((1.0 - phase) * if sm.moving { 140.0 } else { 80.0 }) as u32;
            let rip_col = match s.map_id {
                1 => 0x7ab036,
                2 => 0xb35230,
                _ => 0x8a683e,
            };
            Self::draw_iso_world_circle_outline_strip(
                fb, fw, y_off, clip_y0, clip_y1, map_y0, cam_x, cam_y, zoom,
                sm.wx.round() as i32, sm.wy.round() as i32, z_total, r1, rip_col, a1, false,
            );
        }

        let sheet_anims = atlas.unit_sheet(ut).anim_frames.max(1);
        let inf_heavy = matches!(def.chassis_kind, CHASSIS_INF_EXOSUIT | CHASSIS_INF_OVERSEER | CHASSIS_INF_SHIELD);
        // Zero-slip rule: ANY physically translating trooper animates strictly from distance traveled (`walk_dist`),
        // and recoil pose (`sheet_anims - 1`) plays ONLY on the individual trooper currently firing (`sm.fire_timer > 0`)!
        let _ = (firing, render_alpha);
        let anim = if sm.moving {
            if sheet_anims >= 8 {
                let run_n = (sheet_anims - 2).max(1);
                let stride_px = if inf_heavy { 15.0f32 } else { 13.4f32 };
                let phase = ((sm.walk_dist / stride_px) * (run_n as f32)).floor() as usize;
                1 + (phase % run_n)
            } else {
                1 + (((sm.walk_dist / 3.5).floor() as usize) & 3)
            }
        } else if sm.fire_timer > 0 {
            sheet_anims - 1
        } else {
            0
        };
        let sp: &Sprite = atlas.get_body(team, ut, sm.heading, anim);
        Self::blit_unit_sprite_strip(
            fb, fw, y_off, clip_y0, clip_y1, sp, ux, uy, u_zoom, ghost,
        );
    }

    fn draw_unit_iso(&mut self, s: &SimState, i: usize, tick: i32, z_total: i32) {
        let wd = self.unit_walk_dist[i];
        Self::draw_unit_iso_strip(
            &mut self.fb, self.fb_w, 0, self.layout.map_y0, self.layout.map_y1,
            self.layout.map_y0, self.cam_x, self.cam_y, self.zoom, self.render_alpha,
            &self.atlas, s, i, tick, z_total, wd,
        );
    }

    fn draw_building_footprint(&mut self, s: &SimState, b: usize, col: u32, alpha: u32) {
        if b >= MAX_BUILDINGS || s.b_active[b] == 0 { return; }
        let x0 = s.b_x[b] as i32 * TILE_PX;
        let y0 = s.b_y[b] as i32 * TILE_PX;
        let x1 = x0 + s.b_w[b] as i32 * TILE_PX;
        let y1 = y0 + s.b_h[b] as i32 * TILE_PX;
        let ez = elev_z_px(s.building_base_elev(b));
        let p0 = self.world3_to_fb(x0, y0, ez);
        let p1 = self.world3_to_fb(x1, y0, ez);
        let p2 = self.world3_to_fb(x1, y1, ez);
        let p3 = self.world3_to_fb(x0, y1, ez);
        self.draw_line_clipped(p0.0, p0.1, p1.0, p1.1, col, alpha, false);
        self.draw_line_clipped(p1.0, p1.1, p2.0, p2.1, col, alpha, false);
        self.draw_line_clipped(p2.0, p2.1, p3.0, p3.1, col, alpha, false);
        self.draw_line_clipped(p3.0, p3.1, p0.0, p0.1, col, alpha, false);
    }

    /// Update 3-state Fog of War (`0=Unexplored`, `1=Explored Memory`, `2=Live 3D LOS Vision`)
    /// using exact **8-Octant Recursive Shadowcasting** (100% solid circular radius with ZERO
    /// ray-fan "petal" artifacts, exact building/forest/smoke shadow cones, 1-byte optical height
    /// LUT, parallel multi-core observer shadowcasting, fixed-point u16 dirty-bbox separable blur!).
    pub fn update_fog_of_war(&mut self, s: &SimState, instant: bool) {
        if self.fog_last_map != s.map_id || s.tick < self.fog_last_tick {
            self.fog_vis.fill(0);
            self.fog_smooth.fill(64);
            self.fog_blur.fill(64);
            self.fog_dirty_x0 = MAP_W;
            self.fog_dirty_x1 = 0;
            self.fog_dirty_y0 = MAP_H;
            self.fog_dirty_y1 = 0;
        }
        // Rebuild 1-byte per-tile optical occlusion threshold table ONLY when map/buildings change (or instant)!
        if instant
            || self.fog_occ_map != s.map_id
            || self.fog_occ_ver != s.terrain_ver
            || self.fog_occ_bldg_cnt != s.bldg_count
            || self.fog_occ_thresh.len() != MAP_TILES
        {
            if self.fog_occ_thresh.len() != MAP_TILES {
                self.fog_occ_thresh.resize(MAP_TILES, 0);
            }
            for idx in 0..MAP_TILES {
                let tt = s.tile_type[idx];
                let tp = &TERRAIN_PROPS[tt as usize];
                let opt_h = if tt == TERRAIN_BUILDING {
                    let tb = s.tile_bldg[idx];
                    if tb != BLDG_NONE && (tb as usize) < MAX_BUILDINGS && s.b_active[tb as usize] != 0 {
                        s.b_stories[tb as usize]
                    } else {
                        tp.optical_height
                    }
                } else {
                    tp.optical_height
                };
                let occ_h = s.tile_elev[idx].saturating_add(opt_h);
                self.fog_occ_thresh[idx] = if tp.blocks_vision {
                    occ_h.saturating_add(1)
                } else {
                    occ_h
                };
            }
            self.fog_occ_map = s.map_id;
            self.fog_occ_ver = s.terrain_ver;
            self.fog_occ_bldg_cnt = s.bldg_count;
        }

        // Demote previous live vision -> Explored Memory (1) (SIMD auto-vectorized ~3us!)
        for v in &mut self.fog_vis {
            if *v == 2 {
                *v = 1;
            }
        }

        let mut d_x0 = self.fog_dirty_x0;
        let mut d_x1 = self.fog_dirty_x1;
        let mut d_y0 = self.fog_dirty_y0;
        let mut d_y1 = self.fog_dirty_y1;
        let mut expand_dirty = |cx: i32, cy: i32, r: i32| {
            let x0 = (cx - r - 1).clamp(0, MAP_W as i32 - 1) as usize;
            let x1 = (cx + r + 1).clamp(0, MAP_W as i32 - 1) as usize;
            let y0 = (cy - r - 1).clamp(0, MAP_H as i32 - 1) as usize;
            let y1 = (cy + r + 1).clamp(0, MAP_H as i32 - 1) as usize;
            d_x0 = d_x0.min(x0);
            d_x1 = d_x1.max(x1);
            d_y0 = d_y0.min(y0);
            d_y1 = d_y1.max(y1);
        };

        // Passive home-base sensor perimeter around friendly-controlled sectors
        for (k, sec) in s.map_spec().sectors.iter().enumerate() {
            if s.sec_owner[k] == 0 {
                let r = (sec.radius_tiles + 2).min(16);
                let r2 = r * r;
                expand_dirty(sec.x_tiles, sec.y_tiles, r);
                for dy in -r..=r {
                    let ty = sec.y_tiles + dy;
                    if ty < 0 || ty >= MAP_H as i32 { continue; }
                    let row = (ty as usize) * MAP_W;
                    let dy2 = dy * dy;
                    for dx in -r..=r {
                        let tx = sec.x_tiles + dx;
                        if tx < 0 || tx >= MAP_W as i32 { continue; }
                        if dx * dx + dy2 <= r2 {
                            self.fog_vis[row + (tx as usize)] = 2;
                        }
                    }
                }
            }
        }

        // Generation-stamped smoke occlusion tile mask (zero full-map clear cost per frame!)
        let has_smoke = s.smoke_alive > 0;
        let smoke_gen = if has_smoke {
            self.fog_smoke_gen = self.fog_smoke_gen.wrapping_add(1);
            if self.fog_smoke_gen == 0 {
                self.fog_smoke_gen_map.fill(0);
                self.fog_smoke_gen = 1;
            }
            let sgen = self.fog_smoke_gen;
            for k in 0..MAX_SMOKES {
                if s.s_active[k] == 0 { continue; }
                let sx = s.s_x[k] >> FP_SHIFT;
                let sy = s.s_y[k] >> FP_SHIFT;
                let r = s.s_radius[k] as i32;
                let r2 = r * r;
                let tx0 = ((sx - r) / TILE_PX).clamp(0, MAP_W as i32 - 1);
                let tx1 = ((sx + r) / TILE_PX).clamp(0, MAP_W as i32 - 1);
                let ty0 = ((sy - r) / TILE_PX).clamp(0, MAP_H as i32 - 1);
                let ty1 = ((sy + r) / TILE_PX).clamp(0, MAP_H as i32 - 1);
                for ty in ty0..=ty1 {
                    let pdy = (ty * TILE_PX + 8) - sy;
                    let pdy2 = pdy * pdy;
                    let row = (ty as usize) * MAP_W;
                    for tx in tx0..=tx1 {
                        let pdx = (tx * TILE_PX + 8) - sx;
                        if pdx * pdx + pdy2 <= r2 {
                            self.fog_smoke_gen_map[row + tx as usize] = sgen;
                        }
                    }
                }
            }
            sgen
        } else {
            0
        };

        #[derive(Clone, Copy)]
        struct FogObserver {
            ox_px: i32,
            oy_px: i32,
            otx: i32,
            oty: i32,
            obs_el: u8,
            obs_bldg: i16,
            is_air: bool,
            r_tiles: i32,
            r_px_sq: i32,
        }

        // Collect & deduplicate friendly observers (stacked squads/garrisons within 4px merge to max vision!)
        let mut observers: Vec<FogObserver> = Vec::with_capacity(64);
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_team[i] != 0 || s.u_state[i] == STATE_EMBARKED { continue; }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let ox_px = s.u_x[i] >> FP_SHIFT;
            let oy_px = s.u_y[i] >> FP_SHIFT;
            let obs_el = Simulation::unit_optical_elev(s, i);
            let obs_bldg = s.u_garrison_bldg[i];
            let vis_r = Simulation::unit_vision_radius_px(s, i);
            if vis_r <= 0 { continue; }

            let otx = (ox_px / TILE_PX).clamp(0, MAP_W as i32 - 1);
            let oty = (oy_px / TILE_PX).clamp(0, MAP_H as i32 - 1);
            let r_tiles = (vis_r + TILE_PX) / TILE_PX + 1;
            let r_px_sq = vis_r * vis_r;
            expand_dirty(otx, oty, r_tiles);

            let mut merged = false;
            for obs in &mut observers {
                if obs.obs_bldg == obs_bldg
                    && obs.is_air == def.is_air
                    && (obs.ox_px >> 2) == (ox_px >> 2)
                    && (obs.oy_px >> 2) == (oy_px >> 2)
                {
                    if obs_el >= obs.obs_el && r_px_sq >= obs.r_px_sq {
                        obs.obs_el = obs_el;
                        obs.r_tiles = r_tiles;
                        obs.r_px_sq = r_px_sq;
                        merged = true;
                        break;
                    } else if obs.obs_el >= obs_el && obs.r_px_sq >= r_px_sq {
                        merged = true;
                        break;
                    }
                }
            }
            if !merged {
                observers.push(FogObserver {
                    ox_px,
                    oy_px,
                    otx,
                    oty,
                    obs_el,
                    obs_bldg,
                    is_air: def.is_air,
                    r_tiles,
                    r_px_sq,
                });
            }
        }

        const OCTANTS: [(i32, i32, i32, i32); 8] = [
            ( 1,  0,  0,  1),
            ( 0,  1,  1,  0),
            ( 0, -1,  1,  0),
            (-1,  0,  0,  1),
            (-1,  0,  0, -1),
            ( 0, -1, -1,  0),
            ( 0,  1, -1,  0),
            ( 1,  0,  0, -1),
        ];

        #[allow(clippy::too_many_arguments)]
        fn cast_light_octant(
            fog_vis: &[AtomicU8],
            tile_bldg: &[u16],
            occ_thresh: &[u8],
            smoke_gen_map: &[u16],
            smoke_gen: u16,
            ox_px: i32,
            oy_px: i32,
            otx: i32,
            oty: i32,
            obs_el: u8,
            obs_bldg: i16,
            is_air: bool,
            r_tiles: i32,
            r_px_sq: i32,
            start_row: i32,
            mut start_slope: f32,
            end_slope: f32,
            xx: i32,
            xy: i32,
            yx: i32,
            yy: i32,
        ) {
            if start_slope < end_slope {
                return;
            }
            let has_smoke = smoke_gen != 0;
            let has_own_bldg = obs_bldg >= 0;
            let mut next_start_slope = start_slope;
            for row in start_row..=r_tiles {
                let dy = -row;
                let dy_f = dy as f32;
                let dy_p = dy_f + 0.5;
                let dy_m = dy_f - 0.5;
                let inv_dy_p = 1.0f32 / dy_p;
                let inv_dy_m = 1.0f32 / dy_m;
                // Jump straight to the first dx in the wedge (skips wasted outer-wedge columns!)
                let dx_start = ((start_slope * dy_m - 0.5).floor() as i32 - 1).clamp(-row, 0);
                let mut blocked = false;
                let mut tx = otx + dx_start * xx + dy * xy;
                let mut ty = oty + dx_start * yx + dy * yy;
                for dx in dx_start..=0 {
                    let dx_f = dx as f32;
                    let l_slope = (dx_f - 0.5) * inv_dy_p;
                    let r_slope = (dx_f + 0.5) * inv_dy_m;
                    if start_slope < r_slope {
                        tx += xx;
                        ty += yx;
                        continue;
                    }
                    if end_slope > l_slope {
                        break;
                    }
                    if tx >= 0 && tx < MAP_W as i32 && ty >= 0 && ty < MAP_H as i32 {
                        let idx = (ty as usize) * MAP_W + (tx as usize);
                        let pdx = (tx * TILE_PX + 8) - ox_px;
                        let pdy = (ty * TILE_PX + 8) - oy_px;
                        if pdx * pdx + pdy * pdy <= r_px_sq && fog_vis[idx].load(Ordering::Relaxed) != 2 {
                            fog_vis[idx].store(2, Ordering::Relaxed);
                        }

                        let mut opaque = has_smoke && smoke_gen_map[idx] == smoke_gen;
                        if !opaque
                            && !is_air
                            && obs_el < occ_thresh[idx]
                            && (!has_own_bldg || (tile_bldg[idx] as i16) != obs_bldg)
                        {
                            opaque = true;
                        }

                        if blocked {
                            if opaque {
                                next_start_slope = r_slope;
                            } else {
                                blocked = false;
                                start_slope = next_start_slope;
                            }
                        } else if opaque && row < r_tiles {
                            blocked = true;
                            cast_light_octant(
                                fog_vis, tile_bldg, occ_thresh, smoke_gen_map, smoke_gen,
                                ox_px, oy_px, otx, oty, obs_el, obs_bldg, is_air,
                                r_tiles, r_px_sq, row + 1, start_slope, l_slope,
                                xx, xy, yx, yy,
                            );
                            next_start_slope = r_slope;
                        }
                    }
                    tx += xx;
                    ty += yx;
                }
                if blocked {
                    break;
                }
            }
        }

        // Exact 8-Octant Recursive Shadowcasting in parallel across all observers (100% solid radius, ZERO petals!)
        let vis_atomic: &[AtomicU8] = AtomicU8::from_mut_slice(&mut self.fog_vis);
        let tile_bldg = &s.tile_bldg;
        let occ_thresh = &self.fog_occ_thresh;
        let smoke_map = &self.fog_smoke_gen_map;
        let cast_observer = |obs: &FogObserver| {
            let oidx = (obs.oty as usize) * MAP_W + (obs.otx as usize);
            if vis_atomic[oidx].load(Ordering::Relaxed) != 2 {
                vis_atomic[oidx].store(2, Ordering::Relaxed);
            }
            if obs.is_air && smoke_gen == 0 {
                let ty0 = (obs.oty - obs.r_tiles).max(0);
                let ty1 = (obs.oty + obs.r_tiles).min(MAP_H as i32 - 1);
                let tx0 = (obs.otx - obs.r_tiles).max(0);
                let tx1 = (obs.otx + obs.r_tiles).min(MAP_W as i32 - 1);
                for ty in ty0..=ty1 {
                    let pdy = (ty * TILE_PX + 8) - obs.oy_px;
                    let pdy2 = pdy * pdy;
                    let row = (ty as usize) * MAP_W;
                    for tx in tx0..=tx1 {
                        let pdx = (tx * TILE_PX + 8) - obs.ox_px;
                        if pdx * pdx + pdy2 <= obs.r_px_sq {
                            let idx = row + tx as usize;
                            if vis_atomic[idx].load(Ordering::Relaxed) != 2 {
                                vis_atomic[idx].store(2, Ordering::Relaxed);
                            }
                        }
                    }
                }
                return;
            }
            for &(xx, xy, yx, yy) in &OCTANTS {
                cast_light_octant(
                    vis_atomic, tile_bldg, occ_thresh, smoke_map, smoke_gen,
                    obs.ox_px, obs.oy_px, obs.otx, obs.oty,
                    obs.obs_el, obs.obs_bldg, obs.is_air,
                    obs.r_tiles, obs.r_px_sq,
                    1, 1.0, 0.0, xx, xy, yx, yy,
                );
            }
        };

        if observers.len() >= 6 {
            let n_obs = observers.len();
            let chunks = n_obs.div_ceil(4);
            let obs_slice = &observers;
            RenderPool::global().parallel_for(chunks, move |ci| {
                let i0 = ci * 4;
                let i1 = (i0 + 4).min(n_obs);
                for obs in &obs_slice[i0..i1] {
                    cast_observer(obs);
                }
            });
        } else {
            for obs in &observers {
                cast_observer(obs);
            }
        }

        self.fog_dirty_x0 = d_x0;
        self.fog_dirty_x1 = d_x1;
        self.fog_dirty_y0 = d_y0;
        self.fog_dirty_y1 = d_y1;

        // Pure-integer fixed-point (0..=256) temporal blend + exact separable [1,2,1] 3x3 binomial blur
        // strictly inside the dirty bounding box (zero floats, SIMD auto-vectorized!)
        if d_x0 <= d_x1 && d_y0 <= d_y1 {
            let snap_now = instant || s.tick <= 1;
            if snap_now {
                for ty in d_y0..=d_y1 {
                    let row = ty * MAP_W;
                    let vrow = &self.fog_vis[(row + d_x0)..=(row + d_x1)];
                    let srow = &mut self.fog_smooth[(row + d_x0)..=(row + d_x1)];
                    for (dst, &v) in srow.iter_mut().zip(vrow.iter()) {
                        *dst = match v {
                            2 => 256,
                            1 => 133,
                            _ => 64,
                        };
                    }
                }
            } else {
                for ty in d_y0..=d_y1 {
                    let row = ty * MAP_W;
                    let vrow = &self.fog_vis[(row + d_x0)..=(row + d_x1)];
                    let srow = &mut self.fog_smooth[(row + d_x0)..=(row + d_x1)];
                    for (dst, &v) in srow.iter_mut().zip(vrow.iter()) {
                        let tgt: u16 = match v {
                            2 => 256,
                            1 => 133,
                            _ => 64,
                        };
                        let cur = *dst;
                        if cur == tgt {
                            continue;
                        }
                        if cur.abs_diff(tgt) <= 1 {
                            *dst = tgt;
                        } else {
                            *dst = (((cur as u32) * 133 + (tgt as u32) * 123 + 128) >> 8) as u16;
                        }
                    }
                }
            }

            // Separable Pass 1: Horizontal [1, 2, 1] into `fog_h_scratch` (exact unshifted sum!)
            let hy0 = d_y0.saturating_sub(1);
            let hy1 = (d_y1 + 1).min(MAP_H - 1);
            let hx0_in = d_x0.max(1);
            let hx1_in = d_x1.min(MAP_W - 2);
            for ty in hy0..=hy1 {
                let row = ty * MAP_W;
                let src = &self.fog_smooth[row..(row + MAP_W)];
                let hdst = &mut self.fog_h_scratch[row..(row + MAP_W)];
                if d_x0 == 0 {
                    hdst[0] = src[0] * 3 + src[1];
                }
                if hx0_in <= hx1_in {
                    for x in hx0_in..=hx1_in {
                        hdst[x] = src[x - 1] + (src[x] << 1) + src[x + 1];
                    }
                }
                if d_x1 == MAP_W - 1 {
                    hdst[MAP_W - 1] = src[MAP_W - 2] + src[MAP_W - 1] * 3;
                }
            }

            // Separable Pass 2: Vertical [1, 2, 1] >> 4 into `fog_blur` (100% identical to 3x3 weighted kernel!)
            for ty in d_y0..=d_y1 {
                let r_u = ty.saturating_sub(1) * MAP_W;
                let r_c = ty * MAP_W;
                let r_d = (ty + 1).min(MAP_H - 1) * MAP_W;
                let hu = &self.fog_h_scratch[(r_u + d_x0)..=(r_u + d_x1)];
                let hc = &self.fog_h_scratch[(r_c + d_x0)..=(r_c + d_x1)];
                let hd = &self.fog_h_scratch[(r_d + d_x0)..=(r_d + d_x1)];
                let out = &mut self.fog_blur[(r_c + d_x0)..=(r_c + d_x1)];
                for i in 0..out.len() {
                    let sum = (hu[i] as u32) + ((hc[i] as u32) << 1) + (hd[i] as u32);
                    out[i] = ((sum + 8) >> 4).clamp(62, 256) as u16;
                }
            }
        }
        self.fog_last_tick = s.tick;
        self.fog_last_map = s.map_id;
        self.fog_last_ver = s.terrain_ver;
    }

    /// Persistent-Pool Tile-Run-Skipping SWAR 2x2 Bilinear DDA Isometric Fog of War Shroud Pass!
    /// - Analytic `[px0..px1]` scanline clipping (ZERO per-pixel bounds checks!)
    /// - Tile-run jumping: O(1) zero-DRAM-touch skip on uniform visible tiles (`v >= 253`),
    ///   AVX2-vectorizable SWAR loop on uniform shroud/memory tiles, bilinear SWAR ONLY on edges!
    /// - Hoisted sparse 32px grid dots (touches only 1/1024th of pixels!)
    fn apply_fog_overlay(&mut self) {
        let fw = self.fb_w;
        let lay = self.layout;
        let zoom = self.zoom;
        let inv_z = 1.0 / zoom;
        let d_world_fp = (0.5 * inv_z * 65536.0).round().max(1.0) as i32;
        let d_i64 = d_world_fp as i64;
        let d_u32 = d_world_fp as u32;
        let inv_d_fp = (1u64 << 32) / (d_u32 as u64);
        let view_h = lay.view_h as usize;
        let map_y0 = lay.map_y0 as usize;
        let cam_x = self.cam_x;
        let cam_y = self.cam_y;
        let fog_blur = &self.fog_blur;
        let fog_strips = if fw * view_h >= 250_000 { 16 } else { 1 };
        const MAP_W_FP: i64 = (MAP_W as i64) << 20;
        const MAP_H_FP: i64 = (MAP_H as i64) << 20;

        parallel_strips(&mut self.fb, fw, map_y0, map_y0 + view_h, fog_strips, |strip, sy0, sy1| {
            let dx0 = cam_x - (ISO_ORIGIN_X as f32);
            let fw_i64 = fw as i64;

            for sy in sy0..sy1 {
                let vy = sy - map_y0;
                let iy = cam_y + (vy as f32) * inv_z;
                let dy0 = iy - (ISO_ORIGIN_Y as f32);
                let wx_fp0 = ((dy0 + dx0 * 0.5) * 65536.0).round() as i64;
                let wy_fp0 = ((dy0 - dx0 * 0.5) * 65536.0).round() as i64;

                // Exact analytic clip for `0 <= wx_fp0 + px*d < MAP_W_FP` and `0 <= wy_fp0 - px*d < MAP_H_FP`
                if wx_fp0 >= MAP_W_FP || wy_fp0 < 0 {
                    continue;
                }
                let lo_x = if wx_fp0 < 0 { (-wx_fp0 + d_i64 - 1) / d_i64 } else { 0 };
                let hi_x = ((MAP_W_FP - 1 - wx_fp0) / d_i64) + 1;
                let lo_y = if wy_fp0 >= MAP_H_FP { ((wy_fp0 - MAP_H_FP) / d_i64) + 1 } else { 0 };
                let hi_y = (wy_fp0 / d_i64) + 1;
                let px0 = lo_x.max(lo_y).max(0) as usize;
                let px1 = hi_x.min(hi_y).min(fw_i64).max(0) as usize;
                if px0 >= px1 {
                    continue;
                }

                let drow = (sy - sy0) * fw;
                let row_slice = &mut strip[drow..(drow + fw)];

                let mut px = px0;
                let mut wx_fp = (wx_fp0 + (px0 as i64) * d_i64) as i32;
                let mut wy_fp = (wy_fp0 - (px0 as i64) * d_i64) as i32;

                while px < px1 {
                    let tx0 = (wx_fp >> 20) as usize;
                    let ty0 = (wy_fp >> 20) as usize;
                    let rem_x = (((tx0 as i32 + 1) << 20) - 1 - wx_fp) as u32;
                    let rem_y = (wy_fp - ((ty0 as i32) << 20)) as u32;
                    let steps = (((rem_x.min(rem_y) as u64) * inv_d_fp) >> 32) as usize + 1;
                    let run_end = (px + steps).min(px1);
                    let run_len = run_end - px;

                    let tx1 = (tx0 + 1).min(MAP_W - 1);
                    let ty1 = (ty0 + 1).min(MAP_H - 1);
                    let r0 = ty0 * MAP_W;
                    let r1 = ty1 * MAP_W;
                    let v00 = fog_blur[r0 + tx0] as u32;
                    let v10 = fog_blur[r0 + tx1] as u32;
                    let v01 = fog_blur[r1 + tx0] as u32;
                    let v11 = fog_blur[r1 + tx1] as u32;

                    if v00 == v10 && v00 == v01 && v00 == v11 {
                        if v00 < 253 {
                            // Uniform shroud or explored memory: tight SIMD-vectorizable SWAR run!
                            let vis = v00;
                            let inv = 256 - vis;
                            let fog_rb = 0x0004_0012 * inv;
                            let fog_g = 0x0000_0800 * inv;
                            for dst in &mut row_slice[px..run_end] {
                                let d = *dst;
                                let rb = (((d & 0x00FF_00FF) * vis + fog_rb) >> 8) & 0x00FF_00FF;
                                let g = (((d & 0x0000_FF00) * vis + fog_g) >> 8) & 0x0000_FF00;
                                *dst = rb | g;
                            }
                        }
                        // If v00 >= 253: ZERO framebuffer reads or writes for the entire lit tile run!
                        wx_fp += (run_len as i32) * d_world_fp;
                        wy_fp -= (run_len as i32) * d_world_fp;
                        px = run_end;
                    } else {
                        // Boundary transition tile: corners stay in registers for the whole run!
                        for dst in &mut row_slice[px..run_end] {
                            let fx = ((wx_fp >> 16) & 15) as u32;
                            let fy = ((wy_fp >> 16) & 15) as u32;
                            wx_fp += d_world_fp;
                            wy_fp -= d_world_fp;
                            let ifx = 16 - fx;
                            let ify = 16 - fy;
                            let vis = ((v00 * ifx + v10 * fx) * ify + (v01 * ifx + v11 * fx) * fy) >> 8;
                            if vis >= 253 {
                                continue;
                            }
                            let inv = 256 - vis;
                            let d = *dst;
                            let rb = (((d & 0x00FF_00FF) * vis + 0x0004_0012 * inv) >> 8) & 0x00FF_00FF;
                            let g = (((d & 0x0000_FF00) * vis + 0x0000_0800 * inv) >> 8) & 0x0000_FF00;
                            *dst = rb | g;
                        }
                        px = run_end;
                    }
                }

                // Sparse 32px deep-shroud tactical grid dot (only on 1/32 rows x 1/32 cols = 1/1024 pixels!)
                if (sy & 31) == 0 {
                    let mut gpx = (px0 + 31) & !31;
                    while gpx < px1 {
                        let gwx = (wx_fp0 + (gpx as i64) * d_i64) as i32;
                        let gwy = (wy_fp0 - (gpx as i64) * d_i64) as i32;
                        let tx = (gwx >> 20) as usize;
                        let ty = (gwy >> 20) as usize;
                        if fog_blur[ty * MAP_W + tx] < 80 {
                            row_slice[gpx] = blend_add(row_slice[gpx], 0x16304a, 95);
                        }
                        gpx += 32;
                    }
                }
            }
        });
    }

    /// Query 3-state Fog of War visibility (`0=Unexplored`, `1=Memory`, `2=Live`) at a world pixel!
    #[inline(always)]
    fn world_fog_vis(&self, wx: i32, wy: i32) -> u8 {
        if !self.fog_of_war {
            return 2;
        }
        let tx = (wx / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
        let ty = (wy / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
        self.fog_vis[ty * MAP_W + tx]
    }

    /// Determine Fog-of-War visibility tier (`0=Unexplored`, `1=Memory`, `2=Live`) for a smoke cloud
    /// by probing its center + 8 perimeter points at `r + 16px` so smoke never self-culls!
    fn smoke_fog_tier(&self, wx: i32, wy: i32, r: i32) -> u8 {
        if !self.fog_of_war {
            return 2;
        }
        let mut best = 0u8;
        let probe_r = r + 16;
        let diag = (probe_r * 707) / 1000;
        let probes = [
            (0, 0),
            (probe_r, 0), (-probe_r, 0), (0, probe_r), (0, -probe_r),
            (diag, diag), (-diag, diag), (diag, -diag), (-diag, -diag),
        ];
        for &(ox, oy) in &probes {
            let ptx = ((wx + ox) / TILE_PX).clamp(0, MAP_W as i32 - 1) as usize;
            let pty = ((wy + oy) / TILE_PX).clamp(0, MAP_H as i32 - 1) as usize;
            let v = self.fog_vis[pty * MAP_W + ptx];
            if v > best { best = v; }
            if best == 2 { break; }
        }
        best
    }

    /// Dynamic Blade Runner Tech-Noir Ground Lighting Pass:
    ///   1. Neon billboard & sodium-vapor streetlamp reflection pools cast onto rain-slicked roads
    ///   2. Sweeping volumetric warm sodium-amber headlight beams ahead of Striders, IFVs & Supply Rigs
    ///   3. Brief wet-asphalt reflection glints beneath active muzzle beams & explosions!
    fn draw_blade_runner_ground_lights(&mut self, s: &SimState) {
        if self.zoom < 0.45 { return; }
        let fw = self.fb_w as i32;
        let lay = self.layout;
        let pad = (90.0 * self.zoom).round() as i32;

        // 1. Urban Neon Storefront Spill Pools (ONLY in genuine dense urban cores >= 2 neighbor buildings within 9t!)
        if self.zoom >= 0.75 {
            let nb = (s.bldg_count as usize).min(MAX_BUILDINGS);
            for b in 0..nb {
                if s.b_active[b] == 0 { continue; }
                let var = s.b_variant[b];
                let (col, rad, alpha) = match var {
                    BVAR_COMMERCIAL => (if (b & 1) == 0 { 0xf43f7e } else { 0x22e5e5 }, 36, 36),
                    BVAR_ARCOLOGY if s.b_stories[b] >= 3 => (0x22e5e5, 40, 32),
                    BVAR_HYDROPONIC => (0x22e5a8, 32, 32),
                    BVAR_FACTORY => (0xd97324, 30, 28),
                    BVAR_TENEMENT if (b % 3) == 0 => (0xd97324, 26, 26),
                    _ => continue,
                };
                let bcx = s.b_x[b] as i32 + s.b_w[b] as i32 / 2;
                let bcy = s.b_y[b] as i32 + s.b_h[b] as i32 / 2;
                let mut near_peers = 0usize;
                for o in 0..nb {
                    if o == b || s.b_active[o] == 0 { continue; }
                    let ox = s.b_x[o] as i32 + s.b_w[o] as i32 / 2;
                    let oy = s.b_y[o] as i32 + s.b_h[o] as i32 / 2;
                    if (bcx - ox).abs() <= 9 && (bcy - oy).abs() <= 9 {
                        near_peers += 1;
                        if near_peers >= 2 { break; }
                    }
                }
                if near_peers < 2 { continue; }
                // Anchor pool slightly forward (+X, +Y) onto the rain-wet avenue in front of the facade!
                let wx = (s.b_x[b] as i32 + s.b_w[b] as i32) * TILE_PX + 2;
                let wy = (s.b_y[b] as i32 + s.b_h[b] as i32) * TILE_PX + 2;
                if self.fog_of_war && self.world_fog_vis(wx, wy) == 0 { continue; }
                let ez = elev_z_px(s.building_base_elev(b));
                let (sx, sy) = self.world3_to_fb(wx, wy, ez);
                if sx < -pad || sx > fw + pad || sy < lay.map_y0 - pad || sy > lay.map_y1 + pad {
                    continue;
                }
                self.draw_iso_world_circle_add(wx, wy, ez, rad, col, alpha);
            }
        }

        // 2. Volumetric Warm Sodium-Amber Headlight Cones for Armored Walkers, IFVs, APCs & Supply Rigs!
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_state[i] == STATE_EMBARKED { continue; }
            if self.fog_of_war && s.u_team[i] == 1 && (s.u_spotted[i] & 1) == 0 { continue; }
            let ut = s.u_type[i];
            if !matches!(ut, UTYPE_WALKER | UTYPE_IFV | UTYPE_APC | UTYPE_SUPPLY) { continue; }

            let (wx_f, wy_f) = self.unit_interp_world(s, i);
            let wx = wx_f.round() as i32;
            let wy = wy_f.round() as i32;
            let ez = world_elev_z(s, wx, wy);
            let (sx, sy) = self.world3_to_fb(wx, wy, ez);
            if sx < -pad * 2 || sx > fw + pad * 2 || sy < lay.map_y0 - pad * 2 || sy > lay.map_y1 + pad * 2 {
                continue;
            }

            let h256 = if ut == UTYPE_WALKER { s.u_turret_heading[i] } else { s.u_heading[i] };
            let beam_len = match ut {
                UTYPE_WALKER => 68,
                UTYPE_IFV | UTYPE_APC => 60,
                _ => 48,
            };
            let spread = 18i16; // ~25 deg conical headlight spread
            let ca = cos_256(h256) as i32;
            let sa = sin_256(h256) as i32;
            let ox = wx + ((ca * 10) >> 8);
            let oy = wy + ((sa * 10) >> 8);
            let p0 = self.world3_to_fb(ox, oy, ez + 2);

            let a_l = ((h256 as i32 - spread as i32) & 255) as i16;
            let a_r = ((h256 as i32 + spread as i32) & 255) as i16;
            let p1 = self.world3_to_fb(
                ox + ((cos_256(a_l) as i32 * beam_len) >> 8),
                oy + ((sin_256(a_l) as i32 * beam_len) >> 8),
                ez,
            );
            let p2 = self.world3_to_fb(
                ox + ((cos_256(a_r) as i32 * beam_len) >> 8),
                oy + ((sin_256(a_r) as i32 * beam_len) >> 8),
                ez,
            );
            // Outer warm sodium-amber wash + tighter bright inner core!
            self.fill_triangle_add_beam(p0, p1, p2, 0xd97324, 52);
            let a_li = ((h256 as i32 - 8) & 255) as i16;
            let a_ri = ((h256 as i32 + 8) & 255) as i16;
            let pi1 = self.world3_to_fb(
                ox + ((cos_256(a_li) as i32 * (beam_len * 3 / 4)) >> 8),
                oy + ((sin_256(a_li) as i32 * (beam_len * 3 / 4)) >> 8),
                ez,
            );
            let pi2 = self.world3_to_fb(
                ox + ((cos_256(a_ri) as i32 * (beam_len * 3 / 4)) >> 8),
                oy + ((sin_256(a_ri) as i32 * (beam_len * 3 / 4)) >> 8),
                ez,
            );
            self.fill_triangle_add_beam(p0, pi1, pi2, 0xf9bc56, 48);
        }

        // 3. Dynamic Combat Wet-Asphalt Reflections beneath Muzzle Beams (strictly FOW-gated!)
        for bi in 0..self.beams.len() {
            let b = &self.beams[bi];
            if self.fog_of_war && self.world_fog_vis(b.wx0, b.wy0) < 2 { continue; }
            let ez = world_elev_z(s, b.wx0, b.wy0);
            let a = ((b.life as u32) * 58) / (b.max_life.max(1) as u32);
            self.draw_iso_world_circle_add(b.wx0, b.wy0, ez, 24, b.col, a);
        }
    }

    /// Lightweight deterministic Blade Runner diagonal acid-rain streak pass!
    /// Fast O(180 streaks) integer loop (~50 us), adds rich rainy night motion without hurting clarity.
    /// Live 2:1 Isometric Concentric Rain Ripples on Water Surfaces (strictly when `self.rain_fx` is ON!):
    ///   - Biome-matched specular highlight + subtle dark liquid trough (sludge amber / toxic chartreuse / rust ochre)
    ///   - Directional upper-left sunlight crescent modulation + micro-droplet splash glint on impact
    ///   - Dual expanding concentric waves with natural wave deceleration + per-cycle re-jittered drop positions
    ///   - Strictly masked to open interior `TERRAIN_WATER` (ZERO bleed onto dry banks, bridges, or FOW shroud!)
    fn draw_rain_water_ripples(&mut self, s: &SimState) {
        let fw = self.fb_w;
        let fw_i = fw as i32;
        let lay = self.layout;
        let my0 = lay.map_y0;
        let my1 = lay.map_y1;
        let zoom = self.zoom;
        if fw == 0 || my1 <= my0 || zoom < 0.42 {
            return;
        }

        // Compute visible tile bounds from the 4 viewport corners in O(1)
        let fb_to_world_raw = |fx: i32, fy: i32| -> (i32, i32) {
            let ix = (self.cam_x + (fx as f32) / zoom).round() as i32;
            let iy = (self.cam_y + ((fy - my0) as f32) / zoom).round() as i32;
            iso_to_world(ix, iy)
        };
        let (c0x, c0y) = fb_to_world_raw(-32, my0 - 32);
        let (c1x, c1y) = fb_to_world_raw(fw_i + 32, my0 - 32);
        let (c2x, c2y) = fb_to_world_raw(-32, my1 + 32);
        let (c3x, c3y) = fb_to_world_raw(fw_i + 32, my1 + 32);
        let min_tx = ((c0x.min(c1x).min(c2x).min(c3x) / TILE_PX) - 2).clamp(2, MAP_W as i32 - 3) as usize;
        let max_tx = ((c0x.max(c1x).max(c2x).max(c3x) / TILE_PX) + 2).clamp(2, MAP_W as i32 - 3) as usize;
        let min_ty = ((c0y.min(c1y).min(c2y).min(c3y) / TILE_PX) - 2).clamp(2, MAP_H as i32 - 3) as usize;
        let max_ty = ((c0y.max(c1y).max(c2y).max(c3y) / TILE_PX) + 2).clamp(2, MAP_H as i32 - 3) as usize;

        // Biome-matched water ripple palette: (primary crest, secondary ring, dark trough, impact glint)
        let (crest_col, inner_col, trough_col, glint_col): (u32, u32, u32, u32) = match (s.map_id as usize) % NUM_MAPS {
            0 => (0xbda68a, 0x8d7a64, 0x16110d, 0xebd8bc), // Map 0: Industrial brown sludge & oil-sheen river
            1 => (0x9bb868, 0x627d40, 0x0b1407, 0xcfe498), // Map 1: Toxic dark-green chemical ponds & stream
            _ => (0xd8906e, 0x9c5e44, 0x1c0b07, 0xf4bea0), // Map 2: Deep iron-oxide rust canyon river
        };

        let rain_hash = |x: i32, y: i32, salt: u32| -> u32 {
            let mut v = (x as u32)
                .wrapping_mul(374_761_393)
                .wrapping_add((y as u32).wrapping_mul(668_265_263))
                .wrapping_add(salt.wrapping_mul(1_442_695_041));
            v = (v ^ (v >> 13)).wrapping_mul(1_274_126_177);
            v ^ (v >> 16)
        };

        let time_f = self.rain_clock;
        let zoom_fade = ((zoom - 0.42) / 0.40).clamp(0.35, 1.0);

        for ty in min_ty..=max_ty {
            let row = ty * MAP_W;
            let row_u = (ty - 1) * MAP_W;
            let row_d = (ty + 1) * MAP_W;
            for tx in min_tx..=max_tx {
                let idx = row + tx;
                if s.tile_type[idx] != TERRAIN_WATER {
                    continue;
                }
                // Strictly skip any tile bordering a bridge road (`TERRAIN_ROAD`) or land bank!
                let t_w = s.tile_type[row + tx - 1];
                let t_e = s.tile_type[row + tx + 1];
                let t_n = s.tile_type[row_u + tx];
                let t_s = s.tile_type[row_d + tx];
                let all4_water = t_w == TERRAIN_WATER && t_e == TERRAIN_WATER && t_n == TERRAIN_WATER && t_s == TERRAIN_WATER;
                if !all4_water {
                    // Allow tighter ripples on narrow 3-tile channels ONLY if zero 8-neighbor is a road/bridge
                    // and at least 3 cardinal neighbors are water/ford!
                    let card_w = (t_w == TERRAIN_WATER || t_w == TERRAIN_FORD) as u8
                        + (t_e == TERRAIN_WATER || t_e == TERRAIN_FORD) as u8
                        + (t_n == TERRAIN_WATER || t_n == TERRAIN_FORD) as u8
                        + (t_s == TERRAIN_WATER || t_s == TERRAIN_FORD) as u8;
                    if card_w < 3 {
                        continue;
                    }
                    let near_bridge = t_w == TERRAIN_ROAD || t_e == TERRAIN_ROAD || t_n == TERRAIN_ROAD || t_s == TERRAIN_ROAD
                        || s.tile_type[row_u + tx - 1] == TERRAIN_ROAD || s.tile_type[row_u + tx + 1] == TERRAIN_ROAD
                        || s.tile_type[row_d + tx - 1] == TERRAIN_ROAD || s.tile_type[row_d + tx + 1] == TERRAIN_ROAD;
                    if near_bridge {
                        continue;
                    }
                } else {
                    // Even on 4-water tiles, skip if a diagonal corner touches a bridge parapet
                    if s.tile_type[row_u + tx - 1] == TERRAIN_ROAD || s.tile_type[row_u + tx + 1] == TERRAIN_ROAD
                        || s.tile_type[row_d + tx - 1] == TERRAIN_ROAD || s.tile_type[row_d + tx + 1] == TERRAIN_ROAD
                    {
                        continue;
                    }
                }

                let h = rain_hash(tx as i32, ty as i32, 0x5241_494E);
                if (h % 100) >= 48 {
                    continue; // Natural steady rain cadence without cluttering every tile!
                }
                let per = 56.0 + ((h % 46) as f32);
                let life = 28.0 + (((h >> 6) % 16) as f32);
                let phase = ((h >> 12) % 997) as f32;
                let t_tot = time_f + phase;
                let age = t_tot % per;
                if age >= life {
                    continue;
                }

                // Re-jitter drop landing inside this water tile on EVERY new drop cycle!
                let cyc = (t_tot / per).floor() as i32;
                let h2 = rain_hash((tx as i32).wrapping_add(cyc.wrapping_mul(17)), (ty as i32).wrapping_add(cyc.wrapping_mul(31)), 0x1357);
                let j_span = if all4_water { 10 } else { 4 };
                let wx = (tx as i32) * TILE_PX + 8 + ((h2 as i32).rem_euclid(j_span + 1) - j_span / 2);
                let wy = (ty as i32) * TILE_PX + 8 + (((h2 >> 5) as i32).rem_euclid(j_span + 1) - j_span / 2);
                if self.fog_of_war && self.world_fog_vis(wx, wy) == 0 {
                    continue;
                }

                let ez = elev_z_px(s.tile_elev[idx]);
                let (cx, cy) = self.world3_to_fb(wx, wy, ez);
                if cx < -24 || cx > fw_i + 24 || cy < my0 - 16 || cy > my1 + 16 {
                    continue;
                }

                let u = age / life; // 0.0 -> 1.0
                let ease = 1.0 - (1.0 - u) * (1.0 - u); // Natural liquid wave deceleration
                let max_r_w = if all4_water {
                    6.8 + ((h2 % 48) as f32) * 0.11
                } else {
                    4.2 + ((h2 % 20) as f32) * 0.09
                };
                let rx = (max_r_w * ease * 1.414 * zoom).max(1.2);
                let ry = (rx * 0.5).max(0.75);
                let env = (1.0 - u).powf(1.30) * (u * 8.0).min(1.0) * zoom_fade;
                if env < 0.04 {
                    continue;
                }

                // 1. Crisp 1-2px upward raindrop impact splash glint (`u < 0.16`)
                if u < 0.16 && zoom >= 0.65 {
                    let sp_a = ((1.0 - u / 0.16) * 185.0 * zoom_fade) as u32;
                    let sp_y = cy - if u < 0.08 { 1 } else { 2 };
                    if cx >= 0 && cx < fw_i && sp_y >= my0 && sp_y < my1 && sp_a >= 8 {
                        let p_idx = (sp_y as usize) * fw + (cx as usize);
                        self.fb[p_idx] = blend_alpha(self.fb[p_idx], glint_col, sp_a);
                        if cy >= my0 && cy < my1 {
                            let b_idx = (cy as usize) * fw + (cx as usize);
                            self.fb[b_idx] = blend_alpha(self.fb[b_idx], crest_col, sp_a * 2 / 3);
                        }
                    }
                }

                // 2. Anti-aliased 3D-lit 2:1 isometric elliptical ripple (primary crest + dark trough + secondary inner ring!)
                let bx0 = ((cx as f32 - rx - 1.5).floor() as i32).max(0);
                let bx1 = ((cx as f32 + rx + 1.5).ceil() as i32).min(fw_i - 1);
                let by0 = ((cy as f32 - ry - 1.5).floor() as i32).max(my0);
                let by1 = ((cy as f32 + ry + 1.5).ceil() as i32).min(my1 - 1);
                if bx0 > bx1 || by0 > by1 {
                    continue;
                }

                let inv_rx = 1.0 / rx;
                let has_inner = u > 0.16 && rx >= 4.2;
                let r2 = rx * 0.56;
                let ring_w = (1.10f32).max(0.82 * zoom.min(1.5));
                let inv_rw = 1.0 / ring_w;
                let inv_rw2 = 1.0 / (ring_w * 0.90);
                let base_a = 132.0 * env;
                let inner_a = 74.0 * env * ((u - 0.16) * 5.0).min(1.0);
                let trough_a = 46.0 * env;

                for py in by0..=by1 {
                    let dy = (py - cy) as f32;
                    let dy2_s = dy * 2.0; // Un-foreshorten 2:1 iso Y into radial horizontal-px space!
                    let dy2_sq = dy2_s * dy2_s;
                    let row_off = (py as usize) * fw;
                    for px in bx0..=bx1 {
                        let dx = (px - cx) as f32;
                        let dx_sq = dx * dx;
                        let d = (dx_sq + dy2_sq).sqrt();
                        // Anisotropic screen-space gradient normalization: preserves realistic 2:1 perspective
                        // foreshortening while preventing top/bottom arcs from thinning or shimmering on odd radii!
                        let inv_grad = if d > 0.001 {
                            (d / (dx_sq + 3.2 * dy2_sq).sqrt()).min(1.0)
                        } else {
                            1.0
                        };

                        // Outer sunlit primary ripple crest
                        let dist1 = (d - rx).abs() * inv_grad;
                        if dist1 < ring_w {
                            let cov = 1.0 - dist1 * inv_rw;
                            // Directional NW->SE lighting: upper-left crest catches sunlight, lower-right softer!
                            let lit = (0.64 + 0.36 * ((-dx * 0.65 - dy2_s * 0.65) * inv_rx).clamp(-1.0, 1.0)).clamp(0.34, 1.0);
                            let a = (base_a * cov * lit) as u32;
                            if a >= 4 {
                                let dst = &mut self.fb[row_off + (px as usize)];
                                *dst = blend_alpha(*dst, crest_col, a);
                            }
                        } else {
                            let inward = (rx - d) * inv_grad;
                            if inward > 0.0 && inward < 1.85 {
                                // Subtle dark liquid trough just inside outer wave crest
                                let cov = 1.0 - ((inward - 0.92).abs() / 0.92).min(1.0);
                                let a = (trough_a * cov) as u32;
                                if a >= 4 {
                                    let dst = &mut self.fb[row_off + (px as usize)];
                                    *dst = blend_alpha(*dst, trough_col, a);
                                }
                            }
                        }

                        // Secondary concentric inner harmonic ripple
                        if has_inner {
                            let dist2 = (d - r2).abs() * inv_grad;
                            if dist2 < ring_w * 0.90 {
                                let cov = 1.0 - dist2 * inv_rw2;
                                let a = (inner_a * cov) as u32;
                                if a >= 4 {
                                    let dst = &mut self.fb[row_off + (px as usize)];
                                    *dst = blend_alpha(*dst, inner_col, a);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn draw_acid_rain_pass(&mut self, tick: i32) {
        let fw = self.fb_w as i32;
        let my0 = self.layout.map_y0;
        let my1 = self.layout.map_y1;
        let vh = (my1 - my0).max(1);
        let n_drops = ((fw * vh) / 9200).clamp(80, 220) as u32;
        let cam_ox = (self.cam_x * self.zoom) as i32;
        let cam_oy = (self.cam_y * self.zoom) as i32;

        for k in 0..n_drops {
            let mut h = k.wrapping_mul(374_761_393).wrapping_add(1_442_695_041);
            h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
            let rx = (h & 0xffff) as i32;
            let ry = ((h >> 16) & 0xffff) as i32;
            let spd = 11 + ((k & 3) as i32) * 3;
            let len = 8 + ((k & 3) as i32) * 3;
            let sx = ((rx - cam_ox - tick * (spd / 3)).rem_euclid(fw + 24)) - 12;
            let sy = my0 + ((ry - cam_oy + tick * spd).rem_euclid(vh + 24)) - 12;
            let col = if (k % 7) == 0 { 0x67d8e8 } else { 0x487a96 };
            let alpha = 34 + ((k & 3) * 8);
            self.draw_line_clipped(sx, sy, sx - (len / 3), sy + len, col, alpha, true);
        }
    }

    /// Ground-layer pass for ALL active smoke cast shadows & tactical LOS-footprint rings!
    /// Runs BEFORE buildings, ground units, and ALL volumetric smoke layers so no smoke shadow
    /// can ever draw over another smoke cloud or roof.
    fn draw_volumetric_smoke_shadows(&mut self, s: &SimState) {
        if s.smoke_alive == 0 { return; }
        let fw_i = self.fb_w as i32;
        let my0 = self.layout.map_y0;
        let my1 = self.layout.map_y1;
        for k in 0..MAX_SMOKES {
            if s.s_active[k] == 0 { continue; }
            let wx = s.s_x[k] >> FP_SHIFT;
            let wy = s.s_y[k] >> FP_SHIFT;
            let r = (s.s_radius[k] as i32).max(20);
            let ez = world_elev_z(s, wx, wy);
            let (csx, csy) = self.world3_to_fb(wx, wy, ez);
            let cull = ((r as f32) * 1.8 * self.zoom) as i32 + 24;
            if csx < -cull || csx > fw_i + cull || csy < my0 - cull || csy > my1 + cull { continue; }
            let fog_tier = self.smoke_fog_tier(wx, wy, r);
            if fog_tier == 0 { continue; }
            let ttl = s.s_ttl[k] as i32;
            let is_collapse_soot = r <= 44;
            let max_ttl = if is_collapse_soot { 110 } else { 320 };
            let age = (max_ttl - ttl).max(0);
            let grow = if age < 14 { 0.42 + (age as f32 / 14.0) * 0.58 } else { 1.0 };
            let fade_out = if ttl < 55 { (ttl as f32 / 55.0).clamp(0.0, 1.0) } else { 1.0 };
            let fog_mul = if fog_tier == 1 { 0.56f32 } else { 1.0f32 };
            if fade_out * fog_mul < 0.04 { continue; }

            // Soft feathered ground shadow cast strictly on the terrain plane!
            let sh_r = ((r as f32) * grow * 1.02) as i32;
            self.draw_iso_world_circle_filled(wx + 7, wy + 6, ez, sh_r, 0x04070e, (fade_out * fog_mul * 78.0) as u32);
            self.draw_iso_world_circle_filled(wx + 5, wy + 4, ez, (sh_r * 74) / 100, 0x04070e, (fade_out * fog_mul * 62.0) as u32);

            // Subtle tactical ground dashed ring marking exact LOS-blocking footprint
            if !is_collapse_soot {
                self.draw_iso_world_circle_outline(wx, wy, ez, ((r as f32) * grow) as i32, 0xe2e8f0, (fade_out * fog_mul * 115.0) as u32, true);
            }
        }
    }

    /// Blit a soft-edged, ground-plane projected silhouette shadow derived directly from a unit's
    /// real 3D-baked sprite alpha mask (`O(visible_shadow_px)` using tight `row_bounds`, zero allocs).
    #[allow(clippy::too_many_arguments)]
    fn blit_sprite_shadow(
        fb: &mut [u32],
        fb_w: usize,
        clip_y0: i32,
        clip_y1: i32,
        sp: &Sprite,
        dst_ax: f32,
        dst_ay: f32,
        scale_x: f32,
        scale_y: f32,
        shadow_alpha: u32,
        exclude_baked_shadow: bool,
    ) {
        let sw = sp.w;
        let sh = sp.h;
        if sw == 0 || sh == 0 || fb_w == 0 || scale_x <= 1e-4 || scale_y <= 1e-4 || shadow_alpha < 4 {
            return;
        }
        // Soft overcast penumbra tap radius in source sprite pixels
        let pen_r: i32 = if sw >= 96 { 2 } else { 1 };
        let pad_x = (pen_r as f32 * scale_x).ceil() as i32 + 1;
        let pad_y = (pen_r as f32 * scale_y).ceil() as i32 + 1;

        let x0_f = dst_ax - (sp.anchor_x as f32 + 0.5) * scale_x;
        let y0_f = dst_ay - (sp.anchor_y as f32 + 0.5) * scale_y;
        let x1_f = x0_f + (sw as f32) * scale_x;
        let y1_f = y0_f + (sh as f32) * scale_y;

        let py_start = (y0_f.floor() as i32 - pad_y).max(clip_y0);
        let py_end = (y1_f.ceil() as i32 + pad_y).min(clip_y1);
        let px_start = (x0_f.floor() as i32 - pad_x).max(0);
        let px_end = (x1_f.ceil() as i32 + pad_x).min(fb_w as i32);
        if py_start >= py_end || px_start >= px_end {
            return;
        }

        let inv_sx = 1.0 / scale_x;
        let inv_sy = 1.0 / scale_y;
        let step_x_fp = (65536.0 * inv_sx).round().max(1.0) as i32;
        let step_y_fp = (65536.0 * inv_sy).round().max(1.0) as i32;
        let mut sy_fp = (((py_start as f32 + 0.5 - y0_f) * inv_sy) * 65536.0).round() as i32;
        let max_sx = (sw - 1) as i32;
        let max_sy = (sh - 1) as i32;
        let has_bounds = sp.row_bounds.len() == sh;
        let is_rgba = sp.has_partial_alpha;
        let pixels = &sp.pixels;
        let row_bounds = &sp.row_bounds;
        const SHADOW_RGB: u32 = 0x04070e;

        #[inline(always)]
        fn sample_a(p: u32, is_rgba: bool, excl_sh: bool) -> u32 {
            if is_rgba {
                let a = p >> 24;
                if excl_sh && a < 145 { 0 } else { a }
            } else if (p & OPAQUE_FLAG) == OPAQUE_FLAG {
                255
            } else {
                0
            }
        }

        for py in py_start..py_end {
            let sy_c = sy_fp >> 16;
            sy_fp += step_y_fp;
            if sy_c < -pen_r || sy_c > max_sy + pen_r {
                continue;
            }
            let sy0 = (sy_c - pen_r).clamp(0, max_sy) as usize;
            let sy1 = (sy_c + pen_r).clamp(0, max_sy) as usize;

            let (rx0, rx1) = if has_bounds {
                let (a0, a1) = row_bounds[sy0];
                let (b0, b1) = row_bounds[sy1];
                let (bx0, bx1) = if a0 >= a1 {
                    if b0 >= b1 { continue; }
                    (b0, b1)
                } else if b0 >= b1 {
                    (a0, a1)
                } else {
                    (a0.min(b0), a1.max(b1))
                };
                let ra = ((x0_f + (bx0 as f32) * scale_x).floor() as i32 - pad_x).max(px_start);
                let rb = ((x0_f + (bx1 as f32) * scale_x).ceil() as i32 + pad_x).min(px_end);
                if ra >= rb { continue; }
                (ra, rb)
            } else {
                (px_start, px_end)
            };

            let srow0 = &pixels[(sy0 * sw)..((sy0 + 1) * sw)];
            let srow1 = &pixels[(sy1 * sw)..((sy1 + 1) * sw)];
            let drow = (py as usize) * fb_w;
            let dst_slice = &mut fb[(drow + rx0 as usize)..(drow + rx1 as usize)];
            let mut sx_fp = (((rx0 as f32 + 0.5 - x0_f) * inv_sx) * 65536.0).round() as i32;

            for dst in dst_slice {
                let sx_c = sx_fp >> 16;
                sx_fp += step_x_fp;
                if sx_c < -pen_r || sx_c > max_sx + pen_r {
                    continue;
                }
                let sx0 = (sx_c - pen_r).clamp(0, max_sx) as usize;
                let sx1 = (sx_c + pen_r).clamp(0, max_sx) as usize;
                let cov = (sample_a(srow0[sx0], is_rgba, exclude_baked_shadow)
                    + sample_a(srow0[sx1], is_rgba, exclude_baked_shadow)
                    + sample_a(srow1[sx0], is_rgba, exclude_baked_shadow)
                    + sample_a(srow1[sx1], is_rgba, exclude_baked_shadow))
                    >> 2;
                if cov < 10 {
                    continue;
                }
                let a = (cov * shadow_alpha) >> 8;
                if a >= 4 {
                    *dst = blend_alpha(*dst, SHADOW_RGB, a);
                }
            }
        }
    }

    /// Pass 6d: Ground-layer rendered silhouette shadows for all airborne aircraft & jumping squads.
    /// Drawn strictly ON the terrain plane BEFORE Pass 7 (buildings, trees, walls, ground units),
    /// matching classic 2.5D iso RTS architecture (`Red Alert 2` / `OpenRA` / `Factorio`):
    /// zero floating shadows over rooftops or treelines, naturally masked along building & canopy edges!
    fn draw_air_unit_shadows(&mut self, s: &SimState, tick: i32) {
        let fb_w = self.fb_w;
        let my0 = self.layout.map_y0;
        let my1 = self.layout.map_y1;
        let zoom = self.zoom;
        let cam_x = self.cam_x;
        let cam_y = self.cam_y;

        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_state[i] == STATE_EMBARKED { continue; }
            if self.fog_of_war && s.u_team[i] == 1 && (s.u_spotted[i] & 1) == 0 { continue; }
            let ut = s.u_type[i];
            let def = &UNIT_DEFS[ut as usize];
            let jumping = s.u_state[i] == STATE_JUMPING;
            if !def.is_air && !jumping { continue; }

            let (wx_f, wy_f) = self.unit_interp_world(s, i);
            let lift_f: f32 = if jumping {
                let tot = s.u_action_total[i].max(1) as f32;
                let tn = 1.0 - (s.u_action_timer[i] as f32 / tot);
                (tn * std::f32::consts::PI).sin() * 52.0
            } else {
                const HOVER_WAVE: [f32; 4] = [0.0, 1.0, 2.0, 1.0];
                32.0 + HOVER_WAVE[(((tick + (i as i32) * 3) >> 3) as usize) & 3]
            };

            // Sun-ray ground projection matching NEON ORDER's W-NW lighting -> ESE ground cast (+14px right, +3px down @ lift=32)
            let h_scale = lift_f * (1.0 / 32.0);
            let sh_wx = wx_f + 10.0 * h_scale;
            let sh_wy = wy_f - 4.0 * h_scale;
            let sh_ez = world_elev_z_smooth(s, sh_wx, sh_wy);

            let ix = (sh_wx - sh_wy) + (ISO_ORIGIN_X as f32);
            let iy = (sh_wx + sh_wy) * 0.5 + (ISO_ORIGIN_Y as f32) - sh_ez;
            let dst_ax = (ix - cam_x) * zoom;
            let dst_ay = (my0 as f32) + (iy - cam_y) * zoom;

            let cull = (88.0 * zoom).ceil() + 24.0;
            if dst_ax < -cull || dst_ax > (fb_w as f32) + cull || dst_ay < (my0 as f32) - cull || dst_ay > (my1 as f32) + cull {
                continue;
            }

            let team = s.u_team[i];
            let sheet = self.atlas.unit_sheet(ut);
            let u_zoom = zoom * sheet.render_scale;
            let alt_shrink = (1.0 - (lift_f * 0.0028)).clamp(0.84, 1.0);
            let sx = u_zoom * 0.96 * alt_shrink;
            let sy = u_zoom * 0.78 * alt_shrink;
            let base_alpha: f32 = if jumping {
                (142.0 - lift_f * 0.90).clamp(84.0, 142.0)
            } else {
                136.0
            };
            let stealth_mul = if s.u_stealth_mode[i] != 0 { 0.55 } else { 1.0 };
            let sh_alpha = (base_alpha * stealth_mul) as u32;

            if jumping && def.squad_size > 1 {
                let sz = def.squad_size as i32;
                let max_hp = s.u_max_hp[i].max(1) as i32;
                let alive_men = (((s.u_hp[i] as i32) * sz + max_hp - 1) / max_hp).clamp(1, sz) as usize;
                let offs = SQUAD_OFFSETS[(def.squad_size - 1) as usize];
                let anim = sheet.anim_frames.saturating_sub(1);
                let sp = self.atlas.get_body(team, ut, s.u_heading[i], anim);
                for m in 0..alive_men {
                    let mwx = sh_wx + offs[m].0 as f32;
                    let mwy = sh_wy + offs[m].1 as f32;
                    let mez = world_elev_z_smooth(s, mwx, mwy);
                    let mix = (mwx - mwy) + (ISO_ORIGIN_X as f32);
                    let miy = (mwx + mwy) * 0.5 + (ISO_ORIGIN_Y as f32) - mez;
                    let mdx = (mix - cam_x) * zoom;
                    let mdy = (my0 as f32) + (miy - cam_y) * zoom;
                    Self::blit_sprite_shadow(
                        &mut self.fb, fb_w, my0, my1, sp, mdx, mdy, sx, sy, sh_alpha, true,
                    );
                }
            } else {
                let sheet_anims = sheet.anim_frames.max(1);
                let anim = (((tick + (i as i32)) >> 1) as usize) % sheet_anims;
                let sp = self.atlas.get_body(team, ut, s.u_heading[i], anim);
                Self::blit_sprite_shadow(
                    &mut self.fb, fb_w, my0, my1, sp, dst_ax, dst_ay, sx, sy, sh_alpha, false,
                );
            }
        }
    }

    /// Translucent Pre-Battle Deployment Zone Overlays (MAIN 22% / RECON FORWARD 36% / INFILTRATOR 43%)!
    fn draw_deploy_zones(&mut self, s: &SimState) {
        let fw = self.fb_w;
        let fh = self.fb_h;
        let lay = self.layout;
        let (x_min_t, x_main_t) = deploy_max_x(0, DEPLOY_MAIN);
        let (_, x_recon_t) = deploy_max_x(0, DEPLOY_RECON);
        let (_, x_infil_t) = deploy_max_x(0, DEPLOY_INFILTRATE);
        let y0_px = 2 * TILE_PX;
        let y1_px = (MAP_H as i32 - 2) * TILE_PX;

        let active_tier = match self.ability_mode {
            AbilityMode::Spawn(ut) if (ut as usize) < UNIT_DEFS.len() => Some(UNIT_DEFS[ut as usize].deploy_tier),
            AbilityMode::SpawnCard(slot) if (slot as usize) < MAX_DECK_CARDS => {
                let ut = s.deck_unit[0][slot as usize] as usize;
                if ut < UNIT_DEFS.len() { Some(UNIT_DEFS[ut].deploy_tier) } else { None }
            }
            _ => None,
        };

        let belts = [
            (DEPLOY_MAIN,       x_min_t,   x_main_t,  0x0ea5e9, 0x22d3ee, "MAIN BELT (22%)"),
            (DEPLOY_RECON,      x_main_t,  x_recon_t, 0x22c55e, 0x4ade80, "RECON FORWARD (SNP/UAV)"),
            (DEPLOY_INFILTRATE, x_recon_t, x_infil_t, 0xf97316, 0xfb923c, "INFILTRATOR (JMP/PHS)"),
        ];

        // 1. Translucent isometric ground wash per deployment belt (exact 2-triangle quad!)
        for &(tier, tx0, tx1, fill_col, border_col, _) in &belts {
            let wx0 = tx0 * TILE_PX;
            let wx1 = tx1 * TILE_PX;
            let p0 = self.world_to_fb(wx0, y0_px);
            let p1 = self.world_to_fb(wx1, y0_px);
            let p2 = self.world_to_fb(wx1, y1_px);
            let p3 = self.world_to_fb(wx0, y1_px);
            let is_hl = active_tier == Some(tier);
            let wash_a = if is_hl { 36 } else { 22 };
            self.fill_triangle_alpha(p0, p1, p2, fill_col, wash_a);
            self.fill_triangle_alpha(p0, p2, p3, fill_col, wash_a);

            // Smooth terrain-draped anti-aliased deployment belt boundary ribbon!
            let line_a = if is_hl { 248 } else { 210 };
            let z_cl = self.zoom.clamp(0.55, 1.35);
            let steps = 48usize;
            let mut belt_pts = Vec::with_capacity(steps + 1);
            for k in 0..=steps {
                let wy_f = (y0_px as f32) + ((y1_px - y0_px) as f32) * (k as f32) / (steps as f32);
                let ez = world_elev_z_smooth(s, wx1 as f32, wy_f);
                belt_pts.push(self.world3_to_fb_subpx(wx1 as f32, wy_f, ez));
            }
            let belt_cols = vec![Some(border_col); steps];
            let belt_style = RibbonStyle {
                core_r: (if is_hl { 1.15 } else { 0.85 }) * z_cl,
                core_aa: 1.0,
                core_alpha: line_a,
                outer_dark_r: 2.2,
                outer_dark_alpha: 88,
                inner_glow_w: (if is_hl { 9.0 } else { 6.0 }) * z_cl,
                inner_glow_alpha: if is_hl { 72 } else { 44 },
                outer_col_r: 0.0,
                outer_col: 0,
                outer_col_alpha: 0,
                inner_col_override: None,
                dash_period: 0.0,
                dash_duty: 1.0,
            };
            self.draw_aa_ribbon_polyline(&belt_pts, false, &belt_cols, belt_style);
            // Subtle west belt edge on Main belt
            if tier == DEPLOY_MAIN {
                self.draw_dashed_line_clipped(p0.0, p0.1, p3.0, p3.1, border_col, 110, 6);
            }
        }

        // 2. Crisp dark-backed pill labels staggered at 3 latitudes so belts are readable at EVERY zoom!
        for &(_, _, tx1, _, border_col, lbl) in &belts {
            let wx = tx1 * TILE_PX;
            let pw = (lbl.len() as i32) * 6 + 10;
            for &ty in &[56i32, 120i32, 184i32] {
                let wy = ty * TILE_PX;
                let (lx, ly) = self.world3_to_fb(wx, wy, world_elev_z(s, wx, wy) + 6);
                if lx + pw / 2 >= 4 && lx - pw / 2 < fw as i32 - 4 && ly >= lay.map_y0 + 18 && ly < lay.map_y1 - 28 {
                    self.fill_rect_alpha(lx - pw / 2, ly - 5, pw, 12, 0x070b12, 215);
                    self.stroke_rect(lx - pw / 2, ly - 5, pw, 12, border_col);
                    draw_text_centered(&mut self.fb, fw, fh, lx, ly - 2, lbl, border_col, 1);
                }
            }
        }
    }

    /// Interactive RMB-drag ghost formation slot preview + directional facing arrow!
    fn draw_rmb_formation_preview(&mut self, s: &SimState, selected: &BTreeSet<usize>) {
        let Some(prev) = self.rmb_drag_preview else { return; };
        if !prev.dragged || selected.is_empty() { return; }

        let ids: Vec<u16> = selected
            .iter()
            .copied()
            .filter(|&u| u < MAX_UNITS && s.u_active[u] != 0 && s.u_team[u] == 0 && s.u_state[u] != STATE_EMBARKED)
            .map(|u| u as u16)
            .collect();
        if ids.is_empty() { return; }

        let is_deploy_place = s.phase == PHASE_DEPLOY && !prev.queue_order;
        let slots = if is_deploy_place {
            plan_deploy_formation(s, 0, &ids, prev.anchor_wx << FP_SHIFT, prev.anchor_wy << FP_SHIFT, prev.facing256, self.active_formation)
        } else {
            plan_oriented_formation(s, 0, &ids, prev.anchor_wx << FP_SHIFT, prev.anchor_wy << FP_SHIFT, prev.facing256, self.active_formation)
        };

        let col = if is_deploy_place {
            0x4ade80
        } else if prev.queue_order {
            0xfacc15
        } else if self.reverse_move_mode {
            0xfb923c
        } else {
            0x22d3ee
        };

        let fw = self.fb_w;
        let fh = self.fb_h;
        let lay = self.layout;

        // 1. Anchor & Facing Direction Arrow
        let aez = world_elev_z(s, prev.anchor_wx, prev.anchor_wy);
        let arrow_len = 46i32;
        let dir_x = prev.anchor_wx + ((cos_256(prev.facing256) as i32 * arrow_len) >> 8);
        let dir_y = prev.anchor_wy + ((sin_256(prev.facing256) as i32 * arrow_len) >> 8);
        let dez = world_elev_z(s, dir_x, dir_y);
        let (ax, ay) = self.world3_to_fb(prev.anchor_wx, prev.anchor_wy, aez + 2);
        let (dx, dy) = self.world3_to_fb(dir_x, dir_y, dez + 2);
        self.draw_iso_world_circle_outline(prev.anchor_wx, prev.anchor_wy, aez, 8, col, 235, false);
        self.draw_arrow_clipped(ax, ay, dx, dy, col, 245, false);
        self.draw_arrow_clipped(ax, ay - 1, dx, dy - 1, col, 180, false);

        // 2. Individual Ghost Formation Slot Markers + Facing Ticks + Tethers!
        let show_codes = slots.len() <= 14;
        for &(uid, sx_fp, sy_fp) in &slots {
            if uid >= MAX_UNITS || s.u_active[uid] == 0 { continue; }
            let swx = sx_fp >> FP_SHIFT;
            let swy = sy_fp >> FP_SHIFT;
            let sez = world_elev_z(s, swx, swy);
            let def = &UNIT_DEFS[s.u_type[uid] as usize];
            let r = if def.id == UTYPE_WALKER { 14 } else if def.front_armor > 0 { 11 } else { 7 };

            // Tether line from unit to planned ghost slot
            let uwx = s.u_x[uid] >> FP_SHIFT;
            let uwy = s.u_y[uid] >> FP_SHIFT;
            let uez = world_elev_z(s, uwx, uwy);
            let (ux, uy) = self.world3_to_fb(uwx, uwy, uez + 2);
            let (gx, gy) = self.world3_to_fb(swx, swy, sez + 2);
            self.draw_dashed_line_clipped(ux, uy, gx, gy, col, 115, 4);

            // Ghost circle + crisp facing tick
            self.draw_iso_world_circle_filled(swx, swy, sez, r, col, 52);
            self.draw_iso_world_circle_outline(swx, swy, sez, r, col, 235, false);
            let fx = swx + ((cos_256(prev.facing256) as i32 * (r + 10)) >> 8);
            let fy = swy + ((sin_256(prev.facing256) as i32 * (r + 10)) >> 8);
            let (tfx, tfy) = self.world3_to_fb(fx, fy, sez + 2);
            self.draw_line_clipped(gx, gy, tfx, tfy, 0xffffff, 220, false);

            if show_codes && gy >= lay.map_y0 + 12 && gy < lay.map_y1 - 8 {
                draw_text_centered(&mut self.fb, fw, fh, gx, gy - 11, def.code, col, 1);
            }
        }

        // 3. Crisp Floating Header Pill Describing Active Formation Action!
        let f_lbl = formation_label(self.active_formation);
        let hdr = if is_deploy_place {
            format!("DEPLOY FORM: {} ({} UNITS)", f_lbl, slots.len())
        } else if prev.queue_order {
            format!("QUEUE MOVE: {} ({} UNITS)", f_lbl, slots.len())
        } else if self.reverse_move_mode {
            format!("REVERSE FORM: {} ({} UNITS)", f_lbl, slots.len())
        } else {
            format!("MOVE FORM: {} ({} UNITS)", f_lbl, slots.len())
        };
        let pw = (hdr.len() as i32) * 6 + 10;
        let bx = (ax - pw / 2).clamp(6, fw as i32 - pw - 6);
        let by = (ay - 28).clamp(lay.map_y0 + 8, lay.map_y1 - 24);
        self.fill_rect_alpha(bx, by, pw, 13, 0x070b12, 230);
        self.stroke_rect(bx, by, pw, 13, col);
        draw_text(&mut self.fb, fw, fh, bx + 5, by + 3, &hdr, col, 1);
    }

    /// Clickable Squad Control Group Pills (`[1]x4`, `[2]x2`...) + Active Status Strip along bottom-left of viewport!
    #[allow(dead_code)]
    fn draw_control_group_pills(&mut self, s: &SimState, selected: &BTreeSet<usize>) {
        let fw = self.fb_w;
        let fh = self.fb_h;
        let lay = self.layout;
        let py = lay.map_y1 - 21;
        let mut px = 8i32;

        for slot in 0..10 {
            let mut alive_unembarked = 0usize;
            let mut alive_total = 0usize;
            let mut any_selected = false;
            for &u in &self.control_groups[slot] {
                if u < MAX_UNITS && s.u_active[u] != 0 && s.u_team[u] == 0 {
                    alive_total += 1;
                    if s.u_state[u] != STATE_EMBARKED {
                        alive_unembarked += 1;
                        if selected.contains(&u) {
                            any_selected = true;
                        }
                    }
                }
            }
            if alive_total == 0 {
                self.layout.group_pills[slot] = Rect::new(0, 0, 0, 0);
                continue;
            }
            let key_num = if slot == 9 { 0 } else { slot + 1 };
            let lbl = if alive_unembarked == alive_total {
                format!("[{}]X{}", key_num, alive_unembarked)
            } else {
                format!("[{}]X{}*", key_num, alive_unembarked)
            };
            let pw = ((lbl.len() as i32) * 6 + 8).max(38);
            if px + pw > fw as i32 - 8 {
                self.layout.group_pills[slot] = Rect::new(0, 0, 0, 0);
                continue;
            }
            let r = Rect::new(px, py, pw, 17);
            self.layout.group_pills[slot] = r;
            let hover = r.contains(self.mouse_fb_x, self.mouse_fb_y);
            let bg = if any_selected { 0x103042 } else if hover { 0x182538 } else { 0x0a101b };
            let border = if any_selected { 0x22d3ee } else if hover { 0x67e8f9 } else { 0x334155 };
            let fg = if any_selected { 0xfacc15 } else if hover { 0x67e8f9 } else { 0xcbd5e1 };
            self.fill_rect_alpha(r.x, r.y, r.w, r.h, bg, 225);
            self.stroke_rect(r.x, r.y, r.w, r.h, border);
            draw_text_centered(&mut self.fb, fw, fh, r.x + r.w / 2, r.y + 5, &lbl, fg, 1);
            px += pw + 4;
        }

        // 1-Click Regiment Platoon Wave Call-In Pill (`[+WAVE GRP X: YYYR]`) for active Platoon!
        self.layout.btn_platoon_wave = Rect::new(0, 0, 0, 0);
        let wp = (self.active_wave_platoon as usize).min(MAX_PLATOONS - 1);
        let card_cnt = (s.deck_card_cnt[0].max(0) as usize).min(MAX_DECK_CARDS);
        let mut wave_cards = 0usize;
        let mut wave_total_req = 0i32;
        let mut wave_min_req = i32::MAX;
        for slot in 0..card_cnt {
            if s.deck_platoon[0][slot] == wp as u8 && s.deck_rem[0][slot] > 0 {
                let ut = s.deck_unit[0][slot];
                if (ut as usize) < NUM_UNIT_TYPES {
                    let mut c = UNIT_DEFS[ut as usize].cost;
                    let trn = s.deck_trn[0][slot];
                    if trn != NO_TRANSPORT && (trn as usize) < NUM_UNIT_TYPES {
                        c += UNIT_DEFS[trn as usize].cost;
                    }
                    wave_cards += 1;
                    wave_total_req += c;
                    wave_min_req = wave_min_req.min(c);
                }
            }
        }
        if wave_cards > 0 {
            let can_any = s.req[0] >= wave_min_req;
            let full_ok = s.req[0] >= wave_total_req;
            let is_armed = matches!(self.ability_mode, AbilityMode::SpawnPlatoon(p) if p == wp as u8);
            let lbl = format!("+WAVE[{}] {}R", platoon_key_label(wp as u8), wave_total_req);
            let pw = (lbl.len() as i32) * 6 + 10;
            if px + pw < fw as i32 - 8 {
                let r = Rect::new(px, py, pw, 17);
                self.layout.btn_platoon_wave = r;
                let hov = r.contains(self.mouse_fb_x, self.mouse_fb_y);
                let col = if is_armed || full_ok {
                    0x4ade80
                } else if can_any {
                    0xfacc15
                } else {
                    0x64748b
                };
                let bg = if is_armed {
                    0x0f3422
                } else if hov && can_any {
                    0x122b24
                } else {
                    0x091318
                };
                self.fill_rect_alpha(r.x, r.y, r.w, r.h, bg, 232);
                self.stroke_rect(r.x, r.y, r.w, r.h, col);
                draw_text_centered(&mut self.fb, fw, fh, r.x + r.w / 2, r.y + 5, &lbl, col, 1);
                px += pw + 4;
            }
        }

        // Compact Reverse-Move status badge when Z-toggle is active!
        if self.reverse_move_mode && px + 88 < fw as i32 - 8 {
            let lbl = "REVERSE [Z]";
            let pw = (lbl.len() as i32) * 6 + 10;
            self.fill_rect_alpha(px, py, pw, 17, 0x2a1d06, 230);
            self.stroke_rect(px, py, pw, 17, 0xfacc15);
            draw_text_centered(&mut self.fb, fw, fh, px + pw / 2, py + 5, lbl, 0xfacc15, 1);
            px += pw + 4;
        }

        // First-Class Data-Driven Tactical Action Pill Strip (single resolver shared with Inspector & Keybind HUD!)
        self.layout.action_pill_cnt = 0;
        let resolved = resolve_selection_actions(
            s,
            selected,
            0,
            self.ability_mode.armed_action(),
            self.reverse_move_mode,
        );
        for act in &resolved {
            let pw = (act.pill_label.len() as i32) * 6 + 10;
            if px + pw < fw as i32 - 6 && self.layout.action_pill_cnt < MAX_HUD_ACTION_PILLS {
                let r = Rect::new(px, py, pw, 17);
                let idx = self.layout.action_pill_cnt;
                self.layout.action_pills[idx] = (r, act.id);
                self.layout.action_pill_cnt += 1;
                let hov = r.contains(self.mouse_fb_x, self.mouse_fb_y);
                let fcol = if !act.ready && !act.active_or_armed { 0x64748b } else { act.fg_rgb };
                let bcol = if act.active_or_armed { 0xfacc15 } else if !act.ready { 0x334155 } else { act.border_rgb };
                self.fill_rect_alpha(r.x, r.y, r.w, r.h, if act.active_or_armed || hov { act.bg_hov_rgb } else { act.bg_rgb }, 235);
                self.stroke_rect(r.x, r.y, r.w, r.h, bcol);
                draw_text_centered(&mut self.fb, fw, fh, r.x + r.w / 2, r.y + 5, &act.pill_label, fcol, 1);
                px += pw + 4;
            }
        }
    }

    /// Render clear 3D Line of Sight, Weapon Range & Field of View graphics for selected units!
    ///   - `ground_fill_pass == true` : reuses cached world-space 128-ray LOS distances whenever unit
    ///     position/terrain/smoke are unchanged (still re-projecting to camera every frame!), and
    ///     rasterizes all FOV polygons in parallel horizontal strips with SWAR pre-scaled spans!
    ///   - `ground_fill_pass == false`: REUSES cached rays (ZERO redundant raycasting!) to draw crisp
    ///     FOV occlusion border, cone rays, LOS-split green/red range arcs, cover-spot ring & readout chip!
    fn draw_selected_units_fov_layer(&mut self, s: &SimState, selected: &BTreeSet<usize>, ground_fill_pass: bool) {
        const RAYS: usize = FOV_RAYS;
        let sel_count = selected.len();
        let max_shown = if sel_count == 1 { 1 } else { 4 };
        let is_single = sel_count == 1;

        let smoke_hash = if ground_fill_pass && s.smoke_alive > 0 {
            let mut h = (s.smoke_alive as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            for k in 0..MAX_SMOKES {
                if s.s_active[k] != 0 {
                    let v = ((s.s_x[k] as u64) << 32) ^ ((s.s_y[k] as u32) as u64) ^ ((s.s_radius[k] as u64) << 16);
                    h = (h ^ v).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                }
            }
            h
        } else {
            0
        };

        let mut fill_tris: Vec<AlphaTri> = if ground_fill_pass { Vec::with_capacity(max_shown * RAYS) } else { Vec::new() };
        let prev_caches = self.fov_cache;
        if ground_fill_pass {
            self.fov_cache = [None; 4];
        }

        for (shown_idx, &u) in selected.iter().enumerate() {
            if shown_idx >= max_shown { break; }
            if u >= MAX_UNITS || s.u_active[u] == 0 || s.u_state[u] == STATE_EMBARKED { continue; }
            let def = &UNIT_DEFS[s.u_type[u] as usize];

            let cached = if !ground_fill_pass {
                self.fov_cache[shown_idx].filter(|c| c.unit_id == u)
            } else {
                None
            };

            let fc = if let Some(c) = cached {
                c
            } else {
                let (wx_f, wy_f) = self.unit_interp_world(s, u);
                let ox = wx_f.round() as i32;
                let oy = wy_f.round() as i32;
                let base_ez = world_elev_z(s, ox, oy);
                let obs_el = Simulation::unit_optical_elev(s, u);
                let obs_bldg = s.u_garrison_bldg[u];
                let g_st = Simulation::unit_garrison_stories(s, u);

                let vis_r = Simulation::unit_vision_radius_px(s, u);
                let eff_rng = Simulation::unit_effective_range_px(s, u, 1);
                let cov_r = Simulation::unit_cover_spot_radius_px(s, u);
                let max_r = vis_r.max(eff_rng);
                if max_r <= 0 { continue; }

                let origin_fb = self.world3_to_fb(ox, oy, base_ez + if g_st > 0 { 4 } else { 0 });
                let facing_256 = if Simulation::unit_has_independent_turret(def) {
                    s.u_turret_heading[u] as i32
                } else {
                    s.u_heading[u] as i32
                };
                let fof_cone = (Simulation::weapon_firing_arc_half_256(def) as i32).max(8);

                // Reuse exact world-space LOS raycast distances across steady/pan/zoom frames when
                // observer position, elevation, terrain_ver, and active smokes are unchanged!
                let reuse_rays = prev_caches.iter().flatten().find(|c| {
                    c.unit_id == u
                        && c.map_id == s.map_id
                        && c.is_air == def.is_air
                        && c.ox == ox
                        && c.oy == oy
                        && c.obs_el == obs_el
                        && c.obs_bldg == obs_bldg
                        && c.max_r == max_r
                        && c.terrain_ver == s.terrain_ver
                        && c.smoke_alive == s.smoke_alive
                        && c.smoke_hash == smoke_hash
                });

                let mut clear_d = if let Some(rc) = reuse_rays { rc.clear_d } else { [0i32; RAYS] };
                let need_cast = reuse_rays.is_none();
                let mut fov_pts = [(0i32, 0i32); RAYS];
                let mut rng_pts = [(0i32, 0i32); RAYS];
                let mut clr_rng_pts = [(0i32, 0i32); RAYS];
                let mut in_cone = [false; RAYS];

                for r in 0..RAYS {
                    let a = (((r * 256) / RAYS) & 255) as i16;
                    let ca = cos_256(a) as i32;
                    let sa = sin_256(a) as i32;
                    let cd = if need_cast {
                        let d = Simulation::cast_los_ray_px(s, ox, oy, obs_el, obs_bldg, def.is_air, ca, sa, max_r);
                        clear_d[r] = d;
                        d
                    } else {
                        clear_d[r]
                    };

                    let mut adiff = (a as i32) - facing_256;
                    while adiff > 128 { adiff -= 256; }
                    while adiff < -128 { adiff += 256; }
                    in_cone[r] = adiff.abs() <= fof_cone;

                    let fd = cd.min(vis_r);
                    let fwx = ox + ((ca * fd) >> 8);
                    let fwy = oy + ((sa * fd) >> 8);
                    fov_pts[r] = self.world3_to_fb(fwx, fwy, world_elev_z(s, fwx, fwy));

                    if eff_rng > 0 {
                        let rwx = ox + ((ca * eff_rng) >> 8);
                        let rwy = oy + ((sa * eff_rng) >> 8);
                        rng_pts[r] = self.world3_to_fb(rwx, rwy, world_elev_z(s, rwx, rwy));

                        let crd = cd.min(eff_rng);
                        let cwx = ox + ((ca * crd) >> 8);
                        let cwy = oy + ((sa * crd) >> 8);
                        clr_rng_pts[r] = self.world3_to_fb(cwx, cwy, world_elev_z(s, cwx, cwy));
                    }
                }
                let built = FovRayCache {
                    unit_id: u,
                    map_id: s.map_id,
                    is_air: def.is_air,
                    ox,
                    oy,
                    base_ez,
                    obs_el,
                    obs_bldg,
                    max_r,
                    terrain_ver: s.terrain_ver,
                    smoke_alive: s.smoke_alive,
                    smoke_hash,
                    vis_r,
                    eff_rng,
                    cov_r,
                    facing_256,
                    origin_fb,
                    clear_d,
                    fov_pts,
                    rng_pts,
                    clr_rng_pts,
                    in_cone,
                };
                if ground_fill_pass {
                    self.fov_cache[shown_idx] = Some(built);
                }
                built
            };

            if ground_fill_pass {
                let base_a = if is_single { 24 } else { 14 };
                let cone_a = if is_single { 44 } else { 24 };
                let mut push_tri = |p0: (i32, i32), p1: (i32, i32), p2: (i32, i32), col: u32, alpha: u32| {
                    let y_min = p0.1.min(p1.1).min(p2.1);
                    let y_max = p0.1.max(p1.1).max(p2.1);
                    if y_max < self.layout.map_y0 || y_min >= self.layout.map_y1 { return; }
                    let x_min = p0.0.min(p1.0).min(p2.0);
                    let x_max = p0.0.max(p1.0).max(p2.0);
                    if x_max < 0 || x_min >= self.fb_w as i32 { return; }
                    fill_tris.push(AlphaTri {
                        p0,
                        p1,
                        p2,
                        col,
                        alpha,
                        y_min: y_min.clamp(-32000, 32000) as i16,
                        y_max: y_max.clamp(-32000, 32000) as i16,
                    });
                };
                for r in 0..RAYS {
                    let rn = (r + 1) % RAYS;
                    let a = if fc.in_cone[r] { cone_a } else { base_a };
                    let col = if fc.in_cone[r] { 0x38bdf8 } else { 0x22d3ee };
                    push_tri(fc.origin_fb, fc.fov_pts[r], fc.fov_pts[rn], col, a);

                    if fc.eff_rng > 0 && is_single && (fc.clear_d[r] < fc.eff_rng - 6 || fc.clear_d[rn] < fc.eff_rng - 6) {
                        push_tri(fc.clr_rng_pts[r], fc.rng_pts[r], fc.rng_pts[rn], 0xef4444, 24);
                        push_tri(fc.clr_rng_pts[r], fc.rng_pts[rn], fc.clr_rng_pts[rn], 0xef4444, 24);
                    }
                }
            } else {
                for r in 0..RAYS {
                    let rn = (r + 1) % RAYS;
                    let blocked_vis = fc.clear_d[r] < fc.vis_r - 8 || fc.clear_d[rn] < fc.vis_r - 8;
                    if blocked_vis {
                        self.draw_line_clipped(fc.fov_pts[r].0, fc.fov_pts[r].1, fc.fov_pts[rn].0, fc.fov_pts[rn].1, 0xf59e0b, if is_single { 155 } else { 95 }, false);
                    } else if is_single || (r & 1) == 0 {
                        let col = if fc.in_cone[r] { 0x67e8f9 } else { 0x38bdf8 };
                        self.draw_line_clipped(fc.fov_pts[r].0, fc.fov_pts[r].1, fc.fov_pts[rn].0, fc.fov_pts[rn].1, col, if fc.in_cone[r] { 175 } else { 105 }, false);
                    }
                }

                for delta in [-30i32, 30i32] {
                    let a = ((fc.facing_256 + delta) & 255) as i16;
                    let ca = cos_256(a) as i32;
                    let sa = sin_256(a) as i32;
                    let cd = Simulation::cast_los_ray_px(s, fc.ox, fc.oy, fc.obs_el, fc.obs_bldg, def.is_air, ca, sa, fc.vis_r);
                    let ewx = fc.ox + ((ca * cd) >> 8);
                    let ewy = fc.oy + ((sa * cd) >> 8);
                    let ep = self.world3_to_fb(ewx, ewy, world_elev_z(s, ewx, ewy));
                    self.draw_line_clipped(fc.origin_fb.0, fc.origin_fb.1, ep.0, ep.1, 0x67e8f9, if is_single { 150 } else { 85 }, false);
                }

                if fc.eff_rng > 0 {
                    if is_single && fc.eff_rng > def.range_px {
                        self.draw_iso_world_circle_outline(fc.ox, fc.oy, fc.base_ez, def.range_px, 0x94a3b8, 70, true);
                    }
                    for r in 0..RAYS {
                        let rn = (r + 1) % RAYS;
                        let clear_shot = fc.clear_d[r] >= fc.eff_rng - 8 && fc.clear_d[rn] >= fc.eff_rng - 8;
                        if clear_shot {
                            let col = if fc.in_cone[r] { 0x4ade80 } else { 0x22d3ee };
                            let a = if is_single { 220 } else { 150 };
                            self.draw_line_clipped(fc.rng_pts[r].0, fc.rng_pts[r].1, fc.rng_pts[rn].0, fc.rng_pts[rn].1, col, a, false);
                            if is_single {
                                self.draw_line_clipped(fc.rng_pts[r].0, fc.rng_pts[r].1 - 1, fc.rng_pts[rn].0, fc.rng_pts[rn].1 - 1, col, 130, false);
                            }
                        } else if (r & 1) == 0 {
                            self.draw_line_clipped(fc.rng_pts[r].0, fc.rng_pts[r].1, fc.rng_pts[rn].0, fc.rng_pts[rn].1, 0xef4444, if is_single { 165 } else { 100 }, false);
                        }
                    }
                }

                if is_single {
                    let cov_col = if def.optics >= 7000 { 0xa78bfa } else { 0x2dd4bf };
                    self.draw_iso_world_circle_outline(fc.ox, fc.oy, fc.base_ez, fc.cov_r, cov_col, 130, true);

                    if self.zoom >= 0.55 {
                        let top_r = fc.eff_rng.max(fc.vis_r);
                        let (lx, ly) = self.world3_to_fb(fc.ox, fc.oy - top_r, fc.base_ez);
                        let label = if fc.eff_rng > def.range_px {
                            format!("{} +{}% RNG:{} | VIS:{} | COV:{}", def.code, ((fc.eff_rng * 100) / def.range_px.max(1)) - 100, fc.eff_rng, fc.vis_r, fc.cov_r)
                        } else if fc.eff_rng > 0 {
                            format!("{} RNG:{} | VIS:{} | COV:{}", def.code, fc.eff_rng, fc.vis_r, fc.cov_r)
                        } else {
                            format!("{} VIS:{} | COV:{}", def.code, fc.vis_r, fc.cov_r)
                        };
                        let pw = (label.len() as i32) * 6 + 10;
                        let bx = (lx - pw / 2).clamp(6, self.fb_w as i32 - pw - 6);
                        let by = (ly - 14).clamp(self.layout.map_y0 + 6, self.layout.map_y1 - 16);
                        self.fill_rect_alpha(bx, by, pw, 12, 0x070b12, 225);
                        self.stroke_rect(bx, by, pw, 12, 0x38bdf8);
                        draw_text(&mut self.fb, self.fb_w, self.fb_h, bx + 5, by + 2, &label, 0x67e8f9, 1);
                    }
                }
            }
        }

        if ground_fill_pass && !fill_tris.is_empty() {
            let fw = self.fb_w;
            let my0 = self.layout.map_y0 as usize;
            let my1 = self.layout.map_y1 as usize;
            let tris_ref = &fill_tris;
            let n_strips = if tris_ref.len() >= 32 && fw * (my1 - my0) >= 250_000 { 16 } else { 1 };
            parallel_strips(&mut self.fb, fw, my0, my1, n_strips, |strip, sy0, sy1| {
                let y_off = sy0 as i32;
                let clip_y0 = sy0 as i32;
                let clip_y1 = sy1 as i32;
                for t in tris_ref {
                    if (t.y_max as i32) < clip_y0 || (t.y_min as i32) >= clip_y1 { continue; }
                    Self::fill_triangle_alpha_strip(strip, fw, y_off, clip_y0, clip_y1, t.p0, t.p1, t.p2, t.col, t.alpha);
                }
            });
        }
    }

    fn draw_los_overlay(&mut self, s: &SimState, selected: &BTreeSet<usize>) {
        const RAYS: usize = 96;
        let mut max_r = 320;
        let mut is_air = false;
        if selected.len() == 1 {
            let id = *selected.iter().next().unwrap();
            if s.u_active[id] != 0 {
                let d = &UNIT_DEFS[s.u_type[id] as usize];
                max_r = Simulation::unit_vision_radius_px(s, id).max(d.range_px);
                is_air = d.is_air;
            }
        }
        let ox = self.mouse_world_x;
        let oy = self.mouse_world_y;
        let tx = ((ox / TILE_PX).clamp(0, MAP_W as i32 - 1)) as usize;
        let ty = ((oy / TILE_PX).clamp(0, MAP_H as i32 - 1)) as usize;
        let b_hov = s.building_at_world(ox, oy);
        let (obs_el, obs_bldg, oez) = if b_hov >= 0 {
            let hb = b_hov as usize;
            let st = s.b_stories[hb].min(3) as usize;
            max_r = (max_r * BLDG_RANGE_PCT[st]) / 100;
            (s.tile_elev[ty * MAP_W + tx].saturating_add(st as u8), b_hov, world_elev_z(s, ox, oy) + BLDG_ROOF_Z_PX[st])
        } else {
            (s.tile_elev[ty * MAP_W + tx], -1, world_elev_z(s, ox, oy))
        };
        let (sox, soy) = self.world3_to_fb(ox, oy, oez);
        let origin_g = self.world3_to_fb(ox, oy, world_elev_z(s, ox, oy));

        let mut clr_pts = [(0i32, 0i32); RAYS];
        let mut max_pts = [(0i32, 0i32); RAYS];
        let mut clr_d = [0i32; RAYS];
        for r in 0..RAYS {
            let a = (((r * 256) / RAYS) & 255) as i16;
            let ca = cos_256(a) as i32;
            let sa = sin_256(a) as i32;
            let cd = Simulation::cast_los_ray_px(s, ox, oy, obs_el, obs_bldg, is_air, ca, sa, max_r);
            clr_d[r] = cd;
            let ewx = ox + ((ca * cd) >> 8);
            let ewy = oy + ((sa * cd) >> 8);
            let fwx = ox + ((ca * max_r) >> 8);
            let fwy = oy + ((sa * max_r) >> 8);
            clr_pts[r] = self.world3_to_fb(ewx, ewy, world_elev_z(s, ewx, ewy));
            max_pts[r] = self.world3_to_fb(fwx, fwy, world_elev_z(s, fwx, fwy));
        }

        for r in 0..RAYS {
            let rn = (r + 1) % RAYS;
            self.fill_triangle_alpha(origin_g, clr_pts[r], clr_pts[rn], 0x4ade80, 32);
            if clr_d[r] < max_r - 6 || clr_d[rn] < max_r - 6 {
                self.fill_triangle_alpha(clr_pts[r], max_pts[r], max_pts[rn], 0xef4444, 30);
                self.fill_triangle_alpha(clr_pts[r], max_pts[rn], clr_pts[rn], 0xef4444, 30);
                self.draw_line_clipped(clr_pts[r].0, clr_pts[r].1, clr_pts[rn].0, clr_pts[rn].1, 0xf59e0b, 185, false);
                if (r & 1) == 0 {
                    self.draw_line_clipped(max_pts[r].0, max_pts[r].1, max_pts[rn].0, max_pts[rn].1, 0xef4444, 145, false);
                }
            } else {
                self.draw_line_clipped(clr_pts[r].0, clr_pts[r].1, clr_pts[rn].0, clr_pts[rn].1, 0x4ade80, 195, false);
            }
        }

        let tp = &TERRAIN_PROPS[s.tile_type[ty * MAP_W + tx] as usize];
        let bx = (sox + 10).min(self.fb_w as i32 - 224);
        let by = (soy - 24).max(self.layout.map_y0 + 4);
        self.fill_rect_alpha(bx, by, 218, 22, 0x090d14, 235);
        self.stroke_rect(bx, by, 218, 22, 0x4ade80);
        if b_hov >= 0 {
            let hb = b_hov as usize;
            let st = s.b_stories[hb].min(3) as usize;
            draw_text(&mut self.fb, self.fb_w, self.fb_h, bx + 4, by + 4, &format!("LOS // {} (+{}% RNG)", BLDG_TIER_NAME[st], BLDG_RANGE_PCT[st] - 100), 0xfacc15, 1);
            draw_text(&mut self.fb, self.fb_w, self.fb_h, bx + 4, by + 13, &format!("CAP {}/{} | HP {}/{} | 55% COV", s.b_occ_cnt[hb], s.b_cap[hb], s.b_hp[hb], s.b_max_hp[hb]), 0xcbd5e1, 1);
        } else {
            let el_lbl = match s.tile_elev[ty * MAP_W + tx] { 0 => "LOW", 2 => "HIGH+10%", _ => "MID" };
            draw_text(&mut self.fb, self.fb_w, self.fb_h, bx + 4, by + 4, &format!("{} [{}] COV:{}%", tp.name, el_lbl, (100 - tp.inf_dmg_pct).max(0)), 0x4ade80, 1);
            let spd_line = if s.tile_type[ty * MAP_W + tx] == TERRAIN_WATER {
                format!("MCH WADE:{}% | INF/WHL BLOCKED", tp.speed_wlk_pct)
            } else {
                format!("SPD INF:{}% WHL:{}% MCH:{}%", tp.speed_inf_pct, tp.speed_whl_pct, tp.speed_wlk_pct)
            };
            draw_text(&mut self.fb, self.fb_w, self.fb_h, bx + 4, by + 13, &spd_line, 0x38bdf8, 1);
        }
    }

    #[allow(dead_code)]
    fn draw_objectives_panel(&mut self, s: &SimState) {
        let px = self.fb_w as i32 - 278;
        let py = self.layout.map_y0 + 8;
        self.fill_rect_alpha(px, py, 270, 96, 0x090d16, 228);
        self.stroke_rect(px, py, 270, 96, 0x253247);
        self.fill_rect(px, py, 3, 96, 0x22d3ee);
        let title = format!("OP // {}", s.map_spec().code);
        draw_text(&mut self.fb, self.fb_w, self.fb_h, px + 8, py + 6, &title, 0x22d3ee, 1);
        self.fill_rect(px + 8, py + 16, 254, 1, 0x1e293b);

        let items = [
            (OBJ_SPOT_ENEMY,    "SPOT NEXUS W/ KESTREL DRONE"),
            (OBJ_JETPACK_VAULT, "VAULT WALL/RIDGE W/ JUMP [J]"),
            (OBJ_PHASE_FLANK,   "PHASE [P] OR REAR-PEN STRIDER"),
            (OBJ_SMOKE_OR_DROP, "IFV SMOKE [G] OR UNLOAD [U]"),
            (OBJ_CAP_BRAVO,     "CAP BRAVO (+2) W/ COMMAND CV"),
        ];
        for (idx, &(bit, label)) in items.iter().enumerate() {
            let done = (s.obj_flags & bit) != 0;
            let row_y = py + 22 + (idx as i32) * 14;
            let col = if done { 0x4ade80 } else { 0xdce6f2 };
            let txt = format!("{} {}", if done { "[OK]" } else { "[  ]" }, label);
            draw_text(&mut self.fb, self.fb_w, self.fb_h, px + 8, row_y, &txt, col, 1);
        }
    }

    fn draw_button(&mut self, r: Rect, label: &str, active: bool, accent: u32) {
        let hover = r.contains(self.mouse_fb_x, self.mouse_fb_y);
        let bg = if active { 0x102838 } else if hover { 0x1a2638 } else { 0x131a27 };
        let border = if active || hover { accent } else { 0x26354d };
        let fg = if active || hover { accent } else { 0xdce6f2 };
        self.fill_rect(r.x, r.y, r.w, r.h, bg);
        self.stroke_rect(r.x, r.y, r.w, r.h, border);
        draw_text_centered(&mut self.fb, self.fb_w, self.fb_h, r.x + r.w / 2, r.y + (r.h - 7) / 2, label, fg, 1);
    }

    #[allow(dead_code)]
    fn draw_top_bar(&mut self, session: &GameSession, _audio: &AudioHudState) {
        let s = &*session.state;
        let fw = self.fb_w;
        let fh = self.fb_h;
        self.fill_rect(0, 0, fw as i32, TOP_H, 0x0c111c);
        self.fill_rect(0, TOP_H - 1, fw as i32, 1, 0x253247);

        let (mb, mc) = if session.mode == SessionMode::Replay {
            ("REPLAY", 0xfacc15)
        } else if s.winner == 0 {
            ("VICTORY", 0x4ade80)
        } else if s.winner == 1 {
            ("DEFEAT", 0xf87171)
        } else if s.phase == PHASE_DEPLOY {
            ("DEPLOY", 0x4ade80)
        } else {
            ("LIVE", 0x22d3ee)
        };
        let short_map = match s.map_id { 0 => "FULDA SPRAWL", 1 => "BLACK FOREST", _ => "AIRFIELD" };
        draw_text_shadow(&mut self.fb, fw, fh, 6, 10, short_map, 0x22d3ee, 1);
        self.fill_rect(86, 6, 46, 16, 0x090d14);
        self.stroke_rect(86, 6, 46, 16, mc);
        draw_text_centered(&mut self.fb, fw, fh, 109, 10, mb, mc, 1);

        let next_inc_s = ((INCOME_PULSE_TICKS - (s.tick % INCOME_PULSE_TICKS)) + 19) / 20;
        let req_str = format!("REQ:{} (+{}/{}S)", s.req[0], INCOME_PULSE_REQ, next_inc_s);
        draw_text(&mut self.fb, fw, fh, 138, 10, &req_str, 0xfacc15, 1);
        let mut cx = 138 + (req_str.len() as i32) * 6 + 8;

        let (b_rate, r_rate) = Simulation::conquest_vp_rates(s);
        let fac_tag = |fid: u8| -> &'static str {
            match fid {
                FACTION_FERRUM => "FER",
                FACTION_CHIMERA => "CHM",
                _ => "AEG",
            }
        };
        let b_str = format!("B[{}]:{}/{}", fac_tag(s.team_faction_id(0)), s.score[0], CONQUEST_WIN_VP);
        draw_text(&mut self.fb, fw, fh, cx, 10, &b_str, 0x38bdf8, 1);
        cx += (b_str.len() as i32) * 6;
        if b_rate > 0 {
            let br_str = format!(" (+{}/S)", b_rate);
            let br_col = if b_rate >= 7 { 0xfacc15 } else { 0x4ade80 };
            draw_text(&mut self.fb, fw, fh, cx, 10, &br_str, br_col, 1);
            cx += (br_str.len() as i32) * 6;
        }
        cx += 8;

        let sectors = s.map_spec().sectors;
        for k in 0..NUM_SECTORS {
            let sx = cx + (k as i32) * 23;
            let col = if s.sec_contested[k] != 0 {
                0xe2e8f0
            } else {
                match s.sec_owner[k] {
                    0 => 0x22d3ee,
                    1 => 0xf87171,
                    _ => 0x94a3b8,
                }
            };
            self.fill_rect(sx, 6, 20, 16, 0x090d14);
            // When contested, show exact Blue vs Red area-control split inside the sector pill!
            if s.sec_contested[k] != 0 {
                let fb_p = s.sec_force_blue[k].max(0);
                let fr_p = s.sec_force_red[k].max(0);
                let tot = (fb_p + fr_p).max(1);
                let bw = ((fb_p * 18) / tot).clamp(2, 16);
                self.fill_rect_alpha(sx + 1, 7, bw, 14, 0x22d3ee, 85);
                self.fill_rect_alpha(sx + 1 + bw, 7, 18 - bw, 14, 0xf87171, 85);
            }
            self.stroke_rect(sx, 6, 20, 16, col);
            let lbl = format!("{}{}", sectors[k].code, sectors[k].vp_weight);
            draw_text_centered(&mut self.fb, fw, fh, sx + 10, 10, &lbl, col, 1);
        }
        cx += (NUM_SECTORS as i32) * 23 + 4;

        let r_str = format!("R[{}]:{}/{}", fac_tag(s.team_faction_id(1)), s.score[1], CONQUEST_WIN_VP);
        draw_text(&mut self.fb, fw, fh, cx, 10, &r_str, 0xf87171, 1);
        cx += (r_str.len() as i32) * 6;
        if r_rate > 0 {
            let rr_str = format!(" (+{}/S)", r_rate);
            let rr_col = if r_rate >= 7 { 0xfacc15 } else { 0xfb923c };
            draw_text(&mut self.fb, fw, fh, cx, 10, &rr_str, rr_col, 1);
            cx += (rr_str.len() as i32) * 6;
        }
        // Authentic WARNO Conquest ETA countdown at current net tick rate (or EVEN when tied!)
        if fw >= 1040 {
            let (eta_str, eta_col) = if b_rate > 0 {
                let rem_s = ((CONQUEST_WIN_VP - s.score[0]).max(0) + b_rate - 1) / b_rate;
                (format!(" | WIN {:02}:{:02}", rem_s / 60, rem_s % 60), 0x22d3ee)
            } else if r_rate > 0 {
                let rem_s = ((CONQUEST_WIN_VP - s.score[1]).max(0) + r_rate - 1) / r_rate;
                (format!(" | LOSS {:02}:{:02}", rem_s / 60, rem_s % 60), 0xf87171)
            } else {
                (" | EVEN".to_string(), 0x94a3b8)
            };
            draw_text(&mut self.fb, fw, fh, cx + 2, 10, &eta_str, eta_col, 1);
            cx += (eta_str.len() as i32) * 6 + 2;
        }
        // Compact AI Commander Difficulty pill in ALL live modes (Human-vs-AI & AI-vs-AI)!
        if fw >= 1120 {
            let d_idx = (s.ai_difficulty.clamp(0, (NUM_AI_DIFFS - 1) as i32)) as usize;
            let (d_lbl, d_col) = match d_idx as u8 {
                AI_DIFF_EASY => ("AI:ESY", 0x4ade80),
                AI_DIFF_MEDIUM => ("AI:MED", 0x38bdf8),
                AI_DIFF_HARD => ("AI:HRD", 0xfacc15),
                _ => ("AI:BRT", 0xf87171),
            };
            cx += 6;
            self.fill_rect(cx, 6, 44, 16, 0x090d14);
            self.stroke_rect(cx, 6, 44, 16, d_col);
            draw_text_centered(&mut self.fb, fw, fh, cx + 22, 10, d_lbl, d_col, 1);
            cx += 44;
        }
        let left_end = cx + 8;

        // Right-anchored clean Match Clock (zero dev/engine telemetry clutter!)
        let match_secs = (s.tick / (TICK_RATE as i32)).max(0);
        let clock_str = if s.phase == PHASE_DEPLOY {
            "PRE-BATTLE".to_string()
        } else {
            format!("TIME {:02}:{:02}", match_secs / 60, match_secs % 60)
        };
        let avail_w = (fw as i32) - left_end - 8;
        let tw = (clock_str.len() as i32) * 6 + 12;
        if avail_w >= tw {
            let tx = (fw as i32) - tw - 6;
            self.fill_rect(tx, 5, tw, 18, 0x080b11);
            self.stroke_rect(tx, 5, tw, 18, 0x1b2638);
            draw_text(&mut self.fb, fw, fh, tx + 6, 10, &clock_str, 0xcbd5e1, 1);
        }
    }

    #[allow(dead_code)]
    fn draw_replay_bar(&mut self, session: &GameSession, paused: bool, speed: f32, audio: &AudioHudState) {
        let lay = self.layout;
        let fw = self.fb_w;
        let fh = self.fb_h;
        self.fill_rect(0, lay.replay_y0, fw as i32, REPLAY_H, 0x0b1019);
        self.fill_rect(0, lay.replay_y0, fw as i32, 1, 0x253247);
        self.fill_rect(0, lay.replay_y1 - 1, fw as i32, 1, 0x182233);

        self.draw_button(lay.btn_pause, if paused { "PLAY" } else { "PAUSE" }, paused, 0x22d3ee);
        self.draw_button(lay.btn_replay, if session.mode == SessionMode::Replay { "LIVE" } else { "REPLAY" }, session.mode == SessionMode::Replay, 0xfacc15);
        let spd_lbl = if speed < 0.9 { ".5X" } else { match speed as i32 { 2 => "2X", 4 => "4X", _ => "1X" } };
        self.draw_button(lay.btn_speed, spd_lbl, speed != 1.0, 0x22d3ee);

        let cur = session.state.tick;
        let max_t = session.max_recorded_tick.max(1);
        let cur_s = (cur / (TICK_RATE as i32)).max(0);
        let max_s = (session.max_recorded_tick / (TICK_RATE as i32)).max(0);
        draw_text(
            &mut self.fb,
            fw,
            fh,
            lay.tick_text_x,
            lay.replay_y0 + 10,
            &format!("{:02}:{:02}/{:02}:{:02}", cur_s / 60, cur_s % 60, max_s / 60, max_s % 60),
            0x94a3b8,
            1,
        );

        let sr = lay.scrub_rect;
        self.fill_rect(sr.x, sr.y + 10, sr.w, 4, 0x1e293b);
        let fill_w = ((cur as i64 * sr.w as i64) / max_t as i64).clamp(0, sr.w as i64) as i32;
        self.fill_rect(sr.x, sr.y + 10, fill_w, 4, 0x22d3ee);
        self.fill_rect(sr.x + fill_w - 2, sr.y + 7, 5, 10, 0x67e8f9);
        for m in &session.markers {
            let px = sr.x + (((m.tick as i64) * (sr.w as i64)) / (max_t as i64)).clamp(0, sr.w as i64) as i32;
            self.fill_rect(px, sr.y + 1, 3, 6, m.color);
        }

        let compact = fw < 960;
        let can_toggle_fog = session.mode == SessionMode::Replay || session.state.blue_ai == 1;
        if can_toggle_fog {
            self.draw_button(lay.btn_fog, "FOG", self.fog_of_war, 0x22d3ee);
        }
        self.draw_button(lay.btn_los, "LOS", self.show_los_tool, 0x4ade80);
        self.draw_button(lay.btn_music, if audio.music_on { "MUS" } else if compact { "M:--" } else { "M:OFF" }, audio.music_on && !audio.muted, 0xa78bfa);
        self.draw_button(lay.btn_mute, if audio.muted { "MUTE" } else { "SFX" }, !audio.muted, 0x4ade80);
        self.draw_button(lay.btn_save, "SAVE", false, 0x22d3ee);
        self.draw_button(lay.btn_load, "LOAD", false, 0xfacc15);
        self.draw_button(lay.btn_keys, "KEYS", self.show_keys_overlay, 0xfacc15);
        self.draw_button(lay.btn_video, if compact { "VID" } else { "VIDEO" }, self.show_video_menu, 0x38bdf8);
        self.draw_button(lay.btn_menu, "MENU", self.show_launch_menu, 0x22d3ee);
    }

    #[allow(dead_code)]
    fn draw_bottom_dock(&mut self, session: &GameSession, selected: &BTreeSet<usize>) {
        let s = &*session.state;
        let lay = self.layout;
        let fw = self.fb_w;
        let fh = self.fb_h;
        self.fill_rect(0, lay.dock_y0, fw as i32, DOCK_H, 0x0e131d);

        let blue_fac = s.team_faction_id(0) as usize;
        let blue_meta = &FACTION_META[blue_fac % FACTION_META.len()];
        let resolved_actions = resolve_selection_actions(
            s,
            selected,
            0,
            self.ability_mode.armed_action(),
            self.reverse_move_mode,
        );

        // Box 1: Squad & Terrain Inspector
        let ir = lay.inspector_rect;
        self.fill_rect(ir.x, ir.y, ir.w, ir.h, 0x0a0e16);
        self.stroke_rect(ir.x, ir.y, ir.w, ir.h, 0x253247);
        self.fill_rect(ir.x + 1, ir.y + 1, 2, ir.h - 2, blue_meta.primary_rgb);
        let mtx = ((self.mouse_world_x / TILE_PX).clamp(0, MAP_W as i32 - 1)) as usize;
        let mty = ((self.mouse_world_y / TILE_PX).clamp(0, MAP_H as i32 - 1)) as usize;
        let mtp = &TERRAIN_PROPS[s.tile_type[mty * MAP_W + mtx] as usize];
        let mel = match s.tile_elev[mty * MAP_W + mtx] { 2 => "HI", 0 => "LO", _ => "LV1" };
        let max_chars = ((ir.w - 14) / 6).max(16) as usize;
        let clip = |t: String| -> String { if t.len() > max_chars { t[..max_chars].to_string() } else { t } };

        let b_hov = s.building_at_world(self.mouse_world_x, self.mouse_world_y);
        if b_hov >= 0 {
            let hb = b_hov as usize;
            let st = s.b_stories[hb].min(3) as usize;
            let (bcx, bcy) = s.building_center_px(hb);
            let b_vis = self.world_fog_vis(bcx, bcy);
            let occ_known = !self.fog_of_war
                || s.b_team[hb] == 0
                || (b_vis >= 2 && (s.b_team[hb] != 1 || (0..MAX_UNITS).any(|u| s.u_active[u] != 0 && s.u_garrison_bldg[u] == hb as i16 && (s.u_spotted[u] & 1) != 0)));
            let bldg_txt = if self.fog_of_war && b_vis == 0 && s.b_team[hb] != 0 {
                format!("{}F +{}% | UNEXPLORED", st, BLDG_RANGE_PCT[st] - 100)
            } else if occ_known {
                format!("{}F +{}% | HP:{} CAP:{}/{}", st, BLDG_RANGE_PCT[st] - 100, s.b_hp[hb], s.b_occ_cnt[hb], s.b_cap[hb])
            } else {
                format!("{}F +{}% | CAP:?/{}", st, BLDG_RANGE_PCT[st] - 100, s.b_cap[hb])
            };
            draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 5, &clip(bldg_txt), 0xfacc15, 1);
        } else {
            let mtt = s.tile_type[mty * MAP_W + mtx];
            let tcol = if mtt == TERRAIN_WRECK { 0xf97316 } else if mtt == TERRAIN_FORD { 0x38bdf8 } else if mtt == TERRAIN_WATER { 0x0ea5e9 } else { 0x4ade80 };
            draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 5, &clip(format!("{} [{}] {}%CV", mtp.name, mel, (100 - mtp.inf_dmg_pct).max(0))), tcol, 1);
        }
        if selected.is_empty() {
            let mtt = s.tile_type[mty * MAP_W + mtx];
            let spd_txt = if mtt == TERRAIN_WRECK {
                "BLOCKS VEH/MECH | INF COVER 42%".to_string()
            } else if mtt == TERRAIN_WATER {
                format!("DEEP RIVER: MCH WADE {}% ONLY", mtp.speed_wlk_pct)
            } else if mtt == TERRAIN_FORD {
                format!("FORD SPD I:{}% W:{}% M:{}%", mtp.speed_inf_pct, mtp.speed_whl_pct, mtp.speed_wlk_pct)
            } else {
                format!("SPD INF:{}% WHL:{}% MCH:{}%", mtp.speed_inf_pct, mtp.speed_whl_pct, mtp.speed_wlk_pct)
            };
            draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 18, &clip(spd_txt), 0x38bdf8, 1);
            if s.blue_ai == 1 {
                let red_fac = s.team_faction_id(1) as usize;
                let red_meta = &FACTION_META[red_fac % FACTION_META.len()];
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 32, &clip(format!("B:{} ({})", blue_meta.code, session.blue_deck.name)), blue_meta.primary_rgb, 1);
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 45, &clip(format!("R:{} ({})", red_meta.code, session.red_deck.name)), red_meta.primary_rgb, 1);
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 58, &clip(format!("AI VS AI [{}] | F:FOG", AI_DIFF_NAMES[(s.ai_difficulty as usize).min(NUM_AI_DIFFS - 1)])), 0xfacc15, 1);
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 72, &clip("WASD/WHEEL:CAM | MENU:SWAP".to_string()), 0x7c8ea6, 1);
            } else {
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 32, &clip(format!("FORCE: {}", blue_meta.name)), blue_meta.primary_rgb, 1);
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 45, &clip(format!("DECK: {}", session.blue_deck.name)), 0xdce6f2, 1);
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 58, &clip("F1-F7:TABS | R:RADAR | B:ARTY".to_string()), 0x94a3b8, 1);
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 72, &clip("1-0:GRPS | RMB-DRAG:FORM".to_string()), 0x7c8ea6, 1);
            }
        } else if selected.len() == 1 {
            let id = *selected.iter().next().unwrap();
            if s.u_active[id] != 0 {
                let def = &UNIT_DEFS[s.u_type[id] as usize];
                let st = s.u_stress[id];
                let coh = if st < 250 { "HIGH" } else if st < 500 { "NORM" } else if st < 750 { "SHAKEN" } else if st < 950 { "PANIC" } else { "ROUTED" };
                let g_st = Simulation::unit_garrison_stories(s, id);
                let hg = if g_st > 0 { format!(" [{}F]", g_st) } else if (s.u_order_flags[id] & FLAG_HIGH_GROUND) != 0 { " +HI".to_string() } else { String::new() };
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 17, &clip(format!("{} {}{}", def.name, vet_stars(s.u_vet[id]), hg)), def.accent_rgb, 1);
                let utx = ((s.u_x[id] >> (FP_SHIFT + 4)).clamp(0, MAP_W as i32 - 1)) as usize;
                let uty = ((s.u_y[id] >> (FP_SHIFT + 4)).clamp(0, MAP_H as i32 - 1)) as usize;
                let utt = s.tile_type[uty * MAP_W + utx];
                let utp = &TERRAIN_PROPS[utt as usize];
                let cur_spd_pct = match def.move_class {
                    MOVE_INFANTRY => utp.speed_inf_pct,
                    MOVE_WHEEL => utp.speed_whl_pct,
                    MOVE_WALKER => utp.speed_wlk_pct,
                    _ => 100,
                };
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 29, &clip(format!("HP:{}/{} {} SPD:{}%", s.u_hp[id], s.u_max_hp[id], coh, cur_spd_pct)), 0xdce6f2, 1);
                if def.transport_cap > 0 {
                    let cap = def.transport_cap as i32;
                    let cnt = s.u_passenger_cnt[id] as i32;
                    for p in 0..cap {
                        let px = ir.x + 7 + p * 8;
                        let py = ir.y + 42;
                        if p < cnt {
                            self.fill_rect(px, py, 6, 6, 0x22d3ee);
                        } else {
                            self.stroke_rect(px, py, 6, 6, 0x475569);
                        }
                    }
                    let txt_x = ir.x + 9 + cap * 8;
                    let rem_chars = ((ir.x + ir.w - 4 - txt_x) / 6).max(8) as usize;
                    let cargo_s = if cnt > 0 {
                        format!("CARGO {}/{} [U/Y]", cnt, cap)
                    } else {
                        format!("CARGO 0/{} [L:BRD]", cap)
                    };
                    draw_text(&mut self.fb, fw, fh, txt_x, ir.y + 42, clip_str(&cargo_s, rem_chars), 0x34d399, 1);
                    // Display Transport's active special keybind (Mole Burrow [N/P] or Smoke [G]) directly from the Action Registry!
                    let (trn_txt, trn_col) = if let Some(sp) = resolved_actions.iter().find(|a| a.category == ActionCategory::ActiveSpecial) {
                        let c = if sp.ready || sp.active_or_armed { sp.fg_rgb } else { 0x94a3b8 };
                        (format!("{} | F{}/S{}", sp.inspector_label, def.front_armor, def.side_armor), c)
                    } else {
                        (format!("F{}/S{}/R{} AM:{} | [H] STEALTH", def.front_armor, def.side_armor, def.rear_armor, s.u_ammo[id]), 0xfacc15)
                    };
                    draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 55, &clip(trn_txt), trn_col, 1);
                } else {
                    let l3 = if g_st > 0 {
                        format!("GARRISON RNG:{}PX | [E] EVAC", Simulation::unit_effective_range_px(s, id, 1))
                    } else if utt == TERRAIN_WATER {
                        format!("WADING RIVER ({}% SPD)", cur_spd_pct)
                    } else if utt == TERRAIN_FORD {
                        format!("CROSSING FORD ({}% SPD)", cur_spd_pct)
                    } else if def.front_armor > 0 {
                        format!("F{}/S{}/R{} ERA:{} AM:{}", def.front_armor, def.side_armor, def.rear_armor, s.u_era[id], s.u_ammo[id])
                    } else {
                        format!("{} AM:{} ({}M)", def.role, s.u_ammo[id], def.squad_size)
                    };
                    draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 42, &clip(l3), 0xfacc15, 1);

                    // Context special hotkey line: driven directly by `resolve_selection_actions`!
                    if s.u_stealth_mode[id] != 0 {
                        draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 55, &clip("[H] STEALTH: HIDDEN (0 AOC)".to_string()), 0xc4b5fd, 1);
                    } else if let Some(act) = resolved_actions.iter().find(|a| {
                        a.category == ActionCategory::ActiveSpecial
                            || a.id == ActionId::RadarToggle
                            || a.id == ActionId::FirePosHe
                    }) {
                        let c = if act.ready || act.active_or_armed { act.fg_rgb } else { 0x94a3b8 };
                        draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 55, &clip(act.inspector_label.clone()), c, 1);
                    } else {
                        let (aff_lbl, aff_col, _) = affinity_badge(def.terrain_affinity);
                        let (chips, n_chips) = collect_trait_chips(def.traits);
                        let mut line = format!("[{}]", aff_lbl);
                        for (clbl, _) in chips.iter().take(n_chips.min(3)) {
                            line.push(' ');
                            line.push_str(clbl);
                        }
                        if !def.is_air {
                            line.push_str(" | [H] STL");
                        }
                        draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 55, &clip(line), aff_col, 1);
                    }
                }
                // Compact bottom counterplay / range line inside 90px inspector
                let rng_s = if def.range_px > 0 {
                    format!("RNG:{} AP:{} DMG:{}", def.range_px, def.pen, def.damage)
                } else {
                    "LOGISTICS / SUPPORT".to_string()
                };
                draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 72, &clip(rng_s), 0x94a3b8, 1);
            }
        } else {
            draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 18, &clip(format!("{} SQUADS | FORM:{}", selected.len(), formation_label(self.active_formation))), 0x22d3ee, 1);
            draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 32, &clip("RMB-DRAG:LINE | T:FORM | CTRL+1-0".to_string()), 0x94a3b8, 1);
            draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 46, &clip("U:DROP Y:DROP-AT L:BRD Z:REV".to_string()), 0xfacc15, 1);
            draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 60, &clip("R:RADAR AA | B:ARTY FIRE POS".to_string()), 0xf97316, 1);
            draw_text(&mut self.fb, fw, fh, ir.x + 7, ir.y + 74, &clip("Q:ATK-MOVE | X:STOP | E:EVAC".to_string()), 0x7c8ea6, 1);
        }

        // Box 2: WARNO 7-Tab Call-In Bar (F1 LOG .. F7 VTL + Live Unit Cards from Player Deck!)
        let dr = lay.deck_rect;
        self.fill_rect(dr.x, dr.y, dr.w, dr.h, 0x0a0e16);
        self.stroke_rect(dr.x, dr.y, dr.w, dr.h, 0x253247);

        let card_cnt = (s.deck_card_cnt[0].max(0) as usize).min(MAX_DECK_CARDS);
        let mut tab_rem_totals = [0u16; NUM_TABS];
        let mut tab_card_slots: [Vec<u8>; NUM_TABS] = std::array::from_fn(|_| Vec::new());
        for slot in 0..card_cnt {
            let ut = s.deck_unit[0][slot];
            if (ut as usize) < NUM_UNIT_TYPES {
                let t = (UNIT_DEFS[ut as usize].tab as usize) % NUM_TABS;
                tab_card_slots[t].push(slot as u8);
                tab_rem_totals[t] = tab_rem_totals[t].saturating_add(s.deck_rem[0][slot] as u16);
            }
        }

        // Row 1 inside deck_rect: 7 WARNO Category Tabs + [T] Formation Mode button!
        let active_tab = (self.active_deck_tab as usize) % NUM_TABS;
        for t in 0..NUM_TABS {
            let tr = lay.tab_btns[t];
            let is_act = t == active_tab;
            let hov = tr.contains(self.mouse_fb_x, self.mouse_fb_y);
            let empty = tab_rem_totals[t] == 0;
            let bg = if is_act { 0x10283b } else if hov { 0x172436 } else { 0x0d1420 };
            let border = if is_act { blue_meta.primary_rgb } else if hov { 0x67e8f9 } else if empty { 0x1b2433 } else { 0x26354d };
            let fg = if is_act { 0xffffff } else if empty { 0x475569 } else if hov { 0x67e8f9 } else { 0xcbd5e1 };
            self.fill_rect(tr.x, tr.y, tr.w, tr.h, bg);
            self.stroke_rect(tr.x, tr.y, tr.w, tr.h, border);
            if is_act {
                self.fill_rect(tr.x + 1, tr.y + 1, tr.w - 2, 2, blue_meta.primary_rgb);
            }
            let short_tab = if t == TAB_AA as usize && tr.w < 74 { "AA" } else { TAB_NAMES[t] };
            let lbl = if tr.w >= 82 {
                format!("F{} {}:{}", t + 1, short_tab, tab_rem_totals[t])
            } else if tr.w >= 62 {
                format!("F{} {}", t + 1, short_tab)
            } else {
                short_tab.to_string()
            };
            draw_text_centered(&mut self.fb, fw, fh, tr.x + tr.w / 2, tr.y + 6, &lbl, fg, 1);
        }
        {
            let fr = lay.btn_formation;
            let hover = fr.contains(self.mouse_fb_x, self.mouse_fb_y);
            self.fill_rect(fr.x, fr.y, fr.w, fr.h, if hover { 0x123044 } else { 0x0d1b29 });
            self.stroke_rect(fr.x, fr.y, fr.w, fr.h, if hover { 0x67e8f9 } else { 0x22d3ee });
            let flbl = if fr.w >= 82 {
                format!("[T] {}", formation_label(self.active_formation))
            } else {
                format!("T:{}", formation_label(self.active_formation))
            };
            draw_text_centered(&mut self.fb, fw, fh, fr.x + fr.w / 2, fr.y + 6, &flbl, 0x4ade80, 1);
        }

        // Row 2 inside deck_rect: Compact WARNO Unit Cards for Active Tab!
        let active_slots = &tab_card_slots[active_tab];
        let n_show = active_slots.len().min(8);
        self.layout.callin_card_cnt = n_show;
        let tray_y = dr.y + 22;
        let tray_h = (dr.h - 25).max(58);
        if n_show == 0 {
            draw_text_centered(
                &mut self.fb,
                fw,
                fh,
                dr.x + dr.w / 2,
                tray_y + tray_h / 2 - 4,
                &format!("NO {} CARDS IN ACTIVE BATTLEGROUP", TAB_NAMES[active_tab]),
                0x64748b,
                1,
            );
        } else {
            let cgap = if dr.w >= 620 { 4 } else { 3 };
            let avail_w = dr.w - 8;
            let cw = ((avail_w - ((n_show as i32) - 1) * cgap) / (n_show as i32)).clamp(52, 114);
            let cx0 = dr.x + 4;
            for (k, &slot) in active_slots.iter().take(n_show).enumerate() {
                let r = Rect::new(cx0 + (k as i32) * (cw + cgap), tray_y, cw, tray_h);
                self.layout.callin_card_rects[k] = (r, slot);
                let si = slot as usize;
                let ut = s.deck_unit[0][si];
                let trn = s.deck_trn[0][si];
                let vet = s.deck_vet[0][si];
                let rem = s.deck_rem[0][si];
                let max_a = s.deck_max[0][si];
                let mut total_cost = UNIT_DEFS[ut as usize].cost;
                if trn != NO_TRANSPORT && (trn as usize) < NUM_UNIT_TYPES {
                    total_cost += UNIT_DEFS[trn as usize].cost;
                }
                let is_sel = matches!(self.ability_mode, AbilityMode::SpawnCard(cs) if cs == slot);
                let is_hov = r.contains(self.mouse_fb_x, self.mouse_fb_y);
                let disabled = rem == 0 || s.req[0] < total_cost;
                self.draw_unit_card(
                    r,
                    UnitCardVisual {
                        unit_type: ut,
                        vet,
                        transport_type: trn,
                        avail_rem: rem,
                        avail_max: max_a,
                        show_ratio: true,
                        deploy_cost: total_cost,
                        selected: is_sel,
                        hovered: is_hov,
                        disabled,
                        compact: true,
                        badge_right: None,
                        platoon_badge: {
                            let p = s.deck_platoon[0][si];
                            if (p as usize) < MAX_PLATOONS { Some(p) } else { None }
                        },
                        hotkey_idx: Some((k + 1) as u8),
                        team: 0,
                    },
                );
            }
        }

        // Box 3: Context-Aware Always-Visible Keyboard Reference (updates live for selected unit specials! Clickable -> [K]!)
        let cr = lay.controls_rect;
        if cr.w > 0 {
            let hov = cr.contains(self.mouse_fb_x, self.mouse_fb_y);
            self.fill_rect(cr.x, cr.y, cr.w, cr.h, if hov { 0x111a28 } else { 0x0a0e16 });
            self.stroke_rect(cr.x, cr.y, cr.w, cr.h, if hov { 0xfacc15 } else if !selected.is_empty() { 0x38bdf8 } else { 0x253247 });
            let cm = ((cr.w - 10) / 6).max(16) as usize;
            if !resolved_actions.is_empty() {
                let sp_keys: Vec<&str> = resolved_actions
                    .iter()
                    .filter(|a| {
                        a.category == ActionCategory::ActiveSpecial
                            || matches!(a.id, ActionId::RadarToggle | ActionId::FirePosHe)
                    })
                    .map(|a| a.short_key)
                    .collect();
                let has_gnd = resolved_actions.iter().any(|a| a.id == ActionId::StealthToggle);
                let has_trn = resolved_actions.iter().any(|a| matches!(a.id, ActionId::UnloadNow | ActionId::UnloadAt));
                let has_gar = resolved_actions.iter().any(|a| a.id == ActionId::Evacuate);
                let has_brd = resolved_actions.iter().any(|a| a.id == ActionId::Board);
                let l1 = if !sp_keys.is_empty() {
                    format!("SP: {}", sp_keys.join(" "))
                } else if has_gnd {
                    "H:STEALTH  T:FORM".to_string()
                } else {
                    "AIR: Q:ATK X:STOP".to_string()
                };
                let l2 = if has_trn {
                    "U:DROP Y:AT L:BRD".to_string()
                } else if has_gar {
                    "E:EVAC  H:STEALTH".to_string()
                } else if has_brd {
                    "L:BOARD RMB:GARR".to_string()
                } else {
                    "RMB-DRAG:FORM [T]".to_string()
                };
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 6,  clip_str(&l1, cm), 0xfacc15, 1);
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 19, clip_str(&l2, cm), 0x34d399, 1);
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 32, clip_str("Q:ATK Z:REV X:STP", cm), 0x38bdf8, 1);
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 45, clip_str("H:STL 1-0:GRPS", cm), 0xc4b5fd, 1);
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 58, clip_str("F1-F7:TAB ALT1-8", cm), 0x94a3b8, 1);
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 72, clip_str("[K] ALL KEYS [V]", cm), 0x67e8f9, 1);
            } else {
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 6,  clip_str("F1-F7:TABS ALT+1-8", cm), 0x38bdf8, 1);
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 19, clip_str("1-0:GRPS CTRL:SET", cm), 0x67e8f9, 1);
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 32, clip_str("J/P/N/G:SPECIALS", cm), 0xfacc15, 1);
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 45, clip_str("H:STL R:RDR B:ART", cm), 0xf97316, 1);
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 58, clip_str("U:DRP Y:AT L:BRD", cm), 0x34d399, 1);
                draw_text(&mut self.fb, fw, fh, cr.x + 5, cr.y + 72, clip_str("[K] ALL KEYS [V]", cm), 0xdce6f2, 1);
            }
        }

        // Box 4: Interactive Elevation-Shaded Minimap (precomputed X-LUT + SWAR blending!)
        self.draw_minimap_into(s, lay.minimap_rect);
    }

    pub(crate) fn draw_minimap_into(&mut self, s: &SimState, mr: Rect) {
        let lay = self.layout;
        let fw = self.fb_w;
        self.fill_rect(mr.x, mr.y, mr.w, mr.h, 0x070a0f);
        let mut zcols = [0x94a3b8u32; NUM_SECTORS];
        for k in 0..NUM_SECTORS {
            zcols[k] = if s.sec_contested[k] != 0 {
                0xe2e8f0
            } else if s.sec_owner[k] == 0 {
                0x22d3ee
            } else if s.sec_owner[k] == 1 {
                0xf87171
            } else {
                0x94a3b8
            };
        }
        let mw = (mr.w.max(0) as usize).min(256);
        let mut x_tx = [0usize; 256];
        let mut x_ax0 = [0usize; 256];
        let mut x_ax1 = [0usize; 256];
        let mut x_ta = [0.0f32; 256];
        let inv_mw_aoc = (AOC_W as f32) / (mr.w.max(1) as f32);
        for px in 0..mw {
            x_tx[px] = (((px as i32) * MAP_W as i32) / mr.w).clamp(0, MAP_W as i32 - 1) as usize;
            let afx = (((px as f32) + 0.5) * inv_mw_aoc - 0.5).clamp(0.0, (AOC_W - 1) as f32);
            let ax0 = afx.floor() as usize;
            x_ax0[px] = ax0;
            x_ax1[px] = (ax0 + 1).min(AOC_W - 1);
            x_ta[px] = afx - (ax0 as f32);
        }
        let inv_mh_aoc = (AOC_H as f32) / (mr.h.max(1) as f32);
        for py in 0..mr.h {
            let ty = ((py * MAP_H as i32) / mr.h).clamp(0, MAP_H as i32 - 1) as usize;
            let afy = (((py as f32) + 0.5) * inv_mh_aoc - 0.5).clamp(0.0, (AOC_H - 1) as f32);
            let ay0 = afy.floor() as usize;
            let ay1 = (ay0 + 1).min(AOC_H - 1);
            let ty_a = afy - (ay0 as f32);
            let ity_a = 1.0 - ty_a;
            let aoc_r0 = ay0 * AOC_W;
            let aoc_r1 = ay1 * AOC_W;
            let map_row = ty * MAP_W;
            let drow = ((mr.y + py) as usize) * fw + (mr.x as usize);
            let dst_row = &mut self.fb[drow..(drow + mw)];
            for px in 0..mw {
                let tx = x_tx[px];
                let ax0 = x_ax0[px];
                let ax1 = x_ax1[px];
                let tx_a = x_ta[px];
                let idx = map_row + tx;
                let mut col = self.mini_cache[idx];
                let z = s.tile_zone[idx];
                if z >= 0 && (z as usize) < NUM_SECTORS {
                    let zk = z as usize;
                    let on_z_edge = (tx > 0 && s.tile_zone[idx - 1] != z)
                        || (tx + 1 < MAP_W && s.tile_zone[idx + 1] != z)
                        || (ty > 0 && s.tile_zone[idx - MAP_W] != z)
                        || (ty + 1 < MAP_H && s.tile_zone[idx + MAP_W] != z);
                    let is_split = s.sec_contested[zk] != 0;
                    if is_split {
                        let a00 = s.aoc_val[aoc_r0 + ax0] as f32;
                        let a10 = s.aoc_val[aoc_r0 + ax1] as f32;
                        let a01 = s.aoc_val[aoc_r1 + ax0] as f32;
                        let a11 = s.aoc_val[aoc_r1 + ax1] as f32;
                        let av = (a00 + (a10 - a00) * tx_a) * ity_a + (a01 + (a11 - a01) * tx_a) * ty_a;
                        let is_hot_px = a00.max(a10).max(a01).max(a11) >= 16.0
                            && a00.min(a10).min(a01).min(a11) <= -16.0
                            && av.abs() < 24.0;
                        let zc = if is_hot_px {
                            0xe2e8f0
                        } else if av >= 12.0 {
                            0x22d3ee
                        } else if av <= -12.0 && (!self.fog_of_war || self.fog_vis[idx] > 0) {
                            0xf87171
                        } else {
                            0x94a3b8
                        };
                        col = blend_alpha(col, zc, if on_z_edge { 215 } else if is_hot_px { 195 } else { 52 });
                    } else {
                        col = blend_alpha(col, zcols[zk], if on_z_edge { 210 } else { 36 });
                    }
                }
                if self.fog_of_war {
                    let vis = self.fog_blur[idx] as u32;
                    if vis < 252 {
                        let inv = 256 - vis;
                        let rb = (((col & 0x00FF_00FF) * vis + 0x0004_0012 * inv) >> 8) & 0x00FF_00FF;
                        let g = (((col & 0x0000_FF00) * vis + 0x0000_0800 * inv) >> 8) & 0x0000_FF00;
                        col = rb | g;
                    }
                }
                dst_row[px] = col;
            }
        }
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_state[i] == STATE_EMBARKED { continue; }
            if self.fog_of_war && s.u_team[i] == 1 && (s.u_spotted[i] & 1) == 0 { continue; }
            let mx = mr.x + ((s.u_x[i] >> FP_SHIFT) * mr.w) / WORLD_W_PX;
            let my = mr.y + ((s.u_y[i] >> FP_SHIFT) * mr.h) / WORLD_H_PX;
            let col = if s.u_team[i] == 0 { 0x38bdf8 } else { 0xf87171 };
            self.fill_rect(mx - 1, my - 1, 2, 2, col);
        }
        let (cwx, cwy) = self.fb_to_world(lay.view_w / 2, lay.map_y0 + lay.view_h / 2);
        let cmx = mr.x + (cwx * mr.w) / WORLD_W_PX;
        let cmy = mr.y + (cwy * mr.h) / WORLD_H_PX;
        let bw = (((lay.view_w as f32) / (ISO_W as f32 * self.zoom)) * (mr.w as f32)).clamp(10.0, mr.w as f32) as i32;
        let bh = (((lay.view_h as f32) / (ISO_H as f32 * self.zoom)) * (mr.h as f32)).clamp(7.0, mr.h as f32) as i32;
        self.stroke_rect((cmx - bw / 2).clamp(mr.x, mr.x + mr.w - bw), (cmy - bh / 2).clamp(mr.y, mr.y + mr.h - bh), bw, bh, 0xfacc15);
        self.stroke_rect(mr.x, mr.y, mr.w, mr.h, 0x253247);
    }

    #[allow(dead_code)]
    fn draw_launch_overlay(&mut self) {
        let lay = self.layout;
        let fw = self.fb_w;
        let fh = self.fb_h;
        self.fill_rect_alpha(0, lay.map_y0, fw as i32, lay.view_h, 0x05080e, 208);
        let card = lay.launch_card;
        let compact = card.h < 490;
        self.fill_rect(card.x, card.y, card.w, card.h, 0x0c1321);
        self.stroke_rect(card.x, card.y, card.w, card.h, 0x22d3ee);
        self.stroke_rect(card.x + 2, card.y + 2, card.w - 4, card.h - 4, 0x164e63);

        draw_text_shadow(&mut self.fb, fw, fh, card.x + 16, card.y + 13, "NEON ORDER // STRATEGIC RTS", 0x22d3ee, if card.w >= 680 { 2 } else { 1 });
        self.draw_button(lay.launch_btn_armory, "ARMORY / DECKS [A]", self.show_armory, 0xfacc15);
        self.draw_button(lay.launch_btn_keys, "KEYS [K]", self.show_keys_overlay, 0x67e8f9);
        self.draw_button(lay.launch_btn_video, "VIDEO [V]", false, 0x38bdf8);

        if !compact {
            draw_text(&mut self.fb, fw, fh, card.x + 16, card.y + 34, "ROGUE-AI BATTLEGROUPS | 240X240 WARNO-SCALE MAPS | 50-AP DECKS", 0x94a3b8, 1);
            draw_text(&mut self.fb, fw, fh, card.x + 16, card.y + 50, "1. SELECT THEATER OF OPERATIONS:", 0xfacc15, 1);
        }

        for (idx, m) in MAPS.iter().enumerate() {
            let r = lay.launch_map_tabs[idx];
            let active = self.selected_map_id == idx as i32;
            let hover = r.contains(self.mouse_fb_x, self.mouse_fb_y);
            self.fill_rect(r.x, r.y, r.w, r.h, if active { 0x123045 } else if hover { 0x162234 } else { 0x09101b });
            self.stroke_rect(r.x, r.y, r.w, r.h, if active { 0x22d3ee } else if hover { 0x67e8f9 } else { 0x26354d });
            if r.h >= 30 {
                draw_text_centered(&mut self.fb, fw, fh, r.x + r.w / 2, r.y + 6, m.code, if active { 0x22d3ee } else { 0xdce6f2 }, 1);
                let tag = match idx { 0 => "3-LANE COMBINED ARMS", 1 => "URBAN RIVER WARFARE", _ => "AIRFIELD ARMOR & MESA" };
                draw_text_centered(&mut self.fb, fw, fh, r.x + r.w / 2, r.y + 19, tag, 0x7c8ea6, 1);
            } else {
                draw_text_centered(&mut self.fb, fw, fh, r.x + r.w / 2, r.y + 9, m.code, if active { 0x22d3ee } else { 0xdce6f2 }, 1);
            }
        }

        // Section 2: Blue Force & Red Force Faction + Saved Army Selectors!
        if !compact {
            draw_text(&mut self.fb, fw, fh, card.x + 16, lay.launch_blue_panel.y - 11, "2. SELECT ROGUE-AI FACTIONS & SAVED BATTLEGROUPS:", 0xfacc15, 1);
        }
        let blue_deck = self.armory.launch_deck_for(0);
        let red_deck = self.armory.launch_deck_for(1);
        let blue_fac_id = self.armory.blue_faction;
        let red_fac_id = self.armory.red_faction;
        let blue_hdr = if self.launch_ai_vs_ai { "BLUE FORCE (AI COMMANDER 1)" } else { "BLUE FORCE (YOU - PLAYER)" };
        let red_hdr = if self.launch_ai_vs_ai { "RED FORCE (AI COMMANDER 2)" } else { "RED FORCE (ENEMY AI)" };
        let sides = [
            (0u8, blue_hdr, 0x38bdf8, blue_fac_id, &blue_deck, lay.launch_blue_panel, lay.launch_blue_fac_btns, lay.launch_blue_army_prev, lay.launch_blue_army_box, lay.launch_blue_army_next),
            (1u8, red_hdr, 0xf87171, red_fac_id, &red_deck, lay.launch_red_panel, lay.launch_red_fac_btns, lay.launch_red_army_prev, lay.launch_red_army_box, lay.launch_red_army_next),
        ];
        for &(_team, header, team_col, fac_id, deck, panel, fbtns, prev_r, box_r, next_r) in &sides {
            let meta = &FACTION_META[(fac_id as usize) % NUM_LAUNCH_FACTIONS];
            self.fill_rect(panel.x, panel.y, panel.w, panel.h, 0x090f1a);
            self.stroke_rect(panel.x, panel.y, panel.w, panel.h, 0x26354d);
            self.fill_rect(panel.x + 1, panel.y + 1, panel.w - 2, 2, meta.primary_rgb);

            draw_text(&mut self.fb, fw, fh, panel.x + 8, panel.y + 7, header, team_col, 1);
            let ap_lbl = format!("AP:{}/{}", deck.used_ap(), MAX_DECK_AP);
            draw_text(&mut self.fb, fw, fh, panel.x + panel.w - (ap_lbl.len() as i32) * 6 - 8, panel.y + 7, &ap_lbl, if deck.validate().is_ok() { 0x4ade80 } else { 0xf87171 }, 1);

            for fi in 0..NUM_LAUNCH_FACTIONS {
                let fm = &FACTION_META[fi];
                self.draw_button(fbtns[fi], fm.code, fac_id == fi as u8, fm.primary_rgb);
            }
            self.draw_button(prev_r, "<", false, meta.primary_rgb);
            self.fill_rect(box_r.x, box_r.y, box_r.w, box_r.h, 0x0d1726);
            self.stroke_rect(box_r.x, box_r.y, box_r.w, box_r.h, meta.primary_rgb);
            let max_ac = ((box_r.w - 10) / 6).max(10) as usize;
            draw_text_centered(&mut self.fb, fw, fh, box_r.x + box_r.w / 2, box_r.y + (box_r.h - 7) / 2, clip_str(&deck.name, max_ac), 0xffffff, 1);
            self.draw_button(next_r, ">", false, meta.primary_rgb);

            let max_pc = ((panel.w - 16) / 6).max(20) as usize;
            let info_y = box_r.y + box_r.h + 6;
            if panel.h >= 104 {
                let motto_line = format!("{} - {}", meta.name, meta.motto);
                draw_text(&mut self.fb, fw, fh, panel.x + 8, info_y, clip_str(&motto_line, max_pc), meta.primary_rgb, 1);
                draw_text(&mut self.fb, fw, fh, panel.x + 8, info_y + 12, clip_str(meta.doctrine, max_pc), 0x94a3b8, 1);
                let stat_s = format!("{} CARDS | {} UNITS | {}", deck.cards.len(), deck.total_units(), if deck.validate().is_ok() { "BATTLE READY" } else { "NEEDS CMD" });
                draw_text(&mut self.fb, fw, fh, panel.x + 8, info_y + 24, clip_str(&stat_s, max_pc), if deck.validate().is_ok() { 0x4ade80 } else { 0xf87171 }, 1);
            } else {
                let stat_s = format!("{} | {} CARDS | {}U", meta.code, deck.cards.len(), deck.total_units());
                draw_text(&mut self.fb, fw, fh, panel.x + 8, info_y, clip_str(&stat_s, max_pc), meta.primary_rgb, 1);
            }
        }

        // Section 3: AI Commander Difficulty (Throttled APM + Art-of-War Squad Playbook, Zero Cheats!)
        if !compact {
            draw_text(
                &mut self.fb,
                fw,
                fh,
                card.x + 16,
                lay.launch_diff_btns[0].y - 11,
                "3. AI COMMANDER DIFFICULTY (ZERO MAPHACK - THROTTLED APM & SQUAD AI):",
                0xfacc15,
                1,
            );
        }
        let diff_colors: [u32; NUM_AI_DIFFS] = [0x4ade80, 0x38bdf8, 0xfacc15, 0xf87171];
        let diff_docs: [&str; NUM_AI_DIFFS] = ["BASIC LINE", "SQUADS+FLANK", "RAIDS+SMOKE", "ART OF WAR"];
        for di in 0..NUM_AI_DIFFS {
            let r = lay.launch_diff_btns[di];
            let active = self.selected_ai_diff == di as u8;
            let hover = r.contains(self.mouse_fb_x, self.mouse_fb_y);
            let accent = diff_colors[di];
            self.fill_rect(
                r.x,
                r.y,
                r.w,
                r.h,
                if active { 0x13283c } else if hover { 0x162234 } else { 0x09101b },
            );
            self.stroke_rect(
                r.x,
                r.y,
                r.w,
                r.h,
                if active { accent } else if hover { 0x94a3b8 } else { 0x26354d },
            );
            if active {
                self.fill_rect(r.x + 1, r.y + 1, r.w - 2, 2, accent);
            }
            if r.h >= 28 {
                draw_text_centered(
                    &mut self.fb,
                    fw,
                    fh,
                    r.x + r.w / 2,
                    r.y + 6,
                    AI_DIFF_NAMES[di],
                    if active { accent } else { 0xe2e8f0 },
                    1,
                );
                let sub = format!("{} | {}", AI_DIFF_SUBS[di], diff_docs[di]);
                let max_sc = ((r.w - 10) / 6).max(10) as usize;
                draw_text_centered(
                    &mut self.fb,
                    fw,
                    fh,
                    r.x + r.w / 2,
                    r.y + 18,
                    clip_str(&sub, max_sc),
                    if active { 0xdce6f2 } else { 0x7c8ea6 },
                    1,
                );
            } else {
                let lbl = format!("{} ({})", AI_DIFF_NAMES[di], AI_DIFF_SUBS[di]);
                let max_sc = ((r.w - 8) / 6).max(8) as usize;
                draw_text_centered(
                    &mut self.fb,
                    fw,
                    fh,
                    r.x + r.w / 2,
                    r.y + (r.h - 7) / 2,
                    clip_str(&lbl, max_sc),
                    if active { accent } else { 0xdce6f2 },
                    1,
                );
            }
        }

        // Section 4: Single Unified Mode — Match Type Toggle (HUMAN VS AI | AI VS AI) + Launch CTA!
        if !compact {
            draw_text(
                &mut self.fb,
                fw,
                fh,
                card.x + 16,
                lay.launch_match_type_btns[0].y - 11,
                "4. MATCH TYPE (CONQUEST SKIRMISH - PACED DEPLOY + ADAPTIVE AI TO 2,000 VP):",
                0xfacc15,
                1,
            );
        }
        let d_name = AI_DIFF_NAMES[(self.selected_ai_diff as usize) % NUM_AI_DIFFS];
        let m_code = MAPS[(self.selected_map_id as usize) % NUM_MAPS].code;
        let b_deck_short = clip_str(&blue_deck.name, 24);
        let r_deck_short = clip_str(&red_deck.name, 24);
        let match_opts = [
            (
                false,
                "[1] PLAYER COMMAND",
                "HUMAN VS AI",
                format!("PLAY {} VS {} [{} AI]", b_deck_short, r_deck_short, d_name),
                "PRE-BATTLE DEPLOY BELTS | FOG OF WAR | ADAPTIVE OPFOR".to_string(),
                0x38bdf8u32,
            ),
            (
                true,
                "[2] LIVE THEATER SPECTATOR",
                "AI VS AI",
                format!("{} VS {} [{} AI]", b_deck_short, r_deck_short, d_name),
                "WATCH BOTH AIs DEPLOY IN REAL TIME & ADAPT MID-BATTLE!".to_string(),
                0xfacc15u32,
            ),
        ];
        for (i, &(is_ai_opt, tag, title, ref d1, ref d2, accent)) in match_opts.iter().enumerate() {
            let r = lay.launch_match_type_btns[i];
            let active = self.launch_ai_vs_ai == is_ai_opt;
            let hover = r.contains(self.mouse_fb_x, self.mouse_fb_y);
            self.fill_rect(r.x, r.y, r.w, r.h, if active { 0x102234 } else if hover { 0x131d2c } else { 0x0a101b });
            self.stroke_rect(r.x, r.y, r.w, r.h, if active { accent } else if hover { 0x64748b } else { 0x26354d });
            if active {
                self.fill_rect(r.x + 1, r.y + 1, r.w - 2, 3, accent);
            }
            let max_mc = ((r.w - 20) / 6).max(16) as usize;
            let badge = if active { format!("{}  [SELECTED]", tag) } else { tag.to_string() };
            draw_text(&mut self.fb, fw, fh, r.x + 10, r.y + 8, clip_str(&badge, max_mc), if active { accent } else { 0x94a3b8 }, 1);
            draw_text_shadow(&mut self.fb, fw, fh, r.x + 10, r.y + 22, clip_str(title, max_mc), if active { 0xffffff } else { 0xcbd5e1 }, 1);
            if r.h >= 60 {
                draw_text(&mut self.fb, fw, fh, r.x + 10, r.y + 38, clip_str(d1, max_mc), if active { 0xdce6f2 } else { 0x7c8ea6 }, 1);
                draw_text(&mut self.fb, fw, fh, r.x + 10, r.y + 50, clip_str(d2, max_mc), if active { 0x94a3b8 } else { 0x64748b }, 1);
            } else if r.h >= 46 {
                draw_text(&mut self.fb, fw, fh, r.x + 10, r.y + 36, clip_str(d1, max_mc), if active { 0xdce6f2 } else { 0x7c8ea6 }, 1);
            }
        }

        // Primary Single-Mode Launch Button
        let sb = lay.launch_start_btn;
        let sb_hov = sb.contains(self.mouse_fb_x, self.mouse_fb_y);
        self.fill_rect(sb.x, sb.y, sb.w, sb.h, if sb_hov { 0x103b2a } else { 0x09241a });
        self.stroke_rect(sb.x, sb.y, sb.w, sb.h, if sb_hov { 0x86efac } else { 0x4ade80 });
        self.fill_rect(sb.x + 1, sb.y + 1, sb.w - 2, 2, 0x4ade80);
        let cta_title = if self.launch_ai_vs_ai {
            "LAUNCH CONQUEST SKIRMISH // AI VS AI SPECTATOR  [SPACE / ENTER]"
        } else {
            "LAUNCH CONQUEST SKIRMISH // HUMAN VS AI  [SPACE / ENTER]"
        };
        let cta_sub = format!(
            "{}  |  {}  VS  {}  |  {} AI  |  PACED DEPLOY + FLEXIBLE AI",
            m_code, b_deck_short, r_deck_short, d_name
        );
        let max_sc = ((sb.w - 20) / 6).max(24) as usize;
        if sb.h >= 48 {
            draw_text_shadow(&mut self.fb, fw, fh, sb.x + (sb.w - (clip_str(cta_title, max_sc).len() as i32) * 6) / 2, sb.y + 12, clip_str(cta_title, max_sc), 0x4ade80, 1);
            draw_text_centered(&mut self.fb, fw, fh, sb.x + sb.w / 2, sb.y + 28, clip_str(&cta_sub, max_sc), 0xdce6f2, 1);
        } else {
            draw_text_centered(&mut self.fb, fw, fh, sb.x + sb.w / 2, sb.y + 8, clip_str(cta_title, max_sc), 0x4ade80, 1);
            draw_text_centered(&mut self.fb, fw, fh, sb.x + sb.w / 2, sb.y + 22, clip_str(&cta_sub, max_sc), 0xdce6f2, 1);
        }

        let sel_sub = MAPS[(self.selected_map_id as usize) % NUM_MAPS].subtitle;
        if !compact {
            draw_text_centered(&mut self.fb, fw, fh, card.x + card.w / 2, card.y + card.h - 32, sel_sub, 0x67e8f9, 1);
        }
        draw_text_centered(
            &mut self.fb,
            fw,
            fh,
            card.x + card.w / 2,
            card.y + card.h - 17,
            "[A] ARMORY | F1-F7:CALL-IN TABS | [R] RADAR | [B] ARTY POS | [K] KEYS",
            0x4ade80,
            1,
        );
    }

    #[allow(dead_code)]
    fn draw_keys_overlay(&mut self) {
        let lay = self.layout;
        let fw = self.fb_w;
        let fh = self.fb_h;
        self.fill_rect_alpha(0, lay.map_y0, fw as i32, lay.view_h, 0x04070d, 215);
        let c = lay.keys_card;
        self.fill_rect(c.x, c.y, c.w, c.h, 0x0c1322);
        self.stroke_rect(c.x, c.y, c.w, c.h, 0xfacc15);
        self.stroke_rect(c.x + 2, c.y + 2, c.w - 4, c.h - 4, 0x3b3010);

        draw_text_shadow(&mut self.fb, fw, fh, c.x + 18, c.y + 12, "NEON ORDER // TACTICAL KEYBOARD & MOUSE COMMANDS", 0xfacc15, 1);
        self.fill_rect(c.x + 16, c.y + 25, c.w - 32, 1, 0x253247);

        let col_l = c.x + 18;
        let col_r = c.x + c.w / 2 + 6;
        let key_col_w = 82;
        let max_ch = (((c.w / 2) - 24 - key_col_w) / 6).max(16) as usize;
        let clip_s = |s: &'static str| if s.len() > max_ch { &s[..max_ch] } else { s };
        let row_step = if c.h >= 340 { 14 } else { 12 };

        // Left Column: Squad Groups + Movement & Formations
        let mut y = c.y + 34;
        draw_text(&mut self.fb, fw, fh, col_l, y, "SQUAD CONTROL GROUPS & SELECTION", 0x22d3ee, 1);
        y += 14;
        for (k, d) in [
            ("1-9, 0",       "SELECT GROUP (2X TAP = CENTER CAM)"),
            ("CTRL + 1-0",   "ASSIGN SELECTED SQUADS TO GROUP"),
            ("SHIFT + 1-0",  "ADD SELECTED SQUADS INTO GROUP"),
            ("LMB / DRAG",   "SELECT / BOX (2X = ALL SAME TYPE)"),
        ] {
            draw_text(&mut self.fb, fw, fh, col_l, y, k, 0xfacc15, 1);
            draw_text(&mut self.fb, fw, fh, col_l + key_col_w, y, clip_s(d), 0xdce6f2, 1);
            y += row_step;
        }

        y += 10;
        draw_text(&mut self.fb, fw, fh, col_l, y, "MOVEMENT, FORMATIONS & DEPLOY", 0x4ade80, 1);
        y += 14;
        for (k, d) in [
            ("RMB / DRAG",   "MOVE / DRAG FORMATION FACING LINE"),
            ("T",            "CYCLE FORM (KEEP/LINE/WEDGE/COL/SPRD)"),
            ("Q",            "ATTACK-MOVE (ENGAGE ON SIGHT)"),
            ("Z",            "REVERSE MOVE (HOLD W/ RMB OR TOGGLE)"),
            ("X",            "STOP / HALT SELECTED SQUADS"),
            ("DEPLOY RMB",   "INSTANT PLACE IN LEGAL BELT (SHIFT=Q)"),
            ("SPACE",        "LAUNCH BATTLE (DEPLOY) / PAUSE"),
        ] {
            draw_text(&mut self.fb, fw, fh, col_l, y, k, 0xfacc15, 1);
            draw_text(&mut self.fb, fw, fh, col_l + key_col_w, y, clip_s(d), 0xdce6f2, 1);
            y += row_step;
        }

        // Right Column: Transports + Units/Abilities + Camera
        let mut yr = c.y + 34;
        draw_text(&mut self.fb, fw, fh, col_r, yr, "WARNO TRANSPORTS & BUILDINGS", 0x34d399, 1);
        yr += 14;
        for (k, d) in [
            ("U",            "UNLOAD SELECTED IFV/APC IMMEDIATELY"),
            ("Y",            "UNLOAD AT POS OR GARRISON BUILDING!"),
            ("L / RMB APC",  "BOARD INFANTRY INTO IFV OR APC"),
            ("RMB BLDG",     "GARRISON INF / DEMOLISH (ALT=FORCE)"),
            ("E",            "EVACUATE GARRISONED SQUADS"),
        ] {
            draw_text(&mut self.fb, fw, fh, col_r, yr, k, 0xfacc15, 1);
            draw_text(&mut self.fb, fw, fh, col_r + key_col_w, yr, clip_s(d), 0xdce6f2, 1);
            yr += row_step;
        }

        yr += 10;
        draw_text(&mut self.fb, fw, fh, col_r, yr, "7-TAB DECK, RADAR, ARTY & CAM", 0xa78bfa, 1);
        yr += 14;
        for (k, d) in [
            ("F1-F7/ALT1-8", "SWITCH WARNO TAB / CALL-IN CARD"),
            ("H",            "TOGGLE STEALTH (HIDE / 0 AOC / HOLD)"),
            ("R / SH+R",     "TOGGLE RADAR AA (SEAD) / RAIN FX"),
            ("B / SH+B",     "ARTY FIRE POS HE / SMOKE (ALT+RMB)"),
            ("G / SH+G",     "POP SMOKE [LMB] / INSTANT SELF-SMOKE"),
            ("J / P / N",    "JETPACK / PHASE BLINK / MOLE BURROW"),
            ("C",            "HOLD 3D LOS RAYCASTER (F: SPECTATOR FOG)"),
            ("WASD / MMB",   "PAN CAMERA | WHEEL: SMOOTH ZOOM"),
            ("A / K / V",    "ARMORY / KEYS / DISPLAY SETTINGS"),
        ] {
            draw_text(&mut self.fb, fw, fh, col_r, yr, k, 0xfacc15, 1);
            draw_text(&mut self.fb, fw, fh, col_r + key_col_w, yr, clip_s(d), 0xdce6f2, 1);
            yr += row_step;
        }

        // Bottom Deploy Belts & Transport Legend Strip
        if c.h >= 320 {
            let ly = c.y + c.h - 62;
            self.fill_rect(c.x + 16, ly - 6, c.w - 32, 1, 0x1e293b);
            draw_text_centered(
                &mut self.fb, fw, fh, c.x + c.w / 2, ly,
                "DEPLOY BELTS: MAIN 22% (CYAN) | RECON 36% SNP/UAV (GREEN) | INFIL 43% JMP/PHS (ORANGE)",
                0x67e8f9, 1,
            );
        }

        self.fill_rect(c.x + 16, c.y + c.h - 42, c.w - 32, 1, 0x253247);
        self.draw_button(lay.keys_close_btn, "CLOSE [K / ESC]", true, 0xfacc15);
    }

    #[allow(dead_code)]
    fn draw_endgame_overlay(&mut self, s: &SimState) {
        let lay = self.layout;
        let fw = self.fb_w;
        let fh = self.fb_h;
        self.fill_rect_alpha(0, lay.map_y0, fw as i32, lay.view_h, 0x04070d, 212);

        let c = lay.end_card;
        let blue_won = s.winner == 0;
        let win_idx = if blue_won { 0usize } else { 1usize };
        let win_fac = &FACTION_META[(s.team_faction_id(win_idx as u8) as usize) % FACTION_META.len()];
        let border_col = if blue_won { win_fac.primary_rgb } else { 0xf87171 };
        let inner_col  = if blue_won { 0x164e63 } else { 0x7f1d1d };
        let title_col  = if blue_won { 0xfacc15 } else { 0xf87171 };

        self.fill_rect(c.x, c.y, c.w, c.h, 0x0b1220);
        self.stroke_rect(c.x, c.y, c.w, c.h, border_col);
        self.stroke_rect(c.x + 2, c.y + 2, c.w - 4, c.h - 4, inner_col);
        self.fill_rect(c.x + 3, c.y + 3, c.w - 6, 4, border_col);

        let banner = format!("{} VICTORY", win_fac.code);
        let sub_hdr = if blue_won {
            format!("{} // CONQUEST COMPLETE", win_fac.name)
        } else {
            format!("{} // DEFEAT", win_fac.name)
        };
        let reason = if s.score[win_idx] >= CONQUEST_WIN_VP {
            "CONQUEST SCORE LIMIT REACHED"
        } else {
            "ALL ENEMY COMMAND UNITS ELIMINATED"
        };

        draw_text_centered(&mut self.fb, fw, fh, c.x + c.w / 2, c.y + 16, &banner, title_col, 2);
        draw_text_centered(&mut self.fb, fw, fh, c.x + c.w / 2, c.y + 38, &sub_hdr, border_col, 1);
        draw_text_centered(&mut self.fb, fw, fh, c.x + c.w / 2, c.y + 52, reason, 0xcbd5e1, 1);
        self.fill_rect(c.x + 20, c.y + 66, c.w - 40, 1, 0x253247);

        // Final Conquest Score bars (Blue vs Red)
        let bx = c.x + 24;
        let bw = c.w - 48;
        let b_lbl = format!("BLUE: {} / {}", s.score[0], CONQUEST_WIN_VP);
        let r_lbl = format!("RED: {} / {}", s.score[1], CONQUEST_WIN_VP);
        draw_text(&mut self.fb, fw, fh, bx, c.y + 76, &b_lbl, 0x38bdf8, 1);
        draw_text(&mut self.fb, fw, fh, bx + bw - (r_lbl.len() as i32) * 6, c.y + 76, &r_lbl, 0xf87171, 1);

        let half_w = (bw - 10) / 2;
        let by = c.y + 88;
        self.fill_rect(bx, by, half_w, 8, 0x111a2a);
        self.stroke_rect(bx, by, half_w, 8, 0x1e3a5f);
        let b_fill = (((s.score[0].max(0) as i64) * ((half_w - 2) as i64)) / (CONQUEST_WIN_VP as i64)).clamp(0, (half_w - 2) as i64) as i32;
        if b_fill > 0 { self.fill_rect(bx + 1, by + 1, b_fill, 6, 0x22d3ee); }

        let rx = bx + half_w + 10;
        self.fill_rect(rx, by, half_w, 8, 0x111a2a);
        self.stroke_rect(rx, by, half_w, 8, 0x5f1e2a);
        let r_fill = (((s.score[1].max(0) as i64) * ((half_w - 2) as i64)) / (CONQUEST_WIN_VP as i64)).clamp(0, (half_w - 2) as i64) as i32;
        if r_fill > 0 { self.fill_rect(rx + half_w - 1 - r_fill, by + 1, r_fill, 6, 0xf87171); }

        // Battle Summary Stats Box (Sectors Held, Units Destroyed, Match Duration)
        let mut b_secs = 0i32;
        let mut r_secs = 0i32;
        for &owner in &s.sec_owner {
            if owner == 0 { b_secs += 1; }
            else if owner == 1 { r_secs += 1; }
        }
        let total_sec = (s.tick / (TICK_RATE as i32)).max(0);
        let mins = total_sec / 60;
        let secs = total_sec % 60;

        let sy = c.y + 108;
        let sh = 64;
        self.fill_rect(bx, sy, bw, sh, 0x080d17);
        self.stroke_rect(bx, sy, bw, sh, 0x223044);

        let col_w = bw / 3;
        let c1 = bx + col_w / 2;
        let c2 = bx + col_w + col_w / 2;
        let c3 = bx + col_w * 2 + col_w / 2;
        self.fill_rect(bx + col_w, sy + 8, 1, sh - 16, 0x1e293b);
        self.fill_rect(bx + col_w * 2, sy + 8, 1, sh - 16, 0x1e293b);

        draw_text_centered(&mut self.fb, fw, fh, c1, sy + 12, "SECTORS HELD", 0x94a3b8, 1);
        draw_text_centered(&mut self.fb, fw, fh, c1, sy + 30, &format!("B:{}/5  R:{}/5", b_secs, r_secs), 0x67e8f9, 1);

        draw_text_centered(&mut self.fb, fw, fh, c2, sy + 12, "UNITS DESTROYED", 0x94a3b8, 1);
        draw_text_centered(&mut self.fb, fw, fh, c2, sy + 30, &format!("B:{}  R:{}", s.kills[0], s.kills[1]), 0xfacc15, 1);

        draw_text_centered(&mut self.fb, fw, fh, c3, sy + 12, "MATCH DURATION", 0x94a3b8, 1);
        draw_text_centered(&mut self.fb, fw, fh, c3, sy + 30, &format!("{:02}:{:02}", mins, secs), 0x4ade80, 1);

        draw_text_centered(
            &mut self.fb, fw, fh, c.x + c.w / 2, c.y + c.h - 54,
            "ENTER: PLAY AGAIN  |  R: WATCH REPLAY  |  ESC: MAIN MENU",
            0x94a3b8, 1,
        );

        self.draw_button(lay.btn_end_replay,  "WATCH REPLAY", false, 0xfacc15);
        self.draw_button(lay.btn_end_rematch, "PLAY AGAIN",   true,  0x4ade80);
        self.draw_button(lay.btn_end_menu,    "MAIN MENU",    false, 0x38bdf8);
    }

    #[allow(dead_code)]
    fn draw_video_overlay(&mut self, display: &DisplaySettings) {
        let lay = self.layout;
        let fw = self.fb_w;
        let fh = self.fb_h;
        self.fill_rect_alpha(0, lay.map_y0, fw as i32, lay.view_h, 0x04070d, 215);
        let c = lay.video_card;
        self.fill_rect(c.x, c.y, c.w, c.h, 0x0d1524);
        self.stroke_rect(c.x, c.y, c.w, c.h, 0x38bdf8);
        self.stroke_rect(c.x + 2, c.y + 2, c.w - 4, c.h - 4, 0x164e63);

        draw_text_shadow(&mut self.fb, fw, fh, c.x + 20, c.y + 14, "DISPLAY & RESOLUTION CONTROLS", 0x38bdf8, 1);
        let info = format!("ACTIVE RESOLUTION: {} X {}", fw, fh);
        draw_text(&mut self.fb, fw, fh, c.x + 20, c.y + 32, &info, 0x4ade80, 1);
        self.fill_rect(c.x + 20, c.y + 46, c.w - 40, 1, 0x1e293b);

        draw_text(&mut self.fb, fw, fh, c.x + 20, c.y + 62, "INTERNAL RESOLUTION PRESET (AUTO FILLS ANY TILED OR ULTRAWIDE WINDOW):", 0xfacc15, 1);
        for (i, &p) in ALL_RES_PRESETS.iter().enumerate() {
            self.draw_button(lay.video_res_btns[i], p.label(), display.preset == p, 0x22d3ee);
        }

        draw_text(&mut self.fb, fw, fh, c.x + 20, c.y + 116, "PIXEL / UI SCALE (FOR AUTO NATIVE MODE & HIDPI DISPLAYS):", 0xfacc15, 1);
        for (i, &ps) in ALL_PIXEL_SCALES.iter().enumerate() {
            self.draw_button(lay.video_scale_btns[i], ps.label(), display.pixel_scale == ps, 0x4ade80);
        }

        draw_text(&mut self.fb, fw, fh, c.x + 20, c.y + 170, "SCALING FIT (ZERO STRETCH) | WINDOW MODE | CAMERA:", 0xfacc15, 1);
        self.draw_button(lay.video_fit_btns[0], FitMode::AspectFit.label(), display.fit_mode == FitMode::AspectFit, 0x38bdf8);
        self.draw_button(lay.video_fit_btns[1], FitMode::Integer.label(), display.fit_mode == FitMode::Integer, 0x38bdf8);
        self.draw_button(lay.video_fullscreen_btn, if display.fullscreen { "FULL: ON" } else { "FULL [F11]" }, display.fullscreen, 0xfb923c);
        self.draw_button(lay.video_edgepan_btn, if display.edge_pan { "EDGE PAN:ON" } else { "EDGE PAN:--" }, display.edge_pan, 0xa78bfa);

        draw_text_centered(&mut self.fb, fw, fh, c.x + c.w / 2, c.y + c.h - 56, "TIP: USE WHEEL FOR SMOOTH CURSOR ZOOM, MMB DRAG OR WASD TO PAN, [HOME] TO CENTER", 0x94a3b8, 1);
        self.draw_button(lay.video_close_btn, "APPLY & CLOSE [ESC]", true, 0x4ade80);
    }

    // =========================================================================
    // WARNO-STYLE UNIT CARD RENDERER & FULL-SCREEN 50-AP BATTLEGROUP ARMORY
    // =========================================================================

    fn sprite_content_bounds(sp: &Sprite) -> (i32, i32, i32, i32) {
        let mut min_x = sp.w as i32;
        let mut max_x = 0i32;
        let mut min_y = sp.h as i32;
        let mut max_y = 0i32;
        for y in 0..sp.h {
            let (rx0, rx1) = if y < sp.row_bounds.len() {
                sp.row_bounds[y]
            } else {
                (0, sp.w as u16)
            };
            if rx0 >= rx1 {
                continue;
            }
            let row = &sp.pixels[y * sp.w..(y + 1) * sp.w];
            let mut row_has_solid = false;
            for (x, &px) in row.iter().enumerate().take(rx1 as usize).skip(rx0 as usize) {
                if px >= OPAQUE_FLAG {
                    let xi = x as i32;
                    if xi < min_x { min_x = xi; }
                    if xi + 1 > max_x { max_x = xi + 1; }
                    row_has_solid = true;
                }
            }
            if row_has_solid {
                let yi = y as i32;
                if yi < min_y { min_y = yi; }
                if yi + 1 > max_y { max_y = yi + 1; }
            }
        }
        if min_x >= max_x || min_y >= max_y {
            (0, 0, sp.w as i32, sp.h as i32)
        } else {
            (min_x, min_y, max_x, max_y)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_sprite_clipped_box(
        &mut self,
        sp: &Sprite,
        dst_ax: i32,
        dst_ay: i32,
        scale: f32,
        clip: Rect,
        alpha: u32,
        desaturate: bool,
    ) {
        if sp.w == 0 || sp.h == 0 || scale <= 0.01 {
            return;
        }
        let dw = ((sp.w as f32) * scale).round() as i32;
        let dh = ((sp.h as f32) * scale).round() as i32;
        if dw <= 0 || dh <= 0 {
            return;
        }
        let x0 = dst_ax - ((sp.anchor_x as f32) * scale).round() as i32;
        let y0 = dst_ay - ((sp.anchor_y as f32) * scale).round() as i32;

        let cx0 = clip.x.max(0);
        let cy0 = clip.y.max(0);
        let cx1 = (clip.x + clip.w).min(self.fb_w as i32);
        let cy1 = (clip.y + clip.h).min(self.fb_h as i32);
        let px_start = x0.max(cx0);
        let px_end = (x0 + dw).min(cx1);
        let py_start = y0.max(cy0);
        let py_end = (y0 + dh).min(cy1);
        if px_start >= px_end || py_start >= py_end {
            return;
        }

        let fw = self.fb_w;
        let sw = sp.w;
        let sh = sp.h;
        let step_fp = (65536.0 / scale).round().max(1.0) as i32;
        let half_step = step_fp >> 1;
        let max_sx = (sw - 1) as i32;
        let max_sy = (sh - 1) as i32;
        let downsample = scale < 0.78 && sw >= 24 && sh >= 24;
        let mut sy_fp = (py_start - y0) * step_fp;

        for py in py_start..py_end {
            let sy0 = (sy_fp >> 16).clamp(0, max_sy) as usize;
            let sy1 = ((sy_fp + half_step) >> 16).clamp(0, max_sy) as usize;
            sy_fp += step_fp;

            let srow0 = &sp.pixels[sy0 * sw..(sy0 + 1) * sw];
            let srow1 = &sp.pixels[sy1 * sw..(sy1 + 1) * sw];
            let drow = (py as usize) * fw;
            let mut sx_fp = (px_start - x0) * step_fp;

            if downsample {
                for px in px_start..px_end {
                    let sx0 = (sx_fp >> 16).clamp(0, max_sx) as usize;
                    let sx1 = ((sx_fp + half_step) >> 16).clamp(0, max_sx) as usize;
                    sx_fp += step_fp;

                    let p0 = srow0[sx0];
                    let p1 = srow0[sx1];
                    let p2 = srow1[sx0];
                    let p3 = srow1[sx1];
                    if (p0 | p1 | p2 | p3) == 0 {
                        continue;
                    }
                    let mut r_sum = 0u32;
                    let mut g_sum = 0u32;
                    let mut b_sum = 0u32;
                    let mut solid = 0u32;
                    let mut shad = 0u32;
                    for p in [p0, p1, p2, p3] {
                        if p >= OPAQUE_FLAG {
                            r_sum += (p >> 16) & 255;
                            g_sum += (p >> 8) & 255;
                            b_sum += p & 255;
                            solid += 1;
                        } else if p == SHADOW_FLAG {
                            shad += 1;
                        }
                    }
                    let dst = &mut self.fb[drow + px as usize];
                    if let Some(r_base) = r_sum.checked_div(solid) {
                        let mut r = r_base;
                        let mut g = g_sum / solid;
                        let mut b = b_sum / solid;
                        if desaturate {
                            let l = (r * 77 + g * 150 + b * 29) >> 8;
                            r = (r + l * 3) >> 2;
                            g = (g + l * 3) >> 2;
                            b = (b + l * 3) >> 2;
                        }
                        let col = (r << 16) | (g << 8) | b;
                        let cov = match solid {
                            1 => 155,
                            2 => 225,
                            _ => 255,
                        };
                        let eff_a = (cov * alpha) >> 8;
                        *dst = if eff_a >= 254 { col } else { blend_alpha(*dst, col, eff_a) };
                    } else if shad >= 2 {
                        *dst = blend_black(*dst, (110 * alpha) >> 8);
                    }
                }
            } else {
                for px in px_start..px_end {
                    let sx = (sx_fp >> 16).clamp(0, max_sx) as usize;
                    sx_fp += step_fp;
                    let p = srow0[sx];
                    if p == 0 {
                        continue;
                    }
                    let dst = &mut self.fb[drow + px as usize];
                    if p >= OPAQUE_FLAG {
                        let mut col = p & 0x00FF_FFFF;
                        if desaturate {
                            let r = (col >> 16) & 255;
                            let g = (col >> 8) & 255;
                            let b = col & 255;
                            let l = (r * 77 + g * 150 + b * 29) >> 8;
                            col = (((r + l * 3) >> 2) << 16)
                                | (((g + l * 3) >> 2) << 8)
                                | ((b + l * 3) >> 2);
                        }
                        *dst = if alpha >= 255 { col } else { blend_alpha(*dst, col, alpha) };
                    } else if p == SHADOW_FLAG {
                        *dst = blend_black(*dst, (115 * alpha) >> 8);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_unit_sprite_in_box(
        &mut self,
        box_r: Rect,
        team: u8,
        ut: u8,
        heading256: i16,
        turret256: i16,
        anim: usize,
        alpha: u32,
        desaturate: bool,
        max_scale: f32,
    ) {
        if box_r.w <= 4 || box_r.h <= 4 {
            return;
        }
        // Fetch via the required SpriteAtlas contract (works for all 92 units!)
        let _sheet = self.atlas.unit_sheet(ut);
        let (bx0, by0, bx1, by1, b_ax, b_ay) = {
            let body = self.atlas.get_body(team, ut, heading256, anim);
            let (x0, y0, x1, y1) = Self::sprite_content_bounds(body);
            let mut ux0 = x0 - body.anchor_x;
            let mut uy0 = y0 - body.anchor_y;
            let mut ux1 = x1 - body.anchor_x;
            let mut uy1 = y1 - body.anchor_y;
            if let Some(tur) = self.atlas.get_turret(team, ut, turret256) {
                let (tx0, ty0, tx1, ty1) = Self::sprite_content_bounds(tur);
                ux0 = ux0.min(tx0 - tur.anchor_x);
                uy0 = uy0.min(ty0 - tur.anchor_y);
                ux1 = ux1.max(tx1 - tur.anchor_x);
                uy1 = uy1.max(ty1 - tur.anchor_y);
            }
            (ux0, uy0, ux1, uy1, body.anchor_x, body.anchor_y)
        };
        let _ = (b_ax, b_ay);
        let cw = (bx1 - bx0).max(8) as f32;
        let ch = (by1 - by0).max(8) as f32;
        let pad_x = (box_r.w - 6).max(8) as f32;
        let pad_y = (box_r.h - 4).max(8) as f32;
        let scale = (pad_x / cw).min(pad_y / ch).clamp(0.20, max_scale);

        let mid_ox = ((bx0 + bx1) as f32) * 0.5;
        let mid_oy = ((by0 + by1) as f32) * 0.5;
        let dst_ax = box_r.x + box_r.w / 2 - (mid_ox * scale).round() as i32;
        let dst_ay = box_r.y + box_r.h / 2 - (mid_oy * scale).round() as i32;

        // Clone-free raw pointer borrow split: read from self.atlas while mutating self.fb
        let body_ptr: *const Sprite = self.atlas.get_body(team, ut, heading256, anim);
        let tur_ptr: Option<*const Sprite> = self.atlas.get_turret(team, ut, turret256).map(|t| t as *const Sprite);
        // SAFETY: `blit_sprite_clipped_box` only mutates `self.fb` and never mutates `self.atlas`.
        unsafe {
            self.blit_sprite_clipped_box(&*body_ptr, dst_ax, dst_ay, scale, box_r, alpha, desaturate);
            if let Some(tp) = tur_ptr {
                self.blit_sprite_clipped_box(&*tp, dst_ax, dst_ay, scale, box_r, alpha, desaturate);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_wrapped_text(
        &mut self,
        x: i32,
        y: i32,
        max_w: i32,
        line_h: i32,
        max_lines: usize,
        text: &str,
        col: u32,
    ) -> i32 {
        let max_chars = (max_w / 6).max(8) as usize;
        let fw = self.fb_w;
        let fh = self.fb_h;
        let mut cur_y = y;
        let mut line = String::with_capacity(max_chars + 4);
        let mut lines_drawn = 0usize;

        for word in text.split_whitespace() {
            let add_len = if line.is_empty() { word.len() } else { word.len() + 1 };
            if !line.is_empty() && line.len() + add_len > max_chars {
                draw_text(&mut self.fb, fw, fh, x, cur_y, &line, col, 1);
                cur_y += line_h;
                lines_drawn += 1;
                if lines_drawn >= max_lines {
                    return cur_y;
                }
                line.clear();
            }
            if !line.is_empty() {
                line.push(' ');
            }
            if line.len() + word.len() > max_chars {
                let rem = max_chars.saturating_sub(line.len());
                if rem > 0 {
                    line.push_str(&word[..rem.min(word.len())]);
                }
            } else {
                line.push_str(word);
            }
        }
        if !line.is_empty() && lines_drawn < max_lines {
            draw_text(&mut self.fb, fw, fh, x, cur_y, &line, col, 1);
            cur_y += line_h;
        }
        cur_y
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_stat_bar(
        &mut self,
        x: i32,
        y: i32,
        total_w: i32,
        label: &str,
        frac: f32,
        bar_col: u32,
        val_txt: &str,
        val_col: u32,
    ) {
        let fw = self.fb_w;
        let fh = self.fb_h;
        let lbl_w = 56;
        let val_w = ((val_txt.len() as i32) * 6 + 4).min(118);
        let bar_x = x + lbl_w;
        let bar_w = (total_w - lbl_w - val_w - 6).max(32);

        draw_text(&mut self.fb, fw, fh, x, y + 1, label, 0x94a3b8, 1);
        self.fill_rect(bar_x, y + 1, bar_w, 7, 0x0b1220);
        self.stroke_rect(bar_x, y + 1, bar_w, 7, 0x1e2c42);
        let fill = ((bar_w - 2) as f32 * frac.clamp(0.0, 1.0)).round() as i32;
        if fill > 0 {
            self.fill_rect(bar_x + 1, y + 2, fill, 5, bar_col);
        }
        draw_text(
            &mut self.fb,
            fw,
            fh,
            x + total_w - (val_txt.len() as i32) * 6,
            y + 1,
            val_txt,
            val_col,
            1,
        );
    }

    /// Reusable WARNO-Style Pixel-Art Tactical Unit Card Widget
    /// Used in Armory 7-Tab Matrix, Armory Unit Picker Modal, AND Battle 7-Tab Call-In Bar!
    pub fn draw_unit_card(&mut self, r: Rect, v: UnitCardVisual) {
        if r.w < 36 || r.h < 38 || (v.unit_type as usize) >= NUM_UNIT_TYPES {
            return;
        }
        let def = &UNIT_DEFS[v.unit_type as usize];
        let fac_meta = &FACTION_META[(def.faction as usize) % FACTION_META.len()];
        let fw = self.fb_w;
        let fh = self.fb_h;

        let stripe_col = if v.disabled {
            blend_black(fac_meta.primary_rgb, 140)
        } else {
            fac_meta.primary_rgb
        };
        let fill_col = if v.disabled {
            0x090c13
        } else if v.selected {
            0x11253a
        } else if v.hovered {
            0x132032
        } else {
            0x0c1320
        };
        let border_col = if v.selected {
            0xfacc15
        } else if v.hovered {
            0x67e8f9
        } else if v.disabled {
            0x1c2535
        } else {
            0x26354d
        };

        // Blade Runner slate fill + crisp border + 3px left faction stripe
        self.fill_rect(r.x, r.y, r.w, r.h, fill_col);
        self.fill_rect(r.x + 1, r.y + 1, 3, (r.h - 2).max(1), stripe_col);
        self.stroke_rect(r.x, r.y, r.w, r.h, border_col);
        if v.selected {
            self.stroke_rect(r.x + 1, r.y + 1, r.w - 2, r.h - 2, 0xca8a04);
        }

        let ix = r.x + 6;
        let iw = (r.w - 9).max(20);
        let right_edge = r.x + r.w - 3;

        // Top Row: [hotkey] CODE + gold vet stars on left, right-aligned REQ cost (+ optional picker quota)
        let top_y = r.y + if v.compact { 2 } else { 4 };
        let cost_str = format!("{}", v.deploy_cost);
        let cost_w = (cost_str.len() as i32) * 6;
        let cost_col = if v.disabled { 0x64748b } else { 0x67e8f9 };
        draw_text(&mut self.fb, fw, fh, right_edge - cost_w, top_y, &cost_str, cost_col, 1);

        let mut lx = ix;
        if let Some(hk) = v.hotkey_idx
            && r.w >= 72
        {
            let hk_s = format!("{}", hk);
            draw_text(&mut self.fb, fw, fh, lx, top_y, &hk_s, 0x64748b, 1);
            lx += (hk_s.len() as i32) * 6 + 2;
        }
        let stars = vet_stars(v.vet);
        let avail_top_px = (right_edge - cost_w - 3 - lx).max(12);
        let code_col = if v.disabled {
            0x64748b
        } else if def.is_command {
            0xfacc15
        } else {
            fac_meta.primary_rgb
        };
        let code_clip = clip_str(def.code, (avail_top_px / 6).max(2) as usize);
        draw_text(&mut self.fb, fw, fh, lx, top_y, code_clip, code_col, 1);
        lx += (code_clip.len() as i32) * 6 + 2;
        if !stars.is_empty() && lx + (stars.len() as i32) * 6 <= right_edge - cost_w - 2 {
            draw_text(&mut self.fb, fw, fh, lx, top_y, stars, if v.disabled { 0x715a24 } else { 0xfacc15 }, 1);
        }

        // Second Row: Short Unit Name (and Role line on tall Picker cards!)
        let name_y = top_y + 9;
        let name_col = if v.disabled { 0x64748b } else { 0xe2e8f0 };
        let sprite_top = if !v.compact && r.h >= 110 {
            let max_nc = (iw / 6).max(6) as usize;
            draw_text(&mut self.fb, fw, fh, ix, name_y, clip_str(def.name, max_nc), name_col, 1);
            let role_y = name_y + 10;
            draw_text(&mut self.fb, fw, fh, ix, role_y, clip_str(def.role, max_nc), if v.disabled { 0x475569 } else { 0x7dd3fc }, 1);
            role_y + 10
        } else if r.h >= 58 {
            let max_nc = (iw / 6).max(5) as usize;
            draw_text(&mut self.fb, fw, fh, ix, name_y, clip_str(def.name, max_nc), name_col, 1);
            name_y + 9
        } else {
            top_y + 9
        };

        // Bottom Row Reserve (Terrain Affinity Pill + 1-3 Trait Chips)
        let bottom_h = if !v.compact && r.h >= 110 { 15 } else { 12 };
        let bot_y = r.y + r.h - bottom_h - 1;

        // Center Visual: Recessed 3/4 Isometric Unit Sprite Box
        let sbox_h = (bot_y - sprite_top - 2).max(16);
        let sbox = Rect::new(ix, sprite_top, iw, sbox_h);
        self.fill_rect(sbox.x, sbox.y, sbox.w, sbox.h, if v.disabled { 0x070a10 } else { 0x080e18 });
        self.stroke_rect(sbox.x, sbox.y, sbox.w, sbox.h, if v.selected { 0x26445f } else { 0x162033 });

        // Subtle recessed ground shadow ellipse under sprite
        let ecx = sbox.x + sbox.w / 2;
        let ecy = sbox.y + (sbox.h * 2) / 3;
        self.fill_rect_alpha(
            ecx - (sbox.w / 4).max(6),
            ecy,
            (sbox.w / 2).max(12),
            (sbox.h / 5).max(3),
            0x020408,
            110,
        );

        let max_sp_scale = if !v.compact && r.h >= 110 { 1.05 } else { 0.72 };
        self.draw_unit_sprite_in_box(
            Rect::new(sbox.x + 2, sbox.y + 1, (sbox.w - 4).max(8), (sbox.h - 2).max(8)),
            v.team,
            v.unit_type,
            0,   // Classic 3/4 SE isometric side-front silhouette showcase facing!
            248, // Slight dramatic turret offset!
            0,
            if v.disabled { 120 } else { 255 },
            v.disabled,
            max_sp_scale,
        );

        // Top-Left inside sprite box: Assigned Regiment Platoon / Control Group badge ([1]..[0])!
        if let Some(p) = v.platoon_badge
            && (p as usize) < MAX_PLATOONS
        {
            let plbl = platoon_key_label(p);
            let pw = 11;
            self.fill_rect(sbox.x + 1, sbox.y + 1, pw, 9, if v.disabled { 0x10141c } else { 0x1a1508 });
            self.stroke_rect(sbox.x + 1, sbox.y + 1, pw, 9, if v.disabled { 0x334155 } else { 0xfacc15 });
            draw_text(&mut self.fb, fw, fh, sbox.x + 4, sbox.y + 2, plbl, if v.disabled { 0x64748b } else { 0xfacc15 }, 1);
        }

        // Top-Right inside sprite box: Paired Transport micro-tag (+APC / +IFV / +DRL) OR Picker Card Quota (1/2, MAXED)
        if let Some((used_c, max_c)) = v.badge_right {
            let maxed = used_c >= max_c;
            let qtxt = if maxed { "MAXED".to_string() } else { format!("{}/{}", used_c, max_c) };
            let qw = (qtxt.len() as i32) * 6 + 4;
            let qx = sbox.x + sbox.w - qw - 1;
            let qy = sbox.y + 1;
            self.fill_rect(qx, qy, qw, 9, if maxed { 0x3b1218 } else { 0x101c2d });
            self.stroke_rect(qx, qy, qw, 9, if maxed { 0xf87171 } else { 0x38bdf8 });
            draw_text(&mut self.fb, fw, fh, qx + 2, qy + 1, &qtxt, if maxed { 0xf87171 } else { 0x93c5fd }, 1);
        } else if let Some((ttag, tcol)) = transport_micro_tag(v.transport_type) {
            let tw = (ttag.len() as i32) * 6 + 4;
            let tx = sbox.x + sbox.w - tw - 1;
            let ty = sbox.y + 1;
            self.fill_rect(tx, ty, tw, 9, 0x0c1926);
            self.stroke_rect(tx, ty, tw, 9, if v.disabled { 0x334155 } else { tcol });
            draw_text(&mut self.fb, fw, fh, tx + 2, ty + 1, ttag, if v.disabled { 0x64748b } else { tcol }, 1);
        }

        // Bottom-Right inside sprite box: Live Availability Badge (`X6` in Armory, `3/6` in Battle HUD)
        let avail_str = if v.show_ratio {
            format!("{}/{}", v.avail_rem, v.avail_max)
        } else {
            format!("X{}", v.avail_rem)
        };
        let aw = (avail_str.len() as i32) * 6 + 4;
        let ax = sbox.x + sbox.w - aw - 1;
        let ay = sbox.y + sbox.h - 10;
        let avail_col = if v.avail_rem == 0 {
            0xf87171
        } else if v.disabled {
            0x64748b
        } else {
            0x4ade80
        };
        self.fill_rect_alpha(ax, ay, aw, 9, 0x050910, 220);
        self.stroke_rect(ax, ay, aw, 9, if v.avail_rem == 0 { 0x7f1d1d } else { 0x1e3a4a });
        draw_text(&mut self.fb, fw, fh, ax + 2, ay + 1, &avail_str, avail_col, 1);

        // Bottom-Left inside sprite box: CMD gold micro-tag when unit is Command
        if def.is_command && sbox.w >= 64 {
            let cy = sbox.y + sbox.h - 10;
            self.fill_rect_alpha(sbox.x + 1, cy, 22, 9, 0x2b2108, 225);
            self.stroke_rect(sbox.x + 1, cy, 22, 9, 0xfacc15);
            draw_text(&mut self.fb, fw, fh, sbox.x + 3, cy + 1, "CMD", 0xfacc15, 1);
        }

        // Bottom Row: Terrain Affinity Pill + 1..3 Concise Trait Chips (strictly clipped inside card!)
        let (aff_lbl, aff_fg, aff_bg) = affinity_badge(def.terrain_affinity);
        let pill_h = if !v.compact && r.h >= 110 { 11 } else { 10 };
        let py = bot_y + ((bottom_h - pill_h) / 2).max(0);
        let aff_w = (aff_lbl.len() as i32) * 6 + 4;
        let mut cx = ix;
        if cx + aff_w <= right_edge {
            self.fill_rect(cx, py, aff_w, pill_h, if v.disabled { 0x0f141e } else { aff_bg });
            self.stroke_rect(cx, py, aff_w, pill_h, if v.disabled { 0x334155 } else { aff_fg });
            draw_text(&mut self.fb, fw, fh, cx + 2, py + (pill_h - 7) / 2, aff_lbl, if v.disabled { 0x64748b } else { aff_fg }, 1);
            cx += aff_w + 3;
        }

        let (chips, n_chips) = collect_trait_chips(def.traits);
        let max_chips = if !v.compact && r.w >= 170 { 3 } else { 2 };
        let mut drawn_chips = 0usize;
        for &(clbl, ccol) in chips.iter().take(n_chips) {
            if drawn_chips >= max_chips {
                break;
            }
            if clbl == aff_lbl {
                continue;
            }
            let cw = (clbl.len() as i32) * 6 + 4;
            if cx + cw > right_edge {
                break;
            }
            self.fill_rect(cx, py, cw, pill_h, 0x0b1220);
            self.stroke_rect(cx, py, cw, pill_h, if v.disabled { 0x293445 } else { blend_black(ccol, 70) });
            draw_text(&mut self.fb, fw, fh, cx + 2, py + (pill_h - 7) / 2, clbl, if v.disabled { 0x64748b } else { ccol }, 1);
            cx += cw + 3;
            drawn_chips += 1;
        }
    }

    /// Full-Screen WARNO 50-AP Battlegroup Army Designer (`ARMORY`)
    pub fn render_armory(&mut self) {
        let al = self.layout.armory;
        let fw = self.fb_w;
        let fh = self.fb_h;
        let mx = self.mouse_fb_x;
        let my = self.mouse_fb_y;

        // 1. Deep Blade Runner Command Backdrop
        self.fb.fill(0x060911);

        let fac = self.armory.active_deck.faction.min((NUM_LAUNCH_FACTIONS - 1) as u8);
        let meta = &FACTION_META[fac as usize];
        let used_ap = self.armory.active_deck.used_ap();
        let card_cnt = self.armory.active_deck.cards.len();
        let total_units = self.armory.active_deck.total_units();
        let deck_valid = self.armory.active_deck.validate();

        // 2. Top Header Bar
        let hr = al.header_rect;
        self.fill_rect(hr.x, hr.y, hr.w, hr.h, 0x0a101c);
        self.fill_rect(hr.x, hr.y + hr.h - 2, hr.w, 2, meta.primary_rgb);

        self.draw_button(al.btn_back, if al.btn_back.w >= 88 { "< MENU [ESC]" } else { "< MENU" }, false, 0x38bdf8);

        // Playable Faction Switcher Tabs
        for fi in 0..NUM_LAUNCH_FACTIONS {
            let fm = &FACTION_META[fi];
            let active = self.armory.preview_expansion.is_none() && fac == fi as u8;
            self.draw_button(al.fac_tabs[fi], fm.code, active, fm.primary_rgb);
        }

        // Locked Expansion Teaser Badges (OMEGA-0, ARCHIVUM, VERITAS, MYCELIUM)
        for (ei, &r) in al.exp_tabs.iter().enumerate() {
            if r.w <= 0 { continue; }
            let exp_id = (NUM_LAUNCH_FACTIONS + ei) as u8;
            let em = &FACTION_META[exp_id as usize];
            let active = self.armory.preview_expansion == Some(exp_id);
            let hov = r.contains(mx, my);
            self.fill_rect(r.x, r.y, r.w, r.h, if active { 0x1a1429 } else if hov { 0x141826 } else { 0x0b0f19 });
            self.stroke_rect(r.x, r.y, r.w, r.h, if active { em.accent_rgb } else if hov { 0x64748b } else { 0x222c3f });
            let lbl = if r.w >= 64 { clip_str(em.code, 9) } else { clip_str(em.code, 7) };
            draw_text_centered(&mut self.fb, fw, fh, r.x + r.w / 2, r.y + 4, lbl, if active { em.primary_rgb } else { 0x64748b }, 1);
            draw_text_centered(&mut self.fb, fw, fh, r.x + r.w / 2, r.y + 14, "EXP", if active { 0xfacc15 } else { 0x475569 }, 1);
        }

        // Saved Army Selector & Persistence Buttons
        if al.btn_army_prev.x >= 46 {
            let lbl_x = al.btn_army_prev.x - 36;
            let exp_end = if al.exp_tabs[3].w > 0 { al.exp_tabs[3].x + al.exp_tabs[3].w + 6 } else { al.fac_tabs[2].x + al.fac_tabs[2].w + 6 };
            if lbl_x >= exp_end {
                draw_text(&mut self.fb, fw, fh, lbl_x, 14, "ARMY:", 0x94a3b8, 1);
            }
        }
        self.draw_button(al.btn_army_prev, "<", false, meta.primary_rgb);
        let ab = al.army_name_box;
        self.fill_rect(ab.x, ab.y, ab.w, ab.h, 0x0d1726);
        self.stroke_rect(ab.x, ab.y, ab.w, ab.h, meta.primary_rgb);
        let max_name_ch = ((ab.w - 10) / 6).max(8) as usize;
        draw_text_centered(
            &mut self.fb,
            fw,
            fh,
            ab.x + ab.w / 2,
            ab.y + (ab.h - 7) / 2,
            clip_str(&self.armory.active_deck.name, max_name_ch),
            0xffffff,
            1,
        );
        self.draw_button(al.btn_army_next, ">", false, meta.primary_rgb);
        self.draw_button(al.btn_new, "NEW", false, 0x38bdf8);
        self.draw_button(al.btn_save, "SAVE", false, 0x4ade80);
        self.draw_button(al.btn_clone, "CLONE", false, 0xfacc15);
        self.draw_button(al.btn_del, "DEL", false, 0xf87171);

        // Header Row 2: Faction Doctrine / Status, Live 50-AP Progress Bar, Validation Pill, Use for Skirmish CTA
        let doc_max_w = (al.ap_bar_rect.x - 16).max(120);
        let doc_chars = (doc_max_w / 6).max(16) as usize;
        let hdr_line1 = format!("{} // {}", meta.name, meta.epithet);
        draw_text(&mut self.fb, fw, fh, 10, 39, clip_str(&hdr_line1, doc_chars), meta.primary_rgb, 1);
        let hdr_line2 = if !self.armory.status_msg.is_empty() {
            (self.armory.status_msg.as_str(), self.armory.status_col)
        } else {
            (meta.doctrine, 0x94a3b8)
        };
        draw_text(&mut self.fb, fw, fh, 10, 52, clip_str(hdr_line2.0, doc_chars), hdr_line2.1, 1);

        // Live 50-AP Segmented Progress Bar
        let apr = al.ap_bar_rect;
        let ap_over = used_ap > MAX_DECK_AP;
        let ap_col = if ap_over {
            0xf87171
        } else if deck_valid.is_ok() {
            0x4ade80
        } else {
            0xfacc15
        };
        self.fill_rect(apr.x, apr.y, apr.w, apr.h, 0x0c1424);
        self.stroke_rect(apr.x, apr.y, apr.w, apr.h, if ap_over { 0xf87171 } else { 0x2a3b55 });
        let fill_w = (((used_ap.min(MAX_DECK_AP) as i32) * (apr.w - 2)) / (MAX_DECK_AP as i32)).clamp(0, apr.w - 2);
        if fill_w > 0 {
            self.fill_rect(apr.x + 1, apr.y + 1, fill_w, apr.h - 2, ap_col);
        }
        // Subtle 10-AP tick marks across bar
        for step in 1..5 {
            let tx = apr.x + 1 + ((apr.w - 2) * step) / 5;
            self.fill_rect(tx, apr.y + 1, 1, apr.h - 2, 0x060a12);
        }
        let ap_txt = format!("AP:{:02}/{} C:{:02}/{} U:{}", used_ap, MAX_DECK_AP, card_cnt, MAX_DECK_CARDS, total_units);
        draw_text(&mut self.fb, fw, fh, apr.x + apr.w + 8, apr.y + 3, &ap_txt, ap_col, 1);
        draw_text(
            &mut self.fb,
            fw,
            fh,
            apr.x,
            apr.y + apr.h + 3,
            if self.armory.platoon_view {
                "REGIMENT PLATOONS (HOTKEYS 1-0) | LMB:EDIT | RMB:REMOVE"
            } else {
                "LMB:INSPECT/EDIT | RMB:REMOVE CARD | CLICK +AP TO ADD"
            },
            0x64748b,
            1,
        );

        // View Mode Switcher: [BY TAB] | [PLATOONS]
        self.draw_button(al.btn_view_tabs, "BY TAB", !self.armory.platoon_view, 0x38bdf8);
        self.draw_button(al.btn_view_platoons, "PLATOONS", self.armory.platoon_view, 0xfacc15);

        // Validation Status Badge
        let vr = al.valid_badge_rect;
        match deck_valid {
            Ok(()) => {
                self.fill_rect(vr.x, vr.y, vr.w, vr.h, 0x0a2618);
                self.stroke_rect(vr.x, vr.y, vr.w, vr.h, 0x4ade80);
                draw_text_centered(&mut self.fb, fw, fh, vr.x + vr.w / 2, vr.y + 8, "BATTLE READY", 0x4ade80, 1);
            }
            Err(err) => {
                self.fill_rect(vr.x, vr.y, vr.w, vr.h, 0x2d0e14);
                self.stroke_rect(vr.x, vr.y, vr.w, vr.h, 0xf87171);
                let short_err = if err.contains("COMMAND") {
                    "NEED 1 CMD CARD"
                } else if err.contains("50 AP") {
                    "OVER 50 AP CAP!"
                } else {
                    clip_str(err, ((vr.w - 10) / 6).max(10) as usize)
                };
                draw_text_centered(&mut self.fb, fw, fh, vr.x + vr.w / 2, vr.y + 8, short_err, 0xf87171, 1);
            }
        }
        self.draw_button(al.btn_launch_deck, "SET BLUE", deck_valid.is_ok(), if deck_valid.is_ok() { 0x38bdf8 } else { 0x64748b });
        self.draw_button(al.btn_launch_red, "SET RED", deck_valid.is_ok(), if deck_valid.is_ok() { 0xf87171 } else { 0x64748b });

        // 3. Left/Center 7-Tab Escalating-Slot Card Matrix
        let mr = al.matrix_rect;
        self.fill_rect(mr.x, mr.y, mr.w, mr.h, 0x080d17);
        self.stroke_rect(mr.x, mr.y, mr.w, mr.h, 0x1e2c42);

        let mut hovered_card: Option<(u8, u8, u8)> = None;
        let picker_open = self.armory.picker_tab.is_some();

        if self.armory.platoon_view {
            // 3A. Regiment / Named Platoon View (Pre-Assigned Command Groups 1..9, 0 + Formations!)
            draw_text(&mut self.fb, fw, fh, mr.x + 8, al.plt_add_tab_btns[0].y + 7, "+ ADD CARD:", 0x4ade80, 1);
            for t in 0..NUM_TABS {
                let br = al.plt_add_tab_btns[t];
                let tc = self.armory.active_deck.tab_count(t as u8);
                let ms = meta.slot_costs[t].len();
                let next_ap = self.armory.active_deck.next_tab_slot_cost(t as u8);
                let can_open = next_ap.is_some_and(|ap| used_ap.saturating_add(ap) <= MAX_DECK_AP && card_cnt < MAX_DECK_CARDS);
                let lbl = if let Some(ap) = next_ap {
                    format!("{} {}/{} +{}", TAB_NAMES[t], tc, ms, ap)
                } else {
                    format!("{} FULL", TAB_NAMES[t])
                };
                self.draw_button(br, clip_str(&lbl, ((br.w - 4) / 6).max(5) as usize), false, if can_open { meta.primary_rgb } else { 0x475569 });
            }
            let page_lbl = if self.armory.platoon_page == 0 { "PLT 1-7 >" } else { "< PLT 8-0" };
            self.draw_button(al.btn_plt_page, page_lbl, self.armory.platoon_page != 0, 0xfacc15);

            // Render 7 Regiment Platoon rows (Page 0: Platoons 0..7 [keys 1..7]; Page 1: Platoons 7..10 [keys 8,9,0] + UNASSIGNED)
            for row in 0..7usize {
                let plt_opt: Option<u8> = if self.armory.platoon_page == 0 {
                    Some(row as u8)
                } else if row < 3 {
                    Some((7 + row) as u8)
                } else if row == 3 {
                    Some(NO_PLATOON)
                } else {
                    None
                };
                let Some(plt_id) = plt_opt else { continue };
                let hr = al.plt_hdr_rects[row];
                let p_cards = self.armory.active_deck.platoon_card_indices(plt_id);
                let is_unassigned = plt_id == NO_PLATOON;
                let accent = if is_unassigned { 0x64748b } else { meta.primary_rgb };

                self.fill_rect(hr.x, hr.y, hr.w, hr.h, 0x0d1524);
                self.stroke_rect(hr.x, hr.y, hr.w, hr.h, if p_cards.is_empty() { 0x1b2638 } else { 0x2c405e });
                self.fill_rect(hr.x + 1, hr.y + 1, 3, hr.h - 2, if p_cards.is_empty() { 0x334155 } else { accent });

                let title = if is_unassigned {
                    "[-] UNASSIGNED".to_string()
                } else {
                    format!("[{}] {}", platoon_key_label(plt_id), self.armory.active_deck.platoons[plt_id as usize].name)
                };
                let max_hc = ((hr.w - 12) / 6).max(10) as usize;
                draw_text(&mut self.fb, fw, fh, hr.x + 8, hr.y + 6, clip_str(&title, max_hc), if is_unassigned { 0x94a3b8 } else { 0xfacc15 }, 1);

                let u_tot = self.armory.active_deck.platoon_total_units(plt_id);
                let wave_r = self.armory.active_deck.platoon_wave_cost(plt_id);
                let stat_s = format!("{}C | {}U | {}R", p_cards.len(), u_tot, wave_r);
                draw_text(&mut self.fb, fw, fh, hr.x + 8, hr.y + 19, clip_str(&stat_s, max_hc), 0x94a3b8, 1);

                if !is_unassigned {
                    let fb_r = al.plt_form_btns[row];
                    let f_lbl = format!("FORM: {}", formation_label(self.armory.active_deck.platoons[plt_id as usize].formation));
                    self.draw_button(fb_r, clip_str(&f_lbl, ((fb_r.w - 4) / 6).max(6) as usize), false, 0x4ade80);
                }

                for col in 0..7usize {
                    let cr = al.plt_card_rects[row][col];
                    if col < p_cards.len() {
                        let deck_idx = p_cards[col];
                        let card = self.armory.active_deck.cards[deck_idx];
                        let is_sel = self.armory.selected_card_idx == Some(deck_idx);
                        let is_hov = !picker_open && cr.contains(mx, my);
                        if is_hov {
                            hovered_card = Some((card.unit_type, card.vet, card.transport_type));
                        }
                        self.draw_unit_card(
                            cr,
                            UnitCardVisual {
                                unit_type: card.unit_type,
                                vet: card.vet,
                                transport_type: card.transport_type,
                                avail_rem: card.availability(),
                                avail_max: card.availability(),
                                show_ratio: false,
                                deploy_cost: card.deploy_cost(),
                                selected: is_sel,
                                hovered: is_hov,
                                disabled: false,
                                compact: true,
                                badge_right: None,
                                platoon_badge: if !is_unassigned { Some(plt_id) } else { None },
                                hotkey_idx: None,
                                team: 0,
                            },
                        );
                    } else if col == p_cards.len() && p_cards.len() < 7 {
                        self.fill_rect(cr.x, cr.y, cr.w, cr.h, 0x070b13);
                        self.stroke_rect(cr.x, cr.y, cr.w, cr.h, 0x141e2f);
                        if col == 0 {
                            draw_text_centered(&mut self.fb, fw, fh, cr.x + cr.w / 2, cr.y + cr.h / 2 - 4, "EMPTY", 0x334155, 1);
                        }
                    } else {
                        self.fill_rect(cr.x, cr.y, cr.w, cr.h, 0x060910);
                        self.stroke_rect(cr.x, cr.y, cr.w, cr.h, 0x0f1622);
                    }
                }
            }
        } else {
            // 3B. Classic 7-Tab Escalating-Slot AP Card Matrix
            for t in 0..NUM_TABS {
                let tab_cards = self.armory.active_deck.tab_card_indices(t as u8);
                let slot_costs = meta.slot_costs[t];
                let max_slots = slot_costs.len().min(8);
                let mut tab_ap = 0u16;
                for si in 0..tab_cards.len() {
                    if let Some(&c) = slot_costs.get(si) {
                        tab_ap += c as u16;
                    }
                }

                // Tab Header Column
                let th = al.tab_hdr_rects[t];
                let th_hov = !picker_open && th.contains(mx, my) && tab_cards.len() < max_slots;
                self.fill_rect(th.x, th.y, th.w, th.h, if th_hov { 0x13263a } else { 0x0d1524 });
                self.stroke_rect(th.x, th.y, th.w, th.h, if th_hov { meta.primary_rgb } else { 0x25354e });
                self.fill_rect(th.x + 1, th.y + 1, 3, th.h - 2, meta.primary_rgb);
                draw_text_centered(&mut self.fb, fw, fh, th.x + th.w / 2 + 1, th.y + 12, TAB_NAMES[t], 0xffffff, 1);
                draw_text_centered(
                    &mut self.fb,
                    fw,
                    fh,
                    th.x + th.w / 2 + 1,
                    th.y + 32,
                    &format!("{}/{}", tab_cards.len(), max_slots),
                    if tab_cards.len() == max_slots { 0xfacc15 } else { 0x67e8f9 },
                    1,
                );
                draw_text_centered(
                    &mut self.fb,
                    fw,
                    fh,
                    th.x + th.w / 2 + 1,
                    th.y + 50,
                    &format!("{} AP", tab_ap),
                    0x94a3b8,
                    1,
                );

                // Up to 8 escalating slots across row
                for s_idx in 0..8 {
                    let sr = al.slot_rects[t][s_idx];
                    if s_idx >= max_slots {
                        self.fill_rect(sr.x, sr.y, sr.w, sr.h, 0x060910);
                        self.stroke_rect(sr.x, sr.y, sr.w, sr.h, 0x101724);
                        continue;
                    }
                    let ap_cost = slot_costs[s_idx];
                    if s_idx < tab_cards.len() {
                        let deck_idx = tab_cards[s_idx];
                        let card = self.armory.active_deck.cards[deck_idx];
                        let is_sel = self.armory.selected_card_idx == Some(deck_idx);
                        let is_hov = !picker_open && sr.contains(mx, my);
                        if is_hov {
                            hovered_card = Some((card.unit_type, card.vet, card.transport_type));
                        }
                        self.draw_unit_card(
                            sr,
                            UnitCardVisual {
                                unit_type: card.unit_type,
                                vet: card.vet,
                                transport_type: card.transport_type,
                                avail_rem: card.availability(),
                                avail_max: card.availability(),
                                show_ratio: false,
                                deploy_cost: card.deploy_cost(),
                                selected: is_sel,
                                hovered: is_hov,
                                disabled: false,
                                compact: true,
                                badge_right: None,
                                platoon_badge: if (card.platoon as usize) < MAX_PLATOONS { Some(card.platoon) } else { None },
                                hotkey_idx: None,
                                team: 0,
                            },
                        );
                    } else if s_idx == tab_cards.len() {
                        let can_afford = used_ap.saturating_add(ap_cost) <= MAX_DECK_AP && card_cnt < MAX_DECK_CARDS;
                        let is_hov = !picker_open && sr.contains(mx, my);
                        let bg = if !can_afford {
                            0x140b0e
                        } else if is_hov {
                            0x102b38
                        } else {
                            0x0a1724
                        };
                        let bcol = if !can_afford {
                            0x7f1d1d
                        } else if is_hov {
                            0x4ade80
                        } else {
                            meta.primary_rgb
                        };
                        self.fill_rect(sr.x, sr.y, sr.w, sr.h, bg);
                        self.stroke_rect(sr.x, sr.y, sr.w, sr.h, bcol);
                        let cy = sr.y + sr.h / 2;
                        draw_text_centered(
                            &mut self.fb,
                            fw,
                            fh,
                            sr.x + sr.w / 2,
                            cy - 13,
                            &format!("[+ {} AP]", ap_cost),
                            if can_afford { if is_hov { 0x4ade80 } else { 0xe2e8f0 } } else { 0xf87171 },
                            1,
                        );
                        draw_text_centered(
                            &mut self.fb,
                            fw,
                            fh,
                            sr.x + sr.w / 2,
                            cy + 4,
                            if can_afford { "ADD CARD" } else { "NO AP" },
                            if can_afford { 0x67e8f9 } else { 0x991b1b },
                            1,
                        );
                    } else {
                        self.fill_rect(sr.x, sr.y, sr.w, sr.h, 0x070b13);
                        self.stroke_rect(sr.x, sr.y, sr.w, sr.h, 0x162033);
                        draw_text_centered(
                            &mut self.fb,
                            fw,
                            fh,
                            sr.x + sr.w / 2,
                            sr.y + sr.h / 2 - 4,
                            &format!("{} AP", ap_cost),
                            0x334155,
                            1,
                        );
                    }
                }
            }
        }

        // 4. Optional Unit Picker Modal Overlay (overlays Matrix, keeps Right Dossier Sidebar live!)
        let mut picker_hover_unit: Option<u8> = None;
        if let Some(tab) = self.armory.picker_tab {
            picker_hover_unit = self.draw_armory_picker(tab);
        }

        // 5. Right Tactical Dossier Sidebar (32-Dir Isometric Turntable + WARNO Stats + Card Editor)
        self.draw_armory_sidebar(hovered_card, picker_hover_unit);
    }

    fn draw_armory_picker(&mut self, tab: u8) -> Option<u8> {
        let al = self.layout.armory;
        let pr = al.picker_rect;
        let fw = self.fb_w;
        let fh = self.fb_h;
        let mx = self.mouse_fb_x;
        let my = self.mouse_fb_y;

        let fac = self.armory.active_deck.faction.min((NUM_LAUNCH_FACTIONS - 1) as u8);
        let meta = &FACTION_META[fac as usize];
        let units = faction_units_in_tab(fac, tab);
        let slot_ap = self.armory.active_deck.next_tab_slot_cost(tab).unwrap_or(0);
        let used_ap = self.armory.active_deck.used_ap();

        // Dim Matrix beneath modal
        self.fill_rect_alpha(al.matrix_rect.x, al.matrix_rect.y, al.matrix_rect.w, al.matrix_rect.h, 0x03060c, 195);
        self.fill_rect(pr.x, pr.y, pr.w, pr.h, 0x0a111f);
        self.stroke_rect(pr.x, pr.y, pr.w, pr.h, meta.primary_rgb);
        self.stroke_rect(pr.x + 2, pr.y + 2, pr.w - 4, pr.h - 4, 0x1e2c42);

        // Modal Header
        let hdr = format!(
            "ADD {} CARD // {} | SLOT COST: +{} AP | BUDGET: {}/{}",
            TAB_NAMES[(tab as usize) % NUM_TABS],
            meta.code,
            slot_ap,
            used_ap,
            MAX_DECK_AP
        );
        draw_text_shadow(&mut self.fb, fw, fh, pr.x + 12, pr.y + 13, &hdr, meta.primary_rgb, 1);
        let total_pages = units.len().max(1).div_ceil(12);
        let cur_page = self.armory.picker_page.min(total_pages - 1);
        if total_pages > 1 {
            self.draw_button(al.picker_prev_btn, "< PG", false, 0x38bdf8);
            let pg_lbl = format!("{}/{}", cur_page + 1, total_pages);
            let mid_x = (al.picker_prev_btn.x + al.picker_prev_btn.w + al.picker_next_btn.x) / 2;
            draw_text_centered(&mut self.fb, fw, fh, mid_x, pr.y + 13, &pg_lbl, 0xfacc15, 1);
            self.draw_button(al.picker_next_btn, "PG >", false, 0x38bdf8);
        }
        self.draw_button(al.picker_close_btn, "CLOSE [ESC]", false, 0xf87171);
        self.fill_rect(pr.x + 10, pr.y + 34, pr.w - 20, 1, 0x1e2c42);

        // 4x3 Paginated Eligible Unit Card Grid (supports 12+ units per tab cleanly!)
        let mut hovered_ut: Option<u8> = None;
        let page_start = cur_page * 12;
        for (i, &ut) in units.iter().skip(page_start).take(12).enumerate() {
            let cr = al.picker_card_rects[i];
            let def = &UNIT_DEFS[ut as usize];
            let used_cnt = self.armory.active_deck.unit_card_count(ut);
            let maxed = used_cnt >= def.max_cards;
            let is_sel = self.armory.picker_unit == ut;
            let is_hov = cr.contains(mx, my);
            if is_hov {
                hovered_ut = Some(ut);
            }
            let preview_vet = if is_sel { self.armory.picker_vet } else { ArmyDeck::default_vet_for(ut) };
            let preview_trn = if is_sel { self.armory.picker_transport } else { NO_TRANSPORT };
            let mut cost = def.cost;
            if preview_trn != NO_TRANSPORT && (preview_trn as usize) < NUM_UNIT_TYPES {
                cost += UNIT_DEFS[preview_trn as usize].cost;
            }
            let avail = def.avail_by_vet[(preview_vet as usize).min(3)];
            self.draw_unit_card(
                cr,
                UnitCardVisual {
                    unit_type: ut,
                    vet: preview_vet,
                    transport_type: preview_trn,
                    avail_rem: avail,
                    avail_max: avail,
                    show_ratio: false,
                    deploy_cost: cost,
                    selected: is_sel,
                    hovered: is_hov,
                    disabled: maxed,
                    compact: false,
                    badge_right: Some((used_cnt, def.max_cards)),
                    platoon_badge: if is_sel && (self.armory.picker_platoon as usize) < MAX_PLATOONS {
                        Some(self.armory.picker_platoon)
                    } else {
                        None
                    },
                    hotkey_idx: None,
                    team: 0,
                },
            );
        }

        // Modal Footer: Veterancy Selector + Transport Pairing + Add Card Button
        let fy0 = al.picker_vet_btns[0].y - 10;
        self.fill_rect(pr.x + 10, fy0, pr.w - 20, 1, 0x26354d);
        self.fill_rect(pr.x + 4, fy0 + 2, pr.w - 8, pr.y + pr.h - fy0 - 6, 0x080d17);

        let sel_ut = (self.armory.picker_unit as usize).min(NUM_UNIT_TYPES - 1) as u8;
        let sel_def = &UNIT_DEFS[sel_ut as usize];

        draw_text(&mut self.fb, fw, fh, pr.x + 14, al.picker_vet_btns[0].y + 9, "VETERANCY:", 0xfacc15, 1);
        for v in 0..4usize {
            let vr = al.picker_vet_btns[v];
            let av = sel_def.avail_by_vet[v];
            let enabled = av > 0;
            let active = enabled && self.armory.picker_vet == v as u8;
            let hov = enabled && vr.contains(mx, my);
            let bg = if !enabled { 0x090c12 } else if active { 0x28210a } else if hov { 0x162234 } else { 0x0d1524 };
            let bcol = if !enabled { 0x1a2230 } else if active { 0xfacc15 } else if hov { 0x67e8f9 } else { 0x283852 };
            let fg = if !enabled { 0x475569 } else if active { 0xfacc15 } else { 0xe2e8f0 };
            self.fill_rect(vr.x, vr.y, vr.w, vr.h, bg);
            self.stroke_rect(vr.x, vr.y, vr.w, vr.h, bcol);
            let lbl = if enabled {
                if v == 0 { format!("ROOKIE | X{}", av) } else { format!("VET {} {} | X{}", v, vet_stars(v as u8), av) }
            } else {
                format!("VET {} | --", v)
            };
            draw_text_centered(&mut self.fb, fw, fh, vr.x + vr.w / 2, vr.y + 9, clip_str(&lbl, ((vr.w - 8) / 6).max(8) as usize), fg, 1);
        }

        draw_text(&mut self.fb, fw, fh, pr.x + 14, al.picker_trn_btns[0].y + 9, "TRANSPORT:", 0x34d399, 1);
        let transports = faction_transports(fac);
        if sel_def.can_garrison {
            for (k, &tr) in al.picker_trn_btns.iter().enumerate() {
                if let Some(&trn_ut) = transports.get(k) {
                    let active = self.armory.picker_transport == trn_ut;
                    let hov = tr.contains(mx, my);
                    let bg = if active { 0x0c2822 } else if hov { 0x162234 } else { 0x0d1524 };
                    let bcol = if active { 0x34d399 } else if hov { 0x67e8f9 } else { 0x283852 };
                    self.fill_rect(tr.x, tr.y, tr.w, tr.h, bg);
                    self.stroke_rect(tr.x, tr.y, tr.w, tr.h, bcol);
                    let lbl = if trn_ut == NO_TRANSPORT {
                        "ON FOOT (+0)".to_string()
                    } else {
                        let td = &UNIT_DEFS[trn_ut as usize];
                        format!("{} (+{})", td.code, td.cost)
                    };
                    draw_text_centered(
                        &mut self.fb,
                        fw,
                        fh,
                        tr.x + tr.w / 2,
                        tr.y + 9,
                        clip_str(&lbl, ((tr.w - 8) / 6).max(8) as usize),
                        if active { 0x4ade80 } else { 0xdce6f2 },
                        1,
                    );
                } else {
                    self.fill_rect(tr.x, tr.y, tr.w, tr.h, 0x070b12);
                    self.stroke_rect(tr.x, tr.y, tr.w, tr.h, 0x141d2c);
                }
            }
        } else {
            let span_x = al.picker_trn_btns[0].x;
            let span_w = al.picker_trn_btns[3].x + al.picker_trn_btns[3].w - span_x;
            self.fill_rect(span_x, al.picker_trn_btns[0].y, span_w, 26, 0x090e18);
            self.stroke_rect(span_x, al.picker_trn_btns[0].y, span_w, 26, 0x1b2638);
            draw_text_centered(
                &mut self.fb,
                fw,
                fh,
                span_x + span_w / 2,
                al.picker_trn_btns[0].y + 8,
                "ORGANIC CHASSIS (NO TRANSPORT PAIRING REQUIRED)",
                0x64748b,
                1,
            );
        }

        // Platoon / Pre-Assigned Command Group Row (`1..9, 0, -`)
        draw_text(&mut self.fb, fw, fh, pr.x + 14, al.picker_plt_btns[0].y + 7, "PLATOON:", 0x38bdf8, 1);
        for p in 0..11usize {
            let pr_b = al.picker_plt_btns[p];
            let pid = if p < MAX_PLATOONS { p as u8 } else { NO_PLATOON };
            let active = self.armory.picker_platoon == pid;
            let hov = pr_b.contains(mx, my);
            let bg = if active { 0x262009 } else if hov { 0x162234 } else { 0x0d1524 };
            let bcol = if active { 0xfacc15 } else if hov { 0x67e8f9 } else { 0x283852 };
            let fg = if active { 0xfacc15 } else { 0xdce6f2 };
            self.fill_rect(pr_b.x, pr_b.y, pr_b.w, pr_b.h, bg);
            self.stroke_rect(pr_b.x, pr_b.y, pr_b.w, pr_b.h, bcol);
            draw_text_centered(&mut self.fb, fw, fh, pr_b.x + pr_b.w / 2, pr_b.y + 7, platoon_key_label(pid), fg, 1);
        }

        // Bottom Summary + [+ ADD CARD (+X AP)] CTA
        let add_check = self.armory.active_deck.can_add_card(sel_ut, self.armory.picker_vet, self.armory.picker_transport);
        let mut total_req = sel_def.cost;
        let trn_name = if self.armory.picker_transport != NO_TRANSPORT && (self.armory.picker_transport as usize) < NUM_UNIT_TYPES {
            let td = &UNIT_DEFS[self.armory.picker_transport as usize];
            total_req += td.cost;
            format!(" + {}", td.name)
        } else {
            String::new()
        };
        let avail_sel = sel_def.avail_by_vet[(self.armory.picker_vet as usize).min(3)];
        let sum_y = al.picker_add_btn.y + 4;
        let sum_max_ch = ((al.picker_add_btn.x - pr.x - 24) / 6).max(20) as usize;
        let sum1 = format!("SELECTED: {}{} | X{} AVAIL | {} REQ", sel_def.name, trn_name, avail_sel, total_req);
        draw_text(&mut self.fb, fw, fh, pr.x + 14, sum_y, clip_str(&sum1, sum_max_ch), 0xe2e8f0, 1);
        let (sum2, sum2_col) = match add_check {
            Ok(ap) => (
                format!("READY: COSTS +{} AP -> NEW TOTAL {}/{} AP", ap, used_ap + ap, MAX_DECK_AP),
                0x4ade80,
            ),
            Err(e) => (format!("BLOCKED: {}", e), 0xf87171),
        };
        draw_text(&mut self.fb, fw, fh, pr.x + 14, sum_y + 15, clip_str(&sum2, sum_max_ch), sum2_col, 1);

        let ab = al.picker_add_btn;
        match add_check {
            Ok(ap) => {
                let hov = ab.contains(mx, my);
                self.fill_rect(ab.x, ab.y, ab.w, ab.h, if hov { 0x15442b } else { 0x0e301f });
                self.stroke_rect(ab.x, ab.y, ab.w, ab.h, if hov { 0x86efac } else { 0x4ade80 });
                draw_text_centered(&mut self.fb, fw, fh, ab.x + ab.w / 2, ab.y + 14, &format!("[+ ADD CARD (+{} AP)]", ap), 0xffffff, 1);
            }
            Err(_) => {
                self.fill_rect(ab.x, ab.y, ab.w, ab.h, 0x1e1015);
                self.stroke_rect(ab.x, ab.y, ab.w, ab.h, 0x7f1d1d);
                draw_text_centered(&mut self.fb, fw, fh, ab.x + ab.w / 2, ab.y + 14, "CANNOT ADD CARD", 0xf87171, 1);
            }
        }

        hovered_ut
    }

    fn draw_armory_sidebar(&mut self, hovered_card: Option<(u8, u8, u8)>, picker_hover_unit: Option<u8>) {
        let al = self.layout.armory;
        let sr = al.sidebar_rect;
        let fw = self.fb_w;
        let fh = self.fb_h;
        let mx = self.mouse_fb_x;
        let my = self.mouse_fb_y;

        self.fill_rect(sr.x, sr.y, sr.w, sr.h, 0x090f1b);
        self.stroke_rect(sr.x, sr.y, sr.w, sr.h, 0x24344e);

        // Expansion Faction Teaser Dossier Mode!
        if let Some(exp_fac) = self.armory.preview_expansion {
            let em = &FACTION_META[(exp_fac as usize) % NUM_FACTIONS_TOTAL];
            self.fill_rect(sr.x + 1, sr.y + 1, sr.w - 2, 3, em.accent_rgb);
            let tt = al.turntable_rect;
            self.fill_rect(tt.x, tt.y, tt.w, tt.h, 0x0d0a1a);
            self.stroke_rect(tt.x, tt.y, tt.w, tt.h, em.accent_rgb);
            draw_text_centered(&mut self.fb, fw, fh, tt.x + tt.w / 2, tt.y + 18, "PLANNED EXPANSION FACTION", 0xfacc15, 1);
            draw_text_centered(&mut self.fb, fw, fh, tt.x + tt.w / 2, tt.y + 42, em.code, em.primary_rgb, 2);
            draw_text_centered(&mut self.fb, fw, fh, tt.x + tt.w / 2, tt.y + 68, em.epithet, em.accent_rgb, 1);
            draw_text_centered(&mut self.fb, fw, fh, tt.x + tt.w / 2, tt.y + 88, em.motto, 0xcbd5e1, 1);
            draw_text_centered(&mut self.fb, fw, fh, tt.x + tt.w / 2, tt.y + 108, "LOCKED // ROADMAP EXPANSION", 0x94a3b8, 1);

            let mut y = tt.y + tt.h + 14;
            let tx = sr.x + 12;
            let tw = sr.w - 24;
            draw_text(&mut self.fb, fw, fh, tx, y, em.name, em.primary_rgb, 1);
            y += 16;
            draw_text(&mut self.fb, fw, fh, tx, y, "FACTION DOCTRINE:", 0xfacc15, 1);
            y += 12;
            y = self.draw_wrapped_text(tx, y, tw, 11, 3, em.doctrine, 0xdce6f2) + 8;

            draw_text(&mut self.fb, fw, fh, tx, y, "PLANNED PASSIVE TRAITS:", 0x38bdf8, 1);
            y += 13;
            draw_text(&mut self.fb, fw, fh, tx, y, &format!("OPTICS: {}% | ARMOR HP: {}% | EN:+{}", em.optics_bonus_pct, em.armor_hp_pct, em.energy_regen_add), 0x4ade80, 1);
            y += 18;

            draw_text(&mut self.fb, fw, fh, tx, y, "PLANNED 50-AP SLOT TREE:", 0xfacc15, 1);
            y += 14;
            for t in 0..NUM_TABS {
                let mut s = format!("{:<5}: ", TAB_NAMES[t]);
                for (i, &c) in em.slot_costs[t].iter().enumerate() {
                    if i > 0 { s.push(' '); }
                    s.push_str(&format!("[{}]", c));
                }
                draw_text(&mut self.fb, fw, fh, tx, y, clip_str(&s, (tw / 6) as usize), 0x94a3b8, 1);
                y += 13;
            }

            let ret_r = Rect::new(al.btn_remove_card.x, al.btn_remove_card.y, sr.w - 16, al.btn_remove_card.h);
            self.draw_button(ret_r, "RETURN TO PLAYABLE BATTLEGROUP", true, em.accent_rgb);
            return;
        }

        // Determine active inspected unit (Hover > Picker Selection > Selected Deck Card > Fallback)
        let (ut, display_vet, display_trn, is_hover_preview) = if self.armory.picker_tab.is_some() {
            if let Some(hut) = picker_hover_unit {
                (hut, ArmyDeck::default_vet_for(hut), NO_TRANSPORT, true)
            } else {
                (self.armory.picker_unit, self.armory.picker_vet, self.armory.picker_transport, false)
            }
        } else if let Some((hut, hvet, htrn)) = hovered_card {
            (hut, hvet, htrn, true)
        } else if let Some(sel_i) = self.armory.selected_card_idx {
            if let Some(c) = self.armory.active_deck.cards.get(sel_i) {
                (c.unit_type, c.vet, c.transport_type, false)
            } else {
                (self.armory.inspected_unit, 1, NO_TRANSPORT, false)
            }
        } else {
            (self.armory.inspected_unit, 1, NO_TRANSPORT, false)
        };

        let uid = (ut as usize).min(NUM_UNIT_TYPES - 1);
        let def = &UNIT_DEFS[uid];
        let fac_meta = &FACTION_META[(def.faction as usize) % FACTION_META.len()];
        self.fill_rect(sr.x + 1, sr.y + 1, sr.w - 2, 3, fac_meta.primary_rgb);

        // A. Auto-Rotating 32-Direction Isometric Turntable Preview!
        let tt = al.turntable_rect;
        self.fill_rect(tt.x, tt.y, tt.w, tt.h, 0x050a14);
        self.stroke_rect(tt.x, tt.y, tt.w, tt.h, 0x1e324a);
        // Subtle isometric turntable rings & crosshair
        let tcx = tt.x + tt.w / 2;
        let tcy = tt.y + (tt.h * 58) / 100;
        self.fill_rect_alpha(tcx - 76, tcy - 10, 152, 22, 0x0f2538, 120);
        self.stroke_rect(tcx - 76, tcy - 10, 152, 22, 0x1d405e);
        self.fill_rect_alpha(tcx - 48, tcy - 6, 96, 14, 0x143652, 130);
        self.fill_rect(tcx - 84, tcy, 168, 1, 0x15283d);
        self.fill_rect(tcx, tcy - 16, 1, 32, 0x15283d);

        let heading256 = ((self.armory.turntable_frame * 2) & 255) as i16;
        let sway = (((self.armory.turntable_frame as i32) / 2) & 31) - 16;
        let turret256 = ((heading256 as i32 + sway) & 255) as i16;
        let anim = ((self.armory.turntable_frame / 10) as usize) % 6;
        self.draw_unit_sprite_in_box(
            Rect::new(tt.x + 10, tt.y + 14, tt.w - 20, tt.h - 24),
            0,
            ut,
            heading256,
            turret256,
            anim,
            255,
            false,
            1.45,
        );

        // Turntable corner HUD readouts
        draw_text(&mut self.fb, fw, fh, tt.x + 6, tt.y + 5, fac_meta.code, fac_meta.primary_rgb, 1);
        let cost_lbl = format!("{} REQ", def.cost);
        draw_text(&mut self.fb, fw, fh, tt.x + tt.w - (cost_lbl.len() as i32) * 6 - 6, tt.y + 5, &cost_lbl, 0x67e8f9, 1);
        let deg = ((heading256 as i32 * 360) / 256) % 360;
        let dir_lbl = if is_hover_preview {
            format!("HOVER PREVIEW | {:03} DEG", deg)
        } else {
            format!("32-DIR TURNTABLE | {:03} DEG", deg)
        };
        draw_text(&mut self.fb, fw, fh, tt.x + 6, tt.y + tt.h - 11, &dir_lbl, 0x475569, 1);
        let tab_lbl = TAB_NAMES[(def.tab as usize) % NUM_TABS];
        draw_text(&mut self.fb, fw, fh, tt.x + tt.w - (tab_lbl.len() as i32) * 6 - 6, tt.y + tt.h - 11, tab_lbl, 0xfacc15, 1);

        // B. Unit Title, Role, Domain Badge & Terrain Affinity
        let tx = sr.x + 10;
        let tw = sr.w - 20;
        let mut y = tt.y + tt.h + 6;
        let (dom_lbl, dom_col) = domain_badge(def.target_domain);
        let dom_w = (dom_lbl.len() as i32) * 6 + 6;
        self.fill_rect(tx + tw - dom_w, y - 1, dom_w, 10, 0x0f1a2d);
        self.stroke_rect(tx + tw - dom_w, y - 1, dom_w, 10, dom_col);
        draw_text(&mut self.fb, fw, fh, tx + tw - dom_w + 3, y + 1, dom_lbl, dom_col, 1);

        let title_str = format!("{} {}", def.name, vet_stars(display_vet));
        let max_tc = ((tw - dom_w - 6) / 6).max(10) as usize;
        draw_text_shadow(&mut self.fb, fw, fh, tx, y, clip_str(&title_str, max_tc), 0xffffff, 1);
        y += 11;

        let tier_s = match def.deploy_tier {
            DEPLOY_INFILTRATE => "INFIL 43%",
            DEPLOY_RECON => "RECON 36%",
            _ => "MAIN 22%",
        };
        let role_str = format!("{} | {}M | {}", def.role, def.squad_size, tier_s);
        draw_text(&mut self.fb, fw, fh, tx, y, clip_str(&role_str, (tw / 6) as usize), fac_meta.primary_rgb, 1);
        y += 11;

        // Terrain Affinity pill + explanation
        let (aff_lbl, aff_fg, aff_bg) = affinity_badge(def.terrain_affinity);
        let aw = (aff_lbl.len() as i32) * 6 + 6;
        self.fill_rect(tx, y, aw, 10, aff_bg);
        self.stroke_rect(tx, y, aw, 10, aff_fg);
        draw_text(&mut self.fb, fw, fh, tx + 3, y + 2, aff_lbl, aff_fg, 1);
        let aff_desc = affinity_explanation(def.terrain_affinity);
        let aff_chars = ((tw - aw - 10) / 6).max(12) as usize;
        draw_text(&mut self.fb, fw, fh, tx + aw + 5, y + 2, clip_str(aff_desc, aff_chars), 0xcbd5e1, 1);
        y += 13;
        self.fill_rect(tx, y, tw, 1, 0x1b283d);
        y += 5;

        // C. Full WARNO Visual Stat Bars
        let hp_txt = format!("{} HP", def.hp);
        self.draw_stat_bar(tx, y, tw, "HEALTH", (def.hp as f32) / 300.0, 0x4ade80, &hp_txt, 0xe2e8f0);
        y += 12;

        // Armor F/S/R + ERA pips
        let arm_txt = if def.era > 0 {
            format!("F{} S{} R{} ERA{}", def.front_armor, def.side_armor, def.rear_armor, def.era)
        } else {
            format!("F{} S{} R{}", def.front_armor, def.side_armor, def.rear_armor)
        };
        self.draw_stat_bar(tx, y, tw, "ARMOR", (def.front_armor as f32) / 20.0, 0x38bdf8, &arm_txt, if def.era > 0 { 0xfacc15 } else { 0xcbd5e1 });
        y += 12;

        // Weapon AP / Damage Family
        let ap_txt = format!("AP {} {}", def.pen, clip_str(dmg_family_label(def.dmg_family), 10));
        self.draw_stat_bar(tx, y, tw, "PEN / WPN", (def.pen as f32) / 24.0, 0xfb923c, &ap_txt, 0xfdba74);
        y += 12;

        // Damage & Suppression
        let dmg_txt = format!("D:{} SUP:{}", def.damage, def.suppress);
        self.draw_stat_bar(tx, y, tw, "DMG / SUP", (def.damage as f32) / 120.0, 0xf87171, &dmg_txt, 0xfca5a5);
        y += 12;

        // Range & Live Veterancy-Adjusted Accuracy (including Min Range for indirect artillery)
        let vet_i = (display_vet as usize).min(3);
        let eff_acc = if def.base_acc > 0 {
            (def.base_acc + VET_ACC_ADD[vet_i]).min(99)
        } else {
            0
        };
        let rng_txt = if def.min_range_px > 0 {
            format!("{}-{}PX", def.min_range_px, def.range_px)
        } else if vet_i > 0 && def.base_acc > 0 {
            format!("{}PX ACC:{}%(+{})", def.range_px, eff_acc, VET_ACC_ADD[vet_i])
        } else {
            format!("{}PX ACC:{}%", def.range_px, eff_acc)
        };
        self.draw_stat_bar(
            tx,
            y,
            tw,
            "RANGE",
            (def.range_px as f32) / 1600.0,
            0x22d3ee,
            &rng_txt,
            if vet_i > 0 && def.base_acc > 0 && def.min_range_px == 0 { 0xfacc15 } else { 0x67e8f9 },
        );
        y += 12;

        // Optics & Stealth (optics calibrated to WARNO 1500..5000m scale!)
        let opt_txt = format!("OPT:{} STL:{}.{}", def.optics, def.stealth10 / 10, def.stealth10 % 10);
        self.draw_stat_bar(tx, y, tw, "OPTICS", (def.optics as f32) / 5000.0, 0xa78bfa, &opt_txt, 0xc4b5fd);
        y += 12;

        // Speed & Ammo
        let spd_px_s = (def.speed_fp * (TICK_RATE as i32)) >> FP_SHIFT;
        let spd_txt = format!("{}PX/S AM:{}", spd_px_s, def.ammo);
        self.draw_stat_bar(tx, y, tw, "MOBILITY", (spd_px_s as f32) / 110.0, 0x34d399, &spd_txt, 0xa7f3d0);
        y += 13;

        // Availability Curve Row (V0..V3)
        let av = def.avail_by_vet;
        let av_s = format!(
            "AVAIL: V0:{}  V1*:{}  V2**:{}  V3***:{}  MAX:{}",
            av[0], av[1], av[2], av[3], def.max_cards
        );
        draw_text(&mut self.fb, fw, fh, tx, y, clip_str(&av_s, (tw / 6) as usize), 0xfacc15, 1);
        y += 11;
        self.fill_rect(tx, y, tw, 1, 0x1b283d);
        y += 5;

        // D. Full Trait Chips (wrapped cleanly up to 2 rows)
        let (chips, n_chips) = collect_trait_chips(def.traits);
        if n_chips > 0 {
            let mut cx = tx;
            let mut cy = y;
            let mut rows = 1usize;
            for &(clbl, ccol) in chips.iter().take(n_chips) {
                let cw = (clbl.len() as i32) * 6 + 8;
                if cx + cw > tx + tw {
                    if rows >= 2 { break; }
                    cx = tx;
                    cy += 13;
                    rows += 1;
                }
                self.fill_rect(cx, cy, cw, 11, 0x0d1626);
                self.stroke_rect(cx, cy, cw, 11, ccol);
                draw_text(&mut self.fb, fw, fh, cx + 4, cy + 2, clbl, ccol, 1);
                cx += cw + 4;
            }
            y = cy + 15;
        } else {
            draw_text(&mut self.fb, fw, fh, tx, y, "TRAITS: STANDARD LINE COMBATANT", 0x64748b, 1);
            y += 12;
        }

        // E. COUNTERPLAY Tactical Note Box + Combat Specs Strip
        let ed_top = al.sidebar_vet_btns[0].y - 18;
        let cp_h = (ed_top - y - 46).clamp(36, 52);
        let cp_r = Rect::new(tx, y, tw, cp_h);
        self.fill_rect(cp_r.x, cp_r.y, cp_r.w, cp_r.h, 0x14100b);
        self.stroke_rect(cp_r.x, cp_r.y, cp_r.w, cp_r.h, 0x92400e);
        draw_text(&mut self.fb, fw, fh, cp_r.x + 6, cp_r.y + 4, "COUNTERPLAY:", 0xf59e0b, 1);
        let max_cp_lines = ((cp_h - 15) / 10).clamp(2, 3) as usize;
        self.draw_wrapped_text(cp_r.x + 6, cp_r.y + 15, cp_r.w - 12, 10, max_cp_lines, def.counterplay, 0xfde68a);

        // Combat Specs, Live Veterancy Modifiers & Special Ability sub-box (cleanly fills gap above card editor!)
        let sp_y = cp_r.y + cp_r.h + 5;
        let sp_h = ed_top - sp_y - 5;
        if sp_h >= 28 {
            self.fill_rect(tx, sp_y, tw, sp_h, 0x0b1220);
            self.stroke_rect(tx, sp_y, tw, sp_h, if vet_i > 0 { 0x334155 } else { 0x1e2c42 });
            let eff_rld_ticks = if def.reload_ticks > 0 {
                ((def.reload_ticks as i32 * VET_RELOAD_PCT[vet_i]) / 100).max(1)
            } else {
                0
            };
            let rld_ds = if eff_rld_ticks > 0 {
                ((eff_rld_ticks * 10 + (TICK_RATE as i32 / 2)) / (TICK_RATE as i32)).max(1)
            } else {
                0
            };
            let wpn_line = if def.splash_px > 0 {
                format!("WPN:{} | RLD:{}.{}S | SPL:{}PX", dmg_family_label(def.dmg_family), rld_ds / 10, rld_ds % 10, def.splash_px)
            } else {
                format!("WPN:{} | ACC:{}% | RLD:{}.{}S", dmg_family_label(def.dmg_family), eff_acc, rld_ds / 10, rld_ds % 10)
            };
            let max_sc = ((tw - 10) / 6).max(16) as usize;
            draw_text(&mut self.fb, fw, fh, tx + 5, sp_y + 5, clip_str(&wpn_line, max_sc), 0x93c5fd, 1);

            let vet_line = if vet_i > 0 {
                let rld_cut = 100 - VET_RELOAD_PCT[vet_i];
                let sup_cut = 100 - VET_SUPP_TAKEN_PCT[vet_i];
                let rec10 = (VET_REGEN_PER_TICK[vet_i] as i32 * 10) / 2;
                format!(
                    "VET {}{}: ACC+{}% RLD-{}% SUP-{}% REC {}.{}X",
                    vet_i,
                    vet_stars(vet_i as u8),
                    VET_ACC_ADD[vet_i],
                    rld_cut,
                    sup_cut,
                    rec10 / 10,
                    rec10 % 10
                )
            } else {
                "ROOKIE V0: BASE COMBAT STATS (MAX CARD AVAIL)".to_string()
            };
            let vet_col = if vet_i > 0 { 0xfacc15 } else { 0x94a3b8 };
            draw_text(&mut self.fb, fw, fh, tx + 5, sp_y + 17, clip_str(&vet_line, max_sc), vet_col, 1);

            if sp_h >= 40 {
                let spec_txt = if def.is_command {
                    "SPECIAL: SECTOR CAPTURE + LEADER AURA (+15%)"
                } else if def.transport_cap > 0 {
                    if (def.traits & TRAIT_SUBTERRANEAN) != 0 {
                        "SPECIAL: SUBTERRANEAN BURROW + INF TRANSPORT"
                    } else {
                        "SPECIAL: ARMORED INFANTRY CARRIER [U/Y/L]"
                    }
                } else if (def.traits & TRAIT_RADAR_AA) != 0 {
                    "SPECIAL: TOGGLEABLE RADAR AA [R] (SEAD TARGET)"
                } else if (def.traits & TRAIT_INDIRECT_ARTY) != 0 {
                    "SPECIAL: INDIRECT BARRAGE [B] / SMOKE [SH+B]"
                } else if def.is_supply {
                    "SPECIAL: REPAIRS HP & RESUPPLIES AMMO/ERA"
                } else if def.is_jammer {
                    "SPECIAL: EW RADAR/OPTICS JAMMING BUBBLE"
                } else {
                    match def.special {
                        SpecialKind::Jetpack => "SPECIAL: JETPACK RIDGE VAULT [J]",
                        SpecialKind::Phase => "SPECIAL: PHASE-BLINK FLANK [P]",
                        SpecialKind::Smoke => "SPECIAL: TACTICAL SMOKE LAUNCHER [G]",
                        SpecialKind::Shock => "SPECIAL: CQB SHOCK BREACH (+SUPPRESSION)",
                        SpecialKind::Sniper => "SPECIAL: RECON OVERWATCH & CORRECTED SHOT",
                        SpecialKind::ReconAir => "SPECIAL: HIGH-ALTITUDE AIRBORNE RECON",
                        SpecialKind::Strider => "SPECIAL: HEAVY BIPEDAL RIVER-WADING STRIDER",
                        _ => "SPECIAL: COMBINED-ARMS LINE ELEMENT",
                    }
                };
                draw_text(&mut self.fb, fw, fh, tx + 5, sp_y + 29, clip_str(spec_txt, max_sc), 0x67e8f9, 1);
            }
        }

        // F. Bottom Card Config Editor (when a deck card is selected and Picker is closed!)
        let ed_y = ed_top;
        self.fill_rect(sr.x + 4, ed_y, sr.w - 8, 1, 0x26354d);

        if self.armory.picker_tab.is_some() {
            let info_y = ed_y + 12;
            draw_text(&mut self.fb, fw, fh, tx, info_y, "UNIT PICKER ACTIVE", 0x38bdf8, 1);
            self.draw_wrapped_text(
                tx,
                info_y + 14,
                tw,
                12,
                4,
                "CLICK ANY UNIT CARD ON THE LEFT TO INSPECT ITS FULL WARNO STATS, CHOOSE VET & TRANSPORT BELOW, THEN CLICK + ADD CARD.",
                0x94a3b8,
            );
            let code = self.armory.active_deck.encode_code();
            draw_text(&mut self.fb, fw, fh, tx, al.btn_remove_card.y + 6, clip_str(&format!("CODE: {}", code), (tw / 6) as usize), 0x475569, 1);
            return;
        }

        if let Some(sel_idx) = self.armory.selected_card_idx
            && let Some(&card) = self.armory.active_deck.cards.get(sel_idx)
        {
            let cdef = &UNIT_DEFS[(card.unit_type as usize).min(NUM_UNIT_TYPES - 1)];
                let cfac = self.armory.active_deck.faction;
                let hdr_ed = format!("EDIT CARD #{} | REQ: {}", sel_idx + 1, card.deploy_cost());
                draw_text(&mut self.fb, fw, fh, tx, ed_y + 5, clip_str(&hdr_ed, (tw / 6) as usize), 0xfacc15, 1);

                // Inline Vet buttons (0..3)
                for v in 0..4usize {
                    let vr = al.sidebar_vet_btns[v];
                    let av = cdef.avail_by_vet[v];
                    let enabled = av > 0;
                    let active = enabled && card.vet == v as u8;
                    let hov = enabled && vr.contains(mx, my);
                    let bg = if !enabled { 0x090c12 } else if active { 0x28210a } else if hov { 0x162234 } else { 0x0d1524 };
                    let bcol = if !enabled { 0x1a2230 } else if active { 0xfacc15 } else if hov { 0x67e8f9 } else { 0x283852 };
                    self.fill_rect(vr.x, vr.y, vr.w, vr.h, bg);
                    self.stroke_rect(vr.x, vr.y, vr.w, vr.h, bcol);
                    let lbl = if enabled {
                        format!("V{} X{}", v, av)
                    } else {
                        format!("V{} --", v)
                    };
                    draw_text_centered(&mut self.fb, fw, fh, vr.x + vr.w / 2, vr.y + 7, &lbl, if !enabled { 0x475569 } else if active { 0xfacc15 } else { 0xe2e8f0 }, 1);
                }

                // Inline Regiment Platoon / Command Group Assignment (`1..9, 0, -`)
                let plt_hdr_y = al.sidebar_plt_btns[0].y - 11;
                let plt_lbl = if (card.platoon as usize) < MAX_PLATOONS {
                    format!("PLATOON [{}]: {}", platoon_key_label(card.platoon), self.armory.active_deck.platoons[card.platoon as usize].name)
                } else {
                    "PLATOON: UNASSIGNED (CLICK 1-0)".to_string()
                };
                draw_text(&mut self.fb, fw, fh, tx, plt_hdr_y, clip_str(&plt_lbl, (tw / 6) as usize), 0x38bdf8, 1);
                for p in 0..11usize {
                    let pb = al.sidebar_plt_btns[p];
                    let pid = if p < MAX_PLATOONS { p as u8 } else { NO_PLATOON };
                    let active = card.platoon == pid;
                    let hov = pb.contains(mx, my);
                    let bg = if active { 0x28210a } else if hov { 0x162234 } else { 0x0d1524 };
                    let bcol = if active { 0xfacc15 } else if hov { 0x67e8f9 } else { 0x283852 };
                    self.fill_rect(pb.x, pb.y, pb.w, pb.h, bg);
                    self.stroke_rect(pb.x, pb.y, pb.w, pb.h, bcol);
                    draw_text_centered(&mut self.fb, fw, fh, pb.x + pb.w / 2, pb.y + 6, platoon_key_label(pid), if active { 0xfacc15 } else { 0xcbd5e1 }, 1);
                }

                // Inline Transport pairing buttons
                let trn_hdr_y = al.sidebar_trn_btns[0].y - 12;
                let trn_hdr = if cdef.can_garrison {
                    if let Some((ttag, _)) = transport_micro_tag(display_trn) {
                        format!("PAIRED TRANSPORT ({}):", ttag)
                    } else {
                        "PAIRED TRANSPORT (ON FOOT):".to_string()
                    }
                } else {
                    "TRANSPORT: ORGANIC VEHICLE / AIR".to_string()
                };
                draw_text(&mut self.fb, fw, fh, tx, trn_hdr_y, clip_str(&trn_hdr, (tw / 6) as usize), 0x34d399, 1);

                let transports = faction_transports(cfac);
                for (k, &tr) in al.sidebar_trn_btns.iter().enumerate() {
                    if !cdef.can_garrison {
                        self.fill_rect(tr.x, tr.y, tr.w, tr.h, 0x070b12);
                        self.stroke_rect(tr.x, tr.y, tr.w, tr.h, 0x141d2c);
                        if k == 0 {
                            draw_text_centered(&mut self.fb, fw, fh, tr.x + tr.w / 2, tr.y + 8, "N/A", 0x475569, 1);
                        }
                        continue;
                    }
                    if let Some(&trn_ut) = transports.get(k) {
                        let active = card.transport_type == trn_ut;
                        let hov = tr.contains(mx, my);
                        let bg = if active { 0x0c2822 } else if hov { 0x162234 } else { 0x0d1524 };
                        let bcol = if active { 0x34d399 } else if hov { 0x67e8f9 } else { 0x283852 };
                        self.fill_rect(tr.x, tr.y, tr.w, tr.h, bg);
                        self.stroke_rect(tr.x, tr.y, tr.w, tr.h, bcol);
                        let lbl = if trn_ut == NO_TRANSPORT {
                            "ON FOOT (+0)".to_string()
                        } else {
                            let td = &UNIT_DEFS[trn_ut as usize];
                            format!("{} +{}", td.code, td.cost)
                        };
                        draw_text_centered(
                            &mut self.fb,
                            fw,
                            fh,
                            tr.x + tr.w / 2,
                            tr.y + 8,
                            clip_str(&lbl, ((tr.w - 6) / 6).max(6) as usize),
                            if active { 0x4ade80 } else { 0xdce6f2 },
                            1,
                        );
                    } else {
                        self.fill_rect(tr.x, tr.y, tr.w, tr.h, 0x070b12);
                        self.stroke_rect(tr.x, tr.y, tr.w, tr.h, 0x141d2c);
                    }
                }

                // [REMOVE CARD] & [CLONE +X AP] buttons
                self.draw_button(al.btn_remove_card, "REMOVE CARD", false, 0xf87171);
                let dup_res = self.armory.active_deck.can_add_card(card.unit_type, card.vet, card.transport_type);
                let dup_lbl = match dup_res {
                    Ok(ap) => format!("CLONE (+{} AP)", ap),
                    Err(_) => "MAXED / NO AP".to_string(),
                };
                self.draw_button(al.btn_dup_card, &dup_lbl, dup_res.is_ok(), if dup_res.is_ok() { 0x38bdf8 } else { 0x475569 });
                return;
        }

        draw_text(&mut self.fb, fw, fh, tx, ed_y + 14, "NO CARD SELECTED", 0x94a3b8, 1);
        self.draw_wrapped_text(
            tx,
            ed_y + 28,
            tw,
            12,
            3,
            "CLICK ANY CARD IN THE 7-TAB MATRIX TO EDIT VETERANCY & TRANSPORT, OR CLICK [+ AP] TO ADD NEW CARDS.",
            0x64748b,
        );
    }

    pub fn armory_hit_test(&self, fx: i32, fy: i32, right_click: bool) -> ArmoryAction {
        let al = self.layout.armory;
        let fac = self.armory.active_deck.faction.min((NUM_LAUNCH_FACTIONS - 1) as u8);

        // 1. Top Header controls (always reachable on LMB)
        if !right_click {
            if al.btn_back.contains(fx, fy) { return ArmoryAction::BackToMenu; }
            for (i, tab) in al.fac_tabs.iter().enumerate() {
                if tab.contains(fx, fy) { return ArmoryAction::SelectFaction(i as u8); }
            }
            for (i, tab) in al.exp_tabs.iter().enumerate() {
                if tab.w > 0 && tab.contains(fx, fy) {
                    return ArmoryAction::SelectFaction((NUM_LAUNCH_FACTIONS + i) as u8);
                }
            }
            if al.btn_army_prev.contains(fx, fy) { return ArmoryAction::PrevArmy; }
            if al.btn_army_next.contains(fx, fy) { return ArmoryAction::NextArmy; }
            if al.btn_new.contains(fx, fy) { return ArmoryAction::NewArmy; }
            if al.btn_save.contains(fx, fy) { return ArmoryAction::SaveArmy; }
            if al.btn_clone.contains(fx, fy) { return ArmoryAction::CloneArmy; }
            if al.btn_del.contains(fx, fy) { return ArmoryAction::DeleteArmy; }
            if al.btn_view_tabs.contains(fx, fy) { return ArmoryAction::SetViewPlatoon(false); }
            if al.btn_view_platoons.contains(fx, fy) { return ArmoryAction::SetViewPlatoon(true); }
            if al.btn_launch_deck.contains(fx, fy) { return ArmoryAction::LaunchWithDeck; }
            if al.btn_launch_red.contains(fx, fy) { return ArmoryAction::LaunchWithRedDeck; }
        }

        // 2. Unit Picker Modal Overlay
        if let Some(tab) = self.armory.picker_tab {
            if right_click || al.picker_close_btn.contains(fx, fy) {
                return ArmoryAction::ClosePicker;
            }
            let units = filtered_picker_units(fac, tab, self.armory.picker_trait_filter);
            let total_pages = units.len().max(1).div_ceil(12);
            if total_pages > 1 {
                if al.picker_prev_btn.contains(fx, fy) {
                    return ArmoryAction::PickerPageStep(-1);
                }
                if al.picker_next_btn.contains(fx, fy) {
                    return ArmoryAction::PickerPageStep(1);
                }
            }
            let cur_page = self.armory.picker_page.min(total_pages - 1);
            let page_start = cur_page * 12;
            for (i, &ut) in units.iter().skip(page_start).take(12).enumerate() {
                if al.picker_card_rects[i].contains(fx, fy) {
                    return ArmoryAction::PickerSelectUnit(ut);
                }
            }
            for (v, vb) in al.picker_vet_btns.iter().enumerate() {
                if vb.contains(fx, fy) {
                    return ArmoryAction::PickerSetVet(v as u8);
                }
            }
            let transports = faction_transports(fac);
            for (k, tb) in al.picker_trn_btns.iter().enumerate() {
                if tb.contains(fx, fy) {
                    if let Some(&trn_ut) = transports.get(k) {
                        return ArmoryAction::PickerSetTransport(trn_ut);
                    }
                    return ArmoryAction::None;
                }
            }
            for (p, pb) in al.picker_plt_btns.iter().enumerate() {
                if pb.contains(fx, fy) {
                    let pid = if p < MAX_PLATOONS { p as u8 } else { NO_PLATOON };
                    return ArmoryAction::PickerSetPlatoon(pid);
                }
            }
            if al.picker_add_btn.contains(fx, fy) {
                return ArmoryAction::PickerAddCard;
            }
            if !al.picker_rect.contains(fx, fy) && !al.sidebar_rect.contains(fx, fy) {
                return ArmoryAction::ClosePicker;
            }
            return ArmoryAction::None;
        }

        // 3. Matrix Hit-Test (Regiment Platoon View OR Classic 7-Tab AP Matrix)
        let meta = &FACTION_META[fac as usize];
        if self.armory.platoon_view {
            if !right_click {
                for (t, br) in al.plt_add_tab_btns.iter().enumerate() {
                    if br.contains(fx, fy) {
                        return ArmoryAction::OpenPicker(t as u8);
                    }
                }
                if al.btn_plt_page.contains(fx, fy) {
                    return ArmoryAction::TogglePlatoonPage;
                }
            }
            for row in 0..7usize {
                let plt_opt: Option<u8> = if self.armory.platoon_page == 0 {
                    Some(row as u8)
                } else if row < 3 {
                    Some((7 + row) as u8)
                } else if row == 3 {
                    Some(NO_PLATOON)
                } else {
                    None
                };
                let Some(plt_id) = plt_opt else { continue };
                if !right_click && plt_id != NO_PLATOON && al.plt_form_btns[row].contains(fx, fy) {
                    return ArmoryAction::CyclePlatoonFormation(plt_id);
                }
                let p_cards = self.armory.active_deck.platoon_card_indices(plt_id);
                for (col, &deck_idx) in p_cards.iter().take(7).enumerate() {
                    if al.plt_card_rects[row][col].contains(fx, fy) {
                        return if right_click {
                            ArmoryAction::RemoveDeckCard(deck_idx)
                        } else {
                            ArmoryAction::SelectDeckCard(deck_idx)
                        };
                    }
                }
            }
        } else {
            for t in 0..NUM_TABS {
                let tab_cards = self.armory.active_deck.tab_card_indices(t as u8);
                let max_slots = meta.slot_costs[t].len().min(8);
                if !right_click && al.tab_hdr_rects[t].contains(fx, fy) && tab_cards.len() < max_slots {
                    return ArmoryAction::OpenPicker(t as u8);
                }
                for s_idx in 0..max_slots {
                    if al.slot_rects[t][s_idx].contains(fx, fy) {
                        if s_idx < tab_cards.len() {
                            return if right_click {
                                ArmoryAction::RemoveDeckCard(tab_cards[s_idx])
                            } else {
                                ArmoryAction::SelectDeckCard(tab_cards[s_idx])
                            };
                        } else if s_idx == tab_cards.len() && !right_click {
                            return ArmoryAction::OpenPicker(t as u8);
                        }
                    }
                }
            }
        }

        // 4. Right Tactical Dossier Sidebar
        if !right_click && al.sidebar_rect.contains(fx, fy) {
            if self.armory.preview_expansion.is_some() {
                let ret_r = Rect::new(al.btn_remove_card.x, al.btn_remove_card.y, al.sidebar_rect.w - 16, al.btn_remove_card.h);
                if ret_r.contains(fx, fy) {
                    return ArmoryAction::SelectFaction(fac);
                }
                return ArmoryAction::None;
            }
            if let Some(sel_idx) = self.armory.selected_card_idx
                && sel_idx < self.armory.active_deck.cards.len()
            {
                for (v, vb) in al.sidebar_vet_btns.iter().enumerate() {
                    if vb.contains(fx, fy) {
                        return ArmoryAction::SetSelectedVet(v as u8);
                    }
                }
                for (p, pb) in al.sidebar_plt_btns.iter().enumerate() {
                    if pb.contains(fx, fy) {
                        let pid = if p < MAX_PLATOONS { p as u8 } else { NO_PLATOON };
                        return ArmoryAction::SetSelectedPlatoon(pid);
                    }
                }
                let transports = faction_transports(fac);
                for (k, tb) in al.sidebar_trn_btns.iter().enumerate() {
                    if tb.contains(fx, fy) {
                        if let Some(&trn_ut) = transports.get(k) {
                            return ArmoryAction::SetSelectedTransport(trn_ut);
                        }
                        return ArmoryAction::None;
                    }
                }
                if al.btn_remove_card.contains(fx, fy) {
                    return ArmoryAction::RemoveDeckCard(sel_idx);
                }
                if al.btn_dup_card.contains(fx, fy) {
                    return ArmoryAction::DuplicateSelectedCard;
                }
            }
        }

        ArmoryAction::None
    }

    pub fn apply_armory_action(&mut self, action: ArmoryAction) -> Option<String> {
        match action {
            ArmoryAction::None => None,
            ArmoryAction::BackToMenu => {
                self.armory.sync_active_back_to_list();
                self.armory.picker_tab = None;
                self.armory.preview_expansion = None;
                self.show_armory = false;
                self.show_launch_menu = true;
                Some("RETURNED TO COMMAND LAUNCH MENU".to_string())
            }
            ArmoryAction::SelectFaction(f) => {
                self.armory.sync_active_back_to_list();
                self.armory.select_faction(f);
                if (f as usize) >= NUM_LAUNCH_FACTIONS {
                    let code = FACTION_META[(f as usize) % NUM_FACTIONS_TOTAL].code;
                    Some(format!("EXPANSION PREVIEW: {}", code))
                } else {
                    let code = FACTION_META[f as usize].code;
                    Some(format!("LOADED {} BATTLEGROUP", code))
                }
            }
            ArmoryAction::PrevArmy | ArmoryAction::NextArmy => {
                self.armory.sync_active_back_to_list();
                let fac = self.armory.active_deck.faction;
                let list = self.armory.armies_for_faction(fac);
                if list.len() > 1 {
                    let cur_pos = list.iter().position(|&idx| idx == self.armory.active_army_idx).unwrap_or(0) as isize;
                    let delta = if action == ArmoryAction::PrevArmy { -1 } else { 1 };
                    let next_pos = (cur_pos + delta).rem_euclid(list.len() as isize) as usize;
                    let idx = list[next_pos];
                    self.armory.active_army_idx = idx;
                    self.armory.active_deck = self.armory.saved_armies[idx].clone();
                    self.armory.selected_card_idx = if self.armory.active_deck.cards.is_empty() { None } else { Some(0) };
                    if let Some(c) = self.armory.active_deck.cards.first() {
                        self.armory.inspected_unit = c.unit_type;
                    }
                    self.armory.picker_tab = None;
                    self.armory.status_msg = format!("LOADED ARMY: {}", self.armory.active_deck.name);
                    self.armory.status_col = 0x38bdf8;
                    return Some(self.armory.status_msg.clone());
                }
                None
            }
            ArmoryAction::NewArmy => {
                self.armory.sync_active_back_to_list();
                let fac = self.armory.active_deck.faction;
                let code = FACTION_META[fac as usize].code;
                let mut n = self.armory.armies_for_faction(fac).len() + 1;
                let mut name = format!("{} BG-{}", code, n);
                while self.armory.saved_armies.iter().any(|d| d.name == name) {
                    n += 1;
                    name = format!("{} BG-{}", code, n);
                }
                let deck = ArmyDeck::new(name.clone(), fac);
                self.armory.saved_armies.push(deck.clone());
                self.armory.active_army_idx = self.armory.saved_armies.len() - 1;
                self.armory.active_deck = deck;
                self.armory.selected_card_idx = None;
                self.armory.picker_tab = None;
                self.armory.status_msg = format!("CREATED {} - ADD 1 CMD CARD + UNITS!", name);
                self.armory.status_col = 0xfacc15;
                Some(self.armory.status_msg.clone())
            }
            ArmoryAction::SaveArmy => {
                if let Err(e) = self.armory.active_deck.validate() {
                    self.armory.status_msg = format!("SAVE BLOCKED: {}", e);
                    self.armory.status_col = 0xf87171;
                    return Some(self.armory.status_msg.clone());
                }
                self.armory.sync_active_back_to_list();
                match save_army(&self.armory.active_deck) {
                    Ok(_) => {
                        self.armory.status_msg = format!("SAVED [{}] TO DISK!", self.armory.active_deck.name);
                        self.armory.status_col = 0x4ade80;
                    }
                    Err(e) => {
                        self.armory.status_msg = format!("DISK SAVE ERR: {}", e);
                        self.armory.status_col = 0xf87171;
                    }
                }
                Some(self.armory.status_msg.clone())
            }
            ArmoryAction::CloneArmy => {
                self.armory.sync_active_back_to_list();
                let mut cloned = self.armory.active_deck.clone();
                let base = cloned.name.clone();
                let mut k = 2usize;
                let mut new_name = format!("{} V{}", clip_str(&base, 22), k);
                while self.armory.saved_armies.iter().any(|d| d.name == new_name) {
                    k += 1;
                    new_name = format!("{} V{}", clip_str(&base, 22), k);
                }
                cloned.name = new_name.clone();
                self.armory.saved_armies.push(cloned.clone());
                self.armory.active_army_idx = self.armory.saved_armies.len() - 1;
                self.armory.active_deck = cloned;
                if self.armory.active_deck.validate().is_ok() {
                    let _ = save_army(&self.armory.active_deck);
                }
                self.armory.status_msg = format!("CLONED AS {}", new_name);
                self.armory.status_col = 0x4ade80;
                Some(self.armory.status_msg.clone())
            }
            ArmoryAction::DeleteArmy => {
                let fac = self.armory.active_deck.faction;
                let del_name = self.armory.active_deck.name.clone();
                let _ = delete_army(&del_name);
                if self.armory.active_army_idx < self.armory.saved_armies.len() {
                    self.armory.saved_armies.remove(self.armory.active_army_idx);
                }
                if self.armory.armies_for_faction(fac).is_empty() {
                    self.armory.saved_armies.push(ArmyDeck::starter_deck(fac));
                }
                self.armory.select_faction(fac);
                self.armory.clamp_launch_indices();
                self.armory.status_msg = format!("DELETED [{}]", del_name);
                self.armory.status_col = 0xfb923c;
                Some(self.armory.status_msg.clone())
            }
            ArmoryAction::SelectDeckCard(idx) => {
                if idx < self.armory.active_deck.cards.len() {
                    self.armory.preview_expansion = None;
                    self.armory.selected_card_idx = Some(idx);
                    self.armory.inspected_unit = self.armory.active_deck.cards[idx].unit_type;
                }
                None
            }
            ArmoryAction::RemoveDeckCard(idx) => {
                if self.armory.active_deck.remove_card(idx) {
                    if self.armory.active_deck.cards.is_empty() {
                        self.armory.selected_card_idx = None;
                    } else {
                        let next_sel = idx.min(self.armory.active_deck.cards.len() - 1);
                        self.armory.selected_card_idx = Some(next_sel);
                        self.armory.inspected_unit = self.armory.active_deck.cards[next_sel].unit_type;
                    }
                    self.armory.sync_active_back_to_list();
                    self.armory.status_msg = format!("REMOVED CARD (AP: {}/{})", self.armory.active_deck.used_ap(), MAX_DECK_AP);
                    self.armory.status_col = 0xfacc15;
                    return Some(self.armory.status_msg.clone());
                }
                None
            }
            ArmoryAction::DuplicateSelectedCard => {
                if let Some(sel) = self.armory.selected_card_idx
                    && let Some(&c) = self.armory.active_deck.cards.get(sel)
                {
                    match self.armory.active_deck.add_card_to_platoon(c.unit_type, c.vet, c.transport_type, c.platoon) {
                        Ok(()) => {
                            let new_i = self.armory.active_deck.cards.len() - 1;
                            self.armory.selected_card_idx = Some(new_i);
                            self.armory.sync_active_back_to_list();
                            self.armory.status_msg = format!("CLONED {} (AP: {}/{})", UNIT_DEFS[c.unit_type as usize].name, self.armory.active_deck.used_ap(), MAX_DECK_AP);
                            self.armory.status_col = 0x4ade80;
                        }
                        Err(e) => {
                            self.armory.status_msg = format!("CLONE BLOCKED: {}", e);
                            self.armory.status_col = 0xf87171;
                        }
                    }
                    return Some(self.armory.status_msg.clone());
                }
                None
            }
            ArmoryAction::SetSelectedVet(v) => {
                if let Some(sel) = self.armory.selected_card_idx
                    && let Some(c) = self.armory.active_deck.cards.get_mut(sel)
                {
                    let def = &UNIT_DEFS[(c.unit_type as usize).min(NUM_UNIT_TYPES - 1)];
                    if def.avail_by_vet[(v as usize).min(3)] > 0 {
                        c.vet = v.min(3);
                        self.armory.sync_active_back_to_list();
                    }
                }
                None
            }
            ArmoryAction::SetSelectedTransport(trn_ut) => {
                let fac = self.armory.active_deck.faction;
                if let Some(sel) = self.armory.selected_card_idx
                    && let Some(ut) = self.armory.active_deck.cards.get(sel).map(|c| c.unit_type)
                {
                    let def = &UNIT_DEFS[(ut as usize).min(NUM_UNIT_TYPES - 1)];
                    if trn_ut == NO_TRANSPORT || (def.can_garrison && faction_transports(fac).contains(&trn_ut)) {
                        for card in &mut self.armory.active_deck.cards {
                            if card.unit_type == ut {
                                card.transport_type = trn_ut;
                            }
                        }
                        self.armory.sync_active_back_to_list();
                    }
                }
                None
            }
            ArmoryAction::OpenPicker(tab) => {
                self.armory.open_picker(tab);
                None
            }
            ArmoryAction::ClosePicker => {
                self.armory.picker_tab = None;
                None
            }
            ArmoryAction::PickerPageStep(delta) => {
                if let Some(tab) = self.armory.picker_tab {
                    let units = faction_units_in_tab(self.armory.active_deck.faction, tab);
                    let total_pages = units.len().max(1).div_ceil(12);
                    if total_pages > 1 {
                        let cur = self.armory.picker_page.min(total_pages - 1) as isize;
                        let next = (cur + delta as isize).rem_euclid(total_pages as isize) as usize;
                        self.armory.picker_page = next;
                        if let Some(&first_ut) = units.get(next * 12) {
                            self.armory.select_picker_unit(first_ut);
                        }
                    }
                }
                None
            }
            ArmoryAction::PickerSelectUnit(ut) => {
                self.armory.select_picker_unit(ut);
                None
            }
            ArmoryAction::PickerSetVet(v) => {
                let def = &UNIT_DEFS[(self.armory.picker_unit as usize).min(NUM_UNIT_TYPES - 1)];
                if def.avail_by_vet[(v as usize).min(3)] > 0 {
                    self.armory.picker_vet = v.min(3);
                }
                None
            }
            ArmoryAction::PickerSetTransport(trn_ut) => {
                let fac = self.armory.active_deck.faction;
                let def = &UNIT_DEFS[(self.armory.picker_unit as usize).min(NUM_UNIT_TYPES - 1)];
                if trn_ut == NO_TRANSPORT || (def.can_garrison && faction_transports(fac).contains(&trn_ut)) {
                    self.armory.picker_transport = trn_ut;
                }
                None
            }
            ArmoryAction::PickerSetPlatoon(plt) => {
                self.armory.picker_platoon = if (plt as usize) < MAX_PLATOONS { plt } else { NO_PLATOON };
                None
            }
            ArmoryAction::SetViewPlatoon(v) => {
                self.armory.platoon_view = v;
                None
            }
            ArmoryAction::TogglePlatoonPage => {
                self.armory.platoon_page = if self.armory.platoon_page == 0 { 1 } else { 0 };
                None
            }
            ArmoryAction::CyclePlatoonFormation(plt) => {
                if (plt as usize) < MAX_PLATOONS {
                    self.armory.active_deck.cycle_platoon_formation(plt);
                    self.armory.sync_active_back_to_list();
                    let p = &self.armory.active_deck.platoons[plt as usize];
                    self.armory.status_msg = format!(
                        "PLATOON [{}] {} -> FORM: {}",
                        platoon_key_label(plt),
                        p.name,
                        formation_label(p.formation)
                    );
                    self.armory.status_col = 0x4ade80;
                    return Some(self.armory.status_msg.clone());
                }
                None
            }
            ArmoryAction::SetSelectedPlatoon(plt) => {
                let ut_opt = self.armory.selected_card_idx.and_then(|sel| {
                    let c = self.armory.active_deck.cards.get_mut(sel)?;
                    let clean_p = if (plt as usize) < MAX_PLATOONS { plt } else { NO_PLATOON };
                    c.platoon = clean_p;
                    Some((c.unit_type, clean_p))
                });
                if let Some((ut, clean_p)) = ut_opt {
                    self.armory.sync_active_back_to_list();
                    self.armory.status_msg = if clean_p != NO_PLATOON {
                        format!(
                            "ASSIGNED {} TO PLATOON [{}] {}",
                            UNIT_DEFS[ut as usize].code,
                            platoon_key_label(clean_p),
                            self.armory.active_deck.platoons[clean_p as usize].name
                        )
                    } else {
                        format!("UNASSIGNED {} FROM PLATOON", UNIT_DEFS[ut as usize].code)
                    };
                    self.armory.status_col = 0x38bdf8;
                    return Some(self.armory.status_msg.clone());
                }
                None
            }
            ArmoryAction::PickerAddCard => {
                let ut = self.armory.picker_unit;
                let vet = self.armory.picker_vet;
                let trn = self.armory.picker_transport;
                let plt = self.armory.picker_platoon;
                match self.armory.active_deck.add_card_to_platoon(ut, vet, trn, plt) {
                    Ok(()) => {
                        let new_idx = self.armory.active_deck.cards.len() - 1;
                        self.armory.selected_card_idx = Some(new_idx);
                        self.armory.inspected_unit = ut;
                        self.armory.picker_tab = None;
                        self.armory.sync_active_back_to_list();
                        self.armory.status_msg = format!(
                            "ADDED {} -> PLT [{}] (AP: {}/{})",
                            UNIT_DEFS[ut as usize].name,
                            platoon_key_label(plt),
                            self.armory.active_deck.used_ap(),
                            MAX_DECK_AP
                        );
                        self.armory.status_col = 0x4ade80;
                    }
                    Err(e) => {
                        self.armory.status_msg = format!("BLOCKED: {}", e);
                        self.armory.status_col = 0xf87171;
                    }
                }
                Some(self.armory.status_msg.clone())
            }
            ArmoryAction::LaunchWithDeck | ArmoryAction::LaunchWithRedDeck => {
                if let Err(e) = self.armory.active_deck.validate() {
                    self.armory.status_msg = format!("DECK INVALID: {}", e);
                    self.armory.status_col = 0xf87171;
                    return Some(self.armory.status_msg.clone());
                }
                self.armory.sync_active_back_to_list();
                let fac = self.armory.active_deck.faction;
                let list = self.armory.armies_for_faction(fac);
                let rel_pos = list.iter().position(|&idx| idx == self.armory.active_army_idx).unwrap_or(0);
                let is_red = action == ArmoryAction::LaunchWithRedDeck;
                if is_red {
                    self.armory.red_faction = fac;
                    self.armory.red_army_idx = rel_pos;
                } else {
                    self.armory.blue_faction = fac;
                    self.armory.blue_army_idx = rel_pos;
                }
                self.armory.picker_tab = None;
                self.show_armory = false;
                self.show_launch_menu = true;
                Some(format!(
                    "{} FORCE SET TO {}",
                    if is_red { "RED" } else { "BLUE" },
                    self.armory.active_deck.name
                ))
            }
        }
    }

    pub fn write_png(&self, path: &str) -> std::io::Result<()> {
        write_rgb_png(path, self.fb_w, self.fb_h, &self.fb)
    }
}

#[cfg(test)]
mod depth_audit_tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::Path;

    fn item_key(d: &DepthItem) -> (u8, i32, i32, i32) {
        let tag = match d.kind {
            RenderKind::Prop { prop_idx, .. } => (1u8, prop_idx as i32),
            RenderKind::Building { .. } => (2u8, 0),
            RenderKind::Unit { idx } => (3u8, idx as i32),
            RenderKind::Soldier { unit_idx, member } => (4u8, (unit_idx as i32) * 8 + (member as i32)),
            RenderKind::Wreck { idx } => (5u8, idx as i32),
            RenderKind::DroidCorpse { idx } => (7u8, idx as i32),
            RenderKind::AirWreck { idx } => (8u8, idx as i32),
            RenderKind::Fire { idx } => (6u8, idx as i32),
        };
        (tag.0, tag.1, d.depth, d.tie)
    }

    #[test]
    fn depth_sort_deterministic_and_aabb_exact() {
        // 1. Unit test rectangular building + 2-tile wall vs surrounding units/barrels!
        //    5x2 Shopping Mall at [160, 240] x [160, 192] (center 200, 176 -> depth 376)
        let mk_item = |depth: i32, tie: i32, x0: i16, y0: i16, x1: i16, y1: i16, kind: RenderKind| DepthItem {
            depth, tie, x0, y0, x1, y1, y_min: 0, y_max: 1000, kind,
        };
        let mall = mk_item(376, depth_tie_key(200, 176, 1, 0), 160, 160, 240, 192,
            RenderKind::Building { sx: 100.0, sy: 100.0, prop_slot: 0, alpha: 255 });
        // Tank behind back-right corner (wx=236, wy=154 -> depth 390 > 376, YET strictly behind Mall!)
        let tank_behind = mk_item(390, depth_tie_key(236, 154, 3, 1), 236, 154, 236, 154,
            RenderKind::Unit { idx: 1 });
        // Tank in front of front-left entrance (wx=166, wy=198 -> depth 364 < 376, YET strictly in front of Mall!)
        let tank_front = mk_item(364, depth_tie_key(166, 198, 3, 2), 166, 198, 166, 198,
            RenderKind::Unit { idx: 2 });
        let mut list = vec![mall, tank_behind, tank_front];
        sort_depth_list(&mut list);
        let pos = |k: u8, id: u16| list.iter().position(|d| match (k, d.kind) {
            (1, RenderKind::Building { .. }) => true,
            (2, RenderKind::Unit { idx }) => idx == id,
            _ => false,
        }).unwrap();
        assert!(pos(2, 1) < pos(1, 0), "Tank behind 5x2 mall must render BEFORE mall!");
        assert!(pos(1, 0) < pos(2, 2), "Tank in front of 5x2 mall must render AFTER mall!");

        // 2. Verify ALL 3 maps: ZERO AABB inversions + ZERO pan/zoom z-order flips!
        let mut r = PixelRenderer::with_size(1920, 1080);
        r.show_launch_menu = false;
        r.fog_of_war = false;
        r.rain_fx = false;
        let disp = DisplaySettings { win_w: 1920, win_h: 1080, ..DisplaySettings::default() };
        let empty = BTreeSet::new();

        for map_id in 0..NUM_MAPS as i32 {
            let mut sess = GameSession::new_on_map(0xA0D1_0000 + map_id as u32, 0, map_id);
            sess.sim.enable_red_ai = false;
            sess.state.phase = PHASE_BATTLE;
            for i in 0..MAX_UNITS { sess.state.u_active[i] = 0; }
            sess.state.unit_alive = 0;

            r.clear_cosmetics();
            r.set_zoom_instant(r.fit_overview_zoom());
            r.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
            r.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);

            // Check ZERO strict isometric AABB occlusion violations across the entire map!
            let dl = &r.depth_list;
            let mut aabb_violations = 0usize;
            for i in 0..dl.len() {
                let a = &dl[i];
                let a_ix2 = (a.x0 as i32 + a.x1 as i32) - (a.y0 as i32 + a.y1 as i32);
                for j in (i + 1)..dl.len() {
                    let b = &dl[j];
                    if (b.depth - a.depth).abs() > 72 { continue; }
                    if a.y_min <= b.y_max && b.y_min <= a.y_max {
                        let b_ix2 = (b.x0 as i32 + b.x1 as i32) - (b.y0 as i32 + b.y1 as i32);
                        if (a_ix2 - b_ix2).abs() <= 480 && iso_strictly_behind(b, a) {
                            aabb_violations += 1;
                        }
                    }
                }
            }
            assert_eq!(aabb_violations, 0, "Map {map_id} had {aabb_violations} AABB occlusion violations!");

            // Record overview order of every item, then pan/zoom to dense depots and assert ZERO order flips!
            let mut ov_rank: HashMap<(u8, i32, i32, i32), usize> = HashMap::with_capacity(dl.len());
            for (rank, it) in dl.iter().enumerate() {
                ov_rank.insert(item_key(it), rank);
            }

            let hotspots: &[(i32, i32)] = match map_id {
                0 => &[(193, 134), (71, 118), (185, 69)],
                1 => &[(20, 134), (106, 206), (150, 34)],
                _ => &[(42, 138), (178, 94)],
            };
            for &(hx, hy) in hotspots {
                for &z in &[1.25f32, 1.85f32] {
                    r.set_zoom_instant(z);
                    r.center_camera_on_world(hx * TILE_PX + 8, hy * TILE_PX + 8);
                    r.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
                    let mut prev_ov: Option<usize> = None;
                    let mut flips = 0usize;
                    // Check pairwise invariance among overlapping items!
                    let sub = &r.depth_list;
                    for i in 0..sub.len() {
                        let Some(&ri) = ov_rank.get(&item_key(&sub[i])) else { continue; };
                        for j in (i + 1)..sub.len() {
                            if sub[i].y_min > sub[j].y_max || sub[j].y_min > sub[i].y_max { continue; }
                            let Some(&rj) = ov_rank.get(&item_key(&sub[j])) else { continue; };
                            if ri > rj {
                                flips += 1;
                            }
                        }
                        let _ = prev_ov.replace(ri);
                    }
                    assert_eq!(flips, 0, "Map {map_id} hotspot ({hx},{hy}) at zoom {z} flipped {flips} overlapping pairs vs overview!");
                }
            }
        }

        // Optional zoomed QA closeup dump when NEON_DUMP_DEPTH_QA=<dir> is set!
        if let Ok(out_dir) = std::env::var("NEON_DUMP_DEPTH_QA") {
            std::fs::create_dir_all(&out_dir).expect("mkdir qa");
            let shots: &[(i32, &str, i32, i32, f32, bool)] = &[
                (0, "m0_east_depot_135_neutral", 197, 137, 1.35, false),
                (0, "m0_east_depot_190_blue",    197, 137, 1.90, true),
                (0, "m0_west_depot_145",          71, 118, 1.45, false),
                (0, "m0_substation_145",         185,  69, 1.45, false),
                (1, "m1_west_depot_145",          20, 134, 1.45, false),
                (1, "m1_south_depot_145",        106, 206, 1.45, false),
                (2, "m2_west_depot_145",          42, 138, 1.45, false),
            ];
            let mut cur_map = -1;
            let mut sess = GameSession::new_on_map(0xA0D1_0000, 0, 0);
            for &(mid, name, tx, ty, z, blue_zones) in shots {
                if cur_map != mid {
                    sess = GameSession::new_on_map(0xA0D1_0000 + mid as u32, 0, mid);
                    sess.sim.enable_red_ai = false;
                    sess.state.phase = PHASE_BATTLE;
                    for i in 0..MAX_UNITS { sess.state.u_active[i] = 0; }
                    sess.state.unit_alive = 0;
                    r.clear_cosmetics();
                    cur_map = mid;
                }
                for zi in 0..NUM_SECTORS {
                    sess.state.sec_owner[zi] = if blue_zones { 0 } else { -1 };
                }
                r.set_zoom_instant(z);
                r.center_camera_on_world(tx * TILE_PX + 8, ty * TILE_PX + 8);
                r.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
                let p = format!("{out_dir}/{name}.png");
                write_rgb_png(Path::new(&p), r.fb_w, r.fb_h, &r.fb).expect("write qa png");
            }
            println!("Wrote 7 zoomed depth-QA closeups to {out_dir}");
        }
    }

    #[test]
    fn zones_non_overlapping_and_wreck_corpse_variety() {
        use crate::engine::maps::point_in_poly_world;

        // 1. Assert ZERO overlapping capture zone polygons on ALL 3 maps (including Black Forest)!
        for spec in &MAPS {
            for i in 0..spec.sectors.len() {
                for j in (i + 1)..spec.sectors.len() {
                    let mut ov = 0usize;
                    for ty in 0..MAP_H as i32 {
                        let wy = (ty * TILE_PX + 8) as f32;
                        for tx in 0..MAP_W as i32 {
                            let wx = (tx * TILE_PX + 8) as f32;
                            if point_in_poly_world(wx, wy, spec.sectors[i].poly)
                                && point_in_poly_world(wx, wy, spec.sectors[j].poly)
                            {
                                ov += 1;
                            }
                        }
                    }
                    assert_eq!(
                        ov, 0,
                        "Map {} capture zones '{}' and '{}' overlap on {ov} tiles!",
                        spec.name, spec.sectors[i].name, spec.sectors[j].name
                    );
                }
            }
        }

        // 2. Verify toppled walker wrecks are genuinely collapsed/low (NEVER standing upright!)
        //    and all 3 walker families x 3 collapse poses + 6 droid roles x 3 death poses are distinct!
        let mut r = PixelRenderer::with_size(1920, 1080);
        r.show_launch_menu = false;
        r.fog_of_war = false;
        r.rain_fx = false;

        let opaque_bbox_h = |sp: &crate::render::sprites::Sprite| -> usize {
            let mut y_min = sp.h;
            let mut y_max = 0usize;
            for y in 0..sp.h {
                let row = &sp.pixels[y * sp.w..(y + 1) * sp.w];
                if row.iter().any(|&p| (p & OPAQUE_FLAG) == OPAQUE_FLAG) {
                    y_min = y_min.min(y);
                    y_max = y_max.max(y);
                }
            }
            if y_max >= y_min { y_max - y_min + 1 } else { 0 }
        };

        // Check all 3 walker families (Strider=7, Quad=51, Spider=63) across all 3 collapse poses
        for &w_ut in &[UTYPE_WALKER, 51u8, 63u8] {
            let mut prev_hashes: Vec<u64> = Vec::new();
            for pose in 0..3u8 {
                let sp = r.atlas.get_mech_wreck(0, w_ut, 32, pose).expect("toppled mech wreck");
                let h = opaque_bbox_h(sp);
                assert!(h > 18 && h < sp.h * 82 / 100, "Toppled walker ut={w_ut} pose={pose} height={h} out of collapsed range!");
                let hash: u64 = sp.pixels.iter().enumerate().fold(0u64, |acc, (k, &p)| {
                    acc.wrapping_add((p as u64).wrapping_mul((k as u64) * 31 + 7))
                });
                assert!(!prev_hashes.contains(&hash), "Walker ut={w_ut} pose={pose} cloned previous pose!");
                prev_hashes.push(hash);
            }
        }

        // Check all 6 infantry droid roles x 3 poses are rich & distinct
        let inf_samples: [u8; 6] = [13, UTYPE_BREACHER, 14, UTYPE_JETPACK, UTYPE_PHASE, 40]; // Rifle, Shield, ATGM, Jetpack, Phase, Exosuit
        for &i_ut in &inf_samples {
            let mut hashes = Vec::new();
            for pose in 0..3u8 {
                let sp = r.atlas.get_droid_corpse(0, i_ut, 32, pose);
                let cnt = sp.pixels.iter().filter(|&&p| (p & OPAQUE_FLAG) == OPAQUE_FLAG).count();
                assert!(cnt > 80, "Droid corpse ut={i_ut} pose={pose} too sparse ({cnt}px)");
                let hash: u64 = sp.pixels.iter().enumerate().fold(0u64, |acc, (k, &p)| {
                    acc.wrapping_add((p as u64).wrapping_mul((k as u64) * 17 + 3))
                });
                assert!(!hashes.contains(&hash), "Droid corpse ut={i_ut} pose={pose} duplicated!");
                hashes.push(hash);
            }
        }

        // 3. Verify live casualty & death tracking spawns infantry droid corpses AND crashing air wrecks!
        let mut sess = GameSession::new_on_map(0xB1AC_F001, 0, 1); // Black Forest
        sess.sim.enable_red_ai = false;
        sess.state.phase = PHASE_BATTLE;
        for i in 0..MAX_UNITS { sess.state.u_active[i] = 0; }
        sess.state.unit_alive = 0;
        let disp = DisplaySettings { win_w: 1920, win_h: 1080, ..DisplaySettings::default() };
        let empty = BTreeSet::new();

        // Spawn an infantry squad & a recon drone on clear ground in center-west
        let inf_u = sess.state.spawn_unit(0, UTYPE_BREACHER, (118 * TILE_PX + 8) << FP_SHIFT, (120 * TILE_PX + 8) << FP_SHIFT, 0) as usize;
        let air_u = sess.state.spawn_unit(1, UTYPE_DRONE, (122 * TILE_PX + 8) << FP_SHIFT, (120 * TILE_PX + 8) << FP_SHIFT, 0) as usize;
        r.clear_cosmetics();
        r.set_zoom_instant(1.5);
        r.center_camera_on_world(118 * TILE_PX, 120 * TILE_PX);
        r.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
        assert_eq!(r.droid_corpses.len(), 0);
        assert_eq!(r.crashed_air.len(), 0);

        // Wound squad to half HP -> should drop partial droid corpses immediately!
        sess.state.tick += 1;
        sess.state.u_hp[inf_u] = (sess.state.u_max_hp[inf_u] / 2).max(1);
        r.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
        let partial_cnt = r.droid_corpses.len();
        assert!(partial_cnt >= 1, "Wounding infantry squad should drop fallen droid corpses!");

        // Kill both remaining squad members AND shoot down the drone!
        sess.state.tick += 1;
        sess.state.u_active[inf_u] = 0;
        sess.state.u_hp[inf_u] = 0;
        sess.state.u_active[air_u] = 0;
        sess.state.u_hp[air_u] = 0;
        r.render(&sess, &empty, false, 1.0, AudioHudState::default(), &disp);
        assert!(r.droid_corpses.len() > partial_cnt, "Wiping squad must drop remaining droid corpses!");
        assert_eq!(r.crashed_air.len(), 1, "Shooting down drone must spawn a crashing airframe wreck!");
        for _ in 0..12 { r.step_fx(); }
        assert!(r.crashed_air[0].fall_t >= 1.0, "Shot-down drone must impact ground cleanly!");

        // Optional visual QA dump when NEON_DUMP_WRECK_QA=<dir> is set!
        if let Ok(out_dir) = std::env::var("NEON_DUMP_WRECK_QA") {
            std::fs::create_dir_all(&out_dir).expect("mkdir wreck qa");
            // Shot 1: Black Forest full overview showing cleanly separated capture zones!
            let mut bf = GameSession::new_on_map(0xB1AC_0001, 0, 1);
            bf.sim.enable_red_ai = false;
            bf.state.phase = PHASE_BATTLE;
            for i in 0..MAX_UNITS { bf.state.u_active[i] = 0; }
            bf.state.unit_alive = 0;
            for zi in 0..NUM_SECTORS { bf.state.sec_owner[zi] = if zi % 2 == 0 { 0 } else { 1 }; }
            r.clear_cosmetics();
            r.set_zoom_instant(r.fit_overview_zoom());
            r.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
            r.render(&bf, &empty, false, 1.0, AudioHudState::default(), &disp);
            write_rgb_png(Path::new(&format!("{out_dir}/black_forest_zones.png")), r.fb_w, r.fb_h, &r.fb).unwrap();

            // Shot 2: Clean flat runway tarmac showcase on Map 2 showing ALL 4 destroyed categories side-by-side!
            let mut sh = GameSession::new_on_map(0xCAFE_0002, 0, 2);
            sh.sim.enable_red_ai = false;
            sh.state.phase = PHASE_BATTLE;
            for i in 0..MAX_UNITS { sh.state.u_active[i] = 0; }
            sh.state.unit_alive = 0;
            // Clear a flat open tarmac showcase pad around (112..140, 112..136)
            for ty in 110..140 {
                for tx in 108..146 {
                    sh.state.tile_type[ty * MAP_W + tx] = TERRAIN_TARMAC;
                    sh.state.tile_elev[ty * MAP_W + tx] = 1;
                    sh.state.tile_bldg[ty * MAP_W + tx] = BLDG_NONE;
                }
            }
            for b in 0..sh.state.bldg_count as usize {
                let bx = sh.state.b_x[b] as i32;
                let by = sh.state.b_y[b] as i32;
                if (104..=148).contains(&bx) && (106..=144).contains(&by) {
                    sh.state.b_active[b] = 0;
                }
            }
            sh.state.terrain_ver += 1;
            r.clear_cosmetics();

            // Row 1 (Walkers): 1 live standing Strider + 3 Strider collapse poses, 3 Quad poses, 3 Spider poses!
            let _live_str = sh.state.spawn_unit(0, UTYPE_WALKER, (112 * 16 + 8) << FP_SHIFT, (115 * 16 + 8) << FP_SHIFT, 0);
            let walker_wrecks: [(u8, u8, i32, i32, i16); 9] = [
                (UTYPE_WALKER, 0, 116, 115, 24),
                (UTYPE_WALKER, 1, 120, 115, 25),
                (UTYPE_WALKER, 0, 124, 115, 26),
                (51, 0, 128, 115, 24), // Ferrum Goliath Quad (3 collapse poses!)
                (51, 1, 132, 115, 25),
                (51, 0, 136, 115, 26),
                (63, 1, 116, 119, 24), // Chimera Spider (3 collapse poses!)
                (63, 0, 120, 119, 25),
                (63, 1, 124, 119, 26),
            ];
            for (wi, &(ut, tm, tx, ty, hdg)) in walker_wrecks.iter().enumerate() {
                sh.sim.spawn_vehicle_wreck(&mut sh.state, ut, tm, (tx * 16 + 8) << FP_SHIFT, (ty * 16 + 8) << FP_SHIFT, hdg, (hdg + 48) & 255);
                sh.state.w_burn_ttl[wi] = 0; // Turn off flames on showcase wrecks so silhouettes are 100% clear!
                sh.state.w_smoke_ttl[wi] = 0;
            }
            // Keep one burning walker wreck so we also verify flame height!
            sh.sim.spawn_vehicle_wreck(&mut sh.state, UTYPE_WALKER, 1, (128 * 16 + 8) << FP_SHIFT, (119 * 16 + 8) << FP_SHIFT, 40, 96);

            // Row 2 (Bespoke Tanks / Vehicles — blown-off turret, skewed turret, cratered hulk across 6 unique chassis!)
            let tank_wrecks: [(u8, u8, i32, i32, i16); 9] = [
                (101, 0, 112, 123, 24), // Centurion MBT (var 0 blown-off turret!)
                (101, 0, 116, 123, 25), // Centurion MBT (var 1 skewed turret!)
                (101, 0, 120, 123, 26), // Centurion MBT (var 2 cratered hulk!)
                (50,  1, 124, 123, 24), // Moloch-80U MBT
                (81,  1, 128, 123, 25), // Scorpion Hover-Tank
                (56,  0, 132, 123, 26), // Brimstone MLRS
                (98,  0, 136, 123, 24), // Striker IFV
                (128, 1, 132, 119, 25), // Carapace APC
                (UTYPE_SUPPLY, 0, 136, 119, 26), // Supply Truck
            ];
            for &(ut, tm, tx, ty, hdg) in &tank_wrecks {
                let k = sh.state.wreck_alive as usize;
                sh.sim.spawn_vehicle_wreck(&mut sh.state, ut, tm, (tx * 16 + 8) << FP_SHIFT, (ty * 16 + 8) << FP_SHIFT, hdg, (hdg + 64) & 255);
                if k < MAX_WRECKS {
                    sh.state.w_burn_ttl[k] = 0;
                    sh.state.w_smoke_ttl[k] = 0;
                }
            }

            // Row 3 (Crashed Drones & VTOLs — 3 distinct crash poses across Recon, Gunship, SEAD, Shark!)
            let air_wrecks: [(u8, u8, i32, i32, i16, u8); 6] = [
                (UTYPE_DRONE, 0, 114, 127, 24, 0),  // Recon Drone (nose-dived wing-snapped)
                (105, 0, 118, 127, 36, 1),          // Seraphim CAS Gunship (belly-crushed)
                (106, 1, 122, 127, 48, 2),          // Falcon SEAD (inverted)
                (119, 1, 126, 127, 28, 0),          // Scorpion-50 Coaxial Heli (wing-snapped)
                (130, 0, 130, 127, 40, 1),          // Echo Sonar-Drone (belly-crushed)
                (135, 1, 134, 127, 52, 2),          // Raven Stealth SEAD (inverted)
            ];
            for &(ut, tm, tx, ty, hdg, var) in &air_wrecks {
                r.crashed_air.push(CrashedAirWreck {
                    wx: (tx * 16 + 8) as f32,
                    wy: (ty * 16 + 8) as f32,
                    vx: 0.0, vy: 0.0,
                    heading: hdg, unit_type: ut, team: tm, variant: var,
                    fall_t: 1.0, burn_ttl: if var == 0 { 120 } else { 0 }, sunken: false,
                });
            }

            // Row 4 (Fallen Infantry Droid Corpses — all 6 unit roles x 3 death poses next to a live squad!)
            let _live_inf = sh.state.spawn_unit(0, UTYPE_BREACHER, (112 * 16 + 8) << FP_SHIFT, (131 * 16 + 8) << FP_SHIFT, 0);
            let corpse_roles: [u8; 6] = [13, UTYPE_BREACHER, 14, UTYPE_JETPACK, UTYPE_PHASE, 40]; // Rifle, Shield, ATGM, Jetpack, Phase/Sniper, Exosuit
            for (ri, &ut) in corpse_roles.iter().enumerate() {
                for pose in 0..3u8 {
                    let tx = 115 + (ri as i32) * 3 + (pose as i32);
                    let ty = 130 + (pose as i32);
                    r.droid_corpses.push(DroidCorpse {
                        wx: tx * 16 + 8,
                        wy: ty * 16 + 8,
                        heading: ((ri * 37 + pose as usize * 59) & 255) as i16,
                        unit_type: ut,
                        team: (ri as u8) & 1,
                        pose,
                        spark_ttl: if pose == 2 { 20 } else { 0 },
                    });
                }
            }

            r.set_zoom_instant(1.75);
            r.center_camera_on_world(124 * 16, 123 * 16);
            r.render(&sh, &empty, false, 1.0, AudioHudState::default(), &disp);
            write_rgb_png(Path::new(&format!("{out_dir}/wreck_variety_showcase.png")), r.fb_w, r.fb_h, &r.fb).unwrap();

            // Shot 3: Exact Black Forest Sawmill + Water Tower + Tenements spot from user's shadow screenshot!
            r.clear_cosmetics();
            r.set_zoom_instant(1.55);
            r.center_camera_on_world(50 * 16, 173 * 16);
            for zi in 0..NUM_SECTORS { bf.state.sec_owner[zi] = -1; }
            r.render(&bf, &empty, false, 1.0, AudioHudState::default(), &disp);
            write_rgb_png(Path::new(&format!("{out_dir}/shadow_watertower_sawmill.png")), r.fb_w, r.fb_h, &r.fb).unwrap();
            println!("Wrote Black Forest zones + wreck variety + shadow QA closeups to {out_dir}");
        }
    }
}
