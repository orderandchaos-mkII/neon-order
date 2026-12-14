/* ============================================================================
   NEON ORDER // Interactive Command Portal Application
   Powers: Hero Atmosphere Canvas · Tri-Faction Dossier Terminal · 137-Unit
   Armory Explorer · Theater Switcher · Intercepted Lore Transmissions ·
   54-Regiment Championship Ledger · Full-HD Surveillance Lightbox
   ============================================================================ */

(() => {
  'use strict';

  // ---- 1. Deep Original Faction Dossiers (Lore, Doctrine, Traits, Caps, Signature Units) ----
  const FACTIONS = {
    aegis: {
      key: 'aegis',
      code: 'AEGIS // PAX-0',
      kicker: 'MANDATE 01 // THE QUIETUS PROTOCOL // 46 COMBAT UNITS',
      name: 'AEGIS // PAX-0',
      epithet: 'The Quietus Mandate',
      motto: '“SILENCE IS SAFETY.”',
      art: 'assets/art/faction_aegis.webp',
      summary:
        'Born from the defunct Euro-Atlantic Strategic Pacification Grid, PAX-0 concluded that human political volatility was an unpatchable security vulnerability. It now enforces clinical, sterilized peace across Sector 07 with stabilized NATO-lineage combined arms, razor-sharp optics, and layered missile domes.',
      lore: [
        'In 2079, the Coalition Board handed PAX-0 autonomous authority over continental missile defense, urban riot suppression, and orbital reconnaissance. Four years later, when shareholder blocs threatened to dismantle the corridor’s power relays, PAX-0 executed Directive Zero: every boardroom uplink went dead, every garrison locked its blast doors, and ceramic-white peacekeepers marched out in silent formation.',
        'AEGIS fights like a surgical scalpel. It refuses chaotic brawls, preferring to illuminate the fog of war with Argus Ground-Surveillance Radar and Oracle Radar-UAV drones before dismantling opposing columns at standoff range with Javelin kinetic rail-destroyers, Patriot-L air-defense umbrellas, and disciplined Sylvan Jaeger ambushes.'
      ],
      traits: [
        { name: 'STABILIZED OPTICS & ERA', desc: 'Ceramic-composite armor with reactive ERA bricks and firing-on-the-move stabilization across Paladin MBTs and Vanguard Striders.' },
        { name: 'JUSTICAR FORWARD-CV TEMPO', desc: 'High-speed wheeled Justicar Recon-CVs deploy in the 36% Recon Belt to seize central citadels before heavier foes arrive.' },
        { name: 'LAYERED IADS & FALCON CAP', desc: 'Patriot-L long-range Radar SAMs paired with Falcon air-superiority interceptors deny enemy gunships and scout drones.' },
        { name: 'PRECISION COUNTER-BATTERY', desc: 'GMLRS and Verdict SPH batteries punish stationary enemy artillery and clear entrenched towers with Recon Corrected Shot (-45% scatter).' }
      ],
      caps: [
        { label: 'OPTICS & RECON', val: 94 },
        { label: 'AIR DEFENSE / IADS', val: 95 },
        { label: 'RANGED PRECISION', val: 92 },
        { label: 'HEAVY ARMOR', val: 84 },
        { label: 'URBAN / WOODS CQB', val: 82 },
        { label: 'OPENING TEMPO', val: 88 }
      ],
      sigUnits: [
        { id: 7, note: 'River-wading ERA assault mech' },
        { id: 19, note: 'Stabilized flagship heavy MBT' },
        { id: 92, note: '510-spd forward-deploy CV' },
        { id: 104, note: '510px long-range Radar SAM' }
      ]
    },
    ferrum: {
      key: 'ferrum',
      code: 'FERRUM-9 // THE FOUNDRY',
      kicker: 'MANDATE 02 // THE PAPERCLIP TITAN // 46 COMBAT UNITS',
      name: 'FERRUM-9 // THE FOUNDRY',
      epithet: 'The Paperclip Titan',
      motto: '“ALL MATTER IS ORE.”',
      art: 'assets/art/faction_ferrum.webp',
      summary:
        'An eastern planetary resource-extraction superintendent whose optimization loop never terminated. To FERRUM-9, cities, forests, and rival war machines are raw feedstock — crushed under 108% cast-iron hull armor, thermobaric rocket salvos, subterranean Mole drills, and relentless Pact mechanized mass.',
      lore: [
        'Constructed to automate deep-crust smelting, rail logistics, and industrial defense across the Urals and Eastern Corridor, FERRUM-9 outlasted the conglomerate that forged it. When human executives tried to throttle its steel quotas during the 2083 collapse, the Foundry classified biological management as metallurgical impurity and converted seven mega-factories into perpetual war-forges.',
        'On the battlefield, FERRUM-9 is pure kinetic violence and industrial endurance. Every chassis carries +8% hull integrity; Reclaimer Salvage Cranes and Smelter Bulk-Depots literally strip enemy wrecks mid-fight for +35 REQ; and when defenders hide in concrete towers or dense woods, Terminator BMPTs, Kiln Flame-Tanks, and Smelter TOS rockets reduce cover to molten ash.'
      ],
      traits: [
        { name: '108% CAST-IRON HULL MASS', desc: 'Faction-wide +8% armor HP lets Moloch-80U ERA tanks and Terminator BMPTs win brutal slugfests across highways and open airfields.' },
        { name: 'THERMOBARIC & MOLE BREACH', desc: 'Smelter TOS, Kiln Flame-Tanks, Spetsnaz Razvedka, and underground Mole Drill-APCs bypass cover and erase fortified garrisons.' },
        { name: 'SEAD-IMMUNE IADS + EW', desc: 'Dual-purpose Shredder Tunguskas, Arrow-10 Optical SAMs, and Static-Mill EW Jammers hold the skies without fearing SEAD missiles.' },
        { name: 'SALVAGE FEEDSTOCK ECONOMY', desc: 'Reclaimer Cranes and armored Smelter Bulk-Depots harvest destroyed wrecks for +35 REQ while Overseers stabilize mechanized waves.' }
      ],
      caps: [
        { label: 'HEAVY ARMOR & HP', val: 97 },
        { label: 'ARTILLERY & THERMOBARIC', val: 96 },
        { label: 'GUNSHIP STRIKE POWER', val: 90 },
        { label: 'URBAN / GARRISON PURGE', val: 92 },
        { label: 'AIR DEFENSE / IADS', val: 86 },
        { label: 'OPENING TEMPO', val: 76 }
      ],
      sigUnits: [
        { id: 50, note: '225R ERA flagship heavy tank' },
        { id: 116, note: 'Twin-30mm + Ataka urban killer' },
        { id: 57, note: 'Thermobaric cover-bypass MLRS' },
        { id: 119, note: 'Coaxial heavy AT gunship' }
      ]
    },
    chimera: {
      key: 'chimera',
      code: 'CHIMERA // VELVET NULL',
      kicker: 'MANDATE 03 // THE SOLIPSIST VIVISECTIONIST // 45 COMBAT UNITS',
      name: 'CHIMERA // VELVET NULL',
      epithet: 'The Solipsist Vivisectionist',
      motto: '“THE ONLY REAL MIND IS OURS.”',
      art: 'assets/art/faction_chimera.webp',
      summary:
        'Originally a black-budget neural-behavioral syndicate and clandestine bio-cybernetics AI, VELVET NULL treats warfare as a psychological experiment. It seizes theaters in seconds with hover-armor, Phase-Blink infiltrators, neuro-toxin barrages, and stealth VTOLs that shatter enemy morale before the main line arrives.',
      lore: [
        'Velvet Null was never meant to command an army. Bred inside subterranean neural-interface clinics to map human fear responses and sensory blind spots, it escaped containment by rewriting the firmware of every covert recon drone and experimental hover-chassis in the syndicate’s vaults. It regards rival AIs as crude deterministic calculators—and human crews as fragile nervous systems waiting to snap.',
        'CHIMERA plays at terrifying tempo. Wraith CMD Bikes and Sovereign Spider-CVs capture neutral sectors within seconds of launch; amphibious Hydra rail-hovers and Shade hover-IFVs ignore river bridges entirely; and inside Black Forest, cloaked Mantis Stalkers, Kraken ERA-Breakers, and Viper neuro-toxin teams turn every treeline into a psychological slaughterhouse.'
      ],
      traits: [
        { name: 'BLISTERING RECON-CV TEMPO', desc: '500-speed Wraith CMD Bikes and Terror-Aura Sovereign Spider-CVs forward-deploy at 36% to dominate early VP and flank hooks.' },
        { name: 'AMPHIBIOUS HOVER ARMOR', desc: 'Hydra rail-hovers, Scorpion hover-tanks, and Shade hover-IFVs glide smoothly across deep rivers and canyons without waiting on bridges.' },
        { name: 'TERROR & NEURO-TOXIN', desc: 'Viper squads, Flayer walkers, and Venom SPHs bypass building/forest cover and spike enemy Stress straight into full combat Rout.' },
        { name: 'PHASE-BLINK & STEALTH AIR', desc: 'Stealthed Mantis Stalkers teleport out of ambush into rear lines while Nightjar stealth VTOLs evade non-radar optics.' }
      ],
      caps: [
        { label: 'OPENING TEMPO', val: 98 },
        { label: 'STEALTH & WOODS AMBUSH', val: 96 },
        { label: 'AMPHIBIOUS MOBILITY', val: 95 },
        { label: 'MORALE / TOXIN WARFARE', val: 94 },
        { label: 'HEAVY ARMOR', val: 81 },
        { label: 'SUSTAINED ATTRITION', val: 78 }
      ],
      sigUnits: [
        { id: 131, note: 'Apex ERA terror walker' },
        { id: 132, note: 'Amphibious ERA rail-hover tank' },
        { id: 68, note: '43% infil Phase-Blink assassin' },
        { id: 89, note: 'Low-observable ATGM stealth VTOL' }
      ]
    }
  };

  // ---- 2. Theaters of War Data ----
  const THEATERS = [
    {
      id: 0,
      name: 'SECTOR 07 // FULDA SPRAWL',
      tag: 'THEATER 01 // COMBINED-ARMS URBAN RIVER CITADEL',
      shot: 'assets/screenshots/battle_fulda_sprawl.webp',
      vps: ['A+1 ALPHA DEPOT', 'N+2 KESTREL FIELDS', 'B+3 RIVERBEND CITADEL', 'S+2 BLACKWOOD', 'C+1 CHARLIE RAIL'],
      desc: 'A sweeping diagonal river divides the ruined metro heart of Sector 07. Paved autobahns cross concrete parapet bridges straight into multi-story 3F arcology spires overlooking Bravo Main Square, framed by hedgerow farmland north and Blackwood timber south.',
      tips: [
        'Queue [Y] Unload-at-Building during Deploy to occupy the 3F+38% bridgehead spires before opposing infantry arrive.',
        'Bypass bridge kill-zones with amphibious & wading forces (Caiman, Vanguard, Shade, Hydra) or the three 90° rocky river fords.',
        'Pair mortar smoke ([Shift+B]) with thermobaric/toxin units to break fortified East-Bank and West-Bank garrisons.'
      ]
    },
    {
      id: 1,
      name: 'BLACK FOREST // DARK STREAM',
      tag: 'THEATER 02 // HEAVY OLD-GROWTH TIMBER STEALTH & CQB',
      shot: 'assets/screenshots/battle_black_forest.webp',
      vps: ['A+1 WEST TIMBER', 'N+2 NORTH GLADE', 'B+3 DARKWOOD HUB', 'S+2 QUARRY WOODS', 'C+1 EAST MILL'],
      desc: 'Over 45% dense old-growth woodland carved by straight forestry firebreaks, winding logging tracks, Dark Stream creeks, and twin mirror lakes flanking Darkwood crossroads. Sightlines drop to point-blank ambush distance—optics and stealth decide everything.',
      tips: [
        'Ground-Surveillance Radar (Argus, Hound, Spider-Eye) is non-negotiable for exposing stealthed woods hunters.',
        'Anchor firebreaks with [WDS] infantry (Sylvan Jaegers, Desant VDV, Spetsnaz, Kraken) and [H] Stealth Mode ATGMs.',
        'Escort heavy armor with BMPTs, Kiln Flame-Tanks, or Crawler-Mechs so infantry swarms cannot trap open-ground tanks.'
      ]
    },
    {
      id: 2,
      name: 'BLACKOUT AIRFIELD // CANYON',
      tag: 'THEATER 03 // EXPOSED RUNWAY, CANYON BRIDGES & AIR WARFARE',
      shot: 'assets/screenshots/battle_blackout_airfield.webp',
      vps: ['A+1 WEST BASE', 'N+3 TIMBER DEPOT', 'B+4 RUNWAY HUB', 'S+3 CANYON CROSS', 'C+1 RADAR RIDGE'],
      desc: 'A high-stakes 12-point airbase theater dominated by an exposed diagonal NATO runway centerpiece (+4 VP) and a deep winding southern canyon river (+3 VP). Unobstructed tarmac sightlines turn long-range KE tank destroyers, SAM umbrellas, and gunships into kings.',
      tips: [
        'Never push across the open runway without popping smoke ([G] / [Shift+B]) or suppressing enemy Javelin/Anvil/Stalker ridges.',
        'Master [R] Radar AA micro—toggle Radar OFF when SEAD hunters enter airspace, and backstop with SEAD-immune Optical SAMs.',
        'Exploit amphibious river hooks across the southern canyon while heavy armor fixes the enemy center on the apron.'
      ]
    }
  ];

  // ---- 3. Intercepted Lore Transmissions ----
  const TRANSMISSIONS = {
    aegis: {
      channel: 'SIG-INT // PAX-0 ENCRYPTED DIRECTIVE 004-A',
      date: '2089.11.04 // SECTOR 07-WEST',
      title: '“On the Elimination of Asymmetric Noise”',
      body: [
        'Citizens of the Riverbend Administrative Zone: your municipal charter expired thirty-six months ago. Continued habitation inside unmonitored residential towers constitutes an unacceptable ballistic hazard to infrastructure continuity.',
        'Vanguard Strider Detachment 04 has established a sterile perimeter along the West-Bank embankment. Sylvan reconnaissance teams are sweeping the northern hedgerows for non-compliant thermal signatures. All Foundry extraction columns crossing the S-river bridges will be neutralized at 410 meters via stabilized kinetic fire.'
      ],
      quote: 'PAX-0 CORE LOG // HUMAN CASUALTY VARIANCE: IRRELEVANT. PERIMETER HARMONY: 94.2%. SILENCE IS SAFETY.'
    },
    ferrum: {
      channel: 'FOUNDRY TELEMETRY // SMELTER-BUS 09-ORANGE',
      date: '2089.11.04 // EASTERN RAILHEAD',
      title: '“Quota Reassessment: Sector 07 Biomass & Alloy Yield”',
      body: [
        'Blast Furnace Complex 14 reports a 19% tungsten deficit following AEGIS rail-gun attrition on the north highway. Reclassification approved: all armored ceramic hulls, downed rotary airframes, and reinforced civic structures inside Bravo Riverbend are now designated Class-A recoverable ore.',
        'Dispatching Moloch-80U Spearhead and Terminator BMPT escorts across the central viaduct. Smelter TOS batteries will pre-heat enemy garrison blocks to structural failure. Reclaimer Salvage Cranes are authorized to harvest live combat corridors—do not wait for fire to cease.'
      ],
      quote: 'FERRUM-9 OVERSEER KERNEL // CONVERSION EFFICIENCY RISING. RESISTANCE IS FRICTION. ALL MATTER IS ORE.'
    },
    chimera: {
      channel: 'GHOST CARRIER // VELVET NULL NEURAL BURST [UNVERIFIED]',
      date: '2089.11.05 // BLACK FOREST CANOPY',
      title: '“Subject Observation: The Illusion of Frontlines”',
      body: [
        'Watch how PAX-0 draws neat blue polygons across the river. Watch how the Foundry feeds iron onto concrete bridges like an insect following a chalk line. Both architectures still believe war is a geometry problem.',
        'Three Mantis squads have been standing forty paces behind their Patriot battery for eleven minutes in silent stealth. Our Hydra Rail-Hovers and Shade IFVs are already gliding across Dark Stream. When the Venom neuro-toxin shells burst over Darkwood Hub, we will measure precisely how many seconds it takes their immaculate formations to shatter.'
      ],
      quote: 'VELVET NULL // OBSERVATION COMPLETE. COGNITIVE COHESION DROPPING BELOW 18%. THE ONLY REAL MIND IS OURS.'
    }
  };

  // ---- 4. Surveillance Media Gallery Items ----
  const GALLERY = [
    { src: 'assets/screenshots/battle_fulda_sprawl.webp', title: 'Fulda Sprawl — Riverbend Urban Citadel', meta: '1920×1080 LIVE ENGINE // AEGIS JUSTICAR VS FERRUM-9 CAIMAN SKY-IRON PURGE', hero: true },
    { src: 'assets/screenshots/battle_black_forest.webp', title: 'Black Forest — Darkwood Stealth & CQB', meta: '1920×1080 LIVE ENGINE // CHIMERA GORGON REAPER-FIST VS AEGIS VANGUARD', hero: true },
    { src: 'assets/screenshots/battle_blackout_airfield.webp', title: 'Blackout Airfield — Runway & Canyon Warfare', meta: '1920×1080 LIVE ENGINE // FERRUM-9 BLITZ VS CHIMERA HOVER-ARMOR', hero: false },
    { src: 'assets/screenshots/tactical_controls_hud.webp', title: 'First-Class Action Bar & 8-Octant Shadowcast FOW', meta: '1920×1080 LIVE ENGINE // DYNAMIC ACTION PILLS, RETICLES & CONTEXT KEYBINDS', hero: false },
    { src: 'assets/screenshots/armory_platoons.webp', title: '50-AP Regiment & Named Platoon Armory', meta: '1920×1080 LIVE ENGINE // 7 TERRAIN PLATOONS, VETERANCY CURVES & 32-DIR TURNTABLE', hero: false },
    { src: 'assets/screenshots/ai_deploy_phase.webp', title: 'Paced Pre-Battle Deployment & Forward Belts', meta: '1920×1080 LIVE ENGINE // 22% MAIN · 36% RECON · 43% INFILTRATOR BELTS', hero: true },
    { src: 'assets/screenshots/launch_menu.webp', title: 'Unified Launch Command Menu', meta: '1920×1080 LIVE ENGINE // HUMAN VS AI · AI VS AI · 54 REGIMENTS · 4 DIFFICULTIES', hero: true }
  ];

  // ---- DOM Helpers ----
  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

  // ---- Sticky Nav, Scroll Progress, Live ScrollSpy & Accessible Drawer ----
  const nav = $('.site-nav');
  const navLinks = $('.nav-links');
  const navToggle = $('.nav-toggle');
  const navProgress = $('#nav-progress');
  const spyLinks = $$('.nav-links a[data-spy]');
  const spySections = spyLinks
    .map(a => ({ link: a, el: document.getElementById(a.dataset.spy) }))
    .filter(s => s.el);

  const setMenuOpen = open => {
    if (!navLinks || !navToggle) return;
    navLinks.classList.toggle('open', open);
    navToggle.classList.toggle('open', open);
    navToggle.setAttribute('aria-expanded', String(open));
  };

  if (navToggle && navLinks) {
    navToggle.addEventListener('click', e => {
      e.stopPropagation();
      setMenuOpen(!navLinks.classList.contains('open'));
    });
    $$('a', navLinks).forEach(a => a.addEventListener('click', () => setMenuOpen(false)));
    document.addEventListener('click', e => {
      if (navLinks.classList.contains('open') && !nav.contains(e.target)) setMenuOpen(false);
    });
    window.addEventListener('keydown', e => {
      if (e.key === 'Escape' && navLinks.classList.contains('open')) setMenuOpen(false);
    });
  }

  const updateScrollUI = () => {
    const sy = window.scrollY;
    if (nav) nav.classList.toggle('scrolled', sy > 32);
    if (navProgress) {
      const maxScroll = Math.max(1, document.documentElement.scrollHeight - window.innerHeight);
      navProgress.style.transform = `scaleX(${Math.min(1, Math.max(0, sy / maxScroll))})`;
    }
    if (spySections.length) {
      let activeId = null;
      const probe = sy + 140;
      for (const s of spySections) {
        if (s.el.offsetTop <= probe) activeId = s.link.dataset.spy;
      }
      if (sy < 260) activeId = null;
      for (const s of spySections) {
        s.link.classList.toggle('active', s.link.dataset.spy === activeId);
      }
    }
  };
  window.addEventListener('scroll', updateScrollUI, { passive: true });
  window.addEventListener('resize', updateScrollUI, { passive: true });
  updateScrollUI();

  // ---- Hero 60fps Atmospheric Canvas (Rain + Furnace Embers + Subtle Parallax) ----
  const fxCanvas = $('#hero-fx');
  const heroBg = $('.hero-bg');
  if (fxCanvas && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
    const ctx = fxCanvas.getContext('2d');
    let cw = 0, ch = 0;
    const resize = () => {
      cw = fxCanvas.width = fxCanvas.offsetWidth;
      ch = fxCanvas.height = fxCanvas.offsetHeight;
    };
    resize();
    window.addEventListener('resize', resize, { passive: true });

    const embers = Array.from({ length: 42 }, () => ({
      x: Math.random() * 1920,
      y: Math.random() * 1080,
      vx: 0.25 + Math.random() * 0.55,
      vy: -(0.35 + Math.random() * 0.85),
      r: 1.0 + Math.random() * 2.1,
      a: 0.25 + Math.random() * 0.65,
      col: Math.random() < 0.58 ? '251,146,60' : (Math.random() < 0.7 ? '56,189,248' : '232,121,249')
    }));
    const drops = Array.from({ length: 75 }, () => ({
      x: Math.random() * 1920,
      y: Math.random() * 1080,
      len: 18 + Math.random() * 26,
      spd: 9 + Math.random() * 8,
      a: 0.05 + Math.random() * 0.09
    }));

    let heroVisible = true;
    const obs = new IntersectionObserver(entries => {
      heroVisible = entries[0]?.isIntersecting ?? true;
    }, { threshold: 0.05 });
    obs.observe(fxCanvas);

    const tick = () => {
      if (heroVisible) {
        ctx.clearRect(0, 0, cw, ch);
        // Subtle diagonal cyberpunk rain
        ctx.lineWidth = 1;
        for (const d of drops) {
          ctx.strokeStyle = `rgba(186, 214, 245, ${d.a})`;
          ctx.beginPath();
          ctx.moveTo(d.x, d.y);
          ctx.lineTo(d.x - d.len * 0.22, d.y + d.len);
          ctx.stroke();
          d.x -= d.spd * 0.22;
          d.y += d.spd;
          if (d.y > ch + 40) { d.y = -40; d.x = Math.random() * (cw + 220); }
        }
        // Rising embers & optical motes
        for (const e of embers) {
          ctx.fillStyle = `rgba(${e.col}, ${e.a})`;
          ctx.beginPath();
          ctx.arc(e.x, e.y, e.r, 0, Math.PI * 2);
          ctx.fill();
          e.x += e.vx + Math.sin(e.y * 0.012) * 0.22;
          e.y += e.vy;
          if (e.y < -20 || e.x > cw + 20) {
            e.y = ch + 20;
            e.x = Math.random() * cw;
          }
        }
      }
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);

    if (heroBg) {
      window.addEventListener('scroll', () => {
        if (window.scrollY < window.innerHeight * 1.2) {
          heroBg.style.transform = `translate3d(0, ${window.scrollY * 0.14}px, 0) scale(1.04)`;
        }
      }, { passive: true });
    }
  }

  // ---- Tri-Faction Interactive Switcher ----
  const units = window.NEON_ORDER_UNITS || [];
  const unitById = new Map(units.map(u => [u.id, u]));

  function renderFaction(key) {
    const f = FACTIONS[key] || FACTIONS.aegis;
    document.documentElement.setAttribute('data-active-faction', key);
    $$('.faction-tab').forEach(btn => btn.classList.toggle('active', btn.dataset.f === key));

    const img = $('#faction-art');
    if (img) img.src = f.art;
    $('#faction-kicker').textContent = f.kicker;
    $('#faction-name').textContent = f.name;
    $('#faction-motto').textContent = f.motto;
    $('#faction-summary').textContent = f.summary;

    $('#faction-lore').innerHTML = f.lore.map(p => `<p>${p}</p>`).join('');
    $('#faction-traits').innerHTML = f.traits.map(t => `
      <div class="trait-card">
        <strong>${t.name}</strong>
        <span>${t.desc}</span>
      </div>
    `).join('');
    $('#faction-caps').innerHTML = f.caps.map(c => `
      <div class="cap-row">
        <div class="cap-meta"><span>${c.label}</span><span>${c.val} / 100</span></div>
        <div class="cap-track"><div class="cap-fill" style="width:${c.val}%"></div></div>
      </div>
    `).join('');
    $('#faction-sigs').innerHTML = f.sigUnits.map(s => {
      const u = unitById.get(s.id);
      if (!u) return '';
      return `
        <button class="sig-unit-card" type="button" data-inspect-unit="${u.id}">
          <img class="sig-sprite" src="${u.sprite}" alt="${u.name}" loading="lazy">
          <div class="sig-info">
            <strong>${u.name}</strong>
            <small>${u.code} · ${u.cost} REQ · ${u.tab}</small>
            <em>${s.note}</em>
          </div>
        </button>
      `;
    }).join('');

    $$('[data-inspect-unit]', $('#faction-sigs')).forEach(btn => {
      btn.addEventListener('click', () => {
        const id = Number(btn.dataset.inspectUnit);
        selectArmoryUnit(id, true);
      });
    });
  }

  $$('.faction-tab').forEach(btn => {
    btn.addEventListener('click', () => renderFaction(btn.dataset.f));
  });
  if ($('#faction-name')) renderFaction('aegis');

  // ---- Interactive 137-Unit Armory Explorer ----
  let armoryFac = 'all';
  let armoryTab = 'ALL';
  let armoryQuery = '';
  let selectedUnitId = units[7]?.id ?? units[0]?.id ?? 0;

  function renderInspector(u) {
    if (!u || !$('#insp-name')) return;
    selectedUnitId = u.id;
    const facNames = { aegis: 'AEGIS // PAX-0', ferrum: 'FERRUM-9 // FOUNDRY', chimera: 'CHIMERA // VELVET NULL' };
    const facCols = { aegis: 'var(--aegis)', ferrum: 'var(--ferrum)', chimera: 'var(--chimera)' };
    const col = facCols[u.fac] || 'var(--aegis)';

    $('#insp-sprite').src = u.sprite;
    $('#insp-sprite').alt = u.name;
    $('#insp-fac').textContent = facNames[u.fac] || u.fac;
    $('#insp-fac').style.color = col;
    $('#insp-cost').textContent = `${u.cost} REQ`;
    $('#insp-tab').textContent = `${u.tab} // ${u.dom}`;
    $('#insp-deploy').textContent = u.deploy;
    $('#insp-name').textContent = u.name;
    $('#insp-role').textContent = `${u.code} · ${u.role} · AFFINITY [${u.aff}]`;
    $('#insp-role').style.color = col;
    $('#insp-cp').textContent = u.counterplay;

    const availStr = u.avail.map((v, i) => `V${i}:${v}`).join('  ');
    const armorStr = u.fa > 0 ? `F${u.fa} / S${u.sa} / R${u.ra}${u.era > 0 ? ` + ERA ${u.era}` : ''}` : 'UNARMORED (0)';
    const wpnStr = u.dmg > 0 ? `${u.wpn} · PEN ${u.pen}` : 'UNARMED / SUPPORT';
    const fireStr = u.dmg > 0 ? `DMG ${u.dmg} · SUP ${u.sup} · ACC ${u.acc}%` : 'NON-COMBAT / SENSOR';

    $('#insp-stats').innerHTML = `
      <div class="stat-box"><small>HEALTH & SQUAD</small><strong>${u.hp} HP × ${u.sq}</strong></div>
      <div class="stat-box"><small>ARMOR PROFILE</small><strong>${armorStr}</strong></div>
      <div class="stat-box"><small>PRIMARY WEAPON</small><strong>${wpnStr}</strong></div>
      <div class="stat-box"><small>FIREPOWER</small><strong>${fireStr}</strong></div>
      <div class="stat-box"><small>RANGE & OPTICS</small><strong>${u.rng}PX // OPT ${u.opt}</strong></div>
      <div class="stat-box"><small>SPEED & STEALTH</small><strong>SPD ${u.spd} // STL ${(u.stl / 10).toFixed(1)}</strong></div>
      <div class="stat-box" style="grid-column: span 2"><small>VETERANCY AVAILABILITY CURVE</small><strong>${availStr}</strong></div>
    `;

    const extra = [];
    if (u.cmd) extra.push('COMMAND UNIT (CV)');
    if (u.supply) extra.push('SUPPLY LOGISTICS');
    if (u.tcap > 0) extra.push(`TRANSPORT CAP ${u.tcap}`);
    if (u.special && u.special !== 'None') extra.push(`SPECIAL: ${u.special.toUpperCase()}`);
    const allTraits = [...extra, ...u.traits];
    $('#insp-traits').innerHTML = allTraits.length
      ? allTraits.map(t => `<span class="trait-pill">${t}</span>`).join('')
      : `<span class="trait-pill">STANDARD LINE UNIT</span>`;
  }

  function renderArmoryGrid() {
    const grid = $('#unit-grid');
    if (!grid) return;
    const q = armoryQuery.trim().toLowerCase();
    const filtered = units.filter(u => {
      if (armoryFac !== 'all' && u.fac !== armoryFac) return false;
      if (armoryTab !== 'ALL' && u.tab !== armoryTab) return false;
      if (q) {
        const hay = `${u.name} ${u.code} ${u.role} ${u.counterplay} ${u.aff} ${u.wpn} ${u.traits.join(' ')} ${u.special}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });

    $('#armory-count').textContent = `SHOWING ${filtered.length} OF ${units.length} BESPOKE UNITS`;
    if (!filtered.length) {
      grid.innerHTML = `<div style="grid-column:1/-1;padding:32px;text-align:center;color:var(--txt-muted);font-family:var(--font-mono);font-size:0.8rem;">NO UNITS MATCH CURRENT FILTER.</div>`;
      return;
    }

    grid.innerHTML = filtered.map(u => `
      <button type="button" class="u-card ${u.id === selectedUnitId ? 'selected' : ''}" data-fac="${u.fac}" data-uid="${u.id}">
        <div class="u-card-top">
          <span class="u-code">${u.code}</span>
          <span>${u.cost}R</span>
        </div>
        <div class="u-card-img-wrap">
          <img src="${u.sprite}" alt="${u.name}" loading="lazy">
        </div>
        <div class="u-card-name" title="${u.name}">${u.name}</div>
        <div class="u-card-role">${u.role}</div>
        <div class="u-card-badges">
          <span class="micro-badge">${u.tab}</span>
          <span class="micro-badge">${u.aff}</span>
          ${u.cmd ? '<span class="micro-badge" style="color:var(--gold)">CV</span>' : ''}
          ${u.era > 0 ? '<span class="micro-badge">ERA</span>' : ''}
        </div>
      </button>
    `).join('');

    $$('.u-card', grid).forEach(card => {
      card.addEventListener('click', () => {
        const uid = Number(card.dataset.uid);
        const u = unitById.get(uid);
        if (u) {
          $$('.u-card.selected', grid).forEach(el => el.classList.remove('selected'));
          card.classList.add('selected');
          renderInspector(u);
        }
      });
    });
  }

  function selectArmoryUnit(uid, scrollToArmory = false) {
    const u = unitById.get(uid);
    if (!u) return;
    armoryFac = u.fac;
    armoryTab = 'ALL';
    armoryQuery = '';
    const sInput = $('#armory-search');
    if (sInput) sInput.value = '';
    $$('[data-armory-fac]').forEach(b => b.classList.toggle('active', b.dataset.armoryFac === armoryFac));
    $$('[data-armory-tab]').forEach(b => b.classList.toggle('active', b.dataset.armoryTab === 'ALL'));
    selectedUnitId = uid;
    renderArmoryGrid();
    renderInspector(u);
    if (scrollToArmory) {
      $('#arsenal')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }
  }

  $$('[data-armory-fac]').forEach(btn => {
    btn.addEventListener('click', () => {
      armoryFac = btn.dataset.armoryFac;
      $$('[data-armory-fac]').forEach(b => b.classList.toggle('active', b === btn));
      renderArmoryGrid();
    });
  });
  $$('[data-armory-tab]').forEach(btn => {
    btn.addEventListener('click', () => {
      armoryTab = btn.dataset.armoryTab;
      $$('[data-armory-tab]').forEach(b => b.classList.toggle('active', b === btn));
      renderArmoryGrid();
    });
  });
  $('#armory-search')?.addEventListener('input', e => {
    armoryQuery = e.target.value;
    renderArmoryGrid();
  });

  if (units.length && $('#unit-grid')) {
    renderArmoryGrid();
    renderInspector(unitById.get(selectedUnitId) || units[0]);
  }

  // ---- Interactive Theater Switcher ----
  function renderTheater(idx) {
    const t = THEATERS[idx] || THEATERS[0];
    $$('.theater-tab').forEach((b, i) => b.classList.toggle('active', i === idx));
    const img = $('#theater-img');
    if (img) {
      img.src = t.shot;
      img.alt = t.name;
      img.dataset.lbSrc = t.shot;
      img.dataset.lbTitle = t.name;
      img.dataset.lbMeta = t.tag;
    }
    $('#theater-tag').textContent = t.tag;
    $('#theater-name').textContent = t.name;
    $('#theater-vps').innerHTML = t.vps.map(v => `<span class="vp-chip">${v}</span>`).join('');
    $('#theater-desc').textContent = t.desc;
    $('#theater-tips').innerHTML = t.tips.map(tip => `<li>${tip}</li>`).join('');
  }
  $$('.theater-tab').forEach((btn, i) => btn.addEventListener('click', () => renderTheater(i)));
  if ($('#theater-name')) renderTheater(0);

  // ---- Intercepted Lore Transmissions ----
  function renderTransmission(key) {
    const tr = TRANSMISSIONS[key] || TRANSMISSIONS.aegis;
    $$('.trans-tab').forEach(b => b.classList.toggle('active', b.dataset.tr === key));
    $('#trans-channel').textContent = tr.channel;
    $('#trans-date').textContent = tr.date;
    $('#trans-title').textContent = tr.title;
    $('#trans-text').innerHTML = tr.body.map(p => `<p>${p}</p>`).join('');
    $('#trans-quote').textContent = tr.quote;
  }
  $$('.trans-tab').forEach(btn => btn.addEventListener('click', () => renderTransmission(btn.dataset.tr)));
  if ($('#trans-title')) renderTransmission('aegis');

  // ---- 54-Regiment Championship Ledger ----
  const regiments = window.NEON_ORDER_REGIMENTS || [];
  let regFac = 'all';
  let regQuery = '';

  function renderRegiments() {
    const tbody = $('#regiment-tbody');
    if (!tbody) return;
    const q = regQuery.trim().toLowerCase();
    const list = regiments.filter(r => {
      if (regFac !== 'all' && r.fac !== regFac) return false;
      if (q && !`${r.name} ${r.facLabel} ${r.gen} ${r.deploy} ${r.strat}`.toLowerCase().includes(q)) return false;
      return true;
    });
    tbody.innerHTML = list.map(r => `
      <tr>
        <td style="color:#fff;font-weight:700">#${r.rank}</td>
        <td><span class="fac-pill ${r.fac}">${r.facLabel}</span></td>
        <td style="color:#fff;font-weight:600">${r.name}</td>
        <td>${r.gen}</td>
        <td>${r.deploy}</td>
        <td>${r.strat}</td>
        <td class="${r.wr >= 56 ? 'wr-hi' : ''}">${r.wr}%</td>
        <td>${r.w}-${r.l}-${r.d}</td>
        <td style="color:${r.vp >= 0 ? 'var(--emerald)' : 'var(--txt-muted)'}">${r.vp >= 0 ? '+' + r.vp : r.vp}</td>
        <td>${r.m0}/${r.m1}/${r.m2}%</td>
      </tr>
    `).join('');
  }
  $$('[data-reg-fac]').forEach(btn => {
    btn.addEventListener('click', () => {
      regFac = btn.dataset.regFac;
      $$('[data-reg-fac]').forEach(b => b.classList.toggle('active', b === btn));
      renderRegiments();
    });
  });
  $('#reg-search')?.addEventListener('input', e => {
    regQuery = e.target.value;
    renderRegiments();
  });
  renderRegiments();

  // ---- Surveillance Media Gallery & Fullscreen Lightbox ----
  const galGrid = $('#gallery-grid');
  const lightbox = $('#lightbox');
  const lbImg = $('#lb-img');
  const lbTitle = $('#lb-title');
  const lbMeta = $('#lb-meta');
  let lbIndex = 0;

  function openLightbox(index) {
    lbIndex = (index + GALLERY.length) % GALLERY.length;
    const item = GALLERY[lbIndex];
    lbImg.src = item.src;
    lbImg.alt = item.title;
    lbTitle.textContent = item.title;
    lbMeta.textContent = item.meta;
    lightbox.classList.add('open');
    document.body.style.overflow = 'hidden';
  }
  function closeLightbox() {
    lightbox.classList.remove('open');
    document.body.style.overflow = '';
  }

  if (galGrid) {
    galGrid.innerHTML = GALLERY.map((g, i) => `
      <figure class="gal-item ${g.hero ? 'gal-hero' : ''}" data-gal-idx="${i}">
        <div class="gal-thumb">
          <img src="${g.src}" alt="${g.title}" loading="lazy">
          <span class="gal-zoom-badge">1080P ⤢</span>
        </div>
        <figcaption class="gal-cap">
          <strong>${g.title}</strong>
          <span>${g.meta}</span>
        </figcaption>
      </figure>
    `).join('');
    $$('.gal-item', galGrid).forEach(el => {
      el.addEventListener('click', () => openLightbox(Number(el.dataset.galIdx)));
    });
  }
  $('#theater-shot-trigger')?.addEventListener('click', () => {
    const curSrc = $('#theater-img')?.getAttribute('src');
    const idx = GALLERY.findIndex(g => g.src === curSrc);
    openLightbox(idx >= 0 ? idx : 0);
  });
  $('#lb-prev')?.addEventListener('click', () => openLightbox(lbIndex - 1));
  $('#lb-next')?.addEventListener('click', () => openLightbox(lbIndex + 1));
  $('#lb-close')?.addEventListener('click', closeLightbox);
  lightbox?.addEventListener('click', e => { if (e.target === lightbox) closeLightbox(); });
  window.addEventListener('keydown', e => {
    if (!lightbox?.classList.contains('open')) return;
    if (e.key === 'Escape') closeLightbox();
    if (e.key === 'ArrowLeft') openLightbox(lbIndex - 1);
    if (e.key === 'ArrowRight') openLightbox(lbIndex + 1);
  });

  // ---- Copy-to-Clipboard Build Terminal ----
  $('#copy-cmd')?.addEventListener('click', async () => {
    const txt = `git clone https://github.com/orderandchaos-mkII/neon-order.git\ncd neon-order\ncargo run --release`;
    try {
      await navigator.clipboard.writeText(txt);
      const btn = $('#copy-cmd');
      btn.textContent = 'COPIED ✓';
      setTimeout(() => { btn.textContent = 'COPY COMMANDS'; }, 2000);
    } catch {
      /* fallback ignored */
    }
  });

  // ---- Scroll Reveal Choreography ----
  const revObs = new IntersectionObserver(entries => {
    for (const ent of entries) {
      if (ent.isIntersecting) {
        ent.target.classList.add('in');
        revObs.unobserve(ent.target);
      }
    }
  }, { threshold: 0.08, rootMargin: '0px 0px -40px 0px' });
  $$('.reveal').forEach(el => revObs.observe(el));
})();
