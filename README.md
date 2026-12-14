# NEON ORDER

**Native deterministic cyberpunk squad-tactics RTS written in 100% pure Rust** — combining **WARNO** operational depth (50-AP combined-arms battlegroups, 137 asymmetric units, strict CV sector control, recon stealth, KE/HEAT/ERA ballistics, SEAD/radar micro, and artillery counter-battery) with **D.O.R.F. / Blade Runner** 2:1 isometric pixel-art visuals and a lock-free real-time synthwave audio engine.

> **Official Command Portal & Lore Archive:** **[orderandchaos-mkII.github.io/neon-order](https://orderandchaos-mkII.github.io/neon-order/)** (Interactive 137-Unit Armory, Faction Dossiers, 54-Regiment Meta Ledger & Web Field Manual)  
> **New to NEON ORDER?** Read the full **[Commander's Field Manual & Game Guide](docs/GAME_GUIDE.md)** for Conquest rules, all 7 WARNO combat laws, faction breakdowns, map tactics, Armory deck-building, and complete controls.

![NEON ORDER — Fulda Sprawl Live Combined-Arms Urban Combat (1920×1080)](docs/screenshots/battle_fulda_sprawl.png)

---

## Key Features

### 3 Rogue Corporate-AI Factions · 137 Unique Units · 54 Official Regiments
- **`AEGIS // PAX-0`** (*The Quietus Mandate*, **46 units**, Ceramic Slate + Electric Cyan) — NATO precision combined-arms: stabilized optics, ERA armor (`Paladin`, `Vanguard Strider`), forward-deploy `Justicar` CVs & `Sylvan Jaegers`, `Javelin` KE-22 TDs, `Patriot-L` IADS, and `Falcon` CAP interceptors.
- **`FERRUM-9 // THE FOUNDRY`** (*The Paperclip Titan*, **46 units**, Riveted Cast-Iron + Furnace Orange) — PACT mechanized mass (`108%` hull HP): `Moloch-80U` MBTs, `Terminator BMPT`, `Desant VDV` & `Spetsnaz Razvedka`, subterranean `Mole` drills, `Smelter TOS` thermobarics, `Colossus 203mm` SPH, `Shredder` SPAAG + SEAD-immune `Arrow-10` AA, `Static-Mill` EW, and `Shark`/`Hornet` gunships.
- **`CHIMERA // VELVET NULL`** (*The Solipsist Vivisectionist*, **45 units**, Obsidian Chitin + Toxic Magenta) — High-tempo stealth & terror warfare: `Wraith`/`Sovereign` forward-deploy bike/spider CVs, `Gorgon` terror walkers, `Hydra` rail-hovers, `Shade` hover-IFVs, `Kraken` ERA-breakers, `Mantis` Phase-Blink ambushers, `Viper`/`Venom` neuro-toxin, and `Nightjar` stealth VTOLs.
- **54 Official Combined-Arms Regiments (`18` per faction across Gen 1–8)** in [src/engine/deck.rs](src/engine/deck.rs): pre-organized into 7 terrain-driven Named Platoons (`48–50 AP`, `11–21` reserve CVs each), iteratively forged across 8 counter-meta generations and empirically balanced across **5,832-game full round-robin tournaments** (`4 / 4 / 4` Top-12 split: `#1 AEGIS JUSTICAR PHANTOM-SLAYER`, `#2 AEGIS JUSTICAR SKY-BREAKER`, `#3 FERRUM-9 CAIMAN SKY-IRON PURGE`, `#4 CHIMERA GORGON REAPER-FIST`).
- **4 Planned Expansion Faction Slots** (`OMEGA-0`, `ARCHIVUM // MNEMOSYNE`, `VERITAS CORP`, `MYCELIUM // GAIA-0`) previewed in the Armory roadmap.

### 7 WARNO Combat Laws, Stealth Recon & Urban Warfare
- **Authentic Ballistics & Counterplay** ([src/engine/sim.rs](src/engine/sim.rs)): Small arms (`PEN <= 3`) bounce for `0 HP` vs heavy armor; Kinetic (`KE`) gains `+1 AP / 45 px` closer and ignores ERA while HEAT/ATGM stays constant and is halved/absorbed by ERA; strict domain gating (`GND`/`AIR`/`BOTH`/`SEAD`); toggleable **`[R]` Radar AA** ↔ **SEAD** ↔ **Optical SAM** triangle; **Thermobaric / Neuro-Toxin** cover bypass (`0 HP` vs sealed MBTs); **Indirect Artillery (`[B]` / `Shift+B`)** with Recon **Corrected Shot (`-45%` scatter)**, smoke shells, and counter-battery pings; full WARNO traits (`SHOCK`, `RESOLUTE`, `SPECIAL_FORCES`, `SECURITY`, `GSR`, `SNIPER`, `EXPENDABLE`/`OVERSEER`, `TERROR_AURA`, `SALVAGE`, `STABILIZED`, `SUBTERRANEAN`, `AMPHIBIOUS`) and terrain affinity badges (`[WDS]`, `[URB]`, `[OPN]`, `[AMP]`).
- **Stealth Mode (`[H]`) & Strict CV Sector Control:** Control zones never cap or contest without an unstealthed Command Unit. `[H]` Stealth Mode holds fire silently with `0` AoC influence, `72%` creep speed, and up to `2.4×` cover concealment in forests and multi-story buildings (`1F +12%`, `2F +24%`, `3F +38%` range & optics).
- **First-Class Data-Driven Action System** ([src/engine/actions.rs](src/engine/actions.rs)): Single declarative registry (`15 ActionId`s) powering unified `CMD_ACTION` simulation dispatch, independent multi-slot cooldowns, dynamic HUD action pills, world-space targeting reticles & range rings, live context keybinds, and AI execution.

### Zero-Cheat Art-of-War AI & Deterministic Rollback Engine
- **100% Player-Command AI** ([src/engine/ai.rs](src/engine/ai.rs)): Honest Fog of War, zero resource cheats, 4 APM-throttled difficulties (`EASY` · `MEDIUM` · `HARD` · `BRUTAL`), **10 terrain-driven platoon deployment doctrines** (`SPEARHEAD`, `BROAD-FRONT`, `WOODS-STALK`, `URBAN-FORT`, `RIDGE-OVW`, `RIVER-HOOK`, `FWD-BLITZ`, `AIR-CAV`, `SIEGE-PREP`, `RES-ELASTIC`), visible paced pre-battle deployment, 30×30 influence maps, adaptive mid-match strategy pivots, live Pass S6 troop diversion, anti-clump occupancy-aware vehicle dispersion, and mechanized APC infantry shuttles.
- **Deterministic Fixed-Point Core & Instant Rollback** ([src/engine/state.rs](src/engine/state.rs), [src/engine/replay.rs](src/engine/replay.rs)): Pure integer simulation (`winit 0.30` + `softbuffer 0.4` + `cpal 0.15` + `flate2 1`), contiguous `#[repr(C)]` SoA `SimState` (`512` units, `1,024` projectiles, `240×240` tile map, embedded `xoshiro128**` PRNG), live `RB-20` GGPO rollback, 4-lane avalanche checksums, and compact `NOR4` `.nor` replays embedding both custom ArmyDecks.
- **137 Bespoke Isometric Sprite Sheets & Lock-Free Audio** ([src/render/](src/render/), [src/audio/](src/audio/)): Every unit (`0..137`) bakes its own 3D-to-pixel isometric SDF sprite sheet (parallel `NOA10PAR` cache, zero reuse), rendered with continuous Catmull-Rom roads, volumetric smoke/explosion lighting, 8-octant shadowcast Fog of War (`~4–7 ms` @ `1920×1080` software rendering), and a 64-voice lock-free SPSC synthwave audio engine.

---

## Screenshots (`1920×1080` Native Captures)

### Black Forest // Dark Stream — Woodland Stealth & CQB
![Black Forest — Chimera Gorgon Reaper-Fist vs Aegis Vanguard Iron-Kestrel](docs/screenshots/battle_black_forest.png)

### Blackout Airfield // Canyon — Runway Armor, Air-Cav & SAM Warfare
![Blackout Airfield — Ferrum-9 Caiman Sky-Iron Purge vs Chimera Gorgon Reaper-Fist](docs/screenshots/battle_blackout_airfield.png)

### First-Class Action Bar, Targeting Reticles & Shadowcast Fog of War
![Tactical Controls HUD & Shadowcast Fog of War](docs/screenshots/tactical_controls_hud.png)

### Paced Pre-Battle Deployment & Forward-Deploy Belts (`22%` / `36%` / `43%`)
![Paced Pre-Battle Deployment Phase](docs/screenshots/ai_deploy_phase.png)

### 50-AP Regiment & Named Platoon Armory (`32`-Direction Turntable Dossier)
![50-AP Regiment & Named Platoon Armory](docs/screenshots/armory_platoons.png)

### Unified Launch Menu (Human vs AI · AI vs AI Spectator · 54 Regiments · 3 Theaters)
![NEON ORDER Launch Menu](docs/screenshots/launch_menu.png)

---

## Build, Test & Benchmarks

Requires a standard Rust toolchain (`rustup` / `cargo`, edition 2021+):

```bash
# Play NEON ORDER (recommended release build)
cargo run --release

# Full automated test suite (11 unit/WARNO-RPS tests + 35 determinism/AI/render/action integration tests)
cargo test --release

# Headless balance & tournament simulator (balance_sim)
cargo run --release --bin balance_sim -- --deploy-smoke       # 60-case platoon deploy audit + 30-match mini round-robin
cargo run --release --bin balance_sim -- --bench-ferrum       # 864-game benchmark of top Ferrum-9 regiments vs all 36 foes
cargo run --release --bin balance_sim -- --full-round-robin   # Full 5,832-game 54-army cross-faction round robin (3 maps × 2 sides)
cargo run --release --bin balance_sim -- --deploy-league      # 540-match 10×10 Deployment Doctrine Round-Robin + Championship
cargo run --release --bin balance_sim -- --stage-e --stage-d  # 14 Tactical/Stealth proofs + 6×6 Maneuver suite

# Map, sprite, performance & screenshot utilities
cargo run --release --bin audit_maps [out_dir]                # Audit all 3 maps & export overview/closeup PNGs
cargo run --release --bin bake_sprites -- --showcase out.png  # Export 3-faction 33-chassis silhouette showcase
cargo run --release -- --dump-docs-shots docs/screenshots     # Re-render all 7 Full-HD (1920×1080) documentation PNGs
cargo run --release -- --dump-ui-shots [out_dir]              # Render 8 720p UI QA PNGs
cargo run --release --bin profile_perf                        # Headless render + simulation latency benchmark
```

---

## Controls Quick Reference

Full manual & tactical playbook: **[docs/GAME_GUIDE.md](docs/GAME_GUIDE.md)** · Press **`[K]`** in-game anytime for the live overlay.

- **Lobby & Armory:** Select map (`FULDA SPRAWL` · `BLACK FOREST` · `BLACKOUT AIRFIELD`), Blue/Red factions & regiments (`54` official + custom JSON saves in `~/.config/neon-order/armies/`), difficulty (`EASY` · `MEDIUM` · `HARD` · `BRUTAL`), **`[1] HUMAN VS AI`** or **`[2] AI VS AI`**, **`[A]` Armory**, **`Space`/`Enter`** Launch.
- **Selection & Formations:** `LMB` / Drag-Box select (`Double-Click`: same class) · `1–9, 0` Control groups (`Ctrl+1–0`: assign) · `RMB` Move / Attack / Garrison / Board (`RMB-Drag`: oriented formation; `T`: cycle shape) · `Alt+RMB` Force Fire / Demolish.
- **First-Class Unit Actions (dynamic HUD pills):** `Q` Attack-Move · `Z` Reverse Move · `X` Stop · `H` Stealth Mode · `R` Radar AA Toggle · `B` / `Shift+B` Indirect Arty HE / Smoke · `G` / `Shift+G` Pop Smoke / Self-Smoke · `J` Jetpack Leap · `P` Phase Blink · `N` *(or `P`)* Mole Burrow/Surface · `U` Unload Now · `Y` Unload-at-Point/Garrison · `L` Board Transport · `E` Evacuate Building.
- **Reinforcements & Camera:** `F1–F7` Deck tabs (`Alt+1–8` / click cards; `+WAVE[X]` Platoon Wave Call-In) · `Wheel` / `+` / `-` Cursor zoom · `WASD` / Arrows / `MMB-Drag` Pan · `Home` Recenter · `C` LOS Preview · `F` Fog of War · `V` Video Settings · `F11` Fullscreen · `M` Music · `Space` Pause / Launch Battle.

---

## Architecture Overview

| Module | Responsibility |
|---|---|
| [src/engine/state.rs](src/engine/state.rs) | Contiguous `#[repr(C)]` flat SoA `SimState`, deterministic `xoshiro128**` PRNG, avalanche checksums |
| [src/engine/sim.rs](src/engine/sim.rs) | Fixed-point simulation tick, 7 WARNO combat laws, ballistics, garrisons, stealth, smoke/fire/wrecks |
| [src/engine/actions.rs](src/engine/actions.rs) | First-class declarative unit action registry (`ActionId`, `ACTION_DEFS`, targeting, cooldowns, HUD resolution) |
| [src/engine/factions.rs](src/engine/factions.rs) | 3 playable Rogue-AI factions (137 units), asymmetric 50-AP slot costs, traits & counterplay metadata |
| [src/engine/deck.rs](src/engine/deck.rs) | 50-AP Army & Named Platoon model, 54 official Gen 1–8 Regiments, veterancy curves, JSON & `NO1` deck codes |
| [src/engine/maps.rs](src/engine/maps.rs) | 3 asymmetric `240×240` Catmull-Rom road/river/forest/airfield theaters & deployment belts |
| [src/engine/pathfinding.rs](src/engine/pathfinding.rs) & [src/engine/formation.rs](src/engine/formation.rs) | 4-class Octile Flow-Field pathing, local 23×23 obstacle avoidance, obstacle-wrapping formations |
| [src/engine/ai.rs](src/engine/ai.rs) | Zero-cheat player-command AI: 10 deploy doctrines, influence maps, adaptive strategies, squad/APC micro |
| [src/engine/replay.rs](src/engine/replay.rs) | `NOR4` binary replays with embedded decks, frame snapshots, and instant `RB-20` rollback |
| [src/render/](src/render/) & [src/audio/](src/audio/) | 137-sheet parallel SDF isometric sprite baker, shadowcast FOW software renderer, lock-free SPSC `cpal` synth |
