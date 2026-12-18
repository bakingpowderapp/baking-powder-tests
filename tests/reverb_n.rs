use bp::app::App;
use bp::fx::params::{ReverbN, ReverbNTank, Slope};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::{Project, Track};
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::{BLOCK, SAMPLE_RATE, SILENT, call, effect, fixed_ids, peak_of};

const BPM: f64 = 120.0;
const ROW: &str = "tracks/0/rack/1";
const KEYS: [&str; 13] = ["preDelayMs", "sizeTimes", "tank", "decayS", "dampingHz", "lowCutHz", "lowCutSlopeDb", "highCutHz", "highCutSlopeDb", "diffusion", "modDepthMs", "forwardLevel", "reverseLevel"];
const NUMBERS: [(&str, f64); 10] = [("preDelayMs", 20.0), ("sizeTimes", 1.0), ("decayS", 1.8), ("dampingHz", 20_000.0), ("lowCutHz", 20.0), ("highCutHz", 20_000.0), ("diffusion", 0.5), ("modDepthMs", 4.0 / 48.0), ("forwardLevel", 1.0), ("reverseLevel", 0.0)];
const WORDS: [(&str, &str); 3] = [("tank", "plate"), ("lowCutSlopeDb", "12"), ("highCutSlopeDb", "12")];
const CLAMPED: [(&str, f64, f64); 20] = [
    ("preDelayMs", -5.0, 0.0),
    ("preDelayMs", 900.0, 500.0),
    ("sizeTimes", 0.01, 0.1),
    ("sizeTimes", 5.0, 2.0),
    ("decayS", 0.001, 0.03),
    ("decayS", 120.0, 60.0),
    ("dampingHz", 100.0, 1000.0),
    ("dampingHz", 40_000.0, 20_000.0),
    ("lowCutHz", 5.0, 20.0),
    ("lowCutHz", 5000.0, 1000.0),
    ("highCutHz", 100.0, 1000.0),
    ("highCutHz", 40_000.0, 20_000.0),
    ("diffusion", -1.0, 0.0),
    ("diffusion", 0.9, 0.7),
    ("modDepthMs", -1.0, 0.0),
    ("modDepthMs", 5.0, 2.0),
    ("forwardLevel", -0.5, 0.0),
    ("forwardLevel", 1.5, 1.0),
    ("reverseLevel", 2.0, 1.0),
    ("reverseLevel", -1.0, 0.0),
];
const TANKS: [ReverbNTank; 2] = [ReverbNTank::Plate, ReverbNTank::Hall];
const MID_HZ: f64 = 1000.0;
const OCTAVE_Q: f64 = std::f64::consts::SQRT_2;
const THIRD_OCTAVE_Q: f64 = 4.318;
const TWELFTH_OCTAVE_Q: f64 = 17.3;
const EARLY: (f64, f64) = (-5.0, -35.0);
const LATE: (f64, f64) = (-35.0, -65.0);
const DECAY_WITHIN: f64 = 0.05;
const DAMP_WITHIN: f64 = 0.10;
const SETTINGS: [(f64, f64); 5] = [(0.5, 1.0), (2.0, 0.5), (2.0, 1.0), (2.0, 2.0), (4.0, 1.0)];
const SIZES: [f64; 4] = [ReverbN::MIN_SIZE, 0.5, 1.0, ReverbN::MAX_SIZE];
const SIZED_DECAY_S: f64 = 3.0;
const DAMP_HZ: f64 = 2000.0;
const WELL_ABOVE_HZ: f64 = 8000.0;
const DAMPED_DECAY_S: f64 = 2.0;
const SEED: u64 = 0x5E7B_0000_0000_0021;
const LEVELS: [f32; 3] = [0.001, 0.25, 8.0];
const ALIKE: f32 = 1e-5;
const LINEAR_SECONDS: f64 = 2.0;
const BURST_SECONDS: f64 = 0.1;
const DIES_SECONDS: f64 = 3.0;
const SHORT_DECAY_S: f64 = 0.4;
const LATENCY_RATES: [f64; 3] = [44_100.0, 48_000.0, 96_000.0];

type Stereo = [Vec<f32>; 2];

struct Deck {
    effect: Effect,
    slot: Slot,
}

impl Deck {
    fn new(slot: Slot) -> Deck {
        Deck { effect: Effect::new(Kind::ReverbN, SAMPLE_RATE, BLOCK), slot }
    }

    fn play(&mut self, input: &Stereo) -> Stereo {
        let [mut left, mut right] = input.clone();
        let frames_per_beat = SAMPLE_RATE * 60.0 / BPM;
        let mut done = 0;
        while done < left.len() {
            let n = BLOCK.min(left.len() - done);
            let clock = Clock { sample_rate: SAMPLE_RATE, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat }) };
            self.effect.process(&mut left[done..done + n], &mut right[done..done + n], &self.slot, &clock);
            done += n;
        }
        [left, right]
    }
}

fn frames(seconds: f64) -> usize {
    (seconds * SAMPLE_RATE).round() as usize
}

fn slot(reverb: ReverbN) -> Slot {
    Slot { params: Params::ReverbN(reverb), ..Slot::new(Kind::ReverbN) }
}

fn played(reverb: ReverbN, input: &Stereo) -> Stereo {
    Deck::new(slot(reverb)).play(input)
}

fn click(seconds: f64) -> Stereo {
    let mut side = vec![0.0; frames(seconds)];
    side[0] = 1.0;
    [side.clone(), side]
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

fn band(samples: &[f32], hz: f64, q: f64) -> Vec<f64> {
    let w = TAU * hz / SAMPLE_RATE;
    let alpha = w.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    let (b0, b2, a1, a2) = (alpha / a0, -alpha / a0, -2.0 * w.cos() / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    samples
        .iter()
        .map(|&x| {
            let x = f64::from(x);
            let y = b0 * x + b2 * x2 - a1 * y1 - a2 * y2;
            (x2, x1, y2, y1) = (x1, x, y1, y);
            y
        })
        .collect()
}

fn sixty_db_seconds(response: &[f64], (from_db, to_db): (f64, f64)) -> f64 {
    let mut left = vec![0.0; response.len()];
    let mut sum = 0.0;
    for (at, y) in response.iter().enumerate().rev() {
        sum += y * y;
        left[at] = sum;
    }
    let total = left[0];
    let crossing = |db: f64| left.iter().position(|energy| 10.0 * (energy / total).log10() <= db).unwrap_or(response.len());
    let (from, to) = (crossing(from_db), crossing(to_db));
    60.0 / (from_db - to_db) * (to - from) as f64 / SAMPLE_RATE
}

fn decay_in_band(reverb: ReverbN, hz: f64, q: f64, span: (f64, f64)) -> f64 {
    let seconds = reverb.pre_delay_ms / 1000.0 + 2.0 * reverb.decay_s + 0.5;
    let out = played(reverb, &click(seconds));
    sixty_db_seconds(&band(&out[0], hz, q), span)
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
    taken(&mut app, "tracks/0/rack/end", r#"{"kind":"reverb-n"}"#);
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
fn reverb_n_is_the_kind_after_reverb_named_reverb_n() {
    let at = Kind::ALL.iter().position(|kind| *kind == Kind::Reverb).expect("wanted Reverb among the kinds");
    assert_eq!(Kind::ALL.get(at + 1), Some(&Kind::ReverbN), "wanted Reverb N the kind right after Reverb");
    assert_eq!((Kind::ReverbN.label(), Kind::ReverbN.name(), Kind::from_name("reverb-n")), ("Reverb N", "reverb-n", Some(Kind::ReverbN)), "wanted Reverb N labelled Reverb N and named reverb-n");
}

#[test]
fn its_manual_names_every_key_and_none_of_the_old_reverbs_extras() {
    let mut app = opened();
    let reply = call(&mut app, "manual", r#"{"row":"reverb-n"}"#);
    assert!(!reply.failed, "wanted reverb-n's manual, got {}", reply.text);
    let manual = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted reverb-n's manual as JSON, got {}", reply.text));
    let missing: Vec<&str> = KEYS.into_iter().filter(|key| manual.get(key).is_none()).collect();
    assert!(missing.is_empty(), "wanted reverb-n's manual to describe every key, missing {missing:?} in {}", manual.write());
    let extras: Vec<&str> = ["freeze", "shimmer"].into_iter().filter(|key| manual.get(key).is_some()).collect();
    assert!(extras.is_empty(), "wanted no freeze or shimmer on reverb-n, got {extras:?}");
}

#[test]
fn a_reverb_n_added_by_kind_starts_at_wet_1_with_every_key_at_its_default() {
    assert_eq!(Slot::new(Kind::ReverbN).wet, 1.0, "wanted a new Reverb N row at wet 1");
    let mut app = opened();
    assert_eq!(value(&mut app, &format!("{ROW}/kind")).as_str(), Some("reverb-n"), "wanted a reverb-n at {ROW}");
    assert_eq!(value(&mut app, &format!("{ROW}/wet")).as_f64(), Some(1.0), "wanted a reverb-n added by kind at wet 1");
    for (key, wanted) in NUMBERS {
        let got = value(&mut app, &format!("{ROW}/{key}")).as_f64();
        assert!(got.is_some_and(|got| (got - wanted).abs() < 1e-9), "wanted a fresh reverb-n's {key} at {wanted}, got {got:?}");
    }
    for (key, wanted) in WORDS {
        assert_eq!(value(&mut app, &format!("{ROW}/{key}")).as_str(), Some(wanted), "wanted a fresh reverb-n's {key} at {wanted}");
    }
}

#[test]
fn every_written_number_is_kept_within_its_range() {
    let mut app = opened();
    for (key, sent, kept) in CLAMPED {
        taken(&mut app, &format!("{ROW}/{key}"), &sent.to_string());
        assert_eq!(value(&mut app, &format!("{ROW}/{key}")).as_f64(), Some(kept), "wanted {key} written as {sent} kept at {kept}");
    }
    taken(&mut app, &format!("{ROW}/tank"), "\"hall\"");
    assert_eq!(value(&mut app, &format!("{ROW}/tank")).as_str(), Some("hall"), "wanted the tank written as hall kept");
}

#[test]
fn decay_is_the_time_the_mid_band_takes_to_fall_60_db_in_either_tank() {
    let jobs: Vec<(ReverbNTank, f64, f64)> = TANKS.into_iter().flat_map(|tank| SETTINGS.map(|(decay_s, size)| (tank, decay_s, size))).collect();
    let heard = side_by_side(&jobs, |&(tank, decay_s, size)| decay_in_band(ReverbN { tank, decay_s, size, ..ReverbN::DEFAULT }, MID_HZ, OCTAVE_Q, LATE));
    let off: Vec<String> = jobs.iter().zip(&heard).filter(|((_, decay_s, _), got)| (*got / decay_s - 1.0).abs() > DECAY_WITHIN).map(|((tank, decay_s, size), got)| format!("{tank:?} at DECAY {decay_s} s and SIZE {size}: {got:.3} s")).collect();
    assert!(off.is_empty(), "wanted the 1 kHz octave's tail, past its first {} dB, to fall at 60 dB in DECAY, within {:.0}%, got {off:?}", -LATE.0, DECAY_WITHIN * 100.0);
}

#[test]
fn size_leaves_the_decay_time_where_decay_sets_it() {
    let jobs: Vec<(ReverbNTank, f64)> = TANKS.into_iter().flat_map(|tank| SIZES.map(|size| (tank, size))).collect();
    let heard = side_by_side(&jobs, |&(tank, size)| decay_in_band(ReverbN { tank, size, decay_s: SIZED_DECAY_S, ..ReverbN::DEFAULT }, MID_HZ, OCTAVE_Q, LATE));
    for ((tank, size), got) in jobs.iter().zip(heard) {
        assert!((got / SIZED_DECAY_S - 1.0).abs() < DECAY_WITHIN, "wanted {tank:?} at SIZE {size} to keep a {SIZED_DECAY_S} s decay, got {got:.3} s");
    }
}

#[test]
fn damp_halves_the_decay_at_its_frequency_and_shortens_it_above() {
    for tank in TANKS {
        let damped = ReverbN { tank, decay_s: DAMPED_DECAY_S, damping_hz: DAMP_HZ, ..ReverbN::DEFAULT };
        let at = decay_in_band(damped, DAMP_HZ, TWELFTH_OCTAVE_Q, EARLY);
        let half = DAMPED_DECAY_S / 2.0;
        assert!((at / half - 1.0).abs() < DAMP_WITHIN, "wanted {tank:?} with DAMP at {DAMP_HZ} Hz to fall 60 dB at {DAMP_HZ} Hz in half of DECAY, {half} s, got {at:.3} s");
        let above = decay_in_band(damped, WELL_ABOVE_HZ, THIRD_OCTAVE_Q, EARLY);
        assert!(above < at, "wanted {tank:?} to die sooner at {WELL_ABOVE_HZ} Hz than at DAMP, got {above:.3} s against {at:.3} s");
        let open = decay_in_band(ReverbN { damping_hz: ReverbN::MAX_DAMPING_HZ, ..damped }, WELL_ABOVE_HZ, THIRD_OCTAVE_Q, EARLY);
        assert!((open / DAMPED_DECAY_S - 1.0).abs() < DECAY_WITHIN, "wanted {tank:?} with DAMP off at the top to keep DECAY at {WELL_ABOVE_HZ} Hz, got {open:.3} s");
    }
}

#[test]
fn plate_and_hall_are_two_tanks_that_sound_apart() {
    let input = click(1.0);
    let plate = played(ReverbN { tank: ReverbNTank::Plate, ..ReverbN::DEFAULT }, &input);
    let hall = played(ReverbN { tank: ReverbNTank::Hall, ..ReverbN::DEFAULT }, &input);
    assert!(same(&plate, &hall).is_some(), "wanted PLATE and HALL to sound apart");
    for (name, out) in [("PLATE", &plate), ("HALL", &hall)] {
        assert!(peak_of(&out[0]) > 0.01 && peak_of(&out[1]) > 0.01, "wanted {name} to ring on both sides, got peaks {} and {}", peak_of(&out[0]), peak_of(&out[1]));
    }
}

#[test]
fn reverb_n_reports_no_latency_and_plays_the_dry_untouched_at_wet_zero() {
    for rate in LATENCY_RATES {
        for tank in TANKS {
            let reverb = ReverbN { tank, pre_delay_ms: ReverbN::MAX_PRE_DELAY_MS, size: ReverbN::MAX_SIZE, ..ReverbN::DEFAULT };
            assert_eq!(slot(reverb).latency(rate), 0, "wanted Reverb N to report no latency at {rate} Hz with {tank:?}");
        }
    }
    let input = noise(0.5, 0.5, 0.5);
    let input = [input.clone(), input];
    let out = Deck::new(Slot { wet: 0.0, ..slot(ReverbN::DEFAULT) }).play(&input);
    assert_eq!(same(&out, &input), None, "wanted Reverb N at wet 0 to play its input sample for sample, no later");
}

#[test]
fn a_second_play_after_the_tail_dies_sounds_exactly_like_the_first() {
    let reverb = ReverbN { decay_s: SHORT_DECAY_S, ..ReverbN::DEFAULT };
    let input = noise(0.5, DIES_SECONDS, BURST_SECONDS);
    let input = [input.clone(), input];
    let mut deck = Deck::new(slot(reverb));
    let first = deck.play(&input);
    let tail = &first[0][first[0].len() - frames(0.5)..];
    assert!(peak_of(tail) < SILENT, "wanted the tail gone by the end of the first play, got a peak of {}", peak_of(tail));
    deck.effect.restart();
    let second = deck.play(&input);
    assert_eq!(same(&first, &second), None, "wanted the second play, its tail long gone, to sound bit for bit like the first");
}

#[test]
fn reverb_n_treats_every_level_alike() {
    for tank in TANKS {
        let reverb = ReverbN { tank, decay_s: 4.0, damping_hz: 3000.0, low_cut_hz: 200.0, low_cut_slope: Slope::TwentyFour, high_cut_hz: 6000.0, high_cut_slope: Slope::Six, mod_depth_ms: ReverbN::MAX_MOD_DEPTH_MS, ..ReverbN::DEFAULT };
        let unit = noise(1.0, LINEAR_SECONDS, BURST_SECONDS);
        let heard = played(reverb, &[unit.clone(), unit.clone()]);
        let peak = peak_of(&heard[0]).max(peak_of(&heard[1]));
        for level in LEVELS {
            let scaled: Vec<f32> = unit.iter().map(|x| x * level).collect();
            let out = played(reverb, &[scaled.clone(), scaled]);
            let worst = (0..2).flat_map(|side| out[side].iter().zip(&heard[side]).map(|(got, unit)| (got / level - unit).abs())).fold(0.0f32, f32::max);
            assert!(worst < ALIKE * peak, "wanted {tank:?} to play a burst at {level}x as the same sound {level} times over, strayed {worst} against a peak of {peak}");
        }
    }
}
