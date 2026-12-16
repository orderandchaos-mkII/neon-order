// ============================================================================
// NEON ORDER (Rust) — WebAssembly Browser Entry Point & JS Tactical Bridge
//
// Mounts the full deterministic NEON ORDER engine + procedural synthwave Web Audio
// + 2:1 isometric renderer onto `<canvas id="neon-canvas">` with zero external
// runtime assets, zero WebWorkers/COOP requirements, and live JS telemetry hooks.
// ============================================================================

#![cfg(target_arch = "wasm32")]

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use winit::event_loop::{ControlFlow, EventLoop};
use winit::platform::web::EventLoopExtWebSys;

use crate::app::App;

// Lock-free command slots polled once per frame by `App::step_and_present()`.
static WEB_REQ_MUTE: AtomicBool = AtomicBool::new(false);
static WEB_REQ_MUSIC: AtomicBool = AtomicBool::new(false);
static WEB_REQ_VIDEO: AtomicBool = AtomicBool::new(false);
static WEB_REQ_KEYS: AtomicBool = AtomicBool::new(false);
static WEB_REQ_SCALE: AtomicU8 = AtomicU8::new(0); // 0 = none, 1 = Full, 2 = Medium, 3 = Retro
static WEB_REQ_RESIZE_W: AtomicU32 = AtomicU32::new(0);
static WEB_REQ_RESIZE_H: AtomicU32 = AtomicU32::new(0);

#[wasm_bindgen(start)]
pub fn wasm_init() {
    console_error_panic_hook::set_once();
}

/// Install the deduplicated `NO3D` v1 3D sprite pack (`assets/unit_pack_3d.no3d`) before `launch_neon_order`.
#[wasm_bindgen]
pub fn web_load_unit_pack_3d(bytes: &[u8]) -> bool {
    crate::render::sprites::install_unit_pack_3d(bytes.to_vec())
}

/// Boot NEON ORDER inside the HTML `<canvas>` identified by `canvas_id`.
#[wasm_bindgen]
pub fn launch_neon_order(canvas_id: &str) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("No browser window"))?;
    let document = window.document().ok_or_else(|| JsValue::from_str("No browser document"))?;
    let el = document
        .get_element_by_id(canvas_id)
        .ok_or_else(|| JsValue::from_str(&format!("Canvas '#{canvas_id}' not found")))?;
    let canvas: web_sys::HtmlCanvasElement = el
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .map_err(|_| JsValue::from_str("Target element is not an HTMLCanvasElement"))?;

    let init_w = (canvas.client_width().max(760)) as usize;
    let init_h = (canvas.client_height().max(520)) as usize;

    let event_loop = EventLoop::new()
        .map_err(|e| JsValue::from_str(&format!("Failed to create winit EventLoop: {e}")))?;
    // Use ControlFlow::Wait + request_redraw() per frame so browser rendering runs on
    // pure vsync-locked requestAnimationFrame (zero setTimeout(0) spin, zero bg CPU!).
    event_loop.set_control_flow(ControlFlow::Wait);

    let app = App::new_for_web(canvas, init_w, init_h);
    event_loop.spawn_app(app);
    Ok(())
}

/// Toggle master SFX/Music mute from the HTML command header.
#[wasm_bindgen]
pub fn web_toggle_mute() {
    WEB_REQ_MUTE.store(true, Ordering::Relaxed);
}

/// Toggle procedural industrial synthwave soundtrack from the HTML command header.
#[wasm_bindgen]
pub fn web_toggle_music() {
    WEB_REQ_MUSIC.store(true, Ordering::Relaxed);
}

/// Toggle in-game [VIDEO] resolution & pixel scale modal.
#[wasm_bindgen]
pub fn web_toggle_video() {
    WEB_REQ_VIDEO.store(true, Ordering::Relaxed);
}

/// Toggle in-game [KEYS] controls reference overlay.
#[wasm_bindgen]
pub fn web_toggle_keys() {
    WEB_REQ_KEYS.store(true, Ordering::Relaxed);
}

/// Set pixel scale preset from the HTML header (`0` = 1.0x Sharp, `1` = 0.75x Big UI, `2` = 0.5x Retro 2x).
#[wasm_bindgen]
pub fn web_set_pixel_scale(mode: u8) {
    WEB_REQ_SCALE.store(mode.min(2) + 1, Ordering::Relaxed);
}

/// Notify engine of container CSS size changes (ResizeObserver / fullscreen toggle).
#[wasm_bindgen]
pub fn web_notify_resize(css_w: u32, css_h: u32) {
    if css_w > 0 && css_h > 0 {
        WEB_REQ_RESIZE_W.store(css_w, Ordering::Relaxed);
        WEB_REQ_RESIZE_H.store(css_h, Ordering::Relaxed);
    }
}

pub(crate) fn take_mute_req() -> bool {
    WEB_REQ_MUTE.swap(false, Ordering::Relaxed)
}

pub(crate) fn take_music_req() -> bool {
    WEB_REQ_MUSIC.swap(false, Ordering::Relaxed)
}

pub(crate) fn take_video_req() -> bool {
    WEB_REQ_VIDEO.swap(false, Ordering::Relaxed)
}

pub(crate) fn take_keys_req() -> bool {
    WEB_REQ_KEYS.swap(false, Ordering::Relaxed)
}

pub(crate) fn take_scale_req() -> Option<u8> {
    let v = WEB_REQ_SCALE.swap(0, Ordering::Relaxed);
    if v == 0 { None } else { Some(v - 1) }
}

pub(crate) fn take_resize_req() -> Option<(usize, usize)> {
    let w = WEB_REQ_RESIZE_W.swap(0, Ordering::Relaxed);
    let h = WEB_REQ_RESIZE_H.swap(0, Ordering::Relaxed);
    if w > 0 && h > 0 {
        Some((w as usize, h as usize))
    } else {
        None
    }
}

/// Notify `window.__neonReady(fbW, fbH, backendLabel)` after the first presented frame.
pub(crate) fn notify_js_ready(fb_w: usize, fb_h: usize, audio_label: &str) {
    let Some(win) = web_sys::window() else { return };
    let Ok(val) = js_sys::Reflect::get(&win, &JsValue::from_str("__neonReady")) else { return };
    if let Some(func) = val.dyn_ref::<js_sys::Function>() {
        let _ = func.call3(
            &win,
            &JsValue::from_f64(fb_w as f64),
            &JsValue::from_f64(fb_h as f64),
            &JsValue::from_str(audio_label),
        );
    }
}

/// Push periodic telemetry to `window.__neonTelemetry(obj)` for the live HUD strip.
#[allow(clippy::too_many_arguments)]
pub(crate) fn notify_js_telemetry(
    fps: f32,
    render_ms: f32,
    fb_w: usize,
    fb_h: usize,
    muted: bool,
    music_on: bool,
    audio_unlocked: bool,
    phase_label: &str,
    units_alive: i32,
    pixel_scale_idx: u8,
) {
    let Some(win) = web_sys::window() else { return };
    let Ok(val) = js_sys::Reflect::get(&win, &JsValue::from_str("__neonTelemetry")) else { return };
    let Some(func) = val.dyn_ref::<js_sys::Function>() else { return };
    let obj = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("fps"), &JsValue::from_f64(fps as f64));
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("renderMs"), &JsValue::from_f64(render_ms as f64));
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("fbW"), &JsValue::from_f64(fb_w as f64));
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("fbH"), &JsValue::from_f64(fb_h as f64));
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("muted"), &JsValue::from_bool(muted));
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("musicOn"), &JsValue::from_bool(music_on));
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("audioUnlocked"), &JsValue::from_bool(audio_unlocked));
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("phase"), &JsValue::from_str(phase_label));
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("units"), &JsValue::from_f64(units_alive as f64));
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("pixelScale"), &JsValue::from_f64(pixel_scale_idx as f64));
    let _ = func.call1(&win, &obj);
}

/// Request browser fullscreen toggle via `window.__neonToggleFullscreen()`.
pub(crate) fn notify_js_toggle_fullscreen() {
    let Some(win) = web_sys::window() else { return };
    let Ok(val) = js_sys::Reflect::get(&win, &JsValue::from_str("__neonToggleFullscreen")) else { return };
    if let Some(func) = val.dyn_ref::<js_sys::Function>() {
        let _ = func.call0(&win);
    }
}
