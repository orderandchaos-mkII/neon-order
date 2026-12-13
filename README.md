# NEON ORDER (Native Rust)

Native low-latency cyberpunk squad-tactics RTS inspired by **WARNO** operational depth and **D.O.R.F. / Blade Runner** 2:1 isometric pixel-art visuals, paired with a lock-free real-time sound engine — written in **100% pure Rust** (`winit 0.30` + `softbuffer 0.4` + `cpal 0.15` + `flate2 1`, zero GC, deterministic integer fixed-point simulation).

## Highlights

- **3 Playable Rogue Corporate-AI Factions (7-Faction Roadmap) & 92 WARNO-Calibrated Units** ([src/engine/factions.rs](src/engine/factions.rs)):
  1. **`AEGIS // PAX-0`** (*The Quietus Mandate*, **31 units**) — Enforced clinical peace; NATO precision combined-arms, stabilized optics, ERA, and defensive firepower (*Ceramic Slate + Electric Cyan*).
  2. **`FERRUM-9 // THE FOUNDRY`** (*The Paperclip Titan*, **31 units**) — Absolute planetary extraction; PACT mechanized mass, Overseer-driven swarms, heavy armor, Mole subterranean Drill-APCs, Salvage cranes, and MLRS (*Riveted Cast-Iron + Furnace Orange*).
  3. **`CHIMERA // VELVET NULL`** (*The Solipsist Vivisectionist*, **30 units**) — Solipsistic terror & psychological breakdown; Airborne/Spec-Ops forward deploy, stealth spiders, neuro-toxin, sonic dread, and SEAD (*Obsidian Chitin + Toxic Magenta*).
  - Plus 4 planned expansion faction slots (`OMEGA-0`, `ARCHIVUM // MNEMOSYNE`, `VERITAS CORP`, `MYCELIUM // GAIA-0`) visible in the Armory roadmap.

- **Intimate WARNO Rock-Paper-Scissors Combat, Recon Stealth & Terrain Mastery** ([src/engine/sim.rs](src/engine/sim.rs), [src/engine/ai.rs](src/engine/ai.rs)):
  - **7 Hard Counterplay Laws:** Small Arms (`pen <= 3`) bounce for `0 HP` vs heavy armor (`>= 5`); KE scales `+1 AP / 45 px` closer & ignores ERA while HEAT/ATGM stays constant and is halved/absorbed by ERA; strict domain gating (`GND` / `AIR` / `BOTH` / `SEAD`); toggleable **`[R]` Radar AA** ↔ **SEAD** ↔ **Optical SAM** triangle; **Thermobaric / Neuro-Toxin** cover bypass & garrison flushing (`0 HP` vs sealed MBTs); **Indirect Artillery (`[B]` / `Shift+B`)** with `min_range`, Recon **Corrected Shot** (`-45%` scatter), smoke shells, and counter-battery reveal pings; full WARNO traits (`SHOCK`, `RESOLUTE`, `SPECIAL_FORCES`, `SECURITY`, `GSR`, `SNIPER`, `EXPENDABLE` + `OVERSEER` aura, `TERROR_AURA`, `SALVAGE`, `STABILIZED`, `SUBTERRANEAN` burrowing, and `AMPHIBIOUS` river crossing).
  - **WARNO Stealth Mode (`[H]`), Recon Optics & Strict CV Contest:** Control Zones NEVER contest or expose Blue/Red split unless an unstealthed Command Unit is present. Toggleable **`[H]` Stealth Mode** (`CMD_TOGGLE_STEALTH`) holds fire silently with `0` AoC/zone influence, `72%` creep speed, and deep cover concealment (`2.4x` buildings/woods). Recon (`TAB_REC`) projects `0` default AoC, stationary `SNIPER` squads earn `Exceptional+` (`+35%`) stealth & first-shot ambush bonuses, and Stealth Air (`OWL`/`NIGHTJAR`) evades non-radar optics outside `~240px` while detected by Active Radar AA at `~418px`.
  - **Terrain Affinity Badges (`[WDS]`, `[URB]`, `[OPN]`, `[AMP]`):** Woodland stalkers, urban breachers, open-ground rail-tanks, and amphibious hover/wader vehicles each excel in their home biome and suffer penalties outside it.

- **18 Official Regiments (6 per Faction), Named Platoons (`50 AP`) & 7-Tab Call-In HUD** ([src/engine/deck.rs](src/engine/deck.rs), [src/render/framebuffer.rs](src/render/framebuffer.rs)):
  - Full-screen **`ARMORY`** (`[A]` from Launch Menu) opening directly in **Regiment Platoon View (`PLATOONS | BY TAB`)**: arrange your battlegroup into up to **10 Named Platoons (Control Groups `1–9, 0`)**, each with its own default formation (`WEDGE`, `LINE`, `SPREAD`, `COLUMN`, `KEEP`) and live card/unit/wave-REQ summary. **18 distinct official combined-arms Regiments (`6` per faction)** ship pre-arranged into 7 authentic Platoons (`[1]..[7]`, `47–50 AP`, `11–13` reserve CVs each).
  - Strict WARNO **`50 AP`** budget with faction-asymmetric escalating slot costs across all **7 tabs** (`LOG`, `INF`, `REC`, `ARM`, `ART`, `AA/EW`, `VTL`), expanded **5-slot `LOG` tabs** with ample Command Units (**13 reserve CVs** in every starter Regiment, up to **24 max deck CVs**), hard per-unit `max_cards`, live-updating **Veterancy (`0..3`) vs Availability** stats (`ACC`, `RLD`, `SUP`, `REC`), infantry transport pairing (`ON FOOT`/`APC`/`IFV`/`MOLE`), saved JSON armies (`~/.config/neon-order/armies/`), backward-compatible `NO1-...~...` deck codes, and a **32-direction auto-rotating Tactical Dossier turntable**.
  - Live in-battle **Auto-Joining Control Groups (`1–0`)**, **1-Click `+WAVE[X]` Platoon Wave Call-In**, and **7-Tab Unit Card Call-In Bar (`F1–F7`)** showing gold Platoon badges (`[1]..[0]`) and remaining availability pools (`rem/max`), alongside `[H]` Stealth Mode, `[R]` Radar AA toggle, and `[B]` / `Shift+B` Indirect Artillery fire-position orders.

- **Deterministic Fixed-Point Engine & Memento Rollback** ([src/engine/state.rs](src/engine/state.rs), [src/engine/replay.rs](src/engine/replay.rs)):
  - Contiguous `#[repr(C)]` flat SoA `SimState` (`512` units, `1,024` projectiles, `64` smokes, `64` fires, `64` burning wrecks, `240×240` tile map, embedded `xoshiro128**` PRNG) enabling instant `memcpy` frame snapshots, live GGPO `RB-20` rollback, 4-lane avalanche checksum verification, and compact binary **`NOR4`** `.nor` replays embedding both custom ArmyDecks.
  - Any-angle smooth steering & 4-class Flow-Field pathfinding including amphibious deep-water crossing ([src/engine/pathfinding.rs](src/engine/pathfinding.rs)), obstacle-wrapping oriented formations ([src/engine/formation.rs](src/engine/formation.rs)), troop transport embark/disembark, garrisonable destructible multi-story buildings (`2–3` squad cap, `+12% / +24% / +38%` height-scaled range & optics), and human-fair APM-throttled multi-faction Skirmish AI.

- **3 Asymmetric WARNO-Scale (`240×240`) Battlefields** ([src/engine/maps.rs](src/engine/maps.rs)):
  1. **`SECTOR 07 // FULDA SPRAWL`** (`9 pts`: `A+1` · `N+2` · `B+3` · `S+2` · `C+1`) — Combined-arms urban river citadel, winding S-river with bridges & 90° rocky fords, varied-orientation hedgerow farmland, and SE Blackwood timber.
  2. **`BLACK FOREST // DARK STREAM`** (`9 pts`: `A+1` · `N+2` · `B+3` · `S+2` · `C+1`) — Heavy old-growth woodland stealth & CQB theater with curved natural glades, forestry firebreaks, dual woodland lakes, and Darkwood crossroads town.
  3. **`BLACKOUT AIRFIELD // CANYON`** (`12 pts`: `A+1` · `N+3` · `B+4` · `S+3` · `C+1`) — Exposed diagonal NATO airfield runway & cross-taxiway centerpiece (`+4`), Timber Depot north (`+3`), winding southern canyon river crossing (`+3`), perimeter expressways, and canyon terrace farmland.
  - Enforced **0-collision map geometry gate** in automated tests, plus authentic WARNO Conquest scoring (`2,000 VP`, Hunt-the-CV Command Zones, fixed `+50 REQ / 10s` income, paused Pre-Game Deploy belts).

- **Pure Player-Command Art-of-War AI, Tactical Doctrines & 4 Difficulty Tiers** ([src/engine/ai.rs](src/engine/ai.rs), [src/bin/balance_sim.rs](src/bin/balance_sim.rs)):
  - **Studio-Grade Tactical Influence Maps & Shared Blackboard:** Deterministic integer 30×30 influence layers (`AllyPower`, `EnemyThreat`, `EnemyAA`, `VisionCov`, `LogisticsVal`, `StrategicVal` + derived `Tension`, `Vulnerability`, `ScoutMap`), live choke-point scanner, 5 cohesive Squad Managers (**Recon Screen**, **Choke-Point Anchors**, **Logistics & Arty Raiders**, **Flank & Out-Maneuver Strike**, **Main Combined-Arms Assault Fist**), **10-Law Tactical Engagement Calculus**, troop-preservation medevac & field-hospital repair holds, and **Anti-Trickle Reserve Bolster Waves** (`CMD_SPAWN_PLATOON`) — **100% controlled via player `Command`s with Fog-of-War honesty and zero resource cheats**.
  - **5 Operational Strategies (`BALANCED`, `BLITZ`, `ATTRITION`, `FLANK-RAID`, `COUNTER-TECH`) & 6 Offensive/Defensive Maneuver Axes (`CENTER`, `LEFT-FLANK`, `RIGHT-FLANK`, `PINCER`, `DEF-DEPTH`, `FLANK-DENY`):** Empirically calibrated across 486-match side-swapped tournaments per map, side, and faction.
  - **4 Throttled Difficulty Levels (`EASY` · `MEDIUM` · `HARD` · `BRUTAL`):** Selectable on the Launch Menu and embedded in `NOR4` binary replays, scaling both APM command budgets (`2 cmd / 3.0s` up to `6 cmd / 1.0s`) and unlocked tactical playbook depth.
  - **Empirical Balance & Doctrine Verification (`balance_sim`):** Automated Stage A (Role-Fitness Counter Matrix), Stage C (AP/REQ economy parity), Stage E (14 Tactical & WARNO Stealth Proofs), Stage D (486-match side-swapped 18-Regiment, Strategy & 6×6 Maneuver Counter-Matrix), and `--diag-side` mirror parity audit.

- **92 100%-Bespoke Unit Sprite Sheets (Zero Reuse), Shadowcast FOW & Lock-Free Audio** ([src/render/](src/render/), [src/audio/](src/audio/)):
  - Every single one of the **92 units (`0..92`)** bakes its own bespoke 3D-to-pixel isometric SDF sprite sheet (`11` core + `81` extra = **`92` unique sheets, zero reuse**, parallel `NOA9_PAR` warm cache), combining 33 Dota-2-silhouette base archetypes with distinct per-unit weapons, radar dishes, crowns, dozer blades, bio-tanks, halo emitters, and 3 faction 70/20/10 material palettes.
  - Continuous Catmull-Rom roads, volumetric smoke & explosion lighting, zero-petal 8-octant shadowcast Fog of War (`~2.6–3.6 ms` @ 720p software rendering), and lock-free SPSC `cpal` audio engine (`64` spatial voices + reactive 118 BPM synthwave soundtrack).

## Build & Run

```bash
cargo run --release                                            # Launch NEON ORDER
cargo test --release --lib                                     # Run 11 library & WARNO RPS unit tests
cargo test --release --test determinism -- --test-threads=1    # Run full 32-test determinism, stealth, AI, balance & 92-sprite suite
cargo run --release --bin balance_sim -- --stage-e --stage-d   # Run 14 Tactical/Stealth proofs + 486-match 18-Regiment & 6x6 Maneuver suite
cargo run --release --bin audit_maps [out_dir]                 # Audit all 3 maps & export overview/closeup PNGs
cargo run --release --bin bake_sprites -- --bespoke out.png    # Export all 15 previously-shared unit groups (92 bespoke sheets)
cargo run --release --bin bake_sprites -- --showcase out.png   # Export 3-faction 33-chassis Dota 2 silhouette showcase
cargo run --release -- --dump-ui-shots [out_dir]               # Headlessly render Launch, Platoons, Armory, Picker & 7-Tab HUD PNGs
cargo run --release --bin profile_perf                         # Run headless render + simulation latency benchmark
```

## Controls

- **Launch Menu & Armory:** Pick a theater (`FULDA SPRAWL` · `BLACK FOREST` · `BLACKOUT AIRFIELD`), select Blue & Red Rogue-AI factions and saved battlegroups, choose AI Commander Difficulty (`EASY` · `MEDIUM` · `HARD` · `BRUTAL`), open **`[A] ARMORY`** to build/save 50-AP decks, or launch any mode with your selected map & armies (`1` Conquest Skirmish w/ Deploy · `2` Instant Battle Live · `3` Auto-Demo Theater AI vs AI · `4` Mega-Battle 300+).
- **Selection & Formations:** `LMB` / Drag-box select (double-click selects same class) · `1–0` Select control group (`Ctrl+1–0` assign) · `RMB` Move / Attack / Garrison / Board / Demolish (`RMB-Drag` oriented formation; `T` cycle formation shape) · `Q` Attack-Move · `Z` Reverse Move · `Alt+RMB` Fire Position / Force Demolish.
- **Tactical Actions & 7-Tab Reinforcements:** `F1–F7` Open call-in tabs (`LOG`, `INF`, `REC`, `ARM`, `ART`, `AA/EW`, `VTL`) · `Alt+1–8` / Click unit cards to deploy from live availability pools · `H` Toggle Stealth Mode (Hold-Fire / `0` AoC / Deep Cover Concealment) · `R` Toggle Radar AA (SEAD evasion) · `B` / `Shift+B` Indirect Artillery HE / Smoke Fire Position · `J` Jetpack Leap · `P` Phase Blink / Mole Burrow · `G` Smoke · `U` Unload · `Y` Unload-at-Point · `L` Board · `E` Evacuate Building · `K` Keybind Reference.
- **Camera, Video & Replay:** `Wheel` / `+` / `-` Smooth cursor-anchored zoom · `WASD` / Arrows / `MMB` Drag pan · `Home` Recenter · `C` LOS Preview · `F` Fog of War · `V` Video & Resolution settings · `F11` Borderless fullscreen · `M` Music · `Space` Pause / Launch Battle.
