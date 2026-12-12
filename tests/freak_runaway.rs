use bp::factory::PRESETS;
use bp::fx::params::freak::FreakBand;
use bp::fx::params::{Curve, Freak};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json;
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::{SAMPLE_RATE, frames, peak_of};

const BPM: f64 = 120.0;
const BLOCK: usize = 256;
const MAX_FRAMES: usize = 1024;
const SECONDS: f64 = 2.0;
const TONE_HZ: f64 = 997.0;
const BASS_HZ: f64 = 60.0;
const BURST_SECONDS: f64 = 0.25;
const SEED: u64 = 0x0F2E_A700_0000_0001;
const LEEWAY: f32 = 1.0001;
const PLUS_ONE_DB: f32 = 1.122_02;
const QUIET: f32 = 0.125;
const LOW: f32 = 0.25;
const HALF_SCALE: f32 = 0.5;
const CHAR: &str = "Effects/Freak/Char.json";
const RASP: &str = "Effects/Freak/Rasp.json";
const OVERSHOOTING: [&str; 2] = [CHAR, RASP];
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
const TOPLESS: [Curve; 3] = [Curve::HalfRect, Curve::FullRect, Curve::Limit];
const TOPPED: [Curve; 9] = [Curve::Soft, Curve::Tube, Curve::Tape, Curve::Diode, Curve::OpAmp, Curve::Fold, Curve::Crush, Curve::HardClip, Curve::Decimate];

const UNDER_THE_TOP_BEFORE_IT: [(&str, u64); 0] = [];

type Stereo = [Vec<f32>; 2];

#[derive(Clone, Copy, Debug)]
enum Input {
    Tone,
    Bass,
    Hiss,
    Burst,
}

#[derive(Clone, Copy, Debug)]
struct Setting {
    drive_db: f64,
    bias: f64,
    times: usize,
    input_db: f64,
    oversample: bool,
}

struct Dice(u64);

impl Dice {
    fn signed(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }
}

fn fed(input: Input, level: f32) -> Stereo {
    let mut dice = Dice(SEED);
    let length = frames(SECONDS);
    let loud = frames(BURST_SECONDS);
    let mut sides = [vec![0.0; length], vec![0.0; length]];
    for frame in 0..length {
        let at = frame as f64 / SAMPLE_RATE;
        let pair = match input {
            Input::Tone => [(TAU * TONE_HZ * at).sin(); 2],
            Input::Bass => [(TAU * BASS_HZ * at).sin(); 2],
            Input::Hiss => [dice.signed(), dice.signed()],
            Input::Burst => if frame < loud { [dice.signed(), dice.signed()] } else { [0.0, 0.0] },
        };
        for (side, value) in sides.iter_mut().zip(pair) {
            side[frame] = level * value as f32;
        }
    }
    sides
}

fn band(curve: Curve, setting: Setting) -> Slot {
    let Setting { drive_db, bias, times, input_db, oversample } = setting;
    let mut freak = Freak { band_count: 1, oversample, ..Freak::DEFAULT };
    freak.bands[0] = FreakBand { curve: Some(curve), drive_db, bias, times, input_db, ..FreakBand::DEFAULT };
    Slot { wet: 1.0, params: Params::Freak(freak), ..Slot::new(Kind::Freak) }
}

fn played(slot: &Slot, input: &Stereo) -> Stereo {
    let mut heard = input.clone();
    let mut effect = Effect::new(Kind::Freak, SAMPLE_RATE, MAX_FRAMES);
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

fn db(level: f32) -> f32 {
    20.0 * level.max(1e-12).log10()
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

fn hardest() -> Vec<Setting> {
    let top = FreakBand::MAX_DRIVE_DB;
    [true, false]
        .into_iter()
        .flat_map(|oversample| {
            [
                Setting { drive_db: top, bias: 0.0, times: 1, input_db: 0.0, oversample },
                Setting { drive_db: top, bias: Freak::MAX_BIAS, times: 1, input_db: 0.0, oversample },
                Setting { drive_db: top, bias: -Freak::MAX_BIAS, times: 1, input_db: 0.0, oversample },
                Setting { drive_db: top, bias: 0.0, times: Freak::MAX_TIMES, input_db: 24.0, oversample },
                Setting { drive_db: 12.0, bias: 0.0, times: 1, input_db: 0.0, oversample },
            ]
        })
        .collect()
}

#[test]
fn half_rect_full_rect_and_limit_top_out_no_higher_than_the_curves_that_had_a_top() {
    let inputs = [Input::Tone, Input::Bass, Input::Hiss];
    let cases: Vec<(Curve, Setting, Input)> = hardest().into_iter().flat_map(|setting| inputs.into_iter().flat_map(move |input| TOPLESS.into_iter().chain(TOPPED).map(move |curve| (curve, setting, input)))).collect();
    let peaks = side_by_side(&cases, |(curve, setting, input)| loudest(&played(&band(*curve, *setting), &fed(*input, 1.0))));
    let mut over = Vec::new();
    for ((curve, setting, input), peak) in cases.iter().zip(&peaks) {
        if TOPLESS.contains(curve) {
            let bound = cases.iter().zip(&peaks).filter(|((other, s, i), _)| TOPPED.contains(other) && format!("{s:?}{i:?}") == format!("{setting:?}{input:?}")).map(|(_, peak)| *peak).fold(0.0, f32::max);
            if *peak > bound * LEEWAY {
                over.push(format!("{} on {input:?} at {setting:?}: {:+.1} dBFS against {:+.1}", curve.name(), db(*peak), db(bound)));
            }
        }
    }
    assert!(over.is_empty(), "wanted Half Rect, Full Rect and Limit, fed full scale at their hardest, no louder than the loudest of the curves that always had a top on the same input and setting, got {over:#?}");
}

#[test]
fn at_band_drive_plus_60_the_three_curves_hold_a_full_scale_tone_under_plus_1_dbfs() {
    for curve in TOPLESS {
        let setting = Setting { drive_db: FreakBand::MAX_DRIVE_DB, bias: 0.0, times: 1, input_db: 0.0, oversample: false };
        let peak = loudest(&played(&band(curve, setting), &fed(Input::Tone, 1.0)));
        assert!(peak <= PLUS_ONE_DB, "wanted {} at band DRIVE +60 dB, oversampling off, to hold a full-scale tone under +1 dBFS, got {:+.2} dBFS", curve.name(), db(peak));
    }
}

fn freak_rows() -> Vec<(String, Slot)> {
    PRESETS
        .iter()
        .filter(|(name, _)| name.starts_with("Effects/Freak/"))
        .map(|(name, text)| {
            let json = json::parse(text).unwrap_or_else(|| panic!("wanted {name} to parse"));
            let slot = Slot::from_json(&json).unwrap_or_else(|| panic!("wanted {name} to read as a row"));
            (String::from(*name), Slot { wet: 1.0, ..slot })
        })
        .collect()
}

fn under_the_top() -> Vec<(String, Slot, Input, f32)> {
    let quiet = format!("{:+.0} dBFS", db(QUIET));
    let low = format!("{:+.0} dBFS", db(LOW));
    let mild = Setting { drive_db: 0.0, bias: 0.0, times: 1, input_db: 0.0, oversample: true };
    let curves = Curve::ALL.iter().flat_map(|&curve| [Input::Tone, Input::Burst].map(|input| (format!("{} at DRIVE 0 dB on {input:?} at {quiet}", curve.name()), band(curve, mild), input, QUIET)));
    let pushed = TOPPED.into_iter().flat_map(|curve| hardest().into_iter().map(move |setting| (format!("{} at {setting:?} on a full-scale Tone", curve.name()), band(curve, setting), Input::Tone, 1.0)));
    let factory = freak_rows().into_iter().filter(|(name, _)| !OVERSHOOTING.contains(&name.as_str())).flat_map(|(name, slot)| [Input::Tone, Input::Burst].map(|input| (format!("{name} on {input:?} at {low}"), slot.clone(), input, LOW)));
    curves.chain(pushed).chain(factory).collect()
}

#[test]
fn every_curve_under_its_top_and_every_freak_preset_but_char_and_rasp_render_as_before() {
    let cases = under_the_top();
    let hashes = side_by_side(&cases, |(_, slot, input, level)| fingerprint(&played(slot, &fed(*input, *level))));
    let changed: Vec<String> = cases
        .iter()
        .zip(hashes)
        .filter(|((label, _, _, _), got)| UNDER_THE_TOP_BEFORE_IT.iter().find(|(listed, _)| listed == label).is_none_or(|(_, wanted)| wanted != got))
        .map(|((label, _, _, _), got)| format!("    (\"{label}\", {got:#018x}),"))
        .collect();
    assert!(changed.is_empty(), "wanted every curve fed under its top, every curve that always had a top at its hardest, and every Freak preset but Char and Rasp, whose Limit bands overshot, to render as they did before the top, got these, as fixture lines:\n{}", changed.join("\n"));
}

#[test]
fn char_whose_limit_takes_36_db_of_head_drive_now_tops_its_onsets_at_full_scale() {
    let (_, char) = freak_rows().into_iter().find(|(name, _)| name == CHAR).expect("wanted Char in the bank");
    for input in [Input::Burst, Input::Tone] {
        let peak = loudest(&played(&char, &fed(input, HALF_SCALE)));
        assert!(peak <= PLUS_ONE_DB, "wanted Char on a {input:?} at -6 dBFS to hold its onsets under +1 dBFS, got {:+.2} dBFS", db(peak));
    }
}

#[test]
fn rasps_lifted_limit_band_tops_its_onset_at_full_scale() {
    let lifted = FreakBand { curve: Some(Curve::Limit), drive_db: 8.65, threshold_db: -19.9, lift: 0.817, range_db: 47.0, release_ms: 67.0, linked: false, ..FreakBand::DEFAULT };
    let mut freak = Freak { band_count: 1, oversample: false, ..Freak::DEFAULT };
    freak.bands[0] = lifted;
    let slot = Slot { wet: 1.0, params: Params::Freak(freak), ..Slot::new(Kind::Freak) };
    for level in [LOW, HALF_SCALE] {
        let peak = loudest(&played(&slot, &fed(Input::Tone, level)));
        assert!(peak <= PLUS_ONE_DB, "wanted Rasp's low band, a Limit lifting quiet input up to 47 dB, to top the onset of a tone at {:+.0} dBFS under +1 dBFS before its follower catches up, got {:+.2} dBFS", db(level), db(peak));
    }
}
