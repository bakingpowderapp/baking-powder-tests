use bp::arp::Arp;
use bp::audio::Audio;
use bp::core::Params as CoreParams;
use bp::core::params::Envelope;
use bp::factory::PRESETS;
use bp::fx::params::{Delay, DelayMode, Filter, Pass, Slope};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json;
use bp::project::{Aim, Preset, Project, Row, VELOCITY};
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::{SAMPLE_RATE, core_layer, frames, midi, peak_of};

const BPM: f64 = 120.0;
const BLOCK: usize = 256;
const MAX_FRAMES: usize = 1024;
const PLUS_ONE_DB: f32 = 1.122_02;
const STILL_RINGING: f32 = 0.5;
const HALF_SCALE: f32 = 0.5;
const HOT: f32 = 4.0;
const RUN_SECONDS: f64 = 8.0;
const SWEEP_SECONDS: f64 = 5.0;
const CENTRE_SECONDS: f64 = 3.9;
const BURST_SECONDS: f64 = 0.25;
const TONE_HZ: f64 = 220.0;
const LINES_AWAY_MS: f64 = 4000.0;
const CENTRE_MS: f64 = 100.0;
const ECHO_MS: f64 = 375.0;
const LAST_SECOND: f64 = 1.0;
const SWEEP_ROWS: usize = 160;
const CENTRE_ROWS: usize = 80;
const SEED: u64 = 0x5EED_0000_0000_0001;
const ROWS_SEED: u64 = 0x0DE1_A7ED_0000_0001;
const CENTRE_SEED: u64 = 0xCE47_0000_0000_0001;
const Q_TOP: f64 = Filter::MAX_Q;
const RESONANCE_HZ: f64 = 1000.0;
const LOW_RESONANCE_HZ: f64 = 300.0;
const CROSS: &str = "Effects/Delay/Cross.json";
const PLUCK_KEY: u8 = 60;
const PLUCK_SECONDS: f64 = 0.05;
const PLUCK_LEVEL: f64 = 0.25;
const PLUCK_GONE_SECONDS: f64 = 0.5;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

const BELOW_FULL_SCALE_BEFORE_THE_CAP: [(&str, u64); 18] = [
    ("Effects/Delay/Facet.json on a click at -6 dBFS", 0),
    ("Effects/Delay/Facet.json on noise at -6 dBFS", 0),
    ("Effects/Delay/Geode.json on a click at -6 dBFS", 0),
    ("Effects/Delay/Geode.json on noise at -6 dBFS", 0),
    ("Effects/Delay/Lattice.json on a click at -6 dBFS", 0),
    ("Effects/Delay/Lattice.json on noise at -6 dBFS", 0),
    ("Effects/Delay/Veil.json on a click at -6 dBFS", 0),
    ("Effects/Delay/Veil.json on noise at -6 dBFS", 0),
    ("Effects/Delay/Long Dreamy.json on a click at -6 dBFS", 0),
    ("Effects/Delay/Long Dreamy.json on noise at -6 dBFS", 0),
    ("Effects/Delay/Pulse I.json on a click at -6 dBFS", 0),
    ("Effects/Delay/Pulse I.json on noise at -6 dBFS", 0),
    ("Effects/Delay/Pulse II.json on a click at -6 dBFS", 0),
    ("Effects/Delay/Pulse II.json on noise at -6 dBFS", 0),
    ("Effects/Delay/Wake.json on a click at -6 dBFS", 0),
    ("Effects/Delay/Wake.json on noise at -6 dBFS", 0),
    ("the default Delay on a click at -6 dBFS", 0),
    ("the default Delay on noise at -6 dBFS", 0),
];

type Stereo = [Vec<f32>; 2];

struct Dice(u64);

impl Dice {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn signed(&mut self) -> f64 {
        self.unit() * 2.0 - 1.0
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit()
    }

    fn spread(&mut self, low: f64, high: f64) -> f64 {
        (low.ln() + (high.ln() - low.ln()) * self.unit()).exp()
    }

    fn chance(&mut self, odds: f64) -> bool {
        self.unit() < odds
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[((self.unit() * from.len() as f64) as usize).min(from.len() - 1)]
    }
}

#[derive(Clone, Copy, Debug)]
enum Input {
    Click,
    Burst,
    Tone,
    Hiss,
}

const INPUTS: [Input; 4] = [Input::Click, Input::Burst, Input::Tone, Input::Hiss];

fn fed(input: Input, level: f32, seconds: f64) -> Stereo {
    let mut dice = Dice(SEED);
    let length = frames(seconds);
    let loud = frames(BURST_SECONDS);
    let mut sides = [vec![0.0; length], vec![0.0; length]];
    for frame in 0..length {
        let pair = match input {
            Input::Click => if frame == 0 { [1.0, 1.0] } else { [0.0, 0.0] },
            Input::Burst => if frame < loud { [dice.signed(), dice.signed()] } else { [0.0, 0.0] },
            Input::Tone => [(TAU * TONE_HZ * frame as f64 / SAMPLE_RATE).sin(); 2],
            Input::Hiss => [dice.signed(), dice.signed()],
        };
        for (side, value) in sides.iter_mut().zip(pair) {
            side[frame] = level * value as f32;
        }
    }
    sides
}

fn slot(delay: Delay) -> Slot {
    Slot { wet: 1.0, params: Params::Delay(delay), ..Slot::new(Kind::Delay) }
}

fn wet_only(delay: Delay) -> Delay {
    Delay { dry: 0.0, width: 1.0, pan: 0.0, pan_l: -1.0, pan_r: 1.0, pan_balance: false, wet_trim_db: 0.0, ducking: 0.0, forward: 1.0, freeze: false, ..delay }
}

fn past_full() -> Delay {
    wet_only(Delay { mode: DelayMode::Clean, feedback: 1.0, feedback_ceiling: Delay::MAX_FEEDBACK_CEILING, ..Delay::DEFAULT })
}

fn ringing(pass: Pass, slope: Slope, hz: f64) -> Filter {
    Filter { on: true, pass, slope, hz, resonant: true, q: Q_TOP, ..Filter::DEFAULT }
}

fn played(slot: &Slot, input: &Stereo) -> Stereo {
    let mut heard = input.clone();
    let mut effect = Effect::new(Kind::Delay, SAMPLE_RATE, MAX_FRAMES);
    let [left, right] = &mut heard;
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        let clock = Clock { sample_rate: SAMPLE_RATE, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: SAMPLE_RATE * 60.0 / BPM }) };
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock);
        done += n;
    }
    heard
}

fn loudest(heard: &Stereo) -> f32 {
    peak_of(&heard[0]).max(peak_of(&heard[1]))
}

fn loudest_from(heard: &Stereo, seconds: f64) -> f32 {
    let from = frames(seconds).min(heard[0].len());
    peak_of(&heard[0][from..]).max(peak_of(&heard[1][from..]))
}

fn loudest_last_second(heard: &Stereo) -> f32 {
    loudest_from(heard, heard[0].len() as f64 / SAMPLE_RATE - LAST_SECOND)
}

fn db(level: f32) -> f32 {
    20.0 * level.max(1e-12).log10()
}

fn bank_delay(name: &str) -> Delay {
    let (_, text) = PRESETS.iter().find(|(listed, _)| *listed == name).unwrap_or_else(|| panic!("wanted {name} in the bank"));
    let json = json::parse(text).unwrap_or_else(|| panic!("wanted {name} to parse"));
    match Slot::from_json(&json).unwrap_or_else(|| panic!("wanted {name} to read as a row")).params {
        Params::Delay(delay) => delay,
        _ => panic!("wanted {name} to be a Delay row"),
    }
}

fn side_by_side<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let workers = thread::available_parallelism().map_or(1, NonZeroUsize::get).min(jobs.len());
    let mut done: Vec<(usize, R)> = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    iter::from_fn(|| {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        jobs.get(at).map(|job| (at, work(job)))
                    })
                    .collect::<Vec<_>>()
                })
            })
            .collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_else(|panic| panic::resume_unwind(panic))).collect()
    });
    done.sort_unstable_by_key(|&(at, _)| at);
    done.into_iter().map(|(_, result)| result).collect()
}

fn over(cases: &[(String, Delay, Input)], seconds: f64, heard_up_to: f64) -> Vec<String> {
    side_by_side(cases, |(label, delay, input)| {
        let heard = played(&slot(*delay), &fed(*input, 1.0, seconds));
        let from = frames(heard_up_to).min(heard[0].len());
        let peak = peak_of(&heard[0][..from]).max(peak_of(&heard[1][..from]));
        (peak > PLUS_ONE_DB).then(|| format!("{label} on {input:?}: {:+.1} dBFS", db(peak)))
    })
    .into_iter()
    .flatten()
    .collect()
}

#[test]
fn one_click_into_cross_settles_at_full_scale_where_it_grew_to_plus_14_dbfs() {
    let cross = wet_only(Delay { dry: 0.0, ..bank_delay(CROSS) });
    for level in [HALF_SCALE, 1.0] {
        let heard = played(&slot(cross), &fed(Input::Click, level, RUN_SECONDS));
        let peak = loudest(&heard);
        assert!(peak <= PLUS_ONE_DB, "wanted Cross's wet from one click at {:+.1} dBFS to stay under +1 dBFS over {RUN_SECONDS} s, got {:+.2} dBFS", db(level), db(peak));
        let held = loudest_last_second(&heard);
        assert!(held >= STILL_RINGING, "wanted Cross's resonant loop to keep ringing near full scale rather than be cut off, got {:+.1} dBFS in its last second", db(held));
    }
}

#[test]
fn cross_as_saved_with_its_sweep_and_auto_pan_stays_under_full_scale_after_a_pluck() {
    let (_, text) = PRESETS.iter().find(|(listed, _)| *listed == CROSS).expect("wanted Cross in the bank");
    let Some(Preset::Row(row, lfos)) = json::parse(text).as_ref().and_then(Preset::from_json) else {
        panic!("wanted Cross to read as a row preset with its LFOs")
    };
    let mut patch = CoreParams::DEFAULT;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 30.0, sustain: 0.0, release_ms: 20.0, ..Envelope::DEFAULT };
    let pluck = Row::Core(core_layer(PLUCK_LEVEL, patch));
    let heard = |rack: Vec<Row>| {
        let mut project = Project::new();
        project.tracks.truncate(1);
        project.tracks[0].rack = rack;
        project.tracks[0].automation.lfos = lfos
            .iter()
            .cloned()
            .map(|mut lfo| {
                if let Aim::Knob { row, .. } | Aim::Wet(row) = &mut lfo.aim {
                    *row += 2;
                }
                lfo
            })
            .collect();
        let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
        renderer.patient();
        renderer.start_workers(0, || None);
        audio.sync(&project, None, &[], &[]);
        audio.play(0.0);
        audio.note_on(0, PLUCK_KEY, VELOCITY);
        let mut out: Stereo = [Vec::new(), Vec::new()];
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        while out[0].len() < frames(RUN_SECONDS) {
            if out[0].len() >= frames(PLUCK_SECONDS) && out[0].len() < frames(PLUCK_SECONDS) + BLOCK {
                audio.note_off(0, PLUCK_KEY);
            }
            renderer.render(&mut l, &mut r);
            out[0].extend_from_slice(&l);
            out[1].extend_from_slice(&r);
        }
        out
    };
    let dry = heard(vec![midi(Arp::DEFAULT), pluck]);
    let plucked = loudest(&dry);
    assert!(plucked > STILL_RINGING * HALF_SCALE && plucked <= 1.0, "wanted the pluck itself between -12 and 0 dBFS, got {:+.1} dBFS", db(plucked));
    let gone = loudest_from(&dry, PLUCK_GONE_SECONDS);
    assert!(gone < 1e-3, "wanted the pluck gone by {PLUCK_GONE_SECONDS} s, got {:+.1} dBFS after it", db(gone));
    let wet = heard(vec![midi(Arp::DEFAULT), pluck, row]);
    let after = loudest_from(&wet, PLUCK_GONE_SECONDS);
    assert!(after <= PLUS_ONE_DB, "wanted Cross as saved, its cut-off swept and its wet panned, to stay under +1 dBFS after one pluck, got {:+.2} dBFS", db(after));
}

#[test]
fn feedback_past_full_holds_noise_at_full_scale_and_keeps_it_going() {
    for mode in [DelayMode::Clean, DelayMode::Tape, DelayMode::Bbd] {
        let heard = played(&slot(Delay { mode, ..past_full() }), &fed(Input::Burst, 1.0, RUN_SECONDS));
        let peak = loudest(&heard);
        assert!(peak <= PLUS_ONE_DB, "wanted {} at FEEDBACK 100% and CEILING 120% to hold a full-scale noise burst under +1 dBFS, got {:+.2} dBFS", mode.name(), db(peak));
    }
    let heard = played(&slot(past_full()), &fed(Input::Burst, 1.0, RUN_SECONDS));
    let held = loudest_last_second(&heard);
    assert!(held >= STILL_RINGING, "wanted a loop past full feedback to keep recirculating near full scale, got {:+.1} dBFS in its last second", db(held));
}

#[test]
fn feedback_past_full_holds_a_full_scale_tone_under_plus_1_dbfs() {
    let heard = played(&slot(past_full()), &fed(Input::Tone, 1.0, RUN_SECONDS));
    let peak = loudest(&heard);
    assert!(peak <= PLUS_ONE_DB, "wanted a held full-scale tone into a loop past full feedback to stay under +1 dBFS, got {:+.2} dBFS", db(peak));
}

#[test]
fn ringing_filters_at_q_10_cannot_lift_any_loop_past_full_scale() {
    let filters = [
        ("12 dB low-pass", ringing(Pass::Low, Slope::Twelve, RESONANCE_HZ)),
        ("24 dB low-pass", ringing(Pass::Low, Slope::TwentyFour, RESONANCE_HZ)),
        ("12 dB high-pass", ringing(Pass::High, Slope::Twelve, LOW_RESONANCE_HZ)),
        ("24 dB high-pass", ringing(Pass::High, Slope::TwentyFour, LOW_RESONANCE_HZ)),
    ];
    let mut cases = Vec::new();
    for (name, filter) in filters {
        for feedback in [0.0, 1.0] {
            let base = Delay { feedback, ..past_full() };
            let placed = [("FILTER 1", Delay { filter1: filter, ..base }), ("FILTER 2", Delay { filter2: filter, ..base }), ("FB FILTER", Delay { feedback_filter: filter, ..base }), ("all three", Delay { filter1: filter, filter2: filter, feedback_filter: filter, ..base })];
            for (place, delay) in placed {
                for input in [Input::Burst, Input::Tone] {
                    cases.push((format!("a {name} at Q 10 in {place}, FEEDBACK {:.0}%", feedback * 100.0), delay, input));
                }
            }
        }
    }
    let loud = over(&cases, RUN_SECONDS, RUN_SECONDS);
    assert!(loud.is_empty(), "wanted no Q 10 filter anywhere in the Delay to lift a full-scale input past +1 dBFS, got {loud:#?}");
}

#[test]
fn every_way_round_the_loop_stays_under_full_scale_past_full_feedback() {
    let base = past_full();
    let ways = [
        ("PING-PONG 100%", Delay { ping_pong: 1.0, ..base }),
        ("EVEN ping-pong", Delay { ping_pong: 1.0, even: true, ..base }),
        ("EVEN stereo", Delay { ping_pong: 1.0, even: true, even_stereo: true, ..base }),
        ("EVEN sway", Delay { ping_pong: 1.0, even: true, even_sway: true, ..base }),
        ("LEAN left", Delay { lean: -1.0, ..base }),
        ("FOLLOW lifting the feedback", Delay { follow_feedback: Delay::MAX_FOLLOW, follow_cross: Delay::MAX_FOLLOW, follow_threshold_db: -90.0, ..base }),
        ("SOFT on", Delay { loop_soft: true, ..base }),
        ("DIFFUSE 100%", Delay { diffusion: 1.0, ..base }),
        ("MOD DEPTH 100%", Delay { mod_depth: 1.0, ..base }),
        ("SPLICE at full mix", Delay { splice: 1.0, ..base }),
        ("SPLICE reversed", Delay { splice: 1.0, splice_reverse: true, ..base }),
        ("cuts after the splice", Delay { splice: 1.0, cuts_after: true, ..base }),
        ("INPUT and WET DRIVE", Delay { input_drive: 1.0, wet_drive: 1.0, ..base }),
        ("the shortest time", Delay { time_l_ms: Delay::MIN_TIME, time_r_ms: Delay::MIN_TIME, ..base }),
    ];
    let cases: Vec<(String, Delay, Input)> = ways.iter().flat_map(|(name, delay)| INPUTS.map(|input| (String::from(*name), *delay, input))).collect();
    let loud = over(&cases, SWEEP_SECONDS, SWEEP_SECONDS);
    assert!(loud.is_empty(), "wanted every route round a loop past full feedback to stay under +1 dBFS from a full-scale input, got {loud:#?}");
}

#[test]
fn the_centre_tap_holds_at_full_scale_on_its_own() {
    let centre = Delay { level_c: 1.0, pan_balance: true, time_l_ms: LINES_AWAY_MS, time_r_ms: LINES_AWAY_MS, time_c_ms: CENTRE_MS, ..past_full() };
    for (name, delay) in [("plain", centre), ("under a Q 10 low-pass", Delay { filter2: ringing(Pass::Low, Slope::TwentyFour, RESONANCE_HZ), ..centre })] {
        let heard = played(&slot(delay), &fed(Input::Burst, 1.0, CENTRE_SECONDS));
        let peak = loudest(&heard);
        assert!(peak <= PLUS_ONE_DB, "wanted the centre tap {name}, heard whole on both sides before either line speaks, to hold a full-scale burst under +1 dBFS past full feedback, got {:+.2} dBFS", db(peak));
        let held = loudest_last_second(&heard);
        assert!(held >= STILL_RINGING, "wanted the centre tap {name} still recirculating near full scale, got {:+.1} dBFS in its last second", db(held));
    }
}

fn any_filter(dice: &mut Dice) -> Filter {
    Filter { on: dice.chance(0.7), pass: dice.pick(&[Pass::Low, Pass::High, Pass::Band]), slope: dice.pick(&[Slope::Six, Slope::Twelve, Slope::TwentyFour]), hz: dice.spread(Filter::MIN_HZ, Filter::MAX_HZ), resonant: dice.chance(0.6), q: dice.spread(Filter::MIN_Q, Filter::MAX_Q), ..Filter::DEFAULT }
}

fn any_delay(dice: &mut Dice) -> Delay {
    wet_only(Delay {
        mode: dice.pick(&[DelayMode::Clean, DelayMode::Tape, DelayMode::Bbd]),
        time_l_ms: dice.spread(Delay::MIN_TIME, 800.0),
        time_r_ms: dice.spread(Delay::MIN_TIME, 800.0),
        feedback: if dice.chance(0.5) { 1.0 } else { dice.unit() },
        feedback_ceiling: if dice.chance(0.5) { Delay::MAX_FEEDBACK_CEILING } else { dice.between(Delay::FEEDBACK_CEILING, Delay::MAX_FEEDBACK_CEILING) },
        feedback_r: dice.chance(0.3).then(|| dice.unit()),
        ping_pong: if dice.chance(0.5) { dice.unit() } else { 0.0 },
        ping_pong_r: dice.chance(0.2).then(|| dice.unit()),
        even: dice.chance(0.3),
        even_stereo: dice.chance(0.3),
        even_sway: dice.chance(0.3),
        lean: if dice.chance(0.3) { dice.signed() } else { 0.0 },
        filter1: any_filter(dice),
        filter2: any_filter(dice),
        feedback_filter: any_filter(dice),
        loop_soft: dice.chance(0.2),
        drive: dice.unit(),
        mod_depth: if dice.chance(0.3) { dice.unit() } else { 0.0 },
        diffusion: if dice.chance(0.3) { dice.unit() } else { 0.0 },
        time_c_ms: dice.spread(Delay::MIN_TIME, 800.0),
        follow_threshold_db: dice.between(-90.0, 0.0),
        follow_feedback: if dice.chance(0.2) { dice.between(-Delay::MAX_FOLLOW, Delay::MAX_FOLLOW) } else { 0.0 },
        follow_cross: if dice.chance(0.2) { dice.between(-Delay::MAX_FOLLOW, Delay::MAX_FOLLOW) } else { 0.0 },
        splice: if dice.chance(0.2) { dice.unit() } else { 0.0 },
        pitch: dice.between(-24.0, 24.0).round(),
        cuts_after: dice.chance(0.3),
        input_drive: if dice.chance(0.3) { dice.unit() } else { 0.0 },
        wet_drive: if dice.chance(0.3) { dice.unit() } else { 0.0 },
        ..Delay::DEFAULT
    })
}

#[test]
fn no_setting_lifts_a_full_scale_input_past_plus_1_dbfs() {
    let mut dice = Dice(ROWS_SEED);
    let cases: Vec<(String, Delay, Input)> = (0..SWEEP_ROWS).flat_map(|at| {
        let delay = any_delay(&mut dice);
        INPUTS.map(|input| (format!("row {at}, {delay:?}"), delay, input))
    }).collect();
    let loud = over(&cases, SWEEP_SECONDS, SWEEP_SECONDS);
    assert!(loud.is_empty(), "wanted none of {SWEEP_ROWS} random Delay rows, every loop, filter, Q, mode, cross and follow setting drawn, to lift a click, a burst, a tone or held noise at full scale past +1 dBFS, got {loud:#?}");
}

#[test]
fn no_setting_lifts_the_centre_tap_past_plus_1_dbfs() {
    let mut dice = Dice(CENTRE_SEED);
    let cases: Vec<(String, Delay, Input)> = (0..CENTRE_ROWS).flat_map(|at| {
        let delay = Delay { level_c: 1.0, pan_balance: true, time_l_ms: LINES_AWAY_MS, time_r_ms: LINES_AWAY_MS, feedback_r: None, ..any_delay(&mut dice) };
        INPUTS.map(|input| (format!("row {at}, {delay:?}"), delay, input))
    }).collect();
    let loud = over(&cases, CENTRE_SECONDS, CENTRE_SECONDS);
    assert!(loud.is_empty(), "wanted none of {CENTRE_ROWS} random rows to lift the centre tap, heard alone, past +1 dBFS from a full-scale input, got {loud:#?}");
}

fn plain(delay: Delay) -> Delay {
    wet_only(Delay { mode: DelayMode::Clean, filter1: Filter { on: false, ..delay.filter1 }, filter2: Filter { on: false, ..delay.filter2 }, time_l_ms: ECHO_MS, time_r_ms: ECHO_MS, ..delay })
}

#[test]
fn an_echo_at_full_scale_comes_back_bit_for_bit() {
    let late = frames(ECHO_MS / 1000.0);
    for input in [Input::Click, Input::Burst] {
        let source = fed(input, 1.0, 2.0 * ECHO_MS / 1000.0);
        let heard = played(&slot(plain(Delay { feedback: 0.0, ..Delay::DEFAULT })), &source);
        for side in 0..2 {
            let stray = (late..heard[side].len()).find(|&frame| heard[side][frame].to_bits() != source[side][frame - late].to_bits());
            assert!(stray.is_none(), "wanted a full-scale {input:?}'s echo to be the input {late} frames late bit for bit, got frame {stray:?} on side {side} apart");
        }
    }
}

#[test]
fn a_track_fed_hot_keeps_its_echoes_as_loud_as_it_was_fed() {
    let late = frames(ECHO_MS / 1000.0);
    let source = fed(Input::Burst, HOT, 2.0 * ECHO_MS / 1000.0);
    let heard = played(&slot(plain(Delay { feedback: 0.0, ..Delay::DEFAULT })), &source);
    for side in 0..2 {
        let stray = (late..heard[side].len()).find(|&frame| heard[side][frame].to_bits() != source[side][frame - late].to_bits());
        assert!(stray.is_none(), "wanted a burst fed at {:+.0} dBFS to echo bit for bit, the cap following the loudest input, got frame {stray:?} on side {side} apart", db(HOT));
    }
}

#[test]
fn a_runaway_fed_hot_settles_near_the_loudest_input_not_full_scale() {
    let heard = played(&slot(past_full()), &fed(Input::Burst, HOT, RUN_SECONDS));
    let peak = loudest(&heard);
    assert!(peak <= HOT * PLUS_ONE_DB, "wanted a loop past full feedback fed at {:+.0} dBFS to stay within 1 dB of that input, got {:+.2} dBFS", db(HOT), db(peak));
    let held = loudest_last_second(&heard);
    assert!(held > PLUS_ONE_DB, "wanted that loop's cap to follow its hot input rather than full scale, got {:+.1} dBFS in its last second", db(held));
}

#[test]
fn a_cap_once_lifted_by_a_hot_input_holds_for_the_quiet_that_follows() {
    let mut source = fed(Input::Click, HOT, RUN_SECONDS);
    let quiet = fed(Input::Burst, HALF_SCALE, RUN_SECONDS);
    let from = frames(1.0);
    for (side, after) in source.iter_mut().zip(&quiet) {
        let rest = side.len() - from;
        side[from..].copy_from_slice(&after[..rest]);
    }
    let heard = played(&slot(past_full()), &source);
    let peak = loudest(&heard);
    assert!(peak <= HOT * PLUS_ONE_DB, "wanted a loop past full feedback to stay within 1 dB of its loudest input, got {:+.2} dBFS", db(peak));
}

fn fingerprint(heard: &Stereo) -> u64 {
    let mut hash = FNV_OFFSET;
    for sample in heard[0].iter().chain(&heard[1]) {
        for byte in sample.to_bits().to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
        }
    }
    hash
}

#[test]
fn rows_that_stay_below_full_scale_render_as_they_did_before_the_cap() {
    let rows: Vec<(String, Delay)> = PRESETS
        .iter()
        .filter(|(name, _)| name.starts_with("Effects/Delay/") && *name != CROSS)
        .map(|(name, _)| (String::from(*name), bank_delay(name)))
        .chain(iter::once((String::from("the default Delay"), Delay::DEFAULT)))
        .collect();
    let cases: Vec<(String, Delay, Input)> = rows.iter().flat_map(|(name, delay)| [(format!("{name} on a click at -6 dBFS"), *delay, Input::Click), (format!("{name} on noise at -6 dBFS"), *delay, Input::Burst)]).collect();
    let hashes = side_by_side(&cases, |(_, delay, input)| fingerprint(&played(&Slot { wet: 1.0, ..slot(*delay) }, &fed(*input, HALF_SCALE, RUN_SECONDS))));
    let changed: Vec<String> = cases
        .iter()
        .zip(hashes)
        .filter(|((label, _, _), got)| BELOW_FULL_SCALE_BEFORE_THE_CAP.iter().find(|(listed, _)| listed == label).is_none_or(|(_, wanted)| wanted != got))
        .map(|((label, _, _), got)| format!("    (\"{label}\", {got:#018x}),"))
        .collect();
    assert!(changed.is_empty(), "wanted every factory Delay that never passes full scale on a -6 dBFS click and noise burst to render as it did before the cap, got these, as fixture lines:\n{}", changed.join("\n"));
}
