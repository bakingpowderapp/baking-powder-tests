use bp::arp::Arp;
use bp::audio::Audio;
use bp::core::Params as CoreParams;
use bp::core::params::{Envelope, Noise};
use bp::dsp::filter::Filter;
use bp::factory::PRESETS;
use bp::fx::params::{Delay, DelayMode, Pass, Slope};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json;
use bp::project::{Aim, LaneLfo, Preset, Project, Row, VELOCITY};
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::{CHORD, SAMPLE_RATE, core_layer, frames, midi, peak_of};

const BPM: f64 = 120.0;
const BLOCK: usize = 256;
const MAX_FRAMES: usize = 1024;
const LOOP_TOP: f32 = 2.238_8;
const FLOOR_TOP: f32 = 4.466_9;
const FULL_SCALE_TOP: f32 = 17.783;
const CROSS_SWEPT_BEFORE_THE_CAP: u64 = 0x7a1b_d9a5_179a_ddea;
const STILL_RINGING: f32 = 0.5;
const HALF_SCALE: f32 = 0.5;
const QUIET: f32 = 0.063_1;
const HOT: f32 = 4.0;
const RUN_SECONDS: f64 = 8.0;
const LONG_SECONDS: f64 = 12.0;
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
const OUTPUT_SEED: u64 = 0x0B7E_0000_0000_0001;
const Q_TOP: f64 = Filter::MAX_Q;
const RESONANCE_HZ: f64 = 1000.0;
const LOW_RESONANCE_HZ: f64 = 300.0;
const CROSS: &str = "Effects/Delay/Cross.json";
const PULSE_II: &str = "Effects/Delay/Pulse II.json";
const PLUCK_SECONDS: f64 = 0.05;
const PLUCK_LEVEL: f64 = 0.5;
const PLUCK_GONE_SECONDS: f64 = 0.5;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

const BEFORE_ANY_BOUND: [(&str, u64); 23] = [
    ("Effects/Delay/Facet.json on a click at -6 dBFS", 0x8e1c836cd40da4c5),
    ("Effects/Delay/Facet.json on noise at -6 dBFS", 0x0f8968de294b92c6),
    ("Effects/Delay/Geode.json on a click at -6 dBFS", 0x621b797e54bd55f0),
    ("Effects/Delay/Geode.json on noise at -6 dBFS", 0xd837c9309435dc9a),
    ("Effects/Delay/Lattice.json on a click at -6 dBFS", 0x8f4ded31f36033a6),
    ("Effects/Delay/Lattice.json on noise at -6 dBFS", 0x43904b1e1e486349),
    ("Effects/Delay/Veil.json on a click at -6 dBFS", 0x3b0fdcf2bd986293),
    ("Effects/Delay/Veil.json on noise at -6 dBFS", 0x1c220501804176e6),
    ("Effects/Delay/Long Dreamy.json on a click at -6 dBFS", 0xff602437e51447d5),
    ("Effects/Delay/Long Dreamy.json on noise at -6 dBFS", 0x3134cb5dacd06459),
    ("Effects/Delay/Pulse I.json on a click at -6 dBFS", 0xcb1edd3021de16a5),
    ("Effects/Delay/Pulse I.json on noise at -6 dBFS", 0x118d41a19599105f),
    ("Effects/Delay/Pulse II.json on a click at -6 dBFS", 0x06cae53c3de2dd11),
    ("Effects/Delay/Pulse II.json on noise at -6 dBFS", 0xcd71547c9ee09ad9),
    ("Effects/Delay/Wake.json on a click at -6 dBFS", 0x25fca810e92c6c00),
    ("Effects/Delay/Wake.json on noise at -6 dBFS", 0x640caf8650b43511),
    ("the default Delay on a click at -6 dBFS", 0x72e89270f0c6c28a),
    ("the default Delay on noise at -6 dBFS", 0xd6cb39c3f0582418),
    ("one echo of a full-scale click", 0x3f43c3c81bb67b55),
    ("one echo of a full-scale noise burst", 0x34311a664cac525f),
    ("one echo of a noise burst at +12 dBFS", 0x3c36cfe43da4dcbf),
    ("the default Delay on a full-scale click", 0x697cf9ae9dfad6d8),
    ("the default Delay on a click at +12 dBFS", 0xf4a16b9892ae39f6),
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

fn over(cases: &[(String, Delay, Input)], level: f32, seconds: f64, top: f32) -> Vec<String> {
    side_by_side(cases, |(label, delay, input)| {
        let peak = loudest(&played(&slot(*delay), &fed(*input, level, seconds)));
        (peak > top).then(|| format!("{label} on {input:?}: {:+.1} dBFS", db(peak)))
    })
    .into_iter()
    .flatten()
    .collect()
}

fn ringing_on(cases: &[(String, Delay, Input)], seconds: f64, top: f32) -> Vec<String> {
    side_by_side(cases, |(label, delay, input)| {
        let held = loudest_last_second(&played(&slot(*delay), &fed(*input, 1.0, seconds)));
        (held > top).then(|| format!("{label} on {input:?}: {:+.1} dBFS in its last second", db(held)))
    })
    .into_iter()
    .flatten()
    .collect()
}

#[test]
fn one_click_into_cross_rings_on_at_plus_7_dbfs_where_it_rang_at_plus_14() {
    let cross = wet_only(Delay { dry: 0.0, ..bank_delay(CROSS) });
    for level in [HALF_SCALE, 1.0] {
        let heard = played(&slot(cross), &fed(Input::Click, level, RUN_SECONDS));
        let held = loudest_last_second(&heard);
        assert!(held <= LOOP_TOP, "wanted Cross's wet from one click at {:+.1} dBFS to settle under +7 dBFS by its last second, got {:+.2} dBFS", db(level), db(held));
        assert!(held >= STILL_RINGING, "wanted Cross's resonant loop to keep ringing rather than be cut off, got {:+.1} dBFS in its last second", db(held));
    }
}

fn plucked_into(rack: Vec<Row>, lfos: Vec<LaneLfo>) -> Stereo {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = rack;
    project.tracks[0].automation.lfos = lfos;
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(&project, None, &[], &[]);
    audio.play(0.0);
    for key in CHORD {
        audio.note_on(0, key, VELOCITY);
    }
    let mut out: Stereo = [Vec::new(), Vec::new()];
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    while out[0].len() < frames(RUN_SECONDS) {
        if out[0].len() >= frames(PLUCK_SECONDS) && out[0].len() < frames(PLUCK_SECONDS) + BLOCK {
            for key in CHORD {
                audio.note_off(0, key);
            }
        }
        renderer.render(&mut l, &mut r);
        out[0].extend_from_slice(&l);
        out[1].extend_from_slice(&r);
    }
    out
}

fn pluck() -> Row {
    let mut patch = CoreParams::DEFAULT;
    patch.noise = Noise { on: true, level: 1.0, ..Noise::DEFAULT };
    patch.amp = Envelope { attack_ms: 1.0, sustain: 1.0, release_ms: 20.0, ..Envelope::DEFAULT };
    Row::Core(core_layer(PLUCK_LEVEL, patch))
}

fn cross_row() -> (Row, Vec<LaneLfo>) {
    let (_, text) = PRESETS.iter().find(|(listed, _)| *listed == CROSS).expect("wanted Cross in the bank");
    let Some(Preset::Row(row, _, lfos)) = json::parse(text).as_ref().and_then(Preset::from_json) else {
        panic!("wanted Cross to read as a row preset with its LFOs")
    };
    let moved = lfos
        .into_iter()
        .map(|mut lfo| {
            if let Aim::Knob { row, .. } | Aim::Wet(row) = &mut lfo.aim {
                *row += 2;
            }
            lfo
        })
        .collect();
    (row, moved)
}

#[test]
fn the_plucked_chord_is_a_loud_hit_that_is_gone_at_once() {
    let dry = plucked_into(vec![midi(Arp::DEFAULT), pluck()], Vec::new());
    let plucked = loudest(&dry);
    assert!(plucked > STILL_RINGING * HALF_SCALE && plucked <= 1.0, "wanted the noisy plucked chord between -12 and 0 dBFS, got {:+.1} dBFS", db(plucked));
    let gone = loudest_from(&dry, PLUCK_GONE_SECONDS);
    assert!(gone < 1e-3, "wanted the pluck gone by {PLUCK_GONE_SECONDS} s, got {:+.1} dBFS after it", db(gone));
}

#[test]
fn cross_copied_without_its_lfos_rings_on_at_half_the_loops_top() {
    let (row, _) = cross_row();
    let heard = plucked_into(vec![midi(Arp::DEFAULT), pluck(), row], Vec::new());
    let held = loudest_last_second(&heard);
    assert!(held <= LOOP_TOP * HALF_SCALE, "wanted Cross's row without its sweep, as songs copy it, its wet at half, to settle at half the loop's +7 dBFS top after one plucked chord, got {:+.2} dBFS in its last second", db(held));
    assert!(held >= STILL_RINGING * HALF_SCALE, "wanted that row's resonant loop still ringing, its wet at half, got {:+.1} dBFS in its last second", db(held));
}

#[test]
fn cross_as_saved_its_sweep_letting_a_pluck_die_away_renders_as_before_any_bound() {
    let (row, lfos) = cross_row();
    let got = fingerprint(&plucked_into(vec![midi(Arp::DEFAULT), pluck(), row], lfos));
    assert_eq!(got, CROSS_SWEPT_BEFORE_THE_CAP, "wanted Cross as saved, its LFOs sweeping the resonance so a plucked chord dies away, to render as it did before any bound, got {got:#018x}");
}

#[test]
fn feedback_past_full_keeps_ringing_and_settles_under_plus_7_dbfs() {
    for mode in [DelayMode::Clean, DelayMode::Tape, DelayMode::Bbd] {
        let heard = played(&slot(Delay { mode, ..past_full() }), &fed(Input::Burst, 1.0, RUN_SECONDS));
        let held = loudest_last_second(&heard);
        assert!(held <= LOOP_TOP, "wanted {} at FEEDBACK 100% and CEILING 120% to settle a full-scale noise burst under +7 dBFS by its last second, got {:+.2} dBFS", mode.name(), db(held));
    }
    let held = loudest_last_second(&played(&slot(past_full()), &fed(Input::Burst, 1.0, RUN_SECONDS)));
    assert!(held >= STILL_RINGING, "wanted a loop past full feedback to keep recirculating, got {:+.1} dBFS in its last second", db(held));
}

fn q_10_cases() -> Vec<(String, Delay, Input)> {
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
    cases
}

#[test]
fn ringing_filters_at_q_10_stay_within_24_db_of_a_full_scale_input() {
    let loud = over(&q_10_cases(), 1.0, RUN_SECONDS, FULL_SCALE_TOP);
    assert!(loud.is_empty(), "wanted no Q 10 filter anywhere in the Delay to lift a full-scale input past +25 dBFS, where noise once reached +94 dBFS, got {loud:#?}");
}

#[test]
fn ringing_filters_at_q_10_settle_under_plus_13_dbfs_once_the_input_stops() {
    let bursts: Vec<(String, Delay, Input)> = q_10_cases().into_iter().filter(|(_, _, input)| matches!(input, Input::Burst)).collect();
    let loud = ringing_on(&bursts, RUN_SECONDS, FLOOR_TOP);
    assert!(loud.is_empty(), "wanted every Q 10 loop to settle under +13 dBFS once a full-scale burst has gone, got {loud:#?}");
}

#[test]
fn ringing_filters_at_q_10_never_lift_a_quiet_input_past_plus_13_dbfs() {
    let loud = over(&q_10_cases(), QUIET, RUN_SECONDS, FLOOR_TOP);
    assert!(loud.is_empty(), "wanted no Q 10 filter to lift an input at -24 dBFS past +13 dBFS, got {loud:#?}");
}

#[test]
fn every_way_round_the_loop_settles_under_plus_7_dbfs_past_full_feedback() {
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
    let cases: Vec<(String, Delay, Input)> = ways.iter().flat_map(|(name, delay)| [Input::Click, Input::Burst].map(|input| (String::from(*name), *delay, input))).collect();
    let loud = ringing_on(&cases, RUN_SECONDS, LOOP_TOP);
    assert!(loud.is_empty(), "wanted every route round a loop past full feedback to settle under +7 dBFS once a full-scale click or burst has gone, got {loud:#?}");
    let fed_on: Vec<(String, Delay, Input)> = ways.iter().flat_map(|(name, delay)| INPUTS.map(|input| (String::from(*name), *delay, input))).collect();
    let loud = over(&fed_on, 1.0, SWEEP_SECONDS, FULL_SCALE_TOP);
    assert!(loud.is_empty(), "wanted every route round a loop past full feedback to stay under +25 dBFS fed full scale, got {loud:#?}");
}

#[test]
fn pulse_ii_whose_follow_lifts_its_cross_past_full_rings_on_under_plus_7_dbfs() {
    let pulse = Slot { wet: 1.0, ..slot(bank_delay(PULSE_II)) };
    for level in [HALF_SCALE, 1.0] {
        let heard = played(&pulse, &fed(Input::Burst, level, LONG_SECONDS));
        let held = loudest_last_second(&heard);
        assert!(held <= LOOP_TOP && held >= STILL_RINGING, "wanted Pulse II, its FOLLOW lifting the right cross 2.45 times, to hold a noise burst at {:+.0} dBFS ringing on under +7 dBFS, got {:+.2} dBFS in its last second", db(level), db(held));
    }
}

#[test]
fn the_centre_tap_rings_on_and_settles_under_plus_7_dbfs() {
    let centre = Delay { level_c: 1.0, pan_balance: true, time_l_ms: LINES_AWAY_MS, time_r_ms: LINES_AWAY_MS, time_c_ms: CENTRE_MS, ..past_full() };
    for (name, delay) in [("plain", centre), ("under a Q 10 low-pass", Delay { filter2: ringing(Pass::Low, Slope::TwentyFour, RESONANCE_HZ), ..centre })] {
        let heard = played(&slot(delay), &fed(Input::Burst, 1.0, LONG_SECONDS));
        let held = loudest_last_second(&heard);
        assert!(held <= LOOP_TOP, "wanted the centre tap {name} past full feedback to settle a full-scale burst under +7 dBFS, got {:+.2} dBFS in its last second", db(held));
        assert!(held >= STILL_RINGING, "wanted the centre tap {name} still recirculating, got {:+.1} dBFS in its last second", db(held));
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

fn any_output(dice: &mut Dice) -> Delay {
    let loop_part = any_delay(dice);
    Delay {
        wet_trim_db: if dice.chance(0.5) { 12.0 } else { dice.between(-24.0, 12.0) },
        pan: if dice.chance(0.5) { dice.pick(&[-1.0, 1.0]) } else { dice.signed() },
        pan_l: dice.signed(),
        pan_r: dice.signed(),
        pan_balance: dice.chance(0.5),
        width: dice.between(0.0, 1.5),
        dry: dice.unit(),
        level_c: if dice.chance(0.4) { 1.0 } else { 0.0 },
        pan_c: dice.signed(),
        follow_wet: if dice.chance(0.3) { dice.between(-Delay::MAX_FOLLOW, Delay::MAX_FOLLOW) } else { 0.0 },
        follow_dry: if dice.chance(0.2) { dice.signed() } else { 0.0 },
        ..loop_part
    }
}

#[test]
fn no_setting_lifts_a_full_scale_input_past_plus_25_dbfs() {
    let mut dice = Dice(ROWS_SEED);
    let cases: Vec<(String, Delay, Input)> = (0..SWEEP_ROWS).flat_map(|at| {
        let delay = any_delay(&mut dice);
        INPUTS.map(|input| (format!("row {at}, {delay:?}"), delay, input))
    }).collect();
    let loud = over(&cases, 1.0, SWEEP_SECONDS, FULL_SCALE_TOP);
    assert!(loud.is_empty(), "wanted none of {SWEEP_ROWS} random Delay rows, every loop, filter, Q, mode, cross and follow setting drawn, to lift a click, a burst, a tone or held noise at full scale past +25 dBFS, got {loud:#?}");
}

#[test]
fn no_setting_lifts_the_centre_tap_past_plus_25_dbfs() {
    let mut dice = Dice(CENTRE_SEED);
    let cases: Vec<(String, Delay, Input)> = (0..CENTRE_ROWS).flat_map(|at| {
        let delay = Delay { level_c: 1.0, pan_balance: true, time_l_ms: LINES_AWAY_MS, time_r_ms: LINES_AWAY_MS, feedback_r: None, ..any_delay(&mut dice) };
        INPUTS.map(|input| (format!("row {at}, {delay:?}"), delay, input))
    }).collect();
    let loud = over(&cases, 1.0, CENTRE_SECONDS, FULL_SCALE_TOP);
    assert!(loud.is_empty(), "wanted none of {CENTRE_ROWS} random rows to lift the centre tap, heard alone, past +25 dBFS from a full-scale input, got {loud:#?}");
}

#[test]
fn trim_wet_pan_and_width_after_the_loop_stay_within_the_bound() {
    let loud = Delay { wet_trim_db: 12.0, ..past_full() };
    let outputs = [
        ("TRIM +12", loud),
        ("TRIM +12, WET PAN left", Delay { pan: -1.0, ..loud }),
        ("TRIM +12, WET PAN right", Delay { pan: 1.0, ..loud }),
        ("TRIM +12, both lines and the wet left", Delay { pan_l: -1.0, pan_r: -1.0, pan: -1.0, ..loud }),
        ("TRIM +12, both lines and the wet left, balanced", Delay { pan_l: -1.0, pan_r: -1.0, pan: -1.0, pan_balance: true, ..loud }),
        ("TRIM +12, WIDTH 150%", Delay { width: 1.5, ..loud }),
        ("TRIM +12, the centre tap and the wet left", Delay { level_c: 1.0, pan_c: -1.0, pan: -1.0, ..loud }),
        ("TRIM +12, FOLLOW lifting the wet", Delay { follow_wet: Delay::MAX_FOLLOW, follow_threshold_db: -90.0, ..loud }),
        ("TRIM +12, the dry kept", Delay { dry: 1.0, ..loud }),
    ];
    let cases: Vec<(String, Delay, Input)> = outputs.iter().flat_map(|(name, delay)| INPUTS.map(|input| (String::from(*name), *delay, input))).collect();
    let fed_full = over(&cases, 1.0, SWEEP_SECONDS, FULL_SCALE_TOP);
    assert!(fed_full.is_empty(), "wanted TRIM, WET PAN, WIDTH and FOLLOW WET after the loop to keep a full-scale input under +25 dBFS, where a loop past full came out at +30 dBFS, got {fed_full:#?}");
    let fed_quiet = over(&cases, QUIET, SWEEP_SECONDS, FLOOR_TOP);
    assert!(fed_quiet.is_empty(), "wanted those gains after the loop to keep an input at -24 dBFS under +13 dBFS, got {fed_quiet:#?}");
    let tails: Vec<(String, Delay, Input)> = cases.into_iter().filter(|(_, _, input)| matches!(input, Input::Click | Input::Burst)).collect();
    let rung = ringing_on(&tails, RUN_SECONDS, FLOOR_TOP);
    assert!(rung.is_empty(), "wanted those gains after a loop past full to settle under +13 dBFS once a full-scale input has gone, got {rung:#?}");
}

#[test]
fn no_output_setting_lifts_a_quiet_input_past_plus_13_dbfs() {
    let mut dice = Dice(OUTPUT_SEED);
    let cases: Vec<(String, Delay, Input)> = (0..SWEEP_ROWS).flat_map(|at| {
        let delay = any_output(&mut dice);
        INPUTS.map(|input| (format!("row {at}, {delay:?}"), delay, input))
    }).collect();
    let loud = over(&cases, QUIET, SWEEP_SECONDS, FLOOR_TOP);
    assert!(loud.is_empty(), "wanted none of {SWEEP_ROWS} random Delay rows, TRIM, WET PAN, WIDTH, the centre tap and FOLLOW WET drawn with the loop, to lift an input at -24 dBFS past +13 dBFS, got {loud:#?}");
    let loud = over(&cases, 1.0, SWEEP_SECONDS, FULL_SCALE_TOP);
    assert!(loud.is_empty(), "wanted none of those rows to lift a full-scale input past +25 dBFS, got {loud:#?}");
}

fn plain(delay: Delay) -> Delay {
    wet_only(Delay { mode: DelayMode::Clean, filter1: Filter { on: false, ..delay.filter1 }, filter2: Filter { on: false, ..delay.filter2 }, time_l_ms: ECHO_MS, time_r_ms: ECHO_MS, ..delay })
}

fn hot_then_quiet() -> Stereo {
    let mut source = fed(Input::Click, HOT, LONG_SECONDS);
    let quiet = fed(Input::Burst, HALF_SCALE, LONG_SECONDS);
    let from = frames(1.0);
    for (side, after) in source.iter_mut().zip(&quiet) {
        let rest = side.len() - from;
        side[from..].copy_from_slice(&after[..rest]);
    }
    source
}

#[test]
fn a_loop_fed_hot_keeps_that_headroom_while_the_input_is_near() {
    let heard = played(&slot(past_full()), &hot_then_quiet());
    let early = peak_of(&heard[0][frames(1.0)..frames(3.0)]).max(peak_of(&heard[1][frames(1.0)..frames(3.0)]));
    assert!(early > LOOP_TOP, "wanted a loop past full, a click at {:+.0} dBFS just fed, free to ring over +7 dBFS in the seconds after, got {:+.2} dBFS", db(HOT), db(early));
}

#[test]
fn a_cap_lifted_by_a_hot_input_comes_back_down_once_it_has_gone() {
    let heard = played(&slot(past_full()), &hot_then_quiet());
    let held = loudest_last_second(&heard);
    assert!(held <= LOOP_TOP, "wanted a loop past full, lifted by a click at {:+.0} dBFS and then fed a quiet burst, back under +7 dBFS {LONG_SECONDS} s on rather than held at the loudest input, got {:+.2} dBFS", db(HOT), db(held));
}

#[test]
fn a_one_off_hot_echo_comes_out_whole() {
    let single = plain(Delay { feedback: 0.0, ..Delay::DEFAULT });
    let heard = played(&slot(single), &fed(Input::Burst, HOT, RUN_SECONDS));
    let peak = loudest(&heard);
    assert!(peak >= HOT * STILL_RINGING, "wanted one echo of a burst at {:+.0} dBFS to come out near that level rather than be held to full scale, got {:+.2} dBFS", db(HOT), db(peak));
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

fn under_any_bound() -> Vec<(String, Delay, Input, f32)> {
    let half = format!("{:+.0} dBFS", db(HALF_SCALE));
    let factory = PRESETS
        .iter()
        .filter(|(name, _)| name.starts_with("Effects/Delay/") && *name != CROSS)
        .map(|(name, _)| (String::from(*name), bank_delay(name)))
        .chain(iter::once((String::from("the default Delay"), Delay::DEFAULT)))
        .flat_map(|(name, delay)| [(format!("{name} on a click at {half}"), delay, Input::Click, HALF_SCALE), (format!("{name} on noise at {half}"), delay, Input::Burst, HALF_SCALE)]);
    let single = plain(Delay { feedback: 0.0, ..Delay::DEFAULT });
    let echoes = [
        (String::from("one echo of a full-scale click"), single, Input::Click, 1.0),
        (String::from("one echo of a full-scale noise burst"), single, Input::Burst, 1.0),
        (format!("one echo of a noise burst at {:+.0} dBFS", db(HOT)), single, Input::Burst, HOT),
        (String::from("the default Delay on a full-scale click"), Delay::DEFAULT, Input::Click, 1.0),
        (format!("the default Delay on a click at {:+.0} dBFS", db(HOT)), Delay::DEFAULT, Input::Click, HOT),
    ];
    factory.chain(echoes).collect()
}

#[test]
fn every_factory_delay_but_cross_and_plain_echoes_render_as_before_any_bound() {
    let cases = under_any_bound();
    let hashes = side_by_side(&cases, |(_, delay, input, level)| fingerprint(&played(&Slot { wet: 1.0, ..slot(*delay) }, &fed(*input, *level, RUN_SECONDS))));
    let changed: Vec<String> = cases
        .iter()
        .zip(hashes)
        .filter(|((label, _, _, _), got)| BEFORE_ANY_BOUND.iter().find(|(listed, _)| listed == label).is_none_or(|(_, wanted)| wanted != got))
        .map(|((label, _, _, _), got)| format!("    (\"{label}\", {got:#018x}),"))
        .collect();
    assert!(changed.is_empty(), "wanted every factory Delay but Cross, Pulse II's held noise included, and plain echoes up to full scale and of a hot input, to render as they did before any bound, got these, as fixture lines:\n{}", changed.join("\n"));
}
