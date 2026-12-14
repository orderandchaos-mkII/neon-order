// ============================================================================
// NEON ORDER (Rust) — WARNO-Inspired 50-AP Battlegroup / Army Designer Model
//
// Features:
//   - Strict 50 Activation Point (AP) budget with faction-asymmetric escalating
//     slot costs across 7 WARNO tabs (LOG, INF, REC, ARM, ART, AA/EW, VTL)
//   - Hard per-unit card limits (`max_cards`) & Veterancy-vs-Availability
//     tradeoff curves (`avail_by_vet[0..4]`)
//   - Infantry transport pairing (`ON FOOT`, `APC`, `IFV`, `Subterranean Drill`)
//   - Validation (`AP <= 50`, `>= 1 CMD card`, legal faction & transport)
//   - Zero-dependency JSON persistence in `~/.config/neon-order/armies/*.json`
//     + compact shareable `NO1-...` Deck Codes + 3 curated Starter Armies!
// ============================================================================

#[cfg(not(target_arch = "wasm32"))]
use std::fs;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;

use crate::engine::factions::{
    faction_transports, FACTION_AEGIS, FACTION_CHIMERA, FACTION_FERRUM, FACTION_META,
    NUM_LAUNCH_FACTIONS, NUM_UNIT_TYPES, UNIT_DEFS,
};
use crate::engine::types::*;

/// Number of curated official Regiments built into every Launch Faction (`18` x 3 = `54` total across Gen 1–8!).
/// Forged across 4 evolutionary batches (`3 -> 6 -> 9 -> 12`) plus 4 counter-meta waves (Gen 5–8 -> `18`/faction),
/// each built with bespoke Combined-Arms Terrain Platoons engineered to counter the reigning meta!
pub const OFFICIAL_REGIMENTS_PER_FACTION: usize = 18;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatoonDef {
    pub name: String,
    pub formation: u8, // FORM_PRESERVE / FORM_LINE / FORM_WEDGE / FORM_COLUMN / FORM_SPREAD
}

impl PlatoonDef {
    pub fn new(name: impl Into<String>, formation: u8) -> Self {
        Self { name: name.into(), formation }
    }
}

/// Curated faction-authentic 10-Platoon Combined-Arms Terrain templates (`0..9` -> hotkeys `1..9, 0`).
/// Every combat Platoon combines core fighters with organic support (Recon/Optics, AA/EW, CV/Supply)
/// tailored to its advantageous terrain so placing a Platoon together forms an airtight fighting group!
pub fn default_platoons_for(faction: u8) -> [PlatoonDef; MAX_PLATOONS] {
    let specs: [(&str, u8); MAX_PLATOONS] = match faction % (NUM_LAUNCH_FACTIONS as u8) {
        FACTION_FERRUM => [
            ("1ST SHOCK ARMOR", FORM_WEDGE),
            ("2ND URBAN BREACH", FORM_LINE),
            ("3RD WOODS AMBUSH", FORM_SPREAD),
            ("4TH RIDGE OVERWATCH", FORM_LINE),
            ("5TH FLANK CAVALRY", FORM_WEDGE),
            ("6TH IRON FIREBASE", FORM_SPREAD),
            ("7TH AIR & SAM WING", FORM_WEDGE),
            ("RESERVE PLT 8", FORM_LINE),
            ("RESERVE PLT 9", FORM_WEDGE),
            ("RESERVE PLT 0", FORM_PRESERVE),
        ],
        FACTION_CHIMERA => [
            ("1ST GORGON FIST", FORM_WEDGE),
            ("2ND TERROR URBAN", FORM_LINE),
            ("3RD WOODS STALKERS", FORM_SPREAD),
            ("4TH RIDGE KILLBOX", FORM_LINE),
            ("5TH PHANTOM FLANK", FORM_WEDGE),
            ("6TH TOXIN FIREBASE", FORM_SPREAD),
            ("7TH APEX AIR & SAM", FORM_WEDGE),
            ("RESERVE PLT 8", FORM_LINE),
            ("RESERVE PLT 9", FORM_WEDGE),
            ("RESERVE PLT 0", FORM_PRESERVE),
        ],
        _ => [
            ("1ST ARMOR FIST", FORM_WEDGE),
            ("2ND URBAN ASSAULT", FORM_LINE),
            ("3RD WOODS AMBUSH", FORM_SPREAD),
            ("4TH RIDGE OVERWATCH", FORM_LINE),
            ("5TH RIVER CAVALRY", FORM_WEDGE),
            ("6TH ARTY FIREBASE", FORM_SPREAD),
            ("7TH AIR & IADS WING", FORM_WEDGE),
            ("RESERVE PLT 8", FORM_LINE),
            ("RESERVE PLT 9", FORM_WEDGE),
            ("RESERVE PLT 0", FORM_PRESERVE),
        ],
    };
    std::array::from_fn(|i| PlatoonDef::new(specs[i].0, specs[i].1))
}

/// Smart default Combined-Arms Terrain Platoon assignment (`0..6`) for any unit type.
pub fn default_platoon_for_unit(unit_type: u8) -> u8 {
    if (unit_type as usize) >= NUM_UNIT_TYPES {
        return 0;
    }
    let d = &UNIT_DEFS[unit_type as usize];
    match d.tab {
        TAB_ARM => {
            if d.chassis_kind == CHASSIS_VEH_TD || (d.range_px >= 370 && d.front_armor <= 10) {
                3 // [4] Ridge & Choke Overwatch (KE Tank Destroyers / Standoff AT)
            } else if d.terrain_affinity == AFFINITY_AMP || d.speed_fp >= 440 {
                4 // [5] River & Flank Cavalry
            } else if d.terrain_affinity == AFFINITY_URBAN || d.dmg_family == DMG_THERMOBARIC {
                1 // [2] Urban Assault Support Armor
            } else {
                0 // [1] Highway Armor Breakthrough Fist
            }
        }
        TAB_INF => {
            if matches!(d.special, SpecialKind::Jetpack | SpecialKind::Phase | SpecialKind::Subterranean) {
                4 // [5] Flank Infiltrators & Deep Raiders
            } else if d.target_domain == TARGET_AIR || (d.terrain_affinity == AFFINITY_WOODS && d.dmg_family != DMG_THERMOBARIC) {
                2 // [3] Woodland Treeline Ambush & Optical MANPADS
            } else if d.range_px >= 230 || d.dmg_family == DMG_HEAT_AT || matches!(d.code, "HMG" | "AGS" | "FLSH") {
                3 // [4] Ridge & Strongpoint Overwatch
            } else {
                1 // [2] Urban Assault & Mechanized Line Company
            }
        }
        TAB_REC => {
            if d.is_air {
                6 // [7] Air-Cav Recon UAV Eyes
            } else if d.terrain_affinity == AFFINITY_WOODS || (d.traits & (TRAIT_SNIPER | TRAIT_GSR)) != 0 {
                2 // [3] Woodland Ambush Forward Eyes
            } else {
                4 // [5] Flank Cavalry Recon Scout
            }
        }
        TAB_ART => 5, // [6] Artillery Firebase
        TAB_AA => {
            if d.is_jammer {
                3 // [4] Ridge Overwatch EW Jammer
            } else if d.range_px >= 450 {
                6 // [7] Long-Range IADS SAM Umbrella
            } else if d.terrain_affinity == AFFINITY_WOODS {
                2 // [3] Woodland Ambush Optical SAM
            } else {
                0 // [1] Mobile Flak/Laser AA Escort for 1st Armor Fist!
            }
        }
        TAB_VTL => 6, // [7] Air-Cav Strike & CAP Wing
        TAB_LOG => {
            if d.is_command && d.front_armor >= 8 {
                0 // [1] Armored CMD CV leading 1st Armor Fist!
            } else if d.is_command {
                1 // [2] Urban/Mechanized CMD CV!
            } else if (d.traits & TRAIT_SALVAGE) != 0 {
                0 // [1] Salvage Crane backing 1st Armor Fist!
            } else if d.is_air {
                6 // [7] Air Supply Drone supporting Air-Cav!
            } else {
                5 // [6] Artillery & Logistics Firebase Supply Train!
            }
        }
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeckCard {
    pub unit_type: u8,
    pub vet: u8,            // 0..=3
    pub transport_type: u8, // NO_TRANSPORT (255) or faction transport unit_type
    pub platoon: u8,        // 0..=9 (mapped to hotkeys 1..9, 0) or NO_PLATOON (255)
}

impl DeckCard {
    pub fn new(unit_type: u8, vet: u8, transport_type: u8) -> Self {
        Self {
            unit_type,
            vet: vet.min(3),
            transport_type,
            platoon: default_platoon_for_unit(unit_type),
        }
    }

    pub fn with_platoon(unit_type: u8, vet: u8, transport_type: u8, platoon: u8) -> Self {
        let plt = if (platoon as usize) < MAX_PLATOONS { platoon } else { NO_PLATOON };
        Self { unit_type, vet: vet.min(3), transport_type, platoon: plt }
    }

    /// Total deployable units granted by this card at its selected veterancy.
    pub fn availability(&self) -> u8 {
        if (self.unit_type as usize) >= NUM_UNIT_TYPES {
            return 0;
        }
        UNIT_DEFS[self.unit_type as usize].avail_by_vet[(self.vet as usize).min(3)]
    }

    /// Combined in-match REQ cost (unit + paired transport if any).
    pub fn deploy_cost(&self) -> i32 {
        if (self.unit_type as usize) >= NUM_UNIT_TYPES {
            return 0;
        }
        let base = UNIT_DEFS[self.unit_type as usize].cost;
        if self.transport_type != NO_TRANSPORT && (self.transport_type as usize) < NUM_UNIT_TYPES {
            base + UNIT_DEFS[self.transport_type as usize].cost
        } else {
            base
        }
    }

    pub fn tab(&self) -> u8 {
        if (self.unit_type as usize) >= NUM_UNIT_TYPES {
            0
        } else {
            UNIT_DEFS[self.unit_type as usize].tab
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArmyDeck {
    pub name: String,
    pub faction: u8,
    pub cards: Vec<DeckCard>,
    pub platoons: [PlatoonDef; MAX_PLATOONS],
}

impl ArmyDeck {
    pub fn new(name: impl Into<String>, faction: u8) -> Self {
        let fac = faction.min((NUM_LAUNCH_FACTIONS - 1) as u8);
        Self {
            name: name.into(),
            faction: fac,
            cards: Vec::with_capacity(MAX_DECK_CARDS),
            platoons: default_platoons_for(fac),
        }
    }

    /// All card indices assigned to Regiment Platoon `platoon` (`0..9` or `NO_PLATOON`).
    pub fn platoon_card_indices(&self, platoon: u8) -> Vec<usize> {
        self.cards
            .iter()
            .enumerate()
            .filter(|(_, c)| c.platoon == platoon)
            .map(|(i, _)| i)
            .collect()
    }

    /// Total deploy REQ cost to call 1 unit from every card assigned to `platoon`.
    pub fn platoon_wave_cost(&self, platoon: u8) -> i32 {
        self.cards
            .iter()
            .filter(|c| c.platoon == platoon)
            .map(|c| c.deploy_cost())
            .sum()
    }

    /// Total deployable units summed across all cards assigned to `platoon`.
    pub fn platoon_total_units(&self, platoon: u8) -> u32 {
        self.cards
            .iter()
            .filter(|c| c.platoon == platoon)
            .map(|c| c.availability() as u32)
            .sum()
    }

    /// Cycle Platoon `p`'s default formation (`KEEP -> LINE -> WEDGE -> COLUMN -> SPREAD`).
    pub fn cycle_platoon_formation(&mut self, platoon: u8) {
        let p = (platoon as usize).min(MAX_PLATOONS - 1);
        self.platoons[p].formation = match self.platoons[p].formation {
            FORM_PRESERVE => FORM_LINE,
            FORM_LINE => FORM_WEDGE,
            FORM_WEDGE => FORM_COLUMN,
            FORM_COLUMN => FORM_SPREAD,
            _ => FORM_PRESERVE,
        };
    }

    /// All card indices belonging to a given WARNO tab (`0..7`).
    pub fn tab_card_indices(&self, tab: u8) -> Vec<usize> {
        self.cards
            .iter()
            .enumerate()
            .filter(|(_, c)| c.tab() == tab)
            .map(|(i, _)| i)
            .collect()
    }

    /// Number of slots currently filled in `tab`.
    pub fn tab_count(&self, tab: u8) -> usize {
        self.cards.iter().filter(|c| c.tab() == tab).count()
    }

    /// Escalating AP cost of slot `slot_idx` in `tab` for this deck's faction.
    pub fn slot_cost(&self, tab: u8, slot_idx: usize) -> Option<u8> {
        let meta = &FACTION_META[(self.faction as usize) % FACTION_META.len()];
        let costs = meta.slot_costs[(tab as usize) % NUM_TABS];
        costs.get(slot_idx).copied()
    }

    /// Next AP cost required to add one more card into `tab` (`None` if tab is full!).
    pub fn next_tab_slot_cost(&self, tab: u8) -> Option<u8> {
        self.slot_cost(tab, self.tab_count(tab))
    }

    /// Total Activation Points spent across all 7 tabs.
    pub fn used_ap(&self) -> u8 {
        let mut total = 0u16;
        for tab in 0..NUM_TABS as u8 {
            let cnt = self.tab_count(tab);
            for s in 0..cnt {
                if let Some(c) = self.slot_cost(tab, s) {
                    total += c as u16;
                }
            }
        }
        total.min(255) as u8
    }

    /// How many cards of `unit_type` are currently in this deck.
    pub fn unit_card_count(&self, unit_type: u8) -> u8 {
        self.cards.iter().filter(|c| c.unit_type == unit_type).count() as u8
    }

    /// Total deployable units summed across all cards in the battlegroup.
    pub fn total_units(&self) -> u32 {
        self.cards.iter().map(|c| c.availability() as u32).sum()
    }

    /// Whether the deck includes at least one Command Unit (`CMD`) card.
    pub fn has_command_card(&self) -> bool {
        self.cards.iter().any(|c| {
            (c.unit_type as usize) < NUM_UNIT_TYPES && UNIT_DEFS[c.unit_type as usize].is_command
        })
    }

    /// Lowest legal veterancy (`0..=3`) for `unit_type`.
    pub fn default_vet_for(unit_type: u8) -> u8 {
        if (unit_type as usize) >= NUM_UNIT_TYPES {
            return 1;
        }
        let av = UNIT_DEFS[unit_type as usize].avail_by_vet;
        // Prefer Vet 1 if available, otherwise first non-zero vet tier!
        if av[1] > 0 {
            1
        } else {
            for (v, &cnt) in av.iter().enumerate() {
                if cnt > 0 {
                    return v as u8;
                }
            }
            0
        }
    }

    /// Check whether adding `(unit_type, vet, transport_type)` is legal; returns slot AP cost.
    pub fn can_add_card(&self, unit_type: u8, vet: u8, transport_type: u8) -> Result<u8, &'static str> {
        if (unit_type as usize) >= NUM_UNIT_TYPES {
            return Err("UNKNOWN UNIT TYPE");
        }
        if self.cards.len() >= MAX_DECK_CARDS {
            return Err("DECK CARD LIMIT REACHED");
        }
        let u = &UNIT_DEFS[unit_type as usize];
        if u.faction != self.faction {
            return Err("UNIT BELONGS TO ANOTHER FACTION");
        }
        if self.unit_card_count(unit_type) >= u.max_cards {
            return Err("MAX CARDS FOR THIS UNIT REACHED");
        }
        // Prevent duplicate same-unit cards differing only by transport vehicle (pick unit once & edit its vehicle!)
        if u.can_garrison
            && self
                .cards
                .iter()
                .any(|c| c.unit_type == unit_type && c.transport_type != transport_type)
        {
            return Err("UNIT ALREADY IN DECK - EDIT VEHICLE ON CARD");
        }
        let avail = u.avail_by_vet[(vet as usize).min(3)];
        if avail == 0 {
            return Err("VETERANCY TIER UNAVAILABLE FOR THIS UNIT");
        }
        if transport_type != NO_TRANSPORT {
            if !u.can_garrison {
                return Err("ONLY INFANTRY CAN PAIR WITH A TRANSPORT");
            }
            if !faction_transports(self.faction).contains(&transport_type) {
                return Err("INVALID TRANSPORT FOR THIS FACTION");
            }
        }
        let Some(slot_ap) = self.next_tab_slot_cost(u.tab) else {
            return Err("ALL SLOTS FULL IN THIS TAB");
        };
        if self.used_ap().saturating_add(slot_ap) > MAX_DECK_AP {
            return Err("EXCEEDS 50 ACTIVATION POINTS");
        }
        Ok(slot_ap)
    }

    pub fn add_card(&mut self, unit_type: u8, vet: u8, transport_type: u8) -> Result<(), &'static str> {
        self.can_add_card(unit_type, vet, transport_type)?;
        self.cards.push(DeckCard::new(unit_type, vet, transport_type));
        Ok(())
    }

    pub fn add_card_to_platoon(
        &mut self,
        unit_type: u8,
        vet: u8,
        transport_type: u8,
        platoon: u8,
    ) -> Result<(), &'static str> {
        self.can_add_card(unit_type, vet, transport_type)?;
        self.cards.push(DeckCard::with_platoon(unit_type, vet, transport_type, platoon));
        Ok(())
    }

    pub fn remove_card(&mut self, idx: usize) -> bool {
        if idx < self.cards.len() {
            self.cards.remove(idx);
            true
        } else {
            false
        }
    }

    /// Full battlegroup legality validation before battle launch or saving.
    pub fn validate(&self) -> Result<(), &'static str> {
        if (self.faction as usize) >= NUM_LAUNCH_FACTIONS {
            return Err("UNPLAYABLE FACTION");
        }
        if self.cards.is_empty() {
            return Err("DECK HAS NO CARDS");
        }
        if self.cards.len() > MAX_DECK_CARDS {
            return Err("TOO MANY CARDS IN DECK");
        }
        if self.used_ap() > MAX_DECK_AP {
            return Err("EXCEEDS 50 AP BUDGET");
        }
        if !self.has_command_card() {
            return Err("NEED AT LEAST 1 COMMAND (CMD) CARD");
        }
        let mut unit_counts = [0u8; NUM_UNIT_TYPES];
        let mut tab_counts = [0usize; NUM_TABS];
        for c in &self.cards {
            if (c.unit_type as usize) >= NUM_UNIT_TYPES {
                return Err("INVALID UNIT IN DECK");
            }
            let u = &UNIT_DEFS[c.unit_type as usize];
            if u.faction != self.faction {
                return Err("CROSS-FACTION UNIT IN DECK");
            }
            unit_counts[c.unit_type as usize] += 1;
            if unit_counts[c.unit_type as usize] > u.max_cards {
                return Err("UNIT CARD CAP EXCEEDED");
            }
            if c.availability() == 0 {
                return Err("ZERO AVAILABILITY CARD");
            }
            let t = u.tab as usize;
            tab_counts[t] += 1;
            if tab_counts[t] > FACTION_META[self.faction as usize].slot_costs[t].len() {
                return Err("TAB SLOT CAP EXCEEDED");
            }
        }
        Ok(())
    }

    /// Curated, balanced, battle-ready 48-50 AP Combined-Arms Starter Regiments for all 3 Launch Factions!
    /// Every Starter Regiment is organized into 7 self-contained Combined-Arms Terrain Platoons (`[1]..[7]`):
    ///   [1] Highway Armor Fist (MBTs + Armored CV + Mobile AA + Field Supply/Salvage)
    ///   [2] Urban Assault Coy (CQB/Line Inf in APC/IFVs + Mech CV + Urban Heavy Escort/Flusher)
    ///   [3] Woodland Ambush Cell ([WDS] Stalkers + Forward Sniper/GSR Eyes + ATGM/Close-AT + Optical MANPADS)
    ///   [4] Ridge & Choke Overwatch (KE Tank Destroyers + Standoff ATGM/HMG + EW Jammer/Spotter)
    ///   [5] River & Flank Cavalry ([AMP] Hover/Fast Cav + Deep Infiltrators + Fast Scout)
    ///   [6] Artillery & Logistics Firebase (Indirect Arty/Mortar/MLRS + Heavy Depot Supply)
    ///   [7] Air-Cav & IADS Strike Wing (Gunships/SEAD/CAP + Recon UAV + Long-Range SAMs)
    pub fn starter_deck(faction: u8) -> Self {
        let mut d = match faction % (NUM_LAUNCH_FACTIONS as u8) {
            FACTION_AEGIS => {
                let mut deck = ArmyDeck::new("PAX-0 COMBINED", FACTION_AEGIS);
                let picks: [(u8, u8, u8, u8); 29] = [
                    // [1] 1ST ARMOR FIST (Highway Open Breakthrough + Organic AA, CV & Supply)
                    (11, 1, NO_TRANSPORT, 0),  // Warden Armored CMD Mech
                    (101, 1, NO_TRANSPORT, 0), // Centurion-II Workhorse MBT
                    (19, 1, NO_TRANSPORT, 0),  // Paladin Heavy Rail-Tank
                    (27, 1, NO_TRANSPORT, 0),  // Halcyon 35mm Flak AA Escort
                    (9, 0, NO_TRANSPORT, 0),   // Mule-6 Field Supply
                    // [2] 2ND URBAN ASSAULT (City Anchor + Mechanized CV + Cheap On-Foot Breachers for APC Shuttle!)
                    (8, 1, 10, 1),             // Praetor CMD CV + Bulwark APC (cap 2 shuttle!)
                    (0, 1, NO_TRANSPORT, 1),   // Enforcer Breachers (40 REQ on-foot urban CQB!)
                    (95, 1, 6, 1),             // Valkyr Grenadiers + Razorback IFV
                    (7, 1, NO_TRANSPORT, 1),   // Vanguard Strider Heavy Escort
                    // [3] 3RD WOODS AMBUSH (True DEPLOY_RECON Treeline Jaegers + Recon + Optical AA)
                    (94, 1, NO_TRANSPORT, 2),  // Sylvan Jaegers [WDS] (48 REQ DEPLOY_RECON!)
                    (3, 1, NO_TRANSPORT, 2),   // Eidolon Snipers (Treeline Optics!)
                    (18, 2, NO_TRANSPORT, 2),  // Specter Commandos (Forward Stealth!)
                    (96, 1, NO_TRANSPORT, 2),  // Lance MANPADS (SEAD-Immune Treeline AA!)
                    // [4] 4TH RIDGE OVERWATCH (High-Ground & Bridge Crossfire + Organic EW!)
                    (22, 1, NO_TRANSPORT, 3),  // Javelin KE-22 Rail-TD
                    (14, 1, NO_TRANSPORT, 3),  // Sentinel Heavy ATGM
                    (5, 1, NO_TRANSPORT, 3),   // Siren EW Jammer
                    // [5] 5TH RIVER CAVALRY (Amphibious Flank & Deep Infiltration + Organic Recon-Tank!)
                    (20, 1, NO_TRANSPORT, 4),  // Lancer Hover-Tank [AMP]
                    (99, 1, NO_TRANSPORT, 4),  // Dragoon 90mm Recon-Tank (Flank Eyes!)
                    (1, 1, NO_TRANSPORT, 4),   // Seraph Jumpers
                    (2, 2, NO_TRANSPORT, 4),   // Null-Sec Phase
                    // [6] 6TH ARTY FIREBASE (Rear Fire Support + Heavy Depot Supply!)
                    (12, 0, NO_TRANSPORT, 5),  // Aegis Heavy Hauler Depot
                    (23, 0, NO_TRANSPORT, 5),  // Whisper 81mm Mortar
                    (24, 0, NO_TRANSPORT, 5),  // Verdict 155mm SPH
                    (25, 0, NO_TRANSPORT, 5),  // Shroud Smoke Projector
                    (103, 0, NO_TRANSPORT, 5), // Arrowhead GMLRS Precision Rockets
                    // [7] 7TH AIR & IADS WING (Gunship + SEAD + Recon UAV + Long-Range SAM!)
                    (4, 1, NO_TRANSPORT, 6),   // Kestrel Recon UAV
                    (104, 1, NO_TRANSPORT, 6), // Patriot-L 510px Radar SAM
                    (29, 1, NO_TRANSPORT, 6),  // Valkyrie Gunship
                    (30, 1, NO_TRANSPORT, 6),  // Peregrine SEAD Drone
                ];
                for (ut, vet, trn, plt) in picks {
                    let _ = deck.add_card_to_platoon(ut, vet, trn, plt);
                }
                deck
            }
            FACTION_FERRUM => {
                let mut deck = ArmyDeck::new("79TH FOUNDRY COMBINED", FACTION_FERRUM);
                let picks: [(u8, u8, u8, u8); 29] = [
                    // [1] 1ST SHOCK ARMOR (Highway ERA Fist + Armored CV + Flak AA + Salvage Crane!)
                    (32, 1, NO_TRANSPORT, 0),  // Foundry CMD Tank
                    (49, 1, NO_TRANSPORT, 0),  // Crusher-72 MBT
                    (50, 1, NO_TRANSPORT, 0),  // Moloch-80U ERA
                    (58, 0, NO_TRANSPORT, 0),  // Shredder Quad-23 Flak Escort
                    (34, 0, NO_TRANSPORT, 0),  // Reclaimer Salvage Crane
                    // [2] 2ND URBAN BREACH (Cheap 25-REQ On-Foot Husk Swarms + Box-Hauler Shuttle + Boar-2 IFV!)
                    (31, 1, NO_TRANSPORT, 1),  // Foreman CMD Track
                    (35, 0, NO_TRANSPORT, 1),  // Rivet-Husk Swarm (25 REQ on-foot mass for APC shuttle!)
                    (36, 1, 42, 1),            // Overseer MP-Node + Box-Hauler APC (cap 2 shuttle!)
                    (37, 1, 43, 1),            // Slag-Cutters + Boar-2 IFV
                    (116, 1, NO_TRANSPORT, 1), // Terminator BMPT Urban Escort
                    // [3] 3RD WOODS AMBUSH (Treeline VDV + Seismic GSR + Hammer AT + Optical MANPADS!)
                    (109, 1, NO_TRANSPORT, 2), // Desant Shock-VDV [WDS]
                    (48, 0, NO_TRANSPORT, 2),  // Hound Seismic GSR [WDS]
                    (39, 0, NO_TRANSPORT, 2),  // Hammer AT-Crew [WDS]
                    (111, 1, NO_TRANSPORT, 2), // Sting MANPADS Optical AA
                    // [4] 4TH RIDGE OVERWATCH (415px Shturm ATGM + Spotter Eyes + Heavy Walker Anchor!)
                    (115, 1, NO_TRANSPORT, 3), // Viper-AT Shturm 415px ATGM
                    (46, 0, NO_TRANSPORT, 3),  // Bore-Sight Spotter
                    (51, 1, NO_TRANSPORT, 3),  // Goliath Quad Siege Walker
                    // [5] 5TH FLANK CAVALRY (Mole Subterranean Thermobaric + Fast Scout Car + Moth UAV!)
                    (38, 1, 44, 4),            // Furnace Thermobaric + Mole Drill-APC
                    (47, 0, NO_TRANSPORT, 4),  // Jackal Scout Car
                    (45, 0, NO_TRANSPORT, 4),  // Moth Survey Drone (Flank Eyes!)
                    // [6] 6TH IRON FIREBASE (Rear Arty Train + Supply Rig!)
                    (33, 0, NO_TRANSPORT, 5),  // Hopper Supply Rig
                    (54, 0, NO_TRANSPORT, 5),  // Sledge 120mm Mortar
                    (55, 0, NO_TRANSPORT, 5),  // Vulcan 152mm SPH
                    (56, 0, NO_TRANSPORT, 5),  // Brimstone 220mm MLRS
                    (57, 0, NO_TRANSPORT, 5),  // Smelter TOS Thermobaric
                    // [7] 7TH AIR & SAM WING (Layered Radar/Optical SAM + CAS/SEAD!)
                    (59, 1, NO_TRANSPORT, 6),  // Pike Radar SAM
                    (118, 1, NO_TRANSPORT, 6), // Arrow-10 Optical SAM
                    (61, 1, NO_TRANSPORT, 6),  // Wasp Assault Gunship
                    (120, 1, NO_TRANSPORT, 6), // Ironclad SEAD-Rook
                ];
                for (ut, vet, trn, plt) in picks {
                    let _ = deck.add_card_to_platoon(ut, vet, trn, plt);
                }
                deck
            }
            _ => {
                let mut deck = ArmyDeck::new("VELVET NULL COMBINED", FACTION_CHIMERA);
                let picks: [(u8, u8, u8, u8); 29] = [
                    // [1] 1ST GORGON FIST (Heavy Obsidian Rail-Mechs + Spider CV + Laser AA!)
                    (63, 1, NO_TRANSPORT, 0),  // Sovereign Spider CMD
                    (131, 1, NO_TRANSPORT, 0), // Gorgon Heavy Rail-Mech
                    (80, 1, NO_TRANSPORT, 0),  // Mantis-Prime Strider
                    (87, 1, NO_TRANSPORT, 0),  // Basilisk Laser AA Escort
                    // [2] 2ND TERROR URBAN (Heavy Chitin Carapace + Banshee + Viper Toxin + Stealth CV!)
                    (62, 1, NO_TRANSPORT, 1),  // Wraith Stealth CMD Bike
                    (124, 1, 128, 1),          // Chitin-Guard + Carapace Heavy-APC
                    (67, 1, 73, 1),            // Banshee Psy-Squad + Fang Buggy
                    (69, 1, 74, 1),            // Viper Neuro-Toxin + Shade Hover-IFV
                    // [3] 3RD WOODS STALKERS (True DEPLOY_RECON On-Foot Husks + Widow + GSR + Kraken + Needle!)
                    (66, 1, NO_TRANSPORT, 2),  // Replicant Husks [WDS] (45 REQ DEPLOY_RECON on-foot!)
                    (76, 2, NO_TRANSPORT, 2),  // Widow CV-Assassin [WDS]
                    (77, 1, NO_TRANSPORT, 2),  // Spider-Eye GSR [WDS]
                    (126, 1, NO_TRANSPORT, 2), // Kraken ERA-Piercing Close-AT [WDS]
                    (86, 1, NO_TRANSPORT, 2),  // Needle Ambush-SAM [WDS]
                    // [4] 4TH RIDGE KILLBOX (KE-23 Stalker TD + Razor Stealth ATGM + Phantom Eyes!)
                    (79, 1, NO_TRANSPORT, 3),  // Stalker Tri-Leg KE-23 TD
                    (70, 1, NO_TRANSPORT, 3),  // Razor Stealth ATGM
                    (78, 2, NO_TRANSPORT, 3),  // Phantom Saboteurs
                    // [5] 5TH PHANTOM FLANK (Hydra Hover-MBT + Phase Stalkers + Harpy + Owl UAV!)
                    (132, 1, NO_TRANSPORT, 4), // Hydra Twin-Rail Hover-MBT [AMP]
                    (68, 2, NO_TRANSPORT, 4),  // Mantis Phase-Stalkers
                    (71, 1, NO_TRANSPORT, 4),  // Harpy Jump-Raiders
                    (75, 1, NO_TRANSPORT, 4),  // Owl Whisper-Drone UAV (Flank Eyes!)
                    // [6] 6TH TOXIN FIREBASE (Reaper 155 SPH + Toxin Arty + Mortar + Supply Skiff!)
                    (64, 0, NO_TRANSPORT, 5),  // Siphon Supply Skiff
                    (83, 0, NO_TRANSPORT, 5),  // Stinger Mortar Buggy
                    (84, 0, NO_TRANSPORT, 5),  // Venom Toxin Arty
                    (133, 0, NO_TRANSPORT, 5), // Reaper 155mm Rail-SPH
                    // [7] 7TH APEX AIR & SAM (Medusa SAM + Parasite Drop + Nightjar/Raven/SEAD!)
                    (65, 0, NO_TRANSPORT, 6),  // Parasite Air-Supply Drone
                    (134, 1, NO_TRANSPORT, 6), // Medusa 500px Radar-SAM
                    (89, 1, NO_TRANSPORT, 6),  // Nightjar Stealth VTOL
                    (135, 1, NO_TRANSPORT, 6), // Raven Stealth CAP Interceptor
                    (91, 1, NO_TRANSPORT, 6),  // Harbinger SEAD-EW
                ];
                for (ut, vet, trn, plt) in picks {
                    let _ = deck.add_card_to_platoon(ut, vet, trn, plt);
                }
                deck
            }
        };
        d.cards.truncate(MAX_DECK_CARDS);
        d
    }

    /// Build a curated Regiment from explicit `(unit_type, vet, transport_type, platoon)` picks.
    fn build_regiment(name: &str, faction: u8, picks: &[(u8, u8, u8, u8)]) -> Self {
        let mut deck = ArmyDeck::new(name, faction);
        for &(ut, vet, trn, plt) in picks {
            let _ = deck.add_card_to_platoon(ut, vet, trn, plt);
        }
        deck.cards.truncate(MAX_DECK_CARDS);
        deck
    }

    /// Build a curated Regiment with 7 bespoke named tactical Platoons (`[1]..[7]`) & default Formations!
    fn build_regiment_with_platoons(
        name: &str,
        faction: u8,
        platoon_specs: &[(&str, u8); 7],
        picks: &[(u8, u8, u8, u8)],
    ) -> Self {
        let mut deck = Self::build_regiment(name, faction, picks);
        for (i, &(pname, form)) in platoon_specs.iter().enumerate() {
            deck.platoons[i] = PlatoonDef::new(pname, form);
        }
        deck
    }

    /// Evolutionary Official Combined-Arms Regiments per Launch Faction (Gen 1–8 -> 18/faction = 54 total!).
    /// - Batch 1 (Gen 1, indices `0..=2`): Foundational Combined-Arms Terrain Doctrines
    /// - Batch 2 (Gen 2, indices `3..=5`): Empirically forged to counter the strongest Gen 1 Meta!
    /// - Batch 3 (Gen 3, indices `6..=8`): Empirically forged to counter the strongest Gen 2 Meta!
    /// - Batch 4 (Gen 4, indices `9..=11`): Empirically forged to counter the strongest Gen 3 Meta!
    pub fn faction_regiments(faction: u8) -> Vec<Self> {
        let fac = faction % (NUM_LAUNCH_FACTIONS as u8);
        let mut list = Vec::with_capacity(OFFICIAL_REGIMENTS_PER_FACTION);
        list.push(Self::starter_deck(fac));
        match fac {
            FACTION_AEGIS => {
                // GEN 1 #2: 1ST PALADIN SPEARHEAD (48/50 AP | SPEARHEAD Highway Armor Fist + Organic Flak/GSR/Urban | 14 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "1ST PALADIN SPEARHEAD",
                    FACTION_AEGIS,
                    &[
                        ("PALADIN HWY FIST", FORM_WEDGE),
                        ("STRIKER URBAN COY", FORM_LINE),
                        ("JAEGER WOODS CELL", FORM_SPREAD),
                        ("JAVELIN RIDGE OVW", FORM_LINE),
                        ("LANCER FLANK CAV", FORM_WEDGE),
                        ("GMLRS & SMOKE HQ", FORM_SPREAD),
                        ("KESTREL AIR & SAM", FORM_WEDGE),
                    ],
                    &[
                        // [1] Highway Armor Fist: Paladin + Centurion-II + Warden CV + Halcyon Flak + Argus GSR + Mule Supply
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (7, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (17, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Praetor CV + Breachers/Striker + Grenadiers/Razorback + Pacifiers/Razorback
                        (8, 1, NO_TRANSPORT, 1), (0, 1, 98, 1), (95, 1, 6, 1), (16, 1, 6, 1),
                        // [3] Woodland Ambush: 2x FWD Sylvan Jaegers + Specter Commandos + Lance MANPADS + Crawler-Mech [WDS]
                        (94, 1, NO_TRANSPORT, 2), (94, 1, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2), (102, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Javelin KE-22 TD + Sentinel ATGM + Siren EW
                        (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3),
                        // [5] River Cavalry: Justicar Recon-CV + Lancer Hover-Tank + Dragoon Recon-Tank
                        (92, 0, NO_TRANSPORT, 4), (20, 1, NO_TRANSPORT, 4), (99, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Heavy Hauler + Mortar + Smoke + GMLRS
                        (12, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5), (103, 0, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Oracle UAV + Patriot-L + Optical SAM + Valkyrie + SEAD
                        (100, 1, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (28, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 1 #3: 4TH SYLVAN CITADEL (48/50 AP | WOODS-STALK & URBAN-FORT Combined Strongpoints | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "4TH SYLVAN CITADEL",
                    FACTION_AEGIS,
                    &[
                        ("CRAWLER & MBT FIST", FORM_WEDGE),
                        ("CITADEL URBAN COY", FORM_LINE),
                        ("SYLVAN WOODS CELL", FORM_SPREAD),
                        ("SENTINEL RIDGE BOX", FORM_LINE),
                        ("DRAGOON FLANK CAV", FORM_WEDGE),
                        ("VERDICT SIEGE HQ", FORM_SPREAD),
                        ("PATRIOT & CAS WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Support Fist: Warden CV + Centurion-II + Paladin + Halcyon Flak
                        (11, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0),
                        // [2] Urban Strongpoint: Praetor CV/APC + Breachers/Striker + Grenadiers/IFV + Bastion Siege-Mech + Mule
                        (8, 1, 10, 1), (0, 1, 98, 1), (95, 1, 6, 1), (21, 1, NO_TRANSPORT, 1), (9, 0, NO_TRANSPORT, 1),
                        // [3] Woodland Killbox: 2x Jaegers/APC + Solaris Plasma/Striker + Eidolon Sniper + Specter + Lance MANPADS + Crawler-Mech
                        (94, 1, 10, 2), (97, 1, 98, 2), (3, 1, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2), (102, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Crossfire: Javelin KE-22 TD + Sentinel ATGM + Arbiter HMG + Siren EW
                        (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (15, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Dragoon Recon-Tank + Seraph Jumpers
                        (99, 1, NO_TRANSPORT, 4), (1, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Heavy Hauler + Mortar + Verdict 155 + Smoke + GMLRS
                        (12, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (24, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5), (103, 0, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Oracle UAV + Optical SAM + Patriot-L + Seraphim CAS
                        (100, 1, NO_TRANSPORT, 6), (28, 1, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (105, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 2 COUNTERS (Forged against Gen 1 Kings: 3RD MOLOCH, 11TH HUSK, 4TH SYLVAN CITADEL) ===
                // GEN 2 #4: IRON-BREAKER KE-AT (48/50 AP | Anti-Moloch ERA-Piercing 2x Javelin KE-22 + 2x Centurion-II | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "IRON-BREAKER KE-AT",
                    FACTION_AEGIS,
                    &[
                        ("SABOT HWY FIST", FORM_WEDGE),
                        ("STRIKER URBAN COY", FORM_LINE),
                        ("PHASE WOODS KILL", FORM_SPREAD),
                        ("RAIL-TD RIDGE BOX", FORM_LINE),
                        ("LANCER FLANK CAV", FORM_WEDGE),
                        ("SMOKE & GMLRS HQ", FORM_SPREAD),
                        ("VALKYRIE & SEAD", FORM_WEDGE),
                    ],
                    &[
                        // [1] Sabot Armor Fist: Warden CV + Paladin + 2x Centurion-II + Halcyon Flak + Mule Supply
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Breachers/Striker + Grenadiers/Razorback
                        (0, 1, 98, 1), (95, 1, 6, 1),
                        // [3] Woods Ambush: FWD Sylvan Jaegers + Null-Sec Phase EMP + Specter Commandos + Lance MANPADS
                        (94, 1, NO_TRANSPORT, 2), (2, 2, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2),
                        // [4] Ridge KE-22 Killbox: 2x Javelin KE-22 TD + Sentinel ATGM + Argus GSR + Optical SAM
                        (22, 1, NO_TRANSPORT, 3), (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (17, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        // [5] River Cav: Justicar Recon-CV + Lancer Hover-Tank + Dragoon Recon-Tank
                        (92, 0, NO_TRANSPORT, 4), (20, 1, NO_TRANSPORT, 4), (99, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Heavy Hauler + Mortar + Smoke + GMLRS
                        (12, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5), (103, 0, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Oracle UAV + Patriot-L + Valkyrie Gunship + Peregrine SEAD + Falcon CAP
                        (100, 1, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 2 #5: 7TH KESTREL AIR-CAV (48/50 AP | AIR-CAV 3-VTOL Strike + Pelican Air-Sup + Fast Recon | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "7TH KESTREL AIR-CAV",
                    FACTION_AEGIS,
                    &[
                        ("PALADIN HWY FIST", FORM_WEDGE),
                        ("CRAWLER URBAN COY", FORM_LINE),
                        ("SPECTER WOODS NET", FORM_SPREAD),
                        ("JAVELIN RIDGE OVW", FORM_LINE),
                        ("SERAPH FLANK CAV", FORM_WEDGE),
                        ("SMOKE & MORTAR HQ", FORM_SPREAD),
                        ("KESTREL AIR WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Warden CV + Paladin + Centurion-II + Halcyon Flak + Dragoon Eyes
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (99, 1, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Grenadiers/Razorback + Crawler-Mech + Jaegers/APC
                        (95, 1, 6, 1), (102, 1, NO_TRANSPORT, 1), (94, 1, 10, 1),
                        // [3] Woodland Eyes: Eidolon Sniper + Specter Commandos + Lance MANPADS
                        (3, 1, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Javelin KE-22 TD + Sentinel ATGM + Siren EW + Optical SAM
                        (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Justicar Recon-CV + Lancer Hover-Tank + Seraph Jumpers + Null-Sec Phase
                        (92, 0, NO_TRANSPORT, 4), (20, 1, NO_TRANSPORT, 4), (1, 1, NO_TRANSPORT, 4), (2, 2, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Heavy Hauler + Whisper Mortar + Shroud Smoke
                        (12, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5),
                        // [7] Full Air-Cav Strike Wing: Pelican Air-Sup + Kestrel UAV + Oracle UAV + Patriot-L + Valkyrie + Seraphim CAS + Falcon CAP
                        (93, 0, NO_TRANSPORT, 6), (4, 1, NO_TRANSPORT, 6), (100, 1, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6), (105, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 2 #6: SIEGE-CRACKER ARTY (50/50 AP | SIEGE-PREP 4-Arty Counter-Battery + Plasma/Bastion Breach | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "SIEGE-CRACKER ARTY",
                    FACTION_AEGIS,
                    &[
                        ("BREACH ARMOR FIST", FORM_WEDGE),
                        ("PLASMA URBAN ASSAULT", FORM_LINE),
                        ("JAEGER WOODS SCREEN", FORM_SPREAD),
                        ("JAVELIN RIDGE OVW", FORM_LINE),
                        ("DRAGOON FLANK CAV", FORM_WEDGE),
                        ("VERDICT CB FIREBASE", FORM_SPREAD),
                        ("CAS & SEAD WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Breach Armor: Warden CV + Paladin + Centurion-II + Halcyon Flak + Mule Supply
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 0),
                        // [2] Urban Breachers: Breachers/Striker + Solaris Plasma/Striker + Pacifiers/IFV + Bastion Siege-Mech + Crawler-Mech
                        (0, 1, 98, 1), (97, 1, 98, 1), (16, 1, 6, 1), (21, 1, NO_TRANSPORT, 1), (102, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Screen: FWD Sylvan Jaegers + Eidolon Sniper + Specter Commandos + Lance MANPADS
                        (94, 1, NO_TRANSPORT, 2), (3, 1, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Javelin KE-22 TD + Sentinel ATGM + Siren EW + Optical SAM
                        (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Justicar Recon-CV + Dragoon Recon-Tank
                        (92, 0, NO_TRANSPORT, 4), (99, 1, NO_TRANSPORT, 4),
                        // [6] 4-Arty Siege & CB Firebase: Heavy Hauler + Verdict 155 + Lance CB + GMLRS + Smoke + Oracle UAV
                        (12, 0, NO_TRANSPORT, 5), (24, 0, NO_TRANSPORT, 5), (26, 0, NO_TRANSPORT, 5), (103, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5), (100, 1, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Patriot-L + Seraphim CAS + Peregrine SEAD + Falcon CAP
                        (104, 1, NO_TRANSPORT, 6), (105, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 3 COUNTERS (Forged against Gen 2 Kings: IRON-BREAKER KE-AT, FORGE-BREAKER SIEGE, 24TH VDV AIR-RAID, APEX NIGHTJAR) ===
                // GEN 3 #7: SKY-SHIELD IADS (48/50 AP | Anti-Air-Cav 4-Layer IADS + 2x Falcon CAP + 2x Centurion-II | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "SKY-SHIELD IADS",
                    FACTION_AEGIS,
                    &[
                        ("AEGIS HWY FIST", FORM_WEDGE),
                        ("STRIKER URBAN GUARD", FORM_LINE),
                        ("MANPADS WOODS NET", FORM_SPREAD),
                        ("JAVELIN RIDGE OVW", FORM_LINE),
                        ("DRAGOON FLANK CAV", FORM_WEDGE),
                        ("GMLRS & MORTAR HQ", FORM_SPREAD),
                        ("PATRIOT & FALCON", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Warden CV + Paladin + 2x Centurion-II + Halcyon Flak + Mule Supply
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 0),
                        // [2] Urban Guard: Breachers/Striker + Grenadiers/Razorback + Crawler-Mech
                        (0, 1, 98, 1), (95, 1, 6, 1), (102, 1, NO_TRANSPORT, 1),
                        // [3] Woodland AA Ambush: FWD Sylvan Jaegers + 2x Lance MANPADS + Specter Commandos + Argus GSR
                        (94, 1, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (17, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Javelin KE-22 TD + Sentinel ATGM + Optical SAM + Siren EW
                        (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Justicar Recon-CV + Dragoon Recon-Tank
                        (92, 0, NO_TRANSPORT, 4), (99, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Heavy Hauler + Whisper Mortar + Arrowhead GMLRS
                        (12, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (103, 0, NO_TRANSPORT, 5),
                        // [7] Air Superiority & IADS: Oracle UAV + Patriot-L + Optical SAM + 2x Falcon CAP + Peregrine SEAD
                        (100, 1, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (28, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 3 #8: SYLVAN REAPER WOODS (48/50 AP | Anti-KE-AT & Anti-Siege Canopy Crawlers + 2x Jaegers + Plasma | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "SYLVAN REAPER WOODS",
                    FACTION_AEGIS,
                    &[
                        ("CANOPY ARMOR FIST", FORM_WEDGE),
                        ("PLASMA URBAN COY", FORM_LINE),
                        ("REAPER WOODS PACK", FORM_SPREAD),
                        ("HMG & ATGM RIDGE", FORM_LINE),
                        ("DRAGOON FLANK CAV", FORM_WEDGE),
                        ("FOREST MORTARS HQ", FORM_SPREAD),
                        ("SERAPHIM CAS WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Canopy Armor: Warden CV + Paladin + Centurion-II + Crawler-Mech + Halcyon Flak + Mule Supply
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (102, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Praetor FWD CV + Grenadiers/Razorback + Solaris Plasma/Striker + Crawler-Mech
                        (8, 1, NO_TRANSPORT, 1), (95, 1, 6, 1), (97, 1, 98, 1), (102, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Killbox: 2x FWD Sylvan Jaegers + Argus GSR + Specter Commandos + Lance MANPADS
                        (94, 1, NO_TRANSPORT, 2), (94, 1, NO_TRANSPORT, 2), (17, 0, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Crossfire: Javelin KE-22 TD + Sentinel ATGM + Optical SAM
                        (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Justicar Recon-CV + Dragoon Recon-Tank
                        (92, 0, NO_TRANSPORT, 4), (99, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Pelican Air-Sup + Whisper Mortar + Verdict 155 + Shroud Smoke + Oracle UAV
                        (93, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (24, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5), (100, 1, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Patriot-L + Seraphim CAS + Valkyrie Gunship + Falcon CAP
                        (104, 1, NO_TRANSPORT, 6), (105, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 3 #9: LANCER BLITZ-CAV (48/50 AP | Anti-203mm Siege High-Speed 2x Lancer Hover + Phase + Counter-Battery | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "LANCER BLITZ-CAV",
                    FACTION_AEGIS,
                    &[
                        ("PALADIN HWY FIST", FORM_WEDGE),
                        ("STRIKER URBAN COY", FORM_LINE),
                        ("JAEGER WOODS CELL", FORM_SPREAD),
                        ("JAVELIN RIDGE OVW", FORM_LINE),
                        ("LANCER HOVER RAID", FORM_WEDGE),
                        ("LANCE CB FIREBASE", FORM_SPREAD),
                        ("VALKYRIE AIR WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Warden CV + Paladin + Centurion-II + Halcyon Flak
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Praetor FWD CV + Breachers/Striker + Grenadiers/Razorback
                        (8, 1, NO_TRANSPORT, 1), (0, 1, 98, 1), (95, 1, 6, 1),
                        // [3] Woods Ambush: FWD Sylvan Jaegers + Specter Commandos + Lance MANPADS + Argus GSR
                        (94, 1, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2), (17, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Javelin KE-22 TD + Sentinel ATGM + Siren EW + Optical SAM
                        (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        // [5] High-Speed Amphib Flank Raid: Justicar Recon-CV + 2x Lancer Hover-Tank + Dragoon Recon-Tank + Seraph Jumpers + Null-Sec Phase
                        (92, 0, NO_TRANSPORT, 4), (20, 1, NO_TRANSPORT, 4), (20, 1, NO_TRANSPORT, 4), (99, 1, NO_TRANSPORT, 4), (1, 1, NO_TRANSPORT, 4), (2, 2, NO_TRANSPORT, 4),
                        // [6] Counter-Battery Firebase: Heavy Hauler + Lance Counter-Battery + Whisper Mortar + Shroud Smoke + Oracle UAV
                        (12, 0, NO_TRANSPORT, 5), (26, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5), (100, 1, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Patriot-L + Valkyrie Gunship + Falcon CAP + Peregrine SEAD
                        (104, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 4 APEX COUNTERS (Forged against Gen 3 Bosses: SKY-IRON FLAK WALL 80%, VDV STORM BLITZ 77%, FORGE-BREAKER 72%!) ===
                // GEN 4 #10: AEGIS TITAN-BREAKER (49/50 AP | Anti-Sky-Iron & Goliath Zero-Air-Feed 6-ARM + KE-22 + Counter-Battery | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "AEGIS TITAN-BREAKER",
                    FACTION_AEGIS,
                    &[
                        ("TITAN HWY FIST", FORM_WEDGE),
                        ("PLASMA URBAN BREACH", FORM_LINE),
                        ("JAEGER WOODS CELL", FORM_SPREAD),
                        ("KE-22 RIDGE KILLBOX", FORM_LINE),
                        ("DRAGOON FLANK CAV", FORM_WEDGE),
                        ("LANCE CB FIREBASE", FORM_SPREAD),
                        ("SEAD & CAP UMBRELLA", FORM_WEDGE),
                    ],
                    &[
                        // [1] Heavy Steel Fist: Warden CV + Paladin + Centurion-II + Vanguard Strider + Halcyon Flak + Mule Supply
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (7, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 0),
                        // [2] Urban Breach: Praetor CV + Breachers/Striker + Solaris Plasma/Striker + Grenadiers/Razorback
                        (8, 1, NO_TRANSPORT, 1), (0, 1, 98, 1), (97, 1, 98, 1), (95, 1, 6, 1),
                        // [3] Woodland Ambush: FWD Sylvan Jaegers + Crawler-Mech + Specter Commandos + Lance MANPADS + Argus GSR
                        (94, 1, NO_TRANSPORT, 2), (102, 1, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2), (17, 1, NO_TRANSPORT, 2),
                        // [4] Ridge KE-22 Killbox: 2x Javelin KE-22 TD + Sentinel ATGM + Optical SAM
                        (22, 1, NO_TRANSPORT, 3), (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Justicar Recon-CV + Dragoon Recon-Tank + Null-Sec Phase EMP
                        (92, 0, NO_TRANSPORT, 4), (99, 1, NO_TRANSPORT, 4), (2, 2, NO_TRANSPORT, 4),
                        // [6] Counter-Battery Firebase: Heavy Hauler + Lance CB + Whisper Mortar + Oracle UAV
                        (12, 0, NO_TRANSPORT, 5), (26, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (100, 1, NO_TRANSPORT, 5),
                        // [7] Zero-Feed Air Umbrella: Patriot-L + Peregrine SEAD (snipes Pike!) + Falcon CAP
                        (104, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 4 #11: VERDICT COUNTER-BATT (49/50 AP | SIEGE-PREP Anti-Forge-Breaker 4-Arty CB + Optical IADS + Heavy Armor | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "VERDICT COUNTER-BATT",
                    FACTION_AEGIS,
                    &[
                        ("PALADIN HWY GUARD", FORM_WEDGE),
                        ("STRIKER URBAN WALL", FORM_LINE),
                        ("JAEGER WOODS NET", FORM_SPREAD),
                        ("HMG & TD RIDGE BOX", FORM_LINE),
                        ("DRAGOON FLANK CAV", FORM_WEDGE),
                        ("VERDICT CB BATTERY", FORM_SPREAD),
                        ("OPTICAL SAM & SEAD", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Warden CV + Paladin + Centurion-II + Crawler-Mech + Halcyon Flak + Mule Supply
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (102, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Praetor CV/APC + Breachers/Striker + Grenadiers/Razorback
                        (8, 1, 10, 1), (0, 1, 98, 1), (95, 1, 6, 1),
                        // [3] Woodland Screen: Jaegers/APC + Eidolon Sniper + Specter + Lance MANPADS + Argus GSR
                        (94, 1, 10, 2), (3, 1, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2), (17, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Crossfire: 2x Javelin KE-22 TD + Arbiter HMG + Sentinel ATGM + Siren EW
                        (22, 1, NO_TRANSPORT, 3), (22, 1, NO_TRANSPORT, 3), (15, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Dragoon Recon-Tank
                        (99, 1, NO_TRANSPORT, 4),
                        // [6] Full 4-Arty Precision CB Firebase: Heavy Hauler + Lance CB + Verdict 155 + GMLRS + Whisper Mortar + Oracle UAV
                        (12, 0, NO_TRANSPORT, 5), (26, 0, NO_TRANSPORT, 5), (24, 0, NO_TRANSPORT, 5), (103, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (100, 1, NO_TRANSPORT, 5),
                        // [7] Layered SAM & Counter-Air: Patriot-L + Optical SAM + Peregrine SEAD + Falcon CAP
                        (104, 1, NO_TRANSPORT, 6), (28, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 4 #12: VANGUARD STORM-WALL (49/50 AP | SPEARHEAD Anti-VDV-Blitz & Anti-Husk 6/6 Heavy Steel + HMG/Plasma/Mortar | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "VANGUARD STORM-WALL",
                    FACTION_AEGIS,
                    &[
                        ("VANGUARD STEEL FIST", FORM_WEDGE),
                        ("BASTION URBAN WALL", FORM_LINE),
                        ("JAEGER WOODS TRAP", FORM_SPREAD),
                        ("HMG & TD OVERWATCH", FORM_LINE),
                        ("LANCER FLANK CAV", FORM_WEDGE),
                        ("MORTAR & SMOKE HQ", FORM_SPREAD),
                        ("IADS & CAP WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] 6/6 Steel Wall Core: Warden CV + Paladin + 2x Centurion-II + Vanguard Strider + Halcyon Flak + Mule Supply
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (7, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 0),
                        // [2] Urban Grinder: Praetor CV/APC + Breachers/Striker + Solaris Plasma/Striker + Grenadiers/Razorback + Bastion Siege-Mech + Crawler-Mech
                        (8, 1, 10, 1), (0, 1, 98, 1), (97, 1, 98, 1), (95, 1, 6, 1), (21, 1, NO_TRANSPORT, 1), (102, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Ambush: Jaegers/APC + Eidolon Sniper + Lance MANPADS + Argus GSR
                        (94, 1, 10, 2), (3, 1, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2), (17, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Crossfire: Arbiter HMG + Sentinel ATGM + Siren EW + Optical SAM
                        (15, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Dragoon Recon-Tank
                        (99, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Heavy Hauler + Whisper Mortar + Shroud Smoke + Verdict 155 + Oracle UAV
                        (12, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5), (24, 0, NO_TRANSPORT, 5), (100, 1, NO_TRANSPORT, 5),
                        // [7] Air Denial: Patriot-L + Falcon CAP + Peregrine SEAD
                        (104, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 5–8 META-BREAKERS (Forged Across 8 Counter-Meta Generations & 5,832-Game Round Robin!) ===
                // GEN 5 #13: KESTREL PHANTOM-RAID (49/50 AP | FLANK-RAID Vet-2 Armor + 2x Jaegers/APC + Argus + Peregrine SEAD + 2x Optical SAM | 11 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "KESTREL PHANTOM-RAID",
                    FACTION_AEGIS,
                    &[
                        ("VET-2 PALADIN FIST", FORM_WEDGE),
                        ("2X JAEGER SMOKE", FORM_LINE),
                        ("ARGUS SPECTER NET", FORM_SPREAD),
                        ("DUAL OPTICAL WALL", FORM_LINE),
                        ("LANCER PHASE CAV", FORM_WEDGE),
                        ("SMOKE & MORTAR HQ", FORM_SPREAD),
                        ("FLANK-RAID AIR WING", FORM_WEDGE),
                    ],
                    &[
                        (11, 1, NO_TRANSPORT, 0), (19, 2, NO_TRANSPORT, 0), (101, 2, NO_TRANSPORT, 0), (22, 2, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (99, 1, NO_TRANSPORT, 0),
                        (95, 2, 6, 1), (94, 1, 10, 1), (94, 1, 10, 1),
                        (17, 0, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2),
                        (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        (92, 0, NO_TRANSPORT, 4), (20, 2, NO_TRANSPORT, 4), (1, 1, NO_TRANSPORT, 4), (2, 2, NO_TRANSPORT, 4),
                        (12, 0, NO_TRANSPORT, 5), (23, 1, NO_TRANSPORT, 5), (25, 1, NO_TRANSPORT, 5),
                        (4, 0, NO_TRANSPORT, 6), (100, 0, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6), (105, 0, NO_TRANSPORT, 6), (106, 0, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 6 #14: CRAWLER RECON-APEX (49/50 AP | COUNTER-TECH 2x AEGIS Crawler-Mech + 2x Unmounted Forward Jaegers + Argus + Full Kestrel Wing | 11 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "CRAWLER RECON-APEX",
                    FACTION_AEGIS,
                    &[
                        ("PALADIN DRAGOON FIST", FORM_WEDGE),
                        ("2X CRAWLER WOODS", FORM_LINE),
                        ("2X FWD JAEGER GSR", FORM_SPREAD),
                        ("JAVELIN RIDGE OVW", FORM_LINE),
                        ("JUSTICAR PHASE CAV", FORM_WEDGE),
                        ("SMOKE & MORTAR HQ", FORM_SPREAD),
                        ("KESTREL AIR WING", FORM_WEDGE),
                    ],
                    &[
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (99, 1, NO_TRANSPORT, 0),
                        (95, 1, 6, 1), (102, 1, NO_TRANSPORT, 1), (102, 1, NO_TRANSPORT, 1),
                        (94, 1, NO_TRANSPORT, 2), (94, 1, NO_TRANSPORT, 2), (17, 0, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2),
                        (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        (92, 0, NO_TRANSPORT, 4), (20, 1, NO_TRANSPORT, 4), (1, 1, NO_TRANSPORT, 4), (2, 2, NO_TRANSPORT, 4),
                        (12, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5),
                        (4, 1, NO_TRANSPORT, 6), (100, 1, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6), (105, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 6 #15: CRAWLER SEAD-RAID (49/50 AP | FLANK-RAID Vet-2 Crawler/Paladin + Pacifier Thermobaric/Smoke-APC + Unmounted Jaegers + SEAD + 2x Optical | 11 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "CRAWLER SEAD-RAID",
                    FACTION_AEGIS,
                    &[
                        ("VET-2 PALADIN FIST", FORM_WEDGE),
                        ("CRAWLER PACIFIER", FORM_LINE),
                        ("FWD JAEGER GSR NET", FORM_SPREAD),
                        ("DUAL OPTICAL WALL", FORM_LINE),
                        ("JUSTICAR PHASE CAV", FORM_WEDGE),
                        ("SMOKE & MORTAR HQ", FORM_SPREAD),
                        ("SEAD FLANK WING", FORM_WEDGE),
                    ],
                    &[
                        (11, 1, NO_TRANSPORT, 0), (19, 2, NO_TRANSPORT, 0), (22, 2, NO_TRANSPORT, 0), (102, 2, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (99, 1, NO_TRANSPORT, 0),
                        (95, 2, 6, 1), (16, 1, 10, 1),
                        (94, 1, NO_TRANSPORT, 2), (17, 0, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2),
                        (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        (92, 0, NO_TRANSPORT, 4), (20, 2, NO_TRANSPORT, 4), (1, 1, NO_TRANSPORT, 4), (2, 2, NO_TRANSPORT, 4),
                        (12, 0, NO_TRANSPORT, 5), (23, 1, NO_TRANSPORT, 5), (25, 1, NO_TRANSPORT, 5),
                        (4, 0, NO_TRANSPORT, 6), (100, 0, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6), (105, 0, NO_TRANSPORT, 6), (106, 0, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 7 #16: VANGUARD IRON-KESTREL (49/50 AP | COUNTER-TECH Vanguard Strider [16 ERA AMP] + Paladin + Centurion-II + 2x Optical SAM + Unmounted Jaegers | 11 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "VANGUARD IRON-KESTREL",
                    FACTION_AEGIS,
                    &[
                        ("PALADIN STRIDER FIST", FORM_WEDGE),
                        ("GRENADIER URBAN COY", FORM_LINE),
                        ("FWD JAEGER GSR NET", FORM_SPREAD),
                        ("JAVELIN 2X OPT-SAM", FORM_LINE),
                        ("JUSTICAR PHASE CAV", FORM_WEDGE),
                        ("SMOKE & MORTAR HQ", FORM_SPREAD),
                        ("KESTREL AIR WING", FORM_WEDGE),
                    ],
                    &[
                        (11, 1, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (101, 1, NO_TRANSPORT, 0), (7, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (99, 1, NO_TRANSPORT, 0),
                        (95, 1, 6, 1),
                        (94, 1, NO_TRANSPORT, 2), (17, 0, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2),
                        (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        (92, 0, NO_TRANSPORT, 4), (20, 1, NO_TRANSPORT, 4), (1, 1, NO_TRANSPORT, 4), (2, 2, NO_TRANSPORT, 4),
                        (12, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5),
                        (4, 1, NO_TRANSPORT, 6), (100, 1, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6), (105, 1, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 8 #17: JUSTICAR PHANTOM-SLAYER (49/50 AP | FLANK-RAID 100% Forward-Deploy CVs [2x Justicar] + 2x Falcon CAP + 2x Argus GSR + 2x Optical SAM + Pacifier/APC | 11 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "JUSTICAR PHANTOM-SLAYER",
                    FACTION_AEGIS,
                    &[
                        ("VET-2 STRIDER FIST", FORM_WEDGE),
                        ("PACIFIER URBAN COY", FORM_LINE),
                        ("2X ARGUS SPECTER", FORM_SPREAD),
                        ("ATGM & 2X OPT-SAM", FORM_LINE),
                        ("2X JUSTICAR PHASE", FORM_WEDGE),
                        ("SMOKE & MORTAR HQ", FORM_SPREAD),
                        ("2X FALCON FLANK", FORM_WEDGE),
                    ],
                    &[
                        (92, 0, NO_TRANSPORT, 0), (19, 2, NO_TRANSPORT, 0), (7, 2, NO_TRANSPORT, 0), (22, 2, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (99, 1, NO_TRANSPORT, 0),
                        (95, 1, 6, 1), (16, 1, 10, 1),
                        (94, 2, NO_TRANSPORT, 2), (17, 0, NO_TRANSPORT, 2), (17, 1, NO_TRANSPORT, 2), (18, 2, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2),
                        (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        (92, 1, NO_TRANSPORT, 4), (20, 2, NO_TRANSPORT, 4), (1, 1, NO_TRANSPORT, 4), (2, 2, NO_TRANSPORT, 4),
                        (12, 0, NO_TRANSPORT, 5), (23, 1, NO_TRANSPORT, 5), (25, 1, NO_TRANSPORT, 5),
                        (100, 0, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6), (106, 0, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 8 #18: JUSTICAR SKY-BREAKER (49/50 AP | COUNTER-TECH 2x Justicar Recon-CV + 2x Falcon CAP + 2x Argus GSR + 2x Javelin KE-22 + 2x Optical SAM | 11 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "JUSTICAR SKY-BREAKER",
                    FACTION_AEGIS,
                    &[
                        ("PALADIN STRIDER FIST", FORM_WEDGE),
                        ("PACIFIER URBAN COY", FORM_LINE),
                        ("2X ARGUS FWD JAEGER", FORM_SPREAD),
                        ("2X JAVELIN 2X OPT", FORM_LINE),
                        ("2X JUSTICAR LANCER", FORM_WEDGE),
                        ("SMOKE & MORTAR HQ", FORM_SPREAD),
                        ("2X FALCON VALK WING", FORM_WEDGE),
                    ],
                    &[
                        (92, 0, NO_TRANSPORT, 0), (19, 1, NO_TRANSPORT, 0), (7, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 0), (99, 1, NO_TRANSPORT, 0),
                        (95, 1, 6, 1), (16, 1, 10, 1),
                        (94, 1, NO_TRANSPORT, 2), (17, 0, NO_TRANSPORT, 2), (17, 1, NO_TRANSPORT, 2), (96, 1, NO_TRANSPORT, 2),
                        (22, 1, NO_TRANSPORT, 3), (22, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3), (28, 1, NO_TRANSPORT, 3),
                        (92, 1, NO_TRANSPORT, 4), (20, 1, NO_TRANSPORT, 4), (2, 2, NO_TRANSPORT, 4),
                        (12, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5),
                        (4, 1, NO_TRANSPORT, 6), (100, 1, NO_TRANSPORT, 6), (104, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6), (106, 0, NO_TRANSPORT, 6), (106, 1, NO_TRANSPORT, 6),
                    ],
                ));
            }
            FACTION_FERRUM => {
                // GEN 1 #2: 3RD MOLOCH SPEARHEAD (49/50 AP | SPEARHEAD Heavy ERA Highway Fist + Organic Flak/Salvage | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "3RD MOLOCH SPEARHEAD",
                    FACTION_FERRUM,
                    &[
                        ("MOLOCH HWY FIST", FORM_WEDGE),
                        ("BMPT URBAN BREACH", FORM_LINE),
                        ("HOUND WOODS AMBUSH", FORM_SPREAD),
                        ("ANVIL RIDGE OVW", FORM_LINE),
                        ("CAIMAN FLANK CAV", FORM_WEDGE),
                        ("TOS & MORTAR HQ", FORM_SPREAD),
                        ("SHARK AIR & SAM", FORM_WEDGE),
                    ],
                    &[
                        // [1] Highway Armor Fist: Foundry CMD Tank + Moloch-80U + Crusher-72 + Shredder Flak + Arrow-10 Optical + Salvage Crane
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (118, 1, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Foreman CV + Iron-Guard/APC + Slag-Cutters/Boar + Exosuits/Boar + Terminator BMPT + Kiln Flame-Tank
                        (31, 1, NO_TRANSPORT, 1), (112, 1, 42, 1), (37, 1, 43, 1), (40, 1, 43, 1), (116, 1, NO_TRANSPORT, 1), (52, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Ambush: Hound GSR + Hammer AT-Crew + Sting MANPADS
                        (48, 0, NO_TRANSPORT, 2), (39, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Anvil KE-21 TD + Viper-AT Shturm + Static-Mill Jammer
                        (53, 1, NO_TRANSPORT, 3), (115, 1, NO_TRANSPORT, 3), (60, 0, NO_TRANSPORT, 3),
                        // [5] River Cavalry: Caiman Amphib Recon-Tank + Goliath Quad-Mech [AMP]
                        (114, 1, NO_TRANSPORT, 4), (51, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Bulk Depot + Mortar + Vulcan 152 + Smelter TOS
                        (107, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Moth UAV + Pike Radar SAM + Scorpion-50 Shark + SEAD-Rook
                        (45, 0, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (119, 1, NO_TRANSPORT, 6), (120, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 1 #3: 11TH HUSK URBAN-SWARM (49/50 AP | URBAN-FORT Overseer Swarm City Grinder + 4-Arty | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "11TH HUSK URBAN-SWARM",
                    FACTION_FERRUM,
                    &[
                        ("FOUNDRY TANK GUARD", FORM_WEDGE),
                        ("HUSK URBAN SWARM", FORM_LINE),
                        ("SPETSNAZ WOODS", FORM_SPREAD),
                        ("AGS & SHTURM OVW", FORM_LINE),
                        ("MOLE FLANK BREACH", FORM_WEDGE),
                        ("BRIMSTONE ARTY HQ", FORM_SPREAD),
                        ("HORNET AIR & SAM", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Escort: Foundry CMD Tank + Crusher-72 + Moloch-80U + Goliath + Shredder Flak + Salvage Crane
                        (32, 1, NO_TRANSPORT, 0), (49, 0, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (51, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        // [2] Urban Swarm Core: Commissar Inf-CV/APC + Rivet-Husks/APC + Overseer/APC + Iron-Guard/APC + Slag-Cutters/Boar + BMPT + Kiln Flame
                        (108, 1, 42, 1), (35, 0, 42, 1), (36, 1, 42, 1), (112, 0, 42, 1), (37, 1, 43, 1), (116, 1, NO_TRANSPORT, 1), (52, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Ambush: Spetsnaz Razvedka [WDS] + Hammer AT + Sting MANPADS
                        (113, 2, NO_TRANSPORT, 2), (39, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Kiln-AGS Grenadiers + Viper-AT Shturm
                        (110, 1, NO_TRANSPORT, 3), (115, 1, NO_TRANSPORT, 3),
                        // [5] Flank Breach: Furnace Thermobaric/Mole Drill + Jackal Scout Car
                        (38, 1, 44, 4), (47, 0, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Hopper Supply + Mortar + Brimstone MLRS + Smelter TOS + Vulcan 152
                        (33, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5), (56, 0, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Moth UAV + Arrow-10 Optical + Pike Radar + Hornet Rocket-VTOL
                        (45, 0, NO_TRANSPORT, 6), (118, 1, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (121, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 2 COUNTERS (Forged against Gen 1 Kings: 4TH SYLVAN CITADEL, 1ST PALADIN, 3RD MOLOCH) ===
                // GEN 2 #4: IRON-SPEAR ANVIL-AT (50/50 AP | Anti-Paladin/Gorgon 2x Anvil KE-21 + 2x Shturm 415px | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "IRON-SPEAR ANVIL-AT",
                    FACTION_FERRUM,
                    &[
                        ("ANVIL SABOT FIST", FORM_WEDGE),
                        ("BOAR URBAN GUARD", FORM_LINE),
                        ("VDV WOODS AMBUSH", FORM_SPREAD),
                        ("SHTURM RIDGE WALL", FORM_LINE),
                        ("MOLE & CAIMAN CAV", FORM_WEDGE),
                        ("COLOSSUS ARTY HQ", FORM_SPREAD),
                        ("SHARK AIR & SAM", FORM_WEDGE),
                    ],
                    &[
                        // [1] Sabot Armor Fist: Foundry CMD Tank + Moloch-80U + Crusher-72 + 2x Anvil KE-21 + Shredder Flak + Salvage Crane
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (53, 1, NO_TRANSPORT, 0), (53, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Commissar Inf-CV/APC + Iron-Guard/APC + Slag-Cutters/Boar + Terminator BMPT
                        (108, 1, 42, 1), (112, 1, 42, 1), (37, 1, 43, 1), (116, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Ambush: Desant VDV + Hound GSR + Hammer AT/Boar + Sting MANPADS
                        (109, 1, NO_TRANSPORT, 2), (48, 0, NO_TRANSPORT, 2), (39, 0, 43, 2), (111, 1, NO_TRANSPORT, 2),
                        // [4] Ridge 415px ATGM Wall: 2x Viper-AT Shturm + Static-Mill Jammer
                        (115, 1, NO_TRANSPORT, 3), (115, 1, NO_TRANSPORT, 3), (60, 0, NO_TRANSPORT, 3),
                        // [5] Flank Breach: Furnace/Mole Drill + Caiman Amphib Recon-Tank
                        (38, 1, 44, 4), (114, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Bulk Depot + Mortar + Vulcan 152 + Colossus 203mm Pion
                        (107, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5), (117, 0, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Moth UAV + Arrow-10 Optical + Pike Radar + Scorpion-50 Shark + SEAD-Rook
                        (45, 0, NO_TRANSPORT, 6), (118, 1, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (119, 1, NO_TRANSPORT, 6), (120, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 2 #5: FORGE-BREAKER SIEGE (49/50 AP | SIEGE-PREP 5-Arty 203mm Pion + MLRS + TOS + Mole/BMPT | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "FORGE-BREAKER SIEGE",
                    FACTION_FERRUM,
                    &[
                        ("MOLOCH BREACH FIST", FORM_WEDGE),
                        ("BMPT URBAN CRUSH", FORM_LINE),
                        ("SPETSNAZ WOODS", FORM_SPREAD),
                        ("AGS & SHTURM OVW", FORM_LINE),
                        ("MOLE DRILL FLANK", FORM_WEDGE),
                        ("203MM SIEGE TRAIN", FORM_SPREAD),
                        ("SEAD & WASP WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Breach Armor Fist: Foundry CMD Tank + Moloch-80U + Goliath + Crusher-72 + Shredder Flak
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (51, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0),
                        // [2] Urban Crush: Commissar CV/Mole + Iron-Guard/APC + Slag-Cutters/Boar + Terminator BMPT + Kiln Flame-Tank
                        (108, 1, 44, 1), (112, 1, 42, 1), (37, 1, 43, 1), (116, 1, NO_TRANSPORT, 1), (52, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Spotters: Spetsnaz Razvedka + Bore-Sight Spotter + Hammer AT + Sting MANPADS
                        (113, 2, NO_TRANSPORT, 2), (46, 0, NO_TRANSPORT, 2), (39, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Kiln-AGS/APC + Viper-AT Shturm
                        (110, 1, 42, 3), (115, 1, NO_TRANSPORT, 3),
                        // [5] Flank Mole Breach: Furnace Thermobaric/Mole Drill
                        (38, 1, 44, 4),
                        // [6] 5-Arty Heavy Siege Train: Bulk Depot + Hopper Supply + Colossus 203 + MLRS + TOS + Vulcan 152 + Mortar
                        (107, 0, NO_TRANSPORT, 5), (33, 0, NO_TRANSPORT, 5), (117, 0, NO_TRANSPORT, 5), (56, 0, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Moth UAV + Arrow-10 Optical + Pike Radar + SEAD-Rook + Wasp Gunship
                        (45, 0, NO_TRANSPORT, 6), (118, 1, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (120, 1, NO_TRANSPORT, 6), (61, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 2 #6: 24TH VDV AIR-RAID (49/50 AP | AIR-CAV 3-VTOL Strike + 2x Desant VDV + Caiman Amphib + Hound GSR | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "24TH VDV AIR-RAID",
                    FACTION_FERRUM,
                    &[
                        ("MOLOCH HWY FIST", FORM_WEDGE),
                        ("COMMISSAR URBAN", FORM_LINE),
                        ("DESANT VDV WOODS", FORM_SPREAD),
                        ("SHTURM RIDGE OVW", FORM_LINE),
                        ("CAIMAN HOUND CAV", FORM_WEDGE),
                        ("TOS & MORTAR HQ", FORM_SPREAD),
                        ("SHARK & HORNET AIR", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Foundry CMD Tank + Moloch-80U + Crusher-72 + Shredder Flak + Salvage Crane
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Commissar CV/APC + Iron-Guard/APC + Slag-Cutters/Boar + Terminator BMPT + Kiln Flame
                        (108, 1, 42, 1), (112, 1, 42, 1), (37, 1, 43, 1), (116, 1, NO_TRANSPORT, 1), (52, 1, NO_TRANSPORT, 1),
                        // [3] Woodland VDV Blitz: 2x Desant Shock-VDV + Spetsnaz + Hammer AT + Sting MANPADS
                        (109, 1, NO_TRANSPORT, 2), (109, 1, NO_TRANSPORT, 2), (113, 2, NO_TRANSPORT, 2), (39, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Viper-AT Shturm + Anvil KE-21 TD
                        (115, 1, NO_TRANSPORT, 3), (53, 1, NO_TRANSPORT, 3),
                        // [5] River Flank Cav: Caiman Amphib Recon-Tank + Hound Seismic GSR + Furnace/Mole
                        (114, 1, NO_TRANSPORT, 4), (48, 0, NO_TRANSPORT, 4), (38, 1, 44, 4),
                        // [6] Arty Firebase: Hopper Supply + Mortar + Smelter TOS
                        (33, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5),
                        // [7] Full 3-VTOL Air Wing: Moth UAV + Arrow-10 + Pike Radar + Scorpion-50 Shark + Hornet Rocket-VTOL + Wasp Gunship
                        (45, 0, NO_TRANSPORT, 6), (118, 1, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (119, 1, NO_TRANSPORT, 6), (121, 1, NO_TRANSPORT, 6), (61, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 3 COUNTERS (Forged against Gen 2 Kings: IRON-BREAKER KE-AT, 7TH KESTREL AIR-CAV, APEX NIGHTJAR, FORGE-BREAKER) ===
                // GEN 3 #7: SKY-IRON FLAK WALL (48/50 AP | Anti-Air-Cav 5-Card IADS + 2x Sting + 2x BMPT + Colossus CB | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "SKY-IRON FLAK WALL",
                    FACTION_FERRUM,
                    &[
                        ("MOLOCH FLAK FIST", FORM_WEDGE),
                        ("BMPT URBAN GUARD", FORM_LINE),
                        ("STING WOODS WALL", FORM_SPREAD),
                        ("SHTURM RIDGE OVW", FORM_LINE),
                        ("CAIMAN FLANK CAV", FORM_WEDGE),
                        ("COLOSSUS CB HQ", FORM_SPREAD),
                        ("PIKE & ARROW IADS", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armored Flak Fist: Foundry CMD Tank + Moloch-80U + Crusher-72 + BMPT + Shredder Flak + Arrow-10 + Salvage Crane
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (116, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (118, 1, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Commissar CV/APC + Iron-Guard/APC + Slag-Cutters/Boar + Terminator BMPT
                        (108, 1, 42, 1), (112, 1, 42, 1), (37, 1, 43, 1), (116, 1, NO_TRANSPORT, 1),
                        // [3] Woodland MANPADS Wall: Desant VDV + Hound GSR + 2x Sting MANPADS + Hammer AT/APC
                        (109, 1, NO_TRANSPORT, 2), (48, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2), (39, 0, 42, 2),
                        // [4] Ridge Overwatch: Viper-AT Shturm + Anvil KE-21 TD + Static-Mill EW
                        (115, 1, NO_TRANSPORT, 3), (53, 1, NO_TRANSPORT, 3), (60, 0, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Caiman Amphib Recon-Tank
                        (114, 1, NO_TRANSPORT, 4),
                        // [6] Counter-Battery Firebase: Bulk Depot + Sledge Mortar + Colossus 203mm Pion
                        (107, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5), (117, 0, NO_TRANSPORT, 5),
                        // [7] Layered SAM & Counter-Air: Moth UAV + Pike Radar SAM + Arrow-10 Optical + SEAD-Rook + Hornet VTOL
                        (45, 0, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (118, 1, NO_TRANSPORT, 6), (120, 1, NO_TRANSPORT, 6), (121, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 3 #8: VDV STORM BLITZ (48/50 AP | Anti-Siege & Anti-KE-AT Fast T=0 VDV + 7-Armor Tempo Blitz | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "VDV STORM BLITZ",
                    FACTION_FERRUM,
                    &[
                        ("MOLOCH TEMPO FIST", FORM_WEDGE),
                        ("COMMISSAR URBAN", FORM_LINE),
                        ("DESANT VDV WOODS", FORM_SPREAD),
                        ("ANVIL RIDGE OVW", FORM_LINE),
                        ("MOLE & CAIMAN CAV", FORM_WEDGE),
                        ("TOS & MORTAR HQ", FORM_SPREAD),
                        ("SHARK & HORNET", FORM_WEDGE),
                    ],
                    &[
                        // [1] Tempo Armor Fist: Foundry CMD Tank + Moloch-80U + 2x Crusher-72 + BMPT + Shredder Flak + Salvage Crane
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (116, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Commissar CV/APC + Iron-Guard/APC + Slag-Cutters/Boar + Kiln Flame-Tank
                        (108, 1, 42, 1), (112, 1, 42, 1), (37, 1, 43, 1), (52, 1, NO_TRANSPORT, 1),
                        // [3] Woodland VDV Surge: 2x Desant Shock-VDV + Spetsnaz + Hammer AT/APC + Sting MANPADS
                        (109, 1, NO_TRANSPORT, 2), (109, 1, NO_TRANSPORT, 2), (113, 2, NO_TRANSPORT, 2), (39, 0, 42, 2), (111, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Viper-AT Shturm + Anvil KE-21 TD
                        (115, 1, NO_TRANSPORT, 3), (53, 1, NO_TRANSPORT, 3),
                        // [5] Flank Breach: Furnace/Mole Drill + Caiman Amphib + Jackal Scout
                        (38, 1, 44, 4), (114, 1, NO_TRANSPORT, 4), (47, 0, NO_TRANSPORT, 4),
                        // [6] Mobile Arty: Hopper Supply + Sledge Mortar + Smelter TOS
                        (33, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Arrow-10 Optical + Pike Radar + Hornet Rocket-VTOL + Scorpion-50 Shark
                        (118, 1, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (121, 1, NO_TRANSPORT, 6), (119, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 3 #9: GOLIATH IRON-DEPTH (49/50 AP | Anti-KE-AT & Anti-Paladin Heavy Anvil+Goliath+203mm Counter-Punch | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "GOLIATH IRON-DEPTH",
                    FACTION_FERRUM,
                    &[
                        ("GOLIATH HWY FIST", FORM_WEDGE),
                        ("EXOSUIT URBAN COY", FORM_LINE),
                        ("HOUND WOODS KILL", FORM_SPREAD),
                        ("ANVIL RIDGE WALL", FORM_LINE),
                        ("CAIMAN FLANK CAV", FORM_WEDGE),
                        ("PION & VULCAN HQ", FORM_SPREAD),
                        ("SHARK & SEAD WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Heavy Walker/MBT Fist: Foundry CMD Tank + Goliath Quad-Mech + Moloch-80U + Crusher-72 + Shredder Flak + Salvage
                        (32, 1, NO_TRANSPORT, 0), (51, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        // [2] Armored Urban Line: Foreman CV + Piston Exosuits/Boar + Slag-Cutters/Boar + Kiln Flame-Tank
                        (31, 1, NO_TRANSPORT, 1), (40, 1, 43, 1), (37, 1, 43, 1), (52, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Killbox: Hound GSR + 2x Desant VDV + Hammer AT + Sting MANPADS
                        (48, 0, NO_TRANSPORT, 2), (109, 1, NO_TRANSPORT, 2), (109, 1, NO_TRANSPORT, 2), (39, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2),
                        // [4] Ridge KE-21 Wall: 2x Anvil KE-21 TD + Viper-AT Shturm + Static-Mill EW
                        (53, 1, NO_TRANSPORT, 3), (53, 1, NO_TRANSPORT, 3), (115, 1, NO_TRANSPORT, 3), (60, 0, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Caiman Amphib Recon-Tank + Furnace/Mole
                        (114, 1, NO_TRANSPORT, 4), (38, 1, 44, 4),
                        // [6] Counter-Battery Firebase: Bulk Depot + Colossus 203 + Vulcan 152 + Sledge Mortar
                        (107, 0, NO_TRANSPORT, 5), (117, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Moth UAV + Pike Radar + Arrow-10 Optical + Scorpion-50 Shark + SEAD-Rook
                        (45, 0, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (118, 1, NO_TRANSPORT, 6), (119, 1, NO_TRANSPORT, 6), (120, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 4 APEX COUNTERS (Forged against Gen 3 Bosses: SKY-IRON FLAK WALL 80%, VDV STORM 77%, 7TH KESTREL 65%, SYLVAN 65%!) ===
                // GEN 4 #10: COLOSSUS IRON-CRUSHER (50/50 AP | Peak 7/7 Armor + 4-Arty 203mm Pion/TOS + Zero Air-Feed | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "COLOSSUS IRON-CRUSHER",
                    FACTION_FERRUM,
                    &[
                        ("MOLOCH STEEL FIST", FORM_WEDGE),
                        ("BMPT URBAN CRUSH", FORM_LINE),
                        ("VDV WOODS AMBUSH", FORM_SPREAD),
                        ("ANVIL RIDGE WALL", FORM_LINE),
                        ("CAIMAN FLANK CAV", FORM_WEDGE),
                        ("COLOSSUS SIEGE HQ", FORM_SPREAD),
                        ("ARROW & SEAD WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Heavy Armor Fist: Foundry CMD Tank + Moloch-80U + 2x Crusher-72 + Shredder Flak + Arrow-10 + Salvage Crane
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (118, 1, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        // [2] Urban Crush: Commissar CV/APC + Iron-Guard/APC + Slag-Cutters/Boar + Terminator BMPT
                        (108, 1, 42, 1), (112, 1, 42, 1), (37, 1, 43, 1), (116, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Ambush: Desant VDV + Hound GSR + Hammer AT + Sting MANPADS
                        (109, 1, NO_TRANSPORT, 2), (48, 0, NO_TRANSPORT, 2), (39, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2),
                        // [4] Ridge KE-21 Wall: 2x Anvil KE-21 TD + Viper-AT Shturm + Kiln-AGS
                        (53, 1, NO_TRANSPORT, 3), (53, 1, NO_TRANSPORT, 3), (115, 1, NO_TRANSPORT, 3), (110, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Caiman Amphib Recon-Tank + Furnace/Mole Drill
                        (114, 1, NO_TRANSPORT, 4), (38, 1, 44, 4),
                        // [6] 4-Arty Heavy Firebase: Bulk Depot + Colossus 203 + Vulcan 152 + Smelter TOS + Sledge Mortar
                        (107, 0, NO_TRANSPORT, 5), (117, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5),
                        // [7] Counter-Radar & IADS: Moth UAV + Pike Radar SAM + Arrow-10 Optical + SEAD-Rook
                        (45, 0, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (118, 1, NO_TRANSPORT, 6), (120, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 4 #11: TERMINATOR URBAN-FIST (49/50 AP | SPEARHEAD Anti-VDV & Anti-Sylvan Dual BMPT + Goliath + Kiln + 3-Arty | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "TERMINATOR URBAN-FIST",
                    FACTION_FERRUM,
                    &[
                        ("MOLOCH & GOLIATH", FORM_WEDGE),
                        ("DUAL-BMPT URBAN", FORM_LINE),
                        ("SPETSNAZ WOODS", FORM_SPREAD),
                        ("AGS & ATGM RIDGE", FORM_LINE),
                        ("CAIMAN FLANK CAV", FORM_WEDGE),
                        ("PION & TOS FIREBASE", FORM_SPREAD),
                        ("SEAD & IADS WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Heavy Armor Core: Foundry CMD Tank + Moloch-80U + Goliath + 2x Crusher-72 + Shredder Flak + Salvage
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (51, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        // [2] Dual-BMPT Urban Fist: Commissar CV/APC + 2x Terminator BMPT + Kiln Flame-Tank + Slag-Cutters/Boar + Exosuits/Boar + Iron-Guard/APC
                        (108, 1, 42, 1), (116, 1, NO_TRANSPORT, 1), (116, 1, NO_TRANSPORT, 1), (52, 1, NO_TRANSPORT, 1), (37, 1, 43, 1), (40, 1, 43, 1), (112, 1, 42, 1),
                        // [3] Woodland Screen: Spetsnaz Razvedka + Hound GSR + Hammer AT + Sting MANPADS
                        (113, 2, NO_TRANSPORT, 2), (48, 0, NO_TRANSPORT, 2), (39, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Support: Kiln-AGS + Static-Mill EW
                        (110, 1, NO_TRANSPORT, 3), (60, 0, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Caiman Amphib Recon-Tank + Furnace/Mole Drill
                        (114, 1, NO_TRANSPORT, 4), (38, 1, 44, 4),
                        // [6] Arty Firebase: Bulk Depot + Colossus 203 + Smelter TOS + Sledge Mortar
                        (107, 0, NO_TRANSPORT, 5), (117, 0, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5),
                        // [7] Layered SAM & SEAD: Arrow-10 Optical + Pike Radar + SEAD-Rook + Hornet VTOL
                        (118, 1, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (120, 1, NO_TRANSPORT, 6), (121, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 4 #12: PION COUNTER-SIEGE (49/50 AP | SIEGE-PREP Anti-Forge-Breaker & Anti-Kestrel 100% SEAD-Immune Optical IADS | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "PION COUNTER-SIEGE",
                    FACTION_FERRUM,
                    &[
                        ("MOLOCH & ANVIL FIST", FORM_WEDGE),
                        ("BMPT URBAN GUARD", FORM_LINE),
                        ("STING OPTICAL WOODS", FORM_SPREAD),
                        ("SHTURM RIDGE WALL", FORM_LINE),
                        ("CAIMAN FLANK CAV", FORM_WEDGE),
                        ("203MM CB BATTERY", FORM_SPREAD),
                        ("OPTICAL IADS & SEAD", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Foundry CMD Tank + Moloch-80U + Crusher-72 + Anvil KE-21 + Shredder Flak + Arrow-10 Optical + Salvage
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (53, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (118, 1, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        // [2] Urban Guard: Commissar CV/APC + Iron-Guard/APC + Slag-Cutters/Boar + Terminator BMPT
                        (108, 1, 42, 1), (112, 1, 42, 1), (37, 1, 43, 1), (116, 1, NO_TRANSPORT, 1),
                        // [3] SEAD-Immune Woodland Wall: Spetsnaz + Hound GSR + 2x Sting MANPADS + Hammer AT
                        (113, 2, NO_TRANSPORT, 2), (48, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2), (39, 0, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Viper-AT Shturm + Kiln-AGS + Static-Mill EW
                        (115, 1, NO_TRANSPORT, 3), (110, 1, NO_TRANSPORT, 3), (60, 0, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Caiman Amphib Recon-Tank
                        (114, 1, NO_TRANSPORT, 4),
                        // [6] 4-Arty Counter-Battery Train: Bulk Depot + Colossus 203 + Vulcan 152 + Brimstone MLRS + Sledge Mortar
                        (107, 0, NO_TRANSPORT, 5), (117, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5), (56, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5),
                        // [7] SEAD-Immune Optical IADS + SEAD Hunter: Moth UAV + 2nd Arrow-10 Optical + SEAD-Rook + Scorpion-50 Shark
                        (45, 0, NO_TRANSPORT, 6), (118, 1, NO_TRANSPORT, 6), (120, 1, NO_TRANSPORT, 6), (119, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 5–8 META-BREAKERS (Forged Across 8 Counter-Meta Generations & 5,832-Game Round Robin!) ===
                // GEN 5 #13: 3RD MOLOCH APEX-PURGE (50/50 AP | SPEARHEAD Foreman CV + 7/7 Armor + Exosuits/Boar + 2x VDV + Pion/TOS + Pike + Hornet | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "3RD MOLOCH APEX-PURGE",
                    FACTION_FERRUM,
                    &[
                        ("MOLOCH HWY FIST", FORM_WEDGE),
                        ("EXOSUIT BMPT URBAN", FORM_LINE),
                        ("2X VDV HOUND WOODS", FORM_SPREAD),
                        ("ANVIL SHTURM RIDGE", FORM_LINE),
                        ("CAIMAN GOLIATH CAV", FORM_WEDGE),
                        ("PION TOS BATTERY", FORM_SPREAD),
                        ("PIKE HORNET SEAD", FORM_WEDGE),
                    ],
                    &[
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (118, 1, NO_TRANSPORT, 0), (34, 0, NO_TRANSPORT, 0),
                        (31, 1, NO_TRANSPORT, 1), (112, 1, 42, 1), (37, 1, 43, 1), (40, 1, 43, 1), (116, 1, NO_TRANSPORT, 1), (52, 1, NO_TRANSPORT, 1),
                        (109, 1, NO_TRANSPORT, 2), (109, 1, NO_TRANSPORT, 2), (48, 0, NO_TRANSPORT, 2), (39, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2),
                        (53, 1, NO_TRANSPORT, 3), (115, 1, NO_TRANSPORT, 3),
                        (114, 1, NO_TRANSPORT, 4), (51, 1, NO_TRANSPORT, 4),
                        (107, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5), (117, 1, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5),
                        (45, 0, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (121, 0, NO_TRANSPORT, 6), (120, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 5 #14: FOREMAN FLANK-HORNET (50/50 AP | FLANK-RAID Foreman CV + Vet-2 Elite Ground + 2x VDV + Spetsnaz + Caiman + 2x Vet-0 Hornet + Shark | 11 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "FOREMAN FLANK-HORNET",
                    FACTION_FERRUM,
                    &[
                        ("VET-2 MOLOCH FIST", FORM_WEDGE),
                        ("FOREMAN EXOSUIT", FORM_LINE),
                        ("2X VDV SPZ WOODS", FORM_SPREAD),
                        ("CAIMAN AMPHIB CAV", FORM_LINE),
                        ("2X HORNET SHARK", FORM_WEDGE),
                        ("TOS 2X-SLEDGE HQ", FORM_SPREAD),
                        ("PIKE OPTICAL IADS", FORM_WEDGE),
                    ],
                    &[
                        (32, 1, NO_TRANSPORT, 0), (50, 2, NO_TRANSPORT, 0), (49, 2, NO_TRANSPORT, 0), (58, 1, NO_TRANSPORT, 0),
                        (31, 2, NO_TRANSPORT, 1), (116, 2, NO_TRANSPORT, 1), (52, 2, NO_TRANSPORT, 1), (40, 2, 43, 1), (112, 2, 42, 1),
                        (109, 2, NO_TRANSPORT, 2), (109, 2, NO_TRANSPORT, 2), (113, 2, NO_TRANSPORT, 2), (48, 1, NO_TRANSPORT, 2), (39, 1, NO_TRANSPORT, 2), (111, 2, NO_TRANSPORT, 2), (111, 2, NO_TRANSPORT, 2),
                        (114, 0, NO_TRANSPORT, 3),
                        (121, 0, NO_TRANSPORT, 4), (121, 0, NO_TRANSPORT, 4), (119, 1, NO_TRANSPORT, 4),
                        (107, 0, NO_TRANSPORT, 5), (117, 1, NO_TRANSPORT, 5), (57, 1, NO_TRANSPORT, 5), (54, 1, NO_TRANSPORT, 5), (54, 1, NO_TRANSPORT, 5),
                        (45, 0, NO_TRANSPORT, 6), (118, 2, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 6 #15: CAIMAN THERMO-PURGE (49/50 AP | SPEARHEAD Foreman CV + 2x Caiman + 2x BMPT + 2x Kiln + Furnace/Mole + Kiln-AGS + 2x VDV + Pike + Hornet | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "CAIMAN THERMO-PURGE",
                    FACTION_FERRUM,
                    &[
                        ("MOLOCH CRUSHER FIST", FORM_WEDGE),
                        ("2X BMPT 2X KILN", FORM_LINE),
                        ("2X VDV HOUND WOODS", FORM_SPREAD),
                        ("SHTURM RIDGE OVW", FORM_LINE),
                        ("2X CAIMAN MOTH CAV", FORM_WEDGE),
                        ("PION TOS BATTERY", FORM_SPREAD),
                        ("PIKE HORNET SEAD", FORM_WEDGE),
                    ],
                    &[
                        (32, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (58, 0, NO_TRANSPORT, 0), (118, 1, NO_TRANSPORT, 0),
                        (31, 1, NO_TRANSPORT, 1), (40, 1, 43, 1), (38, 1, 44, 1), (110, 1, 42, 1), (116, 1, NO_TRANSPORT, 1), (116, 1, NO_TRANSPORT, 1), (52, 1, NO_TRANSPORT, 1), (52, 1, NO_TRANSPORT, 1),
                        (109, 1, NO_TRANSPORT, 2), (109, 1, NO_TRANSPORT, 2), (48, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2),
                        (115, 1, NO_TRANSPORT, 3),
                        (114, 0, NO_TRANSPORT, 4), (114, 1, NO_TRANSPORT, 4), (45, 0, NO_TRANSPORT, 4),
                        (107, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5), (117, 1, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5),
                        (59, 1, NO_TRANSPORT, 6), (121, 0, NO_TRANSPORT, 6), (120, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 6 #16: FOREMAN CAIMAN-SLAYER (50/50 AP | FLANK-RAID 100% SEAD-Immune Shredder/Arrow-10/Static-Mill EW + Vet-2 Moloch/BMPT/Anvil/Kiln + TOS + 2x Caiman/Hound/Moth + Furnace/Mole + 2x Hornet + SEAD-Rook | 11 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "FOREMAN CAIMAN-SLAYER",
                    FACTION_FERRUM,
                    &[
                        ("VET-2 MOLOCH BMPT", FORM_WEDGE),
                        ("FOREMAN KILN MOLE", FORM_LINE),
                        ("2X VDV HOUND WOODS", FORM_SPREAD),
                        ("2X CAIMAN ANVIL", FORM_LINE),
                        ("2X HORNET SEAD WING", FORM_WEDGE),
                        ("TOS PION SLEDGE HQ", FORM_SPREAD),
                        ("SHREDDER OPTICAL EW", FORM_WEDGE),
                    ],
                    &[
                        (32, 1, NO_TRANSPORT, 0), (50, 2, NO_TRANSPORT, 0), (116, 2, NO_TRANSPORT, 0), (58, 1, NO_TRANSPORT, 0), (60, 0, NO_TRANSPORT, 0),
                        (31, 2, NO_TRANSPORT, 1), (109, 2, NO_TRANSPORT, 1), (109, 2, NO_TRANSPORT, 1), (52, 2, NO_TRANSPORT, 1), (40, 2, 43, 1), (38, 2, 44, 1),
                        (48, 0, NO_TRANSPORT, 2), (111, 2, NO_TRANSPORT, 2), (111, 2, NO_TRANSPORT, 2), (39, 1, NO_TRANSPORT, 2),
                        (53, 2, NO_TRANSPORT, 3), (114, 0, NO_TRANSPORT, 3), (114, 1, NO_TRANSPORT, 3),
                        (121, 0, NO_TRANSPORT, 4), (121, 0, NO_TRANSPORT, 4), (120, 1, NO_TRANSPORT, 4),
                        (107, 1, NO_TRANSPORT, 5), (57, 1, NO_TRANSPORT, 5), (117, 1, NO_TRANSPORT, 5), (54, 1, NO_TRANSPORT, 5), (54, 1, NO_TRANSPORT, 5),
                        (45, 0, NO_TRANSPORT, 6), (118, 2, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 7 #17: FOREMAN SHARK-HUNTER (50/50 AP | FLANK-RAID Arrow-10/Pike/Static-Mill EW + Vet-2 Moloch/BMPT/Anvil/Kiln + TOS + 2x Caiman/Hound/Moth + Kiln-AGS/APC + Shark + Hornet + SEAD-Rook | 11 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "FOREMAN SHARK-HUNTER",
                    FACTION_FERRUM,
                    &[
                        ("VET-2 MOLOCH BMPT", FORM_WEDGE),
                        ("FOREMAN KILN AGS", FORM_LINE),
                        ("2X VDV HOUND WOODS", FORM_SPREAD),
                        ("2X CAIMAN ANVIL", FORM_LINE),
                        ("SHARK HORNET SEAD", FORM_WEDGE),
                        ("TOS PION SLEDGE HQ", FORM_SPREAD),
                        ("PIKE OPTICAL EW", FORM_WEDGE),
                    ],
                    &[
                        (32, 1, NO_TRANSPORT, 0), (50, 2, NO_TRANSPORT, 0), (116, 2, NO_TRANSPORT, 0), (118, 2, NO_TRANSPORT, 0), (60, 0, NO_TRANSPORT, 0),
                        (31, 2, NO_TRANSPORT, 1), (109, 2, NO_TRANSPORT, 1), (109, 2, NO_TRANSPORT, 1), (52, 2, NO_TRANSPORT, 1), (40, 2, 43, 1), (110, 1, 42, 1),
                        (48, 0, NO_TRANSPORT, 2), (39, 1, NO_TRANSPORT, 2), (111, 2, NO_TRANSPORT, 2), (111, 2, NO_TRANSPORT, 2),
                        (53, 2, NO_TRANSPORT, 3), (114, 0, NO_TRANSPORT, 3), (114, 1, NO_TRANSPORT, 3),
                        (121, 0, NO_TRANSPORT, 4), (119, 1, NO_TRANSPORT, 4), (120, 1, NO_TRANSPORT, 4),
                        (107, 0, NO_TRANSPORT, 5), (57, 1, NO_TRANSPORT, 5), (117, 1, NO_TRANSPORT, 5), (54, 1, NO_TRANSPORT, 5), (54, 1, NO_TRANSPORT, 5),
                        (45, 0, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 8 #18: CAIMAN SKY-IRON PURGE (49/50 AP | BLITZ + URBAN-FORT 100% SEAD-Immune Shredder/Arrow-10/Static-Mill EW + Vet-2 Moloch/BMPT + TOS + Sledge Smoke + 2x Caiman/Hound/Moth + Anvil KE-21 + Shturm + Shark + Hornet | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "CAIMAN SKY-IRON PURGE",
                    FACTION_FERRUM,
                    &[
                        ("VET-2 MOLOCH BMPT", FORM_WEDGE),
                        ("FOREMAN KILN URBAN", FORM_LINE),
                        ("2X VDV HOUND WOODS", FORM_SPREAD),
                        ("ANVIL SHTURM OVW", FORM_LINE),
                        ("2X CAIMAN MOTH CAV", FORM_WEDGE),
                        ("TOS PION SLEDGE HQ", FORM_SPREAD),
                        ("SHREDDER SHARK WING", FORM_WEDGE),
                    ],
                    &[
                        (32, 1, NO_TRANSPORT, 0), (50, 2, NO_TRANSPORT, 0), (116, 2, NO_TRANSPORT, 0), (58, 1, NO_TRANSPORT, 0), (60, 0, NO_TRANSPORT, 0),
                        (31, 1, NO_TRANSPORT, 1), (109, 2, NO_TRANSPORT, 1), (109, 2, NO_TRANSPORT, 1), (40, 1, 43, 1), (38, 1, 44, 1), (110, 1, 42, 1), (52, 1, NO_TRANSPORT, 1),
                        (48, 0, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2), (111, 1, NO_TRANSPORT, 2),
                        (53, 1, NO_TRANSPORT, 3), (115, 1, NO_TRANSPORT, 3), (49, 0, NO_TRANSPORT, 3),
                        (114, 0, NO_TRANSPORT, 4), (114, 1, NO_TRANSPORT, 4), (45, 0, NO_TRANSPORT, 4),
                        (107, 0, NO_TRANSPORT, 5), (57, 1, NO_TRANSPORT, 5), (117, 1, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5),
                        (118, 1, NO_TRANSPORT, 6), (121, 0, NO_TRANSPORT, 6), (119, 1, NO_TRANSPORT, 6),
                    ],
                ));
            }
            _ => {
                // GEN 1 #2: 1ST GORGON SPEARHEAD (48/50 AP | SPEARHEAD Obsidian Heavy Armor + Chitin Carapace | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "1ST GORGON SPEARHEAD",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON HWY FIST", FORM_WEDGE),
                        ("CHITIN URBAN LINE", FORM_LINE),
                        ("KRAKEN WOODS CELL", FORM_SPREAD),
                        ("STALKER RIDGE OVW", FORM_LINE),
                        ("HYDRA FLANK CAV", FORM_WEDGE),
                        ("REAPER FIREBASE", FORM_SPREAD),
                        ("RAVEN AIR & SAM", FORM_WEDGE),
                    ],
                    &[
                        // [1] Highway Armor Fist: Sovereign Spider CV + Gorgon Heavy-Mech + Hydra Hover-MBT + Basilisk Laser AA + Siphon Supply
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (132, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0), (64, 0, NO_TRANSPORT, 0),
                        // [2] Urban Anchor: Veil Garrison-CV/Carapace + 2x Chitin-Guard/Carapace + Viper Toxin/Shade IFV
                        (122, 1, 128, 1), (124, 1, 128, 1), (124, 1, 128, 1), (69, 1, 74, 1),
                        // [3] Woodland Killbox: Replicants/Shade + Spider-Eye GSR + Widow Sniper + Kraken Close-AT + Vespa MANPADS + Needle SAM
                        (66, 1, 74, 2), (77, 1, NO_TRANSPORT, 2), (76, 2, NO_TRANSPORT, 2), (126, 1, 73, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Stalker KE-23 TD + Razor ATGM + Nightmare Cyber-EW
                        (79, 1, NO_TRANSPORT, 3), (70, 1, 73, 3), (88, 1, NO_TRANSPORT, 3),
                        // [5] River Cavalry: 2nd Hydra Rail-Hover [AMP] + Lynx Stealth-Cav + Mantis Phase
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Cocoon Stealth-FOB + Reaper 155 SPH + Stinger Mortar + Owl Recon UAV
                        (123, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (75, 1, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Echo Sonar UAV + Medusa Radar-SAM + Nightjar VTOL + Raven CAP + Harbinger SEAD
                        (130, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 1 #3: 3RD WIDOW WOODS-STALK (49/50 AP | WOODS-STALK Treeline Stealth Killbox & Phase | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "3RD WIDOW WOODS-STALK",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON AMBUSH FIST", FORM_WEDGE),
                        ("VEIL URBAN GARRISON", FORM_LINE),
                        ("WIDOW WOODS KILLBOX", FORM_SPREAD),
                        ("STALKER RIDGE BOX", FORM_LINE),
                        ("LYNX PHANTOM FLANK", FORM_WEDGE),
                        ("REAPER & STINGER HQ", FORM_SPREAD),
                        ("NIGHTJAR AIR & SAM", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Punch: Sovereign Spider CV + Gorgon Heavy-Mech + Basilisk Laser AA
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        // [2] Urban Garrison: Veil Garrison-CV/Fang + Chitin-Guard/Carapace + Nightmare EW
                        (122, 1, 73, 1), (124, 1, 128, 1), (88, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Killbox: Replicants/Fang + Widow Assassin + Spider-Eye GSR + Kraken Close-AT + Vespa MANPADS + Needle SAM + Scalpel Flechette
                        (66, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (126, 1, 73, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2), (125, 1, 73, 2),
                        // [4] Ridge Crossfire: Stalker KE-23 TD + Razor Stealth ATGM + Phantom Saboteurs
                        (79, 1, NO_TRANSPORT, 3), (70, 1, 73, 3), (78, 2, NO_TRANSPORT, 3),
                        // [5] Flank Stalkers: Hydra Rail-Hover + Lynx Stealth-Cav + Mantis Phase + Harpy Jumpers
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4), (71, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Siphon Supply + Stinger Mortar + Reaper 155 SPH
                        (64, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Parasite Drop-Drone + Owl UAV + Echo Sonar UAV + Medusa SAM + Nightjar + Raven CAP + Harbinger SEAD
                        (65, 0, NO_TRANSPORT, 6), (75, 1, NO_TRANSPORT, 6), (130, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 2 COUNTERS (Forged to BREAK Gen 1 Kings: 3RD MOLOCH, 11TH HUSK, 4TH SYLVAN CITADEL!) ===
                // GEN 2 #4: KRAKEN ERA-BREAKERS (49/50 AP | Anti-Moloch/Paladin 2x Stalker KE-23 + 2x Kraken KE-20 + 2x Nightjar | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "KRAKEN ERA-BREAKERS",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON SABOT FIST", FORM_WEDGE),
                        ("CHITIN URBAN LINE", FORM_LINE),
                        ("KRAKEN WOODS KILL", FORM_SPREAD),
                        ("STALKER RIDGE BOX", FORM_LINE),
                        ("HYDRA FLANK CAV", FORM_WEDGE),
                        ("REAPER RAIL-ARTY", FORM_SPREAD),
                        ("NIGHTJAR AT WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Sovereign Spider CV + Gorgon Heavy-Mech + Basilisk Laser AA + Siphon Supply
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0), (64, 0, NO_TRANSPORT, 0),
                        // [2] Urban Line: Veil Garrison-CV/Carapace + 2x Chitin-Guard/Carapace + Replicants/Shade IFV
                        (122, 1, 128, 1), (124, 1, 128, 1), (124, 1, 128, 1), (66, 1, 74, 1),
                        // [3] Woodland ERA-Killers: 2x Kraken KE-20/Fang + Widow Assassin + Spider-Eye GSR + Vespa MANPADS + Needle SAM
                        (126, 1, 73, 2), (126, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        // [4] Ridge KE-23 Killbox: 2x Stalker KE-23 TD + Razor ATGM/Fang + Nightmare Cyber-EW
                        (79, 1, NO_TRANSPORT, 3), (79, 1, NO_TRANSPORT, 3), (70, 1, 73, 3), (88, 1, NO_TRANSPORT, 3),
                        // [5] River Flank Cav: Hydra Hover-MBT + Lynx Stealth-Cav + Mantis Phase
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Stinger Mortar + Reaper 155mm Rail-SPH + Owl UAV
                        (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5), (75, 1, NO_TRANSPORT, 5),
                        // [7] Air-AT Strike Wing: Parasite Air-Sup + Echo UAV + Medusa SAM + Nightjar AT-VTOL + Harbinger SEAD + Raven CAP
                        (65, 0, NO_TRANSPORT, 6), (130, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 2 #5: APEX NIGHTJAR AIR-CAV (48/50 AP | AIR-CAV Full 5/5 Stealth Air Wing + 2x Chitin Carapace | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "APEX NIGHTJAR AIR-CAV",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON HWY FIST", FORM_WEDGE),
                        ("CHITIN URBAN GUARD", FORM_LINE),
                        ("WIDOW WOODS NET", FORM_SPREAD),
                        ("STALKER RIDGE OVW", FORM_LINE),
                        ("LYNX PHANTOM CAV", FORM_WEDGE),
                        ("REAPER & MORTAR HQ", FORM_SPREAD),
                        ("APEX 5-VTOL WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Sovereign Spider CV + Gorgon Heavy-Mech + Basilisk Laser AA
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        // [2] Urban Guard: Veil Garrison-CV/Fang + 2x Chitin-Guard/Carapace + Banshee/Fang
                        (122, 1, 73, 1), (124, 1, 128, 1), (124, 1, 128, 1), (67, 1, 73, 1),
                        // [3] Woodland Ambush: Replicants/Fang + Widow Assassin + Spider-Eye GSR + Kraken KE-20 + Vespa MANPADS + Needle SAM
                        (66, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (126, 1, 73, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Stalker KE-23 TD + Razor ATGM/Fang + Phantom Saboteurs
                        (79, 1, NO_TRANSPORT, 3), (70, 1, 73, 3), (78, 2, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Hydra Hover-MBT + Lynx Stealth-Cav + Mantis Phase + Harpy Jumpers
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4), (71, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Siphon Supply + Stinger Mortar + Reaper 155 SPH
                        (64, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5),
                        // [7] Full 5/5 Stealth Air Wing: Parasite Air-Sup + Owl UAV + Medusa SAM + 2x Nightjar + Serpent Toxin + Raven CAP + Harbinger SEAD
                        (65, 0, NO_TRANSPORT, 6), (75, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (136, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 2 #6: VIPER TOXIN-SIEGE (50/50 AP | SIEGE-PREP 4-Arty Reaper/Toxin/Panic + Flayer Sonic & Serpent | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "VIPER TOXIN-SIEGE",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON BREACH FIST", FORM_WEDGE),
                        ("VIPER URBAN FLUSH", FORM_LINE),
                        ("SCALPEL WOODS NET", FORM_SPREAD),
                        ("STALKER RIDGE OVW", FORM_LINE),
                        ("PHANTOM FLANK CAV", FORM_WEDGE),
                        ("REAPER TOXIN HQ", FORM_SPREAD),
                        ("SERPENT AIR & SAM", FORM_WEDGE),
                    ],
                    &[
                        // [1] Breach Armor: Sovereign Spider CV + Gorgon Heavy-Mech + Hydra Hover-MBT + Basilisk Laser AA
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (132, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        // [2] Urban Flusher: Veil Garrison-CV/Carapace + Chitin-Guard/Carapace + Banshee/Carapace + Viper Toxin/Shade + Flayer Sonic Walker
                        (122, 1, 128, 1), (124, 1, 128, 1), (67, 1, 128, 1), (69, 1, 74, 1), (82, 1, NO_TRANSPORT, 1),
                        // [3] Woodland Screen: Replicants/Fang + Scalpel Flechette/Fang + Kraken/Fang + Widow + Vespa MANPADS + Needle SAM
                        (66, 1, 73, 2), (125, 1, 73, 2), (126, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Stalker KE-23 TD + Nightmare Cyber-EW
                        (79, 1, NO_TRANSPORT, 3), (88, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Lynx Stealth-Cav + Phantom Saboteurs + Echo Sonar UAV
                        (129, 1, NO_TRANSPORT, 4), (78, 2, NO_TRANSPORT, 4), (130, 1, NO_TRANSPORT, 4),
                        // [6] 3-Arty Bio-Siege Firebase: Cocoon FOB + Siphon Supply + Reaper 155 SPH + Venom Toxin + Stinger Mortar + Owl UAV
                        (123, 0, NO_TRANSPORT, 5), (64, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5), (84, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (75, 1, NO_TRANSPORT, 5),
                        // [7] Air & SAM: Medusa SAM + Serpent Toxin-VTOL + Raven CAP + Nightjar + Harbinger SEAD
                        (134, 1, NO_TRANSPORT, 6), (136, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 3 COUNTERS (Forged using Gen 2's 54% APEX NIGHTJAR Blueprint to HUNT IRON-BREAKER, FORGE-BREAKER, 24TH VDV, 7TH KESTREL!) ===
                // GEN 3 #7: RAVEN SKY-HUNTERS (48/50 AP | AIR-CAV 2x Raven CAP + 4-Layer IADS + 2x Chitin Carapace + Gorgon/Hydra | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "RAVEN SKY-HUNTERS",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON HWY FIST", FORM_WEDGE),
                        ("CHITIN URBAN LINE", FORM_LINE),
                        ("VESPA WOODS IADS", FORM_SPREAD),
                        ("STALKER RIDGE OVW", FORM_LINE),
                        ("HYDRA FLANK CAV", FORM_WEDGE),
                        ("REAPER & STINGER", FORM_SPREAD),
                        ("RAVEN 5-VTOL WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Sovereign Spider CV + Gorgon Heavy-Mech + Basilisk Laser AA
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        // [2] Urban Line: Veil Garrison-CV/Fang + 2x Chitin-Guard/Carapace + Replicants/Shade
                        (122, 1, 73, 1), (124, 1, 128, 1), (124, 1, 128, 1), (66, 1, 74, 1),
                        // [3] Woodland AA Ambush: 2x Vespa MANPADS + Kraken KE-20/Fang + Widow + Spider-Eye GSR + Needle SAM
                        (127, 1, NO_TRANSPORT, 2), (127, 1, NO_TRANSPORT, 2), (126, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Stalker KE-23 TD + Razor Stealth ATGM/Fang + Nightmare Cyber-EW
                        (79, 1, NO_TRANSPORT, 3), (70, 1, 73, 3), (88, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Hydra Hover-MBT + Lynx Stealth-Cav + Mantis Phase + Harpy Jumpers
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4), (71, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Siphon Supply + Stinger Mortar + Reaper 155 SPH
                        (64, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5),
                        // [7] Sky-Hunter Air Wing: Parasite Air-Sup + Owl + Echo UAV + Medusa SAM + 2x Raven CAP + Nightjar + Serpent + Harbinger SEAD
                        (65, 0, NO_TRANSPORT, 6), (75, 1, NO_TRANSPORT, 6), (130, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (136, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 3 #8: SHADE HOVER-STRIKE (49/50 AP | AIR-CAV/RIVER-HOOK Amphib Hydra + Scorpion + Lynx + 5-VTOL Siege Hunter | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "SHADE HOVER-STRIKE",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON HWY FIST", FORM_WEDGE),
                        ("CHITIN SHADE COY", FORM_LINE),
                        ("KRAKEN WOODS CELL", FORM_SPREAD),
                        ("WIDOW RIDGE EYES", FORM_LINE),
                        ("HYDRA HOVER RAID", FORM_WEDGE),
                        ("REAPER & STINGER", FORM_SPREAD),
                        ("NIGHTJAR AIR WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Sovereign Spider CV + Gorgon Heavy-Mech + Hydra Hover-MBT + Basilisk Laser AA
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (132, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        // [2] Urban Line: Veil Garrison-CV/Carapace + 2x Chitin-Guard/Carapace + Viper Toxin/Shade
                        (122, 1, 128, 1), (124, 1, 128, 1), (124, 1, 128, 1), (69, 1, 74, 1),
                        // [3] Woodland Killbox: Replicants/Shade + Kraken/Fang + Spider-Eye GSR + Vespa MANPADS + Needle SAM
                        (66, 1, 74, 2), (126, 1, 73, 2), (77, 1, NO_TRANSPORT, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Stalker KE-23 TD + Widow Assassin + Phantom Saboteurs
                        (79, 1, NO_TRANSPORT, 3), (76, 2, NO_TRANSPORT, 3), (78, 2, NO_TRANSPORT, 3),
                        // [5] High-Speed Amphib Hover Raid: 2nd Hydra Hover-MBT + Scorpion Hover-Tank + Lynx Stealth-Cav + Mantis Phase
                        (132, 1, NO_TRANSPORT, 4), (81, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Siphon Supply + Stinger Mortar + Reaper 155 SPH
                        (64, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5),
                        // [7] 5-VTOL Hunter Wing: Parasite Air-Sup + Owl UAV + Medusa SAM + 2x Nightjar + Serpent + Raven CAP + Harbinger SEAD
                        (65, 0, NO_TRANSPORT, 6), (75, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (136, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 3 #9: GORGON REAPER-FIST (49/50 AP | AIR-CAV Heavy Gorgon + 2x Hydra + Stalker KE-23 + 2x Chitin + 5-VTOL | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "GORGON REAPER-FIST",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON & HYDRA FIST", FORM_WEDGE),
                        ("CHITIN HEAVY URBAN", FORM_LINE),
                        ("KRAKEN WOODS CELL", FORM_SPREAD),
                        ("STALKER KE-23 OVW", FORM_LINE),
                        ("LYNX & PHASE CAV", FORM_WEDGE),
                        ("REAPER & STINGER", FORM_SPREAD),
                        ("APEX STRIKE WING", FORM_WEDGE),
                    ],
                    &[
                        // [1] Heaviest Chimera Armor Fist: Sovereign Spider CV + Gorgon + Hydra Hover-MBT + Basilisk Laser AA + Siphon Supply
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (132, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0), (64, 0, NO_TRANSPORT, 0),
                        // [2] Heavy Urban Carapace Line: Veil CV/Carapace + 2x Chitin-Guard/Carapace + Viper Toxin/Shade
                        (122, 1, 128, 1), (124, 1, 128, 1), (124, 1, 128, 1), (69, 1, 74, 1),
                        // [3] Woodland Killbox: Replicants/Fang + Kraken/Fang + Widow + Spider-Eye GSR + Vespa MANPADS + Needle SAM
                        (66, 1, 73, 2), (126, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        // [4] Ridge KE-23 Overwatch: Stalker KE-23 TD + Scalpel Flechette/Fang
                        (79, 1, NO_TRANSPORT, 3), (125, 1, 73, 3),
                        // [5] Flank Cav: 2nd Hydra Hover-MBT + Lynx Stealth-Cav + Mantis Phase
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Stinger Mortar + Reaper 155 SPH + Owl UAV
                        (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5), (75, 1, NO_TRANSPORT, 5),
                        // [7] 5-VTOL Strike Wing: Parasite Air-Sup + Echo UAV + Medusa SAM + 2x Nightjar + Serpent + Raven CAP + Harbinger SEAD
                        (65, 0, NO_TRANSPORT, 6), (130, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (136, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 4 APEX COUNTERS (Forged to SHATTER Gen 3 Bosses: SKY-IRON FLAK WALL 80%, VDV STORM BLITZ 77%, FORGE-BREAKER 72%!) ===
                // GEN 4 #10: CHITIN IRON-PHALANX (49/50 AP | SPEARHEAD Zero-Air-Feed! 3x Chitin Carapace + Gorgon + 2x Hydra + Stalker KE-23 | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "CHITIN IRON-PHALANX",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON STEEL FIST", FORM_WEDGE),
                        ("3X CARAPACE URBAN", FORM_LINE),
                        ("KRAKEN WOODS TRAP", FORM_SPREAD),
                        ("STALKER KE-23 OVW", FORM_LINE),
                        ("HYDRA & LYNX CAV", FORM_WEDGE),
                        ("REAPER & STINGER", FORM_SPREAD),
                        ("SEAD & CAP SHIELD", FORM_WEDGE),
                    ],
                    &[
                        // [1] Heaviest Ground Armor Fist: Sovereign Spider CV + Gorgon + Hydra + Basilisk Laser AA + Siphon Supply
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (132, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0), (64, 0, NO_TRANSPORT, 0),
                        // [2] Unbreakable 3x Carapace Urban Wall: Veil CV/Carapace + 3x Chitin-Guard/Carapace Heavy-APC + Viper Toxin/Shade
                        (122, 1, 128, 1), (124, 1, 128, 1), (124, 1, 128, 1), (124, 1, 128, 1), (69, 1, 74, 1),
                        // [3] Woodland ERA-Killbox: 2x Kraken KE-20/Fang + Widow + Spider-Eye GSR + Vespa MANPADS + Needle Optical SAM
                        (126, 1, 73, 2), (126, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        // [4] Ridge KE-23 Overwatch: Stalker KE-23 TD + Scalpel Flechette/Fang + Nightmare Cyber-EW
                        (79, 1, NO_TRANSPORT, 3), (125, 1, 73, 3), (88, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: 2nd Hydra Hover-MBT + Lynx Stealth-Cav
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Cocoon Stealth-FOB + Reaper 155 SPH + Stinger Mortar + Venom Toxin + Owl UAV
                        (123, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (84, 0, NO_TRANSPORT, 5), (75, 1, NO_TRANSPORT, 5),
                        // [7] Zero-Feed Counter-Radar/CAP Shield: Medusa 500px SAM + Harbinger SEAD (snipes Pike!) + Raven CAP
                        (134, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 4 #11: REAPER OBSIDIAN-SIEGE (50/50 AP | SIEGE-PREP Anti-Sky-Iron & Forge-Breaker 4/4 Arty + Gorgon/Flayer + 2x Carapace | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "REAPER OBSIDIAN-SIEGE",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON BREACH FIST", FORM_WEDGE),
                        ("FLAYER URBAN CRUSH", FORM_LINE),
                        ("KRAKEN WOODS CELL", FORM_SPREAD),
                        ("STALKER KE-23 OVW", FORM_LINE),
                        ("HYDRA & LYNX CAV", FORM_WEDGE),
                        ("4-ARTY REAPER HQ", FORM_SPREAD),
                        ("SEAD & CAP SHIELD", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Sovereign Spider CV + Gorgon + Hydra + Basilisk Laser AA + Siphon Supply
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (132, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0), (64, 0, NO_TRANSPORT, 0),
                        // [2] Sonic-Toxin Urban Crush: Veil CV/Carapace + 2x Chitin-Guard/Carapace + Flayer Sonic Walker + Viper/Shade + Banshee/Carapace
                        (122, 1, 128, 1), (124, 1, 128, 1), (124, 1, 128, 1), (82, 1, NO_TRANSPORT, 1), (69, 1, 74, 1), (67, 1, 128, 1),
                        // [3] Woodland Killbox: 2x Kraken KE-20/Fang + Widow + Spider-Eye GSR + Vespa MANPADS + Needle Optical SAM
                        (126, 1, 73, 2), (126, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        // [4] Ridge Overwatch: Stalker KE-23 TD + Scalpel Flechette/Fang
                        (79, 1, NO_TRANSPORT, 3), (125, 1, 73, 3),
                        // [5] Flank Cav: 2nd Hydra Hover-MBT + Lynx Stealth-Cav
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4),
                        // [6] 3-Arty Bio-Siege Firebase: Cocoon FOB + Reaper 155 SPH + Venom Toxin + Stinger Mortar + Owl UAV
                        (123, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5), (84, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (75, 1, NO_TRANSPORT, 5),
                        // [7] IADS + SEAD/CAP/AT-VTOL: Medusa SAM + Harbinger SEAD + Raven CAP + Nightjar AT-VTOL
                        (134, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 4 #12: STALKER SABOT-SPEAR (49/50 AP | SPEARHEAD Anti-Moloch & Goliath 2x Stalker KE-23 + Gorgon + 2x Carapace | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "STALKER SABOT-SPEAR",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON SABOT FIST", FORM_WEDGE),
                        ("CHITIN URBAN LINE", FORM_LINE),
                        ("KRAKEN WOODS KILL", FORM_SPREAD),
                        ("2X STALKER KE-23", FORM_LINE),
                        ("LYNX & PHASE CAV", FORM_WEDGE),
                        ("REAPER & STINGER", FORM_SPREAD),
                        ("MEDUSA & SEAD", FORM_WEDGE),
                    ],
                    &[
                        // [1] Armor Fist: Sovereign Spider CV + Gorgon + Mantis-Prime + Basilisk Laser AA + Siphon Supply
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (80, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0), (64, 0, NO_TRANSPORT, 0),
                        // [2] Heavy Urban Line: Veil CV/Carapace + 2x Chitin-Guard/Carapace + Viper Toxin/Shade
                        (122, 1, 128, 1), (124, 1, 128, 1), (124, 1, 128, 1), (69, 1, 74, 1),
                        // [3] Woodland Killbox: 2x Kraken KE-20/Fang + Widow + Spider-Eye GSR + Vespa MANPADS + Needle Optical SAM
                        (126, 1, 73, 2), (126, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        // [4] Dual KE-23 Ridge Killbox: 2x Stalker KE-23 TD + Scalpel Flechette/Fang + Nightmare Cyber-EW
                        (79, 1, NO_TRANSPORT, 3), (79, 1, NO_TRANSPORT, 3), (125, 1, 73, 3), (88, 1, NO_TRANSPORT, 3),
                        // [5] Flank Cav: Lynx Stealth-Cav + Mantis Phase-EMP
                        (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4),
                        // [6] Arty Firebase: Cocoon Stealth-FOB + Reaper 155 SPH + Stinger Mortar + Venom Toxin + Owl UAV
                        (123, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (84, 0, NO_TRANSPORT, 5), (75, 1, NO_TRANSPORT, 5),
                        // [7] Zero-Feed IADS + SEAD/CAP: Medusa SAM + Harbinger SEAD + Raven CAP
                        (134, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // === GEN 5–8 META-BREAKERS (Forged Across 8 Counter-Meta Generations & 5,832-Game Round Robin!) ===
                // GEN 5 #13: WIDOW SOVEREIGN-APEX (49/50 AP | BROAD-FRONT/FLANK-RAID Veil/Fang + 2x Chitin/Carapace + Razor/Fang + 2x Nightjar + Nightmare EW | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "WIDOW SOVEREIGN-APEX",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON AMBUSH FIST", FORM_WEDGE),
                        ("2X CARAPACE VEIL", FORM_LINE),
                        ("WIDOW WOODS KILLBOX", FORM_SPREAD),
                        ("STALKER RIDGE BOX", FORM_LINE),
                        ("HYDRA PHASE FLANK", FORM_WEDGE),
                        ("REAPER CB FIREBASE", FORM_SPREAD),
                        ("APEX AIR & SAM", FORM_WEDGE),
                    ],
                    &[
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        (122, 1, 73, 1), (124, 1, 128, 1), (124, 1, 128, 1), (88, 1, NO_TRANSPORT, 1),
                        (66, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (126, 1, 73, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        (79, 1, NO_TRANSPORT, 3), (70, 1, 73, 3), (78, 2, NO_TRANSPORT, 3),
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4), (71, 1, NO_TRANSPORT, 4),
                        (64, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5),
                        (75, 1, NO_TRANSPORT, 6), (130, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (89, 2, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 5 #14: WIDOW CARAPACE-FANG II (49/50 AP | BROAD-FRONT/FLANK-RAID Veil/Fang + 2x Chitin/Carapace + Viper Neuro-Toxin/Fang + 2x Nightjar | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "WIDOW CARAPACE-FANG II",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON AMBUSH FIST", FORM_WEDGE),
                        ("2X CARAPACE FANG", FORM_LINE),
                        ("WIDOW FANG WOODS", FORM_SPREAD),
                        ("STALKER RIDGE BOX", FORM_LINE),
                        ("HYDRA PHASE FLANK", FORM_WEDGE),
                        ("REAPER CB FIREBASE", FORM_SPREAD),
                        ("APEX AIR & SAM", FORM_WEDGE),
                    ],
                    &[
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        (122, 1, 73, 1), (124, 1, 128, 1), (124, 1, 128, 1), (69, 1, 73, 1), (88, 1, NO_TRANSPORT, 1),
                        (66, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (126, 1, 73, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        (79, 1, NO_TRANSPORT, 3), (78, 2, NO_TRANSPORT, 3),
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4), (71, 1, NO_TRANSPORT, 4),
                        (64, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5),
                        (75, 1, NO_TRANSPORT, 6), (130, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (89, 2, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 6 #15: SOVEREIGN STALKER-TOXIN (49/50 AP | BROAD-FRONT/FLANK-RAID 2x Stalker KE-23 [DEPLOY_RECON] + Viper/Fang + Razor/Fang + Serpent Toxin-VTL | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "SOVEREIGN STALKER-TOXIN",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON AMBUSH FIST", FORM_WEDGE),
                        ("VEIL VIPER CARAPACE", FORM_LINE),
                        ("WIDOW WOODS KILLBOX", FORM_SPREAD),
                        ("2X STALKER RAZOR", FORM_LINE),
                        ("LYNX PHASE FLANK", FORM_WEDGE),
                        ("REAPER CB FIREBASE", FORM_SPREAD),
                        ("SERPENT TOXIN WING", FORM_WEDGE),
                    ],
                    &[
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        (122, 1, 73, 1), (124, 1, 128, 1), (124, 1, 128, 1), (69, 1, 73, 1), (88, 1, NO_TRANSPORT, 1),
                        (66, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (126, 1, 73, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        (79, 1, NO_TRANSPORT, 3), (79, 1, NO_TRANSPORT, 3), (70, 1, 73, 3), (78, 2, NO_TRANSPORT, 3),
                        (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4),
                        (64, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5),
                        (75, 1, NO_TRANSPORT, 6), (130, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (136, 2, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 6 #16: SOVEREIGN SKY-HUNTER (49/50 AP | BROAD-FRONT/FLANK-RAID 2x Raven CAP [DEPLOY_RECON] + Viper/Fang + Razor/Fang + 2x Carapace | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "SOVEREIGN SKY-HUNTER",
                    FACTION_CHIMERA,
                    &[
                        ("GORGON AMBUSH FIST", FORM_WEDGE),
                        ("VEIL VIPER CARAPACE", FORM_LINE),
                        ("WIDOW WOODS KILLBOX", FORM_SPREAD),
                        ("STALKER RAZOR BOX", FORM_LINE),
                        ("HYDRA PHASE FLANK", FORM_WEDGE),
                        ("REAPER CB FIREBASE", FORM_SPREAD),
                        ("2X RAVEN SKY-SWEEP", FORM_WEDGE),
                    ],
                    &[
                        (63, 1, NO_TRANSPORT, 0), (131, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        (122, 1, 73, 1), (124, 1, 128, 1), (124, 1, 128, 1), (69, 1, 73, 1), (88, 1, NO_TRANSPORT, 1),
                        (66, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (126, 1, 73, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        (79, 1, NO_TRANSPORT, 3), (70, 1, 73, 3), (78, 2, NO_TRANSPORT, 3),
                        (132, 1, NO_TRANSPORT, 4), (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4),
                        (64, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5),
                        (75, 1, NO_TRANSPORT, 6), (130, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (135, 2, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 7 #17: HYDRA NIGHTJAR-BREAKER (49/50 AP | BROAD-FRONT/FLANK-RAID 2x Hydra Rail-Hover [AMP] + Stalker KE-23 + Viper/Fang + Razor/Fang + 2x Nightjar | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "HYDRA NIGHTJAR-BREAKER",
                    FACTION_CHIMERA,
                    &[
                        ("2X HYDRA RAIL FIST", FORM_WEDGE),
                        ("VEIL VIPER CARAPACE", FORM_LINE),
                        ("WIDOW WOODS KILLBOX", FORM_SPREAD),
                        ("STALKER RAZOR BOX", FORM_LINE),
                        ("LYNX PHASE FLANK", FORM_WEDGE),
                        ("REAPER CB FIREBASE", FORM_SPREAD),
                        ("2X NIGHTJAR AIR", FORM_WEDGE),
                    ],
                    &[
                        (63, 1, NO_TRANSPORT, 0), (132, 1, NO_TRANSPORT, 0), (132, 2, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        (122, 1, 73, 1), (124, 1, 128, 1), (124, 1, 128, 1), (69, 1, 73, 1), (88, 1, NO_TRANSPORT, 1),
                        (66, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (126, 1, 73, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        (79, 1, NO_TRANSPORT, 3), (70, 1, 73, 3), (78, 2, NO_TRANSPORT, 3),
                        (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4),
                        (64, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5),
                        (75, 1, NO_TRANSPORT, 6), (130, 1, NO_TRANSPORT, 6), (134, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (89, 2, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
                // GEN 8 #18: HYDRA NEEDLE-APEX (49/50 AP | BROAD-FRONT/FLANK-RAID 100% SEAD-Immune [2x Needle Optical SAM] + 2x Spider-Eye GSR + 2x Hydra + 2x Nightjar | 13 CVs)
                list.push(Self::build_regiment_with_platoons(
                    "HYDRA NEEDLE-APEX",
                    FACTION_CHIMERA,
                    &[
                        ("2X HYDRA RAIL FIST", FORM_WEDGE),
                        ("VEIL VIPER CARAPACE", FORM_LINE),
                        ("2X NEEDLE 2X GSR", FORM_SPREAD),
                        ("STALKER RAZOR BOX", FORM_LINE),
                        ("LYNX PHASE FLANK", FORM_WEDGE),
                        ("REAPER CB FIREBASE", FORM_SPREAD),
                        ("2X NIGHTJAR AIR", FORM_WEDGE),
                    ],
                    &[
                        (63, 1, NO_TRANSPORT, 0), (132, 1, NO_TRANSPORT, 0), (132, 2, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 0),
                        (122, 1, 73, 1), (124, 1, 128, 1), (124, 1, 128, 1), (69, 1, 73, 1), (88, 1, NO_TRANSPORT, 1),
                        (66, 1, 73, 2), (76, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 2), (126, 1, 73, 2), (127, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 2),
                        (79, 1, NO_TRANSPORT, 3), (70, 1, 73, 3),
                        (129, 1, NO_TRANSPORT, 4), (68, 2, NO_TRANSPORT, 4),
                        (64, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (133, 0, NO_TRANSPORT, 5),
                        (75, 1, NO_TRANSPORT, 6), (130, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (89, 2, NO_TRANSPORT, 6), (135, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                    ],
                ));
            }
        }
        list
    }

    /// Compact portable Deck Code string (`NO1-<FAC>-<HEX>~<PLT_HEX>-<FORM_HEX>`).
    /// Backward-compatible with legacy `NO1-<FAC>-<HEX>` strings without `~` platoon suffix!
    pub fn encode_code(&self) -> String {
        let mut s = format!("NO1-{:X}-", self.faction);
        for c in &self.cards {
            s.push_str(&format!("{:02X}{:X}{:02X}", c.unit_type, c.vet & 3, c.transport_type));
        }
        s.push('~');
        for c in &self.cards {
            let p_nib = if (c.platoon as usize) < MAX_PLATOONS { c.platoon } else { 0xF };
            s.push_str(&format!("{:X}", p_nib));
        }
        s.push('-');
        for p in &self.platoons {
            s.push_str(&format!("{:X}", p.formation & 0xF));
        }
        s
    }

    pub fn decode_code(code: &str, name: impl Into<String>) -> Result<Self, &'static str> {
        let trimmed = code.trim();
        let rest = trimmed.strip_prefix("NO1-").ok_or("INVALID DECK CODE PREFIX")?;
        let (core_part, plt_part) = match rest.split_once('~') {
            Some((a, b)) => (a, Some(b)),
            None => (rest, None),
        };
        let (fac_s, hex) = core_part.split_once('-').ok_or("MALFORMED DECK CODE")?;
        let faction = u8::from_str_radix(fac_s, 16).map_err(|_| "INVALID FACTION")?;
        if (faction as usize) >= NUM_LAUNCH_FACTIONS || hex.len() % 5 != 0 {
            return Err("INVALID DECK CODE PAYLOAD");
        }
        let mut deck = ArmyDeck::new(name, faction);
        let bytes = hex.as_bytes();
        let mut pos = 0usize;
        while pos + 5 <= bytes.len() {
            let ut = u8::from_str_radix(&hex[pos..pos + 2], 16).map_err(|_| "BAD UNIT HEX")?;
            let vet = u8::from_str_radix(&hex[pos + 2..pos + 3], 16).map_err(|_| "BAD VET HEX")?;
            let trn = u8::from_str_radix(&hex[pos + 3..pos + 5], 16).map_err(|_| "BAD TRN HEX")?;
            deck.add_card(ut, vet, trn)?;
            pos += 5;
        }
        if let Some(pp) = plt_part {
            let (p_hex, f_hex) = match pp.split_once('-') {
                Some((a, b)) => (a, Some(b)),
                None => (pp, None),
            };
            for (idx, ch) in p_hex.chars().enumerate() {
                if idx >= deck.cards.len() {
                    break;
                }
                if let Some(d) = ch.to_digit(16) {
                    deck.cards[idx].platoon = if (d as usize) < MAX_PLATOONS { d as u8 } else { NO_PLATOON };
                }
            }
            if let Some(fh) = f_hex {
                for (idx, ch) in fh.chars().enumerate() {
                    if idx >= MAX_PLATOONS {
                        break;
                    }
                    if let Some(d) = ch.to_digit(16) {
                        deck.platoons[idx].formation = (d as u8).min(FORM_SPREAD);
                    }
                }
            }
        }
        deck.validate()?;
        Ok(deck)
    }

    /// Minimal zero-dependency JSON serialization for `~/.config/neon-order/armies/*.json`.
    pub fn to_json(&self) -> String {
        let esc_name = self.name.replace('\\', "").replace('"', "'");
        let mut out = format!(
            "{{\n  \"name\": \"{}\",\n  \"faction\": {},\n  \"code\": \"{}\",\n  \"platoons\": [\n",
            esc_name,
            self.faction,
            self.encode_code()
        );
        for (i, p) in self.platoons.iter().enumerate() {
            let comma = if i + 1 < MAX_PLATOONS { "," } else { "" };
            let pname = p.name.replace('\\', "").replace('"', "'");
            out.push_str(&format!(
                "    {{\"n\": \"{}\", \"f\": {}}}{}\n",
                pname, p.formation, comma
            ));
        }
        out.push_str("  ],\n  \"cards\": [\n");
        for (i, c) in self.cards.iter().enumerate() {
            let comma = if i + 1 < self.cards.len() { "," } else { "" };
            out.push_str(&format!(
                "    {{\"u\": {}, \"v\": {}, \"t\": {}, \"p\": {}}}{}\n",
                c.unit_type, c.vet, c.transport_type, c.platoon, comma
            ));
        }
        out.push_str("  ]\n}\n");
        out
    }

    pub fn from_json(text: &str) -> Result<Self, &'static str> {
        let find_str = |key: &str| -> Option<String> {
            let pat = format!("\"{}\"", key);
            let idx = text.find(&pat)? + pat.len();
            let rest = &text[idx..];
            let q1 = rest.find('"')? + 1;
            let rest2 = &rest[q1..];
            let q2 = rest2.find('"')?;
            Some(rest2[..q2].to_string())
        };
        let name = find_str("name").unwrap_or_else(|| "SAVED ARMY".to_string());
        if let Some(code) = find_str("code") {
            let mut deck = Self::decode_code(&code, name)?;
            // Restore custom platoon names if present in `"platoons": [...]`
            if let Some(pidx) = text.find("\"platoons\"") {
                let mut rest = &text[pidx..];
                for p in 0..MAX_PLATOONS {
                    let Some(ni) = rest.find("\"n\"") else { break };
                    rest = &rest[ni + 3..];
                    let Some(q1) = rest.find('"') else { break };
                    rest = &rest[q1 + 1..];
                    let Some(q2) = rest.find('"') else { break };
                    let pname = rest[..q2].trim();
                    if !pname.is_empty() {
                        deck.platoons[p].name = pname.to_string();
                    }
                    rest = &rest[q2 + 1..];
                }
            }
            return Ok(deck);
        }
        Err("MISSING DECK CODE IN JSON")
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn armies_dir() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("neon-order").join("armies")
}

#[cfg(target_arch = "wasm32")]
pub fn armies_dir() -> PathBuf {
    PathBuf::from("localStorage://neon-order/armies")
}

fn slugify(name: &str) -> String {
    let mut s = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            s.push(ch.to_ascii_lowercase());
        } else if (ch == ' ' || ch == '-' || ch == '_') && !s.ends_with('_') {
            s.push('_');
        }
    }
    let s = s.trim_matches('_').to_string();
    if s.is_empty() { "army".to_string() } else { s }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_army_to_dir(dir: &Path, deck: &ArmyDeck) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.json", slugify(&deck.name)));
    fs::write(&path, deck.to_json())?;
    Ok(path)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn delete_army_in_dir(dir: &Path, name: &str) -> std::io::Result<()> {
    let path = dir.join(format!("{}.json", slugify(name)));
    if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn combine_with_official_regiments(custom: Vec<ArmyDeck>) -> Vec<ArmyDeck> {
    let mut combined = Vec::with_capacity(custom.len() + NUM_LAUNCH_FACTIONS * OFFICIAL_REGIMENTS_PER_FACTION);
    for fac in 0..NUM_LAUNCH_FACTIONS as u8 {
        for reg in ArmyDeck::faction_regiments(fac) {
            if !custom.iter().any(|d| d.name.eq_ignore_ascii_case(&reg.name)) {
                combined.push(reg);
            }
        }
    }
    combined.extend(custom);
    combined
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_armies_from_dir(dir: &Path) -> Vec<ArmyDeck> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        paths.sort();
        for p in paths {
            if let Ok(txt) = fs::read_to_string(&p) {
                if let Ok(deck) = ArmyDeck::from_json(&txt) {
                    out.push(deck);
                }
            }
        }
    }
    combine_with_official_regiments(out)
}

#[cfg(target_arch = "wasm32")]
const WASM_ARMY_PREFIX: &str = "neon_order_army_";

#[cfg(target_arch = "wasm32")]
fn wasm_storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_army(deck: &ArmyDeck) -> std::io::Result<PathBuf> {
    save_army_to_dir(&armies_dir(), deck)
}

#[cfg(target_arch = "wasm32")]
pub fn save_army(deck: &ArmyDeck) -> std::io::Result<PathBuf> {
    let key = format!("{}{}", WASM_ARMY_PREFIX, slugify(&deck.name));
    if let Some(st) = wasm_storage() {
        let _ = st.set_item(&key, &deck.to_json());
    }
    Ok(PathBuf::from(key))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn delete_army(name: &str) -> std::io::Result<()> {
    delete_army_in_dir(&armies_dir(), name)
}

#[cfg(target_arch = "wasm32")]
pub fn delete_army(name: &str) -> std::io::Result<()> {
    let key = format!("{}{}", WASM_ARMY_PREFIX, slugify(name));
    if let Some(st) = wasm_storage() {
        let _ = st.remove_item(&key);
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_all_armies() -> Vec<ArmyDeck> {
    load_armies_from_dir(&armies_dir())
}

#[cfg(target_arch = "wasm32")]
pub fn load_all_armies() -> Vec<ArmyDeck> {
    let mut custom = Vec::new();
    if let Some(st) = wasm_storage() {
        let len = st.length().unwrap_or(0);
        let mut keys = Vec::new();
        for i in 0..len {
            if let Ok(Some(k)) = st.key(i) {
                if k.starts_with(WASM_ARMY_PREFIX) {
                    keys.push(k);
                }
            }
        }
        keys.sort();
        for k in keys {
            if let Ok(Some(txt)) = st.get_item(&k) {
                if let Ok(deck) = ArmyDeck::from_json(&txt) {
                    custom.push(deck);
                }
            }
        }
    }
    combine_with_official_regiments(custom)
}
