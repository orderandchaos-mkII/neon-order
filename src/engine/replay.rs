// ============================================================================
// NEON ORDER (Rust) — Event-Sourced CommandLog, Binary `.nor` Replay I/O,
// Pre-Allocated GGPO Rollback RingBuffer & Memento Keyframe Scrubber
// ============================================================================

use std::collections::BTreeMap;
use std::time::Instant;

use crate::engine::deck::ArmyDeck;
use crate::engine::sim::Simulation;
use crate::engine::state::SimState;
use crate::engine::types::*;

pub const ROLLBACK_WINDOW: usize = 64;
pub const KEYFRAME_INTERVAL: i32 = 60;

#[derive(Clone)]
pub struct ReplayMarker {
    pub tick: i32,
    pub label: &'static str,
    pub color: u32,
}

#[derive(Default)]
pub struct CommandLog {
    pub by_tick: BTreeMap<i32, Vec<Command>>,
    pub total_commands: usize,
}

impl CommandLog {
    pub fn clear(&mut self) {
        self.by_tick.clear();
        self.total_commands = 0;
    }

    pub fn add(&mut self, tick: i32, cmd: Command) {
        self.by_tick.entry(tick).or_default().push(cmd);
        self.total_commands += 1;
    }

    #[inline]
    pub fn get(&self, tick: i32) -> &[Command] {
        self.by_tick.get(&tick).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// Pack into compact deterministic binary `.nor` replay bytes (NOR4 includes ArmyDecks + AI difficulty!).
    pub fn encode_binary_with_decks(
        &self,
        seed: u32,
        scenario_mode: i32,
        map_id: i32,
        end_tick: i32,
        ai_difficulty: u8,
        blue_deck: &ArmyDeck,
        red_deck: &ArmyDeck,
    ) -> Vec<u8> {
        let b_code = blue_deck.encode_code();
        let r_code = red_deck.encode_code();
        let mut out = Vec::with_capacity(96 + b_code.len() + r_code.len() + self.total_commands * 24);
        out.extend_from_slice(b"NOR4");
        out.extend_from_slice(&seed.to_le_bytes());
        out.extend_from_slice(&scenario_mode.to_le_bytes());
        out.extend_from_slice(&map_id.to_le_bytes());
        out.extend_from_slice(&end_tick.to_le_bytes());
        out.push(ai_difficulty.min((NUM_AI_DIFFS - 1) as u8));
        out.extend_from_slice(&(b_code.len() as u16).to_le_bytes());
        out.extend_from_slice(b_code.as_bytes());
        out.extend_from_slice(&(r_code.len() as u16).to_le_bytes());
        out.extend_from_slice(r_code.as_bytes());
        out.extend_from_slice(&(self.total_commands as u32).to_le_bytes());
        self.write_commands(&mut out);
        out
    }

    /// Pack into compact deterministic binary `.nor` replay bytes (legacy NOR3 helper).
    pub fn encode_binary(&self, seed: u32, scenario_mode: i32, map_id: i32, end_tick: i32) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.total_commands * 24);
        out.extend_from_slice(b"NOR3");
        out.extend_from_slice(&seed.to_le_bytes());
        out.extend_from_slice(&scenario_mode.to_le_bytes());
        out.extend_from_slice(&map_id.to_le_bytes());
        out.extend_from_slice(&end_tick.to_le_bytes());
        out.extend_from_slice(&(self.total_commands as u32).to_le_bytes());
        self.write_commands(&mut out);
        out
    }

    fn write_commands(&self, out: &mut Vec<u8>) {
        for (&tick, cmds) in &self.by_tick {
            for c in cmds {
                out.extend_from_slice(&tick.to_le_bytes());
                out.push(c.op);
                out.push(c.team);
                out.push(c.flags);
                out.push(c.unit_type);
                out.extend_from_slice(&c.x_fp.to_le_bytes());
                out.extend_from_slice(&c.y_fp.to_le_bytes());
                out.extend_from_slice(&c.target_id.to_le_bytes());
                out.extend_from_slice(&c.count.to_le_bytes());
                out.extend_from_slice(&(c.unit_ids.len() as u16).to_le_bytes());
                for &id in &c.unit_ids {
                    out.extend_from_slice(&id.to_le_bytes());
                }
            }
        }
    }

    pub fn decode_binary_with_decks(
        data: &[u8],
    ) -> Result<(u32, i32, i32, i32, u8, ArmyDeck, ArmyDeck, CommandLog), &'static str> {
        if data.len() < 24 || (&data[0..4] != b"NOR3" && &data[0..4] != b"NOR4") {
            return Err("Invalid NOR3/NOR4 replay header");
        }
        let is_v4 = &data[0..4] == b"NOR4";
        let mut pos = 4;
        let read_u32 = |d: &[u8], p: &mut usize| -> Result<u32, &'static str> {
            if *p + 4 > d.len() { return Err("Unexpected EOF"); }
            let v = u32::from_le_bytes(d[*p..*p + 4].try_into().unwrap());
            *p += 4;
            Ok(v)
        };
        let read_i32 = |d: &[u8], p: &mut usize| -> Result<i32, &'static str> {
            Ok(read_u32(d, p)? as i32)
        };
        let read_u16 = |d: &[u8], p: &mut usize| -> Result<u16, &'static str> {
            if *p + 2 > d.len() { return Err("Unexpected EOF"); }
            let v = u16::from_le_bytes(d[*p..*p + 2].try_into().unwrap());
            *p += 2;
            Ok(v)
        };

        let seed = read_u32(data, &mut pos)?;
        let scenario_mode = read_i32(data, &mut pos)?;
        let map_id = read_i32(data, &mut pos)?;
        let end_tick = read_i32(data, &mut pos)?;

        let (ai_difficulty, blue_deck, red_deck) = if is_v4 {
            if pos + 1 > data.len() { return Err("Unexpected EOF in ai_difficulty"); }
            let diff = data[pos].min((NUM_AI_DIFFS - 1) as u8);
            pos += 1;
            let blen = read_u16(data, &mut pos)? as usize;
            if pos + blen > data.len() { return Err("Unexpected EOF in blue deck"); }
            let bs = std::str::from_utf8(&data[pos..pos + blen]).map_err(|_| "Invalid UTF-8 in blue deck")?;
            pos += blen;
            let rlen = read_u16(data, &mut pos)? as usize;
            if pos + rlen > data.len() { return Err("Unexpected EOF in red deck"); }
            let rs = std::str::from_utf8(&data[pos..pos + rlen]).map_err(|_| "Invalid UTF-8 in red deck")?;
            pos += rlen;
            let bd = ArmyDeck::decode_code(bs, "BLUE").unwrap_or_else(|_| ArmyDeck::starter_deck(FACTION_AEGIS));
            let rd = ArmyDeck::decode_code(rs, "RED").unwrap_or_else(|_| ArmyDeck::starter_deck(FACTION_FERRUM));
            (diff, bd, rd)
        } else {
            (AI_DIFF_MEDIUM, ArmyDeck::starter_deck(FACTION_AEGIS), ArmyDeck::starter_deck(FACTION_FERRUM))
        };

        let count = read_u32(data, &mut pos)? as usize;

        let mut log = CommandLog::default();
        for _ in 0..count {
            let tick = read_i32(data, &mut pos)?;
            if pos + 4 > data.len() { return Err("Unexpected EOF"); }
            let op = data[pos];
            let team = data[pos + 1];
            let flags = data[pos + 2];
            let unit_type = data[pos + 3];
            pos += 4;
            let x_fp = read_i32(data, &mut pos)?;
            let y_fp = read_i32(data, &mut pos)?;
            let target_id = read_u16(data, &mut pos)? as i16;
            let cnt = read_u16(data, &mut pos)?;
            let n_ids = read_u16(data, &mut pos)? as usize;
            let mut unit_ids = Vec::with_capacity(n_ids);
            for _ in 0..n_ids {
                unit_ids.push(read_u16(data, &mut pos)?);
            }
            log.add(tick, Command {
                op, team, unit_ids, x_fp, y_fp, flags, target_id, unit_type, count: cnt,
            });
        }
        Ok((seed, scenario_mode, map_id, end_tick, ai_difficulty, blue_deck, red_deck, log))
    }

    pub fn decode_binary(data: &[u8]) -> Result<(u32, i32, i32, i32, CommandLog), &'static str> {
        let (seed, mode, map_id, end_tick, _diff, _bd, _rd, log) = Self::decode_binary_with_decks(data)?;
        Ok((seed, mode, map_id, end_tick, log))
    }
}

/// Zero-Allocation Pre-Allocated Circular Ring Buffer for GGPO Rollback Netcode.
pub struct RollbackRingBuffer {
    ticks: [i32; ROLLBACK_WINDOW],
    slots: Vec<Box<SimState>>,
}

impl RollbackRingBuffer {
    pub fn new() -> Self {
        let mut slots = Vec::with_capacity(ROLLBACK_WINDOW);
        for _ in 0..ROLLBACK_WINDOW {
            slots.push(SimState::new_boxed());
        }
        Self { ticks: [-1; ROLLBACK_WINDOW], slots }
    }

    pub fn clear(&mut self) {
        self.ticks.fill(-1);
    }

    #[inline]
    pub fn save(&mut self, tick: i32, state: &SimState) {
        let slot = (tick as usize) % ROLLBACK_WINDOW;
        self.ticks[slot] = tick;
        state.copy_into(&mut self.slots[slot]);
    }

    #[inline]
    pub fn has(&self, tick: i32) -> bool {
        tick >= 0 && self.ticks[(tick as usize) % ROLLBACK_WINDOW] == tick
    }

    #[inline]
    pub fn restore(&self, tick: i32, state: &mut SimState) -> bool {
        if !self.has(tick) { return false; }
        let slot = (tick as usize) % ROLLBACK_WINDOW;
        state.restore_from(&self.slots[slot]);
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SessionMode {
    Live,
    Replay,
}

pub struct RollbackResult {
    pub rolled_back: i32,
    pub micros: f64,
}

pub struct SeekResult {
    pub tick: i32,
    pub steps_resimulated: i32,
    pub micros: f64,
}

pub struct VerifyResult {
    pub ok: bool,
    pub tick: i32,
    pub expected_hash: u32,
    pub actual_hash: u32,
    pub micros: f64,
}

pub struct GameSession {
    pub seed: u32,
    pub scenario_mode: i32,
    pub map_id: i32,
    pub ai_difficulty: u8,
    pub blue_deck: ArmyDeck,
    pub red_deck: ArmyDeck,
    pub state: Box<SimState>,
    pub sim: Simulation,
    pub command_log: CommandLog,
    pub rollback_ring: RollbackRingBuffer,
    pub keyframes: BTreeMap<i32, Box<SimState>>,
    pub pending_commands: Vec<Command>,
    pub markers: Vec<ReplayMarker>,

    pub mode: SessionMode,
    pub max_recorded_tick: i32,

    // Live microsecond telemetry
    pub last_tick_us: f64,
    pub last_snap_us: f64,
    pub last_rollback_us: f64,
    pub last_seek_us: f64,
}

impl GameSession {
    pub fn new(seed: u32, scenario_mode: i32) -> Self {
        Self::new_on_map(seed, scenario_mode, 0)
    }

    pub fn new_on_map(seed: u32, scenario_mode: i32, map_id: i32) -> Self {
        let mut s = Self {
            seed,
            scenario_mode,
            map_id,
            ai_difficulty: AI_DIFF_MEDIUM,
            blue_deck: ArmyDeck::starter_deck(FACTION_AEGIS),
            red_deck: ArmyDeck::starter_deck(FACTION_FERRUM),
            state: SimState::new_boxed(),
            sim: Simulation::new(),
            command_log: CommandLog::default(),
            rollback_ring: RollbackRingBuffer::new(),
            keyframes: BTreeMap::new(),
            pending_commands: Vec::with_capacity(16),
            markers: Vec::with_capacity(128),
            mode: SessionMode::Live,
            max_recorded_tick: 0,
            last_tick_us: 0.0,
            last_snap_us: 0.0,
            last_rollback_us: 0.0,
            last_seek_us: 0.0,
        };
        s.init_new_match_on_map(seed, scenario_mode, map_id);
        s
    }

    pub fn init_new_match_on_map(&mut self, seed: u32, scenario_mode: i32, map_id: i32) {
        let b_deck = ArmyDeck::starter_deck(FACTION_AEGIS);
        let r_deck = ArmyDeck::starter_deck(FACTION_FERRUM);
        self.init_custom_match(seed, scenario_mode, map_id, b_deck, r_deck);
    }

    pub fn init_custom_match_with_diff(
        &mut self,
        seed: u32,
        scenario_mode: i32,
        map_id: i32,
        blue_deck: ArmyDeck,
        red_deck: ArmyDeck,
        ai_difficulty: u8,
    ) {
        self.ai_difficulty = ai_difficulty.min((NUM_AI_DIFFS - 1) as u8);
        self.init_custom_match(seed, scenario_mode, map_id, blue_deck, red_deck);
    }

    pub fn init_custom_match(
        &mut self,
        seed: u32,
        scenario_mode: i32,
        map_id: i32,
        blue_deck: ArmyDeck,
        red_deck: ArmyDeck,
    ) {
        self.seed = seed;
        self.scenario_mode = scenario_mode;
        self.map_id = map_id.rem_euclid(NUM_MAPS as i32);
        self.blue_deck = blue_deck;
        self.red_deck = red_deck;
        self.state.reset(seed, self.map_id);
        self.state.ai_difficulty = self.ai_difficulty as i32;
        self.state.apply_deck(0, &self.blue_deck);
        self.state.apply_deck(1, &self.red_deck);
        self.state.spawn_scenario(scenario_mode);
        self.sim.flow_cache.clear();
        self.command_log.clear();
        self.rollback_ring.clear();
        self.keyframes.clear();
        self.pending_commands.clear();
        self.markers.clear();
        self.max_recorded_tick = 0;
        self.mode = SessionMode::Live;

        self.save_keyframe(0);
        self.rollback_ring.save(0, &self.state);
    }

    fn save_keyframe(&mut self, tick: i32) {
        let t0 = Instant::now();
        let mut snap = SimState::new_boxed();
        self.state.copy_into(&mut snap);
        self.keyframes.insert(tick, snap);
        self.last_snap_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
    }

    pub fn enqueue_command(&mut self, cmd: Command) {
        if self.mode == SessionMode::Live {
            self.pending_commands.push(cmd);
        }
    }

    fn record_markers(&mut self, tick: i32) {
        if self.markers.len() >= 100 { return; }
        for i in 0..self.sim.ev_count {
            let ev = &self.sim.events[i];
            match ev.kind {
                VEV_BUILDING_COLLAPSE => self.markers.push(ReplayMarker { tick, label: "COLLAPSE", color: 0xf97316 }),
                VEV_PHASE_BLINK => self.markers.push(ReplayMarker { tick, label: "PHASE", color: 0x22d3ee }),
                VEV_JUMP_TAKEOFF => self.markers.push(ReplayMarker { tick, label: "JUMP", color: 0xfb923c }),
                VEV_EXPLOSION if ev.y1 as u8 == UTYPE_WALKER => self.markers.push(ReplayMarker { tick, label: "STRIDER KO", color: 0xef4444 }),
                _ => {}
            }
        }
    }

    pub fn step_live(&mut self) {
        let tick = self.state.tick;
        for cmd in self.pending_commands.drain(..) {
            self.command_log.add(tick, cmd);
        }

        let t0 = Instant::now();
        let cmds = self.command_log.get(tick);
        self.sim.step_tick(&mut self.state, cmds);
        self.last_tick_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        self.record_markers(tick);

        let nt = self.state.tick;
        if nt > self.max_recorded_tick { self.max_recorded_tick = nt; }

        let s0 = Instant::now();
        self.rollback_ring.save(nt, &self.state);
        self.last_snap_us = s0.elapsed().as_secs_f64() * 1_000_000.0;

        if nt % KEYFRAME_INTERVAL == 0 {
            let mut snap = SimState::new_boxed();
            self.state.copy_into(&mut snap);
            self.keyframes.insert(nt, snap);
        }
    }

    pub fn inject_late_command_and_rollback(&mut self, late_tick: i32, cmd: Command) -> RollbackResult {
        let cur_tick = self.state.tick;
        if late_tick >= cur_tick {
            self.command_log.add(late_tick, cmd);
            return RollbackResult { rolled_back: 0, micros: 0.0 };
        }

        let t0 = Instant::now();
        self.command_log.add(late_tick, cmd);

        let restored = if self.rollback_ring.restore(late_tick, &mut self.state) {
            late_tick
        } else {
            self.restore_nearest_keyframe(late_tick)
        };

        self.keyframes.retain(|&kt, _| kt <= restored);

        let prev_emit = self.sim.emit_visual_events;
        self.sim.emit_visual_events = false;
        while self.state.tick < cur_tick {
            let t = self.state.tick;
            let cmds = self.command_log.get(t);
            self.sim.step_tick(&mut self.state, cmds);
            let nt = self.state.tick;
            self.rollback_ring.save(nt, &self.state);
            if nt % KEYFRAME_INTERVAL == 0 {
                let mut snap = SimState::new_boxed();
                self.state.copy_into(&mut snap);
                self.keyframes.insert(nt, snap);
            }
        }
        self.sim.emit_visual_events = prev_emit;
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        self.last_rollback_us = us;
        RollbackResult { rolled_back: cur_tick - restored, micros: us }
    }

    fn restore_nearest_keyframe(&mut self, target_tick: i32) -> i32 {
        let (&best_tick, snap) = self.keyframes.range(..=target_tick).next_back().expect("Tick 0 keyframe always exists");
        self.state.restore_from(snap);
        best_tick
    }

    pub fn seek_to_tick(&mut self, target_tick: i32) -> SeekResult {
        let clamped = target_tick.clamp(0, self.max_recorded_tick);
        let t0 = Instant::now();
        let cur = self.state.tick;

        if clamped < cur || clamped - cur > KEYFRAME_INTERVAL {
            self.restore_nearest_keyframe(clamped);
        }

        let prev_emit = self.sim.emit_visual_events;
        self.sim.emit_visual_events = false;
        let mut steps = 0;
        while self.state.tick < clamped {
            let t = self.state.tick;
            let cmds = self.command_log.get(t);
            self.sim.step_tick(&mut self.state, cmds);
            steps += 1;
        }
        self.sim.emit_visual_events = prev_emit;
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        self.last_seek_us = us;
        SeekResult { tick: clamped, steps_resimulated: steps, micros: us }
    }

    pub fn step_replay(&mut self) -> bool {
        let t = self.state.tick;
        if t >= self.max_recorded_tick { return false; }
        let t0 = Instant::now();
        let cmds = self.command_log.get(t);
        self.sim.step_tick(&mut self.state, cmds);
        self.last_tick_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        true
    }

    pub fn export_binary_replay(&self) -> Vec<u8> {
        self.command_log.encode_binary_with_decks(
            self.seed,
            self.scenario_mode,
            self.map_id,
            self.max_recorded_tick,
            self.ai_difficulty,
            &self.blue_deck,
            &self.red_deck,
        )
    }

    pub fn load_binary_replay(&mut self, data: &[u8]) -> Result<(i32, usize, u32, f64), &'static str> {
        let t0 = Instant::now();
        let (seed, mode, map_id, end_tick, ai_diff, blue_deck, red_deck, log) = CommandLog::decode_binary_with_decks(data)?;
        self.seed = seed;
        self.scenario_mode = mode;
        self.map_id = map_id.rem_euclid(NUM_MAPS as i32);
        self.ai_difficulty = ai_diff;
        self.blue_deck = blue_deck;
        self.red_deck = red_deck;
        self.state.reset(seed, self.map_id);
        self.state.ai_difficulty = self.ai_difficulty as i32;
        self.state.apply_deck(0, &self.blue_deck);
        self.state.apply_deck(1, &self.red_deck);
        self.state.spawn_scenario(mode);
        self.sim.flow_cache.clear();
        self.command_log = log;
        self.rollback_ring.clear();
        self.keyframes.clear();
        self.markers.clear();
        self.pending_commands.clear();

        self.save_keyframe(0);
        let prev_emit = self.sim.emit_visual_events;
        self.sim.emit_visual_events = true;
        for _ in 0..end_tick {
            let t = self.state.tick;
            let cmds = self.command_log.get(t);
            self.sim.step_tick(&mut self.state, cmds);
            self.record_markers(t);
            let nt = self.state.tick;
            if nt % KEYFRAME_INTERVAL == 0 {
                let mut snap = SimState::new_boxed();
                self.state.copy_into(&mut snap);
                self.keyframes.insert(nt, snap);
            }
        }
        self.sim.emit_visual_events = prev_emit;
        self.max_recorded_tick = end_tick;
        let final_hash = self.state.checksum();
        self.restore_nearest_keyframe(0);
        self.mode = SessionMode::Replay;
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        Ok((end_tick, self.keyframes.len(), final_hash, us))
    }

    pub fn verify_determinism(&self) -> VerifyResult {
        let target_tick = self.state.tick;
        let expected_hash = self.state.checksum();
        let t0 = Instant::now();

        let mut fresh_state = SimState::new_boxed();
        fresh_state.reset(self.seed, self.map_id);
        fresh_state.ai_difficulty = self.ai_difficulty as i32;
        fresh_state.apply_deck(0, &self.blue_deck);
        fresh_state.apply_deck(1, &self.red_deck);
        fresh_state.spawn_scenario(self.scenario_mode);
        let mut fresh_sim = Simulation::new();
        fresh_sim.emit_visual_events = false;
        fresh_sim.enable_red_ai = self.sim.enable_red_ai;

        while fresh_state.tick < target_tick {
            let t = fresh_state.tick;
            let cmds = self.command_log.get(t);
            fresh_sim.step_tick(&mut fresh_state, cmds);
        }

        let actual_hash = fresh_state.checksum();
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        VerifyResult {
            ok: actual_hash == expected_hash,
            tick: target_tick,
            expected_hash,
            actual_hash,
            micros: us,
        }
    }
}
