// ============================================================================
// NEON ORDER — Persistent User Settings & Replay Archive Catalog
//
// Zero-dependency key=value / JSON persistence:
//   - Native Desktop : `~/.config/neon-order/settings.json`
//                      `~/.config/neon-order/replays/*.nor` (+ `./neon_order_replay.nor`)
//   - Browser WASM   : `window.localStorage["neon_order_settings"]`
// ============================================================================

use std::path::PathBuf;

use crate::engine::deck::ArmyDeck;
use crate::engine::types::{NUM_AI_DIFFS, NUM_MAPS};

#[derive(Clone, Debug)]
pub struct UserSettings {
    // Display
    pub res_preset: u8,     // 0=AutoWindow, 1=1024x704, 2=1280x720, 3=1600x900, 4=1920x1080
    pub pixel_scale: u8,    // 0=Full, 1=Medium, 2=Retro
    pub fit_mode: u8,       // 0=AspectFit, 1=Integer
    pub fullscreen: bool,
    pub rain_fx: bool,
    pub zone_fill: bool,
    // Audio
    pub master_vol: f32,    // 0.0..=1.0
    pub music_vol: f32,     // 0.0..=1.0
    pub sfx_vol: f32,       // 0.0..=1.0
    pub rain_vol: f32,      // 0.0..=1.0
    pub music_enabled: bool,
    pub master_muted: bool,
    // Gameplay & Interface
    pub edge_pan: bool,
    pub cam_pan_speed: f32, // 0.5..=2.0
    pub zoom_speed: f32,    // 0.5..=2.0
    pub compact_hud: bool,
    pub show_deploy_guides: bool,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            res_preset: 0,
            pixel_scale: 0,
            fit_mode: 0,
            fullscreen: false,
            rain_fx: true,
            zone_fill: true,
            master_vol: 0.82,
            music_vol: 0.56,
            sfx_vol: 1.0,
            rain_vol: 0.85,
            music_enabled: true,
            master_muted: false,
            edge_pan: false,
            cam_pan_speed: 1.0,
            zoom_speed: 1.0,
            compact_hud: false,
            show_deploy_guides: true,
        }
    }
}

impl UserSettings {
    pub fn to_json(&self) -> String {
        format!(
            "{{\n  \"res_preset\": {},\n  \"pixel_scale\": {},\n  \"fit_mode\": {},\n  \"fullscreen\": {},\n  \"rain_fx\": {},\n  \"zone_fill\": {},\n  \"master_vol\": {:.3},\n  \"music_vol\": {:.3},\n  \"sfx_vol\": {:.3},\n  \"rain_vol\": {:.3},\n  \"music_enabled\": {},\n  \"master_muted\": {},\n  \"edge_pan\": {},\n  \"cam_pan_speed\": {:.3},\n  \"zoom_speed\": {:.3},\n  \"compact_hud\": {},\n  \"show_deploy_guides\": {}\n}}\n",
            self.res_preset,
            self.pixel_scale,
            self.fit_mode,
            self.fullscreen,
            self.rain_fx,
            self.zone_fill,
            self.master_vol,
            self.music_vol,
            self.sfx_vol,
            self.rain_vol,
            self.music_enabled,
            self.master_muted,
            self.edge_pan,
            self.cam_pan_speed,
            self.zoom_speed,
            self.compact_hud,
            self.show_deploy_guides,
        )
    }

    pub fn from_json(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let line = line.trim().trim_end_matches(',');
            let Some((k_raw, v_raw)) = line.split_once(':') else { continue };
            let k = k_raw.trim().trim_matches('"');
            let v = v_raw.trim().trim_matches('"');
            match k {
                "res_preset" => if let Ok(n) = v.parse::<u8>() { s.res_preset = n.min(4); },
                "pixel_scale" => if let Ok(n) = v.parse::<u8>() { s.pixel_scale = n.min(2); },
                "fit_mode" => if let Ok(n) = v.parse::<u8>() { s.fit_mode = n.min(1); },
                "fullscreen" => if let Ok(b) = v.parse::<bool>() { s.fullscreen = b; },
                "rain_fx" => if let Ok(b) = v.parse::<bool>() { s.rain_fx = b; },
                "zone_fill" => if let Ok(b) = v.parse::<bool>() { s.zone_fill = b; },
                "master_vol" => if let Ok(f) = v.parse::<f32>() { s.master_vol = f.clamp(0.0, 1.0); },
                "music_vol" => if let Ok(f) = v.parse::<f32>() { s.music_vol = f.clamp(0.0, 1.0); },
                "sfx_vol" => if let Ok(f) = v.parse::<f32>() { s.sfx_vol = f.clamp(0.0, 1.0); },
                "rain_vol" => if let Ok(f) = v.parse::<f32>() { s.rain_vol = f.clamp(0.0, 1.0); },
                "music_enabled" => if let Ok(b) = v.parse::<bool>() { s.music_enabled = b; },
                "master_muted" => if let Ok(b) = v.parse::<bool>() { s.master_muted = b; },
                "edge_pan" => if let Ok(b) = v.parse::<bool>() { s.edge_pan = b; },
                "cam_pan_speed" => if let Ok(f) = v.parse::<f32>() { s.cam_pan_speed = f.clamp(0.5, 2.0); },
                "zoom_speed" => if let Ok(f) = v.parse::<f32>() { s.zoom_speed = f.clamp(0.5, 2.0); },
                "compact_hud" => if let Ok(b) = v.parse::<bool>() { s.compact_hud = b; },
                "show_deploy_guides" => if let Ok(b) = v.parse::<bool>() { s.show_deploy_guides = b; },
                _ => {}
            }
        }
        s
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn config_path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("neon-order").join("settings.json")
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load() -> Self {
        let p = Self::config_path();
        if let Ok(txt) = std::fs::read_to_string(p) {
            Self::from_json(&txt)
        } else {
            Self::default()
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn save(&self) {
        let p = Self::config_path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, self.to_json());
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load() -> Self {
        let txt = web_sys::window()
            .and_then(|w| w.local_storage().ok().flatten())
            .and_then(|st| st.get_item("neon_order_settings").ok().flatten());
        txt.map(|t| Self::from_json(&t)).unwrap_or_default()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn save(&self) {
        if let Some(st) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
            let _ = st.set_item("neon_order_settings", &self.to_json());
        }
    }
}

// ============================================================================
// Deterministic Replay Archive Metadata Scanner (`.nor` NOR3/NOR4 files)
// ============================================================================

#[derive(Clone, Debug)]
pub struct ReplayEntry {
    pub title: String,
    pub path: Option<PathBuf>,
    pub map_id: i32,
    pub end_tick: i32,
    pub ai_difficulty: u8,
    pub blue_faction: u8,
    pub red_faction: u8,
    pub file_bytes: usize,
    pub is_memory_slot: bool,
}

pub fn parse_replay_header(bytes: &[u8], title: String, path: Option<PathBuf>, is_memory_slot: bool) -> Option<ReplayEntry> {
    if bytes.len() < 20 {
        return None;
    }
    let magic = &bytes[0..4];
    if magic != b"NOR4" && magic != b"NOR3" {
        return None;
    }
    let map_id = i32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]).rem_euclid(NUM_MAPS as i32);
    let end_tick = i32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]).max(0);
    let mut ai_difficulty = 1u8;
    let mut blue_faction = 0u8;
    let mut red_faction = 1u8;
    if magic == b"NOR4" && bytes.len() >= 25 {
        ai_difficulty = bytes[20].min((NUM_AI_DIFFS - 1) as u8);
        let blen = u16::from_le_bytes([bytes[21], bytes[22]]) as usize;
        let b_end = 23 + blen;
        if b_end + 2 <= bytes.len() {
            if let Ok(bs) = std::str::from_utf8(&bytes[23..b_end]) {
                if let Ok(dk) = ArmyDeck::decode_code(bs, "BLUE") {
                    blue_faction = dk.faction;
                }
            }
            let rlen = u16::from_le_bytes([bytes[b_end], bytes[b_end + 1]]) as usize;
            let r_end = b_end + 2 + rlen;
            if r_end <= bytes.len() {
                if let Ok(rs) = std::str::from_utf8(&bytes[b_end + 2..r_end]) {
                    if let Ok(dk) = ArmyDeck::decode_code(rs, "RED") {
                        red_faction = dk.faction;
                    }
                }
            }
        }
    }
    Some(ReplayEntry {
        title,
        path,
        map_id,
        end_tick,
        ai_difficulty,
        blue_faction,
        red_faction,
        file_bytes: bytes.len(),
        is_memory_slot,
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub fn replays_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("neon-order").join("replays")
}

#[cfg(not(target_arch = "wasm32"))]
pub fn scan_saved_replays() -> Vec<ReplayEntry> {
    let mut out = Vec::new();
    let mut candidates: Vec<(PathBuf, u64)> = Vec::new();

    // 1. Dedicated replays directory `~/.config/neon-order/replays/*.nor`
    let dir = replays_dir();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension().and_then(|e| e.to_str()) == Some("nor") {
                let mtime = ent.metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                candidates.push((p, mtime));
            }
        }
    }

    // 2. Legacy local `./neon_order_replay.nor`
    let legacy = PathBuf::from("neon_order_replay.nor");
    if legacy.exists() {
        let mtime = std::fs::metadata(&legacy)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        candidates.push((legacy, mtime));
    }

    candidates.sort_by(|a, b| b.1.cmp(&a.1));
    for (p, _) in candidates.into_iter().take(40) {
        if let Ok(bytes) = std::fs::read(&p) {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("REPLAY")
                .replace('_', " ")
                .to_uppercase();
            if let Some(entry) = parse_replay_header(&bytes, stem, Some(p), false) {
                out.push(entry);
            }
        }
    }
    out
}

#[cfg(target_arch = "wasm32")]
pub fn scan_saved_replays() -> Vec<ReplayEntry> {
    Vec::new()
}
