use bp::fx::params::bands::{Band, Bands};
use bp::fx::params::{FlangerMode, FlangerShape, FlangerStage, FreakSlope, RATE_MAX_HZ, RATE_MIN_HZ};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json;
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::{SILENT, banded, peak_of};

type Stereo = [Vec<f32>; 2];

const FULL_SCALE_TOP: f32 = 17.783;
const PLUS_18_DBFS: f32 = 7.943;
const RATES: [f64; 2] = [44_100.0, 48_000.0];
const RATE: f64 = 48_000.0;
const BPM: f64 = 120.0;
const BLOCK: usize = 256;
const MAX_FRAMES: usize = 1024;
const PEAKS: [bool; 2] = [false, true];
const FEEDBACKS: [f64; 2] = [1.0, -1.0];
const LOW_CUTS: [f64; 2] = [FlangerStage::MIN_LOW_CUT_HZ, FlangerStage::MAX_LOW_CUT_HZ];
const HIGH_CUTS: [f64; 2] = [FlangerStage::MIN_HIGH_CUT_HZ, FlangerStage::MAX_HIGH_CUT_HZ];
const STILL_CENTERS_MS: [f64; 3] = [0.1, 3.0, 15.0];
const SWEPT_CENTERS_MS: [f64; 2] = [3.0, 15.0];
const SWEEP_RATES: [f64; 2] = [RATE_MIN_HZ, RATE_MAX_HZ];
const MIN_COMB: f64 = 1.5;
const PROBE_LEVEL: f32 = 1e-3;
const PROBE_SECONDS: f64 = 5.0;
const FFT_SIZE: usize = 1 << 18;
const LOW_HZ: f64 = 20.0;
const HIGH_HZ: f64 = 20_000.0;
const REFINE_STEPS: usize = 32;
const HOLD_SECONDS: f64 = 4.0;
const PLAY_SECONDS: f64 = 2.0;
const FOUND_SECONDS: f64 = 4.0;
const SILENT_SECONDS: f64 = 3.0;
const BURST_SECONDS: f64 = 0.25;
const TAIL_SECONDS: usize = 6;
const DIES_DB: f32 = 6.0;
const QUIET: f32 = 0.031_6;
const QUIET_RING_DB: f32 = 30.0;
const PLAIN_HZ: f64 = 997.0;
const RANDOM_ROWS: usize = 96;
const SEED: u64 = 0xF1A9_6E50_0000_0017;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
const FOUND_AT_PLUS_29: &str = r#"{ "kind": "flanger", "bandCount": 4, "crossoversHz": [264.667000969, 3526.65682914, 18385.3743965], "crossoverSlope": "30", "bands": [ { "on": false, "solo": true, "flanger": { "mode": "standard", "sync": false, "division": "8/1.", "rateHz": 0.273447116707, "depth": 1, "centerMs": 15, "spread": 1, "startPhase": 1, "feedback": 1, "feedbackLowCutHz": 56.2811067815, "feedbackHighCutHz": 1210.9366811, "dry": 1 } }, { "flanger": { "mode": "tape", "peakPolarity": true, "sync": false, "division": "2/3", "rateHz": 12.6910902769, "depth": 1, "centerMs": 15, "spread": 1, "startPhase": 1, "feedback": 1, "feedbackLowCutHz": 77.2190652592, "feedbackHighCutHz": 12913.8918177, "dry": 1 } }, { "solo": true, "mute": true, "flanger": { "mode": "thru-zero", "shape": "triangle", "sync": false, "division": "1/1", "rateHz": 25.0733380415, "depth": 1, "centerMs": 15, "spread": 1, "startPhase": 1, "feedback": 1, "feedbackLowCutHz": 30.531609867, "feedbackHighCutHz": 14437.6372876, "dry": 1 } }, { "on": false, "solo": true, "flanger": { "mode": "thru-zero", "sync": false, "division": "1/8.", "rateHz": 21.2257496204, "depth": 1, "centerMs": 15, "spread": 1, "startPhase": 1, "feedback": 1, "feedbackLowCutHz": 411.313656041, "feedbackHighCutHz": 2417.00406031, "dry": 1 } } ] }"#;

const RENDERED_BEFORE_THE_CAP: [(&str, u64); 0] = [];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Feed {
    Noise,
    Clicks { comb: f64, flip: bool },
    Square { comb: f64, flip: bool },
    Sweep,
    Tone { hz: f64, level: f32 },
    Click,
    Burst,
    Silence,
}

struct Case {
    label: String,
    slot: Slot,
    feed: Feed,
    seconds: f64,
    rate: f64,
}

impl Case {
    fn heard(&self) -> Stereo {
        played(&self.slot, &fed(self.feed, self.seconds, self.rate), self.rate)
    }
}

struct Dice(u64);

impl Dice {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn signed(&mut self) -> f64 {
        2.0 * self.unit() - 1.0
    }

    fn chance(&mut self, odds: f64) -> bool {
        self.unit() < odds
    }

    fn between(&mut self, lo: f64, hi: f64) -> f64 {
        lo * (hi / lo).powf(self.unit())
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[((self.unit() * from.len() as f64) as usize).min(from.len() - 1)]
    }
}

#[derive(Clone, Copy, Debug)]
struct Setting {
    mode: FlangerMode,
    peak: bool,
    shape: FlangerShape,
    feedback: f64,
    low_cut_hz: f64,
    high_cut_hz: f64,
    depth: f64,
    rate_hz: f64,
    center_ms: f64,
}

impl Setting {
    fn stage(self) -> FlangerStage {
        FlangerStage {
            mode: self.mode,
            peak: self.peak,
            shape: self.shape,
            rate_hz: self.rate_hz,
            depth: self.depth,
            center_ms: self.center_ms,
            feedback: self.feedback,
            feedback_low_cut_hz: self.low_cut_hz,
            feedback_high_cut_hz: self.high_cut_hz,
            dry: 1.0,
            ..FlangerStage::DEFAULT
        }
    }

    fn slot(self) -> Slot {
        one(self.stage())
    }

    fn feeds(self, rate: f64) -> [Feed; 4] {
        let (comb, flip) = (comb(self.center_ms, rate), self.feedback < 0.0);
        [Feed::Noise, Feed::Clicks { comb, flip }, Feed::Square { comb, flip }, Feed::Sweep]
    }
}

fn one(stage: FlangerStage) -> Slot {
    let mut bands = Bands { band_count: 1, ..Bands::DEFAULT };
    bands.bands[0] = Band { stage, ..Band::DEFAULT };
    Slot { wet: 1.0, ..banded(bands) }
}

fn comb(center_ms: f64, rate: f64) -> f64 {
    (center_ms * 0.001 * rate).max(MIN_COMB)
}

fn still() -> Vec<Setting> {
    let mut out = Vec::new();
    for mode in FlangerMode::ALL.iter().copied() {
        for peak in PEAKS {
            for feedback in FEEDBACKS {
                for low_cut_hz in LOW_CUTS {
                    for high_cut_hz in HIGH_CUTS {
                        for center_ms in STILL_CENTERS_MS {
                            out.push(Setting { mode, peak, shape: FlangerShape::Smoothed, feedback, low_cut_hz, high_cut_hz, depth: 0.0, rate_hz: RATE_MIN_HZ, center_ms });
                        }
                    }
                }
            }
        }
    }
    out
}

fn swept(shapes: &[FlangerShape]) -> Vec<Setting> {
    let mut out = Vec::new();
    for mode in FlangerMode::ALL.iter().copied() {
        for peak in PEAKS {
            for shape in shapes.iter().copied() {
                for feedback in FEEDBACKS {
                    for low_cut_hz in LOW_CUTS {
                        for high_cut_hz in HIGH_CUTS {
                            for rate_hz in SWEEP_RATES {
                                for center_ms in SWEPT_CENTERS_MS {
                                    out.push(Setting { mode, peak, shape, feedback, low_cut_hz, high_cut_hz, depth: 1.0, rate_hz, center_ms });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

fn frames(seconds: f64, rate: f64) -> usize {
    (seconds * rate).round() as usize
}

fn mono(samples: Vec<f32>) -> Stereo {
    [samples.clone(), samples]
}

fn fed(feed: Feed, seconds: f64, rate: f64) -> Stereo {
    let length = frames(seconds, rate);
    let mut dice = Dice(SEED);
    match feed {
        Feed::Noise => [(0..length).map(|_| dice.signed() as f32).collect(), (0..length).map(|_| dice.signed() as f32).collect()],
        Feed::Burst => {
            let gone = frames(BURST_SECONDS, rate);
            [(0..length).map(|frame| if frame < gone { dice.signed() as f32 } else { 0.0 }).collect(), (0..length).map(|frame| if frame < gone { dice.signed() as f32 } else { 0.0 }).collect()]
        }
        Feed::Clicks { comb, flip } => {
            let every = comb.round().max(1.0) as usize;
            mono((0..length).map(|frame| if frame % every != 0 { 0.0 } else if flip && (frame / every) % 2 == 1 { -1.0 } else { 1.0 }).collect())
        }
        Feed::Square { comb, flip } => {
            let period = if flip { 2.0 * comb } else { comb };
            mono((0..length).map(|frame| if (frame as f64 % period) < 0.5 * period { 1.0 } else { -1.0 }).collect())
        }
        Feed::Sweep => {
            let climb = (HIGH_HZ / LOW_HZ).ln() / seconds;
            let mut phase = 0.0;
            mono(
                (0..length)
                    .map(|frame| {
                        phase += LOW_HZ * (climb * frame as f64 / rate).exp() / rate;
                        (TAU * phase).sin() as f32
                    })
                    .collect(),
            )
        }
        Feed::Tone { hz, level } => mono((0..length).map(|frame| level * (TAU * hz * frame as f64 / rate).sin() as f32).collect()),
        Feed::Click => mono((0..length).map(|frame| if frame == 0 { 1.0 } else { 0.0 }).collect()),
        Feed::Silence => mono(vec![0.0; length]),
    }
}

fn played(slot: &Slot, input: &Stereo, rate: f64) -> Stereo {
    let mut effect = Effect::new(Kind::Flanger, rate, MAX_FRAMES);
    let [mut left, mut right] = input.clone();
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        let clock = Clock { sample_rate: rate, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: rate * 60.0 / BPM }) };
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock);
        done += n;
    }
    [left, right]
}

fn loudest(heard: &Stereo) -> f32 {
    if heard.iter().flatten().any(|x| !x.is_finite()) { f32::INFINITY } else { peak_of(&heard[0]).max(peak_of(&heard[1])) }
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / samples.len().max(1) as f64).sqrt() as f32
}

fn db(level: f32) -> f32 {
    20.0 * level.max(1e-12).log10()
}

fn spectrum(samples: &[f32]) -> Vec<f64> {
    let mut re: Vec<f64> = samples.iter().map(|x| f64::from(*x)).chain(iter::repeat(0.0)).take(FFT_SIZE).collect();
    let mut im = vec![0.0; FFT_SIZE];
    let bits = FFT_SIZE.trailing_zeros();
    for i in 0..FFT_SIZE {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= FFT_SIZE {
        let half = size / 2;
        let (w_re, w_im) = ((TAU / size as f64).cos(), -(TAU / size as f64).sin());
        for start in (0..FFT_SIZE).step_by(size) {
            let (mut t_re, mut t_im) = (1.0, 0.0);
            for k in start..start + half {
                let (u_re, u_im) = (re[k + half] * t_re - im[k + half] * t_im, re[k + half] * t_im + im[k + half] * t_re);
                (re[k + half], im[k + half]) = (re[k] - u_re, im[k] - u_im);
                (re[k], im[k]) = (re[k] + u_re, im[k] + u_im);
                (t_re, t_im) = (t_re * w_re - t_im * w_im, t_re * w_im + t_im * w_re);
            }
        }
        size *= 2;
    }
    re.iter().zip(&im).take(FFT_SIZE / 2).map(|(r, i)| r.hypot(*i)).collect()
}

fn heard_at(samples: &[f32], hz: f64, rate: f64) -> f64 {
    let (step_re, step_im) = ((TAU * hz / rate).cos(), -(TAU * hz / rate).sin());
    let (mut re, mut im, mut sum_re, mut sum_im) = (1.0, 0.0, 0.0, 0.0);
    for x in samples {
        sum_re += f64::from(*x) * re;
        sum_im += f64::from(*x) * im;
        (re, im) = (re * step_re - im * step_im, re * step_im + im * step_re);
    }
    sum_re.hypot(sum_im)
}

fn ringing_hz(slot: &Slot, rate: f64) -> f64 {
    let mut probe = vec![0.0f32; frames(PROBE_SECONDS, rate)];
    probe[0] = PROBE_LEVEL;
    let heard = played(slot, &mono(probe), rate);
    let bin = rate / FFT_SIZE as f64;
    let levels = spectrum(&heard[0]);
    let lo = (LOW_HZ / bin).ceil() as usize;
    let hi = ((HIGH_HZ.min(0.5 * rate) / bin) as usize).min(levels.len() - 1);
    let top = (lo..=hi).max_by(|a, b| levels[*a].total_cmp(&levels[*b])).unwrap_or(lo);
    let golden = 0.5 * (5f64.sqrt() - 1.0);
    let (mut a, mut b) = ((top as f64 - 1.0) * bin, (top as f64 + 1.0) * bin);
    for _ in 0..REFINE_STEPS {
        let (c, d) = (b - golden * (b - a), a + golden * (b - a));
        if heard_at(&heard[0], c, rate) > heard_at(&heard[0], d, rate) { b = d } else { a = c }
    }
    0.5 * (a + b)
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

fn side_by_side<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let workers = thread::available_parallelism().map_or(1, NonZeroUsize::get).min(jobs.len()).max(1);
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

fn over(cases: &[Case]) -> Vec<String> {
    let peaks = side_by_side(cases, |case| loudest(&case.heard()));
    cases.iter().zip(peaks).filter(|(_, peak)| !(*peak <= FULL_SCALE_TOP)).map(|(case, peak)| format!("{}: {:+.1} dBFS", case.label, db(peak))).collect()
}

fn on_every_feed(settings: &[Setting], rate: f64, seconds: f64) -> Vec<Case> {
    settings.iter().flat_map(|setting| setting.feeds(rate).map(|feed| Case { label: format!("{setting:?} on full-scale {feed:?} at {rate} Hz"), slot: setting.slot(), feed, seconds, rate })).collect()
}

fn written(slot: &Slot) -> String {
    slot.to_json().write().split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn a_held_full_scale_tone_on_the_combs_loudest_peak_stays_under_plus_25_dbfs_in_every_mode() {
    let settings: Vec<(Setting, f64)> = still().into_iter().flat_map(|setting| RATES.map(|rate| (setting, rate))).collect();
    let held = side_by_side(&settings, |(setting, rate)| {
        let slot = setting.slot();
        let hz = ringing_hz(&slot, *rate);
        (hz, loudest(&played(&slot, &fed(Feed::Tone { hz, level: 1.0 }, HOLD_SECONDS, *rate), *rate)))
    });
    let loud: Vec<String> = settings.iter().zip(held).filter(|(_, (_, peak))| !(*peak <= FULL_SCALE_TOP)).map(|((setting, rate), (hz, peak))| format!("{setting:?} on a full-scale tone at {hz:.3} Hz at {rate} Hz: {:+.1} dBFS", db(peak))).collect();
    assert!(loud.is_empty(), "wanted a full-scale tone held on the loudest comb peak, found from each still comb's own ring, to stay under +25 dBFS in every MODE and POLARITY, at FEEDBACK +1 and -1, LOW CUT and HIGH CUT at both ends, DEPTH 0, CENTER 0.1, 3 and 15 ms and DRY full, at 44.1 and 48 kHz, got {}:\n{}", loud.len(), loud.join("\n"));
}

#[test]
fn full_scale_noise_clicks_squares_and_sweeps_stay_under_plus_25_dbfs_on_every_still_comb() {
    let cases: Vec<Case> = RATES.iter().flat_map(|rate| on_every_feed(&still(), *rate, PLAY_SECONDS)).collect();
    let loud = over(&cases);
    assert!(loud.is_empty(), "wanted full-scale noise, clicks and a square on the comb's period, flipping each period under negative feedback, and a 20 Hz to 20 kHz sweep to stay under +25 dBFS in every MODE and POLARITY at DEPTH 0, FEEDBACK +1 and -1, LOW CUT and HIGH CUT at both ends, CENTER 0.1, 3 and 15 ms and DRY full, at 44.1 and 48 kHz, got {}:\n{}", loud.len(), loud.join("\n"));
}

#[test]
fn full_scale_noise_clicks_squares_and_sweeps_stay_under_plus_25_dbfs_in_every_shape_swept_slow_or_fast() {
    let loud = over(&on_every_feed(&swept(FlangerShape::ALL), RATE, PLAY_SECONDS));
    assert!(loud.is_empty(), "wanted full-scale noise, clicks, squares and sweeps to stay under +25 dBFS in every MODE, POLARITY and SHAPE at DEPTH 1, RATE at its slowest and fastest, FEEDBACK +1 and -1, LOW CUT and HIGH CUT at both ends, CENTER 3 and 15 ms and DRY full, got {}:\n{}", loud.len(), loud.join("\n"));
}

fn mixed(rotation: usize, still: bool, output_db: f64) -> Slot {
    let mut bands = Bands { band_count: 4, crossovers_hz: [264.667, 3526.657, 18_385.374], slope: FreakSlope::Butterworth, ..Bands::DEFAULT };
    for (at, band) in bands.bands.iter_mut().enumerate() {
        let turn = (at + rotation) % FlangerMode::ALL.len();
        let setting = Setting { mode: FlangerMode::ALL[turn], peak: at % 2 == 0, shape: FlangerShape::ALL[turn], feedback: 1.0, low_cut_hz: 30.0, high_cut_hz: 14_000.0, depth: if still { 0.0 } else { 1.0 }, rate_hz: if still { RATE_MIN_HZ } else { RATE_MAX_HZ }, center_ms: 15.0 };
        *band = Band { stage: setting.stage(), output_db, ..Band::DEFAULT };
    }
    Slot { wet: 1.0, ..banded(bands) }
}

#[test]
fn four_bands_of_mixed_modes_with_tape_and_thru_zero_at_full_feedback_stay_under_plus_25_dbfs() {
    let mut cases = Vec::new();
    for rotation in 0..FlangerMode::ALL.len() {
        for still in [true, false] {
            for output_db in [0.0, 12.0] {
                let slot = mixed(rotation, still, output_db);
                for rate in RATES {
                    let comb = comb(15.0, rate);
                    for feed in [Feed::Noise, Feed::Clicks { comb, flip: false }, Feed::Square { comb, flip: false }, Feed::Sweep] {
                        let label = format!("four bands from {:?}, {}, each OUTPUT {output_db:+} dB, on full-scale {feed:?} at {rate} Hz", FlangerMode::ALL[rotation], if still { "still" } else { "swept at the fastest RATE" });
                        cases.push(Case { label, slot, feed, seconds: PLAY_SECONDS, rate });
                    }
                }
            }
        }
    }
    let loud = over(&cases);
    assert!(loud.is_empty(), "wanted four bands, each MODE in turn across them so Tape plays at full feedback beside Thru-zero, still or swept at the fastest RATE, at CENTER 15 ms, to stay under +25 dBFS summed, each band's OUTPUT at 0 or +12 dB, got {}:\n{}", loud.len(), loud.join("\n"));
}

#[test]
fn the_row_effect_runaway_found_at_plus_29_dbfs_stays_under_plus_25() {
    let parsed = json::parse(FOUND_AT_PLUS_29).expect("wanted the found row to parse");
    let slot = Slot { wet: 1.0, ..Slot::from_json(&parsed).expect("wanted the found row to read as a Flanger row") };
    let cases: Vec<Case> = RATES
        .iter()
        .flat_map(|rate| {
            let comb = comb(15.0, *rate);
            [Feed::Noise, Feed::Clicks { comb, flip: false }, Feed::Square { comb, flip: false }, Feed::Sweep].map(|feed| Case { label: format!("the found row on full-scale {feed:?} at {rate} Hz"), slot, feed, seconds: FOUND_SECONDS, rate: *rate })
        })
        .collect();
    let loud = over(&cases);
    assert!(loud.is_empty(), "wanted the four-band row effect_runaway found at +29.0 dBFS on a sweep, a Thru-zero band swept at 25 Hz beside a Tape band at full feedback, under +25 dBFS, got:\n{}", loud.join("\n"));
}

fn random_row(dice: &mut Dice) -> Slot {
    let band_count = 1 + ((dice.unit() * 4.0) as usize).min(3);
    let crossovers_hz = [dice.between(40.0, 300.0), dice.between(400.0, 3000.0), dice.between(4000.0, 18_000.0)];
    let mut bands = Bands { band_count, crossovers_hz, slope: dice.pick(FreakSlope::ALL), ..Bands::DEFAULT };
    for band in &mut bands.bands {
        let feedback = if dice.chance(0.5) { dice.pick(&FEEDBACKS) } else { dice.signed() };
        let depth = if dice.chance(0.3) { dice.pick(&[0.0, 1.0]) } else { dice.unit() };
        let stage = FlangerStage {
            mode: dice.pick(FlangerMode::ALL),
            peak: dice.chance(0.5),
            shape: dice.pick(FlangerShape::ALL),
            rate_hz: dice.between(RATE_MIN_HZ, RATE_MAX_HZ),
            depth,
            center_ms: dice.between(0.1, 15.0),
            spread: dice.unit(),
            start_phase: dice.unit(),
            feedback,
            feedback_low_cut_hz: dice.between(FlangerStage::MIN_LOW_CUT_HZ, FlangerStage::MAX_LOW_CUT_HZ),
            feedback_high_cut_hz: dice.between(FlangerStage::MIN_HIGH_CUT_HZ, FlangerStage::MAX_HIGH_CUT_HZ),
            width: dice.unit(),
            dry: if dice.chance(0.3) { 1.0 } else { dice.unit() },
            ..FlangerStage::DEFAULT
        };
        *band = Band { on: dice.chance(0.9), solo: dice.chance(0.1), mute: dice.chance(0.1), wet: if dice.chance(0.5) { 1.0 } else { dice.unit() }, stage, ..Band::DEFAULT };
    }
    Slot { wet: if dice.chance(0.7) { 1.0 } else { dice.unit() }, ..banded(bands) }
}

#[test]
fn seeded_random_rows_stay_under_plus_25_dbfs() {
    let mut dice = Dice(SEED);
    let mut cases = Vec::new();
    for row in 0..RANDOM_ROWS {
        let slot = random_row(&mut dice);
        let rate = RATES[row % RATES.len()];
        let center_ms = match &slot.params {
            Params::Flanger(bands) => bands.bands[0].stage.center_ms,
            _ => FlangerStage::DEFAULT.center_ms,
        };
        let comb = comb(center_ms, rate);
        for feed in [Feed::Noise, Feed::Clicks { comb, flip: false }, Feed::Square { comb, flip: false }, Feed::Sweep] {
            cases.push(Case { label: format!("random row {row} on full-scale {feed:?} at {rate} Hz | {}", written(&slot)), slot, feed, seconds: PLAY_SECONDS, rate });
        }
    }
    let loud = over(&cases);
    assert!(loud.is_empty(), "wanted {RANDOM_ROWS} seeded random Flanger rows, every gain, width and wet at unity or below, to keep full-scale noise, clicks, squares and sweeps under +25 dBFS, got {}:\n{}", loud.len(), loud.join("\n"));
}

#[test]
fn silence_in_gives_silence_out_in_every_mode_at_every_extreme() {
    let settings: Vec<Setting> = still().into_iter().chain(swept(&[FlangerShape::Triangle])).collect();
    let peaks = side_by_side(&settings, |setting| loudest(&played(&setting.slot(), &fed(Feed::Silence, SILENT_SECONDS, RATE), RATE)));
    let woke: Vec<String> = settings.iter().zip(peaks).filter(|(_, peak)| !(*peak <= SILENT)).map(|(setting, peak)| format!("{setting:?}: {:+.1} dBFS", db(peak))).collect();
    assert!(woke.is_empty(), "wanted {SILENT_SECONDS} s of silence into a fresh flanger to come out under {SILENT} in every MODE and POLARITY at FEEDBACK +1 and -1 with the loop cuts at both ends, still or swept, so no loop wakes itself, got {}:\n{}", woke.len(), woke.join("\n"));
}

#[test]
fn every_loop_dies_away_once_a_full_scale_burst_has_gone() {
    let settings: Vec<Setting> = still().into_iter().chain(swept(&[FlangerShape::Smoothed])).collect();
    let (second, from) = (frames(1.0, RATE), frames(BURST_SECONDS, RATE));
    let tails = side_by_side(&settings, |setting| {
        let heard = played(&setting.slot(), &fed(Feed::Burst, BURST_SECONDS + TAIL_SECONDS as f64, RATE), RATE);
        (0..TAIL_SECONDS).map(|at| heard.iter().map(|side| rms(&side[from + at * second..from + (at + 1) * second])).fold(0.0f32, f32::max)).collect::<Vec<f32>>()
    });
    let held: Vec<String> = settings
        .iter()
        .zip(tails)
        .filter(|(_, levels)| {
            let (first, before, last) = (levels[0], levels[TAIL_SECONDS - 2], levels[TAIL_SECONDS - 1]);
            !(last <= SILENT || (db(last) <= db(first) - DIES_DB && last < before))
        })
        .map(|(setting, levels)| format!("{setting:?}: {:?} dB each second", levels.iter().map(|level| (db(*level) * 10.0).round() / 10.0).collect::<Vec<_>>()))
        .collect();
    assert!(held.is_empty(), "wanted each loop, after a {BURST_SECONDS} s full-scale noise burst, to fall at least {DIES_DB} dB from its first second to its {TAIL_SECONDS}th and still be falling, or be silent, in every MODE and POLARITY at FEEDBACK +1 and -1, the loop cuts at both ends, still or swept, got {}:\n{}", held.len(), held.join("\n"));
}

fn ringing_comb(mode: FlangerMode, feedback: f64) -> Setting {
    Setting { mode, peak: false, shape: FlangerShape::Smoothed, feedback, low_cut_hz: FlangerStage::MAX_LOW_CUT_HZ, high_cut_hz: FlangerStage::MAX_HIGH_CUT_HZ, depth: 0.0, rate_hz: RATE_MIN_HZ, center_ms: FlangerStage::DEFAULT.center_ms }
}

#[test]
fn the_comb_still_rings_a_full_scale_tone_past_plus_18_dbfs_at_full_feedback() {
    let slot = ringing_comb(FlangerMode::Standard, 1.0).slot();
    let hz = ringing_hz(&slot, RATE);
    let peak = loudest(&played(&slot, &fed(Feed::Tone { hz, level: 1.0 }, HOLD_SECONDS, RATE), RATE));
    assert!(peak > PLUS_18_DBFS, "wanted a Standard comb at full feedback, LOW CUT 500 Hz and HIGH CUT open, to ring a full-scale tone at its {hz:.2} Hz peak past +18 dBFS, its level bounded and its feedback kept, got {:+.1} dBFS", db(peak));
}

#[test]
fn a_quiet_tone_on_the_combs_peak_still_rings_30_db_over_itself_in_standard_and_thru_zero() {
    for mode in [FlangerMode::Standard, FlangerMode::ThruZero] {
        for feedback in FEEDBACKS {
            let slot = ringing_comb(mode, feedback).slot();
            let hz = ringing_hz(&slot, RATE);
            let peak = loudest(&played(&slot, &fed(Feed::Tone { hz, level: QUIET }, HOLD_SECONDS, RATE), RATE));
            assert!(db(peak) - db(QUIET) > QUIET_RING_DB && peak < PLUS_18_DBFS, "wanted {mode:?} at FEEDBACK {feedback:+}, LOW CUT 500 Hz and HIGH CUT open, to ring a tone at {:+.0} dBFS on its {hz:.2} Hz peak more than {QUIET_RING_DB} dB over itself and under +18 dBFS, untouched by any bound, got {:+.1} dBFS", db(QUIET), db(peak));
        }
    }
}

fn under_the_cap() -> Vec<Case> {
    let mut out = Vec::new();
    for rate in RATES {
        let row = Slot::new(Kind::Flanger);
        let comb = comb(FlangerStage::DEFAULT.center_ms, rate);
        let feeds = [Feed::Noise, Feed::Clicks { comb, flip: false }, Feed::Square { comb, flip: false }, Feed::Sweep];
        for feed in feeds.into_iter().chain([Feed::Tone { hz: PLAIN_HZ, level: 1.0 }]) {
            out.push(Case { label: format!("the default row on full-scale {feed:?} at {rate} Hz"), slot: row, feed, seconds: PLAY_SECONDS, rate });
        }
        for mode in FlangerMode::ALL.iter().copied() {
            for feed in feeds {
                out.push(Case { label: format!("{mode:?} at its defaults on full-scale {feed:?} at {rate} Hz"), slot: one(FlangerStage { mode, ..FlangerStage::DEFAULT }), feed, seconds: PLAY_SECONDS, rate });
            }
            for feedback in FEEDBACKS {
                out.push(Case { label: format!("{mode:?} at FEEDBACK {feedback:+} on one full-scale click at {rate} Hz"), slot: one(FlangerStage { mode, feedback, ..FlangerStage::DEFAULT }), feed: Feed::Click, seconds: PLAY_SECONDS, rate });
            }
        }
    }
    out
}

#[test]
fn the_default_row_each_mode_at_its_defaults_and_a_click_at_full_feedback_render_as_before_the_cap() {
    let cases = under_the_cap();
    let hashes = side_by_side(&cases, |case| fingerprint(&case.heard()));
    let changed: Vec<String> = cases
        .iter()
        .zip(hashes)
        .filter(|(case, got)| RENDERED_BEFORE_THE_CAP.iter().find(|(listed, _)| *listed == case.label).is_none_or(|(_, wanted)| wanted != got))
        .map(|(case, got)| format!("    (\"{}\", {got:#018x}),", case.label))
        .collect();
    assert!(changed.is_empty(), "wanted the default Flanger row, each MODE at its defaults and one full-scale click through full feedback either way to render bit for bit as before the bound, got these, as fixture lines:\n{}", changed.join("\n"));
}
