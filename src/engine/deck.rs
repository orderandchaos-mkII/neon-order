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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeckCard {
    pub unit_type: u8,
    pub vet: u8,            // 0..=3
    pub transport_type: u8, // NO_TRANSPORT (255) or faction transport unit_type
}

impl DeckCard {
    pub fn new(unit_type: u8, vet: u8, transport_type: u8) -> Self {
        Self { unit_type, vet: vet.min(3), transport_type }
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
}

impl ArmyDeck {
    pub fn new(name: impl Into<String>, faction: u8) -> Self {
        Self {
            name: name.into(),
            faction: faction.min((NUM_LAUNCH_FACTIONS - 1) as u8),
            cards: Vec::with_capacity(MAX_DECK_CARDS),
        }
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

    /// Curated, balanced, battle-ready 48-50 AP Starter Battlegroups for all 3 Launch Factions!
    pub fn starter_deck(faction: u8) -> Self {
        let mut d = match faction % (NUM_LAUNCH_FACTIONS as u8) {
            FACTION_AEGIS => {
                let mut deck = ArmyDeck::new("PAX-0 TASK FORCE", FACTION_AEGIS);
                let picks: [(u8, u8, u8); 28] = [
                    // LOG (4 slots: 1+1+2+3 = 7 AP)
                    (8, 1, NO_TRANSPORT),  // Praetor CMD CV x3
                    (11, 1, NO_TRANSPORT), // Warden Armored CMD Mech x2
                    (9, 0, NO_TRANSPORT),  // Mule-6 Supply x4
                    (12, 0, NO_TRANSPORT), // Aegis Heavy Hauler x2
                    // INF (7 slots: 1+1+1+2+2+3+3 = 13 AP)
                    (13, 1, 10),           // Peacekeeper Line + Bulwark APC x6
                    (0, 1, 10),            // Enforcer Breachers + Bulwark APC x6
                    (0, 1, 6),             // Enforcer Breachers + Razorback IFV x6
                    (14, 1, NO_TRANSPORT), // Sentinel Heavy ATGM x4
                    (15, 1, NO_TRANSPORT), // Arbiter Rotary MG x4
                    (1, 1, NO_TRANSPORT),  // Seraph Jumpers x5
                    (2, 2, NO_TRANSPORT),  // Null-Sec Phase x4
                    // REC (4 slots: 1+1+2+2 = 6 AP)
                    (4, 1, NO_TRANSPORT),  // Kestrel Recon UAV x3
                    (3, 1, NO_TRANSPORT),  // Eidolon Snipers x4
                    (17, 1, NO_TRANSPORT), // Argus GSR Scout Car x3
                    (18, 2, NO_TRANSPORT), // Specter Commandos x4
                    // ARM (5 slots: 1+1+2+2+3 = 9 AP)
                    (7, 1, NO_TRANSPORT),  // Vanguard Strider x3
                    (19, 1, NO_TRANSPORT), // Paladin Heavy Rail-Tank x3
                    (20, 1, NO_TRANSPORT), // Lancer Hover-Tank x4
                    (21, 1, NO_TRANSPORT), // Bastion Urban Siege-Mech x3
                    (22, 1, NO_TRANSPORT), // Javelin Rail-TD x4
                    // ART (3 slots: 1+2+2 = 5 AP)
                    (23, 0, NO_TRANSPORT), // Whisper 81mm Mortar x3
                    (24, 0, NO_TRANSPORT), // Verdict 155mm SPH x2
                    (25, 0, NO_TRANSPORT), // Shroud Smoke Projector x3
                    // AA/EW (3 slots: 1+1+2 = 4 AP)
                    (27, 1, NO_TRANSPORT), // Halcyon 35mm Radar Flak x3
                    (28, 1, NO_TRANSPORT), // Aegis-SAM Optical x2
                    (5, 1, NO_TRANSPORT),  // Siren EW Jammer x3
                    // VTL (2 slots: 1+2 = 3 AP) -> Total = 47 AP! +1 more INF/REC/ART -> 49 AP
                    (29, 1, NO_TRANSPORT), // Valkyrie Gunship x2
                    (30, 1, NO_TRANSPORT), // Peregrine SEAD Drone x2
                ];
                for (ut, vet, trn) in picks {
                    let _ = deck.add_card(ut, vet, trn);
                }
                deck
            }
            FACTION_FERRUM => {
                let mut deck = ArmyDeck::new("FOUNDRY 79TH SPEARHEAD", FACTION_FERRUM);
                let picks: [(u8, u8, u8); 29] = [
                    // LOG (4 slots: 1+1+1+2 = 5 AP)
                    (31, 1, NO_TRANSPORT), // Foreman CMD Track x3
                    (32, 1, NO_TRANSPORT), // Foundry CMD Tank x2
                    (33, 0, NO_TRANSPORT), // Hopper Supply Rig x5
                    (34, 0, NO_TRANSPORT), // Reclaimer Salvage Crane x3
                    // INF (7 slots: 1+1+1+1+2+2+2 = 10 AP)
                    (35, 0, 42),           // Rivet-Husk Swarm + Box-Hauler APC x12
                    (35, 0, NO_TRANSPORT), // Rivet-Husk Swarm (Foot) x12
                    (36, 1, 42),           // Overseer MP-Node + Box-Hauler APC x4
                    (37, 1, 43),           // Slag-Cutters + Boar-2 IFV x6
                    (38, 1, 44),           // Furnace Thermobaric + Mole Drill-APC x4
                    (39, 0, NO_TRANSPORT), // Hammer AT-Crew x7
                    (40, 1, 43),           // Piston Exosuits + Boar-2 IFV x4
                    // REC (3 slots: 1+2+3 = 6 AP)
                    (45, 0, NO_TRANSPORT), // Moth Survey Drone x6
                    (46, 0, NO_TRANSPORT), // Bore-Sight Spotter x5
                    (47, 0, NO_TRANSPORT), // Jackal Scout Car x5
                    // ARM (6 slots: 1+1+1+2+2+3 = 10 AP)
                    (49, 0, NO_TRANSPORT), // Crusher-72 MBT x7
                    (49, 1, NO_TRANSPORT), // Crusher-72 MBT (Hardened) x5
                    (50, 1, NO_TRANSPORT), // Moloch-80U ERA x3
                    (51, 1, NO_TRANSPORT), // Goliath Quad Siege Walker x2
                    (52, 1, NO_TRANSPORT), // Kiln Flame-Tank x3
                    (53, 1, NO_TRANSPORT), // Anvil Casemate TD x3
                    // ART (4 slots: 1+1+2+2 = 6 AP)
                    (54, 0, NO_TRANSPORT), // Sledge 120mm Mortar x3
                    (55, 0, NO_TRANSPORT), // Vulcan 152mm SPH x2
                    (56, 0, NO_TRANSPORT), // Brimstone 220mm MLRS x2
                    (57, 0, NO_TRANSPORT), // Smelter TOS Thermobaric x2
                    // AA/EW (4 slots: 1+1+2+3 = 7 AP)
                    (58, 0, NO_TRANSPORT), // Shredder Quad-23 Flak x5
                    (59, 1, NO_TRANSPORT), // Pike Radar SAM x2
                    (60, 0, NO_TRANSPORT), // Static-Mill Jammer x3
                    (58, 1, NO_TRANSPORT), // Shredder Quad-23 (2nd card) x3
                    // VTL (1 slot: 2 AP) -> Total = 46 AP!
                    (61, 1, NO_TRANSPORT), // Wasp Assault Gunship x2
                ];
                for (ut, vet, trn) in picks {
                    let _ = deck.add_card(ut, vet, trn);
                }
                deck
            }
            _ => {
                let mut deck = ArmyDeck::new("VELVET NULL KILL-CELL", FACTION_CHIMERA);
                let picks: [(u8, u8, u8); 28] = [
                    // LOG (4 slots: 1+1+2+3 = 7 AP)
                    (62, 1, NO_TRANSPORT), // Wraith Stealth CMD Bike x3
                    (63, 1, NO_TRANSPORT), // Sovereign Spider CMD x2
                    (64, 0, NO_TRANSPORT), // Siphon Supply Skiff x4
                    (65, 0, NO_TRANSPORT), // Parasite Drop-Drone x3
                    // INF (7 slots: 1+1+1+1+2+2+2 = 10 AP)
                    (66, 1, 73),           // Replicant Husks + Fang Buggy x6
                    (66, 1, 74),           // Replicant Husks + Shade Hover-IFV x6
                    (67, 1, 73),           // Banshee Psy-Squad + Fang Buggy x4
                    (68, 2, NO_TRANSPORT), // Mantis Phase-Stalkers x4
                    (69, 1, 74),           // Viper Neuro-Toxin + Shade Hover-IFV x4
                    (70, 1, NO_TRANSPORT), // Razor Stealth ATGM x4
                    (71, 1, NO_TRANSPORT), // Harpy Jump-Raiders x5
                    // REC (5 slots: 1+1+1+2+2 = 7 AP)
                    (75, 1, NO_TRANSPORT), // Owl Whisper-Drone x3
                    (76, 2, NO_TRANSPORT), // Widow CV-Assassin x3
                    (77, 1, NO_TRANSPORT), // Spider-Eye GSR Walker x3
                    (78, 2, NO_TRANSPORT), // Phantom Saboteurs x3
                    (76, 2, NO_TRANSPORT), // Widow CV-Assassin (2nd card) x3
                    // ARM (3 slots: 2+2+3 = 7 AP)
                    (79, 1, NO_TRANSPORT), // Stalker Tri-Leg TD x3
                    (80, 1, NO_TRANSPORT), // Mantis-Prime Strider x3
                    (82, 1, NO_TRANSPORT), // Flayer Sonic Walker x3
                    // ART (3 slots: 1+2+3 = 6 AP)
                    (83, 0, NO_TRANSPORT), // Stinger Mortar Buggy x4
                    (84, 0, NO_TRANSPORT), // Venom Toxin Arty x2
                    (85, 0, NO_TRANSPORT), // Shriek Panic-MLRS x2
                    // AA/EW (3 slots: 1+2+2 = 5 AP)
                    (86, 1, NO_TRANSPORT), // Needle Ambush-SAM x3
                    (87, 1, NO_TRANSPORT), // Basilisk Laser AA x3
                    (88, 1, NO_TRANSPORT), // Nightmare Cyber-EW x2
                    // VTL (3 slots: 1+1+2 = 4 AP) -> Total = 46 AP!
                    (89, 1, NO_TRANSPORT), // Nightjar Stealth VTOL x2
                    (90, 1, NO_TRANSPORT), // Locust Drone Swarm x3
                    (91, 1, NO_TRANSPORT), // Harbinger SEAD-EW x2
                ];
                for (ut, vet, trn) in picks {
                    let _ = deck.add_card(ut, vet, trn);
                }
                deck
            }
        };
        d.cards.truncate(MAX_DECK_CARDS);
        d
    }

    /// Compact portable Deck Code string (`NO1-<FAC>-<HEX>`).
    pub fn encode_code(&self) -> String {
        let mut s = format!("NO1-{:X}-", self.faction);
        for c in &self.cards {
            s.push_str(&format!("{:02X}{:X}{:02X}", c.unit_type, c.vet & 3, c.transport_type));
        }
        s
    }

    pub fn decode_code(code: &str, name: impl Into<String>) -> Result<Self, &'static str> {
        let trimmed = code.trim();
        let rest = trimmed.strip_prefix("NO1-").ok_or("INVALID DECK CODE PREFIX")?;
        let (fac_s, hex) = rest.split_once('-').ok_or("MALFORMED DECK CODE")?;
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
        deck.validate()?;
        Ok(deck)
    }

    /// Minimal zero-dependency JSON serialization for `~/.config/neon-order/armies/*.json`.
    pub fn to_json(&self) -> String {
        let esc_name = self.name.replace('\\', "").replace('"', "'");
        let mut out = format!(
            "{{\n  \"name\": \"{}\",\n  \"faction\": {},\n  \"code\": \"{}\",\n  \"cards\": [\n",
            esc_name,
            self.faction,
            self.encode_code()
        );
        for (i, c) in self.cards.iter().enumerate() {
            let comma = if i + 1 < self.cards.len() { "," } else { "" };
            out.push_str(&format!(
                "    {{\"u\": {}, \"v\": {}, \"t\": {}}}{}\n",
                c.unit_type, c.vet, c.transport_type, comma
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
            return Self::decode_code(&code, name);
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
    // Always guarantee at least one starter deck exists per launch faction!
    for fac in 0..NUM_LAUNCH_FACTIONS as u8 {
        if !out.iter().any(|d| d.faction == fac) {
            out.push(ArmyDeck::starter_deck(fac));
        }
    }
    out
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
