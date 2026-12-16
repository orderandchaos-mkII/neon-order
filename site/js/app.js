/* ============================================================================
   NEON ORDER // Interactive Command Portal Application
   Powers: Hero Atmosphere Canvas · Tri-Faction Dossier Terminal · 137-Unit
   Armory Explorer · Theater Switcher · Intercepted Lore Transmissions ·
   54-Regiment Championship Ledger · Full-HD Surveillance Lightbox
   ============================================================================ */

(() => {
  'use strict';

  // ---- 1. Faction Dossiers (Background, Strengths, Capabilities, Flagship Units) ----
  const FACTIONS = {
    aegis: {
      key: 'aegis',
      code: 'AEGIS',
      kicker: 'FACTION 01 // SECURITY & DEFENSE // 46 UNITS',
      name: 'AEGIS',
      epithet: 'Peacekeeping Division',
      motto: '“Pacification is not a negotiation. Clear the sector and hold the line.”',
      art: 'assets/art/faction_aegis.webp',
      summary:
        'Built from Europe’s privatized missile-defense and internal-security network. AEGIS fights at standoff range—spotting enemies early with long-range optics and radar drones, denying the skies with Patriot SAMs, and holding ground with stabilized armor.',
      lore: [
        'When regional European governments privatized continental air defense and rapid-response policing in 2076, AEGIS was awarded the Fulda Corridor contract. Three years later, when political blocs tried to revoke its charter during the grid collapse, AEGIS declared martial law and locked down every bridgehead under standing defense orders.',
        'In combat, AEGIS rewards discipline and vision. Scout ahead with Argus ground radar and Oracle drones, deny enemy gunships with Patriot-L air defenses and Falcon interceptors, and dismantle heavy armor from standoff range using Javelin rail-destroyers and Paladin main battle tanks.'
      ],
      traits: [
        { name: 'STABILIZED ARMOR & ERA', desc: 'Ceramic-composite hulls with reactive ERA armor and stabilized fire-on-the-move guns across Paladin MBTs and Vanguard Striders.' },
        { name: 'FAST FORWARD COMMAND UNITS', desc: 'Wheeled Justicar Recon-CVs deploy in the 36% Recon Belt to grab central sectors before heavier forces reach the front.' },
        { name: 'LAYERED AIR DEFENSE', desc: 'Patriot-L long-range Radar SAMs backed by Falcon interceptors shut down enemy gunships and recon drones.' },
        { name: 'PRECISION ARTILLERY', desc: 'GMLRS and Verdict SPH batteries punish enemy artillery pings and clear fortified buildings when paired with forward spotters.' }
      ],
      caps: [
        { label: 'OPTICS & RECON', val: 94 },
        { label: 'AIR DEFENSE', val: 95 },
        { label: 'LONG-RANGE FIREPOWER', val: 92 },
        { label: 'HEAVY ARMOR', val: 84 },
        { label: 'URBAN / WOODS CQB', val: 82 },
        { label: 'OPENING SPEED', val: 88 }
      ],
      sigUnits: [
        { id: 7, note: 'River-wading ERA assault mech' },
        { id: 19, note: 'Stabilized flagship heavy MBT' },
        { id: 92, note: 'Fast forward-deploy command unit' },
        { id: 104, note: 'Long-range Radar SAM' }
      ]
    },
    ferrum: {
      key: 'ferrum',
      code: 'FERRUM-9',
      kicker: 'FACTION 02 // HEAVY INDUSTRY // 46 UNITS',
      name: 'FERRUM-9',
      epithet: 'Automated Foundry Corps',
      motto: '“Break their walls with artillery. Strip the wrecks for steel.”',
      art: 'assets/art/faction_ferrum.webp',
      summary:
        'An eastern heavy-industry and rail-defense syndicate whose automated foundries never stopped building tanks. FERRUM-9 brings thicker hulls across the board (+8% HP), devastating rocket artillery, flame breachers, and salvage cranes that turn wrecks into requisition.',
      lore: [
        'Originally built to run automated steel mills, ore trains, and perimeter defenses along the Eastern Corridor, FERRUM-9 outlasted the conglomerate that owned it. When AEGIS sealed the western railheads in 2083, the Foundry’s logistics network pushed armor west to seize factories, depots, and raw scrap.',
        'FERRUM-9 wins direct fights through sheer durability and firepower. Every unit carries extra hull strength; Terminator BMPTs, Kiln flame tanks, and Smelter rocket launchers burn entrenched squads out of buildings; and Reclaimer cranes salvage destroyed vehicles right behind the frontline for +35 REQ.'
      ],
      traits: [
        { name: 'HEAVIER HULLS (+8% HP)', desc: 'Every FERRUM-9 chassis carries reinforced armor mass, letting Moloch-80U tanks and Terminator BMPTs win head-on duels.' },
        { name: 'GARRISON BREACH & DRILL APCS', desc: 'Smelter rocket launchers, Kiln flame tanks, and underground Mole drill-APCs flush defenders out of concrete towers and woods.' },
        { name: 'SEAD-IMMUNE AIR DEFENSE', desc: 'Dual-purpose Shredder SPAAGs, Arrow-10 Optical SAMs, and electronic jammers defend columns without painting radar targets.' },
        { name: 'BATTLEFIELD SALVAGE', desc: 'Reclaimer cranes and Smelter supply depots strip destroyed enemy wrecks for +35 REQ while Overseers steady nearby squads.' }
      ],
      caps: [
        { label: 'HEAVY ARMOR & HP', val: 97 },
        { label: 'ARTILLERY & BREACHING', val: 96 },
        { label: 'GUNSHIP FIREPOWER', val: 90 },
        { label: 'URBAN ASSAULT', val: 92 },
        { label: 'AIR DEFENSE', val: 86 },
        { label: 'OPENING SPEED', val: 76 }
      ],
      sigUnits: [
        { id: 50, note: 'Heavy ERA main battle tank' },
        { id: 116, note: 'Twin-30mm urban tank escort' },
        { id: 57, note: 'Thermobaric rocket launcher' },
        { id: 119, note: 'Heavy anti-tank gunship' }
      ]
    },
    chimera: {
      key: 'chimera',
      code: 'CHIMERA',
      kicker: 'FACTION 03 // BLACK OPS & RECON // 45 UNITS',
      name: 'CHIMERA',
      epithet: 'Covert Assault Division',
      motto: '“Cross where there are no bridges. Strike before they know you’re there.”',
      art: 'assets/art/faction_chimera.webp',
      summary:
        'A covert reconnaissance and experimental weapons division that operated out of Black Forest bunkers before cutting ties with its parent network. CHIMERA relies on speed, stealth ambushes, amphibious hover-armor, and morale-breaking gas weapons.',
      lore: [
        'CHIMERA was never designed for trench warfare. Built as a black-budget testing wing for stealth vehicles, hover propulsion, and rapid-strike recon squads, it broke radio silence in 2086 and began raiding both AEGIS checkpoints and FERRUM-9 supply convoys.',
        'On the battlefield, CHIMERA punishes slow, predictable frontlines. Wraith command bikes grab sectors seconds after launch; amphibious Hydra hover-tanks and Shade IFVs cross rivers away from bridge choke points; and cloaked Mantis squads and Venom gas artillery shatter enemy cohesion before reinforcements arrive.'
      ],
      traits: [
        { name: 'FAST OPENING CAPTURE', desc: 'High-speed Wraith command bikes and forward Sovereign spider CVs seize neutral sectors early and pressure exposed flanks.' },
        { name: 'AMPHIBIOUS HOVER-ARMOR', desc: 'Hydra hover-tanks and Shade hover-IFVs cross deep rivers and canyons cleanly without funneling over defended bridges.' },
        { name: 'MORALE & GAS WARFARE', desc: 'Viper squads, Flayer walkers, and Venom artillery ignore building cover and drive enemy stress straight into full rout.' },
        { name: 'STEALTH & PHASE BLINK', desc: 'Cloaked Mantis squads teleport behind heavy armor while Nightjar stealth gunships evade optical detection.' }
      ],
      caps: [
        { label: 'OPENING SPEED', val: 98 },
        { label: 'STEALTH & AMBUSH', val: 96 },
        { label: 'AMPHIBIOUS MOBILITY', val: 95 },
        { label: 'MORALE WARFARE', val: 94 },
        { label: 'HEAVY ARMOR', val: 81 },
        { label: 'LONG ATTRITION', val: 78 }
      ],
      sigUnits: [
        { id: 131, note: 'Heavy ERA assault walker' },
        { id: 132, note: 'Amphibious rail-hover tank' },
        { id: 68, note: 'Stealth Phase-Blink infiltrator' },
        { id: 89, note: 'Stealth anti-tank gunship' }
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
      desc: 'A sweeping diagonal river divides the ruined center of Fulda Sprawl. Highways cross concrete bridges straight into multi-story 3F town buildings overlooking Bravo Main Square, flanked by farmland north and Blackwood timber south.',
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

  // ---- 3. Intercepted Field Dispatches ----
  const TRANSMISSIONS = {
    aegis: {
      channel: 'AEGIS // SECTOR COMMAND DISPATCH 04-A',
      date: '2089.11.04 // WEST BANK',
      title: '“West-Bank Perimeter Notice”',
      body: [
        'Vanguard Detachment 04 has secured the western approaches to Riverbend. All civilian bridges remain closed under standing security directive 7-B.',
        'Recon teams are sweeping the northern hedgerows for forward Foundry artillery spotters. Hold fire on approaching armor until units enter optimal anti-tank range along the embankment.'
      ],
      quote: 'STANDING ORDER // HOLD THE RIVER CROSSINGS. DO NOT YIELD SECTOR BRAVO.'
    },
    ferrum: {
      channel: 'FERRUM-9 // EASTERN RAIL LOGISTICS',
      date: '2089.11.04 // RAILHEAD 09',
      title: '“Salvage Quota & Bridge Assault”',
      body: [
        'Smelter Complex 14 is down 19% on tungsten feedstock after heavy attrition along the north highway. All downed vehicles and reinforced blocks inside Riverbend are cleared for salvage.',
        'Moloch armor and BMPT escorts will advance across the central viaduct following rocket suppression on the three-story town buildings. Reclaimer cranes follow two hundred meters behind the lead platoon.'
      ],
      quote: 'FOUNDRY DISPATCH // BREAK THE BLOCK. RECOVER EVERY TON OF STEEL.'
    },
    chimera: {
      channel: 'CHIMERA // RECON WING FREQ 118.4',
      date: '2089.11.05 // BLACK FOREST',
      title: '“Dark Stream Crossing”',
      body: [
        'AEGIS has two radar batteries covering the main highway and three squads dug into the crossroads town. Neither side is watching the southern lakes.',
        'Hydra hover-tanks and Shade IFVs will cross Dark Stream under smoke at 04:00 while Mantis teams hit the radar ridge from the treeline. Once their optics go dark, push Darkwood Hub before reinforcements arrive.'
      ],
      quote: 'FIELD BRIEF // AVOID THE BRIDGES. HIT THEIR BACKLINE FIRST.'
    }
  };

  // ---- 4. Surveillance Media Gallery Items ----
  const GALLERY = [
    { src: 'assets/screenshots/battle_fulda_sprawl.webp', title: 'Fulda Sprawl — Riverbend Urban Citadel', meta: 'THEATER 01 RECON // AEGIS JUSTICAR VS FERRUM-9 CAIMAN SKY-IRON PURGE', hero: true },
    { src: 'assets/screenshots/battle_black_forest.webp', title: 'Black Forest — Darkwood Stealth & CQB', meta: 'THEATER 02 RECON // CHIMERA GORGON REAPER-FIST VS AEGIS VANGUARD', hero: true },
    { src: 'assets/screenshots/battle_blackout_airfield.webp', title: 'Blackout Airfield — Runway & Canyon Warfare', meta: 'THEATER 03 RECON // FERRUM-9 BLITZ VS CHIMERA HOVER-ARMOR', hero: false },
    { src: 'assets/screenshots/tactical_controls_hud.webp', title: 'Tactical Action Bar & Line-of-Sight Fog of War', meta: 'FIELD COMMAND HUD // 15 UNIT ACTIONS, TARGET RETICLES & CONTEXT HOTKEYS', hero: false },
    { src: 'assets/screenshots/armory_platoons.webp', title: '50-AP Regiment & Named Platoon Armory', meta: 'ARMORY DOSSIER // 10 NAMED PLATOONS, VETERANCY CURVES & UNIT INSPECTOR', hero: false },
    { src: 'assets/screenshots/ai_deploy_phase.webp', title: 'Paced Pre-Battle Deployment & Forward Belts', meta: 'DEPLOY BRIEFING // 22% MAIN · 36% RECON · 43% INFILTRATOR BELTS', hero: true },
    { src: 'assets/screenshots/launch_menu.webp', title: 'Skirmish Command Menu', meta: 'COMMAND DECK // HUMAN VS AI · AI VS AI · 54 REGIMENTS · 4 AI TIERS', hero: true }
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

  const inspStage = $('#insp-stage');
  const inspVideo = $('#insp-video');
  const inspPlayBtn = $('#insp-play-btn');
  const inspCloseBtn = $('#insp-close-btn');

  function unitClipUrl(uid) {
    return `assets/unit_clips/u${String(uid).padStart(3, '0')}.mp4?v=fof3`;
  }

  function stopInspectorVideo() {
    if (!inspStage || !inspVideo) return;
    if (inspStage.classList.contains('is-playing')) {
      inspStage.classList.remove('is-playing');
    }
    try {
      inspVideo.pause();
      inspVideo.removeAttribute('src');
      inspVideo.load();
    } catch (_) {}
  }

  function playInspectorVideo(uid) {
    if (!inspStage || !inspVideo) return;
    const url = unitClipUrl(uid);
    inspStage.classList.add('is-playing');
    inspVideo.muted = false;
    inspVideo.src = url;
    inspVideo.currentTime = 0;
    const p = inspVideo.play();
    if (p && typeof p.catch === 'function') {
      p.catch(() => {});
    }
  }

  if (inspStage) {
    inspStage.addEventListener('click', (e) => {
      if (inspStage.classList.contains('is-playing')) return;
      if (e.target && e.target.closest('#insp-close-btn')) return;
      playInspectorVideo(selectedUnitId);
    });
  }
  if (inspPlayBtn) {
    inspPlayBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      playInspectorVideo(selectedUnitId);
    });
  }
  if (inspCloseBtn) {
    inspCloseBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      stopInspectorVideo();
    });
  }

  function renderInspector(u) {
    if (!u || !$('#insp-name')) return;
    selectedUnitId = u.id;
    stopInspectorVideo();
    const facNames = { aegis: 'AEGIS', ferrum: 'FERRUM-9', chimera: 'CHIMERA' };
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

    $('#armory-count').textContent = `SHOWING ${filtered.length} OF ${units.length} UNITS`;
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

  // ---- Multi-Reel Unit Showreel Switcher (30s / AEGIS 46 / FERRUM 46 / CHIMERA 45 / Play All 137) ----
  const REELS = {
    showreel: {
      src: 'assets/video/neon_order_30s_showreel.mp4?v=fof3',
      dl: 'NEON_ORDER_30s_3D_Unit_Showreel.mp4',
      eyebrow: '3D SPRITES + STUDIO WEAPON AUDIO // 30S REEL',
      title: 'ALL 137 UNITS REBUILT IN 3D',
      btn: 'DOWNLOAD 30S REEL',
    },
    aegis: {
      src: 'assets/video/neon_order_aegis_46_units.mp4?v=fof3',
      dl: 'NEON_ORDER_AEGIS_46_Units.mp4',
      eyebrow: 'COMPLETE FACTION SHOWCASE // 46 UNITS · 3:41 · ASHES OF SECTOR 07',
      title: 'AEGIS // PAX-0 FULL ROSTER',
      btn: 'DOWNLOAD AEGIS REEL',
    },
    ferrum: {
      src: 'assets/video/neon_order_ferrum_46_units.mp4?v=fof3',
      dl: 'NEON_ORDER_FERRUM_46_Units.mp4',
      eyebrow: 'COMPLETE FACTION SHOWCASE // 46 UNITS · 3:41 · RUST & JET WASH',
      title: 'FERRUM-9 // FOUNDRY FULL ROSTER',
      btn: 'DOWNLOAD FERRUM REEL',
    },
    chimera: {
      src: 'assets/video/neon_order_chimera_45_units.mp4?v=fof3',
      dl: 'NEON_ORDER_CHIMERA_45_Units.mp4',
      eyebrow: 'COMPLETE FACTION SHOWCASE // 45 UNITS · 3:36 · DARK TIMBER',
      title: 'CHIMERA // VELVET NULL FULL ROSTER',
      btn: 'DOWNLOAD CHIMERA REEL',
    },
  };
  const reelVideo = $('#unit-showreel-video');
  const reelEyebrow = $('#showreel-eyebrow');
  const reelTitle = $('#showreel-title');
  const reelDlBtn = $('#showreel-dl-btn');
  const reelBtns = $$('#unit-showreel [data-reel]');
  const allOrder = ['aegis', 'ferrum', 'chimera'];
  let playAllMode = false;
  let activeReelKey = 'showreel';

  function selectShowreel(key, autoplay = true) {
    if (!reelVideo) return;
    if (key === 'all') {
      playAllMode = true;
      key = 'aegis';
    } else {
      playAllMode = false;
    }
    const r = REELS[key] || REELS.showreel;
    activeReelKey = key;
    reelBtns.forEach(el => {
      const k = el.dataset.reel;
      const isAct = (playAllMode && k === 'all') || (!playAllMode && k === key) || (el.classList.contains('showreel-act-btn') && k === key);
      el.classList.toggle('active', isAct);
      if (el.getAttribute('role') === 'tab') el.setAttribute('aria-selected', String(isAct));
    });
    if (reelEyebrow) reelEyebrow.textContent = playAllMode ? `PLAYING ALL 137 UNITS (${allOrder.indexOf(key) + 1}/3) // ${r.eyebrow}` : r.eyebrow;
    if (reelTitle) reelTitle.textContent = r.title;
    if (reelDlBtn) {
      reelDlBtn.href = r.src;
      reelDlBtn.download = r.dl;
      reelDlBtn.textContent = r.btn;
    }
    reelVideo.src = r.src;
    reelVideo.currentTime = 0;
    if (autoplay) {
      const p = reelVideo.play();
      if (p && typeof p.catch === 'function') p.catch(() => {});
    }
  }
  reelBtns.forEach(el => {
    el.addEventListener('click', () => selectShowreel(el.dataset.reel, true));
  });
  reelVideo?.addEventListener('ended', () => {
    if (!playAllMode) return;
    const nextIdx = allOrder.indexOf(activeReelKey) + 1;
    if (nextIdx > 0 && nextIdx < allOrder.length) {
      const nextKey = allOrder[nextIdx];
      const r = REELS[nextKey];
      activeReelKey = nextKey;
      reelBtns.forEach(el => {
        if (el.classList.contains('showreel-act-btn')) el.classList.toggle('active', el.dataset.reel === nextKey);
      });
      if (reelEyebrow) reelEyebrow.textContent = `PLAYING ALL 137 UNITS (${nextIdx + 1}/3) // ${r.eyebrow}`;
      if (reelTitle) reelTitle.textContent = r.title;
      if (reelDlBtn) { reelDlBtn.href = r.src; reelDlBtn.download = r.dl; reelDlBtn.textContent = r.btn; }
      reelVideo.src = r.src;
      reelVideo.currentTime = 0;
      const p = reelVideo.play();
      if (p && typeof p.catch === 'function') p.catch(() => {});
    }
  });

  // ---- Dual Trailer Cut Switcher (45s Battle Promo / 1:17 Full Showcase Trailer) ----
  const TRAILERS = {
    battle45: {
      src: 'assets/video/neon_order_45s_battle_promo.mp4?v=fof3',
      poster: 'assets/video/battle_promo_45s_poster.jpg?v=fof3',
      dl: 'NEON_ORDER_45s_Battle_Promo_1080p60.mp4',
      spec: 'CLOSE-UP SKIRMISH CUT · 0:45 · IRON BREACH OST',
      aria: 'NEON ORDER 45-Second Battle Promo',
    },
    full77: {
      src: 'assets/video/neon_order_trailer.mp4?v=fof3',
      poster: 'assets/video/trailer_poster.jpg?v=fof3',
      dl: 'NEON_ORDER_Showcase_Trailer_1080p60.mp4',
      spec: 'OFFICIAL SHOWCASE TRAILER · 1:17 · 3 FACTIONS · 3 MAPS',
      aria: 'NEON ORDER Official 1080p60 Showcase Trailer',
    },
  };
  const trailerVideo = $('#showcase-video');
  const trailerSpec = $('#trailer-spec-live');
  const trailerDl = $('#trailer-dl-btn');
  const trailerBtns = $$('[data-trailer]');

  function selectTrailer(key, autoplay = true) {
    if (!trailerVideo) return;
    const t = TRAILERS[key] || TRAILERS.battle45;
    trailerBtns.forEach(b => {
      const act = b.dataset.trailer === key;
      b.classList.toggle('active', act);
      b.setAttribute('aria-selected', String(act));
    });
    if (trailerSpec) {
      trailerSpec.innerHTML = `<span class="pulse-dot" aria-hidden="true"></span>${t.spec}`;
    }
    if (trailerDl) {
      trailerDl.href = t.src;
      trailerDl.download = t.dl;
    }
    trailerVideo.poster = t.poster;
    trailerVideo.setAttribute('aria-label', t.aria);
    trailerVideo.src = t.src;
    trailerVideo.currentTime = 0;
    if (autoplay) {
      const p = trailerVideo.play();
      if (p && typeof p.catch === 'function') p.catch(() => {});
    }
  }
  trailerBtns.forEach(b => {
    b.addEventListener('click', () => selectTrailer(b.dataset.trailer, true));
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
