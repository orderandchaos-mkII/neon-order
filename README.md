# NEON ORDER (Native Rust)

Native low-latency cyberpunk squad-tactics RTS inspired by **WARNO** operational depth and **D.O.R.F. / Blade Runner** 2:1 isometric pixel-art visuals, paired with a lock-free real-time sound engine — written in **100% pure Rust** (`winit 0.30` + `softbuffer 0.4` + `cpal 0.15` + `flate2 1`, zero GC, deterministic integer fixed-point simulation).

## Highlights

- **Deterministic Fixed-Point Engine & Memento Rollback** ([src/engine/state.rs](src/engine/state.rs), [src/engine/sim.rs](src/engine/sim.rs), [src/engine/replay.rs](src/engine/replay.rs)):
  - Contiguous `#[repr(C)]` flat SoA `SimState` (`512` units, `1,024` projectiles, `64` smokes, `64` fires, `128` burning wrecks, `240×240` tile map, embedded `xoshiro128**` PRNG) enabling instant `memcpy` frame snapshots, live GGPO `RB-20` rollback, FNV-1a checksum verification, and compact binary `NOR3` `.nor` replays.
  - Any-angle smooth steering & multi-tier Flow-Field pathfinding ([src/engine/pathfinding.rs](src/engine/pathfinding.rs)), obstacle-wrapping oriented tactical formations ([src/engine/formation.rs](src/engine/formation.rs)), troop transport embark/disembark (`APC` / `IFV`), garrisonable destructible multi-story buildings (`2–3` squad cap, `+12% / +24% / +38%` height-scaled range & optics), and human-fair APM-throttled Skirmish AI ([src/engine/ai.rs](src/engine/ai.rs)).

- **3 Asymmetric WARNO-Scale (`240×240`) Battlefields** ([src/engine/maps.rs](src/engine/maps.rs)):
  1. **`SECTOR 07 // FULDA SPRAWL`** (`9 pts`: `A+1` · `N+2` · `B+3` · `S+2` · `C+1`) — Combined-arms urban river citadel, winding S-river with bridges & 90° rocky fords, varied-orientation hedgerow farmland, and SE Blackwood timber.
  2. **`BLACK FOREST // DARK STREAM`** (`9 pts`: `A+1` · `N+2` · `B+3` · `S+2` · `C+1`) — Heavy old-growth woodland stealth & CQB theater with curved natural glades, forestry firebreaks, dual woodland lakes, and Darkwood crossroads town.
  3. **`BLACKOUT AIRFIELD // CANYON`** (`11 pts`: `A+1` · `N+2` · `B+4` · `S+3` · `C+1`) — Exposed diagonal NATO airfield runway & cross-taxiway centerpiece (`+4`), winding southern canyon river crossing (`+3`), perimeter expressways, and canyon terrace farmland.
  - Enforced **0-collision map geometry gate** in automated tests (zero roads/rivers crossing urban squares, car parks, junkyards, airstrips, farm parcels, or buildings).

- **Authentic WARNO Conquest Scoring & Control Zones**:
  - Crisp flat-edged 4–5 sided Command Zones; **Command Unit (`CMD`)** required to claim ownership, with area control contested by all units inside the zone and strict **Hunt-the-CV lockout** while opposing CVs remain inside.
  - Pure net Control-Zone difference ticking toward **`2,000 VP`** (`+1 VP/s` per net uncontested zone point, `+0/s` deadlock when tied, `+5 VP/s` finish bonus only on full 5/5 Total Conquest, zero phantom off-zone points, no sudden-death on CV loss).
  - Fixed anti-snowball requisition income (`+30 REQ` every `10 s` = `180 REQ/min`) and paused **Pre-Game Deployment Phase** with Main (`22%`), Recon (`36%`), and Infiltration (`43%`) deployment belts.

- **2× Supersampled Continuous Landscape, Shadowcast FOW & Lock-Free Audio** ([src/render/](src/render/), [src/audio/](src/audio/)):
  - Continuous world-space Catmull-Rom roads, diagonal runway markings, oriented crop parcels, volumetric smoke & explosion lighting, and zero-petal 8-octant recursive shadowcasting Fog of War (`~3.6 ms` @ 720p / `~6.3 ms` @ 1080p software rendering).
  - Pre-rendered 3D-to-pixel 32-direction vehicle/mech rotations & 8-direction articulated infantry sprite sheets (cached in parallel with `NOA7_PAR`).
  - Lock-free SPSC `cpal` audio engine (`64` spatial voices, distance/zoom lowpass filtering, reactive 118 BPM D-minor industrial synthwave soundtrack, 100% rollback/replay safe).

## Build & Run

```bash
cargo run --release                                            # Launch NEON ORDER
cargo test --release --lib                                     # Run unit tests
cargo test --release --test determinism -- --test-threads=1    # Run full 25-test determinism, map, scoring & perf suite
cargo run --release --bin audit_maps [out_dir]                 # Audit all 3 maps & export overview/closeup PNGs
cargo run --release --bin bake_sprites [out_dir]               # Export PNG sprite rotation sheets & showcase
cargo run --release --bin profile_perf                         # Run headless render + simulation latency benchmark
```

## Controls

- **Launch Menu:** Pick a theater (`FULDA SPRAWL` · `BLACK FOREST` · `BLACKOUT AIRFIELD`) and launch mode (`1` Operation · `2` Auto-Demo · `3` Conquest Skirmish w/ Deploy · `4` Mega-Battle 300+).
- **Selection & Formations:** `LMB` / Drag-box select (double-click selects same class) · `1–0` Select control group (`Ctrl+1–0` assign) · `RMB` Move / Attack / Garrison / Board / Demolish (`RMB-Drag` oriented formation; `T` cycle formation shape) · `Q` Attack-Move · `Z` Reverse Move · `Alt+RMB` Force Demolish.
- **Tactical Actions & Reinforcements:** `F1–F12` Deploy squads (`BRC`, `JMP`, `PHS`, `SNP`, `UAV`, `ECM`, `IFV`, `MCH`, `CMD`, `SUP`, `APC`) · `J` Jetpack Leap · `P` Phase Blink · `G` Smoke · `U` Unload · `Y` Unload-at-Point · `L` Board · `E` Evacuate Building · `K` Keybind Reference.
- **Camera, Video & Replay:** `Wheel` / `+` / `-` Smooth cursor-anchored zoom · `WASD` / Arrows / `MMB` Drag pan · `Home` Recenter · `C` LOS Preview · `F` Fog of War · `V` Video & Resolution settings · `F11` Borderless fullscreen · `M` Music · `Space` Pause / Launch Battle.
