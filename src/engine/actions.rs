// ============================================================================
// NEON ORDER — First-Class Data-Driven Unit Action System
// Single Source of Truth for Active Unit Specials, Toggles, Indirect Fire,
// Transport/Building Commands, HUD Action Pills, Targeting Reticles, Keybind
// Overlays, Replay Commands (`CMD_ACTION`), and AI Action Invocation.
// ============================================================================

use std::collections::BTreeSet;

use crate::engine::factions::UNIT_DEFS;
use crate::engine::state::SimState;
use crate::engine::types::{
    FLAG_RADAR_OFF, MAX_ACTION_SLOTS, MAX_UNITS, STATE_EMBARKED, STATE_GARRISONED, SpecialKind,
    TRAIT_INDIRECT_ARTY, TRAIT_RADAR_AA, UnitDef,
};

/// Canonical ID for every active unit action & tactical order across all factions.
/// Packed directly into `Command::unit_type` on `CMD_ACTION` (`NOR4` replay compatible).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionId {
    Jetpack = 1,
    Phase = 2,
    Burrow = 3,
    Smoke = 4,
    RadarToggle = 5,
    FirePosHe = 6,
    FirePosSmoke = 7,
    StealthToggle = 8,
    UnloadNow = 9,
    UnloadAt = 10,
    Board = 11,
    Evacuate = 12,
    AttackMove = 13,
    ReverseToggle = 14,
    Stop = 15,
}

impl ActionId {
    #[inline]
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Jetpack),
            2 => Some(Self::Phase),
            3 => Some(Self::Burrow),
            4 => Some(Self::Smoke),
            5 => Some(Self::RadarToggle),
            6 => Some(Self::FirePosHe),
            7 => Some(Self::FirePosSmoke),
            8 => Some(Self::StealthToggle),
            9 => Some(Self::UnloadNow),
            10 => Some(Self::UnloadAt),
            11 => Some(Self::Board),
            12 => Some(Self::Evacuate),
            13 => Some(Self::AttackMove),
            14 => Some(Self::ReverseToggle),
            15 => Some(Self::Stop),
            _ => None,
        }
    }

    /// Map a legacy `SpecialKind` to its active `ActionId` (if it is an activated ability).
    #[inline]
    pub fn from_special_kind(kind: SpecialKind) -> Option<Self> {
        match kind {
            SpecialKind::Jetpack => Some(Self::Jetpack),
            SpecialKind::Phase => Some(Self::Phase),
            SpecialKind::Subterranean => Some(Self::Burrow),
            SpecialKind::Smoke => Some(Self::Smoke),
            _ => None,
        }
    }

    #[inline]
    pub fn is_active_special(self) -> bool {
        matches!(self, Self::Jetpack | Self::Phase | Self::Burrow | Self::Smoke)
    }
}

/// Targeting contract for an `ActionDef`, consumed uniformly by cursor reticles,
/// world-space range rings, hover cues, and human click dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetMode {
    Instant,
    Toggle,
    GroundPoint { reticle_radius: i32, allow_self_shift: bool },
    SoilPoint { reticle_radius: i32 },
    BldgOrPoint { reticle_radius: i32 },
    FriendlyTransport { reticle_radius: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionCategory {
    ActiveSpecial,
    CombatToggle,
    IndirectFire,
    TransportBldg,
    BaseOrder,
}

/// Static declarative metadata for every first-class unit action.
#[derive(Clone, Copy, Debug)]
pub struct ActionDef {
    pub id: ActionId,
    pub category: ActionCategory,
    pub hotkey_tag: &'static str,
    pub short_key: &'static str,
    pub label: &'static str,
    pub cursor_label: &'static str,
    pub targeting: TargetMode,
    pub fg_rgb: u32,
    pub bg_rgb: u32,
    pub bg_hov_rgb: u32,
    pub border_rgb: u32,
    pub priority: u8,
    pub uses_special_range: bool,
}

pub const ACTION_DEFS: [ActionDef; 15] = [
    ActionDef {
        id: ActionId::Jetpack,
        category: ActionCategory::ActiveSpecial,
        hotkey_tag: "[J]",
        short_key: "J:JET",
        label: "JETPACK",
        cursor_label: "JETPACK LEAP [LMB]",
        targeting: TargetMode::GroundPoint { reticle_radius: 16, allow_self_shift: false },
        fg_rgb: 0xfb923c,
        bg_rgb: 0x261408,
        bg_hov_rgb: 0x3f210c,
        border_rgb: 0xf97316,
        priority: 10,
        uses_special_range: true,
    },
    ActionDef {
        id: ActionId::Phase,
        category: ActionCategory::ActiveSpecial,
        hotkey_tag: "[P]",
        short_key: "P:PHS",
        label: "PHASE",
        cursor_label: "PHASE BLINK [LMB]",
        targeting: TargetMode::GroundPoint { reticle_radius: 16, allow_self_shift: false },
        fg_rgb: 0x22d3ee,
        bg_rgb: 0x092230,
        bg_hov_rgb: 0x11384d,
        border_rgb: 0x06b6d4,
        priority: 11,
        uses_special_range: true,
    },
    ActionDef {
        id: ActionId::Burrow,
        category: ActionCategory::ActiveSpecial,
        hotkey_tag: "[N/P]",
        short_key: "N/P:DRL",
        label: "BURROW",
        cursor_label: "MOLE BURROW TO SOIL [LMB]",
        targeting: TargetMode::SoilPoint { reticle_radius: 22 },
        fg_rgb: 0xf59e0b,
        bg_rgb: 0x291a06,
        bg_hov_rgb: 0x422a0a,
        border_rgb: 0xd97706,
        priority: 12,
        uses_special_range: true,
    },
    ActionDef {
        id: ActionId::Smoke,
        category: ActionCategory::ActiveSpecial,
        hotkey_tag: "[G]",
        short_key: "G:SMK",
        label: "SMOKE",
        cursor_label: "POP SMOKE [LMB | SH+G:SELF]",
        targeting: TargetMode::GroundPoint { reticle_radius: 58, allow_self_shift: true },
        fg_rgb: 0xe2e8f0,
        bg_rgb: 0x151e2c,
        bg_hov_rgb: 0x243347,
        border_rgb: 0x94a3b8,
        priority: 13,
        uses_special_range: true,
    },
    ActionDef {
        id: ActionId::RadarToggle,
        category: ActionCategory::CombatToggle,
        hotkey_tag: "[R]",
        short_key: "R:RDR",
        label: "RADAR",
        cursor_label: "TOGGLE RADAR AA",
        targeting: TargetMode::Toggle,
        fg_rgb: 0x22d3ee,
        bg_rgb: 0x0b2a38,
        bg_hov_rgb: 0x16384a,
        border_rgb: 0x22d3ee,
        priority: 20,
        uses_special_range: false,
    },
    ActionDef {
        id: ActionId::FirePosHe,
        category: ActionCategory::IndirectFire,
        hotkey_tag: "[B]",
        short_key: "B:ART",
        label: "FIRE POS",
        cursor_label: "ARTY HE FIRE POS [LMB]",
        targeting: TargetMode::GroundPoint { reticle_radius: 46, allow_self_shift: false },
        fg_rgb: 0xf97316,
        bg_rgb: 0x1c1008,
        bg_hov_rgb: 0x331b08,
        border_rgb: 0xf97316,
        priority: 25,
        uses_special_range: false,
    },
    ActionDef {
        id: ActionId::FirePosSmoke,
        category: ActionCategory::IndirectFire,
        hotkey_tag: "[SH+B]",
        short_key: "SH+B:SMK",
        label: "SMOKE",
        cursor_label: "ARTY SMOKE BARRAGE [LMB]",
        targeting: TargetMode::GroundPoint { reticle_radius: 52, allow_self_shift: false },
        fg_rgb: 0xcbd5e1,
        bg_rgb: 0x0f172a,
        bg_hov_rgb: 0x1e293b,
        border_rgb: 0x67e8f9,
        priority: 26,
        uses_special_range: false,
    },
    ActionDef {
        id: ActionId::StealthToggle,
        category: ActionCategory::CombatToggle,
        hotkey_tag: "[H]",
        short_key: "H:STL",
        label: "STEALTH",
        cursor_label: "TOGGLE STEALTH",
        targeting: TargetMode::Toggle,
        fg_rgb: 0x94a3b8,
        bg_rgb: 0x111827,
        bg_hov_rgb: 0x311859,
        border_rgb: 0x475569,
        priority: 30,
        uses_special_range: false,
    },
    ActionDef {
        id: ActionId::UnloadNow,
        category: ActionCategory::TransportBldg,
        hotkey_tag: "[U]",
        short_key: "U:DROP",
        label: "DROP",
        cursor_label: "UNLOAD NOW",
        targeting: TargetMode::Instant,
        fg_rgb: 0x34d399,
        bg_rgb: 0x09241b,
        bg_hov_rgb: 0x113d2e,
        border_rgb: 0x10b981,
        priority: 40,
        uses_special_range: false,
    },
    ActionDef {
        id: ActionId::UnloadAt,
        category: ActionCategory::TransportBldg,
        hotkey_tag: "[Y]",
        short_key: "Y:AT",
        label: "DROP-AT",
        cursor_label: "UNLOAD AT POSITION [LMB]",
        targeting: TargetMode::BldgOrPoint { reticle_radius: 18 },
        fg_rgb: 0x34d399,
        bg_rgb: 0x09241b,
        bg_hov_rgb: 0x113d2e,
        border_rgb: 0x10b981,
        priority: 41,
        uses_special_range: false,
    },
    ActionDef {
        id: ActionId::Board,
        category: ActionCategory::TransportBldg,
        hotkey_tag: "[L]",
        short_key: "L:BRD",
        label: "BOARD",
        cursor_label: "BOARD TRANSPORT (IFV/APC)",
        targeting: TargetMode::FriendlyTransport { reticle_radius: 18 },
        fg_rgb: 0x4ade80,
        bg_rgb: 0x0a2117,
        bg_hov_rgb: 0x123827,
        border_rgb: 0x22c55e,
        priority: 42,
        uses_special_range: false,
    },
    ActionDef {
        id: ActionId::Evacuate,
        category: ActionCategory::TransportBldg,
        hotkey_tag: "[E]",
        short_key: "E:EVAC",
        label: "EVAC",
        cursor_label: "EVACUATE BUILDING",
        targeting: TargetMode::Instant,
        fg_rgb: 0xfacc15,
        bg_rgb: 0x261f08,
        bg_hov_rgb: 0x3b300c,
        border_rgb: 0xeab308,
        priority: 43,
        uses_special_range: false,
    },
    ActionDef {
        id: ActionId::AttackMove,
        category: ActionCategory::BaseOrder,
        hotkey_tag: "[Q]",
        short_key: "Q:ATK",
        label: "ATK",
        cursor_label: "ATTACK-MOVE [LMB]",
        targeting: TargetMode::GroundPoint { reticle_radius: 14, allow_self_shift: false },
        fg_rgb: 0xfacc15,
        bg_rgb: 0x17181f,
        bg_hov_rgb: 0x2b2914,
        border_rgb: 0x64748b,
        priority: 50,
        uses_special_range: false,
    },
    ActionDef {
        id: ActionId::ReverseToggle,
        category: ActionCategory::BaseOrder,
        hotkey_tag: "[Z]",
        short_key: "Z:REV",
        label: "REV",
        cursor_label: "REVERSE MOVE",
        targeting: TargetMode::Toggle,
        fg_rgb: 0x38bdf8,
        bg_rgb: 0x111827,
        bg_hov_rgb: 0x162a3d,
        border_rgb: 0x475569,
        priority: 51,
        uses_special_range: false,
    },
    ActionDef {
        id: ActionId::Stop,
        category: ActionCategory::BaseOrder,
        hotkey_tag: "[X]",
        short_key: "X:STP",
        label: "STOP",
        cursor_label: "STOP UNITS",
        targeting: TargetMode::Instant,
        fg_rgb: 0xf87171,
        bg_rgb: 0x1f1215,
        bg_hov_rgb: 0x36191f,
        border_rgb: 0x7f1d1d,
        priority: 52,
        uses_special_range: false,
    },
];

/// Fast O(1) lookup for static metadata of any `ActionId`.
#[inline]
pub fn action_def(id: ActionId) -> &'static ActionDef {
    &ACTION_DEFS[(id as usize) - 1]
}

/// Active per-unit ability slot specification (`slot` indexes `SimState::u_act_cd[u][slot]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitActionSpec {
    pub action: ActionId,
    pub slot: u8,
    pub cd_ticks: i16,
    pub range_px: i32,
    pub energy: i16,
}

/// Return all active special ability slots (`0..MAX_ACTION_SLOTS`) for `def`.
/// Slot `0` maps the unit's primary active `SpecialKind`; slot `1` is ready for secondary
/// active abilities on multi-ability units (with independent cooldowns in `SimState::u_act_cd`).
#[inline]
pub fn unit_active_specials(def: &UnitDef) -> ([Option<UnitActionSpec>; MAX_ACTION_SLOTS], usize) {
    let mut out = [None; MAX_ACTION_SLOTS];
    let mut cnt = 0usize;
    if let Some(act) = ActionId::from_special_kind(def.special) {
        out[cnt] = Some(UnitActionSpec {
            action: act,
            slot: cnt as u8,
            cd_ticks: def.special_cd,
            range_px: def.special_range_px,
            energy: def.special_energy,
        });
        cnt += 1;
    }
    (out, cnt)
}

/// Look up a specific active special `ActionId` on `def` (returning its slot, cooldown, range, energy).
#[inline]
pub fn unit_action_spec(def: &UnitDef, id: ActionId) -> Option<UnitActionSpec> {
    let (specs, cnt) = unit_active_specials(def);
    for spec in specs.iter().take(cnt).flatten() {
        if spec.action == id {
            return Some(*spec);
        }
    }
    None
}

/// Check whether live unit `u` in `SimState` supports `id` (active special, toggle, indirect fire,
/// transport/building command, or base order).
pub fn unit_supports_action(s: &SimState, u: usize, id: ActionId) -> bool {
    if u >= MAX_UNITS || s.u_active[u] == 0 {
        return false;
    }
    let def = &UNIT_DEFS[s.u_type[u] as usize];
    match id {
        ActionId::Jetpack | ActionId::Phase | ActionId::Burrow | ActionId::Smoke => {
            unit_action_spec(def, id).is_some()
        }
        ActionId::RadarToggle => (def.traits & TRAIT_RADAR_AA) != 0,
        ActionId::FirePosHe | ActionId::FirePosSmoke => (def.traits & TRAIT_INDIRECT_ARTY) != 0,
        ActionId::StealthToggle => !def.is_air,
        ActionId::UnloadNow => def.transport_cap > 0 && s.u_passenger_cnt[u] > 0,
        ActionId::UnloadAt => def.transport_cap > 0,
        ActionId::Board => {
            (def.transport_cap > 0 && s.u_passenger_cnt[u] < def.transport_cap)
                || (def.can_garrison && !matches!(s.u_state[u], STATE_GARRISONED | STATE_EMBARKED))
        }
        ActionId::Evacuate => s.u_garrison_bldg[u] >= 0,
        ActionId::AttackMove | ActionId::ReverseToggle | ActionId::Stop => true,
    }
}

/// Dynamic, ready-to-render representation of one available action for the current unit selection.
#[derive(Clone, Debug)]
pub struct ResolvedAction {
    pub id: ActionId,
    pub category: ActionCategory,
    pub pill_label: String,
    pub inspector_label: String,
    pub short_key: &'static str,
    pub ready: bool,
    pub active_or_armed: bool,
    pub fg_rgb: u32,
    pub bg_rgb: u32,
    pub bg_hov_rgb: u32,
    pub border_rgb: u32,
}

/// Single per-frame selection resolver shared by:
///  - Floating Tactical Action Pill Bar (`draw_platoon_strip`),
///  - Selected-Unit Inspector Panel (`draw_hud` Box 1),
///  - Context Keyboard Reference (`draw_hud` Box 3), and
///  - Automated UI & competency tests!
pub fn resolve_selection_actions(
    s: &SimState,
    selected: &BTreeSet<usize>,
    team: u8,
    armed: Option<ActionId>,
    reverse_mode: bool,
) -> Vec<ResolvedAction> {
    let mut out = Vec::with_capacity(14);
    let mut sel_cnt = 0usize;
    let mut has_loaded_trn = false;
    let mut has_any_trn = false;
    let mut has_boardable_inf = false;
    let mut has_garrisoned = false;
    let mut stealth_total = 0usize;
    let mut stealth_on = 0usize;
    let mut radar_total = 0usize;
    let mut radar_on = 0usize;
    let mut has_arty = false;
    let mut arty_firing = false;

    // Active special accumulators indexed by 0=Jetpack, 1=Phase, 2=Burrow, 3=Smoke
    let mut sp_cnt = [0usize; 4];
    let mut sp_ready = [0usize; 4];
    let mut sp_min_cd = [i32::MAX; 4];
    let mut sub_burrowed = 0usize;

    for &u in selected {
        if u >= MAX_UNITS || s.u_active[u] == 0 || s.u_team[u] != team {
            continue;
        }
        sel_cnt += 1;
        let def = &UNIT_DEFS[s.u_type[u] as usize];
        let (specs, n_sp) = unit_active_specials(def);
        for spec in specs.iter().take(n_sp).flatten() {
            let idx = (spec.action as usize) - 1;
            if idx < 4 {
                let cd = s.action_cd(u, spec.slot) as i32;
                let has_en = s.u_energy[u] >= spec.energy;
                sp_cnt[idx] += 1;
                if cd == 0 && has_en {
                    sp_ready[idx] += 1;
                }
                sp_min_cd[idx] = sp_min_cd[idx].min(cd);
                if spec.action == ActionId::Burrow && s.u_sub_depth[u] > 0 {
                    sub_burrowed += 1;
                }
            }
        }
        if !def.is_air {
            stealth_total += 1;
            if s.u_stealth_mode[u] != 0 {
                stealth_on += 1;
            }
        }
        if (def.traits & TRAIT_RADAR_AA) != 0 {
            radar_total += 1;
            if s.u_radar_off[u] == 0 && (s.u_order_flags[u] & FLAG_RADAR_OFF) == 0 {
                radar_on += 1;
            }
        }
        if (def.traits & TRAIT_INDIRECT_ARTY) != 0 {
            has_arty = true;
            if s.u_fire_pos_active[u] != 0 {
                arty_firing = true;
            }
        }
        if def.transport_cap > 0 {
            has_any_trn = true;
            if s.u_passenger_cnt[u] > 0 {
                has_loaded_trn = true;
            }
        }
        if def.can_garrison && !matches!(s.u_state[u], STATE_GARRISONED | STATE_EMBARKED) {
            has_boardable_inf = true;
        }
        if s.u_garrison_bldg[u] >= 0 {
            has_garrisoned = true;
        }
    }

    if sel_cnt == 0 {
        return out;
    }

    // 1. Active Specials (Priority 10..13)
    for (idx, act) in [ActionId::Jetpack, ActionId::Phase, ActionId::Burrow, ActionId::Smoke].into_iter().enumerate() {
        if sp_cnt[idx] == 0 {
            continue;
        }
        let ad = action_def(act);
        let is_armed = armed == Some(act);
        let cd_secs = (sp_min_cd[idx].max(0) + 19) / 20;
        let (pill_label, inspector_label, ready, active) = match act {
            ActionId::Burrow => {
                if sub_burrowed > 0 {
                    (
                        format!("{} SURFACE", ad.hotkey_tag),
                        format!("{} BURROWED -> PRESS TO SURFACE!", ad.hotkey_tag),
                        true,
                        true,
                    )
                } else if is_armed {
                    (
                        format!("{} BURROW: LMB", ad.hotkey_tag),
                        format!("{} CLICK OPEN SOIL TO BURROW", ad.hotkey_tag),
                        true,
                        true,
                    )
                } else if sp_ready[idx] > 0 {
                    (
                        format!("{} BURROW", ad.hotkey_tag),
                        format!("{} SUB-DRILL BURROW READY", ad.hotkey_tag),
                        true,
                        false,
                    )
                } else {
                    (
                        format!("[N] DRILL {}S", cd_secs),
                        format!("{} BURROW CD:{}S", ad.hotkey_tag, cd_secs),
                        false,
                        false,
                    )
                }
            }
            ActionId::Smoke => {
                if is_armed {
                    (
                        format!("{} SMOKE: LMB", ad.hotkey_tag),
                        format!("{} CLICK TARGET OR SH+G SELF", ad.hotkey_tag),
                        true,
                        true,
                    )
                } else if sp_ready[idx] > 0 {
                    (
                        format!("{} SMOKE", ad.hotkey_tag),
                        format!("{} POP SMOKE (SH+G SELF)", ad.hotkey_tag),
                        true,
                        false,
                    )
                } else {
                    (
                        format!("[G] SMK {}S", cd_secs),
                        format!("{} SMOKE CD:{}S", ad.hotkey_tag, cd_secs),
                        false,
                        false,
                    )
                }
            }
            ActionId::Jetpack => {
                if is_armed {
                    (format!("{} JETPACK: LMB", ad.hotkey_tag), "[J] JETPACK LEAP [LMB]".to_string(), true, true)
                } else if sp_ready[idx] > 0 {
                    (format!("{} JETPACK", ad.hotkey_tag), "[J] JETPACK LEAP READY [LMB]".to_string(), true, false)
                } else {
                    (format!("[J] JET {}S", cd_secs), format!("[J] JETPACK CD:{}S", cd_secs), false, false)
                }
            }
            _ => {
                // Phase
                if is_armed {
                    (format!("{} PHASE: LMB", ad.hotkey_tag), "[P] PHASE BLINK [LMB]".to_string(), true, true)
                } else if sp_ready[idx] > 0 {
                    (format!("{} PHASE", ad.hotkey_tag), "[P] PHASE BLINK READY [LMB]".to_string(), true, false)
                } else {
                    (format!("[P] PHS {}S", cd_secs), format!("[P] PHASE BLINK CD:{}S", cd_secs), false, false)
                }
            }
        };
        out.push(ResolvedAction {
            id: act,
            category: ad.category,
            pill_label,
            inspector_label,
            short_key: ad.short_key,
            ready,
            active_or_armed: active,
            fg_rgb: ad.fg_rgb,
            bg_rgb: ad.bg_rgb,
            bg_hov_rgb: ad.bg_hov_rgb,
            border_rgb: ad.border_rgb,
        });
    }

    // 2. Radar AA Toggle
    if radar_total > 0 {
        let ad = action_def(ActionId::RadarToggle);
        let is_on = radar_on > 0;
        out.push(ResolvedAction {
            id: ActionId::RadarToggle,
            category: ad.category,
            pill_label: if is_on { "[R] RADAR: ON".to_string() } else { "[R] RADAR: OFF".to_string() },
            inspector_label: if is_on { "[R] RADAR: ON (SEAD VULN)".to_string() } else { "[R] RADAR: OFF (SEAD SAFE)".to_string() },
            short_key: ad.short_key,
            ready: true,
            active_or_armed: false,
            fg_rgb: if is_on { 0x22d3ee } else { 0xf59e0b },
            bg_rgb: if is_on { 0x0b2a38 } else { 0x281c08 },
            bg_hov_rgb: if is_on { 0x16384a } else { 0x3b290b },
            border_rgb: if is_on { 0x22d3ee } else { 0xf59e0b },
        });
    }

    // 3. Indirect Artillery Fire Position (HE + Smoke)
    if has_arty {
        let ad_he = action_def(ActionId::FirePosHe);
        let he_armed = armed == Some(ActionId::FirePosHe);
        out.push(ResolvedAction {
            id: ActionId::FirePosHe,
            category: ad_he.category,
            pill_label: if arty_firing { "[B] FIRING POS".to_string() } else { "[B] FIRE POS".to_string() },
            inspector_label: if arty_firing { "[B] BARRAGE ACTIVE | [X] STOP".to_string() } else { "[B] FIRE POS | [SH+B] SMOKE".to_string() },
            short_key: ad_he.short_key,
            ready: true,
            active_or_armed: he_armed || arty_firing,
            fg_rgb: ad_he.fg_rgb,
            bg_rgb: ad_he.bg_rgb,
            bg_hov_rgb: ad_he.bg_hov_rgb,
            border_rgb: ad_he.border_rgb,
        });
        let ad_smk = action_def(ActionId::FirePosSmoke);
        out.push(ResolvedAction {
            id: ActionId::FirePosSmoke,
            category: ad_smk.category,
            pill_label: "[SH+B] SMOKE".to_string(),
            inspector_label: "[SH+B] SMOKE BARRAGE".to_string(),
            short_key: ad_smk.short_key,
            ready: true,
            active_or_armed: armed == Some(ActionId::FirePosSmoke),
            fg_rgb: ad_smk.fg_rgb,
            bg_rgb: ad_smk.bg_rgb,
            bg_hov_rgb: ad_smk.bg_hov_rgb,
            border_rgb: ad_smk.border_rgb,
        });
    }

    // 4. Stealth Mode Toggle (all ground units)
    if stealth_total > 0 {
        let ad = action_def(ActionId::StealthToggle);
        let is_on = stealth_on > 0;
        out.push(ResolvedAction {
            id: ActionId::StealthToggle,
            category: ad.category,
            pill_label: if is_on { "[H] STEALTH: ON".to_string() } else { "[H] STEALTH: OFF".to_string() },
            inspector_label: if is_on { "[H] STEALTH: HIDDEN (0 AOC)".to_string() } else { "[H] STEALTH: OFF".to_string() },
            short_key: ad.short_key,
            ready: true,
            active_or_armed: is_on,
            fg_rgb: if is_on { 0xc4b5fd } else { 0x94a3b8 },
            bg_rgb: if is_on { 0x241242 } else { 0x111827 },
            bg_hov_rgb: 0x311859,
            border_rgb: if is_on { 0xa78bfa } else { 0x475569 },
        });
    }

    // 5. Transport & Building Context Actions
    if has_loaded_trn {
        let adu = action_def(ActionId::UnloadNow);
        out.push(ResolvedAction {
            id: ActionId::UnloadNow,
            category: adu.category,
            pill_label: "[U] DROP".to_string(),
            inspector_label: "[U] UNLOAD NOW | [Y] DROP-AT".to_string(),
            short_key: adu.short_key,
            ready: true,
            active_or_armed: false,
            fg_rgb: adu.fg_rgb,
            bg_rgb: adu.bg_rgb,
            bg_hov_rgb: adu.bg_hov_rgb,
            border_rgb: adu.border_rgb,
        });
        let ady = action_def(ActionId::UnloadAt);
        out.push(ResolvedAction {
            id: ActionId::UnloadAt,
            category: ady.category,
            pill_label: "[Y] DROP-AT".to_string(),
            inspector_label: "[Y] UNLOAD AT POS / GARRISON".to_string(),
            short_key: ady.short_key,
            ready: true,
            active_or_armed: armed == Some(ActionId::UnloadAt),
            fg_rgb: ady.fg_rgb,
            bg_rgb: ady.bg_rgb,
            bg_hov_rgb: ady.bg_hov_rgb,
            border_rgb: ady.border_rgb,
        });
    } else if has_any_trn || has_boardable_inf {
        let adl = action_def(ActionId::Board);
        out.push(ResolvedAction {
            id: ActionId::Board,
            category: adl.category,
            pill_label: "[L] BOARD".to_string(),
            inspector_label: "[L] BOARD FRIENDLY APC/IFV".to_string(),
            short_key: adl.short_key,
            ready: true,
            active_or_armed: armed == Some(ActionId::Board),
            fg_rgb: adl.fg_rgb,
            bg_rgb: adl.bg_rgb,
            bg_hov_rgb: adl.bg_hov_rgb,
            border_rgb: adl.border_rgb,
        });
    }
    if has_garrisoned {
        let ade = action_def(ActionId::Evacuate);
        out.push(ResolvedAction {
            id: ActionId::Evacuate,
            category: ade.category,
            pill_label: "[E] EVAC".to_string(),
            inspector_label: "[E] EVACUATE BUILDING".to_string(),
            short_key: ade.short_key,
            ready: true,
            active_or_armed: false,
            fg_rgb: ade.fg_rgb,
            bg_rgb: ade.bg_rgb,
            bg_hov_rgb: ade.bg_hov_rgb,
            border_rgb: ade.border_rgb,
        });
    }

    // 6. Universal Base Tactical Orders
    let adq = action_def(ActionId::AttackMove);
    out.push(ResolvedAction {
        id: ActionId::AttackMove,
        category: adq.category,
        pill_label: "[Q] ATK".to_string(),
        inspector_label: "[Q] ATTACK-MOVE".to_string(),
        short_key: adq.short_key,
        ready: true,
        active_or_armed: armed == Some(ActionId::AttackMove),
        fg_rgb: adq.fg_rgb,
        bg_rgb: adq.bg_rgb,
        bg_hov_rgb: adq.bg_hov_rgb,
        border_rgb: adq.border_rgb,
    });
    let adz = action_def(ActionId::ReverseToggle);
    out.push(ResolvedAction {
        id: ActionId::ReverseToggle,
        category: adz.category,
        pill_label: "[Z] REV".to_string(),
        inspector_label: "[Z] REVERSE MOVE".to_string(),
        short_key: adz.short_key,
        ready: true,
        active_or_armed: reverse_mode,
        fg_rgb: adz.fg_rgb,
        bg_rgb: adz.bg_rgb,
        bg_hov_rgb: adz.bg_hov_rgb,
        border_rgb: adz.border_rgb,
    });
    let adx = action_def(ActionId::Stop);
    out.push(ResolvedAction {
        id: ActionId::Stop,
        category: adx.category,
        pill_label: "[X] STOP".to_string(),
        inspector_label: "[X] STOP".to_string(),
        short_key: adx.short_key,
        ready: true,
        active_or_armed: false,
        fg_rgb: adx.fg_rgb,
        bg_rgb: adx.bg_rgb,
        bg_hov_rgb: adx.bg_hov_rgb,
        border_rgb: adx.border_rgb,
    });

    out
}
