// ============================================================================
// NEON ORDER (Rust) — 3 WARNO 3x3-Scale (240x240 Square) Asymmetric Battlefields
//
// Designed around true European WARNO operational scale & genuine asymmetry:
//   - 240 x 240 square tiles (3,840 x 3,840 world px = 2.68x prior area!),
//     projecting to a full 2:1 widescreen landscape diamond (7,680 x 3,968 iso).
//   - ZERO West/East terrain mirroring! Each flank presents distinct tactical
//     problems (plateaus vs dense timber, asymmetric river bends, offset lakes,
//     diagonal airfield kill-zones vs canyon rivers) while synchronizing road
//     arrival tempo to contested mid-zones!
//   - ZERO rigid X/Y grid roads: sweeping diagonal autobahns, contour mountain
//     switchbacks, curved parkways & rural dirt tracks with mathematically
//     exact 90-degree perpendicular shallow rocky RIVER FORDS (`TERRAIN_FORD`)!
// ============================================================================

use crate::engine::state::SimState;
use crate::engine::types::*;

/// Cohesive visual & tactical district themes per map region (ZERO random monolith soup!).
/// Determines which pre-rendered 3D cover props & low fortifications render on `TERRAIN_DENSE_COVER`
/// and `TERRAIN_LIGHT_COVER` tiles in that region.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DistrictTheme {
    Deadwood,       // Gnarled leafless dead trees & entwined skeletal branches (ZERO green!)
    RockyCrags,     // Towering dark basalt cliff crags & fractured wasteland boulder fields
    ContainerYard,  // Industrial freight/scrapbox yards: stacked shipping containers, boxes, barrels, pipes
    MilitaryBase,   // Fortified base grounds: Hesco bastions, blast walls, pillboxes, sandbag battlements, dragon's teeth
    UrbanRuins,     // Shattered brutalist ruins: blown-out walls, collapsed arches, low street walls, barrels, burnt cars
    OldBattlefield, // Stark cratered wasteland battlements: sandbags, pillboxes, foxholes, barrels, dragon's teeth
}

/// A single pylon tower node along a continuous high-voltage transmission corridor.
#[derive(Clone, Copy, Debug)]
pub struct PylonNode {
    pub tx: i32,
    pub ty: i32,
    pub fallen: bool,
}

/// An iconic multi-tile 3D architectural ruin landmark or microcosm focal piece:
///   11=ruin_wall_maze, 12=ruin_collapsed_arch, 13=destroyed_factory, 14=fallen_skyscraper,
///   22=ruin_corner_n_a (directional North corner), 23=gantry_crane, 24=ruined_silo,
///   25=overhead_pipe_rack, 26=fallen_mech_wreck
#[derive(Clone, Copy, Debug)]
pub struct RuinLandmark {
    pub tx: i32,
    pub ty: i32,
    pub cover_idx: u8,
}

/// Explicit self-contained skirmish microcosm zone bounds -> `DistrictTheme`.
#[derive(Clone, Copy, Debug)]
struct MicrocosmZone {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    theme: DistrictTheme,
}

/// Deterministic spatial district classifier backed by each map's exact self-contained microcosm layout!
pub fn map_district_theme(map_id: i32, tx: usize, ty: usize) -> DistrictTheme {
    static MAP0_ZONES: [MicrocosmZone; 15] = [
        // Bespoke Utility Compounds (East HV Substation & Riverbend Municipal Water/Sewage Treatment Works!)
        MicrocosmZone { x0: 184, y0: 60, x1: 200, y1: 72, theme: DistrictTheme::ContainerYard },
        MicrocosmZone { x0: 136, y0: 76, x1: 156, y1: 90, theme: DistrictTheme::ContainerYard },
        // Container & Salvage Depots (West River Docks, East Railhead, SW Foundry)
        MicrocosmZone { x0: 54, y0: 104, x1: 88, y1: 144, theme: DistrictTheme::ContainerYard },
        MicrocosmZone { x0: 176, y0: 118, x1: 214, y1: 166, theme: DistrictTheme::ContainerYard },
        MicrocosmZone { x0: 18, y0: 182, x1: 52, y1: 212, theme: DistrictTheme::ContainerYard },
        // Fortified Military Redoubts (North Kestrel Redoubt, Alpha North Approach)
        MicrocosmZone { x0: 54, y0: 10, x1: 118, y1: 62, theme: DistrictTheme::MilitaryBase },
        MicrocosmZone { x0: 32, y0: 88, x1: 60, y1: 112, theme: DistrictTheme::MilitaryBase },
        MicrocosmZone { x0: 180, y0: 73, x1: 210, y1: 84, theme: DistrictTheme::MilitaryBase },
        // Spaced Rocky Crags Gorges (Upper Riverbend Gorge, SW River Approach Pass)
        MicrocosmZone { x0: 122, y0: 6, x1: 176, y1: 38, theme: DistrictTheme::RockyCrags },
        MicrocosmZone { x0: 48, y0: 144, x1: 88, y1: 180, theme: DistrictTheme::RockyCrags },
        // Spaced Deadwood Groves (SE Blackwood, NE Reserve, SW Corner)
        MicrocosmZone { x0: 146, y0: 170, x1: 234, y1: 234, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 186, y0: 8, x1: 234, y1: 58, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 6, y0: 150, x1: 42, y1: 188, theme: DistrictTheme::Deadwood },
        // Shattered Urban Ruin Quarters & Bravo Citadel + South Blackwood Mill Quarter!
        MicrocosmZone { x0: 90, y0: 90, x1: 188, y1: 162, theme: DistrictTheme::UrbanRuins },
        MicrocosmZone { x0: 116, y0: 170, x1: 138, y1: 188, theme: DistrictTheme::UrbanRuins },
    ];
    static MAP1_ZONES: [MicrocosmZone; 27] = [
        // Bespoke Utility Compounds (North Toxic Effluent Treatment Plant & North Slag Dam HV Substation!)
        MicrocosmZone { x0: 112, y0: 45, x1: 133, y1: 63, theme: DistrictTheme::ContainerYard },
        MicrocosmZone { x0: 150, y0: 26, x1: 166, y1: 38, theme: DistrictTheme::ContainerYard },
        // Spaced Container & Salvage Depots (West Basin Yard cleanly west of Hwy #3, South Quarry Yard)
        MicrocosmZone { x0: 6, y0: 122, x1: 34, y1: 146, theme: DistrictTheme::ContainerYard },
        MicrocosmZone { x0: 86, y0: 192, x1: 128, y1: 222, theme: DistrictTheme::ContainerYard },
        // Fortified Military Redoubts (North Timber Dam Bastion, Charlie Approach, Alpha Approach)
        MicrocosmZone { x0: 135, y0: 42, x1: 164, y1: 64, theme: DistrictTheme::MilitaryBase },
        MicrocosmZone { x0: 154, y0: 50, x1: 182, y1: 74, theme: DistrictTheme::MilitaryBase },
        MicrocosmZone { x0: 54, y0: 126, x1: 80, y1: 148, theme: DistrictTheme::MilitaryBase },
        // Spaced Rocky Crags Gorges framing the two toxic chemical ponds!
        MicrocosmZone { x0: 116, y0: 64, x1: 158, y1: 94, theme: DistrictTheme::RockyCrags },
        MicrocosmZone { x0: 76, y0: 152, x1: 118, y1: 182, theme: DistrictTheme::RockyCrags },
        // Tight Urban Ruin Quarters (Bravo Darkwood Hub, East Fallen Skyscraper, South Quarry Destroyed Mill!)
        MicrocosmZone { x0: 102, y0: 97, x1: 143, y1: 136, theme: DistrictTheme::UrbanRuins },
        MicrocosmZone { x0: 148, y0: 124, x1: 165, y1: 141, theme: DistrictTheme::UrbanRuins },
        MicrocosmZone { x0: 112, y0: 174, x1: 134, y1: 194, theme: DistrictTheme::UrbanRuins },
        // Explicit Old-Battlefield No-Man's-Land Trench Clearings (kept strictly tree-free!)
        MicrocosmZone { x0: 155, y0: 85, x1: 177, y1: 107, theme: DistrictTheme::OldBattlefield },
        MicrocosmZone { x0: 73, y0: 113, x1: 95, y1: 135, theme: DistrictTheme::OldBattlefield },
        // Rich Interconnected Black Forest Deadwood Woodland Belts (perimeter reserves + lakeshore & central fringes!)
        MicrocosmZone { x0: 6, y0: 6, x1: 170, y1: 23, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 6, y0: 6, x1: 118, y1: 50, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 64, y0: 44, x1: 118, y1: 68, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 168, y0: 6, x1: 234, y1: 68, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 168, y0: 108, x1: 234, y1: 234, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 6, y0: 192, x1: 130, y1: 234, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 130, y0: 184, x1: 172, y1: 234, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 88, y0: 80, x1: 146, y1: 104, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 20, y0: 106, x1: 72, y1: 152, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 6, y0: 148, x1: 36, y1: 195, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 118, y0: 138, x1: 176, y1: 174, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 84, y0: 136, x1: 108, y1: 156, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 144, y0: 104, x1: 170, y1: 124, theme: DistrictTheme::Deadwood },
    ];
    static MAP2_ZONES: [MicrocosmZone; 15] = [
        // Bespoke Utility Compounds (North Aviation Fuel Tank Farm & South-East Airbase HV Substation cleanly off runway!)
        MicrocosmZone { x0: 94, y0: 18, x1: 130, y1: 36, theme: DistrictTheme::ContainerYard },
        MicrocosmZone { x0: 154, y0: 159, x1: 171, y1: 171, theme: DistrictTheme::ContainerYard },
        // Container & Boneyard Freight Depots (West Hangar Yard cleanly south of Collector #13, East Boneyard, East Radar Yard)
        MicrocosmZone { x0: 28, y0: 128, x1: 56, y1: 150, theme: DistrictTheme::ContainerYard },
        MicrocosmZone { x0: 164, y0: 82, x1: 194, y1: 106, theme: DistrictTheme::ContainerYard },
        MicrocosmZone { x0: 186, y0: 126, x1: 228, y1: 164, theme: DistrictTheme::ContainerYard },
        // Spaced Deadwood Groves (NE Reserve, NW Belt cleanly west of Fuel Farm, SE Rim)
        MicrocosmZone { x0: 176, y0: 6, x1: 234, y1: 80, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 54, y0: 6, x1: 93, y1: 34, theme: DistrictTheme::Deadwood },
        MicrocosmZone { x0: 194, y0: 202, x1: 234, y1: 234, theme: DistrictTheme::Deadwood },
        // Spaced Rust-Canyon Basalt Crags Gorges (West Canyon Rim, SE Canyon Gorge)
        MicrocosmZone { x0: 36, y0: 152, x1: 88, y1: 178, theme: DistrictTheme::RockyCrags },
        MicrocosmZone { x0: 158, y0: 186, x1: 192, y1: 214, theme: DistrictTheme::RockyCrags },
        // Shattered Industrial Ruin Quarters (NW Assembly Plant, North Fuel Village, East Turbine Ruins, South Canyon Ruin Block)
        MicrocosmZone { x0: 56, y0: 52, x1: 78, y1: 74, theme: DistrictTheme::UrbanRuins },
        MicrocosmZone { x0: 130, y0: 22, x1: 164, y1: 62, theme: DistrictTheme::UrbanRuins },
        MicrocosmZone { x0: 164, y0: 108, x1: 184, y1: 128, theme: DistrictTheme::UrbanRuins },
        MicrocosmZone { x0: 142, y0: 190, x1: 160, y1: 208, theme: DistrictTheme::UrbanRuins },
        // Central Airbase Fortified Runway Redoubt
        MicrocosmZone { x0: 78, y0: 46, x1: 162, y1: 156, theme: DistrictTheme::MilitaryBase },
    ];

    let zones: &[MicrocosmZone] = match (map_id as usize) % NUM_MAPS {
        0 => &MAP0_ZONES,
        1 => &MAP1_ZONES,
        _ => &MAP2_ZONES,
    };
    let x = tx as i32;
    let y = ty as i32;
    for z in zones {
        if x >= z.x0 && x <= z.x1 && y >= z.y0 && y <= z.y1 {
            return z.theme;
        }
    }
    DistrictTheme::OldBattlefield
}

/// Continuous high-voltage electrical transmission pylon corridors across barren open stretches!
/// Each sub-slice is ONE ordered power line; consecutive standing nodes link with catenary cables.
pub fn map_pylon_corridors(map_id: i32) -> &'static [&'static [PylonNode]] {
    // Map 0: Northern line runs cleanly off Farmstead #3 and steps down into the East HV Substation (192, 66)!
    static MAP0_LINE_N: [PylonNode; 11] = [
        PylonNode { tx: 14, ty: 78, fallen: false },
        PylonNode { tx: 32, ty: 72, fallen: false },
        PylonNode { tx: 52, ty: 66, fallen: false },
        PylonNode { tx: 72, ty: 62, fallen: false },
        PylonNode { tx: 90, ty: 58, fallen: false },
        PylonNode { tx: 106, ty: 58, fallen: true },
        PylonNode { tx: 132, ty: 60, fallen: false },
        PylonNode { tx: 164, ty: 58, fallen: false }, // Cleanly east of NE Riverbend Farmstead #3!
        PylonNode { tx: 181, ty: 62, fallen: false }, // Approaches East HV Substation (192, 66)!
        PylonNode { tx: 204, ty: 64, fallen: false }, // Steps out east of HV Substation!
        PylonNode { tx: 226, ty: 66, fallen: false },
    ];
    static MAP0_LINE_S: [PylonNode; 10] = [
        PylonNode { tx: 16, ty: 178, fallen: false },
        PylonNode { tx: 40, ty: 178, fallen: false },
        PylonNode { tx: 56, ty: 170, fallen: false },
        PylonNode { tx: 76, ty: 168, fallen: false },
        PylonNode { tx: 98, ty: 170, fallen: true },
        PylonNode { tx: 118, ty: 174, fallen: false },
        PylonNode { tx: 138, ty: 172, fallen: false },
        PylonNode { tx: 156, ty: 176, fallen: true },
        PylonNode { tx: 186, ty: 176, fallen: false },
        PylonNode { tx: 210, ty: 180, fallen: false },
    ];
    static MAP0_LINES: [&[PylonNode]; 2] = [&MAP0_LINE_N, &MAP0_LINE_S];

    // Map 1: Northern line clears West Basin Farmstead #1 and steps straight into North Slag Dam HV Substation (158, 32)!
    static MAP1_LINE_N: [PylonNode; 11] = [
        PylonNode { tx: 9,  ty: 78, fallen: false }, // Cleanly west/south of Farmstead #1!
        PylonNode { tx: 28, ty: 52, fallen: false }, // Cleanly north of Farmstead #1!
        PylonNode { tx: 46, ty: 48, fallen: false },
        PylonNode { tx: 66, ty: 26, fallen: false },
        PylonNode { tx: 86, ty: 22, fallen: true },
        PylonNode { tx: 114, ty: 24, fallen: false },
        PylonNode { tx: 134, ty: 22, fallen: false },
        PylonNode { tx: 147, ty: 28, fallen: false }, // Approaches North HV Substation (158, 32)!
        PylonNode { tx: 170, ty: 34, fallen: false }, // Steps out east of HV Substation!
        PylonNode { tx: 196, ty: 44, fallen: false },
        PylonNode { tx: 218, ty: 40, fallen: false },
    ];
    static MAP1_LINE_S: [PylonNode; 11] = [
        PylonNode { tx: 14, ty: 148, fallen: false },
        PylonNode { tx: 32, ty: 146, fallen: false },
        PylonNode { tx: 52, ty: 138, fallen: false },
        PylonNode { tx: 72, ty: 134, fallen: false },
        PylonNode { tx: 92, ty: 132, fallen: true },
        PylonNode { tx: 114, ty: 146, fallen: false },
        PylonNode { tx: 134, ty: 154, fallen: false },
        PylonNode { tx: 158, ty: 150, fallen: true },
        PylonNode { tx: 178, ty: 154, fallen: false },
        PylonNode { tx: 198, ty: 152, fallen: false },
        PylonNode { tx: 222, ty: 154, fallen: false },
    ];
    static MAP1_LINES: [&[PylonNode]; 2] = [&MAP1_LINE_N, &MAP1_LINE_S];

    // Map 2: Northern line skirts north of Aviation Fuel Tank Farm; Southern line steps through Airbase HV Substation (162, 146)
    // and stays cleanly south of East Radar CarPark!
    static MAP2_LINE_N: [PylonNode; 10] = [
        PylonNode { tx: 14, ty: 34, fallen: false }, // Cleanly south of Farmstead #1!
        PylonNode { tx: 34, ty: 26, fallen: false },
        PylonNode { tx: 56, ty: 22, fallen: false },
        PylonNode { tx: 78, ty: 14, fallen: false },
        PylonNode { tx: 96, ty: 13, fallen: true },  // Cleanly north of Aviation Fuel Tank Farm!
        PylonNode { tx: 126, ty: 14, fallen: false },
        PylonNode { tx: 156, ty: 26, fallen: false },
        PylonNode { tx: 178, ty: 32, fallen: true },
        PylonNode { tx: 200, ty: 34, fallen: false },
        PylonNode { tx: 222, ty: 34, fallen: false },
    ];
    static MAP2_LINE_S: [PylonNode; 10] = [
        PylonNode { tx: 14, ty: 146, fallen: false },
        PylonNode { tx: 34, ty: 152, fallen: false },
        PylonNode { tx: 54, ty: 158, fallen: false },
        PylonNode { tx: 74, ty: 162, fallen: false },
        PylonNode { tx: 96, ty: 162, fallen: true },
        PylonNode { tx: 118, ty: 164, fallen: false },
        PylonNode { tx: 148, ty: 165, fallen: false }, // Approaches Airbase HV Substation (162, 165)!
        PylonNode { tx: 174, ty: 165, fallen: false }, // Steps out east of HV Substation!
        PylonNode { tx: 194, ty: 164, fallen: false }, // Cleanly south of East Radar CarPark & Ops HQ!
        PylonNode { tx: 222, ty: 174, fallen: false },
    ];
    static MAP2_LINES: [&[PylonNode]; 2] = [&MAP2_LINE_N, &MAP2_LINE_S];

    match (map_id as usize) % NUM_MAPS {
        0 => &MAP0_LINES,
        1 => &MAP1_LINES,
        _ => &MAP2_LINES,
    }
}

/// Iconic multi-tile 3D microcosm focal pieces, directional corner ruins, civic/industrial utility structures:
///   11=ruin_wall_maze, 12=ruin_collapsed_arch, 13=destroyed_factory, 14=fallen_skyscraper,
///   22/27=North corner (∧ A/B), 28/29=East corner (> A/B), 30/31=South corner (∨ A/B), 32/33=West corner (< A/B),
///   23=gantry_crane, 24=ruined_silo, 25=overhead_pipe_rack, 26=fallen_mech_wreck,
///   61..68=outer/interior ruin walls,
///   109=util_clarifier_sludge, 110=util_clarifier_toxic, 111=util_aeration_basin,
///   112=util_transformer_bank, 113=util_switchgear_rack, 114=util_fuel_tank_cyl,
///   115=util_fuel_sphere, 116=util_rail_boxcar, 117=util_rail_flatcar, 118=util_timber_stacks
pub fn map_ruin_landmarks(map_id: i32) -> &'static [RuinLandmark] {
    static MAP0_RUINS: [RuinLandmark; 38] = [
        // 1. West-Bank Urban Skyscraper Ruin Quarter (Well-spaced asymmetric shattered tower block!)
        RuinLandmark { tx: 100, ty: 130, cover_idx: 22 }, // North urban apartment corner (∧ A)
        RuinLandmark { tx: 111, ty: 130, cover_idx: 28 }, // East stairwell office corner (> A)
        RuinLandmark { tx: 105, ty: 130, cover_idx: 61 }, // North 2F blown-out outer facade (\)
        RuinLandmark { tx: 100, ty: 136, cover_idx: 65 }, // Interior destroyed partition wall (\)
        RuinLandmark { tx: 111, ty: 138, cover_idx: 30 }, // South-east blasted storefront stub (∨ A)
        RuinLandmark { tx: 106, ty: 135, cover_idx: 14 }, // Fallen Skyscraper centerpiece!
        // 2. East Bravo Destroyed Factory Quarter (Road-free plot at (178, 88))
        RuinLandmark { tx: 173, ty: 84,  cover_idx: 27 }, // North bombed brick factory corner (∧ B)
        RuinLandmark { tx: 182, ty: 92,  cover_idx: 31 }, // South industrial gate pier corner (∨ B)
        RuinLandmark { tx: 173, ty: 92,  cover_idx: 33 }, // West brick/steel workshop corner (< B)
        RuinLandmark { tx: 173, ty: 88,  cover_idx: 64 }, // West 1F front outer ruin wall (/)
        RuinLandmark { tx: 178, ty: 88,  cover_idx: 13 }, // Destroyed Factory centerpiece!
        RuinLandmark { tx: 183, ty: 85,  cover_idx: 24 }, // Ruined Chemical Silo flank
        // 3. South Blackwood Shattered Mill Quarter (Cleanly west of Spine #6 at (126, 179))
        RuinLandmark { tx: 131, ty: 175, cover_idx: 29 }, // East fortified warehouse corner (> B)
        RuinLandmark { tx: 121, ty: 183, cover_idx: 32 }, // West tenement corner (< A)
        RuinLandmark { tx: 126, ty: 184, cover_idx: 63 }, // South 1F front ruin wall (\)
        RuinLandmark { tx: 121, ty: 178, cover_idx: 66 }, // Interior doorway partition wall (/)
        RuinLandmark { tx: 131, ty: 183, cover_idx: 68 }, // Interior collapsed column
        RuinLandmark { tx: 126, ty: 179, cover_idx: 13 }, // Destroyed Mill Factory!
        // 4. Container & Salvage Depot Centerpieces
        RuinLandmark { tx: 71,  ty: 118, cover_idx: 23 }, // West River Dockyard Gantry Crane!
        RuinLandmark { tx: 66,  ty: 122, cover_idx: 25 }, // West Dockyard Overhead Pipe Rack
        RuinLandmark { tx: 193, ty: 132, cover_idx: 23 }, // East Railhead Gantry Crane!
        RuinLandmark { tx: 188, ty: 138, cover_idx: 25 }, // East Railhead Pipe Bridge
        // 5. Old Battlefield & Approach Landmarks
        RuinLandmark { tx: 84,  ty: 84,  cover_idx: 26 }, // Old Battlefield Fallen Mech Wreck!
        RuinLandmark { tx: 88,  ty: 61,  cover_idx: 12 }, // Kestrel Approach Shattered Gate Arch
        RuinLandmark { tx: 154, ty: 131, cover_idx: 11 }, // Midfield Ruin Wall Anchor
        // 6. Riverbend Municipal Sewage & Water Treatment Works (`cx=146, cy=82`!)
        RuinLandmark { tx: 140, ty: 80,  cover_idx: 109 }, // Circular Sewage Clarifier Basin #1
        RuinLandmark { tx: 146, ty: 80,  cover_idx: 109 }, // Circular Sewage Clarifier Basin #2
        RuinLandmark { tx: 140, ty: 86,  cover_idx: 111 }, // Rectangular Wastewater Aeration Channels
        RuinLandmark { tx: 152, ty: 85,  cover_idx: 25 },  // Effluent Pipe Manifold Bridge
        // 7. East High-Voltage Electrical Substation (`cx=192, cy=66`, anchored to `MAP0_LINE_N`!)
        RuinLandmark { tx: 188, ty: 64,  cover_idx: 112 }, // HV Step-Down Transformer Bank #1
        RuinLandmark { tx: 195, ty: 64,  cover_idx: 113 }, // HV Steel Lattice Switchgear Busbar Gantry
        RuinLandmark { tx: 188, ty: 69,  cover_idx: 112 }, // HV Step-Down Transformer Bank #2
        // 8. Eastern Freight Railway Rolling Stock (`CHARLIE // EAST RAIL` y=147 main line & y=151 siding!)
        RuinLandmark { tx: 188, ty: 151, cover_idx: 116 }, // Rusted Freight Boxcar on loading siding
        RuinLandmark { tx: 196, ty: 151, cover_idx: 117 }, // Steel I-Beam Freight Flatcar on siding
        RuinLandmark { tx: 204, ty: 147, cover_idx: 116 }, // Freight Boxcar at Charlie Rail Terminal
        RuinLandmark { tx: 222, ty: 147, cover_idx: 117 }, // Outbound Freight Flatcar heading east
        // 9. Industrial Storage Anchors (South Railhead Annex & SW Foundry Works)
        RuinLandmark { tx: 182, ty: 158, cover_idx: 115 }, // South Railhead Pressurized Hortonsphere
        RuinLandmark { tx: 46,  ty: 198, cover_idx: 114 }, // SW Foundry Fuel/Coolant Tank
    ];
    static MAP1_RUINS: [RuinLandmark; 34] = [
        // 1. East Darkwood Fallen Skyscraper Quarter (`(156, 132)`)
        RuinLandmark { tx: 151, ty: 128, cover_idx: 22 }, // North apartment corner (∧ A)
        RuinLandmark { tx: 161, ty: 136, cover_idx: 30 }, // South storefront corner (∨ A)
        RuinLandmark { tx: 151, ty: 136, cover_idx: 32 }, // West tenement corner (< A)
        RuinLandmark { tx: 161, ty: 131, cover_idx: 62 }, // East 2F outer facade (/)
        RuinLandmark { tx: 156, ty: 127, cover_idx: 65 }, // Interior partition wall (\)
        RuinLandmark { tx: 156, ty: 132, cover_idx: 14 }, // Fallen Skyscraper centerpiece!
        // 2. South Quarry Destroyed Mill Quarter (`(122, 184)`)
        RuinLandmark { tx: 117, ty: 180, cover_idx: 27 }, // North brick factory corner (∧ B)
        RuinLandmark { tx: 127, ty: 180, cover_idx: 29 }, // East warehouse corner (> B)
        RuinLandmark { tx: 117, ty: 188, cover_idx: 33 }, // West workshop corner (< B)
        RuinLandmark { tx: 122, ty: 179, cover_idx: 61 }, // North outer factory facade (\)
        RuinLandmark { tx: 127, ty: 188, cover_idx: 68 }, // Interior collapsed girder column
        RuinLandmark { tx: 122, ty: 184, cover_idx: 13 }, // Destroyed Mill Factory!
        RuinLandmark { tx: 128, ty: 184, cover_idx: 24 }, // Ruined Chemical Silo!
        // 3. North Darkwood Shattered Outpost Ruins
        RuinLandmark { tx: 114, ty: 100, cover_idx: 28 }, // East office stairwell corner (> A)
        // 4. West Basin & South Quarry Depot Centerpieces
        RuinLandmark { tx: 20,  ty: 133, cover_idx: 23 }, // West Basin Depot Gantry Crane!
        RuinLandmark { tx: 25,  ty: 138, cover_idx: 25 }, // West Basin Overhead Pipe Rack
        RuinLandmark { tx: 106, ty: 206, cover_idx: 23 }, // South Quarry Salvage Gantry Crane
        RuinLandmark { tx: 146, ty: 44,  cover_idx: 12 }, // North Dam Collapsed Concrete Arch
        RuinLandmark { tx: 134, ty: 32,  cover_idx: 24 }, // North Dam Ruined Cooling Silo
        // 5. East Clearing Old Battlefield No-Man's-Land
        RuinLandmark { tx: 162, ty: 108, cover_idx: 26 }, // Old Battlefield Fallen Mech Wreck!
        RuinLandmark { tx: 168, ty: 100, cover_idx: 68 }, // Shattered Concrete Column
        RuinLandmark { tx: 84,  ty: 124, cover_idx: 11 }, // West Darkwood Approach Ruin Anchor
        // 6. North Slag Dam Toxic Chemical Effluent & Water Treatment Plant (`cx=122, cy=54`, NE shore of Toxic Lake!)
        RuinLandmark { tx: 116, ty: 51,  cover_idx: 110 }, // Giant Circular Toxic-Olive Clarifier #1
        RuinLandmark { tx: 122, ty: 51,  cover_idx: 110 }, // Giant Circular Toxic-Olive Clarifier #2
        RuinLandmark { tx: 116, ty: 58,  cover_idx: 111 }, // Rectangular Wastewater Aeration Channels
        RuinLandmark { tx: 128, ty: 57,  cover_idx: 115 }, // Pressurized Chemical Hortonsphere Tank
        RuinLandmark { tx: 122, ty: 59,  cover_idx: 25 },  // Effluent Discharge Pipe Bridge
        // 7. North Slag Dam HV Electrical Substation (`cx=158, cy=32`, anchored to `MAP1_LINE_N`!)
        RuinLandmark { tx: 154, ty: 30,  cover_idx: 112 }, // HV Step-Down Transformer Bank #1
        RuinLandmark { tx: 161, ty: 30,  cover_idx: 113 }, // HV Steel Lattice Switchgear Busbar Gantry
        RuinLandmark { tx: 154, ty: 35,  cover_idx: 112 }, // HV Step-Down Transformer Bank #2
        // 8. Alpha West Sawmill Stacked Deadwood Timber & Lumber Yards!
        RuinLandmark { tx: 31,  ty: 154, cover_idx: 118 }, // North Sawmill Log & Lumber Stack #1
        RuinLandmark { tx: 31,  ty: 161, cover_idx: 118 }, // North Sawmill Log & Lumber Stack #2
        RuinLandmark { tx: 48,  ty: 176, cover_idx: 118 }, // South Sawmill Lumber Yard #3
        RuinLandmark { tx: 55,  ty: 176, cover_idx: 118 }, // South Sawmill Lumber Yard #4
    ];
    static MAP2_RUINS: [RuinLandmark; 33] = [
        // 1. NW Bombed Assembly Plant Quarter
        RuinLandmark { tx: 64,  ty: 59,  cover_idx: 27 }, // North brick factory corner (∧ B)
        RuinLandmark { tx: 74,  ty: 67,  cover_idx: 31 }, // South industrial gate corner (∨ B)
        RuinLandmark { tx: 64,  ty: 67,  cover_idx: 33 }, // West workshop corner (< B)
        RuinLandmark { tx: 69,  ty: 58,  cover_idx: 61 }, // North 2F outer facade (\)
        RuinLandmark { tx: 64,  ty: 63,  cover_idx: 67 }, // Interior room T-junction
        RuinLandmark { tx: 74,  ty: 61,  cover_idx: 68 }, // Interior collapsed girder column
        RuinLandmark { tx: 69,  ty: 63,  cover_idx: 13 }, // Destroyed Assembly Factory!
        // 2. East Airbase Destroyed Turbine Quarter (`(174, 118)`)
        RuinLandmark { tx: 179, ty: 114, cover_idx: 28 }, // East office stairwell corner (> A)
        RuinLandmark { tx: 169, ty: 122, cover_idx: 32 }, // West tenement corner (< A)
        RuinLandmark { tx: 174, ty: 123, cover_idx: 63 }, // South 1F front ruin wall (\)
        RuinLandmark { tx: 169, ty: 115, cover_idx: 65 }, // Interior partition wall (\)
        RuinLandmark { tx: 174, ty: 118, cover_idx: 13 }, // Destroyed Turbine Factory!
        RuinLandmark { tx: 180, ty: 122, cover_idx: 24 }, // Ruined Fuel Silo
        // 3. South Canyon Town Ruin Block (`(152, 198)`)
        RuinLandmark { tx: 148, ty: 195, cover_idx: 22 }, // North urban apartment corner (∧ A)
        RuinLandmark { tx: 156, ty: 201, cover_idx: 30 }, // South storefront corner (∨ A)
        RuinLandmark { tx: 152, ty: 194, cover_idx: 61 }, // North outer facade (\)
        RuinLandmark { tx: 152, ty: 199, cover_idx: 67 }, // Interior destroyed T-wall!
        // 4. Runway Center Crashed Control Tower & Approaches
        RuinLandmark { tx: 125, ty: 102, cover_idx: 29 }, // East warehouse ruin shell (> B)
        RuinLandmark { tx: 131, ty: 105, cover_idx: 14 }, // Fallen Control Skyscraper!
        RuinLandmark { tx: 135, ty: 109, cover_idx: 63 }, // Front blasted storefront wall (\)
        RuinLandmark { tx: 126, ty: 108, cover_idx: 68 }, // Collapsed Control Column
        // 5. East Boneyard & West Hangar Salvage Depot Centerpieces
        RuinLandmark { tx: 176, ty: 93,  cover_idx: 23 }, // East Boneyard Gantry Crane!
        RuinLandmark { tx: 181, ty: 97,  cover_idx: 25 }, // East Boneyard Overhead Pipe Rack
        RuinLandmark { tx: 42,  ty: 138, cover_idx: 23 }, // West Hangar Depot Gantry Crane!
        // 6. North Aviation Fuel Tank Farm (`cx=112, cy=26`, inside `NORTH // FUEL DEPOT +3`!)
        RuinLandmark { tx: 104, ty: 24,  cover_idx: 114 }, // Aviation Fuel Tank #1
        RuinLandmark { tx: 111, ty: 24,  cover_idx: 114 }, // Aviation Fuel Tank #2
        RuinLandmark { tx: 118, ty: 24,  cover_idx: 114 }, // Aviation Fuel Tank #3
        RuinLandmark { tx: 106, ty: 31,  cover_idx: 115 }, // Pressurized Aviation Gas Sphere #1
        RuinLandmark { tx: 114, ty: 31,  cover_idx: 115 }, // Pressurized Aviation Gas Sphere #2
        RuinLandmark { tx: 121, ty: 30,  cover_idx: 25 },  // Fuel Manifold Pipe Rack
        // 7. Airbase High-Voltage Electrical Substation (`cx=162, cy=165`, cleanly south of Hwy #0 & off runway!)
        RuinLandmark { tx: 158, ty: 163, cover_idx: 112 }, // HV Step-Down Transformer Bank #1
        RuinLandmark { tx: 165, ty: 163, cover_idx: 113 }, // HV Steel Lattice Switchgear Busbar Gantry
        RuinLandmark { tx: 158, ty: 168, cover_idx: 112 }, // HV Step-Down Transformer Bank #2
    ];
    match (map_id as usize) % NUM_MAPS {
        0 => &MAP0_RUINS,
        1 => &MAP1_RUINS,
        _ => &MAP2_RUINS,
    }
}

/// Hand-placed strategic concrete infantry pillboxes covering open approaches, river fords,
/// canyon crossings, and airfield kill-zones where NO urban buildings exist!
#[derive(Clone, Copy, Debug)]
pub struct StrategicPillbox {
    pub tx: i32,
    pub ty: i32,
}

pub fn map_strategic_pillboxes(map_id: i32) -> &'static [StrategicPillbox] {
    static MAP0_PILLBOXES: [StrategicPillbox; 3] = [
        StrategicPillbox { tx: 74,  ty: 38 },  // Kestrel Military Redoubt open south kill-zone (clear of sandbags!)
        StrategicPillbox { tx: 154, ty: 155 }, // Open barren south gap between Bravo & Blackwood (clear of road!)
        StrategicPillbox { tx: 58,  ty: 84 },  // West open valley overlooking Central-North trenches
    ];
    static MAP1_PILLBOXES: [StrategicPillbox; 3] = [
        StrategicPillbox { tx: 144, ty: 61 },  // North Timber Dam open southern firing field (clear of road & foxholes!)
        StrategicPillbox { tx: 114, ty: 150 }, // Open southern land-bridge neck between the two toxic ponds
        StrategicPillbox { tx: 166, ty: 88 },  // Open East Clearing kill-zone
    ];
    static MAP2_PILLBOXES: [StrategicPillbox; 2] = [
        StrategicPillbox { tx: 88,  ty: 66 },  // NW Runway Redoubt open diagonal tarmac apron (clear of hangars!)
        StrategicPillbox { tx: 120, ty: 144 }, // Open South Apron overlooking runway & canyon approach (clear of paint line!)
    ];
    match (map_id as usize) % NUM_MAPS {
        0 => &MAP0_PILLBOXES,
        1 => &MAP1_PILLBOXES,
        _ => &MAP2_PILLBOXES,
    }
}

/// Shared single-source-of-truth clearance guard used identically by `finalize_map_geometry` (collision)
/// AND `framebuffer.rs` (rendering) so landmarks & strategic pillboxes NEVER overlap buildings, roads, or water!
#[inline]
pub fn landmark_pos_clear(s: &SimState, tx: i32, ty: i32, pad: i32) -> bool {
    let p = pad.max(0);
    if tx < 3 + p || ty < 3 + p || tx >= MAP_W as i32 - 3 - p || ty >= MAP_H as i32 - 3 - p {
        return false;
    }
    for dy in -p..=p {
        let row = ((ty + dy) as usize) * MAP_W;
        for dx in -p..=p {
            let tt = s.tile_type[row + ((tx + dx) as usize)];
            if matches!(tt, TERRAIN_BUILDING | TERRAIN_WATER | TERRAIN_FORD | TERRAIN_ROAD | TERRAIN_RAMP) {
                return false;
            }
        }
    }
    true
}

/// Shared single-source-of-truth power-grid pylon tile resolver used identically by `finalize_map_geometry`
/// (stamping vehicle-blocking `TERRAIN_RUIN` under standing pylons) AND `framebuffer.rs` (drawing pylon towers + cables)!
/// Strictly rejects buildings, roads, walls, water, tarmac, ALL UrbanFeatures (CarParks/Squares), Farmsteads & Landmarks!
pub fn resolve_pylon_tile(s: &SimState, tx: i32, ty: i32) -> Option<(i32, i32)> {
    const NUDGES: [(i32, i32); 9] = [
        (0, 0), (0, -1), (0, 1), (-1, 0), (1, 0), (0, -2), (0, 2), (-2, 0), (2, 0),
    ];
    let feats = map_urban_features(s.map_id);
    let farms = map_farmsteads(s.map_id);
    let landmarks = map_ruin_landmarks(s.map_id);
    'cand: for &(dx, dy) in &NUDGES {
        let px = tx + dx;
        let py = ty + dy;
        if px < 4 || py < 4 || px >= MAP_W as i32 - 4 || py >= MAP_H as i32 - 4 {
            continue;
        }
        let center_t = s.tile_type[(py as usize) * MAP_W + (px as usize)];
        if matches!(
            center_t,
            TERRAIN_BUILDING | TERRAIN_WATER | TERRAIN_FORD | TERRAIN_ROAD | TERRAIN_RAMP | TERRAIN_WALL | TERRAIN_TARMAC
        ) {
            continue;
        }
        // Reject ANY CarPark / MainSquare / PocketPark (+1 tile pad)
        for f in feats {
            if px >= f.x0 - 1 && px < f.x0 + f.w + 1 && py >= f.y0 - 1 && py < f.y0 + f.h + 1 {
                continue 'cand;
            }
        }
        // Reject ANY Farmstead paddock (+2 tile pad so pylons never clip iron fences!)
        for fs in farms {
            if (px - fs.cx).abs() <= 9 && (py - fs.cy).abs() <= 8 {
                continue 'cand;
            }
        }
        // Reject ANY multi-tile landmark / mech wreck / clarifier / fuel tank within 4 tiles
        for lm in landmarks {
            if (px - lm.tx).abs() <= 3 && (py - lm.ty).abs() <= 3 {
                continue 'cand;
            }
        }
        // Keep a 1-tile clearance ring off buildings, roads, walls & water so pylon legs never clip!
        let mut clear = true;
        'ring: for ry in -1..=1 {
            let row = ((py + ry) as usize) * MAP_W;
            for rx in -1..=1 {
                if rx == 0 && ry == 0 { continue; }
                let nt = s.tile_type[row + ((px + rx) as usize)];
                if matches!(nt, TERRAIN_BUILDING | TERRAIN_WATER | TERRAIN_FORD | TERRAIN_ROAD | TERRAIN_RAMP | TERRAIN_WALL) {
                    clear = false;
                    break 'ring;
                }
            }
        }
        if clear {
            return Some((px, py));
        }
    }
    None
}

pub struct MapSpec {
    pub id: usize,
    pub code: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub sectors: [SectorDef; NUM_SECTORS],
    pub blue_entry: [(i32, i32); 3], // 3 reinforcement entry highways (West)
    pub red_entry: [(i32, i32); 3],  // 3 reinforcement entry highways (East)
}

/// Continuous world-space curved road / highway / country-ford-track spline (100% off-grid!).
/// Used identically by `build_map` (for exact tile speed/bridge/ford rasterization) AND
/// `render_continuous_iso_terrain` (for 2x hi-res curved asphalt, bridges, curbs & rocky fords!).
#[derive(Clone)]
pub struct RoadSpline {
    pub pts: Vec<(f32, f32)>,   // Dense Catmull-Rom polyline in world pixels
    pub half_w_px: f32,         // Half-width in world px (~17 highway, ~13 avenue, ~9.5 dirt/ford)
    pub is_dirt: bool,          // true = rutted mud/gravel rural lane; false = wet paved asphalt
    pub is_bridge_capable: bool,// true = spans deep water with a concrete parapet bridge
    pub is_ford_capable: bool,  // true = dips across deep water as a shallow rocky RIVER FORD!
}

/// Straight heavy freight railway track segments `(tx0, tx1, ty)` rendered at 2x hi-res in `landscape.rs`
/// (crushed granite ballast, creosote timber sleepers & twin weathered steel rails) and populated with
/// weathered freight boxcars (`COVER 116`) & flatcars (`COVER 117`) in `map_ruin_landmarks`!
pub fn map_rail_splines(map_id: i32) -> &'static [(f32, f32, f32)] {
    // Map 0 (`CHARLIE // EAST RAIL`): Main eastern freight railhead line (`y=147`) + parallel loading siding (`y=151`)!
    static MAP0_RAILS: [(f32, f32, f32); 2] = [
        (171.0, 239.5, 147.0),
        (181.0, 214.0, 151.0),
    ];
    match (map_id as usize) % NUM_MAPS {
        0 => &MAP0_RAILS,
        _ => &[],
    }
}

/// Sample a silky-smooth Catmull-Rom spline through control waypoints given in tile coordinates.
fn sample_catmull_rom(ctrl_tiles: &[(f32, f32)], segs_per_span: usize) -> Vec<(f32, f32)> {
    let n = ctrl_tiles.len();
    if n < 2 { return Vec::new(); }
    let mut out = Vec::with_capacity((n - 1) * segs_per_span + 1);
    let get = |idx: isize| -> (f32, f32) {
        let clamped = idx.clamp(0, (n as isize) - 1) as usize;
        (ctrl_tiles[clamped].0 * (TILE_PX as f32) + 8.0, ctrl_tiles[clamped].1 * (TILE_PX as f32) + 8.0)
    };
    for i in 0..(n - 1) {
        let p0 = get(i as isize - 1);
        let p1 = get(i as isize);
        let p2 = get(i as isize + 1);
        let p3 = get(i as isize + 2);
        let steps = segs_per_span.max(2);
        for s in 0..steps {
            let t = (s as f32) / (steps as f32);
            let t2 = t * t;
            let t3 = t2 * t;
            let x = 0.5 * (
                (2.0 * p1.0)
                + (-p0.0 + p2.0) * t
                + (2.0 * p0.0 - 5.0 * p1.0 + 4.0 * p2.0 - p3.0) * t2
                + (-p0.0 + 3.0 * p1.0 - 3.0 * p2.0 + p3.0) * t3
            );
            let y = 0.5 * (
                (2.0 * p1.1)
                + (-p0.1 + p2.1) * t
                + (2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1) * t2
                + (-p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1) * t3
            );
            out.push((x.clamp(0.0, (WORLD_W_PX - 1) as f32), y.clamp(0.0, (WORLD_H_PX - 1) as f32)));
        }
    }
    out.push(get((n - 1) as isize));
    out
}

// ============================================================================
// Exact Analytic River Centerlines & 90-Degree Perpendicular Ford Generators!
// ============================================================================

/// Map 2 (`BLACKOUT AIRFIELD`) shared diagonal runway & cross-taxiway geometry (tiles: x0, y0, x1, y1, half_w_tiles).
/// Shared identically by `maps.rs` (tarmac + parcel exclusion), `landscape.rs` (aligned diagonal
/// centerline/threshold markings), `audit_maps.rs` & `tests/determinism.rs`!
pub const MAP2_RUNWAY_MAIN: (f32, f32, f32, f32, f32) = (58.0, 82.0, 172.0, 140.0, 10.0);
pub const MAP2_RUNWAY_CROSS: (f32, f32, f32, f32, f32) = (84.0, 128.0, 138.0, 86.0, 6.0);

#[inline]
pub fn dist_point_to_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len2 = (dx * dx + dy * dy).max(1e-6);
    let t = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
    (px - (ax + dx * t)).hypot(py - (ay + dy * t))
}

/// Map 0 (`FULDA SPRAWL`) asymmetric diagonal S-river: NE `(164, 0)` -> Center-West `(98, 122)` -> SW `(66, 239)`.
#[inline]
fn map0_river_x(y: f32) -> f32 {
    162.0 - (y * 94.0 / 240.0) - (y * 0.036 - 0.85).sin() * 14.0 + (y * 0.078).cos() * 4.5
}

/// Map 1 (`BLACK FOREST // DARK STREAM`) northern inlet river feeding NW Dark Forest Lake (`y = 0..56`).
#[inline]
fn map1_north_inlet_x(y: f32) -> f32 {
    108.0 - (y * 10.0 / 56.0) + (y * 0.08).sin() * 6.0
}

/// Map 1 (`BLACK FOREST // DARK STREAM`) southern outflow river draining SE Mill Pond (`y = 186..239`).
#[inline]
fn map1_south_outflow_x(y: f32) -> f32 {
    144.0 - ((y - 186.0) * 16.0 / 54.0) + ((y - 186.0) * 0.09).sin() * 5.0
}

/// Map 2 (`BLACKOUT AIRFIELD`) winding southern canyon river running W -> E (`x = 0..239`, `y ~ 166..204`).
#[inline]
fn map2_canyon_y(x: f32) -> f32 {
    174.0 + (x * 16.0 / 240.0) + (x * 0.038 - 0.6).sin() * 14.0 - (x * 0.085).cos() * 4.0
}

/// Compute 3 waypoints crossing a N->S river `x = f(y)` at an EXACT 90-degree perpendicular angle!
fn perp_ford_ns<F: Fn(f32) -> f32>(river_x: F, yc: f32, span: f32) -> [(f32, f32); 3] {
    let xc = river_x(yc);
    let dx_dy = (river_x(yc + 1.0) - river_x(yc - 1.0)) * 0.5;
    let len = (1.0 + dx_dy * dx_dy).sqrt();
    let nx = 1.0 / len;
    let ny = -dx_dy / len;
    [(xc - nx * span, yc - ny * span), (xc, yc), (xc + nx * span, yc + ny * span)]
}

/// Compute 3 waypoints crossing a W->E river `y = f(x)` at an EXACT 90-degree perpendicular angle!
fn perp_ford_ew<F: Fn(f32) -> f32>(river_y: F, xc: f32, span: f32) -> [(f32, f32); 3] {
    let yc = river_y(xc);
    let dy_dx = (river_y(xc + 1.0) - river_y(xc - 1.0)) * 0.5;
    let len = (1.0 + dy_dx * dy_dx).sqrt();
    let nx = -dy_dx / len;
    let ny = 1.0 / len;
    [(xc - nx * span, yc - ny * span), (xc, yc), (xc + nx * span, yc + ny * span)]
}

/// Handcrafted localized urban fighting-area archetypes (used identically by `build_map` for
/// exact cover/clearance tiles AND by `landscape.rs` + `doodads.rs` for 2x hi-res street markings,
/// parked car rows, shattered square monuments, stacked scrapyard containers & park walkways!).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FeatureKind {
    MainSquare, // Desolate brutalist civic square framed by key 3F overwatch towers!
    CarPark,    // Multi-row painted asphalt car park with abandoned vehicles & mid-range CQB cover!
    JunkYard,   // Gritty fenced industrial scrap / mech-breaker yard with containers & CQB maze!
    PocketPark, // Overgrown urban memorial park / green stepping-stone cover inside the city!
}

#[derive(Clone, Copy)]
pub struct UrbanFeature {
    pub kind: FeatureKind,
    pub x0: i32,
    pub y0: i32,
    pub w: i32,
    pub h: i32,
    pub along_x: bool, // Parking stall / container bay orientation
}

const MAP0_FEATURES: [UrbanFeature; 5] = [
    // 1. Bravo Desolate Civic Main Square (cleanly south of Main Autobahn y=111, framed by 3F spires!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 133, y0: 116, w: 10, h: 9, along_x: true },
    // 2. West-Bank Shopping Mall Car Park (directly fronted by flagship Brutalist Mall on South curb!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 88,  y0: 129, w: 12, h: 8, along_x: true },
    // 3. Alpha Industrial Estate Shift Car Park (directly fronted by Alpha Mall / Shift HQ on North curb!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 24,  y0: 114, w: 11, h: 8, along_x: true },
    // 4. Charlie Commercial & Railhead Car Park (flanked flush by Mall & Office Block on West & East curbs!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 196, y0: 89,  w: 11, h: 8, along_x: true },
    // 5. Bravo East Memorial Pocket Park (east of East Cross-Street x=147!)
    UrbanFeature { kind: FeatureKind::PocketPark, x0: 151, y0: 118, w: 8,  h: 7, along_x: true },
];

const MAP1_FEATURES: [UrbanFeature; 5] = [
    // 1. Alpha West Sawmill Main Square (cleanly north of West Sawmill Hwy y=166!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 41,  y0: 152, w: 10, h: 8, along_x: true },
    // 2. Charlie Forest Outpost Main Square (cleanly north of NE Hwy y=76!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 191, y0: 60,  w: 10, h: 8, along_x: true },
    // 3. Darkwood Hub Central Market Square (cleanly north of Central Timber Hwy y=120!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 127, y0: 104, w: 10, h: 8, along_x: true },
    // 4. Darkwood Civic Mall Car Park (directly fronted by Brutalist Shopping Mall on East curb `(135,125)`!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 124, y0: 125, w: 10, h: 7, along_x: true },
    // 5. West Sawmill Memorial Clearing Park (cleanly west of West Arterial x=38!)
    UrbanFeature { kind: FeatureKind::PocketPark, x0: 22,  y0: 174, w: 8,  h: 7, along_x: true },
];

const MAP2_FEATURES: [UrbanFeature; 4] = [
    // 1. Airbase Passenger & Cargo Terminal Car Park (directly fronted by Airbase Terminal on North curb `(97,134)`!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 94,  y0: 138, w: 13, h: 8, along_x: true },
    // 2. West Hangar Operations Parade Square (cleanly east of West Connector #3 & south of Hwy #0!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 32,  y0: 110, w: 10, h: 8, along_x: true },
    // 3. East Radar Operations HQ Car Park (directly fronted by Radar Ops HQ on South & East curbs, zero pylons!)
    UrbanFeature { kind: FeatureKind::CarPark,    x0: 210, y0: 152, w: 11, h: 8, along_x: true },
    // 4. North Fuel Village Market Square (cleanly north of North Timber Hwy y=46!)
    UrbanFeature { kind: FeatureKind::MainSquare, x0: 134, y0: 30,  w: 10, h: 8, along_x: true },
];

pub fn map_urban_features(map_id: i32) -> &'static [UrbanFeature] {
    match (map_id as usize) % NUM_MAPS {
        0 => &MAP0_FEATURES,
        1 => &MAP1_FEATURES,
        _ => &MAP2_FEATURES,
    }
}

/// Handcrafted desolate post-apocalyptic farmstead (derelict stone farmhouse, weathered
/// corrugated barn/silo shed, rusted corrugated iron paddock fence, open dirt driveway & gatepost!).
/// Shared by `maps.rs` (placement + field exclusion), `landscape.rs` (muddy/gravel farmyard apron),
/// and `framebuffer.rs` (corrugated iron paddock fences & rusted 5-bar iron gatepost!).
#[derive(Clone, Copy)]
pub struct FarmsteadSpec {
    pub cx: i32,
    pub cy: i32,
    /// Entrance driveway side: `0=North`, `1=South`, `2=West`, `3=East`.
    pub open_dir: u8,
    pub salt: u32,
}

pub fn map_farmsteads(map_id: i32) -> &'static [FarmsteadSpec] {
    static MAP0_FARMS: [FarmsteadSpec; 4] = [
        FarmsteadSpec { cx: 22,  cy: 34,  open_dir: 1, salt: 7101 }, // NW Kestrel Farmstead (South lane -> Hwy #1)
        FarmsteadSpec { cx: 16,  cy: 88,  open_dir: 3, salt: 7102 }, // West Basin Farmstead (East lane -> Connector #3)
        FarmsteadSpec { cx: 148, cy: 58,  open_dir: 0, salt: 7103 }, // NE Riverbend Farmstead (North lane -> Hwy #1)
        FarmsteadSpec { cx: 106, cy: 210, open_dir: 0, salt: 7104 }, // South Basin Farmstead (North lane -> Hwy #2)
    ];
    static MAP1_FARMS: [FarmsteadSpec; 3] = [
        FarmsteadSpec { cx: 18,  cy: 66,  open_dir: 3, salt: 7201 }, // West Basin Farmstead (East lane -> Arterial #3)
        FarmsteadSpec { cx: 72,  cy: 98,  open_dir: 1, salt: 7202 }, // Mid-West Clearing Farmstead (South lane -> Track #8)
        FarmsteadSpec { cx: 222, cy: 100, open_dir: 2, salt: 7203 }, // East Clearing Farmstead (West lane -> Hwy #4)
    ];
    static MAP2_FARMS: [FarmsteadSpec; 3] = [
        FarmsteadSpec { cx: 18,  cy: 22,  open_dir: 1, salt: 7301 }, // NW Perimeter Farmstead (South lane -> Hwy #1)
        FarmsteadSpec { cx: 12,  cy: 128, open_dir: 3, salt: 7302 }, // West Fields Farmstead (East lane -> Connector #3)
        FarmsteadSpec { cx: 98,  cy: 198, open_dir: 1, salt: 7303 }, // South Canyon Terrace Farmstead (South lane -> Hwy #2)
    ];
    match (map_id as usize) % NUM_MAPS {
        0 => &MAP0_FARMS,
        1 => &MAP1_FARMS,
        _ => &MAP2_FARMS,
    }
}

/// Returns `true` if tile `(tx, ty)` lies inside any desolate farmstead compound (`±7 × ±6`).
#[inline]
pub fn is_in_farmstead(map_id: i32, tx: i32, ty: i32) -> bool {
    for fs in map_farmsteads(map_id) {
        if (tx - fs.cx).abs() <= 7 && (ty - fs.cy).abs() <= 6 {
            return true;
        }
    }
    false
}

/// Clean, real-world boundary type separating whole fields inside a road-contained farm estate.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DividerKind {
    Ditch,       // Continuous 3D-lit sunken muddy drainage ditch (passable, zero props)
    Hedgerow,    // Continuous unbroken withered deadwood hedgerow (ONE clean field entrance!)
    StoneBank,   // Continuous crumbled dry-stone & dead-briar bank (ONE clean field entrance!)
    SparseTrees, // Clean straight line of 3–5 evenly spaced gnarled deadwood trees + shallow ditch
}

/// One clean boundary-to-boundary internal dividing line splitting an enclosed road/river-bounded
/// farm estate into whole fields, with at most ONE purposeful field entrance at `gate_t`.
#[derive(Clone, Copy)]
pub struct FarmDivider {
    pub ax: f32,
    pub ay: f32,
    pub bx: f32,
    pub by: f32,
    pub kind: DividerKind,
    /// Normalized position (`0.0..1.0`) of the SINGLE field entrance opening along this divider (`< 0.0` = none).
    pub gate_t: f32,
}

/// One deliberate, compact rural farm estate strictly contained by the map's curving roads, dirt
/// lanes, and rivers (NEVER global background wallpaper — only ~5–10% of each theater!).
#[derive(Clone, Copy)]
pub struct FarmEstateSpec {
    pub seeds: &'static [(i32, i32)],
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub base_angle_deg: f32,
    pub dividers: &'static [FarmDivider],
    pub salt: u32,
}

/// Exact topological BFS raster of all road- & river-contained farm estates on a map.
/// Because BFS stops hard at every road spline, river, town, farmstead, and non-rural zone,
/// fields are MATHEMATICALLY GUARANTEED to match the exact curvature of enclosing roads/rivers
/// and NEVER cross or match across a road!
pub struct FarmEstateRaster {
    /// `0..estates.len()` if tile belongs to a flooded road-contained estate, else `255`.
    pub estate_id: Vec<u8>,
    /// Flood seed index (ensures opposite sides of an internal farm lane are distinct fields!).
    pub seed_id: Vec<u8>,
}

pub fn map_farm_estates(map_id: i32) -> &'static [FarmEstateSpec] {
    // Map 0: 4 compact road/river-contained farm estates (~10% of map; central plains stay pure wasteland!)
    static M0_D0: [FarmDivider; 2] = [
        FarmDivider { ax: 38.0, ay: 20.0, bx: 36.0, by: 54.0, kind: DividerKind::Hedgerow, gate_t: 0.78 },
        FarmDivider { ax: 4.0,  ay: 34.0, bx: 15.0, by: 34.0, kind: DividerKind::Ditch,    gate_t: -1.0 },
    ];
    static M0_D1: [FarmDivider; 2] = [
        FarmDivider { ax: 4.0, ay: 68.0,  bx: 34.0, by: 66.0,  kind: DividerKind::SparseTrees, gate_t: -1.0 },
        FarmDivider { ax: 4.0, ay: 108.0, bx: 40.0, by: 105.0, kind: DividerKind::StoneBank,   gate_t: 0.76 },
    ];
    static M0_D2: [FarmDivider; 2] = [
        FarmDivider { ax: 136.0, ay: 42.0, bx: 134.0, by: 74.0, kind: DividerKind::Ditch,    gate_t: -1.0 },
        FarmDivider { ax: 156.0, ay: 58.0, bx: 176.0, by: 58.0, kind: DividerKind::Hedgerow, gate_t: 0.28 },
    ];
    static M0_D3: [FarmDivider; 2] = [
        FarmDivider { ax: 92.0,  ay: 188.0, bx: 88.0,  by: 234.0, kind: DividerKind::SparseTrees, gate_t: -1.0 },
        FarmDivider { ax: 122.0, ay: 192.0, bx: 120.0, by: 234.0, kind: DividerKind::Hedgerow,    gate_t: 0.24 },
    ];
    static MAP0_ESTATES: [FarmEstateSpec; 4] = [
        FarmEstateSpec { seeds: &[(12, 36), (38, 36)],   x0: 4,   y0: 20,  x1: 58,  y1: 56,  base_angle_deg:  6.0,  dividers: &M0_D0, salt: 101 },
        FarmEstateSpec { seeds: &[(18, 68), (18, 106)],  x0: 4,   y0: 50,  x1: 42,  y1: 120, base_angle_deg: -11.0, dividers: &M0_D1, salt: 202 },
        FarmEstateSpec { seeds: &[(130, 58), (164, 58)], x0: 118, y0: 40,  x1: 184, y1: 76,  base_angle_deg:  14.0, dividers: &M0_D2, salt: 303 },
        FarmEstateSpec { seeds: &[(84, 210), (128, 210)],x0: 70,  y0: 186, x1: 145, y1: 235, base_angle_deg: -7.0,  dividers: &M0_D3, salt: 404 },
    ];

    // Map 1: 3 compact road/lake-contained farm estates (~5% of map; forest & basin approaches stay raw!)
    static M1_D0: [FarmDivider; 1] = [
        FarmDivider { ax: 18.0, ay: 83.0, bx: 18.0, by: 115.0, kind: DividerKind::Hedgerow, gate_t: 0.25 },
    ];
    static M1_D1: [FarmDivider; 2] = [
        FarmDivider { ax: 60.0, ay: 82.0, bx: 59.0, by: 114.0, kind: DividerKind::Ditch,       gate_t: -1.0 },
        FarmDivider { ax: 82.0, ay: 86.0, bx: 82.0, by: 116.0, kind: DividerKind::SparseTrees, gate_t: -1.0 },
    ];
    static M1_D2: [FarmDivider; 1] = [
        FarmDivider { ax: 218.0, ay: 106.0, bx: 218.0, by: 122.0, kind: DividerKind::StoneBank, gate_t: 0.50 },
    ];
    static MAP1_ESTATES: [FarmEstateSpec; 3] = [
        FarmEstateSpec { seeds: &[(18, 56), (18, 76), (18, 98)], x0: 4,   y0: 48, x1: 38,  y1: 118, base_angle_deg:  4.0,  dividers: &M1_D0, salt: 505 },
        FarmEstateSpec { seeds: &[(58, 98), (85, 98)],           x0: 46,  y0: 78, x1: 94,  y1: 118, base_angle_deg: -9.0,  dividers: &M1_D1, salt: 606 },
        FarmEstateSpec { seeds: &[(211, 95), (222, 112)],        x0: 204, y0: 88, x1: 236, y1: 122, base_angle_deg:  6.0,  dividers: &M1_D2, salt: 707 },
    ];

    // Map 2: 3 compact road/canyon-contained farm estates (~6% of map; airfield & rust plains stay stark!)
    static M2_D0: [FarmDivider; 2] = [
        FarmDivider { ax: 34.0, ay: 4.0,  bx: 32.0, by: 42.0, kind: DividerKind::Hedgerow, gate_t: 0.78 },
        FarmDivider { ax: 4.0,  ay: 22.0, bx: 11.0, by: 22.0, kind: DividerKind::Ditch,    gate_t: -1.0 },
    ];
    static M2_D1: [FarmDivider; 1] = [
        FarmDivider { ax: 4.0, ay: 148.0, bx: 27.0, by: 147.0, kind: DividerKind::SparseTrees, gate_t: -1.0 },
    ];
    static M2_D2: [FarmDivider; 2] = [
        FarmDivider { ax: 86.0,  ay: 176.0, bx: 85.0,  by: 212.0, kind: DividerKind::StoneBank, gate_t: 0.78 },
        FarmDivider { ax: 112.0, ay: 176.0, bx: 112.0, by: 212.0, kind: DividerKind::Ditch,     gate_t: -1.0 },
    ];
    static MAP2_ESTATES: [FarmEstateSpec; 3] = [
        FarmEstateSpec { seeds: &[(10, 34), (32, 22)],   x0: 4,  y0: 4,   x1: 54,  y1: 46,  base_angle_deg:  -6.0, dividers: &M2_D0, salt: 808 },
        FarmEstateSpec { seeds: &[(14, 112), (14, 154)], x0: 4,  y0: 100, x1: 28,  y1: 174, base_angle_deg:   8.0, dividers: &M2_D1, salt: 909 },
        FarmEstateSpec { seeds: &[(82, 198), (116, 198)],x0: 76, y0: 174, x1: 125, y1: 214, base_angle_deg:  -4.0, dividers: &M2_D2, salt: 999 },
    ];

    match (map_id as usize) % NUM_MAPS {
        0 => &MAP0_ESTATES,
        1 => &MAP1_ESTATES,
        _ => &MAP2_ESTATES,
    }
}

/// Compute the exact topological road- & river-bounded BFS raster for `map_id`'s compact farm estates!
pub fn build_farm_estate_raster(map_id: i32) -> FarmEstateRaster {
    let mut barrier = vec![false; MAP_TILES];
    let splines = map_road_splines(map_id);
    let feats = map_urban_features(map_id);
    let town_ellipses: &[(i32, i32, i32, i32)] = match (map_id as usize) % NUM_MAPS {
        0 => &[
            (98, 46, 15, 12), (42, 136, 17, 15), (204, 108, 18, 16), (135, 122, 22, 18), (34, 196, 15, 12),
            (64, 54, 7, 7), (166, 179, 7, 7),
        ],
        1 => &[
            (48, 164, 21, 18), (198, 76, 20, 17), (116, 120, 19, 16), (180, 136, 13, 11), (72, 186, 12, 10),
            (56, 54, 7, 7), (172, 102, 7, 7),
        ],
        _ => &[
            (36, 42, 14, 11), (140, 46, 19, 14), (126, 206, 18, 14), (194, 176, 13, 10), (200, 142, 18, 14),
            (114, 88, 7, 7), (194, 204, 7, 7),
        ],
    };

    // 1. Mark all non-rural barriers (water, non-OldBattlefield zones, farmsteads, towns, urban features, runways)
    for ty in 0..MAP_H {
        let row = ty * MAP_W;
        for tx in 0..MAP_W {
            let txi = tx as i32;
            let tyi = ty as i32;
            let mut b = tx < 3 || ty < 3 || tx >= MAP_W - 3 || ty >= MAP_H - 3
                || map_district_theme(map_id, tx, ty) != DistrictTheme::OldBattlefield
                || is_analytic_water(map_id, txi, tyi, 0)
                || is_in_farmstead(map_id, txi, tyi);
            if !b {
                for &(cx, cy, rx, ry) in town_ellipses {
                    let dx = (txi - cx) as f32 / (rx as f32);
                    let dy = (tyi - cy) as f32 / (ry as f32);
                    if dx * dx + dy * dy <= 1.0 {
                        b = true;
                        break;
                    }
                }
            }
            if !b {
                for f in feats {
                    if txi >= f.x0 - 1 && txi < f.x0 + f.w + 1 && tyi >= f.y0 - 1 && tyi < f.y0 + f.h + 1 {
                        b = true;
                        break;
                    }
                }
            }
            if !b && (map_id as usize) % NUM_MAPS == 2 {
                let (ax, ay, bx, by, rhw) = MAP2_RUNWAY_MAIN;
                let (cx0, cy0, cx1, cy1, chw) = MAP2_RUNWAY_CROSS;
                if dist_point_to_seg(txi as f32, tyi as f32, ax, ay, bx, by) <= rhw + 2.5
                    || dist_point_to_seg(txi as f32, tyi as f32, cx0, cy0, cx1, cy1) <= chw + 2.5
                {
                    b = true;
                }
            }
            barrier[row + tx] = b;
        }
    }

    // 2. Mark EVERY curved road & dirt track centerline + half-width as a watertight BFS barrier!
    for sp in &splines {
        let rad = sp.half_w_px + 3.0;
        let pad_t = (rad / 16.0).ceil() as i32 + 1;
        for win in sp.pts.windows(2) {
            let (x0, y0) = win[0];
            let (x1, y1) = win[1];
            let tx0 = ((x0.min(x1) / 16.0).floor() as i32 - pad_t).clamp(0, MAP_W as i32 - 1);
            let tx1 = ((x0.max(x1) / 16.0).ceil() as i32 + pad_t).clamp(0, MAP_W as i32 - 1);
            let ty0 = ((y0.min(y1) / 16.0).floor() as i32 - pad_t).clamp(0, MAP_H as i32 - 1);
            let ty1 = ((y0.max(y1) / 16.0).ceil() as i32 + pad_t).clamp(0, MAP_H as i32 - 1);
            for ty in ty0..=ty1 {
                let py = (ty * TILE_PX + 8) as f32;
                let row = (ty as usize) * MAP_W;
                for tx in tx0..=tx1 {
                    let px = (tx * TILE_PX + 8) as f32;
                    if dist_point_to_seg(px, py, x0, y0, x1, y1) <= rad {
                        barrier[row + (tx as usize)] = true;
                    }
                }
            }
        }
    }

    // 3. Strictly bounded 4-neighbor BFS from each estate's explicit seeds (zero leakage across roads/rivers!)
    let mut estate_id = vec![255u8; MAP_TILES];
    let mut seed_id = vec![0u8; MAP_TILES];
    let mut q: Vec<(i32, i32)> = Vec::with_capacity(2048);
    for (ei, est) in map_farm_estates(map_id).iter().enumerate() {
        for (si, &(sx, sy)) in est.seeds.iter().enumerate() {
            if sx < est.x0 || sx > est.x1 || sy < est.y0 || sy > est.y1 { continue; }
            let sidx = (sy as usize) * MAP_W + (sx as usize);
            if barrier[sidx] || estate_id[sidx] != 255 { continue; }
            estate_id[sidx] = ei as u8;
            seed_id[sidx] = si as u8;
            q.clear();
            q.push((sx, sy));
            let mut head = 0usize;
            while head < q.len() {
                let (cx, cy) = q[head];
                head += 1;
                for &(dx, dy) in &[(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let nx = cx + dx;
                    let ny = cy + dy;
                    if nx < est.x0 || nx > est.x1 || ny < est.y0 || ny > est.y1 { continue; }
                    let nidx = (ny as usize) * MAP_W + (nx as usize);
                    if barrier[nidx] || estate_id[nidx] != 255 { continue; }
                    estate_id[nidx] = ei as u8;
                    seed_id[nidx] = si as u8;
                    q.push((nx, ny));
                }
            }
        }
    }
    FarmEstateRaster { estate_id, seed_id }
}

/// Evaluate the exact sub-field index (`0..=7`), nearest internal divider distance (`px`), divider
/// kind, divider unit normal, and single-entrance gate flag for world pixel `(wx, wy)` inside `estate_idx`.
pub fn eval_estate_subfield(
    map_id: i32,
    estate_idx: usize,
    seed_idx: u8,
    wx: f32,
    wy: f32,
) -> (u32, f32, DividerKind, f32, f32, bool, f32) {
    let estates = map_farm_estates(map_id);
    let est = &estates[estate_idx.min(estates.len() - 1)];
    let mut side_mask: u32 = (seed_idx as u32) << 4;
    let mut min_d = 1e9f32;
    let mut best_kind = DividerKind::Ditch;
    let mut best_nx = 0.0f32;
    let mut best_ny = 1.0f32;
    let mut in_gate = false;
    let mut gate_along = 0.0f32;

    for (di, div) in est.dividers.iter().enumerate() {
        let ax = div.ax * 16.0;
        let ay = div.ay * 16.0;
        let bx = div.bx * 16.0;
        let by = div.by * 16.0;
        let vx = bx - ax;
        let vy = by - ay;
        let len2 = (vx * vx + vy * vy).max(1.0);
        let len = len2.sqrt();
        let inv_len = 1.0 / len;
        let ux = vx * inv_len;
        let uy = vy * inv_len;
        let nx = -uy;
        let ny = ux;
        let rx = wx - ax;
        let ry = wy - ay;
        let signed = rx * nx + ry * ny;
        if signed >= 0.0 {
            side_mask |= 1u32 << di;
        }
        let proj = (rx * ux + ry * uy).clamp(0.0, len);
        let cx = ax + ux * proj;
        let cy = ay + uy * proj;
        let d = (wx - cx).hypot(wy - cy);
        if d < min_d {
            min_d = d;
            best_kind = div.kind;
            best_nx = if signed >= 0.0 { nx } else { -nx };
            best_ny = if signed >= 0.0 { ny } else { -ny };
            if div.gate_t >= 0.0 {
                let g_proj = div.gate_t * len;
                let dg = (proj - g_proj).abs();
                in_gate = dg <= 34.0; // Single clean ~4-tile-wide field entrance!
                gate_along = proj - g_proj;
            } else {
                in_gate = false;
                gate_along = 0.0;
            }
        }
    }
    let field_id = det_hash(side_mask as i32, estate_idx as i32, est.salt);
    (field_id, min_d, best_kind, best_nx, best_ny, in_gate, gate_along)
}

/// Exact lookup for `framebuffer.rs`: returns `Some((kind, tan_x, tan_y, is_single_gatepost))` if
/// tile `(tx, ty)` lies on one of `map_id`'s clean boundary-to-boundary farm estate dividers!
/// Guarantees uniform orientation along each divider & AT MOST ONE gatepost per entrance (ZERO random scatter!).
pub fn find_farm_divider_prop(map_id: i32, tx: i32, ty: i32) -> Option<(DividerKind, f32, f32, bool)> {
    let px = (tx as f32) + 0.5;
    let py = (ty as f32) + 0.5;
    for est in map_farm_estates(map_id) {
        if tx < est.x0 || tx > est.x1 || ty < est.y0 || ty > est.y1 { continue; }
        for div in est.dividers {
            let vx = div.bx - div.ax;
            let vy = div.by - div.ay;
            let len = vx.hypot(vy).max(0.001);
            let ux = vx / len;
            let uy = vy / len;
            let rx = px - div.ax;
            let ry = py - div.ay;
            let proj = rx * ux + ry * uy;
            if proj < -0.5 || proj > len + 0.5 { continue; }
            let perp = (rx * (-uy) + ry * ux).abs();
            if perp <= 1.25 {
                let is_gate_post = if div.gate_t >= 0.0 && matches!(div.kind, DividerKind::Hedgerow | DividerKind::StoneBank) {
                    // Strictly ONE single rusted 5-bar iron gatepost right on the `-t` shoulder of the single entrance!
                    let g_proj = div.gate_t * len;
                    let gx = (div.ax + ux * (g_proj - 2.6)).floor() as i32;
                    let gy = (div.ay + uy * (g_proj - 2.6)).floor() as i32;
                    tx == gx && ty == gy
                } else {
                    false
                };
                return Some((div.kind, ux, uy, is_gate_post));
            }
        }
    }
    None
}

/// Single source of truth for an oriented European/WARNO agricultural field parcel!
/// Shared identically by `maps.rs` (stamping `TERRAIN_HYDRO_FARM`, exact aligned rotated boundary
/// hedgerow tree-lines & corner farmsteads) AND by `landscape.rs` (rendering sub-pixel aligned
/// crop edges, earthen headlands & crop furrows strictly parallel to each field's own hedgerows!).
/// Different farm clusters use distinct natural compass angles so fields NEVER share one uniform grid!
#[derive(Clone, Copy)]
pub struct FarmParcel {
    pub cx: f32,
    pub cy: f32,
    pub hw: f32,
    pub hh: f32,
    pub cos_a: f32,
    pub sin_a: f32,
    pub crop_style: u8,
    pub hedge_mask: u8,
    pub is_crop: bool,
    pub farmstead: bool,
    pub salt: u32,
}

fn push_oriented_farm_cluster(
    out: &mut Vec<FarmParcel>,
    origin_tx: f32,
    origin_ty: f32,
    angle_deg: f32,
    col_widths_tiles: &[f32],
    row_heights_tiles: &[f32],
    salt: u32,
) {
    let rad = angle_deg * (std::f32::consts::PI / 180.0);
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let ox = origin_tx * (TILE_PX as f32);
    let oy = origin_ty * (TILE_PX as f32);

    let mut v_cursor = 0.0f32;
    for (r, &rh_t) in row_heights_tiles.iter().enumerate() {
        let rh = rh_t * (TILE_PX as f32);
        let hh = rh * 0.5;
        let vc = v_cursor + hh;
        let mut u_cursor = 0.0f32;
        for (c, &cw_t) in col_widths_tiles.iter().enumerate() {
            let cw = cw_t * (TILE_PX as f32);
            let hw = cw * 0.5;
            let uc = u_cursor + hw;

            let cx = ox + uc * cos_a - vc * sin_a;
            let cy = oy + uc * sin_a + vc * cos_a;
            let ph = det_hash(
                (c as i32) * 19 + (origin_tx as i32),
                (r as i32) * 23 + (origin_ty as i32),
                salt,
            );
            let is_crop = (ph % 100) < 74;
            let crop_style = (((ph >> 4) % 6) as u8) | ((((ph >> 11) & 1) as u8) << 4);
            // Hedgerows along parcel edges (~78% N/W internal boundaries + outer rim edges!)
            let mut hedge_mask = 0u8;
            if ((ph >> 2) % 100) < 78 { hedge_mask |= 1; } // North (-V)
            if r + 1 == row_heights_tiles.len() && ((ph >> 5) % 100) < 62 { hedge_mask |= 2; } // Outer South (+V)
            if ((ph >> 8) % 100) < 76 { hedge_mask |= 4; } // West (-U)
            if c + 1 == col_widths_tiles.len() && ((ph >> 12) % 100) < 62 { hedge_mask |= 8; } // Outer East (+U)
            let farmstead = ((ph >> 15) % 5) == 0;

            out.push(FarmParcel {
                cx,
                cy,
                hw,
                hh,
                cos_a,
                sin_a,
                crop_style,
                hedge_mask,
                is_crop,
                farmstead,
                salt: salt.wrapping_add((r as u32) * 31 + (c as u32) * 17),
            });
            u_cursor += cw;
        }
        v_cursor += rh;
    }
}

/// Exact analytic water test (matching carved rivers & organic lakes with a safety margin in tiles)
/// so farm parcel sanitization guarantees ZERO rivers/lakes ever slice through agricultural fields!
fn is_analytic_water(map_id: i32, tx: i32, ty: i32, margin_tiles: i32) -> bool {
    let m = margin_tiles.max(0);
    match (map_id as usize) % NUM_MAPS {
        0 => {
            let cx = map0_river_x(ty as f32).round() as i32;
            let hw = if ty > 170 { 3 } else { 2 };
            (tx - cx).abs() <= hw + m
        }
        1 => {
            if ty >= 0 && ty < 56 + m {
                let cx = map1_north_inlet_x((ty.clamp(0, 55)) as f32).round() as i32;
                if (tx - cx).abs() <= 2 + m {
                    return true;
                }
            }
            if ty >= 186 - m && ty < MAP_H as i32 {
                let cx = map1_south_outflow_x((ty.clamp(186, MAP_H as i32 - 1)) as f32).round() as i32;
                if (tx - cx).abs() <= 2 + m {
                    return true;
                }
            }
            // Exact organic lake checks matching `build_black_forest` (expanded by `m` tiles)
            let in_lake = |cx: i32, cy: i32, rx: i32, ry: i32, salt: u32| -> bool {
                let erx = rx + m;
                let ery = ry + m;
                let dx = tx - cx;
                let dy = ty - cy;
                if dx.abs() > erx + 7 || dy.abs() > ery + 7 {
                    return false;
                }
                let ph = (salt as f32) * 0.89;
                let wob = (((tx as f32 * 0.095 + ph).sin() * (ty as f32 * 0.11 - ph).cos() * 28.0)
                    + ((tx as f32 * 0.19 + ty as f32 * 0.14).sin() * 14.0)) as i32;
                let norm = (dx * dx * 100) / (erx * erx).max(1) + (dy * dy * 100) / (ery * ery).max(1) + wob;
                norm <= 104
            };
            in_lake(86, 70, 23, 18, 13) || in_lake(154, 174, 24, 18, 37)
        }
        _ => {
            let cy = map2_canyon_y(tx as f32).round() as i32;
            let hh = if tx > 140 { 3 } else { 2 };
            (ty - cy).abs() <= hh + m
        }
    }
}

/// Exact Oriented-Bounding-Box overlap check (Separating Axis Theorem on both parcels' axes!)
/// so two differently angled agricultural field clusters NEVER overlap each other!
fn farm_parcels_overlap(a: &FarmParcel, b: &FarmParcel, pad_px: f32) -> bool {
    let ext_ax = a.hw * a.cos_a.abs() + a.hh * a.sin_a.abs();
    let ext_ay = a.hw * a.sin_a.abs() + a.hh * a.cos_a.abs();
    let ext_bx = b.hw * b.cos_a.abs() + b.hh * b.sin_a.abs();
    let ext_by = b.hw * b.sin_a.abs() + b.hh * b.cos_a.abs();
    if (a.cx - b.cx).abs() > ext_ax + ext_bx + pad_px
        || (a.cy - b.cy).abs() > ext_ay + ext_by + pad_px
    {
        return false;
    }
    let dx = b.cx - a.cx;
    let dy = b.cy - a.cy;
    let axes = [
        (a.cos_a, a.sin_a),
        (-a.sin_a, a.cos_a),
        (b.cos_a, b.sin_a),
        (-b.sin_a, b.cos_a),
    ];
    for &(ux, uy) in &axes {
        let dist = (dx * ux + dy * uy).abs();
        let proj_a = a.hw * (a.cos_a * ux + a.sin_a * uy).abs()
            + a.hh * (-a.sin_a * ux + a.cos_a * uy).abs();
        let proj_b = b.hw * (b.cos_a * ux + b.sin_a * uy).abs()
            + b.hh * (-b.sin_a * ux + b.cos_a * uy).abs();
        if dist >= proj_a + proj_b + pad_px {
            return false;
        }
    }
    true
}

/// Filter candidate `FarmParcel`s so ZERO roads, ZERO rivers/lakes, ZERO urban features,
/// ZERO Map 2 airstrip tarmacs, and ZERO overlapping differently-angled farm clusters ever collide!
fn sanitize_farm_parcels(map_id: i32, candidates: Vec<FarmParcel>) -> Vec<FarmParcel> {
    let splines = map_road_splines(map_id);
    let feats = map_urban_features(map_id);
    let mut kept: Vec<FarmParcel> = Vec::with_capacity(candidates.len());

    'cand: for p in candidates {
        // 1. Keep all 4 rotated corners safely inside the playable theater border
        let corners = [
            (-p.hw, -p.hh),
            ( p.hw, -p.hh),
            ( p.hw,  p.hh),
            (-p.hw,  p.hh),
        ];
        for &(lu, lv) in &corners {
            let wx = p.cx + lu * p.cos_a - lv * p.sin_a;
            let wy = p.cy + lu * p.sin_a + lv * p.cos_a;
            if wx < 56.0 || wy < 56.0 || wx > (WORLD_W_PX as f32 - 56.0) || wy > (WORLD_H_PX as f32 - 56.0) {
                continue 'cand;
            }
        }

        // 2. Reject any parcel hit or encroached by ANY road spline (paved or dirt!)
        let rad = p.hw.hypot(p.hh) + 32.0;
        let rad2 = rad * rad;
        for sp in &splines {
            let pad_u = p.hw + sp.half_w_px * 0.35;
            let pad_v = p.hh + sp.half_w_px * 0.35;
            for &(px, py) in &sp.pts {
                let dx = px - p.cx;
                let dy = py - p.cy;
                if dx * dx + dy * dy > rad2 {
                    continue;
                }
                let lu = dx * p.cos_a + dy * p.sin_a;
                let lv = -dx * p.sin_a + dy * p.cos_a;
                if lu.abs() <= pad_u && lv.abs() <= pad_v {
                    continue 'cand;
                }
            }
        }

        // 3. Reject any parcel overlapping an UrbanFeature (MainSquare, CarPark, JunkYard, PocketPark)
        for f in feats {
            let fcx = ((f.x0 as f32) + (f.w as f32) * 0.5) * (TILE_PX as f32);
            let fcy = ((f.y0 as f32) + (f.h as f32) * 0.5) * (TILE_PX as f32);
            let fhw = (f.w as f32) * 8.0 + 20.0;
            let fhh = (f.h as f32) * 8.0 + 20.0;
            let f_box = FarmParcel {
                cx: fcx, cy: fcy, hw: fhw, hh: fhh,
                cos_a: 1.0, sin_a: 0.0, crop_style: 0, hedge_mask: 0,
                is_crop: false, farmstead: false, salt: 0,
            };
            if farm_parcels_overlap(&p, &f_box, 0.0) {
                continue 'cand;
            }
        }

        // 4. Reject any parcel overlapping analytic river/lake, Map 2's airstrip, rocky crags,
        //    deadwood groves, military redoubts, container yards, ruin quarters, or major town blocks!
        let town_cores: &[(i32, i32, i32, i32)] = match (map_id as usize) % NUM_MAPS {
            0 => &[
                (98, 46, 15, 12), (42, 136, 17, 15), (204, 108, 18, 16), (135, 122, 22, 18), (34, 196, 15, 12),
                (64, 54, 8, 8), (166, 179, 8, 8), // Open-ground 3F Watchtowers
            ],
            1 => &[
                (48, 164, 22, 19), (198, 76, 20, 17), (116, 120, 19, 16), (180, 136, 13, 11), (72, 186, 12, 10),
                (56, 54, 8, 8), (172, 102, 8, 8), // Open-ground 3F Watchtowers
            ],
            _ => &[
                (36, 42, 14, 11), (140, 46, 19, 14), (126, 206, 18, 14), (194, 176, 13, 10), (200, 142, 18, 14),
                (114, 88, 8, 8), (194, 204, 8, 8), // Open-ground 3F Watchtowers
            ],
        };
        for sy in -3..=3 {
            let fv = (sy as f32) / 3.0;
            for sx in -3..=3 {
                let fu = (sx as f32) / 3.0;
                let lu = fu * p.hw;
                let lv = fv * p.hh;
                let wx = p.cx + lu * p.cos_a - lv * p.sin_a;
                let wy = p.cy + lu * p.sin_a + lv * p.cos_a;
                let tx = (wx / (TILE_PX as f32)).floor() as i32;
                let ty = (wy / (TILE_PX as f32)).floor() as i32;
                if is_analytic_water(map_id, tx, ty, 2) {
                    continue 'cand;
                }
                if tx >= 0 && ty >= 0 && tx < MAP_W as i32 && ty < MAP_H as i32 {
                    let th = map_district_theme(map_id, tx as usize, ty as usize);
                    if th != DistrictTheme::OldBattlefield {
                        continue 'cand;
                    }
                    for &(tcx, tcy, trx, try_) in town_cores {
                        if (tx - tcx).abs() <= trx && (ty - tcy).abs() <= try_ {
                            continue 'cand;
                        }
                    }
                }
                if (map_id as usize) % NUM_MAPS == 2 {
                    let (ax, ay, bx, by, rhw) = MAP2_RUNWAY_MAIN;
                    let (cx0, cy0, cx1, cy1, chw) = MAP2_RUNWAY_CROSS;
                    let d_main = dist_point_to_seg(wx, wy, ax * 16.0, ay * 16.0, bx * 16.0, by * 16.0);
                    let d_cross = dist_point_to_seg(wx, wy, cx0 * 16.0, cy0 * 16.0, cx1 * 16.0, cy1 * 16.0);
                    if d_main <= (rhw + 3.0) * 16.0 || d_cross <= (chw + 3.0) * 16.0 {
                        continue 'cand;
                    }
                }
            }
        }

        // 5. Reject any parcel overlapping an already-kept parcel from another angled cluster!
        //    (Adjacent parcels in the SAME cluster touch edge-to-edge -> use `-4.0` px tolerance so
        //     same-cluster neighbors stay snug while cross-cluster overlaps are cleanly rejected!)
        for prev in &kept {
            let same_angle = (prev.cos_a - p.cos_a).abs() < 1e-3 && (prev.sin_a - p.sin_a).abs() < 1e-3;
            let pad = if same_angle { -4.0 } else { 4.0 };
            if farm_parcels_overlap(&p, prev, pad) {
                continue 'cand;
            }
        }

        kept.push(p);
    }

    kept
}

/// Varied-orientation European/WARNO agricultural field clusters for every map!
/// Automatically sanitized so ZERO roads, rivers, lakes, airstrips, urban squares or angled
/// clusters ever intersect or overlap!
pub fn map_farm_parcels(map_id: i32) -> Vec<FarmParcel> {
    let mut out = Vec::with_capacity(96);
    match (map_id as usize) % NUM_MAPS {
        0 => {
            // Far-NW Corner Fields (+14 deg above Dirt #10 & +6 deg strip between Dirt #10 and Hwy #1)
            push_oriented_farm_cluster(&mut out, 10.0, 5.0,  14.0, &[14.0, 15.0, 14.0, 15.0, 14.0], &[10.0], 804);
            push_oriented_farm_cluster(&mut out, 8.0,  26.0,  6.0, &[14.0, 13.0, 15.0, 13.0, 14.0], &[13.0], 806);
            // West-of-Connector Open Valley Fields (-12 deg west of Hwy #3)
            push_oriented_farm_cluster(&mut out, 6.0,  60.0, -12.0, &[12.0, 11.0], &[13.0, 12.0, 13.0], 807);
            // Mid-NW Pocket North of North Ford #6 (-8 deg) & Between North/Mid Fords (+11 deg)
            push_oriented_farm_cluster(&mut out, 44.0, 52.0,  -8.0, &[14.0, 15.0, 14.0, 13.0], &[14.0], 801);
            push_oriented_farm_cluster(&mut out, 46.0, 78.0,  11.0, &[14.0, 15.0, 13.0, 13.0], &[13.0], 808);
            // North-Central Kestrel Approach Pocket (+9 deg north of Hwy #1)
            push_oriented_farm_cluster(&mut out, 84.0, 26.0,   9.0, &[14.0, 14.0], &[12.0], 805);
            // Mid-NE Riverbend Fields (+22 deg inside upper river bend & -19 deg east of East Ring #4!)
            push_oriented_farm_cluster(&mut out, 134.0, 50.0,  22.0, &[14.0, 13.0], &[13.0], 802);
            push_oriented_farm_cluster(&mut out, 176.0, 48.0, -19.0, &[15.0, 15.0, 14.0], &[13.0, 12.0], 809);
            // SW Hydro-Valley Fields (distinct natural angles framing highways & lower S-river!)
            push_oriented_farm_cluster(&mut out, 10.0, 146.0,  18.0, &[14.0, 13.0], &[13.0, 13.0], 810);
            push_oriented_farm_cluster(&mut out, 52.0, 138.0, -16.0, &[14.0, 14.0, 13.0], &[13.0], 811);
            push_oriented_farm_cluster(&mut out, 54.0, 166.0, -14.0, &[14.0, 15.0, 14.0], &[13.0], 803);
            // South-of-South-Highway Terrace Fields (+12 deg west of river, -21 deg east of river!)
            push_oriented_farm_cluster(&mut out, 14.0, 204.0,  12.0, &[14.0, 15.0, 14.0], &[13.0, 13.0], 812);
            push_oriented_farm_cluster(&mut out, 88.0, 202.0, -21.0, &[15.0, 15.0, 14.0], &[13.0, 12.0], 813);
        }
        1 => {
            // Clean open-valley slag basins strictly clear of lakes, deadwood, rocky crags, depots, watchtowers & towns!
            push_oriented_farm_cluster(&mut out, 6.0,  52.0,   4.0, &[13.0, 13.0], &[12.0, 12.0], 1701);
            push_oriented_farm_cluster(&mut out, 6.0,  86.0,  -4.0, &[13.0, 13.0], &[11.0, 11.0], 1703);
            push_oriented_farm_cluster(&mut out, 6.0, 179.0,   5.0, &[14.0], &[12.0], 1712);
            push_oriented_farm_cluster(&mut out, 42.0, 56.0,  14.0, &[12.0, 12.0], &[11.0, 11.0], 1704);
            push_oriented_farm_cluster(&mut out, 60.0, 84.0,   5.0, &[14.0, 14.0], &[11.0, 11.0], 1705);
            push_oriented_farm_cluster(&mut out, 154.0, 76.0, 14.0, &[13.0, 13.0, 12.0], &[11.0, 11.0], 1706);
            push_oriented_farm_cluster(&mut out, 210.0, 96.0,  3.0, &[12.0, 11.0], &[13.0], 1713);
            push_oriented_farm_cluster(&mut out, 122.0, 24.0,  4.0, &[13.0, 13.0, 13.0], &[10.0], 1714);
            push_oriented_farm_cluster(&mut out, 136.0, 208.0, 12.0, &[13.0, 13.0], &[11.0], 1711);
        }
        _ => {
            // Clean open-plain ash/slag basins strictly clear of runways, canyon river, deadwood, crags, depots & towns!
            // Far NW Corner, North Open Strip & Far West Perimeter Strip (west of West Cross-Base Connector #3!)
            push_oriented_farm_cluster(&mut out, 6.0,   8.0,  16.0, &[13.0, 13.0, 12.0], &[12.0, 11.0], 2604);
            push_oriented_farm_cluster(&mut out, 120.0, 5.0,   6.0, &[12.0, 12.0, 12.0, 12.0], &[11.0], 2613);
            push_oriented_farm_cluster(&mut out, 4.0,  54.0,  10.0, &[12.0], &[13.0, 13.0, 13.0], 2605);
            push_oriented_farm_cluster(&mut out, 4.0, 112.0,  -8.0, &[12.0], &[13.0, 13.0, 13.0], 2603);
            push_oriented_farm_cluster(&mut out, 4.0, 162.0,  12.0, &[12.0], &[12.0, 12.0], 2612);
            // West Midfield Strip (between NW Assembly Plant / West Hangar Depot and MilitaryBase!)
            push_oriented_farm_cluster(&mut out, 58.0, 82.0,  -10.0, &[12.0], &[12.0, 12.0, 12.0], 2606);
            push_oriented_farm_cluster(&mut out, 34.0, 52.0,   8.0, &[11.0], &[12.0, 12.0], 2614);
            // East-of-Radar-Road Open Plain (east of Road #4, north of East Radar Yard & south of Yard!)
            push_oriented_farm_cluster(&mut out, 208.0, 86.0, -14.0, &[12.0, 12.0], &[12.0, 12.0], 2607);
            push_oriented_farm_cluster(&mut out, 208.0, 170.0, 10.0, &[12.0, 12.0], &[11.0, 11.0], 2615);
            // SW & South-Central Canyon Terraces (between Canyon River & South Rim Hwy #2!)
            push_oriented_farm_cluster(&mut out, 38.0, 186.0,  12.0, &[13.0, 13.0], &[11.0], 2601);
            push_oriented_farm_cluster(&mut out, 82.0, 184.0, -10.0, &[13.0, 13.0, 12.0], &[11.0, 11.0], 2608);
            push_oriented_farm_cluster(&mut out, 42.0, 214.0,   6.0, &[13.0, 13.0, 13.0], &[10.0], 2616);
            // Far-South Rim Fields (south of South Rim Hwy #2, strictly clear of SE Deadwood & SW Farm Lane!)
            push_oriented_farm_cluster(&mut out, 132.0, 218.0, -8.0, &[14.0, 14.0, 14.0, 13.0], &[11.0], 2611);
        }
    }
    sanitize_farm_parcels(map_id, out)
}

/// Completely asymmetric off-grid curved highway, urban collector street & 90-deg river-ford networks!
pub fn map_road_splines(map_id: i32) -> Vec<RoadSpline> {
    let hwy = |ctrl: &[(f32, f32)], half_w_px: f32, bridge: bool| RoadSpline {
        pts: sample_catmull_rom(ctrl, 18),
        half_w_px,
        is_dirt: false,
        is_bridge_capable: bridge,
        is_ford_capable: false,
    };
    let dirt = |ctrl: &[(f32, f32)], half_w_px: f32, ford: bool| RoadSpline {
        pts: sample_catmull_rom(ctrl, 18),
        half_w_px,
        is_dirt: true,
        is_bridge_capable: false,
        is_ford_capable: ford,
    };

    match (map_id as usize) % NUM_MAPS {
        0 => {
            // Exact 90-deg perpendicular river fords along Map 0's sweeping asymmetric NE->SW river!
            let f_north = perp_ford_ns(map0_river_x, 70.0, 9.0);
            let f_mid   = perp_ford_ns(map0_river_x, 100.0, 9.0);
            let f_south = perp_ford_ns(map0_river_x, 158.0, 9.0);
            vec![
                // 1. Main Cross-Theater Autobahn: skirts NORTH of Bravo Main Square (y=111) — NEVER cuts across square!
                hwy(&[
                    (0.0, 138.0), (22.0, 134.0), (42.0, 134.0), (68.0, 128.0), (96.0, 122.0),
                    (112.0, 117.0), (126.0, 111.0), (149.0, 111.0), (176.0, 111.0), (198.0, 108.0), (239.0, 106.0),
                ], 17.0, true),
                // 2. Sweeping North Kestrel Fields Highway (crosses upper river bridge -> NE!)
                hwy(&[
                    (0.0, 48.0), (26.0, 56.0), (54.0, 48.0), (80.0, 42.0), (108.0, 46.0),
                    (134.0, 42.0), (154.0, 46.0), (184.0, 38.0), (212.0, 46.0), (239.0, 42.0),
                ], 15.0, true),
                // 3. Southern Riverbend -> Blackwood Timber Highway (crosses lower river bridge -> SE forest!)
                hwy(&[
                    (0.0, 200.0), (28.0, 194.0), (58.0, 190.0), (82.0, 188.0), (114.0, 196.0),
                    (144.0, 194.0), (174.0, 184.0), (206.0, 196.0), (239.0, 192.0),
                ], 15.0, true),
                // 4. West-Side Diagonal Connector: Alpha Depot -> Kestrel & SW Foundry
                hwy(&[
                    (26.0, 56.0), (36.0, 90.0), (42.0, 134.0), (48.0, 166.0), (58.0, 190.0),
                ], 13.5, false),
                // 5. East-Side Asymmetric Ring Boulevard: NE -> Bravo East -> Blackwood!
                hwy(&[
                    (184.0, 38.0), (168.0, 74.0), (164.0, 111.0), (166.0, 158.0), (174.0, 184.0),
                ], 13.5, false),
                // 6. Central North-South Spine: frames WEST side of Bravo Main Square & EAST side of Car Park!
                hwy(&[
                    (108.0, 46.0), (118.0, 78.0), (126.0, 111.0), (126.0, 141.0), (134.0, 168.0), (144.0, 194.0),
                ], 13.0, true),
                // 6. Country Dirt Track -> NORTH PERPENDICULAR ROCKY RIVER FORD (y~70, West Connector #3 -> East Edge!)
                dirt(&[
                    (31.0, 74.0), (64.0, 74.0), (96.0, 74.0), f_north[0], f_north[1], f_north[2],
                    (168.0, 74.0), (198.0, 82.0), (239.0, 82.0),
                ], 9.5, true),
                // 7. Country Dirt Track -> MID PERPENDICULAR ROCKY RIVER FORD (y~100, West Connector #3 -> East Ring #4!)
                dirt(&[
                    (37.5, 100.0), (58.0, 100.0), (84.0, 96.0), f_mid[0], f_mid[1], f_mid[2],
                    (126.0, 102.0), (150.0, 94.0), (166.0, 92.0),
                ], 9.5, true),
                // 8. Country Farm Track -> SOUTH PERPENDICULAR ROCKY RIVER FORD (y~158, #3 -> #5 -> East Ring #4!)
                dirt(&[
                    (48.0, 166.0), (80.0, 158.0), f_south[0], f_south[1], f_south[2],
                    (134.0, 166.0), (150.0, 164.0), (166.0, 158.0),
                ], 9.5, true),
                // 9-11. Forest Logging Lanes & NW Farm Track (all cleanly terminated at roads/edges, cutting through woods!)
                dirt(&[(144.0, 194.0), (168.0, 214.0), (202.0, 222.0), (224.0, 208.0), (239.0, 192.0)], 8.5, false),
                dirt(&[(0.0, 20.0), (48.0, 22.0), (82.0, 18.0), (102.0, 28.0), (108.0, 46.0)], 8.5, false),
                // SE Industrial Access Track (skirts south of the Eastern Freight Railway & South Railhead Yard!)
                dirt(&[(166.0, 158.0), (190.0, 166.0), (218.0, 166.0), (239.0, 174.0)], 8.5, false),
                // 12-16. Inner-City Boulevards & Collectors (every end cleanly joined to bounding highways!)
                hwy(&[(126.0, 103.5), (147.0, 103.5), (165.0, 105.0)], 10.0, false), // Bravo North Side-Street (#5 -> #4)
                hwy(&[(126.0, 141.0), (147.0, 140.0), (165.0, 134.0)], 10.0, false), // Bravo South Ave (#5 -> #4)
                hwy(&[(147.0, 103.5), (147.0, 120.0), (147.0, 140.0)], 10.0, false), // Bravo East Square Blvd (#12 -> #13)
                hwy(&[(22.0, 134.0), (26.0, 126.0), (41.0, 126.0), (56.0, 130.0)], 10.0, false),    // Alpha Collector (#0 -> #3 -> #0)
                hwy(&[(166.0, 97.0), (186.0, 100.0), (204.0, 102.0), (222.0, 107.0)], 10.0, false), // Charlie Collector (#4 -> #0)
                // 17-19. Narrow Paved CarPark Access Driveways (connecting every CarPark directly to its street!)
                hwy(&[(94.0, 122.2), (94.0, 127.9)], 9.0, false),   // West-Bank CarPark (#0 -> CarPark N entrance)
                hwy(&[(29.5, 126.0), (29.5, 122.8)], 9.0, false),   // Alpha CarPark (#15 -> CarPark S entrance)
                hwy(&[(201.5, 101.8), (201.5, 97.8)], 9.0, false),  // Charlie CarPark (#16 -> CarPark S entrance)
                // 20-23. Rural Dirt Farm Access Lanes linking Highways directly to Desolate Farmstead Entrances!
                dirt(&[(25.5, 55.5), (23.0, 47.0), (22.0, 39.5)], 7.5, false),       // NW Kestrel Farmstead driveway
                dirt(&[(35.5, 89.0), (28.5, 88.5), (22.5, 88.0)], 7.5, false),       // West Basin Farmstead driveway
                dirt(&[(148.0, 44.8), (148.0, 49.0), (148.0, 52.5)], 7.5, false),    // NE Riverbend Farmstead driveway
                dirt(&[(108.0, 194.5), (106.5, 200.0), (106.0, 204.5)], 7.5, false), // South Basin Farmstead driveway
            ]
        }
        1 => {
            // Exact 90-deg perpendicular fords across Map 1's asymmetric Northern Inlet & Southern Outflow!
            let f_inlet   = perp_ford_ns(map1_north_inlet_x, 22.0, 9.0);
            let f_outflow = perp_ford_ns(map1_south_outflow_x, 220.0, 9.0);
            vec![
                // 0. Grand SW -> NE Diagonal Timber Highway: skirts SOUTH of Darkwood Square (y=120) & NORTH of Car Park!
                hwy(&[
                    (0.0, 176.0), (24.0, 168.0), (42.0, 166.0), (74.0, 150.0), (102.0, 134.0),
                    (124.0, 120.0), (152.0, 108.0), (176.0, 92.0), (198.0, 76.0), (239.0, 68.0),
                ], 16.5, true),
                // 1. North Shore Timber Dam Highway
                hwy(&[
                    (0.0, 48.0), (32.0, 40.0), (66.0, 34.0), (104.0, 38.0), (136.0, 38.0),
                    (168.0, 44.0), (198.0, 56.0), (239.0, 48.0),
                ], 14.5, true),
                // 2. South Shore Quarry & Sawmill Highway
                hwy(&[
                    (0.0, 206.0), (34.0, 198.0), (72.0, 196.0), (108.0, 198.0), (144.0, 204.0),
                    (180.0, 206.0), (212.0, 194.0), (239.0, 190.0),
                ], 14.5, true),
                // 3. West Forest Logging Arterial (cleanly west of Alpha Main Square x=41!)
                hwy(&[
                    (32.0, 40.0), (36.0, 84.0), (36.0, 126.0), (36.0, 166.0), (44.0, 198.0),
                ], 13.5, false),
                // 4. East Pine Outpost Highway (#1 -> #2, cleanly east of Charlie Square x=191..201!)
                hwy(&[
                    (205.0, 54.5), (205.0, 76.0), (206.0, 118.0), (202.0, 158.0), (196.0, 200.0),
                ], 13.5, false),
                // 5. Central Timber Causeway (#1 -> #2, cleanly skirts WEST of Darkwood Square!)
                hwy(&[
                    (136.0, 38.0), (138.0, 66.0), (121.0, 96.0), (121.0, 120.0), (106.0, 160.0), (108.0, 198.0),
                ], 13.0, true),
                // 6. Far-North Forest Track -> PERPENDICULAR INLET ROCKY FORD (#1 -> NE woods -> #1!)
                dirt(&[
                    (66.0, 34.0), (78.0, 19.0), f_inlet[0], f_inlet[1], f_inlet[2],
                    (138.0, 16.0), (170.0, 22.0), (182.0, 49.0),
                ], 9.5, true),
                // 7. Far-South Quarry Smuggler Track -> PERPENDICULAR OUTFLOW ROCKY FORD (#2 -> S woods -> #2!)
                dirt(&[
                    (72.0, 196.0), (80.0, 222.0), (108.0, 220.0), f_outflow[0], f_outflow[1], f_outflow[2],
                    (172.0, 222.0), (204.0, 214.0), (212.0, 194.0),
                ], 9.5, true),
                // 8-11. Deep-Forest Logging Corridors (cutting cleanly through old-growth woods, edge/road terminated!)
                dirt(&[(0.0, 116.0), (26.0, 118.0), (54.0, 112.0), (86.0, 118.0), (102.0, 134.0)], 9.0, false),
                dirt(&[(152.0, 108.0), (176.0, 120.0), (206.0, 118.0), (239.0, 126.0)], 9.0, false),
                dirt(&[(0.0, 82.0), (36.0, 82.0), (48.0, 82.0), (56.0, 112.0)], 8.5, false),
                dirt(&[(176.0, 120.0), (172.0, 146.0), (202.0, 158.0), (239.0, 164.0)], 8.5, false),
                // 12-14. Clean Village Side-Streets (every end cleanly joined to bounding highways!)
                hwy(&[(36.0, 147.0), (54.0, 147.0), (72.0, 151.0)], 10.0, false),
                hwy(&[(102.0, 134.0), (112.0, 140.0), (130.0, 140.0), (146.0, 126.0), (152.0, 108.0)], 10.0, false),
                hwy(&[(184.0, 51.0), (194.0, 56.0), (205.0, 56.0), (224.0, 71.0)], 10.0, false),
                // 15. Darkwood Civic Mall CarPark Access Driveway (#13 -> CarPark S entrance!)
                hwy(&[(129.0, 139.6), (129.0, 132.8)], 9.0, false),
                // 16-18. Rural Dirt Farm Access Lanes linking Highways & Forest Tracks to Desolate Farmsteads!
                dirt(&[(34.5, 66.0), (29.0, 66.0), (24.5, 66.0)], 7.5, false),     // West Basin Farmstead driveway
                dirt(&[(73.0, 115.5), (72.0, 109.0), (72.0, 103.5)], 7.5, false),  // Mid-West Clearing Farmstead driveway
                dirt(&[(205.5, 100.0), (211.0, 100.0), (215.5, 100.0)], 7.5, false), // East Clearing Farmstead driveway
            ]
        }
        _ => {
            // Exact 90-deg perpendicular fords across Map 2's winding W->E Southern Canyon River!
            let f_west = perp_ford_ew(map2_canyon_y, 76.0, 9.0);
            let f_mid  = perp_ford_ew(map2_canyon_y, 138.0, 8.0);
            let f_east = perp_ford_ew(map2_canyon_y, 180.0, 9.0);
            vec![
                // 0. South Airbase Perimeter Expressway: sweeps cleanly AROUND the south rim of the diagonal runway!
                hwy(&[
                    (0.0, 100.0), (24.0, 102.0), (44.0, 102.0), (56.0, 132.0), (84.0, 152.0),
                    (122.0, 156.0), (174.0, 156.0), (200.0, 142.0), (239.0, 146.0),
                ], 17.0, false),
                // 1. North Timber & Fuel Depot Perimeter Highway (skirts northern hangars -> NE woods!)
                hwy(&[
                    (0.0, 46.0), (36.0, 42.0), (74.0, 38.0), (112.0, 44.0), (138.0, 46.0),
                    (174.0, 50.0), (208.0, 44.0), (239.0, 48.0),
                ], 15.0, false),
                // 2. Southern Canyon Rim Highway (stays cleanly south of canyon river across the entire theater!)
                hwy(&[
                    (0.0, 198.0), (36.0, 208.0), (76.0, 212.0), (126.0, 212.0),
                    (168.0, 214.0), (204.0, 216.0), (239.0, 216.0),
                ], 14.5, true),
                // 3. West Cross-Base Connector (single clean canyon bridge, cleanly west of runway & MainSquare!)
                hwy(&[
                    (36.0, 42.0), (26.0, 74.0), (24.0, 102.0), (26.0, 148.0), (32.0, 180.0), (36.0, 208.0),
                ], 13.5, true),
                // 4. East Radar Service Road (single clean canyon bridge, cleanly east of runway & west of CarPark!)
                hwy(&[
                    (208.0, 44.0), (204.0, 92.0), (200.0, 142.0), (204.0, 178.0), (204.0, 216.0),
                ], 13.5, true),
                // 5. Central Canyon Bridge Connector (South Airbase Perimeter -> single clean canyon bridge -> South Town!)
                hwy(&[
                    (122.0, 156.0), (124.0, 174.0), (126.0, 212.0),
                ], 13.0, true),
                // 6. NW Airfield Perimeter Loop (North Hwy -> West Hangar Perimeter, zero runway overlap!)
                hwy(&[
                    (74.0, 38.0), (48.0, 56.0), (42.0, 80.0), (44.0, 102.0),
                ], 12.5, false),
                // 7. NE Airfield Perimeter Loop (North Hwy -> East Radar Perimeter, zero runway overlap!)
                hwy(&[
                    (174.0, 50.0), (188.0, 92.0), (200.0, 142.0),
                ], 12.5, false),
                // 8-10. Three Dead-Perpendicular Rocky Canyon River Fords (W ~76, Mid ~138, E ~180!)
                dirt(&[
                    (82.0, 151.5), f_west[0], f_west[1], f_west[2], (76.0, 212.0),
                ], 9.5, true),
                dirt(&[
                    (138.0, 156.0), f_mid[0], f_mid[1], f_mid[2], (140.0, 213.0),
                ], 9.5, true),
                dirt(&[
                    (180.0, 156.0), f_east[0], f_east[1], f_east[2], (182.0, 215.0),
                ], 9.5, true),
                // 11-12. NE Forest Logging Track (cuts RIGHT THROUGH NE Pine Forest to East edge!) & SW Farm Lane
                dirt(&[(174.0, 50.0), (194.0, 26.0), (222.0, 30.0), (239.0, 34.0)], 8.5, false),
                dirt(&[(0.0, 226.0), (36.0, 228.0), (76.0, 228.0), (106.0, 224.0), (126.0, 212.0)], 8.5, false),
                // 13-14. Clean Base Collector Streets (both ends cleanly joined to bounding highways!)
                hwy(&[(25.0, 124.0), (42.0, 124.0), (55.0, 130.5)], 10.0, false),
                hwy(&[(201.0, 130.0), (216.0, 133.0), (226.0, 144.8)], 10.0, false),
                // 15-16. Narrow Paved CarPark Access Driveways (connecting BOTH CarParks directly to Hwy #0!)
                hwy(&[(100.5, 154.0), (100.5, 146.8)], 9.0, false), // Airbase Terminal CarPark (#0 -> CarPark S entrance)
                hwy(&[(215.5, 143.6), (215.5, 150.9)], 9.0, false), // East Radar CarPark (#0 -> CarPark N entrance)
                // 17-19. Rural Dirt Farm Access Lanes linking Airbase Highways to Desolate Farmsteads!
                dirt(&[(18.0, 44.0), (18.0, 35.0), (18.0, 27.5)], 7.5, false),     // NW Perimeter Farmstead driveway
                dirt(&[(25.0, 128.0), (21.5, 128.0), (18.5, 128.0)], 7.5, false),  // West Fields Farmstead driveway
                dirt(&[(98.0, 212.0), (98.0, 207.0), (98.0, 203.5)], 7.5, false),  // South Canyon Terrace Farmstead driveway
            ]
        }
    }
}

pub const MAPS: [MapSpec; NUM_MAPS] = [
    MapSpec {
        id: 0,
        code: "FULDA SPRAWL",
        name: "SECTOR 07 // FULDA SPRAWL",
        subtitle: "KESTREL BASIN +3 (N) | RIVERBEND CITADEL +4 (C) | BLACKWOOD +3 (SE)",
        sectors: [
            SectorDef {
                code: "A", name: "ALPHA // WEST DEPOT", terrain_tag: "LOGISTICS SECTOR",
                x_tiles: 42, y_tiles: 134, radius_tiles: 28, vp_weight: 1,
                poly: &[(12, 100), (68, 98), (74, 144), (62, 174), (12, 172)],
            },
            SectorDef {
                code: "N", name: "NORTH // KESTREL BASIN", terrain_tag: "SLAG BASINS",
                x_tiles: 96, y_tiles: 46, radius_tiles: 34, vp_weight: 3,
                poly: &[(58, 14), (138, 14), (144, 62), (118, 78), (56, 72)],
            },
            SectorDef {
                code: "B", name: "BRAVO // RIVERBEND", terrain_tag: "URBAN CITADEL",
                x_tiles: 119, y_tiles: 122, radius_tiles: 36, vp_weight: 4,
                poly: &[(82, 86), (156, 86), (158, 152), (98, 156), (82, 132)],
            },
            SectorDef {
                code: "S", name: "SOUTH // BLACKWOOD", terrain_tag: "DEADWOOD SECTOR",
                x_tiles: 142, y_tiles: 196, radius_tiles: 34, vp_weight: 3,
                poly: &[(102, 166), (180, 164), (182, 228), (106, 228), (92, 196)],
            },
            SectorDef {
                code: "C", name: "CHARLIE // EAST RAIL", terrain_tag: "RAILHEAD YARD",
                x_tiles: 198, y_tiles: 108, radius_tiles: 28, vp_weight: 1,
                poly: &[(178, 76), (228, 76), (228, 150), (178, 152), (174, 114)],
            },
        ],
        blue_entry: [(4, 48), (4, 138), (4, 200)],
        red_entry:  [(235, 42), (235, 106), (235, 192)],
    },
    MapSpec {
        id: 1,
        code: "BLACK FOREST",
        name: "BLACK FOREST // DARK STREAM",
        subtitle: "DEADWOOD & TOXIC BASIN CQB | SLAG DAM +3 | DARKWOOD HUB +5 | QUARRY SALVAGE +3",
        sectors: [
            SectorDef {
                code: "A", name: "ALPHA // WEST SAWMILL", terrain_tag: "SAWMILL TOWN",
                x_tiles: 44, y_tiles: 164, radius_tiles: 30, vp_weight: 1,
                poly: &[(12, 132), (72, 132), (74, 196), (12, 196)],
            },
            SectorDef {
                code: "N", name: "NORTH // SLAG DAM", terrain_tag: "TOXIC DAM",
                x_tiles: 134, y_tiles: 38, radius_tiles: 32, vp_weight: 3,
                poly: &[(102, 12), (166, 12), (166, 64), (104, 66)],
            },
            SectorDef {
                code: "B", name: "BRAVO // DARKWOOD HUB", terrain_tag: "RUINED CROSSROADS",
                x_tiles: 118, y_tiles: 120, radius_tiles: 28, vp_weight: 5,
                poly: &[(92, 94), (144, 94), (144, 146), (92, 146)],
            },
            SectorDef {
                code: "S", name: "SOUTH // QUARRY SALVAGE", terrain_tag: "SALVAGE DEPOT",
                x_tiles: 112, y_tiles: 200, radius_tiles: 32, vp_weight: 3,
                poly: &[(82, 172), (144, 172), (144, 228), (82, 228)],
            },
            SectorDef {
                code: "C", name: "CHARLIE // ASH OUTPOST", terrain_tag: "DEADWOOD BASE",
                x_tiles: 199, y_tiles: 78, radius_tiles: 30, vp_weight: 1,
                poly: &[(174, 44), (228, 44), (228, 114), (170, 114)],
            },
        ],
        blue_entry: [(4, 48), (4, 176), (4, 206)],
        red_entry:  [(235, 48), (235, 68), (235, 190)],
    },
    MapSpec {
        id: 2,
        code: "BLACKOUT AIRFIELD",
        name: "BLACKOUT AIRFIELD // CANYON",
        subtitle: "FUEL DEPOT +3 (N) | DIAGONAL RUNWAY +4 (C) | CANYON CROSSING +3 (S)",
        sectors: [
            SectorDef {
                code: "A", name: "ALPHA // WEST HANGAR", terrain_tag: "HANGAR BASE",
                x_tiles: 44, y_tiles: 102, radius_tiles: 28, vp_weight: 1,
                poly: &[(12, 70), (72, 70), (74, 136), (12, 136)],
            },
            SectorDef {
                code: "N", name: "NORTH // FUEL DEPOT", terrain_tag: "FUEL COMPLEX",
                x_tiles: 115, y_tiles: 46, radius_tiles: 34, vp_weight: 3,
                poly: &[(78, 14), (158, 14), (160, 72), (80, 72)],
            },
            SectorDef {
                code: "B", name: "BRAVO // RUNWAY HUB", terrain_tag: "AIRFIELD APRON",
                x_tiles: 120, y_tiles: 120, radius_tiles: 32, vp_weight: 4,
                poly: &[(88, 84), (152, 84), (152, 152), (88, 152)],
            },
            SectorDef {
                code: "S", name: "SOUTH // CANYON CROSS", terrain_tag: "RIVER CROSSING",
                x_tiles: 124, y_tiles: 202, radius_tiles: 34, vp_weight: 3,
                poly: &[(84, 174), (164, 174), (164, 228), (84, 228)],
            },
            SectorDef {
                code: "C", name: "CHARLIE // EAST RADAR", terrain_tag: "RADAR SECTOR",
                x_tiles: 200, y_tiles: 139, radius_tiles: 28, vp_weight: 1,
                poly: &[(172, 108), (228, 108), (228, 170), (172, 170)],
            },
        ],
        blue_entry: [(4, 46), (4, 100), (4, 198)],
        red_entry:  [(235, 48), (235, 146), (235, 216)],
    },
];

/// Deployment X boundaries in tiles on 240-wide battlefield (WARNO 22% / 36% / 43% depth!)
pub fn deploy_max_x(team: u8, tier: u8) -> (i32, i32) {
    let depth = match tier {
        DEPLOY_RECON => 86,       // ~36% depth (WARNO Recon forward deploy!)
        DEPLOY_INFILTRATE => 103, // ~43% depth (WARNO Airborne/Deep forward deploy!)
        _ => 53,                  // ~22% depth (Main battlegroup deploy zone)
    };
    if team == 0 {
        (4, depth)
    } else {
        (MAP_W as i32 - 1 - depth, MAP_W as i32 - 5)
    }
}

#[inline(always)]
fn det_hash(x: i32, y: i32, salt: u32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(salt.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}

struct MapWriter<'a> {
    s: &'a mut SimState,
    /// Non-zero for every tile touched by ANY road or dirt spline (including shoulder clearance)
    /// so buildings & hedgerows NEVER clip onto paved roads or dirt tracks!
    road_mask: Vec<u8>,
}

impl<'a> MapWriter<'a> {
    fn new(s: &'a mut SimState) -> Self {
        s.tile_type.fill(TERRAIN_OPEN);
        s.tile_elev.fill(1);
        s.tile_hp.fill(0);
        s.tile_bldg.fill(BLDG_NONE);
        s.bldg_count = 0;
        s.b_active.fill(0);
        s.b_team.fill(-1);
        s.b_occ_cnt.fill(0);
        Self { s, road_mask: vec![0u8; MAP_TILES] }
    }

    #[inline]
    fn set(&mut self, x: i32, y: i32, kind: u8, hp: u16) {
        if x >= 0 && x < MAP_W as i32 && y >= 0 && y < MAP_H as i32 {
            let idx = (y as usize) * MAP_W + (x as usize);
            self.s.tile_type[idx] = kind;
            self.s.tile_hp[idx] = hp;
            if kind != TERRAIN_BUILDING {
                self.s.tile_bldg[idx] = BLDG_NONE;
            }
        }
    }

    #[inline]
    fn set_elev(&mut self, x: i32, y: i32, elev: u8) {
        if x >= 0 && x < MAP_W as i32 && y >= 0 && y < MAP_H as i32 {
            self.s.tile_elev[(y as usize) * MAP_W + (x as usize)] = elev;
        }
    }

    fn rect(&mut self, x0: i32, y0: i32, w: i32, h: i32, kind: u8, hp: u16) {
        for y in y0..(y0 + h) {
            for x in x0..(x0 + w) {
                self.set(x, y, kind, hp);
            }
        }
    }

    fn rect_if_open(&mut self, x0: i32, y0: i32, w: i32, h: i32, kind: u8, hp: u16) {
        for y in y0..(y0 + h) {
            for x in x0..(x0 + w) {
                if x >= 0 && x < MAP_W as i32 && y >= 0 && y < MAP_H as i32 {
                    let idx = (y as usize) * MAP_W + (x as usize);
                    if self.s.tile_type[idx] == TERRAIN_OPEN {
                        self.s.tile_type[idx] = kind;
                        self.s.tile_hp[idx] = hp;
                    }
                }
            }
        }
    }

    /// Carve an irregular natural deep-water lake / coolant reservoir (elev 0, TERRAIN_WATER).
    fn organic_lake(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, salt: u32) {
        let ph = (salt as f32) * 0.89;
        for y in (cy - ry - 7)..=(cy + ry + 7) {
            for x in (cx - rx - 7)..=(cx + rx + 7) {
                if x < 1 || x >= MAP_W as i32 - 1 || y < 1 || y >= MAP_H as i32 - 1 { continue; }
                let dx = x - cx;
                let dy = y - cy;
                let wob = (((x as f32 * 0.095 + ph).sin() * (y as f32 * 0.11 - ph).cos() * 28.0)
                    + ((x as f32 * 0.19 + y as f32 * 0.14).sin() * 14.0)) as i32;
                let norm = (dx * dx * 100) / (rx * rx).max(1) + (dy * dy * 100) / (ry * ry).max(1) + wob;
                if norm <= 98 {
                    self.set_elev(x, y, 0);
                    self.set(x, y, TERRAIN_WATER, 0);
                }
            }
        }
    }

    /// Paint a sweeping angled diagonal military airfield tarmac strip between `(x0, y0)` and `(x1, y1)`!
    fn diagonal_tarmac_strip(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, half_w_tiles: f32) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len_sq = (dx * dx + dy * dy).max(1.0);
        let pad = (half_w_tiles + 3.0) as i32;
        let min_x = (x0.min(x1) as i32 - pad).max(2);
        let max_x = (x0.max(x1) as i32 + pad).min(MAP_W as i32 - 3);
        let min_y = (y0.min(y1) as i32 - pad).max(2);
        let max_y = (y0.max(y1) as i32 + pad).min(MAP_H as i32 - 3);
        for ty in min_y..=max_y {
            for tx in min_x..=max_x {
                let px = tx as f32 + 0.5;
                let py = ty as f32 + 0.5;
                let t = (((px - x0) * dx + (py - y0) * dy) / len_sq).clamp(0.0, 1.0);
                let cx = x0 + dx * t;
                let cy = y0 + dy * t;
                let d = (px - cx).hypot(py - cy);
                if d <= half_w_tiles {
                    let idx = (ty as usize) * MAP_W + (tx as usize);
                    if self.s.tile_type[idx] != TERRAIN_WATER {
                        self.s.tile_type[idx] = TERRAIN_TARMAC;
                        self.s.tile_elev[idx] = 1;
                    }
                }
            }
        }
    }

    /// Rasterize curved off-grid Catmull-Rom roads into the tile grid:
    ///   - Paved highways stamp fast `TERRAIN_ROAD` (175% wheeled!) & span water with level-1 BRIDGES!
    ///   - Dirt lanes stamp country paths & carve shallow rocky `TERRAIN_FORD` crossings at 90 degrees!
    ///   - Also populates `self.road_mask` for EVERY spline (paved + dirt) so ZERO buildings/hedges clip roads!
    fn stamp_road_splines(&mut self, splines: &[RoadSpline]) {
        // Pass 0: Populate exact road/track shoulder clearance mask (`road_mask`) for ALL splines
        for sp in splines {
            let pad_px = sp.half_w_px * 0.55 + 3.0;
            for &(wx, wy) in &sp.pts {
                let tx0 = (((wx - pad_px) / (TILE_PX as f32)).floor() as i32).clamp(0, MAP_W as i32 - 1);
                let tx1 = (((wx + pad_px) / (TILE_PX as f32)).floor() as i32).clamp(0, MAP_W as i32 - 1);
                let ty0 = (((wy - pad_px) / (TILE_PX as f32)).floor() as i32).clamp(0, MAP_H as i32 - 1);
                let ty1 = (((wy + pad_px) / (TILE_PX as f32)).floor() as i32).clamp(0, MAP_H as i32 - 1);
                for ty in ty0..=ty1 {
                    let row = (ty as usize) * MAP_W;
                    for tx in tx0..=tx1 {
                        self.road_mask[row + (tx as usize)] = 1;
                    }
                }
            }
        }

        // Pass 1: Paved highways & curved spline bridges
        for sp in splines {
            if sp.is_dirt { continue; }
            let r_tiles = ((sp.half_w_px / (TILE_PX as f32)) + 0.35).clamp(0.85, 1.45);
            let r_sq = r_tiles * r_tiles;
            let ri = r_tiles.ceil() as i32;
            for &(wx, wy) in &sp.pts {
                let cx = wx / (TILE_PX as f32);
                let cy = wy / (TILE_PX as f32);
                let cxi = cx.floor() as i32;
                let cyi = cy.floor() as i32;
                for dy in -ri..=ri {
                    for dx in -ri..=ri {
                        let tx = cxi + dx;
                        let ty = cyi + dy;
                        if tx < 0 || tx >= MAP_W as i32 || ty < 0 || ty >= MAP_H as i32 { continue; }
                        let ddx = (tx as f32 + 0.5) - cx;
                        let ddy = (ty as f32 + 0.5) - cy;
                        if ddx * ddx + ddy * ddy <= r_sq {
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            let cur = self.s.tile_type[idx];
                            if cur == TERRAIN_WATER || cur == TERRAIN_FORD {
                                if sp.is_bridge_capable {
                                    self.s.tile_elev[idx] = 1;
                                    self.s.tile_type[idx] = TERRAIN_ROAD;
                                    self.s.tile_bldg[idx] = BLDG_NONE;
                                }
                            } else if cur != TERRAIN_WALL {
                                self.s.tile_type[idx] = TERRAIN_ROAD;
                                self.s.tile_bldg[idx] = BLDG_NONE;
                            }
                        }
                    }
                }
            }
        }

        // Pass 2: Country dirt tracks carving shallow rocky RIVER FORDS (`TERRAIN_FORD`) across water!
        for sp in splines {
            if !sp.is_dirt { continue; }
            let r_tiles = ((sp.half_w_px / (TILE_PX as f32)) + 0.38).clamp(0.85, 1.30);
            let r_sq = r_tiles * r_tiles;
            let ri = r_tiles.ceil() as i32;
            for &(wx, wy) in &sp.pts {
                let cx = wx / (TILE_PX as f32);
                let cy = wy / (TILE_PX as f32);
                let cxi = cx.floor() as i32;
                let cyi = cy.floor() as i32;
                for dy in -ri..=ri {
                    for dx in -ri..=ri {
                        let tx = cxi + dx;
                        let ty = cyi + dy;
                        if tx < 0 || tx >= MAP_W as i32 || ty < 0 || ty >= MAP_H as i32 { continue; }
                        let ddx = (tx as f32 + 0.5) - cx;
                        let ddy = (ty as f32 + 0.5) - cy;
                        if ddx * ddx + ddy * ddy <= r_sq {
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            let cur = self.s.tile_type[idx];
                            if cur == TERRAIN_WATER {
                                if sp.is_ford_capable {
                                    self.s.tile_elev[idx] = 0;
                                    self.s.tile_type[idx] = TERRAIN_FORD;
                                }
                            } else if matches!(cur, TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER | TERRAIN_HYDRO_FARM) {
                                self.s.tile_type[idx] = TERRAIN_OPEN;
                            }
                        }
                    }
                }
            }
        }

        // Pass 3: Grade every paved road tile crossing an elevation step into `TERRAIN_RAMP`
        let mut ramp_coords = Vec::new();
        for ty in 1..(MAP_H - 1) {
            for tx in 1..(MAP_W - 1) {
                let idx = ty * MAP_W + tx;
                if self.s.tile_type[idx] != TERRAIN_ROAD { continue; }
                let el = self.s.tile_elev[idx];
                let diff_n = (self.s.tile_elev[(ty - 1) * MAP_W + tx] as i32 - el as i32).abs() == 1
                    && self.s.tile_type[(ty - 1) * MAP_W + tx] != TERRAIN_WATER;
                let diff_s = (self.s.tile_elev[(ty + 1) * MAP_W + tx] as i32 - el as i32).abs() == 1
                    && self.s.tile_type[(ty + 1) * MAP_W + tx] != TERRAIN_WATER;
                let diff_w = (self.s.tile_elev[ty * MAP_W + (tx - 1)] as i32 - el as i32).abs() == 1
                    && self.s.tile_type[ty * MAP_W + (tx - 1)] != TERRAIN_WATER;
                let diff_e = (self.s.tile_elev[ty * MAP_W + (tx + 1)] as i32 - el as i32).abs() == 1
                    && self.s.tile_type[ty * MAP_W + (tx + 1)] != TERRAIN_WATER;
                if diff_n || diff_s || diff_w || diff_e {
                    ramp_coords.push(idx);
                }
            }
        }
        for idx in ramp_coords {
            self.s.tile_type[idx] = TERRAIN_RAMP;
        }
    }

    /// Carve a dramatically meandering curved sunken river along `y0..y1` using `center_x(y)`.
    fn curved_river<F: Fn(i32) -> (i32, i32)>(&mut self, y0: i32, y1: i32, river_fn: F) {
        for y in y0..y1 {
            let (cx, half_w) = river_fn(y);
            for dx in -half_w..=half_w {
                self.set_elev(cx + dx, y, 0);
                self.set(cx + dx, y, TERRAIN_WATER, 0);
            }
        }
    }

    /// Carve a winding east-west river/canyon along `x0..x1` using `center_y(x)`.
    fn curved_creek_ew<F: Fn(i32) -> (i32, i32)>(&mut self, x0: i32, x1: i32, creek_fn: F) {
        for x in x0..x1 {
            let (cy, half_h) = creek_fn(x);
            for dy in -half_h..=half_h {
                self.set_elev(x, cy + dy, 0);
                self.set(x, cy + dy, TERRAIN_WATER, 0);
            }
        }
    }

    /// Stamp a waist-high tactical battlement / hedgerow / fortification line (`TERRAIN_LIGHT_COVER`)
    /// so infantry can fight behind sandbags, pillboxes, barrels & low walls with clear sightlines!
    #[allow(dead_code)]
    fn hedgerow(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, _dense_core: bool) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for s in 0..=steps {
            let x = x0 + ((x1 - x0) * s) / steps;
            let y = y0 + ((y1 - y0) * s) / steps;
            if x < 1 || x >= MAP_W as i32 - 1 || y < 1 || y >= MAP_H as i32 - 1 { continue; }
            let idx = (y as usize) * MAP_W + (x as usize);
            let cur = self.s.tile_type[idx];
            if matches!(cur, TERRAIN_OPEN | TERRAIN_HYDRO_FARM) && self.road_mask[idx] == 0 {
                self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
            }
        }
    }

    /// Stamp a deliberate military battlement / trench / fortification ribbon (`TERRAIN_LIGHT_COVER`)
    /// with intermittent crossing lanes so infantry can hold strongpoints across barren open terrain!
    #[allow(dead_code)]
    fn battlement_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, half_w: i32) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for s in 0..=steps {
            // Natural assault/vehicle lane breach every ~12 tiles
            if (s % 13) == 6 || (s % 13) == 7 {
                continue;
            }
            let cx = x0 + ((x1 - x0) * s) / steps;
            let cy = y0 + ((y1 - y0) * s) / steps;
            for dy in -half_w..=half_w {
                for dx in -half_w..=half_w {
                    let x = cx + dx;
                    let y = cy + dy;
                    if x < 3 || x >= MAP_W as i32 - 3 || y < 3 || y >= MAP_H as i32 - 3 {
                        continue;
                    }
                    let idx = (y as usize) * MAP_W + (x as usize);
                    if matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                        && self.road_mask[idx] == 0
                        && !self.overlaps_urban_feature(self.s.map_id, x, y, 1, 1)
                    {
                        self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
                    }
                }
            }
        }
    }

    /// Stamp a natural organic European/WARNO woodland (ZERO ruler-straight polygon edges AND
    /// ZERO uniform circles!): multi-octave sinusoidal domain warping carves sweeping forest coves,
    /// protruding timber peninsulas, irregular clearings/glades & feathered scrub fringes while
    /// conforming cleanly around roads, rivers, towns & urban fighting areas!
    #[allow(dead_code)]
    fn shaped_woodland_poly(&mut self, poly: &[(i16, i16)], dense_pct: u32, salt: u32) {
        if poly.len() < 3 { return; }
        let mut min_x = MAP_W as i32 - 2;
        let mut max_x = 2i32;
        let mut min_y = MAP_H as i32 - 2;
        let mut max_y = 2i32;
        for &(vx, vy) in poly {
            min_x = min_x.min(vx as i32);
            max_x = max_x.max(vx as i32);
            min_y = min_y.min(vy as i32);
            max_y = max_y.max(vy as i32);
        }
        min_x = (min_x - 14).clamp(2, MAP_W as i32 - 3);
        max_x = (max_x + 14).clamp(2, MAP_W as i32 - 3);
        min_y = (min_y - 14).clamp(2, MAP_H as i32 - 3);
        max_y = (max_y + 14).clamp(2, MAP_H as i32 - 3);

        let ph = (salt as f32) * 0.73;
        for y in min_y..=max_y {
            let fy = y as f32;
            for x in min_x..=max_x {
                let fx = x as f32;
                let h = det_hash(x, y, salt);
                // 3-octave smooth domain warp (~6-11 tile organic bays, coves, tree tongues & natural scallops!)
                let wx_warp = ((fy * 0.082 + ph).sin() * 5.6
                    + (fx * 0.058 - fy * 0.073 + ph * 1.7).cos() * 4.2
                    + (fy * 0.21 + fx * 0.15 - ph * 0.6).sin() * 2.3)
                    .round() as i32;
                let wy_warp = ((fx * 0.079 - ph * 1.3).cos() * 5.6
                    + (fy * 0.064 + fx * 0.071 + ph * 0.9).sin() * 4.2
                    + (fx * 0.19 - fy * 0.17 + ph * 1.1).cos() * 2.3)
                    .round() as i32;
                let jx = x + wx_warp + ((h & 3) as i32) - 1;
                let jy = y + wy_warp + (((h >> 2) & 3) as i32) - 1;
                if !point_in_poly_tiles(jx, jy, poly) {
                    continue;
                }
                let idx = (y as usize) * MAP_W + (x as usize);
                if !matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                    || self.road_mask[idx] != 0
                {
                    continue;
                }
                if self.overlaps_urban_feature(self.s.map_id, x, y, 1, 1) {
                    continue;
                }
                // Detect natural outer 3-tile feathered woodland rim using warped coordinates
                let deep = point_in_poly_tiles(jx - 3, jy, poly)
                    && point_in_poly_tiles(jx + 3, jy, poly)
                    && point_in_poly_tiles(jx, jy - 3, poly)
                    && point_in_poly_tiles(jx, jy + 3, poly);
                // Carve occasional tiny organic woodland clearings / glades inside huge deep forests!
                let glade_wave = (fx * 0.115 + ph * 0.4).sin() * (fy * 0.11 - ph * 0.8).cos()
                    + (fx * 0.055 + fy * 0.065 + ph).sin() * 0.35;
                if deep && glade_wave > 0.96 {
                    continue;
                }
                let roll = (h >> 5) % 100;
                if deep && roll < dense_pct {
                    self.s.tile_type[idx] = TERRAIN_DENSE_COVER;
                } else {
                    self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
                }
            }
        }
    }

    /// Cut a realistic narrow forestry firebreak clearing (`TERRAIN_OPEN`) through dense woodland
    /// with gentle organic edge irregularity so timber edges stay natural!
    #[allow(dead_code)]
    fn firebreak_cut(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, half_w: i32) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for s in 0..=steps {
            let wob = (((s as f32) * 0.14).sin() * 1.4).round() as i32;
            let horiz = (x1 - x0).abs() >= (y1 - y0).abs();
            let cx = x0 + ((x1 - x0) * s) / steps + if horiz { 0 } else { wob };
            let cy = y0 + ((y1 - y0) * s) / steps + if horiz { wob } else { 0 };
            for dy in -half_w..=half_w {
                for dx in -half_w..=half_w {
                    let x = cx + dx;
                    let y = cy + dy;
                    if x < 2 || y < 2 || x >= MAP_W as i32 - 2 || y >= MAP_H as i32 - 2 { continue; }
                    let idx = (y as usize) * MAP_W + (x as usize);
                    if matches!(self.s.tile_type[idx], TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER) {
                        self.s.tile_type[idx] = TERRAIN_OPEN;
                    }
                }
            }
        }
    }

    /// Stamp compact, road- & river-contained agricultural farm estates (`TERRAIN_HYDRO_FARM`)
    /// with clean boundary-to-boundary ditches, continuous unbroken hedgerows / dry-stone banks
    /// (ONE purposeful entrance per divider), and neat spaced windbreak tree lines — ZERO random scatter!
    fn stamp_farm_parcels(&mut self, map_id: i32) {
        let raster = build_farm_estate_raster(map_id);
        for ty in 2..(MAP_H - 2) {
            let row = ty * MAP_W;
            for tx in 2..(MAP_W - 2) {
                let idx = row + tx;
                if raster.estate_id[idx] != 255
                    && self.s.tile_type[idx] == TERRAIN_OPEN
                    && self.road_mask[idx] == 0
                {
                    self.s.tile_type[idx] = TERRAIN_HYDRO_FARM;
                }
            }
        }
        // Walk each estate's clean boundary-to-boundary internal dividers!
        for (ei, est) in map_farm_estates(map_id).iter().enumerate() {
            for div in est.dividers {
                if div.kind == DividerKind::Ditch {
                    continue; // Continuous 3D-shaded ditch in `landscape.rs` (100% passable, zero props!)
                }
                let vx = div.bx - div.ax;
                let vy = div.by - div.ay;
                let len = vx.hypot(vy).max(1.0);
                let steps = (len * 2.0).ceil() as i32;
                let g_proj = if div.gate_t >= 0.0 { div.gate_t * len } else { -100.0 };

                match div.kind {
                    DividerKind::Hedgerow | DividerKind::StoneBank => {
                        // Continuous unbroken 1-tile-wide hedgerow/stone-bank line with ONLY ONE 4-tile opening at `gate_t`!
                        let mut last_xy = (-1i32, -1i32);
                        for s in 0..=steps {
                            let proj = (s as f32) * (len / (steps as f32));
                            if (proj - g_proj).abs() < 2.2 {
                                continue; // Single clean 4-tile entrance!
                            }
                            let tx = (div.ax + vx * (proj / len)).floor() as i32;
                            let ty = (div.ay + vy * (proj / len)).floor() as i32;
                            if (tx, ty) == last_xy || tx < 3 || ty < 3 || tx >= MAP_W as i32 - 3 || ty >= MAP_H as i32 - 3 {
                                continue;
                            }
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            if raster.estate_id[idx] == ei as u8
                                && self.road_mask[idx] == 0
                                && matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                            {
                                self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
                                last_xy = (tx, ty);
                            }
                        }
                    }
                    DividerKind::SparseTrees => {
                        // Neat straight windbreak line of 3–5 evenly spaced gnarled deadwood trees (4.8-tile pitch!)
                        let mut proj = 2.6f32;
                        while proj <= len - 2.4 {
                            let tx = (div.ax + vx * (proj / len)).floor() as i32;
                            let ty = (div.ay + vy * (proj / len)).floor() as i32;
                            if tx >= 4 && ty >= 4 && tx < MAP_W as i32 - 4 && ty < MAP_H as i32 - 4 {
                                let idx = (ty as usize) * MAP_W + (tx as usize);
                                if raster.estate_id[idx] == ei as u8
                                    && self.road_mask[idx] == 0
                                    && matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                                {
                                    self.s.tile_type[idx] = TERRAIN_DENSE_COVER;
                                }
                            }
                            proj += 4.8;
                        }
                    }
                    DividerKind::Ditch => {}
                }
            }
        }
    }

    // ========================================================================
    // SELF-CONTAINED SKIRMISH MICROCOSM BUILDERS (Ground-Up Level Design!)
    // Every zone is engineered as its own tactical mini-map with explicit floor,
    // perimeter gates, open firing lanes, navigable passes & focal landmarks!
    // ========================================================================

    #[inline]
    fn can_stamp_cover(&self, x: i32, y: i32) -> bool {
        if x < 4 || x >= MAP_W as i32 - 4 || y < 4 || y >= MAP_H as i32 - 4 { return false; }
        let idx = (y as usize) * MAP_W + (x as usize);
        if self.road_mask[idx] != 0 { return false; }
        if self.overlaps_urban_feature(self.s.map_id, x, y, 1, 1) { return false; }
        matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM | TERRAIN_INDUSTRIAL | TERRAIN_PLAZA)
    }

    /// 1. SELF-CONTAINED CONTAINER & SALVAGE DEPOT:
    ///    - Crisp rectilinear concrete yard (`TERRAIN_INDUSTRIAL`), perimeter blast walls with
    ///      wide 5-tile truck entry gates (`gate_mask`: 1=N, 2=S, 4=W, 8=E),
    ///    - Parallel 2x2 container bays separated by 3-4 tile wide driveable truck aisles + cross-road,
    ///    - Gatehouse/warehouse building on one flank + oil-barrel/pipe/jersey low cover at aisle corners!
    fn planned_container_depot(&mut self, cx: i32, cy: i32, hw: i32, hh: i32, gate_mask: u8, salt: u32) {
        let x0 = (cx - hw).clamp(5, MAP_W as i32 - 6);
        let x1 = (cx + hw).clamp(5, MAP_W as i32 - 6);
        let y0 = (cy - hh).clamp(5, MAP_H as i32 - 6);
        let y1 = (cy + hh).clamp(5, MAP_H as i32 - 6);
        let base_el = self.s.tile_elev[(cy.clamp(4, MAP_H as i32 - 5) as usize) * MAP_W + (cx.clamp(4, MAP_W as i32 - 5) as usize)];

        // 1. Concrete industrial yard deck
        self.pave_lot(x0, y0, x1 - x0 + 1, y1 - y0 + 1, TERRAIN_INDUSTRIAL, base_el);

        // 2. Non-formulaic war-torn perimeter walls (varied L-shaped, U-shaped, angled diagonal-flank &
        //    heavily shelled breached perimeters — ZERO cookie-cutter 4-walled rectangular boxes!)
        let layout_mode = (salt / 3 + salt) % 4;
        // Decide which sides carry concrete perimeter walls (never all 4 solid!)
        let wall_n = matches!(layout_mode, 0 | 2 | 3);
        let wall_s = matches!(layout_mode, 1 | 2);
        let wall_w = matches!(layout_mode, 0 | 1 | 3);
        let wall_e = matches!(layout_mode, 2 | 3);

        // Stamp battered perimeter wall segments with wide 5-tile truck gates AND organic bombed-out breaches!
        let stamp_breached_wall = |this: &mut Self, ax: i32, ay: i32, bx: i32, by: i32, gate: bool, s_salt: u32| {
            let steps = (bx - ax).abs().max((by - ay).abs()).max(1);
            let breach_pos = 3 + ((det_hash(ax, ay, s_salt) as i32) % (steps - 5).max(1));
            for k in 0..=steps {
                if gate && (k - steps / 2).abs() <= 2 { continue; } // 5-tile wide truck gate!
                if steps >= 11 && (k - breach_pos).abs() <= 1 {
                    // Blown-open artillery crater breach through the wall!
                    let x = ax + ((bx - ax) * k) / steps;
                    let y = ay + ((by - ay) * k) / steps;
                    if k == breach_pos && this.can_stamp_cover(x, y) {
                        this.set(x, y, TERRAIN_RUIN, 0);
                    }
                    continue;
                }
                let x = ax + ((bx - ax) * k) / steps;
                let y = ay + ((by - ay) * k) / steps;
                if this.can_stamp_cover(x, y) {
                    this.set(x, y, TERRAIN_WALL, 0);
                }
            }
        };

        if wall_n { stamp_breached_wall(self, x0, y0, x1 - if layout_mode == 0 { 5 } else { 0 }, y0, (gate_mask & 1) != 0, salt + 11); }
        if wall_s { stamp_breached_wall(self, x0 + if layout_mode == 1 { 5 } else { 0 }, y1, x1, y1, (gate_mask & 2) != 0, salt + 23); }
        if wall_w { stamp_breached_wall(self, x0, y0, x0, y1 - if layout_mode == 0 { 4 } else { 0 }, (gate_mask & 4) != 0, salt + 37); }
        if wall_e { stamp_breached_wall(self, x1, y0 + if layout_mode == 2 { 4 } else { 0 }, x1, y1, (gate_mask & 8) != 0, salt + 51); }

        // 3. Warehouse & Gatehouse buildings anchored neatly on one edge of the yard
        self.try_building_paved(x0 + 2, y0 + 2, 4, 2, 1, BVAR_HANGAR, 350, TERRAIN_INDUSTRIAL);
        self.try_building_paved(x1 - 5, y0 + 2, 3, 2, 2, BVAR_FACTORY, 320, TERRAIN_INDUSTRIAL);

        // 4. Organized parallel container rows (2x2 bays) on BOTH north & south flanks of the central haul lane!
        let row_ys = [y0 + 5, cy + 3];
        for &by in &row_ys {
            if by + 2 > y1 - 1 {
                continue;
            }
            let mut bx = x0 + 2;
            while bx + 2 <= x1 - 2 {
                if (bx - cx).abs() <= 1 {
                    bx += 3;
                    continue; // Clear central N-S truck haul avenue!
                }
                let h = det_hash(bx, by, salt);
                if (h % 6) != 0 {
                    // Single crisp 2x2 container/scrapbox bay -> 1 clean stacked prop surrounded by wide aisles!
                    for dy in 0..2 {
                        for dx in 0..2 {
                            if self.can_stamp_cover(bx + dx, by + dy) {
                                self.set(bx + dx, by + dy, TERRAIN_DENSE_COVER, 0);
                            }
                        }
                    }
                    // Tuck waist-high oil barrels / conduit pipes at ONE bay corner (keeping 2-tile aisles wide!)
                    if self.can_stamp_cover(bx + 2, by) {
                        self.set(bx + 2, by, TERRAIN_LIGHT_COVER, 0);
                    }
                } else if self.can_stamp_cover(bx, by) {
                    self.set(bx, by, TERRAIN_LIGHT_COVER, 0);
                }
                bx += 4; // 2-tile bay + 2-tile driveable truck aisle!
            }
        }

        // 5. Gate checkpoint low cover (pipes & oil barrels flanking entryways — clear of the 5-tile vehicle lane!)
        for &ox in &[-4, 4] {
            if wall_n && (gate_mask & 1) != 0 && self.can_stamp_cover(cx + ox, y0 + 1) {
                self.set(cx + ox, y0 + 1, TERRAIN_LIGHT_COVER, 0);
            }
            if wall_s && (gate_mask & 2) != 0 && self.can_stamp_cover(cx + ox, y1 - 1) {
                self.set(cx + ox, y1 - 1, TERRAIN_LIGHT_COVER, 0);
            }
        }
    }

    /// 2. SELF-CONTAINED FORTIFIED MILITARY REDOUBT:
    ///    - Directional perimeter facing `(face_dx, face_dy)` overlooking an open barren kill-zone,
    ///    - Outer arc of waist-high sandbagged battlements, concrete pillboxes & dragon's teeth,
    ///    - Anchored corner Hesco bastions (`2x2`), command bunker/relay + tarmac courtyard in rear!
    fn planned_military_redoubt(&mut self, cx: i32, cy: i32, hw: i32, hh: i32, face_dx: i32, face_dy: i32, salt: u32) {
        let base_el = self.s.tile_elev[(cy.clamp(4, MAP_H as i32 - 5) as usize) * MAP_W + (cx.clamp(4, MAP_W as i32 - 5) as usize)];
        // Command bunker / hangar core inside the rear half of the compound (tight tarmac apron ONLY under built core!)
        let pad_cx = cx - face_dx * 2;
        let pad_cy = cy - face_dy * 2;
        let b1 = self.try_building_paved(pad_cx - 2, pad_cy - 1, 3, 2, 2, BVAR_RELAY, 355, TERRAIN_TARMAC);
        let b2 = self.try_building_paved(pad_cx + 3, pad_cy - 1, 3, 2, 1, BVAR_HANGAR, 330, TERRAIN_TARMAC);
        if b1 && b2 {
            self.pave_lot(pad_cx - 3, pad_cy - 2, 10, 5, TERRAIN_TARMAC, base_el);
        }

        // Directional outer perimeter defense belt (forward wall + 2 flanking wings; open rear supply entrance!)
        let x0 = cx - hw;
        let x1 = cx + hw;
        let y0 = cy - hh;
        let y1 = cy + hh;

        // Non-formulaic military redoubt sandbag architecture (angled 45° chevron / asymmetric L / staggered echelon)
        // with wide 5-tile armored sally ports AND zero 3-way jagged cross intersections!
        let stamp_fort_seg = |this: &mut Self, ax: i32, ay: i32, bx: i32, by: i32| {
            let steps = (bx - ax).abs().max((by - ay).abs()).max(1);
            for s in 0..=steps {
                if steps >= 11 && (s - steps / 2).abs() <= 2 {
                    continue;
                }
                let x = ax + ((bx - ax) * s) / steps;
                let y = ay + ((by - ay) * s) / steps;
                if this.can_stamp_cover(x, y) {
                    this.set(x, y, TERRAIN_LIGHT_COVER, 0);
                }
            }
        };

        let redoubt_style = (salt + (face_dx.unsigned_abs() + face_dy.unsigned_abs() * 2)) % 3;
        if redoubt_style == 0 {
            // Style 0: Clean angled 45° screen-horizontal (`—`) or screen-vertical (`|`) forward defense belt
            // with wide 5-tile armored center sally-port (ZERO colliding flank T-junctions!)
            let span = (hw.min(hh) + 1).min(9);
            for k in -span..=span {
                if k.abs() <= 2 { continue; }
                let (dx, dy) = if face_dy != 0 {
                    (cx + k, cy + face_dy * (hh - 3) - k)
                } else {
                    (cx + face_dx * (hw - 3) + k, cy + k)
                };
                if self.can_stamp_cover(dx, dy) {
                    self.set(dx, dy, TERRAIN_LIGHT_COVER, 0);
                }
            }
        } else if redoubt_style == 1 {
            // Style 1: Asymmetric L-shaped fortified salient (2 battered legs + open flank approach!)
            if face_dy >= 0 { stamp_fort_seg(self, x0, y1, x1 - 3, y1); }
            else { stamp_fort_seg(self, x0 + 3, y0, x1, y0); }
            if face_dx >= 0 { stamp_fort_seg(self, x1, y0 + 2, x1, y1); }
            else { stamp_fort_seg(self, x0, y0, x0, y1 - 2); }
        } else {
            // Style 2: Staggered dual-echelon defensive arcs (forward firing line + offset flank wing, NO 3-sided box!)
            if face_dy >= 0 {
                stamp_fort_seg(self, x0 + 1, y1, cx - 2, y1);
                stamp_fort_seg(self, cx + 3, y1 - 2, x1, y1 - 2);
            } else {
                stamp_fort_seg(self, x0, y0 + 2, cx - 3, y0 + 2);
                stamp_fort_seg(self, cx + 2, y0, x1 - 1, y0);
            }
            if face_dx > 0 { stamp_fort_seg(self, x1, y0 + 2, x1, cy + 3); }
            else if face_dx < 0 { stamp_fort_seg(self, x0, cy - 3, x0, y1 - 2); }
        }

        // Only 2 asymmetric Hesco Bastion strongpoints (NOT all 4 corners!)
        let b_pick = (salt & 1) as usize;
        let bastions = if b_pick == 0 {
            [(x0 + 2, y0 + 2), (x1 - 3, y1 - 3)]
        } else {
            [(x1 - 3, y0 + 2), (x0 + 2, y1 - 3)]
        };
        for &(kx, ky) in &bastions {
            for dy in 0..2 {
                for dx in 0..2 {
                    if self.can_stamp_cover(kx + dx, ky + dy) {
                        self.set(kx + dx, ky + dy, TERRAIN_DENSE_COVER, 0);
                    }
                }
            }
        }
    }

    /// 3. SELF-CONTAINED SHATTERED RUIN QUARTER:
    ///    - Cracked concrete block bisected by a clear 3-tile broken street,
    ///    - 4-corner directional ruin pads (paired with `map_ruin_landmarks` North corner `22` & Factory/Skyscraper!),
    ///    - 1-2 surviving garrisonable buildings on the rim + interior low street walls, oil barrels & burnt cars!
    fn planned_ruin_quarter(&mut self, cx: i32, cy: i32, hw: i32, hh: i32, salt: u32) {
        let x0 = (cx - hw).clamp(5, MAP_W as i32 - 6);
        let x1 = (cx + hw).clamp(5, MAP_W as i32 - 6);
        let y0 = (cy - hh).clamp(5, MAP_H as i32 - 6);
        let y1 = (cy + hh).clamp(5, MAP_H as i32 - 6);
        let base_el = self.s.tile_elev[(cy.clamp(4, MAP_H as i32 - 5) as usize) * MAP_W + (cx.clamp(4, MAP_W as i32 - 5) as usize)];

        self.pave_lot(x0, y0, x1 - x0 + 1, y1 - y0 + 1, TERRAIN_PLAZA, base_el);

        // Stamp 2x2 TERRAIN_RUIN corner pads + central rubble courtyard (leaving 3-tile broken cross-avenue clear!)
        for &(kx, ky) in &[(x0 + 1, y0 + 1), (x1 - 3, y0 + 1), (x0 + 1, y1 - 3), (x1 - 3, y1 - 3)] {
            for dy in 0..3 {
                for dx in 0..3 {
                    if self.can_stamp_cover(kx + dx, ky + dy) {
                        self.set(kx + dx, ky + dy, TERRAIN_RUIN, 0);
                    }
                }
            }
        }
        // Central landmark rubble pad
        for dy in -2..=2 {
            for dx in -2..=2 {
                if self.can_stamp_cover(cx + dx, cy + dy) {
                    self.set(cx + dx, cy + dy, TERRAIN_RUIN, 0);
                }
            }
        }

        // 1 surviving brutalist overwatch shell tucked cleanly on the outer north-west or south-east flank
        // so all 4 directional corner ruins (`22/27`, `28/29`, `30/31`, `32/33`) + outer & interior ruin walls stay crisp!
        let v1 = if (salt & 1) == 0 { BVAR_TENEMENT } else { BVAR_COMMERCIAL };
        self.try_building_paved(x0 - 2, cy - 1, 3, 2, 2, v1, 285, TERRAIN_PLAZA);

        // Varied, war-torn low street wall fragments & angled courtyard dividers (ZERO repeated 4-wall boxes!)
        let r_style = salt % 3;
        if r_style == 0 {
            // L-shaped broken courtyard low wall on North-West + angled screen-horizontal barricade on South-East!
            for x in (x0 + 1)..=(cx - 2) {
                if self.can_stamp_cover(x, y0) { self.set(x, y0, TERRAIN_LIGHT_COVER, 0); }
            }
            for y in (y0 + 1)..=(cy - 1) {
                if self.can_stamp_cover(x0 + 1, y) { self.set(x0 + 1, y, TERRAIN_LIGHT_COVER, 0); }
            }
            for k in 0..5 {
                if self.can_stamp_cover(cx + 1 + k, y1 - k) {
                    self.set(cx + 1 + k, y1 - k, TERRAIN_LIGHT_COVER, 0);
                }
            }
        } else if r_style == 1 {
            // Broken staggered street barricades framing ONE side of the avenue only!
            for x in (x0 + 2)..=(cx - 3) {
                if self.can_stamp_cover(x, y1) { self.set(x, y1, TERRAIN_LIGHT_COVER, 0); }
            }
            for y in (cy - 1)..=(y1 - 1) {
                if self.can_stamp_cover(x1, y) { self.set(x1, y, TERRAIN_LIGHT_COVER, 0); }
            }
        } else {
            // Angled screen-vertical (`|`) broken low wall bisecting the outer flank + short south wall stub
            for k in 0..5 {
                if self.can_stamp_cover(x0 + k, y0 + 1 + k) {
                    self.set(x0 + k, y0 + 1 + k, TERRAIN_LIGHT_COVER, 0);
                }
            }
            for x in (cx + 2)..=(x1 - 1) {
                if self.can_stamp_cover(x, y0) { self.set(x, y0, TERRAIN_LIGHT_COVER, 0); }
            }
        }
    }

    /// 4. SELF-CONTAINED DEADWOOD GROVE (~60% of original density, ZERO random fortifications!):
    ///    - Organic multi-octave twisted-deadwood forest filled with `TERRAIN_DENSE_COVER`,
    ///    - Carves a clear 3.5-tile winding open ash logging trail + 2 open ambush glades straight through,
    ///    - ZERO sandbags, pillboxes, or man-made fortifications inside wooded areas!
    fn planned_deadwood_grove(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, trail_horiz: bool, salt: u32) {
        let x0 = (cx - rx - 4).clamp(4, MAP_W as i32 - 5);
        let x1 = (cx + rx + 4).clamp(4, MAP_W as i32 - 5);
        let y0 = (cy - ry - 4).clamp(4, MAP_H as i32 - 5);
        let y1 = (cy + ry + 4).clamp(4, MAP_H as i32 - 5);
        let ph = (salt as f32) * 0.67;

        let glade1 = (cx, cy);
        let glade2 = if trail_horiz { (cx + rx / 3, cy - ry / 3) } else { (cx - rx / 3, cy + ry / 3) };

        for y in y0..=y1 {
            let fy = y as f32;
            for x in x0..=x1 {
                let fx = x as f32;
                let nx = (x - cx) as f32 / (rx.max(1) as f32);
                let ny = (y - cy) as f32 / (ry.max(1) as f32);
                // Natural multi-octave organic forest coves & peninsulas
                let wob = (fx * 0.09 + ph).sin() * (fy * 0.08 - ph).cos() * 0.24
                    + (fx * 0.17 - fy * 0.14 + ph).sin() * 0.12;
                if nx * nx + ny * ny + wob > 0.94 {
                    continue;
                }
                // Carve a crisp 3.5-tile wide winding open ash logging trail through the deadwood!
                let dist_trail = if trail_horiz {
                    let ty_trail = cy as f32 + (fx * 0.10 + ph).sin() * 4.8;
                    (fy - ty_trail).abs()
                } else {
                    let tx_trail = cx as f32 + (fy * 0.10 + ph).sin() * 4.8;
                    (fx - tx_trail).abs()
                };
                // Carve 2 natural open ash ambush glades (`r ~ 4.5` tiles)
                let d1 = (x - glade1.0).pow(2) + (y - glade1.1).pow(2);
                let d2 = (x - glade2.0).pow(2) + (y - glade2.1).pow(2);
                if dist_trail <= 2.4 || d1 <= 20 || d2 <= 14 {
                    continue;
                }
                if !self.can_stamp_cover(x, y) {
                    continue;
                }
                let idx = (y as usize) * MAP_W + (x as usize);
                if self.s.tile_type[idx] != TERRAIN_OPEN
                    || is_in_farmstead(self.s.map_id, x, y)
                    || map_district_theme(self.s.map_id, x as usize, y as usize) != DistrictTheme::Deadwood
                {
                    continue;
                }
                // Standing woodland trees ONLY inside dense forest body (NEVER felled logs tucked inside trees!)
                self.set(x, y, TERRAIN_DENSE_COVER, 0);
            }
        }

        // Place natural felled dead trees (`TERRAIN_LIGHT_COVER`) STRICTLY in genuine open spaces:
        //   1. Center of the two wide open ambush glades (3+ tiles clear of every standing tree),
        //   2. Occasional solitary windfall logs in open clearings outside the woodland edge!
        let has_no_nearby_trees = |s: &SimState, cx0: i32, cy0: i32, rad: i32| -> bool {
            for dy in -rad..=rad {
                for dx in -rad..=rad {
                    let nx = cx0 + dx;
                    let ny = cy0 + dy;
                    if nx < 1 || ny < 1 || nx >= MAP_W as i32 - 1 || ny >= MAP_H as i32 - 1 {
                        return false;
                    }
                    if s.tile_type[(ny as usize) * MAP_W + (nx as usize)] == TERRAIN_DENSE_COVER {
                        return false;
                    }
                }
            }
            true
        };
        let try_place_open_felled = |this: &mut Self, fx0: i32, fy0: i32| {
            if fx0 < 4 || fy0 < 4 || fx0 >= MAP_W as i32 - 4 || fy0 >= MAP_H as i32 - 4 {
                return;
            }
            let idx = (fy0 as usize) * MAP_W + (fx0 as usize);
            if this.s.tile_type[idx] == TERRAIN_OPEN
                && this.can_stamp_cover(fx0, fy0)
                && !is_in_farmstead(this.s.map_id, fx0, fy0)
                && map_district_theme(this.s.map_id, fx0 as usize, fy0 as usize) == DistrictTheme::Deadwood
                && has_no_nearby_trees(&this.s, fx0, fy0, 2)
            {
                this.set(fx0, fy0, TERRAIN_LIGHT_COVER, 0);
            }
        };
        // Open glade clearings (naturally clear of standing tree canopy!)
        try_place_open_felled(self, glade1.0, glade1.1);
        try_place_open_felled(self, glade2.0, glade2.1);
        // 2-3 sparse windfall trunks resting cleanly out in open clearings beyond the treeline!
        let ring_offsets = [
            (rx + 4, 0),
            (-(rx + 4), 1),
            (0, ry + 4),
            (1, -(ry + 4)),
            (rx + 2, ry + 2),
            (-(rx + 2), -(ry + 2)),
        ];
        for (ri, &(ox, oy)) in ring_offsets.iter().enumerate() {
            let h = det_hash(cx + ox, cy + oy, salt.wrapping_add(913 + ri as u32));
            if (h % 100) < 48 {
                try_place_open_felled(self, cx + ox, cy + oy);
            }
        }
    }

    /// Unified Map-Hygiene & Collision Finalizer (runs at the end of ALL 3 maps!):
    ///   1. Enforces road-shoulder, bridge, shoreline & Map 2 runway buffers (ZERO trees growing out of roads!).
    ///   2. Enforces 1-tile building clearance & 4-tile watchtower sightline clearance.
    ///   3. Thins 2x2 double-walls & prunes orphan 1-tile floating wall stubs.
    ///   4. Clears random clutter around ruin landmarks, strategic pillboxes & power pylons (plus 3-tile forest
    ///      utility firebreaks around standing pylons!) and stamps `TERRAIN_RUIN` collision footprints in lockstep!
    fn finalize_map_geometry(&mut self, map_id: i32) {
        // Precompute exact spline road-shoulder exclusion buffer so 96px-wide trees/rocks/walls NEVER overhang roads!
        let splines = map_road_splines(map_id);
        let mut road_buf_dense = vec![0u8; MAP_TILES];
        let mut road_buf_light = vec![0u8; MAP_TILES];
        for sp in &splines {
            let r_dense = sp.half_w_px + if sp.is_dirt { 15.5 } else { 20.5 };
            let r_light = sp.half_w_px + if sp.is_dirt { 11.0 } else { 13.5 };
            let r_tiles = ((r_dense / 16.0).ceil() as i32) + 1;
            for w in sp.pts.windows(2) {
                let (ax, ay) = w[0];
                let (bx, by) = w[1];
                let tx0 = (((ax.min(bx) / 16.0).floor() as i32) - r_tiles).clamp(1, MAP_W as i32 - 2);
                let tx1 = (((ax.max(bx) / 16.0).ceil() as i32) + r_tiles).clamp(1, MAP_W as i32 - 2);
                let ty0 = (((ay.min(by) / 16.0).floor() as i32) - r_tiles).clamp(1, MAP_H as i32 - 2);
                let ty1 = (((ay.max(by) / 16.0).ceil() as i32) + r_tiles).clamp(1, MAP_H as i32 - 2);
                for ty in ty0..=ty1 {
                    let wy = ty as f32 * 16.0 + 8.0;
                    let row = (ty as usize) * MAP_W;
                    for tx in tx0..=tx1 {
                        let wx = tx as f32 * 16.0 + 8.0;
                        let d = dist_point_to_seg(wx, wy, ax, ay, bx, by);
                        if d < r_dense {
                            road_buf_dense[row + (tx as usize)] = 1;
                            if d < r_light {
                                road_buf_light[row + (tx as usize)] = 1;
                            }
                        }
                    }
                }
            }
        }

        // Pass A: Road-shoulder, shoreline, runway & building 1-tile clearance ring!
        let mut to_clear: Vec<(usize, u8)> = Vec::new();
        for ty in 2..(MAP_H - 2) {
            let row = ty * MAP_W;
            for tx in 2..(MAP_W - 2) {
                let idx = row + tx;
                let tt = self.s.tile_type[idx];
                if !matches!(tt, TERRAIN_WALL | TERRAIN_LIGHT_COVER | TERRAIN_DENSE_COVER | TERRAIN_RUIN) {
                    continue;
                }
                if self.road_mask[idx] != 0 {
                    to_clear.push((idx, TERRAIN_ROAD));
                    continue;
                }
                let mut near_bldg = false;
                let mut near_road_or_water = false;
                let mut near_water_8 = false;
                let mut adj_plaza = false;
                let mut adj_ind = false;
                for dy in -1isize..=1 {
                    let nr = ((ty as isize + dy) as usize) * MAP_W;
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 { continue; }
                        let nt = self.s.tile_type[nr + ((tx as isize + dx) as usize)];
                        if nt == TERRAIN_BUILDING { near_bldg = true; }
                        if matches!(nt, TERRAIN_WATER | TERRAIN_FORD) { near_water_8 = true; }
                        if (dx == 0 || dy == 0) && matches!(nt, TERRAIN_ROAD | TERRAIN_FORD | TERRAIN_WATER) {
                            near_road_or_water = true;
                        }
                        if nt == TERRAIN_PLAZA { adj_plaza = true; }
                        if nt == TERRAIN_INDUSTRIAL { adj_ind = true; }
                    }
                }
                let on_road_shoulder = match tt {
                    TERRAIN_DENSE_COVER | TERRAIN_WALL => road_buf_dense[idx] != 0,
                    TERRAIN_LIGHT_COVER => road_buf_light[idx] != 0,
                    _ => false,
                };
                let near_runway = if (map_id as usize) % NUM_MAPS == 2 && tt != TERRAIN_RUIN {
                    let (ax, ay, bx, by, rhw) = MAP2_RUNWAY_MAIN;
                    let (cx0, cy0, cx1, cy1, chw) = MAP2_RUNWAY_CROSS;
                    dist_point_to_seg(tx as f32, ty as f32, ax, ay, bx, by) < rhw + 1.8
                        || dist_point_to_seg(tx as f32, ty as f32, cx0, cy0, cx1, cy1) < chw + 1.8
                } else {
                    false
                };
                if near_bldg
                    || on_road_shoulder
                    || near_runway
                    || (tt == TERRAIN_DENSE_COVER && near_water_8)
                    || (tt == TERRAIN_WALL && near_road_or_water)
                {
                    let repl = if adj_ind {
                        TERRAIN_INDUSTRIAL
                    } else if adj_plaza {
                        TERRAIN_PLAZA
                    } else if find_farm_divider_prop(map_id, tx as i32, ty as i32).is_some() {
                        TERRAIN_HYDRO_FARM
                    } else {
                        TERRAIN_OPEN
                    };
                    to_clear.push((idx, repl));
                }
            }
        }
        for (idx, repl) in to_clear {
            self.s.tile_type[idx] = repl;
        }

        // Pass A2: Enforce a crisp 4-tile clear sightline & doorway ring around every 3F Watchtower (`BVAR_RELAY`)!
        let nb = self.s.bldg_count as usize;
        for b in 0..nb {
            if self.s.b_active[b] == 0 || self.s.b_variant[b] != BVAR_RELAY || self.s.b_stories[b] < 3 {
                continue;
            }
            let cx = self.s.b_x[b] as i32 + self.s.b_w[b] as i32 / 2;
            let cy = self.s.b_y[b] as i32 + self.s.b_h[b] as i32 / 2;
            for dy in -5..=5i32 {
                let ny = cy + dy;
                if ny < 2 || ny >= MAP_H as i32 - 2 { continue; }
                let row = (ny as usize) * MAP_W;
                for dx in -5..=5i32 {
                    if dx * dx + dy * dy > 25 { continue; }
                    let nx = cx + dx;
                    if nx < 2 || nx >= MAP_W as i32 - 2 { continue; }
                    let idx = row + (nx as usize);
                    if matches!(self.s.tile_type[idx], TERRAIN_DENSE_COVER | TERRAIN_LIGHT_COVER | TERRAIN_WALL) {
                        self.s.tile_type[idx] = TERRAIN_OPEN;
                    }
                }
            }
        }

        // Pass B: Anti-Double-Wall Thinning + Prune Orphan 1-Tile Floating Wall Stubs!
        for ty in 2..(MAP_H - 2) {
            let row = ty * MAP_W;
            let row_d = (ty + 1) * MAP_W;
            for tx in 2..(MAP_W - 2) {
                let i00 = row + tx;
                let i10 = row + tx + 1;
                let i01 = row_d + tx;
                let i11 = row_d + tx + 1;
                if self.s.tile_type[i00] == TERRAIN_WALL
                    && self.s.tile_type[i10] == TERRAIN_WALL
                    && self.s.tile_type[i01] == TERRAIN_WALL
                    && self.s.tile_type[i11] == TERRAIN_WALL
                {
                    self.s.tile_type[i11] = TERRAIN_OPEN;
                }
                if self.s.tile_type[i00] == TERRAIN_LIGHT_COVER
                    && self.s.tile_type[i10] == TERRAIN_LIGHT_COVER
                    && self.s.tile_type[i01] == TERRAIN_LIGHT_COVER
                    && self.s.tile_type[i11] == TERRAIN_LIGHT_COVER
                {
                    let theme = map_district_theme(map_id, tx, ty);
                    if matches!(theme, DistrictTheme::MilitaryBase | DistrictTheme::OldBattlefield | DistrictTheme::UrbanRuins) {
                        self.s.tile_type[i11] = TERRAIN_OPEN;
                    }
                }
            }
        }
        // Prevent sandbags/low-walls from gluing sideways directly onto high external walls!
        for ty in 2..(MAP_H - 2) {
            let row = ty * MAP_W;
            for tx in 2..(MAP_W - 2) {
                let idx = row + tx;
                if self.s.tile_type[idx] == TERRAIN_LIGHT_COVER && !is_in_farmstead(map_id, tx as i32, ty as i32) {
                    let theme = map_district_theme(map_id, tx, ty);
                    if matches!(theme, DistrictTheme::MilitaryBase | DistrictTheme::OldBattlefield | DistrictTheme::UrbanRuins) {
                        let touches_wall = self.s.tile_type[idx - 1] == TERRAIN_WALL
                            || self.s.tile_type[idx + 1] == TERRAIN_WALL
                            || self.s.tile_type[idx - MAP_W] == TERRAIN_WALL
                            || self.s.tile_type[idx + MAP_W] == TERRAIN_WALL;
                        if touches_wall {
                            self.s.tile_type[idx] = TERRAIN_OPEN;
                        }
                    }
                }
            }
        }
        // Prune orphan 1-tile floating `TERRAIN_WALL` stubs (left over when a road/gate clipped a corner!)
        for ty in 2..(MAP_H - 2) {
            let row = ty * MAP_W;
            for tx in 2..(MAP_W - 2) {
                let idx = row + tx;
                if self.s.tile_type[idx] == TERRAIN_WALL {
                    let mut n8 = 0u8;
                    for dy in -1isize..=1 {
                        let nr = ((ty as isize + dy) as usize) * MAP_W;
                        for dx in -1isize..=1 {
                            if dx == 0 && dy == 0 { continue; }
                            if self.s.tile_type[nr + ((tx as isize + dx) as usize)] == TERRAIN_WALL {
                                n8 += 1;
                            }
                        }
                    }
                    if n8 == 0 {
                        self.s.tile_type[idx] = TERRAIN_OPEN;
                    }
                }
            }
        }

        // Helper: clear conflicting random cover/walls in radius `r` before stamping a clean landmark/pillbox/pylon!
        let clear_cover_around = |s: &mut SimState, cx: i32, cy: i32, r: i32, keep_walls: bool| {
            for dy in -r..=r {
                let ny = cy + dy;
                if ny < 2 || ny >= MAP_H as i32 - 2 { continue; }
                let row = (ny as usize) * MAP_W;
                for dx in -r..=r {
                    let nx = cx + dx;
                    if nx < 2 || nx >= MAP_W as i32 - 2 { continue; }
                    let idx = row + (nx as usize);
                    let tt = s.tile_type[idx];
                    let clear_it = if keep_walls {
                        matches!(tt, TERRAIN_LIGHT_COVER | TERRAIN_DENSE_COVER)
                    } else {
                        matches!(tt, TERRAIN_WALL | TERRAIN_LIGHT_COVER | TERRAIN_DENSE_COVER)
                    };
                    if clear_it {
                        // Preserve concrete yard pavement when clearing props inside industrial/utility compounds!
                        let adj_ind = s.tile_type[idx - 1] == TERRAIN_INDUSTRIAL
                            || s.tile_type[idx + 1] == TERRAIN_INDUSTRIAL
                            || s.tile_type[idx - MAP_W] == TERRAIN_INDUSTRIAL
                            || s.tile_type[idx + MAP_W] == TERRAIN_INDUSTRIAL;
                        s.tile_type[idx] = if adj_ind { TERRAIN_INDUSTRIAL } else { TERRAIN_OPEN };
                    }
                }
            }
        };

        // Pass C1: Multi-tile Ruin & Civic/Utility Landmarks (identical `landmark_pos_clear` guard as `framebuffer.rs`!)
        for lm in map_ruin_landmarks(map_id) {
            let is_util = matches!(lm.cover_idx, 109..=118);
            let big_ruin = matches!(lm.cover_idx, 13 | 14 | 22 | 23 | 24 | 25 | 26 | 27..=33);
            let pad = if big_ruin { 2 } else { 1 };
            if !landmark_pos_clear(self.s, lm.tx, lm.ty, pad) {
                continue;
            }
            clear_cover_around(self.s, lm.tx, lm.ty, pad, is_util);
            let offs: &[(i32, i32)] = if matches!(lm.cover_idx, 109..=115) {
                // Solid 5-tile cross vehicle-blocking footprint under giant circular clarifiers, transformers & fuel tanks!
                &[(0, 0), (-1, 0), (0, -1), (1, 0), (0, 1)]
            } else if matches!(lm.cover_idx, 116 | 117) {
                // Elongated 3-tile E-W railcar footprint aligned along the freight railway tracks!
                &[(-1, 0), (0, 0), (1, 0)]
            } else if big_ruin {
                &[(0, 0), (-1, 0), (0, -1), (1, 0)]
            } else {
                &[(0, 0)]
            };
            for &(dx, dy) in offs {
                let idx = ((lm.ty + dy) as usize) * MAP_W + ((lm.tx + dx) as usize);
                if !matches!(self.s.tile_type[idx], TERRAIN_BUILDING | TERRAIN_WATER | TERRAIN_ROAD | TERRAIN_FORD | TERRAIN_WALL) {
                    self.s.tile_type[idx] = TERRAIN_RUIN;
                }
            }
        }

        // Pass C2: Hand-Placed Strategic Choke-Point Pillboxes (`TERRAIN_RUIN`, clear 2-tile sightline apron!)
        for pb in map_strategic_pillboxes(map_id) {
            if !landmark_pos_clear(self.s, pb.tx, pb.ty, 2) {
                continue;
            }
            clear_cover_around(self.s, pb.tx, pb.ty, 2, false);
            let idx = (pb.ty as usize) * MAP_W + (pb.tx as usize);
            self.s.tile_type[idx] = TERRAIN_RUIN;
        }

        // Pass C3: Power-Grid Standing Pylons + 3-tile forest utility firebreak around standing pylons!
        for line in map_pylon_corridors(map_id) {
            for node in *line {
                if let Some((ptx, pty)) = resolve_pylon_tile(self.s, node.tx, node.ty) {
                    let clr_r = if map_district_theme(map_id, ptx as usize, pty as usize) == DistrictTheme::Deadwood {
                        3
                    } else {
                        2
                    };
                    clear_cover_around(self.s, ptx, pty, clr_r, false);
                    if !node.fallen {
                        let idx = (pty as usize) * MAP_W + (ptx as usize);
                        self.s.tile_type[idx] = TERRAIN_RUIN;
                    }
                }
            }
        }
    }

    /// 5. SELF-CONTAINED ROCKY CRAGS GORGE (Tight Natural Clusters of 2–5 Cohesive Stones!):
    ///    - Places 4–5 authentic geological rock outcrops (each a tight organic cluster of 2–5
    ///      matching-stone formations separated by 1–2 tile fractured scree/rubble gaps!) framing
    ///      a wide navigable canyon pass, instead of a uniform polka-dot scatter of mismatched rocks!
    fn planned_rocky_crags(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, pass_horiz: bool, salt: u32) {
        let ph = (salt as f32) * 0.91;
        // 5 natural outcrop anchor positions framing both flanks of the winding canyon pass!
        let anchors: [(f32, f32); 5] = if pass_horiz {
            [(-0.56, -0.52), (0.04, -0.58), (0.58, -0.44), (-0.42, 0.54), (0.36, 0.52)]
        } else {
            [(-0.54, -0.52), (-0.56, 0.14), (-0.42, 0.58), (0.54, -0.38), (0.50, 0.44)]
        };
        // Tight organic 2–5 rock cluster templates (offsets separated by >= 2.2 tiles so every rock
        // renders cleanly as `is_anchor` while sitting close enough to fuse into ONE scree outcrop!)
        const CLUSTERS: [&[(i32, i32)]; 4] = [
            &[(0, 0), (3, 0), (1, 3)],                           // 3-stone triad outcrop
            &[(0, 0), (3, -1), (2, 2), (-2, 2)],                 // 4-stone ridge cluster
            &[(0, 0), (3, 1), (-1, 3), (3, -2), (-2, -1)],       // 5-stone major crag mass
            &[(0, 0), (3, 1)],                                   // 2-stone twin boulder pair
        ];

        for (ai, &(fx, fy)) in anchors.iter().enumerate() {
            let h = det_hash(cx + ai as i32 * 29, cy + ai as i32 * 41, salt);
            let ox = (cx as f32 + fx * (rx as f32) + ((h % 5) as f32 - 2.0)).round() as i32;
            let oy = (cy as f32 + fy * (ry as f32) + (((h >> 4) % 5) as f32 - 2.0)).round() as i32;
            if ox < 7 || ox >= MAP_W as i32 - 7 || oy < 7 || oy >= MAP_H as i32 - 7 {
                continue;
            }
            let tmpl = CLUSTERS[((h >> 8) as usize + ai) % CLUSTERS.len()];
            for (ri, &(dx, dy)) in tmpl.iter().enumerate() {
                let jx = ox + dx;
                let jy = oy + dy;
                // Keep winding 4.5-tile canyon pass cleanly open!
                let dist_pass = if pass_horiz {
                    let py = cy as f32 + ((jx as f32) * 0.12 + ph).sin() * 3.5;
                    ((jy as f32) - py).abs()
                } else {
                    let px = cx as f32 + ((jy as f32) * 0.12 + ph).sin() * 3.5;
                    ((jx as f32) - px).abs()
                };
                if dist_pass <= 3.0 {
                    continue;
                }
                if self.can_stamp_cover(jx, jy) {
                    self.set(jx, jy, TERRAIN_DENSE_COVER, 0);
                }
                // Tuck a single low rubble curb cover on the pass-facing rim of the lead boulder!
                if ri == 0 && dist_pass <= 7.5 {
                    let rim_x = if pass_horiz { jx } else { jx + if jx < cx { 2 } else { -2 } };
                    let rim_y = if pass_horiz { jy + if jy < cy { 2 } else { -2 } } else { jy };
                    if self.can_stamp_cover(rim_x, rim_y) {
                        self.set(rim_x, rim_y, TERRAIN_LIGHT_COVER, 0);
                    }
                }
            }
        }
    }

    /// 5b. DESOLATE REAL-WORLD COUNTRYSIDE FARMSTEAD (Derelict Stone Farmhouse + Weathered
    ///     Corrugated Barn/Silo Shed + Rusted Corrugated Iron Paddock Fence + Open Dirt Driveway
    ///     with Rusted 5-Bar Iron Gateposts!).
    fn planned_farmstead(&mut self, fs: FarmsteadSpec) {
        let cx = fs.cx;
        let cy = fs.cy;
        let hw = 6i32;
        let hh = 5i32;
        let x0 = (cx - hw).clamp(4, MAP_W as i32 - 5);
        let x1 = (cx + hw).clamp(4, MAP_W as i32 - 5);
        let y0 = (cy - hh).clamp(4, MAP_H as i32 - 5);
        let y1 = (cy + hh).clamp(4, MAP_H as i32 - 5);

        // 1. Clear compacted muddy/gravel farmyard courtyard (no furrows/hedges slicing the yard!)
        for y in y0..=y1 {
            for x in x0..=x1 {
                let idx = (y as usize) * MAP_W + (x as usize);
                if matches!(self.s.tile_type[idx], TERRAIN_HYDRO_FARM | TERRAIN_LIGHT_COVER | TERRAIN_DENSE_COVER)
                    && self.road_mask[idx] == 0
                {
                    self.s.tile_type[idx] = TERRAIN_OPEN;
                }
            }
        }

        // 2. Place Garrisonable Derelict Farmhouse (`BVAR_FARMHOUSE` 2F) + Corrugated Barn/Silo (`BVAR_BARN` 1F)
        //    strictly inset >= 2 tiles from the perimeter corrugated iron fence AND clear of the driveway!
        match fs.open_dir {
            1 => {
                // South driveway: buildings sit cleanly in NW & NE back of yard!
                self.try_building_paved(cx - 4, cy - 3, 3, 2, 2, BVAR_FARMHOUSE, 290, TERRAIN_OPEN);
                self.try_building_paved(cx + 1, cy - 3, 3, 2, 1, BVAR_BARN, 310, TERRAIN_OPEN);
            }
            0 => {
                // North driveway: buildings sit cleanly in SW & SE back of yard!
                self.try_building_paved(cx - 4, cy + 1, 3, 2, 2, BVAR_FARMHOUSE, 290, TERRAIN_OPEN);
                self.try_building_paved(cx + 1, cy + 1, 3, 2, 1, BVAR_BARN, 310, TERRAIN_OPEN);
            }
            3 => {
                // East driveway: buildings sit cleanly along West back of yard!
                self.try_building_paved(cx - 4, cy - 3, 3, 2, 2, BVAR_FARMHOUSE, 290, TERRAIN_OPEN);
                self.try_building_paved(cx - 4, cy + 1, 4, 2, 1, BVAR_BARN, 320, TERRAIN_OPEN);
            }
            _ => {
                // West driveway: buildings sit cleanly along East back of yard!
                self.try_building_paved(cx + 1, cy - 3, 3, 2, 2, BVAR_FARMHOUSE, 290, TERRAIN_OPEN);
                self.try_building_paved(cx,     cy + 1, 4, 2, 1, BVAR_BARN, 320, TERRAIN_OPEN);
            }
        }

        // 3. Rusted Corrugated Iron Paddock Fence (`TERRAIN_WALL` -> `COVER 102..107` inside farmsteads!)
        //    with a wide 5-tile open dirt driveway facing `open_dir` + occasional breached back gap!
        let stamp_fence = |this: &mut Self, x: i32, y: i32| {
            if this.can_stamp_cover(x, y) {
                this.set(x, y, TERRAIN_WALL, 0);
            }
        };
        for x in x0..=x1 {
            let in_n_gate = fs.open_dir == 0 && (x - cx).abs() <= 2;
            let in_s_gate = fs.open_dir == 1 && (x - cx).abs() <= 2;
            if !in_n_gate && !(fs.open_dir != 0 && (x - cx).abs() <= 1 && (fs.salt & 1) == 0) {
                stamp_fence(self, x, y0);
            }
            if !in_s_gate && !(fs.open_dir != 1 && (x - cx).abs() <= 1 && (fs.salt & 1) == 1) {
                stamp_fence(self, x, y1);
            }
        }
        for y in (y0 + 1)..y1 {
            let in_w_gate = fs.open_dir == 2 && (y - cy).abs() <= 2;
            let in_e_gate = fs.open_dir == 3 && (y - cy).abs() <= 2;
            if !in_w_gate {
                stamp_fence(self, x0, y);
            }
            if !in_e_gate {
                stamp_fence(self, x1, y);
            }
        }
        // 4. Rusted 5-bar iron farm gatepost (`TERRAIN_LIGHT_COVER` -> `COVER 108`) flanking the open driveway!
        let (gx, gy) = match fs.open_dir {
            0 => (cx - 2, y0),
            1 => (cx - 2, y1),
            2 => (x0, cy - 2),
            _ => (x1, cy - 2),
        };
        if self.can_stamp_cover(gx, gy) {
            self.set(gx, gy, TERRAIN_LIGHT_COVER, 0);
        }
    }

    /// 6. SELF-CONTAINED OLD BATTLEFIELD TRENCH LINE & CRATERED NO-MAN'S-LAND:
    ///    - Two opposing curved battlement/pillbox/foxhole lines facing each other across a stark
    ///      12-tile open kill-zone, anchored at the ends by compact ruined strongpoints!
    fn planned_old_battlefield(&mut self, cx: i32, cy: i32, half_len: i32, axis_horiz: bool, salt: u32) {
        // Opposing battered 1-tile-thick continuous sandbag trenches (mixing grid-aligned & 45° diagonal angles!)
        // with wide 4-tile armored crossing breaches across a stark open No-Man's-Land kill-zone!
        let sep = 6i32;
        let use_diag = (salt & 1) == 1;
        for &side in &[-1i32, 1i32] {
            if use_diag {
                // 45° angled screen-horizontal (`—`) or screen-vertical (`|`) trench lines following natural contours!
                let span = (half_len - 2).max(6);
                for s in -span..=span {
                    // Wide 4-tile armored crossing breaches!
                    let g = (s + span) % 13;
                    if (4..=7).contains(&g) { continue; }
                    let (x, y) = if axis_horiz {
                        (cx + s, cy + side * sep - s)
                    } else {
                        (cx + side * sep + s, cy + s)
                    };
                    if self.can_stamp_cover(x, y) {
                        self.set(x, y, TERRAIN_LIGHT_COVER, 0);
                    }
                }
            } else {
                for s in -half_len..=half_len {
                    // Wide 4-tile armored crossing breaches!
                    let g = (s + half_len) % 13;
                    if (4..=7).contains(&g) { continue; }
                    let off = side * sep;
                    let (x, y) = if axis_horiz { (cx + s, cy + off) } else { (cx + off, cy + s) };
                    if self.can_stamp_cover(x, y) {
                        self.set(x, y, TERRAIN_LIGHT_COVER, 0);
                    }
                }
                // Single asymmetric rear return wing on one flank only (less symmetrical!)
                let end_s = side * half_len;
                for r in 1..=3 {
                    let off = side * (sep + r);
                    let (x, y) = if axis_horiz { (cx + end_s, cy + off) } else { (cx + off, cy + end_s) };
                    if self.can_stamp_cover(x, y) {
                        self.set(x, y, TERRAIN_LIGHT_COVER, 0);
                    }
                }
            }
            // Compact end-cap anchor bastion behind one flank
            let (ax, ay) = if axis_horiz { (cx + side * (half_len - 2), cy + side * (sep + 3)) } else { (cx + side * (sep + 3), cy + side * (half_len - 2)) };
            if self.can_stamp_cover(ax, ay) {
                self.set(ax, ay, TERRAIN_DENSE_COVER, 0);
            }
        }
        // Two isolated crater / foxhole cover pockets out in No-Man's-Land for desperate infantry bounds!
        for &(ox, oy) in &[(-3, -1), (3, 1)] {
            if self.can_stamp_cover(cx + ox, cy + oy) {
                self.set(cx + ox, cy + oy, TERRAIN_LIGHT_COVER, 0);
            }
        }
    }

    /// Riparian alder/willow tree-line hugging ONE curved bank of a N->S river (skipping bridges/fords!).
    #[allow(dead_code)]
    fn riverbank_treeline<F: Fn(i32) -> (i32, i32)>(&mut self, y0: i32, y1: i32, river_fn: F, side: i32, salt: u32) {
        for y in y0.max(3)..y1.min(MAP_H as i32 - 3) {
            let h = det_hash(y, side, salt);
            if (y % 15) < 3 { continue; } // Natural clearings & sightline windows along the bank
            let (cx, hw) = river_fn(y);
            let width = 1 + ((h & 1) as i32);
            for w in 1..=width {
                let x = cx + side * (hw + w);
                if x < 3 || x >= MAP_W as i32 - 3 { continue; }
                let idx = (y as usize) * MAP_W + (x as usize);
                if matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                    && self.road_mask[idx] == 0
                    && !self.overlaps_urban_feature(self.s.map_id, x, y, 1, 1)
                {
                    self.s.tile_type[idx] = if ((h >> 3) % 100) < 38 { TERRAIN_DENSE_COVER } else { TERRAIN_LIGHT_COVER };
                }
            }
        }
    }

    /// Riparian tree-line hugging ONE curved bank of a W->E creek/canyon river!
    #[allow(dead_code)]
    fn creekbank_treeline_ew<F: Fn(i32) -> (i32, i32)>(&mut self, x0: i32, x1: i32, creek_fn: F, side: i32, salt: u32) {
        for x in x0.max(3)..x1.min(MAP_W as i32 - 3) {
            let h = det_hash(x, side, salt);
            if (x % 15) < 3 { continue; }
            let (cy, hh) = creek_fn(x);
            let width = 1 + ((h & 1) as i32);
            for w in 1..=width {
                let y = cy + side * (hh + w);
                if y < 3 || y >= MAP_H as i32 - 3 { continue; }
                let idx = (y as usize) * MAP_W + (x as usize);
                if matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                    && self.road_mask[idx] == 0
                    && !self.overlaps_urban_feature(self.s.map_id, x, y, 1, 1)
                {
                    self.s.tile_type[idx] = if ((h >> 3) % 100) < 42 { TERRAIN_DENSE_COVER } else { TERRAIN_LIGHT_COVER };
                }
            }
        }
    }

    /// Small, sensible irregular copse or scrub thicket (tucked into field corners, forks & bends — NEVER giant circles!).
    #[allow(dead_code)]
    fn copse_cluster(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, salt: u32) {
        let rx = rx.clamp(3, 8);
        let ry = ry.clamp(3, 8);
        for y in (cy - ry)..=(cy + ry) {
            for x in (cx - rx)..=(cx + rx) {
                if x < 3 || y < 3 || x >= MAP_W as i32 - 3 || y >= MAP_H as i32 - 3 { continue; }
                let dx = x - cx;
                let dy = y - cy;
                let h = det_hash(x, y, salt);
                let norm = (dx * dx * 100) / (rx * rx).max(1) + (dy * dy * 100) / (ry * ry).max(1) + ((h % 45) as i32 - 22);
                if norm <= 86 {
                    let idx = (y as usize) * MAP_W + (x as usize);
                    if matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                        && self.road_mask[idx] == 0
                        && !self.overlaps_urban_feature(self.s.map_id, x, y, 1, 1)
                    {
                        self.s.tile_type[idx] = if norm <= 42 && (h & 3) != 0 {
                            TERRAIN_DENSE_COVER
                        } else {
                            TERRAIN_LIGHT_COVER
                        };
                    }
                }
            }
        }
    }

    /// Safely stamp a building ONLY if its footprint + 1-tile clearance ring is clear of sibling buildings/walls,
    /// AND automatically enforce Watchtower (`BVAR_RELAY` 3F) & Tall-Tower (`stories >= 3`) anti-cluster spacing
    /// so towers NEVER jam tightly together blocking each other's sightlines!
    fn try_building(&mut self, x: i32, y: i32, w: i32, h: i32, mut stories: u8, variant: u8, hp: i16) -> bool {
        if (self.s.bldg_count as usize) >= MAX_BUILDINGS { return false; }
        if x < 3 || y < 3 || x + w >= MAP_W as i32 - 3 || y + h >= MAP_H as i32 - 3 { return false; }
        let base_el = self.s.tile_elev[(y as usize) * MAP_W + (x as usize)];
        for ty in y..(y + h) {
            for tx in x..(x + w) {
                let idx = (ty as usize) * MAP_W + (tx as usize);
                if self.road_mask[idx] != 0 {
                    return false;
                }
                let t = self.s.tile_type[idx];
                if matches!(t, TERRAIN_ROAD | TERRAIN_RAMP | TERRAIN_WATER | TERRAIN_FORD | TERRAIN_WALL | TERRAIN_BUILDING) {
                    return false;
                }
                if self.s.tile_elev[idx] != base_el {
                    return false;
                }
                // On Map 2, NEVER allow any building onto the diagonal airfield runways!
                if (self.s.map_id as usize) % NUM_MAPS == 2 {
                    let (ax, ay, bx, by, rhw) = MAP2_RUNWAY_MAIN;
                    let (cx0, cy0, cx1, cy1, chw) = MAP2_RUNWAY_CROSS;
                    if dist_point_to_seg(tx as f32, ty as f32, ax, ay, bx, by) < rhw + 1.5
                        || dist_point_to_seg(tx as f32, ty as f32, cx0, cy0, cx1, cy1) < chw + 1.5
                    {
                        return false;
                    }
                }
            }
        }
        // Strict 1-tile architectural clearance ring against existing buildings & walls (ZERO clipping or touching!)
        for ty in (y - 1)..=(y + h) {
            let row = (ty as usize) * MAP_W;
            for tx in (x - 1)..=(x + w) {
                if tx >= x && tx < x + w && ty >= y && ty < y + h {
                    continue;
                }
                let nt = self.s.tile_type[row + (tx as usize)];
                if matches!(nt, TERRAIN_BUILDING | TERRAIN_WALL) {
                    return false;
                }
            }
        }
        // Anti-Cluster Watchtower & Tall-Tower Spacing Cap:
        //   - Radar Watchtowers (`BVAR_RELAY` 3F): NEVER pack 2 within 22 tiles!
        //   - Any Tall 3F Tower (`stories >= 3`): NEVER place 2 within 10 tiles, and cap <= 2 within 20 tiles!
        if stories >= 3 {
            let cx = x + w / 2;
            let cy = y + h / 2;
            let mut relays_near = 0usize;
            let mut tall_very_close = 0usize;
            let mut tall_district = 0usize;
            for bi in 0..(self.s.bldg_count as usize) {
                if self.s.b_active[bi] == 0 || self.s.b_stories[bi] < 3 {
                    continue;
                }
                let bx = (self.s.b_x[bi] as i32) + (self.s.b_w[bi] as i32) / 2;
                let by = (self.s.b_y[bi] as i32) + (self.s.b_h[bi] as i32) / 2;
                let d2 = (cx - bx) * (cx - bx) + (cy - by) * (cy - by);
                if variant == BVAR_RELAY && self.s.b_variant[bi] == BVAR_RELAY && d2 <= 22 * 22 {
                    relays_near += 1;
                }
                if d2 <= 10 * 10 {
                    tall_very_close += 1;
                }
                if d2 <= 20 * 20 {
                    tall_district += 1;
                }
            }
            if (variant == BVAR_RELAY && relays_near >= 1) || tall_very_close >= 1 || tall_district >= 2 {
                stories = 2;
            }
        }
        self.s.register_building(x, y, w, h, stories, variant, hp);
        true
    }

    /// Crisp rectilinear architectural lot / sidewalk / courtyard paver (NEVER circular blobs!).
    /// Only paves level `TERRAIN_OPEN` / `TERRAIN_HYDRO_FARM` tiles at `base_elev`, respecting
    /// rivers, highways, ramps, cliffs & existing buildings so urban concrete hugs exact city geometry!
    fn pave_lot(&mut self, x0: i32, y0: i32, w: i32, h: i32, kind: u8, base_elev: u8) {
        for y in y0..(y0 + h) {
            if y < 2 || y >= MAP_H as i32 - 2 { continue; }
            let row = (y as usize) * MAP_W;
            for x in x0..(x0 + w) {
                if x < 2 || x >= MAP_W as i32 - 2 { continue; }
                let idx = row + (x as usize);
                if self.s.tile_elev[idx] != base_elev { continue; }
                let cur = self.s.tile_type[idx];
                if matches!(cur, TERRAIN_OPEN | TERRAIN_HYDRO_FARM) {
                    self.s.tile_type[idx] = kind;
                }
            }
        }
    }

    /// Returns true if `(x..x+w, y..y+h)` overlaps any reserved handcrafted urban fighting area
    /// (Main Square, Car Park, Junk Yard, or Pocket Park) so buildings frame them instead of clogging them!
    fn overlaps_urban_feature(&self, map_id: i32, x: i32, y: i32, w: i32, h: i32) -> bool {
        for f in map_urban_features(map_id) {
            if x < f.x0 + f.w && x + w > f.x0 && y < f.y0 + f.h && y + h > f.y0 {
                return true;
            }
        }
        false
    }

    /// Stamp handcrafted Main Squares, Car Parks, Junk Yards & Pocket Parks with authentic tactical cover
    /// lanes, sightlines & perimeter framing!
    fn stamp_urban_features(&mut self, map_id: i32) {
        let feats = map_urban_features(map_id);
        for f in feats {
            let cx = (f.x0 + f.w / 2).clamp(2, MAP_W as i32 - 3);
            let cy = (f.y0 + f.h / 2).clamp(2, MAP_H as i32 - 3);
            let base_el = self.s.tile_elev[(cy as usize) * MAP_W + (cx as usize)];
            match f.kind {
                FeatureKind::MainSquare => {
                    // Open brutalist civic plaza (exposed kill-zone across the center, framed by key towers!)
                    self.pave_lot(f.x0, f.y0, f.w, f.h, TERRAIN_PLAZA, base_el);
                    // Corner tactical cover islands / sandbag check-points on perimeter
                    let mx = f.x0 + f.w / 2;
                    let my = f.y0 + f.h / 2;
                    // Central ruined monument plinth gives 1-tile micro-cover at the heart of the square
                    self.rect_if_open(mx - 1, my - 1, 2, 2, TERRAIN_RUIN, 0);
                    // Place 1-2 tactical blast walls or rubble corners without sealing sightlines
                    if f.w >= 10 {
                        let idx_w = ((my as usize) * MAP_W) + ((f.x0 + 1) as usize);
                        if self.s.tile_type[idx_w] == TERRAIN_PLAZA {
                            self.s.tile_type[idx_w] = TERRAIN_RUIN;
                        }
                    }
                }
                FeatureKind::CarPark => {
                    // Crisp rectilinear asphalt parking lot with structured rows of abandoned sedans & vans!
                    self.pave_lot(f.x0, f.y0, f.w, f.h, TERRAIN_TARMAC, base_el);
                    for dy in 1..(f.h - 1) {
                        for dx in 1..(f.w - 1) {
                            let is_aisle = if f.along_x {
                                dy == f.h / 2 || dy == f.h / 2 - 1
                            } else {
                                dx == f.w / 2 || dx == f.w / 2 - 1
                            };
                            if is_aisle { continue; }
                            // Structured realistic parked-bay spacing (every 3 tiles along bay rows, never random clumping!)
                            let on_bay_slot = if f.along_x {
                                (dy == 1 || dy == f.h - 2) && (dx % 3 == 1)
                            } else {
                                (dx == 1 || dx == f.w - 2) && (dy % 3 == 1)
                            };
                            let tx = f.x0 + dx;
                            let ty = f.y0 + dy;
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            if on_bay_slot
                                && self.s.tile_type[idx] == TERRAIN_TARMAC
                                && (det_hash(tx, ty, 313) % 10) < 7
                            {
                                self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
                            }
                        }
                    }
                }
                FeatureKind::JunkYard => {
                    // Gritty industrial scrap/mech-breaker yard floor & interior CQB rubble lanes
                    // (perimeter modular walls are handled cleanly by `planned_container_depot` — ZERO doubled dotted walls!)
                    self.pave_lot(f.x0, f.y0, f.w, f.h, TERRAIN_INDUSTRIAL, base_el);
                    let mid_x = f.x0 + f.w / 2;
                    let mid_y = f.y0 + f.h / 2;
                    // Interior scrap piles (`TERRAIN_RUIN` / `TERRAIN_LIGHT_COVER`) forming tight infantry CQB lanes!
                    for dy in 2..(f.h - 2) {
                        for dx in 2..(f.w - 2) {
                            if (f.x0 + dx - mid_x).abs() <= 1 || (f.y0 + dy - mid_y).abs() <= 1 {
                                continue; // clear cross haul-lane through the yard!
                            }
                            let tx = f.x0 + dx;
                            let ty = f.y0 + dy;
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            if self.s.tile_type[idx] != TERRAIN_INDUSTRIAL { continue; }
                            let h = det_hash(tx, ty, 547);
                            if (h % 9) == 0 {
                                self.s.tile_type[idx] = TERRAIN_RUIN;
                            } else if (h % 5) == 0 {
                                self.s.tile_type[idx] = TERRAIN_LIGHT_COVER;
                            }
                        }
                    }
                }
                FeatureKind::PocketPark => {
                    // Clean urban deadwood memorial courtyard: paved walkways + 2-3 spaced gnarled trees (ZERO wall clutter!)
                    for dy in 0..f.h {
                        for dx in 0..f.w {
                            let tx = f.x0 + dx;
                            let ty = f.y0 + dy;
                            if tx < 2 || ty < 2 || tx >= MAP_W as i32 - 2 || ty >= MAP_H as i32 - 2 { continue; }
                            let idx = (ty as usize) * MAP_W + (tx as usize);
                            if !matches!(self.s.tile_type[idx], TERRAIN_OPEN | TERRAIN_PLAZA | TERRAIN_HYDRO_FARM) {
                                continue;
                            }
                            let on_rim = dx == 0 || dy == 0 || dx == f.w - 1 || dy == f.h - 1;
                            let on_path = dx == f.w / 2 || dy == f.h / 2;
                            if on_rim || on_path {
                                self.s.tile_type[idx] = TERRAIN_PLAZA;
                            } else if (dx == 2 && dy == 2) || (dx == f.w - 3 && dy == f.h - 3) {
                                self.s.tile_type[idx] = TERRAIN_DENSE_COVER; // Spaced deadwood courtyard trees
                            } else if dx == f.w - 3 && dy == 2 {
                                self.s.tile_type[idx] = TERRAIN_LIGHT_COVER; // Single felled dead trunk bench
                            } else {
                                self.s.tile_type[idx] = TERRAIN_OPEN;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Stamp a building and pave a tight 1-tile rectilinear architectural sidewalk apron hugging its lot!
    fn try_building_paved(&mut self, x: i32, y: i32, w: i32, h: i32, stories: u8, variant: u8, hp: i16, pad_kind: u8) -> bool {
        if self.overlaps_urban_feature(self.s.map_id, x, y, w, h) {
            return false;
        }
        if !self.try_building(x, y, w, h, stories, variant, hp) {
            return false;
        }
        let base_el = self.s.tile_elev[(y as usize) * MAP_W + (x as usize)];
        self.pave_lot(x - 1, y - 1, w + 2, h + 2, pad_kind, base_el);
        true
    }

    /// True Urban-Planned City / Town District (ZERO circular concrete blobs!):
    ///   - Organizes quarters into a stepped, cross-axial street-and-block grid (civic core,
    ///     courtyard perimeter blocks with pocket parks, commercial avenue fronts & suburban lanes).
    ///   - Concrete (`TERRAIN_PLAZA`) strictly hugs actually-built city blocks, sidewalks,
    ///     courtyards & connecting street corridors — blending cleanly into parks, riverbanks & yards!
    fn planned_city_district(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, urban_core: bool, salt: u32) {
        let base_el = self.s.tile_elev[(cy.clamp(2, MAP_H as i32 - 3) as usize) * MAP_W + (cx.clamp(2, MAP_W as i32 - 3) as usize)];
        // Block grid cell pitch: 8x7 tiles (building block + 2-tile paved street corridor between blocks!)
        let cell_w = 9i32;
        let cell_h = 8i32;
        let cols_half = (rx / cell_w).max(1);
        let rows_half = (ry / cell_h).max(1);

        // Determine asymmetric cross-axial / stepped L-shaped city block mask (NEVER a round ellipse!)
        let mut built_cells: Vec<(i32, i32, i32, i32)> = Vec::new();
        for gy in -rows_half..=rows_half {
            for gx in -cols_half..=cols_half {
                let h = det_hash(cx + gx * 13, cy + gy * 17, salt);
                let manhattan = gx.abs() + gy.abs();
                let max_m = (cols_half + rows_half).max(2);
                // Keep dense cross-axis along main streets (`gx == 0 || gy == 0`), step off outer corners asymmetrically!
                let on_axis = gx == 0 || gy == 0;
                let include = if manhattan <= 1 {
                    true
                } else if on_axis && manhattan <= max_m {
                    (h % 100) >= 12
                } else if manhattan < max_m {
                    (h % 100) >= if urban_core { 24 } else { 36 }
                } else {
                    (h % 100) >= if urban_core { 62 } else { 76 }
                };
                if !include {
                    continue;
                }

                let bx0 = cx + gx * cell_w - cell_w / 2;
                let by0 = cy + gy * cell_h - cell_h / 2;
                if bx0 < 4 || by0 < 4 || bx0 + cell_w >= MAP_W as i32 - 4 || by0 + cell_h >= MAP_H as i32 - 4 {
                    continue;
                }

                // Skip blocks sitting mostly on water or wrong elevation plateau
                let mid_idx = ((by0 + cell_h / 2) as usize) * MAP_W + ((bx0 + cell_w / 2) as usize);
                if self.s.tile_type[mid_idx] == TERRAIN_WATER || self.s.tile_elev[mid_idx] != base_el {
                    continue;
                }

                let is_center = gx == 0 && gy == 0;
                let is_inner = manhattan <= 1;
                let block_style = (h >> 5) % 4;
                let mut placed_any = false;

                if is_center && urban_core {
                    // 1. Central Civic Plaza Square: 1 flagship 3F spire + mid-rise 2F perimeter blocks (ZERO tower jams!)
                    let slots: [(i32, i32, i32, i32, u8, u8); 4] = [
                        (bx0,     by0,     3, 2, 3, BVAR_ARCOLOGY),
                        (bx0 + 4, by0,     3, 2, 2, BVAR_COMMERCIAL),
                        (bx0,     by0 + 4, 2, 2, 2, BVAR_TENEMENT),
                        (bx0 + 5, by0 + 4, 2, 2, 2, BVAR_COMMERCIAL),
                    ];
                    for (sx, sy, sw, sh, st, var) in slots {
                        if self.try_building_paved(sx, sy, sw, sh, st, var, if st == 3 { 360 } else { 300 }, TERRAIN_PLAZA) {
                            placed_any = true;
                        }
                    }
                    if placed_any {
                        self.pave_lot(bx0, by0, 7, 6, TERRAIN_PLAZA, base_el);
                    }
                } else if is_inner || (urban_core && block_style != 3) {
                    // 2. Perimeter Courtyard Block (anti-cloned mix of dark-slate offices, civic halls & stepped tenements!)
                    let (v_main, v_side, v_alt) = match ((gx * 3 + gy * 5).rem_euclid(4) as u32 + (h >> 8)) % 4 {
                        0 => (BVAR_COMMERCIAL, BVAR_TENEMENT, BVAR_ARCOLOGY),
                        1 => (BVAR_TENEMENT, BVAR_COMMERCIAL, BVAR_COMMERCIAL),
                        2 => (BVAR_ARCOLOGY, BVAR_TENEMENT, BVAR_COMMERCIAL),
                        _ => (BVAR_COMMERCIAL, BVAR_ARCOLOGY, BVAR_TENEMENT),
                    };
                    let st_hi: u8 = 2;
                    let st_lo: u8 = if urban_core { 2 } else { 1 };
                    let layout: [(i32, i32, i32, i32, u8, u8); 4] = match block_style {
                        0 => [
                            (bx0,     by0,     3, 2, st_hi, v_main),
                            (bx0 + 4, by0,     3, 2, st_lo, v_side),
                            (bx0,     by0 + 3, 2, 3, st_lo, v_alt),
                            (bx0 + 4, by0 + 4, 3, 2, st_lo, v_main),
                        ],
                        1 => [
                            (bx0,     by0,     2, 3, st_hi, v_main),
                            (bx0 + 3, by0,     3, 2, st_lo, v_side),
                            (bx0 + 4, by0 + 3, 3, 2, st_hi, v_alt),
                            (bx0,     by0 + 4, 3, 2, st_lo, BVAR_TENEMENT),
                        ],
                        _ => [
                            (bx0,     by0,     3, 2, st_hi, v_main),
                            (bx0 + 4, by0 + 1, 2, 2, st_lo, v_side),
                            (bx0,     by0 + 3, 3, 2, st_lo, v_alt),
                            (bx0 + 4, by0 + 4, 2, 2, st_lo, BVAR_UTILITY),
                        ],
                    };
                    let mut cnt = 0;
                    for (sx, sy, sw, sh, st, var) in layout {
                        let hp = match st { 1 => 270, 2 => 300, _ => 355 };
                        if self.try_building_paved(sx, sy, sw, sh, st, var, hp, TERRAIN_PLAZA) {
                            cnt += 1;
                            placed_any = true;
                        }
                    }
                    if cnt >= 3 {
                        // Compact courtyard pavement ONLY when a dense 3+ building block formed (zero cramped props inside!)
                        self.pave_lot(bx0, by0, 7, 6, TERRAIN_PLAZA, base_el);
                    }
                } else {
                    // 3. Outer Suburban / Town Street Block: houses on natural grass yards & garden bushes (ZERO blank concrete slabs!)
                    let house_slots: [(i32, i32, i32, i32, u8, u8); 3] = if gx.abs() >= gy.abs() {
                        [
                            (bx0,     by0 + 1, 2, 2, 2, BVAR_TENEMENT),
                            (bx0 + 4, by0,     2, 2, 1, BVAR_TENEMENT),
                            (bx0 + 3, by0 + 4, 3, 2, 1, if (h & 2) == 0 { BVAR_HYDROPONIC } else { BVAR_COMMERCIAL }),
                        ]
                    } else {
                        [
                            (bx0,     by0,     3, 2, 2, BVAR_TENEMENT),
                            (bx0 + 4, by0 + 1, 2, 2, 1, BVAR_COMMERCIAL),
                            (bx0 + 1, by0 + 4, 2, 2, 1, BVAR_TENEMENT),
                        ]
                    };
                    for (idx_h, &(sx, sy, sw, sh, st, var)) in house_slots.iter().enumerate() {
                        if idx_h == 2 && (h % 3) == 0 { continue; }
                        let hp = if st == 2 { 285 } else { 260 };
                        // Suburban houses sit naturally on grassy gardens without giant concrete pads!
                        if self.try_building(sx, sy, sw, sh, st, var, hp) {
                            placed_any = true;
                        }
                    }
                    if placed_any && (h & 3) == 0 {
                        self.rect_if_open(bx0 + 5, by0 + 4, 2, 2, TERRAIN_LIGHT_COVER, 0);
                    }
                }

                if placed_any {
                    built_cells.push((gx, gy, bx0, by0));
                }
            }
        }
        let _ = built_cells;
    }

    /// Authentic WARNO roadside cover strip: staggered scrub thickets, hedgerow bushes, and optional
    /// sunken drainage ditch (`elev 0` defilade!) tucked asymmetrically along ONE shoulder of a highway!
    /// Infantry can bound safely down the roadside ditch/thickets while armor must screen every treeline!
    #[allow(dead_code)]
    fn roadside_thicket_and_ditch(
        &mut self,
        sp: &RoadSpline,
        start_frac: f32,
        end_frac: f32,
        side: f32,
        with_ditch: bool,
        salt: u32,
    ) {
        if sp.pts.len() < 4 { return; }
        let i0 = ((sp.pts.len() as f32) * start_frac) as usize;
        let i1 = ((sp.pts.len() as f32) * end_frac).min((sp.pts.len() - 2) as f32) as usize;
        for idx in i0..i1 {
            let (x0, y0) = sp.pts[idx];
            let (x1, y1) = sp.pts[idx + 1];
            let dx = x1 - x0;
            let dy = y1 - y0;
            let len = dx.hypot(dy);
            if len < 0.5 { continue; }
            let nx = -dy / len;
            let ny = dx / len;
            let h = det_hash(x0 as i32, y0 as i32, salt);
            // Leave intentional tactical sightline & crossing gaps (~28% open) so it's never a solid wall!
            if ((idx as u32 + (h & 3)) % 11) < 3 { continue; }

            // 1. Sunken roadside drainage ditch / defilade verge immediately off the road shoulder
            let ditch_off = sp.half_w_px + 13.0;
            let dtx = ((x0 + nx * side * ditch_off) / 16.0).round() as i32;
            let dty = ((y0 + ny * side * ditch_off) / 16.0).round() as i32;
            if dtx >= 3 && dtx < MAP_W as i32 - 3 && dty >= 3 && dty < MAP_H as i32 - 3 {
                let di = (dty as usize) * MAP_W + (dtx as usize);
                if matches!(self.s.tile_type[di], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                    && self.road_mask[di] == 0
                    && self.s.tile_elev[di] == 1
                    && !self.overlaps_urban_feature(self.s.map_id, dtx, dty, 1, 1)
                {
                    self.s.tile_type[di] = TERRAIN_LIGHT_COVER;
                    if with_ditch && ((h >> 4) % 3) != 0 {
                        self.s.tile_elev[di] = 0; // Sunken roadside drainage ditch (breaks flat tank LOS!)
                    }
                }
            }

            // 2. Staggered roadside thicket / hedgerow bushes 1-2 tiles behind the ditch
            let bush_off = sp.half_w_px + 25.0 + ((h & 7) as f32);
            let btx = ((x0 + nx * side * bush_off) / 16.0).round() as i32;
            let bty = ((y0 + ny * side * bush_off) / 16.0).round() as i32;
            if btx >= 3 && btx < MAP_W as i32 - 3 && bty >= 3 && bty < MAP_H as i32 - 3 {
                let bi = (bty as usize) * MAP_W + (btx as usize);
                if matches!(self.s.tile_type[bi], TERRAIN_OPEN | TERRAIN_HYDRO_FARM)
                    && self.road_mask[bi] == 0
                    && !self.overlaps_urban_feature(self.s.map_id, btx, bty, 1, 1)
                {
                    self.s.tile_type[bi] = if ((h >> 6) % 5) == 0 {
                        TERRAIN_DENSE_COVER // Dense roadside ambush thicket!
                    } else {
                        TERRAIN_LIGHT_COVER // Roadside hedgerow brush!
                    };
                }
            }
        }
    }

    /// Scatter authentic European WARNO roadside village houses & shops hugging a curving spline road!
    #[allow(dead_code)]
    fn ribbon_hamlet_along_spline(&mut self, sp: &RoadSpline, start_frac: f32, end_frac: f32, step_pts: usize, salt: u32) {
        if sp.pts.len() < 4 { return; }
        let i0 = ((sp.pts.len() as f32) * start_frac) as usize;
        let i1 = ((sp.pts.len() as f32) * end_frac).min((sp.pts.len() - 2) as f32) as usize;
        let mut idx = i0;
        let mut k = 0u32;
        while idx < i1 {
            let (x0, y0) = sp.pts[idx];
            let (x1, y1) = sp.pts[(idx + 2).min(sp.pts.len() - 1)];
            let dx = x1 - x0;
            let dy = y1 - y0;
            let len = dx.hypot(dy).max(1.0);
            let nx = -dy / len;
            let ny = dx / len;
            let side = if (det_hash(idx as i32, k as i32, salt) & 1) == 0 { 1.0 } else { -1.0 };
            let off = sp.half_w_px + 26.0;
            let bx = ((x0 + nx * side * off) / 16.0).round() as i32 - 1;
            let by = ((y0 + ny * side * off) / 16.0).round() as i32 - 1;
            let h = det_hash(bx, by, salt + k);
            let (bw, bh, st, var) = match h % 5 {
                0 => (3, 2, 1, BVAR_HYDROPONIC),
                1 => (2, 2, 2, BVAR_COMMERCIAL),
                2 => (2, 2, 1, BVAR_TENEMENT),
                3 => (2, 2, 2, BVAR_TENEMENT),
                _ => (2, 2, 1, BVAR_SILO),
            };
            // Crisp rectilinear 1-tile sidewalk/driveway apron hugging ONLY the house footprint!
            self.try_building_paved(bx, by, bw, bh, st, var, 270, TERRAIN_PLAZA);
            idx += step_pts.max(4);
            k += 1;
        }
    }

    /// Planned Rectilinear Industrial Foundry, Freight Hangar, Cooling-Tower & Pump-House Estate!
    /// Explicitly breaks architectural repetition with hyperbolic cooling towers, sawtooth factories,
    /// brick pump/boiler halls, refinery silos & arched hangars — ZERO cloned twin rows!
    fn planned_industrial_yard(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, salt: u32) {
        let base_el = self.s.tile_elev[(cy.clamp(2, MAP_H as i32 - 3) as usize) * MAP_W + (cx.clamp(2, MAP_W as i32 - 3) as usize)];
        let x0 = (cx - rx + 2).max(4);
        let x1 = (cx + rx - 2).min(MAP_W as i32 - 5);
        let y0 = (cy - ry + 2).max(4);
        let y1 = (cy + ry - 2).min(MAP_H as i32 - 5);

        // Anchor ONE iconic Hyperbolic Cooling Tower (3x3 3F) on the rear-west corner of large industrial estates!
        if rx >= 11 {
            self.try_building_paved(x0, y0, 3, 3, 3, BVAR_TOWER_UTIL, 360, TERRAIN_INDUSTRIAL);
        }

        // Structured parallel industrial loading bays with non-repeating silhouettes
        let row_ys: [i32; 3] = [
            (cy - ry / 2 - 1).clamp(y0, y1 - 3),
            (cy - 1).clamp(y0, y1 - 3),
            (cy + ry / 2 - 1).clamp(y0, y1 - 3),
        ];
        const IND_CYCLE: [(i32, i32, u8, u8); 5] = [
            (3, 2, 2, BVAR_FACTORY),  // Sawtooth / foundry hall
            (3, 2, 1, BVAR_UTILITY),  // Brick industrial pump/boiler house
            (4, 2, 1, BVAR_HANGAR),   // Wide arched storage hangar
            (2, 2, 2, BVAR_SILO),     // Industrial refinery silo
            (3, 2, 2, BVAR_COMMERCIAL),// Dark-slate plant administration office
        ];
        for (ri, &ry_base) in row_ys.iter().enumerate() {
            if ry < 9 && ri == 2 { continue; }
            let mut bx = x0 + if ri == 0 && rx >= 11 { 5 } else { (ri as i32) * 2 };
            let mut k = (ri as u32) * 3 + (salt % 5);
            while bx + 4 <= x1 {
                let h = det_hash(bx, ry_base, salt + k);
                if (bx - cx).abs() > rx - 3 && (ry_base - cy).abs() > ry - 4 && (h & 1) == 0 {
                    bx += 5;
                    k += 1;
                    continue;
                }
                let (bw, bh, st, var) = IND_CYCLE[(k as usize) % IND_CYCLE.len()];
                let hp = if var == BVAR_HANGAR { 360 } else if st == 3 { 340 } else { 305 };
                self.try_building_paved(bx, ry_base, bw, bh, st, var, hp, TERRAIN_INDUSTRIAL);
                bx += bw + 2 + ((h >> 4) as i32 & 1);
                k += 1;
            }
        }
        let _ = base_el;
    }

    /// 6. BESPOKE HIGH-VOLTAGE ELECTRICAL SUBSTATION (Anchored directly to the map's Pylon Corridor!):
    ///    - Fenced concrete/gravel transformer compound (`14x10`, rusted corrugated iron security fence),
    ///    - Wide 4-tile maintenance entrance gate + Substation Switchgear Control Blockhouse (`BVAR_UTILITY` 2F),
    ///    - Paired cleanly with `COVER 112` (HV Transformer Banks) & `COVER 113` (HV Busbar Switchgear Gantry) in `map_ruin_landmarks`!
    fn planned_hv_substation(&mut self, cx: i32, cy: i32, open_south: bool) {
        let x0 = (cx - 7).clamp(4, MAP_W as i32 - 5);
        let x1 = (cx + 7).clamp(4, MAP_W as i32 - 5);
        let y0 = (cy - 5).clamp(4, MAP_H as i32 - 5);
        let y1 = (cy + 5).clamp(4, MAP_H as i32 - 5);
        let base_el = self.s.tile_elev[(cy.clamp(4, MAP_H as i32 - 5) as usize) * MAP_W + (cx.clamp(4, MAP_W as i32 - 5) as usize)];
        self.pave_lot(x0, y0, x1 - x0 + 1, y1 - y0 + 1, TERRAIN_INDUSTRIAL, base_el);

        // Rusted iron security perimeter fence with a wide 4-tile maintenance gate!
        for x in x0..=x1 {
            let skip_n = !open_south && (x - cx).abs() <= 1;
            let skip_s = open_south && (x - cx).abs() <= 1;
            if !skip_n && self.can_stamp_cover(x, y0) { self.set(x, y0, TERRAIN_WALL, 0); }
            if !skip_s && self.can_stamp_cover(x, y1) { self.set(x, y1, TERRAIN_WALL, 0); }
        }
        for y in (y0 + 1)..y1 {
            if self.can_stamp_cover(x0, y) { self.set(x0, y, TERRAIN_WALL, 0); }
            if self.can_stamp_cover(x1, y) { self.set(x1, y, TERRAIN_WALL, 0); }
        }
        // Substation Switchgear Control House (`BVAR_UTILITY` 2F -> `BLDG 14`!) tucked in the SE quadrant
        self.try_building_paved(cx + 1, cy + 1, 3, 2, 2, BVAR_UTILITY, 330, TERRAIN_INDUSTRIAL);
    }

    /// 7. BESPOKE MUNICIPAL SEWAGE & WATER / CHEMICAL EFFLUENT TREATMENT PLANT:
    ///    - Waterfront concrete treatment yard (`18x14`), Brick Municipal Pump House (`BVAR_UTILITY` 1F -> `BLDG 25`),
    ///      optional Elevated Municipal Water Tower (`BVAR_TOWER_UTIL` 2x2 -> `BLDG 27`),
    ///    - Paired cleanly with `COVER 109/110` (Giant Circular Clarifiers), `COVER 111` (Aeration Channels),
    ///      `COVER 25` (Pipe Manifold Bridge) & `COVER 115` (Chemical Sphere) in `map_ruin_landmarks`!
    fn planned_water_treatment_plant(&mut self, cx: i32, cy: i32, include_water_tower: bool) {
        let x0 = (cx - 9).clamp(4, MAP_W as i32 - 5);
        let x1 = (cx + 9).clamp(4, MAP_W as i32 - 5);
        let y0 = (cy - 6).clamp(4, MAP_H as i32 - 5);
        let y1 = (cy + 6).clamp(4, MAP_H as i32 - 5);
        let base_el = self.s.tile_elev[(cy.clamp(4, MAP_H as i32 - 5) as usize) * MAP_W + (cx.clamp(4, MAP_W as i32 - 5) as usize)];
        self.pave_lot(x0, y0, x1 - x0 + 1, y1 - y0 + 1, TERRAIN_INDUSTRIAL, base_el);

        // Partial industrial perimeter fencing on N & E edges (open toward water / road access!)
        for x in (x0 + 2)..=(x1 - 1) {
            if (x - cx).abs() > 2 && self.can_stamp_cover(x, y0) {
                self.set(x, y0, TERRAIN_WALL, 0);
            }
        }
        // Brick Municipal Water / Effluent Pump House (`BVAR_UTILITY` 1F -> `BLDG 25`!)
        self.try_building_paved(cx + 4, cy - 4, 3, 2, 1, BVAR_UTILITY, 320, TERRAIN_INDUSTRIAL);
        if include_water_tower {
            // Elevated Rusted Steel Municipal Water Tower (`BVAR_TOWER_UTIL` 2x2 -> `BLDG 27`!)
            self.try_building_paved(cx, cy + 3, 2, 2, 2, BVAR_TOWER_UTIL, 310, TERRAIN_INDUSTRIAL);
        }
    }

    /// 8. BESPOKE AVIATION FUEL TANK FARM (`NORTH // FUEL DEPOT` on Map 2!):
    ///    - Wide concrete bunded tank apron (`30x14`) with industrial blast-containment berms,
    ///      Hyperbolic Cooling Tower (`BVAR_TOWER_UTIL` 3x3 3F) & Brick Fuel Pump House (`BVAR_UTILITY` 1F),
    ///    - Paired with `COVER 114` (3 Cylindrical Aviation Fuel Tanks) & `COVER 115` (2 Pressurized Spheres)!
    fn planned_fuel_tank_farm(&mut self, cx: i32, cy: i32) {
        let x0 = (cx - 16).clamp(4, MAP_W as i32 - 5);
        let x1 = (cx + 15).clamp(4, MAP_W as i32 - 5);
        let y0 = (cy - 6).clamp(4, MAP_H as i32 - 5);
        let y1 = (cy + 7).clamp(4, MAP_H as i32 - 5);
        let base_el = self.s.tile_elev[(cy.clamp(4, MAP_H as i32 - 5) as usize) * MAP_W + (cx.clamp(4, MAP_W as i32 - 5) as usize)];
        self.pave_lot(x0, y0, x1 - x0 + 1, y1 - y0 + 1, TERRAIN_INDUSTRIAL, base_el);

        // North & West perimeter security fence
        for x in x0..=x1 {
            if (x - cx).abs() > 2 && self.can_stamp_cover(x, y0) { self.set(x, y0, TERRAIN_WALL, 0); }
        }
        // Iconic Hyperbolic Concrete Cooling Tower (`BLDG 26`) on west flank + Brick Fuel Pump House (`BLDG 25`) on east flank!
        self.try_building_paved(x0 + 1, cy - 2, 3, 3, 3, BVAR_TOWER_UTIL, 370, TERRAIN_INDUSTRIAL);
        self.try_building_paved(x1 - 4, cy - 3, 3, 2, 1, BVAR_UTILITY, 320, TERRAIN_INDUSTRIAL);
    }

    /// 9. AUTHENTIC SAWMILL & TIMBER-PROCESSING COMPLEX (`ALPHA // WEST SAWMILL` on Map 1!):
    ///    - Replaces generic cloned city apartments with corrugated Timber Sawmill Halls (`BVAR_SAWMILL` 4x2),
    ///      Elevated Municipal Water Tower (`BVAR_TOWER_UTIL`), industrial timber apron & stacked deadwood log yards!
    fn planned_sawmill_district(&mut self, cx: i32, cy: i32) {
        let base_el = self.s.tile_elev[(cy.clamp(4, MAP_H as i32 - 5) as usize) * MAP_W + (cx.clamp(4, MAP_W as i32 - 5) as usize)];
        self.pave_lot(cx - 8, cy - 5, 18, 12, TERRAIN_INDUSTRIAL, base_el);
        self.try_building_paved(cx - 6, cy - 3, 4, 2, 1, BVAR_SAWMILL, 330, TERRAIN_INDUSTRIAL);
        self.try_building_paved(cx - 4, cy + 2, 4, 2, 1, BVAR_SAWMILL, 330, TERRAIN_INDUSTRIAL);
        self.try_building_paved(cx + 3, cy + 2, 4, 2, 1, BVAR_SAWMILL, 330, TERRAIN_INDUSTRIAL);
        self.try_building_paved(cx + 2, cy - 3, 2, 2, 2, BVAR_TOWER_UTIL, 310, TERRAIN_INDUSTRIAL);
    }
}

pub fn build_map(s: &mut SimState) {
    match (s.map_id as usize) % NUM_MAPS {
        0 => build_fulda_sprawl(s),
        1 => build_black_forest(s),
        _ => build_blackout_airfield(s),
    }
    rasterize_control_zones(s);
}

/// Deterministic integer ray-casting point-in-polygon test in tile coordinates (2x scaled for exact half-tile centers).
#[inline]
fn point_in_poly_tiles(tx: i32, ty: i32, poly: &[(i16, i16)]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let px = tx * 2 + 1;
    let py = ty * 2 + 1;
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let xi = (poly[i].0 as i32) * 2;
        let yi = (poly[i].1 as i32) * 2;
        let xj = (poly[j].0 as i32) * 2;
        let yj = (poly[j].1 as i32) * 2;
        if (yi > py) != (yj > py) {
            let dy = yj - yi;
            let lhs = (px - xi) as i64 * (dy as i64);
            let rhs = (xj - xi) as i64 * ((py - yi) as i64);
            let cross = if dy > 0 { lhs < rhs } else { lhs > rhs };
            if cross {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Exact sub-pixel point-in-polygon test in world px against a sector's crisp flat-edged
/// 4-5 vertex tile polygon (vertices at tile centers `vx * 16 + 8, vy * 16 + 8`).
#[inline]
pub fn point_in_poly_world(wx: f32, wy: f32, poly: &[(i16, i16)]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let xi = (poly[i].0 as f32) * (TILE_PX as f32) + 8.0;
        let yi = (poly[i].1 as f32) * (TILE_PX as f32) + 8.0;
        let xj = (poly[j].0 as f32) * (TILE_PX as f32) + 8.0;
        let yj = (poly[j].1 as f32) * (TILE_PX as f32) + 8.0;
        if (yi > wy) != (yj > wy) {
            let x_int = xi + (wy - yi) * (xj - xi) / (yj - yi);
            if wx < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Rasterize crisp flat-edged 4-5 sided WARNO Strategic Control Zones (`tile_zone`) + 14-tile
/// surrounding encirclement rings (`tile_zone_ring`). Pure straight-edged polygons with ZERO
/// wobbly river cutouts or organic grid holes!
fn rasterize_control_zones(s: &mut SimState) {
    s.tile_zone.fill(-1);
    s.tile_zone_ring.fill(-1);

    let spec = &MAPS[(s.map_id as usize) % NUM_MAPS];
    for (k, sec) in spec.sectors.iter().enumerate() {
        let mut min_x = MAP_W as i32 - 1;
        let mut max_x = 0i32;
        let mut min_y = MAP_H as i32 - 1;
        let mut max_y = 0i32;
        for &(vx, vy) in sec.poly {
            min_x = min_x.min(vx as i32);
            max_x = max_x.max(vx as i32);
            min_y = min_y.min(vy as i32);
            max_y = max_y.max(vy as i32);
        }
        min_x = min_x.clamp(1, MAP_W as i32 - 2);
        max_x = max_x.clamp(1, MAP_W as i32 - 2);
        min_y = min_y.clamp(1, MAP_H as i32 - 2);
        max_y = max_y.clamp(1, MAP_H as i32 - 2);

        for ty in min_y..=max_y {
            let row = (ty as usize) * MAP_W;
            for tx in min_x..=max_x {
                let idx = row + (tx as usize);
                if point_in_poly_tiles(tx, ty, sec.poly) {
                    s.tile_zone[idx] = k as i8;
                }
            }
        }
    }

    // Multi-source BFS up to ZONE_RING_TILES (14 tiles) outward from every zone perimeter to compute
    // O(1) surrounding-force / encirclement ring membership (`tile_zone_ring`)!
    let mut dist = vec![255u8; MAP_TILES];
    let mut queue: Vec<u32> = Vec::with_capacity(MAP_TILES / 3);
    for ty in 1..(MAP_H - 1) {
        let row = ty * MAP_W;
        for tx in 1..(MAP_W - 1) {
            let idx = row + tx;
            let z = s.tile_zone[idx];
            if z < 0 {
                continue;
            }
            if s.tile_zone[idx - 1] != z
                || s.tile_zone[idx + 1] != z
                || s.tile_zone[idx - MAP_W] != z
                || s.tile_zone[idx + MAP_W] != z
            {
                dist[idx] = 0;
                queue.push(idx as u32);
            }
        }
    }

    let mut head = 0usize;
    let max_d = ZONE_RING_TILES as u8;
    const D4: [isize; 4] = [1, -1, MAP_W as isize, -(MAP_W as isize)];
    while head < queue.len() {
        let cur = queue[head] as usize;
        head += 1;
        let cd = dist[cur];
        if cd >= max_d {
            continue;
        }
        let z = if s.tile_zone[cur] >= 0 {
            s.tile_zone[cur]
        } else {
            s.tile_zone_ring[cur]
        };
        let cx = (cur % MAP_W) as isize;
        let cy = (cur / MAP_W) as isize;
        for &off in &D4 {
            let nx = cx + if off == 1 { 1 } else if off == -1 { -1 } else { 0 };
            let ny = cy + if off == MAP_W as isize { 1 } else if off == -(MAP_W as isize) { -1 } else { 0 };
            if nx < 1 || nx >= (MAP_W as isize - 1) || ny < 1 || ny >= (MAP_H as isize - 1) {
                continue;
            }
            let ni = (cur as isize + off) as usize;
            if s.tile_zone[ni] >= 0 || dist[ni] <= cd + 1 {
                continue;
            }
            dist[ni] = cd + 1;
            s.tile_zone_ring[ni] = z;
            queue.push(ni as u32);
        }
    }
}

// ============================================================================
// MAP 0: SECTOR 07 // FULDA SPRAWL (240x240 Asymmetric WARNO Combined-Arms!)
//   - ZERO circular tree blobs, ZERO unmotivated concrete slabs, ZERO roads
//     cutting town squares, clean level ground + sunken winding river!
//   - Boundary-aligned European agricultural field hedgerows & roadside tree
//     avenues, curved riparian riverbank tree lines, shaped SE Blackwood timber,
//     and clean urban fighting areas (Bravo Square, Riverbend Car Park, Junk Yards)!
// ============================================================================
fn build_fulda_sprawl(s: &mut SimState) {
    let mut m = MapWriter::new(s);

    // 1. Sweeping Asymmetric Diagonal S-River (NE -> Center-West -> SW, 5-6 tiles wide, sunken elev 0!)
    m.curved_river(0, MAP_H as i32, |y| {
        let cx = map0_river_x(y as f32).round() as i32;
        let hw = if y > 170 { 3 } else { 2 };
        (cx, hw)
    });

    // 2. Curved Highways, Bridges, 3 Perpendicular Rocky Fords & Clean Urban Fighting Areas
    //    (ZERO giant empty concrete slabs! Highways skirt cleanly AROUND Bravo Main Square!)
    let splines = map_road_splines(0);
    m.stamp_road_splines(&splines);
    m.stamp_urban_features(0);

    // 3. Key Overwatch Buildings, Flagship CarPark Host Complexes (Malls, Rail Station, Water Towers) & Landmarks!
    let landmarks: [(i32, i32, i32, i32, u8, u8); 28] = [
        (128, 113, 3, 2, 3, BVAR_ARCOLOGY),    // East-Bank Bravo 3F Spire overlooking Main Bridge & Square!
        (144, 115, 2, 3, 3, BVAR_ARCOLOGY),    // East Rim Bravo Civic Square 3F Overwatch Tower
        (134, 108, 2, 2, 2, BVAR_COMMERCIAL),  // Dark-slate civic block framing North Square
        (129, 128, 3, 2, 2, BVAR_COMMERCIAL),  // Southern Bravo 2F Office overlooking Riverbend
        (136, 128, 3, 2, 2, BVAR_TENEMENT),    // South Rim Square Block
        (144, 127, 2, 3, 2, BVAR_COMMERCIAL),
        (138, 101, 2, 2, 2, BVAR_TENEMENT),
        (128, 136, 2, 2, 2, BVAR_TOWER_UTIL),  // Bravo Municipal Elevated Water Tower landmark!
        (106, 111, 3, 2, 3, BVAR_ARCOLOGY),    // West-Bank Bravo 3F Bridgehead Spire
        (105, 125, 3, 2, 3, BVAR_COMMERCIAL),  // West-Bank South Bridge 3F Tower
        // FLAGSHIP CARPARK HOSTS (ZERO orphaned car parks!):
        (88,  138, 5, 2, 2, BVAR_MALL),        // West-Bank Brutalist Shopping Mall directly fronting CarPark #2!
        (94,  138, 3, 2, 2, BVAR_COMMERCIAL),  // West-Bank Mall Office Annex
        (25,  110, 4, 2, 2, BVAR_MALL),        // Alpha Industrial Estate Retail & Shift Hall fronting CarPark #3!
        (30,  110, 3, 2, 2, BVAR_FACTORY),     // Alpha Shift Foundry Wing
        (22,  110, 2, 2, 2, BVAR_TOWER_UTIL),  // Alpha Industrial Water Tower!
        (190, 91,  4, 2, 2, BVAR_MALL),        // Charlie Brutalist Commercial Arcade fronting CarPark #4 (West curb)!
        (208, 91,  3, 2, 2, BVAR_COMMERCIAL),  // Charlie Railhead Corporate Office fronting CarPark #4 (East curb)!
        // CHARLIE EASTERN FREIGHT RAILHEAD TERMINAL STATION (hugging `y=147` main rail tracks!):
        (205, 141, 4, 2, 2, BVAR_RAIL_STATION),// Flagship Commuter & Freight Railhead Terminal Station!
        (94,  41,  3, 2, 2, BVAR_COMMERCIAL),  // Kestrel Town Hall
        (86,  49,  2, 2, 2, BVAR_TOWER_UTIL),  // Kestrel Elevated Municipal Water Tower!
        (104, 49,  2, 2, 2, BVAR_HANGAR),
        (78,  116, 3, 2, 3, BVAR_FACTORY),     // West-Bank Bridgehead Foundry
        (77,  132, 3, 2, 1, BVAR_HANGAR),      // West Dockyard Hangar
        (142, 188, 3, 2, 2, BVAR_SAWMILL),     // Blackwood Timber Mill Center
        (194, 103, 3, 2, 3, BVAR_ARCOLOGY),    // Charlie Railhead 3F Boulevard Tower!
        (46,  129, 3, 2, 2, BVAR_ARCOLOGY),    // Alpha West Depot Ops Block
        (64,  54,  3, 2, 3, BVAR_RELAY),       // Open-Ground NW Highway Watchtower
        (166, 179, 3, 2, 3, BVAR_RELAY),       // Open-Ground SE Blackwood Treeline Watchtower
    ];
    for &(bx, by, bw, bh, st, var) in &landmarks {
        let hp = match st { 1 => 290, 2 => 310, _ => 370 };
        let pad = if matches!(var, BVAR_FACTORY | BVAR_HANGAR | BVAR_SILO | BVAR_RAIL_STATION | BVAR_SAWMILL) {
            TERRAIN_INDUSTRIAL
        } else {
            TERRAIN_PLAZA
        };
        m.try_building_paved(bx, by, bw, bh, st, var, hp, pad);
    }

    // 4. Urban-Planned Asymmetric Quarters, Industrial Estates & Flagship Civic/Utility Infrastructure!
    m.planned_city_district(135, 122, 20, 17, true, 101);  // East-Bank Bravo Metropolis
    m.planned_city_district(102, 115, 9,  8,  true, 155);  // West-Bank Riverbend Bridgehead Quarter!
    m.planned_city_district(42, 136, 16, 14, false, 202);  // Blue West Alpha Town
    m.planned_city_district(204, 108, 17, 15, false, 303); // Red East Charlie Town
    m.planned_city_district(98,  46, 13, 10, false, 404);  // Kestrel Fields Village
    m.planned_industrial_yard(34, 196, 13, 10, 707);       // SW Foundry Works (Cooling Tower + varied halls!)
    m.planned_industrial_yard(196, 158, 13, 5, 606);       // South Railhead Industrial Estate (south of Freight Railway!)
    // Flagship Peacetime Infrastructure: Municipal Sewage/Water Plant + HV Electrical Substation!
    m.planned_water_treatment_plant(146, 82, true);        // Riverbend Municipal Sewage & Water Treatment Works!
    m.planned_hv_substation(192, 66, true);                // East HV Electrical Substation (anchors `MAP0_LINE_N`!)

    // 5. Road-bounded countryside fields + desolate farmsteads (farmhouse, corrugated barn, paddock fence & driveway!)
    m.stamp_farm_parcels(0);
    for &fs in map_farmsteads(0) {
        m.planned_farmstead(fs);
    }

    // 6. SELF-CONTAINED SKIRMISH MICROCOSMS (every zone disjoint with clear roads/gates/lanes!):
    m.planned_container_depot(71, 118, 12, 9, 0b1010, 9101);  // West River Dockyard Depot (Gates S & E)
    m.planned_container_depot(193, 134, 13, 9, 0b0101, 9102); // East Freight Railhead Depot (Gates N & W)
    m.planned_military_redoubt(76, 24, 14, 9, 1, 1, 9201);    // NW Kestrel Fortified Redoubt (faces SE!)
    m.planned_military_redoubt(46, 100, 9, 7, 1, 0, 9202);    // Alpha North Approach Checkpoint (faces E!)
    //    - Shattered Ruin Quarters (road-free plots, multi-design directional corners, Factories & Fallen Skyscraper!)
    m.planned_ruin_quarter(105, 134, 7, 6, 9301);             // West-Bank Fallen Skyscraper Ruin Quarter
    m.planned_ruin_quarter(178, 88, 6, 5, 9302);              // East Bravo Destroyed Factory Quarter (cleanly north of Hwy #16!)
    m.planned_ruin_quarter(126, 179, 6, 5, 9303);             // South Blackwood Shattered Mill Quarter (cleanly west of Spine #6!)
    //    - Old Battlefield Trench Lines & Cratered No-Man's-Land (with Fallen Mech Wreck centerpiece!)
    m.planned_old_battlefield(84, 84, 13, true, 9401);        // Central-North Ford Kill-Zone Trenches
    m.planned_old_battlefield(154, 158, 12, true, 9402);      // South Bravo Approach Trenches
    //    - Spaced Rocky Crags Gorges (11 basalt varieties w/ 4-5 tile walkable/driveable paths!)
    m.planned_rocky_crags(148, 22, 20, 11, true, 9501);       // Upper Riverbend Basalt Gorge Pass
    m.planned_rocky_crags(68, 160, 16, 13, false, 9502);      // West-Central Basalt Pass overlooking South Ford
    //    - Spaced Deadwood Groves (lighter canopy + felled dead trees along logging trails, ZERO man-made forts!)
    m.planned_deadwood_grove(188, 202, 34, 24, true, 9601);   // SE Blackwood Twisted Deadwood Grove
    m.planned_deadwood_grove(210, 34, 20, 22, false, 9602);   // NE Reserve Deadwood Grove
    m.planned_deadwood_grove(24, 170, 14, 14, true, 9603);    // SW Corner Deadwood Patch
    m.finalize_map_geometry(0);
}

// ============================================================================
// MAP 1: BLACK FOREST // DARK STREAM (240x240 WARNO Heavy-Forest Stealth & CQB!)
//   - Dedicated WARNO heavily forested map where CLOSE COMBAT & STEALTH are key!
//   - Massive interconnected old-growth woodland (~45%+ forest coverage, ZERO
//     circular blobs!) carved by logging roads, narrow straight forestry
//     firebreaks, Dark Stream creek, two woodland lakes & logging towns!
// ============================================================================
fn build_black_forest(s: &mut SimState) {
    let mut m = MapWriter::new(s);

    // 1. Two Offset Woodland Lakes (balanced size & center distance!) + Dark Stream Inlet & Outflow Creeks!
    m.organic_lake(86, 70, 23, 18, 13);        // NW Dark Forest Lake
    m.organic_lake(154, 174, 24, 18, 37);      // SE Mill Pond Lake
    m.curved_river(0, 56, |y| (map1_north_inlet_x(y as f32).round() as i32, 2));
    m.curved_river(186, MAP_H as i32, |y| (map1_south_outflow_x(y as f32).round() as i32, 2));

    // 2. Winding Forest Highways, Logging Tracks, Bridges & Perpendicular Rocky Fords
    //    (ZERO giant empty concrete slabs! Cleanly skirts all town squares & car parks!)
    let splines = map_road_splines(1);
    m.stamp_road_splines(&splines);
    m.stamp_urban_features(1);

    // 3. Key Overwatch Buildings, Civic Mall CarPark Host, Sawmills, Water Towers & Open-Ground Watchtowers!
    let map1_overwatch: [(i32, i32, i32, i32, u8, u8); 15] = [
        (37,  153, 3, 2, 3, BVAR_ARCOLOGY),   // Alpha West Sawmill Overwatch Tower
        (53,  152, 3, 2, 3, BVAR_COMMERCIAL), // Alpha East Boulevard Tower
        (106, 114, 3, 2, 2, BVAR_COMMERCIAL), // West-Bravo Darkwood Civic Block
        (108, 128, 3, 2, 2, BVAR_COMMERCIAL), // West-Bravo Crossroads Block
        (122, 108, 3, 2, 2, BVAR_TENEMENT),   // Darkwood Hub Central Block
        (138, 106, 3, 2, 2, BVAR_COMMERCIAL), // Darkwood Square East Corner Block
        // FLAGSHIP CARPARK HOST: Darkwood Civic Brutalist Shopping Mall directly fronting CarPark #4 East curb!
        (135, 125, 4, 2, 2, BVAR_MALL),       // Darkwood Civic Shopping Mall / Market Hall!
        (136, 129, 2, 2, 2, BVAR_TOWER_UTIL), // Darkwood Municipal Water Tower!
        (186, 62,  3, 2, 3, BVAR_ARCOLOGY),   // Charlie Ash Outpost Square Tower
        (196, 82,  2, 2, 2, BVAR_TOWER_UTIL), // Charlie Elevated Municipal Water Tower!
        (136, 42,  3, 2, 2, BVAR_FACTORY),    // North Slag Dam Powerhouse
        (108, 186, 4, 2, 1, BVAR_SAWMILL),    // South Quarry Corrugated Timber Mill!
        (78,  134, 4, 2, 1, BVAR_SAWMILL),    // West-Approach Timber Mill!
        (56,  54,  3, 2, 3, BVAR_RELAY),      // Open-Ground NW Treeline Watchtower
        (172, 102, 3, 2, 3, BVAR_RELAY),      // Open-Ground East Clearing Watchtower
    ];
    for &(bx, by, bw, bh, st, var) in &map1_overwatch {
        let pad = if matches!(var, BVAR_FACTORY | BVAR_SAWMILL) { TERRAIN_INDUSTRIAL } else { TERRAIN_PLAZA };
        m.try_building_paved(bx, by, bw, bh, st, var, 355, pad);
    }

    // 4. Authentic Sawmill Town, Crossroads Villages & Flagship Waterfront Effluent Plant + HV Substation!
    m.planned_sawmill_district(46, 176);                   // Authentic Alpha West Sawmill Halls & Timber Yard!
    m.planned_city_district(56, 158, 13, 13, true, 1101);  // Alpha Sawmill Worker Quarter (cleanly clear of Sawmill Halls!)
    m.planned_city_district(198, 76, 18, 15, true, 1202);  // Charlie Pine Outpost
    m.planned_city_district(116, 120, 17, 14, true, 1303); // Bravo Darkwood Hub Village
    m.planned_industrial_yard(136, 32, 12, 5, 1404);       // North Timber Dam Yard (Cooling Tower + varied halls!)
    m.planned_city_district(180, 136, 12, 10, false, 1606);// East Forest Clearing Hamlet
    m.planned_city_district(72, 186, 11, 9, false, 1655);  // SW Lakeshore Hamlet
    // Flagship Peacetime Infrastructure on Map 1 (explains toxic pond & anchors `MAP1_LINE_N`!):
    m.planned_water_treatment_plant(122, 54, false);       // Toxic Chemical Effluent Treatment Plant on NE lake shore!
    m.planned_hv_substation(158, 32, true);                // North Slag Dam HV Electrical Substation!

    // 5. Road-bounded countryside fields + desolate farmsteads (farmhouse, corrugated barn, paddock fence & driveway!)
    m.stamp_farm_parcels(1);
    for &fs in map_farmsteads(1) {
        m.planned_farmstead(fs);
    }

    // 6. SELF-CONTAINED SKIRMISH MICROCOSMS AROUND THE TWO TOXIC CHEMICAL PONDS (100% DISJOINT & ROAD-FREE!):
    m.planned_container_depot(20, 134, 10, 8, 0b1001, 18101);  // West Basin Freight & Salvage Yard
    m.planned_container_depot(106, 206, 13, 8, 0b0011, 18102); // South Quarry Salvage Depot
    m.planned_military_redoubt(146, 52, 11, 6, 0, 1, 18201);   // North Slag Dam South-Facing Redoubt!
    m.planned_military_redoubt(168, 62, 9, 7, -1, 1, 18202);   // Charlie Approach West Bastion
    m.planned_military_redoubt(66, 136, 8, 6, 1, -1, 18203);   // Alpha Approach NE Bastion
    m.planned_ruin_quarter(156, 132, 6, 5, 18301);             // East Darkwood Fallen Skyscraper Quarter
    m.planned_ruin_quarter(122, 184, 6, 5, 18302);             // South Quarry Destroyed Mill Quarter
    m.planned_old_battlefield(166, 96, 11, false, 18401);      // East Clearing Kill-Zone (with Fallen Mech!)
    m.planned_old_battlefield(84, 124, 11, false, 18402);      // West Darkwood Approach Trenches
    m.planned_rocky_crags(138, 78, 16, 12, false, 18501);      // North-Lake East Basalt Gorge Pass (clear of Effluent Plant!)
    m.planned_rocky_crags(96, 164, 18, 12, true, 18502);       // South-Lake West Basalt Gorge Pass
    //    - Rich Interconnected Black Forest Deadwood Woodland Belts (outer timber reserves + lakeshore & central fringes, ZERO man-made forts!)
    m.planned_deadwood_grove(46, 26, 36, 20, true, 18601);     // NW Twisted Deadwood Grove
    m.planned_deadwood_grove(96, 32, 26, 20, true, 18605);     // North Lakehead Old-Growth Timber
    m.planned_deadwood_grove(140, 14, 28, 10, true, 18615);    // North Ridge Connecting Timber Belt
    m.planned_deadwood_grove(70, 54, 16, 14, true, 18616);     // NW Lake West-Shore & Watchtower Treeline
    m.planned_deadwood_grove(204, 34, 32, 26, true, 18602);    // NE Twisted Deadwood Reserve
    m.planned_deadwood_grove(192, 118, 22, 16, true, 18612);   // South-Charlie Timber Screen
    m.planned_deadwood_grove(196, 174, 36, 48, false, 18603);  // SE Twisted Deadwood Sanctuary
    m.planned_deadwood_grove(44, 212, 38, 18, true, 18604);    // SW Quarry Deadwood Grove
    m.planned_deadwood_grove(152, 204, 22, 20, true, 18613);   // South Mill Pond Timber Rim
    m.planned_deadwood_grove(98, 226, 28, 10, true, 18614);    // Far-South Logging Woods
    m.planned_deadwood_grove(104, 93, 24, 13, true, 18606);    // Darkwood North Lakeshore Fringe
    m.planned_deadwood_grove(44, 118, 20, 14, true, 18607);    // Alpha North Sawmill Timber Belt
    m.planned_deadwood_grove(22, 166, 16, 18, false, 18608);   // West Sawmill Edge Woods
    m.planned_deadwood_grove(144, 152, 26, 15, true, 18609);   // Mill Pond North-Shore Darkwood Belt
    m.planned_deadwood_grove(96, 144, 15, 11, true, 18610);    // SW Bravo Approach Copse
    m.planned_deadwood_grove(156, 114, 14, 11, true, 18611);   // Bravo East Timber Pocket
    m.finalize_map_geometry(1);
}

// ============================================================================
// MAP 2: BLACKOUT AIRFIELD // CANYON (240x240 WARNO Airport + Canyon River!)
//   - Sweeping DIAGONAL Military Airfield Runway & Cross-Taxiway ONLY (zero
//     unmotivated concrete slabs!) + winding Southern Canyon River!
//   - Boundary-hedgerow SW Agricultural Farmland + dense shaped NE Timber
//     Forest flanking the hangars & boneyard + riparian canyon tree lines!
// ============================================================================
fn build_blackout_airfield(s: &mut SimState) {
    let mut m = MapWriter::new(s);

    // 1. Winding Deep Southern Canyon River (W -> E across full width, sunken elev 0!)
    m.curved_creek_ew(0, MAP_W as i32, |x| {
        let cy = map2_canyon_y(x as f32).round() as i32;
        let hh = if x > 140 { 3 } else { 2 };
        (cy, hh)
    });

    // 2. Sweeping DIAGONAL Airbase Runway + Cross-Taxiway Apron (purposeful tarmac ONLY!)
    m.diagonal_tarmac_strip(
        MAP2_RUNWAY_MAIN.0, MAP2_RUNWAY_MAIN.1, MAP2_RUNWAY_MAIN.2, MAP2_RUNWAY_MAIN.3, MAP2_RUNWAY_MAIN.4,
    );
    m.diagonal_tarmac_strip(
        MAP2_RUNWAY_CROSS.0, MAP2_RUNWAY_CROSS.1, MAP2_RUNWAY_CROSS.2, MAP2_RUNWAY_CROSS.3, MAP2_RUNWAY_CROSS.4,
    );

    // 3. Curved Highways, Canyon Bridges, 3 Perpendicular Fords & Clean Urban Fighting Areas!
    //    (ZERO highways crossing the airstrip! ZERO giant blank industrial concrete slabs!)
    let splines = map_road_splines(2);
    m.stamp_road_splines(&splines);
    m.stamp_urban_features(2);

    // 4. Staggered Airbase Hangars (100% true arched hangars!), Airbase Terminal, East Radar HQ & Control Tower!
    let base_bldgs: [(i32, i32, i32, i32, u8, u8); 23] = [
        (114, 88,  3, 2, 3, BVAR_RELAY),       // Main Airfield Control Tower Spire overlooking X-runway!
        // FLAGSHIP CARPARK HOSTS (ZERO orphaned car parks!):
        (96,  134, 5, 2, 2, BVAR_AIR_TERMINAL),// Airbase Passenger & Cargo Terminal fronting CarPark #1 North curb!
        (102, 134, 3, 2, 2, BVAR_COMMERCIAL),  // Airbase Terminal Operations Annex
        (213, 161, 4, 2, 2, BVAR_AIR_TERMINAL),// East Radar Base Operations HQ fronting CarPark #3 South curb!
        (222, 154, 3, 2, 2, BVAR_RELAY),       // East Radar Comms Block fronting CarPark #3 East curb!
        (126, 200, 2, 2, 2, BVAR_TOWER_UTIL),  // South Canyon Town Municipal Water Tower!
        (82,  76,  4, 2, 1, BVAR_HANGAR),      // NW Armored Fighter Hangars
        (94,  82,  4, 2, 1, BVAR_HANGAR),
        (106, 88,  4, 2, 1, BVAR_HANGAR),
        (78,  118, 4, 2, 1, BVAR_HANGAR),      // South Apron Heavy Transport Hangars
        (98,  126, 4, 2, 1, BVAR_HANGAR),
        (128, 136, 4, 2, 1, BVAR_HANGAR),      // South-East Alert Hangar
        (152, 96,  4, 2, 1, BVAR_HANGAR),      // East-North Alert Hangar
        (146, 106, 4, 2, 1, BVAR_HANGAR),      // East Alert Hangars
        (158, 114, 4, 2, 1, BVAR_HANGAR),
        (96,  48,  3, 2, 2, BVAR_FACTORY),     // West-North Fuel Depot Warehouse
        (104, 48,  3, 2, 2, BVAR_SILO),        // West-North Fuel Depot Silo
        (134, 42,  3, 2, 2, BVAR_SILO),        // North Fuel Depot Tank Farm
        (142, 46,  3, 2, 2, BVAR_SILO),
        (126, 48,  3, 2, 2, BVAR_FACTORY),
        (196, 134, 3, 2, 2, BVAR_FACTORY),     // East Radar Support Hall
        (38,  96,  4, 2, 2, BVAR_HANGAR),      // West Base Logistics Hangar
        (194, 204, 3, 2, 3, BVAR_RELAY),       // SE Canyon Bridge Watchtower
    ];
    for &(bx, by, bw, bh, st, var) in &base_bldgs {
        let hp = if var == BVAR_HANGAR { 380 } else if st == 3 { 360 } else { 310 };
        let pad = if matches!(var, BVAR_HANGAR | BVAR_SILO | BVAR_FACTORY) { TERRAIN_INDUSTRIAL } else { TERRAIN_PLAZA };
        m.try_building_paved(bx, by, bw, bh, st, var, hp, pad);
    }

    // 5. Compact Base Quarters, Industrial Estates & Flagship Aviation Fuel Tank Farm + Airbase HV Substation!
    m.planned_industrial_yard(30, 86, 10, 5, 2101);         // NW Logistics Warehouse Strip
    m.planned_industrial_yard(200, 142, 17, 13, 2202);      // East Radar Yard
    m.planned_city_district(140, 46, 18, 13, true, 2303);   // North Fuel Village
    m.planned_city_district(126, 206, 17, 13, true, 2404);  // South Canyon Bridgehead Town
    m.planned_city_district(36, 42, 13, 10, false, 2505);   // NW Railhead Village
    m.planned_city_district(194, 176, 12, 9, false, 2555);  // SE Perimeter Outpost
    // Flagship Airbase Infrastructure: Aviation Fuel Tank Farm (`NORTH // FUEL DEPOT`) + Airbase HV Substation!
    m.planned_fuel_tank_farm(112, 26);                      // Bunded Aviation Fuel Tanks, Spheres, Cooling Tower & Pump House!
    m.planned_hv_substation(162, 165, false);               // South-East Airbase HV Electrical Substation (cleanly off runway & on `MAP2_LINE_S`!)

    // 6. Road-bounded countryside fields + desolate farmsteads (farmhouse, corrugated barn, paddock fence & driveway!)
    m.stamp_farm_parcels(2);
    for &fs in map_farmsteads(2) {
        m.planned_farmstead(fs);
    }

    // 7. SELF-CONTAINED AIRBASE & RUST-CANYON SKIRMISH MICROCOSMS (100% ROAD-FREE & RUNWAY-FREE!):
    m.planned_container_depot(178, 94, 10, 8, 0b1100, 27101);   // East Airbase Boneyard Freight Yard
    m.planned_container_depot(42, 138, 10, 7, 0b1010, 27102);   // West Hangar Logistics Yard
    m.planned_military_redoubt(90, 56, 11, 6, 0, 1, 27201);     // NW Airbase Northern Approach Redoubt
    m.planned_military_redoubt(142, 146, 11, 6, 0, -1, 27202);  // South Apron Runway Redoubt
    m.planned_ruin_quarter(69, 63, 7, 6, 27301);                // NW Bombed Assembly Plant Quarter
    m.planned_ruin_quarter(174, 118, 6, 5, 27302);              // East Airbase Destroyed Turbine Quarter
    m.planned_ruin_quarter(152, 198, 5, 4, 27303);              // South Canyon Town Ruin Block
    m.planned_old_battlefield(103, 162, 13, true, 27401);       // South Apron Canyon Crossing Trenches
    m.planned_rocky_crags(60, 164, 18, 10, true, 27501);        // West Rust-Canyon Rim Crags
    m.planned_rocky_crags(174, 200, 14, 9, true, 27502);        // SE Canyon Gorge Crags
    m.planned_deadwood_grove(204, 46, 26, 32, true, 27601);     // NE Airbase Deadwood Reserve
    m.planned_deadwood_grove(76, 21, 18, 10, true, 27602);      // NW Perimeter Deadwood Belt (cleanly west of Fuel Farm!)
    m.planned_deadwood_grove(214, 218, 16, 13, true, 27603);    // SE Canyon Corner Deadwood

    // Crashed Control Tower rubble pad on runway center (before unified finalizer!)
    m.rect(129, 103, 5, 4, TERRAIN_RUIN, 0);
    m.finalize_map_geometry(2);
}
