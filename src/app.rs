// ============================================================================
// NEON ORDER (Rust) — Cross-Platform Interactive Application (Native + WASM)
// Shared by native Wayland/X11/macOS/Windows (`main.rs`) and browser WebAssembly (`wasm.rs`)
// ============================================================================

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Duration;

use softbuffer::{Context, Surface};
use web_time::Instant;
use winit::application::ApplicationHandler;
#[cfg(not(target_arch = "wasm32"))]
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
#[cfg(target_arch = "wasm32")]
use winit::platform::web::WindowAttributesExtWebSys;
#[cfg(not(target_arch = "wasm32"))]
use winit::window::Fullscreen;
use winit::window::{Window, WindowId};

use crate::audio::music::MusicTrack;
use crate::audio::synth::SfxId;
use crate::audio::voice::VoiceCue;
use crate::audio::SoundEngine;
use crate::engine::actions::{action_def, unit_supports_action, ActionId};
use crate::engine::deck::save_army;
use crate::engine::factions::NUM_UNIT_TYPES;
use crate::engine::maps::MAPS;
use crate::engine::math::{atan2_256, FP_SHIFT};
use crate::engine::replay::{GameSession, SessionMode};
use crate::engine::settings::{scan_saved_replays, UserSettings};
use crate::engine::sim::Simulation;
use crate::engine::types::*;
use crate::render::armory_ui::{apply_armory_extra_action, ArmoryExtraAction};
use crate::render::framebuffer::*;
use crate::render::menu_ui::{MenuAction, MenuScreen, OptionsTab, SkirmishStep, SliderKind};

#[cfg(not(target_arch = "wasm32"))]
const REPLAY_PATH: &str = "neon_order_replay.nor";

pub struct App {
    window: Option<Rc<Window>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    surf_w: u32,
    surf_h: u32,
    session: GameSession,
    renderer: PixelRenderer,
    display: DisplaySettings,
    audio: SoundEngine,
    selected: BTreeSet<usize>,
    control_groups: [Vec<usize>; 10],
    last_group_key: Option<(usize, Instant)>,
    active_formation: u8,
    keys: BTreeSet<KeyCode>,
    paused: bool,
    speed: f32,
    drag_start_fb: Option<(i32, i32)>,
    rmb_drag: Option<RmbFormationPreview>,
    mid_drag_last: Option<(i32, i32)>,
    scrub_dragging: bool,
    mini_dragging: bool,
    shift_down: bool,
    ctrl_down: bool,
    alt_down: bool,
    z_used_while_held: bool,
    last_frame: Instant,
    accum_sec: f64,
    last_click_time: Instant,
    last_click_unit: i32,
    known_blue_units: [bool; MAX_UNITS],
    ai_deploy_auto_launch_ticks: i32,
    last_ai_vs_ai: bool,
    voice_prev_phase: i32,
    voice_prev_winner: i32,
    voice_prev_sec_owner: [i32; NUM_SECTORS],
    voice_prev_cv_hp: i32,
    voice_prev_blue_losses: i32,
    #[cfg(target_arch = "wasm32")]
    web_canvas: Option<web_sys::HtmlCanvasElement>,
    #[cfg(target_arch = "wasm32")]
    web_canvas_ref: Option<web_sys::HtmlCanvasElement>,
    #[cfg(target_arch = "wasm32")]
    web_replay_slot: Option<Vec<u8>>,
    #[cfg(target_arch = "wasm32")]
    web_ready_notified: bool,
    #[cfg(target_arch = "wasm32")]
    web_fps_frames: u32,
    #[cfg(target_arch = "wasm32")]
    web_fps_last: Instant,
}

impl App {
    pub fn new() -> Self {
        let audio = SoundEngine::new(true);
        #[cfg(not(target_arch = "wasm32"))]
        println!("NEON ORDER Audio Engine: {}", audio.backend_label);
        let mut renderer = PixelRenderer::new();
        let mut display = DisplaySettings::default();
        // Hydrate Display, Audio & Renderer settings from persisted UserSettings!
        let us = renderer.user_settings.clone();
        display.preset = ALL_RES_PRESETS[(us.res_preset as usize).min(ALL_RES_PRESETS.len() - 1)];
        display.pixel_scale = ALL_PIXEL_SCALES[(us.pixel_scale as usize).min(ALL_PIXEL_SCALES.len() - 1)];
        display.fit_mode = if us.fit_mode == 1 { FitMode::Integer } else { FitMode::AspectFit };
        display.fullscreen = us.fullscreen;
        display.edge_pan = us.edge_pan;
        renderer.rain_fx = us.rain_fx;
        renderer.zone_fill_on = us.zone_fill;
        audio.set_master_volume(us.master_vol);
        audio.set_music_volume(us.music_vol);
        audio.set_sfx_volume(us.sfx_vol);
        audio.set_rain_volume(us.rain_vol);
        audio.set_music_enabled(us.music_enabled);
        audio.set_muted(us.master_muted);
        renderer.menu.replays = scan_saved_replays();

        let mut session = GameSession::new_on_map(0x51a7_c0de, 1, 0);
        session.init_custom_match_with_diff(
            0x51a7_c0de,
            1,
            0,
            renderer.armory.launch_deck_for(0),
            renderer.armory.launch_deck_for(1),
            renderer.selected_ai_diff,
        );
        Self {
            window: None,
            surface: None,
            surf_w: 0,
            surf_h: 0,
            session,
            renderer,
            display,
            audio,
            selected: BTreeSet::new(),
            control_groups: std::array::from_fn(|_| Vec::new()),
            last_group_key: None,
            active_formation: FORM_PRESERVE,
            keys: BTreeSet::new(),
            paused: true,
            speed: 1.0,
            drag_start_fb: None,
            rmb_drag: None,
            mid_drag_last: None,
            scrub_dragging: false,
            mini_dragging: false,
            shift_down: false,
            ctrl_down: false,
            alt_down: false,
            z_used_while_held: false,
            last_frame: Instant::now(),
            accum_sec: 0.0,
            last_click_time: Instant::now(),
            last_click_unit: -1,
            known_blue_units: [false; MAX_UNITS],
            ai_deploy_auto_launch_ticks: 0,
            last_ai_vs_ai: false,
            voice_prev_phase: PHASE_DEPLOY,
            voice_prev_winner: -1,
            voice_prev_sec_owner: [-1; NUM_SECTORS],
            voice_prev_cv_hp: 0,
            voice_prev_blue_losses: 0,
            #[cfg(target_arch = "wasm32")]
            web_canvas: None,
            #[cfg(target_arch = "wasm32")]
            web_canvas_ref: None,
            #[cfg(target_arch = "wasm32")]
            web_replay_slot: None,
            #[cfg(target_arch = "wasm32")]
            web_ready_notified: false,
            #[cfg(target_arch = "wasm32")]
            web_fps_frames: 0,
            #[cfg(target_arch = "wasm32")]
            web_fps_last: Instant::now(),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn new_for_web(canvas: web_sys::HtmlCanvasElement, init_w: usize, init_h: usize) -> Self {
        let mut app = Self::new();
        app.web_canvas_ref = Some(canvas.clone());
        app.web_canvas = Some(canvas);
        app.display.win_w = init_w.max(MIN_FB_W);
        app.display.win_h = init_h.max(MIN_FB_H);
        // Always default to exact 1:1 native pixel sharpness on web so 5x7 bitmap HUD typography
        // has uniform 1px stems with zero fractional nearest-neighbor distortion!
        app.display.pixel_scale = PixelScale::Full;
        let (fw, fh) = app.display.target_fb_size();
        app.renderer.resize_fb(fw, fh);
        app.sync_launch_preview(true);
        app
    }

    /// Compute exact crisp target window dimensions `(w, h)` and pointer coordinate divisor on web.
    /// - Integer DPR (`1.0`, `2.0`, `3.0`): renders at CSS size (`dpr x dpr` exact integer physical pixels).
    /// - Fractional DPR (`1.25`, `1.5`, `1.75`) within 1920x1120 physical: renders at exact 1:1 physical pixels!
    #[cfg(target_arch = "wasm32")]
    fn web_target_dims(&self) -> (usize, usize, f64) {
        let dpr = self.window.as_ref().map(|w| w.scale_factor()).unwrap_or(1.0).max(1.0);
        let (css_w, css_h) = if let Some(c) = &self.web_canvas_ref {
            // Measure parent stage container first so canvas backing dimensions can never skew layout!
            let (pw, ph) = c
                .parent_element()
                .map(|p| (p.client_width(), p.client_height()))
                .unwrap_or((0, 0));
            let cw = if pw > 0 { pw } else { c.client_width() };
            let ch = if ph > 0 { ph } else { c.client_height() };
            if cw > 0 && ch > 0 {
                (cw as usize, ch as usize)
            } else if let Some(win) = &self.window {
                let sz = win.inner_size();
                (((sz.width as f64) / dpr).round() as usize, ((sz.height as f64) / dpr).round() as usize)
            } else {
                (self.display.win_w, self.display.win_h)
            }
        } else if let Some(win) = &self.window {
            let sz = win.inner_size();
            (((sz.width as f64) / dpr).round() as usize, ((sz.height as f64) / dpr).round() as usize)
        } else {
            (self.display.win_w, self.display.win_h)
        };

        let is_fractional_dpr = (dpr - dpr.round()).abs() > 0.02;
        if is_fractional_dpr {
            let phys_w = ((css_w as f64) * dpr).round() as usize;
            let phys_h = ((css_h as f64) * dpr).round() as usize;
            if phys_w <= 1920 && phys_h <= 1120 && phys_w >= MIN_FB_W && phys_h >= MIN_FB_H {
                return (phys_w, phys_h, 1.0);
            }
        }
        (css_w, css_h, dpr)
    }

    #[inline]
    fn is_shift_held(&self) -> bool {
        self.shift_down || self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight)
    }

    #[inline]
    fn is_ctrl_held(&self) -> bool {
        self.ctrl_down || self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight)
    }

    #[inline]
    fn is_alt_held(&self) -> bool {
        self.alt_down || self.keys.contains(&KeyCode::AltLeft) || self.keys.contains(&KeyCode::AltRight)
    }

    #[inline]
    fn is_endgame_overlay_open(&self) -> bool {
        self.renderer.menu.screen == MenuScreen::EndGame
            || (self.session.state.winner != -1
                && self.session.mode == SessionMode::Live
                && !self.renderer.show_launch_menu)
    }

    fn persist_user_settings(&mut self) {
        let us = &mut self.renderer.user_settings;
        us.res_preset = ALL_RES_PRESETS.iter().position(|&p| p == self.display.preset).unwrap_or(0) as u8;
        us.pixel_scale = ALL_PIXEL_SCALES.iter().position(|&p| p == self.display.pixel_scale).unwrap_or(0) as u8;
        us.fit_mode = if self.display.fit_mode == FitMode::Integer { 1 } else { 0 };
        us.fullscreen = self.display.fullscreen;
        us.edge_pan = self.display.edge_pan;
        us.rain_fx = self.renderer.rain_fx;
        us.zone_fill = self.renderer.zone_fill_on;
        us.master_vol = self.audio.master_volume();
        us.music_vol = self.audio.music_volume();
        us.sfx_vol = self.audio.sfx_volume();
        us.rain_vol = self.audio.rain_volume();
        us.music_enabled = self.audio.is_music_on();
        us.master_muted = self.audio.is_muted();
        us.save();
    }

    fn apply_slider_at_x(&mut self, kind: SliderKind, sr: Rect, fx: i32) {
        let norm = ((fx - sr.x) as f32 / sr.w.max(1) as f32).clamp(0.0, 1.0);
        match kind {
            SliderKind::MasterVol => {
                self.renderer.user_settings.master_vol = norm;
                self.audio.set_master_volume(norm);
            }
            SliderKind::MusicVol => {
                self.renderer.user_settings.music_vol = norm;
                self.audio.set_music_volume(norm);
            }
            SliderKind::SfxVol => {
                self.renderer.user_settings.sfx_vol = norm;
                self.audio.set_sfx_volume(norm);
            }
            SliderKind::RainVol => {
                self.renderer.user_settings.rain_vol = norm;
                self.audio.set_rain_volume(norm);
            }
            SliderKind::CamPanSpeed => {
                self.renderer.user_settings.cam_pan_speed = 0.5 + norm * 1.5;
            }
            SliderKind::ZoomSpeed => {
                self.renderer.user_settings.zoom_speed = 0.5 + norm * 1.5;
            }
        }
        self.persist_user_settings();
    }

    fn save_replay_to_archive(&mut self) {
        let bin = self.session.export_binary_replay();
        self.audio.play_ui(SfxId::UiAlert);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dir = crate::engine::settings::replays_dir();
            let _ = std::fs::create_dir_all(&dir);
            let mcode = MAPS[(self.session.state.map_id as usize) % NUM_MAPS].code.replace(' ', "_").to_lowercase();
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let path = dir.join(format!("{mcode}_{stamp}.nor"));
            let _ = std::fs::write(&path, &bin);
            match std::fs::write(REPLAY_PATH, &bin) {
                Ok(_) => {
                    self.renderer.menu.replays = scan_saved_replays();
                    self.renderer.toast("REPLAY ARCHIVED", 140);
                }
                Err(e) => self.renderer.toast(format!("SAVE FAILED: {e}"), 180),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.web_replay_slot = Some(bin.clone());
            if let Some(ent) = crate::engine::settings::parse_replay_header(&bin, "LAST MATCH REPLAY".to_string(), None, true) {
                self.renderer.menu.replays = vec![ent];
            }
            self.renderer.toast("REPLAY SAVED", 140);
        }
    }

    fn dispatch_menu_action(&mut self, act: MenuAction, fx: i32, quit_req: &mut bool) {
        match act {
            MenuAction::None => {}
            MenuAction::GoScreen(sc) => {
                if sc == MenuScreen::Replays {
                    self.renderer.menu.replays = scan_saved_replays();
                }
                self.renderer.menu.open_screen(sc);
                self.renderer.show_launch_menu = self.renderer.menu.is_full_menu();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::GoBack => {
                let target = self.renderer.menu.return_screen;
                self.renderer.menu.screen = target;
                self.renderer.menu.active_slider = None;
                self.renderer.show_launch_menu = matches!(
                    target,
                    MenuScreen::Title | MenuScreen::SkirmishSetup | MenuScreen::RegimentPicker | MenuScreen::Replays
                );
                if target == MenuScreen::InGame {
                    self.paused = false;
                }
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::OpenSkirmish(ai_vs_ai) => {
                self.renderer.launch_ai_vs_ai = ai_vs_ai;
                self.renderer.menu.skirmish_step = SkirmishStep::Theater;
                self.renderer.menu.open_screen(MenuScreen::SkirmishSetup);
                self.renderer.show_launch_menu = true;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::OpenArmory(team) => {
                self.renderer.armory.open_for_launch_team(team);
                self.renderer.armory.editing_army_name = false;
                self.renderer.armory.editing_platoon = None;
                self.renderer.armory.show_code_modal = false;
                self.renderer.show_armory = true;
                self.renderer.show_launch_menu = false;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::OpenRegimentPicker(team) => {
                let (fac, rel_idx) = if team == 0 {
                    (self.renderer.armory.blue_faction, self.renderer.armory.blue_army_idx)
                } else {
                    (self.renderer.armory.red_faction, self.renderer.armory.red_army_idx)
                };
                self.renderer.menu.open_regiment_picker(team, fac, rel_idx);
                self.renderer.show_armory = false;
                self.renderer.show_launch_menu = true;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::QuitApp => {
                *quit_req = true;
            }
            MenuAction::SetSkirmishStep(st) => {
                self.renderer.menu.skirmish_step = st;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::SelectTheater(mid) => {
                self.select_preview_map(mid);
            }
            MenuAction::SetTeamFaction(team, fid) => {
                self.renderer.armory.set_launch_faction(team, fid);
                self.sync_launch_preview(false);
                self.audio.play_ui(SfxId::UiSelect);
                if team == 0 {
                    self.audio.play_voice(fid, VoiceCue::Select);
                }
            }
            MenuAction::CycleTeamArmy(team, delta) => {
                self.renderer.armory.cycle_launch_army(team, delta as isize);
                self.sync_launch_preview(false);
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::SetAiDiff(d) => {
                self.renderer.selected_ai_diff = d;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::SetMatchAiVsAi(ai) => {
                self.renderer.launch_ai_vs_ai = ai;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::LaunchSkirmish => {
                let ai_vs_ai = self.renderer.launch_ai_vs_ai;
                self.start_skirmish(ai_vs_ai);
            }
            MenuAction::RegFilterFaction(f) => {
                self.renderer.menu.reg_filter_faction = f;
                self.renderer.menu.reg_scroll = 0;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::RegFilterSource(s) => {
                self.renderer.menu.reg_filter_source = s;
                self.renderer.menu.reg_scroll = 0;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::RegSelectEntry(fid, rel_idx) => {
                self.renderer.menu.reg_selected_fac = fid;
                self.renderer.menu.reg_selected_idx = rel_idx;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::RegScroll(d) => {
                let cur = self.renderer.menu.reg_scroll as i32 + d;
                self.renderer.menu.reg_scroll = cur.max(0) as usize;
            }
            MenuAction::RegConfirm => {
                let team = self.renderer.menu.reg_team;
                let fid = self.renderer.menu.reg_selected_fac;
                let ridx = self.renderer.menu.reg_selected_idx;
                if team == 0 {
                    self.renderer.armory.blue_faction = fid;
                    self.renderer.armory.blue_army_idx = ridx;
                } else {
                    self.renderer.armory.red_faction = fid;
                    self.renderer.armory.red_army_idx = ridx;
                }
                self.renderer.armory.clamp_launch_indices();
                self.sync_launch_preview(false);
                self.renderer.menu.screen = MenuScreen::SkirmishSetup;
                self.renderer.menu.skirmish_step = SkirmishStep::Battlegroups;
                self.renderer.show_launch_menu = true;
                self.audio.play_ui(SfxId::UiSpawn);
            }
            MenuAction::RegEditInArmory => {
                let fid = self.renderer.menu.reg_selected_fac;
                let ridx = self.renderer.menu.reg_selected_idx;
                let list = self.renderer.armory.armies_for_faction(fid);
                if let Some(&gidx) = list.get(ridx) {
                    self.renderer.armory.active_army_idx = gidx;
                    self.renderer.armory.active_deck = self.renderer.armory.saved_armies[gidx].clone();
                    self.renderer.armory.selected_card_idx = if self.renderer.armory.active_deck.cards.is_empty() { None } else { Some(0) };
                }
                self.renderer.show_armory = true;
                self.renderer.show_launch_menu = false;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::RegNewCustom => {
                let fid = if self.renderer.menu.reg_filter_faction >= 0 {
                    self.renderer.menu.reg_filter_faction as u8
                } else {
                    self.renderer.menu.reg_selected_fac
                };
                self.renderer.armory.select_faction(fid);
                self.renderer.apply_armory_action(ArmoryAction::NewArmy);
                self.renderer.show_armory = true;
                self.renderer.show_launch_menu = false;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::ResumeGame => {
                self.renderer.menu.screen = MenuScreen::InGame;
                self.renderer.show_launch_menu = false;
                self.paused = false;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::RestartMatch => {
                self.rematch_current();
            }
            MenuAction::SaveReplay => {
                self.save_replay_to_archive();
            }
            MenuAction::QuitToTitle => {
                self.renderer.menu.screen = MenuScreen::Title;
                self.renderer.show_launch_menu = true;
                self.renderer.show_armory = false;
                self.paused = true;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::WatchReplay => {
                self.renderer.menu.screen = MenuScreen::InGame;
                self.renderer.show_launch_menu = false;
                self.start_watch_replay();
            }
            MenuAction::Rematch => {
                self.rematch_current();
            }
            MenuAction::SetOptionsTab(t) => {
                self.renderer.menu.options_tab = t;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::CycleResPreset => {
                let cur = ALL_RES_PRESETS.iter().position(|&p| p == self.display.preset).unwrap_or(0);
                self.display.preset = ALL_RES_PRESETS[(cur + 1) % ALL_RES_PRESETS.len()];
                self.apply_display_settings();
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::CyclePixelScale => {
                let cur = ALL_PIXEL_SCALES.iter().position(|&p| p == self.display.pixel_scale).unwrap_or(0);
                self.display.pixel_scale = ALL_PIXEL_SCALES[(cur + 1) % ALL_PIXEL_SCALES.len()];
                self.display.preset = ResolutionPreset::AutoWindow;
                self.apply_display_settings();
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::CycleFitMode => {
                self.display.fit_mode = if self.display.fit_mode == FitMode::AspectFit { FitMode::Integer } else { FitMode::AspectFit };
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::ToggleFullscreen => {
                self.toggle_fullscreen_mode();
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::ToggleRainFx => {
                self.renderer.rain_fx = !self.renderer.rain_fx;
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::ToggleZoneFill => {
                self.renderer.zone_fill_on = !self.renderer.zone_fill_on;
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::ToggleMusic => {
                self.audio.toggle_music();
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::ToggleMute => {
                self.audio.toggle_mute();
                self.persist_user_settings();
            }
            MenuAction::ToggleEdgePan => {
                self.display.edge_pan = !self.display.edge_pan;
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::ToggleCompactHud => {
                self.renderer.user_settings.compact_hud = !self.renderer.user_settings.compact_hud;
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::ToggleDeployGuides => {
                self.renderer.user_settings.show_deploy_guides = !self.renderer.user_settings.show_deploy_guides;
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::DragSlider(kind, sr) => {
                self.renderer.menu.active_slider = Some((kind, sr));
                self.apply_slider_at_x(kind, sr, fx);
            }
            MenuAction::RestoreDefaults => {
                let def = UserSettings::default();
                self.renderer.user_settings = def.clone();
                self.display.preset = ResolutionPreset::AutoWindow;
                self.display.pixel_scale = PixelScale::Full;
                self.display.fit_mode = FitMode::AspectFit;
                self.display.edge_pan = def.edge_pan;
                self.renderer.rain_fx = def.rain_fx;
                self.renderer.zone_fill_on = def.zone_fill;
                self.audio.set_master_volume(def.master_vol);
                self.audio.set_music_volume(def.music_vol);
                self.audio.set_sfx_volume(def.sfx_vol);
                self.audio.set_rain_volume(def.rain_vol);
                self.audio.set_music_enabled(def.music_enabled);
                self.audio.set_muted(def.master_muted);
                self.apply_display_settings();
                self.persist_user_settings();
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::SetGuideChapter(ch) => {
                self.renderer.menu.guide_chapter = ch;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::SelectReplayIdx(i) => {
                self.renderer.menu.selected_replay = i;
                self.audio.play_ui(SfxId::UiSelect);
            }
            MenuAction::PlaySelectedReplay => {
                let Some(entry) = self.renderer.menu.replays.get(self.renderer.menu.selected_replay).cloned() else { return };
                #[cfg(not(target_arch = "wasm32"))]
                let bytes = entry.path.as_ref().and_then(|p| std::fs::read(p).ok());
                #[cfg(target_arch = "wasm32")]
                let bytes = if entry.is_memory_slot { self.web_replay_slot.clone() } else { None };
                if let Some(data) = bytes {
                    if let Ok((et, _, _, _)) = self.session.load_binary_replay(&data) {
                        self.renderer.clear_cosmetics();
                        self.renderer.menu.screen = MenuScreen::InGame;
                        self.renderer.show_launch_menu = false;
                        self.renderer.fog_of_war = false;
                        self.paused = false;
                        self.audio.play_ui(SfxId::UiAlert);
                        let s = (et / (TICK_RATE as i32)).max(0);
                        self.renderer.toast(format!("REPLAY LOADED ({:02}:{:02})", s / 60, s % 60), 160);
                    }
                }
            }
            MenuAction::RefreshReplays => {
                self.renderer.menu.replays = scan_saved_replays();
                self.audio.play_ui(SfxId::UiSelect);
            }
        }
    }

    fn start_watch_replay(&mut self) {
        self.session.mode = SessionMode::Replay;
        self.session.seek_to_tick(0);
        self.renderer.clear_cosmetics();
        self.renderer.ability_mode = AbilityMode::None;
        self.rmb_drag = None;
        self.drag_start_fb = None;
        self.renderer.drag_box_fb = None;
        self.paused = false;
        self.audio.play_ui(SfxId::UiAlert);
        let max_s = (self.session.max_recorded_tick / (TICK_RATE as i32)).max(0);
        self.renderer.toast(format!("WATCHING BATTLE REPLAY ({:02}:{:02})", max_s / 60, max_s % 60), 160);
    }

    fn rematch_current(&mut self) {
        self.renderer.selected_map_id = self.session.state.map_id;
        self.renderer.launch_ai_vs_ai = self.last_ai_vs_ai;
        self.start_skirmish(self.last_ai_vs_ai);
    }

    fn sync_renderer_groups(&mut self) {
        let s = &*self.session.state;
        for slot in 0..10 {
            self.control_groups[slot].retain(|&u| u < MAX_UNITS && s.u_active[u] != 0 && s.u_team[u] == 0);
            self.renderer.control_groups[slot].clear();
            self.renderer.control_groups[slot].extend_from_slice(&self.control_groups[slot]);
        }
        self.renderer.active_formation = self.active_formation;
        self.renderer.rmb_drag_preview = self.rmb_drag;
    }

    fn assign_control_group(&mut self, slot: usize, additive: bool) {
        let s = &*self.session.state;
        let sel_units: Vec<usize> = self.selected.iter()
            .copied()
            .filter(|&u| u < MAX_UNITS && s.u_active[u] != 0 && s.u_team[u] == 0 && s.u_state[u] != STATE_EMBARKED)
            .collect();
        let key_num = if slot == 9 { 0 } else { slot + 1 };
        if additive {
            for u in sel_units {
                if !self.control_groups[slot].contains(&u) {
                    self.control_groups[slot].push(u);
                }
            }
            self.sync_renderer_groups();
            self.audio.play_ui(SfxId::UiSelect);
            self.renderer.toast(format!("SQUAD GROUP {} UPDATED ({} UNITS)", key_num, self.control_groups[slot].len()), 100);
        } else {
            self.control_groups[slot] = sel_units;
            self.sync_renderer_groups();
            self.audio.play_ui(SfxId::UiSelect);
            let cnt = self.control_groups[slot].len();
            if cnt == 0 {
                self.renderer.toast(format!("SQUAD GROUP {} CLEARED", key_num), 90);
            } else {
                self.renderer.toast(format!("SQUAD GROUP {} ASSIGNED ({} UNITS)", key_num, cnt), 110);
            }
        }
    }

    fn sync_platoon_control_groups(&mut self, initial_reset: bool) {
        let s = &*self.session.state;
        if initial_reset {
            self.known_blue_units.fill(false);
            for g in &mut self.control_groups {
                g.clear();
            }
        }
        for i in 0..MAX_UNITS {
            let active_blue = s.u_active[i] != 0 && s.u_team[i] == 0;
            if !active_blue {
                self.known_blue_units[i] = false;
                continue;
            }
            if !self.known_blue_units[i] {
                self.known_blue_units[i] = true;
                let plt = s.u_platoon[i];
                if (plt as usize) < MAX_PLATOONS {
                    let g = &mut self.control_groups[plt as usize];
                    if !g.contains(&i) {
                        g.push(i);
                    }
                }
            }
        }
        self.sync_renderer_groups();
    }

    fn select_control_group(&mut self, slot: usize) {
        self.sync_renderer_groups();
        let s = &*self.session.state;
        self.renderer.active_wave_platoon = (slot as u8).min((MAX_PLATOONS - 1) as u8);
        let plt_form = s.platoon_form[0][slot.min(MAX_PLATOONS - 1)];
        let living: Vec<usize> = self.control_groups[slot].iter()
            .copied()
            .filter(|&u| u < MAX_UNITS && s.u_active[u] != 0 && s.u_team[u] == 0 && s.u_state[u] != STATE_EMBARKED)
            .collect();
        let key_num = if slot == 9 { 0 } else { slot + 1 };
        if living.is_empty() {
            let has_cards = (0..(s.deck_card_cnt[0].max(0) as usize).min(MAX_DECK_CARDS))
                .any(|c| s.deck_platoon[0][c] == slot as u8 && s.deck_rem[0][c] > 0);
            if has_cards {
                self.renderer.toast(format!("PLATOON [{}] READY IN RESERVE - CLICK +WAVE[{}] TO DEPLOY!", key_num, key_num), 110);
            } else {
                self.renderer.toast(format!("GROUP {} EMPTY - SELECT UNITS & PRESS CTRL+{}", key_num, key_num), 90);
            }
            return;
        }
        self.selected.clear();
        for &u in &living {
            self.selected.insert(u);
        }
        self.active_formation = plt_form;
        self.renderer.active_formation = plt_form;
        self.audio.play_ui(SfxId::UiSelect);
        let fac = self.player_voice_faction();
        self.audio.play_voice(fac, VoiceCue::Select);

        let now = Instant::now();
        if matches!(self.last_group_key, Some((prev_slot, t)) if prev_slot == slot && now.duration_since(t) < Duration::from_millis(350)) {
            let mut sx = 0i64;
            let mut sy = 0i64;
            for &u in &living {
                sx += (s.u_x[u] >> FP_SHIFT) as i64;
                sy += (s.u_y[u] >> FP_SHIFT) as i64;
            }
            let n = living.len() as i64;
            self.renderer.glide_camera_to_world((sx / n) as i32, (sy / n) as i32);
            self.last_group_key = None;
            self.renderer.toast(format!("CENTERED PLATOON [{}] ({} UNITS | {})", key_num, living.len(), formation_label(plt_form)), 70);
        } else {
            self.last_group_key = Some((slot, now));
            self.renderer.toast(format!("PLATOON [{}] SELECTED ({} UNITS | {})", key_num, living.len(), formation_label(plt_form)), 65);
        }
    }

    fn prime_spawn_unit(&mut self, ut: u8) {
        if self.session.mode != SessionMode::Live || self.session.state.winner != -1 || (ut as usize) >= UNIT_DEFS.len() {
            return;
        }
        let def = &UNIT_DEFS[ut as usize];
        self.audio.play_ui(SfxId::UiSelect);
        self.renderer.ability_mode = AbilityMode::Spawn(ut);
        let tier_txt = match def.deploy_tier {
            DEPLOY_RECON => " [RECON FWD]",
            DEPLOY_INFILTRATE => " [INFILTRATOR]",
            _ => "",
        };
        self.renderer.toast(format!("DEPLOY {} ({} REQ){} - CLICK MAP", def.name, def.cost, tier_txt), 140);
    }

    fn prime_spawn_card(&mut self, card_slot: u8) {
        if self.session.mode != SessionMode::Live || self.session.state.winner != -1 {
            return;
        }
        let s = &*self.session.state;
        let si = card_slot as usize;
        if si >= (s.deck_card_cnt[0].max(0) as usize).min(MAX_DECK_CARDS) {
            return;
        }
        let ut = s.deck_unit[0][si];
        if (ut as usize) >= NUM_UNIT_TYPES {
            return;
        }
        let trn = s.deck_trn[0][si];
        let rem = s.deck_rem[0][si];
        let def = &UNIT_DEFS[ut as usize];
        let mut total_cost = def.cost;
        if trn != NO_TRANSPORT && (trn as usize) < NUM_UNIT_TYPES {
            total_cost += UNIT_DEFS[trn as usize].cost;
        }
        if rem == 0 {
            self.audio.play_ui(SfxId::UiAlert);
            self.renderer.toast(format!("{} CARD DEPLETED (0 LEFT)", def.name), 100);
            return;
        }
        if s.req[0] < total_cost {
            self.audio.play_ui(SfxId::UiAlert);
            self.renderer.toast(format!("NEED {} REQ FOR {} (HAVE {})", total_cost, def.name, s.req[0]), 110);
            return;
        }
        self.audio.play_ui(SfxId::UiSelect);
        self.renderer.ability_mode = AbilityMode::SpawnCard(card_slot);
        let tier_txt = match def.deploy_tier {
            DEPLOY_RECON => " [RECON FWD]",
            DEPLOY_INFILTRATE => " [INFILTRATOR]",
            _ => "",
        };
        self.renderer.toast(
            format!("CALL-IN {} ({} REQ, {} LEFT){} - CLICK MAP", def.name, total_cost, rem, tier_txt),
            140,
        );
    }

    /// Unified First-Class Action Trigger (handles both hotkey presses and HUD Action Pill clicks!).
    fn trigger_action(&mut self, id: ActionId) -> bool {
        if id == ActionId::ReverseToggle {
            self.renderer.reverse_move_mode = !self.renderer.reverse_move_mode;
            self.audio.play_ui(SfxId::UiSelect);
            self.renderer.toast(
                if self.renderer.reverse_move_mode { "REVERSE MOVE: ON (RMB TO REVERSE)" } else { "REVERSE MOVE: OFF" },
                90,
            );
            return true;
        }
        if self.session.mode != SessionMode::Live || self.session.state.winner != -1 {
            return false;
        }
        let s = &*self.session.state;
        match id {
            ActionId::StealthToggle => {
                let ids: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if ids.is_empty() { return false; }
                let any_off = ids.iter().any(|&uid| s.u_stealth_mode[uid as usize] == 0);
                let n = ids.len();
                self.session.enqueue_command(Command::action(0, id, ids, 0, 0, -1, 0));
                self.audio.play_ui(SfxId::UiSelect);
                self.renderer.toast(
                    if any_off {
                        format!("STEALTH MODE ON ({} SQUAD(S)): HOLD FIRE & 0 INFLUENCE [H]", n)
                    } else {
                        format!("STEALTH MODE OFF ({} SQUAD(S)): WEAPONS FREE [H]", n)
                    },
                    115,
                );
                true
            }
            ActionId::RadarToggle => {
                let ids: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if ids.is_empty() { return false; }
                let n = ids.len();
                self.session.enqueue_command(Command::action(0, id, ids, 0, 0, -1, 0));
                self.audio.play_ui(SfxId::UiSelect);
                self.renderer.toast(format!("RADAR EMISSIONS TOGGLED ON {} AA UNIT(S) [R]", n), 110);
                true
            }
            ActionId::UnloadNow => {
                let mut cs: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if cs.is_empty() {
                    for i in 0..MAX_UNITS {
                        if s.u_active[i] != 0 && s.u_team[i] == 0 && unit_supports_action(s, i, id) {
                            cs.push(i as u16);
                            break;
                        }
                    }
                }
                if !cs.is_empty() {
                    let n = cs.len();
                    self.session.enqueue_command(Command::action(0, id, cs, 0, 0, -1, 0));
                    self.audio.play_ui(SfxId::UiOrder);
                    self.renderer.toast(format!("UNLOADING {} TRANSPORT(S)!", n), 90);
                    true
                } else {
                    self.renderer.toast("NO LOADED TRANSPORTS TO UNLOAD", 80);
                    false
                }
            }
            ActionId::Evacuate => {
                let garr: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if garr.is_empty() { return false; }
                self.session.enqueue_command(Command::action(0, id, garr, 0, 0, -1, 0));
                self.audio.play_ui(SfxId::UiOrder);
                true
            }
            ActionId::Stop => {
                if self.selected.is_empty() { return false; }
                let ids: Vec<u16> = self.selected.iter().map(|&u| u as u16).collect();
                self.session.enqueue_command(Command::action(0, id, ids, 0, 0, -1, 0));
                self.renderer.ability_mode = AbilityMode::None;
                self.audio.play_ui(SfxId::UiOrder);
                true
            }
            ActionId::Burrow => {
                // If any selected Mole Drill-APC is already underground, surface it immediately!
                let burrowed: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id) && s.u_sub_depth[u] > 0)
                    .map(|u| u as u16)
                    .collect();
                if !burrowed.is_empty() {
                    let x_fp = s.u_x[burrowed[0] as usize];
                    let y_fp = s.u_y[burrowed[0] as usize];
                    self.session.enqueue_command(Command::action(0, id, burrowed, x_fp, y_fp, -1, 0));
                    self.renderer.ability_mode = AbilityMode::None;
                    self.audio.play_ui(SfxId::UiOrder);
                    self.renderer.toast("MOLE DRILL-APC SURFACING!", 100);
                    return true;
                }
                self.arm_targeted_action(id)
            }
            ActionId::Smoke if self.is_shift_held() => {
                let smokers: Vec<(u16, i32, i32)> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| (u as u16, s.u_x[u], s.u_y[u]))
                    .collect();
                if !smokers.is_empty() {
                    for &(uid, x_fp, y_fp) in &smokers {
                        self.session.enqueue_command(Command::action(0, id, vec![uid], x_fp, y_fp, -1, 0));
                    }
                    self.renderer.ability_mode = AbilityMode::None;
                    self.audio.play_ui(SfxId::UiOrder);
                    self.renderer.toast(format!("DEPLOYING SELF-SMOKE ({} UNIT(S))!", smokers.len()), 95);
                    return true;
                }
                self.arm_targeted_action(id)
            }
            _ => self.arm_targeted_action(id),
        }
    }

    fn arm_targeted_action(&mut self, id: ActionId) -> bool {
        let ad = action_def(id);
        let require_capable = matches!(
            id,
            ActionId::Jetpack
                | ActionId::Phase
                | ActionId::Burrow
                | ActionId::Smoke
                | ActionId::FirePosHe
                | ActionId::FirePosSmoke
        );
        if require_capable || id == ActionId::UnloadAt {
            let s = &*self.session.state;
            let has_sel = self.selected.iter().any(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id));
            if !has_sel {
                let found = if id == ActionId::UnloadAt {
                    (0..MAX_UNITS).find(|&i| s.u_active[i] != 0 && s.u_team[i] == 0 && s.u_passenger_cnt[i] > 0)
                } else {
                    (0..MAX_UNITS).find(|&i| {
                        s.u_active[i] != 0
                            && s.u_team[i] == 0
                            && s.u_state[i] != STATE_EMBARKED
                            && unit_supports_action(s, i, id)
                    })
                };
                if let Some(u) = found {
                    self.selected.clear();
                    self.selected.insert(u);
                } else if require_capable {
                    self.audio.play_ui(SfxId::UiAlert);
                    self.renderer.toast(format!("NO {} UNIT AVAILABLE", ad.label), 95);
                    return false;
                }
            }
        }
        self.audio.play_ui(SfxId::UiSelect);
        self.renderer.ability_mode = AbilityMode::Action(id);
        self.renderer.toast(format!("{} - {}", ad.label, ad.cursor_label), 120);
        true
    }

    /// Unified LMB target execution for any armed `AbilityMode::Action(id)`!
    fn execute_targeted_action(&mut self, id: ActionId, fx: i32, fy: i32, wx: i32, wy: i32) {
        let x_fp = wx << FP_SHIFT;
        let y_fp = wy << FP_SHIFT;
        match id {
            ActionId::Jetpack | ActionId::Phase | ActionId::Burrow | ActionId::Smoke => {
                let s = &*self.session.state;
                let matching: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if !matching.is_empty() {
                    self.session.enqueue_command(Command::action(0, id, matching, x_fp, y_fp, -1, 0));
                    self.audio.play_ui(SfxId::UiOrder);
                    let fac = self.player_voice_faction();
                    let cue = if matches!(id, ActionId::Phase | ActionId::Jetpack) { VoiceCue::Attack } else { VoiceCue::Move };
                    self.audio.play_voice(fac, cue);
                }
            }
            ActionId::FirePosHe | ActionId::FirePosSmoke => {
                let s = &*self.session.state;
                let arty_ids: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, id))
                    .map(|u| u as u16)
                    .collect();
                if !arty_ids.is_empty() {
                    self.session.enqueue_command(Command::action(0, id, arty_ids, x_fp, y_fp, -1, 0));
                    self.audio.play_ui(SfxId::UiOrder);
                    let fac = self.player_voice_faction();
                    self.audio.play_voice(fac, if id == ActionId::FirePosSmoke { VoiceCue::Move } else { VoiceCue::Attack });
                    self.renderer.toast(
                        if id == ActionId::FirePosSmoke { "ARTY SMOKE BARRAGE FIRED!" } else { "ARTY FIRE POSITION ORDERED!" },
                        100,
                    );
                }
            }
            ActionId::AttackMove => {
                let ids: Vec<u16> = self.selected.iter().map(|&u| u as u16).collect();
                if !ids.is_empty() {
                    let flags = 1 | ((self.active_formation & 7) << 2);
                    self.session.enqueue_command(Command::move_formation(0, ids, x_fp, y_fp, -1, flags));
                    self.audio.play_ui(SfxId::UiOrder);
                    let fac = self.player_voice_faction();
                    self.audio.play_voice(fac, VoiceCue::Attack);
                }
            }
            ActionId::Board => {
                let c = self.pick_unit_at_fb(fx, fy, Some(0));
                if c >= 0 {
                    let ci = c as usize;
                    let td = &UNIT_DEFS[self.session.state.u_type[ci] as usize];
                    if td.transport_cap > 0 {
                        if self.session.state.u_passenger_cnt[ci] >= td.transport_cap {
                            self.renderer.toast(format!("{} IS FULL ({}/{})", td.code, td.transport_cap, td.transport_cap), 90);
                        } else {
                            let inf: Vec<u16> = self.selected.iter()
                                .copied()
                                .filter(|&u| u != ci && self.session.state.u_active[u] != 0 && UNIT_DEFS[self.session.state.u_type[u] as usize].move_class == MOVE_INFANTRY)
                                .map(|u| u as u16)
                                .collect();
                            if !inf.is_empty() {
                                self.session.enqueue_command(Command::action(0, id, inf, 0, 0, c as i16, 0));
                                self.audio.play_ui(SfxId::UiOrder);
                                self.renderer.toast(format!("BOARDING {} ({}/{})", td.code, self.session.state.u_passenger_cnt[ci], td.transport_cap), 90);
                            } else {
                                self.renderer.toast("SELECT INFANTRY FIRST TO BOARD TRANSPORT!", 90);
                            }
                        }
                    }
                }
            }
            ActionId::UnloadAt => {
                let s = &*self.session.state;
                let mut transports: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, ActionId::UnloadNow))
                    .map(|u| u as u16)
                    .collect();
                if transports.is_empty() {
                    transports = self.selected.iter()
                        .copied()
                        .filter(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, ActionId::UnloadAt))
                        .map(|u| u as u16)
                        .collect();
                }
                if transports.is_empty() {
                    for i in 0..MAX_UNITS {
                        if s.u_active[i] != 0 && s.u_team[i] == 0 && s.u_passenger_cnt[i] > 0 {
                            transports.push(i as u16);
                            break;
                        }
                    }
                }
                if !transports.is_empty() {
                    let bldg = s.building_at_world(wx, wy);
                    let target_bldg = if bldg >= 0 && s.b_team[bldg as usize] != 1 { bldg } else { -1 };
                    let is_dep = s.phase == PHASE_DEPLOY;
                    self.session.enqueue_command(Command::action(0, id, transports, x_fp, y_fp, target_bldg, 0));
                    self.audio.play_ui(SfxId::UiOrder);
                    if is_dep {
                        self.renderer.toast(if target_bldg >= 0 { "QUEUED OPENING DROP -> GARRISON!" } else { "QUEUED OPENING UNLOAD AT POSITION!" }, 110);
                    } else {
                        self.renderer.toast(if target_bldg >= 0 { "TRANSPORT: DRIVE & GARRISON BUILDING!" } else { "TRANSPORT: DRIVE & UNLOAD AT POSITION!" }, 110);
                    }
                } else {
                    self.renderer.toast("NO TRANSPORT SELECTED FOR UNLOAD-AT!", 90);
                }
            }
            _ => {}
        }
    }

    fn dispatch_armory_action(&mut self, action: ArmoryAction) {
        if action == ArmoryAction::None {
            return;
        }
        let msg = self.renderer.apply_armory_action(action);
        match action {
            ArmoryAction::PickerAddCard | ArmoryAction::LaunchWithDeck | ArmoryAction::LaunchWithRedDeck => {
                self.audio.play_ui(SfxId::UiSpawn);
            }
            ArmoryAction::DeleteArmy | ArmoryAction::RemoveDeckCard(_) => self.audio.play_ui(SfxId::UiAlert),
            _ => self.audio.play_ui(SfxId::UiSelect),
        }
        if matches!(action, ArmoryAction::LaunchWithDeck | ArmoryAction::LaunchWithRedDeck | ArmoryAction::BackToMenu) {
            self.sync_launch_preview(false);
            self.renderer.menu.screen = MenuScreen::SkirmishSetup;
            self.renderer.menu.skirmish_step = SkirmishStep::Battlegroups;
            self.renderer.show_launch_menu = true;
        }
        if !self.renderer.show_armory
            && let Some(m) = msg
        {
            self.renderer.toast(m, 140);
        }
    }

    fn cycle_formation(&mut self) {
        self.active_formation = next_formation(self.active_formation);
        self.renderer.active_formation = self.active_formation;
        self.audio.play_ui(SfxId::UiSelect);
        self.renderer.toast(format!("FORMATION: {} [T: KEEP/LINE/WEDGE/COL/SPREAD]", formation_label(self.active_formation)), 110);
    }

    fn execute_rmb_release(&mut self, prev: RmbFormationPreview, rel_fx: i32, rel_fy: i32) {
        if self.session.mode != SessionMode::Live || self.selected.is_empty() {
            return;
        }
        let ids: Vec<u16> = self.selected.iter()
            .copied()
            .filter(|&u| u < MAX_UNITS && self.session.state.u_active[u] != 0 && self.session.state.u_team[u] == 0 && self.session.state.u_state[u] != STATE_EMBARKED)
            .map(|u| u as u16)
            .collect();
        if ids.is_empty() {
            return;
        }

        let z_held = self.keys.contains(&KeyCode::KeyZ);
        if z_held {
            self.z_used_while_held = true;
        }
        let reverse = z_held || self.renderer.reverse_move_mode;
        let is_deploy = self.session.state.phase == PHASE_DEPLOY;
        let form_bits = (self.active_formation & 7) << 2;

        // 1. RMB Drag (>= 14 px): Explicit Oriented Formation Place (Deploy) or Formation Move (Battle / Shift-Queue)!
        if prev.dragged {
            let ax_fp = prev.anchor_wx << FP_SHIFT;
            let ay_fp = prev.anchor_wy << FP_SHIFT;
            if is_deploy && !prev.queue_order {
                let n = ids.len();
                self.session.enqueue_command(Command::deploy_place(0, ids, ax_fp, ay_fp, prev.facing256, self.active_formation));
                self.renderer.toast(format!("DEPLOYED {} FORMATION ({} UNITS)", formation_label(self.active_formation), n), 85);
            } else {
                let mut flags = form_bits;
                if !is_deploy && self.is_shift_held() { flags |= 1; }
                if reverse { flags |= 2; }
                self.session.enqueue_command(Command::move_formation(0, ids, ax_fp, ay_fp, prev.facing256, flags));
                if is_deploy {
                    self.renderer.toast(format!("QUEUED OPENING {} ORDER!", formation_label(self.active_formation)), 85);
                }
            }
            self.audio.play_ui(SfxId::UiOrder);
            let fac = self.player_voice_faction();
            self.audio.play_voice(fac, VoiceCue::Move);
            return;
        }

        // 2. Plain RMB Click (< 14 px): Context-smart Boarding / Attack / Garrison / Formation Move or Deploy Place!
        let (wx, wy) = (prev.anchor_wx, prev.anchor_wy);
        let friendly = self.pick_unit_at_fb(rel_fx, rel_fy, Some(0));
        if friendly >= 0 {
            let fi = friendly as usize;
            let td = &UNIT_DEFS[self.session.state.u_type[fi] as usize];
            if td.transport_cap > 0 && self.session.state.u_passenger_cnt[fi] < td.transport_cap {
                let inf: Vec<u16> = self.selected.iter()
                    .copied()
                    .filter(|&u| u != fi && self.session.state.u_active[u] != 0 && UNIT_DEFS[self.session.state.u_type[u] as usize].move_class == MOVE_INFANTRY)
                    .map(|u| u as u16)
                    .collect();
                if !inf.is_empty() {
                    self.session.enqueue_command(Command::load(0, inf, friendly as i16));
                    self.audio.play_ui(SfxId::UiOrder);
                    let fac = self.player_voice_faction();
                    self.audio.play_voice(fac, VoiceCue::Move);
                    self.renderer.toast(format!("BOARDING {} ({}/{})", td.code, self.session.state.u_passenger_cnt[fi], td.transport_cap), 90);
                    return;
                }
            }
        }

        let enemy = self.pick_unit_at_fb(rel_fx, rel_fy, Some(1));
        let bldg = self.session.state.building_at_world(wx, wy);
        let mut is_attack_order = false;
        if enemy >= 0 && self.session.state.u_garrison_bldg[enemy as usize] < 0 {
            self.session.enqueue_command(Command::attack_unit(0, ids, enemy as i16));
            is_attack_order = true;
        } else if bldg >= 0 {
            let hb = bldg as usize;
            let has_inf = self.selected.iter().any(|&u| UNIT_DEFS[self.session.state.u_type[u] as usize].can_garrison);
            let force_demolish = self.is_alt_held();
            if self.session.state.b_team[hb] == 1 || force_demolish || !has_inf {
                self.session.enqueue_command(Command::attack_building(0, ids, bldg));
                is_attack_order = true;
            } else {
                self.session.enqueue_command(Command::garrison(0, ids, bldg));
            }
        } else if enemy >= 0 {
            self.session.enqueue_command(Command::attack_unit(0, ids, enemy as i16));
            is_attack_order = true;
        } else if self.is_alt_held() && !is_deploy {
            let arty_ids: Vec<u16> = ids.iter()
                .copied()
                .filter(|&u| (UNIT_DEFS[self.session.state.u_type[u as usize] as usize].traits & TRAIT_INDIRECT_ARTY) != 0)
                .collect();
            if !arty_ids.is_empty() {
                let smoke = self.is_shift_held();
                self.session.enqueue_command(Command::fire_pos(0, arty_ids, wx << FP_SHIFT, wy << FP_SHIFT, smoke));
                self.renderer.toast(if smoke { "ARTY SMOKE BARRAGE ORDERED!" } else { "ARTY FIRE POSITION ORDERED!" }, 100);
                is_attack_order = !smoke;
            } else {
                let mut flags = form_bits;
                if self.is_shift_held() { flags |= 1; }
                if reverse { flags |= 2; }
                self.session.enqueue_command(Command::move_formation(0, ids, wx << FP_SHIFT, wy << FP_SHIFT, -1, flags));
            }
        } else if is_deploy {
            if self.is_shift_held() || prev.queue_order {
                let mut flags = form_bits;
                if reverse { flags |= 2; }
                self.session.enqueue_command(Command::move_formation(0, ids, wx << FP_SHIFT, wy << FP_SHIFT, -1, flags));
                self.renderer.toast("QUEUED OPENING MOVE ORDER!", 80);
            } else {
                self.session.enqueue_command(Command::deploy_place(0, ids, wx << FP_SHIFT, wy << FP_SHIFT, -1, self.active_formation));
            }
        } else {
            let mut flags = form_bits;
            if self.is_shift_held() { flags |= 1; }
            if reverse { flags |= 2; }
            self.session.enqueue_command(Command::move_formation(0, ids, wx << FP_SHIFT, wy << FP_SHIFT, -1, flags));
        }
        self.audio.play_ui(SfxId::UiOrder);
        let fac = self.player_voice_faction();
        self.audio.play_voice(fac, if is_attack_order { VoiceCue::Attack } else { VoiceCue::Move });
    }

    fn apply_display_settings(&mut self) {
        let (fw, fh) = self.display.target_fb_size();
        self.renderer.resize_fb(fw, fh);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(win) = &self.window {
            let fs = if self.display.fullscreen {
                Some(Fullscreen::Borderless(None))
            } else {
                None
            };
            win.set_fullscreen(fs);
        }
    }

    fn toggle_fullscreen_mode(&mut self) {
        self.display.fullscreen = !self.display.fullscreen;
        #[cfg(target_arch = "wasm32")]
        crate::wasm::notify_js_toggle_fullscreen();
        self.apply_display_settings();
    }

    #[inline]
    fn player_voice_faction(&self) -> u8 {
        self.session.state.team_faction_id(0)
    }

    fn compute_blue_cv_hp(&self) -> i32 {
        let s = &*self.session.state;
        let mut hp = 0i32;
        for i in 0..MAX_UNITS {
            if s.u_active[i] != 0 && s.u_team[i] == 0 {
                let ut = s.u_type[i] as usize;
                if ut < UNIT_DEFS.len() && UNIT_DEFS[ut].is_command {
                    hp += (s.u_hp[i].max(0)) as i32;
                }
            }
        }
        hp
    }

    fn reset_voice_telemetry(&mut self) {
        self.voice_prev_phase = self.session.state.phase;
        self.voice_prev_winner = self.session.state.winner;
        self.voice_prev_sec_owner = self.session.state.sec_owner;
        self.voice_prev_cv_hp = self.compute_blue_cv_hp();
        self.voice_prev_blue_losses = self.session.state.kills[1];
    }

    /// GGPO-safe live battlefield state-diff watcher firing lore-backed AI telemetry alerts.
    fn update_voice_telemetry(&mut self, fast_forward: bool) {
        if fast_forward || self.session.mode != SessionMode::Live {
            return;
        }
        let s = &*self.session.state;
        let fac = s.team_faction_id(0);

        let cur_phase = s.phase;
        let cur_winner = s.winner;
        let cur_sec = s.sec_owner;
        let cur_cv_hp = self.compute_blue_cv_hp();
        let cur_losses = s.kills[1];

        if self.voice_prev_winner == -1 && cur_winner != -1 {
            self.audio.play_voice(fac, if cur_winner == 0 { VoiceCue::Victory } else { VoiceCue::Defeat });
        } else if self.voice_prev_phase == PHASE_DEPLOY && cur_phase == PHASE_BATTLE {
            self.audio.play_voice(fac, VoiceCue::BattleStart);
        } else if cur_phase == PHASE_BATTLE {
            if cur_cv_hp < self.voice_prev_cv_hp && self.voice_prev_cv_hp > 0 {
                self.audio.play_voice(fac, VoiceCue::CvAlert);
            } else {
                let mut gained = false;
                let mut lost = false;
                for idx in 0..NUM_SECTORS {
                    if self.voice_prev_sec_owner[idx] != 0 && cur_sec[idx] == 0 {
                        gained = true;
                    } else if self.voice_prev_sec_owner[idx] == 0 && cur_sec[idx] != 0 {
                        lost = true;
                    }
                }
                if lost {
                    self.audio.play_voice(fac, VoiceCue::SectorLost);
                } else if gained {
                    self.audio.play_voice(fac, VoiceCue::SectorCaptured);
                } else if cur_losses > self.voice_prev_blue_losses {
                    self.audio.play_voice(fac, VoiceCue::UnitLost);
                }
            }
        }

        self.voice_prev_phase = cur_phase;
        self.voice_prev_winner = cur_winner;
        self.voice_prev_sec_owner = cur_sec;
        self.voice_prev_cv_hp = cur_cv_hp;
        self.voice_prev_blue_losses = cur_losses;
    }

    fn sync_launch_preview(&mut self, reset_cam: bool) {
        let map_id = self.renderer.selected_map_id;
        let ai_diff = self.renderer.selected_ai_diff;
        let blue_deck = self.renderer.armory.launch_deck_for(0);
        let red_deck = self.renderer.armory.launch_deck_for(1);
        self.session.init_custom_match_with_diff(0x51a7_c0de, 1, map_id, blue_deck, red_deck, ai_diff);
        self.reset_voice_telemetry();
        self.renderer.clear_cosmetics();
        self.renderer.fog_of_war = false; // Show full map cleanly in launch menu preview
        if reset_cam {
            let fit = self.renderer.fit_overview_zoom();
            self.renderer.set_zoom_instant(fit);
            self.renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
        }
    }

    fn select_preview_map(&mut self, map_id: i32) {
        self.renderer.selected_map_id = map_id.rem_euclid(NUM_MAPS as i32);
        self.sync_launch_preview(true);
        self.audio.play_ui(SfxId::UiSelect);
    }

    fn start_skirmish(&mut self, ai_vs_ai: bool) {
        self.selected.clear();
        for g in &mut self.control_groups { g.clear(); }
        self.last_group_key = None;
        self.rmb_drag = None;
        self.active_formation = FORM_PRESERVE;
        self.ai_deploy_auto_launch_ticks = 0;
        self.last_ai_vs_ai = ai_vs_ai;
        self.renderer.launch_ai_vs_ai = ai_vs_ai;
        self.renderer.clear_cosmetics();
        self.renderer.ability_mode = AbilityMode::None;
        self.renderer.show_keys_overlay = false;
        self.renderer.reverse_move_mode = false;
        self.renderer.active_formation = FORM_PRESERVE;
        let map_id = self.renderer.selected_map_id;
        let ai_diff = self.renderer.selected_ai_diff;
        let seed = (self.last_frame.elapsed().subsec_nanos() ^ 0x51a7_c0de) | 1;
        let blue_deck = self.renderer.armory.launch_deck_for(0);
        let red_deck = self.renderer.armory.launch_deck_for(1);
        let b_name = blue_deck.name.clone();
        let r_name = red_deck.name.clone();

        // Single Unified Game Mode: WARNO Conquest Skirmish (Pre-Battle Paced Deploy -> Live Conquest to 2,000 VP!)
        self.session.init_custom_match_with_diff(seed, 1, map_id, blue_deck, red_deck, ai_diff);
        self.reset_voice_telemetry();
        // Paced AI deployment: 5 ticks (0.25s) per placement beat (~4.5s total, Blue & Red staggered by 0.125s!)
        self.session.enqueue_command(Command::set_deploy_pace(5));
        if ai_vs_ai {
            self.session.enqueue_command(Command::set_blue_ai(true));
        }

        self.renderer.show_armory = false;
        self.renderer.active_deck_tab = TAB_INF;
        self.speed = 1.0;

        if ai_vs_ai {
            let fit = self.renderer.fit_overview_zoom();
            self.renderer.set_zoom_instant((fit * 1.10).clamp(0.42, 0.62));
            self.renderer.center_camera_on_world(WORLD_W_PX / 2, WORLD_H_PX / 2);
            self.renderer.fog_of_war = false; // Spectator vision so both AIs' paced deployments are clearly visible!
        } else {
            self.renderer.set_zoom_instant(0.56);
            self.renderer.center_camera_on_world(68 * TILE_PX, 118 * TILE_PX);
            self.renderer.fog_of_war = true;
        }

        self.paused = false;
        self.renderer.show_launch_menu = false;
        self.renderer.show_video_menu = false;
        self.renderer.show_objectives = false;
        self.renderer.menu.screen = MenuScreen::InGame;
        self.audio.play_ui(SfxId::UiSpawn);

        let mname = MAPS[(map_id as usize) % NUM_MAPS].code;
        let dname = AI_DIFF_NAMES[(ai_diff as usize) % NUM_AI_DIFFS];
        if ai_vs_ai {
            self.renderer.toast(format!("{mname} // AI VS AI DEPLOY: {b_name} VS {r_name} [{dname} AI]"), 240);
        } else {
            // Auto-populate Regiment Control Groups 1..9, 0 directly from Army Platoon assignments!
            self.sync_platoon_control_groups(true);
            let first_plt = (0..MAX_PLATOONS)
                .find(|&p| self.control_groups[p].iter().any(|&u| {
                    let st = &self.session.state;
                    st.u_active[u] != 0 && st.u_state[u] != STATE_EMBARKED
                }))
                .unwrap_or(0);
            for &u in &self.control_groups[first_plt] {
                if self.session.state.u_active[u] != 0 && self.session.state.u_state[u] != STATE_EMBARKED {
                    self.selected.insert(u);
                }
            }
            self.renderer.active_wave_platoon = first_plt as u8;
            self.active_formation = self.session.state.platoon_form[0][first_plt];
            self.renderer.active_formation = self.active_formation;
            self.renderer.toast(format!("{mname} // DEPLOY PHASE [{dname} AI]: PLATOONS 1-0 BOUND, SPACE:LAUNCH!"), 260);
        }
        self.sync_renderer_groups();
    }

    fn pick_unit_at_fb(&self, fx: i32, fy: i32, team_filter: Option<u8>) -> i32 {
        let s = &*self.session.state;
        let mut best = -1i32;
        let mut best_d = ((22.0 * self.renderer.zoom).max(15.0) as i32).pow(2);
        for i in 0..MAX_UNITS {
            if s.u_active[i] == 0 || s.u_state[i] == STATE_EMBARKED { continue; }
            if let Some(tf) = team_filter
                && s.u_team[i] != tf
            {
                continue;
            }
            let def = &UNIT_DEFS[s.u_type[i] as usize];
            let wx = s.u_x[i] >> FP_SHIFT;
            let wy = s.u_y[i] >> FP_SHIFT;
            let ez = world_elev_z(s, wx, wy);
            let g_st = Simulation::unit_garrison_stories(s, i);
            let wz = ez + if def.is_air { 32 } else if g_st > 0 { BLDG_ROOF_Z_PX[g_st] } else if def.id == UTYPE_WALKER { 18 } else { 8 };
            let (ux, uy) = self.renderer.world3_to_fb(wx, wy, wz);
            let dx = ux - fx;
            let dy = uy - fy;
            let d = dx * dx + dy * dy;
            if d < best_d {
                best_d = d;
                best = i as i32;
            }
        }
        best
    }

    fn scrub_to_mouse(&mut self, fx: i32) {
        let sr = self.renderer.layout.scrub_rect;
        let ratio = ((fx - sr.x) as f32 / sr.w.max(1) as f32).clamp(0.0, 1.0);
        let target = (ratio * self.session.max_recorded_tick as f32) as i32;
        self.session.mode = SessionMode::Replay;
        self.paused = true;
        let res = self.session.seek_to_tick(target);
        let s = (res.tick / (TICK_RATE as i32)).max(0);
        self.renderer.toast(format!("SEEK {:02}:{:02}", s / 60, s % 60), 90);
    }

    fn pan_minimap(&mut self, fx: i32, fy: i32, smooth: bool) {
        let mr = self.renderer.layout.minimap_rect;
        let nx = ((fx - mr.x) as f32 / mr.w.max(1) as f32).clamp(0.0, 1.0);
        let ny = ((fy - mr.y) as f32 / mr.h.max(1) as f32).clamp(0.0, 1.0);
        let wx = (nx * WORLD_W_PX as f32) as i32;
        let wy = (ny * WORLD_H_PX as f32) as i32;
        if smooth {
            self.renderer.glide_camera_to_world(wx, wy);
        } else {
            self.renderer.center_camera_on_world(wx, wy);
        }
    }

    fn handle_left_click_ui(&mut self, fx: i32, fy: i32, quit_req: &mut bool) -> bool {
        let lay = self.renderer.layout;

        // 1. Full-Screen Studio Armory (check Studio extra hits first: Regiments / Rename / Code / Trait Filter!)
        if self.renderer.show_armory {
            let extra = self.renderer.armory.hit_extra(fx, fy);
            if extra != ArmoryExtraAction::None {
                if extra == ArmoryExtraAction::OpenRegimentBrowser {
                    self.dispatch_menu_action(MenuAction::OpenRegimentPicker(0), fx, quit_req);
                } else {
                    if let Some(msg) = apply_armory_extra_action(&mut self.renderer.armory, extra) {
                        self.renderer.toast(msg, 140);
                    }
                    self.audio.play_ui(SfxId::UiSelect);
                }
                return true;
            }
            if self.renderer.armory.show_code_modal {
                return true;
            }
            self.renderer.armory.editing_army_name = false;
            self.renderer.armory.editing_platoon = None;
            let act = self.renderer.armory_hit_test(fx, fy, false);
            self.dispatch_armory_action(act);
            return true;
        }

        // 2. Active Studio Menu Screen (Title, SkirmishSetup, RegimentPicker, Options, FieldManual, Replays, Paused, EndGame)
        if self.renderer.menu.screen != MenuScreen::InGame {
            let act = self.renderer.menu.hit_test(fx, fy);
            self.dispatch_menu_action(act, fx, quit_req);
            return true;
        }

        // 3. Pre-Game Deploy Launch Banner
        if self.session.state.phase == PHASE_DEPLOY && lay.btn_launch_battle.contains(fx, fy) {
            self.session.enqueue_command(Command::launch_battle());
            self.audio.play_ui(SfxId::UiSpawn);
            self.renderer.toast("BATTLE LAUNCHED! CAPTURE SECTORS W/ COMMAND CVS!", 160);
            return true;
        }

        // 4. Replay & Utility Bar Buttons
        if lay.btn_pause.contains(fx, fy) {
            self.paused = !self.paused;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.btn_replay.contains(fx, fy) {
            self.audio.play_ui(SfxId::UiAlert);
            if self.session.mode == SessionMode::Live {
                self.session.mode = SessionMode::Replay;
                self.paused = true;
                self.renderer.toast("REPLAY MODE", 120);
            } else {
                self.session.seek_to_tick(self.session.max_recorded_tick);
                self.session.mode = SessionMode::Live;
                self.paused = false;
                self.renderer.toast("RESUMED LIVE MATCH", 100);
            }
            return true;
        }
        if lay.btn_speed.contains(fx, fy) {
            self.speed = if self.speed < 0.9 { 1.0 } else if self.speed < 1.5 { 2.0 } else if self.speed < 3.0 { 4.0 } else { 0.5 };
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.scrub_rect.contains(fx, fy) {
            self.scrub_dragging = true;
            self.scrub_to_mouse(fx);
            return true;
        }
        if lay.btn_los.contains(fx, fy) {
            self.renderer.show_los_tool = !self.renderer.show_los_tool;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.btn_fog.contains(fx, fy) && (self.session.mode == SessionMode::Replay || self.session.state.blue_ai == 1) {
            self.renderer.fog_of_war = !self.renderer.fog_of_war;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.btn_music.contains(fx, fy) {
            let on = self.audio.toggle_music();
            let title = self.audio.active_music_track().display_title();
            self.renderer.toast(
                if on { format!("MUSIC ON // {title}") } else { "MUSIC: OFF".to_string() },
                110,
            );
            return true;
        }
        if lay.btn_mute.contains(fx, fy) {
            let muted = self.audio.toggle_mute();
            self.renderer.toast(if muted { "AUDIO MUTED" } else { "AUDIO ACTIVE" }, 100);
            return true;
        }
        if lay.btn_keys.contains(fx, fy) {
            self.renderer.menu.open_screen(MenuScreen::FieldManual);
            self.paused = true;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.btn_video.contains(fx, fy) {
            self.renderer.menu.options_tab = OptionsTab::Display;
            self.renderer.menu.open_screen(MenuScreen::Options);
            self.paused = true;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.btn_save.contains(fx, fy) {
            self.save_replay_to_archive();
            return true;
        }
        if lay.btn_load.contains(fx, fy) {
            #[cfg(not(target_arch = "wasm32"))]
            let loaded = std::fs::read(REPLAY_PATH).ok();
            #[cfg(target_arch = "wasm32")]
            let loaded = self.web_replay_slot.clone();
            match loaded {
                Some(data) => match self.session.load_binary_replay(&data) {
                    Ok((et, _kfs, _hash, _us)) => {
                        self.renderer.clear_cosmetics();
                        self.paused = false;
                        self.audio.play_ui(SfxId::UiAlert);
                        let s = (et / (TICK_RATE as i32)).max(0);
                        self.renderer.toast(format!("REPLAY LOADED ({:02}:{:02})", s / 60, s % 60), 160);
                    }
                    Err(e) => self.renderer.toast(format!("REPLAY ERROR: {e}"), 180),
                },
                None => self.renderer.toast("NO SAVED REPLAY FOUND", 140),
            }
            return true;
        }
        if lay.btn_menu.contains(fx, fy) {
            self.renderer.menu.open_screen(MenuScreen::Paused);
            self.paused = true;
            self.audio.play_ui(SfxId::UiSelect);
            return true;
        }
        if lay.minimap_rect.contains(fx, fy) {
            self.mini_dragging = true;
            self.pan_minimap(fx, fy, true);
            return true;
        }
        if lay.btn_formation.contains(fx, fy) {
            self.cycle_formation();
            return true;
        }
        // WARNO 7-Tab Call-In Category Tabs & Active Deck Unit Cards
        for (t, tab_btn) in lay.tab_btns.iter().enumerate() {
            if tab_btn.contains(fx, fy) {
                self.renderer.active_deck_tab = t as u8;
                self.audio.play_ui(SfxId::UiSelect);
                return true;
            }
        }
        for &(r, slot) in lay.callin_card_rects.iter().take(lay.callin_card_cnt.min(8)) {
            if r.contains(fx, fy) {
                self.prime_spawn_card(slot);
                return true;
            }
        }
        // First-Class Data-Driven Action Pill Bar clicks!
        for &(r, act_id) in &lay.action_pills[..lay.action_pill_cnt] {
            if r.contains(fx, fy) {
                self.trigger_action(act_id);
                return true;
            }
        }
        // 1-Click Regiment Platoon Wave Call-In Pill (`[+WAVE GRP X]`)
        if lay.btn_platoon_wave.w > 0 && lay.btn_platoon_wave.contains(fx, fy) {
            let plt = self.renderer.active_wave_platoon;
            self.renderer.ability_mode = AbilityMode::SpawnPlatoon(plt);
            self.audio.play_ui(SfxId::UiSelect);
            self.renderer.toast(
                format!(
                    "PLATOON [{}] WAVE ARMED - LEFT-CLICK RALLY POINT TO DEPLOY!",
                    platoon_key_label(plt)
                ),
                130,
            );
            return true;
        }
        // Clickable Squad Control Group Pills along bottom-left of viewport!
        for (slot, pill) in lay.group_pills.iter().enumerate() {
            if pill.contains(fx, fy) {
                if self.is_ctrl_held() {
                    self.assign_control_group(slot, false);
                } else if self.is_shift_held() {
                    self.assign_control_group(slot, true);
                } else {
                    self.select_control_group(slot);
                }
                return true;
            }
        }
        // Absorb clicks on floating HUD glass panels so they never start a battlefield drag-box
        for &br in &lay.hud_block_rects[..lay.hud_block_cnt.min(lay.hud_block_rects.len())] {
            if br.contains(fx, fy) {
                return true;
            }
        }
        fy < lay.map_y0 || fy >= lay.map_y1
    }

    fn step_and_present(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f64().min(0.05);
        self.last_frame = now;

        #[cfg(target_arch = "wasm32")]
        {
            if crate::wasm::take_mute_req() {
                self.audio.unlock_web_audio();
                let muted = self.audio.toggle_mute();
                self.renderer.toast(if muted { "AUDIO MUTED" } else { "AUDIO ACTIVE" }, 100);
            }
            if crate::wasm::take_music_req() {
                self.audio.unlock_web_audio();
                let on = self.audio.toggle_music();
                let title = self.audio.active_music_track().display_title();
                self.renderer.toast(
                    if on { format!("MUSIC ON // {title}") } else { "MUSIC: OFF".to_string() },
                    110,
                );
            }
            if crate::wasm::take_video_req() {
                if self.renderer.menu.screen == MenuScreen::Options {
                    self.renderer.menu.screen = self.renderer.menu.return_screen;
                } else {
                    self.renderer.menu.options_tab = OptionsTab::Display;
                    self.renderer.menu.open_screen(MenuScreen::Options);
                }
                self.audio.play_ui(SfxId::UiSelect);
            }
            if crate::wasm::take_keys_req() {
                if self.renderer.menu.screen == MenuScreen::FieldManual {
                    self.renderer.menu.screen = self.renderer.menu.return_screen;
                } else {
                    self.renderer.menu.open_screen(MenuScreen::FieldManual);
                }
                self.audio.play_ui(SfxId::UiSelect);
            }
            if let Some(scale_idx) = crate::wasm::take_scale_req() {
                let ps = ALL_PIXEL_SCALES[(scale_idx as usize).min(ALL_PIXEL_SCALES.len() - 1)];
                self.display.pixel_scale = ps;
                self.display.preset = ResolutionPreset::AutoWindow;
                self.apply_display_settings();
                self.audio.play_ui(SfxId::UiSelect);
                self.renderer.toast(
                    format!("PIXEL SCALE: {} ({}X{})", ps.label(), self.renderer.fb_w, self.renderer.fb_h),
                    110,
                );
            }
            if crate::wasm::take_resize_req().is_some() {
                let (rw, rh, _) = self.web_target_dims();
                if rw > 0 && rh > 0 && (rw != self.display.win_w || rh != self.display.win_h) {
                    self.display.win_w = rw;
                    self.display.win_h = rh;
                    let (fw, fh) = self.display.target_fb_size();
                    self.renderer.resize_fb(fw, fh);
                }
            }
        }

        // Smooth inertial keyboard + optional screen-edge camera pan & continuous cursor zoom!
        let mut pan_x = 0.0f32;
        let mut pan_y = 0.0f32;
        if self.renderer.menu.screen == MenuScreen::InGame
            && !self.renderer.show_armory
            && !self.is_endgame_overlay_open()
        {
            let p_spd = self.renderer.user_settings.cam_pan_speed;
            if self.keys.contains(&KeyCode::KeyW) || self.keys.contains(&KeyCode::ArrowUp) { pan_y -= p_spd; }
            if self.keys.contains(&KeyCode::KeyS) || self.keys.contains(&KeyCode::ArrowDown) { pan_y += p_spd; }
            if self.keys.contains(&KeyCode::KeyA) || self.keys.contains(&KeyCode::ArrowLeft) { pan_x -= p_spd; }
            if self.keys.contains(&KeyCode::KeyD) || self.keys.contains(&KeyCode::ArrowRight) { pan_x += p_spd; }

            if self.display.edge_pan && self.drag_start_fb.is_none() && self.mid_drag_last.is_none() {
                let m = 16;
                let mx = self.renderer.mouse_fb_x;
                let my = self.renderer.mouse_fb_y;
                if my >= self.renderer.layout.map_y0 && my < self.renderer.layout.map_y1 {
                    if mx <= m { pan_x -= p_spd; }
                    else if mx >= self.renderer.fb_w as i32 - m { pan_x += p_spd; }
                    if my <= self.renderer.layout.map_y0 + m { pan_y -= p_spd; }
                    else if my >= self.renderer.layout.map_y1 - m { pan_y += p_spd; }
                }
            }
            let z_spd = self.renderer.user_settings.zoom_speed;
            if !self.is_alt_held() && (self.keys.contains(&KeyCode::Equal) || self.keys.contains(&KeyCode::NumpadAdd)) {
                self.renderer.apply_scroll_zoom(dt as f32 * 5.0 * z_spd, self.renderer.mouse_fb_x, self.renderer.mouse_fb_y);
            }
            if !self.is_alt_held() && (self.keys.contains(&KeyCode::Minus) || self.keys.contains(&KeyCode::NumpadSubtract)) {
                self.renderer.apply_scroll_zoom(-(dt as f32) * 5.0 * z_spd, self.renderer.mouse_fb_x, self.renderer.mouse_fb_y);
            }
        }
        self.renderer.update_camera(dt as f32, pan_x, pan_y);

        // Keep mouse world position fresh while panning/zooming smoothly!
        let (mwx, mwy) = self.renderer.fb_to_world(self.renderer.mouse_fb_x, self.renderer.mouse_fb_y);
        self.renderer.mouse_world_x = mwx;
        self.renderer.mouse_world_y = mwy;

        if !self.paused {
            let tick_dt = 1.0 / (TICK_RATE as f64);
            self.accum_sec += dt * (self.speed as f64);
            let mut steps = 0;
            let max_steps = if self.speed > 1.5 { 8 } else { 4 };
            let fast_fwd = self.speed > 2.5;
            while self.accum_sec >= tick_dt && steps < max_steps {
                let stepped = if self.session.mode == SessionMode::Live {
                    self.session.step_live();
                    true
                } else {
                    self.session.step_replay()
                };
                    if stepped {
                        // In AI VS AI spectator mode, automatically launch battle 1.4s (28 ticks) after BOTH AIs finish paced deployment!
                        if self.session.mode == SessionMode::Live
                            && self.session.state.phase == PHASE_DEPLOY
                            && self.session.state.blue_ai == 1
                            && self.session.sim.enable_red_ai
                            && (self.session.state.deploy_ai_done & 3) == 3
                        {
                            self.ai_deploy_auto_launch_ticks += 1;
                            if self.ai_deploy_auto_launch_ticks >= 28 {
                                self.ai_deploy_auto_launch_ticks = 0;
                                self.session.enqueue_command(Command::launch_battle());
                                self.audio.play_ui(SfxId::UiSpawn);
                                self.renderer.toast("BOTH ARMIES DEPLOYED — BATTLE LAUNCHED!", 160);
                            }
                        } else {
                            self.ai_deploy_auto_launch_ticks = 0;
                        }
                        self.sync_platoon_control_groups(false);
                    self.renderer.ingest_events(&self.session.sim, &self.session.state);
                    let r_ref = &self.renderer;
                    let vw = r_ref.layout.view_w;
                    let vh = r_ref.layout.view_h;
                    let z = r_ref.zoom;
                    self.audio.ingest_sim_events(
                        &self.session.sim,
                        &self.session.state,
                        |wx, wy| r_ref.world_to_fb(wx, wy),
                        vw,
                        vh,
                        z,
                        fast_fwd,
                    );
                    self.update_voice_telemetry(fast_fwd);
                } else {
                    self.paused = true;
                    break;
                }
                self.accum_sec -= tick_dt;
                steps += 1;
            }
        } else {
            self.audio.decay_music_idle();
        }

        if self.is_endgame_overlay_open() {
            self.drag_start_fb = None;
            self.rmb_drag = None;
            self.renderer.drag_box_fb = None;
            self.renderer.rmb_drag_preview = None;
            self.renderer.ability_mode = AbilityMode::None;
        }
        self.selected.retain(|&id| self.session.state.u_active[id] != 0 && self.session.state.u_state[id] != STATE_EMBARKED);
        self.sync_renderer_groups();
        self.renderer.step_fx();
        let tick_dt = 1.0 / (TICK_RATE as f64);
        self.renderer.render_alpha = if self.paused || self.session.state.phase == PHASE_DEPLOY {
            1.0
        } else {
            (self.accum_sec / tick_dt).clamp(0.0, 1.0) as f32
        };
        let in_menu_music = self.renderer.show_armory
            || matches!(
                self.renderer.menu.screen,
                MenuScreen::Title | MenuScreen::SkirmishSetup | MenuScreen::RegimentPicker | MenuScreen::Replays
            );
        let desired_track = if in_menu_music {
            MusicTrack::Menu
        } else {
            MusicTrack::for_map(self.session.state.map_id)
        };
        self.audio.set_music_track(desired_track);

        let strategic_pips = self.renderer.zoom < 0.45;
        let desired_rain = if !self.renderer.rain_fx {
            0.0
        } else if in_menu_music {
            0.48
        } else if strategic_pips {
            0.0
        } else {
            let z_norm = ((self.renderer.zoom - 0.45) / (1.35 - 0.45)).clamp(0.0, 1.0);
            0.45 + 0.55 * z_norm
        };
        self.audio.set_rain_level(desired_rain);

        let hud = AudioHudState {
            muted: self.audio.is_muted(),
            music_on: self.audio.is_music_on(),
            active_voices: self.audio.active_voices(),
        };

        // Sync framebuffer dimensions BEFORE rendering so drag-resizes NEVER flash black or shear!
        #[cfg(not(target_arch = "wasm32"))]
        let win_dims = self.window.as_ref().map(|win| {
            let size = win.inner_size();
            (size.width as usize, size.height as usize)
        });
        #[cfg(target_arch = "wasm32")]
        let win_dims = {
            let (w, h, _) = self.web_target_dims();
            Some((w, h))
        };
        if let Some((ww, wh)) = win_dims
            && ww > 0
            && wh > 0
            && (ww != self.display.win_w || wh != self.display.win_h)
        {
            self.display.win_w = ww;
            self.display.win_h = wh;
            let (fw, fh) = self.display.target_fb_size();
            self.renderer.resize_fb(fw, fh);
        }

        self.renderer.render(&self.session, &self.selected, self.paused, self.speed, hud, &self.display);

        // Present with EXACT square-pixel aspect preservation (ZERO stretching!)
        if let (Some(_win), Some(surf)) = (&self.window, &mut self.surface) {
            let (ww, wh) = win_dims.unwrap_or((0, 0));

            if ww > 0 && wh > 0 {
                let fw = self.renderer.fb_w;
                let fh = self.renderer.fb_h;
                let (dx, dy, dw, dh) = self.display.present_rect(fw, fh);

                // On wasm32, when the framebuffer fills the viewport with matching aspect ratio
                // (default AutoWindow at 1.0x / 0.75x / 0.5x), present directly at (fw, fh) and
                // let CSS `image-rendering: pixelated` scale on GPU for zero CPU blit overhead!
                #[cfg(target_arch = "wasm32")]
                let direct_web_present =
                    dx <= 1 && dy <= 1 && ww.saturating_sub(dw) <= 2 && wh.saturating_sub(dh) <= 2;
                #[cfg(not(target_arch = "wasm32"))]
                let direct_web_present = false;

                let (target_sw, target_sh) = if direct_web_present {
                    (fw as u32, fh as u32)
                } else {
                    (ww as u32, wh as u32)
                };

                if target_sw != self.surf_w || target_sh != self.surf_h {
                    let _ = surf.resize(
                        NonZeroU32::new(target_sw).unwrap(),
                        NonZeroU32::new(target_sh).unwrap(),
                    );
                    self.surf_w = target_sw;
                    self.surf_h = target_sh;
                }
                if let Ok(mut buf) = surf.buffer_mut() {
                    if direct_web_present
                        || (dx == 0 && dy == 0 && dw == ww && dh == wh && fw == ww && fh == wh)
                    {
                        // 1:1 direct memcpy (zero scaling overhead!)
                        if buf.len() == self.renderer.fb.len() {
                            buf.copy_from_slice(&self.renderer.fb);
                        }
                    } else {
                        // Clear pillarbox/letterbox margins only if present
                        if dx > 0 || dy > 0 || dw < ww || dh < wh {
                            buf.fill(0x04060a);
                        }
                        // Fast 16.16 fixed-point DDA aspect-locked blit!
                        let sx_step = (((fw as u64) << 16) / (dw.max(1) as u64)) as u32;
                        let sy_step = (((fh as u64) << 16) / (dh.max(1) as u64)) as u32;
                        let mut sy_fp = 0u32;
                        for y in 0..dh {
                            let sy = ((sy_fp >> 16) as usize).min(fh - 1);
                            sy_fp = sy_fp.wrapping_add(sy_step);
                            let srow = sy * fw;
                            let drow = (dy + y) * ww + dx;
                            let mut sx_fp = 0u32;
                            for x in 0..dw {
                                let sx = ((sx_fp >> 16) as usize).min(fw - 1);
                                sx_fp = sx_fp.wrapping_add(sx_step);
                                buf[drow + x] = self.renderer.fb[srow + sx];
                            }
                        }
                    }
                    let _ = buf.present();
                }

                #[cfg(target_arch = "wasm32")]
                {
                    if !self.web_ready_notified {
                        self.web_ready_notified = true;
                        crate::wasm::notify_js_ready(fw, fh, &self.audio.backend_label);
                    }
                    self.web_fps_frames += 1;
                    let fps_el = self.web_fps_last.elapsed();
                    if fps_el >= Duration::from_millis(450) {
                        let fps = (self.web_fps_frames as f32) / fps_el.as_secs_f32().max(0.001);
                        self.web_fps_frames = 0;
                        self.web_fps_last = Instant::now();
                        let phase_str = if self.renderer.show_launch_menu {
                            "BRIEFING"
                        } else if self.renderer.show_armory {
                            "ARMORY"
                        } else if self.session.state.winner != -1 {
                            if self.session.state.winner == 0 { "VICTORY" } else { "DEFEAT" }
                        } else if self.session.state.phase == PHASE_DEPLOY {
                            "DEPLOY"
                        } else if self.session.mode == SessionMode::Replay {
                            "REPLAY"
                        } else if self.paused {
                            "PAUSED"
                        } else {
                            "LIVE COMBAT"
                        };
                        let ps_idx = match self.display.pixel_scale {
                            PixelScale::Full => 0,
                            PixelScale::Medium => 1,
                            PixelScale::Retro => 2,
                        };
                        crate::wasm::notify_js_telemetry(
                            fps,
                            self.renderer.last_render_ms,
                            fw,
                            fh,
                            self.audio.is_muted(),
                            self.audio.is_music_on(),
                            self.audio.is_web_audio_unlocked(),
                            phase_str,
                            self.session.state.unit_alive,
                            ps_idx,
                        );
                    }
                }
            }
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() { return; }
        #[cfg(not(target_arch = "wasm32"))]
        let attrs = Window::default_attributes()
            .with_title("NEON ORDER // Strategic Isometric Battlefields (WARNO x D.O.R.F.)")
            .with_inner_size(LogicalSize::new(DEFAULT_FB_W as f64, DEFAULT_FB_H as f64));
        #[cfg(target_arch = "wasm32")]
        let attrs = Window::default_attributes()
            .with_title("NEON ORDER // Browser Command Deck")
            .with_canvas(self.web_canvas.take())
            .with_prevent_default(true)
            .with_focusable(true);

        let win = Rc::new(event_loop.create_window(attrs).expect("create window"));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let sz = win.inner_size();
            if sz.width > 0 && sz.height > 0 {
                self.display.win_w = sz.width as usize;
                self.display.win_h = sz.height as usize;
                let (fw, fh) = self.display.target_fb_size();
                self.renderer.resize_fb(fw, fh);
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.window = Some(win.clone());
            let (cw, ch, _) = self.web_target_dims();
            self.display.win_w = cw.max(MIN_FB_W);
            self.display.win_h = ch.max(MIN_FB_H);
            let (fw, fh) = self.display.target_fb_size();
            self.renderer.resize_fb(fw, fh);
        }
        let ctx = Context::new(win.clone()).expect("softbuffer context");
        let surf = Surface::new(&ctx, win.clone()).expect("softbuffer surface");
        #[cfg(target_arch = "wasm32")]
        win.request_redraw();
        self.window = Some(win);
        self.surface = Some(surf);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(sz) => {
                #[cfg(not(target_arch = "wasm32"))]
                if sz.width > 0 && sz.height > 0 {
                    self.display.win_w = sz.width as usize;
                    self.display.win_h = sz.height as usize;
                    let (fw, fh) = self.display.target_fb_size();
                    self.renderer.resize_fb(fw, fh);
                }
                #[cfg(target_arch = "wasm32")]
                {
                    let _ = sz;
                    let (cw, ch, _) = self.web_target_dims();
                    if cw > 0 && ch > 0 {
                        self.display.win_w = cw;
                        self.display.win_h = ch;
                        let (fw, fh) = self.display.target_fb_size();
                        self.renderer.resize_fb(fw, fh);
                    }
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.shift_down = m.state().shift_key();
                self.ctrl_down = m.state().control_key();
                self.alt_down = m.state().alt_key();
            }
            WindowEvent::CursorMoved { position, .. } => {
                #[cfg(not(target_arch = "wasm32"))]
                let (px, py) = (position.x, position.y);
                #[cfg(target_arch = "wasm32")]
                let (px, py) = {
                    let (_, _, coord_div) = self.web_target_dims();
                    (position.x / coord_div, position.y / coord_div)
                };
                let (fx, fy) = self.display.window_to_fb(px, py, self.renderer.fb_w, self.renderer.fb_h);
                if let Some((lx, ly)) = self.mid_drag_last {
                    self.renderer.drag_camera_pixels((fx - lx) as f32, (fy - ly) as f32);
                    self.mid_drag_last = Some((fx, fy));
                }
                self.renderer.mouse_fb_x = fx;
                self.renderer.mouse_fb_y = fy;
                let (wx, wy) = self.renderer.fb_to_world(fx, fy);
                self.renderer.mouse_world_x = wx;
                self.renderer.mouse_world_y = wy;
                if let Some((kind, sr)) = self.renderer.menu.active_slider {
                    self.apply_slider_at_x(kind, sr, fx);
                }
                if self.scrub_dragging { self.scrub_to_mouse(fx); }
                if self.mini_dragging { self.pan_minimap(fx, fy, false); }
                if let Some((sx, sy)) = self.drag_start_fb {
                    self.renderer.drag_box_fb = Some((sx, sy, fx, fy));
                }
                let queue_ord = self.session.state.phase == PHASE_DEPLOY && self.is_shift_held();
                if let Some(prev) = &mut self.rmb_drag {
                    let dx = fx - prev.start_fb_x;
                    let dy = fy - prev.start_fb_y;
                    prev.cur_wx = wx;
                    prev.cur_wy = wy;
                    prev.queue_order = queue_ord;
                    if dx * dx + dy * dy >= 14 * 14 {
                        prev.dragged = true;
                        prev.facing256 = atan2_256(wy - prev.anchor_wy, wx - prev.anchor_wx);
                    } else {
                        prev.dragged = false;
                        prev.facing256 = -1;
                    }
                    self.renderer.rmb_drag_preview = Some(*prev);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y as f32) / 48.0,
                };
                if self.renderer.menu.screen == MenuScreen::RegimentPicker {
                    let delta_rows = if steps > 0.0 { -2i32 } else { 2i32 };
                    let mut dummy = false;
                    self.dispatch_menu_action(MenuAction::RegScroll(delta_rows), 0, &mut dummy);
                    return;
                }
                if self.renderer.menu.screen != MenuScreen::InGame
                    || self.renderer.show_armory
                    || self.is_endgame_overlay_open()
                {
                    return;
                }
                self.renderer.apply_scroll_zoom(
                    steps * self.renderer.user_settings.zoom_speed,
                    self.renderer.mouse_fb_x,
                    self.renderer.mouse_fb_y,
                );
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Pressed {
                    self.audio.unlock_web_audio();
                }
                let fx = self.renderer.mouse_fb_x;
                let fy = self.renderer.mouse_fb_y;
                let wx = self.renderer.mouse_world_x;
                let wy = self.renderer.mouse_world_y;

                if button == MouseButton::Middle {
                    self.mid_drag_last = if state == ElementState::Pressed { Some((fx, fy)) } else { None };
                    return;
                }

                if button == MouseButton::Left {
                    if state == ElementState::Pressed {
                        let mut quit_req = false;
                        if self.handle_left_click_ui(fx, fy, &mut quit_req) {
                            #[cfg(not(target_arch = "wasm32"))]
                            if quit_req {
                                event_loop.exit();
                            }
                            return;
                        }
                        if self.renderer.ability_mode != AbilityMode::None && self.session.mode == SessionMode::Live {
                            let x_fp = wx << FP_SHIFT;
                            let y_fp = wy << FP_SHIFT;
                            match self.renderer.ability_mode {
                                AbilityMode::Spawn(ut) => {
                                    self.session.enqueue_command(Command::spawn(0, ut, x_fp, y_fp));
                                    self.audio.play_ui(SfxId::UiSpawn);
                                    let fac = self.player_voice_faction();
                                    self.audio.play_voice(fac, VoiceCue::Spawn);
                                }
                                AbilityMode::SpawnCard(card_slot) => {
                                    self.session.enqueue_command(Command::spawn_card(0, card_slot, x_fp, y_fp));
                                    self.audio.play_ui(SfxId::UiSpawn);
                                    let fac = self.player_voice_faction();
                                    self.audio.play_voice(fac, VoiceCue::Spawn);
                                }
                                AbilityMode::SpawnPlatoon(plt) => {
                                    self.session.enqueue_command(Command::spawn_platoon(0, plt, x_fp, y_fp));
                                    self.audio.play_ui(SfxId::UiSpawn);
                                    let fac = self.player_voice_faction();
                                    self.audio.play_voice(fac, VoiceCue::Spawn);
                                    self.renderer.toast(
                                        format!("PLATOON [{}] REINFORCEMENT WAVE INBOUND!", platoon_key_label(plt)),
                                        120,
                                    );
                                }
                                AbilityMode::Action(act_id) => {
                                    self.execute_targeted_action(act_id, fx, fy, wx, wy);
                                }
                                AbilityMode::None => {}
                            }
                            self.renderer.ability_mode = AbilityMode::None;
                            return;
                        }
                        self.drag_start_fb = Some((fx, fy));
                        self.renderer.drag_box_fb = Some((fx, fy, fx, fy));
                    } else {
                        self.renderer.menu.active_slider = None;
                        self.scrub_dragging = false;
                        self.mini_dragging = false;
                        if let Some((sx, sy)) = self.drag_start_fb.take() {
                            self.renderer.drag_box_fb = None;
                            let dx = (fx - sx).abs();
                            let dy = (fy - sy).abs();
                            if !self.is_shift_held() { self.selected.clear(); }
                            if dx < 6 && dy < 6 {
                                let hit = self.pick_unit_at_fb(fx, fy, Some(0));
                                if hit >= 0 {
                                    self.audio.play_ui(SfxId::UiSelect);
                                    let fac = self.player_voice_faction();
                                    self.audio.play_voice(fac, VoiceCue::Select);
                                    let now = Instant::now();
                                    if hit == self.last_click_unit && now.duration_since(self.last_click_time) < Duration::from_millis(350) {
                                        let ut = self.session.state.u_type[hit as usize];
                                        for i in 0..MAX_UNITS {
                                            if self.session.state.u_active[i] != 0 && self.session.state.u_team[i] == 0 && self.session.state.u_type[i] == ut && self.session.state.u_state[i] != STATE_EMBARKED {
                                                self.selected.insert(i);
                                            }
                                        }
                                    } else {
                                        self.selected.insert(hit as usize);
                                    }
                                    self.last_click_unit = hit;
                                    self.last_click_time = now;
                                } else {
                                    // Clicking a friendly garrisoned building selects all friendly squads inside it!
                                    let b = self.session.state.building_at_world(wx, wy);
                                    if b >= 0 && self.session.state.b_team[b as usize] == 0 {
                                        let mut found = 0;
                                        for i in 0..MAX_UNITS {
                                            if self.session.state.u_active[i] != 0
                                                && self.session.state.u_team[i] == 0
                                                && self.session.state.u_garrison_bldg[i] == b
                                            {
                                                self.selected.insert(i);
                                                found += 1;
                                            }
                                        }
                                        if found > 0 {
                                            self.audio.play_ui(SfxId::UiSelect);
                                            let fac = self.player_voice_faction();
                                            self.audio.play_voice(fac, VoiceCue::Select);
                                        }
                                    }
                                }
                            } else {
                                let (x0, x1) = (sx.min(fx), sx.max(fx));
                                let (y0, y1) = (sy.min(fy), sy.max(fy));
                                let s = &*self.session.state;
                                let mut picked = 0;
                                for i in 0..MAX_UNITS {
                                    if s.u_active[i] == 0 || s.u_team[i] != 0 || s.u_state[i] == STATE_EMBARKED { continue; }
                                    let def = &UNIT_DEFS[s.u_type[i] as usize];
                                    let uwx = s.u_x[i] >> FP_SHIFT;
                                    let uwy = s.u_y[i] >> FP_SHIFT;
                                    let g_st = Simulation::unit_garrison_stories(s, i);
                                    let wz = world_elev_z(s, uwx, uwy) + if def.is_air { 32 } else if g_st > 0 { BLDG_ROOF_Z_PX[g_st] } else { 8 };
                                    let (ux, uy) = self.renderer.world3_to_fb(uwx, uwy, wz);
                                    if ux >= x0 && ux <= x1 && uy >= y0 && uy <= y1 {
                                        self.selected.insert(i);
                                        picked += 1;
                                    }
                                }
                                if picked > 0 {
                                    self.audio.play_ui(SfxId::UiSelect);
                                    let fac = self.player_voice_faction();
                                    self.audio.play_voice(fac, VoiceCue::Select);
                                }
                            }
                        }
                    }
                } else if button == MouseButton::Right {
                    if state == ElementState::Pressed {
                        if self.renderer.show_armory {
                            let act = self.renderer.armory_hit_test(fx, fy, true);
                            self.dispatch_armory_action(act);
                            return;
                        }
                        if self.renderer.ability_mode != AbilityMode::None {
                            self.renderer.ability_mode = AbilityMode::None;
                            return;
                        }
                        if self.renderer.menu.screen != MenuScreen::InGame
                            || self.renderer.show_armory
                            || self.is_endgame_overlay_open()
                        {
                            return;
                        }
                        let lay = self.renderer.layout;
                        if self.session.mode != SessionMode::Live || self.selected.is_empty() || fy < lay.map_y0 || fy >= lay.map_y1 {
                            return;
                        }
                        let prev = RmbFormationPreview {
                            anchor_wx: wx,
                            anchor_wy: wy,
                            cur_wx: wx,
                            cur_wy: wy,
                            start_fb_x: fx,
                            start_fb_y: fy,
                            facing256: -1,
                            dragged: false,
                            queue_order: self.session.state.phase == PHASE_DEPLOY && self.is_shift_held(),
                        };
                        self.rmb_drag = Some(prev);
                        self.renderer.rmb_drag_preview = Some(prev);
                    } else if let Some(prev) = self.rmb_drag.take() {
                        self.renderer.rmb_drag_preview = None;
                        self.execute_rmb_release(prev, fx, fy);
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if event.state == ElementState::Pressed {
                        self.audio.unlock_web_audio();
                        self.keys.insert(code);
                        if code == KeyCode::F11 {
                            self.toggle_fullscreen_mode();
                            return;
                        }
                        // Inline keyboard text entry when renaming Army/Platoon or typing a NO1 Deck Code!
                        if self.renderer.show_armory
                            && (self.renderer.armory.editing_army_name
                                || self.renderer.armory.editing_platoon.is_some()
                                || self.renderer.armory.show_code_modal)
                        {
                            match code {
                                KeyCode::Escape => {
                                    self.renderer.armory.editing_army_name = false;
                                    self.renderer.armory.editing_platoon = None;
                                    self.renderer.armory.show_code_modal = false;
                                }
                                KeyCode::Enter | KeyCode::NumpadEnter => {
                                    if self.renderer.armory.show_code_modal {
                                        if let Some(m) = apply_armory_extra_action(&mut self.renderer.armory, ArmoryExtraAction::ImportDeckCode) {
                                            self.renderer.toast(m, 140);
                                        }
                                    } else {
                                        self.renderer.armory.editing_army_name = false;
                                        self.renderer.armory.editing_platoon = None;
                                        let _ = save_army(&self.renderer.armory.active_deck);
                                        self.renderer.armory.refresh_from_disk();
                                        self.renderer.toast("NAME SAVED", 100);
                                    }
                                }
                                KeyCode::Backspace => {
                                    if self.renderer.armory.show_code_modal {
                                        self.renderer.armory.code_input_buf.pop();
                                    } else if self.renderer.armory.editing_army_name {
                                        self.renderer.armory.active_deck.name.pop();
                                    } else if let Some(p) = self.renderer.armory.editing_platoon {
                                        self.renderer.armory.active_deck.platoons[p].name.pop();
                                    }
                                }
                                _ => {
                                    if let Some(txt) = &event.text {
                                        for ch in txt.chars() {
                                            if ch.is_ascii_graphic() || ch == ' ' {
                                                let up = ch.to_ascii_uppercase();
                                                if self.renderer.armory.show_code_modal {
                                                    if self.renderer.armory.code_input_buf.len() < 160 && !ch.is_whitespace() {
                                                        self.renderer.armory.code_input_buf.push(ch);
                                                    }
                                                } else if self.renderer.armory.editing_army_name {
                                                    if self.renderer.armory.active_deck.name.len() < 28 {
                                                        self.renderer.armory.active_deck.name.push(up);
                                                    }
                                                } else if let Some(p) = self.renderer.armory.editing_platoon {
                                                    if self.renderer.armory.active_deck.platoons[p].name.len() < 22 {
                                                        self.renderer.armory.active_deck.platoons[p].name.push(up);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            return;
                        }
                        if code == KeyCode::KeyK {
                            if self.renderer.menu.screen == MenuScreen::FieldManual {
                                let mut q = false;
                                self.dispatch_menu_action(MenuAction::GoBack, 0, &mut q);
                            } else {
                                self.renderer.menu.open_screen(MenuScreen::FieldManual);
                                if self.renderer.menu.return_screen == MenuScreen::InGame {
                                    self.paused = true;
                                }
                                self.audio.play_ui(SfxId::UiSelect);
                            }
                            return;
                        }
                        if code == KeyCode::KeyV {
                            if self.renderer.menu.screen == MenuScreen::Options {
                                let mut q = false;
                                self.dispatch_menu_action(MenuAction::GoBack, 0, &mut q);
                            } else {
                                self.renderer.menu.options_tab = OptionsTab::Display;
                                self.renderer.menu.open_screen(MenuScreen::Options);
                                if self.renderer.menu.return_screen == MenuScreen::InGame {
                                    self.paused = true;
                                }
                                self.audio.play_ui(SfxId::UiSelect);
                            }
                            return;
                        }
                        if self.renderer.show_armory {
                            match code {
                                KeyCode::Escape => {
                                    if self.renderer.armory.picker_tab.is_some() {
                                        self.dispatch_armory_action(ArmoryAction::ClosePicker);
                                    } else {
                                        self.dispatch_armory_action(ArmoryAction::BackToMenu);
                                    }
                                }
                                KeyCode::KeyA => {
                                    self.dispatch_armory_action(ArmoryAction::BackToMenu);
                                }
                                _ => {}
                            }
                            return;
                        }
                        if self.renderer.menu.screen != MenuScreen::InGame {
                            let mut quit_req = false;
                            match self.renderer.menu.screen {
                                MenuScreen::Title => match code {
                                    KeyCode::ArrowUp | KeyCode::KeyW => {
                                        self.renderer.menu.title_focus = self.renderer.menu.title_focus.saturating_sub(1);
                                        self.audio.play_ui(SfxId::UiSelect);
                                    }
                                    KeyCode::ArrowDown | KeyCode::KeyS => {
                                        self.renderer.menu.title_focus = (self.renderer.menu.title_focus + 1).min(6);
                                        self.audio.play_ui(SfxId::UiSelect);
                                    }
                                    KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                                        let act = match self.renderer.menu.title_focus {
                                            0 => MenuAction::OpenSkirmish(false),
                                            1 => MenuAction::OpenArmory(0),
                                            2 => MenuAction::OpenSkirmish(true),
                                            3 => MenuAction::GoScreen(MenuScreen::Replays),
                                            4 => MenuAction::GoScreen(MenuScreen::FieldManual),
                                            5 => MenuAction::GoScreen(MenuScreen::Options),
                                            _ => MenuAction::QuitApp,
                                        };
                                        self.dispatch_menu_action(act, 0, &mut quit_req);
                                    }
                                    KeyCode::KeyA => self.dispatch_menu_action(MenuAction::OpenArmory(0), 0, &mut quit_req),
                                    #[cfg(not(target_arch = "wasm32"))]
                                    KeyCode::Escape => quit_req = true,
                                    _ => {}
                                },
                                MenuScreen::SkirmishSetup => match code {
                                    KeyCode::KeyA => self.dispatch_menu_action(MenuAction::OpenArmory(0), 0, &mut quit_req),
                                    KeyCode::Digit1 => self.dispatch_menu_action(MenuAction::SetSkirmishStep(SkirmishStep::Theater), 0, &mut quit_req),
                                    KeyCode::Digit2 => self.dispatch_menu_action(MenuAction::SetSkirmishStep(SkirmishStep::Battlegroups), 0, &mut quit_req),
                                    KeyCode::Digit3 => self.dispatch_menu_action(MenuAction::SetSkirmishStep(SkirmishStep::CommandAi), 0, &mut quit_req),
                                    KeyCode::Space | KeyCode::Enter | KeyCode::NumpadEnter => {
                                        self.dispatch_menu_action(MenuAction::LaunchSkirmish, 0, &mut quit_req);
                                    }
                                    KeyCode::Escape => self.dispatch_menu_action(MenuAction::GoScreen(MenuScreen::Title), 0, &mut quit_req),
                                    _ => {}
                                },
                                MenuScreen::Paused => match code {
                                    KeyCode::Escape => self.dispatch_menu_action(MenuAction::ResumeGame, 0, &mut quit_req),
                                    _ => {}
                                },
                                MenuScreen::EndGame => match code {
                                    KeyCode::Enter | KeyCode::NumpadEnter => self.rematch_current(),
                                    KeyCode::KeyR => self.dispatch_menu_action(MenuAction::WatchReplay, 0, &mut quit_req),
                                    KeyCode::Escape => self.dispatch_menu_action(MenuAction::QuitToTitle, 0, &mut quit_req),
                                    _ => {}
                                },
                                _ => {
                                    if code == KeyCode::Escape {
                                        self.dispatch_menu_action(MenuAction::GoBack, 0, &mut quit_req);
                                    }
                                }
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            if quit_req {
                                event_loop.exit();
                            }
                            return;
                        }
                        let digit_slot = match code {
                            KeyCode::Digit1 => Some(0usize),
                            KeyCode::Digit2 => Some(1),
                            KeyCode::Digit3 => Some(2),
                            KeyCode::Digit4 => Some(3),
                            KeyCode::Digit5 => Some(4),
                            KeyCode::Digit6 => Some(5),
                            KeyCode::Digit7 => Some(6),
                            KeyCode::Digit8 => Some(7),
                            KeyCode::Digit9 => Some(8),
                            KeyCode::Digit0 => Some(9),
                            _ => None,
                        };
                        if let Some(slot) = digit_slot {
                            if self.is_alt_held() {
                                let lay = self.renderer.layout;
                                if slot < lay.callin_card_cnt {
                                    self.prime_spawn_card(lay.callin_card_rects[slot].1);
                                } else if self.session.state.deck_card_cnt[0] == 0 {
                                    self.prime_spawn_unit(slot as u8);
                                }
                            } else if self.is_ctrl_held() {
                                self.assign_control_group(slot, false);
                            } else if self.is_shift_held() {
                                self.assign_control_group(slot, true);
                            } else {
                                self.select_control_group(slot);
                            }
                            return;
                        }
                        if code == KeyCode::Minus && self.is_alt_held() {
                            self.prime_spawn_unit(UTYPE_APC);
                            return;
                        }
                        let fn_tab = match code {
                            KeyCode::F1 => Some(TAB_LOG),
                            KeyCode::F2 => Some(TAB_INF),
                            KeyCode::F3 => Some(TAB_REC),
                            KeyCode::F4 => Some(TAB_ARM),
                            KeyCode::F5 => Some(TAB_ART),
                            KeyCode::F6 => Some(TAB_AA),
                            KeyCode::F7 => Some(TAB_VTL),
                            _ => None,
                        };
                        if let Some(tab) = fn_tab {
                            self.renderer.active_deck_tab = tab;
                            self.audio.play_ui(SfxId::UiSelect);
                            return;
                        }
                        match code {
                            KeyCode::Space => {
                                if self.session.state.phase == PHASE_DEPLOY {
                                    self.session.enqueue_command(Command::launch_battle());
                                    self.audio.play_ui(SfxId::UiSpawn);
                                    self.renderer.toast("BATTLE LAUNCHED! CAPTURE SECTORS W/ COMMAND CVS!", 160);
                                } else {
                                    self.paused = !self.paused;
                                }
                            }
                            KeyCode::Home => self.renderer.glide_camera_to_world(WORLD_W_PX / 2, WORLD_H_PX / 2),
                            KeyCode::KeyC => self.renderer.show_los_tool = true,
                            KeyCode::KeyF => {
                                if self.session.mode == SessionMode::Replay || self.session.state.blue_ai == 1 {
                                    self.renderer.fog_of_war = !self.renderer.fog_of_war;
                                }
                            }
                            KeyCode::KeyH if !event.repeat => {
                                self.trigger_action(ActionId::StealthToggle);
                            }
                            KeyCode::KeyR => {
                                if !self.is_shift_held() && self.trigger_action(ActionId::RadarToggle) {
                                    // Handled: toggled selected Radar AA units!
                                } else {
                                    self.renderer.rain_fx = !self.renderer.rain_fx;
                                    self.renderer.toast(if self.renderer.rain_fx { "ACID RAIN: ON" } else { "ACID RAIN: OFF" }, 90);
                                }
                            }
                            KeyCode::KeyB => {
                                self.trigger_action(if self.is_shift_held() { ActionId::FirePosSmoke } else { ActionId::FirePosHe });
                            }
                            KeyCode::KeyM => {
                                if self.is_shift_held() {
                                    let muted = self.audio.toggle_mute();
                                    self.renderer.toast(if muted { "AUDIO MUTED" } else { "AUDIO ACTIVE" }, 100);
                                } else {
                                    let on = self.audio.toggle_music();
                                    let title = self.audio.active_music_track().display_title();
                                    self.renderer.toast(
                                        if on { format!("MUSIC ON // {title}") } else { "MUSIC: OFF".to_string() },
                                        110,
                                    );
                                }
                            }
                            KeyCode::KeyT => self.cycle_formation(),
                            KeyCode::KeyZ if !event.repeat => {
                                self.z_used_while_held = false;
                                self.trigger_action(ActionId::ReverseToggle);
                            }
                            KeyCode::KeyQ => { self.trigger_action(ActionId::AttackMove); }
                            KeyCode::KeyJ => { self.trigger_action(ActionId::Jetpack); }
                            KeyCode::KeyP => {
                                let s = &*self.session.state;
                                let act = if self.selected.iter().any(|&u| s.u_team[u] == 0 && unit_supports_action(s, u, ActionId::Burrow)) {
                                    ActionId::Burrow
                                } else if (0..MAX_UNITS).any(|i| {
                                    s.u_active[i] != 0
                                        && s.u_team[i] == 0
                                        && s.u_state[i] != STATE_EMBARKED
                                        && unit_supports_action(s, i, ActionId::Phase)
                                }) {
                                    ActionId::Phase
                                } else {
                                    ActionId::Burrow
                                };
                                self.trigger_action(act);
                            }
                            KeyCode::KeyN => { self.trigger_action(ActionId::Burrow); }
                            KeyCode::KeyG => { self.trigger_action(ActionId::Smoke); }
                            KeyCode::KeyL => { self.trigger_action(ActionId::Board); }
                            KeyCode::KeyY => { self.trigger_action(ActionId::UnloadAt); }
                            KeyCode::KeyE => { self.trigger_action(ActionId::Evacuate); }
                            KeyCode::KeyU => { self.trigger_action(ActionId::UnloadNow); }
                            KeyCode::KeyX => { self.trigger_action(ActionId::Stop); }
                            KeyCode::Escape => {
                                if self.rmb_drag.is_some() {
                                    self.rmb_drag = None;
                                    self.renderer.rmb_drag_preview = None;
                                } else if self.renderer.ability_mode != AbilityMode::None {
                                    self.renderer.ability_mode = AbilityMode::None;
                                } else if self.renderer.reverse_move_mode {
                                    self.renderer.reverse_move_mode = false;
                                } else {
                                    self.renderer.menu.open_screen(MenuScreen::Paused);
                                    self.paused = true;
                                }
                            }
                            _ => {}
                        }
                    } else {
                        self.keys.remove(&code);
                        if code == KeyCode::KeyC { self.renderer.show_los_tool = false; }
                        if code == KeyCode::KeyZ && self.z_used_while_held {
                            self.renderer.reverse_move_mode = false;
                            self.z_used_while_held = false;
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.step_and_present();
                #[cfg(target_arch = "wasm32")]
                if let Some(win) = &self.window {
                    win.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Adaptive frame-budget pacing: crisp 60 FPS during active play, calm 30 FPS while paused/menus open!
            // Eliminates 100-125 FPS unbounded software blitting CPU burn (~50%+ CPU savings on laptops/desktops!).
            let modal_idle = self.paused
                || self.renderer.show_launch_menu
                || self.renderer.show_armory
                || self.renderer.show_video_menu
                || self.renderer.show_keys_overlay
                || self.is_endgame_overlay_open();
            let target_frame = if modal_idle {
                Duration::from_micros(33_333) // 30 FPS idle
            } else {
                Duration::from_micros(16_667) // 60 FPS live
            };
            let elapsed = self.last_frame.elapsed();
            if let Some(rem) = target_frame.checked_sub(elapsed) {
                std::thread::sleep(rem);
            }
            if let Some(win) = &self.window {
                win.request_redraw();
            }
        }
    }
}
