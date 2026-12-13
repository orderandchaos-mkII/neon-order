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

use std::fs;
use std::path::{Path, PathBuf};

use crate::engine::factions::{
    faction_transports, FACTION_AEGIS, FACTION_CHIMERA, FACTION_FERRUM, FACTION_META,
    NUM_LAUNCH_FACTIONS, NUM_UNIT_TYPES, UNIT_DEFS,
};
use crate::engine::types::*;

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

/// Curated faction-authentic 10-Platoon Regiment templates (`0..9` -> hotkeys `1..9, 0`).
pub fn default_platoons_for(faction: u8) -> [PlatoonDef; MAX_PLATOONS] {
    let specs: [(&str, u8); MAX_PLATOONS] = match faction % (NUM_LAUNCH_FACTIONS as u8) {
        FACTION_FERRUM => [
            ("1ST SHOCK ARMOR", FORM_WEDGE),
            ("2ND SWARM COY", FORM_LINE),
            ("3RD SIEGE BREACH", FORM_WEDGE),
            ("4TH TANK GUARD", FORM_LINE),
            ("5TH RECON SCREEN", FORM_SPREAD),
            ("6TH IRON ARTY HQ", FORM_SPREAD),
            ("7TH AIR DEF & HQ", FORM_WEDGE),
            ("RESERVE PLT 8", FORM_LINE),
            ("RESERVE PLT 9", FORM_WEDGE),
            ("RESERVE PLT 0", FORM_PRESERVE),
        ],
        FACTION_CHIMERA => [
            ("1ST KILLER CELL", FORM_WEDGE),
            ("2ND TERROR CELL", FORM_LINE),
            ("3RD PHANTOM CELL", FORM_SPREAD),
            ("4TH AMBUSH & EW", FORM_LINE),
            ("5TH SHADOW RECON", FORM_SPREAD),
            ("6TH TOXIN & HQ", FORM_SPREAD),
            ("7TH APEX AIR", FORM_WEDGE),
            ("RESERVE PLT 8", FORM_LINE),
            ("RESERVE PLT 9", FORM_WEDGE),
            ("RESERVE PLT 0", FORM_PRESERVE),
        ],
        _ => [
            ("1ST ARMOR COY", FORM_WEDGE),
            ("2ND MECH INF COY", FORM_LINE),
            ("3RD CAVALRY PLT", FORM_WEDGE),
            ("4TH STRONGPOINT", FORM_LINE),
            ("5TH RECON & SOF", FORM_SPREAD),
            ("6TH ARTY & HQ", FORM_SPREAD),
            ("7TH AIR & SAM", FORM_WEDGE),
            ("RESERVE PLT 8", FORM_LINE),
            ("RESERVE PLT 9", FORM_WEDGE),
            ("RESERVE PLT 0", FORM_PRESERVE),
        ],
    };
    std::array::from_fn(|i| PlatoonDef::new(specs[i].0, specs[i].1))
}

/// Smart default Regiment Platoon assignment (`0..6`) for any unit type based on combined-arms role.
pub fn default_platoon_for_unit(unit_type: u8) -> u8 {
    if (unit_type as usize) >= NUM_UNIT_TYPES {
        return 0;
    }
    let d = &UNIT_DEFS[unit_type as usize];
    match d.tab {
        TAB_ARM => {
            if d.speed_fp >= 700 || (d.traits & TRAIT_AMPHIBIOUS) != 0 || d.dmg_family == DMG_THERMOBARIC {
                2 // [3] Fast Cavalry / Siege Breach / Flank Armor
            } else if d.range_px >= 340 && d.front_armor <= 10 {
                3 // [4] Long-Range Tank Destroyer Overwatch
            } else {
                0 // [1] Heavy Breakthrough Armor / Shock / Killer Cell
            }
        }
        TAB_INF => {
            if d.range_px >= 320 || d.dmg_family == DMG_HEAT_AT || d.code == "HMG" {
                3 // [4] Strongpoint / AT Ambush
            } else if matches!(d.special, SpecialKind::Jetpack | SpecialKind::Phase)
                || d.dmg_family == DMG_THERMOBARIC
            {
                2 // [3] Cavalry / Siege Breach / Phantom Strike
            } else {
                1 // [2] Core Mechanized Infantry / Swarm / Terror Coy
            }
        }
        TAB_REC => 4, // [5] Forward Recon & SOF / Screen / Shadow Recon
        TAB_ART => 5, // [6] Artillery Battery & HQ
        TAB_AA => {
            if d.is_jammer {
                3 // [4] Strongpoint / Ambush & EW
            } else if d.range_px >= 360 {
                6 // [7] Long-Range SAM & Air Defense
            } else {
                0 // [1] Mobile Flak/Laser AA escorting 1st Armor!
            }
        }
        TAB_VTL => 6, // [7] Air & SEAD Wing
        TAB_LOG => {
            if d.is_command && d.front_armor >= 8 {
                0 // [1] Armored Command Unit leading 1st Armor!
            } else if d.is_command {
                1 // [2] Frontline Mechanized Command Unit!
            } else if (d.traits & TRAIT_SALVAGE) != 0 {
                0 // [1] Salvage Crane backing 1st Shock Armor!
            } else {
                5 // [6] Logistics & Artillery Supply Train!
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
    /// Every starter army is hand-arranged into 7 tactical Combined-Arms Platoons (`[1]..[7]`, hotkeys `1..7`)
    /// with 13 reserve call-in Command Units (2x Light CV + 1x Heavy Armored CV) distributed across HQ & Assault Platoons!
    pub fn starter_deck(faction: u8) -> Self {
        let mut d = match faction % (NUM_LAUNCH_FACTIONS as u8) {
            FACTION_AEGIS => {
                let mut deck = ArmyDeck::new("PAX-0 REGIMENT", FACTION_AEGIS);
                // Tuple: (unit_type, vet, transport_type, platoon_idx 0..6)
                // Platoons: 0=1ST ARMOR COY, 1=2ND MECH INF COY, 2=3RD CAVALRY PLT,
                //           3=4TH STRONGPOINT, 4=5TH RECON & SOF, 5=6TH ARTY & HQ, 6=7TH AIR & SAM
                let picks: [(u8, u8, u8, u8); 29] = [
                    // LOG (4 slots: 1+1+2+2 = 6 AP, 13 Reserve CVs — zero duplicate CMD cards!)
                    (8, 1, 10, 1),            // [2] Praetor CMD CV + Bulwark APC x8 -> 2nd Mech Inf Coy HQ
                    (11, 1, NO_TRANSPORT, 0), // [1] Warden Armored CMD Mech x5 -> 1st Armor Coy HQ
                    (9, 0, NO_TRANSPORT, 0),  // [1] Mule-6 Supply x4 -> 1st Armor Field Supply
                    (12, 0, NO_TRANSPORT, 5), // [6] Aegis Heavy Hauler x2 -> 6th Arty Battery Depot
                    // INF (7 slots: 1+1+1+2+2+2+3 = 12 AP — 7 distinct infantry squads, zero duplicates!)
                    (13, 1, 10, 1),           // [2] Peacekeeper Line + Bulwark APC x7
                    (0, 1, 10, 1),            // [2] Enforcer Breachers + Bulwark APC x6
                    (16, 1, 6, 1),            // [2] Pacifier Arc-Eng + Razorback IFV x6
                    (14, 1, NO_TRANSPORT, 3), // [4] Sentinel Heavy ATGM x5
                    (15, 1, NO_TRANSPORT, 3), // [4] Arbiter Rotary MG x4
                    (1, 1, NO_TRANSPORT, 2),  // [3] Seraph Jumpers x5
                    (2, 2, NO_TRANSPORT, 2),  // [3] Null-Sec Phase x4
                    // REC (4 slots: 1+1+2+2 = 6 AP)
                    (4, 1, NO_TRANSPORT, 4),  // [5] Kestrel Recon UAV x3
                    (3, 1, NO_TRANSPORT, 4),  // [5] Eidolon Snipers x4
                    (17, 1, NO_TRANSPORT, 2), // [3] Argus GSR Scout Car x3 -> Cavalry Flank Eyes
                    (18, 2, NO_TRANSPORT, 4), // [5] Specter Commandos x4
                    // ARM (5 slots: 1+1+2+2+3 = 9 AP)
                    (7, 1, NO_TRANSPORT, 0),  // [1] Vanguard Strider x3
                    (19, 1, NO_TRANSPORT, 0), // [1] Paladin Heavy Rail-Tank x3
                    (20, 1, NO_TRANSPORT, 2), // [3] Lancer Hover-Tank x4 -> Cavalry Flank Armor
                    (21, 1, NO_TRANSPORT, 1), // [2] Bastion Urban Siege-Mech x3 -> Urban Mech Inf Support
                    (22, 1, NO_TRANSPORT, 3), // [4] Javelin Rail-TD x4 -> Strongpoint Overwatch
                    // ART (4 slots: 1+2+2+3 = 8 AP)
                    (23, 0, NO_TRANSPORT, 5), // [6] Whisper 81mm Mortar x3
                    (24, 0, NO_TRANSPORT, 5), // [6] Verdict 155mm SPH x2
                    (25, 0, NO_TRANSPORT, 5), // [6] Shroud Smoke Projector x3
                    (26, 0, NO_TRANSPORT, 5), // [6] Lance Counter-Batt SPG x2
                    // AA/EW (3 slots: 1+1+2 = 4 AP)
                    (27, 1, NO_TRANSPORT, 0), // [1] Halcyon 35mm Radar Flak x3 -> 1st Armor Mobile AA
                    (28, 1, NO_TRANSPORT, 6), // [7] Aegis-SAM Optical x2 -> 7th Air & SAM Umbrella
                    (5, 1, NO_TRANSPORT, 3),  // [4] Siren EW Jammer x3 -> Strongpoint EW Screen
                    // VTL (2 slots: 1+2 = 3 AP) -> Total 48/50 AP, 29 unique units, 13 Reserve CVs!
                    (29, 1, NO_TRANSPORT, 6), // [7] Valkyrie Gunship x2
                    (30, 1, NO_TRANSPORT, 6), // [7] Peregrine SEAD Drone x2
                ];
                for (ut, vet, trn, plt) in picks {
                    let _ = deck.add_card_to_platoon(ut, vet, trn, plt);
                }
                deck
            }
            FACTION_FERRUM => {
                let mut deck = ArmyDeck::new("79TH FOUNDRY REGT", FACTION_FERRUM);
                // Platoons: 0=1ST SHOCK ARMOR, 1=2ND SWARM COY, 2=3RD SIEGE BREACH,
                //           3=4TH TANK GUARD, 4=5TH RECON SCREEN, 5=6TH IRON ARTY HQ, 6=7TH AIR DEF CAS
                let picks: [(u8, u8, u8, u8); 28] = [
                    // LOG (4 slots: 1+1+1+2 = 5 AP, 13 Reserve CVs — zero duplicate CMD cards!)
                    (31, 1, NO_TRANSPORT, 1), // [2] Foreman CMD Track x8 -> 2nd Swarm Coy HQ
                    (32, 1, NO_TRANSPORT, 0), // [1] Foundry CMD Tank x5 -> 1st Shock Armor HQ
                    (33, 0, NO_TRANSPORT, 5), // [6] Hopper Supply Rig x5 -> 6th Iron Arty Reload Rig
                    (34, 0, NO_TRANSPORT, 0), // [1] Reclaimer Salvage Crane x3 -> 1st Shock Wreck Salvage
                    // INF (7 slots: 1+1+1+2+2+2+3 = 12 AP — 7 distinct infantry squads, zero duplicates!)
                    (35, 0, 42, 1),           // [2] Rivet-Husk Swarm + Box-Hauler APC
                    (41, 0, 42, 1),           // [2] Gantry Sappers + Box-Hauler APC
                    (36, 1, 42, 1),           // [2] Overseer MP-Node + Box-Hauler APC
                    (37, 1, 43, 1),           // [2] Slag-Cutters + Boar-2 IFV
                    (38, 1, 44, 2),           // [3] Furnace Thermobaric + Mole Drill-APC
                    (39, 0, NO_TRANSPORT, 3), // [4] Hammer AT-Crew -> 4th Tank Guard AT Wall
                    (40, 1, 43, 2),           // [3] Piston Exosuits + Boar-2 IFV
                    // REC (4 slots: 1+2+3+4 = 10 AP — all 4 distinct FERRUM recon units!)
                    (45, 0, NO_TRANSPORT, 6), // [7] Moth Survey Drone -> 7th Air Def & CAS Recon
                    (46, 0, NO_TRANSPORT, 4), // [5] Bore-Sight Spotter
                    (47, 0, NO_TRANSPORT, 4), // [5] Jackal Scout Car
                    (48, 0, NO_TRANSPORT, 4), // [5] Hound Seismic GSR
                    // ARM (5 slots: 1+1+2+2+2 = 8 AP — all 5 distinct FERRUM armor units!)
                    (49, 1, NO_TRANSPORT, 0), // [1] Crusher-72 MBT -> 1st Shock Armor
                    (50, 1, NO_TRANSPORT, 0), // [1] Moloch-80U ERA -> 1st Shock Armor Lead
                    (51, 1, NO_TRANSPORT, 2), // [3] Goliath Quad Siege Walker -> 3rd Siege Breach
                    (52, 1, NO_TRANSPORT, 2), // [3] Kiln Flame-Tank -> 3rd Siege Breach
                    (53, 1, NO_TRANSPORT, 3), // [4] Anvil Casemate TD -> 4th Tank Guard
                    // ART (4 slots: 1+1+2+2 = 6 AP)
                    (54, 0, NO_TRANSPORT, 5), // [6] Sledge 120mm Mortar
                    (55, 0, NO_TRANSPORT, 5), // [6] Vulcan 152mm SPH
                    (56, 0, NO_TRANSPORT, 5), // [6] Brimstone 220mm MLRS
                    (57, 0, NO_TRANSPORT, 5), // [6] Smelter TOS Thermobaric
                    // AA/EW (3 slots: 1+1+2 = 4 AP)
                    (58, 0, NO_TRANSPORT, 0), // [1] Shredder Quad-23 Flak -> 1st Shock Armor Escort
                    (59, 1, NO_TRANSPORT, 6), // [7] Pike Radar SAM -> 7th Air Def
                    (60, 0, NO_TRANSPORT, 3), // [4] Static-Mill Jammer -> 4th Tank Guard EW
                    // VTL (1 slot: 2 AP) -> Total = 47/50 AP, 28 unique units, 13 Reserve CVs!
                    (61, 1, NO_TRANSPORT, 6), // [7] Wasp Assault Gunship
                ];
                for (ut, vet, trn, plt) in picks {
                    let _ = deck.add_card_to_platoon(ut, vet, trn, plt);
                }
                deck
            }
            _ => {
                let mut deck = ArmyDeck::new("VELVET NULL REGT", FACTION_CHIMERA);
                // Platoons: 0=1ST KILLER CELL, 1=2ND TERROR CELL, 2=3RD PHANTOM CELL,
                //           3=4TH AMBUSH & EW, 4=5TH SHADOW RECON, 5=6TH TOXIN & HQ, 6=7TH APEX AIR
                let picks: [(u8, u8, u8, u8); 29] = [
                    // LOG (4 slots: 1+1+2+2 = 6 AP, 13 Reserve CVs — zero duplicate CMD cards!)
                    (62, 1, NO_TRANSPORT, 1), // [2] Wraith Stealth CMD Bike x8 -> 2nd Terror Cell HQ
                    (63, 1, NO_TRANSPORT, 0), // [1] Sovereign Spider CMD x5 -> 1st Killer Cell HQ
                    (64, 0, NO_TRANSPORT, 5), // [6] Siphon Supply Skiff x4 -> 6th Toxin Arty Resupply
                    (65, 0, NO_TRANSPORT, 6), // [7] Parasite Drop-Drone x3 -> 7th Apex Air Forward Resupply
                    // INF (8 slots: 1+1+1+1+2+2+2+3 = 13 AP — 8 distinct INF units, zero duplicates!)
                    (66, 1, 73, 1),           // [2] Replicant Husks + Fang Buggy
                    (72, 1, 74, 1),           // [2] Mirage Holo-EW + Shade Hover-IFV
                    (67, 1, 73, 1),           // [2] Banshee Psy-Squad + Fang Buggy
                    (68, 2, NO_TRANSPORT, 2), // [3] Mantis Phase-Stalkers -> 3rd Phantom Cell
                    (69, 1, 74, 1),           // [2] Viper Neuro-Toxin + Shade Hover-IFV
                    (70, 1, NO_TRANSPORT, 3), // [4] Razor Stealth ATGM -> 4th Ambush & EW
                    (71, 1, NO_TRANSPORT, 2), // [3] Harpy Jump-Raiders -> 3rd Phantom Cell
                    (74, 1, NO_TRANSPORT, 2), // [3] Shade Hover-IFV (Standalone Fast Recon-Killer)
                    // REC (4 slots: 1+1+1+2 = 5 AP — all 4 distinct CHIMERA recon units!)
                    (75, 1, NO_TRANSPORT, 4), // [5] Owl Whisper-Drone
                    (76, 2, NO_TRANSPORT, 4), // [5] Widow CV-Assassin
                    (77, 1, NO_TRANSPORT, 4), // [5] Spider-Eye GSR Walker
                    (78, 2, NO_TRANSPORT, 2), // [3] Phantom Saboteurs -> 3rd Phantom Cell
                    // ARM (4 slots: 1+2+3+4 = 10 AP)
                    (79, 1, NO_TRANSPORT, 0), // [1] Stalker Tri-Leg TD
                    (80, 1, NO_TRANSPORT, 0), // [1] Mantis-Prime Strider
                    (81, 1, NO_TRANSPORT, 0), // [1] Scorpion Hover-Tank
                    (82, 1, NO_TRANSPORT, 2), // [3] Flayer Sonic Walker -> 3rd Phantom Cell Terror
                    // ART (3 slots: 1+2+3 = 6 AP)
                    (83, 0, NO_TRANSPORT, 5), // [6] Stinger Mortar Buggy
                    (84, 0, NO_TRANSPORT, 5), // [6] Venom Toxin Arty
                    (85, 0, NO_TRANSPORT, 5), // [6] Shriek Panic-MLRS
                    // AA/EW (3 slots: 1+1+2 = 4 AP)
                    (86, 1, NO_TRANSPORT, 3), // [4] Needle Ambush-SAM -> 4th Ambush & EW
                    (87, 1, NO_TRANSPORT, 0), // [1] Basilisk Laser AA -> 1st Killer Cell Mobile AA
                    (88, 1, NO_TRANSPORT, 3), // [4] Nightmare Cyber-EW -> 4th Ambush & EW
                    // VTL (3 slots: 1+1+2 = 4 AP) -> Total 48/50 AP, 29 unique units, 13 Reserve CVs!
                    (89, 1, NO_TRANSPORT, 6), // [7] Nightjar Stealth VTOL
                    (90, 1, NO_TRANSPORT, 6), // [7] Locust Drone Swarm
                    (91, 1, NO_TRANSPORT, 6), // [7] Harbinger SEAD-EW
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

    /// 6 Distinct, Battle-Ready 47-50 AP Combined-Arms Regiments per Launch Faction (18 Total!).
    /// Index 0 is always the canonical `starter_deck(faction)`; indices 1..=5 cover Armor Blitz,
    /// Urban/Siege/Swarm, Airmobile/Hover, Recon-SOF/Ambush, and Artillery/Terror doctrines!
    pub fn faction_regiments(faction: u8) -> Vec<Self> {
        let fac = faction % (NUM_LAUNCH_FACTIONS as u8);
        let mut list = Vec::with_capacity(6);
        list.push(Self::starter_deck(fac));
        match fac {
            FACTION_AEGIS => {
                // 2. 1ST PALADIN ARMOR (48/50 AP | Heavy Armor Blitz | 11 Reserve CVs)
                list.push(Self::build_regiment("1ST PALADIN ARMOR", FACTION_AEGIS, &[
                    (11, 1, NO_TRANSPORT, 0), (11, 1, NO_TRANSPORT, 1), (8, 1, NO_TRANSPORT, 5), (9, 0, NO_TRANSPORT, 0), (12, 0, NO_TRANSPORT, 5),
                    (13, 1, 10, 1), (0, 1, 6, 1), (14, 1, NO_TRANSPORT, 3), (15, 1, NO_TRANSPORT, 3), (16, 1, 6, 1),
                    (4, 1, NO_TRANSPORT, 4), (17, 1, NO_TRANSPORT, 2), (17, 1, NO_TRANSPORT, 4), (3, 1, NO_TRANSPORT, 4),
                    (19, 1, NO_TRANSPORT, 0), (7, 1, NO_TRANSPORT, 0), (7, 1, NO_TRANSPORT, 2), (20, 1, NO_TRANSPORT, 2), (21, 1, NO_TRANSPORT, 1), (22, 1, NO_TRANSPORT, 3),
                    (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5), (24, 0, NO_TRANSPORT, 5),
                    (27, 1, NO_TRANSPORT, 0), (27, 1, NO_TRANSPORT, 2), (28, 1, NO_TRANSPORT, 6), (5, 1, NO_TRANSPORT, 3),
                    (29, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6),
                ]));
                // 3. 4TH URBAN SHIELD (48/50 AP | Urban Siege & Garrison Fortress | 13 Reserve CVs)
                list.push(Self::build_regiment("4TH URBAN SHIELD", FACTION_AEGIS, &[
                    (8, 1, 10, 1), (11, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 1), (12, 0, NO_TRANSPORT, 5),
                    (0, 1, 6, 1), (16, 1, 6, 2), (13, 1, 10, 1), (15, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (1, 1, NO_TRANSPORT, 2), (2, 2, NO_TRANSPORT, 2),
                    (3, 1, NO_TRANSPORT, 4), (18, 2, NO_TRANSPORT, 4), (17, 1, NO_TRANSPORT, 2), (4, 1, NO_TRANSPORT, 4),
                    (21, 1, NO_TRANSPORT, 1), (19, 1, NO_TRANSPORT, 0), (7, 1, NO_TRANSPORT, 0), (22, 1, NO_TRANSPORT, 3), (20, 1, NO_TRANSPORT, 2),
                    (23, 0, NO_TRANSPORT, 5), (24, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5), (26, 0, NO_TRANSPORT, 5),
                    (27, 1, NO_TRANSPORT, 0), (28, 1, NO_TRANSPORT, 6), (5, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 2),
                    (29, 1, NO_TRANSPORT, 6),
                ]));
                // 4. 7TH KESTREL AIR (48/50 AP | Full Air Wing & Rapid Cavalry | 13 Reserve CVs)
                list.push(Self::build_regiment("7TH KESTREL AIR", FACTION_AEGIS, &[
                    (8, 1, 10, 1), (11, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 0), (12, 0, NO_TRANSPORT, 5),
                    (1, 1, NO_TRANSPORT, 2), (1, 1, NO_TRANSPORT, 2), (2, 2, NO_TRANSPORT, 2), (13, 1, 10, 1), (0, 1, 6, 1), (14, 1, NO_TRANSPORT, 3),
                    (4, 1, NO_TRANSPORT, 4), (4, 1, NO_TRANSPORT, 6), (17, 1, NO_TRANSPORT, 0), (18, 2, NO_TRANSPORT, 4), (3, 1, NO_TRANSPORT, 4),
                    (19, 1, NO_TRANSPORT, 0), (20, 1, NO_TRANSPORT, 2), (7, 1, NO_TRANSPORT, 0), (22, 1, NO_TRANSPORT, 3), (21, 1, NO_TRANSPORT, 1),
                    (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5),
                    (27, 1, NO_TRANSPORT, 0), (28, 1, NO_TRANSPORT, 6), (28, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 3),
                    (29, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6), (30, 1, NO_TRANSPORT, 6),
                ]));
                // 5. 9TH EIDOLON SOF (47/50 AP | Forward Stealth Recon & Ambush | 13 Reserve CVs)
                list.push(Self::build_regiment("9TH EIDOLON SOF", FACTION_AEGIS, &[
                    (8, 1, 10, 1), (11, 1, NO_TRANSPORT, 0), (9, 0, NO_TRANSPORT, 5), (12, 0, NO_TRANSPORT, 5),
                    (2, 2, NO_TRANSPORT, 2), (2, 2, NO_TRANSPORT, 2), (1, 1, NO_TRANSPORT, 2), (14, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (13, 1, 10, 1), (0, 1, 6, 1),
                    (3, 1, NO_TRANSPORT, 4), (3, 1, NO_TRANSPORT, 4), (18, 2, NO_TRANSPORT, 4), (18, 2, NO_TRANSPORT, 1), (4, 1, NO_TRANSPORT, 4),
                    (22, 1, NO_TRANSPORT, 3), (22, 1, NO_TRANSPORT, 0), (20, 1, NO_TRANSPORT, 0), (7, 1, NO_TRANSPORT, 0),
                    (24, 0, NO_TRANSPORT, 5), (26, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 5),
                    (5, 1, NO_TRANSPORT, 3), (5, 1, NO_TRANSPORT, 1), (28, 1, NO_TRANSPORT, 6), (27, 1, NO_TRANSPORT, 0),
                    (30, 1, NO_TRANSPORT, 6), (29, 1, NO_TRANSPORT, 6),
                ]));
                // 6. 12TH VERDICT ARTY (48/50 AP | Precision Counter-Battery & Air Umbrella | 13 Reserve CVs)
                list.push(Self::build_regiment("12TH VERDICT ARTY", FACTION_AEGIS, &[
                    (8, 1, 10, 1), (11, 1, NO_TRANSPORT, 0), (12, 0, NO_TRANSPORT, 5), (9, 0, NO_TRANSPORT, 0),
                    (13, 1, 10, 1), (15, 1, NO_TRANSPORT, 3), (15, 1, NO_TRANSPORT, 3), (14, 1, NO_TRANSPORT, 3), (0, 1, 6, 2), (16, 1, 10, 1),
                    (4, 1, NO_TRANSPORT, 4), (3, 1, NO_TRANSPORT, 4), (17, 1, NO_TRANSPORT, 4), (18, 2, NO_TRANSPORT, 2),
                    (19, 1, NO_TRANSPORT, 0), (22, 1, NO_TRANSPORT, 0), (22, 1, NO_TRANSPORT, 3), (21, 1, NO_TRANSPORT, 2), (7, 1, NO_TRANSPORT, 0),
                    (24, 0, NO_TRANSPORT, 5), (26, 0, NO_TRANSPORT, 5), (23, 0, NO_TRANSPORT, 5), (25, 0, NO_TRANSPORT, 2),
                    (27, 1, NO_TRANSPORT, 0), (28, 1, NO_TRANSPORT, 6), (28, 1, NO_TRANSPORT, 6), (5, 1, NO_TRANSPORT, 3), (27, 1, NO_TRANSPORT, 2),
                    (30, 1, NO_TRANSPORT, 6),
                ]));
            }
            FACTION_FERRUM => {
                // 2. 3RD MOLOCH TANKS (48/50 AP | Full 7/7 Armor Tank Fist | 11 Reserve CVs)
                list.push(Self::build_regiment("3RD MOLOCH TANKS", FACTION_FERRUM, &[
                    (32, 1, NO_TRANSPORT, 0), (32, 1, NO_TRANSPORT, 3), (31, 1, NO_TRANSPORT, 6), (34, 0, NO_TRANSPORT, 0), (33, 0, NO_TRANSPORT, 5),
                    (35, 0, 42, 1), (36, 1, 42, 1), (37, 1, 43, 1), (39, 0, NO_TRANSPORT, 3), (40, 1, 43, 2),
                    (45, 0, NO_TRANSPORT, 4), (47, 0, NO_TRANSPORT, 4), (48, 0, NO_TRANSPORT, 4),
                    (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 0), (49, 0, NO_TRANSPORT, 3), (49, 0, NO_TRANSPORT, 2), (51, 1, NO_TRANSPORT, 2), (53, 1, NO_TRANSPORT, 3), (52, 1, NO_TRANSPORT, 2),
                    (54, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5),
                    (58, 0, NO_TRANSPORT, 0), (58, 1, NO_TRANSPORT, 2), (59, 1, NO_TRANSPORT, 6), (60, 0, NO_TRANSPORT, 3),
                    (61, 1, NO_TRANSPORT, 6),
                ]));
                // 3. 11TH HUSK HORDE (49/50 AP | Full 8/8 Overseer Human-Wave Swarm | 13 Reserve CVs)
                list.push(Self::build_regiment("11TH HUSK HORDE", FACTION_FERRUM, &[
                    (31, 1, NO_TRANSPORT, 1), (32, 1, NO_TRANSPORT, 0), (33, 0, NO_TRANSPORT, 5), (34, 0, NO_TRANSPORT, 0),
                    (35, 0, 42, 1), (35, 0, 42, 2), (36, 1, 42, 1), (36, 1, 42, 2), (37, 1, 43, 1), (38, 1, 44, 2), (39, 0, NO_TRANSPORT, 3), (41, 0, 42, 2),
                    (45, 0, NO_TRANSPORT, 4), (46, 0, NO_TRANSPORT, 4), (47, 0, NO_TRANSPORT, 4),
                    (49, 0, NO_TRANSPORT, 0), (49, 0, NO_TRANSPORT, 3), (50, 1, NO_TRANSPORT, 0), (52, 1, NO_TRANSPORT, 2), (53, 1, NO_TRANSPORT, 3), (51, 1, NO_TRANSPORT, 0),
                    (54, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5), (56, 0, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5),
                    (58, 0, NO_TRANSPORT, 0), (59, 1, NO_TRANSPORT, 6), (60, 0, NO_TRANSPORT, 3),
                    (61, 1, NO_TRANSPORT, 6),
                ]));
                // 4. 5TH MOLE SIEGE (49/50 AP | Subterranean Drill & Thermobaric Breach | 13 Reserve CVs)
                list.push(Self::build_regiment("5TH MOLE SIEGE", FACTION_FERRUM, &[
                    (31, 1, NO_TRANSPORT, 1), (31, 1, NO_TRANSPORT, 6), (32, 1, NO_TRANSPORT, 0), (33, 0, NO_TRANSPORT, 5), (34, 0, NO_TRANSPORT, 0),
                    (38, 1, 44, 2), (38, 1, 44, 2), (40, 1, 43, 1), (40, 1, 43, 2), (37, 1, 43, 1), (41, 0, 42, 1), (39, 0, NO_TRANSPORT, 3),
                    (46, 0, NO_TRANSPORT, 4), (48, 0, NO_TRANSPORT, 4), (45, 0, NO_TRANSPORT, 4),
                    (51, 1, NO_TRANSPORT, 0), (52, 1, NO_TRANSPORT, 2), (52, 1, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0), (49, 1, NO_TRANSPORT, 3), (53, 1, NO_TRANSPORT, 3),
                    (57, 0, NO_TRANSPORT, 5), (56, 0, NO_TRANSPORT, 5), (54, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5),
                    (58, 0, NO_TRANSPORT, 0), (59, 1, NO_TRANSPORT, 6), (60, 0, NO_TRANSPORT, 3),
                    (61, 1, NO_TRANSPORT, 6),
                ]));
                // 5. 88TH FOUNDRY ARTY (50/50 AP | Full 6/6 Rocket & Howitzer Barrage | 13 Reserve CVs)
                list.push(Self::build_regiment("88TH FOUNDRY ARTY", FACTION_FERRUM, &[
                    (31, 1, NO_TRANSPORT, 1), (31, 1, NO_TRANSPORT, 6), (32, 1, NO_TRANSPORT, 0), (33, 0, NO_TRANSPORT, 5), (33, 0, NO_TRANSPORT, 5),
                    (35, 0, 42, 1), (36, 1, 42, 1), (39, 0, NO_TRANSPORT, 3), (39, 0, NO_TRANSPORT, 3), (37, 1, 43, 2), (41, 0, NO_TRANSPORT, 1),
                    (46, 0, NO_TRANSPORT, 4), (46, 0, NO_TRANSPORT, 4), (45, 0, NO_TRANSPORT, 4),
                    (53, 1, NO_TRANSPORT, 3), (53, 1, NO_TRANSPORT, 0), (49, 0, NO_TRANSPORT, 0), (50, 1, NO_TRANSPORT, 0),
                    (56, 0, NO_TRANSPORT, 5), (57, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 2), (54, 0, NO_TRANSPORT, 2), (54, 0, NO_TRANSPORT, 2),
                    (59, 1, NO_TRANSPORT, 6), (59, 1, NO_TRANSPORT, 6), (58, 0, NO_TRANSPORT, 0), (60, 0, NO_TRANSPORT, 3),
                    (61, 1, NO_TRANSPORT, 6),
                ]));
                // 6. 24TH JACKAL RAID (48/50 AP | Motorized Flank & Double Wasp Gunships | 13 Reserve CVs)
                list.push(Self::build_regiment("24TH JACKAL RAID", FACTION_FERRUM, &[
                    (31, 1, NO_TRANSPORT, 1), (31, 1, NO_TRANSPORT, 6), (32, 1, NO_TRANSPORT, 0), (33, 0, NO_TRANSPORT, 5), (34, 0, NO_TRANSPORT, 0),
                    (37, 1, 43, 1), (37, 1, 43, 2), (38, 1, 44, 2), (40, 1, 43, 1), (39, 0, NO_TRANSPORT, 3), (35, 0, 42, 1),
                    (47, 0, NO_TRANSPORT, 4), (47, 0, NO_TRANSPORT, 2), (45, 0, NO_TRANSPORT, 4), (48, 0, NO_TRANSPORT, 4),
                    (49, 1, NO_TRANSPORT, 0), (49, 0, NO_TRANSPORT, 0), (52, 1, NO_TRANSPORT, 2), (53, 1, NO_TRANSPORT, 3), (50, 1, NO_TRANSPORT, 0),
                    (54, 0, NO_TRANSPORT, 5), (55, 0, NO_TRANSPORT, 5), (56, 0, NO_TRANSPORT, 5),
                    (58, 0, NO_TRANSPORT, 0), (59, 1, NO_TRANSPORT, 6), (60, 0, NO_TRANSPORT, 3),
                    (61, 1, NO_TRANSPORT, 6), (61, 1, NO_TRANSPORT, 6),
                ]));
            }
            _ => {
                // 2. APEX NIGHTJAR AIR (48/50 AP | Full 5/5 Air Wing & Jump Raiders | 13 Reserve CVs)
                list.push(Self::build_regiment("APEX NIGHTJAR AIR", FACTION_CHIMERA, &[
                    (62, 1, NO_TRANSPORT, 1), (62, 1, NO_TRANSPORT, 5), (63, 1, NO_TRANSPORT, 0), (65, 0, NO_TRANSPORT, 6), (64, 0, NO_TRANSPORT, 5),
                    (71, 1, NO_TRANSPORT, 2), (71, 1, NO_TRANSPORT, 2), (68, 2, NO_TRANSPORT, 2), (66, 1, 73, 1), (69, 1, 74, 1), (70, 1, NO_TRANSPORT, 3), (67, 1, 73, 1),
                    (75, 1, NO_TRANSPORT, 4), (75, 1, NO_TRANSPORT, 4), (76, 2, NO_TRANSPORT, 4), (77, 1, NO_TRANSPORT, 4), (78, 2, NO_TRANSPORT, 2),
                    (81, 1, NO_TRANSPORT, 0), (80, 1, NO_TRANSPORT, 0), (79, 1, NO_TRANSPORT, 0),
                    (83, 0, NO_TRANSPORT, 5), (85, 0, NO_TRANSPORT, 5),
                    (86, 1, NO_TRANSPORT, 3), (87, 1, NO_TRANSPORT, 0), (88, 1, NO_TRANSPORT, 3),
                    (89, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6), (90, 1, NO_TRANSPORT, 6), (90, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                ]));
                // 3. WIDOW HUNTER CELL (49/50 AP | Full 6/6 Stealth Recon & CV-Assassin Ambush | 13 Reserve CVs)
                list.push(Self::build_regiment("WIDOW HUNTER CELL", FACTION_CHIMERA, &[
                    (62, 1, NO_TRANSPORT, 1), (62, 1, NO_TRANSPORT, 5), (63, 1, NO_TRANSPORT, 0), (64, 0, NO_TRANSPORT, 5), (65, 0, NO_TRANSPORT, 6),
                    (68, 2, NO_TRANSPORT, 2), (68, 2, NO_TRANSPORT, 2), (70, 1, NO_TRANSPORT, 3), (70, 1, NO_TRANSPORT, 3), (72, 1, NO_TRANSPORT, 3), (66, 1, 73, 1), (71, 1, NO_TRANSPORT, 2),
                    (76, 2, NO_TRANSPORT, 4), (76, 2, NO_TRANSPORT, 4), (78, 2, NO_TRANSPORT, 2), (78, 2, NO_TRANSPORT, 4), (75, 1, NO_TRANSPORT, 4), (77, 1, NO_TRANSPORT, 1),
                    (79, 1, NO_TRANSPORT, 0), (79, 1, NO_TRANSPORT, 0), (80, 1, NO_TRANSPORT, 0),
                    (83, 0, NO_TRANSPORT, 5), (84, 0, NO_TRANSPORT, 5),
                    (86, 1, NO_TRANSPORT, 3), (86, 1, NO_TRANSPORT, 1), (87, 1, NO_TRANSPORT, 0), (88, 1, NO_TRANSPORT, 1),
                    (89, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6), (90, 1, NO_TRANSPORT, 6),
                ]));
                // 4. MANTIS WALKERS (49/50 AP | Heavy Spider-Walker & Laser AA Pack | 11 Reserve CVs)
                list.push(Self::build_regiment("MANTIS WALKERS", FACTION_CHIMERA, &[
                    (63, 1, NO_TRANSPORT, 0), (63, 1, NO_TRANSPORT, 1), (62, 1, NO_TRANSPORT, 5), (64, 0, NO_TRANSPORT, 0), (65, 0, NO_TRANSPORT, 6),
                    (66, 1, 74, 1), (69, 1, 74, 1), (67, 1, 73, 1), (68, 2, NO_TRANSPORT, 2), (70, 1, NO_TRANSPORT, 3), (71, 1, NO_TRANSPORT, 2),
                    (77, 1, NO_TRANSPORT, 4), (77, 1, NO_TRANSPORT, 2), (75, 1, NO_TRANSPORT, 4), (76, 2, NO_TRANSPORT, 4),
                    (80, 1, NO_TRANSPORT, 0), (80, 1, NO_TRANSPORT, 2), (79, 1, NO_TRANSPORT, 0), (81, 1, NO_TRANSPORT, 3),
                    (83, 0, NO_TRANSPORT, 5), (84, 0, NO_TRANSPORT, 5), (85, 0, NO_TRANSPORT, 5),
                    (87, 1, NO_TRANSPORT, 0), (87, 1, NO_TRANSPORT, 2), (86, 1, NO_TRANSPORT, 3), (88, 1, NO_TRANSPORT, 3),
                    (89, 1, NO_TRANSPORT, 6), (90, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                ]));
                // 5. BANSHEE TERROR (48/50 AP | Full 4/4 Toxin/Panic Arty & Psy-Warfare | 13 Reserve CVs)
                list.push(Self::build_regiment("BANSHEE TERROR", FACTION_CHIMERA, &[
                    (62, 1, NO_TRANSPORT, 1), (63, 1, NO_TRANSPORT, 0), (64, 0, NO_TRANSPORT, 5), (65, 0, NO_TRANSPORT, 6),
                    (67, 1, 73, 1), (67, 1, 73, 2), (69, 1, 74, 1), (69, 1, 74, 2), (72, 1, NO_TRANSPORT, 3), (70, 1, NO_TRANSPORT, 3), (66, 1, 73, 1), (71, 1, NO_TRANSPORT, 2),
                    (75, 1, NO_TRANSPORT, 4), (76, 2, NO_TRANSPORT, 4), (78, 2, NO_TRANSPORT, 2), (77, 1, NO_TRANSPORT, 4),
                    (82, 1, NO_TRANSPORT, 2), (79, 1, NO_TRANSPORT, 0), (80, 1, NO_TRANSPORT, 0),
                    (84, 0, NO_TRANSPORT, 5), (85, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 5), (83, 0, NO_TRANSPORT, 2),
                    (88, 1, NO_TRANSPORT, 3), (87, 1, NO_TRANSPORT, 0), (86, 1, NO_TRANSPORT, 6),
                    (90, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6), (89, 1, NO_TRANSPORT, 6),
                ]));
                // 6. SHADE HOVER BLITZ (50/50 AP | High-Speed Hover-IFV & Scorpion Blitz | 13 Reserve CVs)
                list.push(Self::build_regiment("SHADE HOVER BLITZ", FACTION_CHIMERA, &[
                    (62, 1, NO_TRANSPORT, 1), (63, 1, NO_TRANSPORT, 0), (64, 0, NO_TRANSPORT, 5), (65, 0, NO_TRANSPORT, 6),
                    (66, 1, 74, 1), (66, 1, 74, 2), (72, 1, 74, 1), (69, 1, 74, 1), (67, 1, 73, 1), (71, 1, NO_TRANSPORT, 2), (70, 1, NO_TRANSPORT, 3), (68, 2, NO_TRANSPORT, 2),
                    (75, 1, NO_TRANSPORT, 4), (76, 2, NO_TRANSPORT, 4), (77, 1, NO_TRANSPORT, 4), (78, 2, NO_TRANSPORT, 2), (75, 1, NO_TRANSPORT, 6),
                    (81, 1, NO_TRANSPORT, 0), (81, 1, NO_TRANSPORT, 0), (80, 1, NO_TRANSPORT, 0), (82, 1, NO_TRANSPORT, 3),
                    (83, 0, NO_TRANSPORT, 5), (85, 0, NO_TRANSPORT, 5),
                    (87, 1, NO_TRANSPORT, 0), (86, 1, NO_TRANSPORT, 3), (88, 1, NO_TRANSPORT, 3),
                    (89, 1, NO_TRANSPORT, 6), (90, 1, NO_TRANSPORT, 6), (90, 1, NO_TRANSPORT, 6), (91, 1, NO_TRANSPORT, 6),
                ]));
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

pub fn armies_dir() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("neon-order").join("armies")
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

pub fn save_army_to_dir(dir: &Path, deck: &ArmyDeck) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.json", slugify(&deck.name)));
    fs::write(&path, deck.to_json())?;
    Ok(path)
}

pub fn delete_army_in_dir(dir: &Path, name: &str) -> std::io::Result<()> {
    let path = dir.join(format!("{}.json", slugify(name)));
    if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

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
    // Always include all 18 official combined-arms Regiments (6 per launch faction!) first
    // unless overridden by a saved deck of the exact same name, followed by custom saved decks!
    let mut combined = Vec::with_capacity(out.len() + NUM_LAUNCH_FACTIONS * 6);
    for fac in 0..NUM_LAUNCH_FACTIONS as u8 {
        for reg in ArmyDeck::faction_regiments(fac) {
            if !out.iter().any(|d| d.name.eq_ignore_ascii_case(&reg.name)) {
                combined.push(reg);
            }
        }
    }
    combined.extend(out);
    combined
}

pub fn save_army(deck: &ArmyDeck) -> std::io::Result<PathBuf> {
    save_army_to_dir(&armies_dir(), deck)
}

pub fn delete_army(name: &str) -> std::io::Result<()> {
    delete_army_in_dir(&armies_dir(), name)
}

pub fn load_all_armies() -> Vec<ArmyDeck> {
    load_armies_from_dir(&armies_dir())
}
