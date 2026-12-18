use bp::app::App;
use bp::division::Division;
use bp::fx::params::{DelayN, DelayNRouting, Slope};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::{Project, Track};
use std::f64::consts::{PI, TAU};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::{BLOCK, SAMPLE_RATE, SILENT, amplitude, call, effect, fixed_ids, peak_of};

const BPM: f64 = 120.0;
const SLOWEST_BPM: f64 = 20.0;
const FEEDBACK_CEILING: f64 = 0.985;
const FEEDBACK_CURVE: f64 = 0.65;
const MIN_TIME_MS: f64 = 1.0;
const MAX_TIME_MS: f64 = 4000.0;
const LOW_CUT_OFF_HZ: f64 = 20.0;
const HIGH_CUT_OFF_HZ: f64 = 20_000.0;
const ROW: &str = "tracks/0/rack/1";
const KEYS: [&str; 16] = ["leftSync", "leftDivision", "leftTimeMs", "rightSync", "rightDivision", "rightTimeMs", "feedback", "routing", "width", "lowCutHz", "lowCutSlopeDb", "highCutHz", "highCutSlopeDb", "wow", "forwardLevel", "reverseLevel"];
const DEFAULTS: [(&str, &str); 16] = [
    ("leftSync", "true"),
    ("leftDivision", "\"1/4\""),
    ("leftTimeMs", "375"),
    ("rightSync", "true"),
    ("rightDivision", "\"1/4\""),
    ("rightTimeMs", "500"),
    ("feedback", "0.35"),
    ("routing", "\"stereo\""),
    ("width", "1"),
    ("lowCutHz", "80"),
    ("lowCutSlopeDb", "\"6\""),
    ("highCutHz", "16000"),
    ("highCutSlopeDb", "\"6\""),
    ("wow", "0"),
    ("forwardLevel", "1"),
    ("reverseLevel", "0"),
];
const CLAMPED: [(&str, f64, f64); 18] = [
    ("leftTimeMs", 0.25, MIN_TIME_MS),
    ("leftTimeMs", 9000.0, MAX_TIME_MS),
    ("rightTimeMs", 0.0, MIN_TIME_MS),
    ("rightTimeMs", 4500.0, MAX_TIME_MS),
    ("feedback", -0.5, 0.0),
    ("feedback", 1.5, 1.0),
    ("width", -1.0, 0.0),
    ("width", 3.0, 1.0),
    ("wow", 2.0, 1.0),
    ("wow", -2.0, 0.0),
    ("lowCutHz", 5.0, LOW_CUT_OFF_HZ),
    ("lowCutHz", 5000.0, 1000.0),
    ("highCutHz", 200.0, 1000.0),
    ("highCutHz", 40_000.0, HIGH_CUT_OFF_HZ),
    ("forwardLevel", -0.5, 0.0),
    ("forwardLevel", 1.5, 1.0),
    ("reverseLevel", 2.0, 1.0),
    ("reverseLevel", -1.0, 0.0),
];
const SHORTEST_DIVISION: &str = "1/64";
const LONGEST_DIVISION: &str = "1/1";
const IMPULSE_AT: usize = 1000;
const TONE_HZ: f64 = 1000.0;
const BURST_SECONDS: f64 = 0.1;
const PASS_SECONDS: f64 = 0.25;
const EDGE_SECONDS: f64 = 0.01;
const FEEDBACKS: [f64; 4] = [0.1, 0.35, 0.7, 1.0];
const GAIN_WITHIN: f64 = 1e-3;
const CUT_WITHIN: f64 = 0.01;
const CUT_CORNER_HZ: f64 = 500.0;
const BELOW_CUT_HZ: f64 = 250.0;
const HIGH_CORNER_HZ: f64 = 2000.0;
const ABOVE_CUT_HZ: f64 = 4000.0;
const RUNAWAY_PASS_SECONDS: f64 = 0.1;
const RUNAWAY_BURST_SECONDS: f64 = 0.05;
const RUNAWAY_WINDOW_SECONDS: usize = 2;
const RUNAWAY_WINDOWS: usize = 6;
const SEED: u64 = 0xDE1A_7000_0000_0011;
const LEVELS: [f32; 3] = [0.001, 0.25, 8.0];
const ALIKE: f32 = 1e-5;
const LINEAR_SECONDS: f64 = 3.0;
const BURST_LEVEL: f32 = 0.5;
const DIES_SECONDS: f64 = 15.0;
const RINGING_SECONDS: f64 = 1.0;
const WOW: f64 = 0.5;
const LATENCY_RATES: [f64; 3] = [44_100.0, 48_000.0, 96_000.0];

type Stereo = [Vec<f32>; 2];

struct Deck {
    effect: Effect,
    slot: Slot,
    bpm: f64,
}

impl Deck {
    fn new(slot: Slot, bpm: f64) -> Deck {
        Deck { effect: Effect::new(Kind::DelayN, SAMPLE_RATE, BLOCK), slot, bpm }
    }

    fn play(&mut self, input: &Stereo) -> Stereo {
        let [mut left, mut right] = input.clone();
        let frames_per_beat = SAMPLE_RATE * 60.0 / self.bpm;
        let mut done = 0;
        while done < left.len() {
            let n = BLOCK.min(left.len() - done);
            let clock = Clock { sample_rate: SAMPLE_RATE, bpm: self.bpm, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat }) };
            self.effect.process(&mut left[done..done + n], &mut right[done..done + n], &self.slot, &clock);
            done += n;
        }
        [left, right]
    }
}

fn frames(seconds: f64) -> usize {
    (seconds * SAMPLE_RATE).round() as usize
}

fn slot(delay: DelayN) -> Slot {
    Slot { params: Params::DelayN(delay), ..Slot::new(Kind::DelayN) }
}

fn clean(delay: DelayN) -> DelayN {
    DelayN { feedback: 0.0, low_cut_hz: LOW_CUT_OFF_HZ, high_cut_hz: HIGH_CUT_OFF_HZ, wow: 0.0, ..delay }
}

fn free(left_ms: f64, right_ms: f64) -> DelayN {
    DelayN { left_sync: false, left_time_ms: left_ms, right_sync: false, right_time_ms: right_ms, ..DelayN::DEFAULT }
}

fn played(delay: DelayN, input: &Stereo, bpm: f64) -> Stereo {
    Deck::new(slot(delay), bpm).play(input)
}

fn silence(seconds: f64) -> Vec<f32> {
    vec![0.0; frames(seconds)]
}

fn impulse(seconds: f64) -> Vec<f32> {
    let mut side = silence(seconds);
    side[IMPULSE_AT] = 1.0;
    side
}

fn tone_burst(hz: f64, seconds: f64) -> Vec<f32> {
    let burst = frames(BURST_SECONDS);
    (0..frames(seconds)).map(|frame| if frame < burst { (0.5 * (TAU * hz * frame as f64 / SAMPLE_RATE).sin()) as f32 } else { 0.0 }).collect()
}

fn noise(level: f32, seconds: f64, burst: f64) -> Vec<f32> {
    let mut state = SEED;
    let burst = frames(burst);
    (0..frames(seconds))
        .map(|frame| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            if frame < burst { level * ((state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) as f32 } else { 0.0 }
        })
        .collect()
}

fn loudest_at(samples: &[f32]) -> usize {
    samples.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).map_or(0, |(at, _)| at)
}

fn loop_gain(feedback: f64) -> f64 {
    FEEDBACK_CEILING * feedback.powf(FEEDBACK_CURVE)
}

fn echo_level(side: &[f32], pass: usize, hz: f64) -> f64 {
    let start = pass * frames(PASS_SECONDS) + frames(EDGE_SECONDS);
    let end = pass * frames(PASS_SECONDS) + frames(BURST_SECONDS) - frames(EDGE_SECONDS);
    amplitude(&side[start..end], hz)
}

fn warped(hz: f64) -> f64 {
    (PI * hz / SAMPLE_RATE).tan()
}

fn butterworth_high_pass(hz: f64, corner_hz: f64, order: i32) -> f64 {
    let ratio = warped(hz) / warped(corner_hz);
    ratio.powi(order) / (1.0 + ratio.powi(2 * order)).sqrt()
}

fn butterworth_low_pass(hz: f64, corner_hz: f64, order: i32) -> f64 {
    let ratio = warped(hz) / warped(corner_hz);
    1.0 / (1.0 + ratio.powi(2 * order)).sqrt()
}

fn energy(samples: &[f32]) -> f64 {
    samples.iter().map(|x| f64::from(*x).powi(2)).sum()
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

fn same(a: &Stereo, b: &Stereo) -> Option<(usize, usize)> {
    (0..2).find_map(|side| a[side].iter().zip(&b[side]).position(|(x, y)| x.to_bits() != y.to_bits()).map(|frame| (side, frame)))
}

fn opened() -> App {
    let mut project = Project::new();
    project.tracks = vec![Track { name: String::from("one"), rack: vec![effect(Kind::Utility)], ..Track::audio() }];
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    taken(&mut app, "tracks/0/rack/end", r#"{"kind":"delay-n"}"#);
    app
}

fn write(app: &mut App, path: &str, value: &str) -> Reply {
    call(app, "write", &format!(r#"{{"path":"{path}","value":{value}}}"#))
}

fn taken(app: &mut App, path: &str, value: &str) -> String {
    let reply = write(app, path, value);
    assert!(!reply.failed, "wanted {value} written at {path}, got {}", reply.text);
    reply.text
}

fn value(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    let read = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text));
    match read.get("stored").and_then(Json::as_bool) {
        Some(false) => read.get("default").cloned().unwrap_or_else(|| panic!("wanted {path}'s default named, got {}", reply.text)),
        _ => read,
    }
}

#[test]
fn delay_n_is_the_kind_after_delay_named_delay_n() {
    let at = Kind::ALL.iter().position(|kind| *kind == Kind::Delay).expect("wanted Delay among the kinds");
    assert_eq!(Kind::ALL.get(at + 1), Some(&Kind::DelayN), "wanted Delay N the kind right after Delay");
    assert_eq!((Kind::DelayN.label(), Kind::DelayN.name(), Kind::from_name("delay-n")), ("Delay N", "delay-n", Some(Kind::DelayN)), "wanted Delay N labelled Delay N and named delay-n");
}

#[test]
fn its_manual_names_every_key() {
    let mut app = opened();
    let reply = call(&mut app, "manual", r#"{"row":"delay-n"}"#);
    assert!(!reply.failed, "wanted delay-n's manual, got {}", reply.text);
    let manual = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted delay-n's manual as JSON, got {}", reply.text));
    let missing: Vec<&str> = KEYS.into_iter().filter(|key| manual.get(key).is_none()).collect();
    assert!(missing.is_empty(), "wanted delay-n's manual to describe every key, missing {missing:?} in {}", manual.write());
}

#[test]
fn a_delay_n_added_by_kind_reads_every_key_at_its_default() {
    let mut app = opened();
    assert_eq!(value(&mut app, &format!("{ROW}/kind")).as_str(), Some("delay-n"), "wanted a delay-n at {ROW}");
    assert_eq!(value(&mut app, &format!("{ROW}/wet")).as_f64(), Some(1.0), "wanted a fresh delay-n at wet 1");
    for (key, wanted) in DEFAULTS {
        let got = value(&mut app, &format!("{ROW}/{key}")).write_at(0);
        assert_eq!(got, wanted, "wanted a fresh delay-n's {key} at {wanted}");
    }
}

#[test]
fn every_written_number_is_kept_within_its_range() {
    let mut app = opened();
    for (key, sent, kept) in CLAMPED {
        taken(&mut app, &format!("{ROW}/{key}"), &sent.to_string());
        assert_eq!(value(&mut app, &format!("{ROW}/{key}")).as_f64(), Some(kept), "wanted {key} written as {sent} kept at {kept}");
    }
}

#[test]
fn each_time_runs_from_1_to_4000_ms_or_a_division_from_1_1_down_to_1_64() {
    for (band, name) in [("DELAY N", "L TIME"), ("DELAY N", "R TIME")] {
        for (travel, wanted) in [(0.0, MIN_TIME_MS), (1.0, MAX_TIME_MS)] {
            let mut params = Params::DelayN(DelayN::DEFAULT);
            assert!(params.set_travel(band, name, travel), "wanted {name} among Delay N's knobs");
            let Params::DelayN(delay) = params else { panic!("wanted Delay N's params") };
            let got = if name == "L TIME" { delay.left_time_ms } else { delay.right_time_ms };
            assert!((got - wanted).abs() < 1e-9, "wanted {name} at travel {travel} to hold {wanted} ms, got {got}");
        }
    }
    let longest = Division::ALL.iter().position(|division| division.name() == LONGEST_DIVISION).expect("wanted the 1/1 division");
    let offered: Vec<&str> = Division::ALL[longest..].iter().map(|division| division.name()).collect();
    assert_eq!(offered.last(), Some(&SHORTEST_DIVISION), "wanted the divisions to end at {SHORTEST_DIVISION}");
    for name in ["L DIVISION", "R DIVISION"] {
        let words = Params::DelayN(DelayN::DEFAULT).steps("DELAY N", name).to_vec();
        assert_eq!(words, offered, "wanted {name} to offer the divisions from {LONGEST_DIVISION} down to {SHORTEST_DIVISION}");
    }
    let mut app = opened();
    for key in ["leftDivision", "rightDivision"] {
        for division in [LONGEST_DIVISION, SHORTEST_DIVISION] {
            taken(&mut app, &format!("{ROW}/{key}"), &format!("\"{division}\""));
            assert_eq!(value(&mut app, &format!("{ROW}/{key}")).as_str(), Some(division), "wanted {key} written as {division} kept");
        }
    }
}

#[test]
fn an_echo_lands_exactly_at_the_set_time() {
    let cases: [(&str, DelayN, f64, f64, f64); 5] = [
        ("free at 250 and 333 ms", free(250.0, 333.0), BPM, 250.0, 333.0),
        ("free at 1 and 4000 ms", free(MIN_TIME_MS, MAX_TIME_MS), BPM, MIN_TIME_MS, MAX_TIME_MS),
        ("synced to 1/4 and 1/8 at 120 bpm", DelayN { right_division: Division::Eighth, ..DelayN::DEFAULT }, BPM, 500.0, 250.0),
        ("synced to 1/64 at 120 bpm", DelayN { left_division: Division::SixtyFourth, right_division: Division::SixtyFourth, ..DelayN::DEFAULT }, BPM, 31.25, 31.25),
        ("synced to 1/1 at the 20 bpm floor", DelayN { left_division: Division::Bar, right_division: Division::Bar, ..DelayN::DEFAULT }, SLOWEST_BPM, 12_000.0, 12_000.0),
    ];
    for (what, delay, bpm, left_ms, right_ms) in cases {
        let seconds = left_ms.max(right_ms) / 1000.0 + 0.1;
        let out = played(clean(delay), &[impulse(seconds), impulse(seconds)], bpm);
        for (side, ms) in [(0, left_ms), (1, right_ms)] {
            let wanted = IMPULSE_AT + frames(ms / 1000.0);
            let got = loudest_at(&out[side]);
            assert_eq!(got, wanted, "{what}: wanted the {} echo of an impulse at frame {IMPULSE_AT} to land {ms} ms later, at frame {wanted}, got its loudest sample at frame {got}", ["left", "right"][side]);
        }
    }
}

#[test]
fn each_pass_of_the_loop_gains_0_985_times_feedback_to_the_0_65() {
    for feedback in FEEDBACKS {
        let delay = DelayN { feedback, ..clean(free(PASS_SECONDS * 1000.0, PASS_SECONDS * 1000.0)) };
        let input = tone_burst(TONE_HZ, 5.0 * PASS_SECONDS);
        let out = played(delay, &[input.clone(), input], BPM);
        let wanted = loop_gain(feedback);
        for pass in 1..4 {
            let gained = echo_level(&out[0], pass + 1, TONE_HZ) / echo_level(&out[0], pass, TONE_HZ);
            assert!((gained / wanted - 1.0).abs() < GAIN_WITHIN, "wanted echo {} at FEEDBACK {feedback} to be 0.985 x {feedback}^0.65 = {wanted:.5} of echo {pass}, got {gained:.5}", pass + 1);
        }
    }
}

#[test]
fn full_feedback_never_grows_in_any_routing_cut_or_wow() {
    let cuts: [(f64, Slope, f64, Slope); 4] = [
        (LOW_CUT_OFF_HZ, Slope::Twelve, HIGH_CUT_OFF_HZ, Slope::Twelve),
        (1000.0, Slope::TwentyFour, 1000.0, Slope::TwentyFour),
        (200.0, Slope::Six, 8000.0, Slope::Six),
        (80.0, Slope::Twelve, 16_000.0, Slope::Twelve),
    ];
    let mut jobs = Vec::new();
    for routing in [DelayNRouting::Stereo, DelayNRouting::PingPong] {
        for (low_cut_hz, low_cut_slope, high_cut_hz, high_cut_slope) in cuts {
            for wow in [0.0, 1.0] {
                let ms = RUNAWAY_PASS_SECONDS * 1000.0;
                jobs.push(DelayN { feedback: 1.0, routing, low_cut_hz, low_cut_slope, high_cut_hz, high_cut_slope, wow, ..free(ms, ms) });
            }
        }
    }
    let grown = side_by_side(&jobs, |delay| {
        let burst = noise(1.0, (RUNAWAY_WINDOWS * RUNAWAY_WINDOW_SECONDS) as f64, RUNAWAY_BURST_SECONDS);
        let out = played(*delay, &[burst.clone(), burst], BPM);
        let window = frames(RUNAWAY_WINDOW_SECONDS as f64);
        let energies: Vec<f64> = (0..RUNAWAY_WINDOWS).map(|at| energy(&out[0][at * window..(at + 1) * window]) + energy(&out[1][at * window..(at + 1) * window])).collect();
        let finite = out.iter().all(|side| peak_of(side).is_finite());
        let growing = energies.windows(2).position(|pair| !(pair[1] < pair[0]));
        (!finite || growing.is_some()).then(|| format!("{delay:?}: energy by {RUNAWAY_WINDOW_SECONDS} s {energies:?}"))
    });
    let grown: Vec<String> = grown.into_iter().flatten().collect();
    assert!(grown.is_empty(), "wanted every {RUNAWAY_WINDOW_SECONDS} s of a full-feedback tail quieter than the {RUNAWAY_WINDOW_SECONDS} s before, got {grown:#?}");
}

#[test]
fn stereo_keeps_each_side_on_its_own_line() {
    let delay = clean(free(250.0, 333.0));
    let seconds = 0.5;
    let left_only = played(delay, &[impulse(seconds), silence(seconds)], BPM);
    let right_only = played(delay, &[silence(seconds), impulse(seconds)], BPM);
    assert!(peak_of(&left_only[1]) < SILENT, "wanted nothing on the right from an impulse on the left in STEREO, got a peak of {}", peak_of(&left_only[1]));
    assert!(peak_of(&right_only[0]) < SILENT, "wanted nothing on the left from an impulse on the right in STEREO, got a peak of {}", peak_of(&right_only[0]));
    assert_eq!((loudest_at(&left_only[0]), loudest_at(&right_only[1])), (IMPULSE_AT + frames(0.25), IMPULSE_AT + frames(0.333)), "wanted each side to echo at its own time");
}

#[test]
fn pingpong_folds_the_input_into_the_left_line_and_bounces_each_echo_right_then_left() {
    let (left_ms, right_ms) = (250.0, 400.0);
    let (left, right) = (frames(left_ms / 1000.0), frames(right_ms / 1000.0));
    let feedback = 0.5;
    let delay = DelayN { feedback, routing: DelayNRouting::PingPong, ..clean(free(left_ms, right_ms)) };
    let seconds = 2.0 * (left_ms + right_ms) / 1000.0 + 0.1;
    let input = tone_burst(TONE_HZ, seconds);
    let from_left = played(delay, &[input.clone(), silence(seconds)], BPM);
    let from_right = played(delay, &[silence(seconds), input.clone()], BPM);
    let window = |side: &[f32], at: usize| amplitude(&side[at + frames(EDGE_SECONDS)..at + frames(BURST_SECONDS) - frames(EDGE_SECONDS)], TONE_HZ);
    let lands = [(0, left), (1, left + right), (0, 2 * left + right), (1, 2 * left + 2 * right)];
    let gain = loop_gain(feedback);
    let wanted = [0.25, 0.25, 0.25 * gain, 0.25 * gain];
    for (out, from) in [(&from_left, "left"), (&from_right, "right")] {
        for ((side, at), level) in lands.into_iter().zip(wanted) {
            let got = window(&out[side], at);
            assert!((got / level - 1.0).abs() < CUT_WITHIN, "wanted a burst on the {from} folded into the left line to echo on the {} at {} ms at {level:.4}, got {got:.4}", ["left", "right"][side], at as f64 * 1000.0 / SAMPLE_RATE);
        }
        let before = &out[1][..left];
        assert!(peak_of(before) < SILENT, "wanted the right silent until the first echo crosses from the left, got {}", peak_of(before));
        let between = &out[0][left + frames(BURST_SECONDS) + frames(EDGE_SECONDS)..2 * left + right - frames(EDGE_SECONDS)];
        assert!(peak_of(between) < SILENT, "wanted the left silent while the echo sits on the right, got {}", peak_of(between));
    }
}

#[test]
fn width_zero_sets_the_echoes_in_mono_and_leaves_the_dry_as_it_is() {
    let delay = clean(free(250.0, 250.0));
    let seconds = 0.5;
    let half = |width: f64| Slot { wet: 0.5, ..slot(DelayN { width, ..delay }) };
    let input = [impulse(seconds), silence(seconds)];
    let mono = Deck::new(half(0.0), BPM).play(&input);
    let wide = Deck::new(half(1.0), BPM).play(&input);
    let echo = IMPULSE_AT + frames(0.25);
    let dry = 0..frames(0.25) - 64;
    assert!(mono[0][dry.clone()] == wide[0][dry.clone()] && mono[1][dry.clone()] == wide[1][dry.clone()], "wanted the dry the same at WIDTH 0 as at full width");
    assert!(mono[0][IMPULSE_AT] > 0.0 && mono[1][IMPULSE_AT] == 0.0, "wanted the dry impulse left on the left alone at WIDTH 0, got {} and {}", mono[0][IMPULSE_AT], mono[1][IMPULSE_AT]);
    let after = echo - 64..mono[0].len();
    let apart = mono[0][after.clone()].iter().zip(&mono[1][after.clone()]).position(|(l, r)| l.to_bits() != r.to_bits());
    assert!(apart.is_none(), "wanted the echo the same on both sides at WIDTH 0, they part at frame {:?}", apart.map(|at| at + after.start));
    assert!(peak_of(&mono[1][after.clone()]) > 0.1, "wanted the echo heard on the right at WIDTH 0, got a peak of {}", peak_of(&mono[1][after.clone()]));
    assert!(peak_of(&wide[1][after]) < SILENT, "wanted a left echo kept on the left at full width");
}

#[test]
fn the_cuts_sit_inside_the_loop_so_every_repeat_is_cut_again() {
    let feedback = 0.8;
    let gain = loop_gain(feedback);
    let ms = PASS_SECONDS * 1000.0;
    let cases: [(&str, DelayN, f64, f64); 4] = [
        ("LOW CUT at 500 Hz, 12 dB", DelayN { low_cut_hz: CUT_CORNER_HZ, low_cut_slope: Slope::Twelve, ..clean(free(ms, ms)) }, BELOW_CUT_HZ, butterworth_high_pass(BELOW_CUT_HZ, CUT_CORNER_HZ, 2)),
        ("LOW CUT at 500 Hz, 6 dB", DelayN { low_cut_hz: CUT_CORNER_HZ, low_cut_slope: Slope::Six, ..clean(free(ms, ms)) }, BELOW_CUT_HZ, butterworth_high_pass(BELOW_CUT_HZ, CUT_CORNER_HZ, 1)),
        ("HIGH CUT at 2 kHz, 12 dB", DelayN { high_cut_hz: HIGH_CORNER_HZ, high_cut_slope: Slope::Twelve, ..clean(free(ms, ms)) }, ABOVE_CUT_HZ, butterworth_low_pass(ABOVE_CUT_HZ, HIGH_CORNER_HZ, 2)),
        ("HIGH CUT at 2 kHz, 24 dB", DelayN { high_cut_hz: HIGH_CORNER_HZ, high_cut_slope: Slope::TwentyFour, ..clean(free(ms, ms)) }, ABOVE_CUT_HZ, butterworth_low_pass(ABOVE_CUT_HZ, HIGH_CORNER_HZ, 4)),
    ];
    for (what, delay, hz, cut) in cases {
        let input = tone_burst(hz, 4.0 * PASS_SECONDS);
        let out = played(DelayN { feedback, ..delay }, &[input.clone(), input], BPM);
        for pass in 1..4 {
            let wanted = gain.powi(pass as i32 - 1) * cut.powi(pass as i32) * 0.5;
            let got = echo_level(&out[0], pass, hz);
            assert!((got / wanted - 1.0).abs() < CUT_WITHIN, "{what}: wanted echo {pass} of a {hz} Hz tone cut {pass} times, {wanted:.5}, got {got:.5}");
        }
    }
}

#[test]
fn delay_n_reports_no_latency_at_any_setting() {
    let settings = [DelayN::DEFAULT, DelayN { routing: DelayNRouting::PingPong, wow: 1.0, feedback: 1.0, ..DelayN::DEFAULT }, free(MAX_TIME_MS, MIN_TIME_MS)];
    for rate in LATENCY_RATES {
        for delay in settings {
            assert_eq!(slot(delay).latency(rate), 0, "wanted Delay N to report no latency at {rate} Hz with {delay:?}");
        }
    }
}

#[test]
fn a_second_play_after_the_echoes_die_sounds_exactly_like_the_first() {
    let delay = DelayN { wow: WOW, ..DelayN::DEFAULT };
    let input = tone_burst(TONE_HZ, DIES_SECONDS);
    let input = [input.clone(), input];
    let mut deck = Deck::new(slot(delay), BPM);
    let first = deck.play(&input);
    let tail = &first[0][first[0].len() - frames(1.0)..];
    assert!(peak_of(tail) < SILENT, "wanted the echoes gone by the end of the first play, got a peak of {}", peak_of(tail));
    deck.effect.restart();
    let second = deck.play(&input);
    assert_eq!(same(&first, &second), None, "wanted the second play, its echoes long gone, to sound bit for bit like the first");
}

#[test]
fn a_play_while_echoes_still_ring_carries_them_on() {
    let input = tone_burst(TONE_HZ, RINGING_SECONDS);
    let mut deck = Deck::new(slot(DelayN::DEFAULT), BPM);
    deck.play(&[input.clone(), input]);
    deck.effect.restart();
    let after = deck.play(&[silence(RINGING_SECONDS), silence(RINGING_SECONDS)]);
    assert!(peak_of(&after[0]) > BURST_LEVEL * 0.01, "wanted echoes still to come carried into the next play, got a peak of {}", peak_of(&after[0]));
}

#[test]
fn delay_n_treats_every_level_alike() {
    let delay = DelayN { feedback: 1.0, routing: DelayNRouting::PingPong, wow: 1.0, low_cut_hz: 300.0, low_cut_slope: Slope::TwentyFour, high_cut_hz: 3000.0, high_cut_slope: Slope::TwentyFour, ..free(120.0, 170.0) };
    let unit = noise(1.0, LINEAR_SECONDS, 0.2);
    let heard = played(delay, &[unit.clone(), unit.clone()], BPM);
    let peak = peak_of(&heard[0]).max(peak_of(&heard[1]));
    for level in LEVELS {
        let scaled: Vec<f32> = unit.iter().map(|x| x * level).collect();
        let out = played(delay, &[scaled.clone(), scaled], BPM);
        let worst = (0..2).flat_map(|side| out[side].iter().zip(&heard[side]).map(|(got, unit)| (got / level - unit).abs())).fold(0.0f32, f32::max);
        assert!(worst < ALIKE * peak, "wanted Delay N to play a burst at {level}x as the same sound {level} times over, strayed {worst} against a peak of {peak}");
    }
}
