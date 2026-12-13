use bp::fx::params::bands::{Band, Bands};
use bp::fx::params::{FlangerMode, FlangerShape, FlangerStage, FreakSlope, RATE_MAX_HZ, RATE_MIN_HZ};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::factory::PRESETS;
use bp::json::{self, Json};
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::{CHORD, SILENT, banded, peak_of};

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
const RATE_STEPS_HZ: [f64; 6] = [RATE_MIN_HZ, 4.0, 8.0, 16.0, 24.0, RATE_MAX_HZ];
const DEEP_CENTERS_MS: [f64; 3] = [5.0, 10.0, 15.0];
const DEEP_HIGH_CUTS: [f64; 2] = [FlangerStage::DEFAULT.feedback_high_cut_hz, FlangerStage::MAX_HIGH_CUT_HZ];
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
const QUIET: f32 = 0.031_25;
const ALIKE: f32 = 1e-5;
const RINGS_OVER_DB: f32 = 18.0;
const PLAIN_HZ: f64 = 997.0;
const BASS_KEY: u8 = 36;
const RANDOM_ROWS: usize = 96;
const SEED: u64 = 0xF1A9_6E50_0000_0017;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
const FOUND_AT_PLUS_29: &str = r#"{ "kind": "flanger", "bandCount": 4, "crossoversHz": [264.667000969, 3526.65682914, 18385.3743965], "crossoverSlope": "30", "bands": [ { "on": false, "solo": true, "flanger": { "mode": "standard", "sync": false, "division": "8/1.", "rateHz": 0.273447116707, "depth": 1, "centerMs": 15, "spread": 1, "startPhase": 1, "feedback": 1, "feedbackLowCutHz": 56.2811067815, "feedbackHighCutHz": 1210.9366811, "dry": 1 } }, { "flanger": { "mode": "tape", "peakPolarity": true, "sync": false, "division": "2/3", "rateHz": 12.6910902769, "depth": 1, "centerMs": 15, "spread": 1, "startPhase": 1, "feedback": 1, "feedbackLowCutHz": 77.2190652592, "feedbackHighCutHz": 12913.8918177, "dry": 1 } }, { "solo": true, "mute": true, "flanger": { "mode": "thru-zero", "shape": "triangle", "sync": false, "division": "1/1", "rateHz": 25.0733380415, "depth": 1, "centerMs": 15, "spread": 1, "startPhase": 1, "feedback": 1, "feedbackLowCutHz": 30.531609867, "feedbackHighCutHz": 14437.6372876, "dry": 1 } }, { "on": false, "solo": true, "flanger": { "mode": "thru-zero", "sync": false, "division": "1/8.", "rateHz": 21.2257496204, "depth": 1, "centerMs": 15, "spread": 1, "startPhase": 1, "feedback": 1, "feedbackLowCutHz": 411.313656041, "feedbackHighCutHz": 2417.00406031, "dry": 1 } } ] }"#;

const RENDERED_BEFORE_THE_BOUND: [(&str, u64); 74] = [
    ("Instruments/Basses/Churn.json's flanger 1 as saved on full-scale Noise at 48000 Hz", 0x354b7da0df8a5a37),
    ("Instruments/Basses/Churn.json's flanger 1 as saved on full-scale Chord at 48000 Hz", 0x82b57c249b624fa1),
    ("Instruments/Basses/Churn.json's flanger 1 as saved on full-scale Clicks { comb: 60.0, flip: false } at 48000 Hz", 0x2aecccbc69a1c405),
    ("Instruments/Basses/Churn.json's flanger 1 as saved on full-scale Sweep at 48000 Hz", 0xa498865817a4dc19),
    ("Instruments/Basses/Churn.json's flanger 1 at full wet on full-scale Noise at 48000 Hz", 0xe6313d01982c252f),
    ("Instruments/Basses/Churn.json's flanger 1 at full wet on full-scale Chord at 48000 Hz", 0xec6d6f8568ac46d5),
    ("Instruments/Basses/Churn.json's flanger 1 at full wet on full-scale Clicks { comb: 60.0, flip: false } at 48000 Hz", 0x935726a959cc7ff5),
    ("Instruments/Basses/Churn.json's flanger 1 at full wet on full-scale Sweep at 48000 Hz", 0x0d39c18231a8699d),
    ("Instruments/Effects/Afterburner.json's flanger 1 as saved on full-scale Noise at 48000 Hz", 0xd1d8503f86ac8f3c),
    ("Instruments/Effects/Afterburner.json's flanger 1 as saved on full-scale Chord at 48000 Hz", 0xc2ac51a420463d03),
    ("Instruments/Effects/Afterburner.json's flanger 1 as saved on full-scale Clicks { comb: 211.86239999999998, flip: false } at 48000 Hz", 0x700b3a3277ad6bf5),
    ("Instruments/Effects/Afterburner.json's flanger 1 as saved on full-scale Sweep at 48000 Hz", 0x985aa311f0ac7bce),
    ("Instruments/Effects/Afterburner.json's flanger 1 at full wet on full-scale Noise at 48000 Hz", 0xfb25d848bbd323a4),
    ("Instruments/Effects/Afterburner.json's flanger 1 at full wet on full-scale Chord at 48000 Hz", 0x6ba05312995cac9a),
    ("Instruments/Effects/Afterburner.json's flanger 1 at full wet on full-scale Clicks { comb: 211.86239999999998, flip: false } at 48000 Hz", 0xc1c921afbd8fdc9b),
    ("Instruments/Effects/Afterburner.json's flanger 1 at full wet on full-scale Sweep at 48000 Hz", 0x0123bc48757bc462),
    ("the default row on full-scale Noise at 44100 Hz", 0x2b8a1ce95103a814),
    ("the default row on full-scale Clicks { comb: 132.3, flip: false } at 44100 Hz", 0x0693f58b18e7a5ff),
    ("the default row on full-scale Square { comb: 132.3, flip: false } at 44100 Hz", 0xa8a103c33f1502bb),
    ("the default row on full-scale Sweep at 44100 Hz", 0x8709cd4c39f85e2f),
    ("the default row on full-scale Tone { hz: 997.0, level: 1.0 } at 44100 Hz", 0xc57e7eb6220d4189),
    ("Standard at its defaults on full-scale Noise at 44100 Hz", 0x2b8a1ce95103a814),
    ("Standard at its defaults on full-scale Clicks { comb: 132.3, flip: false } at 44100 Hz", 0x0693f58b18e7a5ff),
    ("Standard at its defaults on full-scale Square { comb: 132.3, flip: false } at 44100 Hz", 0xa8a103c33f1502bb),
    ("Standard at its defaults on full-scale Sweep at 44100 Hz", 0x8709cd4c39f85e2f),
    ("Standard at FEEDBACK +1 on one full-scale click at 44100 Hz", 0x55586e4f5fdce254),
    ("Standard at FEEDBACK -1 on one full-scale click at 44100 Hz", 0x0103fd673972ed51),
    ("ThruZero at its defaults on full-scale Noise at 44100 Hz", 0xab001e94d7d025ba),
    ("ThruZero at its defaults on full-scale Clicks { comb: 132.3, flip: false } at 44100 Hz", 0xe384e162ff9b4f31),
    ("ThruZero at its defaults on full-scale Square { comb: 132.3, flip: false } at 44100 Hz", 0xe3bcc394baedaf42),
    ("ThruZero at its defaults on full-scale Sweep at 44100 Hz", 0xd6dfcd5ebceadb50),
    ("ThruZero at FEEDBACK +1 on one full-scale click at 44100 Hz", 0x11a7cb1dacfd5077),
    ("ThruZero at FEEDBACK -1 on one full-scale click at 44100 Hz", 0x78cf43e56e0deaf0),
    ("Vintage at its defaults on full-scale Noise at 44100 Hz", 0x1affc5e983a8b37f),
    ("Vintage at its defaults on full-scale Clicks { comb: 132.3, flip: false } at 44100 Hz", 0xdfc045dbd1f9a575),
    ("Vintage at its defaults on full-scale Square { comb: 132.3, flip: false } at 44100 Hz", 0x20e454fa79368eb8),
    ("Vintage at its defaults on full-scale Sweep at 44100 Hz", 0xb6513288287dc67d),
    ("Vintage at FEEDBACK +1 on one full-scale click at 44100 Hz", 0x357f9c730040184d),
    ("Vintage at FEEDBACK -1 on one full-scale click at 44100 Hz", 0x9ed412cf13a7d55f),
    ("Tape at its defaults on full-scale Noise at 44100 Hz", 0x54943305db795b9a),
    ("Tape at its defaults on full-scale Clicks { comb: 132.3, flip: false } at 44100 Hz", 0xda17c0c1d55d7d15),
    ("Tape at its defaults on full-scale Square { comb: 132.3, flip: false } at 44100 Hz", 0x4585ff0e684c2baf),
    ("Tape at its defaults on full-scale Sweep at 44100 Hz", 0xbffc150d20367435),
    ("Tape at FEEDBACK +1 on one full-scale click at 44100 Hz", 0x8c96ec1113230f9d),
    ("Tape at FEEDBACK -1 on one full-scale click at 44100 Hz", 0x1830da4ecfec3376),
    ("the default row on full-scale Noise at 48000 Hz", 0x8aa5b3cb1cc8bed6),
    ("the default row on full-scale Clicks { comb: 144.0, flip: false } at 48000 Hz", 0x0851d29f0b44bdfe),
    ("the default row on full-scale Square { comb: 144.0, flip: false } at 48000 Hz", 0x4d783d4d36bc2d61),
    ("the default row on full-scale Sweep at 48000 Hz", 0x0c8f9c3589673c3f),
    ("the default row on full-scale Tone { hz: 997.0, level: 1.0 } at 48000 Hz", 0x9868b73d3cd2cf4d),
    ("Standard at its defaults on full-scale Noise at 48000 Hz", 0x8aa5b3cb1cc8bed6),
    ("Standard at its defaults on full-scale Clicks { comb: 144.0, flip: false } at 48000 Hz", 0x0851d29f0b44bdfe),
    ("Standard at its defaults on full-scale Square { comb: 144.0, flip: false } at 48000 Hz", 0x4d783d4d36bc2d61),
    ("Standard at its defaults on full-scale Sweep at 48000 Hz", 0x0c8f9c3589673c3f),
    ("Standard at FEEDBACK +1 on one full-scale click at 48000 Hz", 0xfec21d61be19bd62),
    ("Standard at FEEDBACK -1 on one full-scale click at 48000 Hz", 0x682f1b9407acea83),
    ("ThruZero at its defaults on full-scale Noise at 48000 Hz", 0x3848d72df30a5ab7),
    ("ThruZero at its defaults on full-scale Clicks { comb: 144.0, flip: false } at 48000 Hz", 0x00b22d13f9722412),
    ("ThruZero at its defaults on full-scale Square { comb: 144.0, flip: false } at 48000 Hz", 0x6654231e3fd1046a),
    ("ThruZero at its defaults on full-scale Sweep at 48000 Hz", 0x1b7dd06edd3d3c53),
    ("ThruZero at FEEDBACK +1 on one full-scale click at 48000 Hz", 0xfb431fd2fd1ec291),
    ("ThruZero at FEEDBACK -1 on one full-scale click at 48000 Hz", 0xbcb528d355d96c6d),
    ("Vintage at its defaults on full-scale Noise at 48000 Hz", 0x52d64163b8aa6588),
    ("Vintage at its defaults on full-scale Clicks { comb: 144.0, flip: false } at 48000 Hz", 0x5e45d9d9c4f9cfba),
    ("Vintage at its defaults on full-scale Square { comb: 144.0, flip: false } at 48000 Hz", 0x7c50f8b963e4766e),
    ("Vintage at its defaults on full-scale Sweep at 48000 Hz", 0x8e670aec53c71177),
    ("Vintage at FEEDBACK +1 on one full-scale click at 48000 Hz", 0x1796906392df51ea),
    ("Vintage at FEEDBACK -1 on one full-scale click at 48000 Hz", 0xc53a87fd46a5bc9b),
    ("Tape at its defaults on full-scale Noise at 48000 Hz", 0x9c747f4152f9c340),
    ("Tape at its defaults on full-scale Clicks { comb: 144.0, flip: false } at 48000 Hz", 0x5baf987839bf28f2),
    ("Tape at its defaults on full-scale Square { comb: 144.0, flip: false } at 48000 Hz", 0x9073e5508f543fdb),
    ("Tape at its defaults on full-scale Sweep at 48000 Hz", 0x3ea07a611652627d),
    ("Tape at FEEDBACK +1 on one full-scale click at 48000 Hz", 0x499b6b77cbc1a413),
    ("Tape at FEEDBACK -1 on one full-scale click at 48000 Hz", 0x3d72c30f5fe7ec2d),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Feed {
    Noise,
    Clicks { comb: f64, flip: bool },
    Square { comb: f64, flip: bool },
    Sweep,
    Tone { hz: f64, level: f32 },
    Chord,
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

fn deep() -> Vec<Setting> {
    let mut out = Vec::new();
    for mode in FlangerMode::ALL.iter().copied() {
        for shape in FlangerShape::ALL.iter().copied() {
            for feedback in FEEDBACKS {
                for low_cut_hz in LOW_CUTS {
                    for high_cut_hz in DEEP_HIGH_CUTS {
                        for rate_hz in RATE_STEPS_HZ {
                            for center_ms in DEEP_CENTERS_MS {
                                out.push(Setting { mode, peak: false, shape, feedback, low_cut_hz, high_cut_hz, depth: 1.0, rate_hz, center_ms });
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
        Feed::Chord => {
            let keys: Vec<f64> = iter::once(BASS_KEY).chain(CHORD).map(|key| 440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0)).collect();
            let sum: Vec<f64> = (0..length).map(|frame| keys.iter().map(|hz| (TAU * hz * frame as f64 / rate).sin()).sum()).collect();
            let top = sum.iter().fold(0.0f64, |top, x| top.max(x.abs()));
            mono(sum.iter().map(|x| (x / top) as f32).collect())
        }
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
fn every_loop_dies_away_once_a_full_scale_burst_has_gone_at_every_rate_and_shape() {
    let settings: Vec<Setting> = still().into_iter().chain(deep()).collect();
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
    assert!(held.is_empty(), "wanted each loop, after a {BURST_SECONDS} s full-scale noise burst, to fall at least {DIES_DB} dB from its first second to its {TAIL_SECONDS}th and still be falling, or be silent, in every MODE, POLARITY and SHAPE at FEEDBACK +1 and -1, the loop cuts at both ends, still at CENTER 0.1, 3 and 15 ms, or swept fully with HIGH CUT at {DEEP_HIGH_CUTS:?} Hz at RATE {RATE_STEPS_HZ:?} Hz around CENTER {DEEP_CENTERS_MS:?} ms, got {}:\n{}", held.len(), held.join("\n"));
}

#[test]
fn tape_with_high_cut_open_dies_away_at_every_rate_and_shape_at_44_1_and_48_khz() {
    let settings: Vec<(Setting, f64)> = deep().into_iter().filter(|setting| setting.mode == FlangerMode::Tape && setting.high_cut_hz == FlangerStage::MAX_HIGH_CUT_HZ).flat_map(|setting| RATES.map(|rate| (setting, rate))).collect();
    let tails = side_by_side(&settings, |(setting, rate)| {
        let heard = played(&setting.slot(), &fed(Feed::Burst, BURST_SECONDS + TAIL_SECONDS as f64, *rate), *rate);
        let (second, from) = (frames(1.0, *rate), frames(BURST_SECONDS, *rate));
        (TAIL_SECONDS - 2..TAIL_SECONDS).map(|at| heard.iter().map(|side| rms(&side[from + at * second..from + (at + 1) * second])).fold(0.0f32, f32::max)).collect::<Vec<f32>>()
    });
    let held: Vec<String> = settings.iter().zip(tails).filter(|(_, levels)| !(levels[1] <= SILENT || levels[1] < levels[0])).map(|((setting, rate), levels)| format!("{setting:?} at {rate} Hz: {:+.1} then {:+.1} dBFS", db(levels[0]), db(levels[1]))).collect();
    assert!(held.is_empty(), "wanted Tape at full feedback with HIGH CUT open, its tone filter held under 12 kHz, still falling or silent {TAIL_SECONDS} s after a full-scale burst at every RATE and SHAPE around CENTER {DEEP_CENTERS_MS:?} ms at 44.1 and 48 kHz, where a Triangle at 8 Hz around 15 ms held a tone at -33 dBFS, got {}:\n{}", held.len(), held.join("\n"));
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
fn a_tone_on_the_combs_peak_rings_alike_at_any_level_in_standard_and_thru_zero() {
    for mode in [FlangerMode::Standard, FlangerMode::ThruZero] {
        for feedback in FEEDBACKS {
            let slot = ringing_comb(mode, feedback).slot();
            let hz = ringing_hz(&slot, RATE);
            let loud = played(&slot, &fed(Feed::Tone { hz, level: 1.0 }, HOLD_SECONDS, RATE), RATE);
            let quiet = played(&slot, &fed(Feed::Tone { hz, level: QUIET }, HOLD_SECONDS, RATE), RATE);
            let peak = loudest(&loud);
            let worst = loud.iter().zip(&quiet).flat_map(|(l, q)| l.iter().zip(q)).map(|(l, q)| (l - q / QUIET).abs()).fold(0.0f32, f32::max);
            assert!(worst < ALIKE * peak, "wanted {mode:?} at FEEDBACK {feedback:+}, LOW CUT 500 Hz and HIGH CUT open, to ring a tone on its {hz:.2} Hz peak alike at full scale and {:+.0} dBFS, its bound following the input, strayed {worst} against a peak of {peak}", db(QUIET));
            assert!(db(loudest(&quiet)) - db(QUIET) > RINGS_OVER_DB, "wanted {mode:?} at FEEDBACK {feedback:+} to ring a tone at {:+.0} dBFS on its {hz:.2} Hz peak more than {RINGS_OVER_DB} dB over itself, got {:+.1} dBFS", db(QUIET), db(loudest(&quiet)));
        }
    }
}

fn flangers_in(json: &Json, found: &mut Vec<Slot>) {
    match json {
        Json::Object(entries) => {
            if json.get("kind").and_then(Json::as_str) == Some(Kind::Flanger.name()) {
                found.extend(Slot::from_json(json));
            }
            entries.iter().for_each(|(_, value)| flangers_in(value, found));
        }
        Json::Array(items) => items.iter().for_each(|item| flangers_in(item, found)),
        _ => {}
    }
}

fn saved() -> Vec<(String, Slot)> {
    PRESETS
        .iter()
        .flat_map(|(name, text)| {
            let mut found = Vec::new();
            flangers_in(&json::parse(text).unwrap_or_else(|| panic!("wanted {name} to parse")), &mut found);
            found.into_iter().enumerate().map(move |(at, slot)| (format!("{name}'s flanger {}", at + 1), slot))
        })
        .collect()
}

fn under_the_bound() -> Vec<Case> {
    let mut out = Vec::new();
    for (name, slot) in saved() {
        let comb = match &slot.params {
            Params::Flanger(bands) => comb(bands.bands[0].stage.center_ms, RATE),
            _ => comb(FlangerStage::DEFAULT.center_ms, RATE),
        };
        for (wet, row) in [("as saved", slot), ("at full wet", Slot { wet: 1.0, ..slot })] {
            for feed in [Feed::Noise, Feed::Chord, Feed::Clicks { comb, flip: false }, Feed::Sweep] {
                out.push(Case { label: format!("{name} {wet} on full-scale {feed:?} at {RATE} Hz"), slot: row, feed, seconds: PLAY_SECONDS, rate: RATE });
            }
        }
    }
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
fn every_saved_flanger_the_default_row_each_mode_at_its_defaults_and_a_click_at_full_feedback_render_as_before_the_bound() {
    let cases = under_the_bound();
    let hashes = side_by_side(&cases, |case| fingerprint(&case.heard()));
    let changed: Vec<String> = cases
        .iter()
        .zip(hashes)
        .filter(|(case, got)| RENDERED_BEFORE_THE_BOUND.iter().find(|(listed, _)| *listed == case.label).is_none_or(|(_, wanted)| wanted != got))
        .map(|(case, got)| format!("    (\"{}\", {got:#018x}),", case.label))
        .collect();
    assert!(changed.is_empty(), "wanted every factory flanger row, as saved and at full wet, the default Flanger row, each MODE at its defaults and one full-scale click through full feedback either way to render bit for bit as before the bound, got these, as fixture lines:\n{}", changed.join("\n"));
}
