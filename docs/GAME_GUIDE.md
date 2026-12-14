# NEON ORDER — Commander's Field Manual & Game Guide

Welcome to **NEON ORDER**, a deterministic cyberpunk squad-tactics RTS combining **WARNO** operational combined-arms depth (50-AP battlegroups, recon stealth, strict CV sector control, KE/HEAT/ERA ballistics, SEAD/radar micro, and artillery counter-battery) with **2:1 isometric pixel-art warfare**.

This guide covers everything you need to deploy, fight, build custom 50-AP Regiments, and outmaneuver both AI and rival battlegroups.

---

## Table of Contents

1. [Quick Start & Match Flow](#1-quick-start--match-flow)
2. [Conquest Rules, Command Units & Economy](#2-conquest-rules-command-units--economy)
3. [The 7 WARNO Combat Laws (Counterplay Guide)](#3-the-7-warno-combat-laws-counterplay-guide)
4. [Recon, Stealth Mode & Urban Garrison Warfare](#4-recon-stealth-mode--urban-garrison-warfare)
5. [Complete Controls & First-Class Unit Actions](#5-complete-controls--first-class-unit-actions)
6. [Faction Guide: The 3 Rogue Corporate AIs (137 Units)](#6-faction-guide-the-3-rogue-corporate-ais-137-units)
7. [Theater Guide: Maps & Terrain Mastery](#7-theater-guide-maps--terrain-mastery)
8. [Armory Guide: Building 50-AP Regiments & Platoons](#8-armory-guide-building-50-ap-regiments--platoons)
9. [AI Commander Difficulties & Winning Tips](#9-ai-commander-difficulties--winning-tips)

---

## 1. Quick Start & Match Flow

![NEON ORDER Launch Menu](screenshots/launch_menu.png)

### Step 1: Configure Your Skirmish (Launch Menu)
1. **Select a Theater:** Choose between **Fulda Sprawl** (combined-arms urban river), **Black Forest** (dense timber stealth & CQB), or **Blackout Airfield** (open runway, canyon bridges & air warfare).
2. **Pick Blue & Red Battlegroups:** Choose any of the **3 playable factions** (`AEGIS`, `FERRUM-9`, `CHIMERA`) and cycle through **54 official combined-arms Regiments** (18 per faction across Gen 1–8) or your own custom saved armies.
3. **Select AI Difficulty:** `EASY`, `MEDIUM`, `HARD`, or `BRUTAL` — all four play strictly with honest Fog of War, zero resource cheats, and player-command APM limits.
4. **Choose Mode:**
   - **`[1] HUMAN VS AI`** — Command Blue Force against the adaptive AI commander.
   - **`[2] AI VS AI`** — Live theater spectator where both AIs deploy visibly and fight using their selected regiments and difficulty modifiers.
5. Press **`Space` / `Enter`** to enter **Pre-Game Deployment**, or **`[A]`** to open the **Armory**.

---

### Step 2: Pre-Game Deployment (`DEPLOY` Phase)

![Paced Pre-Battle Deployment Phase](screenshots/ai_deploy_phase.png)

Before live combat begins, the match pauses in **Deployment Phase** with a starting Requisition (`REQ`) pool so you can place your opening battlegroup and queue opening orders:

- **Three Legal Forward-Deploy Belts:**
  - **Main Belt (`22%`, Blue line):** Standard armor, mechanized infantry, artillery, supply, and main CVs.
  - **Recon Forward Belt (`36%`, Green line):** Recon units, forward-deploy shock infantry (`FWD`), amphibious scout tanks, and forward-deploy Command Units (`Justicar`, `Wraith`, `Sovereign`, dismounted `Commissar`).
  - **Infiltrator Belt (`43%`, Orange line):** Deep special-forces infiltrators (`Jetpack`, `Phase`, stealth stalkers).
  - **Important Transport Rule:** An infantry squad mounted in a transport deploys at the **lower** belt of the two (`min(squad_tier, transport_tier)`). Dismount forward-deploy squads (`ON FOOT`) in the Armory if you want them to keep their `36%` Recon Forward deployment!
- **Queue Opening Orders:** While paused in Deploy, issue `RMB` Move, `RMB-Drag` Formations, `Y` Unload-at-Building, and `[H]` Stealth toggles — dashed maneuver arrows show your opening plan.
- **Paced AI Deployment:** Watch the opposing AI (and both AIs in spectator mode) stage platoons visibly beat-by-beat, or press **`Space`** at any time to immediately finish deployment and launch live combat!

---

### Step 3: Live Battle (`LIVE` Phase)

![Live Tactical Controls & Shadowcast Fog of War](screenshots/tactical_controls_hud.png)

- Call in reinforcements via **`F1–F7`** (the 7 WARNO deck tabs) or click **`+WAVE[X]`** to summon an entire Platoon wave in one click.
- Units arrive from the road entry closest to your click and automatically join their assigned **Control Group (`1–9, 0`)**.
- Press **`Space`** to pause/resume anytime, **`RB-20`** to test instant rollback, or **`SAVE` / `LOAD`** to record and scrub full deterministic `.nor` replays.

---

## 2. Conquest Rules, Command Units & Economy

### Victory Condition (`2,000 VP`)
- Each map has **5 terrain-shaped Control Sectors**: Home Alpha (`A+1`), North (`N`), Center Bravo (`B`), South (`S`), and Enemy Charlie (`C+1`).
- You earn **Victory Points (VP)** every second based on the **net point lead** of sectors you exclusively control. First side to **`2,000 VP`** (or highest VP when the timer expires) wins.

### Hunt-the-CV (Strict Command Zone Rules)
- **Only an unstealthed Command Unit (`CMD` / `CMDH` / `CMDL` / `FCMD` / `TCMD` / `OCMD` / `WCMD` / `SCMD` / `VCMD`) can capture or contest a Control Zone.**
- Regular combat units **never** cap or contest a zone by themselves — meaning stealth squads and recon teams can infiltrate an enemy sector silently without giving away their presence on the zone bar!
- If both teams have an unstealthed CV inside the same sector, the sector becomes **`[CONTESTED!]`**, pauses VP ticks, and renders the live dynamic **Area of Control (AoC)** split line right across the battleground.
- **Protect your CVs:** Keep light CVs tucked in woods/buildings, reverse armored CVs (`[Z]`) when ERA pops, and keep reserve CVs ready in `F1 LOG` — every official Regiment ships with **11–21 reserve CVs** so an early CV snipe is recoverable.

### Requisition (`REQ`) & Supply Logistics
- Both sides receive steady Conquest income (**`+50 REQ / 10s`** — never throttled or cheated by AI difficulty).
- **Save for Waves, Don't Trickle:** Sending lone units one-by-one into an enemy firing line feeds kills. Bank `160–240 REQ` and call combined-arms platoons (`+WAVE[X]`) or multi-unit bursts backed by recon and AA.
- **Supply & Salvage:** Supply trucks/drones (`F1 LOG`) automatically heal HP, repair stress, refill ammo, and re-arm ERA on nearby friendly units, then cycle back to your Home Depot when empty. Units with **`SALVAGE` (`SLV` / `FFOB`)** harvest destroyed vehicle wrecks for **`+35 REQ`** each!

---

## 3. The 7 WARNO Combat Laws (Counterplay Guide)

NEON ORDER enforces strict, transparent Rock-Paper-Scissors mechanics. Inspect any unit in the Armory (`[A]`) to read its exact `COUNTERPLAY` tag and stats.

| Law | Rule | Tactical Takeaway |
|---|---|---|
| **1. Armor, KE, HEAT & ERA** | Small arms (`PEN <= 3`) bounce for **`0 HP`** against heavy armor (`FA >= 5`). **Kinetic (`KE`)** gains **`+1 AP` per `45 px` closer** and **ignores ERA**. **HEAT / ATGM** keeps constant penetration at max range, but **ERA halves/absorbs HEAT hits** until stripped. Side/rear hits use much thinner side/rear armor (`SIDE PEN!`, `REAR PEN!`). | Never let riflemen shoot frontally at MBTs — flank for side/rear shots, strip ERA with autocannons/ATGMs, or close the distance with high-PEN KE tank destroyers (`Javelin`, `Anvil`, `Stalker`). |
| **2. Strict Domain Gating** | Weapons only engage valid domains (`GND`, `AIR`, `BOTH`, `SEAD`). Ground-only tanks cannot shoot helicopters; air-only SAMs cannot shoot infantry; dual-purpose SPAAGs (`Shredder`, `Halcyon`, `Basilisk`) shoot **`BOTH`**. | Pair heavy armor with dedicated `F6 AA/EW` or `MANPADS` (`LAT`, `IGLA`, `WSP`). |
| **3. Radar AA ↔ SEAD ↔ Optical SAM** | Active **`[R]` Radar AA** (`Patriot`, `Pike`, `Medusa`, `Shredder`) detects stealth aircraft at **`~418 px`** and outranges helos, **but emits a radar signature** that **`SEAD` hunters** (`Peregrine SEAD`, `Ironclad SEAD-Rook`, `Harbinger SEAD-EW`) snipe from long range. **Optical SAMs** (`Aegis-SAM`, `Arrow-10`, `Needle`, `MANPADS`) are **100% immune to SEAD**! | Press **`[R]`** to shut down your Radar AA when enemy SEAD enters the airspace, then flip it back on once SEAD passes — or anchor your frontline with Optical SAMs. |
| **4. Thermobaric & Neuro-Toxin vs Sealed Armor** | **Thermobaric (`THM`)** and **Neuro-Toxin (`TOX`)** weapons bypass building/forest cover protection to flush entrenched infantry and inflict massive suppression — **but deal `0 HP` to sealed heavy armor**! | Use `Pacifiers`, `Furnace`, `Kiln`, `TOS`, `Viper`, and `Venom` to evict enemy garrisons from Bravo and Black Forest; counter them with sealed MBTs and IFVs. |
| **5. Indirect Artillery, Corrected Shot & Counter-Battery** | Indirect artillery (`[B]` HE / `Shift+B` Smoke) has a minimum range and natural scatter. Having a friendly **Recon (`TAB_REC`)** unit spotting the target grants **Corrected Shot (`-45%` scatter)**. Firing indirect artillery emits a **Counter-Battery Ping** visible through Fog of War! | **Shoot and scoot:** immediately shift-queue or move your SPH/MLRS after firing a salvo, and always spot targets with a Scout/UAV first. |
| **6. Cohesion, Morale & Unit Traits** | Heavy fire raises **Stress**, dropping accuracy, reload speed, and movement speed until a unit **Routs** (`ROUTED`). **`RESOLUTE`** resists stress; **`SHOCK`** dominates close-quarters (`< 120 px`); **`TERROR_AURA`** spikes nearby enemy stress; **`EXPENDABLE`** swarms panic fast unless stabilized by an **`OVERSEER`** aura (`Foreman`, `Commissar`, `Overseer MP`). | Keep `OVERSEER` leaders near Ferrum-9 swarms, pop **`[G]` Smoke** to break LOS on stressed tanks, and cycle wounded units back to Supply trucks. |
| **7. Terrain Affinity Mastery** | Units carry biome badges: **`[WDS]`** (Woods), **`[URB]`** (Urban), **`[OPN]`** (Open Ground), **`[AMP]`** (Amphibious). Units gain speed, accuracy, or damage bonuses in their home terrain and move slower (`75%`) when forced outside it. **`AMPHIBIOUS`** units cross deep rivers freely; **`SUBTERRANEAN`** (`Mole`) burrows under open soil (blocked by concrete/water). | Fight in **your** terrain: keep open-ground rail-tanks (`Paladin`, `Anvil`, `Gorgon`) on highways/ridges, put `[WDS]` troops (`Jaegers`, `VDV`, `Spetsnaz`, `Widows`) in forests, and breach cities with `[URB]` squads. |

---

## 4. Recon, Stealth Mode & Urban Garrison Warfare

### Eyes Win Battles (Optics vs Stealth)
- Every unit has an **Optics** rating and a **Stealth** rating. If you can't see a hidden enemy ATGM or sniper in the treeline, it will destroy your advancing tanks without drawing return fire.
- **Dedicated Recon (`F3 REC`)** carries massive optics (`5800–7800`) and projects **`0` AoC** so scouts can slip into enemy flanks unnoticed.
- **`GSR` Ground-Surveillance Radar** (`Argus GSR`, `Hound GSR`, `Spider-Eye GSR`) cuts straight through forest and stealth concealment — bring at least 1–2 GSR scouts on **Black Forest** or against **Chimera**!
- **Stationary `SNIPER` squads** (`Specter`, `Bore-Sight`, `Widow`) earn **`+35%` Exceptional+ stealth** and a **first-shot ambush bonus** when holding still in woods or buildings.

### Stealth Mode (`[H]`)
- Press **`[H]`** on any unit to toggle **Stealth Mode**:
  - **Holds fire silently** (never breaks cover by taking low-odds potshots).
  - Projects **`0` AoC / zone influence** (even Command Units in Stealth Mode will not alert the enemy!).
  - Creeps cautiously at **`72%` speed** with up to **`2.4×` concealment** inside dense woods and multi-story buildings.
- Use `[H]` to sneak CVs into flanking towns, slip ATGMs into ambush lanes, or hold a recon spotter silently in a 3-story spire overlooking Bravo.

### Multi-Story Buildings & Garrisons
- Right-click any friendly or neutral building with garrisonable infantry (`can_garrison`) to enter it — or press **`[Y]`** with a loaded APC/IFV and click a building to **drive right up and Auto-Garrison** on arrival!
- **Height Advantage:**
  - **1-Story (`1F`):** `+12%` range & optics
  - **2-Story (`2F`):** `+24%` range & optics (`2` squad capacity)
  - **3-Story Spire (`3F`):** **`+38%` range & optics** (`3` squad capacity) — priceless for `ATGM`, `MANPADS`, and `Sniper` recon!
- **Building Collapse:** Watch building HP bars! When a building approaches collapse (`< 25% HP`), hit **`[E]` Evacuate** immediately before the rubble kills or stuns your garrison. Use **`Alt+RMB`** to force-demolish suspected enemy buildings even when fogged.

---

## 5. Complete Controls & First-Class Unit Actions

All active unit abilities are powered by a unified **First-Class Action Bar** ([src/engine/actions.rs](../src/engine/actions.rs)). Whenever you select units, **only their valid actions appear as clickable HUD pills** above the timeline alongside live cooldown timers and the bottom-right context keybind card. Press **`[K]`** in-game anytime for the full keybind overlay.

### Mouse & Formation Controls
| Input | Action |
|---|---|
| `LMB` / Drag-Box | Select unit(s) (`Double-Click`: select all visible units of same class; `Shift+LMB`: add/remove) |
| `RMB` | Context Move / Attack Enemy / Garrison Building / Board Friendly Transport |
| `RMB-Drag` | **Oriented Tactical Formation** — drag to draw your exact facing angle & firing line |
| `Alt + RMB` | Force Attack Ground / Demolish Building |
| `T` | Cycle Formation Shape (`KEEP` · `LINE` · `WEDGE` · `COLUMN` · `SPREAD`) |
| `1–9, 0` | Select Control Group / Platoon (`Ctrl+1–0`: assign selection to group) |
| `MMB-Drag` / `WASD` / Arrows | Pan camera (`Home`: recenter on battlefield) |
| `Mouse Wheel` / `+` / `-` | Smooth cursor-anchored zoom (`0.28×` theater overview to `2.5×` street close-up) |

### First-Class Unit Actions (All 15 `ActionId` Hotkeys)
| Key | Action | Who Uses It / Notes |
|---|---|---|
| **`[Q]`** | **Attack-Move** | Advance and automatically halt to engage spotted targets in weapon range. |
| **`[Z]`** | **Reverse Move** | Pull armored vehicles backward while keeping thick **Front Armor & ERA** facing the enemy! |
| **`[X]`** | **Stop** | Halt movement and clear queued orders immediately. |
| **`[H]`** | **Toggle Stealth Mode** | Silent hold-fire, `0` AoC/CV capture, `72%` creep speed, deep cover concealment. |
| **`[R]`** | **Toggle Radar AA** | Turn Radar AA ON (long-range stealth-air detection) or OFF (100% SEAD evasion!). |
| **`[B]`** | **Arty Fire Position (HE)** | Target indirect artillery barrage (`SPH`, `MLRS`, `TOS`, `Mortar`). Better accuracy with Recon LOS! |
| **`[Shift+B]`** | **Arty Smoke Barrage** | Drop a line of sight-blocking smoke shells (`Sledge`, `Mortar`, smoke-capable arty). |
| **`[G]` / `[Shift+G]`** | **Pop Smoke** | Launch defensive smoke screen at cursor (`Shift+G`: instant self-smoke under unit!). |
| **`[J]`** | **Jetpack Leap** | Vault walls, rivers, and enemy frontlines (`Seraph Jumpers`, etc.). |
| **`[P]`** | **Phase Blink** | Instant short-range quantum teleport (`Null-Sec Phase`, `Mantis Stalkers`). |
| **`[N]`** *(or `[P]`)* | **Mole Burrow / Surface** | Tunnel underground (`-80%` damage) across open soil (`Mole Drill-APC`; blocked by concrete/water). |
| **`[U]`** | **Unload Now** | Immediately disembark all embarked infantry from selected APCs/IFVs. |
| **`[Y]`** | **Unload-at-Point / Garrison** | Drive transport to ground point or building and auto-unload/auto-garrison on arrival. |
| **`[L]`** | **Board Transport** | Order foot infantry to embark into a clicked friendly APC/IFV (`APC` cap 2, `IFV` cap 1). |
| **`[E]`** | **Evacuate Building** | Exit garrisoned building immediately (essential before collapse or thermobaric attack!). |

### Reinforcements, Overlays & System Keys
| Key | Function |
|---|---|
| `F1`–`F7` | Open Deck Reinforcement Tabs (`LOG`, `INF`, `REC`, `ARM`, `ART`, `AA/EW`, `VTL`) |
| `Alt + 1–8` | Quick-select card slot in the active deck tab, then `LMB` on map to call in |
| `+WAVE[X]` *(HUD button)* | 1-click **Platoon Wave Call-In** — deploys available cards from Platoon `X` in formation |
| `C` | **Line-of-Sight (LOS) Preview** — inspect exact elevation/building/forest sightlines at cursor |
| `F` | Toggle **Fog of War** (in AI vs AI spectator or replay review) |
| `K` | Toggle full **Keybind Reference** overlay |
| `V` | Open **Video & Resolution Settings** (`F11`: borderless fullscreen) |
| `M` | Toggle reactive synthwave music |
| `Space` | Pause / Resume (or Launch Battle immediately during Deploy phase) |

---

## 6. Faction Guide: The 3 Rogue Corporate AIs (137 Units)

Every faction has **45–46 completely unique units** (137 bespoke isometric sprites, zero reuse), asymmetric 50-AP tab cost curves, and **18 official combined-arms Regiments**.

### 1. `AEGIS // PAX-0` (*The Quietus Mandate* — 46 Units)
- **Visual Identity:** Ceramic Slate & Electric Cyan.
- **Doctrine:** NATO precision combined-arms — stabilized optics, strong ERA armor, superior ranged air-defense, precision GMLRS/Verdict counter-battery, and disciplined high-tech infantry.
- **Signature Units:**
  - **`Justicar Recon-CV (CMDL)`** — Fast wheeled `DEPLOY_RECON` CV (`speed 510`) for rapid opening zone capture.
  - **`Sylvan Jaegers (JGR)` & `Specter SF (SPC)`** — Forward-deploy woodland shock & sniper recon.
  - **`Vanguard Strider (MCH)` & `Paladin MBT`** — River-wading assault strider and ERA frontline tank.
  - **`Javelin KE-22 TD` & `Crawler-Mech`** — High-penetration tank-killer and woods walker.
  - **`Patriot-L SAM` & `Falcon CAP`** — Long-range IADS umbrella and air-superiority interceptors.
- **Strengths:** Precision ranged duels, strong optics (`Argus GSR`), versatile multi-biome infantry, and top-tier air defense.
- **Watch Out For:** High unit costs; losing expensive tanks to flanking ATGMs or letting Ferrum-9 heavy armor close the distance hurts.
- **Top Official Regiments:**
  - *Beginner / Balanced:* `PAX-0 COMBINED`, `4TH SYLVAN CITADEL`
  - *Competitive Leaders:* `JUSTICAR PHANTOM-SLAYER` (**#1**, fast forward CVs + dual GSR + Falcon CAP), `JUSTICAR SKY-BREAKER` (**#2**, anti-air & KE-22 armor), `VANGUARD IRON-KESTREL` (**#5**, Black Forest specialist).

### 2. `FERRUM-9 // THE FOUNDRY` (*The Paperclip Titan* — 46 Units)
- **Visual Identity:** Riveted Cast-Iron & Furnace Orange.
- **Doctrine:** PACT mechanized mass — brutal armor HP (`108%` faction hull bonus), ERA-armored brawlers, Overseer-stabilized infantry, thermobaric garrison-cleaners, subterranean Mole drills, heavy 203mm artillery, and lethal attack gunships.
- **Signature Units:**
  - **`Moloch-80U ERA` & `Terminator BMPT`** — Heavy frontline battle tank and twin-autocannon + Ataka ATGM urban/woods shredder.
  - **`Desant Shock-VDV` & `Spetsnaz Razvedka`** — Forward-deploy woodland shock troops & thermobaric SF recon.
  - **`Caiman PT-76 Amphib Recon`** — Fast swimming forward-deploy recon light tank.
  - **`Smelter TOS-Rocket` & `Colossus 203mm Pion`** — Thermobaric MLRS forest/city clearer and devastating 203mm counter-battery SPH.
  - **`Shredder Tunguska`, `Arrow-10 Optical SAM`, `Static-Mill EW`** — Dual-purpose SPAAG + SEAD-immune AA + EW jammer screen.
  - **`Scorpion-50 Shark` & `Hornet Rocket-VTOL`** — Heavy coaxial gunships and fast rocket-pod flankers.
- **Strengths:** Overwhelming Fulda Sprawl & Airfield armored pushes, devastating thermobarics vs buildings/woods, strong SEAD-immune AA, and `Salvage` economy (`Reclaimer` / `Smelter Bulk-Depot`).
- **Watch Out For:** Slower main-belt CVs (`Foundry`/`Foreman`) mean you often trail early VP until your main fist hits — protect your `Hound GSR` scouts on Black Forest!
- **Top Official Regiments:**
  - *Beginner / Balanced:* `79TH FOUNDRY COMBINED`, `24TH VDV AIR-RAID`
  - *Competitive Leaders:* `CAIMAN SKY-IRON PURGE` (**#3**, BLITZ all-rounder with Vet-2 Moloch/BMPT, TOS, Shredder + Static-Mill EW), `FOREMAN CAIMAN-SLAYER` (**#9**, Black Forest & Chimera hunter), `COLOSSUS IRON-CRUSHER` (**#10**, heavy armor & 203mm counter-meta), `FOREMAN SHARK-HUNTER` (**#12**, Fulda Sprawl & Aegis killer).

### 3. `CHIMERA // VELVET NULL` (*The Solipsist Vivisectionist* — 45 Units)
- **Visual Identity:** Obsidian Chitin & Toxic Magenta.
- **Doctrine:** High-tempo airborne/spec-ops forward deploy, stealth infiltration, hover mobility, psychological **Terror / Neuro-Toxin** suppression, and devastating ERA-piercing close ambushes.
- **Signature Units:**
  - **`Wraith CMD Bike` & `Sovereign Spider CV`** — Blistering `DEPLOY_RECON` command units (`500` speed stealth bike & Terror-Aura walker) that seize sectors immediately at match start.
  - **`Gorgon Heavy-Mech`, `Hydra Rail-Hover` & `Shade Hover-IFV`** — Apex ERA terror walker paired with amphibious hover armor and stealth strike carriers that ignore river bottlenecks.
  - **`Chitin-Guard`, `Kraken ERA-Breakers`, `Mantis Stalkers`** — Resilient woodland/urban infantry, ERA-piercing close-AT, and stealthed Phase-Blink ambushers.
  - **`Viper Neuro-Toxin` & `Venom Toxin SPH`** — Cover-bypassing psychological suppression that breaks enemy garrisons in seconds.
  - **`Nightjar Stealth VTOL` & `Needle Optical SAM`** — Low-observable strike helicopters and SEAD-immune mobile AA.
- **Strengths:** Unmatched opening tempo (`VP600` dominance), supreme Black Forest stealth warfare, amphibious river-hooks on Airfield, and terror/toxin morale warfare.
- **Watch Out For:** Fragile fast CVs die quickly if left exposed in open highway lanes — hide `Wraith` / `Sovereign` in woods/cover and watch out for enemy `GSR` radar scouts.
- **Top Official Regiments:**
  - *Beginner / Balanced:* `VELVET NULL COMBINED`, `1ST GORGON SPEARHEAD` (**#8**)
  - *Competitive Leaders:* `GORGON REAPER-FIST` (**#4**, dominant on Black Forest & Airfield), `SHADE HOVER-STRIKE` (**#7**, fast amphibious hover blitz), `CHITIN IRON-PHALANX` (**#11**, heavy woodland & counter-tech grind).

---

## 7. Theater Guide: Maps & Terrain Mastery

### Map 1: `SECTOR 07 // FULDA SPRAWL` (`9 pts`: `A+1 · N+2 · B+3 · S+2 · C+1`)

![Fulda Sprawl Mid-Battle Urban Citadel](screenshots/battle_fulda_sprawl.png)

- **Layout:** Asymmetric diagonal S-river splitting West-Bank and East-Bank **Bravo // Riverbend Citadel (`+3/+4`)**, flanked by **Kestrel Fields** hedgerow farmland (North) and **Blackwood Timber** (South), with paved highway bridges and 3 perpendicular rocky fords.
- **How to Win:**
  - **Rush Bravo's 3-Story Spires (`3F+38%`)** during Deploy using loaded APCs/IFVs (`[Y]` Unload-at-Building) — whoever owns the river-overlooking towers controls the main bridge!
  - Don't tunnel-vision the center bridge: **Amphibious** (`Caiman`, `Vanguard`, `Shade`, `Gorgon`) and **Ford** pushes through North Kestrel Fields or South Blackwood split the defender's AA and encircle Bravo.
  - Bring **Thermobaric / Toxin / Mortar Smoke** to crack fortified East/West-Bank Bravo towers.

---

### Map 2: `BLACK FOREST // DARK STREAM` (`9 pts`: `A+1 · N+2 · B+3 · S+2 · C+1`)

![Black Forest Stealth Woodland & Darkwood Crossroads](screenshots/battle_black_forest.png)

- **Layout:** Heavy old-growth woodland (~45%+ forest cover) carved by winding logging roads, narrow straight forestry firebreaks, two offset woodland lakes, and **Bravo // Darkwood Hub** crossroads town.
- **How to Win:**
  - **Recon & `GSR` are mandatory:** Dense timber shrinks standard vehicle vision to point-blank ambush range. Screen every armor push with `GSR` (`Argus`, `Hound`, `Spider-Eye`) and forward `[WDS]` infantry (`Sylvan Jaegers`, `Desant VDV`, `Spetsnaz`, `Widows`, `Kraken`).
  - **Never drive expensive open-affinity MBTs solo into deep woods** — pair them with `BMPT`, `Kiln Flame-Tank`, `Crawler-Mech`, or infantry scouts, and shell suspected enemy ambush treelines with `TOS` / `Venom` / `Mortar`.
  - Use **`[H]` Stealth Mode** on snipers and ATGMs along forestry firebreaks to ambush highway columns in the side armor.

---

### Map 3: `BLACKOUT AIRFIELD // CANYON` (`12 pts`: `A+1 · N+3 · B+4 · S+3 · C+1`)

![Blackout Airfield Runway & Canyon Warfare](screenshots/battle_blackout_airfield.png)

- **Layout:** Wide exposed diagonal NATO runway & cross-taxiway centerpiece (`Bravo +4`), **Timber Depot** North (`+3`), winding southern **Canyon River Crossing** (`+3`), perimeter expressways, and elevated canyon ridges.
- **How to Win:**
  - **Long-Range Firepower & Air Control Rule:** Open tarmac gives `380–450 px` KE Tank Destroyers (`Javelin`, `Anvil`, `Stalker`), ATGMs (`Shturm`, `Sentinel`), and heavy MBTs unobstructed sightlines across the entire apron.
  - **Use Smoke (`[G]` / `Shift+B`) to cross the runway!** Advancing across open tarmac without smoke or SEAD suppression gets shredded.
  - **Control the Skies & Canyon Flanks:** Deploy layered **Radar SAM + Optical SAM** (`[R]` micro against SEAD!), and use amphibious hover/swim forces (`Gorgon`, `Shade`, `Caiman`, `Vanguard`) to hook across the southern canyon river while main armor pins the runway.

---

## 8. Armory Guide: Building 50-AP Regiments & Platoons

![50-AP Regiment & Named Platoon Armory](screenshots/armory_platoons.png)

Press **`[A]`** from the Launch Menu to open the full-screen **Armory**:

1. **Two Views (`PLATOONS | BY TAB`):**
   - **Platoon View (default):** Organize your battlegroup into up to **10 Named Combined-Arms Platoons** (mapped directly to in-battle Control Groups `1–9, 0`), each with its own default formation (`WEDGE`, `LINE`, `SPREAD`, `COLUMN`, `KEEP`).
   - **By Tab View:** Classic 7-tab WARNO matrix (`LOG`, `INF`, `REC`, `ARM`, `ART`, `AA/EW`, `VTL`) showing escalating per-tab Activation Point (AP) slot costs (`50 AP` max).
2. **Veterancy (`V0–V3`) vs Availability:**
   - Click any card to inspect its 32-direction **Tactical Dossier** turntable and live Veterancy buttons.
   - Higher veterancy dramatically improves **Accuracy (`ACC`)**, **Reload Speed (`RLD`)**, **Suppression Resistance (`SUP`)**, and **Recovery (`REC`)**, while reducing card **Availability** — elite `Vet 2` armor and shock infantry win head-to-head duels, while `Vet 0–1` support/CV/supply maximizes depth!
3. **Transport Pairing (`ON FOOT`, `APC`, `IFV`, `MOLE`):**
   - Pick each infantry unit once and customize its transport right on the card.
   - Remember: leave forward-deploy (`FWD`) infantry, ATGM teams, and stealth scouts **`ON FOOT`** (`NO_TRANSPORT`) so they keep their `36%` Recon Forward deployment and stealth! Pair urban breachers with armed IFVs (`Valkyr`, `Boar-2`, `Shade`) or `Mole` subterranean drills.
4. **Checklist for a Strong 50-AP Regiment:**
   - **`>= 11` Reserve CVs** (mix of 1 durable armored CV + 1 fast/forward CV).
   - **At least 1 Supply unit** (`Hopper` / `Pelican` / `Smelter Bulk-Depot` / `Parasite`).
   - **Layered Recon:** 1 UAV (`Kestrel`/`Oracle`/`Moth`/`Owl`/`Echo`) + 1 `GSR` anti-stealth scout + 1 combat/sniper recon.
   - **Layered AA:** Combine long-range Radar AA with SEAD-immune Optical SAM or MANPADS.
   - **Smoke Capability:** At least 1 smoke mortar (`Sledge`/`Mortar`) or smoke-equipped frontline armor/APCs.
   - **Combined-Arms Counters:** Mix KE anti-armor, cover-bypassing anti-garrison (`THM`/`TOX`), and `[WDS]`/`[URB]` infantry so no single map catches you flat-footed.
5. **Save & Share:** Saved armies persist as JSON in `~/.config/neon-order/armies/` and export as compact shareable `NO1-...` deck codes.

---

## 9. AI Commander Difficulties & Winning Tips

### AI Commander Tiers (Zero Cheats, Honest Fog of War)
| Difficulty | Command Budget (APM) | Unlocked Playbook |
|---|---|---|
| **`EASY`** | `2 cmd / 3.0s` | Basic frontline deployment and sector pushes — great for learning controls. |
| **`MEDIUM`** | `3 cmd / 2.0s` | Cohesive squad formations, flanking maneuvers, and basic building garrisons. |
| **`HARD`** | `4 cmd / 1.4s` | Raiding, smoke breaches, radar toggling vs SEAD, and medevac cycling. |
| **`BRUTAL`** | `6 cmd / 1.0s` | Full Art-of-War suite: 10 terrain deployment doctrines, mid-match strategy pivots, live Pass S6 troop diversion, counter-battery artillery, and combined-arms reserve waves. |

### 8 Quick Tips to Win More Matches
1. **Use `[C]` LOS Preview during Deploy:** Before locking in ATGMs, tanks, or 3F garrisons, hover `[C]` over ridges and city corners to verify clean fire lanes.
2. **Never Fight Outnumbered in the Open:** If enemy heavy armor rolls into an open field against fewer units, pop **`[G]` Smoke** and **`[Z]` Reverse Move** into cover or wait for your `+WAVE[X]` reinforcements.
3. **Micro `[R]` Radar AA:** Keep Radar AA `OFF` until enemy helicopters or stealth aircraft appear — or bait enemy SEAD into an Optical SAM (`Arrow-10` / `Needle` / `MANPADS`) trap!
4. **Shuttle Foot Troops with Empty APCs:** After unloading your opening urban squads, send empty APCs (`[L]` Board) back to taxi arriving foot ATGMs, MANPADS, and riflemen straight to the frontline.
5. **Counter-Battery Enemy Artillery:** When a red counter-battery ping flashes in the enemy rear, immediately dial **`[B]` Fire Position** onto it with your own SPH/MLRS — and always relocate your own guns right after firing.
6. **Flush Stubborn Garrisons Properly:** Don't throw normal riflemen headlong into a `3F+38%` fortified tower — suppress it with thermobarics/toxin (`Pacifier`, `Kiln`, `Furnace`, `TOS`, `Viper`), direct-fire demolition (`Alt+RMB` with tanks/BMPTs), or smoke the tower and bypass it.
7. **Hide One Backup CV in `[H]` Stealth:** Tucking a stealthed light CV near a quiet flank lets you instantly un-stealth (`[H]`) and ninja-flip a sector the moment the enemy over-commits to Bravo.
8. **Watch AI vs AI on `BRUTAL` to Study Matchups:** Load any two of the 54 official Regiments in `[2] AI VS AI` with Fog of War off (`[F]`) to study opening deploy belts, platoon terrain placement, and counter-strategies live!
