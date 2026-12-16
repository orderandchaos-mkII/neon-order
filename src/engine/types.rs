// ============================================================================
// NEON ORDER (Rust) — WARNO-Proportioned Map Scale, Elevation, Roster & Rules
//
// Scale Upgrade (directly from WARNO Map Scale & Pacing Research):
//   - 128 x 80 tiles = 2,048 x 1,280 world px (3,328 x 1,760 isometric px,
//     ~3x3 native C&C/D.O.R.F. screens — 4.44x playable area!)
//   - 3-tier elevation heightmap (0 = Sunken Canal/Basin, 1 = Street, 2 = Ridge)
//   - WARNO Golden Optics Law: Walkers spot covered infantry at ~105px (inside
//     ambush range), while UAV/Snipers spot covered foes at 275-315px!
//   - 5 layered Conquest Sectors (+1 home, +1 north, +2 center hub, +1 south, +1 enemy)
//   - Paused Pre-Game Deployment Phase + Recon/Infiltrator Forward Deploy belts
//   - Fixed non-snowballing 180 REQ/min income + CV-only sector capture!
// ============================================================================

use crate::engine::math::FP_SHIFT;

pub const TICK_RATE: u32 = 20; // 20 Hz fixed simulation tick (50 ms)
pub const TILE_PX: i32 = 16;
pub const TILE_FP: i32 = TILE_PX << FP_SHIFT;

// Strategic 240x240 Square WARNO 3x3-Scale Battlefield (3,840 x 3,840 world px — 2.68x area!
// Projects to a true 2:1 widescreen landscape isometric diamond filling 16:9 displays!)
pub const MAP_W: usize = 240; // 240 * 16 = 3840 world px
pub const MAP_H: usize = 240; // 240 * 16 = 3840 world px
pub const MAP_TILES: usize = MAP_W * MAP_H; // 57,600 tiles (< 65535 -> u16 flow indices!)
pub const WORLD_W_PX: i32 = (MAP_W as i32) * TILE_PX;
pub const WORLD_H_PX: i32 = (MAP_H as i32) * TILE_PX;
pub const WORLD_W_FP: i32 = WORLD_W_PX << FP_SHIFT;
pub const WORLD_H_FP: i32 = WORLD_H_PX << FP_SHIFT;

// Fixed zero-allocation capacities
pub const MAX_UNITS: usize = 512;
pub const MAX_PROJ: usize = 1024;
pub const MAX_SMOKES: usize = 64;
pub const MAX_FIRES: usize = 64;
pub const MAX_WRECKS: usize = 64;
pub const MAX_BUILDINGS: usize = 480; // divisible by 4 -> sprawling asymmetric cities, villages & airbases!
pub const BLDG_NONE: u16 = 0xFFFF;
pub const BLDG_VARIANT_COUNT: usize = 16;
pub const MAX_EVENTS: usize = 160;
pub const NUM_SECTORS: usize = 5;
pub const NUM_MAPS: usize = 3;

// Building Height Tiers (Stories -> Weapon Range Bonus, Optics Bonus, Accuracy Bonus, Roof Z)
//   stories = 1: Low Bunker / Hangar / Warehouse / Substation (1-2F) -> +12% range, +10% optics
//   stories = 2: Mid Hab-Block / Tenement / Civic Hall / Foundry (3F) -> +26% range, +22% optics
//   stories = 3: Tall Brutalist Spire / Glassless Tower / Watchtower  -> +45% range, +40% optics
pub const BLDG_RANGE_PCT: [i32; 4] = [100, 112, 126, 145];
pub const BLDG_OPTICS_PCT: [i32; 4] = [100, 110, 122, 140];
pub const BLDG_ACC_ADD: [i32; 4] = [0, 8, 12, 15];
pub const BLDG_ROOF_Z_PX: [i32; 4] = [0, 20, 34, 52];
pub const BLDG_TIER_NAME: [&str; 4] = ["OPEN", "LOW BLDG [1-2F]", "MID BLOCK [3-4F]", "TALL SPIRE [5F+]"];

// Architectural building archetype indices (for lived-in urban, industrial & hydroponic districts!)
pub const BVAR_ARCOLOGY: u8 = 0;   // Cyber-Arcology Megablock (cyan neon)
pub const BVAR_FACTORY: u8 = 1;    // Industrial Factory / Foundry Hall (smokestacks + hazard)
pub const BVAR_COMMERCIAL: u8 = 2; // Downtown Neon Commercial Tower (magenta signage)
pub const BVAR_HYDROPONIC: u8 = 3; // Futuristic Hydroponic Bio-Dome (UV-magenta & emerald glass)
pub const BVAR_RELAY: u8 = 4;      // Comms / Radar Relay Complex
pub const BVAR_TENEMENT: u8 = 5;   // Lived-In Town Residential Block (warm amber windows)
pub const BVAR_SILO: u8 = 6;       // Industrial Refinery Storage Silo / Tanks
pub const BVAR_HANGAR: u8 = 7;     // Civic Transit Hub / Armored Hangar
pub const BVAR_FARMHOUSE: u8 = 8;    // Desolate Rural Stone/Corrugated Farmhouse (1F/2F garrisonable!)
pub const BVAR_BARN: u8 = 9;         // Run-Down Corrugated Barn & Rural Grain Silo Shed (1F/2F garrisonable!)
pub const BVAR_MALL: u8 = 10;        // Brutalist Shopping Mall / Commercial Retail Arcade (anchors CarParks!)
pub const BVAR_AIR_TERMINAL: u8 = 11;// Brutalist Airbase Passenger & Cargo Terminal Hall
pub const BVAR_RAIL_STATION: u8 = 12;// Post-Industrial Freight & Commuter Railhead Terminal Station
pub const BVAR_UTILITY: u8 = 13;     // Municipal Brick Pump House (1F) / HV Substation Control Blockhouse (2F)
pub const BVAR_TOWER_UTIL: u8 = 14;  // Hyperbolic Concrete Cooling Tower (3x3/3F) / Elevated Rusted Water Tower (2x2)
pub const BVAR_SAWMILL: u8 = 15;     // Corrugated Timber Sawmill & Sawdust Cyclone Processing Hall

// Spatial Hash Grid (8x8 tiles = 128x128 px per cell -> 30x30 = 900 cells!)
pub const GRID_SHIFT: i32 = 7 + FP_SHIFT;
pub const GRID_W: usize = MAP_W >> 3; // 30
pub const GRID_H: usize = MAP_H >> 3; // 30
pub const GRID_CELLS: usize = GRID_W * GRID_H; // 900

// Dynamic WARNO / SD2 Area-of-Control (AoC) & Shifting Frontline Grid
// (4x4 tiles = 64x64 px per cell -> 60x60 = 3,600 cells; 7,200 bytes in SimState!)
pub const AOC_TILE_SHIFT: i32 = 2; // 4 tiles per AoC cell
pub const AOC_W: usize = MAP_W >> 2; // 60
pub const AOC_H: usize = MAP_H >> 2; // 60
pub const AOC_CELLS: usize = AOC_W * AOC_H; // 3,600
pub const ZONE_RING_TILES: i32 = 14; // Surrounding/encirclement pressure ring around each Control Area!

// Match phases & Conquest Victory constants (WARNO anti-snowball pacing!)
pub const PHASE_DEPLOY: i32 = 0;
pub const PHASE_BATTLE: i32 = 1;
pub const CONQUEST_WIN_VP: i32 = 2000;
pub const INCOME_PULSE_TICKS: i32 = 200; // every 10 s -> +50 REQ = fixed 300 REQ/min (WARNO active Conquest!)
pub const INCOME_PULSE_REQ: i32 = 50;
pub const MAX_REQ_BANK: i32 = 2000;

// Terrain types (WARNO Terrains.ndf + D.O.R.F. Industrial / Airfield / Ramp!)
pub const TERRAIN_OPEN: u8 = 0;        // Open Concrete / Plazas
pub const TERRAIN_ROAD: u8 = 1;        // Mag-Street Highway (fast road speed!)
pub const TERRAIN_LIGHT_COVER: u8 = 2; // Sprawl Cover / Crates (65% dmg, 3x stealth)
pub const TERRAIN_DENSE_COVER: u8 = 3; // Conduit Jungle (60% dmg, 3x stealth, blocks veh & LOS)
pub const TERRAIN_BUILDING: u8 = 4;    // Hab-Block Garrison (50% dmg, 3x stealth, blocks LOS, destructible)
pub const TERRAIN_RUIN: u8 = 5;        // Collapsed Ruins (55% dmg, 2.5x stealth, blocks veh)
pub const TERRAIN_WATER: u8 = 6;       // Deep River / Coolant Canal (Mech Walkers wade @ 42%; blocks inf & wheeled!)
pub const TERRAIN_WALL: u8 = 7;        // Arcology Blast Wall (impassable LOS wall; Jetpack/Phase bypass!)
pub const TERRAIN_RAMP: u8 = 8;        // Sloped Concrete Ramp / Hill Pass (bridges elevation levels cleanly!)
pub const TERRAIN_TARMAC: u8 = 9;      // Airfield Runway / Industrial Apron (fast wheeled/mech, 0% cover!)
pub const TERRAIN_HYDRO_FARM: u8 = 10; // Futuristic Hydroponic Grow-Beds (muddy furrows slow wheels!)
pub const TERRAIN_INDUSTRIAL: u8 = 11; // Heavy Industrial Foundry Deck / Grating (fast armor, light cover)
pub const TERRAIN_PLAZA: u8 = 12;      // Civic Arcology Promenade / Town Pavers (fast infantry & transit!)
pub const TERRAIN_FORD: u8 = 13;       // Shallow Rocky River Ford (ALL ground units can cross, slow & exposed!)
pub const TERRAIN_WRECK: u8 = 14;      // Destroyed Vehicle Hulk (blocks vehicles/mechs, tactical cover for infantry!)

pub const TERRAIN_COUNT: usize = 15;

#[derive(Clone, Copy)]
pub struct TerrainProps {
    pub name: &'static str,
    pub blocks_inf: bool,
    pub blocks_veh: bool,
    pub blocks_walker: bool,
    pub blocks_vision: bool,
    pub optical_height: u8, // added to tile_elev for 3D LOS checks!
    pub conceal_mul10: i32, // 10=1.0x, 25=2.5x, 30=3.0x
    pub inf_dmg_pct: i32,   // 50=50% damage taken (50% cover reduction)
    pub speed_inf_pct: i32, // Foot Infantry speed %
    pub speed_wlk_pct: i32, // Mech Walker (Bipedal Strider) speed %
    pub speed_whl_pct: i32, // Wheeled Armor & Supply (6x6 IFV / Mule) speed %
    pub flammability_pct: i32,
}

pub const TERRAIN_PROPS: [TerrainProps; TERRAIN_COUNT] = [
    TerrainProps { name: "ASH WASTES",          blocks_inf: false, blocks_veh: false, blocks_walker: false, blocks_vision: false, optical_height: 0, conceal_mul10: 10, inf_dmg_pct: 100, speed_inf_pct: 95,  speed_wlk_pct: 92,  speed_whl_pct: 82,  flammability_pct: 0  },
    TerrainProps { name: "MAG-HIGHWAY",         blocks_inf: false, blocks_veh: false, blocks_walker: false, blocks_vision: false, optical_height: 0, conceal_mul10: 10, inf_dmg_pct: 100, speed_inf_pct: 120, speed_wlk_pct: 125, speed_whl_pct: 175, flammability_pct: 0  },
    TerrainProps { name: "LOW WALLS / COVER",   blocks_inf: false, blocks_veh: true,  blocks_walker: true,  blocks_vision: false, optical_height: 0, conceal_mul10: 32, inf_dmg_pct: 60,  speed_inf_pct: 76,  speed_wlk_pct: 0,   speed_whl_pct: 0,   flammability_pct: 55 },
    TerrainProps { name: "DENSE SCRAPYARD",     blocks_inf: false, blocks_veh: true,  blocks_walker: true,  blocks_vision: true,  optical_height: 1, conceal_mul10: 32, inf_dmg_pct: 52,  speed_inf_pct: 60,  speed_wlk_pct: 0,   speed_whl_pct: 0,   flammability_pct: 75 },
    TerrainProps { name: "HAB-BLOCK (GARRISON)",blocks_inf: true,  blocks_veh: true,  blocks_walker: true,  blocks_vision: true,  optical_height: 2, conceal_mul10: 34, inf_dmg_pct: 40,  speed_inf_pct: 50,  speed_wlk_pct: 0,   speed_whl_pct: 0,   flammability_pct: 25 },
    TerrainProps { name: "COLLAPSED RUINS",     blocks_inf: false, blocks_veh: true,  blocks_walker: true,  blocks_vision: false, optical_height: 0, conceal_mul10: 28, inf_dmg_pct: 52,  speed_inf_pct: 55,  speed_wlk_pct: 0,   speed_whl_pct: 0,   flammability_pct: 20 },
    TerrainProps { name: "TOXIC WATER",         blocks_inf: true,  blocks_veh: true,  blocks_walker: false, blocks_vision: false, optical_height: 0, conceal_mul10: 10, inf_dmg_pct: 100, speed_inf_pct: 0,   speed_wlk_pct: 42,  speed_whl_pct: 0,   flammability_pct: 0  },
    TerrainProps { name: "ARCOLOGY BLAST WALL", blocks_inf: true,  blocks_veh: true,  blocks_walker: true,  blocks_vision: true,  optical_height: 2, conceal_mul10: 10, inf_dmg_pct: 100, speed_inf_pct: 0,   speed_wlk_pct: 0,   speed_whl_pct: 0,   flammability_pct: 0  },
    TerrainProps { name: "HILL PASS / RAMP",    blocks_inf: false, blocks_veh: false, blocks_walker: false, blocks_vision: false, optical_height: 0, conceal_mul10: 10, inf_dmg_pct: 100, speed_inf_pct: 100, speed_wlk_pct: 105, speed_whl_pct: 125, flammability_pct: 0  },
    TerrainProps { name: "AIRFIELD TARMAC",     blocks_inf: false, blocks_veh: false, blocks_walker: false, blocks_vision: false, optical_height: 0, conceal_mul10: 10, inf_dmg_pct: 105, speed_inf_pct: 110, speed_wlk_pct: 120, speed_whl_pct: 155, flammability_pct: 0  },
    TerrainProps { name: "SLAG BASIN",          blocks_inf: false, blocks_veh: false, blocks_walker: false, blocks_vision: false, optical_height: 0, conceal_mul10: 22, inf_dmg_pct: 75,  speed_inf_pct: 78,  speed_wlk_pct: 72,  speed_whl_pct: 54,  flammability_pct: 12 },
    TerrainProps { name: "INDUSTRIAL FOUNDRY",  blocks_inf: false, blocks_veh: false, blocks_walker: false, blocks_vision: false, optical_height: 0, conceal_mul10: 18, inf_dmg_pct: 80,  speed_inf_pct: 95,  speed_wlk_pct: 100, speed_whl_pct: 110, flammability_pct: 8  },
    TerrainProps { name: "CIVIC PLAZA",         blocks_inf: false, blocks_veh: false, blocks_walker: false, blocks_vision: false, optical_height: 0, conceal_mul10: 12, inf_dmg_pct: 95,  speed_inf_pct: 115, speed_wlk_pct: 110, speed_whl_pct: 135, flammability_pct: 0  },
    TerrainProps { name: "SLUDGE CAUSEWAY",     blocks_inf: false, blocks_veh: false, blocks_walker: false, blocks_vision: false, optical_height: 0, conceal_mul10: 10, inf_dmg_pct: 115, speed_inf_pct: 52,  speed_wlk_pct: 68,  speed_whl_pct: 48,  flammability_pct: 0  },
    TerrainProps { name: "VEHICLE WRECK",       blocks_inf: false, blocks_veh: true,  blocks_walker: true,  blocks_vision: false, optical_height: 0, conceal_mul10: 24, inf_dmg_pct: 58,  speed_inf_pct: 62,  speed_wlk_pct: 0,   speed_whl_pct: 0,   flammability_pct: 20 },
];

pub use crate::engine::factions::{
    FACTION_AEGIS, FACTION_CHIMERA, FACTION_FERRUM, FACTION_META, NUM_FACTIONS_TOTAL,
    NUM_LAUNCH_FACTIONS, NUM_UNIT_TYPES, UNIT_DEFS,
};

// WARNO 7-Tab Battlegroup Deck Categories & Activation Point Limits
pub const NUM_TABS: usize = 7;
pub const TAB_LOG: u8 = 0;
pub const TAB_INF: u8 = 1;
pub const TAB_REC: u8 = 2;
pub const TAB_ARM: u8 = 3;
pub const TAB_ART: u8 = 4;
pub const TAB_AA: u8 = 5;
pub const TAB_VTL: u8 = 6;
pub const TAB_NAMES: [&str; NUM_TABS] = ["LOG", "INF", "REC", "ARM", "ART", "AA/EW", "VTL"];

pub const MAX_DECK_AP: u8 = 50;
pub const MAX_DECK_CARDS: usize = 32; // Divisible by 4 -> zero padding in #[repr(C)] SimState!
pub const MAX_PLATOONS: usize = 10;   // 10 named Regiment Platoons mapped 1:1 to Control Groups 1..9, 0!
pub const NO_TRANSPORT: u8 = 255;
pub const NO_PLATOON: u8 = 255;

#[inline]
pub fn platoon_key_label(p: u8) -> &'static str {
    match p {
        0 => "1",
        1 => "2",
        2 => "3",
        3 => "4",
        4 => "5",
        5 => "6",
        6 => "7",
        7 => "8",
        8 => "9",
        9 => "0",
        _ => "-",
    }
}

// Damage families
pub const DMG_SMALL_ARMS: u8 = 0;
pub const DMG_AUTOCANNON: u8 = 1;
pub const DMG_KINETIC_AP: u8 = 2;
pub const DMG_HEAT_AT: u8 = 3;
pub const DMG_HE_BLAST: u8 = 4;
pub const DMG_EMP_PHASE: u8 = 5;
pub const DMG_AA_FLAK: u8 = 6;
pub const DMG_THERMOBARIC: u8 = 7; // Bypasses cover mitigation, ignites fires, high suppression, near-0 AP!
pub const DMG_NEURO_TOXIN: u8 = 8; // Flushes garrisoned buildings directly, massive morale shock, 0 vs heavy armor!
pub const DMG_SEAD_ARM: u8 = 9;    // Anti-radiation homing missile locking active RADAR_AA emitters!

// Target Domain Gating (strict Rock-Paper-Scissors!)
pub const TARGET_GROUND: u8 = 0; // Ground & surface targets ONLY (cannot shoot flying VTOLs/drones!)
pub const TARGET_AIR: u8 = 1;    // Airborne targets ONLY (pure SAMs — helpless vs ground!)
pub const TARGET_BOTH: u8 = 2;   // Both ground & air (Flak autocannons, IFVs, laser point-defense!)
pub const TARGET_SEAD: u8 = 3;   // Active RADAR_AA emitters ONLY!

// Terrain Mastery / Biome Affinity Tags (displayed on Unit Cards & enforced in sim!)
pub const AFFINITY_ALL: u8 = 0;
pub const AFFINITY_WOODS: u8 = 1; // [WDS] +25% woods spd, +35% woods stealth, +20% woods acc, -10% open acc
pub const AFFINITY_URBAN: u8 = 2; // [URB] +25% urban/bldg dmg & +30% supp, ignores rubble drag
pub const AFFINITY_OPEN: u8 = 3;  // [OPN] +15% open range/acc, penalized inside woods/rubble
pub const AFFINITY_AMP: u8 = 4;   // [AMP] Crosses deep water/rivers smoothly (amphibious/wader!)
pub const AFFINITY_TAGS: [&str; 5] = ["ALL", "WDS", "URB", "OPN", "AMP"];

// WARNO-Inspired Unit Trait Bitmask (`u32`, zero heap overhead!)
pub const TRAIT_SHOCK: u32          = 1 << 0;  // <=140px: +15% dmg, -15% reload/aim, +20% supp
pub const TRAIT_RESOLUTE: u32       = 1 << 1;  // -25% supp taken, +50% stress recovery
pub const TRAIT_SPECIAL_FORCES: u32 = 1 << 2;  // Elite CQB/recon: faster sprint, -20% supp, +optics
pub const TRAIT_SECURITY: u32       = 1 << 3;  // Stationary optics boosted +25%
pub const TRAIT_GSR: u32            = 1 << 4;  // Stationary ground radar: +45% optics & pierces foliage
pub const TRAIT_SNIPER: u32         = 1 << 5;  // Bonus dmg vs CMD & OVERSEER, exceptional stealth
pub const TRAIT_EXPENDABLE: u32     = 1 << 6;  // +50% supp & -10% acc UNLESS within 160px of OVERSEER!
pub const TRAIT_OVERSEER: u32       = 1 << 7;  // Military Police aura: cancels EXPENDABLE & boosts stress regen
pub const TRAIT_FORWARD_DEPLOY: u32 = 1 << 8;  // Forward deployable in PHASE_DEPLOY (36% / 43% belt)
pub const TRAIT_ERA: u32            = 1 << 9;  // Reactive armor halves/absorbs HEAT/ATGM hits (refillable!)
pub const TRAIT_STABILIZED: u32     = 1 << 10; // 0% moving accuracy penalty (vs -25% unstabilized!)
pub const TRAIT_THERMOBARIC: u32    = 1 << 11; // Bypasses cover & ignites persistent fires
pub const TRAIT_NEURO_TOXIN: u32    = 1 << 12; // Flushes garrisoned infantry & drains cohesion
pub const TRAIT_TERROR_AURA: u32    = 1 << 13; // Drains morale of enemies within 120px!
pub const TRAIT_RADAR_AA: u32       = 1 << 14; // Extended AA lock range, toggleable [R], vulnerable to SEAD!
pub const TRAIT_SEAD: u32           = 1 << 15; // Detects & snipes active RADAR_AA from outside radar range
pub const TRAIT_EW_JAMMER: u32      = 1 << 16; // Disrupts enemy optics, RoF & artillery scatter
pub const TRAIT_AMPHIBIOUS: u32     = 1 << 17; // Swims deep water/rivers directly without bridges/fords!
pub const TRAIT_SALVAGE: u32        = 1 << 18; // Reclaims nearby destroyed wrecks for +REQ & clears lanes!
pub const TRAIT_AIRBORNE_VTL: u32   = 1 << 19; // Flies over terrain/rivers/buildings
pub const TRAIT_INDIRECT_ARTY: u32  = 1 << 20; // Indirect arcing fire, min_range, Recon Corrected Shot & CB ping
pub const TRAIT_SMOKE_ARTY: u32     = 1 << 21; // Fires smoke curtains on impact!
pub const TRAIT_SUBTERRANEAN: u32   = 1 << 22; // Burrows under open soil/meadow (blocked by concrete/tarmac/water!)

// 24 Dota-2-Distinct 3D SDF Silhouette Chassis Archetypes (`iso_baker.rs`)
pub const CHASSIS_INF_LINE: u8     = 0;  // 4 slender rifle figures
pub const CHASSIS_INF_SHIELD: u8   = 1;  // 3-4 broad ballistic riot-shield breachers
pub const CHASSIS_INF_ATGM: u8     = 2;  // 2-figure prominent shoulder/tripod launcher tube
pub const CHASSIS_INF_MG: u8       = 3;  // 2-3 figure heavy tripod rotary-MG nest
pub const CHASSIS_INF_JETPACK: u8  = 4;  // Twin angled V-wing dorsal thruster packs
pub const CHASSIS_INF_PHASE: u8    = 5;  // Crouched sleek phase-blade stalkers
pub const CHASSIS_INF_SNIPER: u8   = 6;  // Prone ghillie cloak + extra-long thin rail barrel
pub const CHASSIS_INF_EXOSUIT: u8  = 7;  // Broad hunched heavy mining-exosuit frames
pub const CHASSIS_INF_OVERSEER: u8 = 8;  // Squad with elevated floating command/sonic ring-halo
pub const CHASSIS_CMD_MAST: u8     = 9;  // Tall twin whip-antennas + pulsing CV radar/star mast
pub const CHASSIS_LOG_TRUCK: u8    = 10; // Flatbed cargo crates & fuel drums (zero barrel)
pub const CHASSIS_LOG_CRANE: u8    = 11; // Heavy depot hauler / articulated salvage crane boom
pub const CHASSIS_VEH_APC: u8      = 12; // Boxy 8x8 high-roof troop carrier wedge
pub const CHASSIS_VEH_IFV: u8      = 13; // Lower hull + offset 30mm autocannon + side ATGM pod
pub const CHASSIS_VEH_SCOUT: u8    = 14; // Sleek fast armored 4x4/6x6 scout buggy + mast
pub const CHASSIS_VEH_HOVER: u8    = 15; // Wide low amphibious hover-skirt tank/skiff
pub const CHASSIS_VEH_MBT: u8      = 16; // Broad tracked main battle tank + long central cannon + ERA
pub const CHASSIS_VEH_TD: u8       = 17; // Low turretless casemate wedge + oversized rail barrel
pub const CHASSIS_VEH_FLAME: u8    = 18; // Heavy dozer-blade tank + pressurized napalm fuel tanks
pub const CHASSIS_VEH_DRILL: u8    = 19; // Iconic conical rotating mining-drill nose APC!
pub const CHASSIS_MECH_STRIDER: u8 = 20; // Tall bipedal assault strider + independent torso
pub const CHASSIS_MECH_QUAD: u8    = 21; // Massive 4-legged heavy foundry siege walker
pub const CHASSIS_MECH_SPIDER: u8  = 22; // Agile insectoid tri-leg stealth hunter-walker
pub const CHASSIS_ART_MORTAR: u8   = 23; // Open-top armored mortar carrier bay
pub const CHASSIS_ART_SPH: u8      = 24; // Huge rear-mounted box turret + elevated long howitzer
pub const CHASSIS_ART_MLRS: u8     = 25; // Unmistakable tilted multi-tube rocket launcher rack!
pub const CHASSIS_AA_RADAR: u8     = 26; // Elevated curved spinning radar dish + twin/quad upturned guns
pub const CHASSIS_AA_SAM: u8       = 27; // Quad angled SAM canister tubes (zero radar dish!)
pub const CHASSIS_VEH_EW: u8       = 28; // Vertical glowing radome/spiral EW jammer mast
pub const CHASSIS_AIR_RECON: u8    = 29; // Compact ducted VTOL scout drone
pub const CHASSIS_AIR_GUNSHIP: u8  = 30; // Wide stub-wing rocket-pod attack gunship VTOL
pub const CHASSIS_AIR_SEAD: u8     = 31; // Sleek delta-wing anti-radiation hunter drone
pub const CHASSIS_AIR_SWARM: u8    = 32; // Tight V-formation trio of screaming micro killer-drones
pub const NUM_CHASSIS_KINDS: usize = 33;

// Projectile flags (`SimState::p_flags`)
pub const PFLAG_INDIRECT: u8  = 1 << 0;
pub const PFLAG_SMOKE: u8     = 1 << 1;
pub const PFLAG_SPLASH: u8    = 1 << 2;
pub const PFLAG_CORRECTED: u8 = 1 << 3;
pub const PFLAG_SEAD: u8      = 1 << 4;

// Movement classes
pub const MOVE_INFANTRY: u8 = 0;
pub const MOVE_WHEEL: u8 = 1;
pub const MOVE_WALKER: u8 = 2;
pub const MOVE_AIR_DRONE: u8 = 4;

// Unit states
pub const STATE_IDLE: u8 = 0;
pub const STATE_MOVE: u8 = 1;
pub const STATE_ATTACK_MOVE: u8 = 2;
pub const STATE_JUMPING: u8 = 3;
pub const STATE_PHASING: u8 = 4;
pub const STATE_ROUTED: u8 = 5;
pub const STATE_GARRISONED: u8 = 6;
pub const STATE_EMBARKED: u8 = 7;

// Order flag bitmask
pub const FLAG_OVERSEER_BUFF: u8 = 1 << 0; // Active Overseer MP aura suppressing EXPENDABLE penalties!
pub const FLAG_REVERSE: u8 = 1 << 1;
pub const FLAG_LEADER_AURA: u8 = 1 << 2;
pub const FLAG_JAMMED: u8 = 1 << 3;
pub const FLAG_HIGH_GROUND: u8 = 1 << 4;
pub const FLAG_ATTACK_BLDG: u8 = 1 << 5;
pub const FLAG_UNLOAD_AT_DEST: u8 = 1 << 6;
pub const FLAG_RADAR_OFF: u8 = 1 << 7;     // Radar AA muted ([R]) to evade incoming SEAD missiles!

// AI Difficulty Tiers (deterministic command-tempo throttling + Art-of-War tactical playbook; zero cheats!)
pub const AI_DIFF_EASY: u8 = 0;   // RECRUIT   : 60-tick cycle, 2 cmds/cycle (~40 APM)
pub const AI_DIFF_MEDIUM: u8 = 1; // COMMANDER : 40-tick cycle, 3 cmds/cycle (~90 APM, default)
pub const AI_DIFF_HARD: u8 = 2;   // COLONEL   : 28-tick cycle, 4 cmds/cycle (~170 APM)
pub const AI_DIFF_BRUTAL: u8 = 3; // SUN TZU   : 20-tick cycle, 6 cmds/cycle (~360 APM)
pub const NUM_AI_DIFFS: usize = 4;
pub const AI_DIFF_NAMES: [&str; NUM_AI_DIFFS] = ["EASY", "MEDIUM", "HARD", "BRUTAL"];
pub const AI_DIFF_SUBS: [&str; NUM_AI_DIFFS] = [
    "2 CMD/3.0S",
    "3 CMD/2.0S",
    "4 CMD/1.4S",
    "6 CMD/1.0S",
];

// AI Strategic Doctrines (governs Pre-Battle Deploy Spend/Reserve %, Live REQ Savings/Counter-Buy, & Operational Posture!)
pub const AI_STRAT_AUTO: u8         = 0; // Auto-detect optimal doctrine from active ArmyDeck composition!
pub const AI_STRAT_BALANCED: u8     = 1; // Combined-Arms Tempo (68% deploy, 32% reserve, balanced 3-lane push)
pub const AI_STRAT_BLITZ: u8        = 2; // Armored/Mech Blitz (82% deploy, 18% reserve, heavy spearhead rush)
pub const AI_STRAT_ATTRITION: u8    = 3; // Fire-Support & Fortress (55% deploy, 45% reserve, arty/AT/choke grind)
pub const AI_STRAT_FLANK_RAID: u8   = 4; // Recon/Air/Spec-Ops Raiding (72% deploy forward, wide outer flanks & raids)
pub const AI_STRAT_COUNTER_TECH: u8 = 5; // Adaptive Counter-Economy (52% deploy, 48% reserve, hard-counter saving)
pub const NUM_AI_STRATS: usize = 6;
pub const AI_STRAT_NAMES: [&str; NUM_AI_STRATS] = [
    "AUTO",
    "BALANCED",
    "BLITZ",
    "ATTRITION",
    "FLANK-RAID",
    "COUNTER-TECH",
];

// AI Operational Maneuver & Defensive Doctrines (Offensive Axes + Paired Defensive Counters!)
pub const AI_AXIS_AUTO: u8          = 0; // Auto-select optimal Map x Faction x Side maneuver/defense plan!
pub const AI_AXIS_CENTER: u8        = 1; // Offensive: Heavy Center Drive onto +3 Citadel with wing screens
pub const AI_AXIS_LEFT: u8          = 2; // Offensive: Strong Left Flank Hook (North for Blue, South for Red)
pub const AI_AXIS_RIGHT: u8         = 3; // Offensive: Strong Right Flank Hook (South for Blue, North for Red)
pub const AI_AXIS_PINCER: u8        = 4; // Offensive: Double Envelopment seizing BOTH wings (+4 VP) to encircle Center
pub const AI_AXIS_DEF_DEPTH: u8     = 5; // Defensive: Defense-in-Depth (garrisoned cover/ATGM belt + delayed counter-punch!)
pub const AI_AXIS_FLANK_DENY: u8    = 6; // Defensive: Active Flank Denial (fortify both wing chokes + mobile central reserve!)
pub const NUM_AI_AXES: usize = 7;
pub const AI_AXIS_NAMES: [&str; NUM_AI_AXES] = [
    "AUTO",
    "CENTER",
    "LEFT-FLANK",
    "RIGHT-FLANK",
    "PINCER",
    "DEF-DEPTH",
    "FLANK-DENY",
];

// AI Pre-Battle Deployment Doctrines (10 Terrain-Driven, Platoon-Cohesive Combined-Arms Playbooks!)
pub const AI_DEPLOY_AUTO: u8          = 0;  // Adaptive Map x Faction x Opponent-Faction x Deck Auto-Deploy!
pub const AI_DEPLOY_SPEARHEAD: u8     = 1;  // Armored Highway Fist (Open Road MBT + Flak AA + Armored CV, 0-1 res/plt)
pub const AI_DEPLOY_BROAD_FRONT: u8   = 2;  // Terrain-Matched Combined Arms (Every Platoon matched to [WDS]/[URB]/[OPN]/[AMP])
pub const AI_DEPLOY_WOODS_STALK: u8   = 3;  // Woodland Treeline Ambush ([WDS] Inf + ATGM + Sniper + MANPADS in stealth trees!)
pub const AI_DEPLOY_URBAN_FORT: u8    = 4;  // Urban Strongpoint & City Anchor (Multi-story town garrisons + flanking armor/AA!)
pub const AI_DEPLOY_RIDGE_OVW: u8     = 5;  // High-Ground & Choke Killbox (3F Spires/Ridges/Bridges + KE-TD/ATGM/EW crossfire!)
pub const AI_DEPLOY_RIVER_HOOK: u8    = 6;  // Amphibious & Outer Flank Hook ([AMP] Hover/Cav + Infil + Scout wrap outer wing!)
pub const AI_DEPLOY_FWD_BLITZ: u8     = 7;  // Airborne & Motorized Sector Seizure (Max FWD + all loaded APC/IFV rushes + CVs!)
pub const AI_DEPLOY_AIR_CAV: u8       = 8;  // Air-Mobile & Recon Strike Screen (Dense GSR/UAV eyes + VTOL/SEAD/CAP + IADS net!)
pub const AI_DEPLOY_SIEGE_PREP: u8    = 9;  // Recon-Corrected Artillery & Breach (Rear Arty/Supply/SAM firebase + 3F spotters!)
pub const AI_DEPLOY_RESERVE_ELAST: u8 = 10; // Elastic Platoon Reserves (Lean forward eyes + 1-2 reserve units/plt + 35% REQ bank!)
pub const NUM_AI_DEPLOYS: usize = 11;
pub const AI_DEPLOY_NAMES: [&str; NUM_AI_DEPLOYS] = [
    "AUTO",
    "SPEARHEAD",
    "BROAD-FRONT",
    "WOODS-STALK",
    "URBAN-FORT",
    "RIDGE-OVW",
    "RIVER-HOOK",
    "FWD-BLITZ",
    "AIR-CAV",
    "SIEGE-PREP",
    "RES-ELASTIC",
];

// Tactical formation shapes (used by CMD_MOVE_FORM & CMD_DEPLOY_PLACE)
pub const FORM_AUTO: u8 = 0;
pub const FORM_LINE: u8 = 1;
pub const FORM_WEDGE: u8 = 2;
pub const FORM_COLUMN: u8 = 3;
pub const FORM_SPREAD: u8 = 4;
pub const FORM_PRESERVE: u8 = 5;

// Unit archetype IDs
pub const UTYPE_BREACHER: u8 = 0;
pub const UTYPE_JETPACK: u8 = 1;
pub const UTYPE_PHASE: u8 = 2;
pub const UTYPE_SNIPER: u8 = 3;
pub const UTYPE_DRONE: u8 = 4;
pub const UTYPE_JAMMER: u8 = 5;
pub const UTYPE_IFV: u8 = 6;
pub const UTYPE_WALKER: u8 = 7;
pub const UTYPE_COMMAND: u8 = 8;
pub const UTYPE_SUPPLY: u8 = 9;
pub const UTYPE_APC: u8 = 10;

// Forward Deployment Tiers (matching WARNO's 0m / 2,473m Recon / 3,534m Airborne!)
pub const DEPLOY_MAIN: u8 = 0;       // Standard home deployment belt (0..22% depth)
pub const DEPLOY_RECON: u8 = 1;      // Recon Forward Belt (up to 36% depth: UAV, Sniper)
pub const DEPLOY_INFILTRATE: u8 = 2; // Deep Forward Belt (up to 43% depth: Jetpack, Phase-Cell)

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpecialKind {
    None,
    Shock,
    Jetpack,
    Phase,
    Sniper,
    ReconAir,
    Jammer,
    Smoke,
    Strider,
    Command,
    Supply,
    Subterranean,
}

#[derive(Clone, Copy)]
pub struct UnitDef {
    pub id: u8,
    pub faction: u8,
    pub tab: u8,
    pub code: &'static str,
    pub name: &'static str,
    pub role: &'static str,
    pub counterplay: &'static str,
    pub squad_size: u8,
    pub cost: i32,
    pub deploy_tier: u8,
    pub move_class: u8,
    pub hp: i16,
    pub speed_fp: i32,
    pub front_armor: i16,
    pub side_armor: i16,
    pub rear_armor: i16,
    pub era: u8,
    pub optics: i32,
    pub stealth10: i32,
    pub range_px: i32,
    pub min_range_px: i32,
    pub dmg_family: u8,
    pub alt_dmg_family: u8,
    pub damage: i16,
    pub alt_damage: i16,
    pub pen: i16,
    pub alt_pen: i16,
    pub suppress: i16,
    pub splash_px: i16,
    pub scatter_px: i16,
    pub aim_ticks: i16,
    pub reload_ticks: i16,
    pub base_acc: i32,
    pub ammo: i16,
    pub noise_ticks: i16,
    pub special: SpecialKind,
    pub special_cd: i16,
    pub special_range_px: i32,
    pub special_energy: i16,
    pub can_garrison: bool,
    pub is_air: bool,
    pub is_command: bool,
    pub is_supply: bool,
    pub is_jammer: bool,
    pub transport_cap: u8,
    pub target_domain: u8,
    pub terrain_affinity: u8,
    pub traits: u32,
    pub chassis_kind: u8,
    pub max_cards: u8,
    pub avail_by_vet: [u8; 4],
    pub accent_rgb: u32,
}

// Legacy compatibility wrapper backed by `FACTION_META` (kept so existing faction bonus lookups compile seamlessly)
#[derive(Clone, Copy)]
pub struct FactionBonus {
    pub code: &'static str,
    pub optics_bonus_pct: i32,
    pub energy_regen_add: i16,
    pub armor_hp_pct: i32,
    pub inf_cost_pct: i32,
}

pub const FACTIONS: [FactionBonus; 3] = [
    FactionBonus { code: "AEGIS",   optics_bonus_pct: 108, energy_regen_add: 1, armor_hp_pct: 104, inf_cost_pct: 100 },
    FactionBonus { code: "FERRUM",  optics_bonus_pct: 100, energy_regen_add: 0, armor_hp_pct: 103, inf_cost_pct: 100 },
    FactionBonus { code: "CHIMERA", optics_bonus_pct: 105, energy_regen_add: 2, armor_hp_pct: 96,  inf_cost_pct: 100 },
];

// Guided Mission Objectives bitmask
pub const OBJ_SPOT_ENEMY: i32 = 1 << 0;
pub const OBJ_JETPACK_VAULT: i32 = 1 << 1;
pub const OBJ_PHASE_FLANK: i32 = 1 << 2;
pub const OBJ_SMOKE_OR_DROP: i32 = 1 << 3;
pub const OBJ_CAP_BRAVO: i32 = 1 << 4;

// WARNO Cohesion & Veterancy Modifiers (Patch v210942.0.0)
pub const COHESION_ACC_PCT: [i32; 5] = [100, 90, 70, 50, 0];
pub const COHESION_RELOAD_PCT: [i32; 5] = [100, 110, 120, 140, 200];
pub const COHESION_SPEED_PCT: [i32; 5] = [100, 95, 90, 85, 110];

pub const VET_SUPP_TAKEN_PCT: [i32; 4] = [100, 86, 78, 68];
pub const VET_RELOAD_PCT: [i32; 4] = [100, 90, 85, 80];
pub const VET_ACC_ADD: [i32; 4] = [0, 5, 10, 15];
pub const VET_REGEN_PER_TICK: [i16; 4] = [2, 4, 5, 7];

#[derive(Clone, Copy)]
pub struct SectorDef {
    pub code: &'static str,
    pub name: &'static str,
    pub terrain_tag: &'static str,   // Tactical terrain class ("URBAN CITADEL", "FORTIFIED WOODS", etc.)
    pub x_tiles: i32,                // Anchor / label centroid X
    pub y_tiles: i32,                // Anchor / label centroid Y
    pub radius_tiles: i32,           // Coarse bounding radius for distance heuristics
    pub vp_weight: i32,              // Base strategic importance (+1 depot, +2 fortified ridge/woods, +3 citadel!)
    pub poly: &'static [(i16, i16)], // Terrain-hugging sculpted polygon vertices (tile coords; auto-trimmed to riverbanks!)
}

// Deterministic Player / AI Commands (Event Sourcing)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub op: u8,
    pub team: u8,
    pub unit_ids: Vec<u16>,
    pub x_fp: i32,
    pub y_fp: i32,
    pub flags: u8,
    pub target_id: i16,
    pub unit_type: u8,
    pub count: u16,
}

pub const MAX_ACTION_SLOTS: usize = 2; // Independent per-unit active ability cooldown slots (flat SoA, rollback-safe!)
pub const CMD_MOVE: u8 = 1;
pub const CMD_ATTACK_UNIT: u8 = 2;
pub const CMD_SPECIAL: u8 = 3;
pub const CMD_SPAWN: u8 = 4;
pub const CMD_STOP: u8 = 5;
pub const CMD_STRESS_TEST: u8 = 6;
pub const CMD_LOAD: u8 = 7;
pub const CMD_UNLOAD: u8 = 8;
pub const CMD_SET_BLUE_AI: u8 = 9;
pub const CMD_LAUNCH_BATTLE: u8 = 10; // Transitions PHASE_DEPLOY -> PHASE_BATTLE!
pub const CMD_GARRISON: u8 = 11;      // Foot infantry enter target building (excess wrap around!)
pub const CMD_EVACUATE: u8 = 12;      // Evacuate garrisoned squads out onto building perimeter
pub const CMD_ATTACK_BLDG: u8 = 13;   // Direct fire / demolish target building (and any garrison inside!)
pub const CMD_UNLOAD_AT: u8 = 14;     // Transport drives to (x_fp, y_fp) or target_bldg & auto-disembarks!
pub const CMD_DEPLOY_PLACE: u8 = 15;  // Pre-battle PHASE_DEPLOY formation repositioning inside legal belt!
pub const CMD_MOVE_FORM: u8 = 16;     // Oriented formation move (facing256 in target_id, shape in (flags>>2)&7)!
pub const CMD_TOGGLE_RADAR: u8 = 17;  // Toggle active RADAR_AA emitter on/off ([R]) to evade SEAD!
pub const CMD_SPAWN_CARD: u8 = 18;    // Deploy unit (+ optional paired transport) from deck card slot `unit_type`!
pub const CMD_FIRE_POS: u8 = 19;      // Ground/indirect artillery fire-position order (flags bit 0 = smoke shell)!
pub const CMD_SET_AI_DIFF: u8 = 20;   // Set deterministic AI difficulty tier (0=EASY..3=BRUTAL in `flags`)!
pub const CMD_SPAWN_PLATOON: u8 = 21; // 1-Click Regiment Platoon Wave call-in (`flags` = platoon 0..9)!
pub const CMD_TOGGLE_STEALTH: u8 = 22; // Toggle Stealth Mode ([H]): hold fire, 0 AoC/zone influence, close-spot only (`flags`: 0=toggle, 1=on, 2=off)!
pub const CMD_SET_DEPLOY_PACE: u8 = 23; // Set paced AI deployment cadence in ticks/step (`flags`: 0=instant, 6=0.30s/step)!
pub const CMD_ACTION: u8 = 24;          // Unified first-class Unit Action (`unit_type` = ActionId as u8, `x_fp`/`y_fp`/`target_id`/`flags`)!

impl Command {
    pub fn move_units(team: u8, unit_ids: Vec<u16>, x_fp: i32, y_fp: i32, flags: u8) -> Self {
        Self { op: CMD_MOVE, team, unit_ids, x_fp, y_fp, flags, target_id: -1, unit_type: 0, count: 0 }
    }
    pub fn attack_unit(team: u8, unit_ids: Vec<u16>, target_id: i16) -> Self {
        Self { op: CMD_ATTACK_UNIT, team, unit_ids, x_fp: 0, y_fp: 0, flags: 0, target_id, unit_type: 0, count: 0 }
    }
    pub fn special(team: u8, unit_ids: Vec<u16>, x_fp: i32, y_fp: i32) -> Self {
        Self { op: CMD_SPECIAL, team, unit_ids, x_fp, y_fp, flags: 0, target_id: -1, unit_type: 0, count: 0 }
    }
    pub fn spawn(team: u8, unit_type: u8, x_fp: i32, y_fp: i32) -> Self {
        Self { op: CMD_SPAWN, team, unit_ids: Vec::new(), x_fp, y_fp, flags: 0, target_id: -1, unit_type, count: 0 }
    }
    pub fn stop(team: u8, unit_ids: Vec<u16>) -> Self {
        Self { op: CMD_STOP, team, unit_ids, x_fp: 0, y_fp: 0, flags: 0, target_id: -1, unit_type: 0, count: 0 }
    }
    pub fn stress_test(team: u8, count: u16) -> Self {
        Self { op: CMD_STRESS_TEST, team, unit_ids: Vec::new(), x_fp: 0, y_fp: 0, flags: 0, target_id: -1, unit_type: 0, count }
    }
    pub fn load(team: u8, unit_ids: Vec<u16>, carrier_id: i16) -> Self {
        Self { op: CMD_LOAD, team, unit_ids, x_fp: 0, y_fp: 0, flags: 0, target_id: carrier_id, unit_type: 0, count: 0 }
    }
    pub fn unload(team: u8, carrier_ids: Vec<u16>) -> Self {
        Self { op: CMD_UNLOAD, team, unit_ids: carrier_ids, x_fp: 0, y_fp: 0, flags: 0, target_id: -1, unit_type: 0, count: 0 }
    }
    pub fn set_blue_ai(enabled: bool) -> Self {
        Self { op: CMD_SET_BLUE_AI, team: 0, unit_ids: Vec::new(), x_fp: 0, y_fp: 0, flags: if enabled { 1 } else { 0 }, target_id: -1, unit_type: 0, count: 0 }
    }
    pub fn launch_battle() -> Self {
        Self { op: CMD_LAUNCH_BATTLE, team: 0, unit_ids: Vec::new(), x_fp: 0, y_fp: 0, flags: 0, target_id: -1, unit_type: 0, count: 0 }
    }
    pub fn garrison(team: u8, unit_ids: Vec<u16>, bldg_id: i16) -> Self {
        Self { op: CMD_GARRISON, team, unit_ids, x_fp: 0, y_fp: 0, flags: 0, target_id: bldg_id, unit_type: 0, count: 0 }
    }
    pub fn evacuate(team: u8, unit_ids: Vec<u16>) -> Self {
        Self { op: CMD_EVACUATE, team, unit_ids, x_fp: 0, y_fp: 0, flags: 0, target_id: -1, unit_type: 0, count: 0 }
    }
    pub fn attack_building(team: u8, unit_ids: Vec<u16>, bldg_id: i16) -> Self {
        Self { op: CMD_ATTACK_BLDG, team, unit_ids, x_fp: 0, y_fp: 0, flags: 0, target_id: bldg_id, unit_type: 0, count: 0 }
    }
    pub fn unload_at(team: u8, unit_ids: Vec<u16>, x_fp: i32, y_fp: i32, target_bldg: i16) -> Self {
        Self { op: CMD_UNLOAD_AT, team, unit_ids, x_fp, y_fp, flags: 0, target_id: target_bldg, unit_type: 0, count: 0 }
    }
    pub fn deploy_place(team: u8, unit_ids: Vec<u16>, x_fp: i32, y_fp: i32, facing256: i16, form_shape: u8) -> Self {
        Self { op: CMD_DEPLOY_PLACE, team, unit_ids, x_fp, y_fp, flags: form_shape, target_id: facing256, unit_type: 0, count: 0 }
    }
    pub fn move_formation(team: u8, unit_ids: Vec<u16>, x_fp: i32, y_fp: i32, facing256: i16, flags: u8) -> Self {
        Self { op: CMD_MOVE_FORM, team, unit_ids, x_fp, y_fp, flags, target_id: facing256, unit_type: 0, count: 0 }
    }
    pub fn toggle_radar(team: u8, unit_ids: Vec<u16>) -> Self {
        Self { op: CMD_TOGGLE_RADAR, team, unit_ids, x_fp: 0, y_fp: 0, flags: 0, target_id: -1, unit_type: 0, count: 0 }
    }
    pub fn spawn_card(team: u8, card_slot: u8, x_fp: i32, y_fp: i32) -> Self {
        Self { op: CMD_SPAWN_CARD, team, unit_ids: Vec::new(), x_fp, y_fp, flags: 0, target_id: -1, unit_type: card_slot, count: 0 }
    }
    pub fn fire_pos(team: u8, unit_ids: Vec<u16>, x_fp: i32, y_fp: i32, smoke: bool) -> Self {
        Self { op: CMD_FIRE_POS, team, unit_ids, x_fp, y_fp, flags: if smoke { 1 } else { 0 }, target_id: -1, unit_type: 0, count: 0 }
    }
    pub fn set_ai_difficulty(diff: u8) -> Self {
        Self { op: CMD_SET_AI_DIFF, team: 0, unit_ids: Vec::new(), x_fp: 0, y_fp: 0, flags: diff.min((NUM_AI_DIFFS - 1) as u8), target_id: -1, unit_type: 0, count: 0 }
    }
    pub fn spawn_platoon(team: u8, platoon: u8, x_fp: i32, y_fp: i32) -> Self {
        Self { op: CMD_SPAWN_PLATOON, team, unit_ids: Vec::new(), x_fp, y_fp, flags: platoon.min((MAX_PLATOONS - 1) as u8), target_id: -1, unit_type: 0, count: 0 }
    }
    /// Toggle or set Stealth Mode (`mode`: `0 = toggle`, `1 = enable`, `2 = disable`).
    pub fn toggle_stealth(team: u8, unit_ids: Vec<u16>, mode: u8) -> Self {
        Self { op: CMD_TOGGLE_STEALTH, team, unit_ids, x_fp: 0, y_fp: 0, flags: mode.min(2), target_id: -1, unit_type: 0, count: 0 }
    }
    /// Set AI pre-battle deployment cadence (`0` = instant, `6` = ~0.30s per visual placement).
    pub fn set_deploy_pace(pace_ticks: u8) -> Self {
        Self { op: CMD_SET_DEPLOY_PACE, team: 0, unit_ids: Vec::new(), x_fp: 0, y_fp: 0, flags: pace_ticks, target_id: -1, unit_type: 0, count: 0 }
    }
    /// First-class unified Unit Action command (`action_id` packed in `unit_type`, NOR4 compatible!).
    pub fn action(
        team: u8,
        action_id: crate::engine::actions::ActionId,
        unit_ids: Vec<u16>,
        x_fp: i32,
        y_fp: i32,
        target_id: i16,
        flags: u8,
    ) -> Self {
        Self {
            op: CMD_ACTION,
            team,
            unit_ids,
            x_fp,
            y_fp,
            flags,
            target_id,
            unit_type: action_id as u8,
            count: 0,
        }
    }
}

// Visual-only event types (NEVER hashed or snapshotted)
#[derive(Clone, Copy)]
pub struct VisualEvent {
    pub kind: u8,
    pub team: u8,
    pub x0: i16,
    pub y0: i16,
    pub x1: i16,
    pub y1: i16,
    pub val: i16,
    pub src_unit: i16,
    pub text: &'static str,
}

impl Default for VisualEvent {
    fn default() -> Self {
        Self { kind: 0, team: 0, x0: 0, y0: 0, x1: 0, y1: 0, val: 0, src_unit: -1, text: "" }
    }
}

pub const VEV_MUZZLE: u8 = 1;
pub const VEV_HIT: u8 = 2;
pub const VEV_EXPLOSION: u8 = 3;
pub const VEV_JUMP_TAKEOFF: u8 = 4;
pub const VEV_JUMP_LAND: u8 = 5;
pub const VEV_PHASE_BLINK: u8 = 6;
pub const VEV_SMOKE_POP: u8 = 7;
pub const VEV_BUILDING_COLLAPSE: u8 = 8;
pub const VEV_FLOAT_TEXT: u8 = 9;
pub const VEV_BOUNCE: u8 = 10;
pub const VEV_UNLOAD: u8 = 11;
pub const VEV_BLDG_HIT: u8 = 12;
pub const VEV_GARRISON: u8 = 13;
pub const VEV_RESUPPLY: u8 = 14;
pub const VEV_CB_PING: u8 = 15;
pub const VEV_SALVAGE: u8 = 16;
