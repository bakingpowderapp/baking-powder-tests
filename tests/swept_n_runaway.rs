use bp::fx::params::{FlangerN, PhaserNStage, RATE_MAX_HZ, RATE_MIN_HZ};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, thread};
use support::{BLOCK, SAMPLE_RATE, one_stage, peak_of};

const BPM: f64 = 120.0;
const SECONDS: f64 = 2.0;
const MOST_DBFS: f32 = 18.0;
const BURST_SECONDS: f64 = 0.25;
const TAIL_SECONDS: usize = 6;
const GROWTH_DB: f32 = 1.0;
const SILENT: f32 = 1e-6;
const FEEDBACKS: [f64; 2] = [1.0, -1.0];
const UNITS: [f64; 2] = [0.0, 1.0];
const FLANGER_CENTERS: [f64; 3] = [FlangerN::MIN_CENTER_MS, 3.0, FlangerN::MAX_CENTER_MS];
const FLANGER_RATES: [f64; 2] = [RATE_MIN_HZ, RATE_MAX_HZ];
const HIGH_CUTS: [f64; 2] = [FlangerN::MIN_HIGH_CUT_HZ, FlangerN::MAX_HIGH_CUT_HZ];
const STAGES: [usize; 4] = [2, 4, 8, 16];
const PHASER_CENTERS: [f64; 3] = [PhaserNStage::MIN_CENTER_HZ, 800.0, PhaserNStage::MAX_CENTER_HZ];
const OCTAVES: [f64; 2] = [0.0, PhaserNStage::MAX_DEPTH_OCTAVES];
const PHASER_RATES: [f64; 3] = [PhaserNStage::MIN_RATE_HZ, 0.5, PhaserNStage::MAX_RATE_HZ];
const LOW_HZ: f64 = 100.0;
const MID_HZ: f64 = 1000.0;
const SEED: u64 = 0xF1A9_0000_0000_00A1;

type Stereo = [Vec<f32>; 2];

#[derive(Clone, Copy, Debug)]
enum Input {
    Low,
    Mid,
    Square,
    Noise,
}

const INPUTS: [Input; 4] = [Input::Low, Input::Mid, Input::Square, Input::Noise];

fn frames(seconds: f64) -> usize {
    (seconds * SAMPLE_RATE) as usize
}

fn noise(seconds: f64) -> Vec<f32> {
    let mut state = SEED;
    (0..frames(seconds))
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ((state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) as f32
        })
        .collect()
}

fn full_scale(input: Input) -> Stereo {
    let sine = |hz: f64| (0..frames(SECONDS)).map(move |frame| (TAU * hz * frame as f64 / SAMPLE_RATE).sin() as f32);
    let side: Vec<f32> = match input {
        Input::Low => sine(LOW_HZ).collect(),
        Input::Mid => sine(MID_HZ).collect(),
        Input::Square => sine(LOW_HZ).map(|x| if x < 0.0 { -1.0 } else { 1.0 }).collect(),
        Input::Noise => noise(SECONDS),
    };
    [side.clone(), side]
}

fn played(slot: &Slot, input: &Stereo) -> Stereo {
    let mut effect = Effect::new(slot.kind(), SAMPLE_RATE, BLOCK);
    let [mut left, mut right] = input.clone();
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        let clock = Clock { sample_rate: SAMPLE_RATE, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: SAMPLE_RATE * 60.0 / BPM }) };
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock);
        done += n;
    }
    [left, right]
}

fn flangers() -> Vec<Slot> {
    let mut all = Vec::new();
    for feedback in FEEDBACKS {
        for center_ms in FLANGER_CENTERS {
            for depth in UNITS {
                for rate_hz in FLANGER_RATES {
                    for spread in UNITS {
                        for high_cut_hz in HIGH_CUTS {
                            let flanger = FlangerN { feedback, center_ms, depth, rate_hz, spread, high_cut_hz, ..FlangerN::DEFAULT };
                            all.push(Slot { params: Params::FlangerN(flanger), ..Slot::new(Kind::FlangerN) });
                        }
                    }
                }
            }
        }
    }
    all
}

fn phasers() -> Vec<Slot> {
    let mut all = Vec::new();
    for feedback in FEEDBACKS {
        for stages in STAGES {
            for center_hz in PHASER_CENTERS {
                for depth_octaves in OCTAVES {
                    for rate_hz in PHASER_RATES {
                        for spread in UNITS {
                            all.push(one_stage(PhaserNStage { feedback, stages, center_hz, depth_octaves, rate_hz, spread, ..PhaserNStage::DEFAULT }));
                        }
                    }
                }
            }
        }
    }
    all
}

fn side_by_side<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let workers = thread::available_parallelism().map_or(1, NonZeroUsize::get).min(jobs.len());
    thread::scope(|scope| {
        let handles: Vec<_> = (0..workers).map(|_| scope.spawn(|| iter::from_fn(|| jobs.get(next.fetch_add(1, Ordering::Relaxed)).map(&work)).collect::<Vec<R>>())).collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    })
}

fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn db(level: f32) -> f32 {
    20.0 * level.log10()
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / samples.len().max(1) as f64).sqrt() as f32
}

fn written(slot: &Slot) -> String {
    slot.to_json().write_at(0).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn too_loud(slots: &[Slot]) -> (Vec<String>, f32, String) {
    let inputs: Vec<Stereo> = INPUTS.iter().map(|&input| full_scale(input)).collect();
    let jobs: Vec<(Slot, Input)> = slots.iter().flat_map(|&slot| INPUTS.map(|input| (slot, input))).collect();
    let heard = side_by_side(&jobs, |&(slot, input)| {
        let out = played(&slot, &inputs[input as usize]);
        let peak = if out.iter().flatten().any(|x| !x.is_finite()) { f32::INFINITY } else { peak_of(&out[0]).max(peak_of(&out[1])) };
        (peak, format!("{input:?} through {}", written(&slot)))
    });
    let (worst, at) = heard.iter().max_by(|a, b| a.0.total_cmp(&b.0)).cloned().unwrap_or_default();
    let over = heard.into_iter().filter(|(peak, _)| *peak > gain(MOST_DBFS)).map(|(peak, at)| format!("{:+.1} dBFS from {at}", db(peak))).collect();
    (over, worst, at)
}

fn tails_that_grow(slots: &[Slot]) -> Vec<String> {
    let burst = noise(BURST_SECONDS);
    let side: Vec<f32> = burst.into_iter().chain(iter::repeat_n(0.0, frames(TAIL_SECONDS as f64))).collect();
    let input: Stereo = [side.clone(), side];
    let (from, second) = (frames(BURST_SECONDS), frames(1.0));
    let heard = side_by_side(slots, |slot| {
        let out = played(slot, &input);
        let levels: Vec<f32> = (0..TAIL_SECONDS).map(|at| out.iter().map(|side| rms(&side[from + at * second..from + (at + 1) * second])).fold(0.0f32, |a, b| if b.is_finite() { a.max(b) } else { f32::INFINITY })).collect();
        let loudest_later = levels[1..].iter().copied().fold(0.0f32, f32::max);
        let grew = loudest_later > SILENT && loudest_later > levels[0] * gain(GROWTH_DB);
        grew.then(|| format!("{:+.1} dBFS in the first second after the burst, {:+.1} dBFS at its loudest later, through {}", db(levels[0]), db(loudest_later), written(slot)))
    });
    heard.into_iter().flatten().collect()
}

#[test]
fn flanger_n_at_full_feedback_holds_a_full_scale_input_under_plus_18_dbfs() {
    let (over, worst, at) = too_loud(&flangers());
    assert!(over.is_empty(), "wanted Flanger N at feedback 1 or -1, at every corner of its other settings, to play a full-scale sine, square or noise with no NaN and no peak past {MOST_DBFS:+} dBFS, got {} over, the worst {:+.1} dBFS from {at}:\n{}", over.len(), db(worst), over.join("\n"));
}

#[test]
fn phaser_n_at_full_feedback_holds_a_full_scale_input_under_plus_18_dbfs() {
    let (over, worst, at) = too_loud(&phasers());
    assert!(over.is_empty(), "wanted Phaser N at feedback 1 or -1, at every corner of its other settings, to play a full-scale sine, square or noise with no NaN and no peak past {MOST_DBFS:+} dBFS, got {} over, the worst {:+.1} dBFS from {at}:\n{}", over.len(), db(worst), over.join("\n"));
}

#[test]
fn flanger_n_at_full_feedback_never_grows_once_its_input_stops() {
    let grown = tails_that_grow(&flangers());
    assert!(grown.is_empty(), "wanted Flanger N at feedback 1 or -1, at every corner of its other settings, never to grow more than {GROWTH_DB} dB over its first second once a {BURST_SECONDS} s full-scale noise burst ends, got {}:\n{}", grown.len(), grown.join("\n"));
}

#[test]
fn phaser_n_at_full_feedback_never_grows_once_its_input_stops() {
    let grown = tails_that_grow(&phasers());
    assert!(grown.is_empty(), "wanted Phaser N at feedback 1 or -1, at every corner of its other settings, never to grow more than {GROWTH_DB} dB over its first second once a {BURST_SECONDS} s full-scale noise burst ends, got {}:\n{}", grown.len(), grown.join("\n"));
}
